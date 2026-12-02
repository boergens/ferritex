use ferritex_core::{
    CountReg, DimenReg, Eqtb, FontStyle, GlueOrder, GlueSpec, HyphenationDict, Scaled, SkipReg,
    SourceSpan,
};
use ferritex_fonts::FontSystem;

use crate::boxes::{BrokenLine, HItem, LayoutElement};
use crate::math_layout::blit_box;

#[derive(Clone, Copy, Debug)]
pub struct ParagraphParams {
    pub hsize: Scaled,
    /// Extra left/right indentation outside TeX's own parameters (lists, quotes).
    pub left_margin: Scaled,
    pub right_margin: Scaled,
    pub first_line_indent: Scaled,
    pub pretolerance: i32,
    pub tolerance: i32,
    pub emergency_stretch: Scaled,
    pub line_penalty: i32,
    pub hyphen_penalty: i32,
    pub ex_hyphen_penalty: i32,
    pub adj_demerits: i32,
    pub double_hyphen_demerits: i32,
    pub final_hyphen_demerits: i32,
    pub looseness: i32,
    pub left_hyphen_min: usize,
    pub right_hyphen_min: usize,
    /// `\leftskip`, `\rightskip` and `\parfillskip` (full glue, not just widths).
    pub left_skip: GlueSpec,
    pub right_skip: GlueSpec,
    pub par_fill_skip: GlueSpec,
    /// `\hangindent` and `\hangafter`.
    pub hang_indent: Scaled,
    pub hang_after: i32,
    pub centered: bool,
    pub protrude_chars: bool,
    pub adjust_spacing: bool,
    pub expand_stretch_milli: i32,
    pub expand_shrink_milli: i32,
    pub expand_step_milli: i32,
}

impl Default for ParagraphParams {
    /// plain.tex's values (`\tolerance=200`, `\adjdemerits=10000`, ...).
    fn default() -> Self {
        Self {
            hsize: Scaled::from_pt_int(390),
            left_margin: Scaled::ZERO,
            right_margin: Scaled::ZERO,
            first_line_indent: Scaled::from_pt_int(15),
            pretolerance: 100,
            tolerance: 200,
            emergency_stretch: Scaled::ZERO,
            line_penalty: 10,
            hyphen_penalty: 50,
            ex_hyphen_penalty: 50,
            adj_demerits: 10_000,
            double_hyphen_demerits: 10_000,
            final_hyphen_demerits: 5_000,
            looseness: 0,
            left_hyphen_min: 2,
            right_hyphen_min: 3,
            left_skip: GlueSpec::ZERO,
            right_skip: GlueSpec::ZERO,
            par_fill_skip: GlueSpec::hfil(),
            hang_indent: Scaled::ZERO,
            hang_after: 1,
            centered: false,
            protrude_chars: false,
            adjust_spacing: false,
            expand_stretch_milli: 0,
            expand_shrink_milli: 0,
            expand_step_milli: 5,
        }
    }
}

impl ParagraphParams {
    /// Take the paragraph-shape and demerit parameters from the equivalence table.
    pub fn with_eqtb_extras(mut self, eqtb: &Eqtb) -> Self {
        self.ex_hyphen_penalty = eqtb.count(CountReg::EXHYPHEN_PENALTY);
        self.adj_demerits = eqtb.count(CountReg::ADJ_DEMERITS);
        self.double_hyphen_demerits = eqtb.count(CountReg::DOUBLE_HYPHEN_DEMERITS);
        self.final_hyphen_demerits = eqtb.count(CountReg::FINAL_HYPHEN_DEMERITS);
        self.looseness = eqtb.count(CountReg::LOOSENESS);
        self.left_skip = eqtb.skip(SkipReg::LEFT_SKIP);
        self.right_skip = eqtb.skip(SkipReg::RIGHT_SKIP);
        self.par_fill_skip = eqtb.skip(SkipReg::PARFILL_SKIP);
        self.hang_indent = eqtb.dimen(DimenReg::HANG_INDENT);
        self.hang_after = eqtb.count(CountReg::HANG_AFTER);
        self
    }

    /// Glue used for the paragraph end and the two sides, with LaTeX-style centring
    /// (`\leftskip`/`\rightskip` 0pt plus 1fil, `\parfillskip` 0pt) when `centered`.
    fn effective_skips(&self) -> (GlueSpec, GlueSpec, GlueSpec) {
        if self.centered {
            (GlueSpec::hfil(), GlueSpec::hfil(), GlueSpec::ZERO)
        } else {
            (self.left_skip, self.right_skip, self.par_fill_skip)
        }
    }

    /// Width of line `n` (1-based) and how far it is indented by `\hangindent` (tex.web §849).
    fn line_shape(&self, n: usize) -> (Scaled, Scaled) {
        let (ls, rs, _) = self.effective_skips();
        let base = self.hsize - self.left_margin - self.right_margin - ls.width - rs.width;
        let hang = self.hang_indent;
        let hanging = hang.sp() != 0
            && if self.hang_after >= 0 {
                n as i64 > self.hang_after as i64
            } else {
                (n as i64) <= -(self.hang_after as i64)
            };
        if hanging {
            let w = base - Scaled::from_sp(hang.sp().saturating_abs());
            let left = if hang.sp() > 0 { hang } else { Scaled::ZERO };
            (w.max(Scaled::from_sp(1)), left)
        } else {
            (base.max(Scaled::from_sp(1)), Scaled::ZERO)
        }
    }

    /// Lines after this number all have the same shape (TeX's `last_special_line`).
    fn last_special_line(&self) -> usize {
        if self.hang_indent.sp() == 0 {
            0
        } else {
            self.hang_after.unsigned_abs() as usize
        }
    }
}

/// Knuth–Plass line breaking as in tex.web §813–§890:
/// - pass 1 without hyphenation within `\pretolerance` (skipped if negative);
/// - pass 2 with Liang hyphenation within `\tolerance`;
/// - pass 3 with `\emergencystretch` added to every line's stretch, if it is positive.
/// The last pass accepts an overfull line when nothing else is possible.
pub fn break_paragraph(
    items: &[HItem],
    params: &ParagraphParams,
    hyphen_dict: Option<&HyphenationDict>,
    fonts: Option<&FontSystem>,
) -> Vec<BrokenLine> {
    break_paragraph_with_eqtb(items, params, hyphen_dict, fonts, None)
}

/// Line breaking with `microtype`-style margin protrusion (`\lpcode`/`\rpcode`) and
/// font expansion (`\pdffontexpand`, `\efcode`) when enabled in `params`.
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
    let emergency = params.emergency_stretch.sp() > 0;

    if params.pretolerance >= 0 {
        if let Some(bp) = try_knuth_plass(
            &work_unhyphenated,
            params.pretolerance,
            Scaled::ZERO,
            false,
            params,
            fonts,
            eqtb,
        ) {
            return materialize_lines(&work_unhyphenated, &bp, params, fonts, eqtb);
        }
    }

    let work_hyphenated = match (hyphen_dict, fonts) {
        (Some(hdict), Some(fs)) if hdict.pattern_count() > 0 || hdict.exception_count() > 0 => {
            inject_liang_hyphens(&work_unhyphenated, hdict, fs, params)
        }
        _ => work_unhyphenated,
    };

    let breakpoints = try_knuth_plass(
        &work_hyphenated,
        params.tolerance,
        Scaled::ZERO,
        !emergency,
        params,
        fonts,
        eqtb,
    )
    .or_else(|| {
        emergency
            .then(|| {
                try_knuth_plass(
                    &work_hyphenated,
                    params.tolerance,
                    params.emergency_stretch,
                    true,
                    params,
                    fonts,
                    eqtb,
                )
            })
            .flatten()
    })
    .unwrap_or_else(|| greedy_fallback_breaks(&work_hyphenated, params.line_shape(1).0));

    materialize_lines(&work_hyphenated, &breakpoints, params, fonts, eqtb)
}

fn is_hyphen_like(ch: char) -> bool {
    matches!(ch, '-' | '\u{2013}' | '\u{2014}')
}

/// The paragraph's horizontal list as TeX's line breaker sees it: indentation, the items,
/// an empty discretionary after each explicit hyphen (`\exhyphenpenalty`, §1039), and
/// `\penalty10000 \parfillskip \penalty-10000` at the end (§816).
fn build_working_hlist(items: &[HItem], params: &ParagraphParams) -> Vec<HItem> {
    let tail_span = item_span(&items[items.len() - 1]);
    let mut work: Vec<HItem> = Vec::with_capacity(items.len() + 8);
    if params.first_line_indent.sp() != 0 && !params.centered {
        work.push(HItem::Kern {
            width: params.first_line_indent,
        });
    }
    for (i, item) in items.iter().enumerate() {
        work.push(item.clone());
        if let HItem::Glyph { ch, font, .. } = item {
            let next_is_letter =
                matches!(items.get(i + 1), Some(HItem::Glyph { ch: c, .. }) if c.is_alphabetic());
            if is_hyphen_like(*ch) && font.style != FontStyle::Typewriter && next_is_letter {
                work.push(HItem::Penalty {
                    penalty: params.ex_hyphen_penalty,
                    width: Scaled::ZERO,
                    flagged: true,
                    hyphen_font: None,
                });
            }
        }
    }
    while matches!(work.last(), Some(HItem::Glue { .. })) {
        work.pop();
    }
    if work.is_empty() {
        return Vec::new();
    }
    let (_, _, fill) = params.effective_skips();
    work.push(HItem::Penalty {
        penalty: 10_000,
        width: Scaled::ZERO,
        flagged: false,
        hyphen_font: None,
    });
    work.push(HItem::Glue {
        spec: fill,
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

/// Liang hyphenation of the words TeX would try (tex.web §894–§899): only a word that follows
/// glue, after skipping non-letters and kerns, made of letters, and followed by something
/// other than a box or rule. So the first word of a paragraph and the parts of a compound
/// after an explicit hyphen are not hyphenated, as in TeX.
fn inject_liang_hyphens(
    work: &[HItem],
    hdict: &HyphenationDict,
    fonts: &FontSystem,
    params: &ParagraphParams,
) -> Vec<HItem> {
    let mut out = Vec::with_capacity(work.len() + 32);
    let mut i = 0usize;
    let mut after_glue = false;

    while i < work.len() {
        match &work[i] {
            HItem::Glue { .. } => {
                after_glue = true;
                out.push(work[i].clone());
                i += 1;
                continue;
            }
            HItem::Glyph { ch, .. } if after_glue && !ch.is_ascii_alphabetic() => {
                // Leading punctuation such as an opening quote or parenthesis.
                out.push(work[i].clone());
                i += 1;
                continue;
            }
            HItem::Kern { .. } if after_glue => {
                out.push(work[i].clone());
                i += 1;
                continue;
            }
            HItem::Glyph { ch, .. } if after_glue && ch.is_ascii_alphabetic() => {}
            _ => {
                after_glue = false;
                out.push(work[i].clone());
                i += 1;
                continue;
            }
        }
        after_glue = false;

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
                    if matches!(work.get(i + 1), Some(HItem::Glyph { ch: c3, .. }) if c3.is_ascii_alphabetic()) =>
                {
                    i += 1;
                }
                _ => break,
            }
        }
        let followed_ok = !matches!(work.get(i), Some(HItem::Box(_)));
        let breaks = if followed_ok {
            hdict.hyphenate(
                &letters,
                params.left_hyphen_min.max(1),
                params.right_hyphen_min.max(1),
            )
        } else {
            Vec::new()
        };
        let mut next_brk = 0usize;
        for idx in start..i {
            if next_brk < breaks.len() && idx == letter_item_indices[breaks[next_brk]] {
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
                next_brk += 1;
            }
            out.push(work[idx].clone());
        }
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
    let raw = Scaled::round_xn_over_d(em.sp(), code as i64, 1000).sp();
    Scaled::from_sp(raw.clamp(-max_mag, max_mag))
}

const INF_BAD: i64 = 10_000;
const AWFUL_BAD: i64 = 0x3FFF_FFFF;
const EJECT_PENALTY: i32 = -10_000;

/// TeX's badness function (tex.web §108): about 100 (t/s)^3, capped at 10000.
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
    if r > 1290 {
        INF_BAD
    } else {
        (r * r * r + 0x20000) / 0x40000
    }
}

fn order_index(o: GlueOrder) -> usize {
    match o {
        GlueOrder::Normal => 0,
        GlueOrder::Fil => 1,
        GlueOrder::Fill => 2,
        GlueOrder::Filll => 3,
    }
}

/// Running totals of width, stretch by order, and finite shrink (64-bit: no saturation in
/// long paragraphs).
#[derive(Clone, Copy, Default)]
struct Totals {
    w: i64,
    st: [i64; 4],
    sh: i64,
}

#[derive(Clone, Copy)]
struct Active {
    /// Index of the first item of the line that starts at this breakpoint.
    start: usize,
    line_num: usize,
    fitness: u8,
    hyphenated: bool,
    total_demerits: i64,
    passive: Option<usize>,
}

#[derive(Clone, Copy)]
struct Passive {
    break_idx: usize,
    next_start: usize,
    prev: Option<usize>,
}

fn try_knuth_plass(
    work: &[HItem],
    threshold: i32,
    background_stretch: Scaled,
    final_pass: bool,
    params: &ParagraphParams,
    fonts: Option<&FontSystem>,
    eqtb: Option<&Eqtb>,
) -> Option<Vec<(usize, usize)>> {
    let threshold = threshold as i64;
    let use_protrude = params.protrude_chars && !params.centered && eqtb.is_some();
    let use_expand = params.adjust_spacing
        && !params.centered
        && (params.expand_stretch_milli > 0 || params.expand_shrink_milli > 0);

    // Background: \leftskip + \rightskip glue (their widths are in the line width already)
    // plus \emergencystretch in the final pass (§827, §890).
    let (ls, rs, _) = params.effective_skips();
    let mut background = Totals::default();
    for g in [ls, rs] {
        background.st[order_index(g.stretch_order)] += g.stretch.sp() as i64;
        background.sh += g.shrink.sp() as i64;
    }
    background.st[0] += background_stretch.sp() as i64;

    let n = work.len();
    let mut cum = vec![Totals::default(); n + 1];
    let mut item_lp = vec![Scaled::ZERO; n + 1];
    let mut last_rp_before = vec![Scaled::ZERO; n + 1];
    let mut cur_last_rp = Scaled::ZERO;
    for (i, item) in work.iter().enumerate() {
        let mut t = cum[i];
        match item {
            HItem::Glyph { ch, font, width, .. } => {
                t.w += width.sp() as i64;
                if use_protrude {
                    item_lp[i] = glyph_protrusion_sp(*ch, *font, *width, true, fonts, eqtb);
                    cur_last_rp = glyph_protrusion_sp(*ch, *font, *width, false, fonts, eqtb);
                }
                if use_expand && font.style != FontStyle::Typewriter {
                    let ef = eqtb.map_or(1000, |eq| eq.efcode_for_char(*ch)).max(0) as i64;
                    if ef > 0 {
                        let w = width.sp() as i64;
                        t.st[0] += w * params.expand_stretch_milli as i64 * ef / 1_000_000;
                        t.sh += w * params.expand_shrink_milli as i64 * ef / 1_000_000;
                    }
                }
            }
            HItem::Kern { width } => {
                t.w += width.sp() as i64;
                if width.sp() != 0 {
                    cur_last_rp = Scaled::ZERO;
                }
            }
            HItem::Box(b) => {
                t.w += b.width.sp() as i64;
                cur_last_rp = Scaled::ZERO;
            }
            HItem::Glue { spec, .. } => {
                t.w += spec.width.sp() as i64;
                t.st[order_index(spec.stretch_order)] += spec.stretch.sp() as i64;
                // Infinite shrinkability is not allowed in paragraphs (§826): treat it as finite.
                t.sh += spec.shrink.sp() as i64;
            }
            HItem::Penalty { .. } | HItem::VAdjust { .. } => {}
        }
        cum[i + 1] = t;
        last_rp_before[i + 1] = cur_last_rp;
    }

    let last_special = params.last_special_line();
    let easy_line = if params.looseness != 0 { usize::MAX } else { last_special };
    let line_class = |l: usize| if l > easy_line { usize::MAX } else { l };

    let mut passive: Vec<Passive> = Vec::new();
    let mut active: Vec<Active> = vec![Active {
        start: 0,
        line_num: 0,
        fitness: 2,
        hyphenated: false,
        total_demerits: 0,
        passive: None,
    }];

    for b in 0..n {
        if !is_legal_breakpoint(work, b) {
            continue;
        }
        let (pi, pen_w, flagged, hyph_rp) = match &work[b] {
            HItem::Penalty {
                penalty,
                width,
                flagged,
                hyphen_font,
            } => {
                let hrp = match hyphen_font {
                    Some((hfk, _, _)) if use_protrude && *flagged => {
                        glyph_protrusion_sp('-', *hfk, *width, false, fonts, eqtb)
                    }
                    _ => Scaled::ZERO,
                };
                (*penalty, *width, *flagged, hrp)
            }
            _ => (0, Scaled::ZERO, false, Scaled::ZERO),
        };
        // The paragraph's final break counts as hyphenated for \finalhyphendemerits (§873).
        let is_final = b + 1 == n && pi <= EJECT_PENALTY;
        let hyphenated_break = flagged || is_final;

        // Best candidate per (fitness class, line class): (demerits, active index, line_num)
        let mut best: Vec<((u8, usize), i64, usize)> = Vec::new();
        let mut minimum = AWFUL_BAD;
        let mut deactivate: Vec<usize> = Vec::new();
        let active_count = active.len();

        for (ai, a) in active.iter().enumerate() {
            if a.start > b {
                continue;
            }
            let line_num = a.line_num + 1;
            let (width, _) = params.line_shape(line_num);
            let lp = if use_protrude { item_lp[a.start] } else { Scaled::ZERO };
            let st: [i64; 4] = core::array::from_fn(|k| cum[b].st[k] - cum[a.start].st[k] + background.st[k]);
            let has_infinite = st[1] != 0 || st[2] != 0 || st[3] != 0;
            let rp = if use_protrude && !has_infinite && a.start < b {
                if flagged { hyph_rp } else { last_rp_before[b] }
            } else {
                Scaled::ZERO
            };
            let natural = cum[b].w - cum[a.start].w + pen_w.sp() as i64 - lp.sp() as i64 - rp.sp() as i64;
            let shrink = cum[b].sh - cum[a.start].sh + background.sh;
            let shortfall = width.sp() as i64 - natural;

            // §851–§853: badness and fitness class.
            let (bad, fit): (i64, u8) = if shortfall > 0 {
                if has_infinite {
                    (0, 2)
                } else if shortfall > 7_230_584 && st[0] < 1_663_497 {
                    (INF_BAD, 0)
                } else {
                    let bb = badness(shortfall, st[0]);
                    (bb, if bb > 12 { if bb > 99 { 0 } else { 1 } } else { 2 })
                }
            } else if -shortfall > shrink {
                (INF_BAD + 1, 3)
            } else {
                let bb = badness(-shortfall, shrink);
                (bb, if bb > 12 { 3 } else { 2 })
            };

            let mut artificial = false;
            let feasible;
            if bad > INF_BAD || pi == EJECT_PENALTY {
                // §854: this active node cannot be used for later breaks.
                deactivate.push(ai);
                if final_pass && minimum == AWFUL_BAD && best.is_empty() && deactivate.len() == active_count {
                    artificial = true;
                    feasible = true;
                } else {
                    feasible = bad <= threshold;
                }
            } else {
                feasible = bad <= threshold;
            }
            if !feasible {
                continue;
            }

            // §859: demerits.
            let d = if artificial {
                0
            } else {
                let mut d = params.line_penalty as i64 + bad;
                d = if d.abs() >= 10_000 { 100_000_000 } else { d * d };
                if pi != 0 {
                    if pi > 0 {
                        d += (pi as i64) * (pi as i64);
                    } else if pi > EJECT_PENALTY {
                        d -= (pi as i64) * (pi as i64);
                    }
                }
                if hyphenated_break && a.hyphenated {
                    d += if is_final {
                        params.final_hyphen_demerits as i64
                    } else {
                        params.double_hyphen_demerits as i64
                    };
                }
                if (fit as i32 - a.fitness as i32).abs() > 1 {
                    d += params.adj_demerits as i64;
                }
                d
            };
            let total = a.total_demerits + d;
            let key = (fit, line_class(line_num));
            match best.iter_mut().find(|(k, _, _)| *k == key) {
                Some(slot) if slot.1 <= total => {}
                Some(slot) => *slot = (key, total, ai),
                None => best.push((key, total, ai)),
            }
            minimum = minimum.min(total);
        }

        // §836: create new active nodes for the classes within \adjdemerits of the best.
        let mut new_nodes = Vec::new();
        if minimum < AWFUL_BAD {
            let limit = minimum + (params.adj_demerits as i64).abs();
            let next_start = skip_discardables_from(work, b);
            for ((fit, _), total, ai) in &best {
                if *total > limit {
                    continue;
                }
                let a = active[*ai];
                passive.push(Passive {
                    break_idx: b,
                    next_start,
                    prev: a.passive,
                });
                new_nodes.push(Active {
                    start: next_start,
                    line_num: a.line_num + 1,
                    fitness: *fit,
                    hyphenated: flagged,
                    total_demerits: *total,
                    passive: Some(passive.len() - 1),
                });
            }
        }
        if !deactivate.is_empty() {
            let mut k = 0usize;
            active.retain(|_| {
                let keep = !deactivate.contains(&k);
                k += 1;
                keep
            });
        }
        active.extend(new_nodes);
        if active.is_empty() {
            return None;
        }
    }

    // §874: the best of the nodes that end the paragraph; with \looseness, prefer the
    // line count closest to the optimum plus \looseness (§875).
    // TeX inserts new active nodes ahead of older ones, so among equal demerits the node
    // created last wins (e.g. the longer first line of a centred two-line title).
    let finals: Vec<&Active> = active.iter().rev().filter(|a| a.start >= n).collect();
    let best = finals.iter().min_by_key(|a| a.total_demerits)?;
    let chosen = if params.looseness != 0 {
        let target = best.line_num as i64 + params.looseness as i64;
        finals
            .iter()
            .min_by_key(|a| ((a.line_num as i64 - target).abs(), a.total_demerits))
            .copied()?
    } else {
        *best
    };

    let mut breaks = Vec::new();
    let mut cur = chosen.passive;
    while let Some(pi) = cur {
        breaks.push((passive[pi].break_idx, passive[pi].next_start));
        cur = passive[pi].prev;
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
    let mut cur_w: i64 = 0;
    let mut last_legal = None;
    let mut i = 0usize;
    while i < work.len() {
        if is_legal_breakpoint(work, i) {
            if let HItem::Penalty { penalty, .. } = work[i] {
                if penalty <= -10_000 {
                    let next = skip_discardables_from(work, i);
                    out.push((i, next));
                    cur_w = 0;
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
        if cur_w + item_w.sp() as i64 > line_width.sp() as i64 {
            if let Some(lb) = last_legal {
                let next = skip_discardables_from(work, lb);
                out.push((lb, next));
                cur_w = 0;
                last_legal = None;
                i = next;
                continue;
            }
        }
        cur_w += item_w.sp() as i64;
        i += 1;
    }
    if out.last().map(|&(_, n)| n) != Some(work.len()) {
        out.push((work.len().saturating_sub(1), work.len()));
    }
    out
}

/// Set each line like TeX's hpack (tex.web §649–§667): glue of the highest order present
/// stretches or shrinks; \leftskip and \rightskip are part of the line; the last line keeps
/// \parfillskip.
fn materialize_lines(
    work: &[HItem],
    breaks: &[(usize, usize)],
    params: &ParagraphParams,
    fonts: Option<&FontSystem>,
    eqtb: Option<&Eqtb>,
) -> Vec<BrokenLine> {
    let use_protrude = params.protrude_chars && !params.centered && eqtb.is_some();
    let use_expand = params.adjust_spacing
        && !params.centered
        && (params.expand_stretch_milli > 0 || params.expand_shrink_milli > 0);

    let (ls, rs, _) = params.effective_skips();
    let mut lines = Vec::with_capacity(breaks.len());
    let mut start = 0usize;

    for (line_idx, &(break_idx, next_start)) in breaks.iter().enumerate() {
        let is_last_line = line_idx + 1 == breaks.len();
        let (line_width, hang_left) = params.line_shape(line_idx + 1);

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

        // The break item itself is not part of the line; glue before a penalty break stays
        // (so \hfil\break and \parfillskip work as in TeX).
        let end = break_idx.min(work.len()).max(start);

        let mut vadjusts = Vec::new();
        for item in &work[start..next_start.min(work.len())] {
            if let HItem::VAdjust { glue, star, span } = item {
                vadjusts.push((*glue, *star, *span));
            }
        }

        let slice = &work[start..end];
        let mut nat_w = broken_hyphen.map_or(Scaled::ZERO, |(hw, _, _, _)| hw);
        // Stretch and shrink by order (normal, fil, fill, filll), including \leftskip/\rightskip.
        let mut st = [0i64; 4];
        let mut sh = [0i64; 4];
        for g in [ls, rs] {
            st[order_index(g.stretch_order)] += g.stretch.sp() as i64;
            sh[order_index(g.shrink_order)] += g.shrink.sp() as i64;
        }
        let mut tot_exp_stretch = Scaled::ZERO;
        let mut tot_exp_shrink = Scaled::ZERO;

        for item in slice {
            match item {
                HItem::Glyph {
                    ch, font, width, ..
                } => {
                    nat_w += *width;
                    if use_expand && font.style != FontStyle::Typewriter {
                        let ef = eqtb.map_or(1000, |eq| eq.efcode_for_char(*ch)).max(0) as i64;
                        if params.expand_stretch_milli > 0 && ef > 0 {
                            tot_exp_stretch += Scaled::round_xn_over_d(
                                width.sp(),
                                (params.expand_stretch_milli as i64) * ef,
                                1_000_000,
                            );
                        }
                        if params.expand_shrink_milli > 0 && ef > 0 {
                            tot_exp_shrink += Scaled::round_xn_over_d(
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
                    st[order_index(spec.stretch_order)] += spec.stretch.sp() as i64;
                    sh[order_index(spec.shrink_order)] += spec.shrink.sp() as i64;
                }
                _ => {}
            }
        }
        let clamp_sp = |v: i64| Scaled::from_sp(v.clamp(i32::MIN as i64, i32::MAX as i64) as i32);
        let tot_stretch = clamp_sp(st[0]);
        let tot_shrink = clamp_sp(sh[0]);
        let has_infinite_stretch = st[1] != 0 || st[2] != 0 || st[3] != 0;
        // Kept for the expansion and protrusion rules below: "no infinite stretch in the line".
        let fil_stretch = if has_infinite_stretch { Scaled::from_sp(1) } else { Scaled::ZERO };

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
                        total_glyph_delta += Scaled::round_xn_over_d(
                            width.sp(),
                            (line_expand_permille as i64) * ef,
                            1_000_000,
                        );
                    }
                }
            }
        }

        // hpack (§656–§665): the highest order with non-zero stretch (or shrink) takes it all;
        // finite shrink is limited to its total (the line is then overfull).
        let diff = (effective_line_w - (nat_w + total_glyph_delta)).sp() as i64;
        let (glue_sign, glue_order, ratio): (i8, usize, f64) = if diff > 0 {
            match (0..4).rev().find(|&k| st[k] != 0) {
                Some(o) => (1, o, diff as f64 / st[o] as f64),
                None => (0, 0, 0.0),
            }
        } else if diff < 0 {
            match (0..4).rev().find(|&k| sh[k] != 0) {
                Some(o) => {
                    let r = diff as f64 / sh[o] as f64;
                    (-1, o, if o == 0 { r.max(-1.0) } else { r })
                }
                None => (0, 0, 0.0),
            }
        } else {
            (0, 0, 0.0)
        };
        let set_glue = |spec: &GlueSpec| -> Scaled {
            let delta = match glue_sign {
                1 if order_index(spec.stretch_order) == glue_order => {
                    (spec.stretch.sp() as f64 * ratio).round()
                }
                -1 if order_index(spec.shrink_order) == glue_order => {
                    (spec.shrink.sp() as f64 * ratio).round()
                }
                _ => 0.0,
            };
            spec.width + Scaled::from_sp(delta as i32)
        };

        let left_offset = params.left_margin + hang_left + set_glue(&ls) - lp_sp;
        let _ = is_last_line;

        let mut elements: Vec<LayoutElement> = Vec::new();
        let mut cursor_x = Scaled::ZERO;
        // A line box is as high and deep as its contents (tex.web §653); interline glue
        // (\baselineskip) does the spacing.
        let mut max_h = Scaled::ZERO;
        let mut max_d = Scaled::ZERO;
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
                                + Scaled::round_xn_over_d(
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
                    cursor_x += set_glue(spec);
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
