//! Ligatures, font kerns, and hyphenation inside ligatures in paragraphs, checked against
//! pdfTeX. Needs TeX Live (cmr10.tfm and the hyphenation patterns), like the engine's own
//! tests that compile real documents.
//!
//! The expected numbers come from pdfTeX 3.141592653-2.6-1.40.26 (TeX Live 2025, `pdflatex`
//! with the article class):
//! - word offsets: `\setbox0\hbox{fifty }\message{\number\wd0}` and so on, in sp (an `\hbox`
//!   gets the same ligatures and kerns; its glue is at natural width like the glue of a
//!   paragraph's last line);
//! - line breaks: the lines `pdftotext -layout` reads from pdflatex's PDF of the same
//!   document.

#![cfg(not(target_arch = "wasm32"))]

use ferritex_layout::{IncrementalEngine, LayoutElement, ShippedPage};
use ferritex_vfs::native::NativeVfs;
use ferritex_vm::Severity;

fn compile(src: &str) -> ShippedPage {
    let vfs = NativeVfs::new(".");
    let mut engine = IncrementalEngine::new(&vfs);
    let upd = engine.compile_cold(src.as_bytes(), &vfs);
    assert!(
        upd.diagnostics.iter().all(|d| d.severity != Severity::Error),
        "{:?}",
        upd.diagnostics
    );
    engine.pages()[0].clone()
}

/// The page's glyph runs as lines (same baseline, top to bottom), each a list of
/// (x, text, width) in sp, left to right.
fn lines(page: &ShippedPage) -> Vec<Vec<(i32, String, i32)>> {
    let mut by_y: Vec<(i32, Vec<(i32, String, i32)>)> = Vec::new();
    for el in &page.elements {
        if let LayoutElement::GlyphRun {
            x,
            baseline_y,
            text,
            width,
            ..
        } = el
        {
            let y = baseline_y.sp();
            match by_y.iter_mut().find(|(ly, _)| *ly == y) {
                Some((_, runs)) => runs.push((x.sp(), text.clone(), width.sp())),
                None => by_y.push((y, vec![(x.sp(), text.clone(), width.sp())])),
            }
        }
    }
    by_y.sort_by_key(|(y, _)| *y);
    by_y.into_iter()
        .map(|(_, mut runs)| {
            runs.sort_by_key(|r| r.0);
            runs
        })
        .collect()
}

/// A line's text: runs closer than 1pt (kerns) are joined, others get a space.
fn line_text(runs: &[(i32, String, i32)]) -> String {
    let mut s = String::new();
    let mut end: Option<i32> = None;
    for (x, text, w) in runs {
        if end.is_some_and(|e| x - e > 65_536) {
            s.push(' ');
        }
        s.push_str(text);
        end = Some(x + w);
    }
    s
}

fn letters(s: &str) -> String {
    s.replace('\u{FB00}', "ff")
        .replace('\u{FB01}', "fi")
        .replace('\u{FB02}', "fl")
        .replace('\u{FB03}', "ffi")
        .replace('\u{FB04}', "ffl")
}

#[test]
fn ligatures_and_kerns_put_words_where_pdftex_does() {
    let page = compile(
        "\\documentclass{article}\n\\begin{document}\n\
         \\noindent fifty office affluent flow\n\\end{document}\n",
    );
    let ls = lines(&page);
    let line = &ls[0];
    // fi ligature, then the kern between t and y; ffi; ffl and the kern before t; fl and
    // the kern between o and w (pdfTeX's \showbox of the same words).
    let texts: Vec<&str> = line.iter().map(|r| r.1.as_str()).collect();
    assert_eq!(
        texts,
        ["\u{FB01}ft", "y", "o\u{FB03}ce", "a\u{FB04}uen", "t", "\u{FB02}o", "w"],
        "{line:?}"
    );
    let x0 = line[0].0;
    let start = |prefix: &str| -> i32 {
        line.iter().find(|r| r.1.starts_with(prefix)).map(|r| r.0 - x0).unwrap()
    };
    // pdfTeX: \wd of \hbox{fifty }, \hbox{fifty office }, \hbox{fifty office affluent },
    // \hbox{fifty office affluent flow}.
    assert_eq!(start("o\u{FB03}"), 1_365_337);
    assert_eq!(start("a\u{FB04}"), 3_040_148);
    assert_eq!(start("\u{FB02}"), 5_388_526);
    let last = line.last().unwrap();
    assert_eq!(last.0 + last.2 - x0, 6_535_408);
}

#[test]
fn hyphenation_splits_ligatures_like_pdftex() {
    let text = "The committee explicitly affirms that the office staff will handle difficult \
                requests efficiently, effectively and fluently, offering affordable fixes.";
    let page = compile(&format!(
        "\\documentclass{{article}}\n\\begin{{document}}\n\
         \\hsize=114pt \\noindent {text}\n\n\\hsize=94pt \\noindent {text}\n\\end{{document}}\n"
    ));
    let ls: Vec<String> = lines(&page).iter().map(|l| line_text(l)).collect();
    let expected = [
        // \hsize=114pt: "affirms" breaks inside its ffi, which becomes f- and fi.
        "The committee explicitly af-",
        "firms that the office staff",
        "will handle difficult requests",
        "efficiently, effectively and",
        "fluently, offering affordable",
        "fixes.",
        // \hsize=94pt: "office" and "difficult" break inside their ffi.
        "The committee explic-",
        "itly affirms that the of-",
        "fice staff will handle dif-",
        "ficult requests efficiently,",
        "effectively and fluently,",
        "offering affordable fixes.",
    ];
    let got: Vec<String> = ls.iter().take(expected.len()).map(|l| letters(l)).collect();
    assert_eq!(got, expected);
    // The post-break text is the fi ligature (TeX's reconstitution, tex.web §916).
    assert!(ls[1].starts_with("\u{FB01}rms"), "{:?}", ls[1]);
    assert!(ls[8].starts_with("\u{FB01}ce"), "{:?}", ls[8]);
    assert!(ls[9].starts_with("\u{FB01}cult"), "{:?}", ls[9]);
    // Unbroken, the words keep their ffi ligature.
    assert!(ls[2].contains("di\u{FB03}cult"), "{:?}", ls[2]);
}

#[test]
fn table_cells_list_labels_headings_and_tags_use_tfm_ligatures_and_kerns() {
    let page = compile(
        "\\documentclass{article}\n\\begin{document}\n\
         \\section{Fifty office}\n\
         \\begin{itemize}\\item[affluent] body\\end{itemize}\n\
         \\begin{tabular}{ll}office & affluent\\end{tabular}\n\
         $$ x = 1 \\eqno(\\hbox{office affluent}) $$\n\
         \\end{document}\n",
    );
    let ls = lines(&page);
    // Heading line has fi and ffi ligatures.
    let heading_txt = line_text(&ls[0]);
    assert!(
        heading_txt.contains("Fift") && heading_txt.contains("o\u{FB03}ce"),
        "heading: {:?}",
        ls[0]
    );
    // List label "affluent" has ffl ligature and uen<kern>t split into two runs totaling pdfTeX's 2_129_925 sp.
    let item_line = &ls[1];
    assert!(
        item_line.iter().any(|r| r.1.contains("a\u{FB04}uen")),
        "list item: {item_line:?}"
    );
    let lbl_start = item_line[0].0;
    let lbl_t = item_line.iter().find(|r| r.1 == "t").expect("kerned t");
    assert_eq!(lbl_t.0 + lbl_t.2 - lbl_start, 2_129_925);

    // Table row: "office" = 1_456_358 sp, "affluent" = 2_129_925 sp (pdfTeX \wd of \hbox).
    let tbl_line = &ls[2];
    let off_run = tbl_line.iter().find(|r| r.1 == "o\u{FB03}ce").expect("table office");
    assert_eq!(off_run.2, 1_456_358);
    let aff_run = tbl_line.iter().find(|r| r.1 == "a\u{FB04}uen").expect("table affluen");
    let aff_t = tbl_line.iter().rev().find(|r| r.1 == "t").expect("table t");
    assert_eq!(aff_t.0 + aff_t.2 - aff_run.0, 2_129_925);

    // Equation tag "(office affluent)" has ffi and ffl ligatures and spans pdfTeX's 4_314_462 sp.
    let eq_line = &ls[3];
    let tag_open = eq_line.iter().find(|r| r.1.starts_with("(o\u{FB03}ce")).expect("eq tag");
    let tag_close = eq_line.last().expect("eq tag end");
    assert_eq!(tag_close.0 + tag_close.2 - tag_open.0, 4_314_462);
}

