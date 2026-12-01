use ferritex_core::{FontKey, FontStyle, Scaled, SourceSpan, VectorOp};
use ferritex_fonts::FontSystem;
use ferritex_vm::{MathAccentKind, MathAtomKind, MathNode};

use crate::boxes::{LayoutBox, LayoutElement};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MathStyle {
    Display,
    Text,
    Script,
    ScriptScript,
}

impl MathStyle {
    pub fn script_style(self) -> Self {
        match self {
            Self::Display | Self::Text => Self::Script,
            Self::Script | Self::ScriptScript => Self::ScriptScript,
        }
    }

    pub fn scale_factor(self) -> f64 {
        match self {
            Self::Display | Self::Text => 1.0,
            Self::Script => 0.70,
            Self::ScriptScript => 0.52,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum AtomClass {
    Ord,
    Op,
    Bin,
    Rel,
    Open,
    Close,
    Punct,
}

/// Typesets a list of `MathNode`s into a positioned `LayoutBox` using Knuth Appendix-G
/// math axis, fraction/binomial clearance, matrices, radical overbars, and operator spacing rules.
pub fn layout_math_list(
    nodes: &[MathNode],
    style: MathStyle,
    base_size: Scaled,
    color_rgba: u32,
    fonts: &FontSystem,
    span: SourceSpan,
) -> LayoutBox {
    let cur_size =
        Scaled::from_sp(((base_size.sp() as f64) * style.scale_factor()).round() as i32);
    let axis_h = Scaled::from_sp(((cur_size.sp() as f64) * 0.25).round() as i32);
    let thin_mu = Scaled::from_sp(((cur_size.sp() as f64) * 0.1667).round() as i32);
    let med_mu = Scaled::from_sp(((cur_size.sp() as f64) * 0.2222).round() as i32);
    let thick_mu = Scaled::from_sp(((cur_size.sp() as f64) * 0.2778).round() as i32);

    let mut cursor_x = Scaled::ZERO;
    let mut max_h = Scaled::ZERO;
    let mut max_d = Scaled::ZERO;
    let mut elements = Vec::new();
    let mut prev_class: Option<AtomClass> = None;

    for node in nodes {
        let cur_class = classify_atom(&node.nucleus.kind, prev_class);
        if let Some(prev) = prev_class {
            let kern = inter_atom_space(prev, cur_class, style, thin_mu, med_mu, thick_mu);
            cursor_x += kern;
        }

        let is_big_op_limits =
            style == MathStyle::Display && matches!(node.nucleus.kind, MathAtomKind::BigOp(_));

        let nuc_box = layout_atom(
            &node.nucleus.kind,
            style,
            base_size,
            cur_size,
            axis_h,
            color_rgba,
            fonts,
            node.nucleus.span,
        );

        if is_big_op_limits && (node.sup.is_some() || node.sub.is_some()) {
            let sup_box = node.sup.as_ref().map(|s| {
                layout_math_list(
                    s,
                    style.script_style(),
                    base_size,
                    color_rgba,
                    fonts,
                    node.span,
                )
            });
            let sub_box = node.sub.as_ref().map(|s| {
                layout_math_list(
                    s,
                    style.script_style(),
                    base_size,
                    color_rgba,
                    fonts,
                    node.span,
                )
            });

            let mut total_w = nuc_box.width;
            if let Some(ref sp) = sup_box {
                total_w = total_w.max(sp.width);
            }
            if let Some(ref sb) = sub_box {
                total_w = total_w.max(sb.width);
            }

            let nuc_dx = Scaled::from_sp((total_w.sp() - nuc_box.width.sp()) / 2);
            blit_box(&mut elements, &nuc_box, cursor_x + nuc_dx, Scaled::ZERO);
            let mut h = nuc_box.height;
            let mut d = nuc_box.depth;
            let gap = Scaled::from_pt_f64(1.4);

            if let Some(sp) = sup_box {
                let sp_dx = Scaled::from_sp((total_w.sp() - sp.width.sp()) / 2);
                let baseline_shift = -(nuc_box.height + gap + sp.depth);
                blit_box(&mut elements, &sp, cursor_x + sp_dx, baseline_shift);
                h = nuc_box.height + gap + sp.height + sp.depth;
            }
            if let Some(sb) = sub_box {
                let sb_dx = Scaled::from_sp((total_w.sp() - sb.width.sp()) / 2);
                let baseline_shift = nuc_box.depth + gap + sb.height;
                blit_box(&mut elements, &sb, cursor_x + sb_dx, baseline_shift);
                d = nuc_box.depth + gap + sb.height + sb.depth;
            }

            cursor_x += total_w;
            max_h = max_h.max(h);
            max_d = max_d.max(d);
        } else {
            blit_box(&mut elements, &nuc_box, cursor_x, Scaled::ZERO);
            let mut adv_w = nuc_box.width;
            let mut h = nuc_box.height;
            let mut d = nuc_box.depth;

            if node.sup.is_some() || node.sub.is_some() {
                let script_x = cursor_x + nuc_box.width + Scaled::from_pt_f64(0.5);
                let mut script_w = Scaled::ZERO;

                let mut sup_shift_up =
                    Scaled::from_sp(((cur_size.sp() as f64) * 0.42).round() as i32)
                        .max(nuc_box.height - Scaled::from_sp(((cur_size.sp() as f64) * 0.25) as i32));

                let mut sub_shift_down =
                    Scaled::from_sp(((cur_size.sp() as f64) * 0.22).round() as i32)
                        .max(nuc_box.depth + Scaled::from_sp(((cur_size.sp() as f64) * 0.08) as i32));

                let sup_b = node.sup.as_ref().map(|s| {
                    layout_math_list(
                        s,
                        style.script_style(),
                        base_size,
                        color_rgba,
                        fonts,
                        node.span,
                    )
                });
                let sub_b = node.sub.as_ref().map(|s| {
                    layout_math_list(
                        s,
                        style.script_style(),
                        base_size,
                        color_rgba,
                        fonts,
                        node.span,
                    )
                });

                if let (Some(ref sp), Some(ref sb)) = (&sup_b, &sub_b) {
                    let clearance = (sup_shift_up - sp.depth) - (-sub_shift_down + sb.height);
                    let min_clr = Scaled::from_pt_f64(1.2);
                    if clearance < min_clr {
                        let deficit = min_clr - clearance;
                        sup_shift_up += Scaled::from_sp(deficit.sp() / 2);
                        sub_shift_down += Scaled::from_sp(deficit.sp() - deficit.sp() / 2);
                    }
                }

                if let Some(sp) = sup_b {
                    blit_box(&mut elements, &sp, script_x, -sup_shift_up);
                    script_w = script_w.max(sp.width);
                    h = h.max(sup_shift_up + sp.height);
                }
                if let Some(sb) = sub_b {
                    blit_box(&mut elements, &sb, script_x, sub_shift_down);
                    script_w = script_w.max(sb.width);
                    d = d.max(sub_shift_down + sb.depth);
                }

                adv_w += script_w + Scaled::from_pt_f64(0.8);
            }

            cursor_x += adv_w;
            max_h = max_h.max(h);
            max_d = max_d.max(d);
        }

        prev_class = Some(cur_class);
    }

    LayoutBox {
        width: cursor_x,
        height: max_h,
        depth: max_d,
        elements,
        span,
    }
}

fn classify_atom(kind: &MathAtomKind, prev: Option<AtomClass>) -> AtomClass {
    match kind {
        MathAtomKind::BigOp(_) | MathAtomKind::OperatorName(_) => AtomClass::Op,
        MathAtomKind::BinOp(_) => match prev {
            None
            | Some(
                AtomClass::Bin
                | AtomClass::Op
                | AtomClass::Rel
                | AtomClass::Open
                | AtomClass::Punct,
            ) => AtomClass::Ord,
            _ => AtomClass::Bin,
        },
        MathAtomKind::RelOp(_) => AtomClass::Rel,
        MathAtomKind::OpenDelim(_) => AtomClass::Open,
        MathAtomKind::CloseDelim(_) => AtomClass::Close,
        MathAtomKind::Punct(_) => AtomClass::Punct,
        _ => AtomClass::Ord,
    }
}

fn inter_atom_space(
    left: AtomClass,
    right: AtomClass,
    style: MathStyle,
    thin: Scaled,
    med: Scaled,
    thick: Scaled,
) -> Scaled {
    let is_script = matches!(style, MathStyle::Script | MathStyle::ScriptScript);
    match (left, right) {
        (AtomClass::Ord, AtomClass::Op)
        | (AtomClass::Op, AtomClass::Ord)
        | (AtomClass::Op, AtomClass::Op) => thin,
        (AtomClass::Close, AtomClass::Op) => thin,
        (_, AtomClass::Bin) | (AtomClass::Bin, _) if !is_script => med,
        (_, AtomClass::Rel) | (AtomClass::Rel, _) if !is_script => {
            if matches!((left, right), (AtomClass::Rel, AtomClass::Rel)) {
                Scaled::ZERO
            } else {
                thick
            }
        }
        (AtomClass::Punct, _) if !is_script => thin,
        _ => Scaled::ZERO,
    }
}

#[allow(clippy::too_many_arguments)]
fn layout_atom(
    kind: &MathAtomKind,
    style: MathStyle,
    base_size: Scaled,
    cur_size: Scaled,
    axis_h: Scaled,
    color_rgba: u32,
    fonts: &FontSystem,
    span: SourceSpan,
) -> LayoutBox {
    match kind {
        MathAtomKind::Ord(ch) => {
            let f_style = if ch.is_ascii_alphabetic() {
                FontStyle::MathItalic
            } else {
                FontStyle::Roman
            };
            single_text_box(
                &ch.to_string(),
                FontKey::styled(f_style, cur_size),
                color_rgba,
                fonts,
                span,
            )
        }
        MathAtomKind::RomanChar(ch)
        | MathAtomKind::OpenDelim(ch)
        | MathAtomKind::CloseDelim(ch)
        | MathAtomKind::Punct(ch) => single_text_box(
            &ch.to_string(),
            FontKey::styled(FontStyle::Roman, cur_size),
            color_rgba,
            fonts,
            span,
        ),
        MathAtomKind::BoldChar(ch) => single_text_box(
            &ch.to_string(),
            FontKey::styled(FontStyle::Bold, cur_size),
            color_rgba,
            fonts,
            span,
        ),
        MathAtomKind::Symbol(s) | MathAtomKind::BinOp(s) | MathAtomKind::RelOp(s) => {
            single_text_box(
                s,
                FontKey::styled(FontStyle::Roman, cur_size),
                color_rgba,
                fonts,
                span,
            )
        }
        MathAtomKind::BigOp(s) => {
            let op_size = if style == MathStyle::Display {
                Scaled::from_sp(((cur_size.sp() as f64) * 1.45).round() as i32)
            } else {
                Scaled::from_sp(((cur_size.sp() as f64) * 1.15).round() as i32)
            };
            let mut b = single_text_box(
                s,
                FontKey::styled(FontStyle::Roman, op_size),
                color_rgba,
                fonts,
                span,
            );
            let half = Scaled::from_sp((b.height.sp() - b.depth.sp()) / 2);
            let shift_down = half - axis_h;
            let mut elems = Vec::new();
            blit_box(&mut elems, &b, Scaled::ZERO, shift_down);
            b.elements = elems;
            b.height = (b.height - shift_down).max(Scaled::ZERO);
            b.depth = (b.depth + shift_down).max(Scaled::ZERO);
            b
        }
        MathAtomKind::OperatorName(s) | MathAtomKind::Text(s) => single_text_box(
            s,
            FontKey::styled(FontStyle::Roman, cur_size),
            color_rgba,
            fonts,
            span,
        ),
        MathAtomKind::Space(w) => LayoutBox {
            width: *w,
            height: Scaled::ZERO,
            depth: Scaled::ZERO,
            elements: Vec::new(),
            span,
        },
        MathAtomKind::Group(inner) => {
            layout_math_list(inner, style, base_size, color_rgba, fonts, span)
        }
        MathAtomKind::Styled { style: fstyle, inner } => {
            let mut b = layout_math_list(inner, style, base_size, color_rgba, fonts, span);
            for el in &mut b.elements {
                if let LayoutElement::GlyphRun { font, .. } = el {
                    *font = FontKey::styled(*fstyle, font.size_sp);
                }
            }
            b
        }
        MathAtomKind::Frac {
            num,
            den,
            has_rule,
            left_delim,
            right_delim,
        } => {
            let inner_style = match style {
                MathStyle::Display => MathStyle::Text,
                other => other.script_style(),
            };
            let nb = layout_math_list(num, inner_style, base_size, color_rgba, fonts, span);
            let db = layout_math_list(den, inner_style, base_size, color_rgba, fonts, span);
            let pad = Scaled::from_pt_f64(1.4);
            let rule_t = if *has_rule {
                Scaled::from_pt_f64(0.42)
            } else {
                Scaled::ZERO
            };
            let clr = if style == MathStyle::Display {
                Scaled::from_pt_f64(2.2)
            } else {
                Scaled::from_pt_f64(1.3)
            };
            let inner_w = nb.width.max(db.width) + pad + pad;

            let num_shift_up = axis_h + clr + nb.depth + Scaled::from_sp(rule_t.sp() / 2);
            let den_shift_down = -axis_h + clr + db.height + Scaled::from_sp(rule_t.sp() / 2);

            let mut core_elems = Vec::new();
            let num_x = Scaled::from_sp((inner_w.sp() - nb.width.sp()) / 2);
            let den_x = Scaled::from_sp((inner_w.sp() - db.width.sp()) / 2);
            blit_box(&mut core_elems, &nb, num_x, -num_shift_up);
            blit_box(&mut core_elems, &db, den_x, den_shift_down);

            if *has_rule {
                core_elems.push(LayoutElement::Rule {
                    x: Scaled::from_pt_f64(0.6),
                    top_y: -axis_h - Scaled::from_sp(rule_t.sp() / 2),
                    width: inner_w - Scaled::from_pt_f64(1.2),
                    height: rule_t,
                    color_rgba,
                    span,
                });
            }

            let core_box = LayoutBox {
                width: inner_w,
                height: num_shift_up + nb.height,
                depth: den_shift_down + db.depth,
                elements: core_elems,
                span,
            };
            wrap_tall_delimiters(
                core_box,
                *left_delim,
                *right_delim,
                axis_h,
                color_rgba,
                fonts,
                span,
            )
        }
        MathAtomKind::Matrix {
            rows,
            left_delim,
            right_delim,
        } => {
            if rows.is_empty() {
                return LayoutBox::default();
            }
            let col_count = rows.iter().map(|r| r.len()).max().unwrap_or(1).max(1);
            let mut col_widths = vec![Scaled::ZERO; col_count];
            let mut cell_boxes: Vec<Vec<LayoutBox>> = Vec::with_capacity(rows.len());
            let mut row_heights = Vec::with_capacity(rows.len());
            let mut row_depths = Vec::with_capacity(rows.len());

            for row in rows {
                let mut rb = Vec::with_capacity(row.len());
                let mut rh = Scaled::from_pt_f64(7.0);
                let mut rd = Scaled::from_pt_f64(2.5);
                for (c_idx, cell_nodes) in row.iter().enumerate() {
                    let cb = layout_math_list(
                        cell_nodes,
                        MathStyle::Text,
                        base_size,
                        color_rgba,
                        fonts,
                        span,
                    );
                    col_widths[c_idx] = col_widths[c_idx].max(cb.width);
                    rh = rh.max(cb.height);
                    rd = rd.max(cb.depth);
                    rb.push(cb);
                }
                row_heights.push(rh);
                row_depths.push(rd);
                cell_boxes.push(rb);
            }

            let col_gap = Scaled::from_pt_f64(8.0);
            let row_gap = Scaled::from_pt_f64(4.0);
            let total_inner_w: Scaled = col_widths
                .iter()
                .copied()
                .fold(Scaled::ZERO, |a, b| a + b)
                + Scaled::from_sp(col_gap.sp() * ((col_count.saturating_sub(1)) as i32));
            let total_h_span: Scaled = (0..rows.len())
                .map(|i| row_heights[i] + row_depths[i])
                .fold(Scaled::ZERO, |a, b| a + b)
                + Scaled::from_sp(row_gap.sp() * ((rows.len().saturating_sub(1)) as i32));

            // Center matrix vertically on `-axis_h`
            let top_y = -axis_h - Scaled::from_sp(total_h_span.sp() / 2);
            let mut cur_y = top_y;
            let mut elements = Vec::new();
            let left_align = *left_delim == Some('{') && right_delim.is_none();

            for (r_idx, rb) in cell_boxes.iter().enumerate() {
                let baseline_y = cur_y + row_heights[r_idx];
                let mut col_x = Scaled::ZERO;
                for (c_idx, cb) in rb.iter().enumerate() {
                    let dx = if left_align {
                        col_x
                    } else {
                        col_x + Scaled::from_sp((col_widths[c_idx].sp() - cb.width.sp()) / 2)
                    };
                    blit_box(&mut elements, cb, dx, baseline_y);
                    col_x += col_widths[c_idx] + col_gap;
                }
                cur_y += row_heights[r_idx] + row_depths[r_idx] + row_gap;
            }

            let core = LayoutBox {
                width: total_inner_w,
                height: (-top_y).max(Scaled::ZERO),
                depth: (top_y + total_h_span).max(Scaled::ZERO),
                elements,
                span,
            };
            wrap_tall_delimiters(
                core,
                *left_delim,
                *right_delim,
                axis_h,
                color_rgba,
                fonts,
                span,
            )
        }
        MathAtomKind::Sqrt { radicand } => {
            let rb = layout_math_list(radicand, style, base_size, color_rgba, fonts, span);
            let surd = single_text_box(
                "\u{221a}",
                FontKey::styled(FontStyle::Roman, cur_size),
                color_rgba,
                fonts,
                span,
            );
            let rule_t = Scaled::from_pt_f64(0.42);
            let clr = Scaled::from_pt_f64(1.4);
            let overbar_top = -(rb.height + clr + rule_t);

            let mut elements = Vec::new();
            blit_box(&mut elements, &surd, Scaled::ZERO, Scaled::ZERO);
            blit_box(&mut elements, &rb, surd.width, Scaled::ZERO);
            elements.push(LayoutElement::Rule {
                x: surd.width - Scaled::from_pt_f64(0.4),
                top_y: overbar_top,
                width: rb.width + Scaled::from_pt_f64(1.0),
                height: rule_t,
                color_rgba,
                span,
            });

            LayoutBox {
                width: surd.width + rb.width + Scaled::from_pt_f64(1.0),
                height: rb.height + clr + rule_t,
                depth: rb.depth.max(surd.depth),
                elements,
                span,
            }
        }
        MathAtomKind::Accent { kind, base } => {
            let mut bb = layout_math_list(base, style, base_size, color_rgba, fonts, span);
            let rule_t = Scaled::from_pt_f64(0.4);
            match kind {
                MathAccentKind::Bar => {
                    let top = -(bb.height + Scaled::from_pt_f64(1.3));
                    bb.elements.push(LayoutElement::Rule {
                        x: Scaled::ZERO,
                        top_y: top,
                        width: bb.width,
                        height: rule_t,
                        color_rgba,
                        span,
                    });
                    bb.height += Scaled::from_pt_f64(1.8);
                }
                _ => {
                    let glyph = match kind {
                        MathAccentKind::Hat => "^",
                        MathAccentKind::Tilde => "~",
                        MathAccentKind::Vec => "\u{2192}",
                        MathAccentKind::Dot => "\u{02d9}",
                        MathAccentKind::Ddot => "\u{00a8}",
                        MathAccentKind::Acute => "\u{00b4}",
                        MathAccentKind::Grave => "`",
                        MathAccentKind::Bar => "-",
                    };
                    let ab = single_text_box(
                        glyph,
                        FontKey::styled(
                            FontStyle::Roman,
                            Scaled::from_sp(((cur_size.sp() as f64) * 0.85) as i32),
                        ),
                        color_rgba,
                        fonts,
                        span,
                    );
                    let ax = Scaled::from_sp((bb.width.sp() - ab.width.sp()) / 2);
                    let ay = -(bb.height - Scaled::from_pt_f64(2.8));
                    blit_box(&mut bb.elements, &ab, ax, ay);
                    bb.height += Scaled::from_pt_f64(2.5);
                }
            }
            bb
        }
    }
}

fn build_extensible_delim_box(
    delim: char,
    top_y: Scaled,
    bot_y: Scaled,
    color_rgba: u32,
    span: SourceSpan,
) -> Option<LayoutBox> {
    let h_total = (bot_y - top_y).max(Scaled::from_pt_int(14));
    let lw = Scaled::from_pt_f64(0.58);
    let mut ops = Vec::new();
    let box_w: Scaled;

    match delim {
        '[' => {
            box_w = Scaled::from_pt_f64(4.2);
            let x0 = Scaled::from_pt_f64(0.9);
            let x1 = Scaled::from_pt_f64(3.6);
            ops.push(VectorOp::Path {
                points: vec![(x1, Scaled::ZERO), (x0, Scaled::ZERO), (x0, h_total), (x1, h_total)],
                closed: false,
                stroke_rgba: Some(color_rgba),
                fill_rgba: None,
                line_width: lw,
                dash: ferritex_core::DashStyle::Solid,
                arrow: ferritex_core::ArrowKind::None,
            });
        }
        ']' => {
            box_w = Scaled::from_pt_f64(4.2);
            let x0 = Scaled::from_pt_f64(0.6);
            let x1 = Scaled::from_pt_f64(3.3);
            ops.push(VectorOp::Path {
                points: vec![(x0, Scaled::ZERO), (x1, Scaled::ZERO), (x1, h_total), (x0, h_total)],
                closed: false,
                stroke_rgba: Some(color_rgba),
                fill_rgba: None,
                line_width: lw,
                dash: ferritex_core::DashStyle::Solid,
                arrow: ferritex_core::ArrowKind::None,
            });
        }
        '|' => {
            box_w = Scaled::from_pt_f64(3.4);
            let xm = Scaled::from_pt_f64(1.7);
            ops.push(VectorOp::Path {
                points: vec![(xm, Scaled::ZERO), (xm, h_total)],
                closed: false,
                stroke_rgba: Some(color_rgba),
                fill_rgba: None,
                line_width: lw,
                dash: ferritex_core::DashStyle::Solid,
                arrow: ferritex_core::ArrowKind::None,
            });
        }
        '\u{2016}' => {
            box_w = Scaled::from_pt_f64(5.2);
            let xa = Scaled::from_pt_f64(1.5);
            let xb = Scaled::from_pt_f64(3.7);
            for xk in [xa, xb] {
                ops.push(VectorOp::Path {
                    points: vec![(xk, Scaled::ZERO), (xk, h_total)],
                    closed: false,
                    stroke_rgba: Some(color_rgba),
                    fill_rgba: None,
                    line_width: lw,
                    dash: ferritex_core::DashStyle::Solid,
                    arrow: ferritex_core::ArrowKind::None,
                });
            }
        }
        '(' => {
            box_w = Scaled::from_pt_f64(4.8);
            let x_tip = Scaled::from_pt_f64(4.0);
            let x_bow = Scaled::from_pt_f64(0.4);
            ops.push(VectorOp::CubicBezier {
                start: (x_tip, Scaled::ZERO),
                c1: (x_bow, Scaled::from_sp(h_total.sp() / 5)),
                c2: (x_bow, Scaled::from_sp((h_total.sp() * 4) / 5)),
                end: (x_tip, h_total),
                stroke_rgba: Some(color_rgba),
                line_width: lw,
                dash: ferritex_core::DashStyle::Solid,
                arrow: ferritex_core::ArrowKind::None,
            });
        }
        ')' => {
            box_w = Scaled::from_pt_f64(4.8);
            let x_tip = Scaled::from_pt_f64(0.8);
            let x_bow = Scaled::from_pt_f64(4.4);
            ops.push(VectorOp::CubicBezier {
                start: (x_tip, Scaled::ZERO),
                c1: (x_bow, Scaled::from_sp(h_total.sp() / 5)),
                c2: (x_bow, Scaled::from_sp((h_total.sp() * 4) / 5)),
                end: (x_tip, h_total),
                stroke_rgba: Some(color_rgba),
                line_width: lw,
                dash: ferritex_core::DashStyle::Solid,
                arrow: ferritex_core::ArrowKind::None,
            });
        }
        '{' => {
            box_w = Scaled::from_pt_f64(5.6);
            let x_r = Scaled::from_pt_f64(4.8);
            let x_mid = Scaled::from_pt_f64(2.5);
            let x_cusp = Scaled::from_pt_f64(0.7);
            let ym = Scaled::from_sp(h_total.sp() / 2);
            let hook = Scaled::from_pt_f64(2.6).min(Scaled::from_sp(h_total.sp() / 6));
            ops.push(VectorOp::CubicBezier {
                start: (x_r, Scaled::ZERO),
                c1: (x_mid, Scaled::ZERO),
                c2: (x_mid, hook),
                end: (x_mid, hook + hook),
                stroke_rgba: Some(color_rgba),
                line_width: lw,
                dash: ferritex_core::DashStyle::Solid,
                arrow: ferritex_core::ArrowKind::None,
            });
            ops.push(VectorOp::Path {
                points: vec![(x_mid, hook + hook), (x_mid, ym - hook)],
                closed: false,
                stroke_rgba: Some(color_rgba),
                fill_rgba: None,
                line_width: lw,
                dash: ferritex_core::DashStyle::Solid,
                arrow: ferritex_core::ArrowKind::None,
            });
            ops.push(VectorOp::CubicBezier {
                start: (x_mid, ym - hook),
                c1: (x_mid, ym),
                c2: (x_cusp, ym),
                end: (x_cusp, ym),
                stroke_rgba: Some(color_rgba),
                line_width: lw,
                dash: ferritex_core::DashStyle::Solid,
                arrow: ferritex_core::ArrowKind::None,
            });
            ops.push(VectorOp::CubicBezier {
                start: (x_cusp, ym),
                c1: (x_cusp, ym),
                c2: (x_mid, ym),
                end: (x_mid, ym + hook),
                stroke_rgba: Some(color_rgba),
                line_width: lw,
                dash: ferritex_core::DashStyle::Solid,
                arrow: ferritex_core::ArrowKind::None,
            });
            ops.push(VectorOp::Path {
                points: vec![(x_mid, ym + hook), (x_mid, h_total - hook - hook)],
                closed: false,
                stroke_rgba: Some(color_rgba),
                fill_rgba: None,
                line_width: lw,
                dash: ferritex_core::DashStyle::Solid,
                arrow: ferritex_core::ArrowKind::None,
            });
            ops.push(VectorOp::CubicBezier {
                start: (x_mid, h_total - hook - hook),
                c1: (x_mid, h_total - hook),
                c2: (x_mid, h_total),
                end: (x_r, h_total),
                stroke_rgba: Some(color_rgba),
                line_width: lw,
                dash: ferritex_core::DashStyle::Solid,
                arrow: ferritex_core::ArrowKind::None,
            });
        }
        '}' => {
            box_w = Scaled::from_pt_f64(5.6);
            let x_l = Scaled::from_pt_f64(0.8);
            let x_mid = Scaled::from_pt_f64(3.1);
            let x_cusp = Scaled::from_pt_f64(4.9);
            let ym = Scaled::from_sp(h_total.sp() / 2);
            let hook = Scaled::from_pt_f64(2.6).min(Scaled::from_sp(h_total.sp() / 6));
            ops.push(VectorOp::CubicBezier {
                start: (x_l, Scaled::ZERO),
                c1: (x_mid, Scaled::ZERO),
                c2: (x_mid, hook),
                end: (x_mid, hook + hook),
                stroke_rgba: Some(color_rgba),
                line_width: lw,
                dash: ferritex_core::DashStyle::Solid,
                arrow: ferritex_core::ArrowKind::None,
            });
            ops.push(VectorOp::Path {
                points: vec![(x_mid, hook + hook), (x_mid, ym - hook)],
                closed: false,
                stroke_rgba: Some(color_rgba),
                fill_rgba: None,
                line_width: lw,
                dash: ferritex_core::DashStyle::Solid,
                arrow: ferritex_core::ArrowKind::None,
            });
            ops.push(VectorOp::CubicBezier {
                start: (x_mid, ym - hook),
                c1: (x_mid, ym),
                c2: (x_cusp, ym),
                end: (x_cusp, ym),
                stroke_rgba: Some(color_rgba),
                line_width: lw,
                dash: ferritex_core::DashStyle::Solid,
                arrow: ferritex_core::ArrowKind::None,
            });
            ops.push(VectorOp::CubicBezier {
                start: (x_cusp, ym),
                c1: (x_cusp, ym),
                c2: (x_mid, ym),
                end: (x_mid, ym + hook),
                stroke_rgba: Some(color_rgba),
                line_width: lw,
                dash: ferritex_core::DashStyle::Solid,
                arrow: ferritex_core::ArrowKind::None,
            });
            ops.push(VectorOp::Path {
                points: vec![(x_mid, ym + hook), (x_mid, h_total - hook - hook)],
                closed: false,
                stroke_rgba: Some(color_rgba),
                fill_rgba: None,
                line_width: lw,
                dash: ferritex_core::DashStyle::Solid,
                arrow: ferritex_core::ArrowKind::None,
            });
            ops.push(VectorOp::CubicBezier {
                start: (x_mid, h_total - hook - hook),
                c1: (x_mid, h_total - hook),
                c2: (x_mid, h_total),
                end: (x_l, h_total),
                stroke_rgba: Some(color_rgba),
                line_width: lw,
                dash: ferritex_core::DashStyle::Solid,
                arrow: ferritex_core::ArrowKind::None,
            });
        }
        _ => return None,
    }

    Some(LayoutBox {
        width: box_w,
        height: (-top_y).max(Scaled::ZERO),
        depth: bot_y.max(Scaled::ZERO),
        elements: vec![LayoutElement::VectorGraphic {
            x: Scaled::ZERO,
            top_y,
            width: box_w,
            height: h_total,
            ops,
            span,
        }],
        span,
    })
}

fn wrap_tall_delimiters(
    inner: LayoutBox,
    left_delim: Option<char>,
    right_delim: Option<char>,
    axis_h: Scaled,
    color_rgba: u32,
    fonts: &FontSystem,
    span: SourceSpan,
) -> LayoutBox {
    if left_delim.is_none() && right_delim.is_none() {
        return inner;
    }
    let span_v = (inner.height + inner.depth).max(Scaled::from_pt_int(12));
    let half_ext = Scaled::from_sp(span_v.sp() / 2) + Scaled::from_pt_f64(0.8);
    let sym_top_y = -axis_h - half_ext;
    let sym_bot_y = -axis_h + half_ext;

    let delim_size = Scaled::from_sp(((span_v.sp() as f64) * 0.85).round() as i32)
        .min(Scaled::from_pt_int(24));
    let mut elements = Vec::new();
    let mut x = Scaled::ZERO;

    if let Some(ld) = left_delim {
        if span_v > Scaled::from_pt_int(14) {
            if let Some(vbox) = build_extensible_delim_box(ld, sym_top_y, sym_bot_y, color_rgba, span) {
                blit_box(&mut elements, &vbox, x, Scaled::ZERO);
                x += vbox.width + Scaled::from_pt_f64(1.2);
            }
        } else {
            let mut lb = single_text_box(
                &ld.to_string(),
                FontKey::styled(FontStyle::Roman, delim_size),
                color_rgba,
                fonts,
                span,
            );
            let half = Scaled::from_sp((lb.height.sp() - lb.depth.sp()) / 2);
            let dy = half - axis_h;
            blit_box(&mut elements, &lb, x, dy);
            lb.width += Scaled::from_pt_f64(1.0);
            x += lb.width;
        }
    }

    blit_box(&mut elements, &inner, x, Scaled::ZERO);
    x += inner.width;

    if let Some(rd) = right_delim {
        x += Scaled::from_pt_f64(1.2);
        if span_v > Scaled::from_pt_int(14) {
            if let Some(vbox) = build_extensible_delim_box(rd, sym_top_y, sym_bot_y, color_rgba, span) {
                blit_box(&mut elements, &vbox, x, Scaled::ZERO);
                x += vbox.width;
            }
        } else {
            let rb = single_text_box(
                &rd.to_string(),
                FontKey::styled(FontStyle::Roman, delim_size),
                color_rgba,
                fonts,
                span,
            );
            let half = Scaled::from_sp((rb.height.sp() - rb.depth.sp()) / 2);
            let dy = half - axis_h;
            blit_box(&mut elements, &rb, x, dy);
            x += rb.width;
        }
    }

    LayoutBox {
        width: x,
        height: inner.height.max(-sym_top_y),
        depth: inner.depth.max(sym_bot_y),
        elements,
        span,
    }
}

fn single_text_box(
    text: &str,
    font: FontKey,
    color_rgba: u32,
    fonts: &FontSystem,
    span: SourceSpan,
) -> LayoutBox {
    let mut w = Scaled::ZERO;
    let mut h = Scaled::ZERO;
    let mut d = Scaled::ZERO;
    for ch in text.chars() {
        let gm = if ch == '|' {
            // Avoid OT1 `cmr10` slot `0x7C` (`emdash` = `1.0em`); math vertical bar `|` is `~0.32em`!
            ferritex_fonts::GlyphMetrics {
                width: Scaled::from_sp(((font.size_sp.sp() as f64) * 0.32).round() as i32),
                height: Scaled::from_sp(((font.size_sp.sp() as f64) * 0.75).round() as i32),
                depth: Scaled::from_sp(((font.size_sp.sp() as f64) * 0.25).round() as i32),
                italic: Scaled::ZERO,
            }
        } else if matches!(ch, '{' | '}') {
            ferritex_fonts::GlyphMetrics {
                width: Scaled::from_sp(((font.size_sp.sp() as f64) * 0.48).round() as i32),
                height: Scaled::from_sp(((font.size_sp.sp() as f64) * 0.75).round() as i32),
                depth: Scaled::from_sp(((font.size_sp.sp() as f64) * 0.25).round() as i32),
                italic: Scaled::ZERO,
            }
        } else if (ch as u32) <= 127 {
            fonts.glyph(font, ch as u8)
        } else {
            let approx = match ch {
                '\u{2211}' | '\u{220f}' => 0.95,
                '\u{222b}' => 0.55,
                '\u{27e8}' | '\u{27e9}' => 0.46,
                '\u{2016}' => 0.52,
                '\u{00b0}' | '\u{00b2}' | '\u{00b3}' => 0.40,
                '\u{0391}'..='\u{03c9}' => 0.62,
                '\u{2212}' | '\u{2264}' | '\u{2265}' | '\u{2260}' | '\u{2248}' | '\u{2208}'
                | '\u{2192}' | '\u{2190}' | '\u{21d2}' | '\u{00d7}' | '\u{00b1}' => 0.78,
                _ => 0.58,
            };
            let cw = Scaled::from_sp(((font.size_sp.sp() as f64) * approx).round() as i32);
            ferritex_fonts::GlyphMetrics {
                width: cw,
                height: Scaled::from_sp(((font.size_sp.sp() as f64) * 0.69).round() as i32),
                depth: Scaled::from_sp(((font.size_sp.sp() as f64) * 0.16).round() as i32),
                italic: Scaled::ZERO,
            }
        };
        w += gm.width + gm.italic;
        h = h.max(gm.height);
        d = d.max(gm.depth);
    }
    LayoutBox {
        width: w,
        height: h,
        depth: d,
        elements: vec![LayoutElement::GlyphRun {
            x: Scaled::ZERO,
            baseline_y: Scaled::ZERO,
            text: text.to_string(),
            font,
            width: w,
            color_rgba,
            span,
        }],
        span,
    }
}

pub fn blit_box(
    target: &mut Vec<LayoutElement>,
    src: &LayoutBox,
    dx: Scaled,
    dy: Scaled,
) {
    for el in &src.elements {
        match el {
            LayoutElement::GlyphRun {
                x,
                baseline_y,
                text,
                font,
                width,
                color_rgba,
                span,
            } => target.push(LayoutElement::GlyphRun {
                x: *x + dx,
                baseline_y: *baseline_y + dy,
                text: text.clone(),
                font: *font,
                width: *width,
                color_rgba: *color_rgba,
                span: *span,
            }),
            LayoutElement::Rule {
                x,
                top_y,
                width,
                height,
                color_rgba,
                span,
            } => target.push(LayoutElement::Rule {
                x: *x + dx,
                top_y: *top_y + dy,
                width: *width,
                height: *height,
                color_rgba: *color_rgba,
                span: *span,
            }),
            LayoutElement::Image {
                x,
                top_y,
                width,
                height,
                asset_path,
                page_num,
                angle_milli_deg,
                span,
            } => target.push(LayoutElement::Image {
                x: *x + dx,
                top_y: *top_y + dy,
                width: *width,
                height: *height,
                asset_path: asset_path.clone(),
                page_num: *page_num,
                angle_milli_deg: *angle_milli_deg,
                span: *span,
            }),
            LayoutElement::VectorGraphic {
                x,
                top_y,
                width,
                height,
                ops,
                span,
            } => target.push(LayoutElement::VectorGraphic {
                x: *x + dx,
                top_y: *top_y + dy,
                width: *width,
                height: *height,
                ops: ops.clone(),
                span: *span,
            }),
            LayoutElement::LinkAnnotation {
                x,
                top_y,
                width,
                height,
                target: link_target,
                border_rgba,
                span,
            } => target.push(LayoutElement::LinkAnnotation {
                x: *x + dx,
                top_y: *top_y + dy,
                width: *width,
                height: *height,
                target: link_target.clone(),
                border_rgba: *border_rgba,
                span: *span,
            }),
            LayoutElement::Destination { name, x, top_y } => target.push(LayoutElement::Destination {
                name: name.clone(),
                x: *x + dx,
                top_y: *top_y + dy,
            }),
        }
    }
}
