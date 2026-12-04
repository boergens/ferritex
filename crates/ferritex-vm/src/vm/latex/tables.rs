//! `tabular`/`array`/`\halign` bodies and cells.

use crate::vm::*;

impl<'a> TexVm<'a> {
    pub(in crate::vm) fn parse_deluxetable(&mut self, col_spec: &str, target_env: &str) -> (Vec<ColAlign>, Vec<TableRow>) {
        let mut col_aligns = Vec::new();
        for ch in col_spec.chars() {
            match ch {
                'l' | 'p' => col_aligns.push(ColAlign::Left),
                'c' => col_aligns.push(ColAlign::Center),
                'r' | 'd' => col_aligns.push(ColAlign::Right),
                _ => {}
            }
        }
        if col_aligns.is_empty() {
            col_aligns.push(ColAlign::Left);
        }

        let mut header_tokens: Vec<Token> = Vec::new();
        let mut data_tokens: Vec<Token> = Vec::new();
        let mut in_data = false;

        while let Some(tok) = self.next_raw_token() {
            if let TokenKind::ControlSeq(id) = tok.kind {
                let cname = self.interner.resolve(id).to_string();
                match cname.as_str() {
                    "end" => {
                        let sub = self.read_braced_or_word_text();
                        if sub.trim() == target_env
                            || matches!(sub.trim(), "deluxetable" | "deluxetable*")
                        {
                            break;
                        }
                        if in_data {
                            data_tokens.push(tok);
                            data_tokens.push(Token::new(
                                TokenKind::Char {
                                    ch: '{',
                                    cat: CatCode::BeginGroup,
                                },
                                tok.span,
                            ));
                            data_tokens.extend(Self::str_to_tokens(sub.trim(), tok.span));
                            data_tokens.push(Token::new(
                                TokenKind::Char {
                                    ch: '}',
                                    cat: CatCode::EndGroup,
                                },
                                tok.span,
                            ));
                        }
                        continue;
                    }
                    "tablecaption" if !in_data => {
                        let cap_toks = self.read_macro_arg();
                        let n = self.eqtb.count(CountReg::TABLE_NO) + 1;
                        self.eqtb.set_count(CountReg::TABLE_NO, n, true);
                        self.last_ref_value = n.to_string();
                        self.last_ref_kind = String::from("Table");
                        let mut ci = 0usize;
                        while ci < cap_toks.len() {
                            if let TokenKind::ControlSeq(lid) = cap_toks[ci].kind {
                                if self.interner.resolve(lid) == "label" {
                                    ci += 1;
                                    while ci < cap_toks.len()
                                        && matches!(
                                            cap_toks[ci].kind,
                                            TokenKind::Char {
                                                cat: CatCode::Space,
                                                ..
                                            }
                                        )
                                    {
                                        ci += 1;
                                    }
                                    if ci < cap_toks.len()
                                        && self.is_begin_group_token(&cap_toks[ci])
                                    {
                                        ci += 1;
                                        let start = ci;
                                        let mut d = 1i32;
                                        while ci < cap_toks.len() && d > 0 {
                                            if self.is_begin_group_token(&cap_toks[ci]) {
                                                d += 1;
                                            } else if self.is_end_group_token(&cap_toks[ci]) {
                                                d -= 1;
                                            }
                                            ci += 1;
                                        }
                                        let key = self
                                            .tokens_to_plain_text(
                                                &cap_toks[start..ci.saturating_sub(1)],
                                            )
                                            .trim()
                                            .to_string();
                                        if !key.is_empty() {
                                            let pg = self.eqtb.count(CountReg::PAGE_NO).max(1);
                                            self.labels.insert(key.clone(), n.to_string());
                                            self.label_kinds.insert(key.clone(), String::from("Table"));
                                            self.label_pages.insert(key, pg);
                                        }
                                        continue;
                                    }
                                }
                            }
                            ci += 1;
                        }
                        continue;
                    }
                    "tablehead" if !in_data => {
                        header_tokens = self.read_macro_arg();
                        continue;
                    }
                    "tabletypesize" | "tablewidth" | "tablenum" | "tablecolumns" if !in_data => {
                        let _ = self.read_macro_arg();
                        continue;
                    }
                    "startdata" => {
                        in_data = true;
                        continue;
                    }
                    "enddata" => {
                        in_data = false;
                        continue;
                    }
                    "cutinhead" | "sidehead" if in_data => {
                        let txt = self.read_macro_arg();
                        data_tokens.extend(self.tokenize_tex_snippet(
                            &format!("\\\\ \\multicolumn{{{}}}{{c}}{{\\textbf{{", col_aligns.len()),
                            tok.span,
                        ));
                        data_tokens.extend(txt);
                        data_tokens.extend(self.tokenize_tex_snippet("}} \\\\ ", tok.span));
                        continue;
                    }
                    _ => {}
                }
            }
            if in_data {
                data_tokens.push(tok);
            }
        }

        let mut rows = vec![TableRow::Rule {
            thickness: Scaled::from_pt_f64(0.8),
        }];
        if !header_tokens.is_empty() {
            let hdr_rows = self.parse_alignment_rows(&header_tokens, None);
            rows.extend(hdr_rows);
            rows.push(TableRow::Rule {
                thickness: Scaled::from_pt_f64(0.45),
            });
        }
        let body_rows = self.parse_alignment_rows(&data_tokens, None);
        rows.extend(body_rows);
        rows.push(TableRow::Rule {
            thickness: Scaled::from_pt_f64(0.8),
        });
        (col_aligns, rows)
    }

    /// Parses Plain TeX `\halign{<preamble>\cr <rows>\cr}` into `ColAlign`s and `TableRow`s!
    pub(in crate::vm) fn parse_halign_body(&mut self) -> (Vec<ColAlign>, Vec<TableRow>) {
        let body_tokens = self.read_general_box_group();
        let mut cursor = 0usize;

        // 1. Parse preamble up to first `\cr` or `\crcr`
        let mut col_templates: Vec<(Vec<Token>, Vec<Token>, ColAlign)> = Vec::new();
        let mut pre_u = Vec::new();
        let mut post_v = Vec::new();
        let mut seen_sharp = false;

        while cursor < body_tokens.len() {
            let tok = body_tokens[cursor];
            cursor += 1;
            if let TokenKind::ControlSeq(id) = tok.kind {
                if id == self.cr_cs || id == self.crcr_cs || self.interner.resolve(id) == "cr" || self.interner.resolve(id) == "crcr" {
                    break;
                }
            }
            match tok.kind {
                TokenKind::Char {
                    cat: CatCode::AlignTab,
                    ..
                } => {
                    let align = infer_template_align(&pre_u, &post_v, self.interner);
                    col_templates.push((
                        core::mem::take(&mut pre_u),
                        core::mem::take(&mut post_v),
                        align,
                    ));
                    seen_sharp = false;
                }
                TokenKind::Char {
                    cat: CatCode::Param,
                    ..
                } => {
                    seen_sharp = true;
                }
                _ => {
                    if !seen_sharp {
                        pre_u.push(tok);
                    } else {
                        post_v.push(tok);
                    }
                }
            }
        }
        let align = infer_template_align(&pre_u, &post_v, self.interner);
        col_templates.push((pre_u, post_v, align));

        let col_aligns: Vec<ColAlign> = col_templates.iter().map(|t| t.2).collect();
        let rows = self.parse_alignment_rows(&body_tokens[cursor..], Some(&col_templates));
        (col_aligns, rows)
    }

    pub(in crate::vm) fn current_arraystretch_permille(&self) -> i32 {
        self.interner
            .lookup("arraystretch")
            .and_then(|id| match self.eqtb.cs(id) {
                CsBinding::Macro(mid) => self
                    .tokens_to_plain_text(&self.macros.get(mid).body)
                    .trim()
                    .parse::<f64>()
                    .ok(),
                _ => None,
            })
            .map(|v| (v * 1000.0).round() as i32)
            .unwrap_or(1000)
            .clamp(250, 5000)
    }

    pub(in crate::vm) fn begin_alignment_table_env(
        &mut self,
        env: &str,
        span: SourceSpan,
    ) -> StomachCommand {
        if matches!(env, "deluxetable" | "deluxetable*") {
            let col_spec = self.read_braced_or_word_text();
            let _ = self.try_read_bracket_tokens();
            let (col_aligns, rows) = self.parse_deluxetable(&col_spec, env);
            let spec = TableSpec::from_aligns(&col_aligns, self.current_arraystretch_permille());
            let (safe_offset, line) = self.current_safe_main_cursor();
            return StomachCommand::AlignmentTable {
                spec,
                col_aligns,
                rows,
                centered: true,
                span,
                safe_offset,
                line,
            };
        }

        let mut target_width: Option<TableTargetWidth> = None;
        if matches!(env, "tabularx" | "tabulary") {
            let w_toks = self.read_macro_arg();
            let w_exp = self.expand_token_vec(w_toks);
            let w_s = self.tokens_to_serialized_tex(&w_exp);
            let tw = self.eval_dimen_expr(&w_s);
            if tw > Scaled::ZERO {
                target_width = Some(TableTargetWidth::TabularX(tw));
            }
        } else if env == "tabular*" {
            let w_toks = self.read_macro_arg();
            let w_exp = self.expand_token_vec(w_toks);
            let w_s = self.tokens_to_serialized_tex(&w_exp);
            let tw = self.eval_dimen_expr(&w_s);
            if tw > Scaled::ZERO {
                target_width = Some(TableTargetWidth::TabularStar(tw));
            }
        } else if matches!(env, "tabu" | "longtabu" | "longtabu*") {
            if self.try_consume_keyword("to") {
                let tw = self.read_stream_dimen();
                if tw > Scaled::ZERO {
                    target_width = Some(TableTargetWidth::TabularX(tw));
                }
            } else if self.try_consume_keyword("spread") {
                let _ = self.read_stream_dimen();
                self.approximate(span, format!("{env}: spread ignored"));
            }
        }

        let is_longtable = matches!(env, "longtable" | "longtable*" | "longtabu" | "longtabu*");
        let pos_opt = self
            .try_read_bracket_tokens()
            .map(|t| self.tokens_to_plain_text(&t));
        let mut valign = TableVAlign::Center;
        let mut centered = is_longtable;
        if let Some(ref p) = pos_opt {
            if is_longtable {
                if p.contains('l') || p.contains('r') {
                    centered = false;
                }
            } else if p.contains('t') {
                valign = TableVAlign::Top;
            } else if p.contains('b') {
                valign = TableVAlign::Bottom;
            }
        }

        let col_toks = self.read_macro_arg();
        let col_exp = self.expand_zero_arg_macros(&col_toks);
        let col_spec = self.tokens_to_serialized_tex(&col_exp);
        let (spec, col_aligns, rows) =
            self.parse_latex_tabular_full(&col_spec, env, target_width, valign);
        let (safe_offset, line) = self.current_safe_main_cursor();
        StomachCommand::AlignmentTable {
            spec,
            col_aligns,
            rows,
            centered,
            span,
            safe_offset,
            line,
        }
    }

    pub(in crate::vm) fn prim_multi_row(&mut self, span: SourceSpan) {
        // `\multirow[vpos]{nrows}[bigstruts]{width}[vmove]{text}`
        let vpos = match self
            .try_read_bracket_tokens()
            .map(|t| self.tokens_to_plain_text(&t))
        {
            Some(s) if s.contains('t') => TableVAlign::Top,
            Some(s) if s.contains('b') => TableVAlign::Bottom,
            _ => TableVAlign::Center,
        };
        let nrows_toks = self.read_macro_arg();
        let nrows_exp = self.expand_token_vec(nrows_toks);
        let nrows_s = self.tokens_to_plain_text(&nrows_exp);
        let nrows_f = nrows_s.trim().parse::<f64>().unwrap_or(1.0);
        let nrows = if nrows_f < 0.0 {
            (nrows_f.round() as i32).min(-1)
        } else {
            (nrows_f.round() as i32).max(1)
        };
        let _bigstruts = self.try_read_bracket_tokens();
        let w_toks = self.read_macro_arg();
        let w_exp = self.expand_token_vec(w_toks);
        let w_s = self.tokens_to_serialized_tex(&w_exp);
        let width = match w_s.trim() {
            "*" | "" => MultiRowWidth::Natural,
            "=" => MultiRowWidth::ColSpec,
            other => {
                let d = self.eval_dimen_expr(other);
                if d > Scaled::ZERO {
                    MultiRowWidth::Fixed(d)
                } else {
                    MultiRowWidth::Natural
                }
            }
        };
        let vmove = self
            .try_read_bracket_tokens()
            .map(|t| {
                let exp = self.expand_token_vec(t);
                let s = self.tokens_to_serialized_tex(&exp);
                self.eval_dimen_expr(&s)
            })
            .unwrap_or(Scaled::ZERO);
        let body = self.read_macro_arg();
        if self.table_cell_depth > 0 {
            self.pending_cell_multirow = Some(MultiRowSpec {
                nrows,
                vpos,
                width,
                vmove,
            });
            self.push_tokens(body);
        } else {
            self.approximate(span, "\\multirow: outside an alignment, set as text");
            self.push_tokens(body);
        }
    }

    pub(in crate::vm) fn prim_diag_box(
        &mut self,
        name: &str,
        span: SourceSpan,
    ) -> Option<StomachCommand> {
        // `\backslashbox[width][trim]{left}{right}`, `\slashbox[width][trim]{left}{right}`,
        // `\diagbox[key=val]{left}{right}`
        let mut backslash = name != "slashbox";
        let mut opt_width: Option<Scaled> = None;
        if let Some(b1) = self.try_read_bracket_tokens() {
            let b1_exp = self.expand_token_vec(b1);
            let s1 = self.tokens_to_serialized_tex(&b1_exp);
            if s1.contains('=') {
                for part in s1.split(',') {
                    if let Some((k, v)) = part.split_once('=') {
                        let kt = k.trim();
                        let vt = v.trim();
                        if kt == "width" {
                            let d = self.eval_dimen_expr(vt);
                            if d > Scaled::ZERO {
                                opt_width = Some(d);
                            }
                        } else if kt == "dir" && matches!(vt, "NE" | "SW") {
                            backslash = false;
                        } else if kt == "dir" && matches!(vt, "NW" | "SE") {
                            backslash = true;
                        }
                    }
                }
            } else if !s1.trim().is_empty() {
                let d = self.eval_dimen_expr(s1.trim());
                if d > Scaled::ZERO {
                    opt_width = Some(d);
                }
            }
            // `slashbox.sty` allows a second `[trim]` optional bracket (`[c]`, `[l]`, `[r]`, `[lr]`).
            let _ = self.try_read_bracket_tokens();
        }
        let a = self.read_macro_arg();
        let b = self.read_macro_arg();
        if self.table_cell_depth > 0 {
            let left_cell = self.eval_table_cell(a);
            let right_cell = self.eval_table_cell(b);
            self.pending_cell_diagbox = Some((backslash, opt_width, left_cell, right_cell));
            return None;
        }
        let mut out = a;
        out.extend(Self::str_to_other_tokens(
            if backslash { " \\ " } else { " / " },
            span,
        ));
        out.extend(b);
        self.push_tokens(out);
        None
    }

    pub(in crate::vm) fn strip_extracolsep_arg(raw: &str) -> (bool, String) {
        if !raw.contains("\\extracolsep") {
            return (false, raw.to_string());
        }
        let mut out = String::with_capacity(raw.len());
        let mut rest = raw;
        while let Some(pos) = rest.find("\\extracolsep") {
            out.push_str(&rest[..pos]);
            let after = rest[pos + "\\extracolsep".len()..].trim_start();
            if let Some(inside) = after.strip_prefix('{') {
                let mut d = 1i32;
                let mut end_idx = inside.len();
                for (i, c) in inside.char_indices() {
                    if c == '{' {
                        d += 1;
                    } else if c == '}' {
                        d -= 1;
                        if d == 0 {
                            end_idx = i + 1;
                            break;
                        }
                    }
                }
                rest = &inside[end_idx..];
            } else {
                rest = after;
            }
        }
        out.push_str(rest);
        (true, out)
    }

    pub(in crate::vm) fn parse_latex_tabular_full(
        &mut self,
        col_spec: &str,
        target_env: &str,
        target_width: Option<TableTargetWidth>,
        valign: TableVAlign,
    ) -> (TableSpec, Vec<ColAlign>, Vec<TableRow>) {
        let custom_expanded = self.expand_custom_columntypes(col_spec);
        let expanded_spec = Self::expand_repeat_col_spec(&custom_expanded);
        let mut spec_approx: Vec<&'static str> = Vec::new();
        let mut cols: Vec<ColSpec> = Vec::new();
        let mut boundaries: Vec<ColBoundarySpec> = Vec::new();
        let mut cur_boundary = ColBoundarySpec::default();
        let mut seen_at_in_boundary = false;
        let mut col_aligns = Vec::new();
        let mut col_templates: Vec<(Vec<Token>, Vec<Token>, ColAlign)> = Vec::new();
        let mut has_template_tokens = false;
        let mut pending_pre: Vec<Token> = Vec::new();
        let mut pending_align_hint: Option<(ColAlign, bool)> = None;
        let mut pending_x_weight: Option<u16> = None;
        let is_tabulary = target_env.trim() == "tabulary";
        let span = SourceSpan::default();
        let mut chars = expanded_spec.chars().peekable();
        let read_braced_str =
            |chars: &mut core::iter::Peekable<core::str::Chars<'_>>| -> Option<String> {
                while matches!(chars.peek(), Some(' ' | '\t')) {
                    chars.next();
                }
                if !matches!(chars.peek(), Some('{')) {
                    return None;
                }
                chars.next();
                let mut s = String::new();
                let mut d = 1i32;
                while let Some(c2) = chars.next() {
                    if c2 == '{' {
                        d += 1;
                        s.push(c2);
                    } else if c2 == '}' {
                        d -= 1;
                        if d == 0 {
                            break;
                        }
                        s.push(c2);
                    } else {
                        s.push(c2);
                    }
                }
                Some(s)
            };
        while let Some(ch) = chars.next() {
            match ch {
                '>' => {
                    if let Some(s) = read_braced_str(&mut chars) {
                        if s.contains("\\centering") || s.contains("\\Centering") {
                            pending_align_hint = Some((ColAlign::Center, false));
                        } else if s.contains("\\raggedright")
                            || s.contains("\\RaggedRight")
                            || s.contains("\\flushleft")
                        {
                            pending_align_hint = Some((ColAlign::Left, false));
                        } else if s.contains("\\raggedleft")
                            || s.contains("\\RaggedLeft")
                            || s.contains("\\flushright")
                        {
                            pending_align_hint = Some((ColAlign::Right, false));
                        }
                        if let Some(hpos) = s.find("\\hsize") {
                            let after_eq = s[hpos + 6..].trim_start();
                            if let Some(rhs) = after_eq.strip_prefix('=') {
                                let num_s: String = rhs
                                    .trim_start()
                                    .chars()
                                    .take_while(|c| c.is_ascii_digit() || *c == '.')
                                    .collect();
                                if let Ok(f) = num_s.parse::<f64>() {
                                    if f > 0.0 {
                                        pending_x_weight =
                                            Some((f * 1000.0).round().clamp(100.0, 10000.0) as u16);
                                    }
                                }
                            }
                        }
                        let toks = self.tokenize_tex_snippet(&s, span);
                        if !toks.is_empty() {
                            has_template_tokens = true;
                            pending_pre.extend(toks);
                        }
                    }
                }
                '<' => {
                    if let Some(s) = read_braced_str(&mut chars) {
                        let toks = self.tokenize_tex_snippet(&s, span);
                        if !toks.is_empty() {
                            has_template_tokens = true;
                            if let Some(last) = col_templates.last_mut() {
                                last.1.extend(toks);
                            }
                        }
                    }
                }
                'p' | 'm' | 'b' => {
                    let w_str = read_braced_str(&mut chars).unwrap_or_default();
                    let parsed_w = self
                        .eval_dimen_expr(&w_str)
                        .max(Scaled::from_pt_int(6));
                    let col_valign = match ch {
                        'p' => TableVAlign::Top,
                        'm' => TableVAlign::Center,
                        _ => TableVAlign::Bottom,
                    };
                    let (align, justify) =
                        pending_align_hint.take().unwrap_or((ColAlign::Left, true));
                    let _ = pending_x_weight.take();
                    boundaries.push(core::mem::take(&mut cur_boundary));
                    seen_at_in_boundary = false;
                    cols.push(ColSpec {
                        align,
                        kind: ColKind::Paragraph {
                            width: parsed_w,
                            valign: col_valign,
                            justify,
                        },
                    });
                    col_aligns.push(align);
                    col_templates.push((core::mem::take(&mut pending_pre), Vec::new(), align));
                }
                'X' | 'L' | 'C' | 'R' | 'J' => {
                    let default_hint = match ch {
                        'L' => (ColAlign::Left, false),
                        'C' => (ColAlign::Center, false),
                        'R' => (ColAlign::Right, false),
                        _ => (ColAlign::Left, true),
                    };
                    let (align, justify) = pending_align_hint.take().unwrap_or(default_hint);
                    let weight_permille = pending_x_weight.take().unwrap_or(1000);
                    boundaries.push(core::mem::take(&mut cur_boundary));
                    seen_at_in_boundary = false;
                    cols.push(ColSpec {
                        align,
                        kind: ColKind::StretchX {
                            valign: TableVAlign::Top,
                            justify,
                            weight_permille,
                            proportional_natural: is_tabulary && ch != 'X',
                        },
                    });
                    col_aligns.push(align);
                    col_templates.push((core::mem::take(&mut pending_pre), Vec::new(), align));
                }
                'l' | 'c' | 'r' => {
                    let base_align = match ch {
                        'c' => ColAlign::Center,
                        'r' => ColAlign::Right,
                        _ => ColAlign::Left,
                    };
                    let align = pending_align_hint
                        .take()
                        .map(|(a, _)| a)
                        .unwrap_or(base_align);
                    let _ = pending_x_weight.take();
                    boundaries.push(core::mem::take(&mut cur_boundary));
                    seen_at_in_boundary = false;
                    cols.push(ColSpec {
                        align,
                        kind: ColKind::Auto,
                    });
                    col_aligns.push(align);
                    col_templates.push((core::mem::take(&mut pending_pre), Vec::new(), align));
                }
                '@' | '!' => {
                    if let Some(arg) = read_braced_str(&mut chars) {
                        let (has_extra, clean_arg) = Self::strip_extracolsep_arg(&arg);
                        if has_extra {
                            cur_boundary.extracolsep_stretch = true;
                        }
                        if ch == '@' {
                            if cur_boundary.vrules_before == 0 && cur_boundary.sep_cell.is_none() {
                                cur_boundary.suppress_left_pad = true;
                            }
                            cur_boundary.suppress_right_pad = true;
                            seen_at_in_boundary = true;
                        }
                        if !clean_arg.trim().is_empty() {
                            let sep = self.eval_tex_snippet_to_cell(&clean_arg);
                            if !sep.segments.is_empty() {
                                if let Some(ref mut existing) = cur_boundary.sep_cell {
                                    existing.segments.extend(sep.segments);
                                } else {
                                    cur_boundary.sep_cell = Some(sep);
                                }
                            }
                        }
                    }
                }
                'w' | 'W' | 'D' | 'S' => {
                    while matches!(chars.peek(), Some(' ' | '\t')) {
                        chars.next();
                    }
                    let mut fixed_w_opt: Option<(ColAlign, Scaled)> = None;
                    if ch == 'S' && chars.peek() == Some(&'[') {
                        chars.next();
                        let mut bd = 1i32;
                        for c2 in chars.by_ref() {
                            if c2 == '[' {
                                bd += 1;
                            } else if c2 == ']' {
                                bd -= 1;
                                if bd == 0 {
                                    break;
                                }
                            }
                        }
                    } else if matches!(ch, 'w' | 'W') {
                        // array.sty: `w{align}{width}` or `w{width}`
                        let g1 = read_braced_str(&mut chars).unwrap_or_default();
                        let g2 = read_braced_str(&mut chars);
                        if let Some(w_str) = g2 {
                            let al = match g1.trim() {
                                "l" => ColAlign::Left,
                                "r" => ColAlign::Right,
                                _ => ColAlign::Center,
                            };
                            let w = self.eval_dimen_expr(&w_str);
                            if w > Scaled::ZERO {
                                fixed_w_opt = Some((al, w));
                            }
                        } else {
                            let w = self.eval_dimen_expr(&g1);
                            if w > Scaled::ZERO {
                                fixed_w_opt = Some((ColAlign::Center, w));
                            }
                        }
                    } else {
                        let _ = read_braced_str(&mut chars);
                    }
                    if ch == 'D' {
                        let _ = read_braced_str(&mut chars);
                        let _ = read_braced_str(&mut chars);
                    }
                    let _ = pending_align_hint.take();
                    let _ = pending_x_weight.take();
                    boundaries.push(core::mem::take(&mut cur_boundary));
                    seen_at_in_boundary = false;
                    if ch == 'S' {
                        cols.push(ColSpec {
                            align: ColAlign::Right,
                            kind: ColKind::Auto,
                        });
                        col_aligns.push(ColAlign::Right);
                        col_templates.push((
                            core::mem::take(&mut pending_pre),
                            Vec::new(),
                            ColAlign::Right,
                        ));
                    } else if let Some((al, w)) = fixed_w_opt {
                        cols.push(ColSpec {
                            align: al,
                            kind: ColKind::Paragraph {
                                width: w,
                                valign: TableVAlign::Top,
                                justify: false,
                            },
                        });
                        col_aligns.push(al);
                        col_templates.push((core::mem::take(&mut pending_pre), Vec::new(), al));
                    } else {
                        cols.push(ColSpec {
                            align: ColAlign::Center,
                            kind: ColKind::Auto,
                        });
                        col_aligns.push(ColAlign::Center);
                        col_templates.push((
                            core::mem::take(&mut pending_pre),
                            Vec::new(),
                            ColAlign::Center,
                        ));
                        spec_approx.push("tabular: w/W/D column width/decimal alignment approximated");
                    }
                }
                '|' => {
                    if !seen_at_in_boundary {
                        cur_boundary.vrules_before = cur_boundary.vrules_before.saturating_add(1);
                    } else {
                        cur_boundary.vrules_after = cur_boundary.vrules_after.saturating_add(1);
                        cur_boundary.suppress_right_pad = false;
                    }
                }
                '{' => {
                    let mut d = 1i32;
                    while let Some(c2) = chars.next() {
                        if c2 == '{' {
                            d += 1;
                        } else if c2 == '}' {
                            d -= 1;
                            if d == 0 {
                                break;
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        if cols.is_empty() {
            boundaries.push(ColBoundarySpec::default());
            cols.push(ColSpec::default());
            col_aligns.push(ColAlign::Left);
            col_templates.push((Vec::new(), Vec::new(), ColAlign::Left));
        }
        boundaries.push(cur_boundary);

        let is_table_env = |name: &str| {
            let t = name.trim();
            t == target_env
                || matches!(
                    t,
                    "tabular"
                        | "tabular*"
                        | "tabularx"
                        | "tabulary"
                        | "longtable"
                        | "oldtabular"
                        | "tabu"
                        | "longtabu"
                )
        };

        let mut body_tokens = Vec::new();
        let mut env_depth = 1i32;
        while let Some(tok) = self.next_raw_token() {
            if let TokenKind::ControlSeq(id) = tok.kind {
                let name = self.interner.resolve(id).to_string();
                if name == "begin" {
                    let sub = self.read_braced_or_word_text();
                    if is_table_env(&sub) {
                        env_depth += 1;
                    }
                    body_tokens.push(tok);
                    body_tokens.push(Token::new(
                        TokenKind::Char {
                            ch: '{',
                            cat: CatCode::BeginGroup,
                        },
                        tok.span,
                    ));
                    body_tokens.extend(Self::str_to_tokens(sub.trim(), tok.span));
                    body_tokens.push(Token::new(
                        TokenKind::Char {
                            ch: '}',
                            cat: CatCode::EndGroup,
                        },
                        tok.span,
                    ));
                    continue;
                } else if name == "end" {
                    let sub = self.read_braced_or_word_text();
                    if is_table_env(&sub) {
                        env_depth -= 1;
                        if env_depth == 0 {
                            break;
                        }
                    }
                    body_tokens.push(tok);
                    body_tokens.push(Token::new(
                        TokenKind::Char {
                            ch: '{',
                            cat: CatCode::BeginGroup,
                        },
                        tok.span,
                    ));
                    body_tokens.extend(Self::str_to_tokens(sub.trim(), tok.span));
                    body_tokens.push(Token::new(
                        TokenKind::Char {
                            ch: '}',
                            cat: CatCode::EndGroup,
                        },
                        tok.span,
                    ));
                    continue;
                }
            }
            body_tokens.push(tok);
        }
        spec_approx.sort_unstable();
        spec_approx.dedup();
        let body_span = body_tokens.first().map(|t| t.span).unwrap_or_default();
        for what in spec_approx {
            self.approximate(body_span, what);
        }
        let is_longtable = matches!(
            target_env.trim(),
            "longtable" | "longtable*" | "longtabu" | "longtabu*"
        );
        let lt_table_num = if is_longtable && !target_env.trim().ends_with('*') {
            let n = self.eqtb.count(CountReg::TABLE_NO) + 1;
            self.eqtb.set_count(CountReg::TABLE_NO, n, true);
            let s = self.format_counter_with_section("table", n);
            self.last_ref_value = s.clone();
            self.last_ref_kind = String::from("Table");
            Some(s)
        } else {
            None
        };
        let rows = self.parse_alignment_rows_ext(
            &body_tokens,
            if has_template_tokens {
                Some(&col_templates)
            } else {
                None
            },
            is_longtable,
            lt_table_num.as_deref(),
        );
        let table_spec = TableSpec {
            cols,
            boundaries,
            target_width,
            valign,
            arraystretch_permille: self.current_arraystretch_permille(),
            is_halign: false,
        };
        (table_spec, col_aligns, rows)
    }

    #[allow(dead_code)]
    pub(in crate::vm) fn parse_latex_tabular(
        &mut self,
        col_spec: &str,
        target_env: &str,
    ) -> (Vec<ColAlign>, Vec<TableRow>) {
        let (_, col_aligns, rows) =
            self.parse_latex_tabular_full(col_spec, target_env, None, TableVAlign::Center);
        (col_aligns, rows)
    }

    pub(in crate::vm) fn parse_alignment_rows(
        &mut self,
        tokens: &[Token],
        templates: Option<&[(Vec<Token>, Vec<Token>, ColAlign)]>,
    ) -> Vec<TableRow> {
        self.parse_alignment_rows_ext(tokens, templates, false, None)
    }

    pub(in crate::vm) fn parse_cmidrule_trim(&mut self, raw: &str, default_kern: Scaled) -> (Scaled, Scaled) {
        let mut trim_l = Scaled::ZERO;
        let mut trim_r = Scaled::ZERO;
        let mut chars = raw.chars().peekable();
        while let Some(ch) = chars.next() {
            if matches!(ch, 'l' | 'r') {
                while matches!(chars.peek(), Some(' ' | '\t')) {
                    chars.next();
                }
                let custom = if chars.peek() == Some(&'{') {
                    chars.next();
                    let mut s = String::new();
                    let mut d = 1i32;
                    for c2 in chars.by_ref() {
                        if c2 == '{' {
                            d += 1;
                            s.push(c2);
                        } else if c2 == '}' {
                            d -= 1;
                            if d == 0 {
                                break;
                            }
                            s.push(c2);
                        } else {
                            s.push(c2);
                        }
                    }
                    Some(self.eval_dimen_expr(&s))
                } else {
                    None
                };
                let k = custom.unwrap_or(default_kern);
                if ch == 'l' {
                    trim_l = k;
                } else {
                    trim_r = k;
                }
            }
        }
        (trim_l, trim_r)
    }

    pub(in crate::vm) fn parse_multicolumn_spec(
        &mut self,
        raw: &str,
    ) -> (Option<ColAlign>, TableCellMeta) {
        let custom_expanded = self.expand_custom_columntypes(raw);
        let expanded = Self::expand_repeat_col_spec(&custom_expanded);
        let mut meta = TableCellMeta {
            is_multicolumn: true,
            ..TableCellMeta::default()
        };
        let mut align_override = None;
        let mut seen_col = false;
        let mut pending_align_hint: Option<(ColAlign, bool)> = None;
        let mut chars = expanded.chars().peekable();
        let read_braced_str =
            |chars: &mut core::iter::Peekable<core::str::Chars<'_>>| -> Option<String> {
                while matches!(chars.peek(), Some(' ' | '\t')) {
                    chars.next();
                }
                if chars.peek() != Some(&'{') {
                    return None;
                }
                chars.next();
                let mut s = String::new();
                let mut d = 1i32;
                for c2 in chars.by_ref() {
                    if c2 == '{' {
                        d += 1;
                        s.push(c2);
                    } else if c2 == '}' {
                        d -= 1;
                        if d == 0 {
                            break;
                        }
                        s.push(c2);
                    } else {
                        s.push(c2);
                    }
                }
                Some(s)
            };

        while let Some(ch) = chars.next() {
            match ch {
                '|' => {
                    if !seen_col {
                        meta.mc_vrules_left = meta.mc_vrules_left.saturating_add(1);
                    } else {
                        meta.mc_vrules_right = meta.mc_vrules_right.saturating_add(1);
                    }
                }
                '@' => {
                    let arg = read_braced_str(&mut chars).unwrap_or_default();
                    if arg.trim().is_empty() {
                        if !seen_col {
                            meta.mc_suppress_left_pad = true;
                        } else {
                            meta.mc_suppress_right_pad = true;
                        }
                    }
                }
                '!' | '<' => {
                    let _ = read_braced_str(&mut chars);
                }
                '>' => {
                    if let Some(s) = read_braced_str(&mut chars) {
                        if s.contains("\\centering") || s.contains("\\Centering") {
                            pending_align_hint = Some((ColAlign::Center, false));
                        } else if s.contains("\\raggedright")
                            || s.contains("\\RaggedRight")
                            || s.contains("\\flushleft")
                        {
                            pending_align_hint = Some((ColAlign::Left, false));
                        } else if s.contains("\\raggedleft")
                            || s.contains("\\RaggedLeft")
                            || s.contains("\\flushright")
                        {
                            pending_align_hint = Some((ColAlign::Right, false));
                        }
                    }
                }
                'p' | 'm' | 'b' => {
                    let w_str = read_braced_str(&mut chars).unwrap_or_default();
                    let w = self.eval_dimen_expr(&w_str);
                    let va = match ch {
                        'p' => TableVAlign::Top,
                        'm' => TableVAlign::Center,
                        _ => TableVAlign::Bottom,
                    };
                    let (al, just) =
                        pending_align_hint.take().unwrap_or((ColAlign::Left, true));
                    align_override = Some(al);
                    if w > Scaled::ZERO {
                        meta.mc_par_spec = Some((w, va, just));
                    }
                    seen_col = true;
                }
                'l' | 'X' | 'L' | 'J' => {
                    align_override = Some(
                        pending_align_hint
                            .take()
                            .map(|(a, _)| a)
                            .unwrap_or(ColAlign::Left),
                    );
                    seen_col = true;
                }
                'c' | 'C' => {
                    align_override = Some(ColAlign::Center);
                    seen_col = true;
                }
                'r' | 'R' | 'S' => {
                    align_override = Some(ColAlign::Right);
                    seen_col = true;
                }
                '{' => {
                    let mut d = 1i32;
                    for c2 in chars.by_ref() {
                        if c2 == '{' {
                            d += 1;
                        } else if c2 == '}' {
                            d -= 1;
                            if d == 0 {
                                break;
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        (align_override, meta)
    }

    pub(in crate::vm) fn parse_alignment_rows_ext(
        &mut self,
        tokens: &[Token],
        templates: Option<&[(Vec<Token>, Vec<Token>, ColAlign)]>,
        is_longtable: bool,
        lt_table_num: Option<&str>,
    ) -> Vec<TableRow> {
        let mut rows: Vec<TableRow> = Vec::new();
        let mut cur_cells: Vec<Vec<Token>> = vec![Vec::new()];
        let mut i = 0usize;
        let mut fallback_table_num: Option<String> = lt_table_num.map(String::from);

        let flush_cells =
            |vm: &mut Self,
             cells: &mut Vec<Vec<Token>>,
             rows: &mut Vec<TableRow>,
             templates: Option<&[(Vec<Token>, Vec<Token>, ColAlign)]>,
             explicit_cr: bool| {
                let single_cell = cells.len() == 1;
                let all_blank = cells.iter().all(|c| {
                    c.iter().all(|t| match t.kind {
                        TokenKind::Char {
                            cat: CatCode::Space,
                            ..
                        } => true,
                        TokenKind::ControlSeq(id) if single_cell => {
                            vm.interner.resolve(id) == "par"
                        }
                        _ => false,
                    })
                });
                if all_blank {
                    cells.clear();
                    cells.push(Vec::new());
                    if explicit_cr {
                        rows.push(TableRow::Cells(vec![TableCell {
                            segments: Vec::new(),
                            col_span: 1,
                            align_override: None,
                        }]));
                    }
                    return;
                }
                let mut built = Vec::with_capacity(cells.len());
                for (c_idx, raw_cell) in cells.drain(..).enumerate() {
                    let mut wrapped = Vec::new();
                    let mut omitted = false;
                    let mut clean_cell = raw_cell;
                    if let Some(first_non_sp) = clean_cell.iter().position(|t| {
                        !matches!(
                            t.kind,
                            TokenKind::Char {
                                cat: CatCode::Space,
                                ..
                            }
                        )
                    }) {
                        if let TokenKind::ControlSeq(id) = clean_cell[first_non_sp].kind {
                            let cname = vm.interner.resolve(id);
                            if cname == "omit" {
                                omitted = true;
                                clean_cell.remove(first_non_sp);
                            } else if cname == "multicolumn" {
                                // `\multicolumn` begins with `\omit`, bypassing column templates.
                                omitted = true;
                            }
                        }
                    }

                    if !omitted {
                        if let Some(tmpls) = templates {
                            let t_entry = tmpls
                                .get(c_idx)
                                .or_else(|| tmpls.last())
                                .cloned()
                                .unwrap_or_else(|| (Vec::new(), Vec::new(), ColAlign::Left));
                            wrapped.extend(t_entry.0);
                            wrapped.extend(clean_cell);
                            wrapped.extend(t_entry.1);
                        } else {
                            wrapped = clean_cell;
                        }
                    } else {
                        wrapped = clean_cell;
                    }

                    built.push(vm.eval_table_cell(wrapped));
                }
                rows.push(TableRow::Cells(built));
                cells.push(Vec::new());
            };

        let mut brace_depth = 0i32;
        let mut inner_env_depth = 0i32;

        while i < tokens.len() {
            let tok = tokens[i];
            i += 1;
            match tok.kind {
                TokenKind::Char {
                    cat: CatCode::BeginGroup,
                    ..
                } => {
                    brace_depth += 1;
                    cur_cells.last_mut().unwrap().push(tok);
                }
                TokenKind::Char {
                    cat: CatCode::EndGroup,
                    ..
                } => {
                    brace_depth = (brace_depth - 1).max(0);
                    cur_cells.last_mut().unwrap().push(tok);
                }
                TokenKind::Char {
                    cat: CatCode::AlignTab,
                    ..
                } if brace_depth == 0 && inner_env_depth == 0 => {
                    cur_cells.push(Vec::new());
                }
                TokenKind::ControlSeq(id) => {
                    let name = self.interner.resolve(id).to_string();
                    if name == "begin" {
                        inner_env_depth += 1;
                        cur_cells.last_mut().unwrap().push(tok);
                        continue;
                    } else if name == "end" {
                        inner_env_depth = (inner_env_depth - 1).max(0);
                        cur_cells.last_mut().unwrap().push(tok);
                        continue;
                    }
                    if brace_depth > 0 || inner_env_depth > 0 {
                        cur_cells.last_mut().unwrap().push(tok);
                        continue;
                    }
                    match name.as_str() {
                        "\\" | "cr" | "crcr" | "tabularnewline" => {
                            flush_cells(
                                self,
                                &mut cur_cells,
                                &mut rows,
                                templates,
                                name != "crcr",
                            );
                            while i < tokens.len()
                                && matches!(
                                    tokens[i].kind,
                                    TokenKind::Char {
                                        cat: CatCode::Space,
                                        ..
                                    }
                                )
                            {
                                i += 1;
                            }
                            if i < tokens.len()
                                && matches!(tokens[i].kind, TokenKind::Char { ch: '*', .. })
                            {
                                i += 1;
                            }
                            while i < tokens.len()
                                && matches!(
                                    tokens[i].kind,
                                    TokenKind::Char {
                                        cat: CatCode::Space,
                                        ..
                                    }
                                )
                            {
                                i += 1;
                            }
                            // Apply optional `[<dimen>]` row depth spacing after `\\`
                            if i < tokens.len()
                                && matches!(tokens[i].kind, TokenKind::Char { ch: '[', .. })
                            {
                                i += 1;
                                let mut dim_toks = Vec::new();
                                while i < tokens.len() {
                                    let t2 = tokens[i];
                                    i += 1;
                                    if matches!(t2.kind, TokenKind::Char { ch: ']', .. }) {
                                        break;
                                    }
                                    dim_toks.push(t2);
                                }
                                let exp = self.expand_token_vec(dim_toks);
                                let extra =
                                    self.eval_dimen_expr(&self.tokens_to_serialized_tex(&exp));
                                if extra > Scaled::ZERO {
                                    if let Some(TableRow::Cells(last_cells)) = rows.last_mut() {
                                        if let Some(last_cell) = last_cells.last_mut() {
                                            last_cell.segments.push(TableCellSegment::VSkip(extra));
                                        }
                                    }
                                } else if extra < Scaled::ZERO {
                                    rows.push(TableRow::BooktabsRule {
                                        thickness: Scaled::ZERO,
                                        above_sep: extra,
                                        below_sep: Scaled::ZERO,
                                    });
                                }
                            }
                        }
                        "hline" | "toprule" | "midrule" | "bottomrule" | "hdashline"
                        | "svhline" | "botrule" | "colrule" | "topline" | "midline"
                        | "bottomline" | "firsthline" | "lasthline" => {
                            flush_cells(self, &mut cur_cells, &mut rows, templates, false);
                            let mut custom_thick: Option<Scaled> = None;
                            if matches!(name.as_str(), "toprule" | "midrule" | "bottomrule") {
                                while i < tokens.len()
                                    && matches!(
                                        tokens[i].kind,
                                        TokenKind::Char {
                                            cat: CatCode::Space,
                                            ..
                                        }
                                    )
                                {
                                    i += 1;
                                }
                                if i < tokens.len()
                                    && matches!(tokens[i].kind, TokenKind::Char { ch: '[', .. })
                                {
                                    i += 1;
                                    let mut wt = Vec::new();
                                    while i < tokens.len() {
                                        let t2 = tokens[i];
                                        i += 1;
                                        if matches!(t2.kind, TokenKind::Char { ch: ']', .. }) {
                                            break;
                                        }
                                        wt.push(t2);
                                    }
                                    let exp = self.expand_token_vec(wt);
                                    let parsed =
                                        self.eval_dimen_expr(&self.tokens_to_serialized_tex(&exp));
                                    if parsed > Scaled::ZERO {
                                        custom_thick = Some(parsed);
                                    }
                                }
                            }
                            let fk = self.eqtb.font();
                            let em = self.fonts.em_quad(fk);
                            let ex = self.fonts.ex_height(fk);
                            let heavy_w =
                                Scaled::from_sp(((em.sp() as i64 * 8 + 50) / 100) as i32)
                                    .max(Scaled::from_pt_f64(0.4));
                            let light_w =
                                Scaled::from_sp(((em.sp() as i64 * 5 + 50) / 100) as i32)
                                    .max(Scaled::from_pt_f64(0.3));
                            let above_sep =
                                Scaled::from_sp(((ex.sp() as i64 * 40 + 50) / 100) as i32);
                            let below_sep =
                                Scaled::from_sp(((ex.sp() as i64 * 65 + 50) / 100) as i32);
                            match name.as_str() {
                                "toprule" | "topline" => {
                                    rows.push(TableRow::BooktabsRule {
                                        thickness: custom_thick.unwrap_or(heavy_w),
                                        above_sep: Scaled::ZERO,
                                        below_sep,
                                    });
                                }
                                "midrule" | "midline" | "colrule" => {
                                    rows.push(TableRow::BooktabsRule {
                                        thickness: custom_thick.unwrap_or(light_w),
                                        above_sep,
                                        below_sep,
                                    });
                                }
                                "bottomrule" | "bottomline" | "botrule" => {
                                    rows.push(TableRow::BooktabsRule {
                                        thickness: custom_thick.unwrap_or(heavy_w),
                                        above_sep,
                                        below_sep: Scaled::ZERO,
                                    });
                                }
                                _ => {
                                    let array_rw = self
                                        .eqtb
                                        .dimen(DimenReg::LATEX_ARRAYRULEWIDTH)
                                        .max(Scaled::from_pt_f64(0.2));
                                    rows.push(TableRow::Rule {
                                        thickness: custom_thick.unwrap_or(array_rw),
                                    });
                                }
                            }
                        }
                        "cline" | "cmidrule" | "specialrule" | "addlinespace" | "Xhline"
                        | "@xhline" | "heavyrule" | "hlineB" | "clineB" | "Xcline"
                        | "cdashline" => {
                            flush_cells(self, &mut cur_cells, &mut rows, templates, false);
                            let take_delim = |tokens: &[Token],
                                              i: &mut usize,
                                              open: char,
                                              close: char|
                             -> Option<Vec<Token>> {
                                while *i < tokens.len()
                                    && matches!(
                                        tokens[*i].kind,
                                        TokenKind::Char {
                                            cat: CatCode::Space,
                                            ..
                                        }
                                    )
                                {
                                    *i += 1;
                                }
                                if *i < tokens.len()
                                    && matches!(tokens[*i].kind, TokenKind::Char { ch, .. } if ch == open)
                                {
                                    *i += 1;
                                    let mut inner = Vec::new();
                                    let mut depth = 1i32;
                                    while *i < tokens.len() {
                                        let t2 = tokens[*i];
                                        *i += 1;
                                        if open != close
                                            && matches!(t2.kind, TokenKind::Char { ch, .. } if ch == open)
                                        {
                                            depth += 1;
                                            inner.push(t2);
                                        } else if matches!(t2.kind, TokenKind::Char { ch, .. } if ch == close)
                                        {
                                            depth -= 1;
                                            if depth == 0 {
                                                break;
                                            }
                                            inner.push(t2);
                                        } else {
                                            inner.push(t2);
                                        }
                                    }
                                    return Some(inner);
                                }
                                None
                            };
                            let mut opt_brack = take_delim(tokens, &mut i, '[', ']');
                            let opt_paren = take_delim(tokens, &mut i, '(', ')');
                            if opt_brack.is_none() {
                                opt_brack = take_delim(tokens, &mut i, '[', ']');
                            }
                            let take_brace = |vm: &Self, tokens: &[Token], i: &mut usize| -> Vec<Token> {
                                while *i < tokens.len()
                                    && matches!(
                                        tokens[*i].kind,
                                        TokenKind::Char {
                                            cat: CatCode::Space,
                                            ..
                                        }
                                    )
                                {
                                    *i += 1;
                                }
                                let mut inner = Vec::new();
                                if *i < tokens.len() && vm.is_begin_group_token(&tokens[*i]) {
                                    *i += 1;
                                    let mut d = 1i32;
                                    while *i < tokens.len() && d > 0 {
                                        let nt = tokens[*i];
                                        *i += 1;
                                        if vm.is_begin_group_token(&nt) {
                                            d += 1;
                                            inner.push(nt);
                                        } else if vm.is_end_group_token(&nt) {
                                            d -= 1;
                                            if d > 0 {
                                                inner.push(nt);
                                            }
                                        } else {
                                            inner.push(nt);
                                        }
                                    }
                                }
                                inner
                            };
                            if name == "addlinespace" {
                                let add_w = match opt_brack {
                                    Some(bt) => {
                                        let exp = self.expand_token_vec(bt);
                                        self.eval_dimen_expr(&self.tokens_to_serialized_tex(&exp))
                                    }
                                    None => {
                                        Scaled::from_sp(self.fonts.em_quad(self.eqtb.font()).sp() / 2)
                                    }
                                };
                                if add_w > Scaled::ZERO {
                                    if let Some(TableRow::Cells(last_cells)) = rows.last_mut() {
                                        if let Some(last_cell) = last_cells.last_mut() {
                                            last_cell.segments.push(TableCellSegment::VSkip(add_w));
                                        }
                                    }
                                } else if add_w < Scaled::ZERO {
                                    self.approximate(tok.span, "\\addlinespace: space dropped");
                                }
                            } else if matches!(
                                name.as_str(),
                                "Xhline" | "@xhline" | "heavyrule" | "hlineB" | "specialrule"
                            ) {
                                let b1 = take_brace(self, tokens, &mut i);
                                let e1 = self.expand_token_vec(b1);
                                let s1 = self.tokens_to_serialized_tex(&e1);
                                let array_rw = self
                                    .eqtb
                                    .dimen(DimenReg::LATEX_ARRAYRULEWIDTH)
                                    .max(Scaled::from_pt_f64(0.2));
                                let thick = if name == "hlineB" {
                                    let mult =
                                        s1.trim().parse::<f64>().unwrap_or(2.0).clamp(0.25, 20.0);
                                    Scaled::from_sp(((array_rw.sp() as f64) * mult).round() as i32)
                                } else {
                                    let parsed = self.eval_dimen_expr(&s1);
                                    if parsed > Scaled::ZERO {
                                        parsed
                                    } else {
                                        Scaled::from_pt_f64(0.8)
                                    }
                                };
                                if name == "specialrule" {
                                    let b2 = take_brace(self, tokens, &mut i);
                                    let b3 = take_brace(self, tokens, &mut i);
                                    let e2 = self.expand_token_vec(b2);
                                    let e3 = self.expand_token_vec(b3);
                                    let above = self
                                        .eval_dimen_expr(&self.tokens_to_serialized_tex(&e2))
                                        .max(Scaled::ZERO);
                                    let below = self
                                        .eval_dimen_expr(&self.tokens_to_serialized_tex(&e3))
                                        .max(Scaled::ZERO);
                                    rows.push(TableRow::BooktabsRule {
                                        thickness: thick,
                                        above_sep: above,
                                        below_sep: below,
                                    });
                                } else {
                                    rows.push(TableRow::Rule { thickness: thick });
                                }
                            } else {
                                let range_toks = take_brace(self, tokens, &mut i);
                                let range_exp = self.expand_token_vec(range_toks);
                                let range_str = self.tokens_to_plain_text(&range_exp);
                                let extra_arg = if name == "clineB" || name == "Xcline" {
                                    let b2 = take_brace(self, tokens, &mut i);
                                    let e2 = self.expand_token_vec(b2);
                                    Some(self.tokens_to_serialized_tex(&e2))
                                } else {
                                    None
                                };
                                let fk = self.eqtb.font();
                                let em = self.fonts.em_quad(fk);
                                let ex = self.fonts.ex_height(fk);
                                let array_rw = self
                                    .eqtb
                                    .dimen(DimenReg::LATEX_ARRAYRULEWIDTH)
                                    .max(Scaled::from_pt_f64(0.2));
                                let is_cmid = name == "cmidrule";
                                let opt_wd = opt_brack.and_then(|bt| {
                                    let exp = self.expand_token_vec(bt);
                                    let d =
                                        self.eval_dimen_expr(&self.tokens_to_serialized_tex(&exp));
                                    if d > Scaled::ZERO { Some(d) } else { None }
                                });
                                let thick = if is_cmid {
                                    opt_wd.unwrap_or_else(|| {
                                        Scaled::from_sp(((em.sp() as i64 * 3 + 50) / 100) as i32)
                                            .max(Scaled::from_pt_f64(0.25))
                                    })
                                } else if name == "clineB" {
                                    let mult = extra_arg
                                        .as_deref()
                                        .and_then(|s| s.trim().parse::<f64>().ok())
                                        .unwrap_or(2.0)
                                        .clamp(0.25, 20.0);
                                    Scaled::from_sp(((array_rw.sp() as f64) * mult).round() as i32)
                                } else if name == "Xcline" {
                                    extra_arg
                                        .as_deref()
                                        .map(|s| self.eval_dimen_expr(s))
                                        .filter(|&d| d > Scaled::ZERO)
                                        .unwrap_or(array_rw)
                                } else {
                                    array_rw
                                };
                                let (trim_left, trim_right) = if is_cmid {
                                    if let Some(pt) = opt_paren {
                                        let exp = self.expand_token_vec(pt);
                                        let ts = self.tokens_to_serialized_tex(&exp);
                                        self.parse_cmidrule_trim(
                                            &ts,
                                            Scaled::from_sp(em.sp() / 2),
                                        )
                                    } else {
                                        (Scaled::ZERO, Scaled::ZERO)
                                    }
                                } else {
                                    (Scaled::ZERO, Scaled::ZERO)
                                };
                                let (above_sep, below_sep) = if is_cmid {
                                    (
                                        Scaled::from_sp(((ex.sp() as i64 * 40 + 50) / 100) as i32),
                                        Scaled::from_sp(((ex.sp() as i64 * 65 + 50) / 100) as i32),
                                    )
                                } else {
                                    (Scaled::ZERO, Scaled::ZERO)
                                };
                                let mut parsed_rules = Vec::new();
                                for part in range_str.split(',') {
                                    let p = part.trim();
                                    if p.is_empty() {
                                        continue;
                                    }
                                    let (s_col, e_col) = if let Some((a, b)) = p.split_once('-') {
                                        let sc = a
                                            .trim()
                                            .parse::<usize>()
                                            .unwrap_or(1)
                                            .saturating_sub(1);
                                        let ec = b
                                            .trim()
                                            .parse::<usize>()
                                            .unwrap_or(sc + 1)
                                            .saturating_sub(1)
                                            .max(sc);
                                        (sc, ec)
                                    } else {
                                        let sc = p.parse::<usize>().unwrap_or(1).saturating_sub(1);
                                        (sc, sc)
                                    };
                                    parsed_rules.push(PartialRule {
                                        start_col: s_col,
                                        end_col: e_col,
                                        thickness: thick,
                                        trim_left,
                                        trim_right,
                                    });
                                }
                                if !parsed_rules.is_empty() {
                                    if let Some(TableRow::PartialRules {
                                        rules,
                                        above_sep: ex_abv,
                                        below_sep: ex_bel,
                                        closed: false,
                                    }) = rows.last_mut()
                                    {
                                        *ex_abv = (*ex_abv).max(above_sep);
                                        *ex_bel = (*ex_bel).max(below_sep);
                                        rules.extend(parsed_rules);
                                    } else {
                                        rows.push(TableRow::PartialRules {
                                            rules: parsed_rules,
                                            above_sep,
                                            below_sep,
                                            closed: false,
                                        });
                                    }
                                }
                            }
                        }
                        "morecmidrules" => {
                            flush_cells(self, &mut cur_cells, &mut rows, templates, false);
                            if let Some(TableRow::PartialRules { closed, .. }) = rows.last_mut() {
                                *closed = true;
                            }
                        }
                        "kill" => {
                            cur_cells.clear();
                            cur_cells.push(Vec::new());
                        }
                        "endfirsthead" => {
                            flush_cells(self, &mut cur_cells, &mut rows, templates, false);
                            rows.push(TableRow::SectionMark(LongtableSection::FirstHead));
                        }
                        "endhead" => {
                            flush_cells(self, &mut cur_cells, &mut rows, templates, false);
                            rows.push(TableRow::SectionMark(LongtableSection::Head));
                        }
                        "endfoot" => {
                            flush_cells(self, &mut cur_cells, &mut rows, templates, false);
                            rows.push(TableRow::SectionMark(LongtableSection::Foot));
                        }
                        "endlastfoot" => {
                            flush_cells(self, &mut cur_cells, &mut rows, templates, false);
                            rows.push(TableRow::SectionMark(LongtableSection::LastFoot));
                        }
                        "caption" if is_longtable || cur_cells.len() == 1 => {
                            flush_cells(self, &mut cur_cells, &mut rows, templates, false);
                            while i < tokens.len()
                                && matches!(
                                    tokens[i].kind,
                                    TokenKind::Char {
                                        cat: CatCode::Space,
                                        ..
                                    }
                                )
                            {
                                i += 1;
                            }
                            let mut starred = false;
                            if i < tokens.len()
                                && matches!(tokens[i].kind, TokenKind::Char { ch: '*', .. })
                            {
                                starred = true;
                                i += 1;
                            }
                            while i < tokens.len()
                                && matches!(
                                    tokens[i].kind,
                                    TokenKind::Char {
                                        cat: CatCode::Space,
                                        ..
                                    }
                                )
                            {
                                i += 1;
                            }
                            if i < tokens.len()
                                && matches!(tokens[i].kind, TokenKind::Char { ch: '[', .. })
                            {
                                i += 1;
                                let mut bd = 1i32;
                                while i < tokens.len() && bd > 0 {
                                    let t2 = tokens[i];
                                    i += 1;
                                    if matches!(t2.kind, TokenKind::Char { ch: '[', .. }) {
                                        bd += 1;
                                    } else if matches!(t2.kind, TokenKind::Char { ch: ']', .. }) {
                                        bd -= 1;
                                    }
                                }
                            }
                            while i < tokens.len()
                                && matches!(
                                    tokens[i].kind,
                                    TokenKind::Char {
                                        cat: CatCode::Space,
                                        ..
                                    }
                                )
                            {
                                i += 1;
                            }
                            let mut cap_toks = Vec::new();
                            if i < tokens.len() && self.is_begin_group_token(&tokens[i]) {
                                i += 1;
                                let mut d = 1i32;
                                while i < tokens.len() && d > 0 {
                                    let nt = tokens[i];
                                    i += 1;
                                    if self.is_begin_group_token(&nt) {
                                        d += 1;
                                        cap_toks.push(nt);
                                    } else if self.is_end_group_token(&nt) {
                                        d -= 1;
                                        if d > 0 {
                                            cap_toks.push(nt);
                                        }
                                    } else {
                                        cap_toks.push(nt);
                                    }
                                }
                            } else if i < tokens.len() {
                                cap_toks.push(tokens[i]);
                                i += 1;
                            }
                            let prefix = if starred {
                                None
                            } else {
                                let s = if let Some(ref num_s) = fallback_table_num {
                                    self.last_ref_value = num_s.clone();
                                    self.last_ref_kind = String::from("Table");
                                    num_s.clone()
                                } else {
                                    let n = self.eqtb.count(CountReg::TABLE_NO) + 1;
                                    self.eqtb.set_count(CountReg::TABLE_NO, n, true);
                                    let num_s = self.format_counter_with_section("table", n);
                                    self.last_ref_value = num_s.clone();
                                    self.last_ref_kind = String::from("Table");
                                    fallback_table_num = Some(num_s.clone());
                                    num_s
                                };
                                Some(format!("Table {s}:"))
                            };
                            let (content, labels) = self.eval_table_cell_with_labels(cap_toks);
                            rows.push(TableRow::Caption {
                                prefix,
                                content,
                                labels,
                            });
                        }
                        "noalign" => {
                            flush_cells(self, &mut cur_cells, &mut rows, templates, false);
                            // Skip `{...}` group after `\noalign`, adding a rule if `\hrule` is inside
                            while i < tokens.len()
                                && matches!(
                                    tokens[i].kind,
                                    TokenKind::Char {
                                        cat: CatCode::Space,
                                        ..
                                    }
                                )
                            {
                                i += 1;
                            }
                            if i < tokens.len() && self.is_begin_group_token(&tokens[i]) {
                                i += 1;
                                let mut d = 1i32;
                                let mut has_hrule = false;
                                while i < tokens.len() && d > 0 {
                                    let nt = tokens[i];
                                    i += 1;
                                    if self.is_begin_group_token(&nt) {
                                        d += 1;
                                    } else if self.is_end_group_token(&nt) {
                                        d -= 1;
                                    } else if let TokenKind::ControlSeq(nid) = nt.kind {
                                        if self.interner.resolve(nid) == "hrule" {
                                            has_hrule = true;
                                        }
                                    }
                                }
                                if has_hrule {
                                    let array_rw = self
                                        .eqtb
                                        .dimen(DimenReg::LATEX_ARRAYRULEWIDTH)
                                        .max(Scaled::from_pt_f64(0.2));
                                    rows.push(TableRow::Rule {
                                        thickness: array_rw,
                                    });
                                }
                            }
                        }
                        _ => cur_cells.last_mut().unwrap().push(tok),
                    }
                }
                _ => cur_cells.last_mut().unwrap().push(tok),
            }
        }
        flush_cells(self, &mut cur_cells, &mut rows, templates, false);
        rows
    }

    pub(in crate::vm) fn eval_table_cell(&mut self, raw_tokens: Vec<Token>) -> TableCell {
        self.eval_table_cell_with_labels(raw_tokens).0
    }

    fn extract_nested_tabular_specs(
        &self,
        tokens: &[Token],
    ) -> std::collections::VecDeque<(TableVAlign, bool, bool)> {
        let mut out = std::collections::VecDeque::new();
        let mut idx = 0usize;
        let mut nested_depth = 0i32;

        let is_tab_env = |name: &str| {
            matches!(
                name.trim(),
                "tabular"
                    | "tabular*"
                    | "tabularx"
                    | "tabulary"
                    | "supertabular"
                    | "mpsupertabular"
                    | "xtabular"
                    | "oldtabular"
                    | "tabu"
                    | "longtable"
                    | "longtabu"
            )
        };
        let skip_spaces = |tokens: &[Token], idx: &mut usize| {
            while *idx < tokens.len()
                && matches!(
                    tokens[*idx].kind,
                    TokenKind::Char {
                        cat: CatCode::Space,
                        ..
                    }
                )
            {
                *idx += 1;
            }
        };
        let read_group = |vm: &Self, tokens: &[Token], idx: &mut usize| -> Option<String> {
            skip_spaces(tokens, idx);
            if *idx >= tokens.len() || !vm.is_begin_group_token(&tokens[*idx]) {
                return None;
            }
            *idx += 1;
            let mut inner = Vec::new();
            let mut d = 1i32;
            while *idx < tokens.len() && d > 0 {
                let nt = tokens[*idx];
                *idx += 1;
                if vm.is_begin_group_token(&nt) {
                    d += 1;
                    inner.push(nt);
                } else if vm.is_end_group_token(&nt) {
                    d -= 1;
                    if d > 0 {
                        inner.push(nt);
                    }
                } else {
                    inner.push(nt);
                }
            }
            Some(vm.tokens_to_serialized_tex(&inner))
        };
        let read_bracket = |vm: &Self, tokens: &[Token], idx: &mut usize| -> Option<String> {
            skip_spaces(tokens, idx);
            if *idx >= tokens.len()
                || !matches!(tokens[*idx].kind, TokenKind::Char { ch: '[', .. })
            {
                return None;
            }
            *idx += 1;
            let mut inner = Vec::new();
            let mut bd = 1i32;
            while *idx < tokens.len() && bd > 0 {
                let nt = tokens[*idx];
                *idx += 1;
                if matches!(nt.kind, TokenKind::Char { ch: '[', .. }) {
                    bd += 1;
                    inner.push(nt);
                } else if matches!(nt.kind, TokenKind::Char { ch: ']', .. }) {
                    bd -= 1;
                    if bd > 0 {
                        inner.push(nt);
                    }
                } else {
                    inner.push(nt);
                }
            }
            Some(vm.tokens_to_plain_text(&inner))
        };

        while idx < tokens.len() {
            let tok = tokens[idx];
            idx += 1;
            if let TokenKind::ControlSeq(id) = tok.kind {
                let cname = self.interner.resolve(id);
                if cname == "begin" {
                    if let Some(env_name) = read_group(self, tokens, &mut idx) {
                        let env_t = env_name.trim();
                        if is_tab_env(env_t) {
                            if nested_depth == 0 {
                                if matches!(env_t, "tabular*" | "tabularx" | "tabulary") {
                                    let _ = read_group(self, tokens, &mut idx);
                                }
                                let valign = match read_bracket(self, tokens, &mut idx) {
                                    Some(s) if s.contains('t') => TableVAlign::Top,
                                    Some(s) if s.contains('b') => TableVAlign::Bottom,
                                    _ => TableVAlign::Center,
                                };
                                let col_spec =
                                    read_group(self, tokens, &mut idx).unwrap_or_default();
                                let trimmed = col_spec.trim();
                                let tight_left = trimmed
                                    .strip_prefix("@{")
                                    .and_then(|rest| rest.split_once('}'))
                                    .is_some_and(|(inside, _)| inside.trim().is_empty());
                                let tight_right = trimmed
                                    .rsplit_once("@{")
                                    .and_then(|(_, rest)| rest.strip_suffix('}'))
                                    .is_some_and(|inside| inside.trim().is_empty());
                                out.push_back((valign, tight_left, tight_right));
                            }
                            nested_depth += 1;
                        }
                    }
                } else if cname == "end" {
                    if let Some(env_name) = read_group(self, tokens, &mut idx) {
                        if is_tab_env(env_name.trim()) {
                            nested_depth = (nested_depth - 1).max(0);
                        }
                    }
                }
            }
        }
        out
    }

    pub(in crate::vm) fn eval_table_cell_with_labels(
        &mut self,
        raw_tokens: Vec<Token>,
    ) -> (TableCell, Vec<String>) {
        let cell_span = raw_tokens.first().map(|t| t.span).unwrap_or_default();
        // In restricted horizontal mode (table cells), `$$$` is an empty `$ $` plus `$`.
        let mut norm_tokens = Vec::with_capacity(raw_tokens.len());
        let mut ti = 0usize;
        while ti < raw_tokens.len() {
            if ti + 2 < raw_tokens.len()
                && matches!(
                    raw_tokens[ti].kind,
                    TokenKind::Char {
                        cat: CatCode::MathShift,
                        ..
                    }
                )
                && matches!(
                    raw_tokens[ti + 1].kind,
                    TokenKind::Char {
                        cat: CatCode::MathShift,
                        ..
                    }
                )
                && matches!(
                    raw_tokens[ti + 2].kind,
                    TokenKind::Char {
                        cat: CatCode::MathShift,
                        ..
                    }
                )
            {
                norm_tokens.push(raw_tokens[ti + 2]);
                ti += 3;
                continue;
            }
            norm_tokens.push(raw_tokens[ti]);
            ti += 1;
        }
        let mut nested_specs = self.extract_nested_tabular_specs(&norm_tokens);
        // Isolate `self.input_stack` so cell evaluation can NEVER read past `raw_tokens`
        // into tokens following `\end{tabular}` / `\halign`!
        let saved_stack = core::mem::take(&mut self.input_stack);
        let saved_box_nest = core::mem::take(&mut self.box_nest);
        let saved_pending_box_ends = core::mem::take(&mut self.pending_box_ends);
        let saved_mr = self.pending_cell_multirow.take();
        let saved_diag = self.pending_cell_diagbox.take();
        let saved_hmode = self.in_hmode_hint;
        self.table_cell_depth += 1;
        self.open_group();
        self.in_hmode_hint = true;
        self.push_tokens(norm_tokens);

        let mut col_span = 1usize;
        let mut align_override = None;
        let mut cell_meta = TableCellMeta::default();

        // Check for leading `\multicolumn{N}{align}{content}` inside the cell (skipping
        // leading spaces, `\par` from blank lines, and `\relax` tokens so `& \multicolumn{2}{c}{...}` and macros work)!
        loop {
            let Some(first_tok) = self.next_expanded_token() else {
                break;
            };
            match first_tok.kind {
                TokenKind::Char {
                    cat: CatCode::Space,
                    ..
                } => continue,
                TokenKind::ControlSeq(id)
                    if matches!(self.interner.resolve(id), "relax" | "par") =>
                {
                    continue;
                }
                TokenKind::ControlSeq(id) if self.interner.resolve(id) == "multicolumn" => {
                    let n_toks = self.read_macro_arg();
                    let n_exp = self.expand_token_vec(n_toks);
                    let n_str = self.tokens_to_plain_text(&n_exp);
                    col_span = n_str.trim().parse::<usize>().unwrap_or(1).clamp(1, 64);
                    let align_toks = self.read_macro_arg();
                    let align_exp = self.expand_zero_arg_macros(&align_toks);
                    let align_str = self.tokens_to_serialized_tex(&align_exp);
                    let (mc_align, mc_meta) = self.parse_multicolumn_spec(&align_str);
                    align_override = mc_align;
                    cell_meta = mc_meta;
                    let content = self.read_macro_arg();
                    self.push_tokens(content);
                    break;
                }
                _ => {
                    self.back_input(first_tok);
                    break;
                }
            }
        }

        let base_cell_size = self.eqtb.font().size_sp;
        let mut segments: Vec<TableCellSegment> = Vec::new();
        let mut scale_stack: Vec<(Vec<TableCellSegment>, Option<BoxTransformSpec>)> = Vec::new();
        let mut labels: Vec<String> = Vec::new();
        let mut cur_text = String::new();
        let mut cur_font: Option<FontKey> = None;
        let mut seen_content = false;
        let mut safety = 0usize;

        let push_text_run = |segments: &mut Vec<TableCellSegment>,
                             text: String,
                             fk: FontKey,
                             base_sz: Scaled,
                             menv: Box<crate::math_ast::MathEnv>,
                             span: SourceSpan| {
            if text.is_empty() {
                return;
            }
            if fk.tfm_id == 0
                && fk.size_sp == base_sz
                && matches!(fk.style, FontStyle::Roman | FontStyle::Bold)
            {
                segments.push(TableCellSegment::Text {
                    text,
                    bold: fk.style == FontStyle::Bold,
                });
            } else {
                segments.push(TableCellSegment::Math(crate::math_ast::MathFormula {
                    list: vec![crate::math_ast::MathItem::noad(
                        crate::math_ast::NoadKind::Ord,
                        crate::math_ast::MathField::Text(Box::new(crate::math_ast::MathText {
                            text,
                            font: fk,
                            scales_with_style: false,
                        })),
                        span,
                    )],
                    env: menv,
                }));
            }
        };

        while (!self.input_stack.is_empty() || !self.pending_box_ends.is_empty()) && safety < 16_384 {
            safety += 1;
            if let Some((backslash, opt_width, left, right)) = self.pending_cell_diagbox.take() {
                if !cur_text.is_empty() {
                    let flushed = core::mem::take(&mut cur_text);
                    let fk = cur_font.take().unwrap_or_else(|| self.eqtb.font());
                    push_text_run(
                        &mut segments,
                        flushed,
                        fk,
                        base_cell_size,
                        self.math_env(),
                        cell_span,
                    );
                }
                segments.push(TableCellSegment::DiagBox {
                    backslash,
                    opt_width,
                    left: Box::new(left),
                    right: Box::new(right),
                });
                seen_content = true;
            }
            let Some(cmd) = self.next_stomach_command() else {
                break;
            };
            if let Some((backslash, opt_width, left, right)) = self.pending_cell_diagbox.take() {
                if !cur_text.is_empty() {
                    let flushed = core::mem::take(&mut cur_text);
                    let fk = cur_font.take().unwrap_or_else(|| self.eqtb.font());
                    push_text_run(
                        &mut segments,
                        flushed,
                        fk,
                        base_cell_size,
                        self.math_env(),
                        cell_span,
                    );
                }
                segments.push(TableCellSegment::DiagBox {
                    backslash,
                    opt_width,
                    left: Box::new(left),
                    right: Box::new(right),
                });
                seen_content = true;
            }
            match cmd {
                StomachCommand::Char { ch, font, .. } => {
                    if let Some(prev_fk) = cur_font {
                        if !cur_text.is_empty() && prev_fk != font {
                            let flushed = core::mem::take(&mut cur_text);
                            push_text_run(
                                &mut segments,
                                flushed,
                                prev_fk,
                                base_cell_size,
                                self.math_env(),
                                cell_span,
                            );
                        }
                    }
                    cur_font = Some(font);
                    cur_text.push(ch);
                    seen_content = true;
                }
                StomachCommand::Space { font, .. } => {
                    if seen_content && !cur_text.ends_with(' ') {
                        if cur_font.is_none() {
                            cur_font = Some(font);
                        }
                        cur_text.push(' ');
                    }
                }
                StomachCommand::InlineMath { formula, .. } => {
                    if !cur_text.is_empty() {
                        let flushed = core::mem::take(&mut cur_text);
                        let fk = cur_font.take().unwrap_or_else(|| self.eqtb.font());
                        push_text_run(
                            &mut segments,
                            flushed,
                            fk,
                            base_cell_size,
                            self.math_env(),
                            cell_span,
                        );
                    }
                    if !formula.list.is_empty() {
                        segments.push(TableCellSegment::Math(formula));
                        seen_content = true;
                    }
                }
                StomachCommand::DisplayMath { rows, env, .. } => {
                    if !cur_text.is_empty() {
                        let flushed = core::mem::take(&mut cur_text);
                        let fk = cur_font.take().unwrap_or_else(|| self.eqtb.font());
                        push_text_run(
                            &mut segments,
                            flushed,
                            fk,
                            base_cell_size,
                            self.math_env(),
                            cell_span,
                        );
                    }
                    let mut combined = Vec::new();
                    for r in rows {
                        for cell in r.cells {
                            combined.extend(cell);
                        }
                    }
                    if !combined.is_empty() {
                        segments.push(TableCellSegment::Math(crate::math_ast::MathFormula {
                            list: combined,
                            env,
                        }));
                        seen_content = true;
                    }
                }
                StomachCommand::CodeInline { text, .. } => {
                    let tt_font = FontKey::styled(FontStyle::Typewriter, self.eqtb.font().size_sp);
                    if let Some(prev_fk) = cur_font {
                        if !cur_text.is_empty() && prev_fk != tt_font {
                            let flushed = core::mem::take(&mut cur_text);
                            push_text_run(
                                &mut segments,
                                flushed,
                                prev_fk,
                                base_cell_size,
                                self.math_env(),
                                cell_span,
                            );
                        }
                    }
                    cur_font = Some(tt_font);
                    cur_text.push_str(&text);
                    seen_content = true;
                }
                StomachCommand::HSkip { glue, .. } => {
                    if glue.width != Scaled::ZERO {
                        if !cur_text.is_empty() {
                            let flushed = core::mem::take(&mut cur_text);
                            let fk = cur_font.take().unwrap_or_else(|| self.eqtb.font());
                            push_text_run(
                                &mut segments,
                                flushed,
                                fk,
                                base_cell_size,
                                self.math_env(),
                                cell_span,
                            );
                        }
                        segments.push(TableCellSegment::Math(crate::math_ast::MathFormula {
                            list: vec![crate::math_ast::MathItem::Kern {
                                width: glue.width,
                                mu: false,
                            }],
                            env: self.math_env(),
                        }));
                        seen_content = true;
                    }
                }
                StomachCommand::HKern { width } => {
                    if width != Scaled::ZERO {
                        if !cur_text.is_empty() {
                            let flushed = core::mem::take(&mut cur_text);
                            let fk = cur_font.take().unwrap_or_else(|| self.eqtb.font());
                            push_text_run(
                                &mut segments,
                                flushed,
                                fk,
                                base_cell_size,
                                self.math_env(),
                                cell_span,
                            );
                        }
                        segments.push(TableCellSegment::Math(crate::math_ast::MathFormula {
                            list: vec![crate::math_ast::MathItem::Kern { width, mu: false }],
                            env: self.math_env(),
                        }));
                        seen_content = true;
                    }
                }
                StomachCommand::IncludeImage {
                    asset_path,
                    width,
                    height,
                    page_num,
                    angle_milli_deg,
                    crop,
                    memo_key,
                    span,
                } => {
                    if !cur_text.is_empty() {
                        let flushed = core::mem::take(&mut cur_text);
                        let fk = cur_font.take().unwrap_or_else(|| self.eqtb.font());
                        push_text_run(
                            &mut segments,
                            flushed,
                            fk,
                            base_cell_size,
                            self.math_env(),
                            cell_span,
                        );
                    }
                    segments.push(TableCellSegment::Image {
                        asset_path,
                        width,
                        height,
                        page_num,
                        angle_milli_deg,
                        crop,
                        memo_key,
                        span,
                    });
                    seen_content = true;
                }
                StomachCommand::BeginBox { spec, .. } => {
                    if !cur_text.is_empty() {
                        let flushed = core::mem::take(&mut cur_text);
                        let fk = cur_font.take().unwrap_or_else(|| self.eqtb.font());
                        push_text_run(
                            &mut segments,
                            flushed,
                            fk,
                            base_cell_size,
                            self.math_env(),
                            cell_span,
                        );
                    }
                    let tspec = match spec {
                        BoxSpec::Transform(t) => Some(t),
                        _ => None,
                    };
                    scale_stack.push((core::mem::take(&mut segments), tspec));
                }
                StomachCommand::EndBox { .. } => {
                    if !cur_text.is_empty() {
                        let flushed = core::mem::take(&mut cur_text);
                        let fk = cur_font.take().unwrap_or_else(|| self.eqtb.font());
                        push_text_run(
                            &mut segments,
                            flushed,
                            fk,
                            base_cell_size,
                            self.math_env(),
                            cell_span,
                        );
                    }
                    if let Some((mut outer_segs, tspec_opt)) = scale_stack.pop() {
                        if let Some(tspec) = tspec_opt {
                            outer_segs.push(TableCellSegment::ScaledCell {
                                spec: tspec,
                                inner: Box::new(TableCell {
                                    segments,
                                    col_span: 1,
                                    align_override: None,
                                }),
                            });
                        } else {
                            outer_segs.extend(segments);
                        }
                        segments = outer_segs;
                    }
                }
                StomachCommand::TikzDiagram { span, .. } => {
                    self.approximate(span, "table cell: TikZ picture dropped");
                }
                StomachCommand::ColoredBox { span, .. } => {
                    self.approximate(span, "table cell: coloured box dropped");
                }
                StomachCommand::AlignmentTable {
                    spec,
                    col_aligns,
                    rows,
                    ..
                } => {
                    if !cur_text.is_empty() {
                        let flushed = core::mem::take(&mut cur_text);
                        let fk = cur_font.take().unwrap_or_else(|| self.eqtb.font());
                        push_text_run(
                            &mut segments,
                            flushed,
                            fk,
                            base_cell_size,
                            self.math_env(),
                            cell_span,
                        );
                    }
                    let fallback = nested_specs.pop_front();
                    let valign = if spec.valign != TableVAlign::Center {
                        spec.valign
                    } else {
                        fallback.map(|f| f.0).unwrap_or(spec.valign)
                    };
                    let tight_left = spec
                        .boundaries
                        .first()
                        .is_some_and(|b| b.suppress_right_pad)
                        || fallback.is_some_and(|f| f.1);
                    let tight_right = spec
                        .boundaries
                        .last()
                        .is_some_and(|b| b.suppress_left_pad)
                        || fallback.is_some_and(|f| f.2);
                    segments.push(TableCellSegment::NestedTable(Box::new(NestedTableData {
                        spec,
                        col_aligns,
                        rows,
                        valign,
                        tight_left,
                        tight_right,
                    })));
                    seen_content = true;
                }
                StomachCommand::RecordLabel { key, .. } => {
                    labels.push(key);
                }
                StomachCommand::Footnote { span, .. } => {
                    self.approximate(span, "table cell: footnote dropped");
                }
                StomachCommand::ListItem { span, .. } => {
                    self.approximate(span, "table cell: list dropped");
                }
                StomachCommand::InlineRule {
                    width,
                    height,
                    depth,
                    color_rgba,
                    span,
                } => {
                    if !cur_text.is_empty() {
                        let flushed = core::mem::take(&mut cur_text);
                        let fk = cur_font.take().unwrap_or_else(|| self.eqtb.font());
                        push_text_run(
                            &mut segments,
                            flushed,
                            fk,
                            base_cell_size,
                            self.math_env(),
                            cell_span,
                        );
                    }
                    if width == Scaled::ZERO {
                        segments.push(TableCellSegment::Math(crate::math_ast::MathFormula {
                            list: vec![crate::math_ast::MathItem::noad(
                                crate::math_ast::NoadKind::Ord,
                                crate::math_ast::MathField::Strut {
                                    width: Scaled::ZERO,
                                    height,
                                    depth,
                                },
                                span,
                            )],
                            env: self.math_env(),
                        }));
                    } else {
                        segments.push(TableCellSegment::InlineRule {
                            width,
                            height,
                            depth,
                            color_rgba,
                            span,
                        });
                        seen_content = true;
                    }
                }
                StomachCommand::HRule {
                    height,
                    width_opt,
                    span,
                    ..
                } => {
                    if !cur_text.is_empty() {
                        let flushed = core::mem::take(&mut cur_text);
                        let fk = cur_font.take().unwrap_or_else(|| self.eqtb.font());
                        push_text_run(
                            &mut segments,
                            flushed,
                            fk,
                            base_cell_size,
                            self.math_env(),
                            cell_span,
                        );
                    }
                    if let Some(w) = width_opt.filter(|w| *w > Scaled::ZERO) {
                        segments.push(TableCellSegment::InlineRule {
                            width: w,
                            height: height.max(Scaled::from_pt_f64(0.4)),
                            depth: Scaled::ZERO,
                            color_rgba: self.eqtb.color_rgba(),
                            span,
                        });
                        seen_content = true;
                    } else if seen_content {
                        segments.push(TableCellSegment::LineBreak {
                            extra_vspace: Scaled::ZERO,
                        });
                    }
                }
                StomachCommand::VSkip { glue, .. } => {
                    if glue.width > Scaled::ZERO {
                        if !cur_text.is_empty() {
                            let flushed = core::mem::take(&mut cur_text);
                            let fk = cur_font.take().unwrap_or_else(|| self.eqtb.font());
                            push_text_run(
                                &mut segments,
                                flushed,
                                fk,
                                base_cell_size,
                                self.math_env(),
                                cell_span,
                            );
                        }
                        segments.push(TableCellSegment::VSkip(glue.width));
                    }
                }
                StomachCommand::ForceLineBreak { extra_vspace, .. } if seen_content => {
                    if !cur_text.is_empty() {
                        let flushed = core::mem::take(&mut cur_text);
                        let fk = cur_font.take().unwrap_or_else(|| self.eqtb.font());
                        push_text_run(
                            &mut segments,
                            flushed,
                            fk,
                            base_cell_size,
                            self.math_env(),
                            cell_span,
                        );
                    }
                    segments.push(TableCellSegment::LineBreak { extra_vspace });
                }
                StomachCommand::EndParagraph { .. } if seen_content => {
                    // Only emit a paragraph break inside a cell if more non-blank tokens remain!
                    let more_nonblank = self.input_stack.iter().any(|f| !f.is_finished());
                    if more_nonblank {
                        if !cur_text.is_empty() {
                            let flushed = core::mem::take(&mut cur_text);
                            let fk = cur_font.take().unwrap_or_else(|| self.eqtb.font());
                            push_text_run(
                                &mut segments,
                                flushed,
                                fk,
                                base_cell_size,
                                self.math_env(),
                                cell_span,
                            );
                        }
                        segments.push(TableCellSegment::LineBreak {
                            extra_vspace: Scaled::ZERO,
                        });
                    }
                }
                _ => {}
            }
        }

        if let Some((backslash, opt_width, left, right)) = self.pending_cell_diagbox.take() {
            if !cur_text.is_empty() {
                let flushed = core::mem::take(&mut cur_text);
                let fk = cur_font.take().unwrap_or_else(|| self.eqtb.font());
                push_text_run(
                    &mut segments,
                    flushed,
                    fk,
                    base_cell_size,
                    self.math_env(),
                    cell_span,
                );
            }
            segments.push(TableCellSegment::DiagBox {
                backslash,
                opt_width,
                left: Box::new(left),
                right: Box::new(right),
            });
        }

        while let Some((mut outer_segs, tspec_opt)) = scale_stack.pop() {
            if let Some(tspec) = tspec_opt {
                outer_segs.push(TableCellSegment::ScaledCell {
                    spec: tspec,
                    inner: Box::new(TableCell {
                        segments,
                        col_span: 1,
                        align_override: None,
                    }),
                });
            } else {
                outer_segs.extend(segments);
            }
            segments = outer_segs;
        }

        if !cur_text.is_empty() {
            let trimmed_end = cur_text.trim_end().to_string();
            let fk = cur_font.take().unwrap_or_else(|| self.eqtb.font());
            push_text_run(
                &mut segments,
                trimmed_end,
                fk,
                base_cell_size,
                self.math_env(),
                cell_span,
            );
        } else if let Some(last_seg) = segments.last_mut() {
            match last_seg {
                TableCellSegment::Text { text, .. } => {
                    *text = text.trim_end().to_string();
                }
                TableCellSegment::Math(formula) if formula.list.len() == 1 => {
                    if let crate::math_ast::MathItem::Noad(n) = &mut formula.list[0] {
                        if let crate::math_ast::MathField::Text(mt) = &mut n.nucleus {
                            mt.text = mt.text.trim_end().to_string();
                        }
                    }
                }
                _ => {}
            }
        }
        while matches!(segments.last(), Some(TableCellSegment::LineBreak { .. })) {
            segments.pop();
        }

        if let Some(mr) = self.pending_cell_multirow.take() {
            cell_meta.multirow = Some(mr);
        }
        if cell_meta != TableCellMeta::default() {
            segments.insert(0, TableCellSegment::CellMeta(Box::new(cell_meta)));
        }

        self.table_cell_depth = self.table_cell_depth.saturating_sub(1);
        self.pending_cell_multirow = saved_mr;
        self.pending_cell_diagbox = saved_diag;
        self.box_nest = saved_box_nest;
        self.pending_box_ends = saved_pending_box_ends;
        self.input_stack = saved_stack;
        self.close_group();
        self.in_hmode_hint = saved_hmode;

        (
            TableCell {
                segments,
                col_span,
                align_override,
            },
            labels,
        )
    }

    pub(in crate::vm) fn peek_is_begin_group(&mut self) -> bool {
        while let Some(tok) = self.next_expanded_token() {
            if matches!(
                tok.kind,
                TokenKind::Char {
                    cat: CatCode::Space,
                    ..
                }
            ) {
                continue;
            }
            let is_bg = self.is_begin_group_token(&tok);
            self.back_input(tok);
            return is_bg;
        }
        false
    }

    pub(in crate::vm) fn eval_tex_snippet_to_cell(&mut self, snippet: &str) -> TableCell {
        let saved_stack = core::mem::take(&mut self.input_stack);
        self.push_frame(InputFrame::from_snippet(
            Arc::from(snippet.as_bytes()),
            1,
        ));
        let mut toks = Vec::new();
        while let Some(t) = self.next_raw_token() {
            toks.push(t);
        }
        self.input_stack = saved_stack;
        self.eval_table_cell(toks)
    }

    pub(in crate::vm) fn register_custom_columntype(
        &mut self,
        col_ch: char,
        nargs: u8,
        opt_default: Option<String>,
        spec_body: &str,
    ) {
        let mname = format!("__ftx_coltype_{col_ch}");
        let encoded = format!("{nargs}\x1F{}\x1F{spec_body}", opt_default.unwrap_or_default());
        self.define_simple_macro(&mname, 0, "", SourceSpan::default());
        if let Some(id) = self.interner.lookup(&mname) {
            let mid = self.macros.alloc(MacroDef {
                name: id,
                param_count: 0,
                prefix_tokens: Vec::new(),
                param_delimiters: Vec::new(),
                optional_default: None,
                long: false,
                outer: false,
                protected: false,
                body: Self::str_to_other_tokens(&encoded, SourceSpan::default()),
            });
            self.eqtb.set_cs(id, CsBinding::Macro(mid), true);
        }
    }

    pub(in crate::vm) fn expand_custom_columntypes(&self, raw_spec: &str) -> String {
        let mut current = raw_spec.to_string();
        for _pass in 0..4 {
            let expanded_repeat = Self::expand_repeat_col_spec(&current);
            let mut out = String::with_capacity(expanded_repeat.len());
            let mut changed = false;
            let mut chars = expanded_repeat.chars().peekable();
            let read_braced = |it: &mut core::iter::Peekable<core::str::Chars<'_>>| -> String {
                while matches!(it.peek(), Some(' ' | '\t')) {
                    it.next();
                }
                if it.peek() != Some(&'{') {
                    return it.next().map(|c| c.to_string()).unwrap_or_default();
                }
                it.next();
                let mut s = String::new();
                let mut d = 1i32;
                for c in it.by_ref() {
                    if c == '{' {
                        d += 1;
                        s.push(c);
                    } else if c == '}' {
                        d -= 1;
                        if d == 0 {
                            break;
                        }
                        s.push(c);
                    } else {
                        s.push(c);
                    }
                }
                s
            };
            while let Some(ch) = chars.next() {
                if matches!(ch, '>' | '<' | '@' | '!' | 'p' | 'm' | 'b' | 'w' | 'W') {
                    out.push(ch);
                    let g = read_braced(&mut chars);
                    out.push('{');
                    out.push_str(&g);
                    out.push('}');
                    continue;
                }
                if ch == '[' {
                    out.push('[');
                    let mut bd = 1i32;
                    for c2 in chars.by_ref() {
                        out.push(c2);
                        if c2 == '[' {
                            bd += 1;
                        } else if c2 == ']' {
                            bd -= 1;
                            if bd == 0 {
                                break;
                            }
                        }
                    }
                    continue;
                }
                if ch == '{' {
                    out.push('{');
                    let mut d = 1i32;
                    for c2 in chars.by_ref() {
                        out.push(c2);
                        if c2 == '{' {
                            d += 1;
                        } else if c2 == '}' {
                            d -= 1;
                            if d == 0 {
                                break;
                            }
                        }
                    }
                    continue;
                }
                let lookup_def = self
                    .interner
                    .lookup(&format!("__ftx_coltype_{ch}"))
                    .and_then(|id| match self.eqtb.cs(id) {
                        CsBinding::Macro(mid) => {
                            Some(self.tokens_to_plain_text(&self.macros.get(mid).body))
                        }
                        _ => None,
                    });
                if let Some(enc) = lookup_def {
                    let mut parts = enc.splitn(3, '\x1F');
                    let nargs = parts
                        .next()
                        .and_then(|s| s.parse::<usize>().ok())
                        .unwrap_or(0);
                    let opt_def = parts.next().unwrap_or("");
                    let mut body = parts.next().unwrap_or("").to_string();
                    let mut args: Vec<String> = Vec::with_capacity(nargs);
                    if nargs > 0 {
                        while matches!(chars.peek(), Some(' ' | '\t')) {
                            chars.next();
                        }
                        let start_k = if !opt_def.is_empty() || chars.peek() == Some(&'[') {
                            if chars.peek() == Some(&'[') {
                                chars.next();
                                let mut opt_v = String::new();
                                for c2 in chars.by_ref() {
                                    if c2 == ']' {
                                        break;
                                    }
                                    opt_v.push(c2);
                                }
                                args.push(opt_v);
                                1usize
                            } else if !opt_def.is_empty() {
                                args.push(opt_def.to_string());
                                1usize
                            } else {
                                0usize
                            }
                        } else {
                            0usize
                        };
                        for _ in start_k..nargs {
                            args.push(read_braced(&mut chars));
                        }
                        for (idx, val) in args.iter().enumerate() {
                            body = body
                                .replace(&format!("##{}", idx + 1), val)
                                .replace(&format!("#{}", idx + 1), val);
                        }
                    }
                    out.push_str(&body);
                    changed = true;
                } else {
                    out.push(ch);
                }
            }
            current = out;
            if !changed {
                break;
            }
        }
        current
    }
}
