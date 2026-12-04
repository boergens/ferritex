//! Displayed formulas: TeX's `after_math` for a display (tex.web §1199–§1205) with its
//! equation number, and amsmath's multi-row displays (`align`, `gather`, `multline`).

use std::sync::LazyLock;

use ferritex_core::scaled::half;
use ferritex_core::{FontKey, GlueOrder, GlueSpec, Scaled, SourceSpan};
use ferritex_fonts::FontSystem;
use ferritex_vm::math_ast::{DisplayKind, DisplayRow, MathEnv, MathField, MathItem, MathText, NoadKind};

use super::mlist::{mult_dimen, MathCtx, DISPLAY, TEXT};
use super::nodes::{emit_box, hpack, hpack_to, Emitter, Node, PBox};
use crate::boxes::LayoutElement;

/// What a display needs from the paragraph and page around it (§1145–§1146, §1199).
#[derive(Clone, Copy, Debug)]
pub struct DisplayContext {
    /// `\predisplaysize`: where the last line before the display ends, plus 2em
    /// (`-max_dimen` when the display does not follow a line).
    pub pre_display_size: Scaled,
    /// `\displaywidth` and `\displayindent`.
    pub display_width: Scaled,
    pub display_indent: Scaled,
    pub above_skip: GlueSpec,
    pub below_skip: GlueSpec,
    pub above_short_skip: GlueSpec,
    pub below_short_skip: GlueSpec,
    /// `\baselineskip` (amsmath's `\strutbox` and `\openup\jot` start from it).
    pub baselineskip: Scaled,
    pub pre_display_penalty: i32,
    pub post_display_penalty: i32,
    /// The font of equation numbers (`\normalfont` at the text size).
    pub tag_font: FontKey,
}

/// How a display line is spaced from the line above it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DisplaySpacing {
    /// TeX's interline glue with the current `\baselineskip`, `\lineskip`, `\lineskiplimit`.
    Normal,
    /// amsmath's rows after `\openup\jot`: interline glue with all three increased by `jot`;
    /// the `first` row also gets `\vskip-\lineskiplimit\vskip\normallineskiplimit`
    /// (`\@display@init`).
    Spread { jot: Scaled, first: bool },
}

/// The vertical material a display contributes, in order.
#[derive(Clone, Debug)]
pub enum DisplayPiece {
    Penalty(i32),
    Glue(GlueSpec),
    Line {
        elements: Vec<LayoutElement>,
        height: Scaled,
        depth: Scaled,
        spacing: DisplaySpacing,
    },
}

/// amsmath's `{}` in front of the right-hand cells of `align` (`$\displaystyle{{}##}$`).
static EMPTY_ORD: LazyLock<MathItem> =
    LazyLock::new(|| MathItem::noad(NoadKind::Ord, MathField::Empty, SourceSpan::default()));

/// Lay out a display: §1199–§1205 for a single formula with an optional equation number, or
/// amsmath's geometry for multi-row displays.
pub fn layout_display(
    rows: &[DisplayRow],
    kind: DisplayKind,
    env: &MathEnv,
    dc: &DisplayContext,
    color_rgba: u32,
    fonts: &FontSystem,
    span: SourceSpan,
) -> Vec<DisplayPiece> {
    let ctx = MathCtx::new(fonts, env, span);
    if kind == DisplayKind::Single && rows.len() <= 1 {
        let Some(row) = rows.first() else { return Vec::new() };
        let mut hl = Vec::new();
        for cell in &row.cells {
            hl.extend(ctx.mlist_to_hlist(cell, DISPLAY, false));
        }
        let b = hpack(hl);
        let tag = row.tag.as_deref().map(|t| text_pbox(&ctx, t, dc.tag_font));
        return single_display(&ctx, b, tag, row.tag_left, dc, color_rgba, span);
    }
    multi_display(&ctx, rows, kind, dc, color_rgba, span)
}

fn text_pbox(ctx: &MathCtx<'_>, t: &str, font: FontKey) -> PBox {
    let mt = MathText {
        text: t.to_string(),
        font,
        scales_with_style: false,
    };
    super::text::text_box(ctx, &mt, TEXT)
}

/// §1199–§1205: a display, with an equation number on the right (`\eqno`) or on the left
/// (`\leqno`, `l`).
fn single_display(
    ctx: &MathCtx<'_>,
    mut b: PBox,
    tag: Option<PBox>,
    l: bool,
    dc: &DisplayContext,
    color_rgba: u32,
    span: SourceSpan,
) -> Vec<DisplayPiece> {
    let z = dc.display_width;
    let s = dc.display_indent;
    let mut e = tag.as_ref().map_or(Scaled::ZERO, |a| a.width);
    let q = if e != Scaled::ZERO {
        e + ctx.sy(0).quad
    } else {
        Scaled::ZERO
    };
    let mut w = b.width;
    // §1201: squeeze a display that is too wide.
    if w + q > z {
        if e != Scaled::ZERO && w - shrink_of(&b) + q <= z {
            b = hpack_to(std::mem::take(&mut b.list), z - q);
        } else {
            e = Scaled::ZERO;
            if w > z {
                b = hpack_to(std::mem::take(&mut b.list), z);
            }
        }
        w = b.width;
    }
    // §1202.
    let mut d = Scaled(half((z - w).0));
    if e > Scaled::ZERO && d < Scaled(2 * e.0) {
        d = Scaled(half((z - w - e).0));
        if matches!(b.list.first(), Some(Node::Glue(_))) {
            d = Scaled::ZERO;
        }
    }
    let mut out = Vec::with_capacity(6);
    // §1203.
    out.push(DisplayPiece::Penalty(dc.pre_display_penalty));
    let (g1, mut g2) = if d + s <= dc.pre_display_size || l {
        (dc.above_skip, dc.below_skip)
    } else {
        (dc.above_short_skip, dc.below_short_skip)
    };
    let mut tag = tag;
    if l && e == Scaled::ZERO {
        // A left number that did not fit goes on a line of its own, above.
        if let Some(a) = tag.take() {
            out.push(line_piece(&a, s, color_rgba, span, DisplaySpacing::Normal));
            out.push(DisplayPiece::Penalty(10_000));
        } else {
            out.push(DisplayPiece::Glue(g1));
        }
    } else {
        out.push(DisplayPiece::Glue(g1));
    }
    // §1204.
    let mut line = vec![Node::boxed(b)];
    let mut eq_line = None;
    match tag {
        Some(a) if e != Scaled::ZERO => {
            let r = Node::Kern(z - w - e - d);
            if l {
                line.insert(0, r);
                line.insert(0, Node::boxed(a));
                d = Scaled::ZERO;
            } else {
                line.push(r);
                line.push(Node::boxed(a));
            }
        }
        Some(a) => eq_line = Some(a),
        None => {}
    }
    let row = hpack(line);
    out.push(line_piece(&row, s + d, color_rgba, span, DisplaySpacing::Normal));
    // §1205: a right number that did not fit goes on a line of its own.
    if let Some(a) = eq_line {
        out.push(DisplayPiece::Penalty(10_000));
        let x = s + z - a.width;
        out.push(line_piece(&a, x, color_rgba, span, DisplaySpacing::Normal));
        g2 = GlueSpec::ZERO;
    }
    out.push(DisplayPiece::Penalty(dc.post_display_penalty));
    if g2 != GlueSpec::ZERO {
        out.push(DisplayPiece::Glue(g2));
    }
    out
}

/// Total finite shrinkability of a box's glue.
fn shrink_of(b: &PBox) -> Scaled {
    let mut t = 0i64;
    for n in &b.list {
        if let Node::Glue(g) = n {
            if g.shrink_order == GlueOrder::Normal {
                t += g.shrink.0 as i64;
            }
        }
    }
    Scaled(t.clamp(i32::MIN as i64, i32::MAX as i64) as i32)
}

fn line_piece(
    b: &PBox,
    x: Scaled,
    color_rgba: u32,
    span: SourceSpan,
    spacing: DisplaySpacing,
) -> DisplayPiece {
    let mut em = Emitter::new(color_rgba);
    emit_box(b, x, Scaled::ZERO, &mut em, span);
    DisplayPiece::Line {
        elements: em.finish(),
        height: b.height,
        depth: b.depth,
        spacing,
    }
}

/// amsmath's `align` (rl column pairs placed with `\eqnshift@` and `\alignsep@` as `\measure@`
/// computes them), `gather` and `multline` (centred rows; `multline`'s first and last rows
/// flush with `\multlinegap`), tags at the right margin, rows `\openup\jot`.
fn multi_display(
    ctx: &MathCtx<'_>,
    rows: &[DisplayRow],
    kind: DisplayKind,
    dc: &DisplayContext,
    color_rgba: u32,
    span: SourceSpan,
) -> Vec<DisplayPiece> {
    let dw = dc.display_width;
    let s = dc.display_indent;
    // amsmath's `\strut@` (`\strutbox`: .7 and .3 `\baselineskip`).
    let strut_h = mult_dimen(dc.baselineskip, 0, 45875);
    let strut_d = mult_dimen(dc.baselineskip, 0, 19661);
    let jot = Scaled::from_pt_int(3);
    let align = kind == DisplayKind::Align;
    let mut boxes: Vec<Vec<PBox>> = Vec::with_capacity(rows.len());
    let mut ncols = 0usize;
    for row in rows {
        let mut v = Vec::with_capacity(row.cells.len());
        if align {
            for (c, cell) in row.cells.iter().enumerate() {
                let lead = (c % 2 == 1).then(|| &*EMPTY_ORD);
                v.push(hpack(ctx.mlist_to_hlist_lead(lead, cell, DISPLAY, false)));
            }
        } else {
            // `multline` rows are `$\displaystyle{}##$`.
            let lead = (kind == DisplayKind::Multline).then(|| &*EMPTY_ORD);
            let mut hl = Vec::new();
            for (c, cell) in row.cells.iter().enumerate() {
                hl.extend(ctx.mlist_to_hlist_lead(if c == 0 { lead } else { None }, cell, DISPLAY, false));
            }
            v.push(hpack(hl));
        }
        ncols = ncols.max(v.len());
        boxes.push(v);
    }
    let mut colw = vec![Scaled::ZERO; ncols.max(1)];
    for v in &boxes {
        for (c, b) in v.iter().enumerate() {
            colw[c] = colw[c].max(b.width);
        }
    }
    let totwidth = colw.iter().fold(Scaled::ZERO, |a, b| a + *b);
    // amsmath `\measure@` for `align` (`\xatlevel@` 1, not fleqn).
    let maxfields = (ncols as i32 + 1) / 2 * 2;
    let pairs = (maxfields / 2).max(1);
    let gaps = pairs - 1;
    let mut eqnshift = Scaled((dw - totwidth).0 / (pairs + 1));
    let mut alignsep = eqnshift;
    let minalignsep = Scaled::from_pt_int(10);
    if alignsep < minalignsep {
        alignsep = minalignsep;
        if eqnshift > Scaled::ZERO {
            eqnshift = Scaled((dw - totwidth - Scaled(gaps * alignsep.0)).0 / 2);
        }
    }
    let max_tag_w = rows
        .iter()
        .filter_map(|r| r.tag.as_deref())
        .map(|t| text_pbox(ctx, t, dc.tag_font).width)
        .max()
        .unwrap_or(Scaled::ZERO);
    let mintagsep = Scaled::from_pt_int(6);
    if align && max_tag_w > Scaled::ZERO {
        let content_span = totwidth + Scaled(gaps * alignsep.0);
        if eqnshift + content_span + mintagsep + max_tag_w > dw {
            eqnshift = (dw - content_span - mintagsep - max_tag_w).max(Scaled::ZERO);
        }
    }
    if eqnshift < Scaled::ZERO {
        eqnshift = Scaled::ZERO;
    }

    let mut out = Vec::with_capacity(rows.len() * 2 + 4);
    out.push(DisplayPiece::Penalty(dc.pre_display_penalty));
    out.push(DisplayPiece::Glue(dc.above_skip));
    let nrows = rows.len();
    let gap = Scaled::from_pt_int(10);
    for (r, (row, cells)) in rows.iter().zip(boxes).enumerate() {
        let mut list: Vec<Node> = Vec::with_capacity(2 * ncols + 3);
        let (mut h, mut d) = (strut_h, strut_d);
        let row_w = cells.iter().fold(Scaled::ZERO, |a, b| a + b.width);
        let mut cursor = Scaled::ZERO;
        if align {
            let mut col_x = eqnshift;
            for (c, b) in cells.into_iter().enumerate() {
                h = h.max(b.height);
                d = d.max(b.depth);
                let x = if c % 2 == 0 {
                    col_x + colw[c] - b.width
                } else {
                    col_x
                };
                list.push(Node::Kern(x - cursor));
                cursor = x + b.width;
                list.push(Node::boxed(b));
                col_x += colw[c];
                if c % 2 == 1 {
                    col_x += alignsep;
                }
            }
        } else {
            // amsmath `\multline@` / `\rendmultline@`: the first row starts `\multlinegap`
            // from the left, the last ends `\multlinegap` from the right (or is followed by
            // `\multlinetaggap` and the tag), the others are centred.
            let tag_w = row
                .tag
                .as_deref()
                .map_or(Scaled::ZERO, |t| text_pbox(ctx, t, dc.tag_font).width);
            let x = match kind {
                DisplayKind::Multline if nrows == 1 => gap,
                DisplayKind::Multline if r == 0 => gap,
                DisplayKind::Multline if r + 1 == nrows && row.tag.is_some() => {
                    dw - tag_w - gap - row_w
                }
                DisplayKind::Multline if r + 1 == nrows => dw - row_w - gap,
                _ => Scaled(half((dw - row_w).0)),
            };
            for b in cells {
                h = h.max(b.height);
                d = d.max(b.depth);
                list.push(Node::Kern(x - cursor));
                cursor = x + b.width;
                list.push(Node::boxed(b));
            }
        }
        let mut deferred_tag: Option<PBox> = None;
        if let Some(t) = row.tag.as_deref() {
            let a = text_pbox(ctx, t, dc.tag_font);
            if kind == DisplayKind::Multline && nrows == 1 {
                h = h.max(a.height);
                d = d.max(a.depth);
                let x = cursor + gap;
                list.push(Node::Kern(x - cursor));
                list.push(Node::boxed(a));
            } else if cursor + Scaled::from_pt_int(4) <= dw - a.width {
                h = h.max(a.height);
                d = d.max(a.depth);
                let x = dw - a.width;
                list.push(Node::Kern(x - cursor));
                list.push(Node::boxed(a));
            } else {
                deferred_tag = Some(a);
            }
        }
        let mut rb = hpack(list);
        rb.height = h;
        rb.depth = d;
        if r > 0 {
            // `\interdisplaylinepenalty`.
            out.push(DisplayPiece::Penalty(100));
        }
        out.push(line_piece(
            &rb,
            s,
            color_rgba,
            span,
            // `multline`'s measuring `\halign` (`\mmeasure@`) already ran the `\everycr` that
            // corrects the first row, so its first row keeps the full spread glue.
            DisplaySpacing::Spread {
                jot,
                first: r == 0 && kind != DisplayKind::Multline,
            },
        ));
        if let Some(a) = deferred_tag {
            out.push(DisplayPiece::Penalty(10_000));
            out.push(line_piece(
                &a,
                s + dw - a.width,
                color_rgba,
                span,
                DisplaySpacing::Spread { jot, first: false },
            ));
        }
    }
    out.push(DisplayPiece::Penalty(dc.post_display_penalty));
    out.push(DisplayPiece::Glue(dc.below_skip));
    out
}
