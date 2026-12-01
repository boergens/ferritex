use ferritex_core::{Eqtb, FontStyle, GlueOrder, GlueSpec, HyphenationDict, Scaled, SourceSpan};
use ferritex_fonts::FontSystem;

use crate::boxes::{BrokenLine, HItem, LayoutElement};
use crate::math_layout::blit_box;

#[derive(Clone, Copy, Debug)]
pub struct ParagraphParams {
    pub hsize: Scaled,
    pub left_margin: Scaled,
    pub right_margin: Scaled,
    pub first_line_indent: Scaled,
    pub pretolerance: i32,
    pub tolerance: i32,
    pub emergency_stretch: Scaled,
    pub line_penalty: i32,
    pub hyphen_penalty: i32,
    pub left_hyphen_min: usize,
    pub right_hyphen_min: usize,
    pub centered: bool,
    pub protrude_chars: bool,
    pub adjust_spacing: bool,
    pub expand_stretch_milli: i32,
    pub expand_shrink_milli: i32,
    pub expand_step_milli: i32,
}

impl Default for ParagraphParams {
    fn default() -> Self {
        Self {
            hsize: Scaled::from_pt_int(390),
            left_margin: Scaled::ZERO,
            right_margin: Scaled::ZERO,
            first_line_indent: Scaled::from_pt_int(15),
            pretolerance: 100,
            tolerance: 200,
            emergency_stretch: Scaled::from_pt_int(12),
            line_penalty: 10,
            hyphen_penalty: 50,
            left_hyphen_min: 2,
            right_hyphen_min: 3,
            centered: false,
            protrude_chars: false,
            adjust_spacing: false,
            expand_stretch_milli: 0,
            expand_shrink_milli: 0,
            expand_step_milli: 5,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct ActiveNode {
    index: usize,
    line_num: usize,
    fitness: u8,
    ended_with_hyphen: bool,
    total_demerits: i64,
    prev_active: Option<usize>,
    sum_w: Scaled,
    sum_stretch: Scaled,
    sum_shrink: Scaled,
}

/// Authentic Two-Pass Knuth–Plass Optimal Paragraph Breaker with Liang Hyphenation:
/// - Pass 1: Attempts unhyphenated breaking within `\pretolerance` (fast path!).
/// - Pass 2: Injects Knuth–Liang discretionary hyphen breakpoints (`hyphen.tex` trie)
///   and solves within `\tolerance` (falling back to `\emergencystretch` if needed).
pub fn break_paragraph(
    items: &[HItem],
    params: &ParagraphParams,
    hyphen_dict: Option<&HyphenationDict>,
    fonts: Option<&FontSystem>,
) -> Vec<BrokenLine> {
    break_paragraph_with_eqtb(items, params, hyphen_dict, fonts, None)
}

/// Knuth–Plass optimal paragraph breaker with `microtype` optical margin protrusion (`\lpcode`/`\rpcode`)
/// and Hermann Zapf (`hz`) font expansion (`\pdffontexpand`, `\efcode`).
pub fn break_paragraph_with_eqtb(
    items: &[HItem],
    params: &ParagraphParams,
    hyphen_dict: Option<&HyphenationDict>,
    fonts: Option<&FontSystem>,
    eqtb: Option<&Eqtb>,
) -> Vec<BrokenLine> {
    if items.is_empty() {
        return Vec::new();
    }

    let work_unhyphenated = build_working_hlist(items, params);
    if work_unhyphenated.is_empty() {
        return Vec::new();
    }

    let line_width =
        (params.hsize - params.left_margin - params.right_margin).max(Scaled::from_pt_int(36));

    // Pass 1: Unhyphenated `\pretolerance` pass
    if params.pretolerance >= 0 {
        if let Some(bp) = try_knuth_plass(
            &work_unhyphenated,
            line_width,
            params.pretolerance,
            Scaled::ZERO,
            params,
            fonts,
            eqtb,
        ) {
            return materialize_lines(&work_unhyphenated, &bp, line_width, params, fonts, eqtb);
        }
    }

    // Pass 2: Inject Liang discretionary hyphen breaks (`\patterns` + `\hyphenation`)
    let work_hyphenated = if let (Some(hdict), Some(fs)) = (hyphen_dict, fonts) {
        if hdict.pattern_count() > 0 || hdict.exception_count() > 0 {
            inject_liang_hyphens(&work_unhyphenated, hdict, fs, params)
        } else {
            work_unhyphenated
        }
    } else {
        work_unhyphenated
    };

    let breakpoints = try_knuth_plass(
        &work_hyphenated,
        line_width,
        params.tolerance.max(200),
        Scaled::ZERO,
        params,
        fonts,
        eqtb,
    )
    .or_else(|| {
        try_knuth_plass(
            &work_hyphenated,
            line_width,
            params.tolerance.max(1500),
            params.emergency_stretch.max(Scaled::from_pt_int(24)),
            params,
            fonts,
            eqtb,
        )
    })
    .unwrap_or_else(|| greedy_fallback_breaks(&work_hyphenated, line_width));

    materialize_lines(&work_hyphenated, &breakpoints, line_width, params, fonts, eqtb)
}

fn build_working_hlist(items: &[HItem], params: &ParagraphParams) -> Vec<HItem> {
    let tail_span = item_span(&items[items.len() - 1]);
    let mut work: Vec<HItem> = Vec::with_capacity(items.len() + 4);
    if params.first_line_indent.sp() != 0 && !params.centered {
        work.push(HItem::Kern {
            width: params.first_line_indent,
        });
    }
    work.extend_from_slice(items);
    while matches!(work.last(), Some(HItem::Glue { .. })) {
        work.pop();
    }
    if work.is_empty() {
        return Vec::new();
    }
    work.push(HItem::Penalty {
        penalty: 10_000,
        width: Scaled::ZERO,
        flagged: false,
        hyphen_font: None,
    });
    work.push(HItem::Glue {
        spec: if params.centered {
            GlueSpec::ZERO
        } else {
            GlueSpec::hfil()
        },
        span: tail_span,
    });
    work.push(HItem::Penalty {
        penalty: -10_000,
        width: Scaled::ZERO,
        flagged: false,
        hyphen_font: None,
    });
    work
}

/// Scans ASCII letter runs (ignoring internal `.tfm` kerns inside words!) and injects
/// discretionary `HItem::Penalty` hyphens at odd Liang weight positions.
fn inject_liang_hyphens(
    work: &[HItem],
    hdict: &HyphenationDict,
    fonts: &FontSystem,
    params: &ParagraphParams,
) -> Vec<HItem> {
    let mut out = Vec::with_capacity(work.len() + 32);
    let mut i = 0usize;

    while i < work.len() {
        if let HItem::Glyph { ch, .. } = &work[i] {
            if ch.is_ascii_alphabetic() {
                // Collect contiguous word slice (letters + intra-word kerns)
                let start = i;
                let mut letters = String::new();
                let mut letter_item_indices = Vec::new();
                while i < work.len() {
                    match &work[i] {
                        HItem::Glyph { ch: c2, .. } if c2.is_ascii_alphabetic() => {
                            letters.push(*c2);
                            letter_item_indices.push(i);
                            i += 1;
                        }
                        HItem::Kern { .. }
                            if i + 1 < work.len()
                                && matches!(&work[i + 1], HItem::Glyph { ch: c3, .. } if c3.is_ascii_alphabetic()) =>
                        {
                            i += 1;
                        }
                        _ => break,
                    }
                }

                let breaks = hdict.hyphenate(
                    &letters,
                    params.left_hyphen_min.max(1),
                    params.right_hyphen_min.max(1),
                );
                if breaks.is_empty() {
                    out.extend_from_slice(&work[start..i]);
                } else {
                    // Emit `work[start..i]`, inserting flagged hyphen penalties right before `letter_item_indices[brk]`
                    let mut next_brk_cursor = 0usize;
                    for idx in start..i {
                        if next_brk_cursor < breaks.len() {
                            let target_item_idx = letter_item_indices[breaks[next_brk_cursor]];
                            if idx == target_item_idx {
                                if let HItem::Glyph {
                                    font,
                                    color_rgba,
                                    span,
                                    ..
                                } = &work[idx]
                                {
                                    let hyph_w = fonts.glyph(*font, b'-').width;
                                    out.push(HItem::Penalty {
                                        penalty: params.hyphen_penalty,
                                        width: hyph_w,
                                        flagged: true,
                                        hyphen_font: Some((*font, *color_rgba, *span)),
                                    });
                                }
                                next_brk_cursor += 1;
                            }
                        }
                        out.push(work[idx].clone());
                    }
                }
                continue;
            }
        }
        out.push(work[i].clone());
        i += 1;
    }

    out
}

#[inline]
fn glyph_protrusion_sp(
    ch: char,
    font: ferritex_core::FontKey,
    glyph_w: Scaled,
    is_left: bool,
    fonts: Option<&FontSystem>,
    eqtb: Option<&Eqtb>,
) -> Scaled {
    let Some(eq) = eqtb else {
        return Scaled::ZERO;
    };
    let code = if is_left {
        eq.lpcode_for_char(ch)
    } else {
        eq.rpcode_for_char(ch)
    };
    if code == 0 {
        return Scaled::ZERO;
    }
    let em = fonts.map_or(font.size_sp, |fs| fs.em_quad(font));
    let max_mag = glyph_w.sp().abs().max(1);
    let raw = Scaled::xn_over_d(em.sp(), code as i64, 1000).sp();
    Scaled::from_sp(raw.clamp(-max_mag, max_mag))
}

fn try_knuth_plass(
    work: &[HItem],
    line_width: Scaled,
    tolerance: i32,
    emergency_stretch: Scaled,
    params: &ParagraphParams,
    fonts: Option<&FontSystem>,
    eqtb: Option<&Eqtb>,
) -> Option<Vec<(usize, usize)>> {
    let line_penalty = params.line_penalty;
    let use_protrude = params.protrude_chars && !params.centered && eqtb.is_some();
    let use_expand = params.adjust_spacing
        && !params.centered
        && (params.expand_stretch_milli > 0 || params.expand_shrink_milli > 0);

    let n = work.len();
    let mut cum_w = vec![Scaled::ZERO; n + 1];
    let mut cum_st = vec![Scaled::ZERO; n + 1];
    let mut cum_sh = vec![Scaled::ZERO; n + 1];
    let mut cum_fil = vec![0i32; n + 1];
    let mut item_lp = vec![Scaled::ZERO; n + 1];
    let mut last_rp_before = vec![Scaled::ZERO; n + 1];
    let mut cur_last_rp = Scaled::ZERO;

    for (i, item) in work.iter().enumerate() {
        cum_w[i + 1] = cum_w[i];
        cum_st[i + 1] = cum_st[i];
        cum_sh[i + 1] = cum_sh[i];
        cum_fil[i + 1] = cum_fil[i];
        match item {
            HItem::Glyph {
                ch, font, width, ..
            } => {
                cum_w[i + 1] += *width;
                if use_protrude {
                    item_lp[i] = glyph_protrusion_sp(*ch, *font, *width, true, fonts, eqtb);
                    cur_last_rp = glyph_protrusion_sp(*ch, *font, *width, false, fonts, eqtb);
                }
                if use_expand && font.style != FontStyle::Typewriter {
                    let ef = eqtb.map_or(1000, |eq| eq.efcode_for_char(*ch)).max(0) as i64;
                    if params.expand_stretch_milli > 0 && ef > 0 {
                        cum_st[i + 1] += Scaled::xn_over_d(
                            width.sp(),
                            (params.expand_stretch_milli as i64) * ef,
                            1_000_000,
                        );
                    }
                    if params.expand_shrink_milli > 0 && ef > 0 {
                        cum_sh[i + 1] += Scaled::xn_over_d(
                            width.sp(),
                            (params.expand_shrink_milli as i64) * ef,
                            1_000_000,
                        );
                    }
                }
            }
            HItem::Kern { width } => {
                cum_w[i + 1] += *width;
                if width.sp() != 0 {
                    cur_last_rp = Scaled::ZERO;
                }
            }
            HItem::Box(b) => {
                cum_w[i + 1] += b.width;
                cur_last_rp = Scaled::ZERO;
            }
            HItem::Glue { spec, .. } => {
                cum_w[i + 1] += spec.width;
                if spec.stretch_order == GlueOrder::Normal {
                    cum_st[i + 1] += spec.stretch;
                } else {
                    cum_fil[i + 1] += 1;
                }
                if spec.shrink_order == GlueOrder::Normal {
                    cum_sh[i + 1] += spec.shrink;
                }
            }
            HItem::Penalty { .. } | HItem::VAdjust { .. } => {}
        }
        last_rp_before[i + 1] = cur_last_rp;
    }

    let mut nodes: Vec<ActiveNode> = vec![ActiveNode {
        index: 0,
        line_num: 0,
        fitness: 1,
        ended_with_hyphen: false,
        total_demerits: 0,
        prev_active: None,
        sum_w: Scaled::ZERO,
        sum_stretch: Scaled::ZERO,
        sum_shrink: Scaled::ZERO,
    }];
    // Store `(break_item_idx, post_break_start_idx)` via parallel vec
    let mut break_at_for_node: Vec<usize> = vec![0];
    let mut active_indices: Vec<usize> = vec![0];

    for b in 0..n {
        if !is_legal_breakpoint(work, b) {
            continue;
        }
        let (pen, pen_w, is_flagged, hyph_rp) = match &work[b] {
            HItem::Penalty {
                penalty,
                width,
                flagged,
                hyphen_font,
            } => {
                let hrp = if use_protrude && *flagged {
                    if let Some((hfk, _, _)) = hyphen_font {
                        glyph_protrusion_sp('-', *hfk, *width, false, fonts, eqtb)
                    } else {
                        Scaled::ZERO
                    }
                } else {
                    Scaled::ZERO
                };
                (*penalty, *width, *flagged, hrp)
            }
            _ => (0, Scaled::ZERO, false, Scaled::ZERO),
        };

        let mut best_for_fitness: [Option<(i64, usize)>; 4] = [None; 4];
        let mut to_deactivate: Vec<usize> = Vec::new();

        for &act_pos in &active_indices {
            let a = nodes[act_pos];
            if a.index > b {
                continue;
            }
            let has_fil = (cum_fil[b] - cum_fil[a.index]) > 0;
            let lp_sp = if use_protrude {
                item_lp[a.index]
            } else {
                Scaled::ZERO
            };
            let rp_sp = if use_protrude && !has_fil && a.index < b {
                if is_flagged {
                    hyph_rp
                } else {
                    last_rp_before[b]
                }
            } else {
                Scaled::ZERO
            };

            let natural_w = (cum_w[b] - a.sum_w) + pen_w - lp_sp - rp_sp;
            let stretch = (cum_st[b] - a.sum_stretch) + emergency_stretch;
            let shrink = cum_sh[b] - a.sum_shrink;

            let diff = line_width - natural_w;
            let (ratio, badness) = if diff.sp() == 0 || (diff.sp() > 0 && has_fil) {
                (0.0, 0i64)
            } else if diff.sp() > 0 {
                if stretch.sp() <= 0 {
                    (100.0, 10_000i64)
                } else {
                    let r = (diff.sp() as f64) / (stretch.sp() as f64);
                    let b_val = ((100.0 * r * r * r).round() as i64).min(10_000);
                    (r, b_val)
                }
            } else {
                let shortfall = -diff.sp();
                if shortfall > shrink.sp() {
                    to_deactivate.push(act_pos);
                    if pen > -10_000 {
                        continue;
                    }
                    (-2.0, 10_000i64)
                } else if shrink.sp() <= 0 {
                    (0.0, 0i64)
                } else {
                    let r = (diff.sp() as f64) / (shrink.sp() as f64);
                    let b_val = ((100.0 * (-r) * (-r) * (-r)).round() as i64).min(10_000);
                    (r, b_val)
                }
            };

            if badness <= (tolerance as i64) || pen <= -10_000 {
                let fitness: u8 = if ratio < -0.5 {
                    0
                } else if ratio <= 0.5 {
                    1
                } else if ratio <= 1.0 {
                    2
                } else {
                    3
                };

                let base = (line_penalty as i64) + badness;
                let mut demerits = base * base;
                if pen >= 0 {
                    demerits += (pen as i64) * (pen as i64);
                } else if pen > -10_000 {
                    demerits -= (pen as i64) * (pen as i64);
                }
                if a.fitness.abs_diff(fitness) > 1 {
                    demerits += 3_000;
                }
                // Knuth `\doublehyphendemerits` (`10000`) when two consecutive lines hyphenate!
                if a.ended_with_hyphen && is_flagged {
                    demerits += 10_000;
                }
                let total = a.total_demerits.saturating_add(demerits.max(1));
                let slot = &mut best_for_fitness[fitness as usize];
                if slot.map_or(true, |(best_d, _)| total < best_d) {
                    *slot = Some((total, act_pos));
                }
            }

            if pen <= -10_000 {
                to_deactivate.push(act_pos);
            }
        }

        if !to_deactivate.is_empty() {
            active_indices.retain(|idx| !to_deactivate.contains(idx));
        }

        let after = skip_discardables_from(work, b);
        for (fit_idx, cand) in best_for_fitness.into_iter().enumerate() {
            if let Some((tot_d, parent_idx)) = cand {
                let new_idx = nodes.len();
                nodes.push(ActiveNode {
                    index: after,
                    line_num: nodes[parent_idx].line_num + 1,
                    fitness: fit_idx as u8,
                    ended_with_hyphen: is_flagged,
                    total_demerits: tot_d,
                    prev_active: Some(parent_idx),
                    sum_w: cum_w[after],
                    sum_stretch: cum_st[after],
                    sum_shrink: cum_sh[after],
                });
                break_at_for_node.push(b);
                active_indices.push(new_idx);
            }
        }

        if active_indices.is_empty() && b + 1 < n {
            return None;
        }
    }

    let best_end = (1..nodes.len())
        .filter(|&i| nodes[i].index >= n)
        .min_by_key(|&i| nodes[i].total_demerits)?;

    let mut breaks = Vec::new();
    let mut cur = Some(best_end);
    while let Some(idx) = cur {
        if nodes[idx].prev_active.is_some() {
            breaks.push((break_at_for_node[idx], nodes[idx].index));
        }
        cur = nodes[idx].prev_active;
    }
    breaks.reverse();
    Some(breaks)
}

fn is_legal_breakpoint(work: &[HItem], idx: usize) -> bool {
    match work[idx] {
        HItem::Penalty { penalty, .. } => penalty < 10_000,
        HItem::Glue { .. } => {
            idx > 0
                && matches!(
                    work[idx - 1],
                    HItem::Glyph { .. } | HItem::Box(_) | HItem::Kern { .. }
                )
        }
        _ => false,
    }
}

fn skip_discardables_from(work: &[HItem], break_idx: usize) -> usize {
    let mut j = break_idx + 1;
    while j < work.len() {
        match work[j] {
            HItem::Glue { .. }
            | HItem::Penalty {
                flagged: false, ..
            } => j += 1,
            _ => break,
        }
    }
    j
}

fn greedy_fallback_breaks(work: &[HItem], line_width: Scaled) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut cur_w = Scaled::ZERO;
    let mut last_legal = None;
    let mut i = 0usize;
    while i < work.len() {
        if is_legal_breakpoint(work, i) {
            if let HItem::Penalty { penalty, .. } = work[i] {
                if penalty <= -10_000 {
                    let next = skip_discardables_from(work, i);
                    out.push((i, next));
                    cur_w = Scaled::ZERO;
                    last_legal = None;
                    i = next;
                    continue;
                }
            }
            last_legal = Some(i);
        }
        let item_w = match &work[i] {
            HItem::Glyph { width, .. } | HItem::Kern { width } => *width,
            HItem::Box(b) => b.width,
            HItem::Glue { spec, .. } => spec.width,
            _ => Scaled::ZERO,
        };
        if cur_w + item_w > line_width {
            if let Some(lb) = last_legal {
                let next = skip_discardables_from(work, lb);
                out.push((lb, next));
                cur_w = Scaled::ZERO;
                last_legal = None;
                i = next;
                continue;
            }
        }
        cur_w += item_w;
        i += 1;
    }
    if out.last().map(|&(_, n)| n) != Some(work.len()) {
        out.push((work.len().saturating_sub(1), work.len()));
    }
    out
}

fn materialize_lines(
    work: &[HItem],
    breaks: &[(usize, usize)],
    line_width: Scaled,
    params: &ParagraphParams,
    fonts: Option<&FontSystem>,
    eqtb: Option<&Eqtb>,
) -> Vec<BrokenLine> {
    let use_protrude = params.protrude_chars && !params.centered && eqtb.is_some();
    let use_expand = params.adjust_spacing
        && !params.centered
        && (params.expand_stretch_milli > 0 || params.expand_shrink_milli > 0);

    let mut lines = Vec::with_capacity(breaks.len());
    let mut start = 0usize;

    for (line_idx, &(break_idx, next_start)) in breaks.iter().enumerate() {
        let is_last_line = line_idx + 1 == breaks.len();

        // Check if this line broke specifically at a discretionary Liang hyphen!
        let broken_hyphen = if break_idx < work.len() {
            match &work[break_idx] {
                HItem::Penalty {
                    width,
                    flagged: true,
                    hyphen_font: Some((fk, col, sp)),
                    ..
                } => Some((*width, *fk, *col, *sp)),
                _ => None,
            }
        } else {
            None
        };

        let mut end = break_idx.min(work.len());
        while end > start {
            match &work[end - 1] {
                HItem::Glue { .. } | HItem::Penalty { .. } => end -= 1,
                _ => break,
            }
        }

        let mut vadjusts = Vec::new();
        for item in &work[start..next_start.min(work.len())] {
            if let HItem::VAdjust { glue, star, span } = item {
                vadjusts.push((*glue, *star, *span));
            }
        }

        let slice = &work[start..end];
        let mut nat_w = broken_hyphen.map_or(Scaled::ZERO, |(hw, _, _, _)| hw);
        let mut tot_stretch = Scaled::ZERO;
        let mut tot_shrink = Scaled::ZERO;
        let mut tot_exp_stretch = Scaled::ZERO;
        let mut tot_exp_shrink = Scaled::ZERO;
        let mut fil_stretch = Scaled::ZERO;

        for item in slice {
            match item {
                HItem::Glyph {
                    ch, font, width, ..
                } => {
                    nat_w += *width;
                    if use_expand && font.style != FontStyle::Typewriter {
                        let ef = eqtb.map_or(1000, |eq| eq.efcode_for_char(*ch)).max(0) as i64;
                        if params.expand_stretch_milli > 0 && ef > 0 {
                            tot_exp_stretch += Scaled::xn_over_d(
                                width.sp(),
                                (params.expand_stretch_milli as i64) * ef,
                                1_000_000,
                            );
                        }
                        if params.expand_shrink_milli > 0 && ef > 0 {
                            tot_exp_shrink += Scaled::xn_over_d(
                                width.sp(),
                                (params.expand_shrink_milli as i64) * ef,
                                1_000_000,
                            );
                        }
                    }
                }
                HItem::Kern { width } => nat_w += *width,
                HItem::Box(b) => nat_w += b.width,
                HItem::Glue { spec, .. } => {
                    nat_w += spec.width;
                    if spec.stretch_order == GlueOrder::Normal {
                        tot_stretch += spec.stretch;
                    } else {
                        fil_stretch += spec.stretch;
                    }
                    if spec.shrink_order == GlueOrder::Normal {
                        tot_shrink += spec.shrink;
                    }
                }
                _ => {}
            }
        }

        let lp_sp = if use_protrude {
            match slice.first() {
                Some(HItem::Glyph {
                    ch, font, width, ..
                }) => glyph_protrusion_sp(*ch, *font, *width, true, fonts, eqtb),
                _ => Scaled::ZERO,
            }
        } else {
            Scaled::ZERO
        };

        let rp_sp = if use_protrude && !is_last_line && fil_stretch.sp() == 0 {
            if let Some((hw, hfk, _, _)) = broken_hyphen {
                glyph_protrusion_sp('-', hfk, hw, false, fonts, eqtb)
            } else {
                match slice.last() {
                    Some(HItem::Glyph {
                        ch, font, width, ..
                    }) => glyph_protrusion_sp(*ch, *font, *width, false, fonts, eqtb),
                    _ => Scaled::ZERO,
                }
            }
        } else {
            Scaled::ZERO
        };

        let effective_line_w = line_width + lp_sp + rp_sp;
        let raw_diff = effective_line_w - nat_w;

        // Compute Hermann Zapf (`hz`) quantized font expansion ratio (in permille, stepped by `expand_step_milli`)
        let line_expand_permille: i16 = if !use_expand
            || params.centered
            || (is_last_line && fil_stretch.sp() == 0)
            || (raw_diff.sp() > 0 && fil_stretch.sp() > 0)
        {
            0
        } else if raw_diff.sp() > 0
            && !is_last_line
            && tot_exp_stretch.sp() > 0
            && (tot_stretch + tot_exp_stretch).sp() > 0
        {
            let comb_r =
                ((raw_diff.sp() as f64) / ((tot_stretch + tot_exp_stretch).sp() as f64)).min(1.0);
            let raw_pm = comb_r * (params.expand_stretch_milli as f64);
            let step = params.expand_step_milli.max(1);
            (((raw_pm / (step as f64)).round() as i32) * step)
                .clamp(0, params.expand_stretch_milli) as i16
        } else if raw_diff.sp() < 0
            && tot_exp_shrink.sp() > 0
            && (tot_shrink + tot_exp_shrink).sp() > 0
        {
            let comb_r =
                ((raw_diff.sp() as f64) / ((tot_shrink + tot_exp_shrink).sp() as f64)).max(-1.0);
            let raw_pm = comb_r * (params.expand_shrink_milli as f64);
            let step = params.expand_step_milli.max(1);
            (((raw_pm / (step as f64)).round() as i32) * step)
                .clamp(-params.expand_shrink_milli, 0) as i16
        } else {
            0
        };

        let mut total_glyph_delta = Scaled::ZERO;
        if line_expand_permille != 0 {
            for item in slice {
                if let HItem::Glyph {
                    ch, font, width, ..
                } = item
                {
                    if font.style != FontStyle::Typewriter {
                        let ef = eqtb.map_or(1000, |eq| eq.efcode_for_char(*ch)).max(0) as i64;
                        total_glyph_delta += Scaled::xn_over_d(
                            width.sp(),
                            (line_expand_permille as i64) * ef,
                            1_000_000,
                        );
                    }
                }
            }
        }

        let diff = effective_line_w - (nat_w + total_glyph_delta);
        let (use_fil, ratio) = if params.centered || (is_last_line && fil_stretch.sp() == 0) {
            (false, 0.0)
        } else if diff.sp() > 0 && fil_stretch.sp() > 0 {
            (true, (diff.sp() as f64) / (fil_stretch.sp() as f64))
        } else if diff.sp() > 0 && tot_stretch.sp() > 0 && !is_last_line {
            (false, (diff.sp() as f64) / (tot_stretch.sp() as f64))
        } else if diff.sp() < 0 && tot_shrink.sp() > 0 {
            (
                false,
                ((diff.sp() as f64) / (tot_shrink.sp() as f64)).max(-1.0),
            )
        } else {
            (false, 0.0)
        };

        let left_offset = if params.centered {
            params.left_margin + Scaled::from_sp(((line_width - nat_w).sp().max(0)) / 2)
        } else {
            params.left_margin - lp_sp
        };

        let mut elements: Vec<LayoutElement> = Vec::new();
        let mut cursor_x = Scaled::ZERO;
        let mut max_h = Scaled::from_pt_f64(7.0);
        let mut max_d = Scaled::from_pt_f64(2.0);
        let mut line_span: Option<SourceSpan> = None;

        let mut run_text = String::new();
        let mut run_x = Scaled::ZERO;
        let mut run_w = Scaled::ZERO;
        let mut run_font = ferritex_core::FontKey::default();
        let mut run_color = 0u32;
        let mut run_span = SourceSpan::default();

        let flush_run = |elements: &mut Vec<LayoutElement>,
                         run_text: &mut String,
                         run_x: Scaled,
                         run_w: Scaled,
                         run_font: ferritex_core::FontKey,
                         run_color: u32,
                         run_span: SourceSpan| {
            if !run_text.is_empty() {
                elements.push(LayoutElement::GlyphRun {
                    x: run_x,
                    baseline_y: Scaled::ZERO,
                    text: core::mem::take(run_text),
                    font: run_font,
                    width: run_w,
                    color_rgba: run_color,
                    span: run_span,
                });
            }
        };

        for item in slice {
            match item {
                HItem::Glyph {
                    ch,
                    font,
                    width,
                    height,
                    depth,
                    color_rgba,
                    span,
                    ..
                } => {
                    let (eff_font, eff_width) =
                        if line_expand_permille != 0 && font.style != FontStyle::Typewriter {
                            let ef = eqtb.map_or(1000, |eq| eq.efcode_for_char(*ch)).max(0) as i64;
                            let mut fk = *font;
                            fk.expand_permille =
                                (((line_expand_permille as i64) * ef) / 1000) as i16;
                            let w = *width
                                + Scaled::xn_over_d(
                                    width.sp(),
                                    (line_expand_permille as i64) * ef,
                                    1_000_000,
                                );
                            (fk, w)
                        } else {
                            (*font, *width)
                        };

                    max_h = max_h.max(*height);
                    max_d = max_d.max(*depth);
                    line_span = Some(line_span.map_or(*span, |s| s.merge(*span)));
                    if !run_text.is_empty() && (run_font != eff_font || run_color != *color_rgba) {
                        flush_run(
                            &mut elements,
                            &mut run_text,
                            run_x,
                            run_w,
                            run_font,
                            run_color,
                            run_span,
                        );
                    }
                    if run_text.is_empty() {
                        run_x = cursor_x;
                        run_w = Scaled::ZERO;
                        run_font = eff_font;
                        run_color = *color_rgba;
                        run_span = *span;
                    } else {
                        run_span = run_span.merge(*span);
                    }
                    run_text.push(*ch);
                    run_w += eff_width;
                    cursor_x += eff_width;
                }
                HItem::Kern { width } => {
                    flush_run(
                        &mut elements,
                        &mut run_text,
                        run_x,
                        run_w,
                        run_font,
                        run_color,
                        run_span,
                    );
                    cursor_x += *width;
                }
                HItem::Glue { spec, span } => {
                    flush_run(
                        &mut elements,
                        &mut run_text,
                        run_x,
                        run_w,
                        run_font,
                        run_color,
                        run_span,
                    );
                    line_span = Some(line_span.map_or(*span, |s| s.merge(*span)));
                    let adjusted = if use_fil {
                        if spec.stretch_order != GlueOrder::Normal {
                            spec.width
                                + Scaled::from_sp(
                                    ((spec.stretch.sp() as f64) * ratio).round() as i32
                                )
                        } else {
                            spec.width
                        }
                    } else if ratio > 0.0 && spec.stretch_order == GlueOrder::Normal {
                        spec.width
                            + Scaled::from_sp(((spec.stretch.sp() as f64) * ratio).round() as i32)
                    } else if ratio < 0.0 && spec.shrink_order == GlueOrder::Normal {
                        spec.width
                            + Scaled::from_sp(((spec.shrink.sp() as f64) * ratio).round() as i32)
                    } else {
                        spec.width
                    };
                    cursor_x += adjusted;
                }
                HItem::Box(b) => {
                    flush_run(
                        &mut elements,
                        &mut run_text,
                        run_x,
                        run_w,
                        run_font,
                        run_color,
                        run_span,
                    );
                    max_h = max_h.max(b.height);
                    max_d = max_d.max(b.depth);
                    line_span = Some(line_span.map_or(b.span, |s| s.merge(b.span)));
                    blit_box(&mut elements, b, cursor_x, Scaled::ZERO);
                    cursor_x += b.width;
                }
                _ => {}
            }
        }

        // Append visible `'-'` glyph when this line broke at a Liang discretionary hyphen!
        if let Some((hw, hfont, hcol, hspan)) = broken_hyphen {
            if !run_text.is_empty() && run_font == hfont && run_color == hcol {
                run_text.push('-');
                run_w += hw;
                cursor_x += hw;
            } else {
                flush_run(
                    &mut elements,
                    &mut run_text,
                    run_x,
                    run_w,
                    run_font,
                    run_color,
                    run_span,
                );
                elements.push(LayoutElement::GlyphRun {
                    x: cursor_x,
                    baseline_y: Scaled::ZERO,
                    text: "-".to_string(),
                    font: hfont,
                    width: hw,
                    color_rgba: hcol,
                    span: hspan,
                });
                cursor_x += hw;
            }
        }

        flush_run(
            &mut elements,
            &mut run_text,
            run_x,
            run_w,
            run_font,
            run_color,
            run_span,
        );

        lines.push(BrokenLine {
            width: cursor_x,
            height: max_h,
            depth: max_d,
            left_offset,
            elements,
            vadjusts,
            span: line_span.unwrap_or_default(),
        });

        start = next_start;
    }

    lines
}

fn item_span(item: &HItem) -> SourceSpan {
    match item {
        HItem::Glyph { span, .. } | HItem::Glue { span, .. } | HItem::VAdjust { span, .. } => *span,
        HItem::Box(b) => b.span,
        _ => SourceSpan::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ferritex_core::{FontKey, MicrotypeTable};

    fn make_text_hitems(text: &str, fk: FontKey) -> Vec<HItem> {
        let mut out = Vec::new();
        for ch in text.chars() {
            if ch == ' ' {
                out.push(HItem::Glue {
                    spec: GlueSpec::new(
                        Scaled::from_pt_f64(3.33),
                        Scaled::from_pt_f64(1.66),
                        Scaled::from_pt_f64(1.11),
                    ),
                    span: SourceSpan::default(),
                });
            } else {
                let w = match ch {
                    '.' | ',' => Scaled::from_pt_f64(2.78),
                    '-' => Scaled::from_pt_f64(3.33),
                    '(' | ')' => Scaled::from_pt_f64(3.89),
                    '"' => Scaled::from_pt_f64(5.00),
                    _ => Scaled::from_pt_f64(5.00),
                };
                out.push(HItem::Glyph {
                    ch,
                    tfm_code: ch as u8,
                    font: fk,
                    width: w,
                    height: Scaled::from_pt_f64(7.0),
                    depth: Scaled::from_pt_f64(2.0),
                    color_rgba: 0x0000_00ff,
                    span: SourceSpan::default(),
                });
            }
        }
        out
    }

    #[test]
    fn microtype_protrusion_shifts_left_margin_and_allows_hanging_punctuation() {
        let mut eqtb = Eqtb::new();
        eqtb.seed_default_microtype_protrusion(1000, true);
        eqtb.set_microtype_code(MicrotypeTable::RpCode, b'.' as usize, 200, true);

        let fk = FontKey::default();
        // `"hello world.` -> natural width = 6*5 + 3.33 + 5*5 + 2.78 = 61.11pt
        let items = make_text_hitems("\"hello world. Next", fk);
        let mut params = ParagraphParams {
            hsize: Scaled::from_pt_f64(78.0), // line_width = 58.0pt (tighter than 61.11pt without protrusion!)
            left_margin: Scaled::from_pt_f64(20.0),
            right_margin: Scaled::ZERO,
            first_line_indent: Scaled::ZERO,
            pretolerance: 100,
            tolerance: 200,
            ..ParagraphParams::default()
        };

        let without_mt = break_paragraph_with_eqtb(&items, &params, None, None, Some(&eqtb));
        assert_eq!(without_mt[0].left_offset, Scaled::from_pt_f64(20.0));

        params.protrude_chars = true;
        let with_mt = break_paragraph_with_eqtb(&items, &params, None, None, Some(&eqtb));
        // Opening `"` has lpcode 180 -> hangs left of the 20pt margin!
        assert!(with_mt[0].left_offset < Scaled::from_pt_f64(20.0));
        // With left (`1.8pt`) + right (`2.0pt`) protrusion + 1.11pt shrink, `"hello world.` fits on line 1!
        assert_eq!(with_mt.len(), 2);
    }

    #[test]
    fn microtype_font_expansion_quantizes_permille_and_fits_tight_column() {
        let eqtb = Eqtb::new();
        let fk = FontKey::default();
        // Two words needing slightly more stretch than interword glue alone provides within low tolerance
        let items = make_text_hitems("optimization convergence guarantee", fk);
        let mut params = ParagraphParams {
            hsize: Scaled::from_pt_f64(114.0),
            first_line_indent: Scaled::ZERO,
            pretolerance: 50,
            tolerance: 80,
            protrude_chars: false,
            adjust_spacing: true,
            expand_stretch_milli: 20,
            expand_shrink_milli: 20,
            expand_step_milli: 5,
            ..ParagraphParams::default()
        };

        let lines = break_paragraph_with_eqtb(&items, &params, None, None, Some(&eqtb));
        assert!(lines.len() >= 2);
        let first_run_pm = match &lines[0].elements[0] {
            LayoutElement::GlyphRun { font, .. } => font.expand_permille,
            _ => 0,
        };
        assert!(
            first_run_pm != 0 && first_run_pm % 5 == 0 && first_run_pm.abs() <= 20,
            "expected quantized non-zero hz font expansion in [-20, 20] step 5, got {first_run_pm}"
        );

        params.adjust_spacing = false;
        let unexpanded = break_paragraph_with_eqtb(&items, &params, None, None, Some(&eqtb));
        let unexp_pm = match &unexpanded[0].elements[0] {
            LayoutElement::GlyphRun { font, .. } => font.expand_permille,
            _ => 0,
        };
        assert_eq!(unexp_pm, 0);
    }
}
