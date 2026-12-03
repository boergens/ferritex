//! Citations, cross-references, hyperref/cleveref, siunitx and bibliography-style macros.

use crate::vm::*;

impl<'a> TexVm<'a> {
    /// Format `\bibitem[...]` optional label tokens without running `expand_token_vec`
    /// (which can report `Unbalanced write command` on `.bst` helper groups or undefined
    /// `.bst` macros like `\astroncite`), while formatting `\citeauthoryear`, `\astroncite`,
    /// `\citename`, `\harvardand`, and 0-arg user macros cleanly.
    pub(in crate::vm) fn format_bibitem_label_tokens(&self, toks: &[Token]) -> String {
        let expanded = self.expand_zero_arg_macros(toks);
        let mut out = String::new();
        let mut i = 0usize;
        let take_group = |vm: &Self, slice: &[Token], idx: &mut usize| -> String {
            while *idx < slice.len()
                && matches!(
                    slice[*idx].kind,
                    TokenKind::Char {
                        cat: CatCode::Space,
                        ..
                    }
                )
            {
                *idx += 1;
            }
            if *idx < slice.len() && vm.is_begin_group_token(&slice[*idx]) {
                *idx += 1;
                let start = *idx;
                let mut d = 1i32;
                while *idx < slice.len() && d > 0 {
                    if vm.is_begin_group_token(&slice[*idx]) {
                        d += 1;
                    } else if vm.is_end_group_token(&slice[*idx]) {
                        d -= 1;
                        if d == 0 {
                            let res = vm.tokens_to_plain_text(&slice[start..*idx]);
                            *idx += 1;
                            return res;
                        }
                    }
                    *idx += 1;
                }
                return vm.tokens_to_plain_text(&slice[start..*idx]);
            }
            if *idx < slice.len() {
                let single = [slice[*idx]];
                *idx += 1;
                return vm.tokens_to_plain_text(&single);
            }
            String::new()
        };
        while i < expanded.len() {
            let tok = expanded[i];
            if let TokenKind::ControlSeq(id) = tok.kind {
                let name = self.interner.resolve(id);
                match name {
                    "protect" | "relax" | "bgroup" | "egroup" => {
                        i += 1;
                        continue;
                    }
                    "citeauthoryear" => {
                        i += 1;
                        let g1 = take_group(self, &expanded, &mut i);
                        let g2 = take_group(self, &expanded, &mut i);
                        // Optional 3rd group `{year}` (`mnras.bst` / `natbib`) vs 2-arg `{author}{year}`
                        let mut probe = i;
                        while probe < expanded.len()
                            && matches!(
                                expanded[probe].kind,
                                TokenKind::Char {
                                    cat: CatCode::Space,
                                    ..
                                }
                            )
                        {
                            probe += 1;
                        }
                        if probe < expanded.len() && self.is_begin_group_token(&expanded[probe]) {
                            let g3 = take_group(self, &expanded, &mut i);
                            let auth = if !g2.trim().is_empty() { g2 } else { g1 };
                            out.push_str(&format!("{} ({})", auth.trim(), g3.trim()));
                        } else {
                            out.push_str(&format!("{} ({})", g1.trim(), g2.trim()));
                        }
                        continue;
                    }
                    "astroncite" => {
                        i += 1;
                        let g1 = take_group(self, &expanded, &mut i);
                        let g2 = take_group(self, &expanded, &mut i);
                        out.push_str(&format!("{} ({})", g1.trim(), g2.trim()));
                        continue;
                    }
                    "citename" => {
                        i += 1;
                        let g1 = take_group(self, &expanded, &mut i);
                        out.push_str(&g1);
                        continue;
                    }
                    "harvardand" | "BBA" | "BBAA" | "BOthers" | "BOthersPeriod" => {
                        i += 1;
                        out.push_str(match name {
                            "BOthers" | "BOthersPeriod" => "et al.",
                            _ => "&",
                        });
                        continue;
                    }
                    _ => {}
                }
            }
            out.push_str(&self.tokens_to_plain_text(&[tok]));
            i += 1;
        }
        out.replace('~', " ")
    }

    /// `dispatch_primitive` for `PrimId::Cite`.
    pub(in crate::vm) fn prim_cite(&mut self, span: SourceSpan) -> Option<StomachCommand> {
        let opt_note = self.try_read_bracket_tokens().map(|t| {
            let exp = self.expand_zero_arg_macros(&t);
            self.tokens_to_plain_text(&exp).replace('~', " ")
        });
        let keys = self.read_braced_or_word_text();
        let mut labels = Vec::new();
        let mut first_key: Option<String> = None;
        for k in keys.split(',') {
            let kt = k.trim();
            if kt.is_empty() {
                continue;
            }
            if first_key.is_none() {
                first_key = Some(kt.to_string());
            }
            if let Some(custom_lbl) = self.citation_labels.get(kt) {
                labels.push(custom_lbl.clone());
            } else {
                let next_id = self.citations.len() + 1;
                let id = *self.citations.entry(kt.to_string()).or_insert(next_id);
                labels.push(id.to_string());
            }
        }
        let formatted = match opt_note {
            Some(n) if !n.trim().is_empty() => {
                format!("[{}, {}]", labels.join(", "), n.trim())
            }
            _ => format!("[{}]", labels.join(", ")),
        };
        if self.hyperref_cfg.enabled {
            if let Some(fk) = first_key {
                return self.emit_hyperlink_with_text(
                    LinkTarget::InternalDest(format!("cite:{fk}")),
                    &formatted,
                    self.hyperref_cfg.cite_rgba,
                    false,
                    span,
                );
            }
        }
        self.push_tokens(Self::str_to_tokens(&formatted, span));
        None
    }

    /// `dispatch_primitive` for `PrimId::CiteT`, `PrimId::CiteAuthor`, `PrimId::CiteYear`.
    pub(in crate::vm) fn prim_cite_t(&mut self, prim: PrimId, span: SourceSpan) -> Option<StomachCommand> {
        let _ = self.consume_optional_star();
        let opt1 = self.try_read_bracket_tokens().map(|t| {
            let exp = self.expand_zero_arg_macros(&t);
            self.tokens_to_plain_text(&exp).replace('~', " ")
        });
        let opt2 = self.try_read_bracket_tokens().map(|t| {
            let exp = self.expand_zero_arg_macros(&t);
            self.tokens_to_plain_text(&exp).replace('~', " ")
        });
        let (pre_note, post_note) = match (opt1, opt2) {
            (Some(a), Some(b)) => (
                Some(a.trim().to_string()).filter(|s| !s.is_empty()),
                Some(b.trim().to_string()).filter(|s| !s.is_empty()),
            ),
            (Some(a), None) => (None, Some(a.trim().to_string()).filter(|s| !s.is_empty())),
            (None, Some(b)) => (None, Some(b.trim().to_string()).filter(|s| !s.is_empty())),
            (None, None) => (None, None),
        };
        let keys = self.read_braced_or_word_text();
        let mut parts = Vec::new();
        let mut first_key: Option<String> = None;
        for k in keys.split(',') {
            let kt = k.trim();
            if kt.is_empty() {
                continue;
            }
            if first_key.is_none() {
                first_key = Some(kt.to_string());
            }
            let next_id = self.citations.len() + 1;
            let num_id = *self.citations.entry(kt.to_string()).or_insert(next_id);
            let custom = self.citation_labels.get(kt).cloned();
            let (author_s, year_s) =
                Self::extract_author_year_from_cite(kt, custom.as_deref(), num_id);
            match prim {
                PrimId::CiteAuthor => parts.push(author_s),
                PrimId::CiteYear => parts.push(year_s),
                _ => {
                    let bracket_part = match (&pre_note, &post_note) {
                        (Some(pre), Some(pn)) => format!("[{pre} {year_s}, {pn}]"),
                        (Some(pre), None) => format!("[{pre} {year_s}]"),
                        (None, Some(pn)) => format!("[{year_s}, {pn}]"),
                        (None, None) => format!("[{year_s}]"),
                    };
                    parts.push(format!("{author_s} {bracket_part}"));
                }
            }
        }
        let formatted = parts.join("; ");
        if self.hyperref_cfg.enabled {
            if let Some(fk) = first_key {
                return self.emit_hyperlink_with_text(
                    LinkTarget::InternalDest(format!("cite:{fk}")),
                    &formatted,
                    self.hyperref_cfg.cite_rgba,
                    false,
                    span,
                );
            }
        }
        self.push_tokens(Self::str_to_tokens(&formatted, span));
        None
    }

    /// `dispatch_primitive` for `PrimId::SiQty`.
    pub(in crate::vm) fn prim_si_qty(&mut self, cs_id: CsId, span: SourceSpan) -> Option<StomachCommand> {
        let cname = self.interner.resolve(cs_id).to_string();
        if self.try_read_bracket_tokens().is_some_and(|t| !t.is_empty()) {
            self.approximate(span, "siunitx: local [...] options ignored");
        }
        if cname.ends_with("range") {
            let a1 = self.read_macro_arg();
            let a2 = self.read_macro_arg();
            let au = self.read_macro_arg();
            let mut out = Vec::with_capacity(a1.len() + a2.len() + au.len() * 2 + 16);
            let si_id = self.interner.intern("SI");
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
            if au.is_empty() {
                let num_id = self.interner.intern("num");
                out.push(Token::new(TokenKind::ControlSeq(num_id), span));
                out.push(open_b);
                out.extend(a1);
                out.push(close_b);
                out.extend(Self::str_to_tokens(" to ", span));
                out.push(Token::new(TokenKind::ControlSeq(num_id), span));
                out.push(open_b);
                out.extend(a2);
                out.push(close_b);
            } else {
                out.push(Token::new(TokenKind::ControlSeq(si_id), span));
                out.push(open_b);
                out.extend(a1);
                out.push(close_b);
                out.push(open_b);
                out.extend(au.iter().copied());
                out.push(close_b);
                out.extend(Self::str_to_tokens(" to ", span));
                out.push(Token::new(TokenKind::ControlSeq(si_id), span));
                out.push(open_b);
                out.extend(a2);
                out.push(close_b);
                out.push(open_b);
                out.extend(au);
                out.push(close_b);
            }
            self.push_tokens(out);
        } else {
            let av = self.read_macro_arg();
            let au = self.read_macro_arg();
            let seq = self.build_si_qty_tokens(Some(&av), &au, span);
            self.push_tokens(seq);
        }
        None
    }

    pub(in crate::vm) fn si_tokens_have_non_ot1_unit(&self, u_toks: &[Token]) -> bool {
        u_toks.iter().any(|t| match t.kind {
            TokenKind::ControlSeq(id) => matches!(self.interner.resolve(id), "angstrom" | "micro"),
            TokenKind::Char { ch, .. } => matches!(ch, '\u{00c5}' | '\u{00b5}' | '\u{03bc}'),
            _ => false,
        })
    }

    pub(in crate::vm) fn build_si_qty_tokens(
        &mut self,
        val_toks: Option<&[Token]>,
        unit_toks: &[Token],
        span: SourceSpan,
    ) -> Vec<Token> {
        let mut out = Vec::new();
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
        if let Some(vt) = val_toks {
            let num_id = self.interner.intern("num");
            out.push(Token::new(TokenKind::ControlSeq(num_id), span));
            out.push(open_b);
            out.extend_from_slice(vt);
            out.push(close_b);
        }
        if unit_toks.is_empty() {
            return out;
        }
        let unit_preview = self.format_si_unit_tokens(unit_toks);
        if val_toks.is_some() && !unit_preview.is_empty() && unit_preview != "\u{00b0}" {
            out.extend(self.tokenize_tex_snippet("\\penalty 10000\\kern 0.16667em ", span));
        }
        // Build unit tokens preserving exact `\AA` (7.50pt) and TS1 `\textmu` (5.55pt, depth 1.94pt)
        let mut per = false;
        let mut need_sep = false;
        let mut i = 0usize;
        while i < unit_toks.len() {
            let tok = unit_toks[i];
            i += 1;
            match tok.kind {
                TokenKind::Char {
                    cat: CatCode::Space,
                    ..
                } => {}
                TokenKind::Char { ch: '.' | '~', .. } => {
                    need_sep = true;
                }
                TokenKind::Char { ch: '\u{00c5}', .. } => {
                    if need_sep {
                        out.extend(self.tokenize_tex_snippet("\\,", span));
                        need_sep = false;
                    }
                    out.push(Token::new(
                        TokenKind::ControlSeq(self.interner.intern("AA")),
                        span,
                    ));
                }
                TokenKind::Char {
                    ch: '\u{00b5}' | '\u{03bc}',
                    ..
                } => {
                    if need_sep {
                        out.extend(self.tokenize_tex_snippet("\\,", span));
                        need_sep = false;
                    }
                    out.push(Token::new(
                        TokenKind::ControlSeq(self.interner.intern("textmu")),
                        span,
                    ));
                }
                TokenKind::Char { ch, .. } => {
                    out.extend(Self::str_to_other_tokens(&ch.to_string(), span));
                }
                TokenKind::ControlSeq(id) => {
                    let name = self.interner.resolve(id).to_string();
                    match name.as_str() {
                        "per" => {
                            per = true;
                        }
                        "squared" => {
                            out.extend(self.tokenize_tex_snippet("$^{2}$", span));
                        }
                        "cubed" => {
                            out.extend(self.tokenize_tex_snippet("$^{3}$", span));
                        }
                        "micro" => {
                            if need_sep {
                                out.extend(self.tokenize_tex_snippet("\\,", span));
                                need_sep = false;
                            }
                            out.push(Token::new(
                                TokenKind::ControlSeq(self.interner.intern("textmu")),
                                span,
                            ));
                        }
                        "angstrom" => {
                            if need_sep {
                                out.extend(self.tokenize_tex_snippet("\\,", span));
                            }
                            out.push(Token::new(
                                TokenKind::ControlSeq(self.interner.intern("AA")),
                                span,
                            ));
                            if per {
                                out.extend(self.tokenize_tex_snippet("$^{-1}$", span));
                                per = false;
                            }
                            need_sep = true;
                        }
                        "celsius" | "degreeCelsius" => {
                            if need_sep {
                                out.extend(self.tokenize_tex_snippet("\\,", span));
                            }
                            out.extend(self.tokenize_tex_snippet("${}^{\\circ}\\mathrm{C}$", span));
                            need_sep = true;
                        }
                        "degree" => {
                            out.extend(self.tokenize_tex_snippet("${}^{\\circ}$", span));
                        }
                        "percent" | "%" => {
                            out.push(Token::new(
                                TokenKind::ControlSeq(self.interner.intern("%")),
                                span,
                            ));
                        }
                        _ => {
                            let single = [tok];
                            let s = self.format_si_unit_tokens(&single);
                            let is_prefix = matches!(
                                name.as_str(),
                                "yocto"
                                    | "zepto"
                                    | "atto"
                                    | "femto"
                                    | "pico"
                                    | "nano"
                                    | "milli"
                                    | "centi"
                                    | "deci"
                                    | "deca"
                                    | "deka"
                                    | "hecto"
                                    | "kilo"
                                    | "mega"
                                    | "giga"
                                    | "tera"
                                    | "peta"
                                    | "exa"
                                    | "zetta"
                                    | "yotta"
                            );
                            if need_sep && !s.is_empty() {
                                out.extend(self.tokenize_tex_snippet("\\,", span));
                                need_sep = false;
                            }
                            if !s.is_empty() {
                                if s.chars().all(|c| c.is_ascii_alphanumeric()) {
                                    let mut pwr = String::new();
                                    if per && !is_prefix {
                                        if i < unit_toks.len() {
                                            if let TokenKind::ControlSeq(nid) = unit_toks[i].kind {
                                                let nn = self.interner.resolve(nid);
                                                if nn == "squared" {
                                                    pwr = String::from("^{-2}");
                                                    i += 1;
                                                } else if nn == "cubed" {
                                                    pwr = String::from("^{-3}");
                                                    i += 1;
                                                } else {
                                                    pwr = String::from("^{-1}");
                                                }
                                            } else {
                                                pwr = String::from("^{-1}");
                                            }
                                        } else {
                                            pwr = String::from("^{-1}");
                                        }
                                        per = false;
                                    }
                                    out.extend(
                                        self.tokenize_tex_snippet(&format!("$\\mathrm{{{s}}}{pwr}$"), span),
                                    );
                                } else {
                                    out.extend(Self::str_to_other_tokens(&s, span));
                                }
                                if !is_prefix {
                                    need_sep = true;
                                }
                            }
                        }
                    }
                }
                TokenKind::ParamSlot(_) => {}
            }
        }
        out
    }

    /// `dispatch_primitive` for `PrimId::BibMeta`.
    pub(in crate::vm) fn prim_bib_meta(&mut self, cs_id: CsId, span: SourceSpan) -> Option<StomachCommand> {
        let name = self.bound_prim_name(cs_id).to_string();
        match name.as_str() {
            "bibpunct" => {
                let _ = self.try_read_bracket_tokens();
                for _ in 0..6 {
                    let _ = self.read_macro_arg();
                }
                self.approximate(span, "\\bibpunct: citation punctuation settings ignored");
            }
            "urldef" => {
                let cmd_toks = self.read_macro_arg();
                let _url_cs = self.next_raw_token();
                let target = self.read_verbatim_url_arg(true);
                for t in cmd_toks {
                    if let Some(id) = self.token_to_definable_cs(t) {
                        let cname = self.interner.resolve(id).to_string();
                        self.define_simple_macro(
                            &cname,
                            0,
                            &format!("\\texttt{{{}}}", target.replace('%', "\\%")),
                            span,
                        );
                        break;
                    }
                }
            }
            "fancypagestyle" | "newrefformat" => {
                let _ = self.read_macro_arg();
                let _ = self.read_macro_arg();
                self.approximate(span, format!("\\{name}: ignored"));
            }
            "titleformat" => {
                let _ = self.consume_optional_star();
                let _cmd = self.read_macro_arg();
                if self.consume_optional_star() {
                    let _fmt = self.read_macro_arg();
                } else {
                    let _shape = self.try_read_bracket_tokens();
                    let _fmt = self.read_macro_arg();
                    if self.peek_is_begin_group() {
                        let _label = self.read_macro_arg();
                    }
                    if self.peek_is_begin_group() {
                        let _sep = self.read_macro_arg();
                    }
                    if self.peek_is_begin_group() {
                        let _before = self.read_macro_arg();
                    }
                    let _after = self.try_read_bracket_tokens();
                }
                self.approximate(span, "\\titleformat: heading format ignored");
            }
            "titlespacing" => {
                let _ = self.consume_optional_star();
                for _ in 0..4 {
                    if self.peek_is_begin_group() {
                        let _ = self.read_macro_arg();
                    }
                }
                let _ = self.try_read_bracket_tokens();
                self.approximate(span, "\\titlespacing: heading spacing ignored");
            }
            "printbibliography" => {
                let _ = self.try_read_bracket_tokens();
                self.approximate(span, "\\printbibliography: biblatex bibliography not generated");
            }
            "makeindex" | "printindex" | "linenumbers" | "nolinenumbers" => {
                let _ = self.try_read_bracket_tokens();
                match name.as_str() {
                    "printindex" => self.approximate(span, "\\printindex: index not generated"),
                    "linenumbers" => self.approximate(span, "\\linenumbers: line numbers not printed"),
                    _ => {}
                }
            }
            "modulolinenumbers" => {
                let _ = self.try_read_bracket_tokens();
            }
            "tikzstyle" => {
                let sname_toks = self.read_macro_arg();
                let sname = self.tokens_to_plain_text(&sname_toks).trim().to_string();
                self.consume_optional_equals();
                let val_toks = self
                    .try_read_bracket_tokens()
                    .unwrap_or_else(|| self.read_macro_arg());
                let val_s = self.tokens_to_serialized_tex(&val_toks);
                if !sname.is_empty() {
                    self.append_preamble_tikz_style(&format!("{sname}/.style={{{val_s}}}"), span);
                }
            }
            _ => {
                let _ = self.try_read_bracket_tokens();
                let _ = self.read_macro_arg();
                if name == "setcitestyle" {
                    self.approximate(span, "\\setcitestyle: citation style ignored");
                }
            }
        }
        None
    }

    pub(in crate::vm) fn handle_wave3_bib_astro_cmd(
        &mut self,
        cs_id: CsId,
        span: SourceSpan,
    ) -> Option<StomachCommand> {
        let name = self.bound_prim_name(cs_id).to_string();
        match name.as_str() {
            "biboptions"
            | "citestyle"
            | "shortcites"
            | "mciteSetBstSublistMode"
            | "mciteSetBstMaxWidthForm"
            | "mcitedefaultmidpunct"
            | "mcitedefaultseppunct"
            | "mcitedefaultendpunct" => {
                let _ = self.read_macro_arg();
                if matches!(name.as_str(), "biboptions" | "citestyle") {
                    self.approximate(span, format!("\\{name}: citation style ignored"));
                }
            }
            "mciteSetBstMidEndSepPunct" => {
                let _ = self.read_macro_arg();
                let _ = self.read_macro_arg();
                let _ = self.read_macro_arg();
            }
            "defcitealias" => {
                let key = self.read_braced_or_word_text();
                let alias = self.read_braced_or_word_text();
                let kt = key.trim().to_string();
                if !kt.is_empty() {
                    self.citation_labels.insert(kt, alias.trim().to_string());
                }
            }
            "citetalias" | "citeA" | "citetads" => {
                let ct_id = self.interner.intern("citet");
                return self.dispatch_primitive(PrimId::CiteT, ct_id, span);
            }
            "citepalias" | "yrcite" | "citeyearNP" | "citeNP" | "citepads" | "citeads" => {
                let c_id = self.interner.intern("cite");
                return self.dispatch_primitive(PrimId::Cite, c_id, span);
            }
            "harvarditem" => {
                let _abbr = self.try_read_bracket_tokens();
                let full = self.read_braced_or_word_text();
                let year = self.read_braced_or_word_text();
                let key = self.read_braced_or_word_text();
                let kt = key.trim().to_string();
                let next_id = self.citations.len() + 1;
                let id = *self.citations.entry(kt.clone()).or_insert(next_id);
                let clean_lbl = format!("{} ({})", full.trim(), year.trim());
                self.citation_labels.insert(kt.clone(), clean_lbl);
                let marker = format!("[{id}]");
                return Some(StomachCommand::ListItem {
                    marker,
                    indent: Scaled::from_pt_f64(24.0),
                    dest: Some(format!("cite:{kt}")),
                    span,
                });
            }
            "harvardand" => self.push_tokens(Self::str_to_other_tokens("and", span)),
            "harvardyearleft" => self.push_tokens(Self::str_to_other_tokens("(", span)),
            "harvardyearright" => self.push_tokens(Self::str_to_other_tokens(")", span)),
            "bysame" => self.push_tex_snippet("---", span),
            "bibinfo" | "bibfield" => {
                let _field = self.read_macro_arg();
                let content = self.read_macro_arg();
                self.push_tokens(content);
            }
            "EndOfBibitem" | "bsp" => {}
            "newauthor" => self.push_tex_snippet("\\par\\noindent ", span),
            "bib" => {
                let _ = self.consume_optional_star();
                let key = self.read_braced_or_word_text();
                let _btype = self.read_braced_or_word_text();
                let kv_toks = self.read_macro_arg();
                let kt = key.trim().to_string();
                let next_id = self.citations.len() + 1;
                let id = *self.citations.entry(kt.clone()).or_insert(next_id);
                let mut parts: Vec<Vec<Token>> = Vec::new();
                let mut i = 0usize;
                while i < kv_toks.len() {
                    if self.is_begin_group_token(&kv_toks[i]) {
                        i += 1;
                        let start = i;
                        let mut d = 1i32;
                        while i < kv_toks.len() && d > 0 {
                            if self.is_begin_group_token(&kv_toks[i]) {
                                d += 1;
                            } else if self.is_end_group_token(&kv_toks[i]) {
                                d -= 1;
                            }
                            i += 1;
                        }
                        let inner = &kv_toks[start..i.saturating_sub(1)];
                        if !inner.is_empty()
                            && !inner
                                .iter()
                                .any(|t| matches!(t.kind, TokenKind::Char { ch: '=', .. }))
                        {
                            parts.push(inner.to_vec());
                        }
                    } else {
                        i += 1;
                    }
                }
                let mut formatted = Vec::new();
                for (idx, p) in parts.into_iter().enumerate() {
                    if idx > 0 {
                        formatted.extend(Self::str_to_other_tokens(", ", span));
                    }
                    formatted.extend(p);
                }
                formatted.extend(self.tokenize_tex_snippet(".\\par", span));
                self.push_tokens(formatted);
                return Some(StomachCommand::ListItem {
                    marker: format!("[{id}]"),
                    indent: Scaled::from_pt_f64(24.0),
                    dest: Some(format!("cite:{kt}")),
                    span,
                });
            }
            "ion" => {
                let elem = self.read_braced_or_word_text();
                let stage = self.read_braced_or_word_text();
                let st_s = if let Ok(n) = stage.trim().parse::<i32>() {
                    Self::to_roman_lower(n).to_ascii_uppercase()
                } else {
                    stage.trim().to_ascii_uppercase()
                };
                self.in_hmode_hint = true;
                self.push_tex_snippet(&format!("{}\\,{{\\small {st_s}}}", elem.trim()), span);
            }
            "fdg" => {
                self.in_hmode_hint = true;
                self.push_scantokens_str(".$^\\circ$", span);
            }
            "farcm" => {
                self.in_hmode_hint = true;
                self.push_scantokens_str(".$'$", span);
            }
            "farcs" => {
                self.in_hmode_hint = true;
                self.push_scantokens_str(".$''$", span);
            }
            "fs" | "fd" | "fh" | "fm" => {
                let ch = &name[1..];
                self.in_hmode_hint = true;
                self.push_scantokens_str(&format!(".$^{{\\mathrm{{{ch}}}}}$"), span);
            }
            "micron" => {
                self.in_hmode_hint = true;
                self.push_scantokens_str("$\\mu$m", span);
            }
            _ => {}
        }
        None
    }

    pub(crate) fn format_mhchem_tokens(&self, raw: &[Token]) -> String {
        let serialized = self.tokens_to_serialized_tex(raw);
        let mut out = String::with_capacity(serialized.len() + 16);
        let bytes = serialized.as_bytes();
        let mut i = 0usize;
        while i < bytes.len() {
            if serialized[i..].starts_with("<=>") {
                out.push_str(" \\rightleftharpoons ");
                i += 3;
                continue;
            }
            if serialized[i..].starts_with("<->") {
                out.push_str(" \\leftrightarrow ");
                i += 3;
                continue;
            }
            if serialized[i..].starts_with("->") {
                out.push_str(" \\rightarrow ");
                i += 2;
                continue;
            }
            if serialized[i..].starts_with("<-") {
                out.push_str(" \\leftarrow ");
                i += 2;
                continue;
            }
            let ch = serialized[i..].chars().next().unwrap();
            let ch_len = ch.len_utf8();
            if ch == '\\' {
                out.push('\\');
                i += 1;
                while i < bytes.len() && bytes[i].is_ascii_alphabetic() {
                    out.push(bytes[i] as char);
                    i += 1;
                }
                if i < bytes.len() && !bytes[i].is_ascii_alphabetic() && out.ends_with('\\') {
                    let c2 = serialized[i..].chars().next().unwrap();
                    out.push(c2);
                    i += c2.len_utf8();
                }
                continue;
            }
            if ch.is_ascii_alphabetic() {
                let start = i;
                while i < bytes.len() && bytes[i].is_ascii_alphabetic() {
                    i += 1;
                }
                out.push_str("\\mathrm{");
                out.push_str(&serialized[start..i]);
                out.push('}');
                if i < bytes.len() && bytes[i].is_ascii_digit() {
                    let dstart = i;
                    while i < bytes.len() && bytes[i].is_ascii_digit() {
                        i += 1;
                    }
                    out.push_str("_{");
                    out.push_str(&serialized[dstart..i]);
                    out.push('}');
                }
                continue;
            }
            if ch == '^' && i + 1 < bytes.len() && bytes[i + 1] != b'{' {
                i += 1;
                let cstart = i;
                while i < bytes.len() && (bytes[i].is_ascii_digit() || matches!(bytes[i], b'+' | b'-')) {
                    i += 1;
                }
                if i > cstart {
                    out.push_str("^{");
                    out.push_str(&serialized[cstart..i]);
                    out.push('}');
                } else {
                    out.push('^');
                }
                continue;
            }
            out.push(ch);
            i += ch_len;
        }
        out
    }

    pub(in crate::vm) fn handle_wave4_chem_ref_link_cmd(
        &mut self,
        cs_id: CsId,
        span: SourceSpan,
    ) -> Option<StomachCommand> {
        let name = self.bound_prim_name(cs_id).to_string();
        match name.as_str() {
            "ce" => {
                let raw = self.read_macro_arg();
                let tex = self.format_mhchem_tokens(&raw);
                self.in_hmode_hint = true;
                self.push_tex_snippet(&format!("${tex}$"), span);
            }
            "hyperlink" => {
                let dest = self.read_braced_or_word_text();
                let text = self.read_braced_or_word_text();
                if self.hyperref_cfg.enabled {
                    return self.emit_hyperlink_with_text(
                        LinkTarget::InternalDest(format!("target:{}", dest.trim())),
                        &text,
                        self.hyperref_cfg.link_rgba,
                        false,
                        span,
                    );
                }
                self.push_tokens(Self::str_to_other_tokens(&text, span));
            }
            "hypertarget" => {
                let dest = self.read_braced_or_word_text();
                let text_toks = self.read_macro_arg();
                self.push_tokens(text_toks);
                return Some(StomachCommand::AnchorDest {
                    name: format!("target:{}", dest.trim()),
                });
            }
            "prettyref" | "aref" => {
                let key = self.read_braced_or_word_text();
                let kt = key.trim();
                let resolved = self
                    .labels
                    .get(kt)
                    .cloned()
                    .unwrap_or_else(|| String::from("??"));
                let kind = self
                    .label_kinds
                    .get(kt)
                    .cloned()
                    .unwrap_or_else(|| Self::infer_kind_from_label_prefix(kt));
                let formatted = if kind == "Equation" {
                    format!("({resolved})")
                } else {
                    format!("{kind} {resolved}")
                };
                if self.hyperref_cfg.enabled {
                    return self.emit_hyperlink_with_text(
                        LinkTarget::InternalDest(format!("label:{kt}")),
                        &formatted,
                        self.hyperref_cfg.link_rgba,
                        false,
                        span,
                    );
                }
                self.push_tokens(Self::str_to_other_tokens(&formatted, span));
            }
            "crefformat" | "Crefformat" | "crefrangeformat" | "Crefrangeformat" | "crefalias"
            | "labelformat" => {
                let _ = self.read_macro_arg();
                let _ = self.read_macro_arg();
                self.approximate(span, format!("\\{name}: reference format ignored"));
            }
            "crefmultiformat" | "Crefmultiformat" => {
                for _ in 0..5 {
                    let _ = self.read_macro_arg();
                }
                self.approximate(span, format!("\\{name}: reference format ignored"));
            }
            "pdfstringdefDisableCommands" => {
                let _ = self.read_macro_arg();
            }
            "pdftooltip" => {
                let body = self.read_macro_arg();
                let _tip = self.read_macro_arg();
                self.push_tokens(body);
            }
            "cites" | "parencite" | "citen" | "citeNS" => {
                let _ = self.consume_optional_star();
                let _ = self.try_read_bracket_tokens();
                let c_id = self.interner.intern("cite");
                return self.dispatch_primitive(PrimId::Cite, c_id, span);
            }
            "linkable" | "burl" => {
                let url_id = self.interner.intern("url");
                return self.dispatch_primitive(PrimId::Url, url_id, span);
            }
            _ => {}
        }
        None
    }

    pub(in crate::vm) fn eval_wave4_imsart_expand(&mut self, cs_id: CsId, span: SourceSpan) -> Vec<Token> {
        let name = self.bound_prim_name(cs_id).to_string();
        match name.as_str() {
            "printead" => {
                let star = self.consume_optional_star();
                let _ = self.try_read_bracket_tokens();
                let ids = self.read_braced_or_word_text();
                let mut emails = Vec::new();
                for raw_id in ids.split(',') {
                    let k = raw_id.trim();
                    if k.is_empty() {
                        continue;
                    }
                    let val = self
                        .interner
                        .lookup(&format!("__ftx_ead_{k}"))
                        .and_then(|mid_cs| match self.eqtb.cs(mid_cs) {
                            CsBinding::Macro(mid) => {
                                Some(self.tokens_to_plain_text(&self.macros.get(mid).body))
                            }
                            _ => None,
                        })
                        .unwrap_or_else(|| k.to_string());
                    emails.push(val);
                }
                let joined = emails.join(", ");
                let out = if star {
                    joined
                } else {
                    format!("E-mail: {joined}")
                };
                Self::str_to_other_tokens(&out, span)
            }
            "thanksmark" => {
                let _ = self.try_read_bracket_tokens();
                if self.peek_is_begin_group() {
                    let _ = self.read_macro_arg();
                }
                Vec::new()
            }
            _ => Vec::new(),
        }
    }

    pub(in crate::vm) fn handle_wave4_imsart_bib_cmd(
        &mut self,
        cs_id: CsId,
        span: SourceSpan,
    ) -> Option<StomachCommand> {
        let name = self.bound_prim_name(cs_id).to_string();
        match name.as_str() {
            "printead" | "thanksmark" => {
                let toks = self.eval_wave4_imsart_expand(cs_id, span);
                if !toks.is_empty() {
                    self.in_hmode_hint = true;
                    self.push_tokens(toks);
                }
            }
            "setattribute" => {
                for _ in 0..3 {
                    let _ = self.read_macro_arg();
                }
            }
            "arxiv" | "sname" | "stitle" | "sdescription" | "sdatatype" | "sfilename" => {
                let _ = self.try_read_bracket_tokens();
                let _ = self.read_macro_arg();
            }
            "slink" => {
                let _ = self.try_read_raw_lstlisting_brackets();
                let _ = self.read_verbatim_url_arg(false);
            }
            "bauthor" | "beditor" | "bsnm" | "bfnm" | "binits" | "bparticle" | "bsuffix"
            | "bseries" | "bvolume" | "byear" | "bpages" | "bdoi" | "bmrnumber" | "banumber"
            | "bnote" | "bpublisher" | "blocation" | "bedition" | "baddress" | "bchapter"
            | "bcomment" | "bhowpublished" | "bissn" | "bisbn" | "showDOI" | "showURL"
            | "shownote" | "showarticletitle" => {
                let body = self.read_macro_arg();
                let mut out = body;
                out.extend(Self::str_to_other_tokens(" ", span));
                self.push_tokens(out);
            }
            "btitle" | "bjournal" => {
                let body = self.read_macro_arg();
                let mut out = self.tokenize_tex_snippet("\\emph{", span);
                out.extend(body);
                out.extend(self.tokenize_tex_snippet("} ", span));
                self.push_tokens(out);
            }
            "showISBNx" | "showISBNxiii" | "showISSN" | "showLCCN" | "showCODEN" => {
                let _ = self.read_macro_arg();
            }
            "showeprint" => {
                let _ = self.try_read_bracket_tokens();
                let id = self.read_braced_or_word_text();
                self.push_tokens(Self::str_to_other_tokens(
                    &format!("arXiv:{}", id.trim()),
                    span,
                ));
            }
            "bbook" | "barticle" | "bincollection" | "binproceedings" | "bmisc" | "endbarticle"
            | "endbbook" | "endbincollection" | "endbinproceedings" | "endbmisc"
            | "endbibitem" => {}
            _ => {}
        }
        None
    }

    pub(in crate::vm) fn handle_wave4_acm_apacite_cmd(
        &mut self,
        cs_id: CsId,
        span: SourceSpan,
    ) -> Option<StomachCommand> {
        let name = self.bound_prim_name(cs_id).to_string();
        match name.as_str() {
            "acmNumber" | "acmVolume" | "acmArticle" | "acmMonth" | "acmJournal" | "acmformat"
            | "startPage" | "department" | "teaser" | "orcidA" | "orcidB" | "orcidC"
            | "APACinsertmetastar" | "PrintBackRefs" | "mcitemaxwidthsubitemform" | "doinum"
            | "jyear" | "issue" | "issuenum" | "artmonth" | "copyrtyr" | "toappear" => {
                let _ = self.try_read_bracket_tokens();
                let _ = self.read_macro_arg();
                if name == "mcitemaxwidthsubitemform" {
                    let _ = self.read_macro_arg();
                } else if name == "teaser" {
                    self.approximate(span, "\\teaser: spanning teaser figure dropped");
                }
            }
            "copyrightinfo" | "slugger" => {
                let _ = self.read_macro_arg();
                let _ = self.read_macro_arg();
                if name == "slugger" {
                    for _ in 0..5 {
                        if self.peek_is_begin_group() {
                            let _ = self.read_macro_arg();
                        }
                    }
                }
            }
            "mciteSetBstSublistLabelBeginEnd" => {
                for _ in 0..3 {
                    let _ = self.read_macro_arg();
                }
            }
            "mciteBstWouldAddEndPuncttrue" | "mciteBstWouldAddEndPunctfalse" | "CurrentBib" => {}
            "authors" => {
                let txt = self.read_braced_or_word_text();
                if !txt.trim().is_empty() {
                    self.author_text = txt;
                }
            }
            "BBA" | "BBAA" => self.push_tokens(Self::str_to_other_tokens("&", span)),
            "BBAB" => self.push_tokens(Self::str_to_other_tokens("and", span)),
            "BBOQ" => self.push_tokens(Self::str_to_other_tokens("\u{201C}", span)),
            "BBCQ" => self.push_tokens(Self::str_to_other_tokens("\u{201D}", span)),
            "BBOP" => self.push_tokens(Self::str_to_other_tokens("(", span)),
            "BBCP" => self.push_tokens(Self::str_to_other_tokens(")", span)),
            "BCBT" | "BCBL" => self.push_tokens(Self::str_to_other_tokens(",", span)),
            "BPBI" => self.push_tokens(Self::str_to_other_tokens(". ", span)),
            "BHBI" => self.push_tokens(Self::str_to_other_tokens(".-", span)),
            "APACyear" | "APACrefauth" => {
                let body = self.read_macro_arg();
                self.push_tokens(body);
            }
            "APACrefYearMonthDay" => {
                let yr = self.read_braced_or_word_text();
                let _m = self.read_macro_arg();
                let _d = self.read_macro_arg();
                if !yr.trim().is_empty() {
                    self.push_tokens(Self::str_to_other_tokens(&format!("({})", yr.trim()), span));
                }
            }
            "APACrefatitle" | "APACrefbtitle" => {
                let _a = self.read_macro_arg();
                let b = self.read_macro_arg();
                if name == "APACrefbtitle" {
                    let mut out = self.tokenize_tex_snippet("\\emph{", span);
                    out.extend(b);
                    out.extend(self.tokenize_tex_snippet("}", span));
                    self.push_tokens(out);
                } else {
                    self.push_tokens(b);
                }
            }
            "APACjournalVolNumPages" => {
                let j = self.read_macro_arg();
                let v = self.read_braced_or_word_text();
                let _n = self.read_macro_arg();
                let p = self.read_braced_or_word_text();
                let mut out = self.tokenize_tex_snippet("\\emph{", span);
                out.extend(j);
                out.extend(self.tokenize_tex_snippet("}", span));
                if !v.trim().is_empty() {
                    out.extend(Self::str_to_other_tokens(&format!(", {}", v.trim()), span));
                }
                if !p.trim().is_empty() {
                    out.extend(Self::str_to_other_tokens(&format!(", {}", p.trim()), span));
                }
                self.push_tokens(out);
            }
            "APACaddressPublisher" => {
                let _a = self.read_macro_arg();
                let p = self.read_macro_arg();
                self.push_tokens(p);
            }
            _ => {}
        }
        None
    }

    pub(in crate::vm) fn apply_hypersetup_str(&mut self, cfg: &str) {
        for kv in cfg.split(',') {
            let item = kv.trim();
            if item == "colorlinks" {
                self.hyperref_cfg.colorlinks = true;
                continue;
            }
            if let Some((k_raw, v_raw)) = item.split_once('=') {
                let k = k_raw.trim();
                let v = v_raw.trim().trim_matches(|c| c == '{' || c == '}');
                match k {
                    "colorlinks" => {
                        self.hyperref_cfg.colorlinks = v != "false";
                    }
                    "linkcolor" => {
                        self.hyperref_cfg.link_rgba = self.color_palette.resolve(v);
                    }
                    "citecolor" => {
                        self.hyperref_cfg.cite_rgba = self.color_palette.resolve(v);
                    }
                    "urlcolor" | "filecolor" => {
                        self.hyperref_cfg.url_rgba = self.color_palette.resolve(v);
                    }
                    "allcolors" => {
                        let c = self.color_palette.resolve(v);
                        self.hyperref_cfg.link_rgba = c;
                        self.hyperref_cfg.cite_rgba = c;
                        self.hyperref_cfg.url_rgba = c;
                    }
                    _ => {}
                }
            }
        }
    }

    pub(in crate::vm) fn emit_hyperlink_with_text(
        &mut self,
        target: LinkTarget,
        text: &str,
        color_rgba: u32,
        typewriter: bool,
        span: SourceSpan,
    ) -> Option<StomachCommand> {
        let end_id = self.interner.intern("__ferritex_endlink");
        let mut seq = Vec::with_capacity(text.len() + 10);
        seq.push(Token::new(
            TokenKind::Char {
                ch: '{',
                cat: CatCode::BeginGroup,
            },
            span,
        ));
        if typewriter {
            let tt_id = self.interner.intern("ttfamily");
            seq.push(Token::new(TokenKind::ControlSeq(tt_id), span));
        }
        if self.hyperref_cfg.colorlinks {
            let color_id = self.interner.intern("color");
            let hex = format!(
                "#{:02x}{:02x}{:02x}",
                (color_rgba >> 24) & 0xff,
                (color_rgba >> 16) & 0xff,
                (color_rgba >> 8) & 0xff
            );
            seq.push(Token::new(TokenKind::ControlSeq(color_id), span));
            seq.push(Token::new(
                TokenKind::Char {
                    ch: '{',
                    cat: CatCode::BeginGroup,
                },
                span,
            ));
            seq.extend(Self::str_to_other_tokens(&hex, span));
            seq.push(Token::new(
                TokenKind::Char {
                    ch: '}',
                    cat: CatCode::EndGroup,
                },
                span,
            ));
        }
        for ch in text.chars() {
            let cat = if ch == ' ' {
                CatCode::Space
            } else {
                CatCode::Other
            };
            seq.push(Token::new(TokenKind::Char { ch, cat }, span));
        }
        seq.push(Token::new(
            TokenKind::Char {
                ch: '}',
                cat: CatCode::EndGroup,
            },
            span,
        ));
        seq.push(Token::new(TokenKind::ControlSeq(end_id), span));
        self.push_tokens(seq);
        self.in_hmode_hint = true;

        let border = if self.hyperref_cfg.colorlinks {
            None
        } else {
            Some(color_rgba)
        };
        let target = match target {
            LinkTarget::ExternalUrl(mut u) => {
                if u.len() > 2048 {
                    u.truncate(u.floor_char_boundary(2048));
                }
                LinkTarget::ExternalUrl(u)
            }
            other => other,
        };
        Some(StomachCommand::StartLink {
            target,
            border_rgba: border,
            span,
        })
    }

    pub(in crate::vm) fn infer_kind_from_label_prefix(key: &str) -> String {
        let lower = key.to_ascii_lowercase();
        if lower.starts_with("sec:") || lower.starts_with("subsec:") {
            String::from("Section")
        } else if lower.starts_with("fig:") || lower.starts_with("subfig:") {
            String::from("Figure")
        } else if lower.starts_with("tab:") {
            String::from("Table")
        } else if lower.starts_with("eq:") || lower.starts_with("eqn:") {
            String::from("Equation")
        } else if lower.starts_with("lem:") {
            String::from("Lemma")
        } else if lower.starts_with("def:") || lower.starts_with("defn:") {
            String::from("Definition")
        } else if lower.starts_with("cor:") {
            String::from("Corollary")
        } else if lower.starts_with("alg:") {
            String::from("Algorithm")
        } else if lower.starts_with("app:") {
            String::from("Appendix")
        } else if lower.starts_with("lst:") || lower.starts_with("code:") {
            String::from("Listing")
        } else {
            String::from("Theorem")
        }
    }

    pub(in crate::vm) fn format_cleveref(&self, keys_raw: &str, capitalize: bool) -> (String, Option<String>) {
        let keys: Vec<&str> = keys_raw
            .split(',')
            .map(|k| k.trim())
            .filter(|k| !k.is_empty())
            .collect();
        if keys.is_empty() {
            return (String::from("??"), None);
        }
        let first_key = Some(keys[0].to_string());
        let kind_of = |k: &str| -> String {
            self.label_kinds
                .get(k)
                .cloned()
                .unwrap_or_else(|| Self::infer_kind_from_label_prefix(k))
        };
        let kind = kind_of(keys[0]);
        // Support heterogeneous `\Cref{alg:vqe,lst:kernel,app:bounds}` ("Algorithm 1, Listing 1, and Appendix A")
        if keys.len() > 1 && keys.iter().any(|k| kind_of(k) != kind) {
            let parts: Vec<String> = keys
                .iter()
                .map(|k| self.format_cleveref(k, capitalize).0)
                .collect();
            let joined = match parts.len() {
                2 => format!("{} and {}", parts[0], parts[1]),
                _ => format!(
                    "{}, and {}",
                    parts[..parts.len() - 1].join(", "),
                    parts[parts.len() - 1]
                ),
            };
            return (joined, first_key);
        }

        let plural = keys.len() > 1;
        let base_word = match (kind.as_str(), capitalize, plural) {
            ("Equation", true, false) => "Equation",
            ("Equation", true, true) => "Equations",
            ("Equation", false, false) => "eq.",
            ("Equation", false, true) => "eqs.",
            ("Figure", true, false) => "Figure",
            ("Figure", true, true) => "Figures",
            ("Figure", false, false) => "fig.",
            ("Figure", false, true) => "figs.",
            ("Table", true, false) => "Table",
            ("Table", true, true) => "Tables",
            ("Table", false, false) => "table",
            ("Table", false, true) => "tables",
            ("Section", true, false) => "Section",
            ("Section", true, true) => "Sections",
            ("Section", false, false) => "section",
            ("Section", false, true) => "sections",
            (other, true, false) => other,
            (other, true, true) => {
                if other.ends_with('y') {
                    return (
                        format!(
                            "{}ies {}",
                            &other[..other.len() - 1],
                            self.join_ref_numbers(&keys, false)
                        ),
                        first_key,
                    );
                }
                return (
                    format!("{other}s {}", self.join_ref_numbers(&keys, false)),
                    first_key,
                );
            }
            (other, false, false) => {
                return (
                    format!(
                        "{} {}",
                        other.to_ascii_lowercase(),
                        self.join_ref_numbers(&keys, false)
                    ),
                    first_key,
                );
            }
            (other, false, true) => {
                return (
                    format!(
                        "{}s {}",
                        other.to_ascii_lowercase(),
                        self.join_ref_numbers(&keys, false)
                    ),
                    first_key,
                );
            }
        };

        let is_eq = kind == "Equation";
        let nums = self.join_ref_numbers(&keys, is_eq);
        (format!("{base_word} {nums}"), first_key)
    }

    pub(in crate::vm) fn join_ref_numbers(&self, keys: &[&str], parens: bool) -> String {
        let fmt_one = |k: &str| -> String {
            let v = self
                .labels
                .get(k)
                .cloned()
                .unwrap_or_else(|| String::from("??"));
            if parens {
                format!("({v})")
            } else {
                v
            }
        };
        match keys.len() {
            0 => String::new(),
            1 => fmt_one(keys[0]),
            2 => format!("{} and {}", fmt_one(keys[0]), fmt_one(keys[1])),
            _ => {
                let head: Vec<String> = keys[..keys.len() - 1].iter().map(|k| fmt_one(k)).collect();
                format!("{}, and {}", head.join(", "), fmt_one(keys[keys.len() - 1]))
            }
        }
    }

    pub(in crate::vm) fn format_si_number_tex(raw: &str) -> String {
        let s = raw.trim().replace("+-", "\\pm ");
        if let Some(e_idx) = s.find(|c| c == 'e' || c == 'E') {
            let mantissa = s[..e_idx].trim();
            let exp = s[e_idx + 1..].trim();
            if !mantissa.is_empty() && !exp.is_empty() {
                let clean_exp = exp.strip_prefix('+').unwrap_or(exp);
                return format!("${mantissa} \\times 10^{{{clean_exp}}}$");
            }
        }
        if s.contains("\\pm") {
            format!("${s}$")
        } else {
            s
        }
    }

    pub(in crate::vm) fn format_si_unit_tokens(&self, tokens: &[Token]) -> String {
        let mut out = String::new();
        let mut pending_per = false;
        for tok in tokens {
            match tok.kind {
                TokenKind::Char {
                    cat: CatCode::Space,
                    ..
                } => {}
                TokenKind::Char { ch: '.', .. } | TokenKind::Char { ch: '~', .. } => {
                    if !out.is_empty() && !out.ends_with('/') && !out.ends_with('\u{00b7}') {
                        out.push('\u{00b7}');
                    }
                }
                TokenKind::Char { ch, .. } => out.push(ch),
                TokenKind::ControlSeq(id) => {
                    let name = self.interner.resolve(id);
                    match name {
                        "per" => {
                            if !out.ends_with('/') {
                                out.push('/');
                            }
                            pending_per = true;
                        }
                        "squared" => out.push('\u{00b2}'),
                        "cubed" => out.push('\u{00b3}'),
                        "femto" => out.push('f'),
                        "pico" => out.push('p'),
                        "nano" => out.push('n'),
                        "micro" => out.push('\u{00b5}'),
                        "milli" => out.push('m'),
                        "centi" => out.push('c'),
                        "deci" => out.push('d'),
                        "kilo" => out.push('k'),
                        "mega" => out.push('M'),
                        "giga" => out.push('G'),
                        "tera" => out.push('T'),
                        "peta" => out.push('P'),
                        "second" | "seconds" => out.push('s'),
                        "meter" | "metre" => out.push('m'),
                        "gram" => out.push('g'),
                        "kilogram" => out.push_str("kg"),
                        "hertz" => out.push_str("Hz"),
                        "newton" => out.push('N'),
                        "pascal" => out.push_str("Pa"),
                        "joule" => out.push('J'),
                        "watt" => out.push('W'),
                        "coulomb" => out.push('C'),
                        "volt" => out.push('V'),
                        "farad" => out.push('F'),
                        "ohm" => out.push('\u{03a9}'),
                        "siemens" => out.push('S'),
                        "tesla" => out.push('T'),
                        "henry" => out.push('H'),
                        "kelvin" => out.push('K'),
                        "celsius" | "degreeCelsius" => out.push_str("\u{00b0}C"),
                        "degree" => out.push('\u{00b0}'),
                        "mole" => out.push_str("mol"),
                        "candela" => out.push_str("cd"),
                        "radian" => out.push_str("rad"),
                        "electronvolt" => out.push_str("eV"),
                        "decibel" => out.push_str("dB"),
                        "percent" | "%" => out.push('%'),
                        "byte" => out.push('B'),
                        "bit" => out.push('b'),
                        "ampere" => out.push('A'),
                        "bar" => out.push_str("bar"),
                        "liter" | "litre" => out.push('L'),
                        "angstrom" => out.push_str("\u{00c5}"),
                        other => {
                            let _ = pending_per;
                            out.push_str(other);
                        }
                    }
                }
                TokenKind::ParamSlot(_) => {}
            }
        }
        out
    }

    pub(in crate::vm) fn format_si_angle(raw: &str) -> String {
        let parts: Vec<&str> = raw.split(';').map(|s| s.trim()).collect();
        match parts.as_slice() {
            [d] => format!("{d}\u{00b0}"),
            [d, m] => format!("{d}\u{00b0}{m}'"),
            [d, m, s, ..] => format!("{d}\u{00b0}{m}'{s}\""),
            _ => format!("{}\u{00b0}", raw.trim()),
        }
    }

    pub(in crate::vm) fn extract_author_year_from_cite(
        key: &str,
        custom_lbl: Option<&str>,
        fallback_num: usize,
    ) -> (String, String) {
        if let Some(lbl) = custom_lbl {
            if let Some((a, rest)) = lbl.split_once('(') {
                let yr = rest.trim_end_matches(')').trim();
                if !a.trim().is_empty() && !yr.is_empty() {
                    return (a.trim().to_string(), yr.to_string());
                }
            }
            return (lbl.to_string(), fallback_num.to_string());
        }
        // Infer capitalized surname + 4-digit year from standard BibTeX keys like `vaswani2017attention` or `knuth1984tex`!
        let mut letters = String::new();
        let mut digits = String::new();
        for ch in key.chars() {
            if ch.is_ascii_alphabetic() && digits.is_empty() {
                letters.push(ch);
            } else if ch.is_ascii_digit() && digits.len() < 4 {
                digits.push(ch);
            } else if !digits.is_empty() {
                break;
            }
        }
        let author = if letters.is_empty() {
            String::from("Ref.")
        } else {
            let mut c = letters.chars();
            let cap = match c.next() {
                Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
                None => letters,
            };
            format!("{cap} et al.")
        };
        let year = if digits.len() == 4 {
            digits
        } else {
            fallback_num.to_string()
        };
        (author, year)
    }
}
