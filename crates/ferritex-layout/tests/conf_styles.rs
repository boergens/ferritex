use ferritex_core::{extract_pdf_page_form, inspect_graphic_bytes, FontStyle, Scaled};
use ferritex_layout::{IncrementalEngine, LayoutElement};
use ferritex_vfs::MemoryVfs;

fn page_glyphs(
    engine: &IncrementalEngine,
    page_idx: usize,
) -> Vec<(Scaled, Scaled, &str, FontStyle, Scaled)> {
    engine.pages()[page_idx]
        .elements
        .iter()
        .filter_map(|el| match el {
            LayoutElement::GlyphRun {
                x,
                baseline_y,
                text,
                font,
                ..
            } => Some((*x, *baseline_y, text.as_str(), font.style, font.size_sp)),
            _ => None,
        })
        .collect()
}

fn page_rules(engine: &IncrementalEngine, page_idx: usize) -> Vec<(Scaled, Scaled, Scaled, Scaled)> {
    engine.pages()[page_idx]
        .elements
        .iter()
        .filter_map(|el| match el {
            LayoutElement::Rule {
                x,
                top_y,
                width,
                height,
                ..
            } => Some((*x, *top_y, *width, *height)),
            _ => None,
        })
        .collect()
}

#[test]
fn neurips_and_legacy_nips_layout_author_grid_rules_preprint_and_incremental_parity() {
    let vfs = MemoryVfs::new();
    let make_doc = |word: &str| {
        format!(
            r#"\documentclass[preprint]{{article}}
\usepackage[nonatbib]{{neurips_2020}}
\title{{Multi-source Domain Adaptation via Optimal Transport}}
\author{{
  Rosanna Turrisi \\
  Istituto Italiano di Tecnologia \\
  \texttt{{trrrnn@unife.it}}
  \And
  R\'emi Flamary \\
  Universit\'e C\^ote d'Azur \\
  \texttt{{remi.flamary@unice.fr}}
  \AND
  Alain Rakotomamonjy \\
  Criteo AI Lab \\
  \texttt{{alain@univ-rouen.fr}}
  \And
  Massimiliano Pontil \\
  University College London \\
  \texttt{{m.pontil@iit.it}}
}}
\begin{{document}}
\maketitle
\begin{{abstract}}
We study {word} domain adaptation across multiple labelled source distributions.
\end{{abstract}}
\section{{Introduction}}
First paragraph without indentation separated by NeurIPS parskip.

Second paragraph testing vertical parskip spacing.

\paragraph{{Notations}}

We let $\mathcal{{X}}$ denote the input space on the same run-in line.
\newpage
Second page body text for incremental parity verification.
\end{{document}}
"#
        )
    };

    let v1 = make_doc("initial");
    let v2 = make_doc("updated");
    let mut engine = IncrementalEngine::new(&vfs);
    let res = engine.compile_cold(v1.as_bytes(), &vfs);
    let errs: Vec<_> = res
        .diagnostics
        .iter()
        .filter(|d| d.severity == ferritex_vm::Severity::Error)
        .collect();
    assert!(errs.is_empty(), "errors: {errs:?}");
    assert_eq!(engine.pages().len(), 2);

    let p1 = &engine.pages()[0];
    // US Letter page (`614.295 x 794.97 pt`).
    assert!((p1.page_width.to_pt_f64() - 614.295).abs() < 0.5);
    assert!((p1.page_height.to_pt_f64() - 794.97).abs() < 0.5);

    // Must have `4pt` top title bar and `1pt` bottom title bar spanning `5.5in = 397.485pt`.
    let rules = page_rules(&engine, 0);
    let has_4pt = rules.iter().any(|&(_, _, w, h)| {
        (w.to_pt_f64() - 397.485).abs() < 1.0 && (h.to_pt_f64() - 4.0).abs() < 0.1
    });
    let has_1pt = rules.iter().any(|&(_, _, w, h)| {
        (w.to_pt_f64() - 397.485).abs() < 1.0 && (h.to_pt_f64() - 1.0).abs() < 0.1
    });
    assert!(has_4pt && has_1pt, "expected 4pt & 1pt title rules, got {rules:?}");

    let glyphs = page_glyphs(&engine, 0);
    let all_txt: String = glyphs.iter().map(|g| g.2).collect::<Vec<_>>().join(" ");
    assert!(!all_txt.contains("ferritex"), "leaked internal macro token: {all_txt}");
    assert!(!all_txt.contains('\u{00f8}'), "OT1 char28 leaked: {all_txt}");
    assert!(all_txt.contains("Preprint. Under review."), "missing preprint notice: {all_txt}");
    assert!(!all_txt.contains("2026"), "\\today date must be suppressed in NeurIPS: {all_txt}");

    let find_g = |needle: &str| {
        glyphs
            .iter()
            .copied()
            .find(|g| g.2.contains(needle))
            .unwrap_or_else(|| panic!("missing `{needle}` in {glyphs:?}"))
    };
    let g_rosanna = find_g("Rosanna");
    let g_flamary = find_g("Flamary");
    let g_alain = find_g("Alain");
    let g_pontil = find_g("Pontil");
    let g_email = find_g("trrrnn@unife.it");
    // Row 1 (`\And` side-by-side): same baseline Y, Rosanna left of Flamary, Bold names.
    assert_eq!(g_rosanna.3, FontStyle::Bold);
    assert_eq!(g_flamary.3, FontStyle::Bold);
    assert_eq!(g_email.3, FontStyle::Typewriter);
    assert!((g_rosanna.1.to_pt_f64() - g_flamary.1.to_pt_f64()).abs() < 0.5);
    assert!(g_rosanna.0 + Scaled::from_pt_int(80) < g_flamary.0);
    // Row 2 (`\AND` forced new row): lower baseline Y, Alain left of Pontil.
    assert!(g_alain.1 > g_rosanna.1 + Scaled::from_pt_int(30));
    assert!((g_alain.1.to_pt_f64() - g_pontil.1.to_pt_f64()).abs() < 0.5);
    assert!(g_alain.0 + Scaled::from_pt_int(80) < g_pontil.0);

    // Run-in `\paragraph{Notations}` shares baseline with `denote`.
    let g_notations = find_g("Notations");
    let g_denote = find_g("denote");
    assert_eq!(g_notations.3, FontStyle::Bold);
    assert!(
        (g_notations.1.to_pt_f64() - g_denote.1.to_pt_f64()).abs() < 0.5,
        "expected run-in paragraph on one line: {:?} vs {:?}",
        g_notations,
        g_denote
    );

    // Incremental == cold parity!
    let _ = engine.compile_incremental(v2.as_bytes(), &vfs);
    let mut oracle = IncrementalEngine::new(&vfs);
    oracle.compile_cold(v2.as_bytes(), &vfs);
    assert_eq!(engine.pages().len(), oracle.pages().len());
    for (a, b) in engine.pages().iter().zip(oracle.pages().iter()) {
        assert_eq!(a.content_hash, b.content_hash);
    }

    // Legacy `nips12submit_e` (`nips1*` prefix) must also activate NeurIPS/NIPS `5.5in` profile!
    let nips12_src = br#"\documentclass{article}
\usepackage{nips12submit_e,times}
\title{Legacy NIPS 2012 Submission Style}
\author{Tianxing He \\ SJTU \And Yu Zhang \\ MIT \And Jasha Droppo \\ MSR \And Kai Yu \\ SJTU}
\nipsfinalcopy
\begin{document}
\maketitle
\section{Introduction}
Body text.
\end{document}
"#;
    let mut eng12 = IncrementalEngine::new(&vfs);
    eng12.compile_cold(nips12_src, &vfs);
    let rules12 = page_rules(&eng12, 0);
    assert!(
        rules12
            .iter()
            .any(|&(_, _, w, h)| (w.to_pt_f64() - 397.485).abs() < 1.0 && (h.to_pt_f64() - 4.0).abs() < 0.1),
        "nips12submit_e did not apply 5.5in ruled title: {rules12:?}"
    );
}

#[test]
fn arxiv_sty_renders_2pt_rules_smallcaps_title_today_date_and_cdot_keywords() {
    let vfs = MemoryVfs::new();
    let src = br#"\documentclass{article}
\usepackage{arxiv}
\title{NILM as a regression problem}
\author{Daniel Precioso \\ Univ \And David Gomez\thanks{On leave.} \\ Univ}
\begin{document}
\maketitle
\begin{abstract}
Non-intrusive load monitoring abstract text.
\end{abstract}
\keywords{Time series \and Deep Learning \and Smart Meters}
\section{Introduction}
Body paragraph.
\end{document}
"#;
    let mut engine = IncrementalEngine::new(&vfs);
    let res = engine.compile_cold(src, &vfs);
    assert!(res
        .diagnostics
        .iter()
        .all(|d| d.severity != ferritex_vm::Severity::Error));

    // `6.5in = 469.755pt` full-width `2pt` top and bottom rules.
    let rules = page_rules(&engine, 0);
    let two_pt_rules = rules
        .iter()
        .filter(|&&(_, _, w, h)| {
            (w.to_pt_f64() - 469.755).abs() < 1.0 && (h.to_pt_f64() - 2.0).abs() < 0.1
        })
        .count();
    assert_eq!(two_pt_rules, 2, "expected two 2pt 6.5in title rules, got {rules:?}");

    let glyphs = page_glyphs(&engine, 0);
    // Small-caps title: `NILM` at `17.28pt`, `REGRESSION` uppercased at `~13.82pt` (`800` permille).
    assert!(glyphs
        .iter()
        .any(|g| g.2.contains("NILM") && (g.4.to_pt_f64() - 17.28).abs() < 0.2));
    assert!(glyphs
        .iter()
        .any(|g| g.2.contains("REGRESSION") && (g.4.to_pt_f64() - 13.82).abs() < 0.3));
    // `\today` date is shown (`2026`), `Keywords` is BoldItalic, and `\and` rendered math middle dots.
    let all_txt: String = glyphs.iter().map(|g| g.2).collect::<Vec<_>>().join(" ");
    assert!(all_txt.contains("2026"), "expected \\today date in arxiv.sty: {all_txt}");
    assert!(glyphs
        .iter()
        .any(|g| g.2.contains("Keywords") && g.3 == FontStyle::BoldItalic));
    let math_sym_dots = glyphs
        .iter()
        .filter(|g| g.3 == FontStyle::MathSymbol)
        .count();
    assert!(math_sym_dots >= 2, "expected \\cdot separators in \\keywords: {glyphs:?}");
}

#[test]
fn interspeech_and_pdf_rotate90_render_9pt_twocol_email_and_upright_figure() {
    let vfs = MemoryVfs::new();
    // Minimal valid PDF with `/MediaBox [0 0 100 400]` and `/Rotate 90` (landscape after rotation!).
    let rotated_pdf = b"%PDF-1.4\n\
1 0 obj << /Type /Catalog /Pages 2 0 R >> endobj\n\
2 0 obj << /Type /Pages /Kids [3 0 R] /Count 1 >> endobj\n\
3 0 obj << /Type /Page /Parent 2 0 R /MediaBox [0 0 100 400] /Rotate 90 /Contents 4 0 R >> endobj\n\
4 0 obj << /Length 18 >>\nstream\n0 0 100 400 re S\nendstream\nendobj\n\
%%EOF\n";
    let meta = inspect_graphic_bytes(rotated_pdf).expect("inspect rotated PDF");
    assert!(
        meta.natural_width.sp() > meta.natural_height.sp() * 3,
        "expected /Rotate 90 to swap natural width/height, got w={:?} h={:?}",
        meta.natural_width,
        meta.natural_height
    );
    let form = extract_pdf_page_form(rotated_pdf).expect("extract rotated PDF form");
    assert!((form.bbox_bp[2] - 400.0).abs() < 0.1 && (form.bbox_bp[3] - 100.0).abs() < 0.1);
    assert!(String::from_utf8_lossy(&form.content_stream).starts_with("q 0 -1 1 0"));

    vfs.insert_file("flow.pdf", &rotated_pdf[..]);
    let src = br#"\documentclass[a4paper]{article}
\usepackage{graphicx}
\usepackage{INTERSPEECH2018}
\title{Improved Speaker-Dependent Separation for CHiME-5}
\name{Jian Wu$^{1,2^*}$, Yong Xu$^3$}
\address{$^1$Northwestern Polytechnical University \\ $^2$Tencent AI Lab \thanks{$^*$ Work done during internship.}}
\email{\{jianwu,lxie\}@nwpu-aslp.org}
\begin{document}
\maketitle
\begin{abstract}
Speaker-aware speech separation abstract text.
\end{abstract}
\noindent\textbf{Index Terms}: speech separation, beamforming
\section{Introduction}
Body text in 9pt two-column layout referencing \cite{hershey2016}.
\begin{figure}[h]
\centering
\includegraphics[width=0.45\textwidth]{flow.pdf}
\caption{Rotated flow chart}
\end{figure}
\subsection{Data processing}
Subsection text.
\begin{thebibliography}{9}
\bibitem{hershey2016} J. Hershey et al., Deep clustering, ICASSP 2016.
\end{thebibliography}
\end{document}
"#;
    let mut engine = IncrementalEngine::new(&vfs);
    let res = engine.compile_cold(src, &vfs);
    assert!(res
        .diagnostics
        .iter()
        .all(|d| d.severity != ferritex_vm::Severity::Error));
    assert_eq!(
        engine.pages().len(),
        1,
        "rotated figure must fit compactly on page 1 instead of blowing up to an extra page"
    );

    let p1 = &engine.pages()[0];
    // A4 (`597.51 x 845.05 pt`).
    assert!((p1.page_width.to_pt_f64() - 597.51).abs() < 0.5);
    assert!((p1.page_height.to_pt_f64() - 845.05).abs() < 0.5);

    let glyphs = page_glyphs(&engine, 0);
    // `\name` Italic `12pt`, `\address` Roman `12pt`, `\email` Typewriter `9pt` unescaped!
    assert!(glyphs
        .iter()
        .any(|g| g.2.contains("Jian") && g.3 == FontStyle::Italic && (g.4.to_pt_f64() - 12.0).abs() < 0.2));
    assert!(glyphs
        .iter()
        .any(|g| g.2.contains("Northwestern") && g.3 == FontStyle::Roman && (g.4.to_pt_f64() - 12.0).abs() < 0.2));
    assert!(glyphs.iter().any(|g| {
        g.2.contains("{jianwu,lxie}@nwpu-aslp.org")
            && g.3 == FontStyle::Typewriter
            && (g.4.to_pt_f64() - 9.0).abs() < 0.2
    }));
    // Body in `9pt`, numbered `1.  Introduction` and `2.  References` (with `\eightpt` `8pt` bibitem).
    assert!(glyphs
        .iter()
        .any(|g| g.2.contains("referencing") && (g.4.to_pt_f64() - 9.0).abs() < 0.2));
    assert!(glyphs
        .iter()
        .any(|g| g.2.contains("Hershey") && (g.4.to_pt_f64() - 8.0).abs() < 0.2));
    let all_txt: String = glyphs.iter().map(|g| g.2).collect::<Vec<_>>().join(" ");
    assert!(all_txt.contains("1.") && all_txt.contains("Introduction"));
    assert!(all_txt.contains("2.") && all_txt.contains("References"));
}

#[test]
fn spconf_locata_renders_twoauthors_side_by_side_and_uppercase_headings() {
    let vfs = MemoryVfs::new();
    let src = br#"\documentclass{article}
\usepackage{locata}
\title{Intensity Particle Flow Filter for Audio Tracking}
\twoauthors
  {Yang Liu, Wenwu Wang}
  {University of Surrey \\ Guildford, UK}
  {Volkan Kilic}
  {Izmir Katip Celebi University \\ Izmir, Turkey}
\begin{document}
\ninept
\maketitle
\begin{abstract}
Particle flow filtering abstract.
\end{abstract}
\begin{keywords}
LOCATA, SMC-PHD, particle flow.
\end{keywords}
\section{Introduction}
Two-column 9pt body text \cite{yeo2015}.
\begin{thebibliography}{9}
\bibitem{yeo2015} H.-S. Yeo et al., Hand tracking, 2015.
\end{thebibliography}
\end{document}
"#;
    let mut engine = IncrementalEngine::new(&vfs);
    let res = engine.compile_cold(src, &vfs);
    assert!(res
        .diagnostics
        .iter()
        .all(|d| d.severity != ferritex_vm::Severity::Error));

    let glyphs = page_glyphs(&engine, 0);
    let all_txt: String = glyphs.iter().map(|g| g.2).collect::<Vec<_>>().join(" ");
    assert!(all_txt.contains("LOCATA Challenge Workshop"));
    assert!(all_txt.contains("INTENSITY") && all_txt.contains("TRACKING"));
    assert!(all_txt.contains("1.") && all_txt.contains("INTRODUCTION"));
    assert!(all_txt.contains("2.") && all_txt.contains("REFERENCES"));
    assert!(glyphs
        .iter()
        .any(|g| g.2.contains("Index") && g.3 == FontStyle::BoldItalic));

    let g_yang = glyphs.iter().find(|g| g.2.contains("Yang")).unwrap();
    let g_volkan = glyphs.iter().find(|g| g.2.contains("Volkan")).unwrap();
    let g_surrey = glyphs.iter().find(|g| g.2.contains("Surrey")).unwrap();
    assert_eq!(g_yang.3, FontStyle::Italic);
    assert_eq!(g_volkan.3, FontStyle::Italic);
    assert_eq!(g_surrey.3, FontStyle::Roman);
    assert!(
        (g_yang.1.to_pt_f64() - g_volkan.1.to_pt_f64()).abs() < 0.5,
        "\\twoauthors names must sit on the same baseline: {g_yang:?} vs {g_volkan:?}"
    );
    assert!(
        g_yang.0 + Scaled::from_pt_int(150) < g_volkan.0,
        "\\twoauthors columns must be side-by-side: {g_yang:?} vs {g_volkan:?}"
    );
}

#[test]
fn acl_shared_affiliation_and_citename_citations_and_incremental_parity() {
    let vfs = MemoryVfs::new();
    let make_doc = |adj: &str| {
        format!(
            r#"\documentclass[11pt]{{article}}
\usepackage{{acl2016}}
\usepackage{{times}}
\aclfinalcopy
\addtolength\titlebox{{-.55in}}
\title{{Language to Logical Form with Neural Attention}}
\author{{Li Dong \and Mirella Lapata \\
  School of Informatics, University of Edinburgh \\
  {{\tt li.dong@ed.ac.uk}}, {{\tt mlap@inf.ed.ac.uk}}}}
\date{{}}
\begin{{document}}
\maketitle
\begin{{abstract}}
We present a {adj} attention-enhanced encoder-decoder model.
\end{{abstract}}
\section{{Introduction}}
Syntactic parsing \cite{{vinyals2015}}, multi-cite \cite{{cho2014,sutskever2014}},
textual \newcite{{woods1973}}, and year-only \shortcite{{vinyals2015}}.
\clearpage
\begin{{thebibliography}}{{}}
\bibitem[\protect\citename{{Cho et al.}}2014]{{cho2014}}
Kyunghyun Cho et al. 2014. Learning phrase representations.
\bibitem[\protect\citename{{Sutskever et al.}}2014]{{sutskever2014}}
Ilya Sutskever et al. 2014. Sequence to sequence learning.
\bibitem[\protect\citename{{Vinyals et al.}}2015a]{{vinyals2015}}
Oriol Vinyals et al. 2015a. Grammar as a foreign language.
\bibitem[\protect\citename{{Woods, }}1973]{{woods1973}}
W. A. Woods. 1973. Progress in natural language understanding.
\end{{thebibliography}}
\end{{document}}
"#
        )
    };

    let v1 = make_doc("general");
    let v2 = make_doc("scalable");
    let mut engine = IncrementalEngine::new(&vfs);
    let res = engine.compile_cold(v1.as_bytes(), &vfs);
    assert!(res
        .diagnostics
        .iter()
        .all(|d| d.severity != ferritex_vm::Severity::Error));
    assert_eq!(engine.pages().len(), 2);

    let g_p1 = page_glyphs(&engine, 0);
    // `Li Dong` (Bold) + `and` (Roman) + `Mirella Lapata` (Bold) on ONE centered line!
    let g_li = g_p1.iter().find(|g| g.2.contains("Li")).unwrap();
    let g_and = g_p1
        .iter()
        .find(|g| g.2 == "and" && (g.1.to_pt_f64() - g_li.1.to_pt_f64()).abs() < 0.5)
        .expect("expected Roman `and` on the same baseline between Li Dong and Mirella Lapata");
    let g_mirella = g_p1.iter().find(|g| g.2.contains("Mirella")).unwrap();
    assert_eq!(g_li.3, FontStyle::Bold);
    assert_eq!(g_and.3, FontStyle::Roman);
    assert_eq!(g_mirella.3, FontStyle::Bold);
    assert!((g_li.1.to_pt_f64() - g_mirella.1.to_pt_f64()).abs() < 0.5);
    assert!(g_li.0 < g_and.0 && g_and.0 < g_mirella.0);

    // Check exact ACL citation formatting on page 1 (`(Vinyals et al., 2015a)`, `Woods (1973)`, `(2015a)`).
    let p1_txt: String = g_p1.iter().map(|g| g.2).collect::<Vec<_>>().join(" ");
    assert!(
        p1_txt.contains("(Vinyals et al., 2015a)"),
        "missing comma+space in ACL parenthetical cite: {p1_txt}"
    );
    assert!(
        p1_txt.contains("(Cho et al., 2014; Sutskever et al., 2014)"),
        "missing semicolon multi-cite in ACL: {p1_txt}"
    );
    assert!(
        p1_txt.contains("Woods (1973)"),
        "missing space in \\newcite: {p1_txt}"
    );
    assert!(
        p1_txt.contains("(2015a)"),
        "missing \\shortcite year-only citation: {p1_txt}"
    );

    // Page 2 bibliography must be unlabeled (`10pt`) with no `[Vinyals et al.2015a]` bracket prefix!
    let g_p2 = page_glyphs(&engine, 1);
    let p2_txt: String = g_p2.iter().map(|g| g.2).collect::<Vec<_>>().join(" ");
    assert!(!p2_txt.contains("[Vinyals"), "unexpected bracket label in ACL bibliography: {p2_txt}");
    assert!(g_p2
        .iter()
        .any(|g| g.2.contains("Kyunghyun") && (g.4.to_pt_f64() - 10.0).abs() < 0.2));

    // Incremental == cold parity!
    let _ = engine.compile_incremental(v2.as_bytes(), &vfs);
    let mut oracle = IncrementalEngine::new(&vfs);
    oracle.compile_cold(v2.as_bytes(), &vfs);
    assert_eq!(engine.pages().len(), oracle.pages().len());
    for (a, b) in engine.pages().iter().zip(oracle.pages().iter()) {
        assert_eq!(a.content_hash, b.content_hash);
    }
}
