//! Alignments (`tabular`, `tabularx`, `tabular*`, `longtable`, `array`, `\halign`):
//! column & boundary geometry, paragraph wrapping (`p`/`m`/`b`/`X`), partial rules
//! (`\cline`/`\cmidrule`), vertical rules (`|`/`||`), `@{}` padding, `\multirow`, and `\diagbox`.

use super::*;
use ferritex_core::{ArrowKind, DashStyle};

struct MeasuredDiagBox {
    backslash: bool,
    left: LayoutBox,
    right: LayoutBox,
}

struct MeasuredCellEntry {
    cbox: LayoutBox,
    align_override: Option<ColAlign>,
    col_span: usize,
    meta: TableCellMeta,
    dy: Scaled,
    diag: Option<MeasuredDiagBox>,
}

enum MeasuredTableRow {
    Rule {
        thickness: Scaled,
        above_sep: Scaled,
        below_sep: Scaled,
        is_hline: bool,
    },
    PartialRules {
        rules: Vec<PartialRule>,
        above_sep: Scaled,
        below_sep: Scaled,
    },
    Cells {
        cells: Vec<MeasuredCellEntry>,
        height: Scaled,
        depth: Scaled,
    },
}

enum LocalTableRow {
    Measured(MeasuredTableRow),
    Caption {
        lines: Vec<BrokenLine>,
        labels: Vec<String>,
    },
}

struct MeasuredBoundary {
    left_pad: Scaled,
    right_pad: Scaled,
    vrules_before: u8,
    vrules_after: u8,
    sep_box: Option<LayoutBox>,
    extra_stretch: Scaled,
    extracolsep_stretch: bool,
}

impl MeasuredBoundary {
    #[inline]
    fn vrules_span(n: u8, arrayrulewidth: Scaled, doublerulesep: Scaled) -> Scaled {
        if n == 0 {
            Scaled::ZERO
        } else {
            Scaled::from_sp(
                arrayrulewidth.sp() * (n as i32) + doublerulesep.sp() * ((n as i32) - 1),
            )
        }
    }

    #[inline]
    fn total_width(&self, arrayrulewidth: Scaled, doublerulesep: Scaled) -> Scaled {
        let sep_w = self.sep_box.as_ref().map_or(Scaled::ZERO, |b| b.width);
        self.left_pad
            + Self::vrules_span(self.vrules_before, arrayrulewidth, doublerulesep)
            + sep_w
            + Self::vrules_span(self.vrules_after, arrayrulewidth, doublerulesep)
            + self.right_pad
            + self.extra_stretch
    }
}

struct TableGridPlan {
    cols: Vec<ColSpec>,
    col_widths: Vec<Scaled>,
    col_x: Vec<Scaled>,
    boundaries: Vec<MeasuredBoundary>,
    boundary_x: Vec<Scaled>,
    table_w: Scaled,
    arrayrulewidth: Scaled,
    doublerulesep: Scaled,
}

impl TableGridPlan {
    fn recompute_positions(&mut self) {
        let n = self.col_widths.len();
        self.col_x.clear();
        self.col_x.reserve(n);
        self.boundary_x.clear();
        self.boundary_x.reserve(n + 1);
        let mut cursor = Scaled::ZERO;
        for j in 0..n {
            self.boundary_x.push(cursor);
            cursor += self.boundaries[j].total_width(self.arrayrulewidth, self.doublerulesep);
            self.col_x.push(cursor);
            cursor += self.col_widths[j];
        }
        self.boundary_x.push(cursor);
        cursor += self.boundaries[n].total_width(self.arrayrulewidth, self.doublerulesep);
        self.table_w = cursor;
    }

    fn spanned_cell_width(&self, c_start: usize, c_end: usize) -> Scaled {
        let n = self.col_widths.len();
        if n == 0 || c_start >= n || c_start >= c_end {
            return Scaled::ZERO;
        }
        let last = (c_end - 1).min(n - 1);
        (self.col_x[last] + self.col_widths[last]) - self.col_x[c_start]
    }
}

fn extract_cell_meta(cell: &TableCell) -> TableCellMeta {
    for seg in &cell.segments {
        if let TableCellSegment::CellMeta(m) = seg {
            return **m;
        }
    }
    TableCellMeta::default()
}

impl StomachBuilder {
    fn arstrut_dims(base_size: Scaled, eqtb: &Eqtb, arraystretch_permille: i32) -> (Scaled, Scaled) {
        let raw_bs = if base_size == eqtb.font().size_sp {
            eqtb.skip(SkipReg::BASELINESKIP)
                .width
                .max(Scaled::from_sp(((base_size.sp() as f64) * 1.2).round() as i32))
        } else {
            Scaled::from_sp(((base_size.sp() as f64) * 1.2).round() as i32)
        };
        let stretched_sp =
            ((raw_bs.sp() as i64) * (arraystretch_permille.max(250) as i64) + 500) / 1000;
        let h_sp = (stretched_sp * 17 + 12) / 24; // 8.5pt / 12.0pt (`size10.clo` `\strutbox`)
        let d_sp = (stretched_sp - h_sp).max(0);
        (Scaled::from_sp(h_sp as i32), Scaled::from_sp(d_sp as i32))
    }

    fn build_boundaries(
        &self,
        spec: &TableSpec,
        max_cols: usize,
        tabcolsep: Scaled,
        base_size: Scaled,
        color: u32,
        fonts: &FontSystem,
        span: SourceSpan,
    ) -> Vec<MeasuredBoundary> {
        let mut out = Vec::with_capacity(max_cols + 1);
        for k in 0..=max_cols {
            let b = spec.boundaries.get(k).cloned().unwrap_or_default();
            if spec.is_halign {
                out.push(MeasuredBoundary {
                    left_pad: if k == 0 || k == max_cols {
                        Scaled::from_pt_f64(1.0)
                    } else {
                        Scaled::from_pt_f64(2.0)
                    },
                    right_pad: if k == 0 || k == max_cols {
                        Scaled::from_pt_f64(1.0)
                    } else {
                        Scaled::from_pt_f64(2.0)
                    },
                    vrules_before: b.vrules_before,
                    vrules_after: b.vrules_after,
                    sep_box: None,
                    extra_stretch: Scaled::ZERO,
                    extracolsep_stretch: false,
                });
                continue;
            }
            let left_pad = if k == 0 || b.suppress_left_pad {
                Scaled::ZERO
            } else {
                tabcolsep
            };
            let right_pad = if k == max_cols || b.suppress_right_pad {
                Scaled::ZERO
            } else {
                tabcolsep
            };
            let sep_box = b
                .sep_cell
                .as_ref()
                .map(|sc| self.measure_table_cell(sc, base_size, color, fonts, span));
            out.push(MeasuredBoundary {
                left_pad,
                right_pad,
                vrules_before: b.vrules_before,
                vrules_after: b.vrules_after,
                sep_box,
                extra_stretch: Scaled::ZERO,
                extracolsep_stretch: b.extracolsep_stretch,
            });
        }
        out
    }

    #[allow(clippy::too_many_arguments)]
    fn measure_full_table_sections<'r>(
        &self,
        spec: &TableSpec,
        col_aligns: &[ColAlign],
        max_cols: usize,
        first_head_raw: Option<&[&'r TableRow]>,
        head_raw: Option<&[&'r TableRow]>,
        foot_raw: Option<&[&'r TableRow]>,
        last_foot_raw: Option<&[&'r TableRow]>,
        body_raw: &[&'r TableRow],
        base_size: Scaled,
        tabcolsep: Scaled,
        arrayrulewidth: Scaled,
        doublerulesep: Scaled,
        color: u32,
        eqtb: &Eqtb,
        fonts: &FontSystem,
        hyphen: &HyphenationDict,
        span: SourceSpan,
    ) -> (
        TableGridPlan,
        Option<Vec<LocalTableRow>>,
        Option<Vec<LocalTableRow>>,
        Option<Vec<LocalTableRow>>,
        Option<Vec<LocalTableRow>>,
        Vec<LocalTableRow>,
    ) {
        let mut cols = Vec::with_capacity(max_cols);
        for j in 0..max_cols {
            let cs = spec.cols.get(j).copied().unwrap_or_else(|| ColSpec {
                align: col_aligns.get(j).copied().unwrap_or(ColAlign::Left),
                kind: ColKind::Auto,
            });
            cols.push(cs);
        }
        let boundaries =
            self.build_boundaries(spec, max_cols, tabcolsep, base_size, color, fonts, span);
        let (strut_h, strut_d) = Self::arstrut_dims(base_size, eqtb, spec.arraystretch_permille);

        // Step 1: initialize column widths (`Paragraph` columns start at exact `w`; `Auto` & `StretchX` start at 0).
        let mut col_widths = vec![Scaled::ZERO; max_cols];
        let mut has_stretch_x = false;
        for (j, cs) in cols.iter().enumerate() {
            match cs.kind {
                ColKind::Paragraph { width, .. } => {
                    col_widths[j] = width;
                }
                ColKind::StretchX { .. } => {
                    has_stretch_x = true;
                }
                ColKind::Auto => {}
            }
        }

        // If `StretchX` (`X` / `L` / `C` / `R` / `J`) columns exist, run a natural-width pass on
        // fixed (`Auto`) columns (and unweighted `tabulary` natural widths) to solve `X` column widths!
        if has_stretch_x {
            let mut nat_x = vec![Scaled::ZERO; max_cols];
            for raw_slice in [
                first_head_raw,
                head_raw,
                foot_raw,
                last_foot_raw,
                Some(body_raw),
            ]
            .into_iter()
            .flatten()
            {
                for row in raw_slice {
                    if let TableRow::Cells(cells) = row {
                        let mut c_cur = 0usize;
                        for cell in cells {
                            let sp_n = cell.col_span.max(1);
                            if sp_n == 1 && c_cur < max_cols {
                                match cols[c_cur].kind {
                                    ColKind::Auto => {
                                        let cb = self.measure_table_cell(
                                            cell, base_size, color, fonts, span,
                                        );
                                        col_widths[c_cur] = col_widths[c_cur].max(cb.width);
                                    }
                                    ColKind::StretchX {
                                        proportional_natural: true,
                                        ..
                                    } => {
                                        let cb = self.measure_table_cell(
                                            cell, base_size, color, fonts, span,
                                        );
                                        nat_x[c_cur] = nat_x[c_cur].max(cb.width);
                                    }
                                    _ => {}
                                }
                            }
                            c_cur += sp_n;
                        }
                    }
                }
            }

            let target_w = match spec.target_width {
                Some(TableTargetWidth::TabularX(tw) | TableTargetWidth::TabularStar(tw))
                    if tw > Scaled::ZERO =>
                {
                    tw
                }
                _ => eqtb.dimen(DimenReg::HSIZE).max(Scaled::from_pt_int(180)),
            };
            let boundaries_total: Scaled = boundaries
                .iter()
                .fold(Scaled::ZERO, |acc, b| acc + b.total_width(arrayrulewidth, doublerulesep));
            let fixed_sum: Scaled = cols
                .iter()
                .enumerate()
                .fold(Scaled::ZERO, |acc, (j, cs)| {
                    if matches!(cs.kind, ColKind::StretchX { .. }) {
                        acc
                    } else {
                        acc + col_widths[j]
                    }
                });
            let rem = target_w - boundaries_total - fixed_sum;
            let x_indices: Vec<usize> = cols
                .iter()
                .enumerate()
                .filter_map(|(j, cs)| {
                    if matches!(cs.kind, ColKind::StretchX { .. }) {
                        Some(j)
                    } else {
                        None
                    }
                })
                .collect();
            let min_x = Scaled::from_pt_int(24);
            let all_prop_nat = x_indices.iter().all(|&j| {
                matches!(
                    cols[j].kind,
                    ColKind::StretchX {
                        proportional_natural: true,
                        ..
                    }
                )
            });
            let sum_nat_x: i64 = x_indices.iter().map(|&j| nat_x[j].sp().max(1) as i64).sum();
            if all_prop_nat && sum_nat_x > 0 && rem.sp() as i64 >= sum_nat_x {
                // `tabulary`: when natural widths already fit within `target_w`, keep natural widths!
                for &j in &x_indices {
                    col_widths[j] = nat_x[j].max(min_x);
                }
            } else if rem.sp() <= min_x.sp() * (x_indices.len() as i32) {
                for &j in &x_indices {
                    col_widths[j] = min_x;
                }
            } else {
                let total_weight: i64 = if all_prop_nat && sum_nat_x > 0 {
                    sum_nat_x
                } else {
                    x_indices
                        .iter()
                        .map(|&j| match cols[j].kind {
                            ColKind::StretchX {
                                weight_permille, ..
                            } => weight_permille.max(1) as i64,
                            _ => 1000,
                        })
                        .sum()
                };
                let mut assigned = Scaled::ZERO;
                for (k_pos, &j) in x_indices.iter().enumerate() {
                    if k_pos + 1 == x_indices.len() {
                        col_widths[j] = (rem - assigned).max(min_x);
                    } else {
                        let w_num = if all_prop_nat && sum_nat_x > 0 {
                            nat_x[j].sp().max(1) as i64
                        } else {
                            match cols[j].kind {
                                ColKind::StretchX {
                                    weight_permille, ..
                                } => weight_permille.max(1) as i64,
                                _ => 1000,
                            }
                        };
                        let share = Scaled::from_sp(((rem.sp() as i64) * w_num / total_weight) as i32)
                            .max(min_x);
                        col_widths[j] = share;
                        assigned += share;
                    }
                }
            }
        }

        // Step 2: measure every section cleanly using resolved `p`/`m`/`b`/`X` widths!
        let mut fh_m = first_head_raw.map(|s| {
            self.measure_table_row_slice(
                s,
                &cols,
                &mut col_widths,
                strut_h,
                strut_d,
                base_size,
                color,
                eqtb,
                fonts,
                hyphen,
                span,
            )
        });
        let mut hd_m = head_raw.map(|s| {
            self.measure_table_row_slice(
                s,
                &cols,
                &mut col_widths,
                strut_h,
                strut_d,
                base_size,
                color,
                eqtb,
                fonts,
                hyphen,
                span,
            )
        });
        let mut ft_m = foot_raw.map(|s| {
            self.measure_table_row_slice(
                s,
                &cols,
                &mut col_widths,
                strut_h,
                strut_d,
                base_size,
                color,
                eqtb,
                fonts,
                hyphen,
                span,
            )
        });
        let mut lf_m = last_foot_raw.map(|s| {
            self.measure_table_row_slice(
                s,
                &cols,
                &mut col_widths,
                strut_h,
                strut_d,
                base_size,
                color,
                eqtb,
                fonts,
                hyphen,
                span,
            )
        });
        let mut bd_m = self.measure_table_row_slice(
            body_raw,
            &cols,
            &mut col_widths,
            strut_h,
            strut_d,
            base_size,
            color,
            eqtb,
            fonts,
            hyphen,
            span,
        );

        let mut plan = TableGridPlan {
            cols,
            col_widths,
            col_x: Vec::new(),
            boundaries,
            boundary_x: Vec::new(),
            table_w: Scaled::ZERO,
            arrayrulewidth,
            doublerulesep,
        };
        plan.recompute_positions();

        // Step 3: ensure `\multicolumn{k}` cells fit across spanned columns.
        for mslice in [
            fh_m.as_deref(),
            hd_m.as_deref(),
            ft_m.as_deref(),
            lf_m.as_deref(),
            Some(bd_m.as_slice()),
        ]
        .into_iter()
        .flatten()
        {
            Self::apply_multicolumn_width_pass(mslice, &mut plan);
        }

        // Step 4: `tabular*` target width (`\begin{tabular*}{<tw>}` with `@{\extracolsep{\fill}}`).
        if let Some(TableTargetWidth::TabularStar(tw)) = spec.target_width {
            if tw > plan.table_w && max_cols >= 2 {
                let extra_total = tw - plan.table_w;
                let first_extra = (1..max_cols)
                    .find(|&k| plan.boundaries[k].extracolsep_stretch)
                    .unwrap_or(1);
                let stretch_slots = max_cols - first_extra;
                if stretch_slots > 0 {
                    let mut acc = Scaled::ZERO;
                    for k in first_extra..max_cols {
                        let add = if k + 1 == max_cols {
                            extra_total - acc
                        } else {
                            Scaled::from_sp(extra_total.sp() / (stretch_slots as i32))
                        };
                        plan.boundaries[k].extra_stretch += add;
                        acc += add;
                    }
                    plan.recompute_positions();
                }
            }
        }

        // Step 5: resolve `\multirow` vertical spans across consecutive `Cells` rows!
        for mslice in [
            fh_m.as_deref_mut(),
            hd_m.as_deref_mut(),
            ft_m.as_deref_mut(),
            lf_m.as_deref_mut(),
            Some(bd_m.as_mut_slice()),
        ]
        .into_iter()
        .flatten()
        {
            Self::resolve_multirow_vertical_spans(mslice);
        }

        (plan, fh_m, hd_m, ft_m, lf_m, bd_m)
    }

    #[allow(clippy::too_many_arguments)]
    pub(in crate::engine) fn layout_alignment_table_as_box(
        &self,
        spec: &TableSpec,
        col_aligns: &[ColAlign],
        rows: &[TableRow],
        eqtb: &Eqtb,
        fonts: &FontSystem,
        hyphen: &HyphenationDict,
        span: SourceSpan,
    ) -> LayoutBox {
        if rows.is_empty() {
            return LayoutBox::default();
        }
        let max_cols = Self::compute_max_cols(spec, col_aligns, rows);
        if max_cols == 0 {
            return LayoutBox::default();
        }
        let body_raw: Vec<&TableRow> = rows
            .iter()
            .filter(|r| !matches!(r, TableRow::SectionMark(_)))
            .collect();
        let base_size = eqtb.font().size_sp;
        let tabcolsep = eqtb.dimen(DimenReg::LATEX_TABCOLSEP);
        let arrayrulewidth = eqtb
            .dimen(DimenReg::LATEX_ARRAYRULEWIDTH)
            .max(Scaled::from_pt_f64(0.2));
        let doublerulesep = eqtb.dimen(DimenReg::LATEX_DOUBLERULESEP);
        let color = eqtb.color_rgba();

        let (plan, _, _, _, _, bd_m) = self.measure_full_table_sections(
            spec,
            col_aligns,
            max_cols,
            None,
            None,
            None,
            None,
            &body_raw,
            base_size,
            tabcolsep,
            arrayrulewidth,
            doublerulesep,
            color,
            eqtb,
            fonts,
            hyphen,
            span,
        );
        Self::pack_measured_rows_into_box(&plan, &bd_m, spec.valign, base_size, color, span)
    }

    fn pack_measured_rows_into_box(
        plan: &TableGridPlan,
        mrows: &[LocalTableRow],
        valign: TableVAlign,
        base_size: Scaled,
        color: u32,
        span: SourceSpan,
    ) -> LayoutBox {
        let mut elements = Vec::new();
        let mut y_cursor = Scaled::ZERO;
        let mut first_row_baseline: Option<Scaled> = None;
        let mut last_row_baseline: Option<Scaled> = None;
        let mut prev_was_hline = false;

        for mrow in mrows {
            match mrow {
                LocalTableRow::Measured(MeasuredTableRow::Rule {
                    thickness,
                    above_sep,
                    below_sep,
                    is_hline,
                }) => {
                    if *is_hline && prev_was_hline {
                        y_cursor += plan.doublerulesep;
                    }
                    y_cursor += *above_sep;
                    if *thickness > Scaled::ZERO {
                        elements.push(LayoutElement::Rule {
                            x: Scaled::ZERO,
                            top_y: y_cursor,
                            width: plan.table_w,
                            height: *thickness,
                            color_rgba: color,
                            span,
                        });
                    }
                    y_cursor += *thickness + *below_sep;
                    prev_was_hline = *is_hline && *thickness > Scaled::ZERO;
                }
                LocalTableRow::Measured(MeasuredTableRow::PartialRules {
                    rules,
                    above_sep,
                    below_sep,
                }) => {
                    prev_was_hline = false;
                    let is_zero_space_cline =
                        *above_sep == Scaled::ZERO && *below_sep == Scaled::ZERO;
                    y_cursor += *above_sep;
                    let max_t = rules
                        .iter()
                        .map(|r| r.thickness)
                        .max()
                        .unwrap_or(Scaled::ZERO);
                    for pr in rules {
                        if let Some((rx, rw)) = Self::partial_rule_x_span(plan, pr, is_zero_space_cline)
                        {
                            let top_y = if is_zero_space_cline {
                                (y_cursor - pr.thickness).max(Scaled::ZERO)
                            } else {
                                y_cursor
                            };
                            elements.push(LayoutElement::Rule {
                                x: rx,
                                top_y,
                                width: rw,
                                height: pr.thickness,
                                color_rgba: color,
                                span,
                            });
                        }
                    }
                    if !is_zero_space_cline {
                        y_cursor += max_t + *below_sep;
                    }
                }
                LocalTableRow::Measured(MeasuredTableRow::Cells {
                    cells,
                    height,
                    depth,
                }) => {
                    prev_was_hline = false;
                    let row_baseline = y_cursor + *height;
                    first_row_baseline.get_or_insert(row_baseline);
                    last_row_baseline = Some(row_baseline);
                    let mut row_elems = Vec::new();
                    Self::render_cells_row_elements(
                        &mut row_elems,
                        plan,
                        cells,
                        *height,
                        *depth,
                        color,
                        span,
                    );
                    blit_line_elements(&mut elements, row_elems, Scaled::ZERO, row_baseline);
                    y_cursor = row_baseline + *depth;
                }
                LocalTableRow::Caption { lines, .. } => {
                    prev_was_hline = false;
                    y_cursor += Scaled::from_pt_f64(2.0);
                    for ln in lines {
                        let rb = y_cursor + ln.height;
                        blit_line_elements(&mut elements, ln.elements.clone(), ln.left_offset, rb);
                        y_cursor = rb + ln.depth;
                    }
                    y_cursor += Scaled::from_pt_f64(4.0);
                }
            }
        }

        let total_v = y_cursor;
        let axis_h = Scaled::from_sp(((base_size.sp() as f64) * 0.25).round() as i32);
        let ref_y = match valign {
            TableVAlign::Top => first_row_baseline.unwrap_or(Scaled::ZERO),
            TableVAlign::Bottom => last_row_baseline.unwrap_or(total_v),
            TableVAlign::Center => Scaled::from_sp(total_v.sp() / 2) + axis_h,
        };
        for el in &mut elements {
            shift_element_y(el, -ref_y);
        }
        let box_h = ref_y.max(Scaled::ZERO);
        let box_d = (total_v - ref_y).max(Scaled::ZERO);

        LayoutBox {
            width: plan.table_w,
            height: box_h,
            depth: box_d,
            elements,
            span,
        }
    }

    fn compute_max_cols(spec: &TableSpec, col_aligns: &[ColAlign], rows: &[TableRow]) -> usize {
        let row_max = rows
            .iter()
            .map(|r| match r {
                TableRow::Cells(c) => c.iter().map(|cell| cell.col_span.max(1)).sum(),
                TableRow::PartialRules { rules, .. } => {
                    rules.iter().map(|pr| pr.end_col + 1).max().unwrap_or(0)
                }
                _ => 0,
            })
            .max()
            .unwrap_or(0);
        let declared = spec.cols.len().max(col_aligns.len());
        let max_cols = if spec.target_width.is_some() || row_max == 0 {
            row_max.max(declared)
        } else {
            row_max
        };
        if max_cols == 0
            && rows.iter().any(|r| {
                matches!(
                    r,
                    TableRow::Caption { .. }
                        | TableRow::Rule { .. }
                        | TableRow::BooktabsRule { .. }
                )
            })
        {
            1
        } else {
            max_cols
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(in crate::engine) fn layout_alignment_table(
        &mut self,
        spec: &TableSpec,
        col_aligns: &[ColAlign],
        rows: &[TableRow],
        centered: bool,
        eqtb: &mut Eqtb,
        fonts: &FontSystem,
        hyphen: &HyphenationDict,
        span: SourceSpan,
    ) {
        if rows.is_empty() {
            return;
        }
        let max_cols = Self::compute_max_cols(spec, col_aligns, rows);
        if max_cols == 0 {
            return;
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
        let initial_base_size = eqtb.font().size_sp;
        let tabcolsep = eqtb.dimen(DimenReg::LATEX_TABCOLSEP);
        let arrayrulewidth = eqtb
            .dimen(DimenReg::LATEX_ARRAYRULEWIDTH)
            .max(Scaled::from_pt_f64(0.2));
        let doublerulesep = eqtb.dimen(DimenReg::LATEX_DOUBLERULESEP);
        let color = eqtb.color_rgba();

        let (mut plan, mut fh_m, mut hd_m, mut ft_m, mut lf_m, mut bd_m) =
            self.measure_full_table_sections(
                spec,
                col_aligns,
                max_cols,
                first_head_raw.as_deref(),
                head_raw.as_deref(),
                foot_raw.as_deref(),
                last_foot_raw.as_deref(),
                &body_raw,
                initial_base_size,
                tabcolsep,
                arrayrulewidth,
                doublerulesep,
                color,
                eqtb,
                fonts,
                hyphen,
                span,
            );

        // Overflow guard: in single-column mode of a two-column layout (`hsize < page_w / 2`),
        // prevent unscaled single-column tables (e.g. IEEEtran tables before `\footnotesize`) from
        // spilling across the column gutter; in 1-col / `table*` mode, only guard at printable page width.
        let page_w = eqtb.dimen(DimenReg::PDF_PAGE_WIDTH);
        let hoffset = eqtb.dimen(DimenReg::HOFFSET);
        let in_narrow_twocol = !self.in_spanning_header
            && page_w > Scaled::from_pt_int(200)
            && hsize < Scaled::from_sp((page_w.sp() as i64 * 46 / 100) as i32);
        let max_printable_w = if in_narrow_twocol {
            hsize
        } else if page_w > Scaled::from_pt_int(100) {
            (page_w - Scaled::from_pt_int(28)).max(hsize)
        } else {
            hsize
        };
        if spec.target_width.is_none() && plan.table_w > max_printable_w && plan.table_w > Scaled::ZERO {
            let scale =
                ((max_printable_w.sp() as f64) / (plan.table_w.sp() as f64)).clamp(0.55, 0.96);
            let scaled_sz =
                Scaled::from_sp(((initial_base_size.sp() as f64) * scale).round() as i32);
            let scaled_tsep = Scaled::from_sp(((tabcolsep.sp() as f64) * scale).round() as i32)
                .max(Scaled::from_pt_f64(2.5));
            (plan, fh_m, hd_m, ft_m, lf_m, bd_m) = self.measure_full_table_sections(
                spec,
                col_aligns,
                max_cols,
                first_head_raw.as_deref(),
                head_raw.as_deref(),
                foot_raw.as_deref(),
                last_foot_raw.as_deref(),
                &body_raw,
                scaled_sz,
                scaled_tsep,
                arrayrulewidth,
                doublerulesep,
                color,
                eqtb,
                fonts,
                hyphen,
                span,
            );
        }

        let is_centered = centered || self.carryover.centering;
        let table_x = if is_centered {
            if plan.table_w <= hsize {
                Scaled::from_sp((hsize - plan.table_w).sp() / 2)
            } else {
                let min_x = -(hoffset - Scaled::from_pt_int(18)).max(Scaled::ZERO);
                Scaled::from_sp(((hsize - plan.table_w).sp() / 2).max(min_x.sp()))
            }
        } else {
            let indent = if self.carryover.suppress_next_indent
                || !self.float_stack.is_empty()
                || !self.subfig_stack.is_empty()
                || spec.is_halign
            {
                Scaled::ZERO
            } else {
                eqtb.dimen(DimenReg::PARINDENT)
            };
            self.carryover.suppress_next_indent = false;
            self.carryover.left_margin_extra + indent
        };

        let in_float = !self.float_stack.is_empty();
        let has_h_rules = bd_m.iter().any(|r| {
            matches!(
                r,
                LocalTableRow::Measured(
                    MeasuredTableRow::Rule { .. } | MeasuredTableRow::PartialRules { .. }
                )
            )
        });
        let outer_glue = if has_section_marks {
            Scaled::from_pt_f64(5.0)
        } else if in_float {
            Scaled::from_pt_f64(3.0)
        } else if has_h_rules {
            Scaled::from_pt_f64(1.0)
        } else {
            Scaled::ZERO
        };
        if outer_glue > Scaled::ZERO {
            self.push_vertical_glue(GlueSpec::fixed(outer_glue), true, span);
        }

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

        if !has_section_marks {
            let total_body_h = slice_vheight(&bd_m);
            let avail = self.available_col_vsize(eqtb);
            // Allow tall standalone (non-float) tables (`> 65%` of column height) to break cleanly
            // across page boundaries at safe row boundaries, while keeping compact standalone tables intact!
            let allow_row_breaks = can_page_break
                && total_body_h > Scaled::from_sp(((avail.sp() as f64) * 0.65).round() as i32);
            let row_lock_flags = Self::compute_multirow_lock_flags(&bd_m);
            let mut prev_was_hline = false;
            let n_rows = bd_m.len();
            for (idx, mrow) in bd_m.iter().enumerate() {
                let prev_is_header_rule = idx > 0
                    && matches!(
                        bd_m[idx - 1],
                        LocalTableRow::Measured(
                            MeasuredTableRow::Rule { .. } | MeasuredTableRow::PartialRules { .. }
                        )
                    );
                let is_trailing_rule = idx + 1 == n_rows
                    && matches!(
                        mrow,
                        LocalTableRow::Measured(
                            MeasuredTableRow::Rule { .. } | MeasuredTableRow::PartialRules { .. }
                        )
                    );
                if allow_row_breaks && idx > 0 {
                    let locked = row_lock_flags.get(idx - 1).copied().unwrap_or(false)
                        || prev_is_header_rule
                        || is_trailing_rule
                        || idx == 1;
                    if locked {
                        self.carryover.pending_vitems.push(VItem::Penalty(10_000));
                    } else if matches!(
                        mrow,
                        LocalTableRow::Measured(
                            MeasuredTableRow::Cells { .. } | MeasuredTableRow::Rule { .. }
                        )
                    ) {
                        self.carryover.pending_vitems.push(VItem::Penalty(0));
                    }
                }
                self.emit_measured_table_row(
                    mrow,
                    &plan,
                    table_x,
                    color,
                    true,
                    &mut prev_was_hline,
                    eqtb,
                    span,
                );
            }
            if outer_glue > Scaled::ZERO {
                self.push_vertical_glue(GlueSpec::fixed(outer_glue), true, span);
            }
            return;
        }

        // `longtable` sectioning (`\endfirsthead`, `\endhead`, `\endfoot`, `\endlastfoot`)
        let empty_rows: Vec<LocalTableRow> = Vec::new();
        let effective_first_head = fh_m
            .as_deref()
            .or(hd_m.as_deref())
            .unwrap_or(&empty_rows);
        let cont_head = hd_m.as_deref().unwrap_or(&empty_rows);
        let inter_foot = ft_m.as_deref().unwrap_or(&empty_rows);
        let final_foot = lf_m.as_deref().unwrap_or(inter_foot);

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

        let mut prev_was_hline = false;
        for hrow in effective_first_head {
            self.emit_measured_table_row(
                hrow,
                &plan,
                table_x,
                color,
                true,
                &mut prev_was_hline,
                eqtb,
                span,
            );
            self.carryover.pending_vitems.push(VItem::Penalty(10_000));
        }

        let row_lock_flags = Self::compute_multirow_lock_flags(&bd_m);
        let mut rows_on_cur_page = 0usize;
        for (b_idx, brow) in bd_m.iter().enumerate() {
            let locked_from_prev = b_idx > 0
                && row_lock_flags
                    .get(b_idx - 1)
                    .copied()
                    .unwrap_or(false);
            if can_page_break && rows_on_cur_page > 0 && !locked_from_prev {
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
                            &plan,
                            table_x,
                            color,
                            false,
                            &mut prev_was_hline,
                            eqtb,
                            span,
                        );
                    }
                    self.carryover.pending_vitems.push(VItem::Penalty(-10_000));
                    self.try_ship_pages(eqtb, fonts, true);
                    prev_was_hline = false;
                    for ch_row in cont_head {
                        self.emit_measured_table_row(
                            ch_row,
                            &plan,
                            table_x,
                            color,
                            false,
                            &mut prev_was_hline,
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
                &plan,
                table_x,
                color,
                true,
                &mut prev_was_hline,
                eqtb,
                span,
            );
            rows_on_cur_page += 1;
        }

        for frow in final_foot {
            self.carryover.pending_vitems.push(VItem::Penalty(10_000));
            self.emit_measured_table_row(
                frow,
                &plan,
                table_x,
                color,
                false,
                &mut prev_was_hline,
                eqtb,
                span,
            );
        }

        self.push_vertical_glue(GlueSpec::fixed(Scaled::from_pt_f64(5.0)), true, span);
    }

    fn measured_row_vheight(row: &LocalTableRow, _baselineskip: Scaled) -> Scaled {
        match row {
            LocalTableRow::Measured(MeasuredTableRow::Rule {
                thickness,
                above_sep,
                below_sep,
                ..
            }) => *above_sep + *thickness + *below_sep,
            LocalTableRow::Measured(MeasuredTableRow::PartialRules {
                rules,
                above_sep,
                below_sep,
            }) => {
                if *above_sep == Scaled::ZERO && *below_sep == Scaled::ZERO {
                    Scaled::ZERO
                } else {
                    let max_t = rules
                        .iter()
                        .map(|r| r.thickness)
                        .max()
                        .unwrap_or(Scaled::ZERO);
                    *above_sep + max_t + *below_sep
                }
            }
            LocalTableRow::Measured(MeasuredTableRow::Cells { height, depth, .. }) => {
                *height + *depth
            }
            LocalTableRow::Caption { lines, .. } => {
                let lh = lines.iter().fold(Scaled::ZERO, |acc, l| {
                    acc + (l.height + l.depth).max(Scaled::from_pt_f64(10.0))
                });
                lh + Scaled::from_pt_f64(6.0)
            }
        }
    }

    /// Returns `locked_after[row_idx] = true` whenever breaking immediately after `mrows[row_idx]`
    /// would slice through an active `\multirow` span.
    fn compute_multirow_lock_flags(mrows: &[LocalTableRow]) -> Vec<bool> {
        let mut locked = vec![false; mrows.len()];
        let cell_row_indices: Vec<usize> = mrows
            .iter()
            .enumerate()
            .filter_map(|(idx, r)| {
                if matches!(r, LocalTableRow::Measured(MeasuredTableRow::Cells { .. })) {
                    Some(idx)
                } else {
                    None
                }
            })
            .collect();
        for (cr_pos, &row_idx) in cell_row_indices.iter().enumerate() {
            if let LocalTableRow::Measured(MeasuredTableRow::Cells { cells, .. }) = &mrows[row_idx]
            {
                for entry in cells {
                    if let Some(mr) = entry.meta.multirow {
                        let span_r = mr.nrows.unsigned_abs() as usize;
                        if span_r > 1 {
                            let (first_cr, last_cr) = if mr.nrows > 0 {
                                (cr_pos, (cr_pos + span_r - 1).min(cell_row_indices.len() - 1))
                            } else {
                                (cr_pos.saturating_sub(span_r - 1), cr_pos)
                            };
                            let start_i = cell_row_indices[first_cr];
                            let end_i = cell_row_indices[last_cr];
                            for flag in &mut locked[start_i..end_i] {
                                *flag = true;
                            }
                        }
                    }
                }
            }
        }
        locked
    }

    fn resolve_multirow_vertical_spans(mrows: &mut [LocalTableRow]) {
        let cell_row_indices: Vec<usize> = mrows
            .iter()
            .enumerate()
            .filter_map(|(idx, r)| {
                if matches!(r, LocalTableRow::Measured(MeasuredTableRow::Cells { .. })) {
                    Some(idx)
                } else {
                    None
                }
            })
            .collect();
        if cell_row_indices.is_empty() {
            return;
        }

        // Collect all multirow requests `(cr_pos, cell_idx_in_row, mr, box_h, box_d)`
        let mut requests = Vec::new();
        for (cr_pos, &row_idx) in cell_row_indices.iter().enumerate() {
            if let LocalTableRow::Measured(MeasuredTableRow::Cells { cells, .. }) = &mrows[row_idx]
            {
                for (c_pos, entry) in cells.iter().enumerate() {
                    if let Some(mr) = entry.meta.multirow {
                        if mr.nrows.unsigned_abs() >= 2 {
                            requests.push((
                                cr_pos,
                                c_pos,
                                mr,
                                entry.cbox.height,
                                entry.cbox.depth,
                            ));
                        }
                    }
                }
            }
        }

        for (cr_pos, c_pos, mr, box_h, box_d) in requests {
            let span_r = mr.nrows.unsigned_abs() as usize;
            let (first_cr, last_cr) = if mr.nrows > 0 {
                (cr_pos, (cr_pos + span_r - 1).min(cell_row_indices.len() - 1))
            } else {
                (cr_pos.saturating_sub(span_r - 1), cr_pos)
            };
            let start_i = cell_row_indices[first_cr];
            let end_i = cell_row_indices[last_cr];

            let mut total_span_v = Scaled::ZERO;
            for item in &mrows[start_i..=end_i] {
                total_span_v += Self::measured_row_vheight(item, Scaled::ZERO);
            }
            let box_v = box_h + box_d;
            if box_v > total_span_v {
                let excess = box_v - total_span_v;
                if let LocalTableRow::Measured(MeasuredTableRow::Cells { depth, .. }) =
                    &mut mrows[end_i]
                {
                    *depth += excess;
                    total_span_v += excess;
                }
            }

            let cur_row_idx = cell_row_indices[cr_pos];
            let (cur_h, cur_d) = match &mrows[cur_row_idx] {
                LocalTableRow::Measured(MeasuredTableRow::Cells { height, depth, .. }) => {
                    (*height, *depth)
                }
                _ => (Scaled::ZERO, Scaled::ZERO),
            };
            let last_d = match &mrows[end_i] {
                LocalTableRow::Measured(MeasuredTableRow::Cells { depth, .. }) => *depth,
                _ => Scaled::ZERO,
            };

            let dy = if mr.nrows > 0 {
                match mr.vpos {
                    TableVAlign::Top => -mr.vmove,
                    TableVAlign::Bottom => -cur_h + total_span_v - last_d - box_d - mr.vmove,
                    TableVAlign::Center => {
                        Scaled::from_sp((total_span_v - box_v).sp() / 2) + box_h
                            - cur_h
                            - mr.vmove
                    }
                }
            } else {
                match mr.vpos {
                    TableVAlign::Top => cur_d - total_span_v + box_h - mr.vmove,
                    TableVAlign::Bottom => -mr.vmove,
                    TableVAlign::Center => {
                        cur_d - Scaled::from_sp((total_span_v + box_v).sp() / 2) + box_h
                            - mr.vmove
                    }
                }
            };

            if let LocalTableRow::Measured(MeasuredTableRow::Cells { cells, .. }) =
                &mut mrows[cur_row_idx]
            {
                cells[c_pos].dy = dy;
            }
        }
    }

    fn apply_multicolumn_width_pass(mslice: &[LocalTableRow], plan: &mut TableGridPlan) {
        let max_cols = plan.col_widths.len();
        let mut changed = false;
        for mrow in mslice {
            if let LocalTableRow::Measured(MeasuredTableRow::Cells { cells, .. }) = mrow {
                let mut col_cursor = 0usize;
                for entry in cells {
                    let span_n = entry.col_span.max(1);
                    if span_n > 1 && col_cursor < max_cols {
                        let end_col = (col_cursor + span_n).min(max_cols);
                        let actual_span = end_col - col_cursor;
                        if actual_span > 0 {
                            let cur_spanned = plan.spanned_cell_width(col_cursor, end_col);
                            let deficit = (entry.cbox.width - cur_spanned).sp();
                            if deficit > 0 {
                                // Prefer widening `Auto` or `StretchX` columns before fixed `p{w}` columns.
                                let flex_cols: Vec<usize> = (col_cursor..end_col)
                                    .filter(|&j| {
                                        !matches!(plan.cols[j].kind, ColKind::Paragraph { .. })
                                    })
                                    .collect();
                                let targets: Vec<usize> = if flex_cols.is_empty() {
                                    (col_cursor..end_col).collect()
                                } else {
                                    flex_cols
                                };
                                let each = Scaled::from_sp(
                                    (deficit + targets.len() as i32 - 1) / (targets.len() as i32),
                                );
                                for &j in &targets {
                                    plan.col_widths[j] += each;
                                }
                                plan.recompute_positions();
                                changed = true;
                            }
                        }
                    }
                    col_cursor += span_n;
                }
            }
        }
        if changed {
            plan.recompute_positions();
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn measure_table_row_slice(
        &self,
        raw_rows: &[&TableRow],
        cols: &[ColSpec],
        col_widths: &mut [Scaled],
        strut_h: Scaled,
        strut_d: Scaled,
        base_size: Scaled,
        color: u32,
        eqtb: &Eqtb,
        fonts: &FontSystem,
        hyphen: &HyphenationDict,
        span: SourceSpan,
    ) -> Vec<LocalTableRow> {
        let max_cols = col_widths.len();
        let mut out = Vec::with_capacity(raw_rows.len());
        for row in raw_rows {
            match row {
                TableRow::Rule { thickness } => {
                    out.push(LocalTableRow::Measured(MeasuredTableRow::Rule {
                        thickness: *thickness,
                        above_sep: Scaled::ZERO,
                        below_sep: Scaled::ZERO,
                        is_hline: true,
                    }));
                }
                TableRow::BooktabsRule {
                    thickness,
                    above_sep,
                    below_sep,
                } => {
                    out.push(LocalTableRow::Measured(MeasuredTableRow::Rule {
                        thickness: *thickness,
                        above_sep: *above_sep,
                        below_sep: *below_sep,
                        is_hline: false,
                    }));
                }
                TableRow::PartialRules {
                    rules,
                    above_sep,
                    below_sep,
                    ..
                } => {
                    out.push(LocalTableRow::Measured(MeasuredTableRow::PartialRules {
                        rules: rules.clone(),
                        above_sep: *above_sep,
                        below_sep: *below_sep,
                    }));
                }
                TableRow::Cells(cells) => {
                    let mut mcells = Vec::with_capacity(cells.len());
                    let mut max_h = strut_h;
                    let mut max_d = strut_d;
                    let mut col_cursor = 0usize;
                    for cell in cells.iter() {
                        let span_n = cell.col_span.max(1);
                        let meta = extract_cell_meta(cell);
                        let (cbox, diag_opt) = self.measure_rich_table_cell(
                            cell,
                            &meta,
                            col_cursor,
                            span_n,
                            cols,
                            col_widths,
                            strut_h,
                            strut_d,
                            base_size,
                            color,
                            eqtb,
                            fonts,
                            hyphen,
                            span,
                        );
                        if span_n == 1
                            && col_cursor < max_cols
                            && matches!(cols[col_cursor].kind, ColKind::Auto)
                        {
                            col_widths[col_cursor] = col_widths[col_cursor].max(cbox.width);
                        }
                        let is_spanning_multirow =
                            meta.multirow.is_some_and(|mr| mr.nrows.unsigned_abs() >= 2);
                        if !is_spanning_multirow {
                            max_h = max_h.max(cbox.height);
                            max_d = max_d.max(cbox.depth);
                        }
                        mcells.push(MeasuredCellEntry {
                            cbox,
                            align_override: cell.align_override,
                            col_span: span_n,
                            meta,
                            dy: Scaled::ZERO,
                            diag: diag_opt,
                        });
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

    #[allow(clippy::too_many_arguments)]
    fn measure_rich_table_cell(
        &self,
        cell: &TableCell,
        meta: &TableCellMeta,
        col_cursor: usize,
        span_n: usize,
        cols: &[ColSpec],
        col_widths: &[Scaled],
        strut_h: Scaled,
        strut_d: Scaled,
        base_size: Scaled,
        color: u32,
        eqtb: &Eqtb,
        fonts: &FontSystem,
        hyphen: &HyphenationDict,
        span: SourceSpan,
    ) -> (LayoutBox, Option<MeasuredDiagBox>) {
        // Check if cell is a `\backslashbox` / `\diagbox` / `\slashbox` cell
        for seg in &cell.segments {
            if let TableCellSegment::DiagBox {
                backslash,
                opt_width,
                left,
                right,
            } = seg
            {
                let lbox = self.measure_table_cell(left, base_size, color, fonts, span);
                let rbox = self.measure_table_cell(right, base_size, color, fonts, span);
                let nat_w = (lbox.width + rbox.width + Scaled::from_pt_f64(8.0))
                    .max(opt_width.unwrap_or(Scaled::ZERO));
                let total_v = (lbox.height
                    + lbox.depth
                    + rbox.height
                    + rbox.depth
                    + Scaled::from_pt_f64(5.0))
                .max(strut_h + strut_d + Scaled::from_pt_f64(10.0));
                let axis_h = Scaled::from_sp(((base_size.sp() as f64) * 0.25).round() as i32);
                let h = (Scaled::from_sp(total_v.sp() / 2) + axis_h).max(strut_h);
                let d = (total_v - h).max(strut_d);
                return (
                    LayoutBox {
                        width: nat_w,
                        height: h,
                        depth: d,
                        elements: Vec::new(),
                        span,
                    },
                    Some(MeasuredDiagBox {
                        backslash: *backslash,
                        left: lbox,
                        right: rbox,
                    }),
                );
            }
        }

        // Check if `\multirow` specifies an explicit wrap width (`\multirow{2}{2cm}{...}` or `{=}`)
        if let Some(mr) = meta.multirow {
            match mr.width {
                MultiRowWidth::Fixed(w) => {
                    let al = cell
                        .align_override
                        .or_else(|| cols.get(col_cursor).map(|c| c.align))
                        .unwrap_or(ColAlign::Left);
                    return (
                        self.measure_wrapped_table_cell(
                            cell,
                            w,
                            TableVAlign::Top,
                            al,
                            true,
                            strut_h,
                            strut_d,
                            base_size,
                            color,
                            eqtb,
                            fonts,
                            hyphen,
                            span,
                        ),
                        None,
                    );
                }
                MultiRowWidth::ColSpec if col_cursor < col_widths.len() && col_widths[col_cursor] > Scaled::ZERO => {
                    let w = col_widths[col_cursor];
                    let al = cell
                        .align_override
                        .or_else(|| cols.get(col_cursor).map(|c| c.align))
                        .unwrap_or(ColAlign::Left);
                    return (
                        self.measure_wrapped_table_cell(
                            cell,
                            w,
                            TableVAlign::Top,
                            al,
                            true,
                            strut_h,
                            strut_d,
                            base_size,
                            color,
                            eqtb,
                            fonts,
                            hyphen,
                            span,
                        ),
                        None,
                    );
                }
                _ => {}
            }
        }

        // Check if `\multicolumn{k}{p{w}}{...}` specifies a paragraph column override
        if let Some((w, va, just)) = meta.mc_par_spec {
            let al = cell.align_override.unwrap_or(ColAlign::Left);
            return (
                self.measure_wrapped_table_cell(
                    cell, w, va, al, just, strut_h, strut_d, base_size, color, eqtb, fonts, hyphen,
                    span,
                ),
                None,
            );
        }

        // Single-column `p{w}`, `m{w}`, `b{w}`, or `X` (`StretchX`) paragraph column!
        if span_n == 1 && !meta.is_multicolumn {
            if let Some(cs) = cols.get(col_cursor) {
                match cs.kind {
                    ColKind::Paragraph {
                        width,
                        valign,
                        justify,
                    } => {
                        return (
                            self.measure_wrapped_table_cell(
                                cell, width, valign, cs.align, justify, strut_h, strut_d,
                                base_size, color, eqtb, fonts, hyphen, span,
                            ),
                            None,
                        );
                    }
                    ColKind::StretchX {
                        valign, justify, ..
                    } => {
                        let w = col_widths
                            .get(col_cursor)
                            .copied()
                            .unwrap_or(Scaled::from_pt_int(72))
                            .max(Scaled::from_pt_int(12));
                        return (
                            self.measure_wrapped_table_cell(
                                cell, w, valign, cs.align, justify, strut_h, strut_d, base_size,
                                color, eqtb, fonts, hyphen, span,
                            ),
                            None,
                        );
                    }
                    ColKind::Auto => {}
                }
            }
        }

        // Auto (`l`, `c`, `r`) single-line or explicit-linebreak (`\makecell` / `\newline`) cell
        let al = cell
            .align_override
            .or_else(|| cols.get(col_cursor).map(|c| c.align))
            .unwrap_or(ColAlign::Left);
        (
            self.measure_auto_table_cell(cell, al, strut_h, strut_d, base_size, color, fonts, span),
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn measure_wrapped_table_cell(
        &self,
        cell: &TableCell,
        wrap_w: Scaled,
        valign: TableVAlign,
        align: ColAlign,
        justify: bool,
        strut_h: Scaled,
        strut_d: Scaled,
        base_size: Scaled,
        color: u32,
        eqtb: &Eqtb,
        fonts: &FontSystem,
        hyphen: &HyphenationDict,
        span: SourceSpan,
    ) -> LayoutBox {
        let bold_fk = FontKey::styled(FontStyle::Bold, base_size);
        let rm_fk = FontKey::styled(FontStyle::Roman, base_size);
        let mut items: Vec<HItem> = Vec::new();
        let mut extra_vspace = Scaled::ZERO;

        let push_wrapped_text = |items: &mut Vec<HItem>, txt: &str, fk: FontKey| {
            if txt.is_empty() {
                return;
            }
            let lead_sp = txt.starts_with(' ');
            let trail_sp = txt.ends_with(' ');
            let trimmed = txt.trim_matches(' ');
            if lead_sp && !items.is_empty() && !matches!(items.last(), Some(HItem::Glue { .. })) {
                items.push(HItem::Glue {
                    spec: fonts.space_glue(fk),
                    span,
                });
            }
            if !trimmed.is_empty() {
                typeset_text_hitems(items, trimmed, fk, color, span, fonts, true, Some(eqtb));
                if trail_sp {
                    items.push(HItem::Glue {
                        spec: fonts.space_glue(fk),
                        span,
                    });
                }
            }
        };

        for seg in &cell.segments {
            match seg {
                TableCellSegment::CellMeta(_) => {}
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
                        push_wrapped_text(&mut items, &mt.text, mt.font);
                    } else {
                        items.push(HItem::Box(layout_formula(
                            formula, false, color, fonts, span,
                        )));
                    }
                }
                TableCellSegment::LineBreak { extra_vspace: ev } => {
                    while matches!(items.last(), Some(HItem::Glue { .. })) {
                        items.pop();
                    }
                    items.push(HItem::Glue {
                        spec: GlueSpec::hfil(),
                        span,
                    });
                    items.push(HItem::Penalty { penalty: -10_000 });
                    if *ev > Scaled::ZERO {
                        items.push(HItem::VAdjust {
                            glue: GlueSpec::fixed(*ev),
                            star: true,
                            span,
                        });
                    }
                }
                TableCellSegment::VSkip(v) => {
                    extra_vspace += *v;
                }
                other => {
                    items.push(HItem::Box(
                        self.measure_cell_segment(other, base_size, color, fonts, span),
                    ));
                }
            }
        }
        while matches!(items.last(), Some(HItem::Glue { .. })) {
            items.pop();
        }
        if items.is_empty() {
            return LayoutBox {
                width: wrap_w,
                height: strut_h,
                depth: strut_d.max(extra_vspace),
                elements: Vec::new(),
                span,
            };
        }

        let fil_glue = GlueSpec {
            width: Scaled::ZERO,
            stretch: Scaled::from_pt_int(1),
            shrink: Scaled::ZERO,
            stretch_order: GlueOrder::Fil,
            shrink_order: GlueOrder::Normal,
        };
        let (left_skip, right_skip, centered) = match (justify, align) {
            (_, ColAlign::Center) => (GlueSpec::ZERO, GlueSpec::ZERO, true),
            (false, ColAlign::Right) => (fil_glue, GlueSpec::ZERO, false),
            (false, ColAlign::Left) => (GlueSpec::ZERO, fil_glue, false),
            (true, _) => (GlueSpec::ZERO, GlueSpec::ZERO, false),
        };
        let params = ParagraphParams {
            hsize: wrap_w,
            first_line_indent: Scaled::ZERO,
            left_skip,
            right_skip,
            centered,
            pretolerance: eqtb.count(CountReg::PRETOLERANCE),
            tolerance: eqtb.count(CountReg::TOLERANCE).max(3000),
            emergency_stretch: Scaled::from_pt_f64(18.0),
            left_hyphen_min: eqtb.count(CountReg::LEFT_HYPHEN_MIN).max(2) as usize,
            right_hyphen_min: eqtb.count(CountReg::RIGHT_HYPHEN_MIN).max(2) as usize,
            ..ParagraphParams::default()
        };
        let lines =
            break_paragraph_with_eqtb(&items, &params, Some(hyphen), Some(fonts), Some(eqtb));
        if lines.is_empty() {
            return LayoutBox {
                width: wrap_w,
                height: strut_h,
                depth: strut_d + extra_vspace,
                elements: Vec::new(),
                span,
            };
        }

        let line_step = if base_size == eqtb.font().size_sp {
            eqtb.skip(SkipReg::BASELINESKIP)
                .width
                .max(Scaled::from_sp(((base_size.sp() as f64) * 1.2).round() as i32))
        } else {
            Scaled::from_sp(((base_size.sp() as f64) * 1.2).round() as i32)
        };

        let mut elements = Vec::new();
        let first_h = lines[0].height.max(strut_h);
        let mut cur_baseline = first_h;
        let mut prev_d = Scaled::ZERO;
        for (idx, ln) in lines.iter().enumerate() {
            if idx > 0 {
                let gap = (line_step - prev_d - ln.height).max(Scaled::from_pt_f64(1.0));
                cur_baseline += prev_d + gap + ln.height;
            }
            blit_line_elements(&mut elements, ln.elements.clone(), ln.left_offset, cur_baseline);
            let mut vadj_extra = Scaled::ZERO;
            for (g, _, _) in &ln.vadjusts {
                vadj_extra += g.width;
            }
            prev_d = ln.depth + vadj_extra;
        }
        let last_d = prev_d.max(strut_d) + extra_vspace;
        let total_v = cur_baseline + last_d;
        let axis_h = Scaled::from_sp(((base_size.sp() as f64) * 0.25).round() as i32);
        let ref_y = match valign {
            TableVAlign::Top => first_h,
            TableVAlign::Bottom => cur_baseline,
            TableVAlign::Center => Scaled::from_sp(total_v.sp() / 2) + axis_h,
        };
        for el in &mut elements {
            shift_element_y(el, -ref_y);
        }

        LayoutBox {
            width: wrap_w,
            height: ref_y.max(strut_h),
            depth: (total_v - ref_y).max(Scaled::ZERO),
            elements,
            span,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn measure_auto_table_cell(
        &self,
        cell: &TableCell,
        align: ColAlign,
        strut_h: Scaled,
        strut_d: Scaled,
        base_size: Scaled,
        color: u32,
        fonts: &FontSystem,
        span: SourceSpan,
    ) -> LayoutBox {
        let mut extra_vspace = Scaled::ZERO;
        let has_breaks = cell
            .segments
            .iter()
            .any(|s| matches!(s, TableCellSegment::LineBreak { .. }));
        if !has_breaks {
            let mut b = self.measure_table_cell(cell, base_size, color, fonts, span);
            for seg in &cell.segments {
                if let TableCellSegment::VSkip(v) = seg {
                    extra_vspace += *v;
                }
            }
            b.height = b.height.max(strut_h);
            b.depth = b.depth.max(strut_d) + extra_vspace;
            return b;
        }

        // Multi-line `l`/`c`/`r` cell (`\newline` / `\makecell` inside an auto column)
        let mut line_boxes: Vec<(LayoutBox, Scaled)> = Vec::new();
        let mut cur_segs: Vec<TableCellSegment> = Vec::new();
        for seg in &cell.segments {
            match seg {
                TableCellSegment::CellMeta(_) => {}
                TableCellSegment::VSkip(v) => extra_vspace += *v,
                TableCellSegment::LineBreak { extra_vspace: ev } => {
                    let sub = TableCell {
                        segments: core::mem::take(&mut cur_segs),
                        col_span: 1,
                        align_override: None,
                    };
                    line_boxes.push((
                        self.measure_table_cell(&sub, base_size, color, fonts, span),
                        *ev,
                    ));
                }
                other => cur_segs.push(other.clone()),
            }
        }
        if !cur_segs.is_empty() || line_boxes.is_empty() {
            let sub = TableCell {
                segments: cur_segs,
                col_span: 1,
                align_override: None,
            };
            line_boxes.push((
                self.measure_table_cell(&sub, base_size, color, fonts, span),
                Scaled::ZERO,
            ));
        }

        let max_w = line_boxes
            .iter()
            .map(|(b, _)| b.width)
            .max()
            .unwrap_or(Scaled::ZERO);
        let line_step = Scaled::from_sp(((base_size.sp() as f64) * 1.2).round() as i32);
        let mut elements = Vec::new();
        let first_h = line_boxes[0].0.height.max(strut_h);
        let mut cur_baseline = first_h;
        let mut prev_d = Scaled::ZERO;
        for (idx, (lb, ev)) in line_boxes.iter().enumerate() {
            if idx > 0 {
                let gap = (line_step - prev_d - lb.height).max(Scaled::from_pt_f64(1.0));
                cur_baseline += prev_d + gap + lb.height;
            }
            let dx = match align {
                ColAlign::Left => Scaled::ZERO,
                ColAlign::Center => Scaled::from_sp(((max_w - lb.width).sp().max(0)) / 2),
                ColAlign::Right => (max_w - lb.width).max(Scaled::ZERO),
            };
            blit_box(&mut elements, lb, dx, cur_baseline);
            prev_d = lb.depth + *ev;
        }
        let last_d = prev_d.max(strut_d) + extra_vspace;
        let total_v = cur_baseline + last_d;
        let axis_h = Scaled::from_sp(((base_size.sp() as f64) * 0.25).round() as i32);
        let ref_y = Scaled::from_sp(total_v.sp() / 2) + axis_h;
        for el in &mut elements {
            shift_element_y(el, -ref_y);
        }
        LayoutBox {
            width: max_w,
            height: ref_y.max(strut_h),
            depth: (total_v - ref_y).max(strut_d),
            elements,
            span,
        }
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
                TableCellSegment::CellMeta(_) | TableCellSegment::VSkip(_) => {}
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

    fn partial_rule_x_span(
        plan: &TableGridPlan,
        pr: &PartialRule,
        is_zero_space_cline: bool,
    ) -> Option<(Scaled, Scaled)> {
        let n = plan.col_widths.len();
        if n == 0 || pr.start_col >= n {
            return None;
        }
        let s = pr.start_col;
        let e = pr.end_col.min(n - 1).max(s);
        let (x0, x1) = if is_zero_space_cline {
            let lx = if s == 0 {
                Scaled::ZERO
            } else {
                plan.boundary_x[s] + plan.boundaries[s].left_pad
            };
            let rx = if e + 1 == n {
                plan.table_w
            } else {
                let b_next = &plan.boundaries[e + 1];
                let vr = MeasuredBoundary::vrules_span(
                    b_next.vrules_before,
                    plan.arrayrulewidth,
                    plan.doublerulesep,
                );
                plan.boundary_x[e + 1] + b_next.left_pad + vr
            };
            (lx + pr.trim_left, rx - pr.trim_right)
        } else {
            let lx = plan.col_x[s] - plan.boundaries[s].right_pad + pr.trim_left;
            let rx = plan.col_x[e] + plan.col_widths[e] + plan.boundaries[e + 1].left_pad
                - pr.trim_right;
            (lx.max(Scaled::ZERO), rx.min(plan.table_w))
        };
        let w = (x1 - x0).max(Scaled::ZERO);
        if w > Scaled::ZERO {
            Some((x0, w))
        } else {
            None
        }
    }

    fn render_cells_row_elements(
        elems: &mut Vec<LayoutElement>,
        plan: &TableGridPlan,
        cells: &[MeasuredCellEntry],
        height: Scaled,
        depth: Scaled,
        color: u32,
        span: SourceSpan,
    ) {
        let max_cols = plan.col_widths.len();
        let row_v = height + depth;

        // Map cells onto column ranges `[c_start, c_end)` so boundary rule overrides are exact.
        let mut cell_ranges: Vec<(usize, usize, &MeasuredCellEntry)> =
            Vec::with_capacity(cells.len());
        let mut c_idx = 0usize;
        for entry in cells {
            let span_n = entry.col_span.max(1);
            let c_start = c_idx;
            let c_end = (c_idx + span_n).min(max_cols);
            if c_start < max_cols {
                let cw = if span_n == 1 {
                    plan.col_widths[c_start]
                } else {
                    plan.spanned_cell_width(c_start, c_end)
                };
                let cx = plan.col_x[c_start];
                if let Some(ref diag) = entry.diag {
                    let pad_l = plan.boundaries[c_start].right_pad;
                    let pad_r = plan.boundaries[c_end].left_pad;
                    if diag.backslash {
                        blit_box(
                            elems,
                            &diag.left,
                            cx,
                            depth - diag.left.depth - Scaled::from_pt_f64(2.0),
                        );
                        blit_box(
                            elems,
                            &diag.right,
                            cx + (cw - diag.right.width).max(Scaled::ZERO),
                            -height + diag.right.height + Scaled::from_pt_f64(2.0),
                        );
                        elems.push(LayoutElement::VectorGraphic {
                            x: cx - pad_l,
                            top_y: -height,
                            width: cw + pad_l + pad_r,
                            height: row_v,
                            ops: vec![VectorOp::Path {
                                points: vec![
                                    (Scaled::ZERO, Scaled::ZERO),
                                    (cw + pad_l + pad_r, row_v),
                                ],
                                closed: false,
                                stroke_rgba: Some(color),
                                fill_rgba: None,
                                line_width: plan.arrayrulewidth,
                                dash: DashStyle::Solid,
                                arrow: ArrowKind::None,
                            }],
                            span,
                        });
                    } else {
                        blit_box(
                            elems,
                            &diag.left,
                            cx,
                            -height + diag.left.height + Scaled::from_pt_f64(2.0),
                        );
                        blit_box(
                            elems,
                            &diag.right,
                            cx + (cw - diag.right.width).max(Scaled::ZERO),
                            depth - diag.right.depth - Scaled::from_pt_f64(2.0),
                        );
                        elems.push(LayoutElement::VectorGraphic {
                            x: cx - pad_l,
                            top_y: -height,
                            width: cw + pad_l + pad_r,
                            height: row_v,
                            ops: vec![VectorOp::Path {
                                points: vec![
                                    (Scaled::ZERO, row_v),
                                    (cw + pad_l + pad_r, Scaled::ZERO),
                                ],
                                closed: false,
                                stroke_rgba: Some(color),
                                fill_rgba: None,
                                line_width: plan.arrayrulewidth,
                                dash: DashStyle::Solid,
                                arrow: ArrowKind::None,
                            }],
                            span,
                        });
                    }
                } else {
                    let align = entry
                        .align_override
                        .or_else(|| plan.cols.get(c_start).map(|cs| cs.align))
                        .unwrap_or(ColAlign::Left);
                    let dx = match align {
                        ColAlign::Left => cx,
                        ColAlign::Center => {
                            cx + Scaled::from_sp(((cw - entry.cbox.width).sp().max(0)) / 2)
                        }
                        ColAlign::Right => cx + (cw - entry.cbox.width).max(Scaled::ZERO),
                    };
                    blit_box(elems, &entry.cbox, dx, entry.dy);
                }
                cell_ranges.push((c_start, c_end, entry));
            }
            c_idx += span_n;
        }

        // Draw boundary vertical rules (`|`, `||`) and custom `@{...}` separators for `k = 0..=max_cols`.
        for k in 0..=max_cols {
            let strictly_inside_mc = cell_ranges
                .iter()
                .any(|&(cs, ce, _)| cs < k && k < ce);
            if strictly_inside_mc {
                continue;
            }
            let left_mc = cell_ranges
                .iter()
                .find(|&&(_, ce, _)| ce == k)
                .map(|&(_, _, e)| e);
            let right_mc = cell_ranges
                .iter()
                .find(|&&(cs, _, _)| cs == k)
                .map(|&(_, _, e)| e);
            let b = &plan.boundaries[k];
            let (vb, va, draw_sep) = if k == 0 {
                if let Some(rm) = right_mc.filter(|e| e.meta.is_multicolumn) {
                    (rm.meta.mc_vrules_left, 0u8, false)
                } else {
                    (b.vrules_before, b.vrules_after, true)
                }
            } else {
                let (mut vb, va, mut draw_sep) =
                    if let Some(lm) = left_mc.filter(|e| e.meta.is_multicolumn) {
                        (lm.meta.mc_vrules_right, 0u8, false)
                    } else {
                        (b.vrules_before, b.vrules_after, true)
                    };
                if let Some(rm) = right_mc.filter(|e| e.meta.is_multicolumn) {
                    if vb == 0 && va == 0 && rm.meta.mc_vrules_left > 0 {
                        vb = rm.meta.mc_vrules_left;
                    }
                    if rm.meta.mc_suppress_left_pad {
                        draw_sep = false;
                    }
                }
                (vb, va, draw_sep)
            };

            let mut rx = plan.boundary_x[k] + b.left_pad;
            for r_i in 0..vb {
                if r_i > 0 {
                    rx += plan.doublerulesep;
                }
                elems.push(LayoutElement::Rule {
                    x: rx,
                    top_y: -height,
                    width: plan.arrayrulewidth,
                    height: row_v,
                    color_rgba: color,
                    span,
                });
                rx += plan.arrayrulewidth;
            }
            if let Some(ref sep_b) = b.sep_box {
                if draw_sep {
                    blit_box(elems, sep_b, rx, Scaled::ZERO);
                }
                rx += sep_b.width;
            }
            for r_i in 0..va {
                if r_i > 0 {
                    rx += plan.doublerulesep;
                }
                elems.push(LayoutElement::Rule {
                    x: rx,
                    top_y: -height,
                    width: plan.arrayrulewidth,
                    height: row_v,
                    color_rgba: color,
                    span,
                });
                rx += plan.arrayrulewidth;
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn emit_measured_table_row(
        &mut self,
        mrow: &LocalTableRow,
        plan: &TableGridPlan,
        table_x: Scaled,
        color: u32,
        emit_labels: bool,
        prev_was_hline: &mut bool,
        eqtb: &mut Eqtb,
        span: SourceSpan,
    ) {
        match mrow {
            LocalTableRow::Measured(MeasuredTableRow::Rule {
                thickness,
                above_sep,
                below_sep,
                is_hline,
            }) => {
                if *is_hline && *prev_was_hline && plan.doublerulesep > Scaled::ZERO {
                    self.push_vertical_glue(GlueSpec::fixed(plan.doublerulesep), false, span);
                }
                if *above_sep != Scaled::ZERO {
                    self.push_vertical_glue(GlueSpec::fixed(*above_sep), false, span);
                }
                if *thickness > Scaled::ZERO {
                    self.carryover.pending_vitems.push(VItem::Rule {
                        width: plan.table_w,
                        height: *thickness,
                        left_offset: table_x,
                        color_rgba: color,
                        span,
                    });
                    self.carryover.natural_height += *thickness;
                    self.carryover.has_boxes_on_page = true;
                }
                if *below_sep != Scaled::ZERO {
                    self.push_vertical_glue(GlueSpec::fixed(*below_sep), false, span);
                }
                self.carryover.prev_depth = IGNORE_DEPTH;
                eqtb.set_dimen(DimenReg::PREV_DEPTH, IGNORE_DEPTH, false);
                *prev_was_hline = *is_hline && *thickness > Scaled::ZERO;
            }
            LocalTableRow::Measured(MeasuredTableRow::PartialRules {
                rules,
                above_sep,
                below_sep,
            }) => {
                *prev_was_hline = false;
                let is_zero_space_cline =
                    *above_sep == Scaled::ZERO && *below_sep == Scaled::ZERO;
                let mut rule_elems = Vec::new();
                let max_t = rules
                    .iter()
                    .map(|r| r.thickness)
                    .max()
                    .unwrap_or(Scaled::ZERO);
                for pr in rules {
                    if let Some((rx, rw)) = Self::partial_rule_x_span(plan, pr, is_zero_space_cline)
                    {
                        let top_y = if is_zero_space_cline {
                            -pr.thickness
                        } else {
                            -max_t
                        };
                        rule_elems.push(LayoutElement::Rule {
                            x: rx,
                            top_y,
                            width: rw,
                            height: pr.thickness,
                            color_rgba: color,
                            span,
                        });
                    }
                }
                if is_zero_space_cline {
                    // Attach `\cline` directly onto the preceding row's bottom edge (`0pt` vertical
                    // advance, matching `latex.ltx` `\noalign{\vskip-\arrayrulewidth}` so `|` rules connect)!
                    if let Some(VItem::Line(prev_ln)) = self.carryover.pending_vitems.last_mut() {
                        let d = prev_ln.depth;
                        for mut el in rule_elems {
                            shift_element_y(&mut el, d);
                            prev_ln.elements.push(el);
                        }
                    } else if !rule_elems.is_empty() {
                        self.carryover.prev_depth = IGNORE_DEPTH;
                        let line = BrokenLine {
                            width: plan.table_w,
                            height: max_t,
                            depth: Scaled::ZERO,
                            left_offset: table_x,
                            elements: rule_elems,
                            vadjusts: Vec::new(),
                            footnotes: Vec::new(),
                            span,
                        };
                        self.append_line_to_vlist(line, eqtb);
                    }
                } else {
                    if *above_sep > Scaled::ZERO {
                        self.push_vertical_glue(GlueSpec::fixed(*above_sep), false, span);
                    }
                    self.carryover.prev_depth = IGNORE_DEPTH;
                    let line = BrokenLine {
                        width: plan.table_w,
                        height: max_t,
                        depth: Scaled::ZERO,
                        left_offset: table_x,
                        elements: rule_elems,
                        vadjusts: Vec::new(),
                        footnotes: Vec::new(),
                        span,
                    };
                    self.append_line_to_vlist(line, eqtb);
                    if *below_sep > Scaled::ZERO {
                        self.push_vertical_glue(GlueSpec::fixed(*below_sep), false, span);
                    }
                    self.carryover.prev_depth = IGNORE_DEPTH;
                    eqtb.set_dimen(DimenReg::PREV_DEPTH, IGNORE_DEPTH, false);
                }
            }
            LocalTableRow::Measured(MeasuredTableRow::Cells {
                cells,
                height,
                depth,
            }) => {
                *prev_was_hline = false;
                let mut elems = Vec::new();
                Self::render_cells_row_elements(&mut elems, plan, cells, *height, *depth, color, span);
                // `\offinterlineskip` inside `tabular`: every row carries its own `\@arstrutbox`, so
                // rows touch directly without inserting 1pt `\lineskip` gaps in vertical `|` rules!
                self.carryover.prev_depth = IGNORE_DEPTH;
                let line = BrokenLine {
                    width: plan.table_w,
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
                *prev_was_hline = false;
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
            if matches!(
                seg,
                TableCellSegment::CellMeta(_)
                    | TableCellSegment::VSkip(_)
                    | TableCellSegment::LineBreak { .. }
            ) {
                continue;
            }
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
            TableCellSegment::CellMeta(_)
            | TableCellSegment::VSkip(_)
            | TableCellSegment::LineBreak { .. } => LayoutBox::default(),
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
            TableCellSegment::InlineRule {
                width,
                height,
                depth,
                color_rgba,
                span: rspan,
            } => LayoutBox {
                width: *width,
                height: *height,
                depth: *depth,
                elements: vec![LayoutElement::Rule {
                    x: Scaled::ZERO,
                    top_y: -*height,
                    width: *width,
                    height: *height + *depth,
                    color_rgba: *color_rgba,
                    span: *rspan,
                }],
                span: *rspan,
            },
            TableCellSegment::ScaledCell { spec, inner } => {
                let mut b = self.measure_table_cell(inner, base_size, color, fonts, span);
                scale_layout_box(&mut b, *spec, fonts);
                b
            }
            TableCellSegment::DiagBox {
                backslash,
                opt_width,
                left,
                right,
            } => {
                let lb = self.measure_table_cell(left, base_size, color, fonts, span);
                let rb = self.measure_table_cell(right, base_size, color, fonts, span);
                let w = (lb.width + rb.width + Scaled::from_pt_f64(8.0))
                    .max(opt_width.unwrap_or(Scaled::ZERO));
                let total_v =
                    (lb.height + lb.depth + rb.height + rb.depth + Scaled::from_pt_f64(5.0))
                        .max(Scaled::from_pt_f64(22.0));
                let axis_h = Scaled::from_sp(((base_size.sp() as f64) * 0.25).round() as i32);
                let h = Scaled::from_sp(total_v.sp() / 2) + axis_h;
                let d = total_v - h;
                let mut elems = Vec::new();
                if *backslash {
                    blit_box(&mut elems, &lb, Scaled::ZERO, d - lb.depth);
                    blit_box(
                        &mut elems,
                        &rb,
                        (w - rb.width).max(Scaled::ZERO),
                        -h + rb.height,
                    );
                    elems.push(LayoutElement::VectorGraphic {
                        x: Scaled::ZERO,
                        top_y: -h,
                        width: w,
                        height: total_v,
                        ops: vec![VectorOp::Path {
                            points: vec![(Scaled::ZERO, Scaled::ZERO), (w, total_v)],
                            closed: false,
                            stroke_rgba: Some(color),
                            fill_rgba: None,
                            line_width: Scaled::from_pt_f64(0.4),
                            dash: DashStyle::Solid,
                            arrow: ArrowKind::None,
                        }],
                        span,
                    });
                } else {
                    blit_box(&mut elems, &lb, Scaled::ZERO, -h + lb.height);
                    blit_box(
                        &mut elems,
                        &rb,
                        (w - rb.width).max(Scaled::ZERO),
                        d - rb.depth,
                    );
                    elems.push(LayoutElement::VectorGraphic {
                        x: Scaled::ZERO,
                        top_y: -h,
                        width: w,
                        height: total_v,
                        ops: vec![VectorOp::Path {
                            points: vec![(Scaled::ZERO, total_v), (w, Scaled::ZERO)],
                            closed: false,
                            stroke_rgba: Some(color),
                            fill_rgba: None,
                            line_width: Scaled::from_pt_f64(0.4),
                            dash: DashStyle::Solid,
                            arrow: ArrowKind::None,
                        }],
                        span,
                    });
                }
                LayoutBox {
                    width: w,
                    height: h,
                    depth: d,
                    elements: elems,
                    span,
                }
            }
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
        let mut eff_spec = nested.spec.clone();
        eff_spec.valign = nested.valign;
        if nested.tight_left {
            if let Some(first) = eff_spec.boundaries.first_mut() {
                first.suppress_right_pad = true;
            }
        }
        if nested.tight_right {
            if let Some(last) = eff_spec.boundaries.last_mut() {
                last.suppress_left_pad = true;
            }
        }
        let max_cols = Self::compute_max_cols(&eff_spec, &nested.col_aligns, &nested.rows);
        if max_cols == 0 {
            return LayoutBox::default();
        }
        let body_raw: Vec<&TableRow> = nested
            .rows
            .iter()
            .filter(|r| !matches!(r, TableRow::SectionMark(_)))
            .collect();
        let eqtb = Eqtb::new();
        let hyphen = HyphenationDict::new();
        let tabcolsep = Scaled::from_pt_f64(6.0);
        let arrayrulewidth = Scaled::from_pt_f64(0.4);
        let doublerulesep = Scaled::from_pt_f64(2.0);
        let (plan, _, _, _, _, mrows) = self.measure_full_table_sections(
            &eff_spec,
            &nested.col_aligns,
            max_cols,
            None,
            None,
            None,
            None,
            &body_raw,
            base_size,
            tabcolsep,
            arrayrulewidth,
            doublerulesep,
            color,
            &eqtb,
            fonts,
            &hyphen,
            span,
        );
        Self::pack_measured_rows_into_box(&plan, &mrows, nested.valign, base_size, color, span)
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

    #[test]
    fn p_m_b_paragraph_columns_wrap_and_align_baselines_like_pdflatex() {
        let vfs = MemoryVfs::new();
        let src = br#"\documentclass{article}
\usepackage{array}
\begin{document}
\begin{tabular}{l>{\raggedright\arraybackslash}p{2cm}m{2cm}>{\centering\arraybackslash}b{2cm}}
RefRow &
TopFirst alpha beta gamma TopLast &
MidFirst delta epsilon zeta MidLast &
BotFirst eta theta iota BotLast \\
\end{tabular}
\end{document}
"#;
        let mut engine = IncrementalEngine::new(&vfs);
        let upd = engine.compile_cold(src, &vfs);
        assert!(
            upd.diagnostics.is_empty(),
            "expected 0 diagnostics/approximations for p/m/b columns, got: {:?}",
            upd.diagnostics
        );
        assert_eq!(upd.approximation_count, 0);

        let page = &engine.pages()[0];
        let glyph_xyw = |needle: &str| -> (Scaled, Scaled, Scaled) {
            match find_glyph(page, needle).unwrap_or_else(|| panic!("missing {needle}")) {
                LayoutElement::GlyphRun {
                    x,
                    baseline_y,
                    width,
                    ..
                } => (*x, *baseline_y, *width),
                _ => unreachable!(),
            }
        };

        let (_, ref_y, _) = glyph_xyw("RefRow");
        let (top_x, top_first_y, top_w) = glyph_xyw("TopFirst");
        let (_, top_last_y, _) = glyph_xyw("TopLast");
        let (_, mid_first_y, _) = glyph_xyw("MidFirst");
        let (_, mid_last_y, _) = glyph_xyw("MidLast");
        let (_, bot_first_y, _) = glyph_xyw("BotFirst");
        let (_, bot_last_y, _) = glyph_xyw("BotLast");

        // `p{2cm}` wraps onto multiple lines inside 2cm (~56.9pt) and aligns its FIRST baseline with `RefRow`.
        assert!(
            (top_first_y - ref_y).to_pt_f64().abs() < 0.25,
            "p{{2cm}} first line ({}) should align with RefRow ({})",
            top_first_y.to_pt_f64(),
            ref_y.to_pt_f64()
        );
        assert!(
            top_last_y > top_first_y + Scaled::from_pt_f64(18.0),
            "expected >= 3 wrapped lines in p{{2cm}}, got first={} last={}",
            top_first_y.to_pt_f64(),
            top_last_y.to_pt_f64()
        );
        assert!(
            top_w.to_pt_f64() <= 57.5,
            "wrapped line exceeded 2cm column width: {}pt (x={})",
            top_w.to_pt_f64(),
            top_x.to_pt_f64()
        );

        // `b{2cm}` aligns its LAST baseline with `RefRow`.
        assert!(bot_first_y < bot_last_y, "expected wrapped b{{2cm}} cell");
        assert!(
            (bot_last_y - ref_y).to_pt_f64().abs() < 0.25,
            "b{{2cm}} last line ({}) should align with RefRow ({})",
            bot_last_y.to_pt_f64(),
            ref_y.to_pt_f64()
        );

        // `m{2cm}` vertically centers its wrapped lines straddling `RefRow`.
        assert!(
            mid_first_y < ref_y && mid_last_y > ref_y,
            "m{{2cm}} expected MidFirst ({}) < RefRow ({}) < MidLast ({})",
            mid_first_y.to_pt_f64(),
            ref_y.to_pt_f64(),
            mid_last_y.to_pt_f64()
        );
    }

    #[test]
    fn tabularx_target_width_divides_x_columns_and_wraps_cleanly() {
        let vfs = MemoryVfs::new();
        let src = br#"\documentclass{article}
\usepackage{tabularx,booktabs}
\begin{document}
\noindent\begin{tabularx}{220pt}{|l|X|X|}
\hline
Key & First long paragraph inside an expandable X column that wraps cleanly & Second long paragraph inside the sibling X column that shares remaining width \\
\hline
\end{tabularx}
\end{document}
"#;
        let mut engine = IncrementalEngine::new(&vfs);
        let upd = engine.compile_cold(src, &vfs);
        assert!(
            upd.diagnostics.is_empty(),
            "expected 0 diagnostics for tabularx, got: {:?}",
            upd.diagnostics
        );
        assert_eq!(upd.approximation_count, 0);

        let page = &engine.pages()[0];
        let hrules: Vec<f64> = page
            .elements
            .iter()
            .filter_map(|el| match el {
                LayoutElement::Rule { width, height, .. }
                    if width.to_pt_f64() > 100.0 && height.to_pt_f64() < 2.0 =>
                {
                    Some(width.to_pt_f64())
                }
                _ => None,
            })
            .collect();
        assert!(
            hrules.len() >= 2,
            "expected top and bottom hlines on tabularx, got {hrules:?}"
        );
        for w in &hrules {
            assert!(
                (*w - 220.0).abs() < 0.2,
                "expected tabularx exact target width 220pt, got {w}pt"
            );
        }

        // Verify no glyph inside the `tabularx` overflows its right boundary (`left_edge + 220pt`).
        let left_x = page
            .elements
            .iter()
            .filter_map(|el| match el {
                LayoutElement::Rule { x, width, .. } if width.to_pt_f64() > 100.0 => {
                    Some(x.to_pt_f64())
                }
                _ => None,
            })
            .next()
            .unwrap();
        for el in &page.elements {
            if let LayoutElement::GlyphRun { x, width, text, .. } = el {
                if text.trim() != "1" {
                    assert!(
                        x.to_pt_f64() + width.to_pt_f64() <= left_x + 220.5,
                        "glyph {text:?} overflowed 220pt tabularx right edge: x={} w={} left={left_x}",
                        x.to_pt_f64(),
                        width.to_pt_f64()
                    );
                }
            }
        }
    }

    #[test]
    fn partial_cline_adjacent_cmidrule_trim_vrules_at_padding_and_diagbox() {
        let vfs = MemoryVfs::new();
        let src = br#"\documentclass{article}
\usepackage{booktabs,diagbox}
\begin{document}
\noindent\begin{tabular}{@{}|l||c|c|c|c|@{}}
\hline
\backslashbox{NodeID}{Step} & \multicolumn{2}{c|}{GroupAB} & \multicolumn{2}{c|}{GroupCD} \\
\cmidrule(lr){2-3}\cmidrule(lr){4-5}
RowOne & A1 & B1 & C1 & D1 \\
\cline{2-5}
RowTwo & A2 & B2 & C2 & D2 \\
\hline
\end{tabular}
\end{document}
"#;
        let mut engine = IncrementalEngine::new(&vfs);
        let upd = engine.compile_cold(src, &vfs);
        assert!(
            upd.diagnostics.is_empty(),
            "expected 0 diagnostics for rules/@{{}}/diagbox, got: {:?}",
            upd.diagnostics
        );
        assert_eq!(upd.approximation_count, 0);

        let page = &engine.pages()[0];
        let txt = page_text(page);
        for tok in ["NodeID", "Step", "GroupAB", "GroupCD", "RowOne", "RowTwo"] {
            assert!(txt.contains(tok), "missing {tok} in {txt}");
        }

        // `\backslashbox` emits a corner-to-corner vector diagonal stroke!
        let has_diag = page
            .elements
            .iter()
            .any(|el| matches!(el, LayoutElement::VectorGraphic { .. }));
        assert!(has_diag, "expected VectorGraphic diagonal from \\backslashbox");

        // Collect horizontal rules (`width > 15pt, height < 2pt`) and vertical rules (`height > 8pt, width < 2pt`).
        let h_rules: Vec<(f64, f64, f64)> = page
            .elements
            .iter()
            .filter_map(|el| match el {
                LayoutElement::Rule {
                    x,
                    top_y,
                    width,
                    height,
                    ..
                } if width.to_pt_f64() > 15.0 && height.to_pt_f64() < 2.0 => {
                    Some((x.to_pt_f64(), top_y.to_pt_f64(), width.to_pt_f64()))
                }
                _ => None,
            })
            .collect();
        let v_rules: Vec<(f64, f64, f64)> = page
            .elements
            .iter()
            .filter_map(|el| match el {
                LayoutElement::Rule {
                    x,
                    top_y,
                    width,
                    height,
                    ..
                } if height.to_pt_f64() > 8.0 && width.to_pt_f64() < 2.0 => {
                    Some((x.to_pt_f64(), top_y.to_pt_f64(), height.to_pt_f64()))
                }
                _ => None,
            })
            .collect();

        // Full `\hline` rules are strictly wider than partial `\cmidrule` and `\cline{2-5}` rules!
        let full_w = h_rules
            .iter()
            .map(|r| r.2)
            .fold(0.0_f64, f64::max);
        let tbl_left = h_rules
            .iter()
            .map(|r| r.0)
            .fold(f64::INFINITY, f64::min);

        // Find the two adjacent `\cmidrule(lr){2-3}\cmidrule(lr){4-5}` segments: they must share the SAME `top_y`
        // and both start strictly right of column 1 (`tbl_left + 30pt`) with a gap between them!
        let partial_rules: Vec<(f64, f64, f64)> = h_rules
            .iter()
            .copied()
            .filter(|r| r.2 < full_w - 20.0)
            .collect();
        assert!(
            partial_rules.len() >= 3,
            "expected 2 merged cmidrules + 1 cline{{2-5}}, got {partial_rules:?}"
        );
        let mut found_merged_pair = false;
        for i in 0..partial_rules.len() {
            for j in (i + 1)..partial_rules.len() {
                if (partial_rules[i].1 - partial_rules[j].1).abs() < 0.05 {
                    let (r1, r2) = if partial_rules[i].0 < partial_rules[j].0 {
                        (partial_rules[i], partial_rules[j])
                    } else {
                        (partial_rules[j], partial_rules[i])
                    };
                    assert!(
                        r1.0 > tbl_left + 25.0,
                        "cmidrule{{2-3}} leaked into column 1: {r1:?} vs tbl_left={tbl_left}"
                    );
                    assert!(
                        r2.0 > r1.0 + r1.2 + 4.0,
                        "expected (lr) trim gap between adjacent cmidrules: {r1:?} vs {r2:?}"
                    );
                    found_merged_pair = true;
                }
            }
        }
        assert!(
            found_merged_pair,
            "expected adjacent cmidrules on identical top_y, got {partial_rules:?}"
        );

        // Verify double vertical rule `||` after column 1 produces two parallel vertical rule x-positions ~2.4pt apart!
        let mut vx: Vec<f64> = v_rules.iter().map(|r| (r.0 * 10.0).round() / 10.0).collect();
        vx.sort_by(|a, b| a.partial_cmp(b).unwrap());
        vx.dedup_by(|a, b| (*a - *b).abs() < 0.15);
        let has_double_vrule = vx.windows(2).any(|w| (w[1] - w[0] - 2.4).abs() < 0.5);
        assert!(
            has_double_vrule,
            "expected double vertical rule `||` (~2.4pt center spacing), got distinct x positions: {vx:?}"
        );
    }

    #[test]
    fn multirow_spans_vertically_without_inflating_first_row() {
        let vfs = MemoryVfs::new();
        let src = br#"\documentclass{article}
\usepackage{multirow}
\begin{document}
\begin{tabular}{|c|c|c|}
\hline
\multirow{4}{*}{SuccessRate} & DWA & 1.00 \\
\cline{2-3}
 & DepthCam & 0.85 \\
\cline{2-3}
 & FanMethod & 0.40 \\
\cline{2-3}
 & CrowdSteer & 0.95 \\
\hline
\end{tabular}
\end{document}
"#;
        let mut engine = IncrementalEngine::new(&vfs);
        let upd = engine.compile_cold(src, &vfs);
        assert!(
            upd.diagnostics.is_empty(),
            "expected 0 diagnostics for \\multirow, got: {:?}",
            upd.diagnostics
        );
        assert_eq!(upd.approximation_count, 0);

        let page = &engine.pages()[0];
        let glyph_y = |needle: &str| -> f64 {
            match find_glyph(page, needle).unwrap_or_else(|| panic!("missing {needle}")) {
                LayoutElement::GlyphRun { baseline_y, .. } => baseline_y.to_pt_f64(),
                _ => unreachable!(),
            }
        };
        let sr_y = glyph_y("SuccessRate");
        let r1_y = glyph_y("DWA");
        let r2_y = glyph_y("DepthCam");
        let r3_y = glyph_y("FanMethod");
        let r4_y = glyph_y("CrowdSteer");

        // `\multirow{4}{*}{SuccessRate}` sits centered between row 2 (`DepthCam`) and row 3 (`FanMethod`),
        // and row 1 (`DWA`) keeps normal ~12pt spacing to row 2!
        assert!(
            sr_y > r2_y && sr_y < r3_y,
            "expected SuccessRate ({sr_y}) centered between DepthCam ({r2_y}) and FanMethod ({r3_y})"
        );
        let step_12 = r2_y - r1_y;
        let step_23 = r3_y - r2_y;
        let step_34 = r4_y - r3_y;
        assert!(
            (step_12 - step_23).abs() < 0.5 && (step_23 - step_34).abs() < 0.5,
            "expected uniform row spacing across 4 multirow-spanned rows, got {step_12}, {step_23}, {step_34}"
        );
    }

    #[test]
    fn resizebox_and_scalebox_scale_tables_lock_optical_tfm_and_match_incremental() {
        let vfs = MemoryVfs::new();
        let make_doc = |vsp: &str| {
            format!(
                r#"\documentclass{{article}}
\usepackage{{graphicx}}
\begin{{document}}
Intro line.\vspace{{{vsp}}}

\noindent\resizebox{{180pt}}{{!}}{{%
\begin{{tabular}}{{|c|c|c|c|}}
\hline
Metrics & Method & Narrow-Static & Occluded-Ped \\
\hline
Success & CrowdSteer & 1.00 & 0.90 \\
\hline
\end{{tabular}}%
}}

\noindent\scalebox{{0.5}}[0.75]{{\begin{{tabular}}{{|c|c|}}\hline ScaleA & ScaleB \\\hline\end{{tabular}}}}
\end{{document}}
"#
            )
        };
        let doc1 = make_doc("2mm");
        let doc2 = make_doc("8mm");

        let mut engine = IncrementalEngine::new(&vfs);
        let upd1 = engine.compile_cold(doc1.as_bytes(), &vfs);
        assert!(
            upd1.diagnostics.is_empty(),
            "expected 0 diagnostics for resizebox/scalebox, got: {:?}",
            upd1.diagnostics
        );
        assert_eq!(upd1.approximation_count, 0);

        let page = &engine.pages()[0];
        // The resized table's `\hline` rules must have exact width `180.0pt`!
        let resized_rules: Vec<f64> = page
            .elements
            .iter()
            .filter_map(|el| match el {
                LayoutElement::Rule { width, height, .. }
                    if (width.to_pt_f64() - 180.0).abs() < 0.25 && height.to_pt_f64() < 2.0 =>
                {
                    Some(width.to_pt_f64())
                }
                _ => None,
            })
            .collect();
        assert!(
            resized_rules.len() >= 3,
            "expected 3 horizontal rules scaled to exact 180pt, got: {resized_rules:?}"
        );

        // Verify `Method` inside `\resizebox` locks optical TFM (`tfm_id & 0x8000 != 0`) and has scaled size < 10pt!
        let method_font = page
            .elements
            .iter()
            .find_map(|el| match el {
                LayoutElement::GlyphRun { text, font, .. } if text.starts_with("Metho") => {
                    Some(*font)
                }
                _ => None,
            })
            .expect("missing Method glyph run");
        assert!(
            method_font.tfm_id & 0x8000 != 0,
            "expected optical TFM lock bit on scaled glyph run, got {method_font:?}"
        );
        assert!(
            method_font.size_sp.to_pt_f64() < 9.0,
            "expected scaled-down font size < 9pt, got {}pt",
            method_font.size_sp.to_pt_f64()
        );

        // Verify non-uniform `\scalebox{0.5}[0.75]` sets horizontal font expansion (`0.5 / 0.75 - 1 = -333 permille`)!
        let scale_a_font = page
            .elements
            .iter()
            .find_map(|el| match el {
                LayoutElement::GlyphRun { text, font, .. } if text.contains("ScaleA") => {
                    Some(*font)
                }
                _ => None,
            })
            .expect("missing ScaleA glyph run");
        assert!(
            (scale_a_font.expand_permille - (-333)).abs() <= 2,
            "expected ~ -333 permille horizontal compression for 0.5/0.75, got {}",
            scale_a_font.expand_permille
        );

        // Verify incremental compile matches cold compile bit-for-bit!
        let inc_upd = engine.compile_incremental(doc2.as_bytes(), &vfs);
        assert!(inc_upd.diagnostics.is_empty());
        let inc_pages = engine.pages().to_vec();

        let mut cold_engine = IncrementalEngine::new(&vfs);
        cold_engine.compile_cold(doc2.as_bytes(), &vfs);
        assert_eq!(inc_pages, cold_engine.pages(), "incremental != cold on resizebox/scalebox");
    }

    #[test]
    fn tall_standalone_tabular_breaks_cleanly_across_pages_and_preserves_blank_rows() {
        let vfs = MemoryVfs::new();
        let mut verse_rows = String::new();
        for i in 1..=60 {
            if i % 3 == 0 {
                verse_rows.push_str(&format!("{i} & VerseRow{i:02} end of tercet \\\\\\\\\n"));
            } else {
                verse_rows.push_str(&format!("{i} & VerseRow{i:02} regular line \\\\\n"));
            }
        }
        let doc = format!(
            r#"\documentclass{{article}}
\begin{{document}}
\begin{{center}}
\begin{{tabular}}{{r@{{\hskip 1cm}}l}}
{verse_rows}\end{{tabular}}
\end{{center}}
\end{{document}}
"#
        );
        let mut engine = IncrementalEngine::new(&vfs);
        let upd = engine.compile_cold(doc.as_bytes(), &vfs);
        assert!(upd.diagnostics.is_empty(), "diags: {:?}", upd.diagnostics);
        assert!(
            engine.pages().len() >= 2,
            "expected tall 60-verse + 20-blank-row standalone tabular to split across >= 2 pages, got {}",
            engine.pages().len()
        );

        let p1 = &engine.pages()[0];
        let y1 = match find_glyph(p1, "VerseRow01").expect("VerseRow01") {
            LayoutElement::GlyphRun { baseline_y, .. } => baseline_y.to_pt_f64(),
            _ => unreachable!(),
        };
        let y2 = match find_glyph(p1, "VerseRow02").expect("VerseRow02") {
            LayoutElement::GlyphRun { baseline_y, .. } => baseline_y.to_pt_f64(),
            _ => unreachable!(),
        };
        let y3 = match find_glyph(p1, "VerseRow03").expect("VerseRow03") {
            LayoutElement::GlyphRun { baseline_y, .. } => baseline_y.to_pt_f64(),
            _ => unreachable!(),
        };
        let y4 = match find_glyph(p1, "VerseRow04").expect("VerseRow04") {
            LayoutElement::GlyphRun { baseline_y, .. } => baseline_y.to_pt_f64(),
            _ => unreachable!(),
        };
        // `\\\\` after VerseRow03 inserts an explicit blank tercet row (~2x normal line step)!
        let normal_step = y2 - y1;
        let tercet_gap = y4 - y3;
        assert!(
            tercet_gap > normal_step * 1.7,
            "expected blank tercet row gap ({tercet_gap}pt) > 1.7 * normal step ({normal_step}pt)"
        );

        // Every row on every page stays strictly within `page_height` (zero page overflow), and `VerseRow60` lands on the last page!
        for (p_idx, page) in engine.pages().iter().enumerate() {
            for el in &page.elements {
                if let LayoutElement::GlyphRun { baseline_y, text, .. } = el {
                    assert!(
                        *baseline_y < page.page_height,
                        "glyph {text:?} overflowed page {}: {}pt >= {}pt",
                        p_idx + 1,
                        baseline_y.to_pt_f64(),
                        page.page_height.to_pt_f64()
                    );
                }
            }
        }
        assert!(
            page_text(engine.pages().last().unwrap()).contains("VerseRow60"),
            "expected VerseRow60 on final page"
        );
    }
}
