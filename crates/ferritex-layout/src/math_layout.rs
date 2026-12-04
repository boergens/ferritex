//! Math typesetting by TeX's rules (The TeXbook, Appendix G; tex.web §680–§767): the native
//! math parser's mlists (`ferritex_vm::math_ast`) are converted to boxes with
//! `mlist_to_hlist`, using the fonts of the math families at text, script and scriptscript
//! size and their `\fontdimen` parameters.

mod arrays;
mod display;
mod mlist;
mod nodes;
mod text;

use ferritex_core::{FontKey, Scaled, SourceSpan};
use ferritex_fonts::FontSystem;
use ferritex_vm::math_ast::{MathFormula, MathText};

use crate::boxes::{HItem, LayoutBox, LayoutElement};
use mlist::{MathCtx, DISPLAY, TEXT};
use nodes::{emit_box, hpack, Emitter, Node, PBox};

pub use display::{layout_display, DisplayContext, DisplayPiece, DisplaySpacing};

fn to_layout_box(b: &PBox, color_rgba: u32, span: SourceSpan) -> LayoutBox {
    let mut em = Emitter::new(color_rgba);
    emit_box(b, Scaled::ZERO, Scaled::ZERO, &mut em, span);
    LayoutBox {
        width: b.width,
        height: b.height,
        depth: b.depth,
        elements: em.finish(),
        span,
    }
}

/// A formula as one box, in display style (`display`) or text style, with no line-break
/// penalties: a displayed equation (§1194) or a formula in a table cell.
pub fn layout_formula(
    formula: &MathFormula,
    display: bool,
    color_rgba: u32,
    fonts: &FontSystem,
    span: SourceSpan,
) -> LayoutBox {
    let ctx = MathCtx::new(fonts, &formula.env, span);
    let style = if display { DISPLAY } else { TEXT };
    let b = hpack(ctx.mlist_to_hlist(&formula.list, style, false));
    to_layout_box(&b, color_rgba, span)
}

/// A formula in a paragraph (§1196): its hlist in text style with `\binoppenalty` and
/// `\relpenalty` after binary operators and relations, as paragraph items. Characters and
/// boxes between two glue, kern or penalty items form one box; math glue cannot be a line
/// break (TeX does not break at glue inside a formula), so each gets an infinite penalty in
/// front. `\mathsurround` kerns go at both ends.
pub fn inline_math_items(
    formula: &MathFormula,
    color_rgba: u32,
    fonts: &FontSystem,
    span: SourceSpan,
) -> Vec<HItem> {
    let ctx = MathCtx::new(fonts, &formula.env, span);
    let hlist = ctx.mlist_to_hlist(&formula.list, TEXT, true);
    let mut items: Vec<HItem> = Vec::with_capacity(hlist.len() / 2 + 3);
    // The math-on and math-off nodes (§1196): kerns of width `\mathsurround`, so the formula
    // never starts or ends with glue (a space after it is still a legal break).
    let surround = formula.env.math_surround;
    items.push(HItem::Kern {
        width: surround,
        explicit: true,
    });
    let mut group: Vec<Node> = Vec::new();
    let flush = |group: &mut Vec<Node>, items: &mut Vec<HItem>| {
        if !group.is_empty() {
            let b = hpack(std::mem::take(group));
            items.push(HItem::Box(to_layout_box(&b, color_rgba, span)));
        }
    };
    for n in hlist {
        match n {
            Node::Glue(spec) => {
                flush(&mut group, &mut items);
                items.push(penalty_item(10_000));
                items.push(HItem::Glue { spec, span });
            }
            Node::Kern(k) => {
                flush(&mut group, &mut items);
                items.push(HItem::Kern {
                    width: k,
                    explicit: true,
                });
            }
            Node::Penalty(p) => {
                flush(&mut group, &mut items);
                items.push(penalty_item(p));
            }
            other => group.push(other),
        }
    }
    flush(&mut group, &mut items);
    items.push(HItem::Kern {
        width: surround,
        explicit: true,
    });
    items
}

fn penalty_item(penalty: i32) -> HItem {
    HItem::Penalty { penalty }
}

/// An hbox of text in a text font (an equation number such as `(1)`), with the font's
/// ligatures and kerns.
pub fn text_hbox(text: &str, font: FontKey, color_rgba: u32, fonts: &FontSystem, span: SourceSpan) -> LayoutBox {
    let env = ferritex_vm::math_ast::MathEnv::default();
    let ctx = MathCtx::new(fonts, &env, span);
    let t = MathText {
        text: text.to_string(),
        font,
        scales_with_style: false,
    };
    let b = text::text_box(&ctx, &t, TEXT);
    to_layout_box(&b, color_rgba, span)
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
                crop,
                span,
            } => target.push(LayoutElement::Image {
                x: *x + dx,
                top_y: *top_y + dy,
                width: *width,
                height: *height,
                asset_path: asset_path.clone(),
                page_num: *page_num,
                angle_milli_deg: *angle_milli_deg,
                crop: *crop,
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
            LayoutElement::Write { .. } => target.push(el.clone()),
        }
    }
}
