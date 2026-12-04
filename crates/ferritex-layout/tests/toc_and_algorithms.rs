use ferritex_core::{FontStyle, Scaled};
use ferritex_layout::{IncrementalEngine, LayoutElement};
use ferritex_vfs::MemoryVfs;
use ferritex_vm::Severity;

fn page_glyph_text(page: &ferritex_layout::ShippedPage) -> String {
    page.elements
        .iter()
        .filter_map(|el| match el {
            LayoutElement::GlyphRun { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[test]
fn toc_two_pass_stabilizes_page_shift_and_aligns_leader_dots() {
    let vfs = MemoryVfs::new();
    let make_doc = |extra_para: &str| {
        let mut body = String::new();
        for s in 1..=8 {
            body.push_str(&format!(
                "\\section{{Section {s} Title}}\nParagraph in section {s} with enough text to occupy vertical space on the page. {extra_para}\n\n"
            ));
            for sub in 1..=2 {
                body.push_str(&format!(
                    "\\subsection{{Subsection {s}.{sub} Analysis}}\nDetailed discussion for subsection {s}.{sub}.\n\n"
                ));
                body.push_str(&format!(
                    "\\subsubsection{{Subsubsection {s}.{sub}.1 Details}}\nFine-grained notes for {s}.{sub}.1.\n\n"
                ));
            }
        }
        body.push_str("\\addcontentsline{toc}{section}{Appendix Summary}\nAppendix paragraph.\n");
        format!(
            r#"\documentclass[11pt]{{article}}
\usepackage{{hyperref}}
\begin{{document}}
\tableofcontents
{body}
\end{{document}}
"#
        )
    };

    let doc1 = make_doc("Baseline filler sentence.");
    let mut engine = IncrementalEngine::new(&vfs);
    let upd = engine.compile_cold(doc1.as_bytes(), &vfs);
    assert!(
        upd.diagnostics
            .iter()
            .all(|d| d.severity != Severity::Error),
        "unexpected errors: {:?}",
        upd.diagnostics
    );
    assert!(
        engine.pages().len() >= 3,
        "expected >= 3 pages, got {}",
        engine.pages().len()
    );

    // On Pass 1 (empty TOC), Section 1 started on Page 1; once the 41-entry TOC rendered on
    // Page 1-2, Section 1 shifted to Page 2! Verify that Section 1 actually ships on Page >= 2
    // AND that the TOC entry for Section 1 prints that EXACT page number!
    let sec1_actual_page = engine
        .pages()
        .iter()
        .find(|p| {
            p.elements.iter().any(|el| {
                matches!(
                    el,
                    LayoutElement::Destination { name, .. } if name == "sec:1"
                )
            })
        })
        .expect("missing sec:1 destination")
        .display_number;
    assert!(
        sec1_actual_page >= 2,
        "expected TOC expansion to push Section 1 past page 1, got page {sec1_actual_page}"
    );

    // Check Page 1 TOC structure:
    let p1 = &engine.pages()[0];
    let p1_text = page_glyph_text(p1);
    assert!(p1_text.contains("Contents"), "missing Contents heading: {p1_text}");
    assert!(p1_text.contains("Section"), "missing Section entries on p1: {p1_text}");
    assert!(p1_text.contains("Subsection"), "missing Subsection entries on p1: {p1_text}");
    assert!(
        p1_text.contains("Subsubsection"),
        "missing Subsubsection entries on p1: {p1_text}"
    );

    // Section 1 line on Page 1 must be bold, have NO leader dots on its baseline, and end with `sec1_actual_page`!
    let sec1_y = p1
        .elements
        .iter()
        .find_map(|el| match el {
            LayoutElement::GlyphRun {
                baseline_y,
                text,
                font,
                ..
            } if text.contains("Section") && font.style == FontStyle::Bold => Some(*baseline_y),
            _ => None,
        })
        .expect("missing bold Section 1 TOC line on page 1");
    let sec1_line_dots = p1
        .elements
        .iter()
        .filter(|el| {
            matches!(
                el,
                LayoutElement::GlyphRun { baseline_y, text, .. }
                    if *baseline_y == sec1_y && text == "."
            )
        })
        .count();
    assert_eq!(sec1_line_dots, 0, "section TOC line must not have dotted leaders");

    let sec1_printed_pnum = p1
        .elements
        .iter()
        .filter_map(|el| match el {
            LayoutElement::GlyphRun {
                x,
                baseline_y,
                text,
                font,
                ..
            } if *baseline_y == sec1_y && *x > Scaled::from_pt_int(300) && font.style == FontStyle::Bold => {
                Some(text.as_str())
            }
            _ => None,
        })
        .next()
        .expect("missing bold right-aligned page number for Section 1");
    assert_eq!(
        sec1_printed_pnum,
        sec1_actual_page.to_string(),
        "TOC printed page number must match actual shipped page after TOC page shift!"
    );

    // Subsection & Subsubsection lines must have Roman style and vertically grid-aligned leader dots!
    let mut dot_xs_by_line: Vec<Vec<i32>> = Vec::new();
    let mut sub_ys: Vec<Scaled> = p1
        .elements
        .iter()
        .filter_map(|el| match el {
            LayoutElement::GlyphRun {
                baseline_y, text, ..
            } if text == "." => Some(*baseline_y),
            _ => None,
        })
        .collect();
    sub_ys.dedup();
    assert!(sub_ys.len() >= 4, "expected dotted leaders on subsection/subsubsection lines");
    for y in &sub_ys[..4] {
        let mut xs: Vec<i32> = p1
            .elements
            .iter()
            .filter_map(|el| match el {
                LayoutElement::GlyphRun {
                    x,
                    baseline_y,
                    text,
                    ..
                } if *baseline_y == *y && text == "." => Some(x.sp()),
                _ => None,
            })
            .collect();
        xs.sort_unstable();
        assert!(xs.len() >= 10, "expected >= 10 leader dots on line, got {}", xs.len());
        dot_xs_by_line.push(xs);
    }
    // Last leader dot x position before `@pnumwidth` must align identically across lines (`\leaders` grid)!
    let last_dot_x = *dot_xs_by_line[0].last().unwrap();
    for xs in &dot_xs_by_line[1..] {
        assert_eq!(
            *xs.last().unwrap(),
            last_dot_x,
            "expected vertically aligned leader dot columns across TOC lines"
        );
    }

    // Verify `serial == parallel` and `incremental == cold` when editing body text!
    let mut serial_oracle = IncrementalEngine::new(&vfs);
    serial_oracle.compile_cold_serial(doc1.as_bytes(), &vfs);
    assert_eq!(engine.pages().len(), serial_oracle.pages().len());
    for (a, b) in engine.pages().iter().zip(serial_oracle.pages().iter()) {
        assert_eq!(a.content_hash, b.content_hash);
    }

    let doc2 = make_doc(
        "Expanded paragraph text that adds several extra lines to every section and shifts later sections onto subsequent pages in the document.",
    );
    let _inc = engine.compile_incremental(doc2.as_bytes(), &vfs);
    let mut cold2 = IncrementalEngine::new(&vfs);
    cold2.compile_cold(doc2.as_bytes(), &vfs);
    assert_eq!(engine.pages().len(), cold2.pages().len());
    for (idx, (a, b)) in engine.pages().iter().zip(cold2.pages().iter()).enumerate() {
        assert_eq!(
            a.content_hash,
            b.content_hash,
            "incremental != cold on page {}",
            idx + 1
        );
    }
}

#[test]
fn algorithm2e_ruled_vlined_and_lined_blocks_render_rules_semicolons_and_labels() {
    let vfs = MemoryVfs::new();
    let src = br#"\documentclass[11pt]{article}
\usepackage[ruled,vlined,linesnumbered]{algorithm2e}
\begin{document}
See Algorithm~\ref{alg:vlined} and Algorithm~\ref{alg:lined}.

\begin{algorithm}[H]
\label{alg:vlined}
\KwData{Graph $G=(V,E)$}
\KwResult{Shortest distances $d$}
Initialize $d(v) \leftarrow \infty$\;
\While{$Q \neq \emptyset$}{
  Extract $u$ from $Q$\;
  \uIf{$d(u) < 0$}{
    Clamp $d(u) \leftarrow 0$\;
  }\Else{
    Keep $d(u)$\;
  }
}
\caption{Vlined Dijkstra Variant}
\end{algorithm}

\begin{algorithm}[H]
\label{alg:lined}
\SetAlgoLined
\DontPrintSemicolon
$t \leftarrow 0$\;
\ForEach{item $x \in S$}{
  Update objective
  \begin{equation*}
    J(x) = x^2 + 1
  \end{equation*}
}
\caption{Lined Objective Loop}
\end{algorithm}
\end{document}
"#;

    let mut engine = IncrementalEngine::new(&vfs);
    let upd = engine.compile_cold(src, &vfs);
    assert!(
        upd.diagnostics
            .iter()
            .all(|d| d.severity != Severity::Error),
        "errors: {:?}",
        upd.diagnostics
    );
    assert_eq!(engine.pages().len(), 1);
    let p1 = &engine.pages()[0];
    let text = page_glyph_text(p1);

    // Forward `\ref` to `\label` placed BEFORE `\caption` inside `algorithm2e` must resolve to 1 & 2!
    assert!(
        text.contains("Algorithm 1 and Algorithm 2"),
        "expected resolved algorithm refs in: {text}"
    );
    assert!(text.contains("Algorithm 1: Vlined Dijkstra Variant") || (text.contains("Algorithm") && text.contains("Vlined")));
    assert!(text.contains("Data:"));
    assert!(text.contains("Result:"));
    // Semicolon printed in Algorithm 1 (`\infty;` or `Q;`), suppressed in Algorithm 2 (`\DontPrintSemicolon`).
    assert!(text.contains(';'), "expected printed semicolons in Algorithm 1: {text}");
    // Algorithm 2 (`\SetAlgoLined`) prints `end`, while Algorithm 1 (`vlined`) has only 1 `end` total on the page!
    let end_count = p1
        .elements
        .iter()
        .filter(|el| {
            matches!(
                el,
                LayoutElement::GlyphRun { text, font, .. }
                    if text.trim() == "end" && font.style == FontStyle::Bold
            )
        })
        .count();
    assert_eq!(
        end_count, 1,
        "expected 0 `end` in vlined Alg 1 and 1 `end` in SetAlgoLined Alg 2, got {end_count}"
    );

    // Verify top/mid/bottom 0.8pt horizontal rules + 0.4pt vertical scope rules!
    let thick_hrules = p1
        .elements
        .iter()
        .filter(|el| {
            matches!(
                el,
                LayoutElement::Rule { width, height, .. }
                    if *width > Scaled::from_pt_int(200)
                        && (*height - Scaled::from_pt_f64(0.8)).sp().abs() < 2000
            )
        })
        .count();
    assert_eq!(
        thick_hrules, 6,
        "expected 3 (top/mid/bot) 0.8pt rules per ruled algorithm2e block (6 total), got {thick_hrules}"
    );
    let vscope_rules = p1
        .elements
        .iter()
        .filter(|el| {
            matches!(
                el,
                LayoutElement::Rule { width, height, .. }
                    if (*width - Scaled::from_pt_f64(0.4)).sp().abs() < 2000
                        && *height > Scaled::from_pt_int(6)
            )
        })
        .count();
    assert!(
        vscope_rules >= 4,
        "expected >= 4 vertical scope rule segments, got {vscope_rules}"
    );
}

#[test]
fn algpseudocode_noend_suppresses_end_lines_and_renders_smallcaps_in_math() {
    let vfs = MemoryVfs::new();
    let src = br#"\documentclass[10pt]{article}
\usepackage{algorithm}
\usepackage[noend]{algpseudocode}
\newcommand{\collision}{\textsc{collision-free}}
\begin{document}
\begin{algorithm}[H]
\caption{RRT Step}
\begin{algorithmic}[1]
\Procedure{Extend}{$G, x$}
  \For{$i = 1$ to $n$}
    \If{$\collision(x, i)$}
      \State $y \gets \Call{Steer}{x, i}$
    \EndIf
  \EndFor
  \State \Return $G$
\EndProcedure
\end{algorithmic}
\end{algorithm}
\end{document}
"#;

    let mut engine = IncrementalEngine::new(&vfs);
    let upd = engine.compile_cold(src, &vfs);
    assert!(
        upd.diagnostics
            .iter()
            .all(|d| d.severity != Severity::Error),
        "errors: {:?}",
        upd.diagnostics
    );
    let p1 = &engine.pages()[0];
    let text = page_glyph_text(p1);

    assert!(
        !text.contains("end if")
            && !text.contains("end for")
            && !text.contains("end procedure"),
        "[noend] must suppress closing keywords, got: {text}"
    );
    assert!(
        text.contains("COLLISION") && text.contains("FREE"),
        "expected small-caps COLLISION-FREE inside math mode, got: {text}"
    );
    let sc_run = p1
        .elements
        .iter()
        .find_map(|el| match el {
            LayoutElement::GlyphRun { text, font, .. } if text == "COLLISION" => Some(font.size_sp),
            _ => None,
        })
        .expect("missing COLLISION small-caps glyph run");
    assert_eq!(
        sc_run,
        Scaled::from_pt_int(8),
        "expected 0.8x small-caps font size (8pt inside 10pt), got {sc_run:?}"
    );
    assert!(
        text.contains("1: procedure") && text.contains("2: for"),
        "expected line numbers to precede statement keywords in stream order, got: {text}"
    );
    assert!(
        text.contains("5:") && !text.contains("6:"),
        "expected exactly 5 numbered lines without end-keyword lines, got: {text}"
    );
}

#[test]
fn algorithmic_require_ensure_renewcommand_and_algrenewtext_customization() {
    let vfs = MemoryVfs::new();
    let src = br#"\documentclass[10pt]{article}
\usepackage{algorithm}
\usepackage{algpseudocode}
\renewcommand{\algorithmicrequire}{\textbf{Input:}}
\algrenewcommand{\algorithmicensure}{\textbf{Output:}}
\algrenewtext{Return}{yield}
\algtext*{EndWhile}
\begin{document}
\begin{algorithm}[H]
\caption{Custom Filter}
\begin{algorithmic}[1]
\Require Prior state $x_0$
\Ensure Posterior state $\hat{x}$
\While{$k < K$}
  \If{$k = 0$} {reset state}
  \EndIf
  \State $k \gets k + 1$
\EndWhile
\State \Return $\hat{x}$
\end{algorithmic}
\end{algorithm}
\end{document}
"#;

    let mut engine = IncrementalEngine::new(&vfs);
    let upd = engine.compile_cold(src, &vfs);
    assert!(
        upd.diagnostics
            .iter()
            .all(|d| d.severity != Severity::Error),
        "errors: {:?}",
        upd.diagnostics
    );
    let p1 = &engine.pages()[0];
    let text = page_glyph_text(p1);

    assert!(text.contains("Input:"), "expected customized Input:, got: {text}");
    assert!(text.contains("Output:"), "expected customized Output:, got: {text}");
    assert!(!text.contains("Require:"), "unexpected hardcoded Require: in: {text}");
    assert!(!text.contains("Ensure:"), "unexpected hardcoded Ensure: in: {text}");
    assert!(text.contains("yield"), "expected customized Return -> yield, got: {text}");
    assert!(
        text.contains("then reset"),
        "expected trailing tokens after \\If{{cond}} to appear after `then`, got: {text}"
    );
    assert!(
        !text.contains("end while"),
        "expected \\algtext*{{EndWhile}} to suppress end while, got: {text}"
    );
}
