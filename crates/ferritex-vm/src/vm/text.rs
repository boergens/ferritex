//! Conversions between token lists and text: `\meaning`, printing control sequences, plain-text views.

use super::*;

impl<'a> TexVm<'a> {
    /// The name TeX prints for a control sequence (`frozen_relax` prints as `relax`,
    /// `frozen_fi` as `fi`).
    pub(in crate::vm) fn cs_print_name(&self, id: CsId) -> &str {
        if id == self.frozen_relax_cs {
            return "relax";
        }
        let name = self.interner.resolve(id);
        name.strip_prefix("\x01frozen_").unwrap_or(name)
    }

    pub(in crate::vm) fn control_sequence_name(&self, tok: &Token) -> Option<String> {
        if let TokenKind::ControlSeq(id) = tok.kind {
            if let Some(active_ch) = self.interner.resolve_active_char(id) {
                return Some(active_ch.to_string());
            }
            return Some(self.sprint_cs(id));
        }
        None
    }

    /// tex.web §263 sprint_cs: a control sequence's name with the escape character; the
    /// empty name (null_cs) prints as `\csname\endcsname`.
    pub(in crate::vm) fn sprint_cs(&self, id: CsId) -> String {
        let esc = self.escape_prefix_str();
        let name = self.cs_print_name(id);
        if name.is_empty() {
            format!("{esc}csname{esc}endcsname")
        } else {
            format!("{esc}{name}")
        }
    }

    pub(in crate::vm) fn stringify_token(&self, tok: Token, span: SourceSpan) -> Vec<Token> {
        match tok.kind {
            TokenKind::ControlSeq(id) => {
                if let Some(active_ch) = self.interner.resolve_active_char(id) {
                    return Self::str_to_other_tokens(&active_ch.to_string(), span);
                }
                Self::str_to_other_tokens(&self.sprint_cs(id), span)
            }
            TokenKind::Char { ch, .. } => Self::str_to_other_tokens(&ch.to_string(), span),
            TokenKind::ParamSlot(n) => Self::str_to_other_tokens(&format!("#{n}"), span),
        }
    }

    pub(in crate::vm) fn escape_prefix_str(&self) -> String {
        let esc = self.eqtb.count(CountReg::ESCAPE_CHAR);
        if (0..=255).contains(&esc) {
            ((esc as u8) as char).to_string()
        } else {
            String::new()
        }
    }

    /// Knuth TeX82 §296 `\meaning` formatter (`"macro:->..."`, `"long macro:#1->..."`, `"undefined"`, etc.).
    pub(in crate::vm) fn format_meaning(&mut self, tok: Token) -> String {
        let esc = self.escape_prefix_str();
        let cs_opt = match tok.kind {
            TokenKind::ControlSeq(id) if id == self.noexpand_marker_cs => {
                return format!("{esc}relax");
            }
            TokenKind::ControlSeq(id) => Some(id),
            TokenKind::Char {
                ch,
                cat: CatCode::Active,
            } => Some(self.interner.intern_active(ch)),
            TokenKind::Char { ch, cat } => return Self::format_char_meaning(ch, cat),
            TokenKind::ParamSlot(n) => return format!("macro parameter character #{n}"),
        };

        let id = cs_opt.unwrap();
        // Registers print as `\count23`; internal parameters print their own name (tex.web
        // §237 print_param, §247, §224). Register slots are mapped by `eqtb::reg_slot`.
        let reg_meaning = |kind: &str, table: &[(&'static str, usize)], v: u16| -> String {
            match slot_reg(v as usize) {
                Some(n) => format!("{esc}{kind}{n}"),
                None => match table.iter().find(|&&(_, reg)| reg == v as usize) {
                    Some(&(name, _)) => format!("{esc}{name}"),
                    None => format!("{esc}{kind}{v}"),
                },
            }
        };
        match self.eqtb.cs(id) {
            CsBinding::Undefined => String::from("undefined"),
            CsBinding::LetChar(ch, cat) => Self::format_char_meaning(ch, cat),
            CsBinding::Primitive(v) if PrimId::from_u16(v) == Some(PrimId::NullFont) => {
                String::from("select font nullfont")
            }
            CsBinding::Primitive(v) => {
                let mut s = match prim_name(v) {
                    Some(name) => format!("{esc}{name}"),
                    None => format!("{esc}{}", self.interner.resolve(id)),
                };
                // tex.web §296: a mark primitive also shows the current mark text.
                if matches!(
                    PrimId::from_u16(v),
                    Some(PrimId::TopMark | PrimId::FirstMark | PrimId::BotMark)
                ) {
                    s.push(':');
                    let mark = self.marks_store.get(&0).cloned().unwrap_or_default();
                    s.push_str(&self.tokens_to_serialized_tex(&mark));
                }
                s
            }
            CsBinding::CharDef(v) => format!("{esc}char\"{v:X}"),
            CsBinding::MathCharDef(v) => format!("{esc}mathchar\"{v:X}"),
            CsBinding::CountDef(v) => reg_meaning("count", COUNT_PARAMS, v),
            CsBinding::DimenDef(v) => reg_meaning("dimen", DIMEN_PARAMS, v),
            CsBinding::SkipDef(v) => reg_meaning("skip", SKIP_PARAMS, v),
            CsBinding::MuskipDef(v) => reg_meaning("muskip", MUSKIP_PARAMS, v),
            CsBinding::ToksDef(v) => reg_meaning("toks", TOKS_PARAMS, v),
            CsBinding::FontDef(slot) => {
                // tex.web §1261: "select font <name>[ at <size>pt]".
                let fk = self.fonts.slot_font_key(slot);
                let mut s = format!("select font {}", self.fonts.slot_tfm_name(slot));
                let ds = self.fonts.tfm_for_key(fk).design_size();
                if fk.size_sp.sp() > 0 && fk.size_sp != ds {
                    s.push_str(" at ");
                    ferritex_core::scaled::print_scaled(&mut s, fk.size_sp.sp());
                    s.push_str("pt");
                }
                s
            }
            CsBinding::Macro(mid) => {
                let mdef = self.macros.get(mid).clone();
                // tex.web §1295 / e-TeX: `\protected\long\outer macro:`.
                let mut out = String::new();
                if mdef.protected {
                    out.push_str(&esc);
                    out.push_str("protected");
                }
                if mdef.long {
                    out.push_str(&esc);
                    out.push_str("long");
                }
                if mdef.outer {
                    out.push_str(&esc);
                    out.push_str("outer");
                }
                if mdef.protected || mdef.long || mdef.outer {
                    out.push(' ');
                }
                out.push_str("macro:");
                out.push_str(&self.macro_text(&mdef));
                out
            }
        }
    }

    pub(in crate::vm) fn format_char_meaning(ch: char, cat: CatCode) -> String {
        match cat {
            CatCode::BeginGroup => format!("begin-group character {ch}"),
            CatCode::EndGroup => format!("end-group character {ch}"),
            CatCode::MathShift => format!("math shift character {ch}"),
            CatCode::AlignTab => format!("alignment tab character {ch}"),
            CatCode::Param => format!("macro parameter character {ch}"),
            CatCode::Superscript => format!("superscript character {ch}"),
            CatCode::Subscript => format!("subscript character {ch}"),
            CatCode::Space => String::from("blank space  "),
            CatCode::Letter => format!("the letter {ch}"),
            _ => format!("the character {ch}"),
        }
    }

    /// Serializes a token list using TeX's `\detokenize` / `\scantokens` / `\write` rules
    /// (preserving braces, doubling `#`, using `\escapechar`, and adding a trailing space after control words).
    pub(in crate::vm) fn tokens_to_serialized_tex(&self, tokens: &[Token]) -> String {
        let esc = self.escape_prefix_str();
        let mut out = String::with_capacity(tokens.len() * 2);
        let mut i = 0usize;
        while i < tokens.len() {
            let tok = tokens[i];
            i += 1;
            match tok.kind {
                TokenKind::ControlSeq(id) if id == self.noexpand_marker_cs => {
                    continue;
                }
                TokenKind::ControlSeq(id) => {
                    // tex.web §262 print_cs.
                    if let Some(ac) = self.interner.resolve_active_char(id) {
                        out.push(ac);
                    } else {
                        let name = self.cs_print_name(id);
                        out.push_str(&esc);
                        if name.is_empty() {
                            out.push_str("csname");
                            out.push_str(&esc);
                            out.push_str("endcsname");
                        } else {
                            out.push_str(name);
                        }
                        let is_control_word = name.is_empty()
                            || name.chars().count() > 1
                            || name
                                .chars()
                                .next()
                                .map_or(false, |c| self.eqtb.catcode(c) == CatCode::Letter);
                        if is_control_word {
                            out.push(' ');
                        }
                    }
                }
                TokenKind::Char {
                    ch,
                    cat: CatCode::Param,
                } => {
                    out.push(ch);
                    out.push(ch);
                }
                TokenKind::Char { ch, .. } => out.push(ch),
                TokenKind::ParamSlot(n) => {
                    out.push('#');
                    out.push((b'0' + n) as char);
                }
            }
        }
        out
    }

    /// scan_toks(false, true) followed by token_show (`\message`, `\special`, pdfTeX's
    /// string primitives): the closing brace is found during expansion.
    pub(in crate::vm) fn read_expanded_general_string(&mut self) -> String {
        let exp = self.scan_toks_expanded();
        self.tokens_to_serialized_tex(&exp)
    }

    pub(in crate::vm) fn str_to_other_tokens(s: &str, span: SourceSpan) -> Vec<Token> {
        s.chars()
            .map(|ch| {
                let cat = if ch == ' ' {
                    CatCode::Space
                } else {
                    CatCode::Other
                };
                Token::new(TokenKind::Char { ch, cat }, span)
            })
            .collect()
    }

    pub(in crate::vm) fn str_to_tokens(s: &str, span: SourceSpan) -> Vec<Token> {
        s.chars()
            .map(|ch| {
                let cat = if ch == ' ' {
                    CatCode::Space
                } else if ch.is_ascii_alphabetic() {
                    CatCode::Letter
                } else {
                    CatCode::Other
                };
                Token::new(TokenKind::Char { ch, cat }, span)
            })
            .collect()
    }

    pub(in crate::vm) fn tokens_to_plain_text(&self, tokens: &[Token]) -> String {
        let mut s = String::new();
        let mut i = 0usize;
        while i < tokens.len() {
            let tok = tokens[i];
            i += 1;
            match tok.kind {
                TokenKind::Char { ch, cat } => {
                    if !matches!(cat, CatCode::BeginGroup | CatCode::EndGroup) {
                        s.push(ch);
                    }
                }
                TokenKind::ControlSeq(id) => {
                    let name = self.interner.resolve(id);
                    match name {
                        "TeX" => s.push_str("TeX"),
                        "LaTeX" => s.push_str("LaTeX"),
                        "\\" => s.push('\n'),
                        // \and: the title layout starts a new author tabular here.
                        "and" => s.push('\u{1F}'),
                        " " | "," | ";" | "quad" | "qquad" | "enspace" => s.push(' '),
                        "%" | "$" | "&" | "#" | "_" | "{" | "}" => s.push_str(name),
                        "aa" => s.push('\u{00e5}'),
                        "AA" => s.push('\u{00c5}'),
                        "ae" => s.push_str("\u{00e6}"),
                        "AE" => s.push_str("\u{00c6}"),
                        "oe" => s.push_str("\u{0153}"),
                        "OE" => s.push_str("\u{0152}"),
                        "o" => s.push('\u{00f8}'),
                        "O" => s.push('\u{00d8}'),
                        "l" => s.push('\u{0142}'),
                        "L" => s.push('\u{0141}'),
                        "ss" => s.push('\u{00df}'),
                        "i" => s.push('\u{0131}'),
                        "j" => s.push('\u{0237}'),
                        "alpha" => s.push('\u{03b1}'),
                        "beta" => s.push('\u{03b2}'),
                        "gamma" => s.push('\u{03b3}'),
                        "delta" => s.push('\u{03b4}'),
                        "epsilon" | "varepsilon" => s.push('\u{03b5}'),
                        "zeta" => s.push('\u{03b6}'),
                        "eta" => s.push('\u{03b7}'),
                        "theta" | "vartheta" => s.push('\u{03b8}'),
                        "iota" => s.push('\u{03b9}'),
                        "kappa" => s.push('\u{03ba}'),
                        "lambda" => s.push('\u{03bb}'),
                        "mu" => s.push('\u{03bc}'),
                        "nu" => s.push('\u{03bd}'),
                        "xi" => s.push('\u{03be}'),
                        "pi" | "varpi" => s.push('\u{03c0}'),
                        "rho" | "varrho" => s.push('\u{03c1}'),
                        "sigma" | "varsigma" => s.push('\u{03c3}'),
                        "tau" => s.push('\u{03c4}'),
                        "upsilon" => s.push('\u{03c5}'),
                        "phi" | "varphi" => s.push('\u{03c6}'),
                        "chi" => s.push('\u{03c7}'),
                        "psi" => s.push('\u{03c8}'),
                        "omega" => s.push('\u{03c9}'),
                        "Gamma" => s.push('\u{0393}'),
                        "Delta" => s.push('\u{0394}'),
                        "Theta" => s.push('\u{0398}'),
                        "Lambda" => s.push('\u{039b}'),
                        "Xi" => s.push('\u{039e}'),
                        "Pi" => s.push('\u{03a0}'),
                        "Sigma" => s.push('\u{03a3}'),
                        "Upsilon" => s.push('\u{03a5}'),
                        "Phi" => s.push('\u{03a6}'),
                        "Psi" => s.push('\u{03a8}'),
                        "Omega" => s.push('\u{03a9}'),
                        "dagger" | "dag" => s.push('\u{2020}'),
                        "ddagger" | "ddag" => s.push('\u{2021}'),
                        "ast" | "star" => s.push('*'),
                        "in" => s.push('\u{2208}'),
                        "notin" => s.push('\u{2209}'),
                        "leq" | "le" | "leqslant" => s.push('\u{2264}'),
                        "geq" | "ge" | "geqslant" => s.push('\u{2265}'),
                        "neq" | "ne" => s.push('\u{2260}'),
                        "approx" => s.push('\u{2248}'),
                        "sim" => s.push('\u{223c}'),
                        "equiv" => s.push('\u{2261}'),
                        "times" => s.push('\u{00d7}'),
                        "cdot" => s.push('\u{00b7}'),
                        "pm" => s.push('\u{00b1}'),
                        "infty" => s.push('\u{221e}'),
                        "to" | "rightarrow" | "longrightarrow" | "xrightarrow" => s.push('\u{2192}'),
                        "leftarrow" | "longleftarrow" | "xleftarrow" => s.push('\u{2190}'),
                        "Rightarrow" | "Longrightarrow" | "implies" => s.push('\u{21d2}'),
                        "Leftrightarrow" | "Longleftrightarrow" | "iff" => s.push('\u{21d4}'),
                        "sum" => s.push('\u{2211}'),
                        "prod" => s.push('\u{220f}'),
                        "int" => s.push('\u{222b}'),
                        "partial" => s.push('\u{2202}'),
                        "nabla" => s.push('\u{2207}'),
                        "forall" => s.push('\u{2200}'),
                        "exists" => s.push('\u{2203}'),
                        "subset" => s.push('\u{2282}'),
                        "subseteq" => s.push('\u{2286}'),
                        "cup" => s.push('\u{222a}'),
                        "cap" => s.push('\u{2229}'),
                        "ell" => s.push('\u{2113}'),
                        "Box" | "square" => s.push('\u{25a1}'),
                        "checkmark" => s.push('\u{2713}'),
                        "ldots" | "dots" | "hdots" | "cdots" => s.push_str("..."),
                        "guillemotleft" | "guillemetleft" => s.push('\u{00ab}'),
                        "guillemotright" | "guillemetright" => s.push('\u{00bb}'),
                        "'" | "`" | "\"" | "^" | "~" | "=" | "H" | "v" | "u" | "c" | "." | "d"
                        | "b" | "k" | "r" | "t" => {
                            let mut base_ch = ' ';
                            while i < tokens.len() {
                                match tokens[i].kind {
                                    TokenKind::Char {
                                        cat: CatCode::BeginGroup | CatCode::Space,
                                        ..
                                    } => {
                                        i += 1;
                                    }
                                    TokenKind::Char {
                                        cat: CatCode::EndGroup,
                                        ..
                                    } => {
                                        i += 1;
                                        break;
                                    }
                                    TokenKind::Char { ch, .. } => {
                                        base_ch = ch;
                                        i += 1;
                                        if i < tokens.len()
                                            && matches!(
                                                tokens[i].kind,
                                                TokenKind::Char {
                                                    cat: CatCode::EndGroup,
                                                    ..
                                                }
                                            )
                                        {
                                            i += 1;
                                        }
                                        break;
                                    }
                                    _ => break,
                                }
                            }
                            s.push(apply_latex_accent(name, base_ch));
                        }
                        _ => match self.eqtb.cs(id) {
                            CsBinding::CharDef(c) if c < 128 => s.push((c as u8) as char),
                            _ => {}
                        },
                    }
                }
                TokenKind::ParamSlot(_) => {}
            }
        }
        s
    }

    pub(in crate::vm) fn read_braced_or_word_text(&mut self) -> String {
        let toks = self.read_braced_expanded_tokens();
        self.tokens_to_plain_text(&toks)
    }
}
