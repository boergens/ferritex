//! Alignments (`tabular`, `array`, `\halign`): measuring cells and setting rows.

use super::*;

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
        let max_cols = rows
            .iter()
            .map(|r| match r {
                TableRow::Cells(c) => c.iter().map(|cell| cell.col_span.max(1)).sum(),
                TableRow::Rule { .. } => 0,
            })
            .max()
            .unwrap_or(0);
        if max_cols == 0 {
            return;
        }

        let hsize = eqtb.dimen(DimenReg::HSIZE);
        let base_size = if hsize < Scaled::from_pt_int(270) && max_cols >= 4 {
            Scaled::from_sp(((eqtb.font().size_sp.sp() as f64) * 0.88).round() as i32)
        } else {
            eqtb.font().size_sp
        };
        let color = eqtb.color_rgba();
        let mut col_widths = vec![Scaled::ZERO; max_cols];
        let mut measured_rows: Vec<MeasuredTableRow> = Vec::with_capacity(rows.len());

        for row in rows {
            match row {
                TableRow::Rule { thickness } => {
                    measured_rows.push(MeasuredTableRow::Rule(*thickness));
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
                    measured_rows.push(MeasuredTableRow::Cells {
                        cells: mcells,
                        height: max_h,
                        depth: max_d,
                    });
                }
            }
        }

        let default_gap = Scaled::from_pt_f64(11.0);
        // Second pass: ensure any multi-column cell (`span_n > 1`) fits across its spanned columns.
        for mrow in &measured_rows {
            if let MeasuredTableRow::Cells { cells, .. } = mrow {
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
                            let inner_gaps = Scaled::from_sp(default_gap.sp() * (actual_span.saturating_sub(1) as i32));
                            let deficit = (cbox.width - cur_sum - inner_gaps).sp();
                            if deficit > 0 {
                                let each = Scaled::from_sp((deficit + actual_span as i32 - 1) / (actual_span as i32));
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
        let hsize = eqtb.dimen(DimenReg::HSIZE);
        let sum_cols: Scaled = col_widths
            .iter()
            .copied()
            .fold(Scaled::ZERO, |a, b| a + b);
        let pad_lr = Scaled::from_pt_f64(3.0);
        let gaps_n = max_cols.saturating_sub(1) as i32;
        let col_gap = if gaps_n > 0 && sum_cols + pad_lr + pad_lr + Scaled::from_sp(default_gap.sp() * gaps_n) > hsize {
            Scaled::from_sp(((hsize - sum_cols - pad_lr - pad_lr).sp() / gaps_n).max(Scaled::from_pt_f64(4.5).sp()))
        } else {
            default_gap
        };
        let table_w = sum_cols
            + Scaled::from_sp(col_gap.sp() * gaps_n)
            + pad_lr
            + pad_lr;

        let table_x = if centered || self.carryover.centering {
            Scaled::from_sp(((hsize - table_w).sp().max(0)) / 2)
        } else {
            self.carryover.left_margin_extra
        };

        self.push_vertical_glue(GlueSpec::fixed(Scaled::from_pt_f64(5.0)), true, span);

        for mrow in measured_rows {
            match mrow {
                MeasuredTableRow::Rule(thick) => {
                    self.push_vertical_glue(GlueSpec::fixed(Scaled::from_pt_f64(2.2)), false, span);
                    self.carryover.pending_vitems.push(VItem::Rule {
                        width: table_w,
                        height: thick,
                        left_offset: table_x,
                        color_rgba: color,
                        span,
                    });
                    self.carryover.natural_height += thick;
                    self.carryover.has_boxes_on_page = true;
                    self.push_vertical_glue(GlueSpec::fixed(Scaled::from_pt_f64(2.5)), false, span);
                }
                MeasuredTableRow::Cells {
                    cells,
                    height,
                    depth,
                } => {
                    let mut elems = Vec::new();
                    let mut col_x = pad_lr;
                    let mut c_idx = 0usize;
                    for (cbox, align_ovr, span_n) in cells {
                        let span_n = span_n.max(1);
                        let end_col = (c_idx + span_n).min(max_cols);
                        let cw = if span_n == 1 {
                            col_widths.get(c_idx).copied().unwrap_or(cbox.width)
                        } else if c_idx < end_col {
                            let spanned_w: Scaled = col_widths[c_idx..end_col]
                                .iter()
                                .copied()
                                .fold(Scaled::ZERO, |a, b| a + b);
                            spanned_w + Scaled::from_sp(col_gap.sp() * ((end_col - c_idx).saturating_sub(1) as i32))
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
                        blit_box(&mut elems, &cbox, dx, Scaled::ZERO);
                        col_x += cw + col_gap;
                        c_idx += span_n;
                    }
                    let line = BrokenLine {
                        width: table_w,
                        height,
                        depth,
                        left_offset: table_x,
                        elements: elems,
                        vadjusts: Vec::new(),
                        footnotes: Vec::new(),
                        span,
                    };
                    self.append_line_to_vlist(line, eqtb);
                }
            }
        }

        self.push_vertical_glue(GlueSpec::fixed(Scaled::from_pt_f64(5.0)), true, span);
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
            let seg_box = match seg {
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
                    let _ = base_size;
                    layout_formula(formula, false, color, fonts, span)
                }
            };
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
}
