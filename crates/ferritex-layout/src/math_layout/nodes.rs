//! The node types `mlist_to_hlist` produces (TeX's char, box, rule, glue, kern and penalty
//! nodes), box packaging (`hpack` §649, `vpack` §668) and shipping a box out to positioned
//! layout elements (`hlist_out` §619, `vlist_out` §629).

use ferritex_core::math_glyphs::raw_glyph_char;
use ferritex_core::{FontKey, GlueOrder, GlueSpec, Scaled, SourceSpan};
use ferritex_fonts::FontSystem;

use crate::boxes::LayoutElement;

/// TeX's `null_flag` (§138): a running rule dimension.
pub(crate) const RUNNING: Scaled = Scaled(-(1 << 30));

#[derive(Clone, Copy, Debug)]
pub(crate) struct CharNode {
    pub font: FontKey,
    pub code: u8,
    /// What the glyph stands for in the output text; `'\0'` for a math font glyph, which is
    /// written as the raw TFM code (see `ferritex_core::math_glyphs`).
    pub text: char,
    pub width: Scaled,
    pub height: Scaled,
    pub depth: Scaled,
    pub span: SourceSpan,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) enum GlueSign {
    #[default]
    Normal,
    Stretching,
    Shrinking,
}

/// An hbox or vbox (§135–§137).
#[derive(Clone, Debug, Default)]
pub(crate) struct PBox {
    pub vertical: bool,
    pub width: Scaled,
    pub height: Scaled,
    pub depth: Scaled,
    /// `shift_amount`: down in an hlist, right in a vlist.
    pub shift: Scaled,
    pub list: Vec<Node>,
    pub glue_sign: GlueSign,
    pub glue_order: GlueOrder,
    pub glue_set: f64,
}

#[derive(Clone, Debug)]
pub(crate) enum Node {
    Char(CharNode),
    Box(Box<PBox>),
    Rule {
        width: Scaled,
        height: Scaled,
        depth: Scaled,
    },
    Glue(GlueSpec),
    Kern(Scaled),
    Penalty(i32),
}

impl Node {
    pub fn boxed(b: PBox) -> Self {
        Node::Box(Box::new(b))
    }
}

impl PBox {
    pub fn empty() -> Self {
        Self::default()
    }
}

/// `new_character` plus the metrics TeX reads from it later.
pub(crate) fn char_node(fonts: &FontSystem, font: FontKey, code: u8, span: SourceSpan) -> CharNode {
    let g = fonts.glyph(font, code);
    CharNode {
        font,
        code,
        text: '\0',
        width: g.width,
        height: g.height,
        depth: g.depth,
        span,
    }
}

/// `char_box` (§709): a box holding one character, its width including the italic correction.
pub(crate) fn char_box(fonts: &FontSystem, font: FontKey, code: u8, span: SourceSpan) -> PBox {
    let g = fonts.glyph(font, code);
    let c = CharNode {
        font,
        code,
        text: '\0',
        width: g.width,
        height: g.height,
        depth: g.depth,
        span,
    };
    PBox {
        width: g.width + g.italic,
        height: g.height,
        depth: g.depth,
        list: vec![Node::Char(c)],
        ..PBox::default()
    }
}

#[derive(Default)]
struct Totals {
    stretch: [i64; 4],
    shrink: [i64; 4],
}

impl Totals {
    fn add(&mut self, g: &GlueSpec) {
        self.stretch[g.stretch_order as usize] += g.stretch.0 as i64;
        self.shrink[g.shrink_order as usize] += g.shrink.0 as i64;
    }
    fn top(v: &[i64; 4]) -> (GlueOrder, i64) {
        for (o, order) in [
            (3, GlueOrder::Filll),
            (2, GlueOrder::Fill),
            (1, GlueOrder::Fil),
            (0, GlueOrder::Normal),
        ] {
            if v[o] != 0 {
                return (order, v[o]);
            }
        }
        (GlueOrder::Normal, 0)
    }
}

/// Natural dimensions of an hlist (`hpack(p, natural)`, §649–§656): width, height, depth.
pub(crate) fn hlist_dims(list: &[Node]) -> (Scaled, Scaled, Scaled) {
    let (mut w, mut h, mut d) = (0i32, 0i32, 0i32);
    for n in list {
        match n {
            Node::Char(c) => {
                w += c.width.0;
                h = h.max(c.height.0);
                d = d.max(c.depth.0);
            }
            Node::Box(b) => {
                w += b.width.0;
                h = h.max(b.height.0 - b.shift.0);
                d = d.max(b.depth.0 + b.shift.0);
            }
            Node::Rule {
                width,
                height,
                depth,
            } => {
                w += width.0;
                h = h.max(height.0);
                d = d.max(depth.0);
            }
            Node::Glue(g) => w += g.width.0,
            Node::Kern(k) => w += k.0,
            Node::Penalty(_) => {}
        }
    }
    (Scaled(w), Scaled(h), Scaled(d))
}

/// `hpack(p, natural)`.
pub(crate) fn hpack(list: Vec<Node>) -> PBox {
    let (w, h, d) = hlist_dims(&list);
    PBox {
        width: w,
        height: h,
        depth: d,
        list,
        ..PBox::default()
    }
}

/// `hpack(p, w, exactly)` (§649, §657–§665): set the glue to reach width `w`.
pub(crate) fn hpack_to(list: Vec<Node>, w: Scaled) -> PBox {
    let (nat, h, d) = hlist_dims(&list);
    let mut totals = Totals::default();
    for n in &list {
        if let Node::Glue(g) = n {
            totals.add(g);
        }
    }
    let mut b = PBox {
        width: w,
        height: h,
        depth: d,
        list,
        ..PBox::default()
    };
    let x = w.0 as i64 - nat.0 as i64;
    if x > 0 {
        let (o, total) = Totals::top(&totals.stretch);
        b.glue_order = o;
        if total != 0 {
            b.glue_sign = GlueSign::Stretching;
            b.glue_set = x as f64 / total as f64;
        }
    } else if x < 0 {
        let (o, total) = Totals::top(&totals.shrink);
        b.glue_order = o;
        if total != 0 {
            b.glue_sign = GlueSign::Shrinking;
            b.glue_set = (-x) as f64 / total as f64;
            // §664: finite shrinkage cannot exceed the available amount.
            if o == GlueOrder::Normal && b.glue_set > 1.0 {
                b.glue_set = 1.0;
            }
        }
    }
    b
}

/// `vpack(p, natural)` (§668–§672).
pub(crate) fn vpack(list: Vec<Node>) -> PBox {
    let (mut w, mut x, mut d) = (0i32, 0i32, 0i32);
    for n in &list {
        match n {
            Node::Box(b) => {
                x += d + b.height.0;
                d = b.depth.0;
                w = w.max(b.width.0 + b.shift.0);
            }
            Node::Rule {
                width,
                height,
                depth,
            } => {
                x += d + height.0;
                d = depth.0;
                if *width != RUNNING {
                    w = w.max(width.0);
                }
            }
            Node::Glue(g) => {
                x += d + g.width.0;
                d = 0;
            }
            Node::Kern(k) => {
                x += d + k.0;
                d = 0;
            }
            Node::Char(c) => {
                // Not in TeX's vlists; treated like a box holding the character.
                x += d + c.height.0;
                d = c.depth.0;
                w = w.max(c.width.0);
            }
            Node::Penalty(_) => {}
        }
    }
    PBox {
        vertical: true,
        width: Scaled(w),
        height: Scaled(x),
        depth: Scaled(d),
        list,
        ..PBox::default()
    }
}

/// `rebox` (§715): centre box `b` in width `w` with `\hss` glue on both sides.
pub(crate) fn rebox(fonts: &FontSystem, mut b: PBox, w: Scaled) -> PBox {
    if b.width != w && !b.list.is_empty() {
        if b.vertical {
            b = hpack(vec![Node::boxed(b)]);
        }
        let mut list = std::mem::take(&mut b.list);
        if list.len() == 1 {
            if let Node::Char(c) = &list[0] {
                let v = fonts.glyph(c.font, c.code).width;
                if v != b.width {
                    list.push(Node::Kern(b.width - v));
                }
            }
        }
        let ss = GlueSpec {
            width: Scaled::ZERO,
            stretch: Scaled(1 << 16),
            stretch_order: GlueOrder::Fil,
            shrink: Scaled(1 << 16),
            shrink_order: GlueOrder::Fil,
        };
        let mut l = Vec::with_capacity(list.len() + 2);
        l.push(Node::Glue(ss));
        l.extend(list);
        l.push(Node::Glue(ss));
        let mut r = hpack_to(l, w);
        r.shift = Scaled::ZERO;
        r
    } else {
        b.width = w;
        b
    }
}

/// Collects shipped-out elements, merging consecutive characters of one font on one baseline
/// into a glyph run.
pub(crate) struct Emitter {
    pub elements: Vec<LayoutElement>,
    pub color_rgba: u32,
    run: Option<Run>,
}

struct Run {
    x: Scaled,
    baseline: Scaled,
    end_x: Scaled,
    font: FontKey,
    text: String,
    span: SourceSpan,
}

impl Emitter {
    pub fn new(color_rgba: u32) -> Self {
        Self {
            elements: Vec::new(),
            color_rgba,
            run: None,
        }
    }

    fn glyph(&mut self, c: &CharNode, x: Scaled, baseline: Scaled) {
        let ch = if c.text == '\0' {
            raw_glyph_char(c.code)
        } else {
            c.text
        };
        if let Some(r) = &mut self.run {
            if r.font == c.font && r.baseline == baseline && r.end_x == x {
                r.text.push(ch);
                r.end_x = x + c.width;
                r.span = r.span.merge(c.span);
                return;
            }
        }
        self.flush();
        let mut text = String::with_capacity(8);
        text.push(ch);
        self.run = Some(Run {
            x,
            baseline,
            end_x: x + c.width,
            font: c.font,
            text,
            span: c.span,
        });
    }

    pub fn flush(&mut self) {
        if let Some(r) = self.run.take() {
            self.elements.push(LayoutElement::GlyphRun {
                x: r.x,
                baseline_y: r.baseline,
                text: r.text,
                font: r.font,
                width: r.end_x - r.x,
                color_rgba: self.color_rgba,
                span: r.span,
            });
        }
    }

    fn rule(&mut self, x: Scaled, top: Scaled, width: Scaled, height: Scaled, span: SourceSpan) {
        if width.0 <= 0 || height.0 <= 0 {
            return;
        }
        self.flush();
        self.elements.push(LayoutElement::Rule {
            x,
            top_y: top,
            width,
            height,
            color_rgba: self.color_rgba,
            span,
        });
    }

    pub fn finish(mut self) -> Vec<LayoutElement> {
        self.flush();
        self.elements
    }
}

/// Width of glue `g` in a box set with `b`'s glue, using TeX's cumulative rounding (§625).
struct GlueCursor {
    cur_glue: f64,
    cur_g: i32,
}

impl GlueCursor {
    fn new() -> Self {
        Self {
            cur_glue: 0.0,
            cur_g: 0,
        }
    }
    fn advance(&mut self, b: &PBox, g: &GlueSpec) -> Scaled {
        let mut w = g.width.0 - self.cur_g;
        match b.glue_sign {
            GlueSign::Stretching if g.stretch_order == b.glue_order => {
                self.cur_glue += g.stretch.0 as f64;
                let t = (b.glue_set * self.cur_glue).clamp(-1e9, 1e9);
                self.cur_g = t.round() as i32;
            }
            GlueSign::Shrinking if g.shrink_order == b.glue_order => {
                self.cur_glue -= g.shrink.0 as f64;
                let t = (b.glue_set * self.cur_glue).clamp(-1e9, 1e9);
                self.cur_g = t.round() as i32;
            }
            _ => {}
        }
        w += self.cur_g;
        Scaled(w)
    }
}

/// Ship out box `b` with its reference point at (`x`, `baseline`) (`hlist_out` / `vlist_out`).
pub(crate) fn emit_box(b: &PBox, x: Scaled, baseline: Scaled, out: &mut Emitter, span: SourceSpan) {
    if b.vertical {
        emit_vlist(b, x, baseline, out, span);
    } else {
        emit_hlist(b, x, baseline, out, span);
    }
}

fn emit_hlist(b: &PBox, left: Scaled, baseline: Scaled, out: &mut Emitter, span: SourceSpan) {
    let mut h = left;
    let mut gc = GlueCursor::new();
    for n in &b.list {
        match n {
            Node::Char(c) => {
                out.glyph(c, h, baseline);
                h += c.width;
            }
            Node::Box(inner) => {
                if !inner.list.is_empty() {
                    emit_box(inner, h, baseline + inner.shift, out, span);
                }
                h += inner.width;
            }
            Node::Rule {
                width,
                height,
                depth,
            } => {
                let ht = if *height == RUNNING { b.height } else { *height };
                let dp = if *depth == RUNNING { b.depth } else { *depth };
                out.rule(h, baseline - ht, *width, ht + dp, span);
                h += *width;
            }
            Node::Glue(g) => h += gc.advance(b, g),
            Node::Kern(k) => h += *k,
            Node::Penalty(_) => {}
        }
    }
}

fn emit_vlist(b: &PBox, left: Scaled, baseline: Scaled, out: &mut Emitter, span: SourceSpan) {
    let mut v = baseline - b.height;
    let mut gc = GlueCursor::new();
    for n in &b.list {
        match n {
            Node::Box(inner) => {
                v += inner.height;
                if !inner.list.is_empty() {
                    emit_box(inner, left + inner.shift, v, out, span);
                }
                v += inner.depth;
            }
            Node::Char(c) => {
                v += c.height;
                out.glyph(c, left, v);
                v += c.depth;
            }
            Node::Rule {
                width,
                height,
                depth,
            } => {
                let w = if *width == RUNNING { b.width } else { *width };
                let ht = height.0.max(0) + depth.0.max(0);
                out.rule(left, v, w, Scaled(ht), span);
                v += Scaled(ht);
            }
            Node::Glue(g) => v += gc.advance(b, g),
            Node::Kern(k) => v += *k,
            Node::Penalty(_) => {}
        }
    }
}
