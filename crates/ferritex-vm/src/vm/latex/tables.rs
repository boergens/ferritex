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

    pub(in crate::vm) fn parse_latex_tabular(&mut self, col_spec: &str, target_env: &str) -> (Vec<ColAlign>, Vec<TableRow>) {
        let expanded_spec = Self::expand_repeat_col_spec(col_spec);
        let mut spec_approx: Vec<&'static str> = Vec::new();
        let mut col_aligns = Vec::new();
        let mut col_templates: Vec<(Vec<Token>, Vec<Token>, ColAlign)> = Vec::new();
        let mut has_template_tokens = false;
        let mut pending_pre: Vec<Token> = Vec::new();
        let span = SourceSpan::default();
        let mut chars = expanded_spec.chars().peekable();
        let read_braced_str = |chars: &mut core::iter::Peekable<core::str::Chars<'_>>| -> Option<String> {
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
                'l' | 'p' | 'm' | 'b' | 'X' | 'L' | 'J' | 'c' | 'C' | 'r' | 'R' => {
                    if matches!(ch, 'p' | 'm' | 'b') {
                        let _ = read_braced_str(&mut chars);
                    }
                    if matches!(ch, 'p' | 'm' | 'b' | 'X' | 'L' | 'J' | 'C' | 'R') {
                        spec_approx.push("tabular: paragraph column (p/m/b/X) not wrapped");
                    }
                    let align = match ch {
                        'c' | 'C' => ColAlign::Center,
                        'r' | 'R' => ColAlign::Right,
                        _ => ColAlign::Left,
                    };
                    col_aligns.push(align);
                    col_templates.push((core::mem::take(&mut pending_pre), Vec::new(), align));
                }
                '@' | '!' | 'w' | 'W' | 'D' | 'S' => {
                    let arg = read_braced_str(&mut chars);
                    spec_approx.push(match ch {
                        '@' if arg.as_deref().is_some_and(|a| a.trim().is_empty()) => {
                            "tabular: @{} column padding removal ignored"
                        }
                        '@' | '!' => "tabular: @{...}/!{...} inter-column material dropped",
                        _ => "tabular: w/W/D/S column dropped from the spec",
                    });
                }
                '|' => spec_approx.push("tabular: vertical rules dropped"),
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
        if col_aligns.is_empty() {
            col_aligns.push(ColAlign::Left);
            col_templates.push((Vec::new(), Vec::new(), ColAlign::Left));
        }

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
        let rows = self.parse_alignment_rows(
            &body_tokens,
            if has_template_tokens {
                Some(&col_templates)
            } else {
                None
            },
        );
        (col_aligns, rows)
    }

    pub(in crate::vm) fn parse_alignment_rows(
        &mut self,
        tokens: &[Token],
        templates: Option<&[(Vec<Token>, Vec<Token>, ColAlign)]>,
    ) -> Vec<TableRow> {
        let mut rows: Vec<TableRow> = Vec::new();
        let mut cur_cells: Vec<Vec<Token>> = vec![Vec::new()];
        let mut i = 0usize;

        let flush_cells =
            |vm: &mut Self,
             cells: &mut Vec<Vec<Token>>,
             rows: &mut Vec<TableRow>,
             templates: Option<&[(Vec<Token>, Vec<Token>, ColAlign)]>| {
                if cells.iter().all(|c| {
                    c.iter().all(|t| {
                        matches!(
                            t.kind,
                            TokenKind::Char {
                                cat: CatCode::Space,
                                ..
                            }
                        )
                    })
                }) {
                    cells.clear();
                    cells.push(Vec::new());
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
                            if vm.interner.resolve(id) == "omit" {
                                omitted = true;
                                clean_cell.remove(first_non_sp);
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
                            flush_cells(self, &mut cur_cells, &mut rows, templates);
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
                            // Skip optional `[2pt]` after `\\`
                            if i < tokens.len()
                                && matches!(tokens[i].kind, TokenKind::Char { ch: '[', .. })
                            {
                                self.approximate(tok.span, "tabular: extra row space \\\\[...] dropped");
                                while i < tokens.len() {
                                    let t2 = tokens[i];
                                    i += 1;
                                    if matches!(t2.kind, TokenKind::Char { ch: ']', .. }) {
                                        break;
                                    }
                                }
                            }
                        }
                        "hline" | "toprule" | "midrule" | "bottomrule" | "hdashline"
                        | "svhline" | "botrule" | "colrule" | "topline" | "midline"
                        | "bottomline" | "firsthline" | "lasthline" => {
                            flush_cells(self, &mut cur_cells, &mut rows, templates);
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
                                    while i < tokens.len() {
                                        let t2 = tokens[i];
                                        i += 1;
                                        if matches!(t2.kind, TokenKind::Char { ch: ']', .. }) {
                                            break;
                                        }
                                    }
                                }
                            }
                            let thick = if matches!(
                                name.as_str(),
                                "toprule" | "bottomrule" | "topline" | "bottomline"
                            ) {
                                Scaled::from_pt_f64(0.8)
                            } else {
                                Scaled::from_pt_f64(0.45)
                            };
                            rows.push(TableRow::Rule { thickness: thick });
                        }
                        "cline" | "cmidrule" | "specialrule" | "addlinespace" | "Xhline"
                        | "@xhline" | "heavyrule" | "hlineB" | "clineB" | "Xcline"
                        | "cdashline" => {
                            flush_cells(self, &mut cur_cells, &mut rows, templates);
                            let skip_delim = |tokens: &[Token], i: &mut usize, open: char, close: char| {
                                while *i < tokens.len()
                                    && matches!(tokens[*i].kind, TokenKind::Char { cat: CatCode::Space, .. })
                                {
                                    *i += 1;
                                }
                                if *i < tokens.len()
                                    && matches!(tokens[*i].kind, TokenKind::Char { ch, .. } if ch == open)
                                {
                                    *i += 1;
                                    while *i < tokens.len() {
                                        let t2 = tokens[*i];
                                        *i += 1;
                                        if matches!(t2.kind, TokenKind::Char { ch, .. } if ch == close) {
                                            break;
                                        }
                                    }
                                }
                            };
                            skip_delim(tokens, &mut i, '[', ']');
                            skip_delim(tokens, &mut i, '(', ')');
                            let skip_brace = |vm: &Self, tokens: &[Token], i: &mut usize| {
                                while *i < tokens.len()
                                    && matches!(tokens[*i].kind, TokenKind::Char { cat: CatCode::Space, .. })
                                {
                                    *i += 1;
                                }
                                if *i < tokens.len() && vm.is_begin_group_token(&tokens[*i]) {
                                    *i += 1;
                                    let mut d = 1i32;
                                    while *i < tokens.len() && d > 0 {
                                        let nt = tokens[*i];
                                        *i += 1;
                                        if vm.is_begin_group_token(&nt) {
                                            d += 1;
                                        } else if vm.is_end_group_token(&nt) {
                                            d -= 1;
                                        }
                                    }
                                }
                            };
                            let what = match name.as_str() {
                                "addlinespace" => "\\addlinespace: space dropped",
                                "cline" | "cmidrule" | "cdashline" | "Xcline" | "clineB" => {
                                    "\\cline/\\cmidrule: partial rule drawn across the table"
                                }
                                _ => "\\specialrule/\\Xhline: rule thickness approximated",
                            };
                            self.approximate(tok.span, what);
                            if name != "addlinespace" {
                                skip_brace(self, tokens, &mut i);
                                if name == "clineB" || name == "Xcline" {
                                    skip_brace(self, tokens, &mut i);
                                } else if name == "specialrule" {
                                    skip_brace(self, tokens, &mut i);
                                    skip_brace(self, tokens, &mut i);
                                }
                                rows.push(TableRow::Rule {
                                    thickness: Scaled::from_pt_f64(0.35),
                                });
                            }
                        }
                        "morecmidrules" | "endhead" | "endfirsthead" | "endfoot" | "endlastfoot" => {
                            flush_cells(self, &mut cur_cells, &mut rows, templates);
                        }
                        "noalign" => {
                            flush_cells(self, &mut cur_cells, &mut rows, templates);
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
                                    rows.push(TableRow::Rule {
                                        thickness: Scaled::from_pt_f64(0.45),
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
        flush_cells(self, &mut cur_cells, &mut rows, templates);
        rows
    }

    pub(in crate::vm) fn eval_table_cell(&mut self, raw_tokens: Vec<Token>) -> TableCell {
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
        // Isolate `self.input_stack` so cell evaluation can NEVER read past `raw_tokens`
        // into tokens following `\end{tabular}` / `\halign`!
        let saved_stack = core::mem::take(&mut self.input_stack);
        let saved_hmode = self.in_hmode_hint;
        self.open_group();
        self.in_hmode_hint = true;
        self.push_tokens(norm_tokens);

        let mut col_span = 1usize;
        let mut align_override = None;

        // Check for leading `\multicolumn{N}{align}{content}` inside the cell!
        if let Some(first_tok) = self.next_expanded_token() {
            let is_multicol = matches!(
                first_tok.kind,
                TokenKind::ControlSeq(id) if self.interner.resolve(id) == "multicolumn"
            );
            if is_multicol {
                let n_str = self.read_braced_or_word_text();
                col_span = n_str.trim().parse::<usize>().unwrap_or(1).clamp(1, 64);
                let align_str = self.read_braced_or_word_text();
                for ch in align_str.chars() {
                    match ch {
                        'l' | 'p' | 'm' | 'b' | 'X' => {
                            align_override = Some(ColAlign::Left);
                            break;
                        }
                        'c' => {
                            align_override = Some(ColAlign::Center);
                            break;
                        }
                        'r' => {
                            align_override = Some(ColAlign::Right);
                            break;
                        }
                        _ => {}
                    }
                }
                let content = self.read_macro_arg();
                self.push_tokens(content);
            } else {
                self.back_input(first_tok);
            }
        }

        let mut segments: Vec<TableCellSegment> = Vec::new();
        let mut cur_text = String::new();
        let mut cur_bold = false;
        let mut seen_content = false;
        let mut italic_reported = false;
        let mut safety = 0usize;

        while !self.input_stack.is_empty() && safety < 4_096 {
            safety += 1;
            let Some(cmd) = self.next_stomach_command() else {
                break;
            };
            match cmd {
                StomachCommand::Char { ch, font, span, .. } => {
                    let is_bold = matches!(font.style, FontStyle::Bold | FontStyle::BoldItalic);
                    if !italic_reported
                        && !matches!(font.style, FontStyle::Roman | FontStyle::Bold)
                    {
                        italic_reported = true;
                        self.approximate(span, "table cell: font shape set upright");
                    }
                    if !cur_text.is_empty() && cur_bold != is_bold {
                        segments.push(TableCellSegment::Text {
                            text: core::mem::take(&mut cur_text),
                            bold: cur_bold,
                        });
                    }
                    cur_bold = is_bold;
                    cur_text.push(ch);
                    seen_content = true;
                }
                StomachCommand::Space { .. } => {
                    if seen_content && !cur_text.ends_with(' ') {
                        cur_text.push(' ');
                    }
                }
                StomachCommand::InlineMath { formula, .. } => {
                    if !cur_text.is_empty() {
                        segments.push(TableCellSegment::Text {
                            text: core::mem::take(&mut cur_text),
                            bold: cur_bold,
                        });
                    }
                    if !formula.list.is_empty() {
                        segments.push(TableCellSegment::Math(formula));
                        seen_content = true;
                    }
                }
                StomachCommand::DisplayMath { rows, env, .. } => {
                    if !cur_text.is_empty() {
                        segments.push(TableCellSegment::Text {
                            text: core::mem::take(&mut cur_text),
                            bold: cur_bold,
                        });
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
                    cur_text.push_str(&text);
                    seen_content = true;
                }
                // A cell holds only text runs (roman or bold) and formulas; anything else that
                // LaTeX would show is lost (\hfil/\hfill alignment glue is handled by ColAlign).
                StomachCommand::HSkip { glue, span } => {
                    if glue.width != Scaled::ZERO {
                        self.approximate(span, "table cell: horizontal space dropped");
                    }
                }
                StomachCommand::HKern { .. } => {
                    self.approximate(cell_span, "table cell: horizontal space dropped");
                }
                StomachCommand::IncludeImage { span, .. } => {
                    self.approximate(span, "table cell: image dropped");
                }
                StomachCommand::TikzDiagram { span, .. } => {
                    self.approximate(span, "table cell: TikZ picture dropped");
                }
                StomachCommand::ColoredBox { span, .. } => {
                    self.approximate(span, "table cell: coloured box dropped");
                }
                StomachCommand::AlignmentTable { span, .. } => {
                    self.approximate(span, "table cell: nested tabular dropped");
                }
                StomachCommand::Footnote { span, .. } => {
                    self.approximate(span, "table cell: footnote dropped");
                }
                StomachCommand::ListItem { span, .. } => {
                    self.approximate(span, "table cell: list dropped");
                }
                StomachCommand::HRule { span, .. } | StomachCommand::InlineRule { span, .. } => {
                    self.approximate(span, "table cell: rule dropped");
                }
                StomachCommand::ForceLineBreak { span, .. } | StomachCommand::EndParagraph { span, .. }
                    if seen_content =>
                {
                    self.approximate(span, "table cell: line break dropped");
                }
                _ => {}
            }
        }

        if !cur_text.is_empty() {
            let trimmed_end = cur_text.trim_end().to_string();
            if !trimmed_end.is_empty() {
                segments.push(TableCellSegment::Text {
                    text: trimmed_end,
                    bold: cur_bold,
                });
            }
        } else if let Some(TableCellSegment::Text { text, .. }) = segments.last_mut() {
            let trimmed = text.trim_end().to_string();
            *text = trimmed;
        }

        self.input_stack = saved_stack;
        self.close_group();
        self.in_hmode_hint = saved_hmode;

        TableCell {
            segments,
            col_span,
            align_override,
        }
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
}
