//! Sectioning commands, captions, floats and subfigures.

use crate::vm::*;

impl<'a> TexVm<'a> {
    /// `dispatch_primitive` for `PrimId::Section`, `PrimId::Subsection`, `PrimId::Subsubsection`, `PrimId::ParagraphHeading`.
    pub(in crate::vm) fn prim_section(&mut self, prim: PrimId, span: SourceSpan) -> Option<StomachCommand> {
        if prim == PrimId::Section {
            if self.env_stack.last().is_some_and(|s| s == "__ftx_sec_fb_done") {
                self.env_stack.pop();
            } else if self
                .interner
                .lookup("__ftx_placeins_section")
                .is_some_and(|id| self.is_cs_defined_not_relax(id))
            {
                self.env_stack.push(String::from("__ftx_sec_fb_done"));
                let sec_id = self
                    .scan_status
                    .cur_cs
                    .unwrap_or_else(|| self.interner.intern("section"));
                self.back_input(Token::new(TokenKind::ControlSeq(sec_id), span));
                return Some(StomachCommand::EndFloat {
                    glue: GlueSpec::fixed(Scaled::from_sp(-4242)),
                    bottom_rule: false,
                    span,
                });
            }
        }
        self.in_hmode_hint = false;
        let star = self.consume_optional_star();
        let opt_short = self.try_read_bracket_tokens();
        let title_toks = self.read_macro_arg();
        let clean_title_toks = self.strip_label_groups(&title_toks);
        let title_exp = self.expand_token_vec(clean_title_toks);
        let title = self.tokens_to_plain_text(&title_exp).replace('$', "");
        let in_appendix = self.eqtb.count(CountReg::APPENDIX_MODE) > 0;
        let cls_kind = self.eqtb.count(super::classes::LAYOUT_CLASS_REG) & 0xFF;
        let fmt_sec_no = |n: i32| -> String {
            if in_appendix && n >= 1 {
                (((b'A' + (((n - 1).clamp(0, 25)) as u8)) as char)).to_string()
            } else if cls_kind == 1 && n >= 1 {
                Self::to_roman_lower(n).to_ascii_uppercase()
            } else {
                format!("{n}")
            }
        };
        let ref_kind = if in_appendix { "Appendix" } else { "Section" };
        let (level, number) = match prim {
            PrimId::Section => {
                let num = if star {
                    None
                } else {
                    let n = self.eqtb.count(CountReg::SECTION_NO) + 1;
                    self.eqtb.set_count(CountReg::SECTION_NO, n, true);
                    self.eqtb.set_count(CountReg::SUBSECTION_NO, 0, true);
                    self.eqtb.set_count(CountReg::SUBSUBSECTION_NO, 0, true);
                    // Reset any custom `\newtheorem{...}{...}[section]` counters
                    let within_regs: Vec<usize> = self
                        .theorem_defs
                        .values()
                        .filter(|d| d.within_section)
                        .map(|d| d.counter_reg)
                        .collect();
                    for reg in within_regs {
                        self.eqtb.set_count(reg, 0, true);
                    }
                    self.reset_section_scoped_counters();
                    let s = fmt_sec_no(n);
                    self.last_ref_value = s.clone();
                    self.last_ref_kind = String::from(ref_kind);
                    Some(s)
                };
                (1, num)
            }
            PrimId::Subsection => {
                let num = if star {
                    None
                } else {
                    let sec = fmt_sec_no(self.eqtb.count(CountReg::SECTION_NO).max(1));
                    let sub = self.eqtb.count(CountReg::SUBSECTION_NO) + 1;
                    self.eqtb.set_count(CountReg::SUBSECTION_NO, sub, true);
                    self.eqtb.set_count(CountReg::SUBSUBSECTION_NO, 0, true);
                    let s = if cls_kind == 1 && !in_appendix && sub >= 1 {
                        let letter = (b'A' + ((sub - 1).clamp(0, 25) as u8)) as char;
                        format!("{sec}-{letter}")
                    } else {
                        format!("{sec}.{sub}")
                    };
                    self.last_ref_value = s.clone();
                    self.last_ref_kind = String::from(ref_kind);
                    Some(s)
                };
                (2, num)
            }
            PrimId::Subsubsection => {
                let num = if star {
                    None
                } else {
                    let sec = fmt_sec_no(self.eqtb.count(CountReg::SECTION_NO).max(1));
                    let sub = self.eqtb.count(CountReg::SUBSECTION_NO);
                    let ssub = self.eqtb.count(CountReg::SUBSUBSECTION_NO) + 1;
                    self.eqtb.set_count(CountReg::SUBSUBSECTION_NO, ssub, true);
                    let s = if cls_kind == 1 && !in_appendix && sub >= 1 {
                        let letter = (b'A' + ((sub - 1).clamp(0, 25) as u8)) as char;
                        format!("{sec}-{letter}{ssub}")
                    } else {
                        format!("{sec}.{sub}.{ssub}")
                    };
                    self.last_ref_value = s.clone();
                    self.last_ref_kind = String::from(ref_kind);
                    Some(s)
                };
                (3, num)
            }
            _ => (3, None),
        };
        let base_sz = Scaled::from_pt_f64(self.base_font_pt.max(8.0));
        let rich_title = self.eval_tokens_to_inlines(title_toks.clone(), base_sz, false, span);
        if !star {
            let toc_lvl: i8 = match prim {
                PrimId::Section => 1,
                PrimId::Subsection => 2,
                PrimId::Subsubsection => 3,
                _ => 4,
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
        Some(StomachCommand::SectionHeading {
            level,
            number,
            title,
            rich_title,
            span,
            safe_offset,
            line,
        })
    }

    /// `dispatch_primitive` for `PrimId::Caption`.
    pub(in crate::vm) fn prim_caption(&mut self, span: SourceSpan) -> Option<StomachCommand> {
        let _ = self.try_read_bracket_tokens();
        let body_toks = self.read_macro_arg();
        let in_subfigure = self
            .env_stack
            .iter()
            .any(|e| e == "subfigure" || e == "subtable");
        let in_table = self.env_stack.iter().any(|e| e.starts_with("table"));
        let in_algorithm = self.env_stack.iter().any(|e| e.starts_with("algorithm"));
        let prefix = if in_subfigure {
            let sub_idx = self.eqtb.count(CountReg::ENUM_I) + 1;
            self.eqtb.set_count(CountReg::ENUM_I, sub_idx, true);
            let letter = ((b'a' + ((sub_idx - 1).clamp(0, 25) as u8)) as char).to_string();
            let parent_n = if in_table {
                self.eqtb.count(CountReg::TABLE_NO) + 1
            } else {
                self.eqtb.count(CountReg::FIGURE_NO) + 1
            };
            self.last_ref_value = format!("{parent_n}{letter}");
            self.last_ref_kind =
                String::from(if in_table { "Table" } else { "Figure" });
            format!("({letter})")
        } else if in_algorithm {
            let n = self.eqtb.count(CountReg::ALGORITHM_NO) + 1;
            self.eqtb.set_count(CountReg::ALGORITHM_NO, n, true);
            let s = self.format_counter_with_section("algorithm", n);
            self.last_ref_value = s.clone();
            let alg_name = self
                .eval_macro_plain_if_defined("fname@algorithm")
                .filter(|v| !v.trim().is_empty())
                .unwrap_or_else(|| String::from("Algorithm"));
            let clean_name = alg_name.trim();
            self.last_ref_kind = clean_name.to_string();
            format!("{clean_name} {s}:")
        } else if in_table {
            let n = self.eqtb.count(CountReg::TABLE_NO) + 1;
            self.eqtb.set_count(CountReg::TABLE_NO, n, true);
            let cls_kind = self.eqtb.count(super::classes::LAYOUT_CLASS_REG) & 0xFF;
            let s = if cls_kind == 1 && n >= 1 {
                Self::to_roman_lower(n).to_ascii_uppercase()
            } else {
                self.format_counter_with_section("table", n)
            };
            self.last_ref_value = s.clone();
            self.last_ref_kind = String::from("Table");
            format!("Table {s}:")
        } else {
            let n = self.eqtb.count(CountReg::FIGURE_NO) + 1;
            self.eqtb.set_count(CountReg::FIGURE_NO, n, true);
            let s = self.format_counter_with_section("figure", n);
            self.last_ref_value = s.clone();
            self.last_ref_kind = String::from("Figure");
            format!("Figure {s}:")
        };
        let is_acmart_main_cap = !in_subfigure && !in_algorithm && self.is_acmart_class();
        let cls_kind = self.eqtb.count(super::classes::LAYOUT_CLASS_REG) & 0xFF;
        let achemso_1col = !in_subfigure
            && cls_kind == 26
            && self.eqtb.count(CountReg::COLUMN_COUNT) < 2;
        let use_std_caption = !in_subfigure
            && ((cls_kind == 0 && self.eqtb.count(CountReg::STANDARD_CLASS) != 0)
                || (20..=25).contains(&cls_kind));
        let cap_flags = self.eqtb.count(CountReg::CAPTION_PAGESTYLE_FLAGS);
        let sz_name = if achemso_1col {
            "normalsize"
        } else if use_std_caption {
            if (cap_flags & CountReg::CAP_FLAG_SCRIPT) != 0 {
                "scriptsize"
            } else if (cap_flags & CountReg::CAP_FLAG_FOOTNOTE) != 0 {
                "footnotesize"
            } else if (cap_flags & CountReg::CAP_FLAG_SMALL) != 0 {
                "small"
            } else {
                "normalsize"
            }
        } else if cls_kind == 10 {
            "small"
        } else {
            "footnotesize"
        };
        let rm_cs_id = self.interner.intern("normalfont");
        let sz_cs_id = self.interner.intern(sz_name);
        let end_cap_id = self.interner.intern("__ferritex_endcaption");
        let mut wrapped = Vec::with_capacity(body_toks.len() + 16);
        wrapped.push(Token {
            kind: TokenKind::Char {
                ch: '{',
                cat: CatCode::BeginGroup,
            },
            span,
        });
        wrapped.push(Token {
            kind: TokenKind::ControlSeq(rm_cs_id),
            span,
        });
        if !in_algorithm {
            if is_acmart_main_cap {
                wrapped.extend(
                    self.tokenize_tex_snippet("\\fontsize{9}{10.5}\\selectfont\\bfseries ", span),
                );
            } else {
                if achemso_1col {
                    wrapped.extend(self.tokenize_tex_snippet("\\linespread{1}", span));
                }
                wrapped.push(Token {
                    kind: TokenKind::ControlSeq(sz_cs_id),
                    span,
                });
                if use_std_caption && (cap_flags & CountReg::CAP_FLAG_IT_TEXT) != 0 {
                    let it_id = self.interner.intern("itshape");
                    wrapped.push(Token {
                        kind: TokenKind::ControlSeq(it_id),
                        span,
                    });
                }
            }
        }
        wrapped.extend(body_toks);
        wrapped.push(Token {
            kind: TokenKind::ControlSeq(end_cap_id),
            span,
        });
        wrapped.push(Token {
            kind: TokenKind::Char {
                ch: '}',
                cat: CatCode::EndGroup,
            },
            span,
        });
        if in_algorithm {
            let mid_id = self.interner.intern("midrule");
            wrapped.push(Token {
                kind: TokenKind::ControlSeq(mid_id),
                span,
            });
        }
        self.push_tokens(wrapped);
        self.in_hmode_hint = true;
        Some(StomachCommand::StartCaption { prefix, span })
    }

    /// `dispatch_primitive` for `PrimId::SubFloat`.
    pub(in crate::vm) fn prim_sub_float(&mut self, cs_id: CsId, span: SourceSpan) -> Option<StomachCommand> {
        let name = self.bound_prim_name(cs_id);
        if name == "captionof" {
            let _ = self.consume_optional_star();
            let kind = self.read_braced_or_word_text();
            let _ = self.try_read_bracket_tokens();
            let body = self.read_macro_arg();
            let is_tab = kind.trim().starts_with("table");
            let reg = if is_tab {
                CountReg::TABLE_NO
            } else {
                CountReg::FIGURE_NO
            };
            let n = self.eqtb.count(reg) + 1;
            self.eqtb.set_count(reg, n, true);
            self.last_ref_value = n.to_string();
            self.last_ref_kind = String::from(if is_tab { "Table" } else { "Figure" });
            let prefix = if is_tab {
                format!("Table {n}: ")
            } else {
                format!("Figure {n}: ")
            };
            if self.is_acmart_class() {
                let mut s = self.tokenize_tex_snippet(
                    &format!(
                        "\\par{{\\noindent\\fontsize{{9}}{{10.5}}\\selectfont\\bfseries {prefix}"
                    ),
                    span,
                );
                s.extend(body);
                s.extend(self.tokenize_tex_snippet("\\par}", span));
                self.push_tokens(s);
            } else {
                let cls_kind = self.eqtb.count(super::classes::LAYOUT_CLASS_REG) & 0xFF;
                let use_std_caption = (cls_kind == 0 && self.eqtb.count(CountReg::STANDARD_CLASS) != 0)
                    || (20..=25).contains(&cls_kind);
                let cap_flags = self.eqtb.count(CountReg::CAPTION_PAGESTYLE_FLAGS);
                let bf_label = !use_std_caption || (cap_flags & CountReg::CAP_FLAG_BF_LABEL) != 0;
                let sz_cmd = if use_std_caption {
                    if (cap_flags & CountReg::CAP_FLAG_SCRIPT) != 0 {
                        "\\scriptsize"
                    } else if (cap_flags & CountReg::CAP_FLAG_FOOTNOTE) != 0 {
                        "\\footnotesize"
                    } else if (cap_flags & CountReg::CAP_FLAG_SMALL) != 0 {
                        "\\small"
                    } else {
                        "\\normalsize"
                    }
                } else {
                    "\\footnotesize"
                };
                let it_cmd = if use_std_caption && (cap_flags & CountReg::CAP_FLAG_IT_TEXT) != 0 {
                    "\\itshape "
                } else {
                    ""
                };
                let lead = if bf_label {
                    format!("\\par\\noindent{{{sz_cmd}\\textbf{{{prefix}}}{it_cmd}")
                } else {
                    format!("\\par\\noindent{{{sz_cmd}{prefix}{it_cmd}")
                };
                let mut seq = self.tokenize_tex_snippet(&lead, span);
                seq.extend(body);
                seq.extend(self.tokenize_tex_snippet("}\\par", span));
                self.push_tokens(seq);
            }
            return None;
        }
        // `\subfloat[list_cap][subcap]{body}` or `\subfigure[subcap]{body}`
        let opt1 = self.try_read_bracket_tokens();
        let opt2 = self.try_read_bracket_tokens();
        let has_subcap = opt1.is_some() || opt2.is_some();
        let subcap = opt2.or(opt1);
        let body = self.read_macro_arg();
        if !has_subcap {
            let mut seq = Vec::with_capacity(body.len() + 8);
            seq.extend(self.tokenize_tex_snippet("{\\hbox{", span));
            seq.extend(body);
            seq.extend(self.tokenize_tex_snippet("}}", span));
            self.in_hmode_hint = true;
            self.push_tokens(seq);
            return None;
        }
        let sub_idx = self.eqtb.count(CountReg::ENUM_I) + 1;
        self.eqtb.set_count(CountReg::ENUM_I, sub_idx, true);
        let letter = ((b'a' + ((sub_idx - 1).clamp(0, 25) as u8)) as char).to_string();
        let in_table = self.env_stack.iter().any(|e| e.starts_with("table"));
        let parent_n = if in_table {
            self.eqtb.count(CountReg::TABLE_NO) + 1
        } else {
            self.eqtb.count(CountReg::FIGURE_NO) + 1
        };
        let parent_s = self.format_counter_with_section(if in_table { "table" } else { "figure" }, parent_n);
        self.last_ref_value = format!("{parent_s}{letter}");
        self.last_ref_kind = String::from(if in_table { "Table" } else { "Figure" });
        // `subfig.sty`: measure body (`\box3996`) and subcaption (`\box3997`) using `\copy` so
        // `\wd3996` and `\wd3997` remain valid throughout `\vtop` (never voided before `\wd`!).
        let mut seq = Vec::with_capacity(body.len() + 96);
        seq.extend(self.tokenize_tex_snippet("{\\setbox3996=\\hbox{", span));
        seq.extend(body);
        seq.extend(self.tokenize_tex_snippet("}\\setbox3997=\\hbox{{\\footnotesize (", span));
        seq.extend(Self::str_to_other_tokens(&letter, span));
        if let Some(cap_toks) = subcap.filter(|t| !t.is_empty()) {
            seq.extend(Self::str_to_tokens(") ", span));
            let cap_clone = cap_toks.clone();
            seq.extend(cap_toks);
            seq.extend(self.tokenize_tex_snippet(
                "}}\\ifdim \\wd3997>\\wd3996 \\ifdim \\wd3996>48pt \\vtop{\\copy3996\\vskip 4pt\\vbox{\\hsize=\\wd3996\\parindent=0pt\\parskip=0pt\\leftskip=0pt\\rightskip=0pt\\tolerance=9999\\emergencystretch=3em\\noindent\\centering\\footnotesize (",
                span,
            ));
            seq.extend(Self::str_to_other_tokens(&letter, span));
            seq.extend(Self::str_to_tokens(") ", span));
            seq.extend(cap_clone);
            seq.extend(self.tokenize_tex_snippet(
                "\\par}}\\else \\vtop{\\hbox to \\wd3997{\\hss\\copy3996\\hss}\\vskip 4pt\\copy3997}\\fi \\else \\vtop{\\copy3996\\vskip 4pt\\hbox to \\wd3996{\\hss\\copy3997\\hss}}\\fi}",
                span,
            ));
        } else {
            seq.extend(self.tokenize_tex_snippet(
                ")}}\\ifdim \\wd3997>\\wd3996 \\vtop{\\hbox to \\wd3997{\\hss\\copy3996\\hss}\\vskip 4pt\\copy3997}\\else \\vtop{\\copy3996\\vskip 4pt\\hbox to \\wd3996{\\hss\\copy3997\\hss}}\\fi}",
                span,
            ));
        }
        self.in_hmode_hint = true;
        self.push_tokens(seq);
        None
    }

    pub(in crate::vm) fn handle_wave3_table_caption_cmd(
        &mut self,
        cs_id: CsId,
        span: SourceSpan,
    ) -> Option<StomachCommand> {
        let name = self.bound_prim_name(cs_id).to_string();
        match name.as_str() {
            "hdashline" | "svhline" | "botrule" | "colrule" | "topline" | "midline"
            | "bottomline" | "firsthline" | "lasthline" => {
                if name == "hdashline" {
                    self.approximate(span, "\\hdashline: drawn as solid rule");
                }
                self.in_hmode_hint = false;
                return Some(StomachCommand::HRule {
                    height: Scaled::from_pt_f64(0.45),
                    width_opt: None,
                    vspace_before: Scaled::from_pt_f64(2.0),
                    vspace_after: Scaled::from_pt_f64(2.0),
                    span,
                });
            }
            "Xhline" | "@xhline" | "heavyrule" | "hlineB" => {
                let _ = self.read_macro_arg();
                self.approximate(span, "\\specialrule/\\Xhline: rule thickness approximated");
                self.in_hmode_hint = false;
                return Some(StomachCommand::HRule {
                    height: Scaled::from_pt_f64(0.8),
                    width_opt: None,
                    vspace_before: Scaled::from_pt_f64(2.5),
                    vspace_after: Scaled::from_pt_f64(2.5),
                    span,
                });
            }
            "clineB" => {
                let _ = self.read_macro_arg();
                let _ = self.read_macro_arg();
                self.approximate(span, "\\cline/\\cmidrule: partial rule drawn across the table");
                self.in_hmode_hint = false;
                return Some(StomachCommand::HRule {
                    height: Scaled::from_pt_f64(0.4),
                    width_opt: None,
                    vspace_before: Scaled::from_pt_f64(1.5),
                    vspace_after: Scaled::from_pt_f64(1.5),
                    span,
                });
            }
            "vline" => {
                self.in_hmode_hint = true;
                return Some(StomachCommand::InlineRule {
                    width: Scaled::from_pt_f64(0.4),
                    height: Scaled::from_pt_f64(8.0),
                    depth: Scaled::from_pt_f64(2.0),
                    color_rgba: self.eqtb.color_rgba(),
                    span,
                });
            }
            "tabincell" => {
                let _align = self.read_macro_arg();
                let body = self.read_macro_arg();
                let mut had_break = false;
                let mut filtered = Vec::with_capacity(body.len());
                for t in body {
                    if let TokenKind::ControlSeq(cid) = t.kind {
                        if matches!(self.interner.resolve(cid), "\\" | "newline" | "cr") {
                            had_break = true;
                            filtered.push(Token::new(
                                TokenKind::Char {
                                    ch: ' ',
                                    cat: CatCode::Space,
                                },
                                span,
                            ));
                            continue;
                        }
                    }
                    filtered.push(t);
                }
                if had_break {
                    self.approximate(span, "\\tabincell: line breaks flattened to spaces");
                }
                self.push_tokens(filtered);
            }
            "thead" => {
                let _ = self.try_read_bracket_tokens();
                let body = self.read_macro_arg();
                self.push_tokens(body);
            }
            "pbox" => {
                let _ = self.try_read_bracket_tokens();
                let _w = self.read_macro_arg();
                let body = self.read_macro_arg();
                self.approximate(span, "\\pbox: width and line breaks ignored");
                self.push_tokens(body);
            }
            "backslashbox" | "diagbox" | "slashbox" => {
                return self.prim_diag_box(&name, span);
            }
            "rowcolors" => {
                let _ = self.try_read_bracket_tokens();
                let _ = self.read_macro_arg();
                let _ = self.read_macro_arg();
                let _ = self.read_macro_arg();
                self.approximate(span, "\\rowcolors: alternating row colours ignored");
            }
            "hiderowcolors" | "showrowcolors" => {}
            "tablefootnote" => {
                let fn_id = self.interner.intern("footnote");
                return self.dispatch_primitive(PrimId::Footnote, fn_id, span);
            }
            "tnote" | "tablenotemark" => {
                let mk = self.read_braced_or_word_text();
                self.in_hmode_hint = true;
                self.push_scantokens_str(&format!("$^{{\\mathrm{{{}}}}}$", mk.trim()), span);
            }
            "tablenotetext" => {
                let mk = self.read_braced_or_word_text();
                let txt = self.read_macro_arg();
                let mut out = self.tokenize_tex_snippet(
                    &format!("\\par\\noindent\\footnotesize $^{{\\mathrm{{{}}}}}$ ", mk.trim()),
                    span,
                );
                out.extend(txt);
                out.extend(self.tokenize_tex_snippet("\\par", span));
                self.push_tokens(out);
            }
            "tablefoot" | "tablebib" | "tablecomments" | "tablerefs" => {
                let txt = self.read_macro_arg();
                let mut out = self.tokenize_tex_snippet("\\par\\noindent\\footnotesize ", span);
                out.extend(txt);
                out.extend(self.tokenize_tex_snippet("\\par", span));
                self.push_tokens(out);
            }
            "tablecaption" => {
                let cap_id = self.interner.intern("caption");
                return self.dispatch_primitive(PrimId::Caption, cap_id, span);
            }
            "colhead" | "twocolhead" => {
                let txt = self.read_macro_arg();
                let mut out = self.tokenize_tex_snippet("\\textbf{", span);
                out.extend(txt);
                out.push(Token::new(
                    TokenKind::Char {
                        ch: '}',
                        cat: CatCode::EndGroup,
                    },
                    span,
                ));
                self.push_tokens(out);
            }
            "nodata" => {
                self.push_tex_snippet("---", span);
            }
            "subcaption" => {
                let _ = self.consume_optional_star();
                let _ = self.try_read_bracket_tokens();
                let body = self.read_macro_arg();
                let sub_idx = self.eqtb.count(CountReg::ENUM_I) + 1;
                self.eqtb.set_count(CountReg::ENUM_I, sub_idx, true);
                let letter = ((b'a' + ((sub_idx - 1).clamp(0, 25) as u8)) as char).to_string();
                let in_table = self.env_stack.iter().any(|e| e.starts_with("table"));
                let parent_n = if in_table {
                    self.eqtb.count(CountReg::TABLE_NO) + 1
                } else {
                    self.eqtb.count(CountReg::FIGURE_NO) + 1
                };
                self.last_ref_value = format!("{parent_n}{letter}");
                let mut out = self.tokenize_tex_snippet(
                    &format!("\\par\\noindent\\footnotesize ({letter}) "),
                    span,
                );
                out.extend(body);
                out.extend(self.tokenize_tex_snippet("\\par", span));
                self.push_tokens(out);
            }
            "subcaptionbox" => {
                let _ = self.consume_optional_star();
                let _list_opt = self.try_read_bracket_tokens();
                let heading = self.read_macro_arg();
                let _w_opt = self.try_read_bracket_tokens();
                let _pos_opt = self.try_read_bracket_tokens();
                let body = self.read_macro_arg();
                let sub_idx = self.eqtb.count(CountReg::ENUM_I) + 1;
                self.eqtb.set_count(CountReg::ENUM_I, sub_idx, true);
                let letter = ((b'a' + ((sub_idx - 1).clamp(0, 25) as u8)) as char).to_string();
                let in_table = self.env_stack.iter().any(|e| e.starts_with("table"));
                let parent_n = if in_table {
                    self.eqtb.count(CountReg::TABLE_NO) + 1
                } else {
                    self.eqtb.count(CountReg::FIGURE_NO) + 1
                };
                let parent_s = self.format_counter_with_section(if in_table { "table" } else { "figure" }, parent_n);
                self.last_ref_value = format!("{parent_s}{letter}");
                self.last_ref_kind = String::from(if in_table { "Table" } else { "Figure" });
                let mut out = Vec::with_capacity(body.len() + heading.len() + 96);
                out.extend(self.tokenize_tex_snippet("{\\setbox3996=\\hbox{", span));
                out.extend(body);
                out.extend(self.tokenize_tex_snippet("}\\setbox3997=\\hbox{{\\footnotesize (", span));
                out.extend(Self::str_to_other_tokens(&letter, span));
                let heading_clone = heading.clone();
                if !heading.is_empty() {
                    out.extend(Self::str_to_tokens(") ", span));
                    out.extend(heading);
                }
                if !heading_clone.is_empty() {
                    out.extend(self.tokenize_tex_snippet(
                        "}}\\ifdim \\wd3997>\\wd3996 \\ifdim \\wd3996>48pt \\vtop{\\copy3996\\vskip 4pt\\vbox{\\hsize=\\wd3996\\parindent=0pt\\parskip=0pt\\leftskip=0pt\\rightskip=0pt\\tolerance=9999\\emergencystretch=3em\\noindent\\centering\\footnotesize (",
                        span,
                    ));
                    out.extend(Self::str_to_other_tokens(&letter, span));
                    out.extend(Self::str_to_tokens(") ", span));
                    out.extend(heading_clone);
                    out.extend(self.tokenize_tex_snippet(
                        "\\par}}\\else \\vtop{\\hbox to \\wd3997{\\hss\\copy3996\\hss}\\vskip 4pt\\copy3997}\\fi \\else \\vtop{\\copy3996\\vskip 4pt\\hbox to \\wd3996{\\hss\\copy3997\\hss}}\\fi}",
                        span,
                    ));
                } else {
                    out.extend(self.tokenize_tex_snippet(
                        ")}}\\ifdim \\wd3997>\\wd3996 \\vtop{\\hbox to \\wd3997{\\hss\\copy3996\\hss}\\vskip 4pt\\copy3997}\\else \\vtop{\\copy3996\\vskip 4pt\\hbox to \\wd3996{\\hss\\copy3997\\hss}}\\fi}",
                        span,
                    ));
                }
                self.in_hmode_hint = true;
                self.push_tokens(out);
            }
            "DeclareCaptionLabelSeparator"
            | "DeclareCaptionLabelFormat"
            | "DeclareCaptionFormat"
            | "DeclareCaptionStyle" => {
                let _ = self.consume_optional_star();
                let _ = self.read_macro_arg();
                let _ = self.read_macro_arg();
            }
            "DeclareCaptionSubType" => {
                let _ = self.consume_optional_star();
                let _ = self.try_read_bracket_tokens();
                let _ = self.read_macro_arg();
            }
            "newfloatcommand" => {
                let cmd_s = self.read_braced_or_word_text();
                let _ftype = self.read_macro_arg();
                let _ = self.try_read_bracket_tokens();
                let _ = self.try_read_bracket_tokens();
                let clean = cmd_s.trim().trim_start_matches('\\');
                if !clean.is_empty() {
                    let id = self.interner.intern(clean);
                    self.eqtb.set_cs(
                        id,
                        CsBinding::Primitive(PrimId::Wave3TableCaptionCmd as u16),
                        false,
                    );
                }
            }
            "ffigbox" | "ttabbox" => {
                let o1 = self.try_read_bracket_tokens();
                let o2 = self.try_read_bracket_tokens();
                let o3 = self.try_read_bracket_tokens();
                if o1.is_some() || o2.is_some() || o3.is_some() {
                    self.approximate(span, "\\ffigbox/\\ttabbox: box dimensions ignored");
                }
                let cap = self.read_macro_arg();
                let obj = self.read_macro_arg();
                let mut out = obj;
                out.extend(cap);
                self.push_tokens(out);
            }
            "afterpage" => {
                let body = self.read_macro_arg();
                self.approximate(span, "\\afterpage: material set immediately");
                self.push_tokens(body);
            }
            "floatpagestyle" | "thisfloatpagestyle" | "rotfloatpagestyle" => {
                let _ = self.try_read_bracket_tokens();
                let arg_toks = self.read_macro_arg();
                let style = self.tokens_to_plain_text(&arg_toks).trim().to_ascii_lowercase();
                if name != "rotfloatpagestyle" {
                    let mut flags = self.eqtb.count(CountReg::CAPTION_PAGESTYLE_FLAGS);
                    match style.as_str() {
                        "empty" => {
                            flags = (flags | CountReg::FLOATPAG_FLAG_EMPTY)
                                & !CountReg::FLOATPAG_FLAG_HEADINGS;
                        }
                        "headings" | "myheadings" | "fancy" => {
                            flags = (flags | CountReg::FLOATPAG_FLAG_HEADINGS)
                                & !CountReg::FLOATPAG_FLAG_EMPTY;
                        }
                        "plain" => {
                            flags &= !(CountReg::FLOATPAG_FLAG_EMPTY
                                | CountReg::FLOATPAG_FLAG_HEADINGS);
                        }
                        _ => {}
                    }
                    self.eqtb
                        .set_count(CountReg::CAPTION_PAGESTYLE_FLAGS, flags, true);
                }
            }
            _ => {
                let _ = self.try_read_bracket_tokens();
                let _ = self.read_macro_arg();
            }
        }
        None
    }

    pub(in crate::vm) fn apply_caption_options(&mut self, opt_str: &str, global: bool) {
        let mut flags = self.eqtb.count(CountReg::CAPTION_PAGESTYLE_FLAGS);
        let apply_token = |tok: &str, flags: &mut i32, apply_label: bool, apply_text: bool| {
            let t = tok.trim().trim_matches(|c| c == '{' || c == '}').trim();
            match t.to_ascii_lowercase().as_str() {
                "small" => {
                    *flags = (*flags | CountReg::CAP_FLAG_SMALL)
                        & !(CountReg::CAP_FLAG_FOOTNOTE | CountReg::CAP_FLAG_SCRIPT);
                }
                "footnotesize" => {
                    *flags = (*flags | CountReg::CAP_FLAG_FOOTNOTE)
                        & !(CountReg::CAP_FLAG_SMALL | CountReg::CAP_FLAG_SCRIPT);
                }
                "scriptsize" | "tiny" => {
                    *flags = (*flags | CountReg::CAP_FLAG_SCRIPT)
                        & !(CountReg::CAP_FLAG_SMALL | CountReg::CAP_FLAG_FOOTNOTE);
                }
                "normalsize" => {
                    *flags &= !(CountReg::CAP_FLAG_SMALL
                        | CountReg::CAP_FLAG_FOOTNOTE
                        | CountReg::CAP_FLAG_SCRIPT);
                }
                "bf" | "bfseries" if apply_label => {
                    *flags |= CountReg::CAP_FLAG_BF_LABEL;
                }
                "md" | "mdseries" | "rm" | "normalfont" if apply_label => {
                    *flags &= !CountReg::CAP_FLAG_BF_LABEL;
                }
                "it" | "itshape" | "sl" | "slshape" if apply_text => {
                    *flags |= CountReg::CAP_FLAG_IT_TEXT;
                }
                "up" | "upshape" | "rm" | "normalfont" if apply_text => {
                    *flags &= !CountReg::CAP_FLAG_IT_TEXT;
                }
                _ => {}
            }
        };
        for item in super::classes::split_top_level_commas(opt_str) {
            let trimmed = item.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Some((k_raw, v_raw)) = trimmed.split_once('=') {
                let k = k_raw.trim().to_ascii_lowercase();
                let v = v_raw.trim().trim_matches(|c| c == '{' || c == '}');
                match k.as_str() {
                    "font" => {
                        for sub in v.split(',') {
                            apply_token(sub, &mut flags, true, true);
                        }
                    }
                    "labelfont" => {
                        for sub in v.split(',') {
                            apply_token(sub, &mut flags, true, false);
                        }
                    }
                    "textfont" => {
                        for sub in v.split(',') {
                            apply_token(sub, &mut flags, false, true);
                        }
                    }
                    "skip" | "aboveskip" => {
                        let d = self.parse_dimen_from_str(v);
                        if d.sp() >= 0 {
                            self.eqtb.set_skip(
                                SkipReg::LATEX_ABOVECAPTIONSKIP,
                                GlueSpec::fixed(d),
                                global,
                            );
                        }
                    }
                    "belowskip" => {
                        let d = self.parse_dimen_from_str(v);
                        if d.sp() >= 0 {
                            self.eqtb.set_skip(
                                SkipReg::LATEX_BELOWCAPTIONSKIP,
                                GlueSpec::fixed(d),
                                global,
                            );
                        }
                    }
                    _ => {}
                }
            } else {
                apply_token(trimmed, &mut flags, true, true);
            }
        }
        self.eqtb
            .set_count(CountReg::CAPTION_PAGESTYLE_FLAGS, flags, global);
    }
}
