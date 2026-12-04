//! Characters, ligatures/kerns, the space factor, paragraphs, display math and vertical glue.

use super::*;

impl StomachBuilder {
    /// Add a character to the current ligature/kern run (tex.web §1034). A character outside
    /// the font's 7-bit range (an accented letter from Unicode input) stands for TeX's
    /// `\accent` construction: it is set on its own, without ligatures or kerns.
    /// tex.web §1113: after a character or ligature, a kern of its italic correction
    /// (explicit, so it ends a word for hyphenation).
    pub(in crate::engine) fn push_italic_correction(&mut self, fonts: &FontSystem) {
        if let Some(HItem::Glyph {
            font,
            tfm_code,
            ch,
            lig,
            ..
        }) = self.hlist.last()
        {
            // An accented letter set from Unicode has the base letter's correction.
            let code = if ch.is_ascii() || lig.is_some() {
                Some(*tfm_code)
            } else {
                unicode_accent_base_ascii(*ch)
            };
            let italic = code.map_or(Scaled::ZERO, |c| fonts.glyph(*font, c).italic);
            self.hlist.push(HItem::Kern {
                width: italic,
                explicit: true,
            });
        }
    }

    pub(in crate::engine) fn try_compose_combining_char(
        &mut self,
        comb: char,
        font: FontKey,
        color_rgba: u32,
        span: SourceSpan,
        eqtb: &mut Eqtb,
        fonts: &FontSystem,
    ) -> bool {
        if let Some(last_pc) = self.char_run.last().map(|pc| (pc.code as char, pc.color_rgba, pc.span)) {
            if let Some(composed) = compose_combining_accent(last_pc.0, comb) {
                let run_font = self.char_run_font;
                self.char_run.pop();
                self.flush_char_run(fonts);
                self.hlist.push(isolated_glyph(
                    composed,
                    run_font,
                    last_pc.1,
                    last_pc.2.merge(span),
                    fonts,
                ));
                set_space_factor(eqtb, 1000);
                return true;
            }
        }
        if let Some(HItem::Glyph {
            ch: prev_ch,
            font: prev_fk,
            color_rgba: prev_col,
            span: prev_sp,
            lig: None,
            ..
        }) = self.hlist.last().cloned()
        {
            if let Some(composed) = compose_combining_accent(prev_ch, comb) {
                self.hlist.pop();
                self.hlist.push(isolated_glyph(
                    composed,
                    prev_fk,
                    prev_col,
                    prev_sp.merge(span),
                    fonts,
                ));
                set_space_factor(eqtb, 1000);
                return true;
            }
        }
        let _ = (font, color_rgba);
        false
    }

    pub(in crate::engine) fn push_char_with_lig_kern(
        &mut self,
        ch: char,
        font: FontKey,
        color_rgba: u32,
        span: SourceSpan,
        fonts: &FontSystem,
    ) {
        // Non-ASCII characters, and characters in the math fonts (text symbols taken from
        // cmsy/cmmi as \ensuremath does), are set on their own with their font's slot.
        if !ch.is_ascii()
            || matches!(font.style, FontStyle::MathSymbol | FontStyle::MathItalic | FontStyle::MathExtension)
            || fonts.slot_tfm_name(font.tfm_id).starts_with("tc")
        {
            self.flush_char_run(fonts);
            self.hlist.push(isolated_glyph(ch, font, color_rgba, span, fonts));
            return;
        }
        if self.char_run.first().is_some_and(|c| c.color_rgba != color_rgba) || self.char_run_font != font {
            self.flush_char_run(fonts);
        }
        self.char_run_font = font;
        self.char_run.push(PendingChar {
            code: ch as u8,
            color_rgba,
            span,
        });
    }

    /// End the current ligature/kern run: its characters go into the list with the
    /// ligatures, kerns and discretionaries TeX's main loop makes (§1034–§1040).
    pub(in crate::engine) fn flush_char_run(&mut self, fonts: &FontSystem) {
        if self.char_run.is_empty() {
            return;
        }
        let run = core::mem::take(&mut self.char_run);
        let font = self.char_run_font;
        let codes: Vec<u8> = run.iter().map(|c| c.code).collect();
        let nodes = ligkern::main_loop(
            fonts.tfm_for_key(font),
            font.size_sp,
            &codes,
            ligkern::hyphen_char(font, fonts),
            !self.in_hbox(),
        );
        ligkern::lk_to_hitems(nodes, font, fonts, &mut self.hlist, &|i| {
            let c = &run[i.min(run.len() - 1)];
            (c.color_rgba, c.span)
        });
        // Keep the buffer's allocation for the next run.
        self.char_run = run;
        self.char_run.clear();
    }

    pub(in crate::engine) fn make_marker_box(
        &self,
        text: &str,
        font: FontKey,
        color_rgba: u32,
        span: SourceSpan,
        fonts: &FontSystem,
    ) -> LayoutBox {
        let mut w = Scaled::ZERO;
        let mut h = Scaled::ZERO;
        let mut d = Scaled::ZERO;
        for ch in text.chars() {
            let gm = if (ch as u32) <= 127 {
                fonts.glyph(font, ch as u8)
            } else {
                ferritex_fonts::GlyphMetrics {
                    width: Scaled::from_sp(((font.size_sp.sp() as f64) * 0.5) as i32),
                    height: Scaled::from_sp(((font.size_sp.sp() as f64) * 0.65) as i32),
                    depth: Scaled::ZERO,
                    italic: Scaled::ZERO,
                }
            };
            w += gm.width;
            h = h.max(gm.height);
            d = d.max(gm.depth);
        }
        LayoutBox {
            width: w,
            height: h,
            depth: d,
            elements: vec![LayoutElement::GlyphRun {
                x: Scaled::ZERO,
                baseline_y: Scaled::ZERO,
                text: text.to_string(),
                font,
                width: w,
                color_rgba,
                span,
            }],
            span,
        }
    }

    /// LaTeX's `\addvspace`: after glue of nonzero natural width keep the larger of the two
    /// (`\@xaddvskip`), else add the glue.
    pub(in crate::engine) fn addvspace(&mut self, spec: GlueSpec, span: SourceSpan) {
        if let Some(VItem::Glue { spec: last, .. }) = self.carryover.pending_vitems.last() {
            if last.width.sp() > 0 {
                if spec.width > last.width {
                    let last = *last;
                    self.carryover.pending_vitems.pop();
                    self.carryover.natural_height -= last.width;
                    self.push_vertical_glue(spec, true, span);
                }
                return;
            }
        }
        self.push_vertical_glue(spec, true, span);
    }

    /// `text` set in an `\\hbox` at natural width (ligatures and kerns as in paragraphs).
    pub(in crate::engine) fn text_box(&self, text: &str, font: FontKey, color: u32, span: SourceSpan, fonts: &FontSystem) -> LayoutBox {
        let mut items = Vec::new();
        typeset_text_hitems(&mut items, text, font, color, span, fonts, false, None);
        pack_hitems_natural(items, span)
    }

    pub(in crate::engine) fn typeset_standalone_block(
        &mut self,
        text: &str,
        font: FontKey,
        baselineskip: Scaled,
        centered: bool,
        eqtb: &mut Eqtb,
        fonts: &FontSystem,
        hyphen: &HyphenationDict,
        span: SourceSpan,
    ) {
        let saved_font = eqtb.font();
        let saved_bs = eqtb.skip(SkipReg::BASELINESKIP);
        let saved_center = self.carryover.centering;
        let saved_noind = self.carryover.suppress_next_indent;

        eqtb.set_font(font, false);
        eqtb.set_skip(SkipReg::BASELINESKIP, GlueSpec::fixed(baselineskip), false);
        self.carryover.centering = centered;
        self.carryover.suppress_next_indent = true;

        for ch in text.chars() {
            if ch == ' ' {
                self.flush_char_run(fonts);
                let g = fonts.space_glue(font);
                self.hlist.push(HItem::Glue { spec: g, span });
            } else if ch == '\u{2003}' {
                // \quad
                self.flush_char_run(fonts);
                self.hlist.push(HItem::Kern {
                    width: fonts.em_quad(font),
                    explicit: true,
                });
            } else if ch == '\n' {
                // \\ : end the line here.
                self.flush_char_run(fonts);
                self.hlist.push(HItem::Glue { spec: GlueSpec::hfil(), span });
                self.hlist.push(HItem::Penalty { penalty: -10_000 });
            } else {
                self.push_char_with_lig_kern(ch, font, eqtb.color_rgba(), span, fonts);
            }
        }
        self.flush_paragraph(eqtb, fonts, hyphen);

        self.carryover.centering = saved_center;
        self.carryover.suppress_next_indent = saved_noind;
        eqtb.set_font(saved_font, false);
        eqtb.set_skip(SkipReg::BASELINESKIP, saved_bs, false);
    }

    fn drain_pending_after_par_floats(&mut self, eqtb: &mut Eqtb) {
        if self.pending_after_par_floats.is_empty()
            || !self.float_stack.is_empty()
            || !self.subfig_stack.is_empty()
            || self.in_hbox()
        {
            return;
        }
        let deferred = core::mem::take(&mut self.pending_after_par_floats);
        for (spec_str, vitems, fh) in deferred {
            self.enqueue_or_place_float(&spec_str, false, vitems, fh, eqtb);
        }
    }

    pub(in crate::engine) fn flush_paragraph(
        &mut self,
        eqtb: &mut Eqtb,
        fonts: &FontSystem,
        hyphen: &HyphenationDict,
    ) {
        self.flush_char_run(fonts);
        if self.in_hbox() {
            // TeX's `\par` does nothing in restricted horizontal mode (tex.web §1094).
            return;
        }
        // The next paragraph starts with space factor 1000 (§1091).
        set_space_factor(eqtb, 1000);
        if self.hlist.is_empty() {
            if !self.pending_after_par_floats.is_empty() {
                self.drain_pending_after_par_floats(eqtb);
                self.try_ship_pages(eqtb, fonts, false);
            }
            return;
        }
        let indent = if self.carryover.suppress_next_indent || self.carryover.centering {
            Scaled::ZERO
        } else {
            eqtb.dimen(DimenReg::PARINDENT)
        };
        self.carryover.suppress_next_indent = false;

        // Text after a display continues the paragraph (§1200): no new \parskip.
        let resumed = core::mem::take(&mut self.carryover.resumed_after_display);
        let parskip = eqtb.skip(SkipReg::PARSKIP);
        if !resumed
            && self.carryover.has_boxes_on_page
            && (parskip.width.sp() != 0 || parskip.stretch.sp() != 0)
        {
            self.push_vertical_glue(parskip, true, SourceSpan::default());
        }

        let params = ParagraphParams {
            hsize: eqtb.dimen(DimenReg::HSIZE),
            // \leftskip, \rightskip and \hangindent are applied by the line breaker itself.
            left_margin: self.carryover.left_margin_extra,
            right_margin: self.carryover.right_margin_extra,
            first_line_indent: indent,
            pretolerance: eqtb.count(CountReg::PRETOLERANCE),
            tolerance: eqtb.count(CountReg::TOLERANCE),
            emergency_stretch: eqtb.dimen(DimenReg::EMERGENCY_STRETCH),
            line_penalty: eqtb.count(CountReg::LINE_PENALTY),
            hyphen_penalty: eqtb.count(CountReg::HYPHEN_PENALTY),
            left_hyphen_min: eqtb.count(CountReg::LEFT_HYPHEN_MIN).max(1) as usize,
            right_hyphen_min: eqtb.count(CountReg::RIGHT_HYPHEN_MIN).max(1) as usize,
            centered: self.carryover.centering,
            protrude_chars: eqtb.count(CountReg::PDF_PROTRUDE_CHARS) > 0,
            adjust_spacing: eqtb.count(CountReg::PDF_ADJUST_SPACING) > 0,
            expand_stretch_milli: eqtb.count(CountReg::FONT_EXPAND_STRETCH).max(0),
            expand_shrink_milli: eqtb.count(CountReg::FONT_EXPAND_SHRINK).max(0),
            expand_step_milli: eqtb.count(CountReg::FONT_EXPAND_STEP).max(1),
            ..ParagraphParams::default()
        }
        .with_eqtb_extras(eqtb);
        // TeX resets \hangindent and \hangafter after each paragraph (§1070).
        if params.hang_indent.sp() != 0 {
            eqtb.set_dimen(DimenReg::HANG_INDENT, Scaled::ZERO, false);
        }
        if params.hang_after != 1 {
            eqtb.set_count(CountReg::HANG_AFTER, 1, false);
        }

        let items = core::mem::take(&mut self.hlist);
        let mut lines =
            break_paragraph_with_eqtb(&items, &params, Some(hyphen), Some(fonts), Some(eqtb));
        if eqtb.count(CountReg::COLUMN_COUNT) >= 2 && params.emergency_stretch == Scaled::ZERO {
            let has_overfull = lines.iter().any(|l| {
                let lim = params.hsize - l.left_offset - params.right_margin + Scaled::from_pt_int(8);
                l.elements.iter().any(|el| match el {
                    LayoutElement::GlyphRun { x, width, .. }
                    | LayoutElement::Rule { x, width, .. }
                    | LayoutElement::Image { x, width, .. }
                    | LayoutElement::VectorGraphic { x, width, .. } => *x + *width > lim,
                    _ => false,
                })
            });
            if has_overfull {
                let mut sloppy_params = params;
                sloppy_params.emergency_stretch = Scaled::from_pt_int(36);
                lines = break_paragraph_with_eqtb(
                    &items,
                    &sloppy_params,
                    Some(hyphen),
                    Some(fonts),
                    Some(eqtb),
                );
            }
        }
        let num_lines = lines.len();

        for (idx, mut line) in lines.into_iter().enumerate() {
            // tex.web §889: every line is an \hbox to the line width; seen from the vertical
            // list it spans \hsize together with its shift.
            line.width = params.hsize - line.left_offset;
            let vadjusts = core::mem::take(&mut line.vadjusts);
            self.append_line_to_vlist(line, eqtb);
            for (g, star, sp) in vadjusts {
                self.push_vertical_glue(g, !star, sp);
            }
            if num_lines >= 2 && idx == 0 {
                self.carryover
                    .pending_vitems
                    .push(VItem::Penalty(eqtb.count(CountReg::CLUB_PENALTY)));
            } else if num_lines >= 2 && idx + 2 == num_lines {
                self.carryover
                    .pending_vitems
                    .push(VItem::Penalty(eqtb.count(CountReg::WIDOW_PENALTY)));
            }
        }

        if eqtb.count(CountReg::ITEM_DEPTH) == 0 && self.carryover.right_margin_extra.sp() == 0 {
            self.carryover.left_margin_extra = Scaled::ZERO;
        }

        self.drain_pending_after_par_floats(eqtb);
        self.try_ship_pages(eqtb, fonts, false);
    }

    /// A displayed formula interrupting (or starting) a paragraph: tex.web §1145–§1146 (the
    /// paragraph so far becomes lines; `\predisplaysize` from its last line) and §1199–§1205
    /// (placement, skips, equation numbers), or amsmath's multi-row displays.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::engine) fn display_math(
        &mut self,
        rows: &[ferritex_vm::DisplayRow],
        kind: ferritex_vm::DisplayKind,
        from_bracket: bool,
        env: &ferritex_vm::MathEnv,
        color_rgba: u32,
        span: SourceSpan,
        eqtb: &mut Eqtb,
        fonts: &FontSystem,
        hyphen: &HyphenationDict,
    ) {
        let hsize = eqtb.dimen(DimenReg::HSIZE);
        let s = self.carryover.left_margin_extra;
        let z = hsize - s - self.carryover.right_margin_extra;
        let quad = fonts.em_quad(eqtb.font());
        let mut pre_display_size = Scaled::from_sp(-0x3FFF_FFFF);
        let resumed = core::mem::take(&mut self.carryover.resumed_after_display);
        let suppressed = self.carryover.suppress_next_indent;
        let makebox = from_bracket && !env.amsmath;
        if self.hlist.is_empty() && resumed {
            // Right after another display TeX is in the paragraph that display resumed
            // (§1200), still empty: `$$` adds nothing and p = -max_dimen (§1145).
        } else if self.hlist.is_empty() && suppressed && !makebox {
            // `$$` in vertical mode starts a paragraph (\parskip, §1091); after `\noindent`,
            // or a heading whose \everypar removes the indentation, it is empty and adds no
            // line (§1145).
            self.carryover.suppress_next_indent = false;
            let parskip = eqtb.skip(SkipReg::PARSKIP);
            if self.carryover.has_boxes_on_page && parskip != GlueSpec::ZERO {
                self.push_vertical_glue(parskip, true, span);
            }
        } else if self.hlist.is_empty() {
            // Otherwise that paragraph holds the indentation (§1090, §1145); LaTeX's `\[`
            // without amsmath adds `\nointerlineskip\makebox[.6\linewidth]{}` instead.
            let indent = if suppressed || self.carryover.centering {
                Scaled::ZERO
            } else {
                eqtb.dimen(DimenReg::PARINDENT)
            };
            self.carryover.suppress_next_indent = false;
            let parskip = eqtb.skip(SkipReg::PARSKIP);
            if self.carryover.has_boxes_on_page && parskip != GlueSpec::ZERO {
                self.push_vertical_glue(parskip, true, span);
            }
            if makebox {
                self.carryover.prev_depth = IGNORE_DEPTH;
            }
            let wide = if makebox {
                Scaled::xn_over_d(z.sp(), 6, 10)
            } else {
                Scaled::ZERO
            };
            self.append_line_to_vlist(
                BrokenLine {
                    width: hsize,
                    height: Scaled::ZERO,
                    depth: Scaled::ZERO,
                    left_offset: Scaled::ZERO,
                    elements: Vec::new(),
                    vadjusts: Vec::new(),
                    footnotes: Vec::new(),
                    span,
                },
                eqtb,
            );
            pre_display_size = s + indent + wide + quad + quad;
        } else {
            self.flush_paragraph(eqtb, fonts, hyphen);
            // §1146: the end of the last visible item of the paragraph's last line, plus 2em.
            let last = self.carryover.pending_vitems.iter().rev().find_map(|v| match v {
                VItem::Line(l) => Some(l),
                _ => None,
            });
            if let Some(l) = last {
                let mut right = Scaled::ZERO;
                for el in &l.elements {
                    let r = match el {
                        LayoutElement::GlyphRun { x, width, .. }
                        | LayoutElement::Rule { x, width, .. }
                        | LayoutElement::Image { x, width, .. }
                        | LayoutElement::VectorGraphic { x, width, .. } => *x + *width,
                        _ => Scaled::ZERO,
                    };
                    right = right.max(r);
                }
                pre_display_size = l.left_offset + right + quad + quad;
            }
        }
        let dc = DisplayContext {
            pre_display_size,
            display_width: z,
            display_indent: s,
            above_skip: eqtb.skip(SkipReg::ABOVE_DISPLAY_SKIP),
            below_skip: eqtb.skip(SkipReg::BELOW_DISPLAY_SKIP),
            above_short_skip: eqtb.skip(SkipReg::ABOVE_DISPLAY_SHORT_SKIP),
            below_short_skip: eqtb.skip(SkipReg::BELOW_DISPLAY_SHORT_SKIP),
            baselineskip: eqtb.skip(SkipReg::BASELINESKIP).width,
            pre_display_penalty: eqtb.count(CountReg::PREDISPLAY_PENALTY),
            post_display_penalty: eqtb.count(CountReg::POSTDISPLAY_PENALTY),
            tag_font: FontKey::styled(FontStyle::Roman, eqtb.font().size_sp),
        };
        for piece in layout_display(rows, kind, env, &dc, color_rgba, fonts, span) {
            match piece {
                DisplayPiece::Penalty(p) => self.carryover.pending_vitems.push(VItem::Penalty(p)),
                DisplayPiece::Glue(g) => self.push_vertical_glue(g, true, span),
                DisplayPiece::Line {
                    elements,
                    height,
                    depth,
                    spacing,
                } => {
                    if let DisplaySpacing::Spread { jot, first } = spacing {
                        // amsmath's `\openup\jot` interline glue (and `\@display@init`'s
                        // correction before the first row).
                        if self.carryover.prev_depth != IGNORE_DEPTH && self.carryover.has_boxes_on_page {
                            let bs = eqtb.skip(SkipReg::BASELINESKIP);
                            let ls = eqtb.skip(SkipReg::LINESKIP);
                            let lsl = eqtb.dimen(DimenReg::LINESKIP_LIMIT);
                            let gap = bs.width + jot - self.carryover.prev_depth - height;
                            let mut g = if gap >= lsl + jot {
                                GlueSpec { width: gap, ..bs }
                            } else {
                                GlueSpec {
                                    width: ls.width + jot,
                                    ..ls
                                }
                            };
                            if first {
                                g.width -= jot;
                            }
                            self.push_vertical_glue(g, true, span);
                            self.carryover.prev_depth = IGNORE_DEPTH;
                        }
                    }
                    self.append_line_to_vlist(
                        BrokenLine {
                            width: hsize,
                            height,
                            depth,
                            left_offset: Scaled::ZERO,
                            elements,
                            vadjusts: Vec::new(),
                            footnotes: Vec::new(),
                            span,
                        },
                        eqtb,
                    );
                }
            }
        }
        self.carryover.suppress_next_indent = true;
        self.try_ship_pages(eqtb, fonts, false);
        self.carryover.resumed_after_display = true;
    }

    pub(in crate::engine) fn append_line_to_vlist(&mut self, line: BrokenLine, eqtb: &mut Eqtb) {
        // A line on the vertical list ends the paragraph a display resumed.
        self.carryover.resumed_after_display = false;
        if self.carryover.prev_depth <= IGNORE_DEPTH {
            // tex.web §679: no interline glue after a rule (or at the start of a vbox).
        } else if self.carryover.has_boxes_on_page || self.tex_mode {
            // In TeX mode interline glue depends on \prevdepth only (§679); \topskip is the
            // page builder's business (§1001).
            let bs = eqtb.skip(SkipReg::BASELINESKIP);
            let lineskip_limit = eqtb.dimen(DimenReg::LINESKIP_LIMIT);
            let gap = bs.width - self.carryover.prev_depth - line.height;
            let interline_glue = if gap >= lineskip_limit {
                GlueSpec { width: gap, ..bs }
            } else {
                eqtb.skip(SkipReg::LINESKIP)
            };
            self.push_vertical_glue(interline_glue, true, line.span);
        } else if self.box_stack.is_empty() {
            let topskip = eqtb.skip(SkipReg::TOPSKIP).width;
            let top_adj = (topskip - line.height).max(Scaled::ZERO);
            if top_adj.sp() > 0 {
                self.push_vertical_glue(GlueSpec::fixed(top_adj), false, line.span);
            }
        }

        let line_total = line.height + line.depth;
        self.carryover.prev_depth = line.depth;
        eqtb.set_dimen(DimenReg::PREV_DEPTH, line.depth, false);
        self.carryover.natural_height += line_total;
        self.carryover.has_boxes_on_page = true;
        self.carryover.pending_vitems.push(VItem::Line(line));
    }

    pub(in crate::engine) fn push_vertical_glue(&mut self, spec: GlueSpec, discardable: bool, span: SourceSpan) {
        // In TeX mode the page builder discards glue at the top of a page (§1000).
        if !self.carryover.has_boxes_on_page && discardable && !self.tex_mode {
            return;
        }
        self.carryover.natural_height += spec.width;
        if spec.stretch_order == GlueOrder::Normal {
            self.carryover.total_stretch += spec.stretch;
        }
        if spec.shrink_order == GlueOrder::Normal {
            self.carryover.total_shrink += spec.shrink;
        }
        self.carryover.pending_vitems.push(VItem::Glue {
            spec,
            discardable,
            span,
        });
    }

    pub(in crate::engine) fn save_vlist_context(&mut self, width: Scaled) -> SavedVListContext {
        let saved = SavedVListContext {
            hlist: core::mem::take(&mut self.hlist),
            vitems: core::mem::take(&mut self.carryover.pending_vitems),
            natural_height: self.carryover.natural_height,
            total_stretch: self.carryover.total_stretch,
            total_shrink: self.carryover.total_shrink,
            prev_depth: self.carryover.prev_depth,
            has_boxes_on_page: self.carryover.has_boxes_on_page,
            centering: self.carryover.centering,
            suppress_next_indent: self.carryover.suppress_next_indent,
            resumed_after_display: self.carryover.resumed_after_display,
            col_top_float_height: self.carryover.col_top_float_height,
            col_top_float_items_len: self.carryover.col_top_float_items_len,
            width,
        };
        self.carryover.resumed_after_display = false;
        self.carryover.natural_height = Scaled::ZERO;
        self.carryover.total_stretch = Scaled::ZERO;
        self.carryover.total_shrink = Scaled::ZERO;
        // §1083: a new vertical list starts with prev_depth = ignore_depth (TeX mode).
        self.carryover.prev_depth = if self.tex_mode { IGNORE_DEPTH } else { Scaled::ZERO };
        self.carryover.has_boxes_on_page = false;
        self.carryover.centering = false;
        self.carryover.suppress_next_indent = true;
        self.carryover.col_top_float_height = Scaled::ZERO;
        self.carryover.col_top_float_items_len = 0;
        saved
    }

    pub(in crate::engine) fn restore_vlist_context(&mut self, saved: SavedVListContext) {
        self.hlist = saved.hlist;
        self.carryover.pending_vitems = saved.vitems;
        self.carryover.natural_height = saved.natural_height;
        self.carryover.total_stretch = saved.total_stretch;
        self.carryover.total_shrink = saved.total_shrink;
        self.carryover.prev_depth = saved.prev_depth;
        self.carryover.has_boxes_on_page = saved.has_boxes_on_page;
        self.carryover.centering = saved.centering;
        self.carryover.suppress_next_indent = saved.suppress_next_indent;
        self.carryover.resumed_after_display = saved.resumed_after_display;
        self.carryover.col_top_float_height = saved.col_top_float_height;
        self.carryover.col_top_float_items_len = saved.col_top_float_items_len;
    }

    pub(in crate::engine) fn emit_destination(&mut self, name: String) {
        let dest_el = LayoutElement::Destination {
            name,
            x: Scaled::ZERO,
            top_y: -Scaled::from_pt_int(10),
        };
        if !self.hlist.is_empty() {
            self.hlist.push(HItem::Box(LayoutBox {
                width: Scaled::ZERO,
                height: Scaled::ZERO,
                depth: Scaled::ZERO,
                elements: vec![dest_el],
                span: SourceSpan::default(),
            }));
        } else if let Some(VItem::Line(last_line)) = self
            .carryover
            .pending_vitems
            .iter_mut()
            .rev()
            .find(|v| matches!(v, VItem::Line(_)))
        {
            last_line.elements.push(dest_el);
        } else {
            self.carryover.pending_vitems.push(VItem::Line(BrokenLine {
                width: Scaled::ZERO,
                height: Scaled::ZERO,
                depth: Scaled::ZERO,
                left_offset: Scaled::ZERO,
                elements: vec![dest_el],
                vadjusts: Vec::new(),
                footnotes: Vec::new(),
                span: SourceSpan::default(),
            }));
        }
    }
}

/// `adjust_space_factor` (tex.web §1034) for a character with code `code`, or for an
/// accented letter (`None`), which like TeX's `\accent` sets the space factor to 1000
/// (§1123). The space factor lives in `\spacefactor`, which the VM reads and sets too.
pub(in crate::engine) fn adjust_space_factor(eqtb: &mut Eqtb, code: Option<u8>) {
    let new = match code {
        None => 1000,
        Some(c) => next_space_factor(
            eqtb.count(CountReg::SPACE_FACTOR),
            eqtb.code(CodeTable::SfCode, c as usize),
        ),
    };
    set_space_factor(eqtb, new);
}

/// The space factor after a character with `\sfcode` `main_s` (§1034): 0 leaves it alone, and
/// it never jumps from below 1000 to above (no extra space after "U.S." with a capital S).
pub(in crate::engine) fn next_space_factor(cur: i32, main_s: i32) -> i32 {
    if main_s == 1000 {
        1000
    } else if main_s < 1000 {
        if main_s > 0 {
            main_s
        } else {
            cur
        }
    } else if cur < 1000 {
        1000
    } else {
        main_s
    }
}

/// Set the space factor (not undone by the end of a group: it belongs to the list, §213).
pub(in crate::engine) fn set_space_factor(eqtb: &mut Eqtb, sf: i32) {
    if eqtb.count(CountReg::SPACE_FACTOR) != sf {
        eqtb.set_count(CountReg::SPACE_FACTOR, sf, true);
    }
}

/// The glue for a space with space factor `sf` (tex.web §1041–§1044): `\spaceskip` or the
/// font's interword glue; from 2000 on `\xspaceskip` or that glue plus the font's extra space;
/// otherwise the stretch scaled by sf/1000 and the shrink by 1000/sf.
pub(in crate::engine) fn interword_glue(font: FontKey, sf: i32, eqtb: &Eqtb, fonts: &FontSystem) -> GlueSpec {
    let space_skip = eqtb.skip(SkipReg::SPACE_SKIP);
    let base = if space_skip == GlueSpec::ZERO {
        fonts.space_glue(font)
    } else {
        space_skip
    };
    if sf == 1000 {
        return base;
    }
    let xspace_skip = eqtb.skip(SkipReg::XSPACE_SKIP);
    if sf >= 2000 && xspace_skip != GlueSpec::ZERO {
        return xspace_skip;
    }
    let sf = sf.max(1) as i64;
    let mut g = base;
    if sf >= 2000 {
        g.width += fonts.tfm_for_key(font).font_dimen(7, font.size_sp);
    }
    // `xn_over_d` truncates like Rust's integer division.
    g.stretch = Scaled::from_sp((g.stretch.sp() as i64 * sf / 1000) as i32);
    g.shrink = Scaled::from_sp((g.shrink.sp() as i64 * 1000 / sf) as i32);
    g
}

/// A character outside the font's 7-bit range (an accented letter from Unicode input, set
/// like TeX's `\accent` construction): no ligatures or kerns; the base letter's metrics.
/// The TFM slot of `ch` in a Computer Modern font of `style` (OT1 for text fonts, OMS for
/// cmsy, OML for cmmi), for the characters LaTeX's text symbols use.
pub(in crate::engine) fn cm_symbol_code(ch: char, style: FontStyle) -> Option<u8> {
    match style {
        FontStyle::MathSymbol => Some(match ch {
            '\\' => 0x6e,
            '|' => 0x6a,
            '{' => 0x66,
            '}' => 0x67,
            '\u{2022}' => 0x0f,
            '\u{00b7}' => 0x01,
            '\u{2217}' => 0x03,
            '\u{00a7}' => 0x78,
            '\u{00b6}' => 0x7b,
            '\u{2020}' => 0x79,
            '\u{2021}' => 0x7a,
            _ => return None,
        }),
        FontStyle::MathItalic => Some(match ch {
            '<' => 0x3c,
            '>' => 0x3e,
            _ => return None,
        }),
        FontStyle::Typewriter | FontStyle::MathExtension => None,
        _ => Some(match ch {
            '\u{2013}' => 0x7b,
            '\u{2014}' => 0x7c,
            '\u{2018}' => 0x60,
            '\u{2019}' => 0x27,
            '\u{201c}' => 0x5c,
            '\u{201d}' => 0x22,
            '\u{00a1}' => 0x3c,
            '\u{00bf}' => 0x3e,
            '\u{0131}' => 0x10,
            '\u{0237}' => 0x11,
            '\u{00df}' => 0x19,
            '\u{00e6}' => 0x1a,
            '\u{0153}' => 0x1b,
            '\u{00f8}' => 0x1c,
            '\u{00c6}' => 0x1d,
            '\u{0152}' => 0x1e,
            '\u{00d8}' => 0x1f,
            '\u{02c6}' => 0x5e,
            '\u{02dc}' => 0x7e,
            // Only emitted in italic fonts (cmti, cmu), where slot 0x24 is the sterling sign.
            '\u{00a3}' => 0x24,
            _ => return None,
        }),
    }
}

/// The TS1 (ts1enc.def) slot of `ch`, for the text companion fonts (tcrm1000 & co.).
pub(in crate::engine) fn ts1_symbol_code(ch: char) -> Option<u8> {
    Some(match ch {
        '$' => 36,
        '\u{00a3}' => 163,
        '\u{2022}' => 136,
        '\u{2021}' => 133,
        '\u{2020}' => 132,
        '\u{00b6}' => 182,
        '\u{00b7}' => 183,
        '\u{00a7}' => 167,
        '\u{00a9}' => 169,
        '\u{00ae}' => 174,
        '\u{2122}' => 151,
        _ => return None,
    })
}

pub(in crate::engine) fn isolated_glyph(ch: char, font: FontKey, color_rgba: u32, span: SourceSpan, fonts: &FontSystem) -> HItem {
    let (eff_font, code) = if fonts.slot_tfm_name(font.tfm_id).starts_with("tc") {
        (font, ts1_symbol_code(ch))
    } else if let Some(c) = cm_symbol_code(ch, font.style) {
        (font, Some(c))
    } else if matches!(ch, '\u{2022}' | '\u{2217}' | '\u{00b7}') {
        let sym_fk = FontKey::styled(FontStyle::MathSymbol, font.size_sp);
        (sym_fk, cm_symbol_code(ch, FontStyle::MathSymbol))
    } else {
        (font, None)
    };
    if let Some(code) = code {
        let gm = fonts.glyph(eff_font, code);
        return HItem::Glyph {
            ch,
            tfm_code: code,
            font: eff_font,
            width: gm.width,
            height: gm.height,
            depth: gm.depth,
            color_rgba,
            span,
            lig: None,
        };
    }
    let gm = if let Some(base_ascii) = unicode_accent_base_ascii(ch) {
        fonts.glyph(font, base_ascii)
    } else if is_combining_mark(ch) {
        ferritex_fonts::GlyphMetrics {
            width: Scaled::ZERO,
            height: Scaled::ZERO,
            depth: Scaled::ZERO,
            italic: Scaled::ZERO,
        }
    } else {
        ferritex_fonts::GlyphMetrics {
            width: Scaled::from_sp(((font.size_sp.sp() as f64) * 0.55) as i32),
            height: Scaled::from_sp(((font.size_sp.sp() as f64) * 0.68) as i32),
            depth: Scaled::from_sp(((font.size_sp.sp() as f64) * 0.15) as i32),
            italic: Scaled::ZERO,
        }
    };
    HItem::Glyph {
        ch,
        tfm_code: b'?',
        font,
        width: gm.width,
        height: gm.height,
        depth: gm.depth,
        color_rgba,
        span,
        lig: None,
    }
}

/// `text` (a plain string the VM captured) as horizontal-list items in `font`: a space or
/// newline is interword glue (with the space factor from `eqtb`'s `\sfcode`s, if given),
/// runs of other characters go through TeX's main loop (ligatures, kerns, and, if
/// `unrestricted`, discretionaries after hyphens).
#[allow(clippy::too_many_arguments)]
pub(in crate::engine) fn typeset_text_hitems(
    out: &mut Vec<HItem>,
    text: &str,
    font: FontKey,
    color_rgba: u32,
    span: SourceSpan,
    fonts: &FontSystem,
    unrestricted: bool,
    eqtb: Option<&Eqtb>,
) {
    let composed_text = normalize_combining_accents(text);
    let mut codes: Vec<u8> = Vec::new();
    let flush = |codes: &mut Vec<u8>, out: &mut Vec<HItem>| {
        if codes.is_empty() {
            return;
        }
        let tfm = fonts.tfm_for_key(font);
        let nodes = ligkern::main_loop(tfm, font.size_sp, codes, ligkern::hyphen_char(font, fonts), unrestricted);
        ligkern::lk_to_hitems(nodes, font, fonts, out, &|_| (color_rgba, span));
        codes.clear();
    };
    let mut sf = 1000;
    for ch in composed_text.chars() {
        if ch == ' ' || ch == '\n' {
            flush(&mut codes, out);
            let spec = match eqtb {
                Some(eq) => interword_glue(font, sf, eq, fonts),
                None => fonts.space_glue(font),
            };
            out.push(HItem::Glue { spec, span });
        } else if ch.is_ascii() {
            codes.push(ch as u8);
            if let Some(eq) = eqtb {
                sf = next_space_factor(sf, eq.code(CodeTable::SfCode, ch as usize));
            }
        } else {
            flush(&mut codes, out);
            out.push(isolated_glyph(ch, font, color_rgba, span, fonts));
            sf = 1000;
        }
    }
    flush(&mut codes, out);
}

pub(in crate::engine) fn unicode_accent_base_ascii(ch: char) -> Option<u8> {
    Some(match ch {
        '\u{00e0}'..='\u{00e5}' | '\u{0101}' | '\u{0103}' | '\u{0105}' => b'a',
        '\u{00c0}'..='\u{00c5}' | '\u{0100}' | '\u{0102}' | '\u{0104}' => b'A',
        '\u{00e7}' | '\u{0107}' | '\u{0109}' | '\u{010b}' | '\u{010d}' => b'c',
        '\u{00c7}' | '\u{0106}' | '\u{0108}' | '\u{010a}' | '\u{010c}' => b'C',
        '\u{010f}' => b'd',
        '\u{010e}' => b'D',
        '\u{00e8}'..='\u{00eb}' | '\u{0113}' | '\u{0115}' | '\u{0117}' | '\u{0119}' | '\u{011b}' => b'e',
        '\u{00c8}'..='\u{00cb}' | '\u{0112}' | '\u{0114}' | '\u{0116}' | '\u{0118}' | '\u{011a}' => b'E',
        '\u{011d}' | '\u{011f}' | '\u{0121}' => b'g',
        '\u{011c}' | '\u{011e}' | '\u{0120}' => b'G',
        '\u{00ec}'..='\u{00ef}' | '\u{0129}' | '\u{012b}' | '\u{012d}' => b'i',
        '\u{00cc}'..='\u{00cf}' | '\u{0128}' | '\u{012a}' | '\u{012c}' | '\u{0130}' => b'I',
        '\u{0142}' => b'l',
        '\u{0141}' => b'L',
        '\u{00f1}' | '\u{0144}' | '\u{0148}' => b'n',
        '\u{00d1}' | '\u{0143}' | '\u{0147}' => b'N',
        '\u{00f2}'..='\u{00f6}' | '\u{00f8}' | '\u{014d}' | '\u{014f}' | '\u{0151}' => b'o',
        '\u{00d2}'..='\u{00d6}' | '\u{00d8}' | '\u{014c}' | '\u{014e}' | '\u{0150}' => b'O',
        '\u{0155}' | '\u{0159}' => b'r',
        '\u{0154}' | '\u{0158}' => b'R',
        '\u{015b}' | '\u{015d}' | '\u{015f}' | '\u{0161}' => b's',
        '\u{015a}' | '\u{015c}' | '\u{015e}' | '\u{0160}' => b'S',
        '\u{0163}' | '\u{0165}' => b't',
        '\u{0162}' | '\u{0164}' => b'T',
        '\u{00f9}'..='\u{00fc}' | '\u{0169}' | '\u{016b}' | '\u{016d}' | '\u{016f}' | '\u{0171}' => b'u',
        '\u{00d9}'..='\u{00dc}' | '\u{0168}' | '\u{016a}' | '\u{016c}' | '\u{016e}' | '\u{0170}' => b'U',
        '\u{00fd}' | '\u{00ff}' => b'y',
        '\u{00dd}' | '\u{0178}' => b'Y',
        '\u{017a}' | '\u{017c}' | '\u{017e}' => b'z',
        '\u{0179}' | '\u{017b}' | '\u{017d}' => b'Z',
        _ => return None,
    })
}

#[inline]
pub(in crate::engine) fn is_combining_mark(ch: char) -> bool {
    ('\u{0300}'..='\u{036F}').contains(&ch)
}

pub(in crate::engine) fn compose_combining_accent(base: char, comb: char) -> Option<char> {
    let b = if base == '\u{0131}' { 'i' } else { base };
    Some(match (b, comb) {
        ('a', '\u{0300}') => '\u{00e0}', ('A', '\u{0300}') => '\u{00c0}',
        ('e', '\u{0300}') => '\u{00e8}', ('E', '\u{0300}') => '\u{00c8}',
        ('i', '\u{0300}') => '\u{00ec}', ('I', '\u{0300}') => '\u{00cc}',
        ('o', '\u{0300}') => '\u{00f2}', ('O', '\u{0300}') => '\u{00d2}',
        ('u', '\u{0300}') => '\u{00f9}', ('U', '\u{0300}') => '\u{00d9}',
        ('a', '\u{0301}') => '\u{00e1}', ('A', '\u{0301}') => '\u{00c1}',
        ('c', '\u{0301}') => '\u{0107}', ('C', '\u{0301}') => '\u{0106}',
        ('e', '\u{0301}') => '\u{00e9}', ('E', '\u{0301}') => '\u{00c9}',
        ('i', '\u{0301}') => '\u{00ed}', ('I', '\u{0301}') => '\u{00cd}',
        ('n', '\u{0301}') => '\u{0144}', ('N', '\u{0301}') => '\u{0143}',
        ('o', '\u{0301}') => '\u{00f3}', ('O', '\u{0301}') => '\u{00d3}',
        ('r', '\u{0301}') => '\u{0155}', ('R', '\u{0301}') => '\u{0154}',
        ('s', '\u{0301}') => '\u{015b}', ('S', '\u{0301}') => '\u{015a}',
        ('u', '\u{0301}') => '\u{00fa}', ('U', '\u{0301}') => '\u{00da}',
        ('y', '\u{0301}') => '\u{00fd}', ('Y', '\u{0301}') => '\u{00dd}',
        ('z', '\u{0301}') => '\u{017a}', ('Z', '\u{0301}') => '\u{0179}',
        ('a', '\u{0302}') => '\u{00e2}', ('A', '\u{0302}') => '\u{00c2}',
        ('c', '\u{0302}') => '\u{0109}', ('C', '\u{0302}') => '\u{0108}',
        ('e', '\u{0302}') => '\u{00ea}', ('E', '\u{0302}') => '\u{00ca}',
        ('g', '\u{0302}') => '\u{011d}', ('G', '\u{0302}') => '\u{011c}',
        ('i', '\u{0302}') => '\u{00ee}', ('I', '\u{0302}') => '\u{00ce}',
        ('o', '\u{0302}') => '\u{00f4}', ('O', '\u{0302}') => '\u{00d4}',
        ('s', '\u{0302}') => '\u{015d}', ('S', '\u{0302}') => '\u{015c}',
        ('u', '\u{0302}') => '\u{00fb}', ('U', '\u{0302}') => '\u{00db}',
        ('a', '\u{0303}') => '\u{00e3}', ('A', '\u{0303}') => '\u{00c3}',
        ('i', '\u{0303}') => '\u{0129}', ('I', '\u{0303}') => '\u{0128}',
        ('n', '\u{0303}') => '\u{00f1}', ('N', '\u{0303}') => '\u{00d1}',
        ('o', '\u{0303}') => '\u{00f5}', ('O', '\u{0303}') => '\u{00d5}',
        ('u', '\u{0303}') => '\u{0169}', ('U', '\u{0303}') => '\u{0168}',
        ('a', '\u{0304}') => '\u{0101}', ('A', '\u{0304}') => '\u{0100}',
        ('e', '\u{0304}') => '\u{0113}', ('E', '\u{0304}') => '\u{0112}',
        ('i', '\u{0304}') => '\u{012b}', ('I', '\u{0304}') => '\u{012a}',
        ('o', '\u{0304}') => '\u{014d}', ('O', '\u{0304}') => '\u{014c}',
        ('u', '\u{0304}') => '\u{016b}', ('U', '\u{0304}') => '\u{016a}',
        ('a', '\u{0306}') => '\u{0103}', ('A', '\u{0306}') => '\u{0102}',
        ('e', '\u{0306}') => '\u{0115}', ('E', '\u{0306}') => '\u{0114}',
        ('g', '\u{0306}') => '\u{011f}', ('G', '\u{0306}') => '\u{011e}',
        ('i', '\u{0306}') => '\u{012d}', ('I', '\u{0306}') => '\u{012c}',
        ('o', '\u{0306}') => '\u{014f}', ('O', '\u{0306}') => '\u{014e}',
        ('u', '\u{0306}') => '\u{016d}', ('U', '\u{0306}') => '\u{016c}',
        ('c', '\u{0307}') => '\u{010b}', ('C', '\u{0307}') => '\u{010a}',
        ('e', '\u{0307}') => '\u{0117}', ('E', '\u{0307}') => '\u{0116}',
        ('g', '\u{0307}') => '\u{0121}', ('G', '\u{0307}') => '\u{0120}',
        ('I', '\u{0307}') => '\u{0130}',
        ('z', '\u{0307}') => '\u{017c}', ('Z', '\u{0307}') => '\u{017b}',
        ('a', '\u{0308}') => '\u{00e4}', ('A', '\u{0308}') => '\u{00c4}',
        ('e', '\u{0308}') => '\u{00eb}', ('E', '\u{0308}') => '\u{00cb}',
        ('i', '\u{0308}') => '\u{00ef}', ('I', '\u{0308}') => '\u{00cf}',
        ('o', '\u{0308}') => '\u{00f6}', ('O', '\u{0308}') => '\u{00d6}',
        ('u', '\u{0308}') => '\u{00fc}', ('U', '\u{0308}') => '\u{00dc}',
        ('y', '\u{0308}') => '\u{00ff}', ('Y', '\u{0308}') => '\u{0178}',
        ('a', '\u{030a}') => '\u{00e5}', ('A', '\u{030a}') => '\u{00c5}',
        ('u', '\u{030a}') => '\u{016f}', ('U', '\u{030a}') => '\u{016e}',
        ('o', '\u{030b}') => '\u{0151}', ('O', '\u{030b}') => '\u{0150}',
        ('u', '\u{030b}') => '\u{0171}', ('U', '\u{030b}') => '\u{0170}',
        ('c', '\u{030c}') => '\u{010d}', ('C', '\u{030c}') => '\u{010c}',
        ('d', '\u{030c}') => '\u{010f}', ('D', '\u{030c}') => '\u{010e}',
        ('e', '\u{030c}') => '\u{011b}', ('E', '\u{030c}') => '\u{011a}',
        ('n', '\u{030c}') => '\u{0148}', ('N', '\u{030c}') => '\u{0147}',
        ('r', '\u{030c}') => '\u{0159}', ('R', '\u{030c}') => '\u{0158}',
        ('s', '\u{030c}') => '\u{0161}', ('S', '\u{030c}') => '\u{0160}',
        ('t', '\u{030c}') => '\u{0165}', ('T', '\u{030c}') => '\u{0164}',
        ('z', '\u{030c}') => '\u{017e}', ('Z', '\u{030c}') => '\u{017d}',
        ('c', '\u{0327}') => '\u{00e7}', ('C', '\u{0327}') => '\u{00c7}',
        ('s', '\u{0327}') => '\u{015f}', ('S', '\u{0327}') => '\u{015e}',
        ('t', '\u{0327}') => '\u{0163}', ('T', '\u{0327}') => '\u{0162}',
        ('a', '\u{0328}') => '\u{0105}', ('A', '\u{0328}') => '\u{0104}',
        ('e', '\u{0328}') => '\u{0119}', ('E', '\u{0328}') => '\u{0118}',
        _ => return None,
    })
}

pub(in crate::engine) fn normalize_combining_accents(text: &str) -> String {
    if !text.chars().any(is_combining_mark) {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        if is_combining_mark(ch) {
            if let Some(prev) = out.pop() {
                if let Some(comp) = compose_combining_accent(prev, ch) {
                    out.push(comp);
                    continue;
                }
                out.push(prev);
            }
        }
        out.push(ch);
    }
    out
}

pub(in crate::engine) fn to_upper_roman(mut n: usize) -> String {
    const PAIRS: &[(usize, &str)] = &[
        (1000, "M"), (900, "CM"), (500, "D"), (400, "CD"),
        (100, "C"), (90, "XC"), (50, "L"), (40, "XL"),
        (10, "X"), (9, "IX"), (5, "V"), (4, "IV"), (1, "I"),
    ];
    let mut out = String::new();
    for &(val, sym) in PAIRS {
        while n >= val {
            out.push_str(sym);
            n -= val;
        }
    }
    out
}
