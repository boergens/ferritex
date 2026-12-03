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
}
