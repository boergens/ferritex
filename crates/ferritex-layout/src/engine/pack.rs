//! `\hbox`/`\vbox` packing (tex.web §644–§679) and blitting lines into pages.

use super::*;

impl GlueSet {
    /// Set the glue so the natural size `natural` becomes `target` (§658-§667, §676-§678).
    pub(in crate::engine) fn new(natural: Scaled, target: Scaled, stretch: &[Scaled; 4], shrink: &[Scaled; 4]) -> Self {
        let x = target.sp() as i64 - natural.sp() as i64;
        let pick = |totals: &[Scaled; 4]| -> GlueOrder {
            if totals[3].sp() != 0 {
                GlueOrder::Filll
            } else if totals[2].sp() != 0 {
                GlueOrder::Fill
            } else if totals[1].sp() != 0 {
                GlueOrder::Fil
            } else {
                GlueOrder::Normal
            }
        };
        if x > 0 {
            let order = pick(stretch);
            let total = stretch[order as usize].sp();
            let ratio = if total != 0 { x as f64 / total as f64 } else { 0.0 };
            Self { stretching: true, order, ratio }
        } else if x < 0 {
            let order = pick(shrink);
            let total = shrink[order as usize].sp();
            let mut ratio = if total != 0 { -x as f64 / total as f64 } else { 0.0 };
            // §664: finite shrinkability is never exceeded (the box is overfull instead).
            if order == GlueOrder::Normal && ratio > 1.0 {
                ratio = 1.0;
            }
            Self { stretching: false, order, ratio }
        } else {
            Self { stretching: true, order: GlueOrder::Normal, ratio: 0.0 }
        }
    }

    /// Width of one glue item in the set list (§625 `hlist_out` rounding).
    pub(in crate::engine) fn glue_width(&self, spec: &GlueSpec) -> Scaled {
        let extra = if self.stretching && spec.stretch_order == self.order {
            (spec.stretch.sp() as f64 * self.ratio).round()
        } else if !self.stretching && spec.shrink_order == self.order {
            -(spec.shrink.sp() as f64 * self.ratio).round()
        } else {
            0.0
        };
        spec.width + Scaled::from_sp(extra as i32)
    }
}

/// tex.web §649 `hpack`: natural size of an hlist, glue set to the spec, and the list placed
/// into positioned elements (baseline at `y = 0`).
pub(in crate::engine) fn hpack(items: Vec<HItem>, spec: BoxSpec, span: SourceSpan) -> BuiltBox {
    let (mut w, mut h, mut d) = (Scaled::ZERO, Scaled::ZERO, Scaled::ZERO);
    let mut stretch = [Scaled::ZERO; 4];
    let mut shrink = [Scaled::ZERO; 4];
    let mut text = String::new();
    for item in &items {
        match item {
            HItem::Glyph {
                ch,
                width,
                height,
                depth,
                lig,
                ..
            } => {
                w += *width;
                h = h.max(*height);
                d = d.max(*depth);
                match lig {
                    // The text of a box keeps a ligature's letters.
                    Some(l) if l.chars.iter().all(|c| c.is_ascii_alphabetic()) => {
                        text.extend(l.chars.iter().map(|&c| c as char));
                    }
                    _ => text.push(*ch),
                }
            }
            HItem::Box(b) => {
                w += b.width;
                h = h.max(b.height);
                d = d.max(b.depth);
            }
            HItem::Kern { width, .. } => w += *width,
            HItem::Glue { spec, .. } => {
                w += spec.width;
                stretch[spec.stretch_order as usize] += spec.stretch;
                shrink[spec.shrink_order as usize] += spec.shrink;
                text.push(' ');
            }
            // A discretionary in a box shows its no-break text, the items after it.
            HItem::Penalty { .. }
            | HItem::VAdjust { .. }
            | HItem::InsertFootnotes(_)
            | HItem::Whatsit(_)
            | HItem::Disc { .. } => {}
        }
    }
    let target = match spec {
        BoxSpec::Natural | BoxSpec::Transform(_) => w,
        BoxSpec::To(t) => t,
        BoxSpec::Spread(s) => w + s,
    };
    let set = GlueSet::new(w, target, &stretch, &shrink);

    let mut elements: Vec<LayoutElement> = Vec::new();
    let mut run: Option<(Scaled, String, FontKey, Scaled, u32, SourceSpan)> = None;
    let flush = |run: &mut Option<(Scaled, String, FontKey, Scaled, u32, SourceSpan)>,
                 elements: &mut Vec<LayoutElement>| {
        if let Some((x, text, font, width, color_rgba, span)) = run.take() {
            elements.push(LayoutElement::GlyphRun {
                x,
                baseline_y: Scaled::ZERO,
                text,
                font,
                width,
                color_rgba,
                span,
            });
        }
    };
    let mut x = Scaled::ZERO;
    for item in items {
        match item {
            HItem::Glyph {
                ch,
                font,
                width,
                color_rgba,
                span: gspan,
                ..
            } => {
                if let Some((_, rtext, rfont, rwidth, rcolor, _)) = run.as_mut() {
                    if *rfont == font && *rcolor == color_rgba {
                        rtext.push(ch);
                        *rwidth += width;
                        x += width;
                        continue;
                    }
                }
                flush(&mut run, &mut elements);
                run = Some((x, ch.to_string(), font, width, color_rgba, gspan));
                x += width;
            }
            HItem::Box(b) => {
                flush(&mut run, &mut elements);
                blit_box(&mut elements, &b, x, Scaled::ZERO);
                x += b.width;
            }
            HItem::Kern { width, .. } => {
                flush(&mut run, &mut elements);
                x += width;
            }
            HItem::Glue { spec, .. } => {
                flush(&mut run, &mut elements);
                x += set.glue_width(&spec);
            }
            HItem::Penalty { .. }
            | HItem::VAdjust { .. }
            | HItem::InsertFootnotes(_)
            | HItem::Disc { .. } => {}
            HItem::Whatsit(el) => {
                flush(&mut run, &mut elements);
                elements.push(el);
            }
        }
    }
    flush(&mut run, &mut elements);
    BuiltBox {
        layout: LayoutBox {
            width: target,
            height: h,
            depth: d,
            elements,
            span,
        },
        is_vbox: false,
        text,
        content: BoxContent::None,
    }
}

/// tex.web §668 `vpack` (and §1087 for `\vtop`): size of a vlist, glue set to the spec, and the
/// list placed into positioned elements (baseline at `y = 0`).
pub(in crate::engine) fn vpack(mut vitems: Vec<VItem>, spec: BoxSpec, vtop: bool, span: SourceSpan) -> BuiltBox {
    // A finished vertical list keeps no trailing penalties (they only matter to page breaking).
    while matches!(vitems.last(), Some(VItem::Penalty(_))) {
        vitems.pop();
    }
    let (mut w, mut x, mut d) = (Scaled::ZERO, Scaled::ZERO, Scaled::ZERO);
    let mut first_height: Option<Scaled> = None;
    let mut text = String::new();
    for item in &vitems {
        match item {
            VItem::Line(l) => {
                // §669: `x := x + d + height(p); d := depth(p)`.
                x += d + l.height;
                d = l.depth;
                w = w.max(l.width + l.left_offset);
                first_height.get_or_insert(l.height);
                for el in &l.elements {
                    if let LayoutElement::GlyphRun { text: t, .. } = el {
                        if !text.is_empty() {
                            text.push(' ');
                        }
                        text.push_str(t);
                    }
                }
            }
            VItem::Rule {
                width,
                height,
                left_offset,
                ..
            } => {
                x += d + *height;
                d = Scaled::ZERO;
                w = w.max(*width + *left_offset);
                first_height.get_or_insert(*height);
            }
            VItem::Glue { spec, .. } => {
                x += d + spec.width;
                d = Scaled::ZERO;
                first_height.get_or_insert(Scaled::ZERO);
            }
            VItem::Penalty(_) | VItem::Whatsit(_) => {}
        }
    }
    let natural = x;
    let height = match spec {
        BoxSpec::Natural | BoxSpec::Transform(_) => natural,
        BoxSpec::To(t) => t,
        BoxSpec::Spread(s) => natural + s,
    };
    let mut elements = Vec::new();
    // Lay the list out from its top edge, with the glue set to the box height (§676: finite
    // glue stretches too, hence `flush_bottom`).
    render_vitems_at(&mut elements, vitems, Scaled::ZERO, -height, height + d, true);
    let (height, depth) = if vtop {
        // §1087: a `\vtop` has the height of its first item (if a box or rule) and the rest
        // as depth.
        let h = first_height.unwrap_or(Scaled::ZERO);
        let shift = height - h;
        for el in &mut elements {
            shift_element_y(el, shift);
        }
        (h, height + d - h)
    } else {
        (height, d)
    };
    BuiltBox {
        layout: LayoutBox {
            width: w,
            height,
            depth,
            elements,
            span,
        },
        is_vbox: true,
        text,
        content: BoxContent::None,
    }
}

/// Scale a `LayoutBox` in-place according to `\scalebox` or `\resizebox` (`BoxTransformSpec`),
/// preserving optical TFM identity and supporting both uniform and non-uniform `(sx, sy)` factors.
pub(in crate::engine) fn scale_layout_box(
    lb: &mut LayoutBox,
    tspec: BoxTransformSpec,
    fonts: &FontSystem,
) {
    let nat_w = lb.width.sp() as f64;
    let (sx, sy) = match tspec {
        BoxTransformSpec::Scale { sx_micro, sy_micro } => (
            (sx_micro as f64) / 1_000_000.0,
            (sy_micro as f64) / 1_000_000.0,
        ),
        BoxTransformSpec::Resize {
            width,
            height,
            totalheight,
            max_only,
        } => {
            let ref_v = (if totalheight {
                lb.height + lb.depth
            } else {
                lb.height
            })
            .sp() as f64;
            match (width, height) {
                (Some(tw), None) => {
                    if nat_w > 0.0 {
                        let mut s = (tw.sp() as f64) / nat_w;
                        if max_only && s > 1.0 {
                            s = 1.0;
                        }
                        (s, s)
                    } else {
                        (1.0, 1.0)
                    }
                }
                (None, Some(th)) => {
                    if ref_v > 0.0 {
                        let mut s = (th.sp() as f64) / ref_v;
                        if max_only && s > 1.0 {
                            s = 1.0;
                        }
                        (s, s)
                    } else {
                        (1.0, 1.0)
                    }
                }
                (Some(tw), Some(th)) => {
                    let mut sx = if nat_w > 0.0 {
                        (tw.sp() as f64) / nat_w
                    } else {
                        1.0
                    };
                    let mut sy = if ref_v > 0.0 {
                        (th.sp() as f64) / ref_v
                    } else {
                        1.0
                    };
                    if max_only {
                        sx = sx.min(1.0);
                        sy = sy.min(1.0);
                    }
                    (sx, sy)
                }
                (None, None) => (1.0, 1.0),
            }
        }
    };

    let sx_abs = sx.abs().clamp(0.0, 100.0);
    let sy_abs = sy.abs().clamp(0.0, 100.0);
    if sx_abs < 1e-6 || sy_abs < 1e-6 {
        lb.width = Scaled::ZERO;
        lb.height = Scaled::ZERO;
        lb.depth = Scaled::ZERO;
        lb.elements.clear();
        return;
    }

    let sc_x = |v: Scaled| -> Scaled {
        Scaled::from_sp(((v.sp() as f64) * sx_abs).round().clamp(-1.0e9, 1.0e9) as i32)
    };
    let sc_y = |v: Scaled| -> Scaled {
        Scaled::from_sp(((v.sp() as f64) * sy_abs).round().clamp(-1.0e9, 1.0e9) as i32)
    };
    let sc_lw = |v: Scaled| -> Scaled {
        let avg = 0.5 * (sx_abs + sy_abs);
        Scaled::from_sp(((v.sp() as f64) * avg).round().clamp(1.0, 1.0e9) as i32)
    };

    if (sx_abs - 1.0).abs() < 1e-6 && (sy_abs - 1.0).abs() < 1e-6 {
        if let BoxTransformSpec::Resize {
            width: Some(tw),
            max_only: false,
            ..
        } = tspec
        {
            lb.width = tw;
        }
        return;
    }

    lb.width = match tspec {
        BoxTransformSpec::Resize {
            width: Some(tw),
            max_only: false,
            ..
        } => tw,
        _ => sc_x(lb.width),
    };
    let scaled_h = sc_y(lb.height);
    let scaled_d = sc_y(lb.depth);
    match tspec {
        BoxTransformSpec::Resize {
            height: Some(th),
            totalheight: false,
            max_only: false,
            ..
        } => {
            lb.height = th;
            lb.depth = scaled_d;
        }
        BoxTransformSpec::Resize {
            height: Some(th),
            totalheight: true,
            max_only: false,
            ..
        } => {
            lb.height = scaled_h;
            lb.depth = (th - scaled_h).max(Scaled::ZERO);
        }
        _ => {
            lb.height = scaled_h;
            lb.depth = scaled_d;
        }
    }

    for el in &mut lb.elements {
        match el {
            LayoutElement::GlyphRun {
                x,
                baseline_y,
                font,
                width,
                ..
            } => {
                let resolved = fonts.resolve(*font);
                let new_size = sc_y(font.size_sp).max(Scaled::from_sp(655));
                let old_hz = 1.0 + (font.expand_permille as f64) / 1000.0;
                let new_hz = old_hz * (sx_abs / sy_abs);
                let new_exp = if (new_hz - 1.0).abs() < 1e-4 {
                    0
                } else {
                    ((new_hz - 1.0) * 1000.0).round().clamp(-950.0, 30000.0) as i16
                };
                *font = FontKey {
                    style: resolved.style,
                    size_sp: new_size,
                    tfm_id: resolved.tfm_id | 0x8000,
                    expand_permille: new_exp,
                };
                *x = sc_x(*x);
                *baseline_y = sc_y(*baseline_y);
                *width = sc_x(*width);
            }
            LayoutElement::Rule {
                x,
                top_y,
                width,
                height,
                ..
            } => {
                *x = sc_x(*x);
                *top_y = sc_y(*top_y);
                *width = sc_x(*width);
                *height = sc_y(*height);
            }
            LayoutElement::Image {
                x,
                top_y,
                width,
                height,
                ..
            }
            | LayoutElement::LinkAnnotation {
                x,
                top_y,
                width,
                height,
                ..
            } => {
                *x = sc_x(*x);
                *top_y = sc_y(*top_y);
                *width = sc_x(*width);
                *height = sc_y(*height);
            }
            LayoutElement::Destination { x, top_y, .. } => {
                *x = sc_x(*x);
                *top_y = sc_y(*top_y);
            }
            LayoutElement::Write { .. } => {}
            LayoutElement::VectorGraphic {
                x,
                top_y,
                width,
                height,
                ops,
                ..
            } => {
                *x = sc_x(*x);
                *top_y = sc_y(*top_y);
                *width = sc_x(*width);
                *height = sc_y(*height);
                for op in ops {
                    match op {
                        VectorOp::Path {
                            points, line_width, ..
                        } => {
                            for p in points {
                                p.0 = sc_x(p.0);
                                p.1 = sc_y(p.1);
                            }
                            *line_width = sc_lw(*line_width);
                        }
                        VectorOp::CubicBezier {
                            start,
                            c1,
                            c2,
                            end,
                            line_width,
                            ..
                        } => {
                            start.0 = sc_x(start.0);
                            start.1 = sc_y(start.1);
                            c1.0 = sc_x(c1.0);
                            c1.1 = sc_y(c1.1);
                            c2.0 = sc_x(c2.0);
                            c2.1 = sc_y(c2.1);
                            end.0 = sc_x(end.0);
                            end.1 = sc_y(end.1);
                            *line_width = sc_lw(*line_width);
                        }
                        VectorOp::Rect {
                            x: rx,
                            y: ry,
                            width: rw,
                            height: rh,
                            corner_radius,
                            line_width,
                            ..
                        } => {
                            *rx = sc_x(*rx);
                            *ry = sc_y(*ry);
                            *rw = sc_x(*rw);
                            *rh = sc_y(*rh);
                            *corner_radius = sc_lw(*corner_radius);
                            *line_width = sc_lw(*line_width);
                        }
                        VectorOp::Ellipse {
                            cx,
                            cy,
                            rx,
                            ry,
                            line_width,
                            ..
                        } => {
                            *cx = sc_x(*cx);
                            *cy = sc_y(*cy);
                            *rx = sc_x(*rx);
                            *ry = sc_y(*ry);
                            *line_width = sc_lw(*line_width);
                        }
                        VectorOp::RawPdfLiteral(_) => {}
                    }
                }
            }
        }
    }
}

/// Move a positioned element down by `dy`.
pub(in crate::engine) fn shift_element_y(el: &mut LayoutElement, dy: Scaled) {
    match el {
        LayoutElement::GlyphRun { baseline_y, .. } => *baseline_y += dy,
        LayoutElement::Rule { top_y, .. }
        | LayoutElement::Image { top_y, .. }
        | LayoutElement::VectorGraphic { top_y, .. }
        | LayoutElement::LinkAnnotation { top_y, .. }
        | LayoutElement::Destination { top_y, .. } => *top_y += dy,
        LayoutElement::Write { .. } => {}
    }
}

pub(in crate::engine) fn pack_vitems_into_hbox(vitems: Vec<VItem>, width: Scaled, span: SourceSpan) -> LayoutBox {
    let total_h = vlist_natural_height(&vitems);
    let last_d = vitems
        .iter()
        .rev()
        .find_map(|it| match it {
            VItem::Line(l) => Some(l.depth),
            VItem::Rule { .. } => Some(Scaled::ZERO),
            _ => None,
        })
        .unwrap_or(Scaled::ZERO)
        .min(total_h);
    let box_h = total_h - last_d;
    let mut elements = Vec::new();
    // Align the subfigure/minipage bottom baseline (`[b]` / `\vbox`) on outer baseline `0`.
    render_vitems_at(&mut elements, vitems, Scaled::ZERO, -box_h, total_h, false);
    LayoutBox {
        width,
        height: box_h,
        depth: last_d,
        elements,
        span,
    }
}

pub(in crate::engine) fn push_breakable_link_hitems(
    out_hlist: &mut Vec<HItem>,
    items: Vec<HItem>,
    target: LinkTarget,
    border_rgba: Option<u32>,
    span: SourceSpan,
) {
    let is_url = matches!(target, LinkTarget::ExternalUrl(_));
    let mut cur_chunk: Vec<HItem> = Vec::new();

    for item in items {
        match item {
            g @ HItem::Glue { .. } => {
                if !cur_chunk.is_empty() {
                    out_hlist.push(HItem::Box(pack_hitems_into_link_box(
                        core::mem::take(&mut cur_chunk),
                        target.clone(),
                        border_rgba,
                        span,
                    )));
                }
                out_hlist.push(g);
            }
            HItem::Glyph { ch, .. } if is_url && (ch == '/' || ch == '-') => {
                cur_chunk.push(item);
                out_hlist.push(HItem::Box(pack_hitems_into_link_box(
                    core::mem::take(&mut cur_chunk),
                    target.clone(),
                    border_rgba,
                    span,
                )));
                out_hlist.push(HItem::Penalty { penalty: 40 });
            }
            other => cur_chunk.push(other),
        }
    }
    if !cur_chunk.is_empty() {
        out_hlist.push(HItem::Box(pack_hitems_into_link_box(
            cur_chunk,
            target,
            border_rgba,
            span,
        )));
    }
}

pub(in crate::engine) fn pack_hitems_into_link_box(
    items: Vec<HItem>,
    target: LinkTarget,
    border_rgba: Option<u32>,
    span: SourceSpan,
) -> LayoutBox {
    let mut b = pack_hitems_natural(items, span);
    b.height = b.height.max(Scaled::from_pt_f64(7.0));
    b.depth = b.depth.max(Scaled::from_pt_f64(2.0));
    if b.width.sp() > 0 {
        b.elements.push(LayoutElement::LinkAnnotation {
            x: Scaled::ZERO,
            top_y: -b.height,
            width: b.width,
            height: b.height + b.depth,
            target,
            border_rgba,
            span,
        });
    }
    b
}

/// An `\hbox` of `items` at natural width (glue at its natural size).
pub(in crate::engine) fn pack_hitems_natural(items: Vec<HItem>, span: SourceSpan) -> LayoutBox {
    let mut elements: Vec<LayoutElement> = Vec::new();
    let mut cur_x = Scaled::ZERO;
    let mut max_h = Scaled::ZERO;
    let mut max_d = Scaled::ZERO;
    let mut run_opt: Option<(Scaled, String, FontKey, Scaled, u32, SourceSpan)> = None;

    let flush_run =
        |run_opt: &mut Option<(Scaled, String, FontKey, Scaled, u32, SourceSpan)>,
         elements: &mut Vec<LayoutElement>| {
            if let Some((rx, rtxt, rfk, rw, rc, rspan)) = run_opt.take() {
                elements.push(LayoutElement::GlyphRun {
                    x: rx,
                    baseline_y: Scaled::ZERO,
                    text: rtxt,
                    font: rfk,
                    width: rw,
                    color_rgba: rc,
                    span: rspan,
                });
            }
        };

    for item in items {
        match item {
            HItem::Glyph {
                ch,
                font,
                width,
                height,
                depth,
                color_rgba,
                span: gspan,
                ..
            } => {
                max_h = max_h.max(height);
                max_d = max_d.max(depth);
                if let Some((_, ref mut rtxt, rfk, ref mut rw, rc, _)) = run_opt {
                    if rfk == font && rc == color_rgba {
                        rtxt.push(ch);
                        *rw += width;
                        cur_x += width;
                        continue;
                    }
                }
                flush_run(&mut run_opt, &mut elements);
                run_opt = Some((cur_x, ch.to_string(), font, width, color_rgba, gspan));
                cur_x += width;
            }
            HItem::Glue { spec, .. } => {
                flush_run(&mut run_opt, &mut elements);
                cur_x += spec.width;
            }
            HItem::Kern { width, .. } => {
                flush_run(&mut run_opt, &mut elements);
                cur_x += width;
            }
            HItem::Box(b) => {
                flush_run(&mut run_opt, &mut elements);
                max_h = max_h.max(b.height);
                max_d = max_d.max(b.depth);
                blit_box(&mut elements, &b, cur_x, Scaled::ZERO);
                cur_x += b.width;
            }
            _ => {}
        }
    }
    flush_run(&mut run_opt, &mut elements);

    LayoutBox {
        width: cur_x,
        height: max_h,
        depth: max_d,
        elements,
        span,
    }
}

pub(in crate::engine) fn blit_line_elements(
    target: &mut Vec<LayoutElement>,
    elems: Vec<LayoutElement>,
    base_x: Scaled,
    baseline_y: Scaled,
) {
    for el in elems {
        match el {
            LayoutElement::GlyphRun {
                x,
                baseline_y: rel_by,
                text,
                font,
                width,
                color_rgba,
                span,
            } => target.push(LayoutElement::GlyphRun {
                x: base_x + x,
                baseline_y: baseline_y + rel_by,
                text,
                font,
                width,
                color_rgba,
                span,
            }),
            LayoutElement::Rule {
                x,
                top_y,
                width,
                height,
                color_rgba,
                span,
            } => target.push(LayoutElement::Rule {
                x: base_x + x,
                top_y: baseline_y + top_y,
                width,
                height,
                color_rgba,
                span,
            }),
            LayoutElement::Image {
                x,
                top_y,
                width,
                height,
                asset_path,
                page_num,
                angle_milli_deg,
                crop,
                span,
            } => target.push(LayoutElement::Image {
                x: base_x + x,
                top_y: baseline_y + top_y,
                width,
                height,
                asset_path,
                page_num,
                angle_milli_deg,
                crop,
                span,
            }),
            LayoutElement::VectorGraphic {
                x,
                top_y,
                width,
                height,
                ops,
                span,
            } => target.push(LayoutElement::VectorGraphic {
                x: base_x + x,
                top_y: baseline_y + top_y,
                width,
                height,
                ops,
                span,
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
                x: base_x + x,
                top_y: baseline_y + top_y,
                width,
                height,
                target: link_target,
                border_rgba,
                span,
            }),
            LayoutElement::Destination { name, x, top_y } => target.push(LayoutElement::Destination {
                name,
                x: base_x + x,
                top_y: baseline_y + top_y,
            }),
            el @ LayoutElement::Write { .. } => target.push(el),
        }
    }
}
