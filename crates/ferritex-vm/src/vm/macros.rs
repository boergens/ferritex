//! Macro calls and argument scanning (§389–§399), `\def` and `\newcommand` parameter texts and bodies.

use super::*;

impl<'a> TexVm<'a> {
    /// Expand a macro call: read the arguments and push the replacement text as a frame that
    /// is read in place (tex.web §389 macro_call). Returns no tokens (the frame is pushed);
    /// callers push the result as usual.
    pub(in crate::vm) fn instantiate_macro(&mut self, mdef: &Arc<MacroDef>, called: CsId, call_span: SourceSpan) -> Vec<Token> {
        let tracing = self.eqtb.count(CountReg::TRACING_MACROS) > 0;
        if tracing {
            // tex.web §401 Show the text of the macro being expanded.
            let sel = self.diagnostic_selector();
            let mut text = self.tokens_to_serialized_tex(&[Token::new(
                TokenKind::ControlSeq(called),
                call_span,
            )]);
            text.push_str(&self.macro_text(mdef));
            self.transcript.print_ln(sel);
            self.transcript.print(sel, &text);
            self.transcript.print_nl(sel, "");
        }
        let Some(args) = self.read_macro_args(mdef, called) else {
            return Vec::new();
        };
        if tracing {
            // §400: `#k<-argument`, at most 1000 characters of it.
            let sel = self.diagnostic_selector();
            for (k, arg) in args.iter().enumerate() {
                let mut shown = self.tokens_to_serialized_tex(arg);
                if shown.chars().count() > 1000 {
                    shown = shown.chars().take(1000).collect::<String>();
                    shown.push_str(&self.escape_prefix_str());
                    shown.push_str("ETC.");
                }
                self.transcript.print_nl(sel, &format!("#{}<-{shown}", k + 1));
                self.transcript.print_nl(sel, "");
            }
        }

        if !mdef.body.is_empty() {
            self.push_frame(InputFrame::Macro {
                def: Arc::clone(mdef),
                args,
                pos: 0,
                in_arg: None,
                span: call_span,
            });
        }
        Vec::new()
    }

    /// A macro's parameter text and body as `\meaning` shows them after `macro:` (§294).
    pub(in crate::vm) fn macro_text(&self, mdef: &MacroDef) -> String {
        let mut out = String::new();
        out.push_str(&self.tokens_to_serialized_tex(&mdef.prefix_tokens));
        for p_idx in 0..(mdef.param_count as usize) {
            out.push('#');
            out.push((b'1' + (p_idx as u8)) as char);
            if let Some(delim) = mdef.param_delimiters.get(p_idx) {
                out.push_str(&self.tokens_to_serialized_tex(delim));
            }
        }
        out.push_str("->");
        out.push_str(&self.tokens_to_serialized_tex(&mdef.body));
        out
    }

    /// Reads the arguments of a macro call (tex.web §389 macro_call) with scanner_status =
    /// matching; `None` when a runaway argument ended the call (§339, §396).
    pub(in crate::vm) fn read_macro_args(&mut self, mdef: &MacroDef, called: CsId) -> Option<Vec<Vec<Token>>> {
        let saved = self.scan_status;
        self.scan_status.status = ScannerStatus::Matching;
        self.scan_status.warning_index = Some(called);
        self.scan_status.aborted_call = false;
        let mut args = self.read_macro_args_inner(mdef);
        let aborted = self.scan_status.aborted_call;
        self.scan_status.status = saved.status;
        self.scan_status.warning_index = saved.warning_index;
        self.scan_status.aborted_call = saved.aborted_call;
        if aborted {
            for mut v in args.drain(..) {
                if self.token_vec_pool.len() < 512 && v.capacity() > 0 && v.capacity() <= 4096 {
                    v.clear();
                    self.token_vec_pool.push(v);
                }
            }
            if self.args_vec_pool.len() < 256 && args.capacity() > 0 && args.capacity() <= 16 {
                self.args_vec_pool.push(args);
            }
            None
        } else {
            Some(args)
        }
    }

    pub(in crate::vm) fn read_macro_args_inner(&mut self, mdef: &MacroDef) -> Vec<Vec<Token>> {
        // 1. Consume required `prefix_tokens` (e.g. `12` in `\def\if@12{}`)
        if !mdef.prefix_tokens.is_empty() {
            for expected in &mdef.prefix_tokens {
                if let Some(actual) = self.next_raw_token() {
                    let _ = (expected, actual);
                }
            }
        }

        // 2. Read macro arguments (`#1..#9`) supporting both undelimited and delimited templates
        if mdef.param_count == 0 {
            return Vec::new();
        }
        let mut args: Vec<Vec<Token>> = self
            .args_vec_pool
            .pop()
            .unwrap_or_else(|| Vec::with_capacity(mdef.param_count as usize));
        let mut start_idx = 0usize;
        if let Some(default_opt) = &mdef.optional_default {
            if let Some(opt_tokens) = self.try_read_bracket_tokens() {
                args.push(opt_tokens);
            } else {
                let mut v = self.pooled_token_vec();
                v.extend_from_slice(default_opt);
                args.push(v);
            }
            start_idx = 1;
        }
        for p_idx in start_idx..(mdef.param_count as usize) {
            let delim = mdef
                .param_delimiters
                .get(p_idx)
                .map(|v| v.as_slice())
                .unwrap_or(&[]);
            if delim.is_empty() {
                args.push(self.read_macro_arg());
            } else {
                args.push(self.read_delimited_macro_arg(delim));
            }
            if self.scan_status.aborted_call {
                break;
            }
        }
        args
    }

    pub(in crate::vm) fn read_delimited_macro_arg(&mut self, delim: &[Token]) -> Vec<Token> {
        let mut buf: Vec<Token> = self.pooled_token_vec();
        let mut brace_depth = 0i32;
        while let Some(tok) = self.next_raw_token() {
            if matches!(
                tok.kind,
                TokenKind::Char {
                    cat: CatCode::BeginGroup,
                    ..
                }
            ) {
                // Check Knuth's `#1#{` rule: delimiter ending with explicit `{` at `brace_depth == 0`!
                if brace_depth == 0
                    && !delim.is_empty()
                    && matches!(
                        delim.last().unwrap().kind,
                        TokenKind::Char {
                            cat: CatCode::BeginGroup,
                            ..
                        }
                    )
                {
                    let prefix_delim = &delim[..delim.len() - 1];
                    if buf.len() >= prefix_delim.len()
                        && tokens_match_template(&buf[buf.len() - prefix_delim.len()..], prefix_delim)
                    {
                        buf.truncate(buf.len() - prefix_delim.len());
                        if buf.len() >= 2
                            && matches!(
                                buf[0].kind,
                                TokenKind::Char {
                                    cat: CatCode::BeginGroup,
                                    ..
                                }
                            )
                            && matches!(
                                buf[buf.len() - 1].kind,
                                TokenKind::Char {
                                    cat: CatCode::EndGroup,
                                    ..
                                }
                            )
                            && balanced_without_outer(&buf[1..buf.len() - 1])
                        {
                            let n = buf.len();
                            buf.copy_within(1..n - 1, 0);
                            buf.truncate(n - 2);
                            return buf;
                        }
                        return buf;
                    }
                }
                brace_depth += 1;
                buf.push(tok);
                continue;
            }
            if matches!(
                tok.kind,
                TokenKind::Char {
                    cat: CatCode::EndGroup,
                    ..
                }
            ) {
                brace_depth = (brace_depth - 1).max(0);
                buf.push(tok);
                continue;
            }
            buf.push(tok);
            if brace_depth == 0 && buf.len() >= delim.len() {
                let tail = &buf[buf.len() - delim.len()..];
                if tokens_match_template(tail, delim) {
                    buf.truncate(buf.len() - delim.len());
                    // Strip single outer `{...}` wrapper if entire delimited arg was `{...}`
                    if buf.len() >= 2
                        && matches!(
                            buf[0].kind,
                            TokenKind::Char {
                                cat: CatCode::BeginGroup,
                                ..
                            }
                        )
                        && matches!(
                            buf[buf.len() - 1].kind,
                            TokenKind::Char {
                                cat: CatCode::EndGroup,
                                ..
                            }
                        )
                        && balanced_without_outer(&buf[1..buf.len() - 1])
                    {
                        let n = buf.len();
                        buf.copy_within(1..n - 1, 0);
                        buf.truncate(n - 2);
                        return buf;
                    }
                    return buf;
                }
            }
        }
        buf
    }

    #[inline]
    pub(in crate::vm) fn is_begin_group_token(&self, tok: &Token) -> bool {
        match tok.kind {
            TokenKind::Char {
                cat: CatCode::BeginGroup,
                ..
            } => true,
            TokenKind::ControlSeq(id) => matches!(
                self.eqtb.cs(id),
                CsBinding::LetChar(_, CatCode::BeginGroup)
            ),
            _ => false,
        }
    }

    #[inline]
    pub(in crate::vm) fn is_end_group_token(&self, tok: &Token) -> bool {
        match tok.kind {
            TokenKind::Char {
                cat: CatCode::EndGroup,
                ..
            } => true,
            TokenKind::ControlSeq(id) => matches!(
                self.eqtb.cs(id),
                CsBinding::LetChar(_, CatCode::EndGroup)
            ),
            _ => false,
        }
    }

    #[inline]
    pub(in crate::vm) fn read_macro_arg(&mut self) -> Vec<Token> {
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
                    return self.read_balanced_group_already_opened();
                }
                _ => {
                    let mut v = self.pooled_token_vec();
                    v.push(tok);
                    return v;
                }
            }
        }
        self.pooled_token_vec()
    }

    /// Reads `{ ... }` or `\bgroup ... \egroup` (where `\bgroup` was `\let` to `{`).
    /// After an explicit `{` only explicit braces count, as in TeX's token lists (§473);
    /// a group opened by `\bgroup` is closed by the matching `\egroup` (box bodies).
    pub(in crate::vm) fn read_general_box_group(&mut self) -> Vec<Token> {
        while let Some(tok) = self.next_expanded_token() {
            match tok.kind {
                TokenKind::Char {
                    cat: CatCode::Space,
                    ..
                } => continue,
                TokenKind::Char {
                    cat: CatCode::BeginGroup,
                    ..
                } => return self.read_balanced_group_already_opened(),
                _ if self.is_begin_group_token(&tok) => {
                    return self.read_balanced_group_already_opened_general();
                }
                _ => return vec![tok],
            }
        }
        Vec::new()
    }

    /// An empty token vector, reused from a finished frame when one is available.
    #[inline]
    pub(in crate::vm) fn pooled_token_vec(&mut self) -> Vec<Token> {
        self.token_vec_pool.pop().unwrap_or_default()
    }

    pub(in crate::vm) fn read_balanced_group_already_opened(&mut self) -> Vec<Token> {
        let mut out = self.pooled_token_vec();
        let mut depth = 1i32;
        while let Some(tok) = self.next_raw_token() {
            match tok.kind {
                TokenKind::Char {
                    cat: CatCode::BeginGroup,
                    ..
                } => {
                    depth += 1;
                    out.push(tok);
                }
                TokenKind::Char {
                    cat: CatCode::EndGroup,
                    ..
                } => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                    out.push(tok);
                }
                _ => out.push(tok),
            }
        }
        out
    }

    pub(in crate::vm) fn read_balanced_group_already_opened_general(&mut self) -> Vec<Token> {
        let mut out = Vec::new();
        let mut depth = 1i32;
        while let Some(tok) = self.next_raw_token() {
            if self.is_begin_group_token(&tok) {
                depth += 1;
                out.push(tok);
            } else if self.is_end_group_token(&tok) {
                depth -= 1;
                if depth == 0 {
                    break;
                }
                out.push(tok);
            } else {
                out.push(tok);
            }
        }
        out
    }

    pub(in crate::vm) fn try_read_bracket_tokens(&mut self) -> Option<Vec<Token>> {
        let mut skipped = Vec::new();
        while let Some(tok) = self.next_raw_token() {
            match tok.kind {
                TokenKind::Char {
                    cat: CatCode::Space,
                    ..
                } => skipped.push(tok),
                TokenKind::Char { ch: '[', .. } => {
                    let mut out = Vec::new();
                    let mut brace_depth = 0i32;
                    let mut bracket_depth = 0i32;
                    let mut in_inline_math = false;
                    while let Some(inner) = self.next_raw_token() {
                        match inner.kind {
                            TokenKind::Char {
                                cat: CatCode::MathShift,
                                ..
                            } => {
                                in_inline_math = !in_inline_math;
                                out.push(inner);
                            }
                            TokenKind::Char {
                                cat: CatCode::BeginGroup,
                                ..
                            } => {
                                brace_depth += 1;
                                out.push(inner);
                            }
                            TokenKind::Char {
                                cat: CatCode::EndGroup,
                                ..
                            } => {
                                brace_depth = (brace_depth - 1).max(0);
                                out.push(inner);
                            }
                            TokenKind::Char { ch: '[', .. } if !in_inline_math && brace_depth == 0 => {
                                bracket_depth += 1;
                                out.push(inner);
                            }
                            TokenKind::Char { ch: ']', .. } if brace_depth == 0 => {
                                if !in_inline_math && bracket_depth > 0 {
                                    bracket_depth -= 1;
                                    out.push(inner);
                                } else {
                                    break;
                                }
                            }
                            _ => out.push(inner),
                        }
                    }
                    return Some(out);
                }
                _ => {
                    skipped.push(tok);
                    self.push_tokens(skipped);
                    return None;
                }
            }
        }
        None
    }

    /// Parses full TeX82 `\def` / `\gdef` / `\edef` / `\xdef` including active-char targets,
    /// literal prefix tokens (`\def\if@12{}`), and delimited parameter templates (`\def\proclaim #1. #2\par{...}`).
    pub(in crate::vm) fn handle_def(&mut self, force_global: bool, expand_body: bool) {
        let long = self.pending_long;
        let outer = self.pending_outer;
        let protected = self.pending_protected;
        let global = self.take_global_flag() || force_global;

        let mut target_cs = None;
        while let Some(tok) = self.next_raw_token() {
            if matches!(
                tok.kind,
                TokenKind::Char {
                    cat: CatCode::Space,
                    ..
                }
            ) {
                continue;
            }
            target_cs = self.token_to_definable_cs(tok);
            break;
        }
        let Some(name_id) = target_cs else {
            return;
        };

        // tex.web §473 scan_toks(macro_def = true, xpand = \edef/\xdef).
        let saved_status = self.scan_status;
        self.scan_status.status = ScannerStatus::Defining;
        self.scan_status.warning_index = Some(name_id);
        let (template, has_body) = self.scan_param_text();
        self.scan_status.status = saved_status.status;
        self.scan_status.warning_index = saved_status.warning_index;
        let mut body = if has_body {
            self.scan_toks_body(true, expand_body, template.param_count, name_id)
        } else {
            Vec::new()
        };
        if let Some(tb) = template.hash_brace {
            body.push(tb); // §473: the `{` of a `#{` parameter text ends the body too
        }

        let mid = self.macros.alloc(MacroDef {
            name: name_id,
            param_count: template.param_count,
            prefix_tokens: template.prefix_tokens,
            param_delimiters: template.param_delimiters,
            optional_default: None,
            long,
            outer,
            protected,
            body,
        });
        self.eqtb.set_cs(name_id, CsBinding::Macro(mid), global);
        self.maybe_collect_macros();
        self.flush_after_assignment();
    }

    /// tex.web §474-§476: the parameter text of `\def` up to its `{`, read without
    /// expansion. The flag is false after "Missing { inserted" (an explicit `}` came first:
    /// the definition gets an empty body and nothing more is read).
    pub(in crate::vm) fn scan_param_text(&mut self) -> (MacroTemplate, bool) {
        let mut tpl = MacroTemplate {
            prefix_tokens: Vec::new(),
            param_delimiters: Vec::new(),
            param_count: 0,
            hash_brace: None,
        };
        loop {
            let Some(tok) = self.next_raw_token() else {
                return (tpl, false); // runaway definition
            };
            match tok.kind {
                TokenKind::Char {
                    cat: CatCode::BeginGroup,
                    ..
                } => return (tpl, true),
                TokenKind::Char {
                    cat: CatCode::EndGroup,
                    ..
                } => {
                    // §475 Express shock at the missing left brace.
                    self.report(Severity::Error, tok.span, "Missing { inserted");
                    return (tpl, false);
                }
                TokenKind::Char {
                    cat: CatCode::Param,
                    ..
                } => {
                    // §476: a parameter number, or `#{`.
                    let Some(next) = self.next_raw_token() else {
                        return (tpl, false);
                    };
                    if let TokenKind::Char {
                        cat: CatCode::BeginGroup,
                        ..
                    } = next.kind
                    {
                        tpl.hash_brace = Some(next);
                        tpl.push_delimiter(next);
                        return (tpl, true);
                    }
                    if tpl.param_count == 9 {
                        self.report(Severity::Error, next.span, "You already have nine parameters");
                        continue; // the `#` and the token after it are ignored
                    }
                    tpl.param_count += 1;
                    tpl.param_delimiters.push(Vec::new());
                    let expected = (b'0' + tpl.param_count) as char;
                    if next.kind
                        != (TokenKind::Char {
                            ch: expected,
                            cat: CatCode::Other,
                        })
                    {
                        self.report(
                            Severity::Error,
                            next.span,
                            "Parameters must be numbered consecutively",
                        );
                        self.back_input(next); // back_error
                    }
                }
                _ => tpl.push_delimiter(tok),
            }
        }
    }

    /// tex.web §473/§477 (pdfTeX §503/§504): the balanced text of a token list whose left
    /// brace has been read. Only explicit character tokens of category 1 and 2 count as
    /// braces. With `xpand`, expandable tokens are expanded as they come (so the closing
    /// brace is found *during* expansion), protected macros stay, and the results of
    /// `\the`, `\unexpanded`, `\detokenize` are appended without further expansion (§478).
    /// With `macro_def`, `#n` becomes a parameter slot and `##` a single `#` (§479).
    pub(in crate::vm) fn scan_toks_body(
        &mut self,
        macro_def: bool,
        xpand: bool,
        param_count: u8,
        warning_cs: CsId,
    ) -> Vec<Token> {
        let mut out = Vec::new();
        let mut unbalance = 1u32;
        let prev_sup = self.suppress_protected;
        if xpand {
            self.suppress_protected = true;
        }
        // §473: scanner_status := defining or absorbing; warning_index := the command.
        let saved_status = self.scan_status;
        self.scan_status.status = if macro_def {
            ScannerStatus::Defining
        } else {
            ScannerStatus::Absorbing
        };
        self.scan_status.warning_index = Some(warning_cs);
        loop {
            // A runaway body (`\def\b{x\b}\edef\a{\b}`) fills TeX's memory (§120 get_avail).
            if out.len() > self.guard.limits.main_memory {
                self.overflow("main memory size", self.guard.limits.main_memory);
                break;
            }
            let tok = if xpand {
                match self.next_unexpandable_for_toks(&mut out) {
                    Some(t) => t,
                    None => break,
                }
            } else {
                match self.next_raw_token() {
                    Some(t) => t,
                    None => break,
                }
            };
            if tok.kind == TokenKind::ControlSeq(self.end_write_cs) {
                // The end of an `expand_token_vec` list: never read past it.
                self.back_input(tok);
                break;
            }
            match tok.kind {
                TokenKind::Char {
                    cat: CatCode::BeginGroup,
                    ..
                } => unbalance += 1,
                TokenKind::Char {
                    cat: CatCode::EndGroup,
                    ..
                } => {
                    unbalance -= 1;
                    if unbalance == 0 {
                        break;
                    }
                }
                TokenKind::Char {
                    cat: CatCode::Param,
                    ..
                } if macro_def => {
                    // §479 Look for parameter number or ##.
                    let next = if xpand {
                        self.next_expanded_token()
                    } else {
                        self.next_raw_token()
                    };
                    let Some(next) = next else {
                        out.push(tok);
                        break;
                    };
                    match next.kind {
                        TokenKind::Char {
                            cat: CatCode::Param,
                            ..
                        } => out.push(next),
                        TokenKind::Char {
                            ch: d @ '1'..='9',
                            cat: CatCode::Other,
                        } if (d as u8 - b'0') <= param_count => {
                            out.push(Token::new(TokenKind::ParamSlot(d as u8 - b'0'), tok.span));
                        }
                        _ => {
                            let esc = self.escape_prefix_str();
                            let name = self.cs_print_name(warning_cs).to_string();
                            self.report(
                                Severity::Error,
                                next.span,
                                format!("Illegal parameter number in definition of {esc}{name}"),
                            );
                            self.back_input(next);
                            out.push(tok);
                        }
                    }
                    continue;
                }
                _ => {}
            }
            out.push(tok);
        }
        self.suppress_protected = prev_sup;
        self.scan_status.status = saved_status.status;
        self.scan_status.warning_index = saved_status.warning_index;
        out
    }

    /// pdfTeX §504 "Expand the next part of the input": expand until a token that is not
    /// expandable (or a protected macro, or a `\noexpand`ed one) turns up and return it;
    /// `\the`-like results are appended to `out` directly.
    pub(in crate::vm) fn next_unexpandable_for_toks(&mut self, out: &mut Vec<Token>) -> Option<Token> {
        let mut budget = 0usize;
        loop {
            let tok = self.next_raw_token()?;
            if self.dont_expand {
                return Some(tok);
            }
            match self.exp_class(tok) {
                ExpClass::Unexpandable | ExpClass::Protected => return Some(tok),
                ExpClass::The(prim) => {
                    let toks = self.the_like_toks(prim, tok.span);
                    out.extend(toks);
                }
                ExpClass::Undefined => {
                    // §370: "Undefined control sequence"; the token is dropped.
                    let esc = self.escape_prefix_str();
                    let name = match tok.kind {
                        TokenKind::ControlSeq(id) => self.cs_print_name(id).to_string(),
                        _ => String::new(),
                    };
                    self.report(
                        Severity::Error,
                        tok.span,
                        format!("Undefined control sequence {esc}{name}"),
                    );
                }
                ExpClass::Expandable => match self.expand_token_once(tok) {
                    Ok(repl) => self.push_tokens(repl),
                    Err(_) => return Some(tok),
                },
            }
            budget += 1;
            if budget > MAX_EXPANSIONS_PER_TOKEN {
                self.report(Severity::Error, tok.span, "macro expansion depth limit exceeded");
                return Some(tok);
            }
        }
    }

    /// `\the`, `\unexpanded`, `\detokenize` (tex.web §465 the_toks, e-TeX §1688).
    pub(in crate::vm) fn the_like_toks(&mut self, prim: PrimId, span: SourceSpan) -> Vec<Token> {
        match prim {
            PrimId::Unexpanded => self.scan_general_text(),
            PrimId::Detokenize => {
                let raw = self.scan_general_text();
                let txt = self.tokens_to_serialized_tex(&raw);
                Self::str_to_other_tokens(&txt, span)
            }
            _ => self.eval_the_tokens(span),
        }
    }

    /// tex.web §403 scan_left_brace: skip blanks and `\relax`es (after expansion); the next
    /// token must be a left brace (explicit or implicit like `\bgroup`). Otherwise TeX says
    /// "Missing { inserted", backs the token up and proceeds as if a `{` had been there.
    pub(in crate::vm) fn scan_left_brace(&mut self) {
        loop {
            let Some(tok) = self.next_expanded_token() else {
                return;
            };
            if self.dont_expand {
                continue; // means \relax
            }
            match tok.kind {
                TokenKind::Char {
                    cat: CatCode::Space,
                    ..
                } => continue,
                TokenKind::Char {
                    cat: CatCode::BeginGroup,
                    ..
                } => return,
                TokenKind::ControlSeq(id) => match self.eqtb.cs(id) {
                    CsBinding::LetChar(_, CatCode::BeginGroup) => return,
                    CsBinding::Primitive(p) if PrimId::from_u16(p) == Some(PrimId::Relax) => {
                        continue
                    }
                    _ => {}
                },
                _ => {}
            }
            self.report(Severity::Error, tok.span, "Missing { inserted");
            self.back_input(tok);
            return;
        }
    }

    /// e-TeX's scan_general_text / TeX's scan_toks(false, false): `{`, then a balanced text
    /// read without expansion (explicit braces only).
    pub(in crate::vm) fn scan_general_text(&mut self) -> Vec<Token> {
        let who = self.scan_status.cur_cs.unwrap_or(self.par_cs);
        self.scan_left_brace();
        self.scan_toks_body(false, false, 0, who)
    }

    /// scan_toks(false, true): `{`, then a balanced text read with expansion
    /// (`\message`, `\special`, `\mark`, `\expanded`, pdfTeX's string primitives).
    pub(in crate::vm) fn scan_toks_expanded(&mut self) -> Vec<Token> {
        let who = self.scan_status.cur_cs.unwrap_or(self.par_cs);
        self.scan_left_brace();
        self.scan_toks_body(false, true, 0, who)
    }

    pub(in crate::vm) fn handle_newcommand(&mut self, overwrite_mode: u8) {
        let global = self.take_global_flag();
        let _ = self.consume_optional_star();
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
        let Some(name_id) = target_cs else {
            return;
        };

        let param_count = if let Some(num_toks) = self.try_read_bracket_tokens() {
            self.tokens_to_plain_text(&num_toks)
                .trim()
                .parse::<u8>()
                .unwrap_or(0)
        } else {
            0
        };
        let optional_default = self.try_read_bracket_tokens();

        let mut raw_body = Vec::new();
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
                    raw_body = self.read_balanced_group_already_opened();
                    break;
                }
                _ => {
                    raw_body.push(tok);
                    break;
                }
            }
        }

        if overwrite_mode == 2 && !matches!(self.eqtb.cs(name_id), CsBinding::Undefined) {
            return;
        }

        let old_binding = self.eqtb.cs(name_id);
        let mut body = Self::compile_param_slots(&raw_body);
        if matches!(old_binding, CsBinding::Primitive(_))
            && body.iter().any(|t| t.kind == TokenKind::ControlSeq(name_id))
        {
            let orig_name = format!("__ftx_orig_prim_{}", self.interner.resolve(name_id));
            let orig_id = self.interner.intern(&orig_name);
            self.eqtb.set_cs(orig_id, old_binding, true);
            for t in &mut body {
                if t.kind == TokenKind::ControlSeq(name_id) {
                    t.kind = TokenKind::ControlSeq(orig_id);
                }
            }
        }
        let mid = self.macros.alloc(MacroDef {
            name: name_id,
            param_count,
            prefix_tokens: Vec::new(),
            param_delimiters: vec![Vec::new(); param_count as usize],
            optional_default,
            long: true,
            outer: false,
            protected: false,
            body,
        });
        self.eqtb.set_cs(name_id, CsBinding::Macro(mid), global);
        self.maybe_collect_macros();
        self.flush_after_assignment();
    }

    pub(in crate::vm) fn compile_param_slots(raw: &[Token]) -> Vec<Token> {
        let mut out = Vec::with_capacity(raw.len());
        let mut i = 0usize;
        while i < raw.len() {
            if matches!(
                raw[i].kind,
                TokenKind::Char {
                    cat: CatCode::Param,
                    ..
                }
            ) && i + 1 < raw.len()
            {
                match raw[i + 1].kind {
                    TokenKind::Char {
                        cat: CatCode::Param,
                        ..
                    } => {
                        // `##` collapses to a single `#` parameter token!
                        out.push(raw[i + 1]);
                        i += 2;
                        continue;
                    }
                    TokenKind::Char { ch, .. } if ('1'..='9').contains(&ch) => {
                        out.push(Token::new(
                            TokenKind::ParamSlot((ch as u8) - b'0'),
                            raw[i].span,
                        ));
                        i += 2;
                        continue;
                    }
                    _ => {}
                }
            }
            out.push(raw[i]);
            i += 1;
        }
        out
    }

    /// LaTeX's `\@ifstar`: look at the next token without expanding it (`\futurelet`), so
    /// that `\renewcommand\sqrt` reads `\sqrt` itself, not its expansion.
    pub(in crate::vm) fn consume_optional_star(&mut self) -> bool {
        let mut skipped = Vec::new();
        while let Some(tok) = self.next_raw_token() {
            match tok.kind {
                TokenKind::Char {
                    cat: CatCode::Space,
                    ..
                } => skipped.push(tok),
                TokenKind::Char { ch: '*', .. } => return true,
                _ => {
                    skipped.push(tok);
                    self.push_tokens(skipped);
                    return false;
                }
            }
        }
        false
    }
}
