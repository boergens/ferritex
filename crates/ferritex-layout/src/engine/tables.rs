//! Alignments (`tabular`, `array`, `\halign`): measuring cells and setting rows.

use super::*;

enum LocalTableRow {
    Measured(MeasuredTableRow),
    Caption {
        lines: Vec<BrokenLine>,
        labels: Vec<String>,
    },
}

impl StomachBuilder {
    pub(in crate::engine) fn layout_alignment_table(
        &mut self,
        col_aligns: &[ColAlign],
        rows: &[TableRow],
        centered: bool,
        eqtb: &mut Eqtb,
        fonts: &FontSystem,
        span: SourceSpan,
    ) {
        if rows.is_empty() {
            return;
        }
        let mut max_cols = rows
            .iter()
            .map(|r| match r {
                TableRow::Cells(c) => c.iter().map(|cell| cell.col_span.max(1)).sum(),
                _ => 0,
            })
            .max()
            .unwrap_or(0);
        if max_cols == 0 {
            if rows
                .iter()
                .any(|r| matches!(r, TableRow::Caption { .. } | TableRow::Rule { .. }))
            {
                max_cols = col_aligns.len().max(1);
            } else {
                return;
            }
        }

        let mut first_head_raw: Option<Vec<&TableRow>> = None;
        let mut head_raw: Option<Vec<&TableRow>> = None;
        let mut foot_raw: Option<Vec<&TableRow>> = None;
        let mut last_foot_raw: Option<Vec<&TableRow>> = None;
        let mut cur_chunk: Vec<&TableRow> = Vec::new();
        let mut has_section_marks = false;

        for row in rows {
            match row {
                TableRow::SectionMark(sec) => {
                    has_section_marks = true;
                    let taken = core::mem::take(&mut cur_chunk);
                    match sec {
                        ferritex_vm::vm::LongtableSection::FirstHead => first_head_raw = Some(taken),
                        ferritex_vm::vm::LongtableSection::Head => head_raw = Some(taken),
                        ferritex_vm::vm::LongtableSection::Foot => foot_raw = Some(taken),
                        ferritex_vm::vm::LongtableSection::LastFoot => last_foot_raw = Some(taken),
                        ferritex_vm::vm::LongtableSection::Body => {}
                    }
                }
                other => cur_chunk.push(other),
            }
        }
        let body_raw = cur_chunk;

        let hsize = eqtb.dimen(DimenReg::HSIZE);
        let initial_base_size = if hsize < Scaled::from_pt_int(270) && max_cols >= 4 {
            Scaled::from_sp(((eqtb.font().size_sp.sp() as f64) * 0.88).round() as i32)
        } else {
            eqtb.font().size_sp
        };
        let color = eqtb.color_rgba();
        let default_gap = Scaled::from_pt_f64(11.0);
        let pad_lr = Scaled::from_pt_f64(3.0);
        let gaps_n = max_cols.saturating_sub(1) as i32;

        let measure_all_sections =
            |builder: &Self, base_sz: Scaled| -> (
                Vec<Scaled>,
                Option<Vec<LocalTableRow>>,
                Option<Vec<LocalTableRow>>,
                Option<Vec<LocalTableRow>>,
                Option<Vec<LocalTableRow>>,
                Vec<LocalTableRow>,
            ) {
                let mut cwidths = vec![Scaled::ZERO; max_cols];
                let fh = first_head_raw.as_ref().map(|s| {
                    builder.measure_table_row_slice(s, base_sz, color, &mut cwidths, eqtb, fonts, span)
                });
                let hd = head_raw.as_ref().map(|s| {
                    builder.measure_table_row_slice(s, base_sz, color, &mut cwidths, eqtb, fonts, span)
                });
                let ft = foot_raw.as_ref().map(|s| {
                    builder.measure_table_row_slice(s, base_sz, color, &mut cwidths, eqtb, fonts, span)
                });
                let lf = last_foot_raw.as_ref().map(|s| {
                    builder.measure_table_row_slice(s, base_sz, color, &mut cwidths, eqtb, fonts, span)
                });
                let bd = builder.measure_table_row_slice(
                    &body_raw,
                    base_sz,
                    color,
                    &mut cwidths,
                    eqtb,
                    fonts,
                    span,
                );
                // Second pass: ensure any multi-column cell (`span_n > 1`) fits across its spanned columns.
                for mslice in [
                    fh.as_deref(),
                    hd.as_deref(),
                    ft.as_deref(),
                    lf.as_deref(),
                    Some(bd.as_slice()),
                ]
                .into_iter()
                .flatten()
                {
                    Self::apply_multicolumn_width_pass(mslice, max_cols, default_gap, &mut cwidths);
                }
                (cwidths, fh, hd, ft, lf, bd)
            };

        let (mut col_widths, mut fh_m, mut hd_m, mut ft_m, mut lf_m, mut bd_m) =
            measure_all_sections(self, initial_base_size);

        // If a wide (`sideways` / `sidewaystable` / `landscape` / multi-column) table would still
        // exceed the physical printable page width even with minimum column gaps, scale down font
        // size slightly so all columns stay unclipped on the page.
        let page_w = eqtb.dimen(DimenReg::PDF_PAGE_WIDTH);
        let hoffset = eqtb.dimen(DimenReg::HOFFSET);
        let max_printable_w = if page_w > Scaled::from_pt_int(100) {
            (page_w - Scaled::from_pt_int(36)).max(hsize)
        } else {
            hsize
        };
        let mut sum_cols: Scaled = col_widths
            .iter()
            .copied()
            .fold(Scaled::ZERO, |a, b| a + b);
        let min_gap = Scaled::from_pt_f64(4.5);
        let min_total_w =
            sum_cols + pad_lr + pad_lr + Scaled::from_sp(min_gap.sp() * gaps_n);
        if min_total_w > max_printable_w && sum_cols > Scaled::ZERO {
            let avail_for_cols = (max_printable_w
                - pad_lr
                - pad_lr
                - Scaled::from_sp(min_gap.sp() * gaps_n))
                .max(Scaled::from_pt_int(72));
            let scale = ((avail_for_cols.sp() as f64) / (sum_cols.sp() as f64)).clamp(0.55, 0.98);
            let scaled_sz =
                Scaled::from_sp(((initial_base_size.sp() as f64) * scale).round() as i32);
            (col_widths, fh_m, hd_m, ft_m, lf_m, bd_m) = measure_all_sections(self, scaled_sz);
            sum_cols = col_widths
                .iter()
                .copied()
                .fold(Scaled::ZERO, |a, b| a + b);
        }

        let col_gap = if gaps_n > 0
            && sum_cols + pad_lr + pad_lr + Scaled::from_sp(default_gap.sp() * gaps_n) > hsize
        {
            Scaled::from_sp(
                ((hsize - sum_cols - pad_lr - pad_lr).sp() / gaps_n).max(min_gap.sp()),
            )
        } else {
            default_gap
        };
        let table_w = sum_cols + Scaled::from_sp(col_gap.sp() * gaps_n) + pad_lr + pad_lr;

        let table_x = if centered || self.carryover.centering {
            if table_w <= hsize {
                Scaled::from_sp((hsize - table_w).sp() / 2)
            } else {
                let min_x = -(hoffset - Scaled::from_pt_int(18)).max(Scaled::ZERO);
                Scaled::from_sp(((hsize - table_w).sp() / 2).max(min_x.sp()))
            }
        } else {
            self.carryover.left_margin_extra
        };

        self.push_vertical_glue(GlueSpec::fixed(Scaled::from_pt_f64(5.0)), true, span);

        if !has_section_marks {
            for mrow in &bd_m {
                self.emit_measured_table_row(
                    mrow,
                    col_aligns,
                    &col_widths,
                    max_cols,
                    pad_lr,
                    col_gap,
                    table_w,
                    table_x,
                    color,
                    true,
                    eqtb,
                    span,
                );
            }
            self.push_vertical_glue(GlueSpec::fixed(Scaled::from_pt_f64(5.0)), true, span);
            return;
        }

        // `longtable` sectioning (`\endfirsthead`, `\endhead`, `\endfoot`, `\endlastfoot`):
        // - `first_head` falls back to `head` when `\endfirsthead` was omitted;
        // - `head` repeats at the top of every continuation page when the body splits;
        // - `foot` appears before each page break, and `last_foot` (falling back to `foot`)
        //   appears at the end of the final page.
        let empty_rows: Vec<LocalTableRow> = Vec::new();
        let effective_first_head = fh_m
            .as_deref()
            .or(hd_m.as_deref())
            .unwrap_or(&empty_rows);
        let cont_head = hd_m.as_deref().unwrap_or(&empty_rows);
        let inter_foot = ft_m.as_deref().unwrap_or(&empty_rows);
        let final_foot = lf_m.as_deref().unwrap_or(inter_foot);

        let can_page_break = self.float_stack.is_empty()
            && self.subfig_stack.is_empty()
            && self.box_stack.is_empty()
            && !self.in_spanning_header;

        let bs_w = eqtb.skip(SkipReg::BASELINESKIP).width;
        let slice_vheight = |slice: &[LocalTableRow]| -> Scaled {
            slice
                .iter()
                .fold(Scaled::ZERO, |acc, r| acc + Self::measured_row_vheight(r, bs_w))
        };
        let fh_h = slice_vheight(effective_first_head);
        let if_h = slice_vheight(inter_foot);
        let lf_h = slice_vheight(final_foot);

        if can_page_break && self.carryover.has_boxes_on_page {
            let first_body_h = bd_m
                .first()
                .map_or(Scaled::ZERO, |r| Self::measured_row_vheight(r, bs_w));
            let need_foot = if bd_m.len() > 1 { if_h } else { lf_h };
            let avail = self.available_col_vsize(eqtb);
            if self.carryover.natural_height - self.carryover.total_shrink
                + fh_h
                + first_body_h
                + need_foot
                > avail
            {
                self.carryover.pending_vitems.push(VItem::Penalty(-10_000));
                self.try_ship_pages(eqtb, fonts, true);
            }
        }

        for hrow in effective_first_head {
            self.emit_measured_table_row(
                hrow,
                col_aligns,
                &col_widths,
                max_cols,
                pad_lr,
                col_gap,
                table_w,
                table_x,
                color,
                true,
                eqtb,
                span,
            );
            self.carryover.pending_vitems.push(VItem::Penalty(10_000));
        }

        let mut rows_on_cur_page = 0usize;
        for (b_idx, brow) in bd_m.iter().enumerate() {
            if can_page_break && rows_on_cur_page > 0 {
                let row_h = Self::measured_row_vheight(brow, bs_w);
                let foot_reserve = if b_idx + 1 < bd_m.len() { if_h } else { lf_h };
                let avail = self.available_col_vsize(eqtb);
                if self.carryover.natural_height - self.carryover.total_shrink + row_h + foot_reserve
                    > avail
                {
                    for frow in inter_foot {
                        self.carryover.pending_vitems.push(VItem::Penalty(10_000));
                        self.emit_measured_table_row(
                            frow,
                            col_aligns,
                            &col_widths,
                            max_cols,
                            pad_lr,
                            col_gap,
                            table_w,
                            table_x,
                            color,
                            false,
                            eqtb,
                            span,
                        );
                    }
                    self.carryover.pending_vitems.push(VItem::Penalty(-10_000));
                    self.try_ship_pages(eqtb, fonts, true);
                    for ch_row in cont_head {
                        self.emit_measured_table_row(
                            ch_row,
                            col_aligns,
                            &col_widths,
                            max_cols,
                            pad_lr,
                            col_gap,
                            table_w,
                            table_x,
                            color,
                            false,
                            eqtb,
                            span,
                        );
                        self.carryover.pending_vitems.push(VItem::Penalty(10_000));
                    }
                    rows_on_cur_page = 0;
                }
            }
            self.emit_measured_table_row(
                brow,
                col_aligns,
                &col_widths,
                max_cols,
                pad_lr,
                col_gap,
                table_w,
                table_x,
                color,
                true,
                eqtb,
                span,
            );
            rows_on_cur_page += 1;
        }

        for frow in final_foot {
            self.carryover.pending_vitems.push(VItem::Penalty(10_000));
            self.emit_measured_table_row(
                frow,
                col_aligns,
                &col_widths,
                max_cols,
                pad_lr,
                col_gap,
                table_w,
                table_x,
                color,
                false,
                eqtb,
                span,
            );
        }

        self.push_vertical_glue(GlueSpec::fixed(Scaled::from_pt_f64(5.0)), true, span);
    }

    fn measured_row_vheight(row: &LocalTableRow, baselineskip: Scaled) -> Scaled {
        match row {
            LocalTableRow::Measured(MeasuredTableRow::Rule(thick)) => {
                Scaled::from_pt_f64(2.2) + *thick + Scaled::from_pt_f64(2.5)
            }
            LocalTableRow::Measured(MeasuredTableRow::Cells { height, depth, .. }) => {
                (*height + *depth).max(baselineskip)
            }
            LocalTableRow::Caption { lines, .. } => {
                let lh = lines.iter().fold(Scaled::ZERO, |acc, l| {
                    acc + (l.height + l.depth).max(Scaled::from_pt_f64(10.0))
                });
                lh + Scaled::from_pt_f64(6.0)
            }
        }
    }

    fn apply_multicolumn_width_pass(
        mslice: &[LocalTableRow],
        max_cols: usize,
        default_gap: Scaled,
        col_widths: &mut [Scaled],
    ) {
        for mrow in mslice {
            if let LocalTableRow::Measured(MeasuredTableRow::Cells { cells, .. }) = mrow {
                let mut col_cursor = 0usize;
                for (cbox, _, span_n) in cells {
                    let span_n = (*span_n).max(1);
                    if span_n > 1 && col_cursor < max_cols {
                        let end_col = (col_cursor + span_n).min(max_cols);
                        let actual_span = end_col - col_cursor;
                        if actual_span > 0 {
                            let cur_sum: Scaled = col_widths[col_cursor..end_col]
                                .iter()
                                .copied()
                                .fold(Scaled::ZERO, |a, b| a + b);
                            let inner_gaps = Scaled::from_sp(
                                default_gap.sp() * (actual_span.saturating_sub(1) as i32),
                            );
                            let deficit = (cbox.width - cur_sum - inner_gaps).sp();
                            if deficit > 0 {
                                let each = Scaled::from_sp(
                                    (deficit + actual_span as i32 - 1) / (actual_span as i32),
                                );
                                for w in &mut col_widths[col_cursor..end_col] {
                                    *w += each;
                                }
                            }
                        }
                    }
                    col_cursor += span_n;
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn measure_table_row_slice(
        &self,
        raw_rows: &[&TableRow],
        base_size: Scaled,
        color: u32,
        col_widths: &mut [Scaled],
        eqtb: &Eqtb,
        fonts: &FontSystem,
        span: SourceSpan,
    ) -> Vec<LocalTableRow> {
        let max_cols = col_widths.len();
        let mut out = Vec::with_capacity(raw_rows.len());
        for row in raw_rows {
            match row {
                TableRow::Rule { thickness } => {
                    out.push(LocalTableRow::Measured(MeasuredTableRow::Rule(*thickness)));
                }
                TableRow::Cells(cells) => {
                    let mut mcells = Vec::with_capacity(cells.len());
                    let mut max_h = Scaled::from_pt_f64(8.0);
                    let mut max_d = Scaled::from_pt_f64(2.8);
                    let mut col_cursor = 0usize;
                    for cell in cells.iter() {
                        let span_n = cell.col_span.max(1);
                        let cbox = self.measure_table_cell(cell, base_size, color, fonts, span);
                        if span_n == 1 && col_cursor < max_cols {
                            col_widths[col_cursor] = col_widths[col_cursor].max(cbox.width);
                        }
                        max_h = max_h.max(cbox.height);
                        max_d = max_d.max(cbox.depth);
                        mcells.push((cbox, cell.align_override, span_n));
                        col_cursor += span_n;
                    }
                    out.push(LocalTableRow::Measured(MeasuredTableRow::Cells {
                        cells: mcells,
                        height: max_h,
                        depth: max_d,
                    }));
                }
                TableRow::Caption {
                    prefix,
                    content,
                    labels,
                } => {
                    let lines = self.measure_longtable_caption_lines(
                        prefix.as_deref(),
                        content,
                        color,
                        eqtb,
                        fonts,
                        span,
                    );
                    out.push(LocalTableRow::Caption {
                        lines,
                        labels: labels.clone(),
                    });
                }
                TableRow::SectionMark(_) => {}
            }
        }
        out
    }

    fn measure_longtable_caption_lines(
        &self,
        prefix: Option<&str>,
        content: &TableCell,
        color: u32,
        eqtb: &Eqtb,
        fonts: &FontSystem,
        span: SourceSpan,
    ) -> Vec<BrokenLine> {
        let hsize = eqtb.dimen(DimenReg::HSIZE).max(Scaled::from_pt_int(120));
        let cls_kind = eqtb.count(LAYOUT_CLASS_REG) & 0xFF;
        let lt_cap_w = eqtb.dimen(DimenReg::LATEX_LTCAPWIDTH);
        let wrap_w = if cls_kind == 4 || lt_cap_w <= Scaled::ZERO || lt_cap_w >= hsize {
            hsize
        } else {
            lt_cap_w
        };
        let class_pt = eqtb.count(CountReg::CLASS_PT);
        let (cap_pt, _) = latex_size_pt(class_pt, LatexSize::Footnote);
        let cap_sz = Scaled::from_pt_f64(cap_pt);
        let bold_fk = FontKey::styled(FontStyle::Bold, cap_sz);
        let rm_fk = FontKey::styled(FontStyle::Roman, cap_sz);

        let mut items: Vec<HItem> = Vec::new();
        if let Some(pre) = prefix {
            typeset_text_hitems(&mut items, pre, bold_fk, color, span, fonts, false, None);
            items.push(HItem::Glue {
                spec: fonts.space_glue(rm_fk),
                span,
            });
        }

        let push_wrapped_text = |items: &mut Vec<HItem>, txt: &str, fk: FontKey| {
            if txt.is_empty() {
                return;
            }
            let lead_sp = txt.starts_with(' ');
            let trail_sp = txt.ends_with(' ');
            let trimmed = txt.trim_matches(' ');
            if lead_sp
                && !items.is_empty()
                && !matches!(items.last(), Some(HItem::Glue { .. }))
            {
                items.push(HItem::Glue {
                    spec: fonts.space_glue(fk),
                    span,
                });
            }
            if !trimmed.is_empty() {
                typeset_text_hitems(items, trimmed, fk, color, span, fonts, true, None);
                if trail_sp {
                    items.push(HItem::Glue {
                        spec: fonts.space_glue(fk),
                        span,
                    });
                }
            }
        };

        for seg in &content.segments {
            match seg {
                TableCellSegment::Text { text, bold } => {
                    let fk = if *bold { bold_fk } else { rm_fk };
                    push_wrapped_text(&mut items, text, fk);
                }
                TableCellSegment::Math(formula) => {
                    let styled_text = if formula.list.len() == 1 {
                        match &formula.list[0] {
                            ferritex_vm::math_ast::MathItem::Noad(n)
                                if n.kind == ferritex_vm::math_ast::NoadKind::Ord
                                    && n.sup.is_empty()
                                    && n.sub.is_empty() =>
                            {
                                match &n.nucleus {
                                    ferritex_vm::math_ast::MathField::Text(mt)
                                        if !mt.scales_with_style =>
                                    {
                                        Some(mt.as_ref())
                                    }
                                    _ => None,
                                }
                            }
                            _ => None,
                        }
                    } else {
                        None
                    };
                    if let Some(mt) = styled_text {
                        let fk = FontKey::styled(mt.font.style, cap_sz);
                        push_wrapped_text(&mut items, &mt.text, fk);
                    } else {
                        items.push(HItem::Box(layout_formula(
                            formula, false, color, fonts, span,
                        )));
                    }
                }
                other => {
                    items.push(HItem::Box(self.measure_cell_segment(
                        other, cap_sz, color, fonts, span,
                    )));
                }
            }
        }
        while matches!(items.last(), Some(HItem::Glue { .. })) {
            items.pop();
        }
        if items.is_empty() {
            return Vec::new();
        }

        let params = ParagraphParams {
            hsize: wrap_w,
            first_line_indent: Scaled::ZERO,
            pretolerance: eqtb.count(CountReg::PRETOLERANCE),
            tolerance: eqtb.count(CountReg::TOLERANCE).max(1000),
            emergency_stretch: Scaled::from_pt_f64(24.0),
            ..ParagraphParams::default()
        };
        let mut lines = break_paragraph_with_eqtb(&items, &params, None, Some(fonts), Some(eqtb));
        let box_x = Scaled::from_sp(((hsize - wrap_w).sp().max(0)) / 2);
        if lines.len() == 1 && cls_kind != 4 {
            let ln = &mut lines[0];
            let used_w = ln
                .elements
                .iter()
                .filter_map(|el| match el {
                    LayoutElement::GlyphRun { x, width, .. }
                    | LayoutElement::Rule { x, width, .. }
                    | LayoutElement::Image { x, width, .. }
                    | LayoutElement::VectorGraphic { x, width, .. } => Some(*x + *width),
                    _ => None,
                })
                .max()
                .unwrap_or(Scaled::ZERO);
            let shift = Scaled::from_sp(((wrap_w - used_w).sp().max(0)) / 2);
            ln.left_offset = box_x + shift;
        } else {
            for ln in &mut lines {
                ln.left_offset += box_x;
            }
        }
        lines
    }

    #[allow(clippy::too_many_arguments)]
    fn emit_measured_table_row(
        &mut self,
        mrow: &LocalTableRow,
        col_aligns: &[ColAlign],
        col_widths: &[Scaled],
        max_cols: usize,
        pad_lr: Scaled,
        col_gap: Scaled,
        table_w: Scaled,
        table_x: Scaled,
        color: u32,
        emit_labels: bool,
        eqtb: &mut Eqtb,
        span: SourceSpan,
    ) {
        match mrow {
            LocalTableRow::Measured(MeasuredTableRow::Rule(thick)) => {
                self.push_vertical_glue(GlueSpec::fixed(Scaled::from_pt_f64(2.2)), false, span);
                self.carryover.pending_vitems.push(VItem::Rule {
                    width: table_w,
                    height: *thick,
                    left_offset: table_x,
                    color_rgba: color,
                    span,
                });
                self.carryover.natural_height += *thick;
                self.carryover.has_boxes_on_page = true;
                self.push_vertical_glue(GlueSpec::fixed(Scaled::from_pt_f64(2.5)), false, span);
            }
            LocalTableRow::Measured(MeasuredTableRow::Cells {
                cells,
                height,
                depth,
            }) => {
                let mut elems = Vec::new();
                let mut col_x = pad_lr;
                let mut c_idx = 0usize;
                for (cbox, align_ovr, span_n) in cells {
                    let span_n = (*span_n).max(1);
                    let end_col = (c_idx + span_n).min(max_cols);
                    let cw = if span_n == 1 {
                        col_widths.get(c_idx).copied().unwrap_or(cbox.width)
                    } else if c_idx < end_col {
                        let spanned_w: Scaled = col_widths[c_idx..end_col]
                            .iter()
                            .copied()
                            .fold(Scaled::ZERO, |a, b| a + b);
                        spanned_w
                            + Scaled::from_sp(
                                col_gap.sp() * ((end_col - c_idx).saturating_sub(1) as i32),
                            )
                    } else {
                        cbox.width
                    };
                    let align = align_ovr
                        .or_else(|| col_aligns.get(c_idx).copied())
                        .unwrap_or(ColAlign::Left);
                    let dx = match align {
                        ColAlign::Left => col_x,
                        ColAlign::Center => {
                            col_x + Scaled::from_sp(((cw - cbox.width).sp().max(0)) / 2)
                        }
                        ColAlign::Right => col_x + (cw - cbox.width).max(Scaled::ZERO),
                    };
                    blit_box(&mut elems, cbox, dx, Scaled::ZERO);
                    col_x += cw + col_gap;
                    c_idx += span_n;
                }
                let line = BrokenLine {
                    width: table_w,
                    height: *height,
                    depth: *depth,
                    left_offset: table_x,
                    elements: elems,
                    vadjusts: Vec::new(),
                    footnotes: Vec::new(),
                    span,
                };
                self.append_line_to_vlist(line, eqtb);
            }
            LocalTableRow::Caption { lines, labels } => {
                if emit_labels {
                    for lk in labels {
                        self.emit_destination(format!("label:{lk}"));
                    }
                }
                self.push_vertical_glue(GlueSpec::fixed(Scaled::from_pt_f64(2.0)), false, span);
                for (idx, ln) in lines.iter().enumerate() {
                    if idx > 0 {
                        self.carryover.pending_vitems.push(VItem::Penalty(10_000));
                    }
                    self.append_line_to_vlist(ln.clone(), eqtb);
                }
                self.push_vertical_glue(GlueSpec::fixed(Scaled::from_pt_f64(4.0)), false, span);
            }
        }
    }

    pub(in crate::engine) fn measure_table_cell(
        &self,
        cell: &TableCell,
        base_size: Scaled,
        color: u32,
        fonts: &FontSystem,
        span: SourceSpan,
    ) -> LayoutBox {
        let mut elements = Vec::new();
        let mut cur_x = Scaled::ZERO;
        let mut max_h = Scaled::ZERO;
        let mut max_d = Scaled::ZERO;

        for seg in &cell.segments {
            let seg_box = self.measure_cell_segment(seg, base_size, color, fonts, span);
            blit_box(&mut elements, &seg_box, cur_x, Scaled::ZERO);
            cur_x += seg_box.width;
            max_h = max_h.max(seg_box.height);
            max_d = max_d.max(seg_box.depth);
        }

        LayoutBox {
            width: cur_x,
            height: max_h,
            depth: max_d,
            elements,
            span,
        }
    }

    fn measure_cell_segment(
        &self,
        seg: &TableCellSegment,
        base_size: Scaled,
        color: u32,
        fonts: &FontSystem,
        span: SourceSpan,
    ) -> LayoutBox {
        match seg {
            TableCellSegment::Text { text, bold } => {
                let style = if *bold {
                    FontStyle::Bold
                } else {
                    FontStyle::Roman
                };
                let fk = FontKey::styled(style, base_size);
                self.text_box(text, fk, color, span, fonts)
            }
            TableCellSegment::Math(formula) => {
                let styled_text = if formula.list.len() == 1 {
                    match &formula.list[0] {
                        ferritex_vm::math_ast::MathItem::Noad(n)
                            if n.kind == ferritex_vm::math_ast::NoadKind::Ord
                                && n.sup.is_empty()
                                && n.sub.is_empty() =>
                        {
                            match &n.nucleus {
                                ferritex_vm::math_ast::MathField::Text(mt)
                                    if !mt.scales_with_style =>
                                {
                                    Some(mt.as_ref())
                                }
                                _ => None,
                            }
                        }
                        _ => None,
                    }
                } else {
                    None
                };
                if let Some(mt) = styled_text {
                    self.text_box(&mt.text, mt.font, color, span, fonts)
                } else {
                    let _ = base_size;
                    layout_formula(formula, false, color, fonts, span)
                }
            }
            TableCellSegment::Image {
                asset_path,
                width,
                height,
                page_num,
                angle_milli_deg,
                crop,
                span: img_span,
                ..
            } => LayoutBox {
                width: *width,
                height: *height,
                depth: Scaled::ZERO,
                elements: vec![LayoutElement::Image {
                    x: Scaled::ZERO,
                    top_y: -*height,
                    width: *width,
                    height: *height,
                    asset_path: asset_path.clone(),
                    page_num: *page_num,
                    angle_milli_deg: *angle_milli_deg,
                    crop: *crop,
                    span: *img_span,
                }],
                span: *img_span,
            },
            TableCellSegment::NestedTable(nested) => {
                self.measure_nested_table(nested, base_size, color, fonts, span)
            }
        }
    }

    fn measure_nested_table(
        &self,
        nested: &ferritex_vm::vm::NestedTableData,
        base_size: Scaled,
        color: u32,
        fonts: &FontSystem,
        span: SourceSpan,
    ) -> LayoutBox {
        let max_cols = nested
            .rows
            .iter()
            .map(|r| match r {
                TableRow::Cells(c) => c.iter().map(|cell| cell.col_span.max(1)).sum(),
                _ => 0,
            })
            .max()
            .unwrap_or(0);
        if max_cols == 0 {
            return LayoutBox::default();
        }
        let mut col_widths = vec![Scaled::ZERO; max_cols];
        let mut mrows: Vec<LocalTableRow> = Vec::with_capacity(nested.rows.len());
        for row in &nested.rows {
            match row {
                TableRow::Rule { thickness } => {
                    mrows.push(LocalTableRow::Measured(MeasuredTableRow::Rule(*thickness)));
                }
                TableRow::Cells(cells) => {
                    let mut mcells = Vec::with_capacity(cells.len());
                    let mut max_h = Scaled::from_pt_f64(8.4);
                    let mut max_d = Scaled::from_pt_f64(3.6);
                    let mut col_cursor = 0usize;
                    for cell in cells.iter() {
                        let span_n = cell.col_span.max(1);
                        let cbox = self.measure_table_cell(cell, base_size, color, fonts, span);
                        if span_n == 1 && col_cursor < max_cols {
                            col_widths[col_cursor] = col_widths[col_cursor].max(cbox.width);
                        }
                        max_h = max_h.max(cbox.height);
                        max_d = max_d.max(cbox.depth);
                        mcells.push((cbox, cell.align_override, span_n));
                        col_cursor += span_n;
                    }
                    mrows.push(LocalTableRow::Measured(MeasuredTableRow::Cells {
                        cells: mcells,
                        height: max_h,
                        depth: max_d,
                    }));
                }
                TableRow::Caption { .. } | TableRow::SectionMark(_) => {}
            }
        }
        let col_gap = Scaled::from_pt_f64(11.0);
        Self::apply_multicolumn_width_pass(&mrows, max_cols, col_gap, &mut col_widths);

        let pad_l = if nested.tight_left {
            Scaled::ZERO
        } else {
            Scaled::from_pt_f64(3.0)
        };
        let pad_r = if nested.tight_right {
            Scaled::ZERO
        } else {
            Scaled::from_pt_f64(3.0)
        };
        let sum_cols: Scaled = col_widths
            .iter()
            .copied()
            .fold(Scaled::ZERO, |a, b| a + b);
        let gaps_n = max_cols.saturating_sub(1) as i32;
        let table_w = sum_cols + Scaled::from_sp(col_gap.sp() * gaps_n) + pad_l + pad_r;

        let mut elements = Vec::new();
        let mut y_cursor = Scaled::ZERO;
        let mut first_row_baseline: Option<Scaled> = None;
        let mut last_row_baseline: Option<Scaled> = None;

        for mrow in &mrows {
            match mrow {
                LocalTableRow::Measured(MeasuredTableRow::Rule(thick)) => {
                    y_cursor += Scaled::from_pt_f64(1.5);
                    elements.push(LayoutElement::Rule {
                        x: Scaled::ZERO,
                        top_y: y_cursor,
                        width: table_w,
                        height: *thick,
                        color_rgba: color,
                        span,
                    });
                    y_cursor += *thick + Scaled::from_pt_f64(1.5);
                }
                LocalTableRow::Measured(MeasuredTableRow::Cells {
                    cells,
                    height,
                    depth,
                }) => {
                    let row_baseline = y_cursor + *height;
                    first_row_baseline.get_or_insert(row_baseline);
                    last_row_baseline = Some(row_baseline);
                    let mut col_x = pad_l;
                    let mut c_idx = 0usize;
                    for (cbox, align_ovr, span_n) in cells {
                        let span_n = (*span_n).max(1);
                        let end_col = (c_idx + span_n).min(max_cols);
                        let cw = if span_n == 1 {
                            col_widths.get(c_idx).copied().unwrap_or(cbox.width)
                        } else if c_idx < end_col {
                            let spanned_w: Scaled = col_widths[c_idx..end_col]
                                .iter()
                                .copied()
                                .fold(Scaled::ZERO, |a, b| a + b);
                            spanned_w
                                + Scaled::from_sp(
                                    col_gap.sp() * ((end_col - c_idx).saturating_sub(1) as i32),
                                )
                        } else {
                            cbox.width
                        };
                        let align = align_ovr
                            .or_else(|| nested.col_aligns.get(c_idx).copied())
                            .unwrap_or(ColAlign::Left);
                        let dx = match align {
                            ColAlign::Left => col_x,
                            ColAlign::Center => {
                                col_x + Scaled::from_sp(((cw - cbox.width).sp().max(0)) / 2)
                            }
                            ColAlign::Right => col_x + (cw - cbox.width).max(Scaled::ZERO),
                        };
                        blit_box(&mut elements, cbox, dx, row_baseline);
                        col_x += cw + col_gap;
                        c_idx += span_n;
                    }
                    y_cursor = row_baseline + *depth;
                }
                LocalTableRow::Caption { .. } => {}
            }
        }

        let total_v = y_cursor;
        let axis_h = Scaled::from_sp(((base_size.sp() as f64) * 0.25).round() as i32);
        let ref_y = match nested.valign {
            ferritex_vm::vm::TableVAlign::Top => first_row_baseline.unwrap_or(Scaled::ZERO),
            ferritex_vm::vm::TableVAlign::Bottom => last_row_baseline.unwrap_or(total_v),
            ferritex_vm::vm::TableVAlign::Center => {
                Scaled::from_sp(total_v.sp() / 2) + axis_h
            }
        };
        for el in &mut elements {
            shift_element_y(el, -ref_y);
        }
        let box_h = ref_y.max(Scaled::ZERO);
        let box_d = (total_v - ref_y).max(Scaled::ZERO);

        LayoutBox {
            width: table_w,
            height: box_h,
            depth: box_d,
            elements,
            span,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ferritex_vfs::MemoryVfs;

    fn find_glyph<'a>(page: &'a ShippedPage, needle: &str) -> Option<&'a LayoutElement> {
        page.elements.iter().find(|el| {
            matches!(
                el,
                LayoutElement::GlyphRun { text, .. } if text.contains(needle)
            )
        })
    }

    #[test]
    fn picture_env_reserves_exact_dimensions_and_positions_put_elements() {
        let vfs = MemoryVfs::new();
        let src = br#"\documentclass{article}
\begin{document}
\noindent\begin{picture}(100,20)\put(0,0){PIC}\put(40,10){UP}\end{picture}END

\noindent\begin{picture}(90,25)(-10,-5)
  \multiput(0,0)(30,0){3}{M}
  \put(5,10){\line(1,0){40}}
  \put(50,10){\vector(1,1){10}}
  \put(70,10){\circle{8}}
  \put(80,10){\oval(12,6)}
  \qbezier(0,0)(20,15)(40,0)
\end{picture}DONE
\end{document}
"#;
        let mut engine = IncrementalEngine::new(&vfs);
        let upd = engine.compile_cold(src, &vfs);
        assert!(upd.diagnostics.is_empty(), "diags: {:?}", upd.diagnostics);

        let page = &engine.pages()[0];
        let (pic_x, pic_y) = match find_glyph(page, "PIC").expect("PIC glyph") {
            LayoutElement::GlyphRun { x, baseline_y, .. } => (*x, *baseline_y),
            _ => unreachable!(),
        };
        let (up_x, up_y) = match find_glyph(page, "UP").expect("UP glyph") {
            LayoutElement::GlyphRun { x, baseline_y, .. } => (*x, *baseline_y),
            _ => unreachable!(),
        };
        let (end_x, end_y) = match find_glyph(page, "END").expect("END glyph") {
            LayoutElement::GlyphRun { x, baseline_y, .. } => (*x, *baseline_y),
            _ => unreachable!(),
        };
        // `END` lands exactly 100pt right of `PIC` on the same baseline; `UP` is (40pt, +10pt up).
        assert_eq!((end_x - pic_x).sp(), Scaled::from_pt_int(100).sp());
        assert_eq!(end_y, pic_y);
        assert_eq!((up_x - pic_x).sp(), Scaled::from_pt_int(40).sp());
        assert_eq!((pic_y - up_y).sp(), Scaled::from_pt_int(10).sp());

        // Vector primitives from \line, \vector, \circle, \oval, \qbezier are emitted.
        let vec_count = page
            .elements
            .iter()
            .filter(|el| matches!(el, LayoutElement::VectorGraphic { .. }))
            .count();
        assert_eq!(vec_count, 5);
    }

    #[test]
    fn siunitx_angstrom_preserves_trailing_space_and_exact_width() {
        let vfs = MemoryVfs::new();
        let src = br#"\documentclass{article}
\usepackage{siunitx}
\begin{document}
A \SI{3}{\angstrom} C.

More: \SI{12.5}{\micro\meter} D and \SI{100}{\celsius} E and \SIrange{1}{5}{\angstrom} and \numrange{10}{20} and \ang{12;30;45}.
\end{document}
"#;
        let mut engine = IncrementalEngine::new(&vfs);
        let upd = engine.compile_cold(src, &vfs);
        assert!(upd.diagnostics.is_empty(), "diags: {:?}", upd.diagnostics);

        let page = &engine.pages()[0];
        let mut ang_run = None;
        let mut c_run = None;
        for el in &page.elements {
            if let LayoutElement::GlyphRun {
                x, text, width, ..
            } = el
            {
                if text == "\u{00c5}" && ang_run.is_none() {
                    ang_run = Some((*x, *width));
                } else if text.starts_with('C') && ang_run.is_some() && c_run.is_none() {
                    c_run = Some(*x);
                }
            }
        }
        let (ang_x, ang_w) = ang_run.expect("Angstrom glyph run");
        let c_x = c_run.expect("trailing C glyph run");
        // `\AA` uses capital `A` glyph metrics (~6.80pt in MemoryVfs fallback, 7.50pt in cmr10)
        // rather than `?` (~4.72pt), preserving normal interword space (~3.33pt) before `C`.
        assert!(
            (6.7..=7.6).contains(&ang_w.to_pt_f64()),
            "unexpected angstrom width: {}pt",
            ang_w.to_pt_f64()
        );
        let space_gap_pt = (c_x - (ang_x + ang_w)).to_pt_f64();
        assert!(
            space_gap_pt > 2.5,
            "trailing space swallowed after \\SI{{3}}{{\\angstrom}}: gap={space_gap_pt}pt"
        );
    }

    #[test]
    fn mnras_bbl_href_percent_and_at_empty_compile_cleanly() {
        let vfs = MemoryVfs::new();
        vfs.insert_file(
            "paper.bbl",
            br#"\begin{thebibliography}{}
\makeatletter
\relax
\def\mn@doi#1{\def\@tempa{#1}\ifx\@tempa\@empty\relax\else [doi:#1]\fi}
\def\mn@eprint#1#2{\def\@tempa{#1}\ifx\@tempa\@empty [#2]\else [#1:#2]\fi}
\bibitem[\protect\citeauthoryear{{Motte}, {Bontemps}}{{Motte} et~al.}{2018}]{motte18}
{Motte} F.,  2018, \mn@doi{10.1051/0004}\href
  {http://adsabs.harvard.edu/abs/2007A%26A...462L..17A} {462, L17}, \mn@eprint{arXiv}{1706.00118}
\makeatother
\end{thebibliography}
"#
            .to_vec(),
        );
        let src = br#"\documentclass{article}
\usepackage{hyperref,natbib}
\begin{document}
See \citet[cf.][p.~4]{motte18}.
\bibliography{paper}
\end{document}
"#;
        let mut engine = IncrementalEngine::new(&vfs);
        let upd = engine.compile_cold(src, &vfs);
        assert!(upd.diagnostics.is_empty(), "diags: {:?}", upd.diagnostics);

        let page = &engine.pages()[0];
        let has_ads_link = page.elements.iter().any(|el| {
            matches!(
                el,
                LayoutElement::LinkAnnotation {
                    target: LinkTarget::ExternalUrl(u),
                    ..
                } if u == "http://adsabs.harvard.edu/abs/2007A%26A...462L..17A"
            )
        });
        assert!(has_ads_link, "expected uncorrupted ADS %26 URL annotation");
        let all_text: String = page
            .elements
            .iter()
            .filter_map(|el| match el {
                LayoutElement::GlyphRun { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join(" ");
        assert!(all_text.contains("[arXiv:1706.00118]"), "text: {all_text}");
        assert!(all_text.contains("cf. 2018, p. 4"), "text: {all_text}");
    }

    #[test]
    fn tabular_subfloat_subequations_quote_and_incremental_parity() {
        let vfs = MemoryVfs::new();
        let make_doc = |val: &str| {
            format!(
                r#"\documentclass{{article}}
\usepackage{{amsmath,array,booktabs,subfig,tikz}}
\numberwithin{{equation}}{{section}}
\newcolumntype{{B}}{{>{{\bfseries}}r}}
\tikzstyle{{mybox}}=[draw, rounded corners]
\begin{{document}}
\section{{Intro}}
\begin{{subequations}}
\begin{{align}}
a &= 1 \\[6pt]
b &= 2
\end{{align}}
\end{{subequations}}
\begin{{equation}}
c = 3
\end{{equation}}
\section{{Next}}
\begin{{equation}}
d = 4
\end{{equation}}

\begin{{quote}}
Quoted block text {val}.
\end{{quote}}

\begin{{tabular}}{{l@{{$\pm$}}rB}}
\toprule[1pt]
 & \multicolumn{{2}}{{c}}{{SpanHdr}} \\
\midrule
\textit{{Ital}}\quad\texttt{{code}} & 1 & 99 \\[6pt]
\addlinespace[4pt]
Row2 & 2 & 42 \\
\bottomrule
\end{{tabular}}

\begin{{figure}}[h]
\subfloat[SubOne]{{FIGA}}\quad\subfloat[SubTwo]{{FIGB}}
\caption{{Main}}
\end{{figure}}

\noindent\hspace*{{20pt}}AfterHspace \shortstack{{Top\\Bottom}}
\begin{{tikzpicture}}\node[mybox] at (0,0) {{N}};\end{{tikzpicture}}
\end{{document}}
"#
            )
        };

        let mut cold = IncrementalEngine::new(&vfs);
        let upd = cold.compile_cold(make_doc("v2").as_bytes(), &vfs);
        assert!(
            upd.diagnostics.is_empty(),
            "expected 0 errors/warnings/approximations, got: {:?}",
            upd.diagnostics
        );

        let mut inc = IncrementalEngine::new(&vfs);
        inc.compile_cold(make_doc("v1").as_bytes(), &vfs);
        let inc_upd = inc.compile_incremental(make_doc("v2").as_bytes(), &vfs);
        assert!(inc_upd.diagnostics.is_empty());
        assert_eq!(inc.pages().len(), cold.pages().len());
        for (p_inc, p_cold) in inc.pages().iter().zip(cold.pages().iter()) {
            assert_eq!(p_inc.content_hash, p_cold.content_hash);
        }

        let page = &cold.pages()[0];
        let all_text: String = page
            .elements
            .iter()
            .filter_map(|el| match el {
                LayoutElement::GlyphRun { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join(" ");
        assert!(all_text.contains("(1.1a)"), "text: {all_text}");
        assert!(all_text.contains("(1.1b)"), "text: {all_text}");
        assert!(all_text.contains("(1.2)"), "text: {all_text}");
        assert!(all_text.contains("(2.1)"), "text: {all_text}");

        // Verify `\subfloat` stacks `(a)` vertically below `FIGA`, and `\shortstack` stacks `Bottom` below `Top`.
        let figa_y = match find_glyph(page, "FIGA").expect("FIGA") {
            LayoutElement::GlyphRun { baseline_y, .. } => *baseline_y,
            _ => unreachable!(),
        };
        let suba_y = match find_glyph(page, "SubOne").expect("SubOne") {
            LayoutElement::GlyphRun { baseline_y, .. } => *baseline_y,
            _ => unreachable!(),
        };
        assert!(suba_y > figa_y, "expected SubOne below FIGA");

        let (top_x, top_w, top_y) = match find_glyph(page, "Top").expect("Top") {
            LayoutElement::GlyphRun {
                x,
                width,
                baseline_y,
                ..
            } => (*x, *width, *baseline_y),
            _ => unreachable!(),
        };
        let (bot_x, bot_w, bot_y) = match find_glyph(page, "Bottom").expect("Bottom") {
            LayoutElement::GlyphRun {
                x,
                width,
                baseline_y,
                ..
            } => (*x, *width, *baseline_y),
            _ => unreachable!(),
        };
        assert!(bot_y > top_y, "expected Bottom below Top in shortstack");
        let top_center = top_x.to_pt_f64() + top_w.to_pt_f64() * 0.5;
        let bot_center = bot_x.to_pt_f64() + bot_w.to_pt_f64() * 0.5;
        assert!(
            (top_center - bot_center).abs() < 0.2,
            "expected Top centered over Bottom: {top_center} vs {bot_center}"
        );
    }

    fn page_text(page: &ShippedPage) -> String {
        page.elements
            .iter()
            .filter_map(|el| match el {
                LayoutElement::GlyphRun { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join(" ")
    }

    #[test]
    fn longtable_caption_and_continuation_headers_preserve_columns_across_pages() {
        let vfs = MemoryVfs::new();
        let mut rows_tex = String::new();
        for idx in 1..=65 {
            rows_tex.push_str(&format!(
                "C{idx:04} & J100044.{idx:02}+0233 & {flux} & 0 & 150.1864 & 2.5573 \\\\\n",
                flux = 50 + idx
            ));
        }
        let doc = format!(
            r#"\documentclass{{article}}
\usepackage{{longtable}}
\begin{{document}}
See Table~\ref{{tab:cosmos}}.
\begin{{longtable}}{{llllll}}
\caption{{\label{{tab:cosmos}} List of the targeted radio sources in the survey with full six-column astrometry and flux density measurements that wraps cleanly above the table grid without widening Column 1.}}\\
\hline\hline
ID & SourceName & Flux & Flag & RA & Dec \\
(1) & (2) & (3) & (4) & (5) & (6) \\
\hline
\endfirsthead
\caption{{continued.}}\\
\hline\hline
ID & SourceName & Flux & Flag & RA & Dec \\
(1) & (2) & (3) & (4) & (5) & (6) \\
\hline
\endhead
\hline
\endfoot
\hline\hline
\endlastfoot
{rows_tex}\end{{longtable}}
\end{{document}}
"#
        );

        let mut engine = IncrementalEngine::new(&vfs);
        engine.compile_cold(doc.as_bytes(), &vfs);
        // Second pass resolves forward `\ref{tab:cosmos}` cleanly.
        let upd = engine.compile_cold(doc.as_bytes(), &vfs);
        assert!(upd.diagnostics.is_empty(), "diags: {:?}", upd.diagnostics);
        assert!(
            engine.pages().len() >= 2,
            "expected multi-page longtable, got {} pages",
            engine.pages().len()
        );

        let p1 = &engine.pages()[0];
        let p1_text = page_text(p1);
        assert!(p1_text.contains("Table 1"), "p1 text: {p1_text}");
        assert!(p1_text.contains("Table 1:"), "p1 text: {p1_text}");
        assert!(
            !p1_text.contains("continued."),
            "continuation header leaked onto page 1: {p1_text}"
        );
        assert!(p1_text.contains("C0001"), "p1 text: {p1_text}");
        assert!(p1_text.contains("2.5573"), "p1 missing col 6: {p1_text}");

        // Verify Column 6 (`Dec` / `2.5573`) sits well inside the page width (`< 560pt`),
        // proving the long `\caption{...}\\` did NOT inflate Column 1's width.
        let (col1_x, _) = match find_glyph(p1, "C0001").expect("C0001") {
            LayoutElement::GlyphRun { x, width, .. } => (*x, *width),
            _ => unreachable!(),
        };
        let (col6_x, col6_w) = match find_glyph(p1, "2.5573").expect("2.5573") {
            LayoutElement::GlyphRun { x, width, .. } => (*x, *width),
            _ => unreachable!(),
        };
        assert!(col6_x > col1_x, "expected col 6 right of col 1");
        assert!(
            (col6_x + col6_w).to_pt_f64() < 560.0,
            "col 6 pushed off page right edge: {}pt",
            (col6_x + col6_w).to_pt_f64()
        );

        // Continuation page repeats `Table 1: continued.` (NOT `Table 2:`) and all 6 columns!
        let p2 = &engine.pages()[1];
        let p2_text = page_text(p2);
        assert!(p2_text.contains("Table 1:"), "p2 text: {p2_text}");
        assert!(p2_text.contains("continued."), "p2 text: {p2_text}");
        assert!(
            !p2_text.contains("Table 2:"),
            "longtable double-stepped table counter: {p2_text}"
        );
        assert!(p2_text.contains("SourceName"), "p2 missing repeated header: {p2_text}");
        assert!(p2_text.contains("2.5573"), "p2 missing col 6: {p2_text}");

        let p_last = engine.pages().last().unwrap();
        let last_text = page_text(p_last);
        assert!(last_text.contains("C0065"), "last page text: {last_text}");
    }

    #[test]
    fn includegraphics_in_tabular_cells_renders_without_approximation() {
        let vfs = MemoryVfs::new();
        // Valid 2x2 RGB PNG (with CRC-checked IHDR, IDAT, and IEND chunks).
        let push_png_chunk = |out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]| {
            out.extend_from_slice(&(data.len() as u32).to_be_bytes());
            out.extend_from_slice(kind);
            out.extend_from_slice(data);
            let crc =
                ferritex_core::zlib::crc32_update(ferritex_core::zlib::crc32(kind), data);
            out.extend_from_slice(&crc.to_be_bytes());
        };
        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        let mut ihdr = Vec::new();
        ihdr.extend_from_slice(&2u32.to_be_bytes());
        ihdr.extend_from_slice(&2u32.to_be_bytes());
        ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
        push_png_chunk(&mut png, b"IHDR", &ihdr);
        let raw_scanlines = [0u8, 255, 0, 0, 0, 255, 0, 0, 0, 0, 255, 255, 255, 255];
        push_png_chunk(
            &mut png,
            b"IDAT",
            &ferritex_core::zlib::zlib_compress(&raw_scanlines),
        );
        push_png_chunk(&mut png, b"IEND", &[]);
        vfs.insert_file("plot_a.png", png.clone());
        vfs.insert_file("plot_b.png", png);

        let src = br#"\documentclass{article}
\usepackage{graphicx}
\begin{document}
\begin{tabular}{cc}
  \includegraphics[width=50pt,height=35pt]{plot_a.png} &
  \includegraphics[width=60pt,height=45pt]{plot_b.png} \\
  PanelA & PanelB \\
\end{tabular}
\end{document}
"#;
        let mut engine = IncrementalEngine::new(&vfs);
        let upd = engine.compile_cold(src, &vfs);
        assert!(
            upd.diagnostics.is_empty(),
            "expected 0 diagnostics (no image dropped), got: {:?}",
            upd.diagnostics
        );

        let page = &engine.pages()[0];
        let images: Vec<_> = page
            .elements
            .iter()
            .filter_map(|el| match el {
                LayoutElement::Image {
                    x,
                    top_y,
                    width,
                    height,
                    asset_path,
                    ..
                } => Some((*x, *top_y, *width, *height, asset_path.as_str())),
                _ => None,
            })
            .collect();
        assert_eq!(images.len(), 2, "expected 2 cell images, got: {images:?}");
        assert_eq!(images[0].2.sp(), Scaled::from_pt_int(50).sp());
        assert_eq!(images[0].3.sp(), Scaled::from_pt_int(35).sp());
        assert_eq!(images[1].2.sp(), Scaled::from_pt_int(60).sp());
        assert_eq!(images[1].3.sp(), Scaled::from_pt_int(45).sp());
        assert!(
            images[1].0 >= images[0].0 + images[0].2,
            "second column image overlapped first column: {images:?}"
        );

        let panel_a_y = match find_glyph(page, "PanelA").expect("PanelA") {
            LayoutElement::GlyphRun { baseline_y, .. } => *baseline_y,
            _ => unreachable!(),
        };
        // Row 1 image bottoms sit at `top_y + height` (same baseline); Row 2 text is strictly below!
        let img_bottom_y = images[1].1 + images[1].3;
        assert!(
            panel_a_y > img_bottom_y,
            "expected PanelA ({}pt) below tall image bottom ({}pt)",
            panel_a_y.to_pt_f64(),
            img_bottom_y.to_pt_f64()
        );
    }

    #[test]
    fn nested_tabular_valign_and_consecutive_tall_floats_preserve_all_tables() {
        let vfs = MemoryVfs::new();
        let src = br#"\documentclass{article}
\usepackage{array,booktabs}
\begin{document}
\begin{tabular}{ccc}
  BaseT & \begin{tabular}[t]{c}TopA\\TopB\end{tabular} &
  \begin{tabular}[b]{c}BotA\\BotB\end{tabular} \\
  BaseC & \begin{tabular}[c]{c}MidA\\MidB\end{tabular} & EndC \\
\end{tabular}
\end{document}
"#;
        let mut engine = IncrementalEngine::new(&vfs);
        let upd = engine.compile_cold(src, &vfs);
        assert!(
            upd.diagnostics.is_empty(),
            "expected 0 diagnostics for nested tabular, got: {:?}",
            upd.diagnostics
        );

        let page = &engine.pages()[0];
        let glyph_y = |needle: &str| -> Scaled {
            match find_glyph(page, needle).unwrap_or_else(|| panic!("missing {needle}")) {
                LayoutElement::GlyphRun { baseline_y, .. } => *baseline_y,
                _ => unreachable!(),
            }
        };
        let base_t = glyph_y("BaseT");
        let top_a = glyph_y("TopA");
        let top_b = glyph_y("TopB");
        let bot_a = glyph_y("BotA");
        let bot_b = glyph_y("BotB");
        let base_c = glyph_y("BaseC");
        let mid_a = glyph_y("MidA");
        let mid_b = glyph_y("MidB");

        // `[t]` aligns first row `TopA` with outer baseline `BaseT`; `[b]` aligns last row `BotB` with `BaseT`!
        assert!(
            (top_a - base_t).to_pt_f64().abs() < 0.2,
            "[t] TopA ({}) != BaseT ({})",
            top_a.to_pt_f64(),
            base_t.to_pt_f64()
        );
        assert!(top_b > top_a, "expected TopB below TopA");
        assert!(
            (bot_b - base_t).to_pt_f64().abs() < 0.2,
            "[b] BotB ({}) != BaseT ({})",
            bot_b.to_pt_f64(),
            base_t.to_pt_f64()
        );
        assert!(bot_a < bot_b, "expected BotA above BotB");
        // `[c]` centers the 2-row subtable straddling `BaseC` (`MidA < BaseC < MidB`).
        assert!(
            mid_a < base_c && mid_b > base_c,
            "[c] expected MidA ({}) < BaseC ({}) < MidB ({})",
            mid_a.to_pt_f64(),
            base_c.to_pt_f64(),
            mid_b.to_pt_f64()
        );

        // Regression test: 3 consecutive tall `[!htp]` table floats break onto separate pages
        // instead of fusing into a single unbreakable vertical slab overflowing page 1!
        let mut tall_rows = String::new();
        for r in 1..=26 {
            tall_rows.push_str(&format!("R{r:02} & 12.34 & 56.78 \\\\\n"));
        }
        let float_doc = format!(
            r#"\documentclass{{article}}
\begin{{document}}
Intro paragraph.
\begin{{table}}[!htp]\centering\begin{{tabular}}{{ccc}}{tall_rows}\end{{tabular}}\caption{{FirstTallTable}}\end{{table}}
\begin{{table}}[!htp]\centering\begin{{tabular}}{{ccc}}{tall_rows}\end{{tabular}}\caption{{SecondTallTable}}\end{{table}}
\begin{{table}}[!htp]\centering\begin{{tabular}}{{ccc}}{tall_rows}\end{{tabular}}\caption{{ThirdTallTable}}\end{{table}}
\end{{document}}
"#
        );
        let mut f_engine = IncrementalEngine::new(&vfs);
        let f_upd = f_engine.compile_cold(float_doc.as_bytes(), &vfs);
        assert!(f_upd.diagnostics.is_empty(), "diags: {:?}", f_upd.diagnostics);
        assert!(
            f_engine.pages().len() >= 3,
            "expected >= 3 pages for 3 full-height tables, got {}",
            f_engine.pages().len()
        );
        let all_pages_text: String = f_engine
            .pages()
            .iter()
            .map(page_text)
            .collect::<Vec<_>>()
            .join("\n");
        for cap in ["FirstTallTable", "SecondTallTable", "ThirdTallTable"] {
            let p_idx = f_engine
                .pages()
                .iter()
                .position(|p| page_text(p).contains(cap))
                .unwrap_or_else(|| panic!("missing {cap} in {all_pages_text}"));
            let y = match find_glyph(&f_engine.pages()[p_idx], cap).unwrap() {
                LayoutElement::GlyphRun { baseline_y, .. } => *baseline_y,
                _ => unreachable!(),
            };
            assert!(
                y < f_engine.pages()[p_idx].page_height,
                "{cap} overflowed bottom of page {}: y={}pt >= page_h={}pt",
                p_idx + 1,
                y.to_pt_f64(),
                f_engine.pages()[p_idx].page_height.to_pt_f64()
            );
        }
    }
}
