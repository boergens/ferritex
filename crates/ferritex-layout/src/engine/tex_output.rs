//! TeX's own page builder and output routine (tex.web §980-1028, §1100) and `\shipout`
//! (§638-640), used when the format was dumped with `ferritex initex --pure`
//! (`CountReg::TEX_OUTPUT_ROUTINE`). Then latex.ltx's (or plain.tex's) `\output` decides the
//! pages instead of the native page builder in `pages.rs`.
//!
//! The contribution list is `carryover.pending_vitems`; the current page is
//! `carryover.tex_page.items`. Not yet modelled: insertions (`\insert`), marks, deferred
//! `\write`s, `\vsplit` (see HANDOVER.md §1b).

use super::*;

/// tex.web §974: `deplorable` page cost, `awful_bad`, `inf_bad`, `inf_penalty`, `eject_penalty`.
const DEPLORABLE: i64 = 100_000;
const AWFUL_BAD: i64 = 0o7777777777;
const INF_BAD: i64 = 10_000;
const INF_PENALTY: i32 = 10_000;
const EJECT_PENALTY: i32 = -10_000;

/// `page_contents` values (§980).
const PAGE_EMPTY: u8 = 0;
const PAGE_BOX_THERE: u8 = 2;

/// tex.web §108 `badness(t, s)`.
fn badness(t: i64, s: i64) -> i64 {
    if t == 0 {
        0
    } else if s <= 0 {
        INF_BAD
    } else {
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
            (r * r * r + 0o400000) / 0o1000000
        }
    }
}

/// A vertical item that is a kern in TeX: Ferritex turns a vertical `\kern` into fixed,
/// non-discardable glue (`VSkip { star: true }`), which in TeX mode nothing else produces.
fn is_kern(item: &VItem) -> bool {
    matches!(item, VItem::Glue { discardable: false, spec, .. }
        if spec.stretch.sp() == 0 && spec.shrink.sp() == 0)
}

/// tex.web §668 `vpackage`: pack a vertical list to `spec` with depth limit `max_depth`,
/// keeping every item (trailing glue included) and setting glue by order (§672-678).
pub(in crate::engine) fn tex_vpack(
    items: &[VItem],
    spec: BoxSpec,
    max_depth: Scaled,
    vtop: bool,
    span: SourceSpan,
) -> LayoutBox {
    let (mut w, mut x, mut d) = (Scaled::ZERO, Scaled::ZERO, Scaled::ZERO);
    let mut stretch = [Scaled::ZERO; 4];
    let mut shrink = [Scaled::ZERO; 4];
    for item in items {
        match item {
            VItem::Line(l) => {
                x += d + l.height;
                d = l.depth;
                w = w.max(l.width + l.left_offset);
            }
            VItem::Rule { width, height, left_offset, .. } => {
                x += d + *height;
                d = Scaled::ZERO;
                w = w.max(*width + *left_offset);
            }
            VItem::Glue { spec, .. } => {
                x += d + spec.width;
                d = Scaled::ZERO;
                stretch[spec.stretch_order as usize] += spec.stretch;
                shrink[spec.shrink_order as usize] += spec.shrink;
            }
            VItem::Penalty(_) | VItem::Whatsit(_) => {}
        }
    }
    if d > max_depth {
        x += d - max_depth;
        d = max_depth;
    }
    let h = match spec {
        BoxSpec::To(t) => t,
        BoxSpec::Spread(s) => x + s,
        _ => x,
    };
    let set = GlueSet::new(x, h, &stretch, &shrink);
    let mut elements = Vec::new();
    let mut cur_v = -h;
    let mut first_height: Option<Scaled> = None;
    for item in items {
        match item {
            VItem::Line(l) => {
                first_height.get_or_insert(l.height);
                let baseline = cur_v + l.height;
                blit_line_elements(&mut elements, l.elements.clone(), l.left_offset, baseline);
                cur_v = baseline + l.depth;
            }
            VItem::Rule { width, height, left_offset, color_rgba, span } => {
                first_height.get_or_insert(*height);
                elements.push(LayoutElement::Rule {
                    x: *left_offset,
                    top_y: cur_v,
                    width: *width,
                    height: *height,
                    color_rgba: *color_rgba,
                    span: *span,
                });
                cur_v += *height;
            }
            VItem::Glue { spec, .. } => {
                first_height.get_or_insert(Scaled::ZERO);
                cur_v += set.glue_width(spec);
            }
            VItem::Penalty(_) => {}
            VItem::Whatsit(el) => elements.push(el.clone()),
        }
    }
    let (height, depth) = if vtop {
        // §1087: a `\vtop` has the height of its first item if that is a box or rule.
        let fh = first_height.unwrap_or(Scaled::ZERO);
        let first_is_box = matches!(items.first(), Some(VItem::Line(_) | VItem::Rule { .. }));
        let th = if first_is_box { fh } else { Scaled::ZERO };
        for el in &mut elements {
            shift_element_y(el, h - th);
        }
        (th, h + d - th)
    } else {
        (h, d)
    };
    LayoutBox { width: w, height, depth, elements, span }
}

impl StomachBuilder {
    /// tex.web §994 `build_page`: move the contribution list to the current page, keeping
    /// track of the best place to break, and fire the output routine when the page is full.
    pub(in crate::engine) fn tex_build_page(&mut self, eqtb: &mut Eqtb) {
        self.tex_build_page_inner(eqtb);
        self.tex_sync_page_registers(eqtb);
    }

    fn tex_build_page_inner(&mut self, eqtb: &mut Eqtb) {
        if self.carryover.tex_page.output_active
            || self.carryover.tex_page.output_request
            || !self.box_stack.is_empty()
        {
            return;
        }
        while !self.carryover.pending_vitems.is_empty() {
            let p = self.carryover.pending_vitems[0].clone();
            let page = &mut self.carryover.tex_page;
            // §997: what kind of node is p, and is it a legal breakpoint?
            let mut pi: Option<i32> = None;
            let mut discard = false;
            match &p {
                VItem::Line(_) | VItem::Rule { .. } => {
                    if page.contents < PAGE_BOX_THERE {
                        // §1001: initialize the page and insert \topskip glue first.
                        if page.contents == PAGE_EMPTY {
                            Self::tex_freeze_page_specs(page, eqtb);
                        }
                        page.contents = PAGE_BOX_THERE;
                        let mut ts = eqtb.skip(SkipReg::TOPSKIP);
                        let h = match &p {
                            VItem::Line(l) => l.height,
                            VItem::Rule { height, .. } => *height,
                            _ => Scaled::ZERO,
                        };
                        ts.width = if ts.width > h { ts.width - h } else { Scaled::ZERO };
                        self.carryover
                            .pending_vitems
                            .insert(0, VItem::Glue { spec: ts, discardable: true, span: SourceSpan::default() });
                        continue;
                    }
                }
                VItem::Glue { .. } if is_kern(&p) => {
                    if page.contents < PAGE_BOX_THERE {
                        discard = true;
                    } else {
                        match self.carryover.pending_vitems.get(1) {
                            // §1000: wait until the node after a kern is known.
                            None => return,
                            Some(VItem::Glue { .. }) if !is_kern(&self.carryover.pending_vitems[1]) => {
                                pi = Some(0)
                            }
                            _ => {}
                        }
                    }
                }
                VItem::Glue { .. } => {
                    if page.contents < PAGE_BOX_THERE {
                        discard = true;
                    } else if matches!(
                        page.items.last(),
                        Some(VItem::Line(_) | VItem::Rule { .. } | VItem::Whatsit(_))
                    ) {
                        // §1000 precedes_break(page_tail)
                        pi = Some(0);
                    }
                }
                // §1000: a whatsit is contributed to the page as it is.
                VItem::Whatsit(_) => {}
                VItem::Penalty(n) => {
                    if page.contents < PAGE_BOX_THERE {
                        discard = true;
                    } else {
                        pi = Some(*n);
                    }
                }
            }
            if discard {
                self.carryover.pending_vitems.remove(0);
                continue;
            }
            if let Some(pi) = pi.filter(|&v| v < INF_PENALTY) {
                // §1005: compute the badness b of the current page and the cost c of a break.
                let page = &mut self.carryover.tex_page;
                let b: i64 = if page.total < page.goal {
                    if page.stretch[1].sp() != 0 || page.stretch[2].sp() != 0 || page.stretch[3].sp() != 0 {
                        0
                    } else {
                        badness((page.goal - page.total).sp() as i64, page.stretch[0].sp() as i64)
                    }
                } else if (page.total - page.goal) > page.shrink {
                    AWFUL_BAD
                } else {
                    badness((page.total - page.goal).sp() as i64, page.shrink.sp() as i64)
                };
                let insert_penalties = eqtb.count(CountReg::INSERT_PENALTIES) as i64;
                let mut c: i64 = if b < AWFUL_BAD {
                    if pi <= EJECT_PENALTY {
                        pi as i64
                    } else if b < INF_BAD {
                        b + pi as i64 + insert_penalties
                    } else {
                        DEPLORABLE
                    }
                } else {
                    b
                };
                if insert_penalties >= 10_000 {
                    c = AWFUL_BAD;
                }
                if c <= page.least_cost {
                    page.best_break = Some(page.items.len());
                    page.best_size = page.goal;
                    page.least_cost = c;
                }
                if c == AWFUL_BAD || pi <= EJECT_PENALTY {
                    // §1005: fire_up the best break; the rest returns to the contributions.
                    self.tex_fire_up(eqtb);
                    if self.carryover.tex_page.output_active || self.carryover.tex_page.output_request {
                        return;
                    }
                    continue;
                }
            }
            // §1004 update the current page totals; §998 contribute (box/rule) or link p.
            let p = self.carryover.pending_vitems.remove(0);
            let page = &mut self.carryover.tex_page;
            match &p {
                VItem::Line(l) => {
                    page.total += page.depth + l.height;
                    page.depth = l.depth;
                }
                VItem::Rule { height, .. } => {
                    page.total += page.depth + *height;
                    page.depth = Scaled::ZERO;
                }
                VItem::Glue { spec, .. } => {
                    page.stretch[spec.stretch_order as usize] += spec.stretch;
                    page.shrink += spec.shrink;
                    page.total += page.depth + spec.width;
                    page.depth = Scaled::ZERO;
                }
                VItem::Penalty(_) | VItem::Whatsit(_) => {}
            }
            // §1003: make sure that page_max_depth is not exceeded.
            if page.depth > page.max_depth {
                page.total += page.depth - page.max_depth;
                page.depth = page.max_depth;
            }
            page.items.push(p);
        }
    }

    /// Publish the page totals as `\pagegoal`, `\pagetotal` etc. (§982-986; `\pagegoal` is
    /// `\maxdimen` while the page is empty).
    fn tex_sync_page_registers(&self, eqtb: &mut Eqtb) {
        let p = &self.carryover.tex_page;
        let goal = if p.contents == PAGE_EMPTY { Scaled::MAX_DIMEN } else { p.goal };
        eqtb.set_dimen(DimenReg::PAGE_GOAL, goal, true);
        eqtb.set_dimen(DimenReg::PAGE_TOTAL, p.total, true);
        eqtb.set_dimen(DimenReg::PAGE_STRETCH, p.stretch[0], true);
        eqtb.set_dimen(DimenReg::PAGE_FIL_STRETCH, p.stretch[1], true);
        eqtb.set_dimen(DimenReg::PAGE_FILL_STRETCH, p.stretch[2], true);
        eqtb.set_dimen(DimenReg::PAGE_FILLL_STRETCH, p.stretch[3], true);
        eqtb.set_dimen(DimenReg::PAGE_SHRINK, p.shrink, true);
        eqtb.set_dimen(DimenReg::PAGE_DEPTH, p.depth, true);
    }

    /// tex.web §987 `freeze_page_specs`.
    fn tex_freeze_page_specs(page: &mut TexPage, eqtb: &Eqtb) {
        page.goal = eqtb.dimen(DimenReg::VSIZE);
        page.max_depth = eqtb.dimen(DimenReg::MAX_DEPTH);
        page.depth = Scaled::ZERO;
        page.total = Scaled::ZERO;
        page.stretch = [Scaled::ZERO; 4];
        page.shrink = Scaled::ZERO;
        page.least_cost = AWFUL_BAD;
        page.best_break = None;
    }

    /// tex.web §1012 `fire_up`: break the page at the best break, put it into `\box255` and
    /// start the output routine (or ship the box when `\output` is empty, §1023).
    fn tex_fire_up(&mut self, eqtb: &mut Eqtb) {
        let page = &mut self.carryover.tex_page;
        let best = page.best_break.unwrap_or(page.items.len());
        // The best break and everything after it go back to the contribution list (§1017).
        let mut rest: Vec<VItem> = page.items.drain(best..).collect();
        rest.extend(self.carryover.pending_vitems.drain(..));
        // §1013: set \outputpenalty from the break, which becomes inf_penalty.
        let out_penalty = match rest.first_mut() {
            Some(VItem::Penalty(n)) => {
                let v = *n;
                *n = INF_PENALTY;
                v
            }
            _ => INF_PENALTY,
        };
        eqtb.set_count(CountReg::OUTPUT_PENALTY, out_penalty, true);
        self.carryover.pending_vitems = rest;
        let page_items = core::mem::take(&mut page.items);
        let best_size = page.best_size;
        let max_depth = page.max_depth;
        // §1017: \box255 = vpackage(page, best_size, exactly, page_max_depth).
        let layout = tex_vpack(&page_items, BoxSpec::To(best_size), max_depth, false, SourceSpan::default());
        let fingerprint = det_hash128(&layout);
        let data = BoxRegData {
            is_vbox: true,
            width: layout.width,
            height: layout.height,
            depth: layout.depth,
            tokens: Vec::new(),
            plain_text: String::new(),
            material: Some(BoxMaterial {
                fingerprint,
                list: Arc::new(StoredBox { layout, content: BoxContent::V(page_items) }),
            }),
        };
        eqtb.set_box_reg(255, Some(Arc::new(data)), true);
        // §1017: start a new current page.
        *page = TexPage { initialized: true, ..TexPage::default() };
        let has_output = eqtb.toks(ferritex_core::eqtb::ToksReg::OUTPUT).is_some_and(|t| !t.is_empty());
        if has_output {
            let dead = eqtb.count(CountReg::DEAD_CYCLES);
            if dead >= eqtb.count(CountReg::MAX_DEAD_CYCLES) {
                // §1024: "Output loop---N consecutive dead cycles"; ship the box instead.
                self.tex_ship_box255(eqtb);
                return;
            }
            eqtb.set_count(CountReg::DEAD_CYCLES, dead + 1, true);
            // §1025: the driver starts the output routine (`TexVm::begin_output_routine`).
            self.carryover.tex_page.output_request = true;
        } else {
            // §1023: perform the default output routine.
            self.tex_ship_box255(eqtb);
        }
    }

    fn tex_ship_box255(&mut self, eqtb: &mut Eqtb) {
        if let Some(data) = eqtb.box_reg(255).cloned() {
            eqtb.set_box_reg(255, None, true);
            if let Some(sb) = data.material.as_ref().and_then(|m| m.list.downcast_ref::<StoredBox>()) {
                let mut lb = sb.layout.clone();
                lb.width = data.width;
                lb.height = data.height;
                lb.depth = data.depth;
                self.tex_ship_out(lb, eqtb);
            }
        }
    }

    /// The driver asks whether to start the output routine now (it then calls
    /// `TexVm::begin_output_routine` and feeds the `BeginBox` back).
    pub(in crate::engine) fn take_output_request(&mut self) -> bool {
        let r = self.carryover.tex_page.output_request;
        if r {
            self.carryover.tex_page.output_request = false;
            self.carryover.tex_page.output_active = true;
        }
        r
    }

    /// tex.web §1100: the output group ended. Its list goes in front of the contributions,
    /// `\box255` must be void, and the page builder runs again.
    pub(in crate::engine) fn tex_end_output(&mut self, eqtb: &mut Eqtb, fonts: &FontSystem, hyphen: &HyphenationDict) {
        self.flush_paragraph(eqtb, fonts, hyphen);
        if let Some(frame) = self.box_stack.pop() {
            set_space_factor(eqtb, frame.saved_space_factor);
            let out_items = core::mem::take(&mut self.carryover.pending_vitems);
            if let Some(saved) = frame.saved_vlist {
                self.restore_vlist_context(saved);
            }
            let mut contrib = out_items;
            // Held-over page material (insertions in TeX) also goes back first.
            contrib.extend(self.carryover.tex_page.items.drain(..));
            contrib.extend(self.carryover.pending_vitems.drain(..));
            self.carryover.pending_vitems = contrib;
        }
        self.carryover.tex_page.output_active = false;
        eqtb.set_count(CountReg::INSERT_PENALTIES, 0, true);
        if eqtb.box_reg(255).is_some() {
            // "Output routine didn't use all of \box255" (§1028): the box is flushed.
            eqtb.set_box_reg(255, None, true);
        }
        self.recompute_carryover_totals();
        self.tex_build_page(eqtb);
    }

    /// tex.web §1054 `its_all_over` for `\end`: true when the job may stop. Otherwise a
    /// full-width empty box, `\vfill` and `\penalty-'10000000000` are appended and the page
    /// is built; the driver then reads `\end` again.
    pub(in crate::engine) fn tex_its_all_over(&mut self, eqtb: &mut Eqtb) -> bool {
        if self.carryover.tex_page.items.is_empty()
            && self.carryover.pending_vitems.is_empty()
            && eqtb.count(CountReg::DEAD_CYCLES) == 0
        {
            return true;
        }
        let hsize = eqtb.dimen(DimenReg::HSIZE);
        self.carryover.pending_vitems.push(VItem::Line(BrokenLine {
            width: hsize,
            height: Scaled::ZERO,
            depth: Scaled::ZERO,
            left_offset: Scaled::ZERO,
            elements: Vec::new(),
            vadjusts: Vec::new(),
            footnotes: Vec::new(),
            span: SourceSpan::default(),
        }));
        self.carryover.pending_vitems.push(VItem::Glue {
            spec: GlueSpec::hfill(),
            discardable: true,
            span: SourceSpan::default(),
        });
        self.carryover.pending_vitems.push(VItem::Penalty(-0o10000000000));
        self.tex_build_page(eqtb);
        false
    }

    /// tex.web §638-640 `ship_out`: the box becomes a page, its upper left corner at
    /// (`\pdfhorigin`+`\hoffset`, `\pdfvorigin`+`\voffset`).
    pub(in crate::engine) fn tex_ship_out(&mut self, lb: LayoutBox, eqtb: &mut Eqtb) {
        eqtb.set_count(CountReg::DEAD_CYCLES, 0, true);
        let x0 = eqtb.dimen(DimenReg::PDF_HORIGIN) + eqtb.dimen(DimenReg::HOFFSET);
        let y0 = eqtb.dimen(DimenReg::PDF_VORIGIN) + eqtb.dimen(DimenReg::VOFFSET);
        let mut elements = Vec::with_capacity(lb.elements.len());
        blit_box(&mut elements, &lb, x0, y0 + lb.height);
        // §1366: the page's \write whatsits are written now (by the driver), in page order.
        elements.retain(|el| match el {
            LayoutElement::Write { stream, toks } => {
                self.pending_writes.push((*stream, Arc::clone(toks)));
                false
            }
            _ => true,
        });
        let mut page_w = eqtb.dimen(DimenReg::PDF_PAGE_WIDTH);
        if page_w.sp() <= 0 {
            page_w = lb.width + x0 + x0;
        }
        let mut page_h = eqtb.dimen(DimenReg::PDF_PAGE_HEIGHT);
        if page_h.sp() <= 0 {
            page_h = lb.height + lb.depth + y0 + y0;
        }
        let display_num = eqtb.count(0);
        let page_number = self.total_shipped_count() + 1;
        let bg_raw = eqtb.count(CountReg::PAGE_BG_RGBA) as u32;
        let page_bg_rgba = if bg_raw != 0 { Some(bg_raw) } else { None };
        let mut outlines = core::mem::take(&mut self.pending_outlines);
        for o in &mut outlines {
            o.page_index = page_number - 1;
        }
        let content_hash = compute_page_visual_hash(display_num, page_w, page_h, page_bg_rgba, &elements);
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
    }
}

/// tex.web §968 `prune_page_top`: drop glue, kerns and penalties before the first box or
/// rule, and put `\splittopskip` glue above that box.
fn prune_page_top(items: Vec<VItem>, split_top_skip: GlueSpec) -> Vec<VItem> {
    let mut out = Vec::with_capacity(items.len() + 1);
    let mut seen_box = false;
    for item in items {
        if seen_box {
            out.push(item);
            continue;
        }
        match &item {
            VItem::Line(_) | VItem::Rule { .. } => {
                let h = match &item {
                    VItem::Line(l) => l.height,
                    VItem::Rule { height, .. } => *height,
                    _ => Scaled::ZERO,
                };
                let mut g = split_top_skip;
                g.width = if g.width > h { g.width - h } else { Scaled::ZERO };
                out.push(VItem::Glue { spec: g, discardable: true, span: SourceSpan::default() });
                out.push(item);
                seen_box = true;
            }
            VItem::Glue { .. } | VItem::Penalty(_) => {}
            // §968: whatsits (and marks) are kept.
            VItem::Whatsit(_) => out.push(item),
        }
    }
    out
}

/// tex.web §970 `vert_break`: the best place to break `items` for height `h` with depth
/// limit `d` (an index into `items`; `items.len()` is the end of the list).
fn vert_break(items: &[VItem], h: Scaled, d: Scaled) -> usize {
    let mut least_cost = AWFUL_BAD;
    let mut best_place = items.len();
    let mut cur_height = Scaled::ZERO;
    let mut prev_dp = Scaled::ZERO;
    let mut stretch = [Scaled::ZERO; 4];
    let mut shrink = Scaled::ZERO;
    let mut i = 0usize;
    loop {
        let p = items.get(i);
        let mut pi: Option<i32> = None;
        let mut update = false;
        match p {
            None => pi = Some(EJECT_PENALTY),
            Some(VItem::Line(l)) => {
                cur_height += prev_dp + l.height;
                prev_dp = l.depth;
            }
            Some(VItem::Rule { height, .. }) => {
                cur_height += prev_dp + *height;
                prev_dp = Scaled::ZERO;
            }
            Some(item @ VItem::Glue { .. }) if is_kern(item) => {
                if matches!(items.get(i + 1), Some(g @ VItem::Glue { .. }) if !is_kern(g)) {
                    pi = Some(0);
                }
                update = true;
            }
            Some(VItem::Glue { .. }) => {
                if i > 0 && matches!(items[i - 1], VItem::Line(_) | VItem::Rule { .. } | VItem::Whatsit(_)) {
                    pi = Some(0);
                }
                update = true;
            }
            Some(VItem::Penalty(n)) => pi = Some(*n),
            Some(VItem::Whatsit(_)) => {}
        }
        if let Some(pi) = pi.filter(|&v| v < INF_PENALTY) {
            let mut b: i64 = if cur_height < h {
                if stretch[1].sp() != 0 || stretch[2].sp() != 0 || stretch[3].sp() != 0 {
                    0
                } else {
                    badness((h - cur_height).sp() as i64, stretch[0].sp() as i64)
                }
            } else if cur_height - h > shrink {
                AWFUL_BAD
            } else {
                badness((cur_height - h).sp() as i64, shrink.sp() as i64)
            };
            if b < AWFUL_BAD {
                b = if pi <= EJECT_PENALTY {
                    pi as i64
                } else if b < INF_BAD {
                    b + pi as i64
                } else {
                    DEPLORABLE
                };
            }
            if b <= least_cost {
                best_place = i;
                least_cost = b;
            }
            if b == AWFUL_BAD || pi <= EJECT_PENALTY {
                return best_place;
            }
        }
        if update {
            if let Some(VItem::Glue { spec, .. }) = p {
                if !is_kern(p.unwrap()) {
                    stretch[spec.stretch_order as usize] += spec.stretch;
                    shrink += spec.shrink;
                }
                cur_height += prev_dp + spec.width;
                prev_dp = Scaled::ZERO;
            }
        }
        if prev_dp > d {
            cur_height += prev_dp - d;
            prev_dp = d;
        }
        i += 1;
    }
}

impl StomachBuilder {
    /// tex.web §977 `vsplit`: split box `reg` at the best break for height `h`; the rest
    /// (pruned, §968) stays in the register, the top part is returned packed to `h`.
    pub(in crate::engine) fn tex_vsplit(&mut self, reg: usize, h: Scaled, eqtb: &mut Eqtb, span: SourceSpan) -> Option<BuiltBox> {
        let data = eqtb.box_reg(reg).cloned()?;
        let items = match data.material.as_ref().and_then(|m| m.list.downcast_ref::<StoredBox>()) {
            Some(StoredBox { content: BoxContent::V(items), .. }) => items.clone(),
            _ => Vec::new(),
        };
        let split_max_depth = eqtb.dimen(DimenReg::SPLIT_MAX_DEPTH);
        let q = vert_break(&items, h, split_max_depth);
        let mut top = items;
        let rest = top.split_off(q.min(top.len()));
        let rest = prune_page_top(rest, eqtb.skip(SkipReg::SPLIT_TOPSKIP));
        if rest.is_empty() {
            eqtb.replace_box_reg_in_place(reg, None);
        } else {
            let layout = tex_vpack(&rest, BoxSpec::Natural, Scaled::MAX_DIMEN, false, span);
            eqtb.replace_box_reg_in_place(reg, Some(Arc::new(stored_box_data(layout, BoxContent::V(rest)))));
        }
        let layout = tex_vpack(&top, BoxSpec::To(h), split_max_depth, false, span);
        Some(BuiltBox { layout, is_vbox: true, text: String::new(), content: BoxContent::V(top) })
    }
}

/// A box register value holding `layout` and the list it was packed from.
pub(in crate::engine) fn stored_box_data(layout: LayoutBox, content: BoxContent) -> BoxRegData {
    let stored = StoredBox { layout, content };
    BoxRegData {
        is_vbox: matches!(stored.content, BoxContent::V(_)),
        width: stored.layout.width,
        height: stored.layout.height,
        depth: stored.layout.depth,
        tokens: Vec::new(),
        plain_text: String::new(),
        material: Some(BoxMaterial { fingerprint: det_hash128(&stored), list: Arc::new(stored) }),
    }
}
