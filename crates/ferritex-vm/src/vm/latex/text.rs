//! Font selection (NFSS), text commands, LaTeX text symbols, colour and boxes.

use crate::vm::*;
use super::classes::{
    LAYOUT_CLASS_REG, LAYOUT_FLAG_IEEE_COMPSOC, LAYOUT_FLAG_LATEX_DOC, NORM_BLS_MACRO,
    NORM_FSIZE_MACRO,
};
use ferritex_core::eqtb::BoxReg;

impl<'a> TexVm<'a> {
    /// `dispatch_primitive` for `PrimId::TextSymbol`.
    pub(in crate::vm) fn prim_text_symbol(&mut self, cs_id: CsId, span: SourceSpan) -> Option<StomachCommand> {
        let name = self.bound_prim_name(cs_id);
        let snippet = match name {
            "textunderscore" => Some("\\kern.06em\\vbox{\\hrule width.3em}"),
            "dots" | "ldots" | "hdots" | "textellipsis" => {
                Some(".\\kern\\fontdimen3\\font.\\kern\\fontdimen3\\font.\\kern\\fontdimen3\\font")
            }
            "slash" => Some("/\\penalty\\exhyphenpenalty"),
            "SS" => Some("SS"),
            "LaTeXe" => Some("\\LaTeX\\kern.15em2$_{\\textstyle\\varepsilon}$"),
            "textcompwordmark" => Some("\\kern0pt"),
            _ => None,
        };
        self.in_hmode_hint = true;
        if let Some(snip) = snippet {
            self.push_scantokens_str(snip, span);
            return None;
        }
        // OT1 text font characters; OMS (cmsy) and OML (cmmi) ones as \ensuremath does.
        let cur = self.eqtb.font();
        let in_style = |style: FontStyle| FontKey::styled(style, cur.size_sp);
        let (ch, font) = match name {
            "textbackslash" => ('\\', in_style(FontStyle::MathSymbol)),
            "textbar" => ('|', in_style(FontStyle::MathSymbol)),
            "textbraceleft" => ('{', in_style(FontStyle::MathSymbol)),
            "textbraceright" => ('}', in_style(FontStyle::MathSymbol)),
            "textbullet" => ('\u{2022}', self.ts1_font()),
            "textperiodcentered" => ('\u{00b7}', self.ts1_font()),
            "textasteriskcentered" => ('\u{2217}', in_style(FontStyle::MathSymbol)),
            "textdagger" => ('\u{2020}', self.ts1_font()),
            "textdaggerdbl" => ('\u{2021}', self.ts1_font()),
            "textsection" => ('\u{00a7}', self.ts1_font()),
            "textparagraph" => ('\u{00b6}', self.ts1_font()),
            "textless" => ('<', in_style(FontStyle::MathItalic)),
            "textgreater" => ('>', in_style(FontStyle::MathItalic)),
            "pounds" | "textsterling" => ('\u{00a3}', self.ts1_font()),
            "textasciicircum" => ('\u{02c6}', cur),
            "textasciitilde" => ('\u{02dc}', cur),
            "textdollar" => ('$', self.ts1_font()),
            "textendash" => ('\u{2013}', cur),
            "textemdash" => ('\u{2014}', cur),
            "textquoteleft" => ('\u{2018}', cur),
            "textquoteright" => ('\u{2019}', cur),
            "textquotedblleft" => ('\u{201c}', cur),
            "textquotedblright" => ('\u{201d}', cur),
            "textexclamdown" => ('\u{00a1}', cur),
            "textquestiondown" => ('\u{00bf}', cur),
            "i" => ('\u{0131}', cur),
            "j" => ('\u{0237}', cur),
            "copyright" | "textcopyright" => ('\u{00a9}', self.ts1_font()),
            "textregistered" => ('\u{00ae}', self.ts1_font()),
            "texttrademark" => ('\u{2122}', self.ts1_font()),
            "textvisiblespace" => ('\u{2423}', cur),
            "guillemotleft" | "guillemetleft" => ('\u{00ab}', cur),
            "guillemotright" | "guillemetright" => ('\u{00bb}', cur),
            "guilsinglleft" => ('\u{2039}', cur),
            "guilsinglright" => ('\u{203a}', cur),
            "quotedblbase" => ('\u{201e}', cur),
            "quotesinglbase" => ('\u{201a}', cur),
            _ => return None,
        };
        Some(StomachCommand::Char {
            ch,
            font,
            color_rgba: self.eqtb.color_rgba(),
            span,
        })
    }

    /// `dispatch_primitive` for `PrimId::TextBf`, `PrimId::TextIt`, `PrimId::Emph`, `PrimId::TextTt`, `PrimId::TextRm`.
    pub(in crate::vm) fn prim_text_bf(&mut self, prim: PrimId, span: SourceSpan) -> Option<StomachCommand> {
        let body = self.read_macro_arg();
        let switch_name = match prim {
            PrimId::TextBf => "bfseries",
            PrimId::TextIt => "itshape",
            PrimId::Emph => {
                if matches!(
                    self.eqtb.font().style,
                    FontStyle::Italic | FontStyle::BoldItalic
                ) {
                    "upshape"
                } else {
                    "itshape"
                }
            }
            PrimId::TextTt => "ttfamily",
            _ => "rmfamily",
        };
        let lbrace = Token::new(
            TokenKind::Char {
                ch: '{',
                cat: CatCode::BeginGroup,
            },
            span,
        );
        let rbrace = Token::new(
            TokenKind::Char {
                ch: '}',
                cat: CatCode::EndGroup,
            },
            span,
        );
        let sw_id = self.interner.intern(switch_name);
        // latex.ltx \DeclareTextFontCommand: {\switch \check@icl #1 \check@icr}, where
        // both checks are \maybe@ic (the right one after the group); \text@command
        // drops them for an empty or blank argument and \nocorr at either end.
        let blank = body.iter().all(|t| {
            matches!(t.kind, TokenKind::Char { cat: CatCode::Space, .. })
        });
        let nocorr_id = self.interner.intern("nocorr");
        let is_nocorr = |t: Option<&Token>| {
            t.is_some_and(|t| t.kind == TokenKind::ControlSeq(nocorr_id))
        };
        let (left_ic, right_ic) = if blank {
            (false, false)
        } else {
            let first = is_nocorr(body.first());
            let last = body.len() > 1 && is_nocorr(body.last());
            match (first, last) {
                (true, false) => (false, true),
                (true, true) => (false, false),
                (false, true) => (true, false),
                (false, false) => (true, true),
            }
        };
        let ic_id = self.interner.intern("__ferritex_maybe_ic");
        let ic = Token::new(TokenKind::ControlSeq(ic_id), span);
        let mut seq = Vec::with_capacity(body.len() + 5);
        seq.push(lbrace);
        seq.push(Token::new(TokenKind::ControlSeq(sw_id), span));
        if left_ic {
            seq.push(ic);
        }
        seq.extend(body);
        seq.push(rbrace);
        if right_ic && self.in_hmode_hint {
            seq.push(ic);
        }
        self.push_tokens(seq);
        None
    }

    /// `dispatch_primitive` for `PrimId::TextColor`.
    pub(in crate::vm) fn prim_text_color(&mut self, span: SourceSpan) -> Option<StomachCommand> {
        let cname = self.read_braced_or_word_text();
        let body = self.read_macro_arg();
        let color_id = self.interner.intern("color");
        let mut seq = Vec::with_capacity(body.len() + 6);
        seq.push(Token::new(
            TokenKind::Char {
                ch: '{',
                cat: CatCode::BeginGroup,
            },
            span,
        ));
        seq.push(Token::new(TokenKind::ControlSeq(color_id), span));
        seq.push(Token::new(
            TokenKind::Char {
                ch: '{',
                cat: CatCode::BeginGroup,
            },
            span,
        ));
        seq.extend(Self::str_to_tokens(&cname, span));
        seq.push(Token::new(
            TokenKind::Char {
                ch: '}',
                cat: CatCode::EndGroup,
            },
            span,
        ));
        seq.extend(body);
        seq.push(Token::new(
            TokenKind::Char {
                ch: '}',
                cat: CatCode::EndGroup,
            },
            span,
        ));
        self.push_tokens(seq);
        None
    }

    /// `dispatch_primitive` for `PrimId::LatexSpecialGlyph`.
    pub(in crate::vm) fn prim_latex_special_glyph(&mut self, cs_id: CsId, span: SourceSpan) -> Option<StomachCommand> {
        let gname = self.interner.resolve(cs_id);
        let s = match gname {
            "aa" => "\u{00e5}",
            "AA" => "\u{00c5}",
            "ae" => "\u{00e6}",
            "AE" => "\u{00c6}",
            "oe" => "\u{0153}",
            "OE" => "\u{0152}",
            "o" => "\u{00f8}",
            "O" => "\u{00d8}",
            "l" => "\u{0142}",
            "L" => "\u{0141}",
            "ss" => "\u{00df}",
            "dag" => "\u{2020}",
            "ddag" => "\u{2021}",
            "S" => "\u{00a7}",
            "P" => "\u{00b6}",
            _ => "",
        };
        if let Some(ch) = s.chars().next() {
            self.in_hmode_hint = true;
            // \dag, \ddag, \S, \P are \textdagger & co.: TS1 since LaTeX 2020.
            let font = if matches!(gname, "dag" | "ddag" | "S" | "P") {
                self.ts1_font()
            } else {
                self.eqtb.font()
            };
            return Some(StomachCommand::Char {
                ch,
                font,
                color_rgba: self.eqtb.color_rgba(),
                span,
            });
        }
        None
    }

    /// `dispatch_primitive` for `PrimId::TextWrapPass`.
    pub(in crate::vm) fn prim_text_wrap_pass(&mut self, cs_id: CsId, span: SourceSpan) -> Option<StomachCommand> {
        let name = self.bound_prim_name(cs_id);
        let body = self.read_macro_arg();
        if name == "MakeLowercase" {
            let s = self.tokens_to_plain_text(&body).to_lowercase();
            self.push_tokens(Self::str_to_other_tokens(&s, span));
        } else if name == "ensuremath" {
            if self.in_math {
                self.push_tokens(body);
            } else {
                let mut wrapped = Vec::with_capacity(body.len() + 2);
                wrapped.push(Token::new(
                    TokenKind::Char {
                        ch: '$',
                        cat: CatCode::MathShift,
                    },
                    span,
                ));
                wrapped.extend(body);
                wrapped.push(Token::new(
                    TokenKind::Char {
                        ch: '$',
                        cat: CatCode::MathShift,
                    },
                    span,
                ));
                self.push_tokens(wrapped);
            }
        } else if name == "textsf" {
            let sf_id = self.interner.intern("sffamily");
            let mut wrapped = Vec::with_capacity(body.len() + 3);
            wrapped.push(Token::new(
                TokenKind::Char {
                    ch: '{',
                    cat: CatCode::BeginGroup,
                },
                span,
            ));
            wrapped.push(Token::new(TokenKind::ControlSeq(sf_id), span));
            wrapped.extend(body);
            wrapped.push(Token::new(
                TokenKind::Char {
                    ch: '}',
                    cat: CatCode::EndGroup,
                },
                span,
            ));
            self.push_tokens(wrapped);
        } else {
            let mut wrapped = Vec::with_capacity(body.len() + 2);
            wrapped.push(Token::new(
                TokenKind::Char {
                    ch: '{',
                    cat: CatCode::BeginGroup,
                },
                span,
            ));
            wrapped.extend(body);
            wrapped.push(Token::new(
                TokenKind::Char {
                    ch: '}',
                    cat: CatCode::EndGroup,
                },
                span,
            ));
            self.push_tokens(wrapped);
        }
        None
    }

    /// `dispatch_primitive` for `PrimId::NfssFontCmd`.
    pub(in crate::vm) fn prim_nfss_font_cmd(&mut self, cs_id: CsId, span: SourceSpan) -> Option<StomachCommand> {
        let name = self.bound_prim_name(cs_id).to_string();
        match name.as_str() {
            "fontsize" => {
                let sz_s = self.read_braced_or_word_text();
                let bls_s = self.read_braced_or_word_text();
                let sz = self.parse_nfss_size(&sz_s);
                let bls = self.parse_nfss_size(&bls_s);
                self.apply_nfss_size_and_bls(sz, bls, false);
            }
            "selectfont" => {
                let nominal_bls = self.current_nominal_f_baselineskip();
                if nominal_bls.sp() > 0 {
                    let eff_bls = self.stretch_baselineskip(nominal_bls);
                    self.eqtb
                        .set_skip(SkipReg::BASELINESKIP, GlueSpec::fixed(eff_bls), false);
                    self.eqtb.set_skip(
                        SkipReg::LATEX_NORMALBASELINESKIP,
                        GlueSpec::fixed(eff_bls),
                        false,
                    );
                }
            }
            "boldmath" | "unboldmath" => {}
            "linespread" => {
                let f_s = self.read_braced_or_word_text();
                let trimmed = f_s.trim();
                if let Ok(factor) = trimmed.parse::<f64>() {
                    if factor > 0.05 && factor < 20.0 {
                        self.set_other_str_macro("baselinestretch", trimmed, false, span);
                        let base = self.current_nominal_f_baselineskip();
                        if base.sp() > 0 {
                            let next = self.stretch_baselineskip(base);
                            self.eqtb
                                .set_skip(SkipReg::BASELINESKIP, GlueSpec::fixed(next), false);
                            self.eqtb.set_skip(
                                SkipReg::LATEX_NORMALBASELINESKIP,
                                GlueSpec::fixed(next),
                                false,
                            );
                        }
                    }
                }
            }
            "ninept" => {
                if matches!(self.conf_cls_kind(), 22 | 23) {
                    self.apply_conf_ninept(span);
                } else {
                    self.apply_nfss_size_and_bls(
                        Scaled::from_pt_f64(9.0),
                        Scaled::from_pt_f64(11.0),
                        false,
                    );
                }
            }
            "usefont" => {
                let _enc = self.read_braced_or_word_text();
                let _fam = self.read_braced_or_word_text();
                let ser = self.read_braced_or_word_text();
                let shp = self.read_braced_or_word_text();
                let style = if ser.contains('b') && shp.contains('i') {
                    FontStyle::BoldItalic
                } else if ser.contains('b') {
                    FontStyle::Bold
                } else if shp.contains('i') || shp.contains('s') {
                    FontStyle::Italic
                } else {
                    FontStyle::Roman
                };
                let mut fk = self.eqtb.font();
                fk.style = style;
                self.eqtb.set_font(fk, false);
            }
            "DeclareMathAlphabet" => {
                let cmd_toks = self.read_macro_arg();
                let _enc = self.read_braced_or_word_text();
                let _fam = self.read_braced_or_word_text();
                let _ser = self.read_braced_or_word_text();
                let _shp = self.read_braced_or_word_text();
                for t in cmd_toks {
                    if let Some(id) = self.token_to_definable_cs(t) {
                        if matches!(self.eqtb.cs(id), CsBinding::Undefined) {
                            let cname = self.interner.resolve(id).to_string();
                            self.define_simple_macro(&cname, 1, "\\mathcal{#1}", span);
                        }
                        break;
                    }
                }
            }
            "SetMathAlphabet" | "SetSymbolFont" | "DeclareFontShape" => {
                for _ in 0..6 {
                    let _ = self.read_macro_arg();
                }
            }
            "DeclareSymbolFont" | "DeclareMathDelimiter" => {
                for _ in 0..5 {
                    let _ = self.read_macro_arg();
                }
            }
            "DeclareMathSymbol" | "DeclareMathAccent" => {
                let cmd_toks = self.read_macro_arg();
                let _kind = self.read_macro_arg();
                let _fam = self.read_macro_arg();
                let _slot = self.read_macro_arg();
                for t in cmd_toks {
                    if let Some(id) = self.token_to_definable_cs(t) {
                        if matches!(self.eqtb.cs(id), CsBinding::Undefined) {
                            self.eqtb.set_cs(
                                id,
                                CsBinding::Primitive(PrimId::LatexNoopZero as u16),
                                false,
                            );
                        }
                        break;
                    }
                }
            }
            "DeclareMathVersion" => {
                let _ = self.read_macro_arg();
            }
            "DeclareFontFamily" => {
                for _ in 0..3 {
                    let _ = self.read_macro_arg();
                }
            }
            "DeclareTextFontCommand" => {
                let cmd_toks = self.read_macro_arg();
                let _decl = self.read_macro_arg();
                for t in cmd_toks {
                    if let Some(id) = self.token_to_definable_cs(t) {
                        let cname = self.interner.resolve(id).to_string();
                        self.define_simple_macro(&cname, 1, "{#1}", span);
                        break;
                    }
                }
            }
            "ProvideTextCommandDefault" => {
                let cmd_toks = self.read_macro_arg();
                let body = self.read_macro_arg();
                for t in cmd_toks {
                    if let Some(id) = self.token_to_definable_cs(t) {
                        if matches!(self.eqtb.cs(id), CsBinding::Undefined) {
                            let mid = self.macros.alloc(MacroDef {
                                name: id,
                                param_count: 0,
                                prefix_tokens: Vec::new(),
                                param_delimiters: Vec::new(),
                                optional_default: None,
                                long: true,
                                outer: false,
                                protected: false,
                                body,
                            });
                            self.eqtb.set_cs(id, CsBinding::Macro(mid), false);
                        }
                        break;
                    }
                }
            }
            _ => {}
        }
        None
    }

    /// `dispatch_primitive` for `PrimId::AcronymCmd`.
    pub(in crate::vm) fn prim_acronym_cmd(&mut self, cs_id: CsId, span: SourceSpan) -> Option<StomachCommand> {
        let name = self.bound_prim_name(cs_id).to_string();
        match name.as_str() {
            "acrodef" | "acro" => {
                let key = self.read_braced_or_word_text();
                let short = self
                    .try_read_bracket_tokens()
                    .map(|t| self.tokens_to_plain_text(&t))
                    .unwrap_or_else(|| key.trim().to_string());
                let long = self.read_braced_or_word_text();
                let k = key.trim().to_string();
                if name == "acro" {
                    let msg = format!(
                        "\\par\\noindent\\textbf{{{}}} --- {}\\par",
                        short.trim(),
                        long.trim()
                    );
                    let toks = self.tokenize_tex_snippet(&msg, span);
                    self.push_tokens(toks);
                }
                self.define_simple_macro(
                    &format!("__ftx_acr_s_{k}"),
                    0,
                    short.trim(),
                    span,
                );
                self.define_simple_macro(
                    &format!("__ftx_acr_l_{k}"),
                    0,
                    long.trim(),
                    span,
                );
            }
            "newacronym" => {
                let _ = self.try_read_bracket_tokens();
                let key = self.read_braced_or_word_text();
                let short = self.read_braced_or_word_text();
                let long = self.read_braced_or_word_text();
                let k = key.trim();
                self.define_simple_macro(
                    &format!("__ftx_acr_s_{k}"),
                    0,
                    short.trim(),
                    span,
                );
                self.define_simple_macro(
                    &format!("__ftx_acr_l_{k}"),
                    0,
                    long.trim(),
                    span,
                );
            }
            _ => {
                let _ = self.consume_optional_star();
                let _ = self.try_read_bracket_tokens();
                let key = self.read_braced_or_word_text();
                let k = key.trim();
                let plural = name.ends_with('p') || name.ends_with("pl");
                let short_opt = self
                    .interner
                    .lookup(&format!("__ftx_acr_s_{k}"))
                    .and_then(|id| match self.eqtb.cs(id) {
                        CsBinding::Macro(mid) => {
                            Some(self.tokens_to_plain_text(&self.macros.get(mid).body))
                        }
                        _ => None,
                    });
                let long_opt = self
                    .interner
                    .lookup(&format!("__ftx_acr_l_{k}"))
                    .and_then(|id| match self.eqtb.cs(id) {
                        CsBinding::Macro(mid) => {
                            Some(self.tokens_to_plain_text(&self.macros.get(mid).body))
                        }
                        _ => None,
                    });
                let out_str = if let (Some(sh), Some(lg)) = (short_opt, long_opt) {
                    match name.as_str() {
                        "acf" | "acrfull" => format!("{lg} ({sh})"),
                        "acl" | "acrlong" => lg,
                        _ => format!("{sh}{}", if plural { "s" } else { "" }),
                    }
                } else {
                    format!("{k}{}", if plural { "s" } else { "" })
                };
                self.push_tokens(Self::str_to_other_tokens(&out_str, span));
            }
        }
        None
    }

    pub(in crate::vm) fn apply_font_style_transform(&self, target: FontStyle) -> FontKey {
        let cur = self.eqtb.font();
        let next_style = match (cur.style, target) {
            (FontStyle::Italic, FontStyle::Bold) | (FontStyle::Bold, FontStyle::Italic) => {
                FontStyle::BoldItalic
            }
            _ => target,
        };
        FontKey::styled(next_style, cur.size_sp)
    }

    pub(in crate::vm) fn set_other_str_macro(
        &mut self,
        name: &str,
        val: &str,
        global: bool,
        span: SourceSpan,
    ) {
        let id = self.interner.intern(name);
        let body = Self::str_to_other_tokens(val, span);
        let mid = self.macros.alloc(MacroDef {
            name: id,
            param_count: 0,
            prefix_tokens: Vec::new(),
            param_delimiters: Vec::new(),
            optional_default: None,
            long: true,
            outer: false,
            protected: false,
            body,
        });
        self.eqtb.set_cs(id, CsBinding::Macro(mid), global);
    }

    /// Current `\baselinestretch` decimal factor when non-unity (`!= 1`).
    pub(in crate::vm) fn current_baselinestretch(&self) -> Option<String> {
        let id = self.interner.lookup("baselinestretch")?;
        let CsBinding::Macro(mid) = self.eqtb.cs(id) else {
            return None;
        };
        let exp = self.expand_zero_arg_macros(&self.macros.get(mid).body);
        let s = self.tokens_to_plain_text(&exp).trim().to_string();
        let v = s.parse::<f64>().ok()?;
        if v > 0.05 && v < 20.0 && (v - 1.0).abs() > 1e-9 {
            Some(s)
        } else {
            None
        }
    }

    /// Multiply a nominal (unstretched) `\baselineskip` by `\baselinestretch` using TeX's
    /// exact fixed-point decimal scaling (`\baselineskip=\baselinestretch\baselineskip`).
    pub(in crate::vm) fn stretch_baselineskip(&self, nominal_bls: Scaled) -> Scaled {
        if let Some(ref factor_s) = self.current_baselinestretch() {
            self.scale_dimen_by_decimal(nominal_bls, factor_s)
        } else {
            nominal_bls
        }
    }

    fn lookup_sp_macro(&self, name: &str) -> Option<Scaled> {
        let id = self.interner.lookup(name)?;
        let CsBinding::Macro(mid) = self.eqtb.cs(id) else {
            return None;
        };
        let txt = self.tokens_to_plain_text(&self.macros.get(mid).body);
        let sp = txt.trim().strip_suffix("sp")?.trim().parse::<i32>().ok()?;
        (sp > 0).then_some(Scaled::from_sp(sp))
    }

    /// Class/package nominal `(font_size, unity_baselineskip)` for `\normalsize`.
    pub(in crate::vm) fn nominal_normal_size_and_bls(&self) -> (Scaled, Scaled) {
        let class_pt = self.base_font_pt.round() as i32;
        let (def_pt, def_bls) = latex_size_pt(class_pt, LatexSize::Normal);
        let sz = self
            .lookup_sp_macro(NORM_FSIZE_MACRO)
            .unwrap_or_else(|| Scaled::from_pt_f64(def_pt));
        let bls = self
            .lookup_sp_macro(NORM_BLS_MACRO)
            .unwrap_or_else(|| Scaled::from_pt_f64(def_bls));
        (sz, bls)
    }

    pub(in crate::vm) fn current_nominal_f_baselineskip(&mut self) -> Scaled {
        if let Some(id) = self.interner.lookup("f@baselineskip") {
            if let CsBinding::Macro(mid) = self.eqtb.cs(id) {
                let s = self.tokens_to_plain_text(&self.macros.get(mid).body);
                let parsed = self.parse_nfss_size(&s);
                if parsed.sp() > 0 {
                    return parsed;
                }
            }
        }
        self.nominal_normal_size_and_bls().1
    }

    /// Update `\f@size`, `\f@baselineskip` (nominal), current font size, and stretched
    /// `\baselineskip` / `\normalbaselineskip` (`latex.ltx` `\set@fontsize` + `\size@update`).
    pub(in crate::vm) fn apply_nfss_size_and_bls(
        &mut self,
        sz: Scaled,
        nominal_bls: Scaled,
        global: bool,
    ) {
        let span = SourceSpan::default();
        if sz.sp() > 0 {
            let mut fk = self.eqtb.font();
            fk.size_sp = sz;
            self.eqtb.set_font(fk, global);
            let mut sz_str = String::new();
            ferritex_core::scaled::print_scaled(&mut sz_str, sz.sp());
            self.set_other_str_macro("f@size", &sz_str, global, span);
        }
        if nominal_bls.sp() > 0 {
            let mut bls_str = String::new();
            ferritex_core::scaled::print_scaled(&mut bls_str, nominal_bls.sp());
            bls_str.push_str("pt");
            self.set_other_str_macro("f@baselineskip", &bls_str, global, span);
            let eff_bls = self.stretch_baselineskip(nominal_bls);
            self.eqtb
                .set_skip(SkipReg::BASELINESKIP, GlueSpec::fixed(eff_bls), global);
            self.eqtb.set_skip(
                SkipReg::LATEX_NORMALBASELINESKIP,
                GlueSpec::fixed(eff_bls),
                global,
            );
        }
    }

    /// Synchronize `\normalsize` and preamble `\baselinestretch` at `\begin{document}`
    /// (`latex.ltx` line 9060) before Checkpoint 0 is captured.
    pub fn sync_begin_document_spacing(&mut self) {
        if (self.eqtb.count(LAYOUT_CLASS_REG) & LAYOUT_FLAG_LATEX_DOC) == 0 {
            return;
        }
        let (sz, nominal_bls) = self.nominal_normal_size_and_bls();
        self.apply_nfss_size_and_bls(sz, nominal_bls, true);
    }

    fn ieeetran_size_sp(class_pt: i32, compsoc: bool, size: LatexSize) -> (Scaled, Scaled) {
        use LatexSize::*;
        let (sz_num, bls_num): (f64, f64) = match (class_pt, size) {
            (9, Tiny) => (5.0, 6.0),
            (9, Script) => (7.0, 8.0),
            (9, Footnote) => (8.0, 9.0),
            (9, Small) => (8.5, 10.0),
            (9, Normal) => (9.0, 11.0476),
            (9, Large) => (10.0, 12.0),
            (9, Large2) => (12.0, 14.0),
            (9, Large3) => (14.0, 17.0),
            (9, Huge) => (17.0, 20.0),
            (9, Huge2) => (20.0, 24.0),

            (11, Tiny) => (6.0, 7.0),
            (11, Script) => (8.0, 9.0),
            (11, Footnote) => (9.0, 10.5),
            (11, Small) => (10.0, 12.0),
            (11, Normal) => (11.0, 13.5),
            (11, Large) => (12.0, 14.0),
            (11, Large2) => (14.0, 17.0),
            (11, Large3) => (17.0, 20.0),
            (11, Huge) => (20.0, 24.0),
            (11, Huge2) => (24.0, 28.0),

            (12, Tiny) => (6.0, 7.0),
            (12, Script) => (8.0, 9.0),
            (12, Footnote) => (9.0, 10.5),
            (12, Small) => (10.0, 12.0),
            (12, Normal) => (12.0, 14.0),
            (12, Large) => (14.0, 17.0),
            (12, Large2) => (17.0, 20.0),
            (12, Large3) => (20.0, 24.0),
            (12, Huge) => (22.0, 26.0),
            (12, Huge2) => (24.0, 28.0),

            (_, Tiny) => (5.0, 6.0),
            (_, Script) => (7.0, 8.0),
            (_, Footnote) => (8.0, 9.0),
            (_, Small) => (9.0, 10.0),
            (_, Normal) => (10.0, 12.0),
            (_, Large) => (12.0, 14.0),
            (_, Large2) => (14.0, 17.0),
            (_, Large3) => (17.0, 20.0),
            (_, Huge) => (20.0, 24.0),
            (_, Huge2) => (24.0, 28.0),
        };
        if compsoc {
            let to_bp_sp = |v: f64| {
                let raw = Scaled::from_pt_f64(v).sp();
                Scaled::from_sp(
                    ferritex_core::scaled::xn_over_d(raw, 7227, 7200).map_or(raw, |x| x.0),
                )
            };
            (to_bp_sp(sz_num), to_bp_sp(bls_num))
        } else {
            (Scaled::from_pt_f64(sz_num), Scaled::from_pt_f64(bls_num))
        }
    }

    /// `\normalsize`, `\large`, ...: the size and `\baselineskip` of `size10/11/12.clo`
    /// (or class-specific `IEEEtran` / `ClassProfile` nominal sizes), scaled by `\baselinestretch`.
    pub(in crate::vm) fn set_latex_size(&mut self, size: LatexSize) {
        let class_pt = self.base_font_pt.round() as i32;
        let flags = self.eqtb.count(LAYOUT_CLASS_REG);
        let (sz, nominal_bls) = if size == LatexSize::Normal {
            self.nominal_normal_size_and_bls()
        } else if (flags & 0xFF) == 1 {
            Self::ieeetran_size_sp(class_pt, (flags & LAYOUT_FLAG_IEEE_COMPSOC) != 0, size)
        } else if (flags & 0xFF) == 3 {
            Self::acm_size_sp(class_pt, flags, size)
        } else if (flags & 0xFF) == 10 {
            // `mn2e.cls` (lines 88-141): `\small` and `\footnotesize` are both `8pt / 10pt`
            // (optical `cmr8`), `\normalsize` is `9pt / 11pt` (twocolumn) or `9pt / 12pt`,
            // `\large` is `10pt / 11pt` (twocolumn) or `10pt / 12pt`, `\Large` is `12pt / 14pt`.
            let twocol = self.eqtb.count(CountReg::COLUMN_COUNT) >= 2;
            let (pt, bls) = match size {
                LatexSize::Tiny => (5.0, 6.0),
                LatexSize::Script => (6.0, 8.0),
                LatexSize::Footnote | LatexSize::Small => (8.0, 10.0),
                LatexSize::Normal => (9.0, if twocol { 11.0 } else { 12.0 }),
                LatexSize::Large => (10.0, if twocol { 11.0 } else { 12.0 }),
                LatexSize::Large2 => (12.0, 14.0),
                LatexSize::Large3 => (14.0, 17.0),
                LatexSize::Huge => (17.0, 20.0),
                LatexSize::Huge2 => (20.0, 25.0),
            };
            (Scaled::from_pt_f64(pt), Scaled::from_pt_f64(bls))
        } else {
            let (pt, bls) = latex_size_pt(class_pt, size);
            (Scaled::from_pt_f64(pt), Scaled::from_pt_f64(bls))
        };
        self.apply_nfss_size_and_bls(sz, nominal_bls, false);
        if size == LatexSize::Normal {
            self.set_latex_display_skips(class_pt);
        }
    }

    pub(in crate::vm) fn handle_wave3_font_text_cmd(
        &mut self,
        cs_id: CsId,
        span: SourceSpan,
    ) -> Option<StomachCommand> {
        let name = self.bound_prim_name(cs_id).to_string();
        match name.as_str() {
            "eightpt" => {
                if matches!(self.conf_cls_kind(), 22 | 23) {
                    self.apply_conf_eightpt();
                } else {
                    self.apply_nfss_size_and_bls(
                        Scaled::from_pt_f64(8.0),
                        Scaled::from_pt_f64(9.5),
                        false,
                    );
                }
            }
            "tenpt" => {
                self.apply_nfss_size_and_bls(
                    Scaled::from_pt_f64(10.0),
                    Scaled::from_pt_f64(12.0),
                    false,
                );
            }
            "fontencoding" => {
                let _ = self.read_braced_or_word_text();
            }
            "fontfamily" => {
                let fam = self.read_braced_or_word_text();
                let ft = fam.trim();
                let style = if ft.contains("tt") || ft == "pcr" || ft == "zi4" {
                    FontStyle::Typewriter
                } else {
                    FontStyle::Roman
                };
                let fk = FontKey::styled(style, self.eqtb.font().size_sp);
                self.eqtb.set_font(fk, false);
            }
            "fontseries" => {
                let ser = self.read_braced_or_word_text();
                if ser.trim().starts_with('b') || ser.trim() == "sb" {
                    let fk = self.apply_font_style_transform(FontStyle::Bold);
                    self.eqtb.set_font(fk, false);
                } else if ser.trim() == "m" {
                    let cur = self.eqtb.font();
                    let next = if cur.style == FontStyle::BoldItalic {
                        FontStyle::Italic
                    } else if cur.style == FontStyle::Bold {
                        FontStyle::Roman
                    } else {
                        cur.style
                    };
                    self.eqtb.set_font(FontKey::styled(next, cur.size_sp), false);
                }
            }
            "fontshape" => {
                let shp = self.read_braced_or_word_text();
                let st = shp.trim();
                if st == "it" || st == "sl" {
                    let fk = self.apply_font_style_transform(FontStyle::Italic);
                    self.eqtb.set_font(fk, false);
                } else if st == "n" || st == "up" {
                    let cur = self.eqtb.font();
                    let next = if cur.style == FontStyle::BoldItalic {
                        FontStyle::Bold
                    } else if cur.style == FontStyle::Italic {
                        FontStyle::Roman
                    } else {
                        cur.style
                    };
                    self.eqtb.set_font(FontKey::styled(next, cur.size_sp), false);
                }
            }
            "@setfontsize" => {
                let cmd_toks = self.read_macro_arg();
                let sz_s = self.read_braced_or_word_text();
                let bls_s = self.read_braced_or_word_text();
                let sz = self.parse_nfss_size(&sz_s);
                let bls = self.parse_nfss_size(&bls_s);
                if !self.in_document
                    && sz.sp() > 0
                    && bls.sp() > 0
                    && cmd_toks.iter().any(|t| {
                        matches!(t.kind, TokenKind::ControlSeq(id) if self.interner.resolve(id) == "normalsize")
                    })
                {
                    self.record_class_normal_metrics(sz, bls, span);
                }
                self.apply_nfss_size_and_bls(sz, bls, false);
            }
            "DeclareSymbolFontAlphabet" => {
                let cmd_opt = self.read_definable_cs_arg();
                let _fam = self.read_macro_arg();
                if let Some(cid) = cmd_opt {
                    if matches!(self.eqtb.cs(cid), CsBinding::Undefined) {
                        let cname = self.interner.resolve(cid).to_string();
                        self.define_simple_macro(&cname, 1, "\\mathcal{#1}", span);
                    }
                }
            }
            "DeclareFontSubstitution" => {
                for _ in 0..4 {
                    let _ = self.read_macro_arg();
                }
            }
            "DeclareTextSymbol" => {
                let cmd_opt = self.read_definable_cs_arg();
                let _enc = self.read_macro_arg();
                let _slot = self.read_macro_arg();
                if let Some(cid) = cmd_opt {
                    if matches!(self.eqtb.cs(cid), CsBinding::Undefined) {
                        self.eqtb.set_cs(
                            cid,
                            CsBinding::Primitive(PrimId::LatexNoopZero as u16),
                            false,
                        );
                    }
                }
            }
            "DeclareTextCommand" => {
                let cmd_opt = self.read_definable_cs_arg();
                let _enc = self.read_macro_arg();
                let pcnt = self
                    .try_read_bracket_tokens()
                    .and_then(|t| self.tokens_to_plain_text(&t).trim().parse::<u8>().ok())
                    .unwrap_or(0);
                let opt_def = self.try_read_bracket_tokens();
                let raw_body = self.read_macro_arg();
                if let Some(cid) = cmd_opt {
                    if matches!(self.eqtb.cs(cid), CsBinding::Undefined) {
                        let mid = self.macros.alloc(MacroDef {
                            name: cid,
                            param_count: pcnt,
                            prefix_tokens: Vec::new(),
                            param_delimiters: vec![Vec::new(); pcnt as usize],
                            optional_default: opt_def,
                            long: true,
                            outer: false,
                            protected: false,
                            body: Self::compile_param_slots(&raw_body),
                        });
                        self.eqtb.set_cs(cid, CsBinding::Macro(mid), false);
                    }
                }
            }
            "textcircled" => {
                let arg = self.read_braced_or_word_text();
                let t = arg.trim();
                self.in_hmode_hint = true;
                if let Ok(n) = t.parse::<u32>() {
                    if (1..=20).contains(&n) {
                        if let Some(ch) = char::from_u32(0x2460 + (n - 1)) {
                            return Some(StomachCommand::Char {
                                ch,
                                font: self.eqtb.font(),
                                color_rgba: self.eqtb.color_rgba(),
                                span,
                            });
                        }
                    }
                }
                self.push_tokens(Self::str_to_other_tokens(&format!("({t})"), span));
            }
            "textquotedbl"
            | "textquotesingle"
            | "texttildelow"
            | "texttimes"
            | "textpm"
            | "textdiv"
            | "texteuro"
            | "euro"
            | "textcent"
            | "textyen"
            | "textbrokenbar"
            | "textnumero"
            | "textordfeminine"
            | "textordmasculine" => {
                let ch = match name.as_str() {
                    "textquotedbl" => '"',
                    "textquotesingle" => '\'',
                    "texttildelow" => '~',
                    "texttimes" => '\u{00d7}',
                    "textpm" => '\u{00b1}',
                    "textdiv" => '\u{00f7}',
                    "texteuro" | "euro" => '\u{20ac}',
                    "textcent" => '\u{00a2}',
                    "textyen" => '\u{00a5}',
                    "textbrokenbar" => '\u{00a6}',
                    "textnumero" => '\u{2116}',
                    "textordfeminine" => '\u{00aa}',
                    _ => '\u{00ba}',
                };
                self.in_hmode_hint = true;
                return Some(StomachCommand::Char {
                    ch,
                    font: self.eqtb.font(),
                    color_rgba: self.eqtb.color_rgba(),
                    span,
                });
            }
            "nth" => {
                let _ = self.consume_optional_star();
                let s = self.read_braced_or_word_text();
                let n = s.trim().parse::<i64>().unwrap_or(0);
                let rem100 = n.abs() % 100;
                let suf = if (11..=13).contains(&rem100) {
                    "th"
                } else {
                    match n.abs() % 10 {
                        1 => "st",
                        2 => "nd",
                        3 => "rd",
                        _ => "th",
                    }
                };
                self.in_hmode_hint = true;
                self.push_scantokens_str(
                    &format!("{}$^{{\\mathrm{{{suf}}}}}$", s.trim()),
                    span,
                );
            }
            "faGithub" => self.push_tokens(Self::str_to_other_tokens("[GitHub]", span)),
            "faGlobe" => self.push_tokens(Self::str_to_other_tokens("[Web]", span)),
            "faEnvelope" => self.push_tokens(Self::str_to_other_tokens("[Email]", span)),
            "setul" | "soulregister" => {
                let _ = self.read_macro_arg();
                let _ = self.read_macro_arg();
            }
            "setkeys" => {
                let fam = self.read_macro_arg();
                let kv = self.read_macro_arg();
                self.handle_science_setkeys(&fam, &kv, span);
            }
            "useunder" => {
                let _ = self.read_macro_arg();
                let _ = self.read_macro_arg();
                let _ = self.read_macro_arg();
            }
            "psfrag" => {
                let _ = self.consume_optional_star();
                let _tag = self.read_macro_arg();
                for _ in 0..4 {
                    if self.try_read_bracket_tokens().is_none() {
                        break;
                    }
                }
                let _repl = self.read_macro_arg();
            }
            "lstinputlisting" => {
                let opt_s = self.try_read_raw_lstlisting_brackets().unwrap_or_default();
                let fname = self.read_braced_or_word_text();
                let (caption, _, line_numbers) = self.parse_lstlisting_options(&opt_s);
                let lines = self
                    .lookup_virtual_or_vfs_bytes(fname.trim())
                    .map(|b| {
                        String::from_utf8_lossy(&b)
                            .lines()
                            .map(|l| l.to_string())
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default();
                self.in_hmode_hint = false;
                let (safe_offset, line) = self.current_safe_main_cursor();
                return Some(StomachCommand::CodeBlock {
                    lines,
                    caption,
                    line_numbers,
                    span,
                    safe_offset,
                    line,
                });
            }
            "subfile" => {
                let fname = self.read_braced_or_word_text();
                let clean = fname.trim();
                let cand_tex = if clean.ends_with(".tex") {
                    clean.to_string()
                } else {
                    format!("{clean}.tex")
                };
                if let Some((shown, bytes)) = self
                    .lookup_virtual_or_vfs_bytes(clean)
                    .map(|b| (clean.to_string(), b))
                    .or_else(|| {
                        self.lookup_virtual_or_vfs_bytes(&cand_tex)
                            .map(|b| (cand_tex, b))
                    })
                {
                    let fid = self.register_input_file(&shown);
                    self.push_frame(InputFrame::from_source(fid, bytes, 0, 1));
                }
            }
            "part" | "chapter" | "subparagraph" => {
                self.in_hmode_hint = false;
                let star = self.consume_optional_star();
                let opt_short = self.try_read_bracket_tokens();
                let title_toks = self.read_macro_arg();
                let clean_title_toks = self.strip_label_groups(&title_toks);
                let title_exp = self.expand_token_vec(clean_title_toks);
                let title = self.tokens_to_plain_text(&title_exp).replace('$', "");
                let (level, number) = if name == "subparagraph" {
                    (3, None)
                } else if star {
                    (1, None)
                } else {
                    let n = self.eqtb.count(CountReg::SECTION_NO) + 1;
                    self.eqtb.set_count(CountReg::SECTION_NO, n, true);
                    self.eqtb.set_count(CountReg::SUBSECTION_NO, 0, true);
                    self.eqtb.set_count(CountReg::SUBSUBSECTION_NO, 0, true);
                    let s = n.to_string();
                    self.last_ref_value = s.clone();
                    self.last_ref_kind = if name == "chapter" {
                        String::from("Chapter")
                    } else {
                        String::from("Part")
                    };
                    (1, Some(s))
                };
                let base_sz = Scaled::from_pt_f64(self.base_font_pt.max(8.0));
                let rich_title = self.eval_tokens_to_inlines(title_toks.clone(), base_sz, false, span);
                if !star {
                    let toc_lvl: i8 = match name.as_str() {
                        "part" => -1,
                        "chapter" => 0,
                        _ => 5,
                    };
                    self.record_section_toc_entry(
                        toc_lvl,
                        number.as_deref(),
                        opt_short,
                        title_toks,
                        &title,
                        span,
                    );
                }
                let (safe_offset, line) = self.current_safe_main_cursor();
                return Some(StomachCommand::SectionHeading {
                    level,
                    number,
                    title,
                    rich_title,
                    span,
                    safe_offset,
                    line,
                });
            }
            "sectionfont"
            | "subsectionfont"
            | "subsubsectionfont"
            | "paragraphfont"
            | "subparagraphfont"
            | "allsectionsfont" => {
                let fmt_toks = self.read_macro_arg();
                let mask = match name.as_str() {
                    "sectionfont" => 1 << 0,
                    "subsectionfont" => 1 << 1,
                    "subsubsectionfont" => 1 << 2,
                    "paragraphfont" | "subparagraphfont" => 1 << 3,
                    _ => 0x0F,
                };
                self.apply_section_font_spec_tokens(fmt_toks, mask);
            }
            "phantomsection" => {}
            _ => {
                let _ = self.try_read_bracket_tokens();
                let _ = self.read_macro_arg();
            }
        }
        None
    }

    pub(in crate::vm) fn strip_label_groups(&self, toks: &[Token]) -> Vec<Token> {
        let mut out = Vec::with_capacity(toks.len());
        let mut i = 0usize;
        while i < toks.len() {
            if let TokenKind::ControlSeq(id) = toks[i].kind {
                if self.interner.resolve(id) == "label" {
                    i += 1;
                    while i < toks.len()
                        && matches!(
                            toks[i].kind,
                            TokenKind::Char {
                                cat: CatCode::Space,
                                ..
                            }
                        )
                    {
                        i += 1;
                    }
                    if i < toks.len()
                        && matches!(
                            toks[i].kind,
                            TokenKind::Char {
                                cat: CatCode::BeginGroup,
                                ..
                            }
                        )
                    {
                        let mut depth = 1usize;
                        i += 1;
                        while i < toks.len() && depth > 0 {
                            match toks[i].kind {
                                TokenKind::Char {
                                    cat: CatCode::BeginGroup,
                                    ..
                                } => depth += 1,
                                TokenKind::Char {
                                    cat: CatCode::EndGroup,
                                    ..
                                } => depth -= 1,
                                _ => {}
                            }
                            i += 1;
                        }
                    } else if i < toks.len() {
                        i += 1;
                    }
                    continue;
                }
            }
            out.push(toks[i]);
            i += 1;
        }
        out
    }

    pub(in crate::vm) fn apply_section_font_spec_tokens(&mut self, fmt_toks: Vec<Token>, level_mask: i32) {
        let exp = self.expand_token_vec(fmt_toks);
        let mut has_sf = false;
        let mut has_rm = false;
        for t in &exp {
            if let TokenKind::ControlSeq(id) = t.kind {
                match self.interner.resolve(id) {
                    "sffamily" | "sf" | "textsf" => {
                        has_sf = true;
                        has_rm = false;
                    }
                    "rmfamily" | "rm" | "textrm" => {
                        has_rm = true;
                        has_sf = false;
                    }
                    _ => {}
                }
            }
        }
        if has_sf {
            let cur = self.eqtb.count(super::classes::SECTION_STYLE_REG);
            self.eqtb
                .set_count(super::classes::SECTION_STYLE_REG, cur | level_mask, true);
            let _ = self.select_cmss_font(Scaled::from_pt_int(10), true);
        } else if has_rm {
            let cur = self.eqtb.count(super::classes::SECTION_STYLE_REG);
            self.eqtb
                .set_count(super::classes::SECTION_STYLE_REG, cur & !level_mask, true);
        }
    }

    pub(in crate::vm) fn parse_nfss_size(&mut self, raw: &str) -> Scaled {
        let s = raw.trim();
        if s.is_empty() {
            return Scaled::ZERO;
        }
        if let Ok(pt) = s.parse::<f64>() {
            return Scaled::from_pt_f64(pt);
        }
        self.parse_dimen_from_str(s)
    }

    pub(in crate::vm) fn handle_latex_box_cmd(&mut self, cs_id: CsId, span: SourceSpan) -> Option<StomachCommand> {
        let raw_name = self.interner.resolve(cs_id).to_string();
        let name = if raw_name.starts_with("__ftx_") {
            raw_name
        } else {
            let b = self.bound_prim_name(cs_id);
            if b.is_empty() { raw_name } else { b.to_string() }
        };
        match name.as_str() {
            "mbox" | "text" => {
                self.in_hmode_hint = true;
                if self.peek_is_begin_group() {
                    let seq = self.tokenize_tex_snippet("\\hbox", span);
                    self.push_tokens(seq);
                } else {
                    let body = self.read_macro_arg();
                    let mut seq = self.tokenize_tex_snippet("\\hbox{", span);
                    seq.extend(body);
                    seq.push(Token::new(
                        TokenKind::Char {
                            ch: '}',
                            cat: CatCode::EndGroup,
                        },
                        span,
                    ));
                    self.push_tokens(seq);
                }
                None
            }
            "fbox" => {
                self.in_hmode_hint = true;
                let reg = 3990 + ((self.eqtb.group_level() as usize) % 6);
                let arm_name = format!("__ftx_arm_fbox_{reg}");
                let emit_name = format!("__ftx_emit_fbox_{reg}");
                let arm_id = self.interner.intern(&arm_name);
                let emit_id = self.interner.intern(&emit_name);
                if self.peek_is_begin_group() {
                    self.open_group();
                    self.eqtb.set_cs(
                        arm_id,
                        CsBinding::Primitive(PrimId::LatexBoxCmd as u16),
                        false,
                    );
                    self.eqtb.set_cs(
                        emit_id,
                        CsBinding::Primitive(PrimId::LatexBoxCmd as u16),
                        false,
                    );
                    let mut seq = self.tokenize_tex_snippet("\\afterassignment", span);
                    seq.push(Token::new(TokenKind::ControlSeq(arm_id), span));
                    seq.extend(self.tokenize_tex_snippet(&format!("\\setbox{reg}=\\hbox"), span));
                    self.push_tokens(seq);
                } else {
                    let body = self.read_macro_arg();
                    self.open_group();
                    self.eqtb.set_cs(
                        emit_id,
                        CsBinding::Primitive(PrimId::LatexBoxCmd as u16),
                        false,
                    );
                    let mut seq = self.tokenize_tex_snippet(&format!("\\setbox{reg}=\\hbox{{"), span);
                    seq.extend(body);
                    seq.push(Token::new(
                        TokenKind::Char {
                            ch: '}',
                            cat: CatCode::EndGroup,
                        },
                        span,
                    ));
                    seq.push(Token::new(TokenKind::ControlSeq(emit_id), span));
                    self.push_tokens(seq);
                }
                None
            }
            s if s.starts_with("__ftx_arm_fbox_") => {
                let reg_s = s.trim_start_matches("__ftx_arm_fbox_");
                let emit_id = self.interner.intern(&format!("__ftx_emit_fbox_{reg_s}"));
                self.eqtb
                    .push_aftergroup(Token::new(TokenKind::ControlSeq(emit_id), span));
                None
            }
            s if s.starts_with("__ftx_emit_fbox_") => {
                let reg = s
                    .trim_start_matches("__ftx_emit_fbox_")
                    .parse::<usize>()
                    .unwrap_or(3990);
                let (w, h, d) = self
                    .eqtb
                    .box_reg(reg)
                    .map(|b| (b.width.sp(), b.height.sp(), b.depth.sp()))
                    .unwrap_or((0, 0, 0));
                let sep = self.eqtb.dimen(DimenReg::LATEX_FBOXSEP).sp().max(0);
                let rule = self.eqtb.dimen(DimenReg::LATEX_FBOXRULE).sp().max(0);
                let inner_w = w + 2 * sep;
                let cap_h = h + sep + rule;
                let cap_d = d + sep + rule;
                let tot_v = cap_h + cap_d;
                let snip = format!(
                    "\\lower {cap_d}sp\\hbox{{\\vrule width {rule}sp height {tot_v}sp depth 0sp\\vbox{{\\hrule height {rule}sp width {inner_w}sp\\kern {sep}sp\\hbox{{\\kern {sep}sp\\box{reg}\\kern {sep}sp}}\\kern {sep}sp\\hrule height {rule}sp width {inner_w}sp}}\\vrule width {rule}sp height {tot_v}sp depth 0sp}}}}"
                );
                self.in_hmode_hint = true;
                let seq = self.tokenize_tex_snippet(&snip, span);
                self.push_tokens(seq);
                None
            }
            "makebox" | "framebox" => {
                let width_opt = self.try_read_bracket_tokens();
                let align_opt = self.try_read_bracket_tokens();
                let body = self.read_macro_arg();
                self.in_hmode_hint = true;
                if let Some(wt) = width_opt {
                    let ws = self.tokens_to_serialized_tex(&wt);
                    let w = self.parse_dimen_from_str(&ws);
                    let al = align_opt
                        .map(|t| self.tokens_to_plain_text(&t))
                        .unwrap_or_else(|| "c".into());
                    let mut seq = self.tokenize_tex_snippet(&format!("\\hbox to {}sp{{", w.sp()), span);
                    if !al.contains('l') {
                        seq.extend(self.tokenize_tex_snippet("\\hss ", span));
                    }
                    seq.extend(body);
                    if !al.contains('r') {
                        seq.extend(self.tokenize_tex_snippet("\\hss", span));
                    }
                    seq.push(Token::new(
                        TokenKind::Char {
                            ch: '}',
                            cat: CatCode::EndGroup,
                        },
                        span,
                    ));
                    self.push_tokens(seq);
                } else {
                    let mut seq = self.tokenize_tex_snippet("\\hbox{", span);
                    seq.extend(body);
                    seq.push(Token::new(
                        TokenKind::Char {
                            ch: '}',
                            cat: CatCode::EndGroup,
                        },
                        span,
                    ));
                    self.push_tokens(seq);
                }
                None
            }
            "parbox" => {
                let pos_s = self
                    .try_read_bracket_tokens()
                    .map(|t| self.tokens_to_plain_text(&t))
                    .unwrap_or_default();
                let _ht = self.try_read_bracket_tokens();
                let _inner = self.try_read_bracket_tokens();
                let w_toks = self.read_macro_arg();
                let w_str = self.tokens_to_serialized_tex(&w_toks);
                let w = self.parse_dimen_from_str(&w_str);
                let body = self.read_macro_arg();
                let eff_w = if w.sp() > 0 {
                    w.sp()
                } else {
                    self.eqtb.dimen(DimenReg::HSIZE).sp().max(65_536)
                };
                self.in_hmode_hint = true;
                let restore = format!(
                    "\\hsize={eff_w}sp\\textwidth={eff_w}sp\\columnwidth={eff_w}sp\\linewidth={eff_w}sp\\parindent=0pt\\parskip=0pt\\leftskip=0pt\\rightskip=0pt\\tolerance=9999\\emergencystretch=3em\\noindent "
                );
                if pos_s.contains('t') {
                    let mut seq = self.tokenize_tex_snippet(&format!("{{\\vtop{{{restore}"), span);
                    seq.extend(body);
                    seq.extend(self.tokenize_tex_snippet("\\par}}}}", span));
                    self.push_tokens(seq);
                } else if pos_s.contains('b') {
                    let mut seq = self.tokenize_tex_snippet(&format!("{{\\vbox{{{restore}"), span);
                    seq.extend(body);
                    seq.extend(self.tokenize_tex_snippet("\\par}}}}", span));
                    self.push_tokens(seq);
                } else {
                    let reg = 3980 + ((self.eqtb.group_level() as usize) % 6);
                    let emit_name = format!("__ftx_emit_pbox_{reg}");
                    let emit_id = self.interner.intern(&emit_name);
                    self.open_group();
                    self.eqtb.set_cs(
                        emit_id,
                        CsBinding::Primitive(PrimId::LatexBoxCmd as u16),
                        false,
                    );
                    let mut seq = self.tokenize_tex_snippet(
                        &format!("\\setbox{reg}=\\vbox{{{restore}"),
                        span,
                    );
                    seq.extend(body);
                    seq.extend(self.tokenize_tex_snippet("\\par}", span));
                    seq.push(Token::new(TokenKind::ControlSeq(emit_id), span));
                    self.push_tokens(seq);
                }
                None
            }
            s if s.starts_with("__ftx_emit_pbox_") => {
                let reg = s
                    .trim_start_matches("__ftx_emit_pbox_")
                    .parse::<usize>()
                    .unwrap_or(3980);
                let (h, d) = self
                    .eqtb
                    .box_reg(reg)
                    .map(|b| (b.height.sp(), b.depth.sp()))
                    .unwrap_or((0, 0));
                let axis = Scaled::from_pt_f64(2.5).sp();
                let down = (h - d) / 2 - axis;
                let snip = if down >= 0 {
                    format!("\\lower {down}sp\\box{reg}}}")
                } else {
                    format!("\\raise {}sp\\box{reg}}}", -down)
                };
                self.in_hmode_hint = true;
                let seq = self.tokenize_tex_snippet(&snip, span);
                self.push_tokens(seq);
                None
            }
            "raisebox" => {
                let lift_toks = self.read_macro_arg();
                let _ht = self.try_read_bracket_tokens();
                let _dp = self.try_read_bracket_tokens();
                let body = self.read_macro_arg();
                let lift_s = self.tokens_to_serialized_tex(&lift_toks);
                let lift = self.parse_dimen_from_str(&lift_s);
                let mut seq = self.tokenize_tex_snippet(&format!("\\raise {}sp\\hbox{{", lift.sp()), span);
                seq.extend(body);
                seq.push(Token::new(
                    TokenKind::Char {
                        ch: '}',
                        cat: CatCode::EndGroup,
                    },
                    span,
                ));
                self.in_hmode_hint = true;
                self.push_tokens(seq);
                None
            }
            "centerline" | "leftline" | "rightline" => {
                let body = self.read_macro_arg();
                let mut seq = self.tokenize_tex_snippet("\\hbox to \\hsize{", span);
                if name != "leftline" {
                    seq.extend(self.tokenize_tex_snippet("\\hss ", span));
                }
                seq.extend(body);
                if name != "rightline" {
                    seq.extend(self.tokenize_tex_snippet("\\hss", span));
                }
                seq.push(Token::new(
                    TokenKind::Char {
                        ch: '}',
                        cat: CatCode::EndGroup,
                    },
                    span,
                ));
                self.push_tokens(seq);
                None
            }
            "llap" | "rlap" => {
                let body = self.read_macro_arg();
                let mut seq = self.tokenize_tex_snippet("\\hbox to 0pt{", span);
                if name == "llap" {
                    seq.extend(self.tokenize_tex_snippet("\\hss ", span));
                }
                seq.extend(body);
                if name == "rlap" {
                    seq.extend(self.tokenize_tex_snippet("\\hss", span));
                }
                seq.push(Token::new(
                    TokenKind::Char {
                        ch: '}',
                        cat: CatCode::EndGroup,
                    },
                    span,
                ));
                self.in_hmode_hint = true;
                self.push_tokens(seq);
                None
            }
            "rule" => {
                let lift = self
                    .try_read_bracket_tokens()
                    .map(|t| {
                        let s = self.tokens_to_serialized_tex(&t);
                        self.parse_dimen_from_str(&s)
                    })
                    .unwrap_or(Scaled::ZERO);
                let w_s = self.read_braced_or_word_text();
                let h_s = self.read_braced_or_word_text();
                let w = self.parse_dimen_from_str(&w_s);
                let h = self.parse_dimen_from_str(&h_s);
                self.in_hmode_hint = true;
                Some(StomachCommand::InlineRule {
                    width: w.max(Scaled::ZERO),
                    height: (h + lift).max(Scaled::ZERO),
                    depth: (-lift).max(Scaled::ZERO),
                    color_rgba: self.eqtb.color_rgba(),
                    span,
                })
            }
            "newsavebox" => {
                let target_toks = self.read_macro_arg();
                for t in target_toks {
                    if let Some(id) = self.token_to_definable_cs(t) {
                        let slot = self.alloc_box_reg();
                        self.eqtb.set_cs(id, CsBinding::CharDef(slot as u16), true);
                        self.eqtb.replace_box_reg_in_place(slot, None);
                        break;
                    }
                }
                None
            }
            "sbox" | "savebox" => {
                let box_toks = self.read_macro_arg();
                let (width_opt, align_opt) = if name == "savebox" {
                    (self.try_read_bracket_tokens(), self.try_read_bracket_tokens())
                } else {
                    (None, None)
                };
                let body = self.read_macro_arg();
                let setbox_cs = self.interner.intern("setbox");
                let hbox_cs = self.interner.intern("hbox");
                let lbrace = Token::new(
                    TokenKind::Char {
                        ch: '{',
                        cat: CatCode::BeginGroup,
                    },
                    span,
                );
                let rbrace = Token::new(
                    TokenKind::Char {
                        ch: '}',
                        cat: CatCode::EndGroup,
                    },
                    span,
                );
                let mut seq = Vec::with_capacity(box_toks.len() + body.len() + 16);
                seq.push(Token::new(TokenKind::ControlSeq(setbox_cs), span));
                if box_toks.is_empty() {
                    seq.extend(Self::str_to_other_tokens(
                        &BoxReg::LATEX_SBOX_FALLBACK.to_string(),
                        span,
                    ));
                } else {
                    seq.extend(box_toks);
                }
                seq.push(Token::new(
                    TokenKind::Char {
                        ch: '=',
                        cat: CatCode::Other,
                    },
                    span,
                ));
                if let Some(wt) = width_opt {
                    let ws = self.tokens_to_serialized_tex(&wt);
                    let w = self.parse_dimen_from_str(&ws);
                    let al = align_opt
                        .map(|t| self.tokens_to_plain_text(&t))
                        .unwrap_or_else(|| "c".into());
                    seq.extend(self.tokenize_tex_snippet(&format!("\\hbox to {}sp{{", w.sp()), span));
                    if !al.contains('l') {
                        seq.extend(self.tokenize_tex_snippet("\\hss ", span));
                    }
                    seq.push(lbrace);
                    seq.extend(body);
                    seq.push(rbrace);
                    if !al.contains('r') {
                        seq.extend(self.tokenize_tex_snippet("\\hss", span));
                    }
                    seq.push(rbrace);
                } else {
                    seq.push(Token::new(TokenKind::ControlSeq(hbox_cs), span));
                    seq.push(lbrace);
                    seq.push(lbrace);
                    seq.extend(body);
                    seq.push(rbrace);
                    seq.push(rbrace);
                }
                self.push_tokens(seq);
                None
            }
            "usebox" => {
                let box_toks = self.read_macro_arg();
                let copy_cs = self.interner.intern("copy");
                let relax_cs = self.interner.intern("relax");
                self.in_hmode_hint = true;
                let mut seq = Vec::with_capacity(box_toks.len() + 2);
                seq.push(Token::new(TokenKind::ControlSeq(copy_cs), span));
                if box_toks.is_empty() {
                    seq.extend(Self::str_to_other_tokens(
                        &BoxReg::LATEX_SBOX_FALLBACK.to_string(),
                        span,
                    ));
                } else {
                    seq.extend(box_toks);
                }
                seq.push(Token::new(TokenKind::ControlSeq(relax_cs), span));
                self.push_tokens(seq);
                None
            }
            "smash" => {
                let _ = self.try_read_bracket_tokens();
                let body = self.read_macro_arg();
                self.push_tokens(body);
                None
            }
            "phantom" | "hphantom" | "vphantom" => {
                let body = self.read_macro_arg();
                let keep_w = name != "vphantom";
                let keep_v = name != "hphantom";
                self.emit_phantom_box(keep_w, keep_v, body, span);
                None
            }
            _ => None,
        }
    }

    /// Implements LaTeX `\phantom`, `\hphantom` and `\vphantom` (`latex.ltx` `\makeph@nt` / `\finph@nt`):
    /// typesets `body` inside an `\hbox` stored in `BoxReg::LATEX_PHANTOM_MEASURE`, copies the
    /// requested `(width, height, depth)` onto an empty `\hbox{}` in `BoxReg::LATEX_PHANTOM_OUT`,
    /// and places that invisible box in horizontal mode inside a group so nested phantoms restore
    /// the scratch registers cleanly.
    fn emit_phantom_box(
        &mut self,
        keep_w: bool,
        keep_v: bool,
        body: Vec<Token>,
        span: SourceSpan,
    ) {
        let setbox_cs = self.interner.intern("setbox");
        let hbox_cs = self.interner.intern("hbox");
        let box_cs = self.interner.intern("box");
        let wd_cs = self.interner.intern("wd");
        let ht_cs = self.interner.intern("ht");
        let dp_cs = self.interner.intern("dp");
        let lbrace = Token::new(
            TokenKind::Char {
                ch: '{',
                cat: CatCode::BeginGroup,
            },
            span,
        );
        let rbrace = Token::new(
            TokenKind::Char {
                ch: '}',
                cat: CatCode::EndGroup,
            },
            span,
        );
        let eq_tok = Token::new(
            TokenKind::Char {
                ch: '=',
                cat: CatCode::Other,
            },
            span,
        );
        let m_num = Self::str_to_other_tokens(&BoxReg::LATEX_PHANTOM_MEASURE.to_string(), span);
        let o_num = Self::str_to_other_tokens(&BoxReg::LATEX_PHANTOM_OUT.to_string(), span);

        self.in_hmode_hint = true;
        let mut seq = Vec::with_capacity(body.len() + 48);
        seq.push(lbrace);
        // \setbox<M>=\hbox{{body}}
        seq.push(Token::new(TokenKind::ControlSeq(setbox_cs), span));
        seq.extend_from_slice(&m_num);
        seq.push(eq_tok);
        seq.push(Token::new(TokenKind::ControlSeq(hbox_cs), span));
        seq.push(lbrace);
        seq.push(lbrace);
        seq.extend(body);
        seq.push(rbrace);
        seq.push(rbrace);
        // \setbox<O>=\hbox{}
        seq.push(Token::new(TokenKind::ControlSeq(setbox_cs), span));
        seq.extend_from_slice(&o_num);
        seq.push(eq_tok);
        seq.push(Token::new(TokenKind::ControlSeq(hbox_cs), span));
        seq.push(lbrace);
        seq.push(rbrace);
        if keep_w {
            seq.push(Token::new(TokenKind::ControlSeq(wd_cs), span));
            seq.extend_from_slice(&o_num);
            seq.push(eq_tok);
            seq.push(Token::new(TokenKind::ControlSeq(wd_cs), span));
            seq.extend_from_slice(&m_num);
        }
        if keep_v {
            seq.push(Token::new(TokenKind::ControlSeq(ht_cs), span));
            seq.extend_from_slice(&o_num);
            seq.push(eq_tok);
            seq.push(Token::new(TokenKind::ControlSeq(ht_cs), span));
            seq.extend_from_slice(&m_num);
            seq.push(Token::new(TokenKind::ControlSeq(dp_cs), span));
            seq.extend_from_slice(&o_num);
            seq.push(eq_tok);
            seq.push(Token::new(TokenKind::ControlSeq(dp_cs), span));
            seq.extend_from_slice(&m_num);
        }
        // \box<O>}
        seq.push(Token::new(TokenKind::ControlSeq(box_cs), span));
        seq.extend(o_num);
        seq.push(rbrace);
        self.push_tokens(seq);
    }
}
