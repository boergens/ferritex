//! Citations, cross-references, hyperref/cleveref, siunitx and bibliography-style macros.

use crate::vm::*;
use super::classes::LAYOUT_CLASS_REG;

/// Engine-private `Eqtb` count slot storing active citation/bibliography mode and flags.
/// Automatically snapshotted and hashed by `Checkpoint` with zero extra `TexVm` fields.
pub(in crate::vm) const CITE_STATE_REG: usize = CountReg::CITE_STATE;
const CITE_MODE_MASK: i32 = 0x07;
const CITE_MODE_PLAIN: i32 = 0;
const CITE_MODE_NUMBERS: i32 = 1;
const CITE_MODE_AUTHORYEAR: i32 = 2;
const CITE_FLAG_EXPLICIT: i32 = 1 << 3;
const CITE_FLAG_CITE_IS_CITEP: i32 = 1 << 4;
const CITE_FLAG_ALT_DELIM: i32 = 1 << 5;
const CITE_FLAG_SORT_COMPRESS: i32 = 1 << 6;
const CITE_FLAG_SUPER: i32 = 1 << 7;

const NATBIB_META_PREFIX: &str = "\x1FNB\x1F";
const NUM_META_PREFIX: &str = "\x1FNUM\x1F";

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::vm) enum ParsedBibLabel {
    Natbib {
        short_author: String,
        year: String,
        full_author: String,
        from_authoryear_macro: bool,
    },
    Manual(String),
}

#[derive(Clone, Debug)]
enum ResolvedCite {
    Natbib {
        num: usize,
        short_author: String,
        year: String,
        full_author: String,
    },
    Manual {
        num: usize,
        label: String,
    },
    Numeric {
        num: usize,
    },
}

impl<'a> TexVm<'a> {
    #[inline]
    fn cite_state(&self) -> i32 {
        self.eqtb.count(CITE_STATE_REG)
    }

    #[inline]
    fn cite_mode(&self) -> i32 {
        self.cite_state() & CITE_MODE_MASK
    }

    fn set_cite_state(&mut self, next: i32) {
        self.eqtb.set_count(CITE_STATE_REG, next, true);
    }

    fn is_authoryear_cite_mode(&self) -> bool {
        if self
            .env_stack
            .iter()
            .any(|e| matches!(e.as_str(), "mcitethebibliography" | "mcbibliography"))
        {
            return false;
        }
        self.cite_mode() == CITE_MODE_AUTHORYEAR
    }

    fn is_numeric_natbib_mode(&self) -> bool {
        if self
            .env_stack
            .iter()
            .any(|e| matches!(e.as_str(), "mcitethebibliography" | "mcbibliography"))
        {
            return true;
        }
        let mode = self.cite_mode();
        if mode == CITE_MODE_NUMBERS {
            return true;
        }
        if mode == CITE_MODE_AUTHORYEAR {
            return false;
        }
        let cls_kind = self.eqtb.count(LAYOUT_CLASS_REG) & 0xFF;
        matches!(
            cls_kind,
            1 | 2 | 3 | 6 | 7 | 8 | 9 | 20 | 21 | 22 | 23 | 26
        )
    }

    fn cite_delims(&self, authoryear: bool) -> (char, char) {
        let alt = (self.cite_state() & CITE_FLAG_ALT_DELIM) != 0;
        match (authoryear, alt) {
            (true, false) | (false, true) => ('(', ')'),
            (true, true) | (false, false) => ('[', ']'),
        }
    }

    pub(in crate::vm) fn apply_cite_style_options(&mut self, raw_opts: &str, explicit: bool) {
        let mut cur = self.cite_state();
        let mut new_mode: Option<i32> = None;
        let mut saw_round = false;
        let mut saw_square = false;
        for part in raw_opts.split(',') {
            let item = part.trim();
            if item.is_empty() {
                continue;
            }
            let key = item
                .split_once('=')
                .map(|(k, v)| (k.trim().to_ascii_lowercase(), Some(v.trim().to_ascii_lowercase())))
                .unwrap_or_else(|| (item.to_ascii_lowercase(), None));
            match (key.0.as_str(), key.1.as_deref()) {
                ("super", None | Some("true")) => {
                    new_mode = Some(CITE_MODE_NUMBERS);
                    cur |= CITE_FLAG_SUPER;
                }
                ("numbers" | "acmnumeric" | "ieee" | "numeric", None | Some("true")) => {
                    new_mode = Some(CITE_MODE_NUMBERS);
                    cur &= !CITE_FLAG_SUPER;
                }
                ("super", Some("false")) => {
                    cur &= !CITE_FLAG_SUPER;
                }
                ("numbers", Some("false")) => {
                    new_mode = Some(CITE_MODE_AUTHORYEAR);
                    cur &= !CITE_FLAG_SUPER;
                }
                (
                    "authoryear" | "acmauthoryear" | "ay" | "harvard" | "chicago",
                    None | Some("true"),
                ) => {
                    new_mode = Some(CITE_MODE_AUTHORYEAR);
                    cur &= !CITE_FLAG_SUPER;
                }
                ("citestyle" | "bibstyle" | "style", Some(v)) => {
                    if v == "super" {
                        new_mode = Some(CITE_MODE_NUMBERS);
                        cur |= CITE_FLAG_SUPER;
                    } else if matches!(v, "numbers" | "numeric" | "acmnumeric" | "ieee") {
                        new_mode = Some(CITE_MODE_NUMBERS);
                        cur &= !CITE_FLAG_SUPER;
                    } else if matches!(v, "authoryear" | "acmauthoryear" | "ay" | "harvard") {
                        new_mode = Some(CITE_MODE_AUTHORYEAR);
                        cur &= !CITE_FLAG_SUPER;
                    }
                }
                ("round" | "paren" | "parens", _) => saw_round = true,
                ("square" | "brackets", _) => saw_square = true,
                ("sort&compress" | "compress", None | Some("true")) => {
                    cur |= CITE_FLAG_SORT_COMPRESS;
                }
                _ => {}
            }
        }
        if let Some(m) = new_mode {
            cur = (cur & !CITE_MODE_MASK) | m;
            if explicit {
                cur |= CITE_FLAG_EXPLICIT;
            }
        }
        let eff_ay = (cur & CITE_MODE_MASK) == CITE_MODE_AUTHORYEAR;
        if (eff_ay && saw_square) || (!eff_ay && saw_round) {
            cur |= CITE_FLAG_ALT_DELIM;
        } else if (eff_ay && saw_round) || (!eff_ay && saw_square) {
            cur &= !CITE_FLAG_ALT_DELIM;
        }
        self.set_cite_state(cur);
    }

    pub(in crate::vm) fn prim_document_class_with_cite_hook(
        &mut self,
        span: SourceSpan,
    ) -> Option<StomachCommand> {
        if self.in_document {
            return self.prim_document_class(span);
        }
        let opts = self.try_read_bracket_tokens();
        let class_name = self.read_braced_or_word_text();
        let opt_plain = opts
            .as_ref()
            .map(|t| self.tokens_to_plain_text(t))
            .unwrap_or_default();
        let cls_base = class_name
            .trim()
            .rsplit('/')
            .next()
            .unwrap_or(class_name.trim())
            .to_ascii_lowercase();

        let has_opt = |needle: &str| {
            opt_plain
                .split(',')
                .any(|o| o.trim().eq_ignore_ascii_case(needle))
        };
        if has_opt("authoryear") || has_opt("harv") || has_opt("usenatbib") {
            self.set_cite_state(CITE_MODE_AUTHORYEAR | CITE_FLAG_EXPLICIT);
        } else if has_opt("numbers") || has_opt("super") || has_opt("sort&compress") {
            let mut st = CITE_MODE_NUMBERS | CITE_FLAG_EXPLICIT;
            if has_opt("super") {
                st |= CITE_FLAG_SUPER;
            }
            if has_opt("sort&compress") || has_opt("compress") {
                st |= CITE_FLAG_SORT_COMPRESS;
            }
            self.set_cite_state(st);
        } else if (self.cite_state() & CITE_FLAG_EXPLICIT) == 0 {
            match cls_base.as_str() {
                "achemso" => {
                    let super_off = opt_plain.split(',').any(|o| {
                        o.chars()
                            .filter(|c| !c.is_whitespace())
                            .collect::<String>()
                            .eq_ignore_ascii_case("super=false")
                    });
                    let mut st = CITE_MODE_NUMBERS | CITE_FLAG_SORT_COMPRESS;
                    if !super_off {
                        st |= CITE_FLAG_SUPER;
                    }
                    self.set_cite_state(st);
                }
                "revtex4-2" | "revtex4-1" | "revtex4" => {
                    self.set_cite_state(CITE_MODE_NUMBERS | CITE_FLAG_SORT_COMPRESS);
                }
                "ieeetran" | "ieeeconf" | "ieeecolor" | "ieeetran4pscc" | "elsarticle"
                | "elsart" | "elsart3p" | "elsart5p" | "acmart" | "aamas" | "acmlarge"
                | "acmsmall" | "acmtog" | "sigchi" | "sigconf" | "sig-alternate"
                | "sig-alternate-05-2015" | "acm_proc_article-sp" | "sigplanconf" | "llncs"
                | "lncs" | "iopart"
                | "jhep" | "mdpi" | "spie" | "lipics" | "lipics-v2019" | "lipics-v2021" => {
                    self.set_cite_state(CITE_MODE_NUMBERS);
                }
                "mnras" | "mn2e" | "aa" | "aastex" | "aastex62" | "aastex63" | "aastex631"
                | "emulateapj" | "jmlr" => {
                    self.set_cite_state(CITE_MODE_AUTHORYEAR);
                }
                _ => {}
            }
        }

        let mut replay = Vec::new();
        if let Some(ref opt_toks) = opts {
            replay.push(Token::new(
                TokenKind::Char {
                    ch: '[',
                    cat: CatCode::Other,
                },
                span,
            ));
            replay.extend_from_slice(opt_toks);
            replay.push(Token::new(
                TokenKind::Char {
                    ch: ']',
                    cat: CatCode::Other,
                },
                span,
            ));
        }
        replay.push(Token::new(
            TokenKind::Char {
                ch: '{',
                cat: CatCode::BeginGroup,
            },
            span,
        ));
        replay.extend(Self::str_to_other_tokens(&class_name, span));
        replay.push(Token::new(
            TokenKind::Char {
                ch: '}',
                cat: CatCode::EndGroup,
            },
            span,
        ));
        self.push_tokens(replay);
        self.prim_document_class(span)
    }

    pub(in crate::vm) fn prim_use_package_with_cite_hook(
        &mut self,
        span: SourceSpan,
    ) -> Option<StomachCommand> {
        let opts = self.try_read_bracket_tokens();
        let pkg = self.read_braced_or_word_text();
        let direct_opts = opts
            .as_ref()
            .map(|t| self.tokens_to_plain_text(t))
            .unwrap_or_default();
        let cls_opts = self.get_internal_str("__ftx_class_opts").unwrap_or_default();

        for raw_p in pkg.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            let base = raw_p
                .rsplit('/')
                .next()
                .unwrap_or(raw_p)
                .to_ascii_lowercase();
            let passed = self
                .get_internal_str(&format!("__ftx_opt_sty:{base}"))
                .unwrap_or_default();
            let combined = format!("{cls_opts},{passed},{direct_opts}");
            match base.as_str() {
                "natbib" => {
                    let prev_flags = self.cite_state() & CITE_FLAG_CITE_IS_CITEP;
                    let has_num = combined.split(',').any(|o| {
                        matches!(
                            o.trim().to_ascii_lowercase().as_str(),
                            "numbers" | "super"
                        )
                    });
                    let next_base = if has_num {
                        CITE_MODE_NUMBERS | CITE_FLAG_EXPLICIT | prev_flags
                    } else {
                        CITE_MODE_AUTHORYEAR | CITE_FLAG_EXPLICIT | prev_flags
                    };
                    self.set_cite_state(next_base);
                    self.apply_cite_style_options(&combined, true);
                }
                "overcite" | "achemso" => {
                    self.set_cite_state(
                        CITE_MODE_NUMBERS
                            | CITE_FLAG_EXPLICIT
                            | CITE_FLAG_SORT_COMPRESS
                            | CITE_FLAG_SUPER,
                    );
                }
                "cite" | "mcite" | "mciteplus" => {
                    self.set_cite_state(
                        CITE_MODE_NUMBERS | CITE_FLAG_EXPLICIT | CITE_FLAG_SORT_COMPRESS,
                    );
                }
                "apacite" | "harvard" | "chicago" | "named" | "astron" | "authordate1-4" => {
                    self.set_cite_state(CITE_MODE_AUTHORYEAR | CITE_FLAG_EXPLICIT);
                }
                _ => {
                    if base.starts_with("acl")
                        || base.starts_with("emnlp")
                        || base.starts_with("naacl")
                        || base.starts_with("eacl")
                        || base.starts_with("coling")
                        || base.starts_with("conll")
                        || base.starts_with("tacl")
                        || base.starts_with("ijcnlp")
                        || base.starts_with("aacl")
                    {
                        self.set_cite_state(
                            CITE_MODE_AUTHORYEAR | CITE_FLAG_EXPLICIT | CITE_FLAG_CITE_IS_CITEP,
                        );
                    } else if base.starts_with("icml")
                        || base.starts_with("jmlr")
                        || base.starts_with("aistats")
                        || base.starts_with("uai")
                        || base.starts_with("iclr")
                    {
                        let has_num = combined
                            .split(',')
                            .any(|o| o.trim().eq_ignore_ascii_case("numbers"));
                        if !has_num {
                            self.set_cite_state(CITE_MODE_AUTHORYEAR | CITE_FLAG_EXPLICIT);
                        }
                    } else if (base.starts_with("neurips") || base.starts_with("nips"))
                        && (self.cite_state() & CITE_FLAG_EXPLICIT) == 0
                    {
                        self.set_cite_state(CITE_MODE_NUMBERS);
                    }
                }
            }
        }

        let mut replay = Vec::new();
        if let Some(ref opt_toks) = opts {
            replay.push(Token::new(
                TokenKind::Char {
                    ch: '[',
                    cat: CatCode::Other,
                },
                span,
            ));
            replay.extend_from_slice(opt_toks);
            replay.push(Token::new(
                TokenKind::Char {
                    ch: ']',
                    cat: CatCode::Other,
                },
                span,
            ));
        }
        replay.push(Token::new(
            TokenKind::Char {
                ch: '{',
                cat: CatCode::BeginGroup,
            },
            span,
        ));
        replay.extend(Self::str_to_other_tokens(&pkg, span));
        replay.push(Token::new(
            TokenKind::Char {
                ch: '}',
                cat: CatCode::EndGroup,
            },
            span,
        ));
        self.push_tokens(replay);
        self.prim_use_package(span)
    }

    pub(in crate::vm) fn note_bib_style(&mut self, style_raw: &str) {
        let st = style_raw
            .trim()
            .rsplit('/')
            .next()
            .unwrap_or(style_raw.trim())
            .trim_end_matches(".bst")
            .to_ascii_lowercase();
        let cur = self.cite_state();
        if st.contains("acl_natbib") || st == "acl" {
            if (cur & CITE_FLAG_EXPLICIT) == 0 || (cur & CITE_MODE_MASK) == CITE_MODE_AUTHORYEAR {
                self.set_cite_state(
                    (cur & !CITE_MODE_MASK) | CITE_MODE_AUTHORYEAR | CITE_FLAG_CITE_IS_CITEP,
                );
            }
            return;
        }
        if (cur & CITE_FLAG_EXPLICIT) != 0 {
            return;
        }
        if st.starts_with("apsrev")
            || st.starts_with("aipnum")
            || st.starts_with("ieeetr")
            || st.starts_with("unsrt")
            || matches!(st.as_str(), "plain" | "abbrv" | "achemso" | "spmpsci")
            || st.contains("elsarticle-num")
            || st.starts_with("splncs")
        {
            self.set_cite_state((cur & !CITE_MODE_MASK) | CITE_MODE_NUMBERS);
        } else if st.contains("harv")
            || st.contains("-names")
            || st.starts_with("apalike")
            || st.starts_with("chicago")
            || matches!(
                st.as_str(),
                "mnras" | "aa" | "acmauthoryear" | "agsm" | "dcu" | "kluwer" | "aaai" | "named"
            )
            || st.starts_with("aasjournal")
        {
            self.set_cite_state((cur & !CITE_MODE_MASK) | CITE_MODE_AUTHORYEAR);
        }
    }

    fn collapse_bib_ws(s: &str) -> String {
        s.replace('~', " ")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    }

    fn bib_tokens_to_text(&self, slice: &[Token], drop_natexlab: bool) -> String {
        let mut out = String::new();
        let mut i = 0usize;
        while i < slice.len() {
            let tok = slice[i];
            match tok.kind {
                TokenKind::Char { ch, cat } => {
                    if !matches!(cat, CatCode::BeginGroup | CatCode::EndGroup) {
                        out.push(ch);
                    }
                    i += 1;
                }
                TokenKind::ControlSeq(id) => {
                    let name = self.interner.resolve(id);
                    match name {
                        "protect" | "relax" | "bgroup" | "egroup" => {
                            i += 1;
                        }
                        "natexlab" => {
                            i += 1;
                            let grp = self.take_bib_group_text(slice, &mut i, drop_natexlab);
                            if !drop_natexlab {
                                out.push_str(&grp);
                            }
                        }
                        "citenamefont" | "bibnamefont" | "bibfnamefont" | "latin" | "emph"
                        | "textit" | "textrm" | "textbf" | "textsc" | "Citename" | "citename" => {
                            i += 1;
                            let grp = self.take_bib_group_text(slice, &mut i, drop_natexlab);
                            out.push_str(&grp);
                        }
                        "harvardand" | "BBA" | "BBAA" => {
                            i += 1;
                            out.push('&');
                        }
                        "BOthers" | "BOthersPeriod" => {
                            i += 1;
                            out.push_str("et al.");
                        }
                        "'" | "`" | "\"" | "^" | "~" | "=" | "H" | "v" | "u" | "c" | "." | "d"
                        | "b" | "k" | "r" | "t" => {
                            i += 1;
                            let mut depth = 0i32;
                            let mut base_ch = ' ';
                            while i < slice.len() {
                                match slice[i].kind {
                                    TokenKind::Char {
                                        cat: CatCode::Space,
                                        ..
                                    } => i += 1,
                                    TokenKind::Char {
                                        cat: CatCode::BeginGroup,
                                        ..
                                    } => {
                                        depth += 1;
                                        i += 1;
                                    }
                                    TokenKind::Char {
                                        cat: CatCode::EndGroup,
                                        ..
                                    } => {
                                        i += 1;
                                        if depth <= 1 {
                                            break;
                                        }
                                        depth -= 1;
                                    }
                                    TokenKind::ControlSeq(cid) => {
                                        let cn = self.interner.resolve(cid);
                                        if cn == "i" {
                                            base_ch = 'i';
                                            i += 1;
                                        } else if cn == "j" {
                                            base_ch = 'j';
                                            i += 1;
                                        } else {
                                            break;
                                        }
                                        while depth > 0 && i < slice.len() {
                                            if self.is_end_group_token(&slice[i]) {
                                                depth -= 1;
                                            }
                                            i += 1;
                                        }
                                        break;
                                    }
                                    TokenKind::Char { ch, .. } => {
                                        base_ch = ch;
                                        i += 1;
                                        while depth > 0 && i < slice.len() {
                                            if self.is_end_group_token(&slice[i]) {
                                                depth -= 1;
                                            }
                                            i += 1;
                                        }
                                        break;
                                    }
                                    _ => break,
                                }
                            }
                            out.push(apply_latex_accent(name, base_ch));
                        }
                        _ => {
                            out.push_str(&self.tokens_to_plain_text(&[tok]));
                            i += 1;
                        }
                    }
                }
                TokenKind::ParamSlot(_) => i += 1,
            }
        }
        out
    }

    fn take_bib_group_text(&self, slice: &[Token], idx: &mut usize, drop_natexlab: bool) -> String {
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
        if *idx < slice.len() && self.is_begin_group_token(&slice[*idx]) {
            *idx += 1;
            let start = *idx;
            let mut d = 1i32;
            while *idx < slice.len() && d > 0 {
                if self.is_begin_group_token(&slice[*idx]) {
                    d += 1;
                } else if self.is_end_group_token(&slice[*idx]) {
                    d -= 1;
                    if d == 0 {
                        let res = self.bib_tokens_to_text(&slice[start..*idx], drop_natexlab);
                        *idx += 1;
                        return res;
                    }
                }
                *idx += 1;
            }
            return self.bib_tokens_to_text(&slice[start..*idx], drop_natexlab);
        }
        if *idx < slice.len() {
            let single = [slice[*idx]];
            *idx += 1;
            return self.bib_tokens_to_text(&single, drop_natexlab);
        }
        String::new()
    }

    fn unwrap_outer_brace_slice<'b>(&self, slice: &'b [Token]) -> &'b [Token] {
        let mut s = slice;
        loop {
            while let Some(first) = s.first() {
                if matches!(
                    first.kind,
                    TokenKind::Char {
                        cat: CatCode::Space,
                        ..
                    }
                ) {
                    s = &s[1..];
                } else {
                    break;
                }
            }
            while let Some(last) = s.last() {
                if matches!(
                    last.kind,
                    TokenKind::Char {
                        cat: CatCode::Space,
                        ..
                    }
                ) {
                    s = &s[..s.len() - 1];
                } else {
                    break;
                }
            }
            if s.len() >= 2
                && self.is_begin_group_token(&s[0])
                && self.is_end_group_token(&s[s.len() - 1])
            {
                let mut depth = 0i32;
                let mut wraps_all = true;
                for (idx, t) in s.iter().enumerate() {
                    if self.is_begin_group_token(t) {
                        depth += 1;
                    } else if self.is_end_group_token(t) {
                        depth -= 1;
                        if depth == 0 && idx + 1 < s.len() {
                            wraps_all = false;
                            break;
                        }
                    }
                }
                if wraps_all && depth == 0 {
                    s = &s[1..s.len() - 1];
                    continue;
                }
            }
            break;
        }
        s
    }

    fn has_valid_natbib_year(year: &str, allow_empty: bool) -> bool {
        let y = year.trim();
        if y.is_empty() {
            return allow_empty;
        }
        let lower = y.to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            "in press" | "forthcoming" | "to appear" | "submitted" | "n.d." | "nd" | "unpub."
        ) {
            return true;
        }
        let bytes = y.as_bytes();
        if bytes.len() >= 4 {
            for win in bytes.windows(4) {
                if win.iter().all(|b| b.is_ascii_digit()) {
                    if let Ok(s) = core::str::from_utf8(win) {
                        if let Ok(n) = s.parse::<u16>() {
                            if (1000..=2999).contains(&n) {
                                return true;
                            }
                        }
                    }
                }
            }
        }
        false
    }

    pub(in crate::vm) fn split_natbib_short_year_long(
        raw: &str,
        natbib_hint: bool,
    ) -> Option<(String, String, String)> {
        let s = Self::collapse_bib_ws(raw);
        let open_idx = s.find('(')?;
        let short = s[..open_idx].trim();
        if short.is_empty() {
            return None;
        }
        let rest = &s[open_idx + 1..];
        let close_rel = rest.find(')')?;
        let year = rest[..close_rel].trim();
        let full = rest[close_rel + 1..].trim();
        let allow_empty = natbib_hint && full.is_empty();
        if !Self::has_valid_natbib_year(year, allow_empty) {
            return None;
        }
        Some((short.to_string(), year.to_string(), full.to_string()))
    }

    /// Parse `\bibitem[...]` optional bracket tokens into either structured `natbib`
    /// `(short_author, year, full_author)` metadata or a genuine manual short label (`Knuth84`).
    pub(in crate::vm) fn parse_bibitem_bracket_tokens(
        &self,
        toks: &[Token],
        drop_natexlab: bool,
    ) -> ParsedBibLabel {
        let expanded = self.expand_zero_arg_macros(toks);
        let slice = self.unwrap_outer_brace_slice(&expanded);
        let mut saw_natbib_cs = false;
        let mut i = 0usize;
        while i < slice.len() {
            if let TokenKind::ControlSeq(id) = slice[i].kind {
                let name = self.interner.resolve(id);
                match name {
                    "protect" | "relax" | "bgroup" | "egroup" => {
                        i += 1;
                        continue;
                    }
                    "citeauthoryear" => {
                        i += 1;
                        let g1 = Self::collapse_bib_ws(&self.take_bib_group_text(
                            slice,
                            &mut i,
                            drop_natexlab,
                        ));
                        let g2 = Self::collapse_bib_ws(&self.take_bib_group_text(
                            slice,
                            &mut i,
                            drop_natexlab,
                        ));
                        let mut probe = i;
                        while probe < slice.len()
                            && matches!(
                                slice[probe].kind,
                                TokenKind::Char {
                                    cat: CatCode::Space,
                                    ..
                                }
                            )
                        {
                            probe += 1;
                        }
                        if probe < slice.len() && self.is_begin_group_token(&slice[probe]) {
                            let g3 = Self::collapse_bib_ws(&self.take_bib_group_text(
                                slice,
                                &mut i,
                                drop_natexlab,
                            ));
                            let short = if !g2.is_empty() { g2 } else { g1.clone() };
                            let full = if !g1.is_empty() { g1 } else { short.clone() };
                            return ParsedBibLabel::Natbib {
                                short_author: short,
                                year: g3,
                                full_author: full,
                                from_authoryear_macro: true,
                            };
                        }
                        return ParsedBibLabel::Natbib {
                            short_author: g1.clone(),
                            year: g2,
                            full_author: g1,
                            from_authoryear_macro: true,
                        };
                    }
                    "astroncite" => {
                        i += 1;
                        let g1 = Self::collapse_bib_ws(&self.take_bib_group_text(
                            slice,
                            &mut i,
                            drop_natexlab,
                        ));
                        let g2 = Self::collapse_bib_ws(&self.take_bib_group_text(
                            slice,
                            &mut i,
                            drop_natexlab,
                        ));
                        return ParsedBibLabel::Natbib {
                            short_author: g1.clone(),
                            year: g2,
                            full_author: g1,
                            from_authoryear_macro: true,
                        };
                    }
                    "citename" | "Citename" => {
                        i += 1;
                        let raw_a = Self::collapse_bib_ws(&self.take_bib_group_text(
                            slice,
                            &mut i,
                            drop_natexlab,
                        ));
                        let short_a = raw_a.trim_end_matches([',', ' ']).trim().to_string();
                        let raw_y =
                            Self::collapse_bib_ws(&self.bib_tokens_to_text(&slice[i..], drop_natexlab));
                        let yr = raw_y
                            .trim()
                            .trim_start_matches('(')
                            .trim_end_matches(')')
                            .trim()
                            .to_string();
                        if !short_a.is_empty() && Self::has_valid_natbib_year(&yr, false) {
                            return ParsedBibLabel::Natbib {
                                short_author: short_a.clone(),
                                year: yr,
                                full_author: short_a,
                                from_authoryear_macro: true,
                            };
                        }
                        saw_natbib_cs = true;
                        continue;
                    }
                    "citenamefont" | "bibnamefont" | "bibfnamefont" | "natexlab" | "latin"
                    | "harvardand" | "BBA" | "BBAA" | "BOthers"
                    | "BOthersPeriod" => {
                        saw_natbib_cs = true;
                    }
                    _ => {}
                }
            }
            i += 1;
        }

        let plain = Self::collapse_bib_ws(&self.bib_tokens_to_text(slice, drop_natexlab));
        let natbib_hint = saw_natbib_cs || self.cite_mode() != CITE_MODE_PLAIN;
        if let Some((short_author, year, full_author)) =
            Self::split_natbib_short_year_long(&plain, natbib_hint)
        {
            ParsedBibLabel::Natbib {
                short_author,
                year,
                full_author,
                from_authoryear_macro: false,
            }
        } else {
            ParsedBibLabel::Manual(plain)
        }
    }

    fn encode_natbib_meta(
        num: usize,
        short_author: &str,
        year: &str,
        full_author: &str,
    ) -> String {
        format!("{NATBIB_META_PREFIX}{num}\x1F{short_author}\x1F{year}\x1F{full_author}")
    }

    fn decode_natbib_meta(raw: &str) -> Option<(usize, &str, &str, &str)> {
        let rest = raw.strip_prefix(NATBIB_META_PREFIX)?;
        let mut it = rest.splitn(4, '\x1F');
        let num = it.next()?.parse::<usize>().ok()?;
        let short_author = it.next()?;
        let year = it.next()?;
        let full_author = it.next().unwrap_or("");
        Some((num, short_author, year, full_author))
    }

    fn resolve_cite_entry(&mut self, kt: &str) -> ResolvedCite {
        let next_id = self.citations.len() + 1;
        let fallback_num = *self.citations.entry(kt.to_string()).or_insert(next_id);
        if let Some(raw) = self.citation_labels.get(kt) {
            if let Some((num, short_a, yr, full_a)) = Self::decode_natbib_meta(raw) {
                return ResolvedCite::Natbib {
                    num,
                    short_author: short_a.to_string(),
                    year: yr.to_string(),
                    full_author: full_a.to_string(),
                };
            }
            if let Some(num_s) = raw.strip_prefix(NUM_META_PREFIX) {
                let num = num_s.parse::<usize>().unwrap_or(fallback_num);
                return ResolvedCite::Numeric { num };
            }
            return ResolvedCite::Manual {
                num: fallback_num,
                label: raw.clone(),
            };
        }
        ResolvedCite::Numeric { num: fallback_num }
    }

    fn numeric_bib_indent_pt(&self) -> f64 {
        let cls_kind = self.eqtb.count(LAYOUT_CLASS_REG) & 0xFF;
        match cls_kind {
            0 if self.eqtb.count(CountReg::STANDARD_CLASS) != 0
                && self.eqtb.count(CountReg::CLASS_PT) >= 12 =>
            {
                24.1
            }
            1 => 21.66,
            2 => 16.0,
            _ => 20.5556,
        }
    }

    /// `dispatch_primitive` for `PrimId::BibItem`.
    pub(in crate::vm) fn prim_bibitem(&mut self, span: SourceSpan) -> Option<StomachCommand> {
        let raw_opt = self.try_read_bracket_tokens();
        let key = self.read_braced_or_word_text();
        let kt = key.trim().to_string();

        let seq = (self.eqtb.count(CountReg::ENUM_IV) + 1).max(1) as usize;
        self.eqtb.set_count(CountReg::ENUM_IV, seq as i32, false);
        let is_num_mode = self.is_numeric_natbib_mode();
        if seq == 1 {
            // Class-specific `thebibliography` font size & leading (`pdflatex` measured):
            // - REVTeX (`2`) & `elsarticle` (`7..=9`): `9pt / 10.5pt`
            // - `mn2e` / `mnras` (`10`): `8pt / 9.5pt`
            // - `iopart` (`12`) at 12pt: `10pt / 13pt` (`\small`)
            let bib_cls = self.eqtb.count(LAYOUT_CLASS_REG) & 0xFF;
            let bib_sz_bls = match bib_cls {
                1 => Some((8.0, 9.0)),
                2 | 7 | 8 | 9 => Some((9.0, 10.5)),
                10 => Some((8.0, 10.0)),
                12 if self.eqtb.count(CountReg::CLASS_PT) >= 12 => Some((10.0, 13.0)),
                _ => None,
            };
            if let Some((sz_pt, bls_pt)) = bib_sz_bls {
                let mut fk = self.eqtb.font();
                fk.size_sp = Scaled::from_pt_f64(sz_pt);
                self.eqtb.set_font(fk, false);
                self.eqtb.set_skip(
                    SkipReg::BASELINESKIP,
                    GlueSpec::fixed(Scaled::from_pt_f64(bls_pt)),
                    false,
                );
            }
            // `natbib.sty`: `\ifNAT@numbers \def\natexlab#1{}` so `1991{\natexlab{a}}` -> `1991`.
            if is_num_mode {
                if let (Some(nl_id), Some(gob_id)) = (
                    self.interner.lookup("natexlab"),
                    self.interner.lookup("@gobble"),
                ) {
                    let gob_b = self.eqtb.cs(gob_id);
                    if !matches!(gob_b, CsBinding::Undefined) {
                        self.eqtb.set_cs(nl_id, gob_b, false);
                    }
                }
            }
        }

        let num_indent = Scaled::from_pt_f64(self.numeric_bib_indent_pt());
        let is_achemso = (self.eqtb.count(LAYOUT_CLASS_REG) & 0xFF) == 26;
        let num_marker = if is_achemso {
            format!("({seq})")
        } else {
            format!("[{seq}]")
        };
        let dest = Some(format!("cite:{kt}"));
        let ig_id = self.interner.intern("ignorespaces");
        self.push_tokens(vec![Token::new(TokenKind::ControlSeq(ig_id), span)]);

        if let Some(opt_toks) = raw_opt {
            let parsed = self.parse_bibitem_bracket_tokens(&opt_toks, is_num_mode);
            match parsed {
                ParsedBibLabel::Natbib {
                    short_author,
                    year,
                    full_author,
                    from_authoryear_macro,
                } => {
                    self.citations.insert(kt.clone(), seq);
                    self.citation_labels.insert(
                        kt,
                        Self::encode_natbib_meta(seq, &short_author, &year, &full_author),
                    );
                    let authoryear = if is_num_mode {
                        false
                    } else {
                        self.is_authoryear_cite_mode() || from_authoryear_macro
                    };
                    if authoryear {
                        return Some(StomachCommand::ListItem {
                            marker: String::new(),
                            indent: Scaled::ZERO,
                            dest,
                            span,
                        });
                    }
                    return Some(StomachCommand::ListItem {
                        marker: num_marker,
                        indent: num_indent,
                        dest,
                        span,
                    });
                }
                ParsedBibLabel::Manual(clean) if !clean.is_empty() => {
                    let _ = *self.citations.entry(kt.clone()).or_insert(seq);
                    self.citation_labels.insert(kt, clean.clone());
                    let marker = format!("[{clean}]");
                    // Keep hanging indent compact (`20.56pt..=36pt`, matching `article.cls`
                    // `thebibliography` `\leftmargin`); oversized manual labels protrude cleanly
                    // on line 1 without crushing continuation lines.
                    let est_pt = ((marker.chars().count() as f64) * 5.0 + 5.0)
                        .clamp(self.numeric_bib_indent_pt(), 36.0);
                    return Some(StomachCommand::ListItem {
                        marker,
                        indent: Scaled::from_pt_f64(est_pt),
                        dest,
                        span,
                    });
                }
                ParsedBibLabel::Manual(_) => {}
            }
        }

        let prev = *self.citations.entry(kt.clone()).or_insert(seq);
        if prev != seq {
            self.citations.insert(kt.clone(), seq);
            self.citation_labels
                .insert(kt, format!("{NUM_META_PREFIX}{seq}"));
        }
        Some(StomachCommand::ListItem {
            marker: num_marker,
            indent: num_indent,
            dest,
            span,
        })
    }

    fn read_cite_optional_notes(&mut self) -> (Option<String>, Option<String>, bool) {
        let opt1 = self.try_read_bracket_tokens().map(|t| {
            let exp = self.expand_zero_arg_macros(&t);
            Self::collapse_bib_ws(&self.tokens_to_plain_text(&exp))
        });
        let opt2 = self.try_read_bracket_tokens().map(|t| {
            let exp = self.expand_zero_arg_macros(&t);
            Self::collapse_bib_ws(&self.tokens_to_plain_text(&exp))
        });
        let had_any_bracket = opt1.is_some() || opt2.is_some();
        let (pre, post) = match (opt1, opt2) {
            (Some(a), Some(b)) => (
                Some(a).filter(|s| !s.is_empty()),
                Some(b).filter(|s| !s.is_empty()),
            ),
            (Some(a), None) => (None, Some(a).filter(|s| !s.is_empty())),
            (None, Some(b)) => (None, Some(b).filter(|s| !s.is_empty())),
            (None, None) => (None, None),
        };
        (pre, post, had_any_bracket)
    }

    /// `dispatch_primitive` for `PrimId::Cite`.
    pub(in crate::vm) fn prim_cite(&mut self, span: SourceSpan) -> Option<StomachCommand> {
        let cname = self
            .scan_status
            .cur_cs
            .map(|id| self.bound_prim_name(id).to_string())
            .unwrap_or_else(|| String::from("cite"));
        let star = self.consume_optional_star();
        let (pre_note, post_note, had_brackets) = self.read_cite_optional_notes();
        let keys = self.read_braced_or_word_text();

        let is_online = matches!(cname.as_str(), "onlinecite" | "citenum" | "citen");
        let is_yearpar = matches!(cname.as_str(), "citeyearpar" | "shortcite");
        let is_bare_alp = matches!(cname.as_str(), "citealp" | "Citealp");
        let authoryear = !is_online && self.is_authoryear_cite_mode();

        let mut parts = Vec::new();
        let mut first_key: Option<String> = None;

        // In standard `natbib` author-year mode, `\cite{k}` without `[...]` acts like `\citet{k}`
        // ("Author (Year)") unless an ACL-style package redefined `\cite` to `\citep`.
        let plain_cite_as_citet = authoryear
            && cname == "cite"
            && !had_brackets
            && (self.cite_state() & CITE_FLAG_CITE_IS_CITEP) == 0;

        for k in keys.split(',') {
            let kt = k.trim();
            if kt.is_empty() {
                continue;
            }
            if first_key.is_none() {
                first_key = Some(kt.to_string());
            }
            let entry = self.resolve_cite_entry(kt);
            if is_online {
                let n = match entry {
                    ResolvedCite::Natbib { num, .. }
                    | ResolvedCite::Manual { num, .. }
                    | ResolvedCite::Numeric { num } => num,
                };
                parts.push(n.to_string());
                continue;
            }
            if is_yearpar {
                match entry {
                    ResolvedCite::Natbib { num, year, .. } => {
                        parts.push(if year.is_empty() {
                            num.to_string()
                        } else {
                            year
                        });
                    }
                    ResolvedCite::Manual { num, label } => {
                        let (_, yr) = Self::extract_author_year_from_cite(kt, Some(&label), num);
                        parts.push(yr);
                    }
                    ResolvedCite::Numeric { num } => {
                        if authoryear {
                            let (_, yr) = Self::extract_author_year_from_cite(kt, None, num);
                            parts.push(yr);
                        } else {
                            parts.push(num.to_string());
                        }
                    }
                }
                continue;
            }
            if authoryear {
                let (auth, yr) = match entry {
                    ResolvedCite::Natbib {
                        num,
                        short_author,
                        year,
                        full_author,
                    } => {
                        let a = if star && !full_author.is_empty() {
                            full_author
                        } else {
                            short_author
                        };
                        let y = if year.is_empty() {
                            num.to_string()
                        } else {
                            year
                        };
                        (a, y)
                    }
                    ResolvedCite::Manual { label, .. } => {
                        parts.push(label);
                        continue;
                    }
                    ResolvedCite::Numeric { num } => {
                        Self::extract_author_year_from_cite(kt, None, num)
                    }
                };
                if plain_cite_as_citet {
                    let (op, cl) = self.cite_delims(true);
                    parts.push(format!("{auth} {op}{yr}{cl}"));
                } else if (self.eqtb.count(LAYOUT_CLASS_REG) & 0xFF) == 10 {
                    // MNRAS / mn2e `natbib` style omits comma between author and year.
                    parts.push(format!("{auth} {yr}"));
                } else {
                    parts.push(format!("{auth}, {yr}"));
                }
            } else {
                match entry {
                    ResolvedCite::Natbib { num, .. } | ResolvedCite::Numeric { num } => {
                        parts.push(num.to_string());
                    }
                    ResolvedCite::Manual { label, .. } => {
                        parts.push(label);
                    }
                }
            }
        }

        if !authoryear
            && (self.cite_state() & CITE_FLAG_SORT_COMPRESS) != 0
            && parts.len() >= 2
            && parts.iter().all(|p| p.parse::<usize>().is_ok())
        {
            let mut nums: Vec<usize> = parts.iter().filter_map(|p| p.parse::<usize>().ok()).collect();
            nums.sort_unstable();
            nums.dedup();
            let mut compressed = Vec::new();
            let mut idx = 0usize;
            while idx < nums.len() {
                let start = nums[idx];
                let mut end = start;
                while idx + 1 < nums.len() && nums[idx + 1] == end + 1 {
                    idx += 1;
                    end = nums[idx];
                }
                if end >= start + 2 {
                    compressed.push(format!("{start}\u{2013}{end}"));
                } else if end == start + 1 {
                    compressed.push(start.to_string());
                    compressed.push(end.to_string());
                } else {
                    compressed.push(start.to_string());
                }
                idx += 1;
            }
            parts = compressed;
        }

        let is_super = !authoryear
            && !is_online
            && !is_bare_alp
            && !is_yearpar
            && !had_brackets
            && (self.cite_state() & CITE_FLAG_SUPER) != 0;

        if is_super {
            // `natbib` / `achemso` superscript citation (`\unskip` pulls any preceding space
            // before the superscript, and if the following token is a word letter/digit rather
            // than space or punctuation, e.g. `long. \cite{...}For`, restore an interword space
            // after the superscript so the two words can break cleanly).
            let needs_space_after = if let Some(nt) = self.next_raw_token() {
                let add = matches!(
                    nt.kind,
                    TokenKind::Char { ch, cat }
                        if cat == CatCode::Letter
                            || (cat == CatCode::Other
                                && !matches!(ch, '.' | ',' | ';' | ':' | '!' | '?' | ')' | ']' | '\'' | '-'))
                );
                self.back_input(nt);
                add
            } else {
                false
            };
            let core_tex = parts.join(",").replace('\u{2013}', "--");
            let sup_snip = format!("\\raise 0.75ex\\hbox{{{{\\normalfont\\scriptsize {core_tex}}}}}");
            let mut seq = self.tokenize_tex_snippet("\\unskip\\penalty 10000\\kern 1pt ", span);
            if self.hyperref_cfg.enabled {
                if let Some(fk) = first_key {
                    let lnk_id = self.interner.intern("__ftx_super_cite_lnk");
                    self.eqtb
                        .set_cs(lnk_id, CsBinding::Primitive(PrimId::AuthorMeta as u16), true);
                    seq.push(Token::new(TokenKind::ControlSeq(lnk_id), span));
                    seq.push(Token::new(
                        TokenKind::Char {
                            ch: '{',
                            cat: CatCode::BeginGroup,
                        },
                        span,
                    ));
                    seq.extend(Self::str_to_other_tokens(&fk, span));
                    seq.push(Token::new(
                        TokenKind::Char {
                            ch: '}',
                            cat: CatCode::EndGroup,
                        },
                        span,
                    ));
                    seq.push(Token::new(
                        TokenKind::Char {
                            ch: '{',
                            cat: CatCode::BeginGroup,
                        },
                        span,
                    ));
                    seq.extend(self.tokenize_tex_snippet(&sup_snip, span));
                    seq.push(Token::new(
                        TokenKind::Char {
                            ch: '}',
                            cat: CatCode::EndGroup,
                        },
                        span,
                    ));
                    if needs_space_after {
                        seq.push(Token::new(
                            TokenKind::Char {
                                ch: ' ',
                                cat: CatCode::Space,
                            },
                            span,
                        ));
                    }
                    self.push_tokens(seq);
                    return None;
                }
            }
            seq.extend(self.tokenize_tex_snippet(&sup_snip, span));
            if needs_space_after {
                seq.push(Token::new(
                    TokenKind::Char {
                        ch: ' ',
                        cat: CatCode::Space,
                    },
                    span,
                ));
            }
            self.push_tokens(seq);
            return None;
        }

        let formatted = if is_online || is_bare_alp {
            let sep = if authoryear { "; " } else { ", " };
            let core = parts.join(sep);
            match (&pre_note, &post_note) {
                (Some(pre), Some(pn)) => format!("{pre} {core}, {pn}"),
                (Some(pre), None) => format!("{pre} {core}"),
                (None, Some(pn)) => format!("{core}, {pn}"),
                (None, None) => core,
            }
        } else if plain_cite_as_citet {
            parts.join("; ")
        } else if is_yearpar {
            let (op, cl) = self.cite_delims(authoryear || self.cite_mode() != CITE_MODE_PLAIN);
            let core = parts.join(", ");
            match (&pre_note, &post_note) {
                (Some(pre), Some(pn)) => format!("{op}{pre} {core}, {pn}{cl}"),
                (Some(pre), None) => format!("{op}{pre} {core}{cl}"),
                (None, Some(pn)) => format!("{op}{core}, {pn}{cl}"),
                (None, None) => format!("{op}{core}{cl}"),
            }
        } else {
            let (op, cl) = self.cite_delims(authoryear);
            let sep = if authoryear { "; " } else { ", " };
            let core = parts.join(sep);
            match (&pre_note, &post_note) {
                (Some(pre), Some(pn)) => format!("{op}{pre} {core}, {pn}{cl}"),
                (Some(pre), None) => format!("{op}{pre} {core}{cl}"),
                (None, Some(pn)) => format!("{op}{core}, {pn}{cl}"),
                (None, None) => format!("{op}{core}{cl}"),
            }
        };

        if self.hyperref_cfg.enabled {
            if let Some(fk) = first_key {
                return self.emit_hyperlink_with_text(
                    LinkTarget::InternalDest(format!("cite:{fk}")),
                    &formatted,
                    self.hyperref_cfg.cite_rgba,
                    self.hyperref_cfg.cite_border_rgba,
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
        let cname = self
            .scan_status
            .cur_cs
            .map(|id| self.bound_prim_name(id).to_string())
            .unwrap_or_else(|| String::from("citet"));
        let star = self.consume_optional_star() || cname == "citefullauthor";
        let (pre_note, post_note, _) = self.read_cite_optional_notes();
        let keys = self.read_braced_or_word_text();
        let is_citealt = matches!(cname.as_str(), "citealt" | "Citealt");
        let is_num = self.is_numeric_natbib_mode();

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
            let entry = self.resolve_cite_entry(kt);
            let (author_s, year_s, num_s) = match entry {
                ResolvedCite::Natbib {
                    num,
                    short_author,
                    year,
                    full_author,
                } => {
                    let a = if star && !full_author.is_empty() {
                        full_author
                    } else {
                        short_author
                    };
                    let y = if year.is_empty() {
                        num.to_string()
                    } else {
                        year
                    };
                    (a, y, num.to_string())
                }
                ResolvedCite::Manual { num, label } => {
                    let (a, y) = Self::extract_author_year_from_cite(kt, Some(&label), num);
                    (a, y, label)
                }
                ResolvedCite::Numeric { num } => {
                    let (a, y) = Self::extract_author_year_from_cite(kt, None, num);
                    (a, y, num.to_string())
                }
            };
            match prim {
                PrimId::CiteAuthor => parts.push(author_s),
                PrimId::CiteYear => parts.push(year_s),
                _ => {
                    let tag = if is_num { &num_s } else { &year_s };
                    if is_citealt {
                        let tail = match (&pre_note, &post_note) {
                            (Some(pre), Some(pn)) => format!("{pre} {tag}, {pn}"),
                            (Some(pre), None) => format!("{pre} {tag}"),
                            (None, Some(pn)) => format!("{tag}, {pn}"),
                            (None, None) => tag.clone(),
                        };
                        parts.push(format!("{author_s} {tail}"));
                    } else {
                        let (op, cl) = self.cite_delims(!is_num);
                        let bracket_part = match (&pre_note, &post_note) {
                            (Some(pre), Some(pn)) => format!("{op}{pre} {tag}, {pn}{cl}"),
                            (Some(pre), None) => format!("{op}{pre} {tag}{cl}"),
                            (None, Some(pn)) => format!("{op}{tag}, {pn}{cl}"),
                            (None, None) => format!("{op}{tag}{cl}"),
                        };
                        parts.push(format!("{author_s} {bracket_part}"));
                    }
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
                    self.hyperref_cfg.cite_border_rgba,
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
                let open_t = self.read_macro_arg();
                let _close_t = self.read_macro_arg();
                let _sep_t = self.read_macro_arg();
                let style_t = self.read_macro_arg();
                let _yrsep_t = self.read_macro_arg();
                let _common_t = self.read_macro_arg();
                let open_s = self.tokens_to_plain_text(&open_t);
                let style_s = self.tokens_to_plain_text(&style_t);
                let mut cur = self.cite_state();
                match style_s.trim() {
                    "n" | "s" => cur = (cur & !CITE_MODE_MASK) | CITE_MODE_NUMBERS | CITE_FLAG_EXPLICIT,
                    "a" => cur = (cur & !CITE_MODE_MASK) | CITE_MODE_AUTHORYEAR | CITE_FLAG_EXPLICIT,
                    _ => {}
                }
                let eff_ay = (cur & CITE_MODE_MASK) == CITE_MODE_AUTHORYEAR;
                if (eff_ay && open_s.trim() == "[") || (!eff_ay && open_s.trim() == "(") {
                    cur |= CITE_FLAG_ALT_DELIM;
                } else if (eff_ay && open_s.trim() == "(") || (!eff_ay && open_s.trim() == "[") {
                    cur &= !CITE_FLAG_ALT_DELIM;
                }
                self.set_cite_state(cur);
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
                let star1 = self.consume_optional_star();
                let cmd_toks = self.read_macro_arg();
                let (fmt_toks, full_form) = if star1 || self.consume_optional_star() {
                    (self.read_macro_arg(), false)
                } else {
                    let _shape = self.try_read_bracket_tokens();
                    let fmt = self.read_macro_arg();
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
                    (fmt, true)
                };
                let mut level_mask = 0i32;
                for t in &cmd_toks {
                    if let TokenKind::ControlSeq(id) = t.kind {
                        match self.interner.resolve(id) {
                            "section" | "chapter" | "part" => level_mask |= 1 << 0,
                            "subsection" => level_mask |= 1 << 1,
                            "subsubsection" => level_mask |= 1 << 2,
                            "paragraph" | "subparagraph" => level_mask |= 1 << 3,
                            _ => {}
                        }
                    }
                }
                if level_mask != 0 {
                    self.apply_section_font_spec_tokens(fmt_toks, level_mask);
                }
                if full_form {
                    self.approximate(span, "\\titleformat: heading format ignored");
                }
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
                let arg = self.read_macro_arg();
                if name == "setcitestyle" {
                    let s = self.tokens_to_plain_text(&arg);
                    self.apply_cite_style_options(&s, true);
                }
            }
        }
        None
    }

    pub(in crate::vm) fn eval_wave3_bib_expand(
        &mut self,
        cs_id: CsId,
        span: SourceSpan,
    ) -> Vec<Token> {
        let name = self.bound_prim_name(cs_id).to_string();
        match name.as_str() {
            "bibinfo" | "bibfield" => {
                let _field = self.read_macro_arg();
                self.read_macro_arg()
            }
            "harvardand" => Self::str_to_other_tokens("and", span),
            "harvardyearleft" => Self::str_to_other_tokens("(", span),
            "harvardyearright" => Self::str_to_other_tokens(")", span),
            "EndOfBibitem" => Vec::new(),
            _ => Vec::new(),
        }
    }

    pub(in crate::vm) fn handle_wave3_bib_astro_cmd(
        &mut self,
        cs_id: CsId,
        span: SourceSpan,
    ) -> Option<StomachCommand> {
        let name = self.bound_prim_name(cs_id).to_string();
        match name.as_str() {
            "biboptions" | "citestyle" => {
                let arg = self.read_macro_arg();
                let s = self.tokens_to_plain_text(&arg);
                self.apply_cite_style_options(&s, true);
            }
            "shortcites" | "mciteSetBstSublistMode" => {
                let _ = self.read_macro_arg();
            }
            "mciteSetBstMaxWidthForm" => {
                let _ = self.read_macro_arg();
                let _ = self.read_macro_arg();
            }
            "mcitedefaultmidpunct" | "mcitedefaultseppunct" | "mcitedefaultendpunct" => {}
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
                let abbr = self
                    .try_read_bracket_tokens()
                    .map(|t| Self::collapse_bib_ws(&self.tokens_to_plain_text(&t)));
                let full = Self::collapse_bib_ws(&self.read_braced_or_word_text());
                let year = Self::collapse_bib_ws(&self.read_braced_or_word_text());
                let key = self.read_braced_or_word_text();
                let kt = key.trim().to_string();
                let seq = (self.eqtb.count(CountReg::ENUM_IV) + 1).max(1) as usize;
                self.eqtb.set_count(CountReg::ENUM_IV, seq as i32, false);
                self.citations.insert(kt.clone(), seq);
                let short = abbr.filter(|s| !s.is_empty()).unwrap_or_else(|| full.clone());
                self.citation_labels.insert(
                    kt.clone(),
                    Self::encode_natbib_meta(seq, &short, &year, &full),
                );
                let ig_id = self.interner.intern("ignorespaces");
                self.push_tokens(vec![Token::new(TokenKind::ControlSeq(ig_id), span)]);
                let is_num = self.is_numeric_natbib_mode();
                if is_num {
                    return Some(StomachCommand::ListItem {
                        marker: format!("[{seq}]"),
                        indent: Scaled::from_pt_f64(self.numeric_bib_indent_pt()),
                        dest: Some(format!("cite:{kt}")),
                        span,
                    });
                }
                return Some(StomachCommand::ListItem {
                    marker: String::new(),
                    indent: Scaled::ZERO,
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
                        self.hyperref_cfg.link_border_rgba,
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
                        self.hyperref_cfg.link_border_rgba,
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
        if matches!(
            name.as_str(),
            "acmNumber" | "acmVolume" | "acmArticle" | "acmMonth" | "acmJournal"
        ) && self.handle_acm_journal_meta(&name, span)
        {
            return None;
        }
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
            "mciteBstWouldAddEndPuncttrue" => {
                self.define_simple_macro("EndOfBibitem", 0, "\\unskip.", span);
            }
            "mciteBstWouldAddEndPunctfalse" => {
                self.define_simple_macro("EndOfBibitem", 0, "", span);
            }
            "CurrentBib" => {}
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

    pub(in crate::vm) fn split_hypersetup_items(cfg: &str) -> Vec<&str> {
        let mut out = Vec::new();
        let mut start = 0usize;
        let mut brace_depth = 0usize;
        let mut bracket_depth = 0usize;
        for (i, ch) in cfg.char_indices() {
            match ch {
                '{' => brace_depth += 1,
                '}' => brace_depth = brace_depth.saturating_sub(1),
                '[' => bracket_depth += 1,
                ']' => bracket_depth = bracket_depth.saturating_sub(1),
                ',' if brace_depth == 0 && bracket_depth == 0 => {
                    out.push(&cfg[start..i]);
                    start = i + 1;
                }
                _ => {}
            }
        }
        out.push(&cfg[start..]);
        out
    }

    pub(in crate::vm) fn apply_hypersetup_str(&mut self, cfg: &str) {
        for kv in Self::split_hypersetup_items(cfg) {
            let item = kv.trim();
            if item.is_empty() {
                continue;
            }
            if matches!(item, "colorlinks" | "ocgcolorlinks") {
                self.hyperref_cfg.colorlinks = true;
                self.hyperref_cfg.hidelinks = false;
                continue;
            }
            if item == "hidelinks" {
                self.hyperref_cfg.colorlinks = false;
                self.hyperref_cfg.hidelinks = true;
                continue;
            }
            if let Some((k_raw, v_raw)) = item.split_once('=') {
                let k = k_raw.trim();
                let v = v_raw.trim().trim_matches(|c| c == '{' || c == '}').trim();
                match k {
                    "colorlinks" | "ocgcolorlinks" => {
                        let b = !v.eq_ignore_ascii_case("false");
                        self.hyperref_cfg.colorlinks = b;
                        if b {
                            self.hyperref_cfg.hidelinks = false;
                        }
                    }
                    "hidelinks" => {
                        let b = !v.eq_ignore_ascii_case("false");
                        if b {
                            self.hyperref_cfg.colorlinks = false;
                            self.hyperref_cfg.hidelinks = true;
                        } else {
                            self.hyperref_cfg.hidelinks = false;
                        }
                    }
                    "pdfborder" => {
                        let toks: Vec<&str> = v.split_whitespace().collect();
                        if !toks.is_empty()
                            && toks
                                .iter()
                                .all(|&t| matches!(t, "0" | "0.0" | "0pt" | "0bp"))
                        {
                            self.hyperref_cfg.hidelinks = true;
                        } else if !toks.is_empty() {
                            self.hyperref_cfg.hidelinks = false;
                        }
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
                    "linkbordercolor" => {
                        self.hyperref_cfg.link_border_rgba = self.color_palette.resolve(v);
                    }
                    "citebordercolor" => {
                        self.hyperref_cfg.cite_border_rgba = self.color_palette.resolve(v);
                    }
                    "urlbordercolor" | "filebordercolor" => {
                        self.hyperref_cfg.url_border_rgba = self.color_palette.resolve(v);
                    }
                    "allbordercolors" => {
                        let c = self.color_palette.resolve(v);
                        self.hyperref_cfg.link_border_rgba = c;
                        self.hyperref_cfg.cite_border_rgba = c;
                        self.hyperref_cfg.url_border_rgba = c;
                    }
                    _ => {}
                }
            }
        }
    }

    pub(in crate::vm) fn push_breakable_url_tokens(
        seq: &mut Vec<Token>,
        text: &str,
        penalty_id: CsId,
        relax_id: CsId,
        span: SourceSpan,
    ) {
        let chars: Vec<char> = text.chars().collect();
        for (i, &ch) in chars.iter().enumerate() {
            let cat = if ch == ' ' {
                CatCode::Space
            } else {
                CatCode::Other
            };
            seq.push(Token::new(TokenKind::Char { ch, cat }, span));
            if let Some(nx) = chars.get(i + 1).copied() {
                let is_url_break = match ch {
                    ':' => nx != '/',
                    '/' => nx != '/',
                    '.' | '?' | '&' | '=' | '_' | '#' | '~' | ',' | ';' | '-' => {
                        nx != ' ' && nx != '/'
                    }
                    _ => false,
                };
                if is_url_break {
                    seq.push(Token::new(TokenKind::ControlSeq(penalty_id), span));
                    for d in ['2', '0', '0'] {
                        seq.push(Token::new(
                            TokenKind::Char {
                                ch: d,
                                cat: CatCode::Other,
                            },
                            span,
                        ));
                    }
                    seq.push(Token::new(TokenKind::ControlSeq(relax_id), span));
                }
            }
        }
    }

    pub(in crate::vm) fn emit_hyperlink_with_text(
        &mut self,
        target: LinkTarget,
        text: &str,
        color_rgba: u32,
        border_color_rgba: u32,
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
        if matches!(target, LinkTarget::ExternalUrl(_)) || typewriter {
            let pen_id = self.interner.intern("penalty");
            let relax_id = self.interner.intern("relax");
            Self::push_breakable_url_tokens(&mut seq, text, pen_id, relax_id, span);
        } else {
            for ch in text.chars() {
                let cat = if ch == ' ' {
                    CatCode::Space
                } else {
                    CatCode::Other
                };
                seq.push(Token::new(TokenKind::Char { ch, cat }, span));
            }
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

        let border = if !self.hyperref_cfg.enabled
            || self.hyperref_cfg.colorlinks
            || self.hyperref_cfg.hidelinks
        {
            None
        } else {
            Some(border_color_rgba)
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

    pub(in crate::vm) fn normalize_href_url(raw_url: &str) -> String {
        let trimmed = raw_url.trim();
        if let Some(rest) = trimmed.strip_prefix("\\doibase") {
            let doi = rest
                .trim()
                .trim_start_matches('{')
                .trim_end_matches('}')
                .trim();
            return format!("http://dx.doi.org/{doi}");
        }
        trimmed.to_string()
    }

    pub(in crate::vm) fn emit_hyperlink_with_tokens(
        &mut self,
        target: LinkTarget,
        body_toks: Vec<Token>,
        color_rgba: u32,
        border_color_rgba: u32,
        typewriter: bool,
        span: SourceSpan,
    ) -> Option<StomachCommand> {
        let has_math = body_toks.iter().any(|t| match t.kind {
            TokenKind::Char {
                cat: CatCode::MathShift,
                ..
            } => true,
            TokenKind::ControlSeq(id) => matches!(self.interner.resolve(id), "(" | "ensuremath"),
            _ => false,
        });
        let end_id = self.interner.intern("__ferritex_endlink");
        let mut seq = Vec::with_capacity(body_toks.len() + 10);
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
        for mut tok in body_toks {
            if !has_math {
                if let TokenKind::Char {
                    ch,
                    cat: CatCode::Subscript | CatCode::Superscript,
                } = tok.kind
                {
                    tok.kind = TokenKind::Char {
                        ch,
                        cat: CatCode::Other,
                    };
                }
            }
            seq.push(tok);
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

        let border = if !self.hyperref_cfg.enabled
            || self.hyperref_cfg.colorlinks
            || self.hyperref_cfg.hidelinks
        {
            None
        } else {
            Some(border_color_rgba)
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
            if let Some((_, short_a, yr, _)) = Self::decode_natbib_meta(lbl) {
                let y = if yr.is_empty() {
                    fallback_num.to_string()
                } else {
                    yr.to_string()
                };
                return (short_a.to_string(), y);
            }
            if let Some((a, yr, _)) = Self::split_natbib_short_year_long(lbl, true) {
                if !a.is_empty() && !yr.is_empty() {
                    return (a, yr);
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
