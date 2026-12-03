//! PDF font embedding against a real TeX Live installation (skipped without one).

use ferritex_layout::IncrementalEngine;
use ferritex_pdf::write_pdf_report;
use ferritex_vfs::{native::NativeVfs, VirtualFileSystem};

fn build_bytes(src: &str) -> Option<(Vec<u8>, Vec<String>)> {
    let dir = std::env::temp_dir().join(format!("ferritex-pdf-fonts-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let vfs = NativeVfs::new(&dir);
    vfs.read_pfb_for_tfm("cmr10")?; // no TeX Live Type 1 fonts: skip
    let mut engine = IncrementalEngine::new(&vfs);
    engine.compile_cold(src.as_bytes(), &vfs);
    let (pdf, warnings) = write_pdf_report(engine.pages(), Some(&engine.fonts), Some(&vfs));
    let _ = std::fs::remove_dir_all(&dir);
    Some((pdf, warnings))
}

fn build(src: &str) -> Option<(String, Vec<String>)> {
    let (pdf, warnings) = build_bytes(src)?;
    Some((String::from_utf8_lossy(&pdf).into_owned(), warnings))
}

#[test]
fn embeds_the_tex_fonts_by_name_with_tounicode_and_composed_accents() {
    let Some((pdf, warnings)) = build(
        "\\documentclass{article}\n\\begin{document}\nCaf\u{e9} \u{201c}quoted\u{201d} \u{141}\u{f3}d\u{17a}\n$\\ell \\le x_i$\n\\end{document}\n",
    ) else {
        eprintln!("TeX Live Type 1 fonts not found; skipping");
        return;
    };
    assert!(warnings.is_empty(), "{warnings:?}");
    let has_font = |name: &str| pdf.match_indices(&format!("+{name} ")).count() > 0;
    assert!(has_font("CMR10"), "CMR10 not embedded as a subset");
    assert!(has_font("CMMI10"), "CMMI10 not embedded for math italic");
    assert!(has_font("CMSY10"), "CMSY10 not embedded for \\le");
    assert!(pdf.len() < 120_000, "fonts not subset: {} bytes", pdf.len());
    assert!(pdf.contains("/ToUnicode"), "no ToUnicode CMaps");
    // CMR10 has no precomposed é: it is composed from e and the acute accent.
    assert!(pdf.contains("/acute"), "acute accent glyph not used");
    assert!(pdf.contains("/quotedblleft"), "curly quotes not drawn with their glyphs");
    assert!(pdf.contains("/suppress"), "Ł not composed from L and the suppress glyph");
    assert!(pdf.contains("/lscript"), "\\ell not drawn with lscript");
    assert!(!pdf.contains("/BaseFont /Times-Roman"), "fell back to a base-14 font");
}

#[test]
fn composed_accents_do_not_poison_base_letters_and_use_spacing_modifiers() {
    let Some((pdf_bytes, warnings)) = build_bytes(
        "\\documentclass{article}\n\\begin{document}\n\\L{}ojasiewicz ICLR Erd\\H{o}s--R\\'enyi\n\\end{document}\n",
    ) else {
        eprintln!("TeX Live Type 1 fonts not found; skipping");
        return;
    };
    assert!(warnings.is_empty(), "{warnings:?}");
    let pdf = String::from_utf8_lossy(&pdf_bytes);
    assert!(pdf.contains("/hungarumlaut"), "double acute \\H{{o}} must draw /hungarumlaut");
    assert!(pdf.contains("/suppress"), "\\L must draw /suppress");

    let tmp_pdf = std::env::temp_dir().join(format!("ferritex-accents-{}.pdf", std::process::id()));
    std::fs::write(&tmp_pdf, &pdf_bytes).unwrap();
    if let Ok(out) = std::process::Command::new("pdftotext")
        .args(["-raw", "-enc", "UTF-8"])
        .arg(&tmp_pdf)
        .arg("-")
        .output()
    {
        if out.status.success() {
            let extracted = String::from_utf8_lossy(&out.stdout);
            assert!(
                extracted.contains("ICLR"),
                "\\L must not poison 'L' in subsequent words (got {extracted:?})"
            );
            assert!(
                !extracted.contains("IC\u{141}R"),
                "'L' was poisoned with Ł in ToUnicode (got {extracted:?})"
            );
            assert!(
                extracted.contains("Erdo\u{030b}s") || extracted.contains("Erd\u{0151}s"),
                "Erdős must stay a single unbroken word in pdftotext (got {extracted:?})"
            );
        }
    }
    let _ = std::fs::remove_file(&tmp_pdf);
}
