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

    #[inline]
    fn effective_float_seps(eqtb: &Eqtb, spanning: bool) -> (GlueSpec, GlueSpec, GlueSpec) {
        let cls_flags = eqtb.count(LAYOUT_CLASS_REG);
        let cls_kind = cls_flags & 0xFF;
        if cls_kind == 3 && (cls_flags & LAYOUT_FLAG_SIG_ALTERNATE) == 0 {
            if spanning {
                (
                    eqtb.skip(SkipReg::LATEX_DBLFLOATSEP),
                    eqtb.skip(SkipReg::LATEX_DBLTEXTFLOATSEP),
                    eqtb.skip(SkipReg::LATEX_INTEXTSEP),
                )
            } else {
                (
                    eqtb.skip(SkipReg::LATEX_FLOATSEP),
                    eqtb.skip(SkipReg::LATEX_TEXTFLOATSEP),
                    eqtb.skip(SkipReg::LATEX_INTEXTSEP),
                )
            }
        } else {
            class_float_seps(cls_kind, eqtb.count(CountReg::CLASS_PT))
        }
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
            2 | 10 => (0.90, 0.90),
            3 => (0.97, 0.97),
            _ => (0.70, 0.72),
        };
        let (floatsep, textfloatsep, intextsep) = Self::effective_float_seps(eqtb, spanning);
        let bang = spec_str.contains('!');
        let allows_page = spec_str.contains('p');
        let placement = if spec_str.contains('H') || spec_str.contains('h') {
            FloatPlacement::Here
        } else if spec_str.contains('t') {
            FloatPlacement::Top
        } else if spec_str.contains('b') {
            FloatPlacement::Bottom
        } else if spec_str.contains('p') {
            FloatPlacement::Page
        } else {
            FloatPlacement::Top
        };

        if spanning && is_twocol {
            let cur_span_floats = self
                .carryover
                .top_spanning_vitems
                .iter()
                .filter(|it| matches!(it, VItem::Penalty(0)))
                .count();
            let sep_before = if cur_span_floats > 0 {
                floatsep.width - textfloatsep.width
            } else {
                Scaled::ZERO
            };
            let max_dbl_top = if bang {
                usize::MAX
            } else if cls_kind == 1 {
                4
            } else {
                2
            };
            let max_span_h = if bang {
                Scaled::from_sp(((vsize.sp() as f64) * 0.88) as i32)
            } else {
                Scaled::from_sp(((vsize.sp() as f64) * dbl_top_frac) as i32)
            };
            if placement != FloatPlacement::Page
                && cur_span_floats < max_dbl_top
                && self.carryover.active_column == 0
                && !self.carryover.has_boxes_on_page
                && self.hlist.is_empty()
                && self.carryover.pending_spanning_floats.is_empty()
                && (cls_kind == 1 || self.carryover.pending_top_floats.is_empty())
                && self.carryover.top_spanning_height + sep_before + float_h <= max_span_h
            {
                if cur_span_floats > 0
                    && matches!(
                        self.carryover.top_spanning_vitems.last(),
                        Some(VItem::Glue { .. })
                    )
                {
                    if let Some(VItem::Glue { spec, .. }) = self.carryover.top_spanning_vitems.pop()
                    {
                        self.carryover.top_spanning_height -= spec.width;
                    }
                    self.carryover.top_spanning_vitems.push(VItem::Glue {
                        spec: floatsep,
                        discardable: false,
                        span: SourceSpan::default(),
                    });
                    self.carryover.top_spanning_height += floatsep.width;
                }
                vitems.push(VItem::Glue {
                    spec: textfloatsep,
                    discardable: false,
                    span: SourceSpan::default(),
                });
                let added = vlist_natural_height(&vitems);
                self.carryover.top_spanning_height += added;
                self.carryover.top_spanning_vitems.extend(vitems);
            } else {
                let seq = self.next_deferred_float_seq();
                self.carryover.pending_spanning_floats.push(DeferredFloat {
                    placement: if placement == FloatPlacement::Page {
                        FloatPlacement::Page
                    } else {
                        FloatPlacement::Top
                    },
                    bang,
                    allows_page,
                    spanning: true,
                    seq,
                    vitems,
                    natural_height: float_h,
                });
            }
            return;
        }

        let avail = self.available_col_vsize(eqtb);
        match placement {
            FloatPlacement::Page => {
                let seq = self.next_deferred_float_seq();
                self.carryover.pending_top_floats.push(DeferredFloat {
                    placement: FloatPlacement::Page,
                    bang,
                    allows_page,
                    spanning: false,
                    seq,
                    vitems,
                    natural_height: float_h,
                });
            }
            FloatPlacement::Here => {
                let here_sep = if spec_str == "__algo2e_H" {
                    GlueSpec::new(
                        Scaled::from_pt_f64(6.5),
                        Scaled::from_pt_f64(2.0),
                        Scaled::from_pt_f64(2.0),
                    )
                } else {
                    intextsep
                };
                let sep_h = if self.carryover.has_boxes_on_page {
                    here_sep.width + here_sep.width
                } else {
                    here_sep.width
                };
                if self.carryover.natural_height + float_h + sep_h - self.carryover.total_shrink - here_sep.shrink <= avail
                    || (!self.carryover.has_boxes_on_page && float_h <= avail)
                {
                    if self.carryover.has_boxes_on_page {
                        self.carryover.pending_vitems.push(VItem::Glue {
                            spec: here_sep,
                            discardable: false,
                            span: SourceSpan::default(),
                        });
                    }
                    self.carryover.pending_vitems.extend(vitems);
                    self.carryover.pending_vitems.push(VItem::Glue {
                        spec: here_sep,
                        discardable: false,
                        span: SourceSpan::default(),
                    });
                    self.recompute_carryover_totals();
                } else {
                    let seq = self.next_deferred_float_seq();
                    self.carryover.pending_top_floats.push(DeferredFloat {
                        placement: FloatPlacement::Top,
                        bang,
                        allows_page,
                        spanning: false,
                        seq,
                        vitems,
                        natural_height: float_h,
                    });
                }
            }
            FloatPlacement::Top => {
                // LaTeX \@tryfcolumn / \@addtocurcol: in BOTH one-column and two-column mode, up to
                // `topnumber = 2` `[t]` floats (or unlimited when `!` is given, per `\@flsetnum`)
                // splice into the top area of the current column when no earlier `[t]` float is
                // waiting, `\topfraction` is respected, and the column fits.
                let max_top_h = if bang {
                    Scaled::from_sp(((avail.sp() as f64) * 0.88) as i32)
                } else {
                    Scaled::from_sp(((avail.sp() as f64) * top_frac) as i32)
                };
                let max_top_count = if bang { usize::MAX } else { 2 };
                let cur_top_count = self.carryover.pending_vitems
                    [..self.carryover.col_top_float_items_len.min(self.carryover.pending_vitems.len())]
                    .iter()
                    .filter(|it| matches!(it, VItem::Penalty(0)))
                    .count();
                let has_prev_top = cur_top_count > 0;
                let extra_sep = if has_prev_top { floatsep } else { textfloatsep };
                let new_top_h = if has_prev_top {
                    self.carryover.col_top_float_height + floatsep.width + float_h
                } else {
                    float_h
                };
                let fits_top_frac = new_top_h <= max_top_h
                    || (!self.carryover.has_boxes_on_page
                        && !has_prev_top
                        && float_h <= Scaled::from_sp(((avail.sp() as f64) * 0.85) as i32));
                let fits_col = self.carryover.natural_height + float_h + extra_sep.width
                    - self.carryover.total_shrink
                    - extra_sep.shrink
                    <= avail
                    || (!self.carryover.has_boxes_on_page && !has_prev_top && float_h <= avail);

                if self.carryover.pending_top_floats.is_empty()
                    && (cls_kind == 1 || self.carryover.pending_spanning_floats.is_empty())
                    && cur_top_count < max_top_count
                    && fits_top_frac
                    && fits_col
                {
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
                    let seq = self.next_deferred_float_seq();
                    self.carryover.pending_top_floats.push(DeferredFloat {
                        placement: FloatPlacement::Top,
                        bang,
                        allows_page,
                        spanning: false,
                        seq,
                        vitems,
                        natural_height: float_h,
                    });
                }
            }
            FloatPlacement::Bottom => {
                // LaTeX \@addtocurcol: up to `bottomnumber = 2` `[b]` floats attach to the current
                // column if no earlier `[b]` float is deferred, `\bottomfraction` is respected, and
                // the already-contributed column height still has room for it.
                let bot_frac = if bang {
                    0.85
                } else {
                    match cls_kind {
                        1 => 0.40,
                        2 | 10 => 0.90,
                        3 => 0.97,
                        _ => 0.30,
                    }
                };
                let full_col_avail = (vsize
                    - self.carryover.top_spanning_height
                    - self.carryover.footnote_height)
                    .max(Scaled::from_pt_int(72));
                let max_bot_h = Scaled::from_sp(((full_col_avail.sp() as f64) * bot_frac) as i32);
                let cur_bot_count = self.carryover.pending_bottom_floats.len();
                let cur_bot_h: Scaled = self
                    .carryover
                    .pending_bottom_floats
                    .iter()
                    .fold(Scaled::ZERO, |a, f| a + f.natural_height);
                let extra_sep = if cur_bot_count == 0 {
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
                if self.carryover.deferred_bottom_floats.is_empty()
                    && (bang || cur_bot_count < 2)
                    && fits_bot_frac
                    && fits_col
                {
                    self.carryover.pending_bottom_floats.push(DeferredFloat {
                        placement,
                        bang,
                        allows_page,
                        spanning: false,
                        seq: 0,
                        vitems,
                        natural_height: float_h,
                    });
                } else {
                    self.carryover.deferred_bottom_floats.push(DeferredFloat {
                        placement,
                        bang,
                        allows_page,
                        spanning: false,
                        seq: 0,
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
            2 | 10 => (0.90, 0.90),
            3 => (0.97, 0.97),
            _ => (0.70, 0.72),
        };
        let (floatsep, textfloatsep, _) = Self::effective_float_seps(eqtb, false);
        let (dbl_floatsep, dbl_textfloatsep, _) = Self::effective_float_seps(eqtb, true);

        if self.carryover.active_column == 0 && !self.carryover.pending_spanning_floats.is_empty() {
            let vsize = eqtb.dimen(DimenReg::VSIZE);
            let base_dbl_max = if cls_kind == 1 { 4usize } else { 2usize };
            let norm_span_h = Scaled::from_sp(((vsize.sp() as f64) * dbl_top_frac) as i32);
            let bang_span_h = Scaled::from_sp(((vsize.sp() as f64) * 0.88) as i32);
            let mut count = 0usize;
            let mut batch = Vec::new();
            let mut batch_h = Scaled::ZERO;
            loop {
                let Some(front) = self.carryover.pending_spanning_floats.first() else {
                    break;
                };
                if front.placement == FloatPlacement::Page {
                    break;
                }
                if cls_kind != 1
                    && self
                        .carryover
                        .pending_top_floats
                        .first()
                        .is_some_and(|tf| tf.seq > 0 && front.seq > 0 && tf.seq < front.seq)
                {
                    break;
                }
                if !front.bang && count >= base_dbl_max {
                    break;
                }
                let eff_max_h = if front.bang { bang_span_h } else { norm_span_h };
                let sep = if count > 0 { dbl_floatsep.width } else { Scaled::ZERO };
                if self.carryover.top_spanning_height + batch_h + sep + front.natural_height <= eff_max_h
                    || (self.carryover.top_spanning_height.sp() == 0
                        && count == 0
                        && front.natural_height <= Scaled::from_sp(((vsize.sp() as f64) * 0.85) as i32))
                {
                    let fl = self.carryover.pending_spanning_floats.remove(0);
                    if count > 0 {
                        batch.push(VItem::Glue {
                            spec: dbl_floatsep,
                            discardable: false,
                            span: SourceSpan::default(),
                        });
                        batch_h += dbl_floatsep.width;
                    }
                    batch_h += fl.natural_height;
                    batch.extend(fl.vitems);
                    count += 1;
                } else {
                    break;
                }
            }
            if !batch.is_empty() {
                batch.push(VItem::Glue {
                    spec: dbl_textfloatsep,
                    discardable: false,
                    span: SourceSpan::default(),
                });
                self.carryover.top_spanning_height += vlist_natural_height(&batch);
                self.carryover.top_spanning_vitems.extend(batch);
            }
        }

        if self.carryover.col_top_float_items_len == 0 && !self.carryover.pending_top_floats.is_empty() {
            let vsize = eqtb.dimen(DimenReg::VSIZE);
            let min_text_after_span =
                Scaled::from_sp(((vsize.sp() as f64) * 0.12) as i32);
            let avail = self.available_col_vsize(eqtb);
            let norm_top_h = Scaled::from_sp(((avail.sp() as f64) * top_frac) as i32);
            let bang_top_h = Scaled::from_sp(((avail.sp() as f64) * 0.88) as i32);
            let max_single_top_h = Scaled::from_sp(((avail.sp() as f64) * 0.85) as i32);
            let mut prefix = Vec::new();
            let mut used = Scaled::ZERO;
            let mut count = 0usize;
            loop {
                let Some(front) = self.carryover.pending_top_floats.first() else {
                    break;
                };
                if front.placement == FloatPlacement::Page {
                    break;
                }
                if self
                    .carryover
                    .pending_spanning_floats
                    .first()
                    .is_some_and(|sf| sf.seq > 0 && front.seq > 0 && sf.seq < front.seq)
                {
                    break;
                }
                if !front.bang && count >= 2 {
                    break;
                }
                let eff_max_h = if front.bang { bang_top_h } else { norm_top_h };
                let sep_before = if count > 0 { floatsep.width } else { Scaled::ZERO };
                let leaves_text_below_span = self.carryover.top_spanning_height.sp() == 0
                    || (avail - (used + sep_before + front.natural_height + textfloatsep.width)
                        >= min_text_after_span);
                if leaves_text_below_span
                    && (used + sep_before + front.natural_height <= eff_max_h
                        || (count == 0
                            && self.carryover.top_spanning_height.sp() == 0
                            && front.natural_height <= max_single_top_h))
                {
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
                    if used >= eff_max_h {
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
        self.normalize_deferred_float_seqs();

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
            loop {
                let Some(front) = self.carryover.deferred_bottom_floats.first() else {
                    break;
                };
                if !front.bang && self.carryover.pending_bottom_floats.len() >= 2 {
                    break;
                }
                let extra_sep = if self.carryover.pending_bottom_floats.is_empty() {
                    textfloatsep
                } else {
                    floatsep
                };
                let avail_now = self.available_col_vsize(eqtb);
                let eff_bot_h = if front.bang {
                    Scaled::from_sp(((full_col_avail.sp() as f64) * 0.85) as i32)
                } else {
                    max_bot_h
                };
                let fits_frac = cur_bot_h + front.natural_height <= eff_bot_h || cur_bot_h.sp() == 0;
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
        let is_twocol = eqtb.count(CountReg::COLUMN_COUNT) >= 2
            || self.carryover.active_column == 1
            || !self.carryover.col1_vitems.is_empty();
        let cur = core::mem::take(&mut self.carryover.pending_vitems);
        self.carryover.col_top_float_height = Scaled::ZERO;
        self.carryover.col_top_float_items_len = 0;
        if is_twocol && self.carryover.active_column == 1 {
            let col1 = core::mem::take(&mut self.carryover.col1_vitems);
            self.ship_assembled_page(col1, Some(cur), false, eqtb, fonts);
        } else if is_twocol {
            self.carryover.col1_footnotes = core::mem::take(&mut self.carryover.pending_footnotes);
            self.carryover.col1_footnote_height = self.carryover.footnote_height;
            self.carryover.footnote_height = Scaled::ZERO;
            self.ship_assembled_page(cur, Some(Vec::new()), false, eqtb, fonts);
        } else {
            self.ship_assembled_page(cur, None, false, eqtb, fonts);
        }
        self.carryover.active_column = 0;
        self.recompute_carryover_totals();
    }

    pub(in crate::engine) fn try_ship_pages(&mut self, eqtb: &mut Eqtb, fonts: &FontSystem, force_break: bool) {
        if self.tex_mode {
            self.tex_build_page(eqtb);
            return;
        }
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
        let (floatsep, textfloatsep, _) = Self::effective_float_seps(eqtb, false);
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
            self.ship_assembled_page(col1, Some(col_items), false, eqtb, fonts);
            self.carryover.active_column = 0;
            self.recompute_carryover_totals();
            self.ship_ready_float_pages(eqtb, fonts);
            self.inject_top_floats_at_column_start(eqtb);
        } else {
            self.ship_assembled_page(col_items, None, false, eqtb, fonts);
            self.recompute_carryover_totals();
            self.ship_ready_float_pages(eqtb, fonts);
            self.inject_top_floats_at_column_start(eqtb);
        }
    }

    fn next_deferred_float_seq(&self) -> u32 {
        self.carryover
            .pending_top_floats
            .iter()
            .chain(self.carryover.pending_spanning_floats.iter())
            .map(|f| f.seq)
            .max()
            .unwrap_or(0)
            + 1
    }

    pub(in crate::engine) fn normalize_deferred_float_seqs(&mut self) {
        let mut refs: Vec<(u32, bool, usize)> = self
            .carryover
            .pending_top_floats
            .iter()
            .enumerate()
            .map(|(i, f)| (f.seq, false, i))
            .chain(
                self.carryover
                    .pending_spanning_floats
                    .iter()
                    .enumerate()
                    .map(|(i, f)| (f.seq, true, i)),
            )
            .collect();
        refs.sort_by_key(|&(s, span, i)| (s, span, i));
        for (new_seq, (_, is_span, idx)) in refs.into_iter().enumerate() {
            let s = (new_seq + 1) as u32;
            if is_span {
                self.carryover.pending_spanning_floats[idx].seq = s;
            } else {
                self.carryover.pending_top_floats[idx].seq = s;
            }
        }
    }

    pub(in crate::engine) fn has_pending_floats(&self) -> bool {
        !self.carryover.pending_spanning_floats.is_empty()
            || !self.carryover.pending_top_floats.is_empty()
            || !self.carryover.deferred_bottom_floats.is_empty()
    }

    /// Pack up to `max_floats` (`totalnumber = 3`) floats onto a dedicated float-page column,
    /// centered vertically with LaTeX's `\@fptop` (`0pt plus 1fil`), `\@fpsep` (`fpsep plus 2fil`),
    /// and `\@fpbot` (`0pt plus 1fil`).
    fn pack_float_page_column(
        queue: &mut Vec<DeferredFloat>,
        vsize: Scaled,
        fpsep_w: Scaled,
        max_floats: usize,
    ) -> Vec<VItem> {
        let mut out = Vec::new();
        if queue.is_empty() {
            return out;
        }
        out.push(VItem::Glue {
            spec: GlueSpec::hfil(),
            discardable: false,
            span: SourceSpan::default(),
        });
        let fpsep_spec = GlueSpec {
            width: fpsep_w,
            stretch: Scaled::from_pt_int(2),
            stretch_order: GlueOrder::Fil,
            shrink: Scaled::ZERO,
            shrink_order: GlueOrder::Normal,
        };
        let mut used = Scaled::ZERO;
        let mut count = 0usize;
        while count < max_floats {
            let Some(front) = queue.first() else {
                break;
            };
            let sep = if count > 0 { fpsep_w } else { Scaled::ZERO };
            if count == 0 || used + sep + front.natural_height <= vsize {
                let mut fl = queue.remove(0);
                while matches!(fl.vitems.last(), Some(VItem::Penalty(_))) {
                    fl.vitems.pop();
                }
                if count > 0 {
                    out.push(VItem::Glue {
                        spec: fpsep_spec,
                        discardable: false,
                        span: SourceSpan::default(),
                    });
                    used += fpsep_w;
                }
                used += fl.natural_height;
                out.extend(fl.vitems);
                count += 1;
            } else {
                break;
            }
        }
        out.push(VItem::Glue {
            spec: GlueSpec::hfil(),
            discardable: false,
            span: SourceSpan::default(),
        });
        out
    }

    /// At a page boundary (`active_column == 0`), ship dedicated float page(s) (`\@tryfcolumn`)
    /// whenever the head of the float queue is `[p]` or exceeds `85%` of `\textheight` (too tall
    /// to share a text page), while keeping carry-over text lines intact for the next text page.
    pub(in crate::engine) fn ship_ready_float_pages(
        &mut self,
        eqtb: &mut Eqtb,
        fonts: &FontSystem,
    ) {
        if self.carryover.active_column != 0 || !self.carryover.top_spanning_vitems.is_empty() {
            return;
        }
        let vsize = eqtb.dimen(DimenReg::VSIZE);
        let cls_kind = eqtb.count(LAYOUT_CLASS_REG) & 0xFF;
        let tall_thresh = Scaled::from_sp(((vsize.sp() as f64) * 0.85) as i32);
        let fp_frac = if cls_kind == 0 && eqtb.count(CountReg::STANDARD_CLASS) != 0 {
            0.60
        } else {
            0.75
        };
        let fp_thresh = Scaled::from_sp(((vsize.sp() as f64) * fp_frac) as i32);
        let (floatsep, _, _) = class_float_seps(cls_kind, eqtb.count(CountReg::CLASS_PT));
        let fpsep_w = if cls_kind == 1 {
            Scaled::from_pt_f64(9.0)
        } else {
            floatsep.width
        };
        let is_twocol = eqtb.count(CountReg::COLUMN_COUNT) >= 2;

        let mut guard = 0usize;
        while guard < 64 {
            guard += 1;
            let ship_span_fp = self
                .carryover
                .pending_spanning_floats
                .first()
                .is_some_and(|f| {
                    f.placement == FloatPlacement::Page
                        || f.natural_height > tall_thresh
                        || (f.allows_page && f.natural_height >= fp_thresh)
                });
            if ship_span_fp {
                let saved_fn = core::mem::take(&mut self.carryover.pending_footnotes);
                let saved_fn_h = self.carryover.footnote_height;
                self.carryover.footnote_height = Scaled::ZERO;
                let fp_items = Self::pack_float_page_column(
                    &mut self.carryover.pending_spanning_floats,
                    vsize,
                    fpsep_w,
                    3,
                );
                self.ship_assembled_page(fp_items, None, true, eqtb, fonts);
                self.carryover.pending_footnotes = saved_fn;
                self.carryover.footnote_height = saved_fn_h;
                continue;
            }
            let ship_col_fp = self
                .carryover
                .pending_top_floats
                .first()
                .is_some_and(|f| {
                    f.placement == FloatPlacement::Page
                        || f.natural_height > tall_thresh
                        || (f.allows_page && f.natural_height >= fp_thresh)
                });
            if ship_col_fp && !is_twocol {
                let saved_fn = core::mem::take(&mut self.carryover.pending_footnotes);
                let saved_fn_h = self.carryover.footnote_height;
                self.carryover.footnote_height = Scaled::ZERO;
                let fp_items = Self::pack_float_page_column(
                    &mut self.carryover.pending_top_floats,
                    vsize,
                    fpsep_w,
                    3,
                );
                self.ship_assembled_page(fp_items, None, true, eqtb, fonts);
                self.carryover.pending_footnotes = saved_fn;
                self.carryover.footnote_height = saved_fn_h;
                continue;
            }
            if ship_col_fp && is_twocol {
                let saved_fn = core::mem::take(&mut self.carryover.pending_footnotes);
                let saved_fn_h = self.carryover.footnote_height;
                self.carryover.footnote_height = Scaled::ZERO;
                let c1 = Self::pack_float_page_column(
                    &mut self.carryover.pending_top_floats,
                    vsize,
                    fpsep_w,
                    3,
                );
                let c2 = if !self.carryover.pending_top_floats.is_empty() {
                    Self::pack_float_page_column(
                        &mut self.carryover.pending_top_floats,
                        vsize,
                        fpsep_w,
                        3,
                    )
                } else {
                    Vec::new()
                };
                self.ship_assembled_page(c1, Some(c2), true, eqtb, fonts);
                self.carryover.pending_footnotes = saved_fn;
                self.carryover.footnote_height = saved_fn_h;
                continue;
            }
            break;
        }
        self.normalize_deferred_float_seqs();
    }

    /// Flush the current partial text page (if `ship_current_text_first` and non-empty) and pack
    /// all waiting spanning / top / deferred-bottom floats onto dedicated float pages (`\clearpage`,
    /// `\FloatBarrier`, `\end{document}`), up to 3 floats per float page/column, vertically centered.
    pub(in crate::engine) fn flush_all_pending_floats(
        &mut self,
        ship_current_text_first: bool,
        eqtb: &mut Eqtb,
        fonts: &FontSystem,
    ) {
        let is_twocol = eqtb.count(CountReg::COLUMN_COUNT) >= 2;
        let cls_kind = eqtb.count(LAYOUT_CLASS_REG) & 0xFF;
        let (floatsep, textfloatsep, _) = Self::effective_float_seps(eqtb, false);
        let fpsep_w = if cls_kind == 1 {
            Scaled::from_pt_f64(9.0)
        } else {
            floatsep.width
        };

        if ship_current_text_first {
            let bfloats = core::mem::take(&mut self.carryover.pending_bottom_floats);
            let mut rem = core::mem::take(&mut self.carryover.pending_vitems);
            let has_visible = rem
                .iter()
                .any(|v| matches!(v, VItem::Line(_) | VItem::Rule { .. }))
                || !self.carryover.col1_vitems.is_empty()
                || !self.carryover.top_spanning_vitems.is_empty()
                || !self.carryover.pending_footnotes.is_empty()
                || !self.carryover.col1_footnotes.is_empty()
                || !bfloats.is_empty();

            self.carryover.col_top_float_height = Scaled::ZERO;
            self.carryover.col_top_float_items_len = 0;

            if has_visible {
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
                if is_twocol {
                    if self.carryover.active_column == 1 {
                        let col1 = core::mem::take(&mut self.carryover.col1_vitems);
                        self.ship_assembled_page(col1, Some(rem), false, eqtb, fonts);
                    } else {
                        self.carryover.col1_footnotes =
                            core::mem::take(&mut self.carryover.pending_footnotes);
                        self.carryover.col1_footnote_height = self.carryover.footnote_height;
                        self.carryover.footnote_height = Scaled::ZERO;
                        self.ship_assembled_page(rem, Some(Vec::new()), false, eqtb, fonts);
                    }
                    self.carryover.active_column = 0;
                } else {
                    self.ship_assembled_page(rem, None, false, eqtb, fonts);
                }
            }
            self.recompute_carryover_totals();
        }

        // Move any deferred `[b]` floats into the float-page queue in order.
        let def_bot = core::mem::take(&mut self.carryover.deferred_bottom_floats);
        self.carryover.pending_top_floats.extend(def_bot);

        let vsize = eqtb.dimen(DimenReg::VSIZE);
        let mut guard = 0usize;
        while (!self.carryover.pending_spanning_floats.is_empty()
            || !self.carryover.pending_top_floats.is_empty())
            && guard < 256
        {
            guard += 1;
            if !self.carryover.pending_spanning_floats.is_empty() {
                let fp_items = Self::pack_float_page_column(
                    &mut self.carryover.pending_spanning_floats,
                    vsize,
                    fpsep_w,
                    3,
                );
                self.ship_assembled_page(fp_items, None, true, eqtb, fonts);
            } else if is_twocol {
                let c1 = Self::pack_float_page_column(
                    &mut self.carryover.pending_top_floats,
                    vsize,
                    fpsep_w,
                    3,
                );
                let c2 = if !self.carryover.pending_top_floats.is_empty() {
                    Self::pack_float_page_column(
                        &mut self.carryover.pending_top_floats,
                        vsize,
                        fpsep_w,
                        3,
                    )
                } else {
                    Vec::new()
                };
                self.ship_assembled_page(c1, Some(c2), true, eqtb, fonts);
            } else {
                let c1 = Self::pack_float_page_column(
                    &mut self.carryover.pending_top_floats,
                    vsize,
                    fpsep_w,
                    3,
                );
                self.ship_assembled_page(c1, None, true, eqtb, fonts);
            }
        }
        self.carryover.active_column = 0;
        self.recompute_carryover_totals();
    }

    pub(in crate::engine) fn finish_document(
        &mut self,
        eqtb: &mut Eqtb,
        fonts: &FontSystem,
        hyphen: &HyphenationDict,
    ) {
        self.abandon_open_boxes();
        if self.tex_mode {
            // TeX mode: `\end` already emptied the lists through the output routine
            // (tex.web §1054); after a fatal error nothing more is typeset.
            return;
        }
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
        self.flush_all_pending_floats(true, eqtb, fonts);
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
                VItem::Penalty(_) | VItem::Whatsit(_) => {}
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
        is_float_page: bool,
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
        let ps_flags = eqtb.count(CountReg::CAPTION_PAGESTYLE_FLAGS);
        let nonacm = (cls_flags & 512) != 0;
        let twoside = (cls_flags & (1 << 13)) != 0;
        let ieee_conf_empty = cls_kind == 1
            && (eqtb.dimen(DimenReg::LATEX_HEADHEIGHT).sp() == 0
                || ((cls_flags & (1 << 16)) == 0
                    && vsize < Scaled::from_pt_f64(685.0)
                    && full_tw > Scaled::from_pt_f64(500.0)));
        let pg_str = display_num.to_string();
        let (normal_pt, _) = latex_size_pt(eqtb.count(CountReg::CLASS_PT), LatexSize::Normal);
        let read_toks_str = |reg: usize| -> String {
            let Some(toks) = eqtb.toks(reg) else {
                return String::new();
            };
            let mut s = String::with_capacity(toks.len());
            for t in toks.iter() {
                if let ferritex_core::TokenKind::Char { ch, .. } = t.kind {
                    s.push(ch);
                }
            }
            s
        };
        let is_acm_acmart = cls_kind == 3 && (cls_flags & LAYOUT_FLAG_SIG_ALTERNATE) == 0;
        let is_acm_journal = is_acm_acmart && (cls_flags & LAYOUT_FLAG_ACM_JOURNAL) != 0;
        if is_acm_acmart {
            // `acmart` / `aamas`: pages 2+ render an `8pt` Biolinum sans-serif running header:
            // - `acmlarge` / `acmsmall` (`is_acm_journal`): even `<page>  •  <ShortAuthors>` left,
            //   odd `<ShortTitle>  •  <page>` right, and NO bottom center page number!
            // - `sigconf` / `aamas` / `sigplan`: even `ConfInfo` left + `ShortAuthors` right,
            //   odd `ShortTitle` left + `ConfInfo` right; bottom page number only if `!nonacm`.
            if display_num >= 2 {
                let hdr_fk = Self::find_named_or_styled_font(
                    fonts,
                    &["LinBiolinumT-tlf-ot1", "cmss8", "cmss10"],
                    FontStyle::Roman,
                    Scaled::from_pt_f64(8.0),
                );
                let headsep = eqtb.dimen(DimenReg::LATEX_HEADSEP);
                let hdr_y = (voffset - headsep - Scaled::from_pt_f64(2.8))
                    .max(Scaled::from_pt_f64(20.0));
                let sh_ti = read_toks_str(ferritex_core::eqtb::ToksReg::RUNNING_TITLE);
                let sh_au = read_toks_str(ferritex_core::eqtb::ToksReg::RUNNING_AUTHOR);
                let conf_info = read_toks_str(ferritex_core::eqtb::ToksReg::ACM_CONF);

                let fit_to_width = |txt: &str, max_w: Scaled| -> (String, LayoutBox) {
                    let b = self.text_box(txt, hdr_fk, 0x0000_00ff, SourceSpan::default(), fonts);
                    if b.width <= max_w || max_w <= Scaled::from_pt_f64(24.0) {
                        return (txt.to_string(), b);
                    }
                    let mut words: Vec<&str> = txt.split_whitespace().collect();
                    while words.len() > 1 {
                        words.pop();
                        let cand = format!("{}...", words.join(" "));
                        let cb =
                            self.text_box(&cand, hdr_fk, 0x0000_00ff, SourceSpan::default(), fonts);
                        if cb.width <= max_w {
                            return (cand, cb);
                        }
                    }
                    (txt.to_string(), b)
                };

                if is_acm_journal {
                    let quad = Scaled::from_pt_f64(8.0);
                    let bullet_fk = FontKey::styled(FontStyle::MathSymbol, Scaled::from_pt_f64(6.5));
                    let bul_gm = fonts.glyph(bullet_fk, 0x0f);
                    let bul_w = bul_gm.width;
                    let pg_box =
                        self.text_box(&pg_str, hdr_fk, 0x0000_00ff, SourceSpan::default(), fonts);

                    if display_num % 2 == 0 {
                        let mut cur_x = hoffset;
                        let mut ins_i = 0usize;
                        if !nonacm {
                            elements.insert(
                                ins_i,
                                LayoutElement::GlyphRun {
                                    x: cur_x,
                                    baseline_y: hdr_y,
                                    text: pg_str.clone(),
                                    font: hdr_fk,
                                    width: pg_box.width,
                                    color_rgba: 0x0000_00ff,
                                    span: SourceSpan::default(),
                                },
                            );
                            ins_i += 1;
                            cur_x += pg_box.width;
                            if !sh_au.is_empty() {
                                cur_x += quad;
                                elements.insert(
                                    ins_i,
                                    LayoutElement::GlyphRun {
                                        x: cur_x,
                                        baseline_y: hdr_y,
                                        text: String::from("\u{2022}"),
                                        font: bullet_fk,
                                        width: bul_w,
                                        color_rgba: 0x0000_00ff,
                                        span: SourceSpan::default(),
                                    },
                                );
                                ins_i += 1;
                                cur_x += bul_w + quad;
                            }
                        }
                        if !sh_au.is_empty() {
                            let max_au_w = (hoffset + full_tw - cur_x).max(Scaled::from_pt_f64(40.0));
                            let (au_txt, au_box) = fit_to_width(&sh_au, max_au_w);
                            elements.insert(
                                ins_i,
                                LayoutElement::GlyphRun {
                                    x: cur_x,
                                    baseline_y: hdr_y,
                                    text: au_txt,
                                    font: hdr_fk,
                                    width: au_box.width,
                                    color_rgba: 0x0000_00ff,
                                    span: SourceSpan::default(),
                                },
                            );
                        }
                    } else {
                        let right_edge = hoffset + full_tw;
                        let mut ins_i = 0usize;
                        let mut left_limit_x = right_edge;
                        if !nonacm {
                            let pg_x = right_edge - pg_box.width;
                            elements.insert(
                                ins_i,
                                LayoutElement::GlyphRun {
                                    x: pg_x,
                                    baseline_y: hdr_y,
                                    text: pg_str.clone(),
                                    font: hdr_fk,
                                    width: pg_box.width,
                                    color_rgba: 0x0000_00ff,
                                    span: SourceSpan::default(),
                                },
                            );
                            ins_i += 1;
                            left_limit_x = pg_x;
                            if !sh_ti.is_empty() {
                                let bul_x = pg_x - quad - bul_w;
                                elements.insert(
                                    ins_i,
                                    LayoutElement::GlyphRun {
                                        x: bul_x,
                                        baseline_y: hdr_y,
                                        text: String::from("\u{2022}"),
                                        font: bullet_fk,
                                        width: bul_w,
                                        color_rgba: 0x0000_00ff,
                                        span: SourceSpan::default(),
                                    },
                                );
                                ins_i += 1;
                                left_limit_x = bul_x - quad;
                            }
                        }
                        if !sh_ti.is_empty() {
                            let max_ti_w = (left_limit_x - hoffset).max(Scaled::from_pt_f64(40.0));
                            let (ti_txt, ti_box) = fit_to_width(&sh_ti, max_ti_w);
                            let ti_x = (left_limit_x - ti_box.width).max(hoffset);
                            elements.insert(
                                ins_i,
                                LayoutElement::GlyphRun {
                                    x: ti_x,
                                    baseline_y: hdr_y,
                                    text: ti_txt,
                                    font: hdr_fk,
                                    width: ti_box.width,
                                    color_rgba: 0x0000_00ff,
                                    span: SourceSpan::default(),
                                },
                            );
                        }
                    }
                } else {
                    let (left_raw, right_raw) = if display_num % 2 == 0 {
                        (conf_info.as_str(), sh_au.as_str())
                    } else {
                        (sh_ti.as_str(), conf_info.as_str())
                    };
                    let mut ins_i = 0usize;
                    let mut right_w = Scaled::ZERO;
                    if !right_raw.is_empty() {
                        let (r_txt, r_box) = fit_to_width(right_raw, full_tw);
                        right_w = r_box.width;
                        let r_x = (hoffset + full_tw - r_box.width).max(hoffset);
                        elements.insert(
                            ins_i,
                            LayoutElement::GlyphRun {
                                x: r_x,
                                baseline_y: hdr_y,
                                text: r_txt,
                                font: hdr_fk,
                                width: r_box.width,
                                color_rgba: 0x0000_00ff,
                                span: SourceSpan::default(),
                            },
                        );
                        ins_i += 1;
                    }
                    if !left_raw.is_empty() {
                        let max_left_w = if right_w.sp() > 0 {
                            (full_tw - right_w - Scaled::from_pt_f64(14.0))
                                .max(Scaled::from_pt_f64(48.0))
                        } else {
                            full_tw
                        };
                        let (l_txt, l_box) = fit_to_width(left_raw, max_left_w);
                        if right_w.sp() == 0
                            || hoffset + l_box.width + Scaled::from_pt_f64(6.0)
                                <= hoffset + full_tw - right_w
                        {
                            elements.insert(
                                ins_i,
                                LayoutElement::GlyphRun {
                                    x: hoffset,
                                    baseline_y: hdr_y,
                                    text: l_txt,
                                    font: hdr_fk,
                                    width: l_box.width,
                                    color_rgba: 0x0000_00ff,
                                    span: SourceSpan::default(),
                                },
                            );
                        }
                    }
                }
            }
            if !nonacm && !is_acm_journal {
                let fn_fk = FontKey::styled(FontStyle::Roman, Scaled::from_pt_f64(8.0));
                let pg_box =
                    self.text_box(&pg_str, fn_fk, 0x0000_00ff, SourceSpan::default(), fonts);
                let footer_x = hoffset + Scaled::from_sp((full_tw.sp() - pg_box.width.sp()) / 2);
                let footer_y = voffset + vsize + Scaled::from_pt_int(24);
                elements.push(LayoutElement::GlyphRun {
                    x: footer_x,
                    baseline_y: footer_y,
                    text: pg_str.clone(),
                    font: fn_fk,
                    width: pg_box.width,
                    color_rgba: 0x0000_00ff,
                    span: SourceSpan::default(),
                });
            }
        } else {
            // Conference running headers (`arxiv.sty` on pages 2+, `locata.sty` on pages 2+)
            if cls_kind == 21 && display_num >= 2 {
                let hdr_raw = read_toks_str(ferritex_core::ToksReg::ARXIV_RUNNING_HEADER);
                if !hdr_raw.is_empty() {
                    let fk_big = FontKey::styled(FontStyle::Roman, Scaled::from_pt_f64(10.0));
                    let fk_sc = FontKey::styled(FontStyle::Roman, Scaled::from_pt_f64(8.0));
                    let mut runs: Vec<(String, FontKey)> = Vec::new();
                    for ch in hdr_raw.chars() {
                        let (out_s, fk) = if ch.is_lowercase() {
                            (ch.to_uppercase().collect::<String>(), fk_sc)
                        } else {
                            (ch.to_string(), fk_big)
                        };
                        if let Some((prev_s, prev_fk)) = runs.last_mut() {
                            if *prev_fk == fk {
                                prev_s.push_str(&out_s);
                                continue;
                            }
                        }
                        runs.push((out_s, fk));
                    }
                    let boxes: Vec<LayoutBox> = runs
                        .iter()
                        .map(|(s, fk)| self.text_box(s, *fk, 0x0000_00ff, SourceSpan::default(), fonts))
                        .collect();
                    let total_w: Scaled = boxes.iter().fold(Scaled::ZERO, |a, b| a + b.width);
                    let start_x = if (ps_flags & CountReg::ARXIV_HDR_FLAG_RHEAD) != 0 {
                        (hoffset + full_tw - total_w).max(hoffset)
                    } else {
                        hoffset + Scaled::from_sp(((full_tw - total_w).sp().max(0)) / 2)
                    };
                    let hs = eqtb
                        .dimen(DimenReg::LATEX_HEADSEP)
                        .max(Scaled::from_pt_f64(25.0));
                    let hdr_y = (voffset - hs).max(Scaled::from_pt_f64(24.0));
                    let mut hdr_elems: Vec<LayoutElement> = Vec::new();
                    let mut cur_x = start_x;
                    for b in &boxes {
                        blit_box(&mut hdr_elems, b, cur_x, hdr_y);
                        cur_x += b.width;
                    }
                    elements.splice(0..0, hdr_elems);
                }
            } else if cls_kind == 23 && (cls_flags & (1 << 21)) != 0 && display_num >= 2 {
                let loc_fk = FontKey::styled(FontStyle::Italic, Scaled::from_pt_f64(9.0));
                let loc_box = self.text_box(
                    "LOCATA Challenge Workshop, a satellite event of IWAENC 2018",
                    loc_fk,
                    0x0000_00ff,
                    SourceSpan::default(),
                    fonts,
                );
                let hdr_y = (voffset - Scaled::from_pt_f64(24.0)).max(Scaled::from_pt_f64(24.0));
                let mut hdr_elems = Vec::new();
                blit_box(&mut hdr_elems, &loc_box, hoffset, hdr_y);
                elements.splice(0..0, hdr_elems);
            }
        }

        let conf_empty_default = matches!(cls_kind, 22..=24)
            && (ps_flags & CountReg::PS_FLAG_EXPLICIT_NONEMPTY) == 0;
        let conf_p1_empty = matches!(cls_kind, 20 | 21)
            && display_num == 1
            && (ps_flags & CountReg::PS_FLAG_P1_EMPTY) != 0;

        if is_acm_acmart {
            // Handled above in `if is_acm_acmart`.
        } else if (cls_kind == 3 && nonacm)
            || ieee_conf_empty
            || (ps_flags & CountReg::PS_FLAG_EXPLICIT_EMPTY) != 0
            || conf_empty_default
            || conf_p1_empty
            || (is_float_page && (ps_flags & CountReg::FLOATPAG_FLAG_EMPTY) != 0)
        {
            // `\pagestyle{empty}`, `\thispagestyle{empty}`, or `\floatpagestyle{empty}`: no page number.
        } else if cls_kind == 2 && display_num == 1 {
            // revtex4-2 page 1 (\thispagestyle{titlepage}): no page number.
        } else if cls_kind == 8 && display_num == 1 {
            // elsarticle [5p,final] page 1: no footer page number.
        } else if cls_kind == 10 {
            // mn2e / mnras:
            // - page 1 (`\ps@titlepage`): bottom-left `© <pubyear> RAS`
            // - pages 2+ (`\ps@headings`): `12pt` (`\Large`) page number + `1.5em` + italic short
            //   author (even) / short title (odd), plus `8pt` (`\small`) footer
            //   `© <pubyear> RAS, MNRAS <vol>, <pagerange>` (flush-right on even, flush-left on odd).
            let raw_meta = read_toks_str(ferritex_core::eqtb::ToksReg::PUBYEAR);
            let mut parts = raw_meta.split('\x1f');
            let pubyr = parts.next().unwrap_or("").trim();
            let vol = parts.next().unwrap_or("000").trim();
            let pr_raw = parts.next().unwrap_or("1--1").trim();
            let rom8 = FontKey::styled(FontStyle::Roman, Scaled::from_pt_f64(8.0));
            let bf8 = FontKey::styled(FontStyle::Bold, Scaled::from_pt_f64(8.0));
            let footer_y = voffset
                + vsize
                + eqtb
                    .dimen(DimenReg::LATEX_FOOTSKIP)
                    .max(Scaled::from_pt_int(22));
            let tc_slot_opt = fonts
                .slots()
                .iter()
                .position(|d| d.tfm_name == "tcrm0800");
            if display_num == 1 {
                if !pubyr.is_empty() {
                    if let Some(tc_slot) = tc_slot_opt {
                        let tc_fk = FontKey {
                            style: FontStyle::Roman,
                            size_sp: Scaled::from_pt_f64(8.0),
                            tfm_id: tc_slot as u16,
                            expand_permille: 0,
                        };
                        let sym_w = fonts.glyph(tc_fk, 169).width;
                        elements.push(LayoutElement::GlyphRun {
                            x: hoffset,
                            baseline_y: footer_y,
                            text: String::from("\u{00a9}"),
                            font: tc_fk,
                            width: sym_w,
                            color_rgba: 0x0000_00ff,
                            span: SourceSpan::default(),
                        });
                        let tail = format!(" {pubyr} RAS");
                        let tail_box =
                            self.text_box(&tail, rom8, 0x0000_00ff, SourceSpan::default(), fonts);
                        blit_box(&mut elements, &tail_box, hoffset + sym_w, footer_y);
                    } else {
                        let cr_txt = format!("(c) {pubyr} RAS");
                        let cr_box =
                            self.text_box(&cr_txt, rom8, 0x0000_00ff, SourceSpan::default(), fonts);
                        blit_box(&mut elements, &cr_box, hoffset, footer_y);
                    }
                }
            } else {
                let rom_hdr = FontKey::styled(FontStyle::Roman, Scaled::from_pt_f64(12.0));
                let it_hdr = FontKey::styled(FontStyle::Italic, Scaled::from_pt_f64(12.0));
                let pg_box =
                    self.text_box(&pg_str, rom_hdr, 0x0000_00ff, SourceSpan::default(), fonts);
                let hdr_y = (voffset - Scaled::from_pt_f64(15.0)).max(Scaled::from_pt_f64(20.0));
                let hdr_gap = Scaled::from_pt_f64(17.6);
                let mut hdr_elems: Vec<LayoutElement> = Vec::new();
                if display_num % 2 == 0 {
                    blit_box(&mut hdr_elems, &pg_box, hoffset, hdr_y);
                    let sh_au = read_toks_str(ferritex_core::eqtb::ToksReg::RUNNING_AUTHOR);
                    if !sh_au.is_empty() {
                        let au_box =
                            self.text_box(&sh_au, it_hdr, 0x0000_00ff, SourceSpan::default(), fonts);
                        blit_box(&mut hdr_elems, &au_box, hoffset + pg_box.width + hdr_gap, hdr_y);
                    }
                } else {
                    let pg_x = hoffset + full_tw - pg_box.width;
                    let sh_ti = read_toks_str(ferritex_core::eqtb::ToksReg::RUNNING_TITLE);
                    if !sh_ti.is_empty() {
                        let ti_box =
                            self.text_box(&sh_ti, it_hdr, 0x0000_00ff, SourceSpan::default(), fonts);
                        let ti_x = (pg_x - hdr_gap - ti_box.width).max(hoffset);
                        blit_box(&mut hdr_elems, &ti_box, ti_x, hdr_y);
                    }
                    blit_box(&mut hdr_elems, &pg_box, pg_x, hdr_y);
                }
                elements.splice(0..0, hdr_elems);

                if !pubyr.is_empty() {
                    let vol_s = if vol.is_empty() { "000" } else { vol };
                    let pr_s = if pr_raw.is_empty() { "1--1" } else { pr_raw };
                    let mid_txt = if tc_slot_opt.is_some() {
                        format!(" {pubyr} RAS, MNRAS ")
                    } else {
                        format!("(c) {pubyr} RAS, MNRAS ")
                    };
                    let mid_box =
                        self.text_box(&mid_txt, rom8, 0x0000_00ff, SourceSpan::default(), fonts);
                    let vol_box =
                        self.text_box(vol_s, bf8, 0x0000_00ff, SourceSpan::default(), fonts);
                    let pr_txt = format!(", {pr_s}");
                    let pr_box =
                        self.text_box(&pr_txt, rom8, 0x0000_00ff, SourceSpan::default(), fonts);
                    let (sym_fk_opt, sym_w) = if let Some(tc_slot) = tc_slot_opt {
                        let fk = FontKey {
                            style: FontStyle::Roman,
                            size_sp: Scaled::from_pt_f64(8.0),
                            tfm_id: tc_slot as u16,
                            expand_permille: 0,
                        };
                        (Some(fk), fonts.glyph(fk, 169).width)
                    } else {
                        (None, Scaled::ZERO)
                    };
                    let total_foot_w = sym_w + mid_box.width + vol_box.width + pr_box.width;
                    let foot_x = if display_num % 2 == 0 {
                        hoffset + full_tw - total_foot_w
                    } else {
                        hoffset
                    };
                    let mut cur_x = foot_x;
                    if let Some(tc_fk) = sym_fk_opt {
                        elements.push(LayoutElement::GlyphRun {
                            x: cur_x,
                            baseline_y: footer_y,
                            text: String::from("\u{00a9}"),
                            font: tc_fk,
                            width: sym_w,
                            color_rgba: 0x0000_00ff,
                            span: SourceSpan::default(),
                        });
                        cur_x += sym_w;
                    }
                    blit_box(&mut elements, &mid_box, cur_x, footer_y);
                    cur_x += mid_box.width;
                    blit_box(&mut elements, &vol_box, cur_x, footer_y);
                    cur_x += vol_box.width;
                    blit_box(&mut elements, &pr_box, cur_x, footer_y);
                }
            }
        } else if cls_kind == 12 {
            // iopart: page 1 empty; pages 2+ have 10pt running header (`Short Title` + page no), no footer.
            if display_num >= 2 {
                let hdr_pt = if eqtb.count(CountReg::CLASS_PT) >= 12 {
                    10.0
                } else {
                    8.0
                };
                let rom_fk = FontKey::styled(FontStyle::Roman, Scaled::from_pt_f64(hdr_pt));
                let it_fk = FontKey::styled(FontStyle::Italic, Scaled::from_pt_f64(hdr_pt));
                let pg_box =
                    self.text_box(&pg_str, rom_fk, 0x0000_00ff, SourceSpan::default(), fonts);
                let hdr_y = (voffset - Scaled::from_pt_f64(14.0)).max(Scaled::from_pt_f64(20.0));
                let twoside = (eqtb.count(LAYOUT_CLASS_REG) & LAYOUT_FLAG_TWOSIDE) != 0;
                let swap_even = twoside && display_num % 2 == 0;
                let pg_x = if !swap_even {
                    hoffset + full_tw - pg_box.width
                } else {
                    hoffset
                };
                elements.insert(
                    0,
                    LayoutElement::GlyphRun {
                        x: pg_x,
                        baseline_y: hdr_y,
                        text: pg_str,
                        font: rom_fk,
                        width: pg_box.width,
                        color_rgba: 0x0000_00ff,
                        span: SourceSpan::default(),
                    },
                );
                let sh_ti = read_toks_str(ferritex_core::eqtb::ToksReg::RUNNING_TITLE);
                if !sh_ti.is_empty() {
                    let ti_box =
                        self.text_box(&sh_ti, it_fk, 0x0000_00ff, SourceSpan::default(), fonts);
                    let ti_x = if !swap_even {
                        hoffset
                    } else {
                        (hoffset + full_tw - ti_box.width).max(hoffset + pg_box.width + Scaled::from_pt_f64(12.0))
                    };
                    elements.insert(
                        1,
                        LayoutElement::GlyphRun {
                            x: ti_x,
                            baseline_y: hdr_y,
                            text: sh_ti,
                            font: it_fk,
                            width: ti_box.width,
                            color_rgba: 0x0000_00ff,
                            span: SourceSpan::default(),
                        },
                    );
                }
            }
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
            let max_elem_y = elements
                .iter()
                .filter_map(|el| match el {
                    LayoutElement::GlyphRun { baseline_y, .. } => Some(*baseline_y),
                    LayoutElement::Rule { top_y, height, .. }
                    | LayoutElement::Image { top_y, height, .. }
                    | LayoutElement::VectorGraphic { top_y, height, .. } => Some(*top_y + *height),
                    _ => None,
                })
                .max()
                .unwrap_or(Scaled::ZERO);
            let use_hdr = (is_float_page && (ps_flags & CountReg::FLOATPAG_FLAG_HEADINGS) != 0)
                || max_elem_y + Scaled::from_pt_f64(10.0) >= footer_y;
            if use_hdr {
                // `floatpag.sty` default `headings` style (and oversized float pages):
                // place page number in top header (`twoside` alternates outer corners, `oneside` right).
                let hdr_x = if !twoside || display_num % 2 != 0 {
                    hoffset + full_tw - pg_box.width
                } else {
                    hoffset
                };
                let hs = eqtb
                    .dimen(DimenReg::LATEX_HEADSEP)
                    .max(Scaled::from_pt_f64(20.0));
                let hdr_y = (voffset - hs).max(Scaled::from_pt_f64(24.0));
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
            VItem::Penalty(_) | VItem::Whatsit(_) => {}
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
            VItem::Penalty(_) | VItem::Whatsit(_) => {}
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
            VItem::Penalty(_) | VItem::Whatsit(_) => {}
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
                LayoutElement::Write { stream, toks } => {
                    6u8.hash(h);
                    stream.hash(h);
                    toks.hash(h);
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
            VItem::Penalty(_) | VItem::Whatsit(_) => {}
        }
    }
    best.unwrap_or(items.len()).max(1)
}
