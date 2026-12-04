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
            "RestyleAlgo" => {
                let arg = self.read_braced_or_word_text();
                self.apply_restyle_algo(&arg);
            }
            "IncMargin" | "DecMargin" => {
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
}
