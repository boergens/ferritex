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

#[test]
fn includegraphics_trim_viewport_bb_and_clip_match_pdflatex() {
    let vfs = MemoryVfs::new();
    // Matches `rel_abunv1.pdf` (`1116 x 756 bp`) and `ch3cn_349map.pdf` (`576 x 432 bp`) from `1804.09210`.
    vfs.insert_file(
        "wide.pdf",
        b"%PDF-1.4\n\
1 0 obj\n<< /Type /Catalog /Pages 3 0 R >>\nendobj\n\
3 0 obj\n<< /Type /Pages /MediaBox [0 0 612 792] /Count 1 /Kids [2 0 R] >>\nendobj\n\
2 0 obj\n<< /Type /Page /Parent 3 0 R /MediaBox [0 0 1116 756] /Contents 4 0 R >>\nendobj\n\
4 0 obj\n<< /Length 21 >>\nstream\n1 sc 0 0 1116 756 re f\nendstream\nendobj\n%%EOF\n"
            .to_vec(),
    );
    vfs.insert_file(
        "map.pdf",
        b"%PDF-1.4\n\
1 0 obj\n<< /Type /Page /MediaBox [0 0 576 432] /Contents 2 0 R >>\nendobj\n\
2 0 obj\n<< /Length 20 >>\nstream\n1 sc 0 0 576 432 re f\nendstream\nendobj\n%%EOF\n"
            .to_vec(),
    );

    let doc = r#"\documentclass{article}
\usepackage{graphicx}
\begin{document}
\def\m#1#2{\setbox0=\hbox{\includegraphics[#1]{#2}}\immediate\write16{\the\wd0,\the\ht0,\the\dp0}\box0\par}
\m{width=19cm, angle=0, clip =true, trim = 1.6cm 14cm 2cm 0cm}{wide.pdf}
\m{trim = 10 20 30 40}{map.pdf}
\m{viewport = 50 100 350 300, clip, width=150pt}{map.pdf}
\m{bb = 80 100 530 350, clip=true, width=10cm}{map.pdf}
\setbox0=\hbox{\includegraphics*[trim = 1cm 2cm 1cm 2cm, width=8cm]{map.pdf}}\immediate\write16{\the\wd0,\the\ht0,\the\dp0}\box0\par
\end{document}
"#;

    let mut engine = IncrementalEngine::new(&vfs);
    let upd = engine.compile_cold(doc.as_bytes(), &vfs);
    assert!(
        upd.diagnostics
            .iter()
            .all(|d| !matches!(d.severity, Severity::Error | Severity::Approximation)),
        "expected 0 errors and 0 approximations, got: {:?}",
        upd.diagnostics
    );

    // Exact dimensions measured from pdfTeX 3.141592653 (`pdflatex`):
    let expected_pdflatex_pt = [
        (540.60236f64, 191.48575f64),
        (538.00859, 373.39394),
        (150.0, 99.99821),
        (284.52756, 158.06886),
        (227.62204, 139.65257),
    ];
    let lines: Vec<&str> = upd
        .transcript
        .terminal()
        .lines()
        .filter(|l| l.contains("pt,"))
        .collect();
    assert_eq!(lines.len(), expected_pdflatex_pt.len(), "terminal: {}", upd.transcript.terminal());
    for (i, (&line, &(exp_w, exp_h))) in lines.iter().zip(&expected_pdflatex_pt).enumerate() {
        let parts: Vec<f64> = line
            .split(',')
            .map(|p| p.trim().trim_end_matches("pt").parse::<f64>().unwrap())
            .collect();
        assert!(
            (parts[0] - exp_w).abs() < 0.015 && (parts[1] - exp_h).abs() < 0.015 && parts[2].abs() < 1e-5,
            "case {i} ({line}) diverged from pdflatex ({exp_w}pt, {exp_h}pt)"
        );
    }

    // Verify LayoutElement::Image crop flags and incremental == cold determinism when editing `trim`.
    let imgs: Vec<_> = engine
        .pages()
        .iter()
        .flat_map(|p| &p.elements)
        .filter_map(|el| match el {
            ferritex_layout::LayoutElement::Image { crop, .. } => Some(*crop),
            _ => None,
        })
        .collect();
    assert_eq!(imgs.len(), 5);
    assert!(imgs[0].unwrap().clip);
    assert!(!imgs[1].unwrap().clip);
    assert!(imgs[2].unwrap().clip);
    assert!(imgs[3].unwrap().clip);
    assert!(imgs[4].unwrap().clip);

    let edited = doc.replace("trim = 1.6cm 14cm 2cm 0cm", "trim = 2cm 12cm 2cm 1cm");
    engine.compile_incremental(edited.as_bytes(), &vfs);
    let mut cold = IncrementalEngine::new(&vfs);
    cold.compile_cold(edited.as_bytes(), &vfs);
    assert_eq!(engine.pages(), cold.pages());
}
