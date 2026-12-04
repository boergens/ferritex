//! `\begin`/`\end`, lists, counters, `\newenvironment`, theorem fallbacks.

use crate::vm::*;

impl<'a> TexVm<'a> {
    /// `dispatch_primitive` for `PrimId::BeginEnv`.
    pub(in crate::vm) fn prim_begin_env(&mut self, span: SourceSpan) -> Option<StomachCommand> {
        let env = self.read_braced_or_word_text().trim().to_string();
        if let Some(spec) = self.theorem_defs.get(&env).cloned() {
            let opt_note = self
                .try_read_bracket_tokens()
                .map(|t| self.tokens_to_plain_text(&t));
            self.open_group();
            let num_part = if spec.numbered {
                let n = self.eqtb.count(spec.counter_reg) + 1;
                self.eqtb.set_count(spec.counter_reg, n, true);
                let formatted = if spec.within_section {
                    let sec = self.eqtb.count(CountReg::SECTION_NO).max(1);
                    format!("{sec}.{n}")
                } else {
                    format!("{n}")
                };
                self.last_ref_value = formatted.clone();
                self.last_ref_kind = spec.title.clone();
                Some(formatted)
            } else {
                None
            };
            let base_hdr = match num_part {
                Some(ref num_s) => format!("{} {num_s}", spec.title),
                None => spec.title.clone(),
            };
            let header = match opt_note {
                Some(note) if !note.is_empty() => format!("{base_hdr} ({note})."),
                _ => format!("{base_hdr}."),
            };
            if spec.italic_body {
                let fk = self.apply_font_style_transform(FontStyle::Italic);
                self.eqtb.set_font(fk, false);
            }
            self.env_stack.push(env);
            return Some(StomachCommand::BeginTheoremLike {
                header,
                italic_body: spec.italic_body,
                proof: false,
                span,
            });
        }

        if let Some(res) = self.try_begin_science_env(&env, span) {
            return res;
        }

        match env.as_str() {
            "document" => {
                if self.in_document {
                    self.env_stack.push(String::from("__nested_document"));
                    return None;
                }
                self.in_document = true;
                let doc_mark = self.interner.intern("__ftx_in_doc_marker");
                self.eqtb.set_cs(
                    doc_mark,
                    CsBinding::Primitive(PrimId::Relax as u16),
                    true,
                );
                let sci_doc_toks = self.on_begin_science_document(span);
                if !self.at_begin_document_hooks.is_empty() || !sci_doc_toks.is_empty() {
                    let hooks = core::mem::take(&mut self.at_begin_document_hooks);
                    let mut combined = Vec::new();
                    for h in hooks {
                        combined.extend(h);
                    }
                    combined.extend(sci_doc_toks);
                    self.push_tokens(combined);
                }
                let (safe_offset, line) = self.current_safe_main_cursor();
                return Some(StomachCommand::BeginDocument { safe_offset, line });
            }
            "abstract" => {
                if self.is_before_begin_document() {
                    self.defer_preamble_abstract(span);
                    return None;
                }
                let need_frontmatter_title = self.env_stack.iter().any(|e| e == "frontmatter")
                    && !self.title_text.is_empty()
                    && !self.env_stack.iter().any(|e| e == "__ftx_titled_fm");
                if need_frontmatter_title {
                    self.env_stack.push(String::from("__ftx_titled_fm"));
                    let mut reopen = self.tokenize_tex_snippet("\\begin{abstract}", span);
                    self.push_tokens(reopen.drain(..).collect());
                    return Some(self.make_title_command(span));
                }
                if let Some(conf_res) = self.try_begin_conf_style_abstract(span) {
                    return conf_res;
                }
                self.open_group();
                self.env_stack.push(env.clone());
                self.push_env_hook(&format!("__ftx_env_beg_{env}"));
                if self.is_revtex_class() && !self.revtex_maketitle_done() {
                    self.prepare_revtex_abstract_body(span);
                }
                return Some(StomachCommand::BeginAbstract { span });
            }
            "tabular" | "tabular*" | "tabularx" | "tabulary" | "longtable"
            | "supertabular" | "mpsupertabular" | "xtabular" | "oldtabular" | "tabu"
            | "longtabu" | "deluxetable" | "deluxetable*" => {
                return Some(self.begin_alignment_table_env(&env, span));
            }
            "comment" | "filecontents" | "filecontents*" | "CCSXML" | "pspicture"
            | "pspicture*" | "pgfpicture" | "forest" | "bchart" | "dependency"
            | "tikzonimage" | "fmffile" | "tocentry" | "anonsuppress"
            | "sequencediagram" => {
                let _ = self.read_raw_verbatim_env(&env);
                if !matches!(
                    env.as_str(),
                    "comment" | "filecontents" | "filecontents*" | "CCSXML" | "anonsuppress"
                ) {
                    self.approximate(span, format!("{env} environment: picture dropped"));
                }
                return None;
            }
            "equation" | "equation*" | "displaymath" | "align" | "align*" | "gather"
            | "gather*" | "multline" | "multline*" | "flalign" | "flalign*"
            | "eqnarray" | "eqnarray*" | "alignat" | "alignat*" | "xalignat"
            | "xalignat*" | "xxalignat" | "IEEEeqnarray" | "IEEEeqnarray*"
            | "numcases" | "subnumcases" | "empheq" | "dmath" | "dmath*" | "tikzcd" => {
                if matches!(
                    env.as_str(),
                    "IEEEeqnarray" | "IEEEeqnarray*" | "empheq" | "tikzcd"
                ) {
                    let _ = self.try_read_bracket_tokens();
                }
                if env.starts_with("alignat")
                    || env.starts_with("xalignat")
                    || env == "xxalignat"
                    || env.starts_with("IEEEeqnarray")
                    || env == "numcases"
                    || env == "subnumcases"
                    || env == "empheq"
                {
                    let _ = self.read_braced_or_word_text();
                }
                self.in_hmode_hint = false;
                let numbered = !env.ends_with('*')
                    && env != "displaymath"
                    && env != "xxalignat"
                    && env != "tikzcd";
                let base = env.trim_end_matches('*');
                let kind = match base {
                    "equation" | "displaymath" => DisplayKind::Single,
                    "gather" => DisplayKind::Gather,
                    "multline" => DisplayKind::Multline,
                    _ => DisplayKind::Align,
                };
                let (rows, menv) = self.scan_display(
                    math::MathEnd {
                        env: Some(env.clone()),
                        ..Default::default()
                    },
                    kind,
                    numbered,
                );
                let (safe_offset, line) = self.current_safe_main_cursor();
                return Some(StomachCommand::DisplayMath {
                    rows,
                    kind,
                    from_bracket: false,
                    env: menv,
                    color_rgba: self.eqtb.color_rgba(),
                    span,
                    safe_offset,
                    line,
                });
            }
            "theorem" | "lemma" | "proposition" | "corollary" | "definition" | "remark" => {
                let opt_note = self
                    .try_read_bracket_tokens()
                    .map(|t| self.tokens_to_plain_text(&t));
                self.open_group();
                let n = self.eqtb.count(CountReg::THEOREM_NO) + 1;
                self.eqtb.set_count(CountReg::THEOREM_NO, n, true);
                let num_s = self.format_counter_with_section(&env, n);
                self.last_ref_value = num_s.clone();
                let cap_name = {
                    let mut c = env.chars();
                    match c.next() {
                        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
                        None => env.clone(),
                    }
                };
                let header = match opt_note {
                    Some(note) if !note.is_empty() => format!("{cap_name} {num_s} ({note})."),
                    _ => format!("{cap_name} {num_s}."),
                };
                let italic_body = !matches!(env.as_str(), "definition" | "remark");
                if italic_body {
                    let fk = self.apply_font_style_transform(FontStyle::Italic);
                    self.eqtb.set_font(fk, false);
                }
                self.env_stack.push(env);
                return Some(StomachCommand::BeginTheoremLike {
                    header,
                    italic_body,
                    proof: false,
                    span,
                });
            }
            "proof" | "IEEEproof" => {
                let opt_note = self
                    .try_read_bracket_tokens()
                    .map(|t| self.tokens_to_plain_text(&t));
                self.open_group();
                let header = opt_note
                    .filter(|s| !s.is_empty())
                    .map(|s| format!("{s}."))
                    .unwrap_or_else(|| "Proof.".into());
                self.env_stack.push(env);
                return Some(StomachCommand::BeginTheoremLike {
                    header,
                    italic_body: false,
                    proof: true,
                    span,
                });
            }
            "math" => {
                self.in_hmode_hint = true;
                let formula = self.scan_inline_formula(math::MathEnd {
                    env: Some(String::from("math")),
                    ..Default::default()
                });
                return Some(StomachCommand::InlineMath {
                    formula,
                    color_rgba: self.eqtb.color_rgba(),
                    span,
                });
            }
            "itemize" | "enumerate" | "description" | "compactitem" | "compactenum"
            | "compactdesc" | "inparaenum" | "inparaitem" | "inparadesc" | "asparaenum"
            | "asparaitem" | "asparadesc" | "itemize*" | "enumerate*"
            | "description*" => {
                let is_std_12pt = (self.eqtb.count(super::classes::LAYOUT_CLASS_REG) & 0xFF) == 0
                    && self.eqtb.count(CountReg::STANDARD_CLASS) != 0
                    && self.eqtb.count(CountReg::CLASS_PT) == 12;
                if is_std_12pt && self.in_hmode_hint {
                    self.in_hmode_hint = false;
                    self.push_tex_snippet(&format!("\\begin{{{env}}}"), span);
                    let (safe_offset, line) = self.current_safe_main_cursor();
                    return Some(StomachCommand::EndParagraph {
                        span,
                        safe_offset,
                        line,
                    });
                }
                let is_enum_env = matches!(
                    env.as_str(),
                    "enumerate" | "enumerate*" | "compactenum" | "inparaenum" | "asparaenum"
                );
                let opt = self
                    .try_read_bracket_tokens()
                    .map(|t| self.tokens_to_plain_text(&t));
                self.open_group();
                let depth = self.eqtb.count(CountReg::ITEM_DEPTH) + 1;
                self.eqtb.set_count(CountReg::ITEM_DEPTH, depth, false);
                if is_std_12pt && !env.starts_with("compact") && !env.starts_with("inpara") {
                    self.eqtb.set_dimen(
                        DimenReg::PARINDENT,
                        self.eqtb.dimen(DimenReg::LATEX_LISTPARINDENT),
                        false,
                    );
                    let ps = if depth == 1 {
                        self.eqtb.skip(SkipReg::LATEX_PARSEP)
                    } else {
                        GlueSpec::new(
                            Scaled::from_pt_f64(2.5),
                            Scaled::ONE_PT,
                            Scaled::ONE_PT,
                        )
                    };
                    self.eqtb.set_skip(SkipReg::PARSKIP, ps, false);
                }
                if is_enum_env {
                    self.eqtb.set_count(CountReg::ENUM_I, 0, false);
                    let style = opt
                        .as_deref()
                        .map(Self::parse_enumerate_label_style)
                        .unwrap_or(0);
                    self.eqtb
                        .set_count(CountReg::ENUM_LABEL_STYLE, style, false);
                }
                self.env_stack.push(if is_enum_env {
                    String::from("enumerate")
                } else if env.contains("desc") {
                    String::from("description")
                } else {
                    String::from("itemize")
                });
                return None;
            }
            "list" => {
                let default_lbl = self.read_macro_arg();
                let decls = self.read_macro_arg();
                if !default_lbl.is_empty() {
                    self.approximate(span, "list environment: default label ignored");
                }
                self.open_group();
                let depth = self.eqtb.count(CountReg::ITEM_DEPTH) + 1;
                self.eqtb.set_count(CountReg::ITEM_DEPTH, depth, false);
                self.env_stack.push(String::from("list"));
                self.push_tokens(decls);
                return None;
            }
            "wrapfigure" | "wraptable" | "floatingfigure" | "floatingtable" => {
                let _lines = self.try_read_bracket_tokens();
                if matches!(env.as_str(), "wrapfigure" | "wraptable") {
                    let _place = self.read_braced_or_word_text();
                    let _overhang = self.try_read_bracket_tokens();
                }
                let w_toks = self.read_macro_arg();
                let w_str = self.tokens_to_serialized_tex(&w_toks);
                let sub_w = self.parse_dimen_from_str(&w_str);
                self.approximate(span, format!("{env}: text not wrapped (set as a here-float)"));
                self.open_group();
                if sub_w.sp() > 0 {
                    self.eqtb.set_dimen(DimenReg::HSIZE, sub_w, false);
                    self.eqtb.set_dimen(DimenReg::FULL_TEXTWIDTH, sub_w, false);
                    self.eqtb.set_dimen(DimenReg::COLUMNWIDTH, sub_w, false);
                    self.eqtb.set_dimen(DimenReg::LATEX_LINEWIDTH, sub_w, false);
                }
                self.env_stack.push(env);
                return Some(StomachCommand::BeginFloat {
                    placement_spec: String::from("h"),
                    spanning: false,
                    top_rule: false,
                });
            }
            "multicols" | "multicols*" => {
                let requested = self
                    .read_braced_or_word_text()
                    .trim()
                    .parse::<u8>()
                    .unwrap_or(2);
                let cols = requested.clamp(1, 2);
                if cols != requested {
                    self.approximate(span, "multicols: more than two columns set as two");
                }
                let pre = self.try_read_bracket_tokens();
                if pre.is_some() {
                    self.approximate(span, "multicols: spanning preamble text dropped");
                }
                self.open_group();
                self.env_stack.push(env);
                return Some(StomachCommand::SetColumns {
                    columns: cols,
                    spanning_header: false,
                });
            }
            "adjustbox" => {
                let _cfg = self.read_macro_arg();
                self.approximate(span, "adjustbox: options ignored");
                self.open_group();
                self.env_stack.push(env);
                return None;
            }
            "flushleft" | "FlushLeft" => {
                self.open_group();
                self.env_stack.push(env);
                let fil = GlueSpec {
                    width: Scaled::ZERO,
                    stretch: Scaled::ONE_PT,
                    stretch_order: GlueOrder::Fil,
                    shrink: Scaled::ZERO,
                    shrink_order: GlueOrder::Normal,
                };
                self.eqtb.set_skip(SkipReg::LEFT_SKIP, GlueSpec::ZERO, false);
                self.eqtb.set_skip(SkipReg::RIGHT_SKIP, fil, false);
                self.eqtb.set_dimen(DimenReg::PARINDENT, Scaled::ZERO, false);
                return None;
            }
            "flushright" | "FlushRight" => {
                self.open_group();
                self.env_stack.push(env);
                let fil = GlueSpec {
                    width: Scaled::ZERO,
                    stretch: Scaled::ONE_PT,
                    stretch_order: GlueOrder::Fil,
                    shrink: Scaled::ZERO,
                    shrink_order: GlueOrder::Normal,
                };
                self.eqtb.set_skip(SkipReg::LEFT_SKIP, fil, false);
                self.eqtb.set_skip(SkipReg::RIGHT_SKIP, GlueSpec::ZERO, false);
                self.eqtb.set_dimen(DimenReg::PARINDENT, Scaled::ZERO, false);
                return None;
            }
            "quote" | "quotation" | "verse" | "displayquote" | "blockquote" => {
                if self.in_hmode_hint {
                    self.in_hmode_hint = false;
                    self.push_tex_snippet(&format!("\\begin{{{env}}}"), span);
                    let (safe_offset, line) = self.current_safe_main_cursor();
                    return Some(StomachCommand::EndParagraph {
                        span,
                        safe_offset,
                        line,
                    });
                }
                if matches!(env.as_str(), "displayquote" | "blockquote") {
                    let _ = self.try_read_bracket_tokens();
                    let _ = self.try_read_bracket_tokens();
                }
                self.open_group();
                let is_std_12pt = (self.eqtb.count(super::classes::LAYOUT_CLASS_REG) & 0xFF) == 0
                    && self.eqtb.count(CountReg::STANDARD_CLASS) != 0
                    && self.eqtb.count(CountReg::CLASS_PT) == 12;
                let margin_w = if is_std_12pt {
                    self.eqtb
                        .dimen(DimenReg::LATEX_LEFTMARGINI)
                        .max(Scaled::from_pt_f64(25.0))
                } else {
                    Scaled::from_pt_f64(25.0)
                };
                let cur_l = self.eqtb.skip(SkipReg::LEFT_SKIP);
                let cur_r = self.eqtb.skip(SkipReg::RIGHT_SKIP);
                self.eqtb.set_skip(
                    SkipReg::LEFT_SKIP,
                    GlueSpec::fixed(cur_l.width + margin_w),
                    false,
                );
                self.eqtb.set_skip(
                    SkipReg::RIGHT_SKIP,
                    GlueSpec::fixed(cur_r.width + margin_w),
                    false,
                );
                if env == "quotation" {
                    let q_pi = if is_std_12pt { 18.0 } else { 15.0 };
                    self.eqtb
                        .set_dimen(DimenReg::PARINDENT, Scaled::from_pt_f64(q_pi), false);
                    self.eqtb.set_skip(
                        SkipReg::PARSKIP,
                        GlueSpec::new(Scaled::ZERO, Scaled::ONE_PT, Scaled::ZERO),
                        false,
                    );
                } else {
                    self.eqtb.set_dimen(DimenReg::PARINDENT, Scaled::ZERO, false);
                    let q_ps = if is_std_12pt {
                        self.eqtb.skip(SkipReg::LATEX_PARSEP)
                    } else {
                        GlueSpec::new(
                            Scaled::from_pt_f64(4.0),
                            Scaled::from_pt_f64(2.0),
                            Scaled::ONE_PT,
                        )
                    };
                    self.eqtb.set_skip(SkipReg::PARSKIP, q_ps, false);
                }
                self.env_stack.push(env.clone());
                self.push_env_hook(&format!("__ftx_env_beg_{env}"));
                let (safe_offset, line) = self.current_safe_main_cursor();
                let top_glue = if is_std_12pt {
                    self.eqtb.skip(SkipReg::LATEX_TOPSEP)
                } else {
                    GlueSpec::new(
                        Scaled::from_pt_f64(8.0),
                        Scaled::from_pt_f64(2.0),
                        Scaled::from_pt_f64(4.0),
                    )
                };
                return Some(StomachCommand::VSkip {
                    glue: top_glue,
                    star: false,
                    span,
                    safe_offset,
                    line,
                });
            }
            "adjustwidth" | "adjustwidth*" | "addmargin" => {
                if self.in_hmode_hint {
                    self.in_hmode_hint = false;
                    self.push_tex_snippet(&format!("\\begin{{{env}}}"), span);
                    let (safe_offset, line) = self.current_safe_main_cursor();
                    return Some(StomachCommand::EndParagraph {
                        span,
                        safe_offset,
                        line,
                    });
                }
                let (dl, dr) = if env == "addmargin" {
                    let opt_l = self.try_read_bracket_tokens();
                    let arg = self.read_macro_arg();
                    let arg_s = self.tokens_to_serialized_tex(&arg);
                    let d_main = self.parse_dimen_from_str(&arg_s);
                    if let Some(lt) = opt_l {
                        let ls = self.tokens_to_serialized_tex(&lt);
                        (self.parse_dimen_from_str(&ls), d_main)
                    } else {
                        (d_main, d_main)
                    }
                } else {
                    let l_toks = self.read_macro_arg();
                    let r_toks = self.read_macro_arg();
                    let ls = self.tokens_to_serialized_tex(&l_toks);
                    let rs = self.tokens_to_serialized_tex(&r_toks);
                    (self.parse_dimen_from_str(&ls), self.parse_dimen_from_str(&rs))
                };
                self.open_group();
                let cur_l = self.eqtb.skip(SkipReg::LEFT_SKIP);
                let cur_r = self.eqtb.skip(SkipReg::RIGHT_SKIP);
                self.eqtb.set_skip(
                    SkipReg::LEFT_SKIP,
                    GlueSpec::fixed(cur_l.width + dl),
                    false,
                );
                self.eqtb.set_skip(
                    SkipReg::RIGHT_SKIP,
                    GlueSpec::fixed(cur_r.width + dr),
                    false,
                );
                self.env_stack.push(env.clone());
                self.push_env_hook(&format!("__ftx_env_beg_{env}"));
                return None;
            }
            "sloppypar" => {
                if self.in_hmode_hint {
                    self.in_hmode_hint = false;
                    self.push_tex_snippet("\\begin{sloppypar}", span);
                    let (safe_offset, line) = self.current_safe_main_cursor();
                    return Some(StomachCommand::EndParagraph {
                        span,
                        safe_offset,
                        line,
                    });
                }
                self.open_group();
                let em = self.fonts.em_quad(self.eqtb.font());
                self.eqtb.set_count(CountReg::TOLERANCE, 9999, false);
                self.eqtb.set_dimen(
                    DimenReg::EMERGENCY_STRETCH,
                    Scaled::from_sp(em.sp().saturating_mul(3)),
                    false,
                );
                self.eqtb
                    .set_dimen(DimenReg::HFUZZ, Scaled::from_pt_f64(0.5), false);
                self.eqtb
                    .set_dimen(DimenReg::VFUZZ, Scaled::from_pt_f64(0.5), false);
                self.env_stack.push(env.clone());
                self.push_env_hook("__ftx_env_beg_sloppypar");
                return None;
            }
            "alltt" => {
                self.open_group();
                let fk = FontKey::styled(FontStyle::Typewriter, self.eqtb.font().size_sp);
                self.eqtb.set_font(fk, false);
                self.env_stack.push(env.clone());
                self.push_env_hook("__ftx_env_beg_alltt");
                return None;
            }
            "subequations" => {
                let parent_n = self.eqtb.count(CountReg::EQUATION_NO) + 1;
                self.eqtb.set_count(CountReg::EQUATION_NO, parent_n, true);
                let parent_str = self.format_equation_number(parent_n);
                self.last_ref_value = parent_str.clone();
                self.last_ref_kind = String::from("Equation");
                self.open_group();
                let saved_id = self.interner.intern("__ftx_subeq_saved");
                self.eqtb.set_cs(
                    saved_id,
                    CsBinding::CharDef(parent_n.clamp(0, 65535) as u16),
                    false,
                );
                self.define_simple_macro("__ftx_subeq_prefix", 0, &parent_str, span);
                self.eqtb.set_count(CountReg::EQUATION_NO, 0, true);
                self.env_stack.push(env.clone());
                self.push_env_hook("__ftx_env_beg_subequations");
                return None;
            }
            "landscape" => {
                if self.env_stack.last().is_some_and(|e| e == "__ftx_lscape_cleared") {
                    self.env_stack.pop();
                    self.open_group();
                    let pw = self.eqtb.dimen(DimenReg::PDF_PAGE_WIDTH);
                    let ph = self.eqtb.dimen(DimenReg::PDF_PAGE_HEIGHT);
                    let old_tw = self
                        .eqtb
                        .dimen(DimenReg::FULL_TEXTWIDTH)
                        .max(self.eqtb.dimen(DimenReg::HSIZE));
                    let old_vs = self.eqtb.dimen(DimenReg::VSIZE);
                    let old_ho = self.eqtb.dimen(DimenReg::HOFFSET);
                    let old_vo = self.eqtb.dimen(DimenReg::VOFFSET);
                    if pw < ph {
                        self.eqtb.set_dimen(DimenReg::PDF_PAGE_WIDTH, ph, false);
                        self.eqtb.set_dimen(DimenReg::PDF_PAGE_HEIGHT, pw, false);
                    }
                    if old_vs.sp() > 0 && old_tw.sp() > 0 {
                        let cols = self.eqtb.count(CountReg::COLUMN_COUNT);
                        let cs = self.eqtb.dimen(DimenReg::COLUMN_SEP);
                        let col_w = if cols >= 2 {
                            Scaled::from_sp(((old_vs - cs).sp()).max(1) / 2)
                        } else {
                            old_vs
                        };
                        self.eqtb.set_dimen(DimenReg::FULL_TEXTWIDTH, old_vs, false);
                        self.eqtb.set_dimen(DimenReg::HSIZE, col_w, false);
                        self.eqtb.set_dimen(DimenReg::COLUMNWIDTH, col_w, false);
                        self.eqtb.set_dimen(DimenReg::LATEX_LINEWIDTH, col_w, false);
                        self.eqtb.set_dimen(DimenReg::VSIZE, old_tw, false);
                        self.eqtb.set_dimen(DimenReg::HOFFSET, old_vo, false);
                        self.eqtb.set_dimen(DimenReg::VOFFSET, old_ho, false);
                    }
                    self.env_stack.push(env);
                    return None;
                }
                self.in_hmode_hint = false;
                self.env_stack.push(String::from("__ftx_lscape_cleared"));
                self.push_tex_snippet("\\begin{landscape}", span);
                let (safe_offset, line) = self.current_safe_main_cursor();
                return Some(StomachCommand::NewPage {
                    clear_page: true,
                    safe_offset,
                    line,
                });
            }
            "titlepage"
            | "frontmatter"
            | "framed"
            | "shaded"
            | "tcolorbox"
            | "threeparttable"
            | "tablenotes"
            | "spacing"
            | "IEEEbiography"
            | "IEEEbiographynophoto"
            | "keyword"
            | "keywords"
            | "IEEEkeywords"
            | "AMS"
            | "widetext"
            | "ruledtabular"
            | "@twocolumnfalse"
            | "trivlist"
            | "indented"
            | "icmlauthorlist"
            | "acronym"
            | "tabbing"
            | "CJK"
            | "CJK*"
            | "savenotes"
            | "NoHyper"
            | "linenomath"
            | "linenomath*"
            | "mdframed"
            | "singlespace"
            | "onehalfspace"
            | "doublespace"
            | "turn"
            | "rotate"
            | "sideways"
            | "turnpage"
            | "textblock"
            | "textblock*"
            | "biography"
            | "TitlePage"
            | "IAENGkeywords"
            | "bibunit"
            | "bibdiv"
            | "mathpar"
            | "program"
            | "floatrow"
            | "bytefield"
            | "aug"
            | "supplement"
            | "samepage"
            | "longtab"
            | "longrotatetable"
            | "suppinfo"
            | "graphicalabstract"
            | "fleqn"
            | "hangparas"
            | "codebox"
            | "contact"
            | "lrbox"
            | "bottomstuff"
            | "APACrefauthors"
            | "APACrefURL" => {
                if matches!(
                    env.as_str(),
                    "tcolorbox"
                        | "tablenotes"
                        | "IEEEbiography"
                        | "acronym"
                        | "mdframed"
                        | "biography"
                        | "bibunit"
                        | "floatrow"
                        | "bytefield"
                        | "supplement"
                        | "APACrefURL"
                ) {
                    let _ = self.try_read_bracket_tokens();
                }
                if matches!(
                    env.as_str(),
                    "spacing"
                        | "IEEEbiography"
                        | "IEEEbiographynophoto"
                        | "turn"
                        | "rotate"
                        | "biography"
                        | "bytefield"
                        | "lrbox"
                ) {
                    let _ = self.read_macro_arg();
                }
                if matches!(env.as_str(), "CJK" | "CJK*" | "hangparas") {
                    let _ = self.read_braced_or_word_text();
                    let _ = self.read_braced_or_word_text();
                }
                if matches!(env.as_str(), "textblock" | "textblock*") {
                    let _ = self.read_braced_or_word_text();
                    let _ = self.try_read_bracket_tokens();
                    let _ = self.try_read_paren_text();
                }
                // These environments are passed through: the body is typeset as ordinary text.
                // The rest (titlepage, keywords, savenotes, NoHyper, threeparttable, ...) look
                // the same in LaTeX or are handled by their hooks.
                let approx = match env.as_str() {
                    "indented" | "hangparas" => "margins not changed",
                    "framed" | "shaded" | "tcolorbox" | "mdframed" | "codebox" => {
                        "frame/shading dropped"
                    }
                    "sideways" | "turn" | "rotate" | "turnpage" | "longrotatetable" => {
                        "rotation dropped"
                    }
                    "spacing" | "onehalfspace" | "doublespace" => "line spacing not changed",
                    "widetext" => "not set across both columns",
                    "ruledtabular" => "rules dropped",
                    "tabbing" => "tab stops ignored",
                    "textblock" | "textblock*" => "absolute position ignored",
                    "fleqn" => "equations not set flush left",
                    "mathpar" | "bytefield" | "program" | "floatrow" => "layout not emulated",
                    _ => "",
                };
                if !approx.is_empty() {
                    self.approximate(span, format!("{env} environment: {approx}"));
                }
                self.open_group();
                self.env_stack.push(env.clone());
                if matches!(
                    env.as_str(),
                    "keyword" | "keywords" | "IEEEkeywords" | "AMS" | "IAENGkeywords"
                ) {
                    let cls_flags = self.eqtb.count(super::classes::LAYOUT_CLASS_REG);
                    let cls_kind = cls_flags & 0xFF;
                    if cls_kind == 1 {
                        let is_compsoc =
                            (cls_flags & super::classes::LAYOUT_FLAG_IEEE_COMPSOC) != 0;
                        let ieee_kw = if is_compsoc {
                            "\\par\\vspace{5pt}\\fontsize{9}{10.5}\\selectfont\\bfseries\\noindent\\textit{Index Terms}---\\ignorespaces "
                        } else {
                            "\\par\\fontsize{9}{10}\\selectfont\\bfseries\\indent\\textit{Index Terms}---\\ignorespaces "
                        };
                        self.push_scantokens_str(ieee_kw, span);
                    } else {
                        let kw_prefix = self
                            .conf_style_keywords_env_prefix()
                            .unwrap_or("\\par\\noindent\\textbf{Keywords: }");
                        self.push_scantokens_str(kw_prefix, span);
                    }
                }
                self.push_env_hook(&format!("__ftx_env_beg_{env}"));
                return None;
            }
            "acknowledgments" | "acknowledgements" | "acknowledgment"
            | "acknowledgement" | "Acknowledgement" | "Acknowledgements" | "ack"
            | "acks" => {
                let ack_level = if self.is_acm_or_sigalt_class() { 1 } else { 2 };
                self.open_group();
                self.env_stack.push(env);
                let (safe_offset, line) = self.current_safe_main_cursor();
                return Some(StomachCommand::SectionHeading {
                    level: ack_level,
                    number: None,
                    title: String::from("Acknowledgments"),
                    rich_title: Vec::new(),
                    span,
                    safe_offset,
                    line,
                });
            }
            "biblist" => {
                let _ = self.consume_optional_star();
                let _ = self.try_read_bracket_tokens();
                self.open_group();
                self.env_stack.push(env);
                let (safe_offset, line) = self.current_safe_main_cursor();
                return Some(StomachCommand::SectionHeading {
                    level: 1,
                    number: None,
                    title: String::from("References"),
                    rich_title: Vec::new(),
                    span,
                    safe_offset,
                    line,
                });
            }
            "picture" => {
                let u = self.current_unitlength();
                let (w_sp, h_sp) = self
                    .try_read_paren_text()
                    .map(|s| self.parse_picture_pair(&s, u))
                    .unwrap_or((0, 0));
                let (x0_sp, y0_sp) = self
                    .try_read_paren_text()
                    .map(|s| self.parse_picture_pair(&s, u))
                    .unwrap_or((0, 0));
                self.open_group();
                self.define_simple_macro("__ftx_pic_ht", 0, &h_sp.max(0).to_string(), span);
                self.env_stack.push(env);
                self.in_hmode_hint = true;
                let neg_x0 = -x0_sp;
                let shift_cmd = if y0_sp >= 0 {
                    format!("\\lower {y0_sp}sp")
                } else {
                    format!("\\raise {}sp", -y0_sp)
                };
                let open_snip = format!(
                    "\\setbox0=\\hbox to {}sp{{\\kern {neg_x0}sp{shift_cmd}\\hbox to 0pt{{\\ignorespaces ",
                    w_sp.max(0),
                );
                self.push_scantokens_str(&open_snip, span);
                return None;
            }
            "overpic" => {
                let opt_s = self
                    .try_read_bracket_tokens()
                    .map(|t| self.tokens_to_serialized_tex(&t))
                    .unwrap_or_default();
                let raw_file = self.read_braced_or_word_text();
                self.open_group();
                self.env_stack.push(env);
                self.in_hmode_hint = true;
                return Some(self.build_includegraphics_cmd(&opt_s, &raw_file, span));
            }
            "restatable" | "restatable*" => {
                let opt_note = self
                    .try_read_bracket_tokens()
                    .map(|t| self.tokens_to_plain_text(&t));
                let inner_env = self.read_braced_or_word_text();
                let macro_name = self.read_braced_or_word_text();
                let mclean = macro_name.trim().trim_start_matches('\\');
                if !mclean.is_empty() {
                    self.define_simple_macro(mclean, 0, "", span);
                }
                self.open_group();
                let n = self.eqtb.count(CountReg::THEOREM_NO) + 1;
                self.eqtb.set_count(CountReg::THEOREM_NO, n, true);
                self.last_ref_value = n.to_string();
                let cap = {
                    let mut c = inner_env.trim().chars();
                    match c.next() {
                        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
                        None => String::from("Theorem"),
                    }
                };
                let header = match opt_note {
                    Some(note) if !note.is_empty() => format!("{cap} {n} ({note})."),
                    _ => format!("{cap} {n}."),
                };
                let fk = self.apply_font_style_transform(FontStyle::Italic);
                self.eqtb.set_font(fk, false);
                self.env_stack.push(env);
                return Some(StomachCommand::BeginTheoremLike {
                    header,
                    italic_body: true,
                    proof: false,
                    span,
                });
            }
            "center" => {
                if self.in_hmode_hint {
                    self.in_hmode_hint = false;
                    self.push_tex_snippet("\\begin{center}", span);
                    let (safe_offset, line) = self.current_safe_main_cursor();
                    return Some(StomachCommand::EndParagraph {
                        span,
                        safe_offset,
                        line,
                    });
                }
                self.open_group();
                self.set_local_centering_flag(true);
                self.env_stack.push(env);
                self.push_tex_snippet("\\centering ", span);
                let (safe_offset, line) = self.current_safe_main_cursor();
                return Some(StomachCommand::VSkip {
                    glue: GlueSpec::new(
                        Scaled::from_pt_f64(6.0),
                        Scaled::from_pt_f64(2.0),
                        Scaled::from_pt_f64(2.0),
                    ),
                    star: false,
                    span,
                    safe_offset,
                    line,
                });
            }
            "tikzpicture" => {
                let pic_opts = self
                    .try_read_bracket_tokens()
                    .map(|t| self.tokens_to_serialized_tex(&t));
                let body_str = self.read_raw_tikz_env_body();
                return Some(self.build_tikz_stomach_command(
                    pic_opts.as_deref(),
                    &body_str,
                    span,
                ));
            }
            "subfigure" | "subtable" | "minipage" | "boxedminipage" | "varwidth" => {
                let _pos = self.try_read_bracket_tokens();
                let ht = self.try_read_bracket_tokens();
                let _inner = self.try_read_bracket_tokens();
                let w_toks = self.read_macro_arg();
                let w_str = self.tokens_to_serialized_tex(&w_toks);
                let sub_w = self.parse_dimen_from_str(&w_str);
                if ht.is_some_and(|t| !t.is_empty()) {
                    self.approximate(span, format!("{env}: fixed height ignored"));
                }
                self.open_group();
                if sub_w.sp() > 0 {
                    self.eqtb.set_dimen(DimenReg::HSIZE, sub_w, false);
                    self.eqtb.set_dimen(DimenReg::FULL_TEXTWIDTH, sub_w, false);
                    self.eqtb.set_dimen(DimenReg::COLUMNWIDTH, sub_w, false);
                    self.eqtb.set_dimen(DimenReg::LATEX_LINEWIDTH, sub_w, false);
                }
                // `latex.ltx` `\@parboxrestore`: reset paragraph indent/skips and enable `\sloppy`
                let em = self.fonts.em_quad(self.eqtb.font());
                self.eqtb.set_dimen(DimenReg::PARINDENT, Scaled::ZERO, false);
                self.eqtb.set_skip(SkipReg::PARSKIP, GlueSpec::ZERO, false);
                self.eqtb.set_skip(SkipReg::LEFT_SKIP, GlueSpec::ZERO, false);
                self.eqtb.set_skip(SkipReg::RIGHT_SKIP, GlueSpec::ZERO, false);
                self.eqtb.set_skip(SkipReg::PARFILL_SKIP, GlueSpec::hfil(), false);
                self.eqtb.set_count(CountReg::TOLERANCE, 9999, false);
                self.eqtb.set_dimen(
                    DimenReg::EMERGENCY_STRETCH,
                    Scaled::from_sp(em.sp().saturating_mul(3)),
                    false,
                );
                self.in_hmode_hint = false;
                self.env_stack.push(env);
                return Some(StomachCommand::BeginSubfigure { width: sub_w, span });
            }
            "figure" | "figure*" | "table" | "table*" | "algorithm" | "algorithm*"
            | "algorithm2e" | "algorithm2e*" | "function" | "function*" | "procedure"
            | "procedure*" | "teaserfigure" | "sidewaysfigure" | "sidewaysfigure*"
            | "sidewaystable" | "sidewaystable*" | "SCfigure" | "SCfigure*"
            | "SCtable" | "SCtable*" | "listing" | "listing*" => {
                if env.starts_with("SC") {
                    let _ = self.try_read_bracket_tokens();
                }
                let is_algo = env.starts_with("algorithm");
                let is_sideways = env.starts_with("sideways");
                let is_acm_teaser = env == "teaserfigure" && self.is_acmart_class();
                let opt_spec = self
                    .try_read_bracket_tokens()
                    .map(|t| self.tokens_to_plain_text(&t));
                let placement_spec = if is_acm_teaser {
                    String::from("__acm_teaser")
                } else {
                    opt_spec.unwrap_or_else(|| {
                        if is_algo {
                            String::from("h")
                        } else if is_sideways {
                            String::from("p")
                        } else {
                            String::from("t")
                        }
                    })
                };
                let spanning = env.ends_with('*') || env == "teaserfigure";
                if self.env_stack.last().is_some_and(|e| e == "center") {
                    if let Some(last) = self.env_stack.last_mut() {
                        *last = String::from("center_had_float");
                    }
                }
                if self.should_try_algo2e_env(&env) {
                    if let Some(cmd) =
                        self.try_parse_algo2e_float_env(&env, &placement_spec, spanning, span)
                    {
                        self.in_hmode_hint = false;
                        return Some(cmd);
                    }
                }
                if self.in_hmode_hint && !placement_spec.contains('H') {
                    self.env_stack.push(String::from("__ftx_float_hmode"));
                }
                self.in_hmode_hint = false;
                self.open_group();
                // `latex.ltx` `\@xfloat` -> `\@parboxrestore\normalfont\normalsize`
                let em = self.fonts.em_quad(self.eqtb.font());
                self.eqtb.set_dimen(DimenReg::PARINDENT, Scaled::ZERO, false);
                self.eqtb.set_skip(SkipReg::PARSKIP, GlueSpec::ZERO, false);
                self.eqtb.set_skip(SkipReg::LEFT_SKIP, GlueSpec::ZERO, false);
                self.eqtb.set_skip(SkipReg::RIGHT_SKIP, GlueSpec::ZERO, false);
                self.eqtb.set_skip(SkipReg::PARFILL_SKIP, GlueSpec::hfil(), false);
                self.eqtb.set_count(CountReg::TOLERANCE, 9999, false);
                self.eqtb.set_dimen(
                    DimenReg::EMERGENCY_STRETCH,
                    Scaled::from_sp(em.sp().saturating_mul(3)),
                    false,
                );
                self.eqtb.set_count(CountReg::ENUM_I, 0, true); // reset subfigure a,b,c counter
                if (self.eqtb.count(super::classes::LAYOUT_CLASS_REG) & 0xFF) == 1
                    && matches!(env.as_str(), "table" | "table*")
                {
                    self.push_tex_snippet("\\normalfont\\footnotesize ", span);
                }
                self.env_stack.push(env);
                return Some(StomachCommand::BeginFloat {
                    placement_spec,
                    spanning,
                    top_rule: is_algo,
                });
            }
            "algorithmic" => {
                let numbered = self
                    .try_read_bracket_tokens()
                    .and_then(|t| self.tokens_to_plain_text(&t).trim().parse::<i32>().ok())
                    .map_or(false, |n| n > 0);
                self.in_hmode_hint = false;
                let (lines, meta) = self.parse_algorithmic_block(numbered, span);
                let (safe_offset, line) = self.current_safe_main_cursor();
                return Some(StomachCommand::AlgorithmicBlock {
                    lines,
                    meta: Some(meta),
                    span,
                    safe_offset,
                    line,
                });
            }
            "verbatim" | "verbatim*" | "Verbatim" | "BVerbatim" | "LVerbatim"
            | "lstlisting" | "minted" => {
                if env == "BVerbatim" {
                    self.in_hmode_hint = true;
                    let opt_s = self
                        .try_read_raw_lstlisting_brackets()
                        .unwrap_or_default();
                    let framed = opt_s.contains("frame=single")
                        || opt_s.contains("frame=box")
                        || opt_s.contains("frame=lines");
                    let tag = if framed {
                        String::from("\x00BVerbatim:frame")
                    } else {
                        String::from("\x00BVerbatim")
                    };
                    let lines = self.read_raw_verbatim_env(&env);
                    let (safe_offset, line) = self.current_safe_main_cursor();
                    return Some(StomachCommand::CodeBlock {
                        lines,
                        caption: Some(tag),
                        line_numbers: false,
                        span,
                        safe_offset,
                        line,
                    });
                }
                self.in_hmode_hint = false;
                let fv_tag = if matches!(env.as_str(), "Verbatim" | "LVerbatim") {
                    let opt_s = self
                        .try_read_raw_lstlisting_brackets()
                        .unwrap_or_default();
                    let framed = opt_s.contains("frame=single")
                        || opt_s.contains("frame=box")
                        || opt_s.contains("frame=lines");
                    Some(if framed {
                        String::from("\x00Verbatim:frame")
                    } else {
                        String::from("\x00Verbatim")
                    })
                } else {
                    None
                };
                let (caption, label_opt, line_numbers) = if env == "lstlisting" {
                    let opt_s = self
                        .try_read_raw_lstlisting_brackets()
                        .unwrap_or_default();
                    self.parse_lstlisting_options(&opt_s)
                } else if env == "minted" {
                    let opt_s = self
                        .try_read_raw_lstlisting_brackets()
                        .unwrap_or_default();
                    let _lang = self.read_braced_or_word_text();
                    self.parse_lstlisting_options(&opt_s)
                } else {
                    (None, None, false)
                };
                let formatted_cap = caption.map(|cap_txt| {
                    let n = self.eqtb.count(CountReg::LISTING_NO) + 1;
                    self.eqtb.set_count(CountReg::LISTING_NO, n, true);
                    self.last_ref_value = n.to_string();
                    self.last_ref_kind = String::from("Listing");
                    if let Some(ref lk) = label_opt {
                        let pg = self.eqtb.count(CountReg::PAGE_NO).max(1);
                        self.labels.insert(lk.clone(), n.to_string());
                        self.label_kinds.insert(lk.clone(), String::from("Listing"));
                        self.label_pages.insert(lk.clone(), pg);
                    }
                    format!("Listing {n}: {cap_txt}")
                });
                if formatted_cap.is_none() {
                    if let Some(lk) = label_opt {
                        let n = self.eqtb.count(CountReg::LISTING_NO) + 1;
                        self.eqtb.set_count(CountReg::LISTING_NO, n, true);
                        let pg = self.eqtb.count(CountReg::PAGE_NO).max(1);
                        self.labels.insert(lk.clone(), n.to_string());
                        self.label_kinds.insert(lk, String::from("Listing"));
                        self.label_pages.insert(String::new(), pg);
                    }
                }
                let lines = self.read_raw_verbatim_env(&env);
                let (safe_offset, line) = self.current_safe_main_cursor();
                return Some(StomachCommand::CodeBlock {
                    lines,
                    caption: formatted_cap.or(fv_tag),
                    line_numbers,
                    span,
                    safe_offset,
                    line,
                });
            }
            "thebibliography" | "mcitethebibliography" | "mcbibliography" | "references" => {
                if env != "references" {
                    let _widest = self.read_braced_or_word_text();
                }
                self.open_group();
                // `article.cls` / `achemso.cls` `\thebibliography` sets `\sloppy`.
                let em = self.fonts.em_quad(self.eqtb.font());
                self.eqtb.set_count(CountReg::TOLERANCE, 9999, false);
                self.eqtb.set_dimen(
                    DimenReg::EMERGENCY_STRETCH,
                    Scaled::from_sp(em.sp().saturating_mul(3)),
                    false,
                );
                let bib_cls = self.eqtb.count(super::classes::LAYOUT_CLASS_REG) & 0xFF;
                if self.is_acm_or_sigalt_class() {
                    self.set_latex_size(LatexSize::Footnote);
                } else if bib_cls == 1 {
                    self.apply_nfss_size_and_bls(
                        Scaled::from_pt_f64(8.0),
                        Scaled::from_pt_f64(9.0),
                        false,
                    );
                }
                self.rebind_at_empty_non_long();
                self.env_stack.push(env);
                if let Some(conf_cmd) = self.try_begin_conf_style_bibliography(span) {
                    return Some(conf_cmd);
                }
                let (safe_offset, line) = self.current_safe_main_cursor();
                return Some(StomachCommand::SectionHeading {
                    level: 1,
                    number: None,
                    title: "References".into(),
                    rich_title: Vec::new(),
                    span,
                    safe_offset,
                    line,
                });
            }
            _ => {
                if !env.is_empty() && env != "begin" && env != "end" {
                    if let Some(env_cs) = self.interner.lookup(&env) {
                        if self.is_cs_defined_not_relax(env_cs) {
                            self.open_group();
                            self.env_stack.push(env.clone());
                            self.push_env_hook(&format!("__ftx_env_beg_{env}"));
                            self.push_tokens(vec![Token::new(
                                TokenKind::ControlSeq(env_cs),
                                span,
                            )]);
                            return None;
                        }
                    }
                }
                if let Some((title_label, italic_body)) = Self::fallback_theorem_env(&env) {
                    let numbered = !env.ends_with('*');
                    let opt_note = self
                        .try_read_bracket_tokens()
                        .map(|t| self.tokens_to_plain_text(&t));
                    self.open_group();
                    let base_hdr = if numbered {
                        let n = self.eqtb.count(CountReg::THEOREM_NO) + 1;
                        self.eqtb.set_count(CountReg::THEOREM_NO, n, true);
                        self.last_ref_value = n.to_string();
                        self.last_ref_kind = String::from(title_label);
                        format!("{title_label} {n}")
                    } else {
                        String::from(title_label)
                    };
                    let header = match opt_note {
                        Some(note) if !note.is_empty() => format!("{base_hdr} ({note})."),
                        _ => format!("{base_hdr}."),
                    };
                    if italic_body {
                        let fk = self.apply_font_style_transform(FontStyle::Italic);
                        self.eqtb.set_font(fk, false);
                    }
                    self.env_stack.push(env.clone());
                    self.push_env_hook(&format!("__ftx_env_beg_{env}"));
                    return Some(StomachCommand::BeginTheoremLike {
                        header,
                        italic_body,
                        proof: false,
                        span,
                    });
                }
                self.report(
                    Severity::Error,
                    span,
                    format!("Environment {env} undefined"),
                );
                self.open_group();
                self.env_stack.push(env);
                None
            }
        }
    }

    /// `dispatch_primitive` for `PrimId::EndEnv`.
    pub(in crate::vm) fn prim_end_env(&mut self, span: SourceSpan) -> Option<StomachCommand> {
        let env = self.read_braced_or_word_text().trim().to_string();
        if env == "document" {
            if let Some(pos) = self.env_stack.iter().rposition(|e| e == "__nested_document")
            {
                self.env_stack.remove(pos);
                for frame in self.input_stack.iter_mut().rev() {
                    if frame.force_eof() {
                        break;
                    }
                }
                return None;
            }
            if self.on_end_science_document(span) {
                return None;
            }
            return Some(StomachCommand::EndDocument);
        }
        let mut center_only_float = false;
        if env == "center" {
            if let Some(pos) = self
                .env_stack
                .iter()
                .rposition(|e| e == "center" || e == "center_had_float")
            {
                center_only_float = self.env_stack[pos] == "center_had_float" && !self.in_hmode_hint;
                self.env_stack.remove(pos);
            }
        } else if let Some(pos) = self.env_stack.iter().rposition(|e| e == &env) {
            self.env_stack.remove(pos);
        }
        self.push_env_hook(&format!("__ftx_env_end_{env}"));
        if let Some(res) = self.try_end_science_env(&env, span) {
            return res;
        }
        if env == "abstract" {
            if let Some(conf_res) = self.try_end_conf_style_abstract(span) {
                return conf_res;
            }
            // latex.ltx \end: the environment's end code (\endquotation's \par) runs
            // inside the group; the \endgroup follows.
            let eg = self.interner.intern("__ferritex_endgroup");
            self.push_tokens(vec![Token::new(TokenKind::ControlSeq(eg), span)]);
            return Some(StomachCommand::EndAbstract { span });
        }
        if env == "picture" {
            let h_sp = self
                .interner
                .lookup("__ftx_pic_ht")
                .and_then(|id| match self.eqtb.cs(id) {
                    CsBinding::Macro(mid) => self
                        .tokens_to_plain_text(&self.macros.get(mid).body)
                        .trim()
                        .parse::<i32>()
                        .ok(),
                    _ => None,
                })
                .unwrap_or(0)
                .max(0);
            let eg = self.interner.intern("__ferritex_endgroup");
            self.push_tokens(vec![Token::new(TokenKind::ControlSeq(eg), span)]);
            let close_snip = format!("\\hss}}\\hss}}\\ht0={h_sp}sp\\dp0=0sp\\box0");
            self.push_scantokens_str(&close_snip, span);
            return None;
        }
        if matches!(
            env.as_str(),
            "quote" | "quotation" | "verse" | "displayquote" | "blockquote"
        ) {
            let is_std_12pt = (self.eqtb.count(super::classes::LAYOUT_CLASS_REG) & 0xFF) == 0
                && self.eqtb.count(CountReg::STANDARD_CLASS) != 0
                && self.eqtb.count(CountReg::CLASS_PT) == 12;
            let par_id = self.interner.intern("par");
            let eg = self.interner.intern("__ferritex_endgroup");
            let mut seq = vec![
                Token::new(TokenKind::ControlSeq(par_id), span),
                Token::new(TokenKind::ControlSeq(eg), span),
            ];
            let post_snip = if is_std_12pt {
                "\\vspace{10pt plus 4pt minus 6pt}"
            } else {
                "\\vspace{8pt plus 2pt minus 4pt}"
            };
            seq.extend(self.tokenize_tex_snippet(post_snip, span));
            self.push_tokens(seq);
            return None;
        }
        if matches!(
            env.as_str(),
            "itemize"
                | "enumerate"
                | "description"
                | "compactitem"
                | "compactenum"
                | "compactdesc"
                | "inparaenum"
                | "inparaitem"
                | "inparadesc"
                | "asparaenum"
                | "asparaitem"
                | "asparadesc"
                | "itemize*"
                | "enumerate*"
                | "description*"
                | "list"
        ) {
            self.in_hmode_hint = false;
            let cur_depth = self.eqtb.count(CountReg::ITEM_DEPTH).max(1);
            let outer_depth = (cur_depth - 1).max(0);
            let outer_indent = self.list_cumulative_leftmargin(outer_depth);
            let eg = self.interner.intern("__ferritex_endgroup");
            self.push_tokens(vec![Token::new(TokenKind::ControlSeq(eg), span)]);
            return Some(StomachCommand::ListItem {
                marker: String::from("\x00endlist"),
                indent: outer_indent,
                dest: None,
                span,
            });
        }
        if matches!(
            env.as_str(),
            "adjustwidth"
                | "adjustwidth*"
                | "addmargin"
                | "sloppypar"
                | "flushleft"
                | "FlushLeft"
                | "flushright"
                | "FlushRight"
                | "thebibliography"
                | "mcitethebibliography"
                | "mcbibliography"
                | "references"
                | "biblist"
        ) {
            let par_id = self.interner.intern("par");
            let eg = self.interner.intern("__ferritex_endgroup");
            self.push_tokens(vec![
                Token::new(TokenKind::ControlSeq(par_id), span),
                Token::new(TokenKind::ControlSeq(eg), span),
            ]);
            return None;
        }
        if env == "subequations" {
            let saved_n = self
                .interner
                .lookup("__ftx_subeq_saved")
                .and_then(|id| match self.eqtb.cs(id) {
                    CsBinding::CharDef(v) => Some(v as i32),
                    _ => None,
                });
            self.close_group();
            if let Some(n) = saved_n {
                self.eqtb.set_count(CountReg::EQUATION_NO, n, true);
            }
            return None;
        }
        if matches!(env.as_str(), "IEEEkeywords" | "keywords" | "keyword")
            && (self.eqtb.count(super::classes::LAYOUT_CLASS_REG) & 0xFF) == 1
        {
            let par_id = self.interner.intern("par");
            let eg = self.interner.intern("__ferritex_endgroup");
            let mut seq = vec![
                Token::new(TokenKind::ControlSeq(par_id), span),
                Token::new(TokenKind::ControlSeq(eg), span),
            ];
            seq.extend(self.tokenize_tex_snippet("\\vspace{2.7pt}", span));
            self.push_tokens(seq);
            return None;
        }
        if matches!(
            env.as_str(),
            "thebibliography" | "mcitethebibliography" | "mcbibliography" | "references"
        ) {
            let eg = self.interner.intern("__ferritex_endgroup");
            self.push_tokens(vec![Token::new(TokenKind::ControlSeq(eg), span)]);
            self.in_hmode_hint = false;
            return Some(StomachCommand::ListItem {
                marker: String::from("\x00endlist"),
                indent: Scaled::ZERO,
                dest: None,
                span,
            });
        }
        if env == "landscape" {
            let eg = self.interner.intern("__ferritex_endgroup");
            self.push_tokens(vec![Token::new(TokenKind::ControlSeq(eg), span)]);
            self.in_hmode_hint = false;
            let (safe_offset, line) = self.current_safe_main_cursor();
            return Some(StomachCommand::NewPage {
                clear_page: true,
                safe_offset,
                line,
            });
        }
        if !env.is_empty()
            && !matches!(
                env.as_str(),
                "end"
                    | "center"
                    | "itemize"
                    | "enumerate"
                    | "description"
                    | "list"
                    | "minipage"
                    | "subfigure"
                    | "subtable"
                    | "landscape"
                    | "thebibliography"
                    | "mcitethebibliography"
                    | "mcbibliography"
                    | "sloppypar"
                    | "equation"
                    | "gather"
                    | "align"
                    | "multline"
                    | "flalign"
                    | "eqnarray"
                    | "aligned"
                    | "gathered"
                    | "split"
            )
        {
            if let Some(end_cs) = self.interner.lookup(&format!("end{env}")) {
                if self.is_cs_defined_not_relax(end_cs) {
                    let eg = self.interner.intern("__ferritex_endgroup");
                    self.push_tokens(vec![
                        Token::new(TokenKind::ControlSeq(end_cs), span),
                        Token::new(TokenKind::ControlSeq(eg), span),
                    ]);
                    return None;
                }
            }
        }
        self.close_group();
        if self.theorem_defs.contains_key(&env) || Self::fallback_theorem_env(&env).is_some()
        {
            return Some(StomachCommand::EndTheoremLike {
                qed_box: false,
                span,
            });
        }
        match env.as_str() {
            "abstract" => Some(StomachCommand::EndAbstract { span }),
            "titlepage" => {
                let (safe_offset, line) = self.current_safe_main_cursor();
                Some(StomachCommand::NewPage {
                    clear_page: true,
                    safe_offset,
                    line,
                })
            }
            "proof" | "IEEEproof" => Some(StomachCommand::EndTheoremLike {
                qed_box: true,
                span,
            }),
            "theorem" | "lemma" | "proposition" | "corollary" | "definition" | "remark"
            | "restatable" | "restatable*" => {
                Some(StomachCommand::EndTheoremLike {
                    qed_box: false,
                    span,
                })
            }
            "center" => {
                self.in_hmode_hint = false;
                let post_pt = if center_only_float { 18.0 } else { 6.0 };
                self.push_tex_snippet(
                    &format!("\\vspace{{{post_pt}pt plus 2pt minus 2pt}}"),
                    span,
                );
                Some(StomachCommand::SetCentering(false))
            }
            "subfigure" | "subtable" | "minipage" | "boxedminipage" | "varwidth" => {
                self.in_hmode_hint = true;
                Some(StomachCommand::EndSubfigure { span })
            }
            "figure" | "figure*" | "table" | "table*" | "algorithm" | "algorithm*"
            | "algorithm2e" | "algorithm2e*" | "function" | "function*" | "procedure"
            | "procedure*" | "teaserfigure" | "sidewaysfigure" | "sidewaysfigure*"
            | "sidewaystable" | "sidewaystable*" | "wrapfigure" | "wraptable"
            | "floatingfigure" | "floatingtable"
            | "SCfigure" | "SCfigure*" | "SCtable" | "SCtable*" | "listing"
            | "listing*" => {
                if self
                    .env_stack
                    .last()
                    .is_some_and(|e| e == "__ftx_float_hmode")
                {
                    self.env_stack.pop();
                    self.in_hmode_hint = true;
                } else {
                    self.in_hmode_hint = false;
                }
                Some(StomachCommand::EndFloat {
                    glue: GlueSpec::fixed(Scaled::from_pt_f64(6.0)),
                    bottom_rule: env.starts_with("algorithm"),
                    span,
                })
            }
            "multicols" | "multicols*" => Some(StomachCommand::SetColumns {
                columns: 1,
                spanning_header: false,
            }),
            "aug" => {
                if !self.title_text.is_empty()
                    && !self.env_stack.iter().any(|e| e == "__ftx_titled_fm")
                {
                    if self.env_stack.iter().any(|e| e == "frontmatter") {
                        self.env_stack.push(String::from("__ftx_titled_fm"));
                    }
                    Some(self.make_title_command(span))
                } else {
                    None
                }
            }
            "frontmatter" => {
                if let Some(pos) = self.env_stack.iter().rposition(|e| e == "__ftx_titled_fm")
                {
                    self.env_stack.remove(pos);
                    None
                } else if !self.title_text.is_empty() {
                    Some(self.make_title_command(span))
                } else {
                    None
                }
            }
            "itemize" | "enumerate" | "description" | "compactitem" | "compactenum"
            | "compactdesc" | "inparaenum" | "inparaitem" | "inparadesc" | "asparaenum"
            | "asparaitem" | "asparadesc" | "itemize*" | "enumerate*"
            | "description*" | "list" => {
                self.in_hmode_hint = false;
                let outer_depth = self.eqtb.count(CountReg::ITEM_DEPTH).max(0);
                Some(StomachCommand::ListItem {
                    marker: String::from("\x00endlist"),
                    indent: Scaled::from_pt_f64(18.0 * (outer_depth as f64)),
                    dest: None,
                    span,
                })
            }
            _ => None,
        }
    }

    /// `dispatch_primitive` for `PrimId::Item`.
    pub(in crate::vm) fn prim_item(&mut self, span: SourceSpan) -> Option<StomachCommand> {
        let custom = self
            .try_read_bracket_tokens()
            .map(|t| self.tokens_to_plain_text(&t));
        let depth = self.eqtb.count(CountReg::ITEM_DEPTH).max(1);
        let list_kind = self
            .env_stack
            .iter()
            .rev()
            .find(|e| matches!(e.as_str(), "itemize" | "enumerate" | "description" | "list"))
            .map(|s| s.as_str())
            .unwrap_or("itemize");
        let marker = if let Some(c) = custom {
            c
        } else if list_kind == "enumerate" {
            let n = self.eqtb.count(CountReg::ENUM_I) + 1;
            self.eqtb.set_count(CountReg::ENUM_I, n, false);
            Self::format_enumerate_item(n, self.eqtb.count(CountReg::ENUM_LABEL_STYLE))
        } else if list_kind == "description" {
            String::new()
        } else {
            match depth {
                1 => "\u{2022}".into(),
                2 => "\u{2013}".into(),
                3 => "\u{2217}".into(),
                _ => "\u{00b7}".into(),
            }
        };
        self.in_hmode_hint = true;
        Some(StomachCommand::ListItem {
            marker,
            indent: self.list_cumulative_leftmargin(depth),
            dest: None,
            span,
        })
    }

    fn list_cumulative_leftmargin(&self, depth: i32) -> Scaled {
        if depth <= 0 {
            return Scaled::ZERO;
        }
        let is_std_12pt = (self.eqtb.count(super::classes::LAYOUT_CLASS_REG) & 0xFF) == 0
            && self.eqtb.count(CountReg::STANDARD_CLASS) != 0
            && self.eqtb.count(CountReg::CLASS_PT) == 12;
        if is_std_12pt {
            let regs = [
                DimenReg::LATEX_LEFTMARGINI,
                DimenReg::LATEX_LEFTMARGINII,
                DimenReg::LATEX_LEFTMARGINIII,
                DimenReg::LATEX_LEFTMARGINIV,
                DimenReg::LATEX_LEFTMARGINV,
                DimenReg::LATEX_LEFTMARGINVI,
            ];
            let mut sum = Scaled::ZERO;
            for i in 0..(depth as usize) {
                let r = regs[i.min(regs.len() - 1)];
                let d = self.eqtb.dimen(r);
                sum += if d.sp() > 0 {
                    d
                } else {
                    Scaled::from_pt_f64(18.0)
                };
            }
            sum
        } else {
            Scaled::from_pt_f64(18.0 * (depth as f64))
        }
    }

    /// `dispatch_primitive` for `PrimId::CenterDecl`.
    pub(in crate::vm) fn prim_center_decl(&mut self, cs_id: CsId, span: SourceSpan) -> Option<StomachCommand> {
        let name = self.bound_prim_name(cs_id).to_string();
        match name.as_str() {
            "center" => return Some(StomachCommand::SetCentering(true)),
            "endcenter" => return Some(StomachCommand::SetCentering(false)),
            "proof" => {
                let _ = self.try_read_bracket_tokens();
                return Some(StomachCommand::BeginTheoremLike {
                    header: String::from("Proof."),
                    italic_body: false,
                    proof: true,
                    span,
                });
            }
            "endproof" => {
                return Some(StomachCommand::EndTheoremLike {
                    qed_box: true,
                    span,
                });
            }
            "acknowledgments" | "acknowledgements" | "acknowledgment"
            | "acknowledgement" | "ack" | "acks" => {
                let (safe_offset, line) = self.current_safe_main_cursor();
                return Some(StomachCommand::SectionHeading {
                    level: 2,
                    number: None,
                    title: String::from("Acknowledgments"),
                    rich_title: Vec::new(),
                    span,
                    safe_offset,
                    line,
                });
            }
            _ => {}
        }
        None
    }

    pub(in crate::vm) fn counter_name_to_reg(name: &str) -> Option<usize> {
        Some(match name.trim() {
            "page" => CountReg::PAGE_NO,
            "section" => CountReg::SECTION_NO,
            "subsection" => CountReg::SUBSECTION_NO,
            "subsubsection" => CountReg::SUBSUBSECTION_NO,
            "equation" => CountReg::EQUATION_NO,
            "figure" => CountReg::FIGURE_NO,
            "table" => CountReg::TABLE_NO,
            "algorithm" => CountReg::ALGORITHM_NO,
            "lstlisting" => CountReg::LISTING_NO,
            "enumi" => CountReg::ENUM_I,
            "theorem" => CountReg::THEOREM_NO,
            "footnote" => CountReg::FOOTNOTE_NO,
            _ => return None,
        })
    }

    pub(in crate::vm) fn push_env_hook(&mut self, hook_name: &str) {
        if let Some(hid) = self.interner.lookup(hook_name) {
            if let CsBinding::Macro(mid) = self.eqtb.cs(hid) {
                let body = self.macros.get(mid).body.clone();
                if !body.is_empty() {
                    self.push_tokens(body);
                }
            }
        }
    }

    pub(in crate::vm) fn fallback_theorem_env(env: &str) -> Option<(&'static str, bool)> {
        let base = env.trim_end_matches('*');
        Some(match base {
            "thm" | "theorem" | "Theorem" => ("Theorem", true),
            "lem" | "lemma" | "Lemma" => ("Lemma", true),
            "prop" | "proposition" | "Proposition" => ("Proposition", true),
            "cor" | "corollary" | "Corollary" => ("Corollary", true),
            "conj" | "conjecture" | "Conjecture" => ("Conjecture", true),
            "claim" | "Claim" => ("Claim", true),
            "claims" | "Claims" => ("Claims", true),
            "fact" | "Fact" => ("Fact", true),
            "facts" | "Facts" => ("Facts", true),
            "property" | "Property" => ("Property", true),
            "properties" | "Properties" => ("Properties", true),
            "hypothesis" | "Hypothesis" => ("Hypothesis", true),
            "hypotheses" | "Hypotheses" => ("Hypotheses", true),
            "assum" | "assumption" | "Assumption" => ("Assumption", true),
            "assumptions" | "Assumptions" => ("Assumptions", true),
            "observation" | "Observation" => ("Observation", true),
            "observations" | "Observations" => ("Observations", true),
            "criterion" | "Criterion" => ("Criterion", true),
            "axiom" | "Axiom" => ("Axiom", true),
            "postulate" | "Postulate" => ("Postulate", true),
            "defn" | "defi" | "definition" | "Definition" => ("Definition", false),
            "rem" | "rmk" | "remark" | "Remark" | "remarks" | "Remarks" => ("Remark", false),
            "example" | "Example" | "exmp" | "ex" => ("Example", false),
            "examples" | "Examples" => ("Examples", false),
            "exercise" | "Exercise" => ("Exercise", false),
            "exercises" | "Exercises" => ("Exercises", false),
            "problem" | "Problem" => ("Problem", false),
            "problems" | "Problems" => ("Problems", false),
            "question" | "Question" => ("Question", false),
            "questions" | "Questions" => ("Questions", false),
            "notation" | "Notation" => ("Notation", false),
            "case" | "Case" => ("Case", false),
            "step" | "Step" => ("Step", false),
            "condition" | "Condition" => ("Condition", false),
            "convention" | "Convention" => ("Convention", false),
            "note" | "Note" => ("Note", false),
            "discussion" | "Discussion" => ("Discussion", false),
            "summary" | "Summary" => ("Summary", false),
            _ => return None,
        })
    }

    pub(in crate::vm) fn handle_wave3_list_cmd(&mut self, cs_id: CsId, span: SourceSpan) -> Option<StomachCommand> {
        let name = self.bound_prim_name(cs_id).to_string();
        match name.as_str() {
            "setitemize" | "setenumerate" | "setdescription" => {
                let _ = self.try_read_bracket_tokens();
                let _ = self.read_macro_arg();
                self.approximate(span, format!("\\{name}: list layout ignored"));
            }
            "SetEnumitemKey" | "SetLabelAlign" => {
                // Definitions only; their use shows up as an ignored list layout.
                let _ = self.read_macro_arg();
                let _ = self.read_macro_arg();
            }
            "AddEnumerateCounter" | "renewlist" => {
                let _ = self.read_macro_arg();
                let _ = self.read_macro_arg();
                let _ = self.read_macro_arg();
                if name == "renewlist" {
                    self.approximate(span, "\\renewlist: ignored");
                }
            }
            "newlist" => {
                let lname = self.read_braced_or_word_text();
                let btype = self.read_braced_or_word_text();
                let _depth = self.read_macro_arg();
                let clean = lname.trim();
                if !clean.is_empty() {
                    let target = if btype.contains("enum") {
                        "enumerate"
                    } else if btype.contains("desc") {
                        "description"
                    } else {
                        "itemize"
                    };
                    self.define_simple_macro(clean, 0, &format!("\\begin{{{target}}}"), span);
                    self.define_simple_macro(
                        &format!("end{clean}"),
                        0,
                        &format!("\\end{{{target}}}"),
                        span,
                    );
                }
            }
            "setdefaultleftmargin" => {
                for _ in 0..6 {
                    let _ = self.read_macro_arg();
                }
                self.approximate(span, "\\setdefaultleftmargin: ignored");
            }
            "setdefaultitem" | "setdefaultenum" => {
                for _ in 0..4 {
                    let _ = self.read_macro_arg();
                }
                self.approximate(span, format!("\\{name}: labels ignored"));
            }
            "list" => {
                let lbl = self.read_macro_arg();
                let decls = self.read_macro_arg();
                if !lbl.is_empty() {
                    self.approximate(span, "list environment: default label ignored");
                }
                let depth = self.eqtb.count(CountReg::ITEM_DEPTH) + 1;
                self.eqtb.set_count(CountReg::ITEM_DEPTH, depth, false);
                self.push_tokens(decls);
            }
            "endlist" => {
                let depth = (self.eqtb.count(CountReg::ITEM_DEPTH) - 1).max(0);
                self.eqtb.set_count(CountReg::ITEM_DEPTH, depth, false);
                self.in_hmode_hint = false;
                let (safe_offset, line) = self.current_safe_main_cursor();
                return Some(StomachCommand::EndParagraph {
                    span,
                    safe_offset,
                    line,
                });
            }
            "justify" => {
                self.eqtb.set_skip(SkipReg::LEFT_SKIP, GlueSpec::ZERO, false);
                self.eqtb.set_skip(SkipReg::RIGHT_SKIP, GlueSpec::ZERO, false);
                if self.local_centering_active() {
                    self.set_local_centering_flag(false);
                    return Some(StomachCommand::SetCentering(false));
                }
            }
            "reversemarginpar" | "normalmarginpar" => {}
            "marginnote" => {
                let _ = self.try_read_bracket_tokens();
                let _ = self.read_macro_arg();
                let _ = self.try_read_bracket_tokens();
                self.approximate(span, "\\marginnote: note dropped");
            }
            _ => {}
        }
        None
    }

    pub(in crate::vm) fn handle_newenvironment(&mut self, overwrite_mode: u8) {
        let global = self.take_global_flag();
        let _ = self.consume_optional_star();
        let env_name = self.read_braced_or_word_text();
        let clean = env_name.trim();
        if clean.is_empty() {
            return;
        }
        let param_count = if let Some(num_toks) = self.try_read_bracket_tokens() {
            self.tokens_to_plain_text(&num_toks)
                .trim()
                .parse::<u8>()
                .unwrap_or(0)
        } else {
            0
        };
        let optional_default = self.try_read_bracket_tokens();
        let beg_raw = self.read_macro_arg();
        let end_raw = self.read_macro_arg();

        let beg_id = self.interner.intern(clean);
        let end_id = self.interner.intern(&format!("end{clean}"));
        if overwrite_mode == 2 && !matches!(self.eqtb.cs(beg_id), CsBinding::Undefined) {
            return;
        }
        // Do not clobber built-in structural primitives (`\document`, `\tabular`, `\align`, etc.)
        if matches!(
            clean,
            "document"
                | "tabular"
                | "tabular*"
                | "tabularx"
                | "longtable"
                | "equation"
                | "equation*"
                | "align"
                | "align*"
                | "gather"
                | "gather*"
                | "multline"
                | "multline*"
                | "tikzpicture"
                | "verbatim"
                | "lstlisting"
        ) {
            return;
        }
        let beg_mid = self.macros.alloc(MacroDef {
            name: beg_id,
            param_count,
            prefix_tokens: Vec::new(),
            param_delimiters: vec![Vec::new(); param_count as usize],
            optional_default,
            long: true,
            outer: false,
            protected: false,
            body: Self::compile_param_slots(&beg_raw),
        });
        let end_mid = self.macros.alloc(MacroDef {
            name: end_id,
            param_count: 0,
            prefix_tokens: Vec::new(),
            param_delimiters: Vec::new(),
            optional_default: None,
            long: true,
            outer: false,
            protected: false,
            body: Self::compile_param_slots(&end_raw),
        });
        self.eqtb.set_cs(beg_id, CsBinding::Macro(beg_mid), global);
        self.eqtb.set_cs(end_id, CsBinding::Macro(end_mid), global);
        self.maybe_collect_macros();
    }

    pub(in crate::vm) fn ensure_latex_counter(&mut self, cname: &str) -> usize {
        if let Some(reg) = Self::counter_name_to_reg(cname) {
            return reg;
        }
        let c_cs = self.interner.intern(&format!("c@{cname}"));
        if let CsBinding::CountDef(idx) = self.eqtb.cs(c_cs) {
            return idx as usize;
        }
        let reg = if self.next_custom_counter < CountReg::CUSTOM_COUNTER_LIMIT {
            let r = self.next_custom_counter;
            self.next_custom_counter += 1;
            r
        } else {
            CountReg::THEOREM_NO
        };
        self.eqtb.set_cs(c_cs, CsBinding::CountDef(reg as u16), true);
        let the_cs = self.interner.intern(&format!("the{cname}"));
        if matches!(self.eqtb.cs(the_cs), CsBinding::Undefined) {
            let body = self.tokenize_tex_snippet(&format!("\\arabic{{{cname}}}"), SourceSpan::default());
            let mid = self.macros.alloc(MacroDef {
                name: the_cs,
                param_count: 0,
                prefix_tokens: Vec::new(),
                param_delimiters: Vec::new(),
                optional_default: None,
                long: false,
                outer: false,
                protected: false,
                body,
            });
            self.eqtb.set_cs(the_cs, CsBinding::Macro(mid), true);
        }
        reg
    }

    pub(in crate::vm) fn read_latex_counter_value(&self, cname: &str) -> i32 {
        if let Some(reg) = Self::counter_name_to_reg(cname) {
            return self.eqtb.count(reg);
        }
        if let Some(c_cs) = self.interner.lookup(&format!("c@{cname}")) {
            if let CsBinding::CountDef(idx) = self.eqtb.cs(c_cs) {
                return self.eqtb.count(idx as usize);
            }
        }
        0
    }

    pub(in crate::vm) fn format_counter_style(style: &str, val: i32) -> String {
        match style {
            "roman" => Self::to_roman_lower(val),
            "Roman" => Self::to_roman_lower(val).to_ascii_uppercase(),
            "alph" => {
                if (1..=26).contains(&val) {
                    ((b'a' + (val - 1) as u8) as char).to_string()
                } else {
                    val.to_string()
                }
            }
            "Alph" => {
                if (1..=26).contains(&val) {
                    ((b'A' + (val - 1) as u8) as char).to_string()
                } else {
                    val.to_string()
                }
            }
            "fnsymbol" => match val {
                1 => "*".into(),
                2 => "\u{2020}".into(),
                3 => "\u{2021}".into(),
                4 => "\u{00a7}".into(),
                5 => "\u{00b6}".into(),
                _ => "*".into(),
            },
            _ => val.to_string(),
        }
    }

    pub(in crate::vm) fn to_roman_lower(mut n: i32) -> String {
        if n <= 0 || n > 4999 {
            return String::new();
        }
        let table = [
            (1000, "m"),
            (900, "cm"),
            (500, "d"),
            (400, "cd"),
            (100, "c"),
            (90, "xc"),
            (50, "l"),
            (40, "xl"),
            (10, "x"),
            (9, "ix"),
            (5, "v"),
            (4, "iv"),
            (1, "i"),
        ];
        let mut out = String::new();
        for (v, s) in table {
            while n >= v {
                out.push_str(s);
                n -= v;
            }
        }
        out
    }

    pub(in crate::vm) fn parse_enumerate_label_style(opt: &str) -> i32 {
        let s = opt.trim();
        if s.contains("(\\alph") || s.contains("(a)") {
            3
        } else if s.contains("\\alph") || s.contains("a)") {
            4
        } else if s.contains("(\\roman") || s.contains("(i)") {
            5
        } else if s.contains("\\roman") || s.contains("i)") {
            6
        } else if s.contains("(\\arabic") || s.contains("(1)") {
            1
        } else if s.contains("1)") {
            2
        } else if s.contains("(\\Alph") || s.contains("(A)") {
            7
        } else if s.contains("(\\Roman") || s.contains("(I)") {
            8
        } else {
            0
        }
    }

    pub(in crate::vm) fn format_enumerate_item(n: i32, style: i32) -> String {
        match style {
            1 => format!("({n})"),
            2 => format!("{n})"),
            3 => format!("({})", Self::format_counter_style("alph", n)),
            4 => format!("{})", Self::format_counter_style("alph", n)),
            5 => format!("({})", Self::format_counter_style("roman", n)),
            6 => format!("{})", Self::format_counter_style("roman", n)),
            7 => format!("({})", Self::format_counter_style("Alph", n)),
            8 => format!("({})", Self::format_counter_style("Roman", n)),
            _ => format!("{n}."),
        }
    }

    /// Rebind `\@empty` with `long: false` inside bibliography environments so `\ifx\@tempa\@empty`
    /// matches `\def\@tempa{#1}` in BibTeX `.bbl` styles (such as `mnras.bst`).
    pub(in crate::vm) fn rebind_at_empty_non_long(&mut self) {
        let id = self.interner.intern("@empty");
        let mid = self.macros.alloc(MacroDef {
            name: id,
            param_count: 0,
            prefix_tokens: Vec::new(),
            param_delimiters: Vec::new(),
            optional_default: None,
            long: false,
            outer: false,
            protected: false,
            body: Vec::new(),
        });
        self.eqtb.set_cs(id, CsBinding::Macro(mid), false);
    }

    /// Expand 0-argument user macros (`CsBinding::Macro`) up to depth 8 without reporting
    /// errors on package-internal unit or column tokens (e.g. `\angstrom`, `\bfseries`, `\pm`).
    pub(in crate::vm) fn expand_zero_arg_macros(&self, toks: &[Token]) -> Vec<Token> {
        let mut cur: Vec<Token> = toks.to_vec();
        for _ in 0..8 {
            let mut next = Vec::with_capacity(cur.len());
            let mut changed = false;
            for t in cur {
                if let TokenKind::ControlSeq(id) = t.kind {
                    if let CsBinding::Macro(mid) = self.eqtb.cs(id) {
                        let m = self.macros.get(mid);
                        if m.param_count == 0 && m.optional_default.is_none() {
                            next.extend(m.body.iter().copied());
                            changed = true;
                            continue;
                        }
                    }
                }
                next.push(t);
            }
            cur = next;
            if !changed {
                break;
            }
        }
        cur
    }

    pub(in crate::vm) fn parse_picture_coord(&self, raw: &str, unit: Scaled) -> i32 {
        let s = raw.trim();
        if s.is_empty() {
            return 0;
        }
        if let Ok(v) = s.parse::<f64>() {
            if v.is_finite() {
                return ((v * (unit.sp() as f64)).round()).clamp(-1.0e9, 1.0e9) as i32;
            }
        }
        self.parse_dimen_from_str(s).sp()
    }

    pub(in crate::vm) fn parse_picture_pair(&self, raw: &str, unit: Scaled) -> (i32, i32) {
        if let Some((a, b)) = raw.split_once(',') {
            (
                self.parse_picture_coord(a, unit),
                self.parse_picture_coord(b, unit),
            )
        } else {
            (self.parse_picture_coord(raw, unit), 0)
        }
    }

    pub(in crate::vm) fn set_counter_within_section(&mut self, cname: &str, within: bool) {
        let clean = cname.trim();
        if clean.is_empty() {
            return;
        }
        let _ = self.ensure_latex_counter(clean);
        let flag_id = self.interner.intern(&format!("__ftx_within_sec_{clean}"));
        self.eqtb.set_cs(
            flag_id,
            CsBinding::CharDef(if within { 1 } else { 0 }),
            true,
        );
        if within {
            let list_id = self.interner.intern("__ftx_sec_reset_list");
            let mut cur_list = match self.eqtb.cs(list_id) {
                CsBinding::Macro(mid) => self.tokens_to_plain_text(&self.macros.get(mid).body),
                _ => String::new(),
            };
            if !cur_list.split(',').any(|x| x.trim() == clean) {
                if !cur_list.is_empty() {
                    cur_list.push(',');
                }
                cur_list.push_str(clean);
                let mid = self.macros.alloc(MacroDef {
                    name: list_id,
                    param_count: 0,
                    prefix_tokens: Vec::new(),
                    param_delimiters: Vec::new(),
                    optional_default: None,
                    long: false,
                    outer: false,
                    protected: false,
                    body: Self::str_to_other_tokens(&cur_list, SourceSpan::default()),
                });
                self.eqtb.set_cs(list_id, CsBinding::Macro(mid), true);
            }
            let the_cs = self.interner.intern(&format!("the{clean}"));
            let body = self.tokenize_tex_snippet(
                &format!("\\arabic{{section}}.\\arabic{{{clean}}}"),
                SourceSpan::default(),
            );
            let mid = self.macros.alloc(MacroDef {
                name: the_cs,
                param_count: 0,
                prefix_tokens: Vec::new(),
                param_delimiters: Vec::new(),
                optional_default: None,
                long: false,
                outer: false,
                protected: false,
                body,
            });
            self.eqtb.set_cs(the_cs, CsBinding::Macro(mid), true);
        } else {
            let the_cs = self.interner.intern(&format!("the{clean}"));
            let body = self.tokenize_tex_snippet(
                &format!("\\arabic{{{clean}}}"),
                SourceSpan::default(),
            );
            let mid = self.macros.alloc(MacroDef {
                name: the_cs,
                param_count: 0,
                prefix_tokens: Vec::new(),
                param_delimiters: Vec::new(),
                optional_default: None,
                long: false,
                outer: false,
                protected: false,
                body,
            });
            self.eqtb.set_cs(the_cs, CsBinding::Macro(mid), true);
        }
    }

    pub(in crate::vm) fn is_counter_within_section(&self, cname: &str) -> bool {
        let Some(id) = self.interner.lookup(&format!("__ftx_within_sec_{}", cname.trim())) else {
            return false;
        };
        matches!(self.eqtb.cs(id), CsBinding::CharDef(v) if v != 0)
    }

    pub(in crate::vm) fn reset_section_scoped_counters(&mut self) {
        let Some(list_id) = self.interner.lookup("__ftx_sec_reset_list") else {
            return;
        };
        let list_s = match self.eqtb.cs(list_id) {
            CsBinding::Macro(mid) => self.tokens_to_plain_text(&self.macros.get(mid).body),
            _ => return,
        };
        let names: Vec<String> = list_s
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        for cname in names {
            if self.is_counter_within_section(&cname) {
                let reg = self.ensure_latex_counter(&cname);
                self.eqtb.set_count(reg, 0, true);
            }
        }
    }

    pub(in crate::vm) fn format_counter_with_section(&self, cname: &str, n: i32) -> String {
        if self.is_counter_within_section(cname) {
            let sec = self.eqtb.count(CountReg::SECTION_NO);
            let in_appendix = self.eqtb.count(CountReg::APPENDIX_MODE) > 0;
            let sec_s = if in_appendix && sec >= 1 {
                (((b'A' + (((sec - 1).clamp(0, 25)) as u8)) as char)).to_string()
            } else {
                sec.to_string()
            };
            if in_appendix && (self.eqtb.count(super::classes::LAYOUT_CLASS_REG) & 0xFF) == 10 {
                format!("{sec_s}{n}")
            } else {
                format!("{sec_s}.{n}")
            }
        } else {
            n.to_string()
        }
    }

    pub(in crate::vm) fn format_equation_number(&self, n: i32) -> String {
        if let Some(pid) = self.interner.lookup("__ftx_subeq_prefix") {
            if let CsBinding::Macro(mid) = self.eqtb.cs(pid) {
                let pref = self.tokens_to_plain_text(&self.macros.get(mid).body);
                if !pref.is_empty() {
                    let sub_s = Self::format_counter_style("alph", n);
                    return format!("{pref}{sub_s}");
                }
            }
        }
        self.format_counter_with_section("equation", n)
    }
}
