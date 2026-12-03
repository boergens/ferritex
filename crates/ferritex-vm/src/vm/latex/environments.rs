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

        match env.as_str() {
            "document" => {
                if self.in_document {
                    self.env_stack.push(String::from("__nested_document"));
                    return None;
                }
                self.in_document = true;
                if !self.at_begin_document_hooks.is_empty() {
                    let hooks = core::mem::take(&mut self.at_begin_document_hooks);
                    let mut combined = Vec::new();
                    for h in hooks {
                        combined.extend(h);
                    }
                    self.push_tokens(combined);
                }
                let (safe_offset, line) = self.current_safe_main_cursor();
                return Some(StomachCommand::BeginDocument { safe_offset, line });
            }
            "abstract" => {
                let need_frontmatter_title = self.env_stack.iter().any(|e| e == "frontmatter")
                    && !self.title_text.is_empty()
                    && !self.env_stack.iter().any(|e| e == "__ftx_titled_fm");
                if need_frontmatter_title {
                    self.env_stack.push(String::from("__ftx_titled_fm"));
                    let mut reopen = self.tokenize_tex_snippet("\\begin{abstract}", span);
                    self.push_tokens(reopen.drain(..).collect());
                    return Some(self.make_title_command(span));
                }
                self.open_group();
                self.env_stack.push(env.clone());
                self.push_env_hook(&format!("__ftx_env_beg_{env}"));
                return Some(StomachCommand::BeginAbstract { span });
            }
            "tabular" | "tabular*" | "tabularx" | "tabulary" | "longtable"
            | "supertabular" | "mpsupertabular" | "xtabular" | "oldtabular" | "tabu"
            | "longtabu" => {
                if matches!(env.as_str(), "tabular*" | "tabularx" | "tabulary") {
                    let _ = self.read_braced_or_word_text();
                    self.approximate(span, format!("{env}: target width ignored"));
                } else if matches!(env.as_str(), "tabu" | "longtabu") {
                    if self.try_consume_keyword("to") || self.try_consume_keyword("spread") {
                        let _ = self.read_stream_dimen();
                        self.approximate(span, format!("{env}: target width ignored"));
                    }
                }
                // [t]/[b] only moves the table relative to the surrounding baseline.
                let _ = self.try_read_bracket_tokens();
                let col_spec = self.read_braced_or_word_text();
                let (col_aligns, rows) = self.parse_latex_tabular(&col_spec, &env);
                let (safe_offset, line) = self.current_safe_main_cursor();
                return Some(StomachCommand::AlignmentTable {
                    col_aligns,
                    rows,
                    centered: true,
                    span,
                    safe_offset,
                    line,
                });
            }
            "deluxetable" | "deluxetable*" => {
                let col_spec = self.read_braced_or_word_text();
                let _ = self.try_read_bracket_tokens();
                let (col_aligns, rows) = self.parse_deluxetable(&col_spec, &env);
                let (safe_offset, line) = self.current_safe_main_cursor();
                return Some(StomachCommand::AlignmentTable {
                    col_aligns,
                    rows,
                    centered: true,
                    span,
                    safe_offset,
                    line,
                });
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
                self.last_ref_value = n.to_string();
                let cap_name = {
                    let mut c = env.chars();
                    match c.next() {
                        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
                        None => env.clone(),
                    }
                };
                let header = match opt_note {
                    Some(note) if !note.is_empty() => format!("{cap_name} {n} ({note})."),
                    _ => format!("{cap_name} {n}."),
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
                    self.eqtb.set_dimen(DimenReg::COLUMNWIDTH, sub_w, false);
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
            "subequations"
            | "titlepage"
            | "frontmatter"
            | "quote"
            | "quotation"
            | "verse"
            | "sloppypar"
            | "framed"
            | "shaded"
            | "tcolorbox"
            | "threeparttable"
            | "tablenotes"
            | "landscape"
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
            | "addmargin"
            | "CJK"
            | "CJK*"
            | "savenotes"
            | "NoHyper"
            | "linenomath"
            | "linenomath*"
            | "mdframed"
            | "adjustwidth"
            | "adjustwidth*"
            | "singlespace"
            | "onehalfspace"
            | "doublespace"
            | "displayquote"
            | "blockquote"
            | "alltt"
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
                        | "addmargin"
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
                        | "addmargin"
                        | "turn"
                        | "rotate"
                        | "biography"
                        | "bytefield"
                        | "lrbox"
                ) {
                    let _ = self.read_macro_arg();
                }
                if matches!(
                    env.as_str(),
                    "CJK" | "CJK*" | "adjustwidth" | "adjustwidth*" | "hangparas"
                ) {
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
                    "quote" | "quotation" | "verse" | "displayquote" | "blockquote" => {
                        "margins not indented"
                    }
                    "addmargin" | "adjustwidth" | "adjustwidth*" | "indented" | "hangparas" => {
                        "margins not changed"
                    }
                    "framed" | "shaded" | "tcolorbox" | "mdframed" | "codebox" => {
                        "frame/shading dropped"
                    }
                    "landscape" | "sideways" | "turn" | "rotate" | "turnpage" | "longrotatetable" => {
                        "rotation dropped"
                    }
                    "spacing" | "onehalfspace" | "doublespace" => "line spacing not changed",
                    "widetext" => "not set across both columns",
                    "ruledtabular" => "rules dropped",
                    "tabbing" => "tab stops ignored",
                    "alltt" => "typewriter font not applied",
                    "textblock" | "textblock*" => "absolute position ignored",
                    "subequations" => "sub-numbering (1a, 1b) not applied",
                    "sloppypar" => "line-breaking tolerance not changed",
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
                    self.push_scantokens_str("\\par\\noindent\\textbf{Keywords: }", span);
                }
                self.push_env_hook(&format!("__ftx_env_beg_{env}"));
                return None;
            }
            "acknowledgments" | "acknowledgements" | "acknowledgment"
            | "acknowledgement" | "Acknowledgement" | "Acknowledgements" | "ack"
            | "acks" => {
                self.open_group();
                self.env_stack.push(env);
                let (safe_offset, line) = self.current_safe_main_cursor();
                return Some(StomachCommand::SectionHeading {
                    level: 2,
                    number: None,
                    title: String::from("Acknowledgments"),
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
                    span,
                    safe_offset,
                    line,
                });
            }
            "picture" => {
                let _ = self.try_read_paren_text();
                let _ = self.try_read_paren_text();
                // \put contents are set as text; lines, circles, ovals and vectors are dropped.
                self.approximate(span, "picture environment: drawing approximated");
                self.open_group();
                self.env_stack.push(env);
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
                self.open_group();
                self.env_stack.push(env);
                return Some(StomachCommand::SetCentering(true));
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
                    self.eqtb.set_dimen(DimenReg::COLUMNWIDTH, sub_w, false);
                }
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
                let placement_spec = self
                    .try_read_bracket_tokens()
                    .map(|t| self.tokens_to_plain_text(&t))
                    .unwrap_or_else(|| {
                        if is_algo {
                            String::from("h")
                        } else {
                            String::from("t")
                        }
                    });
                let spanning = env.ends_with('*');
                self.open_group();
                if spanning {
                    let full_tw = self.eqtb.dimen(DimenReg::FULL_TEXTWIDTH);
                    if full_tw.sp() > 0 {
                        self.eqtb.set_dimen(DimenReg::HSIZE, full_tw, false);
                    }
                }
                self.eqtb.set_count(CountReg::ENUM_I, 0, true); // reset subfigure a,b,c counter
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
                let lines = self.parse_algorithmic_env(numbered);
                let (safe_offset, line) = self.current_safe_main_cursor();
                return Some(StomachCommand::AlgorithmicBlock {
                    lines,
                    span,
                    safe_offset,
                    line,
                });
            }
            "verbatim" | "verbatim*" | "Verbatim" | "BVerbatim" | "LVerbatim"
            | "lstlisting" | "minted" => {
                self.in_hmode_hint = false;
                if matches!(env.as_str(), "Verbatim" | "BVerbatim" | "LVerbatim") {
                    let _ = self.try_read_raw_lstlisting_brackets();
                }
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
                    caption: formatted_cap,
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
                self.env_stack.push(env);
                let (safe_offset, line) = self.current_safe_main_cursor();
                return Some(StomachCommand::SectionHeading {
                    level: 1,
                    number: None,
                    title: "References".into(),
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
            return Some(StomachCommand::EndDocument);
        }
        if let Some(pos) = self.env_stack.iter().rposition(|e| e == &env) {
            self.env_stack.remove(pos);
        }
        self.push_env_hook(&format!("__ftx_env_end_{env}"));
        if env == "abstract" {
            // latex.ltx \end: the environment's end code (\endquotation's \par) runs
            // inside the group; the \endgroup follows.
            let eg = self.interner.intern("__ferritex_endgroup");
            self.push_tokens(vec![Token::new(TokenKind::ControlSeq(eg), span)]);
            return Some(StomachCommand::EndAbstract { span });
        }
        if !env.is_empty()
            && !matches!(
                env.as_str(),
                "end"
                    | "minipage"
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
            "center" => Some(StomachCommand::SetCentering(false)),
            "subfigure" | "subtable" | "minipage" | "boxedminipage" | "varwidth" => {
                Some(StomachCommand::EndSubfigure { span })
            }
            "figure" | "figure*" | "table" | "table*" | "algorithm" | "algorithm*"
            | "algorithm2e" | "algorithm2e*" | "function" | "function*" | "procedure"
            | "procedure*" | "teaserfigure" | "sidewaysfigure" | "sidewaysfigure*"
            | "sidewaystable" | "sidewaystable*" | "wrapfigure" | "wraptable"
            | "floatingfigure" | "floatingtable"
            | "SCfigure" | "SCfigure*" | "SCtable" | "SCtable*" | "listing"
            | "listing*" => {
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
                let (safe_offset, line) = self.current_safe_main_cursor();
                Some(StomachCommand::VSkip {
                    glue: GlueSpec::fixed(Scaled::from_pt_f64(6.0)),
                    star: false,
                    span,
                    safe_offset,
                    line,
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
            "\u{2022}".into()
        };
        self.in_hmode_hint = true;
        Some(StomachCommand::ListItem {
            marker,
            indent: Scaled::from_pt_f64(18.0 * (depth as f64)),
            dest: None,
            span,
        })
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
}
