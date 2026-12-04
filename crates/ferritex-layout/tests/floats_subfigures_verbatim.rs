//! Regression tests for:
//! (a) Side-by-side horizontal subfigures (`\subfigure`, `\subfloat`, `\begin{subfigure}{w}`,
//!     `\parbox{w}`, and `IEEEtran` Roman table captions),
//! (b) Multi-float page packing (2–3 floats per float page when heights fit `\textheight`,
//!     plus `[section]{placeins}` `\FloatBarrier`),
//! (c) Optionless `\usepackage{geometry}` (`0.7` scale on A4 and US Letter), `\newgeometry` /
//!     `\restoregeometry`, and `landscape` page dimension swapping,
//! (d) `fancyvrb` `BVerbatim` inside `\fbox{\begin{BVerbatim}...\end{BVerbatim}}` and inside
//!     `figure` with scoped `\fontsize{07.00pt}{08.40pt}\selectfont`, plus nested `itemize`
//!     bullets and `incremental == cold` / `parallel == serial` determinism.

use ferritex_core::{FontStyle, Scaled};
use ferritex_layout::{IncrementalEngine, LayoutElement, ShippedPage};
use ferritex_vfs::MemoryVfs;
use ferritex_vm::Severity;

fn page_text(page: &ShippedPage) -> String {
    let mut out = String::new();
    for el in &page.elements {
        if let LayoutElement::GlyphRun { text, .. } = el {
            out.push_str(text);
            out.push(' ');
        }
    }
    out
}

fn find_glyph_pos(pages: &[ShippedPage], needle: &str) -> Option<(usize, f64, f64, Scaled, FontStyle)> {
    for (pi, p) in pages.iter().enumerate() {
        for el in &p.elements {
            if let LayoutElement::GlyphRun {
                x,
                baseline_y,
                text,
                font,
                ..
            } = el
            {
                if text.contains(needle) {
                    return Some((pi, x.to_pt_f64(), baseline_y.to_pt_f64(), font.size_sp, font.style));
                }
            }
        }
    }
    None
}

#[test]
fn side_by_side_subfigures_subfloat_parbox_and_ieeetran_table_captions() {
    let vfs = MemoryVfs::new();
    let mut engine = IncrementalEngine::new(&vfs);
    let src = r#"\documentclass[conference]{IEEEtran}
\usepackage{subfigure}
\usepackage{subcaption}
\begin{document}
\section{Introduction}
See Table~\ref{tab:nmi}.

\begin{figure}[!htp]
\centering
\subfigure[LeftSubCap]{\rule{100pt}{45pt}}\hfil
\subfigure[RightSubCap]{\rule{100pt}{45pt}}
\caption{Side-by-side subfigure macro panels.}
\end{figure}

\begin{figure}[!htp]
\centering
\subfloat[AlphaSub]{\rule{100pt}{40pt}}\hfil
\subfloat[BetaSub]{\rule{100pt}{40pt}}
\caption{Side-by-side subfloat panels.}
\end{figure}

\begin{figure}[!htp]
\centering
\begin{subfigure}[b]{0.45\columnwidth}
\centering
\rule{95pt}{40pt}
\caption{EnvLeft}
\end{subfigure}\hfill
\begin{subfigure}[b]{0.45\columnwidth}
\centering
\rule{95pt}{40pt}
\caption{EnvRight}
\end{subfigure}
\caption{Side-by-side subfigure environments.}
\end{figure}

\begin{figure}[!htp]
\centering
\rule{0.45\linewidth}{35pt}\hfill\rule{0.45\linewidth}{35pt}\\
\parbox{0.45\linewidth}{\centering\small ParLeftLabel}\hfill
\parbox{0.45\linewidth}{\centering\small ParRightLabel}
\caption{Side-by-side parbox labels.}
\end{figure}

\begin{table}[!htp]
\centering
\caption{The NMI values on Karate Club network.}
\label{tab:nmi}
\begin{tabular}{rcc}
\hline
Metric & ELP & LPA \\
\hline
Average & 0.9314 & 0.6679 \\
\hline
\end{tabular}
\end{table}
\end{document}
"#;
    let upd = engine.compile_cold(src.as_bytes(), &vfs);
    assert!(
        upd.diagnostics.iter().all(|d| d.severity != Severity::Error),
        "unexpected errors: {:?}",
        upd.diagnostics
    );
    let pages = engine.pages();

    for (left_lbl, right_lbl) in [
        ("LeftSubCap", "RightSubCap"),
        ("AlphaSub", "BetaSub"),
        ("EnvLeft", "EnvRight"),
        ("ParLeftLabel", "ParRightLabel"),
    ] {
        let (lp, lx, ly, ..) =
            find_glyph_pos(pages, left_lbl).unwrap_or_else(|| panic!("missing {left_lbl}"));
        let (rp, rx, ry, ..) =
            find_glyph_pos(pages, right_lbl).unwrap_or_else(|| panic!("missing {right_lbl}"));
        assert_eq!(lp, rp, "{left_lbl} and {right_lbl} must share a page");
        assert!(
            rx > lx + 90.0,
            "{right_lbl} (x={rx:.2}pt) must sit horizontally to the right of {left_lbl} (x={lx:.2}pt)"
        );
        assert!(
            (ly - ry).abs() <= 1.5,
            "{left_lbl} (y={ly:.2}pt) and {right_lbl} (y={ry:.2}pt) must share a horizontal baseline"
        );
    }

    // IEEEtran table caption uses Roman numeral `TABLE I` centered above small-caps caption text,
    // and `\ref{tab:nmi}` expands to `I`.
    let all_text: String = pages.iter().map(page_text).collect::<Vec<_>>().join("\n");
    assert!(
        all_text.contains("TABLE I"),
        "expected uppercase Roman TABLE I in IEEEtran caption, got:\n{all_text}"
    );
    assert!(
        all_text.contains("Table I."),
        "expected Table~\\ref{{tab:nmi}} to resolve to `Table I.`, got:\n{all_text}"
    );

    // Incremental parity after editing one subcaption.
    let edited = src.replace("RightSubCap", "UpdatedRightCap");
    let mut cold = IncrementalEngine::new(&vfs);
    cold.compile_cold(edited.as_bytes(), &vfs);
    engine.compile_incremental(edited.as_bytes(), &vfs);
    assert_eq!(engine.pages(), cold.pages(), "incremental must match cold on subfigure edit");
}

#[test]
fn multi_float_page_packing_and_placeins_section_barrier() {
    let vfs = MemoryVfs::new();

    // 1. `ieeeconf` two-column paper with 4 spanning `figure*` floats (~230pt each on 684pt page):
    //    2 floats fit comfortably per float page -> 1 text page + 2 float pages = 3 pages total
    //    (not 5 pages!).
    let ieee_src = r#"\documentclass[letterpaper,conference]{ieeeconf}
\begin{document}
\section{Overview}
Body text in section one before queued spanning figures flush at document end.
\begin{figure*}[thpb]\centering\rule{400pt}{210pt}\caption{SpanFigOne}\end{figure*}
\begin{figure*}[thpb]\centering\rule{400pt}{210pt}\caption{SpanFigTwo}\end{figure*}
\begin{figure*}[thpb]\centering\rule{400pt}{210pt}\caption{SpanFigThree}\end{figure*}
\begin{figure*}[thpb]\centering\rule{400pt}{210pt}\caption{SpanFigFour}\end{figure*}
\end{document}
"#;
    let mut ieee_eng = IncrementalEngine::new(&vfs);
    let upd = ieee_eng.compile_cold(ieee_src.as_bytes(), &vfs);
    assert!(
        upd.diagnostics.iter().all(|d| d.severity != Severity::Error),
        "unexpected errors: {:?}",
        upd.diagnostics
    );
    let (p1, _, y1, ..) = find_glyph_pos(ieee_eng.pages(), "SpanFigOne").unwrap();
    let (p2, _, y2, ..) = find_glyph_pos(ieee_eng.pages(), "SpanFigTwo").unwrap();
    let (p3, _, y3, ..) = find_glyph_pos(ieee_eng.pages(), "SpanFigThree").unwrap();
    let (p4, _, y4, ..) = find_glyph_pos(ieee_eng.pages(), "SpanFigFour").unwrap();
    assert_eq!(p1, p2, "SpanFigOne and SpanFigTwo must pack onto the same float page");
    assert_eq!(p3, p4, "SpanFigThree and SpanFigFour must pack onto the next float page");
    assert_eq!(p3, p1 + 1, "expected consecutive float pages");
    assert!(y2 > y1 + 200.0 && y4 > y3 + 200.0);

    // 2. Three `[p]` floats (~120pt each) pack onto ONE dedicated float page, and
    //    `\usepackage[section]{placeins}` flushes them before `\section{Second}`.
    let placeins_src = r#"\documentclass{article}
\usepackage[section]{placeins}
\begin{document}
\section{First}
Introductory text before dedicated float-page figures.
\begin{figure}[p]\centering\rule{200pt}{110pt}\caption{PackFloatA}\end{figure}
\begin{figure}[p]\centering\rule{200pt}{110pt}\caption{PackFloatB}\end{figure}
\begin{figure}[p]\centering\rule{200pt}{110pt}\caption{PackFloatC}\end{figure}
\section{SecondSectionAfterBarrier}
Body text after the section barrier.
\end{document}
"#;
    let mut pi_eng = IncrementalEngine::new(&vfs);
    let pi_upd = pi_eng.compile_cold(placeins_src.as_bytes(), &vfs);
    assert!(
        pi_upd.diagnostics.iter().all(|d| d.severity != Severity::Error),
        "unexpected errors: {:?}",
        pi_upd.diagnostics
    );
    let (pa, ..) = find_glyph_pos(pi_eng.pages(), "PackFloatA").unwrap();
    let (pb, ..) = find_glyph_pos(pi_eng.pages(), "PackFloatB").unwrap();
    let (pc, ..) = find_glyph_pos(pi_eng.pages(), "PackFloatC").unwrap();
    let (p_sec2, ..) = find_glyph_pos(pi_eng.pages(), "SecondSectionAfterBarrier").unwrap();
    assert_eq!(pa, pb, "PackFloatA and PackFloatB must pack onto one float page");
    assert_eq!(pb, pc, "PackFloatC must pack onto the same float page (3 floats <= textheight)");
    assert!(
        pc < p_sec2,
        "[section]{{placeins}} must flush pending [p] floats (page {}) before \\section{{Second}} (page {})",
        pc + 1,
        p_sec2 + 1
    );
}

#[test]
fn optionless_geometry_newgeometry_restoregeometry_and_landscape() {
    let vfs = MemoryVfs::new();

    // 1. Optionless `\usepackage{geometry}` on `a4paper,12pt` matches `pdflatex` registers
    //    (`0.7\paperwidth = 418.25368pt`, `0.7\paperheight = 591.5302pt`, `\oddsidemargin = 17.3571pt`,
    //    `\topmargin = -7.86334pt`), and `\newgeometry` / `\restoregeometry` + `landscape` scope cleanly.
    let a4_src = r#"\documentclass[a4paper,12pt]{article}
\usepackage{geometry}
\usepackage{lscape}
\begin{document}
\noindent TW=\the\textwidth{} TH=\the\textheight{} ODD=\the\oddsidemargin{} TOP=\the\topmargin{}
\newgeometry{left=2cm,right=0cm}
\noindent WIDETW=\the\textwidth{}
\restoregeometry
\noindent RESTOREDTW=\the\textwidth{}
\begin{landscape}
\noindent LANDSCAPETW=\the\textwidth{}
\end{landscape}
\noindent AFTERLANDTW=\the\textwidth{}
\end{document}
"#;
    let mut eng = IncrementalEngine::new(&vfs);
    let upd = eng.compile_cold(a4_src.as_bytes(), &vfs);
    assert!(
        upd.diagnostics.iter().all(|d| d.severity != Severity::Error),
        "unexpected errors: {:?}",
        upd.diagnostics
    );
    let pages = eng.pages();
    assert_eq!(pages.len(), 5, "expected 5 pages across newgeometry/restoregeometry/landscape");

    let p0_txt = page_text(&pages[0]);
    let extract_pt = |txt: &str, key: &str| -> f64 {
        let after = txt.split(key).nth(1).unwrap_or_else(|| panic!("missing {key} in {txt}"));
        let num_s = after
            .split("pt")
            .next()
            .unwrap()
            .trim();
        num_s.parse::<f64>().unwrap_or_else(|e| panic!("bad float `{num_s}` for {key}: {e}"))
    };
    let tw = extract_pt(&p0_txt, "TW=");
    let th = extract_pt(&p0_txt, "TH=");
    let odd = extract_pt(&p0_txt, "ODD=");
    let top = extract_pt(&p0_txt, "TOP=");
    assert!((tw - 418.25368).abs() < 0.05, "A4 geometry textwidth={tw}");
    assert!((th - 591.5302).abs() < 0.05, "A4 geometry textheight={th}");
    assert!((odd - 17.3571).abs() < 0.05, "A4 geometry oddsidemargin={odd}");
    assert!((top - (-7.86334)).abs() < 0.05, "A4 geometry topmargin={top}");

    let p1_txt = page_text(&pages[1]);
    let wide_tw = extract_pt(&p1_txt, "WIDETW=");
    assert!(
        (wide_tw - 540.60236).abs() < 0.1,
        "newgeometry left=2cm,right=0cm textwidth={wide_tw}"
    );

    let p2_txt = page_text(&pages[2]);
    let rest_tw = extract_pt(&p2_txt, "RESTOREDTW=");
    assert!(
        (rest_tw - 418.25368).abs() < 0.05,
        "restoregeometry must restore 418.25368pt, got {rest_tw}"
    );

    // Page 4 (index 3) is landscape A4 (`page_width > page_height`), page 5 (index 4) is portrait A4 again.
    assert!(
        pages[3].page_width > pages[3].page_height,
        "landscape page must have width ({:?}) > height ({:?})",
        pages[3].page_width,
        pages[3].page_height
    );
    assert!(
        pages[4].page_height > pages[4].page_width,
        "post-landscape page must restore portrait A4"
    );
    let p4_txt = page_text(&pages[4]);
    assert!((extract_pt(&p4_txt, "AFTERLANDTW=") - 418.25368).abs() < 0.05);

    // 2. Optionless `\usepackage{geometry}` on default `letterpaper` (`0.7 * 614.295pt = 430.00462pt`).
    let letter_src = br#"\documentclass{article}
\usepackage{geometry}
\begin{document}
\noindent LTW=\the\textwidth{} LTH=\the\textheight{}
\end{document}
"#;
    let mut l_eng = IncrementalEngine::new(&vfs);
    l_eng.compile_cold(letter_src, &vfs);
    let l_txt = page_text(&l_eng.pages()[0]);
    assert!((extract_pt(&l_txt, "LTW=") - 430.00462).abs() < 0.05);
    assert!((extract_pt(&l_txt, "LTH=") - 556.47656).abs() < 0.05);
}

#[test]
fn bverbatim_inside_fbox_and_figure_scopes_fontsize_and_parallel_matches_serial() {
    let vfs = MemoryVfs::new();
    let src = r#"\documentclass[a4paper,12pt]{article}
\usepackage{fancyvrb}
\usepackage{geometry}
\begin{document}
\section{Alignment Diagrams}
LeadBodyWord before figure uses twelve point Roman.

\begin{figure}[!htbp]
\fontsize{07.00pt}{08.40pt}\selectfont
\centering
\fbox{\begin{BVerbatim}
0       1           2
<sp> -- <species> % raw_comment_kept #1
\end{BVerbatim}}
\caption{Boxed BVerbatim alignment.}
\end{figure}

\begin{itemize}
\item OuterLevelBullet
\begin{itemize}
\item SecondLevelDash
\begin{itemize}
\item ThirdLevelStar
\end{itemize}
\end{itemize}
\end{itemize}

TrailBodyWord after figure and nested itemize stays flush and twelve point Roman.
\end{document}
"#;
    let mut serial = IncrementalEngine::new(&vfs);
    let upd_s = serial.compile_cold_serial(src.as_bytes(), &vfs);
    assert!(
        upd_s.diagnostics.iter().all(|d| d.severity != Severity::Error),
        "unexpected errors: {:?}",
        upd_s.diagnostics
    );

    let mut parallel = IncrementalEngine::new(&vfs);
    let upd_p = parallel.compile_cold_with_parallel(src.as_bytes(), &vfs, true);
    assert_eq!(format!("{:?}", upd_p.diagnostics), format!("{:?}", upd_s.diagnostics));
    assert_eq!(parallel.pages(), serial.pages(), "parallel Pass 2 must match serial");

    let pages = serial.pages();
    let (_, _, _, lead_sz, lead_style) = find_glyph_pos(pages, "LeadBodyWord").unwrap();
    let (_, _, _, verb_sz, verb_style) = find_glyph_pos(pages, "raw_comment_kept").unwrap();
    let (_, _, _, trail_sz, trail_style) = find_glyph_pos(pages, "TrailBodyWord").unwrap();

    assert_eq!(lead_style, FontStyle::Roman);
    assert!((lead_sz.to_pt_f64() - 12.0).abs() < 0.05, "LeadBodyWord size={}", lead_sz.to_pt_f64());

    assert_eq!(verb_style, FontStyle::Typewriter, "BVerbatim must render in Typewriter font");
    assert!(
        (verb_sz.to_pt_f64() - 7.0).abs() < 0.05,
        "BVerbatim inside \\fontsize{{07.00pt}}{{08.40pt}} must use 7pt, got {}pt",
        verb_sz.to_pt_f64()
    );

    assert_eq!(trail_style, FontStyle::Roman);
    assert!(
        (trail_sz.to_pt_f64() - 12.0).abs() < 0.05,
        "7pt font inside figure must NOT leak to TrailBodyWord (got {}pt)",
        trail_sz.to_pt_f64()
    );

    // `\fbox{\begin{BVerbatim}...\end{BVerbatim}}` must emit the 4 surrounding frame rules.
    let rule_count = pages[0]
        .elements
        .iter()
        .filter(|el| matches!(el, LayoutElement::Rule { .. }))
        .count();
    assert!(
        rule_count >= 4,
        "expected >= 4 frame rules from \\fbox around BVerbatim, got {rule_count}"
    );

    // Verify nested itemize bullet markers (`•`, `–`, `∗`).
    let p0_txt = page_text(&pages[0]);
    assert!(p0_txt.contains('\u{2022}'), "missing level-1 bullet • in {p0_txt}");
    assert!(p0_txt.contains('\u{2013}'), "missing level-2 en-dash – in {p0_txt}");
    assert!(p0_txt.contains('\u{2217}'), "missing level-3 asterisk ∗ in {p0_txt}");
}

#[test]
fn multi_shard_parallel_and_incremental_determinism_across_geometry_landscape_and_floats() {
    let vfs = MemoryVfs::new();
    let mut doc = String::from(
        r#"\documentclass[a4paper,12pt]{article}
\usepackage{geometry}
\usepackage{fancyvrb}
\usepackage{lscape}
\usepackage{subcaption}
\usepackage[section]{placeins}
\begin{document}
"#,
    );
    for s in 1..=16 {
        doc.push_str(&format!(
            "\\section{{Section {s} Multi-Shard Verification}}\\label{{sec:s{s}}}\n\
Cross-reference to Section~\\ref{{sec:s16}} and opening page~\\pageref{{sec:s1}}.\n\n"
        ));
        for p in 1..=4 {
            doc.push_str(&format!(
                "Paragraph {p} in section {s} exercises outer vertical checkpoints and page layout \
consistency across multi-core Pass-2 shards with standard twelve-point margins.\n\n"
            ));
        }
        if s % 4 == 2 {
            doc.push_str(
                r#"\newgeometry{left=2cm,right=0cm}
\begin{figure}[!htbp]
\fontsize{06.00pt}{07.20pt}\selectfont
\centering
\fbox{\begin{BVerbatim}
0       1           2           3           4
<n> --- <node> ---- <edge> ---- <path> ---- <goal>
\end{BVerbatim}}
\caption{Wide geometry BVerbatim diagram.}
\end{figure}
\restoregeometry

"#,
            );
        } else if s % 4 == 3 {
            doc.push_str(
                r#"\begin{landscape}
\begin{figure}[!htbp]
\centering
\begin{subfigure}[b]{0.42\textwidth}\centering\rule{120pt}{45pt}\caption{LandLeft}\end{subfigure}\hfill
\begin{subfigure}[b]{0.42\textwidth}\centering\rule{120pt}{45pt}\caption{LandRight}\end{subfigure}
\caption{Landscape subfigure pair.}
\end{figure}
\end{landscape}

"#,
            );
        } else {
            doc.push_str(
                r#"\begin{figure}[p]\centering\rule{180pt}{120pt}\caption{FloatOne}\end{figure}
\begin{figure}[p]\centering\rule{180pt}{120pt}\caption{FloatTwo}\end{figure}

"#,
            );
        }
    }
    doc.push_str("\\end{document}\n");

    let mut serial = IncrementalEngine::new(&vfs);
    let upd_s = serial.compile_cold_serial(doc.as_bytes(), &vfs);
    assert!(upd_s.diagnostics.iter().all(|d| d.severity != Severity::Error));

    let mut parallel = IncrementalEngine::new(&vfs);
    let upd_p = parallel.compile_cold_with_parallel(doc.as_bytes(), &vfs, true);
    assert_eq!(format!("{:?}", upd_p.diagnostics), format!("{:?}", upd_s.diagnostics));
    assert_eq!(
        parallel.pages(),
        serial.pages(),
        "parallel Pass 2 must match serial across newgeometry/restoregeometry/landscape/float shards"
    );

    // Mid-document edit that adds a page before a `\newgeometry` + `landscape` shard!
    let edited = doc.replace(
        "Paragraph 2 in section 5",
        &"Expanded paragraph forcing a page shift across downstream geometry and landscape shards. ".repeat(35),
    );
    let mut cold_after = IncrementalEngine::new(&vfs);
    cold_after.compile_cold(edited.as_bytes(), &vfs);
    parallel.compile_incremental(edited.as_bytes(), &vfs);
    assert_eq!(
        parallel.pages(),
        cold_after.pages(),
        "incremental compile after page-shifting edit must match cold compile bit-for-bit"
    );
}

#[test]
fn minipage_local_textwidth_roman_captions_author_footnote_and_floatpag() {
    let vfs = MemoryVfs::new();
    let src = r#"\documentclass[10pt]{article}
\usepackage{everysel}
\usepackage{layout}
\usepackage{floatpag}
\floatpagestyle{empty}
\title{Local Minipage Widths and Standard Captions}
\author{Jane Doe\footnote{Author affiliation via footnote in author.}}
\date{December 2026}
\begin{document}
\maketitle

\noindent OUTTW=\the\textwidth{}
\begin{minipage}{0.5\textwidth}
MINTW=\the\textwidth{} MINCW=\the\columnwidth{} MINLW=\the\linewidth{}
\end{minipage}
\parbox{0.25\textwidth}{PBTXT=\the\textwidth{}}
RESTTW=\the\textwidth{}

Body text with first body footnote\footnote{First numbered body footnote.} before float.

\begin{figure}[h]
\centering
\rule{120pt}{40pt}
\caption{NormCaptionWord in ten point Roman.}
\end{figure}

\clearpage
\begin{figure}[p]
\centering
\rule{200pt}{380pt}
\caption{DedicatedEmptyFloatPageCaption.}
\end{figure}
\clearpage
AfterFloatPageText on page three.
\end{document}
"#;

    let mut serial = IncrementalEngine::new(&vfs);
    let upd_s = serial.compile_cold_serial(src.as_bytes(), &vfs);
    assert!(
        upd_s.diagnostics.is_empty(),
        "expected zero warnings/errors with floatpag/everysel/layout, got {:?}",
        upd_s.diagnostics
    );

    let mut parallel = IncrementalEngine::new(&vfs);
    parallel.compile_cold_with_parallel(src.as_bytes(), &vfs, true);
    assert_eq!(parallel.pages(), serial.pages(), "parallel Pass 2 must match serial");

    let pages = serial.pages();
    assert_eq!(pages.len(), 3, "expected p.1 body, p.2 dedicated [p] float page, p.3 trailing text");

    let p0 = page_text(&pages[0]);
    let extract_pt = |txt: &str, key: &str| -> f64 {
        let after = txt.split(key).nth(1).unwrap_or_else(|| panic!("missing {key} in {txt}"));
        after.split("pt").next().unwrap().trim().parse::<f64>().unwrap()
    };
    let out_tw = extract_pt(&p0, "OUTTW=");
    let min_tw = extract_pt(&p0, "MINTW=");
    let min_cw = extract_pt(&p0, "MINCW=");
    let min_lw = extract_pt(&p0, "MINLW=");
    let pb_tw = extract_pt(&p0, "PBTXT=");
    let rest_tw = extract_pt(&p0, "RESTTW=");
    assert!((min_tw - 0.5 * out_tw).abs() < 0.05, "minipage \\textwidth={min_tw} vs 0.5*{out_tw}");
    assert!((min_cw - 0.5 * out_tw).abs() < 0.05, "minipage \\columnwidth={min_cw}");
    assert!((min_lw - 0.5 * out_tw).abs() < 0.05, "minipage \\linewidth={min_lw}");
    assert!((pb_tw - 0.25 * out_tw).abs() < 0.05, "parbox \\textwidth={pb_tw} vs 0.25*{out_tw}");
    assert!((rest_tw - out_tw).abs() < 0.05, "restored \\textwidth={rest_tw} vs {out_tw}");

    // `\author{...\footnote{...}}` produces `*` (`\u{2217}` or `*`) and leaves first body footnote as `1`.
    assert!(
        p0.contains("Author affiliation via footnote") && p0.contains("First numbered body footnote"),
        "expected both thanks and body footnotes on p.1: {p0}"
    );
    assert!(
        !p0.contains("2First numbered") && !p0.contains("2 First numbered"),
        "author footnote must not advance body footnote counter to 2: {p0}"
    );

    // Standard `article.cls` 10pt caption uses 10pt Roman for both `Figure 1:` and caption text.
    let (_, _, _, fig_lbl_sz, fig_lbl_st) = find_glyph_pos(pages, "Figure").unwrap();
    let (_, _, _, cap_txt_sz, cap_txt_st) = find_glyph_pos(pages, "NormCaptionWord").unwrap();
    assert_eq!(fig_lbl_st, FontStyle::Roman, "article.cls caption label must default to Roman");
    assert_eq!(cap_txt_st, FontStyle::Roman);
    assert!((fig_lbl_sz.to_pt_f64() - 10.0).abs() < 0.05);
    assert!((cap_txt_sz.to_pt_f64() - 10.0).abs() < 0.05);

    // Page 2 (dedicated `[p]` float page with `\floatpagestyle{empty}`) must omit page number `2`.
    let p1 = page_text(&pages[1]);
    assert!(p1.contains("DedicatedEmptyFloatPageCaption"));
    assert!(
        !pages[1].elements.iter().any(|el| matches!(el, LayoutElement::GlyphRun { text, .. } if text.trim() == "2")),
        "\\floatpagestyle{{empty}} must suppress page number `2` on dedicated float page: {p1}"
    );

    // Verify `\usepackage[small,bf]{caption}` overrides label style to Bold and size to 9pt `\small`.
    let cap_pkg_src = br#"\documentclass[10pt]{article}
\usepackage[small,bf]{caption}
\begin{document}
\begin{figure}[h]
\caption{SmallCapBodyText.}
\end{figure}
\end{document}
"#;
    let mut cap_eng = IncrementalEngine::new(&vfs);
    cap_eng.compile_cold(cap_pkg_src, &vfs);
    let (_, _, _, bf_lbl_sz, bf_lbl_st) = find_glyph_pos(cap_eng.pages(), "Figure").unwrap();
    let (_, _, _, sm_txt_sz, sm_txt_st) = find_glyph_pos(cap_eng.pages(), "SmallCapBodyText").unwrap();
    assert_eq!(bf_lbl_st, FontStyle::Bold, "caption [bf] must set Figure label in Bold");
    assert_eq!(sm_txt_st, FontStyle::Roman);
    assert!((bf_lbl_sz.to_pt_f64() - 9.0).abs() < 0.05, "caption [small] in 10pt must use 9pt");
    assert!((sm_txt_sz.to_pt_f64() - 9.0).abs() < 0.05);

    // Verify incremental == cold after editing mid-document text.
    let edited = src.replace("AfterFloatPageText", "UpdatedAfterFloatPageText");
    let mut cold2 = IncrementalEngine::new(&vfs);
    cold2.compile_cold(edited.as_bytes(), &vfs);
    parallel.compile_incremental(edited.as_bytes(), &vfs);
    assert_eq!(parallel.pages(), cold2.pages(), "incremental must match cold bit-for-bit");
}
