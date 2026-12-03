//! Larger TeX-primitive commands (`\let`, `\chardef` and friends, `\font`, rules, `\read`/`\write`, pdfTeX images and links) and register allocation.

use super::*;

impl<'a> TexVm<'a> {
    /// `dispatch_primitive` for `PrimId::Let`.
    pub(in crate::vm) fn prim_let(&mut self) -> Option<StomachCommand> {
        let global = self.take_global_flag();
        let mut target = None;
        while let Some(lhs) = self.next_raw_token() {
            if matches!(
                lhs.kind,
                TokenKind::Char {
                    cat: CatCode::Space,
                    ..
                }
            ) {
                continue;
            }
            target = self.token_to_definable_cs(lhs);
            break;
        }
        if let Some(target_id) = target {
            // Optional `=` + at most one optional space
            let mut saw_eq = false;
            while let Some(rhs) = self.next_raw_token() {
                match rhs.kind {
                    TokenKind::Char {
                        cat: CatCode::Space,
                        ..
                    } if !saw_eq => continue,
                    // tex.web §1221: only an `=` of category 12 is the optional equals.
                    TokenKind::Char {
                        ch: '=',
                        cat: CatCode::Other,
                    } if !saw_eq => {
                        saw_eq = true;
                        // Optional single space after `=`
                        if let Some(after_eq) = self.next_raw_token() {
                            if !matches!(
                                after_eq.kind,
                                TokenKind::Char {
                                    cat: CatCode::Space,
                                    ..
                                }
                            ) {
                                self.assign_let_target(target_id, after_eq, global);
                                break;
                            }
                        }
                        continue;
                    }
                    _ => {
                        self.assign_let_target(target_id, rhs, global);
                        break;
                    }
                }
            }
        }
        self.flush_after_assignment();
        None
    }

    /// `dispatch_primitive` for `PrimId::CharDef`, `PrimId::MathCharDef`, `PrimId::CountDef`, `PrimId::DimenDef`, `PrimId::SkipDef`, `PrimId::MuskipDef`, `PrimId::ToksDef`.
    pub(in crate::vm) fn prim_char_def(&mut self, prim: PrimId) -> Option<StomachCommand> {
        let global = self.take_global_flag();
        let mut target = None;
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
            target = self.token_to_definable_cs(tok);
            break;
        }
        // §1224 shorthand_def: scan_char_num, scan_fifteen_bit_int or scan_register_num
        self.scan_optional_equals();
        let num = match prim {
            PrimId::CharDef => self.scan_char_num() as u16,
            PrimId::MathCharDef => self.scan_fifteen_bit_int() as u16,
            _ => reg_slot(self.scan_register_num()) as u16,
        };
        if let Some(id) = target {
            let b = match prim {
                PrimId::CharDef => CsBinding::CharDef(num),
                PrimId::MathCharDef => CsBinding::MathCharDef(num),
                PrimId::CountDef => CsBinding::CountDef(num),
                PrimId::DimenDef => CsBinding::DimenDef(num),
                PrimId::SkipDef => CsBinding::SkipDef(num),
                PrimId::MuskipDef => CsBinding::MuskipDef(num),
                _ => CsBinding::ToksDef(num),
            };
            self.eqtb.set_cs(id, b, global);
        }
        self.flush_after_assignment();
        None
    }

    /// `dispatch_primitive` for `PrimId::Catcode`, `PrimId::Mathcode`, `PrimId::Delcode`, `PrimId::Sfcode`, `PrimId::Lccode`, `PrimId::Uccode`.
    pub(in crate::vm) fn prim_catcode(&mut self, prim: PrimId, span: SourceSpan) -> Option<StomachCommand> {
        // §1232 def_code: scan_char_num, optional equals, scan_int, range check
        let global = self.take_global_flag();
        let ch_idx = self.scan_char_num();
        self.scan_optional_equals();
        let mut val = self.read_integer();
        let max = match prim {
            PrimId::Catcode => 15,
            PrimId::Mathcode => 0x8000,
            PrimId::Sfcode => 0x7fff,
            PrimId::Delcode => 0xff_ffff,
            _ => 255,
        };
        if (val < 0 && prim != PrimId::Delcode) || val > max {
            let msg = if prim == PrimId::Delcode {
                format!("Invalid code ({val}), should be at most {max}")
            } else {
                format!("Invalid code ({val}), should be in the range 0..{max}")
            };
            self.report(Severity::Error, span, msg);
            val = 0;
        }
        match prim {
            PrimId::Catcode => {
                if let Some(cat) = CatCode::from_u8(val as u8) {
                    self.eqtb.set_catcode((ch_idx as u8) as char, cat, global);
                }
            }
            PrimId::Mathcode => self.eqtb.set_code(CodeTable::MathCode, ch_idx, val, global),
            PrimId::Delcode => self.eqtb.set_code(CodeTable::DelCode, ch_idx, val, global),
            PrimId::Sfcode => self.eqtb.set_code(CodeTable::SfCode, ch_idx, val, global),
            PrimId::Lccode => self.eqtb.set_code(CodeTable::LcCode, ch_idx, val, global),
            PrimId::Uccode => self.eqtb.set_code(CodeTable::UcCode, ch_idx, val, global),
            _ => {}
        }
        self.flush_after_assignment();
        None
    }

    /// `dispatch_primitive` for `PrimId::Font`.
    pub(in crate::vm) fn prim_font(&mut self) -> Option<StomachCommand> {
        let global = self.take_global_flag();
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
        self.consume_optional_equals();
        let tfm_name = self.read_input_filename();
        let mut at_size_opt = None;
        let mut scaled_opt = None;
        if self.try_consume_keyword("at") {
            at_size_opt = Some(self.read_stream_dimen());
        } else if self.try_consume_keyword("scaled") {
            scaled_opt = Some(self.read_integer());
        }
        let (slot, _) =
            self.fonts
                .declare_font(&tfm_name, at_size_opt, scaled_opt, self.vfs);
        // §576: a new font gets \defaulthyphenchar and \defaultskewchar.
        let hc = self.eqtb.count(CountReg::DEFAULT_HYPHEN_CHAR);
        let sc = self.eqtb.count(CountReg::DEFAULT_SKEW_CHAR);
        self.fonts.set_hyphenchar(slot, hc);
        self.fonts.set_skewchar(slot, sc);
        if let Some(id) = target_cs {
            let name = self.interner.resolve(id).to_string();
            self.fonts.set_id_text(slot, &name);
            self.eqtb.set_cs(id, CsBinding::FontDef(slot), global);
        }
        self.flush_after_assignment();
        None
    }

    /// `dispatch_primitive` for `PrimId::Hrule`, `PrimId::Vrule`.
    pub(in crate::vm) fn prim_hrule(&mut self, prim: PrimId, cs_id: CsId, span: SourceSpan) -> Option<StomachCommand> {
        let name = self.interner.resolve(cs_id).to_string();
        let is_booktabs = matches!(name.as_str(), "toprule" | "midrule" | "bottomrule" | "hline");
        if is_booktabs {
            if matches!(name.as_str(), "toprule" | "midrule" | "bottomrule") {
                let _ = self.try_read_bracket_tokens();
            }
            let (h, before, after) = match name.as_str() {
                "toprule" | "bottomrule" => (
                    Scaled::from_pt_f64(0.8),
                    Scaled::from_pt_f64(3.0),
                    Scaled::from_pt_f64(3.0),
                ),
                "midrule" => (
                    Scaled::from_pt_f64(0.5),
                    Scaled::from_pt_f64(2.5),
                    Scaled::from_pt_f64(2.5),
                ),
                _ => (
                    Scaled::from_pt_f64(0.4),
                    Scaled::from_pt_f64(2.0),
                    Scaled::from_pt_f64(2.0),
                ),
            };
            self.in_hmode_hint = false;
            return Some(StomachCommand::HRule {
                height: h,
                width_opt: None,
                vspace_before: before,
                vspace_after: after,
                span,
            });
        }

        // Parse optional TeX82 `width <dimen>`, `height <dimen>`, `depth <dimen>` in any order!
        let (w_opt, h_opt, d_opt) = self.read_rule_dimensions();
        if prim == PrimId::Vrule {
            self.in_hmode_hint = true;
            Some(StomachCommand::InlineRule {
                width: w_opt.unwrap_or_else(|| Scaled::from_pt_f64(0.4)),
                height: h_opt.unwrap_or_else(|| Scaled::from_pt_f64(8.0)),
                depth: d_opt.unwrap_or_else(|| Scaled::from_pt_f64(2.0)),
                color_rgba: self.eqtb.color_rgba(),
                span,
            })
        } else {
            self.in_hmode_hint = false;
            // Inside a `\vbox` the rule is exactly what TeX puts there.
            let pad = if self.box_nest.last().is_some_and(|b| b.kind != BoxKind::H) {
                Scaled::ZERO
            } else {
                Scaled::from_pt_f64(1.0)
            };
            Some(StomachCommand::HRule {
                height: h_opt.unwrap_or_else(|| Scaled::from_pt_f64(0.4))
                    + d_opt.unwrap_or(Scaled::ZERO),
                width_opt: w_opt,
                vspace_before: pad,
                vspace_after: pad,
                span,
            })
        }
    }

    /// `dispatch_primitive` for `PrimId::Write`.
    pub(in crate::vm) fn prim_write(&mut self) -> Option<StomachCommand> {
        // tex.web §1352: the text is scanned without expansion (scan_toks(false, false))
        // and expanded when written (§1371 write_out); writes are all immediate here.
        let stream = self.read_integer();
        let raw = self.scan_general_text();
        let exp = self.expand_token_vec(raw);
        let written = self.tokens_to_write_string(&exp);
        let open_file = if (0..=15).contains(&stream) {
            self.open_out[stream as usize].clone()
        } else {
            None
        };
        if let Some(fname) = open_file {
            let entry = self.scratch_files.entry(fname).or_default();
            for ln in written.split('\n') {
                entry.push(ln.to_string());
            }
            if written.ends_with('\n') && entry.last().map_or(false, |s| s.is_empty()) {
                entry.pop();
            }
        } else {
            // TeX §1370: negative streams go to the log only; streams above 15 and
            // unopened streams go to the terminal and the log.
            let sel = if stream < 0 {
                Selector::LogOnly
            } else {
                Selector::TermAndLog
            };
            self.transcript.write_line(sel, &written);
        }
        None
    }

    /// `dispatch_primitive` for `PrimId::Read`, `PrimId::ReadLine`.
    pub(in crate::vm) fn prim_read(&mut self, prim: PrimId, span: SourceSpan) -> Option<StomachCommand> {
        let global = self.take_global_flag();
        let stream = self.read_integer();
        let _ = self.try_consume_keyword("to");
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
        if let Some(cs_target) = target_cs {
            let body = self.read_toks(stream, prim == PrimId::ReadLine, span);
            let mid = self.macros.alloc(MacroDef {
                name: cs_target,
                param_count: 0,
                prefix_tokens: Vec::new(),
                param_delimiters: Vec::new(),
                optional_default: None,
                long: false,
                outer: false,
                protected: false,
                body,
            });
            self.eqtb.set_cs(cs_target, CsBinding::Macro(mid), global);
            self.maybe_collect_macros();
        }
        self.flush_after_assignment();
        None
    }

    /// `dispatch_primitive` for `PrimId::PdfXImage`.
    pub(in crate::vm) fn prim_pdf_x_image(&mut self, span: SourceSpan) -> Option<StomachCommand> {
        let mut req_w: Option<Scaled> = None;
        let mut req_h: Option<Scaled> = None;
        let mut page_num = 1u32;
        loop {
            if self.try_consume_keyword("width") {
                req_w = Some(self.read_stream_dimen());
            } else if self.try_consume_keyword("height") {
                req_h = Some(self.read_stream_dimen());
            } else if self.try_consume_keyword("depth") {
                let _ = self.read_stream_dimen();
            } else if self.try_consume_keyword("page") {
                page_num = self.read_integer().max(1) as u32;
            } else if self.try_consume_keyword("attr")
                || self.try_consume_keyword("colorspace")
                || self.try_consume_keyword("mediabox")
                || self.try_consume_keyword("cropbox")
            {
                if self.peek_is_begin_group() {
                    let _ = self.read_general_box_group();
                }
            } else {
                break;
            }
        }
        let raw_path = self.read_expanded_general_string();
        let (resolved_path, nat_w, nat_h, total_pages) =
            self.resolve_and_measure_graphic(&raw_path, span);
        let (w, h) = Self::compute_scaled_dimensions(nat_w, nat_h, req_w, req_h, 1.0, false);
        self.ximages.push(XImageRecord {
            asset_path: resolved_path,
            width: w,
            height: h,
            page_num,
            total_pages,
        });
        let idx = self.ximages.len() as i32;
        self.eqtb.set_count(CountReg::PDF_LAST_XIMAGE, idx, true);
        self.eqtb
            .set_count(CountReg::PDF_LAST_XIMAGE_PAGES, total_pages as i32, true);
        None
    }

    /// `dispatch_primitive` for `PrimId::PdfRefXImage`.
    pub(in crate::vm) fn prim_pdf_ref_x_image(&mut self, span: SourceSpan) -> Option<StomachCommand> {
        let idx = self.read_integer().max(1) as usize;
        if let Some(rec) = self.ximages.get(idx - 1).cloned() {
            let memo_key = det_hash128(&(
                "pdfrefximage",
                &rec.asset_path,
                rec.width.sp(),
                rec.height.sp(),
                rec.page_num,
            ));
            self.in_hmode_hint = true;
            if rec.asset_path.starts_with("__eps__:") {
                return Some(StomachCommand::TikzDiagram {
                    diagram: CompiledTikzDiagram {
                        width: rec.width,
                        height: rec.height,
                        ops: Vec::new(),
                        labels: Vec::new(),
                    },
                    evaluated_labels: Vec::new(),
                    memo_key,
                    span,
                });
            }
            return Some(StomachCommand::IncludeImage {
                asset_path: rec.asset_path,
                width: rec.width,
                height: rec.height,
                page_num: rec.page_num,
                angle_milli_deg: 0,
                memo_key,
                span,
            });
        }
        None
    }

    /// `dispatch_primitive` for `PrimId::PdfStartLink`.
    pub(in crate::vm) fn prim_pdf_start_link(&mut self, span: SourceSpan) -> Option<StomachCommand> {
        loop {
            if self.try_consume_keyword("width")
                || self.try_consume_keyword("height")
                || self.try_consume_keyword("depth")
            {
                let _ = self.read_stream_dimen();
            } else if self.try_consume_keyword("attr") {
                let _ = self.read_expanded_general_string();
            } else {
                break;
            }
        }
        let target = if self.try_consume_keyword("user") {
            let dict = self.read_expanded_general_string();
            if let Some(u_idx) = dict.find("/URI") {
                let after = &dict[u_idx + 4..];
                let url = after
                    .split_once('(')
                    .and_then(|(_, r)| r.split_once(')'))
                    .map(|(u, _)| u.to_string())
                    .unwrap_or_default();
                LinkTarget::ExternalUrl(url)
            } else {
                LinkTarget::InternalDest(String::from("top"))
            }
        } else {
            let _ = self.try_consume_keyword("goto");
            if self.try_consume_keyword("name") {
                LinkTarget::InternalDest(self.read_expanded_general_string())
            } else if self.try_consume_keyword("num") {
                LinkTarget::InternalDest(format!("num:{}", self.read_integer()))
            } else {
                LinkTarget::InternalDest(String::from("top"))
            }
        };
        Some(StomachCommand::StartLink {
            target,
            border_rgba: Some(self.hyperref_cfg.link_rgba),
            span,
        })
    }

    pub(in crate::vm) fn alloc_general_user_reg(&mut self) -> usize {
        let raw = self.eqtb.count(CountReg::NEXT_ALLOC_REG);
        let cur = (raw & 0xFFFF).clamp(3500, 3869);
        let next = (cur + 1).min(3869);
        let updated = (raw & !0xFFFF) | (next & 0xFFFF);
        self.eqtb.set_count(CountReg::NEXT_ALLOC_REG, updated, true);
        cur as usize
    }

    pub(in crate::vm) fn read_definable_cs_arg(&mut self) -> Option<CsId> {
        let toks = self.read_macro_arg();
        for t in toks {
            if let Some(id) = self.token_to_definable_cs(t) {
                return Some(id);
            }
        }
        None
    }

    pub(in crate::vm) fn handle_alloc_reg(&mut self, cs_id: CsId) -> Option<StomachCommand> {
        let name = self.bound_prim_name(cs_id).to_string();
        let _ = self.take_global_flag();
        let Some(target_id) = self.read_definable_cs_arg() else {
            return None;
        };
        match name.as_str() {
            "newhelp" => {
                let help_toks = self.read_macro_arg();
                let slot = self.alloc_general_user_reg();
                self.eqtb.set_cs(target_id, CsBinding::ToksDef(slot as u16), true);
                self.eqtb
                    .set_toks(slot, Some(Arc::new(help_toks)), true);
            }
            "newcount" => {
                let slot = self.alloc_general_user_reg();
                self.eqtb.set_cs(target_id, CsBinding::CountDef(slot as u16), true);
                self.eqtb.set_count(slot, 0, true);
            }
            "newdimen" => {
                let slot = self.alloc_general_user_reg();
                self.eqtb.set_cs(target_id, CsBinding::DimenDef(slot as u16), true);
                self.eqtb.set_dimen(slot, Scaled::ZERO, true);
            }
            "newskip" => {
                let slot = self.alloc_general_user_reg();
                self.eqtb.set_cs(target_id, CsBinding::SkipDef(slot as u16), true);
                self.eqtb.set_skip(slot, GlueSpec::ZERO, true);
            }
            "newmuskip" => {
                let slot = self.alloc_general_user_reg();
                self.eqtb.set_cs(target_id, CsBinding::MuskipDef(slot as u16), true);
                self.eqtb.set_muskip(slot, GlueSpec::ZERO, true);
            }
            "newtoks" => {
                let slot = self.alloc_general_user_reg();
                self.eqtb.set_cs(target_id, CsBinding::ToksDef(slot as u16), true);
                self.eqtb.set_toks(slot, None, true);
            }
            "newbox" => {
                let slot = self.alloc_general_user_reg();
                self.eqtb.set_cs(target_id, CsBinding::CharDef(slot as u16), true);
                self.eqtb.replace_box_reg_in_place(slot, None);
            }
            "newread" => {
                let raw = self.eqtb.count(CountReg::NEXT_ALLOC_REG);
                let seq = (raw >> 16) & 0xF;
                let stream = (1 + (seq % 15)) as u16;
                let updated = (raw & !(0xF << 16)) | (((seq + 1) & 0xF) << 16);
                self.eqtb.set_count(CountReg::NEXT_ALLOC_REG, updated, true);
                self.eqtb.set_cs(target_id, CsBinding::CharDef(stream), true);
            }
            "newwrite" => {
                let raw = self.eqtb.count(CountReg::NEXT_ALLOC_REG);
                let seq = (raw >> 20) & 0xF;
                let stream = (1 + (seq % 15)) as u16;
                let updated = (raw & !(0xF << 20)) | (((seq + 1) & 0xF) << 20);
                self.eqtb.set_count(CountReg::NEXT_ALLOC_REG, updated, true);
                self.eqtb.set_cs(target_id, CsBinding::CharDef(stream), true);
            }
            "newfam" => {
                let raw = self.eqtb.count(CountReg::NEXT_ALLOC_REG);
                let seq = (raw >> 24) & 0xF;
                let fam_no = (4 + (seq % 12)) as u16;
                let updated = (raw & !(0xF << 24)) | (((seq + 1) & 0xF) << 24);
                self.eqtb.set_count(CountReg::NEXT_ALLOC_REG, updated, true);
                self.eqtb.set_cs(target_id, CsBinding::CharDef(fam_no), true);
            }
            "newinsert" => {
                let raw = self.eqtb.count(CountReg::NEXT_ALLOC_REG);
                let seq = (raw >> 28) & 0x7;
                let ins_no = (240 - seq) as usize;
                let updated = (raw & !(0x7 << 28)) | (((seq + 1) & 0x7) << 28);
                self.eqtb.set_count(CountReg::NEXT_ALLOC_REG, updated, true);
                self.eqtb.set_cs(target_id, CsBinding::CharDef(ins_no as u16), true);
                self.eqtb.set_count(ins_no, 1000, true);
                self.eqtb.set_dimen(ins_no, Scaled::MAX_DIMEN, true);
                self.eqtb.set_skip(ins_no, GlueSpec::ZERO, true);
            }
            _ => {}
        }
        self.flush_after_assignment();
        None
    }

    pub(in crate::vm) fn handle_plain_glue_break(&mut self, cs_id: CsId, span: SourceSpan) -> Option<StomachCommand> {
        let name = self.bound_prim_name(cs_id).to_string();
        match name.as_str() {
            "break" | "nobreak" | "allowbreak" | "goodbreak" | "filbreak" => {
                let p = match name.as_str() {
                    "break" => -10_000,
                    "nobreak" => 10_000,
                    "allowbreak" => 0,
                    "goodbreak" => -500,
                    _ => -200,
                };
                if self.in_hmode_hint && name != "filbreak" {
                    Some(StomachCommand::HPenalty { penalty: p })
                } else if p <= -10_000 {
                    let (safe_offset, line) = self.current_safe_main_cursor();
                    Some(StomachCommand::NewPage {
                        clear_page: false,
                        safe_offset,
                        line,
                    })
                } else {
                    let (safe_offset, line) = self.current_safe_main_cursor();
                    Some(StomachCommand::VPenalty {
                        penalty: p,
                        safe_offset,
                        line,
                    })
                }
            }
            "smallbreak" | "medbreak" | "bigbreak" => {
                self.in_hmode_hint = false;
                let g = match name.as_str() {
                    "smallbreak" => self.eqtb.skip(SkipReg::LATEX_SMALLSKIP_AMOUNT),
                    "medbreak" => self.eqtb.skip(SkipReg::LATEX_MEDSKIP_AMOUNT),
                    _ => self.eqtb.skip(SkipReg::LATEX_BIGSKIP_AMOUNT),
                };
                let (safe_offset, line) = self.current_safe_main_cursor();
                Some(StomachCommand::VSkip {
                    glue: g,
                    star: false,
                    span,
                    safe_offset,
                    line,
                })
            }
            "eject" | "supereject" => {
                self.in_hmode_hint = false;
                let (safe_offset, line) = self.current_safe_main_cursor();
                Some(StomachCommand::NewPage {
                    clear_page: name == "supereject",
                    safe_offset,
                    line,
                })
            }
            "bye" => Some(StomachCommand::EndDocument),
            "offinterlineskip" | "nointerlineskip" | "normalbaselines" => None,
            "enskip" => {
                let q = self.fonts.em_quad(self.eqtb.font());
                Some(StomachCommand::HSkip {
                    glue: GlueSpec::fixed(Scaled::from_sp(q.sp() / 2)),
                    span,
                })
            }
            "thinspace" => Some(StomachCommand::HSkip {
                glue: GlueSpec::fixed(Scaled::from_pt_f64(1.6667)),
                span,
            }),
            "negthinspace" => Some(StomachCommand::HSkip {
                glue: GlueSpec::fixed(Scaled::from_pt_f64(-1.6667)),
                span,
            }),
            "medspace" => Some(StomachCommand::HSkip {
                glue: GlueSpec::fixed(Scaled::from_pt_f64(2.2222)),
                span,
            }),
            "thickspace" => Some(StomachCommand::HSkip {
                glue: GlueSpec::fixed(Scaled::from_pt_f64(2.7778)),
                span,
            }),
            "negmedspace" => Some(StomachCommand::HSkip {
                glue: GlueSpec::fixed(Scaled::from_pt_f64(-2.2222)),
                span,
            }),
            "negthickspace" => Some(StomachCommand::HSkip {
                glue: GlueSpec::fixed(Scaled::from_pt_f64(-2.7778)),
                span,
            }),
            "mspace" => {
                let spec = self.read_braced_or_word_text();
                let num_s = spec.trim().trim_end_matches("mu").trim();
                let mu = num_s.parse::<f64>().unwrap_or(0.0);
                let em_sp = self.fonts.em_quad(self.eqtb.font()).sp() as f64;
                let w = Scaled::from_sp(((em_sp / 18.0) * mu).round() as i32);
                Some(StomachCommand::HSkip {
                    glue: GlueSpec::fixed(w),
                    span,
                })
            }
            "hglue" => {
                let g = self.read_stream_glue();
                Some(StomachCommand::HSkip { glue: g, span })
            }
            "vglue" | "topglue" => {
                let g = self.read_stream_glue();
                let (safe_offset, line) = self.current_safe_main_cursor();
                Some(StomachCommand::VSkip {
                    glue: g,
                    star: true,
                    span,
                    safe_offset,
                    line,
                })
            }
            "openup" => {
                let d = self.read_stream_dimen();
                let mut cur = self.eqtb.skip(SkipReg::BASELINESKIP);
                cur.width += d;
                self.eqtb.set_skip(SkipReg::BASELINESKIP, cur, false);
                None
            }
            "settowidth" | "settoheight" | "settodepth" => {
                let target_toks = self.read_macro_arg();
                let text_toks = self.read_macro_arg();
                let exp = self.expand_token_vec(text_toks);
                let plain = self.tokens_to_plain_text(&exp);
                let em = self.fonts.em_quad(self.eqtb.font()).sp();
                let measured = if plain.is_empty() {
                    Scaled::ZERO
                } else {
                    match name.as_str() {
                        "settowidth" => {
                            let n_chars = plain.chars().count().min(200) as i32;
                            Scaled::from_sp((em / 2).saturating_mul(n_chars))
                        }
                        "settoheight" => Scaled::from_sp((em * 7) / 10),
                        _ => Scaled::from_sp(em / 5),
                    }
                };
                for t in target_toks {
                    if let TokenKind::ControlSeq(id) = t.kind {
                        match self.eqtb.cs(id) {
                            CsBinding::DimenDef(idx) => {
                                self.eqtb.set_dimen(idx as usize, measured, false);
                            }
                            CsBinding::SkipDef(idx) => {
                                self.eqtb
                                    .set_skip(idx as usize, GlueSpec::fixed(measured), false);
                            }
                            _ => {}
                        }
                    }
                }
                None
            }
            _ => None,
        }
    }

    pub(in crate::vm) fn assign_let_target(&mut self, target_id: CsId, rhs: Token, global: bool) {
        match rhs.kind {
            TokenKind::ControlSeq(src) => {
                let b = self.eqtb.cs(src);
                self.eqtb.set_cs(target_id, b, global);
            }
            TokenKind::Char {
                ch,
                cat: CatCode::Active,
            } => {
                // An active character is a control sequence: an undefined one makes the
                // target undefined too.
                let aid = self.interner.intern_active(ch);
                let b = self.eqtb.cs(aid);
                self.eqtb.set_cs(target_id, b, global);
            }
            TokenKind::Char { ch, cat } => {
                self.eqtb
                    .set_cs(target_id, CsBinding::LetChar(ch, cat), global);
            }
            _ => {}
        }
    }

    /// `\advance`, `\multiply`, `\divide` (§1236–§1240).
    pub(in crate::vm) fn handle_arithmetic_op(&mut self, op: PrimId, global: bool) {
        self.do_register_command(op, global);
    }

    pub(in crate::vm) fn read_rule_dimensions(&mut self) -> (Option<Scaled>, Option<Scaled>, Option<Scaled>) {
        let mut w = None;
        let mut h = None;
        let mut d = None;
        loop {
            if self.try_consume_keyword("width") {
                w = Some(self.read_stream_dimen());
            } else if self.try_consume_keyword("height") {
                h = Some(self.read_stream_dimen());
            } else if self.try_consume_keyword("depth") {
                d = Some(self.read_stream_dimen());
            } else {
                break;
            }
        }
        (w, h, d)
    }
}
