//! `StomachBuilder::process_command`: what each `StomachCommand` does to the lists being built.

use super::*;

impl StomachBuilder {
    /// No paragraph, float, sub-figure, link, spanning header or outline in progress: the
    /// state a checkpoint restores (`PageCarryover`) is then complete. Checkpoints taken
    /// elsewhere lost the half-built paragraph (e.g. a list item or theorem head that
    /// straddles a page break).
    pub(in crate::engine) fn at_safe_point(&self) -> bool {
        self.hlist.is_empty()
            && self.char_run.is_empty()
            && self.float_stack.is_empty()
            && self.pending_after_par_floats.is_empty()
            && self.subfig_stack.is_empty()
            && self.active_link.is_none()
            && self.pending_outlines.is_empty()
            && !self.in_spanning_header
            && !self.in_ieee_table_caption
            && self.saved_caption_centering.is_none()
            && self.saved_abstract_centering.is_none()
            && self.deferred_abstract_ctx.is_none()
            && self.deferred_abstract_vitems.is_empty()
            && self.deferred_teaser_vitems.is_empty()
            && self.box_stack.is_empty()
    }

    pub(in crate::engine) fn new(base_shipped_count: usize) -> Self {
        Self {
            base_shipped_count,
            shipped_pages: Vec::new(),
            shipped_since_last_check: 0,
            memo_hits: 0,
            carryover: PageCarryover::default(),
            hlist: Vec::with_capacity(256),
            char_run: Vec::with_capacity(32),
            char_run_font: FontKey::default(),
            saved_caption_centering: None,
            saved_abstract_centering: None,
            caption_start_vitems_len: None,
            in_ieee_table_caption: false,
            in_spanning_header: false,
            pending_outlines: Vec::new(),
            active_link: None,
            subfig_stack: Vec::new(),
            float_stack: Vec::new(),
            pending_after_par_floats: Vec::new(),
            deferred_abstract_ctx: None,
            deferred_abstract_vitems: Vec::new(),
            deferred_teaser_vitems: Vec::new(),
            box_stack: Vec::new(),
            tex_mode: false,
            pending_writes: Vec::new(),
        }
    }

    pub(in crate::engine) fn from_carryover(base_shipped_count: usize, carryover: PageCarryover) -> Self {
        Self {
            base_shipped_count,
            shipped_pages: Vec::new(),
            shipped_since_last_check: 0,
            memo_hits: 0,
            carryover,
            hlist: Vec::with_capacity(256),
            char_run: Vec::with_capacity(32),
            char_run_font: FontKey::default(),
            saved_caption_centering: None,
            saved_abstract_centering: None,
            caption_start_vitems_len: None,
            in_ieee_table_caption: false,
            in_spanning_header: false,
            pending_outlines: Vec::new(),
            active_link: None,
            subfig_stack: Vec::new(),
            float_stack: Vec::new(),
            pending_after_par_floats: Vec::new(),
            deferred_abstract_ctx: None,
            deferred_abstract_vitems: Vec::new(),
            deferred_teaser_vitems: Vec::new(),
            box_stack: Vec::new(),
            tex_mode: false,
            pending_writes: Vec::new(),
        }
    }

    #[inline]
    pub(in crate::engine) fn total_shipped_count(&self) -> usize {
        self.base_shipped_count + self.shipped_pages.len()
    }

    pub(in crate::engine) fn process_command(
        &mut self,
        cmd: StomachCommand,
        eqtb: &mut Eqtb,
        fonts: &FontSystem,
        hyphen: &HyphenationDict,
        box_memo: &mut HashMap<u128, LayoutBox>,
    ) {
        self.tex_mode = eqtb.count(CountReg::TEX_OUTPUT_ROUTINE) != 0;
        if self.tex_mode && !self.carryover.tex_page.initialized {
            // §215: the main vertical list starts with prev_depth = ignore_depth.
            self.carryover.tex_page.initialized = true;
            self.carryover.prev_depth = IGNORE_DEPTH;
        }
        // Anything but a character ends the ligature/kern run (tex.web §1038).
        if !matches!(cmd, StomachCommand::Char { .. }) {
            self.flush_char_run(fonts);
        }
        // Math, rules and boxes in a paragraph set the space factor to 1000 (§1196, §1056,
        // §1076).
        if matches!(
            cmd,
            StomachCommand::InlineMath { .. }
                | StomachCommand::InlineRule { .. }
                | StomachCommand::CodeInline { .. }
                | StomachCommand::EndSubfigure { .. }
                | StomachCommand::IncludeImage { .. }
                | StomachCommand::TikzDiagram { .. }
                | StomachCommand::ColoredBox { .. }
        ) {
            set_space_factor(eqtb, 1000);
        }
        match cmd {
            StomachCommand::BeginDocument { .. } => {
                apply_begin_document_geometry(eqtb);
            }
            StomachCommand::RecordLabel { key, .. } => {
                self.emit_destination(format!("label:{key}"));
            }
            StomachCommand::EndDocument => {
                self.flush_paragraph(eqtb, fonts, hyphen);
                if !self.deferred_teaser_vitems.is_empty() {
                    let t_items = core::mem::take(&mut self.deferred_teaser_vitems);
                    self.carryover.pending_vitems.extend(t_items);
                    self.recompute_carryover_totals();
                }
                if !self.deferred_abstract_vitems.is_empty() {
                    let a_items = core::mem::take(&mut self.deferred_abstract_vitems);
                    self.carryover.pending_vitems.extend(a_items);
                    self.recompute_carryover_totals();
                }
            }
            StomachCommand::Char {
                mut ch,
                mut font,
                color_rgba,
                span,
            } => {
                if self.in_ieee_table_caption
                    && ch.is_ascii_lowercase()
                    && matches!(font.style, FontStyle::Roman | FontStyle::Bold)
                {
                    ch = ch.to_ascii_uppercase();
                    font.size_sp = Scaled::round_xn_over_d(font.size_sp.sp(), 800, 1000);
                }
                if is_combining_mark(ch) && self.try_compose_combining_char(ch, font, color_rgba, span, eqtb, fonts) {
                    return;
                }
                adjust_space_factor(eqtb, ch.is_ascii().then_some(ch as u8));
                let ls_permille = eqtb.count(CountReg::LETTERSPACE_PERMILLE);
                if ls_permille != 0 {
                    // Letter-spaced text: every character on its own, kerns in between.
                    self.flush_char_run(fonts);
                    if matches!(self.hlist.last(), Some(HItem::Glyph { .. })) {
                        let em = fonts.em_quad(font);
                        self.hlist.push(HItem::Kern {
                            width: Scaled::round_xn_over_d(em.sp(), ls_permille as i64, 1000),
                            explicit: true,
                        });
                    }
                    self.push_char_with_lig_kern(ch, font, color_rgba, span, fonts);
                    self.flush_char_run(fonts);
                } else {
                    self.push_char_with_lig_kern(ch, font, color_rgba, span, fonts);
                }
            }
            StomachCommand::CharBoundary => {}
            StomachCommand::DiscretionaryHyphen {
                font,
                color_rgba,
                span,
            } => {
                // tex.web §1117: `\-` is a discretionary whose pre-break text is the font's
                // hyphen character.
                let mut pre = Vec::new();
                if let Some(hc) = ligkern::hyphen_char(font, fonts) {
                    if fonts.tfm_for_key(font).char_exists(hc) {
                        let gm = fonts.glyph(font, hc);
                        pre.push(HItem::Glyph {
                            ch: hc as char,
                            tfm_code: hc,
                            font,
                            width: gm.width,
                            height: gm.height,
                            depth: gm.depth,
                            color_rgba,
                            span,
                            lig: None,
                        });
                    }
                }
                self.hlist.push(HItem::Disc {
                    pre,
                    post: Vec::new(),
                    replace_count: 0,
                });
            }
            StomachCommand::MaybeItalicCorrection => {
                // latex.ltx \sw@slant / \fix@penalty: \unskip, \unpenalty, \/, then put the
                // penalty and the skip back.
                let mut tail = Vec::new();
                if matches!(self.hlist.last(), Some(HItem::Glue { .. })) {
                    tail.push(self.hlist.pop().unwrap());
                }
                if matches!(self.hlist.last(), Some(HItem::Penalty { .. })) {
                    tail.push(self.hlist.pop().unwrap());
                }
                self.push_italic_correction(fonts);
                while let Some(it) = tail.pop() {
                    self.hlist.push(it);
                }
            }
            StomachCommand::ItalicCorrection => self.push_italic_correction(fonts),
            StomachCommand::Space {
                font,
                non_breaking,
                span,
            } => {
                let in_hbox = self.in_hbox();
                if self.hlist.is_empty() && !non_breaking && !in_hbox {
                    return;
                }
                if non_breaking {
                    // `~` is `\penalty10000\ `: a normal space whatever the space factor.
                    let glue = interword_glue(font, 1000, eqtb, fonts);
                    self.hlist.push(HItem::Penalty { penalty: 10_000 });
                    self.hlist.push(HItem::Glue { spec: glue, span });
                } else if in_hbox || !matches!(self.hlist.last(), Some(HItem::Glue { .. })) {
                    let sf = eqtb.count(CountReg::SPACE_FACTOR);
                    let glue = interword_glue(font, sf, eqtb, fonts);
                    // Every space token is glue in a box (tex.web §1041).
                    self.hlist.push(HItem::Glue { spec: glue, span });
                }
            }
            StomachCommand::HSkip { glue, span } => {
                self.hlist.push(HItem::Glue { spec: glue, span });
            }
            StomachCommand::Unskip => {
                if matches!(self.hlist.last(), Some(HItem::Glue { .. })) {
                    self.hlist.pop();
                }
            }
            StomachCommand::HKern { width } => {
                self.hlist.push(HItem::Kern { width, explicit: true });
            }
            StomachCommand::HPenalty { penalty } => {
                self.hlist.push(HItem::Penalty { penalty });
            }
            StomachCommand::VSkip {
                glue,
                star,
                span,
                ..
            } => {
                if !self.hlist.is_empty() {
                    self.hlist.push(HItem::VAdjust { glue, star, span });
                } else {
                    self.push_vertical_glue(glue, !star, span);
                    self.try_ship_pages(eqtb, fonts, false);
                }
            }
            StomachCommand::VPenalty { penalty, .. } => {
                self.flush_paragraph(eqtb, fonts, hyphen);
                self.carryover.pending_vitems.push(VItem::Penalty(penalty));
                self.try_ship_pages(eqtb, fonts, false);
            }
            StomachCommand::EndParagraph { .. } => {
                self.flush_char_run(fonts);
                if self.hlist.is_empty() && !self.in_hbox() && self.carryover.resumed_after_display {
                    // §1096: `\par` ends the empty paragraph a display resumed; the next
                    // paragraph is indented again.
                    self.carryover.resumed_after_display = false;
                    self.carryover.suppress_next_indent = false;
                }
                self.flush_paragraph(eqtb, fonts, hyphen);
            }
            StomachCommand::ForceLineBreak { extra_vspace, span } => {
                if !self.hlist.is_empty() {
                    if !self.carryover.centering {
                        self.hlist.push(HItem::Glue {
                            spec: GlueSpec::hfil(),
                            span,
                        });
                    }
                    self.hlist.push(HItem::Penalty { penalty: -10_000 });
                    if extra_vspace.sp() != 0 {
                        self.hlist.push(HItem::VAdjust {
                            glue: GlueSpec::fixed(extra_vspace),
                            star: true,
                            span,
                        });
                    }
                }
            }
            StomachCommand::NoIndent => {
                self.carryover.suppress_next_indent = true;
            }
            StomachCommand::NewPage { clear_page, .. } => {
                self.flush_paragraph(eqtb, fonts, hyphen);
                if clear_page {
                    self.flush_all_pending_floats(true, eqtb, fonts);
                } else {
                    // LaTeX's \newpage is \par\vfil\penalty-10000; mark \vfil non-discardable so
                    // `render_vitems_at`'s trailing-discardable trim preserves `\vfil` before `-10000`.
                    if self.carryover.has_boxes_on_page {
                        self.push_vertical_glue(GlueSpec::hfil(), false, SourceSpan::default());
                    }
                    self.carryover.pending_vitems.push(VItem::Penalty(-10_000));
                    self.try_ship_pages(eqtb, fonts, true);
                }
            }
            StomachCommand::HRule {
                height,
                width_opt,
                vspace_before,
                vspace_after,
                span,
            } => {
                self.flush_paragraph(eqtb, fonts, hyphen);
                if height.sp() > 0 {
                    self.push_vertical_glue(GlueSpec::fixed(vspace_before), false, span);
                    let w = width_opt.unwrap_or_else(|| {
                        eqtb.dimen(DimenReg::HSIZE)
                            - self.carryover.left_margin_extra
                            - self.carryover.right_margin_extra
                    });
                    self.carryover.pending_vitems.push(VItem::Rule {
                        width: w,
                        height,
                        left_offset: self.carryover.left_margin_extra,
                        color_rgba: eqtb.color_rgba(),
                        span,
                    });
                    self.carryover.natural_height += height;
                    self.carryover.has_boxes_on_page = true;
                    if self.tex_mode || !self.box_stack.is_empty() || (eqtb.count(LAYOUT_CLASS_REG) & 0xFF) != 0 {
                        // tex.web §1056: `prev_depth := ignore_depth` after a rule.
                        self.carryover.prev_depth = IGNORE_DEPTH;
                    }
                    self.push_vertical_glue(GlueSpec::fixed(vspace_after), false, span);
                    self.try_ship_pages(eqtb, fonts, false);
                }
            }
            StomachCommand::InlineRule {
                width,
                height,
                depth,
                color_rgba,
                span,
            } => {
                let mut elements = Vec::new();
                if width.sp() > 0 && (height + depth).sp() > 0 {
                    elements.push(LayoutElement::Rule {
                        x: Scaled::ZERO,
                        top_y: -height,
                        width,
                        height: height + depth,
                        color_rgba,
                        span,
                    });
                }
                self.hlist.push(HItem::Box(LayoutBox {
                    width,
                    height,
                    depth,
                    elements,
                    span,
                }));
            }
            StomachCommand::AlignmentTable {
                spec,
                col_aligns,
                rows,
                centered,
                span,
                ..
            } => {
                if self.in_hbox() {
                    let tbox = self.layout_alignment_table_as_box(
                        &spec,
                        &col_aligns,
                        &rows,
                        eqtb,
                        fonts,
                        hyphen,
                        span,
                    );
                    self.hlist.push(HItem::Box(tbox));
                    set_space_factor(eqtb, 1000);
                } else {
                    self.flush_paragraph(eqtb, fonts, hyphen);
                    self.layout_alignment_table(
                        &spec,
                        &col_aligns,
                        &rows,
                        centered,
                        eqtb,
                        fonts,
                        hyphen,
                        span,
                    );
                    self.try_ship_pages(eqtb, fonts, false);
                }
            }
            StomachCommand::Footnote {
                marker,
                inline_superscript,
                text,
                rich,
                font_size,
                span,
            } => {
                if inline_superscript && !marker.is_empty() {
                    let sup_fk = FontKey::styled(FontStyle::Roman, Scaled::from_pt_f64(7.0));
                    let mut mbox =
                        self.text_box(&marker, sup_fk, eqtb.color_rgba(), span, fonts);
                    // Shift inline footnote number upward (`-3.8pt`)
                    for el in &mut mbox.elements {
                        if let LayoutElement::GlyphRun { baseline_y, .. } = el {
                            *baseline_y -= Scaled::from_pt_f64(3.8);
                        }
                    }
                    mbox.height += Scaled::from_pt_f64(3.8);
                    self.hlist.push(HItem::Box(mbox));
                }

                // Format bottom-of-page footnote lines (`\insert\footins`, `\@makefntext`)
                let fn_hsize = if eqtb.count(CountReg::COLUMN_COUNT) >= 2 {
                    eqtb.dimen(DimenReg::COLUMNWIDTH)
                        .max(Scaled::from_pt_int(72))
                } else {
                    eqtb.dimen(DimenReg::HSIZE)
                };
                let fn_fk = FontKey::styled(FontStyle::Roman, font_size);
                let mut fn_items: Vec<HItem> = Vec::with_capacity(text.len() + 8);
                if !marker.is_empty() {
                    let sup_fk = FontKey::styled(FontStyle::Roman, Scaled::from_pt_f64(6.5));
                    let mut mbox =
                        self.text_box(&marker, sup_fk, eqtb.color_rgba(), span, fonts);
                    for el in &mut mbox.elements {
                        if let LayoutElement::GlyphRun { baseline_y, .. } = el {
                            *baseline_y -= Scaled::from_pt_f64(2.8);
                        }
                    }
                    let box_w = Scaled::from_pt_f64(14.4);
                    let lead = (box_w - mbox.width).max(Scaled::from_pt_f64(4.0));
                    fn_items.push(HItem::Kern { width: lead, explicit: true });
                    fn_items.push(HItem::Box(mbox));
                }
                if !rich.is_empty() {
                    let saved_hlist = core::mem::take(&mut self.hlist);
                    let saved_run = core::mem::take(&mut self.char_run);
                    let saved_run_font = self.char_run_font;
                    self.hlist = fn_items;
                    self.push_rich_inlines_to_current_hlist(
                        &rich,
                        fn_fk,
                        false,
                        false,
                        fn_hsize,
                        eqtb,
                        fonts,
                        hyphen,
                        span,
                    );
                    self.flush_char_run(fonts);
                    fn_items = core::mem::take(&mut self.hlist);
                    self.hlist = saved_hlist;
                    self.char_run = saved_run;
                    self.char_run_font = saved_run_font;
                } else {
                    typeset_text_hitems(&mut fn_items, &text, fn_fk, eqtb.color_rgba(), span, fonts, true, Some(&*eqtb));
                }
                let fn_params = ParagraphParams {
                    hsize: fn_hsize,
                    left_margin: Scaled::ZERO,
                    right_margin: Scaled::ZERO,
                    first_line_indent: Scaled::ZERO,
                    pretolerance: 100,
                    tolerance: 400,
                    emergency_stretch: Scaled::from_pt_int(12),
                    line_penalty: 10,
                    hyphen_penalty: 50,
                    left_hyphen_min: 2,
                    right_hyphen_min: 3,
                    centered: false,
                    protrude_chars: eqtb.count(CountReg::PDF_PROTRUDE_CHARS) > 0,
                    adjust_spacing: eqtb.count(CountReg::PDF_ADJUST_SPACING) > 0,
                    expand_stretch_milli: eqtb.count(CountReg::FONT_EXPAND_STRETCH).max(0),
                    expand_shrink_milli: eqtb.count(CountReg::FONT_EXPAND_SHRINK).max(0),
                    expand_step_milli: eqtb.count(CountReg::FONT_EXPAND_STEP).max(1),
                    ..ParagraphParams::default()
                }
                .with_eqtb_extras(eqtb);
                let saved_bs = eqtb.skip(SkipReg::BASELINESKIP);
                let fn_bls = Scaled::from_pt_f64((font_size.to_pt_f64() + 1.5).max(9.5));
                eqtb.set_skip(SkipReg::BASELINESKIP, GlueSpec::fixed(fn_bls), false);
                let fn_lines =
                    break_paragraph_with_eqtb(&fn_items, &fn_params, Some(hyphen), Some(fonts), Some(eqtb));
                eqtb.set_skip(SkipReg::BASELINESKIP, saved_bs, false);
                if !fn_lines.is_empty() {
                    if !self.in_hbox() && !self.hlist.is_empty() {
                        self.hlist.push(HItem::InsertFootnotes(fn_lines));
                    } else {
                        if self.carryover.pending_footnotes.is_empty() {
                            // Reserve space for `\skip\footins` (`10pt`) + `\footnoterule`
                            self.carryover.footnote_height += Scaled::from_pt_f64(12.0);
                        }
                        for fl in fn_lines {
                            self.carryover.footnote_height +=
                                (fl.height + fl.depth).max(Scaled::from_pt_f64(9.6));
                            self.carryover.pending_footnotes.push(fl);
                        }
                    }
                }
            }
            StomachCommand::MakeTitle {
                title,
                author,
                date,
                rich_title,
                rich_author,
                rich_date,
                span,
            } => {
                self.flush_paragraph(eqtb, fonts, hyphen);
                self.carryover.maketitle_seen = true;
                let cls_flags = eqtb.count(LAYOUT_CLASS_REG);
                let cls_kind = cls_flags & 0xFF;
                let explicit_date = (cls_flags & 256) != 0;
                let standard = eqtb.count(CountReg::STANDARD_CLASS) != 0;
                let eff_date = if standard || explicit_date {
                    date.as_str()
                } else {
                    ""
                };
                let eff_rich_date: &[ferritex_vm::vm::TitleInline] = if standard || explicit_date {
                    &rich_date
                } else {
                    &[]
                };
                if !standard
                    && eqtb.count(CountReg::COLUMN_COUNT) >= 2
                    && !self.in_spanning_header
                {
                    let saved_hsize = eqtb.dimen(DimenReg::HSIZE);
                    let full_tw = eqtb.dimen(DimenReg::FULL_TEXTWIDTH).max(saved_hsize);
                    let saved_ctx = self.save_vlist_context(full_tw);
                    eqtb.set_dimen(DimenReg::HSIZE, full_tw, false);
                    self.in_spanning_header = true;
                    self.layout_maketitle(
                        &title,
                        &author,
                        eff_date,
                        &rich_title,
                        &rich_author,
                        eff_rich_date,
                        saved_hsize,
                        eqtb,
                        fonts,
                        hyphen,
                        span,
                    );
                    if !self.deferred_teaser_vitems.is_empty() {
                        let t_items = core::mem::take(&mut self.deferred_teaser_vitems);
                        self.carryover.pending_vitems.extend(t_items);
                        self.push_vertical_glue(
                            GlueSpec::fixed(Scaled::from_pt_f64(12.0)),
                            false,
                            span,
                        );
                    }
                    if cls_kind == 2 && !self.deferred_abstract_vitems.is_empty() {
                        let abs_items = core::mem::take(&mut self.deferred_abstract_vitems);
                        self.carryover.pending_vitems.extend(abs_items);
                        self.push_vertical_glue(
                            GlueSpec::fixed(Scaled::from_pt_f64(10.0)),
                            false,
                            span,
                        );
                    }
                    self.in_spanning_header = false;
                    let hdr_items = core::mem::take(&mut self.carryover.pending_vitems);
                    eqtb.set_dimen(DimenReg::HSIZE, saved_hsize, false);
                    self.restore_vlist_context(saved_ctx);
                    self.carryover.top_spanning_height += vlist_natural_height(&hdr_items);
                    self.carryover.top_spanning_vitems.extend(hdr_items);
                    if !self.deferred_abstract_vitems.is_empty() {
                        let abs_items = core::mem::take(&mut self.deferred_abstract_vitems);
                        self.carryover.pending_vitems.extend(abs_items);
                    }
                    self.recompute_carryover_totals();
                    self.inject_top_floats_at_column_start(eqtb);
                } else {
                    let fn_hsize = if self.in_spanning_header && eqtb.count(CountReg::COLUMN_COUNT) >= 2 {
                        eqtb.dimen(DimenReg::COLUMNWIDTH).max(Scaled::from_pt_int(100))
                    } else {
                        eqtb.dimen(DimenReg::HSIZE)
                    };
                    self.layout_maketitle(
                        &title,
                        &author,
                        eff_date,
                        &rich_title,
                        &rich_author,
                        eff_rich_date,
                        fn_hsize,
                        eqtb,
                        fonts,
                        hyphen,
                        span,
                    );
                    if !self.deferred_teaser_vitems.is_empty() {
                        let t_items = core::mem::take(&mut self.deferred_teaser_vitems);
                        self.carryover.pending_vitems.extend(t_items);
                        self.push_vertical_glue(
                            GlueSpec::fixed(Scaled::from_pt_f64(10.0)),
                            false,
                            span,
                        );
                        self.recompute_carryover_totals();
                    }
                    if !self.deferred_abstract_vitems.is_empty() {
                        let abs_items = core::mem::take(&mut self.deferred_abstract_vitems);
                        self.carryover.pending_vitems.extend(abs_items);
                        self.recompute_carryover_totals();
                    }
                }
                self.try_ship_pages(eqtb, fonts, false);
            }
            StomachCommand::SectionHeading {
                level,
                number,
                title,
                rich_title,
                span,
                ..
            } => {
                self.layout_section_heading(
                    level,
                    number,
                    title,
                    &rich_title,
                    true,
                    eqtb,
                    fonts,
                    hyphen,
                    span,
                );
            }
            StomachCommand::BeginAbstract { span } => {
                self.flush_paragraph(eqtb, fonts, hyphen);
                self.saved_abstract_centering = Some(self.carryover.centering);
                self.carryover.centering = false;
                let standard = eqtb.count(CountReg::STANDARD_CLASS) != 0;
                let cls_kind = eqtb.count(LAYOUT_CLASS_REG) & 0xFF;
                if (standard || cls_kind == 26) && eqtb.count(CountReg::COLUMN_COUNT) >= 2 {
                    // article.cls / achemso.cls in two columns: \section*{\abstractname}.
                    self.layout_section_heading(
                        1,
                        None,
                        "Abstract".to_string(),
                        &[],
                        false,
                        eqtb,
                        fonts,
                        hyphen,
                        span,
                    );
                } else if standard || cls_kind == 26 {
                    self.begin_standard_abstract(eqtb, fonts, hyphen, span);
                } else if matches!(cls_kind, 2 | 3 | 5) && !self.carryover.maketitle_seen {
                    // revtex4-2, acmart, and amsart: `\begin{abstract}...\end{abstract}` precedes
                    // `\maketitle` in source and is emitted inside/after `\maketitle`.
                    self.flush_paragraph(eqtb, fonts, hyphen);
                    let prev_hsize = eqtb.dimen(DimenReg::HSIZE);
                    let target_w = if cls_kind == 2
                        || (cls_kind == 3 && (eqtb.count(LAYOUT_CLASS_REG) & LAYOUT_FLAG_ACM_JOURNAL) != 0)
                    {
                        eqtb.dimen(DimenReg::FULL_TEXTWIDTH).max(prev_hsize)
                    } else {
                        prev_hsize
                    };
                    let saved = self.save_vlist_context(target_w);
                    eqtb.set_dimen(DimenReg::HSIZE, target_w, false);
                    self.deferred_abstract_ctx = Some((cls_kind, prev_hsize, saved));
                    if cls_kind == 2 {
                        // revtex4-2: spanning abstract under affiliation, indented 0.5in each side, no "Abstract" heading.
                        self.carryover.left_margin_extra = Scaled::from_pt_f64(36.0);
                        self.carryover.right_margin_extra = Scaled::from_pt_f64(36.0);
                        self.carryover.suppress_next_indent = true;
                        let mut fk = eqtb.font();
                        fk.size_sp = Scaled::from_pt_f64(9.0);
                        eqtb.set_font(fk, false);
                        eqtb.set_skip(
                            SkipReg::BASELINESKIP,
                            GlueSpec::fixed(Scaled::from_pt_f64(11.0)),
                            false,
                        );
                    } else if cls_kind == 5 {
                        // amsart.cls (measured from pdflatex): 36pt side margins, 8pt/10pt, 12pt indent, inline `Abstract.`
                        self.carryover.left_margin_extra = Scaled::from_pt_f64(36.0);
                        self.carryover.right_margin_extra = Scaled::from_pt_f64(36.0);
                        self.carryover.suppress_next_indent = false;
                        eqtb.set_dimen(DimenReg::PARINDENT, Scaled::from_pt_f64(12.0), false);
                        let rom8 = FontKey::styled(FontStyle::Roman, Scaled::from_pt_f64(8.0));
                        let bold8 = FontKey::styled(FontStyle::Bold, Scaled::from_pt_f64(8.0));
                        eqtb.set_font(rom8, false);
                        eqtb.set_skip(
                            SkipReg::BASELINESKIP,
                            GlueSpec::fixed(Scaled::from_pt_f64(10.0)),
                            false,
                        );
                        typeset_text_hitems(
                            &mut self.hlist,
                            "Abstract.",
                            bold8,
                            eqtb.color_rgba(),
                            span,
                            fonts,
                            true,
                            Some(&*eqtb),
                        );
                        self.hlist.push(HItem::Glue {
                            spec: fonts.space_glue(rom8),
                            span,
                        });
                    } else {
                        let cls_flags = eqtb.count(LAYOUT_CLASS_REG);
                        let class_pt = eqtb.count(CountReg::CLASS_PT);
                        if (cls_flags & LAYOUT_FLAG_ACM_JOURNAL) != 0 {
                            // `acmart` journal (`acmlarge` / `acmsmall` / `manuscript`):
                            // flush-left `\small` abstract without an "Abstract" heading.
                            self.carryover.suppress_next_indent = true;
                            eqtb.set_dimen(DimenReg::PARINDENT, Scaled::from_pt_f64(10.0), false);
                            let (abs_pt, abs_bls) = if class_pt == 9 {
                                (8.0, 12.5)
                            } else {
                                (9.0, 11.0)
                            };
                            let mut fk = eqtb.font();
                            fk.size_sp = Scaled::from_pt_f64(abs_pt);
                            eqtb.set_font(fk, false);
                            eqtb.set_skip(
                                SkipReg::BASELINESKIP,
                                GlueSpec::fixed(Scaled::from_pt_f64(abs_bls)),
                                false,
                            );
                        } else {
                            // `acmart` conference (`sigconf`, `aamas`, `sigplan`):
                            // column-1 abstract starting with "Abstract" section heading.
                            self.layout_section_heading(
                                1,
                                None,
                                "Abstract".to_string(),
                                &[],
                                false,
                                eqtb,
                                fonts,
                                hyphen,
                                span,
                            );
                            let (abs_pt, abs_bls) = if class_pt >= 10 {
                                (10.0, 12.0)
                            } else {
                                (9.0, 11.0)
                            };
                            let mut fk = eqtb.font();
                            fk.size_sp = Scaled::from_pt_f64(abs_pt);
                            eqtb.set_font(fk, false);
                            eqtb.set_skip(
                                SkipReg::BASELINESKIP,
                                GlueSpec::fixed(Scaled::from_pt_f64(abs_bls)),
                                false,
                            );
                        }
                    }
                } else if cls_kind == 5 {
                    // amsart abstract placed after \maketitle: 36pt margins, 8pt/10pt, inline `Abstract.`
                    self.flush_paragraph(eqtb, fonts, hyphen);
                    self.carryover.left_margin_extra = Scaled::from_pt_f64(36.0);
                    self.carryover.right_margin_extra = Scaled::from_pt_f64(36.0);
                    self.carryover.suppress_next_indent = false;
                    eqtb.set_dimen(DimenReg::PARINDENT, Scaled::from_pt_f64(12.0), false);
                    let rom8 = FontKey::styled(FontStyle::Roman, Scaled::from_pt_f64(8.0));
                    let bold8 = FontKey::styled(FontStyle::Bold, Scaled::from_pt_f64(8.0));
                    eqtb.set_font(rom8, false);
                    eqtb.set_skip(
                        SkipReg::BASELINESKIP,
                        GlueSpec::fixed(Scaled::from_pt_f64(10.0)),
                        false,
                    );
                    typeset_text_hitems(
                        &mut self.hlist,
                        "Abstract.",
                        bold8,
                        eqtb.color_rgba(),
                        span,
                        fonts,
                        true,
                        Some(&*eqtb),
                    );
                    self.hlist.push(HItem::Glue {
                        spec: fonts.space_glue(rom8),
                        span,
                    });
                } else if cls_kind == 6 {
                    // llncs.cls (measured from pdflatex): 20pt skip, 28.45pt (1cm) side margins, 9pt/11pt, inline `Abstract.`
                    self.flush_paragraph(eqtb, fonts, hyphen);
                    self.addvspace(
                        GlueSpec::new(
                            Scaled::from_pt_f64(20.0),
                            Scaled::from_pt_f64(4.0),
                            Scaled::from_pt_f64(5.0),
                        ),
                        span,
                    );
                    self.carryover.left_margin_extra = Scaled::from_pt_f64(28.45274);
                    self.carryover.right_margin_extra = Scaled::from_pt_f64(28.45274);
                    self.carryover.suppress_next_indent = true;
                    let rom9 = FontKey::styled(FontStyle::Roman, Scaled::from_pt_f64(9.0));
                    let bold9 = FontKey::styled(FontStyle::Bold, Scaled::from_pt_f64(9.0));
                    eqtb.set_font(rom9, false);
                    eqtb.set_skip(
                        SkipReg::BASELINESKIP,
                        GlueSpec::fixed(Scaled::from_pt_f64(11.0)),
                        false,
                    );
                    typeset_text_hitems(
                        &mut self.hlist,
                        "Abstract.",
                        bold9,
                        eqtb.color_rgba(),
                        span,
                        fonts,
                        true,
                        Some(&*eqtb),
                    );
                    self.hlist.push(HItem::Glue {
                        spec: GlueSpec::fixed(Scaled::from_pt_f64(4.5)),
                        span,
                    });
                } else if cls_kind == 1 {
                    // IEEEtran: bold inline `\textit{Abstract}—` run-in paragraph in 9pt bold on 10pt leading.
                    self.flush_paragraph(eqtb, fonts, hyphen);
                    self.carryover.suppress_next_indent = false;
                    let bold9 = FontKey::styled(FontStyle::Bold, Scaled::from_pt_f64(9.0));
                    let boldit9 = FontKey::styled(FontStyle::BoldItalic, Scaled::from_pt_f64(9.0));
                    eqtb.set_font(bold9, false);
                    eqtb.set_skip(
                        SkipReg::BASELINESKIP,
                        GlueSpec::fixed(Scaled::from_pt_f64(10.0)),
                        false,
                    );
                    typeset_text_hitems(
                        &mut self.hlist,
                        "Abstract",
                        boldit9,
                        eqtb.color_rgba(),
                        span,
                        fonts,
                        true,
                        Some(&*eqtb),
                    );
                    typeset_text_hitems(
                        &mut self.hlist,
                        "\u{2014}",
                        bold9,
                        eqtb.color_rgba(),
                        span,
                        fonts,
                        true,
                        Some(&*eqtb),
                    );
                } else if cls_kind == 3 {
                    // `sig-alternate` (`\begin{abstract}` after `\maketitle`) or `acmart` post-maketitle fallback.
                    self.flush_paragraph(eqtb, fonts, hyphen);
                    let cls_flags = eqtb.count(LAYOUT_CLASS_REG);
                    let class_pt = eqtb.count(CountReg::CLASS_PT);
                    if (cls_flags & LAYOUT_FLAG_ACM_JOURNAL) != 0 {
                        self.carryover.suppress_next_indent = true;
                        let (abs_pt, abs_bls) = if class_pt == 9 { (8.0, 12.5) } else { (9.0, 11.0) };
                        let mut fk = eqtb.font();
                        fk.size_sp = Scaled::from_pt_f64(abs_pt);
                        eqtb.set_font(fk, false);
                        eqtb.set_skip(
                            SkipReg::BASELINESKIP,
                            GlueSpec::fixed(Scaled::from_pt_f64(abs_bls)),
                            false,
                        );
                    } else {
                        let is_sigalt = (cls_flags & LAYOUT_FLAG_SIG_ALTERNATE) != 0;
                        let htitle = if is_sigalt {
                            "ABSTRACT".to_string()
                        } else {
                            "Abstract".to_string()
                        };
                        self.layout_section_heading(
                            1,
                            None,
                            htitle,
                            &[],
                            false,
                            eqtb,
                            fonts,
                            hyphen,
                            span,
                        );
                        let (abs_pt, abs_bls) = if is_sigalt {
                            if class_pt >= 10 { (10.0, 11.5) } else { (9.0, 10.5) }
                        } else if class_pt >= 10 {
                            (10.0, 12.0)
                        } else {
                            (9.0, 11.0)
                        };
                        let mut fk = eqtb.font();
                        fk.size_sp = Scaled::from_pt_f64(abs_pt);
                        eqtb.set_font(fk, false);
                        eqtb.set_skip(
                            SkipReg::BASELINESKIP,
                            GlueSpec::fixed(Scaled::from_pt_f64(abs_bls)),
                            false,
                        );
                    }
                } else {
                    self.flush_paragraph(eqtb, fonts, hyphen);
                    self.push_vertical_glue(GlueSpec::fixed(Scaled::from_pt_f64(6.0)), true, span);
                    self.typeset_standalone_block(
                        "Abstract",
                        FontKey::styled(FontStyle::Bold, Scaled::from_pt_f64(9.5)),
                        Scaled::from_pt_f64(11.5),
                        true,
                        eqtb,
                        fonts,
                        hyphen,
                        span,
                    );
                    self.push_vertical_glue(GlueSpec::fixed(Scaled::from_pt_f64(3.5)), false, span);
                    self.carryover.left_margin_extra = Scaled::from_pt_f64(28.0);
                    self.carryover.right_margin_extra = Scaled::from_pt_f64(28.0);
                    self.carryover.suppress_next_indent = true;
                    let mut fk = eqtb.font();
                    fk.size_sp = Scaled::from_pt_f64(9.0);
                    eqtb.set_font(fk, false);
                    eqtb.set_skip(
                        SkipReg::BASELINESKIP,
                        GlueSpec::fixed(Scaled::from_pt_f64(11.0)),
                        false,
                    );
                }
            }
            StomachCommand::EndAbstract { span } => {
                let restored_centering = self.saved_abstract_centering.take();
                if let Some((cls_kind, prev_hsize, saved)) = self.deferred_abstract_ctx.take() {
                    self.flush_paragraph(eqtb, fonts, hyphen);
                    self.carryover.left_margin_extra = Scaled::ZERO;
                    self.carryover.right_margin_extra = Scaled::ZERO;
                    if cls_kind == 3 {
                        self.push_vertical_glue(GlueSpec::fixed(Scaled::from_pt_f64(4.0)), true, span);
                    } else if cls_kind == 5 {
                        self.push_vertical_glue(GlueSpec::fixed(Scaled::from_pt_f64(22.0)), true, span);
                    }
                    self.deferred_abstract_vitems = core::mem::take(&mut self.carryover.pending_vitems);
                    eqtb.set_dimen(DimenReg::HSIZE, prev_hsize, false);
                    self.restore_vlist_context(saved);
                    if let Some(prev_c) = restored_centering {
                        self.carryover.centering = prev_c;
                    }
                    return;
                }
                let standard = eqtb.count(CountReg::STANDARD_CLASS) != 0;
                let cls_kind = eqtb.count(LAYOUT_CLASS_REG) & 0xFF;
                if (standard || cls_kind == 26) && eqtb.count(CountReg::COLUMN_COUNT) >= 2 {
                    self.flush_paragraph(eqtb, fonts, hyphen);
                } else if standard || cls_kind == 26 {
                    // \endquotation: \@endparenv adds \topsep + \partopsep of \small.
                    self.flush_paragraph(eqtb, fonts, hyphen);
                    self.carryover.left_margin_extra = Scaled::ZERO;
                    self.carryover.right_margin_extra = Scaled::ZERO;
                    let (_, small_t) = abstract_list_seps(eqtb.count(CountReg::CLASS_PT));
                    self.addvspace(small_t, span);
                } else {
                    let cls_kind = eqtb.count(LAYOUT_CLASS_REG) & 0xFF;
                    self.flush_paragraph(eqtb, fonts, hyphen);
                    self.carryover.left_margin_extra = Scaled::ZERO;
                    self.carryover.right_margin_extra = Scaled::ZERO;
                    if cls_kind == 1 {
                        // IEEEtran.cls: `\endabstract` emits `0ex` in conference/technote mode, and
                        // `\vspace{1.34\baselineskip}\par` (`13.73pt` + empty hbox) in journal mode.
                        if (eqtb.count(SECTION_STYLE_REG) & (1 << 8)) == 0 {
                            self.push_vertical_glue(
                                GlueSpec::fixed(Scaled::from_pt_f64(13.73)),
                                false,
                                span,
                            );
                            self.carryover.pending_vitems.push(VItem::Line(BrokenLine {
                                width: Scaled::ZERO,
                                height: Scaled::ZERO,
                                depth: Scaled::ZERO,
                                left_offset: Scaled::ZERO,
                                elements: Vec::new(),
                                vadjusts: Vec::new(),
                                footnotes: Vec::new(),
                                span,
                            }));
                        }
                    } else if cls_kind == 5 {
                        self.push_vertical_glue(GlueSpec::fixed(Scaled::from_pt_f64(22.0)), true, span);
                    } else if cls_kind == 6 {
                        self.addvspace(
                            GlueSpec::new(
                                Scaled::from_pt_f64(20.0),
                                Scaled::from_pt_f64(3.0),
                                Scaled::from_pt_f64(5.0),
                            ),
                            span,
                        );
                    } else if cls_kind == 3 {
                        self.push_vertical_glue(GlueSpec::fixed(Scaled::from_pt_f64(4.0)), true, span);
                    } else {
                        self.push_vertical_glue(GlueSpec::fixed(Scaled::from_pt_f64(10.0)), true, span);
                    }
                    self.try_ship_pages(eqtb, fonts, false);
                }
                if let Some(prev_c) = restored_centering {
                    self.carryover.centering = prev_c;
                }
            }
            StomachCommand::BeginTheoremLike {
                header,
                italic_body: _,
                proof,
                span,
            } => {
                self.begin_theorem_like(&header, proof, eqtb, fonts, hyphen, span);
            }
            StomachCommand::EndTheoremLike { qed_box, span } => {
                self.end_theorem_like(qed_box, eqtb, fonts, hyphen, span);
            }
            StomachCommand::ListItem {
                marker,
                indent,
                dest,
                span,
            } => {
                self.layout_list_item(&marker, indent, dest, eqtb, fonts, hyphen, span);
            }
            StomachCommand::InlineMath {
                formula,
                color_rgba,
                span,
            } => {
                let items = inline_math_items(&formula, color_rgba, fonts, span);
                self.hlist.extend(items);
            }
            StomachCommand::DisplayMath {
                rows,
                kind,
                from_bracket,
                env,
                color_rgba,
                span,
                ..
            } => {
                self.display_math(&rows, kind, from_bracket, &env, color_rgba, span, eqtb, fonts, hyphen);
            }
            StomachCommand::StartCaption { prefix, span } => {
                self.flush_paragraph(eqtb, fonts, hyphen);
                let cls_kind = eqtb.count(LAYOUT_CLASS_REG) & 0xFF;
                let is_subcap = prefix.starts_with('(');
                let is_algo = prefix.starts_with("Algorithm ")
                    || (!self.float_stack.is_empty()
                        && !prefix.starts_with("Figure ")
                        && !prefix.starts_with("Fig.")
                        && !prefix.starts_with("Table ")
                        && !prefix.starts_with("TABLE ")
                        && !is_subcap);
                let cls_flags = eqtb.count(LAYOUT_CLASS_REG);
                let above_pt = if is_algo {
                    3.0
                } else if is_subcap {
                    if self.carryover.has_boxes_on_page { 4.0 } else { 1.0 }
                } else if self.carryover.has_boxes_on_page {
                    if cls_kind == 3 {
                        if (cls_flags & LAYOUT_FLAG_SIG_ALTERNATE) != 0 {
                            5.0
                        } else if prefix.starts_with("Table ") {
                            2.5
                        } else {
                            9.0
                        }
                    } else {
                        10.0
                    }
                } else {
                    2.0
                };
                if above_pt > 0.0 {
                    self.push_vertical_glue(GlueSpec::fixed(Scaled::from_pt_f64(above_pt)), false, span);
                }
                self.saved_caption_centering = Some(self.carryover.centering);
                self.caption_start_vitems_len = None;
                self.in_ieee_table_caption = false;
                self.carryover.suppress_next_indent = true;

                if cls_kind == 1 && prefix.starts_with("Figure ") {
                    // IEEEtran figure caption: 8pt left-aligned `Fig. N.` + 1em space + text.
                    self.carryover.centering = false;
                    let num = prefix
                        .trim_start_matches("Figure ")
                        .trim_end_matches(':');
                    let ieee_pre = format!("Fig. {num}.");
                    let fk = FontKey::styled(FontStyle::Roman, Scaled::from_pt_f64(8.0));
                    typeset_text_hitems(
                        &mut self.hlist,
                        &ieee_pre,
                        fk,
                        eqtb.color_rgba(),
                        span,
                        fonts,
                        false,
                        None,
                    );
                    self.hlist.push(HItem::Glue {
                        spec: fonts.space_glue(fk),
                        span,
                    });
                } else if cls_kind == 1 && prefix.starts_with("Table ") {
                    // IEEEtran table caption: centered `TABLE I` on its own line above centered 8pt small-caps caption text.
                    self.carryover.centering = true;
                    self.in_ieee_table_caption = true;
                    let num_s = prefix.trim_start_matches("Table ").trim_end_matches(':');
                    let rom = num_s
                        .parse::<usize>()
                        .ok()
                        .filter(|&n| n >= 1)
                        .map(to_upper_roman)
                        .unwrap_or_else(|| num_s.to_string());
                    let tbl_line = format!("TABLE {rom}");
                    let fk = FontKey::styled(FontStyle::Roman, Scaled::from_pt_f64(8.0));
                    typeset_text_hitems(
                        &mut self.hlist,
                        &tbl_line,
                        fk,
                        eqtb.color_rgba(),
                        span,
                        fonts,
                        false,
                        None,
                    );
                    self.hlist.push(HItem::Penalty { penalty: -10_000 });
                } else {
                    // article.cls \@makecaption: justified when > 1 line, centered when 1 line;
                    // algorithm.sty \floatc@ruled: left-aligned `{\bfseries Algorithm N} Title`.
                    self.carryover.centering = false;
                    if !is_algo {
                        self.caption_start_vitems_len = Some(self.carryover.pending_vitems.len());
                    }
                    let class_pt = eqtb.count(CountReg::CLASS_PT);
                    let cls_flags = eqtb.count(LAYOUT_CLASS_REG);
                    let cap_flags = eqtb.count(CountReg::CAPTION_PAGESTYLE_FLAGS);
                    let achemso_1col = self.subfig_stack.is_empty()
                        && cls_kind == 26
                        && eqtb.count(CountReg::COLUMN_COUNT) < 2;
                    let use_std_caption = self.subfig_stack.is_empty()
                        && ((cls_kind == 0 && eqtb.count(CountReg::STANDARD_CLASS) != 0)
                            || (20..=25).contains(&cls_kind));
                    let (cap_pt, _) = if is_algo || achemso_1col {
                        latex_size_pt(class_pt, LatexSize::Normal)
                    } else if use_std_caption {
                        let sz = if (cap_flags & CountReg::CAP_FLAG_SCRIPT) != 0 {
                            LatexSize::Script
                        } else if (cap_flags & CountReg::CAP_FLAG_FOOTNOTE) != 0 {
                            LatexSize::Footnote
                        } else if (cap_flags & CountReg::CAP_FLAG_SMALL) != 0 {
                            LatexSize::Small
                        } else {
                            LatexSize::Normal
                        };
                        latex_size_pt(class_pt, sz)
                    } else if cls_kind == 10 {
                        (8.0, 10.0)
                    } else if cls_kind == 3 && !is_subcap {
                        (9.0, 10.5)
                    } else {
                        latex_size_pt(class_pt, LatexSize::Footnote)
                    };
                    let disp_prefix_owned;
                    let disp_prefix = if is_algo {
                        prefix.trim_end_matches(':')
                    } else if cls_kind == 10 && prefix.ends_with(':') {
                        disp_prefix_owned = format!("{}.", prefix.trim_end_matches(':'));
                        disp_prefix_owned.as_str()
                    } else {
                        prefix.as_str()
                    };
                    let rm_fk = FontKey::styled(FontStyle::Roman, Scaled::from_pt_f64(cap_pt));
                    let bold_fk = if use_std_caption && (cap_flags & CountReg::CAP_FLAG_BF_LABEL) == 0
                        && !is_algo
                    {
                        rm_fk
                    } else {
                        FontKey::styled(FontStyle::Bold, Scaled::from_pt_f64(cap_pt))
                    };
                    for ch in disp_prefix.chars() {
                        if ch == ' ' {
                            // `\figurename\nobreakspace\thefigure`: a tie.
                            self.flush_char_run(fonts);
                            self.hlist.push(HItem::Penalty { penalty: 10_000 });
                            self.hlist.push(HItem::Glue {
                                spec: fonts.space_glue(bold_fk),
                                span,
                            });
                        } else {
                            self.push_char_with_lig_kern(ch, bold_fk, eqtb.color_rgba(), span, fonts);
                        }
                    }
                    self.flush_char_run(fonts);
                    let post_prefix_fk = if cls_kind == 3
                        && (cls_flags & LAYOUT_FLAG_SIG_ALTERNATE) == 0
                        && !is_subcap
                        && !is_algo
                    {
                        bold_fk
                    } else {
                        rm_fk
                    };
                    self.hlist.push(HItem::Glue {
                        spec: fonts.space_glue(post_prefix_fk),
                        span,
                    });
                }
            }
            StomachCommand::EndCaption => {
                let start_idx = self.caption_start_vitems_len.take();
                self.flush_paragraph(eqtb, fonts, hyphen);
                self.in_ieee_table_caption = false;
                // article.cls \@makecaption: center a single-line caption box inside \hsize.
                if let Some(s_idx) = start_idx {
                    let line_indices: Vec<usize> = (s_idx..self.carryover.pending_vitems.len())
                        .filter(|&i| matches!(self.carryover.pending_vitems[i], VItem::Line(_)))
                        .collect();
                    if line_indices.len() == 1 {
                        let li = line_indices[0];
                        let hsize = eqtb.dimen(DimenReg::HSIZE);
                        if let VItem::Line(ref mut ln) = self.carryover.pending_vitems[li] {
                            let used_w = ln
                                .elements
                                .iter()
                                .filter_map(|el| match el {
                                    LayoutElement::GlyphRun { x, width, .. }
                                    | LayoutElement::Rule { x, width, .. }
                                    | LayoutElement::Image { x, width, .. }
                                    | LayoutElement::VectorGraphic { x, width, .. } => {
                                        Some(*x + *width)
                                    }
                                    _ => None,
                                })
                                .max()
                                .unwrap_or(Scaled::ZERO);
                            let shift = Scaled::from_sp(((hsize - used_w).sp().max(0)) / 2);
                            if shift.sp() > 0 {
                                for el in &mut ln.elements {
                                    match el {
                                        LayoutElement::GlyphRun { x, .. }
                                        | LayoutElement::Rule { x, .. }
                                        | LayoutElement::Image { x, .. }
                                        | LayoutElement::VectorGraphic { x, .. }
                                        | LayoutElement::LinkAnnotation { x, .. }
                                        | LayoutElement::Destination { x, .. } => *x += shift,
                                        LayoutElement::Write { .. } => {}
                                    }
                                }
                            }
                        }
                    }
                }
                if let Some(prev) = self.saved_caption_centering.take() {
                    self.carryover.centering = prev;
                }
                if self.subfig_stack.is_empty() {
                    let cap_pkg = (eqtb.count(CountReg::CAPTION_PAGESTYLE_FLAGS)
                        & CountReg::CAP_FLAG_PKG_LOADED)
                        != 0;
                    let cap_at_float_top = cap_pkg
                        && !self.float_stack.is_empty()
                        && start_idx.is_some_and(|si| {
                            !self.carryover.pending_vitems[..si]
                                .iter()
                                .any(|v| matches!(v, VItem::Line(_) | VItem::Rule { .. }))
                        });
                    let c_kind = eqtb.count(LAYOUT_CLASS_REG) & 0xFF;
                    let post_cap_pt = if c_kind == 10 {
                        6.0
                    } else if c_kind == 1 {
                        2.0
                    } else if cap_at_float_top {
                        8.0
                    } else {
                        4.0
                    };
                    self.push_vertical_glue(
                        GlueSpec::fixed(Scaled::from_pt_f64(post_cap_pt)),
                        false,
                        SourceSpan::default(),
                    );
                }
            }
            StomachCommand::BeginFloat {
                placement_spec,
                spanning,
                top_rule,
            } => {
                let outer_hsize = eqtb.dimen(DimenReg::HSIZE);
                let is_twocol = eqtb.count(CountReg::COLUMN_COUNT) >= 2;
                // Only `float.sty`'s `[H]` ends the enclosing paragraph; standard floats (`[t]`,
                // `[b]`, `[p]`, `[h]`, and `figure*`/`table*`) build inside an isolated `\vbox`
                // while preserving any open horizontal-mode paragraph (`latex.ltx` `\@xfloat`).
                if placement_spec.contains('H') && !(spanning && is_twocol) {
                    self.flush_paragraph(eqtb, fonts, hyphen);
                }
                let outer_sf = eqtb.count(CountReg::SPACE_FACTOR);
                let saved = self.save_vlist_context(outer_hsize);
                let float_w = if spanning {
                    let full_tw = eqtb.dimen(DimenReg::FULL_TEXTWIDTH);
                    if full_tw.sp() > 0 { full_tw } else { outer_hsize }
                } else {
                    let col_w = eqtb.dimen(DimenReg::COLUMNWIDTH);
                    if col_w.sp() > 0 { col_w } else { outer_hsize }
                };
                eqtb.set_dimen(DimenReg::HSIZE, float_w, false);
                eqtb.set_dimen(DimenReg::LATEX_LINEWIDTH, float_w, false);
                set_space_factor(eqtb, 1000);
                self.float_stack
                    .push((placement_spec, spanning, float_w, outer_sf, saved));
                if top_rule {
                    self.carryover.pending_vitems.push(VItem::Rule {
                        width: float_w,
                        height: Scaled::from_pt_f64(0.85),
                        left_offset: Scaled::ZERO,
                        color_rgba: eqtb.color_rgba(),
                        span: SourceSpan::default(),
                    });
                    self.carryover.natural_height += Scaled::from_pt_f64(0.85);
                    if (eqtb.count(LAYOUT_CLASS_REG) & 0xFF) == 1 {
                        self.carryover.prev_depth = IGNORE_DEPTH;
                    }
                    self.push_vertical_glue(
                        GlueSpec::fixed(Scaled::from_pt_f64(2.0)),
                        false,
                        SourceSpan::default(),
                    );
                }
            }
            StomachCommand::EndFloat {
                glue,
                bottom_rule,
                span,
            } => {
                if self.float_stack.is_empty() && glue.width == Scaled::from_sp(-4242) {
                    // `placeins.sty` `\FloatBarrier` (and `[section]{placeins}`): end paragraph
                    // and flush pending floats only when floats are actually waiting.
                    self.flush_paragraph(eqtb, fonts, hyphen);
                    if self.has_pending_floats() {
                        self.flush_all_pending_floats(true, eqtb, fonts);
                    }
                    return;
                }
                if let Some(&(_, _, float_w, _, _)) = self.float_stack.last() {
                    if !self.hlist.is_empty() || !self.char_run.is_empty() {
                        let cur_hs = eqtb.dimen(DimenReg::HSIZE);
                        eqtb.set_dimen(DimenReg::HSIZE, float_w, false);
                        self.flush_paragraph(eqtb, fonts, hyphen);
                        eqtb.set_dimen(DimenReg::HSIZE, cur_hs, false);
                    }
                } else {
                    self.flush_paragraph(eqtb, fonts, hyphen);
                }
                self.carryover.centering = false;
                if let Some((spec_str, spanning, float_w, outer_sf, saved)) = self.float_stack.pop()
                {
                    if bottom_rule {
                        self.push_vertical_glue(
                            GlueSpec::fixed(Scaled::from_pt_f64(3.0)),
                            false,
                            span,
                        );
                        self.carryover.pending_vitems.push(VItem::Rule {
                            width: float_w,
                            height: Scaled::from_pt_f64(0.85),
                            left_offset: Scaled::ZERO,
                            color_rgba: eqtb.color_rgba(),
                            span,
                        });
                        self.carryover.natural_height += Scaled::from_pt_f64(0.85);
                    }
                    let raw_float_vitems = core::mem::take(&mut self.carryover.pending_vitems);
                    // Keep float contents + caption indivisible (`\nobreak` = `Penalty(10_000)` between internal items)
                    let mut float_vitems = Vec::with_capacity(raw_float_vitems.len() * 2);
                    for (idx, item) in raw_float_vitems.into_iter().enumerate() {
                        if matches!(item, VItem::Penalty(_)) {
                            continue;
                        }
                        if idx > 0 {
                            float_vitems.push(VItem::Penalty(10_000));
                        }
                        float_vitems.push(item);
                    }
                    if !float_vitems.is_empty() {
                        float_vitems.push(VItem::Penalty(0));
                    }
                    let float_h = vlist_natural_height(&float_vitems);
                    self.restore_vlist_context(saved);
                    set_space_factor(eqtb, outer_sf);
                    let is_twocol = eqtb.count(CountReg::COLUMN_COUNT) >= 2;
                    if spec_str == "__acm_teaser" {
                        if !self.carryover.maketitle_seen {
                            self.deferred_teaser_vitems.extend(float_vitems);
                        } else {
                            self.enqueue_or_place_float("t", true, float_vitems, float_h, eqtb);
                            self.try_ship_pages(eqtb, fonts, false);
                        }
                    } else {
                        let is_here = (spec_str.contains('H') || spec_str.contains('h'))
                            && !(spanning && is_twocol);
                        if is_here && !self.hlist.is_empty() {
                            self.pending_after_par_floats
                                .push((spec_str, float_vitems, float_h));
                        } else {
                            self.enqueue_or_place_float(
                                &spec_str,
                                spanning,
                                float_vitems,
                                float_h,
                                eqtb,
                            );
                            self.try_ship_pages(eqtb, fonts, false);
                        }
                    }
                } else {
                    self.push_vertical_glue(glue, true, span);
                }
            }
            StomachCommand::CodeInline { text, span } => {
                let cur_sz = eqtb.font().size_sp;
                let tt_sz = Scaled::from_sp(((cur_sz.sp() as f64) * 0.92).round() as i32);
                let tt_fk = FontKey::styled(FontStyle::Typewriter, tt_sz);
                let char_adv = fonts.glyph(tt_fk, b'a').width;
                let inner_w = Scaled::from_sp(char_adv.sp() * (text.chars().count() as i32));
                let pad_x = Scaled::from_pt_f64(2.2);
                let pad_y = Scaled::from_pt_f64(1.2);
                let box_h = Scaled::from_sp(((tt_sz.sp() as f64) * 0.72) as i32) + pad_y;
                let box_d = Scaled::from_sp(((tt_sz.sp() as f64) * 0.22) as i32) + pad_y;
                let total_w = inner_w + pad_x + pad_x;
                let mut elems = Vec::with_capacity(2);
                elems.push(LayoutElement::VectorGraphic {
                    x: Scaled::ZERO,
                    top_y: -box_h,
                    width: total_w,
                    height: box_h + box_d,
                    ops: vec![VectorOp::Rect {
                        x: Scaled::ZERO,
                        y: Scaled::ZERO,
                        width: total_w,
                        height: box_h + box_d,
                        corner_radius: Scaled::from_pt_f64(1.6),
                        stroke_rgba: Some(0xe2e8_f0ff),
                        fill_rgba: Some(0xf1f5_f9ff),
                        line_width: Scaled::from_pt_f64(0.35),
                        dash: ferritex_core::DashStyle::Solid,
                    }],
                    span,
                });
                elems.push(LayoutElement::GlyphRun {
                    x: pad_x,
                    baseline_y: Scaled::ZERO,
                    text,
                    font: tt_fk,
                    width: inner_w,
                    color_rgba: 0x0f17_2aff,
                    span,
                });
                self.hlist.push(HItem::Box(LayoutBox {
                    width: total_w,
                    height: box_h,
                    depth: box_d,
                    elements: elems,
                    span,
                }));
            }
            StomachCommand::CodeBlock {
                lines,
                caption,
                line_numbers,
                span,
                ..
            } => {
                if let Some(fv_kind) = caption
                    .as_deref()
                    .filter(|c| c.starts_with("\x00BVerbatim") || c.starts_with("\x00Verbatim"))
                {
                    let is_bverb = fv_kind.starts_with("\x00BVerbatim");
                    let framed = fv_kind.ends_with(":frame");
                    let tt_sz = eqtb.font().size_sp.max(Scaled::from_pt_f64(3.0));
                    let tt_fk = FontKey::styled(FontStyle::Typewriter, tt_sz);
                    let cur_bls = eqtb.skip(SkipReg::BASELINESKIP).width;
                    let row_bls = if cur_bls > tt_sz {
                        cur_bls
                    } else {
                        Scaled::from_sp(((tt_sz.sp() as f64) * 1.2).round() as i32)
                    };
                    let char_adv = fonts.glyph(tt_fk, b'a').width;
                    let asc = fonts
                        .glyph(tt_fk, b'A')
                        .height
                        .max(Scaled::from_sp(((tt_sz.sp() as f64) * 0.68).round() as i32));
                    let desc = fonts
                        .glyph(tt_fk, b'g')
                        .depth
                        .max(Scaled::from_sp(((tt_sz.sp() as f64) * 0.22).round() as i32));
                    let color_rgba = eqtb.color_rgba();
                    let code_lines: &[String] = if lines.is_empty() {
                        &[String::new()]
                    } else {
                        &lines
                    };

                    if is_bverb {
                        // `fancyvrb.sty` `BVerbatim`: natural-width inline box (`HItem::Box`) at
                        // the active `\fontsize`/`\baselineskip` so `\centering` and `\fbox{...}`
                        // measure and position the exact verbatim block without wrapping or leakage.
                        set_space_factor(eqtb, 1000);
                        let max_chars = code_lines
                            .iter()
                            .map(|l| l.chars().count())
                            .max()
                            .unwrap_or(0);
                        let inner_w = Scaled::from_sp(char_adv.sp() * (max_chars as i32));
                        let n = code_lines.len();
                        let inner_h =
                            Scaled::from_sp(row_bls.sp() * ((n.saturating_sub(1)) as i32)) + asc;
                        let inner_d = desc;
                        let (pad, rule) = if framed {
                            (
                                eqtb.dimen(DimenReg::LATEX_FBOXSEP)
                                    .max(Scaled::from_pt_f64(3.0)),
                                eqtb.dimen(DimenReg::LATEX_FBOXRULE)
                                    .max(Scaled::from_pt_f64(0.4)),
                            )
                        } else {
                            (Scaled::ZERO, Scaled::ZERO)
                        };
                        let total_w = inner_w + (pad + rule) + (pad + rule);
                        let box_h = inner_h + pad + rule;
                        let box_d = inner_d + pad + rule;
                        let mut elems = Vec::with_capacity(n + 4);
                        if framed {
                            let tot_v = box_h + box_d;
                            elems.push(LayoutElement::Rule {
                                x: Scaled::ZERO,
                                top_y: -box_h,
                                width: total_w,
                                height: rule,
                                color_rgba,
                                span,
                            });
                            elems.push(LayoutElement::Rule {
                                x: Scaled::ZERO,
                                top_y: box_d - rule,
                                width: total_w,
                                height: rule,
                                color_rgba,
                                span,
                            });
                            elems.push(LayoutElement::Rule {
                                x: Scaled::ZERO,
                                top_y: -box_h,
                                width: rule,
                                height: tot_v,
                                color_rgba,
                                span,
                            });
                            elems.push(LayoutElement::Rule {
                                x: total_w - rule,
                                top_y: -box_h,
                                width: rule,
                                height: tot_v,
                                color_rgba,
                                span,
                            });
                        }
                        let x0 = pad + rule;
                        for (idx, code_ln) in code_lines.iter().enumerate() {
                            if !code_ln.is_empty() {
                                let base_y = -Scaled::from_sp(
                                    row_bls.sp() * (((n - 1) - idx) as i32),
                                );
                                let run_w = Scaled::from_sp(
                                    char_adv.sp() * (code_ln.chars().count() as i32),
                                );
                                elems.push(LayoutElement::GlyphRun {
                                    x: x0,
                                    baseline_y: base_y,
                                    text: code_ln.clone(),
                                    font: tt_fk,
                                    width: run_w,
                                    color_rgba,
                                    span,
                                });
                            }
                        }
                        self.hlist.push(HItem::Box(LayoutBox {
                            width: total_w,
                            height: box_h,
                            depth: box_d,
                            elements: elems,
                            span,
                        }));
                        return;
                    }

                    // `fancyvrb.sty` `Verbatim` / `LVerbatim`: full-width lines at active font size.
                    self.flush_paragraph(eqtb, fonts, hyphen);
                    let avail_w = (eqtb.dimen(DimenReg::HSIZE)
                        - self.carryover.left_margin_extra
                        - self.carryover.right_margin_extra)
                        .max(Scaled::from_pt_int(80));
                    self.push_vertical_glue(GlueSpec::fixed(Scaled::from_pt_f64(5.0)), true, span);
                    if framed {
                        self.carryover.pending_vitems.push(VItem::Rule {
                            width: avail_w,
                            height: Scaled::from_pt_f64(0.4),
                            left_offset: self.carryover.left_margin_extra,
                            color_rgba,
                            span,
                        });
                        self.carryover.natural_height += Scaled::from_pt_f64(0.4);
                    }
                    let prev_bls = eqtb.skip(SkipReg::BASELINESKIP);
                    eqtb.set_skip(SkipReg::BASELINESKIP, GlueSpec::fixed(row_bls), false);
                    for code_ln in code_lines {
                        let mut row_elems = Vec::new();
                        if !code_ln.is_empty() {
                            let run_w =
                                Scaled::from_sp(char_adv.sp() * (code_ln.chars().count() as i32));
                            row_elems.push(LayoutElement::GlyphRun {
                                x: Scaled::ZERO,
                                baseline_y: Scaled::ZERO,
                                text: code_ln.clone(),
                                font: tt_fk,
                                width: run_w,
                                color_rgba,
                                span,
                            });
                        }
                        self.append_line_to_vlist(
                            BrokenLine {
                                width: avail_w,
                                height: asc,
                                depth: desc,
                                left_offset: self.carryover.left_margin_extra,
                                elements: row_elems,
                                vadjusts: Vec::new(),
                                footnotes: Vec::new(),
                                span,
                            },
                            eqtb,
                        );
                    }
                    eqtb.set_skip(SkipReg::BASELINESKIP, prev_bls, false);
                    if framed {
                        self.carryover.pending_vitems.push(VItem::Rule {
                            width: avail_w,
                            height: Scaled::from_pt_f64(0.4),
                            left_offset: self.carryover.left_margin_extra,
                            color_rgba,
                            span,
                        });
                        self.carryover.natural_height += Scaled::from_pt_f64(0.4);
                    }
                    self.push_vertical_glue(GlueSpec::fixed(Scaled::from_pt_f64(5.0)), true, span);
                    self.carryover.suppress_next_indent = true;
                    self.try_ship_pages(eqtb, fonts, false);
                    return;
                }
                self.flush_paragraph(eqtb, fonts, hyphen);
                let is_lstlisting = caption.is_some() || line_numbers;
                let avail_w = (eqtb.dimen(DimenReg::HSIZE)
                    - self.carryover.left_margin_extra
                    - self.carryover.right_margin_extra)
                    .max(Scaled::from_pt_int(80));

                if is_lstlisting {
                    // `listings.sty` (`columns=[c]fixed`, `basewidth=0.6em`, `basicstyle=\normalfont`,
                    // `\lst@numbersep=10pt` in the left margin).
                    let class_pt = eqtb.count(CountReg::CLASS_PT);
                    let (normal_pt, normal_bls) = latex_size_pt(class_pt, LatexSize::Normal);
                    let cls_kind = eqtb.count(LAYOUT_CLASS_REG) & 0xFF;
                    let basic_sz = Scaled::from_pt_f64(normal_pt);
                    let basic_fk = if cls_kind == 3 {
                        fonts
                            .slots()
                            .iter()
                            .position(|d| d.tfm_name == "LinLibertineT-tlf-ot1")
                            .map(|id| FontKey {
                                style: FontStyle::Roman,
                                size_sp: basic_sz,
                                tfm_id: id as u16,
                                expand_permille: 0,
                            })
                            .unwrap_or_else(|| FontKey::styled(FontStyle::Roman, basic_sz))
                    } else {
                        FontKey::styled(FontStyle::Roman, basic_sz)
                    };
                    let row_bls = if cls_kind == 3 {
                        Scaled::from_pt_f64(13.0)
                    } else {
                        Scaled::from_pt_f64(normal_bls)
                    };
                    let row_h = Scaled::from_sp((row_bls.sp() as f64 * 0.72).round() as i32);
                    let row_d = row_bls - row_h;
                    let cell_w = Scaled::from_pt_f64(0.6 * normal_pt);
                    let color_rgba = eqtb.color_rgba();

                    self.push_vertical_glue(GlueSpec::fixed(Scaled::from_pt_f64(6.0)), true, span);
                    if let Some(cap_str) = caption {
                        let cap_fk = FontKey::styled(FontStyle::Bold, basic_sz);
                        let cap_box = self.text_box(&cap_str, cap_fk, color_rgba, span, fonts);
                        let mut cap_elems = Vec::new();
                        let cap_x = ((avail_w - cap_box.width).sp() / 2).max(0);
                        blit_box(&mut cap_elems, &cap_box, Scaled::from_sp(cap_x), Scaled::ZERO);
                        self.append_line_to_vlist(
                            BrokenLine {
                                width: avail_w,
                                height: cap_box.height.max(Scaled::from_pt_f64(7.5)),
                                depth: cap_box.depth.max(Scaled::from_pt_f64(2.5)),
                                left_offset: self.carryover.left_margin_extra,
                                elements: cap_elems,
                                vadjusts: Vec::new(),
                                footnotes: Vec::new(),
                                span,
                            },
                            eqtb,
                        );
                        self.carryover.pending_vitems.push(VItem::Penalty(10_000));
                        self.push_vertical_glue(
                            GlueSpec::fixed(Scaled::from_pt_f64(3.0)),
                            false,
                            span,
                        );
                        self.carryover.pending_vitems.push(VItem::Penalty(10_000));
                    }

                    let code_lines: &[String] = if lines.is_empty() {
                        &[String::new()]
                    } else {
                        &lines
                    };
                    let prev_bls = eqtb.skip(SkipReg::BASELINESKIP);
                    eqtb.set_skip(SkipReg::BASELINESKIP, GlueSpec::fixed(row_bls), false);

                    for (idx, code_ln) in code_lines.iter().enumerate() {
                        let mut row_elems = Vec::with_capacity(code_ln.len() + 2);
                        if line_numbers {
                            let ln_s = format!("{}", idx + 1);
                            let nb = self.text_box(&ln_s, basic_fk, color_rgba, span, fonts);
                            let nx = -Scaled::from_pt_f64(10.0) - nb.width;
                            blit_box(&mut row_elems, &nb, nx, Scaled::ZERO);
                        }
                        let chars: Vec<char> = code_ln.chars().collect();
                        let mut col = 0usize;
                        let mut i = 0usize;
                        while i < chars.len() {
                            let ch = chars[i];
                            if ch == ' ' {
                                col += 1;
                                i += 1;
                                continue;
                            }
                            if ch == '\t' {
                                col = (col / 8 + 1) * 8;
                                i += 1;
                                continue;
                            }
                            let is_ident = ch.is_ascii_alphanumeric() || ch == '_';
                            let j = if is_ident {
                                let mut end = i + 1;
                                while end < chars.len()
                                    && (chars[end].is_ascii_alphanumeric() || chars[end] == '_')
                                {
                                    end += 1;
                                }
                                end
                            } else {
                                i + 1
                            };
                            let tok_chars = &chars[i..j];
                            let n = tok_chars.len();
                            let mut widths = Vec::with_capacity(n);
                            for &tc in tok_chars {
                                let w = if tc == '_' {
                                    Scaled::from_pt_f64(0.5 * normal_pt)
                                } else if tc.is_ascii() {
                                    fonts.glyph(basic_fk, tc as u8).width
                                } else {
                                    Scaled::from_pt_f64(0.5 * normal_pt)
                                };
                                widths.push(w);
                            }
                            let target_sp = (n as f64) * (cell_w.sp() as f64);
                            let sum_sp: f64 = widths.iter().map(|w| w.sp() as f64).sum();
                            if target_sp > sum_sp {
                                // `listings.sty` §975 `\let\do\lst@do@noligs\verbatim@nolig@list`:
                                // a following nolig character (`` ` ``, `<`, `>`, `,`, `'`, `-`) appends
                                // `\lst@nolig` (`\kern\z@`) to the current token, adding one `\hss` slot.
                                let next_is_nolig = chars
                                    .get(j)
                                    .is_some_and(|c| matches!(c, '`' | '<' | '>' | ',' | '\'' | '-'));
                                let hss_slots = if next_is_nolig { n + 2 } else { n + 1 };
                                let gap = (target_sp - sum_sp) / (hss_slots as f64);
                                let mut cur_sp = (col as f64) * (cell_w.sp() as f64) + gap;
                                for (k, &tc) in tok_chars.iter().enumerate() {
                                    row_elems.push(LayoutElement::GlyphRun {
                                        x: Scaled::from_sp(cur_sp.round() as i32),
                                        baseline_y: Scaled::ZERO,
                                        text: tc.to_string(),
                                        font: basic_fk,
                                        width: widths[k],
                                        color_rgba,
                                        span,
                                    });
                                    cur_sp += (widths[k].sp() as f64) + gap;
                                }
                            } else {
                                let mut cur_sp = (col as f64) * (cell_w.sp() as f64)
                                    - (sum_sp - target_sp) * 0.5;
                                for (k, &tc) in tok_chars.iter().enumerate() {
                                    row_elems.push(LayoutElement::GlyphRun {
                                        x: Scaled::from_sp(cur_sp.round() as i32),
                                        baseline_y: Scaled::ZERO,
                                        text: tc.to_string(),
                                        font: basic_fk,
                                        width: widths[k],
                                        color_rgba,
                                        span,
                                    });
                                    cur_sp += widths[k].sp() as f64;
                                }
                            }
                            col += n;
                            i = j;
                        }
                        self.append_line_to_vlist(
                            BrokenLine {
                                width: avail_w,
                                height: row_h,
                                depth: row_d,
                                left_offset: self.carryover.left_margin_extra,
                                elements: row_elems,
                                vadjusts: Vec::new(),
                                footnotes: Vec::new(),
                                span,
                            },
                            eqtb,
                        );
                    }
                    eqtb.set_skip(SkipReg::BASELINESKIP, prev_bls, false);
                    self.push_vertical_glue(GlueSpec::fixed(Scaled::from_pt_f64(6.0)), true, span);
                    self.carryover.suppress_next_indent = true;
                    self.try_ship_pages(eqtb, fonts, false);
                } else {
                    self.push_vertical_glue(GlueSpec::fixed(Scaled::from_pt_f64(5.0)), true, span);
                    let tt_sz = Scaled::from_pt_f64(8.2);
                    let tt_fk = FontKey::styled(FontStyle::Typewriter, tt_sz);
                    let char_adv = fonts.glyph(tt_fk, b'a').width;
                    let row_h = Scaled::from_pt_f64(10.2);
                    let pad_top = Scaled::from_pt_f64(5.0);
                    let pad_bot = Scaled::from_pt_f64(5.0);
                    let gutter_w = Scaled::from_pt_f64(6.0);
                    let max_chars = ((avail_w - gutter_w - Scaled::from_pt_f64(4.0)).sp()
                        / char_adv.sp().max(1))
                    .max(12) as usize;

                    let mut wrapped_rows: Vec<String> = Vec::with_capacity(lines.len().max(1));
                    for code_ln in &lines {
                        let chars: Vec<char> = code_ln.chars().collect();
                        if chars.is_empty() {
                            wrapped_rows.push(String::new());
                        } else if chars.len() <= max_chars {
                            wrapped_rows.push(code_ln.clone());
                        } else {
                            let first_seg: String = chars[..max_chars].iter().collect();
                            wrapped_rows.push(first_seg);
                            let cont_cap = max_chars.saturating_sub(2).max(8);
                            let mut cur = max_chars;
                            while cur < chars.len() {
                                let end = (cur + cont_cap).min(chars.len());
                                let mut seg = String::from("  ");
                                seg.extend(&chars[cur..end]);
                                wrapped_rows.push(seg);
                                cur = end;
                            }
                        }
                    }
                    if wrapped_rows.is_empty() {
                        wrapped_rows.push(String::new());
                    }

                    let n_rows = wrapped_rows.len();
                    let box_total_h =
                        pad_top + pad_bot + Scaled::from_sp(row_h.sp() * (n_rows as i32));

                    let mut elems = Vec::with_capacity(n_rows + 1);
                    elems.push(LayoutElement::VectorGraphic {
                        x: Scaled::ZERO,
                        top_y: Scaled::ZERO,
                        width: avail_w,
                        height: box_total_h,
                        ops: vec![VectorOp::Rect {
                            x: Scaled::ZERO,
                            y: Scaled::ZERO,
                            width: avail_w,
                            height: box_total_h,
                            corner_radius: Scaled::from_pt_f64(2.2),
                            stroke_rgba: Some(0xcbd5_e1ff),
                            fill_rgba: Some(0xf8fa_fcff),
                            line_width: Scaled::from_pt_f64(0.45),
                            dash: ferritex_core::DashStyle::Solid,
                        }],
                        span,
                    });

                    for (r_idx, seg_text) in wrapped_rows.iter().enumerate() {
                        let base_y = pad_top
                            + Scaled::from_sp(row_h.sp() * (r_idx as i32))
                            + Scaled::from_pt_f64(7.2);
                        if !seg_text.is_empty() {
                            let run_w =
                                Scaled::from_sp(char_adv.sp() * (seg_text.chars().count() as i32));
                            elems.push(LayoutElement::GlyphRun {
                                x: gutter_w,
                                baseline_y: base_y,
                                text: seg_text.clone(),
                                font: tt_fk,
                                width: run_w,
                                color_rgba: 0x0f17_2aff,
                                span,
                            });
                        }
                    }

                    self.append_line_to_vlist(
                        BrokenLine {
                            width: avail_w,
                            height: Scaled::ZERO,
                            depth: box_total_h,
                            left_offset: self.carryover.left_margin_extra,
                            elements: elems,
                            vadjusts: Vec::new(),
                            footnotes: Vec::new(),
                            span,
                        },
                        eqtb,
                    );
                    self.push_vertical_glue(GlueSpec::fixed(Scaled::from_pt_f64(5.0)), true, span);
                    self.carryover.suppress_next_indent = true;
                    self.try_ship_pages(eqtb, fonts, false);
                }
            }
            StomachCommand::AlgorithmicBlock {
                lines, meta, span, ..
            } => {
                self.layout_algorithmic_block(&lines, meta.as_ref(), eqtb, fonts, hyphen, span);
            }
            StomachCommand::TableOfContents {
                heading,
                entries,
                has_chapters,
                hyperref_enabled,
                toc_link_rgba,
                toc_border_rgba,
                span,
                ..
            } => {
                self.layout_table_of_contents(
                    heading,
                    &entries,
                    has_chapters,
                    hyperref_enabled,
                    toc_link_rgba,
                    toc_border_rgba,
                    eqtb,
                    fonts,
                    hyphen,
                    span,
                );
            }
            StomachCommand::BeginSubfigure { width, .. } => {
                let target_w = if width.sp() > 0 {
                    width
                } else {
                    Scaled::from_sp(eqtb.dimen(DimenReg::HSIZE).sp() / 2)
                };
                let saved = self.save_vlist_context(target_w);
                self.subfig_stack.push(saved);
            }
            StomachCommand::EndSubfigure { span } => {
                if let Some(saved) = self.subfig_stack.last() {
                    let sub_w = saved.width;
                    if !self.hlist.is_empty() || !self.char_run.is_empty() {
                        let cur_hs = eqtb.dimen(DimenReg::HSIZE);
                        eqtb.set_dimen(DimenReg::HSIZE, sub_w, false);
                        self.flush_paragraph(eqtb, fonts, hyphen);
                        eqtb.set_dimen(DimenReg::HSIZE, cur_hs, false);
                    }
                } else {
                    self.flush_paragraph(eqtb, fonts, hyphen);
                }
                if let Some(saved) = self.subfig_stack.pop() {
                    let sub_w = saved.width;
                    let sub_vitems = core::mem::take(&mut self.carryover.pending_vitems);
                    self.restore_vlist_context(saved);
                    let sub_box = pack_vitems_into_hbox(sub_vitems, sub_w, span);
                    self.hlist.push(HItem::Box(sub_box));
                }
            }
            StomachCommand::IncludeImage {
                asset_path,
                width,
                height,
                page_num,
                angle_milli_deg,
                crop,
                memo_key,
                span,
            } => {
                let img_box = if let Some(mut cached) = box_memo.get(&memo_key).cloned() {
                    self.memo_hits += 1;
                    cached.span = span;
                    if let Some(LayoutElement::Image { span: s, .. }) = cached.elements.first_mut() {
                        *s = span;
                    }
                    cached
                } else {
                    let b = LayoutBox {
                        width,
                        height,
                        depth: Scaled::ZERO,
                        elements: vec![LayoutElement::Image {
                            x: Scaled::ZERO,
                            top_y: -height,
                            width,
                            height,
                            asset_path,
                            page_num,
                            angle_milli_deg,
                            crop,
                            span,
                        }],
                        span,
                    };
                    box_memo.insert(memo_key, b.clone());
                    b
                };
                self.hlist.push(HItem::Box(img_box));
            }
            StomachCommand::TikzDiagram {
                diagram,
                evaluated_labels,
                memo_key,
                span,
            } => {
                let tikz_box = if let Some(cached) = box_memo.get(&memo_key).cloned() {
                    self.memo_hits += 1;
                    cached
                } else {
                    let mut elems = Vec::with_capacity(evaluated_labels.len() * 2 + 1);
                    elems.push(LayoutElement::VectorGraphic {
                        x: Scaled::ZERO,
                        top_y: -diagram.height,
                        width: diagram.width,
                        height: diagram.height,
                        ops: diagram.ops,
                        span,
                    });
                    let cur_fs = eqtb.font().size_sp;
                    for (lb, cell) in &evaluated_labels {
                        let scaled_fs = Scaled::from_sp(
                            ((cur_fs.sp() as i64) * (lb.font_scale_milli as i64) / 1000) as i32,
                        );
                        let cbox =
                            self.measure_table_cell(cell, scaled_fs, lb.color_rgba, fonts, span);
                        let dx = match lb.anchor {
                            TikzAnchor::Center | TikzAnchor::Above | TikzAnchor::Below => {
                                lb.x - Scaled::from_sp(cbox.width.sp() / 2)
                            }
                            TikzAnchor::Left => lb.x - cbox.width,
                            TikzAnchor::Right => lb.x,
                        };
                        let dy = match lb.anchor {
                            TikzAnchor::Above => -diagram.height + lb.y - cbox.depth,
                            TikzAnchor::Below => -diagram.height + lb.y + cbox.height,
                            _ => {
                                -diagram.height
                                    + lb.y
                                    + Scaled::from_sp((cbox.height.sp() - cbox.depth.sp()) / 2)
                            }
                        };
                        blit_box(&mut elems, &cbox, dx, dy);
                    }
                    let b = LayoutBox {
                        width: diagram.width,
                        height: diagram.height,
                        depth: Scaled::ZERO,
                        elements: elems,
                        span,
                    };
                    box_memo.insert(memo_key, b.clone());
                    b
                };
                self.hlist.push(HItem::Box(tikz_box));
            }
            StomachCommand::PdfLiteralCmd { raw, span } => {
                let b = LayoutBox {
                    width: Scaled::ZERO,
                    height: Scaled::ZERO,
                    depth: Scaled::ZERO,
                    elements: vec![LayoutElement::VectorGraphic {
                        x: Scaled::ZERO,
                        top_y: Scaled::ZERO,
                        width: Scaled::ZERO,
                        height: Scaled::ZERO,
                        ops: vec![VectorOp::RawPdfLiteral(raw)],
                        span,
                    }],
                    span,
                };
                self.hlist.push(HItem::Box(b));
            }
            StomachCommand::ColoredBox {
                fill_rgba,
                frame_rgba,
                content,
                span,
            } => {
                let pad = Scaled::from_pt_f64(3.0);
                let inner = self.measure_table_cell(
                    &content,
                    eqtb.font().size_sp,
                    eqtb.color_rgba(),
                    fonts,
                    span,
                );
                let total_w = inner.width + pad + pad;
                let box_h = inner.height + pad;
                let box_d = inner.depth + pad;
                let mut elems = Vec::with_capacity(inner.elements.len() + 2);
                let mut rect_ops = vec![VectorOp::Rect {
                    x: Scaled::ZERO,
                    y: Scaled::ZERO,
                    width: total_w,
                    height: box_h + box_d,
                    corner_radius: Scaled::ZERO,
                    stroke_rgba: frame_rgba,
                    fill_rgba: Some(fill_rgba),
                    line_width: Scaled::from_pt_f64(0.5),
                    dash: ferritex_core::DashStyle::Solid,
                }];
                elems.push(LayoutElement::VectorGraphic {
                    x: Scaled::ZERO,
                    top_y: -box_h,
                    width: total_w,
                    height: box_h + box_d,
                    ops: core::mem::take(&mut rect_ops),
                    span,
                });
                blit_box(&mut elems, &inner, pad, Scaled::ZERO);
                self.hlist.push(HItem::Box(LayoutBox {
                    width: total_w,
                    height: box_h,
                    depth: box_d,
                    elements: elems,
                    span,
                }));
            }
            StomachCommand::StartLink {
                target,
                border_rgba,
                span,
            } => {
                if self.active_link.is_none() {
                    if matches!(target, LinkTarget::ExternalUrl(_))
                        && !self.hlist.is_empty()
                        && !matches!(self.hlist.last(), Some(HItem::Glue { .. }))
                    {
                        self.hlist.push(HItem::Penalty { penalty: 25 });
                    }
                    let outer_hlist = core::mem::take(&mut self.hlist);
                    self.active_link = Some((target, border_rgba, span, outer_hlist));
                }
            }
            StomachCommand::EndLink => {
                if let Some((target, border_rgba, span, outer_hlist)) = self.active_link.take() {
                    let link_items = core::mem::replace(&mut self.hlist, outer_hlist);
                    push_breakable_link_hitems(
                        &mut self.hlist,
                        link_items,
                        target,
                        border_rgba,
                        span,
                    );
                }
            }
            StomachCommand::AnchorDest { name } => {
                self.emit_destination(name);
            }
            StomachCommand::BookmarkOutline { level, title, dest } => {
                self.pending_outlines.push(OutlineEntry {
                    level,
                    title,
                    dest,
                    page_index: 0,
                });
            }
            StomachCommand::SetColumns {
                columns,
                spanning_header,
            } => {
                // Shared-Eqtb guard: `PrimId::OneColumn` sets `COLUMN_COUNT = 1` and
                // `HSIZE = FULL_TEXTWIDTH` in `Eqtb` before `SetColumns` reaches the stomach.
                // If two-column material is still open (`active_column == 1` or `col1_vitems`
                // non-empty), flush and ship the pending two-column page under the 2-column
                // geometry first so `col1_vitems` is never dropped!
                let had_open_twocol = columns == 1
                    && eqtb.count(CountReg::COLUMN_COUNT) == 1
                    && (self.carryover.active_column == 1 || !self.carryover.col1_vitems.is_empty());
                if had_open_twocol {
                    let saved_hs = eqtb.dimen(DimenReg::HSIZE);
                    let saved_cw = eqtb.dimen(DimenReg::COLUMNWIDTH);
                    let full_tw = eqtb.dimen(DimenReg::FULL_TEXTWIDTH).max(saved_hs);
                    let sep = eqtb.dimen(DimenReg::COLUMN_SEP);
                    let col_w = Scaled::from_sp(((full_tw - sep).sp() / 2).max(65_536 * 72));
                    eqtb.set_count(CountReg::COLUMN_COUNT, 2, true);
                    eqtb.set_dimen(DimenReg::HSIZE, col_w, true);
                    eqtb.set_dimen(DimenReg::COLUMNWIDTH, col_w, true);
                    self.flush_paragraph(eqtb, fonts, hyphen);
                    self.try_ship_pages(eqtb, fonts, false);
                    if self.carryover.has_boxes_on_page || !self.carryover.col1_vitems.is_empty() {
                        self.force_ship_current_page(eqtb, fonts);
                    }
                    eqtb.set_count(CountReg::COLUMN_COUNT, 1, true);
                    eqtb.set_dimen(DimenReg::HSIZE, saved_hs, true);
                    eqtb.set_dimen(DimenReg::COLUMNWIDTH, saved_cw, true);
                } else {
                    self.flush_paragraph(eqtb, fonts, hyphen);
                    if self.carryover.has_boxes_on_page || !self.carryover.col1_vitems.is_empty() {
                        self.force_ship_current_page(eqtb, fonts);
                    }
                }
                self.carryover.active_column = 0;
                self.in_spanning_header = columns >= 2 && spanning_header;
            }
            StomachCommand::EndSpanningHeader => {
                self.flush_paragraph(eqtb, fonts, hyphen);
                self.carryover.centering = false;
                self.in_spanning_header = false;
                // latex.ltx \@topnewpage: the header's \vbox ends with \vskip -\dbltextfloatsep and
                // is placed like a top float followed by \dbltextfloatsep, so explicit trailing
                // vertical skips inside the spanning header are preserved rather than discarded.
                let mut hdr_items = core::mem::take(&mut self.carryover.pending_vitems);
                for it in hdr_items.iter_mut().rev() {
                    match it {
                        VItem::Glue { discardable, .. } => *discardable = false,
                        VItem::Penalty(_) | VItem::Whatsit(_) => {}
                        _ => break,
                    }
                }
                // The columns start fresh: their first line gets \topskip.
                self.carryover.has_boxes_on_page = false;
                self.carryover.prev_depth = Scaled::ZERO;
                self.carryover.top_spanning_height += vlist_natural_height(&hdr_items);
                self.carryover.top_spanning_vitems.extend(hdr_items);
                self.recompute_carryover_totals();
                self.inject_top_floats_at_column_start(eqtb);
            }
            StomachCommand::ColumnBreak => {
                self.flush_paragraph(eqtb, fonts, hyphen);
                self.carryover.pending_vitems.push(VItem::Penalty(-10_000));
                self.try_ship_pages(eqtb, fonts, true);
            }
            StomachCommand::SetCentering(c) => {
                self.flush_paragraph(eqtb, fonts, hyphen);
                self.carryover.centering = c;
            }
            StomachCommand::ResetCentering => {
                self.carryover.centering = false;
            }
            StomachCommand::VSplit { reg, height, context, outer_hmode, span } => {
                if let Some(b) = self.tex_vsplit(reg as usize, height, eqtb, span) {
                    self.dispose_box(b, context, outer_hmode, eqtb, fonts, span);
                } else if let BoxContext::SetBox { reg: r, global } = context {
                    eqtb.set_box_reg(r as usize, None, global);
                }
            }
            StomachCommand::DeferredWrite { stream, toks } => {
                let el = LayoutElement::Write { stream, toks: Arc::new(toks) };
                if self.in_hbox() || !self.hlist.is_empty() {
                    self.hlist.push(HItem::Whatsit(el));
                } else {
                    self.carryover.pending_vitems.push(VItem::Whatsit(el));
                    self.try_ship_pages(eqtb, fonts, false);
                }
            }
            StomachCommand::SetPrevDepth { depth } => {
                // Native mode keeps its own spacing model; TeX mode follows \prevdepth.
                if self.tex_mode {
                    self.carryover.prev_depth = depth;
                }
            }
            StomachCommand::BeginBox { kind, spec, .. } => {
                // tex.web §1083 `begin_box`: `push_nest` with an empty list (and, for an
                // \hbox, space factor 1000).
                let saved_space_factor = eqtb.count(CountReg::SPACE_FACTOR);
                let frame = if kind == BoxKind::H {
                    OpenLayoutBox {
                        kind,
                        spec,
                        saved_hlist: core::mem::take(&mut self.hlist),
                        saved_vlist: None,
                        saved_space_factor,
                    }
                } else {
                    let saved = self.save_vlist_context(eqtb.dimen(DimenReg::HSIZE));
                    // Paragraphs inside a vbox are indented as usual.
                    self.carryover.suppress_next_indent = false;
                    OpenLayoutBox {
                        kind,
                        spec,
                        saved_hlist: Vec::new(),
                        saved_vlist: Some(saved),
                        saved_space_factor,
                    }
                };
                set_space_factor(eqtb, 1000);
                self.box_stack.push(frame);
            }
            StomachCommand::EndBox {
                context,
                outer_hmode,
                span,
            } => {
                if context == BoxContext::Output {
                    self.tex_end_output(eqtb, fonts, hyphen);
                } else if let Some(b) = self.finish_open_box(eqtb, fonts, hyphen, span) {
                    self.dispose_box(b, context, outer_hmode, eqtb, fonts, span);
                }
            }
            StomachCommand::PlaceBox {
                data,
                context,
                outer_hmode,
                unwrap,
                span,
            } => {
                let stored = data.material.as_ref().and_then(|m| m.list.downcast_ref::<StoredBox>());
                // tex.web §1110 `unpackage`: \unvbox / \unhbox append the box's list itself.
                if unwrap {
                    match stored.map(|s| &s.content) {
                        Some(BoxContent::V(items)) if self.hlist.is_empty() && !self.in_hbox() => {
                            self.carryover.pending_vitems.extend(items.iter().cloned());
                            self.recompute_carryover_totals();
                            self.try_ship_pages(eqtb, fonts, false);
                            return;
                        }
                        Some(BoxContent::H(items)) if outer_hmode || self.in_hbox() || !self.hlist.is_empty() => {
                            self.hlist.extend(items.iter().cloned());
                            return;
                        }
                        _ => {}
                    }
                }
                // The register's dimensions win (`\wd0=0pt` before `\box0` is common).
                let elements = stored.map(|s| s.layout.elements.clone()).unwrap_or_default();
                let content = stored.map(|s| s.content.clone()).unwrap_or_default();
                let b = BuiltBox {
                    layout: LayoutBox {
                        width: data.width,
                        height: data.height,
                        depth: data.depth,
                        elements,
                        span,
                    },
                    is_vbox: data.is_vbox,
                    text: data.plain_text.clone(),
                    content,
                };
                self.dispose_box(b, context, outer_hmode, eqtb, fonts, span);
            }
        }
    }

    /// TeX's "main memory size" for typeset material: a paragraph or list that never ends
    /// (`\def\a{x\a}\a`) stops the run like TeX's overflow instead of growing without bound.
    #[inline]
    pub(in crate::engine) fn check_memory(&self, vm: &mut TexVm<'_>) {
        let used = self.hlist.len() + self.char_run.len() + self.carryover.pending_vitems.len();
        let cap = vm.limits().main_memory;
        if used > cap {
            vm.capacity_exceeded("main memory size", cap);
        }
    }

    #[inline]
    pub(in crate::engine) fn in_hbox(&self) -> bool {
        self.box_stack.last().is_some_and(|b| b.kind == BoxKind::H)
    }

    /// Close the innermost open box and pack its list (tex.web §1086 `package`).
    pub(in crate::engine) fn finish_open_box(
        &mut self,
        eqtb: &mut Eqtb,
        fonts: &FontSystem,
        hyphen: &HyphenationDict,
        span: SourceSpan,
    ) -> Option<BuiltBox> {
        if self.box_stack.last()?.kind != BoxKind::H {
            // §1085: the `}` of a vbox ends its paragraph (`end_graf`).
            self.flush_paragraph(eqtb, fonts, hyphen);
        }
        let frame = self.box_stack.pop()?;
        set_space_factor(eqtb, frame.saved_space_factor);
        Some(match frame.saved_vlist {
            None => {
                let items = core::mem::replace(&mut self.hlist, frame.saved_hlist);
                let kept = if self.tex_mode { BoxContent::H(items.clone()) } else { BoxContent::None };
                let mut b = hpack(items, frame.spec, span);
                if let BoxSpec::Transform(tspec) = frame.spec {
                    scale_layout_box(&mut b.layout, tspec, fonts);
                }
                b.content = kept;
                b
            }
            Some(saved) => {
                let vitems = core::mem::take(&mut self.carryover.pending_vitems);
                self.restore_vlist_context(saved);
                if self.tex_mode {
                    // TeX's vpack keeps trailing glue and sets glue by order (§668).
                    let vtop = frame.kind == BoxKind::Vtop;
                    let layout = tex_vpack(&vitems, frame.spec, eqtb.dimen(DimenReg::BOX_MAX_DEPTH), vtop, span);
                    BuiltBox { layout, is_vbox: true, text: String::new(), content: BoxContent::V(vitems) }
                } else {
                    vpack(vitems, frame.spec, frame.kind == BoxKind::Vtop, span)
                }
            }
        })
    }

    /// Drop every open box (end of input inside a box, or a run stopped by a fatal error).
    pub(in crate::engine) fn abandon_open_boxes(&mut self) {
        self.char_run.clear();
        while let Some(frame) = self.box_stack.pop() {
            match frame.saved_vlist {
                None => self.hlist = frame.saved_hlist,
                Some(saved) => {
                    self.carryover.pending_vitems.clear();
                    self.restore_vlist_context(saved);
                }
            }
        }
    }

    /// tex.web §1075 `box_end`: store the box in a register or append it to the current list.
    pub(in crate::engine) fn dispose_box(
        &mut self,
        b: BuiltBox,
        context: BoxContext,
        outer_hmode: bool,
        eqtb: &mut Eqtb,
        fonts: &FontSystem,
        span: SourceSpan,
    ) {
        let (down, right) = match context {
            BoxContext::SetBox { reg, global } => {
                let stored = StoredBox { layout: b.layout, content: b.content };
                let fingerprint = det_hash128(&stored);
                let data = BoxRegData {
                    is_vbox: b.is_vbox,
                    width: stored.layout.width,
                    height: stored.layout.height,
                    depth: stored.layout.depth,
                    tokens: Vec::new(),
                    plain_text: b.text,
                    material: Some(BoxMaterial {
                        fingerprint,
                        list: Arc::new(stored),
                    }),
                };
                eqtb.set_box_reg(reg as usize, Some(Arc::new(data)), global);
                return;
            }
            BoxContext::Discard | BoxContext::Output => return,
            BoxContext::ShipOut => {
                self.tex_ship_out(b.layout, eqtb);
                return;
            }
            BoxContext::Append => (Scaled::ZERO, Scaled::ZERO),
            BoxContext::Shift(s) => (s, Scaled::ZERO),
            BoxContext::MoveRight(s) => (Scaled::ZERO, s),
        };
        let lb = b.layout;
        if outer_hmode || self.in_hbox() || !self.hlist.is_empty() {
            if self.hlist.is_empty()
                && (!self.float_stack.is_empty() || !self.subfig_stack.is_empty())
            {
                // `latex.ltx` `\@floatboxreset` / `\@setminipage` sets `\parindent\z@` inside floats and minipages.
                self.carryover.suppress_next_indent = true;
            }
            // §1076: in horizontal mode the box goes into the list, shifted down by `down`;
            // the list sees height `h - down` and depth `d + down` (§653).
            let mut elements = Vec::with_capacity(lb.elements.len());
            blit_box(&mut elements, &lb, Scaled::ZERO, down);
            self.hlist.push(HItem::Box(LayoutBox {
                width: lb.width,
                height: lb.height - down,
                depth: lb.depth + down,
                elements,
                span,
            }));
            set_space_factor(eqtb, 1000);
        } else {
            // §1076: in vertical mode the box is appended with interline glue (§679).
            let line = BrokenLine {
                width: lb.width,
                height: lb.height,
                depth: lb.depth,
                left_offset: right,
                elements: lb.elements,
                vadjusts: Vec::new(),
                footnotes: Vec::new(),
                span,
            };
            self.append_line_to_vlist(line, eqtb);
            self.try_ship_pages(eqtb, fonts, false);
        }
    }
}
