//! Page builder, floats, footnotes and shipping pages (tex.web §980–§1028).

use super::*;

impl StomachBuilder {
    pub(in crate::engine) fn inline_vitems_footnote_height(&self) -> Scaled {
        let mut h = Scaled::ZERO;
        let mut has_fn = !self.carryover.pending_footnotes.is_empty();
        for it in &self.carryover.pending_vitems {
            if let VItem::Line(l) = it {
                if !l.footnotes.is_empty() {
                    if !has_fn {
                        h += Scaled::from_pt_f64(12.0);
                        has_fn = true;
                    }
                    for fl in &l.footnotes {
                        h += (fl.height + fl.depth).max(Scaled::from_pt_f64(9.6));
                    }
                }
            }
        }
        h
    }

    pub(in crate::engine) fn available_col_vsize(&self, eqtb: &Eqtb) -> Scaled {
        let base_vsize = eqtb.dimen(DimenReg::VSIZE);
        let bottom_fl_h: Scaled = self
            .carryover
            .pending_bottom_floats
            .iter()
            .fold(Scaled::ZERO, |a, f| a + f.natural_height);
        (base_vsize
            - self.carryover.top_spanning_height
            - self.carryover.footnote_height
            - bottom_fl_h)
            .max(Scaled::from_pt_int(72))
    }

    pub(in crate::engine) fn enqueue_or_place_float(
        &mut self,
        spec_str: &str,
        spanning: bool,
        mut vitems: Vec<VItem>,
        float_h: Scaled,
        eqtb: &Eqtb,
    ) {
        let is_twocol = eqtb.count(CountReg::COLUMN_COUNT) >= 2;
        let vsize = eqtb.dimen(DimenReg::VSIZE);
        let cls_kind = eqtb.count(LAYOUT_CLASS_REG) & 0xFF;
        let (top_frac, dbl_top_frac) = match cls_kind {
            1 => (0.90, 0.80),
            2 => (0.90, 0.90),
            3 => (0.97, 0.97),
            _ => (0.70, 0.72),
        };
        let (floatsep, textfloatsep, intextsep) = class_float_seps(cls_kind, eqtb.count(CountReg::CLASS_PT));
        let placement = if spec_str.contains('H') || spec_str.contains('h') {
            FloatPlacement::Here
        } else if spec_str.contains('b') {
            FloatPlacement::Bottom
        } else if spec_str.contains('p') {
            FloatPlacement::Page
        } else {
            FloatPlacement::Top
        };

        if spanning && is_twocol {
            if self.carryover.active_column == 0
                && !self.carryover.has_boxes_on_page
                && self.hlist.is_empty()
                && self.carryover.pending_spanning_floats.is_empty()
                && self.carryover.top_spanning_height + float_h
                    <= Scaled::from_sp(((vsize.sp() as f64) * dbl_top_frac) as i32)
            {
                vitems.push(VItem::Glue {
                    spec: textfloatsep,
                    discardable: false,
                    span: SourceSpan::default(),
                });
                let added = vlist_natural_height(&vitems);
                self.carryover.top_spanning_height += added;
                self.carryover.top_spanning_vitems.extend(vitems);
            } else {
                self.carryover.pending_spanning_floats.push(DeferredFloat {
                    placement: FloatPlacement::Top,
                    spanning: true,
                    vitems,
                    natural_height: float_h,
                });
            }
            return;
        }

        let avail = self.available_col_vsize(eqtb);
        match placement {
            FloatPlacement::Here => {
                let sep_h = if self.carryover.has_boxes_on_page {
                    intextsep.width + intextsep.width
                } else {
                    intextsep.width
                };
                if self.carryover.natural_height + float_h + sep_h - self.carryover.total_shrink - intextsep.shrink <= avail
                    || !self.carryover.has_boxes_on_page
                {
                    if self.carryover.has_boxes_on_page {
                        self.carryover.pending_vitems.push(VItem::Glue {
                            spec: intextsep,
                            discardable: false,
                            span: SourceSpan::default(),
                        });
                    }
                    self.carryover.pending_vitems.extend(vitems);
                    self.carryover.pending_vitems.push(VItem::Glue {
                        spec: intextsep,
                        discardable: false,
                        span: SourceSpan::default(),
                    });
                    self.recompute_carryover_totals();
                } else {
                    self.carryover.pending_top_floats.push(DeferredFloat {
                        placement: FloatPlacement::Top,
                        spanning: false,
                        vitems,
                        natural_height: float_h,
                    });
                }
            }
            FloatPlacement::Top => {
                // LaTeX \@tryfcolumn / \@addtocurcol: in BOTH one-column and two-column mode, a
                // `[t]` float splices into the top area of the current column when no earlier
                // `[t]` float is waiting, `\topfraction` is respected, and the column still fits.
                let max_top_h = Scaled::from_sp(((avail.sp() as f64) * top_frac) as i32);
                let has_prev_top = self.carryover.col_top_float_items_len > 0;
                let extra_sep = if has_prev_top { floatsep } else { textfloatsep };
                let new_top_h = if has_prev_top {
                    self.carryover.col_top_float_height + floatsep.width + float_h
                } else {
                    float_h
                };
                let fits_top_frac = new_top_h <= max_top_h
                    || (!self.carryover.has_boxes_on_page && !has_prev_top && float_h <= avail);
                let fits_col = self.carryover.natural_height + float_h + extra_sep.width
                    - self.carryover.total_shrink
                    - extra_sep.shrink
                    <= avail
                    || (!self.carryover.has_boxes_on_page && !has_prev_top);

                if self.carryover.pending_top_floats.is_empty() && fits_top_frac && fits_col {
                    if has_prev_top {
                        let ins_pos = self
                            .carryover
                            .col_top_float_items_len
                            .saturating_sub(1)
                            .min(self.carryover.pending_vitems.len());
                        let mut ins = Vec::with_capacity(vitems.len() + 2);
                        ins.push(VItem::Glue {
                            spec: floatsep,
                            discardable: false,
                            span: SourceSpan::default(),
                        });
                        ins.extend(vitems);
                        let delta_len = ins.len();
                        self.carryover.pending_vitems.splice(ins_pos..ins_pos, ins);
                        self.carryover.col_top_float_items_len += delta_len;
                        self.carryover.col_top_float_height = new_top_h;
                    } else {
                        // Drop initial \topskip adjustment glue above the first text line if present:
                        // textfloatsep now separates the top float from that text line.
                        if self.carryover.pending_vitems.len() >= 2
                            && matches!(
                                self.carryover.pending_vitems[0],
                                VItem::Glue {
                                    discardable: false,
                                    ..
                                }
                            )
                            && matches!(self.carryover.pending_vitems[1], VItem::Line(_))
                        {
                            self.carryover.pending_vitems.remove(0);
                        }
                        let mut ins = vitems;
                        ins.push(VItem::Glue {
                            spec: textfloatsep,
                            discardable: false,
                            span: SourceSpan::default(),
                        });
                        let prefix_len = ins.len();
                        ins.append(&mut self.carryover.pending_vitems);
                        self.carryover.pending_vitems = ins;
                        self.carryover.col_top_float_items_len = prefix_len;
                        self.carryover.col_top_float_height = float_h;
                    }
                    self.recompute_carryover_totals();
                } else {
                    self.carryover.pending_top_floats.push(DeferredFloat {
                        placement: FloatPlacement::Top,
                        spanning: false,
                        vitems,
                        natural_height: float_h,
                    });
                }
            }
            FloatPlacement::Bottom | FloatPlacement::Page => {
                // LaTeX \@addtocurcol: a `[b]` float attaches to the current column only if
                // no earlier `[b]` float is deferred, `\bottomfraction` is respected, and the
                // already-contributed column height still has room for it; otherwise it defers
                // to a subsequent column instead of retroactively splitting earlier paragraphs.
                let bot_frac = match cls_kind {
                    1 => 0.40,
                    2 => 0.90,
                    3 => 0.97,
                    _ => 0.30,
                };
                let full_col_avail = (vsize
                    - self.carryover.top_spanning_height
                    - self.carryover.footnote_height)
                    .max(Scaled::from_pt_int(72));
                let max_bot_h = Scaled::from_sp(((full_col_avail.sp() as f64) * bot_frac) as i32);
                let cur_bot_h: Scaled = self
                    .carryover
                    .pending_bottom_floats
                    .iter()
                    .fold(Scaled::ZERO, |a, f| a + f.natural_height);
                let extra_sep = if self.carryover.pending_bottom_floats.is_empty() {
                    textfloatsep
                } else {
                    floatsep
                };
                let fits_bot_frac = cur_bot_h + float_h <= max_bot_h
                    || (cur_bot_h.sp() == 0 && !self.carryover.has_boxes_on_page && float_h <= full_col_avail);
                let fits_col = self.carryover.natural_height + float_h + extra_sep.width
                    - self.carryover.total_shrink
                    - extra_sep.shrink
                    <= avail;
                if self.carryover.deferred_bottom_floats.is_empty() && fits_bot_frac && fits_col {
                    self.carryover.pending_bottom_floats.push(DeferredFloat {
                        placement,
                        spanning: false,
                        vitems,
                        natural_height: float_h,
                    });
                } else {
                    self.carryover.deferred_bottom_floats.push(DeferredFloat {
                        placement,
                        spanning: false,
                        vitems,
                        natural_height: float_h,
                    });
                }
            }
        }
    }

    /// Place deferred spanning floats (when starting column 0 of a new page) and deferred `[t]`
    /// floats at the top of the newly started column, even when `pending_vitems` already carries
    /// split lines from the previous column/page.
    pub(in crate::engine) fn inject_top_floats_at_column_start(&mut self, eqtb: &Eqtb) {
        let cls_kind = eqtb.count(LAYOUT_CLASS_REG) & 0xFF;
        let (top_frac, dbl_top_frac) = match cls_kind {
            1 => (0.90, 0.80),
            2 => (0.90, 0.90),
            3 => (0.97, 0.97),
            _ => (0.70, 0.72),
        };
        let (floatsep, textfloatsep, _) = class_float_seps(cls_kind, eqtb.count(CountReg::CLASS_PT));

        if self.carryover.active_column == 0 && !self.carryover.pending_spanning_floats.is_empty() {
            let vsize = eqtb.dimen(DimenReg::VSIZE);
            let max_span_h = Scaled::from_sp(((vsize.sp() as f64) * dbl_top_frac) as i32);
            while let Some(front) = self.carryover.pending_spanning_floats.first() {
                if self.carryover.top_spanning_height + front.natural_height <= max_span_h
                    || self.carryover.top_spanning_height.sp() == 0
                {
                    let mut fl = self.carryover.pending_spanning_floats.remove(0);
                    fl.vitems.push(VItem::Glue {
                        spec: textfloatsep,
                        discardable: false,
                        span: SourceSpan::default(),
                    });
                    self.carryover.top_spanning_height += vlist_natural_height(&fl.vitems);
                    self.carryover.top_spanning_vitems.extend(fl.vitems);
                    if self.carryover.top_spanning_height >= max_span_h {
                        break;
                    }
                } else {
                    break;
                }
            }
        }

        if self.carryover.col_top_float_items_len == 0 && !self.carryover.pending_top_floats.is_empty() {
            let avail = self.available_col_vsize(eqtb);
            let max_top_h = Scaled::from_sp(((avail.sp() as f64) * top_frac) as i32);
            let mut prefix = Vec::new();
            let mut used = Scaled::ZERO;
            let mut count = 0usize;
            while let Some(front) = self.carryover.pending_top_floats.first() {
                let sep_before = if count > 0 { floatsep.width } else { Scaled::ZERO };
                if used + sep_before + front.natural_height <= max_top_h || count == 0 {
                    let fl = self.carryover.pending_top_floats.remove(0);
                    if count > 0 {
                        prefix.push(VItem::Glue {
                            spec: floatsep,
                            discardable: false,
                            span: SourceSpan::default(),
                        });
                        used += floatsep.width;
                    }
                    used += fl.natural_height;
                    prefix.extend(fl.vitems);
                    count += 1;
                    if used >= max_top_h {
                        break;
                    }
                } else {
                    break;
                }
            }
            if !prefix.is_empty() {
                if self.carryover.pending_vitems.len() >= 2
                    && matches!(
                        self.carryover.pending_vitems[0],
                        VItem::Glue {
                            discardable: false,
                            ..
                        }
                    )
                    && matches!(self.carryover.pending_vitems[1], VItem::Line(_))
                {
                    self.carryover.pending_vitems.remove(0);
                }
                prefix.push(VItem::Glue {
                    spec: textfloatsep,
                    discardable: false,
                    span: SourceSpan::default(),
                });
                let prefix_len = prefix.len();
                prefix.append(&mut self.carryover.pending_vitems);
                self.carryover.pending_vitems = prefix;
                self.carryover.col_top_float_height = used;
                self.carryover.col_top_float_items_len = prefix_len;
                self.recompute_carryover_totals();
            }
        }

        if !self.carryover.deferred_bottom_floats.is_empty() {
            let bot_frac = match cls_kind {
                1 => 0.40,
                2 => 0.90,
                3 => 0.97,
                _ => 0.30,
            };
            let full_col_avail = (eqtb.dimen(DimenReg::VSIZE)
                - self.carryover.top_spanning_height
                - self.carryover.footnote_height)
                .max(Scaled::from_pt_int(72));
            let max_bot_h = Scaled::from_sp(((full_col_avail.sp() as f64) * bot_frac) as i32);
            let mut cur_bot_h: Scaled = self
                .carryover
                .pending_bottom_floats
                .iter()
                .fold(Scaled::ZERO, |a, f| a + f.natural_height);
            while let Some(front) = self.carryover.deferred_bottom_floats.first() {
                let extra_sep = if self.carryover.pending_bottom_floats.is_empty() {
                    textfloatsep
                } else {
                    floatsep
                };
                let avail_now = self.available_col_vsize(eqtb);
                let fits_frac = cur_bot_h + front.natural_height <= max_bot_h || cur_bot_h.sp() == 0;
                let fits_col = self.carryover.natural_height + front.natural_height + extra_sep.width
                    - self.carryover.total_shrink
                    - extra_sep.shrink
                    <= avail_now;
                if fits_frac && fits_col {
                    let bf = self.carryover.deferred_bottom_floats.remove(0);
                    cur_bot_h += bf.natural_height;
                    self.carryover.pending_bottom_floats.push(bf);
                } else {
                    break;
                }
            }
        }
    }

    pub(in crate::engine) fn force_ship_current_page(&mut self, eqtb: &mut Eqtb, fonts: &FontSystem) {
        let is_twocol = eqtb.count(CountReg::COLUMN_COUNT) >= 2;
        let cur = core::mem::take(&mut self.carryover.pending_vitems);
        self.carryover.col_top_float_height = Scaled::ZERO;
        self.carryover.col_top_float_items_len = 0;
        if is_twocol && self.carryover.active_column == 1 {
            let col1 = core::mem::take(&mut self.carryover.col1_vitems);
            self.ship_assembled_page(col1, Some(cur), eqtb, fonts);
        } else if is_twocol {
            self.carryover.col1_footnotes = core::mem::take(&mut self.carryover.pending_footnotes);
            self.carryover.col1_footnote_height = self.carryover.footnote_height;
            self.carryover.footnote_height = Scaled::ZERO;
            self.ship_assembled_page(cur, Some(Vec::new()), eqtb, fonts);
        } else {
            self.ship_assembled_page(cur, None, eqtb, fonts);
        }
        self.carryover.active_column = 0;
        self.recompute_carryover_totals();
    }

    pub(in crate::engine) fn try_ship_pages(&mut self, eqtb: &mut Eqtb, fonts: &FontSystem, force_break: bool) {
        if !self.subfig_stack.is_empty()
            || !self.float_stack.is_empty()
            || self.in_spanning_header
            || !self.box_stack.is_empty()
        {
            return;
        }
        let is_twocol = eqtb.count(CountReg::COLUMN_COUNT) >= 2;

        loop {
            if self.carryover.pending_vitems.is_empty() {
                break;
            }
            let effective_vsize = self.available_col_vsize(eqtb);

            let forced_pos = self
                .carryover
                .pending_vitems
                .iter()
                .position(|v| matches!(v, VItem::Penalty(p) if *p <= -10_000));

            if let Some(f_idx) = forced_pos {
                let col_items: Vec<VItem> = self.carryover.pending_vitems.drain(..=f_idx).collect();
                self.complete_column_or_page(col_items, is_twocol, eqtb, fonts);
                if !force_break {
                    continue;
                } else {
                    break;
                }
            }

            let inline_fn_h = self.inline_vitems_footnote_height();
            if self.carryover.natural_height + inline_fn_h - self.carryover.total_shrink <= effective_vsize {
                break;
            }

            let break_idx = find_best_page_break(
                &self.carryover.pending_vitems,
                effective_vsize,
                eqtb.dimen(DimenReg::MAX_DEPTH),
                !self.carryover.pending_footnotes.is_empty(),
            );
            let col_items: Vec<VItem> = self.carryover.pending_vitems.drain(..break_idx).collect();
            // TeX discards glue and penalties at the top of a page (§1000) — except glue a
            // \vspace* protected — and puts \topskip glue above the first box (§1001).
            while let Some(first) = self.carryover.pending_vitems.first() {
                match first {
                    VItem::Glue {
                        discardable: true, ..
                    }
                    | VItem::Penalty(_) => {
                        self.carryover.pending_vitems.remove(0);
                    }
                    _ => break,
                }
            }
            if let Some(VItem::Line(l)) = self.carryover.pending_vitems.first() {
                let top = (eqtb.skip(SkipReg::TOPSKIP).width - l.height).max(Scaled::ZERO);
                if top.sp() > 0 {
                    self.carryover
                        .pending_vitems
                        .insert(0, VItem::Glue { spec: GlueSpec::fixed(top), discardable: false, span: l.span });
                }
            }
            self.complete_column_or_page(col_items, is_twocol, eqtb, fonts);
        }
    }

    pub(in crate::engine) fn complete_column_or_page(
        &mut self,
        mut col_items: Vec<VItem>,
        is_twocol: bool,
        eqtb: &mut Eqtb,
        fonts: &FontSystem,
    ) {
        let cls_kind = eqtb.count(LAYOUT_CLASS_REG) & 0xFF;
        let (floatsep, textfloatsep, _) = class_float_seps(cls_kind, eqtb.count(CountReg::CLASS_PT));
        self.carryover.col_top_float_height = Scaled::ZERO;
        self.carryover.col_top_float_items_len = 0;
        // Attach any `[b]` bottom floats destined for this column
        if !self.carryover.pending_bottom_floats.is_empty() {
            let bfloats = core::mem::take(&mut self.carryover.pending_bottom_floats);
            col_items.push(VItem::Glue {
                spec: textfloatsep,
                discardable: false,
                span: SourceSpan::default(),
            });
            for (idx, bf) in bfloats.into_iter().enumerate() {
                if idx > 0 {
                    col_items.push(VItem::Glue {
                        spec: floatsep,
                        discardable: false,
                        span: SourceSpan::default(),
                    });
                }
                col_items.extend(bf.vitems);
            }
        }

        if is_twocol && self.carryover.active_column == 0 {
            let mut col1_fn = core::mem::take(&mut self.carryover.pending_footnotes);
            extract_vitem_footnotes(&mut col_items, &mut col1_fn);
            self.carryover.col1_footnote_height = footnote_block_height(&col1_fn);
            self.carryover.col1_footnotes = col1_fn;
            self.carryover.col1_vitems = col_items;
            self.carryover.footnote_height = Scaled::ZERO;
            self.carryover.active_column = 1;
            self.recompute_carryover_totals();
            self.inject_top_floats_at_column_start(eqtb);
        } else if is_twocol {
            let col1 = core::mem::take(&mut self.carryover.col1_vitems);
            self.ship_assembled_page(col1, Some(col_items), eqtb, fonts);
            self.carryover.active_column = 0;
            self.recompute_carryover_totals();
            self.inject_top_floats_at_column_start(eqtb);
        } else {
            self.ship_assembled_page(col_items, None, eqtb, fonts);
            self.recompute_carryover_totals();
            self.inject_top_floats_at_column_start(eqtb);
        }
    }

    pub(in crate::engine) fn finish_document(
        &mut self,
        eqtb: &mut Eqtb,
        fonts: &FontSystem,
        hyphen: &HyphenationDict,
    ) {
        self.abandon_open_boxes();
        self.flush_paragraph(eqtb, fonts, hyphen);
        if !self.carryover.deferred_end_addresses.is_empty() {
            let addrs = core::mem::take(&mut self.carryover.deferred_end_addresses);
            self.push_vertical_glue(
                GlueSpec::new(
                    Scaled::from_pt_f64(7.0),
                    Scaled::from_pt_f64(7.0),
                    Scaled::ZERO,
                ),
                true,
                SourceSpan::default(),
            );
            let saved_fk = eqtb.font();
            let saved_bs = eqtb.skip(SkipReg::BASELINESKIP);
            let saved_left = self.carryover.left_margin_extra;
            let saved_right = self.carryover.right_margin_extra;
            self.carryover.left_margin_extra = Scaled::ZERO;
            self.carryover.right_margin_extra = Scaled::ZERO;
            let addr_fk = FontKey::styled(FontStyle::Roman, Scaled::from_pt_f64(8.0));
            eqtb.set_font(addr_fk, false);
            eqtb.set_skip(
                SkipReg::BASELINESKIP,
                GlueSpec::fixed(Scaled::from_pt_f64(9.5)),
                false,
            );
            for addr in addrs {
                self.carryover.suppress_next_indent = false;
                typeset_text_hitems(
                    &mut self.hlist,
                    &addr.to_uppercase(),
                    addr_fk,
                    eqtb.color_rgba(),
                    SourceSpan::default(),
                    fonts,
                    true,
                    Some(&*eqtb),
                );
                self.flush_paragraph(eqtb, fonts, hyphen);
            }
            self.carryover.left_margin_extra = saved_left;
            self.carryover.right_margin_extra = saved_right;
            eqtb.set_font(saved_fk, false);
            eqtb.set_skip(SkipReg::BASELINESKIP, saved_bs, false);
            self.try_ship_pages(eqtb, fonts, false);
        }
        let is_twocol = eqtb.count(CountReg::COLUMN_COUNT) >= 2;
        let cls_kind = eqtb.count(LAYOUT_CLASS_REG) & 0xFF;
        let (floatsep, textfloatsep, _) = class_float_seps(cls_kind, eqtb.count(CountReg::CLASS_PT));

        // Flush any remaining deferred spanning, `[t]`, or deferred `[b]` floats into final columns/pages (bounded guard).
        // Keep active `[b]` bottom floats attached to the bottom of the final column below `\vfil`.
        let mut float_flush_guard = 0usize;
        while (!self.carryover.pending_spanning_floats.is_empty()
            || !self.carryover.pending_top_floats.is_empty()
            || !self.carryover.deferred_bottom_floats.is_empty())
            && float_flush_guard < 16
        {
            float_flush_guard += 1;
            if !self.carryover.pending_spanning_floats.is_empty() {
                if self.carryover.active_column != 0
                    || self.carryover.has_boxes_on_page
                    || !self.carryover.col1_vitems.is_empty()
                {
                    if !self.carryover.pending_bottom_floats.is_empty() {
                        let bfloats = core::mem::take(&mut self.carryover.pending_bottom_floats);
                        self.carryover.pending_vitems.push(VItem::Glue {
                            spec: GlueSpec::hfil(),
                            discardable: false,
                            span: SourceSpan::default(),
                        });
                        for (idx, bf) in bfloats.into_iter().enumerate() {
                            if idx > 0 {
                                self.carryover.pending_vitems.push(VItem::Glue {
                                    spec: floatsep,
                                    discardable: false,
                                    span: SourceSpan::default(),
                                });
                            }
                            self.carryover.pending_vitems.extend(bf.vitems);
                        }
                    }
                    self.force_ship_current_page(eqtb, fonts);
                }
                self.inject_top_floats_at_column_start(eqtb);
                if !self.carryover.pending_spanning_floats.is_empty()
                    && !self.carryover.top_spanning_vitems.is_empty()
                {
                    self.force_ship_current_page(eqtb, fonts);
                    self.inject_top_floats_at_column_start(eqtb);
                }
            }
            if !self.carryover.deferred_bottom_floats.is_empty() {
                // Advance to a fresh column/page so deferred `[b]` floats land in the next column.
                let cur_col = core::mem::take(&mut self.carryover.pending_vitems);
                if !cur_col.is_empty() || !self.carryover.pending_bottom_floats.is_empty() {
                    let mut col_with_fil = cur_col;
                    col_with_fil.push(VItem::Glue {
                        spec: GlueSpec::hfil(),
                        discardable: false,
                        span: SourceSpan::default(),
                    });
                    self.complete_column_or_page(col_with_fil, is_twocol, eqtb, fonts);
                }
                for dbf in core::mem::take(&mut self.carryover.deferred_bottom_floats) {
                    self.carryover.pending_bottom_floats.push(dbf);
                }
            }
            if !self.carryover.pending_top_floats.is_empty()
                && !self.carryover.pending_vitems.is_empty()
            {
                self.carryover.pending_vitems.push(VItem::Penalty(0));
            }
            for tf in core::mem::take(&mut self.carryover.pending_top_floats) {
                self.carryover.pending_vitems.extend(tf.vitems);
                self.carryover.pending_vitems.push(VItem::Glue {
                    spec: floatsep,
                    discardable: true,
                    span: SourceSpan::default(),
                });
            }
            self.recompute_carryover_totals();
            self.try_ship_pages(eqtb, fonts, false);
        }

        let bfloats = core::mem::take(&mut self.carryover.pending_bottom_floats);
        let has_remaining = self.carryover.has_boxes_on_page
            || !self.carryover.pending_vitems.is_empty()
            || !self.carryover.col1_vitems.is_empty()
            || !self.carryover.top_spanning_vitems.is_empty()
            || !self.carryover.pending_footnotes.is_empty()
            || !self.carryover.col1_footnotes.is_empty()
            || !bfloats.is_empty();

        if has_remaining {
            let mut rem = core::mem::take(&mut self.carryover.pending_vitems);
            let has_visible = rem
                .iter()
                .any(|v| matches!(v, VItem::Line(_) | VItem::Rule { .. }))
                || !self.carryover.col1_vitems.is_empty()
                || !self.carryover.top_spanning_vitems.is_empty()
                || !self.carryover.pending_footnotes.is_empty()
                || !self.carryover.col1_footnotes.is_empty()
                || !bfloats.is_empty();

            if has_visible {
                // \end{document} is \clearpage, whose \newpage ends the column with \vfil; any `[b]`
                // bottom floats sit below \vfil at the bottom of the column.
                rem.push(VItem::Glue {
                    spec: GlueSpec::hfil(),
                    discardable: false,
                    span: SourceSpan::default(),
                });
                if !bfloats.is_empty() {
                    rem.push(VItem::Glue {
                        spec: textfloatsep,
                        discardable: false,
                        span: SourceSpan::default(),
                    });
                    for (idx, bf) in bfloats.into_iter().enumerate() {
                        if idx > 0 {
                            rem.push(VItem::Glue {
                                spec: floatsep,
                                discardable: false,
                                span: SourceSpan::default(),
                            });
                        }
                        rem.extend(bf.vitems);
                    }
                }
                self.carryover.col_top_float_height = Scaled::ZERO;
                self.carryover.col_top_float_items_len = 0;
                if is_twocol {
                    if self.carryover.active_column == 1 {
                        let col1 = core::mem::take(&mut self.carryover.col1_vitems);
                        self.ship_assembled_page(col1, Some(rem), eqtb, fonts);
                    } else {
                        self.carryover.col1_footnotes =
                            core::mem::take(&mut self.carryover.pending_footnotes);
                        self.carryover.col1_footnote_height = self.carryover.footnote_height;
                        self.carryover.footnote_height = Scaled::ZERO;
                        self.ship_assembled_page(rem, Some(Vec::new()), eqtb, fonts);
                    }
                    self.carryover.active_column = 0;
                } else {
                    self.ship_assembled_page(rem, None, eqtb, fonts);
                }
            }
            self.recompute_carryover_totals();
        }
    }

    pub(in crate::engine) fn recompute_carryover_totals(&mut self) {
        let mut h = Scaled::ZERO;
        let mut st = Scaled::ZERO;
        let mut sh = Scaled::ZERO;
        let mut prev_d = Scaled::ZERO;
        let mut has_boxes = false;

        for item in &self.carryover.pending_vitems {
            match item {
                VItem::Line(line) => {
                    if line.height.sp() > 0 || line.depth.sp() > 0 {
                        h += line.height + line.depth;
                        prev_d = line.depth;
                        has_boxes = true;
                    }
                }
                VItem::Rule { height, .. } => {
                    h += *height;
                    prev_d = Scaled::ZERO;
                    has_boxes = true;
                }
                VItem::Glue { spec, .. } => {
                    h += spec.width;
                    if spec.stretch_order == GlueOrder::Normal {
                        st += spec.stretch;
                    }
                    if spec.shrink_order == GlueOrder::Normal {
                        sh += spec.shrink;
                    }
                }
                VItem::Penalty(_) => {}
            }
        }
        self.carryover.natural_height = h;
        self.carryover.total_stretch = st;
        self.carryover.total_shrink = sh;
        self.carryover.prev_depth = prev_d;
        self.carryover.has_boxes_on_page = has_boxes;
    }

    pub(in crate::engine) fn ship_assembled_page(
        &mut self,
        mut col1_items: Vec<VItem>,
        col2_items_opt: Option<Vec<VItem>>,
        eqtb: &mut Eqtb,
        fonts: &FontSystem,
    ) {
        let page_w = eqtb.dimen(DimenReg::PDF_PAGE_WIDTH);
        let page_h = eqtb.dimen(DimenReg::PDF_PAGE_HEIGHT);
        let hoffset = eqtb.dimen(DimenReg::HOFFSET);
        let voffset = eqtb.dimen(DimenReg::VOFFSET);
        let col_w = eqtb.dimen(DimenReg::HSIZE);
        let full_tw = eqtb.dimen(DimenReg::FULL_TEXTWIDTH).max(col_w);
        let col_sep = eqtb.dimen(DimenReg::COLUMN_SEP);
        let col_sep_rule = eqtb.dimen(DimenReg::COLUMN_SEP_RULE);
        let vsize = eqtb.dimen(DimenReg::VSIZE);
        let flush_bottom = eqtb.count(CountReg::FLUSH_BOTTOM) != 0;
        let display_num = eqtb.count(CountReg::PAGE_NO);

        let mut elements: Vec<LayoutElement> = Vec::with_capacity(col1_items.len() * 4 + 32);

        // 1. Render full-width top spanning header / `figure*` / `table*` items if present
        let span_items = core::mem::take(&mut self.carryover.top_spanning_vitems);
        let span_h = self.carryover.top_spanning_height;
        self.carryover.top_spanning_height = Scaled::ZERO;

        let mut col_top_y = voffset;
        if !span_items.is_empty() {
            col_top_y = render_vitems_at(&mut elements, span_items, hoffset, voffset, span_h, false);
        }

        let col_avail_vsize = (vsize - (col_top_y - voffset)).max(Scaled::from_pt_int(72));

        if let Some(mut col2_items) = col2_items_opt {
            // Two-column page!
            let mut col1_fn = core::mem::take(&mut self.carryover.col1_footnotes);
            extract_vitem_footnotes(&mut col1_items, &mut col1_fn);
            let col1_fn_h = footnote_block_height(&col1_fn);
            self.carryover.col1_footnote_height = Scaled::ZERO;

            let mut col2_fn = core::mem::take(&mut self.carryover.pending_footnotes);
            extract_vitem_footnotes(&mut col2_items, &mut col2_fn);
            let col2_fn_h = footnote_block_height(&col2_fn);
            self.carryover.footnote_height = Scaled::ZERO;

            let c1_end_y = render_vitems_at(
                &mut elements,
                col1_items,
                hoffset,
                col_top_y,
                (col_avail_vsize - col1_fn_h).max(Scaled::from_pt_int(48)),
                flush_bottom,
            );
            render_column_footnotes(
                &mut elements,
                col1_fn,
                hoffset,
                col_top_y + col_avail_vsize - col1_fn_h,
                c1_end_y,
                Scaled::from_pt_f64(96.0),
            );

            let col2_x = hoffset + col_w + col_sep;
            let c2_end_y = render_vitems_at(
                &mut elements,
                col2_items,
                col2_x,
                col_top_y,
                (col_avail_vsize - col2_fn_h).max(Scaled::from_pt_int(48)),
                flush_bottom,
            );
            render_column_footnotes(
                &mut elements,
                col2_fn,
                col2_x,
                col_top_y + col_avail_vsize - col2_fn_h,
                c2_end_y,
                Scaled::from_pt_f64(96.0),
            );

            if col_sep_rule.sp() > 0 {
                let rule_h = (c1_end_y.max(c2_end_y) - col_top_y).max(Scaled::ZERO);
                if rule_h.sp() > 0 {
                    elements.push(LayoutElement::Rule {
                        x: hoffset + col_w + Scaled::from_sp((col_sep.sp() - col_sep_rule.sp()) / 2),
                        top_y: col_top_y,
                        width: col_sep_rule,
                        height: rule_h,
                        color_rgba: 0x9ca3_afff,
                        span: SourceSpan::default(),
                    });
                }
            }
        } else {
            // Single-column page!
            let mut footnotes = core::mem::take(&mut self.carryover.pending_footnotes);
            extract_vitem_footnotes(&mut col1_items, &mut footnotes);
            let fn_reserved = footnote_block_height(&footnotes);
            self.carryover.footnote_height = Scaled::ZERO;

            let end_y = render_vitems_at(
                &mut elements,
                col1_items,
                hoffset,
                col_top_y,
                (col_avail_vsize - fn_reserved).max(Scaled::from_pt_int(72)),
                flush_bottom,
            );
            render_column_footnotes(
                &mut elements,
                footnotes,
                hoffset,
                voffset + vsize - fn_reserved,
                end_y,
                Scaled::from_pt_f64(144.54),
            );
        }

        // Running page number: IEEEtran puts page numbers in the header (pages 1+), revtex4-2 puts
        // page numbers in the header on pages 2+ (`\thispagestyle{titlepage}` on page 1), acmart
        // `[nonacm]` suppresses page numbers, and standard classes center the page number in the footer.
        let cls_flags = eqtb.count(LAYOUT_CLASS_REG);
        let cls_kind = cls_flags & 0xFF;
        let nonacm = (cls_flags & 512) != 0;
        let pg_str = display_num.to_string();
        let (normal_pt, _) = latex_size_pt(eqtb.count(CountReg::CLASS_PT), LatexSize::Normal);
        if cls_kind == 3 && nonacm {
            // acmart [nonacm]: no page number.
        } else if cls_kind == 2 && display_num == 1 {
            // revtex4-2 page 1 (\thispagestyle{titlepage}): no page number.
        } else if matches!(cls_kind, 1 | 2) {
            let hdr_pt = if cls_kind == 1 { 8.0 } else { normal_pt };
            let pg_fk = FontKey::styled(FontStyle::Roman, Scaled::from_pt_f64(hdr_pt));
            let pg_box = self.text_box(&pg_str, pg_fk, 0x0000_00ff, SourceSpan::default(), fonts);
            let hdr_x = if display_num % 2 != 0 {
                hoffset + full_tw - pg_box.width
            } else {
                hoffset
            };
            let hdr_y = (voffset - Scaled::from_pt_f64(20.0)).max(Scaled::from_pt_f64(24.0));
            elements.insert(
                0,
                LayoutElement::GlyphRun {
                    x: hdr_x,
                    baseline_y: hdr_y,
                    text: pg_str,
                    font: pg_fk,
                    width: pg_box.width,
                    color_rgba: 0x0000_00ff,
                    span: SourceSpan::default(),
                },
            );
        } else {
            let pg_fk = FontKey::styled(FontStyle::Roman, Scaled::from_pt_f64(normal_pt));
            let pg_box = self.text_box(&pg_str, pg_fk, 0x0000_00ff, SourceSpan::default(), fonts);
            let footer_x = hoffset + Scaled::from_sp((full_tw.sp() - pg_box.width.sp()) / 2);
            // LaTeX's \footskip: 30pt from the bottom of the text block to the footer baseline.
            let footer_y = voffset + vsize + Scaled::from_pt_int(30);
            elements.push(LayoutElement::GlyphRun {
                x: footer_x,
                baseline_y: footer_y,
                text: pg_str,
                font: pg_fk,
                width: pg_box.width,
                color_rgba: 0x0000_00ff,
                span: SourceSpan::default(),
            });
        }

        let page_number = self.total_shipped_count() + 1;
        let bg_raw = eqtb.count(CountReg::PAGE_BG_RGBA) as u32;
        let page_bg_rgba = if bg_raw != 0 { Some(bg_raw) } else { None };
        let mut outlines = core::mem::take(&mut self.pending_outlines);
        for o in &mut outlines {
            o.page_index = page_number - 1;
        }
        let content_hash =
            compute_page_visual_hash(display_num, page_w, page_h, page_bg_rgba, &elements);
        self.shipped_pages.push(ShippedPage {
            page_number,
            display_number: display_num,
            page_width: page_w,
            page_height: page_h,
            page_bg_rgba,
            elements,
            outlines,
            content_hash,
        });
        self.shipped_since_last_check += 1;

        eqtb.set_count(CountReg::PAGE_NO, display_num + 1, true);
        if self.carryover.pending_vitems.is_empty() && self.carryover.col1_vitems.is_empty() {
            // Knuth TeX rule: fresh page top resets `\prevdepth` (`-1000pt`) and `\lastskip` (`0pt`),
            // ensuring dead previous-page line depth never pollutes `Eqtb::state_hash()`!
            eqtb.set_dimen(DimenReg::PREV_DEPTH, Scaled::from_pt_int(-1000), true);
            eqtb.set_skip(SkipReg::LAST_SKIP, GlueSpec::ZERO, true);
        }
    }
}

pub(in crate::engine) fn extract_vitem_footnotes(items: &mut [VItem], out: &mut Vec<BrokenLine>) {
    for it in items {
        if let VItem::Line(l) = it {
            if !l.footnotes.is_empty() {
                out.extend(core::mem::take(&mut l.footnotes));
            }
        }
    }
}

pub(in crate::engine) fn footnote_block_height(footnotes: &[BrokenLine]) -> Scaled {
    if footnotes.is_empty() {
        return Scaled::ZERO;
    }
    let mut h = Scaled::from_pt_f64(12.0);
    for fl in footnotes {
        h += (fl.height + fl.depth).max(Scaled::from_pt_f64(9.6));
    }
    h
}

pub(in crate::engine) fn vlist_natural_height(items: &[VItem]) -> Scaled {
    let mut h = Scaled::ZERO;
    for item in items {
        match item {
            VItem::Line(l) => h += l.height + l.depth,
            VItem::Rule { height, .. } => h += *height,
            VItem::Glue { spec, .. } => h += spec.width,
            VItem::Penalty(_) => {}
        }
    }
    h
}

pub(in crate::engine) fn render_vitems_at(
    elements: &mut Vec<LayoutElement>,
    mut items: Vec<VItem>,
    base_hoffset: Scaled,
    start_y: Scaled,
    target_vsize: Scaled,
    flush_bottom: bool,
) -> Scaled {
    while let Some(last) = items.last() {
        match last {
            VItem::Glue {
                discardable: true, ..
            }
            | VItem::Penalty(_) => {
                items.pop();
            }
            _ => break,
        }
    }

    let mut nat_h = Scaled::ZERO;
    let mut fil_stretch = Scaled::ZERO;
    let mut normal_stretch = Scaled::ZERO;
    let mut normal_shrink = Scaled::ZERO;
    for item in &items {
        match item {
            VItem::Line(l) => nat_h += l.height + l.depth,
            VItem::Rule { height, .. } => nat_h += *height,
            VItem::Glue { spec, .. } => {
                nat_h += spec.width;
                if spec.stretch_order != GlueOrder::Normal {
                    fil_stretch += spec.stretch;
                } else {
                    normal_stretch += spec.stretch;
                }
                if spec.shrink_order == GlueOrder::Normal {
                    normal_shrink += spec.shrink;
                }
            }
            VItem::Penalty(_) => {}
        }
    }
    // vpack to the page height (§668–§678): infinite stretch takes the extra room first;
    // normal glue stretches only with \flushbottom; an overfull page shrinks its glue.
    let fil_ratio = if target_vsize > nat_h && fil_stretch.sp() > 0 {
        ((target_vsize - nat_h).sp() as f64) / (fil_stretch.sp() as f64)
    } else {
        0.0
    };
    let normal_ratio = if target_vsize > nat_h && fil_stretch.sp() == 0 {
        if flush_bottom && normal_stretch.sp() > 0 {
            ((target_vsize - nat_h).sp() as f64) / (normal_stretch.sp() as f64)
        } else {
            0.0
        }
    } else if target_vsize < nat_h && normal_shrink.sp() > 0 {
        -(((nat_h - target_vsize).sp() as f64) / (normal_shrink.sp() as f64)).min(1.0)
    } else {
        0.0
    };

    let mut cursor_y = start_y;
    for item in items {
        match item {
            VItem::Line(line) => {
                let baseline_y = cursor_y + line.height;
                let base_x = base_hoffset + line.left_offset;
                blit_line_elements(elements, line.elements, base_x, baseline_y);
                cursor_y += line.height + line.depth;
            }
            VItem::Glue { spec, .. } => {
                let extra = if spec.stretch_order != GlueOrder::Normal && fil_ratio > 0.0 {
                    Scaled::from_sp(((spec.stretch.sp() as f64) * fil_ratio).round() as i32)
                } else if normal_ratio > 0.0 && spec.stretch_order == GlueOrder::Normal {
                    Scaled::from_sp(((spec.stretch.sp() as f64) * normal_ratio).round() as i32)
                } else if normal_ratio < 0.0 && spec.shrink_order == GlueOrder::Normal {
                    Scaled::from_sp(((spec.shrink.sp() as f64) * normal_ratio).round() as i32)
                } else {
                    Scaled::ZERO
                };
                cursor_y += spec.width + extra;
            }
            VItem::Rule {
                width,
                height,
                left_offset,
                color_rgba,
                span,
            } => {
                elements.push(LayoutElement::Rule {
                    x: base_hoffset + left_offset,
                    top_y: cursor_y,
                    width,
                    height,
                    color_rgba,
                    span,
                });
                cursor_y += height;
            }
            VItem::Penalty(_) => {}
        }
    }
    cursor_y
}

pub(in crate::engine) fn render_column_footnotes(
    elements: &mut Vec<LayoutElement>,
    footnotes: Vec<BrokenLine>,
    base_hoffset: Scaled,
    reserved_top_y: Scaled,
    body_end_y: Scaled,
    sep_rule_w: Scaled,
) {
    if footnotes.is_empty() {
        return;
    }
    let mut fn_y = reserved_top_y.max(body_end_y + Scaled::from_pt_f64(8.0));
    elements.push(LayoutElement::Rule {
        x: base_hoffset,
        top_y: fn_y + Scaled::from_pt_f64(4.0),
        width: sep_rule_w,
        height: Scaled::from_pt_f64(0.4),
        color_rgba: 0x0000_00ff,
        span: SourceSpan::default(),
    });
    fn_y += Scaled::from_pt_f64(9.0);
    for fl in footnotes {
        let baseline_y = fn_y + fl.height;
        blit_line_elements(elements, fl.elements, base_hoffset + fl.left_offset, baseline_y);
        fn_y += (fl.height + fl.depth).max(Scaled::from_pt_f64(9.6));
    }
}

pub(in crate::engine) fn compute_page_visual_hash(
    display_num: i32,
    page_w: Scaled,
    page_h: Scaled,
    page_bg_rgba: Option<u32>,
    elements: &[LayoutElement],
) -> u128 {
    use core::hash::{Hash, Hasher};
    use ferritex_core::DetHasher;

    let mut h1 = DetHasher::with_seed(0x9e37_79b9_7f4a_7c15);
    let mut h2 = DetHasher::with_seed(0xc2b2_ae3d_27d4_eb4f);
    for h in [&mut h1, &mut h2] {
        display_num.hash(h);
        page_w.hash(h);
        page_h.hash(h);
        page_bg_rgba.hash(h);
        elements.len().hash(h);
        for el in elements {
            match el {
                LayoutElement::GlyphRun {
                    x,
                    baseline_y,
                    text,
                    font,
                    width,
                    color_rgba,
                    ..
                } => {
                    0u8.hash(h);
                    x.hash(h);
                    baseline_y.hash(h);
                    text.hash(h);
                    font.hash(h);
                    width.hash(h);
                    color_rgba.hash(h);
                }
                LayoutElement::Rule {
                    x,
                    top_y,
                    width,
                    height,
                    color_rgba,
                    ..
                } => {
                    1u8.hash(h);
                    x.hash(h);
                    top_y.hash(h);
                    width.hash(h);
                    height.hash(h);
                    color_rgba.hash(h);
                }
                LayoutElement::Image {
                    x,
                    top_y,
                    width,
                    height,
                    asset_path,
                    page_num,
                    angle_milli_deg,
                    crop,
                    ..
                } => {
                    2u8.hash(h);
                    x.hash(h);
                    top_y.hash(h);
                    width.hash(h);
                    height.hash(h);
                    asset_path.hash(h);
                    page_num.hash(h);
                    angle_milli_deg.hash(h);
                    crop.hash(h);
                }
                LayoutElement::VectorGraphic {
                    x,
                    top_y,
                    width,
                    height,
                    ops,
                    ..
                } => {
                    3u8.hash(h);
                    x.hash(h);
                    top_y.hash(h);
                    width.hash(h);
                    height.hash(h);
                    ops.hash(h);
                }
                LayoutElement::LinkAnnotation {
                    x,
                    top_y,
                    width,
                    height,
                    target,
                    border_rgba,
                    ..
                } => {
                    4u8.hash(h);
                    x.hash(h);
                    top_y.hash(h);
                    width.hash(h);
                    height.hash(h);
                    target.hash(h);
                    border_rgba.hash(h);
                }
                LayoutElement::Destination { name, x, top_y } => {
                    5u8.hash(h);
                    name.hash(h);
                    x.hash(h);
                    top_y.hash(h);
                }
            }
        }
    }
    det_hash128(&(h1.finish(), h2.finish()))
}

/// TeX's page builder (tex.web §1005–§1010): at every legal breakpoint the cost is the
/// badness of the page so far plus the penalty there (10^5 for an underfull page, "awful" for
/// an overfull one); the cheapest breakpoint wins, and the search stops at the first overfull
/// page or forced break. Box depths count up to `\maxdepth`. Returns the index of the break
/// item; items before it make the page.
pub(in crate::engine) fn find_best_page_break(
    items: &[VItem],
    vsize: Scaled,
    max_depth: Scaled,
    mut has_fn_already: bool,
) -> usize {
    const INF_BAD: i64 = 10_000;
    const DEPLORABLE: i64 = 100_000;
    const AWFUL_BAD: i64 = 0x3FFF_FFFF;
    fn badness(t: i64, s: i64) -> i64 {
        if t == 0 {
            return 0;
        }
        if s <= 0 {
            return INF_BAD;
        }
        let r = if t <= 7_230_584 {
            (t * 297) / s
        } else if s >= 1_663_497 {
            t / (s / 297)
        } else {
            t
        };
        if r > 1290 { INF_BAD } else { (r * r * r + 0x20000) / 0x40000 }
    }
    let mut goal = vsize.sp() as i64;
    let max_depth = max_depth.sp() as i64;
    let mut total: i64 = 0;
    let mut depth: i64 = 0;
    let mut stretch = [0i64; 4];
    let mut shrink: i64 = 0;
    let mut least = AWFUL_BAD;
    let mut best: Option<usize> = None;
    let mut seen_box = false;

    for (i, item) in items.iter().enumerate() {
        let pi = match item {
            VItem::Penalty(p) if seen_box && *p < 10_000 => Some(*p),
            VItem::Glue { .. }
                if seen_box && i > 0 && matches!(items[i - 1], VItem::Line(_) | VItem::Rule { .. }) =>
            {
                Some(0)
            }
            _ => None,
        };
        if let Some(pi) = pi {
            let b = if total < goal {
                if stretch[1] != 0 || stretch[2] != 0 || stretch[3] != 0 {
                    0
                } else {
                    badness(goal - total, stretch[0])
                }
            } else if total - goal > shrink {
                AWFUL_BAD
            } else {
                badness(total - goal, shrink)
            };
            let c = if b < AWFUL_BAD {
                if pi <= -10_000 {
                    pi as i64
                } else if b < INF_BAD {
                    b + pi as i64
                } else {
                    DEPLORABLE
                }
            } else {
                b
            };
            if c <= least {
                least = c;
                best = Some(i);
            }
            if c == AWFUL_BAD || pi <= -10_000 {
                return best.unwrap_or(i).max(1);
            }
        }
        match item {
            VItem::Line(l) => {
                total += depth + l.height.sp() as i64;
                depth = l.depth.sp() as i64;
                if depth > max_depth {
                    total += depth - max_depth;
                    depth = max_depth;
                }
                if !l.footnotes.is_empty() {
                    if !has_fn_already {
                        goal -= Scaled::from_pt_f64(12.0).sp() as i64;
                        has_fn_already = true;
                    }
                    for fl in &l.footnotes {
                        goal -= (fl.height + fl.depth).max(Scaled::from_pt_f64(9.6)).sp() as i64;
                    }
                }
                seen_box = true;
            }
            VItem::Rule { height, .. } => {
                total += depth + height.sp() as i64;
                depth = 0;
                seen_box = true;
            }
            VItem::Glue { spec, .. } => {
                total += depth + spec.width.sp() as i64;
                depth = 0;
                let o = match spec.stretch_order {
                    GlueOrder::Normal => 0,
                    GlueOrder::Fil => 1,
                    GlueOrder::Fill => 2,
                    GlueOrder::Filll => 3,
                };
                stretch[o] += spec.stretch.sp() as i64;
                if spec.shrink_order == GlueOrder::Normal {
                    shrink += spec.shrink.sp() as i64;
                }
            }
            VItem::Penalty(_) => {}
        }
    }
    best.unwrap_or(items.len()).max(1)
}
