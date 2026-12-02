//! Math typesetting checked glyph by glyph against pdfTeX.
//!
//! `tests/math_positions/cases.txt` holds small documents (scripts, fractions, radicals,
//! accents, limits, delimiters of every size, symbol fonts, arrays, numbered and aligned
//! displays, displays after displays/headings/`\noindent`, `\eqno`/`\leqno`, an 11pt
//! document, physics and siunitx). `expected.txt` holds the font and origin of every glyph
//! pdfTeX 3.141592653-2.6-1.40.26 (TeX Live 2025) puts on page 1 of each, as `generate.py`
//! recorded them with `pdflatex` and `mutool draw -F stext` (origins converted from bp to pt,
//! measured from the top left of the page). Each of pdfTeX's glyphs must match a Ferritex
//! glyph (glyph runs split at the characters' TFM widths) in font and within 0.05pt in x and y:
//! inside a run, MuPDF advances by the PDF's `/Widths`, which pdfTeX rounds to 1/1000 em, so
//! the recorded positions drift from TeX's by a few hundredths of a point along a word.
//!
//! Needs TeX Live (fonts, hyphenation patterns), like the other tests that compile documents.

#![cfg(not(target_arch = "wasm32"))]

use ferritex_core::math_glyphs::raw_glyph_code;
use ferritex_fonts::FontSystem;
use ferritex_layout::{IncrementalEngine, LayoutElement};
use ferritex_vfs::native::NativeVfs;
use ferritex_vm::Severity;

const PREAMBLE: &str =
    "\\documentclass{article}\n\\usepackage{amsmath,amssymb}\n\\begin{document}\n";
/// Allowed difference in pt (see above for why it is not smaller).
const TOLERANCE_PT: f64 = 0.05;

fn sections(text: &str) -> Vec<(String, Vec<String>)> {
    let mut out: Vec<(String, Vec<String>)> = Vec::new();
    for line in text.lines() {
        if let Some(name) = line.strip_prefix("=== ") {
            out.push((name.trim().to_string(), Vec::new()));
        } else if let Some(last) = out.last_mut() {
            last.1.push(line.to_string());
        }
    }
    out
}

/// TFM code of a character of a glyph run (math glyphs carry their code; text is OT1).
fn tfm_code(ch: char) -> u8 {
    if let Some(c) = raw_glyph_code(ch) {
        return c;
    }
    match ch {
        'ﬀ' => 0x0B,
        'ﬁ' => 0x0C,
        'ﬂ' => 0x0D,
        'ﬃ' => 0x0E,
        'ﬄ' => 0x0F,
        '–' => 0x7B,
        '—' => 0x7C,
        '“' => 0x5C,
        '”' => 0x22,
        '’' => 0x27,
        '‘' => 0x60,
        c if (c as u32) < 128 => c as u8,
        _ => b'?',
    }
}

/// Every glyph on page 1: (font, x, y) in pt.
fn ferritex_glyphs(src: &str) -> Vec<(String, f64, f64)> {
    let vfs = NativeVfs::new(".");
    let mut engine = IncrementalEngine::new(&vfs);
    let upd = engine.compile_cold(src.as_bytes(), &vfs);
    assert!(
        upd.diagnostics
            .iter()
            .all(|d| d.severity != Severity::Error),
        "{:?}",
        upd.diagnostics
    );
    let fonts: &FontSystem = &engine.fonts;
    let mut out = Vec::new();
    for el in &engine.pages()[0].elements {
        if let LayoutElement::GlyphRun {
            x,
            baseline_y,
            text,
            font,
            ..
        } = el
        {
            let key = fonts.resolve(*font);
            let name = fonts.slot_tfm_name(key.tfm_id).to_ascii_uppercase();
            let mut gx = *x;
            for ch in text.chars() {
                if ch == ' ' {
                    continue;
                }
                let code = tfm_code(ch);
                out.push((name.clone(), gx.to_pt_f64(), baseline_y.to_pt_f64()));
                gx += fonts.glyph(*font, code).width;
            }
        }
    }
    out
}

#[test]
fn math_glyphs_sit_where_pdftex_puts_them() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/math_positions");
    let cases = sections(&std::fs::read_to_string(dir.join("cases.txt")).expect("cases.txt"));
    let expected =
        sections(&std::fs::read_to_string(dir.join("expected.txt")).expect("expected.txt"));
    let mut failures = Vec::new();
    let mut total = 0usize;
    for (name, body) in &cases {
        let body = body.join("\n");
        let body = body.trim_matches('\n');
        let src = if body.starts_with("\\documentclass") {
            format!("{body}\n")
        } else {
            format!("{PREAMBLE}{body}\n\\end{{document}}\n")
        };
        let want: Vec<(String, f64, f64)> = expected
            .iter()
            .find(|(n, _)| n == name)
            .unwrap_or_else(|| panic!("no expected glyphs for {name}; run generate.py"))
            .1
            .iter()
            .filter(|l| !l.is_empty())
            .map(|l| {
                let mut it = l.split_whitespace();
                let f = it.next().expect("font").to_string();
                let x: f64 = it.next().expect("x").parse().expect("x");
                let y: f64 = it.next().expect("y").parse().expect("y");
                (f, x, y)
            })
            .collect();
        let got = ferritex_glyphs(&src);
        total += want.len();
        if got.len() != want.len() {
            failures.push(format!(
                "{name}: pdfTeX has {} glyphs, Ferritex {}",
                want.len(),
                got.len()
            ));
        }
        let mut used = vec![false; got.len()];
        for (f, x, y) in &want {
            let hit = got.iter().enumerate().position(|(i, (gf, gx, gy))| {
                !used[i]
                    && gf == f
                    && (gx - x).abs() <= TOLERANCE_PT
                    && (gy - y).abs() <= TOLERANCE_PT
            });
            match hit {
                Some(i) => used[i] = true,
                None => {
                    let near = got
                        .iter()
                        .filter(|(gf, ..)| gf == f)
                        .min_by(|a, b| {
                            let da = (a.1 - x).abs() + (a.2 - y).abs();
                            let db = (b.1 - x).abs() + (b.2 - y).abs();
                            da.total_cmp(&db)
                        })
                        .map(|(_, gx, gy)| format!(" (nearest {f} at {gx:.3},{gy:.3})"))
                        .unwrap_or_default();
                    failures.push(format!("{name}: {f} at {x:.3},{y:.3} not found{near}"));
                }
            }
        }
    }
    assert!(total > 500, "only {total} expected glyphs");
    assert!(
        failures.is_empty(),
        "{} of {total} glyphs differ from pdfTeX:\n{}",
        failures.len(),
        failures
            .iter()
            .take(40)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
}
