pub mod synctex;

use std::fmt::Write;

use ferritex_core::math_glyphs::{raw_glyph_code, raw_glyph_unicode};
use ferritex_core::{
    base64_encode, inspect_graphic_bytes, ArrowKind, DashStyle, FontStyle, GraphicFormat,
    LinkTarget, VectorOp,
};
use ferritex_layout::{IncrementalUpdate, LayoutElement, ShippedPage};
use ferritex_vfs::VirtualFileSystem;

pub use synctex::{
    synctex_forward, synctex_forward_json, synctex_inverse, synctex_inverse_json, write_synctex,
    write_synctex_files, SyncTexLocation, SyncTexRect,
};

const FAM_ROMAN_DEFAULT: &str =
    "'Latin Modern Roman','CMU Serif','Times New Roman',Georgia,serif";
const FAM_ROMAN_5: &str =
    "'LMR5','Latin Modern Roman','CMU Serif','Times New Roman',Georgia,serif";
const FAM_ROMAN_6: &str =
    "'LMR6','Latin Modern Roman','CMU Serif','Times New Roman',Georgia,serif";
const FAM_ROMAN_7: &str =
    "'LMR7','Latin Modern Roman','CMU Serif','Times New Roman',Georgia,serif";
const FAM_ROMAN_8: &str =
    "'LMR8','Latin Modern Roman','CMU Serif','Times New Roman',Georgia,serif";
const FAM_ROMAN_9: &str =
    "'LMR9','Latin Modern Roman','CMU Serif','Times New Roman',Georgia,serif";
const FAM_ROMAN_10: &str =
    "'LMR10','Latin Modern Roman','CMU Serif','Times New Roman',Georgia,serif";
const FAM_ROMAN_12: &str =
    "'LMR12','Latin Modern Roman','CMU Serif','Times New Roman',Georgia,serif";
const FAM_ROMAN_17: &str =
    "'LMR17','Latin Modern Roman','CMU Serif','Times New Roman',Georgia,serif";

const FAM_MONO_DEFAULT: &str =
    "'Latin Modern Mono','CMU Typewriter Text','JetBrains Mono',monospace";
const FAM_MONO_8: &str =
    "'LMM8','Latin Modern Mono','CMU Typewriter Text','JetBrains Mono',monospace";
const FAM_MONO_9: &str =
    "'LMM9','Latin Modern Mono','CMU Typewriter Text','JetBrains Mono',monospace";
const FAM_MONO_10: &str =
    "'LMM10','Latin Modern Mono','CMU Typewriter Text','JetBrains Mono',monospace";
const FAM_MONO_12: &str =
    "'LMM12','Latin Modern Mono','CMU Typewriter Text','JetBrains Mono',monospace";

const FAM_MATH: &str = "'STIX Two Math','Latin Modern Math','Cambria Math',serif";

#[inline]
fn roman_family_for_tfm(tfm: Option<&str>) -> &'static str {
    let Some(t) = tfm else {
        return FAM_ROMAN_DEFAULT;
    };
    let digits = t.trim_start_matches(|c: char| c.is_ascii_alphabetic());
    match digits {
        "5" => FAM_ROMAN_5,
        "6" => FAM_ROMAN_6,
        "7" => FAM_ROMAN_7,
        "8" => FAM_ROMAN_8,
        "9" => FAM_ROMAN_9,
        "10" => FAM_ROMAN_10,
        "12" => FAM_ROMAN_12,
        "17" => FAM_ROMAN_17,
        _ => FAM_ROMAN_DEFAULT,
    }
}

#[inline]
fn mono_family_for_tfm(tfm: Option<&str>) -> &'static str {
    let Some(t) = tfm else {
        return FAM_MONO_DEFAULT;
    };
    let digits = t.trim_start_matches(|c: char| c.is_ascii_alphabetic());
    match digits {
        "8" => FAM_MONO_8,
        "9" => FAM_MONO_9,
        "10" => FAM_MONO_10,
        "12" => FAM_MONO_12,
        _ => FAM_MONO_DEFAULT,
    }
}

#[inline]
fn svg_font_attrs(style: FontStyle, size_sp: ferritex_core::Scaled) -> (&'static str, &'static str, &'static str) {
    match style {
        FontStyle::MathSymbol | FontStyle::MathExtension => (FAM_MATH, "400", "normal"),
        FontStyle::BoldItalic => (FAM_ROMAN_DEFAULT, "700", "italic"),
        FontStyle::Typewriter => {
            let tfm = ferritex_fonts::latex_design_tfm(style, size_sp);
            (mono_family_for_tfm(tfm), "400", "normal")
        }
        FontStyle::Roman => {
            let tfm = ferritex_fonts::latex_design_tfm(style, size_sp);
            (roman_family_for_tfm(tfm), "400", "normal")
        }
        FontStyle::Bold => {
            let tfm = ferritex_fonts::latex_design_tfm(style, size_sp);
            (roman_family_for_tfm(tfm), "700", "normal")
        }
        FontStyle::Italic | FontStyle::MathItalic => {
            let tfm = ferritex_fonts::latex_design_tfm(style, size_sp);
            (roman_family_for_tfm(tfm), "400", "italic")
        }
    }
}

#[inline]
fn push_u32(out: &mut String, mut v: u32) {
    if v < 10 {
        out.push((b'0' + v as u8) as char);
        return;
    }
    let mut buf = [0u8; 10];
    let mut i = 10;
    while v > 0 {
        i -= 1;
        buf[i] = b'0' + (v % 10) as u8;
        v /= 10;
    }
    out.push_str(core::str::from_utf8(&buf[i..]).unwrap());
}

#[inline]
fn push_u64(out: &mut String, mut v: u64) {
    if v < 10 {
        out.push((b'0' + v as u8) as char);
        return;
    }
    let mut buf = [0u8; 20];
    let mut i = 20;
    while v > 0 {
        i -= 1;
        buf[i] = b'0' + (v % 10) as u8;
        v /= 10;
    }
    out.push_str(core::str::from_utf8(&buf[i..]).unwrap());
}

#[inline]
fn push_usize(out: &mut String, v: usize) {
    push_u64(out, v as u64);
}

#[inline]
fn push_f64_2(out: &mut String, v: f64) {
    if !v.is_finite() || v.abs() >= 1.0e12 {
        let _ = write!(out, "{v:.2}");
        return;
    }
    let cents = (v * 100.0).round() as i64;
    if cents == 0 {
        out.push_str("0.00");
        return;
    }
    let mut buf = [0u8; 24];
    let mut i = 24usize;
    let abs = cents.unsigned_abs();
    let frac = (abs % 100) as u8;
    let mut int_part = abs / 100;
    i -= 1;
    buf[i] = b'0' + (frac % 10);
    i -= 1;
    buf[i] = b'0' + (frac / 10);
    i -= 1;
    buf[i] = b'.';
    if int_part == 0 {
        i -= 1;
        buf[i] = b'0';
    } else {
        while int_part > 0 {
            i -= 1;
            buf[i] = b'0' + (int_part % 10) as u8;
            int_part /= 10;
        }
    }
    if cents < 0 {
        i -= 1;
        buf[i] = b'-';
    }
    out.push_str(core::str::from_utf8(&buf[i..]).unwrap());
}

#[inline]
fn push_rgba_hex(out: &mut String, rgba: u32) {
    let rgb = rgba >> 8;
    if rgb == 0 {
        out.push_str("#000000");
        return;
    }
    if rgb == 0x00ff_ffff {
        out.push_str("#ffffff");
        return;
    }
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let r = ((rgba >> 24) & 0xff) as usize;
    let g = ((rgba >> 16) & 0xff) as usize;
    let b = ((rgba >> 8) & 0xff) as usize;
    let buf = [
        b'#',
        HEX[r >> 4],
        HEX[r & 0x0f],
        HEX[g >> 4],
        HEX[g & 0x0f],
        HEX[b >> 4],
        HEX[b & 0x0f],
    ];
    out.push_str(core::str::from_utf8(&buf).unwrap());
}

/// Render a single `ShippedPage` to a high-precision SVG viewport with SyncTeX `data-line`
/// attributes for instant live preview updates.
pub fn render_page_svg(page: &ShippedPage) -> String {
    render_page_svg_with_vfs(page, None)
}

pub fn render_page_svg_with_vfs(
    page: &ShippedPage,
    vfs: Option<&dyn VirtualFileSystem>,
) -> String {
    let mut svg = String::with_capacity(page.elements.len() * 120 + 384);
    render_page_svg_into(&mut svg, page, vfs);
    svg
}

/// Render a slice of `ShippedPage`s to SVG strings, using multi-core `std::thread::scope`
/// workers when `pages.len() >= 8` on native targets (output is byte-for-byte identical to
/// calling `render_page_svg` in `0..N` order).
pub fn render_pages_svg(pages: &[ShippedPage]) -> Vec<String> {
    render_pages_svg_with_vfs(pages, None)
}

#[cfg(not(target_arch = "wasm32"))]
pub fn render_pages_svg_with_vfs(
    pages: &[ShippedPage],
    vfs: Option<&dyn VirtualFileSystem>,
) -> Vec<String> {
    if pages.len() < 8 {
        return pages
            .iter()
            .map(|p| render_page_svg_with_vfs(p, vfs))
            .collect();
    }
    let avail = std::thread::available_parallelism().map_or(1, |n| n.get());
    let workers = pages.len().div_ceil(4).min(avail).min(16);
    if workers <= 1 {
        return pages
            .iter()
            .map(|p| render_page_svg_with_vfs(p, vfs))
            .collect();
    }
    ferritex_core::par_chunks(
        pages,
        workers,
        ferritex_core::WORKER_STACK_SMALL,
        |_, chunk| {
            chunk
                .iter()
                .map(|p| render_page_svg_with_vfs(p, vfs))
                .collect::<Vec<_>>()
        },
    )
    .into_iter()
    .flatten()
    .collect()
}

#[cfg(target_arch = "wasm32")]
pub fn render_pages_svg_with_vfs(
    pages: &[ShippedPage],
    vfs: Option<&dyn VirtualFileSystem>,
) -> Vec<String> {
    pages
        .iter()
        .map(|p| render_page_svg_with_vfs(p, vfs))
        .collect()
}

fn render_page_svg_into(
    svg: &mut String,
    page: &ShippedPage,
    vfs: Option<&dyn VirtualFileSystem>,
) {
    let w_bp = page.page_width.to_bp_f64();
    let h_bp = page.page_height.to_bp_f64();

    svg.push_str(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 "#);
    push_f64_2(svg, w_bp);
    svg.push(' ');
    push_f64_2(svg, h_bp);
    svg.push_str(r#"" data-page=""#);
    push_usize(svg, page.page_number);
    svg.push_str(r#"" class="ftx-page-svg"><rect width=""#);
    push_f64_2(svg, w_bp);
    svg.push_str(r#"" height=""#);
    push_f64_2(svg, h_bp);
    svg.push_str(r#"" fill=""#);
    match page.page_bg_rgba {
        Some(c) => push_rgba_hex(svg, c),
        None => svg.push_str("#ffffff"),
    }
    svg.push_str(r#""/>"#);

    for el in &page.elements {
        match el {
            LayoutElement::GlyphRun {
                x,
                baseline_y,
                text,
                font,
                width,
                color_rgba,
                span,
            } => {
                let x_bp = x.to_bp_f64();
                let y_bp = baseline_y.to_bp_f64();
                let size_bp = font.size_sp.to_bp_f64();
                let w_run_bp = width.to_bp_f64();
                // Latin Modern's optical size for the TFM LaTeX uses at this size (cmr17 ->
                // 'LMR17'); pages that define these families get glyphs of the right widths, others
                // fall back to the 10pt faces.
                let (family, weight, style) = svg_font_attrs(font.style, font.size_sp);

                svg.push_str(r#"<text x=""#);
                push_f64_2(svg, x_bp);
                svg.push_str(r#"" y=""#);
                push_f64_2(svg, y_bp);
                svg.push_str(r#"" font-family=""#);
                svg.push_str(family);
                svg.push_str(r#"" font-size=""#);
                push_f64_2(svg, size_bp);
                svg.push_str(r#"" font-weight=""#);
                svg.push_str(weight);
                svg.push_str(r#"" font-style=""#);
                svg.push_str(style);
                svg.push_str(r#"" fill=""#);
                push_rgba_hex(svg, *color_rgba);
                svg.push('"');

                let multi_char = if text.is_ascii() {
                    text.len() > 1
                } else {
                    let mut it = text.chars();
                    it.next().is_some() && it.next().is_some()
                };

                if font.expand_permille != 0 && w_run_bp > 0.5 {
                    svg.push_str(r#" textLength=""#);
                    push_f64_2(svg, w_run_bp);
                    svg.push_str(r#"" lengthAdjust="spacingAndGlyphs""#);
                } else if w_run_bp > 0.5 && multi_char {
                    // The run's width from the TFM: a web font with other metrics adjusts its
                    // letter spacing to it instead of running into the next word.
                    svg.push_str(r#" textLength=""#);
                    push_f64_2(svg, w_run_bp);
                    svg.push_str(r#"" lengthAdjust="spacing""#);
                }
                if span.line > 0 {
                    svg.push_str(r#" data-line=""#);
                    push_u32(svg, span.line);
                    svg.push('"');
                }
                svg.push('>');
                if text.is_ascii() {
                    push_xml_escaped(svg, text);
                } else if text.chars().any(|c| raw_glyph_code(c).is_some()) {
                    // Math glyphs addressed by TFM code: show a readable character.
                    for c in text.chars() {
                        let mapped = raw_glyph_code(c)
                            .map_or(c, |code| raw_glyph_unicode(font.style, code));
                        push_xml_escaped_char(svg, mapped);
                    }
                } else if text.chars().any(|c| ('\u{FB00}'..='\u{FB04}').contains(&c)) {
                    // TeX's f-ligatures as letters: the browser's font makes the ligature
                    // (or not, if it has none), and copied text has the letters.
                    for c in text.chars() {
                        match c {
                            '\u{FB00}' => svg.push_str("ff"),
                            '\u{FB01}' => svg.push_str("fi"),
                            '\u{FB02}' => svg.push_str("fl"),
                            '\u{FB03}' => svg.push_str("ffi"),
                            '\u{FB04}' => svg.push_str("ffl"),
                            other => push_xml_escaped_char(svg, other),
                        }
                    }
                } else {
                    push_xml_escaped(svg, text);
                }
                svg.push_str("</text>");
            }
            LayoutElement::Rule {
                x,
                top_y,
                width,
                height,
                color_rgba,
                span,
            } => {
                let x_bp = x.to_bp_f64();
                let y_bp = top_y.to_bp_f64();
                let w = width.to_bp_f64().max(0.20);
                let h = height.to_bp_f64().max(0.20);
                svg.push_str(r#"<rect x=""#);
                push_f64_2(svg, x_bp);
                svg.push_str(r#"" y=""#);
                push_f64_2(svg, y_bp);
                svg.push_str(r#"" width=""#);
                push_f64_2(svg, w);
                svg.push_str(r#"" height=""#);
                push_f64_2(svg, h);
                svg.push_str(r#"" fill=""#);
                push_rgba_hex(svg, *color_rgba);
                svg.push('"');
                if span.line > 0 {
                    svg.push_str(r#" data-line=""#);
                    push_u32(svg, span.line);
                    svg.push('"');
                }
                svg.push_str("/>");
            }
            LayoutElement::Image {
                x,
                top_y,
                width,
                height,
                asset_path,
                angle_milli_deg,
                crop,
                span,
                ..
            } => {
                let x_bp = x.to_bp_f64();
                let y_bp = top_y.to_bp_f64();
                let w = width.to_bp_f64().max(1.0);
                let h = height.to_bp_f64().max(1.0);
                let rot_attr = if *angle_milli_deg != 0 {
                    let deg = -(*angle_milli_deg as f64) / 1000.0;
                    let cx = x_bp + w * 0.5;
                    let cy = y_bp + h * 0.5;
                    format!(r#" transform="rotate({deg:.2} {cx:.2} {cy:.2})""#)
                } else {
                    String::new()
                };

                let mut embedded = false;
                if let Some(fs) = vfs {
                    if let Some(bytes) = fs.read_file(asset_path) {
                        if let Some(meta) = inspect_graphic_bytes(&bytes) {
                            let mime = match meta.format {
                                GraphicFormat::Png => Some("image/png"),
                                GraphicFormat::Jpeg => Some("image/jpeg"),
                                GraphicFormat::Pdf => None,
                            };
                            if let Some(m) = mime {
                                let b64 = base64_encode(&bytes);
                                if let Some(c) = crop {
                                    let nw = c.nat_w.sp().max(1) as f64;
                                    let nh = c.nat_h.sp().max(1) as f64;
                                    let u0 = c.llx.sp() as f64 / nw;
                                    let v1 = c.ury.sp() as f64 / nh;
                                    let du = ((c.urx - c.llx).sp().abs() as f64 / nw).max(1e-4);
                                    let dv = ((c.ury - c.lly).sp().abs() as f64 / nh).max(1e-4);
                                    let full_w = w / du;
                                    let full_h = h / dv;
                                    let rel_x = -u0 * full_w;
                                    let rel_y = -(1.0 - v1) * full_h;
                                    let overflow = if c.clip { "hidden" } else { "visible" };
                                    if !rot_attr.is_empty() {
                                        let _ = write!(svg, "<g{rot_attr}>");
                                    }
                                    let _ = write!(
                                        svg,
                                        r#"<svg x="{x_bp:.2}" y="{y_bp:.2}" width="{w:.2}" height="{h:.2}" overflow="{overflow}"><image x="{rel_x:.2}" y="{rel_y:.2}" width="{full_w:.2}" height="{full_h:.2}" preserveAspectRatio="none" href="data:{m};base64,{b64}""#
                                    );
                                    if span.line > 0 {
                                        svg.push_str(r#" data-line=""#);
                                        push_u32(svg, span.line);
                                        svg.push('"');
                                    }
                                    svg.push_str("/></svg>");
                                    if !rot_attr.is_empty() {
                                        svg.push_str("</g>");
                                    }
                                } else {
                                    let _ = write!(
                                        svg,
                                        r#"<image x="{x_bp:.2}" y="{y_bp:.2}" width="{w:.2}" height="{h:.2}" preserveAspectRatio="none" href="data:{m};base64,{b64}"{rot_attr}"#
                                    );
                                    if span.line > 0 {
                                        svg.push_str(r#" data-line=""#);
                                        push_u32(svg, span.line);
                                        svg.push('"');
                                    }
                                    svg.push_str("/>");
                                }
                                embedded = true;
                            }
                        }
                    }
                }
                if !embedded {
                    let _ = write!(
                        svg,
                        r##"<g{rot_attr}><rect x="{x_bp:.2}" y="{y_bp:.2}" width="{w:.2}" height="{h:.2}" fill="#f8fafc" stroke="#94a3b8" stroke-width="0.6"/><text x="{:.2}" y="{:.2}" font-family="monospace" font-size="8" text-anchor="middle" fill="#475569">"##,
                        x_bp + w * 0.5,
                        y_bp + h * 0.5 + 3.0
                    );
                    push_xml_escaped(svg, asset_path);
                    svg.push_str("</text></g>");
                }
            }
            LayoutElement::VectorGraphic {
                x,
                top_y,
                ops,
                span,
                ..
            } => {
                let ox = x.to_bp_f64();
                let oy = top_y.to_bp_f64();
                if span.line > 0 {
                    svg.push_str(r#"<g data-line=""#);
                    push_u32(svg, span.line);
                    svg.push_str(r#"">"#);
                    render_svg_vector_ops(svg, ox, oy, ops);
                    svg.push_str("</g>");
                } else {
                    render_svg_vector_ops(svg, ox, oy, ops);
                }
            }
            LayoutElement::LinkAnnotation {
                x,
                top_y,
                width,
                height,
                target,
                border_rgba,
                ..
            } => {
                let x_bp = x.to_bp_f64();
                let y_bp = top_y.to_bp_f64();
                let w = width.to_bp_f64().max(1.0);
                let h = height.to_bp_f64().max(1.0);
                svg.push_str(r#"<a href=""#);
                match target {
                    LinkTarget::ExternalUrl(u) => {
                        push_xml_escaped(svg, u);
                        svg.push_str(r#"" target="_blank" rel="noopener">"#);
                    }
                    LinkTarget::InternalDest(d) => {
                        svg.push('#');
                        push_xml_escaped(svg, d);
                        svg.push_str(r#"">"#);
                    }
                }
                svg.push_str(r#"<rect x=""#);
                push_f64_2(svg, x_bp);
                svg.push_str(r#"" y=""#);
                push_f64_2(svg, y_bp);
                svg.push_str(r#"" width=""#);
                push_f64_2(svg, w);
                svg.push_str(r#"" height=""#);
                push_f64_2(svg, h);
                if let Some(bc) = border_rgba {
                    svg.push_str(r#"" fill="transparent" stroke=""#);
                    push_rgba_hex(svg, *bc);
                    svg.push_str(r#"" stroke-width="0.5"/>"#);
                } else {
                    svg.push_str(r#"" fill="transparent"/>"#);
                }
                svg.push_str("</a>");
            }
            LayoutElement::Write { .. } => {}
            LayoutElement::Destination { name, x, top_y } => {
                let x_bp = x.to_bp_f64();
                let y_bp = top_y.to_bp_f64();
                svg.push_str(r#"<g id=""#);
                push_xml_escaped(svg, name);
                svg.push_str(r#"" transform="translate("#);
                push_f64_2(svg, x_bp);
                svg.push(',');
                push_f64_2(svg, y_bp);
                svg.push_str(r#")"/>"#);
            }
        }
    }

    svg.push_str("</svg>");
}

fn render_svg_vector_ops(svg: &mut String, ox: f64, oy: f64, ops: &[VectorOp]) {
    for op in ops {
        match op {
            VectorOp::Path {
                points,
                closed,
                stroke_rgba,
                fill_rgba,
                line_width,
                dash,
                arrow,
            } => {
                if points.is_empty() {
                    continue;
                }
                svg.push_str(r#"<path d=""#);
                for (idx, &(px, py)) in points.iter().enumerate() {
                    if idx > 0 {
                        svg.push(' ');
                    }
                    svg.push(if idx == 0 { 'M' } else { 'L' });
                    push_f64_2(svg, ox + px.to_bp_f64());
                    svg.push(' ');
                    push_f64_2(svg, oy + py.to_bp_f64());
                }
                if *closed {
                    svg.push_str(" Z");
                }
                svg.push_str(r#"" stroke=""#);
                match stroke_rgba {
                    Some(c) => push_rgba_hex(svg, *c),
                    None => svg.push_str("none"),
                }
                svg.push_str(r#"" fill=""#);
                match fill_rgba {
                    Some(c) => push_rgba_hex(svg, *c),
                    None => svg.push_str("none"),
                }
                let lw = line_width.to_bp_f64().max(0.2);
                svg.push_str(r#"" stroke-width=""#);
                push_f64_2(svg, lw);
                svg.push('"');
                svg.push_str(svg_dash_attr(*dash));
                svg.push_str("/>");
                if let Some(sc) = stroke_rgba {
                    if points.len() >= 2 && *arrow != ArrowKind::None {
                        let p0 = (
                            ox + points[0].0.to_bp_f64(),
                            oy + points[0].1.to_bp_f64(),
                        );
                        let p1 = (
                            ox + points[1].0.to_bp_f64(),
                            oy + points[1].1.to_bp_f64(),
                        );
                        let pn_1 = (
                            ox + points[points.len() - 2].0.to_bp_f64(),
                            oy + points[points.len() - 2].1.to_bp_f64(),
                        );
                        let pn = (
                            ox + points[points.len() - 1].0.to_bp_f64(),
                            oy + points[points.len() - 1].1.to_bp_f64(),
                        );
                        emit_svg_arrows(svg, *arrow, p0, p1, pn_1, pn, lw, *sc);
                    }
                }
            }
            VectorOp::CubicBezier {
                start,
                c1,
                c2,
                end,
                stroke_rgba,
                line_width,
                dash,
                arrow,
            } => {
                let s0 = (ox + start.0.to_bp_f64(), oy + start.1.to_bp_f64());
                let p1 = (ox + c1.0.to_bp_f64(), oy + c1.1.to_bp_f64());
                let p2 = (ox + c2.0.to_bp_f64(), oy + c2.1.to_bp_f64());
                let s3 = (ox + end.0.to_bp_f64(), oy + end.1.to_bp_f64());
                let lw = line_width.to_bp_f64().max(0.2);
                svg.push_str(r#"<path d="M"#);
                push_f64_2(svg, s0.0);
                svg.push(' ');
                push_f64_2(svg, s0.1);
                svg.push_str(" C");
                push_f64_2(svg, p1.0);
                svg.push(' ');
                push_f64_2(svg, p1.1);
                svg.push_str(", ");
                push_f64_2(svg, p2.0);
                svg.push(' ');
                push_f64_2(svg, p2.1);
                svg.push_str(", ");
                push_f64_2(svg, s3.0);
                svg.push(' ');
                push_f64_2(svg, s3.1);
                svg.push_str(r#"" stroke=""#);
                match stroke_rgba {
                    Some(c) => push_rgba_hex(svg, *c),
                    None => svg.push_str("none"),
                }
                svg.push_str(r#"" fill="none" stroke-width=""#);
                push_f64_2(svg, lw);
                svg.push('"');
                svg.push_str(svg_dash_attr(*dash));
                svg.push_str("/>");
                if let Some(sc) = stroke_rgba {
                    if *arrow != ArrowKind::None {
                        emit_svg_arrows(svg, *arrow, s0, p1, p2, s3, lw, *sc);
                    }
                }
            }
            VectorOp::Rect {
                x,
                y,
                width,
                height,
                corner_radius,
                stroke_rgba,
                fill_rgba,
                line_width,
                dash,
            } => {
                let rx = corner_radius.to_bp_f64().max(0.0);
                let lw = line_width.to_bp_f64().max(0.2);
                svg.push_str(r#"<rect x=""#);
                push_f64_2(svg, ox + x.to_bp_f64());
                svg.push_str(r#"" y=""#);
                push_f64_2(svg, oy + y.to_bp_f64());
                svg.push_str(r#"" width=""#);
                push_f64_2(svg, width.to_bp_f64());
                svg.push_str(r#"" height=""#);
                push_f64_2(svg, height.to_bp_f64());
                svg.push_str(r#"" rx=""#);
                push_f64_2(svg, rx);
                svg.push_str(r#"" stroke=""#);
                match stroke_rgba {
                    Some(c) => push_rgba_hex(svg, *c),
                    None => svg.push_str("none"),
                }
                svg.push_str(r#"" fill=""#);
                match fill_rgba {
                    Some(c) => push_rgba_hex(svg, *c),
                    None => svg.push_str("none"),
                }
                svg.push_str(r#"" stroke-width=""#);
                push_f64_2(svg, lw);
                svg.push('"');
                svg.push_str(svg_dash_attr(*dash));
                svg.push_str("/>");
            }
            VectorOp::Ellipse {
                cx,
                cy,
                rx,
                ry,
                stroke_rgba,
                fill_rgba,
                line_width,
                dash,
            } => {
                let lw = line_width.to_bp_f64().max(0.2);
                svg.push_str(r#"<ellipse cx=""#);
                push_f64_2(svg, ox + cx.to_bp_f64());
                svg.push_str(r#"" cy=""#);
                push_f64_2(svg, oy + cy.to_bp_f64());
                svg.push_str(r#"" rx=""#);
                push_f64_2(svg, rx.to_bp_f64());
                svg.push_str(r#"" ry=""#);
                push_f64_2(svg, ry.to_bp_f64());
                svg.push_str(r#"" stroke=""#);
                match stroke_rgba {
                    Some(c) => push_rgba_hex(svg, *c),
                    None => svg.push_str("none"),
                }
                svg.push_str(r#"" fill=""#);
                match fill_rgba {
                    Some(c) => push_rgba_hex(svg, *c),
                    None => svg.push_str("none"),
                }
                svg.push_str(r#"" stroke-width=""#);
                push_f64_2(svg, lw);
                svg.push('"');
                svg.push_str(svg_dash_attr(*dash));
                svg.push_str("/>");
            }
            VectorOp::RawPdfLiteral(_) => {}
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_svg_arrows(
    svg: &mut String,
    arrow: ArrowKind,
    p_start: (f64, f64),
    p_after_start: (f64, f64),
    p_before_end: (f64, f64),
    p_end: (f64, f64),
    lw: f64,
    rgba: u32,
) {
    let head_len = (4.2 + lw * 1.6).min(8.5);
    let head_half_w = head_len * 0.44;

    let draw_tip = |svg: &mut String, from: (f64, f64), tip: (f64, f64)| {
        let dx = tip.0 - from.0;
        let dy = tip.1 - from.1;
        let len = (dx * dx + dy * dy).sqrt();
        if len < 1e-3 {
            return;
        }
        let ux = dx / len;
        let uy = dy / len;
        let bx = tip.0 - ux * head_len;
        let by = tip.1 - uy * head_len;
        let nx = -uy * head_half_w;
        let ny = ux * head_half_w;
        svg.push_str(r#"<polygon points=""#);
        push_f64_2(svg, tip.0);
        svg.push(',');
        push_f64_2(svg, tip.1);
        svg.push(' ');
        push_f64_2(svg, bx + nx);
        svg.push(',');
        push_f64_2(svg, by + ny);
        svg.push(' ');
        push_f64_2(svg, bx - nx);
        svg.push(',');
        push_f64_2(svg, by - ny);
        svg.push_str(r#"" fill=""#);
        push_rgba_hex(svg, rgba);
        svg.push_str(r#""/>"#);
    };

    match arrow {
        ArrowKind::End => draw_tip(svg, p_before_end, p_end),
        ArrowKind::Start => draw_tip(svg, p_after_start, p_start),
        ArrowKind::Both => {
            draw_tip(svg, p_after_start, p_start);
            draw_tip(svg, p_before_end, p_end);
        }
        ArrowKind::BarEnd => {
            draw_tip(svg, p_before_end, p_end);
            let dx = p_after_start.0 - p_start.0;
            let dy = p_after_start.1 - p_start.1;
            let len = (dx * dx + dy * dy).sqrt();
            if len > 1e-3 {
                let nx = (-dy / len) * head_half_w;
                let ny = (dx / len) * head_half_w;
                svg.push_str(r#"<line x1=""#);
                push_f64_2(svg, p_start.0 + nx);
                svg.push_str(r#"" y1=""#);
                push_f64_2(svg, p_start.1 + ny);
                svg.push_str(r#"" x2=""#);
                push_f64_2(svg, p_start.0 - nx);
                svg.push_str(r#"" y2=""#);
                push_f64_2(svg, p_start.1 - ny);
                svg.push_str(r#"" stroke=""#);
                push_rgba_hex(svg, rgba);
                svg.push_str(r#"" stroke-width=""#);
                push_f64_2(svg, lw);
                svg.push_str(r#""/>"#);
            }
        }
        ArrowKind::None => {}
    }
}

fn svg_dash_attr(dash: DashStyle) -> &'static str {
    match dash {
        DashStyle::Solid => "",
        DashStyle::Dashed => r#" stroke-dasharray="4 2.5""#,
        DashStyle::Dotted => r#" stroke-dasharray="1.2 2""#,
        DashStyle::DashDotted => r#" stroke-dasharray="4 2 1.2 2""#,
    }
}

/// Serialize ONLY the dirty pages + sub-millisecond incremental engine telemetry into a
/// compact JSON frame for WebSocket or WebAssembly WebWorker transfer.
pub fn serialize_live_delta_json(
    update: &IncrementalUpdate,
    all_pages: &[ShippedPage],
    render_us_out: &mut u64,
) -> String {
    serialize_live_delta_json_with_vfs(update, all_pages, None, render_us_out)
}

pub fn serialize_live_delta_json_with_vfs(
    update: &IncrementalUpdate,
    all_pages: &[ShippedPage],
    vfs: Option<&dyn VirtualFileSystem>,
    render_us_out: &mut u64,
) -> String {
    #[cfg(not(target_arch = "wasm32"))]
    let t0 = std::time::Instant::now();

    let st = &update.stats;
    let mut out = String::with_capacity(update.dirty_page_indices.len() * 24_576 + 512);
    out.push_str(r#"{"type":"delta","stats":{"was_incremental":"#);
    out.push_str(if st.was_incremental { "true" } else { "false" });
    out.push_str(r#","resumed_from_page":"#);
    push_usize(&mut out, st.resumed_from_page);
    out.push_str(r#","pages_recompiled":"#);
    push_usize(&mut out, st.pages_recompiled);
    out.push_str(r#","pages_reused":"#);
    push_usize(&mut out, st.pages_reused_via_cutoff);
    out.push_str(r#","total_pages":"#);
    push_usize(&mut out, st.total_pages);
    out.push_str(r#","cutoff_triggered":"#);
    out.push_str(if st.cutoff_triggered { "true" } else { "false" });
    out.push_str(r#","cow_shared":"#);
    push_usize(&mut out, st.shared_cow_blocks.0);
    out.push_str(r#","cow_total":"#);
    push_usize(&mut out, st.shared_cow_blocks.1);
    out.push_str(r#","memo_reused":"#);
    push_usize(&mut out, st.memoized_boxes_reused);
    out.push_str(r#","diff_lookup_us":"#);
    push_u64(&mut out, st.timings.diff_and_lookup_us);
    out.push_str(r#","restore_us":"#);
    push_u64(&mut out, st.timings.checkpoint_restore_us);
    out.push_str(r#","first_page_us":"#);
    push_u64(&mut out, st.timings.first_page_ready_us);
    out.push_str(r#","compile_us":"#);
    push_u64(&mut out, st.timings.total_compile_us);
    out.push_str(r#"},"dirty_pages":["#);

    append_dirty_pages_json(&mut out, &update.dirty_page_indices, all_pages, vfs);

    out.push_str(r#"],"diagnostics":["#);
    for (i, d) in update.diagnostics.iter().take(10).enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(r#"{"line":"#);
        push_u32(&mut out, d.span.line);
        out.push_str(r#","msg":""#);
        push_json_escaped(&mut out, &d.message);
        out.push_str(r#""}"#);
    }
    out.push_str("]}");

    #[cfg(not(target_arch = "wasm32"))]
    {
        *render_us_out = t0.elapsed().as_micros() as u64;
    }
    #[cfg(target_arch = "wasm32")]
    {
        *render_us_out = 0;
    }

    out
}

#[inline]
fn push_xml_escaped_char(out: &mut String, ch: char) {
    match ch {
        '&' => out.push_str("&amp;"),
        '<' => out.push_str("&lt;"),
        '>' => out.push_str("&gt;"),
        '"' => out.push_str("&quot;"),
        _ => out.push(ch),
    }
}

#[inline]
fn push_xml_escaped(out: &mut String, s: &str) {
    let bytes = s.as_bytes();
    let mut last = 0usize;
    for (i, &b) in bytes.iter().enumerate() {
        let esc = match b {
            b'&' => "&amp;",
            b'<' => "&lt;",
            b'>' => "&gt;",
            b'"' => "&quot;",
            _ => continue,
        };
        if last < i {
            out.push_str(&s[last..i]);
        }
        out.push_str(esc);
        last = i + 1;
    }
    if last == 0 {
        out.push_str(s);
    } else if last < bytes.len() {
        out.push_str(&s[last..]);
    }
}

pub fn push_json_escaped(out: &mut String, s: &str) {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let bytes = s.as_bytes();
    out.reserve(bytes.len() + bytes.len() / 16);
    let mut last = 0usize;
    for (i, &b) in bytes.iter().enumerate() {
        if b != b'"' && b != b'\\' && b >= 0x20 {
            continue;
        }
        if last < i {
            out.push_str(&s[last..i]);
        }
        match b {
            b'"' => out.push_str("\\\""),
            b'\\' => out.push_str("\\\\"),
            b'\n' => out.push_str("\\n"),
            b'\r' => out.push_str("\\r"),
            b'\t' => out.push_str("\\t"),
            c => {
                let seq = [
                    b'\\',
                    b'u',
                    b'0',
                    b'0',
                    HEX[(c >> 4) as usize],
                    HEX[(c & 0x0f) as usize],
                ];
                out.push_str(core::str::from_utf8(&seq).unwrap());
            }
        }
        last = i + 1;
    }
    if last == 0 {
        out.push_str(s);
    } else if last < bytes.len() {
        out.push_str(&s[last..]);
    }
}

fn append_dirty_pages_json_serial(
    out: &mut String,
    dirty_indices: &[usize],
    all_pages: &[ShippedPage],
    vfs: Option<&dyn VirtualFileSystem>,
) {
    let mut svg_buf = String::new();
    let mut first = true;
    for &idx in dirty_indices {
        if let Some(page) = all_pages.get(idx) {
            if !first {
                out.push(',');
            }
            first = false;
            svg_buf.clear();
            let est = page.elements.len() * 120 + 384;
            if svg_buf.capacity() < est {
                svg_buf.reserve(est - svg_buf.capacity());
            }
            render_page_svg_into(&mut svg_buf, page, vfs);
            out.push_str(r#"{"index":"#);
            push_usize(out, idx);
            out.push_str(r#","page_number":"#);
            push_usize(out, page.page_number);
            out.push_str(r#","svg":""#);
            push_json_escaped(out, &svg_buf);
            out.push_str(r#""}"#);
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn append_dirty_pages_json(
    out: &mut String,
    dirty_indices: &[usize],
    all_pages: &[ShippedPage],
    vfs: Option<&dyn VirtualFileSystem>,
) {
    if dirty_indices.len() < 8 {
        append_dirty_pages_json_serial(out, dirty_indices, all_pages, vfs);
        return;
    }
    let avail = std::thread::available_parallelism().map_or(1, |n| n.get());
    let workers = dirty_indices.len().div_ceil(4).min(avail).min(16);
    if workers <= 1 {
        append_dirty_pages_json_serial(out, dirty_indices, all_pages, vfs);
        return;
    }
    let fragments: Vec<String> = ferritex_core::par_chunks(
        dirty_indices,
        workers,
        ferritex_core::WORKER_STACK_SMALL,
        |_, chunk| {
            let mut frag = String::with_capacity(chunk.len() * 16_384);
            append_dirty_pages_json_serial(&mut frag, chunk, all_pages, vfs);
            frag
        },
    )
    .into_iter()
    .filter(|f| !f.is_empty())
    .collect();
    for (i, frag) in fragments.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(frag);
    }
}

#[cfg(target_arch = "wasm32")]
fn append_dirty_pages_json(
    out: &mut String,
    dirty_indices: &[usize],
    all_pages: &[ShippedPage],
    vfs: Option<&dyn VirtualFileSystem>,
) {
    append_dirty_pages_json_serial(out, dirty_indices, all_pages, vfs);
}

#[cfg(test)]
mod tests {
    use super::*;
    use ferritex_core::{FileId, FontKey, Scaled, SourceSpan};
    use ferritex_layout::{CompileStats, IncrementalUpdate};
    use ferritex_vm::Transcript;

    #[test]
    fn parallel_svg_pages_and_delta_json_match_serial_byte_for_byte() {
        let font = FontKey {
            style: FontStyle::Roman,
            size_sp: Scaled::from_pt_f64(10.0),
            tfm_id: 0,
            expand_permille: 0,
        };
        let pages: Vec<ShippedPage> = (1..=20)
            .map(|p| ShippedPage {
                page_number: p,
                display_number: p as i32,
                page_width: Scaled::from_pt_f64(612.0),
                page_height: Scaled::from_pt_f64(792.0),
                page_bg_rgba: None,
                elements: vec![
                    LayoutElement::GlyphRun {
                        x: Scaled::from_pt_f64(72.0),
                        baseline_y: Scaled::from_pt_f64(120.0),
                        text: format!("Page {p} — \u{FB01}rst & <escaped> \"quote\""),
                        font,
                        width: Scaled::from_pt_f64(180.0),
                        color_rgba: 0x0000_00ff,
                        span: SourceSpan::new(FileId::MAIN, (p * 10) as u32, (p * 10 + 8) as u32, p as u32),
                    },
                    LayoutElement::Rule {
                        x: Scaled::from_pt_f64(72.0),
                        top_y: Scaled::from_pt_f64(140.0),
                        width: Scaled::from_pt_f64(200.0),
                        height: Scaled::from_pt_f64(0.8),
                        color_rgba: 0x1d4e_d8ff,
                        span: SourceSpan::new(FileId::MAIN, (p * 10 + 9) as u32, (p * 10 + 10) as u32, p as u32),
                    },
                ],
                outlines: Vec::new(),
                content_hash: p as u128,
            })
            .collect();

        let par_svgs = render_pages_svg(&pages);
        let ser_svgs: Vec<String> = pages.iter().map(render_page_svg).collect();
        assert_eq!(par_svgs, ser_svgs);

        let upd = IncrementalUpdate {
            dirty_page_indices: (0..pages.len()).collect(),
            stats: CompileStats::default(),
            diagnostics: Vec::new(),
            approximation_count: 0,
            transcript: Transcript::new(),
        };
        let mut us = 0;
        let par_json = serialize_live_delta_json(&upd, &pages, &mut us);
        let mut expected_dirty = String::new();
        append_dirty_pages_json_serial(&mut expected_dirty, &upd.dirty_page_indices, &pages, None);
        assert!(par_json.contains(&expected_dirty));
    }
}
