//! `\documentclass`, `\usepackage`, class/page geometry, document metadata.

use crate::vm::*;
use super::classes::{
    LAYOUT_CLASS_REG, LAYOUT_FLAG_CUSTOM_GEOM, LAYOUT_FLAG_TIMES_FONT, LAYOUT_FLAG_TWOSIDE,
};

impl<'a> TexVm<'a> {
    /// `dispatch_primitive` for `PrimId::DocumentClass`.
    pub(in crate::vm) fn prim_document_class(&mut self, span: SourceSpan) -> Option<StomachCommand> {
        if self.in_document {
            let _ = self.try_read_bracket_tokens();
            let _ = self.read_braced_or_word_text();
            return None;
        }
        let opt_str = if let Some(opts) = self.try_read_bracket_tokens() {
            let expanded = self.expand_token_vec(opts);
            let s = self.tokens_to_serialized_tex(&expanded);
            self.record_document_class_options(&s, span);
            s
        } else {
            String::new()
        };
        let class_name = self.read_braced_or_word_text();
        self.execute_document_class(&opt_str, &class_name, span)
    }

    /// `dispatch_primitive` for `PrimId::UsePackage`.
    pub(in crate::vm) fn prim_use_package(&mut self, span: SourceSpan) -> Option<StomachCommand> {
        let opts = self.try_read_bracket_tokens();
        let pkg = self.read_braced_or_word_text();
        let mut switched_twocol = false;
        let mut cached_expanded_opts: Option<String> = None;
        let pkg_list: Vec<&str> = pkg
            .split(',')
            .map(|p| p.trim())
            .filter(|p| !p.is_empty())
            .collect();

        for (idx, &single_pkg) in pkg_list.iter().enumerate() {
            self.mark_multi_author_package(single_pkg, span);
            let base_pkg = single_pkg.rsplit('/').next().unwrap_or(single_pkg);
            let pkg_lower = base_pkg.to_ascii_lowercase();

            // Expand bracket options only for layout/spacing packages so fragile hyperref
            // metadata strings (`pdftitle={...}`) keep `tokens_to_plain_text` semantics.
            let needs_geom_opts = matches!(
                pkg_lower.as_str(),
                "geometry" | "fullpage" | "setspace" | "arxiv" | "spconf" | "locata"
            ) || pkg_lower.starts_with("neurips")
                || pkg_lower.starts_with("nips")
                || pkg_lower.starts_with("corl")
                || pkg_lower.starts_with("interspeech")
                || pkg_lower.starts_with("icassp")
                || pkg_lower.starts_with("waspaa")
                || pkg_lower.starts_with("odyssey")
                || pkg_lower.starts_with("acl")
                || pkg_lower.starts_with("emnlp")
                || pkg_lower.starts_with("naacl")
                || pkg_lower.starts_with("eacl")
                || pkg_lower.starts_with("coling")
                || pkg_lower.starts_with("icml");
            let geom_opt_s = if needs_geom_opts {
                if cached_expanded_opts.is_none() {
                    let s = if let Some(ref opt_toks) = opts {
                        let exp = self.expand_token_vec(opt_toks.clone());
                        self.tokens_to_serialized_tex(&exp)
                    } else {
                        String::new()
                    };
                    cached_expanded_opts = Some(s);
                }
                cached_expanded_opts.as_deref().unwrap_or("")
            } else {
                ""
            };
            let cls_opts_s = self.get_internal_str("__ftx_class_opts").unwrap_or_default();
            let combined_conf_opts = match (cls_opts_s.is_empty(), geom_opt_s.is_empty()) {
                (true, true) => String::new(),
                (false, true) => cls_opts_s,
                (true, false) => geom_opt_s.to_string(),
                (false, false) => format!("{cls_opts_s},{geom_opt_s}"),
            };

            let handled_geom = self.try_apply_conf_style_package(
                base_pkg,
                &pkg_lower,
                &combined_conf_opts,
                &mut switched_twocol,
                span,
            ) || self.apply_package_geometry(
                &pkg_lower,
                geom_opt_s,
                &mut switched_twocol,
                span,
            ) || self.apply_science_package(&pkg_lower, span);
            self.apply_algo_package_options(&pkg_lower, opts.as_deref());

            if !handled_geom
                && !Self::is_emulated_package(single_pkg)
                && !Self::is_emulated_package(base_pkg)
                && !Self::is_emulated_package(&pkg_lower)
                && !(pkg_lower == "fancyhdr" && self.is_acm_or_sigalt_class())
            {
                if self.try_load_local_package(
                    single_pkg,
                    opts.as_deref(),
                    &pkg_list[idx + 1..],
                    span,
                ) {
                    break;
                }
                self.report(
                    Severity::Warning,
                    span,
                    format!(
                        "Package `{single_pkg}' is not supported by the built-in LaTeX layer; ignored"
                    ),
                );
            }
            if matches!(pkg_lower.as_str(), "times" | "mathptmx" | "newtxtext" | "ptm") {
                self.fonts.activate_times_virtual_fonts(self.vfs);
                self.eqtb.set_count(
                    LAYOUT_CLASS_REG,
                    self.eqtb.count(LAYOUT_CLASS_REG) | LAYOUT_FLAG_TIMES_FONT,
                    true,
                );
            }
            let math_bits = match pkg_lower.as_str() {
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
            if pkg_lower == "geometry" && !self.in_document {
                self.save_preamble_geometry_snapshot(span);
            }
            if pkg_lower == "placeins" && !self.in_document {
                if let Some(ref opt_toks) = opts {
                    let opt_s = self.tokens_to_plain_text(opt_toks);
                    if opt_s.split(',').any(|o| o.trim() == "section") {
                        self.define_simple_macro("__ftx_placeins_section", 0, "1", span);
                    }
                }
            }
            if matches!(pkg_lower.as_str(), "caption" | "subcaption") {
                let flags = self.eqtb.count(CountReg::CAPTION_PAGESTYLE_FLAGS)
                    | CountReg::CAP_FLAG_PKG_LOADED;
                self.eqtb
                    .set_count(CountReg::CAPTION_PAGESTYLE_FLAGS, flags, true);
                if pkg_lower == "caption" {
                    if let Some(ref opt_toks) = opts {
                        let opt_s = self.tokens_to_plain_text(opt_toks);
                        self.apply_caption_options(&opt_s, true);
                    }
                }
            }
            if pkg_lower == "floatpag" {
                let flags = (self.eqtb.count(CountReg::CAPTION_PAGESTYLE_FLAGS)
                    | CountReg::FLOATPAG_FLAG_HEADINGS)
                    & !CountReg::FLOATPAG_FLAG_EMPTY;
                self.eqtb
                    .set_count(CountReg::CAPTION_PAGESTYLE_FLAGS, flags, true);
                for cname in ["thisfloatpagestyle", "rotfloatpagestyle"] {
                    let cid = self.interner.intern(cname);
                    self.eqtb.set_cs(
                        cid,
                        CsBinding::Primitive(PrimId::Wave3TableCaptionCmd as u16),
                        true,
                    );
                }
            }
            if pkg_lower == "hyperref" {
                self.hyperref_cfg.enabled = true;
                let cls_opts_all = self.get_internal_str("__ftx_class_opts").unwrap_or_default();
                for part in Self::split_hypersetup_items(&cls_opts_all) {
                    let pt = part.trim();
                    if pt == "colorlinks"
                        || pt == "hidelinks"
                        || pt.starts_with("colorlinks=")
                        || pt.starts_with("colorlinks ")
                        || pt.starts_with("hidelinks=")
                        || pt.starts_with("hidelinks ")
                    {
                        self.apply_hypersetup_str(pt);
                    }
                }
                if let Some(passed) = self.get_internal_str("__ftx_opt_sty:hyperref") {
                    self.apply_hypersetup_str(&passed);
                }
                if let Some(ref opt_toks) = opts {
                    let opt_s = self.tokens_to_plain_text(opt_toks);
                    self.apply_hypersetup_str(&opt_s);
                }
            }
            if matches!(pkg_lower.as_str(), "sectsty" | "titlesec" | "droidsans") {
                let _ = self.select_cmss_font(Scaled::from_pt_int(10), true);
            }
            if matches!(pkg_lower.as_str(), "dsfont" | "bbm" | "bbold") {
                for cand in ["dsrom10", "bbold10"] {
                    if self.vfs.read_tfm(cand).is_some() {
                        let _ = self
                            .fonts
                            .shared_font(cand, Scaled::from_pt_int(10), self.vfs);
                    }
                }
            }
            if pkg_lower == "microtype" {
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

    /// `dispatch_primitive` for `PrimId::GeometryCmd` (`\geometry`, `\newgeometry`, `\restoregeometry`).
    pub(in crate::vm) fn prim_geometry_cmd(&mut self) -> Option<StomachCommand> {
        let cname = self
            .scan_status
            .cur_cs
            .map(|id| {
                let raw = self.interner.resolve(id);
                if matches!(raw, "geometry" | "newgeometry" | "restoregeometry") {
                    raw.to_string()
                } else {
                    self.bound_prim_name(id).to_string()
                }
            })
            .unwrap_or_else(|| String::from("geometry"));
        let span = SourceSpan::default();
        let in_doc = self.in_document
            || self
                .interner
                .lookup("__ftx_in_doc_marker")
                .is_some_and(|id| !matches!(self.eqtb.cs(id), CsBinding::Undefined));
        if cname == "restoregeometry" {
            if self.env_stack.last().is_some_and(|e| e == "__ftx_restgeom_cleared") {
                self.env_stack.pop();
                self.restore_preamble_geometry_snapshot();
                return None;
            }
            if in_doc {
                self.in_hmode_hint = false;
                self.env_stack.push(String::from("__ftx_restgeom_cleared"));
                self.push_tex_snippet("\\restoregeometry", span);
                let (safe_offset, line) = self.current_safe_main_cursor();
                return Some(StomachCommand::NewPage {
                    clear_page: true,
                    safe_offset,
                    line,
                });
            }
            self.restore_preamble_geometry_snapshot();
            return None;
        }
        if cname == "newgeometry" {
            if self.env_stack.last().is_some_and(|e| e == "__ftx_newgeom_cleared") {
                self.env_stack.pop();
                let raw = self.read_macro_arg();
                let expanded = self.expand_token_vec(raw);
                let cfg = self.tokens_to_serialized_tex(&expanded);
                if in_doc {
                    self.apply_in_doc_newgeometry(&cfg);
                } else {
                    self.apply_geometry_options(&cfg, true, span);
                }
                return None;
            }
            let raw = self.read_macro_arg();
            if in_doc {
                self.in_hmode_hint = false;
                self.env_stack.push(String::from("__ftx_newgeom_cleared"));
                let mut replay = self.tokenize_tex_snippet("\\newgeometry{", span);
                replay.extend(raw);
                replay.push(Token::new(
                    TokenKind::Char {
                        ch: '}',
                        cat: CatCode::EndGroup,
                    },
                    span,
                ));
                self.push_tokens(replay);
                let (safe_offset, line) = self.current_safe_main_cursor();
                return Some(StomachCommand::NewPage {
                    clear_page: true,
                    safe_offset,
                    line,
                });
            }
            let expanded = self.expand_token_vec(raw);
            let cfg = self.tokens_to_serialized_tex(&expanded);
            self.apply_geometry_options(&cfg, true, span);
            return None;
        }
        let raw = self.read_macro_arg();
        let expanded = self.expand_token_vec(raw);
        let cfg = self.tokens_to_serialized_tex(&expanded);
        self.apply_geometry_options(&cfg, false, span);
        if !in_doc {
            self.save_preamble_geometry_snapshot(span);
        }
        None
    }

    fn save_preamble_geometry_snapshot(&mut self, span: SourceSpan) {
        let rg_id = self.interner.intern("restoregeometry");
        self.eqtb.set_cs(
            rg_id,
            CsBinding::Primitive(PrimId::GeometryCmd as u16),
            true,
        );
        let vals = [
            self.eqtb.dimen(DimenReg::PDF_PAGE_WIDTH).sp(),
            self.eqtb.dimen(DimenReg::PDF_PAGE_HEIGHT).sp(),
            self.eqtb.dimen(DimenReg::FULL_TEXTWIDTH).sp(),
            self.eqtb.dimen(DimenReg::HSIZE).sp(),
            self.eqtb.dimen(DimenReg::COLUMNWIDTH).sp(),
            self.eqtb.dimen(DimenReg::LATEX_LINEWIDTH).sp(),
            self.eqtb.dimen(DimenReg::VSIZE).sp(),
            self.eqtb.dimen(DimenReg::LATEX_ODDSIDEMARGIN).sp(),
            self.eqtb.dimen(DimenReg::LATEX_EVENSIDEMARGIN).sp(),
            self.eqtb.dimen(DimenReg::LATEX_TOPMARGIN).sp(),
            self.eqtb.dimen(DimenReg::LATEX_HEADHEIGHT).sp(),
            self.eqtb.dimen(DimenReg::LATEX_HEADSEP).sp(),
            self.eqtb.dimen(DimenReg::LATEX_FOOTSKIP).sp(),
            self.eqtb.dimen(DimenReg::COLUMN_SEP).sp(),
            self.eqtb.dimen(DimenReg::HOFFSET).sp(),
            self.eqtb.dimen(DimenReg::VOFFSET).sp(),
            self.eqtb.count(LAYOUT_CLASS_REG),
        ];
        let mut encoded = String::new();
        for (i, v) in vals.iter().enumerate() {
            if i > 0 {
                encoded.push(',');
            }
            encoded.push_str(&v.to_string());
        }
        self.define_simple_macro("__ftx_preamble_geom", 0, &encoded, span);
    }

    fn restore_preamble_geometry_snapshot(&mut self) {
        let Some(id) = self.interner.lookup("__ftx_preamble_geom") else {
            return;
        };
        let CsBinding::Macro(mid) = self.eqtb.cs(id) else {
            return;
        };
        let body = self.macros.get(mid).body.clone();
        let raw = self.tokens_to_plain_text(&body);
        let nums: Vec<i32> = raw
            .split(',')
            .filter_map(|s| s.trim().parse::<i32>().ok())
            .collect();
        if nums.len() < 17 {
            return;
        }
        let sp = Scaled::from_sp;
        self.eqtb.set_dimen(DimenReg::PDF_PAGE_WIDTH, sp(nums[0]), true);
        self.eqtb.set_dimen(DimenReg::PDF_PAGE_HEIGHT, sp(nums[1]), true);
        self.eqtb.set_dimen(DimenReg::FULL_TEXTWIDTH, sp(nums[2]), true);
        self.eqtb.set_dimen(DimenReg::HSIZE, sp(nums[3]), true);
        self.eqtb.set_dimen(DimenReg::COLUMNWIDTH, sp(nums[4]), true);
        self.eqtb.set_dimen(DimenReg::LATEX_LINEWIDTH, sp(nums[5]), true);
        self.eqtb
            .set_skip(SkipReg::LATEX_HEADWIDTH, GlueSpec::fixed(sp(nums[2])), true);
        self.eqtb.set_dimen(DimenReg::LATEX_FBWIDTH, sp(nums[2]), true);
        self.eqtb.set_dimen(DimenReg::VSIZE, sp(nums[6]), true);
        self.eqtb
            .set_dimen(DimenReg::LATEX_ODDSIDEMARGIN, sp(nums[7]), true);
        self.eqtb
            .set_dimen(DimenReg::LATEX_EVENSIDEMARGIN, sp(nums[8]), true);
        self.eqtb
            .set_dimen(DimenReg::LATEX_TOPMARGIN, sp(nums[9]), true);
        self.eqtb
            .set_dimen(DimenReg::LATEX_HEADHEIGHT, sp(nums[10]), true);
        self.eqtb.set_dimen(DimenReg::LATEX_HEADSEP, sp(nums[11]), true);
        self.eqtb.set_dimen(DimenReg::LATEX_FOOTSKIP, sp(nums[12]), true);
        self.eqtb.set_dimen(DimenReg::COLUMN_SEP, sp(nums[13]), true);
        self.eqtb.set_dimen(DimenReg::HOFFSET, sp(nums[14]), true);
        self.eqtb.set_dimen(DimenReg::VOFFSET, sp(nums[15]), true);
        self.eqtb.set_count(LAYOUT_CLASS_REG, nums[16], true);
    }

    /// Pure-`Eqtb` `\newgeometry{...}` execution inside the document body (never allocates in
    /// `MacroArena`, keeping multi-core Pass-2 shard `MacroId`s 100% deterministic).
    fn apply_in_doc_newgeometry(&mut self, opts_str: &str) {
        let mut lmargin: Option<Scaled> = None;
        let mut rmargin: Option<Scaled> = None;
        let mut tmargin: Option<Scaled> = None;
        let mut bmargin: Option<Scaled> = None;
        let mut hbody: Option<Scaled> = None;
        let mut vbody: Option<Scaled> = None;
        let mut hscale: Option<String> = None;
        let mut vscale: Option<String> = None;
        let mut includehead = false;
        let mut includefoot = false;
        let class_flags = self.eqtb.count(LAYOUT_CLASS_REG);
        let mut twoside = (class_flags & LAYOUT_FLAG_TWOSIDE) != 0;

        let parse_d = |vm: &Self, s: &str| -> Option<Scaled> {
            let clean = s.trim().trim_matches(|c| c == '{' || c == '}').trim();
            if clean.is_empty() || clean == "*" {
                None
            } else {
                Some(vm.parse_dimen_from_str(clean))
            }
        };

        for raw_item in opts_str.split(',') {
            let item = raw_item.trim();
            if item.is_empty() {
                continue;
            }
            if let Some((k_raw, v_raw)) = item.split_once('=') {
                let k = k_raw.trim().to_ascii_lowercase();
                let v = v_raw.trim().trim_matches(|c| c == '{' || c == '}').trim();
                match k.as_str() {
                    "margin" => {
                        if let Some(m) = parse_d(self, v) {
                            lmargin = Some(m);
                            rmargin = Some(m);
                            tmargin = Some(m);
                            bmargin = Some(m);
                        }
                    }
                    "hmargin" => {
                        if let Some(m) = parse_d(self, v) {
                            lmargin = Some(m);
                            rmargin = Some(m);
                        }
                    }
                    "vmargin" => {
                        if let Some(m) = parse_d(self, v) {
                            tmargin = Some(m);
                            bmargin = Some(m);
                        }
                    }
                    "left" | "lmargin" | "inner" => lmargin = parse_d(self, v),
                    "right" | "rmargin" | "outer" => rmargin = parse_d(self, v),
                    "top" | "tmargin" => tmargin = parse_d(self, v),
                    "bottom" | "bmargin" => bmargin = parse_d(self, v),
                    "textwidth" | "width" | "totalwidth" => hbody = parse_d(self, v),
                    "textheight" | "height" | "totalheight" => vbody = parse_d(self, v),
                    "scale" => {
                        hscale = Some(v.to_string());
                        vscale = Some(v.to_string());
                    }
                    "hscale" => hscale = Some(v.to_string()),
                    "vscale" => vscale = Some(v.to_string()),
                    _ => {}
                }
            } else {
                match item.to_ascii_lowercase().as_str() {
                    "includehead" => includehead = true,
                    "includefoot" => includefoot = true,
                    "includeheadfoot" => {
                        includehead = true;
                        includefoot = true;
                    }
                    "twoside" => twoside = true,
                    "oneside" => twoside = false,
                    _ => {}
                }
            }
        }

        let pw = self.eqtb.dimen(DimenReg::PDF_PAGE_WIDTH);
        let ph = self.eqtb.dimen(DimenReg::PDF_PAGE_HEIGHT);
        let hh = self.eqtb.dimen(DimenReg::LATEX_HEADHEIGHT);
        let hs = self.eqtb.dimen(DimenReg::LATEX_HEADSEP);
        let fs = self.eqtb.dimen(DimenReg::LATEX_FOOTSKIP);
        let def_w = self.scale_dimen_by_decimal(pw, hscale.as_deref().unwrap_or("0.7"));
        let def_h = self.scale_dimen_by_decimal(ph, vscale.as_deref().unwrap_or("0.7"));
        let eff_hb = hbody.or_else(|| hscale.as_deref().map(|s| self.scale_dimen_by_decimal(pw, s)));
        let eff_vb = vbody.or_else(|| vscale.as_deref().map(|s| self.scale_dimen_by_decimal(ph, s)));

        let resolve_axis = |layout: Scaled,
                            def_b: Scaled,
                            l_opt: Option<Scaled>,
                            b_opt: Option<Scaled>,
                            r_opt: Option<Scaled>,
                            ratio: (i64, i64)|
         -> (Scaled, Scaled, Scaled) {
            let split_rem = |body: Scaled| -> (Scaled, Scaled) {
                let rem = layout.sp() as i64 - body.sp() as i64;
                let first = (rem / (ratio.0 + ratio.1)) * ratio.0;
                (
                    Scaled::from_sp(first as i32),
                    Scaled::from_sp((rem - first) as i32),
                )
            };
            match (l_opt, b_opt, r_opt) {
                (None, None, None) => {
                    let (a, b) = split_rem(def_b);
                    (def_b, a, b)
                }
                (Some(l), None, Some(r)) | (Some(l), Some(_), Some(r)) => (layout - l - r, l, r),
                (Some(l), Some(w), None) => (w, l, layout - l - w),
                (None, Some(w), Some(r)) => (w, layout - w - r, r),
                (None, Some(w), None) => {
                    let (l, r) = split_rem(w);
                    (w, l, r)
                }
                (Some(l), None, None) => {
                    let r = split_rem(def_b).0;
                    (layout - l - r, l, r)
                }
                (None, None, Some(r)) => {
                    let l = split_rem(def_b).0;
                    (layout - l - r, l, r)
                }
            }
        };

        let dm_h = if twoside { (2i64, 3i64) } else { (1i64, 1i64) };
        let (gm_w, gm_l, gm_r) = resolve_axis(pw, def_w, lmargin, eff_hb, rmargin, dm_h);
        let (gm_h, gm_t, _) = resolve_axis(ph, def_h, tmargin, eff_vb, bmargin, (2, 3));

        let one_in = Scaled::from_sp(4_736_286);
        let textwidth = gm_w.max(Scaled::from_pt_int(72));
        let mut textheight = gm_h;
        let oddsidemargin = gm_l - one_in;
        let evensidemargin = if twoside { gm_r - one_in } else { oddsidemargin };
        let mut topmargin = gm_t - one_in;
        if includehead {
            textheight -= hh + hs;
        } else {
            topmargin -= hh + hs;
        }
        if includefoot {
            textheight -= fs;
        }
        textheight = textheight.max(Scaled::from_pt_int(72));

        let cols = self.eqtb.count(CountReg::COLUMN_COUNT);
        let cs = self.eqtb.dimen(DimenReg::COLUMN_SEP);
        let col_w = if cols >= 2 {
            Scaled::from_sp(((textwidth - cs).sp()).max(1) / 2)
        } else {
            textwidth
        };
        let pt_72_27 = Scaled::from_pt_f64(72.27);
        let hoff = (pt_72_27 + oddsidemargin).max(Scaled::from_pt_int(8));
        let voff = (pt_72_27 + topmargin + hh + hs).max(Scaled::from_pt_int(8));

        self.eqtb.set_dimen(DimenReg::FULL_TEXTWIDTH, textwidth, true);
        self.eqtb.set_dimen(DimenReg::HSIZE, col_w, true);
        self.eqtb.set_dimen(DimenReg::COLUMNWIDTH, col_w, true);
        self.eqtb.set_dimen(DimenReg::LATEX_LINEWIDTH, col_w, true);
        self.eqtb
            .set_skip(SkipReg::LATEX_HEADWIDTH, GlueSpec::fixed(textwidth), true);
        self.eqtb.set_dimen(DimenReg::LATEX_FBWIDTH, textwidth, true);
        self.eqtb.set_dimen(DimenReg::VSIZE, textheight, true);
        self.eqtb
            .set_dimen(DimenReg::LATEX_ODDSIDEMARGIN, oddsidemargin, true);
        self.eqtb
            .set_dimen(DimenReg::LATEX_EVENSIDEMARGIN, evensidemargin, true);
        self.eqtb
            .set_dimen(DimenReg::LATEX_TOPMARGIN, topmargin, true);
        self.eqtb.set_dimen(DimenReg::HOFFSET, hoff, true);
        self.eqtb.set_dimen(DimenReg::VOFFSET, voff, true);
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
                    return Some(self.make_title_command(span));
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
        if self.handle_acm_journal_meta(&name, span) {
            return None;
        }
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
            | "theendnotes" => {}
            "printccsdesc" => {
                self.emit_acm_printccsdesc(span);
            }
            "isbn" | "crdata" | "CopyrightYear" => {
                if !self.handle_acm_journal_meta(&name, span) {
                    let _ = self.try_read_bracket_tokens();
                    let _ = self.read_macro_arg();
                }
            }
            "noaffiliation" => {
                self.record_revtex_noaffiliation(span);
            }
            "alsoaffiliation" => {
                let opt = self.try_read_bracket_tokens();
                let raw = self.read_macro_arg();
                if !self.capture_science_affiliation("alsoaffiliation", opt.clone(), raw.clone(), span) {
                    self.append_affiliation_tokens(opt, raw, span);
                }
            }
            "Author" => {
                let raw = self.read_macro_arg();
                if self.author_text.is_empty() {
                    self.set_or_append_author_tokens(None, raw, None, span);
                }
            }
            "Name" | "AuthorNames" | "affiliations" | "emails" | "Address" => {
                let _ = self.try_read_bracket_tokens();
                let body = self.read_macro_arg();
                if self.in_document || self.in_hmode_hint {
                    self.push_tokens(body);
                }
            }
            "twoauthors" => {
                let mut a1 = self.read_macro_arg();
                let aff1 = self.read_macro_arg();
                let mut a2 = self.read_macro_arg();
                let aff2 = self.read_macro_arg();
                let aff_cs = self.interner.intern("__ferritex_affil_row");
                let and_cs = self.interner.intern("__ferritex_and_col");
                a1.push(Token::new(TokenKind::ControlSeq(aff_cs), span));
                a1.extend(aff1);
                a1.push(Token::new(TokenKind::ControlSeq(and_cs), span));
                a2.push(Token::new(TokenKind::ControlSeq(aff_cs), span));
                a2.extend(aff2);
                a1.extend(a2);
                self.set_or_append_author_tokens(None, a1, None, span);
            }
            "threeauthors" => {
                let aff_cs = self.interner.intern("__ferritex_affil_row");
                let and_cs = self.interner.intern("__ferritex_and_col");
                let mut combined = Vec::new();
                for idx in 0..3 {
                    if idx > 0 {
                        combined.push(Token::new(TokenKind::ControlSeq(and_cs), span));
                    }
                    combined.extend(self.read_macro_arg());
                    combined.push(Token::new(TokenKind::ControlSeq(aff_cs), span));
                    combined.extend(self.read_macro_arg());
                }
                self.set_or_append_author_tokens(None, combined, None, span);
            }
            "fourauthors" => {
                let aff_cs = self.interner.intern("__ferritex_affil_row");
                let and_cs = self.interner.intern("__ferritex_and_col");
                let mut combined = Vec::new();
                for idx in 0..4 {
                    if idx > 0 {
                        combined.push(Token::new(TokenKind::ControlSeq(and_cs), span));
                    }
                    combined.extend(self.read_macro_arg());
                    combined.push(Token::new(TokenKind::ControlSeq(aff_cs), span));
                    combined.extend(self.read_macro_arg());
                }
                self.set_or_append_author_tokens(None, combined, None, span);
            }
            "twoaffiliations" | "icmlsetsymbol" => {
                let _ = self.read_macro_arg();
                let _ = self.read_macro_arg();
            }
            "authorinfo" => {
                let mut aname = self.read_macro_arg();
                let aff = self.read_macro_arg();
                let _email = self.read_macro_arg();
                let aff_cs = self.interner.intern("__ferritex_affil_row");
                aname.push(Token::new(TokenKind::ControlSeq(aff_cs), span));
                aname.extend(aff);
                self.set_or_append_author_tokens(None, aname, Some("\\__ferritex_and_col "), span);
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
                let body = self.read_macro_arg();
                if name != "endnote" && self.in_maketitle_eval() {
                    return self.emit_thanks_in_eval(body, false, span);
                }
                if matches!(name.as_str(), "authornote" | "titlenote" | "subtitlenote")
                    && self.is_acm_or_sigalt_class()
                    && !self.in_local_pkg_or_cls()
                    && !self.acm_maketitle_done()
                {
                    self.record_acm_note(&name, body, span);
                    return None;
                }
                let txt = self.tokens_to_plain_text(&body);
                if self.in_document && (!txt.trim().is_empty() || !body.is_empty()) {
                    let n = self.eqtb.count(CountReg::FOOTNOTE_NO) + 1;
                    self.eqtb.set_count(CountReg::FOOTNOTE_NO, n, true);
                    let fn_sz = Scaled::from_pt_f64(8.0);
                    let rich = self.eval_tokens_to_inlines(body, fn_sz, false, span);
                    self.in_hmode_hint = true;
                    return Some(StomachCommand::Footnote {
                        marker: n.to_string(),
                        inline_superscript: true,
                        text: txt,
                        rich,
                        font_size: fn_sz,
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

    /// Page geometry of the standard classes (`article`, `report`, `book`) via `size10/11/12.clo`.
    pub fn apply_standard_class_geometry(&mut self, twocolumn: bool, twoside: bool) {
        self.apply_standard_clo_geometry(twocolumn, twoside, false);
    }

    /// Switch to two-column mode (`\twocolumn`), preserving any active class or `geometry` box.
    pub fn apply_conference_twocolumn_geometry(&mut self) {
        let flags = self.eqtb.count(LAYOUT_CLASS_REG);
        let cls_kind = flags & 0xFF;
        let custom_geom = (flags & LAYOUT_FLAG_CUSTOM_GEOM) != 0;
        let if_twocol = self.interner.intern("if@twocolumn");
        self.eqtb
            .set_cs(if_twocol, CsBinding::Primitive(PrimId::IfTrue as u16), true);

        if cls_kind != 0 || custom_geom {
            let full_tw = self.eqtb.dimen(DimenReg::FULL_TEXTWIDTH);
            let col_sep = self.eqtb.dimen(DimenReg::COLUMN_SEP);
            let col_w = Scaled::from_sp(((full_tw - col_sep).sp()).max(1) / 2);
            self.eqtb.set_count(CountReg::COLUMN_COUNT, 2, true);
            self.eqtb.set_count(CountReg::FLUSH_BOTTOM, 1, true);
            self.eqtb.set_dimen(DimenReg::HSIZE, col_w, true);
            self.eqtb.set_dimen(DimenReg::COLUMNWIDTH, col_w, true);
            self.eqtb.set_dimen(DimenReg::LATEX_LINEWIDTH, col_w, true);
            return;
        }
        if self.eqtb.count(CountReg::STANDARD_CLASS) != 0 {
            let twoside = (flags & LAYOUT_FLAG_TWOSIDE) != 0;
            self.apply_standard_clo_geometry(true, twoside, false);
            return;
        }

        let pw = self.eqtb.dimen(DimenReg::PDF_PAGE_WIDTH);
        let ph = self.eqtb.dimen(DimenReg::PDF_PAGE_HEIGHT);
        let h_margin = Scaled::from_pt_f64(48.98);
        let v_margin = Scaled::from_pt_f64(54.20);
        let col_sep = Scaled::from_pt_f64(18.0);
        let full_tw = pw - h_margin - h_margin;
        let col_w = Scaled::from_sp((full_tw.sp() - col_sep.sp()) / 2);

        self.eqtb.set_count(CountReg::COLUMN_COUNT, 2, true);
        self.eqtb.set_count(CountReg::FLUSH_BOTTOM, 1, true);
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
        let resolved_name = self.interner.resolve(cs_id).to_string();
        if resolved_name == "__ftx_super_cite_lnk" {
            let fk = self.read_braced_or_word_text();
            let body = self.read_macro_arg();
            return self.emit_hyperlink_with_tokens(
                LinkTarget::InternalDest(format!("cite:{}", fk.trim())),
                body,
                self.hyperref_cfg.cite_rgba,
                self.hyperref_cfg.cite_border_rgba,
                false,
                span,
            );
        }
        let name = {
            let bp = self.bound_prim_name(cs_id);
            if bp.is_empty() || bp != resolved_name {
                resolved_name
            } else {
                bp.to_string()
            }
        };
        let opt_toks = self.try_read_bracket_tokens();
        if let Some(res) = self.handle_science_author_meta(&name, &opt_toks, span) {
            return res;
        }
        let opt_s = opt_toks.as_ref().map(|t| self.tokens_to_plain_text(t));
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
            "IEEEauthorblockN" => {
                let body = self.read_macro_arg();
                if self.in_hmode_hint {
                    let mut seq = vec![Token::new(
                        TokenKind::Char {
                            ch: '\u{1D}',
                            cat: CatCode::Other,
                        },
                        span,
                    )];
                    seq.extend(body);
                    self.push_tokens(seq);
                } else {
                    self.set_or_append_author_tokens(None, body, None, span);
                }
                None
            }
            "IEEEauthorblockA" => {
                let body = self.read_macro_arg();
                if self.in_hmode_hint {
                    let aff_cs = self.interner.intern("__ferritex_affil_row");
                    let mut seq = vec![Token::new(TokenKind::ControlSeq(aff_cs), span)];
                    seq.extend(body);
                    self.push_tokens(seq);
                } else {
                    self.append_affiliation_tokens(opt_toks, body, span);
                }
                None
            }
            "IEEEmembership" => {
                let body = self.read_macro_arg();
                if self.in_hmode_hint {
                    let mut seq = self.tokenize_tex_snippet("\\,\\textit{", span);
                    seq.extend(body);
                    seq.push(Token::new(
                        TokenKind::Char {
                            ch: '}',
                            cat: CatCode::EndGroup,
                        },
                        span,
                    ));
                    self.push_tokens(seq);
                } else {
                    self.append_affiliation_tokens(opt_toks, body, span);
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
                let raw = self.read_macro_arg();
                if !raw.is_empty() {
                    self.set_or_append_author_tokens(opt_toks, raw, None, span);
                }
                None
            }
            "address" | "affil" => {
                let raw = self.read_macro_arg();
                if self.is_revtex_class() && !self.revtex_maketitle_done() {
                    self.append_affiliation_tokens(opt_toks, raw, span);
                } else if self.in_hmode_hint {
                    let mut seq = Self::str_to_other_tokens(" ", span);
                    seq.extend(raw);
                    self.push_tokens(seq);
                } else {
                    self.append_affiliation_tokens(opt_toks, raw, span);
                }
                None
            }
            "institution" | "department" | "streetaddress" | "city" | "state" | "postcode"
            | "country" => {
                let raw = self.read_macro_arg();
                if self.in_hmode_hint {
                    let mut seq = Self::str_to_other_tokens(" ", span);
                    seq.extend(raw);
                    self.push_tokens(seq);
                } else if name == "institution" {
                    self.append_affiliation_tokens(opt_toks, raw, span);
                }
                None
            }
            "subtitle" => {
                let raw = self.read_macro_arg();
                if self.is_acmart_class()
                    && !self.in_local_pkg_or_cls()
                    && !self.acm_maketitle_done()
                {
                    self.record_acm_subtitle(raw, span);
                }
                None
            }
            "authornotemark" => {
                if self.is_acm_or_sigalt_class()
                    && !self.in_local_pkg_or_cls()
                    && !self.acm_maketitle_done()
                {
                    self.record_acm_authornotemark(opt_toks, span);
                }
                None
            }
            "eaddf" => {
                let email = self.read_verbatim_url_arg(false);
                if self.is_acm_or_sigalt_class() {
                    self.record_acm_email(&email, span);
                }
                None
            }
            _ => {
                let _ = self.read_macro_arg();
                None
            }
        }
    }

    /// `dispatch_primitive` for `PrimId::Affiliation` (`\affiliation`, `\altaffiliation`,
    /// `\collaboration`, `\email`, `\homepage`, `\thanks`, `\institute`, `\keywords`, `\ccsdesc`).
    pub(in crate::vm) fn prim_affiliation(
        &mut self,
        cs_id: CsId,
        span: SourceSpan,
    ) -> Option<StomachCommand> {
        let cname = self.interner.resolve(cs_id).to_string();
        let opt = self.try_read_bracket_tokens();
        match cname.as_str() {
            "ccsdesc" => {
                let raw = self.read_macro_arg();
                if self.is_acm_or_sigalt_class() && !self.in_local_pkg_or_cls() {
                    self.record_acm_ccsdesc(opt, raw, span);
                }
            }
            "keywords" => {
                let raw = self.read_macro_arg();
                if self.is_acm_or_sigalt_class() && !self.in_local_pkg_or_cls() {
                    self.record_acm_keywords(raw, span);
                } else if !self.handle_conf_keywords_cmd(raw.clone(), span) {
                    let _ = self.capture_science_affiliation("keywords", opt, raw, span);
                }
            }
            "thanks" => {
                let body = self.read_macro_arg();
                if self.in_maketitle_eval() {
                    let suppress_mark = matches!(self.conf_cls_kind(), 22 | 23)
                        || (self.eqtb.count(LAYOUT_CLASS_REG) & 0xFF) == 1;
                    return self.emit_thanks_in_eval(body, suppress_mark, span);
                }
                if self.is_revtex_class()
                    && !self.in_local_pkg_or_cls()
                    && !self.revtex_maketitle_done()
                {
                    self.append_revtex_author_note(None, body, span);
                    return None;
                }
                if self.is_acmart_class()
                    && !self.in_local_pkg_or_cls()
                    && !self.acm_maketitle_done()
                {
                    self.record_acm_note("thanks", body, span);
                    return None;
                }
                let txt = self.tokens_to_plain_text(&body);
                if self.in_document && (!txt.trim().is_empty() || !body.is_empty()) {
                    let fn_sz = Scaled::from_pt_f64((self.base_font_pt - 2.0).max(7.0));
                    let rich = self.eval_tokens_to_inlines(body, fn_sz, false, span);
                    self.in_hmode_hint = true;
                    return Some(StomachCommand::Footnote {
                        marker: String::from("*"),
                        inline_superscript: true,
                        text: txt.trim().to_string(),
                        rich,
                        font_size: fn_sz,
                        span,
                    });
                }
            }
            "affiliation" | "institute" => {
                let raw = self.read_macro_arg();
                if !self.capture_science_affiliation(&cname, opt.clone(), raw.clone(), span) {
                    self.append_affiliation_tokens(opt, raw, span);
                }
            }
            "collaboration" => {
                let raw = self.read_macro_arg();
                self.record_collaboration_tokens(raw, span);
            }
            "altaffiliation" => {
                let raw = self.read_macro_arg();
                if !self.capture_science_affiliation("altaffiliation", opt.clone(), raw.clone(), span)
                    && self.is_revtex_class()
                    && !self.in_local_pkg_or_cls()
                    && !self.revtex_maketitle_done()
                {
                    self.append_revtex_author_note(opt, raw, span);
                } else if self.is_acmart_class()
                    && !self.in_local_pkg_or_cls()
                    && !self.acm_maketitle_done()
                {
                    self.record_acm_note("authornote", raw, span);
                }
            }
            "email" | "homepage" => {
                let raw_url = self.read_verbatim_url_arg(false);
                if cname == "email"
                    && (self.handle_conf_email(&raw_url, span)
                        || self.capture_science_email(&raw_url, span))
                {
                    return None;
                }
                if self.is_revtex_class()
                    && !self.in_local_pkg_or_cls()
                    && !self.revtex_maketitle_done()
                {
                    let trimmed = raw_url.trim();
                    if !trimmed.is_empty() {
                        let url_toks = self.url_str_to_roman_tokens(trimmed, span);
                        self.append_revtex_author_note(opt, url_toks, span);
                    }
                } else if cname == "email"
                    && self.is_acm_or_sigalt_class()
                    && !self.in_local_pkg_or_cls()
                    && !self.acm_maketitle_done()
                {
                    self.record_acm_email(&raw_url, span);
                }
            }
            _ => {
                let _ = self.read_macro_arg();
            }
        }
        None
    }
}
