//! `\documentclass`, `\usepackage`, class/page geometry, document metadata.

use crate::vm::*;

impl<'a> TexVm<'a> {
    /// `dispatch_primitive` for `PrimId::DocumentClass`.
    pub(in crate::vm) fn prim_document_class(&mut self, span: SourceSpan) -> Option<StomachCommand> {
        if self.in_document {
            let _ = self.try_read_bracket_tokens();
            let _ = self.read_braced_or_word_text();
            return None;
        }
        let mut want_twocol = false;
        let mut explicit_onecol = false;
        let mut nonacm = false;
        let mut twoside_opt: Option<bool> = None;
        if let Some(opts) = self.try_read_bracket_tokens() {
            let opt_str = self.tokens_to_plain_text(&opts);
            if opt_str.contains("nonacm") {
                nonacm = true;
            }
            if opt_str.contains("oneside") {
                twoside_opt = Some(false);
            } else if opt_str.contains("twoside") {
                twoside_opt = Some(true);
            }
            if opt_str.contains("12pt") {
                self.base_font_pt = 12.0;
                self.define_simple_macro("@ptsize", 0, "2", span);
            } else if opt_str.contains("11pt") {
                self.base_font_pt = 11.0;
                self.define_simple_macro("@ptsize", 0, "1", span);
            } else if opt_str.contains("9pt") {
                self.base_font_pt = 9.0;
                self.define_simple_macro("@ptsize", 0, "0", span);
            }
            self.eqtb.set_count(CountReg::CLASS_PT, self.base_font_pt.round() as i32, true);
            if opt_str.contains("onecolumn") || opt_str.contains("preprint") {
                explicit_onecol = true;
            } else if opt_str.contains("twocolumn") {
                want_twocol = true;
            }
            if opt_str.contains("letterpaper") {
                self.eqtb
                    .set_dimen(DimenReg::PDF_PAGE_WIDTH, Scaled::from_pt_f64(614.295), true);
                self.eqtb.set_dimen(
                    DimenReg::PDF_PAGE_HEIGHT,
                    Scaled::from_pt_f64(794.96999),
                    true,
                );
            } else if opt_str.contains("a4paper") {
                self.eqtb
                    .set_dimen(DimenReg::PDF_PAGE_WIDTH, Scaled::from_pt_f64(597.50787), true);
                self.eqtb.set_dimen(
                    DimenReg::PDF_PAGE_HEIGHT,
                    Scaled::from_pt_f64(845.04684),
                    true,
                );
            }
        }
        let class_name = self.read_braced_or_word_text();
        let cls_lower = class_name.trim().to_ascii_lowercase();
        if !matches!(
            cls_lower.as_str(),
            "article"
                | "ieeetran"
                | "ieeeconf"
                | "acmart"
                | "revtex4-2"
                | "revtex4-1"
                | "revtex4"
                | "sigconf"
                | "amsart"
                | "llncs"
                | "elsarticle"
                | "svjour3"
                | "aa"
                | "mnras"
                | "scrartcl"
                | "iopart"
                | "eptcs"
                | "aastex63"
                | "aastex631"
                | "aastex62"
                | "aastex"
                | "emulateapj"
                | "imsart"
                | "jmlr"
                | "siamltex"
                | "siamart"
                | "siamart190516"
                | "ieeecolor"
                | "ifacconf"
                | "jhep"
                | "svjour"
                | "svjour2"
                | "svmult"
                | "new_tlp"
                | "jfpda"
                | "ieeetran4pscc"
                | "sig-alternate"
                | "sig-alternate-05-2015"
                | "sigplanconf"
                | "elsart"
                | "elsart3p"
                | "elsart5p"
                | "ws-ijmpa"
                | "ws-p8-50x6-00"
                | "pos"
                | "jinst"
                | "appolb"
                | "actapoly"
                | "mdpi"
                | "iopconfser"
                | "jpconf"
                | "spie"
                | "lncs"
                | "entcs"
                | "lipics-v2019"
                | "lipics-v2021"
                | "lipics"
                | "acmsmall"
                | "acmlarge"
                | "acmtog"
                | "sigchi"
                | "vgtc"
                | "standalone"
                | "subfiles"
                | "lmcs"
                | "ectjedit"
                | "eptcs-modified"
                | "zeus_paper"
                | "frontiersscns"
                | "ws-procs9x6"
                | "copernicus"
        ) {
            self.report(
                Severity::Warning,
                span,
                format!(
                    "Document class `{}' is not supported by the built-in LaTeX layer; using article",
                    class_name.trim()
                ),
            );
        }
        if matches!(
            cls_lower.as_str(),
            "ieeetran"
                | "ieeeconf"
                | "acmart"
                | "revtex4-2"
                | "revtex4-1"
                | "revtex4"
                | "sigconf"
                | "aa"
                | "mnras"
        ) {
            if !explicit_onecol {
                want_twocol = true;
            }
            if matches!(cls_lower.as_str(), "ieeetran" | "ieeeconf") {
                self.fonts.activate_times_virtual_fonts(self.vfs);
            }
        }
        self.init_latex_math_parameters();
        self.set_latex_size(LatexSize::Normal);

        let conference = matches!(
            cls_lower.as_str(),
            "ieeetran"
                | "ieeeconf"
                | "acmart"
                | "revtex4-2"
                | "revtex4-1"
                | "revtex4"
                | "sigconf"
                | "aa"
                | "mnras"
        );
        let standard = matches!(cls_lower.as_str(), "article" | "report" | "book");
        self.eqtb.set_count(CountReg::STANDARD_CLASS, i32::from(standard), true);
        let cls_kind = match cls_lower.as_str() {
            "ieeetran" | "ieeeconf" | "ieeecolor" => 1,
            "revtex4-2" | "revtex4-1" | "revtex4" => 2,
            "acmart" | "sigconf" => 3,
            _ if conference => 4,
            _ => 0,
        };
        self.eqtb.set_count(4238, cls_kind | if nonacm { 512 } else { 0 }, true);
        if conference && want_twocol {
            self.apply_conference_twocolumn_geometry();
            return Some(StomachCommand::SetColumns {
                columns: 2,
                spanning_header: false,
            });
        }
        let twoside = twoside_opt.unwrap_or(cls_lower == "book");
        self.apply_standard_class_geometry(want_twocol, twoside);
        if matches!(cls_lower.as_str(), "amsart") && !want_twocol {
            // Measured from TeX Live `amsart.cls`: \textwidth=360.0pt, \textheight=584.0pt, \parindent=12.0pt.
            let pw = self.eqtb.dimen(DimenReg::PDF_PAGE_WIDTH);
            let ph = self.eqtb.dimen(DimenReg::PDF_PAGE_HEIGHT);
            let tw = Scaled::from_pt_f64(360.0);
            let th = Scaled::from_pt_f64(584.0);
            let h_off = Scaled::from_sp((pw.sp() - tw.sp()) / 2);
            let v_off = Scaled::from_sp((ph.sp() - th.sp()) / 2);
            self.eqtb.set_dimen(DimenReg::HOFFSET, h_off, true);
            self.eqtb.set_dimen(DimenReg::VOFFSET, v_off, true);
            self.eqtb.set_dimen(DimenReg::HSIZE, tw, true);
            self.eqtb.set_dimen(DimenReg::COLUMNWIDTH, tw, true);
            self.eqtb.set_dimen(DimenReg::FULL_TEXTWIDTH, tw, true);
            self.eqtb.set_dimen(DimenReg::VSIZE, th, true);
            self.eqtb
                .set_dimen(DimenReg::PARINDENT, Scaled::from_pt_f64(12.0), true);
        } else if matches!(cls_lower.as_str(), "llncs" | "lncs") && !want_twocol {
            // Measured from TeX Live `llncs.cls`: \textwidth=347.12354pt, \textheight=549.13828pt, \parindent=15.0pt.
            let pw = self.eqtb.dimen(DimenReg::PDF_PAGE_WIDTH);
            let ph = self.eqtb.dimen(DimenReg::PDF_PAGE_HEIGHT);
            let tw = Scaled::from_pt_f64(347.12354);
            let th = Scaled::from_pt_f64(549.13828);
            let h_off = Scaled::from_sp((pw.sp() - tw.sp()) / 2);
            let v_off = Scaled::from_sp((ph.sp() - th.sp()) / 2);
            self.eqtb.set_dimen(DimenReg::HOFFSET, h_off, true);
            self.eqtb.set_dimen(DimenReg::VOFFSET, v_off, true);
            self.eqtb.set_dimen(DimenReg::HSIZE, tw, true);
            self.eqtb.set_dimen(DimenReg::COLUMNWIDTH, tw, true);
            self.eqtb.set_dimen(DimenReg::FULL_TEXTWIDTH, tw, true);
            self.eqtb.set_dimen(DimenReg::VSIZE, th, true);
            self.eqtb
                .set_dimen(DimenReg::PARINDENT, Scaled::from_pt_f64(15.0), true);
        }
        if want_twocol {
            return Some(StomachCommand::SetColumns {
                columns: 2,
                spanning_header: false,
            });
        }
        None
    }

    /// `dispatch_primitive` for `PrimId::UsePackage`.
    pub(in crate::vm) fn prim_use_package(&mut self, span: SourceSpan) -> Option<StomachCommand> {
        let opts = self.try_read_bracket_tokens();
        let pkg = self.read_braced_or_word_text();
        let mut switched_twocol = false;
        for single_pkg in pkg.split(',').map(|p| p.trim()) {
            if !single_pkg.is_empty() && !Self::is_emulated_package(single_pkg) {
                self.report(
                    Severity::Warning,
                    span,
                    format!(
                        "Package `{single_pkg}' is not supported by the built-in LaTeX layer; ignored"
                    ),
                );
            }
            if matches!(single_pkg, "times" | "mathptmx" | "newtxtext" | "ptm") {
                self.fonts.activate_times_virtual_fonts(self.vfs);
            }
            let math_bits = match single_pkg {
                "amsmath" | "mathtools" => math::MATH_PKG_AMSMATH,
                // physics loads amsmath.
                "physics" => math::MATH_PKG_AMSMATH | math::MATH_PKG_PHYSICS,
                "amssymb" | "amsfonts" => math::MATH_PKG_AMSFONTS,
                _ => 0,
            };
            if math_bits != 0 {
                let v = self.eqtb.count(CountReg::MATH_PACKAGES) | math_bits;
                self.eqtb.set_count(CountReg::MATH_PACKAGES, v, true);
            }
            if matches!(single_pkg, "hyperref" | "cleveref" | "url") {
                self.hyperref_cfg.enabled = true;
                if let Some(ref opt_toks) = opts {
                    let opt_s = self.tokens_to_plain_text(opt_toks);
                    self.apply_hypersetup_str(&opt_s);
                }
            }
            if single_pkg.starts_with("neurips") {
                self.fonts.activate_times_virtual_fonts(self.vfs);
                let pw = self.eqtb.dimen(DimenReg::PDF_PAGE_WIDTH);
                let ph = self.eqtb.dimen(DimenReg::PDF_PAGE_HEIGHT);
                let tw = Scaled::from_pt_f64(397.48); // 5.5in
                let h_off = Scaled::from_sp((pw.sp() - tw.sp()) / 2);
                let v_off = Scaled::from_pt_f64(72.27);
                self.eqtb.set_dimen(DimenReg::HOFFSET, h_off, true);
                self.eqtb.set_dimen(DimenReg::VOFFSET, v_off, true);
                self.eqtb.set_dimen(DimenReg::HSIZE, tw, true);
                self.eqtb.set_dimen(DimenReg::COLUMNWIDTH, tw, true);
                self.eqtb.set_dimen(DimenReg::FULL_TEXTWIDTH, tw, true);
                self.eqtb.set_dimen(DimenReg::VSIZE, ph - v_off - v_off, true);
            } else if single_pkg.starts_with("icml")
                || single_pkg.starts_with("cvpr")
                || single_pkg.starts_with("acl")
                || single_pkg.starts_with("emnlp")
            {
                self.fonts.activate_times_virtual_fonts(self.vfs);
                self.apply_conference_twocolumn_geometry();
                switched_twocol = true;
            }
            if single_pkg == "microtype" {
                self.eqtb.set_count(CountReg::PDF_PROTRUDE_CHARS, 2, true);
                self.eqtb.set_count(CountReg::PDF_ADJUST_SPACING, 2, true);
                self.eqtb.set_count(CountReg::FONT_EXPAND_STRETCH, 20, true);
                self.eqtb.set_count(CountReg::FONT_EXPAND_SHRINK, 20, true);
                self.eqtb.set_count(CountReg::FONT_EXPAND_STEP, 5, true);
                let mut factor = 1000;
                if let Some(ref opt_toks) = opts {
                    let opt_s = self.tokens_to_plain_text(opt_toks);
                    factor = self.apply_microtype_options(&opt_s, true);
                }
                if self.eqtb.count(CountReg::PDF_PROTRUDE_CHARS) > 0 {
                    self.eqtb.seed_default_microtype_protrusion(factor, true);
                }
            }
            if single_pkg == "geometry" {
                if let Some(ref opt_toks) = opts {
                    let opt_s = self.tokens_to_plain_text(opt_toks);
                    for kv in opt_s.split(',') {
                        if let Some((k, v)) = kv.split_once('=') {
                            if k.trim() == "margin" {
                                let m = self.parse_dimen_from_str(v);
                                let pw = self.eqtb.dimen(DimenReg::PDF_PAGE_WIDTH);
                                let ph = self.eqtb.dimen(DimenReg::PDF_PAGE_HEIGHT);
                                let full_tw = pw - m - m;
                                self.eqtb.set_dimen(DimenReg::HOFFSET, m, true);
                                self.eqtb.set_dimen(DimenReg::VOFFSET, m, true);
                                self.eqtb.set_dimen(DimenReg::FULL_TEXTWIDTH, full_tw, true);
                                if self.eqtb.count(CountReg::COLUMN_COUNT) >= 2 {
                                    let sep = self.eqtb.dimen(DimenReg::COLUMN_SEP);
                                    let cw = Scaled::from_sp((full_tw.sp() - sep.sp()) / 2);
                                    self.eqtb.set_dimen(DimenReg::HSIZE, cw, true);
                                    self.eqtb.set_dimen(DimenReg::COLUMNWIDTH, cw, true);
                                } else {
                                    self.eqtb.set_dimen(DimenReg::HSIZE, full_tw, true);
                                    self.eqtb.set_dimen(DimenReg::COLUMNWIDTH, full_tw, true);
                                }
                                self.eqtb.set_dimen(DimenReg::VSIZE, ph - m - m, true);
                            }
                        }
                    }
                }
            }
        }
        if switched_twocol {
            return Some(StomachCommand::SetColumns {
                columns: 2,
                spanning_header: false,
            });
        }
        None
    }

    /// `dispatch_primitive` for `PrimId::Include`.
    pub(in crate::vm) fn prim_include(&mut self, span: SourceSpan) -> Option<StomachCommand> {
        let raw_name = self.read_braced_or_word_text();
        let clean = raw_name.trim();
        let cand_tex = if clean.ends_with(".tex") {
            clean.to_string()
        } else {
            format!("{clean}.tex")
        };
        let np_id = self.interner.intern("clearpage");
        self.push_tokens(vec![Token::new(TokenKind::ControlSeq(np_id), span)]);
        let found = self
            .lookup_virtual_or_vfs_bytes(&cand_tex)
            .map(|b| (cand_tex.clone(), b))
            .or_else(|| {
                self.lookup_virtual_or_vfs_bytes(clean)
                    .map(|b| (clean.to_string(), b))
            });
        if let Some((fname, bytes)) = found {
            let fid = self.register_input_file(&fname);
            self.push_frame(InputFrame::from_source(fid, bytes, 0, 1));
        } else {
            self.report(
                Severity::Error,
                span,
                format!("I can't find file `{cand_tex}'"),
            );
        }
        self.in_hmode_hint = false;
        let (safe_offset, line) = self.current_safe_main_cursor();
        Some(StomachCommand::NewPage {
            clear_page: true,
            safe_offset,
            line,
        })
    }

    /// `dispatch_primitive` for `PrimId::GeometryCmd`.
    pub(in crate::vm) fn prim_geometry_cmd(&mut self) -> Option<StomachCommand> {
        let cfg = self.read_braced_or_word_text();
        for kv in cfg.split(',') {
            if let Some((k, v)) = kv.split_once('=') {
                let kt = k.trim();
                if matches!(kt, "margin" | "hmargin") {
                    let m = self.parse_dimen_from_str(v);
                    if m.sp() > 0 {
                        let pw = self.eqtb.dimen(DimenReg::PDF_PAGE_WIDTH);
                        let ph = self.eqtb.dimen(DimenReg::PDF_PAGE_HEIGHT);
                        let full_tw = pw - m - m;
                        if full_tw.sp() > 0 {
                            self.eqtb.set_dimen(DimenReg::HOFFSET, m, true);
                            self.eqtb.set_dimen(DimenReg::FULL_TEXTWIDTH, full_tw, true);
                            if self.eqtb.count(CountReg::COLUMN_COUNT) <= 1 {
                                self.eqtb.set_dimen(DimenReg::HSIZE, full_tw, true);
                                self.eqtb.set_dimen(DimenReg::COLUMNWIDTH, full_tw, true);
                            }
                        }
                        if kt == "margin" && (ph - m - m).sp() > 0 {
                            self.eqtb.set_dimen(DimenReg::VOFFSET, m, true);
                            self.eqtb.set_dimen(DimenReg::VSIZE, ph - m - m, true);
                        }
                    }
                } else if kt == "textwidth" {
                    let tw = self.parse_dimen_from_str(v);
                    if tw.sp() > 0 {
                        let pw = self.eqtb.dimen(DimenReg::PDF_PAGE_WIDTH);
                        self.eqtb.set_dimen(DimenReg::FULL_TEXTWIDTH, tw, true);
                        if self.eqtb.count(CountReg::COLUMN_COUNT) <= 1 {
                            self.eqtb.set_dimen(DimenReg::HSIZE, tw, true);
                            self.eqtb.set_dimen(DimenReg::COLUMNWIDTH, tw, true);
                            if pw > tw {
                                self.eqtb.set_dimen(
                                    DimenReg::HOFFSET,
                                    Scaled::from_sp((pw.sp() - tw.sp()) / 2),
                                    true,
                                );
                            }
                        }
                    }
                }
            }
        }
        None
    }

    /// `dispatch_primitive` for `PrimId::ConferenceMeta`.
    pub(in crate::vm) fn prim_conference_meta(&mut self, cs_id: CsId, span: SourceSpan) -> Option<StomachCommand> {
        let name = self.bound_prim_name(cs_id).to_string();
        match name.as_str() {
            "cvprfinalcopy" | "iccvfinalcopy" | "wacvfinalcopy" | "aclfinalcopy"
            | "naaclfinalcopy" | "emnlpfinalcopy" | "eaclfinalcopy"
            | "colingfinalcopy" | "icmlEqualContribution" => {}
            "icmltitle" | "aistatstitle" => {
                self.title_text = self.read_braced_or_word_text();
            }
            "icmlauthor" => {
                let aname = self.read_braced_or_word_text();
                let _aff = self.read_braced_or_word_text();
                if !self.author_text.is_empty() {
                    self.author_text.push_str(", ");
                }
                self.author_text.push_str(aname.trim());
            }
            "aistatsauthor" => {
                let aname = self.read_braced_or_word_text();
                if !self.author_text.is_empty() {
                    self.author_text.push_str(", ");
                }
                self.author_text.push_str(aname.trim());
            }
            "icmlaffiliation" | "icmlcorrespondingauthor" => {
                let _ = self.read_macro_arg();
                let _ = self.read_macro_arg();
            }
            "printAffiliationsAndNotice" => {
                let _ = self.read_macro_arg();
                if !self.title_text.is_empty() {
                    return Some(StomachCommand::MakeTitle {
                        title: self.title_text.clone(),
                        author: self.author_text.clone(),
                        date: self.date_text.clone(),
                        span,
                    });
                }
            }
            _ => {
                let _ = self.try_read_bracket_tokens();
                let _ = self.read_macro_arg();
            }
        }
        None
    }

    /// `dispatch_primitive` for `PrimId::JournalMeta`.
    pub(in crate::vm) fn prim_journal_meta(&mut self, cs_id: CsId, span: SourceSpan) -> Option<StomachCommand> {
        let name = self.bound_prim_name(cs_id).to_string();
        match name.as_str() {
            "alignauthor" => {
                self.push_tex_snippet(" \\quad ", span);
            }
            "addr" | "IEEEcompsocthanksitem" => {
                self.push_tex_snippet(" ", span);
            }
            "affaddr"
            | "IEEEcompsocitemizethanks"
            | "IEEEtitleabstractindextext"
            | "surname"
            | "fnm"
            | "fnms"
            | "snm" => {
                let body = self.read_macro_arg();
                self.push_tokens(body);
            }
            "conferenceinfo" => {
                let _ = self.read_macro_arg();
                let _ = self.read_macro_arg();
            }
            "acmConference" => {
                let _ = self.try_read_bracket_tokens();
                for _ in 0..3 {
                    let _ = self.read_macro_arg();
                }
            }
            "ShortHeadings" => {
                let _ = self.read_macro_arg();
                let _ = self.read_macro_arg();
            }
            _ => {
                let _ = self.try_read_bracket_tokens();
                let _ = self.read_macro_arg();
            }
        }
        None
    }

    pub(in crate::vm) fn handle_wave3_meta_cmd(&mut self, cs_id: CsId, span: SourceSpan) -> Option<StomachCommand> {
        let name = self.bound_prim_name(cs_id).to_string();
        match name.as_str() {
            "nipsfinalcopy" | "iclrfinalcopy" | "ijcaifinalcopy" | "nocopyright"
            | "printccsdesc" | "noaffiliation" | "theendnotes" => {}
            "Author" => {
                let a = self.read_braced_or_word_text();
                if self.author_text.is_empty() {
                    self.author_text = a;
                }
            }
            "Name" | "AuthorNames" | "affiliations" | "emails" | "Address" => {
                let _ = self.try_read_bracket_tokens();
                let body = self.read_macro_arg();
                if self.in_document {
                    self.push_tokens(body);
                }
            }
            "twoauthors" => {
                let a1 = self.read_braced_or_word_text();
                let _aff1 = self.read_macro_arg();
                let a2 = self.read_braced_or_word_text();
                let _aff2 = self.read_macro_arg();
                self.author_text = format!("{}, {}", a1.trim(), a2.trim());
            }
            "threeauthors" => {
                let a1 = self.read_braced_or_word_text();
                let _aff1 = self.read_macro_arg();
                let a2 = self.read_braced_or_word_text();
                let _aff2 = self.read_macro_arg();
                let a3 = self.read_braced_or_word_text();
                let _aff3 = self.read_macro_arg();
                self.author_text = format!("{}, {}, {}", a1.trim(), a2.trim(), a3.trim());
            }
            "fourauthors" => {
                let mut names = Vec::new();
                for _ in 0..4 {
                    names.push(self.read_braced_or_word_text().trim().to_string());
                    let _ = self.read_macro_arg();
                }
                self.author_text = names.join(", ");
            }
            "twoaffiliations" | "icmlsetsymbol" => {
                let _ = self.read_macro_arg();
                let _ = self.read_macro_arg();
            }
            "authorinfo" => {
                let aname = self.read_braced_or_word_text();
                let _aff = self.read_macro_arg();
                let _email = self.read_macro_arg();
                if !self.author_text.is_empty() {
                    self.author_text.push_str(", ");
                }
                self.author_text.push_str(aname.trim());
            }
            "jmlrheading" => {
                for _ in 0..6 {
                    let _ = self.read_macro_arg();
                }
                if self.peek_is_begin_group() {
                    let _ = self.read_macro_arg();
                }
            }
            "thankstext" => {
                let _ = self.try_read_bracket_tokens();
                let _a1 = self.read_macro_arg();
                if self.peek_is_begin_group() {
                    let _a2 = self.read_macro_arg();
                }
            }
            "endnote" | "sthanks" | "authornote" | "titlenote" | "subtitlenote" => {
                let _ = self.try_read_bracket_tokens();
                let txt = self.read_braced_or_word_text();
                if self.in_document && !txt.trim().is_empty() {
                    let n = self.eqtb.count(CountReg::FOOTNOTE_NO) + 1;
                    self.eqtb.set_count(CountReg::FOOTNOTE_NO, n, true);
                    self.in_hmode_hint = true;
                    return Some(StomachCommand::Footnote {
                        marker: n.to_string(),
                        inline_superscript: true,
                        text: txt,
                        font_size: Scaled::from_pt_f64(8.0),
                        span,
                    });
                }
            }
            _ => {
                let _ = self.consume_optional_star();
                let _ = self.try_read_bracket_tokens();
                let _ = self.read_macro_arg();
            }
        }
        None
    }

    pub(in crate::vm) fn handle_wave3_meta_cmd2(&mut self, cs_id: CsId, span: SourceSpan) -> Option<StomachCommand> {
        let name = self.bound_prim_name(cs_id).to_string();
        match name.as_str() {
            "IEEEpubidadjcol" | "IEEEyessubnumber" | "IEEEnosubnumber" | "widetext"
            | "endwidetext" => {}
            "IEEEQED" | "IEEEQEDclosed" | "IEEEQEDopen" => {
                let snip = if self.in_math {
                    "\\square"
                } else {
                    "\\hfill $\\square$"
                };
                self.push_tex_snippet(snip, span);
            }
            "IEEEcompsoctitleabstractindextext"
            | "IEEEdisplaynotcompsoctitleabstractindextext"
            | "IEEEraisesectionheading" => {
                let body = self.read_macro_arg();
                self.push_tokens(body);
            }
            "headers" => {
                let _ = self.read_macro_arg();
                let _ = self.read_macro_arg();
            }
            "category" => {
                let _ = self.read_macro_arg();
                let _ = self.read_macro_arg();
                let _ = self.read_macro_arg();
                let _ = self.try_read_bracket_tokens();
            }
            _ => {
                let _ = self.consume_optional_star();
                let _ = self.try_read_bracket_tokens();
                let _ = self.read_macro_arg();
            }
        }
        None
    }

    pub(in crate::vm) fn apply_microtype_options(&mut self, opts: &str, global: bool) -> i32 {
        let mut factor = 1000i32;
        for item in opts.split(',') {
            let trimmed = item.trim();
            match trimmed {
                "draft" | "deactivate" => {
                    self.eqtb.set_count(CountReg::PDF_PROTRUDE_CHARS, 0, global);
                    self.eqtb.set_count(CountReg::PDF_ADJUST_SPACING, 0, global);
                    continue;
                }
                "final" | "activate" => {
                    self.eqtb.set_count(CountReg::PDF_PROTRUDE_CHARS, 2, global);
                    self.eqtb.set_count(CountReg::PDF_ADJUST_SPACING, 2, global);
                    continue;
                }
                "protrusion" => {
                    self.eqtb.set_count(CountReg::PDF_PROTRUDE_CHARS, 2, global);
                    continue;
                }
                "expansion" => {
                    self.eqtb.set_count(CountReg::PDF_ADJUST_SPACING, 2, global);
                    continue;
                }
                _ => {}
            }
            if let Some((k_raw, v_raw)) = trimmed.split_once('=') {
                let k = k_raw.trim();
                let v = v_raw.trim().trim_matches(|c| c == '{' || c == '}');
                match k {
                    "protrusion" => {
                        let on = !matches!(v, "false" | "none" | "0");
                        self.eqtb.set_count(
                            CountReg::PDF_PROTRUDE_CHARS,
                            if on { 2 } else { 0 },
                            global,
                        );
                    }
                    "expansion" => {
                        let on = !matches!(v, "false" | "none" | "0");
                        self.eqtb.set_count(
                            CountReg::PDF_ADJUST_SPACING,
                            if on { 2 } else { 0 },
                            global,
                        );
                    }
                    "activate" => {
                        let on = !v.contains("false");
                        let val = if on { 2 } else { 0 };
                        self.eqtb
                            .set_count(CountReg::PDF_PROTRUDE_CHARS, val, global);
                        self.eqtb
                            .set_count(CountReg::PDF_ADJUST_SPACING, val, global);
                    }
                    "stretch" => {
                        if let Ok(n) = v.parse::<i32>() {
                            self.eqtb.set_count(
                                CountReg::FONT_EXPAND_STRETCH,
                                n.clamp(0, 500),
                                global,
                            );
                        }
                    }
                    "shrink" => {
                        if let Ok(n) = v.parse::<i32>() {
                            self.eqtb.set_count(
                                CountReg::FONT_EXPAND_SHRINK,
                                n.clamp(0, 500),
                                global,
                            );
                        }
                    }
                    "step" => {
                        if let Ok(n) = v.parse::<i32>() {
                            self.eqtb
                                .set_count(CountReg::FONT_EXPAND_STEP, n.clamp(1, 100), global);
                        }
                    }
                    "factor" => {
                        if let Ok(n) = v.parse::<i32>() {
                            factor = n.clamp(0, 3000);
                        }
                    }
                    _ => {}
                }
            }
        }
        factor
    }

    /// Page geometry of the standard classes (article, report, book) as size10/11/12.clo
    /// compute it: \textwidth from the point size capped by the paper, \textheight a whole
    /// number of baselines plus \topskip, margins truncated to whole points (\@settopoint).
    pub fn apply_standard_class_geometry(&mut self, twocolumn: bool, twoside: bool) {
        const PT: i64 = 65_536;
        const INCH: i64 = 4_736_286;
        let size = self.base_font_pt.round() as i64;
        let (base_tw, bls, parindent_one, em) = match size {
            11 => (360 * PT, Scaled::from_pt_f64(13.6).sp() as i64, 17 * PT, Scaled::from_pt_f64(10.95).sp() as i64),
            12 => (390 * PT, Scaled::from_pt_f64(14.5).sp() as i64, Scaled::from_pt_f64(17.61).sp() as i64, Scaled::from_pt_f64(11.74).sp() as i64),
            _ => (345 * PT, 12 * PT, 15 * PT, 10 * PT),
        };
        let topskip = size.clamp(9, 12) * PT;
        let pw = self.eqtb.dimen(DimenReg::PDF_PAGE_WIDTH).sp() as i64;
        let ph = self.eqtb.dimen(DimenReg::PDF_PAGE_HEIGHT).sp() as i64;
        let settopoint = |v: i64| (v / PT) * PT;

        let room = pw - 2 * INCH;
        let tw = settopoint(if twocolumn { (2 * base_tw).min(room) } else { base_tw.min(room) });
        let lines = ((ph - 2 * INCH - (3 * INCH) / 2) / bls).max(1);
        let th = lines * bls + topskip;
        let side = if twoside {
            (pw - tw) * 2 / 5 - INCH
        } else {
            (pw - tw) / 2 - INCH
        };
        let oddsidemargin = settopoint(side);
        let (headheight, headsep, footskip) = (12 * PT, 25 * PT, 30 * PT);
        let mut topmargin = ph - 2 * INCH - headheight - headsep - th - footskip;
        topmargin -= topmargin / 2;
        let topmargin = settopoint(topmargin);
        let colsep = 10 * PT;

        let to_scaled = |v: i64| Scaled::from_sp(v.clamp(0, i32::MAX as i64) as i32);
        self.eqtb
            .set_count(CountReg::COLUMN_COUNT, if twocolumn { 2 } else { 1 }, true);
        // article.cls: \if@twocolumn ... \flushbottom \else \if@twoside \flushbottom \else \raggedbottom \fi \fi
        self.eqtb.set_count(CountReg::FLUSH_BOTTOM, i32::from(twocolumn || twoside), true);
        self.eqtb.set_dimen(DimenReg::HOFFSET, to_scaled(INCH + oddsidemargin), true);
        self.eqtb.set_dimen(DimenReg::VOFFSET, to_scaled(INCH + topmargin + headheight + headsep), true);
        self.eqtb.set_dimen(DimenReg::FULL_TEXTWIDTH, to_scaled(tw), true);
        self.eqtb.set_dimen(DimenReg::COLUMN_SEP, to_scaled(colsep), true);
        let col_w = to_scaled(if twocolumn { (tw - colsep) / 2 } else { tw });
        self.eqtb.set_dimen(DimenReg::HSIZE, col_w, true);
        self.eqtb.set_dimen(DimenReg::COLUMNWIDTH, col_w, true);
        self.eqtb.set_dimen(DimenReg::VSIZE, to_scaled(th), true);
        self.eqtb.set_dimen(
            DimenReg::PARINDENT,
            to_scaled(if twocolumn { em } else { parindent_one }),
            true,
        );
        let mut ts = self.eqtb.skip(SkipReg::TOPSKIP);
        ts.width = to_scaled(topskip);
        self.eqtb.set_skip(SkipReg::TOPSKIP, ts, true);
    }

    pub fn apply_conference_twocolumn_geometry(&mut self) {
        let pw = self.eqtb.dimen(DimenReg::PDF_PAGE_WIDTH);
        let ph = self.eqtb.dimen(DimenReg::PDF_PAGE_HEIGHT);
        let h_margin = Scaled::from_pt_f64(48.98); // ~0.68in (`IEEEtran` / `icml` two-column standard)
        let v_margin = Scaled::from_pt_f64(54.20); // ~0.75in
        let col_sep = Scaled::from_pt_f64(18.0);
        let full_tw = pw - h_margin - h_margin;
        let col_w = Scaled::from_sp((full_tw.sp() - col_sep.sp()) / 2);

        self.eqtb.set_count(CountReg::COLUMN_COUNT, 2, true);
        self.eqtb.set_dimen(DimenReg::HOFFSET, h_margin, true);
        self.eqtb.set_dimen(DimenReg::VOFFSET, v_margin, true);
        self.eqtb.set_dimen(DimenReg::COLUMN_SEP, col_sep, true);
        self.eqtb.set_dimen(DimenReg::FULL_TEXTWIDTH, full_tw, true);
        self.eqtb.set_dimen(DimenReg::HSIZE, col_w, true);
        self.eqtb.set_dimen(DimenReg::COLUMNWIDTH, col_w, true);
        self.eqtb.set_dimen(DimenReg::VSIZE, ph - v_margin - v_margin, true);
        self.eqtb
            .set_dimen(DimenReg::PARINDENT, Scaled::from_pt_f64(10.0), true);
    }

    pub(in crate::vm) fn handle_author_meta_cmd(&mut self, cs_id: CsId, span: SourceSpan) -> Option<StomachCommand> {
        let name = self.bound_prim_name(cs_id).to_string();
        let opt_s = self
            .try_read_bracket_tokens()
            .map(|t| self.tokens_to_plain_text(&t));
        match name.as_str() {
            "ead" => {
                let email = self.read_verbatim_url_arg(false);
                let clean_email = email.trim();
                if let Some(ref os) = opt_s {
                    for part in os.split(',') {
                        if let Some((k, v)) = part.split_once('=') {
                            if k.trim() == "label" && !v.trim().is_empty() {
                                let mid_id =
                                    self.interner.intern(&format!("__ftx_ead_{}", v.trim()));
                                let body = Self::str_to_other_tokens(clean_email, span);
                                let mid = self.macros.alloc(MacroDef {
                                    name: mid_id,
                                    param_count: 0,
                                    prefix_tokens: Vec::new(),
                                    param_delimiters: Vec::new(),
                                    optional_default: None,
                                    long: true,
                                    outer: false,
                                    protected: false,
                                    body,
                                });
                                self.eqtb.set_cs(mid_id, CsBinding::Macro(mid), true);
                            }
                        }
                    }
                }
                None
            }
            "IEEEauthorblockN" | "IEEEauthorblockA" | "IEEEmembership" => {
                let body = self.read_macro_arg();
                let txt = self.tokens_to_plain_text(&body);
                let trimmed = txt.trim();
                // Inside `\author{...}` this is expanded/serialized, or at top level add to author_text
                if self.in_hmode_hint {
                    self.push_tokens(body);
                } else if !trimmed.is_empty() && !self.author_text.contains(trimmed) {
                    if !self.author_text.is_empty() {
                        self.author_text.push('\n');
                    }
                    if name != "IEEEauthorblockN" {
                        self.author_text.push('\u{1E}');
                    }
                    self.author_text.push_str(trimmed);
                }
                None
            }
            "IEEEauthorrefmark" | "inst" | "corref" | "fnref" => {
                let arg = self.read_braced_or_word_text();
                let clean = arg.trim();
                if !clean.is_empty() && self.in_hmode_hint {
                    self.push_scantokens_str(&format!("$^{{\\mathrm{{{clean}}}}}$"), span);
                }
                None
            }
            "name" => {
                let txt = self.read_braced_or_word_text();
                let trimmed = txt.trim();
                if !trimmed.is_empty() {
                    self.author_text = trimmed.to_string();
                }
                None
            }
            "address" | "affil" | "institution" => {
                let txt = self.read_braced_or_word_text();
                let trimmed = txt.trim();
                if !trimmed.is_empty() && !self.author_text.contains(trimmed) {
                    if !self.author_text.is_empty() {
                        self.author_text.push('\n');
                    }
                    self.author_text.push('\u{1E}');
                    self.author_text.push_str(trimmed);
                }
                None
            }
            _ => {
                let _ = self.read_macro_arg();
                None
            }
        }
    }
}
