//! Expansion (tex.web §366–§401) and conditionals (§487–§510).

use super::*;

impl<'a> TexVm<'a> {
    /// Whether TeX would expand this token (its command code exceeds max_command, §209):
    /// macros, expandable primitives and undefined control sequences.
    pub(in crate::vm) fn token_is_expandable(&mut self, tok: Token) -> bool {
        !matches!(self.exp_class(tok), ExpClass::Unexpandable)
    }

    /// Classifies a token for the expansion loops (see [`ExpClass`]).
    pub(in crate::vm) fn exp_class(&mut self, tok: Token) -> ExpClass {
        let id = match tok.kind {
            TokenKind::ControlSeq(id) => id,
            TokenKind::Char {
                ch,
                cat: CatCode::Active,
            } => {
                let aid = self.interner.intern_active(ch);
                // Ferritex keeps undefined active characters as characters.
                if matches!(self.eqtb.cs(aid), CsBinding::Undefined) {
                    return ExpClass::Unexpandable;
                }
                aid
            }
            _ => return ExpClass::Unexpandable,
        };
        match self.eqtb.cs(id) {
            CsBinding::Undefined => ExpClass::Undefined,
            CsBinding::Macro(mid) => {
                if self.macros.get(mid).protected {
                    ExpClass::Protected
                } else {
                    ExpClass::Expandable
                }
            }
            CsBinding::Primitive(p) => match PrimId::from_u16(p) {
                Some(prim @ (PrimId::The | PrimId::Unexpanded | PrimId::Detokenize)) => {
                    ExpClass::The(prim)
                }
                Some(prim) if Self::prim_is_expandable(prim) => ExpClass::Expandable,
                // LaTeX layer: `\ref` expands to its text inside expanded token lists.
                Some(PrimId::Ref | PrimId::EqRef)
                    if self.suppress_protected || !self.hyperref_cfg.enabled =>
                {
                    ExpClass::Expandable
                }
                _ => ExpClass::Unexpandable,
            },
            _ => ExpClass::Unexpandable,
        }
    }

    /// Primitives handled by `expand_token_once` (TeX's command codes above max_command).
    pub(in crate::vm) fn prim_is_expandable(prim: PrimId) -> bool {
        matches!(
            prim,
            PrimId::PdfConvert
                | PrimId::PdfPrimitive
                | PrimId::Expandafter
                | PrimId::Noexpand
                | PrimId::Csname
                | PrimId::StringPrim
                | PrimId::Meaning
                | PrimId::RomanNumeral
                | PrimId::Jobname
                | PrimId::EtexRevision
                | PrimId::PdftexRevision
                | PrimId::PdftexBanner
                | PrimId::PdfCreationDate
                | PrimId::Today
                | PrimId::FontName
                | PrimId::The
                | PrimId::Number
                | PrimId::Expanded
                | PrimId::Unexpanded
                | PrimId::Detokenize
                | PrimId::ScanTokens
                | PrimId::EndInput
                | PrimId::PrintCounter
                | PrimId::AtIfUndefined
                | PrimId::EtoolboxExpand
                | PrimId::PdfStrcmp
                | PrimId::PdfMdfiveSum
                | PrimId::PdfFileSize
                | PrimId::PdfFileModDate
                | PrimId::PdfFileDump
                | PrimId::PdfEscapeString
                | PrimId::PdfEscapeName
                | PrimId::PdfEscapeHex
                | PrimId::PdfUnescapeHex
                | PrimId::TopMark
                | PrimId::FirstMark
                | PrimId::BotMark
                | PrimId::TopMarks
                | PrimId::FirstMarks
                | PrimId::BotMarks
                | PrimId::PdfColorstackInit
                | PrimId::Unless
                | PrimId::Or
                | PrimId::Else
                | PrimId::Fi
                | PrimId::Input
        ) || Self::is_if_test(prim)
    }

    /// TeX's `if_test` command: the conditionals proper (`\unless` is not one).
    pub(in crate::vm) fn is_if_test(prim: PrimId) -> bool {
        matches!(
            prim,
            PrimId::If
                | PrimId::IfCat
                | PrimId::IfNum
                | PrimId::IfDim
                | PrimId::IfOdd
                | PrimId::IfVmode
                | PrimId::IfHmode
                | PrimId::IfMmode
                | PrimId::IfInner
                | PrimId::IfVoid
                | PrimId::IfHbox
                | PrimId::IfVbox
                | PrimId::IfX
                | PrimId::IfEof
                | PrimId::IfTrue
                | PrimId::IfFalse
                | PrimId::IfCase
                | PrimId::IfDefined
                | PrimId::IfCsname
                | PrimId::IfFontChar
                | PrimId::IfInCsname
                | PrimId::IfPdfAbsNum
                | PrimId::IfPdfAbsDim
                | PrimId::IfPdfPrimitive
        )
    }

    /// Resolve a definable token (`\cs` or active char `~`) into its `CsId`.
    pub(in crate::vm) fn token_to_definable_cs(&mut self, tok: Token) -> Option<CsId> {
        match tok.kind {
            TokenKind::ControlSeq(id) => Some(id),
            TokenKind::Char {
                ch,
                cat: CatCode::Active,
            } => Some(self.interner.intern_active(ch)),
            _ => None,
        }
    }

    /// `expand_token_once` with TeX Live's expansion depth limit (`expand_depth`, checked in
    /// tex.ch's `expand`; pdfTeX §1782 shares the counter with `\numexpr`): recursive expansion
    /// (`\expandafter`, `\number`, `\csname`, conditionals ...) stops with "TeX capacity
    /// exceeded, sorry [expansion depth=10000]" instead of overflowing the native stack.
    #[inline]
    pub(in crate::vm) fn expand_token_once(&mut self, tok: Token) -> Result<Vec<Token>, Token> {
        // Fast path: characters other than active ones never expand.
        if let TokenKind::Char { cat, .. } = tok.kind {
            if cat != CatCode::Active {
                return Err(tok);
            }
        }
        if !self.enter_expansion() {
            return Ok(Vec::new());
        }
        let r = self.expand_token_once_unguarded(tok);
        self.leave_expansion();
        r
    }

    /// TeX Live's `incr(expand_depth_count); if expand_depth_count>=expand_depth then
    /// overflow(...)`, plus the native stack guard. Returns `false` when the run stopped.
    #[inline]
    pub(crate) fn enter_expansion(&mut self) -> bool {
        let depth = self.guard.expand_depth;
        if depth + 1 >= self.guard.limits.expand_depth {
            self.overflow("expansion depth", self.guard.limits.expand_depth);
            return false;
        }
        // Shallow nesting cannot exhaust the stack; only look at it once expansion recurses.
        if depth >= 32 && self.guard.native_stack_exhausted() {
            self.overflow("native stack size", self.guard.limits.native_stack_bytes);
            return false;
        }
        self.guard.expand_depth += 1;
        true
    }

    #[inline]
    pub(crate) fn leave_expansion(&mut self) {
        self.guard.expand_depth -= 1;
    }

    /// Single-step expansion (`\expandafter` semantics: expands `tok` at most ONE step).
    /// Mark-and-sweep the macro arena when it has doubled since the last collection: keep
    /// the definitions a control sequence is bound to (now or in a saved outer value) and
    /// renumber. The arena is append-only otherwise, and expl3's boot redefines scratch
    /// macros millions of times (2.8M definitions, 18k reachable, several GB).
    #[inline]
    pub(in crate::vm) fn maybe_collect_macros(&mut self) {
        if self.macros.len() < self.macro_gc_at {
            return;
        }
        let n_cs = self.interner.len();
        let mut live = vec![false; self.macros.len()];
        self.eqtb.for_each_macro_id(n_cs, |m| live[m.0 as usize] = true);
        let map = self.macros.compact(&live);
        self.eqtb.remap_macro_ids(n_cs, |m| ferritex_core::eqtb::MacroId(map[m.0 as usize]));
        self.macro_gc_at = (self.macros.len() * 2).max(MACRO_GC_MIN);
    }

    /// Whether `cs` is a native math name bound to a macro the format defined (not the
    /// document); see `NATIVE_MATH_NAMES`.
    pub(in crate::vm) fn is_native_math_kernel(&mut self, cs: CsId, mid: ferritex_core::eqtb::MacroId) -> bool {
        if !self.macros.is_from_format(mid) {
            return false;
        }
        let interner = &*self.interner;
        self.native_math_ids
            .get_or_insert_with(|| NATIVE_MATH_NAMES.iter().filter_map(|n| interner.lookup(n)).collect())
            .contains(&cs)
    }

    pub(in crate::vm) fn expand_token_once_unguarded(&mut self, tok: Token) -> Result<Vec<Token>, Token> {
        let cs_id = match tok.kind {
            TokenKind::ControlSeq(id) if id == self.noexpand_marker_cs => {
                // Unwrap `\noexpand`ed token without expanding it
                return match self.next_raw_token() {
                    Some(protected) => Err(protected),
                    None => Ok(Vec::new()),
                };
            }
            TokenKind::ControlSeq(id) => id,
            TokenKind::Char {
                ch,
                cat: CatCode::Active,
            } => {
                let aid = self.interner.intern_active(ch);
                if matches!(self.eqtb.cs(aid), CsBinding::Undefined) {
                    return Err(tok);
                }
                aid
            }
            _ => return Err(tok),
        };

        self.scan_status.cur_cs = Some(cs_id);
        match self.eqtb.cs(cs_id) {
            CsBinding::Macro(mid) if self.in_math && self.is_native_math_kernel(cs_id, mid) => Err(tok),
            CsBinding::Macro(mid) => {
                let mdef = self.macros.get_arc(mid);
                if mdef.protected && self.suppress_protected {
                    return Err(tok);
                }
                Ok(self.instantiate_macro(&mdef, cs_id, tok.span))
            }
            CsBinding::LetChar(ch, cat) => Err(Token::new(TokenKind::Char { ch, cat }, tok.span)),
            CsBinding::Primitive(p) => match PrimId::from_u16(p) {
                Some(PrimId::PdfConvert) => {
                    let name = prim_name(p).unwrap_or("");
                    let text = self.pdf_convert(name, tok.span);
                    Ok(Self::str_to_other_tokens(&text, tok.span))
                }
                Some(PrimId::PrintCounter) => {
                    let kind = prim_name(p).unwrap_or("arabic");
                    let cname = self.read_braced_or_word_text();
                    let val = self.read_latex_counter_value(cname.trim());
                    let text = Self::format_counter_style(kind, val);
                    Ok(Self::str_to_other_tokens(&text, tok.span))
                }
                Some(PrimId::AtIfUndefined) => {
                    let cname = self.read_braced_or_word_text();
                    let true_toks = self.read_macro_arg();
                    let false_toks = self.read_macro_arg();
                    let is_undef = match self.interner.lookup(cname.trim()) {
                        None => true,
                        Some(cid) => match self.eqtb.cs(cid) {
                            CsBinding::Undefined => true,
                            CsBinding::Primitive(pv) => PrimId::from_u16(pv) == Some(PrimId::Relax),
                            _ => false,
                        },
                    };
                    Ok(if is_undef { true_toks } else { false_toks })
                }
                Some(PrimId::EtoolboxExpand) => Ok(self.eval_etoolbox_expand(cs_id, tok.span)),
                Some(PrimId::PdfPrimitive) => {
                    // pdftex.web §1767: the primitive meaning of the next control sequence,
                    // even if it has been redefined.
                    let Some(next) = self.next_raw_token() else {
                        return Ok(Vec::new());
                    };
                    let TokenKind::ControlSeq(id) = next.kind else {
                        return Ok(vec![next]);
                    };
                    let name = self.interner.resolve(id).to_string();
                    let found = CORE_PRIMS
                        .iter()
                        .zip(prim_values())
                        .find(|((n, _), _)| *n == name)
                        .map(|(_, &v)| v);
                    match found {
                        Some(v) => {
                            let frozen = self.interner.intern(&format!("\x01primitive:{name}"));
                            self.eqtb.set_cs(frozen, CsBinding::Primitive(v), true);
                            Ok(vec![Token::new(TokenKind::ControlSeq(frozen), next.span)])
                        }
                        None => Ok(vec![next]),
                    }
                }
                Some(PrimId::Expandafter) => {
                    let Some(first) = self.next_raw_token() else {
                        return Ok(Vec::new());
                    };
                    let Some(second) = self.next_raw_token() else {
                        return Ok(vec![first]);
                    };
                    let mut out = vec![first];
                    let prev_sup = self.suppress_protected;
                    self.suppress_protected = false;
                    let res = self.expand_token_once(second);
                    self.suppress_protected = prev_sup;
                    match res {
                        Ok(repl) => out.extend(repl),
                        Err(unexp) => out.push(unexp),
                    }
                    Ok(out)
                }
                Some(PrimId::Noexpand) => {
                    let Some(target) = self.with_normal_scanner(|vm| vm.next_raw_token()) else {
                        return Ok(Vec::new());
                    };
                    let is_expandable_kind = matches!(
                        target.kind,
                        TokenKind::ControlSeq(_)
                            | TokenKind::Char {
                                cat: CatCode::Active,
                                ..
                            }
                    );
                    if is_expandable_kind {
                        Ok(vec![
                            Token::new(TokenKind::ControlSeq(self.noexpand_marker_cs), tok.span),
                            target,
                        ])
                    } else {
                        Ok(vec![target])
                    }
                }
                Some(PrimId::Csname) => {
                    let prev_in = self.in_csname;
                    self.in_csname = true;
                    let name = self.read_until_endcsname();
                    self.in_csname = prev_in;
                    let built_id = self.interner.intern(&name);
                    if matches!(self.eqtb.cs(built_id), CsBinding::Undefined) {
                        // In TeX82, `\csname...\endcsname` on undefined CS temporarily equates it to `\relax`!
                        self.eqtb
                            .set_cs(built_id, CsBinding::Primitive(PrimId::Relax as u16), false);
                    }
                    Ok(vec![Token::new(TokenKind::ControlSeq(built_id), tok.span)])
                }
                Some(PrimId::StringPrim) => {
                    let Some(target) = self.with_normal_scanner(|vm| vm.next_raw_token()) else {
                        return Ok(Vec::new());
                    };
                    Ok(self.stringify_token(target, tok.span))
                }
                Some(PrimId::Meaning) => {
                    let Some(target) = self.with_normal_scanner(|vm| vm.next_raw_token()) else {
                        return Ok(Vec::new());
                    };
                    // A \noexpand'ed expandable token means \relax (tex.web §358, §296).
                    let s = if self.dont_expand {
                        format!("{}relax", self.escape_prefix_str())
                    } else {
                        self.format_meaning(target)
                    };
                    Ok(Self::str_to_other_tokens(&s, tok.span))
                }
                Some(PrimId::RomanNumeral) => {
                    let n = self.read_integer();
                    let s = to_roman_lower(n);
                    Ok(Self::str_to_other_tokens(&s, tok.span))
                }
                Some(PrimId::Jobname) => Ok(Self::str_to_other_tokens(&self.jobname.clone(), tok.span)),
                Some(PrimId::EtexRevision) => Ok(Self::str_to_other_tokens(".6", tok.span)),
                Some(PrimId::PdftexRevision) => Ok(Self::str_to_other_tokens("26", tok.span)),
                Some(PrimId::PdftexBanner) => Ok(Self::str_to_other_tokens(
                    "This is Ferritex, Version 3.141592653-2.6-1.40.26",
                    tok.span,
                )),
                Some(PrimId::PdfCreationDate) => {
                    let d = self.job_date.pdf_date();
                    Ok(Self::str_to_other_tokens(&d, tok.span))
                }
                Some(PrimId::Today) => {
                    let d = self.job_date.latex_today();
                    Ok(Self::str_to_other_tokens(&d, tok.span))
                }
                Some(PrimId::FontName) => {
                    let fk = self.read_font_ident();
                    let name = self.fonts.slot_tfm_name(fk.tfm_id).to_string();
                    let ds = self.fonts.tfm_for_key(fk).design_size();
                    let s = if fk.size_sp != ds && fk.size_sp.sp() > 0 {
                        format!("{name} at {}", fk.size_sp)
                    } else {
                        name
                    };
                    Ok(Self::str_to_other_tokens(&s, tok.span))
                }
                Some(PrimId::The) => Ok(self.eval_the_tokens(tok.span)),
                Some(PrimId::Number) => {
                    let n = self.read_integer();
                    Ok(Self::str_to_other_tokens(&n.to_string(), tok.span))
                }
                // pdfTeX: \expanded is scan_toks(false, true); the result is inserted.
                Some(PrimId::Expanded) => Ok(self.scan_toks_expanded()),
                // e-TeX: outside \edef and friends, \unexpanded and \detokenize just insert
                // their token list (ins_the_toks, tex.web §478); it is read again normally.
                Some(prim @ (PrimId::Unexpanded | PrimId::Detokenize)) => {
                    Ok(self.the_like_toks(prim, tok.span))
                }
                Some(PrimId::ScanTokens) => {
                    let raw = self.scan_general_text();
                    let txt = self.tokens_to_serialized_tex(&raw);
                    self.push_frame(InputFrame::from_scantokens(
                        Arc::from(txt.as_bytes()),
                        tok.span.line.max(1),
                    ));
                    Ok(Vec::new())
                }
                Some(PrimId::EndInput) => {
                    // tex.web §1336/§362: force_eof for the innermost file; the rest of its
                    // current line is still read.
                    for frame in self.input_stack.iter_mut().rev() {
                        if frame.force_eof() {
                            break;
                        }
                    }
                    Ok(Vec::new())
                }
                Some(PrimId::PdfStrcmp) => {
                    let a = self.read_expanded_general_string();
                    let b = self.read_expanded_general_string();
                    let s = match a.as_bytes().cmp(b.as_bytes()) {
                        core::cmp::Ordering::Less => "-1",
                        core::cmp::Ordering::Equal => "0",
                        core::cmp::Ordering::Greater => "1",
                    };
                    Ok(Self::str_to_other_tokens(s, tok.span))
                }
                Some(PrimId::PdfMdfiveSum) => {
                    let is_file = self.try_consume_keyword("file");
                    let arg = self.read_expanded_general_string();
                    let hex = if is_file {
                        match self.lookup_virtual_or_vfs_bytes(arg.trim()) {
                            Some(b) => crate::md5::md5_uppercase_hex(&b),
                            None => String::new(),
                        }
                    } else {
                        crate::md5::md5_uppercase_hex(arg.as_bytes())
                    };
                    Ok(Self::str_to_other_tokens(&hex, tok.span))
                }
                Some(PrimId::PdfFileSize) => {
                    let fname = self.read_expanded_general_string();
                    let s = self
                        .lookup_virtual_or_vfs_bytes(fname.trim())
                        .map(|b| b.len().to_string())
                        .unwrap_or_default();
                    Ok(Self::str_to_other_tokens(&s, tok.span))
                }
                Some(PrimId::PdfFileModDate) => {
                    let fname = self.read_expanded_general_string();
                    let s = if self.lookup_virtual_or_vfs_bytes(fname.trim()).is_some() {
                        "D:20261130120000Z"
                    } else {
                        ""
                    };
                    Ok(Self::str_to_other_tokens(s, tok.span))
                }
                Some(PrimId::PdfFileDump) => {
                    let mut offset = 0usize;
                    let mut length: Option<usize> = None;
                    loop {
                        if self.try_consume_keyword("offset") {
                            offset = self.read_integer().max(0) as usize;
                        } else if self.try_consume_keyword("length") {
                            length = Some(self.read_integer().max(0) as usize);
                        } else {
                            break;
                        }
                    }
                    let fname = self.read_expanded_general_string();
                    let hex = if let Some(b) = self.lookup_virtual_or_vfs_bytes(fname.trim()) {
                        let start = offset.min(b.len());
                        let end = length.map_or(b.len(), |l| (start + l).min(b.len()));
                        bytes_to_upper_hex(&b[start..end])
                    } else {
                        String::new()
                    };
                    Ok(Self::str_to_other_tokens(&hex, tok.span))
                }
                Some(PrimId::PdfEscapeString) => {
                    let s = self.read_expanded_general_string();
                    let mut out = String::with_capacity(s.len());
                    for ch in s.chars() {
                        match ch {
                            '\\' => out.push_str("\\\\"),
                            '(' => out.push_str("\\("),
                            ')' => out.push_str("\\)"),
                            _ => out.push(ch),
                        }
                    }
                    Ok(Self::str_to_other_tokens(&out, tok.span))
                }
                Some(PrimId::PdfEscapeName) => {
                    let s = self.read_expanded_general_string();
                    let mut out = String::with_capacity(s.len());
                    for b in s.bytes() {
                        if !(33..=126).contains(&b)
                            || matches!(
                                b,
                                b'#' | b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%'
                            )
                        {
                            out.push('#');
                            out.push_str(&bytes_to_upper_hex(&[b]));
                        } else {
                            out.push(b as char);
                        }
                    }
                    Ok(Self::str_to_other_tokens(&out, tok.span))
                }
                Some(PrimId::PdfEscapeHex) => {
                    let s = self.read_expanded_general_string();
                    Ok(Self::str_to_other_tokens(
                        &bytes_to_upper_hex(s.as_bytes()),
                        tok.span,
                    ))
                }
                Some(PrimId::PdfUnescapeHex) => {
                    let s = self.read_expanded_general_string();
                    let decoded = hex_to_string(&s);
                    Ok(Self::str_to_other_tokens(&decoded, tok.span))
                }
                Some(PrimId::TopMark | PrimId::FirstMark | PrimId::BotMark) => {
                    Ok(self.marks_store.get(&0).cloned().unwrap_or_default())
                }
                Some(PrimId::TopMarks | PrimId::FirstMarks | PrimId::BotMarks) => {
                    let cls = self.read_integer().max(0) as usize;
                    Ok(self.marks_store.get(&cls).cloned().unwrap_or_default())
                }
                Some(PrimId::PdfColorstackInit) => {
                    loop {
                        if !self.try_consume_keyword("page") && !self.try_consume_keyword("direct") {
                            break;
                        }
                    }
                    let init_str = self.read_expanded_general_string();
                    let init_c = parse_pdf_color_cmd(&init_str).unwrap_or(0x0000_00ff);
                    let id = self.color_stacks.len();
                    self.color_stacks.push(vec![init_c]);
                    Ok(Self::str_to_other_tokens(&id.to_string(), tok.span))
                }
                Some(PrimId::Ref | PrimId::EqRef)
                    if self.suppress_protected || !self.hyperref_cfg.enabled =>
                {
                    let is_eq = PrimId::from_u16(p) == Some(PrimId::EqRef);
                    let key = self.read_braced_or_word_text();
                    let resolved = self
                        .labels
                        .get(key.trim())
                        .cloned()
                        .unwrap_or_else(|| "??".into());
                    let formatted = if is_eq {
                        format!("({resolved})")
                    } else {
                        resolved
                    };
                    Ok(Self::str_to_tokens(&formatted, tok.span))
                }
                Some(PrimId::Unless) => {
                    // e-TeX §1765: negate the boolean conditional that follows.
                    let Some(next_tok) = self.next_raw_token() else {
                        return Ok(Vec::new());
                    };
                    match self.token_prim(next_tok) {
                        Some(cond) if Self::is_if_test(cond) && cond != PrimId::IfCase => {
                            self.conditional(cond, true, next_tok.span);
                        }
                        _ => {
                            let esc = self.escape_prefix_str();
                            let what = self.format_meaning(next_tok);
                            self.report(
                                Severity::Error,
                                next_tok.span,
                                format!("You can't use `{esc}unless' before `{what}'"),
                            );
                            self.back_input(next_tok);
                        }
                    }
                    Ok(Vec::new())
                }
                Some(cond) if Self::is_if_test(cond) => {
                    self.conditional(cond, false, tok.span);
                    Ok(Vec::new())
                }
                Some(PrimId::Fi) => {
                    self.fi_or_else(FI_CODE, tok);
                    Ok(Vec::new())
                }
                Some(PrimId::Else) => {
                    self.fi_or_else(ELSE_CODE, tok);
                    Ok(Vec::new())
                }
                Some(PrimId::Or) => {
                    self.fi_or_else(OR_CODE, tok);
                    Ok(Vec::new())
                }
                Some(PrimId::Input) => {
                    let path = self.read_input_filename();
                    let name = path.trim().to_string();
                    if let Some(bytes) = self.lookup_virtual_or_vfs_bytes(&name) {
                        // TeX tries `<name>.tex` first when the name has no extension.
                        let has_ext = name.rsplit('/').next().map_or(false, |b| b.contains('.'));
                        let shown = if has_ext { name.clone() } else { format!("{name}.tex") };
                        let fid = self.register_input_file(&shown);
                        self.push_frame(InputFrame::from_source(fid, bytes, 0, 1));
                    } else {
                        self.report(
                            Severity::Error,
                            tok.span,
                            format!("I can't find file `{name}'"),
                        );
                    }
                    Ok(Vec::new())
                }
                Some(PrimId::AuthorMeta) if self.bound_prim_name(cs_id) == "ead" => {
                    let _ = self.handle_author_meta_cmd(cs_id, tok.span);
                    Ok(Vec::new())
                }
                Some(PrimId::Wave3MetaCmd) if self.bound_prim_name(cs_id) == "thanksref" => {
                    let _ = self.try_read_bracket_tokens();
                    let _ = self.read_macro_arg();
                    Ok(Vec::new())
                }
                Some(PrimId::Wave4ImsartBibCmd)
                    if matches!(self.bound_prim_name(cs_id), "printead" | "thanksmark") =>
                {
                    Ok(self.eval_wave4_imsart_expand(cs_id, tok.span))
                }
                Some(PrimId::Wave3BibAstroCmd)
                    if matches!(
                        self.bound_prim_name(cs_id),
                        "bibinfo"
                            | "bibfield"
                            | "EndOfBibitem"
                            | "harvardand"
                            | "harvardyearleft"
                            | "harvardyearright"
                    ) =>
                {
                    Ok(self.eval_wave3_bib_expand(cs_id, tok.span))
                }
                Some(PrimId::Wave4KernelCmd)
                    if matches!(
                        self.bound_prim_name(cs_id),
                        "@title"
                            | "@author"
                            | "@date"
                            | "@ifpackageloaded"
                            | "@ifclassloaded"
                            | "@ifpackagelater"
                            | "@ifclasslater"
                    ) =>
                {
                    Ok(self.eval_wave4_kernel_expand(cs_id, tok.span))
                }
                Some(PrimId::Wave4StringLoopCmd)
                    if matches!(
                        self.bound_prim_name(cs_id),
                        "IfSubStr"
                            | "IfBeginWith"
                            | "IfEndWith"
                            | "IfEq"
                            | "IfStrEq"
                            | "IfInteger"
                            | "IfDecimal"
                            | "IfStrEqCase"
                            | "StrSubstitute"
                            | "StrBehind"
                            | "StrBefore"
                            | "StrLen"
                            | "isempty"
                    ) =>
                {
                    Ok(self.eval_wave4_string_expand(cs_id, tok.span))
                }
                _ => Err(tok),
            },
            _ => Err(tok),
        }
    }

    /// Pull next fully expanded non-expandable token (TeX's get_x_token, §380). After a
    /// `\noexpand`ed expandable token `self.dont_expand` is set: it then means `\relax`.
    pub(in crate::vm) fn next_expanded_token(&mut self) -> Option<Token> {
        // No cap on the number of expansions in a row: TeX has none (`\def\a{\a}\a` loops
        // forever in constant space). Runaway input ends at TeX's capacity limits or the
        // run's step/time budget (`ResourceLimits`).
        loop {
            let tok = self.next_raw_token()?;
            if self.dont_expand {
                return Some(tok);
            }
            match self.expand_token_once(tok) {
                Ok(repl) => {
                    self.push_tokens(repl);
                    continue;
                }
                Err(unexpandable) => {
                    // Resolve active char bound via `\let` to a primitive!
                    if let TokenKind::Char {
                        ch,
                        cat: CatCode::Active,
                    } = unexpandable.kind
                    {
                        let aid = self.interner.intern_active(ch);
                        if !matches!(self.eqtb.cs(aid), CsBinding::Undefined) {
                            return Some(Token::new(
                                TokenKind::ControlSeq(aid),
                                unexpandable.span,
                            ));
                        }
                    }
                    return Some(unexpandable);
                }
            }
        }
    }

    /// Expands a token list the way TeX expands the text of a `\write` (tex.web §1371
    /// write_out): `{`-less list + `}` + end_write sentinel is inserted and read with
    /// scan_toks(false, true), so look-ahead (a number after `\the\count1`) stops at the
    /// list's end instead of reading on into the surrounding input. Tokens left before the
    /// sentinel (an extra `}` in the list) are dropped with "Unbalanced write command".
    pub(in crate::vm) fn expand_token_vec(&mut self, mut raw_tokens: Vec<Token>) -> Vec<Token> {
        let span = raw_tokens.last().map_or_else(SourceSpan::default, |t| t.span);
        raw_tokens.push(Token::new(
            TokenKind::Char {
                ch: '}',
                cat: CatCode::EndGroup,
            },
            span,
        ));
        raw_tokens.push(Token::new(TokenKind::ControlSeq(self.end_write_cs), span));
        self.push_tokens(raw_tokens);
        let expanded = self.scan_toks_body(false, true, 0, self.par_cs);
        let mut unbalanced = false;
        while let Some(tok) = self.next_raw_token() {
            if tok.kind == TokenKind::ControlSeq(self.end_write_cs) {
                break;
            }
            unbalanced = true;
        }
        if self.input_stack.last().is_some_and(InputFrame::is_finished) {
            self.pop_frame();
        }
        if unbalanced {
            self.report(Severity::Error, span, "Unbalanced write command");
        }
        expanded
    }

    pub(in crate::vm) fn read_braced_expanded_tokens(&mut self) -> Vec<Token> {
        while let Some(tok) = self.next_expanded_token() {
            match tok.kind {
                TokenKind::Char {
                    cat: CatCode::Space,
                    ..
                } => continue,
                _ if self.is_begin_group_token(&tok) => {
                    let raw = self.read_balanced_group_already_opened_general();
                    return self.expand_token_vec(raw);
                }
                _ => return vec![tok],
            }
        }
        Vec::new()
    }

    pub(in crate::vm) fn evaluate_conditional(&mut self, cond: PrimId) -> bool {
        match cond {
            PrimId::IfTrue => true,
            PrimId::IfFalse | PrimId::IfInner => false,
            PrimId::IfEof => {
                // tex.web §501: true when the stream is closed; a stream at the end of its
                // file is closed by the \read that finds no more lines (§486).
                let s = self.read_integer();
                !(0..=15).contains(&s) || self.open_in[s as usize].is_none()
            }
            PrimId::IfVmode => !self.in_hmode_hint && !self.in_math,
            PrimId::IfHmode => self.in_hmode_hint && !self.in_math,
            PrimId::IfMmode => self.in_math,
            PrimId::IfInCsname => self.in_csname,
            PrimId::IfVoid => {
                let idx = self.scan_register_num();
                self.eqtb.box_reg(idx).is_none()
            }
            PrimId::IfHbox => {
                let idx = self.scan_register_num();
                self.eqtb.box_reg(idx).map_or(false, |b| !b.is_vbox)
            }
            PrimId::IfVbox => {
                let idx = self.scan_register_num();
                self.eqtb.box_reg(idx).map_or(false, |b| b.is_vbox)
            }
            PrimId::IfFontChar => {
                let _fk = self.read_font_ident();
                let c = self.read_integer();
                (0..=255).contains(&c)
            }
            PrimId::IfPdfPrimitive => {
                let Some(tok) = self.next_raw_token() else {
                    return false;
                };
                match tok.kind {
                    TokenKind::ControlSeq(id) => matches!(self.eqtb.cs(id), CsBinding::Primitive(_)),
                    _ => false,
                }
            }
            PrimId::IfDefined => {
                // e-TeX §1766: get_next; a \noexpand'ed token means \relax, so is defined.
                let Some(tok) = self.with_normal_scanner(|vm| vm.next_raw_token()) else {
                    return false;
                };
                if self.dont_expand {
                    return true;
                }
                match tok.kind {
                    TokenKind::ControlSeq(id) => !matches!(self.eqtb.cs(id), CsBinding::Undefined),
                    TokenKind::Char {
                        ch,
                        cat: CatCode::Active,
                    } => {
                        let aid = self.interner.intern_active(ch);
                        !matches!(self.eqtb.cs(aid), CsBinding::Undefined)
                    }
                    _ => true,
                }
            }
            PrimId::IfCsname => {
                let prev_in = self.in_csname;
                self.in_csname = true;
                let name = self.read_until_endcsname();
                self.in_csname = prev_in;
                self.interner
                    .lookup(&name)
                    .map_or(false, |id| !matches!(self.eqtb.cs(id), CsBinding::Undefined))
            }
            PrimId::If | PrimId::IfCat => {
                // tex.web §506: compare (character code, command code) pairs.
                let (m1, n1) = self.if_char_operand();
                let (m2, n2) = self.if_char_operand();
                if cond == PrimId::If {
                    n1 == n2
                } else {
                    m1 == m2
                }
            }
            PrimId::IfOdd => (self.read_integer() & 1) != 0,
            PrimId::IfNum | PrimId::IfPdfAbsNum => {
                let mut lhs = self.read_integer();
                let rel = self.read_relation_op(cond);
                let mut rhs = self.read_integer();
                if cond == PrimId::IfPdfAbsNum {
                    lhs = lhs.saturating_abs();
                    rhs = rhs.saturating_abs();
                }
                match rel {
                    '<' => lhs < rhs,
                    '>' => lhs > rhs,
                    _ => lhs == rhs,
                }
            }
            PrimId::IfDim | PrimId::IfPdfAbsDim => {
                let mut lhs = self.read_stream_dimen();
                let rel = self.read_relation_op(cond);
                let mut rhs = self.read_stream_dimen();
                if cond == PrimId::IfPdfAbsDim {
                    lhs = Scaled::from_sp(lhs.sp().saturating_abs());
                    rhs = Scaled::from_sp(rhs.sp().saturating_abs());
                }
                match rel {
                    '<' => lhs < rhs,
                    '>' => lhs > rhs,
                    _ => lhs == rhs,
                }
            }
            PrimId::IfX => {
                // tex.web §507: two get_next calls, no expansion.
                let a = self.with_normal_scanner(|vm| vm.next_raw_token());
                let a_noexp = self.dont_expand;
                let b = self.with_normal_scanner(|vm| vm.next_raw_token());
                let b_noexp = self.dont_expand;
                match (a, b) {
                    (Some(ta), Some(tb)) => self.tokens_ifx_equal(ta, a_noexp, tb, b_noexp),
                    _ => false,
                }
            }
            _ => false,
        }
    }

    /// One operand of `\if`/`\ifcat` (tex.web §506, get_x_token_or_active_char): returns
    /// (command code, character code); anything that is not a character is (relax, 256).
    pub(in crate::vm) fn if_char_operand(&mut self) -> (u8, u32) {
        const NOT_A_CHAR: (u8, u32) = (16, 256);
        let Some(tok) = self.next_expanded_token() else {
            return NOT_A_CHAR;
        };
        if self.dont_expand {
            // `\noexpand` before an active character makes it count as that character.
            return match tok.kind {
                TokenKind::Char {
                    ch,
                    cat: CatCode::Active,
                } => (CatCode::Active as u8, ch as u32),
                _ => NOT_A_CHAR,
            };
        }
        match tok.kind {
            TokenKind::Char { ch, cat } => (cat as u8, ch as u32),
            TokenKind::ControlSeq(id) => match self.eqtb.cs(id) {
                CsBinding::LetChar(ch, cat) => (cat as u8, ch as u32),
                _ => NOT_A_CHAR,
            },
            TokenKind::ParamSlot(_) => NOT_A_CHAR,
        }
    }

    /// `\ifx` (tex.web §507/§508): equal command codes and modifiers; macros compare by
    /// their whole token lists. A `\noexpand`ed expandable token is (relax, no_expand_flag).
    pub(in crate::vm) fn tokens_ifx_equal(&mut self, ta: Token, a_noexp: bool, tb: Token, b_noexp: bool) -> bool {
        if a_noexp || b_noexp {
            return a_noexp && b_noexp;
        }
        let binding_of = |vm: &mut Self, t: Token| -> Option<CsBinding> {
            match t.kind {
                TokenKind::ControlSeq(id) => Some(vm.eqtb.cs(id)),
                TokenKind::Char {
                    ch,
                    cat: CatCode::Active,
                } => {
                    let aid = vm.interner.intern_active(ch);
                    Some(vm.eqtb.cs(aid))
                }
                _ => None,
            }
        };
        let ba = binding_of(self, ta);
        let bb = binding_of(self, tb);
        match (ba, bb) {
            (Some(CsBinding::Macro(ma)), Some(CsBinding::Macro(mb))) => {
                // tex.web §508: same cmd (long/outer) and identical token lists, parameter
                // text (delimiters included) as well as replacement text.
                let same = |x: &[Token], y: &[Token]| {
                    x.len() == y.len() && x.iter().zip(y).all(|(a, b)| a.kind == b.kind)
                };
                let da = self.macros.get(ma);
                let db = self.macros.get(mb);
                da.param_count == db.param_count
                    && da.long == db.long
                    && da.outer == db.outer
                    && da.protected == db.protected
                    && same(&da.prefix_tokens, &db.prefix_tokens)
                    && da.param_delimiters.len() == db.param_delimiters.len()
                    && da
                        .param_delimiters
                        .iter()
                        .zip(&db.param_delimiters)
                        .all(|(x, y)| same(x, y))
                    && match (&da.optional_default, &db.optional_default) {
                        (None, None) => true,
                        (Some(x), Some(y)) => same(x, y),
                        _ => false,
                    }
                    && same(&da.body, &db.body)
            }
            (Some(a), Some(b)) => a == b,
            (Some(CsBinding::LetChar(c1, k1)), None) => {
                tb.kind == TokenKind::Char { ch: c1, cat: k1 }
            }
            (None, Some(CsBinding::LetChar(c2, k2))) => {
                ta.kind == TokenKind::Char { ch: c2, cat: k2 }
            }
            (None, None) => ta.kind == tb.kind,
            _ => false,
        }
    }

    /// The relation of `\ifnum`/`\ifdim` (tex.web §503): the next non-blank token after
    /// expansion must be `<`, `=` or `>` (category 12); otherwise "Missing = inserted".
    pub(in crate::vm) fn read_relation_op(&mut self, cond: PrimId) -> char {
        while let Some(tok) = self.next_expanded_token() {
            match tok.kind {
                TokenKind::Char {
                    cat: CatCode::Space,
                    ..
                } => continue,
                TokenKind::Char {
                    ch: c @ ('<' | '=' | '>'),
                    cat: CatCode::Other,
                } => return c,
                _ => {
                    let esc = self.escape_prefix_str();
                    let name = Self::prim_id_name(cond);
                    self.report(
                        Severity::Error,
                        tok.span,
                        format!("Missing = inserted for {esc}{name}"),
                    );
                    self.back_input(tok);
                    return '=';
                }
            }
        }
        '='
    }

    /// The first registered name of a primitive (for error messages).
    pub(in crate::vm) fn prim_id_name(prim: PrimId) -> &'static str {
        CORE_PRIMS
            .iter()
            .chain(LATEX_PRIMS.iter())
            .find(|&&(_, p)| p == prim)
            .map_or("?", |&(n, _)| n)
    }

    /// tex.web §498 `conditional` (with e-TeX's `\unless`): push the condition stack (§495),
    /// decide, then either wait for `\else`/`\fi` or skip to them (§500).
    pub(in crate::vm) fn conditional(&mut self, this_if: PrimId, is_unless: bool, span: SourceSpan) {
        self.cond_stack.push(CondFrame {
            limit: IF_CODE,
            cur_if: this_if,
            unless: is_unless,
            line: span.line,
        });
        self.if_level = self.cond_stack.len() as i32;
        let save_cond = self.cond_stack.len();
        let code = if this_if == PrimId::IfCase {
            // §509: pass `n` cases, then wait for `\or`, `\else` or `\fi`.
            let mut n = self.read_integer();
            loop {
                if n == 0 {
                    self.change_if_limit(OR_CODE, save_cond);
                    return;
                }
                let code = self.pass_text();
                if self.cond_stack.len() == save_cond {
                    if code == OR_CODE {
                        n -= 1;
                    } else {
                        break code;
                    }
                } else if code == FI_CODE {
                    self.pop_cond();
                }
            }
        } else {
            let mut b = self.evaluate_conditional(this_if);
            if is_unless {
                b = !b;
            }
            if b {
                self.change_if_limit(ELSE_CODE, save_cond);
                return;
            }
            // §500: skip to `\else` or `\fi`; conditionals opened while the condition was
            // evaluated (`\if\iftrue ab...`) are closed by the `\fi`s met on the way.
            loop {
                let code = self.pass_text();
                if self.cond_stack.len() == save_cond {
                    if code != OR_CODE {
                        break code;
                    }
                    let esc = self.escape_prefix_str();
                    self.report(Severity::Error, span, format!("Extra {esc}or"));
                } else if code == FI_CODE {
                    self.pop_cond();
                }
            }
        };
        if code == FI_CODE {
            self.pop_cond();
        } else if let Some(top) = self.cond_stack.last_mut() {
            top.limit = FI_CODE; // wait for `\fi`
        }
    }

    /// §496 Pop the condition stack.
    pub(in crate::vm) fn pop_cond(&mut self) {
        self.cond_stack.pop();
        self.if_level = self.cond_stack.len() as i32;
    }

    /// §497 change_if_limit: set the limit of the conditional that was `save_cond` deep.
    pub(in crate::vm) fn change_if_limit(&mut self, limit: u8, save_cond: usize) {
        if let Some(frame) = save_cond
            .checked_sub(1)
            .and_then(|i| self.cond_stack.get_mut(i))
        {
            frame.limit = limit;
        }
    }

    /// tex.web §494 pass_text: skip tokens without expansion up to the `\fi`, `\else` or
    /// `\or` of the current nesting level (all recognised by meaning); returns its code.
    pub(in crate::vm) fn pass_text(&mut self) -> u8 {
        let saved_status = self.scan_status.status;
        self.scan_status.status = ScannerStatus::Skipping;
        let code = self.pass_text_inner();
        self.scan_status.status = saved_status;
        code
    }

    pub(in crate::vm) fn pass_text_inner(&mut self) -> u8 {
        let mut level = 0u32;
        loop {
            let Some(tok) = self.next_raw_token() else {
                // §336: the input ended while conditional text was being skipped; TeX
                // complains and inserts a frozen `\fi`.
                let esc = self.escape_prefix_str();
                let (name, unless, line) = self.cond_stack.last().map_or(("if", false, 0), |f| {
                    (Self::prim_id_name(f.cur_if), f.unless, f.line)
                });
                let unless = if unless { format!("{esc}unless") } else { String::new() };
                self.report(
                    Severity::Error,
                    SourceSpan::default(),
                    format!("Incomplete {unless}{esc}{name}; all text was ignored after line {line}"),
                );
                return FI_CODE;
            };
            if self.dont_expand {
                continue; // means \relax
            }
            let id = match tok.kind {
                TokenKind::ControlSeq(id) => id,
                TokenKind::Char {
                    ch,
                    cat: CatCode::Active,
                } => self.interner.intern_active(ch),
                _ => continue,
            };
            let CsBinding::Primitive(p) = self.eqtb.cs(id) else {
                continue;
            };
            match PrimId::from_u16(p) {
                Some(PrimId::Fi) => {
                    if level == 0 {
                        return FI_CODE;
                    }
                    level -= 1;
                }
                Some(PrimId::Else) if level == 0 => return ELSE_CODE,
                Some(PrimId::Or) if level == 0 => return OR_CODE,
                Some(prim) if Self::is_if_test(prim) => level += 1,
                _ => {}
            }
        }
    }

    /// tex.web §510: `\fi`, `\else` or `\or` met by expansion. While the condition is still
    /// being evaluated a frozen `\relax` is inserted before it (§379 insert_relax), so that
    /// `\ifnum\count1=1\else` ends the number; otherwise it ends or skips the conditional.
    pub(in crate::vm) fn fi_or_else(&mut self, code: u8, tok: Token) {
        let limit = self.cond_stack.last().map_or(0, |f| f.limit);
        if code > limit {
            if limit == IF_CODE {
                let relax = Token::new(TokenKind::ControlSeq(self.frozen_relax_cs), tok.span);
                self.push_tokens(vec![relax, tok]);
            } else {
                let esc = self.escape_prefix_str();
                let name = match code {
                    FI_CODE => "fi",
                    ELSE_CODE => "else",
                    _ => "or",
                };
                self.report(Severity::Error, tok.span, format!("Extra {esc}{name}"));
            }
        } else {
            let mut c = code;
            while c != FI_CODE {
                c = self.pass_text();
            }
            self.pop_cond();
        }
    }
}
