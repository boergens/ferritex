//! etoolbox, xparse, ifthen, xstring, kernel programming macros and TeX-snippet helpers.

use crate::vm::*;

impl<'a> TexVm<'a> {
    /// `dispatch_primitive` for `PrimId::SetLength`, `PrimId::AddToLength`.
    pub(in crate::vm) fn prim_set_length(&mut self, prim: PrimId) -> Option<StomachCommand> {
        let target_toks = self.read_macro_arg();
        let val_toks = self.read_macro_arg();
        let val_txt = self.tokens_to_serialized_tex(&val_toks);
        for t in target_toks {
            if let TokenKind::ControlSeq(id) = t.kind {
                match self.eqtb.cs(id) {
                    CsBinding::DimenDef(idx) => {
                        let d = self.parse_dimen_from_str(&val_txt);
                        let next = if prim == PrimId::AddToLength {
                            self.eqtb.dimen(idx as usize) + d
                        } else {
                            d
                        };
                        self.eqtb.set_dimen(idx as usize, next, false);
                        if idx as usize == DimenReg::FULL_TEXTWIDTH
                            && self.eqtb.count(CountReg::COLUMN_COUNT) <= 1
                            && next.sp() > 0
                        {
                            let pw = self.eqtb.dimen(DimenReg::PDF_PAGE_WIDTH);
                            self.eqtb.set_dimen(DimenReg::HSIZE, next, false);
                            self.eqtb.set_dimen(DimenReg::COLUMNWIDTH, next, false);
                            self.eqtb.set_dimen(DimenReg::LATEX_LINEWIDTH, next, false);
                            if pw > next {
                                self.eqtb.set_dimen(
                                    DimenReg::HOFFSET,
                                    Scaled::from_sp((pw.sp() - next.sp()) / 2),
                                    false,
                                );
                            }
                        }
                    }
                    CsBinding::SkipDef(idx) => {
                        let g = self.parse_glue_from_str(&val_txt);
                        let next = if prim == PrimId::AddToLength {
                            let mut cur = self.eqtb.skip(idx as usize);
                            cur.width += g.width;
                            cur
                        } else {
                            g
                        };
                        self.eqtb.set_skip(idx as usize, next, false);
                    }
                    _ => {}
                }
            }
        }
        None
    }

    /// `dispatch_primitive` for `PrimId::IfthenCmd`.
    pub(in crate::vm) fn prim_ifthen_cmd(&mut self, cs_id: CsId, span: SourceSpan) -> Option<StomachCommand> {
        let name = self.bound_prim_name(cs_id).to_string();
        match name.as_str() {
            "newboolean" | "provideboolean" => {
                let bname = self.read_braced_or_word_text();
                let b = bname.trim();
                if !b.is_empty() {
                    let if_id = self.interner.intern(&format!("if{b}"));
                    if name == "newboolean"
                        || matches!(self.eqtb.cs(if_id), CsBinding::Undefined)
                    {
                        self.eqtb.set_cs(
                            if_id,
                            CsBinding::Primitive(PrimId::IfFalse as u16),
                            false,
                        );
                    }
                    self.define_simple_macro(
                        &format!("{b}true"),
                        0,
                        &format!("\\let\\if{b}\\iftrue"),
                        span,
                    );
                    self.define_simple_macro(
                        &format!("{b}false"),
                        0,
                        &format!("\\let\\if{b}\\iffalse"),
                        span,
                    );
                }
            }
            "setboolean" => {
                let bname = self.read_braced_or_word_text();
                let val = self.read_braced_or_word_text();
                let b = bname.trim();
                let is_true = val.trim().eq_ignore_ascii_case("true");
                let if_id = self.interner.intern(&format!("if{b}"));
                self.eqtb.set_cs(
                    if_id,
                    CsBinding::Primitive(if is_true {
                        PrimId::IfTrue as u16
                    } else {
                        PrimId::IfFalse as u16
                    }),
                    false,
                );
            }
            "ifthenelse" => {
                let cond_toks = self.read_macro_arg();
                let then_toks = self.read_macro_arg();
                let else_toks = self.read_macro_arg();
                let cond_ok = self.eval_ifthenelse_cond(&cond_toks);
                self.push_tokens(if cond_ok { then_toks } else { else_toks });
            }
            _ => {}
        }
        None
    }

    pub(in crate::vm) fn is_cs_defined_not_relax(&self, cid: CsId) -> bool {
        match self.eqtb.cs(cid) {
            CsBinding::Undefined => false,
            CsBinding::Primitive(pv) => PrimId::from_u16(pv) != Some(PrimId::Relax),
            _ => true,
        }
    }

    pub(in crate::vm) fn eval_tokens_as_int(&mut self, toks: Vec<Token>) -> i32 {
        let saved = core::mem::take(&mut self.input_stack);
        self.push_tokens(toks);
        let v = self.read_integer();
        self.input_stack = saved;
        v
    }

    pub(in crate::vm) fn eval_tokens_as_dimen(&mut self, toks: Vec<Token>) -> Scaled {
        let saved = core::mem::take(&mut self.input_stack);
        self.push_tokens(toks);
        let v = self.read_stream_dimen();
        self.input_stack = saved;
        v
    }

    pub(in crate::vm) fn eval_etoolbox_boolexpr(&mut self, expr_toks: &[Token]) -> bool {
        let mut i = 0usize;
        let skip_ws = |toks: &[Token], idx: &mut usize| {
            while *idx < toks.len()
                && matches!(
                    toks[*idx].kind,
                    TokenKind::Char {
                        cat: CatCode::Space,
                        ..
                    }
                )
            {
                *idx += 1;
            }
        };
        let read_word = |vm: &Self, toks: &[Token], idx: &mut usize| -> String {
            skip_ws(toks, idx);
            let mut w = String::new();
            while *idx < toks.len() {
                match toks[*idx].kind {
                    TokenKind::Char {
                        ch,
                        cat: CatCode::Letter,
                    } => {
                        w.push(ch);
                        *idx += 1;
                    }
                    TokenKind::ControlSeq(cid) if w.is_empty() => {
                        *idx += 1;
                        return vm.interner.resolve(cid).to_string();
                    }
                    _ => break,
                }
            }
            w
        };
        let read_group_slice = |vm: &Self, toks: &[Token], idx: &mut usize| -> Vec<Token> {
            skip_ws(toks, idx);
            if *idx < toks.len() && vm.is_begin_group_token(&toks[*idx]) {
                *idx += 1;
                let start = *idx;
                let mut d = 1i32;
                while *idx < toks.len() && d > 0 {
                    if vm.is_begin_group_token(&toks[*idx]) {
                        d += 1;
                    } else if vm.is_end_group_token(&toks[*idx]) {
                        d -= 1;
                    }
                    *idx += 1;
                }
                return toks[start..idx.saturating_sub(1)].to_vec();
            }
            if *idx < toks.len() {
                let t = toks[*idx];
                *idx += 1;
                return vec![t];
            }
            Vec::new()
        };

        let mut acc = false;
        let mut pending_op = 0u8;
        let mut negate_next = false;

        while i < expr_toks.len() {
            skip_ws(expr_toks, &mut i);
            if i >= expr_toks.len() {
                break;
            }
            if matches!(expr_toks[i].kind, TokenKind::Char { ch: '(', .. }) {
                i += 1;
                let start = i;
                let mut pd = 1i32;
                while i < expr_toks.len() && pd > 0 {
                    match expr_toks[i].kind {
                        TokenKind::Char { ch: '(', .. } => pd += 1,
                        TokenKind::Char { ch: ')', .. } => pd -= 1,
                        _ => {}
                    }
                    i += 1;
                }
                let sub = &expr_toks[start..i.saturating_sub(1)];
                let mut val = self.eval_etoolbox_boolexpr(sub);
                if negate_next {
                    val = !val;
                    negate_next = false;
                }
                acc = if pending_op == 1 { acc && val } else { acc || val };
                continue;
            }
            let kw = read_word(self, expr_toks, &mut i);
            match kw.as_str() {
                "not" => {
                    negate_next = !negate_next;
                }
                "and" => {
                    pending_op = 1;
                }
                "or" => {
                    pending_op = 0;
                }
                "togl" | "bool" => {
                    let g = read_group_slice(self, expr_toks, &mut i);
                    let exp = self.expand_token_vec(g);
                    let tname = self.tokens_to_plain_text(&exp);
                    let clean = tname.trim();
                    let mut val = false;
                    for cand in [format!("etb@tgl@{clean}"), format!("if{clean}")] {
                        if let Some(cid) = self.interner.lookup(&cand) {
                            if let CsBinding::Primitive(pv) = self.eqtb.cs(cid) {
                                if PrimId::from_u16(pv) == Some(PrimId::IfTrue) {
                                    val = true;
                                    break;
                                }
                            }
                        }
                    }
                    if negate_next {
                        val = !val;
                        negate_next = false;
                    }
                    acc = if pending_op == 1 { acc && val } else { acc || val };
                }
                "test" => {
                    let mut g = read_group_slice(self, expr_toks, &mut i);
                    g.extend(self.tokenize_tex_snippet("{1}{0}", SourceSpan::default()));
                    let exp = self.expand_token_vec(g);
                    let s = self.tokens_to_plain_text(&exp);
                    let mut val = s.trim().starts_with('1');
                    if negate_next {
                        val = !val;
                        negate_next = false;
                    }
                    acc = if pending_op == 1 { acc && val } else { acc || val };
                }
                _ => {
                    i += 1;
                }
            }
        }
        acc
    }

    pub(in crate::vm) fn eval_etoolbox_expand(&mut self, cs_id: CsId, span: SourceSpan) -> Vec<Token> {
        let name = prim_name(match self.eqtb.cs(cs_id) {
            CsBinding::Primitive(p) => p,
            _ => 0,
        })
        .unwrap_or_else(|| self.interner.resolve(cs_id))
        .to_string();

        match name.as_str() {
            "ifdef" | "ifundef" => {
                let cmd_toks = self.read_macro_arg();
                let true_toks = self.read_macro_arg();
                let false_toks = self.read_macro_arg();
                let is_def = cmd_toks
                    .into_iter()
                    .find_map(|t| self.token_to_definable_cs(t))
                    .map_or(false, |cid| self.is_cs_defined_not_relax(cid));
                let take_true = if name == "ifdef" { is_def } else { !is_def };
                if take_true { true_toks } else { false_toks }
            }
            "ifcsdef" | "ifcsundef" => {
                let cname_toks = self.read_macro_arg();
                let exp = self.expand_token_vec(cname_toks);
                let cname = self.tokens_to_plain_text(&exp);
                let true_toks = self.read_macro_arg();
                let false_toks = self.read_macro_arg();
                let is_def = self
                    .interner
                    .lookup(cname.trim())
                    .map_or(false, |cid| self.is_cs_defined_not_relax(cid));
                let take_true = if name == "ifcsdef" { is_def } else { !is_def };
                if take_true { true_toks } else { false_toks }
            }
            "ifdefempty" | "ifcsempty" => {
                let target_toks = self.read_macro_arg();
                let cid_opt = if name == "ifdefempty" {
                    target_toks
                        .into_iter()
                        .find_map(|t| self.token_to_definable_cs(t))
                } else {
                    let exp = self.expand_token_vec(target_toks);
                    let cname = self.tokens_to_plain_text(&exp);
                    self.interner.lookup(cname.trim())
                };
                let true_toks = self.read_macro_arg();
                let false_toks = self.read_macro_arg();
                let is_empty = cid_opt.map_or(false, |cid| match self.eqtb.cs(cid) {
                    CsBinding::Macro(mid) => self.macros.get(mid).body.is_empty(),
                    _ => false,
                });
                if is_empty { true_toks } else { false_toks }
            }
            "ifstrequal" => {
                let a = self.read_macro_arg();
                let b = self.read_macro_arg();
                let true_toks = self.read_macro_arg();
                let false_toks = self.read_macro_arg();
                if self.tokens_to_serialized_tex(&a) == self.tokens_to_serialized_tex(&b) {
                    true_toks
                } else {
                    false_toks
                }
            }
            "ifstrempty" | "ifblank" | "notblank" => {
                let arg = self.read_macro_arg();
                let true_toks = self.read_macro_arg();
                let false_toks = self.read_macro_arg();
                let is_blank = arg.iter().all(|t| {
                    matches!(
                        t.kind,
                        TokenKind::Char {
                            cat: CatCode::Space,
                            ..
                        }
                    )
                });
                let take_true = match name.as_str() {
                    "ifstrempty" => arg.is_empty(),
                    "ifblank" => is_blank,
                    _ => !is_blank,
                };
                if take_true { true_toks } else { false_toks }
            }
            "iftoggle" | "nottoggle" | "ifbool" | "notbool" => {
                let name_toks = self.read_macro_arg();
                let exp = self.expand_token_vec(name_toks);
                let tname = self.tokens_to_plain_text(&exp);
                let clean = tname.trim();
                let true_toks = self.read_macro_arg();
                let false_toks = self.read_macro_arg();
                let mut is_on = false;
                for cand in [format!("etb@tgl@{clean}"), format!("if{clean}")] {
                    if let Some(cid) = self.interner.lookup(&cand) {
                        if let CsBinding::Primitive(pv) = self.eqtb.cs(cid) {
                            if PrimId::from_u16(pv) == Some(PrimId::IfTrue) {
                                is_on = true;
                                break;
                            }
                        }
                    }
                }
                let take_true = if name.starts_with("not") { !is_on } else { is_on };
                if take_true { true_toks } else { false_toks }
            }
            "ifnumcomp" => {
                let lhs_toks = self.read_macro_arg();
                let op_toks = self.read_macro_arg();
                let rhs_toks = self.read_macro_arg();
                let true_toks = self.read_macro_arg();
                let false_toks = self.read_macro_arg();
                let lhs = self.eval_tokens_as_int(lhs_toks);
                let op = self.tokens_to_plain_text(&op_toks);
                let rhs = self.eval_tokens_as_int(rhs_toks);
                let ok = match op.trim() {
                    "<" => lhs < rhs,
                    ">" => lhs > rhs,
                    _ => lhs == rhs,
                };
                if ok { true_toks } else { false_toks }
            }
            "ifdimcomp" => {
                let lhs_toks = self.read_macro_arg();
                let op_toks = self.read_macro_arg();
                let rhs_toks = self.read_macro_arg();
                let true_toks = self.read_macro_arg();
                let false_toks = self.read_macro_arg();
                let lhs = self.eval_tokens_as_dimen(lhs_toks);
                let op = self.tokens_to_plain_text(&op_toks);
                let rhs = self.eval_tokens_as_dimen(rhs_toks);
                let ok = match op.trim() {
                    "<" => lhs < rhs,
                    ">" => lhs > rhs,
                    _ => lhs == rhs,
                };
                if ok { true_toks } else { false_toks }
            }
            "ifboolexpr" => {
                let expr_toks = self.read_macro_arg();
                let true_toks = self.read_macro_arg();
                let false_toks = self.read_macro_arg();
                if self.eval_etoolbox_boolexpr(&expr_toks) {
                    true_toks
                } else {
                    false_toks
                }
            }
            "csuse" | "@nameuse" => {
                let name_toks = self.read_macro_arg();
                let exp = self.expand_token_vec(name_toks);
                let cname = self.tokens_to_plain_text(&exp);
                if let Some(cid) = self.interner.lookup(cname.trim()) {
                    if !matches!(self.eqtb.cs(cid), CsBinding::Undefined) {
                        return vec![Token::new(TokenKind::ControlSeq(cid), span)];
                    }
                }
                Vec::new()
            }
            "expandonce" => {
                let arg = self.read_macro_arg();
                if arg.len() == 1 {
                    if let TokenKind::ControlSeq(cid) = arg[0].kind {
                        if let CsBinding::Macro(mid) = self.eqtb.cs(cid) {
                            let mdef = self.macros.get(mid);
                            if mdef.param_count == 0 && mdef.prefix_tokens.is_empty() {
                                return mdef.body.clone();
                            }
                        }
                    }
                }
                arg
            }
            "@slowromancap" => {
                let mut skipped = Vec::new();
                let mut opened_brace = false;
                while let Some(t) = self.next_raw_token() {
                    match t.kind {
                        TokenKind::Char {
                            cat: CatCode::Space,
                            ..
                        } => skipped.push(t),
                        TokenKind::Char {
                            cat: CatCode::BeginGroup,
                            ..
                        } => {
                            opened_brace = true;
                            break;
                        }
                        _ => {
                            skipped.push(t);
                            self.push_tokens(skipped);
                            break;
                        }
                    }
                }
                if opened_brace {
                    let grp = self.read_balanced_group_already_opened();
                    let exp = self.expand_token_vec(grp);
                    let s = self.tokens_to_plain_text(&exp);
                    let out = if let Ok(n) = s.trim().parse::<i32>() {
                        Self::to_roman_lower(n).to_ascii_uppercase()
                    } else {
                        s.to_ascii_uppercase()
                    };
                    Self::str_to_other_tokens(&out, span)
                } else {
                    let mut buf = String::new();
                    while let Some(tok) = self.next_expanded_token() {
                        match tok.kind {
                            TokenKind::Char { ch: '@', .. } => break,
                            TokenKind::Char { ch, .. } => buf.push(ch.to_ascii_uppercase()),
                            _ => break,
                        }
                    }
                    Self::str_to_other_tokens(&buf, span)
                }
            }
            "Romannum" | "romannum" => {
                let grp = self.read_macro_arg();
                let exp = self.expand_token_vec(grp);
                let s = self.tokens_to_plain_text(&exp);
                let n = s.trim().parse::<i32>().unwrap_or(0);
                let r = Self::to_roman_lower(n);
                let out = if name == "Romannum" {
                    r.to_ascii_uppercase()
                } else {
                    r
                };
                Self::str_to_other_tokens(&out, span)
            }
            "magstephalf" => Self::str_to_other_tokens("1095", span),
            "magstep" => {
                let n = self.read_integer();
                let s = match n {
                    0 => "1000",
                    1 => "1200",
                    2 => "1440",
                    3 => "1728",
                    4 => "2074",
                    _ => "2488",
                };
                Self::str_to_other_tokens(s, span)
            }
            "IfNoValueTF" | "IfValueTF" | "IfBooleanTF" | "IfNoValueT" | "IfNoValueF"
            | "IfValueT" | "IfValueF" | "IfBooleanT" | "IfBooleanF" => {
                let arg = self.read_macro_arg();
                let s = self.tokens_to_plain_text(&arg);
                let st = s.trim();
                let is_noval = st.is_empty() || st == "-NoValue-" || st == "\\BooleanFalse";
                let is_bool_true =
                    st == "*" || st == "\\BooleanTrue" || st.eq_ignore_ascii_case("true");
                let cond = if name.starts_with("IfNoValue") {
                    is_noval
                } else if name.starts_with("IfValue") {
                    !is_noval
                } else {
                    is_bool_true
                };
                if name.ends_with("TF") {
                    let t_toks = self.read_macro_arg();
                    let f_toks = self.read_macro_arg();
                    if cond { t_toks } else { f_toks }
                } else if name.ends_with('T') {
                    let t_toks = self.read_macro_arg();
                    if cond { t_toks } else { Vec::new() }
                } else {
                    let f_toks = self.read_macro_arg();
                    if !cond { f_toks } else { Vec::new() }
                }
            }
            _ => Vec::new(),
        }
    }

    pub(in crate::vm) fn parse_xparse_argspec(
        &self,
        spec_toks: &[Token],
        span: SourceSpan,
    ) -> (u8, Option<Vec<Token>>) {
        let mut param_count = 0u8;
        let mut first_opt: Option<Vec<Token>> = None;
        let mut i = 0usize;
        while i < spec_toks.len() && param_count < 9 {
            match spec_toks[i].kind {
                TokenKind::Char {
                    cat: CatCode::Space,
                    ..
                } => {
                    i += 1;
                }
                TokenKind::Char { ch: '+' | '!', .. } => {
                    i += 1;
                }
                TokenKind::Char { ch: 'm' | 'g' | 's' | 'v', .. } => {
                    param_count += 1;
                    i += 1;
                }
                TokenKind::Char { ch: 'o', .. } => {
                    if param_count == 0 {
                        first_opt = Some(Self::str_to_other_tokens("-NoValue-", span));
                    }
                    param_count += 1;
                    i += 1;
                }
                TokenKind::Char { ch: 'O' | 'G', .. } => {
                    i += 1;
                    while i < spec_toks.len()
                        && matches!(
                            spec_toks[i].kind,
                            TokenKind::Char {
                                cat: CatCode::Space,
                                ..
                            }
                        )
                    {
                        i += 1;
                    }
                    let mut def_toks = Vec::new();
                    if i < spec_toks.len() && self.is_begin_group_token(&spec_toks[i]) {
                        i += 1;
                        let start = i;
                        let mut d = 1i32;
                        while i < spec_toks.len() && d > 0 {
                            if self.is_begin_group_token(&spec_toks[i]) {
                                d += 1;
                            } else if self.is_end_group_token(&spec_toks[i]) {
                                d -= 1;
                            }
                            i += 1;
                        }
                        def_toks = spec_toks[start..i.saturating_sub(1)].to_vec();
                    }
                    if param_count == 0 {
                        first_opt = Some(def_toks);
                    }
                    param_count += 1;
                }
                TokenKind::Char { ch: 'd' | 'r', .. } => {
                    param_count += 1;
                    i = (i + 3).min(spec_toks.len());
                }
                TokenKind::Char { ch: 'D' | 'R', .. } => {
                    i = (i + 3).min(spec_toks.len());
                    if i < spec_toks.len() && self.is_begin_group_token(&spec_toks[i]) {
                        i += 1;
                        let mut d = 1i32;
                        while i < spec_toks.len() && d > 0 {
                            if self.is_begin_group_token(&spec_toks[i]) {
                                d += 1;
                            } else if self.is_end_group_token(&spec_toks[i]) {
                                d -= 1;
                            }
                            i += 1;
                        }
                    }
                    param_count += 1;
                }
                TokenKind::Char { ch: 'u', .. } => {
                    i += 1;
                    if i < spec_toks.len() && self.is_begin_group_token(&spec_toks[i]) {
                        i += 1;
                        let mut d = 1i32;
                        while i < spec_toks.len() && d > 0 {
                            if self.is_begin_group_token(&spec_toks[i]) {
                                d += 1;
                            } else if self.is_end_group_token(&spec_toks[i]) {
                                d -= 1;
                            }
                            i += 1;
                        }
                    }
                    param_count += 1;
                }
                _ => {
                    i += 1;
                }
            }
        }
        (param_count, first_opt)
    }

    pub(in crate::vm) fn handle_etoolbox_stmt(&mut self, cs_id: CsId, span: SourceSpan) -> Option<StomachCommand> {
        let name = self.bound_prim_name(cs_id).to_string();
        match name.as_str() {
            "newtoggle" | "providetoggle" => {
                let global = self.take_global_flag();
                let tname = self.read_braced_or_word_text();
                let clean = tname.trim();
                if !clean.is_empty() {
                    let tid = self.interner.intern(&format!("etb@tgl@{clean}"));
                    if name == "newtoggle" || matches!(self.eqtb.cs(tid), CsBinding::Undefined) {
                        self.eqtb
                            .set_cs(tid, CsBinding::Primitive(PrimId::IfFalse as u16), global);
                    }
                }
            }
            "toggletrue" | "togglefalse" => {
                let global = self.take_global_flag();
                let tname = self.read_braced_or_word_text();
                let clean = tname.trim();
                if !clean.is_empty() {
                    let tid = self.interner.intern(&format!("etb@tgl@{clean}"));
                    let pv = if name == "toggletrue" {
                        PrimId::IfTrue as u16
                    } else {
                        PrimId::IfFalse as u16
                    };
                    self.eqtb.set_cs(tid, CsBinding::Primitive(pv), global);
                }
            }
            "settoggle" => {
                let global = self.take_global_flag();
                let tname = self.read_braced_or_word_text();
                let val = self.read_braced_or_word_text();
                let clean = tname.trim();
                if !clean.is_empty() {
                    let tid = self.interner.intern(&format!("etb@tgl@{clean}"));
                    let pv = if val.trim().eq_ignore_ascii_case("true") {
                        PrimId::IfTrue as u16
                    } else {
                        PrimId::IfFalse as u16
                    };
                    self.eqtb.set_cs(tid, CsBinding::Primitive(pv), global);
                }
            }
            "csdef" | "csgdef" | "csedef" | "csxdef" | "@namedef" => {
                let cname_toks = self.read_macro_arg();
                let exp = self.expand_token_vec(cname_toks);
                let cname = self.tokens_to_plain_text(&exp);
                let target_id = self.interner.intern(cname.trim());
                self.back_input(Token::new(TokenKind::ControlSeq(target_id), span));
                let is_global = matches!(name.as_str(), "csgdef" | "csxdef");
                let is_expanded = matches!(name.as_str(), "csedef" | "csxdef");
                self.pending_long = true;
                self.handle_def(is_global, is_expanded);
            }
            "cslet" => {
                let global = self.take_global_flag();
                let cname_toks = self.read_macro_arg();
                let exp = self.expand_token_vec(cname_toks);
                let cname = self.tokens_to_plain_text(&exp);
                let target_id = self.interner.intern(cname.trim());
                self.consume_optional_equals();
                if let Some(rhs) = self.next_raw_token() {
                    self.assign_let_target(target_id, rhs, global);
                }
            }
            "csletcs" => {
                let global = self.take_global_flag();
                let c1_toks = self.read_macro_arg();
                let c2_toks = self.read_macro_arg();
                let e1 = self.expand_token_vec(c1_toks);
                let e2 = self.expand_token_vec(c2_toks);
                let n1 = self.tokens_to_plain_text(&e1);
                let n2 = self.tokens_to_plain_text(&e2);
                let id1 = self.interner.intern(n1.trim());
                let id2 = self.interner.intern(n2.trim());
                let b = self.eqtb.cs(id2);
                self.eqtb.set_cs(id1, b, global);
            }
            "g@addto@macro" | "appto" | "gappto" | "preto" | "gpreto" | "eappto" | "xappto" => {
                let is_global = matches!(
                    name.as_str(),
                    "g@addto@macro" | "gappto" | "gpreto" | "xappto"
                ) || self.take_global_flag();
                let is_pre = matches!(name.as_str(), "preto" | "gpreto");
                let is_exp = matches!(name.as_str(), "eappto" | "xappto");
                let target_opt = self.read_definable_cs_arg();
                let raw_code = self.read_macro_arg();
                let code = if is_exp {
                    self.expand_token_vec(raw_code)
                } else {
                    raw_code
                };
                if let Some(tid) = target_opt {
                    let compiled = Self::compile_param_slots(&code);
                    match self.eqtb.cs(tid) {
                        CsBinding::Macro(mid) => {
                            let mut mdef = self.macros.get(mid).clone();
                            if is_pre {
                                let mut combined = compiled;
                                combined.extend(mdef.body);
                                mdef.body = combined;
                            } else {
                                mdef.body.extend(compiled);
                            }
                            let new_mid = self.macros.alloc(mdef);
                            self.eqtb.set_cs(tid, CsBinding::Macro(new_mid), is_global);
                            self.maybe_collect_macros();
                        }
                        CsBinding::Undefined => {
                            let new_mid = self.macros.alloc(MacroDef {
                                name: tid,
                                param_count: 0,
                                prefix_tokens: Vec::new(),
                                param_delimiters: Vec::new(),
                                optional_default: None,
                                long: true,
                                outer: false,
                                protected: false,
                                body: compiled,
                            });
                            self.eqtb.set_cs(tid, CsBinding::Macro(new_mid), is_global);
                            self.maybe_collect_macros();
                        }
                        _ => {}
                    }
                }
            }
            "patchcmd" => {
                let target_opt = self.read_definable_cs_arg();
                let search_raw = self.read_macro_arg();
                let repl_raw = self.read_macro_arg();
                let succ_toks = self.read_macro_arg();
                let fail_toks = self.read_macro_arg();
                let mut patched = false;
                if let Some(tid) = target_opt {
                    match self.eqtb.cs(tid) {
                        CsBinding::Macro(mid) => {
                            let mut mdef = self.macros.get(mid).clone();
                            let needle = Self::compile_param_slots(&search_raw);
                            let repl = Self::compile_param_slots(&repl_raw);
                            if needle.is_empty() {
                                mdef.body.extend(repl);
                                let new_mid = self.macros.alloc(mdef);
                                self.eqtb.set_cs(tid, CsBinding::Macro(new_mid), false);
                                patched = true;
                            } else if mdef.body.len() >= needle.len() {
                                for pos in 0..=(mdef.body.len() - needle.len()) {
                                    if tokens_match_template(
                                        &mdef.body[pos..pos + needle.len()],
                                        &needle,
                                    ) {
                                        mdef.body.splice(pos..pos + needle.len(), repl);
                                        let new_mid = self.macros.alloc(mdef);
                                        self.eqtb.set_cs(tid, CsBinding::Macro(new_mid), false);
                                        patched = true;
                                        break;
                                    }
                                }
                            }
                            self.maybe_collect_macros();
                        }
                        CsBinding::Primitive(_) => {
                            self.approximate(span, "\\patchcmd: patch on native command ignored");
                            patched = true;
                        }
                        CsBinding::Undefined => {
                            patched = true;
                        }
                        _ => {}
                    }
                }
                self.push_tokens(if patched { succ_toks } else { fail_toks });
            }
            "pretocmd" | "apptocmd" => {
                let target_opt = self.read_definable_cs_arg();
                let code_raw = self.read_macro_arg();
                let succ_toks = self.read_macro_arg();
                let fail_toks = self.read_macro_arg();
                let mut ok = false;
                if let Some(tid) = target_opt {
                    match self.eqtb.cs(tid) {
                        CsBinding::Macro(mid) => {
                            let mut mdef = self.macros.get(mid).clone();
                            let code = Self::compile_param_slots(&code_raw);
                            if name == "pretocmd" {
                                let mut combined = code;
                                combined.extend(mdef.body);
                                mdef.body = combined;
                            } else {
                                mdef.body.extend(code);
                            }
                            let new_mid = self.macros.alloc(mdef);
                            self.eqtb.set_cs(tid, CsBinding::Macro(new_mid), false);
                            self.maybe_collect_macros();
                            ok = true;
                        }
                        CsBinding::Primitive(_) => {
                            self.approximate(span, format!("\\{name}: patch on native command ignored"));
                            ok = true;
                        }
                        CsBinding::Undefined => {
                            ok = true;
                        }
                        _ => {}
                    }
                }
                self.push_tokens(if ok { succ_toks } else { fail_toks });
            }
            "AtBeginEnvironment" | "BeforeBeginEnvironment" | "AtEndEnvironment"
            | "AfterEndEnvironment" => {
                let env = self.read_braced_or_word_text();
                let code = self.read_macro_arg();
                let hook_name = if name.contains("Begin") {
                    format!("__ftx_env_beg_{}", env.trim())
                } else {
                    format!("__ftx_env_end_{}", env.trim())
                };
                let hid = self.interner.intern(&hook_name);
                match self.eqtb.cs(hid) {
                    CsBinding::Macro(mid) => {
                        let mut mdef = self.macros.get(mid).clone();
                        mdef.body.extend(code);
                        let new_mid = self.macros.alloc(mdef);
                        self.eqtb.set_cs(hid, CsBinding::Macro(new_mid), true);
                    }
                    _ => {
                        let new_mid = self.macros.alloc(MacroDef {
                            name: hid,
                            param_count: 0,
                            prefix_tokens: Vec::new(),
                            param_delimiters: Vec::new(),
                            optional_default: None,
                            long: true,
                            outer: false,
                            protected: false,
                            body: code,
                        });
                        self.eqtb.set_cs(hid, CsBinding::Macro(new_mid), true);
                    }
                }
                self.maybe_collect_macros();
            }
            "AfterEndPreamble" => {
                let toks = self.read_macro_arg();
                if self.in_document {
                    self.push_tokens(toks);
                } else {
                    self.at_begin_document_hooks.push(toks);
                }
            }
            "@ifnextchar" => {
                let ch_toks = self.read_macro_arg();
                let true_toks = self.read_macro_arg();
                let false_toks = self.read_macro_arg();
                let target = ch_toks.first().copied();
                let mut peek_opt = None;
                while let Some(t) = self.next_raw_token() {
                    if matches!(
                        t.kind,
                        TokenKind::Char {
                            cat: CatCode::Space,
                            ..
                        }
                    ) {
                        continue;
                    }
                    peek_opt = Some(t);
                    break;
                }
                let matched = match (target, peek_opt) {
                    (Some(a), Some(b)) => match (a.kind, b.kind) {
                        (TokenKind::Char { ch: ca, .. }, TokenKind::Char { ch: cb, .. }) => {
                            ca == cb
                        }
                        (TokenKind::ControlSeq(ia), TokenKind::ControlSeq(ib)) => ia == ib,
                        _ => false,
                    },
                    _ => false,
                };
                let mut out = if matched { true_toks } else { false_toks };
                if let Some(p) = peek_opt {
                    out.push(p);
                }
                self.push_tokens(out);
            }
            "@ifstar" => {
                let true_toks = self.read_macro_arg();
                let false_toks = self.read_macro_arg();
                if self.consume_optional_star() {
                    self.push_tokens(true_toks);
                } else {
                    self.push_tokens(false_toks);
                }
            }
            "@for" => {
                let mut var_cs = None;
                while let Some(t) = self.next_raw_token() {
                    if matches!(
                        t.kind,
                        TokenKind::Char {
                            cat: CatCode::Space,
                            ..
                        }
                    ) {
                        continue;
                    }
                    var_cs = self.token_to_definable_cs(t);
                    break;
                }
                while let Some(t) = self.next_raw_token() {
                    if matches!(t.kind, TokenKind::Char { ch: '=', .. }) {
                        break;
                    }
                }
                let mut list_toks = Vec::new();
                while let Some(t) = self.next_raw_token() {
                    if let TokenKind::ControlSeq(cid) = t.kind {
                        if self.interner.resolve(cid) == "do" {
                            break;
                        }
                    }
                    list_toks.push(t);
                }
                let body_toks = self.read_macro_arg();
                if let Some(vid) = var_cs {
                    let list_exp = self.expand_token_vec(list_toks);
                    let is_ws_only = list_exp.iter().all(|t| {
                        matches!(
                            t.kind,
                            TokenKind::Char {
                                cat: CatCode::Space,
                                ..
                            }
                        )
                    });
                    if !is_ws_only {
                        let mut items: Vec<Vec<Token>> = vec![Vec::new()];
                        let mut d = 0i32;
                        for t in list_exp {
                            match t.kind {
                                TokenKind::Char {
                                    cat: CatCode::BeginGroup,
                                    ..
                                } => {
                                    d += 1;
                                    items.last_mut().unwrap().push(t);
                                }
                                TokenKind::Char {
                                    cat: CatCode::EndGroup,
                                    ..
                                } => {
                                    d = (d - 1).max(0);
                                    items.last_mut().unwrap().push(t);
                                }
                                TokenKind::Char { ch: ',', .. } if d == 0 => {
                                    items.push(Vec::new());
                                }
                                _ => items.last_mut().unwrap().push(t),
                            }
                        }
                        let def_id = self.interner.intern("def");
                        let mut expanded_loop = Vec::new();
                        for item in items {
                            expanded_loop.push(Token::new(TokenKind::ControlSeq(def_id), span));
                            expanded_loop.push(Token::new(TokenKind::ControlSeq(vid), span));
                            expanded_loop.push(Token::new(
                                TokenKind::Char {
                                    ch: '{',
                                    cat: CatCode::BeginGroup,
                                },
                                span,
                            ));
                            expanded_loop.extend(item);
                            expanded_loop.push(Token::new(
                                TokenKind::Char {
                                    ch: '}',
                                    cat: CatCode::EndGroup,
                                },
                                span,
                            ));
                            expanded_loop.extend(body_toks.iter().copied());
                        }
                        self.push_tokens(expanded_loop);
                    }
                }
            }
            "IfFileExists" | "InputIfFileExists" => {
                let fname_raw = self.read_braced_or_word_text();
                let true_toks = self.read_macro_arg();
                let false_toks = self.read_macro_arg();
                let clean = fname_raw.trim();
                let cand_tex = if clean.contains('.') {
                    clean.to_string()
                } else {
                    format!("{clean}.tex")
                };
                let found_bytes = self
                    .lookup_virtual_or_vfs_bytes(clean)
                    .map(|b| (clean.to_string(), b))
                    .or_else(|| {
                        self.lookup_virtual_or_vfs_bytes(&cand_tex)
                            .map(|b| (cand_tex, b))
                    });
                let sty_emulated = clean
                    .strip_suffix(".sty")
                    .map_or(false, Self::is_emulated_package);
                if let Some((shown, bytes)) = found_bytes {
                    if name == "InputIfFileExists" {
                        let fid = self.register_input_file(&shown);
                        self.push_frame(InputFrame::from_source(fid, bytes, 0, 1));
                    }
                    self.push_tokens(true_toks);
                } else if sty_emulated && name == "IfFileExists" {
                    self.push_tokens(true_toks);
                } else {
                    self.push_tokens(false_toks);
                }
            }
            "DeclareUnicodeCharacter" | "@addtoreset" => {
                let _ = self.read_macro_arg();
                let _ = self.read_macro_arg();
                if name == "DeclareUnicodeCharacter" {
                    self.approximate(span, "\\DeclareUnicodeCharacter: mapping ignored");
                } else {
                    self.approximate(span, "\\@addtoreset: counter reset ignored");
                }
            }
            "newcommandtwoopt" => {
                let _ = self.consume_optional_star();
                let target_opt = self.read_definable_cs_arg();
                let param_count = self
                    .try_read_bracket_tokens()
                    .and_then(|t| self.tokens_to_plain_text(&t).trim().parse::<u8>().ok())
                    .unwrap_or(0);
                let opt1 = self.try_read_bracket_tokens();
                let opt2 = self.try_read_bracket_tokens();
                if opt2.is_some() {
                    self.approximate(span, "\\newcommandtwoopt: second optional default ignored");
                }
                let raw_body = self.read_macro_arg();
                if let Some(tid) = target_opt {
                    let mid = self.macros.alloc(MacroDef {
                        name: tid,
                        param_count,
                        prefix_tokens: Vec::new(),
                        param_delimiters: vec![Vec::new(); param_count as usize],
                        optional_default: opt1,
                        long: true,
                        outer: false,
                        protected: false,
                        body: Self::compile_param_slots(&raw_body),
                    });
                    self.eqtb.set_cs(tid, CsBinding::Macro(mid), false);
                    self.maybe_collect_macros();
                }
            }
            "NewDocumentCommand"
            | "RenewDocumentCommand"
            | "ProvideDocumentCommand"
            | "DeclareDocumentCommand" => {
                let target_opt = self.read_definable_cs_arg();
                let spec_toks = self.read_macro_arg();
                let raw_body = self.read_macro_arg();
                if let Some(tid) = target_opt {
                    if name == "ProvideDocumentCommand"
                        && !matches!(self.eqtb.cs(tid), CsBinding::Undefined)
                    {
                        return None;
                    }
                    let (param_count, optional_default) =
                        self.parse_xparse_argspec(&spec_toks, span);
                    let mid = self.macros.alloc(MacroDef {
                        name: tid,
                        param_count,
                        prefix_tokens: Vec::new(),
                        param_delimiters: vec![Vec::new(); param_count as usize],
                        optional_default,
                        long: true,
                        outer: false,
                        protected: false,
                        body: Self::compile_param_slots(&raw_body),
                    });
                    self.eqtb.set_cs(tid, CsBinding::Macro(mid), false);
                    self.maybe_collect_macros();
                }
            }
            "NewDocumentEnvironment"
            | "RenewDocumentEnvironment"
            | "ProvideDocumentEnvironment"
            | "DeclareDocumentEnvironment" => {
                let env_name = self.read_braced_or_word_text();
                let spec_toks = self.read_macro_arg();
                let beg_raw = self.read_macro_arg();
                let end_raw = self.read_macro_arg();
                let clean = env_name.trim();
                if !clean.is_empty() {
                    let beg_id = self.interner.intern(clean);
                    let end_id = self.interner.intern(&format!("end{clean}"));
                    if name == "ProvideDocumentEnvironment"
                        && !matches!(self.eqtb.cs(beg_id), CsBinding::Undefined)
                    {
                        return None;
                    }
                    let (param_count, optional_default) =
                        self.parse_xparse_argspec(&spec_toks, span);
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
                    let end_clean: Vec<Token> = Self::compile_param_slots(&end_raw)
                        .into_iter()
                        .filter(|t| !matches!(t.kind, TokenKind::ParamSlot(_)))
                        .collect();
                    let end_mid = self.macros.alloc(MacroDef {
                        name: end_id,
                        param_count: 0,
                        prefix_tokens: Vec::new(),
                        param_delimiters: Vec::new(),
                        optional_default: None,
                        long: true,
                        outer: false,
                        protected: false,
                        body: end_clean,
                    });
                    self.eqtb.set_cs(beg_id, CsBinding::Macro(beg_mid), false);
                    self.eqtb.set_cs(end_id, CsBinding::Macro(end_mid), false);
                    self.maybe_collect_macros();
                }
            }
            _ => {}
        }
        None
    }

    pub(in crate::vm) fn handle_wave3_pkg_macro_cmd(
        &mut self,
        cs_id: CsId,
        span: SourceSpan,
    ) -> Option<StomachCommand> {
        let name = self.bound_prim_name(cs_id).to_string();
        match name.as_str() {
            "NeedsTeXFormat" | "ProvidesPackage" | "ProvidesClass" | "ProvidesFile" => {
                let _ = self.read_macro_arg();
                let _ = self.try_read_bracket_tokens();
            }
            "DeclareOption" => {
                if self.consume_optional_star() {
                    let _ = self.read_macro_arg();
                } else {
                    let _ = self.read_macro_arg();
                    let _ = self.read_macro_arg();
                }
            }
            "ExecuteOptions" | "fxsetup" => {
                let _ = self.read_macro_arg();
            }
            "ProcessOptions" => {
                let _ = self.consume_optional_star();
            }
            "includepdfset" => {
                let opts = self.read_macro_arg();
                let opt_s = self.tokens_to_serialized_tex(&opts);
                self.define_simple_macro("__ftx_incpdf_opts", 0, &opt_s, span);
            }
            "@latex@error" => {
                let msg = self.read_braced_or_word_text();
                let _help = self.read_macro_arg();
                self.report(Severity::Warning, span, msg);
            }
            "PackageError" | "ClassError" => {
                let pkg = self.read_braced_or_word_text();
                let msg = self.read_braced_or_word_text();
                let _help = self.read_macro_arg();
                self.report(Severity::Warning, span, format!("{}: {}", pkg.trim(), msg.trim()));
            }
            "@latex@warning" => {
                let _ = self.read_macro_arg();
            }
            "PackageWarning" | "ClassWarning" => {
                let _ = self.read_macro_arg();
                let _ = self.read_macro_arg();
            }
            "startlocaldefs" | "endlocaldefs" | "draft" => {}
            "FXRegisterAuthor" => {
                let pfx = self.read_braced_or_word_text();
                let _env = self.read_macro_arg();
                let _author = self.read_macro_arg();
                let p = pfx.trim();
                if !p.is_empty() {
                    for suf in ["note", "warning", "error", "fatal"] {
                        let id = self.interner.intern(&format!("{p}{suf}"));
                        self.eqtb.set_cs(
                            id,
                            CsBinding::Primitive(PrimId::LatexNoopOptOneArg as u16),
                            false,
                        );
                    }
                }
            }
            "acrodefplural" => {
                let _ = self.read_macro_arg();
                let _ = self.try_read_bracket_tokens();
                let _ = self.read_macro_arg();
            }
            "newcites" => {
                let sufs = self.read_braced_or_word_text();
                let _hdr = self.read_macro_arg();
                for s in sufs.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                    for (stem, prim) in [
                        ("cite", PrimId::Cite),
                        ("citep", PrimId::Cite),
                        ("citet", PrimId::CiteT),
                        ("nocite", PrimId::LatexNoopOptOneArg),
                        ("bibliographystyle", PrimId::BibStyle),
                        ("bibliography", PrimId::Bibliography),
                    ] {
                        let id = self.interner.intern(&format!("{stem}{s}"));
                        self.eqtb
                            .set_cs(id, CsBinding::Primitive(prim as u16), true);
                    }
                }
            }
            _ => {}
        }
        None
    }

    pub(in crate::vm) fn handle_wave3_polish_cmd(
        &mut self,
        cs_id: CsId,
        span: SourceSpan,
    ) -> Option<StomachCommand> {
        let name = self.bound_prim_name(cs_id).to_string();
        match name.as_str() {
            "hyper@linkend" | "hyper@anchorend" | "acresetall" | "bodymatter"
            | "btasfinalcopy" | "twosides" | "twosidesedge" | "endfirsthead" | "endhead"
            | "endfoot" | "endlastfoot" | "sansmath" | "helveticabold" | "stackMath"
            | "stackText" | "endequation" | "endgather" | "endalign" | "endmultline"
            | "endflalign" | "endeqnarray" => {}
            "makezeustitle" => {
                return Some(self.make_title_command(span));
            }
            "mdfdefinestyle" | "DeclareCaptionFont" | "defstackgap" | "setstackgap"
            | "hyper@linkstart" | "altaffiltext" => {
                let _ = self.read_macro_arg();
                let _ = self.read_macro_arg();
            }
            "Xcline" => {
                let _ = self.read_macro_arg();
                let _ = self.read_macro_arg();
                self.approximate(span, "\\cline/\\cmidrule: partial rule drawn across the table");
                self.in_hmode_hint = false;
                return Some(StomachCommand::HRule {
                    height: Scaled::from_pt_f64(0.5),
                    width_opt: None,
                    vspace_before: Scaled::from_pt_f64(1.5),
                    vspace_after: Scaled::from_pt_f64(1.5),
                    span,
                });
            }
            "DefineVerbatimEnvironment" => {
                let env_name = self.read_braced_or_word_text();
                let _base = self.read_macro_arg();
                let _opts = self.read_macro_arg();
                self.approximate(span, "\\DefineVerbatimEnvironment: verbatim catcodes not applied");
                let clean = env_name.trim();
                if !clean.is_empty() {
                    self.define_simple_macro(clean, 0, "\\ttfamily", span);
                    self.define_simple_macro(&format!("end{clean}"), 0, "\\par", span);
                }
            }
            "citeN" | "shortciteN" => {
                let ct_id = self.interner.intern("citet");
                return self.dispatch_primitive(PrimId::CiteT, ct_id, span);
            }
            "citeANP" => {
                let ca_id = self.interner.intern("citeauthor");
                return self.dispatch_primitive(PrimId::CiteAuthor, ca_id, span);
            }
            "nameref" | "Nameref" => {
                self.approximate(span, format!("\\{name}: resolved as number instead of title"));
                let ar_id = self.interner.intern("autoref");
                return self.dispatch_primitive(PrimId::AutoRef, ar_id, span);
            }
            "harvardurl" => {
                let url_id = self.interner.intern("url");
                return self.dispatch_primitive(PrimId::Url, url_id, span);
            }
            "Hy@raisedlink" | "reflectbox" | "object" | "ensurestackMath" => {
                let _ = self.try_read_bracket_tokens();
                let body = self.read_macro_arg();
                if name == "reflectbox" {
                    self.approximate(span, "\\reflectbox: reflection dropped");
                }
                self.push_tokens(body);
            }
            "Centerstack" | "Vectorstack" | "Shortstack" => {
                let _ = self.try_read_bracket_tokens();
                let body = self.read_macro_arg();
                self.approximate(span, format!("\\{name}: line breaks flattened instead of stacked"));
                let mut filtered = Vec::with_capacity(body.len());
                for t in body {
                    if let TokenKind::ControlSeq(cid) = t.kind {
                        if matches!(self.interner.resolve(cid), "\\" | "newline" | "cr") {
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
                self.push_tokens(filtered);
            }
            "stackon" | "stackunder" | "stackanchor" => {
                let _ = self.try_read_bracket_tokens();
                let base = self.read_macro_arg();
                let _other = self.read_macro_arg();
                self.approximate(span, format!("\\{name}: stacked argument dropped"));
                self.push_tokens(base);
            }
            "authorblockN" | "authorblockA" | "authorrefmark" => {
                return self.handle_author_meta_cmd(cs_id, span);
            }
            "tablefootmark" => {
                let mk = self.read_braced_or_word_text();
                self.in_hmode_hint = true;
                self.push_scantokens_str(&format!("$^{{\\mathrm{{{}}}}}$", mk.trim()), span);
            }
            "tablefoottext" => {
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
            "tmark" | "sidecaption" => {
                let _ = self.try_read_bracket_tokens();
            }
            "article" => {
                let _ = self.try_read_bracket_tokens();
                let _atype = self.read_macro_arg();
                self.title_text = self.read_braced_or_word_text();
            }
            "algrenewtext" => {
                self.handle_algrenewtext();
            }
            "algnotext" => {
                let _ = self.try_read_bracket_tokens();
                let kw = self.read_braced_or_word_text();
                let clean = kw.trim().trim_start_matches('\\').to_ascii_lowercase();
                if !clean.is_empty() && !self.algo_cfg.alg_suppressed_ends.contains(&clean) {
                    self.algo_cfg.alg_suppressed_ends.push(clean);
                }
            }
            "savesymbol" => {
                let sname = self.read_braced_or_word_text();
                let clean = sname.trim();
                if let Some(sid) = self.interner.lookup(clean) {
                    let b = self.eqtb.cs(sid);
                    let orig_id = self.interner.intern(&format!("orig{clean}"));
                    self.eqtb.set_cs(orig_id, b, false);
                }
            }
            "restoresymbol" => {
                let pfx = self.read_braced_or_word_text();
                let sname = self.read_braced_or_word_text();
                let clean = sname.trim();
                let target_id = self.interner.intern(&format!("{}{clean}", pfx.trim()));
                if let Some(orig_id) = self.interner.lookup(&format!("orig{clean}")) {
                    let b = self.eqtb.cs(orig_id);
                    self.eqtb.set_cs(target_id, b, false);
                }
            }
            "bitbox" | "wordbox" => {
                let _ = self.try_read_bracket_tokens();
                let _sz = self.read_macro_arg();
                let content = self.read_macro_arg();
                self.approximate(span, format!("\\{name}: bytefield box approximated"));
                let mut out = content;
                out.extend(Self::str_to_other_tokens(" ", span));
                self.push_tokens(out);
            }
            "bitheader" => {
                let _ = self.try_read_bracket_tokens();
                let _ = self.read_macro_arg();
                self.approximate(span, "\\bitheader: bytefield header dropped");
            }
            "textonehalf" | "textonequarter" | "textthreequarters" | "textdegree" | "degree"
            | "textmu" | "textcelsius" => {
                let ch = match name.as_str() {
                    "textonehalf" => '\u{00bd}',
                    "textonequarter" => '\u{00bc}',
                    "textthreequarters" => '\u{00be}',
                    "textmu" => '\u{00b5}',
                    "textcelsius" => '\u{2103}',
                    _ => '\u{00b0}',
                };
                let font = if name == "textmu" {
                    self.ts1_font()
                } else {
                    self.eqtb.font()
                };
                self.in_hmode_hint = true;
                return Some(StomachCommand::Char {
                    ch,
                    font,
                    color_rgba: self.eqtb.color_rgba(),
                    span,
                });
            }
            "symbol" => {
                let s = self.read_braced_or_word_text();
                let st = s.trim();
                let code = if let Some(hex) = st.strip_prefix('"') {
                    u32::from_str_radix(hex.trim(), 16).unwrap_or(42)
                } else if let Some(oct) = st.strip_prefix('\'') {
                    u32::from_str_radix(oct.trim(), 8).unwrap_or(42)
                } else {
                    st.parse::<u32>().unwrap_or(42)
                };
                let ch = decode_cmr_slot_to_unicode((code & 0xff) as u8);
                self.in_hmode_hint = true;
                return Some(StomachCommand::Char {
                    ch,
                    font: self.eqtb.font(),
                    color_rgba: self.eqtb.color_rgba(),
                    span,
                });
            }
            "equation" | "gather" | "align" | "multline" | "flalign" | "eqnarray" => {
                self.in_hmode_hint = false;
                let custom_env = self.env_stack.last().and_then(|e| {
                    let end_id = self.interner.lookup(&format!("end{e}"))?;
                    if self.is_cs_defined_not_relax(end_id) {
                        Some(e.clone())
                    } else {
                        None
                    }
                });
                let enclosing = custom_env.unwrap_or_else(|| name.clone());
                let kind = match name.as_str() {
                    "equation" => DisplayKind::Single,
                    "gather" => DisplayKind::Gather,
                    "multline" => DisplayKind::Multline,
                    _ => DisplayKind::Align,
                };
                let (rows, menv) = self.scan_display(
                    math::MathEnd {
                        env: Some(enclosing.clone()),
                        ..Default::default()
                    },
                    kind,
                    true,
                );
                if enclosing != name {
                    if let Some(pos) = self.env_stack.iter().rposition(|e| e == &enclosing) {
                        self.env_stack.remove(pos);
                    }
                    self.close_group();
                }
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
            _ => {
                let _ = self.consume_optional_star();
                let _ = self.try_read_bracket_tokens();
                let _ = self.read_macro_arg();
            }
        }
        None
    }

    pub(in crate::vm) fn eval_wave4_kernel_expand(&mut self, cs_id: CsId, span: SourceSpan) -> Vec<Token> {
        let name = self.bound_prim_name(cs_id).to_string();
        match name.as_str() {
            "@title" => Self::str_to_other_tokens(&self.title_text.clone(), span),
            "@author" => Self::str_to_other_tokens(&self.author_text.clone(), span),
            "@date" => Self::str_to_other_tokens(&self.date_text.clone(), span),
            "@ifpackageloaded" | "@ifclassloaded" => {
                let pkg = self.read_braced_or_word_text();
                let yes = self.read_macro_arg();
                let no = self.read_macro_arg();
                let p = pkg.trim();
                let loaded = if name == "@ifpackageloaded" {
                    Self::is_emulated_package(p)
                } else {
                    matches!(
                        p,
                        "article" | "IEEEtran" | "acmart" | "revtex4-1" | "revtex4-2" | "revtex4"
                            | "amsart" | "llncs" | "elsarticle" | "imsart"
                    )
                };
                if loaded { yes } else { no }
            }
            "@ifpackagelater" | "@ifclasslater" => {
                let _pkg = self.read_macro_arg();
                let _date = self.read_macro_arg();
                let yes = self.read_macro_arg();
                let _no = self.read_macro_arg();
                yes
            }
            _ => Vec::new(),
        }
    }

    pub(in crate::vm) fn eval_wave4_string_expand(&mut self, cs_id: CsId, span: SourceSpan) -> Vec<Token> {
        let name = self.bound_prim_name(cs_id).to_string();
        match name.as_str() {
            "IfSubStr" | "IfBeginWith" | "IfEndWith" | "IfEq" | "IfStrEq" => {
                let _ = self.consume_optional_star();
                let a = self.read_braced_or_word_text();
                let b = self.read_braced_or_word_text();
                let yes = self.read_macro_arg();
                let no = self.read_macro_arg();
                let cond = match name.as_str() {
                    "IfSubStr" => a.contains(&b),
                    "IfBeginWith" => a.starts_with(&b),
                    "IfEndWith" => a.ends_with(&b),
                    _ => a.trim() == b.trim(),
                };
                if cond { yes } else { no }
            }
            "IfInteger" | "IfDecimal" => {
                let s = self.read_braced_or_word_text();
                let yes = self.read_macro_arg();
                let no = self.read_macro_arg();
                let ok = if name == "IfInteger" {
                    s.trim().parse::<i64>().is_ok()
                } else {
                    s.trim().parse::<f64>().is_ok()
                };
                if ok { yes } else { no }
            }
            "IfStrEqCase" => {
                let _ = self.consume_optional_star();
                let target = self.read_braced_or_word_text();
                let cases = self.read_macro_arg();
                let fallback = self.try_read_bracket_tokens().unwrap_or_default();
                let mut i = 0usize;
                let mut groups: Vec<Vec<Token>> = Vec::new();
                while i < cases.len() {
                    if self.is_begin_group_token(&cases[i]) {
                        i += 1;
                        let start = i;
                        let mut d = 1i32;
                        while i < cases.len() && d > 0 {
                            if self.is_begin_group_token(&cases[i]) {
                                d += 1;
                            } else if self.is_end_group_token(&cases[i]) {
                                d -= 1;
                            }
                            i += 1;
                        }
                        groups.push(cases[start..i.saturating_sub(1)].to_vec());
                    } else {
                        i += 1;
                    }
                }
                for pair in groups.chunks(2) {
                    if pair.len() == 2 {
                        let k_exp = self.expand_token_vec(pair[0].clone());
                        let k_s = self.tokens_to_plain_text(&k_exp);
                        if k_s.trim() == target.trim() {
                            return pair[1].clone();
                        }
                    }
                }
                fallback
            }
            "StrSubstitute" => {
                let _ = self.consume_optional_star();
                let cnt = self
                    .try_read_bracket_tokens()
                    .and_then(|t| self.tokens_to_plain_text(&t).trim().parse::<usize>().ok())
                    .unwrap_or(0);
                let s = self.read_braced_or_word_text();
                let pat = self.read_braced_or_word_text();
                let rep = self.read_braced_or_word_text();
                let res = if pat.is_empty() {
                    s
                } else if cnt == 0 {
                    s.replace(&pat, &rep)
                } else {
                    s.replacen(&pat, &rep, cnt)
                };
                if let Some(out_toks) = self.try_read_bracket_tokens() {
                    for t in out_toks {
                        if let Some(id) = self.token_to_definable_cs(t) {
                            let cname = self.interner.resolve(id).to_string();
                            self.define_simple_macro(&cname, 0, &res, span);
                            break;
                        }
                    }
                    Vec::new()
                } else {
                    Self::str_to_other_tokens(&res, span)
                }
            }
            "StrBehind" | "StrBefore" => {
                let _ = self.consume_optional_star();
                let _ = self.try_read_bracket_tokens();
                let s = self.read_braced_or_word_text();
                let sep = self.read_braced_or_word_text();
                let res = match s.split_once(&sep) {
                    Some((before, behind)) => {
                        if name == "StrBefore" {
                            before.to_string()
                        } else {
                            behind.to_string()
                        }
                    }
                    None => String::new(),
                };
                if let Some(out_toks) = self.try_read_bracket_tokens() {
                    for t in out_toks {
                        if let Some(id) = self.token_to_definable_cs(t) {
                            let cname = self.interner.resolve(id).to_string();
                            self.define_simple_macro(&cname, 0, &res, span);
                            break;
                        }
                    }
                    Vec::new()
                } else {
                    Self::str_to_other_tokens(&res, span)
                }
            }
            "StrLen" => {
                let s = self.read_braced_or_word_text();
                let res = s.chars().count().to_string();
                if let Some(out_toks) = self.try_read_bracket_tokens() {
                    for t in out_toks {
                        if let Some(id) = self.token_to_definable_cs(t) {
                            let cname = self.interner.resolve(id).to_string();
                            self.define_simple_macro(&cname, 0, &res, span);
                            break;
                        }
                    }
                    Vec::new()
                } else {
                    Self::str_to_other_tokens(&res, span)
                }
            }
            "isempty" => {
                let arg = self.read_macro_arg();
                let txt = self.tokens_to_plain_text(&arg);
                let tf = if txt.trim().is_empty() {
                    "\\iftrue"
                } else {
                    "\\iffalse"
                };
                self.tokenize_tex_snippet(tf, span)
            }
            _ => Vec::new(),
        }
    }

    pub(in crate::vm) fn handle_wave4_kernel_cmd(&mut self, cs_id: CsId, span: SourceSpan) -> Option<StomachCommand> {
        let name = self.bound_prim_name(cs_id).to_string();
        match name.as_str() {
            "@makeother" => {
                let arg = self.read_macro_arg();
                for t in arg {
                    match t.kind {
                        TokenKind::Char { ch, .. } => {
                            self.eqtb.set_catcode(ch, CatCode::Other, false);
                            break;
                        }
                        TokenKind::ControlSeq(id) => {
                            let s = self.interner.resolve(id);
                            if s.chars().count() == 1 {
                                let ch = s.chars().next().unwrap();
                                self.eqtb.set_catcode(ch, CatCode::Other, false);
                            }
                            break;
                        }
                        _ => {}
                    }
                }
            }
            "@sanitize" => {
                for ch in ['\\', '{', '}', '$', '&', '#', '^', '_', '%', '~'] {
                    self.eqtb.set_catcode(ch, CatCode::Other, false);
                }
            }
            "@title" | "@author" | "@date" | "@ifpackageloaded" | "@ifclassloaded"
            | "@ifpackagelater" | "@ifclasslater" => {
                let toks = self.eval_wave4_kernel_expand(cs_id, span);
                self.push_tokens(toks);
            }
            "addto" => {
                let target_toks = self.read_macro_arg();
                let extra = self.read_macro_arg();
                for t in target_toks {
                    if let Some(id) = self.token_to_definable_cs(t) {
                        let mut combined = match self.eqtb.cs(id) {
                            CsBinding::Macro(mid) => {
                                let old = self.macros.get(mid);
                                if old.param_count == 0 {
                                    old.body.clone()
                                } else {
                                    Vec::new()
                                }
                            }
                            _ => Vec::new(),
                        };
                        combined.extend(extra);
                        let mid = self.macros.alloc(MacroDef {
                            name: id,
                            param_count: 0,
                            prefix_tokens: Vec::new(),
                            param_delimiters: Vec::new(),
                            optional_default: None,
                            long: true,
                            outer: false,
                            protected: false,
                            body: combined,
                        });
                        self.eqtb.set_cs(id, CsBinding::Macro(mid), false);
                        break;
                    }
                }
            }
            "@startsection" => {
                let _sec_name = self.read_braced_or_word_text();
                let lvl_s = self.read_braced_or_word_text();
                for _ in 0..4 {
                    let _ = self.read_macro_arg();
                }
                self.approximate(span, "\\@startsection: custom spacing/style approximated");
                let lvl = lvl_s.trim().parse::<u8>().unwrap_or(3).clamp(1, 5);
                let star = self.consume_optional_star();
                let _toc = self.try_read_bracket_tokens();
                let title_toks = self.read_macro_arg();
                let clean_toks = self.strip_label_groups(&title_toks);
                let exp = self.expand_token_vec(clean_toks);
                let title = self.tokens_to_plain_text(&exp).replace('$', "");
                let rich_title = self.eval_tokens_to_inlines(
                    title_toks,
                    Scaled::from_pt_f64(self.base_font_pt.max(8.0)),
                    false,
                    span,
                );
                let (safe_offset, line) = self.current_safe_main_cursor();
                let number = if star || lvl >= 4 {
                    None
                } else {
                    Some(String::new())
                };
                return Some(StomachCommand::SectionHeading {
                    level: lvl.min(3),
                    number,
                    title,
                    rich_title,
                    span,
                    safe_offset,
                    line,
                });
            }
            "@footnotetext" | "blfootnote" | "unmarkedfntext" => {
                let _ = self.try_read_bracket_tokens();
                let body = self.read_macro_arg();
                let text = self.tokens_to_plain_text(&body);
                let fn_size = Scaled::from_pt_f64((self.base_font_pt - 2.0).max(7.0));
                let rich = self.eval_tokens_to_inlines(body, fn_size, false, span);
                return Some(StomachCommand::Footnote {
                    marker: String::new(),
                    inline_superscript: false,
                    text,
                    rich,
                    font_size: fn_size,
                    span,
                });
            }
            "usecounter" => {
                let cname = self.read_braced_or_word_text();
                let clean = cname.trim();
                if !clean.is_empty() {
                    let reg = self.ensure_latex_counter(clean);
                    self.eqtb.set_count(reg, 0, false);
                }
            }
            "newfont" => {
                let cmd_toks = self.read_macro_arg();
                let spec_s = self.read_braced_or_word_text();
                let tfm_name = spec_s
                    .split_whitespace()
                    .next()
                    .unwrap_or("cmr10")
                    .trim();
                let fk = self
                    .fonts
                    .shared_font(tfm_name, self.eqtb.font().size_sp, self.vfs);
                for t in cmd_toks {
                    if let Some(id) = self.token_to_definable_cs(t) {
                        self.eqtb.set_cs(id, CsBinding::FontDef(fk.tfm_id), false);
                        break;
                    }
                }
            }
            "thebibliography" => {
                let _widest = self.read_braced_or_word_text();
                self.rebind_at_empty_non_long();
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
            "endthebibliography" | "endsloppypar" | "endtrivlist" => {}
            "minipage" => {
                let _pos = self.try_read_bracket_tokens();
                let ht = self.try_read_bracket_tokens();
                let _inner = self.try_read_bracket_tokens();
                if ht.is_some_and(|t| !t.is_empty()) {
                    self.approximate(span, "minipage: fixed height ignored");
                }
                let w_toks = self.read_macro_arg();
                let w_str = self.tokens_to_serialized_tex(&w_toks);
                let sub_w = self.parse_dimen_from_str(&w_str);
                self.open_group();
                if sub_w.sp() > 0 {
                    self.eqtb.set_dimen(DimenReg::HSIZE, sub_w, false);
                    self.eqtb.set_dimen(DimenReg::FULL_TEXTWIDTH, sub_w, false);
                    self.eqtb.set_dimen(DimenReg::COLUMNWIDTH, sub_w, false);
                    self.eqtb.set_dimen(DimenReg::LATEX_LINEWIDTH, sub_w, false);
                }
                self.env_stack.push(String::from("__cmd_minipage"));
                return Some(StomachCommand::BeginSubfigure { width: sub_w, span });
            }
            "endminipage" => {
                if let Some(pos) = self.env_stack.iter().rposition(|e| e == "__cmd_minipage") {
                    self.env_stack.remove(pos);
                    self.close_group();
                    return Some(StomachCommand::EndSubfigure { span });
                }
            }
            "sloppypar" => {
                self.eqtb.set_count(CountReg::TOLERANCE, 9999, false);
                self.eqtb.set_dimen(
                    DimenReg::EMERGENCY_STRETCH,
                    Scaled::from_pt_f64(30.0),
                    false,
                );
            }
            "m@th" => {
                self.eqtb
                    .set_dimen(DimenReg::MATH_SURROUND, Scaled::ZERO, false);
            }
            "normalcolor" => {
                self.eqtb.set_color_rgba(0x0000_00ff, false);
            }
            "listfiles" | "makeFNbottom" | "makeFNmid" | "swapnumbers" | "popQED"
            | "singlespace" => {}
            "pushQED" | "spacing" => {
                let _ = self.read_macro_arg();
                if name == "spacing" {
                    self.approximate(span, "\\spacing: line spacing not changed");
                }
            }
            "appendixpage" => {
                let (safe_offset, line) = self.current_safe_main_cursor();
                return Some(StomachCommand::SectionHeading {
                    level: 1,
                    number: None,
                    title: String::from("Appendices"),
                    rich_title: Vec::new(),
                    span,
                    safe_offset,
                    line,
                });
            }
            "cline" => {
                let _ = self.read_macro_arg();
                self.approximate(span, "\\cline/\\cmidrule: dropped outside alignment");
            }
            "cmidrule" | "tabucline" => {
                let _ = self.try_read_bracket_tokens();
                let _ = self.try_read_paren_text();
                let _ = self.read_macro_arg();
                self.approximate(span, "\\cline/\\cmidrule: dropped outside alignment");
            }
            "addlinespace" => {
                let _ = self.try_read_bracket_tokens();
                self.approximate(span, "\\addlinespace: space dropped");
            }
            "specialrule" => {
                for _ in 0..3 {
                    let _ = self.read_macro_arg();
                }
                self.approximate(span, "\\specialrule/\\Xhline: dropped outside alignment");
            }
            _ => {}
        }
        None
    }

    pub(in crate::vm) fn handle_wave4_string_loop_cmd(
        &mut self,
        cs_id: CsId,
        span: SourceSpan,
    ) -> Option<StomachCommand> {
        let name = self.bound_prim_name(cs_id).to_string();
        match name.as_str() {
            "IfSubStr" | "IfBeginWith" | "IfEndWith" | "IfEq" | "IfStrEq" | "IfInteger"
            | "IfDecimal" | "IfStrEqCase" | "StrSubstitute" | "StrBehind" | "StrBefore"
            | "StrLen" | "isempty" => {
                let toks = self.eval_wave4_string_expand(cs_id, span);
                self.push_tokens(toks);
            }
            "foreach" => {
                let mut vars: Vec<CsId> = Vec::new();
                while let Some(tok) = self.next_raw_token() {
                    match tok.kind {
                        TokenKind::Char {
                            cat: CatCode::Space,
                            ..
                        }
                        | TokenKind::Char { ch: '/', .. } => continue,
                        TokenKind::Char { ch: '[', .. } => {
                            let mut d = 1i32;
                            while let Some(t2) = self.next_raw_token() {
                                match t2.kind {
                                    TokenKind::Char { ch: '[', .. } => d += 1,
                                    TokenKind::Char { ch: ']', .. } => {
                                        d -= 1;
                                        if d == 0 {
                                            break;
                                        }
                                    }
                                    _ => {}
                                }
                            }
                        }
                        TokenKind::ControlSeq(id) => {
                            vars.push(id);
                        }
                        TokenKind::Char { ch: 'i', .. } => {
                            if let Some(t2) = self.next_raw_token() {
                                if matches!(t2.kind, TokenKind::Char { ch: 'n', .. }) {
                                    break;
                                }
                            }
                        }
                        _ => break,
                    }
                }
                let list_str = self.read_braced_or_word_text();
                let body = self.read_macro_arg();
                let raw_items: Vec<&str> = list_str.split(',').map(str::trim).collect();
                let mut expanded_items: Vec<String> = Vec::new();
                let mut idx = 0usize;
                while idx < raw_items.len() && expanded_items.len() < 256 {
                    if idx + 2 < raw_items.len()
                        && (raw_items[idx + 1] == "..." || raw_items[idx + 1] == "\\dots")
                    {
                        if let (Ok(a), Ok(b)) = (
                            raw_items[idx].parse::<i64>(),
                            raw_items[idx + 2].parse::<i64>(),
                        ) {
                            let step = if idx >= 1 {
                                raw_items[idx - 1]
                                    .parse::<i64>()
                                    .map(|prev| (a - prev).abs().max(1))
                                    .unwrap_or(1)
                            } else {
                                1
                            };
                            let mut v = a;
                            if a <= b {
                                while v <= b && expanded_items.len() < 256 {
                                    expanded_items.push(v.to_string());
                                    v += step;
                                }
                            } else {
                                while v >= b && expanded_items.len() < 256 {
                                    expanded_items.push(v.to_string());
                                    v -= step;
                                }
                            }
                            idx += 3;
                            continue;
                        }
                    }
                    if !raw_items[idx].is_empty() {
                        expanded_items.push(raw_items[idx].to_string());
                    }
                    idx += 1;
                }
                let mut out = Vec::new();
                for item in expanded_items {
                    out.push(Token::new(
                        TokenKind::Char {
                            ch: '{',
                            cat: CatCode::BeginGroup,
                        },
                        span,
                    ));
                    let parts: Vec<&str> = item.split('/').collect();
                    for (vi, &vid) in vars.iter().enumerate() {
                        let val = parts.get(vi).copied().unwrap_or(item.as_str()).trim();
                        out.push(Token::new(
                            TokenKind::ControlSeq(self.interner.intern("def")),
                            span,
                        ));
                        out.push(Token::new(TokenKind::ControlSeq(vid), span));
                        out.push(Token::new(
                            TokenKind::Char {
                                ch: '{',
                                cat: CatCode::BeginGroup,
                            },
                            span,
                        ));
                        out.extend(self.tokenize_tex_snippet(val, span));
                        out.push(Token::new(
                            TokenKind::Char {
                                ch: '}',
                                cat: CatCode::EndGroup,
                            },
                            span,
                        ));
                    }
                    out.extend(body.clone());
                    out.push(Token::new(
                        TokenKind::Char {
                            ch: '}',
                            cat: CatCode::EndGroup,
                        },
                        span,
                    ));
                }
                self.push_tokens(out);
            }
            "NewEnviron" | "RenewEnviron" => {
                let _ = self.consume_optional_star();
                let env_name = self.read_braced_or_word_text();
                let param_count = self
                    .try_read_bracket_tokens()
                    .and_then(|t| self.tokens_to_plain_text(&t).trim().parse::<u8>().ok())
                    .unwrap_or(0);
                let optional_default = self.try_read_bracket_tokens();
                let _opt2 = self.try_read_bracket_tokens();
                let wrap_code = self.read_macro_arg();
                let clean = env_name.trim();
                if !clean.is_empty() {
                    let body_cs = self.interner.intern("BODY");
                    let uses_body = wrap_code.iter().any(|t| t.kind == TokenKind::ControlSeq(body_cs));
                    if wrap_code.is_empty() || !uses_body {
                        // Environment discards `\BODY` (e.g. `\NewEnviron{killcontents}{}`):
                        // register `clean` to consume everything up to `\end{clean}` when empty,
                        // or run `wrap_code`.
                        let id = self.interner.intern(clean);
                        let compiled = Self::compile_param_slots(&wrap_code);
                        let mid = self.macros.alloc(MacroDef {
                            name: id,
                            param_count,
                            prefix_tokens: Vec::new(),
                            param_delimiters: vec![Vec::new(); param_count as usize],
                            optional_default,
                            long: true,
                            outer: false,
                            protected: false,
                            body: compiled,
                        });
                        self.eqtb.set_cs(id, CsBinding::Macro(mid), true);
                        self.define_simple_macro(&format!("end{clean}"), 0, "", span);
                    } else {
                        // Replace `\BODY` with empty and let the environment body stream naturally
                        self.approximate(span, format!("\\{name}: \\BODY streaming approximated"));
                        self.define_simple_macro("BODY", 0, "", span);
                        let id = self.interner.intern(clean);
                        let filtered: Vec<Token> = wrap_code
                            .into_iter()
                            .filter(|t| t.kind != TokenKind::ControlSeq(body_cs))
                            .collect();
                        let compiled = Self::compile_param_slots(&filtered);
                        let mid = self.macros.alloc(MacroDef {
                            name: id,
                            param_count,
                            prefix_tokens: Vec::new(),
                            param_delimiters: vec![Vec::new(); param_count as usize],
                            optional_default,
                            long: true,
                            outer: false,
                            protected: false,
                            body: compiled,
                        });
                        self.eqtb.set_cs(id, CsBinding::Macro(mid), true);
                        self.define_simple_macro(&format!("end{clean}"), 0, "", span);
                    }
                }
            }
            "excludecomment" => {
                let env_name = self.read_braced_or_word_text();
                let clean = env_name.trim();
                if !clean.is_empty() {
                    self.define_simple_macro(clean, 0, "\\iffalse", span);
                    self.define_simple_macro(&format!("end{clean}"), 0, "\\fi", span);
                }
            }
            "includecomment" => {
                let env_name = self.read_braced_or_word_text();
                let clean = env_name.trim();
                if !clean.is_empty() {
                    self.define_simple_macro(clean, 0, "", span);
                    self.define_simple_macro(&format!("end{clean}"), 0, "", span);
                }
            }
            "specialcomment" => {
                let env_name = self.read_braced_or_word_text();
                let beg = self.read_macro_arg();
                let end = self.read_macro_arg();
                let clean = env_name.trim();
                if !clean.is_empty() {
                    let bid = self.interner.intern(clean);
                    let m1 = self.macros.alloc(MacroDef {
                        name: bid,
                        param_count: 0,
                        prefix_tokens: Vec::new(),
                        param_delimiters: Vec::new(),
                        optional_default: None,
                        long: true,
                        outer: false,
                        protected: false,
                        body: beg,
                    });
                    self.eqtb.set_cs(bid, CsBinding::Macro(m1), true);
                    let eid = self.interner.intern(&format!("end{clean}"));
                    let m2 = self.macros.alloc(MacroDef {
                        name: eid,
                        param_count: 0,
                        prefix_tokens: Vec::new(),
                        param_delimiters: Vec::new(),
                        optional_default: None,
                        long: true,
                        outer: false,
                        protected: false,
                        body: end,
                    });
                    self.eqtb.set_cs(eid, CsBinding::Macro(m2), true);
                }
            }
            "xpatchcmd" => {
                let pc_id = self.interner.intern("patchcmd");
                return self.dispatch_primitive(PrimId::EtoolboxStmt, pc_id, span);
            }
            "newaliascnt" => {
                let new_c = self.read_braced_or_word_text();
                let old_c = self.read_braced_or_word_text();
                let reg = self.ensure_latex_counter(old_c.trim());
                let nc_cs = self.interner.intern(new_c.trim());
                self.eqtb.set_cs(nc_cs, CsBinding::CountDef(reg as u16), true);
            }
            "aliascntresetthe" => {
                let _ = self.read_macro_arg();
            }
            _ => {}
        }
        None
    }

    pub(in crate::vm) fn handle_wave4_misc_pkg_cmd(
        &mut self,
        cs_id: CsId,
        span: SourceSpan,
    ) -> Option<StomachCommand> {
        let name = self.bound_prim_name(cs_id).to_string();
        match name.as_str() {
            "algtext" => {
                self.handle_algtext();
            }
            "nllabel" => {
                let lbl_id = self.interner.intern("label");
                return self.dispatch_primitive(PrimId::Label, lbl_id, span);
            }
            "KwSty" | "underbar" => {
                let body = self.read_macro_arg();
                if name == "underbar" {
                    self.approximate(span, "\\underbar: underline dropped");
                }
                self.push_tokens(body);
            }
            "textproc" => {
                let sc_id = self.interner.intern("textsc");
                return self.dispatch_primitive(PrimId::TextWrapPass, sc_id, span);
            }
            "SetAlgorithmName" => {
                for _ in 0..3 {
                    let _ = self.read_macro_arg();
                }
            }
            "SetAlgoInsideSkip" | "SetEndCharOfAlgoLine" | "pgfkeys" | "SelectInputMappings"
            | "AddToShipoutPictureFG" | "AtBeginShipout" | "SetWatermarkText"
            | "cftpagenumbersoff" | "fxusetheme" | "fxsetface" | "setaddedmarkup" | "OutputFile"
            | "AppendGraphicsExtensions" | "quotingsetup" | "DeclareCaptionType"
            | "DeclareFloatFont" | "theoremsep" | "ocis" | "eads" | "tikzmark" | "motscles"
            | "tabto" | "runheading" | "enauthor" | "Volume" | "pubdiscuss" | "published" => {
                let _ = self.consume_optional_star();
                let _ = self.try_read_bracket_tokens();
                let _ = self.read_macro_arg();
            }
            "dontprintsemicolon" | "glsresetall" | "squeezetable" | "OnePageChapter"
            | "ToCisShort" | "LoFisShort" | "LoTisShort" | "fl" | "noautomath"
            | "appendixtables" | "appendixfigures" | "noappendix" => {}
            "mintinline" => {
                let _ = self.try_read_bracket_tokens();
                let _lang = self.read_braced_or_word_text();
                let text = self.read_raw_verb_inline(true);
                self.in_hmode_hint = true;
                return Some(StomachCommand::CodeInline { text, span });
            }
            "Rotatebox" => {
                let _ = self.try_read_bracket_tokens();
                let _deg = self.read_macro_arg();
                let body = self.read_macro_arg();
                self.approximate(span, "\\rotatebox: rotation dropped");
                self.push_tokens(body);
            }
            "resume" => {
                let body = self.read_macro_arg();
                let mut out = self.tokenize_tex_snippet("\\begin{abstract}", span);
                out.extend(body);
                out.extend(self.tokenize_tex_snippet("\\end{abstract}", span));
                self.push_tokens(out);
            }
            "now" => {
                self.push_tokens(Self::str_to_other_tokens("12:00", span));
            }
            "savestack" => {
                let cmd_toks = self.read_macro_arg();
                let body = self.read_macro_arg();
                for t in cmd_toks {
                    if let Some(id) = self.token_to_definable_cs(t) {
                        let m = self.macros.alloc(MacroDef {
                            name: id,
                            param_count: 0,
                            prefix_tokens: Vec::new(),
                            param_delimiters: Vec::new(),
                            optional_default: None,
                            long: true,
                            outer: false,
                            protected: false,
                            body,
                        });
                        self.eqtb.set_cs(id, CsBinding::Macro(m), false);
                        break;
                    }
                }
            }
            "reference" => {
                self.push_tex_snippet("\\par\\noindent ", span);
            }
            "tikzexternalize" | "setminted" | "definechangesauthor" | "loadglsentries"
            | "setcapindent" => {
                let _ = self.consume_optional_star();
                let _ = self.try_read_bracket_tokens();
                if self.peek_is_begin_group() {
                    let _ = self.read_macro_arg();
                }
            }
            "pgfmathdeclarefunction" | "epstopdfDeclareGraphicsRule" | "presetkeys"
            | "define@key" => {
                let n = if name == "epstopdfDeclareGraphicsRule" { 4 } else { 3 };
                for _ in 0..n {
                    let _ = self.try_read_bracket_tokens();
                    let _ = self.read_macro_arg();
                }
            }
            "pgfplotsboxplotvalue" => {
                let _ = self.read_macro_arg();
                self.push_tokens(Self::str_to_other_tokens("0", span));
            }
            "includestandalone" => {
                let opt_s = self
                    .try_read_bracket_tokens()
                    .map(|t| self.tokens_to_serialized_tex(&t))
                    .unwrap_or_default();
                let f = self.read_braced_or_word_text();
                let clean = f.trim();
                if self.try_resolve_graphic(clean).is_some()
                    || self.try_resolve_eps_graphic(clean).is_some()
                {
                    self.in_hmode_hint = true;
                    return Some(self.build_includegraphics_cmd(&opt_s, clean, span));
                }
                let tex_cand = if clean.ends_with(".tex") {
                    clean.to_string()
                } else {
                    format!("{clean}.tex")
                };
                if let Some(bytes) = self.lookup_virtual_or_vfs_bytes(&tex_cand) {
                    let fid = self.register_input_file(&tex_cand);
                    self.push_frame(InputFrame::from_source(fid, bytes, 0, 1));
                }
            }
            "added" => {
                let _ = self.try_read_bracket_tokens();
                let body = self.read_macro_arg();
                self.push_tokens(body);
            }
            "deleted" => {
                let _ = self.try_read_bracket_tokens();
                let _ = self.read_macro_arg();
            }
            "replaced" => {
                let _ = self.try_read_bracket_tokens();
                let new_t = self.read_macro_arg();
                let _old_t = self.read_macro_arg();
                self.push_tokens(new_t);
            }
            "WarningFilter" | "ErrorFilter" | "sidecaptionvpos" | "setkomafont" | "newdir"
            | "dept" | "advisor" | "nullbox" => {
                let _ = self.read_macro_arg();
                let _ = self.read_macro_arg();
            }
            "DeclareAcronym" => {
                let id = self.read_braced_or_word_text();
                let kv_toks = self.read_macro_arg();
                let kv_s = self.tokens_to_plain_text(&kv_toks);
                let mut short = id.trim().to_string();
                let mut long = short.clone();
                for part in kv_s.split(',') {
                    if let Some((k, v)) = part.split_once('=') {
                        let kt = k.trim();
                        let vt = v.trim().trim_matches(|c| c == '{' || c == '}').trim();
                        if kt == "short" && !vt.is_empty() {
                            short = vt.to_string();
                        } else if kt == "long" && !vt.is_empty() {
                            long = vt.to_string();
                        }
                    }
                }
                let k = id.trim();
                if !k.is_empty() {
                    self.define_simple_macro(&format!("__ftx_acr_s_{k}"), 0, &short, span);
                    self.define_simple_macro(&format!("__ftx_acr_l_{k}"), 0, &long, span);
                }
            }
            "newacro" => {
                let id = self.read_braced_or_word_text();
                let short_opt = self
                    .try_read_bracket_tokens()
                    .map(|t| self.tokens_to_plain_text(&t));
                let long = self.read_braced_or_word_text();
                let k = id.trim();
                let s = short_opt.as_deref().unwrap_or(k).trim();
                if !k.is_empty() {
                    self.define_simple_macro(&format!("__ftx_acr_s_{k}"), 0, s, span);
                    self.define_simple_macro(&format!("__ftx_acr_l_{k}"), 0, long.trim(), span);
                }
            }
            "newsiamremark" | "newsiamthm" => {
                let env_name = self.read_braced_or_word_text();
                let _ = self.try_read_bracket_tokens();
                let title = self.read_braced_or_word_text();
                let _ = self.try_read_bracket_tokens();
                let clean = env_name.trim().to_string();
                if !clean.is_empty() {
                    self.theorem_defs.insert(
                        clean,
                        TheoremEnvSpec {
                            title: title.trim().to_string(),
                            numbered: true,
                            counter_reg: CountReg::THEOREM_NO,
                            within_section: false,
                            italic_body: name == "newsiamthm",
                        },
                    );
                }
            }
            "spdefaulttheorem" => {
                let env_name = self.read_braced_or_word_text();
                let title = self.read_braced_or_word_text();
                let _ = self.read_macro_arg();
                let _ = self.read_macro_arg();
                let clean = env_name.trim().to_string();
                if !clean.is_empty() {
                    self.theorem_defs.insert(
                        clean,
                        TheoremEnvSpec {
                            title: title.trim().to_string(),
                            numbered: true,
                            counter_reg: CountReg::THEOREM_NO,
                            within_section: false,
                            italic_body: true,
                        },
                    );
                }
            }
            "frame" => {
                let _ = self.try_read_bracket_tokens();
                let body = self.read_macro_arg();
                self.push_tokens(body);
            }
            "alt" => {
                // Beamer `\alt<overlay>{default}{alternative}` or `\alt{a}{b}`
                while let Some(t) = self.next_raw_token() {
                    match t.kind {
                        TokenKind::Char {
                            cat: CatCode::Space,
                            ..
                        } => continue,
                        TokenKind::Char { ch: '<', .. } => {
                            while let Some(t2) = self.next_raw_token() {
                                if matches!(t2.kind, TokenKind::Char { ch: '>', .. }) {
                                    break;
                                }
                            }
                            break;
                        }
                        _ => {
                            self.back_input(t);
                            break;
                        }
                    }
                }
                let a = self.read_macro_arg();
                let _b = self.read_macro_arg();
                self.push_tokens(a);
            }
            "numprint" => {
                let unit_opt = self
                    .try_read_bracket_tokens()
                    .map(|t| self.tokens_to_plain_text(&t));
                let val = self.read_macro_arg();
                let mut out = val;
                if let Some(u) = unit_opt {
                    if !u.trim().is_empty() {
                        out.extend(Self::str_to_other_tokens(&format!(" {}", u.trim()), span));
                    }
                }
                self.push_tokens(out);
            }
            "ndash" => self.push_tex_snippet("--", span),
            "mdash" => self.push_tex_snippet("---", span),
            "Letter" => self.push_tokens(Self::str_to_other_tokens("\u{2709}", span)),
            "textchi" => self.push_tex_snippet("$\\chi$", span),
            "diaghead" => {
                let _ = self.try_read_paren_text();
                let _w = self.read_macro_arg();
                let a = self.read_macro_arg();
                let b = self.read_macro_arg();
                let mut out = a;
                out.extend(Self::str_to_other_tokens(" / ", span));
                out.extend(b);
                self.push_tokens(out);
            }
            "sidesubfloat" | "subtable" => {
                let sf_id = self.interner.intern("subfloat");
                return self.dispatch_primitive(PrimId::SubFloat, sf_id, span);
            }
            "otherdegrees" | "reader" | "dedication" => {
                let _ = self.try_read_bracket_tokens();
                let _ = self.read_macro_arg();
            }
            "includemovie" => {
                let _ = self.try_read_bracket_tokens();
                let _w = self.read_macro_arg();
                let _h = self.read_macro_arg();
                let _f = self.read_macro_arg();
                self.approximate(span, "\\includemovie: media placeholder dropped");
            }
            "black" => {
                self.eqtb.set_color_rgba(0x0000_00ff, false);
            }
            "rmi" => self.push_tex_snippet("\\mathrm{i}", span),
            "meter" | "nano" | "kilo" | "mega" | "giga" | "milli" | "centi" | "second"
            | "hertz" | "watt" | "volt" | "ampere" | "kelvin" | "gram" | "TeV" | "GeV" | "MeV"
            | "keV" | "eV" => {
                let u = match name.as_str() {
                    "meter" => "m",
                    "nano" => "n",
                    "kilo" => "k",
                    "mega" => "M",
                    "giga" => "G",
                    "milli" => "m",
                    "centi" => "c",
                    "second" => "s",
                    "hertz" => "Hz",
                    "watt" => "W",
                    "volt" => "V",
                    "ampere" => "A",
                    "kelvin" => "K",
                    "gram" => "g",
                    other => other,
                };
                self.push_tokens(Self::str_to_other_tokens(u, span));
            }
            _ => {}
        }
        None
    }

    pub(in crate::vm) fn define_simple_macro(
        &mut self,
        name: &str,
        param_count: u8,
        body_tex: &str,
        span: SourceSpan,
    ) {
        let id = self.interner.intern(name);
        let body = self.tokenize_tex_snippet(body_tex, span);
        let mid = self.macros.alloc(MacroDef {
            name: id,
            param_count,
            prefix_tokens: Vec::new(),
            param_delimiters: vec![Vec::new(); param_count as usize],
            optional_default: None,
            long: true,
            outer: false,
            protected: false,
            body,
        });
        self.eqtb.set_cs(id, CsBinding::Macro(mid), false);
    }

    pub(in crate::vm) fn push_tex_snippet(&mut self, s: &str, span: SourceSpan) {
        let toks = self.tokenize_tex_snippet(s, span);
        self.push_tokens(toks);
    }

    pub(crate) fn tokenize_tex_snippet(&mut self, s: &str, span: SourceSpan) -> Vec<Token> {
        let mut out = Vec::with_capacity(s.len());
        let mut chars = s.chars().peekable();
        while let Some(ch) = chars.next() {
            match ch {
                '\\' => {
                    let Some(&next) = chars.peek() else {
                        break;
                    };
                    if next.is_ascii_alphabetic() || next == '@' {
                        let mut name = String::new();
                        while let Some(&c2) = chars.peek() {
                            if c2.is_ascii_alphabetic() || c2 == '@' {
                                name.push(c2);
                                chars.next();
                            } else {
                                break;
                            }
                        }
                        while matches!(chars.peek(), Some(' ' | '\t')) {
                            chars.next();
                        }
                        let id = self.interner.intern(&name);
                        out.push(Token::new(TokenKind::ControlSeq(id), span));
                    } else {
                        let c2 = chars.next().unwrap();
                        let id = self.interner.intern(&c2.to_string());
                        out.push(Token::new(TokenKind::ControlSeq(id), span));
                    }
                }
                '#' => {
                    if let Some(&d) = chars.peek() {
                        if ('1'..='9').contains(&d) {
                            chars.next();
                            out.push(Token::new(TokenKind::ParamSlot((d as u8) - b'0'), span));
                            continue;
                        }
                    }
                    out.push(Token::new(
                        TokenKind::Char {
                            ch: '#',
                            cat: CatCode::Param,
                        },
                        span,
                    ));
                }
                '{' => out.push(Token::new(
                    TokenKind::Char {
                        ch: '{',
                        cat: CatCode::BeginGroup,
                    },
                    span,
                )),
                '}' => out.push(Token::new(
                    TokenKind::Char {
                        ch: '}',
                        cat: CatCode::EndGroup,
                    },
                    span,
                )),
                '$' => out.push(Token::new(
                    TokenKind::Char {
                        ch: '$',
                        cat: CatCode::MathShift,
                    },
                    span,
                )),
                '&' => out.push(Token::new(
                    TokenKind::Char {
                        ch: '&',
                        cat: CatCode::AlignTab,
                    },
                    span,
                )),
                '^' => out.push(Token::new(
                    TokenKind::Char {
                        ch: '^',
                        cat: CatCode::Superscript,
                    },
                    span,
                )),
                '_' => out.push(Token::new(
                    TokenKind::Char {
                        ch: '_',
                        cat: CatCode::Subscript,
                    },
                    span,
                )),
                '~' => out.push(Token::new(
                    TokenKind::Char {
                        ch: '~',
                        cat: CatCode::Active,
                    },
                    span,
                )),
                ' ' | '\t' | '\n' | '\r' => out.push(Token::new(
                    TokenKind::Char {
                        ch: ' ',
                        cat: CatCode::Space,
                    },
                    span,
                )),
                c if c.is_ascii_alphabetic() => out.push(Token::new(
                    TokenKind::Char {
                        ch: c,
                        cat: CatCode::Letter,
                    },
                    span,
                )),
                c => out.push(Token::new(
                    TokenKind::Char {
                        ch: c,
                        cat: CatCode::Other,
                    },
                    span,
                )),
            }
        }
        out
    }

    pub(in crate::vm) fn try_read_paren_text(&mut self) -> Option<String> {
        let mut skipped = Vec::new();
        while let Some(tok) = self.next_raw_token() {
            match tok.kind {
                TokenKind::Char {
                    cat: CatCode::Space,
                    ..
                } => skipped.push(tok),
                TokenKind::Char { ch: '(', .. } => {
                    let mut out = Vec::new();
                    let mut depth = 1i32;
                    while let Some(inner) = self.next_raw_token() {
                        match inner.kind {
                            TokenKind::Char { ch: '(', .. } => {
                                depth += 1;
                                out.push(inner);
                            }
                            TokenKind::Char { ch: ')', .. } => {
                                depth -= 1;
                                if depth == 0 {
                                    break;
                                }
                                out.push(inner);
                            }
                            _ => out.push(inner),
                        }
                    }
                    let exp = self.expand_zero_arg_macros(&out);
                    return Some(self.tokens_to_plain_text(&exp));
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

    pub(in crate::vm) fn eval_ifthenelse_cond(&mut self, cond_toks: &[Token]) -> bool {
        let mut i = 0usize;
        while i < cond_toks.len() {
            if let TokenKind::ControlSeq(cid) = cond_toks[i].kind {
                let cname = self.interner.resolve(cid).to_string();
                match cname.as_str() {
                    "NOT" | "not" => {
                        return !self.eval_ifthenelse_cond(&cond_toks[i + 1..]);
                    }
                    "boolean" => {
                        let rest = &cond_toks[i + 1..];
                        let bname = self
                            .tokens_to_plain_text(rest)
                            .split_whitespace()
                            .next()
                            .unwrap_or("")
                            .to_string();
                        if let Some(if_id) = self.interner.lookup(&format!("if{bname}")) {
                            if let CsBinding::Primitive(p) = self.eqtb.cs(if_id) {
                                return PrimId::from_u16(p) == Some(PrimId::IfTrue);
                            }
                        }
                        return false;
                    }
                    "isundefined" => {
                        for t in &cond_toks[i + 1..] {
                            if let TokenKind::ControlSeq(tid) = t.kind {
                                return matches!(self.eqtb.cs(tid), CsBinding::Undefined);
                            }
                        }
                        return true;
                    }
                    "equal" => {
                        let mut groups: Vec<String> = Vec::new();
                        let mut j = i + 1;
                        while j < cond_toks.len() && groups.len() < 2 {
                            if matches!(
                                cond_toks[j].kind,
                                TokenKind::Char {
                                    cat: CatCode::BeginGroup,
                                    ..
                                }
                            ) {
                                let mut d = 1i32;
                                let start = j + 1;
                                j += 1;
                                while j < cond_toks.len() && d > 0 {
                                    match cond_toks[j].kind {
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
                                    j += 1;
                                }
                                let slice = &cond_toks[start..j.saturating_sub(1)];
                                let exp = self.expand_token_vec(slice.to_vec());
                                groups.push(self.tokens_to_plain_text(&exp));
                            } else {
                                j += 1;
                            }
                        }
                        return groups.len() == 2 && groups[0].trim() == groups[1].trim();
                    }
                    _ => {}
                }
            }
            i += 1;
        }
        let exp = self.expand_token_vec(cond_toks.to_vec());
        let plain = self.tokens_to_plain_text(&exp);
        if let Some((l, r)) = plain.split_once('=') {
            return l.trim() == r.trim();
        }
        false
    }

    pub(in crate::vm) fn push_scantokens_str(&mut self, snippet: &str, span: SourceSpan) {
        if !snippet.is_empty() {
            self.push_frame(InputFrame::from_snippet(
                Arc::from(snippet.as_bytes()),
                span.line.max(1),
            ));
        }
    }
}
