//! ACM (`acmart`, `aamas`) and `sig-alternate` (`sig-alternate-05-2015`, `acm_proc_article-sp`)
//! front-matter metadata, author/affiliation state machine, CCS concepts, keywords, copyright
//! notices, and class-specific NFSS font-size tables.
//!
//! All state is stored in COW `Eqtb` internal token/string slots (`__ftx_acm_*`) so cold,
//! incremental, and parallel Pass-2 checkpoints stay bit-for-bit identical without adding fields
//! to `TexVm`.

use std::sync::Arc;

use crate::vm::*;
use super::classes::{
    LAYOUT_CLASS_REG, LAYOUT_FLAG_AAMAS, LAYOUT_FLAG_ACM_JOURNAL, LAYOUT_FLAG_ACM_LARGE,
    LAYOUT_FLAG_ACM_SIGCONF, LAYOUT_FLAG_SIG_ALTERNATE,
};
use super::journal_cls::{TOKS_RUNNING_AUTHOR, TOKS_RUNNING_TITLE};

/// Reserved engine-private `Eqtb` token register (`4120`, below `ToksReg::ALLOC_BASE = 4128`)
/// storing formatted conference info (`ConfShort, Date, Venue`) for `acmart` / `aamas` running headers.
pub(in crate::vm) const TOKS_ACM_CONF: usize = ToksReg::ACM_CONF;

#[derive(Clone, Default)]
struct ParsedAcmAffil {
    department: Vec<Token>,
    institution: Vec<Token>,
    streetaddress: Vec<Token>,
    city: Vec<Token>,
    state: Vec<Token>,
    postcode: Vec<Token>,
    country: Vec<Token>,
    free_text: Vec<Token>,
}

impl ParsedAcmAffil {
    fn is_empty(&self) -> bool {
        self.department.is_empty()
            && self.institution.is_empty()
            && self.streetaddress.is_empty()
            && self.city.is_empty()
            && self.state.is_empty()
            && self.postcode.is_empty()
            && self.country.is_empty()
            && self.free_text.is_empty()
    }
}

impl<'a> TexVm<'a> {
    #[inline]
    pub(in crate::vm) fn is_acm_or_sigalt_class(&self) -> bool {
        (self.eqtb.count(LAYOUT_CLASS_REG) & 0xFF) == 3
    }

    #[inline]
    pub(in crate::vm) fn is_sig_alternate_class(&self) -> bool {
        let f = self.eqtb.count(LAYOUT_CLASS_REG);
        (f & 0xFF) == 3 && (f & LAYOUT_FLAG_SIG_ALTERNATE) != 0
    }

    #[inline]
    pub(in crate::vm) fn is_acmart_class(&self) -> bool {
        let f = self.eqtb.count(LAYOUT_CLASS_REG);
        (f & 0xFF) == 3 && (f & LAYOUT_FLAG_SIG_ALTERNATE) == 0
    }

    #[inline]
    pub(in crate::vm) fn is_acm_journal_class(&self) -> bool {
        let f = self.eqtb.count(LAYOUT_CLASS_REG);
        (f & 0xFF) == 3 && (f & LAYOUT_FLAG_ACM_JOURNAL) != 0
    }

    #[inline]
    pub(in crate::vm) fn is_acm_sigconf_class(&self) -> bool {
        let f = self.eqtb.count(LAYOUT_CLASS_REG);
        (f & 0xFF) == 3 && (f & LAYOUT_FLAG_ACM_SIGCONF) != 0
    }

    #[inline]
    pub(in crate::vm) fn is_aamas_class(&self) -> bool {
        let f = self.eqtb.count(LAYOUT_CLASS_REG);
        (f & 0xFF) == 3 && (f & LAYOUT_FLAG_AAMAS) != 0
    }

    pub(in crate::vm) fn acm_maketitle_done(&mut self) -> bool {
        self.get_internal_str("__ftx_acm_maketitle_done")
            .is_some_and(|v| v == "1")
    }

    /// Initialize Eqtb-backed ACM / `sig-alternate` front-matter state and helper macros at
    /// `\documentclass`.
    pub(in crate::vm) fn init_acm_class_state(&mut self, opts: &[&str], span: SourceSpan) {
        let has_opt = |needle: &str| opts.iter().any(|o| o.eq_ignore_ascii_case(needle));
        for key in [
            "__ftx_acm_maketitle_done",
            "__ftx_acm_au_cnt",
            "__ftx_acm_grp_cnt",
            "__ftx_acm_grp_closed",
            "__ftx_acm_last_au",
            "__ftx_acm_title_note_cnt",
            "__ftx_acm_subtitle_note_cnt",
            "__ftx_acm_ccs_cnt",
            "__ftx_acm_has_keywords",
            "__ftx_acm_copyright",
            "__ftx_acm_year",
            "__ftx_acm_copyyear",
            "__ftx_acm_doi",
            "__ftx_acm_isbn",
            "__ftx_acm_price",
            "__ftx_acm_booktitle",
            "__ftx_acm_journal",
            "__ftx_acm_volume",
            "__ftx_acm_number",
            "__ftx_acm_article",
            "__ftx_acm_month",
            "__ftx_acm_conf_short",
            "__ftx_acm_conf_name",
            "__ftx_acm_conf_date",
            "__ftx_acm_conf_venue",
            "__ftx_acm_printacmref",
            "__ftx_acm_printccs",
            "__ftx_acm_short_title",
        ] {
            self.set_internal_str(key, "", span);
        }
        self.eqtb.set_toks(TOKS_ACM_CONF, None, true);
        self.eqtb.set_toks(TOKS_RUNNING_TITLE, None, true);
        self.eqtb.set_toks(TOKS_RUNNING_AUTHOR, None, true);
        if self.is_acmart_class() {
            let g = |w: f64, st: f64, sh: f64| {
                GlueSpec::new(
                    Scaled::from_pt_f64(w),
                    Scaled::from_pt_f64(st),
                    Scaled::from_pt_f64(sh),
                )
            };
            let fs = g(12.0, 6.0, 4.0);
            let tfs = g(15.0, 8.0, 5.0);
            self.eqtb.set_skip(SkipReg::LATEX_FLOATSEP, fs, true);
            self.eqtb.set_skip(SkipReg::LATEX_TEXTFLOATSEP, tfs, true);
            self.eqtb.set_skip(SkipReg::LATEX_INTEXTSEP, fs, true);
            self.eqtb.set_skip(SkipReg::LATEX_DBLFLOATSEP, fs, true);
            self.eqtb.set_skip(SkipReg::LATEX_DBLTEXTFLOATSEP, tfs, true);
            self.eqtb.set_skip(
                SkipReg::LATEX_ABOVECAPTIONSKIP,
                GlueSpec::fixed(Scaled::from_pt_f64(12.0)),
                true,
            );
            self.eqtb
                .set_skip(SkipReg::LATEX_BELOWCAPTIONSKIP, GlueSpec::ZERO, true);
        }
        self.set_internal_toks("__ftx_acm_subtitle_toks", Vec::new());
        self.set_internal_toks("__ftx_acm_keywords_toks", Vec::new());
        self.set_internal_str(
            "__ftx_acm_explicit_nonacm",
            if has_opt("nonacm") { "1" } else { "0" },
            span,
        );
        self.set_internal_str(
            "__ftx_acm_anonymous",
            if has_opt("anonymous") { "1" } else { "0" },
            span,
        );
        self.set_internal_str(
            "__ftx_acm_authordraft",
            if has_opt("authordraft") { "1" } else { "0" },
            span,
        );

        // Ensure standard ACM / sig-alternate user-overridable macros are defined (`\renewcommand`).
        for empty_mac in [
            "shortauthors",
            "shorttitle",
            "authors",
            "Description",
        ] {
            if self
                .interner
                .lookup(empty_mac)
                .map_or(true, |id| matches!(self.eqtb.cs(id), CsBinding::Undefined))
            {
                self.define_simple_macro(empty_mac, 0, "", span);
            }
        }
        for one_arg_noop in [
            "footnotetextcopyrightpermission",
            "footnotetextauthorsaddresses",
            "additionalauthors",
            "acmSubmissionID",
            "citestyle",
        ] {
            if self
                .interner
                .lookup(one_arg_noop)
                .map_or(true, |id| matches!(self.eqtb.cs(id), CsBinding::Undefined))
            {
                self.define_simple_macro(one_arg_noop, 1, "", span);
            }
        }
        if let Some(inst_id) = self.interner.lookup("acmDOI") {
            let b = self.eqtb.cs(inst_id);
            if matches!(b, CsBinding::Primitive(_)) {
                let cid = self.interner.intern("doi");
                if matches!(self.eqtb.cs(cid), CsBinding::Undefined) {
                    self.eqtb.set_cs(cid, b, true);
                }
            }
        }
        // Bind `\authornotemark` and `\eaddf` to `PrimId::AuthorMeta` via existing binding value.
        if let Some(inst_id) = self.interner.lookup("institution") {
            let b = self.eqtb.cs(inst_id);
            if matches!(b, CsBinding::Primitive(_)) {
                for alias in ["authornotemark", "eaddf"] {
                    let cid = self.interner.intern(alias);
                    if matches!(self.eqtb.cs(cid), CsBinding::Undefined) {
                        self.eqtb.set_cs(cid, b, true);
                    }
                }
            }
        }
    }

    /// Measured `pdflatex` NFSS size table `(font_size, baselineskip)` for `acmart` (`9pt` & `10pt`)
    /// and `sig-alternate` (`9pt` & `10pt`).
    pub(in crate::vm) fn acm_size_sp(class_pt: i32, flags: i32, size: LatexSize) -> (Scaled, Scaled) {
        use LatexSize::*;
        let is_sigalt = (flags & LAYOUT_FLAG_SIG_ALTERNATE) != 0;
        let is_manuscript = !is_sigalt
            && (flags & LAYOUT_FLAG_ACM_JOURNAL) != 0
            && (flags & LAYOUT_FLAG_ACM_LARGE) == 0
            && class_pt == 9;

        let (sz, bls) = if is_sigalt {
            if class_pt >= 10 {
                match size {
                    Tiny => (5.0, 6.0),
                    Script => (7.0, 8.0),
                    Footnote => (9.0, 10.0),
                    Small => (9.0, 10.5),
                    Normal => (10.0, 11.5),
                    Large => (12.0, 14.0),
                    Large2 => (14.4, 18.0),
                    Large3 => (17.28, 20.0),
                    Huge => (20.74, 25.0),
                    Huge2 => (24.88, 30.0),
                }
            } else {
                match size {
                    Tiny => (5.0, 6.0),
                    Script => (7.0, 8.0),
                    Footnote => (9.0, 9.0),
                    Small => (8.0, 9.0),
                    Normal => (9.0, 10.5),
                    Large => (12.0, 14.0),
                    Large2 => (14.4, 18.0),
                    Large3 => (17.28, 20.0),
                    Huge => (20.74, 25.0),
                    Huge2 => (24.88, 30.0),
                }
            }
        } else if is_manuscript {
            match size {
                Tiny => (5.0, 6.25),
                Script => (6.0, 8.75),
                Footnote => (7.0, 10.0),
                Small => (8.0, 12.5),
                Normal => (9.0, 13.75),
                Large => (10.0, 15.0),
                Large2 => (10.95, 16.25),
                Large3 => (12.0, 17.5),
                Huge => (14.4, 21.25),
                Huge2 => (17.28, 25.0),
            }
        } else if class_pt == 9 {
            // `acmart [sigconf]` / `aamas [sigconf]` (`9pt` base)
            match size {
                Tiny => (5.0, 6.0),
                Script => (6.0, 7.0),
                Footnote => (7.0, 7.8),
                Small => (8.0, 9.5),
                Normal => (9.0, 11.0),
                Large => (10.0, 12.0),
                Large2 => (10.95, 13.0),
                Large3 => (12.0, 14.0),
                Huge => (14.4, 17.0),
                Huge2 => (17.28, 20.0),
            }
        } else {
            // `acmart` `10pt` (`acmlarge`, `acmsmall`, `sigplan`)
            match size {
                Tiny => (5.0, 6.0),
                Script => (7.0, 8.0),
                Footnote => (8.0, 10.0),
                Small => (9.0, 11.0),
                Normal => (10.0, 12.0),
                Large => (10.95, 13.0),
                Large2 => (12.0, 14.0),
                Large3 => (14.4, 17.0),
                Huge => (17.28, 20.0),
                Huge2 => (20.74, 24.0),
            }
        };
        (Scaled::from_pt_f64(sz), Scaled::from_pt_f64(bls))
    }

    // =========================================================================
    // Metadata & Author/Affiliation Collection
    // =========================================================================

    pub(in crate::vm) fn reset_acm_maketitle_flag(&mut self, span: SourceSpan) {
        if self.is_acm_or_sigalt_class() {
            self.set_internal_str("__ftx_acm_maketitle_done", "0", span);
        }
    }

    fn set_acm_hdr_toks(&mut self, reg: usize, s: &str, span: SourceSpan) {
        let collapsed: String = s
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .replace("---", "\u{2014}")
            .replace("--", "\u{2013}");
        if collapsed.is_empty() {
            self.eqtb.set_toks(reg, None, true);
        } else {
            let toks = Self::str_to_other_tokens(&collapsed, span);
            self.eqtb.set_toks(reg, Some(Arc::new(toks)), true);
        }
    }

    pub(in crate::vm) fn capture_acm_title(
        &mut self,
        opt: Option<&[Token]>,
        raw: &[Token],
        span: SourceSpan,
    ) {
        if !self.is_acmart_class() || self.in_local_pkg_or_cls() {
            return;
        }
        let short_s = opt
            .map(|t| self.preview_tokens_without_thanks(t))
            .map(|s| s.split_whitespace().collect::<Vec<_>>().join(" "))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| {
                let full = self.preview_tokens_without_thanks(raw);
                full.split_whitespace().collect::<Vec<_>>().join(" ")
            });
        self.set_internal_str("__ftx_acm_short_title", &short_s, span);
        self.set_acm_hdr_toks(TOKS_RUNNING_TITLE, &short_s, span);
    }

    fn sync_acm_conf_hdr_toks(&mut self, span: SourceSpan) {
        let explicit_nonacm = self
            .get_internal_str("__ftx_acm_explicit_nonacm")
            .is_some_and(|v| v == "1");
        if explicit_nonacm || !self.is_acmart_class() {
            self.eqtb.set_toks(TOKS_ACM_CONF, None, true);
            return;
        }
        let cs = self
            .get_internal_str("__ftx_acm_conf_short")
            .unwrap_or_default();
        let cd = self
            .get_internal_str("__ftx_acm_conf_date")
            .unwrap_or_default();
        let cv = self
            .get_internal_str("__ftx_acm_conf_venue")
            .unwrap_or_default();
        let joined = [cs.trim(), cd.trim(), cv.trim()]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(", ");
        self.set_acm_hdr_toks(TOKS_ACM_CONF, &joined, span);
    }

    fn format_acm_short_authors(names: &[String]) -> String {
        match names.len() {
            0 => String::new(),
            1 => names[0].clone(),
            2 => format!("{} and {}", names[0], names[1]),
            3 | 4 => {
                let head = names[..names.len() - 1].join(", ");
                format!("{head}, and {}", names[names.len() - 1])
            }
            _ => format!("{} et al.", names[0]),
        }
    }

    pub(in crate::vm) fn record_acm_subtitle(&mut self, raw: Vec<Token>, _span: SourceSpan) {
        self.set_internal_toks("__ftx_acm_subtitle_toks", raw);
    }

    pub(in crate::vm) fn record_acm_author(&mut self, raw: Vec<Token>, span: SourceSpan) {
        let mut g = self.get_internal_usize("__ftx_acm_grp_cnt");
        if g == 0 {
            g = 1;
            self.set_internal_str("__ftx_acm_grp_cnt", "1", span);
        } else if self
            .get_internal_str("__ftx_acm_grp_closed")
            .is_some_and(|s| s == "1")
        {
            g += 1;
            self.set_internal_str("__ftx_acm_grp_cnt", &g.to_string(), span);
            self.set_internal_str("__ftx_acm_grp_closed", "0", span);
        }

        let k = self.get_internal_usize("__ftx_acm_au_cnt");
        self.set_internal_toks(&format!("__ftx_acm_au_toks_{k}"), raw);
        self.set_internal_str(&format!("__ftx_acm_au_grp_{k}"), &g.to_string(), span);
        self.set_internal_str(&format!("__ftx_acm_au_note_cnt_{k}"), "0", span);
        self.set_internal_str(&format!("__ftx_acm_au_marks_{k}"), "", span);
        self.set_internal_str(&format!("__ftx_acm_au_email_{k}"), "", span);
        self.set_internal_str("__ftx_acm_last_au", &k.to_string(), span);
        self.set_internal_str("__ftx_acm_au_cnt", &(k + 1).to_string(), span);
    }

    fn read_balanced_brace_slice(&self, toks: &[Token], start: usize) -> (Vec<Token>, usize) {
        let mut i = start;
        while i < toks.len()
            && matches!(
                toks[i].kind,
                TokenKind::Char {
                    cat: CatCode::Space,
                    ..
                }
            )
        {
            i += 1;
        }
        if i < toks.len() && matches!(toks[i].kind, TokenKind::Char { ch: '[', .. }) {
            let mut b = i + 1;
            while b < toks.len() {
                if matches!(toks[b].kind, TokenKind::Char { ch: ']', .. }) {
                    i = b + 1;
                    break;
                }
                b += 1;
            }
            while i < toks.len()
                && matches!(
                    toks[i].kind,
                    TokenKind::Char {
                        cat: CatCode::Space,
                        ..
                    }
                )
            {
                i += 1;
            }
        }
        if i >= toks.len() {
            return (Vec::new(), i);
        }
        if matches!(
            toks[i].kind,
            TokenKind::Char {
                cat: CatCode::BeginGroup,
                ..
            }
        ) {
            let mut depth = 1usize;
            let mut j = i + 1;
            let mut out = Vec::new();
            while j < toks.len() {
                match toks[j].kind {
                    TokenKind::Char {
                        cat: CatCode::BeginGroup,
                        ..
                    } => {
                        depth += 1;
                        out.push(toks[j]);
                    }
                    TokenKind::Char {
                        cat: CatCode::EndGroup,
                        ..
                    } => {
                        depth -= 1;
                        if depth == 0 {
                            return (out, j + 1);
                        }
                        out.push(toks[j]);
                    }
                    _ => out.push(toks[j]),
                }
                j += 1;
            }
            (out, j)
        } else {
            (vec![toks[i]], i + 1)
        }
    }

    fn trim_token_spaces(toks: &mut Vec<Token>) {
        while toks.first().is_some_and(|t| {
            matches!(
                t.kind,
                TokenKind::Char {
                    cat: CatCode::Space,
                    ..
                }
            )
        }) {
            toks.remove(0);
        }
        while toks.last().is_some_and(|t| {
            matches!(
                t.kind,
                TokenKind::Char {
                    cat: CatCode::Space,
                    ..
                }
            )
        }) {
            toks.pop();
        }
    }

    fn parse_acm_affiliation_tokens(&self, raw: &[Token], span: SourceSpan) -> ParsedAcmAffil {
        let mut parsed = ParsedAcmAffil::default();
        let mut i = 0usize;
        while i < raw.len() {
            if let TokenKind::ControlSeq(cid) = raw[i].kind {
                let cname = self.interner.resolve(cid);
                match cname {
                    "department" | "institution" | "streetaddress" | "city" | "state"
                    | "postcode" | "country" | "position" => {
                        let (mut arg, next_i) = self.read_balanced_brace_slice(raw, i + 1);
                        Self::trim_token_spaces(&mut arg);
                        i = next_i;
                        if cname == "position" || arg.is_empty() {
                            continue;
                        }
                        let slot = match cname {
                            "department" => &mut parsed.department,
                            "institution" => &mut parsed.institution,
                            "streetaddress" => &mut parsed.streetaddress,
                            "city" => &mut parsed.city,
                            "state" => &mut parsed.state,
                            "postcode" => &mut parsed.postcode,
                            "country" => &mut parsed.country,
                            _ => unreachable!(),
                        };
                        if !slot.is_empty() {
                            slot.extend(Self::str_to_other_tokens(", ", span));
                        }
                        slot.extend(arg);
                        continue;
                    }
                    _ => {}
                }
            }
            parsed.free_text.push(raw[i]);
            i += 1;
        }
        Self::trim_token_spaces(&mut parsed.free_text);
        // Strip solitary punctuation left between `\institution{...}` and `\country{...}`
        let ft_plain = self.tokens_to_plain_text(&parsed.free_text);
        if ft_plain
            .chars()
            .all(|c| c.is_whitespace() || matches!(c, ',' | ';' | '.'))
        {
            parsed.free_text.clear();
        }
        parsed
    }

    pub(in crate::vm) fn record_acm_affiliation(&mut self, raw: Vec<Token>, span: SourceSpan) {
        let parsed = self.parse_acm_affiliation_tokens(&raw, span);
        if parsed.is_empty() {
            return;
        }
        let mut g = self.get_internal_usize("__ftx_acm_grp_cnt");
        if g == 0 {
            g = 1;
            self.set_internal_str("__ftx_acm_grp_cnt", "1", span);
        }
        let aff_i = self.get_internal_usize(&format!("__ftx_acm_grp_aff_cnt_{g}"));
        let pfx = format!("__ftx_acm_grp_{g}_aff_{aff_i}");
        self.set_internal_toks(&format!("{pfx}_dept"), parsed.department);
        self.set_internal_toks(&format!("{pfx}_inst"), parsed.institution);
        self.set_internal_toks(&format!("{pfx}_street"), parsed.streetaddress);
        self.set_internal_toks(&format!("{pfx}_city"), parsed.city);
        self.set_internal_toks(&format!("{pfx}_state"), parsed.state);
        self.set_internal_toks(&format!("{pfx}_post"), parsed.postcode);
        self.set_internal_toks(&format!("{pfx}_country"), parsed.country);
        self.set_internal_toks(&format!("{pfx}_free"), parsed.free_text);
        self.set_internal_str(
            &format!("__ftx_acm_grp_aff_cnt_{g}"),
            &(aff_i + 1).to_string(),
            span,
        );
        // Once an affiliation is attached to the current author group, the next `\author` opens a new group.
        self.set_internal_str("__ftx_acm_grp_closed", "1", span);
    }

    pub(in crate::vm) fn record_acm_email(&mut self, raw_url: &str, span: SourceSpan) {
        let trimmed = raw_url.trim();
        if trimmed.is_empty() {
            return;
        }
        if self.is_sig_alternate_class() {
            // Inside `\author{...\alignauthor Name \\ \affaddr{...} \\ \email{...}}`
            let mut seq = vec![Token::new(
                TokenKind::Char {
                    ch: '\u{1D}',
                    cat: CatCode::Other,
                },
                span,
            )];
            seq.extend(self.url_str_to_roman_tokens(trimmed, span));
            self.push_tokens(seq);
            return;
        }
        let mut g = self.get_internal_usize("__ftx_acm_grp_cnt");
        if g == 0 {
            g = 1;
            self.set_internal_str("__ftx_acm_grp_cnt", "1", span);
        }
        let em_key = format!("__ftx_acm_grp_emails_{g}");
        let next = match self.get_internal_str(&em_key) {
            Some(existing) if !existing.trim().is_empty() => format!("{existing}\n{trimmed}"),
            _ => trimmed.to_string(),
        };
        self.set_internal_str(&em_key, &next, span);

        if let Some(last_s) = self.get_internal_str("__ftx_acm_last_au") {
            if let Ok(k) = last_s.trim().parse::<usize>() {
                let au_em_key = format!("__ftx_acm_au_email_{k}");
                let next_au = match self.get_internal_str(&au_em_key) {
                    Some(ex) if !ex.trim().is_empty() => format!("{ex}, {trimmed}"),
                    _ => trimmed.to_string(),
                };
                self.set_internal_str(&au_em_key, &next_au, span);
            }
        }
    }

    pub(in crate::vm) fn record_acm_note(
        &mut self,
        kind: &str,
        body: Vec<Token>,
        span: SourceSpan,
    ) {
        if body.is_empty() {
            return;
        }
        let has_authors = self.get_internal_usize("__ftx_acm_au_cnt") > 0;
        if kind == "subtitlenote" {
            let m = self.get_internal_usize("__ftx_acm_subtitle_note_cnt");
            self.set_internal_toks(&format!("__ftx_acm_subtitle_note_{m}"), body);
            self.set_internal_str("__ftx_acm_subtitle_note_cnt", &(m + 1).to_string(), span);
        } else if kind == "titlenote" || (kind == "thanks" && !has_authors) {
            let m = self.get_internal_usize("__ftx_acm_title_note_cnt");
            self.set_internal_toks(&format!("__ftx_acm_title_note_{m}"), body);
            self.set_internal_str("__ftx_acm_title_note_cnt", &(m + 1).to_string(), span);
        } else if let Some(last_s) = self.get_internal_str("__ftx_acm_last_au") {
            if let Ok(k) = last_s.trim().parse::<usize>() {
                let m = self.get_internal_usize(&format!("__ftx_acm_au_note_cnt_{k}"));
                self.set_internal_toks(&format!("__ftx_acm_au_note_{k}_{m}"), body);
                self.set_internal_str(
                    &format!("__ftx_acm_au_note_cnt_{k}"),
                    &(m + 1).to_string(),
                    span,
                );
            }
        }
    }

    pub(in crate::vm) fn record_acm_authornotemark(
        &mut self,
        opt: Option<Vec<Token>>,
        span: SourceSpan,
    ) {
        let idx = opt
            .as_ref()
            .and_then(|t| self.tokens_to_plain_text(t).trim().parse::<usize>().ok())
            .unwrap_or(1)
            .max(1);
        if let Some(last_s) = self.get_internal_str("__ftx_acm_last_au") {
            if let Ok(k) = last_s.trim().parse::<usize>() {
                let mkey = format!("__ftx_acm_au_marks_{k}");
                let sym = Self::fnsymbol_marker(idx);
                let next = match self.get_internal_str(&mkey) {
                    Some(ex) if !ex.is_empty() => format!("{ex}{sym}"),
                    _ => sym,
                };
                self.set_internal_str(&mkey, &next, span);
            }
        }
    }

    pub(in crate::vm) fn handle_acm_journal_meta(
        &mut self,
        name: &str,
        span: SourceSpan,
    ) -> bool {
        if !self.is_acm_or_sigalt_class() {
            return false;
        }
        match name {
            "alignauthor" => {
                let and_cs = self.interner.intern("__ferritex_and_col");
                self.push_tokens(vec![Token::new(TokenKind::ControlSeq(and_cs), span)]);
                true
            }
            "affaddr" => {
                let body = self.read_macro_arg();
                let aff_cs = self.interner.intern("__ferritex_affil_row");
                let mut seq = vec![Token::new(TokenKind::ControlSeq(aff_cs), span)];
                seq.extend(body);
                self.push_tokens(seq);
                true
            }
            "numberofauthors" => {
                let _ = self.read_macro_arg();
                true
            }
            "conferenceinfo" => {
                let n = self.read_braced_or_word_text().replace('~', " ");
                let dv = self.read_braced_or_word_text().replace('~', " ");
                self.set_internal_str("__ftx_acm_conf_short", n.trim(), span);
                self.set_internal_str("__ftx_acm_conf_name", n.trim(), span);
                self.set_internal_str("__ftx_acm_conf_date", dv.trim(), span);
                self.sync_acm_conf_hdr_toks(span);
                true
            }
            "acmConference" => {
                let short = self
                    .try_read_bracket_tokens()
                    .map(|t| self.tokens_to_plain_text(&t).replace('~', " "))
                    .unwrap_or_default();
                let cname = self.read_braced_or_word_text().replace('~', " ");
                let cdate = self.read_braced_or_word_text().replace('~', " ");
                let cvenue = self.read_braced_or_word_text().replace('~', " ");
                let eff_short = if short.trim().is_empty() {
                    cname.trim()
                } else {
                    short.trim()
                };
                self.set_internal_str("__ftx_acm_conf_short", eff_short, span);
                self.set_internal_str("__ftx_acm_conf_name", cname.trim(), span);
                self.set_internal_str("__ftx_acm_conf_date", cdate.trim(), span);
                self.set_internal_str("__ftx_acm_conf_venue", cvenue.trim(), span);
                self.sync_acm_conf_hdr_toks(span);
                true
            }
            "setcopyright" => {
                let v = self.read_braced_or_word_text();
                self.set_internal_str("__ftx_acm_copyright", v.trim(), span);
                true
            }
            "copyrightyear" | "CopyrightYear" => {
                let v = self.read_braced_or_word_text();
                self.set_internal_str("__ftx_acm_copyyear", v.trim(), span);
                true
            }
            "acmYear" => {
                let v = self.read_braced_or_word_text();
                self.set_internal_str("__ftx_acm_year", v.trim(), span);
                true
            }
            "acmDOI" | "doi" => {
                let v = self.read_verbatim_url_arg(false);
                self.set_internal_str("__ftx_acm_doi", v.trim(), span);
                true
            }
            "acmISBN" | "isbn" | "crdata" => {
                let v = self.read_braced_or_word_text();
                self.set_internal_str("__ftx_acm_isbn", v.trim(), span);
                true
            }
            "acmPrice" => {
                let v = self.read_braced_or_word_text();
                self.set_internal_str("__ftx_acm_price", v.trim(), span);
                true
            }
            "acmBooktitle" => {
                let v = self.read_braced_or_word_text().replace('~', " ");
                self.set_internal_str("__ftx_acm_booktitle", v.trim(), span);
                true
            }
            "acmJournal" => {
                let _ = self.try_read_bracket_tokens();
                let v = self.read_braced_or_word_text();
                self.set_internal_str("__ftx_acm_journal", v.trim(), span);
                true
            }
            "acmVolume" => {
                let v = self.read_braced_or_word_text();
                self.set_internal_str("__ftx_acm_volume", v.trim(), span);
                true
            }
            "acmNumber" => {
                let v = self.read_braced_or_word_text();
                self.set_internal_str("__ftx_acm_number", v.trim(), span);
                true
            }
            "acmArticle" => {
                let v = self.read_braced_or_word_text();
                self.set_internal_str("__ftx_acm_article", v.trim(), span);
                true
            }
            "acmMonth" => {
                let v = self.read_braced_or_word_text();
                self.set_internal_str("__ftx_acm_month", v.trim(), span);
                true
            }
            "ccsdesc" => {
                let opt = self.try_read_bracket_tokens();
                let raw = self.read_macro_arg();
                if !self.in_local_pkg_or_cls() {
                    self.record_acm_ccsdesc(opt, raw, span);
                }
                true
            }
            "settopmatter" => {
                let raw = self.read_braced_or_word_text();
                for part in raw.split(',') {
                    if let Some((k, v)) = part.split_once('=') {
                        match k.trim() {
                            "printacmref" => {
                                self.set_internal_str("__ftx_acm_printacmref", v.trim(), span);
                            }
                            "printccs" => {
                                self.set_internal_str("__ftx_acm_printccs", v.trim(), span);
                            }
                            _ => {}
                        }
                    }
                }
                true
            }
            _ => false,
        }
    }

    pub(in crate::vm) fn record_acm_ccsdesc(
        &mut self,
        opt: Option<Vec<Token>>,
        raw: Vec<Token>,
        span: SourceSpan,
    ) {
        let sig: i32 = opt
            .as_ref()
            .and_then(|t| self.tokens_to_plain_text(t).trim().parse::<i32>().ok())
            .unwrap_or(100);

        // Split `Parent~Child` (or `Parent~Mid~Leaf`) on `~`
        let mut parts: Vec<String> = Vec::new();
        let mut cur: Vec<Token> = Vec::new();
        for tok in raw {
            if matches!(tok.kind, TokenKind::Char { ch: '~', .. }) {
                let txt = self.tokens_to_plain_text(&cur).trim().to_string();
                if !txt.is_empty() {
                    parts.push(txt);
                }
                cur.clear();
            } else {
                cur.push(tok);
            }
        }
        let tail = self.tokens_to_plain_text(&cur).trim().to_string();
        if !tail.is_empty() {
            parts.push(tail);
        }
        if parts.is_empty() {
            return;
        }
        let parent = parts[0].clone();
        let child = if parts.len() >= 2 {
            parts[parts.len() - 1].clone()
        } else {
            String::new()
        };

        let idx = self.get_internal_usize("__ftx_acm_ccs_cnt");
        self.set_internal_str(&format!("__ftx_acm_ccs_sig_{idx}"), &sig.to_string(), span);
        self.set_internal_str(&format!("__ftx_acm_ccs_par_{idx}"), &parent, span);
        self.set_internal_str(&format!("__ftx_acm_ccs_chd_{idx}"), &child, span);
        self.set_internal_str("__ftx_acm_ccs_cnt", &(idx + 1).to_string(), span);
    }

    fn format_ccs_tex_snippet(&mut self, include_heading: bool) -> Option<String> {
        if self
            .get_internal_str("__ftx_acm_printccs")
            .is_some_and(|v| v.eq_ignore_ascii_case("false"))
        {
            return None;
        }
        let cnt = self.get_internal_usize("__ftx_acm_ccs_cnt");
        if cnt == 0 {
            return None;
        }
        let mut groups: Vec<(String, Vec<(i32, String)>)> = Vec::new();
        for i in 0..cnt {
            let sig = self
                .get_internal_str(&format!("__ftx_acm_ccs_sig_{i}"))
                .and_then(|s| s.parse::<i32>().ok())
                .unwrap_or(100);
            let par = self
                .get_internal_str(&format!("__ftx_acm_ccs_par_{i}"))
                .unwrap_or_default();
            let chd = self
                .get_internal_str(&format!("__ftx_acm_ccs_chd_{i}"))
                .unwrap_or_default();
            if par.is_empty() {
                continue;
            }
            if let Some((_, children)) = groups.iter_mut().find(|(p, _)| *p == par) {
                if !chd.is_empty() {
                    children.push((sig, chd));
                }
            } else {
                let mut v = Vec::new();
                if !chd.is_empty() {
                    v.push((sig, chd));
                }
                groups.push((par, v));
            }
        }
        self.set_internal_str("__ftx_acm_ccs_cnt", "0", SourceSpan::default());
        if groups.is_empty() {
            return None;
        }

        let mut body = String::new();
        let is_sigalt = self.is_sig_alternate_class();
        for (gi, (par, children)) in groups.iter().enumerate() {
            if gi > 0 {
                body.push(' ');
            }
            if is_sigalt {
                body.push_str(&format!("$\\bullet$\\textbf{{{par}}}"));
            } else {
                body.push_str(&format!("$\\bullet$\\,\\textbf{{{par}}}"));
            }
            if !children.is_empty() {
                body.push_str(" $\\rightarrow$ ");
                for (ci, (sig, chd)) in children.iter().enumerate() {
                    if ci > 0 {
                        body.push_str("; ");
                    }
                    if *sig >= 500 {
                        body.push_str(&format!("\\textbf{{{chd}}}"));
                    } else if *sig >= 300 {
                        body.push_str(&format!("\\textit{{{chd}}}"));
                    } else {
                        body.push_str(chd);
                    }
                }
                body.push(';');
            }
        }

        if !include_heading {
            return Some(body);
        }
        if self.is_acm_journal_class() {
            Some(format!(
                "\\par\\medskip{{\\small\\noindent CCS Concepts: {body}\\par}}"
            ))
        } else if self.is_acmart_class() && !self.is_acm_sigconf_class() {
            // `sigplan`
            Some(format!(
                "\\par\\medskip\\noindent\\textbf{{CCS Concepts:~}}{body}\\par"
            ))
        } else {
            Some(format!("\\par\\section*{{CCS Concepts}}\\noindent {body}\\par"))
        }
    }

    pub(in crate::vm) fn emit_acm_printccsdesc(&mut self, span: SourceSpan) {
        if !self.is_acm_or_sigalt_class() {
            return;
        }
        if let Some(snip) = self.format_ccs_tex_snippet(true) {
            let toks = self.tokenize_tex_snippet(&snip, span);
            self.push_tokens(toks);
        }
    }

    pub(in crate::vm) fn record_acm_keywords(&mut self, raw: Vec<Token>, span: SourceSpan) {
        if raw.is_empty() {
            return;
        }
        if self.is_sig_alternate_class() || self.acm_maketitle_done() {
            let mut seq = self.tokenize_tex_snippet("\\par\\section*{Keywords}\\noindent ", span);
            seq.extend(raw);
            seq.extend(self.tokenize_tex_snippet("\\par", span));
            self.push_tokens(seq);
            return;
        }
        self.set_internal_toks("__ftx_acm_keywords_toks", raw);
        self.set_internal_str("__ftx_acm_has_keywords", "1", span);
    }

    // =========================================================================
    // `\maketitle` Rich Title, Author, Addresses, Copyright, and Topmatter
    // =========================================================================

    fn push_plain_str_inlines(
        items: &mut Vec<TitleInline>,
        s: &str,
        style: RichStyleKind,
        scale_permille: u16,
    ) {
        for ch in s.chars() {
            if ch == ' ' {
                if !matches!(items.last(), Some(TitleInline::Space { .. })) {
                    items.push(TitleInline::Space {
                        non_breaking: false,
                    });
                }
            } else {
                Self::push_text_char_to_inlines(items, ch, style, scale_permille, None);
            }
        }
    }

    fn build_acm_copyright_inlines(&mut self, _span: SourceSpan) -> Vec<TitleInline> {
        let explicit_nonacm = self
            .get_internal_str("__ftx_acm_explicit_nonacm")
            .is_some_and(|v| v == "1");
        if explicit_nonacm {
            return Vec::new();
        }
        let cr_mode = self
            .get_internal_str("__ftx_acm_copyright")
            .unwrap_or_default();
        if cr_mode.eq_ignore_ascii_case("none") {
            return Vec::new();
        }

        let is_aamas = self.is_aamas_class() || cr_mode.eq_ignore_ascii_case("ifaamas");
        let is_sigalt = self.is_sig_alternate_class();
        let conf_short = self
            .get_internal_str("__ftx_acm_conf_short")
            .unwrap_or_default();
        let conf_name = self
            .get_internal_str("__ftx_acm_conf_name")
            .unwrap_or_default();
        let conf_date = self
            .get_internal_str("__ftx_acm_conf_date")
            .unwrap_or_default();
        let conf_venue = self
            .get_internal_str("__ftx_acm_conf_venue")
            .unwrap_or_default();
        let year = self
            .get_internal_str("__ftx_acm_copyyear")
            .filter(|s| !s.is_empty())
            .or_else(|| {
                self.get_internal_str("__ftx_acm_year")
                    .filter(|s| !s.is_empty())
            })
            .unwrap_or_default();
        let doi = self.get_internal_str("__ftx_acm_doi").unwrap_or_default();
        let isbn = self.get_internal_str("__ftx_acm_isbn").unwrap_or_default();
        let price = self.get_internal_str("__ftx_acm_price").unwrap_or_default();

        // Only emit the copyright strip when conference/copyright metadata was configured.
        if cr_mode.is_empty()
            && conf_name.is_empty()
            && conf_short.is_empty()
            && doi.is_empty()
            && isbn.is_empty()
        {
            return Vec::new();
        }

        let mut out: Vec<TitleInline> = Vec::new();
        let nl = |out: &mut Vec<TitleInline>| {
            out.push(TitleInline::LineBreak {
                extra_vspace: Scaled::ZERO,
            });
        };

        // 1. Permission paragraph (suppressed in `ifaamas` / `rightsretained` when AAMAS)
        if !is_aamas {
            let perm = if cr_mode.eq_ignore_ascii_case("rightsretained") {
                "Permission to make digital or hard copies of part or all of this work for personal or classroom use is granted without fee provided that copies are not made or distributed for profit or commercial advantage and that copies bear this notice and the full citation on the first page. Copyrights for third-party components of this work must be honored. For all other uses, contact the owner/author(s)."
            } else {
                "Permission to make digital or hard copies of all or part of this work for personal or classroom use is granted without fee provided that copies are not made or distributed for profit or commercial advantage and that copies bear this notice and the full citation on the first page. Copyrights for components of this work owned by others than the author(s) must be honored. Abstracting with credit is permitted. To copy otherwise, or republish, to post on servers or to redistribute to lists, requires prior specific permission and/or a fee. Request permissions from permissions@acm.org."
            };
            Self::push_plain_str_inlines(&mut out, perm, RichStyleKind::Inherit, 1000);
            nl(&mut out);
        }

        // 2. Conference line in italics
        let conf_line = if is_aamas {
            [conf_name.as_str(), conf_date.as_str(), conf_venue.as_str()]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(", ")
        } else if is_sigalt {
            [conf_short.as_str(), conf_date.as_str()]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(" ")
        } else {
            [conf_short.as_str(), conf_date.as_str(), conf_venue.as_str()]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(", ")
        };
        if !conf_line.is_empty() {
            Self::push_plain_str_inlines(&mut out, &conf_line, RichStyleKind::Italic, 1000);
            nl(&mut out);
        }

        // 3. Copyright owner line
        let yr = if !year.is_empty() {
            year
        } else if is_sigalt {
            conf_date
                .split(|c: char| !c.is_ascii_digit())
                .find(|s| s.len() == 4)
                .unwrap_or("2016")
                .to_string()
        } else {
            String::from("2020")
        };
        let ts1_slot = self.ts1_font().tfm_id;
        let push_cr_symbol = |out: &mut Vec<TitleInline>| {
            out.push(TitleInline::Text {
                text: String::from("\u{00A9}"),
                style: RichStyleKind::Ts1(ts1_slot),
                scale_permille: 1000,
                color_rgba: None,
            });
        };
        if is_aamas {
            push_cr_symbol(&mut out);
            let line = format!(
                " {yr} International Foundation for Autonomous Agents and Multiagent Systems (www.ifaamas.org). All rights reserved."
            );
            Self::push_plain_str_inlines(&mut out, &line, RichStyleKind::Inherit, 1000);
        } else if is_sigalt {
            let p_clean = price.trim_start_matches('\\').trim_start_matches('$');
            let isbn_part = if isbn.is_empty() {
                format!("ISBN ...${p_clean}")
            } else if p_clean.is_empty() {
                format!("ISBN {isbn}")
            } else {
                format!("ISBN {isbn}...${p_clean}")
            };
            push_cr_symbol(&mut out);
            let line = format!(" {yr} ACM. {isbn_part}");
            Self::push_plain_str_inlines(&mut out, &line, RichStyleKind::Inherit, 1000);
            nl(&mut out);
            let doi_line = if doi.is_empty() {
                String::from("DOI:")
            } else {
                format!("DOI: https://doi.org/{doi}")
            };
            Self::push_plain_str_inlines(&mut out, &doi_line, RichStyleKind::Inherit, 1000);
            return out;
        } else {
            let owner = if cr_mode.eq_ignore_ascii_case("acmlicensed")
                || cr_mode.eq_ignore_ascii_case("rightsretained")
            {
                "Copyright held by the owner/author(s). Publication rights licensed to the Association for Computing Machinery."
            } else {
                "Association for Computing Machinery."
            };
            push_cr_symbol(&mut out);
            Self::push_plain_str_inlines(
                &mut out,
                &format!(" {yr} {owner}"),
                RichStyleKind::Inherit,
                1000,
            );
        }

        // 4. ISBN & DOI lines (`acmart` / `aamas`)
        if !isbn.is_empty() {
            nl(&mut out);
            let p_clean = price.trim_start_matches('\\').trim_start_matches('$');
            let isbn_str = if p_clean.is_empty() {
                format!("ACM ISBN {isbn}")
            } else {
                format!("ACM ISBN {isbn}...${p_clean}")
            };
            Self::push_plain_str_inlines(&mut out, &isbn_str, RichStyleKind::Inherit, 1000);
        }
        if !doi.is_empty() {
            nl(&mut out);
            let doi_url = if doi.starts_with("http") {
                doi
            } else {
                format!("https://doi.org/{doi}")
            };
            Self::push_plain_str_inlines(&mut out, &doi_url, RichStyleKind::Inherit, 1000);
        }
        out
    }

    pub(in crate::vm) fn attach_sig_alternate_copyright_footnote(
        &mut self,
        author_block: &mut AuthorBlock,
        span: SourceSpan,
    ) {
        let cr_inlines = self.build_acm_copyright_inlines(span);
        if cr_inlines.is_empty() {
            return;
        }
        let thanks = TitleInline::Thanks {
            marker: String::new(),
            items: cr_inlines,
        };
        if let Some(first_col) = author_block.columns.first_mut() {
            if let Some(last_row) = first_col.last_mut() {
                last_row.items.push(thanks);
                return;
            }
        }
        author_block.columns.push(vec![AuthorRow {
            items: vec![thanks],
            is_affiliation: false,
            plain_text: String::new(),
        }]);
    }

    pub(in crate::vm) fn build_acmart_maketitle_command(
        &mut self,
        span: SourceSpan,
    ) -> StomachCommand {
        let class_pt = self.eqtb.count(CountReg::CLASS_PT);
        let flags = self.eqtb.count(LAYOUT_CLASS_REG);
        let is_journal = (flags & LAYOUT_FLAG_ACM_JOURNAL) != 0;
        let is_large = (flags & LAYOUT_FLAG_ACM_LARGE) != 0;
        let is_sigconf = (flags & LAYOUT_FLAG_ACM_SIGCONF) != 0;

        let title_pt = if is_journal {
            if class_pt == 9 { 12.0 } else { 14.4 }
        } else if is_sigconf {
            17.28
        } else {
            20.74
        };
        let fn_pt = if class_pt == 9 { 7.0 } else { 8.0 };

        self.set_internal_str("__ftx_in_maketitle_eval", "1", span);
        let mut note_seq = 0usize;

        // 1. Evaluate Title + `\titlenote` + optional `\subtitle`
        let title_synced = self
            .get_internal_str("__ftx_title_sync")
            .is_some_and(|s| s == self.title_text);
        let mut rich_title = if title_synced {
            let toks = self.get_internal_toks("__ftx_title_toks").unwrap_or_default();
            self.eval_tokens_to_inlines(toks, Scaled::from_pt_f64(title_pt), false, span)
        } else {
            Self::plain_str_to_inlines(self.title_text.trim())
        };
        let tnote_cnt = self.get_internal_usize("__ftx_acm_title_note_cnt");
        for m in 0..tnote_cnt {
            let ntoks = self
                .get_internal_toks(&format!("__ftx_acm_title_note_{m}"))
                .unwrap_or_default();
            let nitems =
                self.eval_tokens_to_inlines(ntoks, Scaled::from_pt_f64(fn_pt), false, span);
            if !nitems.is_empty() {
                note_seq += 1;
                rich_title.push(TitleInline::Thanks {
                    marker: Self::fnsymbol_marker(note_seq),
                    items: nitems,
                });
            }
        }
        let sub_toks = self
            .get_internal_toks("__ftx_acm_subtitle_toks")
            .unwrap_or_default();
        if !sub_toks.is_empty() {
            let sub_items = self.eval_tokens_to_inlines(
                sub_toks,
                Scaled::from_pt_f64((title_pt * 0.75).max(10.0)),
                false,
                span,
            );
            if !sub_items.is_empty() {
                rich_title.push(TitleInline::LineBreak {
                    extra_vspace: Scaled::from_pt_f64(2.0),
                });
                rich_title.extend(sub_items);
            }
        }

        // 2. Evaluate Authors, Affiliations, Emails, AuthorNotes
        let au_cnt = self.get_internal_usize("__ftx_acm_au_cnt");
        let grp_cnt = self.get_internal_usize("__ftx_acm_grp_cnt");
        let anonymous = self
            .get_internal_str("__ftx_acm_anonymous")
            .is_some_and(|v| v == "1");

        let mut columns: Vec<Vec<AuthorRow>> = Vec::new();
        let mut plain_author_names: Vec<String> = Vec::new();
        let mut address_entries: Vec<String> = Vec::new();

        if anonymous {
            let anon_inlines = Self::plain_str_to_inlines("Anonymous Author(s)");
            columns.push(vec![AuthorRow {
                items: anon_inlines,
                is_affiliation: false,
                plain_text: String::from("Anonymous Author(s)"),
            }]);
            plain_author_names.push(String::from("Anonymous Author(s)"));
        } else if is_journal && au_cnt > 0 {
            // `acmlarge` / `acmsmall` / `manuscript` (`\@mkauthors@i`):
            // Each author group renders as flush-left `UPPERCASE SANS NAME, Institution, Country`.
            let sans_slot = self
                .fonts
                .slots()
                .iter()
                .position(|d| d.tfm_name == "LinBiolinumT-tlf-ot1" || d.tfm_name == "cmss10")
                .map(|i| i as u16);
            let body_pt: f64 = if is_large || class_pt >= 10 { 10.0 } else { 9.0 };
            let au_pt: f64 = if is_large { 11.2 } else { 10.4 };
            let au_scale = ((au_pt / body_pt) * 1000.0).round() as u16;
            let au_style = match sans_slot {
                Some(slot) => RichStyleKind::Ts1(slot),
                None => RichStyleKind::Bold,
            };

            let mut j_rows: Vec<AuthorRow> = Vec::new();
            for g in 1..=grp_cnt {
                let mut grp_au_inlines: Vec<TitleInline> = Vec::new();
                let mut grp_au_names: Vec<String> = Vec::new();
                let mut grp_emails: Vec<(usize, String)> = Vec::new();

                for k in 0..au_cnt {
                    let kg = self.get_internal_usize(&format!("__ftx_acm_au_grp_{k}"));
                    if kg != g {
                        continue;
                    }
                    let atoks = self
                        .get_internal_toks(&format!("__ftx_acm_au_toks_{k}"))
                        .unwrap_or_default();
                    let raw_inlines = self.eval_tokens_to_inlines(
                        atoks,
                        Scaled::from_pt_f64(au_pt),
                        false,
                        span,
                    );
                    let plain_nm = Self::inlines_to_plain_string(&raw_inlines)
                        .trim()
                        .to_string();
                    if plain_nm.is_empty() {
                        continue;
                    }
                    if !grp_au_names.is_empty() {
                        Self::push_plain_str_inlines(
                            &mut grp_au_inlines,
                            " and ",
                            au_style,
                            au_scale,
                        );
                    }
                    Self::push_plain_str_inlines(
                        &mut grp_au_inlines,
                        &plain_nm.to_uppercase(),
                        au_style,
                        au_scale,
                    );
                    let m_cnt = self.get_internal_usize(&format!("__ftx_acm_au_note_cnt_{k}"));
                    for m in 0..m_cnt {
                        let ntoks = self
                            .get_internal_toks(&format!("__ftx_acm_au_note_{k}_{m}"))
                            .unwrap_or_default();
                        let nitems = self.eval_tokens_to_inlines(
                            ntoks,
                            Scaled::from_pt_f64(fn_pt),
                            false,
                            span,
                        );
                        if !nitems.is_empty() {
                            note_seq += 1;
                            grp_au_inlines.push(TitleInline::Thanks {
                                marker: Self::fnsymbol_marker(note_seq),
                                items: nitems,
                            });
                        }
                    }
                    if let Some(em) = self
                        .get_internal_str(&format!("__ftx_acm_au_email_{k}"))
                        .filter(|s| !s.is_empty())
                    {
                        grp_emails.push((grp_au_names.len(), em));
                    }
                    plain_author_names.push(plain_nm.clone());
                    grp_au_names.push(plain_nm);
                }
                if grp_au_names.is_empty() {
                    continue;
                }

                // Short header affiliation (`institution`, `country`, or `free_text`) + full bottom address
                let aff_cnt = self.get_internal_usize(&format!("__ftx_acm_grp_aff_cnt_{g}"));
                let mut hdr_aff_parts: Vec<Vec<TitleInline>> = Vec::new();
                let mut full_aff_parts: Vec<String> = Vec::new();

                for ai in 0..aff_cnt {
                    let pfx = format!("__ftx_acm_grp_{g}_aff_{ai}");
                    let dept = self
                        .get_internal_toks(&format!("{pfx}_dept"))
                        .unwrap_or_default();
                    let inst = self
                        .get_internal_toks(&format!("{pfx}_inst"))
                        .unwrap_or_default();
                    let street = self
                        .get_internal_toks(&format!("{pfx}_street"))
                        .unwrap_or_default();
                    let post = self
                        .get_internal_toks(&format!("{pfx}_post"))
                        .unwrap_or_default();
                    let city = self
                        .get_internal_toks(&format!("{pfx}_city"))
                        .unwrap_or_default();
                    let state = self
                        .get_internal_toks(&format!("{pfx}_state"))
                        .unwrap_or_default();
                    let country = self
                        .get_internal_toks(&format!("{pfx}_country"))
                        .unwrap_or_default();
                    let free = self
                        .get_internal_toks(&format!("{pfx}_free"))
                        .unwrap_or_default();

                    let mut hdr_seg: Vec<TitleInline> = Vec::new();
                    for part_toks in [&inst, &dept, &country, &free] {
                        if part_toks.is_empty() {
                            continue;
                        }
                        let inl = self.eval_tokens_to_inlines(
                            part_toks.clone(),
                            Scaled::from_pt_f64(body_pt),
                            false,
                            span,
                        );
                        if !inl.is_empty() {
                            if !hdr_seg.is_empty() {
                                Self::push_plain_str_inlines(
                                    &mut hdr_seg,
                                    ", ",
                                    RichStyleKind::Roman,
                                    1000,
                                );
                            }
                            hdr_seg.extend(inl);
                        }
                    }
                    if !hdr_seg.is_empty() {
                        hdr_aff_parts.push(hdr_seg);
                    }

                    let mut full_seg_strs: Vec<String> = Vec::new();
                    for part_toks in [&dept, &inst, &street, &post, &city, &state, &country, &free]
                    {
                        if part_toks.is_empty() {
                            continue;
                        }
                        let inl = self.eval_tokens_to_inlines(
                            part_toks.clone(),
                            Scaled::from_pt_f64(fn_pt),
                            false,
                            span,
                        );
                        let s = Self::inlines_to_plain_string(&inl).trim().to_string();
                        if !s.is_empty() {
                            full_seg_strs.push(s);
                        }
                    }
                    if !full_seg_strs.is_empty() {
                        full_aff_parts.push(full_seg_strs.join(", "));
                    }
                }

                if !hdr_aff_parts.is_empty() {
                    Self::push_plain_str_inlines(
                        &mut grp_au_inlines,
                        ", ",
                        RichStyleKind::Roman,
                        1000,
                    );
                    for (hi, hseg) in hdr_aff_parts.into_iter().enumerate() {
                        if hi > 0 {
                            Self::push_plain_str_inlines(
                                &mut grp_au_inlines,
                                " and ",
                                RichStyleKind::Roman,
                                1000,
                            );
                        }
                        grp_au_inlines.extend(hseg);
                    }
                }

                // Record full address entry for `Authors' addresses:` footnote
                let mut addr_str = grp_au_names.join(" and ");
                if !full_aff_parts.is_empty() {
                    addr_str.push_str(", ");
                    addr_str.push_str(&full_aff_parts.join("; "));
                }
                for (_, em) in grp_emails {
                    addr_str.push_str(", ");
                    addr_str.push_str(&em);
                }
                address_entries.push(addr_str);

                let plain_text = Self::inlines_to_plain_string(&grp_au_inlines);
                j_rows.push(AuthorRow {
                    items: grp_au_inlines,
                    is_affiliation: false,
                    plain_text,
                });
            }

            let explicit_nonacm = self
                .get_internal_str("__ftx_acm_explicit_nonacm")
                .is_some_and(|v| v == "1");
            if !explicit_nonacm && !address_entries.is_empty() && !j_rows.is_empty() {
                let prefix = if plain_author_names.len() > 1 {
                    "Authors' addresses: "
                } else {
                    "Author's address: "
                };
                let full_addr = format!("{prefix}{}.", address_entries.join("; "));
                let mut addr_inlines = Vec::new();
                Self::push_plain_str_inlines(
                    &mut addr_inlines,
                    &full_addr,
                    RichStyleKind::Inherit,
                    1000,
                );
                j_rows.last_mut().unwrap().items.push(TitleInline::Thanks {
                    marker: String::new(),
                    items: addr_inlines,
                });
            }
            if !j_rows.is_empty() {
                columns.push(j_rows);
            }
        } else if au_cnt > 0 {
            // `sigconf` / `aamas` / `sigplan` / `sigchi` (`\@mkauthors@iii`):
            let au_pt = if is_sigconf { 12.0 } else { 12.0 };
            let aff_pt = if is_sigconf { 10.0 } else { 10.0 };

            for g in 1..=grp_cnt {
                let mut col_rows: Vec<AuthorRow> = Vec::new();
                for k in 0..au_cnt {
                    let kg = self.get_internal_usize(&format!("__ftx_acm_au_grp_{k}"));
                    if kg != g {
                        continue;
                    }
                    let atoks = self
                        .get_internal_toks(&format!("__ftx_acm_au_toks_{k}"))
                        .unwrap_or_default();
                    let mut au_inlines = self.eval_tokens_to_inlines(
                        atoks,
                        Scaled::from_pt_f64(au_pt),
                        false,
                        span,
                    );
                    let plain_nm = Self::inlines_to_plain_string(&au_inlines)
                        .trim()
                        .to_string();
                    if plain_nm.is_empty() && au_inlines.is_empty() {
                        continue;
                    }
                    plain_author_names.push(plain_nm.clone());

                    let m_cnt = self.get_internal_usize(&format!("__ftx_acm_au_note_cnt_{k}"));
                    for m in 0..m_cnt {
                        let ntoks = self
                            .get_internal_toks(&format!("__ftx_acm_au_note_{k}_{m}"))
                            .unwrap_or_default();
                        let nitems = self.eval_tokens_to_inlines(
                            ntoks,
                            Scaled::from_pt_f64(fn_pt),
                            false,
                            span,
                        );
                        if !nitems.is_empty() {
                            note_seq += 1;
                            au_inlines.push(TitleInline::Thanks {
                                marker: Self::fnsymbol_marker(note_seq),
                                items: nitems,
                            });
                        }
                    }
                    if let Some(marks) = self
                        .get_internal_str(&format!("__ftx_acm_au_marks_{k}"))
                        .filter(|s| !s.is_empty())
                    {
                        au_inlines.push(TitleInline::Thanks {
                            marker: marks,
                            items: Vec::new(),
                        });
                    }

                    col_rows.push(AuthorRow {
                        items: au_inlines,
                        is_affiliation: false,
                        plain_text: plain_nm,
                    });
                }

                let aff_cnt = self.get_internal_usize(&format!("__ftx_acm_grp_aff_cnt_{g}"));
                for ai in 0..aff_cnt {
                    let pfx = format!("__ftx_acm_grp_{g}_aff_{ai}");
                    let dept = self
                        .get_internal_toks(&format!("{pfx}_dept"))
                        .unwrap_or_default();
                    let inst = self
                        .get_internal_toks(&format!("{pfx}_inst"))
                        .unwrap_or_default();
                    let city = self
                        .get_internal_toks(&format!("{pfx}_city"))
                        .unwrap_or_default();
                    let state = self
                        .get_internal_toks(&format!("{pfx}_state"))
                        .unwrap_or_default();
                    let country = self
                        .get_internal_toks(&format!("{pfx}_country"))
                        .unwrap_or_default();
                    let free = self
                        .get_internal_toks(&format!("{pfx}_free"))
                        .unwrap_or_default();

                    for standalone_toks in [&dept, &inst, &free] {
                        if standalone_toks.is_empty() {
                            continue;
                        }
                        let inl = self.eval_tokens_to_inlines(
                            standalone_toks.clone(),
                            Scaled::from_pt_f64(aff_pt),
                            false,
                            span,
                        );
                        if !inl.is_empty() {
                            let pt_s = Self::inlines_to_plain_string(&inl);
                            col_rows.push(AuthorRow {
                                items: inl,
                                is_affiliation: true,
                                plain_text: pt_s,
                            });
                        }
                    }

                    let mut loc_inlines: Vec<TitleInline> = Vec::new();
                    for loc_toks in [&city, &state, &country] {
                        if loc_toks.is_empty() {
                            continue;
                        }
                        let inl = self.eval_tokens_to_inlines(
                            loc_toks.clone(),
                            Scaled::from_pt_f64(aff_pt),
                            false,
                            span,
                        );
                        if !inl.is_empty() {
                            if !loc_inlines.is_empty() {
                                Self::push_plain_str_inlines(
                                    &mut loc_inlines,
                                    ", ",
                                    RichStyleKind::Inherit,
                                    1000,
                                );
                            }
                            loc_inlines.extend(inl);
                        }
                    }
                    if !loc_inlines.is_empty() {
                        let pt_s = Self::inlines_to_plain_string(&loc_inlines);
                        col_rows.push(AuthorRow {
                            items: loc_inlines,
                            is_affiliation: true,
                            plain_text: pt_s,
                        });
                    }
                }

                if let Some(emails_raw) = self.get_internal_str(&format!("__ftx_acm_grp_emails_{g}"))
                {
                    for em in emails_raw.lines().map(str::trim).filter(|s| !s.is_empty()) {
                        let em_toks = self.url_str_to_roman_tokens(em, span);
                        let em_inl = self.eval_tokens_to_inlines(
                            em_toks,
                            Scaled::from_pt_f64(aff_pt),
                            false,
                            span,
                        );
                        if !em_inl.is_empty() {
                            col_rows.push(AuthorRow {
                                items: em_inl,
                                is_affiliation: true,
                                plain_text: em.to_string(),
                            });
                        }
                    }
                }

                if !col_rows.is_empty() {
                    columns.push(col_rows);
                }
            }

            // Attach bottom-of-Column-1 copyright/permission footnote after authornotes
            let cr_inlines = self.build_acm_copyright_inlines(span);
            if !cr_inlines.is_empty() {
                let cr_thanks = TitleInline::Thanks {
                    marker: String::new(),
                    items: cr_inlines,
                };
                if let Some(last_col) = columns.last_mut() {
                    if let Some(last_row) = last_col.last_mut() {
                        last_row.items.push(cr_thanks);
                    }
                }
            }
        } else if !self.author_text.trim().is_empty() {
            columns = Self::plain_author_to_block(&self.author_text).columns;
        }

        self.set_internal_str("__ftx_in_maketitle_eval", "0", span);
        self.set_internal_str("__ftx_acm_maketitle_done", "1", span);
        if !self.is_before_begin_document() && !self.in_local_pkg_or_cls() {
            self.set_internal_str("__ftx_maketitle_used", "1", span);
        }

        // 3. Push post-`\maketitle` Column-1 topmatter tokens (`CCS Concepts`, `Keywords`,
        //    `ACM Reference Format:`) onto the input stack so they execute right after `Abstract`!
        let mut post_toks: Vec<Token> = Vec::new();
        if let Some(ccs_snip) = self.format_ccs_tex_snippet(true) {
            post_toks.extend(self.tokenize_tex_snippet(&ccs_snip, span));
        }
        if self
            .get_internal_str("__ftx_acm_has_keywords")
            .is_some_and(|v| v == "1")
        {
            let kw_toks = self
                .get_internal_toks("__ftx_acm_keywords_toks")
                .unwrap_or_default();
            self.set_internal_str("__ftx_acm_has_keywords", "0", span);
            if !kw_toks.is_empty() {
                if is_journal {
                    post_toks.extend(self.tokenize_tex_snippet(
                        "\\par\\medskip{\\small\\noindent Additional Key Words and Phrases: ",
                        span,
                    ));
                    post_toks.extend(kw_toks);
                    post_toks.extend(self.tokenize_tex_snippet("\\par}", span));
                } else if !is_sigconf {
                    post_toks.extend(
                        self.tokenize_tex_snippet("\\par\\medskip\\noindent\\textbf{Keywords:~}", span),
                    );
                    post_toks.extend(kw_toks);
                    post_toks.extend(self.tokenize_tex_snippet("\\par", span));
                } else {
                    post_toks.extend(
                        self.tokenize_tex_snippet("\\par\\section*{Keywords}\\noindent ", span),
                    );
                    post_toks.extend(kw_toks);
                    post_toks.extend(self.tokenize_tex_snippet("\\par", span));
                }
            }
        }

        // `ACM Reference Format:` block (enabled in `acmart` conference modes when not `nonacm`,
        // not `aamas`, `printacmref != false`, and conference/DOI metadata is present).
        let explicit_nonacm = self
            .get_internal_str("__ftx_acm_explicit_nonacm")
            .is_some_and(|v| v == "1");
        let printacmref_off = self
            .get_internal_str("__ftx_acm_printacmref")
            .is_some_and(|v| v.eq_ignore_ascii_case("false"));
        if !is_journal && !explicit_nonacm && !self.is_aamas_class() && !printacmref_off {
            let yr = self
                .get_internal_str("__ftx_acm_year")
                .filter(|s| !s.is_empty())
                .or_else(|| {
                    self.get_internal_str("__ftx_acm_copyyear")
                        .filter(|s| !s.is_empty())
                })
                .unwrap_or_default();
            let btitle = self
                .get_internal_str("__ftx_acm_booktitle")
                .filter(|s| !s.is_empty())
                .or_else(|| {
                    let cn = self
                        .get_internal_str("__ftx_acm_conf_name")
                        .unwrap_or_default();
                    let cd = self
                        .get_internal_str("__ftx_acm_conf_date")
                        .unwrap_or_default();
                    let cv = self
                        .get_internal_str("__ftx_acm_conf_venue")
                        .unwrap_or_default();
                    let joined = [cn.as_str(), cd.as_str(), cv.as_str()]
                        .into_iter()
                        .filter(|s| !s.is_empty())
                        .collect::<Vec<_>>()
                        .join(", ");
                    (!joined.is_empty()).then_some(joined)
                })
                .unwrap_or_default();
            let doi = self.get_internal_str("__ftx_acm_doi").unwrap_or_default();

            if (!btitle.is_empty() || !doi.is_empty()) && !plain_author_names.is_empty() {
                let aus = plain_author_names.join(", ");
                let yr_part = if yr.is_empty() {
                    String::new()
                } else {
                    format!(" {yr}.")
                };
                let t_clean = self.title_text.trim().trim_end_matches('.');
                let in_part = if btitle.is_empty() {
                    String::from(" ACM, New York, NY, USA.")
                } else {
                    format!(" In \\textit{{{btitle}}}. ACM, New York, NY, USA.")
                };
                let doi_part = if doi.is_empty() {
                    String::new()
                } else if doi.starts_with("http") {
                    format!(" \\url{{{doi}}}")
                } else {
                    format!(" \\url{{https://doi.org/{doi}}}")
                };
                let ref_snip = format!(
                    "\\par\\smallskip{{\\small\\noindent\\textbf{{ACM Reference Format:}}\\par\\noindent {aus}.{yr_part} {t_clean}.{in_part}{doi_part}\\par}}"
                );
                post_toks.extend(self.tokenize_tex_snippet(&ref_snip, span));
            }
        }
        if !post_toks.is_empty() {
            post_toks.extend(self.tokenize_tex_snippet("\\par\\smallskip", span));
            self.push_tokens(post_toks);
        }

        let flat_author = plain_author_names.join(", ");
        if !flat_author.is_empty() {
            self.author_text = flat_author.clone();
            self.set_internal_str("__ftx_author_sync", &flat_author, span);
        }

        // Populate running header token registers (`4124` short title, `4125` short authors, `4120` conf info)
        let explicit_short_ti = self
            .eval_macro_plain_if_defined("shorttitle")
            .map(|s| s.split_whitespace().collect::<Vec<_>>().join(" "))
            .filter(|s| !s.is_empty());
        let saved_short_ti = self
            .get_internal_str("__ftx_acm_short_title")
            .filter(|s| !s.trim().is_empty());
        let eff_short_title = explicit_short_ti
            .or(saved_short_ti)
            .unwrap_or_else(|| {
                self.title_text
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
            });
        self.set_acm_hdr_toks(TOKS_RUNNING_TITLE, &eff_short_title, span);

        let eff_short_authors = if anonymous {
            String::from("Anon.")
        } else {
            self.eval_macro_plain_if_defined("shortauthors")
                .map(|s| s.split_whitespace().collect::<Vec<_>>().join(" "))
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| {
                    if !plain_author_names.is_empty() {
                        Self::format_acm_short_authors(&plain_author_names)
                    } else {
                        self.author_text
                            .split_whitespace()
                            .collect::<Vec<_>>()
                            .join(" ")
                    }
                })
        };
        self.set_acm_hdr_toks(TOKS_RUNNING_AUTHOR, &eff_short_authors, span);
        self.sync_acm_conf_hdr_toks(span);

        StomachCommand::MakeTitle {
            title: self.title_text.clone(),
            author: self.author_text.clone(),
            date: String::new(),
            rich_title,
            rich_author: AuthorBlock { columns },
            rich_date: Vec::new(),
            span,
        }
    }
}
