//! `IncrementalEngine`: cold and incremental compiles, checkpoints, early cutoff, span shifting.

use super::*;

/// Apply the job's name and date to a fresh VM (TeX's `fix_date_and_time` at job start).
pub(in crate::engine) fn start_job(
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
            algo_cfg: AlgoPkgConfig::default(),
            toc_entries: Vec::new(),
            has_table_of_contents: false,
            has_chapters: false,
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
            algo_cfg: AlgoPkgConfig::default(),
            toc_entries: Vec::new(),
            has_table_of_contents: false,
            has_chapters: false,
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

    pub(in crate::engine) fn record_input_deps(&mut self, names: &[String], vfs: &dyn VirtualFileSystem) {
        for name in names {
            let h = vfs.read_file(name).map_or(0, |b| det_hash64(&b[..]));
            match self.input_deps.iter_mut().find(|(n, _)| n == name) {
                Some(entry) => entry.1 = h,
                None => self.input_deps.push((name.clone(), h)),
            }
        }
    }

    pub(in crate::engine) fn input_deps_changed(&self, vfs: &dyn VirtualFileSystem) -> bool {
        self.input_deps
            .iter()
            .any(|(name, h)| vfs.read_file(name).map_or(0, |b| det_hash64(&b[..])) != *h)
    }

    pub fn compile_cold(
        &mut self,
        source: &[u8],
        vfs: &dyn VirtualFileSystem,
    ) -> IncrementalUpdate {
        self.compile_cold_with_parallel(source, vfs, parallel::parallel_pass2_enabled())
    }

    /// Cold compile with Pass 2 forced onto the single-threaded serial path (reference oracle).
    pub fn compile_cold_serial(
        &mut self,
        source: &[u8],
        vfs: &dyn VirtualFileSystem,
    ) -> IncrementalUpdate {
        self.compile_cold_with_parallel(source, vfs, false)
    }

    /// Cold compile allowing explicit control over multi-core checkpoint-sharded Pass 2.
    pub fn compile_cold_with_parallel(
        &mut self,
        source: &[u8],
        vfs: &dyn VirtualFileSystem,
        allow_parallel_pass2: bool,
    ) -> IncrementalUpdate {
        let total_clock = PerfClock::start();
        let src_arc: Arc<[u8]> = Arc::from(source);
        self.current_source = Arc::clone(&src_arc);
        self.timeline.clear();
        self.pages.clear();

        let base_macros = self.macros.clone();
        let base_fonts = self.fonts.clone();

        let eqtb = self
            .base_eqtb
            .as_ref()
            .cloned()
            .unwrap_or_else(Eqtb::new);
        let has_preloaded_format = self.base_eqtb.is_some();
        // TeX mode: no checkpoint-sharded Pass 2 yet (it re-runs the native page builder).
        let allow_parallel_pass2 = allow_parallel_pass2 && eqtb.count(CountReg::TEX_OUTPUT_ROUTINE) == 0;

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
        vm.toc_entries = self.toc_entries.clone();
        vm.has_table_of_contents = self.has_table_of_contents;
        vm.has_chapters = self.has_chapters;
        vm.mount_main_source(src_arc, 0, 1);

        let mut stomach = StomachBuilder::new(0);
        let mut new_checkpoints: Vec<Checkpoint<EngineCarryover>> = Vec::new();
        let mut pass1_meta: Vec<parallel::Pass1CpMeta> = Vec::new();
        let mut meta_tracker = parallel::Pass1MetaTracker::new(&base_fonts);
        let mut in_document_seen = false;
        let mut post_begin_doc_slots_len = base_fonts.slots().len();
        if has_preloaded_format {
            // Plain TeX starts typesetting immediately at byte 0 without `\begin{document}`
            let co = snapshot_carryover(&stomach, &vm, ScannerState::NewLine);
            new_checkpoints.push(Checkpoint::capture(0, 0, 1, &vm.eqtb, co));
            if allow_parallel_pass2 {
                pass1_meta.push(meta_tracker.capture(&vm, in_document_seen));
            }
        }

        let mut first_page_us = 0u64;

        while let Some(cmd) = vm.next_layout_command() {
            let is_end = matches!(cmd, StomachCommand::EndDocument);
            let is_begin_doc = matches!(cmd, StomachCommand::BeginDocument { .. });
            if is_begin_doc {
                in_document_seen = true;
                vm.sync_begin_document_spacing();
                activate_class_fonts(&mut vm.eqtb, vm.fonts, vfs);
                post_begin_doc_slots_len = vm.fonts.slots().len();
            }
            stomach.process_command(
                cmd,
                &mut vm.eqtb,
                vm.fonts,
                vm.hyphenation,
                &mut self.box_memo,
            );
            stomach.check_memory(&mut vm);
            let is_end = drive_tex_output(&mut stomach, &mut vm, is_end, &mut self.box_memo);

            if first_page_us == 0 && !stomach.shipped_pages.is_empty() {
                first_page_us = total_clock.elapsed_us();
            }

            // Material typeset in the preamble (an error in LaTeX) is still on the current
            // list; a checkpoint here would lose it, so keep the one at the start instead.
            if is_begin_doc && stomach.at_safe_point() && vm.in_outer_vertical_mode() {
                if let Some((off, line, sc_state)) = top_level_cursor(&vm) {
                    if new_checkpoints.last().map_or(false, |c| c.after_page == 0) {
                        new_checkpoints.pop();
                        if allow_parallel_pass2 {
                            pass1_meta.pop();
                        }
                    }
                    let co = snapshot_carryover(&stomach, &vm, sc_state);
                    new_checkpoints.push(Checkpoint::capture(0, off, line, &vm.eqtb, co));
                    if allow_parallel_pass2 {
                        pass1_meta.push(meta_tracker.capture(&vm, in_document_seen));
                    }
                }
            } else if stomach.shipped_since_last_check > 0
                && stomach.at_safe_point()
                && vm.in_outer_vertical_mode() {
                if let Some((off, line, sc_state)) = top_level_cursor(&vm) {
                    stomach.shipped_since_last_check = 0;
                    let after_page = stomach.total_shipped_count();
                    let co = snapshot_carryover(&stomach, &vm, sc_state);
                    let cp = Checkpoint::capture(after_page, off, line, &vm.eqtb, co);
                    if new_checkpoints.last().is_some_and(|c| c.after_page == after_page) {
                        *new_checkpoints.last_mut().unwrap() = cp;
                        if allow_parallel_pass2 {
                            *pass1_meta.last_mut().unwrap() =
                                meta_tracker.capture(&vm, in_document_seen);
                        }
                    } else {
                        new_checkpoints.push(cp);
                        if allow_parallel_pass2 {
                            pass1_meta.push(meta_tracker.capture(&vm, in_document_seen));
                        }
                    }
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
        let mut resolved_pass1_toc = vm.recorded_toc.clone();
        resolve_toc_pages_from_shipped(&mut resolved_pass1_toc, &stomach.shipped_pages);

        let refs_changed = vm.labels != self.labels
            || vm.label_kinds != self.label_kinds
            || vm.citation_labels != self.citation_labels;
        let toc_changed = vm.has_table_of_contents && resolved_pass1_toc != self.toc_entries;
        self.labels = vm.labels.clone();
        self.label_kinds = vm.label_kinds.clone();
        self.label_pages = vm.label_pages.clone();
        self.citations = vm.citations.clone();
        self.citation_labels = vm.citation_labels.clone();
        self.theorem_defs = vm.theorem_defs.clone();
        self.color_palette = vm.color_palette.clone();
        self.graphics_paths = vm.graphics_paths.clone();
        self.hyperref_cfg = vm.hyperref_cfg.clone();
        self.algo_cfg = vm.algo_cfg.clone();
        self.toc_entries = resolved_pass1_toc;
        self.has_table_of_contents = vm.has_table_of_contents;
        self.has_chapters = vm.has_chapters;
        let memo_reused = stomach.memo_hits;
        let diagnostics = vm.diagnostics.clone();
        let approximation_count = vm.approximation_count;
        let transcript = vm.transcript.clone();
        let inputs = vm.input_files.clone();
        self.input_deps.clear();
        self.record_input_deps(&inputs, vfs);
        self.file_table = inputs;

        let pass1_page_count = stomach.shipped_pages.len();
        let need_second_pass = !limit_hit
            && ((refs_changed && (!self.labels.is_empty() || !self.citation_labels.is_empty()))
                || (toc_changed && !self.toc_entries.is_empty()));
        if need_second_pass {
            #[cfg(not(target_arch = "wasm32"))]
            if allow_parallel_pass2 && pass1_page_count >= parallel::MIN_PARALLEL_PASS2_PAGES {
                if let Some(upd) = self.try_compile_cold_second_pass_parallel(
                    source,
                    vfs,
                    &total_clock,
                    &base_macros,
                    &base_fonts,
                    pass1_page_count,
                    &new_checkpoints,
                    &pass1_meta,
                    &meta_tracker.label_history,
                    &meta_tracker.kind_history,
                    in_document_seen,
                ) {
                    return upd;
                }
            }
            let _ = (
                &allow_parallel_pass2,
                &pass1_meta,
                &meta_tracker,
                &in_document_seen,
                pass1_page_count,
            );
            self.macros = base_macros.clone();
            if self.fonts.slots().len() != post_begin_doc_slots_len {
                self.fonts = base_fonts.clone();
            }
            return self.compile_cold_second_pass(
                source,
                vfs,
                total_clock,
                base_macros,
                base_fonts,
                post_begin_doc_slots_len,
                true,
            );
        }

        for cp in new_checkpoints {
            self.timeline.push(cp);
        }
        self.pages = stomach.shipped_pages;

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
            approximation_count,
            transcript,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(in crate::engine) fn compile_cold_second_pass(
        &mut self,
        source: &[u8],
        vfs: &dyn VirtualFileSystem,
        outer_clock: PerfClock,
        base_macros: MacroArena,
        base_fonts: FontSystem,
        post_begin_doc_slots_len: usize,
        allow_pass3: bool,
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
        vm.toc_entries = self.toc_entries.clone();
        vm.has_table_of_contents = self.has_table_of_contents;
        vm.has_chapters = self.has_chapters;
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
                vm.sync_begin_document_spacing();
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
            let is_end = drive_tex_output(&mut stomach, &mut vm, is_end, &mut self.box_memo);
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
        let mut resolved_pass2_toc = vm.recorded_toc.clone();
        resolve_toc_pages_from_shipped(&mut resolved_pass2_toc, &stomach.shipped_pages);

        let toc_pages_shifted =
            vm.has_table_of_contents && resolved_pass2_toc != self.toc_entries;
        self.labels = vm.labels.clone();
        self.label_kinds = vm.label_kinds.clone();
        self.label_pages = vm.label_pages.clone();
        self.citations = vm.citations.clone();
        self.citation_labels = vm.citation_labels.clone();
        self.theorem_defs = vm.theorem_defs.clone();
        self.color_palette = vm.color_palette.clone();
        self.graphics_paths = vm.graphics_paths.clone();
        self.hyperref_cfg = vm.hyperref_cfg.clone();
        self.algo_cfg = vm.algo_cfg.clone();
        self.toc_entries = resolved_pass2_toc;
        self.has_table_of_contents = vm.has_table_of_contents;
        self.has_chapters = vm.has_chapters;

        // If rendering the TOC on Pass 2 pushed subsequent sections onto later pages, run one
        // stabilization pass so TOC page numbers match final pages 100%!
        if allow_pass3 && vm.run_stop().is_none() && toc_pages_shifted {
            self.macros = base_macros.clone();
            if self.fonts.slots().len() != post_begin_doc_slots_len {
                self.fonts = base_fonts.clone();
            }
            return self.compile_cold_second_pass(
                source,
                vfs,
                outer_clock,
                base_macros,
                base_fonts,
                post_begin_doc_slots_len,
                false,
            );
        }
        let memo_reused = stomach.memo_hits;
        let diagnostics = vm.diagnostics.clone();
        let approximation_count = vm.approximation_count;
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
            approximation_count,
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
        let tex_mode = self.base_eqtb.as_ref().is_some_and(|e| e.count(CountReg::TEX_OUTPUT_ROUTINE) != 0);
        if tex_mode || self.pages.is_empty() || self.timeline.checkpoints().is_empty() {
            // TeX mode has no incremental path yet (its page state lives in the output routine).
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
                approximation_count: 0,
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
        vm.algo_cfg = self.algo_cfg.clone();
        vm.toc_entries = self.toc_entries.clone();
        vm.has_table_of_contents = self.has_table_of_contents;
        vm.has_chapters = self.has_chapters;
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
                vm.sync_begin_document_spacing();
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
            let is_end = drive_tex_output(&mut stomach, &mut vm, is_end, &mut self.box_memo);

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
        let approximation_count = vm.approximation_count;
        let transcript = vm.transcript.clone();
        let new_inputs = vm.input_files.clone();
        let vm_has_toc = vm.has_table_of_contents;
        let vm_recorded_toc = vm.recorded_toc;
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

        // If the document has a `\tableofcontents`, verify whether any section was added,
        // renamed, or shifted to a different page across `updated_pages`; if so, recompile cold
        // so the TOC on page 1 stays 100% synchronized with `compile_cold`!
        if self.has_table_of_contents || vm_has_toc {
            let mut check_toc = self.toc_entries.clone();
            resolve_toc_pages_from_shipped(&mut check_toc, &updated_pages);
            let added_or_renamed = vm_recorded_toc.iter().any(|rec| {
                !self
                    .toc_entries
                    .iter()
                    .any(|old| old.dest == rec.dest && old.title == rec.title && old.level == rec.level)
            });
            if added_or_renamed || check_toc != self.toc_entries {
                let upd = self.compile_cold(new_source, vfs);
                for p in &self.pages {
                    on_page_ready(p);
                }
                return upd;
            }
        }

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
            approximation_count,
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

/// TeX mode (`engine/tex_output.rs`): start the output routine when the page builder asked
/// for it (tex.web §1025), and at `\end` go on until the page and the contribution list are
/// empty (§1054). Returns whether the job ends with this command.
pub(in crate::engine) fn drive_tex_output(
    stomach: &mut StomachBuilder,
    vm: &mut TexVm<'_>,
    is_end: bool,
    box_memo: &mut HashMap<u128, LayoutBox>,
) -> bool {
    if !stomach.tex_mode || vm.run_stop().is_some() {
        return is_end;
    }
    for (stream, toks) in core::mem::take(&mut stomach.pending_writes) {
        vm.write_out(stream, (*toks).clone());
    }
    if is_end && !stomach.carryover.tex_page.output_active {
        if stomach.tex_its_all_over(&mut vm.eqtb) {
            return true;
        }
        // §1054: back_input(\end) comes before build_page fires the output routine, so the
        // output routine is read first.
        vm.back_input_end(SourceSpan::default());
    }
    if stomach.take_output_request() {
        match vm.begin_output_routine(SourceSpan::default()) {
            Some(cmd) => stomach.process_command(cmd, &mut vm.eqtb, vm.fonts, vm.hyphenation, box_memo),
            None => stomach.carryover.tex_page.output_active = false,
        }
    }
    false
}

pub(in crate::engine) fn load_hyphen_tex_patterns(dict: &mut HyphenationDict, bytes: &[u8]) {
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

pub(in crate::engine) fn top_level_cursor(vm: &TexVm<'_>) -> Option<(u32, u32, ScannerState)> {
    vm.top_level_main_cursor()
}

pub(in crate::engine) fn mount_source_with_scanner_state(
    vm: &mut TexVm<'_>,
    bytes: Arc<[u8]>,
    start_offset: u32,
    start_line: u32,
    state: ScannerState,
) {
    vm.mount_main_source_with_state(bytes, start_offset, start_line, state);
}

pub(in crate::engine) fn snapshot_carryover(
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
pub(in crate::engine) fn compute_byte_diff(old: &[u8], new: &[u8]) -> (usize, isize, i32, usize) {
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
pub(in crate::engine) fn shift_page_spans(page: &mut ShippedPage, from: usize, byte_delta: isize, line_delta: i32) {
    for el in &mut page.elements {
        shift_element_span(el, from, byte_delta, line_delta);
    }
}

pub(in crate::engine) fn shift_element_span(el: &mut LayoutElement, from: usize, byte_delta: isize, line_delta: i32) {
    match el {
        LayoutElement::GlyphRun { span, .. }
        | LayoutElement::Rule { span, .. }
        | LayoutElement::Image { span, .. }
        | LayoutElement::VectorGraphic { span, .. }
        | LayoutElement::LinkAnnotation { span, .. } => span.shift_after(from, byte_delta, line_delta),
        LayoutElement::Destination { .. } | LayoutElement::Write { .. } => {}
    }
}

pub(in crate::engine) fn shift_line_spans(line: &mut BrokenLine, from: usize, byte_delta: isize, line_delta: i32) {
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

pub(in crate::engine) fn shift_vitem_spans(items: &mut [VItem], from: usize, byte_delta: isize, line_delta: i32) {
    for it in items {
        match it {
            VItem::Line(line) => shift_line_spans(line, from, byte_delta, line_delta),
            VItem::Glue { span, .. } | VItem::Rule { span, .. } => span.shift_after(from, byte_delta, line_delta),
            VItem::Penalty(_) | VItem::Whatsit(_) => {}
        }
    }
}

/// The same for the material a checkpoint carries over a page break.
pub(in crate::engine) fn shift_carryover_spans(co: &mut EngineCarryover, from: usize, byte_delta: isize, line_delta: i32) {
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

/// Resolve each `TocEntry`'s exact 1-based printed page number (`ShippedPage.display_number`)
/// from the shipped `Destination` anchors (`"sec:..."`) placed on section headings.
pub(in crate::engine) fn resolve_toc_pages_from_shipped(
    entries: &mut [TocEntry],
    pages: &[ShippedPage],
) {
    if entries.is_empty() || pages.is_empty() {
        return;
    }
    let mut dest_to_page: HashMap<&str, i32> = HashMap::new();
    for page in pages {
        for el in &page.elements {
            if let LayoutElement::Destination { name, .. } = el {
                if name.starts_with("sec:") {
                    dest_to_page.entry(name.as_str()).or_insert(page.display_number);
                }
            }
        }
    }
    for entry in entries.iter_mut() {
        if let Some(&pg) = dest_to_page.get(entry.dest.as_str()) {
            entry.page = pg;
        }
    }
}
