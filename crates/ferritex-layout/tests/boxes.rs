//! Boxes built from executed contents: dimensions, placement, and incremental compiles
//! that resume from checkpoints taken after box-heavy pages (box registers live in the
//! checkpointed `Eqtb`). Uses an in-memory file system (no TeX Live needed).

use ferritex_layout::IncrementalEngine;
use ferritex_vfs::MemoryVfs;
use ferritex_vm::Severity;

fn box_document(marker: &str) -> String {
    let mut doc = String::from(
        "\\documentclass{article}\n\\begin{document}\n\
         \\setbox1\\hbox{Persistent box}\n",
    );
    for i in 0..60 {
        let word = if i == 30 { marker } else { "steady" };
        doc.push_str(&format!(
            "\\setbox0\\hbox{{Section {i} {word}}}\\copy0\\ \\box1\\global\\setbox1\\copy0\n\
             Some running text that fills the line and the page, paragraph {i}.\n\
             \\hbox to 200pt{{\\hfil centered {i}\\hfil}}\n\
             \\setbox2\\vbox{{\\hsize=150pt A short paragraph inside a vbox, number {i}.}}\n\
             \\box2\n\n",
        ));
    }
    doc.push_str("\\end{document}\n");
    doc
}

#[test]
fn incremental_compile_with_boxes_matches_cold_compile() {
    let vfs = MemoryVfs::new();
    let mut engine = IncrementalEngine::new(&vfs);
    let cold = engine.compile_cold(box_document("steady").as_bytes(), &vfs);
    assert!(
        cold.diagnostics.iter().all(|d| d.severity != Severity::Error),
        "{:?}",
        cold.diagnostics
    );
    assert!(engine.pages().len() >= 3, "pages: {}", engine.pages().len());

    let edited = box_document("edited");
    engine.compile_incremental(edited.as_bytes(), &vfs);
    let mut oracle = IncrementalEngine::new(&vfs);
    oracle.compile_cold(edited.as_bytes(), &vfs);
    assert_eq!(engine.pages().len(), oracle.pages().len());
    for (i, (a, b)) in engine.pages().iter().zip(oracle.pages()).enumerate() {
        assert_eq!(a.content_hash, b.content_hash, "page {} differs", i + 1);
    }
}

#[test]
fn hbox_to_width_centers_its_contents() {
    let vfs = MemoryVfs::new();
    let mut engine = IncrementalEngine::new(&vfs);
    engine.compile_cold(
        b"\\documentclass{article}\n\\begin{document}\n\
          \\noindent\\hbox to 300pt{L\\hfil X\\hfil R}\n\\end{document}\n",
        &vfs,
    );
    let page = &engine.pages()[0];
    // (left edge, right edge) of the glyph runs `L`, `X`, `R`.
    let run = |t: &str| -> (f64, f64) {
        page.elements
            .iter()
            .find_map(|e| match e {
                ferritex_layout::LayoutElement::GlyphRun { x, text, width, .. } if text == t => {
                    Some((x.to_pt_f64(), x.to_pt_f64() + width.to_pt_f64()))
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("no run {t}: {:?}", page.elements))
    };
    let (l, r, x) = (run("L"), run("R"), run("X"));
    // The glue fills the box exactly: `L` starts it and `R` ends it 300pt later ...
    assert!((r.1 - l.0 - 300.0).abs() < 0.01, "L {l:?} R {r:?}");
    // ... and the two `\hfil`s are equal, so `X` sits halfway between them.
    assert!(((x.0 - l.1) - (r.0 - x.1)).abs() < 0.01, "L {l:?} X {x:?} R {r:?}");
}
