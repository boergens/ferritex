use std::collections::HashMap;
use std::sync::Arc;

use ferritex_core::{
    det_hash128, inspect_graphic_bytes, BoxRegData, CatCode, CodeTable, CountReg, CsBinding, CsId,
    DimenReg, Eqtb, FileId, FontKey, FontStyle, FormatSnapshot, GlueOrder, GlueSpec,
    HyphenationDict, LinkTarget, MacroArena, MacroDef, MicrotypeTable, MuskipReg, Scaled, SkipReg,
    SourceSpan, SymbolInterner, Token, TokenKind, ToksReg, latex_size_pt, LatexSize,
};
use ferritex_fonts::FontSystem;
use ferritex_vfs::VirtualFileSystem;

use crate::color::{parse_pdf_color_cmd, ColorPalette};
use crate::lexer::{InputFrame, ScannerState};
use crate::limits::{ResourceLimits, RunGuard, RunStop};
use crate::math_ast::{DisplayKind, DisplayRow, MathEnv, MathFormula};
use crate::tikz::{compile_tikzpicture, CompiledTikzDiagram, TikzLabelSpec};
use crate::transcript::{Selector, Transcript};

mod math;
mod scan;
mod command;
mod dispatch;
mod expand;
mod input;
mod macros;
mod pdftex;
mod prims;
mod tex_prims;
mod text;
mod latex;
pub use command::*;
pub use prims::*;
use ferritex_core::eqtb::{reg_slot, slot_reg};
use scan::Level;

/// Arena size below which macro collection never runs.
const MACRO_GC_MIN: usize = 200_000;
/// At most this many `Severity::Approximation` diagnostics are stored (all are counted).
const MAX_RECORDED_APPROXIMATIONS: usize = 1_024;

/// Expansions allowed before an unexpandable token must turn up (an endless-loop guard;
/// TeX has none). Long `\expandafter` chains legitimately take tens of thousands.
const MAX_EXPANSIONS_PER_TOKEN: usize = 1 << 24;

/// `if_limit` codes of tex.web §489: which of `\fi`, `\else`, `\or` is legal at the moment.
const IF_CODE: u8 = 1; // the condition is still being evaluated
const FI_CODE: u8 = 2;
const ELSE_CODE: u8 = 3;
const OR_CODE: u8 = 4;

/// One open conditional (a node of TeX's `cond_ptr` stack, §489).
#[derive(Clone, Copy, Debug)]
struct CondFrame {
    /// Largest `\fi`/`\else`/`\or` code that is syntactically legal (`if_limit`).
    limit: u8,
    /// The kind of conditional (`cur_if`) and whether `\unless` preceded it.
    cur_if: PrimId,
    unless: bool,
    /// Line where it began (`if_line`), for "Incomplete \if" messages.
    line: u32,
}

/// What the scanner is doing (TeX's `scanner_status`, tex.web §305): needed to recover when
/// a file ends or an `\outer` macro turns up in the middle of something (§336).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
enum ScannerStatus {
    #[default]
    Normal,
    Skipping,
    Defining,
    Matching,
    Absorbing,
}

/// What `next_raw_token` does after check_outer_validity.
enum OuterRecovery {
    /// Deliver this token (the space that replaces a backed-up `\outer` macro).
    Deliver(Token),
    /// Read on (recovery tokens have been inserted).
    Continue,
    /// A runaway macro argument: report the end of input to the argument reader.
    Stop,
}

/// Name of TeX's `frozen_fi` (inserted by check_outer_validity); prints as `\fi`.
const FROZEN_FI: &str = "\x01frozen_fi";
/// `\end` as TeX's primitive whatever the name `\end` means now (LaTeX redefines it), for
/// putting `\end` back while the page builder empties the lists (tex.web §1054).
const FROZEN_END: &str = "\x01frozen_end";

#[derive(Clone, Copy, Debug, Default)]
struct ScanStatus {
    status: ScannerStatus,
    /// The control sequence being defined or expanded (`warning_index`).
    warning_index: Option<CsId>,
    /// The control sequence of the command being expanded or executed (TeX's `cur_cs`
    /// when scan_toks starts), for "while scanning text of \message".
    cur_cs: Option<CsId>,
    /// Set by the runaway recovery while a macro's arguments are scanned (§339 sets
    /// long_state to outer_call): the macro call ends without expansion.
    aborted_call: bool,
}

/// The parameter text of a macro being defined (tex.web §474).
struct MacroTemplate {
    prefix_tokens: Vec<Token>,
    param_delimiters: Vec<Vec<Token>>,
    param_count: u8,
    /// The `{` of a parameter text ending in `#{` (TeX's `hash_brace`).
    hash_brace: Option<Token>,
}

impl MacroTemplate {
    /// Appends a delimiter token: before `#1` it is part of the required prefix.
    fn push_delimiter(&mut self, tok: Token) {
        match self.param_delimiters.last_mut() {
            Some(d) => d.push(tok),
            None => self.prefix_tokens.push(tok),
        }
    }
}

/// How the expansion loop of `scan_toks` (tex.web §477) treats a token.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ExpClass {
    /// Not expandable (characters, unexpandable primitives, registers, `\let` characters).
    Unexpandable,
    /// A `\protected` macro: kept unexpanded inside `\edef` and friends (e-TeX).
    Protected,
    /// `\the`, `\unexpanded`, `\detokenize`: their result is not expanded further (§478).
    The(PrimId),
    /// An undefined control sequence (TeX's `undefined_cs` is expandable: it is an error).
    Undefined,
    Expandable,
}

/// A box under construction in the VM (its group is open).
#[derive(Clone, Copy, Debug)]
pub(in crate::vm) struct OpenBox {
    /// Group level inside the box; the box ends when the level drops below it.
    pub(in crate::vm) level: u32,
    pub(in crate::vm) kind: BoxKind,
    pub(in crate::vm) context: BoxContext,
    /// `in_hmode_hint` of the enclosing list.
    pub(in crate::vm) outer_hmode: bool,
    pub(in crate::vm) span: SourceSpan,
}

/// Dynamic TeX82 + e-TeX + pdfTeX Mouth & Macro Expansion Virtual Machine.
pub struct TexVm<'a> {
    pub eqtb: Eqtb,
    pub interner: &'a mut SymbolInterner,
    pub macros: &'a mut MacroArena,
    pub fonts: &'a mut FontSystem,
    pub hyphenation: &'a mut HyphenationDict,
    pub vfs: &'a dyn VirtualFileSystem,
    input_stack: Vec<InputFrame>,
    /// Capacity limits, budgets and input-stack bookkeeping (`limits.rs`).
    guard: RunGuard,
    /// Boxes whose group is open, innermost last (TeX's semantic nest for boxes).
    pub(in crate::vm) box_nest: Vec<OpenBox>,
    pub(in crate::vm) table_cell_depth: u32,
    pub(in crate::vm) pending_cell_multirow: Option<MultiRowSpec>,
    pub(in crate::vm) pending_cell_diagbox: Option<(bool, Option<Scaled>, TableCell, TableCell)>,
    /// `EndBox` commands for box groups that just closed (and a character held back behind
    /// a `CharBoundary`), returned before reading on.
    pending_box_ends: Vec<StomachCommand>,
    par_cs: CsId,
    /// TeX's `frozen_relax` (tex.web §222): what `insert_relax` puts in front of an early
    /// `\fi`/`\else`/`\or`; means and prints as `\relax` whatever `\relax` is.
    frozen_relax_cs: CsId,
    /// Sentinel after a token list being expanded by `expand_token_vec` (TeX's `end_write`,
    /// §1371): expansion can never run past it into the surrounding input.
    end_write_cs: CsId,
    /// TeX's condition stack (tex.web §489): one entry per open conditional, innermost last.
    cond_stack: Vec<CondFrame>,
    /// Set by `next_raw_token` when the token it returned followed a `\noexpand` marker and
    /// is expandable: it then means `\relax` once (get_next's dont_expand case, §358).
    dont_expand: bool,
    /// TeX's scanner_status and warning_index (tex.web §305), for runaway recovery.
    scan_status: ScanStatus,
    cr_cs: CsId,
    crcr_cs: CsId,
    noexpand_marker_cs: CsId,
    after_assignment: Option<Token>,
    pending_global: bool,
    pending_long: bool,
    pending_outer: bool,
    pending_protected: bool,
    suppress_protected: bool,
    in_hmode_hint: bool,
    in_math: bool,
    in_csname: bool,
    if_level: i32,
    pub base_font_pt: f64,
    /// Format macros the native math parser replaces (see `NATIVE_MATH_NAMES`), built lazily.
    native_math_ids: Option<std::collections::HashSet<CsId>>,
    /// Emptied token vectors of finished frames, reused for macro arguments (a token list
    /// per call would otherwise be allocated and freed each time).
    token_vec_pool: Vec<Vec<Token>>,
    args_vec_pool: Vec<Vec<Vec<Token>>>,
    /// pdfTeX's random number generator (`\pdfuniformdeviate` & co.), seeded on first use.
    rng: Option<ferritex_core::MpRandom>,
    /// `\pdfglyphtounicode` pairs (glyph name, Unicode hex).
    pub glyph_to_unicode: HashMap<String, String>,
    /// Arena size at which unreachable macro definitions are next collected; `usize::MAX`
    /// when collection is off (document runs: checkpoints hold bindings into the arena).
    macro_gc_at: usize,
    pub jobname: String,
    pub title_text: String,
    pub author_text: String,
    pub date_text: String,
    pub last_ref_value: String,
    pub last_ref_kind: String,
    pub labels: HashMap<String, String>,
    pub label_kinds: HashMap<String, String>,
    pub label_pages: HashMap<String, i32>,
    pub citations: HashMap<String, usize>,
    pub citation_labels: HashMap<String, String>,
    pub theorem_style: TheoremStyleKind,
    pub theorem_defs: HashMap<String, TheoremEnvSpec>,
    pub color_palette: ColorPalette,
    pub graphics_paths: Vec<String>,
    pub ximages: Vec<XImageRecord>,
    pub color_stacks: Vec<Vec<u32>>,
    pub hyperref_cfg: HyperrefConfig,
    pub algo_cfg: AlgoPkgConfig,
    pub toc_entries: Vec<TocEntry>,
    pub recorded_toc: Vec<TocEntry>,
    pub has_table_of_contents: bool,
    pub has_chapters: bool,
    next_custom_counter: usize,
    scratch_files: HashMap<String, Vec<String>>,
    open_in: [Option<(Vec<String>, usize)>; 16],
    open_out: [Option<String>; 16],
    marks_store: HashMap<usize, Vec<Token>>,
    env_stack: Vec<String>,
    in_document: bool,
    at_begin_document_hooks: Vec<Vec<Token>>,
    outer_main_offset: u32,
    outer_main_line: u32,
    pub diagnostics: Vec<VmDiagnostic>,
    /// Every `Severity::Approximation` reported, including those beyond
    /// `MAX_RECORDED_APPROXIMATIONS` that were counted but not stored.
    pub approximation_count: usize,
    /// Terminal and log output (`\message`, `\write16`, `\show`, errors).
    pub transcript: Transcript,
    /// Name of the main input file, for diagnostics.
    pub main_file_name: String,
    /// Files opened with `\input`/`\include`/`.bbl`; entry `i` is `FileId(i + 1)`.
    pub input_files: Vec<String>,
    pub job_date: JobDate,
}

impl<'a> TexVm<'a> {
    pub fn new(
        eqtb: Eqtb,
        interner: &'a mut SymbolInterner,
        macros: &'a mut MacroArena,
        fonts: &'a mut FontSystem,
        hyphenation: &'a mut HyphenationDict,
        vfs: &'a dyn VirtualFileSystem,
    ) -> Self {
        let par_cs = interner.intern("par");
        let frozen_relax_cs = interner.intern("\x01frozen_relax");
        let end_write_cs = interner.intern("\x01endwrite");
        let cr_cs = interner.intern("cr");
        let crcr_cs = interner.intern("crcr");
        let noexpand_marker_cs = interner.intern("\x01noexpand_marker");

        let mut vm = Self {
            eqtb,
            interner,
            macros,
            fonts,
            hyphenation,
            vfs,
            input_stack: Vec::with_capacity(8),
            guard: RunGuard::new(),
            box_nest: Vec::new(),
            table_cell_depth: 0,
            pending_cell_multirow: None,
            pending_cell_diagbox: None,
            pending_box_ends: Vec::new(),
            par_cs,
            frozen_relax_cs,
            end_write_cs,
            cond_stack: Vec::new(),
            dont_expand: false,
            scan_status: ScanStatus::default(),
            cr_cs,
            crcr_cs,
            noexpand_marker_cs,
            after_assignment: None,
            pending_global: false,
            pending_long: false,
            pending_outer: false,
            pending_protected: false,
            suppress_protected: false,
            in_hmode_hint: false,
            in_math: false,
            in_csname: false,
            if_level: 0,
            base_font_pt: 10.0,
            native_math_ids: None,
            token_vec_pool: Vec::new(),
            args_vec_pool: Vec::new(),
            rng: None,
            glyph_to_unicode: HashMap::new(),
            macro_gc_at: usize::MAX,
            jobname: String::from("texput"),
            title_text: String::new(),
            author_text: String::new(),
            date_text: String::new(),
            last_ref_value: String::from("1"),
            last_ref_kind: String::from("Section"),
            labels: HashMap::new(),
            label_kinds: HashMap::new(),
            label_pages: HashMap::new(),
            citations: HashMap::new(),
            citation_labels: HashMap::new(),
            theorem_style: TheoremStyleKind::Plain,
            theorem_defs: HashMap::new(),
            color_palette: ColorPalette::new(),
            graphics_paths: Vec::new(),
            ximages: Vec::new(),
            color_stacks: vec![vec![0x0000_00ff]],
            hyperref_cfg: HyperrefConfig::default(),
            algo_cfg: AlgoPkgConfig::default(),
            toc_entries: Vec::new(),
            recorded_toc: Vec::new(),
            has_table_of_contents: false,
            has_chapters: false,
            next_custom_counter: CountReg::CUSTOM_COUNTER_BASE,
            scratch_files: HashMap::new(),
            open_in: core::array::from_fn(|_| None),
            open_out: core::array::from_fn(|_| None),
            marks_store: HashMap::new(),
            env_stack: Vec::new(),
            in_document: false,
            at_begin_document_hooks: Vec::new(),
            outer_main_offset: 0,
            outer_main_line: 1,
            diagnostics: Vec::new(),
            approximation_count: 0,
            transcript: Transcript::new(),
            main_file_name: String::from("texput.tex"),
            input_files: Vec::new(),
            job_date: JobDate::now(),
        };
        vm.eqtb.set_cs(
            noexpand_marker_cs,
            CsBinding::Primitive(PrimId::NoexpandMarker as u16),
            true,
        );
        vm.bind_internal_control_sequences();
        if matches!(vm.eqtb.cs(par_cs), CsBinding::Undefined) {
            vm.register_all_primitives(false);
        }
        vm
    }

    /// Whether a format was dumped with `ferritex initex --pure`: only TeX/e-TeX/pdfTeX
    /// primitives are native and every LaTeX command keeps its real definition from latex.ltx
    /// and the class and package files (no native LaTeX layer on top).
    pub fn is_pure_format_name(name: &str) -> bool {
        name.ends_with("+pure")
    }

    /// Ensures any newly-added primitives/registers are bound into an existing `.rtexfmt` snapshot
    /// without overwriting kernel macros defined during `--ini` format creation.
    pub fn upgrade_format_snapshot(snapshot: &mut FormatSnapshot) {
        let dummy_vfs = ferritex_vfs::MemoryVfs::new();
        let mut fonts = FontSystem::load_from_vfs(&dummy_vfs);
        let mut hyph = HyphenationDict::new();
        let is_latex = !Self::is_pure_format_name(&snapshot.format_name)
            && (snapshot.format_name.contains("latex")
                || snapshot
                    .interner
                    .lookup("documentclass")
                    .map_or(false, |id| !matches!(snapshot.eqtb.cs(id), CsBinding::Undefined)));

        let mut fresh_eqtb = Eqtb::new();
        let mut helper = TexVm {
            eqtb: fresh_eqtb,
            interner: &mut snapshot.interner,
            macros: &mut snapshot.macros,
            fonts: &mut fonts,
            hyphenation: &mut hyph,
            vfs: &dummy_vfs,
            input_stack: Vec::new(),
            guard: RunGuard::new(),
            box_nest: Vec::new(),
            table_cell_depth: 0,
            pending_cell_multirow: None,
            pending_cell_diagbox: None,
            pending_box_ends: Vec::new(),
            par_cs: CsId(0),
            frozen_relax_cs: CsId(0),
            end_write_cs: CsId(0),
            cond_stack: Vec::new(),
            dont_expand: false,
            scan_status: ScanStatus::default(),
            cr_cs: CsId(0),
            crcr_cs: CsId(0),
            noexpand_marker_cs: CsId(0),
            after_assignment: None,
            pending_global: false,
            pending_long: false,
            pending_outer: false,
            pending_protected: false,
            suppress_protected: false,
            in_hmode_hint: false,
            in_math: false,
            in_csname: false,
            if_level: 0,
            base_font_pt: 10.0,
            native_math_ids: None,
            token_vec_pool: Vec::new(),
            args_vec_pool: Vec::new(),
            rng: None,
            glyph_to_unicode: HashMap::new(),
            macro_gc_at: usize::MAX,
            jobname: String::new(),
            title_text: String::new(),
            author_text: String::new(),
            date_text: String::new(),
            last_ref_value: String::new(),
            last_ref_kind: String::new(),
            labels: HashMap::new(),
            label_kinds: HashMap::new(),
            label_pages: HashMap::new(),
            citations: HashMap::new(),
            citation_labels: HashMap::new(),
            theorem_style: TheoremStyleKind::Plain,
            theorem_defs: HashMap::new(),
            color_palette: ColorPalette::new(),
            graphics_paths: Vec::new(),
            ximages: Vec::new(),
            color_stacks: Vec::new(),
            hyperref_cfg: HyperrefConfig::default(),
            algo_cfg: AlgoPkgConfig::default(),
            toc_entries: Vec::new(),
            recorded_toc: Vec::new(),
            has_table_of_contents: false,
            has_chapters: false,
            next_custom_counter: CountReg::CUSTOM_COUNTER_BASE,
            scratch_files: HashMap::new(),
            open_in: core::array::from_fn(|_| None),
            open_out: core::array::from_fn(|_| None),
            marks_store: HashMap::new(),
            env_stack: Vec::new(),
            in_document: false,
            at_begin_document_hooks: Vec::new(),
            outer_main_offset: 0,
            outer_main_line: 1,
            diagnostics: Vec::new(),
            approximation_count: 0,
            transcript: Transcript::new(),
            main_file_name: String::from("texput.tex"),
            input_files: Vec::new(),
            job_date: JobDate::now(),
        };
        helper.register_all_primitives(!is_latex);
        fresh_eqtb = helper.eqtb;
        let total_names = snapshot.interner.names_slice().len();
        for idx in 0..total_names {
            let cid = CsId(idx as u32);
            if matches!(snapshot.eqtb.cs(cid), CsBinding::Undefined) {
                let b = fresh_eqtb.cs(cid);
                if !matches!(b, CsBinding::Undefined) {
                    snapshot.eqtb.set_cs(cid, b, true);
                }
            }
        }
    }

    /// Boot a clean INITEX state (`--ini`) ready to load upstream `plain.tex` + `hyphen.tex`
    /// or `pdflatex.ini` / `latex.ltx` without LaTeX convenience overrides shadowing kernel macros.
    pub fn new_initex(
        interner: &'a mut SymbolInterner,
        macros: &'a mut MacroArena,
        fonts: &'a mut FontSystem,
        hyphenation: &'a mut HyphenationDict,
        vfs: &'a dyn VirtualFileSystem,
    ) -> Self {
        let mut eqtb = Eqtb::new();
        // In pure INITEX before `plain.tex` / `latex.ltx` runs, only `\`, `%`, space, EOL, NUL, DEL, and letters
        // have special catcodes (`{`, `}`, `$`, `&`, `#`, `^`, `_`, `~`, tab are `Other` = 12!).
        for ch in ['{', '}', '$', '&', '#', '^', '_', '~', '\t'] {
            eqtb.set_catcode(ch, CatCode::Other, true);
        }

        let par_cs = interner.intern("par");
        let frozen_relax_cs = interner.intern("\x01frozen_relax");
        let end_write_cs = interner.intern("\x01endwrite");
        let cr_cs = interner.intern("cr");
        let crcr_cs = interner.intern("crcr");
        let noexpand_marker_cs = interner.intern("\x01noexpand_marker");

        let mut vm = Self {
            eqtb,
            interner,
            macros,
            fonts,
            hyphenation,
            vfs,
            input_stack: Vec::with_capacity(8),
            guard: RunGuard::new(),
            box_nest: Vec::new(),
            table_cell_depth: 0,
            pending_cell_multirow: None,
            pending_cell_diagbox: None,
            pending_box_ends: Vec::new(),
            par_cs,
            frozen_relax_cs,
            end_write_cs,
            cond_stack: Vec::new(),
            dont_expand: false,
            scan_status: ScanStatus::default(),
            cr_cs,
            crcr_cs,
            noexpand_marker_cs,
            after_assignment: None,
            pending_global: false,
            pending_long: false,
            pending_outer: false,
            pending_protected: false,
            suppress_protected: false,
            in_hmode_hint: false,
            in_math: false,
            in_csname: false,
            if_level: 0,
            base_font_pt: 10.0,
            native_math_ids: None,
            token_vec_pool: Vec::new(),
            args_vec_pool: Vec::new(),
            rng: None,
            glyph_to_unicode: HashMap::new(),
            macro_gc_at: usize::MAX,
            jobname: String::from("texput"),
            title_text: String::new(),
            author_text: String::new(),
            date_text: String::new(),
            last_ref_value: String::new(),
            last_ref_kind: String::new(),
            labels: HashMap::new(),
            label_kinds: HashMap::new(),
            label_pages: HashMap::new(),
            citations: HashMap::new(),
            citation_labels: HashMap::new(),
            theorem_style: TheoremStyleKind::Plain,
            theorem_defs: HashMap::new(),
            color_palette: ColorPalette::new(),
            graphics_paths: Vec::new(),
            ximages: Vec::new(),
            color_stacks: vec![vec![0x0000_00ff]],
            hyperref_cfg: HyperrefConfig::default(),
            algo_cfg: AlgoPkgConfig::default(),
            toc_entries: Vec::new(),
            recorded_toc: Vec::new(),
            has_table_of_contents: false,
            has_chapters: false,
            next_custom_counter: CountReg::CUSTOM_COUNTER_BASE,
            scratch_files: HashMap::new(),
            open_in: core::array::from_fn(|_| None),
            open_out: core::array::from_fn(|_| None),
            marks_store: HashMap::new(),
            env_stack: Vec::new(),
            in_document: false,
            at_begin_document_hooks: Vec::new(),
            outer_main_offset: 0,
            outer_main_line: 1,
            diagnostics: Vec::new(),
            approximation_count: 0,
            transcript: Transcript::new(),
            main_file_name: String::from("texput.tex"),
            input_files: Vec::new(),
            job_date: JobDate::now(),
        };
        vm.eqtb.set_cs(
            noexpand_marker_cs,
            CsBinding::Primitive(PrimId::NoexpandMarker as u16),
            true,
        );
        vm.bind_internal_control_sequences();
        vm.register_all_primitives(true);
        // INITEX: no checkpoints exist, so unreachable definitions can be collected.
        vm.macro_gc_at = MACRO_GC_MIN;
        vm
    }

    /// Execute INITEX over `format_source` (e.g. `plain.tex` or `pdflatex.ini`) with a bounded
    /// safety step budget and capture a binary-serializable `FormatSnapshot`.
    pub fn build_format_snapshot(&mut self, format_name: &str, format_source: Arc<[u8]>) -> FormatSnapshot {
        let budget = if format_name.contains("latex") {
            25_000
        } else {
            500_000
        };
        self.build_format_snapshot_with_budget(format_name, format_source, budget)
    }

    pub fn build_format_snapshot_with_budget(
        &mut self,
        format_name: &str,
        format_source: Arc<[u8]>,
        max_stomach_steps: usize,
    ) -> FormatSnapshot {
        if Self::is_pure_format_name(format_name) {
            self.reset_parameters_to_initex();
        }
        self.mount_main_source(format_source, 0, 1);
        let mut steps = 0usize;
        while steps < max_stomach_steps {
            steps += 1;
            let Some(cmd) = self.next_stomach_command() else {
                break;
            };
            if matches!(cmd, StomachCommand::EndDocument) {
                break;
            }
        }

        if format_name.contains("latex") {
            // Ensure clean top-level group state & standard LaTeX2e `\ExplSyntaxOff` document catcodes
            while self.eqtb.end_group() {}
            self.apply_expl_syntax_off_catcodes(true);
            self.eqtb.set_catcode('@', CatCode::Other, true);

            // Ensure US-English Knuth–Liang hyphenation patterns are preloaded into `pdflatex.rtexfmt`
            if self.hyphenation.pattern_count() == 0 {
                if let Some(hyph_bytes) = self.vfs.read_file("hyphen.tex") {
                    self.mount_main_source(hyph_bytes, 0, 1);
                    while let Some(cmd) = self.next_stomach_command() {
                        if matches!(cmd, StomachCommand::EndDocument) {
                            break;
                        }
                    }
                }
            }

            // Activate full LaTeX2e + AMS + Virtual Font + `.bbl` authoring layer on top of kernel
            // bootstrap, unless this is a pure format, where the real latex.ltx / class / package
            // definitions stay in charge (see `is_pure_format_name`).
            if !Self::is_pure_format_name(format_name) {
                self.register_latex_layer();
            }
        }
        if Self::is_pure_format_name(format_name) {
            self.eqtb.set_count(CountReg::TEX_OUTPUT_ROUTINE, 1, true);
        }

        let mut snap = FormatSnapshot {
            format_name: format_name.to_string(),
            interner: self.interner.clone(),
            macros: self.macros.clone(),
            eqtb: self.eqtb.clone(),
            font_slots: self.fonts.slots().to_vec(),
            hyphenation: self.hyphenation.clone(),
        };
        while snap.eqtb.end_group() {}
        snap.compact_macros();
        snap
    }

    pub fn register_all_primitives(&mut self, pure_initex: bool) {
        let values = prim_values();
        for (&(name, _), &value) in CORE_PRIMS.iter().zip(values) {
            let id = self.interner.intern(name);
            self.eqtb.set_cs(id, CsBinding::Primitive(value), true);
        }

        // Register all TeX82 internal integer parameters
        for &(name, reg) in COUNT_PARAMS {
            let id = self.interner.intern(name);
            self.eqtb.set_cs(id, CsBinding::CountDef(reg as u16), true);
        }

        // Register all TeX82 internal dimension parameters
        for &(name, reg) in DIMEN_PARAMS {
            let id = self.interner.intern(name);
            self.eqtb.set_cs(id, CsBinding::DimenDef(reg as u16), true);
        }

        // Register all TeX82 internal glue parameters
        for &(name, reg) in SKIP_PARAMS {
            let id = self.interner.intern(name);
            self.eqtb.set_cs(id, CsBinding::SkipDef(reg as u16), true);
        }

        // Muskip & Toks internal parameters
        for &(name, reg) in MUSKIP_PARAMS {
            let id = self.interner.intern(name);
            self.eqtb.set_cs(id, CsBinding::MuskipDef(reg as u16), true);
        }

        for &(name, reg) in TOKS_PARAMS {
            let id = self.interner.intern(name);
            self.eqtb.set_cs(id, CsBinding::ToksDef(reg as u16), true);
        }

        if !pure_initex {
            self.register_latex_layer();
        }
    }

    pub fn apply_expl_syntax_off_catcodes(&mut self, global: bool) {
        self.eqtb.set_catcode('{', CatCode::BeginGroup, global);
        self.eqtb.set_catcode('}', CatCode::EndGroup, global);
        self.eqtb.set_catcode('$', CatCode::MathShift, global);
        self.eqtb.set_catcode('&', CatCode::AlignTab, global);
        self.eqtb.set_catcode('\r', CatCode::EndOfLine, global);
        self.eqtb.set_catcode('\n', CatCode::Other, global);
        self.eqtb.set_catcode('#', CatCode::Param, global);
        self.eqtb.set_catcode('^', CatCode::Superscript, global);
        self.eqtb.set_catcode('_', CatCode::Subscript, global);
        self.eqtb.set_catcode(' ', CatCode::Space, global);
        self.eqtb.set_catcode('\t', CatCode::Space, global);
        self.eqtb.set_catcode(':', CatCode::Other, global);
        self.eqtb.set_catcode('~', CatCode::Active, global);
        self.eqtb.set_catcode('%', CatCode::Comment, global);
        self.eqtb.set_count(CountReg::ENDLINE_CHAR, b'\r' as i32, global);
    }

    pub fn mount_main_source(&mut self, bytes: Arc<[u8]>, start_offset: u32, start_line: u32) {
        self.mount_main_source_with_state(bytes, start_offset, start_line, ScannerState::NewLine);
    }

    pub fn mount_main_source_with_state(
        &mut self,
        bytes: Arc<[u8]>,
        start_offset: u32,
        start_line: u32,
        state: ScannerState,
    ) {
        self.input_stack.clear();
        self.guard.input_tokens = 0;
        self.outer_main_offset = start_offset;
        self.outer_main_line = start_line.max(1);
        self.input_stack.push(InputFrame::resume_source(
            FileId::MAIN,
            bytes,
            start_offset as usize,
            start_line,
            state,
        ));
    }

    #[inline]
    /// The TS1 (text companion) font LaTeX takes `\textsterling`, `\textsection` & co. from
    /// since 2020 (latex.ltx \DeclareTextSymbolDefault{..}{TS1}): tcrm/tcti/tcbx/tcbi/tctt
    /// by the current shape, at the nearest size ts1cmr.fd offers.
    fn ts1_font(&mut self) -> FontKey {
        let cur = self.eqtb.font();
        let family = match cur.style {
            FontStyle::Italic => "tcti",
            FontStyle::Bold => "tcbx",
            FontStyle::BoldItalic => "tcbi",
            FontStyle::Typewriter => "tctt",
            _ => "tcrm",
        };
        const SIZES: [i64; 14] = [500, 600, 700, 800, 900, 1000, 1095, 1200, 1440, 1728, 2074, 2488, 2986, 3583];
        let hundredths = (cur.size_sp.sp() as i64 * 100 + 32768) / 65536;
        let nearest = *SIZES.iter().min_by_key(|&&s| (s - hundredths).abs()).unwrap();
        let name = format!("{family}{nearest:04}");
        self.fonts.shared_font(&name, cur.size_sp, self.vfs)
    }

    /// `\pdfrandomseed`.
    pub(crate) fn rng_seed(&mut self) -> i32 {
        self.rng().seed()
    }

    /// The random number generator, seeded from the job date on first use.
    fn rng(&mut self) -> &mut ferritex_core::MpRandom {
        let seed = self.job_date.random_seed;
        self.rng.get_or_insert_with(|| ferritex_core::MpRandom::new(seed))
    }

    /// The name of the primitive a control sequence is bound to (for primitives that share
    /// a `PrimId` and are told apart by name).
    fn bound_prim_name(&self, cs: CsId) -> &'static str {
        match self.eqtb.cs(cs) {
            CsBinding::Primitive(v) => prim_name(v).unwrap_or(""),
            _ => "",
        }
    }

    /// tex.web §579: "Font \x has only k fontdimen parameters".
    pub(crate) fn font_dimen_error(&mut self, fk: FontKey, k: usize, span: SourceSpan) {
        let esc = self.escape_prefix_str();
        let name = self
            .fonts
            .id_text(fk.tfm_id)
            .map_or_else(|| format!("__fontslot_{}", fk.tfm_id), str::to_string);
        self.report(
            Severity::Error,
            span,
            format!("Font {esc}{name} has only {k} fontdimen parameters"),
        );
    }

    /// Whether the VM is in outer vertical mode (not in a paragraph, box or formula), where
    /// a checkpoint can capture everything: a resumed run starts in exactly this mode.
    /// tex.web §1025: start the output routine. `\output` (kept in braces, §1226) is read
    /// with `scan_left_brace` into an `output_group` in internal vertical mode, with
    /// `normal_paragraph` (§1070). Returns the `BeginBox` that opens the group's list.
    pub fn begin_output_routine(&mut self, span: SourceSpan) -> Option<StomachCommand> {
        let toks = self.eqtb.toks(ToksReg::OUTPUT).cloned()?;
        self.push_tokens((*toks).clone());
        let tok = self.next_raw_token()?;
        if !self.is_begin_group_token(&tok) {
            self.report(Severity::Error, tok.span, "Missing { inserted");
            self.back_input(tok);
        }
        self.open_group();
        // §1070 normal_paragraph (local to the output group).
        self.eqtb.set_count(CountReg::LOOSENESS, 0, false);
        self.eqtb.set_dimen(DimenReg::HANG_INDENT, Scaled::ZERO, false);
        self.eqtb.set_count(CountReg::HANG_AFTER, 1, false);
        let outer_hmode = self.in_hmode_hint;
        self.box_nest.push(OpenBox {
            level: self.eqtb.group_level(),
            kind: BoxKind::V,
            context: BoxContext::Output,
            outer_hmode,
            span,
        });
        self.in_hmode_hint = false;
        Some(StomachCommand::BeginBox { kind: BoxKind::V, spec: BoxSpec::Natural, span })
    }

    /// TeX's INITEX values of every integer, dimension and glue parameter (tex.web §240,
    /// §250, §228 and pdfTeX's additions, checked with `pdftex -ini`), replacing the native
    /// layer's page geometry defaults from `Eqtb::new` for a pure format.
    fn reset_parameters_to_initex(&mut self) {
        for &(name, reg) in COUNT_PARAMS {
            if name.starts_with("last") || matches!(name, "time" | "day" | "month" | "year") {
                continue;
            }
            let v = match name {
                "tolerance" => 10_000,
                "mag" => 1000,
                "maxdeadcycles" => 25,
                "hangafter" => 1,
                "escapechar" => 92,
                "endlinechar" => 13,
                "pdfcompresslevel" => 9,
                "pdfdecimaldigits" => 3,
                "pdfminorversion" => 4,
                _ => 0,
            };
            self.eqtb.set_count(reg, v, true);
        }
        for &(name, reg) in DIMEN_PARAMS {
            let v = match name {
                "pdfhorigin" | "pdfvorigin" => Scaled::from_pt_f64(72.27),
                "pdfpxdimen" => Scaled::from_pt_f64(1.00375),
                "pdfeachlineheight" | "pdfeachlinedepth" | "pdffirstlineheight" | "pdflastlinedepth" => {
                    Scaled::from_pt_int(-1000)
                }
                _ => Scaled::ZERO,
            };
            self.eqtb.set_dimen(reg, v, true);
        }
        for &(_, reg) in SKIP_PARAMS {
            self.eqtb.set_skip(reg, GlueSpec::ZERO, true);
        }
    }

    /// Put TeX's `\end` back into the input (tex.web §1054: `back_input` while the page
    /// builder still has material, so `\end` is read again after the output routine).
    pub fn back_input_end(&mut self, span: SourceSpan) {
        let id = self.interner.intern(FROZEN_END);
        self.eqtb.set_cs(id, CsBinding::Primitive(PrimId::EndJob as u16), true);
        self.back_input(Token::new(TokenKind::ControlSeq(id), span));
    }

    pub fn in_outer_vertical_mode(&self) -> bool {
        !self.in_hmode_hint && !self.in_math && self.box_nest.is_empty()
    }

    pub fn top_level_main_cursor(&self) -> Option<(u32, u32, ScannerState)> {
        // Token lists that have been read to the end do not count (they are dropped lazily).
        let live = self.input_stack.len()
            - self
                .input_stack
                .iter()
                .rev()
                .take_while(|f| f.is_finished())
                .count();
        if live == 1 {
            if let InputFrame::Source {
                file_id: FileId::MAIN,
                pos,
                line,
                state,
                ..
            } = &self.input_stack[0]
            {
                return Some((*pos as u32, *line, *state));
            }
        }
        None
    }

    #[inline]
    pub fn current_safe_main_cursor(&self) -> (u32, u32) {
        if let Some((off, line, _)) = self.top_level_main_cursor() {
            return (off, line);
        }
        (self.outer_main_offset, self.outer_main_line)
    }

    #[inline]
    fn take_global_flag(&mut self) -> bool {
        let g = self.pending_global;
        self.pending_global = false;
        self.pending_long = false;
        self.pending_outer = false;
        self.pending_protected = false;
        g
    }

    #[inline]
    fn flush_after_assignment(&mut self) {
        if let Some(tok) = self.after_assignment.take() {
            self.back_input(tok);
        }
    }

    #[inline]
    fn open_group(&mut self) {
        if !self.eqtb.begin_group() {
            self.overflow("grouping levels", ferritex_core::eqtb::MAX_GROUP_LEVEL as usize + 1);
        }
    }

    #[inline]
    pub(in crate::vm) fn local_centering_active(&self) -> bool {
        self.interner
            .lookup("__ftx_centering")
            .is_some_and(|id| matches!(self.eqtb.cs(id), CsBinding::CharDef(1)))
    }

    #[inline]
    pub(in crate::vm) fn set_local_centering_flag(&mut self, active: bool) {
        let id = self.interner.intern("__ftx_centering");
        self.eqtb
            .set_cs(id, CsBinding::CharDef(if active { 1 } else { 0 }), false);
    }

    pub(in crate::vm) fn format_current_footnote_marker(&self, n: i32) -> String {
        if let Some(tf_id) = self.interner.lookup("thefootnote") {
            if let CsBinding::Macro(mid) = self.eqtb.cs(tf_id) {
                for tok in &self.macros.get(mid).body {
                    if let TokenKind::ControlSeq(cid) = tok.kind {
                        match self.interner.resolve(cid) {
                            "fnsymbol" => return Self::fnsymbol_marker(n.max(1) as usize),
                            "alph" => return Self::format_counter_style("alph", n),
                            "Alph" => return Self::format_counter_style("Alph", n),
                            "roman" => return Self::format_counter_style("roman", n),
                            "Roman" => return Self::format_counter_style("Roman", n),
                            _ => {}
                        }
                    }
                }
            }
        }
        n.to_string()
    }

    #[inline]
    fn close_group(&mut self) {
        let was_centering = self.local_centering_active();
        let (_, after_toks) = self.eqtb.end_group_with_aftergroup();
        if !after_toks.is_empty() {
            self.push_tokens(after_toks);
        }
        if self
            .box_nest
            .last()
            .is_some_and(|b| self.eqtb.group_level() < b.level)
        {
            self.finish_box();
        }
        if was_centering && !self.local_centering_active() {
            self.pending_box_ends.push(StomachCommand::ResetCentering);
        }
    }

    /// tex.web §1085: the `}` of a `\vbox` ends the paragraph inside the box (`end_graf`)
    /// before the group is left, so the line breaking sees the box's own `\hsize` etc. The
    /// `}` is read again afterwards.
    fn end_vbox_paragraph(&mut self, close: Token) -> Option<StomachCommand> {
        let b = self.box_nest.last()?;
        if b.kind == BoxKind::H || !self.in_hmode_hint || self.eqtb.group_level() != b.level {
            return None;
        }
        self.in_hmode_hint = false;
        self.back_input(close);
        let (safe_offset, line) = self.current_safe_main_cursor();
        Some(StomachCommand::EndParagraph {
            span: close.span,
            safe_offset,
            line,
        })
    }

    /// The group of the innermost box ended (tex.web §1085 `handle_right_brace` for box
    /// groups, §1086 `package`): queue its `EndBox` for `next_stomach_command`.
    fn finish_box(&mut self) {
        let Some(b) = self.box_nest.pop() else {
            return;
        };
        self.in_hmode_hint = b.outer_hmode;
        if let BoxContext::SetBox { reg, global } = b.context {
            // Provisional value until the layout engine has packed the box; it replaces this
            // at the same level (so no extra save entry) when it processes the `EndBox`.
            let provisional = BoxRegData {
                is_vbox: b.kind != BoxKind::H,
                width: Scaled::ZERO,
                height: Scaled::ZERO,
                depth: Scaled::ZERO,
                tokens: Vec::new(),
                plain_text: String::new(),
                material: None,
            };
            self.eqtb
                .set_box_reg(reg as usize, Some(Arc::new(provisional)), global);
        }
        self.pending_box_ends.push(StomachCommand::EndBox {
            context: b.context,
            outer_hmode: b.outer_hmode,
            span: b.span,
        });
    }

    /// tex.web §1083 `begin_box` for `\hbox`, `\vbox`, `\vtop`: scan the spec (§645) and the
    /// left brace (§403), open the box group and start the box's list.
    fn begin_box(
        &mut self,
        kind: BoxKind,
        context: BoxContext,
        span: SourceSpan,
    ) -> Option<StomachCommand> {
        let spec = if self.try_consume_keyword("to") {
            BoxSpec::To(self.read_stream_dimen())
        } else if self.try_consume_keyword("spread") {
            BoxSpec::Spread(self.read_stream_dimen())
        } else {
            BoxSpec::Natural
        };
        // §403 `scan_left_brace`: skip blanks and `\relax`; anything else gets a `{` inserted.
        while let Some(tok) = self.next_expanded_token() {
            if self.is_begin_group_token(&tok) {
                break;
            }
            let skip = match tok.kind {
                TokenKind::Char { cat: CatCode::Space, .. } => true,
                TokenKind::ControlSeq(id) => matches!(
                    self.eqtb.cs(id),
                    CsBinding::Primitive(p) if p == PrimId::Relax as u16
                ),
                _ => false,
            };
            if !skip {
                self.report(Severity::Error, tok.span, "Missing { inserted");
                self.back_input(tok);
                break;
            }
        }
        if self.guard.stop.is_some() {
            return None;
        }
        self.open_group();
        if self.guard.stop.is_some() {
            return None;
        }
        let outer_hmode = self.box_nest.last().map_or(self.in_hmode_hint, |b| {
            if b.kind == BoxKind::H {
                true
            } else {
                self.in_hmode_hint
            }
        });
        self.box_nest.push(OpenBox {
            level: self.eqtb.group_level(),
            kind,
            context,
            outer_hmode,
            span,
        });
        self.in_hmode_hint = kind == BoxKind::H;
        // §1083: `\everyhbox`/`\everyvbox` start the list; a `\setbox` is an assignment, so
        // its `\afterassignment` token comes first (§1269).
        let every = if kind == BoxKind::H { ToksReg::EVERY_HBOX } else { ToksReg::EVERY_VBOX };
        if let Some(toks) = self.eqtb.toks(every).cloned() {
            self.push_tokens((*toks).clone());
        }
        if matches!(context, BoxContext::SetBox { .. }) {
            self.flush_after_assignment();
        }
        Some(StomachCommand::BeginBox { kind, spec, span })
    }

    /// tex.web §1084 `scan_box`: after `\setbox<n>=`, `\raise<dimen>`, `\shipout` ..., read a
    /// box (`\hbox`/`\vbox`/`\vtop` start one; `\box`/`\copy` take a register).
    fn scan_box(&mut self, context: BoxContext, span: SourceSpan) -> Option<StomachCommand> {
        while let Some(tok) = self.next_expanded_token() {
            let prim = match tok.kind {
                TokenKind::Char { cat: CatCode::Space, .. } => continue,
                TokenKind::ControlSeq(id) => match self.eqtb.cs(id) {
                    CsBinding::Primitive(p) => PrimId::from_u16(p),
                    _ => None,
                },
                _ => None,
            };
            match prim {
                Some(PrimId::Relax) => continue,
                Some(PrimId::Hbox) => return self.begin_box(BoxKind::H, context, span),
                Some(PrimId::Vbox | PrimId::Vcenter) => {
                    return self.begin_box(BoxKind::V, context, span)
                }
                Some(PrimId::Vtop) => return self.begin_box(BoxKind::Vtop, context, span),
                Some(PrimId::BoxUse | PrimId::CopyBox) => {
                    let idx = self.scan_register_num();
                    let data = self.eqtb.box_reg(idx).cloned();
                    if prim == Some(PrimId::BoxUse) {
                        self.eqtb.replace_box_reg_in_place(idx, None);
                    }
                    return self.box_end(data, context, false, span);
                }
                Some(PrimId::LastBox) => return self.box_end(None, context, false, span),
                Some(PrimId::Vsplit) => {
                    // §1082: `\vsplit<n> to <dimen>`; the engine splits the list (§977).
                    let reg = self.scan_register_num() as u16;
                    if !self.try_consume_keyword("to") {
                        self.report(Severity::Error, tok.span, "Missing `to' inserted");
                    }
                    let height = self.read_stream_dimen();
                    if matches!(context, BoxContext::SetBox { .. }) {
                        self.flush_after_assignment();
                    }
                    let outer_hmode = self.in_hmode_hint
                        || self.box_nest.last().is_some_and(|b| b.kind == BoxKind::H);
                    return Some(StomachCommand::VSplit { reg, height, context, outer_hmode, span });
                }
                _ => {
                    // §1084: "A <box> was supposed to be here".
                    self.report(Severity::Error, tok.span, "A <box> was supposed to be here");
                    self.back_input(tok);
                    if matches!(context, BoxContext::SetBox { .. }) {
                        self.flush_after_assignment();
                    }
                    return None;
                }
            }
        }
        None
    }

    /// tex.web §1075 `box_end` for a box that already exists (from a register).
    fn box_end(
        &mut self,
        data: Option<Arc<BoxRegData>>,
        context: BoxContext,
        unwrap: bool,
        span: SourceSpan,
    ) -> Option<StomachCommand> {
        match context {
            BoxContext::SetBox { reg, global } => {
                self.eqtb.set_box_reg(reg as usize, data, global);
                self.flush_after_assignment();
                None
            }
            BoxContext::Discard => None,
            _ => {
                let data = data?;
                let outer_hmode = self.in_hmode_hint
                    || self.box_nest.last().is_some_and(|b| b.kind == BoxKind::H);
                Some(StomachCommand::PlaceBox {
                    data,
                    context,
                    unwrap,
                    outer_hmode,
                    span,
                })
            }
        }
    }

    /// Binds the engine's internal control sequences (they are not in TeX's hash).
    fn bind_internal_control_sequences(&mut self) {
        let relax = CsBinding::Primitive(PrimId::Relax as u16);
        self.eqtb.set_cs(self.frozen_relax_cs, relax, true);
        self.eqtb.set_cs(self.end_write_cs, relax, true);
        let fi = self.interner.intern(FROZEN_FI);
        self.eqtb.set_cs(fi, CsBinding::Primitive(PrimId::Fi as u16), true);
    }

    /// Name of the file a span points into, for diagnostics.
    pub fn file_name_of(&self, file: FileId) -> String {
        if file == FileId::MAIN {
            return self.main_file_name.clone();
        }
        let idx = file.0 as usize;
        if idx >= 1 && idx <= self.input_files.len() {
            return self.input_files[idx - 1].clone();
        }
        String::from("<internal>")
    }

    /// Record that the native layer approximated LaTeX here (see `Severity::Approximation`).
    /// `what` names the construct, e.g. "\\phantom: box dropped"; keep it stable so
    /// benchmarks can rank approximations by frequency.
    pub fn approximate(&mut self, span: SourceSpan, what: impl Into<String>) {
        self.report(Severity::Approximation, span, what);
    }

    fn approximations_recorded(&self) -> usize {
        self.approximation_count.min(MAX_RECORDED_APPROXIMATIONS)
    }

    /// Record an error or warning and print it to the terminal and log like TeX does;
    /// approximations go to the log only.
    pub fn report(&mut self, severity: Severity, span: SourceSpan, message: impl Into<String>) {
        if self.guard.stop.is_some() {
            // After a fatal error TeX says nothing more (tex.web §93 `succumb`); code that
            // is unwinding may still notice "missing" input.
            return;
        }
        let message = message.into();
        if severity == Severity::Approximation {
            // Counted separately and capped on their own so that they can never crowd real
            // errors and warnings out of the diagnostics.
            self.approximation_count += 1;
            if self.approximation_count > MAX_RECORDED_APPROXIMATIONS {
                return;
            }
        } else if self.diagnostics.len() - self.approximations_recorded() >= 4_096
            && !message.starts_with("TeX capacity exceeded")
            && !message.starts_with("interrupted:")
        {
            return;
        }
        let file = self.file_name_of(span.file);
        match severity {
            Severity::Error => {
                self.transcript.print_nl(Selector::TermAndLog, "! ");
                self.transcript.print(Selector::TermAndLog, &message);
                self.transcript.print_char(Selector::TermAndLog, '.');
                if span.line > 0 {
                    self.transcript
                        .print_nl(Selector::TermAndLog, &format!("l.{} ({file})", span.line));
                }
                self.transcript.print_ln(Selector::TermAndLog);
            }
            Severity::Warning => {
                self.transcript.print_nl(Selector::TermAndLog, "Ferritex Warning: ");
                self.transcript.print(Selector::TermAndLog, &message);
                if span.line > 0 {
                    self.transcript.print(
                        Selector::TermAndLog,
                        &format!(" on input line {} ({file})", span.line),
                    );
                }
                self.transcript.print_char(Selector::TermAndLog, '.');
                self.transcript.print_ln(Selector::TermAndLog);
            }
            Severity::Approximation => {
                self.transcript.print_nl(Selector::LogOnly, "Ferritex approximation: ");
                self.transcript.print(Selector::LogOnly, &message);
                if span.line > 0 {
                    self.transcript.print(
                        Selector::LogOnly,
                        &format!(" on input line {} ({file})", span.line),
                    );
                }
                self.transcript.print_char(Selector::LogOnly, '.');
                self.transcript.print_ln(Selector::LogOnly);
            }
        }
        self.diagnostics.push(VmDiagnostic {
            severity,
            message,
            file,
            span,
        });
    }

    /// Where diagnostic output goes (tex.web §245 begin_diagnostic): the log, and the
    /// terminal too when `\tracingonline` is positive.
    fn diagnostic_selector(&self) -> Selector {
        if self.eqtb.count(CountReg::TRACING_ONLINE) > 0 {
            Selector::TermAndLog
        } else {
            Selector::LogOnly
        }
    }

    /// The primitive a token currently means, if it is a control sequence (or active
    /// character) bound to a primitive.
    fn token_prim(&mut self, tok: Token) -> Option<PrimId> {
        let id = match tok.kind {
            TokenKind::ControlSeq(id) => id,
            TokenKind::Char {
                ch,
                cat: CatCode::Active,
            } => self.interner.intern_active(ch),
            _ => return None,
        };
        match self.eqtb.cs(id) {
            CsBinding::Primitive(p) => PrimId::from_u16(p),
            _ => None,
        }
    }

    /// Collects the name of `\csname`/`\ifcsname` (tex.web §372, e-TeX §1767): expand with
    /// `get_x_token` while character tokens arrive; the first non-character token must *mean*
    /// `\endcsname` (so `\let\cs_end:\endcsname` works), otherwise TeX complains "Missing
    /// \endcsname inserted" (§373) and backs the offending token up.
    fn read_until_endcsname(&mut self) -> String {
        let mut out = String::new();
        while let Some(tok) = self.next_expanded_token() {
            match tok.kind {
                TokenKind::Char { ch, .. } => out.push(ch),
                _ => {
                    if self.token_prim(tok) != Some(PrimId::Endcsname) {
                        let esc = self.escape_prefix_str();
                        self.report(
                            Severity::Error,
                            tok.span,
                            format!("Missing {esc}endcsname inserted"),
                        );
                        self.back_input(tok);
                    }
                    break;
                }
            }
        }
        out
    }

    fn consume_optional_equals(&mut self) {
        while let Some(tok) = self.next_expanded_token() {
            match tok.kind {
                TokenKind::Char {
                    cat: CatCode::Space,
                    ..
                } => continue,
                TokenKind::Char { ch: '=', .. } => {
                    // Skip spaces after `=`
                    while let Some(t2) = self.next_expanded_token() {
                        if !matches!(
                            t2.kind,
                            TokenKind::Char {
                                cat: CatCode::Space,
                                ..
                            }
                        ) {
                            self.back_input(t2);
                            break;
                        }
                    }
                    return;
                }
                _ => {
                    self.back_input(tok);
                    return;
                }
            }
        }
    }

    /// `\the` (§465): see [`scan::TexVm::the_toks`].
    fn eval_the_tokens(&mut self, span: SourceSpan) -> Vec<Token> {
        self.the_toks(span)
    }

    fn read_code_table_val(&self, prim: PrimId, ch_idx: usize) -> i32 {
        match prim {
            PrimId::Catcode => self.eqtb.catcode((ch_idx as u8) as char) as i32,
            PrimId::Mathcode => self.eqtb.code(CodeTable::MathCode, ch_idx),
            PrimId::Delcode => self.eqtb.code(CodeTable::DelCode, ch_idx),
            PrimId::Sfcode => self.eqtb.code(CodeTable::SfCode, ch_idx),
            PrimId::Lccode => self.eqtb.code(CodeTable::LcCode, ch_idx),
            PrimId::Uccode => self.eqtb.code(CodeTable::UcCode, ch_idx),
            _ => 0,
        }
    }

    /// Reads a TeX `<number>` (`scan_int`, §440): decimal, octal `'177`, hex `"2201`,
    /// character constants `` `\^^K ``, and internal quantities coerced to integers.
    pub fn read_integer(&mut self) -> i32 {
        self.scan_int()
    }

    fn parse_glue_from_str(&self, raw: &str) -> GlueSpec {
        let lower = raw.trim();
        let (base_part, rest_after_plus) = if let Some(idx) = lower.find("plus") {
            (&lower[..idx], Some(&lower[idx + 4..]))
        } else {
            (lower, None)
        };

        let mut stretch = Scaled::ZERO;
        let mut stretch_order = GlueOrder::Normal;
        let mut shrink = Scaled::ZERO;
        let mut shrink_order = GlueOrder::Normal;

        let base_str = if let Some(r) = rest_after_plus {
            let (plus_str, minus_opt) = if let Some(m_idx) = r.find("minus") {
                (&r[..m_idx], Some(&r[m_idx + 5..]))
            } else {
                (r, None)
            };
            (stretch, stretch_order) = self.parse_flex_component(plus_str);
            if let Some(m_str) = minus_opt {
                (shrink, shrink_order) = self.parse_flex_component(m_str);
            }
            base_part
        } else if let Some(m_idx) = base_part.find("minus") {
            let (b, m_str) = (&base_part[..m_idx], &base_part[m_idx + 5..]);
            (shrink, shrink_order) = self.parse_flex_component(m_str);
            b
        } else {
            base_part
        };

        let width = self.parse_dimen_from_str(base_str);
        GlueSpec {
            width,
            stretch,
            stretch_order,
            shrink,
            shrink_order,
        }
    }

    fn parse_flex_component(&self, s: &str) -> (Scaled, GlueOrder) {
        let t = s.trim();
        let order = if t.ends_with("filll") {
            GlueOrder::Filll
        } else if t.ends_with("fill") {
            GlueOrder::Fill
        } else if t.ends_with("fil") {
            GlueOrder::Fil
        } else {
            GlueOrder::Normal
        };
        (self.parse_dimen_from_str(t), order)
    }

    /// Reads a TeX `<dimen>` from the token stream (`scan_normal_dimen`, §448).
    fn read_stream_dimen(&mut self) -> Scaled {
        self.scan_normal_dimen()
    }

    /// Reads a TeX `<glue>` from the token stream (`scan_glue(glue_val)`, §461).
    fn read_stream_glue(&mut self) -> GlueSpec {
        self.scan_glue(Level::Glue)
    }

    /// TeX's `scan_keyword` (§407) for a lower-case keyword.
    fn try_consume_keyword(&mut self, kw: &str) -> bool {
        self.scan_keyword(kw.as_bytes())
    }

    fn read_font_ident(&mut self) -> FontKey {
        while let Some(tok) = self.next_expanded_token() {
            match tok.kind {
                TokenKind::Char {
                    cat: CatCode::Space,
                    ..
                } => continue,
                TokenKind::ControlSeq(id) => match self.eqtb.cs(id) {
                    CsBinding::FontDef(slot) => return self.fonts.slot_font_key(slot),
                    CsBinding::Primitive(p) => match PrimId::from_u16(p) {
                        Some(PrimId::Font | PrimId::NullFont) => return self.eqtb.font(),
                        Some(
                            PrimId::TextFont | PrimId::ScriptFont | PrimId::ScriptScriptFont,
                        ) => {
                            let tier = match PrimId::from_u16(p) {
                                Some(PrimId::ScriptFont) => 1,
                                Some(PrimId::ScriptScriptFont) => 2,
                                _ => 0,
                            };
                            let fam = self.read_integer().clamp(0, 15) as usize;
                            let slot = self.eqtb.math_fam_font(tier, fam);
                            return self.fonts.slot_font_key(slot);
                        }
                        _ => {
                            self.back_input(tok);
                            break;
                        }
                    },
                    _ => {
                        self.back_input(tok);
                        break;
                    }
                },
                _ => {
                    self.back_input(tok);
                    break;
                }
            }
        }
        self.eqtb.font()
    }

    /// Enter a nested math list or braced math group. In TeX these are groups (`math_group`,
    /// `math_left_group`, ...), so their nesting counts against "grouping levels" (tex.web
    /// §274); the native stack is checked too. Returns `false` (run stopped) when too deep.
    fn enter_math_nesting(&mut self) -> bool {
        let depth = self.eqtb.group_level() + self.guard.math_depth;
        if depth >= ferritex_core::eqtb::MAX_GROUP_LEVEL {
            self.overflow("grouping levels", ferritex_core::eqtb::MAX_GROUP_LEVEL as usize + 1);
            return false;
        }
        if self.guard.native_stack_exhausted() {
            self.overflow("native stack size", self.guard.limits.native_stack_bytes);
            return false;
        }
        self.guard.math_depth += 1;
        true
    }

    /// Execute VM forward until the next `StomachCommand` is produced (or EOF).
    pub fn next_stomach_command(&mut self) -> Option<StomachCommand> {
        let mut tokens = 0usize;
        self.next_stomach_command_after(&mut tokens)
    }

    /// [`Self::next_stomach_command`] for the layout engine, which also needs to know where
    /// TeX's ligature/kern runs end: a `CharBoundary` comes before a character that
    /// something other than expansion separates from what came before.
    pub fn next_layout_command(&mut self) -> Option<StomachCommand> {
        let mut tokens = 0usize;
        let cmd = self.next_stomach_command_after(&mut tokens)?;
        // tex.web §1038: the main loop's look-ahead takes the next character into the same
        // run only if nothing but expansion came before it. Each token read here is an
        // unexpandable command, so a character after more than one of them is preceded by
        // something like `{`, `}` or `\relax`.
        if tokens > 1 && matches!(cmd, StomachCommand::Char { .. }) {
            self.pending_box_ends.push(cmd);
            return Some(StomachCommand::CharBoundary);
        }
        Some(cmd)
    }

    /// The loop of [`Self::next_stomach_command`]; `tokens` counts the unexpandable tokens it
    /// read.
    fn next_stomach_command_after(&mut self, tokens: &mut usize) -> Option<StomachCommand> {
        loop {
            if !self.pending_box_ends.is_empty() {
                return Some(self.pending_box_ends.remove(0));
            }
            if self.eqtb.save_overflowed() {
                // tex.web §273 `check_full_save_stack`.
                self.overflow("save size", self.eqtb.save_size);
                return None;
            }
            let tok = self.next_expanded_token()?;
            *tokens += 1;
            if self.dont_expand {
                continue; // `\noexpand\cs`: \cs means \relax this once (tex.web §358)
            }
            let span = tok.span;

            match tok.kind {
                TokenKind::Char { ch, cat } => match cat {
                    CatCode::BeginGroup => {
                        self.open_group();
                    }
                    CatCode::EndGroup => {
                        if let Some(cmd) = self.end_vbox_paragraph(tok) {
                            return Some(cmd);
                        }
                        self.close_group();
                    }
                    CatCode::Space => {
                        return Some(StomachCommand::Space {
                            font: self.eqtb.font(),
                            non_breaking: false,
                            span,
                        });
                    }
                    CatCode::Active if ch == '~' => {
                        self.in_hmode_hint = true;
                        return Some(StomachCommand::Space {
                            font: self.eqtb.font(),
                            non_breaking: true,
                            span,
                        });
                    }
                    CatCode::MathShift => {
                        let mut is_display = false;
                        if let Some(peek) = self.next_raw_token() {
                            if matches!(
                                peek.kind,
                                TokenKind::Char {
                                    cat: CatCode::MathShift,
                                    ..
                                }
                            ) {
                                is_display = true;
                            } else {
                                self.back_input(peek);
                            }
                        }
                        if is_display {
                            self.in_hmode_hint = false;
                            let (rows, env) = self.scan_display(
                                math::MathEnd {
                                    shift: true,
                                    double: true,
                                    ..Default::default()
                                },
                                DisplayKind::Single,
                                false,
                            );
                            let (safe_offset, line) = self.current_safe_main_cursor();
                            return Some(StomachCommand::DisplayMath {
                                rows,
                                kind: DisplayKind::Single,
                                from_bracket: false,
                                env,
                                color_rgba: self.eqtb.color_rgba(),
                                span,
                                safe_offset,
                                line,
                            });
                        } else {
                            self.in_hmode_hint = true;
                            let formula = self.scan_inline_formula(math::MathEnd {
                                shift: true,
                                ..Default::default()
                            });
                            return Some(StomachCommand::InlineMath {
                                formula,
                                color_rgba: self.eqtb.color_rgba(),
                                span,
                            });
                        }
                    }
                    CatCode::AlignTab => {
                        self.in_hmode_hint = true;
                        return Some(StomachCommand::HSkip {
                            glue: GlueSpec::fixed(Scaled::from_pt_int(12)),
                            span,
                        });
                    }
                    _ => {
                        self.in_hmode_hint = true;
                        return Some(StomachCommand::Char {
                            ch,
                            font: self.eqtb.font(),
                            color_rgba: self.eqtb.color_rgba(),
                            span,
                        });
                    }
                },
                TokenKind::ControlSeq(cs_id) => match self.eqtb.cs(cs_id) {
                    CsBinding::Primitive(p) => {
                        if let Some(cmd) =
                            self.dispatch_primitive(PrimId::from_u16(p)?, cs_id, span)
                        {
                            return Some(cmd);
                        }
                    }
                    // §1224/§1228: assignments to parameters and `\countdef`'d registers
                    CsBinding::CountDef(idx) => {
                        let global = self.take_global_flag();
                        self.assign_register(Level::Int, idx as usize, global);
                    }
                    CsBinding::DimenDef(idx) => {
                        let global = self.take_global_flag();
                        self.assign_register(Level::Dimen, idx as usize, global);
                    }
                    CsBinding::SkipDef(idx) => {
                        let global = self.take_global_flag();
                        self.assign_register(Level::Glue, idx as usize, global);
                    }
                    CsBinding::MuskipDef(idx) => {
                        let global = self.take_global_flag();
                        self.assign_register(Level::Mu, idx as usize, global);
                    }
                    CsBinding::ToksDef(idx) => {
                        let global = self.take_global_flag();
                        self.assign_toks(idx as usize, global);
                    }
                    CsBinding::FontDef(slot) => {
                        let global = self.take_global_flag();
                        let fk = self.fonts.slot_font_key(slot);
                        self.eqtb.set_font(fk, global);
                        self.flush_after_assignment();
                    }
                    CsBinding::CharDef(code) => {
                        let ch = decode_cmr_slot_to_unicode((code & 0xff) as u8);
                        self.in_hmode_hint = true;
                        return Some(StomachCommand::Char {
                            ch,
                            font: self.eqtb.font(),
                            color_rgba: self.eqtb.color_rgba(),
                            span,
                        });
                    }
                    CsBinding::MathCharDef(_) => {
                        // "Missing $ inserted": the character as a formula of its own.
                        self.in_hmode_hint = true;
                        let formula = self.math_command_as_formula(cs_id, span);
                        return Some(StomachCommand::InlineMath {
                            formula,
                            color_rgba: self.eqtb.color_rgba(),
                            span,
                        });
                    }
                    CsBinding::LetChar(ch, cat) => match cat {
                        CatCode::BeginGroup => self.open_group(),
                        CatCode::EndGroup => {
                            if let Some(cmd) = self.end_vbox_paragraph(tok) {
                                return Some(cmd);
                            }
                            self.close_group();
                        }
                        _ => {
                            self.in_hmode_hint = true;
                            return Some(StomachCommand::Char {
                                ch,
                                font: self.eqtb.font(),
                                color_rgba: self.eqtb.color_rgba(),
                                span,
                            });
                        }
                    },
                    CsBinding::Undefined => {
                        let _ = self.take_global_flag();
                        let name = self.interner.resolve(cs_id).to_string();
                        self.report(
                            Severity::Error,
                            span,
                            format!("Undefined control sequence \\{name}"),
                        );
                    }
                    CsBinding::Macro(mid) => {
                        let mdef = self.macros.get_arc(mid);
                        let repl = self.instantiate_macro(&mdef, cs_id, span);
                        self.push_tokens(repl);
                    }
                },
                TokenKind::ParamSlot(_) => {}
            }
        }
    }

}

fn infer_template_align(
    pre: &[Token],
    post: &[Token],
    interner: &SymbolInterner,
) -> ColAlign {
    let has_flex = |toks: &[Token]| {
        toks.iter().any(|t| match t.kind {
            TokenKind::ControlSeq(id) => {
                matches!(interner.resolve(id), "hfil" | "hfill" | "hss")
            }
            _ => false,
        })
    };
    match (has_flex(pre), has_flex(post)) {
        (true, true) => ColAlign::Center,
        (true, false) => ColAlign::Right,
        _ => ColAlign::Left,
    }
}

fn tokens_match_template(a: &[Token], b: &[Token]) -> bool {
    a.len() == b.len() && a.iter().zip(b.iter()).all(|(x, y)| x.kind == y.kind)
}

fn balanced_without_outer(slice: &[Token]) -> bool {
    let mut depth = 0i32;
    for t in slice {
        match t.kind {
            TokenKind::Char {
                cat: CatCode::BeginGroup,
                ..
            } => depth += 1,
            TokenKind::Char {
                cat: CatCode::EndGroup,
                ..
            } => {
                depth -= 1;
                if depth < 0 {
                    return false;
                }
            }
            _ => {}
        }
    }
    depth == 0
}

fn to_roman_lower(mut n: i32) -> String {
    if n <= 0 {
        return String::new();
    }
    let table = [
        (1000, "m"),
        (900, "cm"),
        (500, "d"),
        (400, "cd"),
        (100, "c"),
        (90, "xc"),
        (50, "l"),
        (40, "xl"),
        (10, "x"),
        (9, "ix"),
        (5, "v"),
        (4, "iv"),
        (1, "i"),
    ];
    let mut out = String::new();
    for &(val, sym) in &table {
        while n >= val {
            out.push_str(sym);
            n -= val;
        }
    }
    out
}

fn decode_cmr_slot_to_unicode(slot: u8) -> char {
    match slot {
        0x0b => 'f', // ff
        0x0c => 'f', // fi
        0x0d => 'f', // fl
        0x10 => 'i', // dotless i
        0x11 => 'j', // dotless j
        0x19 => '\u{00df}', // ss
        0x1a => '\u{00e6}', // ae
        0x1b => '\u{0153}', // oe
        0x1c => '\u{00f8}', // o-slash
        0x1d => '\u{00c6}', // AE
        0x1e => '\u{0152}', // OE
        0x1f => '\u{00d8}', // O-slash
        0x20..=0x7e => slot as char,
        _ => '?',
    }
}

fn apply_tex_accent(acc_code: i32, base: char) -> char {
    match (acc_code, base) {
        (18, 'a') => '\u{00e0}',
        (18, 'e') => '\u{00e8}',
        (19, 'a') => '\u{00e1}',
        (19, 'e') => '\u{00e9}',
        (19, 'i') => '\u{00ed}',
        (19, 'o') => '\u{00f3}',
        (19, 'u') => '\u{00fa}',
        (125, 'o') => '\u{0151}',
        (125, 'O') => '\u{0150}',
        (125, 'u') => '\u{0171}',
        (127, 'a') => '\u{00e4}',
        (127, 'e') => '\u{00eb}',
        (127, 'o') => '\u{00f6}',
        (127, 'O') => '\u{00d6}',
        (127, 'u') => '\u{00fc}',
        (126, 'n') => '\u{00f1}',
        _ => base,
    }
}

fn apply_latex_accent(acc: &str, base: char) -> char {
    match (acc, base) {
        ("'", 'a') => '\u{00e1}',
        ("'", 'A') => '\u{00c1}',
        ("'", 'c') => '\u{0107}',
        ("'", 'C') => '\u{0106}',
        ("'", 'e') => '\u{00e9}',
        ("'", 'E') => '\u{00c9}',
        ("'", 'i') => '\u{00ed}',
        ("'", 'o') => '\u{00f3}',
        ("'", 's') => '\u{015b}',
        ("'", 'u') => '\u{00fa}',
        ("'", 'y') => '\u{00fd}',
        ("`", 'a') => '\u{00e0}',
        ("`", 'e') => '\u{00e8}',
        ("`", 'i') => '\u{00ec}',
        ("`", 'o') => '\u{00f2}',
        ("`", 'u') => '\u{00f9}',
        ("\"", 'a') => '\u{00e4}',
        ("\"", 'A') => '\u{00c4}',
        ("\"", 'e') => '\u{00eb}',
        ("\"", 'i') => '\u{00ef}',
        ("\"", 'o') => '\u{00f6}',
        ("\"", 'O') => '\u{00d6}',
        ("\"", 'u') => '\u{00fc}',
        ("\"", 'U') => '\u{00dc}',
        ("^", 'a') => '\u{00e2}',
        ("^", 'e') => '\u{00ea}',
        ("^", 'i') => '\u{00ee}',
        ("^", 'o') => '\u{00f4}',
        ("^", 'u') => '\u{00fb}',
        ("~", 'a') => '\u{00e3}',
        ("~", 'n') => '\u{00f1}',
        ("~", 'o') => '\u{00f5}',
        ("H", 'o') => '\u{0151}',
        ("H", 'O') => '\u{0150}',
        ("H", 'u') => '\u{0171}',
        ("H", 'U') => '\u{0170}',
        ("v", 'c') => '\u{010d}',
        ("v", 'C') => '\u{010c}',
        ("v", 's') => '\u{0161}',
        ("v", 'S') => '\u{0160}',
        ("v", 'z') => '\u{017e}',
        ("v", 'Z') => '\u{017d}',
        ("c", 'c') => '\u{00e7}',
        ("c", 'C') => '\u{00c7}',
        ("c", 's') => '\u{015f}',
        ("c", 'S') => '\u{015e}',
        ("c", 't') => '\u{0163}',
        ("c", 'T') => '\u{0162}',
        (".", 'c') => '\u{010b}',
        (".", 'C') => '\u{010a}',
        (".", 'e') => '\u{0117}',
        (".", 'E') => '\u{0116}',
        (".", 'g') => '\u{0121}',
        (".", 'G') => '\u{0120}',
        (".", 'I') => '\u{0130}',
        (".", 'z') => '\u{017c}',
        (".", 'Z') => '\u{017b}',
        ("r", 'a') => '\u{00e5}',
        ("r", 'A') => '\u{00c5}',
        ("r", 'u') => '\u{016f}',
        ("r", 'U') => '\u{016e}',
        ("k", 'a') => '\u{0105}',
        ("k", 'A') => '\u{0104}',
        ("k", 'e') => '\u{0119}',
        ("k", 'E') => '\u{0118}',
        ("u", 'a') => '\u{0103}',
        ("u", 'A') => '\u{0102}',
        ("u", 'g') => '\u{011f}',
        ("u", 'G') => '\u{011e}',
        ("=", 'a') => '\u{0101}',
        ("=", 'e') => '\u{0113}',
        ("=", 'i') => '\u{012b}',
        ("=", 'o') => '\u{014d}',
        ("=", 'u') => '\u{016b}',
        _ => base,
    }
}

fn bytes_to_upper_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut s = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        s.push(HEX[(b >> 4) as usize] as char);
        s.push(HEX[(b & 0x0f) as usize] as char);
    }
    s
}

fn hex_to_string(hex: &str) -> String {
    let mut out = Vec::new();
    let digits: Vec<u8> = hex
        .bytes()
        .filter_map(|b| match b {
            b'0'..=b'9' => Some(b - b'0'),
            b'a'..=b'f' => Some(b - b'a' + 10),
            b'A'..=b'F' => Some(b - b'A' + 10),
            _ => None,
        })
        .collect();
    for pair in digits.chunks(2) {
        if pair.len() == 2 {
            out.push((pair[0] << 4) | pair[1]);
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use ferritex_vfs::MemoryVfs;

    #[test]
    fn expands_macros_conditionals_and_vspace() {
        let vfs = MemoryVfs::new();
        let mut fonts = FontSystem::load_from_vfs(&vfs);
        let mut hyphen = HyphenationDict::new();
        let mut interner = SymbolInterner::new();
        let mut macros = MacroArena::new();
        let eqtb = Eqtb::new();

        let src = br#"
\newcommand{\gap}[1][4mm]{\vspace{#1}}
\def\greet#1{Hello #1!}
\begin{document}
\ifnum \numexpr 2 + 3 * 2 \relax > 7
\greet{arXiv}
\else
Wrong
\fi
\gap[-2.5mm]
\end{document}
"#;
        let mut vm = TexVm::new(eqtb, &mut interner, &mut macros, &mut fonts, &mut hyphen, &vfs);
        vm.mount_main_source(Arc::from(&src[..]), 0, 1);

        let mut chars = String::new();
        let mut saw_begin = false;
        let mut vspace_sp = None;
        while let Some(cmd) = vm.next_stomach_command() {
            match cmd {
                StomachCommand::BeginDocument { .. } => saw_begin = true,
                StomachCommand::Char { ch, .. } => chars.push(ch),
                StomachCommand::Space { .. } => chars.push(' '),
                StomachCommand::VSkip { glue, .. } => vspace_sp = Some(glue.width),
                StomachCommand::EndDocument => break,
                _ => {}
            }
        }
        assert!(saw_begin);
        assert_eq!(chars.trim(), "Hello arXiv!");
        let v = vspace_sp.expect("expected \\vspace command");
        assert!(v.to_pt_f64() < -7.0 && v.to_pt_f64() > -7.2);
    }

    #[test]
    fn tracingmacros_logs_macro_text_and_arguments() {
        let vfs = MemoryVfs::new();
        let mut fonts = FontSystem::load_from_vfs(&vfs);
        let mut hyphen = HyphenationDict::new();
        let mut interner = SymbolInterner::new();
        let mut macros = MacroArena::new();
        let src = br"\catcode`\{=1 \catcode`\}=2 \catcode`\#=6
\def\a#1.#2{[#1|#2]}\tracingmacros=1 \edef\b{\a x.{yy}}\tracingmacros=0 \a z.w
";
        let mut vm =
            TexVm::new_initex(&mut interner, &mut macros, &mut fonts, &mut hyphen, &vfs);
        vm.mount_main_source(Arc::from(&src[..]), 0, 1);
        while vm.next_stomach_command().is_some() {}
        // tex.web §400/§401: "\a #1.#2->[#1|#2]", then "#1<-x", "#2<-yy" (log only).
        assert_eq!(vm.transcript.log(), "\n\\a #1.#2->[#1|#2]\n#1<-x\n#2<-yy\n");
        assert_eq!(vm.transcript.terminal(), "");
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn boots_unmodified_texlive_plain_tex_and_roundtrips_rtexfmt() {
        use ferritex_vfs::native::NativeVfs;

        let vfs = NativeVfs::new(".");
        let plain_bytes = vfs
            .read_file("plain.tex")
            .expect("expected TeX Live plain.tex");

        let mut fonts = FontSystem::load_from_vfs(&vfs);
        let mut hyphen = HyphenationDict::new();
        let mut interner = SymbolInterner::new();
        let mut macros = MacroArena::new();

        let mut vm = TexVm::new_initex(
            &mut interner,
            &mut macros,
            &mut fonts,
            &mut hyphen,
            &vfs,
        );
        let snap = vm.build_format_snapshot("plain", plain_bytes);

        assert_eq!(
            vm.diagnostics.len(),
            0,
            "expected ZERO undefined control sequences booting unmodified plain.tex, got: {:?}",
            vm.diagnostics
        );
        assert!(
            snap.hyphenation.pattern_count() > 4000,
            "expected >4000 Liang patterns from hyphen.tex, got {}",
            snap.hyphenation.pattern_count()
        );
        assert!(snap.hyphenation.exception_count() >= 10);

        // Verify binary format serialization & deserialization round-trip!
        let fmt_bytes = snap.to_bytes();
        let restored = FormatSnapshot::from_bytes(&fmt_bytes).expect("decode plain.rtexfmt");
        assert_eq!(restored.format_name, "plain");
        assert_eq!(
            restored.hyphenation.pattern_count(),
            snap.hyphenation.pattern_count()
        );
        // Verify `\fmtversion` macro from line 1241 of `plain.tex`!
        let fmtver_id = restored.interner.lookup("fmtversion").expect("\\fmtversion defined");
        assert!(matches!(restored.eqtb.cs(fmtver_id), CsBinding::Macro(_)));
    }

    #[test]
    fn expl3_pdftex_etex_and_virtual_io_primitives() {
        let vfs = MemoryVfs::new();
        let mut fonts = FontSystem::load_from_vfs(&vfs);
        let mut hyphen = HyphenationDict::new();
        let mut interner = SymbolInterner::new();
        let mut macros = MacroArena::new();
        let eqtb = Eqtb::new();

        let src = br#"
\def\strip#1>{}
\def\currdir{./}
\openout15=scratch.aux
\write15{2026-11-30}
\closeout15
\endlinechar=-1
\openin0=./scratch.aux
\read0 to \loadedline
\closein0
\endlinechar=13
\protected\def\keepme{SAFE}
\def\inner{42}
\edef\expcheck{\expanded{\noexpand\keepme-\inner}}
\ExplSyntaxOn
\def\my_expl_fn:n #1 { [#1] }
\ExplSyntaxOff
\begin{document}
\expandafter\strip\meaning\currdir|
\loadedline|
\ifnum\pdfstrcmp{abc}{abd}=-1 CMP_OK\fi|
\unless\ifnum 3>5 UNLESS_OK\fi|
\pdfmdfivesum{abc}|
\ExplSyntaxOn \my_expl_fn:n { x ~ y } \ExplSyntaxOff
\end{document}
"#;
        let mut vm = TexVm::new(eqtb, &mut interner, &mut macros, &mut fonts, &mut hyphen, &vfs);
        vm.mount_main_source(Arc::from(&src[..]), 0, 1);

        let mut out = String::new();
        while let Some(cmd) = vm.next_stomach_command() {
            match cmd {
                StomachCommand::Char { ch, .. } => out.push(ch),
                StomachCommand::Space { .. } => {
                    if !out.ends_with(' ') {
                        out.push(' ');
                    }
                }
                StomachCommand::EndDocument => break,
                _ => {}
            }
        }
        assert_eq!(vm.diagnostics.len(), 0, "unexpected diags: {:?}", vm.diagnostics);
        assert!(out.contains("./|"), "got: {out}");
        assert!(out.contains("2026-11-30|"), "got: {out}");
        assert!(out.contains("CMP_OK|"), "got: {out}");
        assert!(out.contains("UNLESS_OK|"), "got: {out}");
        assert!(out.contains("900150983CD24FB0D6963F7D28E17F72|"), "got: {out}");
        assert!(out.contains("[x y]"), "got: {out}");
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn boots_texlive_pdflatex_ini_format_cleanly() {
        use ferritex_vfs::native::NativeVfs;

        let vfs = NativeVfs::new(".");
        let ini_bytes = vfs
            .read_file("pdflatex.ini")
            .expect("expected TeX Live pdflatex.ini");

        let mut fonts = FontSystem::load_from_vfs(&vfs);
        let mut hyphen = HyphenationDict::new();
        let mut interner = SymbolInterner::new();
        let mut macros = MacroArena::new();

        let mut vm = TexVm::new_initex(
            &mut interner,
            &mut macros,
            &mut fonts,
            &mut hyphen,
            &vfs,
        );
        let snap = vm.build_format_snapshot("pdflatex", ini_bytes);
        // The boot is clean except for the Greek hyphenation loaders: Ferritex's lexer reads
        // UTF-8 as characters, so `loadhyph-grc/-el-*.tex` take their Unicode-engine branch
        // (pdfTeX reads bytes) and set \lccode of code points above 255.
        const TOLERATED: &[&str] = &[
            "loadhyph-grc.tex",
            "loadhyph-el-monoton.tex",
            "loadhyph-el-polyton.tex",
        ];
        let diags: Vec<_> = vm.diagnostics.iter()
            .filter(|d| !TOLERATED.contains(&d.file.as_str()))
            .collect();
        assert_eq!(
            diags.len(),
            0,
            "expected ZERO diagnostics booting pdflatex.ini, got: {diags:?}"
        );
        assert!(snap.hyphenation.pattern_count() > 4000);
        // Verify l3names.dtx aliased primitives (`\tex_expanded:D`) exist in `pdflatex.rtexfmt`!
        let tex_exp_id = snap
            .interner
            .lookup("tex_expanded:D")
            .expect("\\tex_expanded:D registered by l3names.dtx");
        assert!(matches!(snap.eqtb.cs(tex_exp_id), CsBinding::Primitive(_)));
    }

    #[test]
    fn wave3_allocators_etoolbox_xypic_and_includepdf_pages() {
        assert_eq!(TexVm::parse_includepdf_pages("", 5), vec![1]);
        assert_eq!(TexVm::parse_includepdf_pages("pages=-", 4), vec![1, 2, 3, 4]);
        assert_eq!(
            TexVm::parse_includepdf_pages("scale=0.9, pages={1, 3-5, last}", 7),
            vec![1, 3, 4, 5, 7]
        );

        let vfs = MemoryVfs::new();
        let mut fonts = FontSystem::load_from_vfs(&vfs);
        let mut hyphen = HyphenationDict::new();
        let mut interner = SymbolInterner::new();
        let mut macros = MacroArena::new();
        let eqtb = Eqtb::new();

        let src = br#"\documentclass{article}
\newcount\mycntA
\newcount\mycntB
\newdimen\mydimA
\newskip\myskipA
\newbox\myboxA
\newread\myinA
\newwrite\myoutA
\mycntA=17
\mycntB=25
\advance\mycntA by \mycntB
\mydimA=12pt
\newtoggle{flagA}
\toggletrue{flagA}
\csdef{dyn@key}{DYNVAL}
\def\targetmacro{OLD-BODY}
\patchcmd{\targetmacro}{OLD}{NEW}{}{}
\begin{document}
CNT:\the\mycntA|
\ifdim\mydimA>10pt DIM_OK\fi|
\openout\myoutA=alloc_io.tmp
\immediate\write\myoutA{STREAM_OK}
\closeout\myoutA
\endlinechar=-1
\openin\myinA=alloc_io.tmp
\read\myinA to \streamline
\closein\myinA
\endlinechar=13
\streamline|
\iftoggle{flagA}{TOG_OK}{TOG_BAD}|
\ifstrequal{alpha}{alpha}{STR_EQ}{STR_NE}|
\csuse{dyn@key}|
\targetmacro|
A\
B|
$\xymatrix{ X \ar[r]^{f} & Y \ar[d]_{g} \\ U & V } \Hat{x} \Big{\langle} z \Big{\rangle}$
\end{document}
"#;
        let mut vm = TexVm::new(eqtb, &mut interner, &mut macros, &mut fonts, &mut hyphen, &vfs);
        vm.mount_main_source(Arc::from(&src[..]), 0, 1);

        let mut out = String::new();
        let mut math_count = 0usize;
        let mut checkpoint_eqtb: Option<Eqtb> = None;
        while let Some(cmd) = vm.next_stomach_command() {
            if checkpoint_eqtb.is_none() && out.contains("CNT:42|") {
                checkpoint_eqtb = Some(vm.eqtb.clone());
            }
            match cmd {
                StomachCommand::Char { ch, .. } => out.push(ch),
                StomachCommand::Space { .. } | StomachCommand::HSkip { .. } => {
                    if !out.ends_with(' ') {
                        out.push(' ');
                    }
                }
                StomachCommand::InlineMath { .. } => math_count += 1,
                StomachCommand::EndDocument => break,
                _ => {}
            }
        }
        assert_eq!(vm.diagnostics.len(), 0, "unexpected diags: {:?}", vm.diagnostics);
        assert!(out.contains("CNT:42|"), "got: {out}");
        assert!(out.contains("DIM_OK|"), "got: {out}");
        assert!(out.contains("STREAM_OK|"), "got: {out}");
        assert!(out.contains("TOG_OK|"), "got: {out}");
        assert!(out.contains("STR_EQ|"), "got: {out}");
        assert!(out.contains("DYNVAL|"), "got: {out}");
        assert!(out.contains("NEW-BODY|"), "got: {out}");
        assert!(out.contains("A B|"), "got: {out}");
        assert_eq!(math_count, 1);

        // Verify checkpointed Eqtb preserves allocator cursor state in CountReg::NEXT_ALLOC_COUNT.
        let ckpt = checkpoint_eqtb.expect("captured Eqtb checkpoint");
        assert!(ckpt.count(CountReg::NEXT_ALLOC_COUNT) > CountReg::ALLOC_BASE as i32);
        assert_eq!(
            ckpt.count(CountReg::NEXT_ALLOC_COUNT),
            vm.eqtb.count(CountReg::NEXT_ALLOC_COUNT)
        );
    }

    #[test]
    fn test_wave4_eps_boundingbox_and_latex_features() {
        let vfs = MemoryVfs::new();
        vfs.insert_file(
            "fig1.eps",
            b"%!PS-Adobe-3.0 EPSF-3.0\n%%BoundingBox: 10 20 154 92\nshowpage\n".to_vec(),
        );
        let eqtb = Eqtb::new();
        let mut interner = SymbolInterner::new();
        let mut macros = MacroArena::new();
        let mut fonts = FontSystem::load_from_vfs(&vfs);
        let mut hyphen = HyphenationDict::new();

        let src = br#"\documentclass{imsart}
\usepackage{mhchem,xstring}
\begin{document}
\title{Wave 4 Title}
\begin{aug}
\author{Alice\ead[label=e1]{alice@stat.org}}
\address{Dept\\ \printead{e1}}
\end{aug}
\makeatletter
\@tempdima=15pt
\@tempdimb=25pt
\dimen@=40pt
\def\urlother{\let\do\@makeother \do\$\do\%}
{\urlother $%}
\@title|
\makeatother
\IfSubStr{ferritex}{tex}{SUB_OK}{SUB_BAD}|
\foreach \k in {1,...,3} {F\k}
|\ce{H2O -> H+ + OH-}|
\includegraphics{fig1}
$\begin{array}{cc} a & b \\ \cline{1-2} c & d \end{array}$
\end{document}
"#;
        let mut vm = TexVm::new(eqtb, &mut interner, &mut macros, &mut fonts, &mut hyphen, &vfs);
        vm.mount_main_source(Arc::from(&src[..]), 0, 1);

        let mut out = String::new();
        let mut maketitle_author = String::new();
        let mut eps_box: Option<(Scaled, Scaled)> = None;
        while let Some(cmd) = vm.next_stomach_command() {
            match cmd {
                StomachCommand::Char { ch, .. } => out.push(ch),
                StomachCommand::MakeTitle { author, .. } => maketitle_author = author,
                StomachCommand::TikzDiagram { diagram, .. } => {
                    eps_box = Some((diagram.width, diagram.height));
                }
                StomachCommand::EndDocument => break,
                _ => {}
            }
        }
        let errors: Vec<_> = vm
            .diagnostics
            .iter()
            .filter(|d| d.severity == Severity::Error)
            .collect();
        assert!(errors.is_empty(), "unexpected errors: {errors:?}");
        assert!(
            vm.diagnostics
                .iter()
                .any(|d| d.severity == Severity::Warning && d.message.contains("BoundingBox")),
            "expected EPS BoundingBox warning: {:?}",
            vm.diagnostics
        );
        let (w, h) = eps_box.expect("EPS placeholder box emitted");
        // 144 bp = 144.54 pt, 72 bp = 72.27 pt
        assert!((w.to_pt_f64() - 144.54).abs() < 0.1, "w={}", w.to_pt_f64());
        assert!((h.to_pt_f64() - 72.27).abs() < 0.1, "h={}", h.to_pt_f64());
        assert_eq!(vm.eqtb.dimen(DimenReg::LATEX_TEMPDIM_A), Scaled::from_pt_int(15));
        assert_eq!(vm.eqtb.dimen(DimenReg::LATEX_TEMPDIM_B), Scaled::from_pt_int(25));
        assert_eq!(vm.eqtb.dimen(DimenReg::LATEX_DIMEN_AT), Scaled::from_pt_int(40));
        assert!(maketitle_author.contains("alice@stat.org"), "author={maketitle_author}");
        assert!(out.contains("Wave4Title|"), "out={out}");
        assert!(out.contains("SUB_OK|"), "out={out}");
        assert!(out.contains("F1F2F3|"), "out={out}");
    }
}
