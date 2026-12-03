//! Differential regression suite for the native LaTeX layer against `pdflatex`.
//!
//! `tests/native_semantics/cases.txt` holds LaTeX documents probing:
//!   - 10pt defaults and mutual independence of all LaTeX & package lengths/skips/muskips
//!     (`\setlength`, `\addtolength`, `\the`, rubber glue, `\parbox` local `\linewidth` sync),
//!   - e-TeX high user registers (`\dimen3500..4095`, `\count3500..4095`, `\skip3600..3870`,
//!     `\muskip3870`, `\toks3600..3870`, `\box3882`) remaining untouched by `\newdimen`,
//!     `\newlength`, `\newcount`, `\newskip`, `\newmuskip`, `\newtoks`, `\newbox`, `\newsavebox`
//!     and kernel scratch registers (`\dimen@`, `\@tempdima..c`, `\count@`, `\@tempcnta..b`,
//!     `\skip@`, `\@tempskipa..b`, `\toks@`, `\@temptokena`, `\@tempboxa`, `\epsfxsize`, `\epsfysize`),
//!   - LaTeX counters (`\newcounter`, `\setcounter`, `\addtocounter`, `\stepcounter`,
//!     `\refstepcounter`, `\value`, `\arabic`, `\roman`, `\Roman`, `\alph`, `\Alph`, `\fnsymbol`),
//!   - exact box measurement (`\settowidth`, `\settoheight`, `\settodepth`, `\sbox`, `\savebox`,
//!     `\usebox`, `\wd`, `\ht`, `\dp`),
//!   - `\phantom`, `\hphantom`, `\vphantom`, `\rule`, and `\makebox` box dimensions and page-1
//!     glyph coordinates (with zero approximations and zero phantom ink).
//!
//! `tests/native_semantics/expected.txt` was recorded offline from `pdflatex` by `generate.py`;
//! no `pdflatex` binary is invoked at `cargo test` time.

#![cfg(not(target_arch = "wasm32"))]

use std::collections::BTreeMap;
use std::path::Path;

use ferritex_core::math_glyphs::raw_glyph_code;
use ferritex_fonts::FontSystem;
use ferritex_layout::{IncrementalEngine, LayoutElement};
use ferritex_vfs::native::NativeVfs;
use ferritex_vm::Severity;

const GLYPH_TOLERANCE_PT: f64 = 0.05;

fn parse_sections(text: &str) -> Vec<(String, Vec<String>)> {
    let mut out: Vec<(String, Vec<String>)> = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim_end();
        if trimmed.starts_with('#') {
            continue;
        }
        if let Some(name) = trimmed.strip_prefix("=== ") {
            out.push((name.trim().to_string(), Vec::new()));
        } else if let Some(last) = out.last_mut() {
            last.1.push(trimmed.to_string());
        }
    }
    out
}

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

fn collect_page1_glyphs(engine: &IncrementalEngine) -> Vec<(String, char, f64, f64)> {
    let Some(page) = engine.pages().first() else {
        return Vec::new();
    };
    let fonts: &FontSystem = &engine.fonts;
    let mut out = Vec::new();
    for el in &page.elements {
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
                out.push((name.clone(), ch, gx.to_pt_f64(), baseline_y.to_pt_f64()));
                gx += fonts.glyph(*font, code).width;
            }
        }
    }
    out
}

#[test]
fn native_latex_semantics_match_pdflatex_ground_truth() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/native_semantics");
    let cases = parse_sections(&std::fs::read_to_string(dir.join("cases.txt")).expect("cases.txt"));
    let expected_map: BTreeMap<String, Vec<String>> = parse_sections(
        &std::fs::read_to_string(dir.join("expected.txt")).expect("expected.txt"),
    )
    .into_iter()
    .collect();

    let vfs = NativeVfs::new(".");
    let mut total_checks = 0usize;
    let mut failures: Vec<String> = Vec::new();

    for (name, body_lines) in &cases {
        let src = format!("{}\n", body_lines.join("\n").trim_matches('\n'));
        let exp_lines = expected_map
            .get(name)
            .unwrap_or_else(|| panic!("missing expected section {name}; run generate.py"));

        let mut engine = IncrementalEngine::new(&vfs);
        engine.max_print_line = 100_000;
        let upd = engine.compile_cold(src.as_bytes(), &vfs);

        for d in &upd.diagnostics {
            if d.severity == Severity::Error || d.severity == Severity::Approximation {
                failures.push(format!("{name}: unexpected {:?}: {}", d.severity, d.message));
            }
        }

        let got_typeouts: Vec<String> = upd
            .transcript
            .terminal()
            .lines()
            .map(str::trim)
            .filter(|l| l.starts_with(">> "))
            .map(ToOwned::to_owned)
            .collect();
        let want_typeouts: Vec<&String> = exp_lines
            .iter()
            .filter(|l| l.starts_with(">> "))
            .collect();

        total_checks += want_typeouts.len();
        if got_typeouts.len() != want_typeouts.len() {
            failures.push(format!(
                "{name}: expected {} `>>` lines, got {}",
                want_typeouts.len(),
                got_typeouts.len()
            ));
        }
        for (idx, want) in want_typeouts.iter().enumerate() {
            let got = got_typeouts.get(idx).map(String::as_str).unwrap_or("<missing>");
            if got != want.as_str() {
                failures.push(format!("{name} [#{idx}]: pdflatex `{want}` != ferritex `{got}`"));
            }
        }

        if name == "latex_counters_and_formatting" {
            let page_text: String = engine
                .pages()
                .first()
                .into_iter()
                .flat_map(|p| &p.elements)
                .filter_map(|el| match el {
                    LayoutElement::GlyphRun { text, .. } => Some(text.as_str()),
                    _ => None,
                })
                .collect();
            for sym in ['*', '\u{2020}', '\u{2021}', '\u{00a7}', '\u{00b6}'] {
                total_checks += 1;
                if !page_text.contains(sym) {
                    failures.push(format!(
                        "{name}: missing rendered \\fnsymbol `{sym}` in page text `{page_text}`"
                    ));
                }
            }
        }

        let want_glyphs: Vec<(String, String, f64, f64)> = exp_lines
            .iter()
            .filter_map(|l| l.strip_prefix("@GLYPH "))
            .map(|rest| {
                let mut it = rest.split_whitespace();
                let font = it.next().expect("font").to_string();
                let ch = it.next().expect("char").to_string();
                let x: f64 = it.next().expect("x").parse().expect("x");
                let y: f64 = it.next().expect("y").parse().expect("y");
                (font, ch, x, y)
            })
            .collect();
        if !want_glyphs.is_empty() {
            let got_glyphs = collect_page1_glyphs(&engine);
            total_checks += want_glyphs.len();
            if got_glyphs.len() != want_glyphs.len() {
                failures.push(format!(
                    "{name}: pdflatex has {} glyphs on page 1, Ferritex has {} ({got_glyphs:?})",
                    want_glyphs.len(),
                    got_glyphs.len()
                ));
            }
            let mut used = vec![false; got_glyphs.len()];
            for (wf, wc, wx, wy) in &want_glyphs {
                let wch = wc.chars().next().unwrap_or('?');
                let hit = got_glyphs.iter().enumerate().position(|(i, (gf, gc, gx, gy))| {
                    !used[i]
                        && gf == wf
                        && *gc == wch
                        && (gx - wx).abs() <= GLYPH_TOLERANCE_PT
                        && (gy - wy).abs() <= GLYPH_TOLERANCE_PT
                });
                match hit {
                    Some(i) => used[i] = true,
                    None => failures.push(format!(
                        "{name}: glyph {wf} `{wc}` at ({wx:.3}, {wy:.3}) missing in Ferritex ({got_glyphs:?})"
                    )),
                }
            }
        }
    }

    // Additional kernel scratch checks (`\muskip@`, `\@tempboxb`, `\@tempskipc`, `\@temptokenb`)
    // that are kernel/package-internal and must never alias user registers `3870..3885`.
    let extra_src = br#"\documentclass{article}
\makeatletter
\begin{document}
\muskip3870=4mu
\skip3873=9pt
\toks3872={userTok3872}
\setbox3883=\hbox{UserBox3883}
\muskip@=11mu
\@tempskipc=17pt
\@temptokenb={kernTokB}
\setbox\@tempboxb=\hbox{WWWW}
\typeout{>> EXTRA_m=\the\muskip3870|\the\muskip@}
\typeout{>> EXTRA_s=\the\skip3873|\the\@tempskipc}
\typeout{>> EXTRA_t=\the\toks3872|\the\@temptokenb}
\typeout{>> EXTRA_b=\the\wd3883|\the\wd\@tempboxb}
\end{document}
"#;
    let mut extra_engine = IncrementalEngine::new(&vfs);
    extra_engine.max_print_line = 100_000;
    let extra_upd = extra_engine.compile_cold(extra_src, &vfs);
    assert!(
        extra_upd
            .diagnostics
            .iter()
            .all(|d| d.severity != Severity::Error),
        "{:?}",
        extra_upd.diagnostics
    );
    let extra_lines: Vec<String> = extra_upd
        .transcript
        .terminal()
        .lines()
        .map(str::trim)
        .filter(|l| l.starts_with(">> "))
        .map(ToOwned::to_owned)
        .collect();
    let expected_extra = [
        ">> EXTRA_m=4.0mu|11.0mu",
        ">> EXTRA_s=9.0pt|17.0pt",
        ">> EXTRA_t=userTok3872|kernTokB",
        ">> EXTRA_b=56.88902pt|41.1112pt",
    ];
    total_checks += expected_extra.len();
    for (got, want) in extra_lines.iter().zip(expected_extra.iter()) {
        if got != want {
            failures.push(format!("extra_scratch: `{want}` != `{got}`"));
        }
    }
    if extra_lines.len() != expected_extra.len() {
        failures.push(format!(
            "extra_scratch: expected {} lines, got {:?}",
            expected_extra.len(),
            extra_lines
        ));
    }

    assert!(
        total_checks >= 200,
        "expected at least 200 checks in native_semantics, ran {total_checks}"
    );
    assert!(
        failures.is_empty(),
        "{} of {total_checks} native_semantics checks failed:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn incremental_compile_preserves_private_registers_saveboxes_and_phantoms() {
    let build_doc = |word: &str| -> String {
        let mut s = String::from(
            "\\documentclass{article}\n\
             \\newlength{\\customgap}\n\
             \\newsavebox{\\hdrbox}\n\
             \\setlength{\\unitlength}{7pt}\n\
             \\setlength{\\leftmargin}{21pt}\n\
             \\begin{document}\n\
             \\sbox{\\hdrbox}{HeaderTag}\n\
             \\settowidth{\\customgap}{WWWW}\n",
        );
        for i in 0..55 {
            let tag = if i == 28 { word } else { "anchor" };
            s.push_str(&format!(
                "Paragraph {i} ({tag}): \\usebox{{\\hdrbox}} A\\phantom{{WWWWWW}}B \
                 and E\\hphantom{{g\\rule{{12pt}}{{14pt}}}}F and G\\vphantom{{g}}H \
                 with gap \\the\\customgap\\ and unit \\the\\unitlength. \
                 Some steady filler text so the document spans multiple pages cleanly.\n\n"
            ));
        }
        s.push_str("\\end{document}\n");
        s
    };

    let vfs = NativeVfs::new(".");
    let v1 = build_doc("initial");
    let v2 = build_doc("modified_word");

    let mut inc = IncrementalEngine::new(&vfs);
    let cold1 = inc.compile_cold(v1.as_bytes(), &vfs);
    assert!(
        cold1.diagnostics.iter().all(|d| d.severity != Severity::Error),
        "{:?}",
        cold1.diagnostics
    );
    assert!(inc.pages().len() >= 2, "expected multi-page doc");

    let upd = inc.compile_incremental(v2.as_bytes(), &vfs);
    assert!(upd.stats.was_incremental);

    let mut oracle = IncrementalEngine::new(&vfs);
    oracle.compile_cold(v2.as_bytes(), &vfs);
    assert_eq!(inc.pages().len(), oracle.pages().len());
    for (i, (p_inc, p_cold)) in inc.pages().iter().zip(oracle.pages()).enumerate() {
        assert_eq!(
            p_inc.content_hash,
            p_cold.content_hash,
            "page {} diverged between incremental and cold compile",
            i + 1
        );
    }
}
