//! `ferritex corpus`: a synthetic template corpus, and the measurement pieces that
//! `ferritex bench` shares with it (edit statistics, the incremental-vs-cold oracle, checks).
//!
//! The corpus is 10 hand-written LaTeX templates, each imitating one style of paper (a two-column
//! ML paper, an acmart PL paper, a REVTeX physics paper, ...), in 3 lengths. It is not a sample
//! of arXiv. Every template compiles with real `pdflatex -halt-on-error` (checked by
//! `templates_compile_with_pdflatex`, run with `cargo test -- --ignored`).
//!
//! With `--with-pdflatex` every paper is compiled by both engines and Ferritex passes only if its
//! output is close to pdflatex's (see `reference::MIN_TEXT_RECALL` and friends). Without it,
//! only self-consistency is checked, and the report says so.

pub(crate) mod reference;

use std::path::{Path, PathBuf};
use std::time::Instant;

use ferritex_core::SourceSpan;
use ferritex_layout::{IncrementalEngine, IncrementalUpdate, LayoutElement, ShippedPage};
use ferritex_pdf::write_pdf_report;
use ferritex_render::serialize_live_delta_json_with_vfs;
use ferritex_vfs::native::NativeVfs;
use ferritex_vfs::{MemoryVfs, VirtualFileSystem};
use ferritex_vm::{Severity, VmDiagnostic};

use reference::{Fidelity, PdflatexRun, ProcessRun};

// ---------------------------------------------------------------------------------------------
// Measurement pieces shared with `ferritex bench`
// ---------------------------------------------------------------------------------------------

/// Latency target for one live edit: in-process incremental compile plus rendering the SVG/JSON
/// delta of the dirty pages. It excludes the server, the transport and the browser.
pub const EDIT_LATENCY_TARGET_MS: f64 = 100.0;

/// Whether a diagnostic counts as an error (fails a paper) rather than a warning (reported).
pub fn is_error(d: &VmDiagnostic) -> bool {
    d.severity == Severity::Error
}

#[derive(Clone, Debug, Default)]
pub struct DiagnosticCounts {
    pub errors: usize,
    pub warnings: usize,
    pub approximations: usize,
    pub first_error: Option<String>,
    pub first_warning: Option<String>,
}

impl DiagnosticCounts {
    pub fn from_diagnostics(diags: &[VmDiagnostic]) -> Self {
        let mut c = Self::default();
        for d in diags {
            let text = if d.file.is_empty() {
                format!("l.{}: {}", d.span.line, d.message)
            } else {
                format!("{}:{}: {}", d.file, d.span.line, d.message)
            };
            if is_error(d) {
                c.errors += 1;
                c.first_error.get_or_insert(text);
            } else if d.severity == Severity::Approximation {
                c.approximations += 1;
            } else {
                c.warnings += 1;
                c.first_warning.get_or_insert(text);
            }
        }
        c
    }

    /// Count a warning from outside the VM (e.g. the PDF writer's missing glyphs), as
    /// `ferritex build` does.
    pub fn add_warning(&mut self, text: String) {
        self.warnings += 1;
        self.first_warning.get_or_insert(text);
    }
}

/// What one incremental update did, with the page reuse split honestly into pages kept because
/// they precede the edit and pages reused because early cutoff fired after it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct EditSample {
    pub first_page_ms: f64,
    pub compile_ms: f64,
    /// Rendering the SVG/JSON delta of the dirty pages (with the real VFS, so images count).
    pub svg_ms: f64,
    pub dirty_pages: usize,
    /// Pages before the checkpoint the update resumed from (always reused).
    pub kept_before_edit: usize,
    /// Pages typeset again by this update.
    pub recompiled: usize,
    /// Old pages reused after the edit because the page state converged (early cutoff).
    pub reused_by_cutoff: usize,
    pub cutoff_fired: bool,
    pub total_pages: usize,
}

impl EditSample {
    pub fn from_update(upd: &IncrementalUpdate, svg_us: u64) -> Self {
        let st = &upd.stats;
        // `pages_reused_via_cutoff` is "pages before the resume point + pages reused after the
        // cutoff" (engine.rs), so the cutoff part is the difference.
        let reused_by_cutoff = if st.was_incremental && st.cutoff_triggered {
            st.pages_reused_via_cutoff.saturating_sub(st.resumed_from_page)
        } else {
            0
        };
        Self {
            first_page_ms: st.timings.first_page_ready_us as f64 / 1000.0,
            compile_ms: st.timings.total_compile_us as f64 / 1000.0,
            svg_ms: svg_us as f64 / 1000.0,
            dirty_pages: upd.dirty_page_indices.len(),
            kept_before_edit: if st.was_incremental { st.resumed_from_page } else { 0 },
            recompiled: st.pages_recompiled,
            reused_by_cutoff,
            cutoff_fired: st.was_incremental && st.cutoff_triggered && reused_by_cutoff > 0,
            total_pages: st.total_pages,
        }
    }

    pub fn total_ms(&self) -> f64 {
        self.compile_ms + self.svg_ms
    }
}

/// A fresh engine set up like `ferritex build <main_file>` sets up its own (`\jobname`, the file
/// name in diagnostics), so in-process and child-process runs see the same document.
pub fn new_engine(vfs: &dyn VirtualFileSystem, main_file: &str) -> IncrementalEngine {
    let mut engine = IncrementalEngine::new(vfs);
    engine.jobname = main_file.trim_end_matches(".tex").to_string();
    engine.main_file_name = main_file.to_string();
    engine
}

/// Render the live-preview delta (SVG of the dirty pages + JSON) and return its time in µs.
pub fn time_svg_delta(
    upd: &IncrementalUpdate,
    pages: &[ShippedPage],
    vfs: &dyn VirtualFileSystem,
) -> u64 {
    let mut svg_us = 0u64;
    let _json = serialize_live_delta_json_with_vfs(upd, pages, Some(vfs), &mut svg_us);
    svg_us
}

/// Incremental result vs. a cold compile of the same source in a fresh engine.
///
/// "Layout" compares, for every page: page number, display number, size, background, PDF
/// outline entries, and every layout element (glyph runs, rules, images, vector graphics, links,
/// destinations) field by field, except their `SourceSpan`s. Spans (used by SyncTeX and the
/// preview's click-to-source) are compared separately. Document-level state that is not part of
/// a page (label and citation tables) is not compared.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OracleComparison {
    pub incremental_pages: usize,
    pub cold_pages: usize,
    /// 1-based numbers of pages whose layout differs.
    pub layout_mismatch_pages: Vec<usize>,
    /// 1-based numbers of pages whose layout is equal but whose source spans differ.
    pub span_mismatch_pages: Vec<usize>,
    pub first_layout_difference: Option<String>,
    pub first_span_difference: Option<String>,
}

impl OracleComparison {
    pub fn layout_equal(&self) -> bool {
        self.incremental_pages == self.cold_pages && self.layout_mismatch_pages.is_empty()
    }
    pub fn spans_equal(&self) -> bool {
        self.span_mismatch_pages.is_empty()
    }
}

fn without_span(el: &LayoutElement) -> LayoutElement {
    let mut e = el.clone();
    match &mut e {
        LayoutElement::GlyphRun { span, .. }
        | LayoutElement::Rule { span, .. }
        | LayoutElement::Image { span, .. }
        | LayoutElement::VectorGraphic { span, .. }
        | LayoutElement::LinkAnnotation { span, .. } => *span = SourceSpan::default(),
        LayoutElement::Destination { .. } | LayoutElement::Write { .. } => {}
    }
    e
}

fn short_debug<T: std::fmt::Debug>(v: &T) -> String {
    let s = format!("{v:?}");
    if s.chars().count() > 160 {
        let cut: String = s.chars().take(160).collect();
        format!("{cut}...")
    } else {
        s
    }
}

fn first_page_difference(page: usize, a: &ShippedPage, b: &ShippedPage) -> Option<String> {
    let p = page;
    if a.page_number != b.page_number || a.display_number != b.display_number {
        return Some(format!(
            "page {p}: numbered {}/{} vs cold {}/{}",
            a.page_number, a.display_number, b.page_number, b.display_number
        ));
    }
    if a.page_width != b.page_width
        || a.page_height != b.page_height
        || a.page_bg_rgba != b.page_bg_rgba
    {
        return Some(format!("page {p}: page size or background differs"));
    }
    if a.outlines != b.outlines {
        return Some(format!(
            "page {p}: outlines {} vs cold {}",
            short_debug(&a.outlines),
            short_debug(&b.outlines)
        ));
    }
    for (i, (x, y)) in a.elements.iter().zip(b.elements.iter()).enumerate() {
        let (sx, sy) = (without_span(x), without_span(y));
        if sx != sy {
            return Some(format!(
                "page {p}, element {}: {} vs cold {}",
                i + 1,
                short_debug(&sx),
                short_debug(&sy)
            ));
        }
    }
    if a.elements.len() != b.elements.len() {
        return Some(format!(
            "page {p}: {} elements vs cold {}",
            a.elements.len(),
            b.elements.len()
        ));
    }
    None
}

fn first_span_difference(page: usize, a: &ShippedPage, b: &ShippedPage) -> Option<String> {
    for (i, (x, y)) in a.elements.iter().zip(b.elements.iter()).enumerate() {
        if x != y {
            let span = |e: &LayoutElement| match e {
                LayoutElement::GlyphRun { span, .. }
                | LayoutElement::Rule { span, .. }
                | LayoutElement::Image { span, .. }
                | LayoutElement::VectorGraphic { span, .. }
                | LayoutElement::LinkAnnotation { span, .. } => *span,
                LayoutElement::Destination { .. } | LayoutElement::Write { .. } => SourceSpan::default(),
            };
            let (sx, sy) = (span(x), span(y));
            return Some(format!(
                "page {page}, element {}: bytes {}..{} line {} vs cold bytes {}..{} line {}",
                i + 1,
                sx.start,
                sx.end,
                sx.line,
                sy.start,
                sy.end,
                sy.line
            ));
        }
    }
    None
}

pub fn compare_with_cold(incremental: &[ShippedPage], cold: &[ShippedPage]) -> OracleComparison {
    let mut out = OracleComparison {
        incremental_pages: incremental.len(),
        cold_pages: cold.len(),
        ..Default::default()
    };
    if incremental.len() != cold.len() {
        out.first_layout_difference = Some(format!(
            "{} pages vs cold {}",
            incremental.len(),
            cold.len()
        ));
    }
    for (idx, (a, b)) in incremental.iter().zip(cold.iter()).enumerate() {
        let page = idx + 1;
        if let Some(diff) = first_page_difference(page, a, b) {
            out.layout_mismatch_pages.push(page);
            out.first_layout_difference.get_or_insert(diff);
        } else if a != b {
            // Equal apart from spans (content_hash is computed from the same visual data).
            out.span_mismatch_pages.push(page);
            if out.first_span_difference.is_none() {
                out.first_span_difference = first_span_difference(page, a, b);
            }
        }
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckStatus {
    Pass,
    Fail,
    /// The check could not be run (e.g. a tool is missing). It does not pass.
    NotRun,
}

#[derive(Clone, Debug)]
pub struct Check {
    pub name: String,
    pub status: CheckStatus,
    pub detail: String,
}

impl Check {
    pub fn new(name: &str, passed: bool, detail: impl Into<String>) -> Self {
        Self {
            name: name.to_string(),
            status: if passed {
                CheckStatus::Pass
            } else {
                CheckStatus::Fail
            },
            detail: detail.into(),
        }
    }
    pub fn not_run(name: &str, why: impl Into<String>) -> Self {
        Self {
            name: name.to_string(),
            status: CheckStatus::NotRun,
            detail: why.into(),
        }
    }
}

pub fn render_checks(checks: &[Check]) -> String {
    let mut out = String::new();
    for c in checks {
        let tag = match c.status {
            CheckStatus::Pass => "PASS",
            CheckStatus::Fail => "FAIL",
            CheckStatus::NotRun => "NOT RUN",
        };
        out.push_str(&format!("  {tag:<7}  {}: {}\n", c.name, c.detail));
    }
    out
}

/// True if no check failed. Checks that could not run do not fail the run, but are printed as
/// NOT RUN, never as PASS.
pub fn none_failed(checks: &[Check]) -> bool {
    checks.iter().all(|c| c.status != CheckStatus::Fail)
}

/// Value at quantile `q` (nearest rank) of an unsorted slice.
pub fn percentile(values: &[f64], q: f64) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    let mut v = values.to_vec();
    v.sort_by(|a, b| a.total_cmp(b));
    let idx = (((v.len() - 1) as f64) * q).round() as usize;
    v[idx.min(v.len() - 1)]
}

// ---------------------------------------------------------------------------------------------
// The templates
// ---------------------------------------------------------------------------------------------

pub struct Template {
    pub name: &'static str,
    /// What the template imitates and what it exercises.
    pub style: &'static str,
}

pub const TEMPLATES: &[Template] = &[
    Template {
        name: "ml-twocol",
        style: "two-column ML paper: algorithmicx, natbib, siunitx, PNG figure, .bbl file",
    },
    Template {
        name: "nlp-tikz",
        style: "two-column NLP paper: TikZ figure with positioning, xcolor, natbib",
    },
    Template {
        name: "pl-acmart",
        style: "acmart (sigplan): listings, \\verb, cleveref",
    },
    Template {
        name: "math-amsthm",
        style: "math paper: amsthm theorems, lemmas, proofs, cases",
    },
    Template {
        name: "optim-article",
        style: "optimization paper: amsthm, bmatrix, microtype",
    },
    Template {
        name: "physics-revtex",
        style: "REVTeX 4.2 two-column: physics, siunitx",
    },
    Template {
        name: "condmat-include",
        style: "article with \\include'd appendix, physics, siunitx, PDF figure",
    },
    Template {
        name: "astro-ieeetran",
        style: "IEEEtran: footnotes, table*, JPEG figure",
    },
    Template {
        name: "bio-tables",
        style: "article: cases, booktabs table",
    },
    Template {
        name: "algo-verbatim",
        style: "algorithms paper: algpseudocode functions, verbatim",
    },
];

/// Length variants: number of repeated body sections per template. At most 26, because REVTeX
/// and IEEEtran number subsections with letters ("Counter too large" beyond Z).
pub const LENGTH_VARIANTS: &[(&str, usize)] = &[("short", 4), ("medium", 12), ("long", 24)];

/// The `\vspace` the incremental edit changes (the last occurrence in each paper).
pub const EDIT_FROM: &str = "\\vspace{2.0mm}";
pub const EDIT_TO: &str = "\\vspace{9.5mm}";

const FIG_PNG: &[u8] = include_bytes!("../../../examples/figs/attn_heatmap.png");
const FIG_JPG: &[u8] = include_bytes!("../../../examples/figs/token_spectrum.jpg");
const FIG_PDF: &[u8] = include_bytes!("../../../examples/figs/scaling_curve.pdf");

#[derive(Clone, Debug)]
pub struct CorpusPaperSpec {
    /// `<template>/<length>`, e.g. `ml-twocol/short`.
    pub id: String,
    pub template: &'static str,
    pub main_tex: String,
    pub aux_files: Vec<(String, Vec<u8>)>,
}

impl CorpusPaperSpec {
    /// The source after the incremental edit (last `EDIT_FROM` replaced by `EDIT_TO`).
    pub fn edited_tex(&self) -> Option<String> {
        let pos = self.main_tex.rfind(EDIT_FROM)?;
        let mut s = String::with_capacity(self.main_tex.len() + 4);
        s.push_str(&self.main_tex[..pos]);
        s.push_str(EDIT_TO);
        s.push_str(&self.main_tex[pos + EDIT_FROM.len()..]);
        Some(s)
    }
}

/// Number of distinct papers: every template in every length.
pub fn corpus_size() -> usize {
    TEMPLATES.len() * LENGTH_VARIANTS.len()
}

/// The first `count` papers: all templates in the short length, then medium, then long.
pub fn generate_corpus(count: usize) -> Vec<CorpusPaperSpec> {
    (0..count.min(corpus_size()))
        .map(|idx| {
            let t = &TEMPLATES[idx % TEMPLATES.len()];
            let v = idx / TEMPLATES.len();
            build_paper_spec(t.name, v)
        })
        .collect()
}

pub fn build_paper_spec(template: &'static str, variant: usize) -> CorpusPaperSpec {
    let (length, rounds) = LENGTH_VARIANTS[variant % LENGTH_VARIANTS.len()];
    let (main_tex, aux_files) = template_source(template, variant + 1, rounds);
    CorpusPaperSpec {
        id: format!("{template}/{length}"),
        template,
        main_tex,
        aux_files,
    }
}

/// `(main .tex, auxiliary files)` of template `name`, numbered `n`, with `rounds` body sections.
fn template_source(name: &str, n: usize, rounds: usize) -> (String, Vec<(String, Vec<u8>)>) {
    match name {
        "ml-twocol" => {
            let mut extra = String::new();
            for r in 1..=rounds {
                if r == 4 {
                    extra.push_str("\\vspace{2.0mm}\n");
                }
                extra.push_str(&format!(
                    r#"\subsection{{Convergence Analysis Phase {r}}}
Under smooth non-convex objectives with Lipschitz constant $L_{r} = \num{{2.5e2}}$, the mini-batch update maintains bounded second moments across all attention heads \citep{{vaswani2017attention,dao2022flash}}. In particular, optical margin kerning via \texttt{{microtype}} keeps narrow two-column lines tightly balanced without visual rivers.

\begin{{equation}}
\mathcal{{L}}_{r}(\theta) = \frac{{1}}{{n}} \sum_{{i=1}}^{{n}} \ell\bigl(f_\theta(x_i), y_i\bigr) + \frac{{\lambda}}{{2}} \begin{{Vmatrix}} \theta - \theta_0 \end{{Vmatrix}}_2^2
\end{{equation}}
"#
                ));
            }
            let bbl = br#"\begin{thebibliography}{2}
\bibitem[Vaswani et al.(2017)]{vaswani2017attention} A. Vaswani et al. Attention is all you need. NeurIPS, 2017.
\bibitem[Dao et al.(2022)]{dao2022flash} T. Dao et al. FlashAttention: Fast memory-efficient exact attention. NeurIPS, 2022.
\end{thebibliography}
"#
            .to_vec();
            let main_tex = format!(
                r#"\documentclass[twocolumn]{{article}}
\usepackage{{microtype}}
\usepackage{{amsmath,amssymb,booktabs,graphicx,subcaption,algorithm,algpseudocode,siunitx}}
\usepackage{{natbib}}
\usepackage{{hyperref,cleveref}}
\graphicspath{{{{figs/}}}}
\DeclareMathOperator*{{\argmin}}{{arg\,min}}
\title{{Variance-Reduced Spectral Transformers at Scale (Variant {n})}}
\author{{A. Example \and B. Example}}
\date{{March 1, 2026}}
\begin{{document}}
\maketitle
\begin{{abstract}}
We study spectral preconditioning for deep sequence models under \textls[60]{{MICROTYPE}} optical justification. As summarized in \Cref{{alg:spec,tab:ablation}}, our method accelerates convergence by $1.8\times$.
\end{{abstract}}
\section{{Method}}\label{{sec:method}}
Following \citet{{vaswani2017attention}}, let $Q, K, V \in \mathbb{{R}}^{{T \times d}}$ denote projected token representations.
\vspace{{2.0mm}}
\begin{{algorithm}}[t]
\caption{{Spectral Preconditioned Adam}}\label{{alg:spec}}
\begin{{algorithmic}}[1]
\Require Initial weights $\theta_0$, step size $\eta$, damping $\delta$
\Ensure Stationary point $\theta^*$
\For{{$t = 1, \dots, T$}}
  \State $g_t \gets \nabla_\theta \mathcal{{L}}(\theta_{{t-1}})$ \Comment{{stochastic gradient}}
  \If{{$\|g_t\|_2 < \delta$}}
    \State \Return $\theta_{{t-1}}$
  \Else
    \State $\theta_t \gets \theta_{{t-1}} - \eta (H_t + \delta I)^{{-1}} g_t$
  \EndIf
\EndFor
\end{{algorithmic}}
\end{{algorithm}}
\begin{{figure}}[t]
\centering
\includegraphics[width=0.9\linewidth]{{attn_heatmap.png}}
\caption{{Attention weights of one head over a 160-token window.}}\label{{fig:heatmap}}
\end{{figure}}
{extra}
\begin{{table}}[b]
\centering
\caption{{Validation perplexity across sequence lengths.}}\label{{tab:ablation}}
\begin{{tabular}}{{lcc}}
\toprule
Method & Perplexity & Throughput \\
\midrule
Baseline AdamW & 14.82 & 112k tok/s \\
Spectral (Ours) & \textbf{{13.41}} & \textbf{{128k tok/s}} \\
\bottomrule
\end{{tabular}}
\end{{table}}
\bibliography{{paper}}
\end{{document}}
"#
            );
            (
                main_tex,
                vec![
                    ("paper.bbl".into(), bbl),
                    ("figs/attn_heatmap.png".into(), FIG_PNG.to_vec()),
                ],
            )
        }
        "nlp-tikz" => {
            let mut extra = String::new();
            for r in 1..=rounds {
                extra.push_str(&format!(
                    r#"\subsection{{Multilingual Transfer Corpus {r}}}
Evaluating typologically diverse orthographies (Erd\H{{o}}s--R\'enyi syntax graphs, Poincar\'e embeddings, and \L{{}}ojasiewicz margin bounds) confirms that sparse token routing preserves compositional structure across {r}0 languages, extending \citet{{bahdanau2015neural}}.
"#
                ));
            }
            let main_tex = format!(
                r#"\documentclass[11pt,twocolumn]{{article}}
\usepackage{{microtype,amsmath,amssymb,xcolor,tikz,booktabs}}
\usetikzlibrary{{positioning}}
\usepackage{{natbib}}
\usepackage{{hyperref,cleveref}}
\definecolor{{tokblue}}{{HTML}}{{DBEAFE}}
\title{{Cross-Lingual Compositional Alignment over Sparse Graphs \#{n}}}
\author{{C. Example \and D. Example}}
\date{{March 1, 2026}}
\begin{{document}}
\maketitle
\begin{{abstract}}
We align latent phrase DAGs using differentiable transport, highlighting high-salience spans such as \colorbox{{tokblue}}{{contextual predicates}} with zero post-processing.
\end{{abstract}}
\section{{Graph Routing Architecture}}\label{{sec:dag}}
\Cref{{fig:dag}} illustrates our cross-attention message passing block.
\vspace{{2.0mm}}
\begin{{figure}}[t]
\centering
\begin{{tikzpicture}}[scale=0.9]
\tikzset{{enc/.style={{draw=blue!75!black, fill=blue!8, rounded corners=3pt, minimum width=1.8cm, minimum height=0.6cm}}}}
\node[enc] (src) at (0, 0) {{Encoder $h_i$}};
\node[enc, right=1.1cm of src] (tgt) {{Decoder $s_j$}};
\draw[->, thick] (src) -- (tgt);
\end{{tikzpicture}}
\caption{{Cross-lingual attention graph between encoder and decoder states.}}\label{{fig:dag}}
\end{{figure}}
\begin{{equation}}
\alpha_{{ij}} = \frac{{\exp(h_i^\top W s_j / \sqrt{{d}})}}{{\sum_{{k=1}}^{{L}} \exp(h_k^\top W s_j / \sqrt{{d}})}}
\end{{equation}}
{extra}
\begin{{thebibliography}}{{1}}
\bibitem[Bahdanau et al.(2015)]{{bahdanau2015neural}} D. Bahdanau, K. Cho, and Y. Bengio. Neural machine translation by jointly learning to align and translate. ICLR, 2015.
\end{{thebibliography}}
\end{{document}}
"#
            );
            (main_tex, Vec::new())
        }
        "pl-acmart" => {
            let mut extra = String::new();
            for r in 1..=rounds {
                extra.push_str(&format!(
                    r#"\subsection{{Soundness Preservation Step {r}}}
Whenever region $\rho_{r}$ outlives lexical frame $\Gamma$, typing judgment $\Gamma \vdash e : \tau \;\text{{at}}\; \rho_{r}$ guarantees absence of dangling aliases during Copy-on-Write snapshot rollback (\verb|cow_arc.make_mut()|).
"#
                ));
            }
            let main_tex = format!(
                r#"\documentclass[sigplan,nonacm]{{acmart}}
\usepackage{{listings}}
\usepackage{{cleveref}}
\begin{{document}}
\title{{Ownership-Guided Incremental Region Compilation \#{n}}}
\author{{E. Example}}
\affiliation{{\institution{{University of Edinburgh}}\city{{Edinburgh}}\country{{United Kingdom}}}}
\begin{{abstract}}
We formalize zero-copy incremental compilation over persistent arenas; see \Cref{{lst:arena}} and \url{{https://example.org/region-calculus}}.
\end{{abstract}}
\maketitle
\section{{Core Calculus}}\label{{sec:calc}}
Inline primitives like \verb|let x: &mut [u32] = #slice % 64;| preserve raw tokens without catcode escapes.
\vspace{{2.0mm}}
\begin{{equation}}
\frac{{\Gamma \vdash e_1 : \tau_1 \to \tau_2 \quad \Gamma \vdash e_2 : \tau_1}}{{\Gamma \vdash e_1\;e_2 : \tau_2}}
\end{{equation}}
\begin{{lstlisting}}[caption={{Persistent Page Table Mutation}},label=lst:arena,numbers=left]
pub fn set_slot(tbl: &mut PageTable, idx: usize, val: i32) {{
    // Raw special chars: #define %mod $reg &ref _ok
    let page = tbl.cow_page_mut(idx >> 6);
    page[idx & 63] = val;
}}
\end{{lstlisting}}
{extra}
\end{{document}}
"#
            );
            (main_tex, Vec::new())
        }
        "math-amsthm" => {
            let mut extra = String::new();
            for r in 1..=rounds {
                if r == 4 {
                    extra.push_str("\\vspace{2.0mm}\n");
                }
                extra.push_str(&format!(
                    r#"\begin{{lemma}}[Moment Bound {r}]\label{{lem:m{r}}}
For every prime $p \equiv 1 \pmod{{4}}$ and walk length $k = {r}$, the trace of the non-backtracking operator satisfies
\[
\sum_{{\substack{{1 \leq d \leq p \\ \gcd(d, p) = 1}}}} \binom{{p}}{{d}} (-1)^d \equiv 0 \pmod{{p}}.
\]
\end{{lemma}}
\begin{{proof}}
Apply Cauchy--Schwarz to the character sum over $\mathrm{{PSL}}_2(\mathbb{{F}}_p)$ and invoke Theorem~\ref{{thm:main}}.
\end{{proof}}
"#
                ));
            }
            let main_tex = format!(
                r#"\documentclass[11pt]{{article}}
\usepackage{{amsmath,amssymb,amsthm}}
\newtheorem{{theorem}}{{Theorem}}[section]
\newtheorem{{lemma}}[theorem]{{Lemma}}
\theoremstyle{{definition}}
\newtheorem{{definition}}[theorem]{{Definition}}
\DeclareMathOperator{{\Tr}}{{Tr}}
\title{{Spectral Gaps of Ramanujan Cayley Expanders ({n})}}
\author{{F. Ex\H{{o}}mple \and G. Example}}
\date{{March 1, 2026}}
\begin{{document}}
\maketitle
\begin{{abstract}}
We establish sharp second-eigenvalue bounds for deterministic families of $d$-regular Cayley graphs.
\end{{abstract}}
\section{{Main Spectral Inequality}}\label{{sec:spec}}
\begin{{definition}}\label{{def:exp}}
A finite $d$-regular graph $G = (V, E)$ is a $\lambda$-expander if its adjacency transition matrix $A_G$ satisfies $\max_{{i \geq 2}} |\mu_i(A_G)| \leq \lambda < d$.
\end{{definition}}
\vspace{{2.0mm}}
\begin{{theorem}}[Alon--Boppana Sharpness]\label{{thm:main}}
For any family of $d$-regular graphs of growing girth, the piecewise spectral density obeys
\begin{{equation}}
\rho_d(x) = \begin{{cases}}
\dfrac{{d \sqrt{{4(d-1) - x^2}}}}{{2\pi (d^2 - x^2)}} & \text{{if }} |x| \leq 2\sqrt{{d-1}}, \\
0 & \text{{otherwise.}}
\end{{cases}}
\end{{equation}}
\end{{theorem}}
{extra}
\end{{document}}
"#
            );
            (main_tex, Vec::new())
        }
        "optim-article" => {
            let mut extra = String::new();
            for r in 1..=rounds {
                if r == 4 {
                    extra.push_str("\\vspace{2.0mm}\n");
                }
                extra.push_str(&format!(
                    r#"\subsection{{Duality Gap Contraction {r}}}
By telescoping the Bregman divergence across iteration $k = {r}$, the saddle-point residual contracts at rate $\mathcal{{O}}(1/k^2)$ whenever step sizes satisfy $\sigma \tau \|K\|^2 < 1$.
"#
                ));
            }
            let main_tex = format!(
                r#"\documentclass[11pt]{{article}}
\usepackage{{microtype,amsmath,amssymb,amsthm,booktabs}}
\newtheorem{{theorem}}{{Theorem}}
\title{{Accelerated Primal-Dual Proximal Splitting under H\"older Growth \#{n}}}
\author{{H. Example \and I. Example}}
\date{{March 1, 2026}}
\begin{{document}}
\maketitle
\begin{{abstract}}
We analyze primal-dual saddle-point operators with block-structured linear coupling.
\end{{abstract}}
\section{{Saddle-Point Structure}}\label{{sec:saddle}}
Consider the composite min-max problem coupled by block matrix $K$:
\vspace{{2.0mm}}
\begin{{equation}}
\min_{{x \in \mathbb{{R}}^n}} \max_{{y \in \mathbb{{R}}^m}} \; f(x) + \langle Kx, y \rangle - g^*(y), \quad
K = \begin{{bmatrix}} I_d & -A^\top \\ A & 0 \end{{bmatrix}}.
\end{{equation}}
\begin{{theorem}}
For $\theta_k = 1 / \sqrt{{1 + 2\gamma \tau_k}}$, the primal-dual iterate $(x_k, y_k)$ achieves ergodic gap $\mathcal{{O}}(1/k^2)$.
\end{{theorem}}
\begin{{proof}}
Combine three-point proximal monotonicity with positive semidefiniteness of the preconditioned metric.
\end{{proof}}
{extra}
\end{{document}}
"#
            );
            (main_tex, Vec::new())
        }
        "physics-revtex" => {
            let mut extra = String::new();
            for r in 1..=rounds {
                extra.push_str(&format!(
                    r#"\subsection{{Syndrome Extraction Cycle {r}}}
Measuring parity stabilizer $P_{r} = \exp(i\pi a^\dagger a)$ over \SI{{240}}{{\nano\second}} yields logical bit-flip lifetime exceeding \SI{{12.4}}{{\milli\second}} with fidelity $\num{{9.994e-1}}$.
"#
                ));
            }
            let main_tex = format!(
                r#"\documentclass[aps,pra,10pt,twocolumn]{{revtex4-2}}
\usepackage{{microtype,amsmath,amssymb,physics,siunitx}}
\usepackage{{hyperref}}
\usepackage{{cleveref}}
\begin{{document}}
\title{{Fault-Tolerant Bosonic Cat Qubits at Cryogenic Millikelvin Regimes \#{n}}}
\author{{J. K. Example}}
\affiliation{{California Institute of Technology}}
\begin{{abstract}}
We characterize two-photon driven Kerr-cat resonators operating at \SI{{4.82}}{{\giga\hertz}} and \SI{{15}}{{\milli\kelvin}}.
\end{{abstract}}
\maketitle
\section{{Lindblad Master Equation}}\label{{sec:lindblad}}
Preparing coherent superpositions $\ket{{\mathcal{{C}}_\alpha^\pm}} \propto \ket{{\alpha}} \pm \ket{{-\alpha}}$ with overlap $\braket{{\alpha}}{{-\alpha}} = e^{{-2|\alpha|^2}}$ evolves according to
\vspace{{2.0mm}}
\begin{{equation}}
\dv{{\rho}}{{t}} = -i [H_\mathrm{{Kerr}}, \rho] + \kappa_2 \mathcal{{D}}[a^2 - \alpha^2]\rho, \quad
Z_L = \begin{{vmatrix}} \mel{{0_L}}{{Z}}{{0_L}} & \mel{{0_L}}{{Z}}{{1_L}} \\ \mel{{1_L}}{{Z}}{{0_L}} & \mel{{1_L}}{{Z}}{{1_L}} \end{{vmatrix}}.
\end{{equation}}
{extra}
\end{{document}}
"#
            );
            (main_tex, Vec::new())
        }
        "condmat-include" => {
            let sub_tex = br#"\section{Ward Identity Derivation}\label{app:ward}
Integrating out fast modes above cutoff $\Lambda_0 = \SI{1.2}{\electronvolt}$ preserves gauge invariance to all loop orders.
"#
            .to_vec();
            let mut extra = String::new();
            for r in 1..=rounds {
                if r == 4 {
                    extra.push_str("\\vspace{2.0mm}\n");
                }
                extra.push_str(&format!(
                    r#"\subsection{{Magic-Angle Flat Band Regime {r}}}
Near twist angle \ang{{1.08}}, the Fermi velocity vanishes and interaction scale $U_{r} = \SI{{28.5}}{{\milli\electronvolt}}$ dominates kinetic dispersion.
"#
                ));
            }
            let main_tex = format!(
                r#"\documentclass[11pt]{{article}}
\usepackage{{microtype,amsmath,amssymb,graphicx,physics,siunitx,hyperref,cleveref}}
\title{{Renormalization Group Flow in Twisted Bilayer Moiré Superlattices \#{n}}}
\author{{K. L. Example \and L. M. Example}}
\date{{March 1, 2026}}
\begin{{document}}
\maketitle
\begin{{abstract}}
We compute one-loop Wilsonian beta functions near the van Hove singularity; see \Cref{{app:ward}}.
\end{{abstract}}
\section{{Continuum Bistritzer--MacDonald Model}}\label{{sec:bm}}
The coupled valley-projected Green function obeys the Callan--Symanzik equation
\vspace{{2.0mm}}
\begin{{equation}}
\left( \mu \pdv{{}}{{\mu}} + \beta_g \pdv{{}}{{g}} + 2\gamma_\psi \right) G^{{(2)}}(k, \omega; \mu) = 0, \quad \int \dd[2]{{k}} \, \mathcal{{F}}(k) = 1.
\end{{equation}}
\begin{{figure}}[h]
\centering
\includegraphics[width=0.6\textwidth]{{figs/scaling_curve.pdf}}
\caption{{Flow of the dimensionless coupling under the renormalization group.}}\label{{fig:flow}}
\end{{figure}}
{extra}
\appendix
\include{{ward_supp}}
\end{{document}}
"#
            );
            (
                main_tex,
                vec![
                    ("ward_supp.tex".into(), sub_tex),
                    ("figs/scaling_curve.pdf".into(), FIG_PDF.to_vec()),
                ],
            )
        }
        "astro-ieeetran" => {
            let mut extra = String::new();
            for r in 1..=rounds {
                extra.push_str(&format!(
                    r#"\subsection{{Baseline Calibration Epoch {r}}}
Visibility amplitudes across baseline $B_{r}$ exhibit concentric dust traps with optical depth $\tau_\nu = 0.4{r}$ and inclination $38^\circ$\footnote{{Calibrated against ALMA Band 7 continuum standards.}}.
"#
                ));
            }
            let main_tex = format!(
                r#"\documentclass{{IEEEtran}}
\usepackage{{times,microtype,amsmath,amssymb,booktabs,graphicx}}
\title{{Interferometric Polarimetry of Sub-Millimeter Protoplanetary Disks \#{n}}}
\author{{M. Example \and N. Example}}
\begin{{document}}
\maketitle
\begin{{abstract}}
High-angular-resolution ALMA continuum observations reveal azimuthal dust trapping across multiple radial rings.
\end{{abstract}}
\section{{Radiative Transfer}}\label{{sec:rad}}
Assuming axisymmetric flared geometry, the emergent Stokes intensity satisfies
\vspace{{2.0mm}}
\begin{{equation}}
I_\nu(\tau) = I_\nu(0) e^{{-\tau}} + \int_0^\tau B_\nu(T(s)) e^{{-(\tau - s)}} \, ds.
\end{{equation}}
\begin{{figure}}[t]
\centering
\includegraphics[width=\columnwidth]{{figs/token_spectrum.jpg}}
\caption{{Continuum spectrum of the inner disk.}}\label{{fig:spectrum}}
\end{{figure}}
\begin{{table*}}[t]
\centering
\caption{{Continuum Flux Densities Across Spectral Windows}}\label{{tab:alma}}
\begin{{tabular}}{{lcccc}}
\toprule
Source ID & Frequency (GHz) & Beam (mas) & Peak Flux (mJy) & RMS ($\mu$Jy) \\
\midrule
HD 163296 & 230.538 & $38 \times 31$ & 412.6 & 18.4 \\
TW Hya    & 345.796 & $24 \times 21$ & 895.2 & 26.1 \\
\bottomrule
\end{{tabular}}
\end{{table*}}
{extra}
\end{{document}}
"#
            );
            (
                main_tex,
                vec![("figs/token_spectrum.jpg".into(), FIG_JPG.to_vec())],
            )
        }
        "bio-tables" => {
            let mut extra = String::new();
            for r in 1..=rounds {
                extra.push_str(&format!(
                    r#"\subsection{{Bursting Kinetics Cohort {r}}}
Posterior credible intervals over transcriptional burst size $b_{r}$ concentrate at rate $n^{{-1/2}}$ across $N = {r}5,000$ sequenced nuclei.
"#
                ));
            }
            let main_tex = format!(
                r#"\documentclass[11pt]{{article}}
\usepackage{{microtype,amsmath,amssymb,booktabs}}
\title{{Identifiable Stochastic Reaction Networks in Single-Cell Transcriptomics \#{n}}}
\author{{O. Example \and P. Example}}
\date{{March 1, 2026}}
\begin{{document}}
\maketitle
\begin{{abstract}}
We derive exact generating-function likelihoods for multi-state telegraph models of nascent mRNA splicing.
\end{{abstract}}
\section{{Chemical Master Equation}}\label{{sec:cme}}
Let $P(m, n, t)$ denote the joint probability of $m$ unspliced and $n$ mature transcripts:
\vspace{{2.0mm}}
\begin{{equation}}
\frac{{\partial G(u, v, t)}}{{\partial t}} = \begin{{cases}}
k_{{\mathrm{{on}}}} u \, G(u, v, t) & \text{{active promoter}}, \\
\beta (v - u) \dfrac{{\partial G}}{{\partial u}} - \gamma v \dfrac{{\partial G}}{{\partial v}} & \text{{splicing \& decay}}.
\end{{cases}}
\end{{equation}}
\begin{{table}}[h]
\centering
\caption{{Maximum-likelihood kinetic rate estimates.}}\label{{tab:rates}}
\begin{{tabular}}{{lccc}}
\toprule
Gene Locus & Burst Freq $k_{{\mathrm{{on}}}}$ & Splicing $\beta$ & Log-Lik \\
\midrule
Nanog & $1.42 \pm 0.08$ & $0.64$ & $-1842.3$ \\
Oct4  & $2.15 \pm 0.11$ & $0.81$ & $-1510.9$ \\
\bottomrule
\end{{tabular}}
\end{{table}}
{extra}
\end{{document}}
"#
            );
            (main_tex, Vec::new())
        }
        "algo-verbatim" => {
            let mut extra = String::new();
            for r in 1..=rounds {
                extra.push_str(&format!(
                    r#"\subsection{{Expander Hierarchy Level {r}}}
Maintaining boundary-linked congestion $\phi_{r} \geq \Omega(1 / \log^2 m)$ bounds worst-case recourse per edge deletion to $O(\log^{{3}} n)$.
"#
                ));
            }
            let main_tex = format!(
                r#"\documentclass[11pt]{{article}}
\usepackage{{microtype,amsmath,amssymb,amsthm,algorithm,algpseudocode,hyperref,cleveref}}
\newtheorem{{theorem}}{{Theorem}}
\title{{Deterministic Dynamic Min-Cut Sparsifiers in Polylogarithmic Update Time \#{n}}}
\author{{Q. Example \and R. Example}}
\date{{March 1, 2026}}
\begin{{document}}
\maketitle
\begin{{abstract}}
We present a deterministic fully dynamic $(1 \pm \epsilon)$-cut sparsifier with polylogarithmic amortized update cost; see \Cref{{alg:cut}}.
\end{{abstract}}
\section{{Tree-Packing Hierarchy}}\label{{sec:pack}}
\vspace{{2.0mm}}
\begin{{algorithm}}[h]
\caption{{Incremental Expander Prune}}\label{{alg:cut}}
\begin{{algorithmic}}[1]
\Function{{PruneCluster}}{{$G, U, \phi$}}
  \While{{$\mathrm{{vol}}(U) > 0$}}
    \State $S \gets \Call{{LocalFlow}}{{G, U, \phi}}$ \Comment{{deterministic push-relabel}}
    \If{{$S = \emptyset$}}
      \State \Return $U$
    \EndIf
    \State $U \gets U \setminus S$
  \EndWhile
  \State \Return $\emptyset$
\EndFunction
\end{{algorithmic}}
\end{{algorithm}}
\begin{{verbatim}}
trace_step[0]: cut_weight = 142 # exact_cert = true % residual = 0
\end{{verbatim}}
{extra}
\end{{document}}
"#
            );
            (main_tex, Vec::new())
        }
        other => panic!("unknown corpus template {other}"),
    }
}

// ---------------------------------------------------------------------------------------------
// Evaluation
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct CorpusOptions {
    pub count: usize,
    pub with_pdflatex: bool,
    /// Keep every paper's sources and both engines' PDFs here (otherwise a temp dir is used).
    pub out_dir: Option<PathBuf>,
    /// The `ferritex` binary run as a child process for the end-to-end comparison.
    pub ferritex_exe: Option<PathBuf>,
}

/// Results of the reference run of one paper (only with `--with-pdflatex`).
#[derive(Clone, Debug)]
pub struct ReferenceResult {
    pub pdflatex: Result<PdflatexRun, String>,
    /// `ferritex build` writes its PDF even when it reports errors, and then exits 1.
    pub ferritex_build: Result<ProcessRun, String>,
    pub ferritex_pdf_written: bool,
    pub fidelity: Option<Fidelity>,
}

#[derive(Clone, Debug)]
pub struct PaperResult {
    pub id: String,
    pub template: &'static str,
    pub pages: usize,
    pub diagnostics: DiagnosticCounts,
    pub pdf_well_formed: bool,
    /// More glyph runs than pages (every page carries a page-number glyph run).
    pub has_text: bool,
    pub engine_new_ms: f64,
    pub cold_ms: f64,
    pub pdf_write_ms: f64,
    pub images_on_pages: usize,
    pub edit: EditSample,
    pub oracle: OracleComparison,
    pub reference: Option<ReferenceResult>,
}

pub const CAUSE_FTX_ERRORS: &str = "Ferritex reported errors";
pub const CAUSE_PDF: &str = "Ferritex PDF malformed or empty";
pub const CAUSE_ORACLE: &str = "incremental edit != cold compile";
pub const CAUSE_FTX_BUILD: &str = "`ferritex build` process failed";
pub const CAUSE_REF_FAILED: &str = "pdflatex failed (template bug)";

impl PaperResult {
    /// Every reason this paper fails the pass rule, as `(cause, detail)`. Empty = pass.
    pub fn failure_causes(&self) -> Vec<(&'static str, String)> {
        let mut out = Vec::new();
        if self.diagnostics.errors > 0 {
            out.push((
                CAUSE_FTX_ERRORS,
                format!(
                    "{} error(s), first: {}",
                    self.diagnostics.errors,
                    self.diagnostics.first_error.as_deref().unwrap_or("?")
                ),
            ));
        }
        if !self.pdf_well_formed || !self.has_text {
            out.push((
                CAUSE_PDF,
                format!(
                    "well-formed: {}, text on pages: {}",
                    self.pdf_well_formed, self.has_text
                ),
            ));
        }
        if !self.oracle.layout_equal() {
            out.push((
                CAUSE_ORACLE,
                self.oracle
                    .first_layout_difference
                    .clone()
                    .unwrap_or_default(),
            ));
        }
        if let Some(r) = &self.reference {
            match &r.ferritex_build {
                Ok(run) if !r.ferritex_pdf_written => out.push((
                    CAUSE_FTX_BUILD,
                    format!(
                        "no PDF; {}: {}",
                        reference::exit_text(run),
                        reference::first_output_line(run)
                    ),
                )),
                // Exit 1 after reporting the errors already counted above is not a second
                // failure; a non-zero exit the in-process run does not explain is.
                Ok(run) if !run.success && self.diagnostics.errors == 0 => out.push((
                    CAUSE_FTX_BUILD,
                    format!(
                        "{} although the in-process run reported no errors: {}",
                        reference::exit_text(run),
                        reference::first_output_line(run)
                    ),
                )),
                Ok(_) => {}
                Err(e) => out.push((CAUSE_FTX_BUILD, e.clone())),
            }
            match &r.pdflatex {
                Ok(run) if run.ok() => {}
                Ok(run) => out.push((
                    CAUSE_REF_FAILED,
                    run.error.clone().unwrap_or_else(|| "no PDF".into()),
                )),
                Err(e) => out.push((CAUSE_REF_FAILED, e.clone())),
            }
            if let Some(f) = &r.fidelity {
                out.extend(f.shortfalls());
            }
        }
        out
    }

    pub fn passed(&self) -> bool {
        self.failure_causes().is_empty()
    }
}

#[derive(Clone, Debug)]
pub struct CorpusSummary {
    pub with_reference: bool,
    pub pdftotext_available: bool,
    pub pdfinfo_available: bool,
    pub kept_dir: Option<PathBuf>,
    /// First TeX Live lookup of the process, which builds the file index from `ls-R`.
    pub texlive_index_ms: f64,
    pub results: Vec<PaperResult>,
}

struct OverlayVfs<'a> {
    base: &'a NativeVfs,
    mem: MemoryVfs,
}

impl VirtualFileSystem for OverlayVfs<'_> {
    fn read_file(&self, path: &str) -> Option<std::sync::Arc<[u8]>> {
        self.mem.read_file(path).or_else(|| self.base.read_file(path))
    }

    fn read_tfm(&self, font_name: &str) -> Option<std::sync::Arc<[u8]>> {
        self.base.read_tfm(font_name)
    }

    fn read_vf(&self, font_name: &str) -> Option<std::sync::Arc<[u8]>> {
        self.base.read_vf(font_name)
    }

    fn read_pfb_for_tfm(&self, tfm_name: &str) -> Option<(String, std::sync::Arc<[u8]>)> {
        self.base.read_pfb_for_tfm(tfm_name)
    }
}

/// Write the paper's main file (as `paper.tex`) and its auxiliary files into `dir`.
pub fn write_paper_files(dir: &Path, spec: &CorpusPaperSpec) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    std::fs::write(dir.join("paper.tex"), &spec.main_tex)?;
    for (name, bytes) in &spec.aux_files {
        let path = dir.join(name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, bytes)?;
    }
    Ok(())
}

pub fn evaluate_corpus(opts: &CorpusOptions) -> Result<CorpusSummary, String> {
    let specs = generate_corpus(opts.count);
    let host_vfs = NativeVfs::new(".");
    let index_t0 = Instant::now();
    let _ = host_vfs.read_tfm("cmr10");
    let texlive_index_ms = index_t0.elapsed().as_secs_f64() * 1000.0;
    let mut work = None;
    if opts.with_pdflatex {
        if !reference::tool_available("pdflatex", "--version") {
            return Err("--with-pdflatex: `pdflatex` not found on PATH".into());
        }
        if opts.ferritex_exe.is_none() {
            return Err("--with-pdflatex: path of the ferritex binary unknown".into());
        }
        work = Some(
            reference::WorkDir::new("corpus", opts.out_dir.as_deref())
                .map_err(|e| format!("cannot create work directory: {e}"))?,
        );
    } else if let Some(dir) = &opts.out_dir {
        // Without a reference run, --out-dir just receives the sources.
        for spec in &specs {
            write_paper_files(&dir.join(spec.id.replace('/', "-")), spec)
                .map_err(|e| format!("cannot write {}: {e}", dir.display()))?;
        }
    }

    let mut results = Vec::with_capacity(specs.len());
    for spec in &specs {
        let overlay = OverlayVfs {
            base: &host_vfs,
            mem: {
                let m = MemoryVfs::new();
                for (k, v) in &spec.aux_files {
                    m.insert_file(k.clone(), v.clone());
                }
                m
            },
        };
        let mut res = eval_in_process(spec, &overlay);
        if let (Some(work), Some(exe)) = (&work, &opts.ferritex_exe) {
            res.reference = Some(eval_reference(spec, &work.path, exe, res.pages));
        }
        results.push(res);
    }

    Ok(CorpusSummary {
        with_reference: opts.with_pdflatex,
        pdftotext_available: reference::tool_available("pdftotext", "-v"),
        pdfinfo_available: reference::tool_available("pdfinfo", "-v"),
        kept_dir: opts.out_dir.clone(),
        texlive_index_ms,
        results,
    })
}

fn eval_in_process(spec: &CorpusPaperSpec, vfs: &dyn VirtualFileSystem) -> PaperResult {
    let t0 = Instant::now();
    let mut engine = new_engine(vfs, "paper.tex");
    let engine_new_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let cold_upd = engine.compile_cold(spec.main_tex.as_bytes(), vfs);
    let cold_ms = cold_upd.stats.timings.total_compile_us as f64 / 1000.0;
    let pages = engine.pages().len();
    let mut diagnostics = DiagnosticCounts::from_diagnostics(&cold_upd.diagnostics);

    let pdf_t0 = Instant::now();
    let (pdf_bytes, pdf_warnings) =
        write_pdf_report(engine.pages(), Some(&engine.fonts), Some(vfs));
    let pdf_write_ms = pdf_t0.elapsed().as_secs_f64() * 1000.0;
    for w in pdf_warnings {
        diagnostics.add_warning(format!("PDF: {w}"));
    }
    let pdf_well_formed =
        pdf_bytes.starts_with(b"%PDF-") && pdf_bytes.trim_ascii_end().ends_with(b"%%EOF");
    let glyph_runs = engine
        .pages()
        .iter()
        .flat_map(|p| p.elements.iter())
        .filter(|e| matches!(e, LayoutElement::GlyphRun { .. }))
        .count();
    let images_on_pages = engine
        .pages()
        .iter()
        .flat_map(|p| p.elements.iter())
        .filter(|e| matches!(e, LayoutElement::Image { .. }))
        .count();

    // One live edit (a `\vspace` change), its SVG delta, and the cold-compile oracle.
    let edited_tex = spec.edited_tex().unwrap_or_else(|| spec.main_tex.clone());
    let inc_upd = engine.compile_incremental(edited_tex.as_bytes(), vfs);
    let svg_us = time_svg_delta(&inc_upd, engine.pages(), vfs);
    let edit = EditSample::from_update(&inc_upd, svg_us);
    let mut oracle_engine = new_engine(vfs, "paper.tex");
    oracle_engine.compile_cold(edited_tex.as_bytes(), vfs);
    let oracle = compare_with_cold(engine.pages(), oracle_engine.pages());

    PaperResult {
        id: spec.id.clone(),
        template: spec.template,
        pages,
        diagnostics,
        pdf_well_formed,
        has_text: pages > 0 && glyph_runs > pages,
        engine_new_ms,
        cold_ms,
        pdf_write_ms,
        images_on_pages,
        edit,
        oracle,
        reference: None,
    }
}

fn eval_reference(
    spec: &CorpusPaperSpec,
    work: &Path,
    exe: &Path,
    in_process_pages: usize,
) -> ReferenceResult {
    let base = work.join(spec.id.replace('/', "-"));
    // Separate directories, so neither engine sees the other's .aux or .pdf files.
    let ref_dir = base.join("pdflatex");
    let ftx_dir = base.join("ferritex");
    if let Err(e) = write_paper_files(&ref_dir, spec).and_then(|_| write_paper_files(&ftx_dir, spec))
    {
        let msg = format!("cannot write sources: {e}");
        return ReferenceResult {
            pdflatex: Err(msg.clone()),
            ferritex_build: Err(msg),
            ferritex_pdf_written: false,
            fidelity: None,
        };
    }
    let pdflatex = reference::run_pdflatex(&ref_dir, "paper.tex").map_err(|e| e.to_string());
    let ferritex_build = reference::run_ferritex_build(exe, &ftx_dir, "paper.tex", "paper.pdf")
        .map_err(|e| e.to_string());

    let ftx_pdf = ftx_dir.join("paper.pdf");
    let ferritex_pdf_written = ftx_pdf.is_file();
    let fidelity = match &pdflatex {
        Ok(run) if run.ok() && ferritex_pdf_written => Some(reference::compare_pdfs(
            &ftx_pdf,
            &run.pdf_path,
            Some(in_process_pages),
            run.log_pages,
        )),
        _ => None,
    };
    ReferenceResult {
        pdflatex,
        ferritex_build,
        ferritex_pdf_written,
        fidelity,
    }
}

// ---------------------------------------------------------------------------------------------
// Report
// ---------------------------------------------------------------------------------------------

impl CorpusSummary {
    pub fn passed(&self) -> usize {
        self.results.iter().filter(|r| r.passed()).count()
    }

    pub fn checks(&self) -> Vec<Check> {
        let n = self.results.len();
        let passed = self.passed();
        let rule = if self.with_reference {
            "close to pdflatex + self-consistent"
        } else {
            "self-consistency only"
        };
        let layout_ok = self.results.iter().filter(|r| r.oracle.layout_equal()).count();
        let spans_ok = self.results.iter().filter(|r| r.oracle.spans_equal()).count();
        let worst = self
            .results
            .iter()
            .max_by(|a, b| a.edit.total_ms().total_cmp(&b.edit.total_ms()));
        let mut checks = vec![
            Check::new(
                &format!("Papers passing the pass rule ({rule})"),
                n > 0 && passed == n,
                format!(
                    "{passed}/{n} ({:.1}%)",
                    100.0 * passed as f64 / n.max(1) as f64
                ),
            ),
            Check::new(
                "Incremental edit == cold compile (page layout, spans ignored)",
                layout_ok == n,
                format!("{layout_ok}/{n} papers"),
            ),
            Check::new(
                "Incremental edit == cold compile (source spans)",
                spans_ok == n,
                format!("{spans_ok}/{n} papers"),
            ),
        ];
        match worst {
            Some(w) => checks.push(Check::new(
                &format!("Edit latency (compile + SVG delta) < {EDIT_LATENCY_TARGET_MS:.0} ms"),
                w.edit.total_ms() < EDIT_LATENCY_TARGET_MS,
                format!("worst {:.2} ms ({})", w.edit.total_ms(), w.id),
            )),
            None => checks.push(Check::not_run("Edit latency", "no papers")),
        }
        checks
    }
}

pub fn render_corpus_report(s: &CorpusSummary) -> String {
    use std::fmt::Write;
    let mut o = String::new();
    let rule = "=".repeat(110);
    let thin = "-".repeat(110);
    let n = s.results.len();
    let _ = writeln!(o, "{rule}");
    let _ = writeln!(
        o,
        " Ferritex synthetic template corpus: {n} papers ({} hand-written templates x up to {} lengths)",
        TEMPLATES.len(),
        LENGTH_VARIANTS.len()
    );
    let _ = writeln!(
        o,
        " These are not arXiv papers. Each template imitates one paper style; its lengths differ only in how often the body repeats."
    );
    let _ = writeln!(o, "{rule}");
    if s.with_reference {
        let _ = writeln!(
            o,
            "Reference : pdflatex -halt-on-error (rerun until no \"Rerun to get\", max {} passes); text via pdftotext{}; pages via {}",
            reference::MAX_PDFLATEX_PASSES,
            if s.pdftotext_available { "" } else { " -- NOT FOUND, text not compared" },
            if s.pdfinfo_available { "pdfinfo" } else { "pdflatex log / in-process count (pdfinfo NOT FOUND)" },
        );
        let _ = writeln!(
            o,
            "Pass rule : no Ferritex errors; well-formed PDF with text; incremental edit == cold compile (layout);"
        );
        let _ = writeln!(
            o,
            "            `ferritex build` writes a PDF (exit 1 only for the errors counted above); page count within {} of pdflatex's;",
            reference::MAX_PAGE_COUNT_DIFF,
        );
        let _ = writeln!(
            o,
            "            word recall >= {} and precision >= {}",
            reference::MIN_TEXT_RECALL,
            reference::MIN_TEXT_PRECISION
        );
        let _ = writeln!(
            o,
            "            (recall = share of pdflatex's words found in order in Ferritex's text; precision = the converse)"
        );
    } else {
        let _ = writeln!(
            o,
            "Reference : NONE. Only self-consistency was checked: no Ferritex errors, a well-formed PDF with text,"
        );
        let _ = writeln!(
            o,
            "            and incremental edit == cold compile. Whether the output is RIGHT was not checked;"
        );
        let _ = writeln!(o, "            run with --with-pdflatex for that.");
    }
    let _ = writeln!(o, "{thin}");
    let _ = writeln!(
        o,
        "{:<24} | {:>11} | {:>6} | {:>6} | {:>3} | {:>4} | {:>8} | {:>8} | {:>9} | Result",
        "Paper", "Pages F/ref", "Recall", "Prec.", "Err", "Warn", "Cold ms", "Edit ms", "Reuse k/c"
    );
    let _ = writeln!(o, "{thin}");
    for r in &s.results {
        let fid = r.reference.as_ref().and_then(|x| x.fidelity.as_ref());
        let ref_pages = fid
            .and_then(|f| f.pdflatex_pages)
            .map(|p| p.to_string())
            .unwrap_or_else(|| "-".into());
        let ftx_pages = fid
            .and_then(|f| f.ferritex_pages)
            .unwrap_or(r.pages);
        let (recall, prec) = match fid.and_then(|f| f.text.as_ref()) {
            Some(Ok(t)) => (format!("{:.3}", t.recall()), format!("{:.3}", t.precision())),
            _ => ("-".into(), "-".into()),
        };
        let causes = r.failure_causes();
        let verdict = if causes.is_empty() {
            "PASS".to_string()
        } else {
            let mut kinds: Vec<&str> = causes.iter().map(|c| c.0).collect();
            kinds.dedup();
            format!("FAIL ({})", kinds.join("; "))
        };
        let _ = writeln!(
            o,
            "{:<24} | {:>11} | {:>6} | {:>6} | {:>3} | {:>4} | {:>8.2} | {:>8.2} | {:>9} | {}",
            r.id,
            format!("{ftx_pages}/{ref_pages}"),
            recall,
            prec,
            r.diagnostics.errors,
            r.diagnostics.warnings,
            r.cold_ms,
            r.edit.total_ms(),
            format!("{}/{}", r.edit.kept_before_edit, r.edit.reused_by_cutoff),
            verdict
        );
    }
    let _ = writeln!(o, "{thin}");
    let _ = writeln!(
        o,
        "Edit = in-process incremental compile + SVG delta after changing the last \\vspace{{2.0mm}} to 9.5mm."
    );
    let _ = writeln!(
        o,
        "Reuse k/c = pages kept because they precede the edit / old pages reused after it by early cutoff."
    );

    let _ = writeln!(o, "{thin}");
    let _ = writeln!(o, "Per template (passed / papers):");
    for t in TEMPLATES {
        let mine: Vec<&PaperResult> = s.results.iter().filter(|r| r.template == t.name).collect();
        if mine.is_empty() {
            continue;
        }
        let ok = mine.iter().filter(|r| r.passed()).count();
        let _ = writeln!(o, "  {:<16} {ok}/{}  {}", t.name, mine.len(), t.style);
    }

    // Failure details, grouped by cause.
    let mut by_cause: Vec<(&str, Vec<(String, String)>)> = Vec::new();
    for r in &s.results {
        for (cause, detail) in r.failure_causes() {
            match by_cause.iter_mut().find(|(c, _)| *c == cause) {
                Some((_, v)) => v.push((r.id.clone(), detail)),
                None => by_cause.push((cause, vec![(r.id.clone(), detail)])),
            }
        }
    }
    if !by_cause.is_empty() {
        let _ = writeln!(o, "{thin}");
        let _ = writeln!(o, "Failures by cause (a paper can have several):");
        for (cause, papers) in &by_cause {
            let _ = writeln!(o, "  {cause}: {} paper(s)", papers.len());
            for (id, detail) in papers {
                let _ = writeln!(o, "    {id:<24} {detail}");
            }
        }
    }
    let warned: Vec<&PaperResult> = s
        .results
        .iter()
        .filter(|r| r.diagnostics.warnings > 0)
        .collect();
    if !warned.is_empty() {
        let _ = writeln!(o, "Ferritex warnings (reported, not failures):");
        for r in warned {
            let _ = writeln!(
                o,
                "    {:<24} {} warning(s), first: {}",
                r.id,
                r.diagnostics.warnings,
                r.diagnostics.first_warning.as_deref().unwrap_or("?")
            );
        }
    }
    let span_bad: Vec<&PaperResult> = s.results.iter().filter(|r| !r.oracle.spans_equal()).collect();
    if !span_bad.is_empty() {
        let _ = writeln!(o, "Source spans differ after the incremental edit (SyncTeX / click-to-source would be off):");
        for r in span_bad {
            let _ = writeln!(
                o,
                "    {:<24} pages {:?}: {}",
                r.id,
                r.oracle.span_mismatch_pages,
                r.oracle.first_span_difference.as_deref().unwrap_or("?")
            );
        }
    }

    // Timing.
    let _ = writeln!(o, "{thin}");
    let cold: Vec<f64> = s.results.iter().map(|r| r.cold_ms).collect();
    let pdfw: Vec<f64> = s.results.iter().map(|r| r.pdf_write_ms).collect();
    let edit: Vec<f64> = s.results.iter().map(|r| r.edit.total_ms()).collect();
    let svg: Vec<f64> = s.results.iter().map(|r| r.edit.svg_ms).collect();
    let images: usize = s.results.iter().map(|r| r.images_on_pages).sum();
    let _ = writeln!(
        o,
        "In-process, ms (p50 / p95 / max): cold compile {:.2} / {:.2} / {:.2} | PDF write {:.2} / {:.2} / {:.2} | edit+SVG {:.2} / {:.2} / {:.2} (SVG part p50 {:.2})",
        percentile(&cold, 0.5), percentile(&cold, 0.95), percentile(&cold, 1.0),
        percentile(&pdfw, 0.5), percentile(&pdfw, 0.95), percentile(&pdfw, 1.0),
        percentile(&edit, 0.5), percentile(&edit, 0.95), percentile(&edit, 1.0),
        percentile(&svg, 0.5),
    );
    let engine_new: Vec<f64> = s.results.iter().map(|r| r.engine_new_ms).collect();
    let _ = writeln!(
        o,
        "  Cold compile excludes engine construction (p50 {:.2} ms: fonts, hyphenation patterns) and PDF writing;",
        percentile(&engine_new, 0.5)
    );
    let _ = writeln!(
        o,
        "  building the TeX Live file index from ls-R took {:.2} ms once, before the first paper.",
        s.texlive_index_ms
    );
    let _ = writeln!(
        o,
        "  PDF write and SVG include embedding the {images} image(s) Ferritex placed on its pages."
    );
    let kept: usize = s.results.iter().map(|r| r.edit.kept_before_edit).sum();
    let recompiled: usize = s.results.iter().map(|r| r.edit.recompiled).sum();
    let cut: usize = s.results.iter().map(|r| r.edit.reused_by_cutoff).sum();
    let fired = s.results.iter().filter(|r| r.edit.cutoff_fired).count();
    let total_pages: usize = s.results.iter().map(|r| r.edit.total_pages).sum();
    let _ = writeln!(
        o,
        "Edit page reuse: {total_pages} pages after the edits = {kept} kept before the edit + {recompiled} recompiled + {cut} reused by early cutoff (cutoff fired in {fired}/{n} papers)"
    );
    if s.with_reference {
        let pdflatex_total: Vec<f64> = s
            .results
            .iter()
            .filter_map(|r| r.reference.as_ref()?.pdflatex.as_ref().ok())
            .filter(|p| p.ok())
            .map(|p| p.total_ms())
            .collect();
        let pdflatex_first: Vec<f64> = s
            .results
            .iter()
            .filter_map(|r| r.reference.as_ref()?.pdflatex.as_ref().ok())
            .filter(|p| p.ok())
            .filter_map(|p| p.pass_ms.first().copied())
            .collect();
        // Every run that wrote a PDF, including those that exited 1 after reporting errors.
        let ftx_build: Vec<f64> = s
            .results
            .iter()
            .filter_map(|r| r.reference.as_ref())
            .filter(|x| x.ferritex_pdf_written)
            .filter_map(|x| x.ferritex_build.as_ref().ok())
            .map(|b| b.wall_ms)
            .collect();
        let close = s
            .results
            .iter()
            .filter(|r| {
                r.reference
                    .as_ref()
                    .and_then(|x| x.fidelity.as_ref())
                    .map_or(false, |f| f.shortfalls().is_empty())
            })
            .count();
        let _ = writeln!(
            o,
            "Separate processes, wall ms (median): pdflatex {:.1} all passes ({:.1} first pass, {} papers) | ferritex build {:.1} ({} papers)",
            reference::median(&pdflatex_total),
            reference::median(&pdflatex_first),
            pdflatex_total.len(),
            reference::median(&ftx_build),
            ftx_build.len(),
        );
        let _ = writeln!(
            o,
            "  Ferritex's output was close to pdflatex's for {close}/{n} papers; for the others the two timings are for different output."
        );
    }
    if let Some(dir) = &s.kept_dir {
        let _ = writeln!(o, "Sources and PDFs kept in {}", dir.display());
    }
    let _ = writeln!(o, "{thin}");
    let checks = s.checks();
    let _ = writeln!(o, "Checks:");
    o.push_str(&render_checks(&checks));
    let _ = writeln!(o, "{rule}");
    o
}

#[cfg(test)]
mod tests {
    use super::*;
    use ferritex_core::{FontKey, Scaled};

    fn brace_balance(src: &str) -> i64 {
        // Count unescaped braces outside comments.
        let mut depth = 0i64;
        for line in src.lines() {
            let mut prev_backslash = false;
            for ch in line.chars() {
                if ch == '%' && !prev_backslash {
                    break;
                }
                if !prev_backslash {
                    if ch == '{' {
                        depth += 1;
                    } else if ch == '}' {
                        depth -= 1;
                    }
                }
                prev_backslash = ch == '\\' && !prev_backslash;
            }
        }
        depth
    }

    #[test]
    fn every_template_is_well_formed() {
        assert_eq!(generate_corpus(usize::MAX).len(), corpus_size());
        let mut ids = std::collections::HashSet::new();
        for spec in generate_corpus(corpus_size()) {
            let tex = &spec.main_tex;
            assert!(ids.insert(spec.id.clone()), "duplicate id {}", spec.id);
            assert!(!spec.id.contains("arXiv") && !spec.id.starts_with("26"), "{}", spec.id);
            assert!(tex.starts_with("\\documentclass"), "{}", spec.id);
            assert_eq!(tex.matches("\\begin{document}").count(), 1, "{}", spec.id);
            assert!(tex.trim_end().ends_with("\\end{document}"), "{}", spec.id);
            assert!(tex.contains(EDIT_FROM), "{}: no edit site", spec.id);
            assert_ne!(spec.edited_tex().as_deref(), Some(tex.as_str()));
            // No bare `#` outside verbatim-like material: the old titles had "Graphs #3".
            let title_line = tex.lines().find(|l| l.contains("\\title{")).unwrap();
            let bare_hash = title_line
                .char_indices()
                .any(|(i, c)| c == '#' && !title_line[..i].ends_with('\\'));
            assert!(!bare_hash, "{}: bare # in {title_line}", spec.id);
            if tex.contains("\\citet") || tex.contains("\\citep") {
                assert!(tex.contains("{natbib}"), "{}: \\citet without natbib", spec.id);
            }
            if tex.contains(" of src]") {
                assert!(tex.contains("\\usetikzlibrary{positioning}"), "{}", spec.id);
            }
            if tex.contains("{acmart}") {
                assert!(tex.contains("\\country{"), "{}: acmart needs \\country", spec.id);
            }
            if tex.contains("{revtex4-2}") || tex.contains("{acmart}") {
                let abs = tex.find("\\begin{abstract}").unwrap();
                let mk = tex.find("\\maketitle").unwrap();
                assert!(abs < mk, "{}: abstract must precede \\maketitle", spec.id);
            }
            for (name, bytes) in &spec.aux_files {
                assert!(!bytes.is_empty(), "{}: empty {name}", spec.id);
                let stem = name.trim_end_matches(".tex").trim_end_matches(".bbl");
                let base = stem.rsplit('/').next().unwrap();
                assert!(
                    tex.contains(base) || name == "paper.bbl",
                    "{}: aux file {name} unused",
                    spec.id
                );
            }
            // Brace balance, ignoring verbatim/listing bodies which may contain raw braces.
            let mut checked = tex.clone();
            for env in ["lstlisting", "verbatim"] {
                let b = format!("\\begin{{{env}}}");
                let e = format!("\\end{{{env}}}");
                while let (Some(s), Some(t)) = (checked.find(&b), checked.find(&e)) {
                    checked.replace_range(s..t + e.len(), "");
                }
            }
            assert_eq!(brace_balance(&checked), 0, "{}: unbalanced braces", spec.id);
        }
    }

    fn glyph(x: i32, line: u32) -> LayoutElement {
        LayoutElement::GlyphRun {
            x: Scaled::from_sp(x),
            baseline_y: Scaled::from_sp(100),
            text: "abc".into(),
            font: FontKey::default(),
            width: Scaled::from_sp(300),
            color_rgba: 0xff,
            span: SourceSpan::new(ferritex_core::FileId::MAIN, line * 10, line * 10 + 3, line),
        }
    }

    fn page(elements: Vec<LayoutElement>) -> ShippedPage {
        ShippedPage {
            page_number: 1,
            display_number: 1,
            page_width: Scaled::from_sp(1000),
            page_height: Scaled::from_sp(2000),
            page_bg_rgba: None,
            elements,
            outlines: Vec::new(),
            content_hash: 7,
        }
    }

    #[test]
    fn oracle_detects_layout_and_span_differences_separately() {
        let base = vec![page(vec![glyph(10, 1), glyph(20, 2)])];
        assert!(compare_with_cold(&base, &base).layout_equal());
        assert!(compare_with_cold(&base, &base).spans_equal());

        // Same hash, different glyph position: the old content_hash check could not see this
        // if the hash were stale; the full comparison must.
        let moved = vec![page(vec![glyph(10, 1), glyph(21, 2)])];
        let c = compare_with_cold(&moved, &base);
        assert!(!c.layout_equal());
        assert_eq!(c.layout_mismatch_pages, vec![1]);
        assert!(c.first_layout_difference.unwrap().contains("element 2"));

        let respanned = vec![page(vec![glyph(10, 1), glyph(20, 3)])];
        let c = compare_with_cold(&respanned, &base);
        assert!(c.layout_equal());
        assert!(!c.spans_equal());
        assert_eq!(c.span_mismatch_pages, vec![1]);

        let extra_page = vec![base[0].clone(), base[0].clone()];
        assert!(!compare_with_cold(&extra_page, &base).layout_equal());
    }

    #[test]
    fn failed_checks_are_never_printed_as_pass() {
        let checks = vec![
            Check::new("Latency", false, "worst 179.32 ms"),
            Check::new("Oracle", true, "5/5"),
            Check::not_run("Fidelity", "pdflatex not found on PATH"),
        ];
        let text = render_checks(&checks);
        assert!(text.contains("FAIL     Latency: worst 179.32 ms"), "{text}");
        assert!(!text.contains("PASS     Latency"), "{text}");
        assert!(text.contains("PASS     Oracle"), "{text}");
        assert!(text.contains("NOT RUN  Fidelity"), "{text}");
        assert!(!none_failed(&checks));
        assert!(none_failed(&checks[1..]));
    }

    fn fake_result(id: &str) -> PaperResult {
        PaperResult {
            id: id.into(),
            template: "math-amsthm",
            pages: 2,
            diagnostics: DiagnosticCounts::default(),
            pdf_well_formed: true,
            has_text: true,
            engine_new_ms: 1.0,
            cold_ms: 2.0,
            pdf_write_ms: 1.0,
            images_on_pages: 0,
            edit: EditSample {
                compile_ms: 1.0,
                ..Default::default()
            },
            oracle: OracleComparison {
                incremental_pages: 2,
                cold_pages: 2,
                ..Default::default()
            },
            reference: None,
        }
    }

    #[test]
    fn failures_are_labelled_by_their_actual_cause() {
        let ok = fake_result("a/short");
        assert!(ok.passed());

        let mut errs = fake_result("b/short");
        errs.diagnostics = DiagnosticCounts {
            errors: 2,
            first_error: Some("l.3: Undefined control sequence \\dagger".into()),
            ..Default::default()
        };
        let causes = errs.failure_causes();
        assert_eq!(causes.len(), 1);
        assert_eq!(causes[0].0, CAUSE_FTX_ERRORS);
        assert!(causes[0].1.contains("\\dagger"));

        let mut differs = fake_result("c/short");
        differs.reference = Some(ReferenceResult {
            pdflatex: Ok(PdflatexRun {
                pass_ms: vec![100.0],
                error: None,
                log_pages: Some(3),
                // A path that does not exist (any more): the verdict must not depend on it.
                pdf_path: PathBuf::from("/nonexistent/ferritex-corpus-test/paper.pdf"),
                pdf_written: true,
            }),
            ferritex_build: Ok(ProcessRun {
                wall_ms: 10.0,
                success: true,
                exit_code: Some(0),
                stdout: String::new(),
                stderr: String::new(),
            }),
            ferritex_pdf_written: true,
            fidelity: Some(Fidelity {
                ferritex_pages: Some(2),
                pdflatex_pages: Some(3),
                text: Some(Ok(reference::TextSimilarity {
                    reference_words: 100,
                    candidate_words: 100,
                    common_in_order: 100,
                })),
            }),
        });
        let causes = differs.failure_causes();
        assert_eq!(causes.len(), 1, "{causes:?}");
        assert_eq!(causes[0].0, reference::CAUSE_PAGES);

        // A summary with a failing paper fails its pass-rule check and is not reported as PASS.
        let summary = CorpusSummary {
            with_reference: true,
            pdftotext_available: true,
            pdfinfo_available: true,
            kept_dir: None,
            texlive_index_ms: 1.0,
            results: vec![ok, errs, differs],
        };
        let checks = summary.checks();
        assert_eq!(checks[0].status, CheckStatus::Fail);
        assert_eq!(checks[0].detail, "1/3 (33.3%)");
        let report = render_corpus_report(&summary);
        assert!(report.contains("FAIL     Papers passing"), "{report}");
        assert!(report.contains(CAUSE_FTX_ERRORS));
        assert!(!report.contains("legacy PostScript"));
    }

    #[test]
    fn only_error_diagnostics_count_as_errors() {
        let diag = |severity, message: &str| VmDiagnostic {
            severity,
            message: message.into(),
            file: "paper.tex".into(),
            span: SourceSpan::new(ferritex_core::FileId::MAIN, 0, 1, 3),
        };
        let counts = DiagnosticCounts::from_diagnostics(&[
            diag(Severity::Warning, "Package 'subcaption' is not supported"),
            diag(Severity::Error, "Undefined control sequence \\dagger"),
            diag(Severity::Error, "second error"),
        ]);
        assert_eq!(counts.errors, 2);
        assert_eq!(counts.warnings, 1);
        assert_eq!(
            counts.first_error.as_deref(),
            Some("paper.tex:3: Undefined control sequence \\dagger")
        );
        assert!(counts.first_warning.unwrap().contains("subcaption"));

        let mut warned = fake_result("w/short");
        warned.diagnostics = DiagnosticCounts {
            warnings: 4,
            first_warning: Some("paper.tex:2: Package 'subcaption' is not supported".into()),
            ..Default::default()
        };
        assert!(warned.passed(), "warnings alone must not fail a paper");
    }

    #[test]
    fn self_consistency_mode_says_output_was_not_checked() {
        let summary = CorpusSummary {
            with_reference: false,
            pdftotext_available: true,
            pdfinfo_available: true,
            kept_dir: None,
            texlive_index_ms: 1.0,
            results: vec![fake_result("a/short")],
        };
        let report = render_corpus_report(&summary);
        assert!(report.contains("Reference : NONE"), "{report}");
        assert!(report.contains("Whether the output is RIGHT was not checked"));
        assert!(report.contains("PASS     Papers passing the pass rule (self-consistency only)"));
    }

    /// Needs TeX Live's pdflatex; run with `cargo test --release -- --ignored`.
    #[test]
    #[ignore = "runs pdflatex on every template (needs TeX Live)"]
    fn templates_compile_with_pdflatex() {
        let work = reference::WorkDir::new("template_test", None).unwrap();
        let mut failures = Vec::new();
        for spec in generate_corpus(corpus_size()) {
            let dir = work.path.join(spec.id.replace('/', "-"));
            write_paper_files(&dir, &spec).unwrap();
            let run = reference::run_pdflatex(&dir, "paper.tex").expect("pdflatex on PATH");
            if !run.ok() {
                failures.push(format!("{}: {:?}", spec.id, run.error));
            }
        }
        assert!(failures.is_empty(), "{failures:#?}");
    }
}
