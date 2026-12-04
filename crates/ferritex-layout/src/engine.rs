use std::collections::HashMap;
use std::sync::Arc;

use ferritex_core::{
    det_hash128, det_hash64, latex_size_pt, BoxMaterial, BoxRegData, Checkpoint,
    CheckpointTimeline, CodeTable, CountReg, DimenReg, Eqtb, FontKey, FontStyle, LatexSize,
    FormatSnapshot, GlueOrder, GlueSpec, HyphenationDict, LinkTarget, MacroArena, OutlineEntry,
    Scaled, SkipReg, SourceSpan, SymbolInterner, VectorOp,
};
use ferritex_fonts::FontSystem;
use ferritex_vfs::VirtualFileSystem;
use ferritex_vm::{
    AlgoPkgConfig, BoxContext, BoxKind, BoxSpec, BoxTransformSpec, ColAlign, ColKind, ColSpec,
    ColorPalette, HyperrefConfig, JobDate, MultiRowWidth, PartialRule, ResourceLimits,
    ScannerState, StomachCommand, TableCell, TableCellMeta, TableCellSegment, TableRow, TableSpec,
    TableTargetWidth, TableVAlign, TexVm, TheoremEnvSpec, TikzAnchor, TocEntry, Transcript,
    VmDiagnostic,
};

use crate::boxes::{
    BoxContent, BrokenLine, DeferredFloat, FloatPlacement, HItem, LayoutBox, LayoutElement,
    PageCarryover, ShippedPage, StoredBox, TexPage, VItem,
};
use crate::ligkern;
use crate::linebreak::{break_paragraph_with_eqtb, ParagraphParams};
use crate::math_layout::{
    blit_box, inline_math_items, layout_display, layout_formula, DisplayContext, DisplayPiece,
    DisplaySpacing,
};

mod commands;
mod geometry;
mod incremental;
mod latex_blocks;
mod pack;
mod pages;
mod parallel;
mod paragraphs;
mod tables;
mod tex_output;
use geometry::*;
use latex_blocks::*;
use pack::*;
use pages::*;
use paragraphs::*;
use tex_output::*;

#[cfg(not(target_arch = "wasm32"))]
struct PerfClock(std::time::Instant);
#[cfg(target_arch = "wasm32")]
struct PerfClock;

impl PerfClock {
    #[inline]
    fn start() -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        {
            Self(std::time::Instant::now())
        }
        #[cfg(target_arch = "wasm32")]
        {
            Self
        }
    }

    #[inline]
    fn elapsed_us(&self) -> u64 {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.0.elapsed().as_micros() as u64
        }
        #[cfg(target_arch = "wasm32")]
        {
            0
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct EngineCarryover {
    pub page: PageCarryover,
    pub scanner_state: ScannerState,
    pub base_font_pt_sp: i32,
    pub title: String,
    pub author: String,
    pub date: String,
    pub last_ref_value: String,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct CompileTimingsUs {
    pub diff_and_lookup_us: u64,
    pub checkpoint_restore_us: u64,
    pub first_page_ready_us: u64,
    pub total_compile_us: u64,
}

#[derive(Clone, Debug, Default)]
pub struct CompileStats {
    pub was_incremental: bool,
    pub resumed_from_page: usize,
    pub pages_recompiled: usize,
    pub pages_reused_via_cutoff: usize,
    pub total_pages: usize,
    pub cutoff_triggered: bool,
    pub shared_cow_blocks: (usize, usize),
    pub memoized_boxes_reused: usize,
    pub timings: CompileTimingsUs,
}

#[derive(Clone, Debug)]
pub struct IncrementalUpdate {
    pub dirty_page_indices: Vec<usize>,
    pub stats: CompileStats,
    pub diagnostics: Vec<VmDiagnostic>,
    /// All `Severity::Approximation`s of the run (only the first 1,024 are in `diagnostics`).
    pub approximation_count: usize,
    /// Terminal and log output of the (re)typeset part of the document.
    pub transcript: Transcript,
}

/// Pure-Rust Copy-on-Write Incremental TeX/LaTeX Compilation Engine.
/// Supports both built-in LaTeX authoring and pre-dumped `--ini` formats (`plain.rtexfmt`).
pub struct IncrementalEngine {
    pub interner: SymbolInterner,
    pub macros: MacroArena,
    pub fonts: FontSystem,
    pub hyphenation: HyphenationDict,
    base_eqtb: Option<Eqtb>,
    pub timeline: CheckpointTimeline<EngineCarryover>,
    pub pages: Vec<ShippedPage>,
    current_source: Arc<[u8]>,
    labels: HashMap<String, String>,
    label_kinds: HashMap<String, String>,
    label_pages: HashMap<String, i32>,
    citations: HashMap<String, usize>,
    citation_labels: HashMap<String, String>,
    theorem_defs: HashMap<String, TheoremEnvSpec>,
    color_palette: ColorPalette,
    graphics_paths: Vec<String>,
    hyperref_cfg: HyperrefConfig,
    algo_cfg: AlgoPkgConfig,
    toc_entries: Vec<TocEntry>,
    has_table_of_contents: bool,
    has_chapters: bool,
    pub box_memo: HashMap<u128, LayoutBox>,
    /// `\jobname` (TeX's default for a document without a file is `texput`).
    pub jobname: String,
    /// Main source file name, used in diagnostics.
    pub main_file_name: String,
    /// Date and time TeX reports through `\year`, `\month`, `\day`, `\time` and `\today`.
    pub job_date: JobDate,
    /// Terminal/log line length (TeX Live's `max_print_line`, 79 by default).
    pub max_print_line: usize,
    /// Files read through `\input`, `\include` or `\bibliography`, with a hash of their
    /// contents, so an incremental compile notices when one of them changes.
    input_deps: Vec<(String, u64)>,
    /// Names of the files read besides the main file; entry `i` is `FileId(i + 1)` in the
    /// pages' source spans. Kept across incremental runs so ids stay stable.
    file_table: Vec<String>,
    /// TeX's capacity limits and the run's step/time budget (TeX Live's defaults, no budget).
    pub limits: ResourceLimits,
}

const LAYOUT_CLASS_REG: usize = ferritex_core::eqtb::CountReg::LAYOUT_CLASS;
const LAYOUT_FLAG_TIMES_FONT: i32 = 1 << 11;
const LAYOUT_FLAG_TWOSIDE: i32 = 1 << 13;
const LAYOUT_FLAG_LATEX_DOC: i32 = 1 << 14;
const LAYOUT_FLAG_ZERO_ORIGIN: i32 = 1 << 15;
const LAYOUT_FLAG_ACM_SIGCONF: i32 = 1 << 17;
const LAYOUT_FLAG_ACM_JOURNAL: i32 = 1 << 18;
const LAYOUT_FLAG_ACM_LARGE: i32 = 1 << 19;
const LAYOUT_FLAG_SIG_ALTERNATE: i32 = 1 << 20;
const SECTION_STYLE_REG: usize = ferritex_core::eqtb::CountReg::SECTION_STYLE;

struct SavedVListContext {
    hlist: Vec<HItem>,
    vitems: Vec<VItem>,
    natural_height: Scaled,
    total_stretch: Scaled,
    total_shrink: Scaled,
    prev_depth: Scaled,
    has_boxes_on_page: bool,
    centering: bool,
    suppress_next_indent: bool,
    resumed_after_display: bool,
    col_top_float_height: Scaled,
    col_top_float_items_len: usize,
    width: Scaled,
}

/// Stomach + Vertical Page Builder transforming `StomachCommand`s into `ShippedPage`s.
struct StomachBuilder {
    base_shipped_count: usize,
    pub shipped_pages: Vec<ShippedPage>,
    pub shipped_since_last_check: usize,
    pub memo_hits: usize,
    pub carryover: PageCarryover,
    hlist: Vec<HItem>,
    /// Characters of the current ligature/kern run (TeX's main loop, tex.web §1034), all in
    /// `char_run_font`; they go into `hlist` when the run ends.
    char_run: Vec<PendingChar>,
    char_run_font: FontKey,
    saved_caption_centering: Option<bool>,
    saved_abstract_centering: Option<bool>,
    caption_start_vitems_len: Option<usize>,
    in_ieee_table_caption: bool,
    in_spanning_header: bool,
    pending_outlines: Vec<OutlineEntry>,
    active_link: Option<(LinkTarget, Option<u32>, SourceSpan, Vec<HItem>)>,
    subfig_stack: Vec<SavedVListContext>,
    float_stack: Vec<(String, bool, Scaled, i32, SavedVListContext)>,
    pending_after_par_floats: Vec<(String, Vec<VItem>, Scaled)>,
    deferred_abstract_ctx: Option<(i32, Scaled, SavedVListContext)>,
    deferred_abstract_vitems: Vec<VItem>,
    deferred_teaser_vitems: Vec<VItem>,
    /// Boxes being built (`\hbox{...}` etc.), innermost last.
    box_stack: Vec<OpenLayoutBox>,
    /// TeX's own page builder and output routine are in charge (`CountReg::TEX_OUTPUT_ROUTINE`).
    tex_mode: bool,
    /// `\write`s found on pages shipped out, for the driver to write (tex.web §1366).
    pending_writes: Vec<(i32, Arc<Vec<ferritex_core::eqtb::Token>>)>,
}

/// A box whose contents are being collected (TeX's semantic nest entry for a box).
struct OpenLayoutBox {
    kind: BoxKind,
    spec: BoxSpec,
    /// The enclosing horizontal list (for an `\hbox`).
    saved_hlist: Vec<HItem>,
    /// The enclosing lists (for a `\vbox`/`\vtop`).
    saved_vlist: Option<SavedVListContext>,
    /// The enclosing list's space factor (`pop_nest` restores it).
    saved_space_factor: i32,
}

/// A character waiting in the current ligature/kern run.
struct PendingChar {
    code: u8,
    color_rgba: u32,
    span: SourceSpan,
}

/// A packed box.
struct BuiltBox {
    layout: LayoutBox,
    is_vbox: bool,
    text: String,
    /// The list the box was packed from (kept in TeX mode for `\unhbox`/`\unvbox`).
    content: BoxContent,
}

/// TeX's `ignore_depth` (tex.web §212): no interline glue before the next box.
const IGNORE_DEPTH: Scaled = Scaled::from_sp(-65_536_000);

impl StomachBuilder {
}

/// Glue setting of a packed list (tex.web §658/§664 `glue_sign`, `glue_order`, `glue_set`).
#[derive(Clone, Copy)]
struct GlueSet {
    stretching: bool,
    order: GlueOrder,
    ratio: f64,
}

#[cfg(test)]
mod tests {
    use super::*;
    use ferritex_vfs::MemoryVfs;

    fn sample_multipage_paper(vspace_val: &str) -> String {
        let mut s = String::from(
            r#"\documentclass[10pt]{article}
\newcommand{\R}{\mathbf{R}}
\title{Incremental Copy-on-Write Typesetting for Sub-10ms Academic Papers}
\author{A. Researcher \quad B. Systems}
\date{November 2026}
\begin{document}
\maketitle
\begin{abstract}
We present a deterministic fixed-point TeX virtual machine with paged copy-on-write state snapshots.
\end{abstract}
"#,
        );
        for sec in 1..=12 {
            s.push_str(&format!("\\section{{Section {sec}: Theoretical Analysis}}\n"));
            if sec == 6 {
                s.push_str(&format!("\\vspace{{{vspace_val}}}\n"));
            }
            for p in 1..=4 {
                s.push_str(&format!(
                    "In paragraph {p} of section {sec}, we study optimal Knuth--Plass line breaking \
over $\\R^{{d}}$ where the objective $\\sum_{{i=1}}^{{n}} \\frac{{\\alpha_i^2}}{{1 + \\beta_i}} \\leq \\epsilon$ \
converges rapidly under bounded stretch ratios and exact scaled-point arithmetic\\footnote{{Note on section {sec}.{p}.}}.\n\n"
                ));
            }
            s.push_str("\\begin{tabular}{lcc}\n\\toprule\nMetric & Cold & Incremental \\\\\n\\midrule\nLatency & 130ms & 4.8ms \\\\\n\\bottomrule\n\\end{tabular}\n\n");
            s.push_str("\\begin{equation}\n\\mathcal{L}(\\theta) = \\sum_{k=1}^{K} \\frac{\\nabla f_k(\\theta)}{\\sqrt{k + 1}}\n\\end{equation}\n\n");
        }
        s.push_str("\\end{document}\n");
        s
    }

    #[test]
    fn incremental_vspace_edit_with_tables_and_footnotes_matches_cold_bit_for_bit() {
        let vfs = MemoryVfs::new();
        let doc_v1 = sample_multipage_paper("2mm");
        let doc_v2 = sample_multipage_paper("-4mm");
        let doc_v3 = sample_multipage_paper("14mm");

        let mut inc_engine = IncrementalEngine::new(&vfs);
        let cold1 = inc_engine.compile_cold(doc_v1.as_bytes(), &vfs);
        assert!(cold1.stats.total_pages >= 6);

        let upd2 = inc_engine.compile_incremental(doc_v2.as_bytes(), &vfs);
        assert!(upd2.stats.was_incremental);
        assert!(upd2.stats.resumed_from_page >= 2);

        let mut oracle2 = IncrementalEngine::new(&vfs);
        oracle2.compile_cold(doc_v2.as_bytes(), &vfs);
        assert_eq!(inc_engine.pages().len(), oracle2.pages().len());
        for (idx, (p_inc, p_cold)) in inc_engine.pages().iter().zip(oracle2.pages().iter()).enumerate() {
            assert_eq!(
                p_inc.content_hash, p_cold.content_hash,
                "page {} diverged between incremental and cold compile!",
                idx + 1
            );
        }

        let upd3 = inc_engine.compile_incremental(doc_v3.as_bytes(), &vfs);
        assert!(upd3.stats.was_incremental);

        let mut oracle3 = IncrementalEngine::new(&vfs);
        oracle3.compile_cold(doc_v3.as_bytes(), &vfs);
        assert_eq!(inc_engine.pages().len(), oracle3.pages().len());
        for (idx, (p_inc, p_cold)) in inc_engine.pages().iter().zip(oracle3.pages().iter()).enumerate() {
            assert_eq!(p_inc.content_hash, p_cold.content_hash, "page {} diverged!", idx + 1);
        }
    }

    #[test]
    fn incremental_edit_keeps_text_typeset_in_the_preamble() {
        // Text before \begin{document} is an error, but it is typeset; resuming from a
        // checkpoint taken at \begin{document} used to drop it.
        let vfs = MemoryVfs::new();
        // The edit is on page 1, so the incremental run resumes from the checkpoint at
        // \begin{document} (if there is one).
        let doc = |v: &str| {
            let mut s = String::from(
                "\\documentclass{article}\nstray preamble words\n\\begin{document}\nFirst paragraph.\n",
            );
            s.push_str(&format!("\\vspace{{{v}}}\n"));
            for i in 0..40 {
                s.push_str(&format!("Paragraph {i} with enough words to fill a line or two of text.\n\n"));
            }
            s.push_str("\\end{document}\n");
            s
        };
        let mut inc = IncrementalEngine::new(&vfs);
        inc.compile_cold(doc("2mm").as_bytes(), &vfs);
        inc.compile_incremental(doc("9mm").as_bytes(), &vfs);
        let mut cold = IncrementalEngine::new(&vfs);
        cold.compile_cold(doc("9mm").as_bytes(), &vfs);
        assert_eq!(inc.pages().len(), cold.pages().len());
        for (i, (a, b)) in inc.pages().iter().zip(cold.pages()).enumerate() {
            assert_eq!(a.content_hash, b.content_hash, "page {} diverged", i + 1);
        }
    }

    /// `ferritex initex --pure` (TeX mode): plain.tex's own `\output` makes the pages through
    /// TeX's page builder. Positions are pdftex's (`pdftex` with pdftexconfig + plain.tex,
    /// 2026-12-04): first baseline at `\pdfvorigin` + `\topskip`, first word at
    /// `\pdfhorigin` + `\parindent`, and `\nointerlineskip` before `\pagebody` honoured.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn pure_plain_format_ships_pages_through_its_own_output_routine() {
        use ferritex_vfs::native::NativeVfs;

        let vfs = NativeVfs::new(".");
        let ini = b"\\input pdftexconfig\n\\input plain\n\\dump\n";
        let (snap, diags) = IncrementalEngine::dump_initex_format("ptx+pure", ini, &vfs).unwrap();
        assert!(diags.is_empty(), "unexpected diagnostics: {diags:?}");
        let mut engine = IncrementalEngine::from_format(snap, &vfs);
        let mut doc = String::new();
        for i in 0..60 {
            doc.push_str(&format!("Paragraph {i} has some words to fill a few lines of text, so that the page builder must break pages more than once.\n\n"));
        }
        doc.push_str("\\bye\n");
        let upd = engine.compile_cold(doc.as_bytes(), &vfs);
        assert!(upd.diagnostics.is_empty(), "diags: {:?}", upd.diagnostics);
        let pages = engine.pages();
        assert!(pages.len() >= 2, "expected several pages, got {}", pages.len());
        let first = pages[0]
            .elements
            .iter()
            .filter_map(|e| match e {
                LayoutElement::GlyphRun { x, baseline_y, .. } => Some((*baseline_y, *x)),
                _ => None,
            })
            .min()
            .unwrap();
        // \pdfvorigin = 1 true in = 4736286sp, \topskip = 10pt; \pdfhorigin + \parindent 20pt.
        assert_eq!(first, (Scaled::from_sp(4_736_286 + 655_360), Scaled::from_sp(4_736_286 + 1_310_720)));
        // A4 from pdftexconfig.tex, and plain's footline page number on every page.
        assert_eq!(pages[0].page_width, Scaled::from_sp(39_158_276));
        assert_eq!(pages[1].display_number, 2);
    }

    /// `\vsplit` (tex.web §977): the top part is packed to the requested height and the rest,
    /// pruned with `\splittopskip` (§968), stays in the register. The split box sizes are
    /// made visible as rule widths.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn pure_format_vsplit_splits_the_register_list() {
        use ferritex_vfs::native::NativeVfs;

        let vfs = NativeVfs::new(".");
        let ini = b"\\input pdftexconfig\n\\input plain\n\\dump\n";
        let (snap, _) = IncrementalEngine::dump_initex_format("ptx+pure", ini, &vfs).unwrap();
        let mut engine = IncrementalEngine::from_format(snap, &vfs);
        let doc = br"\splittopskip=0pt
\setbox1\vbox{\hrule height10pt width1pt\penalty0\hrule height6pt width1pt}
\setbox2\vsplit1 to 10pt
\hrule width\ht2 height1pt \hrule width\ht1 height1pt
\bye
";
        let upd = engine.compile_cold(doc, &vfs);
        assert!(upd.diagnostics.is_empty(), "diags: {:?}", upd.diagnostics);
        let widths: Vec<Scaled> = engine.pages()[0]
            .elements
            .iter()
            .filter_map(|e| match e {
                LayoutElement::Rule { width, height, .. } if *height == Scaled::ONE_PT => Some(*width),
                _ => None,
            })
            .collect();
        assert_eq!(widths, vec![Scaled::from_pt_int(10), Scaled::from_pt_int(6)]);
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn compiles_authentic_plain_tex_document_from_dumped_rtexfmt() {
        use ferritex_vfs::native::NativeVfs;

        let vfs = NativeVfs::new(".");
        let plain_src = vfs.read_file("plain.tex").expect("plain.tex");
        let (snap, diags) =
            IncrementalEngine::dump_initex_format("plain", &plain_src, &vfs).unwrap();
        assert!(diags.is_empty(), "unexpected diagnostics: {diags:?}");

        let encoded = snap.to_bytes();
        let decoded = FormatSnapshot::from_bytes(&encoded).expect("decode plain.rtexfmt");

        let mut engine = IncrementalEngine::from_format(decoded, &vfs);
        let plain_doc_v1 = br#"
\beginsection 1. Introduction to Plain \TeX\ Formats

\proclaim Theorem 1. Every deterministic equivalence-table checkpoint preserves
sub-millisecond incremental layout across hyphenation, alignments, and insertions.

Consider the classical binomial identity typeset with Plain \TeX's infix macros:
$$
  {n \choose k} = {n! \over k!\,(n - k)!} \leq \sum_{j=0}^{n} \alpha_j
$$

\vskip 4pt
\halign{\bf #\hfil & \quad \hfil #\hfil & \quad \hfil #\cr
  Engine & Format Boot & Incremental Edit\cr
  \noalign{\hrule}
  pdflatex & 130 ms & 130 ms\cr
  Ferritex & 0.4 ms & 1.2 ms\cr}

\footnote{*}{Typeset directly atop unmodified TeX Live plain.tex and hyphen.tex.}
\bye
"#;
        let upd = engine.compile_cold(plain_doc_v1, &vfs);
        assert!(upd.diagnostics.iter().all(|d| d.severity == ferritex_vm::Severity::Approximation), "plain doc diags: {:?}", upd.diagnostics);
        assert_eq!(engine.pages().len(), 1);
        assert!(engine.pages()[0].elements.len() > 20);

        // Verify incremental `\vskip` edit on top of `plain.rtexfmt`!
        let plain_doc_v2 = String::from_utf8_lossy(plain_doc_v1).replace("\\vskip 4pt", "\\vskip -3pt");
        let inc_upd = engine.compile_incremental(plain_doc_v2.as_bytes(), &vfs);
        assert!(inc_upd.stats.was_incremental);
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn compiles_arxiv_math_paper_with_pdflatex_format_and_bbl() {
        use ferritex_vfs::native::NativeVfs;

        let manifest_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let examples_dir = manifest_dir.join("../../examples");
        let vfs = NativeVfs::new(&examples_dir);

        let ini_src = vfs.read_file("pdflatex.ini").expect("pdflatex.ini");
        let (snap, diags) =
            IncrementalEngine::dump_initex_format("pdflatex", &ini_src, &vfs).unwrap();
        // The boot is clean except for the Greek hyphenation loaders: Ferritex's lexer reads
        // UTF-8 as characters, so `loadhyph-grc/-el-*.tex` take their Unicode-engine branch
        // (pdfTeX reads bytes) and set \lccode of code points above 255.
        const TOLERATED: &[&str] = &[
            "loadhyph-grc.tex",
            "loadhyph-el-monoton.tex",
            "loadhyph-el-polyton.tex",
        ];
        let diags: Vec<_> = diags.iter()
            .filter(|d| !TOLERATED.contains(&d.file.as_str()))
            .collect();
        assert!(diags.is_empty(), "pdflatex.ini diags: {diags:?}");

        let paper_src =
            std::fs::read_to_string(examples_dir.join("arxiv_math_paper.tex")).expect("read paper");
        let mut engine = IncrementalEngine::from_format(snap.clone(), &vfs);
        let upd = engine.compile_cold(paper_src.as_bytes(), &vfs);
        assert!(
            upd.diagnostics.iter().all(|d| d.severity == ferritex_vm::Severity::Approximation),
            "unexpected arxiv_math_paper diagnostics: {:?}",
            upd.diagnostics
        );
        assert!(engine.pages().len() >= 2);

        // Reconstruct text across kerned glyph runs & soft line-break hyphens and verify!
        let mut all_text = String::new();
        for p in engine.pages() {
            let mut prev_end_x: Option<(Scaled, Scaled)> = None;
            for el in &p.elements {
                if let LayoutElement::GlyphRun {
                    x,
                    baseline_y,
                    text,
                    width,
                    ..
                } = el
                {
                    if let Some((end_x, prev_y)) = prev_end_x {
                        if (*baseline_y - prev_y).sp().abs() > Scaled::from_pt_int(2).sp()
                            || (*x - end_x) > Scaled::from_pt_f64(1.8)
                        {
                            all_text.push(' ');
                        }
                    }
                    all_text.push_str(text);
                    prev_end_x = Some((*x + *width, *baseline_y));
                }
            }
            all_text.push(' ');
        }
        // Glyph runs hold TeX's ligatures as Unicode ligature characters.
        let all_text = all_text
            .replace('\u{FB00}', "ff")
            .replace('\u{FB01}', "fi")
            .replace('\u{FB02}', "fl")
            .replace('\u{FB03}', "ffi")
            .replace('\u{FB04}', "ffl");
        let dehyphenated = all_text.replace("- ", "");
        assert!(dehyphenated.contains("[EKR61]"), "expected [EKR61] in: {dehyphenated}");
        assert!(dehyphenated.contains("[Sz78]"), "expected [Sz78] in: {dehyphenated}");
        assert!(dehyphenated.contains("Definition 1.1"), "expected Definition 1.1 in: {dehyphenated}");
        assert!(dehyphenated.contains("Theorem 1.2"), "expected Theorem 1.2 in: {dehyphenated}");
        assert!(dehyphenated.contains("Proof of Theorem 1.2"), "expected Proof of Theorem 1.2 in: {dehyphenated}");
        assert!(dehyphenated.contains("Equation (1)"), "expected Equation (1) in: {dehyphenated}");
        assert!(dehyphenated.contains("Lemma 2.1"), "expected Lemma 2.1 in: {dehyphenated}");
        assert!(dehyphenated.contains("Main Spectral Conjecture."), "expected theorem* in: {dehyphenated}");
        assert!(dehyphenated.contains("As summarized in Table 1"), "expected As summarized in Table 1 in: {dehyphenated}");

        // Verify incremental `\vspace` mutation matches fresh cold compile bit-for-bit!
        let paper_v2 = paper_src.replace("\\vspace{2.0mm}", "\\vspace{12.5mm}");
        let inc_upd = engine.compile_incremental(paper_v2.as_bytes(), &vfs);
        assert!(inc_upd.stats.was_incremental);

        let mut oracle = IncrementalEngine::from_format(snap, &vfs);
        oracle.compile_cold(paper_v2.as_bytes(), &vfs);
        assert_eq!(engine.pages().len(), oracle.pages().len());
        for (i, (a, b)) in engine.pages().iter().zip(oracle.pages().iter()).enumerate() {
            assert_eq!(a.content_hash, b.content_hash, "page {} hash mismatch!", i + 1);
        }
    }

    #[test]
    fn compiles_twocolumn_ml_paper_with_tikz_xobjects_links_and_memoization() {
        use ferritex_vfs::native::NativeVfs;

        let examples_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
        let vfs = NativeVfs::new(&examples_dir);
        let paper_src =
            std::fs::read_to_string(examples_dir.join("arxiv_ml_twocol.tex")).expect("read ml paper");

        let mut engine = IncrementalEngine::new(&vfs);
        let upd = engine.compile_cold(paper_src.as_bytes(), &vfs);
        assert!(
            upd.diagnostics.iter().all(|d| d.severity == ferritex_vm::Severity::Approximation),
            "unexpected arxiv_ml_twocol diagnostics: {:?}",
            upd.diagnostics
        );
        assert!(engine.pages().len() >= 2, "expected >= 2 pages");

        let mut saw_left_col = false;
        let mut saw_right_col = false;
        let mut image_paths = Vec::new();
        let mut tikz_op_count = 0usize;
        let mut ext_links = 0usize;
        let mut int_links = 0usize;
        let mut dest_count = 0usize;
        let mut outline_count = 0usize;

        for p in engine.pages() {
            outline_count += p.outlines.len();
            for el in &p.elements {
                match el {
                    LayoutElement::GlyphRun { x, .. } => {
                        if *x < Scaled::from_pt_int(140) {
                            saw_left_col = true;
                        } else if *x > Scaled::from_pt_int(310) {
                            saw_right_col = true;
                        }
                    }
                    LayoutElement::Image { asset_path, .. } => {
                        image_paths.push(asset_path.clone());
                    }
                    LayoutElement::VectorGraphic { ops, .. } => {
                        tikz_op_count += ops.len();
                    }
                    LayoutElement::LinkAnnotation { target, .. } => match target {
                        LinkTarget::ExternalUrl(_) => ext_links += 1,
                        LinkTarget::InternalDest(_) => int_links += 1,
                    },
                    LayoutElement::Destination { .. } => dest_count += 1,
                    _ => {}
                }
            }
        }

        assert!(saw_left_col && saw_right_col, "expected two-column x positions");
        assert!(
            image_paths.iter().any(|p| p.ends_with("attn_heatmap.png")),
            "missing PNG XObject in {image_paths:?}"
        );
        assert!(
            image_paths.iter().any(|p| p.ends_with("token_spectrum.jpg")),
            "missing JPEG XObject in {image_paths:?}"
        );
        assert!(
            image_paths.iter().any(|p| p.ends_with("scaling_curve.pdf")),
            "missing PDF Form XObject in {image_paths:?}"
        );
        assert!(tikz_op_count >= 10, "expected TikZ vector ops, got {tikz_op_count}");
        assert!(ext_links >= 2, "expected external URL links, got {ext_links}");
        assert!(int_links >= 6, "expected internal ref/cite links, got {int_links}");
        assert!(dest_count >= 5, "expected anchor destinations, got {dest_count}");
        assert!(outline_count >= 2, "expected PDF bookmarks, got {outline_count}");

        // Incremental `\vspace` edit reuses memoized TikZ + image boxes AND matches cold oracle bit-for-bit!
        let paper_v2 = paper_src.replace("\\vspace{2.0mm}", "\\vspace{9.5mm}");
        let inc_upd = engine.compile_incremental(paper_v2.as_bytes(), &vfs);
        assert!(inc_upd.stats.was_incremental);
        assert!(
            inc_upd.stats.memoized_boxes_reused >= 1,
            "expected box memoization cache hit on incremental reflow"
        );

        let mut oracle = IncrementalEngine::new(&vfs);
        oracle.compile_cold(paper_v2.as_bytes(), &vfs);
        assert_eq!(engine.pages().len(), oracle.pages().len());
        for (i, (a, b)) in engine.pages().iter().zip(oracle.pages().iter()).enumerate() {
            assert_eq!(a.content_hash, b.content_hash, "page {} hash mismatch!", i + 1);
        }
    }

    #[test]
    fn compiles_microtype_algorithmic_lstlisting_braket_siunitx_and_appendix() {
        let vfs = ferritex_vfs::MemoryVfs::new();
        vfs.insert_file(
            "appendix_extra.tex",
            br#"\section{Supplementary Bounds}\label{app:bounds}
For gate error $\epsilon = \num{1.25e-4}$ at temperature \SI{15}{\milli\kelvin} and angle \ang{45},
the Hamiltonian expectation $\mel{\psi_0}{H}{\psi_0}$ converges smoothly."#
                .to_vec(),
        );

        let src = r#"\documentclass[twocolumn]{revtex4-2}
\usepackage{microtype}
\usepackage{amsmath,amssymb,braket,physics,siunitx,algorithm,algpseudocode,listings,hyperref,cleveref}
\title{Variational Quantum Algorithms with Microtype}
\author{A. Researcher}
\affiliation{Institute for Quantum Computing}
\begin{document}
\maketitle
\section{Formulation}\label{sec:form}
As shown by \citet{preskill2018quantum}, preparing $\ket{\psi(\theta)}$ with overlap $\braket{\phi|\psi(\theta)}$
at \SI{4.85}{\giga\hertz} (\verb|gate_id % 2 == 0 # raw_check|) satisfies \Cref{alg:vqe,lst:kernel,app:bounds}:
\begin{equation}
U(\theta) = \begin{bmatrix} \cos\theta & -\sin\theta \\ \sin\theta & \cos\theta \end{bmatrix},
\quad
f(x) = \begin{cases} \pdv{E}{\theta} & x \geq 0 \\ 0 & x < 0 \end{cases}
\end{equation}
\vspace{2mm}
\begin{algorithm}[h]
\caption{Adaptive VQE Loop}\label{alg:vqe}
\begin{algorithmic}[1]
\Require Ansatz state $\ket{\psi_0}$, tolerance $\tau$
\Ensure Optimal parameters $\theta^*$
\For{$k = 1, \dots, K$}
  \State $g_k \gets \pdv{\mathcal{L}}{\theta}$ \Comment{analytic parameter shift}
  \If{$\norm{g_k} < \tau$}
    \Return $\theta_k$
  \ElsIf{$k > 10$}
    \State $\theta_{k+1} \gets \theta_k - \eta g_k$
  \EndIf
\EndFor
\end{algorithmic}
\end{algorithm}
\begin{lstlisting}[caption={Hamiltonian Dispatch Kernel},label=lst:kernel,numbers=left]
fn apply_rz(state: &mut [f64], theta: f64) { // #raw %comment $ok
    state[0] *= theta.cos();
}
\end{lstlisting}
\appendix
\include{appendix_extra}
\end{document}
"#;

        let mut engine = IncrementalEngine::new(&vfs);
        let cold = engine.compile_cold(src.as_bytes(), &vfs);
        assert!(
            cold.diagnostics.iter().all(|d| d.severity == ferritex_vm::Severity::Approximation),
            "unexpected VM diagnostics: {:?}",
            cold.diagnostics
        );
        assert!(engine.pages().len() >= 2);

        let mut all_text = String::new();
        // Every glyph, math ones (raw TFM codes) decoded, without spaces.
        let mut glyphs = String::new();
        let mut saw_typewriter = false;
        for p in engine.pages() {
            for el in &p.elements {
                if let LayoutElement::GlyphRun { text, font, .. } = el {
                    all_text.push_str(text);
                    all_text.push(' ');
                    glyphs.extend(text.chars().filter(|c| *c != ' ').map(|c| {
                        match ferritex_core::math_glyphs::raw_glyph_code(c) {
                            Some(code) => ferritex_core::math_glyphs::raw_glyph_unicode(font.style, code),
                            None => c,
                        }
                    }));
                    if font.style == FontStyle::Typewriter {
                        saw_typewriter = true;
                    }
                }
            }
        }
        assert!(saw_typewriter, "expected monospaced Typewriter glyphs from \\verb and lstlisting");
        assert!(
            all_text.contains("Algorithm 1 Adaptive VQE Loop"),
            "missing Algorithm 1 caption in: {all_text}"
        );
        assert!(all_text.contains("Listing 1:"), "missing Listing 1 caption in: {all_text}");
        // siunitx sets the quantity in math, like pdfTeX.
        assert!(glyphs.contains("4.85GHz"), "missing \\SI GHz output in: {glyphs}");
        assert!(all_text.contains("Preskill et al."), "missing \\citet output in: {all_text}");
        assert!(
            glyphs.contains("#raw") && glyphs.contains("%comment$ok"),
            "verbatim comment mangled in: {glyphs}"
        );
        assert!(
            all_text.contains("Algorithm 1, Listing 1, and Appendix A"),
            "expected heterogeneous \\Cref in: {all_text}"
        );
        assert!(all_text.contains("Appendix A") || all_text.contains("A Supplementary Bounds"), "missing Appendix A in: {all_text}");

        // Verify incremental `\vspace` parity against cold oracle!
        let edited = src.replace("\\vspace{2mm}", "\\vspace{8mm}");
        let inc = engine.compile_incremental(edited.as_bytes(), &vfs);
        assert!(inc.stats.was_incremental);
        let mut oracle = IncrementalEngine::new(&vfs);
        oracle.compile_cold(edited.as_bytes(), &vfs);
        assert_eq!(engine.pages().len(), oracle.pages().len());
        for (a, b) in engine.pages().iter().zip(oracle.pages().iter()) {
            assert_eq!(a.content_hash, b.content_hash);
        }
    }

    #[test]
    fn wave1_arxiv_inlining_url_percent_let_norm_and_incremental_oracle() {
        let vfs = MemoryVfs::new();
        let src = r#"\documentclass[twocolumn]{IEEEtran}
\usepackage{amsmath,amssymb,bm,mathtools,multirow,array,tabularx,xspace,enumitem,comment,url}
\let\euclnorm\norm
\renewcommand{\norm}[1]{\ensuremath{\euclnorm{#1}_g}}
\DeclarePairedDelimiter{\ceil}{\lceil}{\rceil}
\newcommand{\sysname}{\textsc{Ferritex}\xspace}
\newenvironment{remarkbox}[1]{\par\noindent\textbf{#1:} }{\par}
\ifCLASSINFOpdf
\newcommand{\modecheck}{PDFMODE}
\else
\newcommand{\modecheck}{DVIMODE}
\fi
\title{High-Speed Native Package Inlining}
\author{\IEEEauthorblockN{Ada Lovelace\IEEEauthorrefmark{1}}\IEEEauthorblockA{Analytical Lab}}
\begin{document}
\maketitle
\IEEEPARstart{W}{e} evaluate \sysname in {\em italic} and \modecheck.
Link: \url{https://link.springer.com/article/10.1007%2Fs10732-018-9396-7}.
Math: $\norm{\bm{x}}^2 + \ceil{y} + \mathbbm{1}$.
\begin{comment}
SECRET_DRAFT_COMMENT_MUST_NOT_APPEAR
\end{comment}
\vspace{2mm}
\begin{remarkbox}{Key Observation}
User environments expand cleanly across checkpoints.
\end{remarkbox}
\begin{enumerate}[(a),noitemsep]
\item First sub-claim.
\item Second sub-claim.
\end{enumerate}
\begin{tabular}{lcc}
\hline
\multicolumn{3}{c}{Benchmark Summary} \\
\cline{1-3}
\multirow{2}{*}{Engine} & Speed & Recall \\
 & 9x & 0.90 \\
\hline
\end{tabular}
\end{document}
"#;
        let mut engine = IncrementalEngine::new(&vfs);
        let cold = engine.compile_cold(src.as_bytes(), &vfs);
        let errs: Vec<_> = cold
            .diagnostics
            .iter()
            .filter(|d| d.severity == ferritex_vm::Severity::Error)
            .collect();
        assert!(errs.is_empty(), "unexpected errors: {errs:?}");
        assert!(
            cold.diagnostics.iter().all(|d| d.severity == ferritex_vm::Severity::Approximation),
            "unexpected warnings: {:?}",
            cold.diagnostics
        );

        let mut all_text = String::new();
        for p in engine.pages() {
            for el in &p.elements {
                if let LayoutElement::GlyphRun { text, .. } = el {
                    all_text.push_str(text);
                    all_text.push(' ');
                }
            }
        }
        assert!(all_text.contains("PDFMODE"), "expected \\ifCLASSINFOpdf true branch in: {all_text}");
        assert!(all_text.contains("%2Fs10732"), "expected percent-encoded URL intact in: {all_text}");
        assert!(!all_text.contains("SECRET_DRAFT_COMMENT"), "comment env leaked into: {all_text}");
        assert!(!all_text.contains("noitemsep"), "enumerate options leaked into: {all_text}");
        assert!(all_text.contains("(a)"), "expected (a) enumerate marker in: {all_text}");
        assert!(all_text.contains("Benchmark Summary"), "expected \\multicolumn header in: {all_text}");
        assert!(!all_text.contains("1-3"), "\\cline range leaked into: {all_text}");

        let edited = src.replace("\\vspace{2mm}", "\\vspace{6mm}");
        let inc = engine.compile_incremental(edited.as_bytes(), &vfs);
        assert!(inc.stats.was_incremental);
        let mut oracle = IncrementalEngine::new(&vfs);
        oracle.compile_cold(edited.as_bytes(), &vfs);
        assert_eq!(engine.pages().len(), oracle.pages().len());
        for (a, b) in engine.pages().iter().zip(oracle.pages().iter()) {
            assert_eq!(a.content_hash, b.content_hash);
        }
    }

    #[test]
    fn wave2_arxiv_inlining_math_moving_args_newif_algo2e_and_incremental() {
        let vfs = ferritex_vfs::MemoryVfs::new();
        let mut engine = IncrementalEngine::new(&vfs);
        let src = r#"\documentclass[twocolumn]{IEEEtran}
\usepackage{amsmath,amssymb,algorithm2e,ifthen,tikz,acronym}
\newif\ifcameraready
\camerareadytrue
\newboolean{showextra}
\setboolean{showextra}{true}
\DeclareMathAlphabet{\mathpzc}{OT1}{pzc}{m}{it}
\SetKwInOut{Parameter}{Parameter}
\newacronym{sgd}{SGD}{Stochastic Gradient Descent}
\let\eps\varepsilon
\AtBeginDocument{\newcommand{\hookword}{HOOKOK}}
\title{Convergence of $\alpha/\beta$ Methods}
\author{Alice$^{\dagger}$ and Bob$^{\ast}$}
\begin{document}
\maketitle
\section{Bounds for $\lambda \in \mathbb{R}$ and \texorpdfstring{$\Sigma$}{Sigma}}
\ifcameraready CAMREADY \else DRAFT \fi
\ifthenelse{\boolean{showextra}}{IFTHENOK}{IFTHENBAD}
\makeatletter\@ifundefined{nosuchcommandxyz}{UNDEFOK}{UNDEFBAD}\makeatother
\hookword{} and \acf{sgd} with \underline{underlined text} and $\eps > 0$.\footnote{Recall $v \in Q$ with $\frac{1}{k}$ and $q^\dagger$.}
\begin{IEEEeqnarray}{rCl}
  S^{n-1} &\xrightarrow[\text{sub}]{\iota}& \mathpzc{F}(x) + \Box + \nicefrac{1}{2}
\end{IEEEeqnarray}
\begin{algorithm}[h]
\KwIn{Matrix $A \in \mathbb{R}^{n\times n}$}
\KwOut{Vector $y$}
\Parameter{Step $\eta$}
\For(outer loop){$i = 1$ \KwTo $n$}{
  \eIf{$x_i > 0$}{\Return $x_i$}{y \leftarrow 0}
}
\caption{Fast solver}
\end{algorithm}
\begin{tikzpicture}
\draw[color=black] (0,0) rectangle (1,1);
\draw[color=black,anchor=north west] node at (0.5,0.5) {obs};
\end{tikzpicture}
\clearpage
{\fontsize{9}{11}\selectfont\linespread{1.05}Second page with \acp{sgd} and \vspace{2mm} marker.\qed}
\end{document}
"#;
        let cold = engine.compile_cold(src.as_bytes(), &vfs);
        assert!(
            cold.diagnostics.iter().all(|d| d.severity == ferritex_vm::Severity::Approximation),
            "expected zero errors/warnings, got: {:?}",
            cold.diagnostics
        );

        let mut all_text = String::new();
        for p in engine.pages() {
            for el in &p.elements {
                if let LayoutElement::GlyphRun { text, .. } = el {
                    all_text.push_str(text);
                    all_text.push(' ');
                }
            }
        }
        assert!(all_text.contains("CAMREADY"), "missing \\newif true branch: {all_text}");
        assert!(all_text.contains("IFTHENOK"), "missing \\ifthenelse branch: {all_text}");
        assert!(all_text.contains("UNDEFOK"), "missing \\@ifundefined branch: {all_text}");
        assert!(all_text.contains("HOOKOK"), "missing \\AtBeginDocument hook: {all_text}");
        assert!(all_text.contains("Stochastic Gradient Descent"), "missing \\acf expansion: {all_text}");
        assert!(all_text.contains("SGDs"), "missing \\acp plural on page 2: {all_text}");

        let edited = src.replace("\\vspace{2mm}", "\\vspace{7mm}");
        let inc = engine.compile_incremental(edited.as_bytes(), &vfs);
        assert!(inc.stats.was_incremental);
        let mut oracle = IncrementalEngine::new(&vfs);
        oracle.compile_cold(edited.as_bytes(), &vfs);
        assert_eq!(engine.pages().len(), oracle.pages().len());
        for (a, b) in engine.pages().iter().zip(oracle.pages().iter()) {
            assert_eq!(a.content_hash, b.content_hash);
        }
    }

    #[test]
    fn amsart_llncs_spconf_and_geometry_fidelity_and_incremental_parity() {
        let vfs = MemoryVfs::new();

        // 1. amsart: deferred abstract before \maketitle, uppercase title/author, run-in \subsection,
        //    \address printed at \end{document}, and incremental == cold checkpoint parity.
        let ams_src = r#"\documentclass{amsart}
\title{Spectral Gaps on Graphs}
\author{Jane Doe}
\address{Department of Mathematics, Example Institute}
\begin{document}
\begin{abstract}
We establish sharp bounds.
\end{abstract}
\maketitle
\section{Main Result}
First paragraph text here.
\subsection{Key Lemma}
Inline subsection body text.
\newpage
Second page body paragraph before end addresses.
\end{document}
"#;
        let mut ams_eng = IncrementalEngine::new(&vfs);
        ams_eng.compile_cold(ams_src.as_bytes(), &vfs);
        assert_eq!(ams_eng.pages().len(), 2);
        let mut p1_txt = String::new();
        let mut p2_txt = String::new();
        for el in &ams_eng.pages()[0].elements {
            if let LayoutElement::GlyphRun { text, .. } = el {
                p1_txt.push_str(text);
                p1_txt.push(' ');
            }
        }
        for el in &ams_eng.pages()[1].elements {
            if let LayoutElement::GlyphRun { text, .. } = el {
                p2_txt.push_str(text);
                p2_txt.push(' ');
            }
        }
        assert!(p1_txt.contains("SPECTRAL GAPS ON GRAPHS"), "amsart uppercase title: {p1_txt}");
        assert!(p1_txt.contains("JANE DOE"), "amsart uppercase author: {p1_txt}");
        assert!(p1_txt.contains("Abstract."), "amsart inline Abstract.: {p1_txt}");
        assert!(p1_txt.contains("Key Lemma."), "amsart run-in subsection period: {p1_txt}");
        assert!(
            !p1_txt.contains("DEPARTMENT OF MATHEMATICS"),
            "amsart address must be deferred to end of document: {p1_txt}"
        );
        assert!(
            p2_txt.contains("DEPARTMENT OF MATHEMATICS"),
            "amsart address must appear at end of document on page 2: {p2_txt}"
        );

        let ams_edited = ams_src.replace("Second page body paragraph", "Updated second page body");
        let upd = ams_eng.compile_incremental(ams_edited.as_bytes(), &vfs);
        assert!(upd.stats.was_incremental);
        let mut ams_oracle = IncrementalEngine::new(&vfs);
        ams_oracle.compile_cold(ams_edited.as_bytes(), &vfs);
        assert_eq!(ams_eng.pages().len(), ams_oracle.pages().len());
        for (a, b) in ams_eng.pages().iter().zip(ams_oracle.pages().iter()) {
            assert_eq!(a.content_hash, b.content_hash);
        }

        // 2. spconf on article: switches to 2-column conference geometry.
        let spconf_src = r#"\documentclass{article}
\usepackage{spconf}
\begin{document}
Column one text.
\newpage
Column two text on the same shipped page.
\end{document}
"#;
        let mut sp_eng = IncrementalEngine::new(&vfs);
        sp_eng.compile_cold(spconf_src.as_bytes(), &vfs);
        assert_eq!(
            sp_eng.pages().len(),
            1,
            "spconf two-column mode should place two columns on page 1"
        );

        // 3. VM-executed geometry.sty options, conditional \iffalse skipping, \input{pre},
        //    \geometry accumulation, and subsequent \setlength{\textwidth} override.
        let probe_geom = |vfs: &MemoryVfs, pre: &str| -> HashMap<String, f64> {
            let doc = format!(
                "{pre}\n\\begin{{document}}\n\
                 \\typeout{{G pw=\\the\\paperwidth}}\n\
                 \\typeout{{G ph=\\the\\paperheight}}\n\
                 \\typeout{{G tw=\\the\\textwidth}}\n\
                 \\typeout{{G th=\\the\\textheight}}\n\
                 \\typeout{{G hs=\\the\\hsize}}\n\
                 \\typeout{{G cw=\\the\\columnwidth}}\n\
                 \\typeout{{G cs=\\the\\columnsep}}\n\
                 \\typeout{{G osm=\\the\\oddsidemargin}}\n\
                 \\typeout{{G tm=\\the\\topmargin}}\n\
                 \\typeout{{G pi=\\the\\parindent}}\n\
                 \\typeout{{G bls=\\the\\baselineskip}}\n\
                 Body text.\n\\end{{document}}\n"
            );
            let mut eng = IncrementalEngine::new(vfs);
            let upd = eng.compile_cold(doc.as_bytes(), vfs);
            let mut out = HashMap::new();
            for line in upd.transcript.log().lines() {
                if let Some(rest) = line.strip_prefix("G ") {
                    if let Some((k, v)) = rest.trim().split_once('=') {
                        let v_head = v.split_whitespace().next().unwrap_or(v);
                        if let Some(num) = v_head.strip_suffix("pt") {
                            if let Ok(f) = num.parse::<f64>() {
                                out.insert(k.to_string(), f);
                            }
                        }
                    }
                }
            }
            out
        };

        // Regression test for Probe 4: `\iffalse \usepackage[margin=0.5cm]{geometry} \fi`
        // must NOT alter `article`'s `\hsize = 345.0pt`!
        let g_iffalse = probe_geom(
            &vfs,
            "\\documentclass{article}\n\\iffalse \\usepackage[margin=0.5cm]{geometry} \\fi",
        );
        assert!((g_iffalse["hs"] - 345.0).abs() < 0.05, "iffalse hsize={:?}", g_iffalse);
        assert!((g_iffalse["tw"] - 345.0).abs() < 0.05, "iffalse tw={:?}", g_iffalse);
        assert!((g_iffalse["osm"] - 62.0).abs() < 0.05, "iffalse osm={:?}", g_iffalse);

        // `\input{pre}` containing `\usepackage` and macro-expanded margin works via VM execution.
        let vfs_inc = MemoryVfs::new();
        vfs_inc.insert_file(
            "pre.tex",
            b"\\newcommand{\\mymarg}{1in}\n\\usepackage[margin=\\mymarg]{geometry}\n".to_vec(),
        );
        let g_input = probe_geom(&vfs_inc, "\\documentclass{article}\n\\input{pre}");
        assert!((g_input["tw"] - 469.755).abs() < 0.05, "input tw={:?}", g_input);
        assert!((g_input["th"] - 650.43).abs() < 0.05, "input th={:?}", g_input);
        assert!((g_input["osm"] - 0.0).abs() < 0.05, "input osm={:?}", g_input);
        assert!((g_input["tm"] - (-37.0)).abs() < 0.05, "input tm={:?}", g_input);

        // Subsequent `\setlength{\textwidth}{6in}` overrides earlier `geometry` width while keeping margins.
        let g_override = probe_geom(
            &vfs,
            "\\documentclass[12pt]{article}\n\
             \\usepackage[left=3.5cm, right=2cm, top=3.5cm, bottom=3cm]{geometry}\n\
             \\setlength{\\textwidth}{6in}",
        );
        assert!((g_override["tw"] - 433.62).abs() < 0.05, "override tw={:?}", g_override);
        assert!((g_override["hs"] - 433.62).abs() < 0.05, "override hs={:?}", g_override);
        assert!((g_override["osm"] - 27.315).abs() < 0.05, "override osm={:?}", g_override);
        assert!((g_override["th"] - 610.027).abs() < 0.05, "override th={:?}", g_override);

        // `\geometry{...}` accumulation (`a4paper` + `left/right` + `top` only) matches pdflatex.
        let g_accum = probe_geom(
            &vfs,
            "\\documentclass{article}\\usepackage[a4paper]{geometry}\
             \\geometry{left=3cm,right=2cm}\\geometry{top=2cm}",
        );
        assert!((g_accum["pw"] - 597.508).abs() < 0.05, "accum pw={:?}", g_accum);
        assert!((g_accum["tw"] - 455.244).abs() < 0.05, "accum tw={:?}", g_accum);
        assert!((g_accum["th"] - 686.735).abs() < 0.05, "accum th={:?}", g_accum);

        // Key class profiles + layout packages match pdflatex within 0.1pt.
        for (label, pre, exp_tw, exp_th, exp_hs, exp_bls) in [
            ("article-11pt", "\\documentclass[11pt]{article}", 360.0, 541.40, 360.0, 13.6),
            ("IEEEtran", "\\documentclass{IEEEtran}", 516.0, 696.0, 252.0, 12.0),
            ("IEEEtran-conf", "\\documentclass[conference]{IEEEtran}", 516.0, 672.0, 252.0, 12.0),
            ("ieeeconf", "\\documentclass{ieeeconf}", 505.89, 684.0, 245.718, 12.0),
            ("revtex4-2-1col", "\\documentclass{revtex4-2}", 510.0, 672.0, 510.0, 11.5),
            ("revtex4-2-2col", "\\documentclass[twocolumn]{revtex4-2}", 510.0, 672.0, 246.0, 11.5),
            ("revtex4-2-prep", "\\documentclass[preprint]{revtex4-2}", 468.0, 665.5, 468.0, 21.0),
            ("acmart-1col", "\\documentclass{acmart}", 430.005, 560.0, 430.005, 13.75),
            ("acmart-sigconf", "\\documentclass[sigconf]{acmart}", 506.295, 626.0, 241.148, 11.0),
            ("acmart-sigplan", "\\documentclass[sigplan]{acmart}", 505.89, 646.0, 240.945, 12.0),
            ("elsarticle-5p", "\\documentclass[5p]{elsarticle}", 522.0, 682.0, 252.0, 12.0),
            ("svjour3-2col", "\\documentclass[twocolumn]{svjour3}", 495.0, 665.794, 238.964, 12.5),
            ("aa", "\\documentclass{aa}", 523.531, 705.0, 256.075, 11.0),
            ("mnras", "\\documentclass{mnras}", 508.0, 682.0, 244.0, 11.0),
            ("iopart-12pt", "\\documentclass[12pt]{iopart}", 446.4, 672.0, 446.4, 16.0),
            ("aastex63", "\\documentclass{aastex63}", 513.117, 657.319, 513.117, 12.5),
            ("icml2020", "\\documentclass{article}\\usepackage{icml2020}", 487.823, 650.43, 234.878, 12.0),
            ("cvpr", "\\documentclass{article}\\usepackage{cvpr}", 496.856, 641.396, 237.136, 12.0),
            ("acl2016", "\\documentclass[11pt]{article}\\usepackage{acl2016}", 455.244, 702.783, 219.086, 13.6),
            ("coling2016", "\\documentclass[11pt]{article}\\usepackage{coling2016}", 455.244, 702.783, 455.244, 13.6),
            ("interspeech", "\\documentclass[a4paper]{article}\\usepackage{INTERSPEECH2020}", 483.697, 668.640, 227.622, 10.45),
            ("jheppub", "\\documentclass[a4paper,11pt]{article}\\usepackage{jheppub}", 430.206, 639.323, 430.206, 14.96),
            ("setspace-12pt", "\\documentclass[12pt]{article}\\usepackage{setspace}\\doublespacing", 390.0, 548.5, 390.0, 23.997),
        ] {
            let g = probe_geom(&vfs, pre);
            assert!((g["tw"] - exp_tw).abs() < 0.1, "{label} tw: got {:?}, exp {exp_tw}", g.get("tw"));
            assert!((g["th"] - exp_th).abs() < 0.1, "{label} th: got {:?}, exp {exp_th}", g.get("th"));
            assert!((g["hs"] - exp_hs).abs() < 0.1, "{label} hs: got {:?}, exp {exp_hs}", g.get("hs"));
            assert!((g["bls"] - exp_bls).abs() < 0.1, "{label} bls: got {:?}, exp {exp_bls}", g.get("bls"));
        }
    }

    #[test]
    fn mid_paragraph_spanning_floats_preserve_twocolumn_hsize_and_continuity() {
        let vfs = MemoryVfs::new();
        let make_doc = |extra_word: &str| -> String {
            format!(
                r#"\documentclass[10pt,journal,cspaper,compsoc]{{IEEEtran}}
\begin{{document}}
\noindent\textbf{{Estimation of integral images:}}
We show that good quality {extra_word} estimates of integral images can be obtained using our framework across many test images in column one before the float.
\begin{{table*}}
\centering
\begin{{tabular}}{{|l|l|l|l|}}
\hline
Method & ReFInE & RG-CoSamP & Gain \\ \hline
RSNR in dB & 38.95 & -16.76 & +55.71 \\ \hline
\end{{tabular}}
\caption{{Comparison of average RSNR and time for recovered integral image estimates obtained using our method with RG-CoSamP across full two-column textwidth.}}
\end{{table*}}
The average RSNR for recovered integral image estimates continues right after end table star on the exact same paragraph without breaking column width or colliding into column two.
\begin{{figure*}}[ht!]
\centering
\rule{{320pt}}{{24pt}}
\caption{{Wide spanning figure box across both columns with a long caption verifying full textwidth formatting inside the float group.}}
\end{{figure*}}
Image-wise RSNR plots also continue in the same column-one paragraph without indentation or width corruption.

Second paragraph in column one after an explicit blank line, followed by filler text so both incremental and parallel checks have clean multi-page structure.
\end{{document}}
"#
            )
        };

        let doc_v1 = make_doc("baseline");
        let mut engine = IncrementalEngine::new(&vfs);
        let upd = engine.compile_cold(doc_v1.as_bytes(), &vfs);
        assert!(
            upd.diagnostics
                .iter()
                .all(|d| d.severity != ferritex_vm::Severity::Error),
            "unexpected errors: {:?}",
            upd.diagnostics
        );
        assert!(engine.pages().len() >= 2, "expected spanning floats on page 2");

        // `cspaper`: 7.875in x 10.75in = 569.12624pt x 776.9025pt (`567 x 774 bp`).
        let p1 = &engine.pages()[0];
        assert!((p1.page_width.to_pt_f64() - 569.126).abs() < 0.05, "pw={}", p1.page_width.to_pt_f64());
        assert!((p1.page_height.to_pt_f64() - 776.903).abs() < 0.05, "ph={}", p1.page_height.to_pt_f64());

        // Column 1 ends at `hoffset + columnwidth` = `25.596pt + 252.945pt = 278.541pt`.
        // Every glyph run on page 1 (which has only Column 1 body text) must stay <= 280pt!
        let col1_limit_pt = 280.0;
        let mut saw_continuation_unindented = false;
        let mut body_lines: Vec<(i32, f64, f64, String)> = Vec::new();
        for el in &p1.elements {
            if let LayoutElement::GlyphRun {
                x,
                baseline_y,
                width,
                text,
                ..
            } = el
            {
                if baseline_y.to_pt_f64() < 30.0 {
                    continue; // running header/page number
                }
                let right_pt = (*x + *width).to_pt_f64();
                assert!(
                    right_pt <= col1_limit_pt,
                    "mid-paragraph float clobbered Column 1 \\hsize! `{text}` reached x_end={right_pt:.2}pt (> {col1_limit_pt}pt)"
                );
                body_lines.push((baseline_y.sp(), x.to_pt_f64(), right_pt, text.clone()));
            }
        }
        assert!(!body_lines.is_empty());
        // Verify "The average" did NOT start an indented new paragraph (`x ≈ 25.6 + 14.3 = 39.9pt`),
        // whereas "Second" (after the blank line) DID get `\parindent` (`~39.9pt`).
        let mut second_par_x = None;
        for &(_, x_pt, _, ref txt) in &body_lines {
            if txt.contains("The") || txt.contains("average") {
                saw_continuation_unindented = true;
                assert!(
                    (x_pt - 39.9).abs() > 2.0,
                    "continuation after mid-paragraph table* must not start an indented paragraph (x={x_pt:.2}pt)"
                );
            }
            if txt.starts_with("Second") {
                second_par_x = Some(x_pt);
            }
        }
        assert!(saw_continuation_unindented);
        assert!(
            second_par_x.is_some_and(|x| (x - 39.9).abs() < 1.5),
            "expected indented second paragraph at ~39.9pt, got {second_par_x:?}"
        );

        // Page 2 holds the spanning `table*` and `figure*`, whose captions span > 400pt (`\textwidth = 517.935pt`).
        let p2_max_right = engine.pages()[1]
            .elements
            .iter()
            .filter_map(|el| match el {
                LayoutElement::GlyphRun { x, width, baseline_y, .. } if baseline_y.to_pt_f64() > 30.0 => {
                    Some((*x + *width).to_pt_f64())
                }
                _ => None,
            })
            .fold(0.0_f64, f64::max);
        assert!(
            p2_max_right > 450.0,
            "spanning table*/figure* caption on page 2 should span full textwidth, got max_x={p2_max_right:.2}pt"
        );

        // Incremental == cold after editing the enclosing paragraph.
        let doc_v2 = make_doc("updated_incremental");
        let inc = engine.compile_incremental(doc_v2.as_bytes(), &vfs);
        assert!(inc.stats.was_incremental);
        let mut cold = IncrementalEngine::new(&vfs);
        cold.compile_cold_serial(doc_v2.as_bytes(), &vfs);
        assert_eq!(engine.pages().len(), cold.pages().len());
        for (i, (a, b)) in engine.pages().iter().zip(cold.pages()).enumerate() {
            assert_eq!(a.content_hash, b.content_hash, "page {} diverged", i + 1);
        }
    }

    #[test]
    fn baselinestretch_def_renewcommand_and_linespread_unify_across_size_switches() {
        let vfs = MemoryVfs::new();
        for (tag, stretch_cmd) in [
            ("renewcommand", "\\renewcommand{\\baselinestretch}{1.5}"),
            ("def", "\\def\\baselinestretch{1.5}"),
            ("linespread", "\\linespread{1.5}"),
        ] {
            let doc = format!(
                "\\documentclass[12pt]{{article}}\n\
                 {stretch_cmd}\n\
                 \\begin{{document}}\n\
                 \\typeout{{B beg=\\the\\baselineskip|nbls=\\the\\normalbaselineskip}}\n\
                 \\normalsize\\normalsize\\selectfont\n\
                 \\typeout{{B norm=\\the\\baselineskip}}\n\
                 {{\\small\\typeout{{B sml=\\the\\baselineskip}}}}\n\
                 {{\\footnotesize\\typeout{{B foot=\\the\\baselineskip}}}}\n\
                 {{\\large\\typeout{{B lrg=\\the\\baselineskip}}}}\n\
                 {{\\renewcommand{{\\baselinestretch}}{{1.0}}\\selectfont\\typeout{{B grp1=\\the\\baselineskip}}}}\n\
                 \\typeout{{B after=\\the\\baselineskip}}\n\
                 Paragraph text.\n\\end{{document}}\n"
            );
            let mut eng = IncrementalEngine::new(&vfs);
            eng.max_print_line = 10_000;
            let upd = eng.compile_cold(doc.as_bytes(), &vfs);
            let lines: Vec<String> = upd
                .transcript
                .terminal()
                .lines()
                .map(str::trim)
                .filter(|l| l.starts_with("B "))
                .map(ToOwned::to_owned)
                .collect();
            let expected = [
                "B beg=21.75pt|nbls=21.75pt",
                "B norm=21.75pt",
                "B sml=20.40001pt",
                "B foot=18.0pt",
                "B lrg=27.0pt",
                "B grp1=14.5pt",
                "B after=21.75pt",
            ];
            assert_eq!(lines, expected, "mismatch for {tag}");
        }

        // Verify non-standard class nominal baselineskip (`acmart` = 13.75pt) and `setspace`
        // `\doublespacing` (12pt = 23.99748pt) survive repeated `\normalsize` without clobbering
        // or double-multiplying.
        for (label, src, want) in [
            (
                "acmart-normalsize",
                "\\documentclass{acmart}\\begin{document}\\normalsize\\typeout{C \\the\\baselineskip}x\\end{document}",
                "C 13.75pt",
            ),
            (
                "setspace-normalsize",
                "\\documentclass[12pt]{article}\\usepackage{setspace}\\doublespacing\\begin{document}\\normalsize\\typeout{C \\the\\baselineskip}x\\end{document}",
                "C 23.99748pt",
            ),
        ] {
            let mut eng = IncrementalEngine::new(&vfs);
            eng.max_print_line = 10_000;
            let upd = eng.compile_cold(src.as_bytes(), &vfs);
            let got: Vec<&str> = upd
                .transcript
                .terminal()
                .lines()
                .map(str::trim)
                .filter(|l| l.starts_with("C "))
                .collect();
            assert_eq!(got, vec![want], "mismatch for {label}");
        }
    }

    #[test]
    fn ieeetran_cspaper_compsoc_and_draft_modes_match_pdflatex_registers() {
        let vfs = MemoryVfs::new();
        let probe = |opts: &str| -> HashMap<String, f64> {
            let doc = format!(
                "\\documentclass[{opts}]{{IEEEtran}}\n\
                 \\begin{{document}}\n\
                 \\typeout{{R pw=\\the\\paperwidth}}\n\
                 \\typeout{{R ph=\\the\\paperheight}}\n\
                 \\typeout{{R tw=\\the\\textwidth}}\n\
                 \\typeout{{R th=\\the\\textheight}}\n\
                 \\typeout{{R cw=\\the\\columnwidth}}\n\
                 \\typeout{{R cs=\\the\\columnsep}}\n\
                 \\typeout{{R bls=\\the\\baselineskip}}\n\
                 \\typeout{{R ts=\\the\\topskip}}\n\
                 \\typeout{{R pi=\\the\\parindent}}\n\
                 \\typeout{{R osm=\\the\\oddsidemargin}}\n\
                 \\typeout{{R tm=\\the\\topmargin}}\n\
                 \\typeout{{R hh=\\the\\headheight}}\n\
                 \\typeout{{R hs=\\the\\headsep}}\n\
                 \\typeout{{R fs=\\the\\footskip}}\n\
                 \\typeout{{R fsz=\\csname f@size\\endcsname pt}}\n\
                 {{\\small\\typeout{{R sml=\\the\\baselineskip}}}}\n\
                 {{\\footnotesize\\typeout{{R foot=\\the\\baselineskip}}}}\n\
                 Body.\n\\end{{document}}\n"
            );
            let mut eng = IncrementalEngine::new(&vfs);
            eng.max_print_line = 10_000;
            let upd = eng.compile_cold(doc.as_bytes(), &vfs);
            let mut out = HashMap::new();
            for line in upd.transcript.terminal().lines() {
                if let Some(rest) = line.trim().strip_prefix("R ") {
                    if let Some((k, v)) = rest.split_once('=') {
                        if let Some(num) = v.trim().strip_suffix("pt") {
                            if let Ok(f) = num.trim().parse::<f64>() {
                                out.insert(k.to_string(), f);
                            }
                        }
                    }
                }
            }
            out
        };

        // Ground-truth register table measured directly from TeX Live `pdflatex` (`IEEEtran.cls` V1.8b):
        // (opts, pw, ph, tw, th, cw, cs, bls, ts, pi, osm, tm, hs, fs, fsz, sml_bls, foot_bls)
        let cases: &[(&str, [f64; 16])] = &[
            (
                "10pt,journal,cspaper,compsoc",
                [
                    569.12624, 776.9025, 517.935, 706.5793, 252.94499, 12.045, 11.58327, 11.58327,
                    14.30342, -46.67438, -59.6145, 6.69788, 19.1765, 9.53561, 10.03749, 9.03374,
                ],
            ),
            (
                "12pt,journal,compsoc",
                [
                    614.295, 794.96999, 517.935, 708.245, 252.94499, 12.045, 14.45398, 14.45398,
                    18.06749, -24.09, -54.08456, 8.45543, 23.45547, 12.045, 12.045, 10.53937,
                ],
            ),
            (
                "10pt,conference,cspaper,compsoc",
                [
                    569.12624, 776.9025, 460.72124, 629.55139, 221.32687, 18.06749, 11.24199,
                    11.24199, 15.05623, -18.06749, -44.49448, 30.54504, 41.18797, 10.03749,
                    10.03749, 9.03374,
                ],
            ),
            (
                "10pt,draft,onecolumn",
                [
                    614.295, 794.96999, 469.75502, 660.0, 469.75502, 12.0, 18.0, 12.0, 10.0, 0.0,
                    -47.40071, 26.87326, 38.27646, 10.0, 15.0, 13.5,
                ],
            ),
            (
                "11pt,draftcls,onecolumn",
                [
                    614.295, 794.96999, 469.75502, 655.84505, 469.75502, 12.0, 20.07689, 13.3846,
                    11.0, 0.0, -45.90295, 26.98643, 39.88246, 11.0, 18.0, 15.75,
                ],
            ),
            (
                "12pt,draftclsnofoot,onecolumn",
                [
                    614.295, 794.96999, 469.75502, 661.19968, 469.75502, 12.0, 20.87999, 13.92,
                    12.0, 0.0, -47.32889, 25.6931, 38.67303, 12.0, 18.0, 15.75,
                ],
            ),
            (
                "12pt,draftclsnofoot",
                [
                    614.295, 794.96999, 469.75502, 661.19968, 228.8775, 12.0, 20.87999, 13.92,
                    12.0, 0.0, -47.32889, 25.6931, 38.67303, 12.0, 18.0, 15.75,
                ],
            ),
            (
                "12pt,draftcls,a4paper,onecolumn",
                [
                    597.50787, 845.04684, 452.9679, 702.95966, 452.9679, 12.0, 20.87999, 13.92,
                    12.0, 0.0, -45.24966, 27.77231, 40.75226, 12.0, 18.0, 15.75,
                ],
            ),
            (
                "10pt,compsoc,draftcls,onecolumn",
                [
                    614.295, 794.96999, 469.75502, 654.45432, 469.75502, 12.045, 17.3749, 11.58327,
                    14.30342, 0.0, -24.51826, 6.69788, 19.1765, 9.53561, 15.05623, 13.5506,
                ],
            ),
        ];

        let keys = [
            "pw", "ph", "tw", "th", "cw", "cs", "bls", "ts", "pi", "osm", "tm", "hs", "fs", "fsz",
            "sml", "foot",
        ];
        for (opts, want) in cases {
            let got = probe(opts);
            assert!((got["hh"] - 12.0).abs() < 0.02, "{opts} hh={:?}", got.get("hh"));
            for (k, &exp) in keys.iter().zip(want.iter()) {
                let g = *got
                    .get(*k)
                    .unwrap_or_else(|| panic!("{opts}: missing key {k} in {got:?}"));
                assert!(
                    (g - exp).abs() <= 0.02,
                    "IEEEtran [{opts}] {k}: pdflatex {exp:.5} != ferritex {g:.5}"
                );
            }
        }
    }
}
