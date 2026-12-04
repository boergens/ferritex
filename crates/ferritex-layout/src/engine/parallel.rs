//! Checkpoint-sharded multi-core Pass-2 typesetting with deterministic early-cutoff stitching
//! and exact page-delta relocation.
//!
//! When Pass 1 of a cold compile resolves cross-references (`\label`, `\ref`, `\pageref`, `\cite`)
//! on a large document (`>= 12` pages), Pass 2 shards the document across up to 16 worker threads
//! in `std::thread::scope`:
//! - Shard `0` runs on the calling thread from byte `0` up to `cp[s_1].safe_resume_byte_offset`.
//! - Shards `w = 1..W` resume concurrently from Pass-1 checkpoints `cp[s_w]` (sharing Pass 1's
//!   `HyphenationDict` zero-copy and pre-seeded with Pass 1's `box_memo` and resolved cross-refs)
//!   up to `cp[s_{w+1}].safe_resume_byte_offset` (Shard `W - 1` runs to `EndDocument`).
//! - Shards are stitched in `0..W` order:
//!   1) When shard `w - 1`'s outgoing checkpoint matches `cp[s_w]` (either at `page_delta == 0`
//!      or with `CountReg::PAGE_NO` shifted by `page_delta` when safe), shard `w` splices in `O(1)`.
//!   2) Otherwise, execution resumes from shard `w - 1`'s outgoing checkpoint and converges via
//!      early cutoff against shard `w`'s Pass-2 checkpoints, guaranteeing 100% bit-exact
//!      equivalence with single-threaded Pass 2.

use super::*;
#[cfg(not(target_arch = "wasm32"))]
use crate::engine::incremental::{
    mount_source_with_scanner_state, snapshot_carryover, start_job, top_level_cursor,
};
#[cfg(not(target_arch = "wasm32"))]
use ferritex_core::{CatCode, CsBinding, MacroDef};
use ferritex_vm::vm::TheoremStyleKind;
#[cfg(not(target_arch = "wasm32"))]
use ferritex_vm::{PrimId, Selector, Severity, XImageRecord};
#[cfg(target_arch = "wasm32")]
use ferritex_vm::XImageRecord;

/// Minimum number of Pass-1 shipped pages required before activating parallel Pass 2.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub(in crate::engine) const MIN_PARALLEL_PASS2_PAGES: usize = 12;

#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
fn theorem_defs_equal(
    a: &HashMap<String, TheoremEnvSpec>,
    b: &HashMap<String, TheoremEnvSpec>,
) -> bool {
    a.len() == b.len()
        && a.iter().all(|(k, va)| {
            b.get(k).is_some_and(|vb| {
                va.title == vb.title
                    && va.numbered == vb.numbered
                    && va.counter_reg == vb.counter_reg
                    && va.within_section == vb.within_section
                    && va.italic_body == vb.italic_body
            })
        })
}

/// Non-`Eqtb` VM state captured alongside each Pass-1 checkpoint in `compile_cold`.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
#[derive(Clone)]
pub(in crate::engine) struct Pass1CpMeta {
    pub fonts: Arc<FontSystem>,
    pub macros_len: usize,
    pub in_document: bool,
    pub last_ref_kind: String,
    pub theorem_style: TheoremStyleKind,
    pub theorem_defs: Arc<HashMap<String, TheoremEnvSpec>>,
    pub color_palette: Arc<ColorPalette>,
    pub graphics_paths: Vec<String>,
    pub hyperref_cfg: HyperrefConfig,
    pub algo_cfg: AlgoPkgConfig,
    pub has_chapters: bool,
    pub color_stacks: Vec<Vec<u32>>,
    pub glyph_to_unicode: Arc<HashMap<String, String>>,
    pub ximages: Vec<XImageRecord>,
    pub input_files: Vec<String>,
    pub label_hist_len: usize,
    pub kind_hist_len: usize,
    pub approx_count: usize,
    pub term_offset: usize,
    pub file_offset: usize,
}

#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub(in crate::engine) struct Pass1MetaTracker {
    fonts: Arc<FontSystem>,
    theorem_defs: Arc<HashMap<String, TheoremEnvSpec>>,
    color_palette: Arc<ColorPalette>,
    glyph_to_unicode: Arc<HashMap<String, String>>,
    seen_labels: HashMap<String, String>,
    seen_kinds: HashMap<String, String>,
    pub label_history: Vec<(String, String)>,
    pub kind_history: Vec<(String, String)>,
}

impl Pass1MetaTracker {
    pub(in crate::engine) fn new(initial_fonts: &FontSystem) -> Self {
        Self {
            fonts: Arc::new(initial_fonts.clone()),
            theorem_defs: Arc::new(HashMap::new()),
            color_palette: Arc::new(ColorPalette::new()),
            glyph_to_unicode: Arc::new(HashMap::new()),
            seen_labels: HashMap::new(),
            seen_kinds: HashMap::new(),
            label_history: Vec::new(),
            kind_history: Vec::new(),
        }
    }

    pub(in crate::engine) fn capture(&mut self, vm: &TexVm<'_>, in_document: bool) -> Pass1CpMeta {
        if self.fonts.slots() != vm.fonts.slots()
            || self.fonts.loaded_virtual_fonts != vm.fonts.loaded_virtual_fonts
        {
            self.fonts = Arc::new(vm.fonts.clone());
        }
        if !theorem_defs_equal(&self.theorem_defs, &vm.theorem_defs) {
            self.theorem_defs = Arc::new(vm.theorem_defs.clone());
        }
        if *self.color_palette != vm.color_palette {
            self.color_palette = Arc::new(vm.color_palette.clone());
        }
        if *self.glyph_to_unicode != vm.glyph_to_unicode {
            self.glyph_to_unicode = Arc::new(vm.glyph_to_unicode.clone());
        }
        for (k, v) in &vm.labels {
            if self.seen_labels.get(k) != Some(v) {
                self.label_history.push((k.clone(), v.clone()));
                self.seen_labels.insert(k.clone(), v.clone());
            }
        }
        for (k, v) in &vm.label_kinds {
            if self.seen_kinds.get(k) != Some(v) {
                self.kind_history.push((k.clone(), v.clone()));
                self.seen_kinds.insert(k.clone(), v.clone());
            }
        }
        Pass1CpMeta {
            fonts: Arc::clone(&self.fonts),
            macros_len: vm.macros.len(),
            in_document,
            last_ref_kind: vm.last_ref_kind.clone(),
            theorem_style: vm.theorem_style,
            theorem_defs: Arc::clone(&self.theorem_defs),
            color_palette: Arc::clone(&self.color_palette),
            graphics_paths: vm.graphics_paths.clone(),
            hyperref_cfg: vm.hyperref_cfg.clone(),
            algo_cfg: vm.algo_cfg.clone(),
            has_chapters: vm.has_chapters,
            color_stacks: vm.color_stacks.clone(),
            glyph_to_unicode: Arc::clone(&self.glyph_to_unicode),
            ximages: vm.ximages.clone(),
            input_files: vm.input_files.clone(),
            label_hist_len: self.label_history.len(),
            kind_hist_len: self.kind_history.len(),
            approx_count: vm.approximation_count,
            term_offset: vm.transcript.term_offset(),
            file_offset: vm.transcript.file_offset(),
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone)]
struct VmSideState {
    in_document: bool,
    last_ref_kind: String,
    theorem_style: TheoremStyleKind,
    theorem_defs: HashMap<String, TheoremEnvSpec>,
    color_palette: ColorPalette,
    graphics_paths: Vec<String>,
    hyperref_cfg: HyperrefConfig,
    algo_cfg: AlgoPkgConfig,
    has_chapters: bool,
    color_stacks: Vec<Vec<u32>>,
    glyph_to_unicode: HashMap<String, String>,
    ximages: Vec<XImageRecord>,
    input_files: Vec<String>,
}

#[cfg(not(target_arch = "wasm32"))]
impl PartialEq for VmSideState {
    fn eq(&self, other: &Self) -> bool {
        self.in_document == other.in_document
            && self.last_ref_kind == other.last_ref_kind
            && self.theorem_style == other.theorem_style
            && theorem_defs_equal(&self.theorem_defs, &other.theorem_defs)
            && self.color_palette == other.color_palette
            && self.graphics_paths == other.graphics_paths
            && self.hyperref_cfg == other.hyperref_cfg
            && self.algo_cfg == other.algo_cfg
            && self.has_chapters == other.has_chapters
            && self.color_stacks == other.color_stacks
            && self.glyph_to_unicode == other.glyph_to_unicode
            && self.ximages == other.ximages
            && self.input_files == other.input_files
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Eq for VmSideState {}

#[cfg(not(target_arch = "wasm32"))]
impl VmSideState {
    fn from_vm(vm: &TexVm<'_>, in_document: bool) -> Self {
        Self {
            in_document,
            last_ref_kind: vm.last_ref_kind.clone(),
            theorem_style: vm.theorem_style,
            theorem_defs: vm.theorem_defs.clone(),
            color_palette: vm.color_palette.clone(),
            graphics_paths: vm.graphics_paths.clone(),
            hyperref_cfg: vm.hyperref_cfg.clone(),
            algo_cfg: vm.algo_cfg.clone(),
            has_chapters: vm.has_chapters,
            color_stacks: vm.color_stacks.clone(),
            glyph_to_unicode: vm.glyph_to_unicode.clone(),
            ximages: vm.ximages.clone(),
            input_files: vm.input_files.clone(),
        }
    }

    fn from_meta(meta: &Pass1CpMeta) -> Self {
        Self {
            in_document: meta.in_document,
            last_ref_kind: meta.last_ref_kind.clone(),
            theorem_style: meta.theorem_style,
            theorem_defs: (*meta.theorem_defs).clone(),
            color_palette: (*meta.color_palette).clone(),
            graphics_paths: meta.graphics_paths.clone(),
            hyperref_cfg: meta.hyperref_cfg.clone(),
            algo_cfg: meta.algo_cfg.clone(),
            has_chapters: meta.has_chapters,
            color_stacks: meta.color_stacks.clone(),
            glyph_to_unicode: (*meta.glyph_to_unicode).clone(),
            ximages: meta.ximages.clone(),
            input_files: meta.input_files.clone(),
        }
    }

    fn apply_to_vm(&self, vm: &mut TexVm<'_>) {
        if self.in_document {
            prime_vm_in_document(vm);
        }
        vm.last_ref_kind = self.last_ref_kind.clone();
        vm.theorem_style = self.theorem_style;
        vm.theorem_defs = self.theorem_defs.clone();
        vm.color_palette = self.color_palette.clone();
        vm.graphics_paths = self.graphics_paths.clone();
        vm.hyperref_cfg = self.hyperref_cfg.clone();
        vm.algo_cfg = self.algo_cfg.clone();
        vm.has_chapters = self.has_chapters;
        vm.color_stacks = self.color_stacks.clone();
        vm.glyph_to_unicode = self.glyph_to_unicode.clone();
        vm.ximages = self.ximages.clone();
        vm.input_files = self.input_files.clone();
    }
}

pub(in crate::engine) fn parallel_pass2_enabled() -> bool {
    #[cfg(target_arch = "wasm32")]
    {
        false
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        match std::env::var("FERRITEX_PARALLEL_PASS2") {
            Ok(v) => !matches!(v.trim(), "0" | "false" | "FALSE" | "off" | "OFF"),
            Err(_) => true,
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn find_subslice(haystack: &[u8], needle: &[u8]) -> bool {
    let Some((&first, rest)) = needle.split_first() else {
        return true;
    };
    if haystack.len() < needle.len() {
        return false;
    }
    let end = haystack.len() - needle.len() + 1;
    let mut pos = 0usize;
    while let Some(rel) = haystack[pos..end].iter().position(|&b| b == first) {
        let idx = pos + rel;
        if &haystack[idx + 1..idx + needle.len()] == rest {
            return true;
        }
        pos = idx + 1;
    }
    false
}

#[cfg(not(target_arch = "wasm32"))]
fn source_uses_unsharded_primitives(source: &[u8]) -> bool {
    find_subslice(source, b"\\openout")
        || find_subslice(source, b"\\newwrite")
        || find_subslice(source, b"\\topmark")
        || find_subslice(source, b"\\firstmark")
        || find_subslice(source, b"\\botmark")
}

#[cfg(not(target_arch = "wasm32"))]
fn bytes_read_page_counter(b: &[u8]) -> bool {
    find_subslice(b, b"\\thepage")
        || find_subslice(b, b"\\count0")
        || find_subslice(b, b"\\c@page")
        || find_subslice(b, b"\\value{page}")
        || find_subslice(b, b"\\arabic{page}")
        || find_subslice(b, b"\\roman{page}")
        || find_subslice(b, b"\\Roman{page}")
        || find_subslice(b, b"\\alph{page}")
        || find_subslice(b, b"\\Alph{page}")
}

#[cfg(not(target_arch = "wasm32"))]
fn sty_reads_page_counter(b: &[u8]) -> bool {
    if !bytes_read_page_counter(b) {
        return false;
    }
    for line in b.split(|&c| c == b'\n') {
        let trimmed = line.iter().copied().skip_while(|&c| c == b' ' || c == b'\t').collect::<Vec<u8>>();
        if trimmed.first() == Some(&b'%') || !bytes_read_page_counter(&trimmed) {
            continue;
        }
        if find_subslice(&trimmed, b"@odd")
            || find_subslice(&trimmed, b"@even")
            || find_subslice(&trimmed, b"@recto")
            || find_subslice(&trimmed, b"@verso")
            || find_subslice(&trimmed, b"\\newlabel")
        {
            continue;
        }
        return true;
    }
    false
}

#[cfg(not(target_arch = "wasm32"))]
enum PagerefDeps {
    None,
    Keys(Vec<String>),
    Any,
}

#[cfg(not(target_arch = "wasm32"))]
fn scan_pageref_bytes(b: &[u8], keys: &mut Vec<String>) -> bool {
    if find_subslice(b, b"pdfpageref") {
        return false;
    }
    let needle = b"pageref";
    if b.len() < needle.len() {
        return true;
    }
    let end = b.len() - needle.len() + 1;
    let mut pos = 0usize;
    while let Some(rel) = b[pos..end].iter().position(|&c| c == b'p') {
        let idx = pos + rel;
        if &b[idx..idx + needle.len()] == needle {
            // Check whether preceded by `\` (e.g. `\pageref`, `\cpageref`, `\Cpageref`, `\autopageref`)
            let mut bs = idx;
            while bs > 0 && b[bs - 1].is_ascii_alphabetic() {
                bs -= 1;
            }
            if bs > 0 && b[bs - 1] == b'\\' {
                let mut cur = idx + needle.len();
                while cur < b.len() && (b[cur] == b' ' || b[cur] == b'\t' || b[cur] == b'*') {
                    cur += 1;
                }
                if cur >= b.len() || b[cur] != b'{' {
                    return false;
                }
                cur += 1;
                let arg_start = cur;
                while cur < b.len() && b[cur] != b'}' {
                    let ch = b[cur];
                    if ch == b'#' || ch == b'\\' || ch == b'{' || ch == b'\n' || cur - arg_start > 160 {
                        return false;
                    }
                    cur += 1;
                }
                if cur >= b.len() || b[cur] != b'}' {
                    return false;
                }
                let Ok(raw_keys) = std::str::from_utf8(&b[arg_start..cur]) else {
                    return false;
                };
                for part in raw_keys.split(',') {
                    let kt = part.trim();
                    if !kt.is_empty() && !keys.iter().any(|existing| existing == kt) {
                        keys.push(kt.to_string());
                    }
                }
            }
        }
        pos = idx + 1;
    }
    true
}

#[cfg(not(target_arch = "wasm32"))]
fn pageref_pages_compatible(
    deps: &PagerefDeps,
    cur: &HashMap<String, i32>,
    expected: &HashMap<String, i32>,
) -> bool {
    match deps {
        PagerefDeps::None => true,
        PagerefDeps::Keys(keys) => keys.iter().all(|k| cur.get(k) == expected.get(k)),
        PagerefDeps::Any => cur == expected,
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn bytes_mutate_hyphenation(b: &[u8]) -> bool {
    find_subslice(b, b"\\hyphenation") || find_subslice(b, b"\\patterns")
}

#[cfg(not(target_arch = "wasm32"))]
fn prime_vm_in_document(vm: &mut TexVm<'_>) {
    if let Some(begin_id) = vm.interner.lookup("begin") {
        if matches!(
            vm.eqtb.cs(begin_id),
            CsBinding::Primitive(p) if p == PrimId::BeginEnv as u16
        ) && vm.eqtb.catcode('\\') == CatCode::Escape
            && vm.eqtb.catcode('{') == CatCode::BeginGroup
            && vm.eqtb.catcode('}') == CatCode::EndGroup
        {
            vm.mount_main_source(Arc::from(&b"\\begin{document}"[..]), 0, 1);
            let _ = vm.next_layout_command();
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn build_macro_arena_prefix(
    base_macros: &MacroArena,
    pass1_defs: &[Arc<MacroDef>],
    target_len: usize,
) -> MacroArena {
    let mut arena = base_macros.clone();
    let start = arena.len().min(target_len);
    for def in &pass1_defs[start..target_len] {
        arena.push_shared(Arc::clone(def));
    }
    arena
}

#[cfg(not(target_arch = "wasm32"))]
fn build_expected_map_at_cp(
    pass1_end: &HashMap<String, String>,
    history: &[(String, String)],
    hist_len: usize,
) -> HashMap<String, String> {
    let mut m = pass1_end.clone();
    for (k, v) in &history[..hist_len.min(history.len())] {
        m.insert(k.clone(), v.clone());
    }
    m
}

#[cfg(not(target_arch = "wasm32"))]
fn fonts_equal(a: &FontSystem, b: &FontSystem) -> bool {
    a.loaded_virtual_fonts == b.loaded_virtual_fonts && a.slots() == b.slots()
}

#[cfg(not(target_arch = "wasm32"))]
fn append_transcript_raw(dst: &mut Transcript, term_chunk: &str, log_chunk: &str) {
    if term_chunk.is_empty() && log_chunk.is_empty() {
        return;
    }
    let saved = dst.max_print_line();
    dst.set_max_print_line(usize::MAX);
    if !term_chunk.is_empty() {
        dst.print(Selector::TermOnly, term_chunk);
    }
    if !log_chunk.is_empty() {
        dst.print(Selector::LogOnly, log_chunk);
    }
    dst.set_max_print_line(saved);
}

#[cfg(not(target_arch = "wasm32"))]
fn append_diagnostics_capped(
    dst: &mut Vec<VmDiagnostic>,
    total_approx: &mut usize,
    total_non_approx: &mut usize,
    slice: &[VmDiagnostic],
    raw_approx_delta: usize,
) {
    let mut seen_approx_in_slice = 0usize;
    for d in slice {
        if d.severity == Severity::Approximation {
            seen_approx_in_slice += 1;
            let cur_idx = *total_approx + seen_approx_in_slice;
            if cur_idx <= 1024 {
                dst.push(d.clone());
            }
        } else if *total_non_approx < 4096
            || d.message.starts_with("TeX capacity exceeded")
            || d.message.starts_with("interrupted:")
        {
            *total_non_approx += 1;
            dst.push(d.clone());
        }
    }
    *total_approx += raw_approx_delta.max(seen_approx_in_slice);
}

/// Check whether `actual_cp` and `cand_cp` represent the exact same VM/Stomach state up to a
/// pure page-number shift `page_delta = actual_cp.after_page - cand_cp.after_page`.
#[cfg(not(target_arch = "wasm32"))]
fn match_checkpoint_with_page_delta(
    actual_cp: &Checkpoint<EngineCarryover>,
    cand_cp: &Checkpoint<EngineCarryover>,
    allow_nonzero_page_delta: bool,
) -> Option<isize> {
    if actual_cp.safe_resume_byte_offset != cand_cp.safe_resume_byte_offset {
        return None;
    }
    if actual_cp.after_page == cand_cp.after_page {
        return (actual_cp.state_hash == cand_cp.state_hash).then_some(0);
    }
    if !allow_nonzero_page_delta {
        return None;
    }
    let page_delta = (actual_cp.after_page as isize) - (cand_cp.after_page as isize);
    let actual_pno = actual_cp.eqtb.count(CountReg::PAGE_NO);
    let cand_pno = cand_cp.eqtb.count(CountReg::PAGE_NO);
    if (actual_pno as isize) != (cand_pno as isize) + page_delta || actual_pno < 1 {
        return None;
    }
    let cls_raw = actual_cp.eqtb.count(LAYOUT_CLASS_REG);
    if matches!(cls_raw & 0xFF, 1 | 2 | 8 | 10 | 12) {
        return None;
    }
    let mut shifted_eqtb = cand_cp.eqtb.clone();
    shifted_eqtb.set_count(CountReg::PAGE_NO, actual_pno, true);
    (Checkpoint::compute_hash(&shifted_eqtb, &cand_cp.carryover) == actual_cp.state_hash)
        .then_some(page_delta)
}

#[cfg(not(target_arch = "wasm32"))]
fn can_relocate_pages(
    pages: &[ShippedPage],
    page_delta: isize,
    start_eqtb: &Eqtb,
    end_eqtb: &Eqtb,
) -> bool {
    if page_delta == 0 {
        return true;
    }
    let cls_raw = start_eqtb.count(LAYOUT_CLASS_REG);
    if end_eqtb.count(LAYOUT_CLASS_REG) != cls_raw {
        return false;
    }
    let cls_kind = cls_raw & 0xFF;
    if matches!(cls_kind, 1 | 2 | 8 | 10 | 12)
        || (cls_kind == 3 && (cls_raw & LAYOUT_FLAG_SIG_ALTERNATE) == 0)
    {
        return false;
    }
    let nonacm = (cls_raw & 512) != 0;
    if start_eqtb.dimen(DimenReg::HOFFSET) != end_eqtb.dimen(DimenReg::HOFFSET)
        || start_eqtb.dimen(DimenReg::FULL_TEXTWIDTH) != end_eqtb.dimen(DimenReg::FULL_TEXTWIDTH)
        || start_eqtb.dimen(DimenReg::HSIZE) != end_eqtb.dimen(DimenReg::HSIZE)
        || (end_eqtb.count(CountReg::PAGE_NO) as isize)
            - (start_eqtb.count(CountReg::PAGE_NO) as isize)
            != (pages.len() as isize)
    {
        return false;
    }
    for page in pages {
        let Some(new_pnum) = (page.page_number as isize)
            .checked_add(page_delta)
            .filter(|&p| p >= 1)
        else {
            return false;
        };
        let _ = new_pnum;
        let new_disp = page.display_number.saturating_add(page_delta as i32);
        if new_disp < 1 {
            return false;
        }
        if !(cls_kind == 3 && nonacm) {
            let Some(LayoutElement::GlyphRun {
                x,
                width,
                text,
                color_rgba,
                span,
                ..
            }) = page.elements.last()
            else {
                return false;
            };
            let exp_x = start_eqtb.dimen(DimenReg::HOFFSET)
                + Scaled::from_sp(
                    (start_eqtb
                        .dimen(DimenReg::FULL_TEXTWIDTH)
                        .max(start_eqtb.dimen(DimenReg::HSIZE))
                        .sp()
                        - width.sp())
                        / 2,
                );
            if *color_rgba != 0x0000_00ff
                || *span != SourceSpan::default()
                || *text != page.display_number.to_string()
                || (*x - exp_x).sp().abs() > 4
                || page.page_width != start_eqtb.dimen(DimenReg::PDF_PAGE_WIDTH)
                || page.page_height != start_eqtb.dimen(DimenReg::PDF_PAGE_HEIGHT)
            {
                return false;
            }
        }
    }
    true
}

#[cfg(not(target_arch = "wasm32"))]
fn relocate_page_in_place(
    page: &mut ShippedPage,
    page_delta: isize,
    hoffset: Scaled,
    full_tw: Scaled,
    no_footer: bool,
    fonts: &FontSystem,
) {
    if page_delta == 0 {
        return;
    }
    let new_pnum = ((page.page_number as isize) + page_delta) as usize;
    let new_disp = page.display_number + (page_delta as i32);
    if !no_footer {
        if let Some(LayoutElement::GlyphRun {
            x,
            text,
            font,
            width,
            ..
        }) = page.elements.last_mut()
        {
            let new_text = new_disp.to_string();
            let helper = StomachBuilder::new(0);
            let pg_box = helper.text_box(&new_text, *font, 0x0000_00ff, SourceSpan::default(), fonts);
            *x = hoffset + Scaled::from_sp((full_tw.sp() - pg_box.width.sp()) / 2);
            *text = new_text;
            *width = pg_box.width;
        }
    }
    for o in &mut page.outlines {
        o.page_index = new_pnum - 1;
    }
    page.page_number = new_pnum;
    page.display_number = new_disp;
    page.content_hash = compute_page_visual_hash(
        new_disp,
        page.page_width,
        page.page_height,
        page.page_bg_rgba,
        &page.elements,
    );
}

#[cfg(not(target_arch = "wasm32"))]
fn relocate_checkpoint_in_place(cp: &mut Checkpoint<EngineCarryover>, page_delta: isize) {
    if page_delta == 0 {
        return;
    }
    cp.after_page = ((cp.after_page as isize) + page_delta) as usize;
    let old_pno = cp.eqtb.count(CountReg::PAGE_NO);
    cp.eqtb
        .set_count(CountReg::PAGE_NO, old_pno + (page_delta as i32), true);
    cp.state_hash = Checkpoint::compute_hash(&cp.eqtb, &cp.carryover);
}

#[cfg(not(target_arch = "wasm32"))]
struct ShardPageCp {
    cp: Checkpoint<EngineCarryover>,
    local_pages_len: usize,
    diag_len: usize,
    approx_count: usize,
    term_len: usize,
    log_len: usize,
    term_offset: usize,
    file_offset: usize,
    side: VmSideState,
    fonts: Arc<FontSystem>,
    macros_len: usize,
    labels: Arc<HashMap<String, String>>,
    label_kinds: Arc<HashMap<String, String>>,
    label_pages: Arc<HashMap<String, i32>>,
}

#[cfg(not(target_arch = "wasm32"))]
struct ShardOutput {
    pages: Vec<ShippedPage>,
    zero_cp: Option<Checkpoint<EngineCarryover>>,
    page_cps: Vec<ShardPageCp>,
    end_cp: Option<Checkpoint<EngineCarryover>>,
    end_side: VmSideState,
    interner: SymbolInterner,
    macros: MacroArena,
    fonts: FontSystem,
    new_box_memo: Vec<(u128, LayoutBox)>,
    memo_hits: usize,
    first_page_us: u64,
    diagnostics: Vec<VmDiagnostic>,
    start_approx_count: usize,
    end_approx_count: usize,
    term: String,
    log: String,
    start_labels: HashMap<String, String>,
    start_label_kinds: HashMap<String, String>,
    labels: HashMap<String, String>,
    label_kinds: HashMap<String, String>,
    label_pages: HashMap<String, i32>,
    citations: HashMap<String, usize>,
    citation_labels: HashMap<String, String>,
    stopped_early: bool,
}

#[cfg(not(target_arch = "wasm32"))]
struct SharedPass2Ctx<'a> {
    src_arc: Arc<[u8]>,
    vfs: &'a dyn VirtualFileSystem,
    base_eqtb: Option<&'a Eqtb>,
    base_interner: &'a SymbolInterner,
    base_macros: &'a MacroArena,
    base_fonts: &'a FontSystem,
    pass1_defs: &'a [Arc<MacroDef>],
    hyphenation: &'a HyphenationDict,
    source_mutates_hyphenation: bool,
    has_pageref: bool,
    box_memo: &'a HashMap<u128, LayoutBox>,
    jobname: &'a str,
    main_file_name: &'a str,
    job_date: JobDate,
    max_print_line: usize,
    pass2_limits: ResourceLimits,
    labels: &'a HashMap<String, String>,
    label_kinds: &'a HashMap<String, String>,
    label_pages: &'a HashMap<String, i32>,
    citations: &'a HashMap<String, usize>,
    citation_labels: &'a HashMap<String, String>,
    toc_entries: &'a [TocEntry],
    has_table_of_contents: bool,
    has_chapters: bool,
    label_history: &'a [(String, String)],
    kind_history: &'a [(String, String)],
    pass1_cps: &'a [Checkpoint<EngineCarryover>],
    pass1_meta: &'a [Pass1CpMeta],
}

#[cfg(not(target_arch = "wasm32"))]
fn run_shard_worker(
    shard_idx: usize,
    start_cp_idx: Option<usize>,
    stop_offset: Option<u32>,
    ctx: &SharedPass2Ctx<'_>,
    outer_clock: &PerfClock,
) -> ShardOutput {
    let mut interner = ctx.base_interner.clone();
    // Share `ctx.hyphenation` (`&HyphenationDict`) zero-copy across all shards `0..W` whenever
    // the document does not execute `\patterns` or `\hyphenation` (eliminates cloning ~5,500 trie
    // nodes on Shard 0 as well as workers `1..W`!).
    let share_hyph_readonly = !ctx.source_mutates_hyphenation;
    let mut vm_hyph = if share_hyph_readonly {
        HyphenationDict::new()
    } else {
        ctx.hyphenation.clone()
    };
    let mut local_memo: HashMap<u128, LayoutBox> = if ctx.box_memo.is_empty() {
        HashMap::new()
    } else {
        ctx.box_memo.clone()
    };

    let (mut macros, mut fonts, eqtb, start_cp_opt, start_meta_opt, mut cur_fonts_snap) =
        match start_cp_idx {
            None => {
                let eq = ctx.base_eqtb.cloned().unwrap_or_else(Eqtb::new);
                let f = ctx.base_fonts.clone();
                let f_arc = Arc::new(f.clone());
                (ctx.base_macros.clone(), f, eq, None, None, f_arc)
            }
            Some(idx) => {
                let cp = &ctx.pass1_cps[idx];
                let meta = &ctx.pass1_meta[idx];
                let m = build_macro_arena_prefix(ctx.base_macros, ctx.pass1_defs, meta.macros_len);
                let f = (*meta.fonts).clone();
                let f_arc = Arc::clone(&meta.fonts);
                (m, f, cp.eqtb.clone(), Some(cp), Some(meta), f_arc)
            }
        };

    let fresh_job = start_cp_opt.is_none();
    let mut vm = TexVm::new(
        eqtb,
        &mut interner,
        &mut macros,
        &mut fonts,
        &mut vm_hyph,
        ctx.vfs,
    );
    start_job(
        &mut vm,
        ctx.jobname,
        ctx.main_file_name,
        ctx.job_date,
        ctx.max_print_line,
        fresh_job,
    );

    let (start_labels, start_label_kinds) = if let Some(meta) = start_meta_opt {
        (
            build_expected_map_at_cp(ctx.labels, ctx.label_history, meta.label_hist_len),
            build_expected_map_at_cp(ctx.label_kinds, ctx.kind_history, meta.kind_hist_len),
        )
    } else {
        (ctx.labels.clone(), ctx.label_kinds.clone())
    };

    vm.labels = start_labels.clone();
    vm.label_kinds = start_label_kinds.clone();
    vm.label_pages = if shard_idx > 0 && !ctx.has_pageref {
        HashMap::new()
    } else {
        ctx.label_pages.clone()
    };
    vm.citations = ctx.citations.clone();
    vm.citation_labels = ctx.citation_labels.clone();
    vm.toc_entries = ctx.toc_entries.to_vec();
    vm.has_table_of_contents = ctx.has_table_of_contents;
    vm.has_chapters = ctx.has_chapters;

    let mut in_document_now = false;
    let mut start_approx_count = 0usize;
    let mut stomach = if let (Some(cp), Some(meta)) = (start_cp_opt, start_meta_opt) {
        in_document_now = meta.in_document;
        let side = VmSideState::from_meta(meta);
        side.apply_to_vm(&mut vm);
        if cp.carryover.base_font_pt_sp > 0 {
            vm.base_font_pt = (cp.carryover.base_font_pt_sp as f64) / 65536.0;
        }
        vm.title_text = cp.carryover.title.clone();
        vm.author_text = cp.carryover.author.clone();
        vm.date_text = cp.carryover.date.clone();
        vm.last_ref_value = cp.carryover.last_ref_value.clone();
        start_approx_count = meta.approx_count;
        vm.approximation_count = start_approx_count;
        mount_source_with_scanner_state(
            &mut vm,
            Arc::clone(&ctx.src_arc),
            cp.safe_resume_byte_offset,
            cp.line,
            cp.carryover.scanner_state,
        );
        StomachBuilder::from_carryover(cp.after_page, cp.carryover.page.clone())
    } else {
        vm.mount_main_source(Arc::clone(&ctx.src_arc), 0, 1);
        StomachBuilder::new(0)
    };
    vm.set_limits(ctx.pass2_limits);

    let mut zero_cp: Option<Checkpoint<EngineCarryover>> = None;
    if shard_idx == 0 && ctx.base_eqtb.is_some() {
        let co = snapshot_carryover(&stomach, &vm, ScannerState::NewLine);
        zero_cp = Some(Checkpoint::capture(0, 0, 1, &vm.eqtb, co));
    }

    let mut page_cps: Vec<ShardPageCp> = Vec::new();
    let mut end_cp: Option<Checkpoint<EngineCarryover>> = None;
    let mut first_page_us = 0u64;
    let mut cur_labels_snap = Arc::new(vm.labels.clone());
    let mut cur_kinds_snap = Arc::new(vm.label_kinds.clone());
    let mut cur_lpages_snap = Arc::new(vm.label_pages.clone());

    while let Some(cmd) = vm.next_layout_command() {
        let is_end = matches!(cmd, StomachCommand::EndDocument);
        let is_begin_doc = matches!(cmd, StomachCommand::BeginDocument { .. });
        if is_begin_doc {
            in_document_now = true;
            vm.sync_begin_document_spacing();
            activate_class_fonts(&mut vm.eqtb, vm.fonts, ctx.vfs);
        }
        let hyph_ref: &HyphenationDict = if share_hyph_readonly {
            ctx.hyphenation
        } else {
            vm.hyphenation
        };
        stomach.process_command(cmd, &mut vm.eqtb, vm.fonts, hyph_ref, &mut local_memo);
        stomach.check_memory(&mut vm);
        if shard_idx == 0 && first_page_us == 0 && !stomach.shipped_pages.is_empty() {
            first_page_us = outer_clock.elapsed_us();
        }

        if is_begin_doc && stomach.at_safe_point() && vm.in_outer_vertical_mode() {
            if let Some((off, line, sc_state)) = top_level_cursor(&vm) {
                let co = snapshot_carryover(&stomach, &vm, sc_state);
                zero_cp = Some(Checkpoint::capture(0, off, line, &vm.eqtb, co));
            }
        } else if stomach.shipped_since_last_check > 0
            && stomach.at_safe_point()
            && vm.in_outer_vertical_mode()
        {
            if let Some((off, line, sc_state)) = top_level_cursor(&vm) {
                stomach.shipped_since_last_check = 0;
                let after_page = stomach.total_shipped_count();
                let co = snapshot_carryover(&stomach, &vm, sc_state);
                let cp = Checkpoint::capture(after_page, off, line, &vm.eqtb, co);
                if !fonts_equal(&cur_fonts_snap, vm.fonts) {
                    cur_fonts_snap = Arc::new(vm.fonts.clone());
                }
                if *cur_labels_snap != vm.labels {
                    cur_labels_snap = Arc::new(vm.labels.clone());
                }
                if *cur_kinds_snap != vm.label_kinds {
                    cur_kinds_snap = Arc::new(vm.label_kinds.clone());
                }
                if *cur_lpages_snap != vm.label_pages {
                    cur_lpages_snap = Arc::new(vm.label_pages.clone());
                }
                let side = VmSideState::from_vm(&vm, in_document_now);
                page_cps.push(ShardPageCp {
                    cp: cp.clone(),
                    local_pages_len: stomach.shipped_pages.len(),
                    diag_len: vm.diagnostics.len(),
                    approx_count: vm.approximation_count,
                    term_len: vm.transcript.terminal().len(),
                    log_len: vm.transcript.log().len(),
                    term_offset: vm.transcript.term_offset(),
                    file_offset: vm.transcript.file_offset(),
                    side,
                    fonts: Arc::clone(&cur_fonts_snap),
                    macros_len: vm.macros.len(),
                    labels: Arc::clone(&cur_labels_snap),
                    label_kinds: Arc::clone(&cur_kinds_snap),
                    label_pages: Arc::clone(&cur_lpages_snap),
                });
                if let Some(target_off) = stop_offset {
                    if off >= target_off {
                        end_cp = Some(cp);
                        break;
                    }
                }
            }
        } else if let Some(target_off) = stop_offset {
            if stomach.at_safe_point() && vm.in_outer_vertical_mode() {
                if let Some((off, line, sc_state)) = top_level_cursor(&vm) {
                    if off >= target_off {
                        let after_page = stomach.total_shipped_count();
                        let co = snapshot_carryover(&stomach, &vm, sc_state);
                        end_cp = Some(Checkpoint::capture(after_page, off, line, &vm.eqtb, co));
                        break;
                    }
                }
            }
        }

        if is_end {
            break;
        }
    }

    let stopped_early = vm.run_stop().is_some();
    if stop_offset.is_none() && !stopped_early {
        let hyph_ref: &HyphenationDict = if share_hyph_readonly {
            ctx.hyphenation
        } else {
            vm.hyphenation
        };
        stomach.finish_document(&mut vm.eqtb, vm.fonts, hyph_ref);
        if shard_idx == 0 && first_page_us == 0 && !stomach.shipped_pages.is_empty() {
            first_page_us = outer_clock.elapsed_us();
        }
    }

    let end_side = VmSideState::from_vm(&vm, in_document_now);
    let diagnostics = vm.diagnostics;
    let end_approx_count = vm.approximation_count;
    let term = vm.transcript.terminal().to_string();
    let log = vm.transcript.log().to_string();
    let labels = vm.labels;
    let label_kinds = vm.label_kinds;
    let label_pages = vm.label_pages;
    let citations = vm.citations;
    let citation_labels = vm.citation_labels;

    let mut new_box_memo = Vec::new();
    if local_memo.len() > ctx.box_memo.len() {
        for (k, v) in local_memo {
            if !ctx.box_memo.contains_key(&k) {
                new_box_memo.push((k, v));
            }
        }
    }

    ShardOutput {
        pages: stomach.shipped_pages,
        zero_cp,
        page_cps,
        end_cp,
        end_side,
        interner,
        macros,
        fonts,
        new_box_memo,
        memo_hits: stomach.memo_hits,
        first_page_us,
        diagnostics,
        start_approx_count,
        end_approx_count,
        term,
        log,
        start_labels,
        start_label_kinds,
        labels,
        label_kinds,
        label_pages,
        citations,
        citation_labels,
        stopped_early,
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn is_forced_page_break_anchor(source: &[u8], cp: &Checkpoint<EngineCarryover>) -> bool {
    if cp.carryover.page.has_boxes_on_page
        || !cp.carryover.page.pending_vitems.is_empty()
        || !cp.carryover.page.pending_top_floats.is_empty()
    {
        return false;
    }
    let end = (cp.safe_resume_byte_offset as usize).min(source.len());
    let start = end.saturating_sub(64);
    let win = &source[start..end];
    find_subslice(win, b"\\newpage")
        || find_subslice(win, b"\\clearpage")
        || find_subslice(win, b"\\cleardoublepage")
        || find_subslice(win, b"\\include{")
}

#[cfg(not(target_arch = "wasm32"))]
fn select_shard_starts(
    source: &[u8],
    total_pass1_pages: usize,
    cps: &[Checkpoint<EngineCarryover>],
    meta: &[Pass1CpMeta],
    ended_in_document: bool,
) -> Vec<usize> {
    let avail = std::thread::available_parallelism().map_or(1, |n| n.get());
    if avail < 2 || total_pass1_pages < MIN_PARALLEL_PASS2_PAGES || cps.len() != meta.len() {
        return Vec::new();
    }

    let mut eligible: Vec<usize> = Vec::with_capacity(cps.len());
    let mut prev_off = 0u32;
    for (i, (cp, m)) in cps.iter().zip(meta.iter()).enumerate() {
        if cp.after_page >= 1
            && cp.after_page < total_pass1_pages
            && cp.eqtb.group_level() == 0
            && m.in_document == ended_in_document
            && m.term_offset == 0
            && m.file_offset == 0
            && cp.safe_resume_byte_offset > prev_off
        {
            eligible.push(i);
            prev_off = cp.safe_resume_byte_offset;
        }
    }
    if eligible.is_empty() {
        return Vec::new();
    }

    let workers = (total_pass1_pages / 12)
        .clamp(2, 14)
        .min(avail)
        .min(eligible.len() + 1);
    if workers < 2 {
        return Vec::new();
    }

    // Space shard boundaries evenly by `after_page`, preferring explicit forced-page-break
    // anchors (`\newpage`, `\clearpage`, `\cleardoublepage`, `\include`) within `anchor_radius`
    // so shards remain phase-locked even when resolved cross-references shift earlier line breaks!
    let anchor_flags: Vec<bool> = eligible
        .iter()
        .map(|&idx| is_forced_page_break_anchor(source, &cps[idx]))
        .collect();
    let anchor_radius = (total_pass1_pages / (workers * 2)).max(6);
    let mut starts: Vec<usize> = Vec::with_capacity(workers - 1);
    let mut min_elig_pos = 0usize;
    for w in 1..workers {
        if min_elig_pos >= eligible.len() {
            break;
        }
        let target_page = (w * total_pass1_pages) / workers;
        let rem_needed = workers - 1 - w;
        let max_elig_pos = eligible.len().saturating_sub(1 + rem_needed);
        if min_elig_pos > max_elig_pos {
            break;
        }
        let mut best_anchor: Option<(usize, usize)> = None;
        let mut best_pos = min_elig_pos;
        let mut best_dist = cps[eligible[min_elig_pos]].after_page.abs_diff(target_page);
        for pos in min_elig_pos..=max_elig_pos {
            let d = cps[eligible[pos]].after_page.abs_diff(target_page);
            if d < best_dist {
                best_dist = d;
                best_pos = pos;
            }
            if anchor_flags[pos]
                && d <= anchor_radius
                && best_anchor.map_or(true, |(_, ad)| d < ad)
            {
                best_anchor = Some((pos, d));
            }
        }
        let chosen = best_anchor.map_or(best_pos, |(apos, _)| apos);
        starts.push(eligible[chosen]);
        min_elig_pos = chosen + 1;
    }
    starts
}

#[cfg(not(target_arch = "wasm32"))]
fn merge_shard_label_pages(
    cur: &mut HashMap<String, i32>,
    base_opt: Option<&HashMap<String, i32>>,
    shard_map: &HashMap<String, i32>,
    page_delta: i32,
) {
    match base_opt {
        None => {
            for (k, &v) in shard_map {
                cur.insert(k.clone(), (v + page_delta).max(1));
            }
        }
        Some(base) => {
            for (k, &v) in shard_map {
                if base.get(k) != Some(&v) {
                    cur.insert(k.clone(), (v + page_delta).max(1));
                }
            }
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn merge_map_changes<K: Eq + std::hash::Hash + Clone, V: PartialEq + Clone>(
    cur: &mut HashMap<K, V>,
    base: &HashMap<K, V>,
    shard_map: &HashMap<K, V>,
) {
    for (k, v) in shard_map {
        if base.get(k) != Some(v) {
            cur.insert(k.clone(), v.clone());
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn macros_prefix_matches(
    cur: &MacroArena,
    expected_defs: &[Arc<MacroDef>],
    expected_len: usize,
) -> bool {
    if cur.len() != expected_len || expected_len > expected_defs.len() {
        return false;
    }
    cur.defs_slice()
        .iter()
        .zip(&expected_defs[..expected_len])
        .all(|(a, b)| Arc::ptr_eq(a, b) || **a == **b)
}

#[cfg(not(target_arch = "wasm32"))]
fn extend_macros_from_shard(cur: &mut MacroArena, shard_macros: &MacroArena, start_len: usize) {
    let defs = shard_macros.defs_slice();
    if start_len < defs.len() {
        for def in &defs[start_len..] {
            cur.push_shared(Arc::clone(def));
        }
    }
}

impl IncrementalEngine {
    #[cfg(not(target_arch = "wasm32"))]
    #[allow(clippy::too_many_arguments)]
    pub(in crate::engine) fn try_compile_cold_second_pass_parallel(
        &mut self,
        source: &[u8],
        vfs: &dyn VirtualFileSystem,
        outer_clock: &PerfClock,
        base_macros: &MacroArena,
        base_fonts: &FontSystem,
        total_pass1_pages: usize,
        pass1_cps: &[Checkpoint<EngineCarryover>],
        pass1_meta: &[Pass1CpMeta],
        label_history: &[(String, String)],
        kind_history: &[(String, String)],
        ended_in_document: bool,
    ) -> Option<IncrementalUpdate> {
        if self.limits.max_steps.is_some() || source_uses_unsharded_primitives(source) {
            return None;
        }
        let shard_starts = select_shard_starts(
            source,
            total_pass1_pages,
            pass1_cps,
            pass1_meta,
            ended_in_document,
        );
        if shard_starts.is_empty() {
            return None;
        }

        let pass1_defs: Vec<Arc<MacroDef>> = self.macros.defs_slice().to_vec();
        let src_arc: Arc<[u8]> = Arc::from(source);
        self.current_source = Arc::clone(&src_arc);

        let mut pass2_limits = self.limits;
        if let Some(ms) = pass2_limits.max_millis {
            pass2_limits.max_millis = Some(ms.saturating_sub(outer_clock.elapsed_us() / 1000));
        }

        let first_body_off = pass1_cps[shard_starts[0]].safe_resume_byte_offset as usize;
        let source_mutates_hyphenation = bytes_mutate_hyphenation(source)
            || self.input_deps.iter().any(|(name, _)| {
                vfs.read_file(name)
                    .is_some_and(|b| bytes_mutate_hyphenation(&b))
            });

        let pageref_deps = {
            let any_raw = find_subslice(source, b"pageref")
                || self.input_deps.iter().any(|(name, _)| {
                    vfs.read_file(name)
                        .is_some_and(|b| find_subslice(&b, b"pageref"))
                });
            if !any_raw {
                PagerefDeps::None
            } else {
                let mut keys = Vec::new();
                let mut ok = scan_pageref_bytes(source, &mut keys);
                if ok {
                    for (name, _) in &self.input_deps {
                        if let Some(b) = vfs.read_file(name) {
                            if !scan_pageref_bytes(&b, &mut keys) {
                                ok = false;
                                break;
                            }
                        }
                    }
                }
                if ok {
                    if keys.is_empty() {
                        PagerefDeps::None
                    } else {
                        PagerefDeps::Keys(keys)
                    }
                } else {
                    PagerefDeps::Any
                }
            }
        };
        let has_pageref = !matches!(pageref_deps, PagerefDeps::None);
        let reads_page_counter = bytes_read_page_counter(
            &source[first_body_off.min(source.len())..],
        ) || self.input_deps.iter().any(|(name, _)| {
            let lower = name.to_ascii_lowercase();
            if lower.ends_with(".bbl") {
                return false;
            }
            vfs.read_file(name).is_some_and(|b| {
                if lower.ends_with(".sty") || lower.ends_with(".cls") {
                    sty_reads_page_counter(&b)
                } else {
                    bytes_read_page_counter(&b)
                }
            })
        });
        let allow_page_relocation = !has_pageref && !reads_page_counter;

        let base_interner_len = self.interner.len();
        let num_shards = shard_starts.len() + 1;

        let s0_base_fonts: &FontSystem =
            if fonts_equal(&self.fonts, &pass1_meta[shard_starts[0]].fonts) {
                &self.fonts
            } else {
                base_fonts
            };

        let ctx = SharedPass2Ctx {
            src_arc: Arc::clone(&src_arc),
            vfs,
            base_eqtb: self.base_eqtb.as_ref(),
            base_interner: &self.interner,
            base_macros,
            base_fonts: s0_base_fonts,
            pass1_defs: &pass1_defs,
            hyphenation: &self.hyphenation,
            source_mutates_hyphenation,
            has_pageref,
            box_memo: &self.box_memo,
            jobname: &self.jobname,
            main_file_name: &self.main_file_name,
            job_date: self.job_date,
            max_print_line: self.max_print_line,
            pass2_limits,
            labels: &self.labels,
            label_kinds: &self.label_kinds,
            label_pages: &self.label_pages,
            citations: &self.citations,
            citation_labels: &self.citation_labels,
            toc_entries: &self.toc_entries,
            has_table_of_contents: self.has_table_of_contents,
            has_chapters: self.has_chapters,
            label_history,
            kind_history,
            pass1_cps,
            pass1_meta,
        };

        let stack_bytes = pass2_limits.native_stack_bytes.clamp(2 << 20, 4 << 20);
        let ctx_ref = &ctx;
        let starts_ref = &shard_starts;

        let shard_outputs: Vec<ShardOutput> = std::thread::scope(|sc| {
            let budget = ferritex_core::reserve_worker_threads(num_shards - 1);
            let max_bg = budget.count();
            let mut spawned_bg = 0usize;
            let mut handles = Vec::with_capacity(num_shards - 1);
            let mut fallbacks = Vec::new();
            for w in 1..num_shards {
                let start_cp = Some(starts_ref[w - 1]);
                let stop_off = starts_ref
                    .get(w)
                    .map(|&next_idx| pass1_cps[next_idx].safe_resume_byte_offset);
                if spawned_bg >= max_bg {
                    handles.push(None);
                    fallbacks.push((w, start_cp, stop_off));
                    continue;
                }
                let builder = std::thread::Builder::new()
                    .name(format!("ftx-p2-{w}"))
                    .stack_size(stack_bytes);
                match builder.spawn_scoped(sc, move || {
                    run_shard_worker(w, start_cp, stop_off, ctx_ref, outer_clock)
                }) {
                    Ok(h) => {
                        spawned_bg += 1;
                        handles.push(Some(h));
                    }
                    Err(_) => {
                        handles.push(None);
                        fallbacks.push((w, start_cp, stop_off));
                    }
                }
            }

            let s0_stop = Some(pass1_cps[starts_ref[0]].safe_resume_byte_offset);
            let s0 = run_shard_worker(0, None, s0_stop, ctx_ref, outer_clock);
            let mut fb_iter = fallbacks
                .into_iter()
                .map(|(w, start_cp, stop_off)| {
                    run_shard_worker(w, start_cp, stop_off, ctx_ref, outer_clock)
                })
                .collect::<Vec<_>>()
                .into_iter();

            let mut all = Vec::with_capacity(num_shards);
            all.push(s0);
            for h_opt in handles {
                match h_opt {
                    Some(h) => all.push(h.join().expect("parallel pass-2 worker panicked")),
                    None => all.push(fb_iter.next().expect("fallback pass-2 shard")),
                }
            }
            all
        });

        if shard_outputs.iter().any(|s| s.stopped_early) {
            return None;
        }

        for s in &shard_outputs {
            for (k, v) in &s.new_box_memo {
                self.box_memo.entry(*k).or_insert_with(|| v.clone());
            }
        }

        let pass1_label_pages = self.label_pages.clone();
        let pass1_citations = self.citations.clone();
        let pass1_citation_labels = self.citation_labels.clone();

        let mut iter = shard_outputs.into_iter();
        let s0 = iter.next().unwrap();

        let mut final_pages: Vec<ShippedPage> = Vec::with_capacity(total_pass1_pages + 16);
        final_pages.extend(s0.pages);

        let mut final_timeline = CheckpointTimeline::new();
        if let Some(zcp) = s0.zero_cp {
            final_timeline.push(zcp);
        }
        for pcp in s0.page_cps {
            final_timeline.push(pcp.cp);
        }

        let mut cur_interner = s0.interner;
        let mut cur_macros = s0.macros;
        let mut cur_fonts = s0.fonts;
        let mut cur_end_cp = s0.end_cp;
        let mut cur_side = s0.end_side;
        let mut cur_memo_hits = s0.memo_hits;
        let mut first_page_us = s0.first_page_us;

        let mut cur_transcript = Transcript::new();
        cur_transcript.set_max_print_line(self.max_print_line);
        append_transcript_raw(&mut cur_transcript, &s0.term, &s0.log);

        let mut cur_diagnostics: Vec<VmDiagnostic> = Vec::new();
        let mut cur_approx_count = 0usize;
        let mut cur_non_approx_diags = 0usize;
        append_diagnostics_capped(
            &mut cur_diagnostics,
            &mut cur_approx_count,
            &mut cur_non_approx_diags,
            &s0.diagnostics,
            s0.end_approx_count.saturating_sub(s0.start_approx_count),
        );

        let mut cur_labels = s0.labels;
        let mut cur_label_kinds = s0.label_kinds;
        let mut cur_label_pages = pass1_label_pages.clone();
        let mut cur_citations = pass1_citations.clone();
        let mut cur_citation_labels = pass1_citation_labels.clone();
        merge_shard_label_pages(
            &mut cur_label_pages,
            Some(&pass1_label_pages),
            &s0.label_pages,
            0,
        );
        merge_map_changes(&mut cur_citations, &pass1_citations, &s0.citations);
        merge_map_changes(
            &mut cur_citation_labels,
            &pass1_citation_labels,
            &s0.citation_labels,
        );

        for (idx_minus_1, mut shard) in iter.enumerate() {
            let w = idx_minus_1 + 1;
            let boundary_cp_idx = shard_starts[idx_minus_1];
            let expected_cp = &pass1_cps[boundary_cp_idx];
            let expected_meta = &pass1_meta[boundary_cp_idx];
            let next_stop_off = shard_starts
                .get(w)
                .map(|&ni| pass1_cps[ni].safe_resume_byte_offset);

            let refs_compatible = cur_labels == shard.start_labels
                && cur_label_kinds == shard.start_label_kinds
                && cur_citations == pass1_citations
                && cur_citation_labels == pass1_citation_labels
                && pageref_pages_compatible(&pageref_deps, &cur_label_pages, &pass1_label_pages);

            let interner_compatible = cur_interner.len() == base_interner_len
                || shard.interner.len() == base_interner_len;
            let macros_compatible =
                macros_prefix_matches(&cur_macros, &pass1_defs, expected_meta.macros_len);
            let fonts_compatible = fonts_equal(&cur_fonts, &expected_meta.fonts);
            let side_compatible = cur_side == VmSideState::from_meta(expected_meta);
            let transcript_aligned = cur_transcript.term_offset() == expected_meta.term_offset
                && cur_transcript.file_offset() == expected_meta.file_offset
                && (cur_approx_count <= 1024 || cur_approx_count == expected_meta.approx_count);

            let matched_delta = cur_end_cp.as_ref().and_then(|ecp| {
                let delta =
                    match_checkpoint_with_page_delta(ecp, expected_cp, allow_page_relocation)?;
                if delta != 0 {
                    let end_eqtb = shard
                        .end_cp
                        .as_ref()
                        .or_else(|| shard.page_cps.last().map(|p| &p.cp))
                        .map_or(&expected_cp.eqtb, |c| &c.eqtb);
                    if !can_relocate_pages(&shard.pages, delta, &expected_cp.eqtb, end_eqtb) {
                        return None;
                    }
                }
                Some(delta)
            });

            if let Some(page_delta) = matched_delta.filter(|_| {
                refs_compatible
                    && interner_compatible
                    && macros_compatible
                    && fonts_compatible
                    && side_compatible
                    && transcript_aligned
            }) {
                // O(1) Fast Path (with exact page_delta relocation when page count shifted)!
                if page_delta != 0 {
                    let hoffset = expected_cp.eqtb.dimen(DimenReg::HOFFSET);
                    let col_w = expected_cp.eqtb.dimen(DimenReg::HSIZE);
                    let full_tw = expected_cp.eqtb.dimen(DimenReg::FULL_TEXTWIDTH).max(col_w);
                    let cls_raw = expected_cp.eqtb.count(LAYOUT_CLASS_REG);
                    let no_footer = (cls_raw & 0xFF) == 3 && (cls_raw & 512) != 0;
                    for page in &mut shard.pages {
                        relocate_page_in_place(
                            page,
                            page_delta,
                            hoffset,
                            full_tw,
                            no_footer,
                            &shard.fonts,
                        );
                    }
                    for pcp in &mut shard.page_cps {
                        relocate_checkpoint_in_place(&mut pcp.cp, page_delta);
                    }
                    if let Some(ref mut ecp) = shard.end_cp {
                        relocate_checkpoint_in_place(ecp, page_delta);
                    }
                }
                if first_page_us == 0 && !shard.pages.is_empty() {
                    first_page_us = outer_clock.elapsed_us();
                }
                final_pages.extend(shard.pages);
                for pcp in shard.page_cps {
                    final_timeline.push(pcp.cp);
                }
                if cur_interner.len() == base_interner_len
                    && shard.interner.len() > base_interner_len
                {
                    cur_interner = shard.interner;
                }
                extend_macros_from_shard(&mut cur_macros, &shard.macros, expected_meta.macros_len);
                cur_fonts = shard.fonts;
                cur_end_cp = shard.end_cp;
                cur_side = shard.end_side;
                cur_memo_hits += shard.memo_hits;
                append_transcript_raw(&mut cur_transcript, &shard.term, &shard.log);
                append_diagnostics_capped(
                    &mut cur_diagnostics,
                    &mut cur_approx_count,
                    &mut cur_non_approx_diags,
                    &shard.diagnostics,
                    shard.end_approx_count.saturating_sub(shard.start_approx_count),
                );
                merge_map_changes(&mut cur_labels, &shard.start_labels, &shard.labels);
                merge_map_changes(
                    &mut cur_label_kinds,
                    &shard.start_label_kinds,
                    &shard.label_kinds,
                );
                merge_shard_label_pages(
                    &mut cur_label_pages,
                    if has_pageref {
                        Some(&pass1_label_pages)
                    } else {
                        None
                    },
                    &shard.label_pages,
                    page_delta as i32,
                );
                merge_map_changes(&mut cur_citations, &pass1_citations, &shard.citations);
                merge_map_changes(
                    &mut cur_citation_labels,
                    &pass1_citation_labels,
                    &shard.citation_labels,
                );
                continue;
            }

            // Exact Early-Cutoff Repair Path: resume from `cur_end_cp` and converge against
            // `shard.page_cps` (with optional `page_delta` tail relocation!).
            let Some(resume_cp) = cur_end_cp.take() else {
                break;
            };

            let can_splice_into_shard = (cur_interner.len() == base_interner_len
                || shard.interner.len() == base_interner_len)
                && cur_citations == pass1_citations
                && cur_citation_labels == pass1_citation_labels
                && pageref_pages_compatible(&pageref_deps, &cur_label_pages, &pass1_label_pages);

            let mut dummy_hyph = if source_mutates_hyphenation {
                self.hyphenation.clone()
            } else {
                HyphenationDict::new()
            };
            let mut vm = TexVm::new(
                resume_cp.eqtb.clone(),
                &mut cur_interner,
                &mut cur_macros,
                &mut cur_fonts,
                &mut dummy_hyph,
                vfs,
            );
            start_job(
                &mut vm,
                &self.jobname,
                &self.main_file_name,
                self.job_date,
                self.max_print_line,
                false,
            );
            let mut in_doc_repair = cur_side.in_document;
            cur_side.apply_to_vm(&mut vm);
            vm.labels = cur_labels.clone();
            vm.label_kinds = cur_label_kinds.clone();
            vm.label_pages = cur_label_pages.clone();
            vm.citations = cur_citations.clone();
            vm.citation_labels = cur_citation_labels.clone();
            vm.toc_entries = self.toc_entries.clone();
            vm.has_table_of_contents = self.has_table_of_contents;
            if resume_cp.carryover.base_font_pt_sp > 0 {
                vm.base_font_pt = (resume_cp.carryover.base_font_pt_sp as f64) / 65536.0;
            }
            vm.title_text = resume_cp.carryover.title.clone();
            vm.author_text = resume_cp.carryover.author.clone();
            vm.date_text = resume_cp.carryover.date.clone();
            vm.last_ref_value = resume_cp.carryover.last_ref_value.clone();
            let repair_start_approx = cur_approx_count;
            vm.approximation_count = repair_start_approx;
            vm.transcript = cur_transcript.clone();
            mount_source_with_scanner_state(
                &mut vm,
                Arc::clone(&src_arc),
                resume_cp.safe_resume_byte_offset,
                resume_cp.line,
                resume_cp.carryover.scanner_state,
            );
            let mut rem_limits = pass2_limits;
            if let Some(ms) = self.limits.max_millis {
                rem_limits.max_millis = Some(ms.saturating_sub(outer_clock.elapsed_us() / 1000));
            }
            vm.set_limits(rem_limits);

            let mut stomach = StomachBuilder::from_carryover(
                resume_cp.after_page,
                resume_cp.carryover.page.clone(),
            );

            let mut spliced_at_pcp: Option<(usize, isize)> = None;
            let mut repair_end_cp: Option<Checkpoint<EngineCarryover>> = None;

            while let Some(cmd) = vm.next_layout_command() {
                let is_end = matches!(cmd, StomachCommand::EndDocument);
                let is_begin_doc = matches!(cmd, StomachCommand::BeginDocument { .. });
                if is_begin_doc {
                    in_doc_repair = true;
                    vm.sync_begin_document_spacing();
                    activate_class_fonts(&mut vm.eqtb, vm.fonts, vfs);
                }
                let hyph_ref: &HyphenationDict = if source_mutates_hyphenation {
                    vm.hyphenation
                } else {
                    &self.hyphenation
                };
                stomach.process_command(cmd, &mut vm.eqtb, vm.fonts, hyph_ref, &mut self.box_memo);
                stomach.check_memory(&mut vm);
                if first_page_us == 0 && !stomach.shipped_pages.is_empty() {
                    first_page_us = outer_clock.elapsed_us();
                }

                if stomach.shipped_since_last_check > 0
                    && stomach.at_safe_point()
                    && vm.in_outer_vertical_mode()
                {
                    if let Some((off, line, sc_state)) = top_level_cursor(&vm) {
                        stomach.shipped_since_last_check = 0;
                        let after_page = stomach.total_shipped_count();
                        let co = snapshot_carryover(&stomach, &vm, sc_state);
                        let rep_cp = Checkpoint::capture(after_page, off, line, &vm.eqtb, co);
                        final_timeline.push(rep_cp.clone());

                        if can_splice_into_shard
                            && vm.citations == pass1_citations
                            && vm.citation_labels == pass1_citation_labels
                            && pageref_pages_compatible(
                                &pageref_deps,
                                &vm.label_pages,
                                &pass1_label_pages,
                            )
                        {
                            let rep_side = VmSideState::from_vm(&vm, in_doc_repair);
                            let end_eqtb_ref = shard
                                .end_cp
                                .as_ref()
                                .or_else(|| shard.page_cps.last().map(|p| &p.cp))
                                .map_or(&expected_cp.eqtb, |c| &c.eqtb);
                            if let Some((hit_idx, delta)) =
                                shard.page_cps.iter().enumerate().find_map(|(i, pcp)| {
                                    let d = match_checkpoint_with_page_delta(
                                        &rep_cp,
                                        &pcp.cp,
                                        allow_page_relocation,
                                    )?;
                                    if pcp.term_offset != vm.transcript.term_offset()
                                        || pcp.file_offset != vm.transcript.file_offset()
                                        || (vm.approximation_count > 1024
                                            && vm.approximation_count != pcp.approx_count)
                                        || vm.labels != *pcp.labels
                                        || vm.label_kinds != *pcp.label_kinds
                                        || pcp.side != rep_side
                                        || !fonts_equal(vm.fonts, &pcp.fonts)
                                        || !macros_prefix_matches(
                                            vm.macros,
                                            shard.macros.defs_slice(),
                                            pcp.macros_len,
                                        )
                                    {
                                        return None;
                                    }
                                    if d != 0
                                        && !can_relocate_pages(
                                            &shard.pages[pcp.local_pages_len..],
                                            d,
                                            &pcp.cp.eqtb,
                                            end_eqtb_ref,
                                        )
                                    {
                                        return None;
                                    }
                                    Some((i, d))
                                })
                            {
                                spliced_at_pcp = Some((hit_idx, delta));
                                break;
                            }
                        }

                        if let Some(target_off) = next_stop_off {
                            if off >= target_off {
                                repair_end_cp = Some(rep_cp);
                                break;
                            }
                        }
                    }
                } else if let Some(target_off) = next_stop_off {
                    if stomach.at_safe_point() && vm.in_outer_vertical_mode() {
                        if let Some((off, line, sc_state)) = top_level_cursor(&vm) {
                            if off >= target_off {
                                let after_page = stomach.total_shipped_count();
                                let co = snapshot_carryover(&stomach, &vm, sc_state);
                                repair_end_cp =
                                    Some(Checkpoint::capture(after_page, off, line, &vm.eqtb, co));
                                break;
                            }
                        }
                    }
                }

                if is_end {
                    break;
                }
            }

            if vm.run_stop().is_some() {
                return None;
            }

            if spliced_at_pcp.is_none() && next_stop_off.is_none() {
                let hyph_ref: &HyphenationDict = if source_mutates_hyphenation {
                    vm.hyphenation
                } else {
                    &self.hyphenation
                };
                stomach.finish_document(&mut vm.eqtb, vm.fonts, hyph_ref);
                if first_page_us == 0 && !stomach.shipped_pages.is_empty() {
                    first_page_us = outer_clock.elapsed_us();
                }
            }

            let repair_end_side = VmSideState::from_vm(&vm, in_doc_repair);
            let repair_diags = vm.diagnostics;
            let repair_end_approx = vm.approximation_count;
            cur_transcript = vm.transcript;
            cur_labels = vm.labels;
            cur_label_kinds = vm.label_kinds;
            cur_label_pages = vm.label_pages;
            cur_citations = vm.citations;
            cur_citation_labels = vm.citation_labels;

            final_pages.extend(stomach.shipped_pages);
            cur_memo_hits += stomach.memo_hits;
            append_diagnostics_capped(
                &mut cur_diagnostics,
                &mut cur_approx_count,
                &mut cur_non_approx_diags,
                &repair_diags,
                repair_end_approx.saturating_sub(repair_start_approx),
            );

            if let Some((hit_idx, page_delta)) = spliced_at_pcp {
                let pcp_macros_len = shard.page_cps[hit_idx].macros_len;
                let pcp_local_pages = shard.page_cps[hit_idx].local_pages_len;
                let pcp_diag_len = shard.page_cps[hit_idx].diag_len;
                let pcp_approx = shard.page_cps[hit_idx].approx_count;
                let pcp_term_len = shard.page_cps[hit_idx].term_len;
                let pcp_log_len = shard.page_cps[hit_idx].log_len;
                let pcp_labels = Arc::clone(&shard.page_cps[hit_idx].labels);
                let pcp_kinds = Arc::clone(&shard.page_cps[hit_idx].label_kinds);
                let pcp_label_pages = Arc::clone(&shard.page_cps[hit_idx].label_pages);

                if page_delta != 0 {
                    let ref_eqtb = &shard.page_cps[hit_idx].cp.eqtb;
                    let hoffset = ref_eqtb.dimen(DimenReg::HOFFSET);
                    let col_w = ref_eqtb.dimen(DimenReg::HSIZE);
                    let full_tw = ref_eqtb.dimen(DimenReg::FULL_TEXTWIDTH).max(col_w);
                    let cls_raw = ref_eqtb.count(LAYOUT_CLASS_REG);
                    let no_footer = (cls_raw & 0xFF) == 3 && (cls_raw & 512) != 0;
                    for page in &mut shard.pages[pcp_local_pages..] {
                        relocate_page_in_place(
                            page,
                            page_delta,
                            hoffset,
                            full_tw,
                            no_footer,
                            &shard.fonts,
                        );
                    }
                    for tail_pcp in &mut shard.page_cps[hit_idx + 1..] {
                        relocate_checkpoint_in_place(&mut tail_pcp.cp, page_delta);
                    }
                    if let Some(ref mut ecp) = shard.end_cp {
                        relocate_checkpoint_in_place(ecp, page_delta);
                    }
                }

                final_pages.extend_from_slice(&shard.pages[pcp_local_pages..]);
                for tail_pcp in &shard.page_cps[hit_idx + 1..] {
                    final_timeline.push(tail_pcp.cp.clone());
                }
                if cur_interner.len() == base_interner_len
                    && shard.interner.len() > base_interner_len
                {
                    cur_interner = shard.interner;
                }
                extend_macros_from_shard(&mut cur_macros, &shard.macros, pcp_macros_len);
                cur_fonts = shard.fonts;
                cur_end_cp = shard.end_cp;
                cur_side = shard.end_side;
                append_transcript_raw(
                    &mut cur_transcript,
                    &shard.term[pcp_term_len..],
                    &shard.log[pcp_log_len..],
                );
                append_diagnostics_capped(
                    &mut cur_diagnostics,
                    &mut cur_approx_count,
                    &mut cur_non_approx_diags,
                    &shard.diagnostics[pcp_diag_len..],
                    shard.end_approx_count.saturating_sub(pcp_approx),
                );
                merge_map_changes(&mut cur_labels, &pcp_labels, &shard.labels);
                merge_map_changes(&mut cur_label_kinds, &pcp_kinds, &shard.label_kinds);
                merge_shard_label_pages(
                    &mut cur_label_pages,
                    Some(&pcp_label_pages),
                    &shard.label_pages,
                    page_delta as i32,
                );
                merge_map_changes(&mut cur_citations, &pass1_citations, &shard.citations);
                merge_map_changes(
                    &mut cur_citation_labels,
                    &pass1_citation_labels,
                    &shard.citation_labels,
                );
            } else {
                cur_end_cp = repair_end_cp;
                cur_side = repair_end_side;
            }
        }

        if self.has_table_of_contents {
            let mut resolved_p2_toc = self.toc_entries.clone();
            crate::engine::incremental::resolve_toc_pages_from_shipped(
                &mut resolved_p2_toc,
                &final_pages,
            );
            if resolved_p2_toc != self.toc_entries {
                self.toc_entries = resolved_p2_toc;
                return None;
            }
        }

        self.interner = cur_interner;
        self.macros = cur_macros;
        self.fonts = cur_fonts;
        self.labels = cur_labels;
        self.label_kinds = cur_label_kinds;
        self.label_pages = cur_label_pages;
        self.citations = cur_citations;
        self.citation_labels = cur_citation_labels;
        self.theorem_defs = cur_side.theorem_defs;
        self.color_palette = cur_side.color_palette;
        self.graphics_paths = cur_side.graphics_paths;
        self.hyperref_cfg = cur_side.hyperref_cfg;
        self.algo_cfg = cur_side.algo_cfg;
        self.has_chapters = cur_side.has_chapters;
        self.timeline = final_timeline;
        self.pages = final_pages;

        let total_pages = self.pages.len();
        let shared_cow = if self.timeline.checkpoints().len() >= 2 {
            self.timeline.checkpoints()[0]
                .eqtb
                .shared_cow_blocks(&self.timeline.checkpoints()[1].eqtb)
        } else {
            (0, 0)
        };

        Some(IncrementalUpdate {
            dirty_page_indices: (0..total_pages).collect(),
            stats: CompileStats {
                was_incremental: false,
                resumed_from_page: 0,
                pages_recompiled: total_pages,
                pages_reused_via_cutoff: 0,
                total_pages,
                cutoff_triggered: false,
                shared_cow_blocks: shared_cow,
                memoized_boxes_reused: cur_memo_hits,
                timings: CompileTimingsUs {
                    diff_and_lookup_us: 0,
                    checkpoint_restore_us: 0,
                    first_page_ready_us: first_page_us.max(1),
                    total_compile_us: outer_clock.elapsed_us(),
                },
            },
            diagnostics: cur_diagnostics,
            approximation_count: cur_approx_count,
            transcript: cur_transcript,
        })
    }
}
