//! LaTeX blocks set by the engine: section headings, abstracts, theorems and `\maketitle`.

use super::*;

const CONF_CLS_NEURIPS: i32 = 20;
const CONF_CLS_ARXIV_STY: i32 = 21;
const CONF_CLS_INTERSPEECH: i32 = 22;
const CONF_CLS_SPCONF: i32 = 23;
const CONF_CLS_ACL: i32 = 24;
const CONF_CLS_ICML: i32 = 25;
const CONF_FLAG_PREPRINT: i32 = 1 << 20;
const CONF_FLAG_LOCATA_HDR: i32 = 1 << 21;

impl StomachBuilder {
    pub(in crate::engine) fn find_named_or_styled_font(
        fonts: &FontSystem,
        candidates: &[&str],
        fallback_style: FontStyle,
        size: Scaled,
    ) -> FontKey {
        for &cand in candidates {
            if let Some(pos) = fonts.slots().iter().position(|d| d.tfm_name == cand) {
                return FontKey {
                    style: fallback_style,
                    size_sp: size,
                    tfm_id: pos as u16,
                    expand_permille: 0,
                };
            }
        }
        FontKey::styled(fallback_style, size)
    }

    #[allow(clippy::too_many_arguments)]
    fn has_rich_heading_content(inlines: &[ferritex_vm::vm::TitleInline]) -> bool {
        use ferritex_vm::vm::{RichStyleKind, TitleInline};
        inlines.iter().any(|it| match it {
            TitleInline::Text {
                style,
                scale_permille,
                color_rgba,
                ..
            } => *style != RichStyleKind::Inherit || *scale_permille != 1000 || color_rgba.is_some(),
            TitleInline::Space { non_breaking } => *non_breaking,
            TitleInline::DiscretionaryHyphen
            | TitleInline::ItalicCorrection
            | TitleInline::MaybeItalicCorrection => false,
            TitleInline::Math(_)
            | TitleInline::HSkip { .. }
            | TitleInline::HKern { .. }
            | TitleInline::UnderscoreRule
            | TitleInline::LineBreak { .. }
            | TitleInline::Thanks { .. } => true,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn typeset_section_heading_block(
        &mut self,
        prefix_opt: Option<&str>,
        fallback_heading_str: &str,
        rich_title: &[ferritex_vm::vm::TitleInline],
        font: FontKey,
        baselineskip: Scaled,
        centered: bool,
        uppercase_text: bool,
        eqtb: &mut Eqtb,
        fonts: &FontSystem,
        hyphen: &HyphenationDict,
        span: SourceSpan,
    ) {
        use ferritex_vm::vm::{RichStyleKind, TitleInline};
        if Self::has_rich_heading_content(rich_title) {
            let mut full_inlines = Vec::with_capacity(rich_title.len() + 3);
            if let Some(pref) = prefix_opt {
                if let Some(core) = pref.strip_suffix('\u{2003}') {
                    if !core.is_empty() {
                        full_inlines.push(TitleInline::Text {
                            text: core.to_string(),
                            style: RichStyleKind::Inherit,
                            scale_permille: 1000,
                            color_rgba: None,
                        });
                    }
                    full_inlines.push(TitleInline::HSkip {
                        glue: GlueSpec::ZERO,
                        em_permille: 1000,
                    });
                } else {
                    let trimmed = pref.trim_end_matches(' ');
                    let n_spaces = pref.len() - trimmed.len();
                    if !trimmed.is_empty() {
                        full_inlines.push(TitleInline::Text {
                            text: trimmed.to_string(),
                            style: RichStyleKind::Inherit,
                            scale_permille: 1000,
                            color_rgba: None,
                        });
                    }
                    for _ in 0..n_spaces {
                        full_inlines.push(TitleInline::Space { non_breaking: false });
                    }
                }
            }
            full_inlines.extend_from_slice(rich_title);
            self.typeset_rich_standalone_block(
                &full_inlines,
                font,
                baselineskip,
                centered,
                uppercase_text,
                eqtb.dimen(DimenReg::HSIZE),
                eqtb,
                fonts,
                hyphen,
                span,
            );
        } else {
            self.typeset_standalone_block(
                fallback_heading_str,
                font,
                baselineskip,
                centered,
                eqtb,
                fonts,
                hyphen,
                span,
            );
        }
    }

    /// `\section` & co. as article.cls's `\@startsection` (`outline`: add a bookmark).
    #[allow(clippy::too_many_arguments)]
    pub(in crate::engine) fn layout_section_heading(
        &mut self,
        level: u8,
        number: Option<String>,
        title: String,
        rich_title: &[ferritex_vm::vm::TitleInline],
        outline: bool,
        eqtb: &mut Eqtb,
        fonts: &FontSystem,
        hyphen: &HyphenationDict,
        span: SourceSpan,
    ) {
            self.flush_paragraph(eqtb, fonts, hyphen);
            if number.is_none() && title.trim().is_empty() && rich_title.is_empty() {
                // Empty `\section*{}` (e.g. RSC template `\section*{}\vspace{-1cm}`):
                // emit an empty heading box (placed at `\topskip`, setting `has_boxes_on_page` so a
                // following negative `\vspace{-1cm}` is honored) plus post-heading glue.
                self.append_line_to_vlist(
                    BrokenLine {
                        width: Scaled::ZERO,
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
                self.push_vertical_glue(
                    GlueSpec::fixed(Scaled::from_pt_f64(6.0)),
                    false,
                    span,
                );
                self.carryover.suppress_next_indent = true;
                return;
            }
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
                    // IEEEtran.cls / ieeeconf.cls exact skips:
                    // conference mode (`1.5ex + 1.5ex - 0.5ex` before, `0.7ex + {1.0|0.5}ex` after);
                    // journal mode (`3.0ex`/`3.5ex + 1.5ex - 1.5ex` before, `0.7ex + {1.0|0.5}ex` after).
                    let is_conf = (eqtb.count(SECTION_STYLE_REG) & (1 << 8)) != 0;
                    if is_conf {
                        if level == 1 {
                            (
                                GlueSpec::new(ex_f(1.5), ex_f(1.5), ex_f(0.5)),
                                GlueSpec::new(ex_f(0.7), ex_f(1.0), Scaled::ZERO),
                            )
                        } else {
                            (
                                GlueSpec::new(ex_f(1.5), ex_f(1.5), ex_f(0.5)),
                                GlueSpec::new(ex_f(0.7), ex_f(0.5), Scaled::ZERO),
                            )
                        }
                    } else {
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
                    }
                } else {
                    (
                        GlueSpec::new(ex_f(2.6), ex_f(0.8), ex_f(0.2)),
                        GlueSpec::new(ex_f(1.2), ex_f(0.2), Scaled::ZERO),
                    )
                };
                self.addvspace(pre_glue, span);
                let sec_dest = format!("sec:{}", number.as_deref().unwrap_or(title.as_str()));
                let (prefix_opt, heading_str, h_style, centered, upper) = match (level, number.as_deref()) {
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
                        let pref = format!("{rom}. ");
                        let full = format!("{pref}{}", title.to_uppercase());
                        (Some(pref), full, st, true, true)
                    }
                    (1, None) => {
                        let st = if cls_kind == 2 {
                            FontStyle::Bold
                        } else {
                            FontStyle::Roman
                        };
                        (None, title.to_uppercase(), st, true, true)
                    }
                    (2, Some(n_str)) => {
                        let letter = if let Some((_, r)) = n_str.rsplit_once('-') {
                            r.to_string()
                        } else {
                            let sub_n = n_str
                                .rsplit_once('.')
                                .and_then(|(_, r)| r.parse::<usize>().ok())
                                .unwrap_or(1);
                            if (1..=26).contains(&sub_n) {
                                ((b'A' + (sub_n - 1) as u8) as char).to_string()
                            } else {
                                sub_n.to_string()
                            }
                        };
                        let (st, cen) = if cls_kind == 1 {
                            (FontStyle::Italic, false)
                        } else {
                            (FontStyle::Bold, true)
                        };
                        let pref = format!("{letter}. ");
                        let full = format!("{pref}{title}");
                        (Some(pref), full, st, cen, false)
                    }
                    (_, Some(n_str)) => {
                        let pref = if cls_kind == 1 {
                            let digits: String = n_str
                                .chars()
                                .rev()
                                .take_while(|c| c.is_ascii_digit())
                                .collect::<String>()
                                .chars()
                                .rev()
                                .collect();
                            if !digits.is_empty() {
                                format!("{digits}) ")
                            } else {
                                format!("{n_str}. ")
                            }
                        } else {
                            format!("{n_str}. ")
                        };
                        let full = format!("{pref}{title}");
                        (Some(pref), full, FontStyle::Italic, false, false)
                    }
                    _ => (None, title.clone(), FontStyle::Italic, false, false),
                };
                if outline && level <= 2 {
                    self.pending_outlines.push(OutlineEntry {
                        level,
                        title: heading_str.clone(),
                        dest: sec_dest.clone(),
                        page_index: 0,
                    });
                }
                self.typeset_section_heading_block(
                    prefix_opt.as_deref(),
                    &heading_str,
                    rich_title,
                    FontKey::styled(h_style, Scaled::from_pt_f64(normal_pt)),
                    Scaled::from_pt_f64(normal_bls),
                    centered,
                    upper,
                    eqtb,
                    fonts,
                    hyphen,
                    span,
                );
                self.emit_destination(sec_dest);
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
                    let pref_opt = number.as_ref().map(|n| format!("{n}. "));
                    self.typeset_section_heading_block(
                        pref_opt.as_deref(),
                        &bm_title,
                        rich_title,
                        FontKey::styled(FontStyle::Roman, Scaled::from_pt_f64(normal_pt)),
                        Scaled::from_pt_f64(bls),
                        true,
                        false,
                        eqtb,
                        fonts,
                        hyphen,
                        span,
                    );
                    self.emit_destination(sec_dest);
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
                    let needs_dot =
                        !trimmed.ends_with('.') && !trimmed.ends_with('?') && !trimmed.ends_with('!');
                    if Self::has_rich_heading_content(rich_title) {
                        self.push_rich_inlines_to_current_hlist(
                            rich_title,
                            head_fk,
                            false,
                            false,
                            eqtb.dimen(DimenReg::HSIZE),
                            eqtb,
                            fonts,
                            hyphen,
                            span,
                        );
                        if needs_dot {
                            self.push_char_with_lig_kern('.', head_fk, color, span, fonts);
                        }
                        self.flush_char_run(fonts);
                    } else {
                        let head_txt = if needs_dot {
                            format!("{trimmed}.")
                        } else {
                            trimmed.to_string()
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
                    }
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
                    if Self::has_rich_heading_content(rich_title) {
                        if let Some(ref n) = number {
                            typeset_text_hitems(
                                &mut self.hlist,
                                n,
                                run_fk,
                                eqtb.color_rgba(),
                                span,
                                fonts,
                                true,
                                Some(&*eqtb),
                            );
                            self.hlist.push(HItem::Glue {
                                spec: fonts.space_glue(run_fk),
                                span,
                            });
                        }
                        self.push_rich_inlines_to_current_hlist(
                            rich_title,
                            run_fk,
                            false,
                            false,
                            eqtb.dimen(DimenReg::HSIZE),
                            eqtb,
                            fonts,
                            hyphen,
                            span,
                        );
                        self.flush_char_run(fonts);
                    } else {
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
                    }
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
                let pref_opt = number.as_ref().map(|n| format!("{n}\u{2003}"));
                let heading_str = match number {
                    Some(n) => format!("{n}\u{2003}{title}"),
                    None => title,
                };
                self.typeset_section_heading_block(
                    pref_opt.as_deref(),
                    &heading_str,
                    rich_title,
                    FontKey::styled(FontStyle::Bold, pt(pt_sz)),
                    pt(h_bls),
                    false,
                    false,
                    eqtb,
                    fonts,
                    hyphen,
                    span,
                );
                self.emit_destination(sec_dest);
                self.carryover.pending_vitems.push(VItem::Penalty(10_000));
                self.push_vertical_glue(post_glue, false, span);
                self.carryover.suppress_next_indent = true;
                self.try_ship_pages(eqtb, fonts, false);
                return;
            }
            if (CONF_CLS_NEURIPS..=CONF_CLS_ICML).contains(&cls_kind) {
                self.layout_conf_style_section_heading(
                    cls_kind, level, number, title, rich_title, outline, eqtb, fonts, hyphen, span,
                );
                return;
            }
            if matches!(cls_kind, 7 | 8 | 9 | 10 | 12 | 26) {
                let pt = Scaled::from_pt_f64;
                let class_pt = eqtb.count(CountReg::CLASS_PT);
                let twocol = eqtb.count(CountReg::COLUMN_COUNT) >= 2;
                let sec_dest = format!("sec:{}", number.as_deref().unwrap_or(title.as_str()));
                let (pre_glue, post_glue, f_style, pt_sz, h_bls, pref_opt, heading_str, upper, suppress_indent) =
                    match cls_kind {
                        7 | 8 | 9 => {
                            // `elsarticle.cls`: `10pt / 12pt`, `1. Title` (bold) / `1.1. Title` (italic),
                            // `\@afterindenttrue` (first paragraph IS indented!).
                            let pref = number.as_ref().map(|n| format!("{n}.  "));
                            let h_str = match number {
                                Some(ref n) => format!("{n}.  {title}"),
                                None => title.clone(),
                            };
                            let (pre, post, st) = if level == 1 {
                                (
                                    GlueSpec::new(pt(12.0), pt(3.0), pt(2.0)),
                                    GlueSpec::new(pt(6.0), pt(1.0), Scaled::ZERO),
                                    FontStyle::Bold,
                                )
                            } else {
                                (
                                    GlueSpec::new(pt(10.0), pt(2.0), pt(2.0)),
                                    GlueSpec::new(pt(4.0), pt(1.0), Scaled::ZERO),
                                    FontStyle::Italic,
                                )
                            };
                            (pre, post, st, 10.0, 12.0, pref, h_str, false, false)
                        }
                        10 => {
                            // `mn2e.cls` (lines 608-650): `9pt / 11pt`, `\section` `-24pt +-12/-1` / `6pt`
                            // uppercase bold (`1  INTRODUCTION`, or `APPENDIX A:  TITLE` in appendix),
                            // `\subsection` `-18pt +-9/-1` / `6pt` mixed-case bold (`2.1  Title`),
                            // `\subsubsection` `-18pt +-9/-1` / `6pt` italic.
                            let is_up = level == 1;
                            let disp_t = if is_up {
                                title.to_uppercase()
                            } else {
                                title.clone()
                            };
                            let pref = number.as_ref().map(|n| {
                                if in_appendix && level == 1 {
                                    format!("APPENDIX {n}: ")
                                } else {
                                    format!("{n}\u{2003}")
                                }
                            });
                            let h_str = match number {
                                Some(ref n) if in_appendix && level == 1 => {
                                    format!("APPENDIX {n}: {disp_t}")
                                }
                                Some(ref n) => format!("{n}\u{2003}{disp_t}"),
                                None => disp_t,
                            };
                            let (pre, post, st) = if level == 1 {
                                (
                                    GlueSpec::new(pt(24.0), pt(12.0), pt(1.0)),
                                    GlueSpec::fixed(pt(6.0)),
                                    FontStyle::Bold,
                                )
                            } else if level == 2 {
                                (
                                    GlueSpec::new(pt(18.0), pt(9.0), pt(1.0)),
                                    GlueSpec::fixed(pt(6.0)),
                                    FontStyle::Bold,
                                )
                            } else {
                                (
                                    GlueSpec::new(pt(18.0), pt(9.0), pt(1.0)),
                                    GlueSpec::fixed(pt(6.0)),
                                    FontStyle::Italic,
                                )
                            };
                            (pre, post, st, 9.0, 11.0, pref, h_str, is_up, true)
                        }
                        12 => {
                            // `iopart.cls`: `12pt / 16pt` (or `10pt / 12pt`), `1. Introduction` (bold),
                            // `2.1. Subsection` (italic).
                            let (nsz, nbls) = if class_pt >= 12 {
                                (12.0, 16.0)
                            } else {
                                (10.0, 12.0)
                            };
                            let pref = number.as_ref().map(|n| format!("{n}.  "));
                            let h_str = match number {
                                Some(ref n) => format!("{n}.  {title}"),
                                None => title.clone(),
                            };
                            let (pre, post, st) = if level == 1 {
                                (
                                    GlueSpec::new(pt(18.0), pt(4.0), pt(4.0)),
                                    GlueSpec::new(pt(9.0), pt(2.0), Scaled::ZERO),
                                    FontStyle::Bold,
                                )
                            } else {
                                (
                                    GlueSpec::new(pt(13.0), pt(3.0), pt(2.0)),
                                    GlueSpec::new(pt(6.0), pt(1.0), Scaled::ZERO),
                                    FontStyle::Italic,
                                )
                            };
                            (pre, post, st, nsz, nbls, pref, h_str, false, true)
                        }
                        _ => {
                            // `achemso.cls` (`cls_kind == 26`): single-spaced bold headings (`14.4pt` in 2-col, `17.28pt` in 1-col).
                            let pref = number.as_ref().map(|n| format!("{n}\u{2003}"));
                            let h_str = match number {
                                Some(ref n) => format!("{n}\u{2003}{title}"),
                                None => title.clone(),
                            };
                            let (pre, post, sz, bls) = match (twocol, level) {
                                (true, 1) => (
                                    GlueSpec::new(pt(15.0), pt(4.0), pt(2.0)),
                                    GlueSpec::new(pt(6.0), pt(1.0), Scaled::ZERO),
                                    14.4,
                                    17.0,
                                ),
                                (true, _) => (
                                    GlueSpec::new(pt(12.0), pt(3.0), pt(2.0)),
                                    GlueSpec::new(pt(4.0), pt(1.0), Scaled::ZERO),
                                    12.0,
                                    14.5,
                                ),
                                (false, 1) => (
                                    GlueSpec::new(pt(22.0), pt(5.0), pt(3.0)),
                                    GlueSpec::new(pt(10.0), pt(2.0), Scaled::ZERO),
                                    17.28,
                                    21.0,
                                ),
                                (false, _) => (
                                    GlueSpec::new(pt(18.0), pt(4.0), pt(2.0)),
                                    GlueSpec::new(pt(8.0), pt(2.0), Scaled::ZERO),
                                    14.4,
                                    18.0,
                                ),
                            };
                            (pre, post, FontStyle::Bold, sz, bls, pref, h_str, false, true)
                        }
                    };
                if outline && level <= 2 {
                    self.pending_outlines.push(OutlineEntry {
                        level,
                        title: heading_str.clone(),
                        dest: sec_dest.clone(),
                        page_index: 0,
                    });
                }
                self.addvspace(pre_glue, span);
                self.emit_destination(sec_dest);
                self.typeset_section_heading_block(
                    pref_opt.as_deref(),
                    &heading_str,
                    rich_title,
                    FontKey::styled(f_style, pt(pt_sz)),
                    pt(h_bls),
                    false,
                    upper,
                    eqtb,
                    fonts,
                    hyphen,
                    span,
                );
                self.carryover.pending_vitems.push(VItem::Penalty(10_000));
                self.push_vertical_glue(post_glue, false, span);
                self.carryover.suppress_next_indent = suppress_indent;
                self.try_ship_pages(eqtb, fonts, false);
                return;
            }
            if cls_kind == 3 {
                let cls_flags = eqtb.count(LAYOUT_CLASS_REG);
                let class_pt = eqtb.count(CountReg::CLASS_PT);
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

                if (cls_flags & LAYOUT_FLAG_SIG_ALTERNATE) != 0 {
                    // `sig-alternate` / `sig-alternate-05-2015` (measured from `pdflatex`):
                    // `\section`: `12pt/14pt` Times Bold (`ptmb7t`), `10pt +4/-2` above, `4pt` below,
                    // numbered `1. INTRODUCTION` (uppercase), unnumbered preserves `title` casing
                    // (`ABSTRACT`, `CCS Concepts`, `Keywords`, `Acknowledgments`, `References`).
                    if level >= 4 {
                        self.addvspace(GlueSpec::new(pt(6.0), pt(2.0), pt(1.0)), span);
                        self.emit_destination(sec_dest);
                        self.carryover.suppress_next_indent = false;
                        let run_fk = FontKey::styled(FontStyle::Italic, pt(9.0));
                        let trimmed = title.trim();
                        let htxt = if trimmed.ends_with('.') || trimmed.ends_with('?') || trimmed.ends_with('!') {
                            trimmed.to_string()
                        } else {
                            format!("{trimmed}.")
                        };
                        typeset_text_hitems(
                            &mut self.hlist,
                            &htxt,
                            run_fk,
                            eqtb.color_rgba(),
                            span,
                            fonts,
                            true,
                            Some(&*eqtb),
                        );
                        self.hlist.push(HItem::Glue {
                            spec: GlueSpec::fixed(pt(5.0)),
                            span,
                        });
                        return;
                    }
                    let (pre_g, post_g, h_fk, h_bls, pref_opt, heading_str, upper) = match level {
                        1 => {
                            let fk = Self::find_named_or_styled_font(
                                fonts,
                                &["ptmb7t", "cmbx12"],
                                FontStyle::Bold,
                                pt(12.0),
                            );
                            let is_up = number.is_some();
                            let pref = number.as_ref().map(|n| format!("{n}. "));
                            let hstr = match number {
                                Some(n) => format!("{n}. {}", title.to_uppercase()),
                                None => title,
                            };
                            (
                                GlueSpec::new(pt(10.0), pt(4.0), pt(2.0)),
                                GlueSpec::fixed(pt(4.0)),
                                fk,
                                pt(14.0),
                                pref,
                                hstr,
                                is_up,
                            )
                        }
                        2 => {
                            let fk = Self::find_named_or_styled_font(
                                fonts,
                                &["ptmb7t", "cmbx12"],
                                FontStyle::Bold,
                                pt(12.0),
                            );
                            let pref = number.as_ref().map(|n| format!("{n} "));
                            let hstr = match number {
                                Some(n) => format!("{n} {title}"),
                                None => title,
                            };
                            (
                                GlueSpec::new(pt(8.0), pt(2.0), pt(1.0)),
                                GlueSpec::fixed(pt(3.0)),
                                fk,
                                pt(14.0),
                                pref,
                                hstr,
                                false,
                            )
                        }
                        _ => {
                            let fk = FontKey::styled(FontStyle::Italic, pt(11.0));
                            let pref = number.as_ref().map(|n| format!("{n} "));
                            let hstr = match number {
                                Some(n) => format!("{n} {title}"),
                                None => title,
                            };
                            (
                                GlueSpec::new(pt(6.0), pt(2.0), pt(1.0)),
                                GlueSpec::fixed(pt(2.0)),
                                fk,
                                pt(13.0),
                                pref,
                                hstr,
                                false,
                            )
                        }
                    };
                    self.addvspace(pre_g, span);
                    self.emit_destination(sec_dest);
                    self.typeset_section_heading_block(
                        pref_opt.as_deref(),
                        &heading_str,
                        rich_title,
                        h_fk,
                        h_bls,
                        false,
                        upper,
                        eqtb,
                        fonts,
                        hyphen,
                        span,
                    );
                    self.carryover.pending_vitems.push(VItem::Penalty(10_000));
                    self.push_vertical_glue(post_g, false, span);
                    self.carryover.suppress_next_indent = true;
                    self.try_ship_pages(eqtb, fonts, false);
                    return;
                }

                // `acmart` / `aamas` (`acmart.cls` lines 3260–3318):
                // `\section` & `\subsection`: `-.75\baselineskip +-` above, `.25\baselineskip` below;
                // `\subsubsection` & `\paragraph`: `-.5\baselineskip` above, `-3.5pt` run-in (except `sigplan` level 3).
                let is_sigconf = (cls_flags & LAYOUT_FLAG_ACM_SIGCONF) != 0;
                let is_journal = (cls_flags & LAYOUT_FLAG_ACM_JOURNAL) != 0;
                let is_large = (cls_flags & LAYOUT_FLAG_ACM_LARGE) != 0;
                let is_sigplan = !is_sigconf && !is_journal;
                let is_manuscript = is_journal && !is_large && class_pt == 9;
                let (normal_pt, normal_bls) = if is_manuscript {
                    (9.0, 13.75)
                } else if class_pt == 9 {
                    (9.0, 11.0)
                } else {
                    (10.0, 12.0)
                };

                if level >= 4 || (level == 3 && !is_sigplan) {
                    self.addvspace(
                        GlueSpec::new(pt(0.5 * normal_bls), pt(2.0), pt(0.2)),
                        span,
                    );
                    self.emit_destination(sec_dest);
                    self.carryover.suppress_next_indent = level == 3;
                    let run_fk = if level == 3 {
                        Self::find_named_or_styled_font(
                            fonts,
                            &["LinBiolinumTI-tlf-ot1"],
                            FontStyle::Italic,
                            pt(normal_pt),
                        )
                    } else if is_sigplan {
                        FontKey::styled(FontStyle::BoldItalic, pt(normal_pt))
                    } else {
                        FontKey::styled(FontStyle::Italic, pt(normal_pt))
                    };
                    let trimmed = title.trim();
                    let punctuated = if trimmed.ends_with('.') || trimmed.ends_with('?') || trimmed.ends_with('!') {
                        trimmed.to_string()
                    } else {
                        format!("{trimmed}.")
                    };
                    let color = eqtb.color_rgba();
                    if level == 3 {
                        if let Some(ref n) = number {
                            typeset_text_hitems(
                                &mut self.hlist,
                                n,
                                run_fk,
                                color,
                                span,
                                fonts,
                                true,
                                Some(&*eqtb),
                            );
                            self.hlist.push(HItem::Glue {
                                spec: GlueSpec::fixed(pt(0.5 * normal_pt)),
                                span,
                            });
                        }
                    }
                    typeset_text_hitems(
                        &mut self.hlist,
                        &punctuated,
                        run_fk,
                        color,
                        span,
                        fonts,
                        true,
                        Some(&*eqtb),
                    );
                    self.hlist.push(HItem::Glue {
                        spec: GlueSpec::fixed(pt(3.5)),
                        span,
                    });
                    return;
                }

                let pre_fac = if is_sigconf { 0.65 } else { 0.75 };
                let post_fac = if is_sigconf { 0.22 } else { 0.25 };
                let pre_g = GlueSpec::new(pt(pre_fac * normal_bls), pt(2.0), pt(0.2));
                let post_g = GlueSpec::fixed(pt(post_fac * normal_bls));
                let (h_fk, h_bls, upper) = if is_sigconf {
                    // `sigconf` / `aamas`: `\bfseries\Large` (`10.95pt/13pt` Bold), level 1 uppercase
                    (
                        FontKey::styled(FontStyle::Bold, pt(10.95)),
                        pt(13.0),
                        level == 1,
                    )
                } else if is_large {
                    // `acmlarge`: `\sffamily\large` (`10.95pt/13pt` Biolinum sans), level 1 uppercase
                    (
                        Self::find_named_or_styled_font(
                            fonts,
                            &["LinBiolinumT-tlf-ot1", "cmss10"],
                            FontStyle::Bold,
                            pt(10.95),
                        ),
                        pt(13.0),
                        level == 1,
                    )
                } else if is_journal {
                    // `acmsmall` / `manuscript`: `\sffamily\bfseries` (`normal_pt/normal_bls`), level 1 uppercase
                    (
                        Self::find_named_or_styled_font(
                            fonts,
                            &["LinBiolinumTB-tlf-ot1", "cmssbx10"],
                            FontStyle::Bold,
                            pt(normal_pt),
                        ),
                        pt(normal_bls),
                        level == 1,
                    )
                } else if level == 1 {
                    // `sigplan`: `\bfseries\Large` (`12pt/14pt` Bold), mixed-case
                    (
                        FontKey::styled(FontStyle::Bold, pt(12.0)),
                        pt(14.0),
                        false,
                    )
                } else {
                    (
                        FontKey::styled(FontStyle::Bold, pt(normal_pt)),
                        pt(normal_bls),
                        false,
                    )
                };

                let pref_opt = number.as_ref().map(|n| format!("{n}\u{2003}"));
                let disp_title = if upper { title.to_uppercase() } else { title };
                let heading_str = match number {
                    Some(n) => format!("{n}\u{2003}{disp_title}"),
                    None => disp_title,
                };
                self.addvspace(pre_g, span);
                self.emit_destination(sec_dest);
                self.typeset_section_heading_block(
                    pref_opt.as_deref(),
                    &heading_str,
                    rich_title,
                    h_fk,
                    h_bls,
                    false,
                    upper,
                    eqtb,
                    fonts,
                    hyphen,
                    span,
                );
                self.carryover.pending_vitems.push(VItem::Penalty(10_000));
                self.push_vertical_glue(post_g, false, span);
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
            let pref_opt = number.as_ref().map(|n| format!("{n}\u{2003}"));
            let heading_str = match number {
                Some(n) => format!("{n}\u{2003}{title}"),
                None => title,
            };
            let sec_style = eqtb.count(SECTION_STYLE_REG);
            let use_sf = (sec_style & (1 << ((level.clamp(1, 4) - 1) as u32))) != 0;
            let std_fk = if use_sf {
                Self::find_named_or_styled_font(
                    fonts,
                    &["cmssbx10", "cmss12", "cmss10"],
                    FontStyle::Bold,
                    Scaled::from_pt_f64(pt_size),
                )
            } else {
                FontKey::styled(FontStyle::Bold, Scaled::from_pt_f64(pt_size))
            };
            self.typeset_section_heading_block(
                pref_opt.as_deref(),
                &heading_str,
                rich_title,
                std_fk,
                Scaled::from_pt_f64(heading_bls),
                false,
                false,
                eqtb,
                fonts,
                hyphen,
                span,
            );
            self.emit_destination(sec_dest);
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
        let (normal_pt, nominal_normal_bls) = latex_size_pt(class_pt, LatexSize::Normal);
        let (small_pt, small_bls) = latex_size_pt(class_pt, LatexSize::Small);
        let cur_nbls = eqtb.skip(SkipReg::LATEX_NORMALBASELINESKIP).width;
        let nom_nbls = pt(nominal_normal_bls);
        let eff_small_bls = if nom_nbls.sp() > 0 && (cur_nbls.sp() - nom_nbls.sp()).abs() > 3276 {
            Scaled::round_xn_over_d(pt(small_bls).sp(), cur_nbls.sp() as i64, nom_nbls.sp() as i64)
        } else {
            pt(small_bls)
        };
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
        eqtb.set_skip(SkipReg::BASELINESKIP, GlueSpec::fixed(eff_small_bls), false);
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
        let cls_flags = eqtb.count(LAYOUT_CLASS_REG);
        let cls_kind = cls_flags & 0xFF;
        let is_acmart_list = cls_kind == 3 && (cls_flags & LAYOUT_FLAG_SIG_ALTERNATE) == 0;
        let std_12pt = eqtb.count(CountReg::STANDARD_CLASS) != 0
            && cls_kind == 0
            && eqtb.count(CountReg::CLASS_PT) == 12;
        let cls_kind = eqtb.count(LAYOUT_CLASS_REG) & 0xFF;
        if marker == "\x00endlist" {
            self.carryover.left_margin_extra = indent;
            self.carryover.suppress_next_indent = false;
            if is_acmart_list {
                self.push_vertical_glue(
                    GlueSpec::new(
                        Scaled::from_pt_f64(2.1),
                        Scaled::from_pt_f64(2.1),
                        Scaled::ZERO,
                    ),
                    true,
                    span,
                );
            } else {
                let post_pt = if cls_kind == 1 {
                    2.0
                } else if indent.sp() == 0 && std_12pt {
                    10.0
                } else {
                    6.0
                };
                self.push_vertical_glue(GlueSpec::fixed(Scaled::from_pt_f64(post_pt)), true, span);
            }
            self.try_ship_pages(eqtb, fonts, false);
            return;
        }
        let is_bib_item = dest.as_deref().is_some_and(|d| d.starts_with("cite:"));
        // Measured from pdflatex: REVTeX (`cls_kind == 2`), IEEEtran (`cls_kind == 1`), ACM /
        // `sig-alternate` (`cls_kind == 3`), and `mn2e` (`cls_kind == 10`) use `\itemsep = 0pt`
        // in `thebibliography`; `acmart` / `aamas` also use `\topsep = 2.1pt plus 2.1pt` and
        // `\itemsep = \parsep = 0pt` in `itemize`/`enumerate`/`description`; `elsarticle`/`iopart`
        // use `1pt`; `NeurIPS`/`arxiv.sty`/`ICML` already contribute `\parskip = 5.5pt..6pt` per
        // item; `ACL` (`\@normalsize` in `acl2016.sty`) uses `~8.5pt` (`itemsep + parsep`);
        // `INTERSPEECH`/`spconf` use `2.5pt`; 12pt standard article lists use `10pt` `\topsep` and
        // `8pt` `\itemsep + \parsep`.
        let bib_glue_opt = if is_bib_item {
            match cls_kind {
                1 | 2 | 3 | 10 => None,
                7 | 8 | 9 | 12 => Some(GlueSpec::fixed(Scaled::from_pt_f64(1.0))),
                CONF_CLS_NEURIPS | CONF_CLS_ARXIV_STY | CONF_CLS_ICML => Some(GlueSpec::new(
                    Scaled::from_pt_f64(3.5),
                    Scaled::from_pt_f64(2.0),
                    Scaled::from_pt_f64(1.5),
                )),
                CONF_CLS_ACL => Some(GlueSpec::new(
                    Scaled::from_pt_f64(6.0),
                    Scaled::from_pt_f64(3.0),
                    Scaled::from_pt_f64(2.0),
                )),
                CONF_CLS_INTERSPEECH | CONF_CLS_SPCONF => Some(GlueSpec::new(
                    Scaled::from_pt_f64(2.5),
                    Scaled::from_pt_f64(1.5),
                    Scaled::from_pt_f64(1.0),
                )),
                0 if std_12pt => {
                    let bs = eqtb.skip(SkipReg::LATEX_BIBSEP);
                    if bs.width.sp() > 0 {
                        Some(bs)
                    } else {
                        Some(GlueSpec::new(
                            Scaled::from_pt_f64(10.0),
                            Scaled::from_pt_f64(5.0),
                            Scaled::from_pt_f64(2.0),
                        ))
                    }
                }
                26 if eqtb.count(CountReg::COLUMN_COUNT) < 2 => Some(GlueSpec::new(
                    Scaled::from_pt_f64(10.0),
                    Scaled::from_pt_f64(4.0),
                    Scaled::from_pt_f64(2.0),
                )),
                _ => Some(GlueSpec::fixed(Scaled::from_pt_f64(3.0))),
            }
        } else if is_acmart_list {
            let hsize_chk = eqtb.dimen(DimenReg::HSIZE);
            let avail_chk =
                (hsize_chk - self.carryover.right_margin_extra).max(Scaled::from_pt_f64(72.0));
            let target_left = indent.min((avail_chk - Scaled::from_pt_f64(36.0)).max(Scaled::ZERO));
            if self.carryover.left_margin_extra < target_left {
                Some(GlueSpec::new(
                    Scaled::from_pt_f64(2.1),
                    Scaled::from_pt_f64(2.1),
                    Scaled::ZERO,
                ))
            } else {
                None
            }
        } else if cls_kind == 1 {
            if self.carryover.left_margin_extra.sp() == 0 {
                Some(GlueSpec::new(
                    Scaled::from_pt_f64(2.0),
                    Scaled::from_pt_f64(1.0),
                    Scaled::from_pt_f64(1.0),
                ))
            } else {
                None
            }
        } else if std_12pt {
            // `size12.clo`: `\parskip` inside `itemize`/`enumerate` contributes `\parsep` (`5pt`
            // at depth 1, `2.5pt` at depth 2+), so adding `5pt` at depth 1 and `2.5pt` at depth 2+
            // yields exact `\topsep` / `\itemsep + \parsep` (`10pt` at depth 1, `5pt` at depth 2+).
            let depth = eqtb.count(CountReg::ITEM_DEPTH);
            let g = if depth <= 1 {
                GlueSpec::new(
                    Scaled::from_pt_f64(5.0),
                    Scaled::from_pt_f64(2.5),
                    Scaled::from_pt_f64(2.0),
                )
            } else {
                GlueSpec::new(
                    Scaled::from_pt_f64(2.5),
                    Scaled::ONE_PT,
                    Scaled::ONE_PT,
                )
            };
            Some(g)
        } else {
            Some(GlueSpec::fixed(Scaled::from_pt_f64(3.0)))
        };
        if let Some(g) = bib_glue_opt {
            self.push_vertical_glue(g, true, span);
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
            // `mn2e.cls` (lines 1186-1190): `\leftmargin 1.5em \labelwidth 0pt \itemindent -\leftmargin`
            // (`\labelsep = 0.5em`), so line 1 starts at `4.5pt` and continuation lines at `13.5pt`.
            if cls_kind == 10 {
                let bibhang = Scaled::from_pt_f64(13.5);
                let labelsep = Scaled::from_pt_f64(4.5);
                self.carryover.left_margin_extra = bibhang;
                self.carryover.suppress_next_indent = true;
                self.hlist.push(HItem::Kern {
                    width: -(bibhang - labelsep),
                    explicit: true,
                });
                return;
            }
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

    /// Layout `\tableofcontents` matching LaTeX's `article.cls` / `report.cls` (`l@part`,
    /// `l@chapter`, `l@section`, `\@dottedtocline` with grid-aligned `\leaders` dots and
    /// `\@pnumwidth` right-aligned page numbers).
    #[allow(clippy::too_many_arguments)]
    pub(in crate::engine) fn layout_table_of_contents(
        &mut self,
        heading: String,
        entries: &[ferritex_vm::TocEntry],
        has_chapters: bool,
        hyperref_enabled: bool,
        toc_link_rgba: Option<u32>,
        toc_border_rgba: Option<u32>,
        eqtb: &mut Eqtb,
        fonts: &FontSystem,
        hyphen: &HyphenationDict,
        span: SourceSpan,
    ) {
        self.layout_section_heading(1, None, heading, &[], false, eqtb, fonts, hyphen, span);
        if entries.is_empty() {
            return;
        }

        let class_pt = eqtb.count(CountReg::CLASS_PT);
        let (normal_pt, normal_bls) = latex_size_pt(class_pt, LatexSize::Normal);
        let (large_pt, large_bls) = latex_size_pt(class_pt, LatexSize::Large);
        let rm_fk = FontKey::styled(FontStyle::Roman, Scaled::from_pt_f64(normal_pt));
        let em = fonts.em_quad(rm_fk);
        let em_f = |f: f64| Scaled::from_sp((em.sp() as f64 * f).round() as i32);

        let pnum_w = em_f(1.55); // \@pnumwidth = 1.55em
        let tocrmarg = em_f(2.55); // \@tocrmarg = 2.55em

        // Leader dot box: `\hbox{$\m@th\mkern \@dotsep mu\hbox{.}\mkern \@dotsep mu$}` (\@dotsep = 4.5)
        let sym_fk = FontKey::styled(FontStyle::MathSymbol, Scaled::from_pt_f64(normal_pt));
        let mu_quad = fonts.em_quad(sym_fk);
        let dot_kern = Scaled::round_xn_over_d(mu_quad.sp(), 45, 180);
        let dot_glyph = fonts.glyph(rm_fk, b'.');
        let lead_w = (dot_kern + dot_glyph.width + dot_kern).max(Scaled::from_pt_int(4));

        let avail_w = (eqtb.dimen(DimenReg::HSIZE)
            - self.carryover.left_margin_extra
            - self.carryover.right_margin_extra)
            .max(Scaled::from_pt_int(100));
        let color = eqtb.color_rgba();

        for entry in entries {
            let (is_major_bold, use_addvspace, vspace_above, left_indent, num_box_w, pt_sz, bls_sz) =
                if entry.level <= -1 {
                    (
                        true,
                        true,
                        GlueSpec::new(em_f(2.25), Scaled::ONE_PT, Scaled::ZERO),
                        Scaled::ZERO,
                        em_f(3.0),
                        large_pt,
                        large_bls,
                    )
                } else if has_chapters {
                    match entry.level {
                        0 => (
                            true,
                            false,
                            GlueSpec::new(em_f(1.0), Scaled::ONE_PT, Scaled::ZERO),
                            Scaled::ZERO,
                            em_f(1.5),
                            normal_pt,
                            normal_bls,
                        ),
                        1 => (
                            false,
                            false,
                            GlueSpec::new(Scaled::ZERO, Scaled::from_pt_f64(0.2), Scaled::ZERO),
                            em_f(1.5),
                            em_f(2.3),
                            normal_pt,
                            normal_bls,
                        ),
                        2 => (
                            false,
                            false,
                            GlueSpec::new(Scaled::ZERO, Scaled::from_pt_f64(0.2), Scaled::ZERO),
                            em_f(3.8),
                            em_f(3.2),
                            normal_pt,
                            normal_bls,
                        ),
                        _ => (
                            false,
                            false,
                            GlueSpec::new(Scaled::ZERO, Scaled::from_pt_f64(0.2), Scaled::ZERO),
                            em_f(7.0),
                            em_f(4.1),
                            normal_pt,
                            normal_bls,
                        ),
                    }
                } else {
                    match entry.level {
                        l if l <= 1 => (
                            true,
                            true,
                            GlueSpec::new(em_f(1.0), Scaled::ONE_PT, Scaled::ZERO),
                            Scaled::ZERO,
                            em_f(1.5),
                            normal_pt,
                            normal_bls,
                        ),
                        2 => (
                            false,
                            false,
                            GlueSpec::new(Scaled::ZERO, Scaled::from_pt_f64(0.2), Scaled::ZERO),
                            em_f(1.5),
                            em_f(2.3),
                            normal_pt,
                            normal_bls,
                        ),
                        3 => (
                            false,
                            false,
                            GlueSpec::new(Scaled::ZERO, Scaled::from_pt_f64(0.2), Scaled::ZERO),
                            em_f(3.8),
                            em_f(3.2),
                            normal_pt,
                            normal_bls,
                        ),
                        4 => (
                            false,
                            false,
                            GlueSpec::new(Scaled::ZERO, Scaled::from_pt_f64(0.2), Scaled::ZERO),
                            em_f(7.0),
                            em_f(4.1),
                            normal_pt,
                            normal_bls,
                        ),
                        _ => (
                            false,
                            false,
                            GlueSpec::new(Scaled::ZERO, Scaled::from_pt_f64(0.2), Scaled::ZERO),
                            em_f(10.0),
                            em_f(5.0),
                            normal_pt,
                            normal_bls,
                        ),
                    }
                };

            if use_addvspace {
                self.addvspace(vspace_above, span);
            } else if vspace_above.width.sp() != 0 || vspace_above.stretch.sp() != 0 {
                self.push_vertical_glue(vspace_above, true, span);
            }

            let entry_style = if is_major_bold {
                FontStyle::Bold
            } else {
                FontStyle::Roman
            };
            let entry_fk = FontKey::styled(entry_style, Scaled::from_pt_f64(pt_sz));
            let pnum_fk = if is_major_bold {
                entry_fk
            } else {
                FontKey::styled(FontStyle::Roman, Scaled::from_pt_f64(normal_pt))
            };

            let link_text_color = toc_link_rgba.unwrap_or(color);
            let num_box_opt = entry
                .number
                .as_deref()
                .filter(|s| !s.is_empty())
                .map(|n_str| self.text_box(n_str, entry_fk, link_text_color, span, fonts));
            let eff_num_w = if let Some(ref nb) = num_box_opt {
                num_box_w.max(nb.width + Scaled::from_pt_f64(4.0))
            } else {
                Scaled::ZERO
            };
            let title_left = left_indent + eff_num_w;
            let right_marg = if is_major_bold { pnum_w } else { tocrmarg };

            let saved_hlist = core::mem::take(&mut self.hlist);
            let saved_run = core::mem::take(&mut self.char_run);
            let saved_run_font = self.char_run_font;
            let saved_col = eqtb.color_rgba();
            if let Some(lc) = toc_link_rgba {
                eqtb.set_color_rgba(lc, false);
            }
            if !entry.rich_title.is_empty() {
                self.push_rich_inlines_to_current_hlist(
                    &entry.rich_title,
                    entry_fk,
                    false,
                    false,
                    avail_w,
                    eqtb,
                    fonts,
                    hyphen,
                    span,
                );
                self.flush_char_run(fonts);
            } else {
                typeset_text_hitems(
                    &mut self.hlist,
                    &entry.title,
                    entry_fk,
                    link_text_color,
                    span,
                    fonts,
                    true,
                    Some(&*eqtb),
                );
            }
            if toc_link_rgba.is_some() {
                eqtb.set_color_rgba(saved_col, false);
            }
            let title_hitems = core::mem::take(&mut self.hlist);
            self.hlist = saved_hlist;
            self.char_run = saved_run;
            self.char_run_font = saved_run_font;

            let par_params = ParagraphParams {
                hsize: avail_w,
                left_margin: title_left,
                right_margin: right_marg.min((avail_w - title_left - Scaled::from_pt_int(24)).max(Scaled::ZERO)),
                first_line_indent: Scaled::ZERO,
                pretolerance: 200,
                tolerance: 1000,
                emergency_stretch: Scaled::from_pt_int(20),
                line_penalty: 10,
                hyphen_penalty: 500,
                left_hyphen_min: 2,
                right_hyphen_min: 3,
                centered: false,
                ..ParagraphParams::default()
            };
            let saved_bs = eqtb.skip(SkipReg::BASELINESKIP);
            eqtb.set_skip(
                SkipReg::BASELINESKIP,
                GlueSpec::fixed(Scaled::from_pt_f64(bls_sz)),
                false,
            );
            let mut broken = break_paragraph_with_eqtb(
                &title_hitems,
                &par_params,
                Some(hyphen),
                Some(fonts),
                Some(eqtb),
            );
            for bl in &mut broken {
                let lo = bl.left_offset;
                if lo.sp() != 0 {
                    for el in &mut bl.elements {
                        Self::shift_el_x(el, lo);
                    }
                }
                bl.left_offset = self.carryover.left_margin_extra;
            }
            if broken.is_empty() {
                broken.push(BrokenLine {
                    width: avail_w,
                    height: Scaled::from_pt_f64(pt_sz * 0.7),
                    depth: Scaled::from_pt_f64(pt_sz * 0.2),
                    left_offset: self.carryover.left_margin_extra,
                    elements: Vec::new(),
                    vadjusts: Vec::new(),
                    footnotes: Vec::new(),
                    span,
                });
            }

            if let Some(ref nb) = num_box_opt {
                let mut prefix_els = Vec::with_capacity(nb.elements.len() + broken[0].elements.len());
                blit_box(&mut prefix_els, nb, left_indent, Scaled::ZERO);
                prefix_els.append(&mut broken[0].elements);
                broken[0].elements = prefix_els;
                broken[0].height = broken[0].height.max(nb.height);
                broken[0].depth = broken[0].depth.max(nb.depth);
            }

            let last_idx = broken.len() - 1;
            let title_end_x = broken[last_idx]
                .elements
                .iter()
                .map(|el| match el {
                    LayoutElement::GlyphRun { x, width, .. }
                    | LayoutElement::Rule { x, width, .. }
                    | LayoutElement::Image { x, width, .. }
                    | LayoutElement::VectorGraphic { x, width, .. } => *x + *width,
                    _ => title_left,
                })
                .max()
                .unwrap_or(title_left);

            if !is_major_bold {
                let leader_start = title_end_x;
                let leader_end = avail_w - pnum_w;
                if leader_end > leader_start {
                    let lw = lead_w.sp();
                    let k_first = (leader_start.sp() + lw - 1).div_euclid(lw);
                    let k_last = leader_end.sp().div_euclid(lw) - 1;
                    for k in k_first..=k_last {
                        let dot_x = Scaled::from_sp(k * lw) + dot_kern;
                        broken[last_idx].elements.push(LayoutElement::GlyphRun {
                            x: dot_x,
                            baseline_y: Scaled::ZERO,
                            text: String::from("."),
                            font: rm_fk,
                            width: dot_glyph.width,
                            color_rgba: color,
                            span,
                        });
                    }
                }
            }

            let pg_s = entry.page.to_string();
            let pg_box = self.text_box(&pg_s, pnum_fk, color, span, fonts);
            let pg_x = (avail_w - pg_box.width).max(title_end_x + Scaled::from_pt_f64(4.0));
            blit_box(&mut broken[last_idx].elements, &pg_box, pg_x, Scaled::ZERO);
            broken[last_idx].height = broken[last_idx].height.max(pg_box.height);
            broken[last_idx].depth = broken[last_idx].depth.max(pg_box.depth);

            if hyperref_enabled {
                for (li, bl) in broken.iter_mut().enumerate() {
                    let lx = if li == 0 { left_indent } else { title_left };
                    let rx = if li == last_idx {
                        title_end_x
                    } else {
                        avail_w - right_marg
                    };
                    let lw = (rx - lx).max(Scaled::from_pt_int(6));
                    bl.elements.push(LayoutElement::LinkAnnotation {
                        x: lx,
                        top_y: -bl.height,
                        width: lw,
                        height: bl.height + bl.depth,
                        target: LinkTarget::InternalDest(entry.dest.clone()),
                        border_rgba: toc_border_rgba,
                        span,
                    });
                }
            }

            for mut bl in broken {
                bl.left_offset = self.carryover.left_margin_extra;
                self.append_line_to_vlist(bl, eqtb);
            }
            eqtb.set_skip(SkipReg::BASELINESKIP, saved_bs, false);
            self.try_ship_pages(eqtb, fonts, false);
        }
        self.carryover.suppress_next_indent = true;
    }

    /// Layout `algorithm2e`, `algpseudocode`, and `algorithmic` blocks with Knuth–Plass line
    /// wrapping, customizable headers (`\algorithmicrequire`), `algorithm2e` ruled/boxed/vlined
    /// rules, right-aligned comments, and embedded display equations.
    pub(in crate::engine) fn layout_algorithmic_block(
        &mut self,
        lines: &[ferritex_vm::AlgorithmicLine],
        meta: Option<&ferritex_vm::AlgoBlockMeta>,
        eqtb: &mut Eqtb,
        fonts: &FontSystem,
        hyphen: &HyphenationDict,
        span: SourceSpan,
    ) {
        use ferritex_vm::{Algo2eStyle, AlgoDisplayRow};
        self.flush_paragraph(eqtb, fonts, hyphen);

        let avail_w = (eqtb.dimen(DimenReg::HSIZE)
            - self.carryover.left_margin_extra
            - self.carryover.right_margin_extra)
            .max(Scaled::from_pt_int(80));
        let color = eqtb.color_rgba();

        let is_algo2e = meta.is_some_and(|m| m.is_algo2e);
        let algo2e_style = meta.map_or(Algo2eStyle::Plain, |m| m.style);
        let is_boxed = is_algo2e && matches!(algo2e_style, Algo2eStyle::Boxed | Algo2eStyle::BoxRuled);
        let box_pad = if is_boxed {
            Scaled::from_pt_f64(4.0)
        } else {
            Scaled::ZERO
        };
        let inner_w = (avail_w - box_pad - box_pad).max(Scaled::from_pt_int(60));

        if let Some(m) = meta {
            for dest in &m.destinations {
                self.emit_destination(dest.clone());
            }
        }

        let is_empty_state = |l: &ferritex_vm::AlgorithmicLine| {
            l.line_number.is_some()
                && l.keyword_prefix.is_none()
                && l.keyword_suffix.is_none()
                && l.rich_comment.is_empty()
                && l.comment.is_none()
                && l.display_math.is_none()
                && l.rich_body.is_empty()
                && l.body.segments.iter().all(|s| match s {
                    TableCellSegment::Text { text, .. } => text.trim().is_empty(),
                    _ => false,
                })
        };

        let mut filtered_lines = Vec::with_capacity(lines.len());
        let mut seq_num = 0u32;
        for (idx, l) in lines.iter().enumerate() {
            if is_empty_state(l)
                && lines
                    .get(idx + 1)
                    .is_some_and(|nx| nx.line_number.is_some() && nx.keyword_prefix.is_some())
            {
                continue;
            }
            let mut cloned = l.clone();
            if cloned.line_number.is_some() {
                seq_num += 1;
                cloned.line_number = Some(seq_num);
            }
            filtered_lines.push(cloned);
        }

        let body_sz = eqtb.font().size_sp.max(Scaled::from_pt_f64(7.0));
        let body_bls = if is_algo2e {
            Scaled::from_sp((body_sz.sp() as f64 * 1.22).round() as i32)
        } else {
            eqtb.skip(SkipReg::BASELINESKIP)
                .width
                .max(Scaled::from_sp((body_sz.sp() as f64 * 1.15).round() as i32))
        };
        let rm_fk = FontKey::styled(FontStyle::Roman, body_sz);
        let kw_fk = FontKey::styled(FontStyle::Bold, body_sz);
        let em = fonts.em_quad(rm_fk);

        let has_numbers = filtered_lines.iter().any(|l| l.line_number.is_some());
        let gutter_w = if has_numbers {
            if is_algo2e {
                Scaled::from_pt_f64(17.0)
            } else {
                Scaled::from_sp((em.sp() as f64 * 1.7).round() as i32)
            }
        } else {
            Scaled::ZERO
        };

        let indent_step = if is_algo2e {
            Scaled::from_sp((em.sp() as f64 * 1.536).round() as i32)
        } else {
            meta.and_then(|m| m.indent_step_sp)
                .unwrap_or_else(|| Scaled::from_sp((em.sp() as f64 * 1.5).round() as i32))
        };
        let vline_offset = Scaled::from_sp(em.sp() / 2); // 0.5em (`\skiprule` in algorithm2e)

        let num_sz = Scaled::round_xn_over_d(body_sz.sp(), if is_algo2e { 750 } else { 800 }, 1000);
        let num_fk = FontKey::styled(
            if is_algo2e { FontStyle::Bold } else { FontStyle::Roman },
            num_sz,
        );
        let cmt_sz = if is_algo2e {
            Scaled::round_xn_over_d(body_sz.sp(), 850, 1000)
        } else {
            body_sz
        };
        let cmt_fk = FontKey::styled(
            if is_algo2e { FontStyle::Typewriter } else { FontStyle::Roman },
            cmt_sz,
        );

        let emit_hrule = |sb: &mut Self, h: Scaled, eqtb: &Eqtb| {
            sb.carryover.pending_vitems.push(VItem::Rule {
                width: avail_w,
                height: h,
                left_offset: sb.carryover.left_margin_extra,
                color_rgba: eqtb.color_rgba(),
                span,
            });
            sb.carryover.natural_height += h;
            sb.carryover.has_boxes_on_page = true;
            sb.carryover.prev_depth = IGNORE_DEPTH;
        };

        let emit_algo2e_caption = |sb: &mut Self, m: &ferritex_vm::AlgoBlockMeta, eqtb: &mut Eqtb| {
            if m.caption_prefix.is_none() && m.caption_body.is_empty() {
                return;
            }
            let class_pt = eqtb.count(CountReg::CLASS_PT);
            let (cap_pt, cap_bls) = latex_size_pt(class_pt, LatexSize::Normal);
            let cap_rm = FontKey::styled(FontStyle::Roman, Scaled::from_pt_f64(cap_pt));
            let cap_bf = FontKey::styled(FontStyle::Bold, Scaled::from_pt_f64(cap_pt));

            let saved_hlist = core::mem::take(&mut sb.hlist);
            let saved_run = core::mem::take(&mut sb.char_run);
            let saved_run_font = sb.char_run_font;
            if let Some(ref pre) = m.caption_prefix {
                typeset_text_hitems(
                    &mut sb.hlist,
                    pre,
                    cap_bf,
                    color,
                    span,
                    fonts,
                    true,
                    Some(&*eqtb),
                );
                if !m.caption_body.is_empty() {
                    sb.hlist.push(HItem::Glue {
                        spec: fonts.space_glue(cap_rm),
                        span,
                    });
                }
            }
            if !m.caption_body.is_empty() {
                sb.push_rich_inlines_to_current_hlist(
                    &m.caption_body,
                    cap_rm,
                    false,
                    false,
                    inner_w,
                    eqtb,
                    fonts,
                    hyphen,
                    span,
                );
                sb.flush_char_run(fonts);
            }
            let cap_items = core::mem::take(&mut sb.hlist);
            sb.hlist = saved_hlist;
            sb.char_run = saved_run;
            sb.char_run_font = saved_run_font;

            let cap_params = ParagraphParams {
                hsize: inner_w,
                left_margin: Scaled::ZERO,
                right_margin: Scaled::ZERO,
                first_line_indent: Scaled::ZERO,
                pretolerance: 100,
                tolerance: 600,
                emergency_stretch: Scaled::from_pt_int(16),
                line_penalty: 10,
                hyphen_penalty: 50,
                left_hyphen_min: 2,
                right_hyphen_min: 3,
                centered: false,
                ..ParagraphParams::default()
            };
            let saved_bs = eqtb.skip(SkipReg::BASELINESKIP);
            eqtb.set_skip(
                SkipReg::BASELINESKIP,
                GlueSpec::fixed(Scaled::from_pt_f64(cap_bls)),
                false,
            );
            let cap_lines = break_paragraph_with_eqtb(
                &cap_items,
                &cap_params,
                Some(hyphen),
                Some(fonts),
                Some(eqtb),
            );
            for mut cl in cap_lines {
                if box_pad.sp() > 0 {
                    for el in &mut cl.elements {
                        Self::shift_el_x(el, box_pad);
                    }
                }
                cl.width = avail_w;
                cl.left_offset = sb.carryover.left_margin_extra;
                sb.append_line_to_vlist(cl, eqtb);
            }
            eqtb.set_skip(SkipReg::BASELINESKIP, saved_bs, false);
        };

        let box_start_vitem = self.carryover.pending_vitems.len();

        if is_algo2e {
            match algo2e_style {
                Algo2eStyle::Ruled => {
                    emit_hrule(self, Scaled::from_pt_f64(0.8), eqtb);
                    if let Some(m) = meta {
                        if m.caption_prefix.is_some() || !m.caption_body.is_empty() {
                            self.push_vertical_glue(
                                GlueSpec::fixed(Scaled::from_pt_f64(2.0)),
                                false,
                                span,
                            );
                            emit_algo2e_caption(self, m, eqtb);
                            self.push_vertical_glue(
                                GlueSpec::fixed(Scaled::from_pt_f64(2.0)),
                                false,
                                span,
                            );
                            emit_hrule(self, Scaled::from_pt_f64(0.8), eqtb);
                        }
                    }
                    self.push_vertical_glue(GlueSpec::fixed(Scaled::from_pt_f64(2.5)), false, span);
                }
                Algo2eStyle::BoxRuled => {
                    emit_hrule(self, Scaled::from_pt_f64(0.4), eqtb);
                    if let Some(m) = meta {
                        if m.caption_prefix.is_some() || !m.caption_body.is_empty() {
                            self.push_vertical_glue(
                                GlueSpec::fixed(Scaled::from_pt_f64(2.0)),
                                false,
                                span,
                            );
                            emit_algo2e_caption(self, m, eqtb);
                            self.push_vertical_glue(
                                GlueSpec::fixed(Scaled::from_pt_f64(2.0)),
                                false,
                                span,
                            );
                            emit_hrule(self, Scaled::from_pt_f64(0.4), eqtb);
                        }
                    }
                    self.push_vertical_glue(GlueSpec::fixed(Scaled::from_pt_f64(3.0)), false, span);
                }
                Algo2eStyle::Boxed => {
                    emit_hrule(self, Scaled::from_pt_f64(0.4), eqtb);
                    self.push_vertical_glue(GlueSpec::fixed(Scaled::from_pt_f64(3.0)), false, span);
                }
                Algo2eStyle::Plain => {}
            }
        } else {
            self.push_vertical_glue(GlueSpec::fixed(Scaled::from_pt_f64(1.5)), false, span);
        }

        let saved_bs = eqtb.skip(SkipReg::BASELINESKIP);
        eqtb.set_skip(SkipReg::BASELINESKIP, GlueSpec::fixed(body_bls), false);

        for alg_ln in &filtered_lines {
            if alg_ln.extra_vspace_before.sp() > 0 {
                self.push_vertical_glue(GlueSpec::fixed(alg_ln.extra_vspace_before), false, span);
            }

            let cur_x = if alg_ln.flush_left_header {
                box_pad
            } else {
                box_pad + gutter_w + Scaled::from_sp(indent_step.sp() * (alg_ln.indent_level as i32))
            };

            let saved_hlist = core::mem::take(&mut self.hlist);
            let saved_run = core::mem::take(&mut self.char_run);
            let saved_run_font = self.char_run_font;

            let mut kw_hang_extra = Scaled::ZERO;
            if let Some(ref pre_kw) = alg_ln.keyword_prefix {
                let trimmed_pre = pre_kw.trim_end();
                let kb = self.text_box(trimmed_pre, kw_fk, color, span, fonts);
                let space_tail = if pre_kw.ends_with(' ') {
                    fonts.space_glue(rm_fk).width
                } else {
                    Scaled::ZERO
                };
                if alg_ln.flush_left_header {
                    kw_hang_extra = kb.width + space_tail;
                }
                self.hlist.push(HItem::Box(kb));
                if space_tail.sp() > 0 {
                    self.hlist.push(HItem::Glue {
                        spec: GlueSpec::fixed(space_tail),
                        span,
                    });
                }
            }

            if !alg_ln.rich_body.is_empty() {
                self.push_rich_inlines_to_current_hlist(
                    &alg_ln.rich_body,
                    rm_fk,
                    false,
                    false,
                    inner_w,
                    eqtb,
                    fonts,
                    hyphen,
                    span,
                );
                self.flush_char_run(fonts);
            } else if !alg_ln.body.segments.is_empty() {
                let bb = self.measure_table_cell(&alg_ln.body, body_sz, color, fonts, span);
                self.hlist.push(HItem::Box(bb));
            }

            if let Some(ref suf_kw) = alg_ln.keyword_suffix {
                if suf_kw.starts_with(' ') {
                    self.hlist.push(HItem::Glue {
                        spec: fonts.space_glue(rm_fk),
                        span,
                    });
                }
                let kb = self.text_box(suf_kw.trim_start(), kw_fk, color, span, fonts);
                self.hlist.push(HItem::Box(kb));
            }

            let stmt_hitems = core::mem::take(&mut self.hlist);
            self.hlist = saved_hlist;
            self.char_run = saved_run;
            self.char_run_font = saved_run_font;

            let hang_left = (cur_x + kw_hang_extra)
                .min((avail_w - box_pad - Scaled::from_pt_int(28)).max(cur_x));
            let first_ind = cur_x - hang_left;

            let mut stmt_lines = if stmt_hitems.is_empty() {
                Vec::new()
            } else {
                let l_params = ParagraphParams {
                    hsize: avail_w - box_pad,
                    left_margin: hang_left,
                    right_margin: Scaled::ZERO,
                    first_line_indent: first_ind,
                    pretolerance: 200,
                    tolerance: 1200,
                    emergency_stretch: Scaled::from_pt_int(24),
                    line_penalty: 10,
                    hyphen_penalty: 50,
                    left_hyphen_min: 2,
                    right_hyphen_min: 3,
                    centered: false,
                    ..ParagraphParams::default()
                };
                let mut brk = break_paragraph_with_eqtb(
                    &stmt_hitems,
                    &l_params,
                    Some(hyphen),
                    Some(fonts),
                    Some(eqtb),
                );
                for bl in &mut brk {
                    let lo = bl.left_offset;
                    if lo.sp() != 0 {
                        for el in &mut bl.elements {
                            Self::shift_el_x(el, lo);
                        }
                    }
                    bl.left_offset = self.carryover.left_margin_extra;
                }
                brk
            };

            if stmt_lines.is_empty() && alg_ln.display_math.is_none() && !alg_ln.rich_comment.is_empty() {
                stmt_lines.push(BrokenLine {
                    width: avail_w,
                    height: Scaled::from_sp((body_sz.sp() as f64 * 0.72).round() as i32),
                    depth: Scaled::from_sp((body_sz.sp() as f64 * 0.22).round() as i32),
                    left_offset: self.carryover.left_margin_extra,
                    elements: Vec::new(),
                    vadjusts: Vec::new(),
                    footnotes: Vec::new(),
                    span,
                });
            }

            if let Some(n) = alg_ln.line_number {
                if !stmt_lines.is_empty() {
                    let ns = if is_algo2e {
                        format!("{n}")
                    } else {
                        format!("{n}:")
                    };
                    let nb = self.text_box(&ns, num_fk, color, span, fonts);
                    let gap = if is_algo2e {
                        Scaled::from_pt_f64(5.5)
                    } else {
                        Scaled::from_pt_f64(5.0)
                    };
                    let nx = (box_pad + gutter_w - gap - nb.width).max(box_pad);
                    let mut prefix_els =
                        Vec::with_capacity(nb.elements.len() + stmt_lines[0].elements.len());
                    blit_box(&mut prefix_els, &nb, nx, Scaled::ZERO);
                    prefix_els.append(&mut stmt_lines[0].elements);
                    stmt_lines[0].elements = prefix_els;
                }
            }

            if !alg_ln.rich_comment.is_empty() && !stmt_lines.is_empty() {
                let saved_hlist = core::mem::take(&mut self.hlist);
                let saved_run = core::mem::take(&mut self.char_run);
                let saved_run_font = self.char_run_font;
                let marker = if alg_ln.slash_comment {
                    self.text_box("// ", cmt_fk, color, span, fonts)
                } else {
                    self.make_marker_box("\u{25b7} ", cmt_fk, color, span, fonts)
                };
                self.hlist.push(HItem::Box(marker));
                self.push_rich_inlines_to_current_hlist(
                    &alg_ln.rich_comment,
                    cmt_fk,
                    false,
                    true,
                    inner_w,
                    eqtb,
                    fonts,
                    hyphen,
                    span,
                );
                self.flush_char_run(fonts);
                let cmt_items = core::mem::take(&mut self.hlist);
                self.hlist = saved_hlist;
                self.char_run = saved_run;
                self.char_run_font = saved_run_font;

                let cmt_box = pack_hitems_natural(cmt_items, span);
                let last_li = stmt_lines.len() - 1;
                let code_end_x = stmt_lines[last_li]
                    .elements
                    .iter()
                    .fold(cur_x, |acc, el| match el {
                        LayoutElement::GlyphRun { x, width, .. }
                        | LayoutElement::Rule { x, width, .. } => acc.max(*x + *width),
                        _ => acc,
                    });
                let target_cmt_x = avail_w - box_pad - cmt_box.width;
                if target_cmt_x >= code_end_x + Scaled::from_pt_f64(6.0) {
                    blit_box(
                        &mut stmt_lines[last_li].elements,
                        &cmt_box,
                        target_cmt_x,
                        Scaled::ZERO,
                    );
                } else {
                    let mut cmt_line = BrokenLine {
                        width: avail_w,
                        height: cmt_box.height.max(Scaled::from_pt_f64(7.0)),
                        depth: cmt_box.depth.max(Scaled::from_pt_f64(2.2)),
                        left_offset: self.carryover.left_margin_extra,
                        elements: Vec::new(),
                        vadjusts: Vec::new(),
                        footnotes: Vec::new(),
                        span,
                    };
                    let cx = target_cmt_x.max(cur_x);
                    blit_box(&mut cmt_line.elements, &cmt_box, cx, Scaled::ZERO);
                    stmt_lines.push(cmt_line);
                }
            }

            let has_dm = alg_ln.display_math.is_some();
            let n_stmt = stmt_lines.len();
            for (s_idx, mut sl) in stmt_lines.into_iter().enumerate() {
                sl.width = avail_w;
                sl.height = sl.height.max(Scaled::from_sp((body_sz.sp() as f64 * 0.72).round() as i32));
                sl.depth = sl.depth.max(Scaled::from_sp((body_sz.sp() as f64 * 0.25).round() as i32));
                let is_very_last_of_line = (s_idx + 1 == n_stmt) && !has_dm;
                Self::draw_algo_vlines_and_frame(
                    &mut sl,
                    &alg_ln.vline_levels,
                    if is_very_last_of_line {
                        &alg_ln.vline_end_ticks
                    } else {
                        &[]
                    },
                    box_pad,
                    gutter_w,
                    indent_step,
                    vline_offset,
                    is_boxed,
                    avail_w,
                    body_bls,
                    color,
                    span,
                );
                sl.left_offset = self.carryover.left_margin_extra;
                self.append_line_to_vlist(sl, eqtb);
            }

            if let Some(AlgoDisplayRow::Math {
                ref rows,
                kind,
                ref env,
                color_rgba: dm_col,
                span: dm_span,
            }) = alg_ln.display_math
            {
                let disp_w = (avail_w - box_pad - cur_x).max(Scaled::from_pt_int(40));
                let dc = DisplayContext {
                    pre_display_size: -Scaled::MAX_DIMEN,
                    display_width: disp_w,
                    display_indent: cur_x,
                    above_skip: GlueSpec::ZERO,
                    below_skip: GlueSpec::ZERO,
                    above_short_skip: GlueSpec::ZERO,
                    below_short_skip: GlueSpec::ZERO,
                    baselineskip: body_bls,
                    pre_display_penalty: 0,
                    post_display_penalty: 0,
                    tag_font: rm_fk,
                };
                let pieces = layout_display(rows, kind, env, &dc, dm_col, fonts, dm_span);
                let math_lines: Vec<(Vec<LayoutElement>, Scaled, Scaled)> = pieces
                    .into_iter()
                    .filter_map(|p| match p {
                        DisplayPiece::Line {
                            elements,
                            height,
                            depth,
                            ..
                        } => Some((elements, height, depth)),
                        _ => None,
                    })
                    .collect();
                let n_mb = math_lines.len();
                for (m_idx, (elements, mh, md)) in math_lines.into_iter().enumerate() {
                    let mut mline = BrokenLine {
                        width: avail_w,
                        height: mh + Scaled::from_pt_f64(2.5),
                        depth: md + Scaled::from_pt_f64(2.5),
                        left_offset: self.carryover.left_margin_extra,
                        elements,
                        vadjusts: Vec::new(),
                        footnotes: Vec::new(),
                        span: dm_span,
                    };
                    Self::draw_algo_vlines_and_frame(
                        &mut mline,
                        &alg_ln.vline_levels,
                        if m_idx + 1 == n_mb {
                            &alg_ln.vline_end_ticks
                        } else {
                            &[]
                        },
                        box_pad,
                        gutter_w,
                        indent_step,
                        vline_offset,
                        is_boxed,
                        avail_w,
                        body_bls,
                        color,
                        dm_span,
                    );
                    self.append_line_to_vlist(mline, eqtb);
                }
            }
        }

        eqtb.set_skip(SkipReg::BASELINESKIP, saved_bs, false);

        if is_algo2e {
            match algo2e_style {
                Algo2eStyle::Ruled => {
                    self.push_vertical_glue(GlueSpec::fixed(Scaled::from_pt_f64(2.5)), false, span);
                    emit_hrule(self, Scaled::from_pt_f64(0.8), eqtb);
                }
                Algo2eStyle::Boxed => {
                    self.push_vertical_glue(GlueSpec::fixed(Scaled::from_pt_f64(3.0)), false, span);
                    emit_hrule(self, Scaled::from_pt_f64(0.4), eqtb);
                    if let Some(m) = meta {
                        if m.caption_prefix.is_some() || !m.caption_body.is_empty() {
                            self.push_vertical_glue(
                                GlueSpec::fixed(Scaled::from_pt_f64(4.0)),
                                false,
                                span,
                            );
                            emit_algo2e_caption(self, m, eqtb);
                        }
                    }
                }
                Algo2eStyle::BoxRuled => {
                    self.push_vertical_glue(GlueSpec::fixed(Scaled::from_pt_f64(3.0)), false, span);
                    emit_hrule(self, Scaled::from_pt_f64(0.4), eqtb);
                }
                Algo2eStyle::Plain => {
                    if let Some(m) = meta {
                        if m.caption_prefix.is_some() || !m.caption_body.is_empty() {
                            self.push_vertical_glue(
                                GlueSpec::fixed(Scaled::from_pt_f64(4.0)),
                                false,
                                span,
                            );
                            emit_algo2e_caption(self, m, eqtb);
                        }
                    }
                }
            }
        } else {
            self.push_vertical_glue(GlueSpec::fixed(Scaled::from_pt_f64(1.5)), false, span);
        }

        let _ = box_start_vitem;
        self.carryover.suppress_next_indent = true;
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_algo_vlines_and_frame(
        line: &mut BrokenLine,
        vline_levels: &[u8],
        vline_end_ticks: &[u8],
        box_pad: Scaled,
        gutter_w: Scaled,
        indent_step: Scaled,
        vline_offset: Scaled,
        is_boxed: bool,
        avail_w: Scaled,
        body_bls: Scaled,
        color_rgba: u32,
        span: SourceSpan,
    ) {
        let top_ext = line.height.max(Scaled::from_sp((body_bls.sp() * 3) / 4)) + Scaled::from_pt_f64(1.2);
        let bot_ext = line.depth.max(Scaled::from_sp(body_bls.sp() / 4)) + Scaled::from_pt_f64(1.2);
        let rule_th = Scaled::from_pt_f64(0.4);
        let tick_w = Scaled::from_pt_f64(3.8);

        for &lvl in vline_levels {
            let gx = box_pad
                + gutter_w
                + Scaled::from_sp(indent_step.sp() * (lvl as i32))
                + vline_offset;
            let has_tick = vline_end_ticks.contains(&lvl);
            let r_bot = if has_tick { line.depth } else { bot_ext };
            line.elements.push(LayoutElement::Rule {
                x: gx,
                top_y: -top_ext,
                width: rule_th,
                height: top_ext + r_bot,
                color_rgba,
                span,
            });
            if has_tick {
                line.elements.push(LayoutElement::Rule {
                    x: gx,
                    top_y: line.depth - rule_th,
                    width: tick_w,
                    height: rule_th,
                    color_rgba,
                    span,
                });
            }
        }

        if is_boxed {
            line.elements.push(LayoutElement::Rule {
                x: Scaled::ZERO,
                top_y: -top_ext - Scaled::from_pt_f64(2.0),
                width: rule_th,
                height: top_ext + bot_ext + Scaled::from_pt_f64(4.0),
                color_rgba,
                span,
            });
            line.elements.push(LayoutElement::Rule {
                x: avail_w - rule_th,
                top_y: -top_ext - Scaled::from_pt_f64(2.0),
                width: rule_th,
                height: top_ext + bot_ext + Scaled::from_pt_f64(4.0),
                color_rgba,
                span,
            });
        }
    }
    fn shift_el_x(el: &mut LayoutElement, dx: Scaled) {
        match el {
            LayoutElement::GlyphRun { x, .. }
            | LayoutElement::Rule { x, .. }
            | LayoutElement::Image { x, .. }
            | LayoutElement::VectorGraphic { x, .. }
            | LayoutElement::LinkAnnotation { x, .. }
            | LayoutElement::Destination { x, .. } => *x += dx,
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
            RichStyleKind::Inherit => FontKey {
                size_sp,
                ..base_font
            },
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
        let cls_flags = eqtb.count(LAYOUT_CLASS_REG);
        let cls_kind = cls_flags & 0xFF;
        let is_sigalt = cls_kind == 3 && (cls_flags & LAYOUT_FLAG_SIG_ALTERNATE) != 0;
        let (fn_pt, fn_bls, fn_min_lh) = if cls_kind == 3 && !is_sigalt {
            if class_pt == 9 {
                (7.0, 8.2, 8.2)
            } else {
                (8.0, 9.6, 9.6)
            }
        } else if is_sigalt {
            (8.0, 9.0, 9.0)
        } else {
            let p = match class_pt {
                11 => 9.0,
                12 => 10.0,
                _ => 8.0,
            };
            (p, p + 1.5, 9.6)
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
        } else if cls_kind == 1 {
            fn_items.push(HItem::Kern {
                width: Scaled::from_pt_f64(fn_pt),
                explicit: true,
            });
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
            GlueSpec::fixed(Scaled::from_pt_f64(fn_bls)),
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
                    (fl.height + fl.depth).max(Scaled::from_pt_f64(fn_min_lh));
                self.carryover.pending_footnotes.push(fl);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(in crate::engine) fn push_rich_inlines_to_current_hlist(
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
        if cls_kind == 3 {
            self.layout_acm_or_sigalt_maketitle(
                date,
                rich_title,
                rich_author,
                rich_date,
                fn_hsize,
                eqtb,
                fonts,
                hyphen,
                span,
            );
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
        if (CONF_CLS_NEURIPS..=CONF_CLS_ICML).contains(&cls_kind) {
            self.layout_conf_style_maketitle(
                cls_flags,
                cls_kind,
                rich_title,
                rich_author,
                rich_date,
                fn_hsize,
                eqtb,
                fonts,
                hyphen,
                span,
            );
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
            // IEEEtran.cls \@maketitle: post-author spacer (`18.6pt` in conference/technote mode,
            // `41.85pt` in journal mode, measured from pdfTeX \showoutput).
            let post_pt = if (eqtb.count(SECTION_STYLE_REG) & (1 << 8)) != 0 {
                18.6
            } else {
                41.85
            };
            self.push_vertical_glue(GlueSpec::fixed(pt(post_pt)), false, span);
        } else {
            self.push_vertical_glue(GlueSpec::fixed(pt(12.0)), false, span);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn layout_conf_style_section_heading(
        &mut self,
        cls_kind: i32,
        level: u8,
        number: Option<String>,
        title: String,
        rich_title: &[ferritex_vm::vm::TitleInline],
        outline: bool,
        eqtb: &mut Eqtb,
        fonts: &FontSystem,
        hyphen: &HyphenationDict,
        span: SourceSpan,
    ) {
        let pt = Scaled::from_pt_f64;
        let class_pt = eqtb.count(CountReg::CLASS_PT);
        let sec_dest = format!("sec:{}", number.as_deref().unwrap_or(title.as_str()));

        match cls_kind {
            CONF_CLS_NEURIPS | CONF_CLS_ARXIV_STY | CONF_CLS_ACL => {
                // `neurips_2020.sty` / `nips12submit_e.sty` / `arxiv.sty` / `acl2016.sty`:
                // `\section`: `-2.0ex + -0.5ex - 0.2ex` before, `1.5ex + 0.3ex - 0.2ex` after, `\large\bf\raggedright` (`12/14`).
                // `\subsection`: `-1.8ex + -0.5ex - 0.2ex` before, `0.8ex + 0.2ex` after, `\normalsize\bf\raggedright`.
                // `\subsubsection`: `-1.5ex + -0.5ex - 0.2ex` before, `0.5ex + 0.2ex` after, `\normalsize\bf\raggedright`.
                let (normal_pt, normal_bls) = if cls_kind == CONF_CLS_ACL {
                    (10.95, 13.6)
                } else {
                    let bls_cur = eqtb.skip(SkipReg::LATEX_NORMALBASELINESKIP).width.to_pt_f64();
                    (10.0, if bls_cur > 9.0 { bls_cur } else { 10.95 })
                };
                let ex = fonts.ex_height(FontKey::styled(FontStyle::Roman, pt(normal_pt)));
                let ex_f = |f: f64| Scaled::from_sp((ex.sp() as f64 * f).round() as i32);
                let (pre_glue, post_glue, pt_sz, h_bls) = match level {
                    1 => (
                        GlueSpec::new(ex_f(2.0), ex_f(0.5), ex_f(0.2)),
                        GlueSpec::new(ex_f(1.5), ex_f(0.3), ex_f(0.2)),
                        12.0,
                        14.0,
                    ),
                    2 => (
                        GlueSpec::new(ex_f(1.8), ex_f(0.5), ex_f(0.2)),
                        GlueSpec::new(ex_f(0.8), ex_f(0.2), Scaled::ZERO),
                        normal_pt,
                        normal_bls,
                    ),
                    _ => (
                        GlueSpec::new(ex_f(1.5), ex_f(0.5), ex_f(0.2)),
                        GlueSpec::new(ex_f(0.5), ex_f(0.2), Scaled::ZERO),
                        normal_pt,
                        normal_bls,
                    ),
                };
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
                let pref_opt = number.as_ref().map(|n| format!("{n}\u{2003}"));
                let heading_str = match number {
                    Some(n) => format!("{n}\u{2003}{title}"),
                    None => title,
                };
                self.addvspace(pre_glue, span);
                self.emit_destination(sec_dest);
                self.typeset_section_heading_block(
                    pref_opt.as_deref(),
                    &heading_str,
                    rich_title,
                    FontKey::styled(FontStyle::Bold, pt(pt_sz)),
                    pt(h_bls),
                    false,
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
            CONF_CLS_INTERSPEECH => {
                // `INTERSPEECH2018.sty`: `-\baselineskip` before, `0.5\baselineskip` after,
                // `\the#1.\hskip 0.6em`, level 1 `\large\bf\centering` (`12/13.3`), level 2 `9pt` Bold, level 3+ `9pt` Italic.
                let bls = 10.44997;
                let (pre_glue, post_glue) = if level == 1 {
                    (
                        GlueSpec::new(pt(0.75 * bls), pt(2.0), pt(1.5)),
                        GlueSpec::fixed(pt(0.35 * bls)),
                    )
                } else {
                    (
                        GlueSpec::new(pt(0.65 * bls), pt(1.5), pt(1.5)),
                        GlueSpec::fixed(pt(0.28 * bls)),
                    )
                };
                let (pt_sz, h_bls, style, centered) = match level {
                    1 => (12.0, 13.3, FontStyle::Bold, true),
                    2 => (9.0, bls, FontStyle::Bold, false),
                    _ => (9.0, bls, FontStyle::Italic, false),
                };
                let heading_str = match number {
                    Some(ref n) => format!("{n}.  {title}"),
                    None => title.clone(),
                };
                if outline && level <= 2 {
                    self.pending_outlines.push(OutlineEntry {
                        level,
                        title: heading_str.clone(),
                        dest: sec_dest.clone(),
                        page_index: 0,
                    });
                }
                let pref_opt = number.as_ref().map(|n| format!("{n}.  "));
                self.addvspace(pre_glue, span);
                self.emit_destination(sec_dest);
                self.typeset_section_heading_block(
                    pref_opt.as_deref(),
                    &heading_str,
                    rich_title,
                    FontKey::styled(style, pt(pt_sz)),
                    pt(h_bls),
                    centered,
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
            CONF_CLS_SPCONF => {
                // `spconf.sty` / `locata.sty`: `-\baselineskip` before, `0.5\baselineskip` after,
                // level 1 centered Bold UPPERCASE (`1.  INTRODUCTION`), level 2 flush-left Bold (`2.1.  Subsec`),
                // level 3+ flush-left Italic.
                let (normal_pt, bls) = if class_pt == 9 {
                    (9.0, 10.44997)
                } else {
                    (10.0, 12.0)
                };
                let pre_glue = GlueSpec::new(pt(bls), pt(2.0), pt(1.0));
                let post_glue = GlueSpec::fixed(pt(0.5 * bls));
                let shown_title = if level == 1 {
                    title.to_uppercase()
                } else {
                    title.clone()
                };
                let heading_str = match number {
                    Some(ref n) => format!("{n}.  {shown_title}"),
                    None => shown_title,
                };
                let (style, centered) = match level {
                    1 => (FontStyle::Bold, true),
                    2 => (FontStyle::Bold, false),
                    _ => (FontStyle::Italic, false),
                };
                if outline && level <= 2 {
                    self.pending_outlines.push(OutlineEntry {
                        level,
                        title: heading_str.clone(),
                        dest: sec_dest.clone(),
                        page_index: 0,
                    });
                }
                let pref_opt = number.as_ref().map(|n| format!("{n}.  "));
                self.addvspace(pre_glue, span);
                self.emit_destination(sec_dest);
                self.typeset_section_heading_block(
                    pref_opt.as_deref(),
                    &heading_str,
                    rich_title,
                    FontKey::styled(style, pt(normal_pt)),
                    pt(bls),
                    centered,
                    level == 1,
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
            _ => {
                // `CONF_CLS_ICML` (`25`): compact `12pt` / `10pt` bold flush-left numbered with period.
                let (pre_pt, post_pt, pt_sz, h_bls) = match level {
                    1 => (10.0, 4.0, 12.0, 14.0),
                    2 => (8.0, 3.0, 10.0, 12.0),
                    _ => (6.0, 2.0, 10.0, 12.0),
                };
                let heading_str = match number {
                    Some(ref n) => format!("{n}. {title}"),
                    None => title.clone(),
                };
                if outline && level <= 2 {
                    self.pending_outlines.push(OutlineEntry {
                        level,
                        title: heading_str.clone(),
                        dest: sec_dest.clone(),
                        page_index: 0,
                    });
                }
                let pref_opt = number.as_ref().map(|n| format!("{n}. "));
                self.addvspace(GlueSpec::new(pt(pre_pt), pt(2.0), pt(1.0)), span);
                self.emit_destination(sec_dest);
                self.typeset_section_heading_block(
                    pref_opt.as_deref(),
                    &heading_str,
                    rich_title,
                    FontKey::styled(FontStyle::Bold, pt(pt_sz)),
                    pt(h_bls),
                    false,
                    false,
                    eqtb,
                    fonts,
                    hyphen,
                    span,
                );
                self.carryover.pending_vitems.push(VItem::Penalty(10_000));
                self.push_vertical_glue(GlueSpec::fixed(pt(post_pt)), false, span);
                self.carryover.suppress_next_indent = true;
                self.try_ship_pages(eqtb, fonts, false);
            }
        }
    }

    fn push_maketitle_rule(&mut self, height: Scaled, eqtb: &mut Eqtb, span: SourceSpan) {
        let w = eqtb.dimen(DimenReg::HSIZE)
            - self.carryover.left_margin_extra
            - self.carryover.right_margin_extra;
        self.carryover.pending_vitems.push(VItem::Rule {
            width: w,
            height,
            left_offset: self.carryover.left_margin_extra,
            color_rgba: eqtb.color_rgba(),
            span,
        });
        self.carryover.natural_height += height;
        self.carryover.has_boxes_on_page = true;
        self.carryover.prev_depth = IGNORE_DEPTH;
        eqtb.set_dimen(DimenReg::PREV_DEPTH, IGNORE_DEPTH, false);
    }

    #[allow(clippy::too_many_arguments)]
    fn layout_conf_author_grid(
        &mut self,
        rich_author: &ferritex_vm::vm::AuthorBlock,
        author_pt: f64,
        author_bls: f64,
        row0_strut_h: Scaled,
        row_gap_pt: f64,
        equal_outer_fil: bool,
        fn_hsize: Scaled,
        eqtb: &mut Eqtb,
        fonts: &FontSystem,
        hyphen: &HyphenationDict,
        span: SourceSpan,
    ) {
        let pt = Scaled::from_pt_f64;
        let base_fk = FontKey::styled(FontStyle::Roman, pt(author_pt));
        let strut_h = pt(author_bls * 0.7);
        let strut_d = pt(author_bls * 0.3);
        let tabcolsep = pt(6.0);
        let avail = eqtb.dimen(DimenReg::HSIZE)
            - self.carryover.left_margin_extra
            - self.carryover.right_margin_extra;
        let min_gap = pt(12.0);

        enum GridCol {
            RowBreak,
            Col(Scaled, Vec<(LayoutBox, Scaled, Scaled)>),
        }

        let mut items: Vec<GridCol> = Vec::new();
        for col in &rich_author.columns {
            if col.len() == 1 && col[0].plain_text == "\x1C" {
                items.push(GridCol::RowBreak);
                continue;
            }
            let mut rows = Vec::new();
            let mut w = Scaled::ZERO;
            for (ri, row) in col.iter().enumerate() {
                if row.plain_text.starts_with('\x1B') {
                    continue;
                }
                let b = self.rich_inline_hbox(&row.items, base_fk, fn_hsize, eqtb, fonts, hyphen, span);
                w = w.max(b.width);
                let target_h = if ri == 0 {
                    strut_h.max(row0_strut_h)
                } else {
                    strut_h
                };
                let (h, d) = (b.height.max(target_h), b.depth.max(strut_d));
                rows.push((b, h, d));
            }
            if !rows.is_empty() && rows.iter().any(|r| r.0.width.sp() > 0) {
                items.push(GridCol::Col(w + tabcolsep + tabcolsep, rows));
            }
        }

        let mut lines: Vec<Vec<(Scaled, Vec<(LayoutBox, Scaled, Scaled)>)>> = vec![Vec::new()];
        let mut used = Scaled::ZERO;
        for item in items {
            match item {
                GridCol::RowBreak => {
                    if !lines.last().unwrap().is_empty() {
                        lines.push(Vec::new());
                        used = Scaled::ZERO;
                    }
                }
                GridCol::Col(w, rows) => {
                    let cur = lines.last_mut().unwrap();
                    let need = if cur.is_empty() { w } else { used + min_gap + w };
                    if !cur.is_empty() && need > avail {
                        lines.push(vec![(w, rows)]);
                        used = w;
                    } else {
                        cur.push((w, rows));
                        used = need;
                    }
                }
            }
        }
        lines.retain(|l| !l.is_empty());
        if lines.is_empty() {
            return;
        }

        let saved_bs = eqtb.skip(SkipReg::BASELINESKIP);
        let saved_ls = eqtb.skip(SkipReg::LINESKIP);
        eqtb.set_skip(SkipReg::BASELINESKIP, GlueSpec::fixed(pt(author_bls)), false);
        eqtb.set_skip(SkipReg::LINESKIP, GlueSpec::fixed(pt(2.0)), false);

        for (li, line) in lines.into_iter().enumerate() {
            if li > 0 && row_gap_pt > 0.0 {
                self.push_vertical_glue(GlueSpec::fixed(pt(row_gap_pt)), false, span);
            }
            let k = line.len() as i32;
            let natural_cols: Scaled = line.iter().fold(Scaled::ZERO, |a, (w, _)| a + *w);
            let rem = (avail - natural_cols).max(Scaled::ZERO).sp() as f64;
            let (side, between) = if k <= 1 {
                (Scaled::from_sp((rem * 0.5).round() as i32), Scaled::ZERO)
            } else if equal_outer_fil {
                // `acl2016.sty`: `2fil` outer margins and `2fil` (`+ 1in` natural) between columns.
                let unit = rem / ((k + 1) as f64);
                let s = Scaled::from_sp(unit.round() as i32);
                (s, s)
            } else {
                // `neurips` / `nips` / `arxiv.sty`: `1fil` outer margins and `2fil` (`\hfil\linebreak[0]\hfil`) between columns!
                let unit = rem / ((2 * k) as f64);
                (
                    Scaled::from_sp(unit.round() as i32),
                    Scaled::from_sp((2.0 * unit).round() as i32),
                )
            };

            let mut elements = Vec::new();
            let mut x = side;
            let mut height = Scaled::ZERO;
            let mut depth = Scaled::ZERO;
            for (ci, (w, rows)) in line.iter().enumerate() {
                if ci > 0 {
                    x += between;
                }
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

    #[allow(clippy::too_many_arguments)]
    fn layout_conf_style_maketitle(
        &mut self,
        cls_flags: i32,
        cls_kind: i32,
        rich_title: &[ferritex_vm::vm::TitleInline],
        rich_author: &ferritex_vm::vm::AuthorBlock,
        rich_date: &[ferritex_vm::vm::TitleInline],
        fn_hsize: Scaled,
        eqtb: &mut Eqtb,
        fonts: &FontSystem,
        hyphen: &HyphenationDict,
        span: SourceSpan,
    ) {
        let pt = Scaled::from_pt_f64;
        if !self.carryover.has_boxes_on_page {
            if !self.in_spanning_header {
                let top = eqtb.skip(SkipReg::TOPSKIP).width;
                self.push_vertical_glue(GlueSpec::fixed(top), false, span);
            }
            self.carryover.has_boxes_on_page = true;
            self.carryover.prev_depth = Scaled::ZERO;
            eqtb.set_dimen(DimenReg::PREV_DEPTH, Scaled::ZERO, false);
        }

        // Suppress ambient `\parskip` (`5.5pt`..`6pt` in NeurIPS / `arxiv.sty` / ICML) inside `\@maketitle`
        // so all vertical rules and inter-block skips match TeX's `\@toptitlebar` / `\@bottomtitlebar`.
        let saved_parskip = eqtb.skip(SkipReg::PARSKIP);
        eqtb.set_skip(SkipReg::PARSKIP, GlueSpec::ZERO, false);

        match cls_kind {
            CONF_CLS_NEURIPS => {
                // `neurips_2020.sty` / `nips12submit_e.sty`:
                // `0.1in` (`7.23pt`) -> `4pt` rule -> `0.25in` (`18.07pt`) -> `17.28/20` Bold centered title
                // -> `0.29in - 5.5pt` (`15.46pt`) -> `1pt` rule -> `0.09in` (`6.5pt`) + `24pt` row-0 strut -> `0.3in` (`21.68pt`).
                self.push_vertical_glue(GlueSpec::fixed(pt(7.23)), false, span);
                self.push_maketitle_rule(pt(4.0), eqtb, span);
                self.push_vertical_glue(GlueSpec::fixed(pt(18.07)), false, span);
                if !rich_title.is_empty() {
                    self.typeset_rich_standalone_block(
                        rich_title,
                        FontKey::styled(FontStyle::Bold, pt(17.28)),
                        pt(20.0),
                        true,
                        false,
                        fn_hsize,
                        eqtb,
                        fonts,
                        hyphen,
                        span,
                    );
                }
                self.push_vertical_glue(GlueSpec::fixed(pt(15.46)), false, span);
                self.push_maketitle_rule(pt(1.0), eqtb, span);
                self.push_vertical_glue(GlueSpec::fixed(pt(6.5)), false, span);
                self.layout_conf_author_grid(
                    rich_author,
                    10.0,
                    11.0,
                    pt(24.0),
                    0.0,
                    false,
                    fn_hsize,
                    eqtb,
                    fonts,
                    hyphen,
                    span,
                );
                self.push_vertical_glue(GlueSpec::fixed(pt(21.68)), false, span);

                if (cls_flags & CONF_FLAG_PREPRINT) != 0 {
                    let fk = FontKey::styled(FontStyle::Roman, pt(9.0));
                    let mbox = self.text_box(
                        "Preprint. Under review.",
                        fk,
                        eqtb.color_rgba(),
                        span,
                        fonts,
                    );
                    let line = BrokenLine {
                        width: fn_hsize,
                        height: mbox.height.max(pt(7.0)),
                        depth: mbox.depth.max(pt(2.0)),
                        left_offset: Scaled::ZERO,
                        elements: mbox.elements,
                        vadjusts: Vec::new(),
                        footnotes: Vec::new(),
                        span,
                    };
                    let vitems = vec![
                        VItem::Glue {
                            spec: GlueSpec::fixed(pt(6.0)),
                            discardable: false,
                            span,
                        },
                        VItem::Line(line),
                    ];
                    self.enqueue_or_place_float("b", false, vitems, pt(16.0), eqtb);
                }
            }
            CONF_CLS_ARXIV_STY => {
                // `arxiv.sty`: `2pt` top rule -> `17.28/20` small-caps Roman centered title -> `2pt` bottom rule
                // -> `0.1in + 0.09in` (`13.73pt`) + `24pt` row-0 strut -> `0.4in` (`28.9pt`) -> `10pt` `\today` -> `0.2in` (`14.45pt`).
                self.push_vertical_glue(GlueSpec::fixed(pt(7.23)), false, span);
                self.push_maketitle_rule(pt(2.0), eqtb, span);
                self.push_vertical_glue(GlueSpec::fixed(pt(18.07)), false, span);
                if !rich_title.is_empty() {
                    self.typeset_rich_standalone_block(
                        rich_title,
                        FontKey::styled(FontStyle::Roman, pt(17.28)),
                        pt(20.0),
                        true,
                        false,
                        fn_hsize,
                        eqtb,
                        fonts,
                        hyphen,
                        span,
                    );
                }
                self.push_vertical_glue(GlueSpec::fixed(pt(15.46)), false, span);
                self.push_maketitle_rule(pt(2.0), eqtb, span);
                self.push_vertical_glue(GlueSpec::fixed(pt(13.73)), false, span);
                self.layout_conf_author_grid(
                    rich_author,
                    10.0,
                    11.0,
                    pt(24.0),
                    0.0,
                    false,
                    fn_hsize,
                    eqtb,
                    fonts,
                    hyphen,
                    span,
                );
                if !rich_date.is_empty() {
                    self.push_vertical_glue(GlueSpec::fixed(pt(24.0)), false, span);
                    self.typeset_rich_standalone_block(
                        rich_date,
                        FontKey::styled(FontStyle::Roman, pt(10.0)),
                        pt(11.0),
                        true,
                        false,
                        fn_hsize,
                        eqtb,
                        fonts,
                        hyphen,
                        span,
                    );
                    self.push_vertical_glue(GlueSpec::fixed(pt(14.45)), false, span);
                } else {
                    self.push_vertical_glue(GlueSpec::fixed(pt(21.68)), false, span);
                }
            }
            CONF_CLS_INTERSPEECH => {
                // `INTERSPEECH2018.sty`: `9pt` -> `14.4/17` Bold centered title -> `14pt` -> `12/13.3` Italic `\name`
                // -> `11pt` -> `12/13.3` Roman `\address` -> `3pt` -> `9/10.45` Typewriter `\email` -> `15pt`.
                self.push_vertical_glue(GlueSpec::fixed(pt(9.0)), false, span);
                if !rich_title.is_empty() {
                    self.typeset_rich_standalone_block(
                        rich_title,
                        FontKey::styled(FontStyle::Bold, pt(14.4)),
                        pt(17.1),
                        true,
                        false,
                        fn_hsize,
                        eqtb,
                        fonts,
                        hyphen,
                        span,
                    );
                }
                let mut name_rows = Vec::new();
                let mut addr_rows = Vec::new();
                let mut email_rows = Vec::new();
                for col in &rich_author.columns {
                    for row in col {
                        if row.items.is_empty() {
                            continue;
                        }
                        if row.plain_text.starts_with('\x1B') {
                            email_rows.push(&row.items);
                        } else if row.is_affiliation {
                            addr_rows.push(&row.items);
                        } else {
                            name_rows.push(&row.items);
                        }
                    }
                }
                if !name_rows.is_empty() {
                    self.push_vertical_glue(GlueSpec::fixed(pt(14.0)), false, span);
                    for items in name_rows {
                        self.typeset_rich_standalone_block(
                            items,
                            FontKey::styled(FontStyle::Roman, pt(12.0)),
                            pt(13.3),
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
                if !addr_rows.is_empty() {
                    self.push_vertical_glue(GlueSpec::fixed(pt(11.0)), false, span);
                    for items in addr_rows {
                        self.typeset_rich_standalone_block(
                            items,
                            FontKey::styled(FontStyle::Roman, pt(12.0)),
                            pt(13.3),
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
                if !email_rows.is_empty() {
                    self.push_vertical_glue(GlueSpec::fixed(pt(3.0)), false, span);
                    for items in email_rows {
                        self.typeset_rich_standalone_block(
                            items,
                            FontKey::styled(FontStyle::Roman, pt(12.0)),
                            pt(10.5),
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
                self.push_vertical_glue(GlueSpec::fixed(pt(9.0)), false, span);
            }
            CONF_CLS_SPCONF => {
                // `spconf.sty` / `locata.sty`: optional workshop header -> `12/13.3` Bold UPPERCASE centered title
                // -> `15pt` -> side-by-side equal-width (`avail / k`) author columns (`\twoauthors`, `\threeauthors`)
                // or full-width centered `\name` + `\address` -> `16pt`.
                let avail = eqtb.dimen(DimenReg::HSIZE)
                    - self.carryover.left_margin_extra
                    - self.carryover.right_margin_extra;
                if (cls_flags & CONF_FLAG_LOCATA_HDR) != 0 {
                    let hdr_fk = FontKey::styled(FontStyle::Roman, pt(8.0));
                    let col = eqtb.color_rgba();
                    let mut lbox = self.text_box(
                        "LOCATA Challenge Workshop, a satellite event of IWAENC 2018",
                        hdr_fk,
                        col,
                        span,
                        fonts,
                    );
                    let mut rbox = self.text_box(
                        "September 17-20, 2018, Tokyo, Japan",
                        hdr_fk,
                        col,
                        span,
                        fonts,
                    );
                    let raise_y = -pt(26.0);
                    let mut hdr_els = Vec::new();
                    for el in &mut lbox.elements {
                        if let LayoutElement::GlyphRun { baseline_y, .. } = el {
                            *baseline_y += raise_y;
                        }
                    }
                    let rx = (avail - rbox.width).max(Scaled::ZERO);
                    for el in &mut rbox.elements {
                        if let LayoutElement::GlyphRun { x, baseline_y, .. } = el {
                            *x += rx;
                            *baseline_y += raise_y;
                        }
                    }
                    hdr_els.extend(lbox.elements);
                    hdr_els.extend(rbox.elements);
                    self.carryover.pending_vitems.push(VItem::Line(BrokenLine {
                        width: avail,
                        height: Scaled::ZERO,
                        depth: Scaled::ZERO,
                        left_offset: self.carryover.left_margin_extra,
                        elements: hdr_els,
                        vadjusts: Vec::new(),
                        footnotes: Vec::new(),
                        span,
                    }));
                }

                self.push_vertical_glue(GlueSpec::fixed(pt(10.0)), false, span);
                if !rich_title.is_empty() {
                    self.typeset_rich_standalone_block(
                        rich_title,
                        FontKey::styled(FontStyle::Bold, pt(12.0)),
                        pt(13.8),
                        true,
                        true,
                        fn_hsize,
                        eqtb,
                        fonts,
                        hyphen,
                        span,
                    );
                }

                let non_email_cols: Vec<&Vec<ferritex_vm::vm::AuthorRow>> = rich_author
                    .columns
                    .iter()
                    .filter(|c| c.iter().any(|r| !r.plain_text.starts_with('\x1B') && !r.items.is_empty()))
                    .collect();

                if non_email_cols.len() >= 2 {
                    self.push_vertical_glue(GlueSpec::fixed(pt(15.0)), false, span);
                    let k = non_email_cols.len() as i32;
                    let col_slot_w = Scaled::from_sp(avail.sp() / k);
                    let base_fk = FontKey::styled(FontStyle::Roman, pt(12.0));
                    let strut_h = pt(9.3);
                    let strut_d = pt(4.0);
                    let mut elements = Vec::new();
                    let mut max_h = Scaled::ZERO;
                    let mut max_d = Scaled::ZERO;

                    for (ci, col) in non_email_cols.iter().enumerate() {
                        let slot_x = Scaled::from_sp(col_slot_w.sp() * (ci as i32));
                        let mut y = Scaled::ZERO;
                        let mut saw_affil = false;
                        let mut prev_d = Scaled::ZERO;
                        let mut first_h = Scaled::ZERO;
                        for (ri, row) in col.iter().enumerate() {
                            if row.plain_text.starts_with('\x1B') || row.items.is_empty() {
                                continue;
                            }
                            let b = self.rich_inline_hbox(
                                &row.items,
                                base_fk,
                                fn_hsize,
                                eqtb,
                                fonts,
                                hyphen,
                                span,
                            );
                            let h = b.height.max(strut_h);
                            let d = b.depth.max(strut_d);
                            if ri == 0 {
                                first_h = h;
                            } else {
                                y += prev_d + h;
                                if row.is_affiliation && !saw_affil {
                                    saw_affil = true;
                                    y += pt(10.0);
                                }
                            }
                            let bx = slot_x + Scaled::from_sp((col_slot_w.sp() - b.width.sp()) / 2);
                            blit_box(&mut elements, &b, bx, y);
                            prev_d = d;
                        }
                        max_h = max_h.max(first_h);
                        max_d = max_d.max(y + prev_d);
                    }
                    self.append_line_to_vlist(
                        BrokenLine {
                            width: avail,
                            height: max_h,
                            depth: max_d,
                            left_offset: self.carryover.left_margin_extra,
                            elements,
                            vadjusts: Vec::new(),
                            footnotes: Vec::new(),
                            span,
                        },
                        eqtb,
                    );
                } else if let Some(col) = non_email_cols.first() {
                    self.push_vertical_glue(GlueSpec::fixed(pt(15.0)), false, span);
                    let mut saw_affil = false;
                    for row in *col {
                        if row.plain_text.starts_with('\x1B') || row.items.is_empty() {
                            continue;
                        }
                        if row.is_affiliation && !saw_affil {
                            saw_affil = true;
                            self.push_vertical_glue(GlueSpec::fixed(pt(10.0)), false, span);
                        }
                        self.typeset_rich_standalone_block(
                            &row.items,
                            FontKey::styled(FontStyle::Roman, pt(12.0)),
                            pt(13.3),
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
                self.push_vertical_glue(GlueSpec::fixed(pt(16.0)), false, span);
            }
            CONF_CLS_ACL => {
                // `acl2016.sty`: `\vbox to \titlebox` (`5cm = 142.26pt` default, adjusted by `\addtolength\titlebox{...}`).
                let tb_half_pt = (cls_flags >> 22) & 0x1FF;
                let target_tb = pt(if tb_half_pt > 0 {
                    (tb_half_pt as f64) * 0.5
                } else {
                    142.26
                });
                let start_h = vlist_natural_height(&self.carryover.pending_vitems);
                self.push_vertical_glue(GlueSpec::fixed(pt(4.5)), false, span);
                if !rich_title.is_empty() {
                    self.typeset_rich_standalone_block(
                        rich_title,
                        FontKey::styled(FontStyle::Bold, pt(14.4)),
                        pt(16.0),
                        true,
                        false,
                        fn_hsize,
                        eqtb,
                        fonts,
                        hyphen,
                        span,
                    );
                }
                self.push_vertical_glue(GlueSpec::fixed(pt(10.0)), false, span);
                self.layout_conf_author_grid(
                    rich_author,
                    12.0,
                    14.0,
                    pt(9.8),
                    12.0,
                    true,
                    fn_hsize,
                    eqtb,
                    fonts,
                    hyphen,
                    span,
                );
                let used_h = vlist_natural_height(&self.carryover.pending_vitems) - start_h;
                let rem_post = (target_tb - used_h).max(pt(14.0));
                self.push_vertical_glue(GlueSpec::fixed(rem_post), false, span);
            }
            _ => {
                // `CONF_CLS_ICML` (`25`): `1pt` top rule -> `14.4/16.5` Bold centered title -> `1pt` bottom rule -> authors.
                self.push_vertical_glue(GlueSpec::fixed(pt(6.0)), false, span);
                self.push_maketitle_rule(pt(1.0), eqtb, span);
                self.push_vertical_glue(GlueSpec::fixed(pt(10.0)), false, span);
                if !rich_title.is_empty() {
                    self.typeset_rich_standalone_block(
                        rich_title,
                        FontKey::styled(FontStyle::Bold, pt(14.4)),
                        pt(16.5),
                        true,
                        false,
                        fn_hsize,
                        eqtb,
                        fonts,
                        hyphen,
                        span,
                    );
                }
                self.push_vertical_glue(GlueSpec::fixed(pt(10.0)), false, span);
                self.push_maketitle_rule(pt(1.0), eqtb, span);
                self.push_vertical_glue(GlueSpec::fixed(pt(8.0)), false, span);
                self.layout_conf_author_grid(
                    rich_author,
                    10.0,
                    12.0,
                    pt(16.0),
                    6.0,
                    false,
                    fn_hsize,
                    eqtb,
                    fonts,
                    hyphen,
                    span,
                );
                self.push_vertical_glue(GlueSpec::fixed(pt(14.0)), false, span);
            }
        }

        eqtb.set_skip(SkipReg::PARSKIP, saved_parskip, false);
    }

    #[allow(clippy::too_many_arguments)]
    fn layout_acm_or_sigalt_maketitle(
        &mut self,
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
        let pt = Scaled::from_pt_f64;
        let class_pt = eqtb.count(CountReg::CLASS_PT);
        let cls_flags = eqtb.count(LAYOUT_CLASS_REG);
        let is_sigalt = (cls_flags & LAYOUT_FLAG_SIG_ALTERNATE) != 0;
        let is_journal = !is_sigalt && (cls_flags & LAYOUT_FLAG_ACM_JOURNAL) != 0;
        let is_large = !is_sigalt && (cls_flags & LAYOUT_FLAG_ACM_LARGE) != 0;
        let is_sigconf = !is_sigalt && (cls_flags & LAYOUT_FLAG_ACM_SIGCONF) != 0;

        if !self.carryover.has_boxes_on_page {
            if !self.in_spanning_header && !is_journal {
                let top = eqtb.skip(SkipReg::TOPSKIP).width;
                self.push_vertical_glue(GlueSpec::fixed(top), false, span);
            }
            self.carryover.has_boxes_on_page = true;
            self.carryover.prev_depth = Scaled::ZERO;
            eqtb.set_dimen(DimenReg::PREV_DEPTH, Scaled::ZERO, false);
        }

        if is_sigalt {
            // `sig-alternate` / `sig-alternate-05-2015`:
            // `18pt/20pt` bold sans-serif (`phvb7t`/`cmssbx10`) centered title, `10pt` skip,
            // up to 3 horizontal author columns per row (`12pt/14pt` `phvr7t`/`cmss10` name/email,
            // `10pt/12pt` `phvr7t`/`cmss10` `\affaddr`), `10pt` post-author skip.
            self.push_vertical_glue(GlueSpec::fixed(pt(6.0)), false, span);
            if !rich_title.is_empty() {
                let title_fk = Self::find_named_or_styled_font(
                    fonts,
                    &["phvb7t", "cmssbx10"],
                    FontStyle::Bold,
                    pt(18.0),
                );
                self.typeset_rich_standalone_block(
                    rich_title,
                    title_fk,
                    pt(20.0),
                    true,
                    false,
                    fn_hsize,
                    eqtb,
                    fonts,
                    hyphen,
                    span,
                );
            }
            let au_fk = Self::find_named_or_styled_font(
                fonts,
                &["phvr7t", "cmss10"],
                FontStyle::Roman,
                pt(12.0),
            );
            let aff_fk = Self::find_named_or_styled_font(
                fonts,
                &["phvr7t", "cmss10"],
                FontStyle::Roman,
                pt(10.0),
            );
            if !rich_author.columns.is_empty() {
                self.push_vertical_glue(GlueSpec::fixed(pt(10.0)), false, span);
                self.layout_acm_author_columns_grid(
                    &rich_author.columns,
                    au_fk,
                    pt(13.5),
                    aff_fk,
                    pt(11.5),
                    3,
                    fn_hsize,
                    eqtb,
                    fonts,
                    hyphen,
                    span,
                );
            }
            if !date.trim().is_empty() && !rich_date.is_empty() {
                self.push_vertical_glue(GlueSpec::fixed(pt(6.0)), false, span);
                self.typeset_rich_standalone_block(
                    rich_date,
                    au_fk,
                    pt(14.0),
                    true,
                    false,
                    fn_hsize,
                    eqtb,
                    fonts,
                    hyphen,
                    span,
                );
            }
            self.push_vertical_glue(GlueSpec::fixed(pt(10.0)), false, span);
            return;
        }

        if is_journal {
            // `acmlarge` / `acmsmall` / `manuscript` (`\@mktitle@i` + `\@mkauthors@i`):
            // flush-left bold sans-serif title (`14.4pt/17pt` or `12pt/15pt`), `16pt` skip,
            // flush-left wrapped author+affiliation rows (`14pt` baselineskip), `9pt` post-author skip.
            let (t_pt, t_bls) = if !is_large && class_pt == 9 {
                (12.0, 15.0)
            } else {
                (14.4, 17.0)
            };
            if !rich_title.is_empty() {
                let title_fk = Self::find_named_or_styled_font(
                    fonts,
                    &["LinBiolinumTB-tlf-ot1", "cmssbx10"],
                    FontStyle::Bold,
                    pt(t_pt),
                );
                self.typeset_rich_standalone_block(
                    rich_title,
                    title_fk,
                    pt(t_bls),
                    false,
                    false,
                    fn_hsize,
                    eqtb,
                    fonts,
                    hyphen,
                    span,
                );
            }
            let (body_pt, row_bls) = if !is_large && class_pt == 9 {
                (9.0, 13.0)
            } else {
                (10.0, 14.0)
            };
            let row_fk = FontKey::styled(FontStyle::Roman, pt(body_pt));
            let mut emitted_any = false;
            for col in &rich_author.columns {
                for row in col {
                    if row.items.is_empty() {
                        continue;
                    }
                    if !emitted_any {
                        self.push_vertical_glue(GlueSpec::fixed(pt(16.0)), false, span);
                        emitted_any = true;
                    }
                    self.typeset_rich_standalone_block(
                        &row.items,
                        row_fk,
                        pt(row_bls),
                        false,
                        false,
                        fn_hsize,
                        eqtb,
                        fonts,
                        hyphen,
                        span,
                    );
                }
            }
            self.push_vertical_glue(GlueSpec::fixed(pt(9.0)), false, span);
            return;
        }

        // `acmart` / `aamas` conference (`sigconf`, `sigplan`, `sigchi`):
        // centered bold sans-serif (`LinBiolinumTB`, `17.28pt/20pt` for `sigconf`/`aamas`)
        // or bold serif (`17.28pt/20pt` for `sigplan`) title, `8pt` skip, centered or
        // up-to-3-column author groups (`12pt/14pt` name, `10pt/12pt` upright affiliation/email).
        self.push_vertical_glue(GlueSpec::fixed(pt(2.0)), false, span);
        if !rich_title.is_empty() {
            let title_fk = if is_sigconf {
                Self::find_named_or_styled_font(
                    fonts,
                    &["LinBiolinumTB-tlf-ot1", "cmssbx10"],
                    FontStyle::Bold,
                    pt(17.28),
                )
            } else {
                FontKey::styled(FontStyle::Bold, pt(17.28))
            };
            self.typeset_rich_standalone_block(
                rich_title,
                title_fk,
                pt(20.5),
                true,
                false,
                fn_hsize,
                eqtb,
                fonts,
                hyphen,
                span,
            );
        }

        let au_fk = FontKey::styled(FontStyle::Roman, pt(12.0));
        let aff_fk = FontKey::styled(FontStyle::Roman, pt(10.0));
        if rich_author.columns.len() == 1 {
            self.push_vertical_glue(GlueSpec::fixed(pt(8.0)), false, span);
            for row in &rich_author.columns[0] {
                if row.items.is_empty() {
                    continue;
                }
                let (fk, bls) = if row.is_affiliation {
                    (aff_fk, pt(11.5))
                } else {
                    (au_fk, pt(14.0))
                };
                self.typeset_rich_standalone_block(
                    &row.items,
                    fk,
                    bls,
                    true,
                    false,
                    fn_hsize,
                    eqtb,
                    fonts,
                    hyphen,
                    span,
                );
            }
        } else if rich_author.columns.len() >= 2 {
            self.push_vertical_glue(GlueSpec::fixed(pt(8.0)), false, span);
            self.layout_acm_author_columns_grid(
                &rich_author.columns,
                au_fk,
                pt(14.0),
                aff_fk,
                pt(11.5),
                3,
                fn_hsize,
                eqtb,
                fonts,
                hyphen,
                span,
            );
        }
        if !date.trim().is_empty() && !rich_date.is_empty() {
            self.push_vertical_glue(GlueSpec::fixed(pt(6.0)), false, span);
            self.typeset_rich_standalone_block(
                rich_date,
                aff_fk,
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
        self.push_vertical_glue(GlueSpec::fixed(pt(8.0)), false, span);
    }

    #[allow(clippy::too_many_arguments)]
    fn layout_acm_author_columns_grid(
        &mut self,
        raw_cols: &[Vec<ferritex_vm::vm::AuthorRow>],
        au_fk: FontKey,
        au_bls: Scaled,
        aff_fk: FontKey,
        aff_bls: Scaled,
        max_per_row: usize,
        fn_hsize: Scaled,
        eqtb: &mut Eqtb,
        fonts: &FontSystem,
        hyphen: &HyphenationDict,
        span: SourceSpan,
    ) {
        let pt = Scaled::from_pt_f64;
        let tabcolsep = pt(5.0);
        let au_strut_h = Scaled::from_sp((au_bls.sp() as f64 * 0.72).round() as i32);
        let au_strut_d = au_bls - au_strut_h;
        let aff_strut_h = Scaled::from_sp((aff_bls.sp() as f64 * 0.72).round() as i32);
        let aff_strut_d = aff_bls - aff_strut_h;

        let mut columns: Vec<(Scaled, Vec<(LayoutBox, Scaled, Scaled)>)> = Vec::new();
        for col in raw_cols {
            let mut rows = Vec::new();
            let mut w = Scaled::ZERO;
            for row in col {
                if row.items.is_empty() {
                    continue;
                }
                let (fk, sh, sd) = if row.is_affiliation {
                    (aff_fk, aff_strut_h, aff_strut_d)
                } else {
                    (au_fk, au_strut_h, au_strut_d)
                };
                let b = self.rich_inline_hbox(&row.items, fk, fn_hsize, eqtb, fonts, hyphen, span);
                w = w.max(b.width);
                let (rh, rd) = (b.height.max(sh), b.depth.max(sd));
                rows.push((b, rh, rd));
            }
            if !rows.is_empty() {
                columns.push((w + tabcolsep + tabcolsep, rows));
            }
        }
        if columns.is_empty() {
            return;
        }

        let avail = eqtb.dimen(DimenReg::HSIZE)
            - self.carryover.left_margin_extra
            - self.carryover.right_margin_extra;
        let gap = pt(12.0);
        let mut lines: Vec<Vec<usize>> = vec![Vec::new()];
        let mut used = Scaled::ZERO;
        for (i, (w, _)) in columns.iter().enumerate() {
            let cur = lines.last_mut().unwrap();
            let need = if cur.is_empty() { *w } else { used + gap + *w };
            if !cur.is_empty() && (cur.len() >= max_per_row || need > avail) {
                lines.push(vec![i]);
                used = *w;
            } else {
                cur.push(i);
                used = need;
            }
        }

        let saved_bs = eqtb.skip(SkipReg::BASELINESKIP);
        let saved_ls = eqtb.skip(SkipReg::LINESKIP);
        eqtb.set_skip(SkipReg::BASELINESKIP, GlueSpec::fixed(au_bls), false);
        eqtb.set_skip(SkipReg::LINESKIP, GlueSpec::fixed(pt(4.0)), false);

        for (li, line) in lines.into_iter().enumerate() {
            if li > 0 {
                self.push_vertical_glue(GlueSpec::fixed(pt(10.0)), false, span);
            }
            let natural: Scaled = line.iter().fold(Scaled::ZERO, |a, &i| a + columns[i].0)
                + Scaled::from_sp(gap.sp() * (line.len() as i32 - 1));
            let extra = (avail - natural).max(Scaled::ZERO).sp() as f64;
            let slots = (line.len() + 1) as f64;
            let pad = Scaled::from_sp((extra / slots).round() as i32);
            let between = gap + pad;
            let mut elements = Vec::new();
            let mut x = pad;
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
        3 => {
            let bls = if class_pt == 9 { 11.0 } else { 12.0 };
            let t = g(0.5 * bls, 0.2 * bls, 0.2 * bls);
            (t, t)
        }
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
        CONF_CLS_NEURIPS | CONF_CLS_ARXIV_STY => {
            (g(10.0, 2.0, 2.0), g(14.0, 2.0, 4.0), g(10.0, 2.0, 2.0))
        }
        CONF_CLS_INTERSPEECH => (g(10.0, 2.0, 2.0), g(15.0, 2.0, 4.0), g(10.0, 2.0, 2.0)),
        CONF_CLS_SPCONF | CONF_CLS_ICML => {
            (g(8.0, 2.0, 2.0), g(10.0, 2.0, 4.0), g(8.0, 2.0, 2.0))
        }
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

    #[test]
    fn aamas_and_acmart_sigconf_frontmatter_teaserfigure_and_incremental_parity() {
        let vfs = MemoryVfs::new();
        let make_doc = |cls: &str, body_word: &str| {
            format!(
                r#"\documentclass[sigconf]{{{cls}}}
\setcopyright{{acmlicensed}}
\acmDOI{{10.1145/3321707.3321721}}
\acmISBN{{978-1-4503-6111-8/19/07}}
\acmConference[GECCO '19]{{Genetic and Evolutionary Computation Conference}}{{July 13--17, 2019}}{{Prague}}
\acmYear{{2019}}
\acmPrice{{15.00}}
\begin{{document}}
\title{{Evolutionary Multi-sensor Fusion for Deep Learning}}
\author{{Alice Researcher}}
\authornote{{Equal contribution.}}
\affiliation{{\institution{{Stanford University}}\city{{Stanford}}\state{{CA}}\country{{USA}}}}
\email{{alice@stanford.edu}}
\author{{Bob Systems}}
\authornotemark[1]
\affiliation{{\institution{{MIT}}\city{{Cambridge}}\state{{MA}}\country{{USA}}}}
\email{{bob@mit.edu}}
\begin{{abstract}}
We study {body_word} collision-free navigation with guillemets \guillemotleft alpha\guillemotright.
\end{{abstract}}
\ccsdesc[500]{{Computing methodologies~Neural networks}}
\ccsdesc[300]{{Computing methodologies~Distributed artificial intelligence}}
\keywords{{AutoML; Multi-sensor Fusion; Reinforcement Learning}}
\begin{{teaserfigure}}
\rule{{400pt}}{{24pt}}
\caption{{Full-width teaser figure directly beneath the author block.}}
\end{{teaserfigure}}
\maketitle
\section{{Introduction}}
Body paragraph in column one and two with {body_word} measurements.
\clearpage
Second page body text for incremental parity verification.
\end{{document}}
"#
            )
        };

        for cls in ["aamas", "acmart"] {
            let v1 = make_doc(cls, "initial");
            let v2 = make_doc(cls, "updated");
            let mut eng = IncrementalEngine::new(&vfs);
            let res = eng.compile_cold(v1.as_bytes(), &vfs);
            let bad: Vec<_> = res
                .diagnostics
                .iter()
                .filter(|d| d.severity != ferritex_vm::Severity::Approximation)
                .collect();
            assert!(bad.is_empty(), "{cls} unexpected diagnostics: {bad:?}");
            assert_eq!(eng.pages().len(), 2, "{cls} page count");

            let p1 = &eng.pages()[0];
            let mut glyphs: Vec<(Scaled, Scaled, &str)> = Vec::new();
            for el in &p1.elements {
                if let LayoutElement::GlyphRun {
                    x,
                    baseline_y,
                    text,
                    ..
                } = el
                {
                    glyphs.push((*x, *baseline_y, text.as_str()));
                }
            }
            let all_text: String = glyphs.iter().map(|g| g.2).collect::<Vec<_>>().join(" ");
            assert!(!all_text.contains("December"), "{cls} printed \\today: {all_text}");

            let y_of = |needle: &str| -> Scaled {
                glyphs
                    .iter()
                    .find(|&&(_, _, t)| t.contains(needle))
                    .unwrap_or_else(|| panic!("{cls}: missing `{needle}` in {all_text}"))
                    .1
            };
            let y_title = y_of("Evolutionary");
            let y_alice = y_of("Alice");
            let y_bob = y_of("Bob");
            let y_teaser = y_of("Full-width");
            assert!(
                all_text.contains("CCS CONCEPTS") && all_text.contains("«alpha»"),
                "{cls}: expected CCS CONCEPTS and guillemets in {all_text}"
            );
            let y_abs = y_of("ABSTRACT");
            let y_ccs = y_of("CCS");
            assert_eq!(y_ccs, y_of("CONCEPTS"), "{cls}: CCS CONCEPTS on same baseline");
            let y_kw = y_of("KEYWORDS");
            let y_intro = y_of("INTRODUCTION");
            let y_note = y_of("Equal");

            // Alice and Bob sit side-by-side on the same author row!
            assert_eq!(y_alice, y_bob, "{cls}: expected 2-col side-by-side authors");
            assert!(y_title < y_alice, "{cls}: title before authors");
            assert!(y_alice < y_teaser, "{cls}: authors before spanning teaserfigure");
            assert!(y_teaser < y_abs, "{cls}: teaserfigure above Col-1 ABSTRACT");
            assert!(y_abs < y_ccs && y_ccs < y_kw, "{cls}: ABSTRACT < CCS CONCEPTS < KEYWORDS");
            assert!(y_kw < y_intro || y_intro > y_teaser, "{cls}: INTRODUCTION below header");
            assert!(y_abs < y_note, "{cls}: authornote at bottom of column 1, not above ABSTRACT");

            let _inc = eng.compile_incremental(v2.as_bytes(), &vfs);
            let mut oracle = IncrementalEngine::new(&vfs);
            oracle.compile_cold(v2.as_bytes(), &vfs);
            assert_eq!(eng.pages().len(), oracle.pages().len());
            for (a, b) in eng.pages().iter().zip(oracle.pages().iter()) {
                assert_eq!(a.content_hash, b.content_hash, "{cls} incremental hash mismatch");
            }
        }
    }

    #[test]
    fn acmart_acmlarge_journal_and_newpage_bibliography_do_not_overstretch() {
        let vfs = MemoryVfs::new();
        let src = r#"\documentclass[acmlarge]{acmart}
\begin{document}
\title{Syllabification of the Divine Comedy}
\author{Andrea Asperti}
\affiliation{\institution{University of Bologna}\department{DISI}\country{Italy}}
\email{andrea.asperti@unibo.it}
\author{Stefano Dal Bianco}
\affiliation{\institution{University of Siena}\country{Italy}}
\email{stefano.dalbianco@unisi.it}
\begin{abstract}
We provide a syllabification algorithm with guillemets «mezzo del cammin».
\end{abstract}
\maketitle
\section{Introduction}
The Divina Commedia is structured in hendecasyllables.
\newpage
\begin{thebibliography}{10}
\bibitem{b28} First reference item on short bibliography page before newpage.
\bibitem{b29} Second reference item right beneath the first item.
\bibitem{b30} Third reference item right beneath the second item.
\end{thebibliography}
\newpage
\appendix
\section{Inferno Canto I}
Appendix text after forced page break.
\end{document}
"#
        .as_bytes();
        let mut eng = IncrementalEngine::new(&vfs);
        let res = eng.compile_cold(src, &vfs);
        let bad: Vec<_> = res
            .diagnostics
            .iter()
            .filter(|d| d.severity != ferritex_vm::Severity::Approximation)
            .collect();
        assert!(bad.is_empty(), "diagnostics: {bad:?}");
        assert_eq!(eng.pages().len(), 3);

        // Page 1: uppercase journal authors + `Authors' addresses:` footnote, no `ABSTRACT` heading.
        let p1_text: String = eng.pages()[0]
            .elements
            .iter()
            .filter_map(|e| match e {
                LayoutElement::GlyphRun { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join(" ");
        assert!(p1_text.contains("ANDREA ASPERTI"), "p1={p1_text}");
        assert!(p1_text.contains("Authors' addresses:"), "p1={p1_text}");
        assert!(!p1_text.contains("ABSTRACT"), "acmlarge omits Abstract heading: {p1_text}");

        // Page 2: `[1]`, `[2]`, `[3]` bibliography items before `\newpage` must stay tightly packed
        // (`< 30pt` apart), NEVER stretched into 150pt+ blank gaps by `\flushbottom`!
        let p2 = &eng.pages()[1];
        let y_b1 = p2
            .elements
            .iter()
            .find_map(|e| match e {
                LayoutElement::GlyphRun { baseline_y, text, .. } if text.contains("[1]") => {
                    Some(*baseline_y)
                }
                _ => None,
            })
            .expect("missing [1] on bib page");
        let y_b2 = p2
            .elements
            .iter()
            .find_map(|e| match e {
                LayoutElement::GlyphRun { baseline_y, text, .. } if text.contains("[2]") => {
                    Some(*baseline_y)
                }
                _ => None,
            })
            .expect("missing [2] on bib page");
        let y_b3 = p2
            .elements
            .iter()
            .find_map(|e| match e {
                LayoutElement::GlyphRun { baseline_y, text, .. } if text.contains("[3]") => {
                    Some(*baseline_y)
                }
                _ => None,
            })
            .expect("missing [3] on bib page");
        let gap_12 = (y_b2 - y_b1).to_pt_f64();
        let gap_23 = (y_b3 - y_b2).to_pt_f64();
        assert!(
            gap_12 < 30.0 && gap_23 < 30.0,
            "bib items overstretched before \\newpage: gap_12={gap_12}pt, gap_23={gap_23}pt"
        );
    }

    #[test]
    fn sig_alternate_three_column_alignauthor_and_emails() {
        let vfs = MemoryVfs::new();
        let src = br#"\documentclass{sig-alternate-05-2015}
\conferenceinfo{KDD '16}{August 13--17, 2016, San Francisco, CA, USA}
\CopyrightYear{2016}
\acmPrice{\$15.00}
\title{Large Scale Multi-Objective Optimization}
\numberofauthors{4}
\author{
\alignauthor
Kinjal Basu\\
       \affaddr{Stanford University}\\
       \email{kinjal@stanford.edu}
\alignauthor
Ankan Saha\\
       \affaddr{LinkedIn Corporation}\\
       \email{asaha@linkedin.com}
\alignauthor
Shaunak Chatterjee\\
       \affaddr{LinkedIn Corporation}\\
       \email{shchatterjee@linkedin.com}
\alignauthor
Fourth Author\\
       \affaddr{MIT CSAIL}\\
       \email{fourth@mit.edu}
}
\ccsdesc[500]{Theory of computation~Mathematical optimization}
\begin{document}
\maketitle
\begin{abstract}
Multi-objective optimization for recommendation systems.
\end{abstract}
\printccsdesc
\keywords{Large scale optimization, variance reduction}
\section{Introduction}
Today most internet applications use data to optimize user experience.
\end{document}
"#;
        let mut eng = IncrementalEngine::new(&vfs);
        let res = eng.compile_cold(src, &vfs);
        let bad: Vec<_> = res
            .diagnostics
            .iter()
            .filter(|d| d.severity != ferritex_vm::Severity::Approximation)
            .collect();
        assert!(bad.is_empty(), "diagnostics: {bad:?}");

        let p1 = &eng.pages()[0];
        let mut glyphs: Vec<(Scaled, Scaled, &str)> = Vec::new();
        for el in &p1.elements {
            if let LayoutElement::GlyphRun {
                x,
                baseline_y,
                text,
                ..
            } = el
            {
                glyphs.push((*x, *baseline_y, text.as_str()));
            }
        }
        let all_text: String = glyphs.iter().map(|g| g.2).collect::<Vec<_>>().join(" ");
        assert!(!all_text.contains("December"), "sig-alternate printed \\today: {all_text}");
        assert!(all_text.contains("kinjal@stanford.edu"), "missing email 1: {all_text}");
        assert!(all_text.contains("asaha@linkedin.com"), "missing email 2: {all_text}");
        assert!(all_text.contains("shchatterjee@linkedin.com"), "missing email 3: {all_text}");
        assert!(all_text.contains("fourth@mit.edu"), "missing email 4: {all_text}");
        assert!(all_text.contains("1. INTRODUCTION"), "missing `1. INTRODUCTION`: {all_text}");

        let pos_of = |needle: &str| -> (Scaled, Scaled) {
            let g = glyphs
                .iter()
                .find(|&&(_, _, t)| t.contains(needle))
                .unwrap_or_else(|| panic!("missing `{needle}` in {all_text}"));
            (g.0, g.1)
        };
        let (x1, y1) = pos_of("Kinjal");
        let (x2, y2) = pos_of("Ankan");
        let (x3, y3) = pos_of("Shaunak");
        let (_x4, y4) = pos_of("Fourth");
        assert_eq!(y1, y2, "authors 1 & 2 on same row");
        assert_eq!(y2, y3, "authors 2 & 3 on same row");
        assert!(x1 < x2 && x2 < x3, "authors 1, 2, 3 ordered left-to-right: {x1:?}, {x2:?}, {x3:?}");
        assert!(y4 > y1, "4th author wraps to second row: {y4:?} vs {y1:?}");
    }
}
