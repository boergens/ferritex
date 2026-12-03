//! LaTeX blocks set by the engine: section headings, abstracts, theorems and `\maketitle`.

use super::*;

impl StomachBuilder {
    #[allow(clippy::too_many_arguments)]
    /// `\section` & co. as article.cls's `\@startsection` (`outline`: add a bookmark).
    #[allow(clippy::too_many_arguments)]
    pub(in crate::engine) fn layout_section_heading(
        &mut self,
        level: u8,
        number: Option<String>,
        title: String,
        outline: bool,
        eqtb: &mut Eqtb,
        fonts: &FontSystem,
        hyphen: &HyphenationDict,
        span: SourceSpan,
    ) {
            self.flush_paragraph(eqtb, fonts, hyphen);
            let cls_kind = eqtb.count(LAYOUT_CLASS_REG) & 0xFF;
            let in_appendix = eqtb.count(CountReg::APPENDIX_MODE) > 0;
            // IEEEtran (`cls_kind == 1`) and revtex4-2 (`cls_kind == 2`):
            // `\section` uses Roman numerals (`I. TITLE`, centered) and `\subsection` uses letters (`A. Title`).
            if matches!(cls_kind, 1 | 2) && !in_appendix {
                let class_pt = eqtb.count(CountReg::CLASS_PT);
                let (normal_pt, normal_bls) = latex_size_pt(class_pt, LatexSize::Normal);
                let ex = fonts.ex_height(FontKey::styled(
                    FontStyle::Roman,
                    Scaled::from_pt_f64(normal_pt),
                ));
                let ex_f = |f: f64| Scaled::from_sp((ex.sp() as f64 * f).round() as i32);
                let (pre_glue, post_glue) = if cls_kind == 1 {
                    // IEEEtran.cls exact skips in multiples of \baselineskip = 12pt:
                    // \section: 1.125bls (13.5pt) +- 0.5625bls (6.75pt) above, 0.2625bls (3.15pt) + 0.375bls (4.5pt) below
                    // \subsection: 1.3125bls (15.75pt) +- 0.5625bls (6.75pt) above, 0.2625bls (3.15pt) + 0.1875bls (2.25pt) below
                    let pt = Scaled::from_pt_f64;
                    if level == 1 {
                        (
                            GlueSpec::new(pt(13.5), pt(6.75), pt(6.75)),
                            GlueSpec::new(pt(3.15), pt(4.5), Scaled::ZERO),
                        )
                    } else {
                        (
                            GlueSpec::new(pt(15.75), pt(6.75), pt(6.75)),
                            GlueSpec::new(pt(3.15), pt(2.25), Scaled::ZERO),
                        )
                    }
                } else {
                    (
                        GlueSpec::new(ex_f(2.6), ex_f(0.8), ex_f(0.2)),
                        GlueSpec::new(ex_f(1.2), ex_f(0.2), Scaled::ZERO),
                    )
                };
                self.addvspace(pre_glue, span);
                let sec_dest = format!("sec:{}", number.as_deref().unwrap_or(title.as_str()));
                let (heading_str, h_style, centered) = match (level, number.as_deref()) {
                    (1, Some(n_str)) => {
                        let rom = n_str
                            .parse::<usize>()
                            .ok()
                            .filter(|&n| n >= 1)
                            .map(to_upper_roman)
                            .unwrap_or_else(|| n_str.to_string());
                        let st = if cls_kind == 2 {
                            FontStyle::Bold
                        } else {
                            FontStyle::Roman
                        };
                        (format!("{rom}. {}", title.to_uppercase()), st, true)
                    }
                    (1, None) => {
                        let st = if cls_kind == 2 {
                            FontStyle::Bold
                        } else {
                            FontStyle::Roman
                        };
                        (title.to_uppercase(), st, true)
                    }
                    (2, Some(n_str)) => {
                        let sub_n = n_str
                            .rsplit_once('.')
                            .and_then(|(_, r)| r.parse::<usize>().ok())
                            .unwrap_or(1);
                        let letter = if (1..=26).contains(&sub_n) {
                            ((b'A' + (sub_n - 1) as u8) as char).to_string()
                        } else {
                            sub_n.to_string()
                        };
                        let (st, cen) = if cls_kind == 1 {
                            (FontStyle::Italic, false)
                        } else {
                            (FontStyle::Bold, true)
                        };
                        (format!("{letter}. {title}"), st, cen)
                    }
                    _ => (
                        match number {
                            Some(ref n) => format!("{n}. {title}"),
                            None => title.clone(),
                        },
                        FontStyle::Italic,
                        false,
                    ),
                };
                if outline && level <= 2 {
                    self.pending_outlines.push(OutlineEntry {
                        level,
                        title: heading_str.clone(),
                        dest: sec_dest.clone(),
                        page_index: 0,
                    });
                }
                self.emit_destination(sec_dest);
                self.typeset_standalone_block(
                    &heading_str,
                    FontKey::styled(h_style, Scaled::from_pt_f64(normal_pt)),
                    Scaled::from_pt_f64(normal_bls),
                    centered,
                    eqtb,
                    fonts,
                    hyphen,
                    span,
                );
                self.carryover.pending_vitems.push(VItem::Penalty(10_000));
                self.push_vertical_glue(post_glue, false, span);
                self.carryover.suppress_next_indent = cls_kind != 1;
                self.try_ship_pages(eqtb, fonts, false);
                return;
            }
            if cls_kind == 5 {
                // amsart.cls (measured from pdflatex):
                // - \section (level 1): 0.7bls + 1bls above, normal_pt centered, 0.5bls below, indented paragraph!
                // - \subsection+ (level >= 2): run-in inline heading (0.5bls + 0.7bls above, `1.1. \textbf{Title.}` + 5pt glue).
                let class_pt = eqtb.count(CountReg::CLASS_PT);
                let normal_pt = match class_pt {
                    11 => 11.0,
                    12 => 12.0,
                    _ => 10.0,
                };
                let bls = match class_pt {
                    11 => 13.0,
                    12 => 14.0,
                    _ => 12.0,
                };
                let sec_dest = format!("sec:{}", number.as_deref().unwrap_or(title.as_str()));
                let bm_title = match number {
                    Some(ref n) => format!("{n}. {title}"),
                    None => title.clone(),
                };
                if outline && level <= 2 {
                    self.pending_outlines.push(OutlineEntry {
                        level,
                        title: bm_title.clone(),
                        dest: sec_dest.clone(),
                        page_index: 0,
                    });
                }
                if level == 1 {
                    self.addvspace(
                        GlueSpec::new(
                            Scaled::from_pt_f64(0.7 * bls),
                            Scaled::from_pt_f64(bls),
                            Scaled::ZERO,
                        ),
                        span,
                    );
                    self.emit_destination(sec_dest);
                    self.typeset_standalone_block(
                        &bm_title,
                        FontKey::styled(FontStyle::Roman, Scaled::from_pt_f64(normal_pt)),
                        Scaled::from_pt_f64(bls),
                        true,
                        eqtb,
                        fonts,
                        hyphen,
                        span,
                    );
                    self.carryover.pending_vitems.push(VItem::Penalty(10_000));
                    self.push_vertical_glue(
                        GlueSpec::fixed(Scaled::from_pt_f64(0.5 * bls)),
                        false,
                        span,
                    );
                    self.carryover.suppress_next_indent = false;
                    self.try_ship_pages(eqtb, fonts, false);
                } else {
                    self.addvspace(
                        GlueSpec::new(
                            Scaled::from_pt_f64(0.5 * bls),
                            Scaled::from_pt_f64(0.7 * bls),
                            Scaled::ZERO,
                        ),
                        span,
                    );
                    self.emit_destination(sec_dest);
                    self.carryover.suppress_next_indent = false;
                    let rom = FontKey::styled(FontStyle::Roman, Scaled::from_pt_f64(normal_pt));
                    let head_fk = FontKey::styled(
                        if level == 2 {
                            FontStyle::Bold
                        } else {
                            FontStyle::Italic
                        },
                        Scaled::from_pt_f64(normal_pt),
                    );
                    let color = eqtb.color_rgba();
                    if let Some(ref n) = number {
                        typeset_text_hitems(
                            &mut self.hlist,
                            &format!("{n}."),
                            rom,
                            color,
                            span,
                            fonts,
                            true,
                            Some(&*eqtb),
                        );
                        self.hlist.push(HItem::Glue {
                            spec: fonts.space_glue(rom),
                            span,
                        });
                    }
                    let trimmed = title.trim();
                    let head_txt = if trimmed.ends_with('.') || trimmed.ends_with('?') || trimmed.ends_with('!') {
                        trimmed.to_string()
                    } else {
                        format!("{trimmed}.")
                    };
                    typeset_text_hitems(
                        &mut self.hlist,
                        &head_txt,
                        head_fk,
                        color,
                        span,
                        fonts,
                        true,
                        Some(&*eqtb),
                    );
                    self.hlist.push(HItem::Glue {
                        spec: GlueSpec::fixed(Scaled::from_pt_f64(5.0)),
                        span,
                    });
                }
                return;
            }
            if cls_kind == 6 {
                // llncs.cls (measured from pdflatex):
                // - \section (level 1): 20pt +3/-5 above, 12pt Bold, 12pt +4/-4 below
                // - \subsection (level 2): 18pt +4/-4 above, 10pt Bold, 8pt +4/-4 below
                // - \subsubsection+ (level >= 3): run-in 10pt Bold + 5pt glue
                let pt = Scaled::from_pt_f64;
                let sec_dest = format!("sec:{}", number.as_deref().unwrap_or(title.as_str()));
                let bm_title = match number {
                    Some(ref n) => format!("{n} {title}"),
                    None => title.clone(),
                };
                if outline && level <= 2 {
                    self.pending_outlines.push(OutlineEntry {
                        level,
                        title: bm_title,
                        dest: sec_dest.clone(),
                        page_index: 0,
                    });
                }
                if level >= 3 {
                    let pre_pt = if level == 3 { 18.0 } else { 12.0 };
                    self.addvspace(GlueSpec::new(pt(pre_pt), pt(4.0), pt(4.0)), span);
                    self.emit_destination(sec_dest);
                    self.carryover.suppress_next_indent = true;
                    let run_fk = FontKey::styled(
                        if level == 3 {
                            FontStyle::Bold
                        } else {
                            FontStyle::Italic
                        },
                        pt(10.0),
                    );
                    let head_txt = match number {
                        Some(ref n) => format!("{n} {}", title.trim()),
                        None => title.trim().to_string(),
                    };
                    typeset_text_hitems(
                        &mut self.hlist,
                        &head_txt,
                        run_fk,
                        eqtb.color_rgba(),
                        span,
                        fonts,
                        true,
                        Some(&*eqtb),
                    );
                    self.hlist.push(HItem::Glue {
                        spec: GlueSpec::new(pt(5.0), pt(2.2), pt(1.0)),
                        span,
                    });
                    return;
                }
                let (pre_glue, post_glue, pt_sz, h_bls) = if level == 1 {
                    (
                        GlueSpec::new(pt(18.0), pt(4.0), pt(4.0)),
                        GlueSpec::new(pt(12.0), pt(4.0), pt(4.0)),
                        12.0,
                        14.0,
                    )
                } else {
                    (
                        GlueSpec::new(pt(18.0), pt(4.0), pt(4.0)),
                        GlueSpec::new(pt(8.0), pt(4.0), pt(4.0)),
                        10.0,
                        12.0,
                    )
                };
                self.addvspace(pre_glue, span);
                let heading_str = match number {
                    Some(n) => format!("{n}\u{2003}{title}"),
                    None => title,
                };
                self.emit_destination(sec_dest);
                self.typeset_standalone_block(
                    &heading_str,
                    FontKey::styled(FontStyle::Bold, pt(pt_sz)),
                    pt(h_bls),
                    false,
                    eqtb,
                    fonts,
                    hyphen,
                    span,
                );
                self.carryover.pending_vitems.push(VItem::Penalty(10_000));
                self.push_vertical_glue(post_glue, false, span);
                self.carryover.suppress_next_indent = true;
                self.try_ship_pages(eqtb, fonts, false);
                return;
            }
            // article.cls: \section is \@startsection with -3.5ex plus -1ex minus -.2ex
            // before, 2.3ex plus .2ex after, \Large\bfseries; \subsection and below use
            // -3.25ex ... and 1.5ex plus .2ex, \large and \normalsize. The ex is the text
            // font's at the heading.
            let class_pt = eqtb.count(CountReg::CLASS_PT);
            let (normal_pt, normal_bls) = latex_size_pt(class_pt, LatexSize::Normal);
            let ex = fonts.ex_height(FontKey::styled(FontStyle::Roman, Scaled::from_pt_f64(normal_pt)));
            let ex_f = |f: f64| Scaled::from_sp((ex.sp() as f64 * f).round() as i32);
            let (pre_ex, post_ex, pt_size, heading_bls) = if cls_kind == 3 {
                // acmart sigplan: compact bold headings (`11pt` section, `10pt` subsection).
                match level {
                    1 => (1.8, 0.8, 11.0, 13.0),
                    _ => (1.4, 0.5, normal_pt, normal_bls),
                }
            } else {
                let (pre, post, sz) = match level {
                    1 => (3.5, 2.3, LatexSize::Large2),
                    2 => (3.25, 1.5, LatexSize::Large),
                    _ => (3.25, 1.5, LatexSize::Normal),
                };
                let (ps, hbls) = latex_size_pt(class_pt, sz);
                (pre, post, ps, hbls)
            };
            let post_glue = GlueSpec::new(ex_f(post_ex), ex_f(0.2), Scaled::ZERO);
            self.addvspace(GlueSpec::new(ex_f(pre_ex), ex_f(1.0), ex_f(0.2)), span);
            let sec_dest = format!(
                "sec:{}",
                number.as_deref().unwrap_or(title.as_str())
            );
            let bm_title = match number {
                Some(ref n) => format!("{n} {title}"),
                None => title.clone(),
            };
            if outline && level <= 2 {
                self.pending_outlines.push(OutlineEntry {
                    level,
                    title: bm_title,
                    dest: sec_dest.clone(),
                    page_index: 0,
                });
            }
            let heading_str = match number {
                Some(n) => format!("{n}\u{2003}{title}"),
                None => title,
            };
            self.emit_destination(sec_dest);
            self.typeset_standalone_block(
                &heading_str,
                FontKey::styled(FontStyle::Bold, Scaled::from_pt_f64(pt_size)),
                Scaled::from_pt_f64(heading_bls),
                false,
                eqtb,
                fonts,
                hyphen,
                span,
            );
            self.carryover.pending_vitems.push(VItem::Penalty(10_000));
            self.push_vertical_glue(post_glue, false, span);
            self.carryover.suppress_next_indent = true;
            self.try_ship_pages(eqtb, fonts, false);
    }

    /// article.cls's one-column abstract: `\small`, `\begin{center}{\bfseries
    /// \abstractname\vspace{-.5em}\vspace{\z@}}\end{center}`, then a `quotation` (margins
    /// `\leftmargini` on both sides, first lines indented by `\listparindent` = 1.5em).
    pub(in crate::engine) fn begin_standard_abstract(
        &mut self,
        eqtb: &mut Eqtb,
        fonts: &FontSystem,
        hyphen: &HyphenationDict,
        span: SourceSpan,
    ) {
        self.flush_paragraph(eqtb, fonts, hyphen);
        let class_pt = eqtb.count(CountReg::CLASS_PT);
        let pt = Scaled::from_pt_f64;
        let (normal_pt, _) = latex_size_pt(class_pt, LatexSize::Normal);
        let (small_pt, small_bls) = latex_size_pt(class_pt, LatexSize::Small);
        let (normal_t, small_t) = abstract_list_seps(class_pt);
        // TeX's 2.5em and 1.5em: n·em + em/2, truncated (scan_dimen with a fraction).
        let em_times = |q: Scaled, whole: i32| Scaled::from_sp(q.sp() * whole + q.sp() / 2);
        let normal_em = fonts.em_quad(FontKey::styled(FontStyle::Roman, pt(normal_pt)));
        let small_em = fonts.em_quad(FontKey::styled(FontStyle::Roman, pt(small_pt)));
        let left = em_times(normal_em, 2);
        let indent = em_times(small_em, 1);
        // center: \addvspace{\topsep+\partopsep} (normal size: \small has not run \@listi).
        self.addvspace(normal_t, span);
        let bold = FontKey::styled(FontStyle::Bold, pt(small_pt));
        self.typeset_standalone_block("Abstract", bold, pt(small_bls), true, eqtb, fonts, hyphen, span);
        // \vspace{-.5em}\vspace{\z@}: -.5em of the bold font, then zero skips, so that
        // \end{center}'s \addvspace adds its whole \topsep+\partopsep.
        let half_em = Scaled::from_sp(fonts.em_quad(bold).sp() / 2);
        self.push_vertical_glue(GlueSpec::fixed(-half_em), false, span);
        self.push_vertical_glue(GlueSpec::ZERO, false, span);
        self.addvspace(normal_t, span);
        // quotation: \addvspace with \small's list \topsep+\partopsep.
        self.addvspace(small_t, span);
        self.carryover.left_margin_extra = left;
        self.carryover.right_margin_extra = left;
        self.carryover.suppress_next_indent = false;
        let mut fk = eqtb.font();
        fk.size_sp = pt(small_pt);
        eqtb.set_font(fk, false);
        eqtb.set_skip(SkipReg::BASELINESKIP, GlueSpec::fixed(pt(small_bls)), false);
        eqtb.set_dimen(DimenReg::PARINDENT, indent, false);
    }

    /// amsthm's theorem head (`\@begintheorem`, plain/definition styles): \topsep above, the
    /// name and number in bold with bold spaces, a note in the normal font, a bold period and
    /// \thm@headsep (5pt plus 1pt minus 1pt). A proof (`\begin{proof}`): 6pt plus 6pt plus
    /// \partopsep above, an italic "Proof." and a normal space. Measured against pdflatex's
    /// \showlists.
    pub(in crate::engine) fn begin_theorem_like(
        &mut self,
        header: &str,
        proof: bool,
        eqtb: &mut Eqtb,
        fonts: &FontSystem,
        hyphen: &HyphenationDict,
        span: SourceSpan,
    ) {
        self.flush_paragraph(eqtb, fonts, hyphen);
        let class_pt = eqtb.count(CountReg::CLASS_PT);
        let cls_kind = eqtb.count(LAYOUT_CLASS_REG) & 0xFF;
        let (topsep, proof_sep) = theorem_seps(cls_kind, class_pt);
        self.addvspace(if proof { proof_sep } else { topsep }, span);
        self.carryover.suppress_next_indent = true;
        let size = eqtb.font().size_sp;
        let color = eqtb.color_rgba();
        if proof {
            // \item[\hskip\labelsep\itshape Proof.]: the label ends with \labelsep (.5em of
            // the normal font, set by the class), and the text follows it directly.
            let it = FontKey::styled(FontStyle::Italic, size);
            typeset_text_hitems(&mut self.hlist, header, it, color, span, fonts, true, Some(&*eqtb));
            let (normal_pt, _) = latex_size_pt(class_pt, LatexSize::Normal);
            let em = fonts.em_quad(FontKey::styled(FontStyle::Roman, Scaled::from_pt_f64(normal_pt)));
            self.hlist.push(HItem::Kern { width: Scaled::from_sp(em.sp() / 2), explicit: true });
            return;
        }
        let bold = FontKey::styled(FontStyle::Bold, size);
        let roman = FontKey::styled(FontStyle::Roman, size);
        // "Title N (note)." → bold "Title N", bold space, normal "(note)", bold ".".
        let head = header.strip_suffix('.').unwrap_or(header);
        let (name, note) = match (head.find(" ("), head.ends_with(')')) {
            (Some(p), true) => (&head[..p], Some(&head[p + 1..])),
            _ => (head, None),
        };
        typeset_text_hitems(&mut self.hlist, name, bold, color, span, fonts, true, Some(&*eqtb));
        if let Some(note) = note {
            self.hlist.push(HItem::Glue { spec: fonts.space_glue(bold), span });
            typeset_text_hitems(&mut self.hlist, note, roman, color, span, fonts, true, Some(&*eqtb));
        }
        typeset_text_hitems(&mut self.hlist, ".", bold, color, span, fonts, true, Some(&*eqtb));
        self.hlist.push(HItem::Glue {
            spec: GlueSpec::new(Scaled::from_pt_int(5), Scaled::ONE_PT, Scaled::ONE_PT),
            span,
        });
    }

    /// The end of a theorem or proof: amsthm's \qed (\hfill, 1em, \openbox) for proofs, then
    /// the list's \topsep (the proof's own 6pt plus 6pt plus \partopsep).
    pub(in crate::engine) fn end_theorem_like(
        &mut self,
        qed_box: bool,
        eqtb: &mut Eqtb,
        fonts: &FontSystem,
        hyphen: &HyphenationDict,
        span: SourceSpan,
    ) {
        let class_pt = eqtb.count(CountReg::CLASS_PT);
        let cls_kind = eqtb.count(LAYOUT_CLASS_REG) & 0xFF;
        let (topsep, proof_sep) = theorem_seps(cls_kind, class_pt);
        if qed_box {
            let color = eqtb.color_rgba();
            let em = fonts.em_quad(eqtb.font());
            let em_f = |f: f64| Scaled::from_sp((em.sp() as f64 * f).round() as i32);
            self.hlist.push(HItem::Penalty { penalty: 9999 });
            self.hlist.push(HItem::Penalty { penalty: 10_000 });
            self.hlist.push(HItem::Glue { spec: GlueSpec::hfill(), span });
            self.hlist.push(HItem::Glue { spec: GlueSpec::fixed(em), span });
            // \openbox: \hbox to.77778em{\hfil\vrule\vbox to.675em{\hrule width.6em\vfil
            // \hrule}\vrule\hfil}, rules 0.4pt.
            let w = em_f(0.77778);
            let h = em_f(0.675);
            let inner = em_f(0.6);
            let r = Scaled::from_pt_f64(0.4);
            let side = Scaled::from_sp((w.sp() - inner.sp() - 2 * r.sp()) / 2);
            let rule = |x: Scaled, top: Scaled, width: Scaled, height: Scaled| LayoutElement::Rule {
                x,
                top_y: top,
                width,
                height,
                color_rgba: color,
                span,
            };
            let qed = LayoutBox {
                width: w,
                height: h,
                depth: Scaled::ZERO,
                elements: vec![
                    rule(side, -h, r, h),
                    rule(side + r, -h, inner, r),
                    rule(side + r, -r, inner, r),
                    rule(side + r + inner, -h, r, h),
                ],
                span,
            };
            self.hlist.push(HItem::Box(qed));
        }
        self.flush_paragraph(eqtb, fonts, hyphen);
        self.addvspace(if qed_box { proof_sep } else { topsep }, span);
        self.try_ship_pages(eqtb, fonts, false);
    }

    /// Layout `\item` and `\bibitem` (`thebibliography` numeric `[1]`, manual `[Knuth84]`, and
    /// `natbib` author-year `\bibhang` hanging-indent items). Clamps `left_margin_extra` so an
    /// oversized label can never crush continuation lines to a 1-word or negative column width.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::engine) fn layout_list_item(
        &mut self,
        marker: &str,
        indent: Scaled,
        dest: Option<String>,
        eqtb: &mut Eqtb,
        fonts: &FontSystem,
        hyphen: &HyphenationDict,
        span: SourceSpan,
    ) {
        self.flush_paragraph(eqtb, fonts, hyphen);
        let is_bib_item = dest.as_deref().is_some_and(|d| d.starts_with("cite:"));
        let cls_kind = eqtb.count(LAYOUT_CLASS_REG) & 0xFF;
        // Measured from pdflatex: REVTeX (`cls_kind == 2`) and IEEEtran (`cls_kind == 1`) use
        // `\itemsep = 0pt` in `thebibliography`; standard classes/lists use a compact item gap.
        let vgap_pt = if is_bib_item && matches!(cls_kind, 1 | 2) {
            0.0
        } else {
            3.0
        };
        if vgap_pt > 0.0 {
            self.push_vertical_glue(GlueSpec::fixed(Scaled::from_pt_f64(vgap_pt)), true, span);
        }
        if let Some(dname) = dest {
            self.emit_destination(dname);
        }

        let hsize = eqtb.dimen(DimenReg::HSIZE);
        let avail = (hsize - self.carryover.right_margin_extra).max(Scaled::from_pt_f64(72.0));
        let max_bib_hang = Scaled::from_sp(avail.sp() / 4).max(Scaled::from_pt_f64(20.5556));

        // Legacy fallback check in case a caller passed a raw `[Author(Year)...]` marker.
        let legacy_natbib_ay = is_bib_item
            && marker.starts_with('[')
            && marker.ends_with(']')
            && marker.contains('(')
            && marker.contains(')');

        if is_bib_item && (marker.is_empty() || legacy_natbib_ay) {
            // `natbib.sty` author-year bibliography: flush-left first line, no `[...]` prefix,
            // continuation lines indented by `\bibhang` (default `1em`, or customized via `\setlength`).
            let cfg_hang = eqtb.skip(SkipReg::LATEX_BIBHANG).width;
            let bibhang = if cfg_hang.sp() > 0 {
                cfg_hang.min(max_bib_hang)
            } else {
                fonts.em_quad(eqtb.font()).min(max_bib_hang)
            };
            self.carryover.left_margin_extra = bibhang;
            self.carryover.suppress_next_indent = true;
            self.hlist.push(HItem::Kern {
                width: -bibhang,
                explicit: true,
            });
            return;
        }

        let left_margin = if is_bib_item {
            indent.clamp(Scaled::from_pt_f64(12.0), max_bib_hang)
        } else {
            indent.min((avail - Scaled::from_pt_f64(36.0)).max(Scaled::ZERO))
        };
        self.carryover.left_margin_extra = left_margin;
        self.carryover.suppress_next_indent = true;

        if marker.is_empty() {
            return;
        }
        let mbox = self.text_box(marker, eqtb.font(), eqtb.color_rgba(), span, fonts);
        let labelsep = Scaled::from_pt_f64(5.0);
        if mbox.width + labelsep <= left_margin {
            self.hlist.push(HItem::Kern {
                width: -(mbox.width + labelsep),
                explicit: true,
            });
            self.hlist.push(HItem::Box(mbox));
            self.hlist.push(HItem::Kern {
                width: labelsep,
                explicit: true,
            });
        } else {
            // Oversized manual label (`\bibitem[AlphaEtAl2026...]{k}` or `\item[Long term]`):
            // start flush at `x = 0` (`-left_margin`), draw the label + `\labelsep` inline on
            // line 1, and wrap continuation lines cleanly at `left_margin` (matching `pdflatex`).
            self.hlist.push(HItem::Kern {
                width: -left_margin,
                explicit: true,
            });
            self.hlist.push(HItem::Box(mbox));
            self.hlist.push(HItem::Kern {
                width: labelsep,
                explicit: true,
            });
        }
    }

    fn resolve_rich_inline_font(
        base_font: FontKey,
        style: ferritex_vm::vm::RichStyleKind,
        scale_permille: u16,
    ) -> FontKey {
        use ferritex_vm::vm::RichStyleKind;
        let size_sp = if scale_permille == 1000 {
            base_font.size_sp
        } else {
            Scaled::round_xn_over_d(base_font.size_sp.sp(), scale_permille as i64, 1000)
        };
        match style {
            RichStyleKind::Inherit => FontKey::styled(base_font.style, size_sp),
            RichStyleKind::Roman => FontKey::styled(FontStyle::Roman, size_sp),
            RichStyleKind::Bold => {
                let st = if matches!(base_font.style, FontStyle::Italic | FontStyle::BoldItalic) {
                    FontStyle::BoldItalic
                } else {
                    FontStyle::Bold
                };
                FontKey::styled(st, size_sp)
            }
            RichStyleKind::Italic => {
                let st = if matches!(base_font.style, FontStyle::Bold | FontStyle::BoldItalic) {
                    FontStyle::BoldItalic
                } else {
                    FontStyle::Italic
                };
                FontKey::styled(st, size_sp)
            }
            RichStyleKind::BoldItalic => FontKey::styled(FontStyle::BoldItalic, size_sp),
            RichStyleKind::Typewriter => FontKey::styled(FontStyle::Typewriter, size_sp),
            RichStyleKind::MathSym(ms) => FontKey::styled(ms, size_sp),
            RichStyleKind::Ts1(slot) => FontKey {
                style: FontStyle::Roman,
                size_sp,
                tfm_id: slot,
                expand_permille: 0,
            },
        }
    }

    fn scale_formula_to_size(
        formula: &ferritex_vm::MathFormula,
        target_size_sp: Scaled,
    ) -> ferritex_vm::MathFormula {
        let mut f = formula.clone();
        if f.env.fam_slots[0][0] == 0 {
            f.env.sizes = ferritex_vm::math_ast::latex_math_sizes(target_size_sp);
        }
        f
    }

    #[allow(clippy::too_many_arguments)]
    fn emit_thanks_footnote(
        &mut self,
        marker: &str,
        items: &[ferritex_vm::vm::TitleInline],
        fn_hsize: Scaled,
        eqtb: &mut Eqtb,
        fonts: &FontSystem,
        hyphen: &HyphenationDict,
        span: SourceSpan,
    ) {
        let class_pt = eqtb.count(CountReg::CLASS_PT);
        let fn_pt = match class_pt {
            11 => 9.0,
            12 => 10.0,
            _ => 8.0,
        };
        let fn_fk = FontKey::styled(FontStyle::Roman, Scaled::from_pt_f64(fn_pt));
        let mut fn_items: Vec<HItem> = Vec::new();
        if !marker.is_empty() {
            let sup_fk = FontKey::styled(FontStyle::Roman, Scaled::from_pt_f64(6.5));
            let mut mbox = self.text_box(marker, sup_fk, eqtb.color_rgba(), span, fonts);
            for el in &mut mbox.elements {
                if let LayoutElement::GlyphRun { baseline_y, .. } = el {
                    *baseline_y -= Scaled::from_pt_f64(2.8);
                }
            }
            let box_w = Scaled::from_pt_f64(14.4);
            let lead = (box_w - mbox.width).max(Scaled::from_pt_f64(4.0));
            fn_items.push(HItem::Kern {
                width: lead,
                explicit: true,
            });
            fn_items.push(HItem::Box(mbox));
        }

        let saved_hlist = core::mem::take(&mut self.hlist);
        let saved_run = core::mem::take(&mut self.char_run);
        let saved_run_font = self.char_run_font;
        self.hlist = fn_items;
        self.push_rich_inlines_to_current_hlist(
            items,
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
        let built_fn_items = core::mem::take(&mut self.hlist);
        self.hlist = saved_hlist;
        self.char_run = saved_run;
        self.char_run_font = saved_run_font;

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
        eqtb.set_skip(
            SkipReg::BASELINESKIP,
            GlueSpec::fixed(Scaled::from_pt_f64(fn_pt + 1.5)),
            false,
        );
        let fn_lines = break_paragraph_with_eqtb(
            &built_fn_items,
            &fn_params,
            Some(hyphen),
            Some(fonts),
            Some(eqtb),
        );
        eqtb.set_skip(SkipReg::BASELINESKIP, saved_bs, false);

        if !fn_lines.is_empty() {
            if self.carryover.pending_footnotes.is_empty() {
                self.carryover.footnote_height += Scaled::from_pt_f64(12.0);
            }
            for fl in fn_lines {
                self.carryover.footnote_height +=
                    (fl.height + fl.depth).max(Scaled::from_pt_f64(9.6));
                self.carryover.pending_footnotes.push(fl);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn push_rich_inlines_to_current_hlist(
        &mut self,
        inlines: &[ferritex_vm::vm::TitleInline],
        base_font: FontKey,
        uppercase_text: bool,
        in_hbox_mode: bool,
        fn_hsize: Scaled,
        eqtb: &mut Eqtb,
        fonts: &FontSystem,
        hyphen: &HyphenationDict,
        span: SourceSpan,
    ) {
        use ferritex_vm::vm::TitleInline;
        let default_color = eqtb.color_rgba();
        let mut cur_font = base_font;
        for item in inlines {
            match item {
                TitleInline::Text {
                    text,
                    style,
                    scale_permille,
                    color_rgba,
                } => {
                    let fk = Self::resolve_rich_inline_font(base_font, *style, *scale_permille);
                    cur_font = fk;
                    let col = color_rgba.unwrap_or(default_color);
                    if uppercase_text {
                        for ch in text.to_uppercase().chars() {
                            self.push_char_with_lig_kern(ch, fk, col, span, fonts);
                        }
                    } else {
                        for ch in text.chars() {
                            self.push_char_with_lig_kern(ch, fk, col, span, fonts);
                        }
                    }
                }
                TitleInline::Space { non_breaking } => {
                    self.flush_char_run(fonts);
                    let g = fonts.space_glue(base_font);
                    if *non_breaking {
                        self.hlist.push(HItem::Penalty { penalty: 10_000 });
                    }
                    self.hlist.push(HItem::Glue { spec: g, span });
                }
                TitleInline::HSkip { glue, em_permille } => {
                    self.flush_char_run(fonts);
                    let spec = if *em_permille != 0 {
                        let em = fonts.em_quad(base_font);
                        GlueSpec::fixed(Scaled::round_xn_over_d(
                            em.sp(),
                            *em_permille as i64,
                            1000,
                        ))
                    } else {
                        *glue
                    };
                    self.hlist.push(HItem::Glue { spec, span });
                }
                TitleInline::HKern { width } => {
                    self.flush_char_run(fonts);
                    self.hlist.push(HItem::Kern {
                        width: *width,
                        explicit: true,
                    });
                }
                TitleInline::ItalicCorrection => {
                    self.flush_char_run(fonts);
                    self.push_italic_correction(fonts);
                }
                TitleInline::MaybeItalicCorrection => {
                    self.flush_char_run(fonts);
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
                TitleInline::DiscretionaryHyphen => {
                    self.flush_char_run(fonts);
                    if let Some(hc) = ligkern::hyphen_char(cur_font, fonts) {
                        if fonts.tfm_for_key(cur_font).char_exists(hc) {
                            let gm = fonts.glyph(cur_font, hc);
                            self.hlist.push(HItem::Disc {
                                pre: vec![HItem::Glyph {
                                    ch: hc as char,
                                    tfm_code: hc,
                                    font: cur_font,
                                    width: gm.width,
                                    height: gm.height,
                                    depth: gm.depth,
                                    color_rgba: default_color,
                                    span,
                                    lig: None,
                                }],
                                post: Vec::new(),
                                replace_count: 0,
                            });
                        }
                    }
                }
                TitleInline::UnderscoreRule => {
                    self.flush_char_run(fonts);
                    let em = fonts.em_quad(cur_font);
                    let lead = Scaled::round_xn_over_d(em.sp(), 60, 1000);
                    let rw = Scaled::round_xn_over_d(em.sp(), 300, 1000);
                    let rh = Scaled::from_pt_f64(0.4);
                    self.hlist.push(HItem::Kern {
                        width: lead,
                        explicit: true,
                    });
                    self.hlist.push(HItem::Box(LayoutBox {
                        width: rw,
                        height: rh,
                        depth: Scaled::ZERO,
                        elements: vec![LayoutElement::Rule {
                            x: Scaled::ZERO,
                            top_y: -rh,
                            width: rw,
                            height: rh,
                            color_rgba: default_color,
                            span,
                        }],
                        span,
                    }));
                }
                TitleInline::LineBreak { extra_vspace } => {
                    self.flush_char_run(fonts);
                    if !in_hbox_mode {
                        self.hlist.push(HItem::Glue {
                            spec: GlueSpec::hfil(),
                            span,
                        });
                        self.hlist.push(HItem::Penalty { penalty: -10_000 });
                        if extra_vspace.sp() != 0 {
                            self.hlist.push(HItem::VAdjust {
                                glue: GlueSpec::fixed(*extra_vspace),
                                star: true,
                                span,
                            });
                        }
                    }
                }
                TitleInline::Math(formula) => {
                    self.flush_char_run(fonts);
                    let scaled = Self::scale_formula_to_size(formula, cur_font.size_sp);
                    if in_hbox_mode {
                        let mbox = layout_formula(&scaled, false, default_color, fonts, span);
                        self.hlist.push(HItem::Box(mbox));
                    } else {
                        let mitems = inline_math_items(&scaled, default_color, fonts, span);
                        self.hlist.extend(mitems);
                    }
                }
                TitleInline::Thanks { marker, items } => {
                    self.flush_char_run(fonts);
                    if !marker.is_empty() {
                        let sup_sz = Scaled::round_xn_over_d(base_font.size_sp.sp(), 680, 1000);
                        let shift = Scaled::round_xn_over_d(base_font.size_sp.sp(), 380, 1000);
                        let sup_fk = FontKey::styled(FontStyle::Roman, sup_sz);
                        let mut mbox =
                            self.text_box(marker, sup_fk, default_color, span, fonts);
                        for el in &mut mbox.elements {
                            if let LayoutElement::GlyphRun { baseline_y, .. } = el {
                                *baseline_y -= shift;
                            }
                        }
                        mbox.height += shift;
                        self.hlist.push(HItem::Box(mbox));
                    }
                    self.emit_thanks_footnote(
                        marker, items, fn_hsize, eqtb, fonts, hyphen, span,
                    );
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn typeset_rich_standalone_block(
        &mut self,
        inlines: &[ferritex_vm::vm::TitleInline],
        font: FontKey,
        baselineskip: Scaled,
        centered: bool,
        uppercase_text: bool,
        fn_hsize: Scaled,
        eqtb: &mut Eqtb,
        fonts: &FontSystem,
        hyphen: &HyphenationDict,
        span: SourceSpan,
    ) {
        if inlines.is_empty() {
            return;
        }
        let saved_font = eqtb.font();
        let saved_bs = eqtb.skip(SkipReg::BASELINESKIP);
        let saved_center = self.carryover.centering;
        let saved_noind = self.carryover.suppress_next_indent;

        eqtb.set_font(font, false);
        eqtb.set_skip(SkipReg::BASELINESKIP, GlueSpec::fixed(baselineskip), false);
        self.carryover.centering = centered;
        self.carryover.suppress_next_indent = true;

        self.push_rich_inlines_to_current_hlist(
            inlines,
            font,
            uppercase_text,
            false,
            fn_hsize,
            eqtb,
            fonts,
            hyphen,
            span,
        );
        self.flush_paragraph(eqtb, fonts, hyphen);

        self.carryover.centering = saved_center;
        self.carryover.suppress_next_indent = saved_noind;
        eqtb.set_font(saved_font, false);
        eqtb.set_skip(SkipReg::BASELINESKIP, saved_bs, false);
    }

    #[allow(clippy::too_many_arguments)]
    fn rich_inline_hbox(
        &mut self,
        inlines: &[ferritex_vm::vm::TitleInline],
        font: FontKey,
        fn_hsize: Scaled,
        eqtb: &mut Eqtb,
        fonts: &FontSystem,
        hyphen: &HyphenationDict,
        span: SourceSpan,
    ) -> LayoutBox {
        if inlines.is_empty() {
            return LayoutBox {
                width: Scaled::ZERO,
                height: Scaled::ZERO,
                depth: Scaled::ZERO,
                elements: Vec::new(),
                span,
            };
        }
        let saved_hlist = core::mem::take(&mut self.hlist);
        let saved_run = core::mem::take(&mut self.char_run);
        let saved_run_font = self.char_run_font;
        self.box_stack.push(OpenLayoutBox {
            kind: BoxKind::H,
            spec: BoxSpec::Natural,
            saved_hlist: Vec::new(),
            saved_vlist: None,
            saved_space_factor: 1000,
        });
        self.push_rich_inlines_to_current_hlist(
            inlines,
            font,
            false,
            true,
            fn_hsize,
            eqtb,
            fonts,
            hyphen,
            span,
        );
        self.flush_char_run(fonts);
        self.box_stack.pop();
        let items = core::mem::take(&mut self.hlist);
        self.hlist = saved_hlist;
        self.char_run = saved_run;
        self.char_run_font = saved_run_font;
        pack_hitems_natural(items, span)
    }

    #[allow(clippy::too_many_arguments)]
    fn typeset_revtex_centered_block(
        &mut self,
        inlines: &[ferritex_vm::vm::TitleInline],
        font: FontKey,
        baselineskip: Scaled,
        fn_hsize: Scaled,
        eqtb: &mut Eqtb,
        fonts: &FontSystem,
        hyphen: &HyphenationDict,
        span: SourceSpan,
    ) {
        if inlines.is_empty() {
            return;
        }
        let saved_font = eqtb.font();
        let saved_bs = eqtb.skip(SkipReg::BASELINESKIP);
        let saved_ls = eqtb.skip(SkipReg::LEFT_SKIP);
        let saved_rs = eqtb.skip(SkipReg::RIGHT_SKIP);
        let saved_pfs = eqtb.skip(SkipReg::PARFILL_SKIP);
        let saved_tol = eqtb.count(CountReg::TOLERANCE);
        let saved_center = self.carryover.centering;
        let saved_noind = self.carryover.suppress_next_indent;

        let hsize = eqtb.dimen(DimenReg::HSIZE);
        let flush_stretch = Scaled::round_xn_over_d(hsize.sp().max(1), 300, 1000);
        let flush_glue = GlueSpec::new(Scaled::ZERO, flush_stretch, Scaled::ZERO);

        eqtb.set_font(font, false);
        eqtb.set_skip(SkipReg::BASELINESKIP, GlueSpec::fixed(baselineskip), false);
        eqtb.set_skip(SkipReg::LEFT_SKIP, flush_glue, false);
        eqtb.set_skip(SkipReg::RIGHT_SKIP, flush_glue, false);
        eqtb.set_skip(SkipReg::PARFILL_SKIP, GlueSpec::ZERO, false);
        eqtb.set_count(CountReg::TOLERANCE, 9999, false);
        self.carryover.centering = false;
        self.carryover.suppress_next_indent = true;

        self.push_rich_inlines_to_current_hlist(
            inlines,
            font,
            false,
            false,
            fn_hsize,
            eqtb,
            fonts,
            hyphen,
            span,
        );
        self.flush_paragraph(eqtb, fonts, hyphen);

        self.carryover.centering = saved_center;
        self.carryover.suppress_next_indent = saved_noind;
        eqtb.set_count(CountReg::TOLERANCE, saved_tol, false);
        eqtb.set_skip(SkipReg::PARFILL_SKIP, saved_pfs, false);
        eqtb.set_skip(SkipReg::RIGHT_SKIP, saved_rs, false);
        eqtb.set_skip(SkipReg::LEFT_SKIP, saved_ls, false);
        eqtb.set_skip(SkipReg::BASELINESKIP, saved_bs, false);
        eqtb.set_font(saved_font, false);
    }

    /// article.cls's `\@maketitle`: `\null\vskip 2em`, a `center` environment with
    /// `{\LARGE title\par}\vskip 1.5em`, the authors in `\large` tabulars (`\and` between
    /// them: `\hskip 1em plus .17fil`), `\vskip 1em{\large date}`, then `\vskip 1.5em`.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::engine) fn layout_maketitle(
        &mut self,
        title: &str,
        author: &str,
        date: &str,
        rich_title: &[ferritex_vm::vm::TitleInline],
        rich_author: &ferritex_vm::vm::AuthorBlock,
        rich_date: &[ferritex_vm::vm::TitleInline],
        fn_hsize: Scaled,
        eqtb: &mut Eqtb,
        fonts: &FontSystem,
        hyphen: &HyphenationDict,
        span: SourceSpan,
    ) {
        use ferritex_vm::vm::{RichStyleKind, TitleInline};
        let _ = (title, author);
        let class_pt = eqtb.count(CountReg::CLASS_PT);
        let pt = Scaled::from_pt_f64;
        let cls_flags = eqtb.count(LAYOUT_CLASS_REG);
        let cls_kind = cls_flags & 0xFF;
        if cls_kind == 2 {
            // APS REVTeX (`revtex4`, `revtex4-1`, `revtex4-2`, measured from `aps4-1.rtx` + pdfTeX `\showbox`):
            // Title (`12pt/14pt` Bold centered at `\topskip`) -> Authors (`10pt/12.5pt` Roman centered with `0.3\hsize`
            // flushglue, `11.5pt` above) -> `(Collaboration)` (`1.5pt` above) -> Deduplicated affiliations (`9pt/10.5pt`
            // Italic centered, `3.5pt` above first numbered affiliation) -> `(Dated: ...)` (`9pt/10.5pt` Roman) ->
            // Deferred abstract (`400pt` centered block, `1em` indent) -> `19.5pt` post-abstract glue before columns.
            let preprint = (cls_flags & (1 << 10)) != 0 || class_pt == 12;
            let (title_pt, title_bls) = if preprint { (14.4, 18.0) } else { (12.0, 14.0) };
            let (au_pt, au_bls) = if preprint { (12.0, 14.5) } else { (10.0, 12.5) };
            let (aff_pt, aff_bls) = if preprint { (10.95, 13.5) } else { (9.0, 10.5) };

            if !rich_title.is_empty() {
                self.typeset_rich_standalone_block(
                    rich_title,
                    FontKey::styled(FontStyle::Bold, pt(title_pt)),
                    pt(title_bls),
                    true,
                    false,
                    fn_hsize,
                    eqtb,
                    fonts,
                    hyphen,
                    span,
                );
            }
            for col in &rich_author.columns {
                let mut saw_affil = false;
                for (ri, row) in col.iter().enumerate() {
                    if row.items.is_empty() {
                        continue;
                    }
                    if !row.is_affiliation {
                        let pre_g = if ri == 0 { pt(11.5) } else { pt(1.5) };
                        self.push_vertical_glue(GlueSpec::fixed(pre_g), false, span);
                        self.typeset_revtex_centered_block(
                            &row.items,
                            FontKey::styled(FontStyle::Roman, pt(au_pt)),
                            pt(au_bls),
                            fn_hsize,
                            eqtb,
                            fonts,
                            hyphen,
                            span,
                        );
                    } else {
                        if !saw_affil {
                            saw_affil = true;
                            if matches!(row.items.first(), Some(TitleInline::Math(_))) {
                                self.push_vertical_glue(GlueSpec::fixed(pt(3.5)), false, span);
                            }
                        }
                        self.typeset_revtex_centered_block(
                            &row.items,
                            FontKey::styled(FontStyle::Italic, pt(aff_pt)),
                            pt(aff_bls),
                            fn_hsize,
                            eqtb,
                            fonts,
                            hyphen,
                            span,
                        );
                    }
                }
            }
            if !rich_date.is_empty() {
                let trimmed_d = date.trim();
                let already_wrapped =
                    trimmed_d.starts_with('(') || trimmed_d.starts_with("Dated:");
                let mut dated_inlines = Vec::with_capacity(rich_date.len() + 4);
                if !already_wrapped {
                    dated_inlines.push(TitleInline::Text {
                        text: String::from("(Dated:"),
                        style: RichStyleKind::Inherit,
                        scale_permille: 1000,
                        color_rgba: None,
                    });
                    dated_inlines.push(TitleInline::Space {
                        non_breaking: false,
                    });
                }
                dated_inlines.extend(rich_date.iter().cloned());
                if !already_wrapped {
                    dated_inlines.push(TitleInline::Text {
                        text: String::from(")"),
                        style: RichStyleKind::Inherit,
                        scale_permille: 1000,
                        color_rgba: None,
                    });
                }
                self.typeset_rich_standalone_block(
                    &dated_inlines,
                    FontKey::styled(FontStyle::Roman, pt(aff_pt)),
                    pt(aff_bls),
                    true,
                    false,
                    fn_hsize,
                    eqtb,
                    fonts,
                    hyphen,
                    span,
                );
            }
            if !self.deferred_abstract_vitems.is_empty() {
                let abs_items = core::mem::take(&mut self.deferred_abstract_vitems);
                self.push_vertical_glue(GlueSpec::fixed(pt(5.0)), false, span);
                if preprint {
                    self.typeset_standalone_block(
                        "Abstract",
                        FontKey::styled(FontStyle::Roman, pt(12.0)),
                        pt(14.0),
                        true,
                        eqtb,
                        fonts,
                        hyphen,
                        span,
                    );
                    self.push_vertical_glue(GlueSpec::fixed(pt(4.0)), false, span);
                }
                self.carryover.pending_vitems.extend(abs_items);
                self.recompute_carryover_totals();
                self.push_vertical_glue(GlueSpec::fixed(pt(19.5)), false, span);
            } else {
                self.push_vertical_glue(GlueSpec::fixed(pt(14.0)), false, span);
            }
            return;
        }
        if cls_kind == 5 {
            // amsart.cls \@maketitle (measured from pdflatex):
            // 25pt top glue, 10pt Bold UPPERCASE centered title (keeping math intact!), 20pt glue,
            // 8pt Roman UPPERCASE centered authors, addresses deferred to \end{document}.
            if !self.carryover.has_boxes_on_page {
                if !self.in_spanning_header {
                    let top = eqtb.skip(SkipReg::TOPSKIP).width;
                    self.push_vertical_glue(GlueSpec::fixed(top), false, span);
                }
                self.carryover.has_boxes_on_page = true;
                self.carryover.prev_depth = Scaled::ZERO;
                eqtb.set_dimen(DimenReg::PREV_DEPTH, Scaled::ZERO, false);
            }
            self.push_vertical_glue(GlueSpec::fixed(pt(25.0)), false, span);
            let (normal_pt, normal_bls) = match class_pt {
                11 => (11.0, 13.0),
                12 => (12.0, 14.0),
                _ => (10.0, 12.0),
            };
            if !rich_title.is_empty() {
                self.typeset_rich_standalone_block(
                    rich_title,
                    FontKey::styled(FontStyle::Bold, pt(normal_pt)),
                    pt(normal_bls),
                    true,
                    true,
                    fn_hsize,
                    eqtb,
                    fonts,
                    hyphen,
                    span,
                );
            }
            let mut name_runs: Vec<Vec<TitleInline>> = Vec::new();
            for col in &rich_author.columns {
                for row in col {
                    if row.is_affiliation {
                        let t = row.plain_text.trim();
                        if !t.is_empty()
                            && !self
                                .carryover
                                .deferred_end_addresses
                                .iter()
                                .any(|existing| existing == t)
                        {
                            self.carryover.deferred_end_addresses.push(t.to_string());
                        }
                    } else if !row.items.is_empty() {
                        name_runs.push(row.items.clone());
                    }
                }
            }
            if !name_runs.is_empty() {
                self.push_vertical_glue(GlueSpec::fixed(pt(20.0)), false, span);
                let mut combined_auth: Vec<TitleInline> = Vec::new();
                let n = name_runs.len();
                for (i, run) in name_runs.into_iter().enumerate() {
                    if i > 0 {
                        let sep = if n == 2 {
                            " AND "
                        } else if i + 1 == n {
                            ", AND "
                        } else {
                            ", "
                        };
                        for ch in sep.chars() {
                            if ch == ' ' {
                                combined_auth.push(TitleInline::Space {
                                    non_breaking: false,
                                });
                            } else {
                                combined_auth.push(TitleInline::Text {
                                    text: ch.to_string(),
                                    style: RichStyleKind::Inherit,
                                    scale_permille: 1000,
                                    color_rgba: None,
                                });
                            }
                        }
                    }
                    combined_auth.extend(run);
                }
                self.typeset_rich_standalone_block(
                    &combined_auth,
                    FontKey::styled(FontStyle::Roman, pt(8.0)),
                    pt(10.0),
                    true,
                    true,
                    fn_hsize,
                    eqtb,
                    fonts,
                    hyphen,
                    span,
                );
            }
            let post_glue = if !self.deferred_abstract_vitems.is_empty() {
                pt(8.0)
            } else {
                pt(22.0)
            };
            self.push_vertical_glue(GlueSpec::fixed(post_glue), false, span);
            return;
        }
        if cls_kind == 6 {
            // llncs.cls \@maketitle (measured from pdflatex):
            // 14.4pt Bold centered title at \topskip, 22.76pt glue, 10pt authors, 10pt glue, 9pt institutes, 10pt glue.
            if !self.carryover.has_boxes_on_page {
                if !self.in_spanning_header {
                    let top = eqtb.skip(SkipReg::TOPSKIP).width;
                    self.push_vertical_glue(GlueSpec::fixed(top), false, span);
                }
                self.carryover.has_boxes_on_page = true;
                self.carryover.prev_depth = Scaled::ZERO;
                eqtb.set_dimen(DimenReg::PREV_DEPTH, Scaled::ZERO, false);
            }
            if !rich_title.is_empty() {
                self.typeset_rich_standalone_block(
                    rich_title,
                    FontKey::styled(FontStyle::Bold, pt(14.4)),
                    pt(17.28),
                    true,
                    false,
                    fn_hsize,
                    eqtb,
                    fonts,
                    hyphen,
                    span,
                );
            }
            let mut name_runs: Vec<Vec<TitleInline>> = Vec::new();
            let mut inst_runs: Vec<Vec<TitleInline>> = Vec::new();
            for col in &rich_author.columns {
                for row in col {
                    if row.items.is_empty() {
                        continue;
                    }
                    if row.is_affiliation {
                        inst_runs.push(row.items.clone());
                    } else {
                        name_runs.push(row.items.clone());
                    }
                }
            }
            if !name_runs.is_empty() {
                self.push_vertical_glue(GlueSpec::fixed(pt(22.76)), false, span);
                let mut combined_names: Vec<TitleInline> = Vec::new();
                for (i, run) in name_runs.into_iter().enumerate() {
                    if i > 0 {
                        combined_names.push(TitleInline::Space {
                            non_breaking: false,
                        });
                        combined_names.push(TitleInline::Text {
                            text: String::from("\u{00B7}"),
                            style: RichStyleKind::Inherit,
                            scale_permille: 1000,
                            color_rgba: None,
                        });
                        combined_names.push(TitleInline::Space {
                            non_breaking: false,
                        });
                    }
                    combined_names.extend(run);
                }
                self.typeset_rich_standalone_block(
                    &combined_names,
                    FontKey::styled(FontStyle::Roman, pt(10.0)),
                    pt(12.0),
                    true,
                    false,
                    fn_hsize,
                    eqtb,
                    fonts,
                    hyphen,
                    span,
                );
            }
            if !inst_runs.is_empty() {
                self.push_vertical_glue(GlueSpec::fixed(pt(10.0)), false, span);
                for inst in &inst_runs {
                    self.typeset_rich_standalone_block(
                        inst,
                        FontKey::styled(FontStyle::Roman, pt(9.0)),
                        pt(11.0),
                        true,
                        false,
                        fn_hsize,
                        eqtb,
                        fonts,
                        hyphen,
                        span,
                    );
                }
            }
            self.push_vertical_glue(GlueSpec::fixed(pt(10.0)), false, span);
            return;
        }
        let (normal_pt, normal_bls) = latex_size_pt(class_pt, LatexSize::Normal);
        let (large_pt, large_bls) = if cls_kind == 1 {
            (11.0, 13.2)
        } else {
            latex_size_pt(class_pt, LatexSize::Large)
        };
        let (title_pt, title_bls) = if cls_kind == 1 {
            (24.0, 28.0)
        } else {
            latex_size_pt(class_pt, LatexSize::Large3)
        };
        let normal_em = fonts.em_quad(FontKey::styled(FontStyle::Roman, pt(normal_pt)));
        let em_f = |f: f64| Scaled::from_sp((normal_em.sp() as f64 * f).round() as i32);
        // \topsep + \partopsep (size10/11/12.clo), added around the center environment.
        let topsep = match class_pt {
            11 => 9.0 + 3.0,
            12 => 10.0 + 3.0,
            _ => 8.0 + 2.0,
        };

        // \null on the (new) page: an empty box, so \topskip glue goes above it.
        if !self.carryover.has_boxes_on_page {
            // On the page \null gets \topskip glue; in \twocolumn[...]'s \vbox it does not.
            if !self.in_spanning_header {
                let top = eqtb.skip(SkipReg::TOPSKIP).width;
                self.push_vertical_glue(GlueSpec::fixed(top), false, span);
            }
            self.carryover.has_boxes_on_page = true;
            self.carryover.prev_depth = Scaled::ZERO;
            eqtb.set_dimen(DimenReg::PREV_DEPTH, Scaled::ZERO, false);
        }
        // \vskip 2em; the center environment's \addvspace{\topsep+\partopsep} adds nothing
        // after it, since 2em is larger. IEEEtran \@maketitle uses 8pt top glue and 10pt pre-author glue.
        let top_title_glue = if cls_kind == 1 {
            pt(8.0)
        } else {
            em_f(2.0).max(pt(topsep))
        };
        self.push_vertical_glue(GlueSpec::fixed(top_title_glue), false, span);

        if !rich_title.is_empty() {
            self.typeset_rich_standalone_block(
                rich_title,
                FontKey::styled(FontStyle::Roman, pt(title_pt)),
                pt(title_bls),
                true,
                false,
                fn_hsize,
                eqtb,
                fonts,
                hyphen,
                span,
            );
        }
        let pre_author_glue = if cls_kind == 1 { pt(10.0) } else { em_f(1.5) };
        self.push_vertical_glue(GlueSpec::fixed(pre_author_glue), false, span);

        // Authors: one tabular[t]{c} per \and-separated name, rows from \\ (zero
        // \baselineskip inside, so rows are struts of .7/.3 \baselineskip stacked).
        let large_key = FontKey::styled(FontStyle::Roman, pt(large_pt));
        let large_it = FontKey::styled(FontStyle::Italic, pt(large_pt));
        let strut_h = pt(large_bls * 0.7);
        let strut_d = pt(large_bls * 0.3);
        let tabcolsep = pt(6.0);
        let mut columns: Vec<(Scaled, Vec<(LayoutBox, Scaled, Scaled)>)> = Vec::new();
        for col in &rich_author.columns {
            let mut rows = Vec::new();
            let mut w = Scaled::ZERO;
            for row in col {
                let key = if row.is_affiliation {
                    large_it
                } else {
                    large_key
                };
                let b = self.rich_inline_hbox(
                    &row.items, key, fn_hsize, eqtb, fonts, hyphen, span,
                );
                w = w.max(b.width);
                let (h, d) = (b.height.max(strut_h), b.depth.max(strut_d));
                rows.push((b, h, d));
            }
            if rows.is_empty() || rows.iter().all(|r| r.0.width.sp() == 0) {
                continue;
            }
            columns.push((w + tabcolsep + tabcolsep, rows));
        }
        if !columns.is_empty() {
            let avail = eqtb.dimen(DimenReg::HSIZE)
                - self.carryover.left_margin_extra
                - self.carryover.right_margin_extra;
            let gap = fonts.em_quad(large_key);
            // Lines of tabulars, broken between them where the line would overflow.
            let mut lines: Vec<Vec<usize>> = vec![Vec::new()];
            let mut used = Scaled::ZERO;
            for (i, (w, _)) in columns.iter().enumerate() {
                let cur = lines.last_mut().unwrap();
                let need = if cur.is_empty() { *w } else { used + gap + *w };
                if !cur.is_empty() && need > avail {
                    lines.push(vec![i]);
                    used = *w;
                } else {
                    cur.push(i);
                    used = need;
                }
            }
            let saved_bs = eqtb.skip(SkipReg::BASELINESKIP);
            let saved_ls = eqtb.skip(SkipReg::LINESKIP);
            eqtb.set_skip(SkipReg::BASELINESKIP, GlueSpec::fixed(pt(large_bls)), false);
            eqtb.set_skip(SkipReg::LINESKIP, GlueSpec::fixed(Scaled::from_sp(fonts.em_quad(large_key).sp() / 2)), false);
            for line in lines {
                let natural: Scaled = line.iter().fold(Scaled::ZERO, |a, &i| a + columns[i].0)
                    + Scaled::from_sp(gap.sp() * (line.len() as i32 - 1));
                // Leftover space: \leftskip and \rightskip 1fil each, .17fil per \and.
                let extra = (avail - natural).max(Scaled::ZERO).sp() as f64;
                let fils = 2.0 + 0.17 * (line.len() as f64 - 1.0);
                let side = Scaled::from_sp((extra / fils).round() as i32);
                let between = gap + Scaled::from_sp((extra * 0.17 / fils).round() as i32);
                let mut elements = Vec::new();
                let mut x = side;
                let mut height = Scaled::ZERO;
                let mut depth = Scaled::ZERO;
                for (k, &i) in line.iter().enumerate() {
                    if k > 0 {
                        x += between;
                    }
                    let (w, rows) = &columns[i];
                    let mut y = Scaled::ZERO;
                    for (r, (b, h, _)) in rows.iter().enumerate() {
                        if r > 0 {
                            y += rows[r - 1].2 + *h;
                        }
                        let bx = x + Scaled::from_sp((w.sp() - b.width.sp()) / 2);
                        blit_box(&mut elements, b, bx, y);
                    }
                    height = height.max(rows[0].1);
                    depth = depth.max(y + rows.last().unwrap().2);
                    x += *w;
                }
                self.append_line_to_vlist(
                    BrokenLine {
                        width: avail,
                        height,
                        depth,
                        left_offset: self.carryover.left_margin_extra,
                        elements,
                        vadjusts: Vec::new(),
                        footnotes: Vec::new(),
                        span,
                    },
                    eqtb,
                );
            }
            eqtb.set_skip(SkipReg::BASELINESKIP, saved_bs, false);
            eqtb.set_skip(SkipReg::LINESKIP, saved_ls, false);
        }

        // \vskip 1em {\large \@date}: the paragraph ends at \end{center}, outside the group,
        // so its lines use the normal \baselineskip.
        let standard = eqtb.count(CountReg::STANDARD_CLASS) != 0;
        let cls_kind = eqtb.count(LAYOUT_CLASS_REG) & 0xFF;
        if standard || !date.trim().is_empty() || !rich_date.is_empty() {
            self.push_vertical_glue(GlueSpec::fixed(em_f(1.0)), false, span);
            if !rich_date.is_empty() {
                self.typeset_rich_standalone_block(
                    rich_date,
                    large_key,
                    pt(normal_bls),
                    true,
                    false,
                    fn_hsize,
                    eqtb,
                    fonts,
                    hyphen,
                    span,
                );
            }
            // \end{center}: \addvspace{\topsep+\partopsep}; then \par\vskip 1.5em.
            self.push_vertical_glue(GlueSpec::fixed(pt(topsep)), false, span);
            self.push_vertical_glue(GlueSpec::fixed(em_f(1.5)), false, span);
        } else if cls_kind == 1 {
            // IEEEtran.cls \@maketitle: post-author spacer (`41.85pt`, measured from pdfTeX \showoutput).
            self.push_vertical_glue(GlueSpec::fixed(pt(41.85)), false, span);
        } else {
            self.push_vertical_glue(GlueSpec::fixed(pt(12.0)), false, span);
        }
    }
}

/// `\topsep + \partopsep` at normal size and in `\small`'s first-level lists
/// (size10/11/12.clo), as used around article.cls's abstract.
pub(in crate::engine) fn abstract_list_seps(class_pt: i32) -> (GlueSpec, GlueSpec) {
    let g = |w: f64, st: f64, sh: f64| {
        GlueSpec::new(Scaled::from_pt_f64(w), Scaled::from_pt_f64(st), Scaled::from_pt_f64(sh))
    };
    match class_pt {
        11 => (g(12.0, 4.0, 6.0), g(9.0, 3.0, 3.0)),
        12 => (g(13.0, 6.0, 8.0), g(12.0, 5.0, 7.0)),
        _ => (g(10.0, 3.0, 5.0), g(6.0, 3.0, 3.0)),
    }
}

/// amsthm's spacing around theorems (\topsep at normal size; `amsart.cls`: `.5\baselineskip`,
/// `llncs.cls`: `7pt`) and proofs (\topsep 6pt plus 6pt, plus \partopsep), per class & size.
pub(in crate::engine) fn theorem_seps(cls_kind: i32, class_pt: i32) -> (GlueSpec, GlueSpec) {
    let g = |w: f64, st: f64, sh: f64| {
        GlueSpec::new(Scaled::from_pt_f64(w), Scaled::from_pt_f64(st), Scaled::from_pt_f64(sh))
    };
    match cls_kind {
        5 => {
            let bls = match class_pt {
                11 => 13.0,
                12 => 14.0,
                _ => 12.0,
            };
            let t = g(0.5 * bls, 0.2 * bls, 0.2 * bls);
            (t, g(6.0, 6.0, 0.0))
        }
        6 => (g(7.0, 2.0, 4.0), g(7.0, 2.0, 4.0)),
        _ => match class_pt {
            11 => (g(9.0, 3.0, 5.0), g(9.0, 7.0, 1.0)),
            12 => (g(10.0, 4.0, 6.0), g(9.0, 8.0, 2.0)),
            _ => (g(8.0, 2.0, 4.0), g(8.0, 7.0, 1.0)),
        },
    }
}

/// Float separation skips (`\floatsep`, `\textfloatsep`, `\intextsep`), measured from
/// pdflatex (`size10/11/12.clo`, `IEEEtran.cls`, `acmart.cls`).
pub(in crate::engine) fn class_float_seps(cls_kind: i32, class_pt: i32) -> (GlueSpec, GlueSpec, GlueSpec) {
    let g = |w: f64, st: f64, sh: f64| {
        GlueSpec::new(Scaled::from_pt_f64(w), Scaled::from_pt_f64(st), Scaled::from_pt_f64(sh))
    };
    match cls_kind {
        1 => (g(10.2, 2.4, 2.4), g(18.6, 2.4, 4.8), g(10.2, 2.4, 2.4)),
        3 => (g(12.0, 6.0, 4.0), g(15.0, 8.0, 5.0), g(12.0, 6.0, 4.0)),
        _ if class_pt == 12 => (g(12.0, 2.0, 4.0), g(20.0, 2.0, 4.0), g(14.0, 4.0, 4.0)),
        _ => (g(12.0, 2.0, 2.0), g(20.0, 2.0, 4.0), g(12.0, 2.0, 2.0)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ferritex_vfs::MemoryVfs;

    #[test]
    fn rich_maketitle_typesets_math_fonts_thanks_and_matches_cold_incrementally() {
        let vfs = MemoryVfs::new();
        vfs.insert_file(
            "mymacros.sty",
            &br#"\ProvidesPackage{mymacros}
\newcommand{\myfield}{\mathbf{R}}
\newcommand{\grantname}{ERC-2026}
"#[..],
        );

        let make_doc = |body_word: &str| {
            format!(
                r#"\documentclass[10pt]{{article}}
\usepackage{{mymacros}}
\title{{Bounds on $\alpha^2 \in \myfield$ via \textbf{{Bold}} and \textit{{Italic}} \texttt{{Code}}}}
\author{{Alice Smith\thanks{{Supported by \grantname.}}\\Dept.\ of $\myfield^n$ \and Bob Jones}}
\date{{December $2^5$, 2026}}
\begin{{document}}
\maketitle
\section{{Introduction}}
First page paragraph with {body_word} text.
\newpage
Second page paragraph.
\end{{document}}
"#
            )
        };

        let v1 = make_doc("initial");
        let v2 = make_doc("updated");

        let mut engine = IncrementalEngine::new(&vfs);
        let cold1 = engine.compile_cold(v1.as_bytes(), &vfs);
        let errs: Vec<_> = cold1
            .diagnostics
            .iter()
            .filter(|d| d.severity == ferritex_vm::Severity::Error)
            .collect();
        assert!(errs.is_empty(), "errors: {errs:?}");
        assert_eq!(engine.pages().len(), 2);

        let p1 = &engine.pages()[0];
        let runs: Vec<(&str, FontStyle)> = p1
            .elements
            .iter()
            .filter_map(|e| match e {
                LayoutElement::GlyphRun { text, font, .. } => Some((text.as_str(), font.style)),
                _ => None,
            })
            .collect();
        // Title bold, italic, typewriter, math alpha, and thanks footnote text must all appear
        // without literal `$` signs!
        assert!(
            !runs.iter().any(|(t, _)| t.contains('$')),
            "literal $ leaked into glyphs: {runs:?}"
        );
        assert!(runs.iter().any(|&(t, s)| t.contains("Bold") && s == FontStyle::Bold));
        assert!(runs.iter().any(|&(t, s)| t.contains("Italic") && s == FontStyle::Italic));
        assert!(runs.iter().any(|&(t, s)| t.contains("Code") && s == FontStyle::Typewriter));
        assert!(runs.iter().any(|&(_, s)| s == FontStyle::MathItalic));
        assert!(runs.iter().any(|(t, _)| t.contains("ERC-2026")));

        // Incremental edit on page 1 must equal cold compile page-for-page!
        let _inc = engine.compile_incremental(v2.as_bytes(), &vfs);
        let mut oracle = IncrementalEngine::new(&vfs);
        oracle.compile_cold(v2.as_bytes(), &vfs);
        assert_eq!(engine.pages().len(), oracle.pages().len());
        for (a, b) in engine.pages().iter().zip(oracle.pages().iter()) {
            assert_eq!(a.content_hash, b.content_hash);
        }
    }

    #[test]
    fn amsart_maketitle_uppercases_text_while_keeping_math_intact() {
        let vfs = MemoryVfs::new();
        let src = br#"\documentclass{amsart}
\title{Bounds on $\alpha^2$ via \textbf{Bold} Methods}
\author{Alice $\beta$ Smith}
\begin{document}
\maketitle
Body.
\end{document}
"#;
        let mut engine = IncrementalEngine::new(&vfs);
        let res = engine.compile_cold(src, &vfs);
        let errs: Vec<_> = res
            .diagnostics
            .iter()
            .filter(|d| d.severity == ferritex_vm::Severity::Error)
            .collect();
        assert!(errs.is_empty(), "errors: {errs:?}");
        let p1 = &engine.pages()[0];
        let all_text: String = p1
            .elements
            .iter()
            .filter_map(|e| match e {
                LayoutElement::GlyphRun { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join(" ");
        assert!(all_text.contains("BOUNDS"), "all_text={all_text}");
        assert!(all_text.contains("METHODS"), "all_text={all_text}");
        assert!(all_text.contains("ALICE"), "all_text={all_text}");
        assert!(!all_text.contains('$'), "all_text={all_text}");
        // Math italic alpha & beta remain math glyphs (not uppercased into text).
        let math_it_count = p1
            .elements
            .iter()
            .filter(|e| matches!(e, LayoutElement::GlyphRun { font, .. } if font.style == FontStyle::MathItalic))
            .count();
        assert!(math_it_count >= 2, "expected math italic glyphs for alpha and beta");
    }

    #[test]
    fn revtex_abstract_before_title_deduplicates_affiliations_and_flows_twocolumn_on_page1() {
        let vfs = MemoryVfs::new();
        let make_doc = |extra_v: &str| {
            let mut body = String::new();
            for p in 1..=8 {
                body.push_str(&format!(
                    "Paragraph {p}: charged-current single pion production is an important process in few-GeV \
neutrino-nucleus interactions across multiple detector targets and kinematic phase-space bins, where muon \
momentum, muon angle, pion angle, and opening angle distributions constrain resonance and final-state models.\n\n"
                ));
            }
            format!(
                r#"\documentclass[reprint,aps,prd,floatfix,superscriptaddress]{{revtex4-1}}
\begin{{document}}
\author{{R.~Acciarri}}\affiliation{{Fermi National Accelerator Lab}}
\author{{C.~Adams}}\affiliation{{Yale University}}
\author{{J.~Asaadi}}\affiliation{{University of Texas at Arlington}}
\author{{B.~Baller}}\affiliation{{Fermi National Accelerator Lab}}
\author{{F.~Cavanna}}\affiliation{{Fermi National Accelerator Lab}}\affiliation{{Yale University}}
\author{{T.~Yang}}\email{{tjyang@fnal.gov}}\affiliation{{Fermi National Accelerator Lab}}
\author{{G.P.~Zeller}}\affiliation{{Fermi National Accelerator Lab}}
\collaboration{{The ArgoNeuT Collaboration}}\noaffiliation
\begin{{abstract}}
We report on the first cross section measurement of charged-current pion production on argon.
\end{{abstract}}
\title{{First measurement of the cross section for $\nu_\mu$ pion production on argon}}
\date{{December 3, 2026}}
\maketitle
\maketitle
\section{{Introduction}}
Precision neutrino cross section measurements are crucial in order to characterize interactions.
{extra_v}
{body}
\clearpage
Second page continuation text for incremental checkpoint verification.
\end{{document}}
"#
            )
        };

        let doc1 = make_doc("\\vspace{1mm}");
        let mut engine = IncrementalEngine::new(&vfs);
        let res = engine.compile_cold(doc1.as_bytes(), &vfs);
        let errs: Vec<_> = res
            .diagnostics
            .iter()
            .filter(|d| d.severity == ferritex_vm::Severity::Error)
            .collect();
        assert!(errs.is_empty(), "errors: {errs:?}");
        assert!(engine.pages().len() >= 2);

        let p1 = &engine.pages()[0];
        let mut glyphs: Vec<(Scaled, Scaled, &str, FontStyle)> = Vec::new();
        for el in &p1.elements {
            if let LayoutElement::GlyphRun {
                x,
                baseline_y,
                text,
                font,
                ..
            } = el
            {
                glyphs.push((*x, *baseline_y, text.as_str(), font.style));
            }
        }

        // Title appears exactly once (duplicate `\maketitle` suppressed).
        let title_hits: Vec<_> = glyphs
            .iter()
            .filter(|&&(_, _, t, s)| t.contains("measurement") && s == FontStyle::Bold)
            .collect();
        assert_eq!(title_hits.len(), 1, "expected single bold title run, got {title_hits:?}");

        // `Fermi` appears in italic affiliation exactly once despite 5 authors sharing it!
        let fermi_italic_hits: Vec<_> = glyphs
            .iter()
            .filter(|&&(_, _, t, s)| t.contains("Fermi") && s == FontStyle::Italic)
            .collect();
        assert_eq!(
            fermi_italic_hits.len(),
            1,
            "expected deduplicated Fermi affiliation once, got {fermi_italic_hits:?}"
        );
        let yale_italic_hits: Vec<_> = glyphs
            .iter()
            .filter(|&&(_, _, t, s)| t.contains("Yale") && s == FontStyle::Italic)
            .collect();
        assert_eq!(
            yale_italic_hits.len(),
            1,
            "expected deduplicated Yale affiliation once, got {yale_italic_hits:?}"
        );

        // Verify canonical REVTeX top-to-bottom vertical order on page 1:
        // Title -> Authors -> `(The ArgoNeuT Collaboration)` -> Affiliations (1, 2, 3) -> `(Dated: ...)` -> Abstract -> `I. INTRODUCTION` -> `* tjyang@fnal.gov`!
        let y_of = |needle: &str| -> Scaled {
            glyphs
                .iter()
                .find(|&&(_, _, t, _)| t.contains(needle))
                .unwrap_or_else(|| panic!("missing `{needle}` on page 1 in {glyphs:?}"))
                .1
        };
        let y_title = title_hits[0].1;
        let y_author = y_of("Acciarri");
        let y_collab = y_of("ArgoNeuT");
        let y_aff1 = fermi_italic_hits[0].1;
        let y_aff2 = yale_italic_hits[0].1;
        let y_aff3 = y_of("Arlington");
        let y_dated = y_of("(Dated:");
        let y_abs = y_of("charged-current");
        let y_intro = y_of("INTRODUCTION");
        let y_email = y_of("tjyang@fnal.gov");

        assert!(y_title < y_author, "title before authors: {y_title:?} vs {y_author:?}");
        assert!(y_author < y_collab, "authors before collaboration: {y_author:?} vs {y_collab:?}");
        assert!(y_collab < y_aff1, "collaboration before affil 1: {y_collab:?} vs {y_aff1:?}");
        assert!(y_aff1 < y_aff2 && y_aff2 < y_aff3, "affiliations ordered 1 < 2 < 3");
        assert!(y_aff3 < y_dated, "affiliations before Dated: {y_aff3:?} vs {y_dated:?}");
        assert!(y_dated < y_abs, "Dated before abstract: {y_dated:?} vs {y_abs:?}");
        assert!(y_abs < y_intro, "abstract before I. INTRODUCTION on page 1: {y_abs:?} vs {y_intro:?}");
        assert!(y_intro < y_email, "email footnote at bottom of column 1: {y_intro:?} vs {y_email:?}");

        // Verify two-column body text starts on page 1 (`x < 140pt` for col 1, `x > 300pt` for col 2).
        let body_col1 = glyphs
            .iter()
            .any(|&(x, y, _, _)| y >= y_intro && y < y_email && x < Scaled::from_pt_int(140));
        let body_col2 = glyphs
            .iter()
            .any(|&(x, y, _, _)| y >= y_abs + Scaled::from_pt_int(30) && x > Scaled::from_pt_int(300));
        assert!(body_col1 && body_col2, "expected two-column body on page 1 (col1={body_col1}, col2={body_col2})");

        // Incremental edit on page 1 AND page 2 must match cold compile bit-for-bit!
        let doc2 = make_doc("\\vspace{5mm}");
        let _inc = engine.compile_incremental(doc2.as_bytes(), &vfs);
        let mut oracle = IncrementalEngine::new(&vfs);
        oracle.compile_cold(doc2.as_bytes(), &vfs);
        assert_eq!(engine.pages().len(), oracle.pages().len());
        for (i, (a, b)) in engine.pages().iter().zip(oracle.pages().iter()).enumerate() {
            assert_eq!(a.content_hash, b.content_hash, "page {} hash mismatch!", i + 1);
        }
    }

    #[test]
    fn revtex_supports_title_before_abstract_and_abstract_after_maketitle_fallback() {
        let vfs = MemoryVfs::new();

        // Case 1: `\title` -> `\author`/`\affiliation` -> `\begin{abstract}` (with leading blank line) -> `\maketitle`.
        let standard_order = br#"\documentclass[twocolumn,aps,prb,superscriptaddress]{revtex4-2}
\begin{document}
\title{Metastable Ising Magnetism in Plateaus}
\author{L. Edwards}
\affiliation{Cardiff University}
\affiliation{ISIS Facility}
\author{S. R. Giblin}
\affiliation{Cardiff University}
\date{December 3, 2026}
\begin{abstract}

Short-range magnetic correlations define commensurate plateaus.

\end{abstract}
\maketitle
\section{Introduction}
Two-column introduction paragraph on page one.
\end{document}
"#;
        let mut eng1 = IncrementalEngine::new(&vfs);
        let r1 = eng1.compile_cold(standard_order, &vfs);
        assert!(
            r1.diagnostics
                .iter()
                .all(|d| d.severity != ferritex_vm::Severity::Error),
            "diags: {:?}",
            r1.diagnostics
        );
        assert_eq!(eng1.pages().len(), 1);
        let p1_text: String = eng1.pages()[0]
            .elements
            .iter()
            .filter_map(|e| match e {
                LayoutElement::GlyphRun { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join(" ");
        assert!(p1_text.contains("Metastable"), "p1_text={p1_text}");
        assert!(p1_text.contains("commensurate"), "abstract missing: {p1_text}");
        assert!(p1_text.contains("INTRODUCTION"), "section missing on p1: {p1_text}");

        // Case 2: Non-standard fallback where `\begin{abstract}` is placed AFTER `\maketitle`.
        let post_maketitle = br#"\documentclass[reprint,aps,prd]{revtex4-2}
\begin{document}
\title{Post-Maketitle Abstract Fallback}
\author{A. Author}
\affiliation{Institute of Physics}
\maketitle
\begin{abstract}
Fallback abstract placed after maketitle still renders cleanly.
\end{abstract}
\section{Introduction}
Body text after fallback abstract.
\end{document}
"#;
        let mut eng2 = IncrementalEngine::new(&vfs);
        let r2 = eng2.compile_cold(post_maketitle, &vfs);
        assert!(
            r2.diagnostics
                .iter()
                .all(|d| d.severity != ferritex_vm::Severity::Error),
            "diags: {:?}",
            r2.diagnostics
        );
        assert_eq!(eng2.pages().len(), 1);
        let p2_text: String = eng2.pages()[0]
            .elements
            .iter()
            .filter_map(|e| match e {
                LayoutElement::GlyphRun { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join(" ");
        assert!(
            p2_text.contains("Fallback") && p2_text.contains("cleanly"),
            "post-maketitle abstract vanished: {p2_text}"
        );
        assert!(p2_text.contains("INTRODUCTION"), "p2_text={p2_text}");
    }
}
