//! Two-pass `\tableofcontents` / `\addcontentsline` and publication-grade `algorithm2e`,
//! `algpseudocode`, and `algorithmic` parsing & customization.

use crate::vm::*;

#[derive(Clone)]
struct Algo2eEvalState {
    style: Algo2eStyle,
    line_mode: Algo2eLineMode,
    end_mode: Algo2eEndMode,
    lines_numbered: bool,
    print_semicolon: bool,
    no_caption_prefix: bool,
    line_counter: u32,
    caption_toks: Option<Vec<Token>>,
    title_of_algo: Option<Vec<Token>>,
    labels: Vec<String>,
    pending_vspace: Scaled,
}

impl<'a> TexVm<'a> {
    // =========================================================================
    // 1. Table of Contents (`\tableofcontents` & `\addcontentsline`)
    // =========================================================================

    pub(in crate::vm) fn record_section_toc_entry(
        &mut self,
        level: i8,
        number: Option<&str>,
        opt_short: Option<Vec<Token>>,
        title_toks: Vec<Token>,
        plain_title: &str,
        span: SourceSpan,
    ) {
        if !self.in_document {
            return;
        }
        let tocdepth = self.eqtb.count(CountReg::LATEX_TOCDEPTH);
        if (level as i32) > tocdepth {
            return;
        }
        if level == 0 {
            self.has_chapters = true;
        }
        let dest = format!("sec:{}", number.unwrap_or(plain_title));
        let entry_toks = opt_short.unwrap_or(title_toks);
        let base_sz = Scaled::from_pt_f64(self.base_font_pt.max(8.0));
        let (rich_title, _) = self.eval_algo_tokens(entry_toks.clone(), base_sz, false, span);
        let exp_short = self.expand_token_vec(entry_toks);
        let toc_title_s = self.tokens_to_plain_text(&exp_short).trim().to_string();
        let final_title = if toc_title_s.is_empty() {
            plain_title.trim().to_string()
        } else {
            toc_title_s
        };
        let page = self.eqtb.count(CountReg::PAGE_NO).max(1);
        self.recorded_toc.push(TocEntry {
            level,
            number: number.map(String::from),
            title: final_title,
            rich_title,
            page,
            dest,
        });
    }

    pub(in crate::vm) fn handle_addcontentsline(
        &mut self,
        file_toks: Vec<Token>,
        kind_toks: Vec<Token>,
        span: SourceSpan,
    ) -> Option<StomachCommand> {
        let entry_toks = self.read_macro_arg();
        if !self.in_document {
            return None;
        }
        let file_exp = self.expand_token_vec(file_toks);
        let file_s = self.tokens_to_plain_text(&file_exp);
        if !file_s.trim().eq_ignore_ascii_case("toc") {
            return None;
        }
        let kind_exp = self.expand_token_vec(kind_toks);
        let kind_s = self.tokens_to_plain_text(&kind_exp);
        let level: i8 = match kind_s.trim().to_ascii_lowercase().as_str() {
            "part" => -1,
            "chapter" => {
                self.has_chapters = true;
                0
            }
            "section" => 1,
            "subsection" => 2,
            "subsubsection" => 3,
            "paragraph" => 4,
            "subparagraph" => 5,
            _ => return None,
        };
        let tocdepth = self.eqtb.count(CountReg::LATEX_TOCDEPTH);
        if (level as i32) > tocdepth {
            return None;
        }

        // Strip optional `\protect` and extract leading `\numberline{<num>}` if present.
        let (num_opt, rest_toks) = self.split_numberline_tokens(&entry_toks);
        let base_sz = Scaled::from_pt_f64(self.base_font_pt.max(8.0));
        let (rich_title, _) = self.eval_algo_tokens(rest_toks.clone(), base_sz, false, span);
        let exp_rest = self.expand_token_vec(rest_toks);
        let title = self.tokens_to_plain_text(&exp_rest).trim().to_string();
        if title.is_empty() && rich_title.is_empty() {
            return None;
        }
        let dest = format!(
            "sec:toc:{level}:{}:{}",
            num_opt.as_deref().unwrap_or(""),
            title
        );
        let page = self.eqtb.count(CountReg::PAGE_NO).max(1);
        self.recorded_toc.push(TocEntry {
            level,
            number: num_opt,
            title,
            rich_title,
            page,
            dest: dest.clone(),
        });
        if self.has_table_of_contents || !self.toc_entries.is_empty() {
            return Some(StomachCommand::AnchorDest { name: dest });
        }
        None
    }

    fn split_numberline_tokens(&mut self, toks: &[Token]) -> (Option<String>, Vec<Token>) {
        let mut idx = 0usize;
        while idx < toks.len() {
            match toks[idx].kind {
                TokenKind::Char {
                    cat: CatCode::Space,
                    ..
                } => idx += 1,
                TokenKind::ControlSeq(cid) if self.interner.resolve(cid) == "protect" => idx += 1,
                _ => break,
            }
        }
        if idx < toks.len() {
            if let TokenKind::ControlSeq(cid) = toks[idx].kind {
                if self.interner.resolve(cid) == "numberline" {
                    let (grp, rem) = Self::extract_braced_group(&toks[idx + 1..]);
                    let exp_num = self.expand_token_vec(grp);
                    let num_s = self.tokens_to_plain_text(&exp_num).trim().to_string();
                    let n_opt = (!num_s.is_empty()).then_some(num_s);
                    return (n_opt, rem);
                }
            }
        }
        (None, toks.to_vec())
    }

    pub(in crate::vm) fn handle_tableofcontents(
        &mut self,
        span: SourceSpan,
    ) -> Option<StomachCommand> {
        self.has_table_of_contents = true;
        self.in_hmode_hint = false;
        let heading = self
            .eval_macro_plain_if_defined("contentsname")
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| String::from("Contents"));
        let has_chapters =
            self.has_chapters || self.toc_entries.iter().any(|e| e.level == 0);
        let (safe_offset, line) = self.current_safe_main_cursor();
        Some(StomachCommand::TableOfContents {
            heading,
            entries: self.toc_entries.clone(),
            has_chapters,
            hyperref_enabled: self.hyperref_cfg.enabled,
            span,
            safe_offset,
            line,
        })
    }

    pub(in crate::vm) fn eval_macro_plain_if_defined(&mut self, cs_name: &str) -> Option<String> {
        let cid = self.interner.intern(cs_name);
        match self.eqtb.cs(cid) {
            CsBinding::Macro(mid) => {
                let def = self.macros.get(mid);
                if def.param_count == 0 {
                    let body = def.body.clone();
                    let exp = self.expand_token_vec(body);
                    Some(self.tokens_to_plain_text(&exp))
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    // =========================================================================
    // 2. Package Options & Customizations (`algorithm2e`, `algpseudocode`, `algorithmic`)
    // =========================================================================

    pub(in crate::vm) fn apply_algo_package_options(
        &mut self,
        pkg_lower: &str,
        opt_toks: Option<&[Token]>,
    ) {
        let opt_s = opt_toks
            .map(|t| self.tokens_to_plain_text(t))
            .unwrap_or_default();
        match pkg_lower {
            "algorithm2e" => {
                self.algo_cfg.algo2e_loaded = true;
                // `algorithm2e.sty` ExecuteOptions defaults: plain, lined, shortend, semicolon printed.
                self.algo_cfg.algo2e_line_mode = Algo2eLineMode::Lined;
                self.algo_cfg.algo2e_end_mode = Algo2eEndMode::ShortEnd;
                self.algo_cfg.algo2e_print_semicolon = true;
                for raw_opt in opt_s.split(',') {
                    match raw_opt.trim().to_ascii_lowercase().as_str() {
                        "ruled" | "algoruled" | "tworuled" => {
                            self.algo_cfg.algo2e_style = Algo2eStyle::Ruled;
                        }
                        "boxed" => {
                            self.algo_cfg.algo2e_style = Algo2eStyle::Boxed;
                        }
                        "boxruled" => {
                            self.algo_cfg.algo2e_style = Algo2eStyle::BoxRuled;
                        }
                        "plain" | "plainruled" => {
                            self.algo_cfg.algo2e_style = Algo2eStyle::Plain;
                        }
                        "vlined" => {
                            self.algo_cfg.algo2e_line_mode = Algo2eLineMode::Vlined;
                        }
                        "lined" => {
                            self.algo_cfg.algo2e_line_mode = Algo2eLineMode::Lined;
                        }
                        "noline" => {
                            self.algo_cfg.algo2e_line_mode = Algo2eLineMode::NoLine;
                        }
                        "linesnumbered" => {
                            self.algo_cfg.algo2e_lines_numbered = true;
                        }
                        "linesnumberedhidden" | "nolinesnumbered" => {
                            self.algo_cfg.algo2e_lines_numbered = false;
                        }
                        "noend" => {
                            self.algo_cfg.algo2e_end_mode = Algo2eEndMode::NoEnd;
                        }
                        "longend" => {
                            self.algo_cfg.algo2e_end_mode = Algo2eEndMode::LongEnd;
                        }
                        "shortend" => {
                            self.algo_cfg.algo2e_end_mode = Algo2eEndMode::ShortEnd;
                        }
                        "nosemicolon" | "dontprintsemicolon" => {
                            self.algo_cfg.algo2e_print_semicolon = false;
                        }
                        "algo2e" => {
                            self.algo_cfg.algo2e_env_only = true;
                        }
                        _ => {}
                    }
                }
            }
            "algpseudocode" | "algorithmic" | "algcompatible" | "algorithmicx" => {
                for raw_opt in opt_s.split(',') {
                    match raw_opt.trim().to_ascii_lowercase().as_str() {
                        "noend" => self.algo_cfg.alg_noend = true,
                        "end" => self.algo_cfg.alg_noend = false,
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }

    pub(in crate::vm) fn handle_algo2e_global_style_cmd(&mut self, name: &str) -> bool {
        match name {
            "LinesNumbered" | "linesnumbered" => {
                self.algo_cfg.algo2e_lines_numbered = true;
                true
            }
            "LinesNotNumbered" => {
                self.algo_cfg.algo2e_lines_numbered = false;
                true
            }
            "SetAlgoLined" | "SetLine" => {
                self.algo_cfg.algo2e_line_mode = Algo2eLineMode::Lined;
                true
            }
            "SetAlgoVlined" | "SetVline" => {
                self.algo_cfg.algo2e_line_mode = Algo2eLineMode::Vlined;
                true
            }
            "SetAlgoNoLine" | "SetNoline" => {
                self.algo_cfg.algo2e_line_mode = Algo2eLineMode::NoLine;
                true
            }
            "SetAlgoNoEnd" => {
                self.algo_cfg.algo2e_end_mode = Algo2eEndMode::NoEnd;
                true
            }
            "SetAlgoLongEnd" => {
                self.algo_cfg.algo2e_end_mode = Algo2eEndMode::LongEnd;
                true
            }
            "SetAlgoShortEnd" => {
                self.algo_cfg.algo2e_end_mode = Algo2eEndMode::ShortEnd;
                true
            }
            "DontPrintSemicolon" | "dontprintsemicolon" => {
                self.algo_cfg.algo2e_print_semicolon = false;
                true
            }
            "PrintSemicolon" | "printsemicolon" => {
                self.algo_cfg.algo2e_print_semicolon = true;
                true
            }
            _ => false,
        }
    }

    pub(in crate::vm) fn apply_restyle_algo(&mut self, style_arg: &str) {
        match style_arg.trim().to_ascii_lowercase().as_str() {
            "ruled" | "algoruled" | "tworuled" => {
                self.algo_cfg.algo2e_style = Algo2eStyle::Ruled;
            }
            "boxed" => {
                self.algo_cfg.algo2e_style = Algo2eStyle::Boxed;
            }
            "boxruled" => {
                self.algo_cfg.algo2e_style = Algo2eStyle::BoxRuled;
            }
            "plain" | "plainruled" => {
                self.algo_cfg.algo2e_style = Algo2eStyle::Plain;
            }
            _ => {}
        }
    }

    pub(in crate::vm) fn handle_algrenewtext(&mut self) {
        let _ = self.try_read_bracket_tokens();
        let name_s = self.read_braced_or_word_text();
        let clean_key = name_s
            .trim()
            .trim_start_matches('\\')
            .to_ascii_lowercase();
        let _nargs = self.try_read_bracket_tokens();
        let body = self.read_macro_arg();
        let exp = self.expand_token_vec(body);
        let text = self.tokens_to_plain_text(&exp).trim().to_string();
        if !clean_key.is_empty() {
            if text.is_empty() && clean_key.starts_with("end") {
                if !self.algo_cfg.alg_suppressed_ends.contains(&clean_key) {
                    self.algo_cfg.alg_suppressed_ends.push(clean_key);
                }
            } else if let Some(slot) = self
                .algo_cfg
                .alg_custom_texts
                .iter_mut()
                .find(|(k, _)| k == &clean_key)
            {
                slot.1 = text;
            } else {
                self.algo_cfg.alg_custom_texts.push((clean_key, text));
            }
        }
    }

    pub(in crate::vm) fn handle_algtext(&mut self) {
        let star = self.consume_optional_star();
        let _ = self.try_read_bracket_tokens();
        let name_s = self.read_braced_or_word_text();
        let clean_key = name_s
            .trim()
            .trim_start_matches('\\')
            .to_ascii_lowercase();
        if star {
            if !clean_key.is_empty() && !self.algo_cfg.alg_suppressed_ends.contains(&clean_key) {
                self.algo_cfg.alg_suppressed_ends.push(clean_key);
            }
        } else {
            let _ = self.try_read_bracket_tokens();
            if self.peek_is_begin_group() {
                let body = self.read_macro_arg();
                let exp = self.expand_token_vec(body);
                let text = self.tokens_to_plain_text(&exp).trim().to_string();
                if !clean_key.is_empty() {
                    if let Some(slot) = self
                        .algo_cfg
                        .alg_custom_texts
                        .iter_mut()
                        .find(|(k, _)| k == &clean_key)
                    {
                        slot.1 = text;
                    } else {
                        self.algo_cfg.alg_custom_texts.push((clean_key, text));
                    }
                }
            }
        }
    }

    pub(in crate::vm) fn lookup_alg_custom_text(&self, cmd_lower: &str) -> Option<&str> {
        self.algo_cfg
            .alg_custom_texts
            .iter()
            .find(|(k, _)| k == cmd_lower)
            .map(|(_, v)| v.as_str())
    }

    pub(in crate::vm) fn is_alg_end_suppressed(&self, cmd_lower: &str) -> bool {
        self.algo_cfg.alg_noend
            || self
                .algo_cfg
                .alg_suppressed_ends
                .iter()
                .any(|k| k == cmd_lower)
    }

    // =========================================================================
    // 3. Small-Caps (`\textsc` / `\Call`) Helper for Text & Math
    // =========================================================================

    /// Pushes small-caps tokens where lowercase ASCII letters become uppercase at `0.8x` font size
    /// and existing uppercase / non-lowercase characters stay at `1.0x` font size.
    pub(in crate::vm) fn push_smallcaps_str(&mut self, txt: &str, span: SourceSpan) {
        let mut out: Vec<Token> = Vec::with_capacity(txt.len() + 8);
        let chars: Vec<char> = txt.chars().collect();
        let mut i = 0usize;
        while i < chars.len() {
            if chars[i].is_ascii_lowercase() {
                let start = i;
                while i < chars.len() && chars[i].is_ascii_lowercase() {
                    i += 1;
                }
                let run: String = chars[start..i]
                    .iter()
                    .map(|c| c.to_ascii_uppercase())
                    .collect();
                out.extend(self.tokenize_tex_snippet("{\\footnotesize ", span));
                out.extend(Self::str_to_other_tokens(&run, span));
                out.push(Token::new(
                    TokenKind::Char {
                        ch: '}',
                        cat: CatCode::EndGroup,
                    },
                    span,
                ));
            } else {
                let start = i;
                while i < chars.len() && !chars[i].is_ascii_lowercase() {
                    i += 1;
                }
                let run: String = chars[start..i].iter().collect();
                out.extend(Self::str_to_other_tokens(&run, span));
            }
        }
        self.push_tokens(out);
    }

    // =========================================================================
    // 4. Rich Inline + Display Math Evaluation for Algorithm Lines
    // =========================================================================

    fn classify_algo_font(
        &self,
        fk: FontKey,
        default_italic: bool,
        base_size: Scaled,
    ) -> (RichStyleKind, u16) {
        let scale = if base_size.sp() > 0 && fk.size_sp.sp() > 0 {
            ((fk.size_sp.sp() as i64 * 1000 + (base_size.sp() as i64 / 2)) / (base_size.sp() as i64))
                .clamp(250, 4000) as u16
        } else {
            1000
        };
        if self.fonts.slot_tfm_name(fk.tfm_id).starts_with("tc") {
            return (RichStyleKind::Ts1(fk.tfm_id), scale);
        }
        let style = match fk.style {
            FontStyle::MathSymbol | FontStyle::MathItalic | FontStyle::MathExtension => {
                RichStyleKind::MathSym(fk.style)
            }
            FontStyle::Roman => {
                if default_italic {
                    RichStyleKind::Roman
                } else {
                    RichStyleKind::Inherit
                }
            }
            FontStyle::Italic => RichStyleKind::Italic,
            FontStyle::Bold => RichStyleKind::Bold,
            FontStyle::BoldItalic => RichStyleKind::BoldItalic,
            FontStyle::Typewriter => RichStyleKind::Typewriter,
        };
        (style, scale)
    }

    fn push_algo_char(
        items: &mut Vec<TitleInline>,
        ch: char,
        style: RichStyleKind,
        scale_permille: u16,
        color_rgba: Option<u32>,
    ) {
        if let Some(TitleInline::Text {
            text,
            style: last_style,
            scale_permille: last_scale,
            color_rgba: last_col,
        }) = items.last_mut()
        {
            if *last_style == style && *last_scale == scale_permille && *last_col == color_rgba {
                text.push(ch);
                return;
            }
        }
        let mut text = String::with_capacity(8);
        text.push(ch);
        items.push(TitleInline::Text {
            text,
            style,
            scale_permille,
            color_rgba,
        });
    }

    pub(in crate::vm) fn eval_algo_tokens(
        &mut self,
        tokens: Vec<Token>,
        base_size: Scaled,
        default_italic: bool,
        _span: SourceSpan,
    ) -> (Vec<TitleInline>, Option<AlgoDisplayRow>) {
        if tokens.is_empty() {
            return (Vec::new(), None);
        }
        let saved_stack = core::mem::take(&mut self.input_stack);
        let saved_hmode = self.in_hmode_hint;
        let saved_box_nest = core::mem::take(&mut self.box_nest);
        let saved_pending_ends = core::mem::take(&mut self.pending_box_ends);
        let default_color = self.eqtb.color_rgba();

        self.open_group();
        let start_style = if default_italic {
            FontStyle::Italic
        } else {
            FontStyle::Roman
        };
        let start_fk = FontKey::styled(start_style, base_size);
        self.eqtb.set_font(start_fk, false);
        let base_em = self.fonts.em_quad(start_fk);
        self.in_hmode_hint = true;
        self.push_tokens(tokens);

        let mut items: Vec<TitleInline> = Vec::new();
        let mut display_math: Option<AlgoDisplayRow> = None;
        let mut safety = 0usize;

        while !self.input_stack.is_empty() && safety < 16_384 {
            safety += 1;
            let Some(cmd) = self.next_stomach_command() else {
                break;
            };
            match cmd {
                StomachCommand::Char {
                    ch,
                    font,
                    color_rgba,
                    ..
                } => {
                    if ch == '\u{1F}' {
                        items.push(TitleInline::HSkip {
                            glue: GlueSpec::ZERO,
                            em_permille: 2000,
                        });
                        continue;
                    }
                    let (st, sc) = self.classify_algo_font(font, default_italic, base_size);
                    let col = (color_rgba != default_color).then_some(color_rgba);
                    Self::push_algo_char(&mut items, ch, st, sc, col);
                }
                StomachCommand::Space { non_breaking, .. } => {
                    if non_breaking
                        || (!items.is_empty()
                            && !matches!(
                                items.last(),
                                Some(TitleInline::Space { .. } | TitleInline::LineBreak { .. })
                            ))
                    {
                        items.push(TitleInline::Space { non_breaking });
                    }
                }
                StomachCommand::HSkip { glue, .. } => {
                    let em_permille = if glue.stretch == Scaled::ZERO
                        && glue.shrink == Scaled::ZERO
                        && base_em.sp() > 0
                        && (glue.width == base_em || glue.width == base_em + base_em)
                    {
                        if glue.width == base_em { 1000 } else { 2000 }
                    } else {
                        0
                    };
                    items.push(TitleInline::HSkip { glue, em_permille });
                }
                StomachCommand::HKern { width } => {
                    items.push(TitleInline::HKern { width });
                }
                StomachCommand::ItalicCorrection => items.push(TitleInline::ItalicCorrection),
                StomachCommand::MaybeItalicCorrection => {
                    items.push(TitleInline::MaybeItalicCorrection);
                }
                StomachCommand::DiscretionaryHyphen { .. } => {
                    items.push(TitleInline::DiscretionaryHyphen);
                }
                StomachCommand::HRule {
                    width_opt: Some(_), ..
                } => {
                    if matches!(items.last(), Some(TitleInline::HKern { .. })) {
                        items.pop();
                    }
                    items.push(TitleInline::UnderscoreRule);
                }
                StomachCommand::ForceLineBreak { extra_vspace, .. } => {
                    while matches!(items.last(), Some(TitleInline::Space { non_breaking: false })) {
                        items.pop();
                    }
                    items.push(TitleInline::LineBreak { extra_vspace });
                }
                StomachCommand::InlineMath { formula, .. } => {
                    if !formula.list.is_empty() {
                        items.push(TitleInline::Math(formula));
                    }
                }
                StomachCommand::DisplayMath {
                    rows,
                    kind,
                    env,
                    color_rgba,
                    span: dspan,
                    ..
                } => {
                    display_math = Some(AlgoDisplayRow::Math {
                        rows,
                        kind,
                        env,
                        color_rgba,
                        span: dspan,
                    });
                }
                StomachCommand::CodeInline { text, .. } => {
                    for ch in text.chars() {
                        Self::push_algo_char(
                            &mut items,
                            ch,
                            RichStyleKind::Typewriter,
                            1000,
                            None,
                        );
                    }
                }
                _ => {}
            }
        }

        while matches!(items.last(), Some(TitleInline::Space { non_breaking: false })) {
            items.pop();
        }

        self.close_group();
        self.pending_box_ends = saved_pending_ends;
        self.box_nest = saved_box_nest;
        self.in_hmode_hint = saved_hmode;
        self.input_stack = saved_stack;
        (items, display_math)
    }

    fn extract_braced_group(toks: &[Token]) -> (Vec<Token>, Vec<Token>) {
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
    }

    fn empty_table_cell() -> TableCell {
        TableCell {
            segments: Vec::new(),
            col_span: 1,
            align_override: None,
        }
    }

    // =========================================================================
    // 5. `algorithm2e` Full Structured Float & Environment Parser
    // =========================================================================

    pub(in crate::vm) fn should_try_algo2e_env(&self, env: &str) -> bool {
        let base = env.trim_end_matches('*');
        if matches!(base, "algorithm2e" | "function" | "procedure") {
            return true;
        }
        if base == "algorithm" && self.algo_cfg.algo2e_loaded && !self.algo_cfg.algo2e_env_only {
            return true;
        }
        false
    }

    /// Reads `\begin{algorithm}[placement] ... \end{algorithm}` when `algorithm2e` is active.
    /// If the body actually contains `\begin{algorithmic}`, pushes the body + `\end{...}` back
    /// onto the input stack and returns `None` so standard `algorithm` + `algorithmic` runs!
    pub(in crate::vm) fn try_parse_algo2e_float_env(
        &mut self,
        env: &str,
        placement_spec: &str,
        spanning: bool,
        span: SourceSpan,
    ) -> Option<StomachCommand> {
        let mut raw_tokens = Vec::new();
        let mut depth = 1i32;
        let mut contains_algorithmic = false;
        while let Some(tok) = self.next_raw_token() {
            if let TokenKind::ControlSeq(id) = tok.kind {
                let cname = self.interner.resolve(id).to_string();
                if cname == "begin" {
                    let sub = self.read_braced_or_word_text();
                    let sub_trim = sub.trim();
                    if sub_trim == "algorithmic" {
                        contains_algorithmic = true;
                    }
                    if sub_trim == env {
                        depth += 1;
                    }
                    let begin_id = self.interner.intern("begin");
                    raw_tokens.push(Token::new(TokenKind::ControlSeq(begin_id), tok.span));
                    raw_tokens.push(Token::new(
                        TokenKind::Char {
                            ch: '{',
                            cat: CatCode::BeginGroup,
                        },
                        tok.span,
                    ));
                    raw_tokens.extend(Self::str_to_other_tokens(sub_trim, tok.span));
                    raw_tokens.push(Token::new(
                        TokenKind::Char {
                            ch: '}',
                            cat: CatCode::EndGroup,
                        },
                        tok.span,
                    ));
                    continue;
                } else if cname == "end" {
                    let sub = self.read_braced_or_word_text();
                    let sub_trim = sub.trim();
                    if sub_trim == env {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    let end_id = self.interner.intern("end");
                    raw_tokens.push(Token::new(TokenKind::ControlSeq(end_id), tok.span));
                    raw_tokens.push(Token::new(
                        TokenKind::Char {
                            ch: '{',
                            cat: CatCode::BeginGroup,
                        },
                        tok.span,
                    ));
                    raw_tokens.extend(Self::str_to_other_tokens(sub_trim, tok.span));
                    raw_tokens.push(Token::new(
                        TokenKind::Char {
                            ch: '}',
                            cat: CatCode::EndGroup,
                        },
                        tok.span,
                    ));
                    continue;
                }
            }
            raw_tokens.push(tok);
        }

        if contains_algorithmic && env.trim_end_matches('*') == "algorithm" {
            let end_id = self.interner.intern("end");
            raw_tokens.push(Token::new(TokenKind::ControlSeq(end_id), span));
            raw_tokens.push(Token::new(
                TokenKind::Char {
                    ch: '{',
                    cat: CatCode::BeginGroup,
                },
                span,
            ));
            raw_tokens.extend(Self::str_to_other_tokens(env, span));
            raw_tokens.push(Token::new(
                TokenKind::Char {
                    ch: '}',
                    cat: CatCode::EndGroup,
                },
                span,
            ));
            self.push_tokens(raw_tokens);
            return None;
        }

        let base_env = env.trim_end_matches('*');
        let is_proc_or_fn = matches!(base_env, "procedure" | "function");
        let base_sz = self.eqtb.font().size_sp;

        let mut st = Algo2eEvalState {
            style: self.algo_cfg.algo2e_style,
            line_mode: self.algo_cfg.algo2e_line_mode,
            end_mode: self.algo_cfg.algo2e_end_mode,
            lines_numbered: self.algo_cfg.algo2e_lines_numbered,
            print_semicolon: self.algo_cfg.algo2e_print_semicolon,
            no_caption_prefix: false,
            line_counter: 0,
            caption_toks: None,
            title_of_algo: None,
            labels: Vec::new(),
            pending_vspace: Scaled::ZERO,
        };

        let mut lines = Vec::new();
        self.parse_algo2e_block_tokens(&raw_tokens, 0, &[], &mut st, base_sz, span, &mut lines);

        // Step algorithm counter if there is a caption (or `\label`) so `\label` at the top or bottom
        // of `\begin{algorithm}...\end{algorithm}` binds to the exact `Algorithm N` number!
        let mut caption_prefix: Option<String> = None;
        let mut caption_body: Vec<TitleInline> = Vec::new();
        if let Some(cap_toks) = st.caption_toks.take() {
            if is_proc_or_fn {
                let kind_title = if base_env == "function" {
                    "Function"
                } else {
                    "Procedure"
                };
                if !st.no_caption_prefix {
                    caption_prefix = Some(kind_title.to_string());
                }
                let (inlines, _) = self.eval_algo_tokens(cap_toks, base_sz, false, span);
                caption_body = inlines;
            } else {
                let n = self.eqtb.count(CountReg::ALGORITHM_NO) + 1;
                self.eqtb.set_count(CountReg::ALGORITHM_NO, n, true);
                let s = self.format_counter_with_section("algorithm", n);
                self.last_ref_value = s.clone();
                self.last_ref_kind = String::from("Algorithm");
                if !st.no_caption_prefix {
                    let alg_name = self
                        .eval_macro_plain_if_defined("algorithmcfname")
                        .filter(|v| !v.trim().is_empty())
                        .unwrap_or_else(|| String::from("Algorithm"));
                    caption_prefix = Some(format!("{} {s}:", alg_name.trim()));
                }
                let (inlines, _) = self.eval_algo_tokens(cap_toks, base_sz, false, span);
                caption_body = inlines;
            }
        } else if let Some(title_toks) = st.title_of_algo.take() {
            let (inlines, _) = self.eval_algo_tokens(title_toks, base_sz, false, span);
            caption_body = inlines;
        }

        let pg = self.eqtb.count(CountReg::PAGE_NO).max(1);
        let mut destinations = Vec::new();
        for lk in &st.labels {
            self.labels.insert(lk.clone(), self.last_ref_value.clone());
            self.label_kinds
                .insert(lk.clone(), self.last_ref_kind.clone());
            self.label_pages.insert(lk.clone(), pg);
            destinations.push(format!("label:{lk}"));
        }

        let is_here = placement_spec.contains('H');
        let post_glue = if is_here {
            // `algorithm2e` `[H]` compact spacing (`\algomargin` / `\intextsep` without excess gaps)
            GlueSpec::new(
                Scaled::from_pt_f64(6.0),
                Scaled::from_pt_f64(2.0),
                Scaled::from_pt_f64(2.0),
            )
        } else {
            GlueSpec::new(
                Scaled::from_pt_f64(10.0),
                Scaled::from_pt_f64(3.0),
                Scaled::from_pt_f64(2.0),
            )
        };

        let (safe_offset, line) = self.current_safe_main_cursor();
        self.pending_box_ends.push(StomachCommand::AlgorithmicBlock {
            lines,
            meta: Some(AlgoBlockMeta {
                is_algo2e: true,
                style: st.style,
                caption_prefix,
                caption_body,
                indent_step_sp: None,
                destinations,
            }),
            span,
            safe_offset,
            line,
        });
        self.pending_box_ends.push(StomachCommand::EndFloat {
            glue: post_glue,
            bottom_rule: false,
            span,
        });

        if is_here {
            // Small top breathing room before `[H]` ruled box
            self.pending_box_ends.insert(
                0,
                StomachCommand::VSkip {
                    glue: GlueSpec::new(
                        Scaled::from_pt_f64(4.0),
                        Scaled::from_pt_f64(2.0),
                        Scaled::from_pt_f64(1.0),
                    ),
                    star: false,
                    span,
                    safe_offset,
                    line,
                },
            );
        }

        Some(StomachCommand::BeginFloat {
            placement_spec: placement_spec.to_string(),
            spanning,
            top_rule: false,
        })
    }

    fn read_algo2e_paren_comment(toks: &[Token], idx: &mut usize) -> Option<Vec<Token>> {
        let mut k = *idx;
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
                    ch: '(',
                    cat: CatCode::Other,
                }
            )
        {
            k += 1;
            let start = k;
            let mut d = 1i32;
            while k < toks.len() && d > 0 {
                match toks[k].kind {
                    TokenKind::Char { ch: '(', .. } => d += 1,
                    TokenKind::Char { ch: ')', .. } => d -= 1,
                    _ => {}
                }
                k += 1;
            }
            let end = k.saturating_sub(1).max(start);
            *idx = k;
            Some(toks[start..end].to_vec())
        } else {
            None
        }
    }

    fn read_algo2e_braced_arg(toks: &[Token], idx: &mut usize) -> Vec<Token> {
        let mut k = *idx;
        while k < toks.len() {
            match toks[k].kind {
                TokenKind::Char {
                    cat: CatCode::Space,
                    ..
                } => k += 1,
                TokenKind::ControlSeq(cid) => {
                    // Skip `\par` generated by blank lines between `{cond}` and `{body}`
                    let _ = cid;
                    break;
                }
                _ => break,
            }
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
            *idx = k;
            toks[start..end].to_vec()
        } else if k < toks.len() {
            *idx = k + 1;
            vec![toks[k]]
        } else {
            Vec::new()
        }
    }

    fn skip_algo2e_spaces_and_pars(&self, toks: &[Token], idx: &mut usize) {
        while *idx < toks.len() {
            match toks[*idx].kind {
                TokenKind::Char {
                    cat: CatCode::Space,
                    ..
                } => *idx += 1,
                TokenKind::ControlSeq(cid) if self.interner.resolve(cid) == "par" => *idx += 1,
                _ => break,
            }
        }
    }

    fn read_algo2e_bracket_opt(toks: &[Token], idx: &mut usize) -> Option<Vec<Token>> {
        let mut k = *idx;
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
                    ch: '[',
                    cat: CatCode::Other,
                }
            )
        {
            k += 1;
            let start = k;
            let mut d = 1i32;
            while k < toks.len() && d > 0 {
                match toks[k].kind {
                    TokenKind::Char { ch: '[', .. } => d += 1,
                    TokenKind::Char { ch: ']', .. } => d -= 1,
                    _ => {}
                }
                k += 1;
            }
            let end = k.saturating_sub(1).max(start);
            *idx = k;
            Some(toks[start..end].to_vec())
        } else {
            None
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn push_algo2e_stmt_line(
        &mut self,
        stmt_toks: Vec<Token>,
        comment_toks: Option<Vec<Token>>,
        append_semicolon: bool,
        force_numbered: bool,
        indent: u8,
        vlines: &[u8],
        st: &mut Algo2eEvalState,
        base_sz: Scaled,
        span: SourceSpan,
        out: &mut Vec<AlgorithmicLine>,
    ) {
        let (mut rich_body, display_math) = self.eval_algo_tokens(stmt_toks, base_sz, false, span);
        let rich_comment = comment_toks
            .map(|ct| self.eval_algo_tokens(ct, base_sz, false, span).0)
            .unwrap_or_default();
        if rich_body.is_empty() && display_math.is_none() && rich_comment.is_empty() {
            return;
        }
        if append_semicolon && st.print_semicolon && !rich_body.is_empty() {
            Self::push_algo_char(&mut rich_body, ';', RichStyleKind::Roman, 1000, None);
        }
        let line_number = if st.lines_numbered || force_numbered {
            st.line_counter += 1;
            Some(st.line_counter)
        } else {
            None
        };
        let extra_vspace = core::mem::replace(&mut st.pending_vspace, Scaled::ZERO);
        out.push(AlgorithmicLine {
            line_number,
            indent_level: indent,
            vline_levels: vlines.to_vec(),
            vline_end_ticks: Vec::new(),
            flush_left_header: false,
            keyword_prefix: None,
            rich_prefix: Vec::new(),
            body: Self::empty_table_cell(),
            rich_body,
            keyword_suffix: None,
            comment: None,
            rich_comment,
            slash_comment: true,
            display_math,
            extra_vspace_before: extra_vspace,
            labels: Vec::new(),
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn parse_algo2e_block_tokens(
        &mut self,
        toks: &[Token],
        indent: u8,
        vlines: &[u8],
        st: &mut Algo2eEvalState,
        base_sz: Scaled,
        span: SourceSpan,
        out: &mut Vec<AlgorithmicLine>,
    ) {
        let mut cur_stmt: Vec<Token> = Vec::new();
        let mut cur_cmt: Option<Vec<Token>> = None;
        let mut cur_force_nl = false;
        let mut math_dollar = false;
        let mut math_bracket_depth = 0i32;
        let mut math_env_depth = 0i32;
        let mut i = 0usize;

        let flush_cur = |vm: &mut Self,
                         cur_stmt: &mut Vec<Token>,
                         cur_cmt: &mut Option<Vec<Token>>,
                         cur_force_nl: &mut bool,
                         semi: bool,
                         st: &mut Algo2eEvalState,
                         out: &mut Vec<AlgorithmicLine>| {
            let s = core::mem::take(cur_stmt);
            let c = cur_cmt.take();
            let fnl = core::mem::replace(cur_force_nl, false);
            vm.push_algo2e_stmt_line(s, c, semi, fnl, indent, vlines, st, base_sz, span, out);
        };

        while i < toks.len() {
            let tok = toks[i];
            match tok.kind {
                TokenKind::Char {
                    cat: CatCode::MathShift,
                    ..
                } if math_env_depth == 0 && math_bracket_depth == 0 => {
                    if i + 1 < toks.len()
                        && matches!(
                            toks[i + 1].kind,
                            TokenKind::Char {
                                cat: CatCode::MathShift,
                                ..
                            }
                        )
                    {
                        math_dollar = !math_dollar;
                        cur_stmt.push(tok);
                        cur_stmt.push(toks[i + 1]);
                        i += 2;
                        continue;
                    }
                    math_dollar = !math_dollar;
                    cur_stmt.push(tok);
                    i += 1;
                    continue;
                }
                TokenKind::ControlSeq(cid) => {
                    let cname = self.interner.resolve(cid).to_string();
                    if cname == "[" && math_env_depth == 0 && !math_dollar {
                        math_bracket_depth += 1;
                        cur_stmt.push(tok);
                        i += 1;
                        continue;
                    }
                    if cname == "]" && math_bracket_depth > 0 {
                        math_bracket_depth -= 1;
                        cur_stmt.push(tok);
                        i += 1;
                        continue;
                    }
                    if cname == "begin" {
                        let mut next_i = i + 1;
                        let env_toks = Self::read_algo2e_braced_arg(toks, &mut next_i);
                        let env_name = self.tokens_to_plain_text(&env_toks);
                        let trimmed_env = env_name.trim();
                        if matches!(
                            trimmed_env,
                            "equation"
                                | "equation*"
                                | "align"
                                | "align*"
                                | "gather"
                                | "gather*"
                                | "multline"
                                | "multline*"
                                | "eqnarray"
                                | "eqnarray*"
                        ) {
                            math_env_depth += 1;
                        }
                        cur_stmt.extend_from_slice(&toks[i..next_i]);
                        i = next_i;
                        continue;
                    }
                    if cname == "end" && math_env_depth > 0 {
                        let mut next_i = i + 1;
                        let env_toks = Self::read_algo2e_braced_arg(toks, &mut next_i);
                        let env_name = self.tokens_to_plain_text(&env_toks);
                        let trimmed_env = env_name.trim();
                        cur_stmt.extend_from_slice(&toks[i..next_i]);
                        i = next_i;
                        if matches!(
                            trimmed_env,
                            "equation"
                                | "equation*"
                                | "align"
                                | "align*"
                                | "gather"
                                | "gather*"
                                | "multline"
                                | "multline*"
                                | "eqnarray"
                                | "eqnarray*"
                        ) {
                            math_env_depth -= 1;
                            if math_env_depth == 0 {
                                flush_cur(
                                    self,
                                    &mut cur_stmt,
                                    &mut cur_cmt,
                                    &mut cur_force_nl,
                                    false,
                                    st,
                                    out,
                                );
                            }
                        }
                        continue;
                    }

                    let in_math_here = math_dollar || math_bracket_depth > 0 || math_env_depth > 0;
                    if in_math_here {
                        cur_stmt.push(tok);
                        i += 1;
                        continue;
                    }

                    // Outside math mode: handle `algorithm2e` line terminators, directives, keywords, and blocks!
                    match cname.as_str() {
                        ";" => {
                            i += 1;
                            flush_cur(
                                self,
                                &mut cur_stmt,
                                &mut cur_cmt,
                                &mut cur_force_nl,
                                true,
                                st,
                                out,
                            );
                            continue;
                        }
                        "\\" => {
                            i += 1;
                            let _ = Self::read_algo2e_bracket_opt(toks, &mut i);
                            flush_cur(
                                self,
                                &mut cur_stmt,
                                &mut cur_cmt,
                                &mut cur_force_nl,
                                false,
                                st,
                                out,
                            );
                            continue;
                        }
                        "par" => {
                            i += 1;
                            continue;
                        }
                        "nl" => {
                            cur_force_nl = true;
                            i += 1;
                            continue;
                        }
                        "nllabel" => {
                            cur_force_nl = true;
                            i += 1;
                            let lk_toks = Self::read_algo2e_braced_arg(toks, &mut i);
                            let lk = self.tokens_to_plain_text(&lk_toks).trim().to_string();
                            if !lk.is_empty() {
                                st.labels.push(lk);
                            }
                            continue;
                        }
                        "label" => {
                            i += 1;
                            let lk_toks = Self::read_algo2e_braced_arg(toks, &mut i);
                            let lk = self.tokens_to_plain_text(&lk_toks).trim().to_string();
                            if !lk.is_empty() {
                                st.labels.push(lk);
                            }
                            continue;
                        }
                        "caption" => {
                            flush_cur(
                                self,
                                &mut cur_stmt,
                                &mut cur_cmt,
                                &mut cur_force_nl,
                                false,
                                st,
                                out,
                            );
                            i += 1;
                            let _ = Self::read_algo2e_bracket_opt(toks, &mut i);
                            let cap = Self::read_algo2e_braced_arg(toks, &mut i);
                            st.caption_toks = Some(cap);
                            continue;
                        }
                        "TitleOfAlgo" => {
                            flush_cur(
                                self,
                                &mut cur_stmt,
                                &mut cur_cmt,
                                &mut cur_force_nl,
                                false,
                                st,
                                out,
                            );
                            i += 1;
                            let t = Self::read_algo2e_braced_arg(toks, &mut i);
                            st.title_of_algo = Some(t);
                            continue;
                        }
                        "NoCaptionOfAlgo" => {
                            st.no_caption_prefix = true;
                            i += 1;
                            continue;
                        }
                        "RestoreCaptionOfAlgo" => {
                            st.no_caption_prefix = false;
                            i += 1;
                            continue;
                        }
                        "SetAlgoLined" | "SetLine" => {
                            st.line_mode = Algo2eLineMode::Lined;
                            i += 1;
                            continue;
                        }
                        "SetAlgoVlined" | "SetVline" => {
                            st.line_mode = Algo2eLineMode::Vlined;
                            i += 1;
                            continue;
                        }
                        "SetAlgoNoLine" | "SetNoline" | "SetNothing" => {
                            st.line_mode = Algo2eLineMode::NoLine;
                            i += 1;
                            continue;
                        }
                        "SetAlgoNoEnd" => {
                            st.end_mode = Algo2eEndMode::NoEnd;
                            i += 1;
                            continue;
                        }
                        "SetAlgoLongEnd" => {
                            st.end_mode = Algo2eEndMode::LongEnd;
                            i += 1;
                            continue;
                        }
                        "SetAlgoShortEnd" => {
                            st.end_mode = Algo2eEndMode::ShortEnd;
                            i += 1;
                            continue;
                        }
                        "LinesNumbered" | "linesnumbered" => {
                            st.lines_numbered = true;
                            i += 1;
                            continue;
                        }
                        "LinesNotNumbered" => {
                            st.lines_numbered = false;
                            i += 1;
                            continue;
                        }
                        "DontPrintSemicolon" | "dontprintsemicolon" => {
                            st.print_semicolon = false;
                            i += 1;
                            continue;
                        }
                        "PrintSemicolon" | "printsemicolon" => {
                            st.print_semicolon = true;
                            i += 1;
                            continue;
                        }
                        "RestyleAlgo" => {
                            i += 1;
                            let arg = Self::read_algo2e_braced_arg(toks, &mut i);
                            let s = self.tokens_to_plain_text(&arg);
                            match s.trim().to_ascii_lowercase().as_str() {
                                "ruled" | "algoruled" | "tworuled" => st.style = Algo2eStyle::Ruled,
                                "boxed" => st.style = Algo2eStyle::Boxed,
                                "boxruled" => st.style = Algo2eStyle::BoxRuled,
                                "plain" | "plainruled" => st.style = Algo2eStyle::Plain,
                                _ => {}
                            }
                            continue;
                        }
                        "BlankLine" => {
                            flush_cur(
                                self,
                                &mut cur_stmt,
                                &mut cur_cmt,
                                &mut cur_force_nl,
                                false,
                                st,
                                out,
                            );
                            st.pending_vspace += Scaled::from_pt_f64(3.5);
                            i += 1;
                            continue;
                        }
                        "IncMargin" | "DecMargin" => {
                            i += 1;
                            let _ = Self::read_algo2e_braced_arg(toks, &mut i);
                            continue;
                        }
                        "SetInd" => {
                            i += 1;
                            let _ = Self::read_algo2e_braced_arg(toks, &mut i);
                            let _ = Self::read_algo2e_braced_arg(toks, &mut i);
                            continue;
                        }
                        "tcp" | "tcc" => {
                            i += 1;
                            if i < toks.len()
                                && matches!(toks[i].kind, TokenKind::Char { ch: '*', .. })
                            {
                                i += 1;
                            }
                            let _ = Self::read_algo2e_bracket_opt(toks, &mut i);
                            let cmt = Self::read_algo2e_braced_arg(toks, &mut i);
                            if cur_stmt.is_empty() && cname == "tcc" {
                                // Standalone comment line (`/* ... */` or `// ...`)
                                let (rc, _) = self.eval_algo_tokens(cmt, base_sz, false, span);
                                if !rc.is_empty() {
                                    out.push(AlgorithmicLine {
                                        line_number: None,
                                        indent_level: indent,
                                        vline_levels: vlines.to_vec(),
                                        vline_end_ticks: Vec::new(),
                                        flush_left_header: false,
                                        keyword_prefix: Some(String::from("// ")),
                                        rich_prefix: Vec::new(),
                                        body: Self::empty_table_cell(),
                                        rich_body: rc,
                                        keyword_suffix: None,
                                        comment: None,
                                        rich_comment: Vec::new(),
                                        slash_comment: true,
                                        display_math: None,
                                        extra_vspace_before: core::mem::replace(
                                            &mut st.pending_vspace,
                                            Scaled::ZERO,
                                        ),
                                        labels: Vec::new(),
                                    });
                                }
                            } else {
                                cur_cmt = Some(cmt);
                            }
                            continue;
                        }
                        "KwIn" | "Input" | "KwOut" | "Output" | "KwData" | "KwHData"
                        | "KwResult" => {
                            flush_cur(
                                self,
                                &mut cur_stmt,
                                &mut cur_cmt,
                                &mut cur_force_nl,
                                false,
                                st,
                                out,
                            );
                            i += 1;
                            let arg = Self::read_algo2e_braced_arg(toks, &mut i);
                            let hdr = match cname.as_str() {
                                "KwIn" | "Input" => "Input: ",
                                "KwOut" | "Output" => "Output: ",
                                "KwData" | "KwHData" => "Data: ",
                                _ => "Result: ",
                            };
                            let (mut rb, dm) = self.eval_algo_tokens(arg, base_sz, false, span);
                            // Strip trailing `;` if `;` immediately follows `\KwData{...}\;`
                            self.skip_algo2e_spaces_and_pars(toks, &mut i);
                            if i < toks.len() {
                                if let TokenKind::ControlSeq(ncid) = toks[i].kind {
                                    if matches!(self.interner.resolve(ncid), ";" | "\\") {
                                        i += 1;
                                    }
                                }
                            }
                            while matches!(rb.last(), Some(TitleInline::Space { .. })) {
                                rb.pop();
                            }
                            out.push(AlgorithmicLine {
                                line_number: None,
                                indent_level: indent,
                                vline_levels: vlines.to_vec(),
                                vline_end_ticks: Vec::new(),
                                flush_left_header: indent == 0,
                                keyword_prefix: Some(String::from(hdr)),
                                rich_prefix: Vec::new(),
                                body: Self::empty_table_cell(),
                                rich_body: rb,
                                keyword_suffix: None,
                                comment: None,
                                rich_comment: Vec::new(),
                                slash_comment: true,
                                display_math: dm,
                                extra_vspace_before: core::mem::replace(
                                    &mut st.pending_vspace,
                                    Scaled::ZERO,
                                ),
                                labels: Vec::new(),
                            });
                            continue;
                        }
                        "While" | "For" | "ForEach" | "ForAll" | "ForPar" | "If" | "uIf"
                        | "eIf" | "ElseIf" | "uElseIf" | "Else" | "uElse" | "Switch" | "Case"
                        | "uCase" | "Other" | "Begin" | "Repeat" | "Fn" | "lIf" | "leIf"
                        | "lElseIf" | "lElse" | "lFor" | "lForEach" | "lForAll" | "lWhile"
                        | "lCase" | "lOther" => {
                            flush_cur(
                                self,
                                &mut cur_stmt,
                                &mut cur_cmt,
                                &mut cur_force_nl,
                                false,
                                st,
                                out,
                            );
                            i += 1;
                            if i < toks.len()
                                && matches!(toks[i].kind, TokenKind::Char { ch: '*', .. })
                            {
                                i += 1;
                            }
                            self.parse_algo2e_construct(
                                &cname, toks, &mut i, indent, vlines, st, base_sz, span, out,
                            );
                            continue;
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
            cur_stmt.push(tok);
            i += 1;
        }

        flush_cur(
            self,
            &mut cur_stmt,
            &mut cur_cmt,
            &mut cur_force_nl,
            false,
            st,
            out,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn parse_algo2e_construct(
        &mut self,
        cname: &str,
        toks: &[Token],
        i: &mut usize,
        indent: u8,
        vlines: &[u8],
        st: &mut Algo2eEvalState,
        base_sz: Scaled,
        span: SourceSpan,
        out: &mut Vec<AlgorithmicLine>,
    ) {
        let c1 = Self::read_algo2e_paren_comment(toks, i);
        self.skip_algo2e_spaces_and_pars(toks, i);

        let mut child_vlines = vlines.to_vec();
        if matches!(st.line_mode, Algo2eLineMode::Lined | Algo2eLineMode::Vlined) {
            child_vlines.push(indent);
        }

        let finish_scope = |st: &mut Algo2eEvalState,
                            end_long: &str,
                            prev_len: usize,
                            out: &mut Vec<AlgorithmicLine>| {
            match st.line_mode {
                Algo2eLineMode::Vlined => {
                    // `vlined`: no `end` line; attach horizontal L-tick onto the last child line!
                    if out.len() > prev_len {
                        if let Some(last_child) = out.last_mut() {
                            last_child.vline_end_ticks.push(indent);
                        }
                    }
                }
                Algo2eLineMode::Lined | Algo2eLineMode::NoLine => {
                    if st.end_mode != Algo2eEndMode::NoEnd {
                        let end_kw = if st.end_mode == Algo2eEndMode::LongEnd {
                            end_long
                        } else {
                            "end"
                        };
                        let ln = if st.lines_numbered {
                            st.line_counter += 1;
                            Some(st.line_counter)
                        } else {
                            None
                        };
                        out.push(AlgorithmicLine {
                            line_number: ln,
                            indent_level: indent,
                            vline_levels: vlines.to_vec(),
                            vline_end_ticks: Vec::new(),
                            flush_left_header: false,
                            keyword_prefix: Some(end_kw.to_string()),
                            rich_prefix: Vec::new(),
                            body: Self::empty_table_cell(),
                            rich_body: Vec::new(),
                            keyword_suffix: None,
                            comment: None,
                            rich_comment: Vec::new(),
                            slash_comment: true,
                            display_math: None,
                            extra_vspace_before: Scaled::ZERO,
                            labels: Vec::new(),
                        });
                    }
                }
            }
        };

        match cname {
            "Else" | "uElse" | "Other" | "Begin" => {
                let body = Self::read_algo2e_braced_arg(toks, i);
                let kw = match cname {
                    "Other" => "otherwise",
                    "Begin" => "begin",
                    _ => "else",
                };
                let ln = if st.lines_numbered {
                    st.line_counter += 1;
                    Some(st.line_counter)
                } else {
                    None
                };
                let rc = c1
                    .map(|ct| self.eval_algo_tokens(ct, base_sz, false, span).0)
                    .unwrap_or_default();
                out.push(AlgorithmicLine {
                    line_number: ln,
                    indent_level: indent,
                    vline_levels: vlines.to_vec(),
                    vline_end_ticks: Vec::new(),
                    flush_left_header: false,
                    keyword_prefix: Some(kw.to_string()),
                    rich_prefix: Vec::new(),
                    body: Self::empty_table_cell(),
                    rich_body: Vec::new(),
                    keyword_suffix: None,
                    comment: None,
                    rich_comment: rc,
                    slash_comment: true,
                    display_math: None,
                    extra_vspace_before: core::mem::replace(&mut st.pending_vspace, Scaled::ZERO),
                    labels: Vec::new(),
                });
                let prev_len = out.len();
                self.parse_algo2e_block_tokens(
                    &body,
                    indent.saturating_add(1),
                    &child_vlines,
                    st,
                    base_sz,
                    span,
                    out,
                );
                if cname != "uElse" {
                    let end_long = if cname == "Begin" { "end" } else { "end if" };
                    finish_scope(st, end_long, prev_len, out);
                }
            }
            "lElse" | "lOther" => {
                let body = Self::read_algo2e_braced_arg(toks, i);
                let kw = if cname == "lOther" {
                    "otherwise "
                } else {
                    "else "
                };
                let (mut rb, dm) = self.eval_algo_tokens(body, base_sz, false, span);
                if st.print_semicolon && !rb.is_empty() {
                    Self::push_algo_char(
                        &mut rb,
                        ';',
                        RichStyleKind::Roman,
                        1000,
                        None,
                    );
                }
                let ln = if st.lines_numbered {
                    st.line_counter += 1;
                    Some(st.line_counter)
                } else {
                    None
                };
                out.push(AlgorithmicLine {
                    line_number: ln,
                    indent_level: indent,
                    vline_levels: vlines.to_vec(),
                    vline_end_ticks: Vec::new(),
                    flush_left_header: false,
                    keyword_prefix: Some(kw.to_string()),
                    rich_prefix: Vec::new(),
                    body: Self::empty_table_cell(),
                    rich_body: rb,
                    keyword_suffix: None,
                    comment: None,
                    rich_comment: Vec::new(),
                    slash_comment: true,
                    display_math: dm,
                    extra_vspace_before: core::mem::replace(&mut st.pending_vspace, Scaled::ZERO),
                    labels: Vec::new(),
                });
            }
            "eIf" => {
                let cond = Self::read_algo2e_braced_arg(toks, i);
                let c2 = Self::read_algo2e_paren_comment(toks, i);
                self.skip_algo2e_spaces_and_pars(toks, i);
                let then_b = Self::read_algo2e_braced_arg(toks, i);
                let c3 = Self::read_algo2e_paren_comment(toks, i);
                self.skip_algo2e_spaces_and_pars(toks, i);
                let else_b = Self::read_algo2e_braced_arg(toks, i);

                let (cond_inlines, _) = self.eval_algo_tokens(cond, base_sz, true, span);
                let rc1 = c1
                    .or(c2)
                    .map(|ct| self.eval_algo_tokens(ct, base_sz, false, span).0)
                    .unwrap_or_default();
                let ln1 = if st.lines_numbered {
                    st.line_counter += 1;
                    Some(st.line_counter)
                } else {
                    None
                };
                out.push(AlgorithmicLine {
                    line_number: ln1,
                    indent_level: indent,
                    vline_levels: vlines.to_vec(),
                    vline_end_ticks: Vec::new(),
                    flush_left_header: false,
                    keyword_prefix: Some(String::from("if ")),
                    rich_prefix: Vec::new(),
                    body: Self::empty_table_cell(),
                    rich_body: cond_inlines,
                    keyword_suffix: Some(String::from(" then")),
                    comment: None,
                    rich_comment: rc1,
                    slash_comment: true,
                    display_math: None,
                    extra_vspace_before: core::mem::replace(&mut st.pending_vspace, Scaled::ZERO),
                    labels: Vec::new(),
                });
                self.parse_algo2e_block_tokens(
                    &then_b,
                    indent.saturating_add(1),
                    &child_vlines,
                    st,
                    base_sz,
                    span,
                    out,
                );

                let rc3 = c3
                    .map(|ct| self.eval_algo_tokens(ct, base_sz, false, span).0)
                    .unwrap_or_default();
                let ln_else = if st.lines_numbered {
                    st.line_counter += 1;
                    Some(st.line_counter)
                } else {
                    None
                };
                out.push(AlgorithmicLine {
                    line_number: ln_else,
                    indent_level: indent,
                    vline_levels: vlines.to_vec(),
                    vline_end_ticks: Vec::new(),
                    flush_left_header: false,
                    keyword_prefix: Some(String::from("else")),
                    rich_prefix: Vec::new(),
                    body: Self::empty_table_cell(),
                    rich_body: Vec::new(),
                    keyword_suffix: None,
                    comment: None,
                    rich_comment: rc3,
                    slash_comment: true,
                    display_math: None,
                    extra_vspace_before: Scaled::ZERO,
                    labels: Vec::new(),
                });
                let prev_len = out.len();
                self.parse_algo2e_block_tokens(
                    &else_b,
                    indent.saturating_add(1),
                    &child_vlines,
                    st,
                    base_sz,
                    span,
                    out,
                );
                finish_scope(st, "end if", prev_len, out);
            }
            "Repeat" => {
                // `algorithm2e`: `\Repeat{stop condition}{loop body}` (`\SetKwRepeat{Repeat}{repeat}{until}`)
                let cond = Self::read_algo2e_braced_arg(toks, i);
                let c2 = Self::read_algo2e_paren_comment(toks, i);
                self.skip_algo2e_spaces_and_pars(toks, i);
                let body = Self::read_algo2e_braced_arg(toks, i);

                let rc1 = c1
                    .or(c2)
                    .map(|ct| self.eval_algo_tokens(ct, base_sz, false, span).0)
                    .unwrap_or_default();
                let ln1 = if st.lines_numbered {
                    st.line_counter += 1;
                    Some(st.line_counter)
                } else {
                    None
                };
                out.push(AlgorithmicLine {
                    line_number: ln1,
                    indent_level: indent,
                    vline_levels: vlines.to_vec(),
                    vline_end_ticks: Vec::new(),
                    flush_left_header: false,
                    keyword_prefix: Some(String::from("repeat")),
                    rich_prefix: Vec::new(),
                    body: Self::empty_table_cell(),
                    rich_body: Vec::new(),
                    keyword_suffix: None,
                    comment: None,
                    rich_comment: rc1,
                    slash_comment: true,
                    display_math: None,
                    extra_vspace_before: core::mem::replace(&mut st.pending_vspace, Scaled::ZERO),
                    labels: Vec::new(),
                });
                self.parse_algo2e_block_tokens(
                    &body,
                    indent.saturating_add(1),
                    &child_vlines,
                    st,
                    base_sz,
                    span,
                    out,
                );
                let (mut cond_inlines, _) = self.eval_algo_tokens(cond, base_sz, true, span);
                if st.print_semicolon && !cond_inlines.is_empty() {
                    Self::push_algo_char(
                        &mut cond_inlines,
                        ';',
                        RichStyleKind::Roman,
                        1000,
                        None,
                    );
                }
                let ln_until = if st.lines_numbered {
                    st.line_counter += 1;
                    Some(st.line_counter)
                } else {
                    None
                };
                out.push(AlgorithmicLine {
                    line_number: ln_until,
                    indent_level: indent,
                    vline_levels: vlines.to_vec(),
                    vline_end_ticks: Vec::new(),
                    flush_left_header: false,
                    keyword_prefix: Some(String::from("until ")),
                    rich_prefix: Vec::new(),
                    body: Self::empty_table_cell(),
                    rich_body: cond_inlines,
                    keyword_suffix: None,
                    comment: None,
                    rich_comment: Vec::new(),
                    slash_comment: true,
                    display_math: None,
                    extra_vspace_before: Scaled::ZERO,
                    labels: Vec::new(),
                });
            }
            "lIf" | "leIf" | "lElseIf" | "lFor" | "lForEach" | "lForAll" | "lWhile" | "lCase" => {
                let cond = Self::read_algo2e_braced_arg(toks, i);
                let _ = Self::read_algo2e_paren_comment(toks, i);
                self.skip_algo2e_spaces_and_pars(toks, i);
                let body = Self::read_algo2e_braced_arg(toks, i);
                let else_opt = if cname == "leIf" {
                    let _ = Self::read_algo2e_paren_comment(toks, i);
                    self.skip_algo2e_spaces_and_pars(toks, i);
                    Some(Self::read_algo2e_braced_arg(toks, i))
                } else {
                    None
                };
                let (kw1, kw2) = match cname {
                    "lFor" => ("for ", " do "),
                    "lForEach" => ("foreach ", " do "),
                    "lForAll" => ("forall ", " do "),
                    "lWhile" => ("while ", " do "),
                    "lElseIf" => ("else if ", " then "),
                    "lCase" => ("case ", ": "),
                    _ => ("if ", " then "),
                };
                let (mut rich_body, _) = self.eval_algo_tokens(cond, base_sz, true, span);
                for ch in kw2.chars() {
                    if ch == ' ' {
                        rich_body.push(TitleInline::Space {
                            non_breaking: false,
                        });
                    } else {
                        Self::push_algo_char(
                            &mut rich_body,
                            ch,
                            RichStyleKind::Bold,
                            1000,
                            None,
                        );
                    }
                }
                let (b_inlines, _) = self.eval_algo_tokens(body, base_sz, false, span);
                rich_body.extend(b_inlines);
                if let Some(eb) = else_opt {
                    for ch in " else ".chars() {
                        if ch == ' ' {
                            rich_body.push(TitleInline::Space {
                                non_breaking: false,
                            });
                        } else {
                            Self::push_algo_char(
                                &mut rich_body,
                                ch,
                                RichStyleKind::Bold,
                                1000,
                                None,
                            );
                        }
                    }
                    let (eb_inlines, _) = self.eval_algo_tokens(eb, base_sz, false, span);
                    rich_body.extend(eb_inlines);
                }
                if st.print_semicolon && !rich_body.is_empty() {
                    Self::push_algo_char(
                        &mut rich_body,
                        ';',
                        RichStyleKind::Roman,
                        1000,
                        None,
                    );
                }
                let ln = if st.lines_numbered {
                    st.line_counter += 1;
                    Some(st.line_counter)
                } else {
                    None
                };
                out.push(AlgorithmicLine {
                    line_number: ln,
                    indent_level: indent,
                    vline_levels: vlines.to_vec(),
                    vline_end_ticks: Vec::new(),
                    flush_left_header: false,
                    keyword_prefix: Some(kw1.to_string()),
                    rich_prefix: Vec::new(),
                    body: Self::empty_table_cell(),
                    rich_body,
                    keyword_suffix: None,
                    comment: None,
                    rich_comment: Vec::new(),
                    slash_comment: true,
                    display_math: None,
                    extra_vspace_before: core::mem::replace(&mut st.pending_vspace, Scaled::ZERO),
                    labels: Vec::new(),
                });
            }
            _ => {
                let cond = Self::read_algo2e_braced_arg(toks, i);
                let c2 = Self::read_algo2e_paren_comment(toks, i);
                self.skip_algo2e_spaces_and_pars(toks, i);
                let body = Self::read_algo2e_braced_arg(toks, i);

                let (kw1, kw2, end_long, unterminated) = match cname {
                    "For" => ("for ", " do", "end for", false),
                    "ForPar" => ("for ", " do in parallel", "end for", false),
                    "ForEach" => ("foreach ", " do", "end foreach", false),
                    "ForAll" => ("forall ", " do", "end forall", false),
                    "While" => ("while ", " do", "end while", false),
                    "ElseIf" => ("else if ", " then", "end if", false),
                    "uElseIf" => ("else if ", " then", "end if", true),
                    "Switch" => ("switch ", " do", "end switch", false),
                    "Case" => ("case ", ":", "end case", false),
                    "uCase" => ("case ", ":", "end case", true),
                    "Fn" => ("Function ", "", "end", false),
                    "uIf" => ("if ", " then", "end if", true),
                    _ => ("if ", " then", "end if", false),
                };

                // In `algorithm2e`, `\uIf` does NOT take a line number when followed by `\Else`?
                // Wait: in `1903.01893` (check `pdf20p7-07.png` line 8 vs line 9: notice `\If{datapoint was dropped}`
                // right after `equation*` — wait: in `algorithm2e`, every block header is numbered when `linesnumbered`!).
                let ln = if st.lines_numbered {
                    st.line_counter += 1;
                    Some(st.line_counter)
                } else {
                    None
                };
                let italic_cond = cname != "Fn";
                let (cond_inlines, _) = self.eval_algo_tokens(cond, base_sz, italic_cond, span);
                let rc = c1
                    .or(c2)
                    .map(|ct| self.eval_algo_tokens(ct, base_sz, false, span).0)
                    .unwrap_or_default();
                out.push(AlgorithmicLine {
                    line_number: ln,
                    indent_level: indent,
                    vline_levels: vlines.to_vec(),
                    vline_end_ticks: Vec::new(),
                    flush_left_header: false,
                    keyword_prefix: Some(kw1.to_string()),
                    rich_prefix: Vec::new(),
                    body: Self::empty_table_cell(),
                    rich_body: cond_inlines,
                    keyword_suffix: (!kw2.is_empty()).then(|| kw2.to_string()),
                    comment: None,
                    rich_comment: rc,
                    slash_comment: true,
                    display_math: None,
                    extra_vspace_before: core::mem::replace(&mut st.pending_vspace, Scaled::ZERO),
                    labels: Vec::new(),
                });
                let prev_len = out.len();
                self.parse_algo2e_block_tokens(
                    &body,
                    indent.saturating_add(1),
                    &child_vlines,
                    st,
                    base_sz,
                    span,
                    out,
                );
                if !unterminated {
                    finish_scope(st, end_long, prev_len, out);
                }
            }
        }
    }

    // =========================================================================
    // 6. Upgraded `algorithmic` / `algpseudocode` Parser (`parse_algorithmic_block`)
    // =========================================================================

    pub(in crate::vm) fn parse_algorithmic_block(
        &mut self,
        numbered: bool,
        span: SourceSpan,
    ) -> (Vec<AlgorithmicLine>, AlgoBlockMeta) {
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

        let base_sz = self.eqtb.font().size_sp;

        // Resolve customizable `\algorithmicindent` (e.g. `\algrenewcommand\algorithmicindent{1.0em}`)
        let indent_step_sp = self
            .eval_macro_plain_if_defined("algorithmicindent")
            .and_then(|s| {
                let g = self.parse_glue_from_str(s.trim());
                (g.width.sp() > 0).then_some(g.width)
            });

        // Resolve live `\algorithmicrequire` and `\algorithmicensure` macros (or `\algrenewtext`)
        let req_custom = self
            .lookup_alg_custom_text("require")
            .map(String::from)
            .or_else(|| {
                self.eval_macro_plain_if_defined("algorithmicrequire")
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
            })
            .unwrap_or_else(|| String::from("Require:"));
        let ens_custom = self
            .lookup_alg_custom_text("ensure")
            .map(String::from)
            .or_else(|| {
                self.eval_macro_plain_if_defined("algorithmicensure")
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
            })
            .unwrap_or_else(|| String::from("Ensure:"));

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
                    | "BState"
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
                    | "Loop"
                    | "LOOP"
                    | "EndLoop"
                    | "ENDLOOP"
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
            )
        };

        // Note: In `algpseudocode.sty` / `algorithmic.sty`, `\Return` is an INLINE macro (`\State \Return $x$`
        // or standalone `\RETURN $x$`). Only treat `\Return` / `\RETURN` as starting a new statement when NOT
        // already on an empty `\State` line!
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
                if matches!(name.as_str(), "Return" | "RETURN") {
                    let prev_is_empty_state = stmts.last().is_some_and(|(prev_cmd, prev_toks)| {
                        matches!(prev_cmd.as_str(), "State" | "STATE")
                            && prev_toks.iter().all(|t| {
                                matches!(
                                    t.kind,
                                    TokenKind::Char {
                                        cat: CatCode::Space,
                                        ..
                                    }
                                )
                            })
                    });
                    if prev_is_empty_state {
                        if let Some((prev_cmd, prev_toks)) = stmts.last_mut() {
                            *prev_cmd = name;
                            prev_toks.clear();
                        }
                    } else {
                        stmts.push((name, Vec::new()));
                    }
                    i += 1;
                    continue;
                }
            }
            if let Some((_, cur_toks)) = stmts.last_mut() {
                cur_toks.push(tok);
            }
            i += 1;
        }

        let mut out = Vec::with_capacity(stmts.len());
        let mut indent = 0u8;
        let mut line_counter = 0u32;
        let pg = self.eqtb.count(CountReg::PAGE_NO).max(1);
        let mut block_destinations = Vec::new();

        for (cmd, stmt_toks) in stmts {
            let cmd_lower = cmd.to_ascii_lowercase();

            // Strip `\Comment{...}` / `\COMMENT{...}` and `\label{...}` from `stmt_toks`
            let mut main_toks = Vec::with_capacity(stmt_toks.len());
            let mut comment_toks: Option<Vec<Token>> = None;
            let mut line_labels: Vec<String> = Vec::new();
            let mut t_idx = 0usize;
            while t_idx < stmt_toks.len() {
                let tk = stmt_toks[t_idx];
                if let TokenKind::ControlSeq(cid) = tk.kind {
                    let cn = self.interner.resolve(cid);
                    if cn == "Comment" || cn == "COMMENT" || cn == "tcp" || cn == "tcc" {
                        // Optional `[...]` before `{comment}`
                        let mut c_start = t_idx + 1;
                        let _ = Self::read_algo2e_bracket_opt(&stmt_toks, &mut c_start);
                        let (c_grp, rest) = Self::extract_braced_group(&stmt_toks[c_start..]);
                        comment_toks = Some(c_grp);
                        main_toks.extend(rest);
                        break;
                    } else if cn == "label" {
                        let (l_grp, rest) = Self::extract_braced_group(&stmt_toks[t_idx + 1..]);
                        let lk = self.tokens_to_plain_text(&l_grp).trim().to_string();
                        if !lk.is_empty() {
                            line_labels.push(lk);
                        }
                        let tail = rest;
                        t_idx = stmt_toks.len();
                        main_toks.extend(tail);
                        continue;
                    } else if cn == "par" {
                        t_idx += 1;
                        continue;
                    }
                }
                main_toks.push(tk);
                t_idx += 1;
            }

            // Dedent before closing / middle block keywords
            let is_closing_end = matches!(
                cmd_lower.as_str(),
                "endif" | "endfor" | "endwhile" | "endloop" | "endfunction" | "endprocedure"
            );
            if is_closing_end || matches!(cmd_lower.as_str(), "elsif" | "else" | "until") {
                indent = indent.saturating_sub(1);
            }

            // Check `[noend]` / `\algtext*{EndIf}` suppression!
            if is_closing_end && self.is_alg_end_suppressed(&cmd_lower) {
                continue;
            }

            let cur_indent = if cmd == "BState" { 0 } else { indent };
            let is_flush_header = matches!(
                cmd_lower.as_str(),
                "require" | "input" | "ensure" | "output"
            );
            let unnumbered = is_flush_header || cmd_lower == "statex";
            let line_number = if numbered && !unnumbered {
                line_counter += 1;
                Some(line_counter)
            } else {
                None
            };

            for lk in &line_labels {
                let ref_val = line_number
                    .map(|n| n.to_string())
                    .unwrap_or_else(|| self.last_ref_value.clone());
                self.labels.insert(lk.clone(), ref_val);
                self.label_kinds.insert(lk.clone(), String::from("line"));
                self.label_pages.insert(lk.clone(), pg);
                block_destinations.push(format!("label:{lk}"));
            }

            let custom_txt = self.lookup_alg_custom_text(&cmd_lower).map(String::from);

            let textbf_id = self.interner.intern("textbf");
            let combine_cond_and_rest =
                |cond: Vec<Token>, rest: Vec<Token>, suffix: &'static str| -> (Vec<Token>, Option<&'static str>) {
                    let has_rest = rest.iter().any(|t| {
                        !matches!(
                            t.kind,
                            TokenKind::Char {
                                cat: CatCode::Space,
                                ..
                            }
                        )
                    });
                    if !has_rest {
                        (cond, Some(suffix))
                    } else {
                        let sp = SourceSpan::default();
                        let mut c = cond;
                        c.push(Token::new(
                            TokenKind::Char {
                                ch: ' ',
                                cat: CatCode::Space,
                            },
                            sp,
                        ));
                        c.push(Token::new(TokenKind::ControlSeq(textbf_id), sp));
                        c.push(Token::new(
                            TokenKind::Char {
                                ch: '{',
                                cat: CatCode::BeginGroup,
                            },
                            sp,
                        ));
                        c.extend(Self::str_to_other_tokens(suffix.trim(), sp));
                        c.push(Token::new(
                            TokenKind::Char {
                                ch: '}',
                                cat: CatCode::EndGroup,
                            },
                            sp,
                        ));
                        c.push(Token::new(
                            TokenKind::Char {
                                ch: ' ',
                                cat: CatCode::Space,
                            },
                            sp,
                        ));
                        c.extend(rest);
                        (c, None)
                    }
                };

            let (kw_prefix, body_tokens, kw_suffix, indent_after): (
                Option<String>,
                Vec<Token>,
                Option<&str>,
                bool,
            ) = match cmd_lower.as_str() {
                "require" => (Some(format!("{req_custom} ")), main_toks, None, false),
                "input" => (Some(String::from("Input: ")), main_toks, None, false),
                "ensure" => (Some(format!("{ens_custom} ")), main_toks, None, false),
                "output" => (Some(String::from("Output: ")), main_toks, None, false),
                "state" | "bstate" | "statex" => (None, main_toks, None, false),
                "return" => {
                    let kw = custom_txt.unwrap_or_else(|| String::from("return"));
                    let pref = if main_toks.iter().all(|t| {
                        matches!(
                            t.kind,
                            TokenKind::Char {
                                cat: CatCode::Space,
                                ..
                            }
                        )
                    }) {
                        kw
                    } else {
                        format!("{kw} ")
                    };
                    (Some(pref), main_toks, None, false)
                }
                "if" => {
                    // Optional `[comment]` before `{cond}` in `algorithmic.sty` (`\IF[cmt]{cond}`)
                    let mut m_idx = 0usize;
                    if let Some(opt_c) = Self::read_algo2e_bracket_opt(&main_toks, &mut m_idx) {
                        if comment_toks.is_none() {
                            comment_toks = Some(opt_c);
                        }
                    }
                    let (cond, rest) = Self::extract_braced_group(&main_toks[m_idx..]);
                    let (c, suf) = combine_cond_and_rest(cond, rest, " then");
                    (Some(String::from("if ")), c, suf, true)
                }
                "elsif" => {
                    let mut m_idx = 0usize;
                    if let Some(opt_c) = Self::read_algo2e_bracket_opt(&main_toks, &mut m_idx) {
                        if comment_toks.is_none() {
                            comment_toks = Some(opt_c);
                        }
                    }
                    let (cond, rest) = Self::extract_braced_group(&main_toks[m_idx..]);
                    let (c, suf) = combine_cond_and_rest(cond, rest, " then");
                    (Some(String::from("else if ")), c, suf, true)
                }
                "else" => (Some(String::from("else")), main_toks, None, true),
                "endif" => (
                    Some(custom_txt.unwrap_or_else(|| String::from("end if"))),
                    Vec::new(),
                    None,
                    false,
                ),
                "for" => {
                    let mut m_idx = 0usize;
                    if let Some(opt_c) = Self::read_algo2e_bracket_opt(&main_toks, &mut m_idx) {
                        if comment_toks.is_none() {
                            comment_toks = Some(opt_c);
                        }
                    }
                    let (cond, rest) = Self::extract_braced_group(&main_toks[m_idx..]);
                    let (c, suf) = combine_cond_and_rest(cond, rest, " do");
                    (Some(String::from("for ")), c, suf, true)
                }
                "forall" => {
                    let mut m_idx = 0usize;
                    if let Some(opt_c) = Self::read_algo2e_bracket_opt(&main_toks, &mut m_idx) {
                        if comment_toks.is_none() {
                            comment_toks = Some(opt_c);
                        }
                    }
                    let (cond, rest) = Self::extract_braced_group(&main_toks[m_idx..]);
                    let (c, suf) = combine_cond_and_rest(cond, rest, " do");
                    (Some(String::from("for all ")), c, suf, true)
                }
                "endfor" => (
                    Some(custom_txt.unwrap_or_else(|| String::from("end for"))),
                    Vec::new(),
                    None,
                    false,
                ),
                "while" => {
                    let mut m_idx = 0usize;
                    if let Some(opt_c) = Self::read_algo2e_bracket_opt(&main_toks, &mut m_idx) {
                        if comment_toks.is_none() {
                            comment_toks = Some(opt_c);
                        }
                    }
                    let (cond, rest) = Self::extract_braced_group(&main_toks[m_idx..]);
                    let (c, suf) = combine_cond_and_rest(cond, rest, " do");
                    (Some(String::from("while ")), c, suf, true)
                }
                "endwhile" => (
                    Some(custom_txt.unwrap_or_else(|| String::from("end while"))),
                    Vec::new(),
                    None,
                    false,
                ),
                "loop" => (Some(String::from("loop")), main_toks, None, true),
                "endloop" => (
                    Some(custom_txt.unwrap_or_else(|| String::from("end loop"))),
                    Vec::new(),
                    None,
                    false,
                ),
                "repeat" => (Some(String::from("repeat")), main_toks, None, true),
                "until" => {
                    let (cond, rest) = Self::extract_braced_group(&main_toks);
                    let mut c = cond;
                    c.extend(rest);
                    (Some(String::from("until ")), c, None, false)
                }
                "function" | "procedure" => {
                    let (fn_name, after_fn) = Self::extract_braced_group(&main_toks);
                    let (fn_args, _) = Self::extract_braced_group(&after_fn);
                    let sp = SourceSpan::default();
                    let mut combined = fn_name;
                    let has_args = fn_args.iter().any(|t| {
                        !matches!(
                            t.kind,
                            TokenKind::Char {
                                cat: CatCode::Space,
                                ..
                            }
                        )
                    });
                    if has_args {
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
                    }
                    let kw = if cmd_lower.starts_with('p') {
                        "procedure "
                    } else {
                        "function "
                    };
                    (Some(String::from(kw)), combined, None, true)
                }
                "endfunction" => (
                    Some(custom_txt.unwrap_or_else(|| String::from("end function"))),
                    Vec::new(),
                    None,
                    false,
                ),
                "endprocedure" => (
                    Some(custom_txt.unwrap_or_else(|| String::from("end procedure"))),
                    Vec::new(),
                    None,
                    false,
                ),
                _ => (None, main_toks, None, false),
            };

            let (rich_body, display_math) = if body_tokens.is_empty() {
                (Vec::new(), None)
            } else {
                self.eval_algo_tokens(body_tokens, base_sz, false, span)
            };
            let rich_comment = comment_toks
                .map(|ct| self.eval_algo_tokens(ct, base_sz, false, span).0)
                .unwrap_or_default();

            out.push(AlgorithmicLine {
                line_number,
                indent_level: cur_indent,
                vline_levels: Vec::new(),
                vline_end_ticks: Vec::new(),
                flush_left_header: is_flush_header,
                keyword_prefix: kw_prefix,
                rich_prefix: Vec::new(),
                body: Self::empty_table_cell(),
                rich_body,
                keyword_suffix: kw_suffix.map(String::from),
                comment: None,
                rich_comment,
                slash_comment: false,
                display_math,
                extra_vspace_before: Scaled::ZERO,
                labels: line_labels,
            });

            if indent_after {
                indent = indent.saturating_add(1);
            }
        }

        let meta = AlgoBlockMeta {
            is_algo2e: false,
            style: Algo2eStyle::Plain,
            caption_prefix: None,
            caption_body: Vec::new(),
            indent_step_sp,
            destinations: block_destinations,
        };
        (out, meta)
    }
}
