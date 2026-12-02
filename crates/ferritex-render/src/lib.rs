pub mod synctex;

use std::fmt::Write;

use ferritex_core::{
    base64_encode, inspect_graphic_bytes, ArrowKind, DashStyle, FontStyle, GraphicFormat,
    LinkTarget, VectorOp,
};
use ferritex_core::math_glyphs::{raw_glyph_code, raw_glyph_unicode};
use ferritex_layout::{IncrementalUpdate, LayoutElement, ShippedPage};
use ferritex_vfs::VirtualFileSystem;

pub use synctex::{
    synctex_forward, synctex_forward_json, synctex_inverse, synctex_inverse_json, write_synctex,
    write_synctex_files,
    SyncTexLocation, SyncTexRect,
};

/// Render a single `ShippedPage` to a high-precision SVG viewport with SyncTeX `data-line`
/// attributes for instant live preview updates (`~0.3-1.0 ms` per dirty page).
pub fn render_page_svg(page: &ShippedPage) -> String {
    render_page_svg_with_vfs(page, None)
}

pub fn render_page_svg_with_vfs(
    page: &ShippedPage,
    vfs: Option<&dyn VirtualFileSystem>,
) -> String {
    let w_bp = page.page_width.to_bp_f64();
    let h_bp = page.page_height.to_bp_f64();
    let mut svg = String::with_capacity(page.elements.len() * 120 + 384);

    let _ = write!(
        svg,
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w_bp:.2} {h_bp:.2}" data-page="{}" class="ftx-page-svg">"#,
        page.page_number
    );
    let bg_hex = page
        .page_bg_rgba
        .map(rgba_hex)
        .unwrap_or_else(|| String::from("#ffffff"));
    let _ = write!(
        svg,
        r#"<rect width="{w_bp:.2}" height="{h_bp:.2}" fill="{bg_hex}"/>"#
    );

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
                // Latin Modern's optical size for the TFM LaTeX uses at this size (cmr17 ->
                // 'LMR17'); pages that define these families get glyphs of the right widths, others
                // fall back to the 10pt faces.
                let optical = ferritex_fonts::latex_design_tfm(font.style, font.size_sp)
                    .and_then(|t| t.trim_start_matches(|c: char| c.is_ascii_alphabetic()).parse::<u32>().ok());
                let roman = |n: Option<u32>| match n {
                    Some(n) => format!("'LMR{n}','Latin Modern Roman','CMU Serif','Times New Roman',Georgia,serif"),
                    None => "'Latin Modern Roman','CMU Serif','Times New Roman',Georgia,serif".to_string(),
                };
                let (family, weight, style) = match font.style {
                    FontStyle::Roman => (roman(optical), "400", "normal"),
                    FontStyle::Bold => (roman(optical), "700", "normal"),
                    FontStyle::Italic | FontStyle::MathItalic => (roman(optical), "400", "italic"),
                    FontStyle::BoldItalic => (roman(optical), "700", "italic"),
                    FontStyle::Typewriter => (
                        match optical {
                            Some(n) => format!("'LMM{n}','Latin Modern Mono','CMU Typewriter Text','JetBrains Mono',monospace"),
                            None => "'Latin Modern Mono','CMU Typewriter Text','JetBrains Mono',monospace".to_string(),
                        },
                        "400",
                        "normal",
                    ),
                    FontStyle::MathSymbol | FontStyle::MathExtension => (
                        "'STIX Two Math','Latin Modern Math','Cambria Math',serif".to_string(),
                        "400",
                        "normal",
                    ),
                };

                let fill = rgba_hex(*color_rgba);
                let _ = write!(
                    svg,
                    r#"<text x="{x_bp:.2}" y="{y_bp:.2}" font-family="{family}" font-size="{size_bp:.2}" font-weight="{weight}" font-style="{style}" fill="{fill}""#
                );
                if font.expand_permille != 0 && width.to_bp_f64() > 0.5 {
                    let _ = write!(
                        svg,
                        r#" textLength="{:.2}" lengthAdjust="spacingAndGlyphs""#,
                        width.to_bp_f64()
                    );
                } else if width.to_bp_f64() > 0.5 && text.chars().count() > 1 {
                    // The run's width from the TFM: a web font with other metrics adjusts its
                    // letter spacing to it instead of running into the next word.
                    let _ = write!(
                        svg,
                        r#" textLength="{:.2}" lengthAdjust="spacing""#,
                        width.to_bp_f64()
                    );
                }
                if span.line > 0 {
                    let _ = write!(svg, r#" data-line="{}""#, span.line);
                }
                svg.push('>');
                if text.chars().any(|c| raw_glyph_code(c).is_some()) {
                    // Math glyphs addressed by TFM code: show a readable character.
                    let shown: String = text
                        .chars()
                        .map(|c| raw_glyph_code(c).map_or(c, |code| raw_glyph_unicode(font.style, code)))
                        .collect();
                    push_xml_escaped(&mut svg, &shown);
                } else if text.chars().any(|c| ('\u{FB00}'..='\u{FB04}').contains(&c)) {
                    // TeX's f-ligatures as letters: the browser's font makes the ligature
                    // (or not, if it has none), and copied text has the letters.
                    let letters: String = text
                        .chars()
                        .flat_map(|c| {
                            let s: &str = match c {
                                '\u{FB00}' => "ff",
                                '\u{FB01}' => "fi",
                                '\u{FB02}' => "fl",
                                '\u{FB03}' => "ffi",
                                '\u{FB04}' => "ffl",
                                _ => "",
                            };
                            if s.is_empty() { vec![c] } else { s.chars().collect() }
                        })
                        .collect();
                    push_xml_escaped(&mut svg, &letters);
                } else {
                    push_xml_escaped(&mut svg, text);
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
                let w = width.to_bp_f64().max(0.25);
                let h = height.to_bp_f64().max(0.35);
                let fill = rgba_hex(*color_rgba);
                let _ = write!(
                    svg,
                    r#"<rect x="{x_bp:.2}" y="{y_bp:.2}" width="{w:.2}" height="{h:.2}" fill="{fill}""#
                );
                if span.line > 0 {
                    let _ = write!(svg, r#" data-line="{}""#, span.line);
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
                                let _ = write!(
                                    svg,
                                    r#"<image x="{x_bp:.2}" y="{y_bp:.2}" width="{w:.2}" height="{h:.2}" preserveAspectRatio="none" href="data:{m};base64,{b64}"{rot_attr}"#
                                );
                                if span.line > 0 {
                                    let _ = write!(svg, r#" data-line="{}""#, span.line);
                                }
                                svg.push_str("/>");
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
                    push_xml_escaped(&mut svg, asset_path);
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
                    let _ = write!(svg, r#"<g data-line="{}">"#, span.line);
                    render_svg_vector_ops(&mut svg, ox, oy, ops);
                    svg.push_str("</g>");
                } else {
                    render_svg_vector_ops(&mut svg, ox, oy, ops);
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
                let href = match target {
                    LinkTarget::ExternalUrl(u) => u.clone(),
                    LinkTarget::InternalDest(d) => format!("#{d}"),
                };
                svg.push_str(r#"<a href=""#);
                push_xml_escaped(&mut svg, &href);
                if matches!(target, LinkTarget::ExternalUrl(_)) {
                    svg.push_str(r#"" target="_blank" rel="noopener">"#);
                } else {
                    svg.push_str(r#"">"#);
                }
                if let Some(bc) = border_rgba {
                    let bhex = rgba_hex(*bc);
                    let _ = write!(
                        svg,
                        r#"<rect x="{x_bp:.2}" y="{y_bp:.2}" width="{w:.2}" height="{h:.2}" fill="transparent" stroke="{bhex}" stroke-width="0.5"/>"#
                    );
                } else {
                    let _ = write!(
                        svg,
                        r#"<rect x="{x_bp:.2}" y="{y_bp:.2}" width="{w:.2}" height="{h:.2}" fill="transparent"/>"#
                    );
                }
                svg.push_str("</a>");
            }
            LayoutElement::Destination { name, x, top_y } => {
                let x_bp = x.to_bp_f64();
                let y_bp = top_y.to_bp_f64();
                svg.push_str(r#"<g id=""#);
                push_xml_escaped(&mut svg, name);
                let _ = write!(svg, r#"" transform="translate({x_bp:.2},{y_bp:.2})"/>"#);
            }
        }
    }

    svg.push_str("</svg>");
    svg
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
                let mut d = String::with_capacity(points.len() * 18);
                for (idx, &(px, py)) in points.iter().enumerate() {
                    let cmd = if idx == 0 { 'M' } else { 'L' };
                    let _ = write!(d, "{cmd}{:.2} {:.2} ", ox + px.to_bp_f64(), oy + py.to_bp_f64());
                }
                if *closed {
                    d.push('Z');
                }
                let stroke = stroke_rgba
                    .map(rgba_hex)
                    .unwrap_or_else(|| String::from("none"));
                let fill = fill_rgba
                    .map(rgba_hex)
                    .unwrap_or_else(|| String::from("none"));
                let lw = line_width.to_bp_f64().max(0.2);
                let dash_attr = svg_dash_attr(*dash);
                let _ = write!(
                    svg,
                    r#"<path d="{}" stroke="{stroke}" fill="{fill}" stroke-width="{lw:.2}"{dash_attr}/>"#,
                    d.trim_end()
                );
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
                let stroke = stroke_rgba
                    .map(rgba_hex)
                    .unwrap_or_else(|| String::from("none"));
                let lw = line_width.to_bp_f64().max(0.2);
                let dash_attr = svg_dash_attr(*dash);
                let _ = write!(
                    svg,
                    r#"<path d="M{:.2} {:.2} C{:.2} {:.2}, {:.2} {:.2}, {:.2} {:.2}" stroke="{stroke}" fill="none" stroke-width="{lw:.2}"{dash_attr}/>"#,
                    s0.0, s0.1, p1.0, p1.1, p2.0, p2.1, s3.0, s3.1
                );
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
                let stroke = stroke_rgba
                    .map(rgba_hex)
                    .unwrap_or_else(|| String::from("none"));
                let fill = fill_rgba
                    .map(rgba_hex)
                    .unwrap_or_else(|| String::from("none"));
                let lw = line_width.to_bp_f64().max(0.2);
                let dash_attr = svg_dash_attr(*dash);
                let _ = write!(
                    svg,
                    r#"<rect x="{:.2}" y="{:.2}" width="{:.2}" height="{:.2}" rx="{rx:.2}" stroke="{stroke}" fill="{fill}" stroke-width="{lw:.2}"{dash_attr}/>"#,
                    ox + x.to_bp_f64(),
                    oy + y.to_bp_f64(),
                    width.to_bp_f64(),
                    height.to_bp_f64()
                );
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
                let stroke = stroke_rgba
                    .map(rgba_hex)
                    .unwrap_or_else(|| String::from("none"));
                let fill = fill_rgba
                    .map(rgba_hex)
                    .unwrap_or_else(|| String::from("none"));
                let lw = line_width.to_bp_f64().max(0.2);
                let dash_attr = svg_dash_attr(*dash);
                let _ = write!(
                    svg,
                    r#"<ellipse cx="{:.2}" cy="{:.2}" rx="{:.2}" ry="{:.2}" stroke="{stroke}" fill="{fill}" stroke-width="{lw:.2}"{dash_attr}/>"#,
                    ox + cx.to_bp_f64(),
                    oy + cy.to_bp_f64(),
                    rx.to_bp_f64(),
                    ry.to_bp_f64()
                );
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
    let hex = rgba_hex(rgba);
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
        let _ = write!(
            svg,
            r#"<polygon points="{:.2},{:.2} {:.2},{:.2} {:.2},{:.2}" fill="{hex}"/>"#,
            tip.0,
            tip.1,
            bx + nx,
            by + ny,
            bx - nx,
            by - ny
        );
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
                let _ = write!(
                    svg,
                    r#"<line x1="{:.2}" y1="{:.2}" x2="{:.2}" y2="{:.2}" stroke="{hex}" stroke-width="{lw:.2}"/>"#,
                    p_start.0 + nx,
                    p_start.1 + ny,
                    p_start.0 - nx,
                    p_start.1 - ny
                );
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
    let mut out = String::with_capacity(update.dirty_page_indices.len() * 4096 + 512);
    out.push_str(r#"{"type":"delta","stats":{"#);
    let _ = write!(
        out,
        r#""was_incremental":{},"resumed_from_page":{},"pages_recompiled":{},"pages_reused":{},"total_pages":{},"cutoff_triggered":{},"cow_shared":{},"cow_total":{},"memo_reused":{},"diff_lookup_us":{},"restore_us":{},"first_page_us":{},"compile_us":{}"#,
        st.was_incremental,
        st.resumed_from_page,
        st.pages_recompiled,
        st.pages_reused_via_cutoff,
        st.total_pages,
        st.cutoff_triggered,
        st.shared_cow_blocks.0,
        st.shared_cow_blocks.1,
        st.memoized_boxes_reused,
        st.timings.diff_and_lookup_us,
        st.timings.checkpoint_restore_us,
        st.timings.first_page_ready_us,
        st.timings.total_compile_us,
    );
    out.push_str(r#"},"dirty_pages":["#);

    let mut first = true;
    for &idx in &update.dirty_page_indices {
        if let Some(page) = all_pages.get(idx) {
            if !first {
                out.push(',');
            }
            first = false;
            let svg = render_page_svg_with_vfs(page, vfs);
            let _ = write!(
                out,
                r#"{{"index":{idx},"page_number":{},"svg":""#,
                page.page_number
            );
            push_json_escaped(&mut out, &svg);
            out.push_str(r#""}"#);
        }
    }
    out.push_str(r#"],"diagnostics":["#);
    for (i, d) in update.diagnostics.iter().take(10).enumerate() {
        if i > 0 {
            out.push(',');
        }
        let _ = write!(out, r#"{{"line":{},"msg":""#, d.span.line);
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

fn rgba_hex(rgba: u32) -> String {
    let r = (rgba >> 24) & 0xff;
    let g = (rgba >> 16) & 0xff;
    let b = (rgba >> 8) & 0xff;
    format!("#{r:02x}{g:02x}{b:02x}")
}

fn push_xml_escaped(out: &mut String, s: &str) {
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(ch),
        }
    }
}

pub fn push_json_escaped(out: &mut String, s: &str) {
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
}
