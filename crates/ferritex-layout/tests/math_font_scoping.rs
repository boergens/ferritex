//! Regression tests for `Eqtb` font-size, font-style, and `\baselineskip` scoping across
//! inline formulas (`$...$`), display environments (`equation`, `align`, `gather`), braced
//! math groups (`{...}`), `\left...\right`, and math text boxes (`\text{...}`, `\mbox{...}`).

use ferritex_core::{FontStyle, Scaled};
use ferritex_layout::{IncrementalEngine, LayoutElement};
use ferritex_vfs::MemoryVfs;
use ferritex_vm::Severity;

fn glyph_runs(engine: &IncrementalEngine) -> Vec<(String, Scaled, FontStyle, f64)> {
    let mut runs = Vec::new();
    for page in engine.pages() {
        for el in &page.elements {
            if let LayoutElement::GlyphRun {
                text,
                font,
                baseline_y,
                ..
            } = el
            {
                runs.push((text.clone(), font.size_sp, font.style, baseline_y.to_pt_f64()));
            }
        }
    }
    runs
}

#[test]
fn inline_and_equation_tiny_in_math_group_do_not_leak_to_body_text() {
    let vfs = MemoryVfs::new();
    let mut engine = IncrementalEngine::new(&vfs);
    let src = br#"\documentclass[11pt]{article}
\usepackage{amsmath}
\begin{document}
\noindent Leadline words before formula $d_{{\rm {\tiny fl}}}$ keep normal size.

\begin{equation}
\ddot{d}_{{\rm {\tiny fl}}}-c^{2}_{\gamma}\nabla^{2}d_{{\rm {\tiny fl}}}=\nabla^{2}\Phi_{+}\,.
\end{equation}

\noindent Firstline\newline Secondline
\end{document}
"#;
    let upd = engine.compile_cold(src, &vfs);
    assert!(
        upd.diagnostics.iter().all(|d| d.severity != Severity::Error),
        "unexpected errors: {:?}",
        upd.diagnostics
    );

    let runs = glyph_runs(&engine);
    let expected_body_sz = Scaled::from_pt_f64(10.95);
    let expected_script_sz = Scaled::from_pt_int(8);

    // Body runs before and after `$d_{{\rm {\tiny fl}}}$` and `\begin{equation}...\end{equation}`
    // must remain at 10.95pt Roman.
    for marker in ["Leadline", "keep", "Firstline", "Secondline"] {
        let (_, sz, style, _) = runs
            .iter()
            .find(|(t, ..)| t.contains(marker))
            .unwrap_or_else(|| panic!("missing marker run {marker:?} in {runs:?}"));
        assert_eq!(
            *sz, expected_body_sz,
            "{marker} font size leaked: {}pt",
            sz.to_pt_f64()
        );
        assert_eq!(*style, FontStyle::Roman, "{marker} font style leaked: {style:?}");
    }

    // In real pdflatex, `fl` in `$d_{{\rm {\tiny fl}}}$` uses the script-size roman math family
    // (`cmr8` at 8pt in an 11pt document, raw math glyph codes `\u{f0066}\u{f006c}` or ligature `\u{f000d}`), NOT 6pt `\tiny`.
    let fl_run = runs.iter().find(|(t, sz, style, _)| {
        *sz == expected_script_sz
            && *style == FontStyle::Roman
            && (t == "\u{f0066}\u{f006c}" || t == "\u{f000d}" || t == "fl" || t == "\u{fb02}")
    });
    assert!(
        fl_run.is_some(),
        "expected 8pt script-size roman `fl` glyph in math subscript, got runs: {runs:?}"
    );
    assert!(
        !runs.iter().any(|(_, sz, ..)| *sz == Scaled::from_pt_int(6)),
        "math-mode \\tiny must not produce 6pt glyphs in d_fl subscript: {runs:?}"
    );

    // Verify `\baselineskip` (13.6pt for 11pt article) is preserved on the paragraph after the equation.
    let y1 = runs.iter().find(|(t, ..)| t.contains("Firstline")).unwrap().3;
    let y2 = runs.iter().find(|(t, ..)| t.contains("Secondline")).unwrap().3;
    assert!(
        ((y2 - y1) - 13.6).abs() < 0.05,
        "baselineskip after equation leaked: line delta = {:.3}pt (expected 13.6pt)",
        y2 - y1
    );
}

#[test]
fn align_and_text_tiny_keep_following_paragraphs_unchanged_and_match_incremental() {
    let vfs = MemoryVfs::new();
    let make_doc = |tail_word: &str| {
        let mut s = String::from(
            r#"\documentclass[11pt]{article}
\usepackage{amsmath}
\begin{document}
\begin{align}
x_{{\tiny 0}} &= 1 \\
y_{{\scriptsize 1}} &= 2
\end{align}

\noindent AlignlineA\newline AlignlineB

\noindent Inline $\text{\tiny tiny text}$ and $\mbox{\tiny tiny mbox}$ followed by "#,
        );
        s.push_str(tail_word);
        s.push_str(".\\newline Tailsecond\n\\end{document}\n");
        s
    };

    let mut engine = IncrementalEngine::new(&vfs);
    let src = make_doc("Normaltail");
    let upd = engine.compile_cold(src.as_bytes(), &vfs);
    assert!(
        upd.diagnostics.iter().all(|d| d.severity != Severity::Error),
        "unexpected errors: {:?}",
        upd.diagnostics
    );

    let runs = glyph_runs(&engine);
    let body_sz = Scaled::from_pt_f64(10.95);
    let tiny_sz = Scaled::from_pt_int(6);

    // `\text{\tiny tiny text}` and `\mbox{\tiny tiny mbox}` DO render their contents at 6pt (`\tiny` in 11pt)...
    let tiny_text_run = runs
        .iter()
        .find(|(t, ..)| t.contains("tiny"))
        .unwrap_or_else(|| panic!("missing tiny text run in {runs:?}"));
    assert_eq!(
        tiny_text_run.1, tiny_sz,
        "\\text{{\\tiny ...}} should render at 6pt in 11pt class, got {}pt",
        tiny_text_run.1.to_pt_f64()
    );

    // ...while surrounding and subsequent body text stays at 10.95pt Roman with 13.6pt `\baselineskip`.
    for marker in ["AlignlineA", "AlignlineB", "Inline", "followed", "Normaltail", "Tailsecond"] {
        let (_, sz, style, _) = runs
            .iter()
            .find(|(t, ..)| t.contains(marker))
            .unwrap_or_else(|| panic!("missing body marker {marker:?} in {runs:?}"));
        assert_eq!(
            *sz, body_sz,
            "body word {marker:?} font size leaked: {}pt",
            sz.to_pt_f64()
        );
        assert_eq!(*style, FontStyle::Roman, "body word {marker:?} style leaked: {style:?}");
    }

    let ay1 = runs.iter().find(|(t, ..)| t.contains("AlignlineA")).unwrap().3;
    let ay2 = runs.iter().find(|(t, ..)| t.contains("AlignlineB")).unwrap().3;
    assert!(
        ((ay2 - ay1) - 13.6).abs() < 0.05,
        "baselineskip after align leaked: {:.3}pt (expected 13.6pt)",
        ay2 - ay1
    );

    let ty1 = runs.iter().find(|(t, ..)| t.contains("Normaltail")).unwrap().3;
    let ty2 = runs.iter().find(|(t, ..)| t.contains("Tailsecond")).unwrap().3;
    assert!(
        ((ty2 - ty1) - 13.6).abs() < 0.05,
        "baselineskip after \\text{{\\tiny ...}} leaked: {:.3}pt (expected 13.6pt)",
        ty2 - ty1
    );

    // Verify `incremental == cold` after editing text following math size switches.
    let edited = make_doc("Editedtail");
    engine.compile_incremental(edited.as_bytes(), &vfs);
    let mut cold_oracle = IncrementalEngine::new(&vfs);
    cold_oracle.compile_cold(edited.as_bytes(), &vfs);
    assert_eq!(engine.pages().len(), cold_oracle.pages().len());
    for (i, (a, b)) in engine.pages().iter().zip(cold_oracle.pages()).enumerate() {
        assert_eq!(a.content_hash, b.content_hash, "incremental != cold on page {}", i + 1);
    }
}
