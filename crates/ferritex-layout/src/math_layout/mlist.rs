//! `mlist_to_hlist` (tex.web §719–§767, with pdfTeX's e-TeX changes): The TeXbook's Appendix G.
//! Section numbers in comments are tex.web's.

use std::cell::Cell;

use ferritex_core::scaled::{half, nx_plus_y, x_over_n, xn_over_d};
use ferritex_core::{FontKey, GlueOrder, GlueSpec, Scaled, SourceSpan};
use ferritex_fonts::{FontSystem, ResolvedLigKern};
use ferritex_vm::math_ast::{
    BigDelimiter, Delimiter, Fraction, Limits, MathChar, MathEnv, MathField, MathGlueKind, MathItem,
    MathPhantom, MathStyleCmd, Noad, NoadKind,
};

use super::nodes::{
    char_box, char_node, hlist_dims, hpack, rebox, vpack, CharNode, Node, PBox, RUNNING,
};

/// Style codes (§688): even = uncramped, odd = cramped.
pub(crate) const DISPLAY: u8 = 0;
pub(crate) const TEXT: u8 = 2;
pub(crate) const SCRIPT: u8 = 4;
pub(crate) const SCRIPT_SCRIPT: u8 = 6;

/// §702.
#[inline]
pub(crate) fn cramped(s: u8) -> u8 {
    2 * (s / 2) + 1
}
#[inline]
fn sub_style(s: u8) -> u8 {
    2 * (s / 4) + SCRIPT + 1
}
#[inline]
fn sup_style(s: u8) -> u8 {
    2 * (s / 4) + SCRIPT + (s % 2)
}
#[inline]
fn num_style(s: u8) -> u8 {
    s + 2 - 2 * (s / 6)
}
#[inline]
fn denom_style(s: u8) -> u8 {
    2 * (s / 2) + 1 + 2 - 2 * (s / 6)
}

/// §703: the size index (0 text, 1 script, 2 scriptscript) of a style.
#[inline]
pub(crate) fn size_of(style: u8) -> usize {
    if style < SCRIPT {
        0
    } else {
        ((style - TEXT) / 2) as usize
    }
}

pub(crate) fn style_code(s: MathStyleCmd) -> u8 {
    match s {
        MathStyleCmd::Display => DISPLAY,
        MathStyleCmd::Text => TEXT,
        MathStyleCmd::Script => SCRIPT,
        MathStyleCmd::ScriptScript => SCRIPT_SCRIPT,
    }
}

/// Noad types as TeX numbers them for spacing (§682–§687, §761).
const ORD: u8 = 0;
const OP: u8 = 1;
const BIN: u8 = 2;
const REL: u8 = 3;
const OPEN: u8 = 4;
const CLOSE: u8 = 5;
const PUNCT: u8 = 6;
const INNER: u8 = 7;
const RADICAL: u8 = 8;
const FRACTION: u8 = 9;
const UNDER: u8 = 10;
const OVER: u8 = 11;
const ACCENT: u8 = 12;
const VCENTER: u8 = 13;
const LEFT: u8 = 14;
const RIGHT: u8 = 15;

/// §764: the inter-atom spacing table.
const MATH_SPACING: &[u8; 64] =
    b"02340001\
22*40001\
33**3**3\
44*04004\
00*00000\
02340001\
11*11111\
12341011";

const INF_PENALTY: i32 = 10_000;

static EMPTY_FIELD: MathField = MathField::Empty;

/// fam2 ("math symbol") parameters at one size (§700).
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct SyParams {
    pub x_height: Scaled,
    pub quad: Scaled,
    pub num1: Scaled,
    pub num2: Scaled,
    pub num3: Scaled,
    pub denom1: Scaled,
    pub denom2: Scaled,
    pub sup1: Scaled,
    pub sup2: Scaled,
    pub sup3: Scaled,
    pub sub1: Scaled,
    pub sub2: Scaled,
    pub sup_drop: Scaled,
    pub sub_drop: Scaled,
    pub delim1: Scaled,
    pub delim2: Scaled,
    pub axis_height: Scaled,
}

/// fam3 ("math extension") parameters at one size (§701).
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct ExParams {
    pub rule_thickness: Scaled,
    pub big_op_spacing: [Scaled; 5],
}

/// What a formula is typeset with: fonts of every family at the three sizes and their
/// parameters.
pub(crate) struct MathCtx<'a> {
    pub fonts: &'a FontSystem,
    pub env: &'a MathEnv,
    /// `fam_fnt`, filled on first use (most formulas use a few families at one or two sizes).
    fam_keys: [[Cell<Option<Option<FontKey>>>; 3]; 16],
    sy: [Cell<Option<SyParams>>; 3],
    ex: [Cell<Option<ExParams>>; 3],
    pub span: SourceSpan,
}

/// A noad's nucleus while it is being converted (TeX overwrites the nucleus field with a
/// sub-box as the construction proceeds).
enum Nuc<'m> {
    Empty,
    Char { c: MathChar, text_char: bool },
    Field(&'m MathField),
    Box(PBox),
}

/// Scripts of the noad being converted (a math ligature can take over the next noad's).
struct Scripts<'m> {
    sup: &'m MathField,
    sub: &'m MathField,
}

enum Elem<'m> {
    Item(&'m MathItem),
    Style(u8),
}

struct WorkNoad {
    ty: u8,
    hlist: Vec<Node>,
    delim: Delimiter,
}

enum Work {
    Noad(WorkNoad),
    Style(u8),
    Node(Node),
}

fn noad_type(kind: &NoadKind) -> u8 {
    match kind {
        NoadKind::Ord => ORD,
        NoadKind::Op(_) => OP,
        NoadKind::Bin => BIN,
        NoadKind::Rel => REL,
        NoadKind::Open => OPEN,
        NoadKind::Close => CLOSE,
        NoadKind::Punct => PUNCT,
        NoadKind::Inner => INNER,
        NoadKind::Radical(_) => RADICAL,
        NoadKind::Fraction(_) => FRACTION,
        NoadKind::Under => UNDER,
        NoadKind::Over => OVER,
        NoadKind::Accent(_) => ACCENT,
        NoadKind::VCenter => VCENTER,
        NoadKind::Left(_) => LEFT,
        // e-TeX: `\middle` is a right noad of subtype middle (pdftex.web §1369).
        NoadKind::Right(_) | NoadKind::Middle(_) => RIGHT,
    }
}

/// `math_glue` (§716): glue in mu converted with math unit `m`.
pub(crate) fn math_glue(g: &GlueSpec, m: Scaled) -> GlueSpec {
    let (mut n, mut f) = x_over_n(m.0, 0o200000).unwrap_or((0, 0));
    if f < 0 {
        n -= 1;
        f += 0o200000;
    }
    let mu_mult = |x: i32| -> Scaled {
        let frac = xn_over_d(x, f, 0o200000).map_or(0, |v| v.0);
        Scaled(nx_plus_y(n, x, frac).unwrap_or(0))
    };
    GlueSpec {
        width: mu_mult(g.width.0),
        stretch: if g.stretch_order == GlueOrder::Normal {
            mu_mult(g.stretch.0)
        } else {
            g.stretch
        },
        stretch_order: g.stretch_order,
        shrink: if g.shrink_order == GlueOrder::Normal {
            mu_mult(g.shrink.0)
        } else {
            g.shrink
        },
        shrink_order: g.shrink_order,
    }
}

/// TeX's multiplication of a dimension by a decimal factor `n + f/65536` (`nx_plus_y(n, x,
/// xn_over_d(x, f, unity))`, §455).
pub(crate) fn mult_dimen(x: Scaled, n: i32, f: i32) -> Scaled {
    let frac = xn_over_d(x.0, f, 0o200000).map_or(0, |v| v.0);
    Scaled(nx_plus_y(n, x.0, frac).unwrap_or(0))
}

/// The skew character LaTeX and plain TeX give a font (`\skewchar`): '177 for the math
/// italic fonts, '60 for the symbol fonts.
fn skew_char(fonts: &FontSystem, key: FontKey) -> i32 {
    let s = fonts.skewchar(key.tfm_id);
    if s >= 0 {
        return s;
    }
    let name = fonts.slot_tfm_name(key.tfm_id);
    if name.starts_with("cmmi") {
        0o177
    } else if name.starts_with("cmsy") || name.starts_with("cmbsy") {
        0o60
    } else {
        -1
    }
}

impl<'a> MathCtx<'a> {
    pub fn new(fonts: &'a FontSystem, env: &'a MathEnv, span: SourceSpan) -> Self {
        Self {
            fonts,
            env,
            fam_keys: Default::default(),
            sy: Default::default(),
            ex: Default::default(),
            span,
        }
    }

    /// The font of family `fam` at size index `size` (`fam_fnt`).
    pub fn fam_font(&self, fam: u8, size: usize) -> Option<FontKey> {
        let cell = self.fam_keys.get(fam as usize)?.get(size)?;
        if let Some(k) = cell.get() {
            return k;
        }
        let slot = self.env.fam_slots[fam as usize][size];
        let key = if slot != 0 {
            Some(self.fonts.slot_font_key(slot))
        } else {
            self.fonts
                .math_family_key(fam, self.env.sizes[size], self.env.ams_cmex)
        };
        let key = key.map(|k| self.fonts.resolve(k));
        cell.set(Some(key));
        key
    }

    /// fam2's parameters at size index `size` (§700).
    pub fn sy(&self, size: usize) -> SyParams {
        if let Some(p) = self.sy[size].get() {
            return p;
        }
        let mut sy = SyParams::default();
        if let Some(k) = self.fam_font(2, size) {
            let t = self.fonts.tfm_for_key(k);
            let p = |i: usize| t.font_dimen(i, k.size_sp);
            sy = SyParams {
                x_height: p(5),
                quad: p(6),
                num1: p(8),
                num2: p(9),
                num3: p(10),
                denom1: p(11),
                denom2: p(12),
                sup1: p(13),
                sup2: p(14),
                sup3: p(15),
                sub1: p(16),
                sub2: p(17),
                sup_drop: p(18),
                sub_drop: p(19),
                delim1: p(20),
                delim2: p(21),
                axis_height: p(22),
            };
        }
        self.sy[size].set(Some(sy));
        sy
    }

    /// fam3's parameters at size index `size` (§701).
    pub fn ex(&self, size: usize) -> ExParams {
        if let Some(p) = self.ex[size].get() {
            return p;
        }
        let mut ex = ExParams::default();
        if let Some(k) = self.fam_font(3, size) {
            let t = self.fonts.tfm_for_key(k);
            let p = |i: usize| t.font_dimen(i, k.size_sp);
            ex = ExParams {
                rule_thickness: p(8),
                big_op_spacing: [p(9), p(10), p(11), p(12), p(13)],
            };
        }
        self.ex[size].set(Some(ex));
        ex
    }

    /// `cur_mu` (§703).
    pub fn mu(&self, style: u8) -> Scaled {
        Scaled(x_over_n(self.sy(size_of(style)).quad.0, 18).map_or(0, |v| v.0))
    }

    /// `fetch` (§722): the font of a math character, if the character exists.
    fn fetch(&self, c: MathChar, size: usize) -> Option<FontKey> {
        let f = self.fam_font(c.fam, size)?;
        self.fonts.tfm_for_key(f).char_exists(c.code).then_some(f)
    }

    fn italic(&self, f: FontKey, code: u8) -> Scaled {
        self.fonts.glyph(f, code).italic
    }

    /// The hlist for a math list in `style` (`mlist_to_hlist`, §726).
    pub fn mlist_to_hlist(&self, mlist: &[MathItem], style: u8, penalties: bool) -> Vec<Node> {
        self.mlist_to_hlist_lead(None, mlist, style, penalties)
    }

    /// `mlist_to_hlist` of `lead` (if any) followed by `mlist`.
    pub fn mlist_to_hlist_lead<'m>(
        &self,
        lead: Option<&'m MathItem>,
        mlist: &'m [MathItem],
        style: u8,
        penalties: bool,
    ) -> Vec<Node> {
        // Choice nodes become a style node followed by the chosen list (§731).
        let mut elems: Vec<Elem<'m>> = Vec::with_capacity(mlist.len() + 1);
        if let Some(l) = lead {
            elems.push(Elem::Item(l));
        }
        let mut s = style;
        flatten(mlist, &mut s, &mut elems);

        let mut work: Vec<Work> = Vec::with_capacity(elems.len() + 4);
        let mut cur_style = style;
        let mut r_type = OP;
        let mut r_idx: Option<usize> = None;
        let (mut max_h, mut max_d) = (Scaled::ZERO, Scaled::ZERO);
        let mut nonscript_pending = false;
        let mut i = 0;
        while i < elems.len() {
            let cancel = std::mem::take(&mut nonscript_pending);
            let item = match elems[i] {
                Elem::Style(st) => {
                    cur_style = st;
                    work.push(Work::Style(st));
                    i += 1;
                    continue;
                }
                Elem::Item(it) => it,
            };
            match item {
                MathItem::Style(st) => {
                    cur_style = style_code(*st);
                    work.push(Work::Style(cur_style));
                }
                MathItem::Choice(_) => {}
                // §732: mu glue is converted; `\nonscript` deletes a following glue or kern
                // in script styles.
                MathItem::Glue { spec, kind } => {
                    if !cancel {
                        match kind {
                            MathGlueKind::Mu => work.push(Work::Node(Node::Glue(math_glue(
                                spec,
                                self.mu(cur_style),
                            )))),
                            MathGlueKind::Normal => work.push(Work::Node(Node::Glue(*spec))),
                            MathGlueKind::NonScript => {
                                nonscript_pending = size_of(cur_style) != 0;
                            }
                        }
                    }
                }
                MathItem::Kern { width, mu } => {
                    if !cancel {
                        let w = if *mu {
                            math_glue(&GlueSpec::fixed(*width), self.mu(cur_style)).width
                        } else {
                            *width
                        };
                        work.push(Work::Node(Node::Kern(w)));
                    }
                }
                MathItem::Penalty(p) => work.push(Work::Node(Node::Penalty(*p))),
                MathItem::Noad(n) => {
                    // §728: a Bin in a non-binary context becomes an Ord; a Bin before
                    // Rel/Close/Punct/Right becomes an Ord too (§729).
                    let mut ty = noad_type(&n.kind);
                    if ty == BIN && matches!(r_type, BIN | OP | REL | OPEN | PUNCT | LEFT) {
                        ty = ORD;
                    }
                    if matches!(ty, REL | CLOSE | PUNCT | RIGHT) && r_type == BIN {
                        if let Some(Work::Noad(r)) = r_idx.and_then(|k| work.get_mut(k)) {
                            r.ty = ORD;
                        }
                    }
                    if ty == LEFT || ty == RIGHT {
                        let delim = match &n.kind {
                            NoadKind::Left(d) | NoadKind::Right(d) | NoadKind::Middle(d) => *d,
                            _ => Delimiter::NULL,
                        };
                        work.push(Work::Noad(WorkNoad {
                            ty,
                            hlist: Vec::new(),
                            delim,
                        }));
                        r_type = ty;
                        r_idx = Some(work.len() - 1);
                        i += 1;
                        continue;
                    }
                    let mut nuc = match &n.nucleus {
                        MathField::Empty => Nuc::Empty,
                        MathField::Char(c) => Nuc::Char {
                            c: *c,
                            text_char: false,
                        },
                        f => Nuc::Field(f),
                    };
                    let mut scripts = Scripts {
                        sup: &n.sup,
                        sub: &n.sub,
                    };
                    let mut delta = Scaled::ZERO;
                    let mut finished: Option<Vec<Node>> = None;
                    let mut ord_kern: Option<Scaled> = None;
                    match &n.kind {
                        NoadKind::Fraction(fr) => {
                            finished = Some(vec![Node::boxed(self.make_fraction(fr, cur_style))]);
                        }
                        NoadKind::Op(limits) => {
                            let (d, v) = self.make_op(&mut nuc, &scripts, *limits, cur_style);
                            delta = d;
                            if let Some(v) = v {
                                finished = Some(vec![Node::boxed(v)]);
                            }
                        }
                        NoadKind::Ord | NoadKind::Bin if ty == ORD => {
                            ord_kern = self.make_ord(&mut nuc, &mut scripts, &elems, &mut i, cur_style);
                        }
                        NoadKind::Radical(d) => self.make_radical(&mut nuc, d, cur_style),
                        NoadKind::Over => self.make_over(&mut nuc, cur_style),
                        NoadKind::Under => self.make_under(&mut nuc, cur_style),
                        NoadKind::Accent(a) => {
                            self.make_math_accent(&mut nuc, &mut scripts, *a, cur_style, n.span)
                        }
                        NoadKind::VCenter => self.make_vcenter(&mut nuc, cur_style),
                        _ => {}
                    }
                    let hlist = match finished {
                        Some(h) => h,
                        None => {
                            // §754–§755.
                            let mut p: Vec<Node> = Vec::with_capacity(3);
                            match nuc {
                                Nuc::Char { c, text_char } => {
                                    if let Some(f) = self.fetch(c, size_of(cur_style)) {
                                        delta = self.italic(f, c.code);
                                        p.push(Node::Char(char_node(self.fonts, f, c.code, n.span)));
                                        if text_char
                                            && self.fonts.tfm_for_key(f).font_dimen(2, f.size_sp)
                                                != Scaled::ZERO
                                        {
                                            delta = Scaled::ZERO;
                                        }
                                        if scripts.sub.is_empty() && delta != Scaled::ZERO {
                                            p.push(Node::Kern(delta));
                                            delta = Scaled::ZERO;
                                        }
                                    }
                                }
                                Nuc::Empty => {}
                                Nuc::Box(b) => p.push(Node::boxed(b)),
                                Nuc::Field(MathField::List(l)) => {
                                    let h = self.mlist_to_hlist(l, cur_style, false);
                                    p.push(Node::boxed(hpack(h)));
                                }
                                Nuc::Field(f) => p.push(Node::boxed(self.field_box(f, cur_style))),
                            }
                            if !scripts.sup.is_empty() || !scripts.sub.is_empty() {
                                self.make_scripts(&mut p, &scripts, delta, cur_style);
                            }
                            p
                        }
                    };
                    // check_dimensions (§727).
                    let (_, h, d) = hlist_dims(&hlist);
                    max_h = max_h.max(h);
                    max_d = max_d.max(d);
                    work.push(Work::Noad(WorkNoad {
                        ty,
                        hlist,
                        delim: Delimiter::NULL,
                    }));
                    r_type = ty;
                    r_idx = Some(work.len() - 1);
                    if let Some(k) = ord_kern {
                        work.push(Work::Node(Node::Kern(k)));
                    }
                }
            }
            i += 1;
        }
        // §729 after the loop.
        if r_type == BIN {
            if let Some(Work::Noad(r)) = r_idx.and_then(|k| work.get_mut(k)) {
                r.ty = ORD;
            }
        }
        self.second_pass(work, style, penalties, max_h, max_d)
    }

    /// §760–§767.
    fn second_pass(
        &self,
        mut work: Vec<Work>,
        style: u8,
        penalties: bool,
        max_h: Scaled,
        max_d: Scaled,
    ) -> Vec<Node> {
        let mut out: Vec<Node> = Vec::with_capacity(work.len() * 2);
        let mut r_type: Option<u8> = None;
        let mut cur_style = style;
        for idx in 0..work.len() {
            let (t, pen, hlist) = match &mut work[idx] {
                Work::Style(s) => {
                    cur_style = *s;
                    continue;
                }
                Work::Node(n) => {
                    out.push(std::mem::replace(n, Node::Penalty(0)));
                    continue;
                }
                Work::Noad(w) => {
                    let (t, pen) = match w.ty {
                        OP | OPEN | CLOSE | PUNCT | INNER => (w.ty, INF_PENALTY),
                        BIN => (BIN, self.env.bin_op_penalty),
                        REL => (REL, self.env.rel_penalty),
                        LEFT | RIGHT => {
                            // pdfTeX's make_left_right resets the style (pdftex.web §938).
                            cur_style = style;
                            let b = self.make_left_right(&w.delim, style, max_h, max_d);
                            w.hlist = vec![Node::boxed(b)];
                            (if w.ty == LEFT { OPEN } else { CLOSE }, INF_PENALTY)
                        }
                        _ => (ORD, INF_PENALTY),
                    };
                    (t, pen, std::mem::take(&mut w.hlist))
                }
            };
            // §766.
            if let Some(r) = r_type {
                let code = MATH_SPACING[(r as usize) * 8 + t as usize];
                let x = match code {
                    b'1' if cur_style < SCRIPT => Some(&self.env.thin_mu_skip),
                    b'2' => Some(&self.env.thin_mu_skip),
                    b'3' if cur_style < SCRIPT => Some(&self.env.med_mu_skip),
                    b'4' if cur_style < SCRIPT => Some(&self.env.thick_mu_skip),
                    _ => None,
                };
                if let Some(g) = x {
                    out.push(Node::Glue(math_glue(g, self.mu(cur_style))));
                }
            }
            out.extend(hlist);
            // §767.
            if penalties && pen < INF_PENALTY {
                if let Some(next) = work.get(idx + 1) {
                    let blocked = match next {
                        Work::Node(Node::Penalty(_)) => true,
                        Work::Noad(w) => w.ty == REL,
                        _ => false,
                    };
                    if !blocked {
                        out.push(Node::Penalty(pen));
                    }
                }
            }
            r_type = Some(t);
        }
        out
    }

    /// `clean_box` (§720–§721) for a noad field.
    fn clean_box(&self, field: &MathField, style: u8, span: SourceSpan) -> PBox {
        let mut x = match field {
            MathField::Empty => return PBox::empty(),
            MathField::Char(c) => {
                let mut l = Vec::with_capacity(2);
                if let Some(f) = self.fetch(*c, size_of(style)) {
                    l.push(Node::Char(char_node(self.fonts, f, c.code, span)));
                    let it = self.italic(f, c.code);
                    if it != Scaled::ZERO {
                        l.push(Node::Kern(it));
                    }
                }
                hpack(l)
            }
            MathField::List(l) => return self.clean_list(l, style),
            other => return self.field_box(other, style),
        };
        simplify_trivial_box(&mut x);
        x
    }

    /// `clean_box` of a `sub_mlist` field.
    pub(crate) fn clean_list(&self, l: &[MathItem], style: u8) -> PBox {
        let mut q = self.mlist_to_hlist(l, style, false);
        if q.len() == 1 {
            if let Node::Box(b) = &q[0] {
                if b.shift == Scaled::ZERO {
                    let Some(Node::Box(b)) = q.pop() else { unreachable!() };
                    return *b;
                }
            }
        }
        let mut x = hpack(q);
        simplify_trivial_box(&mut x);
        x
    }

    /// `clean_box` for a nucleus under construction.
    fn clean_nuc(&self, nuc: &Nuc<'_>, style: u8, span: SourceSpan) -> PBox {
        match nuc {
            Nuc::Empty => PBox::empty(),
            Nuc::Char { c, .. } => self.clean_box(&MathField::Char(*c), style, span),
            Nuc::Field(f) => self.clean_box(f, style, span),
            Nuc::Box(b) => {
                if b.shift == Scaled::ZERO {
                    b.clone()
                } else {
                    hpack(vec![Node::boxed(b.clone())])
                }
            }
        }
    }

    /// Boxes for the fields the built-in LaTeX layer adds (text, phantoms, `\big`, arrays).
    pub(crate) fn field_box(&self, field: &MathField, style: u8) -> PBox {
        match field {
            MathField::Empty => PBox::empty(),
            MathField::Char(_) | MathField::List(_) => self.clean_box(field, style, self.span),
            MathField::Text(t) => super::text::text_box(self, t, style),
            MathField::Phantom(p) => self.phantom_box(p, style),
            MathField::Big(b) => self.big_box(b),
            MathField::Array(a) => super::arrays::array_box(self, a, style),
            MathField::Root(r) => self.root_box(&r.0, &r.1, style),
            MathField::Brace(b) => self.brace_box(b.0, &b.1),
            MathField::Dots(diagonal) => self.dots_box(*diagonal, style),
            MathField::Strut {
                width,
                height,
                depth,
            } => PBox {
                width: *width,
                height: *height,
                depth: *depth,
                ..PBox::default()
            },
        }
    }

    /// latex.ltx `\r@@t`: `\setbox\z@\hbox{$#1\sqrtsign{#2}$}`, then
    /// `\mkern5mu\raise.6\dimen@\copy\rootbox\mkern-10mu\box\z@` with `\dimen@` the box's
    /// height minus depth and `\rootbox` the index in scriptscript style.
    fn root_box(&self, index: &[MathItem], radical: &[MathItem], style: u8) -> PBox {
        let style = style & !1;
        let z = hpack(self.mlist_to_hlist(radical, style, false));
        let mut root = hpack(self.mlist_to_hlist(index, SCRIPT_SCRIPT, false));
        let dimen = z.height - z.depth;
        root.shift = -mult_dimen(dimen, 0, 39322);
        let mu = self.mu(style);
        let k = |n: i32| Node::Kern(math_glue(&GlueSpec::fixed(Scaled(n << 16)), mu).width);
        hpack(vec![k(5), Node::boxed(root), k(-10), Node::boxed(z)])
    }

    /// latex.ltx `\overbrace` / `\underbrace`: the list in display style over (under) a brace
    /// built by `\downbracefill` (`\upbracefill`) from cmex's brace pieces and rules, 3pt apart.
    fn brace_box(&self, over: bool, list: &[MathItem]) -> PBox {
        let content = hpack(self.mlist_to_hlist(list, DISPLAY, false));
        let Some(f) = self.fam_font(3, 0) else { return content };
        let piece = |c: u8| char_box(self.fonts, f, c, self.span);
        // \braceld "7A, \bracerd "7B, \bracelu "7C, \braceru "7D.
        let order: [u8; 4] = if over {
            [0x7A, 0x7D, 0x7C, 0x7B]
        } else {
            [0x7C, 0x7B, 0x7A, 0x7D]
        };
        let pieces: Vec<PBox> = order.iter().map(|&c| piece(c)).collect();
        let pieces_w: Scaled = pieces.iter().fold(Scaled::ZERO, |a, p| a + p.width);
        let width = content.width.max(pieces_w);
        let rule_h = piece(0x7A).height;
        let fill = width - pieces_w;
        let left_fill = Scaled(half(fill.0));
        let mut it = pieces.into_iter();
        let mut row = Vec::with_capacity(6);
        let rule = |w: Scaled| Node::Rule {
            width: w,
            height: rule_h,
            depth: Scaled::ZERO,
        };
        if let (Some(a), Some(b), Some(c), Some(d)) = (it.next(), it.next(), it.next(), it.next()) {
            row.push(Node::boxed(a));
            row.push(rule(left_fill));
            row.push(Node::boxed(b));
            row.push(Node::boxed(c));
            row.push(rule(fill - left_fill));
            row.push(Node::boxed(d));
        }
        let brace = hpack(row);
        let content = rebox(self.fonts, content, width);
        let three = Scaled::from_pt_int(3);
        if over {
            vpack(vec![
                Node::Kern(three),
                Node::boxed(brace),
                Node::Kern(three),
                Node::boxed(content),
            ])
        } else {
            let ch = content.height;
            let mut v = vpack(vec![
                Node::boxed(content),
                Node::Kern(three),
                Node::boxed(brace),
                Node::Kern(three),
            ]);
            // `\vtop`: the reference point is that of the first box.
            let total = v.height + v.depth;
            v.height = ch;
            v.depth = total - ch;
            v
        }
    }

    /// fontmath.ltx `\vdots` (`\vbox{\baselineskip4\p@ \lineskiplimit\z@
    /// \kern6\p@\hbox{.}\hbox{.}\hbox{.}}`) and `\ddots` (three periods raised 7pt, 4pt, 1pt
    /// with `\mkern1mu`/`\mkern2mu` between).
    fn dots_box(&self, diagonal: bool, style: u8) -> PBox {
        let Some(f) = self.fam_font(0, 0) else { return PBox::empty() };
        let dot = || char_box(self.fonts, f, b'.', self.span);
        let pt = Scaled::from_pt_int;
        if !diagonal {
            let d = dot();
            let gap = Node::Kern(pt(4) - d.height);
            return vpack(vec![
                Node::Kern(pt(6)),
                Node::boxed(dot()),
                gap.clone(),
                Node::boxed(dot()),
                gap,
                Node::boxed(d),
            ]);
        }
        let mu = self.mu(style);
        let k = |n: i32| Node::Kern(math_glue(&GlueSpec::fixed(Scaled(n << 16)), mu).width);
        let mut top = vpack(vec![Node::Kern(pt(7)), Node::boxed(dot())]);
        top.shift = -pt(7);
        let mut mid = dot();
        mid.shift = -pt(4);
        let mut low = dot();
        low.shift = -pt(1);
        hpack(vec![
            k(1),
            Node::boxed(top),
            k(2),
            Node::boxed(mid),
            k(2),
            Node::boxed(low),
            k(1),
        ])
    }

    /// latex.ltx `\mathph@nt` / `\finph@nt` and `\mathsm@sh` / `\finsm@sh`.
    fn phantom_box(&self, p: &MathPhantom, style: u8) -> PBox {
        // `\mathpalette` passes an uncramped style.
        let h = self.mlist_to_hlist(&p.list, style & !1, false);
        let mut b = hpack(h);
        if p.visible {
            if !p.keep_height {
                b.height = Scaled::ZERO;
                b.depth = Scaled::ZERO;
            }
            if !p.keep_width {
                b.width = Scaled::ZERO;
            }
            b
        } else {
            PBox {
                width: if p.keep_width { b.width } else { Scaled::ZERO },
                height: if p.keep_height { b.height } else { Scaled::ZERO },
                depth: if p.keep_height { b.depth } else { Scaled::ZERO },
                ..PBox::default()
            }
        }
    }

    /// amsmath `\bBigg@` (`\hbox{$\left<d>\vcenter to<f>\big@size{}\right.$}` with
    /// `\nulldelimiterspace` 0) or the kernel's `\big` (`\vbox to 8.5pt{}`), in text style.
    fn big_box(&self, b: &BigDelimiter) -> PBox {
        let axis = self.sy(0).axis_height;
        let (h, d) = if b.ams_factor_permille > 0 {
            // \big@size = 1.2\ht\Mathstrutbox@ + 1.2\dp\Mathstrutbox@, the box being `(` of
            // the text font of `(`'s family.
            let (ht, dp) = match self.fam_font(0, 0) {
                Some(f) => {
                    let g = self.fonts.glyph(f, b'(');
                    (g.height, g.depth)
                }
                None => (Scaled::ZERO, Scaled::ZERO),
            };
            let big_size = mult_dimen(ht, 1, 13107) + mult_dimen(dp, 1, 13107);
            let n = (b.ams_factor_permille / 1000) as i32;
            let f = ((b.ams_factor_permille % 1000) as i64 * 65536 / 1000) as i32;
            let total = mult_dimen(big_size, n, f);
            // \vcenter (§736).
            let height = axis + Scaled(half(total.0));
            (height, total - height)
        } else {
            (b.kernel_height, Scaled::ZERO)
        };
        let max_h = h.max(Scaled::ZERO);
        let max_d = d.max(Scaled::ZERO);
        let left = if b.delim.is_null() {
            // `\nulldelimiterspace` is zero inside `\big`.
            PBox::empty()
        } else {
            self.make_left_right(&b.delim, TEXT, max_h, max_d)
        };
        let strut = PBox {
            vertical: true,
            height: h,
            depth: d,
            ..PBox::default()
        };
        // The inner noad's box: delimiter, the empty box, and `\right.` (width 0).
        let inner = hpack(vec![Node::boxed(left), Node::boxed(strut)]);
        hpack(vec![Node::boxed(inner)])
    }

    /// `make_left_right` (§762, pdfTeX's version §938).
    fn make_left_right(&self, d: &Delimiter, style: u8, max_h: Scaled, max_d: Scaled) -> PBox {
        let size = size_of(style);
        let mut delta2 = max_d + self.sy(size).axis_height;
        let mut delta1 = max_h + max_d - delta2;
        if delta2 > delta1 {
            delta1 = delta2;
        }
        let mut delta = Scaled((delta1.0 / 500).saturating_mul(self.env.delimiter_factor));
        delta2 = delta1 + delta1 - self.env.delimiter_shortfall;
        if delta < delta2 {
            delta = delta2;
        }
        self.var_delimiter(d, size, delta)
    }

    /// `var_delimiter` (§706–§714).
    pub(crate) fn var_delimiter(&self, d: &Delimiter, s: usize, v: Scaled) -> PBox {
        let mut best: Option<(FontKey, u8, bool)> = None; // font, char, extensible
        let mut w = Scaled::ZERO;
        'search: for (z, x) in [(d.small.fam, d.small.code), (d.large.fam, d.large.code)] {
            if z == 0 && x == 0 {
                continue;
            }
            // §707: sizes s, s-1, ..., text size.
            for size in (0..=s).rev() {
                let Some(g) = self.fam_font(z, size) else { continue };
                let tfm = self.fonts.tfm_for_key(g);
                if x < tfm.bc || x > tfm.ec {
                    continue;
                }
                let mut y = x;
                let mut steps = 0;
                // §708.
                loop {
                    if !tfm.char_exists(y) {
                        break;
                    }
                    if tfm.extensible_recipe(y).is_some() {
                        best = Some((g, y, true));
                        break 'search;
                    }
                    let gm = tfm.glyph_metrics(y, g.size_sp);
                    let u = gm.height + gm.depth;
                    if u > w {
                        best = Some((g, y, false));
                        w = u;
                        if u >= v {
                            break 'search;
                        }
                    }
                    match tfm.next_larger(y) {
                        Some(n) if steps < 256 => {
                            y = n;
                            steps += 1;
                        }
                        _ => break,
                    }
                }
            }
        }
        let mut b = match best {
            Some((f, c, true)) => self.extensible(f, c, v),
            Some((f, c, false)) => char_box(self.fonts, f, c, self.span),
            None => PBox {
                width: self.env.null_delimiter_space,
                ..PBox::default()
            },
        };
        b.shift = Scaled(half((b.height - b.depth).0)) - self.sy(s).axis_height;
        b
    }

    /// §713–§714: an extensible delimiter built from its recipe.
    fn extensible(&self, f: FontKey, c: u8, v: Scaled) -> PBox {
        let tfm = self.fonts.tfm_for_key(f);
        let Some(r) = tfm.extensible_recipe(c) else {
            return char_box(self.fonts, f, c, self.span);
        };
        let hd = |ch: u8| {
            let g = tfm.glyph_metrics(ch, f.size_sp);
            g.height + g.depth
        };
        let rep = tfm.glyph_metrics(r.rep, f.size_sp);
        let u = rep.height + rep.depth;
        let mut w = Scaled::ZERO;
        for piece in [r.bot, r.mid, r.top].into_iter().flatten() {
            w += hd(piece);
        }
        let mut n = 0;
        if u > Scaled::ZERO {
            while w < v {
                w += u;
                n += 1;
                if r.mid.is_some() {
                    w += u;
                }
                if n > 10_000 {
                    break;
                }
            }
        }
        // Stacked bottom-up (`stack_into_box` puts each piece on top), so the list is
        // top piece first.
        let mut pieces: Vec<u8> = Vec::with_capacity(2 * n + 3);
        if let Some(c) = r.bot {
            pieces.push(c);
        }
        pieces.extend(std::iter::repeat(r.rep).take(n));
        if let Some(c) = r.mid {
            pieces.push(c);
            pieces.extend(std::iter::repeat(r.rep).take(n));
        }
        if let Some(c) = r.top {
            pieces.push(c);
        }
        pieces.reverse();
        let mut list = Vec::with_capacity(pieces.len());
        for &p in &pieces {
            list.push(Node::boxed(char_box(self.fonts, f, p, self.span)));
        }
        let height = match list.first() {
            Some(Node::Box(b)) => b.height,
            _ => Scaled::ZERO,
        };
        PBox {
            vertical: true,
            width: rep.width + rep.italic,
            height,
            depth: w - height,
            list,
            ..PBox::default()
        }
    }

    /// `make_op` (§749–§751): returns the italic correction to offset the superscript by, and
    /// the finished box when limits are set above and below.
    fn make_op(
        &self,
        nuc: &mut Nuc<'_>,
        scripts: &Scripts<'_>,
        limits: Limits,
        cur_style: u8,
    ) -> (Scaled, Option<PBox>) {
        let limits = match limits {
            Limits::Normal => cur_style < TEXT,
            Limits::Limits => true,
            Limits::NoLimits => false,
        };
        let size = size_of(cur_style);
        let mut delta = Scaled::ZERO;
        if let Nuc::Char { c, .. } = *nuc {
            let mut c = c;
            if let Some(f) = self.fetch(c, size) {
                let tfm = self.fonts.tfm_for_key(f);
                if cur_style < TEXT {
                    if let Some(n) = tfm.next_larger(c.code) {
                        if tfm.char_exists(n) {
                            c.code = n;
                        }
                    }
                }
                delta = self.italic(f, c.code);
                let mut x = self.clean_box(&MathField::Char(c), cur_style, self.span);
                if !scripts.sub.is_empty() && !limits {
                    x.width -= delta;
                }
                x.shift = Scaled(half((x.height - x.depth).0)) - self.sy(size).axis_height;
                *nuc = Nuc::Box(x);
            } else {
                *nuc = Nuc::Empty;
            }
        }
        if !limits {
            return (delta, None);
        }
        // §750.
        let x = self.clean_box(scripts.sup, sup_style(cur_style), self.span);
        let y = self.clean_nuc(nuc, cur_style, self.span);
        let z = self.clean_box(scripts.sub, sub_style(cur_style), self.span);
        let width = y.width.max(x.width).max(z.width);
        let mut x = rebox(self.fonts, x, width);
        let y = rebox(self.fonts, y, width);
        let mut z = rebox(self.fonts, z, width);
        x.shift = Scaled(half(delta.0));
        z.shift = -x.shift;
        let mut v = PBox {
            vertical: true,
            width,
            height: y.height,
            depth: y.depth,
            ..PBox::default()
        };
        let bos = self.ex(size).big_op_spacing;
        let mut list = Vec::with_capacity(7);
        // §751.
        if !scripts.sup.is_empty() {
            let mut shift_up = bos[2] - x.depth;
            if shift_up < bos[0] {
                shift_up = bos[0];
            }
            v.height += bos[4] + x.height + x.depth + shift_up;
            list.push(Node::Kern(bos[4]));
            list.push(Node::boxed(x));
            list.push(Node::Kern(shift_up));
        }
        list.push(Node::boxed(y));
        if !scripts.sub.is_empty() {
            let mut shift_down = bos[3] - z.height;
            if shift_down < bos[1] {
                shift_down = bos[1];
            }
            v.depth += bos[4] + z.height + z.depth + shift_down;
            list.push(Node::Kern(shift_down));
            list.push(Node::boxed(z));
            list.push(Node::Kern(bos[4]));
        }
        v.list = list;
        (delta, Some(v))
    }

    /// `make_ord` (§752–§753): math ligatures and kerns between adjacent characters of one
    /// family. Returns a kern to put after the noad.
    fn make_ord<'m>(
        &self,
        nuc: &mut Nuc<'m>,
        scripts: &mut Scripts<'m>,
        elems: &[Elem<'m>],
        i: &mut usize,
        cur_style: u8,
    ) -> Option<Scaled> {
        loop {
            if !scripts.sub.is_empty() || !scripts.sup.is_empty() {
                return None;
            }
            let Nuc::Char { c, text_char } = nuc else { return None };
            let Some(Elem::Item(MathItem::Noad(p))) = elems.get(*i + 1) else {
                return None;
            };
            if !matches!(
                p.kind,
                NoadKind::Ord
                    | NoadKind::Op(_)
                    | NoadKind::Bin
                    | NoadKind::Rel
                    | NoadKind::Open
                    | NoadKind::Close
                    | NoadKind::Punct
            ) {
                return None;
            }
            let MathField::Char(pc) = p.nucleus else { return None };
            if pc.fam != c.fam {
                return None;
            }
            *text_char = true;
            let Some(f) = self.fetch(*c, size_of(cur_style)) else { return None };
            match self
                .fonts
                .tfm_for_key(f)
                .lig_kern(c.code, pc.code, f.size_sp)
            {
                Some(ResolvedLigKern::Kern(k)) => return Some(k),
                Some(ResolvedLigKern::Ligature {
                    result_char,
                    keep_left: false,
                    keep_right: false,
                }) => {
                    // `=:`: the two noads become one (§753, `othercases`).
                    c.code = result_char;
                    *text_char = false;
                    scripts.sup = &p.sup;
                    scripts.sub = &p.sub;
                    *i += 1;
                }
                _ => return None,
            }
        }
    }

    /// `make_scripts` (§756–§759).
    fn make_scripts(&self, p: &mut Vec<Node>, scripts: &Scripts<'_>, delta: Scaled, cur_style: u8) {
        let size = size_of(cur_style);
        let sy = &self.sy(size);
        let (mut shift_up, mut shift_down) = match p.first() {
            Some(Node::Char(_)) => (Scaled::ZERO, Scaled::ZERO),
            _ => {
                let (_, h, d) = hlist_dims(p);
                let t = if cur_style < SCRIPT { 1 } else { 2 };
                (h - self.sy(t).sup_drop, d + self.sy(t).sub_drop)
            }
        };
        let xh = sy.x_height.0.abs();
        let x = if scripts.sup.is_empty() {
            // §757.
            let mut x = self.clean_box(scripts.sub, sub_style(cur_style), self.span);
            x.width += self.env.script_space;
            if shift_down < sy.sub1 {
                shift_down = sy.sub1;
            }
            let clr = x.height - Scaled((xh * 4) / 5);
            if shift_down < clr {
                shift_down = clr;
            }
            x.shift = shift_down;
            x
        } else {
            // §758.
            let mut x = self.clean_box(scripts.sup, sup_style(cur_style), self.span);
            x.width += self.env.script_space;
            let clr = if cur_style % 2 == 1 {
                sy.sup3
            } else if cur_style < TEXT {
                sy.sup1
            } else {
                sy.sup2
            };
            if shift_up < clr {
                shift_up = clr;
            }
            let clr = x.depth + Scaled(xh / 4);
            if shift_up < clr {
                shift_up = clr;
            }
            if scripts.sub.is_empty() {
                x.shift = -shift_up;
                x
            } else {
                // §759.
                let mut y = self.clean_box(scripts.sub, sub_style(cur_style), self.span);
                y.width += self.env.script_space;
                if shift_down < sy.sub2 {
                    shift_down = sy.sub2;
                }
                let drt = self.ex(size).rule_thickness;
                let clr = Scaled(4 * drt.0) - ((shift_up - x.depth) - (y.height - shift_down));
                if clr > Scaled::ZERO {
                    shift_down += clr;
                    let clr = Scaled((xh * 4) / 5) - (shift_up - x.depth);
                    if clr > Scaled::ZERO {
                        shift_up += clr;
                        shift_down -= clr;
                    }
                }
                x.shift = delta;
                let k = (shift_up - x.depth) - (y.height - shift_down);
                let mut v = vpack(vec![Node::boxed(x), Node::Kern(k), Node::boxed(y)]);
                v.shift = shift_down;
                v
            }
        };
        p.push(Node::boxed(x));
    }

    /// `make_fraction` (§743–§748).
    fn make_fraction(&self, q: &Fraction, cur_style: u8) -> PBox {
        let size = size_of(cur_style);
        let sy = &self.sy(size);
        let thickness = q.thickness.unwrap_or(self.ex(size).rule_thickness);
        // §744.
        let mut x = self.clean_list(&q.num, num_style(cur_style));
        let mut z = self.clean_list(&q.den, denom_style(cur_style));
        if x.width < z.width {
            x = rebox(self.fonts, x, z.width);
        } else {
            z = rebox(self.fonts, z, x.width);
        }
        let (mut shift_up, mut shift_down) = if cur_style < TEXT {
            (sy.num1, sy.denom1)
        } else {
            (
                if thickness != Scaled::ZERO { sy.num2 } else { sy.num3 },
                sy.denom2,
            )
        };
        let axis = sy.axis_height;
        let mut delta = Scaled::ZERO;
        if thickness == Scaled::ZERO {
            // §745.
            let drt = self.ex(size).rule_thickness;
            let clr = if cur_style < TEXT {
                Scaled(7 * drt.0)
            } else {
                Scaled(3 * drt.0)
            };
            let d = Scaled(half((clr - ((shift_up - x.depth) - (z.height - shift_down))).0));
            if d > Scaled::ZERO {
                shift_up += d;
                shift_down += d;
            }
        } else {
            // §746.
            let clr = if cur_style < TEXT {
                Scaled(3 * thickness.0)
            } else {
                thickness
            };
            delta = Scaled(half(thickness.0));
            let delta1 = clr - ((shift_up - x.depth) - (axis + delta));
            let delta2 = clr - ((axis - delta) - (z.height - shift_down));
            if delta1 > Scaled::ZERO {
                shift_up += delta1;
            }
            if delta2 > Scaled::ZERO {
                shift_down += delta2;
            }
        }
        // §747.
        let mut v = PBox {
            vertical: true,
            width: x.width,
            height: shift_up + x.height,
            depth: z.depth + shift_down,
            ..PBox::default()
        };
        let mut list = Vec::with_capacity(5);
        let x_depth = x.depth;
        let z_height = z.height;
        list.push(Node::boxed(x));
        if thickness == Scaled::ZERO {
            list.push(Node::Kern((shift_up - x_depth) - (z_height - shift_down)));
        } else {
            list.push(Node::Kern((shift_up - x_depth) - (axis + delta)));
            list.push(Node::Rule {
                width: RUNNING,
                height: thickness,
                depth: Scaled::ZERO,
            });
            list.push(Node::Kern((axis - delta) - (z_height - shift_down)));
        }
        list.push(Node::boxed(z));
        v.list = list;
        // §748.
        let dl = if cur_style < TEXT { sy.delim1 } else { sy.delim2 };
        let l = self.var_delimiter(&q.left, size, dl);
        let r = self.var_delimiter(&q.right, size, dl);
        hpack(vec![Node::boxed(l), Node::boxed(v), Node::boxed(r)])
    }

    /// `overbar` (§705).
    fn overbar(b: PBox, k: Scaled, t: Scaled) -> PBox {
        vpack(vec![
            Node::Kern(t),
            Node::Rule {
                width: RUNNING,
                height: t,
                depth: Scaled::ZERO,
            },
            Node::Kern(k),
            Node::boxed(b),
        ])
    }

    /// `make_over` (§734).
    fn make_over(&self, nuc: &mut Nuc<'_>, cur_style: u8) {
        let drt = self.ex(size_of(cur_style)).rule_thickness;
        let x = self.clean_nuc(nuc, cramped(cur_style), self.span);
        *nuc = Nuc::Box(Self::overbar(x, Scaled(3 * drt.0), drt));
    }

    /// `make_under` (§735).
    fn make_under(&self, nuc: &mut Nuc<'_>, cur_style: u8) {
        let drt = self.ex(size_of(cur_style)).rule_thickness;
        let x = self.clean_nuc(nuc, cur_style, self.span);
        let xh = x.height;
        let mut y = vpack(vec![
            Node::boxed(x),
            Node::Kern(Scaled(3 * drt.0)),
            Node::Rule {
                width: RUNNING,
                height: drt,
                depth: Scaled::ZERO,
            },
        ]);
        let delta = y.height + y.depth + drt;
        y.height = xh;
        y.depth = delta - y.height;
        *nuc = Nuc::Box(y);
    }

    /// `make_vcenter` (§736).
    fn make_vcenter(&self, nuc: &mut Nuc<'_>, cur_style: u8) {
        let mut v = self.clean_nuc(nuc, cur_style, self.span);
        let delta = v.height + v.depth;
        v.height = self.sy(size_of(cur_style)).axis_height + Scaled(half(delta.0));
        v.depth = delta - v.height;
        *nuc = Nuc::Box(v);
    }

    /// `make_radical` (§737).
    fn make_radical(&self, nuc: &mut Nuc<'_>, d: &Delimiter, cur_style: u8) {
        let size = size_of(cur_style);
        let drt = self.ex(size).rule_thickness;
        let x = self.clean_nuc(nuc, cramped(cur_style), self.span);
        let mut clr = if cur_style < TEXT {
            drt + Scaled(self.sy(size).x_height.0.abs() / 4)
        } else {
            drt + Scaled(drt.0.abs() / 4)
        };
        let mut y = self.var_delimiter(d, size, x.height + x.depth + clr + drt);
        let delta = y.depth - (x.height + x.depth + clr);
        if delta > Scaled::ZERO {
            clr += Scaled(half(delta.0));
        }
        y.shift = -(x.height + clr);
        let yh = y.height;
        let bar = Self::overbar(x, clr, yh);
        *nuc = Nuc::Box(hpack(vec![Node::boxed(y), Node::boxed(bar)]));
    }

    /// `make_math_accent` (§738–§742).
    fn make_math_accent<'m>(
        &self,
        nuc: &mut Nuc<'m>,
        scripts: &mut Scripts<'m>,
        accent: MathChar,
        cur_style: u8,
        span: SourceSpan,
    ) {
        let size = size_of(cur_style);
        let Some(f) = self.fetch(accent, size) else { return };
        let tfm = self.fonts.tfm_for_key(f);
        let mut c = accent.code;
        // §741: the skew.
        let mut s = Scaled::ZERO;
        if let Nuc::Char { c: nc, .. } = nuc {
            if let Some(nf) = self.fetch(*nc, size) {
                let sk = skew_char(self.fonts, nf);
                if (0..=255).contains(&sk) {
                    if let Some(ResolvedLigKern::Kern(k)) =
                        self.fonts.tfm_for_key(nf).lig_kern(nc.code, sk as u8, nf.size_sp)
                    {
                        s = k;
                    }
                }
            }
        }
        let mut x = self.clean_nuc(nuc, cramped(cur_style), span);
        let w = x.width;
        let mut h = x.height;
        // §740.
        let mut steps = 0;
        while let Some(y) = tfm.next_larger(c) {
            if !tfm.char_exists(y) || steps > 255 {
                break;
            }
            if tfm.glyph_metrics(y, f.size_sp).width > w {
                break;
            }
            c = y;
            steps += 1;
        }
        let xh = tfm.x_height(f.size_sp);
        let mut delta = if h < xh { h } else { xh };
        if (!scripts.sup.is_empty() || !scripts.sub.is_empty()) && matches!(nuc, Nuc::Char { .. }) {
            // §742: the scripts go on the nucleus inside the accent.
            if let Nuc::Char { c: nc, .. } = nuc {
                let inner = vec![MathItem::Noad(Noad {
                    kind: NoadKind::Ord,
                    nucleus: MathField::Char(*nc),
                    sup: scripts.sup.clone(),
                    sub: scripts.sub.clone(),
                    span,
                })];
                scripts.sup = &EMPTY_FIELD;
                scripts.sub = &EMPTY_FIELD;
                x = self.clean_list(&inner, cur_style);
                delta = delta + x.height - h;
                h = x.height;
            }
        }
        let mut y = char_box(self.fonts, f, c, span);
        y.shift = s + Scaled(half((w - y.width).0));
        y.width = Scaled::ZERO;
        let xw = x.width;
        let mut v = vpack(vec![Node::boxed(y), Node::Kern(-delta), Node::boxed(x)]);
        v.width = xw;
        if v.height < h {
            // §739.
            v.list.insert(0, Node::Kern(h - v.height));
            v.height = h;
        }
        *nuc = Nuc::Box(v);
    }
}

/// §721: drop an italic-correction kern after a single character.
fn simplify_trivial_box(x: &mut PBox) {
    if x.list.len() == 2 && matches!(x.list[0], Node::Char(_)) && matches!(x.list[1], Node::Kern(_)) {
        x.list.pop();
    }
}

fn flatten<'m>(items: &'m [MathItem], cur: &mut u8, out: &mut Vec<Elem<'m>>) {
    for it in items {
        match it {
            MathItem::Style(s) => {
                *cur = style_code(*s);
                out.push(Elem::Item(it));
            }
            MathItem::Choice(c) => {
                out.push(Elem::Style(*cur));
                let idx = (*cur / 2) as usize;
                flatten(&c[idx.min(3)], cur, out);
            }
            _ => out.push(Elem::Item(it)),
        }
    }
}

#[allow(dead_code)]
fn _assert_char_node_size(c: CharNode) -> CharNode {
    c
}
