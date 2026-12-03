//! `algorithmic`/`algpseudocode` and `algorithm2e`.

use crate::vm::*;

impl<'a> TexVm<'a> {
    /// `dispatch_primitive` for `PrimId::Algo2eBlock`.
    pub(in crate::vm) fn prim_algo2e_block(&mut self, cs_id: CsId, span: SourceSpan) -> Option<StomachCommand> {
        let name = self.bound_prim_name(cs_id).to_string();
        let _ = self.consume_optional_star();
        let c1 = self.try_read_paren_text();
        let mut had_cmt = c1.as_ref().is_some_and(|s| !s.trim().is_empty());
        match name.as_str() {
            "Else" | "uElse" | "lElse" | "Other" | "lOther" | "Begin" => {
                let body = self.read_macro_arg();
                let kw = match name.as_str() {
                    "Other" | "lOther" => "otherwise",
                    "Begin" => "begin",
                    _ => "else",
                };
                let mut out = self.tokenize_tex_snippet(
                    &format!("\\par\\noindent\\textbf{{{kw}}} "),
                    span,
                );
                out.extend(body);
                out.extend(self.tokenize_tex_snippet("\\par", span));
                self.push_tokens(out);
            }
            "eIf" | "leIf" => {
                let cond = self.read_macro_arg();
                let c2 = self.try_read_paren_text();
                let then_b = self.read_macro_arg();
                let c3 = self.try_read_paren_text();
                had_cmt |= c2.as_ref().is_some_and(|s| !s.trim().is_empty())
                    || c3.as_ref().is_some_and(|s| !s.trim().is_empty());
                let else_b = self.read_macro_arg();
                let mut out = self.tokenize_tex_snippet("\\par\\noindent\\textbf{if} ", span);
                out.extend(cond);
                out.extend(self.tokenize_tex_snippet(" \\textbf{then}\\par ", span));
                out.extend(then_b);
                out.extend(self.tokenize_tex_snippet("\\par\\noindent\\textbf{else}\\par ", span));
                out.extend(else_b);
                out.extend(self.tokenize_tex_snippet("\\par", span));
                self.push_tokens(out);
            }
            "Repeat" => {
                let body = self.read_macro_arg();
                let c2 = self.try_read_paren_text();
                had_cmt |= c2.as_ref().is_some_and(|s| !s.trim().is_empty());
                let cond = self.read_macro_arg();
                let mut out = self.tokenize_tex_snippet("\\par\\noindent\\textbf{repeat}\\par ", span);
                out.extend(body);
                out.extend(self.tokenize_tex_snippet("\\par\\noindent\\textbf{until} ", span));
                out.extend(cond);
                out.extend(self.tokenize_tex_snippet("\\par", span));
                self.push_tokens(out);
            }
            _ => {
                let cond = self.read_macro_arg();
                let c2 = self.try_read_paren_text();
                had_cmt |= c2.as_ref().is_some_and(|s| !s.trim().is_empty());
                let body = self.read_macro_arg();
                let (kw1, kw2) = match name.as_str() {
                    "For" | "lFor" => ("for", "do"),
                    "ForPar" => ("for", "do in parallel"),
                    "ForEach" | "lForEach" => ("foreach", "do"),
                    "ForAll" | "lForAll" => ("forall", "do"),
                    "While" | "lWhile" => ("while", "do"),
                    "ElseIf" | "uElseIf" | "lElseIf" => ("else if", "then"),
                    "Switch" => ("switch", "do"),
                    "Case" | "uCase" | "lCase" => ("case", ":"),
                    _ => ("if", "then"),
                };
                let inline = name.starts_with('l');
                let sep = if inline { " " } else { "\\par " };
                let mut out = self.tokenize_tex_snippet(
                    &format!("\\par\\noindent\\textbf{{{kw1}}} "),
                    span,
                );
                out.extend(cond);
                out.extend(self.tokenize_tex_snippet(
                    &format!(" \\textbf{{{kw2}}}{sep}"),
                    span,
                ));
                out.extend(body);
                out.extend(self.tokenize_tex_snippet("\\par", span));
                self.push_tokens(out);
            }
        }
        if had_cmt {
            self.approximate(span, "algorithm2e: block comment (...) dropped");
        }
        None
    }

    /// `dispatch_primitive` for `PrimId::Algo2eKw`.
    pub(in crate::vm) fn prim_algo2e_kw(&mut self, cs_id: CsId, span: SourceSpan) -> Option<StomachCommand> {
        let name = self.bound_prim_name(cs_id).to_string();
        match name.as_str() {
            "KwIn" | "Input" => {
                let arg = self.read_macro_arg();
                let mut out = self.tokenize_tex_snippet("\\par\\noindent\\textbf{Input:} ", span);
                out.extend(arg);
                out.extend(self.tokenize_tex_snippet("\\par", span));
                self.push_tokens(out);
            }
            "KwOut" | "Output" => {
                let arg = self.read_macro_arg();
                let mut out = self.tokenize_tex_snippet("\\par\\noindent\\textbf{Output:} ", span);
                out.extend(arg);
                out.extend(self.tokenize_tex_snippet("\\par", span));
                self.push_tokens(out);
            }
            "KwData" | "KwHData" => {
                let arg = self.read_macro_arg();
                let mut out = self.tokenize_tex_snippet("\\par\\noindent\\textbf{Data:} ", span);
                out.extend(arg);
                out.extend(self.tokenize_tex_snippet("\\par", span));
                self.push_tokens(out);
            }
            "KwResult" => {
                let arg = self.read_macro_arg();
                let mut out = self.tokenize_tex_snippet("\\par\\noindent\\textbf{Result:} ", span);
                out.extend(arg);
                out.extend(self.tokenize_tex_snippet("\\par", span));
                self.push_tokens(out);
            }
            "KwTo" => {
                self.push_tex_snippet(" \\textbf{to} ", span);
            }
            "KwRet" | "Return" => {
                self.push_tex_snippet("\\textbf{return} ", span);
            }
            "BlankLine" => {
                self.push_tex_snippet("\\par\\smallskip", span);
            }
            "tcp" | "tcc" => {
                let _ = self.consume_optional_star();
                let _ = self.try_read_bracket_tokens();
                let cmt = self.read_macro_arg();
                let mut out = self.tokenize_tex_snippet(" \\texttt{// ", span);
                out.extend(cmt);
                out.extend(self.tokenize_tex_snippet("}", span));
                self.push_tokens(out);
            }
            "TitleOfAlgo" => {
                let t = self.read_macro_arg();
                let mut out = self.tokenize_tex_snippet("\\par\\noindent\\textbf{", span);
                out.extend(t);
                out.extend(self.tokenize_tex_snippet("}\\par", span));
                self.push_tokens(out);
            }
            "RestyleAlgo" | "IncMargin" | "DecMargin" => {
                let _ = self.read_macro_arg();
                self.approximate(span, format!("\\{name}: algorithm2e layout/margin ignored"));
            }
            _ => {}
        }
        None
    }

    /// `dispatch_primitive` for `PrimId::Algo2eDef`.
    pub(in crate::vm) fn prim_algo2e_def(&mut self, cs_id: CsId, span: SourceSpan) -> Option<StomachCommand> {
        let name = self.bound_prim_name(cs_id).to_string();
        match name.as_str() {
            "SetKwInOut" | "SetKwInput" | "SetKwHangingKw" => {
                let cmd = self.read_braced_or_word_text();
                let label = self.read_braced_or_word_text();
                let c = cmd.trim().trim_start_matches('\\');
                if !c.is_empty() {
                    self.define_simple_macro(
                        c,
                        1,
                        &format!("\\par\\noindent\\textbf{{{}:}} #1\\par", label.trim()),
                        span,
                    );
                }
            }
            "SetKwData" | "SetKw" => {
                let cmd = self.read_braced_or_word_text();
                let kw = self.read_braced_or_word_text();
                let c = cmd.trim().trim_start_matches('\\');
                if !c.is_empty() {
                    let sty = if name == "SetKw" { "\\textbf" } else { "\\textit" };
                    self.define_simple_macro(
                        c,
                        0,
                        &format!("{sty}{{{}}}", kw.trim()),
                        span,
                    );
                }
            }
            "SetKwFunction" => {
                let cmd = self.read_braced_or_word_text();
                let fn_str = self.read_braced_or_word_text();
                let c = cmd.trim().trim_start_matches('\\');
                if !c.is_empty() {
                    self.define_simple_macro(
                        c,
                        1,
                        &format!("\\texttt{{{}}}(#1)", fn_str.trim()),
                        span,
                    );
                }
            }
            "SetKwBlock" | "SetKwRepeat" => {
                let cmd = self.read_braced_or_word_text();
                let kw1 = self.read_braced_or_word_text();
                let kw2 = self.read_braced_or_word_text();
                let c = cmd.trim().trim_start_matches('\\');
                if !kw2.trim().is_empty() || name == "SetKwRepeat" {
                    self.approximate(span, format!("\\{name}: closing keyword dropped"));
                }
                if !c.is_empty() {
                    let pcnt = if name == "SetKwRepeat" { 2 } else { 1 };
                    self.define_simple_macro(
                        c,
                        pcnt,
                        &format!("\\par\\noindent\\textbf{{{}}} #1\\par", kw1.trim()),
                        span,
                    );
                }
            }
            "SetKwFor" => {
                let cmd = self.read_braced_or_word_text();
                let kw1 = self.read_braced_or_word_text();
                let kw2 = self.read_braced_or_word_text();
                let kw3 = self.read_braced_or_word_text();
                if !kw3.trim().is_empty() {
                    self.approximate(span, "\\SetKwFor: closing keyword dropped");
                }
                let c = cmd.trim().trim_start_matches('\\');
                if !c.is_empty() {
                    self.define_simple_macro(
                        c,
                        2,
                        &format!(
                            "\\par\\noindent\\textbf{{{}}} #1 \\textbf{{{}}}\\par #2\\par",
                            kw1.trim(),
                            kw2.trim()
                        ),
                        span,
                    );
                }
            }
            "SetKwIF" => {
                let c_if = self.read_braced_or_word_text();
                let c_elif = self.read_braced_or_word_text();
                let c_else = self.read_braced_or_word_text();
                for _ in 0..5 {
                    let _ = self.read_macro_arg();
                }
                for (cn, p_id) in [
                    (c_if.trim(), PrimId::Algo2eBlock),
                    (c_elif.trim(), PrimId::Algo2eBlock),
                    (c_else.trim(), PrimId::Algo2eBlock),
                ] {
                    let clean = cn.trim_start_matches('\\');
                    if !clean.is_empty() {
                        let id = self.interner.intern(clean);
                        if matches!(self.eqtb.cs(id), CsBinding::Undefined) {
                            self.eqtb
                                .set_cs(id, CsBinding::Primitive(p_id as u16), false);
                        }
                    }
                }
            }
            "SetKwSwitch" => {
                for _ in 0..9 {
                    let _ = self.read_macro_arg();
                }
                self.approximate(span, "\\SetKwSwitch: switch macros not defined");
            }
            _ => {}
        }
        None
    }

    pub(in crate::vm) fn handle_wave3_algo_cmd(&mut self, cs_id: CsId, span: SourceSpan) -> Option<StomachCommand> {
        let name = self.bound_prim_name(cs_id).to_string();
        match name.as_str() {
            "NoCaptionOfAlgo"
            | "RestoreCaptionOfAlgo"
            | "nl"
            | "abovespace"
            | "belowspace"
            | "makeglossaries"
            | "printglossaries" => {
                if name == "printglossaries" {
                    self.approximate(span, "\\printglossary: glossary list not generated");
                }
            }
            "printglossary" => {
                let _ = self.try_read_bracket_tokens();
                self.approximate(span, "\\printglossary: glossary list not generated");
            }
            "newglossaryentry" => {
                let key = self.read_braced_or_word_text();
                let kv_toks = self.read_macro_arg();
                let kv_s = self.tokens_to_plain_text(&kv_toks);
                let mut disp = key.trim().to_string();
                for part in kv_s.split(',') {
                    if let Some((k, v)) = part.split_once('=') {
                        if k.trim() == "name" {
                            let vt = v.trim().trim_matches(|c| c == '{' || c == '}').trim();
                            if !vt.is_empty() {
                                disp = vt.to_string();
                            }
                            break;
                        }
                    }
                }
                let k = key.trim();
                if !k.is_empty() {
                    self.define_simple_macro(&format!("__ftx_acr_s_{k}"), 0, &disp, span);
                    self.define_simple_macro(&format!("__ftx_acr_l_{k}"), 0, &disp, span);
                }
            }
            "SetInd" => {
                let _ = self.read_macro_arg();
                let _ = self.read_macro_arg();
                self.approximate(span, "\\SetInd: algorithm2e indentation ignored");
            }
            "Fn" => {
                let _ = self.try_read_paren_text();
                let hdr = self.read_macro_arg();
                let body = self.read_macro_arg();
                let mut out = self.tokenize_tex_snippet("\\par\\noindent\\textbf{Function} ", span);
                out.extend(hdr);
                out.extend(self.tokenize_tex_snippet("\\par ", span));
                out.extend(body);
                out.extend(self.tokenize_tex_snippet("\\par", span));
                self.push_tokens(out);
            }
            "algblock" => {
                let _ = self.try_read_bracket_tokens();
                let s_kw = self.read_braced_or_word_text();
                let e_kw = self.read_braced_or_word_text();
                let s_c = s_kw.trim().trim_start_matches('\\');
                let e_c = e_kw.trim().trim_start_matches('\\');
                if !s_c.is_empty() {
                    self.define_simple_macro(s_c, 0, &format!("\\par\\noindent\\textbf{{{s_c}}} "), span);
                }
                if !e_c.is_empty() {
                    self.define_simple_macro(e_c, 0, "\\par", span);
                }
            }
            "algblockdefx" => {
                let _ = self.try_read_bracket_tokens();
                let s_kw = self.read_braced_or_word_text();
                let e_kw = self.read_braced_or_word_text();
                let n1 = self
                    .try_read_bracket_tokens()
                    .and_then(|t| self.tokens_to_plain_text(&t).trim().parse::<u8>().ok())
                    .unwrap_or(0);
                let _ = self.try_read_bracket_tokens();
                let _s_txt = self.read_macro_arg();
                self.approximate(span, "\\algblockdefx: custom format template approximated");
                if self.try_read_bracket_tokens().is_some() {
                    let _ = self.try_read_bracket_tokens();
                }
                if self.peek_is_begin_group() {
                    let _e_txt = self.read_macro_arg();
                }
                let s_c = s_kw.trim().trim_start_matches('\\');
                let e_c = e_kw.trim().trim_start_matches('\\');
                if !s_c.is_empty() {
                    self.define_simple_macro(
                        s_c,
                        n1,
                        &format!("\\par\\noindent\\textbf{{{s_c}}} "),
                        span,
                    );
                }
                if !e_c.is_empty() {
                    self.define_simple_macro(e_c, 0, "\\par", span);
                }
            }
            "algcblock" => {
                let _ = self.try_read_bracket_tokens();
                let _prev = self.read_macro_arg();
                let s_kw = self.read_braced_or_word_text();
                let e_kw = self.read_braced_or_word_text();
                let s_c = s_kw.trim().trim_start_matches('\\');
                let e_c = e_kw.trim().trim_start_matches('\\');
                if !s_c.is_empty() {
                    self.define_simple_macro(s_c, 0, &format!("\\par\\noindent\\textbf{{{s_c}}} "), span);
                }
                if !e_c.is_empty() {
                    self.define_simple_macro(e_c, 0, "\\par", span);
                }
            }
            "algloop" => {
                let kw = self.read_braced_or_word_text();
                let c = kw.trim().trim_start_matches('\\');
                if !c.is_empty() {
                    self.define_simple_macro(c, 0, &format!("\\par\\noindent\\textbf{{{c}}} "), span);
                }
            }
            "algdef" => {
                let _ = self.try_read_bracket_tokens();
                let _ = self.read_macro_arg();
                for _ in 0..8 {
                    if self.try_read_bracket_tokens().is_some() {
                        continue;
                    }
                    if self.peek_is_begin_group() {
                        let _ = self.read_macro_arg();
                        continue;
                    }
                    break;
                }
                self.approximate(span, "\\algdef: custom algorithmic command not defined");
            }
            "State" | "STATE" => {
                self.push_tex_snippet("\\par\\noindent ", span);
            }
            "Require" => {
                self.push_tex_snippet("\\par\\noindent\\textbf{Require:} ", span);
            }
            "Ensure" => {
                self.push_tex_snippet("\\par\\noindent\\textbf{Ensure:} ", span);
            }
            "Comment" | "COMMENT" => {
                let _ = self.try_read_bracket_tokens();
                let cmt = self.read_macro_arg();
                let mut out = self.tokenize_tex_snippet(" \\hfill // ", span);
                out.extend(cmt);
                self.push_tokens(out);
            }
            "FOR" | "IF" | "ELSIF" | "WHILE" | "UNTIL" => {
                let _ = self.try_read_bracket_tokens();
                let cond = self.read_macro_arg();
                let (kw1, kw2) = match name.as_str() {
                    "FOR" => ("for", " do"),
                    "IF" => ("if", " then"),
                    "ELSIF" => ("else if", " then"),
                    "WHILE" => ("while", " do"),
                    _ => ("until", ""),
                };
                let mut out =
                    self.tokenize_tex_snippet(&format!("\\par\\noindent\\textbf{{{kw1}}} "), span);
                out.extend(cond);
                if !kw2.is_empty() {
                    out.extend(self.tokenize_tex_snippet(&format!("\\textbf{{{kw2}}}"), span));
                }
                self.push_tokens(out);
            }
            "ELSE" => self.push_tex_snippet("\\par\\noindent\\textbf{else}", span),
            "REPEAT" => self.push_tex_snippet("\\par\\noindent\\textbf{repeat}", span),
            "ENDFOR" | "ENDIF" | "ENDWHILE" => self.push_tex_snippet("\\par", span),
            "RETURN" => self.push_tex_snippet("\\textbf{return} ", span),
            _ => {
                let _ = self.read_macro_arg();
            }
        }
        None
    }

    /// Parses `\begin{algorithmic}[1] ... \end{algorithmic}` (`algorithmic` + `algpseudocode`),
    /// producing structured pseudocode lines with nesting, bold keywords, `$math$`, and `▷` comments.
    pub(in crate::vm) fn parse_algorithmic_env(&mut self, numbered: bool) -> Vec<AlgorithmicLine> {
        let mut raw_tokens = Vec::new();
        let mut env_depth = 1i32;
        while let Some(tok) = self.next_raw_token() {
            if let TokenKind::ControlSeq(id) = tok.kind {
                let cname = self.interner.resolve(id).to_string();
                if cname == "begin" {
                    let sub = self.read_braced_or_word_text();
                    if sub.trim() == "algorithmic" {
                        env_depth += 1;
                    } else {
                        let begin_id = self.interner.intern("begin");
                        raw_tokens.push(Token::new(TokenKind::ControlSeq(begin_id), tok.span));
                        raw_tokens.push(Token::new(
                            TokenKind::Char {
                                ch: '{',
                                cat: CatCode::BeginGroup,
                            },
                            tok.span,
                        ));
                        raw_tokens.extend(Self::str_to_other_tokens(sub.trim(), tok.span));
                        raw_tokens.push(Token::new(
                            TokenKind::Char {
                                ch: '}',
                                cat: CatCode::EndGroup,
                            },
                            tok.span,
                        ));
                    }
                    continue;
                } else if cname == "end" {
                    let sub = self.read_braced_or_word_text();
                    if sub.trim() == "algorithmic" {
                        env_depth -= 1;
                        if env_depth == 0 {
                            break;
                        }
                    } else {
                        let end_id = self.interner.intern("end");
                        raw_tokens.push(Token::new(TokenKind::ControlSeq(end_id), tok.span));
                        raw_tokens.push(Token::new(
                            TokenKind::Char {
                                ch: '{',
                                cat: CatCode::BeginGroup,
                            },
                            tok.span,
                        ));
                        raw_tokens.extend(Self::str_to_other_tokens(sub.trim(), tok.span));
                        raw_tokens.push(Token::new(
                            TokenKind::Char {
                                ch: '}',
                                cat: CatCode::EndGroup,
                            },
                            tok.span,
                        ));
                    }
                    continue;
                }
            }
            raw_tokens.push(tok);
        }

        let is_stmt_cs = |name: &str| -> bool {
            matches!(
                name,
                "Require"
                    | "REQUIRE"
                    | "Input"
                    | "INPUT"
                    | "Ensure"
                    | "ENSURE"
                    | "Output"
                    | "OUTPUT"
                    | "State"
                    | "STATE"
                    | "Statex"
                    | "STATEX"
                    | "If"
                    | "IF"
                    | "ElsIf"
                    | "ELSIF"
                    | "Else"
                    | "ELSE"
                    | "EndIf"
                    | "ENDIF"
                    | "For"
                    | "FOR"
                    | "ForAll"
                    | "FORALL"
                    | "EndFor"
                    | "ENDFOR"
                    | "While"
                    | "WHILE"
                    | "EndWhile"
                    | "ENDWHILE"
                    | "Repeat"
                    | "REPEAT"
                    | "Until"
                    | "UNTIL"
                    | "Function"
                    | "FUNCTION"
                    | "EndFunction"
                    | "ENDFUNCTION"
                    | "Procedure"
                    | "PROCEDURE"
                    | "EndProcedure"
                    | "ENDPROCEDURE"
                    | "Return"
                    | "RETURN"
            )
        };

        // Group raw_tokens into `(cmd_name, arg_tokens)` statements
        let mut stmts: Vec<(String, Vec<Token>)> = Vec::new();
        let mut i = 0usize;
        while i < raw_tokens.len() {
            let tok = raw_tokens[i];
            if let TokenKind::ControlSeq(id) = tok.kind {
                let name = self.interner.resolve(id).to_string();
                if is_stmt_cs(&name) {
                    stmts.push((name, Vec::new()));
                    i += 1;
                    continue;
                }
            }
            if let Some((_, cur_toks)) = stmts.last_mut() {
                cur_toks.push(tok);
            }
            i += 1;
        }

        let extract_braced_head = |toks: &[Token]| -> (Vec<Token>, Vec<Token>) {
            let mut k = 0usize;
            while k < toks.len()
                && matches!(
                    toks[k].kind,
                    TokenKind::Char {
                        cat: CatCode::Space,
                        ..
                    }
                )
            {
                k += 1;
            }
            if k < toks.len()
                && matches!(
                    toks[k].kind,
                    TokenKind::Char {
                        cat: CatCode::BeginGroup,
                        ..
                    }
                )
            {
                k += 1;
                let start = k;
                let mut d = 1i32;
                while k < toks.len() && d > 0 {
                    match toks[k].kind {
                        TokenKind::Char {
                            cat: CatCode::BeginGroup,
                            ..
                        } => d += 1,
                        TokenKind::Char {
                            cat: CatCode::EndGroup,
                            ..
                        } => d -= 1,
                        _ => {}
                    }
                    k += 1;
                }
                let end = k.saturating_sub(1).max(start);
                (toks[start..end].to_vec(), toks[k..].to_vec())
            } else {
                (toks[k..].to_vec(), Vec::new())
            }
        };

        let mut out = Vec::with_capacity(stmts.len());
        let mut indent = 0u8;
        let mut line_counter = 0u32;

        for (cmd, stmt_toks) in stmts {
            // Strip any `\Comment{...}` / `\COMMENT{...}` from `stmt_toks`
            let mut main_toks = Vec::with_capacity(stmt_toks.len());
            let mut comment_toks: Option<Vec<Token>> = None;
            let mut t_idx = 0usize;
            while t_idx < stmt_toks.len() {
                let tk = stmt_toks[t_idx];
                if let TokenKind::ControlSeq(cid) = tk.kind {
                    let cn = self.interner.resolve(cid);
                    if cn == "Comment" || cn == "COMMENT" || cn == "tcp" || cn == "tcc" {
                        let (c_grp, rest) = extract_braced_head(&stmt_toks[t_idx + 1..]);
                        comment_toks = Some(c_grp);
                        main_toks.extend(rest);
                        break;
                    } else if cn == "par" {
                        t_idx += 1;
                        continue;
                    }
                }
                main_toks.push(tk);
                t_idx += 1;
            }

            // Dedent before closing / middle block keywords
            if matches!(
                cmd.as_str(),
                "ElsIf"
                    | "ELSIF"
                    | "Else"
                    | "ELSE"
                    | "EndIf"
                    | "ENDIF"
                    | "EndFor"
                    | "ENDFOR"
                    | "EndWhile"
                    | "ENDWHILE"
                    | "Until"
                    | "UNTIL"
                    | "EndFunction"
                    | "ENDFUNCTION"
                    | "EndProcedure"
                    | "ENDPROCEDURE"
            ) {
                indent = indent.saturating_sub(1);
            }

            let cur_indent = indent;
            let unnumbered = matches!(
                cmd.as_str(),
                "Require"
                    | "REQUIRE"
                    | "Input"
                    | "INPUT"
                    | "Ensure"
                    | "ENSURE"
                    | "Output"
                    | "OUTPUT"
                    | "Statex"
                    | "STATEX"
            );
            let line_number = if numbered && !unnumbered {
                line_counter += 1;
                Some(line_counter)
            } else {
                None
            };

            let (kw_prefix, body_tokens, kw_suffix, indent_after): (
                Option<&str>,
                Vec<Token>,
                Option<&str>,
                bool,
            ) = match cmd.as_str() {
                "Require" | "REQUIRE" => (Some("Require: "), main_toks, None, false),
                "Input" | "INPUT" => (Some("Input: "), main_toks, None, false),
                "Ensure" | "ENSURE" => (Some("Ensure: "), main_toks, None, false),
                "Output" | "OUTPUT" => (Some("Output: "), main_toks, None, false),
                "State" | "STATE" | "Statex" | "STATEX" => (None, main_toks, None, false),
                "Return" | "RETURN" => (Some("return "), main_toks, None, false),
                "If" | "IF" => {
                    let (cond, rest) = extract_braced_head(&main_toks);
                    let mut c = cond;
                    c.extend(rest);
                    (Some("if "), c, Some(" then"), true)
                }
                "ElsIf" | "ELSIF" => {
                    let (cond, rest) = extract_braced_head(&main_toks);
                    let mut c = cond;
                    c.extend(rest);
                    (Some("else if "), c, Some(" then"), true)
                }
                "Else" | "ELSE" => (Some("else"), main_toks, None, true),
                "EndIf" | "ENDIF" => (Some("end if"), Vec::new(), None, false),
                "For" | "FOR" => {
                    let (cond, rest) = extract_braced_head(&main_toks);
                    let mut c = cond;
                    c.extend(rest);
                    (Some("for "), c, Some(" do"), true)
                }
                "ForAll" | "FORALL" => {
                    let (cond, rest) = extract_braced_head(&main_toks);
                    let mut c = cond;
                    c.extend(rest);
                    (Some("for all "), c, Some(" do"), true)
                }
                "EndFor" | "ENDFOR" => (Some("end for"), Vec::new(), None, false),
                "While" | "WHILE" => {
                    let (cond, rest) = extract_braced_head(&main_toks);
                    let mut c = cond;
                    c.extend(rest);
                    (Some("while "), c, Some(" do"), true)
                }
                "EndWhile" | "ENDWHILE" => (Some("end while"), Vec::new(), None, false),
                "Repeat" | "REPEAT" => (Some("repeat"), main_toks, None, true),
                "Until" | "UNTIL" => {
                    let (cond, rest) = extract_braced_head(&main_toks);
                    let mut c = cond;
                    c.extend(rest);
                    (Some("until "), c, None, false)
                }
                "Function" | "FUNCTION" | "Procedure" | "PROCEDURE" => {
                    let (fn_name, after_fn) = extract_braced_head(&main_toks);
                    let (fn_args, _) = extract_braced_head(&after_fn);
                    let sp = SourceSpan::default();
                    let mut combined = fn_name;
                    combined.push(Token::new(
                        TokenKind::Char {
                            ch: '(',
                            cat: CatCode::Other,
                        },
                        sp,
                    ));
                    combined.extend(fn_args);
                    combined.push(Token::new(
                        TokenKind::Char {
                            ch: ')',
                            cat: CatCode::Other,
                        },
                        sp,
                    ));
                    let kw = if cmd.starts_with('P') || cmd.starts_with('p') {
                        "procedure "
                    } else {
                        "function "
                    };
                    (Some(kw), combined, None, true)
                }
                "EndFunction" | "ENDFUNCTION" => (Some("end function"), Vec::new(), None, false),
                "EndProcedure" | "ENDPROCEDURE" => (Some("end procedure"), Vec::new(), None, false),
                _ => (None, main_toks, None, false),
            };

            let body = if body_tokens.is_empty() {
                TableCell {
                    segments: Vec::new(),
                    col_span: 1,
                    align_override: None,
                }
            } else {
                self.eval_table_cell(body_tokens)
            };
            let comment = comment_toks.map(|ct| self.eval_table_cell(ct));

            out.push(AlgorithmicLine {
                line_number,
                indent_level: cur_indent,
                keyword_prefix: kw_prefix.map(String::from),
                body,
                keyword_suffix: kw_suffix.map(String::from),
                comment,
            });

            if indent_after {
                indent = indent.saturating_add(1);
            }
        }

        out
    }
}
