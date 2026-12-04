//! Science journal class profiles, front-matter builders, and metadata hooks
//! (`achemso`, `mn2e` / `mnras`, `iopart`, `elsarticle`, and `extsizes`).
//!
//! All state lives inside `Eqtb` + `MacroArena` (`__ftx_*` macros and engine-private `ToksReg`
//! slots `4124..=4126`), so Copy-on-Write checkpoints, incremental compilation, and parallel
//! Pass-2 sharding remain 100% deterministic with zero extra fields on `TexVm`.

use std::sync::Arc;

use crate::vm::*;
use super::classes::LAYOUT_CLASS_REG;

pub(in crate::vm) const CLS_KIND_MN2E: i32 = 10;
pub(in crate::vm) const CLS_KIND_IOPART: i32 = 12;
pub(in crate::vm) const CLS_KIND_ACHEMSO: i32 = 26;

/// Engine-private `Eqtb` token registers (`4116..4127` below `ToksReg::ALLOC_BASE = 4128`)
/// read directly by `ferritex-layout` (`pages.rs`) for running headers and footers.
pub(in crate::vm) const TOKS_RUNNING_TITLE: usize = ToksReg::RUNNING_TITLE;
pub(in crate::vm) const TOKS_RUNNING_AUTHOR: usize = ToksReg::RUNNING_AUTHOR;
pub(in crate::vm) const TOKS_PUBYEAR: usize = ToksReg::PUBYEAR;

impl<'a> TexVm<'a> {
    #[inline]
    pub(in crate::vm) fn active_cls_kind(&self) -> i32 {
        self.eqtb.count(LAYOUT_CLASS_REG) & 0xFF
    }

    pub(in crate::vm) fn active_sci_cls(&mut self) -> String {
        self.get_internal_str("__ftx_sci_cls").unwrap_or_default()
    }

    pub(in crate::vm) fn is_achemso_class(&self) -> bool {
        self.active_cls_kind() == CLS_KIND_ACHEMSO
    }

    pub(in crate::vm) fn is_mn2e_family(&self) -> bool {
        self.active_cls_kind() == CLS_KIND_MN2E
    }

    pub(in crate::vm) fn is_iopart_class(&self) -> bool {
        self.active_cls_kind() == CLS_KIND_IOPART
    }

    fn set_eqtb_str_toks(&mut self, reg: usize, s: &str, span: SourceSpan) {
        let trimmed = s.trim();
        if trimmed.is_empty() {
            self.eqtb.set_toks(reg, None, true);
        } else {
            let toks = Self::str_to_other_tokens(trimmed, span);
            self.eqtb.set_toks(reg, Some(Arc::new(toks)), true);
        }
    }

    fn get_sci_usize(&mut self, key: &str) -> usize {
        self.get_internal_str(key)
            .and_then(|s| s.trim().parse::<usize>().ok())
            .unwrap_or(0)
    }

    fn set_sci_usize(&mut self, key: &str, val: usize, span: SourceSpan) {
        self.set_internal_str(key, &val.to_string(), span);
    }

    fn provide_macro_if_undef(&mut self, name: &str, param_count: u8, body_tex: &str, span: SourceSpan) {
        let id = self.interner.intern(name);
        if matches!(self.eqtb.cs(id), CsBinding::Undefined) {
            self.define_simple_macro(name, param_count, body_tex, span);
        }
    }

    fn bind_prim_global(&mut self, name: &str, prim: PrimId) {
        let id = self.interner.intern(name);
        self.eqtb
            .set_cs(id, CsBinding::Primitive(prim as u16), true);
    }

    fn normalize_ws_key(s: &str) -> String {
        s.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    /// Select Computer Modern Sans Serif (`cmss8/9/10/12/17` or `cmssbx10` when bold and present
    /// in VFS) at `size_sp`. Safe in `MemoryVfs` unit tests because `cmss8..17` are embedded in
    /// `ferritex-fonts` and `cmssbx10.tfm` is probed via `self.vfs.read_file` first.
    pub(in crate::vm) fn select_cmss_font(&mut self, size_sp: Scaled, bold: bool) -> FontKey {
        if bold && self.vfs.read_file("cmssbx10.tfm").is_some() {
            let mut fk = self.fonts.shared_font("cmssbx10", size_sp, self.vfs);
            fk.style = FontStyle::Bold;
            return fk;
        }
        let pt = size_sp.to_pt_f64();
        let tfm = if pt < 8.5 {
            "cmss8"
        } else if pt < 9.5 {
            "cmss9"
        } else if pt < 11.2 {
            "cmss10"
        } else if pt < 15.5 {
            "cmss12"
        } else {
            "cmss17"
        };
        let mut fk = self.fonts.shared_font(tfm, size_sp, self.vfs);
        fk.style = if bold { FontStyle::Bold } else { FontStyle::Roman };
        fk
    }

    fn install_named_font_cs(&mut self, cs_name: &str, fk: FontKey) {
        let id = self.interner.intern(cs_name);
        self.eqtb.set_cs(id, CsBinding::FontDef(fk.tfm_id), true);
    }

    /// Initialize science-journal class state, helper macros, and spacing during `\documentclass`.
    pub(in crate::vm) fn init_science_journal_class(
        &mut self,
        cls_lower: &str,
        opts: &[&str],
        twocol: bool,
        span: SourceSpan,
    ) {
        self.eqtb.set_toks(TOKS_RUNNING_TITLE, None, true);
        self.eqtb.set_toks(TOKS_RUNNING_AUTHOR, None, true);
        self.eqtb.set_toks(TOKS_PUBYEAR, None, true);
        self.set_internal_str("__ftx_sci_cls", "", span);
        self.set_internal_str("__ftx_acs_maketitle_done", "0", span);
        self.set_internal_str("__ftx_acs_toc_emitted", "0", span);
        self.set_internal_toks("__ftx_acs_tocentry_toks", Vec::new());
        self.set_internal_str("__ftx_iop_fm_done", "0", span);
        self.set_internal_str("__ftx_mn_span_open", "0", span);
        self.set_internal_str("__ftx_els_fm_done", "0", span);

        match cls_lower {
            "achemso" => {
                self.set_internal_str("__ftx_sci_cls", "achemso", span);
                self.set_sci_usize("__ftx_acs_au_n", 0, span);
                self.set_sci_usize("__ftx_acs_aff_n", 0, span);
                self.set_sci_usize("__ftx_acs_alt_n", 0, span);
                self.set_sci_usize("__ftx_acs_open_start", 0, span);
                self.set_internal_str("__ftx_acs_open_has_aff", "0", span);
                self.set_internal_str("__ftx_acs_last_au", "", span);
                self.set_internal_str("__ftx_acs_emails", "", span);
                self.set_internal_str("__ftx_acs_phones", "", span);
                self.set_internal_str("__ftx_acs_faxes", "", span);
                self.set_internal_toks("__ftx_acs_abbrevs_toks", Vec::new());
                self.set_internal_toks("__ftx_acs_keywords_toks", Vec::new());

                let mut show_abbrevs = false;
                let mut show_keywords = false;
                let mut sec_numbers = false;
                for raw in opts {
                    let norm: String = raw.chars().filter(|c| !c.is_whitespace()).collect();
                    let lower = norm.to_ascii_lowercase();
                    match lower.as_str() {
                        "abbreviations" | "abbreviations=true" => show_abbrevs = true,
                        "abbreviations=false" => show_abbrevs = false,
                        "keywords" | "keywords=true" => show_keywords = true,
                        "keywords=false" => show_keywords = false,
                        "manuscript=review" | "manuscript=perspective" => sec_numbers = true,
                        _ => {}
                    }
                }
                self.set_internal_str(
                    "__ftx_acs_show_abbrevs",
                    if show_abbrevs { "1" } else { "0" },
                    span,
                );
                self.set_internal_str(
                    "__ftx_acs_show_keywords",
                    if show_keywords { "1" } else { "0" },
                    span,
                );
                self.eqtb.set_count(
                    CountReg::LATEX_SECNUMDEPTH,
                    if sec_numbers { 3 } else { 0 },
                    true,
                );

                self.define_simple_macro("SectionNumbersOn", 0, "\\c@secnumdepth=3\\relax", span);
                self.define_simple_macro("SectionNumbersOff", 0, "\\c@secnumdepth=0\\relax", span);
                self.bind_prim_global("abbreviations", PrimId::AuthorMeta);
                self.bind_prim_global("phone", PrimId::AuthorMeta);
                self.bind_prim_global("fax", PrimId::AuthorMeta);
                self.bind_prim_global("__ftx_acs_auto_maketitle", PrimId::MakeTitle);
                self.provide_macro_if_undef("latin", 1, "\\textit{#1}", span);

                // In 1-column manuscript mode (`layout != twocolumn`), `achemso.cls` enables
                // `\doublespacing` (`1.655` at 12pt -> `23.99748pt` body baselineskip).
                if !twocol {
                    self.set_other_str_macro("baselinestretch", "1.655", true, span);
                    self.apply_nfss_size_and_bls(
                        Scaled::from_pt_f64(12.0),
                        Scaled::from_pt_f64(14.5),
                        true,
                    );
                }
            }
            "mn2e" | "mnras" => {
                self.set_internal_str("__ftx_sci_cls", cls_lower, span);
                self.set_internal_str("__ftx_mn_pagerange", "000--000", span);
                self.set_internal_toks("__ftx_mn_pagerange_toks", Vec::new());
                self.set_internal_str("__ftx_mn_pubyear", "0000", span);
                self.set_internal_str("__ftx_mn_volume", "000", span);
                self.set_eqtb_str_toks(TOKS_PUBYEAR, "0000\x1f000\x1f000--000", span);

                self.bind_prim_global("pagerange", PrimId::AuthorMeta);
                self.bind_prim_global("pubyear", PrimId::AuthorMeta);
                self.bind_prim_global("volume", PrimId::AuthorMeta);
                self.bind_prim_global("nokeywords", PrimId::AuthorMeta);
                self.bind_prim_global("appendix", PrimId::Appendix);
                self.bind_prim_global("ftxMnNewauthor", PrimId::Relax);
                self.define_simple_macro("newauthor", 0, "\\ftxMnNewauthor", span);
                if self.vfs.read_file("tcrm0800.tfm").is_some() {
                    let _ = self
                        .fonts
                        .shared_font("tcrm0800", Scaled::from_pt_f64(8.0), self.vfs);
                }
                self.provide_macro_if_undef("upartial", 0, "\\partial", span);
                self.provide_macro_if_undef("upi", 0, "\\pi", span);
                self.provide_macro_if_undef("umu", 0, "\\mu", span);
                self.provide_macro_if_undef("ion", 2, "{#1\\,\\textsc{#2}}", span);
                self.provide_macro_if_undef("fd", 0, ".\\!\\!^{\\mathrm{d}}", span);
                self.provide_macro_if_undef("fh", 0, ".\\!\\!^{\\mathrm{h}}", span);
                self.provide_macro_if_undef("fm", 0, ".\\!\\!^{\\mathrm{m}}", span);
                self.provide_macro_if_undef("fs", 0, ".\\!\\!^{\\mathrm{s}}", span);
                self.provide_macro_if_undef("fdg", 0, ".\\!\\!^{\\circ}", span);
                self.provide_macro_if_undef("fp", 0, ".\\!\\!^{\\scriptscriptstyle\\prime}", span);
                self.provide_macro_if_undef("farcm", 0, ".\\mkern-4mu^\\prime", span);
                self.provide_macro_if_undef("farcs", 0, ".\\!\\!^{\\prime\\prime}", span);
                self.provide_macro_if_undef("sun", 0, "\\odot", span);
                self.provide_macro_if_undef("degr", 0, "^\\circ", span);
                self.provide_macro_if_undef("arcmin", 0, "^\\prime", span);
                self.provide_macro_if_undef("arcsec", 0, "^{\\prime\\prime}", span);
            }
            "iopart" => {
                self.set_internal_str("__ftx_sci_cls", "iopart", span);
                self.set_sci_usize("__ftx_iop_addr_n", 0, span);
                self.set_internal_str("__ftx_iop_eads", "", span);

                for alias in [
                    "paper", "letter", "review", "topical", "rapid", "note", "prelim",
                    "comment", "ftc",
                ] {
                    self.bind_prim_global(alias, PrimId::Title);
                }
                for meta in ["eads", "pacs", "pacno", "ams", "submitto", "submitted"] {
                    self.bind_prim_global(meta, PrimId::AuthorMeta);
                }
                self.provide_macro_if_undef("mailto", 1, "\\texttt{#1}", span);
                self.provide_macro_if_undef("nonum", 0, "", span);
                self.provide_macro_if_undef("fl", 0, "\\noindent ", span);
                self.provide_macro_if_undef("Or", 0, "\\qquad ", span);
                self.provide_macro_if_undef("rmd", 0, "\\mathrm{d}", span);
                self.provide_macro_if_undef("rmi", 0, "\\mathrm{i}", span);
                self.provide_macro_if_undef("rme", 0, "\\mathrm{e}", span);
                self.provide_macro_if_undef("eref", 1, "(\\ref{#1})", span);
                self.provide_macro_if_undef("sref", 1, "section~\\ref{#1}", span);
                self.provide_macro_if_undef("fref", 1, "figure~\\ref{#1}", span);
                self.provide_macro_if_undef("tref", 1, "table~\\ref{#1}", span);
                self.provide_macro_if_undef("Eref", 1, "Equation~(\\ref{#1})", span);
                self.provide_macro_if_undef("Sref", 1, "Section~\\ref{#1}", span);
                self.provide_macro_if_undef("Fref", 1, "Figure~\\ref{#1}", span);
                self.provide_macro_if_undef("Tref", 1, "Table~\\ref{#1}", span);
                self.provide_macro_if_undef("opencircle", 0, "\\circ", span);
                self.provide_macro_if_undef("fullcircle", 0, "\\bullet", span);
                self.provide_macro_if_undef("opensquare", 0, "\\square", span);
                self.define_simple_macro("ack", 0, "\\section*{Acknowledgments}", span);
            }
            "elsarticle" | "elsart" | "elsart3p" | "elsart5p" => {
                self.set_internal_str("__ftx_sci_cls", "elsarticle", span);
                self.set_sci_usize("__ftx_els_au_n", 0, span);
                self.set_sci_usize("__ftx_els_addr_n", 0, span);
                self.set_sci_usize("__ftx_els_cor_n", 0, span);
                self.set_sci_usize("__ftx_els_fn_n", 0, span);
                self.set_sci_usize("__ftx_els_ead_n", 0, span);
                self.set_internal_str("__ftx_els_last_au", "", span);
                self.set_internal_toks("__ftx_els_abstract_toks", Vec::new());
                self.set_internal_toks("__ftx_els_keyword_toks", Vec::new());

                for meta in [
                    "cortext",
                    "fntext",
                    "tnotetext",
                    "tnoteref",
                    "corref",
                    "fnref",
                    "journal",
                    "biboptions",
                    "modulolinenumbers",
                ] {
                    self.bind_prim_global(meta, PrimId::AuthorMeta);
                }
                self.define_simple_macro("sep", 0, ", ", span);
            }
            _ => {}
        }
    }

    /// Package hook for `extsizes` (`9pt` normal metrics `9pt / 11pt` from TeX Live `size9.clo`).
    pub(in crate::vm) fn apply_science_package(&mut self, pkg_lower: &str, span: SourceSpan) -> bool {
        if pkg_lower == "extsizes" {
            if self.eqtb.count(CountReg::CLASS_PT) == 9 {
                let sz = Scaled::from_pt_f64(9.0);
                let bls = Scaled::from_pt_f64(11.0);
                let mut ts = self.eqtb.skip(SkipReg::TOPSKIP);
                ts.width = sz;
                self.eqtb.set_skip(SkipReg::TOPSKIP, ts, true);
                let pi = if self.eqtb.count(CountReg::COLUMN_COUNT) >= 2 {
                    Scaled::from_pt_f64(9.25)
                } else {
                    Scaled::from_pt_f64(14.0)
                };
                self.eqtb.set_dimen(DimenReg::PARINDENT, pi, true);
                self.record_class_normal_metrics(sz, bls, span);
                self.apply_nfss_size_and_bls(sz, bls, true);
            }
            return true;
        }
        false
    }

    /// Capture `\title[short]{long}` (and `iopart`'s `\paper[short]{long}` etc.).
    pub(in crate::vm) fn capture_science_title(
        &mut self,
        opt_toks: Option<Vec<Token>>,
        raw: Vec<Token>,
        span: SourceSpan,
    ) {
        if self.in_local_pkg_or_cls() {
            return;
        }
        let full_plain = Self::normalize_ws_key(&self.preview_tokens_without_thanks(&raw));
        let short_plain = opt_toks
            .as_ref()
            .map(|t| Self::normalize_ws_key(&self.preview_tokens_without_thanks(t)))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| full_plain.clone());
        if self.is_mn2e_family() || self.is_iopart_class() {
            self.set_eqtb_str_toks(TOKS_RUNNING_TITLE, &short_plain, span);
        }
    }

    /// Intercept `\author[opt]{raw}` when a science journal class owns structured front matter.
    /// Returns `true` if handled exclusively here (caller should not run default `set_or_append_author_tokens`).
    pub(in crate::vm) fn capture_science_author(
        &mut self,
        opt_toks: Option<Vec<Token>>,
        raw: Vec<Token>,
        span: SourceSpan,
    ) -> bool {
        if self.in_local_pkg_or_cls() {
            return false;
        }
        let sci = self.active_sci_cls();
        match sci.as_str() {
            "achemso" => {
                if self
                    .get_internal_str("__ftx_acs_maketitle_done")
                    .is_some_and(|v| v == "1")
                {
                    return false;
                }
                let n = self.get_sci_usize("__ftx_acs_au_n");
                if self
                    .get_internal_str("__ftx_acs_open_has_aff")
                    .is_some_and(|v| v == "1")
                {
                    self.set_sci_usize("__ftx_acs_open_start", n, span);
                    self.set_internal_str("__ftx_acs_open_has_aff", "0", span);
                }
                self.set_internal_toks(&format!("__ftx_acs_au_toks_{n}"), raw.clone());
                self.set_internal_str(&format!("__ftx_acs_au_affs_{n}"), "", span);
                self.set_internal_str(&format!("__ftx_acs_au_alts_{n}"), "", span);
                self.set_internal_str(&format!("__ftx_acs_au_email_{n}"), "0", span);
                self.set_internal_str("__ftx_acs_last_au", &n.to_string(), span);
                self.set_sci_usize("__ftx_acs_au_n", n + 1, span);
                let plain = Self::normalize_ws_key(&self.preview_tokens_without_thanks(&raw));
                if !plain.is_empty() {
                    if !self.author_text.is_empty() {
                        self.author_text.push_str(", ");
                    }
                    self.author_text.push_str(&plain);
                }
                true
            }
            "mn2e" | "mnras" => {
                let short_au = opt_toks
                    .as_ref()
                    .map(|t| Self::normalize_ws_key(&self.preview_tokens_without_thanks(t)))
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| {
                        Self::normalize_ws_key(&self.preview_tokens_without_thanks(&raw))
                    });
                self.set_eqtb_str_toks(TOKS_RUNNING_AUTHOR, &short_au, span);
                self.set_internal_toks("__ftx_mn_author_toks", raw.clone());
                let preview = self.preview_tokens_without_thanks(&raw);
                self.author_text = preview;
                true
            }
            "iopart" => {
                if self
                    .get_internal_str("__ftx_iop_fm_done")
                    .is_some_and(|v| v == "1")
                {
                    return false;
                }
                let mut cur = self.get_internal_toks("__ftx_iop_au_toks").unwrap_or_default();
                if !cur.is_empty() {
                    cur.extend(Self::str_to_other_tokens(", ", span));
                }
                cur.extend(raw.clone());
                self.set_internal_toks("__ftx_iop_au_toks", cur);
                let plain = Self::normalize_ws_key(&self.preview_tokens_without_thanks(&raw));
                if !plain.is_empty() {
                    if !self.author_text.is_empty() {
                        self.author_text.push_str(", ");
                    }
                    self.author_text.push_str(&plain);
                }
                true
            }
            "elsarticle" => {
                if self
                    .get_internal_str("__ftx_els_fm_done")
                    .is_some_and(|v| v == "1")
                {
                    return false;
                }
                let n = self.get_sci_usize("__ftx_els_au_n");
                let akeys = opt_toks
                    .as_ref()
                    .map(|t| self.tokens_to_plain_text(t))
                    .unwrap_or_default();
                let (clean_toks, cor_keys, fn_keys) = self.extract_elsarticle_author_refs(&raw);
                let plain = Self::normalize_ws_key(&self.preview_tokens_without_thanks(&clean_toks));
                self.set_internal_toks(&format!("__ftx_els_au_toks_{n}"), clean_toks);
                self.set_internal_str(&format!("__ftx_els_au_plain_{n}"), &plain, span);
                self.set_internal_str(&format!("__ftx_els_au_akeys_{n}"), akeys.trim(), span);
                self.set_internal_str(
                    &format!("__ftx_els_au_cors_{n}"),
                    &cor_keys.join(","),
                    span,
                );
                self.set_internal_str(
                    &format!("__ftx_els_au_fns_{n}"),
                    &fn_keys.join(","),
                    span,
                );
                self.set_internal_str("__ftx_els_last_au", &n.to_string(), span);
                self.set_sci_usize("__ftx_els_au_n", n + 1, span);
                if !plain.is_empty() {
                    if !self.author_text.is_empty() {
                        self.author_text.push_str(", ");
                    }
                    self.author_text.push_str(&plain);
                }
                true
            }
            _ => false,
        }
    }

    fn extract_elsarticle_author_refs(
        &self,
        raw: &[Token],
    ) -> (Vec<Token>, Vec<String>, Vec<String>) {
        let mut clean = Vec::with_capacity(raw.len());
        let mut cors = Vec::new();
        let mut fns = Vec::new();
        let mut i = 0usize;
        while i < raw.len() {
            if let TokenKind::ControlSeq(cid) = raw[i].kind {
                let cname = self.interner.resolve(cid);
                if matches!(cname, "corref" | "fnref" | "tnoteref") {
                    let kind = cname;
                    i += 1;
                    while i < raw.len()
                        && matches!(raw[i].kind, TokenKind::Char { cat: CatCode::Space, .. })
                    {
                        i += 1;
                    }
                    let mut arg_s = String::new();
                    if i < raw.len() && self.is_begin_group_token(&raw[i]) {
                        i += 1;
                        let mut depth = 1i32;
                        while i < raw.len() && depth > 0 {
                            if self.is_begin_group_token(&raw[i]) {
                                depth += 1;
                            } else if self.is_end_group_token(&raw[i]) {
                                depth -= 1;
                                if depth == 0 {
                                    i += 1;
                                    break;
                                }
                            } else if let TokenKind::Char { ch, .. } = raw[i].kind {
                                arg_s.push(ch);
                            }
                            i += 1;
                        }
                    }
                    for part in arg_s.split(',') {
                        let pt = part.trim();
                        if !pt.is_empty() {
                            if kind == "corref" {
                                cors.push(pt.to_string());
                            } else if kind == "fnref" {
                                fns.push(pt.to_string());
                            }
                        }
                    }
                    continue;
                }
            }
            clean.push(raw[i]);
            i += 1;
        }
        (clean, cors, fns)
    }

    fn record_achemso_affil_dedup(&mut self, raw: Vec<Token>, span: SourceSpan) -> Option<usize> {
        let preview = self.preview_tokens_without_thanks(&raw);
        let norm_key = Self::normalize_ws_key(&preview);
        if norm_key.is_empty() {
            return None;
        }
        let aff_n = self.get_sci_usize("__ftx_acs_aff_n");
        for idx in 1..=aff_n {
            if self
                .get_internal_str(&format!("__ftx_acs_aff_key_{idx}"))
                .is_some_and(|k| k == norm_key)
            {
                return Some(idx);
            }
        }
        let next_idx = aff_n + 1;
        self.set_internal_str(&format!("__ftx_acs_aff_key_{next_idx}"), &norm_key, span);
        self.set_internal_toks(&format!("__ftx_acs_aff_toks_{next_idx}"), raw);
        self.set_sci_usize("__ftx_acs_aff_n", next_idx, span);
        Some(next_idx)
    }

    fn append_csv_index(&mut self, key: &str, idx_s: &str, span: SourceSpan) {
        let cur = self.get_internal_str(key).unwrap_or_default();
        if !cur.split(',').any(|p| p.trim() == idx_s) {
            let next = if cur.trim().is_empty() {
                idx_s.to_string()
            } else {
                format!("{cur},{idx_s}")
            };
            self.set_internal_str(key, &next, span);
        }
    }

    /// Intercept `\affiliation`, `\alsoaffiliation`, `\altaffiliation`, `\keywords` when active.
    pub(in crate::vm) fn capture_science_affiliation(
        &mut self,
        cmd_name: &str,
        opt_toks: Option<Vec<Token>>,
        raw: Vec<Token>,
        span: SourceSpan,
    ) -> bool {
        if self.in_local_pkg_or_cls() {
            return false;
        }
        let sci = self.active_sci_cls();
        if sci == "achemso" {
            match cmd_name {
                "affiliation" => {
                    if let Some(aff_idx) = self.record_achemso_affil_dedup(raw, span) {
                        let n = self.get_sci_usize("__ftx_acs_au_n");
                        let open_start = self.get_sci_usize("__ftx_acs_open_start").min(n);
                        let aff_s = aff_idx.to_string();
                        for k in open_start..n {
                            self.append_csv_index(&format!("__ftx_acs_au_affs_{k}"), &aff_s, span);
                        }
                        self.set_internal_str("__ftx_acs_open_has_aff", "1", span);
                    }
                    return true;
                }
                "alsoaffiliation" => {
                    if let Some(aff_idx) = self.record_achemso_affil_dedup(raw, span) {
                        if let Some(last_s) = self.get_internal_str("__ftx_acs_last_au") {
                            if let Ok(k) = last_s.trim().parse::<usize>() {
                                let aff_s = aff_idx.to_string();
                                self.append_csv_index(
                                    &format!("__ftx_acs_au_affs_{k}"),
                                    &aff_s,
                                    span,
                                );
                            }
                        }
                    }
                    return true;
                }
                "altaffiliation" => {
                    let preview = Self::normalize_ws_key(&self.preview_tokens_without_thanks(&raw));
                    if !preview.is_empty() {
                        let alt_n = self.get_sci_usize("__ftx_acs_alt_n") + 1;
                        self.set_internal_toks(&format!("__ftx_acs_alt_toks_{alt_n}"), raw);
                        self.set_sci_usize("__ftx_acs_alt_n", alt_n, span);
                        if let Some(last_s) = self.get_internal_str("__ftx_acs_last_au") {
                            if let Ok(k) = last_s.trim().parse::<usize>() {
                                self.append_csv_index(
                                    &format!("__ftx_acs_au_alts_{k}"),
                                    &alt_n.to_string(),
                                    span,
                                );
                            }
                        }
                    }
                    return true;
                }
                "keywords" => {
                    self.set_internal_toks("__ftx_acs_keywords_toks", raw);
                    return true;
                }
                _ => {}
            }
        }
        let _ = opt_toks;
        false
    }

    pub(in crate::vm) fn capture_science_email(&mut self, raw_url: &str, span: SourceSpan) -> bool {
        if self.in_local_pkg_or_cls() || !self.is_achemso_class() {
            return false;
        }
        let trimmed = raw_url.trim();
        if trimmed.is_empty() {
            return true;
        }
        if let Some(last_s) = self.get_internal_str("__ftx_acs_last_au") {
            if let Ok(k) = last_s.trim().parse::<usize>() {
                self.set_internal_str(&format!("__ftx_acs_au_email_{k}"), "1", span);
            }
        }
        let cur = self.get_internal_str("__ftx_acs_emails").unwrap_or_default();
        let next = if cur.trim().is_empty() {
            trimmed.to_string()
        } else {
            format!("{cur}; {trimmed}")
        };
        self.set_internal_str("__ftx_acs_emails", &next, span);
        true
    }

    pub(in crate::vm) fn handle_science_setkeys(
        &mut self,
        fam_toks: &[Token],
        kv_toks: &[Token],
        span: SourceSpan,
    ) {
        let fam = self.tokens_to_plain_text(fam_toks).trim().to_ascii_lowercase();
        if fam == "acs" {
            let kv = self.tokens_to_plain_text(kv_toks);
            for part in kv.split(',') {
                let norm: String = part.chars().filter(|c| !c.is_whitespace()).collect();
                match norm.to_ascii_lowercase().as_str() {
                    "abbreviations=true" | "abbreviations" => {
                        self.set_internal_str("__ftx_acs_show_abbrevs", "1", span);
                    }
                    "abbreviations=false" => {
                        self.set_internal_str("__ftx_acs_show_abbrevs", "0", span);
                    }
                    "keywords=true" | "keywords" => {
                        self.set_internal_str("__ftx_acs_show_keywords", "1", span);
                    }
                    "keywords=false" => {
                        self.set_internal_str("__ftx_acs_show_keywords", "0", span);
                    }
                    _ => {}
                }
            }
        }
    }

    /// Handle science-journal metadata commands in `AuthorMeta` (`\address`, `\ead`, `\eads`,
    /// `\corref`, `\cortext`, `\fntext`, `\pagerange`, `\pubyear`, `\abbreviations`, etc.).
    pub(in crate::vm) fn handle_science_author_meta(
        &mut self,
        name: &str,
        opt_toks: &Option<Vec<Token>>,
        span: SourceSpan,
    ) -> Option<Option<StomachCommand>> {
        if self.in_local_pkg_or_cls() {
            return None;
        }
        let sci = self.active_sci_cls();
        match (sci.as_str(), name) {
            ("achemso", "abbreviations") => {
                let raw = self.read_macro_arg();
                self.set_internal_toks("__ftx_acs_abbrevs_toks", raw);
                return Some(None);
            }
            ("achemso", "phone" | "fax") => {
                let val = self.read_braced_or_word_text();
                let key = if name == "phone" {
                    "__ftx_acs_phones"
                } else {
                    "__ftx_acs_faxes"
                };
                let trimmed = val.trim();
                if !trimmed.is_empty() {
                    let cur = self.get_internal_str(key).unwrap_or_default();
                    let next = if cur.is_empty() {
                        trimmed.to_string()
                    } else {
                        format!("{cur}; {trimmed}")
                    };
                    self.set_internal_str(key, &next, span);
                }
                return Some(None);
            }
            ("mn2e" | "mnras", "pagerange") => {
                let raw = self.read_macro_arg();
                let plain = self.resolve_mn2e_pagerange(&raw);
                self.set_internal_str("__ftx_mn_pagerange", &plain, span);
                self.set_internal_toks("__ftx_mn_pagerange_toks", raw);
                self.sync_mn2e_footer_toks(span);
                return Some(None);
            }
            ("mn2e" | "mnras", "pubyear") => {
                let val = self.read_braced_or_word_text();
                let trimmed = val.trim();
                if !trimmed.is_empty() {
                    self.set_internal_str("__ftx_mn_pubyear", trimmed, span);
                    self.sync_mn2e_footer_toks(span);
                }
                return Some(None);
            }
            ("mn2e" | "mnras", "volume") => {
                let val = self.read_braced_or_word_text();
                let trimmed = val.trim();
                if !trimmed.is_empty() {
                    self.set_internal_str("__ftx_mn_volume", trimmed, span);
                    self.sync_mn2e_footer_toks(span);
                }
                return Some(None);
            }
            ("mn2e" | "mnras", "nokeywords") => {
                if self
                    .get_internal_str("__ftx_mn_span_open")
                    .is_some_and(|v| v == "1")
                {
                    self.set_internal_str("__ftx_mn_span_open", "0", span);
                    let par_id = self.interner.intern("par");
                    let end_id = self.interner.intern("__ferritex_endspanhdr");
                    let mut seq = vec![Token::new(TokenKind::ControlSeq(par_id), span)];
                    seq.extend(self.tokenize_tex_snippet("\\vspace{37pt}", span));
                    seq.push(Token::new(TokenKind::ControlSeq(end_id), span));
                    self.push_tokens(seq);
                }
                return Some(None);
            }
            ("iopart", "address") => {
                let raw = self.read_macro_arg();
                let n = self.get_sci_usize("__ftx_iop_addr_n");
                self.set_internal_toks(&format!("__ftx_iop_addr_toks_{n}"), raw);
                self.set_sci_usize("__ftx_iop_addr_n", n + 1, span);
                return Some(None);
            }
            ("iopart", "ead" | "eads") => {
                if name == "ead" {
                    let s = self.read_verbatim_url_arg(false);
                    let trimmed = s.trim();
                    if !trimmed.is_empty() {
                        let cur = self.get_internal_str("__ftx_iop_eads").unwrap_or_default();
                        let next = if cur.is_empty() {
                            trimmed.to_string()
                        } else {
                            format!("{cur}, {trimmed}")
                        };
                        self.set_internal_str("__ftx_iop_eads", &next, span);
                    }
                } else {
                    let toks = self.read_macro_arg();
                    let exp = self.expand_token_vec(toks);
                    let plain = Self::normalize_ws_key(&self.tokens_to_plain_text(&exp));
                    if !plain.is_empty() {
                        let cur = self.get_internal_str("__ftx_iop_eads").unwrap_or_default();
                        let next = if cur.is_empty() {
                            plain
                        } else {
                            format!("{cur}, {plain}")
                        };
                        self.set_internal_str("__ftx_iop_eads", &next, span);
                    }
                }
                return Some(None);
            }
            ("iopart", "pacs" | "pacno" | "ams" | "submitto" | "submitted") => {
                if name != "submitted" || self.peek_is_begin_group() {
                    let _ = self.read_macro_arg();
                }
                return Some(None);
            }
            ("elsarticle", "address") => {
                let raw = self.read_macro_arg();
                let key_s = opt_toks
                    .as_ref()
                    .map(|t| self.tokens_to_plain_text(t).trim().to_string())
                    .unwrap_or_default();
                let n = self.get_sci_usize("__ftx_els_addr_n");
                self.set_internal_str(&format!("__ftx_els_addr_key_{n}"), &key_s, span);
                self.set_internal_toks(&format!("__ftx_els_addr_toks_{n}"), raw);
                self.set_sci_usize("__ftx_els_addr_n", n + 1, span);
                return Some(None);
            }
            ("elsarticle", "cortext") => {
                let raw = self.read_macro_arg();
                let key_s = opt_toks
                    .as_ref()
                    .map(|t| self.tokens_to_plain_text(t).trim().to_string())
                    .unwrap_or_default();
                let n = self.get_sci_usize("__ftx_els_cor_n");
                self.set_internal_str(&format!("__ftx_els_cor_key_{n}"), &key_s, span);
                self.set_internal_toks(&format!("__ftx_els_cor_toks_{n}"), raw);
                self.set_sci_usize("__ftx_els_cor_n", n + 1, span);
                return Some(None);
            }
            ("elsarticle", "fntext") => {
                let raw = self.read_macro_arg();
                let key_s = opt_toks
                    .as_ref()
                    .map(|t| self.tokens_to_plain_text(t).trim().to_string())
                    .unwrap_or_default();
                let n = self.get_sci_usize("__ftx_els_fn_n");
                self.set_internal_str(&format!("__ftx_els_fn_key_{n}"), &key_s, span);
                self.set_internal_toks(&format!("__ftx_els_fn_toks_{n}"), raw);
                self.set_sci_usize("__ftx_els_fn_n", n + 1, span);
                return Some(None);
            }
            ("elsarticle", "ead") => {
                let email = self.read_verbatim_url_arg(false);
                let clean = email.trim().to_string();
                let opt_s = opt_toks
                    .as_ref()
                    .map(|t| self.tokens_to_plain_text(t))
                    .unwrap_or_default();
                if !clean.is_empty() {
                    let is_url = opt_s
                        .split(',')
                        .any(|p| p.trim().eq_ignore_ascii_case("url"));
                    let au_idx = self.get_internal_str("__ftx_els_last_au").unwrap_or_default();
                    let n = self.get_sci_usize("__ftx_els_ead_n");
                    self.set_internal_str(&format!("__ftx_els_ead_val_{n}"), &clean, span);
                    self.set_internal_str(
                        &format!("__ftx_els_ead_url_{n}"),
                        if is_url { "1" } else { "0" },
                        span,
                    );
                    self.set_internal_str(&format!("__ftx_els_ead_au_{n}"), au_idx.trim(), span);
                    self.set_sci_usize("__ftx_els_ead_n", n + 1, span);
                }
                return Some(None);
            }
            ("elsarticle", "corref" | "fnref" | "tnoteref") => {
                let _ = self.read_braced_or_word_text();
                return Some(None);
            }
            ("elsarticle", "tnotetext" | "journal" | "biboptions") => {
                let _ = self.read_macro_arg();
                return Some(None);
            }
            ("elsarticle", "modulolinenumbers") => {
                return Some(None);
            }
            _ => {}
        }
        None
    }

    /// Hook called at `\begin{document}`: returns trailing auto-frontmatter tokens (`achemso`).
    pub(in crate::vm) fn on_begin_science_document(&mut self, span: SourceSpan) -> Vec<Token> {
        if self.is_achemso_class() {
            let cs = self.interner.intern("__ftx_acs_auto_maketitle");
            vec![Token::new(TokenKind::ControlSeq(cs), span)]
        } else {
            Vec::new()
        }
    }

    /// Hook called at `\end{document}`: flushes deferred `achemso` `tocentry` (`TOC Graphic`)
    /// before terminating the document. Returns `true` if tokens were pushed (caller returns `None`).
    pub(in crate::vm) fn on_end_science_document(&mut self, span: SourceSpan) -> bool {
        if !self.is_achemso_class() {
            return false;
        }
        if self
            .get_internal_str("__ftx_acs_toc_emitted")
            .is_some_and(|v| v == "1")
        {
            return false;
        }
        let toc_toks = self
            .get_internal_toks("__ftx_acs_tocentry_toks")
            .unwrap_or_default();
        if toc_toks.is_empty() {
            return false;
        }
        self.set_internal_str("__ftx_acs_toc_emitted", "1", span);
        let switch_cmd = if self.eqtb.count(CountReg::COLUMN_COUNT) >= 2 {
            "\\par\\clearpage\\onecolumn"
        } else {
            "\\par\\clearpage"
        };
        // `achemso-jacsat.cfg`: `8.25cm x 4.45cm` (`234.7pt x 126.6pt`) framed `0.4pt` box
        // under `\section*{TOC Graphic}` on its own page.
        let pre = format!(
            "{switch_cmd}\\section*{{TOC Graphic}}\\vspace{{12pt}}{{\\def\\baselinestretch{{1}}\\selectfont\\noindent\\hbox to \\textwidth{{\\hfil\\vrule width 0.4pt height 135.4pt depth 0pt\\vbox to 135.4pt{{\\hrule width 242.7pt height 0.4pt\\kern 4pt\\hbox to 242.7pt{{\\hfil\\vbox to 126.6pt{{\\hsize=234.7pt\\linewidth=234.7pt\\columnwidth=234.7pt\\centering\\vfil "
        );
        let post = "\\par\\vfil}\\hfil}\\kern 4pt\\hrule width 242.7pt height 0.4pt}\\vrule width 0.4pt height 135.4pt depth 0pt\\hfil}}\\par}\\end{document}";
        let mut seq = self.tokenize_tex_snippet(&pre, span);
        seq.extend(toc_toks);
        seq.extend(self.tokenize_tex_snippet(post, span));
        self.push_tokens(seq);
        true
    }

    /// Read balanced tokens up to `\end{target_env}` without dropping macros or math.
    pub(in crate::vm) fn read_balanced_env_tokens(&mut self, target_env: &str) -> Vec<Token> {
        let mut body: Vec<Token> = Vec::new();
        let mut depth = 1i32;
        let mut safety = 0usize;
        while depth > 0 && safety < 131_072 {
            safety += 1;
            let Some(tok) = self.next_raw_token() else {
                break;
            };
            if let TokenKind::ControlSeq(cid) = tok.kind {
                let cname = self.interner.resolve(cid);
                if cname == "begin" || cname == "end" {
                    let is_begin = cname == "begin";
                    let mut look = vec![tok];
                    while let Some(ws) = self.next_raw_token() {
                        let is_sp = matches!(ws.kind, TokenKind::Char { cat: CatCode::Space, .. });
                        look.push(ws);
                        if !is_sp {
                            break;
                        }
                    }
                    if look.last().is_some_and(|t| self.is_begin_group_token(t)) {
                        let mut env_name = String::new();
                        let mut grp_d = 1i32;
                        while grp_d > 0 {
                            let Some(nt) = self.next_raw_token() else {
                                break;
                            };
                            if self.is_begin_group_token(&nt) {
                                grp_d += 1;
                                look.push(nt);
                            } else if self.is_end_group_token(&nt) {
                                grp_d -= 1;
                                look.push(nt);
                            } else {
                                if grp_d == 1 {
                                    if let TokenKind::Char { ch, .. } = nt.kind {
                                        env_name.push(ch);
                                    }
                                }
                                look.push(nt);
                            }
                        }
                        if env_name.trim() == target_env {
                            if is_begin {
                                depth += 1;
                            } else {
                                depth -= 1;
                                if depth == 0 {
                                    break;
                                }
                            }
                        }
                    }
                    body.extend(look);
                    continue;
                }
            }
            body.push(tok);
        }
        body
    }

    fn trim_leading_ws_and_par(&self, toks: &[Token]) -> Vec<Token> {
        let mut start = 0usize;
        while start < toks.len() {
            let skip = match toks[start].kind {
                TokenKind::Char {
                    cat: CatCode::Space,
                    ..
                } => true,
                TokenKind::ControlSeq(cid) => {
                    cid == self.par_cs || self.interner.resolve(cid) == "par"
                }
                _ => false,
            };
            if skip {
                start += 1;
            } else {
                break;
            }
        }
        toks[start..].to_vec()
    }

    /// `achemso` footnote symbol table (`achemso.cls` `\acs@author@fnsymbol`).
    fn achemso_symbol_tex(idx: usize) -> &'static str {
        match idx {
            0 => "\\ast",
            1 => "\\dagger",
            2 => "\\ddagger",
            3 => "\\P",
            4 => "\\S",
            5 => "\\|",
            6 => "\\perp",
            7 => "\\#",
            8 => "@",
            9 => "\\triangle",
            _ => "\\nabla",
        }
    }

    fn achemso_symbol_text_prefix(idx: usize) -> &'static str {
        match idx {
            1 => "\\dag",
            2 => "\\ddag",
            3 => "\\P",
            4 => "\\S",
            5 => "$\\|$",
            6 => "$\\perp$",
            7 => "\\#",
            8 => "@",
            9 => "$\\triangle$",
            _ => "$\\nabla$",
        }
    }

    /// Intercept `\maketitle` (and `__ftx_acs_auto_maketitle`) for `achemso`, `mn2e`, and `iopart`.
    pub(in crate::vm) fn try_emit_science_maketitle(
        &mut self,
        span: SourceSpan,
    ) -> Option<Option<StomachCommand>> {
        let sci = self.active_sci_cls();
        match sci.as_str() {
            "achemso" => Some(self.emit_achemso_maketitle(span)),
            "mn2e" => Some(self.emit_mn2e_maketitle(span)),
            "iopart" => Some(self.emit_iopart_frontmatter(span)),
            _ => None,
        }
    }

    fn emit_achemso_maketitle(&mut self, span: SourceSpan) -> Option<StomachCommand> {
        if self
            .get_internal_str("__ftx_acs_maketitle_done")
            .is_some_and(|v| v == "1")
        {
            return None;
        }
        let title_toks = self.get_internal_toks("__ftx_title_toks").unwrap_or_default();
        let au_n = self.get_sci_usize("__ftx_acs_au_n");
        if title_toks.is_empty() && au_n == 0 {
            return None;
        }
        self.set_internal_str("__ftx_acs_maketitle_done", "1", span);
        self.set_internal_str("__ftx_maketitle_used", "1", span);

        let twocol = self.eqtb.count(CountReg::COLUMN_COUNT) >= 2;
        let aff_n = self.get_sci_usize("__ftx_acs_aff_n");
        let alt_n = self.get_sci_usize("__ftx_acs_alt_n");
        let show_aff_syms = (aff_n + alt_n) > 1 || alt_n > 0;

        // Install sans-serif title (`20.74pt` bold), author (`14.4pt`), and email (`12pt`) fonts
        let title_fk = self.select_cmss_font(Scaled::from_pt_f64(20.74), true);
        let author_fk = self.select_cmss_font(Scaled::from_pt_f64(14.4), false);
        let email_fk = self.select_cmss_font(Scaled::from_pt_f64(12.0), false);
        self.install_named_font_cs("ftxAcsTf", title_fk);
        self.install_named_font_cs("ftxAcsAf", author_fk);
        self.install_named_font_cs("ftxAcsEf", email_fk);

        let mut seq: Vec<Token> = Vec::new();
        if twocol {
            self.open_group();
            let full_tw = self.eqtb.dimen(DimenReg::FULL_TEXTWIDTH);
            self.eqtb.set_dimen(DimenReg::HSIZE, full_tw, false);
            self.eqtb.set_dimen(DimenReg::LATEX_LINEWIDTH, full_tw, false);
        }

        let top_pt = if twocol { "8pt" } else { "28pt" };
        let au_bls = if twocol { "18pt" } else { "28pt" };
        let aff_bls = if twocol { "14.5pt" } else { "22pt" };
        let aff_side = if twocol { "36pt" } else { "18pt" };
        let post_gap = if twocol { "14pt" } else { "18pt" };

        // 1. Centered bold sans-serif title (`20.74pt / 25pt` single-spaced)
        if !title_toks.is_empty() {
            seq.extend(self.tokenize_tex_snippet(
                &format!(
                    "{{\\def\\baselinestretch{{1}}\\vspace*{{{top_pt}}}\\centering\\ftxAcsTf\\baselineskip=25pt\\noindent "
                ),
                span,
            ));
            seq.extend(title_toks);
            seq.extend(self.tokenize_tex_snippet("\\par}", span));
        }

        // 2. Centered sans-serif author list with superscript symbols
        if au_n > 0 {
            let pre_au_v = if twocol { "14pt" } else { "20pt" };
            seq.extend(self.tokenize_tex_snippet(
                &format!(
                    "\\vspace{{{pre_au_v}}}{{\\def\\baselinestretch{{1}}\\centering\\ftxAcsAf\\baselineskip={au_bls}\\noindent "
                ),
                span,
            ));
            for k in 0..au_n {
                if k > 0 {
                    if k + 1 == au_n {
                        seq.extend(Self::str_to_tokens(" and ", span));
                    } else {
                        seq.extend(Self::str_to_tokens(" ", span));
                    }
                }
                let au_toks = self
                    .get_internal_toks(&format!("__ftx_acs_au_toks_{k}"))
                    .unwrap_or_default();
                seq.extend(au_toks);
                if au_n >= 3 && k + 1 < au_n {
                    seq.extend(Self::str_to_other_tokens(",", span));
                }
                let mut syms: Vec<&'static str> = Vec::new();
                if self
                    .get_internal_str(&format!("__ftx_acs_au_email_{k}"))
                    .is_some_and(|v| v == "1")
                {
                    syms.push(Self::achemso_symbol_tex(0));
                }
                if show_aff_syms {
                    let aff_csv = self
                        .get_internal_str(&format!("__ftx_acs_au_affs_{k}"))
                        .unwrap_or_default();
                    for p in aff_csv.split(',') {
                        if let Ok(idx) = p.trim().parse::<usize>() {
                            if idx >= 1 {
                                syms.push(Self::achemso_symbol_tex(idx));
                            }
                        }
                    }
                    let alt_csv = self
                        .get_internal_str(&format!("__ftx_acs_au_alts_{k}"))
                        .unwrap_or_default();
                    for p in alt_csv.split(',') {
                        if let Ok(idx) = p.trim().parse::<usize>() {
                            if idx >= 1 {
                                syms.push(Self::achemso_symbol_tex(aff_n + idx));
                            }
                        }
                    }
                }
                if !syms.is_empty() {
                    let sup_tex = format!("$^{{{}}}$", syms.join(","));
                    seq.extend(self.tokenize_tex_snippet(&sup_tex, span));
                }
            }
            seq.extend(self.tokenize_tex_snippet("\\par}", span));
        }

        // 3. Centered deduplicated italic affiliations (`12pt`)
        if aff_n > 0 || alt_n > 0 {
            let pre_aff_v = if twocol { "10pt" } else { "16pt" };
            seq.extend(self.tokenize_tex_snippet(
                &format!(
                    "\\vspace{{{pre_aff_v}}}{{\\def\\baselinestretch{{1}}\\leftskip={aff_side}\\rightskip={aff_side}\\centering\\normalfont\\fontsize{{12pt}}{{{aff_bls}}}\\selectfont "
                ),
                span,
            ));
            for idx in 1..=aff_n {
                let aff_toks = self
                    .get_internal_toks(&format!("__ftx_acs_aff_toks_{idx}"))
                    .unwrap_or_default();
                if aff_toks.is_empty() {
                    continue;
                }
                seq.extend(self.tokenize_tex_snippet("\\noindent ", span));
                if show_aff_syms {
                    let sym_p = Self::achemso_symbol_text_prefix(idx);
                    seq.extend(self.tokenize_tex_snippet(&format!("{{\\upshape {sym_p}}}"), span));
                }
                seq.extend(self.tokenize_tex_snippet("\\textit{", span));
                seq.extend(aff_toks);
                seq.extend(self.tokenize_tex_snippet("}\\par ", span));
            }
            for idx in 1..=alt_n {
                let alt_toks = self
                    .get_internal_toks(&format!("__ftx_acs_alt_toks_{idx}"))
                    .unwrap_or_default();
                if alt_toks.is_empty() {
                    continue;
                }
                let sym_p = Self::achemso_symbol_text_prefix(aff_n + idx);
                seq.extend(self.tokenize_tex_snippet(
                    &format!("\\noindent{{\\upshape {sym_p}}}\\textit{{"),
                    span,
                ));
                seq.extend(alt_toks);
                seq.extend(self.tokenize_tex_snippet("}\\par ", span));
            }
            seq.extend(self.tokenize_tex_snippet("}", span));
        }

        // 4. Centered sans-serif `E-mail: ...` line (`12pt / 14.5pt`)
        let emails = self.get_internal_str("__ftx_acs_emails").unwrap_or_default();
        if !emails.trim().is_empty() {
            let pre_em_v = if twocol { "10pt" } else { "16pt" };
            seq.extend(self.tokenize_tex_snippet(
                &format!(
                    "\\vspace{{{pre_em_v}}}{{\\def\\baselinestretch{{1}}\\centering\\ftxAcsEf\\baselineskip=14.5pt\\noindent E-mail: "
                ),
                span,
            ));
            seq.extend(self.url_str_to_roman_tokens(emails.trim(), span));
            seq.extend(self.tokenize_tex_snippet("\\par}", span));
        }

        seq.extend(self.tokenize_tex_snippet(&format!("\\vspace{{{post_gap}}}"), span));

        if twocol {
            let par_id = self.interner.intern("par");
            let end_id = self.interner.intern("__ferritex_endspanhdr");
            seq.push(Token::new(TokenKind::ControlSeq(par_id), span));
            seq.push(Token::new(TokenKind::ControlSeq(end_id), span));
            self.push_tokens(seq);
            Some(StomachCommand::SetColumns {
                columns: 2,
                spanning_header: true,
            })
        } else {
            self.push_tokens(seq);
            None
        }
    }

    fn split_mn2e_author_segments(&self, raw: &[Token]) -> Vec<(Vec<Token>, bool)> {
        let mut segments: Vec<(Vec<Token>, bool)> = Vec::new();
        let mut cur: Vec<Token> = Vec::new();
        let mut in_affil = false;
        let mut i = 0usize;
        while i < raw.len() {
            if let TokenKind::ControlSeq(cid) = raw[i].kind {
                let cname = self.interner.resolve(cid);
                if cname == "newauthor" || cname == "ftxMnNewauthor" {
                    if cur.iter().any(|t| !matches!(t.kind, TokenKind::Char { cat: CatCode::Space, .. })) {
                        segments.push((core::mem::take(&mut cur), in_affil));
                    } else {
                        cur.clear();
                    }
                    i += 1;
                    continue;
                }
                if cname == "\\" || cname == "and" || cname == "cr" {
                    if cur.iter().any(|t| !matches!(t.kind, TokenKind::Char { cat: CatCode::Space, .. })) {
                        segments.push((core::mem::take(&mut cur), in_affil));
                    } else {
                        cur.clear();
                    }
                    in_affil = true;
                    i += 1;
                    // Skip optional `*[dimen]` after `\\`
                    while i < raw.len()
                        && matches!(raw[i].kind, TokenKind::Char { cat: CatCode::Space, .. })
                    {
                        i += 1;
                    }
                    if i < raw.len() && matches!(raw[i].kind, TokenKind::Char { ch: '*', .. }) {
                        i += 1;
                    }
                    if i < raw.len() && matches!(raw[i].kind, TokenKind::Char { ch: '[', .. }) {
                        while i < raw.len() {
                            let is_r = matches!(raw[i].kind, TokenKind::Char { ch: ']', .. });
                            i += 1;
                            if is_r {
                                break;
                            }
                        }
                    }
                    continue;
                }
            }
            cur.push(raw[i]);
            i += 1;
        }
        if cur.iter().any(|t| !matches!(t.kind, TokenKind::Char { cat: CatCode::Space, .. })) {
            segments.push((cur, in_affil));
        }
        segments
    }

    fn resolve_mn2e_pagerange(&self, raw: &[Token]) -> String {
        if raw.is_empty() {
            return String::from("1--1");
        }
        let mut out = String::new();
        let mut i = 0usize;
        while i < raw.len() {
            match raw[i].kind {
                TokenKind::ControlSeq(cid) => {
                    let cname = self.interner.resolve(cid);
                    if cname == "pageref" || cname == "ref" {
                        i += 1;
                        while i < raw.len()
                            && matches!(raw[i].kind, TokenKind::Char { cat: CatCode::Space, .. } | TokenKind::Char { ch: '*', .. })
                        {
                            i += 1;
                        }
                        let mut key = String::new();
                        if i < raw.len()
                            && matches!(raw[i].kind, TokenKind::Char { cat: CatCode::BeginGroup, .. })
                        {
                            let mut depth = 1i32;
                            i += 1;
                            while i < raw.len() && depth > 0 {
                                match raw[i].kind {
                                    TokenKind::Char { cat: CatCode::BeginGroup, .. } => depth += 1,
                                    TokenKind::Char { cat: CatCode::EndGroup, .. } => {
                                        depth -= 1;
                                        if depth == 0 {
                                            i += 1;
                                            break;
                                        }
                                    }
                                    TokenKind::Char { ch, .. } => key.push(ch),
                                    _ => {}
                                }
                                i += 1;
                            }
                        }
                        let kt = key.trim();
                        if cname == "pageref" {
                            let pg = self
                                .label_pages
                                .get(kt)
                                .map(|p| p.to_string())
                                .unwrap_or_else(|| String::from("1"));
                            out.push_str(&pg);
                        } else {
                            let rf = self
                                .labels
                                .get(kt)
                                .cloned()
                                .unwrap_or_else(|| String::from("1"));
                            out.push_str(&rf);
                        }
                        continue;
                    }
                }
                TokenKind::Char { ch, cat, .. } => {
                    if !matches!(cat, CatCode::BeginGroup | CatCode::EndGroup) {
                        out.push(ch);
                    }
                }
                _ => {}
            }
            i += 1;
        }
        let clean = Self::normalize_ws_key(&out);
        if clean.is_empty() {
            String::from("1--1")
        } else {
            clean
        }
    }

    fn sync_mn2e_footer_toks(&mut self, span: SourceSpan) {
        let pubyr = self
            .get_internal_str("__ftx_mn_pubyear")
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| String::from("0000"));
        let vol = self
            .get_internal_str("__ftx_mn_volume")
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| String::from("000"));
        let pr = self
            .get_internal_toks("__ftx_mn_pagerange_toks")
            .filter(|t| !t.is_empty())
            .map(|t| self.resolve_mn2e_pagerange(&t))
            .or_else(|| self.get_internal_str("__ftx_mn_pagerange").filter(|s| !s.is_empty()))
            .unwrap_or_else(|| String::from("1--1"));
        self.set_eqtb_str_toks(TOKS_PUBYEAR, &format!("{pubyr}\x1f{vol}\x1f{pr}"), span);
    }

    fn emit_mn2e_maketitle(&mut self, span: SourceSpan) -> Option<StomachCommand> {
        if self
            .get_internal_str("__ftx_maketitle_used")
            .is_some_and(|v| v == "1")
        {
            return None;
        }
        self.set_internal_str("__ftx_maketitle_used", "1", span);
        self.sync_mn2e_footer_toks(span);

        let twocol = self.eqtb.count(CountReg::COLUMN_COUNT) >= 2;
        if twocol {
            self.open_group();
            let full_tw = self.eqtb.dimen(DimenReg::FULL_TEXTWIDTH);
            self.eqtb.set_dimen(DimenReg::HSIZE, full_tw, false);
            self.eqtb.set_dimen(DimenReg::LATEX_LINEWIDTH, full_tw, false);
            self.set_internal_str("__ftx_mn_span_open", "1", span);
        }

        let vol = self
            .get_internal_str("__ftx_mn_volume")
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| String::from("000"));
        let pubyear = self
            .get_internal_str("__ftx_mn_pubyear")
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| String::from("0000"));
        let pr_toks = self
            .get_internal_toks("__ftx_mn_pagerange_toks")
            .unwrap_or_default();
        let date_toks = self.get_internal_toks("__ftx_date_toks").unwrap_or_default();
        let explicit_date = (self.eqtb.count(LAYOUT_CLASS_REG) & 256) != 0 && !date_toks.is_empty();
        let printed_date = self.job_date.latex_today();

        let mut seq: Vec<Token> = Vec::new();
        // 1. Top `8pt` journal identification line
        seq.extend(self.tokenize_tex_snippet(
            &format!(
                "{{\\normalfont\\fontsize{{8pt}}{{10pt}}\\selectfont\\noindent Mon.\\ Not.\\ R.\\ Astron.\\ Soc.\\ \\textbf{{{vol}}}, "
            ),
            span,
        ));
        if pr_toks.is_empty() {
            seq.extend(Self::str_to_tokens("1--1", span));
        } else {
            seq.extend(pr_toks);
        }
        seq.extend(self.tokenize_tex_snippet(
            &format!(" ({pubyear})\\quad Printed {printed_date}\\quad (MN \\LaTeX\\ style file v2.2)\\par}}"),
            span,
        ));

        // 2. Flush-left `17pt / 20pt` Bold Title
        let title_toks = self.get_internal_toks("__ftx_title_toks").unwrap_or_default();
        if !title_toks.is_empty() {
            seq.extend(self.tokenize_tex_snippet(
                "\\vspace{16pt}{\\raggedright\\bfseries\\fontsize{17.28pt}{20pt}\\selectfont\\noindent ",
                span,
            ));
            seq.extend(title_toks);
            seq.extend(self.tokenize_tex_snippet("\\par}", span));
        }

        // 3. Flush-left `14.4pt / 17pt` Roman Author(s) + wrapped `8pt / 10pt` Italic Affiliations
        let au_raw = self.get_internal_toks("__ftx_mn_author_toks").unwrap_or_default();
        let segments = self.split_mn2e_author_segments(&au_raw);
        if !segments.is_empty() {
            seq.extend(self.tokenize_tex_snippet("\\vspace{14pt}", span));
            let mut prev_affil = false;
            for (idx, (seg_toks, is_affil)) in segments.into_iter().enumerate() {
                if !is_affil {
                    seq.extend(self.tokenize_tex_snippet(
                        "{\\raggedright\\normalfont\\fontsize{14.4pt}{17pt}\\selectfont\\noindent ",
                        span,
                    ));
                    seq.extend(seg_toks);
                    seq.extend(self.tokenize_tex_snippet("\\par}", span));
                } else {
                    if idx > 0 && !prev_affil {
                        seq.extend(self.tokenize_tex_snippet("\\vspace{14pt}", span));
                    }
                    seq.extend(self.tokenize_tex_snippet(
                        "{\\raggedright\\normalfont\\itshape\\fontsize{8pt}{9.5pt}\\selectfont\\noindent ",
                        span,
                    ));
                    seq.extend(seg_toks);
                    seq.extend(self.tokenize_tex_snippet("\\par}", span));
                }
                prev_affil = is_affil;
            }
        }

        // 4. Date line (`8pt / 10pt`)
        seq.extend(self.tokenize_tex_snippet(
            "\\vspace{22pt}{\\normalfont\\fontsize{8pt}{10pt}\\selectfont\\noindent ",
            span,
        ));
        if explicit_date {
            seq.extend(date_toks);
        } else {
            seq.extend(Self::str_to_tokens(&printed_date, span));
        }
        seq.extend(self.tokenize_tex_snippet("\\par}\\vspace{32pt}", span));

        self.push_tokens(seq);
        if twocol {
            Some(StomachCommand::SetColumns {
                columns: 2,
                spanning_header: true,
            })
        } else {
            None
        }
    }

    fn emit_iopart_frontmatter(&mut self, span: SourceSpan) -> Option<StomachCommand> {
        if self
            .get_internal_str("__ftx_iop_fm_done")
            .is_some_and(|v| v == "1")
        {
            return None;
        }
        let title_toks = self.get_internal_toks("__ftx_title_toks").unwrap_or_default();
        let au_toks = self.get_internal_toks("__ftx_iop_au_toks").unwrap_or_default();
        let addr_n = self.get_sci_usize("__ftx_iop_addr_n");
        let eads = self.get_internal_str("__ftx_iop_eads").unwrap_or_default();

        self.set_internal_str("__ftx_iop_fm_done", "1", span);
        self.set_internal_str("__ftx_maketitle_used", "1", span);
        if title_toks.is_empty() && au_toks.is_empty() {
            return None;
        }

        let is_12pt = self.eqtb.count(CountReg::CLASS_PT) >= 12;
        let (t_sz, t_bls, ind_pt, au_sz, au_bls, ad_sz, ad_bls) = if is_12pt {
            ("17.28pt", "22pt", "72pt", "12pt", "16pt", "10pt", "13pt")
        } else {
            ("14.4pt", "18pt", "60pt", "10pt", "12pt", "8pt", "9.5pt")
        };

        let mut seq: Vec<Token> = Vec::new();
        // 1. Flush-left Bold Title (`17.28pt / 22pt` at 12pt)
        if !title_toks.is_empty() {
            seq.extend(self.tokenize_tex_snippet(
                &format!(
                    "\\vspace*{{28pt}}{{\\raggedright\\hyphenpenalty=10000\\bfseries\\fontsize{{{t_sz}}}{{{t_bls}}}\\selectfont\\noindent "
                ),
                span,
            ));
            seq.extend(title_toks);
            seq.extend(self.tokenize_tex_snippet("\\par}", span));
        }

        // 2. `72pt` (`1in` from margin = `2in` from paper edge) indented Bold Authors
        if !au_toks.is_empty() {
            seq.extend(self.tokenize_tex_snippet(
                &format!(
                    "\\vspace{{16pt}}{{\\leftskip={ind_pt}\\rightskip=0pt plus 1fil\\parindent=0pt\\hyphenpenalty=10000\\bfseries\\fontsize{{{au_sz}}}{{{au_bls}}}\\selectfont\\noindent "
                ),
                span,
            ));
            seq.extend(au_toks);
            seq.extend(self.tokenize_tex_snippet("\\par}", span));
        }

        // 3. `72pt` indented `10pt / 13pt` Roman Addresses
        if addr_n > 0 {
            seq.extend(self.tokenize_tex_snippet(
                &format!(
                    "\\vspace{{4pt}}{{\\leftskip={ind_pt}\\rightskip=0pt plus 1fil\\parindent=0pt\\normalfont\\fontsize{{{ad_sz}}}{{{ad_bls}}}\\selectfont "
                ),
                span,
            ));
            for i in 0..addr_n {
                let ad_toks = self
                    .get_internal_toks(&format!("__ftx_iop_addr_toks_{i}"))
                    .unwrap_or_default();
                if !ad_toks.is_empty() {
                    seq.extend(self.tokenize_tex_snippet("\\noindent ", span));
                    seq.extend(ad_toks);
                    seq.extend(self.tokenize_tex_snippet("\\par ", span));
                }
            }
            seq.extend(self.tokenize_tex_snippet("}", span));
        }

        // 4. `72pt` indented `E-mail: \texttt{...}`
        if !eads.trim().is_empty() {
            seq.extend(self.tokenize_tex_snippet(
                &format!(
                    "\\vspace{{4pt}}{{\\leftskip={ind_pt}\\rightskip=0pt plus 1fil\\parindent=0pt\\normalfont\\fontsize{{{ad_sz}}}{{{ad_bls}}}\\selectfont\\noindent E-mail: {{\\ttfamily "
                ),
                span,
            ));
            seq.extend(self.url_str_to_roman_tokens(eads.trim(), span));
            seq.extend(self.tokenize_tex_snippet("}\\par}", span));
        }

        self.push_tokens(seq);
        None
    }

    fn emit_elsarticle_frontmatter(&mut self, span: SourceSpan) -> Option<StomachCommand> {
        if self
            .get_internal_str("__ftx_els_fm_done")
            .is_some_and(|v| v == "1")
        {
            return None;
        }
        self.set_internal_str("__ftx_els_fm_done", "1", span);
        self.set_internal_str("__ftx_maketitle_used", "1", span);

        let title_toks = self.get_internal_toks("__ftx_title_toks").unwrap_or_default();
        let au_n = self.get_sci_usize("__ftx_els_au_n");
        let addr_n = self.get_sci_usize("__ftx_els_addr_n");
        let cor_n = self.get_sci_usize("__ftx_els_cor_n");
        let fn_n = self.get_sci_usize("__ftx_els_fn_n");
        let ead_n = self.get_sci_usize("__ftx_els_ead_n");
        let raw_abs_toks = self
            .get_internal_toks("__ftx_els_abstract_toks")
            .unwrap_or_default();
        let abs_toks = self.trim_leading_ws_and_par(&raw_abs_toks);
        let raw_kw_toks = self
            .get_internal_toks("__ftx_els_keyword_toks")
            .unwrap_or_default();
        let kw_toks = self.trim_leading_ws_and_par(&raw_kw_toks);

        // Map address keys -> `'a'`, `'b'`, ...
        let mut addr_map: Vec<(String, String)> = Vec::with_capacity(addr_n);
        let mut any_addr_key = false;
        for i in 0..addr_n {
            let k = self
                .get_internal_str(&format!("__ftx_els_addr_key_{i}"))
                .unwrap_or_default();
            if !k.is_empty() {
                any_addr_key = true;
            }
            let lbl = Self::format_counter_style("alph", (i + 1) as i32);
            addr_map.push((k, lbl));
        }
        let show_addr_letters = addr_n > 1 || any_addr_key;

        // Map corref keys -> `'*'`, `'**'`, ...
        let mut cor_map: Vec<(String, String)> = Vec::with_capacity(cor_n);
        for i in 0..cor_n {
            let k = self
                .get_internal_str(&format!("__ftx_els_cor_key_{i}"))
                .unwrap_or_default();
            let stars = "\\ast".repeat(i + 1);
            cor_map.push((k, stars));
        }

        // Map fnref keys -> `'1'`, `'2'`, ...
        let mut fn_map: Vec<(String, String)> = Vec::with_capacity(fn_n);
        for i in 0..fn_n {
            let k = self
                .get_internal_str(&format!("__ftx_els_fn_key_{i}"))
                .unwrap_or_default();
            fn_map.push((k, (i + 1).to_string()));
        }

        let twocol = self.eqtb.count(CountReg::COLUMN_COUNT) >= 2;
        if twocol {
            self.open_group();
            let full_tw = self.eqtb.dimen(DimenReg::FULL_TEXTWIDTH);
            self.eqtb.set_dimen(DimenReg::HSIZE, full_tw, false);
            self.eqtb.set_dimen(DimenReg::LATEX_LINEWIDTH, full_tw, false);
        }

        let mut seq: Vec<Token> = Vec::new();

        // 1. Centered `14.4pt / 18pt` Roman Title
        if !title_toks.is_empty() {
            seq.extend(self.tokenize_tex_snippet(
                "\\vspace*{8pt}{\\centering\\normalfont\\fontsize{14.4pt}{18pt}\\selectfont\\noindent ",
                span,
            ));
            seq.extend(title_toks);
            seq.extend(self.tokenize_tex_snippet("\\par}", span));
        }

        // 2. Centered `10pt / 12pt` Roman Authors with mapped superscripts (`a,b,*`)
        if au_n > 0 {
            seq.extend(self.tokenize_tex_snippet(
                "\\vspace{14pt}{\\centering\\normalfont\\fontsize{10pt}{12pt}\\selectfont\\noindent ",
                span,
            ));
            for i in 0..au_n {
                if i > 0 {
                    seq.extend(Self::str_to_tokens(", ", span));
                }
                let au_toks = self
                    .get_internal_toks(&format!("__ftx_els_au_toks_{i}"))
                    .unwrap_or_default();
                seq.extend(au_toks);

                let mut sups: Vec<String> = Vec::new();
                if show_addr_letters {
                    let akeys = self
                        .get_internal_str(&format!("__ftx_els_au_akeys_{i}"))
                        .unwrap_or_default();
                    for ak in akeys.split(',') {
                        let akt = ak.trim();
                        if akt.is_empty() {
                            continue;
                        }
                        if let Some((_, lbl)) =
                            addr_map.iter().find(|(k, _)| k.eq_ignore_ascii_case(akt))
                        {
                            sups.push(format!("\\mathrm{{{lbl}}}"));
                        } else if let Ok(num) = akt.parse::<usize>() {
                            if num >= 1 && num <= addr_map.len() {
                                sups.push(format!("\\mathrm{{{}}}", addr_map[num - 1].1));
                            }
                        }
                    }
                }
                let cors = self
                    .get_internal_str(&format!("__ftx_els_au_cors_{i}"))
                    .unwrap_or_default();
                for ck in cors.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                    let star = cor_map
                        .iter()
                        .find(|(k, _)| k == ck)
                        .map(|(_, s)| s.clone())
                        .unwrap_or_else(|| String::from("\\ast"));
                    sups.push(star);
                }
                let fns = self
                    .get_internal_str(&format!("__ftx_els_au_fns_{i}"))
                    .unwrap_or_default();
                for fk in fns.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                    if let Some((_, num_s)) = fn_map.iter().find(|(k, _)| k == fk) {
                        sups.push(format!("\\mathrm{{{num_s}}}"));
                    }
                }
                if !sups.is_empty() {
                    let sup_tex = format!("$^{{{}}}$", sups.join(","));
                    seq.extend(self.tokenize_tex_snippet(&sup_tex, span));
                }
            }
            seq.extend(self.tokenize_tex_snippet("\\par}", span));
        }

        // 3. Centered `8pt / 9.5pt` Italic Addresses (`^a GSI...`)
        if addr_n > 0 {
            seq.extend(self.tokenize_tex_snippet(
                "\\vspace{8pt}{\\centering\\normalfont\\itshape\\fontsize{8pt}{9.5pt}\\selectfont ",
                span,
            ));
            for i in 0..addr_n {
                let ad_toks = self
                    .get_internal_toks(&format!("__ftx_els_addr_toks_{i}"))
                    .unwrap_or_default();
                if ad_toks.is_empty() {
                    continue;
                }
                seq.extend(self.tokenize_tex_snippet("\\noindent ", span));
                if show_addr_letters {
                    let lbl = &addr_map[i].1;
                    seq.extend(self.tokenize_tex_snippet(&format!("$^{{\\mathit{{{lbl}}}}}$"), span));
                }
                seq.extend(ad_toks);
                seq.extend(self.tokenize_tex_snippet("\\par ", span));
            }
            seq.extend(self.tokenize_tex_snippet("}", span));
        }

        // 4. Horizontal rule + `Abstract` + `Keywords:` + Horizontal rule (`elsarticle` `MaketitleBox`)
        if !abs_toks.is_empty() || !kw_toks.is_empty() {
            seq.extend(self.tokenize_tex_snippet(
                "\\vspace{16pt}\\hrule height 0.4pt\\vspace{8pt}",
                span,
            ));
            if !abs_toks.is_empty() {
                seq.extend(self.tokenize_tex_snippet(
                    "{\\normalfont\\fontsize{9pt}{11pt}\\selectfont\\parindent=10pt\\noindent\\textbf{Abstract}\\par\\vspace{4pt}\\noindent ",
                    span,
                ));
                seq.extend(abs_toks);
                seq.extend(self.tokenize_tex_snippet("\\par}", span));
            }
            if !kw_toks.is_empty() {
                seq.extend(self.tokenize_tex_snippet(
                    "\\vspace{8pt}{\\normalfont\\fontsize{9pt}{11pt}\\selectfont\\noindent\\textit{Keywords: }\\quad ",
                    span,
                ));
                seq.extend(kw_toks);
                seq.extend(self.tokenize_tex_snippet("\\par}", span));
            }
            seq.extend(self.tokenize_tex_snippet(
                "\\vspace{8pt}\\hrule height 0.4pt\\vspace{12pt}",
                span,
            ));
        } else {
            seq.extend(self.tokenize_tex_snippet("\\vspace{14pt}", span));
        }

        if twocol {
            let par_id = self.interner.intern("par");
            let end_id = self.interner.intern("__ferritex_endspanhdr");
            seq.push(Token::new(TokenKind::ControlSeq(par_id), span));
            seq.push(Token::new(TokenKind::ControlSeq(end_id), span));
        }

        // 5. Column-1 bottom footnotes (`*Corresponding author`, numbered `\fntext`, `Email address:`)
        for i in 0..cor_n {
            let c_toks = self
                .get_internal_toks(&format!("__ftx_els_cor_toks_{i}"))
                .unwrap_or_default();
            if !c_toks.is_empty() {
                let stars = "\\ast".repeat(i + 1);
                seq.extend(self.tokenize_tex_snippet(&format!("\\blfootnote{{$^{{{stars}}}$"), span));
                seq.extend(c_toks);
                seq.extend(self.tokenize_tex_snippet("}", span));
            }
        }
        for i in 0..fn_n {
            let f_toks = self
                .get_internal_toks(&format!("__ftx_els_fn_toks_{i}"))
                .unwrap_or_default();
            if !f_toks.is_empty() {
                let num = i + 1;
                seq.extend(
                    self.tokenize_tex_snippet(&format!("\\blfootnote{{$^{{\\mathrm{{{num}}}}}$"), span),
                );
                seq.extend(f_toks);
                seq.extend(self.tokenize_tex_snippet("}", span));
            }
        }
        for i in 0..ead_n {
            let val = self
                .get_internal_str(&format!("__ftx_els_ead_val_{i}"))
                .unwrap_or_default();
            if val.is_empty() {
                continue;
            }
            let is_url = self
                .get_internal_str(&format!("__ftx_els_ead_url_{i}"))
                .is_some_and(|v| v == "1");
            let au_name = self
                .get_internal_str(&format!("__ftx_els_ead_au_{i}"))
                .and_then(|idx_s| idx_s.parse::<usize>().ok())
                .and_then(|k| self.get_internal_str(&format!("__ftx_els_au_plain_{k}")))
                .unwrap_or_default();
            let prefix = if is_url { "URL:" } else { "Email address:" };
            seq.extend(self.tokenize_tex_snippet(
                &format!("\\blfootnote{{\\hspace*{{8pt}}\\textit{{{prefix}}} {{\\ttfamily "),
                span,
            ));
            seq.extend(self.url_str_to_roman_tokens(&val, span));
            if au_n > 1 && !au_name.is_empty() {
                seq.extend(self.tokenize_tex_snippet("} (", span));
                seq.extend(Self::str_to_other_tokens(&au_name, span));
                seq.extend(self.tokenize_tex_snippet(")}", span));
            } else {
                seq.extend(self.tokenize_tex_snippet("}}", span));
            }
        }

        self.push_tokens(seq);
        if twocol {
            Some(StomachCommand::SetColumns {
                columns: 2,
                spanning_header: true,
            })
        } else {
            None
        }
    }

    /// Intercept `\begin{env}` for science-journal environments (`tocentry`, `frontmatter`,
    /// `abstract`, `keyword`/`keywords`, `suppinfo`, `acknowledgement`, `@twocolumnfalse`).
    pub(in crate::vm) fn try_begin_science_env(
        &mut self,
        env: &str,
        span: SourceSpan,
    ) -> Option<Option<StomachCommand>> {
        if env == "tocentry" {
            let toks = self.read_balanced_env_tokens("tocentry");
            if self.is_achemso_class() {
                self.set_internal_toks("__ftx_acs_tocentry_toks", toks);
            }
            return Some(None);
        }
        if env == "@twocolumnfalse" {
            self.open_group();
            self.eqtb.set_count(CountReg::COLUMN_COUNT, 1, false);
            let if_twocol = self.interner.intern("if@twocolumn");
            self.eqtb
                .set_cs(if_twocol, CsBinding::Primitive(PrimId::IfFalse as u16), false);
            self.env_stack.push(String::from("@twocolumnfalse"));
            return Some(None);
        }

        let sci = self.active_sci_cls();
        match (sci.as_str(), env) {
            ("elsarticle", "frontmatter") => {
                self.open_group();
                self.env_stack.push(String::from("frontmatter"));
                return Some(None);
            }
            ("elsarticle", "abstract")
                if self.env_stack.iter().any(|e| e == "frontmatter") =>
            {
                let toks = self.read_balanced_env_tokens("abstract");
                self.set_internal_toks("__ftx_els_abstract_toks", toks);
                return Some(None);
            }
            ("elsarticle", "keyword" | "keywords")
                if self.env_stack.iter().any(|e| e == "frontmatter") =>
            {
                let toks = self.read_balanced_env_tokens(env);
                self.set_internal_toks("__ftx_els_keyword_toks", toks);
                return Some(None);
            }
            ("mn2e", "abstract") => {
                self.open_group();
                self.env_stack.push(String::from("abstract"));
                let snip = "{\\leftskip=132pt\\rightskip=0pt\\parindent=0pt\\normalfont\\bfseries\\fontsize{9pt}{11pt}\\selectfont\\noindent ABSTRACT\\par}\\leftskip=132pt\\rightskip=0pt\\parindent=18pt\\normalfont\\fontsize{10pt}{11pt}\\selectfont\\noindent\\ignorespaces ";
                self.push_scantokens_str(snip, span);
                return Some(None);
            }
            ("mn2e", "keywords") => {
                self.open_group();
                self.env_stack.push(String::from("keywords"));
                let snip = "\\par\\vspace{8pt}\\leftskip=132pt\\rightskip=0pt\\parindent=0pt\\normalfont\\fontsize{10pt}{11pt}\\selectfont\\noindent\\textbf{Key words: }\\ignorespaces ";
                self.push_scantokens_str(snip, span);
                return Some(None);
            }
            ("iopart", "abstract") => {
                if self.is_before_begin_document() {
                    self.defer_preamble_abstract(span);
                    return Some(None);
                }
                if self
                    .get_internal_str("__ftx_iop_fm_done")
                    .is_none_or(|v| v != "1")
                {
                    let mut reopen = self.tokenize_tex_snippet("\\begin{abstract}", span);
                    self.push_tokens(reopen.drain(..).collect());
                    return Some(self.emit_iopart_frontmatter(span));
                }
                let is_12pt = self.eqtb.count(CountReg::CLASS_PT) >= 12;
                let (ind_pt, sz, bls) = if is_12pt {
                    ("72pt", "10pt", "13pt")
                } else {
                    ("60pt", "8pt", "9.5pt")
                };
                self.open_group();
                self.env_stack.push(String::from("abstract"));
                let snip = format!(
                    "\\par\\vspace{{14pt}}\\leftskip={ind_pt}\\rightskip=0pt\\parindent=15pt\\normalfont\\fontsize{{{sz}}}{{{bls}}}\\selectfont\\noindent\\textbf{{Abstract.}}\\quad\\ignorespaces "
                );
                self.push_scantokens_str(&snip, span);
                return Some(None);
            }
            ("achemso", "suppinfo") => {
                self.open_group();
                self.env_stack.push(String::from("suppinfo"));
                let (safe_offset, line) = self.current_safe_main_cursor();
                return Some(Some(StomachCommand::SectionHeading {
                    level: 1,
                    number: None,
                    title: String::from("Supporting Information Available"),
                    rich_title: Vec::new(),
                    span,
                    safe_offset,
                    line,
                }));
            }
            ("achemso", "acknowledgement" | "acknowledgment") => {
                self.open_group();
                self.env_stack.push(env.to_string());
                let (safe_offset, line) = self.current_safe_main_cursor();
                return Some(Some(StomachCommand::SectionHeading {
                    level: 1,
                    number: None,
                    title: String::from("Acknowledgement"),
                    rich_title: Vec::new(),
                    span,
                    safe_offset,
                    line,
                }));
            }
            _ => {}
        }
        None
    }

    /// Intercept `\end{env}` for science-journal environments.
    pub(in crate::vm) fn try_end_science_env(
        &mut self,
        env: &str,
        span: SourceSpan,
    ) -> Option<Option<StomachCommand>> {
        if env == "@twocolumnfalse" {
            let par_id = self.interner.intern("par");
            let eg = self.interner.intern("__ferritex_endgroup");
            self.push_tokens(vec![
                Token::new(TokenKind::ControlSeq(par_id), span),
                Token::new(TokenKind::ControlSeq(eg), span),
            ]);
            return Some(None);
        }

        let sci = self.active_sci_cls();
        match (sci.as_str(), env) {
            ("elsarticle", "frontmatter") => {
                self.close_group();
                return Some(self.emit_elsarticle_frontmatter(span));
            }
            ("mn2e", "abstract") => {
                let par_id = self.interner.intern("par");
                let eg = self.interner.intern("__ferritex_endgroup");
                self.push_tokens(vec![
                    Token::new(TokenKind::ControlSeq(par_id), span),
                    Token::new(TokenKind::ControlSeq(eg), span),
                ]);
                return Some(None);
            }
            ("mn2e", "keywords") => {
                let close_span = self
                    .get_internal_str("__ftx_mn_span_open")
                    .is_some_and(|v| v == "1");
                if close_span {
                    self.set_internal_str("__ftx_mn_span_open", "0", span);
                }
                let par_id = self.interner.intern("par");
                let eg = self.interner.intern("__ferritex_endgroup");
                let mut seq = vec![
                    Token::new(TokenKind::ControlSeq(par_id), span),
                    Token::new(TokenKind::ControlSeq(eg), span),
                ];
                if close_span {
                    seq.extend(self.tokenize_tex_snippet("\\vspace{37pt}", span));
                    let end_id = self.interner.intern("__ferritex_endspanhdr");
                    seq.push(Token::new(TokenKind::ControlSeq(end_id), span));
                } else {
                    seq.extend(self.tokenize_tex_snippet("\\vspace{37pt}", span));
                }
                self.push_tokens(seq);
                return Some(None);
            }
            ("iopart", "abstract") => {
                let par_id = self.interner.intern("par");
                let eg = self.interner.intern("__ferritex_endgroup");
                let mut seq = vec![
                    Token::new(TokenKind::ControlSeq(par_id), span),
                    Token::new(TokenKind::ControlSeq(eg), span),
                ];
                seq.extend(self.tokenize_tex_snippet("\\vspace{18pt}", span));
                self.push_tokens(seq);
                return Some(None);
            }
            ("achemso", "abstract") => {
                // Append `\abbreviations` / `\keywords` after `abstract` if enabled in `achemso`.
                let eg = self.interner.intern("__ferritex_endgroup");
                let mut seq = vec![Token::new(TokenKind::ControlSeq(eg), span)];
                if self
                    .get_internal_str("__ftx_acs_show_abbrevs")
                    .is_some_and(|v| v == "1")
                {
                    let ab = self
                        .get_internal_toks("__ftx_acs_abbrevs_toks")
                        .unwrap_or_default();
                    if !ab.is_empty() {
                        seq.extend(
                            self.tokenize_tex_snippet("\\subsection*{Abbreviations}\\noindent ", span),
                        );
                        seq.extend(ab);
                        seq.extend(self.tokenize_tex_snippet("\\par ", span));
                    }
                }
                if self
                    .get_internal_str("__ftx_acs_show_keywords")
                    .is_some_and(|v| v == "1")
                {
                    let kw = self
                        .get_internal_toks("__ftx_acs_keywords_toks")
                        .unwrap_or_default();
                    if !kw.is_empty() {
                        seq.extend(self.tokenize_tex_snippet("\\subsection*{Keywords}\\noindent ", span));
                        seq.extend(kw);
                        seq.extend(self.tokenize_tex_snippet("\\par ", span));
                    }
                }
                self.push_tokens(seq);
                return Some(Some(StomachCommand::EndAbstract { span }));
            }
            _ => {}
        }
        None
    }

    /// Wrapper around `prim_section` in `dispatch.rs` that:
    /// 1) Auto-flushes `iopart` frontmatter if `\section` arrives without a preceding `abstract`.
    /// 2) Closes `mn2e`'s Page-1 spanning header if `\section` arrives without `keywords`.
    /// 3) Honors `CountReg::LATEX_SECNUMDEPTH` (e.g., `achemso` `journal=jacsat` `secnumdepth=0`).
    pub(in crate::vm) fn dispatch_section_with_journal_hooks(
        &mut self,
        prim: PrimId,
        cs_id: CsId,
        span: SourceSpan,
    ) -> Option<StomachCommand> {
        let sci = self.active_sci_cls();
        if sci == "iopart"
            && self
                .get_internal_str("__ftx_iop_fm_done")
                .is_none_or(|v| v != "1")
        {
            let replay = Token::new(TokenKind::ControlSeq(cs_id), span);
            self.push_tokens(vec![replay]);
            let cmd = self.emit_iopart_frontmatter(span);
            self.push_scantokens_str("\\vspace{18pt}", span);
            return cmd;
        }
        if sci == "mn2e"
            && self
                .get_internal_str("__ftx_mn_span_open")
                .is_some_and(|v| v == "1")
        {
            self.set_internal_str("__ftx_mn_span_open", "0", span);
            let par_id = self.interner.intern("par");
            let end_id = self.interner.intern("__ferritex_endspanhdr");
            let replay = Token::new(TokenKind::ControlSeq(cs_id), span);
            let mut seq = vec![Token::new(TokenKind::ControlSeq(par_id), span)];
            seq.extend(self.tokenize_tex_snippet("\\vspace{16pt}", span));
            seq.push(Token::new(TokenKind::ControlSeq(end_id), span));
            seq.push(replay);
            self.push_tokens(seq);
            return None;
        }

        let mut cmd = self.prim_section(prim, span);
        if let Some(StomachCommand::SectionHeading {
            level,
            ref mut number,
            ..
        }) = cmd
        {
            let secnumdepth = self.eqtb.count(CountReg::LATEX_SECNUMDEPTH);
            if (level as i32) > secnumdepth {
                *number = None;
            }
        }
        cmd
    }
}
