use std::collections::HashMap;
use std::sync::Arc;

use ferritex_core::{
    det_hash128, det_hash64, latex_size_pt, BoxMaterial, BoxRegData, Checkpoint,
    CheckpointTimeline, CodeTable, CountReg, DimenReg, Eqtb, FontKey, FontStyle, LatexSize,
    FormatSnapshot, GlueOrder, GlueSpec, HyphenationDict, LinkTarget, MacroArena, OutlineEntry,
    Scaled, SkipReg, SourceSpan, SymbolInterner, VectorOp,
};
use ferritex_fonts::FontSystem;
use ferritex_vfs::VirtualFileSystem;
use ferritex_vm::{
    BoxContext, BoxKind, BoxSpec, ColAlign, ColorPalette, HyperrefConfig, JobDate, ResourceLimits,
    ScannerState, StomachCommand, TableCell, TableCellSegment, TableRow, TexVm, TheoremEnvSpec,
    TikzAnchor, Transcript, VmDiagnostic,
};

use crate::boxes::{
    BrokenLine, DeferredFloat, FloatPlacement, HItem, LayoutBox, LayoutElement, PageCarryover,
    ShippedPage, VItem,
};
use crate::ligkern;
use crate::linebreak::{break_paragraph_with_eqtb, ParagraphParams};
use crate::math_layout::{
    blit_box, inline_math_items, layout_display, layout_formula, DisplayContext, DisplayPiece,
    DisplaySpacing,
};

#[cfg(not(target_arch = "wasm32"))]
struct PerfClock(std::time::Instant);
#[cfg(target_arch = "wasm32")]
struct PerfClock;

impl PerfClock {
    #[inline]
    fn start() -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        {
            Self(std::time::Instant::now())
        }
        #[cfg(target_arch = "wasm32")]
        {
            Self
        }
    }

    #[inline]
    fn elapsed_us(&self) -> u64 {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.0.elapsed().as_micros() as u64
        }
        #[cfg(target_arch = "wasm32")]
        {
            0
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct EngineCarryover {
    pub page: PageCarryover,
    pub scanner_state: ScannerState,
    pub base_font_pt_sp: i32,
    pub title: String,
    pub author: String,
    pub date: String,
    pub last_ref_value: String,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct CompileTimingsUs {
    pub diff_and_lookup_us: u64,
    pub checkpoint_restore_us: u64,
    pub first_page_ready_us: u64,
    pub total_compile_us: u64,
}

#[derive(Clone, Debug, Default)]
pub struct CompileStats {
    pub was_incremental: bool,
    pub resumed_from_page: usize,
    pub pages_recompiled: usize,
    pub pages_reused_via_cutoff: usize,
    pub total_pages: usize,
    pub cutoff_triggered: bool,
    pub shared_cow_blocks: (usize, usize),
    pub memoized_boxes_reused: usize,
    pub timings: CompileTimingsUs,
}

#[derive(Clone, Debug)]
pub struct IncrementalUpdate {
    pub dirty_page_indices: Vec<usize>,
    pub stats: CompileStats,
    pub diagnostics: Vec<VmDiagnostic>,
    /// Terminal and log output of the (re)typeset part of the document.
    pub transcript: Transcript,
}

/// Pure-Rust Copy-on-Write Incremental TeX/LaTeX Compilation Engine.
/// Supports both built-in LaTeX authoring and pre-dumped `--ini` formats (`plain.rtexfmt`).
pub struct IncrementalEngine {
    pub interner: SymbolInterner,
    pub macros: MacroArena,
    pub fonts: FontSystem,
    pub hyphenation: HyphenationDict,
    base_eqtb: Option<Eqtb>,
    pub timeline: CheckpointTimeline<EngineCarryover>,
    pub pages: Vec<ShippedPage>,
    current_source: Arc<[u8]>,
    labels: HashMap<String, String>,
    label_kinds: HashMap<String, String>,
    label_pages: HashMap<String, i32>,
    citations: HashMap<String, usize>,
    citation_labels: HashMap<String, String>,
    theorem_defs: HashMap<String, TheoremEnvSpec>,
    color_palette: ColorPalette,
    graphics_paths: Vec<String>,
    hyperref_cfg: HyperrefConfig,
    pub box_memo: HashMap<u128, LayoutBox>,
    /// `\jobname` (TeX's default for a document without a file is `texput`).
    pub jobname: String,
    /// Main source file name, used in diagnostics.
    pub main_file_name: String,
    /// Date and time TeX reports through `\year`, `\month`, `\day`, `\time` and `\today`.
    pub job_date: JobDate,
    /// Terminal/log line length (TeX Live's `max_print_line`, 79 by default).
    pub max_print_line: usize,
    /// Files read through `\input`, `\include` or `\bibliography`, with a hash of their
    /// contents, so an incremental compile notices when one of them changes.
    input_deps: Vec<(String, u64)>,
    /// Names of the files read besides the main file; entry `i` is `FileId(i + 1)` in the
    /// pages' source spans. Kept across incremental runs so ids stay stable.
    file_table: Vec<String>,
    /// TeX's capacity limits and the run's step/time budget (TeX Live's defaults, no budget).
    pub limits: ResourceLimits,
}

/// Apply the job's name and date to a fresh VM (TeX's `fix_date_and_time` at job start).
fn start_job(
    vm: &mut TexVm,
    jobname: &str,
    main_file: &str,
    date: JobDate,
    max_print_line: usize,
    fresh_job: bool,
) {
    vm.transcript.set_max_print_line(max_print_line);
    vm.jobname = jobname.to_string();
    vm.main_file_name = main_file.to_string();
    vm.job_date = date;
    if fresh_job {
        vm.eqtb.set_count(CountReg::YEAR, date.year, true);
        vm.eqtb.set_count(CountReg::MONTH, date.month, true);
        vm.eqtb.set_count(CountReg::DAY, date.day, true);
        vm.eqtb.set_count(CountReg::TIME, date.minutes, true);
        vm.date_text = date.latex_today();
    }
}

impl IncrementalEngine {
    pub fn new(vfs: &dyn VirtualFileSystem) -> Self {
        let fonts = FontSystem::load_from_vfs(vfs);
        let mut hyphenation = HyphenationDict::new();
        // Pre-load TeX Live `hyphen.tex` Liang patterns if available in VFS so LaTeX documents
        // automatically benefit from Knuth–Liang hyphenation!
        if let Some(hyph_bytes) = vfs.read_file("hyphen.tex") {
            load_hyphen_tex_patterns(&mut hyphenation, &hyph_bytes);
        }

        Self {
            interner: SymbolInterner::new(),
            macros: MacroArena::new(),
            fonts,
            hyphenation,
            base_eqtb: None,
            timeline: CheckpointTimeline::new(),
            pages: Vec::new(),
            current_source: Arc::from(&b""[..]),
            labels: HashMap::new(),
            label_kinds: HashMap::new(),
            label_pages: HashMap::new(),
            citations: HashMap::new(),
            citation_labels: HashMap::new(),
            theorem_defs: HashMap::new(),
            color_palette: ColorPalette::new(),
            graphics_paths: Vec::new(),
            hyperref_cfg: HyperrefConfig::default(),
            box_memo: HashMap::new(),
            jobname: String::from("texput"),
            main_file_name: String::from("texput.tex"),
            job_date: JobDate::now(),
            max_print_line: ferritex_vm::MAX_PRINT_LINE,
            input_deps: Vec::new(),
            file_table: Vec::new(),
            limits: ResourceLimits::default(),
        }
    }

    /// Construct an `IncrementalEngine` pre-loaded with a binary `.rtexfmt` format snapshot
    /// (such as `plain.rtexfmt` or `pdflatex.rtexfmt`).
    pub fn from_format(mut snapshot: FormatSnapshot, vfs: &dyn VirtualFileSystem) -> Self {
        TexVm::upgrade_format_snapshot(&mut snapshot);
        let mut fonts = FontSystem::load_from_vfs(vfs);
        fonts.restore_slots(snapshot.font_slots, vfs);
        Self {
            interner: snapshot.interner,
            macros: snapshot.macros,
            fonts,
            hyphenation: snapshot.hyphenation,
            base_eqtb: Some(snapshot.eqtb),
            timeline: CheckpointTimeline::new(),
            pages: Vec::new(),
            current_source: Arc::from(&b""[..]),
            labels: HashMap::new(),
            label_kinds: HashMap::new(),
            label_pages: HashMap::new(),
            citations: HashMap::new(),
            citation_labels: HashMap::new(),
            theorem_defs: HashMap::new(),
            color_palette: ColorPalette::new(),
            graphics_paths: Vec::new(),
            hyperref_cfg: HyperrefConfig::default(),
            box_memo: HashMap::new(),
            jobname: String::from("texput"),
            main_file_name: String::from("texput.tex"),
            job_date: JobDate::now(),
            max_print_line: ferritex_vm::MAX_PRINT_LINE,
            input_deps: Vec::new(),
            file_table: Vec::new(),
            limits: ResourceLimits::default(),
        }
    }

    /// Run INITEX (`--ini`) on `format_source` (e.g. `plain.tex`) and return a `FormatSnapshot`.
    pub fn dump_initex_format(
        format_name: &str,
        format_source: &[u8],
        vfs: &dyn VirtualFileSystem,
    ) -> Result<(FormatSnapshot, Vec<VmDiagnostic>), String> {
        Self::dump_initex_format_with_log(format_name, format_source, vfs)
            .map(|(snap, diags, _log)| (snap, diags))
    }

    /// Like [`Self::dump_initex_format`], also returning the transcript (TeX's `.log` text).
    pub fn dump_initex_format_with_log(
        format_name: &str,
        format_source: &[u8],
        vfs: &dyn VirtualFileSystem,
    ) -> Result<(FormatSnapshot, Vec<VmDiagnostic>, String), String> {
        let mut fonts = FontSystem::load_from_vfs(vfs);
        let mut hyphenation = HyphenationDict::new();
        let mut interner = SymbolInterner::new();
        let mut macros = MacroArena::new();
        let mut vm = TexVm::new_initex(
            &mut interner,
            &mut macros,
            &mut fonts,
            &mut hyphenation,
            vfs,
        );
        let snap = vm.build_format_snapshot(format_name, Arc::from(format_source));
        let log = vm.transcript.log().to_string();
        Ok((snap, vm.diagnostics, log))
    }

    pub fn pages(&self) -> &[ShippedPage] {
        &self.pages
    }

    /// Source files of the pages' spans: index 0 is the main file (`FileId::MAIN`), index
    /// `i` is `FileId(i)`.
    pub fn source_files(&self) -> Vec<String> {
        let mut v = Vec::with_capacity(self.file_table.len() + 1);
        v.push(self.main_file_name.clone());
        v.extend(self.file_table.iter().cloned());
        v
    }

    fn record_input_deps(&mut self, names: &[String], vfs: &dyn VirtualFileSystem) {
        for name in names {
            let h = vfs.read_file(name).map_or(0, |b| det_hash64(&b[..]));
            match self.input_deps.iter_mut().find(|(n, _)| n == name) {
                Some(entry) => entry.1 = h,
                None => self.input_deps.push((name.clone(), h)),
            }
        }
    }

    fn input_deps_changed(&self, vfs: &dyn VirtualFileSystem) -> bool {
        self.input_deps
            .iter()
            .any(|(name, h)| vfs.read_file(name).map_or(0, |b| det_hash64(&b[..])) != *h)
    }

    pub fn compile_cold(
        &mut self,
        source: &[u8],
        vfs: &dyn VirtualFileSystem,
    ) -> IncrementalUpdate {
        let total_clock = PerfClock::start();
        let src_arc: Arc<[u8]> = Arc::from(source);
        self.current_source = Arc::clone(&src_arc);
        self.timeline.clear();
        self.pages.clear();

        let eqtb = self
            .base_eqtb
            .as_ref()
            .cloned()
            .unwrap_or_else(Eqtb::new);
        let has_preloaded_format = self.base_eqtb.is_some();

        let job = (
            self.jobname.clone(),
            self.main_file_name.clone(),
            self.job_date,
            self.max_print_line,
        );
        let mut vm = TexVm::new(
            eqtb,
            &mut self.interner,
            &mut self.macros,
            &mut self.fonts,
            &mut self.hyphenation,
            vfs,
        );
        start_job(&mut vm, &job.0, &job.1, job.2, job.3, true);
        vm.set_limits(self.limits);
        vm.labels = self.labels.clone();
        vm.label_kinds = self.label_kinds.clone();
        vm.label_pages = self.label_pages.clone();
        vm.citations = self.citations.clone();
        vm.citation_labels = self.citation_labels.clone();
        vm.mount_main_source(src_arc, 0, 1);

        let mut stomach = StomachBuilder::new(0);
        let mut new_checkpoints: Vec<Checkpoint<EngineCarryover>> = Vec::new();
        if has_preloaded_format {
            // Plain TeX starts typesetting immediately at byte 0 without `\begin{document}`
            let co = snapshot_carryover(&stomach, &vm, ScannerState::NewLine);
            new_checkpoints.push(Checkpoint::capture(0, 0, 1, &vm.eqtb, co));
        }

        let mut first_page_us = 0u64;

        while let Some(cmd) = vm.next_layout_command() {
            let is_end = matches!(cmd, StomachCommand::EndDocument);
            let is_begin_doc = matches!(cmd, StomachCommand::BeginDocument { .. });
            if is_begin_doc {
                configure_preamble_layout(source, &mut vm.eqtb);
                activate_class_fonts(&mut vm.eqtb, vm.fonts, vfs);
            }
            stomach.process_command(
                cmd,
                &mut vm.eqtb,
                vm.fonts,
                vm.hyphenation,
                &mut self.box_memo,
            );
            stomach.check_memory(&mut vm);

            if first_page_us == 0 && !stomach.shipped_pages.is_empty() {
                first_page_us = total_clock.elapsed_us();
            }

            // Material typeset in the preamble (an error in LaTeX) is still on the current
            // list; a checkpoint here would lose it, so keep the one at the start instead.
            if is_begin_doc && stomach.at_safe_point() && vm.in_outer_vertical_mode() {
                if let Some((off, line, sc_state)) = top_level_cursor(&vm) {
                    if new_checkpoints.last().map_or(false, |c| c.after_page == 0) {
                        new_checkpoints.pop();
                    }
                    let co = snapshot_carryover(&stomach, &vm, sc_state);
                    new_checkpoints.push(Checkpoint::capture(0, off, line, &vm.eqtb, co));
                }
            } else if stomach.shipped_since_last_check > 0
                && stomach.at_safe_point()
                && vm.in_outer_vertical_mode() {
                if let Some((off, line, sc_state)) = top_level_cursor(&vm) {
                    stomach.shipped_since_last_check = 0;
                    let after_page = stomach.total_shipped_count();
                    let co = snapshot_carryover(&stomach, &vm, sc_state);
                    new_checkpoints.push(Checkpoint::capture(after_page, off, line, &vm.eqtb, co));
                }
            }

            if is_end {
                break;
            }
        }

        // After a fatal error (capacity exceeded, budget used up) TeX typesets nothing more:
        // the pages shipped so far are the result.
        if vm.run_stop().is_none() {
            stomach.finish_document(&mut vm.eqtb, vm.fonts, vm.hyphenation);
        }
        if first_page_us == 0 {
            first_page_us = total_clock.elapsed_us();
        }

        let limit_hit = vm.run_stop().is_some();
        let refs_changed = vm.labels != self.labels
            || vm.label_kinds != self.label_kinds
            || vm.citation_labels != self.citation_labels;
        self.labels = vm.labels.clone();
        self.label_kinds = vm.label_kinds.clone();
        self.label_pages = vm.label_pages.clone();
        self.citations = vm.citations.clone();
        self.citation_labels = vm.citation_labels.clone();
        self.theorem_defs = vm.theorem_defs.clone();
        self.color_palette = vm.color_palette.clone();
        self.graphics_paths = vm.graphics_paths.clone();
        self.hyperref_cfg = vm.hyperref_cfg.clone();
        let memo_reused = stomach.memo_hits;
        let diagnostics = vm.diagnostics.clone();
        let transcript = vm.transcript.clone();
        let inputs = vm.input_files.clone();
        self.input_deps.clear();
        self.record_input_deps(&inputs, vfs);
        self.file_table = inputs;

        for cp in new_checkpoints {
            self.timeline.push(cp);
        }
        self.pages = stomach.shipped_pages;

        if !limit_hit && refs_changed && (!self.labels.is_empty() || !self.citation_labels.is_empty()) {
            return self.compile_cold_second_pass(source, vfs, total_clock);
        }

        let total_us = total_clock.elapsed_us();
        let total_pages = self.pages.len();
        let shared_cow = if self.timeline.checkpoints().len() >= 2 {
            let c0 = &self.timeline.checkpoints()[0].eqtb;
            let c1 = &self.timeline.checkpoints()[1].eqtb;
            c0.shared_cow_blocks(c1)
        } else {
            (0, 0)
        };

        IncrementalUpdate {
            dirty_page_indices: (0..total_pages).collect(),
            stats: CompileStats {
                was_incremental: false,
                resumed_from_page: 0,
                pages_recompiled: total_pages,
                pages_reused_via_cutoff: 0,
                total_pages,
                cutoff_triggered: false,
                shared_cow_blocks: shared_cow,
                memoized_boxes_reused: memo_reused,
                timings: CompileTimingsUs {
                    diff_and_lookup_us: 0,
                    checkpoint_restore_us: 0,
                    first_page_ready_us: first_page_us,
                    total_compile_us: total_us,
                },
            },
            diagnostics,
            transcript,
        }
    }

    fn compile_cold_second_pass(
        &mut self,
        source: &[u8],
        vfs: &dyn VirtualFileSystem,
        outer_clock: PerfClock,
    ) -> IncrementalUpdate {
        self.timeline.clear();
        self.pages.clear();
        let src_arc: Arc<[u8]> = Arc::from(source);
        self.current_source = Arc::clone(&src_arc);

        let eqtb = self
            .base_eqtb
            .as_ref()
            .cloned()
            .unwrap_or_else(Eqtb::new);
        let has_preloaded_format = self.base_eqtb.is_some();

        let job = (
            self.jobname.clone(),
            self.main_file_name.clone(),
            self.job_date,
            self.max_print_line,
        );
        let mut vm = TexVm::new(
            eqtb,
            &mut self.interner,
            &mut self.macros,
            &mut self.fonts,
            &mut self.hyphenation,
            vfs,
        );
        start_job(&mut vm, &job.0, &job.1, job.2, job.3, true);
        let mut pass2_limits = self.limits;
        if let Some(ms) = pass2_limits.max_millis {
            pass2_limits.max_millis = Some(ms.saturating_sub(outer_clock.elapsed_us() / 1000));
        }
        vm.set_limits(pass2_limits);
        vm.labels = self.labels.clone();
        vm.label_kinds = self.label_kinds.clone();
        vm.label_pages = self.label_pages.clone();
        vm.citations = self.citations.clone();
        vm.citation_labels = self.citation_labels.clone();
        vm.mount_main_source(src_arc, 0, 1);

        let mut stomach = StomachBuilder::new(0);
        if has_preloaded_format {
            let co = snapshot_carryover(&stomach, &vm, ScannerState::NewLine);
            self.timeline
                .push(Checkpoint::capture(0, 0, 1, &vm.eqtb, co));
        }

        let mut first_page_us = 0u64;

        while let Some(cmd) = vm.next_layout_command() {
            let is_end = matches!(cmd, StomachCommand::EndDocument);
            let is_begin_doc = matches!(cmd, StomachCommand::BeginDocument { .. });
            if is_begin_doc {
                configure_preamble_layout(source, &mut vm.eqtb);
                activate_class_fonts(&mut vm.eqtb, vm.fonts, vfs);
            }
            stomach.process_command(
                cmd,
                &mut vm.eqtb,
                vm.fonts,
                vm.hyphenation,
                &mut self.box_memo,
            );
            stomach.check_memory(&mut vm);
            if first_page_us == 0 && !stomach.shipped_pages.is_empty() {
                first_page_us = outer_clock.elapsed_us();
            }
            // Material typeset in the preamble (an error in LaTeX) is still on the current
            // list; a checkpoint here would lose it, so keep the one at the start instead.
            if is_begin_doc && stomach.at_safe_point() && vm.in_outer_vertical_mode() {
                if let Some((off, line, sc_state)) = top_level_cursor(&vm) {
                    if self
                        .timeline
                        .checkpoints()
                        .last()
                        .map_or(false, |c| c.after_page == 0)
                    {
                        self.timeline.clear();
                    }
                    let co = snapshot_carryover(&stomach, &vm, sc_state);
                    self.timeline
                        .push(Checkpoint::capture(0, off, line, &vm.eqtb, co));
                }
            } else if stomach.shipped_since_last_check > 0
                && stomach.at_safe_point()
                && vm.in_outer_vertical_mode() {
                if let Some((off, line, sc_state)) = top_level_cursor(&vm) {
                    stomach.shipped_since_last_check = 0;
                    let after_page = stomach.total_shipped_count();
                    let co = snapshot_carryover(&stomach, &vm, sc_state);
                    self.timeline
                        .push(Checkpoint::capture(after_page, off, line, &vm.eqtb, co));
                }
            }
            if is_end {
                break;
            }
        }
        // After a fatal error (capacity exceeded, budget used up) TeX typesets nothing more:
        // the pages shipped so far are the result.
        if vm.run_stop().is_none() {
            stomach.finish_document(&mut vm.eqtb, vm.fonts, vm.hyphenation);
        }
        self.labels = vm.labels.clone();
        self.label_kinds = vm.label_kinds.clone();
        self.label_pages = vm.label_pages.clone();
        self.citations = vm.citations.clone();
        self.citation_labels = vm.citation_labels.clone();
        self.theorem_defs = vm.theorem_defs.clone();
        self.color_palette = vm.color_palette.clone();
        self.graphics_paths = vm.graphics_paths.clone();
        self.hyperref_cfg = vm.hyperref_cfg.clone();
        let memo_reused = stomach.memo_hits;
        let diagnostics = vm.diagnostics.clone();
        let transcript = vm.transcript.clone();
        self.pages = stomach.shipped_pages;
        let total_pages = self.pages.len();
        let shared_cow = if self.timeline.checkpoints().len() >= 2 {
            self.timeline.checkpoints()[0]
                .eqtb
                .shared_cow_blocks(&self.timeline.checkpoints()[1].eqtb)
        } else {
            (0, 0)
        };

        IncrementalUpdate {
            dirty_page_indices: (0..total_pages).collect(),
            stats: CompileStats {
                was_incremental: false,
                resumed_from_page: 0,
                pages_recompiled: total_pages,
                pages_reused_via_cutoff: 0,
                total_pages,
                cutoff_triggered: false,
                shared_cow_blocks: shared_cow,
                memoized_boxes_reused: memo_reused,
                timings: CompileTimingsUs {
                    diff_and_lookup_us: 0,
                    checkpoint_restore_us: 0,
                    first_page_ready_us: first_page_us.max(1),
                    total_compile_us: outer_clock.elapsed_us(),
                },
            },
            diagnostics,
            transcript,
        }
    }

    pub fn compile_incremental_with_callback<F>(
        &mut self,
        new_source: &[u8],
        vfs: &dyn VirtualFileSystem,
        mut on_page_ready: F,
    ) -> IncrementalUpdate
    where
        F: FnMut(&ShippedPage),
    {
        if self.pages.is_empty() || self.timeline.checkpoints().is_empty() {
            let upd = self.compile_cold(new_source, vfs);
            for p in &self.pages {
                on_page_ready(p);
            }
            return upd;
        }

        let total_clock = PerfClock::start();
        let (edit_start, byte_delta, line_delta, edit_end_new) =
            compute_byte_diff(&self.current_source, new_source);
        // End of the edited range in the old source.
        let old_edit_end = (edit_end_new as isize - byte_delta).max(0) as usize;

        // A file read with \input (or a .bbl) changed on disk: the checkpoints do not cover
        // it, so compile from scratch.
        if self.input_deps_changed(vfs) {
            let upd = self.compile_cold(new_source, vfs);
            for p in &self.pages {
                on_page_ready(p);
            }
            return upd;
        }

        if edit_start == new_source.len() && byte_delta == 0 && edit_end_new <= edit_start {
            return IncrementalUpdate {
                dirty_page_indices: Vec::new(),
                stats: CompileStats {
                    was_incremental: true,
                    resumed_from_page: self.pages.len(),
                    pages_recompiled: 0,
                    pages_reused_via_cutoff: self.pages.len(),
                    total_pages: self.pages.len(),
                    cutoff_triggered: true,
                    shared_cow_blocks: (0, 0),
                    memoized_boxes_reused: 0,
                    timings: CompileTimingsUs {
                        diff_and_lookup_us: total_clock.elapsed_us(),
                        checkpoint_restore_us: 0,
                        first_page_ready_us: total_clock.elapsed_us(),
                        total_compile_us: total_clock.elapsed_us(),
                    },
                },
                diagnostics: Vec::new(),
                transcript: Transcript::new(),
            };
        }

        let Some(cp) = self.timeline.best_checkpoint_before(edit_start as u32).cloned() else {
            let upd = self.compile_cold(new_source, vfs);
            for p in &self.pages {
                on_page_ready(p);
            }
            return upd;
        };
        let diff_and_lookup_us = total_clock.elapsed_us();

        let restore_clock = PerfClock::start();
        let resumed_after_page = cp.after_page;
        let eqtb_restored = cp.eqtb.clone();
        let shared_cow = eqtb_restored.shared_cow_blocks(&cp.eqtb);
        let src_arc: Arc<[u8]> = Arc::from(new_source);
        self.current_source = Arc::clone(&src_arc);

        let job = (
            self.jobname.clone(),
            self.main_file_name.clone(),
            self.job_date,
            self.max_print_line,
        );
        let mut vm = TexVm::new(
            eqtb_restored,
            &mut self.interner,
            &mut self.macros,
            &mut self.fonts,
            &mut self.hyphenation,
            vfs,
        );
        start_job(&mut vm, &job.0, &job.1, job.2, job.3, false);
        vm.input_files = self.file_table.clone();
        vm.set_limits(self.limits);
        vm.labels = self.labels.clone();
        vm.label_kinds = self.label_kinds.clone();
        vm.label_pages = self.label_pages.clone();
        vm.citations = self.citations.clone();
        vm.citation_labels = self.citation_labels.clone();
        vm.theorem_defs = self.theorem_defs.clone();
        vm.color_palette = self.color_palette.clone();
        vm.graphics_paths = self.graphics_paths.clone();
        vm.hyperref_cfg = self.hyperref_cfg.clone();
        if cp.carryover.base_font_pt_sp > 0 {
            vm.base_font_pt = (cp.carryover.base_font_pt_sp as f64) / 65536.0;
        }
        vm.title_text = cp.carryover.title.clone();
        vm.author_text = cp.carryover.author.clone();
        vm.date_text = cp.carryover.date.clone();
        vm.last_ref_value = cp.carryover.last_ref_value.clone();
        mount_source_with_scanner_state(
            &mut vm,
            src_arc,
            cp.safe_resume_byte_offset,
            cp.line,
            cp.carryover.scanner_state,
        );

        let mut stomach = StomachBuilder::from_carryover(resumed_after_page, cp.carryover.page);
        let checkpoint_restore_us = restore_clock.elapsed_us();

        let mut new_checkpoints: Vec<Checkpoint<EngineCarryover>> = Vec::new();
        let mut cutoff_matched_old_page: Option<usize> = None;
        let mut streamed_local_idx = 0usize;
        let mut first_page_ready_us = 0u64;
        let old_total_pages = self.pages.len();

        while let Some(cmd) = vm.next_layout_command() {
            let is_end = matches!(cmd, StomachCommand::EndDocument);
            if matches!(cmd, StomachCommand::BeginDocument { .. }) {
                configure_preamble_layout(new_source, &mut vm.eqtb);
                activate_class_fonts(&mut vm.eqtb, vm.fonts, vfs);
            }
            stomach.process_command(
                cmd,
                &mut vm.eqtb,
                vm.fonts,
                vm.hyphenation,
                &mut self.box_memo,
            );
            stomach.check_memory(&mut vm);

            while streamed_local_idx < stomach.shipped_pages.len() {
                if first_page_ready_us == 0 {
                    first_page_ready_us = total_clock.elapsed_us();
                }
                on_page_ready(&stomach.shipped_pages[streamed_local_idx]);
                streamed_local_idx += 1;
            }

            if stomach.shipped_since_last_check > 0
                && stomach.at_safe_point()
                && vm.in_outer_vertical_mode() {
                if let Some((off, line, sc_state)) = top_level_cursor(&vm) {
                    stomach.shipped_since_last_check = 0;
                    let cur_after_page = stomach.total_shipped_count();
                    let co = snapshot_carryover(&stomach, &vm, sc_state);
                    let new_cp = Checkpoint::capture(cur_after_page, off, line, &vm.eqtb, co);
                    let state_hash = new_cp.state_hash;
                    new_checkpoints.push(new_cp);

                    let candidates = [
                        Some(cur_after_page),
                        cur_after_page.checked_sub(1),
                        Some(cur_after_page + 1),
                    ];
                    for cand_old in candidates.into_iter().flatten() {
                        // Only past the end of the edited region: a checkpoint inside it says
                        // nothing about edits further on (two same-length edits).
                        if (off as usize) >= edit_end_new
                            && cand_old >= 1
                            && cand_old < old_total_pages
                            && self.timeline.matches_early_cutoff(
                                cand_old,
                                off,
                                byte_delta,
                                state_hash,
                            )
                        {
                            cutoff_matched_old_page = Some(cand_old);
                            break;
                        }
                    }
                    if cutoff_matched_old_page.is_some() {
                        break;
                    }
                }
            }

            if is_end {
                break;
            }
        }

        if cutoff_matched_old_page.is_none() && vm.run_stop().is_none() {
            stomach.finish_document(&mut vm.eqtb, vm.fonts, vm.hyphenation);
            while streamed_local_idx < stomach.shipped_pages.len() {
                if first_page_ready_us == 0 {
                    first_page_ready_us = total_clock.elapsed_us();
                }
                on_page_ready(&stomach.shipped_pages[streamed_local_idx]);
                streamed_local_idx += 1;
            }
        }

        if first_page_ready_us == 0 {
            first_page_ready_us = total_clock.elapsed_us();
        }

        let pages_recompiled = stomach.shipped_pages.len();
        let diagnostics = vm.diagnostics.clone();
        let transcript = vm.transcript.clone();
        let new_inputs = vm.input_files.clone();
        // A changed \label value can change \ref text on pages that are not typeset again
        // (forward references, pages after a cutoff): recompile everything.
        let refs_changed = vm.labels.iter().any(|(k, v)| self.labels.get(k) != Some(v));
        for (k, v) in vm.labels {
            self.labels.insert(k, v);
        }
        if refs_changed {
            let upd = self.compile_cold(new_source, vfs);
            for p in &self.pages {
                on_page_ready(p);
            }
            return upd;
        }
        self.record_input_deps(&new_inputs, vfs);
        self.file_table = new_inputs;

        let mut dirty_page_indices = Vec::new();
        let mut updated_pages =
            Vec::with_capacity(old_total_pages.max(resumed_after_page + pages_recompiled));
        updated_pages.extend_from_slice(&self.pages[..resumed_after_page]);

        for (offset, new_page) in stomach.shipped_pages.into_iter().enumerate() {
            let idx = resumed_after_page + offset;
            let changed = self
                .pages
                .get(idx)
                .map_or(true, |old_p| old_p.content_hash != new_page.content_hash);
            if changed {
                dirty_page_indices.push(idx);
            }
            updated_pages.push(new_page);
        }

        let mut pages_reused_after_cutoff = 0usize;
        if let Some(matched_old) = cutoff_matched_old_page {
            let new_base_page = updated_pages.len();
            let page_num_delta = (new_base_page as isize) - (matched_old as isize);
            for mut reused in self.pages[matched_old..].iter().cloned() {
                pages_reused_after_cutoff += 1;
                shift_page_spans(&mut reused, old_edit_end, byte_delta, line_delta);
                if page_num_delta != 0 {
                    reused.page_number = ((reused.page_number as isize) + page_num_delta) as usize;
                    reused.display_number += page_num_delta as i32;
                    dirty_page_indices.push(updated_pages.len());
                }
                updated_pages.push(reused);
            }
        } else if updated_pages.len() < old_total_pages {
            if let Some(last_idx) = updated_pages.len().checked_sub(1) {
                if !dirty_page_indices.contains(&last_idx) {
                    dirty_page_indices.push(last_idx);
                }
            }
        }

        let total_pages = updated_pages.len();
        let total_reused = resumed_after_page + pages_reused_after_cutoff;
        self.pages = updated_pages;

        let new_last_page = resumed_after_page + pages_recompiled;
        self.timeline.splice_with_cutoff(
            resumed_after_page,
            new_checkpoints,
            cutoff_matched_old_page,
            byte_delta,
            line_delta,
        );
        // Checkpoints reused after a cutoff carry material typeset before the edit moved the
        // source: shift its spans like the reused pages'.
        if cutoff_matched_old_page.is_some() && (byte_delta != 0 || line_delta != 0) {
            for cp in self.timeline.checkpoints_mut() {
                if cp.after_page > new_last_page {
                    shift_carryover_spans(&mut cp.carryover, old_edit_end, byte_delta, line_delta);
                }
            }
        }

        let total_compile_us = total_clock.elapsed_us();
        IncrementalUpdate {
            dirty_page_indices,
            stats: CompileStats {
                was_incremental: true,
                resumed_from_page: resumed_after_page,
                pages_recompiled,
                pages_reused_via_cutoff: total_reused,
                total_pages,
                cutoff_triggered: cutoff_matched_old_page.is_some(),
                shared_cow_blocks: shared_cow,
                memoized_boxes_reused: stomach.memo_hits,
                timings: CompileTimingsUs {
                    diff_and_lookup_us,
                    checkpoint_restore_us,
                    first_page_ready_us,
                    total_compile_us,
                },
            },
            diagnostics,
            transcript,
        }
    }

    pub fn compile_incremental(
        &mut self,
        new_source: &[u8],
        vfs: &dyn VirtualFileSystem,
    ) -> IncrementalUpdate {
        self.compile_incremental_with_callback(new_source, vfs, |_| {})
    }
}

fn load_hyphen_tex_patterns(dict: &mut HyphenationDict, bytes: &[u8]) {
    let text = String::from_utf8_lossy(bytes);
    // Strip `%` line comments
    let mut cleaned = String::with_capacity(text.len());
    for line in text.lines() {
        let code = line.split('%').next().unwrap_or("");
        cleaned.push_str(code);
        cleaned.push('\n');
    }
    if let Some(p_idx) = cleaned.find("\\patterns") {
        let after = &cleaned[p_idx + "\\patterns".len()..];
        if let Some(open) = after.find('{') {
            if let Some(close) = after[open + 1..].find('}') {
                for pat in after[open + 1..open + 1 + close].split_whitespace() {
                    dict.insert_pattern(pat);
                }
            }
        }
    }
    if let Some(h_idx) = cleaned.find("\\hyphenation") {
        let after = &cleaned[h_idx + "\\hyphenation".len()..];
        if let Some(open) = after.find('{') {
            if let Some(close) = after[open + 1..].find('}') {
                for exc in after[open + 1..open + 1 + close].split_whitespace() {
                    dict.insert_exception(exc);
                }
            }
        }
    }
}

fn top_level_cursor(vm: &TexVm<'_>) -> Option<(u32, u32, ScannerState)> {
    vm.top_level_main_cursor()
}

fn mount_source_with_scanner_state(
    vm: &mut TexVm<'_>,
    bytes: Arc<[u8]>,
    start_offset: u32,
    start_line: u32,
    state: ScannerState,
) {
    vm.mount_main_source_with_state(bytes, start_offset, start_line, state);
}

fn snapshot_carryover(
    stomach: &StomachBuilder,
    vm: &TexVm<'_>,
    scanner_state: ScannerState,
) -> EngineCarryover {
    EngineCarryover {
        page: stomach.carryover.clone(),
        scanner_state,
        base_font_pt_sp: (vm.base_font_pt * 65536.0).round() as i32,
        title: vm.title_text.clone(),
        author: vm.author_text.clone(),
        date: vm.date_text.clone(),
        last_ref_value: vm.last_ref_value.clone(),
    }
}

/// `(first differing byte, length change, line-count change, end of the changed region in
/// the new source)`.
fn compute_byte_diff(old: &[u8], new: &[u8]) -> (usize, isize, i32, usize) {
    let min_len = old.len().min(new.len());
    let mut prefix = 0usize;
    while prefix < min_len && old[prefix] == new[prefix] {
        prefix += 1;
    }
    let byte_delta = (new.len() as isize) - (old.len() as isize);

    let mut old_suffix = old.len();
    let mut new_suffix = new.len();
    while old_suffix > prefix && new_suffix > prefix && old[old_suffix - 1] == new[new_suffix - 1] {
        old_suffix -= 1;
        new_suffix -= 1;
    }
    let old_nl = old[prefix..old_suffix].iter().filter(|&&b| b == b'\n').count() as i32;
    let new_nl = new[prefix..new_suffix].iter().filter(|&&b| b == b'\n').count() as i32;
    (prefix, byte_delta, new_nl - old_nl, new_suffix)
}

/// Move the main-file source positions of a reused page by the edit's length and line change.
/// Shift the main-file spans on a page reused after an edit: those after the edit (`from`,
/// in old coordinates) move with it, material from before it (a deferred float) stays.
fn shift_page_spans(page: &mut ShippedPage, from: usize, byte_delta: isize, line_delta: i32) {
    for el in &mut page.elements {
        shift_element_span(el, from, byte_delta, line_delta);
    }
}

fn shift_element_span(el: &mut LayoutElement, from: usize, byte_delta: isize, line_delta: i32) {
    match el {
        LayoutElement::GlyphRun { span, .. }
        | LayoutElement::Rule { span, .. }
        | LayoutElement::Image { span, .. }
        | LayoutElement::VectorGraphic { span, .. }
        | LayoutElement::LinkAnnotation { span, .. } => span.shift_after(from, byte_delta, line_delta),
        LayoutElement::Destination { .. } => {}
    }
}

fn shift_line_spans(line: &mut BrokenLine, from: usize, byte_delta: isize, line_delta: i32) {
    line.span.shift_after(from, byte_delta, line_delta);
    for el in &mut line.elements {
        shift_element_span(el, from, byte_delta, line_delta);
    }
    for (_, _, span) in &mut line.vadjusts {
        span.shift_after(from, byte_delta, line_delta);
    }
    for fl in &mut line.footnotes {
        shift_line_spans(fl, from, byte_delta, line_delta);
    }
}

fn shift_vitem_spans(items: &mut [VItem], from: usize, byte_delta: isize, line_delta: i32) {
    for it in items {
        match it {
            VItem::Line(line) => shift_line_spans(line, from, byte_delta, line_delta),
            VItem::Glue { span, .. } | VItem::Rule { span, .. } => span.shift_after(from, byte_delta, line_delta),
            VItem::Penalty(_) => {}
        }
    }
}

/// The same for the material a checkpoint carries over a page break.
fn shift_carryover_spans(co: &mut EngineCarryover, from: usize, byte_delta: isize, line_delta: i32) {
    let p = &mut co.page;
    shift_vitem_spans(&mut p.pending_vitems, from, byte_delta, line_delta);
    shift_vitem_spans(&mut p.col1_vitems, from, byte_delta, line_delta);
    shift_vitem_spans(&mut p.top_spanning_vitems, from, byte_delta, line_delta);
    for l in p.pending_footnotes.iter_mut().chain(p.col1_footnotes.iter_mut()) {
        shift_line_spans(l, from, byte_delta, line_delta);
    }
    for f in p
        .pending_top_floats
        .iter_mut()
        .chain(p.pending_bottom_floats.iter_mut())
        .chain(p.deferred_bottom_floats.iter_mut())
        .chain(p.pending_spanning_floats.iter_mut())
    {
        shift_vitem_spans(&mut f.vitems, from, byte_delta, line_delta);
    }
}

const LAYOUT_CLASS_REG: usize = 4238;
const LAYOUT_FLAG_REVTEX_PREPRINT: i32 = 1 << 10;
const LAYOUT_FLAG_TIMES_FONT: i32 = 1 << 11;
const LAYOUT_FLAG_CUSTOM_GEOM: i32 = 1 << 12;

struct SavedVListContext {
    hlist: Vec<HItem>,
    vitems: Vec<VItem>,
    natural_height: Scaled,
    total_stretch: Scaled,
    total_shrink: Scaled,
    prev_depth: Scaled,
    has_boxes_on_page: bool,
    centering: bool,
    suppress_next_indent: bool,
    resumed_after_display: bool,
    col_top_float_height: Scaled,
    col_top_float_items_len: usize,
    width: Scaled,
}

/// Stomach + Vertical Page Builder transforming `StomachCommand`s into `ShippedPage`s.
struct StomachBuilder {
    base_shipped_count: usize,
    pub shipped_pages: Vec<ShippedPage>,
    pub shipped_since_last_check: usize,
    pub memo_hits: usize,
    pub carryover: PageCarryover,
    hlist: Vec<HItem>,
    /// Characters of the current ligature/kern run (TeX's main loop, tex.web §1034), all in
    /// `char_run_font`; they go into `hlist` when the run ends.
    char_run: Vec<PendingChar>,
    char_run_font: FontKey,
    saved_caption_centering: Option<bool>,
    caption_start_vitems_len: Option<usize>,
    in_spanning_header: bool,
    pending_outlines: Vec<OutlineEntry>,
    active_link: Option<(LinkTarget, Option<u32>, SourceSpan, Vec<HItem>)>,
    subfig_stack: Vec<SavedVListContext>,
    float_stack: Vec<(String, bool, SavedVListContext)>,
    deferred_abstract_ctx: Option<(i32, Scaled, SavedVListContext)>,
    deferred_abstract_vitems: Vec<VItem>,
    /// Boxes being built (`\hbox{...}` etc.), innermost last.
    box_stack: Vec<OpenLayoutBox>,
}

/// A box whose contents are being collected (TeX's semantic nest entry for a box).
struct OpenLayoutBox {
    kind: BoxKind,
    spec: BoxSpec,
    /// The enclosing horizontal list (for an `\hbox`).
    saved_hlist: Vec<HItem>,
    /// The enclosing lists (for a `\vbox`/`\vtop`).
    saved_vlist: Option<SavedVListContext>,
    /// The enclosing list's space factor (`pop_nest` restores it).
    saved_space_factor: i32,
}

/// A character waiting in the current ligature/kern run.
struct PendingChar {
    code: u8,
    color_rgba: u32,
    span: SourceSpan,
}

/// A packed box.
struct BuiltBox {
    layout: LayoutBox,
    is_vbox: bool,
    text: String,
}

/// TeX's `ignore_depth` (tex.web §212): no interline glue before the next box.
const IGNORE_DEPTH: Scaled = Scaled::from_sp(-65_536_000);

impl StomachBuilder {
    /// No paragraph, float, sub-figure, link, spanning header or outline in progress: the
    /// state a checkpoint restores (`PageCarryover`) is then complete. Checkpoints taken
    /// elsewhere lost the half-built paragraph (e.g. a list item or theorem head that
    /// straddles a page break).
    fn at_safe_point(&self) -> bool {
        self.hlist.is_empty()
            && self.char_run.is_empty()
            && self.float_stack.is_empty()
            && self.subfig_stack.is_empty()
            && self.active_link.is_none()
            && self.pending_outlines.is_empty()
            && !self.in_spanning_header
            && self.saved_caption_centering.is_none()
            && self.deferred_abstract_ctx.is_none()
            && self.deferred_abstract_vitems.is_empty()
    }

    fn new(base_shipped_count: usize) -> Self {
        Self {
            base_shipped_count,
            shipped_pages: Vec::new(),
            shipped_since_last_check: 0,
            memo_hits: 0,
            carryover: PageCarryover::default(),
            hlist: Vec::with_capacity(256),
            char_run: Vec::with_capacity(32),
            char_run_font: FontKey::default(),
            saved_caption_centering: None,
            caption_start_vitems_len: None,
            in_spanning_header: false,
            pending_outlines: Vec::new(),
            active_link: None,
            subfig_stack: Vec::new(),
            float_stack: Vec::new(),
            deferred_abstract_ctx: None,
            deferred_abstract_vitems: Vec::new(),
            box_stack: Vec::new(),
        }
    }

    fn from_carryover(base_shipped_count: usize, carryover: PageCarryover) -> Self {
        Self {
            base_shipped_count,
            shipped_pages: Vec::new(),
            shipped_since_last_check: 0,
            memo_hits: 0,
            carryover,
            hlist: Vec::with_capacity(256),
            char_run: Vec::with_capacity(32),
            char_run_font: FontKey::default(),
            saved_caption_centering: None,
            caption_start_vitems_len: None,
            in_spanning_header: false,
            pending_outlines: Vec::new(),
            active_link: None,
            subfig_stack: Vec::new(),
            float_stack: Vec::new(),
            deferred_abstract_ctx: None,
            deferred_abstract_vitems: Vec::new(),
            box_stack: Vec::new(),
        }
    }

    #[inline]
    fn total_shipped_count(&self) -> usize {
        self.base_shipped_count + self.shipped_pages.len()
    }

    fn process_command(
        &mut self,
        cmd: StomachCommand,
        eqtb: &mut Eqtb,
        fonts: &FontSystem,
        hyphen: &HyphenationDict,
        box_memo: &mut HashMap<u128, LayoutBox>,
    ) {
        // Anything but a character ends the ligature/kern run (tex.web §1038).
        if !matches!(cmd, StomachCommand::Char { .. }) {
            self.flush_char_run(fonts);
        }
        // Math, rules and boxes in a paragraph set the space factor to 1000 (§1196, §1056,
        // §1076).
        if matches!(
            cmd,
            StomachCommand::InlineMath { .. }
                | StomachCommand::InlineRule { .. }
                | StomachCommand::CodeInline { .. }
                | StomachCommand::EndSubfigure { .. }
                | StomachCommand::IncludeImage { .. }
                | StomachCommand::TikzDiagram { .. }
                | StomachCommand::ColoredBox { .. }
        ) {
            set_space_factor(eqtb, 1000);
        }
        match cmd {
            StomachCommand::BeginDocument { .. } => {
                apply_begin_document_geometry(eqtb);
            }
            StomachCommand::RecordLabel { key, .. } => {
                self.emit_destination(format!("label:{key}"));
            }
            StomachCommand::EndDocument => {
                self.flush_paragraph(eqtb, fonts, hyphen);
            }
            StomachCommand::Char {
                ch,
                font,
                color_rgba,
                span,
            } => {
                if is_combining_mark(ch) && self.try_compose_combining_char(ch, font, color_rgba, span, eqtb, fonts) {
                    return;
                }
                adjust_space_factor(eqtb, ch.is_ascii().then_some(ch as u8));
                let ls_permille = eqtb.count(CountReg::LETTERSPACE_PERMILLE);
                if ls_permille != 0 {
                    // Letter-spaced text: every character on its own, kerns in between.
                    self.flush_char_run(fonts);
                    if matches!(self.hlist.last(), Some(HItem::Glyph { .. })) {
                        let em = fonts.em_quad(font);
                        self.hlist.push(HItem::Kern {
                            width: Scaled::round_xn_over_d(em.sp(), ls_permille as i64, 1000),
                            explicit: true,
                        });
                    }
                    self.push_char_with_lig_kern(ch, font, color_rgba, span, fonts);
                    self.flush_char_run(fonts);
                } else {
                    self.push_char_with_lig_kern(ch, font, color_rgba, span, fonts);
                }
            }
            StomachCommand::CharBoundary => {}
            StomachCommand::DiscretionaryHyphen {
                font,
                color_rgba,
                span,
            } => {
                // tex.web §1117: `\-` is a discretionary whose pre-break text is the font's
                // hyphen character.
                let mut pre = Vec::new();
                if let Some(hc) = ligkern::hyphen_char(font, fonts) {
                    if fonts.tfm_for_key(font).char_exists(hc) {
                        let gm = fonts.glyph(font, hc);
                        pre.push(HItem::Glyph {
                            ch: hc as char,
                            tfm_code: hc,
                            font,
                            width: gm.width,
                            height: gm.height,
                            depth: gm.depth,
                            color_rgba,
                            span,
                            lig: None,
                        });
                    }
                }
                self.hlist.push(HItem::Disc {
                    pre,
                    post: Vec::new(),
                    replace_count: 0,
                });
            }
            StomachCommand::MaybeItalicCorrection => {
                // latex.ltx \sw@slant / \fix@penalty: \unskip, \unpenalty, \/, then put the
                // penalty and the skip back.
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
            StomachCommand::ItalicCorrection => self.push_italic_correction(fonts),
            StomachCommand::Space {
                font,
                non_breaking,
                span,
            } => {
                let in_hbox = self.in_hbox();
                if self.hlist.is_empty() && !non_breaking && !in_hbox {
                    return;
                }
                if non_breaking {
                    // `~` is `\penalty10000\ `: a normal space whatever the space factor.
                    let glue = interword_glue(font, 1000, eqtb, fonts);
                    self.hlist.push(HItem::Penalty { penalty: 10_000 });
                    self.hlist.push(HItem::Glue { spec: glue, span });
                } else if in_hbox || !matches!(self.hlist.last(), Some(HItem::Glue { .. })) {
                    let sf = eqtb.count(CountReg::SPACE_FACTOR);
                    let glue = interword_glue(font, sf, eqtb, fonts);
                    // Every space token is glue in a box (tex.web §1041).
                    self.hlist.push(HItem::Glue { spec: glue, span });
                }
            }
            StomachCommand::HSkip { glue, span } => {
                self.hlist.push(HItem::Glue { spec: glue, span });
            }
            StomachCommand::HKern { width } => {
                self.hlist.push(HItem::Kern { width, explicit: true });
            }
            StomachCommand::HPenalty { penalty } => {
                self.hlist.push(HItem::Penalty { penalty });
            }
            StomachCommand::VSkip {
                glue,
                star,
                span,
                ..
            } => {
                if !self.hlist.is_empty() {
                    self.hlist.push(HItem::VAdjust { glue, star, span });
                } else {
                    self.push_vertical_glue(glue, !star, span);
                    self.try_ship_pages(eqtb, fonts, false);
                }
            }
            StomachCommand::VPenalty { penalty, .. } => {
                self.flush_paragraph(eqtb, fonts, hyphen);
                self.carryover.pending_vitems.push(VItem::Penalty(penalty));
                self.try_ship_pages(eqtb, fonts, false);
            }
            StomachCommand::EndParagraph { .. } => {
                self.flush_char_run(fonts);
                if self.hlist.is_empty() && !self.in_hbox() && self.carryover.resumed_after_display {
                    // §1096: `\par` ends the empty paragraph a display resumed; the next
                    // paragraph is indented again.
                    self.carryover.resumed_after_display = false;
                    self.carryover.suppress_next_indent = false;
                }
                self.flush_paragraph(eqtb, fonts, hyphen);
            }
            StomachCommand::ForceLineBreak { extra_vspace, span } => {
                if !self.hlist.is_empty() {
                    self.hlist.push(HItem::Glue {
                        spec: GlueSpec::hfil(),
                        span,
                    });
                    self.hlist.push(HItem::Penalty { penalty: -10_000 });
                    if extra_vspace.sp() != 0 {
                        self.hlist.push(HItem::VAdjust {
                            glue: GlueSpec::fixed(extra_vspace),
                            star: true,
                            span,
                        });
                    }
                }
            }
            StomachCommand::NoIndent => {
                self.carryover.suppress_next_indent = true;
            }
            StomachCommand::NewPage { clear_page, .. } => {
                self.flush_paragraph(eqtb, fonts, hyphen);
                if clear_page {
                    if self.carryover.has_boxes_on_page || !self.carryover.col1_vitems.is_empty() {
                        self.force_ship_current_page(eqtb, fonts);
                    }
                } else {
                    // LaTeX's \newpage is \par\vfil\penalty-10000.
                    self.push_vertical_glue(GlueSpec::hfil(), true, SourceSpan::default());
                    self.carryover.pending_vitems.push(VItem::Penalty(-10_000));
                    self.try_ship_pages(eqtb, fonts, true);
                }
            }
            StomachCommand::HRule {
                height,
                width_opt,
                vspace_before,
                vspace_after,
                span,
            } => {
                self.flush_paragraph(eqtb, fonts, hyphen);
                if height.sp() > 0 {
                    self.push_vertical_glue(GlueSpec::fixed(vspace_before), false, span);
                    let w = width_opt.unwrap_or_else(|| {
                        eqtb.dimen(DimenReg::HSIZE)
                            - self.carryover.left_margin_extra
                            - self.carryover.right_margin_extra
                    });
                    self.carryover.pending_vitems.push(VItem::Rule {
                        width: w,
                        height,
                        left_offset: self.carryover.left_margin_extra,
                        color_rgba: eqtb.color_rgba(),
                        span,
                    });
                    self.carryover.natural_height += height;
                    self.carryover.has_boxes_on_page = true;
                    if !self.box_stack.is_empty() {
                        // tex.web §1056: `prev_depth := ignore_depth` after a rule.
                        self.carryover.prev_depth = IGNORE_DEPTH;
                    }
                    self.push_vertical_glue(GlueSpec::fixed(vspace_after), false, span);
                    self.try_ship_pages(eqtb, fonts, false);
                }
            }
            StomachCommand::InlineRule {
                width,
                height,
                depth,
                color_rgba,
                span,
            } => {
                let mut elements = Vec::new();
                if width.sp() > 0 && (height + depth).sp() > 0 {
                    elements.push(LayoutElement::Rule {
                        x: Scaled::ZERO,
                        top_y: -height,
                        width,
                        height: height + depth,
                        color_rgba,
                        span,
                    });
                }
                self.hlist.push(HItem::Box(LayoutBox {
                    width,
                    height,
                    depth,
                    elements,
                    span,
                }));
            }
            StomachCommand::AlignmentTable {
                col_aligns,
                rows,
                centered,
                span,
                ..
            } => {
                self.flush_paragraph(eqtb, fonts, hyphen);
                self.layout_alignment_table(&col_aligns, &rows, centered, eqtb, fonts, span);
                self.try_ship_pages(eqtb, fonts, false);
            }
            StomachCommand::Footnote {
                marker,
                inline_superscript,
                text,
                font_size,
                span,
            } => {
                if inline_superscript && !marker.is_empty() {
                    let sup_fk = FontKey::styled(FontStyle::Roman, Scaled::from_pt_f64(7.0));
                    let mut mbox =
                        self.text_box(&marker, sup_fk, eqtb.color_rgba(), span, fonts);
                    // Shift inline footnote number upward (`-3.8pt`)
                    for el in &mut mbox.elements {
                        if let LayoutElement::GlyphRun { baseline_y, .. } = el {
                            *baseline_y -= Scaled::from_pt_f64(3.8);
                        }
                    }
                    mbox.height += Scaled::from_pt_f64(3.8);
                    self.hlist.push(HItem::Box(mbox));
                }

                // Format bottom-of-page footnote lines (`\insert\footins`, `\@makefntext`:
                // `\parindent 1em\noindent\hb@xt@1.8em{\hss\@makefnmark}#1` — zero gap after mark)
                let fn_fk = FontKey::styled(FontStyle::Roman, font_size);
                let mut fn_items: Vec<HItem> = Vec::with_capacity(text.len() + 8);
                if !marker.is_empty() {
                    let sup_fk = FontKey::styled(FontStyle::Roman, Scaled::from_pt_f64(6.5));
                    let mut mbox =
                        self.text_box(&marker, sup_fk, eqtb.color_rgba(), span, fonts);
                    for el in &mut mbox.elements {
                        if let LayoutElement::GlyphRun { baseline_y, .. } = el {
                            *baseline_y -= Scaled::from_pt_f64(2.8);
                        }
                    }
                    let box_w = Scaled::from_pt_f64(14.4);
                    let lead = (box_w - mbox.width).max(Scaled::from_pt_f64(4.0));
                    fn_items.push(HItem::Kern { width: lead, explicit: true });
                    fn_items.push(HItem::Box(mbox));
                }
                typeset_text_hitems(&mut fn_items, &text, fn_fk, eqtb.color_rgba(), span, fonts, true, Some(&*eqtb));
                let fn_params = ParagraphParams {
                    hsize: eqtb.dimen(DimenReg::HSIZE),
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
                let fn_lines =
                    break_paragraph_with_eqtb(&fn_items, &fn_params, Some(hyphen), Some(fonts), Some(eqtb));
                if !fn_lines.is_empty() {
                    if !self.in_hbox() && !self.hlist.is_empty() {
                        self.hlist.push(HItem::InsertFootnotes(fn_lines));
                    } else {
                        if self.carryover.pending_footnotes.is_empty() {
                            // Reserve space for `\skip\footins` (`10pt`) + `\footnoterule`
                            self.carryover.footnote_height += Scaled::from_pt_f64(12.0);
                        }
                        for fl in fn_lines {
                            self.carryover.footnote_height +=
                                (fl.height + fl.depth).max(Scaled::from_pt_f64(9.6));
                            self.carryover.pending_footnotes.push(fl);
                        }
                    }
                }
            }
            StomachCommand::MakeTitle {
                title,
                author,
                date,
                span,
            } => {
                self.flush_paragraph(eqtb, fonts, hyphen);
                self.carryover.maketitle_seen = true;
                let cls_flags = eqtb.count(LAYOUT_CLASS_REG);
                let cls_kind = cls_flags & 0xFF;
                let explicit_date = (cls_flags & 256) != 0;
                let standard = eqtb.count(CountReg::STANDARD_CLASS) != 0;
                let eff_date = if standard || explicit_date {
                    date.as_str()
                } else {
                    ""
                };
                if !standard
                    && eqtb.count(CountReg::COLUMN_COUNT) >= 2
                    && !self.in_spanning_header
                {
                    let saved_hsize = eqtb.dimen(DimenReg::HSIZE);
                    let full_tw = eqtb.dimen(DimenReg::FULL_TEXTWIDTH).max(saved_hsize);
                    let saved_ctx = self.save_vlist_context(full_tw);
                    eqtb.set_dimen(DimenReg::HSIZE, full_tw, false);
                    self.in_spanning_header = true;
                    self.layout_maketitle(&title, &author, eff_date, eqtb, fonts, hyphen, span);
                    if cls_kind == 2 && !self.deferred_abstract_vitems.is_empty() {
                        let abs_items = core::mem::take(&mut self.deferred_abstract_vitems);
                        self.carryover.pending_vitems.extend(abs_items);
                        self.push_vertical_glue(
                            GlueSpec::fixed(Scaled::from_pt_f64(10.0)),
                            false,
                            span,
                        );
                    }
                    self.in_spanning_header = false;
                    let hdr_items = core::mem::take(&mut self.carryover.pending_vitems);
                    eqtb.set_dimen(DimenReg::HSIZE, saved_hsize, false);
                    self.restore_vlist_context(saved_ctx);
                    self.carryover.top_spanning_height += vlist_natural_height(&hdr_items);
                    self.carryover.top_spanning_vitems.extend(hdr_items);
                    if !self.deferred_abstract_vitems.is_empty() {
                        let abs_items = core::mem::take(&mut self.deferred_abstract_vitems);
                        self.carryover.pending_vitems.extend(abs_items);
                    }
                    self.recompute_carryover_totals();
                    self.inject_top_floats_at_column_start(eqtb);
                } else {
                    self.layout_maketitle(&title, &author, eff_date, eqtb, fonts, hyphen, span);
                    if !self.deferred_abstract_vitems.is_empty() {
                        let abs_items = core::mem::take(&mut self.deferred_abstract_vitems);
                        self.carryover.pending_vitems.extend(abs_items);
                        self.recompute_carryover_totals();
                    }
                }
                self.try_ship_pages(eqtb, fonts, false);
            }
            StomachCommand::SectionHeading {
                level,
                number,
                title,
                span,
                ..
            } => {
                self.layout_section_heading(level, number, title, true, eqtb, fonts, hyphen, span);
            }
            StomachCommand::BeginAbstract { span } => {
                let standard = eqtb.count(CountReg::STANDARD_CLASS) != 0;
                let cls_kind = eqtb.count(LAYOUT_CLASS_REG) & 0xFF;
                if standard && eqtb.count(CountReg::COLUMN_COUNT) >= 2 {
                    // article.cls, two columns: \section*{\abstractname}.
                    self.layout_section_heading(1, None, "Abstract".to_string(), false, eqtb, fonts, hyphen, span);
                } else if standard {
                    self.begin_standard_abstract(eqtb, fonts, hyphen, span);
                } else if matches!(cls_kind, 2 | 3 | 5) && !self.carryover.maketitle_seen {
                    // revtex4-2, acmart, and amsart: `\begin{abstract}...\end{abstract}` precedes
                    // `\maketitle` in source and is emitted inside/after `\maketitle`.
                    self.flush_paragraph(eqtb, fonts, hyphen);
                    let prev_hsize = eqtb.dimen(DimenReg::HSIZE);
                    let target_w = if cls_kind == 2 {
                        eqtb.dimen(DimenReg::FULL_TEXTWIDTH).max(prev_hsize)
                    } else {
                        prev_hsize
                    };
                    let saved = self.save_vlist_context(target_w);
                    eqtb.set_dimen(DimenReg::HSIZE, target_w, false);
                    self.deferred_abstract_ctx = Some((cls_kind, prev_hsize, saved));
                    if cls_kind == 2 {
                        // revtex4-2: spanning abstract under affiliation, indented 0.5in each side, no "Abstract" heading.
                        self.carryover.left_margin_extra = Scaled::from_pt_f64(36.0);
                        self.carryover.right_margin_extra = Scaled::from_pt_f64(36.0);
                        self.carryover.suppress_next_indent = true;
                        let mut fk = eqtb.font();
                        fk.size_sp = Scaled::from_pt_f64(9.0);
                        eqtb.set_font(fk, false);
                        eqtb.set_skip(
                            SkipReg::BASELINESKIP,
                            GlueSpec::fixed(Scaled::from_pt_f64(11.0)),
                            false,
                        );
                    } else if cls_kind == 5 {
                        // amsart.cls (measured from pdflatex): 36pt side margins, 8pt/10pt, 12pt indent, inline `Abstract.`
                        self.carryover.left_margin_extra = Scaled::from_pt_f64(36.0);
                        self.carryover.right_margin_extra = Scaled::from_pt_f64(36.0);
                        self.carryover.suppress_next_indent = false;
                        eqtb.set_dimen(DimenReg::PARINDENT, Scaled::from_pt_f64(12.0), false);
                        let rom8 = FontKey::styled(FontStyle::Roman, Scaled::from_pt_f64(8.0));
                        let bold8 = FontKey::styled(FontStyle::Bold, Scaled::from_pt_f64(8.0));
                        eqtb.set_font(rom8, false);
                        eqtb.set_skip(
                            SkipReg::BASELINESKIP,
                            GlueSpec::fixed(Scaled::from_pt_f64(10.0)),
                            false,
                        );
                        typeset_text_hitems(
                            &mut self.hlist,
                            "Abstract.",
                            bold8,
                            eqtb.color_rgba(),
                            span,
                            fonts,
                            true,
                            Some(&*eqtb),
                        );
                        self.hlist.push(HItem::Glue {
                            spec: fonts.space_glue(rom8),
                            span,
                        });
                    } else {
                        // acmart: column-1 abstract starting with "Abstract" section heading.
                        self.layout_section_heading(1, None, "Abstract".to_string(), false, eqtb, fonts, hyphen, span);
                        let mut fk = eqtb.font();
                        fk.size_sp = Scaled::from_pt_f64(9.0);
                        eqtb.set_font(fk, false);
                        eqtb.set_skip(
                            SkipReg::BASELINESKIP,
                            GlueSpec::fixed(Scaled::from_pt_f64(11.0)),
                            false,
                        );
                    }
                } else if cls_kind == 5 {
                    // amsart abstract placed after \maketitle: 36pt margins, 8pt/10pt, inline `Abstract.`
                    self.flush_paragraph(eqtb, fonts, hyphen);
                    self.carryover.left_margin_extra = Scaled::from_pt_f64(36.0);
                    self.carryover.right_margin_extra = Scaled::from_pt_f64(36.0);
                    self.carryover.suppress_next_indent = false;
                    eqtb.set_dimen(DimenReg::PARINDENT, Scaled::from_pt_f64(12.0), false);
                    let rom8 = FontKey::styled(FontStyle::Roman, Scaled::from_pt_f64(8.0));
                    let bold8 = FontKey::styled(FontStyle::Bold, Scaled::from_pt_f64(8.0));
                    eqtb.set_font(rom8, false);
                    eqtb.set_skip(
                        SkipReg::BASELINESKIP,
                        GlueSpec::fixed(Scaled::from_pt_f64(10.0)),
                        false,
                    );
                    typeset_text_hitems(
                        &mut self.hlist,
                        "Abstract.",
                        bold8,
                        eqtb.color_rgba(),
                        span,
                        fonts,
                        true,
                        Some(&*eqtb),
                    );
                    self.hlist.push(HItem::Glue {
                        spec: fonts.space_glue(rom8),
                        span,
                    });
                } else if cls_kind == 6 {
                    // llncs.cls (measured from pdflatex): 20pt skip, 28.45pt (1cm) side margins, 9pt/11pt, inline `Abstract.`
                    self.flush_paragraph(eqtb, fonts, hyphen);
                    self.addvspace(
                        GlueSpec::new(
                            Scaled::from_pt_f64(20.0),
                            Scaled::from_pt_f64(4.0),
                            Scaled::from_pt_f64(5.0),
                        ),
                        span,
                    );
                    self.carryover.left_margin_extra = Scaled::from_pt_f64(28.45274);
                    self.carryover.right_margin_extra = Scaled::from_pt_f64(28.45274);
                    self.carryover.suppress_next_indent = true;
                    let rom9 = FontKey::styled(FontStyle::Roman, Scaled::from_pt_f64(9.0));
                    let bold9 = FontKey::styled(FontStyle::Bold, Scaled::from_pt_f64(9.0));
                    eqtb.set_font(rom9, false);
                    eqtb.set_skip(
                        SkipReg::BASELINESKIP,
                        GlueSpec::fixed(Scaled::from_pt_f64(11.0)),
                        false,
                    );
                    typeset_text_hitems(
                        &mut self.hlist,
                        "Abstract.",
                        bold9,
                        eqtb.color_rgba(),
                        span,
                        fonts,
                        true,
                        Some(&*eqtb),
                    );
                    self.hlist.push(HItem::Glue {
                        spec: GlueSpec::fixed(Scaled::from_pt_f64(4.5)),
                        span,
                    });
                } else if cls_kind == 1 {
                    // IEEEtran: bold inline `Abstract—` run-in paragraph in 9pt bold on 10pt leading.
                    self.flush_paragraph(eqtb, fonts, hyphen);
                    self.carryover.suppress_next_indent = false;
                    let bold9 = FontKey::styled(FontStyle::Bold, Scaled::from_pt_f64(9.0));
                    eqtb.set_font(bold9, false);
                    eqtb.set_skip(
                        SkipReg::BASELINESKIP,
                        GlueSpec::fixed(Scaled::from_pt_f64(10.0)),
                        false,
                    );
                    typeset_text_hitems(
                        &mut self.hlist,
                        "Abstract\u{2014}",
                        bold9,
                        eqtb.color_rgba(),
                        span,
                        fonts,
                        true,
                        Some(&*eqtb),
                    );
                } else {
                    self.flush_paragraph(eqtb, fonts, hyphen);
                    self.push_vertical_glue(GlueSpec::fixed(Scaled::from_pt_f64(6.0)), true, span);
                    self.typeset_standalone_block(
                        "Abstract",
                        FontKey::styled(FontStyle::Bold, Scaled::from_pt_f64(9.5)),
                        Scaled::from_pt_f64(11.5),
                        true,
                        eqtb,
                        fonts,
                        hyphen,
                        span,
                    );
                    self.push_vertical_glue(GlueSpec::fixed(Scaled::from_pt_f64(3.5)), false, span);
                    self.carryover.left_margin_extra = Scaled::from_pt_f64(28.0);
                    self.carryover.right_margin_extra = Scaled::from_pt_f64(28.0);
                    self.carryover.suppress_next_indent = true;
                    let mut fk = eqtb.font();
                    fk.size_sp = Scaled::from_pt_f64(9.0);
                    eqtb.set_font(fk, false);
                    eqtb.set_skip(
                        SkipReg::BASELINESKIP,
                        GlueSpec::fixed(Scaled::from_pt_f64(11.0)),
                        false,
                    );
                }
            }
            StomachCommand::EndAbstract { span } => {
                if let Some((cls_kind, prev_hsize, saved)) = self.deferred_abstract_ctx.take() {
                    self.flush_paragraph(eqtb, fonts, hyphen);
                    self.carryover.left_margin_extra = Scaled::ZERO;
                    self.carryover.right_margin_extra = Scaled::ZERO;
                    if cls_kind == 3 {
                        self.push_vertical_glue(GlueSpec::fixed(Scaled::from_pt_f64(6.0)), true, span);
                    } else if cls_kind == 5 {
                        self.push_vertical_glue(GlueSpec::fixed(Scaled::from_pt_f64(22.0)), true, span);
                    }
                    self.deferred_abstract_vitems = core::mem::take(&mut self.carryover.pending_vitems);
                    eqtb.set_dimen(DimenReg::HSIZE, prev_hsize, false);
                    self.restore_vlist_context(saved);
                    return;
                }
                let standard = eqtb.count(CountReg::STANDARD_CLASS) != 0;
                if standard && eqtb.count(CountReg::COLUMN_COUNT) >= 2 {
                    self.flush_paragraph(eqtb, fonts, hyphen);
                } else if standard {
                    // \endquotation: \@endparenv adds \topsep + \partopsep of \small.
                    self.flush_paragraph(eqtb, fonts, hyphen);
                    self.carryover.left_margin_extra = Scaled::ZERO;
                    self.carryover.right_margin_extra = Scaled::ZERO;
                    let (_, small_t) = abstract_list_seps(eqtb.count(CountReg::CLASS_PT));
                    self.addvspace(small_t, span);
                } else {
                    let cls_kind = eqtb.count(LAYOUT_CLASS_REG) & 0xFF;
                    self.flush_paragraph(eqtb, fonts, hyphen);
                    self.carryover.left_margin_extra = Scaled::ZERO;
                    self.carryover.right_margin_extra = Scaled::ZERO;
                    if cls_kind == 1 {
                        // IEEEtran.cls: `\vspace{1.34\baselineskip}\par` (`13.73pt` + empty hbox so
                        // `\section`'s `\addvspace` adds on top rather than collapsing).
                        self.push_vertical_glue(GlueSpec::fixed(Scaled::from_pt_f64(13.73)), false, span);
                        self.carryover.pending_vitems.push(VItem::Line(BrokenLine {
                            width: Scaled::ZERO,
                            height: Scaled::ZERO,
                            depth: Scaled::ZERO,
                            left_offset: Scaled::ZERO,
                            elements: Vec::new(),
                            vadjusts: Vec::new(),
                            footnotes: Vec::new(),
                            span,
                        }));
                    } else if cls_kind == 5 {
                        self.push_vertical_glue(GlueSpec::fixed(Scaled::from_pt_f64(22.0)), true, span);
                    } else if cls_kind == 6 {
                        self.addvspace(
                            GlueSpec::new(
                                Scaled::from_pt_f64(20.0),
                                Scaled::from_pt_f64(3.0),
                                Scaled::from_pt_f64(5.0),
                            ),
                            span,
                        );
                    } else {
                        self.push_vertical_glue(GlueSpec::fixed(Scaled::from_pt_f64(10.0)), true, span);
                    }
                    self.try_ship_pages(eqtb, fonts, false);
                }
            }
            StomachCommand::BeginTheoremLike {
                header,
                italic_body: _,
                proof,
                span,
            } => {
                self.begin_theorem_like(&header, proof, eqtb, fonts, hyphen, span);
            }
            StomachCommand::EndTheoremLike { qed_box, span } => {
                self.end_theorem_like(qed_box, eqtb, fonts, hyphen, span);
            }
            StomachCommand::ListItem {
                marker,
                indent,
                dest,
                span,
            } => {
                self.flush_paragraph(eqtb, fonts, hyphen);
                self.push_vertical_glue(GlueSpec::fixed(Scaled::from_pt_f64(3.0)), true, span);
                let is_natbib_authoryear = dest
                    .as_deref()
                    .is_some_and(|d| d.starts_with("cite:"))
                    && marker.starts_with('[')
                    && marker.ends_with(")]")
                    && marker.contains('(');
                if let Some(dname) = dest {
                    self.emit_destination(dname);
                }
                if is_natbib_authoryear {
                    // natbib.sty author-year bibliography: `\bibhang` = 1em hanging indent, no `[Author(Year)]` label.
                    let bibhang = fonts.em_quad(eqtb.font());
                    self.carryover.left_margin_extra = bibhang;
                    self.carryover.suppress_next_indent = true;
                    self.hlist.push(HItem::Kern {
                        width: -bibhang,
                        explicit: true,
                    });
                } else {
                    self.carryover.left_margin_extra = indent;
                    self.carryover.suppress_next_indent = true;
                    let mbox = self.text_box(&marker, eqtb.font(), eqtb.color_rgba(), span, fonts);
                    self.hlist.push(HItem::Kern { width: -(mbox.width + Scaled::from_pt_f64(5.0)), explicit: true });
                    self.hlist.push(HItem::Box(mbox));
                    self.hlist.push(HItem::Kern { width: Scaled::from_pt_f64(5.0), explicit: true });
                }
            }
            StomachCommand::InlineMath {
                formula,
                color_rgba,
                span,
            } => {
                let items = inline_math_items(&formula, color_rgba, fonts, span);
                self.hlist.extend(items);
            }
            StomachCommand::DisplayMath {
                rows,
                kind,
                from_bracket,
                env,
                color_rgba,
                span,
                ..
            } => {
                self.display_math(&rows, kind, from_bracket, &env, color_rgba, span, eqtb, fonts, hyphen);
            }
            StomachCommand::StartCaption { prefix, span } => {
                self.flush_paragraph(eqtb, fonts, hyphen);
                let cls_kind = eqtb.count(LAYOUT_CLASS_REG) & 0xFF;
                let is_algo = prefix.starts_with("Algorithm ");
                let above_pt = if is_algo {
                    3.0
                } else if self.carryover.has_boxes_on_page {
                    10.0
                } else {
                    2.0
                };
                if above_pt > 0.0 {
                    self.push_vertical_glue(GlueSpec::fixed(Scaled::from_pt_f64(above_pt)), false, span);
                }
                self.saved_caption_centering = Some(self.carryover.centering);
                self.caption_start_vitems_len = None;
                self.carryover.suppress_next_indent = true;

                if cls_kind == 1 && prefix.starts_with("Figure ") {
                    // IEEEtran figure caption: 8pt left-aligned `Fig. N.` + 1em space + text.
                    self.carryover.centering = false;
                    let num = prefix
                        .trim_start_matches("Figure ")
                        .trim_end_matches(':');
                    let ieee_pre = format!("Fig. {num}.");
                    let fk = FontKey::styled(FontStyle::Roman, Scaled::from_pt_f64(8.0));
                    typeset_text_hitems(
                        &mut self.hlist,
                        &ieee_pre,
                        fk,
                        eqtb.color_rgba(),
                        span,
                        fonts,
                        false,
                        None,
                    );
                    self.hlist.push(HItem::Glue {
                        spec: fonts.space_glue(fk),
                        span,
                    });
                } else if cls_kind == 1 && prefix.starts_with("Table ") {
                    // IEEEtran table caption: centered `TABLE I` on its own line above centered caption text.
                    self.carryover.centering = true;
                    let num_s = prefix.trim_start_matches("Table ").trim_end_matches(':');
                    let rom = num_s
                        .parse::<usize>()
                        .ok()
                        .filter(|&n| n >= 1)
                        .map(to_upper_roman)
                        .unwrap_or_else(|| num_s.to_string());
                    let tbl_line = format!("TABLE {rom}");
                    let fk = FontKey::styled(FontStyle::Roman, Scaled::from_pt_f64(8.0));
                    typeset_text_hitems(
                        &mut self.hlist,
                        &tbl_line,
                        fk,
                        eqtb.color_rgba(),
                        span,
                        fonts,
                        false,
                        None,
                    );
                    self.hlist.push(HItem::Glue {
                        spec: GlueSpec::hfil(),
                        span,
                    });
                    self.hlist.push(HItem::Penalty { penalty: -10_000 });
                } else {
                    // article.cls \@makecaption: justified when > 1 line, centered when 1 line;
                    // algorithm.sty \floatc@ruled: left-aligned `{\bfseries Algorithm N} Title`.
                    self.carryover.centering = false;
                    if !is_algo {
                        self.caption_start_vitems_len = Some(self.carryover.pending_vitems.len());
                    }
                    let class_pt = eqtb.count(CountReg::CLASS_PT);
                    let (cap_pt, _) = if is_algo {
                        latex_size_pt(class_pt, LatexSize::Normal)
                    } else {
                        latex_size_pt(class_pt, LatexSize::Footnote)
                    };
                    let disp_prefix = if is_algo {
                        prefix.trim_end_matches(':')
                    } else {
                        prefix.as_str()
                    };
                    let bold_fk = FontKey::styled(FontStyle::Bold, Scaled::from_pt_f64(cap_pt));
                    let rm_fk = FontKey::styled(FontStyle::Roman, Scaled::from_pt_f64(cap_pt));
                    for ch in disp_prefix.chars() {
                        if ch == ' ' {
                            // `\figurename\nobreakspace\thefigure`: a tie.
                            self.flush_char_run(fonts);
                            self.hlist.push(HItem::Penalty { penalty: 10_000 });
                            self.hlist.push(HItem::Glue {
                                spec: fonts.space_glue(bold_fk),
                                span,
                            });
                        } else {
                            self.push_char_with_lig_kern(ch, bold_fk, eqtb.color_rgba(), span, fonts);
                        }
                    }
                    self.flush_char_run(fonts);
                    self.hlist.push(HItem::Glue {
                        spec: fonts.space_glue(rm_fk),
                        span,
                    });
                }
            }
            StomachCommand::EndCaption => {
                let start_idx = self.caption_start_vitems_len.take();
                self.flush_paragraph(eqtb, fonts, hyphen);
                // article.cls \@makecaption: center a single-line caption box inside \hsize.
                if let Some(s_idx) = start_idx {
                    let line_indices: Vec<usize> = (s_idx..self.carryover.pending_vitems.len())
                        .filter(|&i| matches!(self.carryover.pending_vitems[i], VItem::Line(_)))
                        .collect();
                    if line_indices.len() == 1 {
                        let li = line_indices[0];
                        let hsize = eqtb.dimen(DimenReg::HSIZE);
                        if let VItem::Line(ref mut ln) = self.carryover.pending_vitems[li] {
                            let used_w = ln
                                .elements
                                .iter()
                                .filter_map(|el| match el {
                                    LayoutElement::GlyphRun { x, width, .. }
                                    | LayoutElement::Rule { x, width, .. }
                                    | LayoutElement::Image { x, width, .. }
                                    | LayoutElement::VectorGraphic { x, width, .. } => {
                                        Some(*x + *width)
                                    }
                                    _ => None,
                                })
                                .max()
                                .unwrap_or(Scaled::ZERO);
                            let shift = Scaled::from_sp(((hsize - used_w).sp().max(0)) / 2);
                            if shift.sp() > 0 {
                                for el in &mut ln.elements {
                                    match el {
                                        LayoutElement::GlyphRun { x, .. }
                                        | LayoutElement::Rule { x, .. }
                                        | LayoutElement::Image { x, .. }
                                        | LayoutElement::VectorGraphic { x, .. }
                                        | LayoutElement::LinkAnnotation { x, .. }
                                        | LayoutElement::Destination { x, .. } => *x += shift,
                                    }
                                }
                            }
                        }
                    }
                }
                if let Some(prev) = self.saved_caption_centering.take() {
                    self.carryover.centering = prev;
                }
                self.push_vertical_glue(
                    GlueSpec::fixed(Scaled::from_pt_f64(2.0)),
                    false,
                    SourceSpan::default(),
                );
            }
            StomachCommand::BeginFloat {
                placement_spec,
                spanning,
                top_rule,
            } => {
                self.flush_paragraph(eqtb, fonts, hyphen);
                let saved = self.save_vlist_context(eqtb.dimen(DimenReg::HSIZE));
                self.float_stack.push((placement_spec, spanning, saved));
                if top_rule {
                    let w = eqtb.dimen(DimenReg::HSIZE);
                    self.carryover.pending_vitems.push(VItem::Rule {
                        width: w,
                        height: Scaled::from_pt_f64(0.85),
                        left_offset: Scaled::ZERO,
                        color_rgba: eqtb.color_rgba(),
                        span: SourceSpan::default(),
                    });
                    self.carryover.natural_height += Scaled::from_pt_f64(0.85);
                }
            }
            StomachCommand::EndFloat {
                glue,
                bottom_rule,
                span,
            } => {
                self.flush_paragraph(eqtb, fonts, hyphen);
                self.carryover.centering = false;
                if let Some((spec_str, spanning, saved)) = self.float_stack.pop() {
                    if bottom_rule {
                        self.push_vertical_glue(
                            GlueSpec::fixed(Scaled::from_pt_f64(3.0)),
                            false,
                            span,
                        );
                        let w = eqtb.dimen(DimenReg::HSIZE);
                        self.carryover.pending_vitems.push(VItem::Rule {
                            width: w,
                            height: Scaled::from_pt_f64(0.85),
                            left_offset: Scaled::ZERO,
                            color_rgba: eqtb.color_rgba(),
                            span,
                        });
                        self.carryover.natural_height += Scaled::from_pt_f64(0.85);
                    }
                    let raw_float_vitems = core::mem::take(&mut self.carryover.pending_vitems);
                    // Keep float contents + caption indivisible (`\nobreak` = `Penalty(10_000)` between internal items)
                    let mut float_vitems = Vec::with_capacity(raw_float_vitems.len() * 2);
                    for (idx, item) in raw_float_vitems.into_iter().enumerate() {
                        if matches!(item, VItem::Penalty(_)) {
                            continue;
                        }
                        if idx > 0 {
                            float_vitems.push(VItem::Penalty(10_000));
                        }
                        float_vitems.push(item);
                    }
                    let float_h = vlist_natural_height(&float_vitems);
                    self.restore_vlist_context(saved);
                    self.enqueue_or_place_float(
                        &spec_str,
                        spanning,
                        float_vitems,
                        float_h,
                        eqtb,
                    );
                    self.try_ship_pages(eqtb, fonts, false);
                } else {
                    self.push_vertical_glue(glue, true, span);
                }
            }
            StomachCommand::CodeInline { text, span } => {
                let cur_sz = eqtb.font().size_sp;
                let tt_sz = Scaled::from_sp(((cur_sz.sp() as f64) * 0.92).round() as i32);
                let tt_fk = FontKey::styled(FontStyle::Typewriter, tt_sz);
                let char_adv = fonts.glyph(tt_fk, b'a').width;
                let inner_w = Scaled::from_sp(char_adv.sp() * (text.chars().count() as i32));
                let pad_x = Scaled::from_pt_f64(2.2);
                let pad_y = Scaled::from_pt_f64(1.2);
                let box_h = Scaled::from_sp(((tt_sz.sp() as f64) * 0.72) as i32) + pad_y;
                let box_d = Scaled::from_sp(((tt_sz.sp() as f64) * 0.22) as i32) + pad_y;
                let total_w = inner_w + pad_x + pad_x;
                let mut elems = Vec::with_capacity(2);
                elems.push(LayoutElement::VectorGraphic {
                    x: Scaled::ZERO,
                    top_y: -box_h,
                    width: total_w,
                    height: box_h + box_d,
                    ops: vec![VectorOp::Rect {
                        x: Scaled::ZERO,
                        y: Scaled::ZERO,
                        width: total_w,
                        height: box_h + box_d,
                        corner_radius: Scaled::from_pt_f64(1.6),
                        stroke_rgba: Some(0xe2e8_f0ff),
                        fill_rgba: Some(0xf1f5_f9ff),
                        line_width: Scaled::from_pt_f64(0.35),
                        dash: ferritex_core::DashStyle::Solid,
                    }],
                    span,
                });
                elems.push(LayoutElement::GlyphRun {
                    x: pad_x,
                    baseline_y: Scaled::ZERO,
                    text,
                    font: tt_fk,
                    width: inner_w,
                    color_rgba: 0x0f17_2aff,
                    span,
                });
                self.hlist.push(HItem::Box(LayoutBox {
                    width: total_w,
                    height: box_h,
                    depth: box_d,
                    elements: elems,
                    span,
                }));
            }
            StomachCommand::CodeBlock {
                lines,
                caption,
                line_numbers,
                span,
                ..
            } => {
                self.flush_paragraph(eqtb, fonts, hyphen);
                let is_lstlisting = caption.is_some() || line_numbers;
                let avail_w = (eqtb.dimen(DimenReg::HSIZE)
                    - self.carryover.left_margin_extra
                    - self.carryover.right_margin_extra)
                    .max(Scaled::from_pt_int(80));

                if is_lstlisting {
                    // `listings.sty` (`columns=[c]fixed`, `basewidth=0.6em`, `basicstyle=\normalfont`,
                    // `\lst@numbersep=10pt` in the left margin).
                    let class_pt = eqtb.count(CountReg::CLASS_PT);
                    let (normal_pt, normal_bls) = latex_size_pt(class_pt, LatexSize::Normal);
                    let cls_kind = eqtb.count(LAYOUT_CLASS_REG) & 0xFF;
                    let basic_sz = Scaled::from_pt_f64(normal_pt);
                    let basic_fk = if cls_kind == 3 {
                        fonts
                            .slots()
                            .iter()
                            .position(|d| d.tfm_name == "LinLibertineT-tlf-ot1")
                            .map(|id| FontKey {
                                style: FontStyle::Roman,
                                size_sp: basic_sz,
                                tfm_id: id as u16,
                                expand_permille: 0,
                            })
                            .unwrap_or_else(|| FontKey::styled(FontStyle::Roman, basic_sz))
                    } else {
                        FontKey::styled(FontStyle::Roman, basic_sz)
                    };
                    let row_bls = if cls_kind == 3 {
                        Scaled::from_pt_f64(13.0)
                    } else {
                        Scaled::from_pt_f64(normal_bls)
                    };
                    let row_h = Scaled::from_sp((row_bls.sp() as f64 * 0.72).round() as i32);
                    let row_d = row_bls - row_h;
                    let cell_w = Scaled::from_pt_f64(0.6 * normal_pt);
                    let color_rgba = eqtb.color_rgba();

                    self.push_vertical_glue(GlueSpec::fixed(Scaled::from_pt_f64(6.0)), true, span);
                    if let Some(cap_str) = caption {
                        let cap_fk = FontKey::styled(FontStyle::Bold, basic_sz);
                        let cap_box = self.text_box(&cap_str, cap_fk, color_rgba, span, fonts);
                        let mut cap_elems = Vec::new();
                        let cap_x = ((avail_w - cap_box.width).sp() / 2).max(0);
                        blit_box(&mut cap_elems, &cap_box, Scaled::from_sp(cap_x), Scaled::ZERO);
                        self.append_line_to_vlist(
                            BrokenLine {
                                width: avail_w,
                                height: cap_box.height.max(Scaled::from_pt_f64(7.5)),
                                depth: cap_box.depth.max(Scaled::from_pt_f64(2.5)),
                                left_offset: self.carryover.left_margin_extra,
                                elements: cap_elems,
                                vadjusts: Vec::new(),
                                footnotes: Vec::new(),
                                span,
                            },
                            eqtb,
                        );
                        self.carryover.pending_vitems.push(VItem::Penalty(10_000));
                        self.push_vertical_glue(
                            GlueSpec::fixed(Scaled::from_pt_f64(3.0)),
                            false,
                            span,
                        );
                        self.carryover.pending_vitems.push(VItem::Penalty(10_000));
                    }

                    let code_lines: &[String] = if lines.is_empty() {
                        &[String::new()]
                    } else {
                        &lines
                    };
                    let prev_bls = eqtb.skip(SkipReg::BASELINESKIP);
                    eqtb.set_skip(SkipReg::BASELINESKIP, GlueSpec::fixed(row_bls), false);

                    for (idx, code_ln) in code_lines.iter().enumerate() {
                        let mut row_elems = Vec::with_capacity(code_ln.len() + 2);
                        if line_numbers {
                            let ln_s = format!("{}", idx + 1);
                            let nb = self.text_box(&ln_s, basic_fk, color_rgba, span, fonts);
                            let nx = -Scaled::from_pt_f64(10.0) - nb.width;
                            blit_box(&mut row_elems, &nb, nx, Scaled::ZERO);
                        }
                        let chars: Vec<char> = code_ln.chars().collect();
                        let mut col = 0usize;
                        let mut i = 0usize;
                        while i < chars.len() {
                            let ch = chars[i];
                            if ch == ' ' {
                                col += 1;
                                i += 1;
                                continue;
                            }
                            if ch == '\t' {
                                col = (col / 8 + 1) * 8;
                                i += 1;
                                continue;
                            }
                            let is_ident = ch.is_ascii_alphanumeric() || ch == '_';
                            let j = if is_ident {
                                let mut end = i + 1;
                                while end < chars.len()
                                    && (chars[end].is_ascii_alphanumeric() || chars[end] == '_')
                                {
                                    end += 1;
                                }
                                end
                            } else {
                                i + 1
                            };
                            let tok_chars = &chars[i..j];
                            let n = tok_chars.len();
                            let mut widths = Vec::with_capacity(n);
                            for &tc in tok_chars {
                                let w = if tc == '_' {
                                    Scaled::from_pt_f64(0.5 * normal_pt)
                                } else if tc.is_ascii() {
                                    fonts.glyph(basic_fk, tc as u8).width
                                } else {
                                    Scaled::from_pt_f64(0.5 * normal_pt)
                                };
                                widths.push(w);
                            }
                            let target_sp = (n as f64) * (cell_w.sp() as f64);
                            let sum_sp: f64 = widths.iter().map(|w| w.sp() as f64).sum();
                            if target_sp > sum_sp {
                                // `listings.sty` §975 `\let\do\lst@do@noligs\verbatim@nolig@list`:
                                // a following nolig character (`` ` ``, `<`, `>`, `,`, `'`, `-`) appends
                                // `\lst@nolig` (`\kern\z@`) to the current token, adding one `\hss` slot.
                                let next_is_nolig = chars
                                    .get(j)
                                    .is_some_and(|c| matches!(c, '`' | '<' | '>' | ',' | '\'' | '-'));
                                let hss_slots = if next_is_nolig { n + 2 } else { n + 1 };
                                let gap = (target_sp - sum_sp) / (hss_slots as f64);
                                let mut cur_sp = (col as f64) * (cell_w.sp() as f64) + gap;
                                for (k, &tc) in tok_chars.iter().enumerate() {
                                    row_elems.push(LayoutElement::GlyphRun {
                                        x: Scaled::from_sp(cur_sp.round() as i32),
                                        baseline_y: Scaled::ZERO,
                                        text: tc.to_string(),
                                        font: basic_fk,
                                        width: widths[k],
                                        color_rgba,
                                        span,
                                    });
                                    cur_sp += (widths[k].sp() as f64) + gap;
                                }
                            } else {
                                let mut cur_sp = (col as f64) * (cell_w.sp() as f64)
                                    - (sum_sp - target_sp) * 0.5;
                                for (k, &tc) in tok_chars.iter().enumerate() {
                                    row_elems.push(LayoutElement::GlyphRun {
                                        x: Scaled::from_sp(cur_sp.round() as i32),
                                        baseline_y: Scaled::ZERO,
                                        text: tc.to_string(),
                                        font: basic_fk,
                                        width: widths[k],
                                        color_rgba,
                                        span,
                                    });
                                    cur_sp += widths[k].sp() as f64;
                                }
                            }
                            col += n;
                            i = j;
                        }
                        self.append_line_to_vlist(
                            BrokenLine {
                                width: avail_w,
                                height: row_h,
                                depth: row_d,
                                left_offset: self.carryover.left_margin_extra,
                                elements: row_elems,
                                vadjusts: Vec::new(),
                                footnotes: Vec::new(),
                                span,
                            },
                            eqtb,
                        );
                    }
                    eqtb.set_skip(SkipReg::BASELINESKIP, prev_bls, false);
                    self.push_vertical_glue(GlueSpec::fixed(Scaled::from_pt_f64(6.0)), true, span);
                    self.carryover.suppress_next_indent = true;
                    self.try_ship_pages(eqtb, fonts, false);
                } else {
                    self.push_vertical_glue(GlueSpec::fixed(Scaled::from_pt_f64(5.0)), true, span);
                    let tt_sz = Scaled::from_pt_f64(8.2);
                    let tt_fk = FontKey::styled(FontStyle::Typewriter, tt_sz);
                    let char_adv = fonts.glyph(tt_fk, b'a').width;
                    let row_h = Scaled::from_pt_f64(10.2);
                    let pad_top = Scaled::from_pt_f64(5.0);
                    let pad_bot = Scaled::from_pt_f64(5.0);
                    let gutter_w = Scaled::from_pt_f64(6.0);
                    let max_chars = ((avail_w - gutter_w - Scaled::from_pt_f64(4.0)).sp()
                        / char_adv.sp().max(1))
                    .max(12) as usize;

                    let mut wrapped_rows: Vec<String> = Vec::with_capacity(lines.len().max(1));
                    for code_ln in &lines {
                        let chars: Vec<char> = code_ln.chars().collect();
                        if chars.is_empty() {
                            wrapped_rows.push(String::new());
                        } else if chars.len() <= max_chars {
                            wrapped_rows.push(code_ln.clone());
                        } else {
                            let first_seg: String = chars[..max_chars].iter().collect();
                            wrapped_rows.push(first_seg);
                            let cont_cap = max_chars.saturating_sub(2).max(8);
                            let mut cur = max_chars;
                            while cur < chars.len() {
                                let end = (cur + cont_cap).min(chars.len());
                                let mut seg = String::from("  ");
                                seg.extend(&chars[cur..end]);
                                wrapped_rows.push(seg);
                                cur = end;
                            }
                        }
                    }
                    if wrapped_rows.is_empty() {
                        wrapped_rows.push(String::new());
                    }

                    let n_rows = wrapped_rows.len();
                    let box_total_h =
                        pad_top + pad_bot + Scaled::from_sp(row_h.sp() * (n_rows as i32));

                    let mut elems = Vec::with_capacity(n_rows + 1);
                    elems.push(LayoutElement::VectorGraphic {
                        x: Scaled::ZERO,
                        top_y: Scaled::ZERO,
                        width: avail_w,
                        height: box_total_h,
                        ops: vec![VectorOp::Rect {
                            x: Scaled::ZERO,
                            y: Scaled::ZERO,
                            width: avail_w,
                            height: box_total_h,
                            corner_radius: Scaled::from_pt_f64(2.2),
                            stroke_rgba: Some(0xcbd5_e1ff),
                            fill_rgba: Some(0xf8fa_fcff),
                            line_width: Scaled::from_pt_f64(0.45),
                            dash: ferritex_core::DashStyle::Solid,
                        }],
                        span,
                    });

                    for (r_idx, seg_text) in wrapped_rows.iter().enumerate() {
                        let base_y = pad_top
                            + Scaled::from_sp(row_h.sp() * (r_idx as i32))
                            + Scaled::from_pt_f64(7.2);
                        if !seg_text.is_empty() {
                            let run_w =
                                Scaled::from_sp(char_adv.sp() * (seg_text.chars().count() as i32));
                            elems.push(LayoutElement::GlyphRun {
                                x: gutter_w,
                                baseline_y: base_y,
                                text: seg_text.clone(),
                                font: tt_fk,
                                width: run_w,
                                color_rgba: 0x0f17_2aff,
                                span,
                            });
                        }
                    }

                    self.append_line_to_vlist(
                        BrokenLine {
                            width: avail_w,
                            height: Scaled::ZERO,
                            depth: box_total_h,
                            left_offset: self.carryover.left_margin_extra,
                            elements: elems,
                            vadjusts: Vec::new(),
                            footnotes: Vec::new(),
                            span,
                        },
                        eqtb,
                    );
                    self.push_vertical_glue(GlueSpec::fixed(Scaled::from_pt_f64(5.0)), true, span);
                    self.carryover.suppress_next_indent = true;
                    self.try_ship_pages(eqtb, fonts, false);
                }
            }
            StomachCommand::AlgorithmicBlock { lines, span, .. } => {
                self.flush_paragraph(eqtb, fonts, hyphen);
                let avail_w = (eqtb.dimen(DimenReg::HSIZE)
                    - self.carryover.left_margin_extra
                    - self.carryover.right_margin_extra)
                    .max(Scaled::from_pt_int(80));
                // In algpseudocode.sty, `\State \Return expr` is one numbered line (`\Return` is inline);
                // drop empty `\State` placeholders immediately preceding `\Return` (or another inline keyword)
                // and renumber sequentially.
                let is_empty_state = |l: &ferritex_vm::AlgorithmicLine| {
                    l.line_number.is_some()
                        && l.keyword_prefix.is_none()
                        && l.keyword_suffix.is_none()
                        && l.comment.is_none()
                        && l.body.segments.iter().all(|s| match s {
                            TableCellSegment::Text { text, .. } => text.trim().is_empty(),
                            TableCellSegment::Math(_) => false,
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
                let has_numbers = filtered_lines.iter().any(|l| l.line_number.is_some());
                let gutter_w = if has_numbers {
                    Scaled::from_pt_f64(16.0)
                } else {
                    Scaled::from_pt_f64(2.0)
                };
                let body_sz = Scaled::from_pt_f64(9.0);
                let num_fk = FontKey::styled(FontStyle::Roman, Scaled::from_pt_f64(7.8));
                let kw_fk = FontKey::styled(FontStyle::Bold, body_sz);
                let cmt_sz = Scaled::from_pt_f64(8.2);

                for alg_ln in &filtered_lines {
                    let mut elems = Vec::new();
                    if let Some(n) = alg_ln.line_number {
                        let ns = format!("{n}:");
                        let nb = self.text_box(&ns, num_fk, 0x4755_69ff, span, fonts);
                        let nx = (gutter_w - Scaled::from_pt_f64(3.5) - nb.width).max(Scaled::ZERO);
                        blit_box(&mut elems, &nb, nx, Scaled::ZERO);
                    }

                    // Draw subtle scope indentation guides (`1..=indent_level`)
                    for lvl in 0..(alg_ln.indent_level as i32) {
                        let gx = gutter_w
                            + Scaled::from_sp(Scaled::from_pt_f64(11.0).sp() * lvl)
                            + Scaled::from_pt_f64(2.5);
                        elems.push(LayoutElement::Rule {
                            x: gx,
                            top_y: -Scaled::from_pt_f64(8.2),
                            width: Scaled::from_pt_f64(0.4),
                            height: Scaled::from_pt_f64(11.2),
                            color_rgba: 0xcbd5_e1ff,
                            span,
                        });
                    }

                    let mut cur_x = gutter_w
                        + Scaled::from_sp(
                            Scaled::from_pt_f64(11.0).sp() * (alg_ln.indent_level as i32),
                        );
                    let mut row_h = Scaled::from_pt_f64(8.0);
                    let mut row_d = Scaled::from_pt_f64(2.8);

                    if let Some(ref pre_kw) = alg_ln.keyword_prefix {
                        let trimmed_pre = pre_kw.trim_end();
                        let kb =
                            self.text_box(trimmed_pre, kw_fk, eqtb.color_rgba(), span, fonts);
                        let space_tail = if pre_kw.ends_with(' ') {
                            fonts.space_glue(kw_fk).width
                        } else {
                            Scaled::ZERO
                        };
                        blit_box(&mut elems, &kb, cur_x, Scaled::ZERO);
                        cur_x += kb.width + space_tail;
                        row_h = row_h.max(kb.height);
                    }

                    if !alg_ln.body.segments.is_empty() {
                        let bb = self.measure_table_cell(
                            &alg_ln.body,
                            body_sz,
                            eqtb.color_rgba(),
                            fonts,
                            span,
                        );
                        row_h = row_h.max(bb.height);
                        row_d = row_d.max(bb.depth);
                        blit_box(&mut elems, &bb, cur_x, Scaled::ZERO);
                        cur_x += bb.width;
                    }

                    if let Some(ref suf_kw) = alg_ln.keyword_suffix {
                        let space_lead = if suf_kw.starts_with(' ') {
                            fonts.space_glue(kw_fk).width
                        } else {
                            Scaled::ZERO
                        };
                        cur_x += space_lead;
                        let kb = self.text_box(
                            suf_kw.trim_start(),
                            kw_fk,
                            eqtb.color_rgba(),
                            span,
                            fonts,
                        );
                        blit_box(&mut elems, &kb, cur_x, Scaled::ZERO);
                        cur_x += kb.width;
                    }

                    if let Some(ref cmt_cell) = alg_ln.comment {
                        let tri = self.make_marker_box(
                            "\u{25b7} ",
                            FontKey::styled(FontStyle::Roman, cmt_sz),
                            0x4755_69ff,
                            span,
                            fonts,
                        );
                        let cb =
                            self.measure_table_cell(cmt_cell, cmt_sz, 0x4755_69ff, fonts, span);
                        let cmt_total = tri.width + Scaled::from_pt_f64(2.0) + cb.width;
                        let cmt_x = (avail_w - cmt_total).max(cur_x + Scaled::from_pt_f64(6.0));
                        if cmt_x + cmt_total <= avail_w + Scaled::from_pt_f64(4.0) {
                            blit_box(&mut elems, &tri, cmt_x, Scaled::ZERO);
                            blit_box(
                                &mut elems,
                                &cb,
                                cmt_x + tri.width + Scaled::from_pt_f64(2.0),
                                Scaled::ZERO,
                            );
                        }
                    }

                    self.append_line_to_vlist(
                        BrokenLine {
                            width: avail_w,
                            height: row_h,
                            depth: row_d,
                            left_offset: self.carryover.left_margin_extra,
                            elements: elems,
                            vadjusts: Vec::new(),
                            footnotes: Vec::new(),
                            span,
                        },
                        eqtb,
                    );
                }
                self.carryover.suppress_next_indent = true;
            }
            StomachCommand::BeginSubfigure { width, .. } => {
                let target_w = if width.sp() > 0 {
                    width
                } else {
                    Scaled::from_sp(eqtb.dimen(DimenReg::HSIZE).sp() / 2)
                };
                let saved = self.save_vlist_context(target_w);
                self.subfig_stack.push(saved);
            }
            StomachCommand::EndSubfigure { span } => {
                self.flush_paragraph(eqtb, fonts, hyphen);
                if let Some(saved) = self.subfig_stack.pop() {
                    let sub_w = saved.width;
                    let sub_vitems = core::mem::take(&mut self.carryover.pending_vitems);
                    self.restore_vlist_context(saved);
                    let sub_box = pack_vitems_into_hbox(sub_vitems, sub_w, span);
                    self.hlist.push(HItem::Box(sub_box));
                }
            }
            StomachCommand::IncludeImage {
                asset_path,
                width,
                height,
                page_num,
                angle_milli_deg,
                memo_key,
                span,
            } => {
                let img_box = if let Some(cached) = box_memo.get(&memo_key).cloned() {
                    self.memo_hits += 1;
                    cached
                } else {
                    let b = LayoutBox {
                        width,
                        height,
                        depth: Scaled::ZERO,
                        elements: vec![LayoutElement::Image {
                            x: Scaled::ZERO,
                            top_y: -height,
                            width,
                            height,
                            asset_path,
                            page_num,
                            angle_milli_deg,
                            span,
                        }],
                        span,
                    };
                    box_memo.insert(memo_key, b.clone());
                    b
                };
                self.hlist.push(HItem::Box(img_box));
            }
            StomachCommand::TikzDiagram {
                diagram,
                evaluated_labels,
                memo_key,
                span,
            } => {
                let tikz_box = if let Some(cached) = box_memo.get(&memo_key).cloned() {
                    self.memo_hits += 1;
                    cached
                } else {
                    let mut elems = Vec::with_capacity(evaluated_labels.len() * 2 + 1);
                    elems.push(LayoutElement::VectorGraphic {
                        x: Scaled::ZERO,
                        top_y: -diagram.height,
                        width: diagram.width,
                        height: diagram.height,
                        ops: diagram.ops,
                        span,
                    });
                    let cur_fs = eqtb.font().size_sp;
                    for (lb, cell) in &evaluated_labels {
                        let scaled_fs = Scaled::from_sp(
                            ((cur_fs.sp() as i64) * (lb.font_scale_milli as i64) / 1000) as i32,
                        );
                        let cbox =
                            self.measure_table_cell(cell, scaled_fs, lb.color_rgba, fonts, span);
                        let dx = match lb.anchor {
                            TikzAnchor::Center | TikzAnchor::Above | TikzAnchor::Below => {
                                lb.x - Scaled::from_sp(cbox.width.sp() / 2)
                            }
                            TikzAnchor::Left => lb.x - cbox.width,
                            TikzAnchor::Right => lb.x,
                        };
                        let dy = match lb.anchor {
                            TikzAnchor::Above => -diagram.height + lb.y - cbox.depth,
                            TikzAnchor::Below => -diagram.height + lb.y + cbox.height,
                            _ => {
                                -diagram.height
                                    + lb.y
                                    + Scaled::from_sp((cbox.height.sp() - cbox.depth.sp()) / 2)
                            }
                        };
                        blit_box(&mut elems, &cbox, dx, dy);
                    }
                    let b = LayoutBox {
                        width: diagram.width,
                        height: diagram.height,
                        depth: Scaled::ZERO,
                        elements: elems,
                        span,
                    };
                    box_memo.insert(memo_key, b.clone());
                    b
                };
                self.hlist.push(HItem::Box(tikz_box));
            }
            StomachCommand::PdfLiteralCmd { raw, span } => {
                let b = LayoutBox {
                    width: Scaled::ZERO,
                    height: Scaled::ZERO,
                    depth: Scaled::ZERO,
                    elements: vec![LayoutElement::VectorGraphic {
                        x: Scaled::ZERO,
                        top_y: Scaled::ZERO,
                        width: Scaled::ZERO,
                        height: Scaled::ZERO,
                        ops: vec![VectorOp::RawPdfLiteral(raw)],
                        span,
                    }],
                    span,
                };
                self.hlist.push(HItem::Box(b));
            }
            StomachCommand::ColoredBox {
                fill_rgba,
                frame_rgba,
                content,
                span,
            } => {
                let pad = Scaled::from_pt_f64(3.0);
                let inner = self.measure_table_cell(
                    &content,
                    eqtb.font().size_sp,
                    eqtb.color_rgba(),
                    fonts,
                    span,
                );
                let total_w = inner.width + pad + pad;
                let box_h = inner.height + pad;
                let box_d = inner.depth + pad;
                let mut elems = Vec::with_capacity(inner.elements.len() + 2);
                let mut rect_ops = vec![VectorOp::Rect {
                    x: Scaled::ZERO,
                    y: Scaled::ZERO,
                    width: total_w,
                    height: box_h + box_d,
                    corner_radius: Scaled::ZERO,
                    stroke_rgba: frame_rgba,
                    fill_rgba: Some(fill_rgba),
                    line_width: Scaled::from_pt_f64(0.5),
                    dash: ferritex_core::DashStyle::Solid,
                }];
                elems.push(LayoutElement::VectorGraphic {
                    x: Scaled::ZERO,
                    top_y: -box_h,
                    width: total_w,
                    height: box_h + box_d,
                    ops: core::mem::take(&mut rect_ops),
                    span,
                });
                blit_box(&mut elems, &inner, pad, Scaled::ZERO);
                self.hlist.push(HItem::Box(LayoutBox {
                    width: total_w,
                    height: box_h,
                    depth: box_d,
                    elements: elems,
                    span,
                }));
            }
            StomachCommand::StartLink {
                target,
                border_rgba,
                span,
            } => {
                if self.active_link.is_none() {
                    if matches!(target, LinkTarget::ExternalUrl(_))
                        && !self.hlist.is_empty()
                        && !matches!(self.hlist.last(), Some(HItem::Glue { .. }))
                    {
                        self.hlist.push(HItem::Penalty { penalty: 25 });
                    }
                    let outer_hlist = core::mem::take(&mut self.hlist);
                    self.active_link = Some((target, border_rgba, span, outer_hlist));
                }
            }
            StomachCommand::EndLink => {
                if let Some((target, border_rgba, span, outer_hlist)) = self.active_link.take() {
                    let link_items = core::mem::replace(&mut self.hlist, outer_hlist);
                    push_breakable_link_hitems(
                        &mut self.hlist,
                        link_items,
                        target,
                        border_rgba,
                        span,
                    );
                }
            }
            StomachCommand::AnchorDest { name } => {
                self.emit_destination(name);
            }
            StomachCommand::BookmarkOutline { level, title, dest } => {
                self.pending_outlines.push(OutlineEntry {
                    level,
                    title,
                    dest,
                    page_index: 0,
                });
            }
            StomachCommand::SetColumns {
                columns,
                spanning_header,
            } => {
                self.flush_paragraph(eqtb, fonts, hyphen);
                if self.carryover.has_boxes_on_page || !self.carryover.col1_vitems.is_empty() {
                    self.force_ship_current_page(eqtb, fonts);
                }
                self.carryover.active_column = 0;
                self.in_spanning_header = columns >= 2 && spanning_header;
            }
            StomachCommand::EndSpanningHeader => {
                self.flush_paragraph(eqtb, fonts, hyphen);
                self.in_spanning_header = false;
                // latex.ltx \@topnewpage: the header's \vbox ends with \vskip -\dbltextfloatsep and
                // is placed like a top float followed by \dbltextfloatsep, so nothing is added
                // between the header (with its own trailing glue) and the columns.
                let hdr_items = core::mem::take(&mut self.carryover.pending_vitems);
                // The columns start fresh: their first line gets \topskip.
                self.carryover.has_boxes_on_page = false;
                self.carryover.prev_depth = Scaled::ZERO;
                self.carryover.top_spanning_height += vlist_natural_height(&hdr_items);
                self.carryover.top_spanning_vitems.extend(hdr_items);
                self.recompute_carryover_totals();
                self.inject_top_floats_at_column_start(eqtb);
            }
            StomachCommand::ColumnBreak => {
                self.flush_paragraph(eqtb, fonts, hyphen);
                self.carryover.pending_vitems.push(VItem::Penalty(-10_000));
                self.try_ship_pages(eqtb, fonts, true);
            }
            StomachCommand::SetCentering(c) => {
                self.flush_paragraph(eqtb, fonts, hyphen);
                self.carryover.centering = c;
            }
            StomachCommand::BeginBox { kind, spec, .. } => {
                // tex.web §1083 `begin_box`: `push_nest` with an empty list (and, for an
                // \hbox, space factor 1000).
                let saved_space_factor = eqtb.count(CountReg::SPACE_FACTOR);
                let frame = if kind == BoxKind::H {
                    OpenLayoutBox {
                        kind,
                        spec,
                        saved_hlist: core::mem::take(&mut self.hlist),
                        saved_vlist: None,
                        saved_space_factor,
                    }
                } else {
                    let saved = self.save_vlist_context(eqtb.dimen(DimenReg::HSIZE));
                    // Paragraphs inside a vbox are indented as usual.
                    self.carryover.suppress_next_indent = false;
                    OpenLayoutBox {
                        kind,
                        spec,
                        saved_hlist: Vec::new(),
                        saved_vlist: Some(saved),
                        saved_space_factor,
                    }
                };
                set_space_factor(eqtb, 1000);
                self.box_stack.push(frame);
            }
            StomachCommand::EndBox {
                context,
                outer_hmode,
                span,
            } => {
                if let Some(b) = self.finish_open_box(eqtb, fonts, hyphen, span) {
                    self.dispose_box(b, context, outer_hmode, eqtb, fonts, span);
                }
            }
            StomachCommand::PlaceBox {
                data,
                context,
                outer_hmode,
                span,
                ..
            } => {
                // The register's dimensions win (`\wd0=0pt` before `\box0` is common).
                let elements = data
                    .material
                    .as_ref()
                    .and_then(|m| m.list.downcast_ref::<LayoutBox>())
                    .map(|lb| lb.elements.clone())
                    .unwrap_or_default();
                let b = BuiltBox {
                    layout: LayoutBox {
                        width: data.width,
                        height: data.height,
                        depth: data.depth,
                        elements,
                        span,
                    },
                    is_vbox: data.is_vbox,
                    text: data.plain_text.clone(),
                };
                self.dispose_box(b, context, outer_hmode, eqtb, fonts, span);
            }
        }
    }

    /// TeX's "main memory size" for typeset material: a paragraph or list that never ends
    /// (`\def\a{x\a}\a`) stops the run like TeX's overflow instead of growing without bound.
    #[inline]
    fn check_memory(&self, vm: &mut TexVm<'_>) {
        let used = self.hlist.len() + self.char_run.len() + self.carryover.pending_vitems.len();
        let cap = vm.limits().main_memory;
        if used > cap {
            vm.capacity_exceeded("main memory size", cap);
        }
    }

    #[inline]
    fn in_hbox(&self) -> bool {
        self.box_stack.last().is_some_and(|b| b.kind == BoxKind::H)
    }

    /// Close the innermost open box and pack its list (tex.web §1086 `package`).
    fn finish_open_box(
        &mut self,
        eqtb: &mut Eqtb,
        fonts: &FontSystem,
        hyphen: &HyphenationDict,
        span: SourceSpan,
    ) -> Option<BuiltBox> {
        if self.box_stack.last()?.kind != BoxKind::H {
            // §1085: the `}` of a vbox ends its paragraph (`end_graf`).
            self.flush_paragraph(eqtb, fonts, hyphen);
        }
        let frame = self.box_stack.pop()?;
        set_space_factor(eqtb, frame.saved_space_factor);
        Some(match frame.saved_vlist {
            None => {
                let items = core::mem::replace(&mut self.hlist, frame.saved_hlist);
                hpack(items, frame.spec, span)
            }
            Some(saved) => {
                let vitems = core::mem::take(&mut self.carryover.pending_vitems);
                self.restore_vlist_context(saved);
                vpack(vitems, frame.spec, frame.kind == BoxKind::Vtop, span)
            }
        })
    }

    /// Drop every open box (end of input inside a box, or a run stopped by a fatal error).
    fn abandon_open_boxes(&mut self) {
        self.char_run.clear();
        while let Some(frame) = self.box_stack.pop() {
            match frame.saved_vlist {
                None => self.hlist = frame.saved_hlist,
                Some(saved) => {
                    self.carryover.pending_vitems.clear();
                    self.restore_vlist_context(saved);
                }
            }
        }
    }

    /// tex.web §1075 `box_end`: store the box in a register or append it to the current list.
    fn dispose_box(
        &mut self,
        b: BuiltBox,
        context: BoxContext,
        outer_hmode: bool,
        eqtb: &mut Eqtb,
        fonts: &FontSystem,
        span: SourceSpan,
    ) {
        let (down, right) = match context {
            BoxContext::SetBox { reg, global } => {
                let fingerprint = det_hash128(&b.layout);
                let data = BoxRegData {
                    is_vbox: b.is_vbox,
                    width: b.layout.width,
                    height: b.layout.height,
                    depth: b.layout.depth,
                    tokens: Vec::new(),
                    plain_text: b.text,
                    material: Some(BoxMaterial {
                        fingerprint,
                        list: Arc::new(b.layout),
                    }),
                };
                eqtb.set_box_reg(reg as usize, Some(Arc::new(data)), global);
                return;
            }
            BoxContext::Discard => return,
            BoxContext::Append => (Scaled::ZERO, Scaled::ZERO),
            BoxContext::Shift(s) => (s, Scaled::ZERO),
            BoxContext::MoveRight(s) => (Scaled::ZERO, s),
        };
        let lb = b.layout;
        if outer_hmode || self.in_hbox() || !self.hlist.is_empty() {
            // §1076: in horizontal mode the box goes into the list, shifted down by `down`;
            // the list sees height `h - down` and depth `d + down` (§653).
            let mut elements = Vec::with_capacity(lb.elements.len());
            blit_box(&mut elements, &lb, Scaled::ZERO, down);
            self.hlist.push(HItem::Box(LayoutBox {
                width: lb.width,
                height: lb.height - down,
                depth: lb.depth + down,
                elements,
                span,
            }));
            set_space_factor(eqtb, 1000);
        } else {
            // §1076: in vertical mode the box is appended with interline glue (§679).
            let line = BrokenLine {
                width: lb.width,
                height: lb.height,
                depth: lb.depth,
                left_offset: right,
                elements: lb.elements,
                vadjusts: Vec::new(),
                footnotes: Vec::new(),
                span,
            };
            self.append_line_to_vlist(line, eqtb);
            self.try_ship_pages(eqtb, fonts, false);
        }
    }

    fn layout_alignment_table(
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

    fn measure_table_cell(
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

    /// Add a character to the current ligature/kern run (tex.web §1034). A character outside
    /// the font's 7-bit range (an accented letter from Unicode input) stands for TeX's
    /// `\accent` construction: it is set on its own, without ligatures or kerns.
    /// tex.web §1113: after a character or ligature, a kern of its italic correction
    /// (explicit, so it ends a word for hyphenation).
    fn push_italic_correction(&mut self, fonts: &FontSystem) {
        if let Some(HItem::Glyph {
            font,
            tfm_code,
            ch,
            lig,
            ..
        }) = self.hlist.last()
        {
            // An accented letter set from Unicode has the base letter's correction.
            let code = if ch.is_ascii() || lig.is_some() {
                Some(*tfm_code)
            } else {
                unicode_accent_base_ascii(*ch)
            };
            let italic = code.map_or(Scaled::ZERO, |c| fonts.glyph(*font, c).italic);
            self.hlist.push(HItem::Kern {
                width: italic,
                explicit: true,
            });
        }
    }

    fn try_compose_combining_char(
        &mut self,
        comb: char,
        font: FontKey,
        color_rgba: u32,
        span: SourceSpan,
        eqtb: &mut Eqtb,
        fonts: &FontSystem,
    ) -> bool {
        if let Some(last_pc) = self.char_run.last().map(|pc| (pc.code as char, pc.color_rgba, pc.span)) {
            if let Some(composed) = compose_combining_accent(last_pc.0, comb) {
                let run_font = self.char_run_font;
                self.char_run.pop();
                self.flush_char_run(fonts);
                self.hlist.push(isolated_glyph(
                    composed,
                    run_font,
                    last_pc.1,
                    last_pc.2.merge(span),
                    fonts,
                ));
                set_space_factor(eqtb, 1000);
                return true;
            }
        }
        if let Some(HItem::Glyph {
            ch: prev_ch,
            font: prev_fk,
            color_rgba: prev_col,
            span: prev_sp,
            lig: None,
            ..
        }) = self.hlist.last().cloned()
        {
            if let Some(composed) = compose_combining_accent(prev_ch, comb) {
                self.hlist.pop();
                self.hlist.push(isolated_glyph(
                    composed,
                    prev_fk,
                    prev_col,
                    prev_sp.merge(span),
                    fonts,
                ));
                set_space_factor(eqtb, 1000);
                return true;
            }
        }
        let _ = (font, color_rgba);
        false
    }

    fn push_char_with_lig_kern(
        &mut self,
        ch: char,
        font: FontKey,
        color_rgba: u32,
        span: SourceSpan,
        fonts: &FontSystem,
    ) {
        // Non-ASCII characters, and characters in the math fonts (text symbols taken from
        // cmsy/cmmi as \ensuremath does), are set on their own with their font's slot.
        if !ch.is_ascii()
            || matches!(font.style, FontStyle::MathSymbol | FontStyle::MathItalic | FontStyle::MathExtension)
            || fonts.slot_tfm_name(font.tfm_id).starts_with("tc")
        {
            self.flush_char_run(fonts);
            self.hlist.push(isolated_glyph(ch, font, color_rgba, span, fonts));
            return;
        }
        if self.char_run.first().is_some_and(|c| c.color_rgba != color_rgba) || self.char_run_font != font {
            self.flush_char_run(fonts);
        }
        self.char_run_font = font;
        self.char_run.push(PendingChar {
            code: ch as u8,
            color_rgba,
            span,
        });
    }

    /// End the current ligature/kern run: its characters go into the list with the
    /// ligatures, kerns and discretionaries TeX's main loop makes (§1034–§1040).
    fn flush_char_run(&mut self, fonts: &FontSystem) {
        if self.char_run.is_empty() {
            return;
        }
        let run = core::mem::take(&mut self.char_run);
        let font = self.char_run_font;
        let codes: Vec<u8> = run.iter().map(|c| c.code).collect();
        let nodes = ligkern::main_loop(
            fonts.tfm_for_key(font),
            font.size_sp,
            &codes,
            ligkern::hyphen_char(font, fonts),
            !self.in_hbox(),
        );
        ligkern::lk_to_hitems(nodes, font, fonts, &mut self.hlist, &|i| {
            let c = &run[i.min(run.len() - 1)];
            (c.color_rgba, c.span)
        });
        // Keep the buffer's allocation for the next run.
        self.char_run = run;
        self.char_run.clear();
    }

    fn make_marker_box(
        &self,
        text: &str,
        font: FontKey,
        color_rgba: u32,
        span: SourceSpan,
        fonts: &FontSystem,
    ) -> LayoutBox {
        let mut w = Scaled::ZERO;
        let mut h = Scaled::ZERO;
        let mut d = Scaled::ZERO;
        for ch in text.chars() {
            let gm = if (ch as u32) <= 127 {
                fonts.glyph(font, ch as u8)
            } else {
                ferritex_fonts::GlyphMetrics {
                    width: Scaled::from_sp(((font.size_sp.sp() as f64) * 0.5) as i32),
                    height: Scaled::from_sp(((font.size_sp.sp() as f64) * 0.65) as i32),
                    depth: Scaled::ZERO,
                    italic: Scaled::ZERO,
                }
            };
            w += gm.width;
            h = h.max(gm.height);
            d = d.max(gm.depth);
        }
        LayoutBox {
            width: w,
            height: h,
            depth: d,
            elements: vec![LayoutElement::GlyphRun {
                x: Scaled::ZERO,
                baseline_y: Scaled::ZERO,
                text: text.to_string(),
                font,
                width: w,
                color_rgba,
                span,
            }],
            span,
        }
    }

    #[allow(clippy::too_many_arguments)]
    /// `\section` & co. as article.cls's `\@startsection` (`outline`: add a bookmark).
    #[allow(clippy::too_many_arguments)]
    fn layout_section_heading(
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

    /// LaTeX's `\addvspace`: after glue of nonzero natural width keep the larger of the two
    /// (`\@xaddvskip`), else add the glue.
    fn addvspace(&mut self, spec: GlueSpec, span: SourceSpan) {
        if let Some(VItem::Glue { spec: last, .. }) = self.carryover.pending_vitems.last() {
            if last.width.sp() > 0 {
                if spec.width > last.width {
                    let last = *last;
                    self.carryover.pending_vitems.pop();
                    self.carryover.natural_height -= last.width;
                    self.push_vertical_glue(spec, true, span);
                }
                return;
            }
        }
        self.push_vertical_glue(spec, true, span);
    }

    /// article.cls's one-column abstract: `\small`, `\begin{center}{\bfseries
    /// \abstractname\vspace{-.5em}\vspace{\z@}}\end{center}`, then a `quotation` (margins
    /// `\leftmargini` on both sides, first lines indented by `\listparindent` = 1.5em).
    fn begin_standard_abstract(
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
    fn begin_theorem_like(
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
    fn end_theorem_like(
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

    /// article.cls's `\@maketitle`: `\null\vskip 2em`, a `center` environment with
    /// `{\LARGE title\par}\vskip 1.5em`, the authors in `\large` tabulars (`\and` between
    /// them: `\hskip 1em plus .17fil`), `\vskip 1em{\large date}`, then `\vskip 1.5em`.
    #[allow(clippy::too_many_arguments)]
    fn layout_maketitle(
        &mut self,
        title: &str,
        author: &str,
        date: &str,
        eqtb: &mut Eqtb,
        fonts: &FontSystem,
        hyphen: &HyphenationDict,
        span: SourceSpan,
    ) {
        let class_pt = eqtb.count(CountReg::CLASS_PT);
        let pt = Scaled::from_pt_f64;
        let cls_kind = eqtb.count(LAYOUT_CLASS_REG) & 0xFF;
        if cls_kind == 5 {
            // amsart.cls \@maketitle (measured from pdflatex):
            // 25pt top glue, 10pt Bold UPPERCASE centered title, 20pt glue,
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
            if !title.trim().is_empty() {
                self.typeset_standalone_block(
                    &title.trim().to_uppercase(),
                    FontKey::styled(FontStyle::Bold, pt(normal_pt)),
                    pt(normal_bls),
                    true,
                    eqtb,
                    fonts,
                    hyphen,
                    span,
                );
            }
            let mut names: Vec<String> = Vec::new();
            for col in author.split('\u{1F}') {
                for row in col.split('\n') {
                    if let Some(aff) = row.strip_prefix('\u{1E}') {
                        let t = aff.trim();
                        if !t.is_empty()
                            && !self
                                .carryover
                                .deferred_end_addresses
                                .iter()
                                .any(|existing| existing == t)
                        {
                            self.carryover.deferred_end_addresses.push(t.to_string());
                        }
                    } else {
                        let t = row.trim();
                        if !t.is_empty() {
                            names.push(t.to_uppercase());
                        }
                    }
                }
            }
            if !names.is_empty() {
                self.push_vertical_glue(GlueSpec::fixed(pt(20.0)), false, span);
                let auth_line = match names.len() {
                    1 => names[0].clone(),
                    2 => format!("{} AND {}", names[0], names[1]),
                    n => format!("{}, AND {}", names[..n - 1].join(", "), names[n - 1]),
                };
                self.typeset_standalone_block(
                    &auth_line,
                    FontKey::styled(FontStyle::Roman, pt(8.0)),
                    pt(10.0),
                    true,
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
            if !title.trim().is_empty() {
                self.typeset_standalone_block(
                    title.trim(),
                    FontKey::styled(FontStyle::Bold, pt(14.4)),
                    pt(17.28),
                    true,
                    eqtb,
                    fonts,
                    hyphen,
                    span,
                );
            }
            let mut names: Vec<String> = Vec::new();
            let mut insts: Vec<String> = Vec::new();
            for col in author.split('\u{1F}') {
                for row in col.split('\n') {
                    if let Some(aff) = row.strip_prefix('\u{1E}') {
                        let t = aff.trim();
                        if !t.is_empty() {
                            insts.push(t.to_string());
                        }
                    } else {
                        let t = row.trim();
                        if !t.is_empty() {
                            names.push(t.to_string());
                        }
                    }
                }
            }
            if !names.is_empty() {
                self.push_vertical_glue(GlueSpec::fixed(pt(22.76)), false, span);
                self.typeset_standalone_block(
                    &names.join(" \u{00B7} "),
                    FontKey::styled(FontStyle::Roman, pt(10.0)),
                    pt(12.0),
                    true,
                    eqtb,
                    fonts,
                    hyphen,
                    span,
                );
            }
            if !insts.is_empty() {
                self.push_vertical_glue(GlueSpec::fixed(pt(10.0)), false, span);
                for inst in &insts {
                    self.typeset_standalone_block(
                        inst,
                        FontKey::styled(FontStyle::Roman, pt(9.0)),
                        pt(11.0),
                        true,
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

        if !title.trim().is_empty() {
            self.typeset_standalone_block(
                title.trim(),
                FontKey::styled(FontStyle::Roman, pt(title_pt)),
                pt(title_bls),
                true,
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
        let color = eqtb.color_rgba();
        let mut columns: Vec<(Scaled, Vec<(LayoutBox, Scaled, Scaled)>)> = Vec::new();
        for col in author.split('\u{1F}') {
            let mut rows = Vec::new();
            let mut w = Scaled::ZERO;
            for row in col.split('\n') {
                let (key, text) = match row.strip_prefix('\u{1E}') {
                    Some(aff) => (large_it, aff.trim()),
                    None => (large_key, row.trim()),
                };
                let b = self.text_box(text, key, color, span, fonts);
                w = w.max(b.width);
                let (h, d) = (b.height.max(strut_h), b.depth.max(strut_d));
                rows.push((b, h, d));
            }
            if rows.iter().all(|r| r.0.width.sp() == 0) && col.trim().is_empty() {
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
        if standard || !date.trim().is_empty() {
            self.push_vertical_glue(GlueSpec::fixed(em_f(1.0)), false, span);
            if !date.trim().is_empty() {
                self.typeset_standalone_block(
                    date.trim(),
                    large_key,
                    pt(normal_bls),
                    true,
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

    /// `text` set in an `\\hbox` at natural width (ligatures and kerns as in paragraphs).
    fn text_box(&self, text: &str, font: FontKey, color: u32, span: SourceSpan, fonts: &FontSystem) -> LayoutBox {
        let mut items = Vec::new();
        typeset_text_hitems(&mut items, text, font, color, span, fonts, false, None);
        pack_hitems_natural(items, span)
    }

    fn typeset_standalone_block(
        &mut self,
        text: &str,
        font: FontKey,
        baselineskip: Scaled,
        centered: bool,
        eqtb: &mut Eqtb,
        fonts: &FontSystem,
        hyphen: &HyphenationDict,
        span: SourceSpan,
    ) {
        let saved_font = eqtb.font();
        let saved_bs = eqtb.skip(SkipReg::BASELINESKIP);
        let saved_center = self.carryover.centering;
        let saved_noind = self.carryover.suppress_next_indent;

        eqtb.set_font(font, false);
        eqtb.set_skip(SkipReg::BASELINESKIP, GlueSpec::fixed(baselineskip), false);
        self.carryover.centering = centered;
        self.carryover.suppress_next_indent = true;

        for ch in text.chars() {
            if ch == ' ' {
                self.flush_char_run(fonts);
                let g = fonts.space_glue(font);
                self.hlist.push(HItem::Glue { spec: g, span });
            } else if ch == '\u{2003}' {
                // \quad
                self.flush_char_run(fonts);
                self.hlist.push(HItem::Kern {
                    width: fonts.em_quad(font),
                    explicit: true,
                });
            } else if ch == '\n' {
                // \\ : end the line here.
                self.flush_char_run(fonts);
                self.hlist.push(HItem::Glue { spec: GlueSpec::hfil(), span });
                self.hlist.push(HItem::Penalty { penalty: -10_000 });
            } else {
                self.push_char_with_lig_kern(ch, font, eqtb.color_rgba(), span, fonts);
            }
        }
        self.flush_paragraph(eqtb, fonts, hyphen);

        self.carryover.centering = saved_center;
        self.carryover.suppress_next_indent = saved_noind;
        eqtb.set_font(saved_font, false);
        eqtb.set_skip(SkipReg::BASELINESKIP, saved_bs, false);
    }

    fn flush_paragraph(
        &mut self,
        eqtb: &mut Eqtb,
        fonts: &FontSystem,
        hyphen: &HyphenationDict,
    ) {
        self.flush_char_run(fonts);
        if self.in_hbox() {
            // TeX's `\par` does nothing in restricted horizontal mode (tex.web §1094).
            return;
        }
        // The next paragraph starts with space factor 1000 (§1091).
        set_space_factor(eqtb, 1000);
        if self.hlist.is_empty() {
            return;
        }
        let indent = if self.carryover.suppress_next_indent || self.carryover.centering {
            Scaled::ZERO
        } else {
            eqtb.dimen(DimenReg::PARINDENT)
        };
        self.carryover.suppress_next_indent = false;

        // Text after a display continues the paragraph (§1200): no new \parskip.
        let resumed = core::mem::take(&mut self.carryover.resumed_after_display);
        let parskip = eqtb.skip(SkipReg::PARSKIP);
        if !resumed
            && self.carryover.has_boxes_on_page
            && (parskip.width.sp() != 0 || parskip.stretch.sp() != 0)
        {
            self.push_vertical_glue(parskip, true, SourceSpan::default());
        }

        let params = ParagraphParams {
            hsize: eqtb.dimen(DimenReg::HSIZE),
            // \leftskip, \rightskip and \hangindent are applied by the line breaker itself.
            left_margin: self.carryover.left_margin_extra,
            right_margin: self.carryover.right_margin_extra,
            first_line_indent: indent,
            pretolerance: eqtb.count(CountReg::PRETOLERANCE),
            tolerance: eqtb.count(CountReg::TOLERANCE),
            emergency_stretch: eqtb.dimen(DimenReg::EMERGENCY_STRETCH),
            line_penalty: eqtb.count(CountReg::LINE_PENALTY),
            hyphen_penalty: eqtb.count(CountReg::HYPHEN_PENALTY),
            left_hyphen_min: eqtb.count(CountReg::LEFT_HYPHEN_MIN).max(1) as usize,
            right_hyphen_min: eqtb.count(CountReg::RIGHT_HYPHEN_MIN).max(1) as usize,
            centered: self.carryover.centering,
            protrude_chars: eqtb.count(CountReg::PDF_PROTRUDE_CHARS) > 0,
            adjust_spacing: eqtb.count(CountReg::PDF_ADJUST_SPACING) > 0,
            expand_stretch_milli: eqtb.count(CountReg::FONT_EXPAND_STRETCH).max(0),
            expand_shrink_milli: eqtb.count(CountReg::FONT_EXPAND_SHRINK).max(0),
            expand_step_milli: eqtb.count(CountReg::FONT_EXPAND_STEP).max(1),
            ..ParagraphParams::default()
        }
        .with_eqtb_extras(eqtb);
        // TeX resets \hangindent and \hangafter after each paragraph (§1070).
        if params.hang_indent.sp() != 0 {
            eqtb.set_dimen(DimenReg::HANG_INDENT, Scaled::ZERO, false);
        }
        if params.hang_after != 1 {
            eqtb.set_count(CountReg::HANG_AFTER, 1, false);
        }

        let items = core::mem::take(&mut self.hlist);
        let lines = break_paragraph_with_eqtb(&items, &params, Some(hyphen), Some(fonts), Some(eqtb));
        let num_lines = lines.len();

        for (idx, mut line) in lines.into_iter().enumerate() {
            // tex.web §889: every line is an \hbox to the line width; seen from the vertical
            // list it spans \hsize together with its shift.
            line.width = params.hsize - line.left_offset;
            let vadjusts = core::mem::take(&mut line.vadjusts);
            self.append_line_to_vlist(line, eqtb);
            for (g, star, sp) in vadjusts {
                self.push_vertical_glue(g, !star, sp);
            }
            if num_lines >= 2 && idx == 0 {
                self.carryover
                    .pending_vitems
                    .push(VItem::Penalty(eqtb.count(CountReg::CLUB_PENALTY)));
            } else if num_lines >= 2 && idx + 2 == num_lines {
                self.carryover
                    .pending_vitems
                    .push(VItem::Penalty(eqtb.count(CountReg::WIDOW_PENALTY)));
            }
        }

        if eqtb.count(CountReg::ITEM_DEPTH) == 0 && self.carryover.right_margin_extra.sp() == 0 {
            self.carryover.left_margin_extra = Scaled::ZERO;
        }

        self.try_ship_pages(eqtb, fonts, false);
    }

    /// A displayed formula interrupting (or starting) a paragraph: tex.web §1145–§1146 (the
    /// paragraph so far becomes lines; `\predisplaysize` from its last line) and §1199–§1205
    /// (placement, skips, equation numbers), or amsmath's multi-row displays.
    #[allow(clippy::too_many_arguments)]
    fn display_math(
        &mut self,
        rows: &[ferritex_vm::DisplayRow],
        kind: ferritex_vm::DisplayKind,
        from_bracket: bool,
        env: &ferritex_vm::MathEnv,
        color_rgba: u32,
        span: SourceSpan,
        eqtb: &mut Eqtb,
        fonts: &FontSystem,
        hyphen: &HyphenationDict,
    ) {
        let hsize = eqtb.dimen(DimenReg::HSIZE);
        let s = self.carryover.left_margin_extra;
        let z = hsize - s - self.carryover.right_margin_extra;
        let quad = fonts.em_quad(eqtb.font());
        let mut pre_display_size = Scaled::from_sp(-0x3FFF_FFFF);
        let resumed = core::mem::take(&mut self.carryover.resumed_after_display);
        let suppressed = self.carryover.suppress_next_indent;
        let makebox = from_bracket && !env.amsmath;
        if self.hlist.is_empty() && resumed {
            // Right after another display TeX is in the paragraph that display resumed
            // (§1200), still empty: `$$` adds nothing and p = -max_dimen (§1145).
        } else if self.hlist.is_empty() && suppressed && !makebox {
            // `$$` in vertical mode starts a paragraph (\parskip, §1091); after `\noindent`,
            // or a heading whose \everypar removes the indentation, it is empty and adds no
            // line (§1145).
            self.carryover.suppress_next_indent = false;
            let parskip = eqtb.skip(SkipReg::PARSKIP);
            if self.carryover.has_boxes_on_page && parskip != GlueSpec::ZERO {
                self.push_vertical_glue(parskip, true, span);
            }
        } else if self.hlist.is_empty() {
            // Otherwise that paragraph holds the indentation (§1090, §1145); LaTeX's `\[`
            // without amsmath adds `\nointerlineskip\makebox[.6\linewidth]{}` instead.
            let indent = if suppressed || self.carryover.centering {
                Scaled::ZERO
            } else {
                eqtb.dimen(DimenReg::PARINDENT)
            };
            self.carryover.suppress_next_indent = false;
            let parskip = eqtb.skip(SkipReg::PARSKIP);
            if self.carryover.has_boxes_on_page && parskip != GlueSpec::ZERO {
                self.push_vertical_glue(parskip, true, span);
            }
            if makebox {
                self.carryover.prev_depth = IGNORE_DEPTH;
            }
            let wide = if makebox {
                Scaled::xn_over_d(z.sp(), 6, 10)
            } else {
                Scaled::ZERO
            };
            self.append_line_to_vlist(
                BrokenLine {
                    width: hsize,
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
            pre_display_size = s + indent + wide + quad + quad;
        } else {
            self.flush_paragraph(eqtb, fonts, hyphen);
            // §1146: the end of the last visible item of the paragraph's last line, plus 2em.
            let last = self.carryover.pending_vitems.iter().rev().find_map(|v| match v {
                VItem::Line(l) => Some(l),
                _ => None,
            });
            if let Some(l) = last {
                let mut right = Scaled::ZERO;
                for el in &l.elements {
                    let r = match el {
                        LayoutElement::GlyphRun { x, width, .. }
                        | LayoutElement::Rule { x, width, .. }
                        | LayoutElement::Image { x, width, .. }
                        | LayoutElement::VectorGraphic { x, width, .. } => *x + *width,
                        _ => Scaled::ZERO,
                    };
                    right = right.max(r);
                }
                pre_display_size = l.left_offset + right + quad + quad;
            }
        }
        let dc = DisplayContext {
            pre_display_size,
            display_width: z,
            display_indent: s,
            above_skip: eqtb.skip(SkipReg::ABOVE_DISPLAY_SKIP),
            below_skip: eqtb.skip(SkipReg::BELOW_DISPLAY_SKIP),
            above_short_skip: eqtb.skip(SkipReg::ABOVE_DISPLAY_SHORT_SKIP),
            below_short_skip: eqtb.skip(SkipReg::BELOW_DISPLAY_SHORT_SKIP),
            baselineskip: eqtb.skip(SkipReg::BASELINESKIP).width,
            pre_display_penalty: eqtb.count(CountReg::PREDISPLAY_PENALTY),
            post_display_penalty: eqtb.count(CountReg::POSTDISPLAY_PENALTY),
            tag_font: FontKey::styled(FontStyle::Roman, eqtb.font().size_sp),
        };
        for piece in layout_display(rows, kind, env, &dc, color_rgba, fonts, span) {
            match piece {
                DisplayPiece::Penalty(p) => self.carryover.pending_vitems.push(VItem::Penalty(p)),
                DisplayPiece::Glue(g) => self.push_vertical_glue(g, true, span),
                DisplayPiece::Line {
                    elements,
                    height,
                    depth,
                    spacing,
                } => {
                    if let DisplaySpacing::Spread { jot, first } = spacing {
                        // amsmath's `\openup\jot` interline glue (and `\@display@init`'s
                        // correction before the first row).
                        if self.carryover.prev_depth != IGNORE_DEPTH && self.carryover.has_boxes_on_page {
                            let bs = eqtb.skip(SkipReg::BASELINESKIP);
                            let ls = eqtb.skip(SkipReg::LINESKIP);
                            let lsl = eqtb.dimen(DimenReg::LINESKIP_LIMIT);
                            let gap = bs.width + jot - self.carryover.prev_depth - height;
                            let mut g = if gap >= lsl + jot {
                                GlueSpec { width: gap, ..bs }
                            } else {
                                GlueSpec {
                                    width: ls.width + jot,
                                    ..ls
                                }
                            };
                            if first {
                                g.width -= jot;
                            }
                            self.push_vertical_glue(g, true, span);
                            self.carryover.prev_depth = IGNORE_DEPTH;
                        }
                    }
                    self.append_line_to_vlist(
                        BrokenLine {
                            width: hsize,
                            height,
                            depth,
                            left_offset: Scaled::ZERO,
                            elements,
                            vadjusts: Vec::new(),
                            footnotes: Vec::new(),
                            span,
                        },
                        eqtb,
                    );
                }
            }
        }
        self.carryover.suppress_next_indent = true;
        self.try_ship_pages(eqtb, fonts, false);
        self.carryover.resumed_after_display = true;
    }

    fn append_line_to_vlist(&mut self, line: BrokenLine, eqtb: &mut Eqtb) {
        // A line on the vertical list ends the paragraph a display resumed.
        self.carryover.resumed_after_display = false;
        if self.carryover.prev_depth == IGNORE_DEPTH {
            // tex.web §679: no interline glue after a rule (or at the start of a vbox).
        } else if self.carryover.has_boxes_on_page {
            let bs = eqtb.skip(SkipReg::BASELINESKIP);
            let lineskip_limit = eqtb.dimen(DimenReg::LINESKIP_LIMIT);
            let gap = bs.width - self.carryover.prev_depth - line.height;
            let interline_glue = if gap >= lineskip_limit {
                GlueSpec { width: gap, ..bs }
            } else {
                eqtb.skip(SkipReg::LINESKIP)
            };
            self.push_vertical_glue(interline_glue, true, line.span);
        } else if self.box_stack.is_empty() {
            let topskip = eqtb.skip(SkipReg::TOPSKIP).width;
            let top_adj = (topskip - line.height).max(Scaled::ZERO);
            if top_adj.sp() > 0 {
                self.push_vertical_glue(GlueSpec::fixed(top_adj), false, line.span);
            }
        }

        let line_total = line.height + line.depth;
        self.carryover.prev_depth = line.depth;
        eqtb.set_dimen(DimenReg::PREV_DEPTH, line.depth, false);
        self.carryover.natural_height += line_total;
        self.carryover.has_boxes_on_page = true;
        self.carryover.pending_vitems.push(VItem::Line(line));
    }

    fn push_vertical_glue(&mut self, spec: GlueSpec, discardable: bool, span: SourceSpan) {
        if !self.carryover.has_boxes_on_page && discardable {
            return;
        }
        self.carryover.natural_height += spec.width;
        if spec.stretch_order == GlueOrder::Normal {
            self.carryover.total_stretch += spec.stretch;
        }
        if spec.shrink_order == GlueOrder::Normal {
            self.carryover.total_shrink += spec.shrink;
        }
        self.carryover.pending_vitems.push(VItem::Glue {
            spec,
            discardable,
            span,
        });
    }

    fn save_vlist_context(&mut self, width: Scaled) -> SavedVListContext {
        let saved = SavedVListContext {
            hlist: core::mem::take(&mut self.hlist),
            vitems: core::mem::take(&mut self.carryover.pending_vitems),
            natural_height: self.carryover.natural_height,
            total_stretch: self.carryover.total_stretch,
            total_shrink: self.carryover.total_shrink,
            prev_depth: self.carryover.prev_depth,
            has_boxes_on_page: self.carryover.has_boxes_on_page,
            centering: self.carryover.centering,
            suppress_next_indent: self.carryover.suppress_next_indent,
            resumed_after_display: self.carryover.resumed_after_display,
            col_top_float_height: self.carryover.col_top_float_height,
            col_top_float_items_len: self.carryover.col_top_float_items_len,
            width,
        };
        self.carryover.resumed_after_display = false;
        self.carryover.natural_height = Scaled::ZERO;
        self.carryover.total_stretch = Scaled::ZERO;
        self.carryover.total_shrink = Scaled::ZERO;
        self.carryover.prev_depth = Scaled::ZERO;
        self.carryover.has_boxes_on_page = false;
        self.carryover.centering = false;
        self.carryover.suppress_next_indent = true;
        self.carryover.col_top_float_height = Scaled::ZERO;
        self.carryover.col_top_float_items_len = 0;
        saved
    }

    fn restore_vlist_context(&mut self, saved: SavedVListContext) {
        self.hlist = saved.hlist;
        self.carryover.pending_vitems = saved.vitems;
        self.carryover.natural_height = saved.natural_height;
        self.carryover.total_stretch = saved.total_stretch;
        self.carryover.total_shrink = saved.total_shrink;
        self.carryover.prev_depth = saved.prev_depth;
        self.carryover.has_boxes_on_page = saved.has_boxes_on_page;
        self.carryover.centering = saved.centering;
        self.carryover.suppress_next_indent = saved.suppress_next_indent;
        self.carryover.resumed_after_display = saved.resumed_after_display;
        self.carryover.col_top_float_height = saved.col_top_float_height;
        self.carryover.col_top_float_items_len = saved.col_top_float_items_len;
    }

    fn emit_destination(&mut self, name: String) {
        let dest_el = LayoutElement::Destination {
            name,
            x: Scaled::ZERO,
            top_y: -Scaled::from_pt_int(10),
        };
        if !self.hlist.is_empty() {
            self.hlist.push(HItem::Box(LayoutBox {
                width: Scaled::ZERO,
                height: Scaled::ZERO,
                depth: Scaled::ZERO,
                elements: vec![dest_el],
                span: SourceSpan::default(),
            }));
        } else if let Some(VItem::Line(last_line)) = self
            .carryover
            .pending_vitems
            .iter_mut()
            .rev()
            .find(|v| matches!(v, VItem::Line(_)))
        {
            last_line.elements.push(dest_el);
        } else {
            self.carryover.pending_vitems.push(VItem::Line(BrokenLine {
                width: Scaled::ZERO,
                height: Scaled::ZERO,
                depth: Scaled::ZERO,
                left_offset: Scaled::ZERO,
                elements: vec![dest_el],
                vadjusts: Vec::new(),
                footnotes: Vec::new(),
                span: SourceSpan::default(),
            }));
        }
    }

    fn inline_vitems_footnote_height(&self) -> Scaled {
        let mut h = Scaled::ZERO;
        let mut has_fn = !self.carryover.pending_footnotes.is_empty();
        for it in &self.carryover.pending_vitems {
            if let VItem::Line(l) = it {
                if !l.footnotes.is_empty() {
                    if !has_fn {
                        h += Scaled::from_pt_f64(12.0);
                        has_fn = true;
                    }
                    for fl in &l.footnotes {
                        h += (fl.height + fl.depth).max(Scaled::from_pt_f64(9.6));
                    }
                }
            }
        }
        h
    }

    fn available_col_vsize(&self, eqtb: &Eqtb) -> Scaled {
        let base_vsize = eqtb.dimen(DimenReg::VSIZE);
        let bottom_fl_h: Scaled = self
            .carryover
            .pending_bottom_floats
            .iter()
            .fold(Scaled::ZERO, |a, f| a + f.natural_height);
        (base_vsize
            - self.carryover.top_spanning_height
            - self.carryover.footnote_height
            - bottom_fl_h)
            .max(Scaled::from_pt_int(72))
    }

    fn enqueue_or_place_float(
        &mut self,
        spec_str: &str,
        spanning: bool,
        mut vitems: Vec<VItem>,
        float_h: Scaled,
        eqtb: &Eqtb,
    ) {
        let is_twocol = eqtb.count(CountReg::COLUMN_COUNT) >= 2;
        let vsize = eqtb.dimen(DimenReg::VSIZE);
        let cls_kind = eqtb.count(LAYOUT_CLASS_REG) & 0xFF;
        let (top_frac, dbl_top_frac) = match cls_kind {
            1 => (0.90, 0.80),
            2 => (0.90, 0.90),
            3 => (0.97, 0.97),
            _ => (0.70, 0.72),
        };
        let (floatsep, textfloatsep, intextsep) = class_float_seps(cls_kind, eqtb.count(CountReg::CLASS_PT));
        let placement = if spec_str.contains('H') || spec_str.contains('h') {
            FloatPlacement::Here
        } else if spec_str.contains('b') {
            FloatPlacement::Bottom
        } else if spec_str.contains('p') {
            FloatPlacement::Page
        } else {
            FloatPlacement::Top
        };

        if spanning && is_twocol {
            if self.carryover.active_column == 0
                && !self.carryover.has_boxes_on_page
                && self.carryover.pending_spanning_floats.is_empty()
                && self.carryover.top_spanning_height + float_h
                    <= Scaled::from_sp(((vsize.sp() as f64) * dbl_top_frac) as i32)
            {
                vitems.push(VItem::Glue {
                    spec: textfloatsep,
                    discardable: false,
                    span: SourceSpan::default(),
                });
                let added = vlist_natural_height(&vitems);
                self.carryover.top_spanning_height += added;
                self.carryover.top_spanning_vitems.extend(vitems);
            } else {
                self.carryover.pending_spanning_floats.push(DeferredFloat {
                    placement: FloatPlacement::Top,
                    spanning: true,
                    vitems,
                    natural_height: float_h,
                });
            }
            return;
        }

        let avail = self.available_col_vsize(eqtb);
        match placement {
            FloatPlacement::Here => {
                let sep_h = if self.carryover.has_boxes_on_page {
                    intextsep.width + intextsep.width
                } else {
                    intextsep.width
                };
                if self.carryover.natural_height + float_h + sep_h - self.carryover.total_shrink - intextsep.shrink <= avail
                    || !self.carryover.has_boxes_on_page
                {
                    if self.carryover.has_boxes_on_page {
                        self.carryover.pending_vitems.push(VItem::Glue {
                            spec: intextsep,
                            discardable: false,
                            span: SourceSpan::default(),
                        });
                    }
                    self.carryover.pending_vitems.extend(vitems);
                    self.carryover.pending_vitems.push(VItem::Glue {
                        spec: intextsep,
                        discardable: false,
                        span: SourceSpan::default(),
                    });
                    self.recompute_carryover_totals();
                } else {
                    self.carryover.pending_top_floats.push(DeferredFloat {
                        placement: FloatPlacement::Top,
                        spanning: false,
                        vitems,
                        natural_height: float_h,
                    });
                }
            }
            FloatPlacement::Top => {
                // LaTeX \@tryfcolumn / \@addtocurcol: in BOTH one-column and two-column mode, a
                // `[t]` float splices into the top area of the current column when no earlier
                // `[t]` float is waiting, `\topfraction` is respected, and the column still fits.
                let max_top_h = Scaled::from_sp(((avail.sp() as f64) * top_frac) as i32);
                let has_prev_top = self.carryover.col_top_float_items_len > 0;
                let extra_sep = if has_prev_top { floatsep } else { textfloatsep };
                let new_top_h = if has_prev_top {
                    self.carryover.col_top_float_height + floatsep.width + float_h
                } else {
                    float_h
                };
                let fits_top_frac = new_top_h <= max_top_h
                    || (!self.carryover.has_boxes_on_page && !has_prev_top && float_h <= avail);
                let fits_col = self.carryover.natural_height + float_h + extra_sep.width
                    - self.carryover.total_shrink
                    - extra_sep.shrink
                    <= avail
                    || (!self.carryover.has_boxes_on_page && !has_prev_top);

                if self.carryover.pending_top_floats.is_empty() && fits_top_frac && fits_col {
                    if has_prev_top {
                        let ins_pos = self
                            .carryover
                            .col_top_float_items_len
                            .saturating_sub(1)
                            .min(self.carryover.pending_vitems.len());
                        let mut ins = Vec::with_capacity(vitems.len() + 2);
                        ins.push(VItem::Glue {
                            spec: floatsep,
                            discardable: false,
                            span: SourceSpan::default(),
                        });
                        ins.extend(vitems);
                        let delta_len = ins.len();
                        self.carryover.pending_vitems.splice(ins_pos..ins_pos, ins);
                        self.carryover.col_top_float_items_len += delta_len;
                        self.carryover.col_top_float_height = new_top_h;
                    } else {
                        // Drop initial \topskip adjustment glue above the first text line if present:
                        // textfloatsep now separates the top float from that text line.
                        if self.carryover.pending_vitems.len() >= 2
                            && matches!(
                                self.carryover.pending_vitems[0],
                                VItem::Glue {
                                    discardable: false,
                                    ..
                                }
                            )
                            && matches!(self.carryover.pending_vitems[1], VItem::Line(_))
                        {
                            self.carryover.pending_vitems.remove(0);
                        }
                        let mut ins = vitems;
                        ins.push(VItem::Glue {
                            spec: textfloatsep,
                            discardable: false,
                            span: SourceSpan::default(),
                        });
                        let prefix_len = ins.len();
                        ins.append(&mut self.carryover.pending_vitems);
                        self.carryover.pending_vitems = ins;
                        self.carryover.col_top_float_items_len = prefix_len;
                        self.carryover.col_top_float_height = float_h;
                    }
                    self.recompute_carryover_totals();
                } else {
                    self.carryover.pending_top_floats.push(DeferredFloat {
                        placement: FloatPlacement::Top,
                        spanning: false,
                        vitems,
                        natural_height: float_h,
                    });
                }
            }
            FloatPlacement::Bottom | FloatPlacement::Page => {
                // LaTeX \@addtocurcol: a `[b]` float attaches to the current column only if
                // no earlier `[b]` float is deferred, `\bottomfraction` is respected, and the
                // already-contributed column height still has room for it; otherwise it defers
                // to a subsequent column instead of retroactively splitting earlier paragraphs.
                let bot_frac = match cls_kind {
                    1 => 0.40,
                    2 => 0.90,
                    3 => 0.97,
                    _ => 0.30,
                };
                let full_col_avail = (vsize
                    - self.carryover.top_spanning_height
                    - self.carryover.footnote_height)
                    .max(Scaled::from_pt_int(72));
                let max_bot_h = Scaled::from_sp(((full_col_avail.sp() as f64) * bot_frac) as i32);
                let cur_bot_h: Scaled = self
                    .carryover
                    .pending_bottom_floats
                    .iter()
                    .fold(Scaled::ZERO, |a, f| a + f.natural_height);
                let extra_sep = if self.carryover.pending_bottom_floats.is_empty() {
                    textfloatsep
                } else {
                    floatsep
                };
                let fits_bot_frac = cur_bot_h + float_h <= max_bot_h
                    || (cur_bot_h.sp() == 0 && !self.carryover.has_boxes_on_page && float_h <= full_col_avail);
                let fits_col = self.carryover.natural_height + float_h + extra_sep.width
                    - self.carryover.total_shrink
                    - extra_sep.shrink
                    <= avail;
                if self.carryover.deferred_bottom_floats.is_empty() && fits_bot_frac && fits_col {
                    self.carryover.pending_bottom_floats.push(DeferredFloat {
                        placement,
                        spanning: false,
                        vitems,
                        natural_height: float_h,
                    });
                } else {
                    self.carryover.deferred_bottom_floats.push(DeferredFloat {
                        placement,
                        spanning: false,
                        vitems,
                        natural_height: float_h,
                    });
                }
            }
        }
    }

    /// Place deferred spanning floats (when starting column 0 of a new page) and deferred `[t]`
    /// floats at the top of the newly started column, even when `pending_vitems` already carries
    /// split lines from the previous column/page.
    fn inject_top_floats_at_column_start(&mut self, eqtb: &Eqtb) {
        let cls_kind = eqtb.count(LAYOUT_CLASS_REG) & 0xFF;
        let (top_frac, dbl_top_frac) = match cls_kind {
            1 => (0.90, 0.80),
            2 => (0.90, 0.90),
            3 => (0.97, 0.97),
            _ => (0.70, 0.72),
        };
        let (floatsep, textfloatsep, _) = class_float_seps(cls_kind, eqtb.count(CountReg::CLASS_PT));

        if self.carryover.active_column == 0 && !self.carryover.pending_spanning_floats.is_empty() {
            let vsize = eqtb.dimen(DimenReg::VSIZE);
            let max_span_h = Scaled::from_sp(((vsize.sp() as f64) * dbl_top_frac) as i32);
            while let Some(front) = self.carryover.pending_spanning_floats.first() {
                if self.carryover.top_spanning_height + front.natural_height <= max_span_h
                    || self.carryover.top_spanning_height.sp() == 0
                {
                    let mut fl = self.carryover.pending_spanning_floats.remove(0);
                    fl.vitems.push(VItem::Glue {
                        spec: textfloatsep,
                        discardable: false,
                        span: SourceSpan::default(),
                    });
                    self.carryover.top_spanning_height += vlist_natural_height(&fl.vitems);
                    self.carryover.top_spanning_vitems.extend(fl.vitems);
                    if self.carryover.top_spanning_height >= max_span_h {
                        break;
                    }
                } else {
                    break;
                }
            }
        }

        if self.carryover.col_top_float_items_len == 0 && !self.carryover.pending_top_floats.is_empty() {
            let avail = self.available_col_vsize(eqtb);
            let max_top_h = Scaled::from_sp(((avail.sp() as f64) * top_frac) as i32);
            let mut prefix = Vec::new();
            let mut used = Scaled::ZERO;
            let mut count = 0usize;
            while let Some(front) = self.carryover.pending_top_floats.first() {
                let sep_before = if count > 0 { floatsep.width } else { Scaled::ZERO };
                if used + sep_before + front.natural_height <= max_top_h || count == 0 {
                    let fl = self.carryover.pending_top_floats.remove(0);
                    if count > 0 {
                        prefix.push(VItem::Glue {
                            spec: floatsep,
                            discardable: false,
                            span: SourceSpan::default(),
                        });
                        used += floatsep.width;
                    }
                    used += fl.natural_height;
                    prefix.extend(fl.vitems);
                    count += 1;
                    if used >= max_top_h {
                        break;
                    }
                } else {
                    break;
                }
            }
            if !prefix.is_empty() {
                if self.carryover.pending_vitems.len() >= 2
                    && matches!(
                        self.carryover.pending_vitems[0],
                        VItem::Glue {
                            discardable: false,
                            ..
                        }
                    )
                    && matches!(self.carryover.pending_vitems[1], VItem::Line(_))
                {
                    self.carryover.pending_vitems.remove(0);
                }
                prefix.push(VItem::Glue {
                    spec: textfloatsep,
                    discardable: false,
                    span: SourceSpan::default(),
                });
                let prefix_len = prefix.len();
                prefix.append(&mut self.carryover.pending_vitems);
                self.carryover.pending_vitems = prefix;
                self.carryover.col_top_float_height = used;
                self.carryover.col_top_float_items_len = prefix_len;
                self.recompute_carryover_totals();
            }
        }

        if !self.carryover.deferred_bottom_floats.is_empty() {
            let bot_frac = match cls_kind {
                1 => 0.40,
                2 => 0.90,
                3 => 0.97,
                _ => 0.30,
            };
            let full_col_avail = (eqtb.dimen(DimenReg::VSIZE)
                - self.carryover.top_spanning_height
                - self.carryover.footnote_height)
                .max(Scaled::from_pt_int(72));
            let max_bot_h = Scaled::from_sp(((full_col_avail.sp() as f64) * bot_frac) as i32);
            let mut cur_bot_h: Scaled = self
                .carryover
                .pending_bottom_floats
                .iter()
                .fold(Scaled::ZERO, |a, f| a + f.natural_height);
            while let Some(front) = self.carryover.deferred_bottom_floats.first() {
                let extra_sep = if self.carryover.pending_bottom_floats.is_empty() {
                    textfloatsep
                } else {
                    floatsep
                };
                let avail_now = self.available_col_vsize(eqtb);
                let fits_frac = cur_bot_h + front.natural_height <= max_bot_h || cur_bot_h.sp() == 0;
                let fits_col = self.carryover.natural_height + front.natural_height + extra_sep.width
                    - self.carryover.total_shrink
                    - extra_sep.shrink
                    <= avail_now;
                if fits_frac && fits_col {
                    let bf = self.carryover.deferred_bottom_floats.remove(0);
                    cur_bot_h += bf.natural_height;
                    self.carryover.pending_bottom_floats.push(bf);
                } else {
                    break;
                }
            }
        }
    }

    fn force_ship_current_page(&mut self, eqtb: &mut Eqtb, fonts: &FontSystem) {
        let is_twocol = eqtb.count(CountReg::COLUMN_COUNT) >= 2;
        let cur = core::mem::take(&mut self.carryover.pending_vitems);
        self.carryover.col_top_float_height = Scaled::ZERO;
        self.carryover.col_top_float_items_len = 0;
        if is_twocol && self.carryover.active_column == 1 {
            let col1 = core::mem::take(&mut self.carryover.col1_vitems);
            self.ship_assembled_page(col1, Some(cur), eqtb, fonts);
        } else if is_twocol {
            self.carryover.col1_footnotes = core::mem::take(&mut self.carryover.pending_footnotes);
            self.carryover.col1_footnote_height = self.carryover.footnote_height;
            self.carryover.footnote_height = Scaled::ZERO;
            self.ship_assembled_page(cur, Some(Vec::new()), eqtb, fonts);
        } else {
            self.ship_assembled_page(cur, None, eqtb, fonts);
        }
        self.carryover.active_column = 0;
        self.recompute_carryover_totals();
    }

    fn try_ship_pages(&mut self, eqtb: &mut Eqtb, fonts: &FontSystem, force_break: bool) {
        if !self.subfig_stack.is_empty()
            || !self.float_stack.is_empty()
            || self.in_spanning_header
            || !self.box_stack.is_empty()
        {
            return;
        }
        let is_twocol = eqtb.count(CountReg::COLUMN_COUNT) >= 2;

        loop {
            if self.carryover.pending_vitems.is_empty() {
                break;
            }
            let effective_vsize = self.available_col_vsize(eqtb);

            let forced_pos = self
                .carryover
                .pending_vitems
                .iter()
                .position(|v| matches!(v, VItem::Penalty(p) if *p <= -10_000));

            if let Some(f_idx) = forced_pos {
                let col_items: Vec<VItem> = self.carryover.pending_vitems.drain(..=f_idx).collect();
                self.complete_column_or_page(col_items, is_twocol, eqtb, fonts);
                if !force_break {
                    continue;
                } else {
                    break;
                }
            }

            let inline_fn_h = self.inline_vitems_footnote_height();
            if self.carryover.natural_height + inline_fn_h - self.carryover.total_shrink <= effective_vsize {
                break;
            }

            let break_idx = find_best_page_break(
                &self.carryover.pending_vitems,
                effective_vsize,
                eqtb.dimen(DimenReg::MAX_DEPTH),
                !self.carryover.pending_footnotes.is_empty(),
            );
            let col_items: Vec<VItem> = self.carryover.pending_vitems.drain(..break_idx).collect();
            // TeX discards glue and penalties at the top of a page (§1000) — except glue a
            // \vspace* protected — and puts \topskip glue above the first box (§1001).
            while let Some(first) = self.carryover.pending_vitems.first() {
                match first {
                    VItem::Glue {
                        discardable: true, ..
                    }
                    | VItem::Penalty(_) => {
                        self.carryover.pending_vitems.remove(0);
                    }
                    _ => break,
                }
            }
            if let Some(VItem::Line(l)) = self.carryover.pending_vitems.first() {
                let top = (eqtb.skip(SkipReg::TOPSKIP).width - l.height).max(Scaled::ZERO);
                if top.sp() > 0 {
                    self.carryover
                        .pending_vitems
                        .insert(0, VItem::Glue { spec: GlueSpec::fixed(top), discardable: false, span: l.span });
                }
            }
            self.complete_column_or_page(col_items, is_twocol, eqtb, fonts);
        }
    }

    fn complete_column_or_page(
        &mut self,
        mut col_items: Vec<VItem>,
        is_twocol: bool,
        eqtb: &mut Eqtb,
        fonts: &FontSystem,
    ) {
        let cls_kind = eqtb.count(LAYOUT_CLASS_REG) & 0xFF;
        let (floatsep, textfloatsep, _) = class_float_seps(cls_kind, eqtb.count(CountReg::CLASS_PT));
        self.carryover.col_top_float_height = Scaled::ZERO;
        self.carryover.col_top_float_items_len = 0;
        // Attach any `[b]` bottom floats destined for this column
        if !self.carryover.pending_bottom_floats.is_empty() {
            let bfloats = core::mem::take(&mut self.carryover.pending_bottom_floats);
            col_items.push(VItem::Glue {
                spec: textfloatsep,
                discardable: false,
                span: SourceSpan::default(),
            });
            for (idx, bf) in bfloats.into_iter().enumerate() {
                if idx > 0 {
                    col_items.push(VItem::Glue {
                        spec: floatsep,
                        discardable: false,
                        span: SourceSpan::default(),
                    });
                }
                col_items.extend(bf.vitems);
            }
        }

        if is_twocol && self.carryover.active_column == 0 {
            let mut col1_fn = core::mem::take(&mut self.carryover.pending_footnotes);
            extract_vitem_footnotes(&mut col_items, &mut col1_fn);
            self.carryover.col1_footnote_height = footnote_block_height(&col1_fn);
            self.carryover.col1_footnotes = col1_fn;
            self.carryover.col1_vitems = col_items;
            self.carryover.footnote_height = Scaled::ZERO;
            self.carryover.active_column = 1;
            self.recompute_carryover_totals();
            self.inject_top_floats_at_column_start(eqtb);
        } else if is_twocol {
            let col1 = core::mem::take(&mut self.carryover.col1_vitems);
            self.ship_assembled_page(col1, Some(col_items), eqtb, fonts);
            self.carryover.active_column = 0;
            self.recompute_carryover_totals();
            self.inject_top_floats_at_column_start(eqtb);
        } else {
            self.ship_assembled_page(col_items, None, eqtb, fonts);
            self.recompute_carryover_totals();
            self.inject_top_floats_at_column_start(eqtb);
        }
    }

    fn finish_document(
        &mut self,
        eqtb: &mut Eqtb,
        fonts: &FontSystem,
        hyphen: &HyphenationDict,
    ) {
        self.abandon_open_boxes();
        self.flush_paragraph(eqtb, fonts, hyphen);
        if !self.carryover.deferred_end_addresses.is_empty() {
            let addrs = core::mem::take(&mut self.carryover.deferred_end_addresses);
            self.push_vertical_glue(
                GlueSpec::new(
                    Scaled::from_pt_f64(7.0),
                    Scaled::from_pt_f64(7.0),
                    Scaled::ZERO,
                ),
                true,
                SourceSpan::default(),
            );
            let saved_fk = eqtb.font();
            let saved_bs = eqtb.skip(SkipReg::BASELINESKIP);
            let saved_left = self.carryover.left_margin_extra;
            let saved_right = self.carryover.right_margin_extra;
            self.carryover.left_margin_extra = Scaled::ZERO;
            self.carryover.right_margin_extra = Scaled::ZERO;
            let addr_fk = FontKey::styled(FontStyle::Roman, Scaled::from_pt_f64(8.0));
            eqtb.set_font(addr_fk, false);
            eqtb.set_skip(
                SkipReg::BASELINESKIP,
                GlueSpec::fixed(Scaled::from_pt_f64(9.5)),
                false,
            );
            for addr in addrs {
                self.carryover.suppress_next_indent = false;
                typeset_text_hitems(
                    &mut self.hlist,
                    &addr.to_uppercase(),
                    addr_fk,
                    eqtb.color_rgba(),
                    SourceSpan::default(),
                    fonts,
                    true,
                    Some(&*eqtb),
                );
                self.flush_paragraph(eqtb, fonts, hyphen);
            }
            self.carryover.left_margin_extra = saved_left;
            self.carryover.right_margin_extra = saved_right;
            eqtb.set_font(saved_fk, false);
            eqtb.set_skip(SkipReg::BASELINESKIP, saved_bs, false);
            self.try_ship_pages(eqtb, fonts, false);
        }
        let is_twocol = eqtb.count(CountReg::COLUMN_COUNT) >= 2;
        let cls_kind = eqtb.count(LAYOUT_CLASS_REG) & 0xFF;
        let (floatsep, textfloatsep, _) = class_float_seps(cls_kind, eqtb.count(CountReg::CLASS_PT));

        // Flush any remaining deferred spanning, `[t]`, or deferred `[b]` floats into final columns/pages (bounded guard).
        // Keep active `[b]` bottom floats attached to the bottom of the final column below `\vfil`.
        let mut float_flush_guard = 0usize;
        while (!self.carryover.pending_spanning_floats.is_empty()
            || !self.carryover.pending_top_floats.is_empty()
            || !self.carryover.deferred_bottom_floats.is_empty())
            && float_flush_guard < 16
        {
            float_flush_guard += 1;
            if !self.carryover.pending_spanning_floats.is_empty() {
                if self.carryover.active_column != 0
                    || self.carryover.has_boxes_on_page
                    || !self.carryover.col1_vitems.is_empty()
                {
                    if !self.carryover.pending_bottom_floats.is_empty() {
                        let bfloats = core::mem::take(&mut self.carryover.pending_bottom_floats);
                        self.carryover.pending_vitems.push(VItem::Glue {
                            spec: GlueSpec::hfil(),
                            discardable: false,
                            span: SourceSpan::default(),
                        });
                        for (idx, bf) in bfloats.into_iter().enumerate() {
                            if idx > 0 {
                                self.carryover.pending_vitems.push(VItem::Glue {
                                    spec: floatsep,
                                    discardable: false,
                                    span: SourceSpan::default(),
                                });
                            }
                            self.carryover.pending_vitems.extend(bf.vitems);
                        }
                    }
                    self.force_ship_current_page(eqtb, fonts);
                }
                self.inject_top_floats_at_column_start(eqtb);
                if !self.carryover.pending_spanning_floats.is_empty()
                    && !self.carryover.top_spanning_vitems.is_empty()
                {
                    self.force_ship_current_page(eqtb, fonts);
                    self.inject_top_floats_at_column_start(eqtb);
                }
            }
            if !self.carryover.deferred_bottom_floats.is_empty() {
                // Advance to a fresh column/page so deferred `[b]` floats land in the next column.
                let cur_col = core::mem::take(&mut self.carryover.pending_vitems);
                if !cur_col.is_empty() || !self.carryover.pending_bottom_floats.is_empty() {
                    let mut col_with_fil = cur_col;
                    col_with_fil.push(VItem::Glue {
                        spec: GlueSpec::hfil(),
                        discardable: false,
                        span: SourceSpan::default(),
                    });
                    self.complete_column_or_page(col_with_fil, is_twocol, eqtb, fonts);
                }
                for dbf in core::mem::take(&mut self.carryover.deferred_bottom_floats) {
                    self.carryover.pending_bottom_floats.push(dbf);
                }
            }
            for tf in core::mem::take(&mut self.carryover.pending_top_floats) {
                self.carryover.pending_vitems.extend(tf.vitems);
                self.carryover.pending_vitems.push(VItem::Glue {
                    spec: floatsep,
                    discardable: false,
                    span: SourceSpan::default(),
                });
            }
            self.recompute_carryover_totals();
            self.try_ship_pages(eqtb, fonts, false);
        }

        let bfloats = core::mem::take(&mut self.carryover.pending_bottom_floats);
        let has_remaining = self.carryover.has_boxes_on_page
            || !self.carryover.pending_vitems.is_empty()
            || !self.carryover.col1_vitems.is_empty()
            || !self.carryover.top_spanning_vitems.is_empty()
            || !self.carryover.pending_footnotes.is_empty()
            || !self.carryover.col1_footnotes.is_empty()
            || !bfloats.is_empty();

        if has_remaining {
            let mut rem = core::mem::take(&mut self.carryover.pending_vitems);
            let has_visible = rem
                .iter()
                .any(|v| matches!(v, VItem::Line(_) | VItem::Rule { .. }))
                || !self.carryover.col1_vitems.is_empty()
                || !self.carryover.top_spanning_vitems.is_empty()
                || !self.carryover.pending_footnotes.is_empty()
                || !self.carryover.col1_footnotes.is_empty()
                || !bfloats.is_empty();

            if has_visible {
                // \end{document} is \clearpage, whose \newpage ends the column with \vfil; any `[b]`
                // bottom floats sit below \vfil at the bottom of the column.
                rem.push(VItem::Glue {
                    spec: GlueSpec::hfil(),
                    discardable: false,
                    span: SourceSpan::default(),
                });
                if !bfloats.is_empty() {
                    rem.push(VItem::Glue {
                        spec: textfloatsep,
                        discardable: false,
                        span: SourceSpan::default(),
                    });
                    for (idx, bf) in bfloats.into_iter().enumerate() {
                        if idx > 0 {
                            rem.push(VItem::Glue {
                                spec: floatsep,
                                discardable: false,
                                span: SourceSpan::default(),
                            });
                        }
                        rem.extend(bf.vitems);
                    }
                }
                self.carryover.col_top_float_height = Scaled::ZERO;
                self.carryover.col_top_float_items_len = 0;
                if is_twocol {
                    if self.carryover.active_column == 1 {
                        let col1 = core::mem::take(&mut self.carryover.col1_vitems);
                        self.ship_assembled_page(col1, Some(rem), eqtb, fonts);
                    } else {
                        self.carryover.col1_footnotes =
                            core::mem::take(&mut self.carryover.pending_footnotes);
                        self.carryover.col1_footnote_height = self.carryover.footnote_height;
                        self.carryover.footnote_height = Scaled::ZERO;
                        self.ship_assembled_page(rem, Some(Vec::new()), eqtb, fonts);
                    }
                    self.carryover.active_column = 0;
                } else {
                    self.ship_assembled_page(rem, None, eqtb, fonts);
                }
            }
            self.recompute_carryover_totals();
        }
    }

    fn recompute_carryover_totals(&mut self) {
        let mut h = Scaled::ZERO;
        let mut st = Scaled::ZERO;
        let mut sh = Scaled::ZERO;
        let mut prev_d = Scaled::ZERO;
        let mut has_boxes = false;

        for item in &self.carryover.pending_vitems {
            match item {
                VItem::Line(line) => {
                    if line.height.sp() > 0 || line.depth.sp() > 0 {
                        h += line.height + line.depth;
                        prev_d = line.depth;
                        has_boxes = true;
                    }
                }
                VItem::Rule { height, .. } => {
                    h += *height;
                    prev_d = Scaled::ZERO;
                    has_boxes = true;
                }
                VItem::Glue { spec, .. } => {
                    h += spec.width;
                    if spec.stretch_order == GlueOrder::Normal {
                        st += spec.stretch;
                    }
                    if spec.shrink_order == GlueOrder::Normal {
                        sh += spec.shrink;
                    }
                }
                VItem::Penalty(_) => {}
            }
        }
        self.carryover.natural_height = h;
        self.carryover.total_stretch = st;
        self.carryover.total_shrink = sh;
        self.carryover.prev_depth = prev_d;
        self.carryover.has_boxes_on_page = has_boxes;
    }

    fn ship_assembled_page(
        &mut self,
        mut col1_items: Vec<VItem>,
        col2_items_opt: Option<Vec<VItem>>,
        eqtb: &mut Eqtb,
        fonts: &FontSystem,
    ) {
        let page_w = eqtb.dimen(DimenReg::PDF_PAGE_WIDTH);
        let page_h = eqtb.dimen(DimenReg::PDF_PAGE_HEIGHT);
        let hoffset = eqtb.dimen(DimenReg::HOFFSET);
        let voffset = eqtb.dimen(DimenReg::VOFFSET);
        let col_w = eqtb.dimen(DimenReg::HSIZE);
        let full_tw = eqtb.dimen(DimenReg::FULL_TEXTWIDTH).max(col_w);
        let col_sep = eqtb.dimen(DimenReg::COLUMN_SEP);
        let col_sep_rule = eqtb.dimen(DimenReg::COLUMN_SEP_RULE);
        let vsize = eqtb.dimen(DimenReg::VSIZE);
        let flush_bottom = eqtb.count(CountReg::FLUSH_BOTTOM) != 0;
        let display_num = eqtb.count(CountReg::PAGE_NO);

        let mut elements: Vec<LayoutElement> = Vec::with_capacity(col1_items.len() * 4 + 32);

        // 1. Render full-width top spanning header / `figure*` / `table*` items if present
        let span_items = core::mem::take(&mut self.carryover.top_spanning_vitems);
        let span_h = self.carryover.top_spanning_height;
        self.carryover.top_spanning_height = Scaled::ZERO;

        let mut col_top_y = voffset;
        if !span_items.is_empty() {
            col_top_y = render_vitems_at(&mut elements, span_items, hoffset, voffset, span_h, false);
        }

        let col_avail_vsize = (vsize - (col_top_y - voffset)).max(Scaled::from_pt_int(72));

        if let Some(mut col2_items) = col2_items_opt {
            // Two-column page!
            let mut col1_fn = core::mem::take(&mut self.carryover.col1_footnotes);
            extract_vitem_footnotes(&mut col1_items, &mut col1_fn);
            let col1_fn_h = footnote_block_height(&col1_fn);
            self.carryover.col1_footnote_height = Scaled::ZERO;

            let mut col2_fn = core::mem::take(&mut self.carryover.pending_footnotes);
            extract_vitem_footnotes(&mut col2_items, &mut col2_fn);
            let col2_fn_h = footnote_block_height(&col2_fn);
            self.carryover.footnote_height = Scaled::ZERO;

            let c1_end_y = render_vitems_at(
                &mut elements,
                col1_items,
                hoffset,
                col_top_y,
                (col_avail_vsize - col1_fn_h).max(Scaled::from_pt_int(48)),
                flush_bottom,
            );
            render_column_footnotes(
                &mut elements,
                col1_fn,
                hoffset,
                col_top_y + col_avail_vsize - col1_fn_h,
                c1_end_y,
                Scaled::from_pt_f64(96.0),
            );

            let col2_x = hoffset + col_w + col_sep;
            let c2_end_y = render_vitems_at(
                &mut elements,
                col2_items,
                col2_x,
                col_top_y,
                (col_avail_vsize - col2_fn_h).max(Scaled::from_pt_int(48)),
                flush_bottom,
            );
            render_column_footnotes(
                &mut elements,
                col2_fn,
                col2_x,
                col_top_y + col_avail_vsize - col2_fn_h,
                c2_end_y,
                Scaled::from_pt_f64(96.0),
            );

            if col_sep_rule.sp() > 0 {
                let rule_h = (c1_end_y.max(c2_end_y) - col_top_y).max(Scaled::ZERO);
                if rule_h.sp() > 0 {
                    elements.push(LayoutElement::Rule {
                        x: hoffset + col_w + Scaled::from_sp((col_sep.sp() - col_sep_rule.sp()) / 2),
                        top_y: col_top_y,
                        width: col_sep_rule,
                        height: rule_h,
                        color_rgba: 0x9ca3_afff,
                        span: SourceSpan::default(),
                    });
                }
            }
        } else {
            // Single-column page!
            let mut footnotes = core::mem::take(&mut self.carryover.pending_footnotes);
            extract_vitem_footnotes(&mut col1_items, &mut footnotes);
            let fn_reserved = footnote_block_height(&footnotes);
            self.carryover.footnote_height = Scaled::ZERO;

            let end_y = render_vitems_at(
                &mut elements,
                col1_items,
                hoffset,
                col_top_y,
                (col_avail_vsize - fn_reserved).max(Scaled::from_pt_int(72)),
                flush_bottom,
            );
            render_column_footnotes(
                &mut elements,
                footnotes,
                hoffset,
                voffset + vsize - fn_reserved,
                end_y,
                Scaled::from_pt_f64(144.54),
            );
        }

        // Running page number: IEEEtran puts page numbers in the header (pages 1+), revtex4-2 puts
        // page numbers in the header on pages 2+ (`\thispagestyle{titlepage}` on page 1), acmart
        // `[nonacm]` suppresses page numbers, and standard classes center the page number in the footer.
        let cls_flags = eqtb.count(LAYOUT_CLASS_REG);
        let cls_kind = cls_flags & 0xFF;
        let nonacm = (cls_flags & 512) != 0;
        let pg_str = display_num.to_string();
        let (normal_pt, _) = latex_size_pt(eqtb.count(CountReg::CLASS_PT), LatexSize::Normal);
        if cls_kind == 3 && nonacm {
            // acmart [nonacm]: no page number.
        } else if cls_kind == 2 && display_num == 1 {
            // revtex4-2 page 1 (\thispagestyle{titlepage}): no page number.
        } else if matches!(cls_kind, 1 | 2) {
            let hdr_pt = if cls_kind == 1 { 8.0 } else { normal_pt };
            let pg_fk = FontKey::styled(FontStyle::Roman, Scaled::from_pt_f64(hdr_pt));
            let pg_box = self.text_box(&pg_str, pg_fk, 0x0000_00ff, SourceSpan::default(), fonts);
            let hdr_x = if display_num % 2 != 0 {
                hoffset + full_tw - pg_box.width
            } else {
                hoffset
            };
            let hdr_y = (voffset - Scaled::from_pt_f64(20.0)).max(Scaled::from_pt_f64(24.0));
            elements.insert(
                0,
                LayoutElement::GlyphRun {
                    x: hdr_x,
                    baseline_y: hdr_y,
                    text: pg_str,
                    font: pg_fk,
                    width: pg_box.width,
                    color_rgba: 0x0000_00ff,
                    span: SourceSpan::default(),
                },
            );
        } else {
            let pg_fk = FontKey::styled(FontStyle::Roman, Scaled::from_pt_f64(normal_pt));
            let pg_box = self.text_box(&pg_str, pg_fk, 0x0000_00ff, SourceSpan::default(), fonts);
            let footer_x = hoffset + Scaled::from_sp((full_tw.sp() - pg_box.width.sp()) / 2);
            // LaTeX's \footskip: 30pt from the bottom of the text block to the footer baseline.
            let footer_y = voffset + vsize + Scaled::from_pt_int(30);
            elements.push(LayoutElement::GlyphRun {
                x: footer_x,
                baseline_y: footer_y,
                text: pg_str,
                font: pg_fk,
                width: pg_box.width,
                color_rgba: 0x0000_00ff,
                span: SourceSpan::default(),
            });
        }

        let page_number = self.total_shipped_count() + 1;
        let bg_raw = eqtb.count(CountReg::PAGE_BG_RGBA) as u32;
        let page_bg_rgba = if bg_raw != 0 { Some(bg_raw) } else { None };
        let mut outlines = core::mem::take(&mut self.pending_outlines);
        for o in &mut outlines {
            o.page_index = page_number - 1;
        }
        let content_hash =
            compute_page_visual_hash(display_num, page_w, page_h, page_bg_rgba, &elements);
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

        eqtb.set_count(CountReg::PAGE_NO, display_num + 1, true);
        if self.carryover.pending_vitems.is_empty() && self.carryover.col1_vitems.is_empty() {
            // Knuth TeX rule: fresh page top resets `\prevdepth` (`-1000pt`) and `\lastskip` (`0pt`),
            // ensuring dead previous-page line depth never pollutes `Eqtb::state_hash()`!
            eqtb.set_dimen(DimenReg::PREV_DEPTH, Scaled::from_pt_int(-1000), true);
            eqtb.set_skip(SkipReg::LAST_SKIP, GlueSpec::ZERO, true);
        }
    }
}

fn extract_vitem_footnotes(items: &mut [VItem], out: &mut Vec<BrokenLine>) {
    for it in items {
        if let VItem::Line(l) = it {
            if !l.footnotes.is_empty() {
                out.extend(core::mem::take(&mut l.footnotes));
            }
        }
    }
}

fn footnote_block_height(footnotes: &[BrokenLine]) -> Scaled {
    if footnotes.is_empty() {
        return Scaled::ZERO;
    }
    let mut h = Scaled::from_pt_f64(12.0);
    for fl in footnotes {
        h += (fl.height + fl.depth).max(Scaled::from_pt_f64(9.6));
    }
    h
}

fn vlist_natural_height(items: &[VItem]) -> Scaled {
    let mut h = Scaled::ZERO;
    for item in items {
        match item {
            VItem::Line(l) => h += l.height + l.depth,
            VItem::Rule { height, .. } => h += *height,
            VItem::Glue { spec, .. } => h += spec.width,
            VItem::Penalty(_) => {}
        }
    }
    h
}

/// `\topsep + \partopsep` at normal size and in `\small`'s first-level lists
/// (size10/11/12.clo), as used around article.cls's abstract.
fn abstract_list_seps(class_pt: i32) -> (GlueSpec, GlueSpec) {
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
fn theorem_seps(cls_kind: i32, class_pt: i32) -> (GlueSpec, GlueSpec) {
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

fn render_vitems_at(
    elements: &mut Vec<LayoutElement>,
    mut items: Vec<VItem>,
    base_hoffset: Scaled,
    start_y: Scaled,
    target_vsize: Scaled,
    flush_bottom: bool,
) -> Scaled {
    while let Some(last) = items.last() {
        match last {
            VItem::Glue {
                discardable: true, ..
            }
            | VItem::Penalty(_) => {
                items.pop();
            }
            _ => break,
        }
    }

    let mut nat_h = Scaled::ZERO;
    let mut fil_stretch = Scaled::ZERO;
    let mut normal_stretch = Scaled::ZERO;
    let mut normal_shrink = Scaled::ZERO;
    for item in &items {
        match item {
            VItem::Line(l) => nat_h += l.height + l.depth,
            VItem::Rule { height, .. } => nat_h += *height,
            VItem::Glue { spec, .. } => {
                nat_h += spec.width;
                if spec.stretch_order != GlueOrder::Normal {
                    fil_stretch += spec.stretch;
                } else {
                    normal_stretch += spec.stretch;
                }
                if spec.shrink_order == GlueOrder::Normal {
                    normal_shrink += spec.shrink;
                }
            }
            VItem::Penalty(_) => {}
        }
    }
    // vpack to the page height (§668–§678): infinite stretch takes the extra room first;
    // normal glue stretches only with \flushbottom; an overfull page shrinks its glue.
    let fil_ratio = if target_vsize > nat_h && fil_stretch.sp() > 0 {
        ((target_vsize - nat_h).sp() as f64) / (fil_stretch.sp() as f64)
    } else {
        0.0
    };
    let normal_ratio = if target_vsize > nat_h && fil_stretch.sp() == 0 {
        if flush_bottom && normal_stretch.sp() > 0 {
            ((target_vsize - nat_h).sp() as f64) / (normal_stretch.sp() as f64)
        } else {
            0.0
        }
    } else if target_vsize < nat_h && normal_shrink.sp() > 0 {
        -(((nat_h - target_vsize).sp() as f64) / (normal_shrink.sp() as f64)).min(1.0)
    } else {
        0.0
    };

    let mut cursor_y = start_y;
    for item in items {
        match item {
            VItem::Line(line) => {
                let baseline_y = cursor_y + line.height;
                let base_x = base_hoffset + line.left_offset;
                blit_line_elements(elements, line.elements, base_x, baseline_y);
                cursor_y += line.height + line.depth;
            }
            VItem::Glue { spec, .. } => {
                let extra = if spec.stretch_order != GlueOrder::Normal && fil_ratio > 0.0 {
                    Scaled::from_sp(((spec.stretch.sp() as f64) * fil_ratio).round() as i32)
                } else if normal_ratio > 0.0 && spec.stretch_order == GlueOrder::Normal {
                    Scaled::from_sp(((spec.stretch.sp() as f64) * normal_ratio).round() as i32)
                } else if normal_ratio < 0.0 && spec.shrink_order == GlueOrder::Normal {
                    Scaled::from_sp(((spec.shrink.sp() as f64) * normal_ratio).round() as i32)
                } else {
                    Scaled::ZERO
                };
                cursor_y += spec.width + extra;
            }
            VItem::Rule {
                width,
                height,
                left_offset,
                color_rgba,
                span,
            } => {
                elements.push(LayoutElement::Rule {
                    x: base_hoffset + left_offset,
                    top_y: cursor_y,
                    width,
                    height,
                    color_rgba,
                    span,
                });
                cursor_y += height;
            }
            VItem::Penalty(_) => {}
        }
    }
    cursor_y
}

fn render_column_footnotes(
    elements: &mut Vec<LayoutElement>,
    footnotes: Vec<BrokenLine>,
    base_hoffset: Scaled,
    reserved_top_y: Scaled,
    body_end_y: Scaled,
    sep_rule_w: Scaled,
) {
    if footnotes.is_empty() {
        return;
    }
    let mut fn_y = reserved_top_y.max(body_end_y + Scaled::from_pt_f64(8.0));
    elements.push(LayoutElement::Rule {
        x: base_hoffset,
        top_y: fn_y + Scaled::from_pt_f64(4.0),
        width: sep_rule_w,
        height: Scaled::from_pt_f64(0.4),
        color_rgba: 0x0000_00ff,
        span: SourceSpan::default(),
    });
    fn_y += Scaled::from_pt_f64(9.0);
    for fl in footnotes {
        let baseline_y = fn_y + fl.height;
        blit_line_elements(elements, fl.elements, base_hoffset + fl.left_offset, baseline_y);
        fn_y += (fl.height + fl.depth).max(Scaled::from_pt_f64(9.6));
    }
}

/// Glue setting of a packed list (tex.web §658/§664 `glue_sign`, `glue_order`, `glue_set`).
#[derive(Clone, Copy)]
struct GlueSet {
    stretching: bool,
    order: GlueOrder,
    ratio: f64,
}

impl GlueSet {
    /// Set the glue so the natural size `natural` becomes `target` (§658-§667, §676-§678).
    fn new(natural: Scaled, target: Scaled, stretch: &[Scaled; 4], shrink: &[Scaled; 4]) -> Self {
        let x = target.sp() as i64 - natural.sp() as i64;
        let pick = |totals: &[Scaled; 4]| -> GlueOrder {
            if totals[3].sp() != 0 {
                GlueOrder::Filll
            } else if totals[2].sp() != 0 {
                GlueOrder::Fill
            } else if totals[1].sp() != 0 {
                GlueOrder::Fil
            } else {
                GlueOrder::Normal
            }
        };
        if x > 0 {
            let order = pick(stretch);
            let total = stretch[order as usize].sp();
            let ratio = if total != 0 { x as f64 / total as f64 } else { 0.0 };
            Self { stretching: true, order, ratio }
        } else if x < 0 {
            let order = pick(shrink);
            let total = shrink[order as usize].sp();
            let mut ratio = if total != 0 { -x as f64 / total as f64 } else { 0.0 };
            // §664: finite shrinkability is never exceeded (the box is overfull instead).
            if order == GlueOrder::Normal && ratio > 1.0 {
                ratio = 1.0;
            }
            Self { stretching: false, order, ratio }
        } else {
            Self { stretching: true, order: GlueOrder::Normal, ratio: 0.0 }
        }
    }

    /// Width of one glue item in the set list (§625 `hlist_out` rounding).
    fn glue_width(&self, spec: &GlueSpec) -> Scaled {
        let extra = if self.stretching && spec.stretch_order == self.order {
            (spec.stretch.sp() as f64 * self.ratio).round()
        } else if !self.stretching && spec.shrink_order == self.order {
            -(spec.shrink.sp() as f64 * self.ratio).round()
        } else {
            0.0
        };
        spec.width + Scaled::from_sp(extra as i32)
    }
}

/// tex.web §649 `hpack`: natural size of an hlist, glue set to the spec, and the list placed
/// into positioned elements (baseline at `y = 0`).
fn hpack(items: Vec<HItem>, spec: BoxSpec, span: SourceSpan) -> BuiltBox {
    let (mut w, mut h, mut d) = (Scaled::ZERO, Scaled::ZERO, Scaled::ZERO);
    let mut stretch = [Scaled::ZERO; 4];
    let mut shrink = [Scaled::ZERO; 4];
    let mut text = String::new();
    for item in &items {
        match item {
            HItem::Glyph {
                ch,
                width,
                height,
                depth,
                lig,
                ..
            } => {
                w += *width;
                h = h.max(*height);
                d = d.max(*depth);
                match lig {
                    // The text of a box keeps a ligature's letters.
                    Some(l) if l.chars.iter().all(|c| c.is_ascii_alphabetic()) => {
                        text.extend(l.chars.iter().map(|&c| c as char));
                    }
                    _ => text.push(*ch),
                }
            }
            HItem::Box(b) => {
                w += b.width;
                h = h.max(b.height);
                d = d.max(b.depth);
            }
            HItem::Kern { width, .. } => w += *width,
            HItem::Glue { spec, .. } => {
                w += spec.width;
                stretch[spec.stretch_order as usize] += spec.stretch;
                shrink[spec.shrink_order as usize] += spec.shrink;
                text.push(' ');
            }
            // A discretionary in a box shows its no-break text, the items after it.
            HItem::Penalty { .. }
            | HItem::VAdjust { .. }
            | HItem::InsertFootnotes(_)
            | HItem::Disc { .. } => {}
        }
    }
    let target = match spec {
        BoxSpec::Natural => w,
        BoxSpec::To(t) => t,
        BoxSpec::Spread(s) => w + s,
    };
    let set = GlueSet::new(w, target, &stretch, &shrink);

    let mut elements: Vec<LayoutElement> = Vec::new();
    let mut run: Option<(Scaled, String, FontKey, Scaled, u32, SourceSpan)> = None;
    let flush = |run: &mut Option<(Scaled, String, FontKey, Scaled, u32, SourceSpan)>,
                 elements: &mut Vec<LayoutElement>| {
        if let Some((x, text, font, width, color_rgba, span)) = run.take() {
            elements.push(LayoutElement::GlyphRun {
                x,
                baseline_y: Scaled::ZERO,
                text,
                font,
                width,
                color_rgba,
                span,
            });
        }
    };
    let mut x = Scaled::ZERO;
    for item in items {
        match item {
            HItem::Glyph {
                ch,
                font,
                width,
                color_rgba,
                span: gspan,
                ..
            } => {
                if let Some((_, rtext, rfont, rwidth, rcolor, _)) = run.as_mut() {
                    if *rfont == font && *rcolor == color_rgba {
                        rtext.push(ch);
                        *rwidth += width;
                        x += width;
                        continue;
                    }
                }
                flush(&mut run, &mut elements);
                run = Some((x, ch.to_string(), font, width, color_rgba, gspan));
                x += width;
            }
            HItem::Box(b) => {
                flush(&mut run, &mut elements);
                blit_box(&mut elements, &b, x, Scaled::ZERO);
                x += b.width;
            }
            HItem::Kern { width, .. } => {
                flush(&mut run, &mut elements);
                x += width;
            }
            HItem::Glue { spec, .. } => {
                flush(&mut run, &mut elements);
                x += set.glue_width(&spec);
            }
            HItem::Penalty { .. }
            | HItem::VAdjust { .. }
            | HItem::InsertFootnotes(_)
            | HItem::Disc { .. } => {}
        }
    }
    flush(&mut run, &mut elements);
    BuiltBox {
        layout: LayoutBox {
            width: target,
            height: h,
            depth: d,
            elements,
            span,
        },
        is_vbox: false,
        text,
    }
}

/// tex.web §668 `vpack` (and §1087 for `\vtop`): size of a vlist, glue set to the spec, and the
/// list placed into positioned elements (baseline at `y = 0`).
fn vpack(mut vitems: Vec<VItem>, spec: BoxSpec, vtop: bool, span: SourceSpan) -> BuiltBox {
    // A finished vertical list keeps no trailing penalties (they only matter to page breaking).
    while matches!(vitems.last(), Some(VItem::Penalty(_))) {
        vitems.pop();
    }
    let (mut w, mut x, mut d) = (Scaled::ZERO, Scaled::ZERO, Scaled::ZERO);
    let mut first_height: Option<Scaled> = None;
    let mut text = String::new();
    for item in &vitems {
        match item {
            VItem::Line(l) => {
                // §669: `x := x + d + height(p); d := depth(p)`.
                x += d + l.height;
                d = l.depth;
                w = w.max(l.width + l.left_offset);
                first_height.get_or_insert(l.height);
                for el in &l.elements {
                    if let LayoutElement::GlyphRun { text: t, .. } = el {
                        if !text.is_empty() {
                            text.push(' ');
                        }
                        text.push_str(t);
                    }
                }
            }
            VItem::Rule {
                width,
                height,
                left_offset,
                ..
            } => {
                x += d + *height;
                d = Scaled::ZERO;
                w = w.max(*width + *left_offset);
                first_height.get_or_insert(*height);
            }
            VItem::Glue { spec, .. } => {
                x += d + spec.width;
                d = Scaled::ZERO;
                first_height.get_or_insert(Scaled::ZERO);
            }
            VItem::Penalty(_) => {}
        }
    }
    let natural = x;
    let height = match spec {
        BoxSpec::Natural => natural,
        BoxSpec::To(t) => t,
        BoxSpec::Spread(s) => natural + s,
    };
    let mut elements = Vec::new();
    // Lay the list out from its top edge, with the glue set to the box height (§676: finite
    // glue stretches too, hence `flush_bottom`).
    render_vitems_at(&mut elements, vitems, Scaled::ZERO, -height, height + d, true);
    let (height, depth) = if vtop {
        // §1087: a `\vtop` has the height of its first item (if a box or rule) and the rest
        // as depth.
        let h = first_height.unwrap_or(Scaled::ZERO);
        let shift = height - h;
        for el in &mut elements {
            shift_element_y(el, shift);
        }
        (h, height + d - h)
    } else {
        (height, d)
    };
    BuiltBox {
        layout: LayoutBox {
            width: w,
            height,
            depth,
            elements,
            span,
        },
        is_vbox: true,
        text,
    }
}

/// Move a positioned element down by `dy`.
fn shift_element_y(el: &mut LayoutElement, dy: Scaled) {
    match el {
        LayoutElement::GlyphRun { baseline_y, .. } => *baseline_y += dy,
        LayoutElement::Rule { top_y, .. }
        | LayoutElement::Image { top_y, .. }
        | LayoutElement::VectorGraphic { top_y, .. }
        | LayoutElement::LinkAnnotation { top_y, .. }
        | LayoutElement::Destination { top_y, .. } => *top_y += dy,
    }
}

fn pack_vitems_into_hbox(vitems: Vec<VItem>, width: Scaled, span: SourceSpan) -> LayoutBox {
    let total_h = vlist_natural_height(&vitems);
    let mut elements = Vec::new();
    // Place top of subfigure at `-total_h` so its bottom rests cleanly on the outer line baseline `0`!
    render_vitems_at(&mut elements, vitems, Scaled::ZERO, -total_h, total_h, false);
    LayoutBox {
        width,
        height: total_h,
        depth: Scaled::ZERO,
        elements,
        span,
    }
}

fn push_breakable_link_hitems(
    out_hlist: &mut Vec<HItem>,
    items: Vec<HItem>,
    target: LinkTarget,
    border_rgba: Option<u32>,
    span: SourceSpan,
) {
    let is_url = matches!(target, LinkTarget::ExternalUrl(_));
    let mut cur_chunk: Vec<HItem> = Vec::new();

    for item in items {
        match item {
            g @ HItem::Glue { .. } => {
                if !cur_chunk.is_empty() {
                    out_hlist.push(HItem::Box(pack_hitems_into_link_box(
                        core::mem::take(&mut cur_chunk),
                        target.clone(),
                        border_rgba,
                        span,
                    )));
                }
                out_hlist.push(g);
            }
            HItem::Glyph { ch, .. } if is_url && (ch == '/' || ch == '-') => {
                cur_chunk.push(item);
                out_hlist.push(HItem::Box(pack_hitems_into_link_box(
                    core::mem::take(&mut cur_chunk),
                    target.clone(),
                    border_rgba,
                    span,
                )));
                out_hlist.push(HItem::Penalty { penalty: 40 });
            }
            other => cur_chunk.push(other),
        }
    }
    if !cur_chunk.is_empty() {
        out_hlist.push(HItem::Box(pack_hitems_into_link_box(
            cur_chunk,
            target,
            border_rgba,
            span,
        )));
    }
}

fn pack_hitems_into_link_box(
    items: Vec<HItem>,
    target: LinkTarget,
    border_rgba: Option<u32>,
    span: SourceSpan,
) -> LayoutBox {
    let mut b = pack_hitems_natural(items, span);
    b.height = b.height.max(Scaled::from_pt_f64(7.0));
    b.depth = b.depth.max(Scaled::from_pt_f64(2.0));
    if b.width.sp() > 0 {
        b.elements.push(LayoutElement::LinkAnnotation {
            x: Scaled::ZERO,
            top_y: -b.height,
            width: b.width,
            height: b.height + b.depth,
            target,
            border_rgba,
            span,
        });
    }
    b
}

/// An `\hbox` of `items` at natural width (glue at its natural size).
fn pack_hitems_natural(items: Vec<HItem>, span: SourceSpan) -> LayoutBox {
    let mut elements: Vec<LayoutElement> = Vec::new();
    let mut cur_x = Scaled::ZERO;
    let mut max_h = Scaled::ZERO;
    let mut max_d = Scaled::ZERO;
    let mut run_opt: Option<(Scaled, String, FontKey, Scaled, u32, SourceSpan)> = None;

    let flush_run =
        |run_opt: &mut Option<(Scaled, String, FontKey, Scaled, u32, SourceSpan)>,
         elements: &mut Vec<LayoutElement>| {
            if let Some((rx, rtxt, rfk, rw, rc, rspan)) = run_opt.take() {
                elements.push(LayoutElement::GlyphRun {
                    x: rx,
                    baseline_y: Scaled::ZERO,
                    text: rtxt,
                    font: rfk,
                    width: rw,
                    color_rgba: rc,
                    span: rspan,
                });
            }
        };

    for item in items {
        match item {
            HItem::Glyph {
                ch,
                font,
                width,
                height,
                depth,
                color_rgba,
                span: gspan,
                ..
            } => {
                max_h = max_h.max(height);
                max_d = max_d.max(depth);
                if let Some((_, ref mut rtxt, rfk, ref mut rw, rc, _)) = run_opt {
                    if rfk == font && rc == color_rgba {
                        rtxt.push(ch);
                        *rw += width;
                        cur_x += width;
                        continue;
                    }
                }
                flush_run(&mut run_opt, &mut elements);
                run_opt = Some((cur_x, ch.to_string(), font, width, color_rgba, gspan));
                cur_x += width;
            }
            HItem::Glue { spec, .. } => {
                flush_run(&mut run_opt, &mut elements);
                cur_x += spec.width;
            }
            HItem::Kern { width, .. } => {
                flush_run(&mut run_opt, &mut elements);
                cur_x += width;
            }
            HItem::Box(b) => {
                flush_run(&mut run_opt, &mut elements);
                max_h = max_h.max(b.height);
                max_d = max_d.max(b.depth);
                blit_box(&mut elements, &b, cur_x, Scaled::ZERO);
                cur_x += b.width;
            }
            _ => {}
        }
    }
    flush_run(&mut run_opt, &mut elements);

    LayoutBox {
        width: cur_x,
        height: max_h,
        depth: max_d,
        elements,
        span,
    }
}

enum MeasuredTableRow {
    Rule(Scaled),
    Cells {
        cells: Vec<(LayoutBox, Option<ColAlign>, usize)>,
        height: Scaled,
        depth: Scaled,
    },
}

fn blit_line_elements(
    target: &mut Vec<LayoutElement>,
    elems: Vec<LayoutElement>,
    base_x: Scaled,
    baseline_y: Scaled,
) {
    for el in elems {
        match el {
            LayoutElement::GlyphRun {
                x,
                baseline_y: rel_by,
                text,
                font,
                width,
                color_rgba,
                span,
            } => target.push(LayoutElement::GlyphRun {
                x: base_x + x,
                baseline_y: baseline_y + rel_by,
                text,
                font,
                width,
                color_rgba,
                span,
            }),
            LayoutElement::Rule {
                x,
                top_y,
                width,
                height,
                color_rgba,
                span,
            } => target.push(LayoutElement::Rule {
                x: base_x + x,
                top_y: baseline_y + top_y,
                width,
                height,
                color_rgba,
                span,
            }),
            LayoutElement::Image {
                x,
                top_y,
                width,
                height,
                asset_path,
                page_num,
                angle_milli_deg,
                span,
            } => target.push(LayoutElement::Image {
                x: base_x + x,
                top_y: baseline_y + top_y,
                width,
                height,
                asset_path,
                page_num,
                angle_milli_deg,
                span,
            }),
            LayoutElement::VectorGraphic {
                x,
                top_y,
                width,
                height,
                ops,
                span,
            } => target.push(LayoutElement::VectorGraphic {
                x: base_x + x,
                top_y: baseline_y + top_y,
                width,
                height,
                ops,
                span,
            }),
            LayoutElement::LinkAnnotation {
                x,
                top_y,
                width,
                height,
                target: link_target,
                border_rgba,
                span,
            } => target.push(LayoutElement::LinkAnnotation {
                x: base_x + x,
                top_y: baseline_y + top_y,
                width,
                height,
                target: link_target,
                border_rgba,
                span,
            }),
            LayoutElement::Destination { name, x, top_y } => target.push(LayoutElement::Destination {
                name,
                x: base_x + x,
                top_y: baseline_y + top_y,
            }),
        }
    }
}

/// `adjust_space_factor` (tex.web §1034) for a character with code `code`, or for an
/// accented letter (`None`), which like TeX's `\accent` sets the space factor to 1000
/// (§1123). The space factor lives in `\spacefactor`, which the VM reads and sets too.
fn adjust_space_factor(eqtb: &mut Eqtb, code: Option<u8>) {
    let new = match code {
        None => 1000,
        Some(c) => next_space_factor(
            eqtb.count(CountReg::SPACE_FACTOR),
            eqtb.code(CodeTable::SfCode, c as usize),
        ),
    };
    set_space_factor(eqtb, new);
}

/// The space factor after a character with `\sfcode` `main_s` (§1034): 0 leaves it alone, and
/// it never jumps from below 1000 to above (no extra space after "U.S." with a capital S).
fn next_space_factor(cur: i32, main_s: i32) -> i32 {
    if main_s == 1000 {
        1000
    } else if main_s < 1000 {
        if main_s > 0 {
            main_s
        } else {
            cur
        }
    } else if cur < 1000 {
        1000
    } else {
        main_s
    }
}

/// Set the space factor (not undone by the end of a group: it belongs to the list, §213).
fn set_space_factor(eqtb: &mut Eqtb, sf: i32) {
    if eqtb.count(CountReg::SPACE_FACTOR) != sf {
        eqtb.set_count(CountReg::SPACE_FACTOR, sf, true);
    }
}

/// The glue for a space with space factor `sf` (tex.web §1041–§1044): `\spaceskip` or the
/// font's interword glue; from 2000 on `\xspaceskip` or that glue plus the font's extra space;
/// otherwise the stretch scaled by sf/1000 and the shrink by 1000/sf.
fn interword_glue(font: FontKey, sf: i32, eqtb: &Eqtb, fonts: &FontSystem) -> GlueSpec {
    let space_skip = eqtb.skip(SkipReg::SPACE_SKIP);
    let base = if space_skip == GlueSpec::ZERO {
        fonts.space_glue(font)
    } else {
        space_skip
    };
    if sf == 1000 {
        return base;
    }
    let xspace_skip = eqtb.skip(SkipReg::XSPACE_SKIP);
    if sf >= 2000 && xspace_skip != GlueSpec::ZERO {
        return xspace_skip;
    }
    let sf = sf.max(1) as i64;
    let mut g = base;
    if sf >= 2000 {
        g.width += fonts.tfm_for_key(font).font_dimen(7, font.size_sp);
    }
    // `xn_over_d` truncates like Rust's integer division.
    g.stretch = Scaled::from_sp((g.stretch.sp() as i64 * sf / 1000) as i32);
    g.shrink = Scaled::from_sp((g.shrink.sp() as i64 * 1000 / sf) as i32);
    g
}

/// A character outside the font's 7-bit range (an accented letter from Unicode input, set
/// like TeX's `\accent` construction): no ligatures or kerns; the base letter's metrics.
/// The TFM slot of `ch` in a Computer Modern font of `style` (OT1 for text fonts, OMS for
/// cmsy, OML for cmmi), for the characters LaTeX's text symbols use.
fn cm_symbol_code(ch: char, style: FontStyle) -> Option<u8> {
    match style {
        FontStyle::MathSymbol => Some(match ch {
            '\\' => 0x6e,
            '|' => 0x6a,
            '{' => 0x66,
            '}' => 0x67,
            '\u{2022}' => 0x0f,
            '\u{00b7}' => 0x01,
            '\u{2217}' => 0x03,
            '\u{00a7}' => 0x78,
            '\u{00b6}' => 0x7b,
            '\u{2020}' => 0x79,
            '\u{2021}' => 0x7a,
            _ => return None,
        }),
        FontStyle::MathItalic => Some(match ch {
            '<' => 0x3c,
            '>' => 0x3e,
            _ => return None,
        }),
        FontStyle::Typewriter | FontStyle::MathExtension => None,
        _ => Some(match ch {
            '\u{2013}' => 0x7b,
            '\u{2014}' => 0x7c,
            '\u{2018}' => 0x60,
            '\u{2019}' => 0x27,
            '\u{201c}' => 0x5c,
            '\u{201d}' => 0x22,
            '\u{00a1}' => 0x3c,
            '\u{00bf}' => 0x3e,
            '\u{0131}' => 0x10,
            '\u{0237}' => 0x11,
            '\u{00df}' => 0x19,
            '\u{00e6}' => 0x1a,
            '\u{0153}' => 0x1b,
            '\u{00f8}' => 0x1c,
            '\u{00c6}' => 0x1d,
            '\u{0152}' => 0x1e,
            '\u{00d8}' => 0x1f,
            '\u{02c6}' => 0x5e,
            '\u{02dc}' => 0x7e,
            // Only emitted in italic fonts (cmti, cmu), where slot 0x24 is the sterling sign.
            '\u{00a3}' => 0x24,
            _ => return None,
        }),
    }
}

/// The TS1 (ts1enc.def) slot of `ch`, for the text companion fonts (tcrm1000 & co.).
fn ts1_symbol_code(ch: char) -> Option<u8> {
    Some(match ch {
        '$' => 36,
        '\u{00a3}' => 163,
        '\u{2022}' => 136,
        '\u{2021}' => 133,
        '\u{2020}' => 132,
        '\u{00b6}' => 182,
        '\u{00b7}' => 183,
        '\u{00a7}' => 167,
        '\u{00a9}' => 169,
        '\u{00ae}' => 174,
        '\u{2122}' => 151,
        _ => return None,
    })
}

fn isolated_glyph(ch: char, font: FontKey, color_rgba: u32, span: SourceSpan, fonts: &FontSystem) -> HItem {
    let code = if fonts.slot_tfm_name(font.tfm_id).starts_with("tc") {
        ts1_symbol_code(ch)
    } else {
        cm_symbol_code(ch, font.style)
    };
    if let Some(code) = code {
        let gm = fonts.glyph(font, code);
        return HItem::Glyph {
            ch,
            tfm_code: code,
            font,
            width: gm.width,
            height: gm.height,
            depth: gm.depth,
            color_rgba,
            span,
            lig: None,
        };
    }
    let gm = if let Some(base_ascii) = unicode_accent_base_ascii(ch) {
        fonts.glyph(font, base_ascii)
    } else if is_combining_mark(ch) {
        ferritex_fonts::GlyphMetrics {
            width: Scaled::ZERO,
            height: Scaled::ZERO,
            depth: Scaled::ZERO,
            italic: Scaled::ZERO,
        }
    } else {
        ferritex_fonts::GlyphMetrics {
            width: Scaled::from_sp(((font.size_sp.sp() as f64) * 0.55) as i32),
            height: Scaled::from_sp(((font.size_sp.sp() as f64) * 0.68) as i32),
            depth: Scaled::from_sp(((font.size_sp.sp() as f64) * 0.15) as i32),
            italic: Scaled::ZERO,
        }
    };
    HItem::Glyph {
        ch,
        tfm_code: b'?',
        font,
        width: gm.width,
        height: gm.height,
        depth: gm.depth,
        color_rgba,
        span,
        lig: None,
    }
}

/// `text` (a plain string the VM captured) as horizontal-list items in `font`: a space or
/// newline is interword glue (with the space factor from `eqtb`'s `\sfcode`s, if given),
/// runs of other characters go through TeX's main loop (ligatures, kerns, and, if
/// `unrestricted`, discretionaries after hyphens).
#[allow(clippy::too_many_arguments)]
fn typeset_text_hitems(
    out: &mut Vec<HItem>,
    text: &str,
    font: FontKey,
    color_rgba: u32,
    span: SourceSpan,
    fonts: &FontSystem,
    unrestricted: bool,
    eqtb: Option<&Eqtb>,
) {
    let composed_text = normalize_combining_accents(text);
    let mut codes: Vec<u8> = Vec::new();
    let flush = |codes: &mut Vec<u8>, out: &mut Vec<HItem>| {
        if codes.is_empty() {
            return;
        }
        let tfm = fonts.tfm_for_key(font);
        let nodes = ligkern::main_loop(tfm, font.size_sp, codes, ligkern::hyphen_char(font, fonts), unrestricted);
        ligkern::lk_to_hitems(nodes, font, fonts, out, &|_| (color_rgba, span));
        codes.clear();
    };
    let mut sf = 1000;
    for ch in composed_text.chars() {
        if ch == ' ' || ch == '\n' {
            flush(&mut codes, out);
            let spec = match eqtb {
                Some(eq) => interword_glue(font, sf, eq, fonts),
                None => fonts.space_glue(font),
            };
            out.push(HItem::Glue { spec, span });
        } else if ch.is_ascii() {
            codes.push(ch as u8);
            if let Some(eq) = eqtb {
                sf = next_space_factor(sf, eq.code(CodeTable::SfCode, ch as usize));
            }
        } else {
            flush(&mut codes, out);
            out.push(isolated_glyph(ch, font, color_rgba, span, fonts));
            sf = 1000;
        }
    }
    flush(&mut codes, out);
}

fn unicode_accent_base_ascii(ch: char) -> Option<u8> {
    Some(match ch {
        '\u{00e0}'..='\u{00e5}' | '\u{0101}' | '\u{0103}' | '\u{0105}' => b'a',
        '\u{00c0}'..='\u{00c5}' | '\u{0100}' | '\u{0102}' | '\u{0104}' => b'A',
        '\u{00e7}' | '\u{0107}' | '\u{0109}' | '\u{010b}' | '\u{010d}' => b'c',
        '\u{00c7}' | '\u{0106}' | '\u{0108}' | '\u{010a}' | '\u{010c}' => b'C',
        '\u{010f}' => b'd',
        '\u{010e}' => b'D',
        '\u{00e8}'..='\u{00eb}' | '\u{0113}' | '\u{0115}' | '\u{0117}' | '\u{0119}' | '\u{011b}' => b'e',
        '\u{00c8}'..='\u{00cb}' | '\u{0112}' | '\u{0114}' | '\u{0116}' | '\u{0118}' | '\u{011a}' => b'E',
        '\u{011d}' | '\u{011f}' | '\u{0121}' => b'g',
        '\u{011c}' | '\u{011e}' | '\u{0120}' => b'G',
        '\u{00ec}'..='\u{00ef}' | '\u{0129}' | '\u{012b}' | '\u{012d}' => b'i',
        '\u{00cc}'..='\u{00cf}' | '\u{0128}' | '\u{012a}' | '\u{012c}' | '\u{0130}' => b'I',
        '\u{0142}' => b'l',
        '\u{0141}' => b'L',
        '\u{00f1}' | '\u{0144}' | '\u{0148}' => b'n',
        '\u{00d1}' | '\u{0143}' | '\u{0147}' => b'N',
        '\u{00f2}'..='\u{00f6}' | '\u{00f8}' | '\u{014d}' | '\u{014f}' | '\u{0151}' => b'o',
        '\u{00d2}'..='\u{00d6}' | '\u{00d8}' | '\u{014c}' | '\u{014e}' | '\u{0150}' => b'O',
        '\u{0155}' | '\u{0159}' => b'r',
        '\u{0154}' | '\u{0158}' => b'R',
        '\u{015b}' | '\u{015d}' | '\u{015f}' | '\u{0161}' => b's',
        '\u{015a}' | '\u{015c}' | '\u{015e}' | '\u{0160}' => b'S',
        '\u{0163}' | '\u{0165}' => b't',
        '\u{0162}' | '\u{0164}' => b'T',
        '\u{00f9}'..='\u{00fc}' | '\u{0169}' | '\u{016b}' | '\u{016d}' | '\u{016f}' | '\u{0171}' => b'u',
        '\u{00d9}'..='\u{00dc}' | '\u{0168}' | '\u{016a}' | '\u{016c}' | '\u{016e}' | '\u{0170}' => b'U',
        '\u{00fd}' | '\u{00ff}' => b'y',
        '\u{00dd}' | '\u{0178}' => b'Y',
        '\u{017a}' | '\u{017c}' | '\u{017e}' => b'z',
        '\u{0179}' | '\u{017b}' | '\u{017d}' => b'Z',
        _ => return None,
    })
}

#[inline]
fn is_combining_mark(ch: char) -> bool {
    ('\u{0300}'..='\u{036F}').contains(&ch)
}

fn compose_combining_accent(base: char, comb: char) -> Option<char> {
    let b = if base == '\u{0131}' { 'i' } else { base };
    Some(match (b, comb) {
        ('a', '\u{0300}') => '\u{00e0}', ('A', '\u{0300}') => '\u{00c0}',
        ('e', '\u{0300}') => '\u{00e8}', ('E', '\u{0300}') => '\u{00c8}',
        ('i', '\u{0300}') => '\u{00ec}', ('I', '\u{0300}') => '\u{00cc}',
        ('o', '\u{0300}') => '\u{00f2}', ('O', '\u{0300}') => '\u{00d2}',
        ('u', '\u{0300}') => '\u{00f9}', ('U', '\u{0300}') => '\u{00d9}',
        ('a', '\u{0301}') => '\u{00e1}', ('A', '\u{0301}') => '\u{00c1}',
        ('c', '\u{0301}') => '\u{0107}', ('C', '\u{0301}') => '\u{0106}',
        ('e', '\u{0301}') => '\u{00e9}', ('E', '\u{0301}') => '\u{00c9}',
        ('i', '\u{0301}') => '\u{00ed}', ('I', '\u{0301}') => '\u{00cd}',
        ('n', '\u{0301}') => '\u{0144}', ('N', '\u{0301}') => '\u{0143}',
        ('o', '\u{0301}') => '\u{00f3}', ('O', '\u{0301}') => '\u{00d3}',
        ('r', '\u{0301}') => '\u{0155}', ('R', '\u{0301}') => '\u{0154}',
        ('s', '\u{0301}') => '\u{015b}', ('S', '\u{0301}') => '\u{015a}',
        ('u', '\u{0301}') => '\u{00fa}', ('U', '\u{0301}') => '\u{00da}',
        ('y', '\u{0301}') => '\u{00fd}', ('Y', '\u{0301}') => '\u{00dd}',
        ('z', '\u{0301}') => '\u{017a}', ('Z', '\u{0301}') => '\u{0179}',
        ('a', '\u{0302}') => '\u{00e2}', ('A', '\u{0302}') => '\u{00c2}',
        ('c', '\u{0302}') => '\u{0109}', ('C', '\u{0302}') => '\u{0108}',
        ('e', '\u{0302}') => '\u{00ea}', ('E', '\u{0302}') => '\u{00ca}',
        ('g', '\u{0302}') => '\u{011d}', ('G', '\u{0302}') => '\u{011c}',
        ('i', '\u{0302}') => '\u{00ee}', ('I', '\u{0302}') => '\u{00ce}',
        ('o', '\u{0302}') => '\u{00f4}', ('O', '\u{0302}') => '\u{00d4}',
        ('s', '\u{0302}') => '\u{015d}', ('S', '\u{0302}') => '\u{015c}',
        ('u', '\u{0302}') => '\u{00fb}', ('U', '\u{0302}') => '\u{00db}',
        ('a', '\u{0303}') => '\u{00e3}', ('A', '\u{0303}') => '\u{00c3}',
        ('i', '\u{0303}') => '\u{0129}', ('I', '\u{0303}') => '\u{0128}',
        ('n', '\u{0303}') => '\u{00f1}', ('N', '\u{0303}') => '\u{00d1}',
        ('o', '\u{0303}') => '\u{00f5}', ('O', '\u{0303}') => '\u{00d5}',
        ('u', '\u{0303}') => '\u{0169}', ('U', '\u{0303}') => '\u{0168}',
        ('a', '\u{0304}') => '\u{0101}', ('A', '\u{0304}') => '\u{0100}',
        ('e', '\u{0304}') => '\u{0113}', ('E', '\u{0304}') => '\u{0112}',
        ('i', '\u{0304}') => '\u{012b}', ('I', '\u{0304}') => '\u{012a}',
        ('o', '\u{0304}') => '\u{014d}', ('O', '\u{0304}') => '\u{014c}',
        ('u', '\u{0304}') => '\u{016b}', ('U', '\u{0304}') => '\u{016a}',
        ('a', '\u{0306}') => '\u{0103}', ('A', '\u{0306}') => '\u{0102}',
        ('e', '\u{0306}') => '\u{0115}', ('E', '\u{0306}') => '\u{0114}',
        ('g', '\u{0306}') => '\u{011f}', ('G', '\u{0306}') => '\u{011e}',
        ('i', '\u{0306}') => '\u{012d}', ('I', '\u{0306}') => '\u{012c}',
        ('o', '\u{0306}') => '\u{014f}', ('O', '\u{0306}') => '\u{014e}',
        ('u', '\u{0306}') => '\u{016d}', ('U', '\u{0306}') => '\u{016c}',
        ('c', '\u{0307}') => '\u{010b}', ('C', '\u{0307}') => '\u{010a}',
        ('e', '\u{0307}') => '\u{0117}', ('E', '\u{0307}') => '\u{0116}',
        ('g', '\u{0307}') => '\u{0121}', ('G', '\u{0307}') => '\u{0120}',
        ('I', '\u{0307}') => '\u{0130}',
        ('z', '\u{0307}') => '\u{017c}', ('Z', '\u{0307}') => '\u{017b}',
        ('a', '\u{0308}') => '\u{00e4}', ('A', '\u{0308}') => '\u{00c4}',
        ('e', '\u{0308}') => '\u{00eb}', ('E', '\u{0308}') => '\u{00cb}',
        ('i', '\u{0308}') => '\u{00ef}', ('I', '\u{0308}') => '\u{00cf}',
        ('o', '\u{0308}') => '\u{00f6}', ('O', '\u{0308}') => '\u{00d6}',
        ('u', '\u{0308}') => '\u{00fc}', ('U', '\u{0308}') => '\u{00dc}',
        ('y', '\u{0308}') => '\u{00ff}', ('Y', '\u{0308}') => '\u{0178}',
        ('a', '\u{030a}') => '\u{00e5}', ('A', '\u{030a}') => '\u{00c5}',
        ('u', '\u{030a}') => '\u{016f}', ('U', '\u{030a}') => '\u{016e}',
        ('o', '\u{030b}') => '\u{0151}', ('O', '\u{030b}') => '\u{0150}',
        ('u', '\u{030b}') => '\u{0171}', ('U', '\u{030b}') => '\u{0170}',
        ('c', '\u{030c}') => '\u{010d}', ('C', '\u{030c}') => '\u{010c}',
        ('d', '\u{030c}') => '\u{010f}', ('D', '\u{030c}') => '\u{010e}',
        ('e', '\u{030c}') => '\u{011b}', ('E', '\u{030c}') => '\u{011a}',
        ('n', '\u{030c}') => '\u{0148}', ('N', '\u{030c}') => '\u{0147}',
        ('r', '\u{030c}') => '\u{0159}', ('R', '\u{030c}') => '\u{0158}',
        ('s', '\u{030c}') => '\u{0161}', ('S', '\u{030c}') => '\u{0160}',
        ('t', '\u{030c}') => '\u{0165}', ('T', '\u{030c}') => '\u{0164}',
        ('z', '\u{030c}') => '\u{017e}', ('Z', '\u{030c}') => '\u{017d}',
        ('c', '\u{0327}') => '\u{00e7}', ('C', '\u{0327}') => '\u{00c7}',
        ('s', '\u{0327}') => '\u{015f}', ('S', '\u{0327}') => '\u{015e}',
        ('t', '\u{0327}') => '\u{0163}', ('T', '\u{0327}') => '\u{0162}',
        ('a', '\u{0328}') => '\u{0105}', ('A', '\u{0328}') => '\u{0104}',
        ('e', '\u{0328}') => '\u{0119}', ('E', '\u{0328}') => '\u{0118}',
        _ => return None,
    })
}

fn normalize_combining_accents(text: &str) -> String {
    if !text.chars().any(is_combining_mark) {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        if is_combining_mark(ch) {
            if let Some(prev) = out.pop() {
                if let Some(comp) = compose_combining_accent(prev, ch) {
                    out.push(comp);
                    continue;
                }
                out.push(prev);
            }
        }
        out.push(ch);
    }
    out
}

fn to_upper_roman(mut n: usize) -> String {
    const PAIRS: &[(usize, &str)] = &[
        (1000, "M"), (900, "CM"), (500, "D"), (400, "CD"),
        (100, "C"), (90, "XC"), (50, "L"), (40, "XL"),
        (10, "X"), (9, "IX"), (5, "V"), (4, "IV"), (1, "I"),
    ];
    let mut out = String::new();
    for &(val, sym) in PAIRS {
        while n >= val {
            out.push_str(sym);
            n -= val;
        }
    }
    out
}

/// Float separation skips (`\floatsep`, `\textfloatsep`, `\intextsep`), measured from
/// pdflatex (`size10/11/12.clo`, `IEEEtran.cls`, `acmart.cls`).
fn class_float_seps(cls_kind: i32, class_pt: i32) -> (GlueSpec, GlueSpec, GlueSpec) {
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

/// Bind class-specific TeX Live virtual fonts at `\begin{document}` (before checkpoint 0 is
/// captured): for `acmart` (`cls_kind == 3`), load `omlnxlmi.fd` (`nxlmi03`/`037`/`035` ->
/// `LibertineMathMI`) into `\fam1` and `LinLibertineT-tlf-ot1` when TeX Live provides them;
/// for conference packages that load Times (`spconf`, `aaai`, `ijcai`, `naacl`, `interspeech`),
/// activate `ptmr7t` virtual fonts.
fn activate_class_fonts(
    eqtb: &mut Eqtb,
    fonts: &mut FontSystem,
    vfs: &dyn VirtualFileSystem,
) {
    let flags = eqtb.count(LAYOUT_CLASS_REG);
    let cls_kind = flags & 0xFF;
    if (flags & LAYOUT_FLAG_TIMES_FONT) != 0 {
        fonts.activate_times_virtual_fonts(vfs);
    }
    if cls_kind == 3 {
        if eqtb.math_fam_font(0, 1) == 0 && vfs.read_tfm("nxlmi03").is_some() {
            let tiers = [
                (0usize, "nxlmi03", Scaled::from_pt_int(10)),
                (1usize, "nxlmi037", Scaled::from_pt_f64(7.3)),
                (2usize, "nxlmi035", Scaled::from_pt_f64(5.5)),
            ];
            for (tier, tfm_name, sz) in tiers {
                let fk = fonts.shared_font(tfm_name, sz, vfs);
                fonts.set_skewchar(fk.tfm_id, 127);
                eqtb.set_math_fam_font(tier, 1, fk.tfm_id, true);
            }
        }
        if vfs.read_tfm("LinLibertineT-tlf-ot1").is_some() {
            let _ = fonts.shared_font("LinLibertineT-tlf-ot1", Scaled::from_pt_int(10), vfs);
        }
    }
}

fn parse_tex_dimen_pt(s: &str, pw: Scaled, ph: Scaled) -> Option<Scaled> {
    let t = s.trim().trim_matches(|c| c == '{' || c == '}').trim();
    if t.is_empty() {
        return None;
    }
    for (kw, base) in [
        ("\\paperwidth", pw),
        ("\\textwidth", pw),
        ("\\paperheight", ph),
    ] {
        if let Some(prefix) = t.strip_suffix(kw) {
            let mul = if prefix.trim().is_empty() {
                1.0
            } else {
                prefix.trim().parse::<f64>().ok()?
            };
            return Some(Scaled::from_sp((base.sp() as f64 * mul).round() as i32));
        }
    }
    let units: [(&str, f64); 9] = [
        ("truein", 72.27),
        ("truecm", 72.27 / 2.54),
        ("truemm", 72.27 / 25.4),
        ("truept", 1.0),
        ("pt", 1.0),
        ("in", 72.27),
        ("cm", 72.27 / 2.54),
        ("mm", 72.27 / 25.4),
        ("bp", 72.27 / 72.0),
    ];
    let lower = t.to_ascii_lowercase();
    for (u, factor) in units {
        if let Some(num_s) = lower.strip_suffix(u) {
            let v = num_s.trim().parse::<f64>().ok()?;
            return Some(Scaled::from_pt_f64(v * factor));
        }
    }
    for (u, factor) in [("pc", 12.0), ("dd", 1238.0 / 1157.0), ("cc", 14856.0 / 1157.0)] {
        if let Some(num_s) = lower.strip_suffix(u) {
            let v = num_s.trim().parse::<f64>().ok()?;
            return Some(Scaled::from_pt_f64(v * factor));
        }
    }
    if let Some(num_s) = lower.strip_suffix("sp") {
        let sp = num_s.trim().parse::<i32>().ok()?;
        return Some(Scaled::from_sp(sp));
    }
    None
}

fn split_top_level_commas(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut start = 0usize;
    for (i, b) in s.bytes().enumerate() {
        match b {
            b'{' => depth += 1,
            b'}' => depth = depth.saturating_sub(1),
            b',' if depth == 0 => {
                out.push(&s[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(&s[start..]);
    out
}

#[derive(Default)]
struct PreambleGeometrySpec {
    seen: bool,
    tw_overridden_after: bool,
    th_overridden_after: bool,
    left: Option<Scaled>,
    right: Option<Scaled>,
    top: Option<Scaled>,
    bottom: Option<Scaled>,
    width: Option<Scaled>,
    height: Option<Scaled>,
    scale_x: Option<f64>,
    scale_y: Option<f64>,
    paper_size: Option<(Scaled, Scaled)>,
    landscape: bool,
}

impl PreambleGeometrySpec {
    fn parse_opts(&mut self, opts: &str, cur_pw: Scaled, cur_ph: Scaled) {
        self.seen = true;
        self.tw_overridden_after = false;
        self.th_overridden_after = false;
        let (pw, ph) = self.paper_size.unwrap_or((cur_pw, cur_ph));
        for raw_item in split_top_level_commas(opts) {
            let item = raw_item.trim();
            if item.is_empty() {
                continue;
            }
            if let Some((k_raw, v_raw)) = item.split_once('=') {
                let k = k_raw.trim().to_ascii_lowercase();
                let v = v_raw.trim();
                let inner = v.trim_matches(|c| c == '{' || c == '}').trim();
                match k.as_str() {
                    "margin" => {
                        if let Some((a, b)) = inner.split_once(',') {
                            if let Some(hm) = parse_tex_dimen_pt(a, pw, ph) {
                                self.left = Some(hm);
                                self.right = Some(hm);
                            }
                            if let Some(vm) = parse_tex_dimen_pt(b, pw, ph) {
                                self.top = Some(vm);
                                self.bottom = Some(vm);
                            }
                        } else if let Some(m) = parse_tex_dimen_pt(inner, pw, ph) {
                            self.left = Some(m);
                            self.right = Some(m);
                            self.top = Some(m);
                            self.bottom = Some(m);
                        }
                    }
                    "hmargin" => {
                        if let Some((a, b)) = inner.split_once(',') {
                            self.left = parse_tex_dimen_pt(a, pw, ph);
                            self.right = parse_tex_dimen_pt(b, pw, ph);
                        } else if let Some(m) = parse_tex_dimen_pt(inner, pw, ph) {
                            self.left = Some(m);
                            self.right = Some(m);
                        }
                    }
                    "vmargin" => {
                        if let Some((a, b)) = inner.split_once(',') {
                            self.top = parse_tex_dimen_pt(a, pw, ph);
                            self.bottom = parse_tex_dimen_pt(b, pw, ph);
                        } else if let Some(m) = parse_tex_dimen_pt(inner, pw, ph) {
                            self.top = Some(m);
                            self.bottom = Some(m);
                        }
                    }
                    "left" | "lmargin" | "inner" => {
                        if let Some(d) = parse_tex_dimen_pt(inner, pw, ph) {
                            self.left = Some(d);
                        }
                    }
                    "right" | "rmargin" | "outer" => {
                        if let Some(d) = parse_tex_dimen_pt(inner, pw, ph) {
                            self.right = Some(d);
                        }
                    }
                    "top" | "tmargin" => {
                        if let Some(d) = parse_tex_dimen_pt(inner, pw, ph) {
                            self.top = Some(d);
                        }
                    }
                    "bottom" | "bmargin" => {
                        if let Some(d) = parse_tex_dimen_pt(inner, pw, ph) {
                            self.bottom = Some(d);
                        }
                    }
                    "textwidth" | "width" => {
                        if let Some(d) = parse_tex_dimen_pt(inner, pw, ph) {
                            self.width = Some(d);
                        }
                    }
                    "textheight" | "height" => {
                        if let Some(d) = parse_tex_dimen_pt(inner, pw, ph) {
                            self.height = Some(d);
                        }
                    }
                    "total" | "body" => {
                        if let Some((a, b)) = inner.split_once(',') {
                            if let Some(w) = parse_tex_dimen_pt(a, pw, ph) {
                                self.width = Some(w);
                            }
                            if let Some(h) = parse_tex_dimen_pt(b, pw, ph) {
                                self.height = Some(h);
                            }
                        }
                    }
                    "scale" => {
                        if let Some((a, b)) = inner.split_once(',') {
                            if let Ok(sx) = a.trim().parse::<f64>() {
                                self.scale_x = Some(sx.clamp(0.2, 0.98));
                            }
                            if let Ok(sy) = b.trim().parse::<f64>() {
                                self.scale_y = Some(sy.clamp(0.2, 0.98));
                            }
                        } else if let Ok(s) = inner.parse::<f64>() {
                            let sc = s.clamp(0.2, 0.98);
                            self.scale_x = Some(sc);
                            self.scale_y = Some(sc);
                        }
                    }
                    "hscale" => {
                        if let Ok(s) = inner.parse::<f64>() {
                            self.scale_x = Some(s.clamp(0.2, 0.98));
                        }
                    }
                    "vscale" => {
                        if let Ok(s) = inner.parse::<f64>() {
                            self.scale_y = Some(s.clamp(0.2, 0.98));
                        }
                    }
                    _ => {}
                }
            } else {
                match item.to_ascii_lowercase().as_str() {
                    "a4paper" => {
                        self.paper_size = Some((
                            Scaled::from_pt_f64(597.50787),
                            Scaled::from_pt_f64(845.04684),
                        ));
                    }
                    "letterpaper" => {
                        self.paper_size = Some((
                            Scaled::from_pt_f64(614.295),
                            Scaled::from_pt_f64(794.96999),
                        ));
                    }
                    "landscape" => self.landscape = true,
                    "portrait" => self.landscape = false,
                    _ => {}
                }
            }
        }
    }

    fn apply(&self, eqtb: &mut Eqtb) {
        if !self.seen {
            return;
        }
        if let Some((mut pw, mut ph)) = self.paper_size {
            if self.landscape && pw < ph {
                core::mem::swap(&mut pw, &mut ph);
            }
            eqtb.set_dimen(DimenReg::PDF_PAGE_WIDTH, pw, true);
            eqtb.set_dimen(DimenReg::PDF_PAGE_HEIGHT, ph, true);
        } else if self.landscape {
            let pw = eqtb.dimen(DimenReg::PDF_PAGE_WIDTH);
            let ph = eqtb.dimen(DimenReg::PDF_PAGE_HEIGHT);
            if pw < ph {
                eqtb.set_dimen(DimenReg::PDF_PAGE_WIDTH, ph, true);
                eqtb.set_dimen(DimenReg::PDF_PAGE_HEIGHT, pw, true);
            }
        }
        let pw = eqtb.dimen(DimenReg::PDF_PAGE_WIDTH);
        let ph = eqtb.dimen(DimenReg::PDF_PAGE_HEIGHT);
        let cols = eqtb.count(CountReg::COLUMN_COUNT);

        if !self.tw_overridden_after {
            let def_w = Scaled::from_sp((pw.sp() as f64 * self.scale_x.unwrap_or(0.7)).round() as i32);
            let (tw, hoff) = match (self.left, self.right, self.width) {
                (Some(l), Some(r), _) => (pw - l - r, l),
                (Some(l), None, Some(w)) => (w, l),
                (None, Some(r), Some(w)) => (w, pw - r - w),
                (None, None, Some(w)) => (w, Scaled::from_sp((pw.sp() - w.sp()) / 2)),
                (Some(l), None, None) => (def_w, l),
                (None, Some(r), None) => (def_w, pw - r - def_w),
                (None, None, None) => (def_w, Scaled::from_sp((pw.sp() - def_w.sp()) / 2)),
            };
            if tw > Scaled::from_pt_int(72) && tw < pw {
                eqtb.set_dimen(DimenReg::HOFFSET, hoff.max(Scaled::from_pt_int(12)), true);
                eqtb.set_dimen(DimenReg::FULL_TEXTWIDTH, tw, true);
                if cols >= 2 {
                    let cs = eqtb.dimen(DimenReg::COLUMN_SEP);
                    let cw = Scaled::from_sp(((tw - cs).sp()).max(1) / 2);
                    eqtb.set_dimen(DimenReg::HSIZE, cw, true);
                    eqtb.set_dimen(DimenReg::COLUMNWIDTH, cw, true);
                } else {
                    eqtb.set_dimen(DimenReg::HSIZE, tw, true);
                    eqtb.set_dimen(DimenReg::COLUMNWIDTH, tw, true);
                }
            }
        }

        if !self.th_overridden_after {
            let def_h = Scaled::from_sp((ph.sp() as f64 * self.scale_y.unwrap_or(0.7)).round() as i32);
            let (th, voff) = match (self.top, self.bottom, self.height) {
                (Some(t), Some(b), _) => (ph - t - b, t),
                (Some(t), None, Some(h)) => (h, t),
                (None, Some(b), Some(h)) => (h, ph - b - h),
                (None, None, Some(h)) => (h, Scaled::from_sp(((ph.sp() - h.sp()) as i64 * 2 / 5) as i32)),
                (Some(t), None, None) => (def_h, t),
                (None, Some(b), None) => (def_h, ph - b - def_h),
                (None, None, None) => (def_h, Scaled::from_sp(((ph.sp() - def_h.sp()) as i64 * 2 / 5) as i32)),
            };
            if th > Scaled::from_pt_int(72) && th < ph {
                eqtb.set_dimen(DimenReg::VOFFSET, voff.max(Scaled::from_pt_int(12)), true);
                eqtb.set_dimen(DimenReg::VSIZE, th, true);
            }
        }
        eqtb.set_count(
            LAYOUT_CLASS_REG,
            eqtb.count(LAYOUT_CLASS_REG) | LAYOUT_FLAG_CUSTOM_GEOM,
            true,
        );
    }
}

fn set_layout_box_1col(eqtb: &mut Eqtb, tw: Scaled, th: Scaled, voff_opt: Option<Scaled>) {
    let pw = eqtb.dimen(DimenReg::PDF_PAGE_WIDTH);
    let ph = eqtb.dimen(DimenReg::PDF_PAGE_HEIGHT);
    let eff_tw = tw.min(pw - Scaled::from_pt_int(36));
    let hoff = Scaled::from_sp((pw.sp() - eff_tw.sp()) / 2);
    let voff = voff_opt.unwrap_or_else(|| Scaled::from_sp((ph.sp() - th.sp()).max(36 * 65536) / 2));
    let eff_th = th.min(ph - voff - Scaled::from_pt_int(24));
    eqtb.set_dimen(DimenReg::HOFFSET, hoff, true);
    eqtb.set_dimen(DimenReg::VOFFSET, voff, true);
    eqtb.set_dimen(DimenReg::FULL_TEXTWIDTH, eff_tw, true);
    if eqtb.count(CountReg::COLUMN_COUNT) >= 2 {
        let cs = eqtb.dimen(DimenReg::COLUMN_SEP);
        let cw = Scaled::from_sp(((eff_tw - cs).sp()).max(1) / 2);
        eqtb.set_dimen(DimenReg::HSIZE, cw, true);
        eqtb.set_dimen(DimenReg::COLUMNWIDTH, cw, true);
    } else {
        eqtb.set_dimen(DimenReg::HSIZE, eff_tw, true);
        eqtb.set_dimen(DimenReg::COLUMNWIDTH, eff_tw, true);
    }
    eqtb.set_dimen(DimenReg::VSIZE, eff_th, true);
}

fn set_layout_box_2col(
    eqtb: &mut Eqtb,
    tw: Scaled,
    th: Scaled,
    cs: Scaled,
    voff_opt: Option<Scaled>,
) {
    let pw = eqtb.dimen(DimenReg::PDF_PAGE_WIDTH);
    let ph = eqtb.dimen(DimenReg::PDF_PAGE_HEIGHT);
    let eff_tw = tw.min(pw - Scaled::from_pt_int(36));
    let cw = Scaled::from_sp((eff_tw.sp() - cs.sp()) / 2);
    let hoff = Scaled::from_sp((pw.sp() - eff_tw.sp()) / 2);
    let voff = voff_opt.unwrap_or_else(|| Scaled::from_sp((ph.sp() - th.sp()).max(36 * 65536) / 2));
    let eff_th = th.min(ph - voff - Scaled::from_pt_int(24));
    eqtb.set_count(CountReg::COLUMN_COUNT, 2, true);
    eqtb.set_count(CountReg::FLUSH_BOTTOM, 1, true);
    eqtb.set_dimen(DimenReg::HOFFSET, hoff, true);
    eqtb.set_dimen(DimenReg::VOFFSET, voff, true);
    eqtb.set_dimen(DimenReg::FULL_TEXTWIDTH, eff_tw, true);
    eqtb.set_dimen(DimenReg::COLUMN_SEP, cs, true);
    eqtb.set_dimen(DimenReg::HSIZE, cw, true);
    eqtb.set_dimen(DimenReg::COLUMNWIDTH, cw, true);
    eqtb.set_dimen(DimenReg::VSIZE, eff_th, true);
}

/// Inspect uncommented preamble commands up to `\begin{document}` (before checkpoint 0 is
/// captured) to configure class layout IDs (`amsart`, `llncs`, `elsarticle`, `aa`, `mnras`,
/// `svjour3`, `iopart`, `aastex63`) and common preprint/conference layout packages (`spconf`,
/// `aaai*`, `ijcai*`, `naacl*`, `interspeech*`, `arxiv`, `jheppub`, `jcappub`, `jmlr2e`,
/// `fullpage`, `a4wide`, `setspace`, and full `geometry.sty` margin/body options).
fn configure_preamble_layout(source: &[u8], eqtb: &mut Eqtb) {
    let cap = source.len().min(256 * 1024);
    let mut clean = String::with_capacity(cap.min(8192));
    let mut i = 0usize;
    while i < cap {
        if source[i] == b'%' {
            while i < cap && source[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if source[i] == b'\\' && source[i..cap].starts_with(b"\\begin{document}") {
            break;
        }
        if source[i].is_ascii() {
            clean.push(source[i] as char);
        } else {
            clean.push(' ');
        }
        i += 1;
    }

    fn read_opt_and_arg(s: &str) -> (Option<&str>, Option<&str>, usize) {
        let bytes = s.as_bytes();
        let mut p = 0usize;
        while p < bytes.len() && bytes[p].is_ascii_whitespace() {
            p += 1;
        }
        let mut opt = None;
        if p < bytes.len() && bytes[p] == b'[' {
            let start = p + 1;
            let mut depth = 1usize;
            p += 1;
            while p < bytes.len() && depth > 0 {
                match bytes[p] {
                    b'[' => depth += 1,
                    b']' => depth -= 1,
                    _ => {}
                }
                p += 1;
            }
            if depth == 0 {
                opt = Some(&s[start..p - 1]);
            }
            while p < bytes.len() && bytes[p].is_ascii_whitespace() {
                p += 1;
            }
        }
        let mut arg = None;
        if p < bytes.len() && bytes[p] == b'{' {
            let start = p + 1;
            let mut depth = 1usize;
            p += 1;
            while p < bytes.len() && depth > 0 {
                match bytes[p] {
                    b'{' => depth += 1,
                    b'}' => depth -= 1,
                    _ => {}
                }
                p += 1;
            }
            if depth == 0 {
                arg = Some(&s[start..p - 1]);
            }
        }
        (opt, arg, p)
    }

    let has_opt = |opts: &str, needle: &str| -> bool {
        opts.split(',')
            .any(|tok| tok.trim().eq_ignore_ascii_case(needle))
    };

    let mut geom = PreambleGeometrySpec::default();
    let mut setspace_factor: Option<f64> = None;
    let bytes = clean.as_bytes();
    let mut pos = 0usize;
    while pos < bytes.len() {
        if bytes[pos] != b'\\' {
            pos += 1;
            continue;
        }
        let cmd_start = pos + 1;
        let mut cmd_end = cmd_start;
        while cmd_end < bytes.len() && bytes[cmd_end].is_ascii_alphabetic() {
            cmd_end += 1;
        }
        let cmd = &clean[cmd_start..cmd_end];
        pos = cmd_end;
        match cmd {
            "documentclass" | "documentstyle" => {
                let (opt, arg, adv) = read_opt_and_arg(&clean[pos..]);
                pos += adv;
                if let Some(cls_raw) = arg {
                    let cls_lower = cls_raw
                        .trim()
                        .rsplit('/')
                        .next()
                        .unwrap_or(cls_raw.trim())
                        .to_ascii_lowercase();
                    let opts_s = opt.unwrap_or("");
                    let mut flags = eqtb.count(LAYOUT_CLASS_REG);
                    let cur_kind = flags & 0xFF;
                    if cur_kind == 2
                        && has_opt(opts_s, "preprint")
                        && !has_opt(opts_s, "reprint")
                        && !has_opt(opts_s, "twocolumn")
                    {
                        flags |= LAYOUT_FLAG_REVTEX_PREPRINT;
                        eqtb.set_count(LAYOUT_CLASS_REG, flags, true);
                    } else if cls_lower == "aa" {
                        flags = (flags & !0xFF) | 4;
                        eqtb.set_count(LAYOUT_CLASS_REG, flags, true);
                        if !has_opt(opts_s, "onecolumn") && !has_opt(opts_s, "referee") {
                            eqtb.set_count(CountReg::COLUMN_COUNT, 2, true);
                        }
                    } else if cls_lower == "mnras" {
                        flags = (flags & !0xFF) | 10;
                        eqtb.set_count(LAYOUT_CLASS_REG, flags, true);
                        if !has_opt(opts_s, "onecolumn") {
                            eqtb.set_count(CountReg::COLUMN_COUNT, 2, true);
                        }
                    } else if cur_kind == 0 && eqtb.count(CountReg::STANDARD_CLASS) == 0 {
                        let new_kind = match cls_lower.as_str() {
                            "amsart" | "amsproc" => 5,
                            "llncs" | "lncs" => 6,
                            "svjour3" | "svjour" | "svjour2" => {
                                if has_opt(opts_s, "twocolumn") {
                                    eqtb.set_count(CountReg::COLUMN_COUNT, 2, true);
                                    11
                                } else {
                                    6
                                }
                            }
                            "elsarticle" | "elsart" => {
                                if has_opt(opts_s, "5p") {
                                    eqtb.set_count(CountReg::COLUMN_COUNT, 2, true);
                                    8
                                } else if has_opt(opts_s, "3p") {
                                    if has_opt(opts_s, "twocolumn") {
                                        eqtb.set_count(CountReg::COLUMN_COUNT, 2, true);
                                    }
                                    7
                                } else if has_opt(opts_s, "1p") {
                                    9
                                } else {
                                    eqtb.set_count(CountReg::STANDARD_CLASS, 1, true);
                                    0
                                }
                            }
                            "iopart" => 12,
                            s if s.starts_with("aastex") => {
                                if has_opt(opts_s, "twocolumn") || has_opt(opts_s, "twocolappendix") {
                                    eqtb.set_count(CountReg::COLUMN_COUNT, 2, true);
                                }
                                13
                            }
                            _ => 0,
                        };
                        if new_kind != 0 {
                            flags = (flags & !0xFF) | new_kind;
                            eqtb.set_count(LAYOUT_CLASS_REG, flags, true);
                        }
                    }
                }
            }
            "usepackage" | "RequirePackage" => {
                let (opt, arg, adv) = read_opt_and_arg(&clean[pos..]);
                pos += adv;
                let opts_s = opt.unwrap_or("");
                if let Some(pkgs_raw) = arg {
                    for single in pkgs_raw.split(',').map(|s| s.trim()) {
                        let pkg = single
                            .rsplit('/')
                            .next()
                            .unwrap_or(single)
                            .to_ascii_lowercase();
                        let pt = Scaled::from_pt_f64;
                        let pw = eqtb.dimen(DimenReg::PDF_PAGE_WIDTH);
                        let ph = eqtb.dimen(DimenReg::PDF_PAGE_HEIGHT);
                        match pkg.as_str() {
                            "geometry" => {
                                geom.parse_opts(opts_s, pw, ph);
                            }
                            "fullpage" => {
                                if has_opt(opts_s, "cm") {
                                    set_layout_box_1col(
                                        eqtb,
                                        pw - pt(85.35826),
                                        ph - pt(115.35826),
                                        Some(pt(42.67912)),
                                    );
                                } else {
                                    set_layout_box_1col(
                                        eqtb,
                                        pw - pt(144.54),
                                        ph - pt(174.54),
                                        Some(pt(72.27)),
                                    );
                                }
                                eqtb.set_count(
                                    LAYOUT_CLASS_REG,
                                    eqtb.count(LAYOUT_CLASS_REG) | LAYOUT_FLAG_CUSTOM_GEOM,
                                    true,
                                );
                            }
                            "a4wide" => {
                                set_layout_box_1col(eqtb, pt(424.58624), pt(646.0), None);
                                eqtb.set_count(
                                    LAYOUT_CLASS_REG,
                                    eqtb.count(LAYOUT_CLASS_REG) | LAYOUT_FLAG_CUSTOM_GEOM,
                                    true,
                                );
                            }
                            "arxiv" => {
                                set_layout_box_1col(eqtb, pt(469.755), pt(650.43), Some(pt(72.27)));
                                eqtb.set_dimen(DimenReg::PARINDENT, Scaled::ZERO, true);
                                eqtb.set_skip(SkipReg::PARSKIP, GlueSpec::fixed(pt(5.5)), true);
                                eqtb.set_count(
                                    LAYOUT_CLASS_REG,
                                    eqtb.count(LAYOUT_CLASS_REG) | LAYOUT_FLAG_CUSTOM_GEOM,
                                    true,
                                );
                            }
                            "jheppub" => {
                                set_layout_box_1col(eqtb, pt(442.293), pt(604.003), None);
                                eqtb.set_dimen(DimenReg::PARINDENT, pt(18.0), true);
                                eqtb.set_count(
                                    LAYOUT_CLASS_REG,
                                    eqtb.count(LAYOUT_CLASS_REG) | LAYOUT_FLAG_CUSTOM_GEOM,
                                    true,
                                );
                            }
                            "jcappub" => {
                                set_layout_box_1col(eqtb, pt(440.0), pt(642.0), None);
                                eqtb.set_dimen(DimenReg::PARINDENT, pt(21.6), true);
                                eqtb.set_count(
                                    LAYOUT_CLASS_REG,
                                    eqtb.count(LAYOUT_CLASS_REG) | LAYOUT_FLAG_CUSTOM_GEOM,
                                    true,
                                );
                            }
                            "jmlr2e" | "jmlr" => {
                                set_layout_box_1col(eqtb, pt(433.62), pt(614.295), Some(pt(72.27)));
                                eqtb.set_count(
                                    LAYOUT_CLASS_REG,
                                    eqtb.count(LAYOUT_CLASS_REG) | LAYOUT_FLAG_CUSTOM_GEOM,
                                    true,
                                );
                            }
                            "spconf" => {
                                set_layout_box_2col(
                                    eqtb,
                                    pt(506.459),
                                    pt(651.568),
                                    pt(17.072),
                                    Some(pt(72.27)),
                                );
                                eqtb.set_count(CountReg::STANDARD_CLASS, 0, true);
                                eqtb.set_count(
                                    LAYOUT_CLASS_REG,
                                    eqtb.count(LAYOUT_CLASS_REG)
                                        | LAYOUT_FLAG_CUSTOM_GEOM
                                        | LAYOUT_FLAG_TIMES_FONT,
                                    true,
                                );
                            }
                            s if s == "aaai" || s.starts_with("aaai1") || s.starts_with("aaai2") => {
                                set_layout_box_2col(
                                    eqtb,
                                    pt(505.89),
                                    pt(650.43),
                                    pt(27.101),
                                    Some(pt(72.27)),
                                );
                                eqtb.set_dimen(DimenReg::PARINDENT, pt(10.0), true);
                                eqtb.set_count(CountReg::STANDARD_CLASS, 0, true);
                                eqtb.set_count(
                                    LAYOUT_CLASS_REG,
                                    eqtb.count(LAYOUT_CLASS_REG)
                                        | LAYOUT_FLAG_CUSTOM_GEOM
                                        | LAYOUT_FLAG_TIMES_FONT,
                                    true,
                                );
                            }
                            s if s.starts_with("ijcai") => {
                                set_layout_box_2col(
                                    eqtb,
                                    pt(505.89),
                                    pt(650.43),
                                    pt(18.067),
                                    Some(pt(72.27)),
                                );
                                eqtb.set_dimen(DimenReg::PARINDENT, pt(10.0), true);
                                eqtb.set_count(CountReg::STANDARD_CLASS, 0, true);
                                eqtb.set_count(
                                    LAYOUT_CLASS_REG,
                                    eqtb.count(LAYOUT_CLASS_REG)
                                        | LAYOUT_FLAG_CUSTOM_GEOM
                                        | LAYOUT_FLAG_TIMES_FONT,
                                    true,
                                );
                            }
                            s if s.starts_with("naacl")
                                || s.starts_with("eacl")
                                || s.starts_with("conll")
                                || s.starts_with("coling") =>
                            {
                                set_layout_box_2col(
                                    eqtb,
                                    pt(455.244),
                                    pt(702.783),
                                    pt(17.072),
                                    Some(pt(56.9)),
                                );
                                eqtb.set_dimen(DimenReg::PARINDENT, pt(10.0), true);
                                eqtb.set_count(CountReg::STANDARD_CLASS, 0, true);
                                eqtb.set_count(
                                    LAYOUT_CLASS_REG,
                                    eqtb.count(LAYOUT_CLASS_REG)
                                        | LAYOUT_FLAG_CUSTOM_GEOM
                                        | LAYOUT_FLAG_TIMES_FONT,
                                    true,
                                );
                            }
                            s if s.starts_with("interspeech") => {
                                set_layout_box_2col(
                                    eqtb,
                                    pt(483.697),
                                    pt(668.640),
                                    pt(28.453),
                                    Some(pt(64.0)),
                                );
                                eqtb.set_count(CountReg::STANDARD_CLASS, 0, true);
                                eqtb.set_count(
                                    LAYOUT_CLASS_REG,
                                    eqtb.count(LAYOUT_CLASS_REG)
                                        | LAYOUT_FLAG_CUSTOM_GEOM
                                        | LAYOUT_FLAG_TIMES_FONT,
                                    true,
                                );
                            }
                            "iccv" | "wacv" => {
                                set_layout_box_2col(
                                    eqtb,
                                    pt(496.856),
                                    pt(641.396),
                                    pt(22.584),
                                    Some(pt(72.27)),
                                );
                                eqtb.set_dimen(DimenReg::PARINDENT, pt(12.0), true);
                                eqtb.set_count(CountReg::STANDARD_CLASS, 0, true);
                                eqtb.set_count(
                                    LAYOUT_CLASS_REG,
                                    eqtb.count(LAYOUT_CLASS_REG)
                                        | LAYOUT_FLAG_CUSTOM_GEOM
                                        | LAYOUT_FLAG_TIMES_FONT,
                                    true,
                                );
                            }
                            s if s == "nips"
                                || s.starts_with("nips_")
                                || s.starts_with("corl_")
                                || s.starts_with("neurips") =>
                            {
                                set_layout_box_1col(
                                    eqtb,
                                    pt(397.485),
                                    pt(650.43),
                                    Some(pt(72.27)),
                                );
                                eqtb.set_dimen(DimenReg::PARINDENT, Scaled::ZERO, true);
                                eqtb.set_skip(SkipReg::PARSKIP, GlueSpec::fixed(pt(5.5)), true);
                                eqtb.set_count(
                                    LAYOUT_CLASS_REG,
                                    eqtb.count(LAYOUT_CLASS_REG)
                                        | LAYOUT_FLAG_CUSTOM_GEOM
                                        | LAYOUT_FLAG_TIMES_FONT,
                                    true,
                                );
                            }
                            "setspace" => {
                                if has_opt(opts_s, "doublespacing") {
                                    setspace_factor = Some(1.655);
                                } else if has_opt(opts_s, "onehalfspacing") {
                                    setspace_factor = Some(1.24);
                                }
                            }
                            _ => {}
                        }
                    }
                }
            }
            "geometry" | "newgeometry" => {
                let (_, arg, adv) = read_opt_and_arg(&clean[pos..]);
                pos += adv;
                if let Some(cfg) = arg {
                    let pw = eqtb.dimen(DimenReg::PDF_PAGE_WIDTH);
                    let ph = eqtb.dimen(DimenReg::PDF_PAGE_HEIGHT);
                    geom.parse_opts(cfg, pw, ph);
                }
            }
            "setlength" | "addtolength" => {
                let (_, arg1, adv1) = read_opt_and_arg(&clean[pos..]);
                pos += adv1;
                let (_, _, adv2) = read_opt_and_arg(&clean[pos..]);
                pos += adv2;
                if geom.seen {
                    if let Some(reg_name) = arg1 {
                        let rn = reg_name.trim();
                        if rn == "\\textwidth" || rn == "\\hsize" {
                            geom.tw_overridden_after = true;
                        } else if rn == "\\textheight" || rn == "\\vsize" {
                            geom.th_overridden_after = true;
                        }
                    }
                }
            }
            "onehalfspacing" => {
                setspace_factor = Some(1.24);
            }
            "doublespacing" => {
                setspace_factor = Some(1.655);
            }
            "singlespacing" => {
                setspace_factor = None;
            }
            _ => {}
        }
    }

    geom.apply(eqtb);
    if let Some(factor) = setspace_factor {
        let mut bs = eqtb.skip(SkipReg::BASELINESKIP);
        bs.width = Scaled::from_sp((bs.width.sp() as f64 * factor).round() as i32);
        eqtb.set_skip(SkipReg::BASELINESKIP, bs, true);
    }
}

/// Apply class-specific geometry (measured from pdflatex for `IEEEtran`, `revtex4-2`, `acmart`,
/// `amsart`, `llncs`, `elsarticle`, `aa`, `mnras`, `svjour3`, `iopart`, `aastex63`) and
/// `latex.ltx`'s `\begin{document}` `\columnwidth = \textwidth` synchronization so preamble
/// `\setlength{\textwidth}{...}` takes effect.
fn apply_begin_document_geometry(eqtb: &mut Eqtb) {
    let cls_flags = eqtb.count(LAYOUT_CLASS_REG);
    let cls_kind = cls_flags & 0xFF;
    let custom_geom = (cls_flags & LAYOUT_FLAG_CUSTOM_GEOM) != 0;
    let pw = eqtb.dimen(DimenReg::PDF_PAGE_WIDTH);
    let cols = eqtb.count(CountReg::COLUMN_COUNT);
    let cur_full_tw = eqtb.dimen(DimenReg::FULL_TEXTWIDTH);

    let generic_2col_tw = pw - Scaled::from_pt_f64(97.96);
    let is_untouched_tw = (cur_full_tw - generic_2col_tw).sp().abs() <= Scaled::from_pt_int(1).sp()
        || (cur_full_tw - Scaled::from_pt_int(345)).sp().abs() <= Scaled::from_pt_int(1).sp()
        || (cur_full_tw - Scaled::from_pt_f64(347.12354)).sp().abs() <= Scaled::from_pt_int(1).sp()
        || (cur_full_tw - Scaled::from_pt_int(360)).sp().abs() <= Scaled::from_pt_int(1).sp()
        || (cur_full_tw - Scaled::from_pt_int(390)).sp().abs() <= Scaled::from_pt_int(1).sp();

    if !custom_geom && cls_kind >= 1 && is_untouched_tw {
        let pt = Scaled::from_pt_f64;
        match (cls_kind, cols >= 2) {
            (1, true) => {
                // IEEEtran.cls 2-col (measured from pdflatex): tw=516pt, cw=252pt, cs=12pt, th=696pt, ts=12pt
                set_layout_box_2col(eqtb, pt(516.0), pt(696.0), pt(12.0), Some(pt(52.68)));
                let mut ts = eqtb.skip(SkipReg::TOPSKIP);
                ts.width = pt(12.0);
                eqtb.set_skip(SkipReg::TOPSKIP, ts, true);
                eqtb.set_skip(SkipReg::PARSKIP, GlueSpec::new(Scaled::ZERO, pt(0.9), pt(0.45)), true);
                return;
            }
            (1, false) => {
                // IEEEtran.cls [onecolumn] (measured from pdflatex): tw=516pt, th=696pt, ts=12pt, pi=10pt
                set_layout_box_1col(eqtb, pt(516.0), pt(696.0), Some(pt(52.68)));
                eqtb.set_dimen(DimenReg::PARINDENT, pt(10.0), true);
                let mut ts = eqtb.skip(SkipReg::TOPSKIP);
                ts.width = pt(12.0);
                eqtb.set_skip(SkipReg::TOPSKIP, ts, true);
                return;
            }
            (2, true) => {
                // revtex4-2.cls 2-col (measured from pdflatex): tw=510pt, cw=246pt, cs=18pt, th=672pt, bls=11.5pt
                set_layout_box_2col(eqtb, pt(510.0), pt(672.0), pt(18.0), Some(pt(52.27)));
                if eqtb.count(CountReg::CLASS_PT) <= 10 {
                    eqtb.set_skip(SkipReg::BASELINESKIP, GlueSpec::fixed(pt(11.5)), true);
                }
                return;
            }
            (2, false) => {
                if (cls_flags & LAYOUT_FLAG_REVTEX_PREPRINT) != 0 {
                    // revtex4 [preprint] (measured from pdflatex): tw=468pt, th=665.5pt, pi=15pt, bls=21pt
                    set_layout_box_1col(eqtb, pt(468.0), pt(665.5), Some(pt(56.0)));
                    eqtb.set_dimen(DimenReg::PARINDENT, pt(15.0), true);
                    eqtb.set_skip(SkipReg::BASELINESKIP, GlueSpec::fixed(pt(21.0)), true);
                } else {
                    // revtex4 [onecolumn] (measured from pdflatex): tw=510pt, th=672pt, pi=10pt, bls=11.5pt
                    set_layout_box_1col(eqtb, pt(510.0), pt(672.0), Some(pt(52.27)));
                    eqtb.set_dimen(DimenReg::PARINDENT, pt(10.0), true);
                    if eqtb.count(CountReg::CLASS_PT) <= 10 {
                        eqtb.set_skip(SkipReg::BASELINESKIP, GlueSpec::fixed(pt(11.5)), true);
                    }
                }
                return;
            }
            (3, true) => {
                // acmart.cls sigplan (measured from pdflatex): tw=505.89pt, cw=240.945pt, cs=24pt, th=646pt
                set_layout_box_2col(eqtb, pt(505.89), pt(646.0), pt(24.0), Some(pt(72.27)));
                return;
            }
            (4, true) => {
                // aa.cls (Astronomy & Astrophysics, measured from pdflatex): tw=523.53pt, cw=256.07pt, cs=11.38pt, th=705pt, bls=11pt
                set_layout_box_2col(eqtb, pt(523.531), pt(705.0), pt(11.381), Some(pt(52.0)));
                eqtb.set_skip(SkipReg::BASELINESKIP, GlueSpec::fixed(pt(11.0)), true);
                return;
            }
            (5, _) => {
                // amsart.cls (measured from pdflatex): tw=360pt, th=584pt, pi=12pt, bls=12/13/14pt, \raggedbottom
                set_layout_box_1col(eqtb, pt(360.0), pt(584.0), None);
                eqtb.set_dimen(DimenReg::PARINDENT, pt(12.0), true);
                eqtb.set_count(CountReg::FLUSH_BOTTOM, 0, true);
                let bls = match eqtb.count(CountReg::CLASS_PT) {
                    11 => 13.0,
                    12 => 14.0,
                    _ => 12.0,
                };
                eqtb.set_skip(SkipReg::BASELINESKIP, GlueSpec::fixed(pt(bls)), true);
                return;
            }
            (6, _) => {
                // llncs.cls (measured from pdflatex): tw=347.124pt, th=549.138pt, pi=15pt, \raggedbottom
                set_layout_box_1col(eqtb, pt(347.12354), pt(549.13828), None);
                eqtb.set_dimen(DimenReg::PARINDENT, pt(15.0), true);
                eqtb.set_count(CountReg::FLUSH_BOTTOM, 0, true);
                return;
            }
            (7, true) => {
                // elsarticle [3p,twocolumn] (measured from pdflatex): tw=468pt, cw=222pt, cs=24pt, th=622pt
                set_layout_box_2col(eqtb, pt(468.0), pt(622.0), pt(24.0), None);
                eqtb.set_dimen(DimenReg::PARINDENT, pt(10.0), true);
                return;
            }
            (7, false) => {
                // elsarticle [3p] (measured from pdflatex): tw=468pt, th=622pt
                set_layout_box_1col(eqtb, pt(468.0), pt(622.0), None);
                return;
            }
            (8, _) => {
                // elsarticle [5p] (measured from pdflatex): tw=522pt, cw=252pt, cs=18pt, th=682pt
                set_layout_box_2col(eqtb, pt(522.0), pt(682.0), pt(18.0), None);
                return;
            }
            (9, _) => {
                // elsarticle [1p] (measured from pdflatex): tw=384pt, th=562pt
                set_layout_box_1col(eqtb, pt(384.0), pt(562.0), None);
                return;
            }
            (10, true) => {
                // mnras.cls 2-col: tw=504pt, cw=240pt, cs=24pt, th=682pt
                set_layout_box_2col(eqtb, pt(504.0), pt(682.0), pt(24.0), Some(pt(56.0)));
                return;
            }
            (11, true) => {
                // svjour3 [twocolumn] (measured from pdflatex): tw=495pt, cw=238.96pt, cs=17.07pt, th=665.79pt, bls=12.5pt
                set_layout_box_2col(eqtb, pt(495.0), pt(665.794), pt(17.072), None);
                eqtb.set_skip(SkipReg::BASELINESKIP, GlueSpec::fixed(pt(12.5)), true);
                return;
            }
            (12, _) => {
                // iopart.cls (measured from pdflatex): tw=446.4pt, th=672pt
                set_layout_box_1col(eqtb, pt(446.4), pt(672.0), None);
                return;
            }
            (13, true) => {
                // aastex63 [twocolumn]: tw=513.12pt, cs=28.58pt, th=657.32pt, bls=12.5pt
                set_layout_box_2col(eqtb, pt(513.117), pt(657.319), pt(28.584), None);
                eqtb.set_skip(SkipReg::BASELINESKIP, GlueSpec::fixed(pt(12.5)), true);
                return;
            }
            (13, false) => {
                // aastex63 1-col (measured from pdflatex): tw=513.12pt, th=657.32pt, bls=12.5pt
                set_layout_box_1col(eqtb, pt(513.117), pt(657.319), None);
                eqtb.set_skip(SkipReg::BASELINESKIP, GlueSpec::fixed(pt(12.5)), true);
                return;
            }
            _ => {}
        }
    }

    // latex.ltx `\document`: sync `\columnwidth` and `\hsize` from `\textwidth` if the preamble
    // changed `\textwidth` (`\setlength{\textwidth}{...}`), and apply preamble `\oddsidemargin` / `\topmargin`.
    if cur_full_tw.sp() > 0 {
        let cs = eqtb.dimen(DimenReg::COLUMN_SEP);
        let target_hsize = if cols >= 2 {
            Scaled::from_sp(((cur_full_tw - cs).sp()).max(1) / 2)
        } else {
            cur_full_tw
        };
        let prev_hsize = eqtb.dimen(DimenReg::HSIZE);
        if (target_hsize - prev_hsize).sp().abs() > 4 {
            eqtb.set_dimen(DimenReg::HSIZE, target_hsize, true);
            eqtb.set_dimen(DimenReg::COLUMNWIDTH, target_hsize, true);
            let odd_m = eqtb.dimen(DimenReg::LATEX_ODDSIDEMARGIN);
            if odd_m.sp() != 0 {
                eqtb.set_dimen(
                    DimenReg::HOFFSET,
                    (Scaled::from_pt_f64(72.27) + odd_m).max(Scaled::from_pt_int(18)),
                    true,
                );
            } else if pw > cur_full_tw {
                eqtb.set_dimen(
                    DimenReg::HOFFSET,
                    Scaled::from_sp((pw.sp() - cur_full_tw.sp()) / 2),
                    true,
                );
            }
        } else {
            eqtb.set_dimen(DimenReg::COLUMNWIDTH, prev_hsize, true);
            let odd_m = eqtb.dimen(DimenReg::LATEX_ODDSIDEMARGIN);
            if odd_m.sp() != 0 {
                eqtb.set_dimen(
                    DimenReg::HOFFSET,
                    (Scaled::from_pt_f64(72.27) + odd_m).max(Scaled::from_pt_int(18)),
                    true,
                );
            }
        }
    }
    let top_m = eqtb.dimen(DimenReg::LATEX_TOPMARGIN);
    if top_m.sp() != 0 {
        let hh = eqtb.dimen(DimenReg::LATEX_HEADHEIGHT);
        let hs = eqtb.dimen(DimenReg::LATEX_HEADSEP);
        let head = if (hh + hs).sp() > 0 {
            hh + hs
        } else {
            Scaled::from_pt_int(37)
        };
        eqtb.set_dimen(
            DimenReg::VOFFSET,
            (Scaled::from_pt_f64(72.27) + top_m + head).max(Scaled::from_pt_int(18)),
            true,
        );
    }
}

fn compute_page_visual_hash(
    display_num: i32,
    page_w: Scaled,
    page_h: Scaled,
    page_bg_rgba: Option<u32>,
    elements: &[LayoutElement],
) -> u128 {
    use core::hash::{Hash, Hasher};
    use ferritex_core::DetHasher;

    let mut h1 = DetHasher::with_seed(0x9e37_79b9_7f4a_7c15);
    let mut h2 = DetHasher::with_seed(0xc2b2_ae3d_27d4_eb4f);
    for h in [&mut h1, &mut h2] {
        display_num.hash(h);
        page_w.hash(h);
        page_h.hash(h);
        page_bg_rgba.hash(h);
        elements.len().hash(h);
        for el in elements {
            match el {
                LayoutElement::GlyphRun {
                    x,
                    baseline_y,
                    text,
                    font,
                    width,
                    color_rgba,
                    ..
                } => {
                    0u8.hash(h);
                    x.hash(h);
                    baseline_y.hash(h);
                    text.hash(h);
                    font.hash(h);
                    width.hash(h);
                    color_rgba.hash(h);
                }
                LayoutElement::Rule {
                    x,
                    top_y,
                    width,
                    height,
                    color_rgba,
                    ..
                } => {
                    1u8.hash(h);
                    x.hash(h);
                    top_y.hash(h);
                    width.hash(h);
                    height.hash(h);
                    color_rgba.hash(h);
                }
                LayoutElement::Image {
                    x,
                    top_y,
                    width,
                    height,
                    asset_path,
                    page_num,
                    angle_milli_deg,
                    ..
                } => {
                    2u8.hash(h);
                    x.hash(h);
                    top_y.hash(h);
                    width.hash(h);
                    height.hash(h);
                    asset_path.hash(h);
                    page_num.hash(h);
                    angle_milli_deg.hash(h);
                }
                LayoutElement::VectorGraphic {
                    x,
                    top_y,
                    width,
                    height,
                    ops,
                    ..
                } => {
                    3u8.hash(h);
                    x.hash(h);
                    top_y.hash(h);
                    width.hash(h);
                    height.hash(h);
                    ops.hash(h);
                }
                LayoutElement::LinkAnnotation {
                    x,
                    top_y,
                    width,
                    height,
                    target,
                    border_rgba,
                    ..
                } => {
                    4u8.hash(h);
                    x.hash(h);
                    top_y.hash(h);
                    width.hash(h);
                    height.hash(h);
                    target.hash(h);
                    border_rgba.hash(h);
                }
                LayoutElement::Destination { name, x, top_y } => {
                    5u8.hash(h);
                    name.hash(h);
                    x.hash(h);
                    top_y.hash(h);
                }
            }
        }
    }
    det_hash128(&(h1.finish(), h2.finish()))
}

/// TeX's page builder (tex.web §1005–§1010): at every legal breakpoint the cost is the
/// badness of the page so far plus the penalty there (10^5 for an underfull page, "awful" for
/// an overfull one); the cheapest breakpoint wins, and the search stops at the first overfull
/// page or forced break. Box depths count up to `\maxdepth`. Returns the index of the break
/// item; items before it make the page.
fn find_best_page_break(
    items: &[VItem],
    vsize: Scaled,
    max_depth: Scaled,
    mut has_fn_already: bool,
) -> usize {
    const INF_BAD: i64 = 10_000;
    const DEPLORABLE: i64 = 100_000;
    const AWFUL_BAD: i64 = 0x3FFF_FFFF;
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
        if r > 1290 { INF_BAD } else { (r * r * r + 0x20000) / 0x40000 }
    }
    let mut goal = vsize.sp() as i64;
    let max_depth = max_depth.sp() as i64;
    let mut total: i64 = 0;
    let mut depth: i64 = 0;
    let mut stretch = [0i64; 4];
    let mut shrink: i64 = 0;
    let mut least = AWFUL_BAD;
    let mut best: Option<usize> = None;
    let mut seen_box = false;

    for (i, item) in items.iter().enumerate() {
        let pi = match item {
            VItem::Penalty(p) if seen_box && *p < 10_000 => Some(*p),
            VItem::Glue { .. }
                if seen_box && i > 0 && matches!(items[i - 1], VItem::Line(_) | VItem::Rule { .. }) =>
            {
                Some(0)
            }
            _ => None,
        };
        if let Some(pi) = pi {
            let b = if total < goal {
                if stretch[1] != 0 || stretch[2] != 0 || stretch[3] != 0 {
                    0
                } else {
                    badness(goal - total, stretch[0])
                }
            } else if total - goal > shrink {
                AWFUL_BAD
            } else {
                badness(total - goal, shrink)
            };
            let c = if b < AWFUL_BAD {
                if pi <= -10_000 {
                    pi as i64
                } else if b < INF_BAD {
                    b + pi as i64
                } else {
                    DEPLORABLE
                }
            } else {
                b
            };
            if c <= least {
                least = c;
                best = Some(i);
            }
            if c == AWFUL_BAD || pi <= -10_000 {
                return best.unwrap_or(i).max(1);
            }
        }
        match item {
            VItem::Line(l) => {
                total += depth + l.height.sp() as i64;
                depth = l.depth.sp() as i64;
                if depth > max_depth {
                    total += depth - max_depth;
                    depth = max_depth;
                }
                if !l.footnotes.is_empty() {
                    if !has_fn_already {
                        goal -= Scaled::from_pt_f64(12.0).sp() as i64;
                        has_fn_already = true;
                    }
                    for fl in &l.footnotes {
                        goal -= (fl.height + fl.depth).max(Scaled::from_pt_f64(9.6)).sp() as i64;
                    }
                }
                seen_box = true;
            }
            VItem::Rule { height, .. } => {
                total += depth + height.sp() as i64;
                depth = 0;
                seen_box = true;
            }
            VItem::Glue { spec, .. } => {
                total += depth + spec.width.sp() as i64;
                depth = 0;
                let o = match spec.stretch_order {
                    GlueOrder::Normal => 0,
                    GlueOrder::Fil => 1,
                    GlueOrder::Fill => 2,
                    GlueOrder::Filll => 3,
                };
                stretch[o] += spec.stretch.sp() as i64;
                if spec.shrink_order == GlueOrder::Normal {
                    shrink += spec.shrink.sp() as i64;
                }
            }
            VItem::Penalty(_) => {}
        }
    }
    best.unwrap_or(items.len()).max(1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ferritex_vfs::MemoryVfs;

    fn sample_multipage_paper(vspace_val: &str) -> String {
        let mut s = String::from(
            r#"\documentclass[10pt]{article}
\newcommand{\R}{\mathbf{R}}
\title{Incremental Copy-on-Write Typesetting for Sub-10ms Academic Papers}
\author{A. Researcher \quad B. Systems}
\date{November 2026}
\begin{document}
\maketitle
\begin{abstract}
We present a deterministic fixed-point TeX virtual machine with paged copy-on-write state snapshots.
\end{abstract}
"#,
        );
        for sec in 1..=12 {
            s.push_str(&format!("\\section{{Section {sec}: Theoretical Analysis}}\n"));
            if sec == 6 {
                s.push_str(&format!("\\vspace{{{vspace_val}}}\n"));
            }
            for p in 1..=4 {
                s.push_str(&format!(
                    "In paragraph {p} of section {sec}, we study optimal Knuth--Plass line breaking \
over $\\R^{{d}}$ where the objective $\\sum_{{i=1}}^{{n}} \\frac{{\\alpha_i^2}}{{1 + \\beta_i}} \\leq \\epsilon$ \
converges rapidly under bounded stretch ratios and exact scaled-point arithmetic\\footnote{{Note on section {sec}.{p}.}}.\n\n"
                ));
            }
            s.push_str("\\begin{tabular}{lcc}\n\\toprule\nMetric & Cold & Incremental \\\\\n\\midrule\nLatency & 130ms & 4.8ms \\\\\n\\bottomrule\n\\end{tabular}\n\n");
            s.push_str("\\begin{equation}\n\\mathcal{L}(\\theta) = \\sum_{k=1}^{K} \\frac{\\nabla f_k(\\theta)}{\\sqrt{k + 1}}\n\\end{equation}\n\n");
        }
        s.push_str("\\end{document}\n");
        s
    }

    #[test]
    fn incremental_vspace_edit_with_tables_and_footnotes_matches_cold_bit_for_bit() {
        let vfs = MemoryVfs::new();
        let doc_v1 = sample_multipage_paper("2mm");
        let doc_v2 = sample_multipage_paper("-4mm");
        let doc_v3 = sample_multipage_paper("14mm");

        let mut inc_engine = IncrementalEngine::new(&vfs);
        let cold1 = inc_engine.compile_cold(doc_v1.as_bytes(), &vfs);
        assert!(cold1.stats.total_pages >= 6);

        let upd2 = inc_engine.compile_incremental(doc_v2.as_bytes(), &vfs);
        assert!(upd2.stats.was_incremental);
        assert!(upd2.stats.resumed_from_page >= 2);

        let mut oracle2 = IncrementalEngine::new(&vfs);
        oracle2.compile_cold(doc_v2.as_bytes(), &vfs);
        assert_eq!(inc_engine.pages().len(), oracle2.pages().len());
        for (idx, (p_inc, p_cold)) in inc_engine.pages().iter().zip(oracle2.pages().iter()).enumerate() {
            assert_eq!(
                p_inc.content_hash, p_cold.content_hash,
                "page {} diverged between incremental and cold compile!",
                idx + 1
            );
        }

        let upd3 = inc_engine.compile_incremental(doc_v3.as_bytes(), &vfs);
        assert!(upd3.stats.was_incremental);

        let mut oracle3 = IncrementalEngine::new(&vfs);
        oracle3.compile_cold(doc_v3.as_bytes(), &vfs);
        assert_eq!(inc_engine.pages().len(), oracle3.pages().len());
        for (idx, (p_inc, p_cold)) in inc_engine.pages().iter().zip(oracle3.pages().iter()).enumerate() {
            assert_eq!(p_inc.content_hash, p_cold.content_hash, "page {} diverged!", idx + 1);
        }
    }

    #[test]
    fn incremental_edit_keeps_text_typeset_in_the_preamble() {
        // Text before \begin{document} is an error, but it is typeset; resuming from a
        // checkpoint taken at \begin{document} used to drop it.
        let vfs = MemoryVfs::new();
        // The edit is on page 1, so the incremental run resumes from the checkpoint at
        // \begin{document} (if there is one).
        let doc = |v: &str| {
            let mut s = String::from(
                "\\documentclass{article}\nstray preamble words\n\\begin{document}\nFirst paragraph.\n",
            );
            s.push_str(&format!("\\vspace{{{v}}}\n"));
            for i in 0..40 {
                s.push_str(&format!("Paragraph {i} with enough words to fill a line or two of text.\n\n"));
            }
            s.push_str("\\end{document}\n");
            s
        };
        let mut inc = IncrementalEngine::new(&vfs);
        inc.compile_cold(doc("2mm").as_bytes(), &vfs);
        inc.compile_incremental(doc("9mm").as_bytes(), &vfs);
        let mut cold = IncrementalEngine::new(&vfs);
        cold.compile_cold(doc("9mm").as_bytes(), &vfs);
        assert_eq!(inc.pages().len(), cold.pages().len());
        for (i, (a, b)) in inc.pages().iter().zip(cold.pages()).enumerate() {
            assert_eq!(a.content_hash, b.content_hash, "page {} diverged", i + 1);
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn compiles_authentic_plain_tex_document_from_dumped_rtexfmt() {
        use ferritex_vfs::native::NativeVfs;

        let vfs = NativeVfs::new(".");
        let plain_src = vfs.read_file("plain.tex").expect("plain.tex");
        let (snap, diags) =
            IncrementalEngine::dump_initex_format("plain", &plain_src, &vfs).unwrap();
        assert!(diags.is_empty(), "unexpected diagnostics: {diags:?}");

        let encoded = snap.to_bytes();
        let decoded = FormatSnapshot::from_bytes(&encoded).expect("decode plain.rtexfmt");

        let mut engine = IncrementalEngine::from_format(decoded, &vfs);
        let plain_doc_v1 = br#"
\beginsection 1. Introduction to Plain \TeX\ Formats

\proclaim Theorem 1. Every deterministic equivalence-table checkpoint preserves
sub-millisecond incremental layout across hyphenation, alignments, and insertions.

Consider the classical binomial identity typeset with Plain \TeX's infix macros:
$$
  {n \choose k} = {n! \over k!\,(n - k)!} \leq \sum_{j=0}^{n} \alpha_j
$$

\vskip 4pt
\halign{\bf #\hfil & \quad \hfil #\hfil & \quad \hfil #\cr
  Engine & Format Boot & Incremental Edit\cr
  \noalign{\hrule}
  pdflatex & 130 ms & 130 ms\cr
  Ferritex & 0.4 ms & 1.2 ms\cr}

\footnote{*}{Typeset directly atop unmodified TeX Live plain.tex and hyphen.tex.}
\bye
"#;
        let upd = engine.compile_cold(plain_doc_v1, &vfs);
        assert!(upd.diagnostics.is_empty(), "plain doc diags: {:?}", upd.diagnostics);
        assert_eq!(engine.pages().len(), 1);
        assert!(engine.pages()[0].elements.len() > 20);

        // Verify incremental `\vskip` edit on top of `plain.rtexfmt`!
        let plain_doc_v2 = String::from_utf8_lossy(plain_doc_v1).replace("\\vskip 4pt", "\\vskip -3pt");
        let inc_upd = engine.compile_incremental(plain_doc_v2.as_bytes(), &vfs);
        assert!(inc_upd.stats.was_incremental);
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn compiles_arxiv_math_paper_with_pdflatex_format_and_bbl() {
        use ferritex_vfs::native::NativeVfs;

        let manifest_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let examples_dir = manifest_dir.join("../../examples");
        let vfs = NativeVfs::new(&examples_dir);

        let ini_src = vfs.read_file("pdflatex.ini").expect("pdflatex.ini");
        let (snap, diags) =
            IncrementalEngine::dump_initex_format("pdflatex", &ini_src, &vfs).unwrap();
        // The boot is clean except for the Greek hyphenation loaders: Ferritex's lexer reads
        // UTF-8 as characters, so `loadhyph-grc/-el-*.tex` take their Unicode-engine branch
        // (pdfTeX reads bytes) and set \lccode of code points above 255.
        const TOLERATED: &[&str] = &[
            "loadhyph-grc.tex",
            "loadhyph-el-monoton.tex",
            "loadhyph-el-polyton.tex",
        ];
        let diags: Vec<_> = diags.iter()
            .filter(|d| !TOLERATED.contains(&d.file.as_str()))
            .collect();
        assert!(diags.is_empty(), "pdflatex.ini diags: {diags:?}");

        let paper_src =
            std::fs::read_to_string(examples_dir.join("arxiv_math_paper.tex")).expect("read paper");
        let mut engine = IncrementalEngine::from_format(snap.clone(), &vfs);
        let upd = engine.compile_cold(paper_src.as_bytes(), &vfs);
        assert!(
            upd.diagnostics.is_empty(),
            "unexpected arxiv_math_paper diagnostics: {:?}",
            upd.diagnostics
        );
        assert!(engine.pages().len() >= 2);

        // Reconstruct text across kerned glyph runs & soft line-break hyphens and verify!
        let mut all_text = String::new();
        for p in engine.pages() {
            let mut prev_end_x: Option<(Scaled, Scaled)> = None;
            for el in &p.elements {
                if let LayoutElement::GlyphRun {
                    x,
                    baseline_y,
                    text,
                    width,
                    ..
                } = el
                {
                    if let Some((end_x, prev_y)) = prev_end_x {
                        if (*baseline_y - prev_y).sp().abs() > Scaled::from_pt_int(2).sp()
                            || (*x - end_x) > Scaled::from_pt_f64(1.8)
                        {
                            all_text.push(' ');
                        }
                    }
                    all_text.push_str(text);
                    prev_end_x = Some((*x + *width, *baseline_y));
                }
            }
            all_text.push(' ');
        }
        // Glyph runs hold TeX's ligatures as Unicode ligature characters.
        let all_text = all_text
            .replace('\u{FB00}', "ff")
            .replace('\u{FB01}', "fi")
            .replace('\u{FB02}', "fl")
            .replace('\u{FB03}', "ffi")
            .replace('\u{FB04}', "ffl");
        let dehyphenated = all_text.replace("- ", "");
        assert!(dehyphenated.contains("[EKR61]"), "expected [EKR61] in: {dehyphenated}");
        assert!(dehyphenated.contains("[Sz78]"), "expected [Sz78] in: {dehyphenated}");
        assert!(dehyphenated.contains("Definition 1.1"), "expected Definition 1.1 in: {dehyphenated}");
        assert!(dehyphenated.contains("Theorem 1.2"), "expected Theorem 1.2 in: {dehyphenated}");
        assert!(dehyphenated.contains("Proof of Theorem 1.2"), "expected Proof of Theorem 1.2 in: {dehyphenated}");
        assert!(dehyphenated.contains("Equation (1)"), "expected Equation (1) in: {dehyphenated}");
        assert!(dehyphenated.contains("Lemma 2.1"), "expected Lemma 2.1 in: {dehyphenated}");
        assert!(dehyphenated.contains("Main Spectral Conjecture."), "expected theorem* in: {dehyphenated}");
        assert!(dehyphenated.contains("As summarized in Table 1"), "expected As summarized in Table 1 in: {dehyphenated}");

        // Verify incremental `\vspace` mutation matches fresh cold compile bit-for-bit!
        let paper_v2 = paper_src.replace("\\vspace{2.0mm}", "\\vspace{12.5mm}");
        let inc_upd = engine.compile_incremental(paper_v2.as_bytes(), &vfs);
        assert!(inc_upd.stats.was_incremental);

        let mut oracle = IncrementalEngine::from_format(snap, &vfs);
        oracle.compile_cold(paper_v2.as_bytes(), &vfs);
        assert_eq!(engine.pages().len(), oracle.pages().len());
        for (i, (a, b)) in engine.pages().iter().zip(oracle.pages().iter()).enumerate() {
            assert_eq!(a.content_hash, b.content_hash, "page {} hash mismatch!", i + 1);
        }
    }

    #[test]
    fn compiles_twocolumn_ml_paper_with_tikz_xobjects_links_and_memoization() {
        use ferritex_vfs::native::NativeVfs;

        let examples_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
        let vfs = NativeVfs::new(&examples_dir);
        let paper_src =
            std::fs::read_to_string(examples_dir.join("arxiv_ml_twocol.tex")).expect("read ml paper");

        let mut engine = IncrementalEngine::new(&vfs);
        let upd = engine.compile_cold(paper_src.as_bytes(), &vfs);
        assert!(
            upd.diagnostics.is_empty(),
            "unexpected arxiv_ml_twocol diagnostics: {:?}",
            upd.diagnostics
        );
        assert!(engine.pages().len() >= 2, "expected >= 2 pages");

        let mut saw_left_col = false;
        let mut saw_right_col = false;
        let mut image_paths = Vec::new();
        let mut tikz_op_count = 0usize;
        let mut ext_links = 0usize;
        let mut int_links = 0usize;
        let mut dest_count = 0usize;
        let mut outline_count = 0usize;

        for p in engine.pages() {
            outline_count += p.outlines.len();
            for el in &p.elements {
                match el {
                    LayoutElement::GlyphRun { x, .. } => {
                        if *x < Scaled::from_pt_int(140) {
                            saw_left_col = true;
                        } else if *x > Scaled::from_pt_int(310) {
                            saw_right_col = true;
                        }
                    }
                    LayoutElement::Image { asset_path, .. } => {
                        image_paths.push(asset_path.clone());
                    }
                    LayoutElement::VectorGraphic { ops, .. } => {
                        tikz_op_count += ops.len();
                    }
                    LayoutElement::LinkAnnotation { target, .. } => match target {
                        LinkTarget::ExternalUrl(_) => ext_links += 1,
                        LinkTarget::InternalDest(_) => int_links += 1,
                    },
                    LayoutElement::Destination { .. } => dest_count += 1,
                    _ => {}
                }
            }
        }

        assert!(saw_left_col && saw_right_col, "expected two-column x positions");
        assert!(
            image_paths.iter().any(|p| p.ends_with("attn_heatmap.png")),
            "missing PNG XObject in {image_paths:?}"
        );
        assert!(
            image_paths.iter().any(|p| p.ends_with("token_spectrum.jpg")),
            "missing JPEG XObject in {image_paths:?}"
        );
        assert!(
            image_paths.iter().any(|p| p.ends_with("scaling_curve.pdf")),
            "missing PDF Form XObject in {image_paths:?}"
        );
        assert!(tikz_op_count >= 10, "expected TikZ vector ops, got {tikz_op_count}");
        assert!(ext_links >= 2, "expected external URL links, got {ext_links}");
        assert!(int_links >= 6, "expected internal ref/cite links, got {int_links}");
        assert!(dest_count >= 5, "expected anchor destinations, got {dest_count}");
        assert!(outline_count >= 2, "expected PDF bookmarks, got {outline_count}");

        // Incremental `\vspace` edit reuses memoized TikZ + image boxes AND matches cold oracle bit-for-bit!
        let paper_v2 = paper_src.replace("\\vspace{2.0mm}", "\\vspace{9.5mm}");
        let inc_upd = engine.compile_incremental(paper_v2.as_bytes(), &vfs);
        assert!(inc_upd.stats.was_incremental);
        assert!(
            inc_upd.stats.memoized_boxes_reused >= 1,
            "expected box memoization cache hit on incremental reflow"
        );

        let mut oracle = IncrementalEngine::new(&vfs);
        oracle.compile_cold(paper_v2.as_bytes(), &vfs);
        assert_eq!(engine.pages().len(), oracle.pages().len());
        for (i, (a, b)) in engine.pages().iter().zip(oracle.pages().iter()).enumerate() {
            assert_eq!(a.content_hash, b.content_hash, "page {} hash mismatch!", i + 1);
        }
    }

    #[test]
    fn compiles_microtype_algorithmic_lstlisting_braket_siunitx_and_appendix() {
        let vfs = ferritex_vfs::MemoryVfs::new();
        vfs.insert_file(
            "appendix_extra.tex",
            br#"\section{Supplementary Bounds}\label{app:bounds}
For gate error $\epsilon = \num{1.25e-4}$ at temperature \SI{15}{\milli\kelvin} and angle \ang{45},
the Hamiltonian expectation $\mel{\psi_0}{H}{\psi_0}$ converges smoothly."#
                .to_vec(),
        );

        let src = r#"\documentclass[twocolumn]{revtex4-2}
\usepackage{microtype}
\usepackage{amsmath,amssymb,braket,physics,siunitx,algorithm,algpseudocode,listings,hyperref,cleveref}
\title{Variational Quantum Algorithms with Microtype}
\author{A. Researcher}
\affiliation{Institute for Quantum Computing}
\begin{document}
\maketitle
\section{Formulation}\label{sec:form}
As shown by \citet{preskill2018quantum}, preparing $\ket{\psi(\theta)}$ with overlap $\braket{\phi|\psi(\theta)}$
at \SI{4.85}{\giga\hertz} (\verb|gate_id % 2 == 0 # raw_check|) satisfies \Cref{alg:vqe,lst:kernel,app:bounds}:
\begin{equation}
U(\theta) = \begin{bmatrix} \cos\theta & -\sin\theta \\ \sin\theta & \cos\theta \end{bmatrix},
\quad
f(x) = \begin{cases} \pdv{E}{\theta} & x \geq 0 \\ 0 & x < 0 \end{cases}
\end{equation}
\vspace{2mm}
\begin{algorithm}[h]
\caption{Adaptive VQE Loop}\label{alg:vqe}
\begin{algorithmic}[1]
\Require Ansatz state $\ket{\psi_0}$, tolerance $\tau$
\Ensure Optimal parameters $\theta^*$
\For{$k = 1, \dots, K$}
  \State $g_k \gets \pdv{\mathcal{L}}{\theta}$ \Comment{analytic parameter shift}
  \If{$\norm{g_k} < \tau$}
    \Return $\theta_k$
  \ElsIf{$k > 10$}
    \State $\theta_{k+1} \gets \theta_k - \eta g_k$
  \EndIf
\EndFor
\end{algorithmic}
\end{algorithm}
\begin{lstlisting}[caption={Hamiltonian Dispatch Kernel},label=lst:kernel,numbers=left]
fn apply_rz(state: &mut [f64], theta: f64) { // #raw %comment $ok
    state[0] *= theta.cos();
}
\end{lstlisting}
\appendix
\include{appendix_extra}
\end{document}
"#;

        let mut engine = IncrementalEngine::new(&vfs);
        let cold = engine.compile_cold(src.as_bytes(), &vfs);
        assert!(
            cold.diagnostics.is_empty(),
            "unexpected VM diagnostics: {:?}",
            cold.diagnostics
        );
        assert!(engine.pages().len() >= 2);

        let mut all_text = String::new();
        // Every glyph, math ones (raw TFM codes) decoded, without spaces.
        let mut glyphs = String::new();
        let mut saw_typewriter = false;
        for p in engine.pages() {
            for el in &p.elements {
                if let LayoutElement::GlyphRun { text, font, .. } = el {
                    all_text.push_str(text);
                    all_text.push(' ');
                    glyphs.extend(text.chars().filter(|c| *c != ' ').map(|c| {
                        match ferritex_core::math_glyphs::raw_glyph_code(c) {
                            Some(code) => ferritex_core::math_glyphs::raw_glyph_unicode(font.style, code),
                            None => c,
                        }
                    }));
                    if font.style == FontStyle::Typewriter {
                        saw_typewriter = true;
                    }
                }
            }
        }
        assert!(saw_typewriter, "expected monospaced Typewriter glyphs from \\verb and lstlisting");
        assert!(
            all_text.contains("Algorithm 1 Adaptive VQE Loop"),
            "missing Algorithm 1 caption in: {all_text}"
        );
        assert!(all_text.contains("Listing 1:"), "missing Listing 1 caption in: {all_text}");
        // siunitx sets the quantity in math, like pdfTeX.
        assert!(glyphs.contains("4.85GHz"), "missing \\SI GHz output in: {glyphs}");
        assert!(all_text.contains("Preskill et al."), "missing \\citet output in: {all_text}");
        assert!(
            glyphs.contains("#raw") && glyphs.contains("%comment$ok"),
            "verbatim comment mangled in: {glyphs}"
        );
        assert!(
            all_text.contains("Algorithm 1, Listing 1, and Appendix A"),
            "expected heterogeneous \\Cref in: {all_text}"
        );
        assert!(all_text.contains("Appendix A") || all_text.contains("A Supplementary Bounds"), "missing Appendix A in: {all_text}");

        // Verify incremental `\vspace` parity against cold oracle!
        let edited = src.replace("\\vspace{2mm}", "\\vspace{8mm}");
        let inc = engine.compile_incremental(edited.as_bytes(), &vfs);
        assert!(inc.stats.was_incremental);
        let mut oracle = IncrementalEngine::new(&vfs);
        oracle.compile_cold(edited.as_bytes(), &vfs);
        assert_eq!(engine.pages().len(), oracle.pages().len());
        for (a, b) in engine.pages().iter().zip(oracle.pages().iter()) {
            assert_eq!(a.content_hash, b.content_hash);
        }
    }

    #[test]
    fn wave1_arxiv_inlining_url_percent_let_norm_and_incremental_oracle() {
        let vfs = MemoryVfs::new();
        let src = r#"\documentclass[twocolumn]{IEEEtran}
\usepackage{amsmath,amssymb,bm,mathtools,multirow,array,tabularx,xspace,enumitem,comment,url}
\let\euclnorm\norm
\renewcommand{\norm}[1]{\ensuremath{\euclnorm{#1}_g}}
\DeclarePairedDelimiter{\ceil}{\lceil}{\rceil}
\newcommand{\sysname}{\textsc{Ferritex}\xspace}
\newenvironment{remarkbox}[1]{\par\noindent\textbf{#1:} }{\par}
\ifCLASSINFOpdf
\newcommand{\modecheck}{PDFMODE}
\else
\newcommand{\modecheck}{DVIMODE}
\fi
\title{High-Speed Native Package Inlining}
\author{\IEEEauthorblockN{Ada Lovelace\IEEEauthorrefmark{1}}\IEEEauthorblockA{Analytical Lab}}
\begin{document}
\maketitle
\IEEEPARstart{W}{e} evaluate \sysname in {\em italic} and \modecheck.
Link: \url{https://link.springer.com/article/10.1007%2Fs10732-018-9396-7}.
Math: $\norm{\bm{x}}^2 + \ceil{y} + \mathbbm{1}$.
\begin{comment}
SECRET_DRAFT_COMMENT_MUST_NOT_APPEAR
\end{comment}
\vspace{2mm}
\begin{remarkbox}{Key Observation}
User environments expand cleanly across checkpoints.
\end{remarkbox}
\begin{enumerate}[(a),noitemsep]
\item First sub-claim.
\item Second sub-claim.
\end{enumerate}
\begin{tabular}{lcc}
\hline
\multicolumn{3}{c}{Benchmark Summary} \\
\cline{1-3}
\multirow{2}{*}{Engine} & Speed & Recall \\
 & 9x & 0.90 \\
\hline
\end{tabular}
\end{document}
"#;
        let mut engine = IncrementalEngine::new(&vfs);
        let cold = engine.compile_cold(src.as_bytes(), &vfs);
        let errs: Vec<_> = cold
            .diagnostics
            .iter()
            .filter(|d| d.severity == ferritex_vm::Severity::Error)
            .collect();
        assert!(errs.is_empty(), "unexpected errors: {errs:?}");
        assert!(
            cold.diagnostics.is_empty(),
            "unexpected warnings: {:?}",
            cold.diagnostics
        );

        let mut all_text = String::new();
        for p in engine.pages() {
            for el in &p.elements {
                if let LayoutElement::GlyphRun { text, .. } = el {
                    all_text.push_str(text);
                    all_text.push(' ');
                }
            }
        }
        assert!(all_text.contains("PDFMODE"), "expected \\ifCLASSINFOpdf true branch in: {all_text}");
        assert!(all_text.contains("%2Fs10732"), "expected percent-encoded URL intact in: {all_text}");
        assert!(!all_text.contains("SECRET_DRAFT_COMMENT"), "comment env leaked into: {all_text}");
        assert!(!all_text.contains("noitemsep"), "enumerate options leaked into: {all_text}");
        assert!(all_text.contains("(a)"), "expected (a) enumerate marker in: {all_text}");
        assert!(all_text.contains("Benchmark Summary"), "expected \\multicolumn header in: {all_text}");
        assert!(!all_text.contains("1-3"), "\\cline range leaked into: {all_text}");

        let edited = src.replace("\\vspace{2mm}", "\\vspace{6mm}");
        let inc = engine.compile_incremental(edited.as_bytes(), &vfs);
        assert!(inc.stats.was_incremental);
        let mut oracle = IncrementalEngine::new(&vfs);
        oracle.compile_cold(edited.as_bytes(), &vfs);
        assert_eq!(engine.pages().len(), oracle.pages().len());
        for (a, b) in engine.pages().iter().zip(oracle.pages().iter()) {
            assert_eq!(a.content_hash, b.content_hash);
        }
    }

    #[test]
    fn wave2_arxiv_inlining_math_moving_args_newif_algo2e_and_incremental() {
        let vfs = ferritex_vfs::MemoryVfs::new();
        let mut engine = IncrementalEngine::new(&vfs);
        let src = r#"\documentclass[twocolumn]{IEEEtran}
\usepackage{amsmath,amssymb,algorithm2e,ifthen,tikz,acronym}
\newif\ifcameraready
\camerareadytrue
\newboolean{showextra}
\setboolean{showextra}{true}
\DeclareMathAlphabet{\mathpzc}{OT1}{pzc}{m}{it}
\SetKwInOut{Parameter}{Parameter}
\newacronym{sgd}{SGD}{Stochastic Gradient Descent}
\let\eps\varepsilon
\AtBeginDocument{\newcommand{\hookword}{HOOKOK}}
\title{Convergence of $\alpha/\beta$ Methods}
\author{Alice$^{\dagger}$ and Bob$^{\ast}$}
\begin{document}
\maketitle
\section{Bounds for $\lambda \in \mathbb{R}$ and \texorpdfstring{$\Sigma$}{Sigma}}
\ifcameraready CAMREADY \else DRAFT \fi
\ifthenelse{\boolean{showextra}}{IFTHENOK}{IFTHENBAD}
\makeatletter\@ifundefined{nosuchcommandxyz}{UNDEFOK}{UNDEFBAD}\makeatother
\hookword{} and \acf{sgd} with \underline{underlined text} and $\eps > 0$.\footnote{Recall $v \in Q$ with $\frac{1}{k}$ and $q^\dagger$.}
\begin{IEEEeqnarray}{rCl}
  S^{n-1} &\xrightarrow[\text{sub}]{\iota}& \mathpzc{F}(x) + \Box + \nicefrac{1}{2}
\end{IEEEeqnarray}
\begin{algorithm}[h]
\KwIn{Matrix $A \in \mathbb{R}^{n\times n}$}
\KwOut{Vector $y$}
\Parameter{Step $\eta$}
\For(outer loop){$i = 1$ \KwTo $n$}{
  \eIf{$x_i > 0$}{\Return $x_i$}{y \leftarrow 0}
}
\caption{Fast solver}
\end{algorithm}
\begin{tikzpicture}
\draw[color=black] (0,0) rectangle (1,1);
\draw[color=black,anchor=north west] node at (0.5,0.5) {obs};
\end{tikzpicture}
\clearpage
{\fontsize{9}{11}\selectfont\linespread{1.05}Second page with \acp{sgd} and \vspace{2mm} marker.\qed}
\end{document}
"#;
        let cold = engine.compile_cold(src.as_bytes(), &vfs);
        assert!(
            cold.diagnostics.is_empty(),
            "expected zero errors/warnings, got: {:?}",
            cold.diagnostics
        );

        let mut all_text = String::new();
        for p in engine.pages() {
            for el in &p.elements {
                if let LayoutElement::GlyphRun { text, .. } = el {
                    all_text.push_str(text);
                    all_text.push(' ');
                }
            }
        }
        assert!(all_text.contains("CAMREADY"), "missing \\newif true branch: {all_text}");
        assert!(all_text.contains("IFTHENOK"), "missing \\ifthenelse branch: {all_text}");
        assert!(all_text.contains("UNDEFOK"), "missing \\@ifundefined branch: {all_text}");
        assert!(all_text.contains("HOOKOK"), "missing \\AtBeginDocument hook: {all_text}");
        assert!(all_text.contains("Stochastic Gradient Descent"), "missing \\acf expansion: {all_text}");
        assert!(all_text.contains("SGDs"), "missing \\acp plural on page 2: {all_text}");

        let edited = src.replace("\\vspace{2mm}", "\\vspace{7mm}");
        let inc = engine.compile_incremental(edited.as_bytes(), &vfs);
        assert!(inc.stats.was_incremental);
        let mut oracle = IncrementalEngine::new(&vfs);
        oracle.compile_cold(edited.as_bytes(), &vfs);
        assert_eq!(engine.pages().len(), oracle.pages().len());
        for (a, b) in engine.pages().iter().zip(oracle.pages().iter()) {
            assert_eq!(a.content_hash, b.content_hash);
        }
    }

    #[test]
    fn amsart_llncs_spconf_and_geometry_fidelity_and_incremental_parity() {
        let vfs = MemoryVfs::new();

        // 1. amsart: deferred abstract before \maketitle, uppercase title/author, run-in \subsection,
        //    \address printed at \end{document}, and incremental == cold checkpoint parity.
        let ams_src = r#"\documentclass{amsart}
\title{Spectral Gaps on Graphs}
\author{Jane Doe}
\address{Department of Mathematics, Example Institute}
\begin{document}
\begin{abstract}
We establish sharp bounds.
\end{abstract}
\maketitle
\section{Main Result}
First paragraph text here.
\subsection{Key Lemma}
Inline subsection body text.
\newpage
Second page body paragraph before end addresses.
\end{document}
"#;
        let mut ams_eng = IncrementalEngine::new(&vfs);
        ams_eng.compile_cold(ams_src.as_bytes(), &vfs);
        assert_eq!(ams_eng.pages().len(), 2);
        let mut p1_txt = String::new();
        let mut p2_txt = String::new();
        for el in &ams_eng.pages()[0].elements {
            if let LayoutElement::GlyphRun { text, .. } = el {
                p1_txt.push_str(text);
                p1_txt.push(' ');
            }
        }
        for el in &ams_eng.pages()[1].elements {
            if let LayoutElement::GlyphRun { text, .. } = el {
                p2_txt.push_str(text);
                p2_txt.push(' ');
            }
        }
        assert!(p1_txt.contains("SPECTRAL GAPS ON GRAPHS"), "amsart uppercase title: {p1_txt}");
        assert!(p1_txt.contains("JANE DOE"), "amsart uppercase author: {p1_txt}");
        assert!(p1_txt.contains("Abstract."), "amsart inline Abstract.: {p1_txt}");
        assert!(p1_txt.contains("Key Lemma."), "amsart run-in subsection period: {p1_txt}");
        assert!(
            !p1_txt.contains("DEPARTMENT OF MATHEMATICS"),
            "amsart address must be deferred to end of document: {p1_txt}"
        );
        assert!(
            p2_txt.contains("DEPARTMENT OF MATHEMATICS"),
            "amsart address must appear at end of document on page 2: {p2_txt}"
        );

        let ams_edited = ams_src.replace("Second page body paragraph", "Updated second page body");
        let upd = ams_eng.compile_incremental(ams_edited.as_bytes(), &vfs);
        assert!(upd.stats.was_incremental);
        let mut ams_oracle = IncrementalEngine::new(&vfs);
        ams_oracle.compile_cold(ams_edited.as_bytes(), &vfs);
        assert_eq!(ams_eng.pages().len(), ams_oracle.pages().len());
        for (a, b) in ams_eng.pages().iter().zip(ams_oracle.pages().iter()) {
            assert_eq!(a.content_hash, b.content_hash);
        }

        // 2. spconf on article: switches to 2-column conference geometry.
        let spconf_src = r#"\documentclass{article}
\usepackage{spconf}
\begin{document}
Column one text.
\newpage
Column two text on the same shipped page.
\end{document}
"#;
        let mut sp_eng = IncrementalEngine::new(&vfs);
        sp_eng.compile_cold(spconf_src.as_bytes(), &vfs);
        assert_eq!(
            sp_eng.pages().len(),
            1,
            "spconf two-column mode should place two columns on page 1"
        );

        // 3. geometry.sty left/right/top/bottom options + subsequent \setlength{\textwidth} override.
        let mut eq = Eqtb::new();
        eq.set_dimen(DimenReg::PDF_PAGE_WIDTH, Scaled::from_pt_f64(614.295), true);
        eq.set_dimen(DimenReg::PDF_PAGE_HEIGHT, Scaled::from_pt_f64(794.97), true);
        let geom_pre = br#"\documentclass[12pt]{article}
\usepackage[left=1in, right=1in, top=1in, bottom=1in]{geometry}
\begin{document}"#;
        configure_preamble_layout(geom_pre, &mut eq);
        let tw_pt = eq.dimen(DimenReg::FULL_TEXTWIDTH).to_pt_f64();
        let th_pt = eq.dimen(DimenReg::VSIZE).to_pt_f64();
        assert!((tw_pt - (614.295 - 144.54)).abs() < 0.05, "tw={tw_pt}");
        assert!((th_pt - (794.97 - 144.54)).abs() < 0.05, "th={th_pt}");

        let mut eq2 = Eqtb::new();
        eq2.set_dimen(DimenReg::PDF_PAGE_WIDTH, Scaled::from_pt_f64(614.295), true);
        eq2.set_dimen(DimenReg::PDF_PAGE_HEIGHT, Scaled::from_pt_f64(794.97), true);
        eq2.set_dimen(DimenReg::FULL_TEXTWIDTH, Scaled::from_pt_f64(433.62), true);
        let geom_override = br#"\documentclass[12pt]{article}
\usepackage[left=3.5cm, right=2cm, top=3.5cm, bottom=3cm]{geometry}
\setlength{\textwidth}{6in}
\begin{document}"#;
        configure_preamble_layout(geom_override, &mut eq2);
        assert!(
            (eq2.dimen(DimenReg::FULL_TEXTWIDTH).to_pt_f64() - 433.62).abs() < 0.05,
            "subsequent \\setlength{{\\textwidth}} must not be overwritten by earlier \\usepackage{{geometry}}"
        );
    }
}
