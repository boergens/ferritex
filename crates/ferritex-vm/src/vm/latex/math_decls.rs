//! `\DeclareMathOperator`, paired delimiters, theorem declarations and QED.

use crate::vm::*;

impl<'a> TexVm<'a> {
    /// `dispatch_primitive` for `PrimId::DeclareMathOperator`.
    pub(in crate::vm) fn prim_declare_math_operator(&mut self, span: SourceSpan) -> Option<StomachCommand> {
        let star = self.consume_optional_star();
        let mut target_cs = None;
        while let Some(tok) = self.next_raw_token() {
            match tok.kind {
                TokenKind::Char {
                    cat: CatCode::Space,
                    ..
                } => continue,
                TokenKind::Char {
                    cat: CatCode::BeginGroup,
                    ..
                } => {
                    let grp = self.read_balanced_group_already_opened();
                    for t in grp {
                        if let Some(id) = self.token_to_definable_cs(t) {
                            target_cs = Some(id);
                            break;
                        }
                    }
                    break;
                }
                _ => {
                    target_cs = self.token_to_definable_cs(tok);
                    break;
                }
            }
        }
        let op_toks = self.read_macro_arg();
        if let Some(name_id) = target_cs {
            let op_cs = self
                .interner
                .intern(if star { "operatorname*" } else { "operatorname" });
            let mut body = Vec::with_capacity(op_toks.len() + 3);
            body.push(Token::new(TokenKind::ControlSeq(op_cs), span));
            body.push(Token::new(
                TokenKind::Char {
                    ch: '{',
                    cat: CatCode::BeginGroup,
                },
                span,
            ));
            body.extend(op_toks);
            body.push(Token::new(
                TokenKind::Char {
                    ch: '}',
                    cat: CatCode::EndGroup,
                },
                span,
            ));
            let mid = self.macros.alloc(MacroDef {
                name: name_id,
                param_count: 0,
                prefix_tokens: Vec::new(),
                param_delimiters: Vec::new(),
                optional_default: None,
                long: false,
                outer: false,
                protected: false,
                body,
            });
            self.eqtb.set_cs(name_id, CsBinding::Macro(mid), true);
            self.maybe_collect_macros();
        }
        None
    }

    /// `dispatch_primitive` for `PrimId::NewTheorem`.
    pub(in crate::vm) fn prim_new_theorem(&mut self) -> Option<StomachCommand> {
        let star = self.consume_optional_star();
        let env_name = self.read_braced_or_word_text().trim().to_string();
        let shared_opt = self
            .try_read_bracket_tokens()
            .map(|t| self.tokens_to_plain_text(&t).trim().to_string());
        let title = self.read_braced_or_word_text().trim().to_string();
        let within_opt = self
            .try_read_bracket_tokens()
            .map(|t| self.tokens_to_plain_text(&t).trim().to_string());

        let (counter_reg, within_section) = if let Some(shared) = shared_opt {
            if let Some(existing) = self.theorem_defs.get(&shared) {
                (existing.counter_reg, existing.within_section)
            } else {
                (CountReg::THEOREM_NO, false)
            }
        } else {
            let reg = if self.next_custom_counter < CountReg::CUSTOM_COUNTER_LIMIT {
                let r = self.next_custom_counter;
                self.next_custom_counter += 1;
                r
            } else {
                CountReg::THEOREM_NO
            };
            let within_sec = within_opt.as_deref() == Some("section");
            (reg, within_sec)
        };

        let italic_body = self.theorem_style == TheoremStyleKind::Plain;
        self.theorem_defs.insert(
            env_name,
            TheoremEnvSpec {
                title,
                numbered: !star,
                counter_reg,
                within_section,
                italic_body,
            },
        );
        None
    }

    /// `dispatch_primitive` for `PrimId::DeclarePairedDelimiter`.
    pub(in crate::vm) fn prim_declare_paired_delimiter(&mut self, cs_id: CsId, span: SourceSpan) -> Option<StomachCommand> {
        let is_x = self.bound_prim_name(cs_id).ends_with('X');
        let target_toks = self.read_macro_arg();
        let mut target_id = None;
        for t in target_toks {
            if let Some(id) = self.token_to_definable_cs(t) {
                target_id = Some(id);
                break;
            }
        }
        let param_count = if is_x {
            self.try_read_bracket_tokens()
                .and_then(|t| self.tokens_to_plain_text(&t).trim().parse::<u8>().ok())
                .unwrap_or(1)
        } else {
            1
        };
        let l_delim = self.read_macro_arg();
        let r_delim = self.read_macro_arg();
        let inner_body = if is_x {
            self.read_macro_arg()
        } else {
            vec![Token::new(TokenKind::ParamSlot(1), span)]
        };
        if let Some(name_id) = target_id {
            let mut raw = Vec::new();
            raw.extend(l_delim);
            raw.extend(inner_body);
            raw.extend(r_delim);
            let body = Self::compile_param_slots(&raw);
            let mid = self.macros.alloc(MacroDef {
                name: name_id,
                param_count,
                prefix_tokens: Vec::new(),
                param_delimiters: vec![Vec::new(); param_count as usize],
                optional_default: None,
                long: false,
                outer: false,
                protected: false,
                body,
            });
            self.eqtb.set_cs(name_id, CsBinding::Macro(mid), true);
            self.maybe_collect_macros();
        }
        None
    }

    /// `dispatch_primitive` for `PrimId::QedCmd`.
    pub(in crate::vm) fn prim_qed_cmd(&mut self, cs_id: CsId, span: SourceSpan) -> Option<StomachCommand> {
        let name = self.bound_prim_name(cs_id).to_string();
        match name.as_str() {
            "qed" => {
                let snip = if self.in_math {
                    "\\square"
                } else {
                    "\\hfill $\\square$"
                };
                let toks = self.tokenize_tex_snippet(snip, span);
                self.push_tokens(toks);
            }
            "qedhere" => {
                let snip = if self.in_math { "\\square" } else { "$\\square$" };
                let toks = self.tokenize_tex_snippet(snip, span);
                self.push_tokens(toks);
            }
            "smartqed" => {}
            "FloatBarrier" | "@fb@secFB" => {
                self.in_hmode_hint = false;
                return Some(StomachCommand::EndFloat {
                    glue: GlueSpec::fixed(Scaled::from_sp(-4242)),
                    bottom_rule: false,
                    span,
                });
            }
            "shortstack" => {
                let pos_opt = self
                    .try_read_bracket_tokens()
                    .map(|t| self.tokens_to_plain_text(&t).trim().to_string())
                    .unwrap_or_else(|| String::from("c"));
                let body = self.read_macro_arg();
                // Split `body` at top-level `\\` / `\cr` / `\newline` and build a TeX `\vbox`
                // with `\lineskip 3pt` (`latex.ltx` `\@ishortstack`: `\vbox{\baselineskip-1pt\lineskip 3pt...}`).
                let mut rows: Vec<Vec<Token>> = vec![Vec::new()];
                let mut d = 0i32;
                let mut bi = 0usize;
                while bi < body.len() {
                    let t = body[bi];
                    bi += 1;
                    match t.kind {
                        TokenKind::Char {
                            cat: CatCode::BeginGroup,
                            ..
                        } => {
                            d += 1;
                            rows.last_mut().unwrap().push(t);
                        }
                        TokenKind::Char {
                            cat: CatCode::EndGroup,
                            ..
                        } => {
                            d = (d - 1).max(0);
                            rows.last_mut().unwrap().push(t);
                        }
                        TokenKind::ControlSeq(cid)
                            if d == 0
                                && matches!(self.interner.resolve(cid), "\\" | "cr" | "newline") =>
                        {
                            // Skip optional `*` and `[<dimen>]` after `\\`
                            while bi < body.len()
                                && matches!(
                                    body[bi].kind,
                                    TokenKind::Char {
                                        cat: CatCode::Space,
                                        ..
                                    }
                                )
                            {
                                bi += 1;
                            }
                            if bi < body.len()
                                && matches!(body[bi].kind, TokenKind::Char { ch: '*', .. })
                            {
                                bi += 1;
                            }
                            if bi < body.len()
                                && matches!(body[bi].kind, TokenKind::Char { ch: '[', .. })
                            {
                                while bi < body.len() {
                                    let t2 = body[bi];
                                    bi += 1;
                                    if matches!(t2.kind, TokenKind::Char { ch: ']', .. }) {
                                        break;
                                    }
                                }
                            }
                            rows.push(Vec::new());
                        }
                        _ => rows.last_mut().unwrap().push(t),
                    }
                }
                let align_ch = pos_opt.chars().next().unwrap_or('c');
                let mut out = self.tokenize_tex_snippet("{\\dimen0=0pt ", span);
                for r in &rows {
                    out.extend(self.tokenize_tex_snippet("\\setbox0=\\hbox{", span));
                    out.extend(r.iter().copied());
                    out.extend(
                        self.tokenize_tex_snippet("}\\ifdim \\wd0>\\dimen0 \\dimen0=\\wd0\\fi ", span),
                    );
                }
                out.extend(self.tokenize_tex_snippet(
                    "\\vbox{\\baselineskip -1pt\\lineskip 3pt\\lineskiplimit 16383pt",
                    span,
                ));
                for r in rows {
                    out.extend(self.tokenize_tex_snippet("\\hbox to \\dimen0{", span));
                    if align_ch != 'l' {
                        out.extend(self.tokenize_tex_snippet("\\hss ", span));
                    }
                    out.extend(r);
                    if align_ch != 'r' {
                        out.extend(self.tokenize_tex_snippet("\\hss ", span));
                    }
                    out.extend(self.tokenize_tex_snippet("}", span));
                }
                out.extend(self.tokenize_tex_snippet("}}", span));
                self.in_hmode_hint = true;
                self.push_tokens(out);
            }
            "ding" => {
                let n_s = self.read_braced_or_word_text();
                let n = n_s.trim().parse::<u32>().unwrap_or(0);
                let sym = match n {
                    51 | 52 => "\u{2713}",
                    53..=56 => "\u{2717}",
                    72 | 73 => "\u{2605}",
                    108 => "\u{25cf}",
                    109 => "\u{25cb}",
                    110 => "\u{25a0}",
                    115 => "\u{25b2}",
                    116 => "\u{25bc}",
                    117 => "\u{25c6}",
                    172..=181 => {
                        let c = char::from_u32(0x2460 + (n - 172)).unwrap_or('*');
                        self.in_hmode_hint = true;
                        return Some(StomachCommand::Char {
                            ch: c,
                            font: self.eqtb.font(),
                            color_rgba: self.eqtb.color_rgba(),
                            span,
                        });
                    }
                    182..=191 => {
                        let c = char::from_u32(0x2776 + (n - 182)).unwrap_or('*');
                        self.in_hmode_hint = true;
                        return Some(StomachCommand::Char {
                            ch: c,
                            font: self.eqtb.font(),
                            color_rgba: self.eqtb.color_rgba(),
                            span,
                        });
                    }
                    _ => "*",
                };
                self.push_tokens(Self::str_to_other_tokens(sym, span));
            }
            "nicefrac" | "sfrac" => {
                let _ = self.try_read_bracket_tokens();
                let num = self.read_macro_arg();
                let den = self.read_macro_arg();
                let mut out = self.tokenize_tex_snippet("$\\nicefrac{", span);
                out.extend(num);
                out.extend(self.tokenize_tex_snippet("}{", span));
                out.extend(den);
                out.extend(self.tokenize_tex_snippet("}$", span));
                self.push_tokens(out);
            }
            "import" | "subimport" => {
                let _ = self.consume_optional_star();
                let dir = self.read_braced_or_word_text();
                let file = self.read_braced_or_word_text();
                let d = dir.trim().trim_start_matches("./").trim_end_matches('/');
                let f = file.trim().trim_start_matches('/');
                if !d.is_empty() && d != "." {
                    let gp = format!("{d}/");
                    if !self.graphics_paths.contains(&gp) {
                        self.graphics_paths.push(gp);
                    }
                }
                let joined = if d.is_empty() || d == "." {
                    f.to_string()
                } else {
                    format!("{d}/{f}")
                };
                if let Some(bytes) = self.lookup_virtual_or_vfs_bytes(&joined) {
                    let has_ext =
                        joined.rsplit('/').next().map_or(false, |b| b.contains('.'));
                    let shown = if has_ext {
                        joined
                    } else {
                        format!("{joined}.tex")
                    };
                    let fid = self.register_input_file(&shown);
                    self.push_frame(InputFrame::from_source(fid, bytes, 0, 1));
                }
            }
            _ => {}
        }
        None
    }

    pub(in crate::vm) fn handle_wave3_theorem_cmd(
        &mut self,
        cs_id: CsId,
        span: SourceSpan,
    ) -> Option<StomachCommand> {
        let name = self.bound_prim_name(cs_id).to_string();
        match name.as_str() {
            "newtheoremstyle" => {
                for _ in 0..9 {
                    let _ = self.read_macro_arg();
                }
                self.approximate(span, "\\newtheoremstyle: custom theorem style ignored");
            }
            "declaretheoremstyle" => {
                let _ = self.try_read_bracket_tokens();
                let _ = self.read_macro_arg();
                let _ = self.try_read_bracket_tokens();
                self.approximate(span, "\\declaretheoremstyle: custom theorem style ignored");
            }
            "declaretheorem" => {
                let opts1 = self
                    .try_read_bracket_tokens()
                    .map(|t| self.tokens_to_plain_text(&t))
                    .unwrap_or_default();
                let env_name = self.read_braced_or_word_text().trim().to_string();
                let opts2 = self
                    .try_read_bracket_tokens()
                    .map(|t| self.tokens_to_plain_text(&t))
                    .unwrap_or_default();
                let opts = format!("{opts1},{opts2}");
                let mut title = {
                    let mut c = env_name.chars();
                    match c.next() {
                        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
                        None => String::from("Theorem"),
                    }
                };
                let mut numbered = true;
                let mut within_section = false;
                let mut italic_body = true;
                for kv in opts.split(',') {
                    let item = kv.trim();
                    if item == "numbered=no" || item == "numbered=false" {
                        numbered = false;
                    } else if let Some((k, v)) = item.split_once('=') {
                        let kt = k.trim();
                        let vt = v.trim().trim_matches(|c| c == '{' || c == '}');
                        match kt {
                            "name" | "title" => title = vt.to_string(),
                            "numberwithin" | "within" | "parent" => {
                                within_section = vt == "section";
                            }
                            "style" => {
                                italic_body = !matches!(vt, "definition" | "remark");
                            }
                            _ => {}
                        }
                    }
                }
                let reg = if self.next_custom_counter < CountReg::CUSTOM_COUNTER_LIMIT {
                    let r = self.next_custom_counter;
                    self.next_custom_counter += 1;
                    r
                } else {
                    CountReg::THEOREM_NO
                };
                if !env_name.is_empty() {
                    self.theorem_defs.insert(
                        env_name,
                        TheoremEnvSpec {
                            title,
                            numbered,
                            counter_reg: reg,
                            within_section,
                            italic_body,
                        },
                    );
                }
            }
            "newmdtheoremenv" | "newframedtheorem" => {
                let _ = self.try_read_bracket_tokens();
                self.approximate(span, format!("\\{name}: frame/shading options ignored"));
                let nt_id = self.interner.intern("newtheorem");
                return self.dispatch_primitive(PrimId::NewTheorem, nt_id, span);
            }
            "newdefinition" => {
                let prev = self.theorem_style;
                self.theorem_style = TheoremStyleKind::Definition;
                let nt_id = self.interner.intern("newtheorem");
                let r = self.dispatch_primitive(PrimId::NewTheorem, nt_id, span);
                self.theorem_style = prev;
                return r;
            }
            "newproof" => {
                let _ = self.consume_optional_star();
                let env_name = self.read_braced_or_word_text().trim().to_string();
                let title = self.read_braced_or_word_text().trim().to_string();
                let _qed = self.try_read_bracket_tokens();
                if !env_name.is_empty() {
                    self.theorem_defs.insert(
                        env_name,
                        TheoremEnvSpec {
                            title,
                            numbered: false,
                            counter_reg: CountReg::THEOREM_NO,
                            within_section: false,
                            italic_body: false,
                        },
                    );
                }
            }
            "spnewtheorem" => {
                let star = self.consume_optional_star();
                let env_name = self.read_braced_or_word_text().trim().to_string();
                let shared = self.try_read_bracket_tokens();
                if shared.is_some() {
                    self.approximate(span, "\\spnewtheorem: shared counter ignored");
                }
                let title = self.read_braced_or_word_text().trim().to_string();
                let within_opt = self
                    .try_read_bracket_tokens()
                    .map(|t| self.tokens_to_plain_text(&t));
                let _cap_font = self.read_macro_arg();
                let body_font_toks = self.read_macro_arg();
                let body_font_s = self.tokens_to_plain_text(&body_font_toks);
                let italic_body = body_font_s.contains("it");
                let reg = if self.next_custom_counter < CountReg::CUSTOM_COUNTER_LIMIT {
                    let r = self.next_custom_counter;
                    self.next_custom_counter += 1;
                    r
                } else {
                    CountReg::THEOREM_NO
                };
                if !env_name.is_empty() {
                    self.theorem_defs.insert(
                        env_name,
                        TheoremEnvSpec {
                            title,
                            numbered: !star,
                            counter_reg: reg,
                            within_section: within_opt.as_deref().map(str::trim) == Some("section"),
                            italic_body,
                        },
                    );
                }
            }
            "DeclareSIUnit" => {
                let _ = self.try_read_bracket_tokens();
                let cmd_opt = self.read_definable_cs_arg();
                let unit_txt = self.read_braced_or_word_text();
                if let Some(cid) = cmd_opt {
                    let cname = self.interner.resolve(cid).to_string();
                    self.define_simple_macro(&cname, 0, unit_txt.trim(), span);
                }
            }
            "numrange" => {
                if self.try_read_bracket_tokens().is_some_and(|t| !t.is_empty()) {
                    self.approximate(span, "siunitx: local [...] options ignored");
                }
                let a = self.read_macro_arg();
                let b = self.read_macro_arg();
                let num_id = self.interner.intern("num");
                let open_b = Token::new(
                    TokenKind::Char {
                        ch: '{',
                        cat: CatCode::BeginGroup,
                    },
                    span,
                );
                let close_b = Token::new(
                    TokenKind::Char {
                        ch: '}',
                        cat: CatCode::EndGroup,
                    },
                    span,
                );
                let mut out = Vec::with_capacity(a.len() + b.len() + 10);
                out.push(Token::new(TokenKind::ControlSeq(num_id), span));
                out.push(open_b);
                out.extend(a);
                out.push(close_b);
                out.extend(Self::str_to_tokens(" to ", span));
                out.push(Token::new(TokenKind::ControlSeq(num_id), span));
                out.push(open_b);
                out.extend(b);
                out.push(close_b);
                self.push_tokens(out);
            }
            _ => {
                let _ = self.read_macro_arg();
                self.approximate(span, format!("\\{name}: theorem setting ignored"));
            }
        }
        None
    }
}
