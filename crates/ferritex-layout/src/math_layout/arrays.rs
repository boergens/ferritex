//! Arrays inside formulas, as LaTeX and amsmath build them with `\halign`: `array` and the
//! `matrix` family (latex.ltx `\@array`), `cases`, `\substack` (`subarray`), `smallmatrix`
//! and `aligned`. Each is a `\vcenter`ed vbox of rows; cells are typeset as formulas of their
//! own.

use std::sync::LazyLock;

use ferritex_core::scaled::half;
use ferritex_core::{Scaled, SourceSpan};
use ferritex_vm::math_ast::{ArrayKind, MathArray, MathField, MathItem, Noad, NoadKind};

use super::mlist::{mult_dimen, size_of, MathCtx, DISPLAY, SCRIPT, TEXT};
use super::nodes::{hpack, vpack, Node, PBox};

/// amsmath's `{}` in front of the right-hand cells of `aligned` (`$\displaystyle{{}##}$`).
static EMPTY_ORD: LazyLock<MathItem> = LazyLock::new(|| {
    MathItem::Noad(Noad::new(NoadKind::Ord, MathField::Empty, SourceSpan::default()))
});

/// How rows are spaced: TeX's interline glue with these parameters.
struct Interline {
    baselineskip: Scaled,
    lineskip: Scaled,
    lineskip_limit: Scaled,
}

struct Layout {
    cell_style: u8,
    /// Space before column `c` (index 0) and after the last column.
    left_pad: Vec<Scaled>,
    right_pad: Vec<Scaled>,
    /// Row strut (height, depth), if any.
    strut: Option<(Scaled, Scaled)>,
    interline: Interline,
    /// amsmath `aligned`: right-hand cells start with an empty Ord.
    lead_ord_odd: bool,
}

fn col_align(a: &MathArray, c: usize) -> u8 {
    match a.kind {
        ArrayKind::Aligned => {
            if c % 2 == 0 {
                b'r'
            } else {
                b'l'
            }
        }
        ArrayKind::Cases => b'l',
        ArrayKind::Substack | ArrayKind::SmallMatrix | ArrayKind::VerEq | ArrayKind::Overlay => b'c',
        ArrayKind::Array => a.cols.get(c).or(a.cols.last()).copied().unwrap_or(b'c'),
    }
}

/// `.7\baselineskip` / `.3\baselineskip` (`\strutbox`), times `\arraystretch`.
fn strut(a: &MathArray) -> (Scaled, Scaled) {
    let ht = mult_dimen(a.baselineskip, 0, 45875);
    let dp = mult_dimen(a.baselineskip, 0, 19661);
    let n = (a.stretch_permille / 1000) as i32;
    let f = ((a.stretch_permille % 1000) as i64 * 65536 / 1000) as i32;
    (mult_dimen(ht, n, f), mult_dimen(dp, n, f))
}

/// `\@vereq` and `\ooalign`: one centred cell per row, in the current (uncramped) style.
fn stacked_box(ctx: &MathCtx<'_>, a: &MathArray, style: u8) -> PBox {
    let style = style & !1;
    let cells: Vec<PBox> = a
        .rows
        .iter()
        .map(|r| {
            let mut hl = Vec::new();
            for cell in r {
                hl.extend(ctx.mlist_to_hlist(cell, style, false));
            }
            hpack(hl)
        })
        .collect();
    let w = cells.iter().fold(Scaled::ZERO, |m, b| m.max(b.width));
    let rows: Vec<PBox> = cells
        .into_iter()
        .map(|b| {
            // `\hfil ... \hfil`: the first glue gets round(excess / 2).
            let lead = Scaled(half((w - b.width).0));
            let bw = b.width;
            let mut r = hpack(vec![Node::Kern(lead), Node::boxed(b), Node::Kern(w - lead - bw)]);
            r.width = w;
            r
        })
        .collect();
    if a.kind == ArrayKind::Overlay {
        // `\vtop{\baselineskip\z@skip ...}` with `\lineskiplimit-\maxdimen`: every row on
        // the first row's baseline.
        let mut list = Vec::with_capacity(2 * rows.len());
        for (i, r) in rows.into_iter().enumerate() {
            if i > 0 {
                list.push(Node::Kern(-w));
            }
            list.push(Node::boxed(r));
        }
        let mut b = hpack(list);
        b.width = w;
        return b;
    }
    // `\lower.5\p@\vbox{\lineskiplimit\maxdimen\lineskip-.5\p@ ...}`.
    let mut list = Vec::with_capacity(2 * rows.len());
    for (i, r) in rows.into_iter().enumerate() {
        if i > 0 {
            list.push(Node::Kern(-Scaled::from_pt_f64(0.5)));
        }
        list.push(Node::boxed(r));
    }
    let mut v = vpack(list);
    v.shift = Scaled::from_pt_f64(0.5);
    v
}

pub(crate) fn array_box(ctx: &MathCtx<'_>, a: &MathArray, style: u8) -> PBox {
    if matches!(a.kind, ArrayKind::VerEq | ArrayKind::Overlay) {
        return stacked_box(ctx, a, style);
    }
    let ncols = a.rows.iter().map(|r| r.len()).max().unwrap_or(0).max(1);
    let zero = Scaled::ZERO;
    let layout = match a.kind {
        ArrayKind::Array | ArrayKind::Cases => {
            let cases = a.kind == ArrayKind::Cases;
            let mut left_pad = vec![a.col_sep; ncols];
            let mut right_pad = vec![a.col_sep; ncols];
            if cases {
                // `@{}l@{\quad}l@{}`.
                left_pad.iter_mut().for_each(|p| *p = zero);
                right_pad.iter_mut().for_each(|p| *p = zero);
                for p in right_pad.iter_mut().take(ncols - 1) {
                    *p = a.quad;
                }
            } else if a.trim_outer {
                left_pad[0] = zero;
                right_pad[ncols - 1] = zero;
            }
            Layout {
                cell_style: TEXT,
                left_pad,
                right_pad,
                strut: Some(strut(a)),
                // `\lineskip\z@ \baselineskip\z@` in `\@array`.
                interline: Interline {
                    baselineskip: zero,
                    lineskip: zero,
                    lineskip_limit: zero,
                },
                lead_ord_odd: false,
            }
        }
        ArrayKind::Substack | ArrayKind::SmallMatrix | ArrayKind::VerEq | ArrayKind::Overlay => {
            let s = size_of(SCRIPT);
            let (bs, ls) = if a.kind == ArrayKind::Substack {
                // `\baselineskip\fontdimen10\scriptfont2 + \fontdimen12\scriptfont2`,
                // `\lineskip 3\fontdimen8\scriptfont3`.
                (
                    ctx.sy(s).num3 + ctx.sy(s).denom2,
                    Scaled(3 * ctx.ex(s).rule_thickness.0),
                )
            } else {
                // `\baselineskip6\ex@ \lineskip1.5\ex@`.
                let ex = ams_ex(ctx.env.sizes[0]);
                (mult_dimen(ex, 6, 0), mult_dimen(ex, 1, 32768))
            };
            let mut right_pad = vec![zero; ncols];
            if a.kind == ArrayKind::SmallMatrix {
                // `&&\thickspace` in the template, in text mode: `\kern.2777em`.
                let em = a.quad;
                let th = mult_dimen(em, 0, ferritex_core::scaled::round_decimals(&[2, 7, 7, 7]));
                for p in right_pad.iter_mut().take(ncols - 1) {
                    *p = th;
                }
            }
            Layout {
                cell_style: SCRIPT,
                left_pad: vec![zero; ncols],
                right_pad,
                strut: None,
                interline: Interline {
                    baselineskip: bs,
                    lineskip: ls,
                    lineskip_limit: ls,
                },
                lead_ord_odd: false,
            }
        }
        ArrayKind::Aligned => {
            // `\spread@equation` (`\openup\jot`) and `\tabskip\alignsep@` between column
            // pairs.
            let jot = Scaled::from_pt_int(3);
            let mut right_pad = vec![zero; ncols];
            for (c, p) in right_pad.iter_mut().enumerate() {
                if c % 2 == 1 && c + 1 < ncols {
                    *p = Scaled::from_pt_int(10);
                }
            }
            let (sh, sd) = strut(a);
            Layout {
                cell_style: DISPLAY,
                left_pad: vec![zero; ncols],
                right_pad,
                strut: Some((sh, sd)),
                interline: Interline {
                    baselineskip: a.baselineskip + jot,
                    lineskip: Scaled::ONE_PT + jot,
                    lineskip_limit: jot,
                },
                lead_ord_odd: true,
            }
        }
    };

    // Typeset the cells.
    let mut cells: Vec<Vec<PBox>> = Vec::with_capacity(a.rows.len());
    let mut widths = vec![zero; ncols];
    for row in &a.rows {
        let mut boxes = Vec::with_capacity(row.len());
        for (c, cell) in row.iter().enumerate() {
            let lead = (layout.lead_ord_odd && c % 2 == 1).then(|| &*EMPTY_ORD);
            let h = ctx.mlist_to_hlist_lead(lead, cell, layout.cell_style, false);
            let b = hpack(h);
            widths[c] = widths[c].max(b.width);
            boxes.push(b);
        }
        cells.push(boxes);
    }

    // Set the rows.
    let total_w: Scaled = (0..ncols)
        .map(|c| layout.left_pad[c] + widths[c] + layout.right_pad[c])
        .fold(zero, |a, b| a + b);
    let mut rows: Vec<Node> = Vec::with_capacity(2 * cells.len());
    let mut prev_depth: Option<Scaled> = None;
    for boxes in cells {
        let (mut h, mut d) = layout.strut.unwrap_or((zero, zero));
        let mut list: Vec<Node> = Vec::with_capacity(2 * ncols + 1);
        // Start of the current column and end of the material placed so far.
        let mut col_x = zero;
        let mut cursor = zero;
        for (c, b) in boxes.into_iter().enumerate() {
            h = h.max(b.height);
            d = d.max(b.depth);
            let excess = widths[c] - b.width;
            let lead = match col_align(a, c) {
                b'l' => zero,
                b'r' => excess,
                // Two `\hfil`s: the first gets round(excess / 2) (§625).
                _ => Scaled(half(excess.0)),
            };
            let x = col_x + layout.left_pad[c] + lead;
            list.push(Node::Kern(x - cursor));
            cursor = x + b.width;
            list.push(Node::boxed(b));
            col_x += layout.left_pad[c] + widths[c] + layout.right_pad[c];
        }
        if total_w > cursor {
            list.push(Node::Kern(total_w - cursor));
        }
        let row = PBox {
            width: total_w,
            height: h,
            depth: d,
            list,
            ..PBox::default()
        };
        if let Some(pd) = prev_depth {
            let il = &layout.interline;
            let g = il.baselineskip - pd - h;
            rows.push(Node::Kern(if g < il.lineskip_limit { il.lineskip } else { g }));
        }
        prev_depth = Some(d);
        rows.push(Node::boxed(row));
    }
    let mut v = vpack(rows);
    // `\vcenter` (§736) in the surrounding style.
    let delta = v.height + v.depth;
    v.height = ctx.sy(size_of(style)).axis_height + Scaled(half(delta.0));
    v.depth = delta - v.height;
    v
}

/// amsgen's `\compute@ex@` for font size `size` (`\ex@`: 1pt at 10pt, a little more for
/// larger sizes, a little less for smaller ones).
pub(crate) fn ams_ex(size: Scaled) -> Scaled {
    let pt = Scaled::ONE_PT;
    let mut d = -size;
    if d < Scaled::from_pt_int(-20) {
        return mult_dimen(pt, 1, 32768);
    }
    d = Scaled(2 * (d + Scaled::from_pt_int(10)).0);
    let negative = d > Scaled::ZERO;
    if d < Scaled::ZERO {
        d = -d;
    }
    d -= Scaled(1000);
    let mut vfuzz = pt;
    while d > Scaled::ZERO {
        vfuzz = mult_dimen(vfuzz, 0, 63570);
        d -= pt;
    }
    let d = pt - vfuzz;
    if negative {
        pt - d
    } else {
        pt + d
    }
}
