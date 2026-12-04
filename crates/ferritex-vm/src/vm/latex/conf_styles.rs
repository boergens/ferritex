//! First-class native conference `.sty` style profiles:
//! - NeurIPS / NIPS (`neurips_2018`..`neurips_2025`, `nips_2016`..`nips_2018`, `nips10submit_e`..`nips15submit_e`, `corl*`)
//! - `kourgeorge` `arxiv.sty` (`arxiv`)
//! - ISCA `INTERSPEECH*` (`INTERSPEECH2018`, `INTERSPEECH2019`, `INTERSPEECH2020`, `interspeech*`)
//! - IEEE Signal Processing Society `spconf` family (`spconf`, `locata`, `icassp*`, `icip*`, `waspaa*`, `odyssey*`, `dcase*`, `slt*`, `asru*`, `iwaenc*`)
//! - ACL / EMNLP / NAACL / EACL / CoNLL / TACL / COLING (`acl*`, `emnlp*`, `naacl*`, `eacl*`, `conll*`, `tacl*`, `ijcnlp*`, `aacl*`, `coling*`)
//! - ICML (`icml*`)
//!
//! All dimensions, font sizes, skips, and front-matter layouts were measured directly against
//! TeX Live's `pdflatex` on the official `.sty` files. Uses `cls_kind` values `20..=25` in
//! `LAYOUT_CLASS_REG` (`4238`) so all state is automatically snapshotted across checkpoints.

use crate::vm::*;
use super::classes::{
    split_top_level_commas, PaperKind, LAYOUT_CLASS_REG, LAYOUT_FLAG_CUSTOM_GEOM,
    LAYOUT_FLAG_EXPLICIT_DATE, LAYOUT_FLAG_LATEX_DOC, LAYOUT_FLAG_TIMES_FONT,
};

pub const CONF_CLS_NEURIPS: u8 = 20;
pub const CONF_CLS_ARXIV_STY: u8 = 21;
pub const CONF_CLS_INTERSPEECH: u8 = 22;
pub const CONF_CLS_SPCONF: u8 = 23;
pub const CONF_CLS_ACL: u8 = 24;
pub const CONF_CLS_ICML: u8 = 25;

/// Set on `LAYOUT_CLASS_REG` when `[preprint]` is active on NeurIPS/CoRL (`Preprint. Under review.`).
pub const CONF_FLAG_PREPRINT: i32 = 1 << 20;
/// Set on `LAYOUT_CLASS_REG` when `locata.sty` running workshop header is active.
pub const CONF_FLAG_LOCATA_HDR: i32 = 1 << 21;

struct ConfPageBox {
    paper: Option<PaperKind>,
    tw: Scaled,
    th: Scaled,
    cs: Scaled,
    osm: Scaled,
    esm: Scaled,
    tm: Scaled,
    hh: Scaled,
    hs: Scaled,
    fs: Scaled,
    pi: Scaled,
    bls: Scaled,
    ts: Scaled,
    ps: Scaled,
    twocol: bool,
    flush_bottom: bool,
}

/// Convert `TitleInline` runs to small-caps (`1000` permille for existing uppercase/digits,
/// `800` permille uppercase for lowercase letters, preserving math and explicit spacing).
pub fn to_small_caps_inlines(inlines: &[TitleInline]) -> Vec<TitleInline> {
    let mut out: Vec<TitleInline> = Vec::with_capacity(inlines.len() * 2);
    for item in inlines {
        match item {
            TitleInline::Text {
                text,
                style,
                scale_permille,
                color_rgba,
            } => {
                for ch in text.chars() {
                    let (out_chars, sc) = if ch.is_lowercase() {
                        let scaled = (((*scale_permille as u32) * 800 + 500) / 1000).clamp(250, 4000) as u16;
                        (ch.to_uppercase().collect::<String>(), scaled)
                    } else {
                        (ch.to_string(), *scale_permille)
                    };
                    if let Some(TitleInline::Text {
                        text: prev_txt,
                        style: prev_st,
                        scale_permille: prev_sc,
                        color_rgba: prev_col,
                    }) = out.last_mut()
                    {
                        if *prev_st == *style && *prev_sc == sc && *prev_col == *color_rgba {
                            prev_txt.push_str(&out_chars);
                            continue;
                        }
                    }
                    out.push(TitleInline::Text {
                        text: out_chars,
                        style: *style,
                        scale_permille: sc,
                        color_rgba: *color_rgba,
                    });
                }
            }
            other => out.push(other.clone()),
        }
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DetectedLocalConfSty {
    Neurips,
    NipsLegacy,
    ArxivSty,
    Interspeech,
    Spconf { colsep_8mm: bool, th_226mm: bool, locata: bool },
    Acl,
}

fn sniff_local_conf_sty(bytes: &[u8]) -> Option<DetectedLocalConfSty> {
    let text = String::from_utf8_lossy(bytes);
    if text.contains("\\def\\twoauthors") || text.contains("Modified from spconf.sty") {
        let colsep_8mm = text.contains("\\columnsep 8truemm") || text.contains("\\columnsep 8mm");
        let th_226mm = text.contains("\\textheight 226truemm") || text.contains("\\textheight 226mm");
        let locata = text.contains("LOCATA Challenge Workshop");
        return Some(DetectedLocalConfSty::Spconf {
            colsep_8mm,
            th_226mm,
            locata,
        });
    }
    if text.contains("Official Interspeech") || text.contains("Style file for INTERSPEECH") {
        return Some(DetectedLocalConfSty::Interspeech);
    }
    if text.contains("\\@neuripsordinal") || text.contains("\\if@neuripsfinal") {
        return Some(DetectedLocalConfSty::Neurips);
    }
    if text.contains("\\ifnipsfinal") && text.contains("\\toptitlebar") {
        return Some(DetectedLocalConfSty::NipsLegacy);
    }
    if text.contains("\\@toptitlebar")
        && text.contains("height 2\\p@")
        && text.contains("\\def\\keywords#1")
    {
        return Some(DetectedLocalConfSty::ArxivSty);
    }
    if text.contains("\\ifaclfinal") && text.contains("\\newlength\\titlebox") {
        return Some(DetectedLocalConfSty::Acl);
    }
    None
}

impl<'a> TexVm<'a> {
    #[inline]
    pub(in crate::vm) fn conf_cls_kind(&self) -> u8 {
        (self.eqtb.count(LAYOUT_CLASS_REG) & 0xFF) as u8
    }

    pub(in crate::vm) fn conf_style_title_author_pt(cls_kind: i32, class_pt: i32) -> Option<(f64, f64)> {
        match cls_kind as u8 {
            CONF_CLS_NEURIPS | CONF_CLS_ARXIV_STY => Some((17.28, 10.0)),
            CONF_CLS_INTERSPEECH => Some((14.4, 12.0)),
            CONF_CLS_SPCONF => Some((12.0, 12.0)),
            CONF_CLS_ACL => Some((14.4, 12.0)),
            CONF_CLS_ICML => Some((14.4, 10.0)),
            _ => {
                let _ = class_pt;
                None
            }
        }
    }

    fn write_conf_page_box(&mut self, b: &ConfPageBox, cls_kind: u8, extra_flags: i32) {
        let pt = Scaled::from_pt_f64;
        if let Some(pk) = b.paper {
            let (pw, ph) = pk.dimensions_pt();
            self.eqtb.set_dimen(DimenReg::PDF_PAGE_WIDTH, pt(pw), true);
            self.eqtb.set_dimen(DimenReg::PDF_PAGE_HEIGHT, pt(ph), true);
        }
        let origin = pt(72.27);
        let hoff = (origin + b.osm).max(Scaled::from_pt_int(8));
        let voff = (origin + b.tm + b.hh + b.hs).max(Scaled::from_pt_int(8));
        let col_w = if b.twocol {
            Scaled::from_sp(((b.tw - b.cs).sp()).max(1) / 2)
        } else {
            b.tw
        };

        self.eqtb
            .set_count(CountReg::COLUMN_COUNT, if b.twocol { 2 } else { 1 }, true);
        self.eqtb
            .set_count(CountReg::FLUSH_BOTTOM, i32::from(b.flush_bottom), true);
        self.eqtb.set_count(CountReg::STANDARD_CLASS, 0, true);
        self.eqtb.set_dimen(DimenReg::FULL_TEXTWIDTH, b.tw, true);
        self.eqtb.set_dimen(DimenReg::COLUMN_SEP, b.cs, true);
        self.eqtb.set_dimen(DimenReg::HSIZE, col_w, true);
        self.eqtb.set_dimen(DimenReg::COLUMNWIDTH, col_w, true);
        self.eqtb.set_dimen(DimenReg::LATEX_LINEWIDTH, col_w, true);
        self.eqtb
            .set_skip(SkipReg::LATEX_HEADWIDTH, GlueSpec::fixed(b.tw), true);
        self.eqtb.set_dimen(DimenReg::LATEX_FBWIDTH, b.tw, true);
        self.eqtb.set_dimen(DimenReg::VSIZE, b.th, true);
        self.eqtb.set_dimen(DimenReg::LATEX_ODDSIDEMARGIN, b.osm, true);
        self.eqtb.set_dimen(DimenReg::LATEX_EVENSIDEMARGIN, b.esm, true);
        self.eqtb.set_dimen(DimenReg::LATEX_TOPMARGIN, b.tm, true);
        self.eqtb.set_dimen(DimenReg::LATEX_HEADHEIGHT, b.hh, true);
        self.eqtb.set_dimen(DimenReg::LATEX_HEADSEP, b.hs, true);
        self.eqtb.set_dimen(DimenReg::LATEX_FOOTSKIP, b.fs, true);
        self.eqtb.set_dimen(DimenReg::HOFFSET, hoff, true);
        self.eqtb.set_dimen(DimenReg::VOFFSET, voff, true);
        self.eqtb.set_dimen(DimenReg::PARINDENT, b.pi, true);
        self.eqtb
            .set_skip(SkipReg::BASELINESKIP, GlueSpec::fixed(b.bls), true);
        self.eqtb
            .set_skip(SkipReg::LATEX_NORMALBASELINESKIP, GlueSpec::fixed(b.bls), true);
        let mut ts = self.eqtb.skip(SkipReg::TOPSKIP);
        ts.width = b.ts;
        self.eqtb.set_skip(SkipReg::TOPSKIP, ts, true);
        let parskip_spec = if b.ps.sp() > 0 {
            GlueSpec::fixed(b.ps)
        } else {
            GlueSpec::new(Scaled::ZERO, Scaled::ONE_PT, Scaled::ZERO)
        };
        self.eqtb.set_skip(SkipReg::PARSKIP, parskip_spec, true);

        let if_twocol = self.interner.intern("if@twocolumn");
        let prim = if b.twocol { PrimId::IfTrue } else { PrimId::IfFalse };
        self.eqtb
            .set_cs(if_twocol, CsBinding::Primitive(prim as u16), true);

        self.fonts.activate_times_virtual_fonts(self.vfs);
        let prev_explicit_date = self.eqtb.count(LAYOUT_CLASS_REG) & LAYOUT_FLAG_EXPLICIT_DATE;
        let flags = prev_explicit_date
            | i32::from(cls_kind)
            | LAYOUT_FLAG_LATEX_DOC
            | LAYOUT_FLAG_CUSTOM_GEOM
            | LAYOUT_FLAG_TIMES_FONT
            | extra_flags;
        let prev_ps = self.eqtb.count(CountReg::CAPTION_PAGESTYLE_FLAGS);
        let cleared_ps = prev_ps & !(CountReg::PS_FLAG_P1_EMPTY | CountReg::ARXIV_HDR_FLAG_RHEAD);
        self.eqtb
            .set_count(CountReg::CAPTION_PAGESTYLE_FLAGS, cleared_ps, true);
        self.eqtb.set_count(LAYOUT_CLASS_REG, flags, true);
    }

    pub(in crate::vm) fn set_arxiv_running_header_from_tex(
        &mut self,
        raw_tex: &str,
        is_rhead: bool,
        span: SourceSpan,
    ) {
        let today = self.job_date.latex_today();
        let mut s = raw_tex
            .replace("\\today", &today)
            .replace("\\scshape", " ")
            .replace("\\sc", " ")
            .replace("\\textsc", " ")
            .replace("\\normalfont", " ")
            .replace("\\footnotesize", " ")
            .replace("\\small", " ")
            .replace("---", "\u{2014}")
            .replace("--", "\u{2013}")
            .replace('~', " ");
        s.retain(|c| c != '{' && c != '}');
        let clean = s.split_whitespace().collect::<Vec<_>>().join(" ");
        let mut flags = self.eqtb.count(CountReg::CAPTION_PAGESTYLE_FLAGS);
        if is_rhead {
            flags |= CountReg::ARXIV_HDR_FLAG_RHEAD;
        } else {
            flags &= !CountReg::ARXIV_HDR_FLAG_RHEAD;
        }
        self.eqtb
            .set_count(CountReg::CAPTION_PAGESTYLE_FLAGS, flags, true);
        if clean.is_empty() {
            self.eqtb.set_toks(ToksReg::ARXIV_RUNNING_HEADER, None, true);
        } else {
            let toks = Self::str_to_other_tokens(&clean, span);
            self.eqtb.set_toks(
                ToksReg::ARXIV_RUNNING_HEADER,
                Some(std::sync::Arc::new(toks)),
                true,
            );
        }
    }

    fn sniff_arxiv_sty_header(bytes: &[u8]) -> Option<(String, bool)> {
        let text = String::from_utf8_lossy(bytes);
        for line in text.lines() {
            let code = line.split('%').next().unwrap_or("").trim();
            for (cmd, is_rhead) in [("\\rhead{", true), ("\\chead{", false)] {
                if let Some(rest) = code.strip_prefix(cmd) {
                    let mut depth = 1i32;
                    let mut out = String::new();
                    for ch in rest.chars() {
                        if ch == '{' {
                            depth += 1;
                            out.push(ch);
                        } else if ch == '}' {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                            out.push(ch);
                        } else {
                            out.push(ch);
                        }
                    }
                    let trimmed = out.trim();
                    if !trimmed.is_empty()
                        && !trimmed.contains("\\@shorttitle")
                        && !trimmed.contains("\\shorttitle")
                    {
                        return Some((trimmed.to_string(), is_rhead));
                    }
                }
            }
        }
        None
    }

    fn apply_compact_conf_list_and_caption_skips(&mut self, leftmargin_pt: f64) {
        let pt = Scaled::from_pt_f64;
        let g = |w: f64, st: f64, sh: f64| GlueSpec::new(pt(w), pt(st), pt(sh));
        self.eqtb
            .set_dimen(DimenReg::LATEX_LEFTMARGIN, pt(leftmargin_pt), true);
        self.eqtb
            .set_dimen(DimenReg::LATEX_LEFTMARGINI, pt(leftmargin_pt), true);
        self.eqtb
            .set_skip(SkipReg::LATEX_TOPSEP, g(4.0, 1.0, 2.0), true);
        self.eqtb
            .set_skip(SkipReg::LATEX_PARTOPSEP, g(1.0, 0.5, 0.5), true);
        self.eqtb
            .set_skip(SkipReg::LATEX_ITEMSEP, g(2.0, 1.0, 0.5), true);
        self.eqtb
            .set_skip(SkipReg::LATEX_PARSEP, g(2.0, 1.0, 0.5), true);
        self.eqtb
            .set_skip(SkipReg::LATEX_ABOVECAPTIONSKIP, GlueSpec::fixed(pt(7.0)), true);
        self.eqtb
            .set_skip(SkipReg::LATEX_BELOWCAPTIONSKIP, GlueSpec::ZERO, true);
        // `neurips_2020.sty` / `arxiv.sty` `\normalsize`: compact display math skips (`7pt +2pt -5pt`).
        self.eqtb
            .set_skip(SkipReg::ABOVE_DISPLAY_SKIP, g(7.0, 2.0, 5.0), true);
        self.eqtb
            .set_skip(SkipReg::BELOW_DISPLAY_SKIP, g(7.0, 2.0, 5.0), true);
        self.eqtb
            .set_skip(SkipReg::ABOVE_DISPLAY_SHORT_SKIP, g(0.0, 3.0, 0.0), true);
        self.eqtb
            .set_skip(SkipReg::BELOW_DISPLAY_SHORT_SKIP, g(4.0, 3.0, 3.0), true);
    }

    pub(in crate::vm) fn bind_conf_zero_arg_macro(
        &mut self,
        name: &str,
        body: Vec<Token>,
        global: bool,
    ) {
        let id = self.interner.intern(name);
        let mid = self.macros.alloc(MacroDef {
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
        self.eqtb.set_cs(id, CsBinding::Macro(mid), global);
    }

    fn install_and_author_grid_macros(&mut self, span: SourceSpan) {
        // `\And`: side-by-side author column on the same row (`\u{1F}` via `__ferritex_and_col`).
        // `\AND`: forced new centered row of author columns (`\u{1C}` directly as a char token).
        let and_col_cs = self.interner.intern("__ferritex_and_col");
        let ig_cs = self.interner.intern("ignorespaces");
        self.bind_conf_zero_arg_macro(
            "And",
            vec![
                Token::new(TokenKind::ControlSeq(and_col_cs), span),
                Token::new(TokenKind::ControlSeq(ig_cs), span),
            ],
            true,
        );
        self.bind_conf_zero_arg_macro(
            "AND",
            vec![
                Token::new(
                    TokenKind::Char {
                        ch: '\u{1C}',
                        cat: CatCode::Other,
                    },
                    span,
                ),
                Token::new(TokenKind::ControlSeq(ig_cs), span),
            ],
            true,
        );
    }

    fn install_runin_paragraph_macros(&mut self, span: SourceSpan) {
        // In NeurIPS, NIPS, `arxiv.sty`, ACL, and ICML, `\paragraph` is `\@startsection` with
        // negative afterskip `{-1em}` (run-in bold heading that absorbs any immediately following
        // blank-line `\par` token so `\paragraph{Notations}\n\nWe let...` stays on one line!).
        let eat_id = self.interner.intern("@ftxconfeatpar");
        let eat_body = self.tokenize_tex_snippet("\\@ftxconfskippar", span);
        let eat_mid = self.macros.alloc(MacroDef {
            name: eat_id,
            param_count: 1,
            prefix_tokens: Vec::new(),
            param_delimiters: vec![Vec::new()],
            optional_default: None,
            long: true,
            outer: false,
            protected: false,
            body: eat_body,
        });
        self.eqtb.set_cs(eat_id, CsBinding::Macro(eat_mid), true);

        let skip_body =
            self.tokenize_tex_snippet("\\@ifnextchar{\\par}{\\@ftxconfeatpar}{}", span);
        self.bind_conf_zero_arg_macro("@ftxconfskippar", skip_body, true);

        let opt_id = self.interner.intern("@ftxconfpara");
        let opt_body = self.tokenize_tex_snippet(
            "\\par\\vspace{1.2ex plus 0.4ex minus 0.2ex}\\noindent{\\normalsize\\bfseries #2}\\hskip 1em\\relax\\@ftxconfskippar",
            span,
        );
        let opt_mid = self.macros.alloc(MacroDef {
            name: opt_id,
            param_count: 2,
            prefix_tokens: Vec::new(),
            param_delimiters: vec![Vec::new(); 2],
            optional_default: Some(Vec::new()),
            long: true,
            outer: false,
            protected: false,
            body: opt_body,
        });
        self.eqtb.set_cs(opt_id, CsBinding::Macro(opt_mid), true);

        let para_body = self.tokenize_tex_snippet("\\@ifstar{\\@ftxconfpara}{\\@ftxconfpara}", span);
        self.bind_conf_zero_arg_macro("paragraph", para_body, true);
    }

    /// Detect and configure conference `.sty` packages before generic `apply_package_geometry`.
    pub(in crate::vm) fn try_apply_conf_style_package(
        &mut self,
        pkg_raw: &str,
        pkg_lower: &str,
        combined_opts_str: &str,
        switched_twocol: &mut bool,
        span: SourceSpan,
    ) -> bool {
        let has_opt = |needle: &str| {
            split_top_level_commas(combined_opts_str)
                .into_iter()
                .any(|tok| tok.trim().eq_ignore_ascii_case(needle))
        };
        let pt = Scaled::from_pt_f64;

        // 1. NeurIPS / NIPS / CoRL (`neurips_2018`..`2025`, `nips_2016`..`2018`, `nips10submit_e`..`nips15submit_e`)
        let is_nips_legacy = pkg_lower.starts_with("nips1");
        let is_neurips_named = pkg_lower == "nips"
            || pkg_lower.starts_with("nips_")
            || is_nips_legacy
            || pkg_lower.starts_with("neurips")
            || pkg_lower.starts_with("corl");

        // 2. `arxiv.sty` (`kourgeorge/arxiv-style`)
        let is_arxiv_named = pkg_lower == "arxiv";

        // 3. ISCA `INTERSPEECH*`
        let is_interspeech_named = pkg_lower.starts_with("interspeech");

        // 4. IEEE SPS `spconf` / `locata` / `ICASSP` / `WASPAA` / `Odyssey` / `DCASE` / `SLT` / `ASRU`
        let is_spconf_named = pkg_lower == "spconf"
            || pkg_lower == "locata"
            || pkg_lower.starts_with("icassp")
            || pkg_lower.starts_with("icip")
            || pkg_lower.starts_with("waspaa")
            || pkg_lower.starts_with("odyssey")
            || pkg_lower.starts_with("dcase")
            || pkg_lower.starts_with("slt")
            || pkg_lower.starts_with("asru")
            || pkg_lower.starts_with("iwaenc");

        // 5. ACL / EMNLP / NAACL / EACL / CoNLL / TACL / COLING
        let is_acl_named = pkg_lower.starts_with("acl")
            || pkg_lower.starts_with("emnlp")
            || pkg_lower.starts_with("naacl")
            || pkg_lower.starts_with("eacl")
            || pkg_lower.starts_with("conll")
            || pkg_lower.starts_with("tacl")
            || pkg_lower.starts_with("ijcnlp")
            || pkg_lower.starts_with("aacl")
            || pkg_lower.starts_with("coling");

        // 6. ICML (`icml*`)
        let is_icml_named = pkg_lower.starts_with("icml");

        // Fallback sniff of local `<pkg>.sty` bytes for custom workshop clones (e.g. `myworkshop.sty` cloned from `spconf.sty`).
        let sniffed = if !is_neurips_named
            && !is_arxiv_named
            && !is_interspeech_named
            && !is_spconf_named
            && !is_acl_named
            && !is_icml_named
        {
            let fname = format!("{}.sty", pkg_raw.trim().trim_end_matches(".sty"));
            self.lookup_local_only_bytes(&fname)
                .and_then(|(_, b)| sniff_local_conf_sty(&b))
        } else {
            None
        };

        if is_neurips_named
            || matches!(
                sniffed,
                Some(DetectedLocalConfSty::Neurips | DetectedLocalConfSty::NipsLegacy)
            )
        {
            let legacy = is_nips_legacy || matches!(sniffed, Some(DetectedLocalConfSty::NipsLegacy));
            let (tm, hs, bls, ps) = if legacy {
                (pt(-45.16875), pt(43.06749), pt(11.0), pt(6.0))
            } else {
                (pt(-37.0), pt(25.0), pt(10.95), pt(5.5))
            };
            let extra = if !legacy && has_opt("preprint") {
                CONF_FLAG_PREPRINT
            } else {
                0
            };
            self.base_font_pt = 10.0;
            self.eqtb.set_count(CountReg::CLASS_PT, 10, true);
            self.write_conf_page_box(
                &ConfPageBox {
                    paper: Some(PaperKind::Letter),
                    tw: pt(397.48499),
                    th: pt(650.43),
                    cs: pt(10.0),
                    osm: pt(36.13501),
                    esm: pt(36.13501),
                    tm,
                    hh: pt(12.0),
                    hs,
                    fs: pt(30.0),
                    pi: Scaled::ZERO,
                    bls,
                    ts: pt(10.0),
                    ps,
                    twocol: false,
                    flush_bottom: true,
                },
                CONF_CLS_NEURIPS,
                extra,
            );
            self.apply_compact_conf_list_and_caption_skips(36.0);
            if !legacy {
                let f = self.eqtb.count(CountReg::CAPTION_PAGESTYLE_FLAGS) | CountReg::PS_FLAG_P1_EMPTY;
                self.eqtb.set_count(CountReg::CAPTION_PAGESTYLE_FLAGS, f, true);
            }
            self.record_class_normal_metrics(pt(10.0), bls, span);
            self.apply_nfss_size_and_bls(pt(10.0), bls, true);
            self.install_and_author_grid_macros(span);
            self.install_runin_paragraph_macros(span);
            return true;
        }

        if is_arxiv_named || matches!(sniffed, Some(DetectedLocalConfSty::ArxivSty)) {
            let bls = pt(10.95);
            self.base_font_pt = 10.0;
            self.eqtb.set_count(CountReg::CLASS_PT, 10, true);
            // `arxiv.sty` renders `\center{\today}` in `\@maketitle` even without explicit `\date{...}`.
            self.write_conf_page_box(
                &ConfPageBox {
                    paper: Some(PaperKind::Letter),
                    tw: pt(469.75499),
                    th: pt(650.43),
                    cs: pt(10.0),
                    osm: Scaled::ZERO,
                    esm: Scaled::ZERO,
                    tm: pt(-39.0),
                    hh: pt(14.0),
                    hs: pt(25.0),
                    fs: pt(30.0),
                    pi: Scaled::ZERO,
                    bls,
                    ts: pt(10.0),
                    ps: pt(5.5),
                    twocol: false,
                    flush_bottom: true,
                },
                CONF_CLS_ARXIV_STY,
                LAYOUT_FLAG_EXPLICIT_DATE,
            );
            self.apply_compact_conf_list_and_caption_skips(36.0);
            let f = self.eqtb.count(CountReg::CAPTION_PAGESTYLE_FLAGS) | CountReg::PS_FLAG_P1_EMPTY;
            self.eqtb.set_count(CountReg::CAPTION_PAGESTYLE_FLAGS, f, true);
            self.eqtb.set_toks(ToksReg::ARXIV_RUNNING_HEADER, None, true);
            let fname = format!("{}.sty", pkg_raw.trim().trim_end_matches(".sty"));
            if let Some((_, sty_bytes)) = self.lookup_local_only_bytes(&fname) {
                if let Some((hdr_tex, is_rhead)) = Self::sniff_arxiv_sty_header(&sty_bytes) {
                    self.set_arxiv_running_header_from_tex(&hdr_tex, is_rhead, span);
                }
            }
            for cname in ["shorttitle", "headeright", "undertitle"] {
                let cid = self.interner.intern(cname);
                if matches!(self.eqtb.cs(cid), CsBinding::Undefined) {
                    self.eqtb.set_cs(
                        cid,
                        CsBinding::Primitive(PrimId::LatexNoopOptOneArg as u16),
                        true,
                    );
                }
            }
            self.record_class_normal_metrics(pt(10.0), bls, span);
            self.apply_nfss_size_and_bls(pt(10.0), bls, true);
            self.install_and_author_grid_macros(span);
            self.install_runin_paragraph_macros(span);
            return true;
        }

        if is_interspeech_named || matches!(sniffed, Some(DetectedLocalConfSty::Interspeech)) {
            let bls = pt(10.44997);
            self.base_font_pt = 9.0;
            self.eqtb.set_count(CountReg::CLASS_PT, 9, true);
            self.write_conf_page_box(
                &ConfPageBox {
                    paper: Some(PaperKind::A4),
                    tw: pt(483.69684),
                    th: pt(668.63976),
                    cs: pt(28.45274),
                    osm: pt(-14.45377),
                    esm: pt(-14.45377),
                    tm: pt(-41.0),
                    hh: Scaled::ZERO,
                    hs: pt(43.0),
                    fs: Scaled::ZERO,
                    pi: pt(15.0),
                    bls,
                    ts: pt(10.0),
                    ps: Scaled::ZERO,
                    twocol: true,
                    flush_bottom: true,
                },
                CONF_CLS_INTERSPEECH,
                0,
            );
            self.apply_compact_conf_list_and_caption_skips(15.0);
            let f = self.eqtb.count(CountReg::CAPTION_PAGESTYLE_FLAGS) | CountReg::CAP_FLAG_IT_TEXT;
            self.eqtb.set_count(CountReg::CAPTION_PAGESTYLE_FLAGS, f, true);
            self.eqtb.set_skip(
                SkipReg::LATEX_ABOVECAPTIONSKIP,
                GlueSpec::fixed(pt(4.0)),
                true,
            );
            self.record_class_normal_metrics(pt(9.0), bls, span);
            self.apply_nfss_size_and_bls(pt(9.0), bls, true);
            // `INTERSPEECH*.sty` defines `\def\vec#1{\ensuremath{\bm{{#1}}}}` and `\def\mat#1{\vec{#1}}`.
            let mat_id = self.interner.intern("mat");
            if matches!(self.eqtb.cs(mat_id), CsBinding::Undefined) {
                self.define_simple_macro("mat", 1, "\\ensuremath{\\bm{{#1}}}", span);
            }
            *switched_twocol = true;
            return true;
        }

        if is_spconf_named || matches!(sniffed, Some(DetectedLocalConfSty::Spconf { .. })) {
            let (colsep_8mm, th_226mm, is_locata) = match sniffed {
                Some(DetectedLocalConfSty::Spconf {
                    colsep_8mm,
                    th_226mm,
                    locata,
                }) => (colsep_8mm, th_226mm, locata),
                _ if pkg_lower == "locata" => (true, true, true),
                _ => {
                    let fname = format!("{}.sty", pkg_raw.trim().trim_end_matches(".sty"));
                    if let Some((_, b)) = self.lookup_local_only_bytes(&fname) {
                        match sniff_local_conf_sty(&b) {
                            Some(DetectedLocalConfSty::Spconf {
                                colsep_8mm,
                                th_226mm,
                                locata,
                            }) => (colsep_8mm, th_226mm, locata || pkg_lower == "locata"),
                            _ => (false, false, false),
                        }
                    } else {
                        (false, false, false)
                    }
                }
            };
            let cs = if colsep_8mm { pt(22.76219) } else { pt(17.07164) };
            let th = if th_226mm { pt(643.03227) } else { pt(651.5681) };
            let (tm, hh, hs, fs) = if th_226mm {
                (pt(-36.135), pt(12.0), pt(24.0), pt(21.68121))
            } else {
                (Scaled::ZERO, Scaled::ZERO, Scaled::ZERO, pt(30.0))
            };
            let extra = if is_locata { CONF_FLAG_LOCATA_HDR } else { 0 };
            let bls = pt(12.0);
            self.base_font_pt = 10.0;
            self.eqtb.set_count(CountReg::CLASS_PT, 10, true);
            self.write_conf_page_box(
                &ConfPageBox {
                    paper: Some(PaperKind::Letter),
                    tw: pt(506.45905),
                    th,
                    cs,
                    osm: pt(-17.64069),
                    esm: pt(-17.64069),
                    tm,
                    hh,
                    hs,
                    fs,
                    pi: pt(15.0),
                    bls,
                    ts: pt(10.0),
                    ps: Scaled::ZERO,
                    twocol: true,
                    flush_bottom: true,
                },
                CONF_CLS_SPCONF,
                extra,
            );
            self.apply_compact_conf_list_and_caption_skips(14.23);
            self.record_class_normal_metrics(pt(10.0), bls, span);
            self.apply_nfss_size_and_bls(pt(10.0), bls, true);
            // `spconf.sty` / `locata.sty` list aliases (`arabicenu`, `romanenu`).
            for (ename, opt) in [("arabicenu", "1."), ("romanenu", "i.")] {
                let eid = self.interner.intern(ename);
                if matches!(self.eqtb.cs(eid), CsBinding::Undefined) {
                    self.define_simple_macro(ename, 0, &format!("\\begin{{enumerate}}[{opt}]"), span);
                    self.define_simple_macro(&format!("end{ename}"), 0, "\\end{enumerate}", span);
                }
            }
            *switched_twocol = true;
            return true;
        }

        if is_acl_named || matches!(sniffed, Some(DetectedLocalConfSty::Acl)) {
            let is_coling = pkg_lower.starts_with("coling");
            let is_letter_naacl = (pkg_lower.starts_with("naacl")
                || pkg_lower == "emnlp2016"
                || pkg_lower == "emnlp2015")
                && self.eqtb.dimen(DimenReg::PDF_PAGE_WIDTH) > pt(605.0);
            let bls = pt(13.6);
            self.base_font_pt = 11.0;
            self.eqtb.set_count(CountReg::CLASS_PT, 11, true);
            let twocol = !is_coling;

            if is_letter_naacl {
                self.write_conf_page_box(
                    &ConfPageBox {
                        paper: None,
                        tw: pt(469.75499),
                        th: pt(650.43),
                        cs: pt(14.45377),
                        osm: Scaled::ZERO,
                        esm: pt(55.0),
                        tm: Scaled::ZERO,
                        hh: Scaled::ZERO,
                        hs: Scaled::ZERO,
                        fs: Scaled::ZERO,
                        pi: pt(10.95003),
                        bls,
                        ts: pt(11.0),
                        ps: Scaled::ZERO,
                        twocol: true,
                        flush_bottom: true,
                    },
                    CONF_CLS_ACL,
                    0,
                );
            } else {
                let esm = if (pkg_lower.starts_with("emnlp") && pkg_lower >= "emnlp2020")
                    || (pkg_lower.starts_with("acl") && pkg_lower >= "acl2020")
                {
                    pt(46.0)
                } else {
                    pt(55.0)
                };
                self.write_conf_page_box(
                    &ConfPageBox {
                        paper: Some(PaperKind::A4),
                        tw: pt(455.24408),
                        th: pt(702.78297),
                        cs: pt(17.07182),
                        osm: Scaled::ZERO,
                        esm,
                        tm: pt(-14.22636),
                        hh: pt(5.0),
                        hs: Scaled::ZERO,
                        fs: pt(30.0),
                        pi: pt(10.95003),
                        bls,
                        ts: pt(11.0),
                        ps: Scaled::ZERO,
                        twocol,
                        flush_bottom: true,
                    },
                    CONF_CLS_ACL,
                    0,
                );
            }
            self.apply_compact_conf_list_and_caption_skips(21.9);
            self.record_class_normal_metrics(pt(10.95), bls, span);
            self.apply_nfss_size_and_bls(pt(10.95), bls, true);
            self.install_and_author_grid_macros(span);
            self.install_runin_paragraph_macros(span);
            // Allocate `\titlebox` (`5cm = 142.26378pt`) so `\setlength\titlebox{...}` and
            // `\addtolength\titlebox{-.55in}` work identically to `acl2016.sty`.
            let tb_snip = "\\newlength{\\titlebox}\\setlength{\\titlebox}{5cm}";
            let saved_stack = core::mem::take(&mut self.input_stack);
            let tb_toks = self.tokenize_tex_snippet(tb_snip, span);
            self.push_tokens(tb_toks);
            while !self.input_stack.is_empty() {
                let _ = self.next_stomach_command();
            }
            self.input_stack = saved_stack;
            let thanks_cap = self.interner.intern("Thanks");
            if matches!(self.eqtb.cs(thanks_cap), CsBinding::Undefined) {
                self.define_simple_macro("Thanks", 1, "\\thanks{\\ #1}", span);
            }
            if twocol {
                *switched_twocol = true;
            }
            return true;
        }

        if is_icml_named {
            let bls = pt(12.0);
            self.base_font_pt = 10.0;
            self.eqtb.set_count(CountReg::CLASS_PT, 10, true);
            self.write_conf_page_box(
                &ConfPageBox {
                    paper: Some(PaperKind::Letter),
                    tw: pt(487.8225),
                    th: pt(650.43),
                    cs: pt(18.06749),
                    osm: pt(-16.62178),
                    esm: pt(-16.62178),
                    tm: pt(-24.95781),
                    hh: pt(10.0),
                    hs: pt(10.0),
                    fs: Scaled::ZERO,
                    pi: Scaled::ZERO,
                    bls,
                    ts: pt(10.0),
                    ps: pt(6.0),
                    twocol: true,
                    flush_bottom: true,
                },
                CONF_CLS_ICML,
                0,
            );
            self.apply_compact_conf_list_and_caption_skips(24.0);
            self.record_class_normal_metrics(pt(10.0), bls, span);
            self.apply_nfss_size_and_bls(pt(10.0), bls, true);
            self.install_and_author_grid_macros(span);
            self.install_runin_paragraph_macros(span);
            *switched_twocol = true;
            return true;
        }

        false
    }

    /// `\ninept` inside `INTERSPEECH` / `spconf` / `locata` (`9pt` on `0.95 * 11pt = 10.44997pt`).
    pub(in crate::vm) fn apply_conf_ninept(&mut self, span: SourceSpan) {
        let fsz = Scaled::from_pt_f64(9.0);
        let bls = Scaled::from_pt_f64(10.44997);
        self.base_font_pt = 9.0;
        self.eqtb.set_count(CountReg::CLASS_PT, 9, false);
        self.record_class_normal_metrics(fsz, bls, span);
        self.apply_nfss_size_and_bls(fsz, bls, false);
    }

    /// `\eightpt` inside `INTERSPEECH` / `spconf` (`8pt` on `0.95 * 9.5pt = 9.02496pt`).
    pub(in crate::vm) fn apply_conf_eightpt(&mut self) {
        self.apply_nfss_size_and_bls(
            Scaled::from_pt_f64(8.0),
            Scaled::from_pt_f64(9.02496),
            false,
        );
    }

    /// Unescape LaTeX `\{`, `\}`, `\_`, `\%`, `\&`, `\#` from `read_verbatim_url_arg` so `\email{...}`
    /// renders clean `{jianwu,lxie}@nwpu-aslp.org` in Typewriter font.
    pub(in crate::vm) fn handle_conf_email(&mut self, raw_url: &str, span: SourceSpan) -> bool {
        if !matches!(
            self.conf_cls_kind(),
            CONF_CLS_INTERSPEECH | CONF_CLS_SPCONF
        ) {
            return false;
        }
        let trimmed = raw_url.trim();
        if trimmed.is_empty() {
            return true;
        }
        let mut clean = String::with_capacity(trimmed.len());
        let bytes = trimmed.as_bytes();
        let mut i = 0usize;
        while i < bytes.len() {
            if bytes[i] == b'\\'
                && i + 1 < bytes.len()
                && matches!(bytes[i + 1], b'{' | b'}' | b'_' | b'%' | b'&' | b'#')
            {
                clean.push(bytes[i + 1] as char);
                i += 2;
                continue;
            }
            let ch = trimmed[i..].chars().next().unwrap();
            clean.push(ch);
            i += ch.len_utf8();
        }
        self.set_internal_str("__ftx_conf_email", &clean, span);
        true
    }

    /// `\keywords{A \and B \and C}` command in `arxiv.sty` (`\textbf{\emph{Keywords}}` + `\cdot` separators).
    pub(in crate::vm) fn handle_conf_keywords_cmd(
        &mut self,
        raw_toks: Vec<Token>,
        span: SourceSpan,
    ) -> bool {
        if self.conf_cls_kind() != CONF_CLS_ARXIV_STY || !self.in_document {
            return false;
        }
        if raw_toks.is_empty() {
            return true;
        }
        let and_id = self.interner.intern("and");
        let mid_sep = self.tokenize_tex_snippet(" $\\cdot$ ", span);
        let mut rewritten: Vec<Token> = Vec::with_capacity(raw_toks.len() + 8);
        let mut i = 0usize;
        while i < raw_toks.len() {
            if raw_toks[i].kind == TokenKind::ControlSeq(and_id) {
                while matches!(
                    rewritten.last().map(|t| t.kind),
                    Some(TokenKind::Char {
                        cat: CatCode::Space,
                        ..
                    })
                ) {
                    rewritten.pop();
                }
                rewritten.extend_from_slice(&mid_sep);
                i += 1;
                while i < raw_toks.len()
                    && matches!(
                        raw_toks[i].kind,
                        TokenKind::Char {
                            cat: CatCode::Space,
                            ..
                        }
                    )
                {
                    i += 1;
                }
                continue;
            }
            rewritten.push(raw_toks[i]);
            i += 1;
        }
        let mut seq = self.tokenize_tex_snippet(
            "\\par\\vspace{6pt plus 2pt minus 2pt}{\\noindent{\\bfseries\\itshape Keywords}\\hskip 0.5em\\ignorespaces ",
            span,
        );
        seq.extend(rewritten);
        seq.extend(self.tokenize_tex_snippet("\\par}\\vspace{4pt}", span));
        self.push_tokens(seq);
        true
    }

    /// `\begin{keywords}` prefix for `spconf` / `locata` (`Index Terms—`).
    pub(in crate::vm) fn conf_style_keywords_env_prefix(&self) -> Option<&'static str> {
        if self.conf_cls_kind() == CONF_CLS_SPCONF {
            Some("\\par\\vspace{0.5em}\\indent{\\bfseries\\itshape Index Terms}{\\bfseries---}\\,\\ignorespaces ")
        } else {
            None
        }
    }

    /// Custom `\begin{abstract}` formatting for `cls_kind` `20..=25`.
    pub(in crate::vm) fn try_begin_conf_style_abstract(
        &mut self,
        span: SourceSpan,
    ) -> Option<Option<StomachCommand>> {
        let kind = self.conf_cls_kind();
        if !(20..=25).contains(&kind) {
            return None;
        }
        if self.in_hmode_hint {
            self.in_hmode_hint = false;
            self.push_tex_snippet("\\begin{abstract}", span);
            let (safe_offset, line) = self.current_safe_main_cursor();
            return Some(Some(StomachCommand::EndParagraph {
                span,
                safe_offset,
                line,
            }));
        }
        self.open_group();
        self.env_stack.push(String::from("abstract"));
        self.push_env_hook("__ftx_env_beg_abstract");

        let pt = Scaled::from_pt_f64;
        match kind {
            CONF_CLS_NEURIPS => {
                self.eqtb
                    .set_skip(SkipReg::LEFT_SKIP, GlueSpec::fixed(pt(36.0)), false);
                self.eqtb
                    .set_skip(SkipReg::RIGHT_SKIP, GlueSpec::fixed(pt(36.0)), false);
                self.eqtb.set_dimen(DimenReg::PARINDENT, Scaled::ZERO, false);
                self.eqtb.set_skip(
                    SkipReg::PARSKIP,
                    GlueSpec::new(pt(2.0), pt(1.0), pt(0.5)),
                    false,
                );
                self.push_tex_snippet(
                    "\\vspace{5.42pt}\\centerline{\\fontsize{12}{14}\\selectfont\\bfseries Abstract}\\vspace{6pt}\\noindent\\ignorespaces ",
                    span,
                );
            }
            CONF_CLS_ARXIV_STY => {
                self.eqtb
                    .set_skip(SkipReg::LEFT_SKIP, GlueSpec::fixed(pt(36.0)), false);
                self.eqtb
                    .set_skip(SkipReg::RIGHT_SKIP, GlueSpec::fixed(pt(36.0)), false);
                self.eqtb.set_dimen(DimenReg::PARINDENT, Scaled::ZERO, false);
                self.eqtb.set_skip(
                    SkipReg::PARSKIP,
                    GlueSpec::new(pt(2.0), pt(1.0), pt(0.5)),
                    false,
                );
                self.push_tex_snippet(
                    "\\centerline{\\bfseries{\\fontsize{12}{14}\\selectfont A}{\\fontsize{9.6}{12}\\selectfont BSTRACT}}\\vspace{6pt}\\noindent\\ignorespaces ",
                    span,
                );
            }
            CONF_CLS_INTERSPEECH => {
                // Full column width (`leftskip = rightskip = 0pt`), `12pt` Bold centered `Abstract`,
                // unindented first paragraph (`\noindent\ignorespaces`).
                self.push_tex_snippet(
                    "\\vspace{2pt}\\centerline{\\fontsize{12}{13.3}\\selectfont\\bfseries Abstract}\\vspace{2pt}\\noindent\\ignorespaces ",
                    span,
                );
            }
            CONF_CLS_SPCONF => {
                let normal_pt = self.base_font_pt.max(9.0);
                let normal_bls = self.eqtb.skip(SkipReg::BASELINESKIP).width.to_pt_f64();
                self.push_tex_snippet(
                    &format!(
                        "\\vspace{{2pt}}\\centerline{{\\fontsize{{{normal_pt}}}{{{normal_bls}}}\\selectfont\\bfseries ABSTRACT}}\\vspace{{4pt}}\\noindent\\ignorespaces "
                    ),
                    span,
                );
            }
            CONF_CLS_ACL => {
                // `acl2016.sty`: `\centerline{\large\bf Abstract}` + `0.6cm` (`17.07182pt`) margins, `parindent = 0pt`.
                self.eqtb
                    .set_skip(SkipReg::LEFT_SKIP, GlueSpec::fixed(pt(17.07182)), false);
                self.eqtb
                    .set_skip(SkipReg::RIGHT_SKIP, GlueSpec::fixed(pt(17.07182)), false);
                self.eqtb.set_dimen(DimenReg::PARINDENT, Scaled::ZERO, false);
                self.push_tex_snippet(
                    "\\centerline{\\fontsize{12}{14}\\selectfont\\bfseries Abstract}\\vspace{4pt}\\noindent\\ignorespaces ",
                    span,
                );
            }
            CONF_CLS_ICML => {
                self.eqtb
                    .set_skip(SkipReg::LEFT_SKIP, GlueSpec::fixed(pt(16.0)), false);
                self.eqtb
                    .set_skip(SkipReg::RIGHT_SKIP, GlueSpec::fixed(pt(16.0)), false);
                self.eqtb.set_dimen(DimenReg::PARINDENT, Scaled::ZERO, false);
                self.apply_nfss_size_and_bls(pt(9.0), pt(10.5), false);
                self.push_tex_snippet(
                    "\\vspace{4pt}\\centerline{\\fontsize{11}{13}\\selectfont\\bfseries Abstract}\\vspace{4pt}\\noindent\\ignorespaces ",
                    span,
                );
            }
            _ => unreachable!(),
        }
        Some(None)
    }

    /// Matching `\end{abstract}` for `cls_kind` `20..=25`.
    pub(in crate::vm) fn try_end_conf_style_abstract(
        &mut self,
        span: SourceSpan,
    ) -> Option<Option<StomachCommand>> {
        let kind = self.conf_cls_kind();
        if !(20..=25).contains(&kind) {
            return None;
        }
        let post_vspace = match kind {
            CONF_CLS_NEURIPS => "\\vspace{9.5pt}",
            CONF_CLS_ARXIV_STY => "\\vspace{8pt}",
            CONF_CLS_ACL | CONF_CLS_ICML => "\\vspace{6pt}",
            CONF_CLS_SPCONF => "\\vspace{2pt}",
            _ => "",
        };
        let par_id = self.interner.intern("par");
        let eg = self.interner.intern("__ferritex_endgroup");
        let mut seq = vec![
            Token::new(TokenKind::ControlSeq(par_id), span),
            Token::new(TokenKind::ControlSeq(eg), span),
        ];
        if !post_vspace.is_empty() {
            seq.extend(self.tokenize_tex_snippet(post_vspace, span));
        }
        self.push_tokens(seq);
        Some(None)
    }

    /// Conference-specific `thebibliography` font size and numbered/unnumbered `References` heading
    /// (called inside the already-opened `thebibliography` group in `environments.rs`).
    pub(in crate::vm) fn try_begin_conf_style_bibliography(
        &mut self,
        span: SourceSpan,
    ) -> Option<StomachCommand> {
        let kind = self.conf_cls_kind();
        match kind {
            CONF_CLS_INTERSPEECH => {
                // `INTERSPEECH2018.sty`: `\def\thebibliography#1{\section{References}\eightpt...}`
                let n = self.eqtb.count(CountReg::SECTION_NO) + 1;
                self.eqtb.set_count(CountReg::SECTION_NO, n, true);
                self.apply_conf_eightpt();
                let (safe_offset, line) = self.current_safe_main_cursor();
                Some(StomachCommand::SectionHeading {
                    level: 1,
                    number: Some(n.to_string()),
                    title: String::from("References"),
                    rich_title: Vec::new(),
                    span,
                    safe_offset,
                    line,
                })
            }
            CONF_CLS_SPCONF => {
                // `spconf.sty` / `locata.sty`: `\def\thebibliography#1{\section{References}...}`
                let n = self.eqtb.count(CountReg::SECTION_NO) + 1;
                self.eqtb.set_count(CountReg::SECTION_NO, n, true);
                let (safe_offset, line) = self.current_safe_main_cursor();
                Some(StomachCommand::SectionHeading {
                    level: 1,
                    number: Some(n.to_string()),
                    title: String::from("References"),
                    rich_title: Vec::new(),
                    span,
                    safe_offset,
                    line,
                })
            }
            CONF_CLS_ACL => {
                // `acl2016.sty`: `\section*{References}` + `\@normalsize` (`10pt / 11pt`) + `\bibhang = 10.95pt`.
                self.apply_nfss_size_and_bls(
                    Scaled::from_pt_f64(10.0),
                    Scaled::from_pt_f64(11.0),
                    false,
                );
                self.eqtb.set_skip(
                    SkipReg::LATEX_BIBHANG,
                    GlueSpec::fixed(Scaled::from_pt_f64(10.95003)),
                    false,
                );
                let (safe_offset, line) = self.current_safe_main_cursor();
                Some(StomachCommand::SectionHeading {
                    level: 1,
                    number: None,
                    title: String::from("References"),
                    rich_title: Vec::new(),
                    span,
                    safe_offset,
                    line,
                })
            }
            CONF_CLS_NEURIPS | CONF_CLS_ARXIV_STY | CONF_CLS_ICML => {
                // `thebibliography` list resets `\parskip = 0pt` (`para_probe.log`) and separates
                // items via stretchable/shrinkable `\bibsep` / `\itemsep + \parsep`.
                self.eqtb.set_skip(SkipReg::PARSKIP, GlueSpec::ZERO, false);
                let (safe_offset, line) = self.current_safe_main_cursor();
                Some(StomachCommand::SectionHeading {
                    level: 1,
                    number: None,
                    title: String::from("References"),
                    rich_title: Vec::new(),
                    span,
                    safe_offset,
                    line,
                })
            }
            _ => None,
        }
    }

    /// Look up `\titlebox` dimension (if allocated by ACL/EMNLP/NAACL) in scaled points.
    pub(in crate::vm) fn lookup_acl_titlebox_sp(&self) -> Option<i32> {
        let cid = self.interner.lookup("titlebox")?;
        if let CsBinding::DimenDef(reg) = self.eqtb.cs(cid) {
            let sp = self.eqtb.dimen(reg as usize).sp();
            if sp > 0 {
                return Some(sp);
            }
        }
        None
    }
}
