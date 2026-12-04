//! TeX's scanning routines for numbers, dimensions and glue (tex.web §402–§463), internal
//! quantities (§409–§430), `\the` (§464–§465), register arithmetic (§1236–§1240) and e-TeX
//! expressions (`\numexpr` & co., etex.ch "Declare procedures needed for expressions").
//!
//! The code follows tex.web closely; section numbers are cited in the comments. Arithmetic
//! is integer-only and uses the exact routines of `ferritex_core::scaled`.

use super::*;
use ferritex_core::eqtb::{reg_slot, MAX_REG_NUM};
use ferritex_core::scaled as arith;
use ferritex_core::scaled::{INFINITY, MAX_DIMEN, UNITY};

/// `cur_val_level` (§410): the type of an internal quantity.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Level {
    Int = 0,
    Dimen = 1,
    Glue = 2,
    Mu = 3,
    Ident = 4,
    Tok = 5,
}

/// `cur_val` together with `cur_val_level`.
#[derive(Clone, Debug)]
pub(crate) enum Val {
    Int(i32),
    Dimen(i32),
    Glue(GlueSpec),
    Mu(GlueSpec),
    Ident(Token),
    Toks(Option<Arc<Vec<Token>>>),
}

impl Val {
    #[inline]
    pub(crate) fn level(&self) -> Level {
        match self {
            Val::Int(_) => Level::Int,
            Val::Dimen(_) => Level::Dimen,
            Val::Glue(_) => Level::Glue,
            Val::Mu(_) => Level::Mu,
            Val::Ident(_) => Level::Ident,
            Val::Toks(_) => Level::Tok,
        }
    }

    /// The integer or dimension value (the width of glue).
    #[inline]
    pub(crate) fn scalar(&self) -> i32 {
        match self {
            Val::Int(v) | Val::Dimen(v) => *v,
            Val::Glue(g) | Val::Mu(g) => g.width.0,
            _ => 0,
        }
    }
}

#[inline]
pub(crate) fn is_spacer(t: &Token) -> bool {
    matches!(t.kind, TokenKind::Char { cat: CatCode::Space, .. })
}

/// The character of an `other_char` token (category 12), as TeX's `cur_tok=other_token+c` tests.
#[inline]
fn other_char(t: &Token) -> Option<char> {
    match t.kind {
        TokenKind::Char { ch, cat: CatCode::Other } => Some(ch),
        _ => None,
    }
}

#[inline]
fn order_from(o: u8) -> GlueOrder {
    match o {
        0 => GlueOrder::Normal,
        1 => GlueOrder::Fil,
        2 => GlueOrder::Fill,
        _ => GlueOrder::Filll,
    }
}

/// §431: negate all three glue components.
#[inline]
pub(crate) fn negate_glue(mut g: GlueSpec) -> GlueSpec {
    g.width = Scaled(g.width.0.wrapping_neg());
    g.stretch = Scaled(g.stretch.0.wrapping_neg());
    g.shrink = Scaled(g.shrink.0.wrapping_neg());
    g
}

/// e-TeX `normalize_glue`: an order is meaningless for a zero component.
#[inline]
fn normalize_glue(mut g: GlueSpec) -> GlueSpec {
    if g.stretch.0 == 0 {
        g.stretch_order = GlueOrder::Normal;
    }
    if g.shrink.0 == 0 {
        g.shrink_order = GlueOrder::Normal;
    }
    g
}

/// §1239: the sum of two glue specifications (`\advance` of glue).
pub(crate) fn add_glue(q: GlueSpec, r: GlueSpec) -> GlueSpec {
    let mut q = q;
    q.width = Scaled(q.width.0.wrapping_add(r.width.0));
    if q.stretch.0 == 0 {
        q.stretch_order = GlueOrder::Normal;
    }
    if q.stretch_order == r.stretch_order {
        q.stretch = Scaled(q.stretch.0.wrapping_add(r.stretch.0));
    } else if q.stretch_order < r.stretch_order && r.stretch.0 != 0 {
        q.stretch = r.stretch;
        q.stretch_order = r.stretch_order;
    }
    if q.shrink.0 == 0 {
        q.shrink_order = GlueOrder::Normal;
    }
    if q.shrink_order == r.shrink_order {
        q.shrink = Scaled(q.shrink.0.wrapping_add(r.shrink.0));
    } else if q.shrink_order < r.shrink_order && r.shrink.0 != 0 {
        q.shrink = r.shrink;
        q.shrink_order = r.shrink_order;
    }
    q
}

/// §177–§178 `print_spec`: `1.0pt plus 2.0fil minus 3.0pt` (unit `pt` or `mu`).
pub(crate) fn print_spec(out: &mut String, g: &GlueSpec, unit: &str) {
    arith::print_scaled(out, g.width.0);
    out.push_str(unit);
    let glue = |out: &mut String, d: i32, order: GlueOrder| {
        arith::print_scaled(out, d);
        match order {
            GlueOrder::Normal => out.push_str(unit),
            GlueOrder::Fil => out.push_str("fil"),
            GlueOrder::Fill => out.push_str("fill"),
            GlueOrder::Filll => out.push_str("filll"),
        }
    };
    if g.stretch.0 != 0 {
        out.push_str(" plus ");
        glue(out, g.stretch.0, g.stretch_order);
    }
    if g.shrink.0 != 0 {
        out.push_str(" minus ");
        glue(out, g.shrink.0, g.shrink_order);
    }
}

/// Splits a dimension written as a string (`parse_dimen_from_str`) into its sign, integer
/// part and fraction digits: `[signs]digits[(.|,)digits]`. Also returns the index after them.
fn parse_decimal(s: &[u8]) -> (bool, i32, [u8; 17], usize, usize) {
    let mut i = 0;
    let mut negative = false;
    while i < s.len() && matches!(s[i], b'+' | b'-' | b' ') {
        if s[i] == b'-' {
            negative = !negative;
        }
        i += 1;
    }
    let mut ip: i64 = 0;
    while i < s.len() && s[i].is_ascii_digit() {
        ip = (ip * 10 + (s[i] - b'0') as i64).min(INFINITY as i64);
        i += 1;
    }
    let mut digs = [0u8; 17];
    let mut k = 0;
    if i < s.len() && matches!(s[i], b'.' | b',') {
        i += 1;
        while i < s.len() && s[i].is_ascii_digit() {
            if k < 17 {
                digs[k] = s[i] - b'0';
                k += 1;
            }
            i += 1;
        }
    }
    (negative, ip as i32, digs, k, i)
}

impl<'a> TexVm<'a> {
    /// `back_input` (§325).
    #[inline]
    pub(crate) fn back_input(&mut self, t: Token) {
        self.push_frame(InputFrame::Backed { tok: t, done: false });
    }

    #[inline]
    fn is_relax_token(&self, t: &Token) -> bool {
        match t.kind {
            TokenKind::ControlSeq(id) => {
                matches!(self.eqtb.cs(id), CsBinding::Primitive(p) if p == PrimId::Relax as u16)
            }
            _ => false,
        }
    }

    /// §406: get the next non-blank non-call token.
    pub(crate) fn get_x_non_blank(&mut self) -> Option<Token> {
        loop {
            let t = self.next_expanded_token()?;
            if !is_spacer(&t) {
                return Some(t);
            }
        }
    }

    /// §404: get the next non-blank non-relax non-call token.
    pub(crate) fn get_x_non_blank_non_relax(&mut self) -> Option<Token> {
        loop {
            let t = self.next_expanded_token()?;
            if !is_spacer(&t) && !self.is_relax_token(&t) {
                return Some(t);
            }
        }
    }

    /// §441: get the next non-blank non-sign token; returns it and whether an odd number of
    /// minus signs preceded it.
    fn get_x_non_blank_non_sign(&mut self) -> (Option<Token>, bool) {
        let mut negative = false;
        loop {
            let t = self.get_x_non_blank();
            match t.as_ref().and_then(other_char) {
                Some('-') => negative = !negative,
                Some('+') => {}
                _ => return (t, negative),
            }
        }
    }

    /// §443: scan an optional space.
    #[inline]
    fn scan_optional_space(&mut self) {
        if let Some(t) = self.next_expanded_token() {
            if !is_spacer(&t) {
                self.back_input(t);
            }
        }
    }

    /// §405: scan an optional equals sign.
    pub(crate) fn scan_optional_equals(&mut self) {
        if let Some(t) = self.get_x_non_blank() {
            if other_char(&t) != Some('=') {
                self.back_input(t);
            }
        }
    }

    /// §407 `scan_keyword`: matches `kw` (lower case) letter by letter, case-insensitively,
    /// against character tokens (any category), skipping blanks before the first letter.
    /// On failure the tokens read are put back (leading blanks are lost, as in TeX).
    pub(crate) fn scan_keyword(&mut self, kw: &[u8]) -> bool {
        let mut matched: [Option<Token>; 8] = [None; 8];
        let mut n = 0usize;
        while n < kw.len() {
            let Some(t) = self.next_expanded_token() else {
                self.back_list(&matched[..n]);
                return false;
            };
            if let TokenKind::Char { ch, cat } = t.kind {
                let c = kw[n];
                let hit = ch == c as char || ch == c.to_ascii_uppercase() as char;
                if hit && cat != CatCode::Active {
                    if n < matched.len() {
                        matched[n] = Some(t);
                    }
                    n += 1;
                    continue;
                }
            }
            if !is_spacer(&t) || n > 0 {
                self.back_input(t);
                self.back_list(&matched[..n]);
                return false;
            }
        }
        true
    }

    fn back_list(&mut self, toks: &[Option<Token>]) {
        if !toks.is_empty() {
            self.push_tokens(toks.iter().flatten().copied().collect());
        }
    }

    fn missing_number(&mut self, span: SourceSpan) {
        self.report(Severity::Error, span, "Missing number, treated as zero");
    }

    /// §408 `mu_error`.
    fn mu_error(&mut self, span: SourceSpan) {
        self.report(Severity::Error, span, "Incompatible glue units");
    }

    /// `scan_int` (§440).
    pub(crate) fn scan_int(&mut self) -> i32 {
        self.scan_int_ext().0
    }

    /// `scan_int`, also returning the span of the number and the radix used (§444) — and the
    /// token that ended a numeric constant, which `scan_dimen` inspects for a decimal point.
    fn scan_int_ext(&mut self) -> (i32, SourceSpan, u32, Option<Token>) {
        let (tok, negative) = self.get_x_non_blank_non_sign();
        let Some(tok) = tok else {
            self.missing_number(SourceSpan::default());
            return (0, SourceSpan::default(), 0, None);
        };
        let span = tok.span;
        let (mut val, radix, last) = if other_char(&tok) == Some('`') {
            (self.scan_alpha_constant(span), 0, None)
        } else if let Some(v) = self.scan_something_internal(tok, Level::Int, false) {
            (v.scalar(), 0, None)
        } else {
            self.scan_numeric_constant(tok)
        };
        if negative {
            val = val.wrapping_neg();
        }
        (val, span, radix, last)
    }

    /// §442: scan an alphabetic character code (after a backquote).
    fn scan_alpha_constant(&mut self, span: SourceSpan) -> i32 {
        let Some(t) = self.next_raw_token() else {
            return 0;
        };
        let v = match t.kind {
            TokenKind::Char { ch, .. } => ch as i32,
            TokenKind::ControlSeq(id) => {
                if let Some(ac) = self.interner.resolve_active_char(id) {
                    ac as i32
                } else {
                    let name = self.interner.resolve(id);
                    let mut chars = name.chars();
                    match (chars.next(), chars.next()) {
                        (Some(c), None) => c as i32,
                        _ => 256,
                    }
                }
            }
            TokenKind::ParamSlot(_) => b'#' as i32,
        };
        if v > 255 && !matches!(t.kind, TokenKind::Char { .. }) {
            self.report(Severity::Error, span, "Improper alphabetic constant");
            self.back_input(t);
            return b'0' as i32;
        }
        self.scan_optional_space();
        v
    }

    /// §444–§446: scan a numeric constant starting with `tok` (which is not internal).
    /// Returns the value, the radix and the token that ended the number (already put back,
    /// unless it was a space).
    fn scan_numeric_constant(&mut self, tok: Token) -> (i32, u32, Option<Token>) {
        let mut radix: u32 = 10;
        let mut m: i32 = 214748364;
        let mut cur = Some(tok);
        match other_char(&tok) {
            Some('\'') => {
                radix = 8;
                m = 0o2000000000;
                cur = self.next_expanded_token();
            }
            Some('"') => {
                radix = 16;
                m = 0o1000000000;
                cur = self.next_expanded_token();
            }
            _ => {}
        }
        let mut vacuous = true;
        let mut val: i32 = 0;
        let mut ok_so_far = true;
        // §445: accumulate the constant until `cur_tok` is not a suitable digit
        while let Some(t) = cur {
            let d = match t.kind {
                TokenKind::Char { ch, cat: CatCode::Other } if ch.is_ascii_digit() => {
                    let d = ch as u32 - '0' as u32;
                    if d >= radix {
                        break;
                    }
                    d
                }
                TokenKind::Char { ch: ch @ 'A'..='F', cat: CatCode::Other | CatCode::Letter }
                    if radix == 16 =>
                {
                    ch as u32 - 'A' as u32 + 10
                }
                _ => break,
            };
            vacuous = false;
            if val >= m && (val > m || d > 7 || radix != 10) {
                if ok_so_far {
                    self.report(Severity::Error, t.span, "Number too big");
                    val = INFINITY;
                    ok_so_far = false;
                }
            } else {
                val = val * radix as i32 + d as i32;
            }
            cur = self.next_expanded_token();
        }
        if vacuous {
            // §446
            self.missing_number(cur.map_or(tok.span, |t| t.span));
            if let Some(t) = cur {
                self.back_input(t);
            }
        } else if let Some(t) = cur {
            if !is_spacer(&t) {
                self.back_input(t);
            }
        }
        (val, radix, cur)
    }

    /// `scan_register_num` (e-TeX): a register number `0..=32767`.
    pub(crate) fn scan_register_num(&mut self) -> usize {
        let (v, span, ..) = self.scan_int_ext();
        if v < 0 || v as usize > MAX_REG_NUM {
            self.report(Severity::Error, span, format!("Bad register code ({v})"));
            0
        } else {
            v as usize
        }
    }

    /// `scan_char_num` (§434).
    pub(crate) fn scan_char_num(&mut self) -> usize {
        let (v, span, ..) = self.scan_int_ext();
        if !(0..=255).contains(&v) {
            self.report(Severity::Error, span, format!("Bad character code ({v})"));
            0
        } else {
            v as usize
        }
    }

    /// `scan_four_bit_int` (§436).
    pub(crate) fn scan_four_bit_int(&mut self) -> usize {
        let (v, span, ..) = self.scan_int_ext();
        if !(0..=15).contains(&v) {
            self.report(Severity::Error, span, format!("Bad number ({v})"));
            0
        } else {
            v as usize
        }
    }

    /// `scan_fifteen_bit_int` (§436).
    pub(crate) fn scan_fifteen_bit_int(&mut self) -> i32 {
        let (v, span, ..) = self.scan_int_ext();
        if !(0..=0o77777).contains(&v) {
            self.report(Severity::Error, span, format!("Bad mathchar ({v})"));
            0
        } else {
            v
        }
    }

    /// A control sequence that `\the` turns into the font identifier of font `slot`.
    fn font_ident_token(&mut self, slot: u16, span: SourceSpan) -> Token {
        // The identifier the font was declared with (§1257 font_id_text), when it still
        // names this font; else an internal name.
        if let Some(name) = self.fonts.id_text(slot) {
            let id = self.interner.intern(name);
            if self.eqtb.cs(id) == CsBinding::FontDef(slot) {
                return Token::new(TokenKind::ControlSeq(id), span);
            }
        }
        let fid = self.interner.intern(&format!("__fontslot_{slot}"));
        self.eqtb.set_cs(fid, CsBinding::FontDef(slot), true);
        Token::new(TokenKind::ControlSeq(fid), span)
    }

    pub(crate) fn current_input_line(&self) -> i32 {
        self.input_stack
            .iter()
            .rev()
            .find_map(|f| match f {
                InputFrame::Source { line, .. } => Some(*line as i32),
                _ => None,
            })
            .unwrap_or(1)
    }

    /// §415: a token list or font identifier where a number was expected.
    fn not_a_number(&mut self, tok: Token) -> Val {
        self.missing_number(tok.span);
        self.back_input(tok);
        Val::Dimen(0)
    }

    /// The internal quantity designated by `tok` (`scan_something_internal`, §413, before the
    /// coercions of §429), reading any further tokens it needs (register numbers, fonts, ...).
    /// `None` if `tok` is not an internal quantity (`cur_cmd` outside
    /// `min_internal..max_internal`); then nothing has been consumed.
    fn fetch_internal(&mut self, tok: Token, level: Level) -> Option<Val> {
        let TokenKind::ControlSeq(id) = tok.kind else {
            return None;
        };
        let v = match self.eqtb.cs(id) {
            CsBinding::CountDef(i) => Val::Int(self.eqtb.count(i as usize)),
            CsBinding::DimenDef(i) => Val::Dimen(self.eqtb.dimen(i as usize).0),
            CsBinding::SkipDef(i) => Val::Glue(self.eqtb.skip(i as usize)),
            CsBinding::MuskipDef(i) => Val::Mu(self.eqtb.muskip(i as usize)),
            CsBinding::CharDef(v) | CsBinding::MathCharDef(v) => Val::Int(v as i32),
            CsBinding::ToksDef(i) => {
                if level != Level::Tok {
                    return Some(self.not_a_number(tok));
                }
                Val::Toks(self.eqtb.toks(i as usize).cloned())
            }
            CsBinding::FontDef(_) => {
                if level != Level::Tok {
                    return Some(self.not_a_number(tok));
                }
                Val::Ident(tok)
            }
            CsBinding::Primitive(p) => {
                let prim = PrimId::from_u16(p)?;
                match prim {
                    // §427: fetch a register
                    PrimId::Count => {
                        let n = self.scan_register_num();
                        Val::Int(self.eqtb.count(reg_slot(n)))
                    }
                    PrimId::Dimen => {
                        let n = self.scan_register_num();
                        Val::Dimen(self.eqtb.dimen(reg_slot(n)).0)
                    }
                    PrimId::Skip => {
                        let n = self.scan_register_num();
                        Val::Glue(self.eqtb.skip(reg_slot(n)))
                    }
                    PrimId::Muskip => {
                        let n = self.scan_register_num();
                        Val::Mu(self.eqtb.muskip(reg_slot(n)))
                    }
                    PrimId::Toks => {
                        if level != Level::Tok {
                            return Some(self.not_a_number(tok));
                        }
                        let n = self.scan_register_num();
                        Val::Toks(self.eqtb.toks(reg_slot(n)).cloned())
                    }
                    // §414: fetch a character code from some table
                    PrimId::Catcode
                    | PrimId::Mathcode
                    | PrimId::Delcode
                    | PrimId::Sfcode
                    | PrimId::Lccode
                    | PrimId::Uccode => {
                        let c = self.scan_char_num();
                        Val::Int(self.read_code_table_val(prim, c))
                    }
                    // pdfTeX last_items (§1584 ff.); Ferritex creates no raw PDF objects.
                    PrimId::PdfLastItem => match prim_name(p).unwrap_or("") {
                        "pdfrandomseed" => Val::Int(self.rng_seed()),
                        "parshapelength" => {
                            let _ = self.scan_int();
                            Val::Int(0)
                        }
                        "parshapeindent" | "parshapedimen" => {
                            let _ = self.scan_int();
                            Val::Dimen(0)
                        }
                        _ => Val::Int(0),
                    },
                    PrimId::PdfFontCharInt => {
                        let _ = self.read_font_ident();
                        let _ = self.scan_char_num();
                        Val::Int(0)
                    }
                    PrimId::LpCode | PrimId::RpCode | PrimId::EfCode => {
                        let _fk = self.read_font_ident();
                        let c = self.scan_char_num();
                        let tbl = match prim {
                            PrimId::LpCode => MicrotypeTable::LpCode,
                            PrimId::RpCode => MicrotypeTable::RpCode,
                            _ => MicrotypeTable::EfCode,
                        };
                        Val::Int(self.eqtb.microtype_code(tbl, c))
                    }
                    // §415: font identifiers
                    PrimId::Font | PrimId::NullFont => {
                        if level != Level::Tok {
                            return Some(self.not_a_number(tok));
                        }
                        if prim == PrimId::NullFont {
                            Val::Ident(tok)
                        } else {
                            let slot = self.eqtb.font().tfm_id;
                            Val::Ident(self.font_ident_token(slot, tok.span))
                        }
                    }
                    PrimId::TextFont | PrimId::ScriptFont | PrimId::ScriptScriptFont => {
                        if level != Level::Tok {
                            return Some(self.not_a_number(tok));
                        }
                        let tier = match prim {
                            PrimId::ScriptFont => 1,
                            PrimId::ScriptScriptFont => 2,
                            _ => 0,
                        };
                        let fam = self.scan_four_bit_int();
                        let slot = self.eqtb.math_fam_font(tier, fam);
                        Val::Ident(self.font_ident_token(slot, tok.span))
                    }
                    // §425: fetch a font dimension
                    PrimId::FontDimen => {
                        let n = self.scan_int();
                        let fk = self.read_font_ident();
                        let d = match self.fonts.read_font_dimen(fk.tfm_id, n.max(0) as usize) {
                            Ok(d) => d,
                            Err(k) => {
                                self.font_dimen_error(fk, k, tok.span);
                                Scaled::ZERO
                            }
                        };
                        Val::Dimen(d.0)
                    }
                    // §426: fetch a font integer
                    PrimId::HyphenChar => {
                        let fk = self.read_font_ident();
                        Val::Int(self.fonts.hyphenchar(fk.tfm_id))
                    }
                    PrimId::SkewChar => {
                        let fk = self.read_font_ident();
                        Val::Int(self.fonts.skewchar(fk.tfm_id))
                    }
                    // §420: fetch a box dimension
                    PrimId::Wd | PrimId::Ht | PrimId::Dp => {
                        let n = self.scan_register_num();
                        let d = self.eqtb.box_reg(n).map_or(Scaled::ZERO, |b| match prim {
                            PrimId::Wd => b.width,
                            PrimId::Ht => b.height,
                            _ => b.depth,
                        });
                        Val::Dimen(d.0)
                    }
                    // §424 and e-TeX: fetch an item in the current node, if appropriate
                    PrimId::InputLineNo => Val::Int(self.current_input_line()),
                    PrimId::CurrentGroupLevel => Val::Int(self.eqtb.group_level() as i32),
                    PrimId::CurrentGroupType => {
                        Val::Int(if self.eqtb.group_level() == 0 { 0 } else { 1 })
                    }
                    PrimId::CurrentIfLevel => Val::Int(self.if_level),
                    PrimId::CurrentIfType | PrimId::CurrentIfBranch | PrimId::PdfElapsedTime => {
                        Val::Int(0)
                    }
                    PrimId::ParShape => Val::Int(0),
                    PrimId::FontCharWd
                    | PrimId::FontCharHt
                    | PrimId::FontCharDp
                    | PrimId::FontCharIc => {
                        let fk = self.read_font_ident();
                        let c = self.scan_char_num();
                        let gm = self.fonts.glyph(fk, c as u8);
                        let d = match prim {
                            PrimId::FontCharWd => gm.width,
                            PrimId::FontCharHt => gm.height,
                            PrimId::FontCharDp => gm.depth,
                            _ => gm.italic,
                        };
                        Val::Dimen(d.0)
                    }
                    PrimId::GlueStretch | PrimId::GlueShrink => {
                        let g = self.scan_glue(Level::Glue);
                        let d = if prim == PrimId::GlueStretch { g.stretch } else { g.shrink };
                        Val::Dimen(d.0)
                    }
                    PrimId::GlueStretchOrder | PrimId::GlueShrinkOrder => {
                        let g = self.scan_glue(Level::Glue);
                        let o = if prim == PrimId::GlueStretchOrder {
                            g.stretch_order
                        } else {
                            g.shrink_order
                        };
                        Val::Int(o as i32)
                    }
                    PrimId::MuToGlue => Val::Glue(self.scan_glue(Level::Mu)),
                    PrimId::GlueToMu => Val::Mu(self.scan_glue(Level::Glue)),
                    PrimId::NumExpr => self.scan_expr(Level::Int),
                    PrimId::DimExpr => self.scan_expr(Level::Dimen),
                    PrimId::GlueExpr => self.scan_expr(Level::Glue),
                    PrimId::MuExpr => self.scan_expr(Level::Mu),
                    _ => return None,
                }
            }
            _ => return None,
        };
        Some(v)
    }

    /// `scan_something_internal` (§413): fetches the internal quantity `tok` (or returns
    /// `None` if it is none), converts it down to `level` (§429) and negates it (§430).
    pub(crate) fn scan_something_internal(
        &mut self,
        tok: Token,
        level: Level,
        negative: bool,
    ) -> Option<Val> {
        let mut v = self.fetch_internal(tok, level)?;
        // §429: convert `cur_val` to a lower level
        while v.level() > level {
            v = match v {
                Val::Mu(g) => {
                    self.mu_error(tok.span);
                    Val::Glue(g)
                }
                Val::Glue(g) => Val::Dimen(g.width.0),
                Val::Dimen(d) => Val::Int(d),
                other => break_level(other),
            };
        }
        // §430: negate if `negative`
        if negative {
            v = match v {
                Val::Int(x) => Val::Int(x.wrapping_neg()),
                Val::Dimen(x) => Val::Dimen(x.wrapping_neg()),
                Val::Glue(g) => Val::Glue(negate_glue(g)),
                Val::Mu(g) => Val::Mu(negate_glue(g)),
                other => other,
            };
        }
        Some(v)
    }

    /// `scan_dimen` (§448) with `shortcut` as `Some(cur_val)`; returns the value in sp (or in
    /// mu units if `mu`) and, if `inf`, the order of infinity (`cur_order`).
    pub(crate) fn scan_dimen(
        &mut self,
        mu: bool,
        inf: bool,
        shortcut: Option<i32>,
    ) -> (i32, GlueOrder) {
        let mut f: i32 = 0;
        let mut arith_error = false;
        let mut order: u8 = 0;
        let mut negative = false;
        let mut span = SourceSpan::default();
        let mut cur_val: i32;
        'attach_sign: {
            if let Some(v) = shortcut {
                cur_val = v;
            } else {
                let (tok, neg) = self.get_x_non_blank_non_sign();
                negative = neg;
                let Some(tok) = tok else {
                    self.missing_number(span);
                    return (0, GlueOrder::Normal);
                };
                span = tok.span;
                // §449: fetch an internal dimension and goto attach_sign,
                // or fetch an internal integer
                if mu {
                    if let Some(v) = self.scan_something_internal(tok, Level::Mu, false) {
                        // §451: coerce glue to a dimension
                        cur_val = v.scalar();
                        match v.level() {
                            Level::Mu => break 'attach_sign,
                            Level::Int => {}
                            _ => self.mu_error(span),
                        }
                    } else {
                        cur_val = self.scan_int_or_fraction(tok, &mut f);
                    }
                } else if let Some(v) = self.scan_something_internal(tok, Level::Dimen, false) {
                    cur_val = v.scalar();
                    if v.level() == Level::Dimen {
                        break 'attach_sign;
                    }
                } else {
                    cur_val = self.scan_int_or_fraction(tok, &mut f);
                }
            }
            if cur_val < 0 {
                // in this case f = 0
                negative = !negative;
                cur_val = cur_val.wrapping_neg();
            }
            // §453: scan units and set cur_val to x*(cur_val+f/2^16)
            'attach_fraction: {
                if inf && self.scan_keyword(b"fil") {
                    // §454: scan for fil units
                    order = 1;
                    while self.scan_keyword(b"l") {
                        if order == 3 {
                            self.report(
                                Severity::Error,
                                span,
                                "Illegal unit of measure (replaced by filll)",
                            );
                        } else {
                            order += 1;
                        }
                    }
                    break 'attach_fraction;
                }
                // §455: scan for units that are internal dimensions
                let save_cur_val = cur_val;
                let tok = self.get_x_non_blank();
                let mut v = None;
                if let Some(t) = tok {
                    let internal = if mu {
                        self.scan_something_internal(t, Level::Mu, false).map(|x| {
                            (x.level() == Level::Mu, x.scalar())
                        })
                    } else {
                        self.scan_something_internal(t, Level::Dimen, false)
                            .map(|x| (true, x.scalar()))
                    };
                    match internal {
                        Some((ok, x)) => {
                            if !ok {
                                self.mu_error(t.span);
                            }
                            v = Some(x);
                        }
                        None => self.back_input(t),
                    }
                }
                if v.is_none() && !mu {
                    let font = self.eqtb.font();
                    if self.scan_keyword(b"em") {
                        v = Some(self.fonts.em_quad(font).0); // §558: quad(cur_font)
                        self.scan_optional_space();
                    } else if self.scan_keyword(b"ex") {
                        v = Some(self.fonts.ex_height(font).0); // §559: x_height(cur_font)
                        self.scan_optional_space();
                    } else if self.scan_keyword(b"px") {
                        v = Some(self.eqtb.dimen(DimenReg::PDF_PX_DIMEN).0); // pdfTeX
                        self.scan_optional_space();
                    }
                }
                if let Some(v) = v {
                    // found:
                    let frac = arith::xn_over_d(v, f, 0o200000);
                    let r = frac.and_then(|(y, _)| arith::nx_plus_y(save_cur_val, v, y));
                    match r {
                        Some(x) => cur_val = x,
                        None => arith_error = true,
                    }
                    break 'attach_sign;
                }
                if mu {
                    // §456: scan for mu units
                    if !self.scan_keyword(b"mu") {
                        self.report(Severity::Error, span, "Illegal unit of measure (mu inserted)");
                    }
                    break 'attach_fraction;
                }
                if self.scan_keyword(b"true") {
                    // §457: adjust for the magnification ratio
                    let mut mag = self.eqtb.count(CountReg::MAG);
                    if mag <= 0 || mag > 32768 {
                        self.report(
                            Severity::Error,
                            span,
                            format!("Illegal magnification has been changed to 1000 ({mag})"),
                        );
                        self.eqtb.set_count(CountReg::MAG, 1000, true);
                        mag = 1000;
                    }
                    if mag != 1000 {
                        match arith::xn_over_d(cur_val, 1000, mag) {
                            Some((q, rem)) => {
                                cur_val = q;
                                f = ((1000 * f as i64 + 0o200000 * rem as i64) / mag as i64) as i32;
                                cur_val += f / 0o200000;
                                f %= 0o200000;
                            }
                            None => arith_error = true,
                        }
                    }
                }
                if self.scan_keyword(b"pt") {
                    break 'attach_fraction;
                }
                // §458: scan for all other units
                const UNITS: [&[u8]; 7] = [b"in", b"pc", b"cm", b"mm", b"bp", b"dd", b"cc"];
                let mut ratio = None;
                for u in UNITS {
                    if self.scan_keyword(u) {
                        ratio = arith::unit_ratio(u);
                        break;
                    }
                }
                match ratio {
                    Some((num, denom)) => match arith::convert_units(cur_val, f, num, denom) {
                        Some((v, nf)) => {
                            cur_val = v;
                            f = nf;
                        }
                        None => arith_error = true,
                    },
                    None => {
                        if self.scan_keyword(b"sp") {
                            // goto done
                            self.scan_optional_space();
                            break 'attach_sign;
                        }
                        // §459: complain about unknown unit
                        self.report(Severity::Error, span, "Illegal unit of measure (pt inserted)");
                    }
                }
            }
            // attach_fraction:
            if !arith_error {
                match arith::attach_fraction(cur_val, f) {
                    Some(x) => cur_val = x,
                    None => arith_error = true,
                }
            }
            // done:
            self.scan_optional_space();
        }
        // attach_sign:
        if arith_error || cur_val.unsigned_abs() >= 0o10000000000 {
            // §460: report that this dimension is out of range
            self.report(Severity::Error, span, "Dimension too large");
            cur_val = MAX_DIMEN;
        }
        if negative {
            cur_val = cur_val.wrapping_neg();
        }
        (cur_val, order_from(order))
    }

    /// The non-internal part of §448: puts `tok` back and scans an integer, then a decimal
    /// fraction (§452) into `f` if the integer was decimal and followed by `.` or `,`.
    fn scan_int_or_fraction(&mut self, tok: Token, f: &mut i32) -> i32 {
        let is_point = matches!(other_char(&tok), Some('.' | ','));
        self.back_input(tok);
        let (cur_val, radix, last) = if is_point {
            (0, 10, Some(tok))
        } else {
            let (v, _, radix, last) = self.scan_int_ext();
            (v, radix, last)
        };
        if radix == 10 && last.as_ref().is_some_and(|t| matches!(other_char(t), Some('.' | ','))) {
            // §452: scan decimal fraction; the point is re-read first
            let _ = self.next_raw_token();
            let mut digs = [0u8; 17];
            let mut k = 0usize;
            loop {
                let Some(t) = self.next_expanded_token() else {
                    break;
                };
                match t.kind {
                    TokenKind::Char { ch, cat: CatCode::Other } if ch.is_ascii_digit() => {
                        if k < 17 {
                            digs[k] = ch as u8 - b'0';
                            k += 1;
                        }
                    }
                    _ => {
                        if !is_spacer(&t) {
                            self.back_input(t);
                        }
                        break;
                    }
                }
            }
            *f = arith::round_decimals(&digs[..k]);
        }
        cur_val
    }

    /// `scan_normal_dimen`.
    #[inline]
    pub(crate) fn scan_normal_dimen(&mut self) -> Scaled {
        Scaled(self.scan_dimen(false, false, None).0)
    }

    /// `scan_glue` (§461) for `level` `Glue` or `Mu`.
    pub(crate) fn scan_glue(&mut self, level: Level) -> GlueSpec {
        let mu = level == Level::Mu;
        let (tok, negative) = self.get_x_non_blank_non_sign();
        let Some(tok) = tok else {
            self.missing_number(SourceSpan::default());
            return GlueSpec::ZERO;
        };
        let width = match self.scan_something_internal(tok, level, negative) {
            Some(v) => match v {
                Val::Glue(g) | Val::Mu(g) => {
                    if v.level() != level {
                        self.mu_error(tok.span);
                    }
                    return g;
                }
                Val::Int(x) => self.scan_dimen(mu, false, Some(x)).0,
                Val::Dimen(x) => {
                    if mu {
                        self.mu_error(tok.span);
                    }
                    x
                }
                _ => 0,
            },
            None => {
                self.back_input(tok);
                let w = self.scan_dimen(mu, false, None).0;
                if negative {
                    w.wrapping_neg()
                } else {
                    w
                }
            }
        };
        // §462: create a new glue specification whose width is cur_val; scan for its stretch
        // and shrink components
        let mut g = GlueSpec::fixed(Scaled(width));
        if self.scan_keyword(b"plus") {
            let (s, o) = self.scan_dimen(mu, true, None);
            g.stretch = Scaled(s);
            g.stretch_order = o;
        }
        if self.scan_keyword(b"minus") {
            let (s, o) = self.scan_dimen(mu, true, None);
            g.shrink = Scaled(s);
            g.shrink_order = o;
        }
        g
    }

    /// `scan_expr_body` counted against the expansion depth, as pdfTeX §1782 does: nested
    /// `\numexpr\numexpr...` recurse through `scan_int`, not through `expand`.
    pub(crate) fn scan_expr(&mut self, level: Level) -> Val {
        if !self.enter_expansion() {
            return match level {
                Level::Int => Val::Int(0),
                Level::Dimen => Val::Dimen(0),
                Level::Glue => Val::Glue(GlueSpec::ZERO),
                _ => Val::Mu(GlueSpec::ZERO),
            };
        }
        let v = self.scan_expr_body(level);
        self.leave_expansion();
        v
    }

    /// e-TeX `scan_expr`: evaluates an expression of type `level` (`\numexpr`, `\dimexpr`,
    /// `\glueexpr`, `\muexpr`) up to an optional `\relax`. Integers and dimensions are kept
    /// in the `width` field of a `GlueSpec`.
    fn scan_expr_body(&mut self, level: Level) -> Val {
        const NONE: u8 = 0; // `(` seen, or `( <expr> )` seen
        const ADD: u8 = 1;
        const SUB: u8 = 2;
        const MULT: u8 = 3;
        const DIV: u8 = 4;
        const SCALE: u8 = 5; // <term> * <factor> / seen
        struct Frame {
            l: Level,
            s: u8,
            r: u8,
            e: GlueSpec,
            t: GlueSpec,
            n: i32,
        }
        let mut stack: Vec<Frame> = Vec::new();
        let mut l = level;
        let mut b = false; // arithmetic overflow so far
        let mut span = SourceSpan::default();
        let mut r;
        let mut e;
        let mut s;
        let mut t;
        let mut n;
        let mut f;
        let mut o;
        'restart: loop {
            r = NONE;
            e = GlueSpec::ZERO;
            s = NONE;
            t = GlueSpec::ZERO;
            n = 0i32;
            'cont: loop {
                let ftype = if s == NONE { l } else { Level::Int };
                // scan a factor f of type ftype or start a subexpression
                let tok = self.get_x_non_blank();
                if let Some(tk) = tok {
                    span = tk.span;
                    if other_char(&tk) == Some('(') {
                        // push the expression stack and goto restart
                        stack.push(Frame { l, s, r, e, t, n });
                        l = ftype;
                        continue 'restart;
                    }
                    self.back_input(tk);
                }
                f = match ftype {
                    Level::Int => GlueSpec::fixed(Scaled(self.scan_int())),
                    Level::Dimen => GlueSpec::fixed(self.scan_normal_dimen()),
                    Level::Glue => self.scan_glue(Level::Glue),
                    _ => self.scan_glue(Level::Mu),
                };
                'found: loop {
                    // scan the next operator and set o
                    let tok = self.get_x_non_blank();
                    o = match tok.as_ref().and_then(other_char) {
                        Some('+') => ADD,
                        Some('-') => SUB,
                        Some('*') => MULT,
                        Some('/') => DIV,
                        _ => {
                            if let Some(tk) = tok {
                                if stack.is_empty() {
                                    if !self.is_relax_token(&tk) {
                                        self.back_input(tk);
                                    }
                                } else if other_char(&tk) != Some(')') {
                                    self.report(
                                        Severity::Error,
                                        tk.span,
                                        "Missing ) inserted for expression",
                                    );
                                    self.back_input(tk);
                                }
                            }
                            NONE
                        }
                    };
                    let mut arith_error = b;
                    // make sure that f is in the proper range
                    if l == Level::Int || s > SUB {
                        if f.width.0 == i32::MIN {
                            arith_error = true;
                            f.width = Scaled::ZERO;
                        }
                    } else if l == Level::Dimen {
                        if f.width.0.unsigned_abs() > MAX_DIMEN as u32 {
                            arith_error = true;
                            f.width = Scaled::ZERO;
                        }
                    } else if f.width.0.unsigned_abs() > MAX_DIMEN as u32
                        || f.stretch.0.unsigned_abs() > MAX_DIMEN as u32
                        || f.shrink.0.unsigned_abs() > MAX_DIMEN as u32
                    {
                        arith_error = true;
                        f = GlueSpec::ZERO;
                    }
                    // cases for evaluation of the current term
                    let mut num = |x: Option<i32>| match x {
                        Some(v) => v,
                        None => {
                            arith_error = true;
                            0
                        }
                    };
                    match s {
                        NONE => {
                            t = if l >= Level::Glue && o != NONE { normalize_glue(f) } else { f };
                        }
                        MULT => {
                            if o == DIV {
                                n = f.width.0;
                                o = SCALE;
                            } else if l == Level::Int {
                                t.width.0 = num(arith::mult_integers(t.width.0, f.width.0));
                            } else if l == Level::Dimen {
                                t.width.0 = num(arith::nx_plus_y(t.width.0, f.width.0, 0));
                            } else {
                                t.width.0 = num(arith::nx_plus_y(t.width.0, f.width.0, 0));
                                t.stretch.0 = num(arith::nx_plus_y(t.stretch.0, f.width.0, 0));
                                t.shrink.0 = num(arith::nx_plus_y(t.shrink.0, f.width.0, 0));
                            }
                        }
                        DIV => {
                            t.width.0 = num(arith::quotient(t.width.0, f.width.0));
                            if l >= Level::Glue {
                                t.stretch.0 = num(arith::quotient(t.stretch.0, f.width.0));
                                t.shrink.0 = num(arith::quotient(t.shrink.0, f.width.0));
                            }
                        }
                        _ => {
                            // SCALE
                            if l == Level::Int {
                                t.width.0 = num(arith::fract(t.width.0, n, f.width.0, INFINITY));
                            } else {
                                t.width.0 = num(arith::fract(t.width.0, n, f.width.0, MAX_DIMEN));
                                if l >= Level::Glue {
                                    let d = f.width.0;
                                    t.stretch.0 = num(arith::fract(t.stretch.0, n, d, MAX_DIMEN));
                                    t.shrink.0 = num(arith::fract(t.shrink.0, n, d, MAX_DIMEN));
                                }
                            }
                        }
                    }
                    if o > SUB {
                        s = o;
                    } else {
                        // evaluate the current expression
                        s = NONE;
                        if r == NONE {
                            e = t;
                        } else {
                            let neg = r == SUB;
                            let max = if l == Level::Int { INFINITY } else { MAX_DIMEN };
                            e.width.0 = num(arith::add_or_sub(e.width.0, t.width.0, max, neg));
                            if l >= Level::Glue {
                                // compute the sum or difference of two glue specs
                                if e.stretch_order == t.stretch_order {
                                    let x = arith::add_or_sub(e.stretch.0, t.stretch.0, max, neg);
                                    e.stretch.0 = num(x);
                                } else if e.stretch_order < t.stretch_order && t.stretch.0 != 0 {
                                    e.stretch = t.stretch;
                                    e.stretch_order = t.stretch_order;
                                }
                                if e.shrink_order == t.shrink_order {
                                    let x = arith::add_or_sub(e.shrink.0, t.shrink.0, max, neg);
                                    e.shrink.0 = num(x);
                                } else if e.shrink_order < t.shrink_order && t.shrink.0 != 0 {
                                    e.shrink = t.shrink;
                                    e.shrink_order = t.shrink_order;
                                }
                                e = normalize_glue(e);
                            }
                        }
                        r = o;
                    }
                    b = arith_error;
                    if o != NONE {
                        continue 'cont;
                    }
                    if let Some(fr) = stack.pop() {
                        // pop the expression stack and goto found
                        f = e;
                        e = fr.e;
                        t = fr.t;
                        n = fr.n;
                        s = fr.s;
                        r = fr.r;
                        l = fr.l;
                        continue 'found;
                    }
                    break 'restart;
                }
            }
        }
        if b {
            self.report(Severity::Error, span, "Arithmetic overflow");
            e = GlueSpec::ZERO;
        }
        match l {
            Level::Int => Val::Int(e.width.0),
            Level::Dimen => Val::Dimen(e.width.0),
            Level::Glue => Val::Glue(e),
            _ => Val::Mu(e),
        }
    }

    /// `the_toks` (§465) for `\the`: the token list, or the value printed as characters.
    pub(crate) fn the_toks(&mut self, span: SourceSpan) -> Vec<Token> {
        let Some(tok) = self.next_expanded_token() else {
            return Vec::new();
        };
        let val = match self.scan_something_internal(tok, Level::Tok, false) {
            Some(v) => v,
            None => {
                // §428: complain that \the can't do this; give zero result
                let what = self.format_meaning(tok);
                let esc = self.escape_prefix_str();
                let msg = format!("You can't use `{what}' after {esc}the");
                self.report(Severity::Error, tok.span, msg);
                Val::Int(0)
            }
        };
        let mut s = String::with_capacity(24);
        match val {
            Val::Ident(t) => return vec![t],
            Val::Toks(l) => return l.map(|a| (*a).clone()).unwrap_or_default(),
            Val::Int(v) => s.push_str(&v.to_string()),
            Val::Dimen(v) => {
                arith::print_scaled(&mut s, v);
                s.push_str("pt");
            }
            Val::Glue(g) => print_spec(&mut s, &g, "pt"),
            Val::Mu(g) => print_spec(&mut s, &g, "mu"),
        }
        Self::str_to_other_tokens(&s, span)
    }

    /// The target of `\advance`, `\multiply`, `\divide` or a register assignment, as the
    /// level and table slot of the register or parameter (§1237); `None` (after an error) if
    /// `tok` is not one.
    fn register_target(&mut self, tok: Token, after: &str) -> Option<(Level, usize)> {
        if let TokenKind::ControlSeq(id) = tok.kind {
            match self.eqtb.cs(id) {
                CsBinding::CountDef(i) => return Some((Level::Int, i as usize)),
                CsBinding::DimenDef(i) => return Some((Level::Dimen, i as usize)),
                CsBinding::SkipDef(i) => return Some((Level::Glue, i as usize)),
                CsBinding::MuskipDef(i) => return Some((Level::Mu, i as usize)),
                CsBinding::Primitive(p) => {
                    let level = match PrimId::from_u16(p) {
                        Some(PrimId::Count) => Some(Level::Int),
                        Some(PrimId::Dimen) => Some(Level::Dimen),
                        Some(PrimId::Skip) => Some(Level::Glue),
                        Some(PrimId::Muskip) => Some(Level::Mu),
                        _ => None,
                    };
                    if let Some(level) = level {
                        return Some((level, reg_slot(self.scan_register_num())));
                    }
                }
                _ => {}
            }
        }
        let what = self.format_meaning(tok);
        let esc = self.escape_prefix_str();
        let msg = format!("You can't use `{what}' after {esc}{after}");
        self.report(Severity::Error, tok.span, msg);
        None
    }

    fn register_value(&self, level: Level, slot: usize) -> GlueSpec {
        match level {
            Level::Int => GlueSpec::fixed(Scaled(self.eqtb.count(slot))),
            Level::Dimen => GlueSpec::fixed(self.eqtb.dimen(slot)),
            Level::Glue => self.eqtb.skip(slot),
            _ => self.eqtb.muskip(slot),
        }
    }

    fn set_register(&mut self, level: Level, slot: usize, v: GlueSpec, global: bool) {
        // §1246 alter_integer / §1245 alter_page_so_far: \deadcycles, \insertpenalties and
        // \pagegoal etc. are not saved and restored by groups (always global).
        let global = global
            || (level == Level::Int && matches!(slot, CountReg::DEAD_CYCLES | CountReg::INSERT_PENALTIES))
            || (level == Level::Dimen && (DimenReg::PAGE_GOAL..=DimenReg::PAGE_FILLL_STRETCH).contains(&slot));
        match level {
            Level::Int => self.eqtb.set_count(slot, v.width.0, global),
            Level::Dimen => {
                self.eqtb.set_dimen(slot, v.width, global);
                if slot == DimenReg::PREV_DEPTH {
                    // §1242 alter_aux: \prevdepth belongs to the current list (the layout
                    // engine's), not to the group.
                    self.pending_box_ends.push(StomachCommand::SetPrevDepth { depth: v.width });
                }
            }
            Level::Glue => self.eqtb.set_skip(slot, v, global),
            _ => self.eqtb.set_muskip(slot, v, global),
        }
    }

    /// Scans the value of a register/parameter assignment of type `level` (§1228).
    fn scan_register_value(&mut self, level: Level) -> GlueSpec {
        match level {
            Level::Int => GlueSpec::fixed(Scaled(self.scan_int())),
            Level::Dimen => GlueSpec::fixed(self.scan_normal_dimen()),
            Level::Glue => self.scan_glue(Level::Glue),
            _ => self.scan_glue(Level::Mu),
        }
    }

    /// An assignment `<register>[=]<value>` whose target was already identified (§1224,
    /// §1228: `assign_int`, `assign_dimen`, `assign_glue`, `assign_mu_glue`, `register`).
    pub(crate) fn assign_register(&mut self, level: Level, slot: usize, global: bool) {
        self.scan_optional_equals();
        let v = self.scan_register_value(level);
        self.set_register(level, slot, v, global);
        self.flush_after_assignment();
    }

    /// `\count`, `\dimen`, `\skip`, `\muskip` used as a command: scan the register number,
    /// then the assignment.
    pub(crate) fn assign_register_prim(&mut self, level: Level, global: bool) {
        let slot = reg_slot(self.scan_register_num());
        self.assign_register(level, slot, global);
    }

    /// `do_register_command` (§1236) for `\advance`, `\multiply` and `\divide`.
    pub(crate) fn do_register_command(&mut self, op: PrimId, global: bool) {
        let Some(tok) = self.next_expanded_token() else {
            return;
        };
        let after = match op {
            PrimId::Advance => "advance",
            PrimId::Multiply => "multiply",
            _ => "divide",
        };
        let Some((level, slot)) = self.register_target(tok, after) else {
            return;
        };
        let _ = self.scan_keyword(b"by");
        let old = self.register_value(level, slot);
        let mut arith_error = false;
        let new = if op == PrimId::Advance {
            // §1238: compute result of register or advance
            let v = self.scan_register_value(level);
            if level < Level::Glue {
                // TeX does not check for overflow here (32-bit wrap-around)
                GlueSpec::fixed(Scaled(v.width.0.wrapping_add(old.width.0)))
            } else {
                add_glue(v, old) // §1239
            }
        } else {
            // §1240: compute result of multiply or divide
            let k = self.scan_int();
            let mut num = |x: Option<i32>| match x {
                Some(v) => v,
                None => {
                    arith_error = true;
                    0
                }
            };
            let mut r = old;
            if op == PrimId::Multiply {
                if level == Level::Int {
                    r.width.0 = num(arith::mult_integers(old.width.0, k));
                } else {
                    r.width.0 = num(arith::nx_plus_y(old.width.0, k, 0));
                    if level >= Level::Glue {
                        r.stretch.0 = num(arith::nx_plus_y(old.stretch.0, k, 0));
                        r.shrink.0 = num(arith::nx_plus_y(old.shrink.0, k, 0));
                    }
                }
            } else {
                r.width.0 = num(arith::x_over_n(old.width.0, k).map(|x| x.0));
                if level >= Level::Glue {
                    r.stretch.0 = num(arith::x_over_n(old.stretch.0, k).map(|x| x.0));
                    r.shrink.0 = num(arith::x_over_n(old.shrink.0, k).map(|x| x.0));
                }
            }
            r
        };
        if arith_error {
            self.report(Severity::Error, tok.span, "Arithmetic overflow");
            return;
        }
        self.set_register(level, slot, new, global);
    }

    /// Token-list assignment (§1226): `\toks<n>`, `\everypar` etc. `[=]` followed by a
    /// balanced text or by another token register or parameter.
    pub(crate) fn assign_toks(&mut self, slot: usize, global: bool) {
        self.scan_optional_equals();
        let Some(tok) = self.get_x_non_blank_non_relax() else {
            return;
        };
        if !self.is_begin_group_token(&tok) {
            // if the right-hand side is a token parameter or token register, finish the
            // assignment
            if let TokenKind::ControlSeq(id) = tok.kind {
                let src = match self.eqtb.cs(id) {
                    CsBinding::ToksDef(j) => Some(j as usize),
                    CsBinding::Primitive(p) if p == PrimId::Toks as u16 => {
                        Some(reg_slot(self.scan_register_num()))
                    }
                    _ => None,
                };
                if let Some(j) = src {
                    let v = self.eqtb.toks(j).cloned();
                    self.eqtb.set_toks(slot, v, global);
                    self.flush_after_assignment();
                    return;
                }
            }
            // §403 scan_left_brace: "Missing { inserted"; the token starts the text
            self.report(Severity::Error, tok.span, "Missing { inserted");
            self.back_input(tok);
        }
        // §473 scan_toks(false, false): the balanced text, unexpanded
        let mut body = self.read_balanced_group_already_opened();
        if slot == ToksReg::OUTPUT && !body.is_empty() {
            // §1226: the output routine is enclosed in braces, so firing it (§1025) can
            // `scan_left_brace` into the output group.
            let span = body[0].span;
            body.insert(0, Token::new(TokenKind::Char { ch: '{', cat: CatCode::BeginGroup }, span));
            body.push(Token::new(TokenKind::Char { ch: '}', cat: CatCode::EndGroup }, span));
        }
        let v = if body.is_empty() { None } else { Some(Arc::new(body)) };
        self.eqtb.set_toks(slot, v, global);
        self.flush_after_assignment();
    }

    /// TeX's `math_kern`/`math_glue` (§716–§717): converts a mu amount to sp with
    /// `m = math_quad/18`; the current font's quad stands in for the math quad.
    pub(crate) fn mu_to_sp(&self, w: i32) -> i32 {
        let quad = self.fonts.em_quad(self.eqtb.font()).0;
        let Some((m, _)) = arith::x_over_n(quad, 18) else {
            return 0;
        };
        let Some((mut n, mut f)) = arith::x_over_n(m, 0o200000) else {
            return 0;
        };
        if f < 0 {
            n -= 1;
            f += 0o200000;
        }
        let frac = arith::xn_over_d(w, f, 0o200000).map_or(0, |x| x.0);
        arith::mult_and_add(n, w, frac, MAX_DIMEN).unwrap_or(0)
    }

    /// Exact TeX value of a dimension written as a string (`\setlength` & co. in the LaTeX
    /// layer): `[signs]<decimal>[true]<unit>` with the units of §453–§458 (plus `em`, `ex`,
    /// `mu`, `px` and `fil`-units, which count as points), or `<decimal>\<dimen register>`.
    pub(crate) fn parse_dimen_from_str(&self, raw: &str) -> Scaled {
        let s = raw.trim();
        if s.is_empty() {
            return Scaled::ZERO;
        }
        let bytes = s.as_bytes();
        let (negative, ip, digs, k, mut i) = parse_decimal(bytes);
        let has_number = bytes[..i].iter().any(|b| b.is_ascii_digit());
        let f = arith::round_decimals(&digs[..k]);
        while i < bytes.len() && bytes[i] == b' ' {
            i += 1;
        }
        let rest = &s[i..];
        let sign = |v: i32| if negative { Scaled(v.wrapping_neg()) } else { Scaled(v) };
        // `<factor>\register`
        if let Some(name) = rest.strip_prefix('\\') {
            let name = name.trim_end_matches(|c: char| !c.is_ascii_alphabetic());
            let base = self.interner.lookup(name).and_then(|id| match self.eqtb.cs(id) {
                CsBinding::DimenDef(idx) => Some(self.eqtb.dimen(idx as usize).0),
                CsBinding::SkipDef(idx) => Some(self.eqtb.skip(idx as usize).width.0),
                _ => None,
            });
            let Some(v) = base else {
                return Scaled::ZERO;
            };
            let ipart = if has_number { ip } else { 1 };
            let frac = arith::xn_over_d(v, f, 0o200000).map_or(0, |x| x.0);
            return sign(arith::nx_plus_y(ipart, v, frac).unwrap_or(MAX_DIMEN));
        }
        if !has_number {
            return Scaled::ZERO;
        }
        let mut unit = rest.trim().to_ascii_lowercase();
        let is_true = unit.starts_with("true");
        if is_true {
            unit = unit[4..].trim_start().to_string();
        }
        let unit = unit.trim_end();
        let font = self.eqtb.font();
        let internal = match unit {
            "em" => Some(self.fonts.em_quad(font).0),
            "ex" => Some(self.fonts.ex_height(font).0),
            "px" => Some(self.eqtb.dimen(DimenReg::PDF_PX_DIMEN).0),
            "mu" => Some(self.mu_to_sp(UNITY)),
            _ => None,
        };
        if let Some(v) = internal {
            let frac = arith::xn_over_d(v, f, 0o200000).map_or(0, |x| x.0);
            return sign(arith::nx_plus_y(ip, v, frac).unwrap_or(MAX_DIMEN));
        }
        let (mut cur, mut f) = (ip, f);
        if is_true {
            let mag = self.eqtb.count(CountReg::MAG);
            if mag > 0 && mag != 1000 {
                if let Some((q, rem)) = arith::xn_over_d(cur, 1000, mag) {
                    cur = q;
                    f = ((1000 * f as i64 + 0o200000 * rem as i64) / mag as i64) as i32;
                    cur += f / 0o200000;
                    f %= 0o200000;
                }
            }
        }
        let unit_bytes = match unit {
            "" | "fil" | "fill" | "filll" => b"pt".as_slice(),
            u => u.as_bytes(),
        };
        if unit_bytes == b"sp" {
            return sign(cur);
        }
        let Some((num, denom)) = arith::unit_ratio(unit_bytes) else {
            return Scaled::ZERO;
        };
        let v = arith::convert_units(cur, f, num, denom)
            .and_then(|(v, f)| arith::attach_fraction(v, f))
            .unwrap_or(MAX_DIMEN);
        sign(v)
    }
}

/// Levels above `Mu` are never converted (§415 makes sure of that).
#[inline]
fn break_level(v: Val) -> Val {
    match v {
        Val::Ident(_) | Val::Toks(_) => Val::Dimen(0),
        other => other,
    }
}
