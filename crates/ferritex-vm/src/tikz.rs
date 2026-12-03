use std::collections::HashMap;

use ferritex_core::{ArrowKind, DashStyle, Scaled, VectorOp};

use crate::color::ColorPalette;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TikzAnchor {
    Center,
    Above,
    Below,
    Left,
    Right,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TikzLabelSpec {
    /// Center/anchor point in `Scaled` relative to top-left `(0, 0)` of the `VectorGraphic` box.
    pub x: Scaled,
    pub y: Scaled,
    pub anchor: TikzAnchor,
    pub raw_tex: String,
    pub color_rgba: u32,
    pub font_scale_milli: i32,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct CompiledTikzDiagram {
    pub width: Scaled,
    pub height: Scaled,
    pub ops: Vec<VectorOp>,
    pub labels: Vec<TikzLabelSpec>,
}

#[derive(Clone, Debug)]
struct NodeGeom {
    cx_pt: f64,
    cy_pt: f64,
    half_w_pt: f64,
    half_h_pt: f64,
    is_circle: bool,
}

#[derive(Clone, Debug)]
struct StyleProps {
    draw: Option<u32>,
    fill: Option<u32>,
    text_color: u32,
    line_width_pt: f64,
    dash: DashStyle,
    arrow: ArrowKind,
    rounded_pt: f64,
    is_circle: bool,
    min_w_pt: f64,
    min_h_pt: f64,
    inner_sep_pt: f64,
    font_scale: f64,
    bend_deg: Option<f64>,
    out_deg: Option<f64>,
    in_deg: Option<f64>,
    label_anchor: TikzAnchor,
    xshift_pt: f64,
    yshift_pt: f64,
    rel_of: Option<(String, f64, f64)>, // (target_node, dx_dir, dy_dir) + sep
    rel_sep_pt: f64,
}

impl Default for StyleProps {
    fn default() -> Self {
        Self {
            draw: None,
            fill: None,
            text_color: 0x0000_00ff,
            line_width_pt: 0.6,
            dash: DashStyle::Solid,
            arrow: ArrowKind::None,
            rounded_pt: 0.0,
            is_circle: false,
            min_w_pt: 0.0,
            min_h_pt: 0.0,
            inner_sep_pt: 4.5,
            font_scale: 0.92,
            bend_deg: None,
            out_deg: None,
            in_deg: None,
            label_anchor: TikzAnchor::Center,
            xshift_pt: 0.0,
            yshift_pt: 0.0,
            rel_of: None,
            rel_sep_pt: 28.45,
        }
    }
}

enum RawGraphicOp {
    Path {
        pts: Vec<(f64, f64)>,
        closed: bool,
        stroke: Option<u32>,
        fill: Option<u32>,
        lw: f64,
        dash: DashStyle,
        arrow: ArrowKind,
    },
    Bezier {
        p0: (f64, f64),
        c1: (f64, f64),
        c2: (f64, f64),
        p3: (f64, f64),
        stroke: Option<u32>,
        lw: f64,
        dash: DashStyle,
        arrow: ArrowKind,
    },
    Rect {
        cx: f64,
        cy: f64,
        w: f64,
        h: f64,
        r: f64,
        stroke: Option<u32>,
        fill: Option<u32>,
        lw: f64,
        dash: DashStyle,
    },
    Ellipse {
        cx: f64,
        cy: f64,
        rx: f64,
        ry: f64,
        stroke: Option<u32>,
        fill: Option<u32>,
        lw: f64,
        dash: DashStyle,
    },
}

struct RawLabel {
    x_pt: f64,
    y_pt: f64,
    anchor: TikzAnchor,
    raw_tex: String,
    color_rgba: u32,
    font_scale: f64,
}

/// Compile a TikZ picture (`[pic_opts]` + `body`) into exact `Scaled` vector primitives + math/text labels.
pub fn compile_tikzpicture(
    pic_opts: Option<&str>,
    raw_body: &str,
    palette: &ColorPalette,
    base_color: u32,
) -> CompiledTikzDiagram {
    compile_tikzpicture_checked(pic_opts, raw_body, palette, base_color).0
}

pub fn compile_tikzpicture_checked(
    pic_opts: Option<&str>,
    raw_body: &str,
    palette: &ColorPalette,
    base_color: u32,
) -> (CompiledTikzDiagram, Vec<&'static str>) {
    let mut approx: Vec<&'static str> = Vec::new();
    // 1cm = 28.4527559 TeX pt
    let mut unit_x_pt = 28.4527559f64;
    let mut unit_y_pt = 28.4527559f64;
    let mut scale = 1.0f64;
    let mut named_styles: HashMap<String, String> = HashMap::new();

    if let Some(opts) = pic_opts {
        apply_pic_level_opts(
            opts,
            &mut scale,
            &mut unit_x_pt,
            &mut unit_y_pt,
            &mut named_styles,
        );
    }
    unit_x_pt *= scale;
    unit_y_pt *= scale;

    // Strip `%` comments and unroll `\foreach` loops before statement splitting
    let cleaned = strip_tex_comments(raw_body);
    let expanded = unroll_foreach_loops(&cleaned, 0);

    let mut nodes: HashMap<String, NodeGeom> = HashMap::new();
    let mut ops: Vec<RawGraphicOp> = Vec::new();
    let mut labels: Vec<RawLabel> = Vec::new();

    for stmt in split_tikz_statements(&expanded) {
        let mut s = stmt.trim();
        loop {
            if let Some(rest) = s.strip_prefix("\\tikzset") {
                let (after_grp, grp) = take_braced_str(rest.trim_start());
                parse_style_defs(&grp, &mut named_styles);
                s = after_grp.trim_start();
            } else if let Some(rest) = s.strip_prefix("\\tikzstyle") {
                let (after_name, name) = take_braced_or_bracket_name(rest.trim_start());
                let after_eq = after_name.trim_start().strip_prefix('=').unwrap_or(after_name);
                let (after_val, val) = take_bracket_or_braced(after_eq.trim_start());
                if !name.is_empty() {
                    named_styles.insert(name, val);
                }
                s = after_val.trim_start();
            } else if let Some(rest) = s.strip_prefix("\\begin{scope}") {
                let r = rest.trim_start();
                s = if r.starts_with('[') {
                    take_bracket_str(r).0.trim_start()
                } else {
                    r
                };
            } else if let Some(rest) = s.strip_prefix("\\end{scope}") {
                s = rest.trim_start();
            } else if let Some(rest) = s.strip_prefix("\\begin{pgfonlayer}") {
                s = take_braced_str(rest.trim_start()).0.trim_start();
            } else if let Some(rest) = s.strip_prefix("\\end{pgfonlayer}") {
                s = rest.trim_start();
            } else {
                break;
            }
        }
        if s.is_empty() {
            continue;
        }

        if let Some(rest) = s.strip_prefix("\\coordinate") {
            parse_coordinate_stmt(rest, unit_x_pt, unit_y_pt, &mut nodes);
        } else if let Some(rest) = s.strip_prefix("\\node") {
            parse_node_stmt(
                rest,
                unit_x_pt,
                unit_y_pt,
                palette,
                base_color,
                &named_styles,
                &mut nodes,
                &mut ops,
                &mut labels,
            );
        } else if s.starts_with("\\draw")
            || s.starts_with("\\filldraw")
            || s.starts_with("\\shadedraw")
            || s.starts_with("\\shade")
            || s.starts_with("\\fill")
            || s.starts_with("\\path")
            || s.starts_with("\\clip")
        {
            parse_path_stmt(
                s,
                unit_x_pt,
                unit_y_pt,
                palette,
                base_color,
                &named_styles,
                &mut nodes,
                &mut ops,
                &mut labels,
                &mut approx,
            );
        } else if s.contains("\\begin{axis}")
            || s.contains("\\begin{semilogxaxis}")
            || s.contains("\\begin{semilogyaxis}")
            || s.contains("\\begin{loglogaxis}")
            || s.contains("\\begin{groupplot}")
            || s.starts_with("\\addplot")
        {
            approx.push("tikzpicture: pgfplots axis/plot dropped");
        } else if s.starts_with("\\matrix") {
            approx.push("tikzpicture: \\matrix dropped");
        } else if s.starts_with('\\') {
            approx.push("tikzpicture: unsupported command dropped");
        }
    }
    approx.sort_unstable();
    approx.dedup();

    // Compute tight bounding box in mathematical `(x_pt, y_pt)` (+y UP)
    let mut min_x = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_y = f64::NEG_INFINITY;

    let mut include_pt = |x: f64, y: f64, pad_x: f64, pad_y: f64| {
        min_x = min_x.min(x - pad_x);
        max_x = max_x.max(x + pad_x);
        min_y = min_y.min(y - pad_y);
        max_y = max_y.max(y + pad_y);
    };

    for op in &ops {
        match op {
            RawGraphicOp::Path { pts, lw, .. } => {
                for &(x, y) in pts {
                    include_pt(x, y, *lw + 2.0, *lw + 2.0);
                }
            }
            RawGraphicOp::Bezier {
                p0, c1, c2, p3, lw, ..
            } => {
                for &(x, y) in &[p0, c1, c2, p3] {
                    include_pt(*x, *y, *lw + 2.0, *lw + 2.0);
                }
            }
            RawGraphicOp::Rect { cx, cy, w, h, lw, .. } => {
                include_pt(*cx, *cy, w * 0.5 + *lw, h * 0.5 + *lw);
            }
            RawGraphicOp::Ellipse {
                cx, cy, rx, ry, lw, ..
            } => {
                include_pt(*cx, *cy, *rx + *lw, *ry + *lw);
            }
        }
    }
    for lb in &labels {
        let est_w = estimate_tex_label_width_pt(&lb.raw_tex) * lb.font_scale;
        let est_h = 11.0 * lb.font_scale;
        let (dx_l, dx_r) = match lb.anchor {
            TikzAnchor::Center | TikzAnchor::Above | TikzAnchor::Below => (est_w * 0.52, est_w * 0.52),
            TikzAnchor::Right => (2.0, est_w + 2.0),
            TikzAnchor::Left => (est_w + 2.0, 2.0),
        };
        let (dy_b, dy_t) = match lb.anchor {
            TikzAnchor::Above => (0.0, est_h + 4.0),
            TikzAnchor::Below => (est_h + 4.0, 0.0),
            _ => (est_h * 0.6, est_h * 0.6),
        };
        min_x = min_x.min(lb.x_pt - dx_l);
        max_x = max_x.max(lb.x_pt + dx_r);
        min_y = min_y.min(lb.y_pt - dy_b);
        max_y = max_y.max(lb.y_pt + dy_t);
    }

    if !min_x.is_finite() || !min_y.is_finite() {
        return (
            CompiledTikzDiagram {
                width: Scaled::from_pt_int(36),
                height: Scaled::from_pt_int(18),
                ops: Vec::new(),
                labels: Vec::new(),
            },
            approx,
        );
    }

    let margin_pt = 4.0;
    min_x -= margin_pt;
    max_x += margin_pt;
    min_y -= margin_pt;
    max_y += margin_pt;

    let width_pt = (max_x - min_x).max(12.0);
    let height_pt = (max_y - min_y).max(12.0);
    let to_box_xy = |x: f64, y: f64| -> (Scaled, Scaled) {
        (
            Scaled::from_pt_f64(x - min_x),
            Scaled::from_pt_f64(max_y - y),
        )
    };

    let mut out_ops = Vec::with_capacity(ops.len());
    for op in ops {
        match op {
            RawGraphicOp::Path {
                pts,
                closed,
                stroke,
                fill,
                lw,
                dash,
                arrow,
            } => {
                let points = pts.into_iter().map(|(x, y)| to_box_xy(x, y)).collect();
                out_ops.push(VectorOp::Path {
                    points,
                    closed,
                    stroke_rgba: stroke,
                    fill_rgba: fill,
                    line_width: Scaled::from_pt_f64(lw),
                    dash,
                    arrow,
                });
            }
            RawGraphicOp::Bezier {
                p0,
                c1,
                c2,
                p3,
                stroke,
                lw,
                dash,
                arrow,
            } => {
                out_ops.push(VectorOp::CubicBezier {
                    start: to_box_xy(p0.0, p0.1),
                    c1: to_box_xy(c1.0, c1.1),
                    c2: to_box_xy(c2.0, c2.1),
                    end: to_box_xy(p3.0, p3.1),
                    stroke_rgba: stroke,
                    line_width: Scaled::from_pt_f64(lw),
                    dash,
                    arrow,
                });
            }
            RawGraphicOp::Rect {
                cx,
                cy,
                w,
                h,
                r,
                stroke,
                fill,
                lw,
                dash,
            } => {
                let (tl_x, tl_y) = to_box_xy(cx - w * 0.5, cy + h * 0.5);
                out_ops.push(VectorOp::Rect {
                    x: tl_x,
                    y: tl_y,
                    width: Scaled::from_pt_f64(w),
                    height: Scaled::from_pt_f64(h),
                    corner_radius: Scaled::from_pt_f64(r),
                    stroke_rgba: stroke,
                    fill_rgba: fill,
                    line_width: Scaled::from_pt_f64(lw),
                    dash,
                });
            }
            RawGraphicOp::Ellipse {
                cx,
                cy,
                rx,
                ry,
                stroke,
                fill,
                lw,
                dash,
            } => {
                let (bx, by) = to_box_xy(cx, cy);
                out_ops.push(VectorOp::Ellipse {
                    cx: bx,
                    cy: by,
                    rx: Scaled::from_pt_f64(rx),
                    ry: Scaled::from_pt_f64(ry),
                    stroke_rgba: stroke,
                    fill_rgba: fill,
                    line_width: Scaled::from_pt_f64(lw),
                    dash,
                });
            }
        }
    }

    let mut out_labels = Vec::with_capacity(labels.len());
    for lb in labels {
        if lb.raw_tex.trim().is_empty() {
            continue;
        }
        let (bx, by) = to_box_xy(lb.x_pt, lb.y_pt);
        out_labels.push(TikzLabelSpec {
            x: bx,
            y: by,
            anchor: lb.anchor,
            raw_tex: lb.raw_tex,
            color_rgba: lb.color_rgba,
            font_scale_milli: (lb.font_scale * 1000.0).round() as i32,
        });
    }

    (
        CompiledTikzDiagram {
            width: Scaled::from_pt_f64(width_pt),
            height: Scaled::from_pt_f64(height_pt),
            ops: out_ops,
            labels: out_labels,
        },
        approx,
    )
}

fn strip_tex_comments(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for line in s.lines() {
        let mut chars = line.chars().peekable();
        let mut prev_bs = false;
        while let Some(c) = chars.next() {
            if c == '%' && !prev_bs {
                break;
            }
            prev_bs = c == '\\' && !prev_bs;
            out.push(c);
        }
        out.push('\n');
    }
    out
}

fn unroll_foreach_loops(input: &str, depth: usize) -> String {
    if depth > 6 || !input.contains("\\foreach") {
        return input.to_string();
    }
    let mut out = String::with_capacity(input.len() * 2);
    let mut rest = input;

    while let Some(idx) = rest.find("\\foreach") {
        out.push_str(&rest[..idx]);
        let after_kw = rest[idx + 8..].trim_start();
        let Some(in_idx) = after_kw.find(" in ") else {
            out.push_str("\\foreach ");
            rest = after_kw;
            continue;
        };
        let vars_spec = after_kw[..in_idx].trim();
        let var_names: Vec<&str> = vars_spec.split('/').map(|v| v.trim()).collect();

        let after_in = after_kw[in_idx + 4..].trim_start();
        // Skip optional `[...]` foreach options if placed before `{list}`
        let after_opts = if after_in.starts_with('[') {
            let (r, _) = take_bracket_str(after_in);
            r.trim_start()
        } else {
            after_in
        };
        let (after_list, list_str) = take_braced_str(after_opts);
        let (after_body, body_str) = take_braced_str(after_list.trim_start());

        let items = expand_foreach_list(&list_str);
        for item in items {
            let vals: Vec<&str> = item.split('/').map(|v| v.trim()).collect();
            let mut inst = body_str.clone();
            for (v_idx, &vname) in var_names.iter().enumerate() {
                let val = vals.get(v_idx).copied().unwrap_or(vals[0]);
                inst = replace_tex_var(&inst, vname, val);
            }
            out.push_str(&unroll_foreach_loops(&inst, depth + 1));
            out.push('\n');
        }
        rest = after_body;
    }
    out.push_str(rest);
    out
}

fn replace_tex_var(body: &str, var: &str, val: &str) -> String {
    if !var.starts_with('\\') {
        return body.to_string();
    }
    let mut out = String::with_capacity(body.len() + 16);
    let mut i = 0usize;
    let bytes = body.as_bytes();
    let vbytes = var.as_bytes();
    while i < bytes.len() {
        if bytes[i..].starts_with(vbytes) {
            let next_b = bytes.get(i + vbytes.len()).copied();
            if !next_b.map_or(false, |b| b.is_ascii_alphabetic()) {
                out.push_str(val);
                i += vbytes.len();
                continue;
            }
        }
        let ch = body[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn expand_foreach_list(list_str: &str) -> Vec<String> {
    let parts: Vec<&str> = split_top_level_commas(list_str);
    if let Some(dots_pos) = parts.iter().position(|p| p.trim() == "...") {
        if dots_pos >= 1 && dots_pos + 1 < parts.len() {
            if let (Ok(start), Ok(end)) = (
                parts[0].trim().parse::<f64>(),
                parts[dots_pos + 1].trim().parse::<f64>(),
            ) {
                let step = if dots_pos >= 2 {
                    if let Ok(second) = parts[1].trim().parse::<f64>() {
                        second - start
                    } else {
                        1.0
                    }
                } else if end >= start {
                    1.0
                } else {
                    -1.0
                };
                if step.abs() > 1e-6 {
                    let mut res = Vec::new();
                    let mut v = start;
                    let mut guard = 0;
                    while ((step > 0.0 && v <= end + 1e-6) || (step < 0.0 && v >= end - 1e-6))
                        && guard < 256
                    {
                        guard += 1;
                        if (v - v.round()).abs() < 1e-6 {
                            res.push(format!("{}", v.round() as i64));
                        } else {
                            res.push(format!("{v:.3}"));
                        }
                        v += step;
                    }
                    return res;
                }
            }
        }
    }
    parts.into_iter().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect()
}

fn split_tikz_statements(body: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0usize;
    let mut brace = 0i32;
    let mut bracket = 0i32;
    for (idx, ch) in body.char_indices() {
        match ch {
            '{' => brace += 1,
            '}' => brace = (brace - 1).max(0),
            '[' => bracket += 1,
            ']' => bracket = (bracket - 1).max(0),
            ';' if brace == 0 && bracket == 0 => {
                out.push(&body[start..idx]);
                start = idx + 1;
            }
            _ => {}
        }
    }
    if start < body.len() {
        out.push(&body[start..]);
    }
    out
}

fn split_top_level_commas(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0usize;
    let mut brace = 0i32;
    let mut bracket = 0i32;
    for (idx, ch) in s.char_indices() {
        match ch {
            '{' => brace += 1,
            '}' => brace = (brace - 1).max(0),
            '[' => bracket += 1,
            ']' => bracket = (bracket - 1).max(0),
            ',' if brace == 0 && bracket == 0 => {
                out.push(&s[start..idx]);
                start = idx + 1;
            }
            _ => {}
        }
    }
    out.push(&s[start..]);
    out
}

fn apply_pic_level_opts(
    opts: &str,
    scale: &mut f64,
    unit_x_pt: &mut f64,
    unit_y_pt: &mut f64,
    named_styles: &mut HashMap<String, String>,
) {
    parse_style_defs(opts, named_styles);
    for kv in split_top_level_commas(opts) {
        if let Some((k, v)) = kv.split_once('=') {
            let key = k.trim();
            let val = v.trim().trim_matches(|c| c == '{' || c == '}');
            match key {
                "scale" => {
                    if let Ok(sc) = val.parse::<f64>() {
                        *scale = sc;
                    }
                }
                "x" => {
                    if let Some(pt) = parse_tikz_dimen_pt(val, *unit_x_pt) {
                        *unit_x_pt = pt;
                    }
                }
                "y" => {
                    if let Some(pt) = parse_tikz_dimen_pt(val, *unit_y_pt) {
                        *unit_y_pt = pt;
                    }
                }
                _ => {}
            }
        }
    }
}

fn parse_style_defs(opts: &str, named_styles: &mut HashMap<String, String>) {
    for kv in split_top_level_commas(opts) {
        if let Some((k, v)) = kv.split_once("/.style") {
            let style_name = k.trim().to_string();
            let val = v.trim().strip_prefix('=').unwrap_or(v).trim();
            let inner = val
                .strip_prefix('{')
                .and_then(|s| s.strip_suffix('}'))
                .unwrap_or(val);
            named_styles.insert(style_name, inner.to_string());
        }
    }
}

fn resolve_style(
    opt_str: &str,
    default_draw: bool,
    default_fill: bool,
    unit_x_pt: f64,
    palette: &ColorPalette,
    base_color: u32,
    named_styles: &HashMap<String, String>,
    depth: usize,
) -> StyleProps {
    let mut st = StyleProps {
        draw: if default_draw { Some(base_color) } else { None },
        fill: if default_fill { Some(base_color) } else { None },
        text_color: base_color,
        ..StyleProps::default()
    };
    if let Some(every_node) = named_styles.get("every node") {
        if !default_draw && !default_fill && depth == 0 {
            apply_style_kv_list(
                &mut st,
                every_node,
                unit_x_pt,
                palette,
                base_color,
                named_styles,
                depth + 1,
            );
        }
    }
    apply_style_kv_list(
        &mut st,
        opt_str,
        unit_x_pt,
        palette,
        base_color,
        named_styles,
        depth,
    );
    st
}

fn apply_style_kv_list(
    st: &mut StyleProps,
    opt_str: &str,
    unit_x_pt: f64,
    palette: &ColorPalette,
    base_color: u32,
    named_styles: &HashMap<String, String>,
    depth: usize,
) {
    if depth > 5 {
        return;
    }
    for raw_item in split_top_level_commas(opt_str) {
        let item = raw_item.trim();
        if item.is_empty() || item.contains("/.style") {
            continue;
        }
        if let Some(style_body) = named_styles.get(item) {
            apply_style_kv_list(
                st,
                style_body,
                unit_x_pt,
                palette,
                base_color,
                named_styles,
                depth + 1,
            );
            continue;
        }

        if let Some((k_raw, v_raw)) = item.split_once('=') {
            let k = k_raw.trim();
            let v = v_raw.trim().trim_matches(|c| c == '{' || c == '}');
            match k {
                "draw" => {
                    st.draw = if v == "none" {
                        None
                    } else {
                        Some(palette.resolve(v))
                    };
                }
                "fill" => {
                    st.fill = if v == "none" {
                        None
                    } else {
                        Some(palette.resolve(v))
                    };
                }
                "color" => {
                    let c = palette.resolve(v);
                    if st.draw.is_some() {
                        st.draw = Some(c);
                    }
                    if st.fill.is_some() {
                        st.fill = Some(c);
                    }
                    st.text_color = c;
                }
                "text" => {
                    st.text_color = palette.resolve(v);
                }
                "line width" => {
                    if let Some(pt) = parse_tikz_dimen_pt(v, unit_x_pt) {
                        st.line_width_pt = pt;
                    }
                }
                "rounded corners" => {
                    st.rounded_pt = parse_tikz_dimen_pt(v, unit_x_pt).unwrap_or(3.5);
                }
                "minimum width" | "minimum size" => {
                    if let Some(pt) = parse_tikz_dimen_pt(v, unit_x_pt) {
                        st.min_w_pt = pt;
                        if k == "minimum size" {
                            st.min_h_pt = pt;
                        }
                    }
                }
                "minimum height" => {
                    if let Some(pt) = parse_tikz_dimen_pt(v, unit_x_pt) {
                        st.min_h_pt = pt;
                    }
                }
                "inner sep" => {
                    if let Some(pt) = parse_tikz_dimen_pt(v, unit_x_pt) {
                        st.inner_sep_pt = pt;
                    }
                }
                "xshift" => {
                    st.xshift_pt = parse_tikz_dimen_pt(v, unit_x_pt).unwrap_or(0.0);
                }
                "yshift" => {
                    st.yshift_pt = parse_tikz_dimen_pt(v, unit_x_pt).unwrap_or(0.0);
                }
                "bend left" => {
                    st.bend_deg = Some(v.parse::<f64>().unwrap_or(28.0));
                }
                "bend right" => {
                    st.bend_deg = Some(-v.parse::<f64>().unwrap_or(28.0));
                }
                "out" => {
                    st.out_deg = v.parse::<f64>().ok();
                }
                "in" => {
                    st.in_deg = v.parse::<f64>().ok();
                }
                "font" => {
                    if v.contains("tiny") || v.contains("scriptsize") {
                        st.font_scale = 0.76;
                    } else if v.contains("footnotesize") || v.contains("small") {
                        st.font_scale = 0.86;
                    } else if v.contains("large") {
                        st.font_scale = 1.12;
                    }
                }
                "right" | "left" | "above" | "below" => {
                    if let Some(of_idx) = v.find("of ") {
                        let dist_part = v[..of_idx].trim();
                        let target = v[of_idx + 3..].trim().to_string();
                        if let Some(d) = parse_tikz_dimen_pt(dist_part, unit_x_pt) {
                            st.rel_sep_pt = d;
                        }
                        let (dx, dy) = match k {
                            "right" => (1.0, 0.0),
                            "left" => (-1.0, 0.0),
                            "above" => (0.0, 1.0),
                            _ => (0.0, -1.0),
                        };
                        st.rel_of = Some((target, dx, dy));
                    } else {
                        st.label_anchor = match k {
                            "above" => TikzAnchor::Above,
                            "below" => TikzAnchor::Below,
                            "left" => TikzAnchor::Left,
                            _ => TikzAnchor::Right,
                        };
                    }
                }
                _ => {}
            }
            continue;
        }

        match item {
            "draw" => st.draw = Some(base_color),
            "fill" => st.fill = Some(base_color),
            "circle" => st.is_circle = true,
            "rectangle" | "box" => st.is_circle = false,
            "rounded corners" => st.rounded_pt = 4.0,
            "ultra thin" | "very thin" => st.line_width_pt = 0.3,
            "thin" => st.line_width_pt = 0.45,
            "semithick" => st.line_width_pt = 0.7,
            "thick" => st.line_width_pt = 0.95,
            "very thick" => st.line_width_pt = 1.35,
            "ultra thick" => st.line_width_pt = 1.85,
            "dashed" | " densely dashed" | "densely dashed" => st.dash = DashStyle::Dashed,
            "dotted" | "densely dotted" => st.dash = DashStyle::Dotted,
            "dashdotted" | "dash pattern" => st.dash = DashStyle::DashDotted,
            "->" | "-stealth" | "-latex" | "-to" | "->>" => st.arrow = ArrowKind::End,
            "<-" | "stealth-" | "latex-" => st.arrow = ArrowKind::Start,
            "<->" | "stealth-stealth" | "latex-latex" => st.arrow = ArrowKind::Both,
            "|->" => st.arrow = ArrowKind::BarEnd,
            "bend left" => st.bend_deg = Some(28.0),
            "bend right" => st.bend_deg = Some(-28.0),
            "above" => st.label_anchor = TikzAnchor::Above,
            "below" => st.label_anchor = TikzAnchor::Below,
            "left" => st.label_anchor = TikzAnchor::Left,
            "right" => st.label_anchor = TikzAnchor::Right,
            other => {
                // Bare color name or `blue!70!black` expression
                if other.contains('!') || is_known_color_word(other) {
                    let c = palette.resolve(other);
                    if st.draw.is_some() {
                        st.draw = Some(c);
                    }
                    if st.fill.is_some() {
                        st.fill = Some(c);
                    }
                    st.text_color = c;
                }
            }
        }
    }
}

fn is_known_color_word(s: &str) -> bool {
    matches!(
        s.to_ascii_lowercase().as_str(),
        "black"
            | "white"
            | "red"
            | "green"
            | "blue"
            | "cyan"
            | "magenta"
            | "yellow"
            | "gray"
            | "grey"
            | "darkgray"
            | "lightgray"
            | "orange"
            | "purple"
            | "violet"
            | "teal"
            | "brown"
            | "olive"
            | "pink"
            | "navyblue"
            | "royalblue"
            | "forestgreen"
            | "crimson"
            | "maroon"
    )
}

fn parse_tikz_dimen_pt(s: &str, unit_pt: f64) -> Option<f64> {
    let t = s.trim();
    if t.is_empty() {
        return None;
    }
    if let Some(v) = t.strip_suffix("pt") {
        v.trim().parse::<f64>().ok()
    } else if let Some(v) = t.strip_suffix("cm") {
        v.trim().parse::<f64>().ok().map(|x| x * 28.4527559)
    } else if let Some(v) = t.strip_suffix("mm") {
        v.trim().parse::<f64>().ok().map(|x| x * 2.84527559)
    } else if let Some(v) = t.strip_suffix("in") {
        v.trim().parse::<f64>().ok().map(|x| x * 72.27)
    } else if let Some(v) = t.strip_suffix("em") {
        v.trim().parse::<f64>().ok().map(|x| x * 10.0)
    } else {
        t.parse::<f64>().ok().map(|x| x * unit_pt)
    }
}

fn parse_coordinate_stmt(
    rest: &str,
    unit_x_pt: f64,
    unit_y_pt: f64,
    nodes: &mut HashMap<String, NodeGeom>,
) {
    let mut cur = rest.trim_start();
    if cur.starts_with('[') {
        let (r, _) = take_bracket_str(cur);
        cur = r.trim_start();
    }
    let (after_name, name) = take_paren_str(cur);
    let after_at = after_name.trim_start().strip_prefix("at").unwrap_or(after_name).trim_start();
    let (_, coord_s) = take_paren_str(after_at);
    if let Some((cx, cy, _)) = eval_coord(&coord_s, (0.0, 0.0), unit_x_pt, unit_y_pt, nodes) {
        nodes.insert(
            name.trim().to_string(),
            NodeGeom {
                cx_pt: cx,
                cy_pt: cy,
                half_w_pt: 0.0,
                half_h_pt: 0.0,
                is_circle: true,
            },
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn parse_node_stmt(
    rest: &str,
    unit_x_pt: f64,
    unit_y_pt: f64,
    palette: &ColorPalette,
    base_color: u32,
    named_styles: &HashMap<String, String>,
    nodes: &mut HashMap<String, NodeGeom>,
    ops: &mut Vec<RawGraphicOp>,
    labels: &mut Vec<RawLabel>,
) {
    let mut cur = rest.trim_start();
    let mut opt_s = String::new();
    let mut node_name = String::new();
    let mut explicit_coord: Option<String> = None;

    // `\node` allows `[opts]`, `(name)`, and `at (coord)` in any order before `{text}`!
    loop {
        cur = cur.trim_start();
        if cur.starts_with('[') {
            let (r, o) = take_bracket_str(cur);
            if !opt_s.is_empty() {
                opt_s.push(',');
            }
            opt_s.push_str(&o);
            cur = r;
        } else if cur.starts_with('(') {
            let (r, n) = take_paren_str(cur);
            node_name = n.trim().to_string();
            cur = r;
        } else if let Some(after_at) = cur.strip_prefix("at") {
            let after_at_ws = after_at.trim_start();
            if after_at_ws.starts_with('(') {
                let (r, c) = take_paren_str(after_at_ws);
                explicit_coord = Some(c);
                cur = r;
            } else {
                break;
            }
        } else {
            break;
        }
    }

    let (_, label_tex) = take_braced_str(cur.trim_start());
    let st = resolve_style(
        &opt_s,
        false,
        false,
        unit_x_pt,
        palette,
        base_color,
        named_styles,
        0,
    );

    let text_w = estimate_tex_label_width_pt(&label_tex) * st.font_scale;
    let text_h = if label_tex.trim().is_empty() {
        0.0
    } else {
        9.5 * st.font_scale
    };
    let box_w = (text_w + 2.0 * st.inner_sep_pt).max(st.min_w_pt);
    let box_h = (text_h + 2.0 * st.inner_sep_pt).max(st.min_h_pt);

    let (mut cx, mut cy) = if let Some(ref cs) = explicit_coord {
        eval_coord(cs, (0.0, 0.0), unit_x_pt, unit_y_pt, nodes)
            .map(|(x, y, _)| (x, y))
            .unwrap_or((0.0, 0.0))
    } else if let Some((ref target, dx, dy)) = st.rel_of {
        if let Some(ng) = nodes.get(target) {
            (
                ng.cx_pt + dx * (ng.half_w_pt + st.rel_sep_pt + box_w * 0.5),
                ng.cy_pt + dy * (ng.half_h_pt + st.rel_sep_pt + box_h * 0.5),
            )
        } else {
            (0.0, 0.0)
        }
    } else {
        (0.0, 0.0)
    };
    cx += st.xshift_pt;
    cy += st.yshift_pt;

    let (half_w, half_h) = if st.is_circle {
        let r = (box_w.max(box_h)) * 0.54;
        if st.draw.is_some() || st.fill.is_some() {
            ops.push(RawGraphicOp::Ellipse {
                cx,
                cy,
                rx: r,
                ry: r,
                stroke: st.draw,
                fill: st.fill,
                lw: st.line_width_pt,
                dash: st.dash,
            });
        }
        (r, r)
    } else {
        if st.draw.is_some() || st.fill.is_some() {
            ops.push(RawGraphicOp::Rect {
                cx,
                cy,
                w: box_w,
                h: box_h,
                r: st.rounded_pt,
                stroke: st.draw,
                fill: st.fill,
                lw: st.line_width_pt,
                dash: st.dash,
            });
        }
        (box_w * 0.5, box_h * 0.5)
    };

    if !node_name.is_empty() {
        nodes.insert(
            node_name,
            NodeGeom {
                cx_pt: cx,
                cy_pt: cy,
                half_w_pt: half_w,
                half_h_pt: half_h,
                is_circle: st.is_circle,
            },
        );
    }

    if !label_tex.trim().is_empty() {
        let (lx, ly) = apply_anchor_offset(cx, cy, st.label_anchor);
        labels.push(RawLabel {
            x_pt: lx,
            y_pt: ly,
            anchor: st.label_anchor,
            raw_tex: label_tex,
            color_rgba: st.text_color,
            font_scale: st.font_scale,
        });
    }
}

#[allow(clippy::too_many_arguments)]
fn parse_path_stmt(
    stmt: &str,
    unit_x_pt: f64,
    unit_y_pt: f64,
    palette: &ColorPalette,
    base_color: u32,
    named_styles: &HashMap<String, String>,
    nodes: &mut HashMap<String, NodeGeom>,
    ops: &mut Vec<RawGraphicOp>,
    labels: &mut Vec<RawLabel>,
    approx: &mut Vec<&'static str>,
) {
    let (default_draw, default_fill, mut cur) = if let Some(r) = stmt.strip_prefix("\\filldraw") {
        (true, true, r)
    } else if let Some(r) = stmt.strip_prefix("\\shadedraw") {
        (true, true, r)
    } else if let Some(r) = stmt.strip_prefix("\\draw") {
        (true, false, r)
    } else if let Some(r) = stmt.strip_prefix("\\fill") {
        (false, true, r)
    } else if let Some(r) = stmt.strip_prefix("\\shade") {
        (false, true, r)
    } else if let Some(r) = stmt.strip_prefix("\\path") {
        (false, false, r)
    } else if let Some(r) = stmt.strip_prefix("\\clip") {
        (false, false, r)
    } else {
        return;
    };

    cur = cur.trim_start();
    let opt_s = if cur.starts_with('[') {
        let (r, o) = take_bracket_str(cur);
        cur = r.trim_start();
        o
    } else {
        String::new()
    };

    let st = resolve_style(
        &opt_s,
        default_draw,
        default_fill,
        unit_x_pt,
        palette,
        base_color,
        named_styles,
        0,
    );

    let mut cur_pt = (0.0f64, 0.0f64);
    let mut cur_node: Option<String> = None;
    let mut poly: Vec<(f64, f64)> = Vec::new();
    let mut poly_start_node: Option<String> = None;
    let mut poly_end_node: Option<String> = None;

    let flush_poly = |poly: &mut Vec<(f64, f64)>,
                      start_n: &mut Option<String>,
                      end_n: &mut Option<String>,
                      closed: bool,
                      st: &StyleProps,
                      nodes: &HashMap<String, NodeGeom>,
                      ops: &mut Vec<RawGraphicOp>| {
        if poly.len() >= 2 {
            if !closed && poly.len() >= 2 {
                if let Some(ref sn) = *start_n {
                    if let Some(ng) = nodes.get(sn) {
                        poly[0] = clip_point_to_node(ng, poly[1]);
                    }
                }
                let last_i = poly.len() - 1;
                if let Some(ref en) = *end_n {
                    if let Some(ng) = nodes.get(en) {
                        poly[last_i] = clip_point_to_node(ng, poly[last_i - 1]);
                    }
                }
            }
            ops.push(RawGraphicOp::Path {
                pts: core::mem::take(poly),
                closed,
                stroke: st.draw,
                fill: st.fill,
                lw: st.line_width_pt,
                dash: st.dash,
                arrow: st.arrow,
            });
        } else {
            poly.clear();
        }
        *start_n = None;
        *end_n = None;
    };

    while !cur.trim().is_empty() {
        cur = cur.trim_start();
        if cur.starts_with('(') || cur.starts_with('+') {
            let mut rel_mode = 0u8; // 0=abs, 1=rel(+), 2=rel_update(++)
            if let Some(r2) = cur.strip_prefix("++") {
                rel_mode = 2;
                cur = r2.trim_start();
            } else if let Some(r1) = cur.strip_prefix('+') {
                rel_mode = 1;
                cur = r1.trim_start();
            }
            let (r, c_str) = take_paren_str(cur);
            cur = r;
            let base = if rel_mode > 0 { cur_pt } else { (0.0, 0.0) };
            if let Some((x, y, n_ref)) = eval_coord(&c_str, base, unit_x_pt, unit_y_pt, nodes) {
                let pt = if rel_mode > 0 {
                    (cur_pt.0 + x, cur_pt.1 + y)
                } else {
                    (x, y)
                };
                if rel_mode != 1 {
                    cur_pt = pt;
                    cur_node = n_ref.clone();
                }
                flush_poly(
                    &mut poly,
                    &mut poly_start_node,
                    &mut poly_end_node,
                    false,
                    &st,
                    nodes,
                    ops,
                );
                poly.push(pt);
                poly_start_node = n_ref;
            }
        } else if let Some(r) = cur.strip_prefix("--") {
            cur = r.trim_start();
            if let Some(r_cyc) = cur.strip_prefix("cycle") {
                cur = r_cyc;
                flush_poly(
                    &mut poly,
                    &mut poly_start_node,
                    &mut poly_end_node,
                    true,
                    &st,
                    nodes,
                    ops,
                );
                continue;
            }
            // Optional inline `node[...] {...}` before target coord OR after target coord
            cur = parse_optional_inline_edge_nodes(
                cur,
                cur_pt,
                cur_pt,
                unit_x_pt,
                palette,
                base_color,
                named_styles,
                labels,
            );
            let prev_pt = cur_pt;
            let (next_cur, next_pt, n_ref) =
                read_next_coord(cur, cur_pt, unit_x_pt, unit_y_pt, nodes);
            cur = next_cur;
            if let Some(p2) = next_pt {
                if poly.is_empty() {
                    poly.push(prev_pt);
                    poly_start_node = cur_node.clone();
                }
                poly.push(p2);
                poly_end_node = n_ref.clone();
                cur_pt = p2;
                cur_node = n_ref;
                cur = parse_optional_inline_edge_nodes(
                    cur.trim_start(),
                    prev_pt,
                    p2,
                    unit_x_pt,
                    palette,
                    base_color,
                    named_styles,
                    labels,
                );
            }
        } else if cur.starts_with("|-") || cur.starts_with("-|") {
            let vert_first = cur.starts_with("|-");
            cur = cur[2..].trim_start();
            let prev_pt = cur_pt;
            let (next_cur, next_pt, n_ref) =
                read_next_coord(cur, cur_pt, unit_x_pt, unit_y_pt, nodes);
            cur = next_cur;
            if let Some(p2) = next_pt {
                let corner = if vert_first {
                    (prev_pt.0, p2.1)
                } else {
                    (p2.0, prev_pt.1)
                };
                if poly.is_empty() {
                    poly.push(prev_pt);
                    poly_start_node = cur_node.clone();
                }
                poly.push(corner);
                poly.push(p2);
                poly_end_node = n_ref.clone();
                cur_pt = p2;
                cur_node = n_ref;
            }
        } else if let Some(r) = cur.strip_prefix("..") {
            flush_poly(
                &mut poly,
                &mut poly_start_node,
                &mut poly_end_node,
                false,
                &st,
                nodes,
                ops,
            );
            let after_ctrl = r.trim_start().strip_prefix("controls").unwrap_or(r).trim_start();
            let (r1, c1_opt, _) = read_next_coord(after_ctrl, cur_pt, unit_x_pt, unit_y_pt, nodes);
            let r1_trim = r1.trim_start();
            let (r2, c2_opt) = if let Some(after_and) = r1_trim.strip_prefix("and") {
                let (rx, c2, _) =
                    read_next_coord(after_and.trim_start(), cur_pt, unit_x_pt, unit_y_pt, nodes);
                (rx, c2)
            } else {
                (r1_trim, c1_opt)
            };
            let after_dots = r2.trim_start().strip_prefix("..").unwrap_or(r2).trim_start();
            let (r3, p3_opt, n_ref) =
                read_next_coord(after_dots, cur_pt, unit_x_pt, unit_y_pt, nodes);
            cur = r3;
            if let (Some(c1), Some(p3)) = (c1_opt, p3_opt) {
                let c2 = c2_opt.unwrap_or(c1);
                let mut p0 = cur_pt;
                let mut end_p = p3;
                if let Some(ref sn) = cur_node {
                    if let Some(ng) = nodes.get(sn) {
                        p0 = clip_point_to_node(ng, c1);
                    }
                }
                if let Some(ref en) = n_ref {
                    if let Some(ng) = nodes.get(en) {
                        end_p = clip_point_to_node(ng, c2);
                    }
                }
                ops.push(RawGraphicOp::Bezier {
                    p0,
                    c1,
                    c2,
                    p3: end_p,
                    stroke: st.draw,
                    lw: st.line_width_pt,
                    dash: st.dash,
                    arrow: st.arrow,
                });
                cur_pt = p3;
                cur_node = n_ref;
            }
        } else if cur.starts_with("edge") || cur.starts_with("to") {
            let is_edge = cur.starts_with("edge");
            cur = cur[if is_edge { 4 } else { 2 }..].trim_start();
            flush_poly(
                &mut poly,
                &mut poly_start_node,
                &mut poly_end_node,
                false,
                &st,
                nodes,
                ops,
            );
            let mut edge_st = st.clone();
            if is_edge && edge_st.draw.is_none() {
                edge_st.draw = Some(base_color);
            }
            if cur.starts_with('[') {
                let (r, eo) = take_bracket_str(cur);
                cur = r.trim_start();
                apply_style_kv_list(
                    &mut edge_st,
                    &eo,
                    unit_x_pt,
                    palette,
                    base_color,
                    named_styles,
                    0,
                );
            }
            let saved_pt = cur_pt;
            let saved_node = cur_node.clone();
            cur = parse_optional_inline_edge_nodes(
                cur,
                saved_pt,
                saved_pt,
                unit_x_pt,
                palette,
                base_color,
                named_styles,
                labels,
            );
            let (r_next, p3_opt, n_ref) =
                read_next_coord(cur.trim_start(), saved_pt, unit_x_pt, unit_y_pt, nodes);
            cur = r_next;
            if let Some(p3) = p3_opt {
                let (c1, c2) = compute_curved_controls(
                    saved_pt,
                    p3,
                    edge_st.bend_deg,
                    edge_st.out_deg,
                    edge_st.in_deg,
                );
                let mut p0 = saved_pt;
                let mut end_p = p3;
                if let Some(ref sn) = saved_node {
                    if let Some(ng) = nodes.get(sn) {
                        p0 = clip_point_to_node(ng, c1);
                    }
                }
                if let Some(ref en) = n_ref {
                    if let Some(ng) = nodes.get(en) {
                        end_p = clip_point_to_node(ng, c2);
                    }
                }
                let mid = (
                    0.125 * p0.0 + 0.375 * c1.0 + 0.375 * c2.0 + 0.125 * end_p.0,
                    0.125 * p0.1 + 0.375 * c1.1 + 0.375 * c2.1 + 0.125 * end_p.1,
                );
                ops.push(RawGraphicOp::Bezier {
                    p0,
                    c1,
                    c2,
                    p3: end_p,
                    stroke: edge_st.draw,
                    lw: edge_st.line_width_pt,
                    dash: edge_st.dash,
                    arrow: edge_st.arrow,
                });
                cur = parse_optional_inline_edge_nodes(
                    cur.trim_start(),
                    mid,
                    mid,
                    unit_x_pt,
                    palette,
                    base_color,
                    named_styles,
                    labels,
                );
                if !is_edge {
                    cur_pt = p3;
                    cur_node = n_ref;
                }
            }
        } else if let Some(r) = cur.strip_prefix("rectangle") {
            flush_poly(
                &mut poly,
                &mut poly_start_node,
                &mut poly_end_node,
                false,
                &st,
                nodes,
                ops,
            );
            let (r_next, p2_opt, _) =
                read_next_coord(r.trim_start(), cur_pt, unit_x_pt, unit_y_pt, nodes);
            cur = r_next;
            if let Some(p2) = p2_opt {
                let cx = 0.5 * (cur_pt.0 + p2.0);
                let cy = 0.5 * (cur_pt.1 + p2.1);
                let w = (p2.0 - cur_pt.0).abs();
                let h = (p2.1 - cur_pt.1).abs();
                ops.push(RawGraphicOp::Rect {
                    cx,
                    cy,
                    w,
                    h,
                    r: st.rounded_pt,
                    stroke: st.draw,
                    fill: st.fill,
                    lw: st.line_width_pt,
                    dash: st.dash,
                });
                cur_pt = p2;
            }
        } else if let Some(r) = cur.strip_prefix("circle") {
            flush_poly(
                &mut poly,
                &mut poly_start_node,
                &mut poly_end_node,
                false,
                &st,
                nodes,
                ops,
            );
            let rt = r.trim_start();
            let rad_pt = if rt.starts_with('(') {
                let (r2, rs) = take_paren_str(rt);
                cur = r2;
                parse_tikz_dimen_pt(&rs, unit_x_pt).unwrap_or(10.0)
            } else if rt.starts_with('[') {
                let (r2, bs) = take_bracket_str(rt);
                cur = r2;
                bs.split_once('=')
                    .and_then(|(_, v)| parse_tikz_dimen_pt(v, unit_x_pt))
                    .unwrap_or(10.0)
            } else {
                cur = rt;
                10.0
            };
            ops.push(RawGraphicOp::Ellipse {
                cx: cur_pt.0,
                cy: cur_pt.1,
                rx: rad_pt,
                ry: rad_pt,
                stroke: st.draw,
                fill: st.fill,
                lw: st.line_width_pt,
                dash: st.dash,
            });
        } else if let Some(r) = cur.strip_prefix("ellipse") {
            flush_poly(
                &mut poly,
                &mut poly_start_node,
                &mut poly_end_node,
                false,
                &st,
                nodes,
                ops,
            );
            let rt = r.trim_start();
            let (rx, ry) = if rt.starts_with('(') {
                let (r2, es) = take_paren_str(rt);
                cur = r2;
                if let Some((a, b)) = es.split_once("and") {
                    (
                        parse_tikz_dimen_pt(a, unit_x_pt).unwrap_or(16.0),
                        parse_tikz_dimen_pt(b, unit_y_pt).unwrap_or(10.0),
                    )
                } else {
                    (16.0, 10.0)
                }
            } else {
                cur = rt;
                (16.0, 10.0)
            };
            ops.push(RawGraphicOp::Ellipse {
                cx: cur_pt.0,
                cy: cur_pt.1,
                rx,
                ry,
                stroke: st.draw,
                fill: st.fill,
                lw: st.line_width_pt,
                dash: st.dash,
            });
        } else if let Some(r) = cur.strip_prefix("grid") {
            flush_poly(
                &mut poly,
                &mut poly_start_node,
                &mut poly_end_node,
                false,
                &st,
                nodes,
                ops,
            );
            let mut gt = r.trim_start();
            let mut step_x = unit_x_pt;
            let mut step_y = unit_y_pt;
            if gt.starts_with('[') {
                let (r2, go) = take_bracket_str(gt);
                gt = r2.trim_start();
                if let Some((_, sv)) = go.split_once("step=") {
                    if let Some(sp) = parse_tikz_dimen_pt(sv.split(',').next().unwrap_or(""), unit_x_pt) {
                        step_x = sp;
                        step_y = sp;
                    }
                }
            }
            let (r_next, p2_opt, _) = read_next_coord(gt, cur_pt, unit_x_pt, unit_y_pt, nodes);
            cur = r_next;
            if let Some(p2) = p2_opt {
                let x0 = cur_pt.0.min(p2.0);
                let x1 = cur_pt.0.max(p2.0);
                let y0 = cur_pt.1.min(p2.1);
                let y1 = cur_pt.1.max(p2.1);
                let mut x = x0;
                while x <= x1 + 0.1 && step_x > 1.0 {
                    ops.push(RawGraphicOp::Path {
                        pts: vec![(x, y0), (x, y1)],
                        closed: false,
                        stroke: st.draw,
                        fill: None,
                        lw: st.line_width_pt * 0.6,
                        dash: st.dash,
                        arrow: ArrowKind::None,
                    });
                    x += step_x;
                }
                let mut y = y0;
                while y <= y1 + 0.1 && step_y > 1.0 {
                    ops.push(RawGraphicOp::Path {
                        pts: vec![(x0, y), (x1, y)],
                        closed: false,
                        stroke: st.draw,
                        fill: None,
                        lw: st.line_width_pt * 0.6,
                        dash: st.dash,
                        arrow: ArrowKind::None,
                    });
                    y += step_y;
                }
                cur_pt = p2;
            }
        } else if cur.starts_with("node") {
            let next_cur = parse_optional_inline_edge_nodes(
                cur,
                cur_pt,
                cur_pt,
                unit_x_pt,
                palette,
                base_color,
                named_styles,
                labels,
            );
            if next_cur.len() == cur.len() {
                cur = &cur[4..];
            } else {
                cur = next_cur;
            }
        } else {
            if cur.starts_with("arc") || cur.starts_with("plot") || cur.starts_with("parabola") {
                approx.push("tikzpicture: arc/plot path operation dropped");
            }
            // Advance past unrecognized token safely to avoid infinite loops
            let ch = cur.chars().next().unwrap();
            cur = &cur[ch.len_utf8()..];
        }
    }

    flush_poly(
        &mut poly,
        &mut poly_start_node,
        &mut poly_end_node,
        false,
        &st,
        nodes,
        ops,
    );
}

#[allow(clippy::too_many_arguments)]
fn parse_optional_inline_edge_nodes<'a>(
    mut cur: &'a str,
    p0: (f64, f64),
    p1: (f64, f64),
    unit_x_pt: f64,
    palette: &ColorPalette,
    base_color: u32,
    named_styles: &HashMap<String, String>,
    labels: &mut Vec<RawLabel>,
) -> &'a str {
    while let Some(after_kw) = cur.trim_start().strip_prefix("node") {
        let mut r = after_kw.trim_start();
        let mut n_opts = String::new();
        let mut explicit_at: Option<(f64, f64)> = None;
        loop {
            if r.starts_with('[') {
                let (r2, o) = take_bracket_str(r);
                if !n_opts.is_empty() {
                    n_opts.push(',');
                }
                n_opts.push_str(&o);
                r = r2.trim_start();
            } else if r.starts_with('(') {
                let (r2, _) = take_paren_str(r);
                r = r2.trim_start();
            } else if let Some(after_at) = r.strip_prefix("at") {
                if after_at.starts_with(|c: char| c.is_whitespace() || c == '(') {
                    let after_at = after_at.trim_start();
                    if after_at.starts_with('(') {
                        let (r2, c_str) = take_paren_str(after_at);
                        if let Some((xs, ys)) = c_str.split_once(',') {
                            if let (Some(x), Some(y)) = (
                                parse_tikz_dimen_pt(xs, unit_x_pt),
                                parse_tikz_dimen_pt(ys, unit_x_pt),
                            ) {
                                explicit_at = Some((x, y));
                            }
                        }
                        r = r2.trim_start();
                        continue;
                    }
                }
                break;
            } else {
                break;
            }
        }
        if !r.starts_with('{') {
            break;
        }
        let (r_end, txt) = take_braced_str(r);
        let st = resolve_style(
            &n_opts,
            false,
            false,
            unit_x_pt,
            palette,
            base_color,
            named_styles,
            0,
        );
        let (base_x, base_y) = explicit_at.unwrap_or((0.5 * (p0.0 + p1.0), 0.5 * (p0.1 + p1.1)));
        let mid_x = base_x + st.xshift_pt;
        let mid_y = base_y + st.yshift_pt;
        let (lx, ly) = apply_anchor_offset(mid_x, mid_y, st.label_anchor);
        labels.push(RawLabel {
            x_pt: lx,
            y_pt: ly,
            anchor: st.label_anchor,
            raw_tex: txt,
            color_rgba: st.text_color,
            font_scale: st.font_scale * 0.92,
        });
        cur = r_end;
    }
    cur
}

fn apply_anchor_offset(x: f64, y: f64, anchor: TikzAnchor) -> (f64, f64) {
    match anchor {
        TikzAnchor::Center => (x, y),
        TikzAnchor::Above => (x, y + 6.5),
        TikzAnchor::Below => (x, y - 7.5),
        TikzAnchor::Left => (x - 5.0, y),
        TikzAnchor::Right => (x + 5.0, y),
    }
}

fn compute_curved_controls(
    p0: (f64, f64),
    p3: (f64, f64),
    bend_deg: Option<f64>,
    out_deg: Option<f64>,
    in_deg: Option<f64>,
) -> ((f64, f64), (f64, f64)) {
    let dx = p3.0 - p0.0;
    let dy = p3.1 - p0.1;
    let dist = (dx * dx + dy * dy).sqrt().max(1.0);
    let r = dist * 0.36;

    if let (Some(o_d), Some(i_d)) = (out_deg, in_deg) {
        let o_rad = o_d.to_radians();
        let i_rad = i_d.to_radians();
        return (
            (p0.0 + r * o_rad.cos(), p0.1 + r * o_rad.sin()),
            (p3.0 + r * i_rad.cos(), p3.1 + r * i_rad.sin()),
        );
    }

    let bend = bend_deg.unwrap_or(0.0);
    if bend.abs() < 0.1 {
        return (
            (p0.0 + dx / 3.0, p0.1 + dy / 3.0),
            (p0.0 + 2.0 * dx / 3.0, p0.1 + 2.0 * dy / 3.0),
        );
    }
    let base_ang = dy.atan2(dx);
    // In TikZ `+y` up coordinates, `bend left` bends toward `base_ang + bend`?
    // Wait: moving left of heading `(dx, dy)` in standard math (+y up) IS `+bend_rad`,
    // wait: in TikZ `bend left=30` from `(0,0)` to `(4,0)` curves ABOVE the line (`+y`),
    // which IS `+30 deg` from `0 deg`!
    let b_rad = bend.to_radians();
    let a1 = base_ang + b_rad;
    let a2 = (base_ang + core::f64::consts::PI) - b_rad;
    (
        (p0.0 + r * a1.cos(), p0.1 + r * a1.sin()),
        (p3.0 + r * a2.cos(), p3.1 + r * a2.sin()),
    )
}

fn clip_point_to_node(ng: &NodeGeom, toward: (f64, f64)) -> (f64, f64) {
    let dx = toward.0 - ng.cx_pt;
    let dy = toward.1 - ng.cy_pt;
    if dx.abs() < 1e-4 && dy.abs() < 1e-4 {
        return (ng.cx_pt, ng.cy_pt);
    }
    if ng.is_circle {
        let len = (dx * dx + dy * dy).sqrt();
        return (
            ng.cx_pt + dx / len * ng.half_w_pt,
            ng.cy_pt + dy / len * ng.half_h_pt,
        );
    }
    let tx = if dx.abs() > 1e-6 {
        ng.half_w_pt / dx.abs()
    } else {
        f64::INFINITY
    };
    let ty = if dy.abs() > 1e-6 {
        ng.half_h_pt / dy.abs()
    } else {
        f64::INFINITY
    };
    let t = tx.min(ty).min(1.0);
    (ng.cx_pt + dx * t, ng.cy_pt + dy * t)
}

fn read_next_coord<'a>(
    mut cur: &'a str,
    base: (f64, f64),
    unit_x_pt: f64,
    unit_y_pt: f64,
    nodes: &HashMap<String, NodeGeom>,
) -> (&'a str, Option<(f64, f64)>, Option<String>) {
    cur = cur.trim_start();
    let mut rel = false;
    if let Some(r2) = cur.strip_prefix("++") {
        rel = true;
        cur = r2.trim_start();
    } else if let Some(r1) = cur.strip_prefix('+') {
        rel = true;
        cur = r1.trim_start();
    }
    if !cur.starts_with('(') {
        return (cur, None, None);
    }
    let (r, cs) = take_paren_str(cur);
    if let Some((x, y, n_ref)) = eval_coord(&cs, base, unit_x_pt, unit_y_pt, nodes) {
        let pt = if rel { (base.0 + x, base.1 + y) } else { (x, y) };
        (r, Some(pt), if rel { None } else { n_ref })
    } else {
        (r, None, None)
    }
}

fn eval_coord(
    raw: &str,
    _base: (f64, f64),
    unit_x_pt: f64,
    unit_y_pt: f64,
    nodes: &HashMap<String, NodeGeom>,
) -> Option<(f64, f64, Option<String>)> {
    let mut s = raw.trim();
    let mut xshift = 0.0f64;
    let mut yshift = 0.0f64;
    if s.starts_with('[') {
        let (rest, shift_opts) = take_bracket_str(s);
        s = rest.trim();
        for kv in split_top_level_commas(&shift_opts) {
            if let Some((k, v)) = kv.split_once('=') {
                match k.trim() {
                    "xshift" => xshift = parse_tikz_dimen_pt(v, unit_x_pt).unwrap_or(0.0),
                    "yshift" => yshift = parse_tikz_dimen_pt(v, unit_y_pt).unwrap_or(0.0),
                    _ => {}
                }
            }
        }
    }

    // Cartesian `(x, y)`
    if let Some((xs, ys)) = s.split_once(',') {
        let x = parse_tikz_dimen_pt(xs, unit_x_pt)?;
        let y = parse_tikz_dimen_pt(ys, unit_y_pt)?;
        return Some((x + xshift, y + yshift, None));
    }

    // Polar `(angle:radius)`
    if let Some((ang_s, rad_s)) = s.split_once(':') {
        if let Ok(deg) = ang_s.trim().parse::<f64>() {
            if let Some(r_pt) = parse_tikz_dimen_pt(rad_s, unit_x_pt) {
                let rad = deg.to_radians();
                return Some((r_pt * rad.cos() + xshift, r_pt * rad.sin() + yshift, None));
            }
        }
    }

    // Node or `(node.anchor)`
    let (n_name, anchor_opt) = match s.split_once('.') {
        Some((n, a)) => (n.trim(), Some(a.trim())),
        None => (s, None),
    };
    let ng = nodes.get(n_name)?;
    if let Some(anc) = anchor_opt {
        let (ax, ay) = match anc {
            "north" => (ng.cx_pt, ng.cy_pt + ng.half_h_pt),
            "south" => (ng.cx_pt, ng.cy_pt - ng.half_h_pt),
            "east" => (ng.cx_pt + ng.half_w_pt, ng.cy_pt),
            "west" => (ng.cx_pt - ng.half_w_pt, ng.cy_pt),
            "north east" => (ng.cx_pt + ng.half_w_pt, ng.cy_pt + ng.half_h_pt),
            "north west" => (ng.cx_pt - ng.half_w_pt, ng.cy_pt + ng.half_h_pt),
            "south east" => (ng.cx_pt + ng.half_w_pt, ng.cy_pt - ng.half_h_pt),
            "south west" => (ng.cx_pt - ng.half_w_pt, ng.cy_pt - ng.half_h_pt),
            _ => (ng.cx_pt, ng.cy_pt),
        };
        // Explicit anchor overrides automatic border clipping
        Some((ax + xshift, ay + yshift, None))
    } else {
        let clip_ref = if xshift == 0.0 && yshift == 0.0 {
            Some(n_name.to_string())
        } else {
            None
        };
        Some((ng.cx_pt + xshift, ng.cy_pt + yshift, clip_ref))
    }
}

fn estimate_tex_label_width_pt(raw_tex: &str) -> f64 {
    let mut visible_chars = 0.0f64;
    let mut chars = raw_tex.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '$' | '{' | '}' | '^' | '_' => {}
            '\\' => {
                let mut cs = String::new();
                while let Some(&nc) = chars.peek() {
                    if nc.is_ascii_alphabetic() {
                        cs.push(nc);
                        chars.next();
                    } else {
                        if cs.is_empty() {
                            chars.next();
                        }
                        break;
                    }
                }
                match cs.as_str() {
                    "textbf" | "textit" | "mathrm" | "mathbf" | "mathcal" | "mathbb" | "text"
                    | "operatorname" | "scriptsize" | "footnotesize" | "small" => {}
                    "qquad" => visible_chars += 3.0,
                    "quad" => visible_chars += 1.6,
                    _ => visible_chars += 1.1,
                }
            }
            'i' | 'l' | 'j' | '.' | ',' | ':' | ';' | '!' | '|' => visible_chars += 0.48,
            'm' | 'w' | 'M' | 'W' => visible_chars += 1.35,
            c if c.is_ascii_uppercase() => visible_chars += 1.15,
            _ => visible_chars += 0.92,
        }
    }
    (visible_chars * 5.2).max(4.0)
}

fn take_braced_str(s: &str) -> (&str, String) {
    let t = s.trim_start();
    if !t.starts_with('{') {
        return (t, String::new());
    }
    let mut depth = 0i32;
    for (idx, ch) in t.char_indices() {
        if ch == '{' {
            depth += 1;
        } else if ch == '}' {
            depth -= 1;
            if depth == 0 {
                return (&t[idx + 1..], t[1..idx].to_string());
            }
        }
    }
    ("", t[1..].to_string())
}

fn take_bracket_str(s: &str) -> (&str, String) {
    let t = s.trim_start();
    if !t.starts_with('[') {
        return (t, String::new());
    }
    let mut depth = 0i32;
    let mut brace = 0i32;
    for (idx, ch) in t.char_indices() {
        match ch {
            '{' => brace += 1,
            '}' => brace = (brace - 1).max(0),
            '[' if brace == 0 => depth += 1,
            ']' if brace == 0 => {
                depth -= 1;
                if depth == 0 {
                    return (&t[idx + 1..], t[1..idx].to_string());
                }
            }
            _ => {}
        }
    }
    ("", t[1..].to_string())
}

fn take_paren_str(s: &str) -> (&str, String) {
    let t = s.trim_start();
    if !t.starts_with('(') {
        return (t, String::new());
    }
    let mut depth = 0i32;
    for (idx, ch) in t.char_indices() {
        if ch == '(' {
            depth += 1;
        } else if ch == ')' {
            depth -= 1;
            if depth == 0 {
                return (&t[idx + 1..], t[1..idx].to_string());
            }
        }
    }
    ("", t[1..].to_string())
}

fn take_braced_or_bracket_name(s: &str) -> (&str, String) {
    if s.starts_with('{') {
        take_braced_str(s)
    } else if s.starts_with('[') {
        take_bracket_str(s)
    } else {
        (s, String::new())
    }
}

fn take_bracket_or_braced(s: &str) -> (&str, String) {
    if s.starts_with('[') {
        take_bracket_str(s)
    } else {
        take_braced_str(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compiles_tikz_nodes_foreach_and_arrows() {
        let palette = ColorPalette::new();
        let src = r#"
            \tikzset{layer/.style={draw=blue!70!black, fill=blue!10, rounded corners, minimum width=1.8cm, minimum height=0.7cm}}
            \node[layer] (in) at (0, 0) {Input $X$};
            \node[layer, right=1.4cm of in] (attn) {Attention $\mathcal{A}$};
            \draw[->, thick] (in) -- node[above] {$W_Q, W_K$} (attn);
            \foreach \i in {1,...,3} {
                \draw[fill=teal!30] (\i, -1.2) circle (3pt);
            }
        "#;
        let diag = compile_tikzpicture(Some("scale=1.0"), src, &palette, 0x0000_00ff);
        assert!(diag.width > Scaled::from_pt_int(80));
        assert!(diag.height > Scaled::from_pt_int(40));
        // 2 rect nodes + 1 arrow path + 3 foreach circles = 6 vector ops
        assert_eq!(diag.ops.len(), 6);
        // 2 node labels + 1 edge label = 3 labels
        assert_eq!(diag.labels.len(), 3);
    }
}
