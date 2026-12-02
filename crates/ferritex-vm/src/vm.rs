use std::collections::HashMap;
use std::sync::Arc;

use ferritex_core::{
    det_hash128, inspect_graphic_bytes, BoxRegData, CatCode, CodeTable, CountReg, CsBinding, CsId,
    DimenReg, Eqtb, FileId, FontKey, FontStyle, FormatSnapshot, GlueOrder, GlueSpec,
    HyphenationDict, LinkTarget, MacroArena, MacroDef, MicrotypeTable, MuskipReg, Scaled, SkipReg,
    SourceSpan, SymbolInterner, Token, TokenKind, ToksReg,
};
use ferritex_fonts::FontSystem;
use ferritex_vfs::VirtualFileSystem;

use crate::color::{parse_pdf_color_cmd, ColorPalette};
use crate::lexer::{InputFrame, ScannerState};
use crate::math_ast::{decode_knuth_mathchar, MathAccentKind, MathAtom, MathAtomKind, MathNode};
use crate::tikz::{compile_tikzpicture, CompiledTikzDiagram, TikzLabelSpec};
use crate::transcript::{Selector, Transcript};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ColAlign {
    Left,
    Center,
    Right,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum TableCellSegment {
    Text { text: String, bold: bool },
    Math(Vec<MathNode>),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TableCell {
    pub segments: Vec<TableCellSegment>,
    pub col_span: usize,
    pub align_override: Option<ColAlign>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum TableRow {
    Rule { thickness: Scaled },
    Cells(Vec<TableCell>),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct AlgorithmicLine {
    pub line_number: Option<u32>,
    pub indent_level: u8,
    pub keyword_prefix: Option<String>,
    pub body: TableCell,
    pub keyword_suffix: Option<String>,
    pub comment: Option<TableCell>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u16)]
pub enum PrimId {
    Par = 1,
    Def,
    Gdef,
    Edef,
    Xdef,
    Long,
    Outer,
    Protected,
    Global,
    Immediate,
    NewCommand,
    RenewCommand,
    ProvideCommand,
    Let,
    FutureLet,
    AfterAssignment,
    AfterGroup,
    CharDef,
    MathCharDef,
    CountDef,
    DimenDef,
    SkipDef,
    MuskipDef,
    ToksDef,
    Catcode,
    Mathcode,
    Delcode,
    Sfcode,
    Lccode,
    Uccode,
    Uppercase,
    Lowercase,
    Font,
    NullFont,
    SkewChar,
    FontDimen,
    TextFont,
    ScriptFont,
    ScriptScriptFont,
    Expandafter,
    Noexpand,
    Unexpanded,
    Detokenize,
    Csname,
    Endcsname,
    StringPrim,
    Meaning,
    RomanNumeral,
    The,
    Number,
    Jobname,
    Relax,
    BeginGroup,
    EndGroup,
    Vspace,
    Hspace,
    Vskip,
    Hskip,
    Mskip,
    Kern,
    Mkern,
    Penalty,
    Unskip,
    Unkern,
    IgnoreSpaces,
    SmallSkip,
    MedSkip,
    BigSkip,
    Vfil,
    Vfill,
    Vss,
    VfilNeg,
    Hfil,
    Hfill,
    Hss,
    HfilNeg,
    Quad,
    Qquad,
    ThinSpace,
    MedSpace,
    NegThinSpace,
    ItalicCorr,
    LineBreak,
    NewPage,
    NoIndent,
    Indent,
    Hrule,
    Vrule,
    Leaders,
    SetBox,
    Hbox,
    Vbox,
    Vtop,
    Vcenter,
    BoxUse,
    CopyBox,
    Unhbox,
    Unhcopy,
    Unvbox,
    Unvcopy,
    LastBox,
    Wd,
    Ht,
    Dp,
    Raise,
    Lower,
    MoveLeft,
    MoveRight,
    CharPrim,
    Accent,
    Discretionary,
    Halign,
    Cr,
    Crcr,
    Noalign,
    Omit,
    Span,
    Insert,
    Footnote,
    Shipout,
    Patterns,
    Hyphenation,
    Message,
    ErrMessage,
    Write,
    Read,
    OpenIn,
    CloseIn,
    OpenOut,
    CloseOut,
    Special,
    Section,
    Subsection,
    Subsubsection,
    ParagraphHeading,
    DocumentClass,
    UsePackage,
    Title,
    Author,
    Date,
    MakeTitle,
    BeginEnv,
    EndEnv,
    Item,
    Caption,
    Centering,
    Label,
    Ref,
    EqRef,
    Cite,
    BibItem,
    TextBf,
    TextIt,
    Emph,
    TextTt,
    TextRm,
    SwitchBf,
    SwitchIt,
    SwitchTt,
    SwitchRm,
    SizeTiny,
    SizeScript,
    SizeFootnote,
    SizeSmall,
    SizeNormal,
    SizeLarge1,
    SizeLarge2,
    SizeLarge3,
    SizeHuge1,
    SizeHuge2,
    Color,
    TextColor,
    SetLength,
    AddToLength,
    SetCounter,
    AddToCounter,
    StepCounter,
    Advance,
    Multiply,
    Divide,
    Count,
    Dimen,
    Skip,
    Muskip,
    Toks,
    NumExpr,
    DimExpr,
    GlueExpr,
    If,
    IfCat,
    IfNum,
    IfDim,
    IfOdd,
    IfVmode,
    IfHmode,
    IfMmode,
    IfInner,
    IfVoid,
    IfHbox,
    IfVbox,
    IfX,
    IfEof,
    IfTrue,
    IfFalse,
    IfCase,
    IfDefined,
    IfCsname,
    Or,
    Else,
    Fi,
    Input,
    EndJob,
    Dump,
    OpenDisplayMath,
    CloseDisplayMath,
    OpenInlineMath,
    CloseInlineMath,
    EscapedChar,
    TexLogo,
    LatexLogo,
    // Milestone 3: e-TeX, pdfTeX, expl3, and LaTeX2e / AMS package primitives
    Expanded,
    ScanTokens,
    EndInput,
    Unless,
    ReadLine,
    PdfStrcmp,
    PdfMdfiveSum,
    PdfFileSize,
    PdfFileModDate,
    PdfCreationDate,
    PdfFileDump,
    PdfEscapeString,
    PdfEscapeName,
    PdfEscapeHex,
    PdfUnescapeHex,
    FontName,
    EtexRevision,
    PdftexRevision,
    PdftexBanner,
    InputLineNo,
    CurrentGroupLevel,
    CurrentGroupType,
    CurrentIfLevel,
    CurrentIfType,
    CurrentIfBranch,
    PdfElapsedTime,
    HyphenChar,
    FontCharWd,
    FontCharHt,
    FontCharDp,
    FontCharIc,
    GlueStretch,
    GlueShrink,
    GlueStretchOrder,
    GlueShrinkOrder,
    IfFontChar,
    IfInCsname,
    IfPdfAbsNum,
    IfPdfAbsDim,
    IfPdfPrimitive,
    Mark,
    Marks,
    TopMark,
    FirstMark,
    BotMark,
    TopMarks,
    FirstMarks,
    BotMarks,
    Vadjust,
    Vsplit,
    ParShape,
    InteractionCmd,
    ShowIgnore,
    PdfNoopGroup,
    PdfNoopIntAssign,
    DeclareMathOperator,
    NewTheorem,
    TheoremStyle,
    Bibliography,
    BibStyle,
    NewBlock,
    LatexAccent,
    LatexSpecialGlyph,
    MakeAtLetter,
    MakeAtOther,
    ExplSyntaxOn,
    ExplSyntaxOff,
    EndCaption,
    PdfXImage,
    PdfRefXImage,
    PdfLiteral,
    PdfSave,
    PdfRestore,
    PdfSetMatrix,
    PdfColorstackInit,
    PdfColorstack,
    PdfDest,
    PdfStartLink,
    PdfEndLink,
    PdfOutline,
    DefineColor,
    ColorLet,
    ColorBox,
    FColorBox,
    PageColor,
    GraphicsPath,
    IncludeGraphics,
    RotateBox,
    ScaleBox,
    ResizeBox,
    HyperSetup,
    Href,
    Url,
    Hyperref,
    AutoRef,
    Cref,
    CrefCap,
    PageRef,
    TwoColumn,
    OneColumn,
    ColumnBreak,
    EndSpanningHeader,
    EndLinkInternal,
    TikzInline,
    NoexpandMarker,
    // Milestone 5: `microtype` & long-tail arXiv primitives (appended after NoexpandMarker to preserve `.rtexfmt` IDs)
    LpCode,
    RpCode,
    EfCode,
    PdfFontExpand,
    MicrotypeSetup,
    TextLs,
    LsStyle,
    EndTextLsInternal,
    MicrotypeConfigNoop,
    Verb,
    LstInline,
    LstSet,
    Appendix,
    Include,
    IncludeOnly,
    Affiliation,
    CiteT,
    CiteAuthor,
    CiteYear,
    SiNum,
    SiUnit,
    SiQty,
    SiAng,
    AlgCall,
    TextSc,
    PhysicsMathMacro,
    // Terminal/log output (appended to keep `.rtexfmt` primitive ids stable)
    Show,
    ShowThe,
    ShowBox,
    ShowLists,
    TypeOut,
    Today,
    FlushBottom,
    RaggedBottom,
}

/// The largest primitive id this build knows, for validating format files.
pub fn max_primitive_id() -> u16 {
    let mut v = 1u16;
    while PrimId::from_u16(v + 1).is_some() {
        v += 1;
    }
    v
}

impl PrimId {
    pub fn from_u16(v: u16) -> Option<Self> {
        if v >= 1 && v <= (Self::RaggedBottom as u16) {
            Some(unsafe { core::mem::transmute::<u16, PrimId>(v) })
        } else {
            None
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
}

#[derive(Clone, Debug)]
pub struct VmDiagnostic {
    pub severity: Severity,
    pub message: String,
    /// Name of the source file the span refers to (main file or an `\input` file).
    pub file: String,
    pub span: SourceSpan,
}

/// Date and time of the run, as TeX sets `\year`, `\month`, `\day` and `\time` at job start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JobDate {
    pub year: i32,
    pub month: i32,
    pub day: i32,
    /// Minutes since midnight.
    pub minutes: i32,
}

impl JobDate {
    /// Civil date (UTC) for a Unix timestamp.
    pub fn from_unix_seconds(secs: i64) -> Self {
        let days = secs.div_euclid(86_400);
        let minutes = (secs.rem_euclid(86_400) / 60) as i32;
        // Howard Hinnant's days-to-civil algorithm.
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z - era * 146_097;
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let day = (doy - (153 * mp + 2) / 5 + 1) as i32;
        let month = if mp < 10 { mp + 3 } else { mp - 9 } as i32;
        let year = (yoe + era * 400 + i64::from(month <= 2)) as i32;
        Self { year, month, day, minutes }
    }

    /// The current date, or `SOURCE_DATE_EPOCH` when set (reproducible builds).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn now() -> Self {
        if let Some(secs) = std::env::var("SOURCE_DATE_EPOCH")
            .ok()
            .and_then(|v| v.trim().parse::<i64>().ok())
        {
            return Self::from_unix_seconds(secs);
        }
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        Self::from_unix_seconds(secs)
    }

    /// `wasm32-unknown-unknown` has no clock; the host sets the date explicitly.
    #[cfg(target_arch = "wasm32")]
    pub fn now() -> Self {
        Self::from_unix_seconds(0)
    }

    /// LaTeX's `\today`, e.g. "December 1, 2026".
    pub fn latex_today(&self) -> String {
        const MONTHS: [&str; 12] = [
            "January", "February", "March", "April", "May", "June", "July", "August",
            "September", "October", "November", "December",
        ];
        let m = MONTHS[(self.month.clamp(1, 12) - 1) as usize];
        format!("{m} {}, {}", self.day, self.year)
    }

    /// `\pdfcreationdate` format, e.g. "D:20261201153000Z".
    pub fn pdf_date(&self) -> String {
        format!(
            "D:{:04}{:02}{:02}{:02}{:02}00Z",
            self.year,
            self.month,
            self.day,
            self.minutes / 60,
            self.minutes % 60
        )
    }
}

/// Typed layout instruction emitted by `TexVm` (Mouth + Expander) into `ferritex-layout` (Stomach).
#[derive(Clone, Debug)]
pub enum StomachCommand {
    BeginDocument {
        safe_offset: u32,
        line: u32,
    },
    EndDocument,
    Char {
        ch: char,
        font: FontKey,
        color_rgba: u32,
        span: SourceSpan,
    },
    Space {
        font: FontKey,
        non_breaking: bool,
        span: SourceSpan,
    },
    HSkip {
        glue: GlueSpec,
        span: SourceSpan,
    },
    HKern {
        width: Scaled,
    },
    HPenalty {
        penalty: i32,
    },
    VSkip {
        glue: GlueSpec,
        star: bool,
        span: SourceSpan,
        safe_offset: u32,
        line: u32,
    },
    VPenalty {
        penalty: i32,
        safe_offset: u32,
        line: u32,
    },
    EndParagraph {
        span: SourceSpan,
        safe_offset: u32,
        line: u32,
    },
    ForceLineBreak {
        extra_vspace: Scaled,
        span: SourceSpan,
    },
    NoIndent,
    NewPage {
        clear_page: bool,
        safe_offset: u32,
        line: u32,
    },
    HRule {
        height: Scaled,
        width_opt: Option<Scaled>,
        vspace_before: Scaled,
        vspace_after: Scaled,
        span: SourceSpan,
    },
    InlineRule {
        width: Scaled,
        height: Scaled,
        depth: Scaled,
        color_rgba: u32,
        span: SourceSpan,
    },
    AlignmentTable {
        col_aligns: Vec<ColAlign>,
        rows: Vec<TableRow>,
        centered: bool,
        span: SourceSpan,
        safe_offset: u32,
        line: u32,
    },
    Footnote {
        marker: String,
        inline_superscript: bool,
        text: String,
        font_size: Scaled,
        span: SourceSpan,
    },
    MakeTitle {
        title: String,
        author: String,
        date: String,
        span: SourceSpan,
    },
    SectionHeading {
        level: u8,
        number: Option<String>,
        title: String,
        span: SourceSpan,
        safe_offset: u32,
        line: u32,
    },
    BeginAbstract {
        span: SourceSpan,
    },
    EndAbstract {
        span: SourceSpan,
    },
    BeginTheoremLike {
        header: String,
        italic_body: bool,
        span: SourceSpan,
    },
    EndTheoremLike {
        qed_box: bool,
        span: SourceSpan,
    },
    ListItem {
        marker: String,
        indent: Scaled,
        dest: Option<String>,
        span: SourceSpan,
    },
    InlineMath {
        nodes: Vec<MathNode>,
        font_size: Scaled,
        color_rgba: u32,
        span: SourceSpan,
    },
    DisplayMath {
        rows: Vec<Vec<MathNode>>,
        equation_number: Option<String>,
        font_size: Scaled,
        color_rgba: u32,
        span: SourceSpan,
        safe_offset: u32,
        line: u32,
    },
    StartCaption {
        prefix: String,
        span: SourceSpan,
    },
    EndCaption,
    BeginFloat {
        placement_spec: String,
        spanning: bool,
        top_rule: bool,
    },
    EndFloat {
        glue: GlueSpec,
        bottom_rule: bool,
        span: SourceSpan,
    },
    CodeInline {
        text: String,
        span: SourceSpan,
    },
    CodeBlock {
        lines: Vec<String>,
        caption: Option<String>,
        line_numbers: bool,
        span: SourceSpan,
        safe_offset: u32,
        line: u32,
    },
    AlgorithmicBlock {
        lines: Vec<AlgorithmicLine>,
        span: SourceSpan,
        safe_offset: u32,
        line: u32,
    },
    BeginSubfigure {
        width: Scaled,
        span: SourceSpan,
    },
    EndSubfigure {
        span: SourceSpan,
    },
    IncludeImage {
        asset_path: String,
        width: Scaled,
        height: Scaled,
        page_num: u32,
        angle_milli_deg: i32,
        memo_key: u128,
        span: SourceSpan,
    },
    TikzDiagram {
        diagram: CompiledTikzDiagram,
        evaluated_labels: Vec<(TikzLabelSpec, TableCell)>,
        memo_key: u128,
        span: SourceSpan,
    },
    PdfLiteralCmd {
        raw: String,
        span: SourceSpan,
    },
    ColoredBox {
        fill_rgba: u32,
        frame_rgba: Option<u32>,
        content: TableCell,
        span: SourceSpan,
    },
    StartLink {
        target: LinkTarget,
        border_rgba: Option<u32>,
        span: SourceSpan,
    },
    EndLink,
    AnchorDest {
        name: String,
    },
    BookmarkOutline {
        level: u8,
        title: String,
        dest: String,
    },
    SetColumns {
        columns: u8,
        spanning_header: bool,
    },
    EndSpanningHeader,
    ColumnBreak,
    SetCentering(bool),
    RecordLabel {
        key: String,
        value: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct XImageRecord {
    pub asset_path: String,
    pub width: Scaled,
    pub height: Scaled,
    pub page_num: u32,
    pub total_pages: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HyperrefConfig {
    pub enabled: bool,
    pub colorlinks: bool,
    pub link_rgba: u32,
    pub cite_rgba: u32,
    pub url_rgba: u32,
}

impl Default for HyperrefConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            colorlinks: true,
            link_rgba: 0x1d4e_d8ff,
            cite_rgba: 0x1580_3dff,
            url_rgba: 0x0d94_88ff,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum TheoremStyleKind {
    #[default]
    Plain,
    Definition,
    Remark,
}

#[derive(Clone, Debug)]
pub struct TheoremEnvSpec {
    pub title: String,
    pub numbered: bool,
    pub counter_reg: usize,
    pub within_section: bool,
    pub italic_body: bool,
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
    par_cs: CsId,
    endcsname_cs: CsId,
    or_cs: CsId,
    else_cs: CsId,
    fi_cs: CsId,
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
    next_custom_counter: usize,
    scratch_files: HashMap<String, Vec<String>>,
    open_in: [Option<(Vec<String>, usize)>; 16],
    open_out: [Option<String>; 16],
    marks_store: HashMap<usize, Vec<Token>>,
    env_stack: Vec<String>,
    outer_main_offset: u32,
    outer_main_line: u32,
    pub diagnostics: Vec<VmDiagnostic>,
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
        let endcsname_cs = interner.intern("endcsname");
        let or_cs = interner.intern("or");
        let else_cs = interner.intern("else");
        let fi_cs = interner.intern("fi");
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
            par_cs,
            endcsname_cs,
            or_cs,
            else_cs,
            fi_cs,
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
            next_custom_counter: CountReg::CUSTOM_COUNTER_BASE,
            scratch_files: HashMap::new(),
            open_in: core::array::from_fn(|_| None),
            open_out: core::array::from_fn(|_| None),
            marks_store: HashMap::new(),
            env_stack: Vec::new(),
            outer_main_offset: 0,
            outer_main_line: 1,
            diagnostics: Vec::new(),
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
        if matches!(vm.eqtb.cs(par_cs), CsBinding::Undefined) {
            vm.register_all_primitives(false);
        }
        vm
    }

    /// Ensures any newly-added primitives/registers are bound into an existing `.rtexfmt` snapshot
    /// without overwriting kernel macros defined during `--ini` format creation.
    pub fn upgrade_format_snapshot(snapshot: &mut FormatSnapshot) {
        let dummy_vfs = ferritex_vfs::MemoryVfs::new();
        let mut fonts = FontSystem::load_from_vfs(&dummy_vfs);
        let mut hyph = HyphenationDict::new();
        let is_latex = snapshot.format_name.contains("latex")
            || snapshot
                .interner
                .lookup("documentclass")
                .map_or(false, |id| !matches!(snapshot.eqtb.cs(id), CsBinding::Undefined));

        let mut fresh_eqtb = Eqtb::new();
        let mut helper = TexVm {
            eqtb: fresh_eqtb,
            interner: &mut snapshot.interner,
            macros: &mut snapshot.macros,
            fonts: &mut fonts,
            hyphenation: &mut hyph,
            vfs: &dummy_vfs,
            input_stack: Vec::new(),
            par_cs: CsId(0),
            endcsname_cs: CsId(0),
            or_cs: CsId(0),
            else_cs: CsId(0),
            fi_cs: CsId(0),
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
            next_custom_counter: CountReg::CUSTOM_COUNTER_BASE,
            scratch_files: HashMap::new(),
            open_in: core::array::from_fn(|_| None),
            open_out: core::array::from_fn(|_| None),
            marks_store: HashMap::new(),
            env_stack: Vec::new(),
            outer_main_offset: 0,
            outer_main_line: 1,
            diagnostics: Vec::new(),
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
        // have special catcodes (`{`, `}`, `$`, `&`, `#`, `^`, `_`, `~` are `Other` = 12!).
        for ch in ['{', '}', '$', '&', '#', '^', '_', '~'] {
            eqtb.set_catcode(ch, CatCode::Other, true);
        }

        let par_cs = interner.intern("par");
        let endcsname_cs = interner.intern("endcsname");
        let or_cs = interner.intern("or");
        let else_cs = interner.intern("else");
        let fi_cs = interner.intern("fi");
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
            par_cs,
            endcsname_cs,
            or_cs,
            else_cs,
            fi_cs,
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
            next_custom_counter: CountReg::CUSTOM_COUNTER_BASE,
            scratch_files: HashMap::new(),
            open_in: core::array::from_fn(|_| None),
            open_out: core::array::from_fn(|_| None),
            marks_store: HashMap::new(),
            env_stack: Vec::new(),
            outer_main_offset: 0,
            outer_main_line: 1,
            diagnostics: Vec::new(),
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
        vm.register_all_primitives(true);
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

            // Activate full LaTeX2e + AMS + Virtual Font + `.bbl` authoring layer on top of kernel bootstrap
            self.register_latex_layer();
        }

        FormatSnapshot {
            format_name: format_name.to_string(),
            interner: self.interner.clone(),
            macros: self.macros.clone(),
            eqtb: self.eqtb.clone(),
            font_slots: self.fonts.slots().to_vec(),
            hyphenation: self.hyphenation.clone(),
        }
    }

    pub fn register_all_primitives(&mut self, pure_initex: bool) {
        let core_prims: &[(&str, PrimId)] = &[
            ("par", PrimId::Par),
            ("def", PrimId::Def),
            ("gdef", PrimId::Gdef),
            ("edef", PrimId::Edef),
            ("xdef", PrimId::Xdef),
            ("long", PrimId::Long),
            ("outer", PrimId::Outer),
            ("protected", PrimId::Protected),
            ("global", PrimId::Global),
            ("immediate", PrimId::Immediate),
            ("let", PrimId::Let),
            ("futurelet", PrimId::FutureLet),
            ("afterassignment", PrimId::AfterAssignment),
            ("aftergroup", PrimId::AfterGroup),
            ("chardef", PrimId::CharDef),
            ("mathchardef", PrimId::MathCharDef),
            ("countdef", PrimId::CountDef),
            ("dimendef", PrimId::DimenDef),
            ("skipdef", PrimId::SkipDef),
            ("muskipdef", PrimId::MuskipDef),
            ("toksdef", PrimId::ToksDef),
            ("catcode", PrimId::Catcode),
            ("mathcode", PrimId::Mathcode),
            ("delcode", PrimId::Delcode),
            ("sfcode", PrimId::Sfcode),
            ("lccode", PrimId::Lccode),
            ("uccode", PrimId::Uccode),
            ("uppercase", PrimId::Uppercase),
            ("lowercase", PrimId::Lowercase),
            ("font", PrimId::Font),
            ("nullfont", PrimId::NullFont),
            ("skewchar", PrimId::SkewChar),
            ("fontdimen", PrimId::FontDimen),
            ("textfont", PrimId::TextFont),
            ("scriptfont", PrimId::ScriptFont),
            ("scriptscriptfont", PrimId::ScriptScriptFont),
            ("expandafter", PrimId::Expandafter),
            ("noexpand", PrimId::Noexpand),
            ("unexpanded", PrimId::Unexpanded),
            ("normalunexpanded", PrimId::Unexpanded),
            ("expanded", PrimId::Expanded),
            ("normalexpanded", PrimId::Expanded),
            ("detokenize", PrimId::Detokenize),
            ("scantokens", PrimId::ScanTokens),
            ("endinput", PrimId::EndInput),
            ("unless", PrimId::Unless),
            ("readline", PrimId::ReadLine),
            ("pdfstrcmp", PrimId::PdfStrcmp),
            ("strcmp", PrimId::PdfStrcmp),
            ("pdfmdfivesum", PrimId::PdfMdfiveSum),
            ("mdfivesum", PrimId::PdfMdfiveSum),
            ("pdffilesize", PrimId::PdfFileSize),
            ("filesize", PrimId::PdfFileSize),
            ("pdffilemoddate", PrimId::PdfFileModDate),
            ("filemoddate", PrimId::PdfFileModDate),
            ("pdfcreationdate", PrimId::PdfCreationDate),
            ("pdffiledump", PrimId::PdfFileDump),
            ("filedump", PrimId::PdfFileDump),
            ("pdfescapestring", PrimId::PdfEscapeString),
            ("pdfescapename", PrimId::PdfEscapeName),
            ("pdfescapehex", PrimId::PdfEscapeHex),
            ("pdfunescapehex", PrimId::PdfUnescapeHex),
            ("fontname", PrimId::FontName),
            ("eTeXrevision", PrimId::EtexRevision),
            ("pdftexrevision", PrimId::PdftexRevision),
            ("pdftexbanner", PrimId::PdftexBanner),
            ("inputlineno", PrimId::InputLineNo),
            ("currentgrouplevel", PrimId::CurrentGroupLevel),
            ("currentgrouptype", PrimId::CurrentGroupType),
            ("currentiflevel", PrimId::CurrentIfLevel),
            ("currentiftype", PrimId::CurrentIfType),
            ("currentifbranch", PrimId::CurrentIfBranch),
            ("pdfelapsedtime", PrimId::PdfElapsedTime),
            ("hyphenchar", PrimId::HyphenChar),
            ("fontcharwd", PrimId::FontCharWd),
            ("fontcharht", PrimId::FontCharHt),
            ("fontchardp", PrimId::FontCharDp),
            ("fontcharic", PrimId::FontCharIc),
            ("gluestretch", PrimId::GlueStretch),
            ("glueshrink", PrimId::GlueShrink),
            ("gluestretchorder", PrimId::GlueStretchOrder),
            ("glueshrinkorder", PrimId::GlueShrinkOrder),
            ("iffontchar", PrimId::IfFontChar),
            ("ifincsname", PrimId::IfInCsname),
            ("ifpdfabsnum", PrimId::IfPdfAbsNum),
            ("ifpdfabsdim", PrimId::IfPdfAbsDim),
            ("ifpdfprimitive", PrimId::IfPdfPrimitive),
            ("mark", PrimId::Mark),
            ("marks", PrimId::Marks),
            ("topmark", PrimId::TopMark),
            ("firstmark", PrimId::FirstMark),
            ("botmark", PrimId::BotMark),
            ("splitfirstmark", PrimId::FirstMark),
            ("splitbotmark", PrimId::BotMark),
            ("topmarks", PrimId::TopMarks),
            ("firstmarks", PrimId::FirstMarks),
            ("botmarks", PrimId::BotMarks),
            ("splitfirstmarks", PrimId::FirstMarks),
            ("splitbotmarks", PrimId::BotMarks),
            ("vadjust", PrimId::Vadjust),
            ("vsplit", PrimId::Vsplit),
            ("parshape", PrimId::ParShape),
            ("batchmode", PrimId::InteractionCmd),
            ("nonstopmode", PrimId::InteractionCmd),
            ("scrollmode", PrimId::InteractionCmd),
            ("errorstopmode", PrimId::InteractionCmd),
            ("show", PrimId::Show),
            ("showthe", PrimId::ShowThe),
            ("showbox", PrimId::ShowBox),
            ("showlists", PrimId::ShowLists),
            ("showtokens", PrimId::PdfNoopGroup),
            ("showgroups", PrimId::Relax),
            ("showifs", PrimId::Relax),
            ("pdfinfo", PrimId::PdfNoopGroup),
            ("pdfcatalog", PrimId::PdfNoopGroup),
            ("pdfnames", PrimId::PdfNoopGroup),
            ("pdftrailer", PrimId::PdfNoopGroup),
            ("pdftrailerid", PrimId::PdfNoopGroup),
            ("pdfmapfile", PrimId::PdfNoopGroup),
            ("pdfmapline", PrimId::PdfNoopGroup),
            ("pdfliteral", PrimId::PdfLiteral),
            ("pdfsetmatrix", PrimId::PdfSetMatrix),
            ("pdfsave", PrimId::PdfSave),
            ("pdfrestore", PrimId::PdfRestore),
            ("pdfximage", PrimId::PdfXImage),
            ("pdfrefximage", PrimId::PdfRefXImage),
            ("pdfcolorstackinit", PrimId::PdfColorstackInit),
            ("pdfcolorstack", PrimId::PdfColorstack),
            ("pdfdest", PrimId::PdfDest),
            ("pdfstartlink", PrimId::PdfStartLink),
            ("pdfendlink", PrimId::PdfEndLink),
            ("pdfoutline", PrimId::PdfOutline),
            ("lpcode", PrimId::LpCode),
            ("rpcode", PrimId::RpCode),
            ("efcode", PrimId::EfCode),
            ("pdffontexpand", PrimId::PdfFontExpand),
            ("expandglyphsinfont", PrimId::PdfFontExpand),
            ("pdfsavepos", PrimId::Relax),
            ("pdfresettimer", PrimId::Relax),
            ("pdfendthread", PrimId::Relax),
            ("noboundary", PrimId::Relax),
            ("quitvmode", PrimId::NoIndent),
            ("leavevmode", PrimId::NoIndent),
            ("muexpr", PrimId::DimExpr),
            ("csname", PrimId::Csname),
            ("endcsname", PrimId::Endcsname),
            ("string", PrimId::StringPrim),
            ("meaning", PrimId::Meaning),
            ("romannumeral", PrimId::RomanNumeral),
            ("the", PrimId::The),
            ("number", PrimId::Number),
            ("jobname", PrimId::Jobname),
            ("relax", PrimId::Relax),
            ("begingroup", PrimId::BeginGroup),
            ("endgroup", PrimId::EndGroup),
            ("vskip", PrimId::Vskip),
            ("hskip", PrimId::Hskip),
            ("mskip", PrimId::Mskip),
            ("kern", PrimId::Kern),
            ("mkern", PrimId::Mkern),
            ("penalty", PrimId::Penalty),
            ("unskip", PrimId::Unskip),
            ("unkern", PrimId::Unkern),
            ("unpenalty", PrimId::Unkern),
            ("ignorespaces", PrimId::IgnoreSpaces),
            ("vfil", PrimId::Vfil),
            ("vfill", PrimId::Vfill),
            ("vss", PrimId::Vss),
            ("vfilneg", PrimId::VfilNeg),
            ("hfil", PrimId::Hfil),
            ("hfill", PrimId::Hfill),
            ("hss", PrimId::Hss),
            ("hfilneg", PrimId::HfilNeg),
            ("/", PrimId::ItalicCorr),
            (" ", PrimId::EscapedChar),
            ("-", PrimId::Relax),
            ("noindent", PrimId::NoIndent),
            ("indent", PrimId::Indent),
            ("hrule", PrimId::Hrule),
            ("vrule", PrimId::Vrule),
            ("leaders", PrimId::Leaders),
            ("cleaders", PrimId::Leaders),
            ("xleaders", PrimId::Leaders),
            ("setbox", PrimId::SetBox),
            ("hbox", PrimId::Hbox),
            ("vbox", PrimId::Vbox),
            ("vtop", PrimId::Vtop),
            ("vcenter", PrimId::Vcenter),
            ("box", PrimId::BoxUse),
            ("copy", PrimId::CopyBox),
            ("unhbox", PrimId::Unhbox),
            ("unhcopy", PrimId::Unhcopy),
            ("unvbox", PrimId::Unvbox),
            ("unvcopy", PrimId::Unvcopy),
            ("lastbox", PrimId::LastBox),
            ("wd", PrimId::Wd),
            ("ht", PrimId::Ht),
            ("dp", PrimId::Dp),
            ("raise", PrimId::Raise),
            ("lower", PrimId::Lower),
            ("moveleft", PrimId::MoveLeft),
            ("moveright", PrimId::MoveRight),
            ("char", PrimId::CharPrim),
            ("accent", PrimId::Accent),
            ("discretionary", PrimId::Discretionary),
            ("halign", PrimId::Halign),
            ("valign", PrimId::Halign),
            ("cr", PrimId::Cr),
            ("crcr", PrimId::Crcr),
            ("noalign", PrimId::Noalign),
            ("omit", PrimId::Omit),
            ("span", PrimId::Span),
            ("insert", PrimId::Insert),
            ("shipout", PrimId::Shipout),
            ("patterns", PrimId::Patterns),
            ("hyphenation", PrimId::Hyphenation),
            ("message", PrimId::Message),
            ("errmessage", PrimId::ErrMessage),
            ("write", PrimId::Write),
            ("read", PrimId::Read),
            ("openin", PrimId::OpenIn),
            ("closein", PrimId::CloseIn),
            ("openout", PrimId::OpenOut),
            ("closeout", PrimId::CloseOut),
            ("special", PrimId::Special),
            ("advance", PrimId::Advance),
            ("multiply", PrimId::Multiply),
            ("divide", PrimId::Divide),
            ("count", PrimId::Count),
            ("dimen", PrimId::Dimen),
            ("skip", PrimId::Skip),
            ("muskip", PrimId::Muskip),
            ("toks", PrimId::Toks),
            ("numexpr", PrimId::NumExpr),
            ("dimexpr", PrimId::DimExpr),
            ("glueexpr", PrimId::GlueExpr),
            ("if", PrimId::If),
            ("ifcat", PrimId::IfCat),
            ("ifnum", PrimId::IfNum),
            ("ifdim", PrimId::IfDim),
            ("ifodd", PrimId::IfOdd),
            ("ifvmode", PrimId::IfVmode),
            ("ifhmode", PrimId::IfHmode),
            ("ifmmode", PrimId::IfMmode),
            ("ifinner", PrimId::IfInner),
            ("ifvoid", PrimId::IfVoid),
            ("ifhbox", PrimId::IfHbox),
            ("ifvbox", PrimId::IfVbox),
            ("ifx", PrimId::IfX),
            ("ifeof", PrimId::IfEof),
            ("iftrue", PrimId::IfTrue),
            ("iffalse", PrimId::IfFalse),
            ("ifcase", PrimId::IfCase),
            ("ifdefined", PrimId::IfDefined),
            ("ifcsname", PrimId::IfCsname),
            ("or", PrimId::Or),
            ("else", PrimId::Else),
            ("fi", PrimId::Fi),
            ("input", PrimId::Input),
            ("end", PrimId::EndJob),
            ("dump", PrimId::Dump),
        ];

        for &(name, prim) in core_prims {
            let id = self.interner.intern(name);
            self.eqtb.set_cs(id, CsBinding::Primitive(prim as u16), true);
        }

        // Register all TeX82 internal integer parameters
        let count_params: &[(&str, usize)] = &[
            ("pretolerance", CountReg::PRETOLERANCE),
            ("tolerance", CountReg::TOLERANCE),
            ("hbadness", CountReg::HBADNESS),
            ("vbadness", CountReg::VBADNESS),
            ("linepenalty", CountReg::LINE_PENALTY),
            ("hyphenpenalty", CountReg::HYPHEN_PENALTY),
            ("exhyphenpenalty", CountReg::EXHYPHEN_PENALTY),
            ("binoppenalty", CountReg::BINOP_PENALTY),
            ("relpenalty", CountReg::REL_PENALTY),
            ("clubpenalty", CountReg::CLUB_PENALTY),
            ("widowpenalty", CountReg::WIDOW_PENALTY),
            ("displaywidowpenalty", CountReg::DISPLAY_WIDOW_PENALTY),
            ("brokenpenalty", CountReg::BROKEN_PENALTY),
            ("predisplaypenalty", CountReg::PREDISPLAY_PENALTY),
            ("postdisplaypenalty", CountReg::POSTDISPLAY_PENALTY),
            ("interlinepenalty", CountReg::INTERLINE_PENALTY),
            ("floatingpenalty", CountReg::FLOATING_PENALTY),
            ("outputpenalty", CountReg::OUTPUT_PENALTY),
            ("doublehyphendemerits", CountReg::DOUBLE_HYPHEN_DEMERITS),
            ("finalhyphendemerits", CountReg::FINAL_HYPHEN_DEMERITS),
            ("adjdemerits", CountReg::ADJ_DEMERITS),
            ("looseness", CountReg::LOOSENESS),
            ("pausing", CountReg::PAUSING),
            ("holdinginserts", CountReg::HOLDING_INSERTS),
            ("tracingonline", CountReg::TRACING_ONLINE),
            ("tracingmacros", CountReg::TRACING_MACROS),
            ("tracingstats", CountReg::TRACING_STATS),
            ("tracingparagraphs", CountReg::TRACING_PARAGRAPHS),
            ("tracingpages", CountReg::TRACING_PAGES),
            ("tracingoutput", CountReg::TRACING_OUTPUT),
            ("tracinglostchars", CountReg::TRACING_LOST_CHARS),
            ("tracingcommands", CountReg::TRACING_COMMANDS),
            ("tracingrestores", CountReg::TRACING_RESTORES),
            ("language", CountReg::LANGUAGE),
            ("uchyph", CountReg::UCHYPH),
            ("lefthyphenmin", CountReg::LEFT_HYPHEN_MIN),
            ("righthyphenmin", CountReg::RIGHT_HYPHEN_MIN),
            ("globaldefs", CountReg::GLOBAL_DEFS),
            ("maxdeadcycles", CountReg::MAX_DEAD_CYCLES),
            ("hangafter", CountReg::HANG_AFTER),
            ("fam", CountReg::FAM),
            ("mag", CountReg::MAG),
            ("escapechar", CountReg::ESCAPE_CHAR),
            ("defaulthyphenchar", CountReg::DEFAULT_HYPHEN_CHAR),
            ("defaultskewchar", CountReg::DEFAULT_SKEW_CHAR),
            ("endlinechar", CountReg::ENDLINE_CHAR),
            ("newlinechar", CountReg::NEWLINE_CHAR),
            ("delimiterfactor", CountReg::DELIMITER_FACTOR),
            ("time", CountReg::TIME),
            ("day", CountReg::DAY),
            ("month", CountReg::MONTH),
            ("year", CountReg::YEAR),
            ("showboxbreadth", CountReg::SHOW_BOX_BREADTH),
            ("showboxdepth", CountReg::SHOW_BOX_DEPTH),
            ("errorcontextlines", CountReg::ERROR_CONTEXT_LINES),
            ("spacefactor", CountReg::SPACE_FACTOR),
            ("insertpenalties", CountReg::INSERT_PENALTIES),
            ("eTeXversion", CountReg::ETEX_VERSION),
            ("pdftexversion", CountReg::PDFTEX_VERSION),
            ("pdfoutput", CountReg::PDF_OUTPUT),
            ("pdfminorversion", CountReg::PDF_MINOR_VERSION),
            ("pdfmajorversion", CountReg::PDF_MAJOR_VERSION),
            ("pdfcompresslevel", CountReg::PDF_COMPRESS_LEVEL),
            ("pdfobjcompresslevel", CountReg::PDF_OBJ_COMPRESS_LEVEL),
            ("pdfdecimaldigits", CountReg::PDF_DECIMAL_DIGITS),
            ("pdfpkresolution", CountReg::PDF_PK_RESOLUTION),
            ("pdfshellescape", CountReg::PDF_SHELL_ESCAPE),
            ("pdfgentounicode", CountReg::PDF_GENTOUNICODE),
            ("pdfdraftmode", CountReg::PDF_DRAFTMODE),
            ("pdfprotrudechars", CountReg::PDF_PROTRUDE_CHARS),
            ("protrudechars", CountReg::PDF_PROTRUDE_CHARS),
            ("pdfadjustspacing", CountReg::PDF_ADJUST_SPACING),
            ("adjustspacing", CountReg::PDF_ADJUST_SPACING),
            ("suppressfontnotfounderror", CountReg::SUPPRESS_FONT_NOT_FOUND),
            ("interactionmode", CountReg::INTERACTION_MODE),
            ("lastnodetype", CountReg::LAST_NODE_TYPE),
            ("lastpenalty", CountReg::LAST_PENALTY),
            ("badness", CountReg::BADNESS),
            ("deadcycles", CountReg::DEAD_CYCLES),
            ("prevgraf", CountReg::PREV_GRAF),
            ("savinghyphcodes", CountReg::SAVING_HYPH_CODES),
            ("savingvdiscards", CountReg::SAVING_VDISCARDS),
            ("lastlinefit", CountReg::LAST_LINE_FIT),
            ("predisplaydirection", CountReg::PREDISPLAY_DIRECTION),
            ("TeXXeTstate", CountReg::TEXXET_STATE),
            ("tracingassigns", CountReg::TRACING_ASSIGNS),
            ("tracinggroups", CountReg::TRACING_GROUPS),
            ("tracingifs", CountReg::TRACING_IFS),
            ("tracingnesting", CountReg::TRACING_NESTING),
            ("tracingscantokens", CountReg::TRACING_SCAN_TOKENS),
            ("synctex", CountReg::SYNCTEX),
            ("pdflastximage", CountReg::PDF_LAST_XIMAGE),
            ("pdflastximagepages", CountReg::PDF_LAST_XIMAGE_PAGES),
            ("pdfinclusionerrorlevel", CountReg::PDF_MISC_INT),
            ("pdfinclusioncopyfonts", CountReg::PDF_MISC_INT),
            ("pdfomitcharset", CountReg::PDF_MISC_INT),
            ("pdfinfoomitdate", CountReg::PDF_MISC_INT),
            ("pdfsuppressptexinfo", CountReg::PDF_MISC_INT),
            ("pdfsuppresswarningpagegroup", CountReg::PDF_MISC_INT),
            ("pdfsuppresswarningdupdest", CountReg::PDF_MISC_INT),
            ("pdfsuppresswarningdupmap", CountReg::PDF_MISC_INT),
            ("pdftracingfonts", CountReg::PDF_MISC_INT),
            ("widowpenalties", CountReg::PDF_MISC_INT),
            ("clubpenalties", CountReg::PDF_MISC_INT),
            ("interlinepenalties", CountReg::PDF_MISC_INT),
            ("displaywidowpenalties", CountReg::PDF_MISC_INT),
        ];
        for &(name, reg) in count_params {
            let id = self.interner.intern(name);
            self.eqtb.set_cs(id, CsBinding::CountDef(reg as u16), true);
        }

        // Register all TeX82 internal dimension parameters
        let dimen_params: &[(&str, usize)] = &[
            ("hfuzz", DimenReg::HFUZZ),
            ("vfuzz", DimenReg::VFUZZ),
            ("overfullrule", DimenReg::OVERFULL_RULE),
            ("hsize", DimenReg::HSIZE),
            ("vsize", DimenReg::VSIZE),
            ("maxdepth", DimenReg::MAX_DEPTH),
            ("splitmaxdepth", DimenReg::SPLIT_MAX_DEPTH),
            ("boxmaxdepth", DimenReg::BOX_MAX_DEPTH),
            ("lineskiplimit", DimenReg::LINESKIP_LIMIT),
            ("delimitershortfall", DimenReg::DELIMITER_SHORTFALL),
            ("nulldelimiterspace", DimenReg::NULL_DELIMITER_SPACE),
            ("scriptspace", DimenReg::SCRIPT_SPACE),
            ("mathsurround", DimenReg::MATH_SURROUND),
            ("predisplaysize", DimenReg::PREDISPLAY_SIZE),
            ("displaywidth", DimenReg::DISPLAY_WIDTH),
            ("displayindent", DimenReg::DISPLAY_INDENT),
            ("parindent", DimenReg::PARINDENT),
            ("hangindent", DimenReg::HANG_INDENT),
            ("hoffset", DimenReg::HOFFSET),
            ("voffset", DimenReg::VOFFSET),
            ("emergencystretch", DimenReg::EMERGENCY_STRETCH),
            ("pdfpagewidth", DimenReg::PDF_PAGE_WIDTH),
            ("pdfpageheight", DimenReg::PDF_PAGE_HEIGHT),
            ("prevdepth", DimenReg::PREV_DEPTH),
            ("pagegoal", DimenReg::PAGE_GOAL),
            ("pagetotal", DimenReg::PAGE_TOTAL),
            ("pageshrink", DimenReg::PAGE_SHRINK),
            ("pagestretch", DimenReg::PAGE_STRETCH),
            ("pagedepth", DimenReg::PAGE_DEPTH),
            ("pagefilstretch", DimenReg::PAGE_FIL_STRETCH),
            ("pagefillstretch", DimenReg::PAGE_FILL_STRETCH),
            ("pagefilllstretch", DimenReg::PAGE_FILLL_STRETCH),
            ("lastkern", DimenReg::LAST_KERN),
            ("pdfhorigin", DimenReg::PDF_HORIGIN),
            ("pdfvorigin", DimenReg::PDF_VORIGIN),
            ("pdfpxdimen", DimenReg::PDF_PX_DIMEN),
            ("pdfdestmargin", DimenReg::PDF_MISC_DIMEN),
            ("pdflinkmargin", DimenReg::PDF_MISC_DIMEN),
            ("pdfthreadmargin", DimenReg::PDF_MISC_DIMEN),
            ("pdfignoreddimen", DimenReg::PDF_MISC_DIMEN),
        ];
        for &(name, reg) in dimen_params {
            let id = self.interner.intern(name);
            self.eqtb.set_cs(id, CsBinding::DimenDef(reg as u16), true);
        }

        // Register all TeX82 internal glue parameters
        let skip_params: &[(&str, usize)] = &[
            ("baselineskip", SkipReg::BASELINESKIP),
            ("lineskip", SkipReg::LINESKIP),
            ("parskip", SkipReg::PARSKIP),
            ("abovedisplayskip", SkipReg::ABOVE_DISPLAY_SKIP),
            ("abovedisplayshortskip", SkipReg::ABOVE_DISPLAY_SHORT_SKIP),
            ("belowdisplayskip", SkipReg::BELOW_DISPLAY_SKIP),
            ("belowdisplayshortskip", SkipReg::BELOW_DISPLAY_SHORT_SKIP),
            ("leftskip", SkipReg::LEFT_SKIP),
            ("rightskip", SkipReg::RIGHT_SKIP),
            ("topskip", SkipReg::TOPSKIP),
            ("splittopskip", SkipReg::SPLIT_TOPSKIP),
            ("tabskip", SkipReg::TAB_SKIP),
            ("spaceskip", SkipReg::SPACE_SKIP),
            ("xspaceskip", SkipReg::XSPACE_SKIP),
            ("parfillskip", SkipReg::PARFILL_SKIP),
            ("lastskip", SkipReg::LAST_SKIP),
        ];
        for &(name, reg) in skip_params {
            let id = self.interner.intern(name);
            self.eqtb.set_cs(id, CsBinding::SkipDef(reg as u16), true);
        }

        // Muskip & Toks internal parameters
        let muskip_params: &[(&str, usize)] = &[
            ("thinmuskip", MuskipReg::THIN_MUSKIP),
            ("medmuskip", MuskipReg::MED_MUSKIP),
            ("thickmuskip", MuskipReg::THICK_MUSKIP),
        ];
        for &(name, reg) in muskip_params {
            let id = self.interner.intern(name);
            self.eqtb.set_cs(id, CsBinding::MuskipDef(reg as u16), true);
        }

        let toks_params: &[(&str, usize)] = &[
            ("output", ToksReg::OUTPUT),
            ("everypar", ToksReg::EVERY_PAR),
            ("everymath", ToksReg::EVERY_MATH),
            ("everydisplay", ToksReg::EVERY_DISPLAY),
            ("everyhbox", ToksReg::EVERY_HBOX),
            ("everyvbox", ToksReg::EVERY_VBOX),
            ("everyjob", ToksReg::EVERY_JOB),
            ("everycr", ToksReg::EVERY_CR),
            ("errhelp", ToksReg::ERR_HELP),
            ("everyeof", ToksReg::EVERY_EOF),
            ("pdfpagesattr", ToksReg::PDF_PAGES_ATTR),
            ("pdfpageattr", ToksReg::PDF_PAGE_ATTR),
            ("pdfpageresources", ToksReg::PDF_PAGE_RESOURCES),
            ("pdfpkmode", ToksReg::PDF_PK_MODE),
        ];
        for &(name, reg) in toks_params {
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
        self.eqtb.set_catcode('\n', CatCode::EndOfLine, global);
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

    pub fn register_latex_layer(&mut self) {
        {
            // LaTeX high-level authoring & structural builtins (active when not dumping pure `plain.tex`)
            let latex_prims: &[(&str, PrimId)] = &[
                ("makeatletter", PrimId::MakeAtLetter),
                ("makeatother", PrimId::MakeAtOther),
                ("ExplSyntaxOn", PrimId::ExplSyntaxOn),
                ("ExplSyntaxOff", PrimId::ExplSyntaxOff),
                ("newcommand", PrimId::NewCommand),
                ("renewcommand", PrimId::RenewCommand),
                ("providecommand", PrimId::ProvideCommand),
                ("DeclareRobustCommand", PrimId::NewCommand),
                ("DeclareMathOperator", PrimId::DeclareMathOperator),
                ("newtheorem", PrimId::NewTheorem),
                ("theoremstyle", PrimId::TheoremStyle),
                ("bibliography", PrimId::Bibliography),
                ("bibliographystyle", PrimId::BibStyle),
                ("newblock", PrimId::NewBlock),
                ("'", PrimId::LatexAccent),
                ("`", PrimId::LatexAccent),
                ("\"", PrimId::LatexAccent),
                ("^", PrimId::LatexAccent),
                ("~", PrimId::LatexAccent),
                ("=", PrimId::LatexAccent),
                ("H", PrimId::LatexAccent),
                ("v", PrimId::LatexAccent),
                ("u", PrimId::LatexAccent),
                ("c", PrimId::LatexAccent),
                ("aa", PrimId::LatexSpecialGlyph),
                ("AA", PrimId::LatexSpecialGlyph),
                ("ae", PrimId::LatexSpecialGlyph),
                ("AE", PrimId::LatexSpecialGlyph),
                ("oe", PrimId::LatexSpecialGlyph),
                ("OE", PrimId::LatexSpecialGlyph),
                ("o", PrimId::LatexSpecialGlyph),
                ("O", PrimId::LatexSpecialGlyph),
                ("l", PrimId::LatexSpecialGlyph),
                ("L", PrimId::LatexSpecialGlyph),
                ("ss", PrimId::LatexSpecialGlyph),
                ("dag", PrimId::LatexSpecialGlyph),
                ("ddag", PrimId::LatexSpecialGlyph),
                ("S", PrimId::LatexSpecialGlyph),
                ("P", PrimId::LatexSpecialGlyph),
                ("vspace", PrimId::Vspace),
                ("hspace", PrimId::Hspace),
                ("smallskip", PrimId::SmallSkip),
                ("medskip", PrimId::MedSkip),
                ("bigskip", PrimId::BigSkip),
                ("quad", PrimId::Quad),
                ("qquad", PrimId::Qquad),
                ("and", PrimId::Qquad),
                (",", PrimId::ThinSpace),
                (";", PrimId::MedSpace),
                ("!", PrimId::NegThinSpace),
                ("\\", PrimId::LineBreak),
                ("newline", PrimId::LineBreak),
                ("newpage", PrimId::NewPage),
                ("clearpage", PrimId::NewPage),
                ("pagebreak", PrimId::NewPage),
                ("toprule", PrimId::Hrule),
                ("midrule", PrimId::Hrule),
                ("bottomrule", PrimId::Hrule),
                ("hline", PrimId::Hrule),
                ("footnote", PrimId::Footnote),
                ("section", PrimId::Section),
                ("subsection", PrimId::Subsection),
                ("subsubsection", PrimId::Subsubsection),
                ("paragraph", PrimId::ParagraphHeading),
                ("documentclass", PrimId::DocumentClass),
                ("usepackage", PrimId::UsePackage),
                ("title", PrimId::Title),
                ("author", PrimId::Author),
                ("date", PrimId::Date),
                ("maketitle", PrimId::MakeTitle),
                ("begin", PrimId::BeginEnv),
                ("end", PrimId::EndEnv),
                ("item", PrimId::Item),
                ("caption", PrimId::Caption),
                ("__ferritex_endcaption", PrimId::EndCaption),
                ("centering", PrimId::Centering),
                ("label", PrimId::Label),
                ("ref", PrimId::Ref),
                ("eqref", PrimId::EqRef),
                ("cite", PrimId::Cite),
                ("citep", PrimId::Cite),
                ("citealt", PrimId::Cite),
                ("citet", PrimId::CiteT),
                ("citeauthor", PrimId::CiteAuthor),
                ("citeyear", PrimId::CiteYear),
                ("bibitem", PrimId::BibItem),
                ("textbf", PrimId::TextBf),
                ("textit", PrimId::TextIt),
                ("emph", PrimId::Emph),
                ("texttt", PrimId::TextTt),
                ("textrm", PrimId::TextRm),
                ("textsc", PrimId::TextSc),
                ("bf", PrimId::SwitchBf),
                ("bfseries", PrimId::SwitchBf),
                ("it", PrimId::SwitchIt),
                ("itshape", PrimId::SwitchIt),
                ("sl", PrimId::SwitchIt),
                ("tt", PrimId::SwitchTt),
                ("ttfamily", PrimId::SwitchTt),
                ("rm", PrimId::SwitchRm),
                ("rmfamily", PrimId::SwitchRm),
                ("normalfont", PrimId::SwitchRm),
                ("tiny", PrimId::SizeTiny),
                ("scriptsize", PrimId::SizeScript),
                ("footnotesize", PrimId::SizeFootnote),
                ("small", PrimId::SizeSmall),
                ("normalsize", PrimId::SizeNormal),
                ("large", PrimId::SizeLarge1),
                ("Large", PrimId::SizeLarge2),
                ("LARGE", PrimId::SizeLarge3),
                ("huge", PrimId::SizeHuge1),
                ("Huge", PrimId::SizeHuge2),
                ("color", PrimId::Color),
                ("textcolor", PrimId::TextColor),
                ("definecolor", PrimId::DefineColor),
                ("providecolor", PrimId::DefineColor),
                ("colorlet", PrimId::ColorLet),
                ("colorbox", PrimId::ColorBox),
                ("fcolorbox", PrimId::FColorBox),
                ("pagecolor", PrimId::PageColor),
                ("graphicspath", PrimId::GraphicsPath),
                ("includegraphics", PrimId::IncludeGraphics),
                ("rotatebox", PrimId::RotateBox),
                ("scalebox", PrimId::ScaleBox),
                ("resizebox", PrimId::ResizeBox),
                ("hypersetup", PrimId::HyperSetup),
                ("href", PrimId::Href),
                ("url", PrimId::Url),
                ("nolinkurl", PrimId::Url),
                ("hyperref", PrimId::Hyperref),
                ("autoref", PrimId::AutoRef),
                ("cref", PrimId::Cref),
                ("Cref", PrimId::CrefCap),
                ("pageref", PrimId::PageRef),
                ("twocolumn", PrimId::TwoColumn),
                ("onecolumn", PrimId::OneColumn),
                ("columnbreak", PrimId::ColumnBreak),
                ("__ferritex_endspanhdr", PrimId::EndSpanningHeader),
                ("__ferritex_endlink", PrimId::EndLinkInternal),
                ("__ferritex_endtextls", PrimId::EndTextLsInternal),
                ("tikz", PrimId::TikzInline),
                ("microtypesetup", PrimId::MicrotypeSetup),
                ("textls", PrimId::TextLs),
                ("lsstyle", PrimId::LsStyle),
                ("SetProtrusion", PrimId::MicrotypeConfigNoop),
                ("SetExpansion", PrimId::MicrotypeConfigNoop),
                ("SetTracking", PrimId::MicrotypeConfigNoop),
                ("SetExtraKerning", PrimId::MicrotypeConfigNoop),
                ("DisableLigatures", PrimId::MicrotypeConfigNoop),
                ("verb", PrimId::Verb),
                ("lstinline", PrimId::LstInline),
                ("lstset", PrimId::LstSet),
                ("lstdefinestyle", PrimId::LstSet),
                ("lstdefinelanguage", PrimId::LstSet),
                ("sisetup", PrimId::LstSet),
                ("appendix", PrimId::Appendix),
                ("include", PrimId::Include),
                ("includeonly", PrimId::IncludeOnly),
                ("affiliation", PrimId::Affiliation),
                ("altaffiliation", PrimId::Affiliation),
                ("email", PrimId::Affiliation),
                ("homepage", PrimId::Affiliation),
                ("collaboration", PrimId::Affiliation),
                ("thanks", PrimId::Affiliation),
                ("institute", PrimId::Affiliation),
                ("keywords", PrimId::Affiliation),
                ("ccsdesc", PrimId::Affiliation),
                ("num", PrimId::SiNum),
                ("si", PrimId::SiUnit),
                ("unit", PrimId::SiUnit),
                ("SI", PrimId::SiQty),
                ("qty", PrimId::SiQty),
                ("SIrange", PrimId::SiQty),
                ("qtyrange", PrimId::SiQty),
                ("ang", PrimId::SiAng),
                ("Call", PrimId::AlgCall),
                ("bra", PrimId::PhysicsMathMacro),
                ("ket", PrimId::PhysicsMathMacro),
                ("braket", PrimId::PhysicsMathMacro),
                ("ip", PrimId::PhysicsMathMacro),
                ("innerproduct", PrimId::PhysicsMathMacro),
                ("ketbra", PrimId::PhysicsMathMacro),
                ("dyad", PrimId::PhysicsMathMacro),
                ("mel", PrimId::PhysicsMathMacro),
                ("matrixel", PrimId::PhysicsMathMacro),
                ("ev", PrimId::PhysicsMathMacro),
                ("abs", PrimId::PhysicsMathMacro),
                ("norm", PrimId::PhysicsMathMacro),
                ("dd", PrimId::PhysicsMathMacro),
                ("dv", PrimId::PhysicsMathMacro),
                ("pdv", PrimId::PhysicsMathMacro),
                ("setlength", PrimId::SetLength),
                ("addtolength", PrimId::AddToLength),
                ("setcounter", PrimId::SetCounter),
                ("addtocounter", PrimId::AddToCounter),
                ("stepcounter", PrimId::StepCounter),
                ("refstepcounter", PrimId::StepCounter),
                ("[", PrimId::OpenDisplayMath),
                ("]", PrimId::CloseDisplayMath),
                ("(", PrimId::OpenInlineMath),
                (")", PrimId::CloseInlineMath),
                ("%", PrimId::EscapedChar),
                ("$", PrimId::EscapedChar),
                ("&", PrimId::EscapedChar),
                ("#", PrimId::EscapedChar),
                ("_", PrimId::EscapedChar),
                ("{", PrimId::EscapedChar),
                ("}", PrimId::EscapedChar),
                ("TeX", PrimId::TexLogo),
                ("LaTeX", PrimId::LatexLogo),
                ("typeout", PrimId::TypeOut),
                ("today", PrimId::Today),
                ("flushbottom", PrimId::FlushBottom),
                ("raggedbottom", PrimId::RaggedBottom),
            ];
            for &(name, prim) in latex_prims {
                let id = self.interner.intern(name);
                self.eqtb.set_cs(id, CsBinding::Primitive(prim as u16), true);
            }

            let latex_dimens = [
                ("textwidth", DimenReg::FULL_TEXTWIDTH),
                ("linewidth", DimenReg::HSIZE),
                ("columnwidth", DimenReg::HSIZE),
                ("columnsep", DimenReg::COLUMN_SEP),
                ("columnseprule", DimenReg::COLUMN_SEP_RULE),
                ("textheight", DimenReg::VSIZE),
                ("paperwidth", DimenReg::PDF_PAGE_WIDTH),
                ("paperheight", DimenReg::PDF_PAGE_HEIGHT),
            ];
            for (name, reg) in latex_dimens {
                let id = self.interner.intern(name);
                self.eqtb.set_cs(id, CsBinding::DimenDef(reg as u16), true);
            }
        }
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
        self.outer_main_offset = start_offset;
        self.outer_main_line = start_line.max(1);
        self.input_stack.push(InputFrame::Source {
            file_id: FileId::MAIN,
            bytes,
            pos: start_offset as usize,
            line: start_line.max(1),
            state,
            is_scantokens: false,
        });
    }

    #[inline]
    pub fn top_level_main_cursor(&self) -> Option<(u32, u32, ScannerState)> {
        if self.input_stack.len() == 1 {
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
            self.push_tokens(vec![tok]);
        }
    }

    #[inline]
    fn open_group(&mut self) {
        self.eqtb.begin_group();
    }

    #[inline]
    fn close_group(&mut self) {
        let (_, after_toks) = self.eqtb.end_group_with_aftergroup();
        if !after_toks.is_empty() {
            self.push_tokens(after_toks);
        }
    }

    fn next_raw_token(&mut self) -> Option<Token> {
        loop {
            if self.input_stack.len() == 1 {
                if let InputFrame::Source {
                    file_id: FileId::MAIN,
                    pos,
                    line,
                    ..
                } = &self.input_stack[0]
                {
                    self.outer_main_offset = *pos as u32;
                    self.outer_main_line = *line;
                }
            }
            let top = self.input_stack.last_mut()?;
            if let Some(tok) = top.next_raw_token(&self.eqtb, self.interner, self.par_cs) {
                return Some(tok);
            }
            let popped = self.input_stack.pop();
            // e-TeX `\everyeof`: inject token list when an `\input` file or `\scantokens` frame reaches EOF
            if !self.input_stack.is_empty() && matches!(popped, Some(InputFrame::Source { .. })) {
                if let Some(eof_toks) = self.eqtb.toks(ToksReg::EVERY_EOF).cloned() {
                    if !eof_toks.is_empty() {
                        self.push_tokens((*eof_toks).clone());
                    }
                }
            }
        }
    }

    fn push_tokens(&mut self, tokens: Vec<Token>) {
        if !tokens.is_empty() {
            self.input_stack.push(InputFrame::Tokens { tokens, cursor: 0 });
        }
    }

    /// Resolve a definable token (`\cs` or active char `~`) into its `CsId`.
    fn token_to_definable_cs(&mut self, tok: Token) -> Option<CsId> {
        match tok.kind {
            TokenKind::ControlSeq(id) => Some(id),
            TokenKind::Char {
                ch,
                cat: CatCode::Active,
            } => Some(self.interner.intern_active(ch)),
            _ => None,
        }
    }

    /// Single-step expansion (`\expandafter` semantics: expands `tok` at most ONE step).
    fn expand_token_once(&mut self, tok: Token) -> Result<Vec<Token>, Token> {
        let cs_id = match tok.kind {
            TokenKind::ControlSeq(id) if id == self.noexpand_marker_cs => {
                // Unwrap `\noexpand`ed token without expanding it
                return match self.next_raw_token() {
                    Some(protected) => Err(protected),
                    None => Ok(Vec::new()),
                };
            }
            TokenKind::ControlSeq(id) => id,
            TokenKind::Char {
                ch,
                cat: CatCode::Active,
            } => {
                let aid = self.interner.intern_active(ch);
                if matches!(self.eqtb.cs(aid), CsBinding::Undefined) {
                    return Err(tok);
                }
                aid
            }
            _ => return Err(tok),
        };

        match self.eqtb.cs(cs_id) {
            CsBinding::Macro(mid) => {
                let mdef = self.macros.get(mid).clone();
                if mdef.protected && self.suppress_protected {
                    return Err(tok);
                }
                Ok(self.instantiate_macro(&mdef, tok.span))
            }
            CsBinding::LetChar(ch, cat) => Err(Token::new(TokenKind::Char { ch, cat }, tok.span)),
            CsBinding::Primitive(p) => match PrimId::from_u16(p) {
                Some(PrimId::Expandafter) => {
                    let Some(first) = self.next_raw_token() else {
                        return Ok(Vec::new());
                    };
                    let Some(second) = self.next_raw_token() else {
                        return Ok(vec![first]);
                    };
                    let mut out = vec![first];
                    let prev_sup = self.suppress_protected;
                    self.suppress_protected = false;
                    let res = self.expand_token_once(second);
                    self.suppress_protected = prev_sup;
                    match res {
                        Ok(repl) => out.extend(repl),
                        Err(unexp) => out.push(unexp),
                    }
                    Ok(out)
                }
                Some(PrimId::Noexpand) => {
                    let Some(target) = self.next_raw_token() else {
                        return Ok(Vec::new());
                    };
                    let is_expandable_kind = matches!(
                        target.kind,
                        TokenKind::ControlSeq(_)
                            | TokenKind::Char {
                                cat: CatCode::Active,
                                ..
                            }
                    );
                    if is_expandable_kind {
                        Ok(vec![
                            Token::new(TokenKind::ControlSeq(self.noexpand_marker_cs), tok.span),
                            target,
                        ])
                    } else {
                        Ok(vec![target])
                    }
                }
                Some(PrimId::Csname) => {
                    let prev_in = self.in_csname;
                    self.in_csname = true;
                    let name = self.read_until_endcsname();
                    self.in_csname = prev_in;
                    let built_id = self.interner.intern(&name);
                    if matches!(self.eqtb.cs(built_id), CsBinding::Undefined) {
                        // In TeX82, `\csname...\endcsname` on undefined CS temporarily equates it to `\relax`!
                        self.eqtb
                            .set_cs(built_id, CsBinding::Primitive(PrimId::Relax as u16), false);
                    }
                    Ok(vec![Token::new(TokenKind::ControlSeq(built_id), tok.span)])
                }
                Some(PrimId::StringPrim) => {
                    let Some(target) = self.read_raw_unwrapped_noexpand() else {
                        return Ok(Vec::new());
                    };
                    Ok(self.stringify_token(target, tok.span))
                }
                Some(PrimId::Meaning) => {
                    let Some(target) = self.read_raw_unwrapped_noexpand() else {
                        return Ok(Vec::new());
                    };
                    let s = self.format_meaning(target);
                    Ok(Self::str_to_other_tokens(&s, tok.span))
                }
                Some(PrimId::RomanNumeral) => {
                    let n = self.read_integer();
                    let s = to_roman_lower(n);
                    Ok(Self::str_to_other_tokens(&s, tok.span))
                }
                Some(PrimId::Jobname) => Ok(Self::str_to_other_tokens(&self.jobname.clone(), tok.span)),
                Some(PrimId::EtexRevision) => Ok(Self::str_to_other_tokens(".6", tok.span)),
                Some(PrimId::PdftexRevision) => Ok(Self::str_to_other_tokens("26", tok.span)),
                Some(PrimId::PdftexBanner) => Ok(Self::str_to_other_tokens(
                    "This is Ferritex, Version 3.141592653-2.6-1.40.26",
                    tok.span,
                )),
                Some(PrimId::PdfCreationDate) => {
                    let d = self.job_date.pdf_date();
                    Ok(Self::str_to_other_tokens(&d, tok.span))
                }
                Some(PrimId::Today) => {
                    let d = self.job_date.latex_today();
                    Ok(Self::str_to_other_tokens(&d, tok.span))
                }
                Some(PrimId::FontName) => {
                    let fk = self.read_font_ident();
                    let name = self.fonts.slot_tfm_name(fk.tfm_id).to_string();
                    let ds = self.fonts.tfm_for_key(fk).design_size();
                    let s = if fk.size_sp != ds && fk.size_sp.sp() > 0 {
                        format!("{name} at {}", fk.size_sp)
                    } else {
                        name
                    };
                    Ok(Self::str_to_other_tokens(&s, tok.span))
                }
                Some(PrimId::The) => Ok(self.eval_the_tokens(tok.span)),
                Some(PrimId::Number) => {
                    let n = self.read_integer();
                    Ok(Self::str_to_other_tokens(&n.to_string(), tok.span))
                }
                Some(PrimId::Expanded) => {
                    let raw = self.read_general_box_group();
                    Ok(self.expand_token_vec(raw))
                }
                Some(PrimId::Unexpanded) => {
                    let raw = self.read_general_box_group();
                    let mut out = Vec::with_capacity(raw.len() * 2);
                    for r in raw {
                        out.push(Token::new(
                            TokenKind::ControlSeq(self.noexpand_marker_cs),
                            tok.span,
                        ));
                        out.push(r);
                    }
                    Ok(out)
                }
                Some(PrimId::Detokenize) => {
                    let raw = self.read_general_box_group();
                    let txt = self.tokens_to_serialized_tex(&raw);
                    Ok(Self::str_to_other_tokens(&txt, tok.span))
                }
                Some(PrimId::ScanTokens) => {
                    let raw = self.read_general_box_group();
                    let txt = self.tokens_to_serialized_tex(&raw);
                    self.input_stack.push(InputFrame::from_scantokens(
                        Arc::from(txt.as_bytes()),
                        tok.span.line.max(1),
                    ));
                    Ok(Vec::new())
                }
                Some(PrimId::EndInput) => {
                    for frame in self.input_stack.iter_mut().rev() {
                        if let InputFrame::Source { bytes, pos, .. } = frame {
                            let mut eol = *pos;
                            while eol < bytes.len() && bytes[eol] != b'\n' && bytes[eol] != b'\r' {
                                eol += 1;
                            }
                            if eol < bytes.len() {
                                let nl = bytes[eol];
                                eol += 1;
                                if nl == b'\r' && eol < bytes.len() && bytes[eol] == b'\n' {
                                    eol += 1;
                                }
                            }
                            *bytes = Arc::from(&bytes[..eol]);
                            break;
                        }
                    }
                    Ok(Vec::new())
                }
                Some(PrimId::PdfStrcmp) => {
                    let a = self.read_expanded_general_string();
                    let b = self.read_expanded_general_string();
                    let s = match a.as_bytes().cmp(b.as_bytes()) {
                        core::cmp::Ordering::Less => "-1",
                        core::cmp::Ordering::Equal => "0",
                        core::cmp::Ordering::Greater => "1",
                    };
                    Ok(Self::str_to_other_tokens(s, tok.span))
                }
                Some(PrimId::PdfMdfiveSum) => {
                    let is_file = self.try_consume_keyword("file");
                    let arg = self.read_expanded_general_string();
                    let hex = if is_file {
                        match self.lookup_virtual_or_vfs_bytes(arg.trim()) {
                            Some(b) => crate::md5::md5_uppercase_hex(&b),
                            None => String::new(),
                        }
                    } else {
                        crate::md5::md5_uppercase_hex(arg.as_bytes())
                    };
                    Ok(Self::str_to_other_tokens(&hex, tok.span))
                }
                Some(PrimId::PdfFileSize) => {
                    let fname = self.read_expanded_general_string();
                    let s = self
                        .lookup_virtual_or_vfs_bytes(fname.trim())
                        .map(|b| b.len().to_string())
                        .unwrap_or_default();
                    Ok(Self::str_to_other_tokens(&s, tok.span))
                }
                Some(PrimId::PdfFileModDate) => {
                    let fname = self.read_expanded_general_string();
                    let s = if self.lookup_virtual_or_vfs_bytes(fname.trim()).is_some() {
                        "D:20261130120000Z"
                    } else {
                        ""
                    };
                    Ok(Self::str_to_other_tokens(s, tok.span))
                }
                Some(PrimId::PdfFileDump) => {
                    let mut offset = 0usize;
                    let mut length: Option<usize> = None;
                    loop {
                        if self.try_consume_keyword("offset") {
                            offset = self.read_integer().max(0) as usize;
                        } else if self.try_consume_keyword("length") {
                            length = Some(self.read_integer().max(0) as usize);
                        } else {
                            break;
                        }
                    }
                    let fname = self.read_expanded_general_string();
                    let hex = if let Some(b) = self.lookup_virtual_or_vfs_bytes(fname.trim()) {
                        let start = offset.min(b.len());
                        let end = length.map_or(b.len(), |l| (start + l).min(b.len()));
                        bytes_to_upper_hex(&b[start..end])
                    } else {
                        String::new()
                    };
                    Ok(Self::str_to_other_tokens(&hex, tok.span))
                }
                Some(PrimId::PdfEscapeString) => {
                    let s = self.read_expanded_general_string();
                    let mut out = String::with_capacity(s.len());
                    for ch in s.chars() {
                        match ch {
                            '\\' => out.push_str("\\\\"),
                            '(' => out.push_str("\\("),
                            ')' => out.push_str("\\)"),
                            _ => out.push(ch),
                        }
                    }
                    Ok(Self::str_to_other_tokens(&out, tok.span))
                }
                Some(PrimId::PdfEscapeName) => {
                    let s = self.read_expanded_general_string();
                    let mut out = String::with_capacity(s.len());
                    for b in s.bytes() {
                        if !(33..=126).contains(&b)
                            || matches!(
                                b,
                                b'#' | b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%'
                            )
                        {
                            out.push('#');
                            out.push_str(&bytes_to_upper_hex(&[b]));
                        } else {
                            out.push(b as char);
                        }
                    }
                    Ok(Self::str_to_other_tokens(&out, tok.span))
                }
                Some(PrimId::PdfEscapeHex) => {
                    let s = self.read_expanded_general_string();
                    Ok(Self::str_to_other_tokens(
                        &bytes_to_upper_hex(s.as_bytes()),
                        tok.span,
                    ))
                }
                Some(PrimId::PdfUnescapeHex) => {
                    let s = self.read_expanded_general_string();
                    let decoded = hex_to_string(&s);
                    Ok(Self::str_to_other_tokens(&decoded, tok.span))
                }
                Some(PrimId::TopMark | PrimId::FirstMark | PrimId::BotMark) => {
                    Ok(self.marks_store.get(&0).cloned().unwrap_or_default())
                }
                Some(PrimId::TopMarks | PrimId::FirstMarks | PrimId::BotMarks) => {
                    let cls = self.read_integer().max(0) as usize;
                    Ok(self.marks_store.get(&cls).cloned().unwrap_or_default())
                }
                Some(PrimId::PdfColorstackInit) => {
                    loop {
                        if !self.try_consume_keyword("page") && !self.try_consume_keyword("direct") {
                            break;
                        }
                    }
                    let init_str = self.read_expanded_general_string();
                    let init_c = parse_pdf_color_cmd(&init_str).unwrap_or(0x0000_00ff);
                    let id = self.color_stacks.len();
                    self.color_stacks.push(vec![init_c]);
                    Ok(Self::str_to_other_tokens(&id.to_string(), tok.span))
                }
                Some(PrimId::Ref | PrimId::EqRef)
                    if self.suppress_protected || !self.hyperref_cfg.enabled =>
                {
                    let is_eq = PrimId::from_u16(p) == Some(PrimId::EqRef);
                    let key = self.read_braced_or_word_text();
                    let resolved = self
                        .labels
                        .get(key.trim())
                        .cloned()
                        .unwrap_or_else(|| "??".into());
                    let formatted = if is_eq {
                        format!("({resolved})")
                    } else {
                        resolved
                    };
                    Ok(Self::str_to_tokens(&formatted, tok.span))
                }
                Some(PrimId::Unless) => {
                    let Some(next_tok) = self.next_raw_token() else {
                        return Ok(Vec::new());
                    };
                    if let TokenKind::ControlSeq(cid) = next_tok.kind {
                        if let CsBinding::Primitive(cp) = self.eqtb.cs(cid) {
                            if let Some(cond) = PrimId::from_u16(cp) {
                                if self.is_conditional_prim(cond) && cond != PrimId::IfCase {
                                    self.if_level += 1;
                                    let truth = !self.evaluate_conditional(cond);
                                    if !truth {
                                        self.skip_to_else_or_fi();
                                    }
                                    return Ok(Vec::new());
                                }
                            }
                        }
                    }
                    Ok(Vec::new())
                }
                Some(
                    cond @ (PrimId::If
                    | PrimId::IfCat
                    | PrimId::IfNum
                    | PrimId::IfDim
                    | PrimId::IfOdd
                    | PrimId::IfVmode
                    | PrimId::IfHmode
                    | PrimId::IfMmode
                    | PrimId::IfInner
                    | PrimId::IfVoid
                    | PrimId::IfHbox
                    | PrimId::IfVbox
                    | PrimId::IfX
                    | PrimId::IfEof
                    | PrimId::IfTrue
                    | PrimId::IfFalse
                    | PrimId::IfCase
                    | PrimId::IfDefined
                    | PrimId::IfCsname
                    | PrimId::IfFontChar
                    | PrimId::IfInCsname
                    | PrimId::IfPdfAbsNum
                    | PrimId::IfPdfAbsDim
                    | PrimId::IfPdfPrimitive),
                ) => {
                    self.if_level += 1;
                    if cond == PrimId::IfCase {
                        let case_val = self.read_integer();
                        self.advance_ifcase_to_branch(case_val);
                    } else {
                        let truth = self.evaluate_conditional(cond);
                        if !truth {
                            self.skip_to_else_or_fi();
                        }
                    }
                    Ok(Vec::new())
                }
                Some(PrimId::Or | PrimId::Else) => {
                    self.skip_to_fi_only();
                    Ok(Vec::new())
                }
                Some(PrimId::Fi) => {
                    self.if_level = (self.if_level - 1).max(0);
                    Ok(Vec::new())
                }
                Some(PrimId::Input) => {
                    let path = self.read_input_filename();
                    let name = path.trim().to_string();
                    if let Some(bytes) = self.lookup_virtual_or_vfs_bytes(&name) {
                        // TeX tries `<name>.tex` first when the name has no extension.
                        let has_ext = name.rsplit('/').next().map_or(false, |b| b.contains('.'));
                        let shown = if has_ext { name.clone() } else { format!("{name}.tex") };
                        let fid = self.register_input_file(&shown);
                        self.input_stack
                            .push(InputFrame::from_source(fid, bytes, 0, 1));
                    } else {
                        self.report(
                            Severity::Error,
                            tok.span,
                            format!("I can't find file `{name}'"),
                        );
                    }
                    Ok(Vec::new())
                }
                _ => Err(tok),
            },
            _ => Err(tok),
        }
    }

    /// Pull next fully expanded non-expandable token.
    fn next_expanded_token(&mut self) -> Option<Token> {
        let mut budget = 0usize;
        loop {
            let tok = self.next_raw_token()?;
            budget += 1;
            if budget > 32_768 {
                self.report(
                    Severity::Error,
                    tok.span,
                    "macro expansion depth limit exceeded",
                );
                return Some(tok);
            }
            match self.expand_token_once(tok) {
                Ok(repl) => {
                    self.push_tokens(repl);
                    continue;
                }
                Err(unexpandable) => {
                    // Resolve active char bound via `\let` to a primitive!
                    if let TokenKind::Char {
                        ch,
                        cat: CatCode::Active,
                    } = unexpandable.kind
                    {
                        let aid = self.interner.intern_active(ch);
                        if !matches!(self.eqtb.cs(aid), CsBinding::Undefined) {
                            return Some(Token::new(
                                TokenKind::ControlSeq(aid),
                                unexpandable.span,
                            ));
                        }
                    }
                    return Some(unexpandable);
                }
            }
        }
    }

    /// Packages whose commands the built-in LaTeX layer implements (fully or in part).
    fn is_emulated_package(name: &str) -> bool {
        matches!(
            name,
            "amsmath"
                | "amssymb"
                | "amsthm"
                | "amsfonts"
                | "booktabs"
                | "graphicx"
                | "graphics"
                | "xcolor"
                | "color"
                | "hyperref"
                | "cleveref"
                | "url"
                | "geometry"
                | "microtype"
                | "times"
                | "mathptmx"
                | "newtxtext"
                | "ptm"
                | "natbib"
                | "siunitx"
                | "algorithm"
                | "algorithmic"
                | "algpseudocode"
                | "listings"
                | "tikz"
                | "physics"
                | "braket"
                | "inputenc"
                | "fontenc"
                | "lmodern"
                | "verbatim"
                | "subcaption"
        ) || ["neurips", "icml", "cvpr", "acl", "emnlp"]
            .iter()
            .any(|p| name.starts_with(p))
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

    /// Record an error or warning and print it to the terminal and log like TeX does.
    pub fn report(&mut self, severity: Severity, span: SourceSpan, message: impl Into<String>) {
        let message = message.into();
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
        }
        self.diagnostics.push(VmDiagnostic {
            severity,
            message,
            file,
            span,
        });
    }

    /// Register a file opened for reading and return the id its tokens will carry.
    fn register_input_file(&mut self, name: &str) -> FileId {
        if let Some(pos) = self.input_files.iter().position(|f| f == name) {
            return FileId((pos + 1) as u16);
        }
        if self.input_files.len() + 1 >= FileId::BUILTIN.0 as usize {
            return FileId(FileId::BUILTIN.0 - 1);
        }
        self.input_files.push(name.to_string());
        FileId(self.input_files.len() as u16)
    }

    fn control_sequence_name(&self, tok: &Token) -> Option<String> {
        if let TokenKind::ControlSeq(id) = tok.kind {
            if let Some(active_ch) = self.interner.resolve_active_char(id) {
                return Some(active_ch.to_string());
            }
            return Some(format!("{}{}", self.escape_prefix_str(), self.interner.resolve(id)));
        }
        None
    }

    fn stringify_token(&self, tok: Token, span: SourceSpan) -> Vec<Token> {
        match tok.kind {
            TokenKind::ControlSeq(id) => {
                if let Some(active_ch) = self.interner.resolve_active_char(id) {
                    return Self::str_to_other_tokens(&active_ch.to_string(), span);
                }
                let mut s = String::new();
                let esc = self.eqtb.count(CountReg::ESCAPE_CHAR);
                if (0..=255).contains(&esc) {
                    s.push((esc as u8) as char);
                }
                s.push_str(self.interner.resolve(id));
                Self::str_to_other_tokens(&s, span)
            }
            TokenKind::Char { ch, .. } => Self::str_to_other_tokens(&ch.to_string(), span),
            TokenKind::ParamSlot(n) => Self::str_to_other_tokens(&format!("#{n}"), span),
        }
    }

    fn escape_prefix_str(&self) -> String {
        let esc = self.eqtb.count(CountReg::ESCAPE_CHAR);
        if (0..=255).contains(&esc) {
            ((esc as u8) as char).to_string()
        } else {
            String::new()
        }
    }

    /// Knuth TeX82 §296 `\meaning` formatter (`"macro:->..."`, `"long macro:#1->..."`, `"undefined"`, etc.).
    fn format_meaning(&mut self, tok: Token) -> String {
        let esc = self.escape_prefix_str();
        let cs_opt = match tok.kind {
            TokenKind::ControlSeq(id) if id == self.noexpand_marker_cs => {
                return format!("{esc}relax");
            }
            TokenKind::ControlSeq(id) => Some(id),
            TokenKind::Char {
                ch,
                cat: CatCode::Active,
            } => Some(self.interner.intern_active(ch)),
            TokenKind::Char { ch, cat } => return Self::format_char_meaning(ch, cat),
            TokenKind::ParamSlot(n) => return format!("macro parameter character #{n}"),
        };

        let id = cs_opt.unwrap();
        match self.eqtb.cs(id) {
            CsBinding::Undefined => String::from("undefined"),
            CsBinding::LetChar(ch, cat) => Self::format_char_meaning(ch, cat),
            CsBinding::Primitive(_) => {
                let name = self.interner.resolve(id);
                format!("{esc}{name}")
            }
            CsBinding::CharDef(v) => format!("{esc}char\"{v:X}"),
            CsBinding::MathCharDef(v) => format!("{esc}mathchar\"{v:X}"),
            CsBinding::CountDef(v) => format!("{esc}count{v}"),
            CsBinding::DimenDef(v) => format!("{esc}dimen{v}"),
            CsBinding::SkipDef(v) => format!("{esc}skip{v}"),
            CsBinding::MuskipDef(v) => format!("{esc}muskip{v}"),
            CsBinding::ToksDef(v) => format!("{esc}toks{v}"),
            CsBinding::FontDef(slot) => {
                format!("select font {}", self.fonts.slot_tfm_name(slot))
            }
            CsBinding::Macro(mid) => {
                let mdef = self.macros.get(mid).clone();
                let mut out = String::new();
                if mdef.protected {
                    out.push_str("protected ");
                }
                if mdef.long {
                    out.push_str("long ");
                }
                if mdef.outer {
                    out.push_str("outer ");
                }
                out.push_str("macro:");
                out.push_str(&self.tokens_to_serialized_tex(&mdef.prefix_tokens));
                for p_idx in 0..(mdef.param_count as usize) {
                    out.push('#');
                    out.push((b'1' + (p_idx as u8)) as char);
                    if let Some(delim) = mdef.param_delimiters.get(p_idx) {
                        out.push_str(&self.tokens_to_serialized_tex(delim));
                    }
                }
                out.push_str("->");
                out.push_str(&self.tokens_to_serialized_tex(&mdef.body));
                out
            }
        }
    }

    fn format_char_meaning(ch: char, cat: CatCode) -> String {
        match cat {
            CatCode::BeginGroup => format!("begin-group character {ch}"),
            CatCode::EndGroup => format!("end-group character {ch}"),
            CatCode::MathShift => format!("math shift character {ch}"),
            CatCode::AlignTab => format!("alignment tab character {ch}"),
            CatCode::Param => format!("macro parameter character {ch}"),
            CatCode::Superscript => format!("superscript character {ch}"),
            CatCode::Subscript => format!("subscript character {ch}"),
            CatCode::Space => String::from("blank space  "),
            CatCode::Letter => format!("the letter {ch}"),
            _ => format!("the character {ch}"),
        }
    }

    /// Serializes a token list using TeX's `\detokenize` / `\scantokens` / `\write` rules
    /// (preserving braces, doubling `#`, using `\escapechar`, and adding a trailing space after control words).
    fn tokens_to_serialized_tex(&self, tokens: &[Token]) -> String {
        let esc = self.escape_prefix_str();
        let mut out = String::with_capacity(tokens.len() * 2);
        let mut i = 0usize;
        while i < tokens.len() {
            let tok = tokens[i];
            i += 1;
            match tok.kind {
                TokenKind::ControlSeq(id) if id == self.noexpand_marker_cs => {
                    continue;
                }
                TokenKind::ControlSeq(id) => {
                    if let Some(ac) = self.interner.resolve_active_char(id) {
                        out.push(ac);
                    } else {
                        let name = self.interner.resolve(id);
                        out.push_str(&esc);
                        out.push_str(name);
                        let is_control_word = name.is_empty()
                            || name.chars().count() > 1
                            || name
                                .chars()
                                .next()
                                .map_or(false, |c| self.eqtb.catcode(c) == CatCode::Letter);
                        if is_control_word {
                            out.push(' ');
                        }
                    }
                }
                TokenKind::Char {
                    ch,
                    cat: CatCode::Param,
                } => {
                    out.push(ch);
                    out.push(ch);
                }
                TokenKind::Char { ch, .. } => out.push(ch),
                TokenKind::ParamSlot(n) => {
                    out.push('#');
                    out.push((b'0' + n) as char);
                }
            }
        }
        out
    }

    fn read_expanded_general_string(&mut self) -> String {
        let raw = self.read_general_box_group();
        let exp = self.expand_token_vec(raw);
        self.tokens_to_serialized_tex(&exp)
    }

    fn normalize_scratch_filename(path: &str) -> &str {
        let p = path.trim().trim_matches('"').trim();
        p.strip_prefix("./").unwrap_or(p)
    }

    fn lookup_virtual_or_vfs_bytes(&self, path: &str) -> Option<Arc<[u8]>> {
        let trimmed = path.trim();
        if trimmed.is_empty() || trimmed.starts_with("[]") || trimmed.starts_with(':') {
            return None;
        }
        let norm = Self::normalize_scratch_filename(trimmed);
        if let Some(lines) = self.scratch_files.get(norm) {
            let mut joined = lines.join("\n");
            if !joined.is_empty() {
                joined.push('\n');
            }
            return Some(Arc::from(joined.as_bytes()));
        }
        self.vfs.read_file(norm)
    }

    fn str_to_other_tokens(s: &str, span: SourceSpan) -> Vec<Token> {
        s.chars()
            .map(|ch| {
                let cat = if ch == ' ' {
                    CatCode::Space
                } else {
                    CatCode::Other
                };
                Token::new(TokenKind::Char { ch, cat }, span)
            })
            .collect()
    }

    fn str_to_tokens(s: &str, span: SourceSpan) -> Vec<Token> {
        s.chars()
            .map(|ch| {
                let cat = if ch == ' ' {
                    CatCode::Space
                } else if ch.is_ascii_alphabetic() {
                    CatCode::Letter
                } else {
                    CatCode::Other
                };
                Token::new(TokenKind::Char { ch, cat }, span)
            })
            .collect()
    }

    fn instantiate_macro(&mut self, mdef: &MacroDef, call_span: SourceSpan) -> Vec<Token> {
        // 1. Consume required `prefix_tokens` (e.g. `12` in `\def\if@12{}`)
        if !mdef.prefix_tokens.is_empty() {
            for expected in &mdef.prefix_tokens {
                if let Some(actual) = self.next_raw_token() {
                    let _ = (expected, actual);
                }
            }
        }

        // 2. Read macro arguments (`#1..#9`) supporting both undelimited and delimited templates
        let mut args: Vec<Vec<Token>> = Vec::with_capacity(mdef.param_count as usize);
        if mdef.param_count > 0 {
            let mut start_idx = 0usize;
            if let Some(default_opt) = &mdef.optional_default {
                if let Some(opt_tokens) = self.try_read_bracket_tokens() {
                    args.push(opt_tokens);
                } else {
                    args.push(default_opt.clone());
                }
                start_idx = 1;
            }
            for p_idx in start_idx..(mdef.param_count as usize) {
                let delim = mdef
                    .param_delimiters
                    .get(p_idx)
                    .map(|v| v.as_slice())
                    .unwrap_or(&[]);
                if delim.is_empty() {
                    args.push(self.read_macro_arg());
                } else {
                    args.push(self.read_delimited_macro_arg(delim));
                }
            }
        }

        // 3. Substitute `#1..#9` into body
        let mut out = Vec::with_capacity(mdef.body.len() + 8);
        for tok in &mdef.body {
            match tok.kind {
                TokenKind::ParamSlot(slot) if slot >= 1 && (slot as usize) <= args.len() => {
                    for arg_tok in &args[(slot - 1) as usize] {
                        out.push(Token::new(arg_tok.kind, call_span));
                    }
                }
                other => out.push(Token::new(other, call_span)),
            }
        }
        out
    }

    fn read_delimited_macro_arg(&mut self, delim: &[Token]) -> Vec<Token> {
        let mut buf: Vec<Token> = Vec::new();
        let mut brace_depth = 0i32;
        while let Some(tok) = self.next_raw_token() {
            if matches!(
                tok.kind,
                TokenKind::Char {
                    cat: CatCode::BeginGroup,
                    ..
                }
            ) {
                // Check Knuth's `#1#{` rule: delimiter ending with explicit `{` at `brace_depth == 0`!
                if brace_depth == 0
                    && !delim.is_empty()
                    && matches!(
                        delim.last().unwrap().kind,
                        TokenKind::Char {
                            cat: CatCode::BeginGroup,
                            ..
                        }
                    )
                {
                    let prefix_delim = &delim[..delim.len() - 1];
                    if buf.len() >= prefix_delim.len()
                        && tokens_match_template(&buf[buf.len() - prefix_delim.len()..], prefix_delim)
                    {
                        buf.truncate(buf.len() - prefix_delim.len());
                        if buf.len() >= 2
                            && matches!(
                                buf[0].kind,
                                TokenKind::Char {
                                    cat: CatCode::BeginGroup,
                                    ..
                                }
                            )
                            && matches!(
                                buf[buf.len() - 1].kind,
                                TokenKind::Char {
                                    cat: CatCode::EndGroup,
                                    ..
                                }
                            )
                            && balanced_without_outer(&buf[1..buf.len() - 1])
                        {
                            return buf[1..buf.len() - 1].to_vec();
                        }
                        return buf;
                    }
                }
                brace_depth += 1;
                buf.push(tok);
                continue;
            }
            if matches!(
                tok.kind,
                TokenKind::Char {
                    cat: CatCode::EndGroup,
                    ..
                }
            ) {
                brace_depth = (brace_depth - 1).max(0);
                buf.push(tok);
                continue;
            }
            buf.push(tok);
            if brace_depth == 0 && buf.len() >= delim.len() {
                let tail = &buf[buf.len() - delim.len()..];
                if tokens_match_template(tail, delim) {
                    buf.truncate(buf.len() - delim.len());
                    // Strip single outer `{...}` wrapper if entire delimited arg was `{...}`
                    if buf.len() >= 2
                        && matches!(
                            buf[0].kind,
                            TokenKind::Char {
                                cat: CatCode::BeginGroup,
                                ..
                            }
                        )
                        && matches!(
                            buf[buf.len() - 1].kind,
                            TokenKind::Char {
                                cat: CatCode::EndGroup,
                                ..
                            }
                        )
                        && balanced_without_outer(&buf[1..buf.len() - 1])
                    {
                        return buf[1..buf.len() - 1].to_vec();
                    }
                    return buf;
                }
            }
        }
        buf
    }

    #[inline]
    fn is_begin_group_token(&self, tok: &Token) -> bool {
        match tok.kind {
            TokenKind::Char {
                cat: CatCode::BeginGroup,
                ..
            } => true,
            TokenKind::ControlSeq(id) => matches!(
                self.eqtb.cs(id),
                CsBinding::LetChar(_, CatCode::BeginGroup)
            ),
            _ => false,
        }
    }

    #[inline]
    fn is_end_group_token(&self, tok: &Token) -> bool {
        match tok.kind {
            TokenKind::Char {
                cat: CatCode::EndGroup,
                ..
            } => true,
            TokenKind::ControlSeq(id) => matches!(
                self.eqtb.cs(id),
                CsBinding::LetChar(_, CatCode::EndGroup)
            ),
            _ => false,
        }
    }

    fn read_macro_arg(&mut self) -> Vec<Token> {
        while let Some(tok) = self.next_raw_token() {
            match tok.kind {
                TokenKind::Char {
                    cat: CatCode::Space,
                    ..
                } => continue,
                TokenKind::Char {
                    cat: CatCode::BeginGroup,
                    ..
                } => {
                    return self.read_balanced_group_already_opened();
                }
                _ => return vec![tok],
            }
        }
        Vec::new()
    }

    /// Reads `{ ... }` or `\bgroup ... \egroup` (where `\bgroup` was `\let` to `{`).
    fn read_general_box_group(&mut self) -> Vec<Token> {
        while let Some(tok) = self.next_expanded_token() {
            match tok.kind {
                TokenKind::Char {
                    cat: CatCode::Space,
                    ..
                } => continue,
                _ if self.is_begin_group_token(&tok) => {
                    return self.read_balanced_group_already_opened_general();
                }
                _ => return vec![tok],
            }
        }
        Vec::new()
    }

    fn read_balanced_group_already_opened(&mut self) -> Vec<Token> {
        let mut out = Vec::new();
        let mut depth = 1i32;
        while let Some(tok) = self.next_raw_token() {
            match tok.kind {
                TokenKind::Char {
                    cat: CatCode::BeginGroup,
                    ..
                } => {
                    depth += 1;
                    out.push(tok);
                }
                TokenKind::Char {
                    cat: CatCode::EndGroup,
                    ..
                } => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                    out.push(tok);
                }
                _ => out.push(tok),
            }
        }
        out
    }

    fn read_balanced_group_already_opened_general(&mut self) -> Vec<Token> {
        let mut out = Vec::new();
        let mut depth = 1i32;
        while let Some(tok) = self.next_raw_token() {
            if self.is_begin_group_token(&tok) {
                depth += 1;
                out.push(tok);
            } else if self.is_end_group_token(&tok) {
                depth -= 1;
                if depth == 0 {
                    break;
                }
                out.push(tok);
            } else {
                out.push(tok);
            }
        }
        out
    }

    fn try_read_bracket_tokens(&mut self) -> Option<Vec<Token>> {
        let mut skipped = Vec::new();
        while let Some(tok) = self.next_raw_token() {
            match tok.kind {
                TokenKind::Char {
                    cat: CatCode::Space,
                    ..
                } => skipped.push(tok),
                TokenKind::Char { ch: '[', .. } => {
                    let mut out = Vec::new();
                    let mut brace_depth = 0i32;
                    let mut bracket_depth = 0i32;
                    let mut in_inline_math = false;
                    while let Some(inner) = self.next_raw_token() {
                        match inner.kind {
                            TokenKind::Char {
                                cat: CatCode::MathShift,
                                ..
                            } => {
                                in_inline_math = !in_inline_math;
                                out.push(inner);
                            }
                            TokenKind::Char {
                                cat: CatCode::BeginGroup,
                                ..
                            } => {
                                brace_depth += 1;
                                out.push(inner);
                            }
                            TokenKind::Char {
                                cat: CatCode::EndGroup,
                                ..
                            } => {
                                brace_depth = (brace_depth - 1).max(0);
                                out.push(inner);
                            }
                            TokenKind::Char { ch: '[', .. } if !in_inline_math && brace_depth == 0 => {
                                bracket_depth += 1;
                                out.push(inner);
                            }
                            TokenKind::Char { ch: ']', .. } if brace_depth == 0 => {
                                if !in_inline_math && bracket_depth > 0 {
                                    bracket_depth -= 1;
                                    out.push(inner);
                                } else {
                                    break;
                                }
                            }
                            _ => out.push(inner),
                        }
                    }
                    return Some(out);
                }
                _ => {
                    skipped.push(tok);
                    self.push_tokens(skipped);
                    return None;
                }
            }
        }
        None
    }

    fn expand_token_vec(&mut self, raw_tokens: Vec<Token>) -> Vec<Token> {
        let prev_sup = self.suppress_protected;
        self.suppress_protected = true;
        let saved_stack_len = self.input_stack.len();
        self.push_tokens(raw_tokens);
        let mut expanded = Vec::new();
        let mut safety = 0usize;
        while self.input_stack.len() > saved_stack_len && safety < 4_096 {
            safety += 1;
            let Some(top) = self.input_stack.last_mut() else {
                break;
            };
            let Some(tok) = top.next_raw_token(&self.eqtb, self.interner, self.par_cs) else {
                self.input_stack.pop();
                continue;
            };
            match self.expand_token_once(tok) {
                Ok(repl) => self.push_tokens(repl),
                Err(unexp) => expanded.push(unexp),
            }
        }
        while self.input_stack.len() > saved_stack_len {
            self.input_stack.pop();
        }
        self.suppress_protected = prev_sup;
        expanded
    }

    fn read_braced_expanded_tokens(&mut self) -> Vec<Token> {
        while let Some(tok) = self.next_expanded_token() {
            match tok.kind {
                TokenKind::Char {
                    cat: CatCode::Space,
                    ..
                } => continue,
                _ if self.is_begin_group_token(&tok) => {
                    let raw = self.read_balanced_group_already_opened_general();
                    return self.expand_token_vec(raw);
                }
                _ => return vec![tok],
            }
        }
        Vec::new()
    }

    fn tokens_to_plain_text(&self, tokens: &[Token]) -> String {
        let mut s = String::new();
        let mut i = 0usize;
        while i < tokens.len() {
            let tok = tokens[i];
            i += 1;
            match tok.kind {
                TokenKind::Char { ch, cat } => {
                    if !matches!(cat, CatCode::BeginGroup | CatCode::EndGroup) {
                        s.push(ch);
                    }
                }
                TokenKind::ControlSeq(id) => {
                    let name = self.interner.resolve(id);
                    match name {
                        "TeX" => s.push_str("TeX"),
                        "LaTeX" => s.push_str("LaTeX"),
                        "\\" => s.push('\n'),
                        "and" => s.push_str("   "),
                        " " | "," | ";" | "quad" | "qquad" | "enspace" => s.push(' '),
                        "%" | "$" | "&" | "#" | "_" | "{" | "}" => s.push_str(name),
                        "aa" => s.push('\u{00e5}'),
                        "AA" => s.push('\u{00c5}'),
                        "ae" => s.push_str("\u{00e6}"),
                        "AE" => s.push_str("\u{00c6}"),
                        "oe" => s.push_str("\u{0153}"),
                        "OE" => s.push_str("\u{0152}"),
                        "o" => s.push('\u{00f8}'),
                        "O" => s.push('\u{00d8}'),
                        "l" => s.push('\u{0142}'),
                        "L" => s.push('\u{0141}'),
                        "ss" => s.push('\u{00df}'),
                        "'" | "`" | "\"" | "^" | "~" | "=" | "H" | "v" | "u" | "c" => {
                            let mut base_ch = ' ';
                            while i < tokens.len() {
                                match tokens[i].kind {
                                    TokenKind::Char {
                                        cat: CatCode::BeginGroup | CatCode::Space,
                                        ..
                                    } => {
                                        i += 1;
                                    }
                                    TokenKind::Char {
                                        cat: CatCode::EndGroup,
                                        ..
                                    } => {
                                        i += 1;
                                        break;
                                    }
                                    TokenKind::Char { ch, .. } => {
                                        base_ch = ch;
                                        i += 1;
                                        if i < tokens.len()
                                            && matches!(
                                                tokens[i].kind,
                                                TokenKind::Char {
                                                    cat: CatCode::EndGroup,
                                                    ..
                                                }
                                            )
                                        {
                                            i += 1;
                                        }
                                        break;
                                    }
                                    _ => break,
                                }
                            }
                            s.push(apply_latex_accent(name, base_ch));
                        }
                        _ => match self.eqtb.cs(id) {
                            CsBinding::CharDef(c) if c < 128 => s.push((c as u8) as char),
                            _ => {}
                        },
                    }
                }
                TokenKind::ParamSlot(_) => {}
            }
        }
        s
    }

    fn read_braced_or_word_text(&mut self) -> String {
        let toks = self.read_braced_expanded_tokens();
        self.tokens_to_plain_text(&toks)
    }

    fn read_input_filename(&mut self) -> String {
        // Supports both `\input{foo}` (LaTeX) and `\input hyphen ` (Plain TeX space-delimited!)
        while let Some(tok) = self.next_expanded_token() {
            match tok.kind {
                TokenKind::Char {
                    cat: CatCode::Space,
                    ..
                } => continue,
                TokenKind::Char {
                    cat: CatCode::BeginGroup,
                    ..
                } => {
                    let raw = self.read_balanced_group_already_opened();
                    let exp = self.expand_token_vec(raw);
                    return self.tokens_to_plain_text(&exp);
                }
                TokenKind::Char { ch, .. } => {
                    let mut name = String::new();
                    name.push(ch);
                    while let Some(t2) = self.next_expanded_token() {
                        match t2.kind {
                            TokenKind::Char {
                                cat: CatCode::Space,
                                ..
                            } => break,
                            TokenKind::ControlSeq(id) if id == self.par_cs => {
                                self.push_tokens(vec![t2]);
                                break;
                            }
                            TokenKind::ControlSeq(_) => {
                                self.push_tokens(vec![t2]);
                                break;
                            }
                            TokenKind::Char { ch: c2, .. } => name.push(c2),
                            _ => break,
                        }
                    }
                    return name;
                }
                _ => return String::new(),
            }
        }
        String::new()
    }

    fn read_until_endcsname(&mut self) -> String {
        let mut out = String::new();
        while let Some(tok) = self.next_expanded_token() {
            match tok.kind {
                TokenKind::ControlSeq(id) if id == self.endcsname_cs => break,
                TokenKind::Char { ch, .. } => out.push(ch),
                _ => {}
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
                            self.push_tokens(vec![t2]);
                            break;
                        }
                    }
                    return;
                }
                _ => {
                    self.push_tokens(vec![tok]);
                    return;
                }
            }
        }
    }

    fn eval_the_tokens(&mut self, span: SourceSpan) -> Vec<Token> {
        let Some(tok) = self.next_expanded_token() else {
            return Vec::new();
        };
        if let TokenKind::ControlSeq(id) = tok.kind {
            match self.eqtb.cs(id) {
                CsBinding::CountDef(idx) => {
                    return Self::str_to_other_tokens(
                        &self.eqtb.count(idx as usize).to_string(),
                        span,
                    );
                }
                CsBinding::CharDef(v) | CsBinding::MathCharDef(v) => {
                    return Self::str_to_other_tokens(&v.to_string(), span);
                }
                CsBinding::DimenDef(idx) => {
                    return Self::str_to_other_tokens(
                        &format!("{}", self.eqtb.dimen(idx as usize)),
                        span,
                    );
                }
                CsBinding::SkipDef(idx) => {
                    return Self::str_to_other_tokens(
                        &format!("{}", self.eqtb.skip(idx as usize).width),
                        span,
                    );
                }
                CsBinding::ToksDef(idx) => {
                    return self
                        .eqtb
                        .toks(idx as usize)
                        .map(|a| (**a).clone())
                        .unwrap_or_default();
                }
                CsBinding::FontDef(_) => return vec![tok],
                CsBinding::Primitive(p) => match PrimId::from_u16(p) {
                    Some(PrimId::Count) => {
                        let reg = self.read_integer().clamp(0, (CountReg::TOTAL_SLOTS - 1) as i32)
                            as usize;
                        return Self::str_to_other_tokens(&self.eqtb.count(reg).to_string(), span);
                    }
                    Some(PrimId::Dimen) => {
                        let reg = self.read_integer().clamp(0, (DimenReg::TOTAL_SLOTS - 1) as i32)
                            as usize;
                        return Self::str_to_other_tokens(
                            &format!("{}", self.eqtb.dimen(reg)),
                            span,
                        );
                    }
                    Some(PrimId::Toks) => {
                        let reg = self
                            .read_integer()
                            .clamp(0, (ToksReg::TOTAL_SLOTS - 1) as i32)
                            as usize;
                        return self
                            .eqtb
                            .toks(reg)
                            .map(|a| (**a).clone())
                            .unwrap_or_default();
                    }
                    Some(PrimId::Font) => {
                        let slot = self.eqtb.font().tfm_id;
                        let cs_name = format!("__fontslot_{slot}");
                        let fid = self.interner.intern(&cs_name);
                        self.eqtb.set_cs(fid, CsBinding::FontDef(slot), true);
                        return vec![Token::new(TokenKind::ControlSeq(fid), span)];
                    }
                    Some(PrimId::FontDimen) => {
                        let param_idx = self.read_integer().max(1) as usize;
                        let fkey = self.read_font_ident();
                        let val = self
                            .fonts
                            .tfm_for_key(fkey)
                            .font_dimen(param_idx, fkey.size_sp);
                        return Self::str_to_other_tokens(&format!("{val}"), span);
                    }
                    Some(PrimId::TextFont | PrimId::ScriptFont | PrimId::ScriptScriptFont) => {
                        let tier = match PrimId::from_u16(p) {
                            Some(PrimId::ScriptFont) => 1,
                            Some(PrimId::ScriptScriptFont) => 2,
                            _ => 0,
                        };
                        let fam = self.read_integer().clamp(0, 15) as usize;
                        let slot = self.eqtb.math_fam_font(tier, fam);
                        let cs_name = format!("__fontslot_{slot}");
                        let fid = self.interner.intern(&cs_name);
                        self.eqtb.set_cs(fid, CsBinding::FontDef(slot), true);
                        return vec![Token::new(TokenKind::ControlSeq(fid), span)];
                    }
                    Some(
                        code_prim @ (PrimId::Catcode
                        | PrimId::Mathcode
                        | PrimId::Delcode
                        | PrimId::Sfcode
                        | PrimId::Lccode
                        | PrimId::Uccode),
                    ) => {
                        let ch_idx = self.read_integer().clamp(0, 255) as usize;
                        let v = self.read_code_table_val(code_prim, ch_idx);
                        return Self::str_to_other_tokens(&v.to_string(), span);
                    }
                    Some(mt_prim @ (PrimId::LpCode | PrimId::RpCode | PrimId::EfCode)) => {
                        let _fk = self.read_font_ident();
                        let ch_idx = self.read_integer().clamp(0, 255) as usize;
                        let tbl = match mt_prim {
                            PrimId::LpCode => MicrotypeTable::LpCode,
                            PrimId::RpCode => MicrotypeTable::RpCode,
                            _ => MicrotypeTable::EfCode,
                        };
                        let v = self.eqtb.microtype_code(tbl, ch_idx);
                        return Self::str_to_other_tokens(&v.to_string(), span);
                    }
                    _ => {}
                },
                _ => {}
            }
        }
        self.push_tokens(vec![tok]);
        let v = self.read_integer();
        Self::str_to_other_tokens(&v.to_string(), span)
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

    /// Reads a TeX `<number>` supporting decimal, octal `'177`, hex `"2201`,
    /// character constants `` `\^^K ``, `\chardef`/`\mathchardef`/`\countdef`, and `\numexpr`!
    pub fn read_integer(&mut self) -> i32 {
        let mut sign = 1i32;
        let mut radix = 10u32;
        let mut digits = String::new();
        let mut started = false;

        while let Some(tok) = self.next_expanded_token() {
            match tok.kind {
                TokenKind::Char {
                    cat: CatCode::Space,
                    ..
                } if !started => continue,
                TokenKind::Char { ch: '+', .. } if !started => continue,
                TokenKind::Char { ch: '-', .. } if !started => {
                    sign = -sign;
                }
                TokenKind::Char { ch: '\'', .. } if !started => {
                    radix = 8;
                    started = true;
                }
                TokenKind::Char { ch: '"', .. } if !started => {
                    radix = 16;
                    started = true;
                }
                TokenKind::Char { ch: '`', .. } if !started => {
                    if let Some(next_tok) = self.next_raw_token() {
                        let code = match next_tok.kind {
                            TokenKind::Char { ch, .. } => ch as i32,
                            TokenKind::ControlSeq(id) => {
                                if let Some(ac) = self.interner.resolve_active_char(id) {
                                    ac as i32
                                } else {
                                    let name = self.interner.resolve(id);
                                    name.chars().next().map(|c| c as i32).unwrap_or(0)
                                }
                            }
                            _ => 0,
                        };
                        // Consume optional trailing space after character constant (`TeX` rule!)
                        if let Some(sp_tok) = self.next_raw_token() {
                            if !matches!(
                                sp_tok.kind,
                                TokenKind::Char {
                                    cat: CatCode::Space,
                                    ..
                                }
                            ) {
                                self.push_tokens(vec![sp_tok]);
                            }
                        }
                        return code.saturating_mul(sign);
                    }
                    return 0;
                }
                TokenKind::Char { ch, .. } if is_valid_radix_digit(ch, radix) => {
                    started = true;
                    digits.push(ch);
                }
                TokenKind::ControlSeq(id) if !started => {
                    match self.eqtb.cs(id) {
                        CsBinding::CountDef(idx) => {
                            return self.eqtb.count(idx as usize).saturating_mul(sign);
                        }
                        CsBinding::CharDef(v) | CsBinding::MathCharDef(v) => {
                            return (v as i32).saturating_mul(sign);
                        }
                        CsBinding::DimenDef(idx) => {
                            return self.eqtb.dimen(idx as usize).sp().saturating_mul(sign);
                        }
                        CsBinding::SkipDef(idx) => {
                            return self.eqtb.skip(idx as usize).width.sp().saturating_mul(sign);
                        }
                        CsBinding::Primitive(p) => match PrimId::from_u16(p) {
                            Some(PrimId::Count) => {
                                let idx = self
                                    .read_integer()
                                    .clamp(0, (CountReg::TOTAL_SLOTS - 1) as i32)
                                    as usize;
                                return self.eqtb.count(idx).saturating_mul(sign);
                            }
                            Some(PrimId::NumExpr) => {
                                let val = self.eval_numexpr();
                                return val.saturating_mul(sign);
                            }
                            Some(PrimId::InputLineNo) => {
                                let ln = self
                                    .input_stack
                                    .iter()
                                    .rev()
                                    .find_map(|f| match f {
                                        InputFrame::Source { line, .. } => Some(*line as i32),
                                        _ => None,
                                    })
                                    .unwrap_or(1);
                                return ln.saturating_mul(sign);
                            }
                            Some(PrimId::CurrentGroupLevel) => {
                                return (self.eqtb.group_level() as i32).saturating_mul(sign);
                            }
                            Some(PrimId::CurrentGroupType) => {
                                let gt = if self.eqtb.group_level() == 0 { 0 } else { 1 };
                                return gt * sign;
                            }
                            Some(PrimId::CurrentIfLevel) => {
                                return self.if_level.saturating_mul(sign);
                            }
                            Some(PrimId::CurrentIfType | PrimId::CurrentIfBranch | PrimId::PdfElapsedTime) => {
                                return 0;
                            }
                            Some(PrimId::HyphenChar) => {
                                let _fk = self.read_font_ident();
                                return (b'-' as i32).saturating_mul(sign);
                            }
                            Some(PrimId::SkewChar) => {
                                let fk = self.read_font_ident();
                                return self.fonts.skewchar(fk.tfm_id).saturating_mul(sign);
                            }
                            Some(PrimId::GlueStretchOrder | PrimId::GlueShrinkOrder) => {
                                let g = self.read_stream_glue();
                                let ord = if PrimId::from_u16(p) == Some(PrimId::GlueStretchOrder) {
                                    g.stretch_order as i32
                                } else {
                                    g.shrink_order as i32
                                };
                                return ord.saturating_mul(sign);
                            }
                            Some(
                                code_p @ (PrimId::Catcode
                                | PrimId::Mathcode
                                | PrimId::Delcode
                                | PrimId::Sfcode
                                | PrimId::Lccode
                                | PrimId::Uccode),
                            ) => {
                                let ch_idx = self.read_integer().clamp(0, 255) as usize;
                                return self.read_code_table_val(code_p, ch_idx).saturating_mul(sign);
                            }
                            Some(mt_p @ (PrimId::LpCode | PrimId::RpCode | PrimId::EfCode)) => {
                                let _fk = self.read_font_ident();
                                let ch_idx = self.read_integer().clamp(0, 255) as usize;
                                let tbl = match mt_p {
                                    PrimId::LpCode => MicrotypeTable::LpCode,
                                    PrimId::RpCode => MicrotypeTable::RpCode,
                                    _ => MicrotypeTable::EfCode,
                                };
                                return self.eqtb.microtype_code(tbl, ch_idx).saturating_mul(sign);
                            }
                            _ => {}
                        },
                        _ => {}
                    }
                    self.push_tokens(vec![tok]);
                    break;
                }
                _ => {
                    if !matches!(
                        tok.kind,
                        TokenKind::Char {
                            cat: CatCode::Space,
                            ..
                        }
                    ) {
                        self.push_tokens(vec![tok]);
                    }
                    break;
                }
            }
        }

        i64::from_str_radix(&digits, radix)
            .unwrap_or(0)
            .saturating_mul(sign as i64)
            .clamp(i32::MIN as i64, i32::MAX as i64) as i32
    }

    /// Evaluates e-TeX `\numexpr <expr> [\relax]`.
    fn eval_numexpr(&mut self) -> i32 {
        let val = self.parse_numexpr_add_sub();
        if let Some(tok) = self.next_expanded_token() {
            if let TokenKind::ControlSeq(id) = tok.kind {
                if matches!(
                    self.eqtb.cs(id),
                    CsBinding::Primitive(p) if PrimId::from_u16(p) == Some(PrimId::Relax)
                ) {
                    return val;
                }
            }
            self.push_tokens(vec![tok]);
        }
        val
    }

    fn parse_numexpr_add_sub(&mut self) -> i32 {
        let mut acc = self.parse_numexpr_mul_div();
        while let Some(tok) = self.next_expanded_token() {
            match tok.kind {
                TokenKind::Char {
                    cat: CatCode::Space,
                    ..
                } => continue,
                TokenKind::Char { ch: '+', .. } => {
                    acc = acc.saturating_add(self.parse_numexpr_mul_div());
                }
                TokenKind::Char { ch: '-', .. } => {
                    acc = acc.saturating_sub(self.parse_numexpr_mul_div());
                }
                _ => {
                    self.push_tokens(vec![tok]);
                    break;
                }
            }
        }
        acc
    }

    fn parse_numexpr_mul_div(&mut self) -> i32 {
        let mut acc = self.parse_numexpr_atom();
        while let Some(tok) = self.next_expanded_token() {
            match tok.kind {
                TokenKind::Char {
                    cat: CatCode::Space,
                    ..
                } => continue,
                TokenKind::Char { ch: '*', .. } => {
                    acc = acc.saturating_mul(self.parse_numexpr_atom());
                }
                TokenKind::Char { ch: '/', .. } => {
                    let rhs = self.parse_numexpr_atom();
                    if rhs != 0 {
                        acc /= rhs;
                    }
                }
                _ => {
                    self.push_tokens(vec![tok]);
                    break;
                }
            }
        }
        acc
    }

    fn parse_numexpr_atom(&mut self) -> i32 {
        while let Some(tok) = self.next_expanded_token() {
            match tok.kind {
                TokenKind::Char {
                    cat: CatCode::Space,
                    ..
                } => continue,
                TokenKind::Char { ch: '(', .. } => {
                    let inner = self.parse_numexpr_add_sub();
                    if let Some(close) = self.next_expanded_token() {
                        if !matches!(close.kind, TokenKind::Char { ch: ')', .. }) {
                            self.push_tokens(vec![close]);
                        }
                    }
                    return inner;
                }
                _ => {
                    self.push_tokens(vec![tok]);
                    return self.read_integer();
                }
            }
        }
        0
    }

    fn parse_dimen_from_str(&self, raw: &str) -> Scaled {
        let s = raw.trim();
        if s.is_empty() {
            return Scaled::ZERO;
        }
        let font = self.eqtb.font();
        let em = self.fonts.em_quad(font);
        let ex = self.fonts.ex_height(font);

        if let Some(bs_idx) = s.find('\\') {
            let coeff_str = s[..bs_idx].trim();
            let coeff = match coeff_str {
                "" | "+" => 1.0,
                "-" => -1.0,
                other => other.parse::<f64>().unwrap_or(1.0),
            };
            let cs_name = s[bs_idx + 1..].trim_matches(|c: char| !c.is_ascii_alphabetic());
            if let Some(cs_id) = self.interner.lookup(cs_name) {
                match self.eqtb.cs(cs_id) {
                    CsBinding::DimenDef(idx) => {
                        let base = self.eqtb.dimen(idx as usize);
                        return Scaled::from_sp(((base.sp() as f64) * coeff).round() as i32);
                    }
                    CsBinding::SkipDef(idx) => {
                        let base = self.eqtb.skip(idx as usize).width;
                        return Scaled::from_sp(((base.sp() as f64) * coeff).round() as i32);
                    }
                    _ => {}
                }
            }
        }

        let unit_pos = s
            .find(|c: char| c.is_ascii_alphabetic())
            .unwrap_or(s.len());
        let num_part = s[..unit_pos].trim();
        let mut unit_part = s[unit_pos..].trim();
        let is_true = if let Some(stripped) = unit_part.strip_prefix("true") {
            unit_part = stripped.trim();
            true
        } else {
            false
        };
        let val = match num_part {
            "" => return Scaled::ZERO,
            "+" => 1.0,
            "-" => -1.0,
            "." | "+." | "-." => 0.0,
            other => other.parse::<f64>().unwrap_or(0.0),
        };
        let unit = if unit_part.is_empty() { "pt" } else { unit_part };
        let base_sp = if unit == "mu" {
            Some(Scaled::from_sp(((em.sp() as f64 / 18.0) * val).round() as i32))
        } else {
            Scaled::from_unit(val, unit, em, ex)
        }
        .unwrap_or(Scaled::ZERO);

        if is_true {
            let mag = self.eqtb.count(CountReg::MAG).max(1) as i64;
            Scaled::xn_over_d(base_sp.sp(), 1000, mag)
        } else {
            base_sp
        }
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

    /// Reads a TeX `<dimen>` from the live token stream (`12pt`, `-.5\hsize`, `2truein`, `\wd0`, `\dimexpr...`).
    fn read_stream_dimen(&mut self) -> Scaled {
        let mut sign = 1.0f64;
        let mut num_buf = String::new();

        while let Some(tok) = self.next_expanded_token() {
            match tok.kind {
                TokenKind::Char {
                    cat: CatCode::Space,
                    ..
                } => continue,
                TokenKind::Char {
                    cat: CatCode::BeginGroup,
                    ..
                } if num_buf.is_empty() => {
                    let toks = self.read_balanced_group_already_opened();
                    let expanded = self.expand_token_vec(toks);
                    let txt = self.tokens_to_plain_text(&expanded);
                    return self.parse_dimen_from_str(&txt);
                }
                TokenKind::Char { ch: '+', .. } if num_buf.is_empty() => continue,
                TokenKind::Char { ch: '-', .. } if num_buf.is_empty() => {
                    sign = -sign;
                }
                TokenKind::Char { ch: ',', .. } => {
                    // European decimal comma in TeX `<factor>`
                    num_buf.push('.');
                }
                TokenKind::Char { ch, .. } if ch.is_ascii_digit() || ch == '.' => {
                    num_buf.push(ch);
                }
                TokenKind::ControlSeq(id) => {
                    let factor = if num_buf.is_empty() {
                        sign
                    } else {
                        num_buf.parse::<f64>().unwrap_or(1.0) * sign
                    };
                    match self.eqtb.cs(id) {
                        CsBinding::DimenDef(idx) => {
                            let d = self.eqtb.dimen(idx as usize);
                            return Scaled::from_sp(((d.sp() as f64) * factor).round() as i32);
                        }
                        CsBinding::SkipDef(idx) => {
                            let d = self.eqtb.skip(idx as usize).width;
                            return Scaled::from_sp(((d.sp() as f64) * factor).round() as i32);
                        }
                        CsBinding::MuskipDef(idx) => {
                            let d = self.eqtb.muskip(idx as usize).width;
                            return Scaled::from_sp(((d.sp() as f64) * factor).round() as i32);
                        }
                        CsBinding::CountDef(idx) if num_buf.is_empty() => {
                            num_buf = self.eqtb.count(idx as usize).to_string();
                            continue;
                        }
                        CsBinding::CharDef(v) if num_buf.is_empty() => {
                            num_buf = v.to_string();
                            continue;
                        }
                        CsBinding::Primitive(p) => match PrimId::from_u16(p) {
                            Some(PrimId::Dimen) => {
                                let idx = self
                                    .read_integer()
                                    .clamp(0, (DimenReg::TOTAL_SLOTS - 1) as i32)
                                    as usize;
                                let d = self.eqtb.dimen(idx);
                                return Scaled::from_sp(((d.sp() as f64) * factor).round() as i32);
                            }
                            Some(PrimId::Skip) => {
                                let idx = self
                                    .read_integer()
                                    .clamp(0, (SkipReg::TOTAL_SLOTS - 1) as i32)
                                    as usize;
                                let d = self.eqtb.skip(idx).width;
                                return Scaled::from_sp(((d.sp() as f64) * factor).round() as i32);
                            }
                            Some(PrimId::Muskip) => {
                                let idx = self
                                    .read_integer()
                                    .clamp(0, (MuskipReg::TOTAL_SLOTS - 1) as i32)
                                    as usize;
                                let d = self.eqtb.muskip(idx).width;
                                return Scaled::from_sp(((d.sp() as f64) * factor).round() as i32);
                            }
                            Some(PrimId::Wd | PrimId::Ht | PrimId::Dp) => {
                                let b_idx = self.read_integer().clamp(0, 4095) as usize;
                                let d = self
                                    .eqtb
                                    .box_reg(b_idx)
                                    .map(|b| match PrimId::from_u16(p) {
                                        Some(PrimId::Wd) => b.width,
                                        Some(PrimId::Ht) => b.height,
                                        _ => b.depth,
                                    })
                                    .unwrap_or(Scaled::ZERO);
                                return Scaled::from_sp(((d.sp() as f64) * factor).round() as i32);
                            }
                            Some(
                                fc_prim @ (PrimId::FontCharWd
                                | PrimId::FontCharHt
                                | PrimId::FontCharDp
                                | PrimId::FontCharIc),
                            ) => {
                                let fk = self.read_font_ident();
                                let c = self.read_integer().clamp(0, 255) as u8;
                                let gm = self.fonts.glyph(fk, c);
                                let d = match fc_prim {
                                    PrimId::FontCharWd => gm.width,
                                    PrimId::FontCharHt => gm.height,
                                    PrimId::FontCharDp => gm.depth,
                                    _ => gm.italic,
                                };
                                return Scaled::from_sp(((d.sp() as f64) * factor).round() as i32);
                            }
                            Some(gs_prim @ (PrimId::GlueStretch | PrimId::GlueShrink)) => {
                                let g = self.read_stream_glue();
                                let d = if gs_prim == PrimId::GlueStretch {
                                    g.stretch
                                } else {
                                    g.shrink
                                };
                                return Scaled::from_sp(((d.sp() as f64) * factor).round() as i32);
                            }
                            Some(PrimId::FontDimen) => {
                                let p_idx = self.read_integer().max(1) as usize;
                                let fk = self.read_font_ident();
                                let d = self.fonts.tfm_for_key(fk).font_dimen(p_idx, fk.size_sp);
                                return Scaled::from_sp(((d.sp() as f64) * factor).round() as i32);
                            }
                            Some(PrimId::DimExpr | PrimId::GlueExpr) => {
                                let d = self.eval_dimexpr();
                                return Scaled::from_sp(((d.sp() as f64) * sign).round() as i32);
                            }
                            _ => {}
                        },
                        _ => {}
                    }
                    self.push_tokens(vec![tok]);
                    break;
                }
                TokenKind::Char { ch, .. } if ch.is_ascii_alphabetic() => {
                    let mut unit = String::new();
                    unit.push(ch);
                    // Read rest of unit word (`pt`, `mm`, `truein`, `filll`, `mu`, etc.)
                    while let Some(t2) = self.next_expanded_token() {
                        if let TokenKind::Char { ch: c2, .. } = t2.kind {
                            if c2.is_ascii_alphabetic() {
                                unit.push(c2);
                                if matches!(
                                    unit.as_str(),
                                    "pt" | "pc"
                                        | "in"
                                        | "bp"
                                        | "cm"
                                        | "mm"
                                        | "dd"
                                        | "cc"
                                        | "sp"
                                        | "em"
                                        | "ex"
                                        | "mu"
                                        | "truept"
                                        | "truepc"
                                        | "truein"
                                        | "truebp"
                                        | "truecm"
                                        | "truemm"
                                        | "truedd"
                                        | "truecc"
                                        | "truesp"
                                ) {
                                    break;
                                }
                                continue;
                            }
                        }
                        if matches!(
                            t2.kind,
                            TokenKind::Char {
                                cat: CatCode::Space,
                                ..
                            }
                        ) {
                            // Knuth §453: optional spaces are allowed between `true` and `<physical unit>` (`297 true mm`)
                            if unit.eq_ignore_ascii_case("true") {
                                continue;
                            }
                        } else {
                            self.push_tokens(vec![t2]);
                        }
                        break;
                    }
                    let prefix = if sign < 0.0 { "-" } else { "" };
                    let val_s = if num_buf.is_empty() { "1" } else { &num_buf };
                    return self.parse_dimen_from_str(&format!("{prefix}{val_s}{unit}"));
                }
                _ => {
                    self.push_tokens(vec![tok]);
                    break;
                }
            }
        }

        if num_buf.is_empty() {
            Scaled::ZERO
        } else {
            let v = num_buf.parse::<f64>().unwrap_or(0.0) * sign;
            Scaled::from_pt_f64(v)
        }
    }

    fn eval_dimexpr(&mut self) -> Scaled {
        let mut acc = self.read_stream_dimen();
        while let Some(tok) = self.next_expanded_token() {
            match tok.kind {
                TokenKind::Char {
                    cat: CatCode::Space,
                    ..
                } => continue,
                TokenKind::Char { ch: '+', .. } => acc += self.read_stream_dimen(),
                TokenKind::Char { ch: '-', .. } => acc -= self.read_stream_dimen(),
                TokenKind::Char { ch: '*', .. } => {
                    let k = self.read_integer();
                    acc = Scaled::from_sp(acc.sp().saturating_mul(k));
                }
                TokenKind::Char { ch: '/', .. } => {
                    let k = self.read_integer();
                    if k != 0 {
                        acc = Scaled::from_sp(acc.sp() / k);
                    }
                }
                TokenKind::ControlSeq(id)
                    if matches!(
                        self.eqtb.cs(id),
                        CsBinding::Primitive(p) if PrimId::from_u16(p) == Some(PrimId::Relax)
                    ) =>
                {
                    break;
                }
                _ => {
                    self.push_tokens(vec![tok]);
                    break;
                }
            }
        }
        acc
    }

    /// Reads a full TeX `<glue>` (`<dimen> [plus <flex>] [minus <flex>]` or a `\skip` register).
    fn read_stream_glue(&mut self) -> GlueSpec {
        // Check if next token is directly a `\skip` register reference (with optional `-` sign!)
        let mut sign = 1i32;
        let mut consumed_sign = Vec::new();
        while let Some(tok) = self.next_expanded_token() {
            match tok.kind {
                TokenKind::Char {
                    cat: CatCode::Space,
                    ..
                } => continue,
                TokenKind::Char { ch: '-', .. } => {
                    sign = -sign;
                    consumed_sign.push(tok);
                }
                TokenKind::Char { ch: '+', .. } => {
                    consumed_sign.push(tok);
                }
                TokenKind::ControlSeq(id) => match self.eqtb.cs(id) {
                    CsBinding::SkipDef(idx) => {
                        let mut g = self.eqtb.skip(idx as usize);
                        if sign < 0 {
                            g.width = -g.width;
                        }
                        return g;
                    }
                    CsBinding::MuskipDef(idx) => {
                        let mut g = self.eqtb.muskip(idx as usize);
                        if sign < 0 {
                            g.width = -g.width;
                        }
                        return g;
                    }
                    CsBinding::Primitive(p) if PrimId::from_u16(p) == Some(PrimId::Skip) => {
                        let idx = self
                            .read_integer()
                            .clamp(0, (SkipReg::TOTAL_SLOTS - 1) as i32)
                            as usize;
                        let mut g = self.eqtb.skip(idx);
                        if sign < 0 {
                            g.width = -g.width;
                        }
                        return g;
                    }
                    CsBinding::Primitive(p) if PrimId::from_u16(p) == Some(PrimId::Muskip) => {
                        let idx = self
                            .read_integer()
                            .clamp(0, (MuskipReg::TOTAL_SLOTS - 1) as i32)
                            as usize;
                        let mut g = self.eqtb.muskip(idx);
                        if sign < 0 {
                            g.width = -g.width;
                        }
                        return g;
                    }
                    _ => {
                        consumed_sign.push(tok);
                        self.push_tokens(consumed_sign);
                        break;
                    }
                },
                _ => {
                    consumed_sign.push(tok);
                    self.push_tokens(consumed_sign);
                    break;
                }
            }
        }

        let width = self.read_stream_dimen();
        let mut stretch = Scaled::ZERO;
        let mut stretch_order = GlueOrder::Normal;
        let mut shrink = Scaled::ZERO;
        let mut shrink_order = GlueOrder::Normal;

        if self.try_consume_keyword("plus") {
            (stretch, stretch_order) = self.read_stream_flex();
        }
        if self.try_consume_keyword("minus") {
            (shrink, shrink_order) = self.read_stream_flex();
        }
        GlueSpec {
            width,
            stretch,
            stretch_order,
            shrink,
            shrink_order,
        }
    }

    fn read_stream_flex(&mut self) -> (Scaled, GlueOrder) {
        let mut sign = 1.0f64;
        let mut num_buf = String::new();
        while let Some(tok) = self.next_expanded_token() {
            match tok.kind {
                TokenKind::Char {
                    cat: CatCode::Space,
                    ..
                } => continue,
                TokenKind::Char { ch: '+', .. } if num_buf.is_empty() => continue,
                TokenKind::Char { ch: '-', .. } if num_buf.is_empty() => sign = -sign,
                TokenKind::Char { ch, .. } if ch.is_ascii_digit() || ch == '.' => num_buf.push(ch),
                TokenKind::Char { ch: 'f' | 'F', .. } => {
                    // Check `fil` / `fill` / `filll`
                    let mut rest = String::from("f");
                    while let Some(t2) = self.next_expanded_token() {
                        if let TokenKind::Char { ch: c2, .. } = t2.kind {
                            if matches!(c2, 'i' | 'I' | 'l' | 'L') {
                                rest.push(c2.to_ascii_lowercase());
                                continue;
                            }
                        }
                        if !matches!(
                            t2.kind,
                            TokenKind::Char {
                                cat: CatCode::Space,
                                ..
                            }
                        ) {
                            self.push_tokens(vec![t2]);
                        }
                        break;
                    }
                    let val = num_buf.parse::<f64>().unwrap_or(1.0) * sign;
                    let order = match rest.as_str() {
                        "filll" => GlueOrder::Filll,
                        "fill" => GlueOrder::Fill,
                        _ => GlueOrder::Fil,
                    };
                    return (Scaled::from_pt_f64(val), order);
                }
                _ => {
                    // Reconstruct prefix tokens and delegate to `read_stream_dimen`
                    let mut prefix = Vec::new();
                    if sign < 0.0 {
                        prefix.push(Token::new(
                            TokenKind::Char {
                                ch: '-',
                                cat: CatCode::Other,
                            },
                            tok.span,
                        ));
                    }
                    for c in num_buf.chars() {
                        prefix.push(Token::new(
                            TokenKind::Char {
                                ch: c,
                                cat: CatCode::Other,
                            },
                            tok.span,
                        ));
                    }
                    prefix.push(tok);
                    self.push_tokens(prefix);
                    return (self.read_stream_dimen(), GlueOrder::Normal);
                }
            }
        }
        (Scaled::ZERO, GlueOrder::Normal)
    }

    fn try_consume_keyword(&mut self, kw: &str) -> bool {
        let mut consumed = Vec::new();
        // Skip leading spaces
        while let Some(tok) = self.next_expanded_token() {
            if matches!(
                tok.kind,
                TokenKind::Char {
                    cat: CatCode::Space,
                    ..
                }
            ) {
                consumed.push(tok);
                continue;
            }
            consumed.push(tok);
            break;
        }
        if consumed.is_empty() {
            return false;
        }
        let first_non_space = consumed.pop().unwrap();
        let mut matched = Vec::new();
        let mut kw_chars = kw.chars();

        let first_target = kw_chars.next().unwrap();
        if let TokenKind::Char { ch, .. } = first_non_space.kind {
            if ch.eq_ignore_ascii_case(&first_target) {
                matched.push(first_non_space);
                for target in kw_chars {
                    if let Some(nt) = self.next_expanded_token() {
                        if let TokenKind::Char { ch: nc, .. } = nt.kind {
                            if nc.eq_ignore_ascii_case(&target) {
                                matched.push(nt);
                                continue;
                            }
                        }
                        matched.push(nt);
                        consumed.extend(matched);
                        self.push_tokens(consumed);
                        return false;
                    } else {
                        consumed.extend(matched);
                        self.push_tokens(consumed);
                        return false;
                    }
                }
                return true;
            }
        }
        consumed.push(first_non_space);
        self.push_tokens(consumed);
        false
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
                            self.push_tokens(vec![tok]);
                            break;
                        }
                    },
                    _ => {
                        self.push_tokens(vec![tok]);
                        break;
                    }
                },
                _ => {
                    self.push_tokens(vec![tok]);
                    break;
                }
            }
        }
        self.eqtb.font()
    }

    fn evaluate_conditional(&mut self, cond: PrimId) -> bool {
        match cond {
            PrimId::IfTrue => true,
            PrimId::IfFalse | PrimId::IfInner => false,
            PrimId::IfEof => {
                let s = self.read_integer();
                if (0..=15).contains(&s) {
                    match &self.open_in[s as usize] {
                        Some((lines, cur)) => *cur >= lines.len(),
                        None => true,
                    }
                } else {
                    true
                }
            }
            PrimId::IfVmode => !self.in_hmode_hint && !self.in_math,
            PrimId::IfHmode => self.in_hmode_hint && !self.in_math,
            PrimId::IfMmode => self.in_math,
            PrimId::IfInCsname => self.in_csname,
            PrimId::IfVoid => {
                let idx = self.read_integer().clamp(0, 4095) as usize;
                self.eqtb.box_reg(idx).is_none()
            }
            PrimId::IfHbox => {
                let idx = self.read_integer().clamp(0, 4095) as usize;
                self.eqtb.box_reg(idx).map_or(false, |b| !b.is_vbox)
            }
            PrimId::IfVbox => {
                let idx = self.read_integer().clamp(0, 4095) as usize;
                self.eqtb.box_reg(idx).map_or(false, |b| b.is_vbox)
            }
            PrimId::IfFontChar => {
                let _fk = self.read_font_ident();
                let c = self.read_integer();
                (0..=255).contains(&c)
            }
            PrimId::IfPdfPrimitive => {
                let Some(tok) = self.next_raw_token() else {
                    return false;
                };
                match tok.kind {
                    TokenKind::ControlSeq(id) => matches!(self.eqtb.cs(id), CsBinding::Primitive(_)),
                    _ => false,
                }
            }
            PrimId::IfDefined => {
                let Some(tok) = self.next_raw_token() else {
                    return false;
                };
                match tok.kind {
                    TokenKind::ControlSeq(id) => !matches!(self.eqtb.cs(id), CsBinding::Undefined),
                    TokenKind::Char {
                        ch,
                        cat: CatCode::Active,
                    } => {
                        let aid = self.interner.intern_active(ch);
                        !matches!(self.eqtb.cs(aid), CsBinding::Undefined)
                    }
                    _ => true,
                }
            }
            PrimId::IfCsname => {
                let prev_in = self.in_csname;
                self.in_csname = true;
                let name = self.read_until_endcsname();
                self.in_csname = prev_in;
                self.interner
                    .lookup(&name)
                    .map_or(false, |id| !matches!(self.eqtb.cs(id), CsBinding::Undefined))
            }
            PrimId::If | PrimId::IfCat => {
                let Some(t1) = self.next_expanded_token() else {
                    return false;
                };
                let Some(t2) = self.next_expanded_token() else {
                    return false;
                };
                let (c1, cat1) = self.token_char_and_cat(t1);
                let (c2, cat2) = self.token_char_and_cat(t2);
                if cond == PrimId::If {
                    c1 == c2
                } else {
                    cat1 == cat2
                }
            }
            PrimId::IfOdd => (self.read_integer() & 1) != 0,
            PrimId::IfNum | PrimId::IfPdfAbsNum => {
                let mut lhs = self.read_integer();
                let rel = self.read_relation_op();
                let mut rhs = self.read_integer();
                if cond == PrimId::IfPdfAbsNum {
                    lhs = lhs.saturating_abs();
                    rhs = rhs.saturating_abs();
                }
                match rel {
                    '<' => lhs < rhs,
                    '>' => lhs > rhs,
                    _ => lhs == rhs,
                }
            }
            PrimId::IfDim | PrimId::IfPdfAbsDim => {
                let mut lhs = self.read_stream_dimen();
                let rel = self.read_relation_op();
                let mut rhs = self.read_stream_dimen();
                if cond == PrimId::IfPdfAbsDim {
                    lhs = Scaled::from_sp(lhs.sp().saturating_abs());
                    rhs = Scaled::from_sp(rhs.sp().saturating_abs());
                }
                match rel {
                    '<' => lhs < rhs,
                    '>' => lhs > rhs,
                    _ => lhs == rhs,
                }
            }
            PrimId::IfX => {
                let a = self.read_raw_for_ifx();
                let b = self.read_raw_for_ifx();
                match (a, b) {
                    (Some(ta), Some(tb)) => self.tokens_ifx_equal(ta, tb),
                    _ => false,
                }
            }
            _ => false,
        }
    }

    fn read_raw_unwrapped_noexpand(&mut self) -> Option<Token> {
        let t = self.next_raw_token()?;
        if let TokenKind::ControlSeq(id) = t.kind {
            if id == self.noexpand_marker_cs {
                return self.next_raw_token();
            }
        }
        Some(t)
    }

    /// Knuth TeX82 §507 `\ifx` token reader: `\noexpand\cs` acts as `notexpanded` (distinct from
    /// both `\cs` and `\relax`, equal only to another `\noexpand\cs2`), while consuming `\cs`!
    fn read_raw_for_ifx(&mut self) -> Option<Token> {
        let t = self.next_raw_token()?;
        if let TokenKind::ControlSeq(id) = t.kind {
            if id == self.noexpand_marker_cs {
                let _ = self.next_raw_token();
                return Some(t);
            }
        }
        Some(t)
    }

    fn token_char_and_cat(&self, tok: Token) -> (Option<char>, u8) {
        match tok.kind {
            TokenKind::Char { ch, cat } => (Some(ch), cat as u8),
            TokenKind::ControlSeq(id) => match self.eqtb.cs(id) {
                CsBinding::LetChar(ch, cat) => (Some(ch), cat as u8),
                _ => (None, 16), // All control sequences have category 16 in `\ifcat`!
            },
            TokenKind::ParamSlot(_) => (None, CatCode::Param as u8),
        }
    }

    fn tokens_ifx_equal(&mut self, ta: Token, tb: Token) -> bool {
        let binding_of = |vm: &mut Self, t: Token| -> Option<CsBinding> {
            match t.kind {
                TokenKind::ControlSeq(id) => Some(vm.eqtb.cs(id)),
                TokenKind::Char {
                    ch,
                    cat: CatCode::Active,
                } => {
                    let aid = vm.interner.intern_active(ch);
                    Some(vm.eqtb.cs(aid))
                }
                _ => None,
            }
        };
        let ba = binding_of(self, ta);
        let bb = binding_of(self, tb);
        match (ba, bb) {
            (Some(CsBinding::Macro(ma)), Some(CsBinding::Macro(mb))) => {
                let da = self.macros.get(ma);
                let db = self.macros.get(mb);
                da.param_count == db.param_count
                    && da.long == db.long
                    && da.outer == db.outer
                    && da.protected == db.protected
                    && da.prefix_tokens.len() == db.prefix_tokens.len()
                    && da
                        .prefix_tokens
                        .iter()
                        .zip(db.prefix_tokens.iter())
                        .all(|(x, y)| x.kind == y.kind)
                    && da.body.len() == db.body.len()
                    && da
                        .body
                        .iter()
                        .zip(db.body.iter())
                        .all(|(x, y)| x.kind == y.kind)
            }
            (Some(a), Some(b)) => a == b,
            (Some(CsBinding::LetChar(c1, k1)), None) => {
                tb.kind == TokenKind::Char { ch: c1, cat: k1 }
            }
            (None, Some(CsBinding::LetChar(c2, k2))) => {
                ta.kind == TokenKind::Char { ch: c2, cat: k2 }
            }
            (None, None) => ta.kind == tb.kind,
            _ => false,
        }
    }

    fn advance_ifcase_to_branch(&mut self, target_branch: i32) {
        if target_branch == 0 {
            return;
        }
        let mut cur_branch = 0i32;
        let mut depth = 0usize;
        while let Some(tok) = self.next_raw_token() {
            if let TokenKind::ControlSeq(id) = tok.kind {
                if self.is_nested_if_cs(id) {
                    depth += 1;
                } else if id == self.fi_cs || self.is_fi_cs(id) {
                    if depth == 0 {
                        self.if_level = (self.if_level - 1).max(0);
                        return;
                    }
                    depth -= 1;
                } else if depth == 0 && (id == self.or_cs || self.is_or_cs(id)) {
                    cur_branch += 1;
                    if cur_branch == target_branch {
                        return;
                    }
                } else if depth == 0 && (id == self.else_cs || self.is_else_cs(id)) {
                    return;
                }
            }
        }
    }

    fn read_relation_op(&mut self) -> char {
        while let Some(tok) = self.next_expanded_token() {
            match tok.kind {
                TokenKind::Char {
                    cat: CatCode::Space,
                    ..
                } => continue,
                TokenKind::Char {
                    ch: c @ ('<' | '=' | '>'),
                    ..
                } => return c,
                _ => {
                    self.push_tokens(vec![tok]);
                    return '=';
                }
            }
        }
        '='
    }

    fn is_conditional_prim(&self, prim: PrimId) -> bool {
        matches!(
            prim,
            PrimId::If
                | PrimId::IfCat
                | PrimId::IfNum
                | PrimId::IfDim
                | PrimId::IfOdd
                | PrimId::IfVmode
                | PrimId::IfHmode
                | PrimId::IfMmode
                | PrimId::IfInner
                | PrimId::IfVoid
                | PrimId::IfHbox
                | PrimId::IfVbox
                | PrimId::IfX
                | PrimId::IfEof
                | PrimId::IfTrue
                | PrimId::IfFalse
                | PrimId::IfCase
                | PrimId::IfDefined
                | PrimId::IfCsname
                | PrimId::IfFontChar
                | PrimId::IfInCsname
                | PrimId::IfPdfAbsNum
                | PrimId::IfPdfAbsDim
                | PrimId::IfPdfPrimitive
        )
    }

    fn is_nested_if_cs(&self, id: CsId) -> bool {
        if let CsBinding::Primitive(p) = self.eqtb.cs(id) {
            PrimId::from_u16(p).map_or(false, |pr| self.is_conditional_prim(pr))
        } else {
            false
        }
    }

    fn is_fi_cs(&self, id: CsId) -> bool {
        matches!(
            self.eqtb.cs(id),
            CsBinding::Primitive(p) if PrimId::from_u16(p) == Some(PrimId::Fi)
        )
    }

    fn is_else_cs(&self, id: CsId) -> bool {
        matches!(
            self.eqtb.cs(id),
            CsBinding::Primitive(p) if PrimId::from_u16(p) == Some(PrimId::Else)
        )
    }

    fn is_or_cs(&self, id: CsId) -> bool {
        matches!(
            self.eqtb.cs(id),
            CsBinding::Primitive(p) if PrimId::from_u16(p) == Some(PrimId::Or)
        )
    }

    fn skip_to_else_or_fi(&mut self) {
        let mut depth = 0usize;
        while let Some(tok) = self.next_raw_token() {
            if let TokenKind::ControlSeq(id) = tok.kind {
                if self.is_nested_if_cs(id) {
                    depth += 1;
                } else if id == self.fi_cs || self.is_fi_cs(id) {
                    if depth == 0 {
                        self.if_level = (self.if_level - 1).max(0);
                        return;
                    }
                    depth -= 1;
                } else if (id == self.else_cs || self.is_else_cs(id)) && depth == 0 {
                    return;
                }
            }
        }
    }

    fn skip_to_fi_only(&mut self) {
        let mut depth = 0usize;
        while let Some(tok) = self.next_raw_token() {
            if let TokenKind::ControlSeq(id) = tok.kind {
                if self.is_nested_if_cs(id) {
                    depth += 1;
                } else if id == self.fi_cs || self.is_fi_cs(id) {
                    if depth == 0 {
                        self.if_level = (self.if_level - 1).max(0);
                        return;
                    }
                    depth -= 1;
                }
            }
        }
    }

    /// Parses full TeX82 `\def` / `\gdef` / `\edef` / `\xdef` including active-char targets,
    /// literal prefix tokens (`\def\if@12{}`), and delimited parameter templates (`\def\proclaim #1. #2\par{...}`).
    fn handle_def(&mut self, force_global: bool, expand_body: bool) {
        let long = self.pending_long;
        let outer = self.pending_outer;
        let protected = self.pending_protected;
        let global = self.take_global_flag() || force_global;

        let mut target_cs = None;
        while let Some(tok) = self.next_raw_token() {
            if matches!(
                tok.kind,
                TokenKind::Char {
                    cat: CatCode::Space,
                    ..
                }
            ) {
                continue;
            }
            target_cs = self.token_to_definable_cs(tok);
            break;
        }
        let Some(name_id) = target_cs else {
            return;
        };

        let mut prefix_tokens: Vec<Token> = Vec::new();
        let mut param_delimiters: Vec<Vec<Token>> = Vec::new();
        let mut param_count = 0u8;
        let mut trailing_brace: Option<Token> = None;

        while let Some(tok) = self.next_raw_token() {
            match tok.kind {
                TokenKind::Char {
                    cat: CatCode::BeginGroup,
                    ..
                } => break,
                TokenKind::Char {
                    cat: CatCode::Param,
                    ..
                } => {
                    if let Some(p_tok) = self.next_raw_token() {
                        match p_tok.kind {
                            TokenKind::Char { ch, .. } if ('1'..='9').contains(&ch) => {
                                let idx = (ch as u8) - b'0';
                                param_count = param_count.max(idx);
                                while param_delimiters.len() < (param_count as usize) {
                                    param_delimiters.push(Vec::new());
                                }
                            }
                            TokenKind::Char {
                                cat: CatCode::BeginGroup,
                                ..
                            } => {
                                // TeX `#{` delimiter rule (§476): `{` delimits last param AND is appended to body!
                                if let Some(last_d) = param_delimiters.last_mut() {
                                    last_d.push(p_tok);
                                } else {
                                    prefix_tokens.push(p_tok);
                                }
                                trailing_brace = Some(p_tok);
                                break;
                            }
                            _ => {}
                        }
                    }
                }
                _ => {
                    if param_count == 0 {
                        prefix_tokens.push(tok);
                    } else if let Some(last_d) = param_delimiters.last_mut() {
                        last_d.push(tok);
                    }
                }
            }
        }

        let mut raw_body = self.read_balanced_group_already_opened();
        if let Some(tb) = trailing_brace {
            raw_body.push(tb);
        }
        let processed_raw = if expand_body {
            self.expand_token_vec(raw_body)
        } else {
            raw_body
        };
        let body = Self::compile_param_slots(&processed_raw);

        let mid = self.macros.alloc(MacroDef {
            name: name_id,
            param_count,
            prefix_tokens,
            param_delimiters,
            optional_default: None,
            long,
            outer,
            protected,
            body,
        });
        self.eqtb.set_cs(name_id, CsBinding::Macro(mid), global);
        self.flush_after_assignment();
    }

    fn handle_newcommand(&mut self, overwrite_mode: u8) {
        let global = self.take_global_flag();
        let _ = self.consume_optional_star();
        let mut target_cs = None;
        while let Some(tok) = self.next_raw_token() {
            match tok.kind {
                TokenKind::Char {
                    cat: CatCode::Space,
                    ..
                } => continue,
                TokenKind::Char {
                    cat: CatCode::BeginGroup,
                    ..
                } => {
                    let grp = self.read_balanced_group_already_opened();
                    for t in grp {
                        if let Some(id) = self.token_to_definable_cs(t) {
                            target_cs = Some(id);
                            break;
                        }
                    }
                    break;
                }
                _ => {
                    target_cs = self.token_to_definable_cs(tok);
                    break;
                }
            }
        }
        let Some(name_id) = target_cs else {
            return;
        };

        let param_count = if let Some(num_toks) = self.try_read_bracket_tokens() {
            self.tokens_to_plain_text(&num_toks)
                .trim()
                .parse::<u8>()
                .unwrap_or(0)
        } else {
            0
        };
        let optional_default = self.try_read_bracket_tokens();

        let mut raw_body = Vec::new();
        while let Some(tok) = self.next_raw_token() {
            match tok.kind {
                TokenKind::Char {
                    cat: CatCode::Space,
                    ..
                } => continue,
                TokenKind::Char {
                    cat: CatCode::BeginGroup,
                    ..
                } => {
                    raw_body = self.read_balanced_group_already_opened();
                    break;
                }
                _ => {
                    raw_body.push(tok);
                    break;
                }
            }
        }

        if overwrite_mode == 2 && !matches!(self.eqtb.cs(name_id), CsBinding::Undefined) {
            return;
        }

        let body = Self::compile_param_slots(&raw_body);
        let mid = self.macros.alloc(MacroDef {
            name: name_id,
            param_count,
            prefix_tokens: Vec::new(),
            param_delimiters: vec![Vec::new(); param_count as usize],
            optional_default,
            long: true,
            outer: false,
            protected: false,
            body,
        });
        self.eqtb.set_cs(name_id, CsBinding::Macro(mid), global);
        self.flush_after_assignment();
    }

    fn compile_param_slots(raw: &[Token]) -> Vec<Token> {
        let mut out = Vec::with_capacity(raw.len());
        let mut i = 0usize;
        while i < raw.len() {
            if matches!(
                raw[i].kind,
                TokenKind::Char {
                    cat: CatCode::Param,
                    ..
                }
            ) && i + 1 < raw.len()
            {
                match raw[i + 1].kind {
                    TokenKind::Char {
                        cat: CatCode::Param,
                        ..
                    } => {
                        // `##` collapses to a single `#` parameter token!
                        out.push(raw[i + 1]);
                        i += 2;
                        continue;
                    }
                    TokenKind::Char { ch, .. } if ('1'..='9').contains(&ch) => {
                        out.push(Token::new(
                            TokenKind::ParamSlot((ch as u8) - b'0'),
                            raw[i].span,
                        ));
                        i += 2;
                        continue;
                    }
                    _ => {}
                }
            }
            out.push(raw[i]);
            i += 1;
        }
        out
    }

    fn consume_optional_star(&mut self) -> bool {
        let mut skipped = Vec::new();
        while let Some(tok) = self.next_expanded_token() {
            match tok.kind {
                TokenKind::Char {
                    cat: CatCode::Space,
                    ..
                } => skipped.push(tok),
                TokenKind::Char { ch: '*', .. } => return true,
                _ => {
                    skipped.push(tok);
                    self.push_tokens(skipped);
                    return false;
                }
            }
        }
        false
    }

    fn apply_font_style_transform(&self, target: FontStyle) -> FontKey {
        let cur = self.eqtb.font();
        let next_style = match (cur.style, target) {
            (FontStyle::Italic, FontStyle::Bold) | (FontStyle::Bold, FontStyle::Italic) => {
                FontStyle::BoldItalic
            }
            _ => target,
        };
        FontKey::styled(next_style, cur.size_sp)
    }

    fn set_scaled_font_size(&mut self, factor: f64) {
        let pt = self.base_font_pt * factor;
        let mut fk = self.eqtb.font();
        fk.size_sp = Scaled::from_pt_f64(pt);
        self.eqtb.set_font(fk, false);
        self.eqtb.set_skip(
            SkipReg::BASELINESKIP,
            GlueSpec::fixed(Scaled::from_pt_f64(pt * 1.2)),
            false,
        );
    }

    fn counter_name_to_reg(name: &str) -> Option<usize> {
        Some(match name.trim() {
            "page" => CountReg::PAGE_NO,
            "section" => CountReg::SECTION_NO,
            "subsection" => CountReg::SUBSECTION_NO,
            "subsubsection" => CountReg::SUBSUBSECTION_NO,
            "equation" => CountReg::EQUATION_NO,
            "figure" => CountReg::FIGURE_NO,
            "table" => CountReg::TABLE_NO,
            "algorithm" => CountReg::ALGORITHM_NO,
            "lstlisting" => CountReg::LISTING_NO,
            "enumi" => CountReg::ENUM_I,
            "theorem" => CountReg::THEOREM_NO,
            "footnote" => CountReg::FOOTNOTE_NO,
            _ => return None,
        })
    }

    /// Parses math mode (`$...$`, `$$...$$`, `\[...\]`, `\begin{equation}...\end{equation}`),
    /// including Plain TeX infix `\over`, `\atop`, `\choose` (`\atopwithdelims()`), matrices, and 15-bit `\mathchardef`!
    fn parse_math_list(&mut self, closing: MathDelimiterEnd) -> Vec<Vec<MathNode>> {
        let prev_math = self.in_math;
        self.in_math = true;
        let mut rows: Vec<Vec<MathNode>> = vec![Vec::new()];
        let mut pending_infix: Option<(bool, Option<char>, Option<char>, Vec<MathNode>, SourceSpan)> =
            None;

        while let Some(tok) = self.next_expanded_token() {
            match (&closing, tok.kind) {
                (
                    MathDelimiterEnd::SingleDollar,
                    TokenKind::Char {
                        cat: CatCode::MathShift,
                        ..
                    },
                ) => break,
                (
                    MathDelimiterEnd::DoubleDollar,
                    TokenKind::Char {
                        cat: CatCode::MathShift,
                        ..
                    },
                ) => {
                    if let Some(t2) = self.next_raw_token() {
                        if !matches!(
                            t2.kind,
                            TokenKind::Char {
                                cat: CatCode::MathShift,
                                ..
                            }
                        ) {
                            self.push_tokens(vec![t2]);
                        }
                    }
                    break;
                }
                (MathDelimiterEnd::CloseParen, TokenKind::ControlSeq(id))
                    if self.interner.resolve(id) == ")" =>
                {
                    break;
                }
                (MathDelimiterEnd::CloseBracket, TokenKind::ControlSeq(id))
                    if self.interner.resolve(id) == "]" =>
                {
                    break;
                }
                (MathDelimiterEnd::EndEnv(target_env), TokenKind::ControlSeq(id))
                    if self.interner.resolve(id) == "end" =>
                {
                    let env_name = self.read_braced_or_word_text();
                    if env_name.trim() == target_env.as_str() {
                        break;
                    }
                }
                (_, TokenKind::ControlSeq(id)) if self.interner.resolve(id) == "\\" => {
                    if let Some((has_rule, ld, rd, num, sp)) = pending_infix.take() {
                        let den = core::mem::take(rows.last_mut().unwrap());
                        rows.last_mut().unwrap().push(Self::make_frac_node(
                            num, den, has_rule, ld, rd, sp,
                        ));
                    }
                    rows.push(Vec::new());
                    continue;
                }
                (_, TokenKind::ControlSeq(id))
                    if matches!(
                        self.interner.resolve(id),
                        "over" | "atop" | "above" | "atopwithdelims" | "overwithdelims"
                    ) =>
                {
                    let cname = self.interner.resolve(id).to_string();
                    let (has_rule, ld, rd) = match cname.as_str() {
                        "atop" => (false, None, None),
                        "above" => {
                            let d = self.read_stream_dimen();
                            (d.sp() > 0, None, None)
                        }
                        "atopwithdelims" | "overwithdelims" => {
                            let l = self.read_raw_delim_char();
                            let r = self.read_raw_delim_char();
                            (cname == "overwithdelims", l, r)
                        }
                        _ => (true, None, None),
                    };
                    let num = core::mem::take(rows.last_mut().unwrap());
                    pending_infix = Some((has_rule, ld, rd, num, tok.span));
                    continue;
                }
                (
                    _,
                    TokenKind::Char {
                        cat: CatCode::AlignTab,
                        ..
                    },
                ) => {
                    rows.last_mut().unwrap().push(MathNode {
                        nucleus: MathAtom {
                            kind: MathAtomKind::Space(Scaled::from_pt_int(4)),
                            span: tok.span,
                        },
                        sup: None,
                        sub: None,
                        span: tok.span,
                    });
                    continue;
                }
                (
                    _,
                    TokenKind::Char {
                        cat: CatCode::Space,
                        ..
                    },
                ) => continue,
                (
                    _,
                    TokenKind::Char {
                        cat: CatCode::Superscript,
                        ..
                    },
                ) => {
                    let sub_list = self.parse_math_script_arg();
                    if let Some(last) = rows.last_mut().unwrap().last_mut() {
                        last.sup = Some(sub_list);
                    }
                    continue;
                }
                (
                    _,
                    TokenKind::Char {
                        cat: CatCode::Subscript,
                        ..
                    },
                ) => {
                    let sub_list = self.parse_math_script_arg();
                    if let Some(last) = rows.last_mut().unwrap().last_mut() {
                        last.sub = Some(sub_list);
                    }
                    continue;
                }
                _ => {
                    if let Some(atom) = self.token_to_math_atom(tok) {
                        let span = atom.span;
                        rows.last_mut().unwrap().push(MathNode {
                            nucleus: atom,
                            sup: None,
                            sub: None,
                            span,
                        });
                    }
                }
            }
        }

        if let Some((has_rule, ld, rd, num, sp)) = pending_infix.take() {
            let den = core::mem::take(rows.last_mut().unwrap());
            rows.last_mut()
                .unwrap()
                .push(Self::make_frac_node(num, den, has_rule, ld, rd, sp));
        }

        self.in_math = prev_math;
        rows
    }

    fn make_frac_node(
        num: Vec<MathNode>,
        den: Vec<MathNode>,
        has_rule: bool,
        left_delim: Option<char>,
        right_delim: Option<char>,
        span: SourceSpan,
    ) -> MathNode {
        MathNode {
            nucleus: MathAtom {
                kind: MathAtomKind::Frac {
                    num,
                    den,
                    has_rule,
                    left_delim,
                    right_delim,
                },
                span,
            },
            sup: None,
            sub: None,
            span,
        }
    }

    fn read_raw_delim_char(&mut self) -> Option<char> {
        let tok = self.next_raw_token()?;
        match tok.kind {
            TokenKind::Char { ch: '.', .. } => None,
            TokenKind::Char { ch, .. } => Some(ch),
            TokenKind::ControlSeq(id) => match self.interner.resolve(id) {
                "{" | "lbrace" => Some('{'),
                "}" | "rbrace" => Some('}'),
                _ => None,
            },
            _ => None,
        }
    }

    fn parse_math_script_arg(&mut self) -> Vec<MathNode> {
        while let Some(tok) = self.next_expanded_token() {
            match tok.kind {
                TokenKind::Char {
                    cat: CatCode::Space,
                    ..
                } => continue,
                _ if self.is_begin_group_token(&tok) => {
                    return self.parse_math_braced_group_already_opened();
                }
                _ => {
                    if let Some(atom) = self.token_to_math_atom(tok) {
                        let span = atom.span;
                        return vec![MathNode {
                            nucleus: atom,
                            sup: None,
                            sub: None,
                            span,
                        }];
                    }
                    return Vec::new();
                }
            }
        }
        Vec::new()
    }

    fn parse_math_braced_arg(&mut self) -> Vec<MathNode> {
        self.parse_math_script_arg()
    }

    fn parse_math_braced_group_already_opened(&mut self) -> Vec<MathNode> {
        let mut nodes: Vec<MathNode> = Vec::new();
        let mut pending_infix: Option<(bool, Option<char>, Option<char>, Vec<MathNode>, SourceSpan)> =
            None;

        while let Some(tok) = self.next_expanded_token() {
            if self.is_end_group_token(&tok) {
                break;
            }
            match tok.kind {
                TokenKind::Char {
                    cat: CatCode::Space,
                    ..
                } => continue,
                TokenKind::ControlSeq(id)
                    if matches!(
                        self.interner.resolve(id),
                        "over" | "atop" | "above" | "atopwithdelims" | "overwithdelims"
                    ) =>
                {
                    let cname = self.interner.resolve(id).to_string();
                    let (has_rule, ld, rd) = match cname.as_str() {
                        "atop" => (false, None, None),
                        "above" => {
                            let d = self.read_stream_dimen();
                            (d.sp() > 0, None, None)
                        }
                        "atopwithdelims" | "overwithdelims" => {
                            let l = self.read_raw_delim_char();
                            let r = self.read_raw_delim_char();
                            (cname == "overwithdelims", l, r)
                        }
                        _ => (true, None, None),
                    };
                    let num = core::mem::take(&mut nodes);
                    pending_infix = Some((has_rule, ld, rd, num, tok.span));
                }
                TokenKind::Char {
                    cat: CatCode::Superscript,
                    ..
                } => {
                    let s = self.parse_math_script_arg();
                    if let Some(last) = nodes.last_mut() {
                        last.sup = Some(s);
                    }
                }
                TokenKind::Char {
                    cat: CatCode::Subscript,
                    ..
                } => {
                    let s = self.parse_math_script_arg();
                    if let Some(last) = nodes.last_mut() {
                        last.sub = Some(s);
                    }
                }
                _ => {
                    if let Some(atom) = self.token_to_math_atom(tok) {
                        let span = atom.span;
                        nodes.push(MathNode {
                            nucleus: atom,
                            sup: None,
                            sub: None,
                            span,
                        });
                    }
                }
            }
        }

        if let Some((has_rule, ld, rd, num, sp)) = pending_infix.take() {
            let den = core::mem::take(&mut nodes);
            nodes.push(Self::make_frac_node(num, den, has_rule, ld, rd, sp));
        }

        nodes
    }

    fn parse_math_matrix(&mut self, end_env: &str, ld: Option<char>, rd: Option<char>, span: SourceSpan) -> MathAtom {
        let mut rows: Vec<Vec<Vec<MathNode>>> = vec![vec![Vec::new()]];
        while let Some(tok) = self.next_expanded_token() {
            match tok.kind {
                TokenKind::ControlSeq(id) if self.interner.resolve(id) == "end" => {
                    let ename = self.read_braced_or_word_text();
                    if ename.trim() == end_env {
                        break;
                    }
                }
                TokenKind::ControlSeq(id)
                    if matches!(self.interner.resolve(id), "\\" | "cr" | "crcr") =>
                {
                    rows.push(vec![Vec::new()]);
                }
                TokenKind::Char {
                    cat: CatCode::AlignTab,
                    ..
                } => {
                    rows.last_mut().unwrap().push(Vec::new());
                }
                TokenKind::Char {
                    cat: CatCode::Space,
                    ..
                } => continue,
                TokenKind::Char {
                    cat: CatCode::Superscript,
                    ..
                } => {
                    let s = self.parse_math_script_arg();
                    if let Some(cell) = rows.last_mut().and_then(|r| r.last_mut()) {
                        if let Some(last) = cell.last_mut() {
                            last.sup = Some(s);
                        }
                    }
                }
                TokenKind::Char {
                    cat: CatCode::Subscript,
                    ..
                } => {
                    let s = self.parse_math_script_arg();
                    if let Some(cell) = rows.last_mut().and_then(|r| r.last_mut()) {
                        if let Some(last) = cell.last_mut() {
                            last.sub = Some(s);
                        }
                    }
                }
                _ => {
                    if let Some(atom) = self.token_to_math_atom(tok) {
                        let sp = atom.span;
                        rows.last_mut().unwrap().last_mut().unwrap().push(MathNode {
                            nucleus: atom,
                            sup: None,
                            sub: None,
                            span: sp,
                        });
                    }
                }
            }
        }
        // Trim trailing empty row after final `\\` / `\cr`
        if rows.len() > 1
            && rows
                .last()
                .map_or(false, |r| r.len() == 1 && r[0].is_empty())
        {
            rows.pop();
        }
        MathAtom {
            kind: MathAtomKind::Matrix {
                rows,
                left_delim: ld,
                right_delim: rd,
            },
            span,
        }
    }

    fn parse_substack_atom(&mut self, span: SourceSpan) -> MathAtom {
        let mut rows: Vec<Vec<Vec<MathNode>>> = vec![vec![Vec::new()]];
        // Consume filler up to opening `{`
        while let Some(tok) = self.next_expanded_token() {
            if matches!(
                tok.kind,
                TokenKind::Char {
                    cat: CatCode::Space,
                    ..
                }
            ) {
                continue;
            }
            if self.is_begin_group_token(&tok) {
                break;
            }
            return MathAtom {
                kind: MathAtomKind::Group(Vec::new()),
                span,
            };
        }
        while let Some(tok) = self.next_expanded_token() {
            if self.is_end_group_token(&tok) {
                break;
            }
            match tok.kind {
                TokenKind::ControlSeq(id)
                    if matches!(self.interner.resolve(id), "\\" | "cr" | "crcr") =>
                {
                    rows.push(vec![Vec::new()]);
                }
                TokenKind::Char {
                    cat: CatCode::Space,
                    ..
                } => continue,
                TokenKind::Char {
                    cat: CatCode::Superscript,
                    ..
                } => {
                    let s = self.parse_math_script_arg();
                    if let Some(last) = rows.last_mut().unwrap()[0].last_mut() {
                        last.sup = Some(s);
                    }
                }
                TokenKind::Char {
                    cat: CatCode::Subscript,
                    ..
                } => {
                    let s = self.parse_math_script_arg();
                    if let Some(last) = rows.last_mut().unwrap()[0].last_mut() {
                        last.sub = Some(s);
                    }
                }
                _ => {
                    if let Some(atom) = self.token_to_math_atom(tok) {
                        let sp = atom.span;
                        rows.last_mut().unwrap()[0].push(MathNode {
                            nucleus: atom,
                            sup: None,
                            sub: None,
                            span: sp,
                        });
                    }
                }
            }
        }
        MathAtom {
            kind: MathAtomKind::Matrix {
                rows,
                left_delim: None,
                right_delim: None,
            },
            span,
        }
    }

    fn token_to_math_atom(&mut self, tok: Token) -> Option<MathAtom> {
        let span = tok.span;
        if self.is_begin_group_token(&tok) {
            let grp = self.parse_math_braced_group_already_opened();
            return Some(MathAtom {
                kind: MathAtomKind::Group(grp),
                span,
            });
        }
        match tok.kind {
            TokenKind::Char { ch, .. } => {
                let kind = match ch {
                    '+' => MathAtomKind::BinOp("+"),
                    '-' => MathAtomKind::BinOp("\u{2212}"),
                    '*' => MathAtomKind::BinOp("*"),
                    '=' => MathAtomKind::RelOp("="),
                    '<' => MathAtomKind::RelOp("<"),
                    '>' => MathAtomKind::RelOp(">"),
                    ':' => MathAtomKind::RelOp(":"),
                    '(' | '[' | '|' => MathAtomKind::OpenDelim(ch),
                    ')' | ']' => MathAtomKind::CloseDelim(ch),
                    ',' | ';' => MathAtomKind::Punct(ch),
                    '0'..='9' | '.' | '/' | '!' | '\'' => MathAtomKind::RomanChar(ch),
                    _ => MathAtomKind::Ord(ch),
                };
                Some(MathAtom { kind, span })
            }
            TokenKind::ControlSeq(id) => {
                // First check `\mathchardef` (`plain.tex` defines `\alpha`, `\sum`, `\leq`, etc. via `\mathchardef`!)
                match self.eqtb.cs(id) {
                    CsBinding::MathCharDef(mc) => {
                        return Some(MathAtom {
                            kind: decode_knuth_mathchar(mc),
                            span,
                        });
                    }
                    CsBinding::CharDef(c) => {
                        let ch = ((c & 0x7f) as u8) as char;
                        return Some(MathAtom {
                            kind: MathAtomKind::RomanChar(ch),
                            span,
                        });
                    }
                    CsBinding::FontDef(_) => return None,
                    _ => {}
                }

                let name = self.interner.resolve(id).to_string();
                let kind = match name.as_str() {
                    "begin" => {
                        let env = self.read_braced_or_word_text();
                        let et = env.trim();
                        if matches!(et, "aligned" | "gathered" | "array") {
                            let _ = self.try_read_bracket_tokens();
                        }
                        if et == "array" {
                            let _ = self.read_braced_or_word_text();
                        }
                        match et {
                            "pmatrix" => return Some(self.parse_math_matrix("pmatrix", Some('('), Some(')'), span)),
                            "bmatrix" => return Some(self.parse_math_matrix("bmatrix", Some('['), Some(']'), span)),
                            "Bmatrix" => return Some(self.parse_math_matrix("Bmatrix", Some('{'), Some('}'), span)),
                            "vmatrix" => return Some(self.parse_math_matrix("vmatrix", Some('|'), Some('|'), span)),
                            "Vmatrix" => return Some(self.parse_math_matrix("Vmatrix", Some('\u{2016}'), Some('\u{2016}'), span)),
                            "cases" | "dcases" => return Some(self.parse_math_matrix(et, Some('{'), None, span)),
                            other => return Some(self.parse_math_matrix(other, None, None, span)),
                        }
                    }
                    "bra" => {
                        let _ = self.consume_optional_star();
                        let inner = self.parse_math_braced_arg();
                        let mut grp = Vec::with_capacity(inner.len() + 2);
                        grp.push(Self::simple_math_node(MathAtomKind::Symbol("\u{27e8}"), span));
                        grp.extend(inner);
                        grp.push(Self::simple_math_node(MathAtomKind::OpenDelim('|'), span));
                        MathAtomKind::Group(grp)
                    }
                    "ket" => {
                        let _ = self.consume_optional_star();
                        let inner = self.parse_math_braced_arg();
                        let mut grp = Vec::with_capacity(inner.len() + 2);
                        grp.push(Self::simple_math_node(MathAtomKind::OpenDelim('|'), span));
                        grp.extend(inner);
                        grp.push(Self::simple_math_node(MathAtomKind::Symbol("\u{27e9}"), span));
                        MathAtomKind::Group(grp)
                    }
                    "braket" | "ip" | "innerproduct" => {
                        let _ = self.consume_optional_star();
                        let first = self.parse_math_braced_arg();
                        let has_bar = first.iter().any(|n| {
                            matches!(n.nucleus.kind, MathAtomKind::OpenDelim('|') | MathAtomKind::RelOp("|"))
                        });
                        let mut grp = Vec::with_capacity(first.len() + 6);
                        grp.push(Self::simple_math_node(MathAtomKind::Symbol("\u{27e8}"), span));
                        grp.extend(first);
                        if (!has_bar || name != "braket") && self.peek_is_begin_group() {
                            let second = self.parse_math_braced_arg();
                            grp.push(Self::simple_math_node(MathAtomKind::OpenDelim('|'), span));
                            grp.extend(second);
                        }
                        grp.push(Self::simple_math_node(MathAtomKind::Symbol("\u{27e9}"), span));
                        MathAtomKind::Group(grp)
                    }
                    "ketbra" | "dyad" => {
                        let _ = self.consume_optional_star();
                        let a = self.parse_math_braced_arg();
                        let b = if self.peek_is_begin_group() {
                            self.parse_math_braced_arg()
                        } else {
                            a.clone()
                        };
                        let mut grp = Vec::with_capacity(a.len() + b.len() + 4);
                        grp.push(Self::simple_math_node(MathAtomKind::OpenDelim('|'), span));
                        grp.extend(a);
                        grp.push(Self::simple_math_node(MathAtomKind::Symbol("\u{27e9}"), span));
                        grp.push(Self::simple_math_node(MathAtomKind::Symbol("\u{27e8}"), span));
                        grp.extend(b);
                        grp.push(Self::simple_math_node(MathAtomKind::OpenDelim('|'), span));
                        MathAtomKind::Group(grp)
                    }
                    "mel" | "matrixel" => {
                        let _ = self.consume_optional_star();
                        let a = self.parse_math_braced_arg();
                        let op = self.parse_math_braced_arg();
                        let b = self.parse_math_braced_arg();
                        let mut grp = Vec::with_capacity(a.len() + op.len() + b.len() + 4);
                        grp.push(Self::simple_math_node(MathAtomKind::Symbol("\u{27e8}"), span));
                        grp.extend(a);
                        grp.push(Self::simple_math_node(MathAtomKind::OpenDelim('|'), span));
                        grp.extend(op);
                        grp.push(Self::simple_math_node(MathAtomKind::OpenDelim('|'), span));
                        grp.extend(b);
                        grp.push(Self::simple_math_node(MathAtomKind::Symbol("\u{27e9}"), span));
                        MathAtomKind::Group(grp)
                    }
                    "ev" => {
                        let _ = self.consume_optional_star();
                        let inner = self.parse_math_braced_arg();
                        let mut grp = Vec::with_capacity(inner.len() + 2);
                        grp.push(Self::simple_math_node(MathAtomKind::Symbol("\u{27e8}"), span));
                        grp.extend(inner);
                        grp.push(Self::simple_math_node(MathAtomKind::Symbol("\u{27e9}"), span));
                        MathAtomKind::Group(grp)
                    }
                    "abs" => {
                        let _ = self.consume_optional_star();
                        let inner = self.parse_math_braced_arg();
                        let mut grp = Vec::with_capacity(inner.len() + 2);
                        grp.push(Self::simple_math_node(MathAtomKind::OpenDelim('|'), span));
                        grp.extend(inner);
                        grp.push(Self::simple_math_node(MathAtomKind::CloseDelim('|'), span));
                        MathAtomKind::Group(grp)
                    }
                    "norm" => {
                        let _ = self.consume_optional_star();
                        let inner = self.parse_math_braced_arg();
                        let mut grp = Vec::with_capacity(inner.len() + 2);
                        grp.push(Self::simple_math_node(MathAtomKind::Symbol("\u{2016}"), span));
                        grp.extend(inner);
                        grp.push(Self::simple_math_node(MathAtomKind::Symbol("\u{2016}"), span));
                        MathAtomKind::Group(grp)
                    }
                    "dd" => {
                        let ord_opt = self
                            .try_read_bracket_tokens()
                            .map(|t| self.tokens_to_plain_text(&t));
                        let mut grp = vec![Self::simple_math_node(
                            MathAtomKind::Space(Scaled::from_pt_f64(1.6)),
                            span,
                        )];
                        let mut d_node = Self::simple_math_node(MathAtomKind::RomanChar('d'), span);
                        if let Some(ord) = ord_opt {
                            if !ord.trim().is_empty() {
                                d_node.sup = Some(
                                    ord.trim()
                                        .chars()
                                        .map(|c| Self::simple_math_node(MathAtomKind::RomanChar(c), span))
                                        .collect(),
                                );
                            }
                        }
                        grp.push(d_node);
                        if self.peek_is_begin_group() {
                            grp.extend(self.parse_math_braced_arg());
                        }
                        MathAtomKind::Group(grp)
                    }
                    "dv" | "pdv" => {
                        let _ = self.consume_optional_star();
                        let ord_opt = self
                            .try_read_bracket_tokens()
                            .map(|t| self.tokens_to_plain_text(&t));
                        let first = self.parse_math_braced_arg();
                        let (func_nodes, var_nodes) = if self.peek_is_begin_group() {
                            (first, self.parse_math_braced_arg())
                        } else {
                            (Vec::new(), first)
                        };
                        let diff_atom = if name == "pdv" {
                            MathAtomKind::Symbol("\u{2202}")
                        } else {
                            MathAtomKind::RomanChar('d')
                        };
                        let sup_nodes: Option<Vec<MathNode>> = ord_opt
                            .as_deref()
                            .map(|s| s.trim())
                            .filter(|s| !s.is_empty())
                            .map(|s| {
                                s.chars()
                                    .map(|c| Self::simple_math_node(MathAtomKind::RomanChar(c), span))
                                    .collect()
                            });
                        let mut num = Vec::with_capacity(func_nodes.len() + 1);
                        let mut d_top = Self::simple_math_node(diff_atom.clone(), span);
                        d_top.sup = sup_nodes.clone();
                        num.push(d_top);
                        num.extend(func_nodes);

                        let mut den = Vec::with_capacity(var_nodes.len() + 1);
                        den.push(Self::simple_math_node(diff_atom, span));
                        den.extend(var_nodes);
                        if let Some(sup_v) = sup_nodes {
                            if let Some(last_den) = den.last_mut() {
                                last_den.sup = Some(sup_v);
                            }
                        }
                        MathAtomKind::Frac {
                            num,
                            den,
                            has_rule: true,
                            left_delim: None,
                            right_delim: None,
                        }
                    }
                    "Call" => {
                        let fn_name = self.read_braced_or_word_text();
                        let args = self.parse_math_braced_arg();
                        let mut grp = Vec::with_capacity(args.len() + 3);
                        grp.push(Self::simple_math_node(
                            MathAtomKind::OperatorName(fn_name.trim().to_string()),
                            span,
                        ));
                        grp.push(Self::simple_math_node(MathAtomKind::OpenDelim('('), span));
                        grp.extend(args);
                        grp.push(Self::simple_math_node(MathAtomKind::CloseDelim(')'), span));
                        MathAtomKind::Group(grp)
                    }
                    "num" => {
                        let _ = self.try_read_bracket_tokens();
                        let v_toks = self.read_macro_arg();
                        let v_str = self.tokens_to_plain_text(&v_toks);
                        Self::build_si_number_math_atom(&v_str, span)
                    }
                    "si" | "unit" => {
                        let _ = self.try_read_bracket_tokens();
                        let u_toks = self.read_macro_arg();
                        MathAtomKind::Text(self.format_si_unit_tokens(&u_toks))
                    }
                    "SI" | "qty" => {
                        let _ = self.try_read_bracket_tokens();
                        let v_toks = self.read_macro_arg();
                        let u_toks = self.read_macro_arg();
                        let v_s = Self::format_si_number(&self.tokens_to_plain_text(&v_toks));
                        let u_s = self.format_si_unit_tokens(&u_toks);
                        MathAtomKind::Text(if u_s.is_empty() {
                            v_s
                        } else if u_s == "%" || u_s == "\u{00b0}" {
                            format!("{v_s}{u_s}")
                        } else {
                            format!("{v_s} {u_s}")
                        })
                    }
                    "ang" => {
                        let _ = self.try_read_bracket_tokens();
                        let a_toks = self.read_macro_arg();
                        MathAtomKind::Text(Self::format_si_angle(&self.tokens_to_plain_text(&a_toks)))
                    }
                    "substack" => {
                        return Some(self.parse_substack_atom(span));
                    }
                    "overset" => {
                        let top = self.parse_math_braced_arg();
                        let base = self.parse_math_braced_arg();
                        MathAtomKind::Frac {
                            num: top,
                            den: base,
                            has_rule: false,
                            left_delim: None,
                            right_delim: None,
                        }
                    }
                    "underset" => {
                        let bot = self.parse_math_braced_arg();
                        let base = self.parse_math_braced_arg();
                        MathAtomKind::Frac {
                            num: base,
                            den: bot,
                            has_rule: false,
                            left_delim: None,
                            right_delim: None,
                        }
                    }
                    "underbrace" | "overbrace" => {
                        MathAtomKind::Group(self.parse_math_braced_arg())
                    }
                    "pmod" => {
                        let arg = self.read_braced_or_word_text();
                        MathAtomKind::Text(format!(" (mod {})", arg.trim()))
                    }
                    "bmod" => MathAtomKind::OperatorName("mod".into()),
                    "not" => {
                        if let Some(nt) = self.next_expanded_token() {
                            if let TokenKind::ControlSeq(nid) = nt.kind {
                                let nn = self.interner.resolve(nid);
                                let neg = match nn {
                                    "in" => "\u{2209}",
                                    "equiv" => "\u{2262}",
                                    "subset" => "\u{2284}",
                                    "subseteq" => "\u{2288}",
                                    _ => "\u{2260}",
                                };
                                return Some(MathAtom {
                                    kind: MathAtomKind::RelOp(neg),
                                    span,
                                });
                            }
                        }
                        MathAtomKind::RelOp("\u{2260}")
                    }
                    "nonumber" | "notag" => return None,
                    "tag" => {
                        let _ = self.consume_optional_star();
                        let _ = self.read_braced_or_word_text();
                        return None;
                    }
                    "frac" | "dfrac" | "tfrac" => {
                        let num = self.parse_math_braced_arg();
                        let den = self.parse_math_braced_arg();
                        MathAtomKind::Frac {
                            num,
                            den,
                            has_rule: true,
                            left_delim: None,
                            right_delim: None,
                        }
                    }
                    "binom" | "dbinom" | "tbinom" => {
                        let num = self.parse_math_braced_arg();
                        let den = self.parse_math_braced_arg();
                        MathAtomKind::Frac {
                            num,
                            den,
                            has_rule: false,
                            left_delim: Some('('),
                            right_delim: Some(')'),
                        }
                    }
                    "sqrt" => {
                        let _ = self.try_read_bracket_tokens();
                        let radicand = self.parse_math_braced_arg();
                        MathAtomKind::Sqrt { radicand }
                    }
                    "radical" => {
                        let _code = self.read_integer();
                        let radicand = self.parse_math_braced_arg();
                        MathAtomKind::Sqrt { radicand }
                    }
                    "mathchar" => {
                        let mc = self.read_integer() as u16;
                        decode_knuth_mathchar(mc)
                    }
                    "delimiter" => {
                        let dc = self.read_integer();
                        let small_slot = ((dc >> 12) & 0xff) as u8;
                        let ch = if (0x21..=0x7e).contains(&small_slot) {
                            small_slot as char
                        } else {
                            '|'
                        };
                        MathAtomKind::OpenDelim(ch)
                    }
                    "mathaccent" => {
                        let ac = self.read_integer();
                        let slot = (ac & 0xff) as u8;
                        let ak = match slot {
                            0x13 => MathAccentKind::Acute,
                            0x12 => MathAccentKind::Grave,
                            0x7F => MathAccentKind::Ddot,
                            0x7E | 0x65 => MathAccentKind::Tilde,
                            0x16 => MathAccentKind::Bar,
                            0x5F => MathAccentKind::Dot,
                            _ => MathAccentKind::Hat,
                        };
                        MathAtomKind::Accent {
                            kind: ak,
                            base: self.parse_math_braced_arg(),
                        }
                    }
                    "hat" | "widehat" => MathAtomKind::Accent {
                        kind: MathAccentKind::Hat,
                        base: self.parse_math_braced_arg(),
                    },
                    "tilde" | "widetilde" => MathAtomKind::Accent {
                        kind: MathAccentKind::Tilde,
                        base: self.parse_math_braced_arg(),
                    },
                    "bar" | "overline" => MathAtomKind::Accent {
                        kind: MathAccentKind::Bar,
                        base: self.parse_math_braced_arg(),
                    },
                    "vec" => MathAtomKind::Accent {
                        kind: MathAccentKind::Vec,
                        base: self.parse_math_braced_arg(),
                    },
                    "dot" => MathAtomKind::Accent {
                        kind: MathAccentKind::Dot,
                        base: self.parse_math_braced_arg(),
                    },
                    "ddot" => MathAtomKind::Accent {
                        kind: MathAccentKind::Ddot,
                        base: self.parse_math_braced_arg(),
                    },
                    "mathbf" | "boldsymbol" | "bm" | "bf" => MathAtomKind::Styled {
                        style: FontStyle::Bold,
                        inner: self.parse_math_braced_arg(),
                    },
                    "mathrm" | "operatorname" => {
                        let txt = self.read_braced_or_word_text();
                        MathAtomKind::OperatorName(txt)
                    }
                    "mathop" | "mathbin" | "mathrel" | "mathopen" | "mathclose" | "mathpunct"
                    | "mathord" | "mathinner" | "vcenter" | "underline" => {
                        MathAtomKind::Group(self.parse_math_braced_arg())
                    }
                    "limits" | "nolimits" | "displaystyle" | "textstyle" | "scriptstyle"
                    | "scriptscriptstyle" | "relax" => return None,
                    "mathchoice" => {
                        let d = self.parse_math_braced_arg();
                        let _t = self.parse_math_braced_arg();
                        let _s = self.parse_math_braced_arg();
                        let _ss = self.parse_math_braced_arg();
                        MathAtomKind::Group(d)
                    }
                    "mskip" | "mkern" | "kern" | "hskip" => {
                        let g = self.read_stream_glue();
                        MathAtomKind::Space(g.width)
                    }
                    "mathbb" | "mathcal" | "mathfrak" | "mathscr" | "mathsf" => MathAtomKind::Styled {
                        style: FontStyle::Bold,
                        inner: self.parse_math_braced_arg(),
                    },
                    "mathit" => MathAtomKind::Styled {
                        style: FontStyle::Italic,
                        inner: self.parse_math_braced_arg(),
                    },
                    "mathtt" => MathAtomKind::Styled {
                        style: FontStyle::Typewriter,
                        inner: self.parse_math_braced_arg(),
                    },
                    "text" | "mbox" | "textrm" | "textup" | "textnormal" | "hbox" => {
                        let txt = self.read_braced_or_word_text();
                        MathAtomKind::Text(txt)
                    }
                    "label" => {
                        let key = self.read_braced_or_word_text();
                        let eq_no = self.eqtb.count(CountReg::EQUATION_NO).max(1);
                        self.labels.insert(key.trim().to_string(), eq_no.to_string());
                        return None;
                    }
                    "left" | "right" | "bigl" | "bigr" | "Bigl" | "Bigr" | "biggl" | "biggr" | "middle" => {
                        let is_left = matches!(name.as_str(), "left" | "bigl" | "Bigl" | "biggl");
                        let Some(d_tok) = self.next_expanded_token() else {
                            return None;
                        };
                        match d_tok.kind {
                            TokenKind::Char { ch: '.', .. } => return None,
                            TokenKind::Char { ch, .. } => {
                                if is_left {
                                    MathAtomKind::OpenDelim(ch)
                                } else {
                                    MathAtomKind::CloseDelim(ch)
                                }
                            }
                            TokenKind::ControlSeq(did) => {
                                let dn = self.interner.resolve(did);
                                match dn {
                                    "{" | "lbrace" => MathAtomKind::OpenDelim('{'),
                                    "}" | "rbrace" => MathAtomKind::CloseDelim('}'),
                                    "|" | "Vert" | "lVert" | "rVert" => MathAtomKind::Symbol("\u{2016}"),
                                    "lvert" | "rvert" => MathAtomKind::OpenDelim('|'),
                                    "langle" => MathAtomKind::Symbol("\u{27e8}"),
                                    "rangle" => MathAtomKind::Symbol("\u{27e9}"),
                                    "lfloor" => MathAtomKind::Symbol("\u{230a}"),
                                    "rfloor" => MathAtomKind::Symbol("\u{230b}"),
                                    "lceil" => MathAtomKind::Symbol("\u{2308}"),
                                    "rceil" => MathAtomKind::Symbol("\u{2309}"),
                                    _ => return None,
                                }
                            }
                            _ => return None,
                        }
                    }
                    "sum" => MathAtomKind::BigOp("\u{2211}"),
                    "prod" => MathAtomKind::BigOp("\u{220f}"),
                    "coprod" => MathAtomKind::BigOp("\u{2210}"),
                    "int" | "oint" | "iint" | "iiint" => MathAtomKind::BigOp("\u{222b}"),
                    "bigcup" => MathAtomKind::BigOp("\u{22c3}"),
                    "bigcap" => MathAtomKind::BigOp("\u{22c2}"),
                    "bigoplus" => MathAtomKind::BigOp("\u{2a01}"),
                    "bigotimes" => MathAtomKind::BigOp("\u{2a02}"),
                    "bigvee" => MathAtomKind::BigOp("\u{22c1}"),
                    "bigwedge" => MathAtomKind::BigOp("\u{22c0}"),
                    "bigsqcup" => MathAtomKind::BigOp("\u{2a06}"),
                    "lim" => MathAtomKind::OperatorName("lim".into()),
                    "limsup" => MathAtomKind::OperatorName("lim sup".into()),
                    "liminf" => MathAtomKind::OperatorName("lim inf".into()),
                    "sup" => MathAtomKind::OperatorName("sup".into()),
                    "inf" => MathAtomKind::OperatorName("inf".into()),
                    "max" => MathAtomKind::OperatorName("max".into()),
                    "min" => MathAtomKind::OperatorName("min".into()),
                    "arg" => MathAtomKind::OperatorName("arg".into()),
                    "argmin" => MathAtomKind::OperatorName("arg min".into()),
                    "argmax" => MathAtomKind::OperatorName("arg max".into()),
                    "log" => MathAtomKind::OperatorName("log".into()),
                    "ln" => MathAtomKind::OperatorName("ln".into()),
                    "exp" => MathAtomKind::OperatorName("exp".into()),
                    "sin" => MathAtomKind::OperatorName("sin".into()),
                    "cos" => MathAtomKind::OperatorName("cos".into()),
                    "tan" => MathAtomKind::OperatorName("tan".into()),
                    "det" => MathAtomKind::OperatorName("det".into()),
                    "dim" => MathAtomKind::OperatorName("dim".into()),
                    "ker" => MathAtomKind::OperatorName("ker".into()),
                    "hom" => MathAtomKind::OperatorName("hom".into()),
                    "deg" => MathAtomKind::OperatorName("deg".into()),
                    "gcd" => MathAtomKind::OperatorName("gcd".into()),
                    "Pr" => MathAtomKind::OperatorName("Pr".into()),
                    "alpha" => MathAtomKind::Symbol("\u{03b1}"),
                    "beta" => MathAtomKind::Symbol("\u{03b2}"),
                    "gamma" => MathAtomKind::Symbol("\u{03b3}"),
                    "delta" => MathAtomKind::Symbol("\u{03b4}"),
                    "epsilon" | "varepsilon" => MathAtomKind::Symbol("\u{03b5}"),
                    "zeta" => MathAtomKind::Symbol("\u{03b6}"),
                    "eta" => MathAtomKind::Symbol("\u{03b7}"),
                    "theta" | "vartheta" => MathAtomKind::Symbol("\u{03b8}"),
                    "iota" => MathAtomKind::Symbol("\u{03b9}"),
                    "kappa" => MathAtomKind::Symbol("\u{03ba}"),
                    "lambda" => MathAtomKind::Symbol("\u{03bb}"),
                    "mu" => MathAtomKind::Symbol("\u{03bc}"),
                    "nu" => MathAtomKind::Symbol("\u{03bd}"),
                    "xi" => MathAtomKind::Symbol("\u{03be}"),
                    "pi" | "varpi" => MathAtomKind::Symbol("\u{03c0}"),
                    "rho" | "varrho" => MathAtomKind::Symbol("\u{03c1}"),
                    "sigma" | "varsigma" => MathAtomKind::Symbol("\u{03c3}"),
                    "tau" => MathAtomKind::Symbol("\u{03c4}"),
                    "upsilon" => MathAtomKind::Symbol("\u{03c5}"),
                    "phi" | "varphi" => MathAtomKind::Symbol("\u{03c6}"),
                    "chi" => MathAtomKind::Symbol("\u{03c7}"),
                    "psi" => MathAtomKind::Symbol("\u{03c8}"),
                    "omega" => MathAtomKind::Symbol("\u{03c9}"),
                    "Gamma" => MathAtomKind::Symbol("\u{0393}"),
                    "Delta" => MathAtomKind::Symbol("\u{0394}"),
                    "Theta" => MathAtomKind::Symbol("\u{0398}"),
                    "Lambda" => MathAtomKind::Symbol("\u{039b}"),
                    "Xi" => MathAtomKind::Symbol("\u{039e}"),
                    "Pi" => MathAtomKind::Symbol("\u{03a0}"),
                    "Sigma" => MathAtomKind::Symbol("\u{03a3}"),
                    "Upsilon" => MathAtomKind::Symbol("\u{03a5}"),
                    "Phi" => MathAtomKind::Symbol("\u{03a6}"),
                    "Psi" => MathAtomKind::Symbol("\u{03a8}"),
                    "Omega" => MathAtomKind::Symbol("\u{03a9}"),
                    "leq" | "le" | "leqslant" => MathAtomKind::RelOp("\u{2264}"),
                    "geq" | "ge" | "geqslant" => MathAtomKind::RelOp("\u{2265}"),
                    "ll" => MathAtomKind::RelOp("\u{226a}"),
                    "gg" => MathAtomKind::RelOp("\u{226b}"),
                    "lesssim" => MathAtomKind::RelOp("\u{2272}"),
                    "gtrsim" => MathAtomKind::RelOp("\u{2273}"),
                    "prec" => MathAtomKind::RelOp("\u{227a}"),
                    "succ" => MathAtomKind::RelOp("\u{227b}"),
                    "preceq" => MathAtomKind::RelOp("\u{2aaf}"),
                    "succeq" => MathAtomKind::RelOp("\u{2ab0}"),
                    "neq" | "ne" => MathAtomKind::RelOp("\u{2260}"),
                    "approx" => MathAtomKind::RelOp("\u{2248}"),
                    "sim" => MathAtomKind::RelOp("\u{223c}"),
                    "simeq" => MathAtomKind::RelOp("\u{2243}"),
                    "cong" => MathAtomKind::RelOp("\u{2245}"),
                    "equiv" => MathAtomKind::RelOp("\u{2261}"),
                    "coloneqq" | "coloneq" => MathAtomKind::RelOp(":="),
                    "eqqcolon" => MathAtomKind::RelOp("=:"),
                    "triangleq" => MathAtomKind::RelOp("\u{225c}"),
                    "propto" => MathAtomKind::RelOp("\u{221d}"),
                    "in" => MathAtomKind::RelOp("\u{2208}"),
                    "ni" => MathAtomKind::RelOp("\u{220b}"),
                    "notin" => MathAtomKind::RelOp("\u{2209}"),
                    "subset" => MathAtomKind::RelOp("\u{2282}"),
                    "supset" => MathAtomKind::RelOp("\u{2283}"),
                    "subseteq" => MathAtomKind::RelOp("\u{2286}"),
                    "supseteq" => MathAtomKind::RelOp("\u{2287}"),
                    "subsetneq" => MathAtomKind::RelOp("\u{228a}"),
                    "supsetneq" => MathAtomKind::RelOp("\u{228b}"),
                    "vdash" => MathAtomKind::RelOp("\u{22a2}"),
                    "models" => MathAtomKind::RelOp("\u{22a8}"),
                    "perp" => MathAtomKind::RelOp("\u{22a5}"),
                    "parallel" => MathAtomKind::RelOp("\u{2225}"),
                    "mid" => MathAtomKind::RelOp("|"),
                    "nmid" => MathAtomKind::RelOp("\u{2224}"),
                    "rightarrow" | "to" | "longrightarrow" => MathAtomKind::RelOp("\u{2192}"),
                    "leftarrow" | "gets" | "longleftarrow" => MathAtomKind::RelOp("\u{2190}"),
                    "leftrightarrow" | "longleftrightarrow" => MathAtomKind::RelOp("\u{2194}"),
                    "hookrightarrow" => MathAtomKind::RelOp("\u{21aa}"),
                    "twoheadrightarrow" => MathAtomKind::RelOp("\u{21a0}"),
                    "Rightarrow" | "implies" | "Longrightarrow" => MathAtomKind::RelOp("\u{21d2}"),
                    "Leftarrow" | "impliedby" | "Longleftarrow" => MathAtomKind::RelOp("\u{21d0}"),
                    "Leftrightarrow" | "iff" | "Longleftrightarrow" => MathAtomKind::RelOp("\u{21d4}"),
                    "mapsto" | "longmapsto" => MathAtomKind::RelOp("\u{21a6}"),
                    "cdot" => MathAtomKind::BinOp("\u{22c5}"),
                    "cdots" | "dots" | "ldots" | "vdots" | "ddots" => MathAtomKind::Symbol("\u{2026}"),
                    "times" => MathAtomKind::BinOp("\u{00d7}"),
                    "div" => MathAtomKind::BinOp("\u{00f7}"),
                    "pm" => MathAtomKind::BinOp("\u{00b1}"),
                    "mp" => MathAtomKind::BinOp("\u{2213}"),
                    "oplus" => MathAtomKind::BinOp("\u{2295}"),
                    "ominus" => MathAtomKind::BinOp("\u{2296}"),
                    "otimes" => MathAtomKind::BinOp("\u{2297}"),
                    "circ" => MathAtomKind::BinOp("\u{2218}"),
                    "bullet" => MathAtomKind::BinOp("\u{2022}"),
                    "star" | "ast" => MathAtomKind::BinOp("\u{2217}"),
                    "setminus" | "smallsetminus" | "backslash" => MathAtomKind::BinOp("\u{2216}"),
                    "cup" => MathAtomKind::BinOp("\u{222a}"),
                    "cap" => MathAtomKind::BinOp("\u{2229}"),
                    "sqcup" => MathAtomKind::BinOp("\u{2294}"),
                    "sqcap" => MathAtomKind::BinOp("\u{2293}"),
                    "wedge" | "land" => MathAtomKind::BinOp("\u{2227}"),
                    "vee" | "lor" => MathAtomKind::BinOp("\u{2228}"),
                    "neg" | "lnot" => MathAtomKind::Symbol("\u{00ac}"),
                    "top" => MathAtomKind::Symbol("\u{22a4}"),
                    "bot" => MathAtomKind::Symbol("\u{22a5}"),
                    "infty" => MathAtomKind::Symbol("\u{221e}"),
                    "partial" => MathAtomKind::Symbol("\u{2202}"),
                    "nabla" => MathAtomKind::Symbol("\u{2207}"),
                    "forall" => MathAtomKind::Symbol("\u{2200}"),
                    "exists" => MathAtomKind::Symbol("\u{2203}"),
                    "emptyset" | "varnothing" => MathAtomKind::Symbol("\u{2205}"),
                    "aleph" => MathAtomKind::Symbol("\u{2135}"),
                    "Re" => MathAtomKind::Symbol("\u{211c}"),
                    "Im" => MathAtomKind::Symbol("\u{2111}"),
                    "wp" => MathAtomKind::Symbol("\u{2118}"),
                    "ell" => MathAtomKind::Symbol("\u{2113}"),
                    "hbar" => MathAtomKind::Symbol("\u{210f}"),
                    "triangle" => MathAtomKind::Symbol("\u{25b3}"),
                    "square" | "Box" => MathAtomKind::Symbol("\u{25a1}"),
                    "blacksquare" => MathAtomKind::Symbol("\u{25a0}"),
                    "langle" => MathAtomKind::Symbol("\u{27e8}"),
                    "rangle" => MathAtomKind::Symbol("\u{27e9}"),
                    "lfloor" => MathAtomKind::Symbol("\u{230a}"),
                    "rfloor" => MathAtomKind::Symbol("\u{230b}"),
                    "lceil" => MathAtomKind::Symbol("\u{2308}"),
                    "rceil" => MathAtomKind::Symbol("\u{2309}"),
                    "lvert" | "rvert" => MathAtomKind::OpenDelim('|'),
                    "lVert" | "rVert" | "Vert" => MathAtomKind::Symbol("\u{2016}"),
                    "quad" => MathAtomKind::Space(Scaled::from_pt_int(10)),
                    "qquad" => MathAtomKind::Space(Scaled::from_pt_int(20)),
                    "," => MathAtomKind::Space(Scaled::from_pt_f64(1.7)),
                    ":" => MathAtomKind::Space(Scaled::from_pt_f64(2.2)),
                    ";" => MathAtomKind::Space(Scaled::from_pt_f64(2.8)),
                    "!" => MathAtomKind::Space(Scaled::from_pt_f64(-1.7)),
                    "{" | "lbrace" => MathAtomKind::OpenDelim('{'),
                    "}" | "rbrace" => MathAtomKind::CloseDelim('}'),
                    "|" => MathAtomKind::Symbol("\u{2016}"),
                    _ => {
                        if matches!(self.eqtb.cs(id), CsBinding::Undefined) {
                            self.report(
                                Severity::Error,
                                span,
                                format!("Undefined control sequence \\{name}"),
                            );
                            return None;
                        }
                        MathAtomKind::OperatorName(name)
                    }
                };
                Some(MathAtom { kind, span })
            }
            TokenKind::ParamSlot(_) => None,
        }
    }

    /// Execute VM forward until the next `StomachCommand` is produced (or EOF).
    pub fn next_stomach_command(&mut self) -> Option<StomachCommand> {
        loop {
            let tok = self.next_expanded_token()?;
            let span = tok.span;

            match tok.kind {
                TokenKind::Char { ch, cat } => match cat {
                    CatCode::BeginGroup => {
                        self.open_group();
                    }
                    CatCode::EndGroup => {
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
                                self.push_tokens(vec![peek]);
                            }
                        }
                        if is_display {
                            self.in_hmode_hint = false;
                            let rows = self.parse_math_list(MathDelimiterEnd::DoubleDollar);
                            let (safe_offset, line) = self.current_safe_main_cursor();
                            return Some(StomachCommand::DisplayMath {
                                rows,
                                equation_number: None,
                                font_size: self.eqtb.font().size_sp,
                                color_rgba: self.eqtb.color_rgba(),
                                span,
                                safe_offset,
                                line,
                            });
                        } else {
                            self.in_hmode_hint = true;
                            let rows = self.parse_math_list(MathDelimiterEnd::SingleDollar);
                            let nodes = rows.into_iter().next().unwrap_or_default();
                            return Some(StomachCommand::InlineMath {
                                nodes,
                                font_size: self.eqtb.font().size_sp,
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
                    CsBinding::CountDef(idx) => {
                        let global = self.take_global_flag();
                        self.consume_optional_equals();
                        let val = self.read_integer();
                        self.eqtb.set_count(idx as usize, val, global);
                        self.flush_after_assignment();
                    }
                    CsBinding::DimenDef(idx) => {
                        let global = self.take_global_flag();
                        self.consume_optional_equals();
                        let val = self.read_stream_dimen();
                        self.eqtb.set_dimen(idx as usize, val, global);
                        self.flush_after_assignment();
                    }
                    CsBinding::SkipDef(idx) => {
                        let global = self.take_global_flag();
                        self.consume_optional_equals();
                        let val = self.read_stream_glue();
                        self.eqtb.set_skip(idx as usize, val, global);
                        self.flush_after_assignment();
                    }
                    CsBinding::MuskipDef(idx) => {
                        let global = self.take_global_flag();
                        self.consume_optional_equals();
                        let val = self.read_stream_glue();
                        self.eqtb.set_muskip(idx as usize, val, global);
                        self.flush_after_assignment();
                    }
                    CsBinding::ToksDef(idx) => {
                        let global = self.take_global_flag();
                        self.consume_optional_equals();
                        let body = self.read_general_box_group();
                        self.eqtb.set_toks(idx as usize, Some(Arc::new(body)), global);
                        self.flush_after_assignment();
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
                    CsBinding::MathCharDef(mc) => {
                        let atom = MathAtom {
                            kind: decode_knuth_mathchar(mc),
                            span,
                        };
                        self.in_hmode_hint = true;
                        return Some(StomachCommand::InlineMath {
                            nodes: vec![MathNode {
                                nucleus: atom,
                                sup: None,
                                sub: None,
                                span,
                            }],
                            font_size: self.eqtb.font().size_sp,
                            color_rgba: self.eqtb.color_rgba(),
                            span,
                        });
                    }
                    CsBinding::LetChar(ch, cat) => match cat {
                        CatCode::BeginGroup => self.open_group(),
                        CatCode::EndGroup => self.close_group(),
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
                        let mdef = self.macros.get(mid).clone();
                        let repl = self.instantiate_macro(&mdef, span);
                        self.push_tokens(repl);
                    }
                },
                TokenKind::ParamSlot(_) => {}
            }
        }
    }

    fn dispatch_primitive(
        &mut self,
        prim: PrimId,
        cs_id: CsId,
        span: SourceSpan,
    ) -> Option<StomachCommand> {
        match prim {
            PrimId::Par => {
                self.in_hmode_hint = false;
                let (safe_offset, line) = self.current_safe_main_cursor();
                Some(StomachCommand::EndParagraph {
                    span,
                    safe_offset,
                    line,
                })
            }
            PrimId::Long => {
                self.pending_long = true;
                None
            }
            PrimId::Outer => {
                self.pending_outer = true;
                None
            }
            PrimId::Protected => {
                self.pending_protected = true;
                None
            }
            PrimId::Global => {
                self.pending_global = true;
                None
            }
            PrimId::Immediate => None,
            PrimId::Def => {
                self.handle_def(false, false);
                None
            }
            PrimId::Gdef => {
                self.handle_def(true, false);
                None
            }
            PrimId::Edef => {
                self.handle_def(false, true);
                None
            }
            PrimId::Xdef => {
                self.handle_def(true, true);
                None
            }
            PrimId::NewCommand => {
                self.handle_newcommand(0);
                None
            }
            PrimId::RenewCommand => {
                self.handle_newcommand(1);
                None
            }
            PrimId::ProvideCommand => {
                self.handle_newcommand(2);
                None
            }
            PrimId::Let => {
                let global = self.take_global_flag();
                let mut target = None;
                while let Some(lhs) = self.next_raw_token() {
                    if matches!(
                        lhs.kind,
                        TokenKind::Char {
                            cat: CatCode::Space,
                            ..
                        }
                    ) {
                        continue;
                    }
                    target = self.token_to_definable_cs(lhs);
                    break;
                }
                if let Some(target_id) = target {
                    // Optional `=` + at most one optional space
                    let mut saw_eq = false;
                    while let Some(rhs) = self.next_raw_token() {
                        match rhs.kind {
                            TokenKind::Char {
                                cat: CatCode::Space,
                                ..
                            } if !saw_eq => continue,
                            TokenKind::Char { ch: '=', .. } if !saw_eq => {
                                saw_eq = true;
                                // Optional single space after `=`
                                if let Some(after_eq) = self.next_raw_token() {
                                    if !matches!(
                                        after_eq.kind,
                                        TokenKind::Char {
                                            cat: CatCode::Space,
                                            ..
                                        }
                                    ) {
                                        self.assign_let_target(target_id, after_eq, global);
                                        break;
                                    }
                                }
                                continue;
                            }
                            _ => {
                                self.assign_let_target(target_id, rhs, global);
                                break;
                            }
                        }
                    }
                }
                self.flush_after_assignment();
                None
            }
            PrimId::FutureLet => {
                let global = self.take_global_flag();
                let Some(lhs) = self.next_raw_token() else {
                    return None;
                };
                let Some(mid_tok) = self.next_raw_token() else {
                    return None;
                };
                let peek_opt = self.next_raw_token();
                if let (Some(target_id), Some(peek_tok)) =
                    (self.token_to_definable_cs(lhs), peek_opt)
                {
                    self.assign_let_target(target_id, peek_tok, global);
                    self.flush_after_assignment();
                    self.push_tokens(vec![mid_tok, peek_tok]);
                } else {
                    self.push_tokens(vec![mid_tok]);
                }
                None
            }
            PrimId::AfterAssignment => {
                self.after_assignment = self.next_raw_token();
                None
            }
            PrimId::AfterGroup => {
                if let Some(tok) = self.next_raw_token() {
                    self.eqtb.push_aftergroup(tok);
                }
                None
            }
            PrimId::CharDef
            | PrimId::MathCharDef
            | PrimId::CountDef
            | PrimId::DimenDef
            | PrimId::SkipDef
            | PrimId::MuskipDef
            | PrimId::ToksDef => {
                let global = self.take_global_flag();
                let mut target = None;
                while let Some(tok) = self.next_raw_token() {
                    if matches!(
                        tok.kind,
                        TokenKind::Char {
                            cat: CatCode::Space,
                            ..
                        }
                    ) {
                        continue;
                    }
                    target = self.token_to_definable_cs(tok);
                    break;
                }
                self.consume_optional_equals();
                let num = self.read_integer().clamp(0, 0xffff) as u16;
                let reg_idx = num.min((CountReg::USER_LIMIT - 1) as u16);
                if let Some(id) = target {
                    let b = match prim {
                        PrimId::CharDef => CsBinding::CharDef(num),
                        PrimId::MathCharDef => CsBinding::MathCharDef(num),
                        PrimId::CountDef => CsBinding::CountDef(reg_idx),
                        PrimId::DimenDef => CsBinding::DimenDef(reg_idx),
                        PrimId::SkipDef => CsBinding::SkipDef(reg_idx),
                        PrimId::MuskipDef => CsBinding::MuskipDef(reg_idx),
                        _ => CsBinding::ToksDef(reg_idx),
                    };
                    self.eqtb.set_cs(id, b, global);
                }
                self.flush_after_assignment();
                None
            }
            PrimId::Catcode
            | PrimId::Mathcode
            | PrimId::Delcode
            | PrimId::Sfcode
            | PrimId::Lccode
            | PrimId::Uccode => {
                let global = self.take_global_flag();
                let ch_idx = self.read_integer().clamp(0, 255) as usize;
                self.consume_optional_equals();
                let val = self.read_integer();
                match prim {
                    PrimId::Catcode => {
                        if let Some(cat) = CatCode::from_u8(val.clamp(0, 15) as u8) {
                            self.eqtb.set_catcode((ch_idx as u8) as char, cat, global);
                        }
                    }
                    PrimId::Mathcode => self.eqtb.set_code(CodeTable::MathCode, ch_idx, val, global),
                    PrimId::Delcode => self.eqtb.set_code(CodeTable::DelCode, ch_idx, val, global),
                    PrimId::Sfcode => self.eqtb.set_code(CodeTable::SfCode, ch_idx, val, global),
                    PrimId::Lccode => self.eqtb.set_code(CodeTable::LcCode, ch_idx, val, global),
                    PrimId::Uccode => self.eqtb.set_code(CodeTable::UcCode, ch_idx, val, global),
                    _ => {}
                }
                self.flush_after_assignment();
                None
            }
            PrimId::LpCode | PrimId::RpCode | PrimId::EfCode => {
                let global = self.take_global_flag();
                let _fk = self.read_font_ident();
                let ch_idx = self.read_integer().clamp(0, 255) as usize;
                self.consume_optional_equals();
                let val = self.read_integer();
                let tbl = match prim {
                    PrimId::LpCode => MicrotypeTable::LpCode,
                    PrimId::RpCode => MicrotypeTable::RpCode,
                    _ => MicrotypeTable::EfCode,
                };
                self.eqtb.set_microtype_code(tbl, ch_idx, val, global);
                self.flush_after_assignment();
                None
            }
            PrimId::PdfFontExpand => {
                let global = self.take_global_flag();
                let _fk = self.read_font_ident();
                let stretch = self.read_integer().clamp(0, 500);
                let shrink = self.read_integer().clamp(0, 500);
                let step = self.read_integer().clamp(1, 100);
                let _ = self.try_consume_keyword("autoexpand");
                self.eqtb
                    .set_count(CountReg::FONT_EXPAND_STRETCH, stretch, global);
                self.eqtb
                    .set_count(CountReg::FONT_EXPAND_SHRINK, shrink, global);
                self.eqtb
                    .set_count(CountReg::FONT_EXPAND_STEP, step, global);
                self.flush_after_assignment();
                None
            }
            PrimId::Uppercase | PrimId::Lowercase => {
                let table = if prim == PrimId::Uppercase {
                    CodeTable::UcCode
                } else {
                    CodeTable::LcCode
                };
                let mut grp = self.read_general_box_group();
                for tok in &mut grp {
                    if let TokenKind::Char { ch, cat } = tok.kind {
                        if (ch as u32) < 256 {
                            let mapped = self.eqtb.code(table, ch as usize);
                            if (1..=255).contains(&mapped) {
                                tok.kind = TokenKind::Char {
                                    ch: (mapped as u8) as char,
                                    cat,
                                };
                            }
                        }
                    }
                }
                self.push_tokens(grp);
                None
            }
            PrimId::Font => {
                let global = self.take_global_flag();
                let mut target_cs = None;
                while let Some(tok) = self.next_raw_token() {
                    if matches!(
                        tok.kind,
                        TokenKind::Char {
                            cat: CatCode::Space,
                            ..
                        }
                    ) {
                        continue;
                    }
                    target_cs = self.token_to_definable_cs(tok);
                    break;
                }
                self.consume_optional_equals();
                let tfm_name = self.read_input_filename();
                let mut at_size_opt = None;
                let mut scaled_opt = None;
                if self.try_consume_keyword("at") {
                    at_size_opt = Some(self.read_stream_dimen());
                } else if self.try_consume_keyword("scaled") {
                    scaled_opt = Some(self.read_integer());
                }
                let (slot, _) =
                    self.fonts
                        .declare_font(&tfm_name, at_size_opt, scaled_opt, self.vfs);
                if let Some(id) = target_cs {
                    self.eqtb.set_cs(id, CsBinding::FontDef(slot), global);
                }
                self.flush_after_assignment();
                None
            }
            PrimId::SkewChar => {
                let _ = self.take_global_flag();
                let fk = self.read_font_ident();
                self.consume_optional_equals();
                let sk = self.read_integer();
                self.fonts.set_skewchar(fk.tfm_id, sk);
                self.flush_after_assignment();
                None
            }
            PrimId::HyphenChar => {
                let _ = self.take_global_flag();
                let _fk = self.read_font_ident();
                self.consume_optional_equals();
                let _hc = self.read_integer();
                self.flush_after_assignment();
                None
            }
            PrimId::FontDimen => {
                let _ = self.take_global_flag();
                let _param = self.read_integer();
                let _fk = self.read_font_ident();
                self.consume_optional_equals();
                let _val = self.read_stream_dimen();
                self.flush_after_assignment();
                None
            }
            PrimId::TextFont | PrimId::ScriptFont | PrimId::ScriptScriptFont => {
                let global = self.take_global_flag();
                let tier = match prim {
                    PrimId::ScriptFont => 1,
                    PrimId::ScriptScriptFont => 2,
                    _ => 0,
                };
                let fam = self.read_integer().clamp(0, 15) as usize;
                self.consume_optional_equals();
                let fk = self.read_font_ident();
                self.eqtb.set_math_fam_font(tier, fam, fk.tfm_id, global);
                self.flush_after_assignment();
                None
            }
            PrimId::Relax | PrimId::NullFont | PrimId::NoexpandMarker => None,
            PrimId::IgnoreSpaces => {
                while let Some(tok) = self.next_expanded_token() {
                    if !matches!(
                        tok.kind,
                        TokenKind::Char {
                            cat: CatCode::Space,
                            ..
                        }
                    ) {
                        self.push_tokens(vec![tok]);
                        break;
                    }
                }
                None
            }
            PrimId::BeginGroup => {
                self.open_group();
                None
            }
            PrimId::EndGroup => {
                self.close_group();
                None
            }
            PrimId::Vspace => {
                let star = self.consume_optional_star();
                let arg = self.read_braced_or_word_text();
                let glue = self.parse_glue_from_str(&arg);
                self.eqtb.set_skip(SkipReg::LAST_SKIP, glue, false);
                let (safe_offset, line) = self.current_safe_main_cursor();
                Some(StomachCommand::VSkip {
                    glue,
                    star,
                    span,
                    safe_offset,
                    line,
                })
            }
            PrimId::Vskip => {
                let glue = self.read_stream_glue();
                self.in_hmode_hint = false;
                self.eqtb.set_skip(SkipReg::LAST_SKIP, glue, false);
                let (safe_offset, line) = self.current_safe_main_cursor();
                Some(StomachCommand::VSkip {
                    glue,
                    star: false,
                    span,
                    safe_offset,
                    line,
                })
            }
            PrimId::SmallSkip | PrimId::MedSkip | PrimId::BigSkip => {
                let pt = match prim {
                    PrimId::SmallSkip => 3.0,
                    PrimId::MedSkip => 6.0,
                    _ => 12.0,
                };
                let glue = GlueSpec::new(
                    Scaled::from_pt_f64(pt),
                    Scaled::from_pt_f64(pt / 3.0),
                    Scaled::from_pt_f64(pt / 3.0),
                );
                self.eqtb.set_skip(SkipReg::LAST_SKIP, glue, false);
                let (safe_offset, line) = self.current_safe_main_cursor();
                Some(StomachCommand::VSkip {
                    glue,
                    star: false,
                    span,
                    safe_offset,
                    line,
                })
            }
            PrimId::Vfil | PrimId::Vss => {
                let (safe_offset, line) = self.current_safe_main_cursor();
                Some(StomachCommand::VSkip {
                    glue: GlueSpec::hfil(),
                    star: false,
                    span,
                    safe_offset,
                    line,
                })
            }
            PrimId::Vfill => {
                let (safe_offset, line) = self.current_safe_main_cursor();
                Some(StomachCommand::VSkip {
                    glue: GlueSpec::hfill(),
                    star: false,
                    span,
                    safe_offset,
                    line,
                })
            }
            PrimId::VfilNeg | PrimId::HfilNeg | PrimId::Unskip | PrimId::Unkern => None,
            PrimId::Hspace => {
                let _ = self.consume_optional_star();
                let arg = self.read_braced_or_word_text();
                let glue = self.parse_glue_from_str(&arg);
                self.in_hmode_hint = true;
                Some(StomachCommand::HSkip { glue, span })
            }
            PrimId::Hskip | PrimId::Mskip => {
                let glue = self.read_stream_glue();
                self.in_hmode_hint = true;
                Some(StomachCommand::HSkip { glue, span })
            }
            PrimId::Kern | PrimId::Mkern => {
                let d = self.read_stream_dimen();
                if self.in_hmode_hint {
                    Some(StomachCommand::HKern { width: d })
                } else {
                    let (safe_offset, line) = self.current_safe_main_cursor();
                    Some(StomachCommand::VSkip {
                        glue: GlueSpec::fixed(d),
                        star: true,
                        span,
                        safe_offset,
                        line,
                    })
                }
            }
            PrimId::Penalty => {
                let p = self.read_integer();
                if self.in_hmode_hint {
                    Some(StomachCommand::HPenalty { penalty: p })
                } else if p <= -10_000 {
                    let (safe_offset, line) = self.current_safe_main_cursor();
                    Some(StomachCommand::NewPage {
                        clear_page: false,
                        safe_offset,
                        line,
                    })
                } else {
                    let (safe_offset, line) = self.current_safe_main_cursor();
                    Some(StomachCommand::VPenalty {
                        penalty: p,
                        safe_offset,
                        line,
                    })
                }
            }
            PrimId::Hfil | PrimId::Hss => Some(StomachCommand::HSkip {
                glue: GlueSpec::hfil(),
                span,
            }),
            PrimId::Hfill => Some(StomachCommand::HSkip {
                glue: GlueSpec::hfill(),
                span,
            }),
            PrimId::Quad => {
                let q = self.fonts.em_quad(self.eqtb.font());
                Some(StomachCommand::HSkip {
                    glue: GlueSpec::fixed(q),
                    span,
                })
            }
            PrimId::Qquad => {
                let q = self.fonts.em_quad(self.eqtb.font());
                Some(StomachCommand::HSkip {
                    glue: GlueSpec::fixed(q + q),
                    span,
                })
            }
            PrimId::ThinSpace | PrimId::ItalicCorr => Some(StomachCommand::HSkip {
                glue: GlueSpec::fixed(Scaled::from_pt_f64(1.6667)),
                span,
            }),
            PrimId::MedSpace => Some(StomachCommand::HSkip {
                glue: GlueSpec::fixed(Scaled::from_pt_f64(2.2222)),
                span,
            }),
            PrimId::NegThinSpace => Some(StomachCommand::HSkip {
                glue: GlueSpec::fixed(Scaled::from_pt_f64(-1.6667)),
                span,
            }),
            PrimId::LineBreak => {
                let _ = self.consume_optional_star();
                let extra_vspace = if let Some(opt) = self.try_read_bracket_tokens() {
                    let txt = self.tokens_to_plain_text(&opt);
                    self.parse_dimen_from_str(&txt)
                } else {
                    Scaled::ZERO
                };
                Some(StomachCommand::ForceLineBreak { extra_vspace, span })
            }
            PrimId::NewPage => {
                self.in_hmode_hint = false;
                let clear_page = self.interner.resolve(cs_id) == "clearpage";
                let (safe_offset, line) = self.current_safe_main_cursor();
                Some(StomachCommand::NewPage {
                    clear_page,
                    safe_offset,
                    line,
                })
            }
            PrimId::NoIndent => {
                self.in_hmode_hint = true;
                Some(StomachCommand::NoIndent)
            }
            PrimId::Indent => {
                self.in_hmode_hint = true;
                None
            }
            PrimId::Hrule | PrimId::Vrule => {
                let name = self.interner.resolve(cs_id).to_string();
                let is_booktabs = matches!(name.as_str(), "toprule" | "midrule" | "bottomrule" | "hline");
                if is_booktabs {
                    let (h, before, after) = match name.as_str() {
                        "toprule" | "bottomrule" => (
                            Scaled::from_pt_f64(0.8),
                            Scaled::from_pt_f64(3.0),
                            Scaled::from_pt_f64(3.0),
                        ),
                        "midrule" => (
                            Scaled::from_pt_f64(0.5),
                            Scaled::from_pt_f64(2.5),
                            Scaled::from_pt_f64(2.5),
                        ),
                        _ => (
                            Scaled::from_pt_f64(0.4),
                            Scaled::from_pt_f64(2.0),
                            Scaled::from_pt_f64(2.0),
                        ),
                    };
                    self.in_hmode_hint = false;
                    return Some(StomachCommand::HRule {
                        height: h,
                        width_opt: None,
                        vspace_before: before,
                        vspace_after: after,
                        span,
                    });
                }

                // Parse optional TeX82 `width <dimen>`, `height <dimen>`, `depth <dimen>` in any order!
                let (w_opt, h_opt, d_opt) = self.read_rule_dimensions();
                if prim == PrimId::Vrule {
                    self.in_hmode_hint = true;
                    Some(StomachCommand::InlineRule {
                        width: w_opt.unwrap_or_else(|| Scaled::from_pt_f64(0.4)),
                        height: h_opt.unwrap_or_else(|| Scaled::from_pt_f64(8.0)),
                        depth: d_opt.unwrap_or_else(|| Scaled::from_pt_f64(2.0)),
                        color_rgba: self.eqtb.color_rgba(),
                        span,
                    })
                } else {
                    self.in_hmode_hint = false;
                    Some(StomachCommand::HRule {
                        height: h_opt.unwrap_or_else(|| Scaled::from_pt_f64(0.4))
                            + d_opt.unwrap_or(Scaled::ZERO),
                        width_opt: w_opt,
                        vspace_before: Scaled::from_pt_f64(1.0),
                        vspace_after: Scaled::from_pt_f64(1.0),
                        span,
                    })
                }
            }
            PrimId::Leaders => {
                // Consume box or rule spec + glue (`\leaders\hrule\hfill`)
                let _ = self.next_expanded_token();
                let g = self.read_stream_glue();
                Some(StomachCommand::HSkip { glue: g, span })
            }
            PrimId::SetBox => {
                let global = self.take_global_flag();
                let idx = self.read_integer().clamp(0, 4095) as usize;
                self.consume_optional_equals();
                let box_data = self.read_constructed_box();
                self.eqtb.set_box_reg(idx, box_data, global);
                self.flush_after_assignment();
                None
            }
            PrimId::Hbox | PrimId::Vbox | PrimId::Vtop | PrimId::Vcenter => {
                let was_vmode = !self.in_hmode_hint && prim == PrimId::Hbox;
                if let Some(b) = self.parse_explicit_box(prim != PrimId::Hbox) {
                    if !b.tokens.is_empty() {
                        if was_vmode {
                            let noind = self.interner.intern("noindent");
                            let lbrace = Token::new(
                                TokenKind::Char {
                                    ch: '{',
                                    cat: CatCode::BeginGroup,
                                },
                                span,
                            );
                            let rbrace = Token::new(
                                TokenKind::Char {
                                    ch: '}',
                                    cat: CatCode::EndGroup,
                                },
                                span,
                            );
                            let mut wrapped = Vec::with_capacity(b.tokens.len() + 4);
                            wrapped.push(Token::new(TokenKind::ControlSeq(noind), span));
                            wrapped.push(lbrace);
                            wrapped.extend(b.tokens);
                            wrapped.push(rbrace);
                            wrapped.push(Token::new(TokenKind::ControlSeq(self.par_cs), span));
                            self.push_tokens(wrapped);
                        } else {
                            self.push_tokens(b.tokens);
                        }
                    }
                }
                None
            }
            PrimId::BoxUse | PrimId::CopyBox | PrimId::Unhbox | PrimId::Unhcopy
            | PrimId::Unvbox | PrimId::Unvcopy => {
                let idx = self.read_integer().clamp(0, 4095) as usize;
                let clear = matches!(prim, PrimId::BoxUse | PrimId::Unhbox | PrimId::Unvbox);
                let data = self.eqtb.box_reg(idx).cloned();
                if clear {
                    self.eqtb.set_box_reg(idx, None, false);
                }
                if matches!(prim, PrimId::Unhbox | PrimId::Unhcopy) {
                    self.in_hmode_hint = true;
                }
                if let Some(b) = data {
                    if !b.tokens.is_empty() {
                        self.push_tokens(b.tokens.clone());
                    }
                }
                None
            }
            PrimId::LastBox => None,
            PrimId::Wd | PrimId::Ht | PrimId::Dp => {
                let global = self.take_global_flag();
                let idx = self.read_integer().clamp(0, 4095) as usize;
                self.consume_optional_equals();
                let val = self.read_stream_dimen();
                let mut cur = self
                    .eqtb
                    .box_reg(idx)
                    .map(|a| (**a).clone())
                    .unwrap_or(BoxRegData {
                        is_vbox: false,
                        width: Scaled::ZERO,
                        height: Scaled::ZERO,
                        depth: Scaled::ZERO,
                        tokens: Vec::new(),
                        plain_text: String::new(),
                    });
                match prim {
                    PrimId::Wd => cur.width = val,
                    PrimId::Ht => cur.height = val,
                    _ => cur.depth = val,
                }
                self.eqtb.set_box_reg(idx, Some(Arc::new(cur)), global);
                self.flush_after_assignment();
                None
            }
            PrimId::Raise | PrimId::Lower | PrimId::MoveLeft | PrimId::MoveRight => {
                let _shift = self.read_stream_dimen();
                if let Some(b) = self.read_constructed_box() {
                    self.push_tokens(b.tokens.clone());
                }
                None
            }
            PrimId::CharPrim => {
                let code = self.read_integer().clamp(0, 255) as u8;
                let ch = decode_cmr_slot_to_unicode(code);
                self.in_hmode_hint = true;
                Some(StomachCommand::Char {
                    ch,
                    font: self.eqtb.font(),
                    color_rgba: self.eqtb.color_rgba(),
                    span,
                })
            }
            PrimId::Accent => {
                let acc_code = self.read_integer();
                let base_toks = self.read_macro_arg();
                let base_str = self.tokens_to_plain_text(&base_toks);
                let combined = apply_tex_accent(acc_code, base_str.chars().next().unwrap_or(' '));
                self.in_hmode_hint = true;
                Some(StomachCommand::Char {
                    ch: combined,
                    font: self.eqtb.font(),
                    color_rgba: self.eqtb.color_rgba(),
                    span,
                })
            }
            PrimId::Discretionary => {
                let _pre = self.read_general_box_group();
                let _post = self.read_general_box_group();
                let nobrk = self.read_general_box_group();
                self.push_tokens(nobrk);
                None
            }
            PrimId::Halign => {
                if self.try_consume_keyword("to") || self.try_consume_keyword("spread") {
                    let _ = self.read_stream_dimen();
                }
                self.in_hmode_hint = false;
                let (col_aligns, rows) = self.parse_halign_body();
                let (safe_offset, line) = self.current_safe_main_cursor();
                Some(StomachCommand::AlignmentTable {
                    col_aligns,
                    rows,
                    centered: false,
                    span,
                    safe_offset,
                    line,
                })
            }
            PrimId::Cr | PrimId::Crcr | PrimId::Noalign | PrimId::Omit | PrimId::Span => None,
            PrimId::Insert => {
                let ins_num = self.read_integer();
                let txt = self.capture_dynamic_insert_text();
                if ins_num == 254 && !txt.is_empty() {
                    return Some(StomachCommand::Footnote {
                        marker: String::new(),
                        inline_superscript: false,
                        text: txt,
                        font_size: Scaled::from_pt_f64(8.0),
                        span,
                    });
                }
                None
            }
            PrimId::Footnote => {
                let _ = self.try_read_bracket_tokens();
                let txt = self.read_braced_or_word_text();
                let n = self.eqtb.count(CountReg::FOOTNOTE_NO) + 1;
                self.eqtb.set_count(CountReg::FOOTNOTE_NO, n, true);
                self.in_hmode_hint = true;
                Some(StomachCommand::Footnote {
                    marker: n.to_string(),
                    inline_superscript: true,
                    text: txt,
                    font_size: Scaled::from_pt_f64(8.0),
                    span,
                })
            }
            PrimId::Shipout => {
                let _ = self.read_constructed_box();
                None
            }
            PrimId::Patterns => {
                let grp = self.read_general_box_group();
                let txt = self.tokens_to_plain_text(&grp);
                for pat in txt.split_whitespace() {
                    self.hyphenation.insert_pattern(pat);
                }
                None
            }
            PrimId::Hyphenation => {
                let grp = self.read_general_box_group();
                let txt = self.tokens_to_plain_text(&grp);
                for exc in txt.split_whitespace() {
                    self.hyphenation.insert_exception(exc);
                }
                None
            }
            PrimId::Special => {
                let _ = self.read_expanded_general_string();
                None
            }
            PrimId::Message => {
                let text = self.read_expanded_general_string();
                self.transcript.message(&text);
                None
            }
            PrimId::ErrMessage => {
                let text = self.read_expanded_general_string();
                self.report(Severity::Error, span, text);
                None
            }
            PrimId::FlushBottom | PrimId::RaggedBottom => {
                let v = i32::from(prim == PrimId::FlushBottom);
                let global = core::mem::take(&mut self.pending_global);
                self.eqtb.set_count(CountReg::FLUSH_BOTTOM, v, global);
                None
            }
            PrimId::TypeOut => {
                // LaTeX `\typeout`: `\immediate\write` to an unopened stream (terminal and log).
                let raw = self.read_general_box_group();
                let exp = self.expand_token_vec(raw);
                let written = self.tokens_to_write_string(&exp);
                self.transcript.write_line(Selector::TermAndLog, &written);
                None
            }
            PrimId::Write => {
                let stream = self.read_integer();
                let raw = self.read_general_box_group();
                let exp = self.expand_token_vec(raw);
                let written = self.tokens_to_write_string(&exp);
                let open_file = if (0..=15).contains(&stream) {
                    self.open_out[stream as usize].clone()
                } else {
                    None
                };
                if let Some(fname) = open_file {
                    let entry = self.scratch_files.entry(fname).or_default();
                    for ln in written.split('\n') {
                        entry.push(ln.to_string());
                    }
                    if written.ends_with('\n') && entry.last().map_or(false, |s| s.is_empty()) {
                        entry.pop();
                    }
                } else {
                    // TeX §1370: negative streams go to the log only; streams above 15 and
                    // unopened streams go to the terminal and the log.
                    let sel = if stream < 0 {
                        Selector::LogOnly
                    } else {
                        Selector::TermAndLog
                    };
                    self.transcript.write_line(sel, &written);
                }
                None
            }
            PrimId::Read | PrimId::ReadLine => {
                let global = self.take_global_flag();
                let stream = self.read_integer();
                let _ = self.try_consume_keyword("to");
                let mut target_cs = None;
                while let Some(tok) = self.next_raw_token() {
                    if matches!(
                        tok.kind,
                        TokenKind::Char {
                            cat: CatCode::Space,
                            ..
                        }
                    ) {
                        continue;
                    }
                    target_cs = self.token_to_definable_cs(tok);
                    break;
                }
                let line_str = if (0..=15).contains(&stream) {
                    if let Some((lines, cur)) = &mut self.open_in[stream as usize] {
                        if *cur < lines.len() {
                            let s = lines[*cur].clone();
                            *cur += 1;
                            Some(s)
                        } else {
                            None
                        }
                    } else {
                        None
                    }
                } else {
                    None
                };
                if let Some(cs_target) = target_cs {
                    let body = self.tokenize_read_line(
                        line_str.as_deref(),
                        prim == PrimId::ReadLine,
                        span,
                    );
                    let mid = self.macros.alloc(MacroDef {
                        name: cs_target,
                        param_count: 0,
                        prefix_tokens: Vec::new(),
                        param_delimiters: Vec::new(),
                        optional_default: None,
                        long: false,
                        outer: false,
                        protected: false,
                        body,
                    });
                    self.eqtb.set_cs(cs_target, CsBinding::Macro(mid), global);
                }
                self.flush_after_assignment();
                None
            }
            PrimId::OpenIn => {
                let stream = self.read_integer();
                self.consume_optional_equals();
                let fname = self.read_input_filename();
                if (0..=15).contains(&stream) {
                    if let Some(bytes) = self.lookup_virtual_or_vfs_bytes(&fname) {
                        let text = String::from_utf8_lossy(&bytes);
                        let lines: Vec<String> = text.lines().map(|l| l.to_string()).collect();
                        self.open_in[stream as usize] = Some((lines, 0));
                    } else {
                        self.open_in[stream as usize] = None;
                    }
                }
                None
            }
            PrimId::OpenOut => {
                let stream = self.read_integer();
                self.consume_optional_equals();
                let fname = self.read_input_filename();
                if (0..=15).contains(&stream) {
                    let norm = Self::normalize_scratch_filename(&fname).to_string();
                    self.scratch_files.insert(norm.clone(), Vec::new());
                    self.open_out[stream as usize] = Some(norm);
                }
                None
            }
            PrimId::CloseIn => {
                let stream = self.read_integer();
                if (0..=15).contains(&stream) {
                    self.open_in[stream as usize] = None;
                }
                None
            }
            PrimId::CloseOut => {
                let stream = self.read_integer();
                if (0..=15).contains(&stream) {
                    self.open_out[stream as usize] = None;
                }
                None
            }
            PrimId::EndJob | PrimId::Dump => Some(StomachCommand::EndDocument),
            PrimId::DocumentClass => {
                let mut want_twocol = false;
                let mut twoside_opt: Option<bool> = None;
                if let Some(opts) = self.try_read_bracket_tokens() {
                    let opt_str = self.tokens_to_plain_text(&opts);
                    if opt_str.contains("oneside") {
                        twoside_opt = Some(false);
                    } else if opt_str.contains("twoside") {
                        twoside_opt = Some(true);
                    }
                    if opt_str.contains("12pt") {
                        self.base_font_pt = 12.0;
                    } else if opt_str.contains("11pt") {
                        self.base_font_pt = 11.0;
                    } else if opt_str.contains("9pt") {
                        self.base_font_pt = 9.0;
                    }
                    if opt_str.contains("twocolumn") {
                        want_twocol = true;
                    }
                    if opt_str.contains("letterpaper") {
                        self.eqtb
                            .set_dimen(DimenReg::PDF_PAGE_WIDTH, Scaled::from_pt_f64(614.295), true);
                        self.eqtb.set_dimen(
                            DimenReg::PDF_PAGE_HEIGHT,
                            Scaled::from_pt_f64(794.96999),
                            true,
                        );
                    } else if opt_str.contains("a4paper") {
                        self.eqtb
                            .set_dimen(DimenReg::PDF_PAGE_WIDTH, Scaled::from_pt_f64(597.50787), true);
                        self.eqtb.set_dimen(
                            DimenReg::PDF_PAGE_HEIGHT,
                            Scaled::from_pt_f64(845.04684),
                            true,
                        );
                    }
                }
                let class_name = self.read_braced_or_word_text();
                let cls_lower = class_name.trim().to_ascii_lowercase();
                if !matches!(
                    cls_lower.as_str(),
                    "article" | "ieeetran" | "acmart" | "revtex4-2" | "revtex4" | "sigconf"
                ) {
                    self.report(
                        Severity::Warning,
                        span,
                        format!(
                            "Document class `{}' is not supported by the built-in LaTeX layer; using article",
                            class_name.trim()
                        ),
                    );
                }
                if matches!(
                    cls_lower.as_str(),
                    "ieeetran" | "acmart" | "revtex4-2" | "revtex4" | "sigconf"
                ) {
                    want_twocol = true;
                    if cls_lower == "ieeetran" {
                        self.fonts.activate_times_virtual_fonts(self.vfs);
                    }
                }
                self.set_scaled_font_size(1.0);

                let conference = matches!(
                    cls_lower.as_str(),
                    "ieeetran" | "acmart" | "revtex4-2" | "revtex4" | "sigconf"
                );
                if conference && want_twocol {
                    self.apply_conference_twocolumn_geometry();
                    return Some(StomachCommand::SetColumns {
                        columns: 2,
                        spanning_header: false,
                    });
                }
                let twoside = twoside_opt.unwrap_or(cls_lower == "book");
                self.apply_standard_class_geometry(want_twocol, twoside);
                if want_twocol {
                    return Some(StomachCommand::SetColumns {
                        columns: 2,
                        spanning_header: false,
                    });
                }
                None
            }
            PrimId::UsePackage => {
                let opts = self.try_read_bracket_tokens();
                let pkg = self.read_braced_or_word_text();
                let mut switched_twocol = false;
                for single_pkg in pkg.split(',').map(|p| p.trim()) {
                    if !single_pkg.is_empty() && !Self::is_emulated_package(single_pkg) {
                        self.report(
                            Severity::Warning,
                            span,
                            format!(
                                "Package `{single_pkg}' is not supported by the built-in LaTeX layer; ignored"
                            ),
                        );
                    }
                    if matches!(single_pkg, "times" | "mathptmx" | "newtxtext" | "ptm") {
                        self.fonts.activate_times_virtual_fonts(self.vfs);
                    }
                    if matches!(single_pkg, "hyperref" | "cleveref" | "url") {
                        self.hyperref_cfg.enabled = true;
                        if let Some(ref opt_toks) = opts {
                            let opt_s = self.tokens_to_plain_text(opt_toks);
                            self.apply_hypersetup_str(&opt_s);
                        }
                    }
                    if single_pkg.starts_with("neurips") {
                        self.fonts.activate_times_virtual_fonts(self.vfs);
                        let pw = self.eqtb.dimen(DimenReg::PDF_PAGE_WIDTH);
                        let ph = self.eqtb.dimen(DimenReg::PDF_PAGE_HEIGHT);
                        let tw = Scaled::from_pt_f64(397.48); // 5.5in
                        let h_off = Scaled::from_sp((pw.sp() - tw.sp()) / 2);
                        let v_off = Scaled::from_pt_f64(72.27);
                        self.eqtb.set_dimen(DimenReg::HOFFSET, h_off, true);
                        self.eqtb.set_dimen(DimenReg::VOFFSET, v_off, true);
                        self.eqtb.set_dimen(DimenReg::HSIZE, tw, true);
                        self.eqtb.set_dimen(DimenReg::FULL_TEXTWIDTH, tw, true);
                        self.eqtb.set_dimen(DimenReg::VSIZE, ph - v_off - v_off, true);
                    } else if single_pkg.starts_with("icml")
                        || single_pkg.starts_with("cvpr")
                        || single_pkg.starts_with("acl")
                        || single_pkg.starts_with("emnlp")
                    {
                        self.fonts.activate_times_virtual_fonts(self.vfs);
                        self.apply_conference_twocolumn_geometry();
                        switched_twocol = true;
                    }
                    if single_pkg == "microtype" {
                        self.eqtb.set_count(CountReg::PDF_PROTRUDE_CHARS, 2, true);
                        self.eqtb.set_count(CountReg::PDF_ADJUST_SPACING, 2, true);
                        self.eqtb.set_count(CountReg::FONT_EXPAND_STRETCH, 20, true);
                        self.eqtb.set_count(CountReg::FONT_EXPAND_SHRINK, 20, true);
                        self.eqtb.set_count(CountReg::FONT_EXPAND_STEP, 5, true);
                        let mut factor = 1000;
                        if let Some(ref opt_toks) = opts {
                            let opt_s = self.tokens_to_plain_text(opt_toks);
                            factor = self.apply_microtype_options(&opt_s, true);
                        }
                        if self.eqtb.count(CountReg::PDF_PROTRUDE_CHARS) > 0 {
                            self.eqtb.seed_default_microtype_protrusion(factor, true);
                        }
                    }
                    if single_pkg == "geometry" {
                        if let Some(ref opt_toks) = opts {
                            let opt_s = self.tokens_to_plain_text(opt_toks);
                            for kv in opt_s.split(',') {
                                if let Some((k, v)) = kv.split_once('=') {
                                    if k.trim() == "margin" {
                                        let m = self.parse_dimen_from_str(v);
                                        let pw = self.eqtb.dimen(DimenReg::PDF_PAGE_WIDTH);
                                        let ph = self.eqtb.dimen(DimenReg::PDF_PAGE_HEIGHT);
                                        let full_tw = pw - m - m;
                                        self.eqtb.set_dimen(DimenReg::HOFFSET, m, true);
                                        self.eqtb.set_dimen(DimenReg::VOFFSET, m, true);
                                        self.eqtb.set_dimen(DimenReg::FULL_TEXTWIDTH, full_tw, true);
                                        if self.eqtb.count(CountReg::COLUMN_COUNT) >= 2 {
                                            let sep = self.eqtb.dimen(DimenReg::COLUMN_SEP);
                                            self.eqtb.set_dimen(
                                                DimenReg::HSIZE,
                                                Scaled::from_sp((full_tw.sp() - sep.sp()) / 2),
                                                true,
                                            );
                                        } else {
                                            self.eqtb.set_dimen(DimenReg::HSIZE, full_tw, true);
                                        }
                                        self.eqtb.set_dimen(DimenReg::VSIZE, ph - m - m, true);
                                    }
                                }
                            }
                        }
                    }
                }
                if switched_twocol {
                    return Some(StomachCommand::SetColumns {
                        columns: 2,
                        spanning_header: false,
                    });
                }
                None
            }
            PrimId::Title => {
                self.title_text = self.read_braced_or_word_text();
                None
            }
            PrimId::Author => {
                self.author_text = self.read_braced_or_word_text();
                None
            }
            PrimId::Date => {
                self.date_text = self.read_braced_or_word_text();
                None
            }
            PrimId::MakeTitle => Some(StomachCommand::MakeTitle {
                title: self.title_text.clone(),
                author: self.author_text.clone(),
                date: self.date_text.clone(),
                span,
            }),
            PrimId::Section
            | PrimId::Subsection
            | PrimId::Subsubsection
            | PrimId::ParagraphHeading => {
                self.in_hmode_hint = false;
                let star = self.consume_optional_star();
                let _ = self.try_read_bracket_tokens();
                let title = self.read_braced_or_word_text();
                let in_appendix = self.eqtb.count(CountReg::APPENDIX_MODE) > 0;
                let fmt_sec_no = |n: i32| -> String {
                    if in_appendix && n >= 1 {
                        (((b'A' + (((n - 1).clamp(0, 25)) as u8)) as char)).to_string()
                    } else {
                        format!("{n}")
                    }
                };
                let ref_kind = if in_appendix { "Appendix" } else { "Section" };
                let (level, number) = match prim {
                    PrimId::Section => {
                        let num = if star {
                            None
                        } else {
                            let n = self.eqtb.count(CountReg::SECTION_NO) + 1;
                            self.eqtb.set_count(CountReg::SECTION_NO, n, true);
                            self.eqtb.set_count(CountReg::SUBSECTION_NO, 0, true);
                            self.eqtb.set_count(CountReg::SUBSUBSECTION_NO, 0, true);
                            // Reset any custom `\newtheorem{...}{...}[section]` counters
                            let within_regs: Vec<usize> = self
                                .theorem_defs
                                .values()
                                .filter(|d| d.within_section)
                                .map(|d| d.counter_reg)
                                .collect();
                            for reg in within_regs {
                                self.eqtb.set_count(reg, 0, true);
                            }
                            let s = fmt_sec_no(n);
                            self.last_ref_value = s.clone();
                            self.last_ref_kind = String::from(ref_kind);
                            Some(s)
                        };
                        (1, num)
                    }
                    PrimId::Subsection => {
                        let num = if star {
                            None
                        } else {
                            let sec = fmt_sec_no(self.eqtb.count(CountReg::SECTION_NO).max(1));
                            let sub = self.eqtb.count(CountReg::SUBSECTION_NO) + 1;
                            self.eqtb.set_count(CountReg::SUBSECTION_NO, sub, true);
                            self.eqtb.set_count(CountReg::SUBSUBSECTION_NO, 0, true);
                            let s = format!("{sec}.{sub}");
                            self.last_ref_value = s.clone();
                            self.last_ref_kind = String::from(ref_kind);
                            Some(s)
                        };
                        (2, num)
                    }
                    PrimId::Subsubsection => {
                        let num = if star {
                            None
                        } else {
                            let sec = fmt_sec_no(self.eqtb.count(CountReg::SECTION_NO).max(1));
                            let sub = self.eqtb.count(CountReg::SUBSECTION_NO);
                            let ssub = self.eqtb.count(CountReg::SUBSUBSECTION_NO) + 1;
                            self.eqtb.set_count(CountReg::SUBSUBSECTION_NO, ssub, true);
                            let s = format!("{sec}.{sub}.{ssub}");
                            self.last_ref_value = s.clone();
                            self.last_ref_kind = String::from(ref_kind);
                            Some(s)
                        };
                        (3, num)
                    }
                    _ => (3, None),
                };
                let (safe_offset, line) = self.current_safe_main_cursor();
                Some(StomachCommand::SectionHeading {
                    level,
                    number,
                    title,
                    span,
                    safe_offset,
                    line,
                })
            }
            PrimId::BeginEnv => {
                let env = self.read_braced_or_word_text().trim().to_string();
                if let Some(spec) = self.theorem_defs.get(&env).cloned() {
                    let opt_note = self
                        .try_read_bracket_tokens()
                        .map(|t| self.tokens_to_plain_text(&t));
                    self.open_group();
                    let num_part = if spec.numbered {
                        let n = self.eqtb.count(spec.counter_reg) + 1;
                        self.eqtb.set_count(spec.counter_reg, n, true);
                        let formatted = if spec.within_section {
                            let sec = self.eqtb.count(CountReg::SECTION_NO).max(1);
                            format!("{sec}.{n}")
                        } else {
                            format!("{n}")
                        };
                        self.last_ref_value = formatted.clone();
                        self.last_ref_kind = spec.title.clone();
                        Some(formatted)
                    } else {
                        None
                    };
                    let base_hdr = match num_part {
                        Some(ref num_s) => format!("{} {num_s}", spec.title),
                        None => spec.title.clone(),
                    };
                    let header = match opt_note {
                        Some(note) if !note.is_empty() => format!("{base_hdr} ({note})."),
                        _ => format!("{base_hdr}."),
                    };
                    if spec.italic_body {
                        let fk = self.apply_font_style_transform(FontStyle::Italic);
                        self.eqtb.set_font(fk, false);
                    }
                    self.env_stack.push(env);
                    return Some(StomachCommand::BeginTheoremLike {
                        header,
                        italic_body: spec.italic_body,
                        span,
                    });
                }

                match env.as_str() {
                    "document" => {
                        let (safe_offset, line) = self.current_safe_main_cursor();
                        return Some(StomachCommand::BeginDocument { safe_offset, line });
                    }
                    "abstract" => {
                        self.open_group();
                        self.env_stack.push(env);
                        return Some(StomachCommand::BeginAbstract { span });
                    }
                    "tabular" | "tabular*" => {
                        if env == "tabular*" {
                            let _ = self.read_braced_or_word_text();
                        }
                        let _ = self.try_read_bracket_tokens();
                        let col_spec = self.read_braced_or_word_text();
                        let (col_aligns, rows) = self.parse_latex_tabular(&col_spec);
                        let (safe_offset, line) = self.current_safe_main_cursor();
                        return Some(StomachCommand::AlignmentTable {
                            col_aligns,
                            rows,
                            centered: true,
                            span,
                            safe_offset,
                            line,
                        });
                    }
                    "equation" | "equation*" | "align" | "align*" | "gather" | "gather*"
                    | "multline" | "multline*" | "flalign" | "flalign*" | "eqnarray"
                    | "eqnarray*" | "alignat" | "alignat*" => {
                        if env.starts_with("alignat") {
                            let _ = self.read_braced_or_word_text();
                        }
                        self.in_hmode_hint = false;
                        let numbered = !env.ends_with('*');
                        let eq_num = if numbered {
                            let n = self.eqtb.count(CountReg::EQUATION_NO) + 1;
                            self.eqtb.set_count(CountReg::EQUATION_NO, n, true);
                            let s = format!("{n}");
                            self.last_ref_value = s.clone();
                            self.last_ref_kind = String::from("Equation");
                            Some(s)
                        } else {
                            None
                        };
                        let rows = self.parse_math_list(MathDelimiterEnd::EndEnv(env));
                        let (safe_offset, line) = self.current_safe_main_cursor();
                        return Some(StomachCommand::DisplayMath {
                            rows,
                            equation_number: eq_num,
                            font_size: self.eqtb.font().size_sp,
                            color_rgba: self.eqtb.color_rgba(),
                            span,
                            safe_offset,
                            line,
                        });
                    }
                    "theorem" | "lemma" | "proposition" | "corollary" | "definition" | "remark" => {
                        let opt_note = self
                            .try_read_bracket_tokens()
                            .map(|t| self.tokens_to_plain_text(&t));
                        self.open_group();
                        let n = self.eqtb.count(CountReg::THEOREM_NO) + 1;
                        self.eqtb.set_count(CountReg::THEOREM_NO, n, true);
                        self.last_ref_value = n.to_string();
                        let cap_name = {
                            let mut c = env.chars();
                            match c.next() {
                                Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
                                None => env.clone(),
                            }
                        };
                        let header = match opt_note {
                            Some(note) if !note.is_empty() => format!("{cap_name} {n} ({note})."),
                            _ => format!("{cap_name} {n}."),
                        };
                        let italic_body = !matches!(env.as_str(), "definition" | "remark");
                        if italic_body {
                            let fk = self.apply_font_style_transform(FontStyle::Italic);
                            self.eqtb.set_font(fk, false);
                        }
                        self.env_stack.push(env);
                        return Some(StomachCommand::BeginTheoremLike {
                            header,
                            italic_body,
                            span,
                        });
                    }
                    "proof" => {
                        let opt_note = self
                            .try_read_bracket_tokens()
                            .map(|t| self.tokens_to_plain_text(&t));
                        self.open_group();
                        let header = opt_note
                            .filter(|s| !s.is_empty())
                            .map(|s| format!("{s}."))
                            .unwrap_or_else(|| "Proof.".into());
                        self.env_stack.push(env);
                        return Some(StomachCommand::BeginTheoremLike {
                            header,
                            italic_body: false,
                            span,
                        });
                    }
                    "itemize" | "enumerate" => {
                        self.open_group();
                        let depth = self.eqtb.count(CountReg::ITEM_DEPTH) + 1;
                        self.eqtb.set_count(CountReg::ITEM_DEPTH, depth, false);
                        if env == "enumerate" {
                            self.eqtb.set_count(CountReg::ENUM_I, 0, false);
                        }
                        self.env_stack.push(env);
                        return None;
                    }
                    "center" => {
                        self.open_group();
                        self.env_stack.push(env);
                        return Some(StomachCommand::SetCentering(true));
                    }
                    "tikzpicture" => {
                        let pic_opts = self
                            .try_read_bracket_tokens()
                            .map(|t| self.tokens_to_serialized_tex(&t));
                        let body_str = self.read_raw_tikz_env_body();
                        return Some(self.build_tikz_stomach_command(
                            pic_opts.as_deref(),
                            &body_str,
                            span,
                        ));
                    }
                    "subfigure" | "subtable" | "minipage" => {
                        let _ = self.try_read_bracket_tokens();
                        let w_toks = self.read_macro_arg();
                        let w_str = self.tokens_to_serialized_tex(&w_toks);
                        let sub_w = self.parse_dimen_from_str(&w_str);
                        self.open_group();
                        if sub_w.sp() > 0 {
                            self.eqtb.set_dimen(DimenReg::HSIZE, sub_w, false);
                        }
                        self.env_stack.push(env);
                        return Some(StomachCommand::BeginSubfigure { width: sub_w, span });
                    }
                    "figure" | "figure*" | "table" | "table*" | "algorithm" | "algorithm*" => {
                        let is_algo = env.starts_with("algorithm");
                        let placement_spec = self
                            .try_read_bracket_tokens()
                            .map(|t| self.tokens_to_plain_text(&t))
                            .unwrap_or_else(|| {
                                if is_algo {
                                    String::from("h")
                                } else {
                                    String::from("t")
                                }
                            });
                        let spanning = env.ends_with('*');
                        self.open_group();
                        if spanning {
                            let full_tw = self.eqtb.dimen(DimenReg::FULL_TEXTWIDTH);
                            if full_tw.sp() > 0 {
                                self.eqtb.set_dimen(DimenReg::HSIZE, full_tw, false);
                            }
                        }
                        self.eqtb.set_count(CountReg::ENUM_I, 0, true); // reset subfigure a,b,c counter
                        self.env_stack.push(env);
                        return Some(StomachCommand::BeginFloat {
                            placement_spec,
                            spanning,
                            top_rule: is_algo,
                        });
                    }
                    "algorithmic" => {
                        let numbered = self
                            .try_read_bracket_tokens()
                            .and_then(|t| self.tokens_to_plain_text(&t).trim().parse::<i32>().ok())
                            .map_or(false, |n| n > 0);
                        self.in_hmode_hint = false;
                        let lines = self.parse_algorithmic_env(numbered);
                        let (safe_offset, line) = self.current_safe_main_cursor();
                        return Some(StomachCommand::AlgorithmicBlock {
                            lines,
                            span,
                            safe_offset,
                            line,
                        });
                    }
                    "verbatim" | "verbatim*" | "lstlisting" | "minted" => {
                        self.in_hmode_hint = false;
                        let (caption, label_opt, line_numbers) = if env == "lstlisting" {
                            let opt_s = self
                                .try_read_raw_lstlisting_brackets()
                                .unwrap_or_default();
                            self.parse_lstlisting_options(&opt_s)
                        } else if env == "minted" {
                            let opt_s = self
                                .try_read_raw_lstlisting_brackets()
                                .unwrap_or_default();
                            let _lang = self.read_braced_or_word_text();
                            self.parse_lstlisting_options(&opt_s)
                        } else {
                            (None, None, false)
                        };
                        let formatted_cap = caption.map(|cap_txt| {
                            let n = self.eqtb.count(CountReg::LISTING_NO) + 1;
                            self.eqtb.set_count(CountReg::LISTING_NO, n, true);
                            self.last_ref_value = n.to_string();
                            self.last_ref_kind = String::from("Listing");
                            if let Some(ref lk) = label_opt {
                                let pg = self.eqtb.count(CountReg::PAGE_NO).max(1);
                                self.labels.insert(lk.clone(), n.to_string());
                                self.label_kinds.insert(lk.clone(), String::from("Listing"));
                                self.label_pages.insert(lk.clone(), pg);
                            }
                            format!("Listing {n}: {cap_txt}")
                        });
                        if formatted_cap.is_none() {
                            if let Some(lk) = label_opt {
                                let n = self.eqtb.count(CountReg::LISTING_NO) + 1;
                                self.eqtb.set_count(CountReg::LISTING_NO, n, true);
                                let pg = self.eqtb.count(CountReg::PAGE_NO).max(1);
                                self.labels.insert(lk.clone(), n.to_string());
                                self.label_kinds.insert(lk, String::from("Listing"));
                                self.label_pages.insert(String::new(), pg);
                            }
                        }
                        let lines = self.read_raw_verbatim_env(&env);
                        let (safe_offset, line) = self.current_safe_main_cursor();
                        return Some(StomachCommand::CodeBlock {
                            lines,
                            caption: formatted_cap,
                            line_numbers,
                            span,
                            safe_offset,
                            line,
                        });
                    }
                    "thebibliography" => {
                        let _widest = self.read_braced_or_word_text();
                        self.open_group();
                        self.env_stack.push(env);
                        let (safe_offset, line) = self.current_safe_main_cursor();
                        return Some(StomachCommand::SectionHeading {
                            level: 1,
                            number: None,
                            title: "References".into(),
                            span,
                            safe_offset,
                            line,
                        });
                    }
                    _ => {
                        self.report(
                            Severity::Error,
                            span,
                            format!("Environment {env} undefined"),
                        );
                        self.open_group();
                        self.env_stack.push(env);
                        None
                    }
                }
            }
            PrimId::EndEnv => {
                let env = self.read_braced_or_word_text().trim().to_string();
                if env == "document" {
                    return Some(StomachCommand::EndDocument);
                }
                if let Some(pos) = self.env_stack.iter().rposition(|e| e == &env) {
                    self.env_stack.remove(pos);
                }
                self.close_group();
                if self.theorem_defs.contains_key(&env) {
                    return Some(StomachCommand::EndTheoremLike {
                        qed_box: false,
                        span,
                    });
                }
                match env.as_str() {
                    "abstract" => Some(StomachCommand::EndAbstract { span }),
                    "proof" => Some(StomachCommand::EndTheoremLike {
                        qed_box: true,
                        span,
                    }),
                    "theorem" | "lemma" | "proposition" | "corollary" | "definition" | "remark" => {
                        Some(StomachCommand::EndTheoremLike {
                            qed_box: false,
                            span,
                        })
                    }
                    "center" => Some(StomachCommand::SetCentering(false)),
                    "subfigure" | "subtable" | "minipage" => {
                        Some(StomachCommand::EndSubfigure { span })
                    }
                    "figure" | "figure*" | "table" | "table*" | "algorithm" | "algorithm*" => {
                        Some(StomachCommand::EndFloat {
                            glue: GlueSpec::fixed(Scaled::from_pt_f64(6.0)),
                            bottom_rule: env.starts_with("algorithm"),
                            span,
                        })
                    }
                    "itemize" | "enumerate" => {
                        let (safe_offset, line) = self.current_safe_main_cursor();
                        Some(StomachCommand::VSkip {
                            glue: GlueSpec::fixed(Scaled::from_pt_f64(6.0)),
                            star: false,
                            span,
                            safe_offset,
                            line,
                        })
                    }
                    _ => None,
                }
            }
            PrimId::Item => {
                let custom = self
                    .try_read_bracket_tokens()
                    .map(|t| self.tokens_to_plain_text(&t));
                let depth = self.eqtb.count(CountReg::ITEM_DEPTH).max(1);
                let is_enum = self
                    .env_stack
                    .iter()
                    .rev()
                    .find(|e| *e == "itemize" || *e == "enumerate")
                    .map(|e| e == "enumerate")
                    .unwrap_or(false);
                let marker = if let Some(c) = custom {
                    c
                } else if is_enum {
                    let n = self.eqtb.count(CountReg::ENUM_I) + 1;
                    self.eqtb.set_count(CountReg::ENUM_I, n, false);
                    format!("{n}.")
                } else {
                    "\u{2022}".into()
                };
                self.in_hmode_hint = true;
                Some(StomachCommand::ListItem {
                    marker,
                    indent: Scaled::from_pt_f64(18.0 * (depth as f64)),
                    dest: None,
                    span,
                })
            }
            PrimId::Caption => {
                let _ = self.try_read_bracket_tokens();
                let body_toks = self.read_macro_arg();
                let in_subfigure = self
                    .env_stack
                    .iter()
                    .any(|e| e == "subfigure" || e == "subtable");
                let in_table = self.env_stack.iter().any(|e| e.starts_with("table"));
                let in_algorithm = self.env_stack.iter().any(|e| e.starts_with("algorithm"));
                let prefix = if in_subfigure {
                    let sub_idx = self.eqtb.count(CountReg::ENUM_I) + 1;
                    self.eqtb.set_count(CountReg::ENUM_I, sub_idx, true);
                    let letter = ((b'a' + ((sub_idx - 1).clamp(0, 25) as u8)) as char).to_string();
                    let parent_n = if in_table {
                        self.eqtb.count(CountReg::TABLE_NO) + 1
                    } else {
                        self.eqtb.count(CountReg::FIGURE_NO) + 1
                    };
                    self.last_ref_value = format!("{parent_n}{letter}");
                    self.last_ref_kind =
                        String::from(if in_table { "Table" } else { "Figure" });
                    format!("({letter})")
                } else if in_algorithm {
                    let n = self.eqtb.count(CountReg::ALGORITHM_NO) + 1;
                    self.eqtb.set_count(CountReg::ALGORITHM_NO, n, true);
                    self.last_ref_value = n.to_string();
                    self.last_ref_kind = String::from("Algorithm");
                    format!("Algorithm {n}:")
                } else if in_table {
                    let n = self.eqtb.count(CountReg::TABLE_NO) + 1;
                    self.eqtb.set_count(CountReg::TABLE_NO, n, true);
                    self.last_ref_value = n.to_string();
                    self.last_ref_kind = String::from("Table");
                    format!("Table {n}:")
                } else {
                    let n = self.eqtb.count(CountReg::FIGURE_NO) + 1;
                    self.eqtb.set_count(CountReg::FIGURE_NO, n, true);
                    self.last_ref_value = n.to_string();
                    self.last_ref_kind = String::from("Figure");
                    format!("Figure {n}:")
                };
                let fn_id = self.interner.intern("footnotesize");
                let end_cap_id = self.interner.intern("__ferritex_endcaption");
                let mut wrapped = Vec::with_capacity(body_toks.len() + 6);
                wrapped.push(Token {
                    kind: TokenKind::Char {
                        ch: '{',
                        cat: CatCode::BeginGroup,
                    },
                    span,
                });
                if !in_algorithm {
                    wrapped.push(Token {
                        kind: TokenKind::ControlSeq(fn_id),
                        span,
                    });
                }
                wrapped.extend(body_toks);
                wrapped.push(Token {
                    kind: TokenKind::Char {
                        ch: '}',
                        cat: CatCode::EndGroup,
                    },
                    span,
                });
                wrapped.push(Token {
                    kind: TokenKind::ControlSeq(end_cap_id),
                    span,
                });
                if in_algorithm {
                    let mid_id = self.interner.intern("midrule");
                    wrapped.push(Token {
                        kind: TokenKind::ControlSeq(mid_id),
                        span,
                    });
                }
                self.push_tokens(wrapped);
                self.in_hmode_hint = true;
                Some(StomachCommand::StartCaption { prefix, span })
            }
            PrimId::EndCaption => {
                self.in_hmode_hint = false;
                Some(StomachCommand::EndCaption)
            }
            PrimId::Centering => Some(StomachCommand::SetCentering(true)),
            PrimId::Label => {
                let key = self.read_braced_or_word_text().trim().to_string();
                let val = self.last_ref_value.clone();
                let kind = if self.last_ref_kind.is_empty() {
                    Self::infer_kind_from_label_prefix(&key)
                } else {
                    self.last_ref_kind.clone()
                };
                let pg = self.eqtb.count(CountReg::PAGE_NO).max(1);
                self.labels.insert(key.clone(), val.clone());
                self.label_kinds.insert(key.clone(), kind);
                self.label_pages.insert(key.clone(), pg);
                Some(StomachCommand::RecordLabel { key, value: val })
            }
            PrimId::Ref | PrimId::EqRef => {
                let key = self.read_braced_or_word_text();
                let kt = key.trim();
                let resolved = self
                    .labels
                    .get(kt)
                    .cloned()
                    .unwrap_or_else(|| "??".into());
                let formatted = if prim == PrimId::EqRef {
                    format!("({resolved})")
                } else {
                    resolved
                };
                if self.hyperref_cfg.enabled {
                    let dest = format!("label:{kt}");
                    return self.emit_hyperlink_with_text(
                        LinkTarget::InternalDest(dest),
                        &formatted,
                        self.hyperref_cfg.link_rgba,
                        false,
                        span,
                    );
                }
                self.push_tokens(Self::str_to_tokens(&formatted, span));
                None
            }
            PrimId::Cite => {
                let opt_note = self
                    .try_read_bracket_tokens()
                    .map(|t| self.tokens_to_plain_text(&t));
                let keys = self.read_braced_or_word_text();
                let mut labels = Vec::new();
                let mut first_key: Option<String> = None;
                for k in keys.split(',') {
                    let kt = k.trim();
                    if kt.is_empty() {
                        continue;
                    }
                    if first_key.is_none() {
                        first_key = Some(kt.to_string());
                    }
                    if let Some(custom_lbl) = self.citation_labels.get(kt) {
                        labels.push(custom_lbl.clone());
                    } else {
                        let next_id = self.citations.len() + 1;
                        let id = *self.citations.entry(kt.to_string()).or_insert(next_id);
                        labels.push(id.to_string());
                    }
                }
                let formatted = match opt_note {
                    Some(n) if !n.trim().is_empty() => {
                        format!("[{}, {}]", labels.join(", "), n.trim())
                    }
                    _ => format!("[{}]", labels.join(", ")),
                };
                if self.hyperref_cfg.enabled {
                    if let Some(fk) = first_key {
                        return self.emit_hyperlink_with_text(
                            LinkTarget::InternalDest(format!("cite:{fk}")),
                            &formatted,
                            self.hyperref_cfg.cite_rgba,
                            false,
                            span,
                        );
                    }
                }
                self.push_tokens(Self::str_to_tokens(&formatted, span));
                None
            }
            PrimId::BibItem => {
                let opt_lbl = self
                    .try_read_bracket_tokens()
                    .map(|t| self.tokens_to_plain_text(&t));
                let key = self.read_braced_or_word_text();
                let kt = key.trim().to_string();
                let next_id = self.citations.len() + 1;
                let id = *self.citations.entry(kt.clone()).or_insert(next_id);
                let marker = match opt_lbl {
                    Some(lbl) if !lbl.trim().is_empty() => {
                        let clean = lbl.trim().to_string();
                        self.citation_labels.insert(kt.clone(), clean.clone());
                        format!("[{clean}]")
                    }
                    _ => format!("[{id}]"),
                };
                let bib_indent_pt = ((marker.chars().count() as f64) * 5.2 + 3.0).max(24.0);
                Some(StomachCommand::ListItem {
                    marker,
                    indent: Scaled::from_pt_f64(bib_indent_pt),
                    dest: Some(format!("cite:{kt}")),
                    span,
                })
            }
            PrimId::TextBf | PrimId::TextIt | PrimId::Emph | PrimId::TextTt | PrimId::TextRm => {
                let body = self.read_macro_arg();
                let target = match prim {
                    PrimId::TextBf => FontStyle::Bold,
                    PrimId::TextIt => FontStyle::Italic,
                    PrimId::Emph => {
                        if matches!(
                            self.eqtb.font().style,
                            FontStyle::Italic | FontStyle::BoldItalic
                        ) {
                            FontStyle::Roman
                        } else {
                            FontStyle::Italic
                        }
                    }
                    PrimId::TextTt => FontStyle::Typewriter,
                    _ => FontStyle::Roman,
                };
                let fk = self.apply_font_style_transform(target);
                let lbrace = Token::new(
                    TokenKind::Char {
                        ch: '{',
                        cat: CatCode::BeginGroup,
                    },
                    span,
                );
                let rbrace = Token::new(
                    TokenKind::Char {
                        ch: '}',
                        cat: CatCode::EndGroup,
                    },
                    span,
                );
                let switch_name = match fk.style {
                    FontStyle::Bold | FontStyle::BoldItalic => "bfseries",
                    FontStyle::Italic => "itshape",
                    FontStyle::Typewriter => "ttfamily",
                    _ => "rmfamily",
                };
                let sw_id = self.interner.intern(switch_name);
                let mut seq = Vec::with_capacity(body.len() + 3);
                seq.push(lbrace);
                seq.push(Token::new(TokenKind::ControlSeq(sw_id), span));
                seq.extend(body);
                seq.push(rbrace);
                self.push_tokens(seq);
                None
            }
            PrimId::SwitchBf => {
                let fk = self.apply_font_style_transform(FontStyle::Bold);
                self.eqtb.set_font(fk, false);
                None
            }
            PrimId::SwitchIt => {
                let fk = self.apply_font_style_transform(FontStyle::Italic);
                self.eqtb.set_font(fk, false);
                None
            }
            PrimId::SwitchTt => {
                let fk = FontKey::styled(FontStyle::Typewriter, self.eqtb.font().size_sp);
                self.eqtb.set_font(fk, false);
                None
            }
            PrimId::SwitchRm => {
                let fk = FontKey::styled(FontStyle::Roman, self.eqtb.font().size_sp);
                self.eqtb.set_font(fk, false);
                None
            }
            PrimId::SizeTiny => {
                self.set_scaled_font_size(0.5);
                None
            }
            PrimId::SizeScript => {
                self.set_scaled_font_size(0.7);
                None
            }
            PrimId::SizeFootnote => {
                self.set_scaled_font_size(0.8);
                None
            }
            PrimId::SizeSmall => {
                self.set_scaled_font_size(0.9);
                None
            }
            PrimId::SizeNormal => {
                self.set_scaled_font_size(1.0);
                None
            }
            PrimId::SizeLarge1 => {
                self.set_scaled_font_size(1.2);
                None
            }
            PrimId::SizeLarge2 => {
                self.set_scaled_font_size(1.44);
                None
            }
            PrimId::SizeLarge3 => {
                self.set_scaled_font_size(1.728);
                None
            }
            PrimId::SizeHuge1 => {
                self.set_scaled_font_size(2.074);
                None
            }
            PrimId::SizeHuge2 => {
                self.set_scaled_font_size(2.488);
                None
            }
            PrimId::Color => {
                let model_opt = self
                    .try_read_bracket_tokens()
                    .map(|t| self.tokens_to_plain_text(&t));
                let cname = self.read_braced_or_word_text();
                let rgba = if let Some(m) = model_opt {
                    crate::color::parse_color_model(&m, &cname)
                        .unwrap_or_else(|| self.color_palette.resolve(&cname))
                } else {
                    self.color_palette.resolve(&cname)
                };
                self.eqtb.set_color_rgba(rgba, false);
                None
            }
            PrimId::DefineColor => {
                let _ = self.try_read_bracket_tokens();
                let name = self.read_braced_or_word_text();
                let model = self.read_braced_or_word_text();
                let spec = self.read_braced_or_word_text();
                self.color_palette.define_color(&name, &model, &spec);
                None
            }
            PrimId::ColorLet => {
                let _ = self.try_read_bracket_tokens();
                let name = self.read_braced_or_word_text();
                let _ = self.try_read_bracket_tokens();
                let expr = self.read_braced_or_word_text();
                self.color_palette.colorlet(&name, &expr);
                None
            }
            PrimId::ColorBox => {
                let _ = self.try_read_bracket_tokens();
                let bg = self.read_braced_or_word_text();
                let body = self.read_macro_arg();
                let fill_rgba = self.color_palette.resolve(&bg);
                let content = self.eval_table_cell(body);
                self.in_hmode_hint = true;
                Some(StomachCommand::ColoredBox {
                    fill_rgba,
                    frame_rgba: None,
                    content,
                    span,
                })
            }
            PrimId::FColorBox => {
                let _ = self.try_read_bracket_tokens();
                let border = self.read_braced_or_word_text();
                let bg = self.read_braced_or_word_text();
                let body = self.read_macro_arg();
                let frame_rgba = Some(self.color_palette.resolve(&border));
                let fill_rgba = self.color_palette.resolve(&bg);
                let content = self.eval_table_cell(body);
                self.in_hmode_hint = true;
                Some(StomachCommand::ColoredBox {
                    fill_rgba,
                    frame_rgba,
                    content,
                    span,
                })
            }
            PrimId::PageColor => {
                let _ = self.try_read_bracket_tokens();
                let bg = self.read_braced_or_word_text();
                let rgba = self.color_palette.resolve(&bg);
                self.eqtb.set_count(CountReg::PAGE_BG_RGBA, rgba as i32, true);
                None
            }
            PrimId::GraphicsPath => {
                let raw = self.read_macro_arg();
                let mut cur_dir = String::new();
                for t in raw {
                    match t.kind {
                        TokenKind::Char {
                            cat: CatCode::BeginGroup,
                            ..
                        } => cur_dir.clear(),
                        TokenKind::Char {
                            cat: CatCode::EndGroup,
                            ..
                        } => {
                            let clean = cur_dir.trim().to_string();
                            if !clean.is_empty() && !self.graphics_paths.contains(&clean) {
                                self.graphics_paths.push(clean);
                            }
                            cur_dir.clear();
                        }
                        TokenKind::Char { ch, .. } => cur_dir.push(ch),
                        _ => {}
                    }
                }
                None
            }
            PrimId::IncludeGraphics => {
                let _ = self.consume_optional_star();
                let opt_s = self
                    .try_read_bracket_tokens()
                    .map(|t| self.tokens_to_serialized_tex(&t))
                    .unwrap_or_default();
                let raw_file = self.read_braced_or_word_text();
                self.in_hmode_hint = true;
                Some(self.build_includegraphics_cmd(&opt_s, &raw_file, span))
            }
            PrimId::RotateBox => {
                let _ = self.try_read_bracket_tokens();
                let _deg = self.read_braced_or_word_text();
                let body = self.read_macro_arg();
                self.push_tokens(body);
                None
            }
            PrimId::ScaleBox => {
                let _sx = self.read_braced_or_word_text();
                let _ = self.try_read_bracket_tokens();
                let body = self.read_macro_arg();
                self.push_tokens(body);
                None
            }
            PrimId::ResizeBox => {
                let _ = self.consume_optional_star();
                let w_toks = self.read_macro_arg();
                let w_s = self.tokens_to_serialized_tex(&w_toks);
                let _h_s = self.read_braced_or_word_text();
                let body = self.read_macro_arg();
                let w_dim = if w_s.trim() == "!" {
                    Scaled::ZERO
                } else {
                    self.parse_dimen_from_str(&w_s)
                };
                self.open_group();
                if w_dim.sp() > 0 {
                    self.eqtb.set_dimen(DimenReg::HSIZE, w_dim, false);
                }
                let mut wrapped = body;
                wrapped.push(Token::new(
                    TokenKind::Char {
                        ch: '}',
                        cat: CatCode::EndGroup,
                    },
                    span,
                ));
                self.push_tokens(wrapped);
                None
            }
            PrimId::HyperSetup => {
                let cfg_str = self.read_braced_or_word_text();
                self.hyperref_cfg.enabled = true;
                self.apply_hypersetup_str(&cfg_str);
                None
            }
            PrimId::Href => {
                let _ = self.try_read_bracket_tokens();
                let url = self.read_braced_or_word_text();
                let text = self.read_braced_or_word_text();
                self.hyperref_cfg.enabled = true;
                self.emit_hyperlink_with_text(
                    LinkTarget::ExternalUrl(url.trim().to_string()),
                    &text,
                    self.hyperref_cfg.url_rgba,
                    false,
                    span,
                )
            }
            PrimId::Url => {
                let url = self.read_braced_or_word_text();
                let u_trim = url.trim().to_string();
                self.hyperref_cfg.enabled = true;
                self.emit_hyperlink_with_text(
                    LinkTarget::ExternalUrl(u_trim.clone()),
                    &u_trim,
                    self.hyperref_cfg.url_rgba,
                    true,
                    span,
                )
            }
            PrimId::Hyperref => {
                let key = self
                    .try_read_bracket_tokens()
                    .map(|t| self.tokens_to_plain_text(&t))
                    .unwrap_or_default();
                let text = self.read_braced_or_word_text();
                self.hyperref_cfg.enabled = true;
                self.emit_hyperlink_with_text(
                    LinkTarget::InternalDest(format!("label:{}", key.trim())),
                    &text,
                    self.hyperref_cfg.link_rgba,
                    false,
                    span,
                )
            }
            PrimId::AutoRef | PrimId::Cref | PrimId::CrefCap => {
                let _ = self.consume_optional_star();
                let keys_raw = self.read_braced_or_word_text();
                let cap = prim != PrimId::Cref;
                let (formatted, first_key) = self.format_cleveref(&keys_raw, cap);
                if self.hyperref_cfg.enabled {
                    if let Some(fk) = first_key {
                        return self.emit_hyperlink_with_text(
                            LinkTarget::InternalDest(format!("label:{fk}")),
                            &formatted,
                            self.hyperref_cfg.link_rgba,
                            false,
                            span,
                        );
                    }
                }
                self.push_tokens(Self::str_to_tokens(&formatted, span));
                None
            }
            PrimId::PageRef => {
                let key = self.read_braced_or_word_text();
                let kt = key.trim();
                let pg = self
                    .label_pages
                    .get(kt)
                    .map(|p| p.to_string())
                    .unwrap_or_else(|| "1".into());
                if self.hyperref_cfg.enabled {
                    return self.emit_hyperlink_with_text(
                        LinkTarget::InternalDest(format!("label:{kt}")),
                        &pg,
                        self.hyperref_cfg.link_rgba,
                        false,
                        span,
                    );
                }
                self.push_tokens(Self::str_to_tokens(&pg, span));
                None
            }
            PrimId::TwoColumn => {
                self.apply_conference_twocolumn_geometry();
                if let Some(hdr_toks) = self.try_read_bracket_tokens() {
                    self.open_group();
                    let full_tw = self.eqtb.dimen(DimenReg::FULL_TEXTWIDTH);
                    self.eqtb.set_dimen(DimenReg::HSIZE, full_tw, false);
                    let end_id = self.interner.intern("__ferritex_endspanhdr");
                    let mut seq = hdr_toks;
                    seq.push(Token::new(TokenKind::ControlSeq(end_id), span));
                    self.push_tokens(seq);
                    return Some(StomachCommand::SetColumns {
                        columns: 2,
                        spanning_header: true,
                    });
                }
                Some(StomachCommand::SetColumns {
                    columns: 2,
                    spanning_header: false,
                })
            }
            PrimId::EndSpanningHeader => {
                self.close_group();
                Some(StomachCommand::EndSpanningHeader)
            }
            PrimId::OneColumn => {
                self.eqtb.set_count(CountReg::COLUMN_COUNT, 1, true);
                let full_tw = self.eqtb.dimen(DimenReg::FULL_TEXTWIDTH);
                if full_tw.sp() > 0 {
                    self.eqtb.set_dimen(DimenReg::HSIZE, full_tw, true);
                }
                Some(StomachCommand::SetColumns {
                    columns: 1,
                    spanning_header: false,
                })
            }
            PrimId::ColumnBreak => Some(StomachCommand::ColumnBreak),
            PrimId::EndLinkInternal | PrimId::PdfEndLink => Some(StomachCommand::EndLink),
            PrimId::TikzInline => {
                let pic_opts = self
                    .try_read_bracket_tokens()
                    .map(|t| self.tokens_to_serialized_tex(&t));
                let mut stmt_toks = Vec::new();
                let mut depth = 0i32;
                while let Some(t) = self.next_raw_token() {
                    match t.kind {
                        TokenKind::Char {
                            cat: CatCode::BeginGroup,
                            ..
                        } => depth += 1,
                        TokenKind::Char {
                            cat: CatCode::EndGroup,
                            ..
                        } => depth = (depth - 1).max(0),
                        TokenKind::Char { ch: ';', .. } if depth == 0 => {
                            stmt_toks.push(t);
                            break;
                        }
                        _ => {}
                    }
                    stmt_toks.push(t);
                }
                let body_str = self.tokens_to_serialized_tex(&stmt_toks);
                self.in_hmode_hint = true;
                Some(self.build_tikz_stomach_command(pic_opts.as_deref(), &body_str, span))
            }
            PrimId::PdfXImage => {
                let mut req_w: Option<Scaled> = None;
                let mut req_h: Option<Scaled> = None;
                let mut page_num = 1u32;
                loop {
                    if self.try_consume_keyword("width") {
                        req_w = Some(self.read_stream_dimen());
                    } else if self.try_consume_keyword("height") {
                        req_h = Some(self.read_stream_dimen());
                    } else if self.try_consume_keyword("depth") {
                        let _ = self.read_stream_dimen();
                    } else if self.try_consume_keyword("page") {
                        page_num = self.read_integer().max(1) as u32;
                    } else if self.try_consume_keyword("attr")
                        || self.try_consume_keyword("colorspace")
                        || self.try_consume_keyword("mediabox")
                        || self.try_consume_keyword("cropbox")
                    {
                        if self.peek_is_begin_group() {
                            let _ = self.read_general_box_group();
                        }
                    } else {
                        break;
                    }
                }
                let raw_path = self.read_expanded_general_string();
                let (resolved_path, nat_w, nat_h, total_pages) =
                    self.resolve_and_measure_graphic(&raw_path, span);
                let (w, h) = Self::compute_scaled_dimensions(nat_w, nat_h, req_w, req_h, 1.0, false);
                self.ximages.push(XImageRecord {
                    asset_path: resolved_path,
                    width: w,
                    height: h,
                    page_num,
                    total_pages,
                });
                let idx = self.ximages.len() as i32;
                self.eqtb.set_count(CountReg::PDF_LAST_XIMAGE, idx, true);
                self.eqtb
                    .set_count(CountReg::PDF_LAST_XIMAGE_PAGES, total_pages as i32, true);
                None
            }
            PrimId::PdfRefXImage => {
                let idx = self.read_integer().max(1) as usize;
                if let Some(rec) = self.ximages.get(idx - 1).cloned() {
                    let memo_key = det_hash128(&(
                        "pdfrefximage",
                        &rec.asset_path,
                        rec.width.sp(),
                        rec.height.sp(),
                        rec.page_num,
                    ));
                    self.in_hmode_hint = true;
                    return Some(StomachCommand::IncludeImage {
                        asset_path: rec.asset_path,
                        width: rec.width,
                        height: rec.height,
                        page_num: rec.page_num,
                        angle_milli_deg: 0,
                        memo_key,
                        span,
                    });
                }
                None
            }
            PrimId::PdfLiteral => {
                while self.try_consume_keyword("direct") || self.try_consume_keyword("page") {}
                let raw = self.read_expanded_general_string();
                Some(StomachCommand::PdfLiteralCmd { raw, span })
            }
            PrimId::PdfSave => Some(StomachCommand::PdfLiteralCmd {
                raw: String::from("q"),
                span,
            }),
            PrimId::PdfRestore => Some(StomachCommand::PdfLiteralCmd {
                raw: String::from("Q"),
                span,
            }),
            PrimId::PdfSetMatrix => {
                let m = self.read_expanded_general_string();
                Some(StomachCommand::PdfLiteralCmd {
                    raw: format!("{} 0 0 cm", m.trim()),
                    span,
                })
            }
            PrimId::PdfColorstack => {
                let stack_id = self.read_integer().max(0) as usize;
                while self.color_stacks.len() <= stack_id {
                    self.color_stacks.push(vec![0x0000_00ff]);
                }
                if self.try_consume_keyword("push") {
                    let cmd_s = self.read_expanded_general_string();
                    let rgba = parse_pdf_color_cmd(&cmd_s).unwrap_or(0x0000_00ff);
                    self.color_stacks[stack_id].push(rgba);
                    self.eqtb.set_color_rgba(rgba, false);
                } else if self.try_consume_keyword("pop") {
                    if self.color_stacks[stack_id].len() > 1 {
                        self.color_stacks[stack_id].pop();
                    }
                    let top = *self.color_stacks[stack_id].last().unwrap_or(&0x0000_00ff);
                    self.eqtb.set_color_rgba(top, false);
                } else if self.try_consume_keyword("set") {
                    let cmd_s = self.read_expanded_general_string();
                    let rgba = parse_pdf_color_cmd(&cmd_s).unwrap_or(0x0000_00ff);
                    if let Some(last) = self.color_stacks[stack_id].last_mut() {
                        *last = rgba;
                    }
                    self.eqtb.set_color_rgba(rgba, false);
                } else {
                    let _ = self.try_consume_keyword("current");
                }
                None
            }
            PrimId::PdfDest => {
                let dest_name = if self.try_consume_keyword("name") {
                    self.read_expanded_general_string()
                } else if self.try_consume_keyword("num") {
                    format!("num:{}", self.read_integer())
                } else {
                    String::from("dest")
                };
                // Consume zoom spec (`xyz`, `fit`, `fith`, `fitb`, etc.)
                for kw in ["xyz", "fitbh", "fitbv", "fith", "fitv", "fitb", "fit"] {
                    if self.try_consume_keyword(kw) {
                        if kw == "xyz" && self.try_consume_keyword("zoom") {
                            let _ = self.read_integer();
                        }
                        break;
                    }
                }
                Some(StomachCommand::AnchorDest { name: dest_name })
            }
            PrimId::PdfStartLink => {
                loop {
                    if self.try_consume_keyword("width")
                        || self.try_consume_keyword("height")
                        || self.try_consume_keyword("depth")
                    {
                        let _ = self.read_stream_dimen();
                    } else if self.try_consume_keyword("attr") {
                        let _ = self.read_expanded_general_string();
                    } else {
                        break;
                    }
                }
                let target = if self.try_consume_keyword("user") {
                    let dict = self.read_expanded_general_string();
                    if let Some(u_idx) = dict.find("/URI") {
                        let after = &dict[u_idx + 4..];
                        let url = after
                            .split_once('(')
                            .and_then(|(_, r)| r.split_once(')'))
                            .map(|(u, _)| u.to_string())
                            .unwrap_or_default();
                        LinkTarget::ExternalUrl(url)
                    } else {
                        LinkTarget::InternalDest(String::from("top"))
                    }
                } else {
                    let _ = self.try_consume_keyword("goto");
                    if self.try_consume_keyword("name") {
                        LinkTarget::InternalDest(self.read_expanded_general_string())
                    } else if self.try_consume_keyword("num") {
                        LinkTarget::InternalDest(format!("num:{}", self.read_integer()))
                    } else {
                        LinkTarget::InternalDest(String::from("top"))
                    }
                };
                Some(StomachCommand::StartLink {
                    target,
                    border_rgba: Some(self.hyperref_cfg.link_rgba),
                    span,
                })
            }
            PrimId::PdfOutline => {
                while self.try_consume_keyword("attr") {
                    let _ = self.read_expanded_general_string();
                }
                let _ = self.try_consume_keyword("goto");
                let dest = if self.try_consume_keyword("name") {
                    self.read_expanded_general_string()
                } else if self.try_consume_keyword("num") {
                    format!("num:{}", self.read_integer())
                } else {
                    String::from("top")
                };
                if self.try_consume_keyword("count") {
                    let _ = self.read_integer();
                }
                let title = self.read_expanded_general_string();
                Some(StomachCommand::BookmarkOutline {
                    level: 1,
                    title,
                    dest,
                })
            }
            PrimId::TextColor => {
                let cname = self.read_braced_or_word_text();
                let body = self.read_macro_arg();
                let color_id = self.interner.intern("color");
                let mut seq = Vec::with_capacity(body.len() + 6);
                seq.push(Token::new(
                    TokenKind::Char {
                        ch: '{',
                        cat: CatCode::BeginGroup,
                    },
                    span,
                ));
                seq.push(Token::new(TokenKind::ControlSeq(color_id), span));
                seq.push(Token::new(
                    TokenKind::Char {
                        ch: '{',
                        cat: CatCode::BeginGroup,
                    },
                    span,
                ));
                seq.extend(Self::str_to_tokens(&cname, span));
                seq.push(Token::new(
                    TokenKind::Char {
                        ch: '}',
                        cat: CatCode::EndGroup,
                    },
                    span,
                ));
                seq.extend(body);
                seq.push(Token::new(
                    TokenKind::Char {
                        ch: '}',
                        cat: CatCode::EndGroup,
                    },
                    span,
                ));
                self.push_tokens(seq);
                None
            }
            PrimId::SetLength | PrimId::AddToLength => {
                let target_toks = self.read_macro_arg();
                let val_txt = self.read_braced_or_word_text();
                for t in target_toks {
                    if let TokenKind::ControlSeq(id) = t.kind {
                        match self.eqtb.cs(id) {
                            CsBinding::DimenDef(idx) => {
                                let d = self.parse_dimen_from_str(&val_txt);
                                let next = if prim == PrimId::AddToLength {
                                    self.eqtb.dimen(idx as usize) + d
                                } else {
                                    d
                                };
                                self.eqtb.set_dimen(idx as usize, next, false);
                            }
                            CsBinding::SkipDef(idx) => {
                                let g = self.parse_glue_from_str(&val_txt);
                                let next = if prim == PrimId::AddToLength {
                                    let mut cur = self.eqtb.skip(idx as usize);
                                    cur.width += g.width;
                                    cur
                                } else {
                                    g
                                };
                                self.eqtb.set_skip(idx as usize, next, false);
                            }
                            _ => {}
                        }
                    }
                }
                None
            }
            PrimId::SetCounter | PrimId::AddToCounter => {
                let cname = self.read_braced_or_word_text();
                let val = self
                    .read_braced_or_word_text()
                    .trim()
                    .parse::<i32>()
                    .unwrap_or(0);
                if let Some(reg) = Self::counter_name_to_reg(&cname) {
                    let next = if prim == PrimId::AddToCounter {
                        self.eqtb.count(reg) + val
                    } else {
                        val
                    };
                    self.eqtb.set_count(reg, next, true);
                }
                None
            }
            PrimId::StepCounter => {
                let cname = self.read_braced_or_word_text();
                if let Some(reg) = Self::counter_name_to_reg(&cname) {
                    let next = self.eqtb.count(reg) + 1;
                    self.eqtb.set_count(reg, next, true);
                    self.last_ref_value = next.to_string();
                }
                None
            }
            PrimId::Count => {
                let global = self.take_global_flag();
                let idx = self
                    .read_integer()
                    .clamp(0, (CountReg::TOTAL_SLOTS - 1) as i32) as usize;
                self.consume_optional_equals();
                let val = self.read_integer();
                self.eqtb.set_count(idx, val, global);
                self.flush_after_assignment();
                None
            }
            PrimId::Dimen => {
                let global = self.take_global_flag();
                let idx = self
                    .read_integer()
                    .clamp(0, (DimenReg::TOTAL_SLOTS - 1) as i32) as usize;
                self.consume_optional_equals();
                let val = self.read_stream_dimen();
                self.eqtb.set_dimen(idx, val, global);
                self.flush_after_assignment();
                None
            }
            PrimId::Skip => {
                let global = self.take_global_flag();
                let idx = self
                    .read_integer()
                    .clamp(0, (SkipReg::TOTAL_SLOTS - 1) as i32) as usize;
                self.consume_optional_equals();
                let val = self.read_stream_glue();
                self.eqtb.set_skip(idx, val, global);
                self.flush_after_assignment();
                None
            }
            PrimId::Muskip => {
                let global = self.take_global_flag();
                let idx = self
                    .read_integer()
                    .clamp(0, (MuskipReg::TOTAL_SLOTS - 1) as i32) as usize;
                self.consume_optional_equals();
                let val = self.read_stream_glue();
                self.eqtb.set_muskip(idx, val, global);
                self.flush_after_assignment();
                None
            }
            PrimId::Toks => {
                let global = self.take_global_flag();
                let idx = self
                    .read_integer()
                    .clamp(0, (ToksReg::TOTAL_SLOTS - 1) as i32) as usize;
                self.consume_optional_equals();
                let grp = self.read_general_box_group();
                self.eqtb.set_toks(idx, Some(Arc::new(grp)), global);
                self.flush_after_assignment();
                None
            }
            PrimId::Mark => {
                let grp = self.read_general_box_group();
                let exp = self.expand_token_vec(grp);
                self.marks_store.insert(0, exp);
                None
            }
            PrimId::Marks => {
                let cls = self.read_integer().max(0) as usize;
                let grp = self.read_general_box_group();
                let exp = self.expand_token_vec(grp);
                self.marks_store.insert(cls, exp);
                None
            }
            PrimId::Vadjust => {
                let grp = self.read_general_box_group();
                self.push_tokens(grp);
                None
            }
            PrimId::Vsplit => {
                let _idx = self.read_integer();
                let _ = self.try_consume_keyword("to");
                let _ = self.read_stream_dimen();
                None
            }
            PrimId::ParShape => {
                let _ = self.take_global_flag();
                self.consume_optional_equals();
                let n = self.read_integer().max(0);
                for _ in 0..(n * 2) {
                    let _ = self.read_stream_dimen();
                }
                self.flush_after_assignment();
                None
            }
            PrimId::InteractionCmd => None,
            PrimId::ShowIgnore => {
                let _ = self.next_raw_token();
                None
            }
            PrimId::Show => {
                if let Some(t) = self.next_raw_token() {
                    let meaning = self.format_meaning(t);
                    let head = match self.control_sequence_name(&t) {
                        Some(n) => format!("> {n}="),
                        None => String::from("> "),
                    };
                    self.transcript.print_nl(Selector::TermAndLog, &head);
                    // TeX §296: a macro's parameter text and body follow "macro:" on a new line.
                    if let Some(rest) = meaning.find("macro:").map(|i| i + "macro:".len()) {
                        let (kind, body) = meaning.split_at(rest);
                        self.transcript.print(Selector::TermAndLog, kind);
                        self.transcript.print_ln(Selector::TermAndLog);
                        self.transcript.print(Selector::TermAndLog, body);
                    } else {
                        self.transcript.print(Selector::TermAndLog, &meaning);
                    }
                    self.transcript.print_char(Selector::TermAndLog, '.');
                    self.transcript.print_ln(Selector::TermAndLog);
                }
                None
            }
            PrimId::ShowThe => {
                let toks = self.eval_the_tokens(span);
                let text = self.tokens_to_serialized_tex(&toks);
                self.transcript.print_nl(Selector::TermAndLog, "> ");
                self.transcript.print(Selector::TermAndLog, &text);
                self.transcript.print_char(Selector::TermAndLog, '.');
                self.transcript.print_ln(Selector::TermAndLog);
                None
            }
            PrimId::ShowBox => {
                let n = self.read_integer();
                self.transcript
                    .print_nl(Selector::TermAndLog, &format!("> \\box{n}= (box display not implemented)"));
                self.transcript.print_ln(Selector::TermAndLog);
                None
            }
            PrimId::ShowLists => None,
            PrimId::PdfNoopGroup => {
                let _ = self.read_general_box_group();
                None
            }
            PrimId::DeclareMathOperator => {
                let _ = self.consume_optional_star();
                let mut target_cs = None;
                while let Some(tok) = self.next_raw_token() {
                    match tok.kind {
                        TokenKind::Char {
                            cat: CatCode::Space,
                            ..
                        } => continue,
                        TokenKind::Char {
                            cat: CatCode::BeginGroup,
                            ..
                        } => {
                            let grp = self.read_balanced_group_already_opened();
                            for t in grp {
                                if let Some(id) = self.token_to_definable_cs(t) {
                                    target_cs = Some(id);
                                    break;
                                }
                            }
                            break;
                        }
                        _ => {
                            target_cs = self.token_to_definable_cs(tok);
                            break;
                        }
                    }
                }
                let op_text = self.read_braced_or_word_text();
                if let Some(name_id) = target_cs {
                    let op_cs = self.interner.intern("operatorname");
                    let mut body = Vec::new();
                    body.push(Token::new(TokenKind::ControlSeq(op_cs), span));
                    body.push(Token::new(
                        TokenKind::Char {
                            ch: '{',
                            cat: CatCode::BeginGroup,
                        },
                        span,
                    ));
                    body.extend(Self::str_to_tokens(op_text.trim(), span));
                    body.push(Token::new(
                        TokenKind::Char {
                            ch: '}',
                            cat: CatCode::EndGroup,
                        },
                        span,
                    ));
                    let mid = self.macros.alloc(MacroDef {
                        name: name_id,
                        param_count: 0,
                        prefix_tokens: Vec::new(),
                        param_delimiters: Vec::new(),
                        optional_default: None,
                        long: false,
                        outer: false,
                        protected: false,
                        body,
                    });
                    self.eqtb.set_cs(name_id, CsBinding::Macro(mid), true);
                }
                None
            }
            PrimId::TheoremStyle => {
                let st = self.read_braced_or_word_text();
                self.theorem_style = match st.trim() {
                    "definition" => TheoremStyleKind::Definition,
                    "remark" => TheoremStyleKind::Remark,
                    _ => TheoremStyleKind::Plain,
                };
                None
            }
            PrimId::NewTheorem => {
                let star = self.consume_optional_star();
                let env_name = self.read_braced_or_word_text().trim().to_string();
                let shared_opt = self
                    .try_read_bracket_tokens()
                    .map(|t| self.tokens_to_plain_text(&t).trim().to_string());
                let title = self.read_braced_or_word_text().trim().to_string();
                let within_opt = self
                    .try_read_bracket_tokens()
                    .map(|t| self.tokens_to_plain_text(&t).trim().to_string());

                let (counter_reg, within_section) = if let Some(shared) = shared_opt {
                    if let Some(existing) = self.theorem_defs.get(&shared) {
                        (existing.counter_reg, existing.within_section)
                    } else {
                        (CountReg::THEOREM_NO, false)
                    }
                } else {
                    let reg = if self.next_custom_counter < CountReg::TOTAL_SLOTS {
                        let r = self.next_custom_counter;
                        self.next_custom_counter += 1;
                        r
                    } else {
                        CountReg::THEOREM_NO
                    };
                    let within_sec = within_opt.as_deref() == Some("section");
                    (reg, within_sec)
                };

                let italic_body = self.theorem_style == TheoremStyleKind::Plain;
                self.theorem_defs.insert(
                    env_name,
                    TheoremEnvSpec {
                        title,
                        numbered: !star,
                        counter_reg,
                        within_section,
                        italic_body,
                    },
                );
                None
            }
            PrimId::BibStyle => {
                let _ = self.read_braced_or_word_text();
                None
            }
            PrimId::NewBlock => {
                self.in_hmode_hint = true;
                Some(StomachCommand::Space {
                    font: self.eqtb.font(),
                    non_breaking: false,
                    span,
                })
            }
            PrimId::Bibliography => {
                let bib_arg = self.read_braced_or_word_text();
                // LaTeX reads `\jobname.bbl` (the argument names the .bib files for BibTeX);
                // `<argument>.bbl` is kept as a fallback for documents that relied on it.
                let candidates = [
                    format!("{}.bbl", self.jobname),
                    format!("{}.bbl", bib_arg.trim()),
                ];
                let mut loaded = false;
                for cand in &candidates {
                    if let Some(bytes) = self.lookup_virtual_or_vfs_bytes(cand) {
                        let fid = self.register_input_file(cand);
                        self.input_stack
                            .push(InputFrame::from_source(fid, bytes, 0, 1));
                        loaded = true;
                        break;
                    }
                }
                if !loaded {
                    let missing = candidates[0].clone();
                    self.report(
                        Severity::Warning,
                        span,
                        format!("No file {missing} (run BibTeX to create it)"),
                    );
                }
                None
            }
            PrimId::LatexAccent => {
                let acc_name = self.interner.resolve(cs_id).to_string();
                let base_toks = self.read_macro_arg();
                let base_str = self.tokens_to_plain_text(&base_toks);
                let base_ch = base_str.chars().next().unwrap_or(' ');
                let combined = apply_latex_accent(&acc_name, base_ch);
                self.in_hmode_hint = true;
                Some(StomachCommand::Char {
                    ch: combined,
                    font: self.eqtb.font(),
                    color_rgba: self.eqtb.color_rgba(),
                    span,
                })
            }
            PrimId::LatexSpecialGlyph => {
                let gname = self.interner.resolve(cs_id);
                let s = match gname {
                    "aa" => "\u{00e5}",
                    "AA" => "\u{00c5}",
                    "ae" => "\u{00e6}",
                    "AE" => "\u{00c6}",
                    "oe" => "\u{0153}",
                    "OE" => "\u{0152}",
                    "o" => "\u{00f8}",
                    "O" => "\u{00d8}",
                    "l" => "\u{0142}",
                    "L" => "\u{0141}",
                    "ss" => "\u{00df}",
                    "dag" => "\u{2020}",
                    "ddag" => "\u{2021}",
                    "S" => "\u{00a7}",
                    "P" => "\u{00b6}",
                    _ => "",
                };
                if let Some(ch) = s.chars().next() {
                    self.in_hmode_hint = true;
                    return Some(StomachCommand::Char {
                        ch,
                        font: self.eqtb.font(),
                        color_rgba: self.eqtb.color_rgba(),
                        span,
                    });
                }
                None
            }
            PrimId::Advance | PrimId::Multiply | PrimId::Divide => {
                let global = self.take_global_flag();
                self.handle_arithmetic_op(prim, global);
                self.flush_after_assignment();
                None
            }
            PrimId::OpenDisplayMath => {
                self.in_hmode_hint = false;
                let rows = self.parse_math_list(MathDelimiterEnd::CloseBracket);
                let (safe_offset, line) = self.current_safe_main_cursor();
                Some(StomachCommand::DisplayMath {
                    rows,
                    equation_number: None,
                    font_size: self.eqtb.font().size_sp,
                    color_rgba: self.eqtb.color_rgba(),
                    span,
                    safe_offset,
                    line,
                })
            }
            PrimId::OpenInlineMath => {
                self.in_hmode_hint = true;
                let rows = self.parse_math_list(MathDelimiterEnd::CloseParen);
                let nodes = rows.into_iter().next().unwrap_or_default();
                Some(StomachCommand::InlineMath {
                    nodes,
                    font_size: self.eqtb.font().size_sp,
                    color_rgba: self.eqtb.color_rgba(),
                    span,
                })
            }
            PrimId::EscapedChar => {
                let name = self.interner.resolve(cs_id);
                let ch = name.chars().next().unwrap_or(' ');
                self.in_hmode_hint = true;
                if ch == ' ' {
                    Some(StomachCommand::Space {
                        font: self.eqtb.font(),
                        non_breaking: false,
                        span,
                    })
                } else {
                    Some(StomachCommand::Char {
                        ch,
                        font: self.eqtb.font(),
                        color_rgba: self.eqtb.color_rgba(),
                        span,
                    })
                }
            }
            PrimId::TexLogo => {
                self.push_tokens(Self::str_to_tokens("TeX", span));
                None
            }
            PrimId::MakeAtLetter => {
                let g = self.take_global_flag();
                self.eqtb.set_catcode('@', CatCode::Letter, g);
                None
            }
            PrimId::MakeAtOther => {
                let g = self.take_global_flag();
                self.eqtb.set_catcode('@', CatCode::Other, g);
                None
            }
            PrimId::ExplSyntaxOn => {
                let g = self.take_global_flag();
                self.eqtb.set_catcode(' ', CatCode::Ignored, g);
                self.eqtb.set_catcode('\t', CatCode::Ignored, g);
                self.eqtb.set_catcode(':', CatCode::Letter, g);
                self.eqtb.set_catcode('_', CatCode::Letter, g);
                self.eqtb.set_catcode('~', CatCode::Space, g);
                self.eqtb.set_count(CountReg::ENDLINE_CHAR, 32, g);
                None
            }
            PrimId::ExplSyntaxOff => {
                let g = self.take_global_flag();
                self.apply_expl_syntax_off_catcodes(g);
                None
            }
            PrimId::LatexLogo => {
                self.push_tokens(Self::str_to_tokens("LaTeX", span));
                None
            }
            PrimId::MicrotypeSetup => {
                let cfg_s = self.read_braced_or_word_text();
                let factor = self.apply_microtype_options(&cfg_s, false);
                if self.eqtb.count(CountReg::PDF_PROTRUDE_CHARS) > 0
                    && self.eqtb.rpcode_for_char('.') == 0
                {
                    self.eqtb.seed_default_microtype_protrusion(factor, false);
                }
                None
            }
            PrimId::TextLs => {
                let _ = self.consume_optional_star();
                let amt = self
                    .try_read_bracket_tokens()
                    .and_then(|t| self.tokens_to_plain_text(&t).trim().parse::<i32>().ok())
                    .unwrap_or(100)
                    .clamp(-500, 1000);
                let body = self.read_macro_arg();
                self.open_group();
                self.eqtb
                    .set_count(CountReg::LETTERSPACE_PERMILLE, amt, false);
                let mut wrapped = body;
                wrapped.push(Token::new(
                    TokenKind::Char {
                        ch: '}',
                        cat: CatCode::EndGroup,
                    },
                    span,
                ));
                self.push_tokens(wrapped);
                None
            }
            PrimId::LsStyle => {
                self.eqtb
                    .set_count(CountReg::LETTERSPACE_PERMILLE, 100, false);
                None
            }
            PrimId::EndTextLsInternal => None,
            PrimId::MicrotypeConfigNoop => {
                let cname = self.interner.resolve(cs_id).to_string();
                let _ = self.try_read_bracket_tokens();
                let _ = self.read_macro_arg();
                if cname != "DisableLigatures" {
                    let _ = self.read_macro_arg();
                }
                None
            }
            PrimId::Verb => {
                let text = self.read_raw_verb_inline(false);
                self.in_hmode_hint = true;
                Some(StomachCommand::CodeInline { text, span })
            }
            PrimId::LstInline => {
                let _ = self.try_read_raw_lstlisting_brackets();
                let text = self.read_raw_verb_inline(true);
                self.in_hmode_hint = true;
                Some(StomachCommand::CodeInline { text, span })
            }
            PrimId::LstSet => {
                let _ = self.try_read_bracket_tokens();
                let _ = self.read_macro_arg();
                if self.peek_is_begin_group() {
                    let _ = self.read_macro_arg();
                }
                None
            }
            PrimId::Appendix => {
                self.eqtb.set_count(CountReg::APPENDIX_MODE, 1, true);
                self.eqtb.set_count(CountReg::SECTION_NO, 0, true);
                self.eqtb.set_count(CountReg::SUBSECTION_NO, 0, true);
                self.eqtb.set_count(CountReg::SUBSUBSECTION_NO, 0, true);
                None
            }
            PrimId::IncludeOnly => {
                let _ = self.read_macro_arg();
                None
            }
            PrimId::Include => {
                let raw_name = self.read_braced_or_word_text();
                let clean = raw_name.trim();
                let cand_tex = if clean.ends_with(".tex") {
                    clean.to_string()
                } else {
                    format!("{clean}.tex")
                };
                let np_id = self.interner.intern("clearpage");
                self.push_tokens(vec![Token::new(TokenKind::ControlSeq(np_id), span)]);
                let found = self
                    .lookup_virtual_or_vfs_bytes(&cand_tex)
                    .map(|b| (cand_tex.clone(), b))
                    .or_else(|| {
                        self.lookup_virtual_or_vfs_bytes(clean)
                            .map(|b| (clean.to_string(), b))
                    });
                if let Some((fname, bytes)) = found {
                    let fid = self.register_input_file(&fname);
                    self.input_stack
                        .push(InputFrame::from_source(fid, bytes, 0, 1));
                } else {
                    self.report(
                        Severity::Error,
                        span,
                        format!("I can't find file `{cand_tex}'"),
                    );
                }
                self.in_hmode_hint = false;
                let (safe_offset, line) = self.current_safe_main_cursor();
                Some(StomachCommand::NewPage {
                    clear_page: true,
                    safe_offset,
                    line,
                })
            }
            PrimId::Affiliation => {
                let cname = self.interner.resolve(cs_id).to_string();
                let _ = self.try_read_bracket_tokens();
                if cname == "ccsdesc" {
                    let _ = self.read_macro_arg();
                } else {
                    let txt = self.read_braced_or_word_text();
                    let trimmed = txt.trim();
                    if matches!(cname.as_str(), "affiliation" | "institute")
                        && !trimmed.is_empty()
                        && !self.author_text.contains(trimmed)
                    {
                        if !self.author_text.is_empty() {
                            self.author_text.push('\n');
                        }
                        self.author_text.push_str(trimmed);
                    }
                }
                None
            }
            PrimId::CiteT | PrimId::CiteAuthor | PrimId::CiteYear => {
                let _ = self.consume_optional_star();
                let opt1 = self
                    .try_read_bracket_tokens()
                    .map(|t| self.tokens_to_plain_text(&t));
                let opt2 = self
                    .try_read_bracket_tokens()
                    .map(|t| self.tokens_to_plain_text(&t));
                let post_note = opt2.or(opt1);
                let keys = self.read_braced_or_word_text();
                let mut parts = Vec::new();
                let mut first_key: Option<String> = None;
                for k in keys.split(',') {
                    let kt = k.trim();
                    if kt.is_empty() {
                        continue;
                    }
                    if first_key.is_none() {
                        first_key = Some(kt.to_string());
                    }
                    let next_id = self.citations.len() + 1;
                    let num_id = *self.citations.entry(kt.to_string()).or_insert(next_id);
                    let custom = self.citation_labels.get(kt).cloned();
                    let (author_s, year_s) =
                        Self::extract_author_year_from_cite(kt, custom.as_deref(), num_id);
                    match prim {
                        PrimId::CiteAuthor => parts.push(author_s),
                        PrimId::CiteYear => parts.push(year_s),
                        _ => {
                            let bracket_part = match post_note {
                                Some(ref pn) if !pn.trim().is_empty() => {
                                    format!("[{year_s}, {}]", pn.trim())
                                }
                                _ => format!("[{year_s}]"),
                            };
                            parts.push(format!("{author_s} {bracket_part}"));
                        }
                    }
                }
                let formatted = parts.join("; ");
                if self.hyperref_cfg.enabled {
                    if let Some(fk) = first_key {
                        return self.emit_hyperlink_with_text(
                            LinkTarget::InternalDest(format!("cite:{fk}")),
                            &formatted,
                            self.hyperref_cfg.cite_rgba,
                            false,
                            span,
                        );
                    }
                }
                self.push_tokens(Self::str_to_tokens(&formatted, span));
                None
            }
            PrimId::SiNum => {
                let _ = self.try_read_bracket_tokens();
                let v_toks = self.read_macro_arg();
                let raw_v = self.tokens_to_plain_text(&v_toks);
                let tex_s = Self::format_si_number_tex(&raw_v);
                self.push_scantokens_str(&tex_s, span);
                None
            }
            PrimId::SiUnit => {
                let _ = self.try_read_bracket_tokens();
                let u_toks = self.read_macro_arg();
                let s = self.format_si_unit_tokens(&u_toks);
                self.push_tokens(Self::str_to_other_tokens(&s, span));
                None
            }
            PrimId::SiQty => {
                let cname = self.interner.resolve(cs_id).to_string();
                let _ = self.try_read_bracket_tokens();
                if cname.ends_with("range") {
                    let a1 = self.read_macro_arg();
                    let a2 = self.read_macro_arg();
                    let au = self.read_macro_arg();
                    let v1 = Self::format_si_number_tex(&self.tokens_to_plain_text(&a1));
                    let v2 = Self::format_si_number_tex(&self.tokens_to_plain_text(&a2));
                    let u_s = self.format_si_unit_tokens(&au);
                    let s = if u_s.is_empty() {
                        format!("{v1} to {v2}")
                    } else {
                        format!("{v1}~{u_s} to {v2}~{u_s}")
                    };
                    self.push_scantokens_str(&s, span);
                } else {
                    let av = self.read_macro_arg();
                    let au = self.read_macro_arg();
                    let v_s = Self::format_si_number_tex(&self.tokens_to_plain_text(&av));
                    let u_s = self.format_si_unit_tokens(&au);
                    let s = if u_s.is_empty() {
                        v_s
                    } else if u_s == "%" {
                        format!("{v_s}\\%")
                    } else if u_s == "\u{00b0}" {
                        format!("{v_s}{u_s}")
                    } else {
                        format!("{v_s}~{u_s}")
                    };
                    self.push_scantokens_str(&s, span);
                }
                None
            }
            PrimId::SiAng => {
                let _ = self.try_read_bracket_tokens();
                let a_toks = self.read_macro_arg();
                let s = Self::format_si_angle(&self.tokens_to_plain_text(&a_toks));
                self.push_tokens(Self::str_to_other_tokens(&s, span));
                None
            }
            PrimId::AlgCall => {
                let fn_name = self.read_braced_or_word_text();
                let args_toks = self.read_macro_arg();
                let mut seq = Self::str_to_other_tokens(fn_name.trim(), span);
                seq.push(Token::new(
                    TokenKind::Char {
                        ch: '(',
                        cat: CatCode::Other,
                    },
                    span,
                ));
                seq.extend(args_toks);
                seq.push(Token::new(
                    TokenKind::Char {
                        ch: ')',
                        cat: CatCode::Other,
                    },
                    span,
                ));
                self.push_tokens(seq);
                None
            }
            PrimId::TextSc => {
                let txt = self.read_braced_or_word_text();
                self.push_tokens(Self::str_to_other_tokens(&txt.to_ascii_uppercase(), span));
                None
            }
            PrimId::PhysicsMathMacro => {
                let prev_math = self.in_math;
                self.in_math = true;
                let atom_opt =
                    self.token_to_math_atom(Token::new(TokenKind::ControlSeq(cs_id), span));
                self.in_math = prev_math;
                if let Some(atom) = atom_opt {
                    self.in_hmode_hint = true;
                    return Some(StomachCommand::InlineMath {
                        nodes: vec![MathNode {
                            nucleus: atom,
                            sup: None,
                            sub: None,
                            span,
                        }],
                        font_size: self.eqtb.font().size_sp,
                        color_rgba: self.eqtb.color_rgba(),
                        span,
                    });
                }
                None
            }
            _ => None,
        }
    }

    fn apply_microtype_options(&mut self, opts: &str, global: bool) -> i32 {
        let mut factor = 1000i32;
        for item in opts.split(',') {
            let trimmed = item.trim();
            match trimmed {
                "draft" | "deactivate" => {
                    self.eqtb.set_count(CountReg::PDF_PROTRUDE_CHARS, 0, global);
                    self.eqtb.set_count(CountReg::PDF_ADJUST_SPACING, 0, global);
                    continue;
                }
                "final" | "activate" => {
                    self.eqtb.set_count(CountReg::PDF_PROTRUDE_CHARS, 2, global);
                    self.eqtb.set_count(CountReg::PDF_ADJUST_SPACING, 2, global);
                    continue;
                }
                "protrusion" => {
                    self.eqtb.set_count(CountReg::PDF_PROTRUDE_CHARS, 2, global);
                    continue;
                }
                "expansion" => {
                    self.eqtb.set_count(CountReg::PDF_ADJUST_SPACING, 2, global);
                    continue;
                }
                _ => {}
            }
            if let Some((k_raw, v_raw)) = trimmed.split_once('=') {
                let k = k_raw.trim();
                let v = v_raw.trim().trim_matches(|c| c == '{' || c == '}');
                match k {
                    "protrusion" => {
                        let on = !matches!(v, "false" | "none" | "0");
                        self.eqtb.set_count(
                            CountReg::PDF_PROTRUDE_CHARS,
                            if on { 2 } else { 0 },
                            global,
                        );
                    }
                    "expansion" => {
                        let on = !matches!(v, "false" | "none" | "0");
                        self.eqtb.set_count(
                            CountReg::PDF_ADJUST_SPACING,
                            if on { 2 } else { 0 },
                            global,
                        );
                    }
                    "activate" => {
                        let on = !v.contains("false");
                        let val = if on { 2 } else { 0 };
                        self.eqtb
                            .set_count(CountReg::PDF_PROTRUDE_CHARS, val, global);
                        self.eqtb
                            .set_count(CountReg::PDF_ADJUST_SPACING, val, global);
                    }
                    "stretch" => {
                        if let Ok(n) = v.parse::<i32>() {
                            self.eqtb.set_count(
                                CountReg::FONT_EXPAND_STRETCH,
                                n.clamp(0, 500),
                                global,
                            );
                        }
                    }
                    "shrink" => {
                        if let Ok(n) = v.parse::<i32>() {
                            self.eqtb.set_count(
                                CountReg::FONT_EXPAND_SHRINK,
                                n.clamp(0, 500),
                                global,
                            );
                        }
                    }
                    "step" => {
                        if let Ok(n) = v.parse::<i32>() {
                            self.eqtb
                                .set_count(CountReg::FONT_EXPAND_STEP, n.clamp(1, 100), global);
                        }
                    }
                    "factor" => {
                        if let Ok(n) = v.parse::<i32>() {
                            factor = n.clamp(0, 3000);
                        }
                    }
                    _ => {}
                }
            }
        }
        factor
    }

    fn assign_let_target(&mut self, target_id: CsId, rhs: Token, global: bool) {
        match rhs.kind {
            TokenKind::ControlSeq(src) => {
                let b = self.eqtb.cs(src);
                self.eqtb.set_cs(target_id, b, global);
            }
            TokenKind::Char {
                ch,
                cat: CatCode::Active,
            } => {
                let aid = self.interner.intern_active(ch);
                let b = self.eqtb.cs(aid);
                if matches!(b, CsBinding::Undefined) {
                    self.eqtb
                        .set_cs(target_id, CsBinding::LetChar(ch, CatCode::Active), global);
                } else {
                    self.eqtb.set_cs(target_id, b, global);
                }
            }
            TokenKind::Char { ch, cat } => {
                self.eqtb
                    .set_cs(target_id, CsBinding::LetChar(ch, cat), global);
            }
            _ => {}
        }
    }

    fn handle_arithmetic_op(&mut self, op: PrimId, global: bool) {
        let Some(tok) = self.next_expanded_token() else {
            return;
        };
        let TokenKind::ControlSeq(id) = tok.kind else {
            return;
        };

        enum RegTarget {
            Count(usize),
            Dimen(usize),
            Skip(usize),
            Muskip(usize),
        }

        let target = match self.eqtb.cs(id) {
            CsBinding::CountDef(i) => Some(RegTarget::Count(i as usize)),
            CsBinding::DimenDef(i) => Some(RegTarget::Dimen(i as usize)),
            CsBinding::SkipDef(i) => Some(RegTarget::Skip(i as usize)),
            CsBinding::MuskipDef(i) => Some(RegTarget::Muskip(i as usize)),
            CsBinding::Primitive(p) => match PrimId::from_u16(p) {
                Some(PrimId::Count) => Some(RegTarget::Count(
                    self.read_integer()
                        .clamp(0, (CountReg::TOTAL_SLOTS - 1) as i32) as usize,
                )),
                Some(PrimId::Dimen) => Some(RegTarget::Dimen(
                    self.read_integer()
                        .clamp(0, (DimenReg::TOTAL_SLOTS - 1) as i32) as usize,
                )),
                Some(PrimId::Skip) => Some(RegTarget::Skip(
                    self.read_integer()
                        .clamp(0, (SkipReg::TOTAL_SLOTS - 1) as i32) as usize,
                )),
                Some(PrimId::Muskip) => Some(RegTarget::Muskip(
                    self.read_integer()
                        .clamp(0, (MuskipReg::TOTAL_SLOTS - 1) as i32) as usize,
                )),
                _ => None,
            },
            _ => None,
        };

        let Some(reg) = target else {
            return;
        };
        let _ = self.try_consume_keyword("by");

        match (op, reg) {
            (PrimId::Advance, RegTarget::Count(i)) => {
                let d = self.read_integer();
                self.eqtb
                    .set_count(i, self.eqtb.count(i).saturating_add(d), global);
            }
            (PrimId::Multiply, RegTarget::Count(i)) => {
                let k = self.read_integer();
                self.eqtb
                    .set_count(i, self.eqtb.count(i).saturating_mul(k), global);
            }
            (PrimId::Divide, RegTarget::Count(i)) => {
                let k = self.read_integer();
                if k != 0 {
                    self.eqtb.set_count(i, self.eqtb.count(i) / k, global);
                }
            }
            (PrimId::Advance, RegTarget::Dimen(i)) => {
                let d = self.read_stream_dimen();
                self.eqtb.set_dimen(i, self.eqtb.dimen(i) + d, global);
            }
            (PrimId::Multiply, RegTarget::Dimen(i)) => {
                let k = self.read_integer();
                self.eqtb.set_dimen(
                    i,
                    Scaled::from_sp(self.eqtb.dimen(i).sp().saturating_mul(k)),
                    global,
                );
            }
            (PrimId::Divide, RegTarget::Dimen(i)) => {
                let k = self.read_integer();
                if k != 0 {
                    self.eqtb
                        .set_dimen(i, Scaled::from_sp(self.eqtb.dimen(i).sp() / k), global);
                }
            }
            (PrimId::Advance, RegTarget::Skip(i)) => {
                let g = self.read_stream_glue();
                let mut cur = self.eqtb.skip(i);
                cur.width += g.width;
                self.eqtb.set_skip(i, cur, global);
            }
            (PrimId::Multiply, RegTarget::Skip(i)) => {
                let k = self.read_integer();
                let mut cur = self.eqtb.skip(i);
                cur.width = Scaled::from_sp(cur.width.sp().saturating_mul(k));
                self.eqtb.set_skip(i, cur, global);
            }
            (PrimId::Divide, RegTarget::Skip(i)) => {
                let k = self.read_integer();
                if k != 0 {
                    let mut cur = self.eqtb.skip(i);
                    cur.width = Scaled::from_sp(cur.width.sp() / k);
                    self.eqtb.set_skip(i, cur, global);
                }
            }
            (PrimId::Advance, RegTarget::Muskip(i)) => {
                let g = self.read_stream_glue();
                let mut cur = self.eqtb.muskip(i);
                cur.width += g.width;
                self.eqtb.set_muskip(i, cur, global);
            }
            (PrimId::Multiply, RegTarget::Muskip(i)) => {
                let k = self.read_integer();
                let mut cur = self.eqtb.muskip(i);
                cur.width = Scaled::from_sp(cur.width.sp().saturating_mul(k));
                self.eqtb.set_muskip(i, cur, global);
            }
            (PrimId::Divide, RegTarget::Muskip(i)) => {
                let k = self.read_integer();
                if k != 0 {
                    let mut cur = self.eqtb.muskip(i);
                    cur.width = Scaled::from_sp(cur.width.sp() / k);
                    self.eqtb.set_muskip(i, cur, global);
                }
            }
            _ => {}
        }
    }

    fn read_rule_dimensions(&mut self) -> (Option<Scaled>, Option<Scaled>, Option<Scaled>) {
        let mut w = None;
        let mut h = None;
        let mut d = None;
        loop {
            if self.try_consume_keyword("width") {
                w = Some(self.read_stream_dimen());
            } else if self.try_consume_keyword("height") {
                h = Some(self.read_stream_dimen());
            } else if self.try_consume_keyword("depth") {
                d = Some(self.read_stream_dimen());
            } else {
                break;
            }
        }
        (w, h, d)
    }

    /// Executes a dynamic `\insert <n> \bgroup ... \egroup` group (where the closing `\egroup`
    /// may be produced via `\futurelet` + `\aftergroup\@foot`, as in `plain.tex`'s `\vfootnote`),
    /// collecting emitted footnote text cleanly without leaking internal register assignments.
    fn capture_dynamic_insert_text(&mut self) -> String {
        // Advance to opening `{` or `\bgroup`
        let base_level = self.eqtb.group_level();
        while let Some(tok) = self.next_expanded_token() {
            if matches!(
                tok.kind,
                TokenKind::Char {
                    cat: CatCode::Space,
                    ..
                }
            ) {
                continue;
            }
            if self.is_begin_group_token(&tok) {
                self.open_group();
                break;
            }
            return String::new();
        }

        let saved_hmode = self.in_hmode_hint;
        self.in_hmode_hint = true;
        let mut out = String::new();
        let mut safety = 0usize;
        while self.eqtb.group_level() > base_level && safety < 16_384 {
            safety += 1;
            let Some(cmd) = self.next_stomach_command() else {
                break;
            };
            match cmd {
                StomachCommand::Char { ch, .. } => out.push(ch),
                StomachCommand::Space { .. } | StomachCommand::HSkip { .. } => {
                    if !out.ends_with(' ') && !out.is_empty() {
                        out.push(' ');
                    }
                }
                _ => {}
            }
        }
        self.in_hmode_hint = saved_hmode;
        out.trim().to_string()
    }

    fn read_constructed_box(&mut self) -> Option<Arc<BoxRegData>> {
        while let Some(tok) = self.next_expanded_token() {
            match tok.kind {
                TokenKind::Char {
                    cat: CatCode::Space,
                    ..
                } => continue,
                TokenKind::ControlSeq(id) => match self.eqtb.cs(id) {
                    CsBinding::Primitive(p) => match PrimId::from_u16(p) {
                        Some(PrimId::Hbox) => return self.parse_explicit_box(false).map(Arc::new),
                        Some(PrimId::Vbox | PrimId::Vtop | PrimId::Vcenter) => {
                            return self.parse_explicit_box(true).map(Arc::new);
                        }
                        Some(PrimId::BoxUse) => {
                            let idx = self.read_integer().clamp(0, 4095) as usize;
                            let b = self.eqtb.box_reg(idx).cloned();
                            self.eqtb.set_box_reg(idx, None, false);
                            return b;
                        }
                        Some(PrimId::CopyBox) => {
                            let idx = self.read_integer().clamp(0, 4095) as usize;
                            return self.eqtb.box_reg(idx).cloned();
                        }
                        Some(PrimId::LastBox) => return None,
                        _ => return None,
                    },
                    _ => return None,
                },
                _ => return None,
            }
        }
        None
    }

    fn tokens_to_write_string(&self, tokens: &[Token]) -> String {
        let raw = self.tokens_to_serialized_tex(tokens);
        let nlc = self.eqtb.count(CountReg::NEWLINE_CHAR);
        if (0..=255).contains(&nlc) {
            let nl_ch = (nlc as u8) as char;
            if nl_ch != '\n' {
                return raw.chars().map(|c| if c == nl_ch { '\n' } else { c }).collect();
            }
        }
        raw
    }

    fn tokenize_read_line(
        &mut self,
        line_opt: Option<&str>,
        is_readline: bool,
        span: SourceSpan,
    ) -> Vec<Token> {
        let Some(line) = line_opt else {
            return if is_readline {
                Vec::new()
            } else {
                vec![Token::new(TokenKind::ControlSeq(self.par_cs), span)]
            };
        };
        if is_readline {
            let mut out = Self::str_to_other_tokens(line, span);
            let elc = self.eqtb.count(CountReg::ENDLINE_CHAR);
            if (0..=255).contains(&elc) {
                let ch = (elc as u8) as char;
                let cat = if ch == ' ' {
                    CatCode::Space
                } else {
                    CatCode::Other
                };
                out.push(Token::new(TokenKind::Char { ch, cat }, span));
            }
            return out;
        }
        let mut with_nl = String::from(line);
        with_nl.push('\n');
        let mut frame = InputFrame::from_scantokens(Arc::from(with_nl.as_bytes()), span.line.max(1));
        let mut out = Vec::new();
        while let Some(tok) = frame.next_raw_token(&self.eqtb, self.interner, self.par_cs) {
            out.push(tok);
        }
        out
    }

    fn parse_explicit_box(&mut self, is_vbox: bool) -> Option<BoxRegData> {
        let mut target_w: Option<Scaled> = None;
        if self.try_consume_keyword("to") {
            target_w = Some(self.read_stream_dimen());
        } else if self.try_consume_keyword("spread") {
            let _ = self.read_stream_dimen();
        }

        let raw_tokens = self.read_general_box_group();
        let expanded = self.expand_token_vec(raw_tokens);
        let plain_text = self.tokens_to_plain_text(&expanded);

        // Estimate natural metrics from current font `.tfm`
        let fk = self.eqtb.font();
        let mut nat_w = Scaled::ZERO;
        let mut max_h = Scaled::ZERO;
        let mut max_d = Scaled::ZERO;
        for ch in plain_text.chars() {
            if (ch as u32) <= 127 {
                let gm = self.fonts.glyph(fk, ch as u8);
                nat_w += gm.width;
                max_h = max_h.max(gm.height);
                max_d = max_d.max(gm.depth);
            }
        }
        if plain_text.is_empty() && !expanded.is_empty() {
            // E.g. `\setbox\strutbox=\hbox{\vrule height8.5pt depth3.5pt width0pt}`
            max_h = Scaled::from_pt_f64(8.5);
            max_d = Scaled::from_pt_f64(3.5);
        }

        Some(BoxRegData {
            is_vbox,
            width: target_w.unwrap_or(nat_w),
            height: max_h,
            depth: max_d,
            tokens: expanded,
            plain_text,
        })
    }

    /// Parses Plain TeX `\halign{<preamble>\cr <rows>\cr}` into `ColAlign`s and `TableRow`s!
    fn parse_halign_body(&mut self) -> (Vec<ColAlign>, Vec<TableRow>) {
        let body_tokens = self.read_general_box_group();
        let mut cursor = 0usize;

        // 1. Parse preamble up to first `\cr` or `\crcr`
        let mut col_templates: Vec<(Vec<Token>, Vec<Token>, ColAlign)> = Vec::new();
        let mut pre_u = Vec::new();
        let mut post_v = Vec::new();
        let mut seen_sharp = false;

        while cursor < body_tokens.len() {
            let tok = body_tokens[cursor];
            cursor += 1;
            if let TokenKind::ControlSeq(id) = tok.kind {
                if id == self.cr_cs || id == self.crcr_cs || self.interner.resolve(id) == "cr" || self.interner.resolve(id) == "crcr" {
                    break;
                }
            }
            match tok.kind {
                TokenKind::Char {
                    cat: CatCode::AlignTab,
                    ..
                } => {
                    let align = infer_template_align(&pre_u, &post_v, self.interner);
                    col_templates.push((
                        core::mem::take(&mut pre_u),
                        core::mem::take(&mut post_v),
                        align,
                    ));
                    seen_sharp = false;
                }
                TokenKind::Char {
                    cat: CatCode::Param,
                    ..
                } => {
                    seen_sharp = true;
                }
                _ => {
                    if !seen_sharp {
                        pre_u.push(tok);
                    } else {
                        post_v.push(tok);
                    }
                }
            }
        }
        let align = infer_template_align(&pre_u, &post_v, self.interner);
        col_templates.push((pre_u, post_v, align));

        let col_aligns: Vec<ColAlign> = col_templates.iter().map(|t| t.2).collect();
        let rows = self.parse_alignment_rows(&body_tokens[cursor..], Some(&col_templates));
        (col_aligns, rows)
    }

    fn parse_latex_tabular(&mut self, col_spec: &str) -> (Vec<ColAlign>, Vec<TableRow>) {
        let mut col_aligns = Vec::new();
        for ch in col_spec.chars() {
            match ch {
                'l' | 'p' | 'm' | 'b' => col_aligns.push(ColAlign::Left),
                'c' => col_aligns.push(ColAlign::Center),
                'r' => col_aligns.push(ColAlign::Right),
                _ => {}
            }
        }
        if col_aligns.is_empty() {
            col_aligns.push(ColAlign::Left);
        }

        let mut body_tokens = Vec::new();
        let mut env_depth = 1i32;
        while let Some(tok) = self.next_raw_token() {
            if let TokenKind::ControlSeq(id) = tok.kind {
                let name = self.interner.resolve(id);
                if name == "begin" {
                    let sub = self.read_braced_or_word_text();
                    if sub.trim().starts_with("tabular") {
                        env_depth += 1;
                    }
                    continue;
                } else if name == "end" {
                    let sub = self.read_braced_or_word_text();
                    if sub.trim().starts_with("tabular") {
                        env_depth -= 1;
                        if env_depth == 0 {
                            break;
                        }
                    }
                    continue;
                }
            }
            body_tokens.push(tok);
        }
        let rows = self.parse_alignment_rows(&body_tokens, None);
        (col_aligns, rows)
    }

    fn parse_alignment_rows(
        &mut self,
        tokens: &[Token],
        templates: Option<&[(Vec<Token>, Vec<Token>, ColAlign)]>,
    ) -> Vec<TableRow> {
        let mut rows: Vec<TableRow> = Vec::new();
        let mut cur_cells: Vec<Vec<Token>> = vec![Vec::new()];
        let mut i = 0usize;

        let flush_cells =
            |vm: &mut Self,
             cells: &mut Vec<Vec<Token>>,
             rows: &mut Vec<TableRow>,
             templates: Option<&[(Vec<Token>, Vec<Token>, ColAlign)]>| {
                if cells.iter().all(|c| {
                    c.iter().all(|t| {
                        matches!(
                            t.kind,
                            TokenKind::Char {
                                cat: CatCode::Space,
                                ..
                            }
                        )
                    })
                }) {
                    cells.clear();
                    cells.push(Vec::new());
                    return;
                }
                let mut built = Vec::with_capacity(cells.len());
                for (c_idx, raw_cell) in cells.drain(..).enumerate() {
                    let mut wrapped = Vec::new();
                    let mut omitted = false;
                    let mut clean_cell = raw_cell;
                    if let Some(first_non_sp) = clean_cell.iter().position(|t| {
                        !matches!(
                            t.kind,
                            TokenKind::Char {
                                cat: CatCode::Space,
                                ..
                            }
                        )
                    }) {
                        if let TokenKind::ControlSeq(id) = clean_cell[first_non_sp].kind {
                            if vm.interner.resolve(id) == "omit" {
                                omitted = true;
                                clean_cell.remove(first_non_sp);
                            }
                        }
                    }

                    if !omitted {
                        if let Some(tmpls) = templates {
                            let t_entry = tmpls
                                .get(c_idx)
                                .or_else(|| tmpls.last())
                                .cloned()
                                .unwrap_or_else(|| (Vec::new(), Vec::new(), ColAlign::Left));
                            wrapped.extend(t_entry.0);
                            wrapped.extend(clean_cell);
                            wrapped.extend(t_entry.1);
                        } else {
                            wrapped = clean_cell;
                        }
                    } else {
                        wrapped = clean_cell;
                    }

                    built.push(vm.eval_table_cell(wrapped));
                }
                rows.push(TableRow::Cells(built));
                cells.push(Vec::new());
            };

        while i < tokens.len() {
            let tok = tokens[i];
            i += 1;
            match tok.kind {
                TokenKind::Char {
                    cat: CatCode::AlignTab,
                    ..
                } => {
                    cur_cells.push(Vec::new());
                }
                TokenKind::ControlSeq(id) => {
                    let name = self.interner.resolve(id).to_string();
                    match name.as_str() {
                        "\\" | "cr" | "crcr" | "tabularnewline" => {
                            flush_cells(self, &mut cur_cells, &mut rows, templates);
                            // Skip optional `[2pt]` after `\\`
                            if i < tokens.len()
                                && matches!(tokens[i].kind, TokenKind::Char { ch: '[', .. })
                            {
                                while i < tokens.len() {
                                    let t2 = tokens[i];
                                    i += 1;
                                    if matches!(t2.kind, TokenKind::Char { ch: ']', .. }) {
                                        break;
                                    }
                                }
                            }
                        }
                        "hline" | "toprule" | "midrule" | "bottomrule" => {
                            flush_cells(self, &mut cur_cells, &mut rows, templates);
                            let thick = if matches!(name.as_str(), "toprule" | "bottomrule") {
                                Scaled::from_pt_f64(0.8)
                            } else {
                                Scaled::from_pt_f64(0.45)
                            };
                            rows.push(TableRow::Rule { thickness: thick });
                        }
                        "noalign" => {
                            flush_cells(self, &mut cur_cells, &mut rows, templates);
                            // Skip `{...}` group after `\noalign`, adding a rule if `\hrule` is inside
                            while i < tokens.len()
                                && matches!(
                                    tokens[i].kind,
                                    TokenKind::Char {
                                        cat: CatCode::Space,
                                        ..
                                    }
                                )
                            {
                                i += 1;
                            }
                            if i < tokens.len() && self.is_begin_group_token(&tokens[i]) {
                                i += 1;
                                let mut d = 1i32;
                                let mut has_hrule = false;
                                while i < tokens.len() && d > 0 {
                                    let nt = tokens[i];
                                    i += 1;
                                    if self.is_begin_group_token(&nt) {
                                        d += 1;
                                    } else if self.is_end_group_token(&nt) {
                                        d -= 1;
                                    } else if let TokenKind::ControlSeq(nid) = nt.kind {
                                        if self.interner.resolve(nid) == "hrule" {
                                            has_hrule = true;
                                        }
                                    }
                                }
                                if has_hrule {
                                    rows.push(TableRow::Rule {
                                        thickness: Scaled::from_pt_f64(0.45),
                                    });
                                }
                            }
                        }
                        _ => cur_cells.last_mut().unwrap().push(tok),
                    }
                }
                _ => cur_cells.last_mut().unwrap().push(tok),
            }
        }
        flush_cells(self, &mut cur_cells, &mut rows, templates);
        rows
    }

    fn eval_table_cell(&mut self, raw_tokens: Vec<Token>) -> TableCell {
        // Isolate `self.input_stack` so cell evaluation can NEVER read past `raw_tokens`
        // into tokens following `\end{tabular}` / `\halign`!
        let saved_stack = core::mem::take(&mut self.input_stack);
        let saved_hmode = self.in_hmode_hint;
        self.open_group();
        self.in_hmode_hint = true;
        self.push_tokens(raw_tokens);

        let mut segments: Vec<TableCellSegment> = Vec::new();
        let mut cur_text = String::new();
        let mut cur_bold = false;
        let mut seen_content = false;
        let mut safety = 0usize;

        while !self.input_stack.is_empty() && safety < 4_096 {
            safety += 1;
            let Some(cmd) = self.next_stomach_command() else {
                break;
            };
            match cmd {
                StomachCommand::Char { ch, font, .. } => {
                    let is_bold = matches!(font.style, FontStyle::Bold | FontStyle::BoldItalic);
                    if !cur_text.is_empty() && cur_bold != is_bold {
                        segments.push(TableCellSegment::Text {
                            text: core::mem::take(&mut cur_text),
                            bold: cur_bold,
                        });
                    }
                    cur_bold = is_bold;
                    cur_text.push(ch);
                    seen_content = true;
                }
                StomachCommand::Space { .. } => {
                    if seen_content && !cur_text.ends_with(' ') {
                        cur_text.push(' ');
                    }
                }
                StomachCommand::InlineMath { nodes, .. } => {
                    if !cur_text.is_empty() {
                        segments.push(TableCellSegment::Text {
                            text: core::mem::take(&mut cur_text),
                            bold: cur_bold,
                        });
                    }
                    if !nodes.is_empty() {
                        segments.push(TableCellSegment::Math(nodes));
                        seen_content = true;
                    }
                }
                StomachCommand::CodeInline { text, .. } => {
                    cur_text.push_str(&text);
                    seen_content = true;
                }
                _ => {}
            }
        }

        if !cur_text.is_empty() {
            let trimmed_end = cur_text.trim_end().to_string();
            if !trimmed_end.is_empty() {
                segments.push(TableCellSegment::Text {
                    text: trimmed_end,
                    bold: cur_bold,
                });
            }
        } else if let Some(TableCellSegment::Text { text, .. }) = segments.last_mut() {
            let trimmed = text.trim_end().to_string();
            *text = trimmed;
        }

        self.input_stack = saved_stack;
        self.close_group();
        self.in_hmode_hint = saved_hmode;

        TableCell {
            segments,
            col_span: 1,
            align_override: None,
        }
    }

    fn peek_is_begin_group(&mut self) -> bool {
        while let Some(tok) = self.next_expanded_token() {
            if matches!(
                tok.kind,
                TokenKind::Char {
                    cat: CatCode::Space,
                    ..
                }
            ) {
                continue;
            }
            let is_bg = self.is_begin_group_token(&tok);
            self.push_tokens(vec![tok]);
            return is_bg;
        }
        false
    }

    /// Page geometry of the standard classes (article, report, book) as size10/11/12.clo
    /// compute it: \textwidth from the point size capped by the paper, \textheight a whole
    /// number of baselines plus \topskip, margins truncated to whole points (\@settopoint).
    pub fn apply_standard_class_geometry(&mut self, twocolumn: bool, twoside: bool) {
        const PT: i64 = 65_536;
        const INCH: i64 = 4_736_286;
        let size = self.base_font_pt.round() as i64;
        let (base_tw, bls, parindent_one, em) = match size {
            11 => (360 * PT, Scaled::from_pt_f64(13.6).sp() as i64, 17 * PT, Scaled::from_pt_f64(10.95).sp() as i64),
            12 => (390 * PT, Scaled::from_pt_f64(14.5).sp() as i64, Scaled::from_pt_f64(17.61).sp() as i64, Scaled::from_pt_f64(11.74).sp() as i64),
            _ => (345 * PT, 12 * PT, 15 * PT, 10 * PT),
        };
        let topskip = size.clamp(9, 12) * PT;
        let pw = self.eqtb.dimen(DimenReg::PDF_PAGE_WIDTH).sp() as i64;
        let ph = self.eqtb.dimen(DimenReg::PDF_PAGE_HEIGHT).sp() as i64;
        let settopoint = |v: i64| (v / PT) * PT;

        let room = pw - 2 * INCH;
        let tw = settopoint(if twocolumn { (2 * base_tw).min(room) } else { base_tw.min(room) });
        let lines = ((ph - 2 * INCH - (3 * INCH) / 2) / bls).max(1);
        let th = lines * bls + topskip;
        let side = if twoside {
            (pw - tw) * 2 / 5 - INCH
        } else {
            (pw - tw) / 2 - INCH
        };
        let oddsidemargin = settopoint(side);
        let (headheight, headsep, footskip) = (12 * PT, 25 * PT, 30 * PT);
        let mut topmargin = ph - 2 * INCH - headheight - headsep - th - footskip;
        topmargin -= topmargin / 2;
        let topmargin = settopoint(topmargin);
        let colsep = 10 * PT;

        let to_scaled = |v: i64| Scaled::from_sp(v.clamp(0, i32::MAX as i64) as i32);
        self.eqtb
            .set_count(CountReg::COLUMN_COUNT, if twocolumn { 2 } else { 1 }, true);
        // article.cls: \if@twocolumn ... \flushbottom \else ... \raggedbottom \fi
        self.eqtb.set_count(CountReg::FLUSH_BOTTOM, i32::from(twocolumn), true);
        self.eqtb.set_dimen(DimenReg::HOFFSET, to_scaled(INCH + oddsidemargin), true);
        self.eqtb.set_dimen(DimenReg::VOFFSET, to_scaled(INCH + topmargin + headheight + headsep), true);
        self.eqtb.set_dimen(DimenReg::FULL_TEXTWIDTH, to_scaled(tw), true);
        self.eqtb.set_dimen(DimenReg::COLUMN_SEP, to_scaled(colsep), true);
        self.eqtb.set_dimen(
            DimenReg::HSIZE,
            to_scaled(if twocolumn { (tw - colsep) / 2 } else { tw }),
            true,
        );
        self.eqtb.set_dimen(DimenReg::VSIZE, to_scaled(th), true);
        self.eqtb.set_dimen(
            DimenReg::PARINDENT,
            to_scaled(if twocolumn { em } else { parindent_one }),
            true,
        );
        let mut ts = self.eqtb.skip(SkipReg::TOPSKIP);
        ts.width = to_scaled(topskip);
        self.eqtb.set_skip(SkipReg::TOPSKIP, ts, true);
    }

    pub fn apply_conference_twocolumn_geometry(&mut self) {
        let pw = self.eqtb.dimen(DimenReg::PDF_PAGE_WIDTH);
        let ph = self.eqtb.dimen(DimenReg::PDF_PAGE_HEIGHT);
        let h_margin = Scaled::from_pt_f64(48.98); // ~0.68in (`IEEEtran` / `icml` two-column standard)
        let v_margin = Scaled::from_pt_f64(54.20); // ~0.75in
        let col_sep = Scaled::from_pt_f64(18.0);
        let full_tw = pw - h_margin - h_margin;
        let col_w = Scaled::from_sp((full_tw.sp() - col_sep.sp()) / 2);

        self.eqtb.set_count(CountReg::COLUMN_COUNT, 2, true);
        self.eqtb.set_dimen(DimenReg::HOFFSET, h_margin, true);
        self.eqtb.set_dimen(DimenReg::VOFFSET, v_margin, true);
        self.eqtb.set_dimen(DimenReg::COLUMN_SEP, col_sep, true);
        self.eqtb.set_dimen(DimenReg::FULL_TEXTWIDTH, full_tw, true);
        self.eqtb.set_dimen(DimenReg::HSIZE, col_w, true);
        self.eqtb.set_dimen(DimenReg::VSIZE, ph - v_margin - v_margin, true);
        self.eqtb
            .set_dimen(DimenReg::PARINDENT, Scaled::from_pt_f64(10.0), true);
    }

    fn apply_hypersetup_str(&mut self, cfg: &str) {
        for kv in cfg.split(',') {
            let item = kv.trim();
            if item == "colorlinks" {
                self.hyperref_cfg.colorlinks = true;
                continue;
            }
            if let Some((k_raw, v_raw)) = item.split_once('=') {
                let k = k_raw.trim();
                let v = v_raw.trim().trim_matches(|c| c == '{' || c == '}');
                match k {
                    "colorlinks" => {
                        self.hyperref_cfg.colorlinks = v != "false";
                    }
                    "linkcolor" => {
                        self.hyperref_cfg.link_rgba = self.color_palette.resolve(v);
                    }
                    "citecolor" => {
                        self.hyperref_cfg.cite_rgba = self.color_palette.resolve(v);
                    }
                    "urlcolor" | "filecolor" => {
                        self.hyperref_cfg.url_rgba = self.color_palette.resolve(v);
                    }
                    "allcolors" => {
                        let c = self.color_palette.resolve(v);
                        self.hyperref_cfg.link_rgba = c;
                        self.hyperref_cfg.cite_rgba = c;
                        self.hyperref_cfg.url_rgba = c;
                    }
                    _ => {}
                }
            }
        }
    }

    fn emit_hyperlink_with_text(
        &mut self,
        target: LinkTarget,
        text: &str,
        color_rgba: u32,
        typewriter: bool,
        span: SourceSpan,
    ) -> Option<StomachCommand> {
        let end_id = self.interner.intern("__ferritex_endlink");
        let mut seq = Vec::with_capacity(text.len() + 10);
        seq.push(Token::new(
            TokenKind::Char {
                ch: '{',
                cat: CatCode::BeginGroup,
            },
            span,
        ));
        if typewriter {
            let tt_id = self.interner.intern("ttfamily");
            seq.push(Token::new(TokenKind::ControlSeq(tt_id), span));
        }
        if self.hyperref_cfg.colorlinks {
            let color_id = self.interner.intern("color");
            let hex = format!(
                "#{:02x}{:02x}{:02x}",
                (color_rgba >> 24) & 0xff,
                (color_rgba >> 16) & 0xff,
                (color_rgba >> 8) & 0xff
            );
            seq.push(Token::new(TokenKind::ControlSeq(color_id), span));
            seq.push(Token::new(
                TokenKind::Char {
                    ch: '{',
                    cat: CatCode::BeginGroup,
                },
                span,
            ));
            seq.extend(Self::str_to_other_tokens(&hex, span));
            seq.push(Token::new(
                TokenKind::Char {
                    ch: '}',
                    cat: CatCode::EndGroup,
                },
                span,
            ));
        }
        for ch in text.chars() {
            let cat = if ch == ' ' {
                CatCode::Space
            } else {
                CatCode::Other
            };
            seq.push(Token::new(TokenKind::Char { ch, cat }, span));
        }
        seq.push(Token::new(
            TokenKind::Char {
                ch: '}',
                cat: CatCode::EndGroup,
            },
            span,
        ));
        seq.push(Token::new(TokenKind::ControlSeq(end_id), span));
        self.push_tokens(seq);
        self.in_hmode_hint = true;

        let border = if self.hyperref_cfg.colorlinks {
            None
        } else {
            Some(color_rgba)
        };
        Some(StomachCommand::StartLink {
            target,
            border_rgba: border,
            span,
        })
    }

    fn infer_kind_from_label_prefix(key: &str) -> String {
        let lower = key.to_ascii_lowercase();
        if lower.starts_with("sec:") || lower.starts_with("subsec:") {
            String::from("Section")
        } else if lower.starts_with("fig:") || lower.starts_with("subfig:") {
            String::from("Figure")
        } else if lower.starts_with("tab:") {
            String::from("Table")
        } else if lower.starts_with("eq:") || lower.starts_with("eqn:") {
            String::from("Equation")
        } else if lower.starts_with("lem:") {
            String::from("Lemma")
        } else if lower.starts_with("def:") || lower.starts_with("defn:") {
            String::from("Definition")
        } else if lower.starts_with("cor:") {
            String::from("Corollary")
        } else if lower.starts_with("alg:") {
            String::from("Algorithm")
        } else if lower.starts_with("app:") {
            String::from("Appendix")
        } else if lower.starts_with("lst:") || lower.starts_with("code:") {
            String::from("Listing")
        } else {
            String::from("Theorem")
        }
    }

    fn format_cleveref(&self, keys_raw: &str, capitalize: bool) -> (String, Option<String>) {
        let keys: Vec<&str> = keys_raw
            .split(',')
            .map(|k| k.trim())
            .filter(|k| !k.is_empty())
            .collect();
        if keys.is_empty() {
            return (String::from("??"), None);
        }
        let first_key = Some(keys[0].to_string());
        let kind_of = |k: &str| -> String {
            self.label_kinds
                .get(k)
                .cloned()
                .unwrap_or_else(|| Self::infer_kind_from_label_prefix(k))
        };
        let kind = kind_of(keys[0]);
        // Support heterogeneous `\Cref{alg:vqe,lst:kernel,app:bounds}` ("Algorithm 1, Listing 1, and Appendix A")
        if keys.len() > 1 && keys.iter().any(|k| kind_of(k) != kind) {
            let parts: Vec<String> = keys
                .iter()
                .map(|k| self.format_cleveref(k, capitalize).0)
                .collect();
            let joined = match parts.len() {
                2 => format!("{} and {}", parts[0], parts[1]),
                _ => format!(
                    "{}, and {}",
                    parts[..parts.len() - 1].join(", "),
                    parts[parts.len() - 1]
                ),
            };
            return (joined, first_key);
        }

        let plural = keys.len() > 1;
        let base_word = match (kind.as_str(), capitalize, plural) {
            ("Equation", true, false) => "Equation",
            ("Equation", true, true) => "Equations",
            ("Equation", false, false) => "eq.",
            ("Equation", false, true) => "eqs.",
            ("Figure", true, false) => "Figure",
            ("Figure", true, true) => "Figures",
            ("Figure", false, false) => "fig.",
            ("Figure", false, true) => "figs.",
            ("Table", true, false) => "Table",
            ("Table", true, true) => "Tables",
            ("Table", false, false) => "table",
            ("Table", false, true) => "tables",
            ("Section", true, false) => "Section",
            ("Section", true, true) => "Sections",
            ("Section", false, false) => "section",
            ("Section", false, true) => "sections",
            (other, true, false) => other,
            (other, true, true) => {
                if other.ends_with('y') {
                    return (
                        format!(
                            "{}ies {}",
                            &other[..other.len() - 1],
                            self.join_ref_numbers(&keys, false)
                        ),
                        first_key,
                    );
                }
                return (
                    format!("{other}s {}", self.join_ref_numbers(&keys, false)),
                    first_key,
                );
            }
            (other, false, false) => {
                return (
                    format!(
                        "{} {}",
                        other.to_ascii_lowercase(),
                        self.join_ref_numbers(&keys, false)
                    ),
                    first_key,
                );
            }
            (other, false, true) => {
                return (
                    format!(
                        "{}s {}",
                        other.to_ascii_lowercase(),
                        self.join_ref_numbers(&keys, false)
                    ),
                    first_key,
                );
            }
        };

        let is_eq = kind == "Equation";
        let nums = self.join_ref_numbers(&keys, is_eq);
        (format!("{base_word} {nums}"), first_key)
    }

    fn join_ref_numbers(&self, keys: &[&str], parens: bool) -> String {
        let fmt_one = |k: &str| -> String {
            let v = self
                .labels
                .get(k)
                .cloned()
                .unwrap_or_else(|| String::from("??"));
            if parens {
                format!("({v})")
            } else {
                v
            }
        };
        match keys.len() {
            0 => String::new(),
            1 => fmt_one(keys[0]),
            2 => format!("{} and {}", fmt_one(keys[0]), fmt_one(keys[1])),
            _ => {
                let head: Vec<String> = keys[..keys.len() - 1].iter().map(|k| fmt_one(k)).collect();
                format!("{}, and {}", head.join(", "), fmt_one(keys[keys.len() - 1]))
            }
        }
    }

    fn build_includegraphics_cmd(
        &mut self,
        opt_s: &str,
        raw_file: &str,
        span: SourceSpan,
    ) -> StomachCommand {
        let mut req_w: Option<Scaled> = None;
        let mut req_h: Option<Scaled> = None;
        let mut scale = 1.0f64;
        let mut angle_deg = 0.0f64;
        let mut page_num = 1u32;
        let mut keep_aspect = false;

        for item in opt_s.split(',') {
            let trimmed = item.trim();
            if trimmed == "keepaspectratio" {
                keep_aspect = true;
                continue;
            }
            if let Some((k_raw, v_raw)) = trimmed.split_once('=') {
                let k = k_raw.trim();
                let v = v_raw.trim();
                match k {
                    "width" => req_w = Some(self.parse_dimen_from_str(v)),
                    "height" | "totalheight" => req_h = Some(self.parse_dimen_from_str(v)),
                    "scale" => scale = v.parse::<f64>().unwrap_or(1.0),
                    "angle" => angle_deg = v.parse::<f64>().unwrap_or(0.0),
                    "page" => page_num = v.parse::<u32>().unwrap_or(1).max(1),
                    "keepaspectratio" => keep_aspect = v != "false",
                    _ => {}
                }
            }
        }

        let (resolved_path, nat_w, nat_h, _) = self.resolve_and_measure_graphic(raw_file, span);
        let (width, height) =
            Self::compute_scaled_dimensions(nat_w, nat_h, req_w, req_h, scale, keep_aspect);
        let angle_milli_deg = (angle_deg * 1000.0).round() as i32;
        let memo_key = det_hash128(&(
            "includegraphics",
            &resolved_path,
            width.sp(),
            height.sp(),
            page_num,
            angle_milli_deg,
        ));

        StomachCommand::IncludeImage {
            asset_path: resolved_path,
            width,
            height,
            page_num,
            angle_milli_deg,
            memo_key,
            span,
        }
    }

    fn resolve_and_measure_graphic(
        &mut self,
        raw_file: &str,
        span: SourceSpan,
    ) -> (String, Scaled, Scaled, u32) {
        if let Some(found) = self.try_resolve_graphic(raw_file) {
            return found;
        }
        let clean = raw_file.trim().trim_matches('"');
        self.report(
            Severity::Error,
            span,
            format!("File `{clean}' not found (or not a supported PDF, PNG or JPEG image)"),
        );
        (
            clean.to_string(),
            Scaled::from_pt_int(160),
            Scaled::from_pt_int(100),
            1,
        )
    }

    fn try_resolve_graphic(&self, raw_file: &str) -> Option<(String, Scaled, Scaled, u32)> {
        let clean = raw_file.trim().trim_matches('"');
        let has_ext = clean
            .rsplit('/')
            .next()
            .unwrap_or(clean)
            .contains('.');
        let exts: &[&str] = if has_ext {
            &[""]
        } else {
            &[".pdf", ".png", ".jpg", ".jpeg", ""]
        };

        let mut prefixes = Vec::with_capacity(self.graphics_paths.len() + 1);
        prefixes.push(String::new());
        for gp in &self.graphics_paths {
            prefixes.push(gp.clone());
        }

        for pref in &prefixes {
            for ext in exts {
                let cand = format!("{pref}{clean}{ext}");
                if let Some(bytes) = self.vfs.read_file(&cand) {
                    if let Some(meta) = inspect_graphic_bytes(&bytes) {
                        return Some((
                            cand,
                            meta.natural_width,
                            meta.natural_height,
                            meta.page_count,
                        ));
                    }
                }
            }
        }
        None
    }

    fn compute_scaled_dimensions(
        nat_w: Scaled,
        nat_h: Scaled,
        req_w: Option<Scaled>,
        req_h: Option<Scaled>,
        scale: f64,
        keep_aspect: bool,
    ) -> (Scaled, Scaled) {
        let nw = nat_w.to_pt_f64().max(1.0);
        let nh = nat_h.to_pt_f64().max(1.0);
        let (mut w_pt, mut h_pt) = match (req_w, req_h) {
            (Some(w), Some(h)) => {
                let rw = w.to_pt_f64().max(1.0);
                let rh = h.to_pt_f64().max(1.0);
                if keep_aspect {
                    let s = (rw / nw).min(rh / nh);
                    (nw * s, nh * s)
                } else {
                    (rw, rh)
                }
            }
            (Some(w), None) => {
                let rw = w.to_pt_f64().max(1.0);
                (rw, nh * (rw / nw))
            }
            (None, Some(h)) => {
                let rh = h.to_pt_f64().max(1.0);
                (nw * (rh / nh), rh)
            }
            (None, None) => (nw, nh),
        };
        if (scale - 1.0).abs() > 1e-6 {
            w_pt *= scale;
            h_pt *= scale;
        }
        (
            Scaled::from_pt_f64(w_pt.max(2.0)),
            Scaled::from_pt_f64(h_pt.max(2.0)),
        )
    }

    fn read_raw_tikz_env_body(&mut self) -> String {
        let mut body_toks = Vec::new();
        let mut depth = 1i32;
        while let Some(tok) = self.next_raw_token() {
            if let TokenKind::ControlSeq(id) = tok.kind {
                let name = self.interner.resolve(id).to_string();
                if name == "begin" {
                    let sub = self.read_braced_or_word_text();
                    if sub.trim() == "tikzpicture" {
                        depth += 1;
                    }
                    continue;
                } else if name == "end" {
                    let sub = self.read_braced_or_word_text();
                    if sub.trim() == "tikzpicture" {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    continue;
                }
            }
            body_toks.push(tok);
        }
        self.tokens_to_serialized_tex(&body_toks)
    }

    fn build_tikz_stomach_command(
        &mut self,
        pic_opts: Option<&str>,
        body_str: &str,
        span: SourceSpan,
    ) -> StomachCommand {
        let base_color = self.eqtb.color_rgba();
        let diagram = compile_tikzpicture(pic_opts, body_str, &self.color_palette, base_color);
        let mut evaluated_labels = Vec::with_capacity(diagram.labels.len());

        for lb in &diagram.labels {
            let cell = self.eval_tex_snippet_to_cell(&lb.raw_tex);
            evaluated_labels.push((lb.clone(), cell));
        }

        let memo_key = det_hash128(&(
            "tikzpicture",
            pic_opts.unwrap_or(""),
            body_str,
            base_color,
            self.eqtb.font().size_sp.sp(),
        ));

        StomachCommand::TikzDiagram {
            diagram,
            evaluated_labels,
            memo_key,
            span,
        }
    }

    fn eval_tex_snippet_to_cell(&mut self, snippet: &str) -> TableCell {
        let saved_stack = core::mem::take(&mut self.input_stack);
        self.input_stack.push(InputFrame::from_scantokens(
            Arc::from(snippet.as_bytes()),
            1,
        ));
        let mut toks = Vec::new();
        while let Some(t) = self.next_raw_token() {
            toks.push(t);
        }
        self.input_stack = saved_stack;
        self.eval_table_cell(toks)
    }

    #[inline]
    fn simple_math_node(kind: MathAtomKind, span: SourceSpan) -> MathNode {
        MathNode {
            nucleus: MathAtom { kind, span },
            sup: None,
            sub: None,
            span,
        }
    }

    /// Reads raw inline `\verb*<d>...<d>` or `\lstinline<d>...<d>` / `\lstinline{...}` directly
    /// from the top `InputFrame::Source` byte stream so `# % $ _ & { } \` never trigger catcodes!
    fn read_raw_verb_inline(&mut self, allow_braces: bool) -> String {
        if let Some(InputFrame::Source {
            bytes,
            pos,
            line,
            state,
            ..
        }) = self.input_stack.last_mut()
        {
            let len = bytes.len();
            while *pos < len && (bytes[*pos] == b' ' || bytes[*pos] == b'\t') {
                *pos += 1;
            }
            let show_spaces = if *pos < len && bytes[*pos] == b'*' {
                *pos += 1;
                true
            } else {
                false
            };
            while *pos < len && (bytes[*pos] == b' ' || bytes[*pos] == b'\t') {
                *pos += 1;
            }
            if *pos >= len {
                return String::new();
            }
            let delim = bytes[*pos];
            *pos += 1;
            let start = *pos;
            if allow_braces && delim == b'{' {
                let mut depth = 1i32;
                while *pos < len && depth > 0 {
                    let b = bytes[*pos];
                    *pos += 1;
                    if b == b'\n' {
                        *line += 1;
                    } else if b == b'{' {
                        depth += 1;
                    } else if b == b'}' {
                        depth -= 1;
                    }
                }
                let end = (*pos).saturating_sub(1).max(start);
                *state = ScannerState::MidLine;
                return String::from_utf8_lossy(&bytes[start..end]).into_owned();
            } else {
                while *pos < len && bytes[*pos] != delim {
                    if bytes[*pos] == b'\n' {
                        *line += 1;
                    }
                    *pos += 1;
                }
                let end = *pos;
                if *pos < len && bytes[*pos] == delim {
                    *pos += 1;
                }
                *state = ScannerState::MidLine;
                let mut s = String::from_utf8_lossy(&bytes[start..end]).into_owned();
                if show_spaces {
                    s = s.replace(' ', "\u{2423}");
                }
                return s;
            }
        }

        // Token-frame fallback (e.g. `\verb` inside a macro or table cell)
        let Some(first) = self.next_raw_token() else {
            return String::new();
        };
        if allow_braces && self.is_begin_group_token(&first) {
            let grp = self.read_balanced_group_already_opened();
            return self.tokens_to_serialized_tex(&grp);
        }
        let delim_kind = first.kind;
        let mut collected = Vec::new();
        while let Some(t) = self.next_raw_token() {
            if t.kind == delim_kind {
                break;
            }
            collected.push(t);
        }
        self.tokens_to_serialized_tex(&collected)
    }

    /// Reads optional raw `[...]` options immediately following `\begin{lstlisting}` or `\lstinline`
    /// without letting `%` or `#` inside `caption={...}` break scanning.
    fn try_read_raw_lstlisting_brackets(&mut self) -> Option<String> {
        if let Some(InputFrame::Source {
            bytes,
            pos,
            line,
            state,
            ..
        }) = self.input_stack.last_mut()
        {
            let len = bytes.len();
            let saved_pos = *pos;
            while *pos < len && (bytes[*pos] == b' ' || bytes[*pos] == b'\t') {
                *pos += 1;
            }
            if *pos < len && bytes[*pos] == b'[' {
                *pos += 1;
                let start = *pos;
                let mut brace_depth = 0i32;
                while *pos < len {
                    let b = bytes[*pos];
                    *pos += 1;
                    if b == b'\n' {
                        *line += 1;
                    } else if b == b'{' {
                        brace_depth += 1;
                    } else if b == b'}' {
                        brace_depth = (brace_depth - 1).max(0);
                    } else if b == b']' && brace_depth == 0 {
                        let end = *pos - 1;
                        *state = ScannerState::MidLine;
                        return Some(String::from_utf8_lossy(&bytes[start..end]).into_owned());
                    }
                }
                return Some(String::from_utf8_lossy(&bytes[start..*pos]).into_owned());
            } else {
                *pos = saved_pos;
                return None;
            }
        }
        self.try_read_bracket_tokens()
            .map(|t| self.tokens_to_serialized_tex(&t))
    }

    fn parse_lstlisting_options(&self, opts: &str) -> (Option<String>, Option<String>, bool) {
        let mut caption = None;
        let mut label = None;
        let mut line_numbers = false;

        let mut items = Vec::new();
        let mut cur = String::new();
        let mut depth = 0i32;
        for ch in opts.chars() {
            match ch {
                '{' => {
                    depth += 1;
                    cur.push(ch);
                }
                '}' => {
                    depth = (depth - 1).max(0);
                    cur.push(ch);
                }
                ',' if depth == 0 => {
                    items.push(core::mem::take(&mut cur));
                }
                _ => cur.push(ch),
            }
        }
        if !cur.trim().is_empty() {
            items.push(cur);
        }

        for kv in items {
            if let Some((k_raw, v_raw)) = kv.split_once('=') {
                let k = k_raw.trim();
                let v = v_raw.trim().trim_matches(|c| c == '{' || c == '}').trim();
                match k {
                    "caption" | "title" => {
                        if !v.is_empty() {
                            caption = Some(v.to_string());
                        }
                    }
                    "label" => {
                        if !v.is_empty() {
                            label = Some(v.to_string());
                        }
                    }
                    "numbers" => {
                        line_numbers = v != "none" && v != "false";
                    }
                    _ => {}
                }
            } else if kv.trim() == "linenos" {
                line_numbers = true;
            }
        }
        (caption, label, line_numbers)
    }

    /// Scans `\begin{verbatim}...\end{verbatim}` or `\begin{lstlisting}...\end{lstlisting}` raw bytes
    /// directly from the source frame so `# % $ _ & { } \` and leading spaces are preserved intact.
    fn read_raw_verbatim_env(&mut self, env_name: &str) -> Vec<String> {
        let end_tag = format!("\\end{{{env_name}}}");
        if let Some(InputFrame::Source {
            bytes,
            pos,
            line,
            state,
            ..
        }) = self.input_stack.last_mut()
        {
            let start = *pos;
            let tail = &bytes[start..];
            let needle = end_tag.as_bytes();
            let rel_end = tail
                .windows(needle.len())
                .position(|w| w == needle)
                .unwrap_or(tail.len());
            let body_bytes = &tail[..rel_end];
            let new_pos = (start + rel_end + needle.len()).min(bytes.len());
            let nl_count = bytes[start..new_pos].iter().filter(|&&b| b == b'\n').count() as u32;
            *pos = new_pos;
            *line += nl_count;
            *state = ScannerState::SkipBlanks;

            let raw_str = String::from_utf8_lossy(body_bytes);
            let mut lines: Vec<String> = raw_str
                .split('\n')
                .map(|l| l.trim_end_matches('\r').replace('\t', "    "))
                .collect();
            if lines.first().map_or(false, |l| l.trim().is_empty()) {
                lines.remove(0);
            }
            if lines.last().map_or(false, |l| l.trim().is_empty()) {
                lines.pop();
            }
            return lines;
        }

        // Token-frame fallback
        let mut raw_toks = Vec::new();
        while let Some(t) = self.next_raw_token() {
            if let TokenKind::ControlSeq(id) = t.kind {
                if self.interner.resolve(id) == "end" {
                    let sub = self.read_braced_or_word_text();
                    if sub.trim() == env_name {
                        break;
                    }
                }
            }
            raw_toks.push(t);
        }
        self.tokens_to_serialized_tex(&raw_toks)
            .lines()
            .map(|l| l.to_string())
            .collect()
    }

    /// Parses `\begin{algorithmic}[1] ... \end{algorithmic}` (`algorithmic` + `algpseudocode`),
    /// producing structured pseudocode lines with nesting, bold keywords, `$math$`, and `▷` comments.
    fn parse_algorithmic_env(&mut self, numbered: bool) -> Vec<AlgorithmicLine> {
        let mut raw_tokens = Vec::new();
        let mut env_depth = 1i32;
        while let Some(tok) = self.next_raw_token() {
            if let TokenKind::ControlSeq(id) = tok.kind {
                let cname = self.interner.resolve(id).to_string();
                if cname == "begin" {
                    let sub = self.read_braced_or_word_text();
                    if sub.trim() == "algorithmic" {
                        env_depth += 1;
                    } else {
                        let begin_id = self.interner.intern("begin");
                        raw_tokens.push(Token::new(TokenKind::ControlSeq(begin_id), tok.span));
                        raw_tokens.push(Token::new(
                            TokenKind::Char {
                                ch: '{',
                                cat: CatCode::BeginGroup,
                            },
                            tok.span,
                        ));
                        raw_tokens.extend(Self::str_to_other_tokens(sub.trim(), tok.span));
                        raw_tokens.push(Token::new(
                            TokenKind::Char {
                                ch: '}',
                                cat: CatCode::EndGroup,
                            },
                            tok.span,
                        ));
                    }
                    continue;
                } else if cname == "end" {
                    let sub = self.read_braced_or_word_text();
                    if sub.trim() == "algorithmic" {
                        env_depth -= 1;
                        if env_depth == 0 {
                            break;
                        }
                    } else {
                        let end_id = self.interner.intern("end");
                        raw_tokens.push(Token::new(TokenKind::ControlSeq(end_id), tok.span));
                        raw_tokens.push(Token::new(
                            TokenKind::Char {
                                ch: '{',
                                cat: CatCode::BeginGroup,
                            },
                            tok.span,
                        ));
                        raw_tokens.extend(Self::str_to_other_tokens(sub.trim(), tok.span));
                        raw_tokens.push(Token::new(
                            TokenKind::Char {
                                ch: '}',
                                cat: CatCode::EndGroup,
                            },
                            tok.span,
                        ));
                    }
                    continue;
                }
            }
            raw_tokens.push(tok);
        }

        let is_stmt_cs = |name: &str| -> bool {
            matches!(
                name,
                "Require"
                    | "REQUIRE"
                    | "Input"
                    | "INPUT"
                    | "Ensure"
                    | "ENSURE"
                    | "Output"
                    | "OUTPUT"
                    | "State"
                    | "STATE"
                    | "Statex"
                    | "STATEX"
                    | "If"
                    | "IF"
                    | "ElsIf"
                    | "ELSIF"
                    | "Else"
                    | "ELSE"
                    | "EndIf"
                    | "ENDIF"
                    | "For"
                    | "FOR"
                    | "ForAll"
                    | "FORALL"
                    | "EndFor"
                    | "ENDFOR"
                    | "While"
                    | "WHILE"
                    | "EndWhile"
                    | "ENDWHILE"
                    | "Repeat"
                    | "REPEAT"
                    | "Until"
                    | "UNTIL"
                    | "Function"
                    | "FUNCTION"
                    | "EndFunction"
                    | "ENDFUNCTION"
                    | "Procedure"
                    | "PROCEDURE"
                    | "EndProcedure"
                    | "ENDPROCEDURE"
                    | "Return"
                    | "RETURN"
            )
        };

        // Group raw_tokens into `(cmd_name, arg_tokens)` statements
        let mut stmts: Vec<(String, Vec<Token>)> = Vec::new();
        let mut i = 0usize;
        while i < raw_tokens.len() {
            let tok = raw_tokens[i];
            if let TokenKind::ControlSeq(id) = tok.kind {
                let name = self.interner.resolve(id).to_string();
                if is_stmt_cs(&name) {
                    stmts.push((name, Vec::new()));
                    i += 1;
                    continue;
                }
            }
            if let Some((_, cur_toks)) = stmts.last_mut() {
                cur_toks.push(tok);
            }
            i += 1;
        }

        let extract_braced_head = |toks: &[Token]| -> (Vec<Token>, Vec<Token>) {
            let mut k = 0usize;
            while k < toks.len()
                && matches!(
                    toks[k].kind,
                    TokenKind::Char {
                        cat: CatCode::Space,
                        ..
                    }
                )
            {
                k += 1;
            }
            if k < toks.len()
                && matches!(
                    toks[k].kind,
                    TokenKind::Char {
                        cat: CatCode::BeginGroup,
                        ..
                    }
                )
            {
                k += 1;
                let start = k;
                let mut d = 1i32;
                while k < toks.len() && d > 0 {
                    match toks[k].kind {
                        TokenKind::Char {
                            cat: CatCode::BeginGroup,
                            ..
                        } => d += 1,
                        TokenKind::Char {
                            cat: CatCode::EndGroup,
                            ..
                        } => d -= 1,
                        _ => {}
                    }
                    k += 1;
                }
                let end = k.saturating_sub(1).max(start);
                (toks[start..end].to_vec(), toks[k..].to_vec())
            } else {
                (toks[k..].to_vec(), Vec::new())
            }
        };

        let mut out = Vec::with_capacity(stmts.len());
        let mut indent = 0u8;
        let mut line_counter = 0u32;

        for (cmd, stmt_toks) in stmts {
            // Strip any `\Comment{...}` / `\COMMENT{...}` from `stmt_toks`
            let mut main_toks = Vec::with_capacity(stmt_toks.len());
            let mut comment_toks: Option<Vec<Token>> = None;
            let mut t_idx = 0usize;
            while t_idx < stmt_toks.len() {
                let tk = stmt_toks[t_idx];
                if let TokenKind::ControlSeq(cid) = tk.kind {
                    let cn = self.interner.resolve(cid);
                    if cn == "Comment" || cn == "COMMENT" || cn == "tcp" || cn == "tcc" {
                        let (c_grp, rest) = extract_braced_head(&stmt_toks[t_idx + 1..]);
                        comment_toks = Some(c_grp);
                        main_toks.extend(rest);
                        break;
                    } else if cn == "par" {
                        t_idx += 1;
                        continue;
                    }
                }
                main_toks.push(tk);
                t_idx += 1;
            }

            // Dedent before closing / middle block keywords
            if matches!(
                cmd.as_str(),
                "ElsIf"
                    | "ELSIF"
                    | "Else"
                    | "ELSE"
                    | "EndIf"
                    | "ENDIF"
                    | "EndFor"
                    | "ENDFOR"
                    | "EndWhile"
                    | "ENDWHILE"
                    | "Until"
                    | "UNTIL"
                    | "EndFunction"
                    | "ENDFUNCTION"
                    | "EndProcedure"
                    | "ENDPROCEDURE"
            ) {
                indent = indent.saturating_sub(1);
            }

            let cur_indent = indent;
            let unnumbered = matches!(
                cmd.as_str(),
                "Require"
                    | "REQUIRE"
                    | "Input"
                    | "INPUT"
                    | "Ensure"
                    | "ENSURE"
                    | "Output"
                    | "OUTPUT"
                    | "Statex"
                    | "STATEX"
            );
            let line_number = if numbered && !unnumbered {
                line_counter += 1;
                Some(line_counter)
            } else {
                None
            };

            let (kw_prefix, body_tokens, kw_suffix, indent_after): (
                Option<&str>,
                Vec<Token>,
                Option<&str>,
                bool,
            ) = match cmd.as_str() {
                "Require" | "REQUIRE" => (Some("Require: "), main_toks, None, false),
                "Input" | "INPUT" => (Some("Input: "), main_toks, None, false),
                "Ensure" | "ENSURE" => (Some("Ensure: "), main_toks, None, false),
                "Output" | "OUTPUT" => (Some("Output: "), main_toks, None, false),
                "State" | "STATE" | "Statex" | "STATEX" => (None, main_toks, None, false),
                "Return" | "RETURN" => (Some("return "), main_toks, None, false),
                "If" | "IF" => {
                    let (cond, rest) = extract_braced_head(&main_toks);
                    let mut c = cond;
                    c.extend(rest);
                    (Some("if "), c, Some(" then"), true)
                }
                "ElsIf" | "ELSIF" => {
                    let (cond, rest) = extract_braced_head(&main_toks);
                    let mut c = cond;
                    c.extend(rest);
                    (Some("else if "), c, Some(" then"), true)
                }
                "Else" | "ELSE" => (Some("else"), main_toks, None, true),
                "EndIf" | "ENDIF" => (Some("end if"), Vec::new(), None, false),
                "For" | "FOR" => {
                    let (cond, rest) = extract_braced_head(&main_toks);
                    let mut c = cond;
                    c.extend(rest);
                    (Some("for "), c, Some(" do"), true)
                }
                "ForAll" | "FORALL" => {
                    let (cond, rest) = extract_braced_head(&main_toks);
                    let mut c = cond;
                    c.extend(rest);
                    (Some("for all "), c, Some(" do"), true)
                }
                "EndFor" | "ENDFOR" => (Some("end for"), Vec::new(), None, false),
                "While" | "WHILE" => {
                    let (cond, rest) = extract_braced_head(&main_toks);
                    let mut c = cond;
                    c.extend(rest);
                    (Some("while "), c, Some(" do"), true)
                }
                "EndWhile" | "ENDWHILE" => (Some("end while"), Vec::new(), None, false),
                "Repeat" | "REPEAT" => (Some("repeat"), main_toks, None, true),
                "Until" | "UNTIL" => {
                    let (cond, rest) = extract_braced_head(&main_toks);
                    let mut c = cond;
                    c.extend(rest);
                    (Some("until "), c, None, false)
                }
                "Function" | "FUNCTION" | "Procedure" | "PROCEDURE" => {
                    let (fn_name, after_fn) = extract_braced_head(&main_toks);
                    let (fn_args, _) = extract_braced_head(&after_fn);
                    let sp = SourceSpan::default();
                    let mut combined = fn_name;
                    combined.push(Token::new(
                        TokenKind::Char {
                            ch: '(',
                            cat: CatCode::Other,
                        },
                        sp,
                    ));
                    combined.extend(fn_args);
                    combined.push(Token::new(
                        TokenKind::Char {
                            ch: ')',
                            cat: CatCode::Other,
                        },
                        sp,
                    ));
                    let kw = if cmd.starts_with('P') || cmd.starts_with('p') {
                        "procedure "
                    } else {
                        "function "
                    };
                    (Some(kw), combined, None, true)
                }
                "EndFunction" | "ENDFUNCTION" => (Some("end function"), Vec::new(), None, false),
                "EndProcedure" | "ENDPROCEDURE" => (Some("end procedure"), Vec::new(), None, false),
                _ => (None, main_toks, None, false),
            };

            let body = if body_tokens.is_empty() {
                TableCell {
                    segments: Vec::new(),
                    col_span: 1,
                    align_override: None,
                }
            } else {
                self.eval_table_cell(body_tokens)
            };
            let comment = comment_toks.map(|ct| self.eval_table_cell(ct));

            out.push(AlgorithmicLine {
                line_number,
                indent_level: cur_indent,
                keyword_prefix: kw_prefix.map(String::from),
                body,
                keyword_suffix: kw_suffix.map(String::from),
                comment,
            });

            if indent_after {
                indent = indent.saturating_add(1);
            }
        }

        out
    }

    fn push_scantokens_str(&mut self, snippet: &str, span: SourceSpan) {
        if !snippet.is_empty() {
            self.input_stack.push(InputFrame::from_scantokens(
                Arc::from(snippet.as_bytes()),
                span.line.max(1),
            ));
        }
    }

    fn format_si_number_tex(raw: &str) -> String {
        let s = raw.trim().replace("+-", "\\pm ");
        if let Some(e_idx) = s.find(|c| c == 'e' || c == 'E') {
            let mantissa = s[..e_idx].trim();
            let exp = s[e_idx + 1..].trim();
            if !mantissa.is_empty() && !exp.is_empty() {
                let clean_exp = exp.strip_prefix('+').unwrap_or(exp);
                return format!("${mantissa} \\times 10^{{{clean_exp}}}$");
            }
        }
        if s.contains("\\pm") {
            format!("${s}$")
        } else {
            s
        }
    }

    fn build_si_number_math_atom(raw: &str, span: SourceSpan) -> MathAtomKind {
        let s = raw.trim().replace("+-", "\u{00b1}").replace("\\pm", "\u{00b1}");
        if let Some(e_idx) = s.find(|c| c == 'e' || c == 'E') {
            let mantissa = s[..e_idx].trim();
            let exp = s[e_idx + 1..].trim();
            if !mantissa.is_empty() && !exp.is_empty() {
                let clean_exp = exp.strip_prefix('+').unwrap_or(exp);
                let mut grp = Vec::new();
                for ch in mantissa.chars() {
                    if ch == '\u{00b1}' {
                        grp.push(Self::simple_math_node(MathAtomKind::BinOp("\u{00b1}"), span));
                    } else if !ch.is_whitespace() {
                        grp.push(Self::simple_math_node(MathAtomKind::RomanChar(ch), span));
                    }
                }
                grp.push(Self::simple_math_node(MathAtomKind::BinOp("\u{00d7}"), span));
                grp.push(Self::simple_math_node(MathAtomKind::RomanChar('1'), span));
                let mut zero_node = Self::simple_math_node(MathAtomKind::RomanChar('0'), span);
                let sup_nodes: Vec<MathNode> = clean_exp
                    .chars()
                    .map(|c| {
                        if c == '-' {
                            Self::simple_math_node(MathAtomKind::Symbol("\u{2212}"), span)
                        } else {
                            Self::simple_math_node(MathAtomKind::RomanChar(c), span)
                        }
                    })
                    .collect();
                zero_node.sup = Some(sup_nodes);
                grp.push(zero_node);
                return MathAtomKind::Group(grp);
            }
        }
        MathAtomKind::Text(s)
    }

    fn format_si_number(raw: &str) -> String {
        let s = raw.trim().replace("+-", "\u{00b1}").replace("\\pm", "\u{00b1}");
        if let Some(e_idx) = s.find(|c| c == 'e' || c == 'E') {
            let mantissa = s[..e_idx].trim();
            let exp = s[e_idx + 1..].trim();
            if !mantissa.is_empty() && !exp.is_empty() {
                let clean_exp = exp.strip_prefix('+').unwrap_or(exp);
                return format!("{mantissa} \u{00d7} 10^{clean_exp}");
            }
        }
        s
    }

    fn format_si_unit_tokens(&self, tokens: &[Token]) -> String {
        let mut out = String::new();
        let mut pending_per = false;
        for tok in tokens {
            match tok.kind {
                TokenKind::Char {
                    cat: CatCode::Space,
                    ..
                } => {}
                TokenKind::Char { ch: '.', .. } | TokenKind::Char { ch: '~', .. } => {
                    if !out.is_empty() && !out.ends_with('/') && !out.ends_with('\u{00b7}') {
                        out.push('\u{00b7}');
                    }
                }
                TokenKind::Char { ch, .. } => out.push(ch),
                TokenKind::ControlSeq(id) => {
                    let name = self.interner.resolve(id);
                    match name {
                        "per" => {
                            if !out.ends_with('/') {
                                out.push('/');
                            }
                            pending_per = true;
                        }
                        "squared" => out.push('\u{00b2}'),
                        "cubed" => out.push('\u{00b3}'),
                        "femto" => out.push('f'),
                        "pico" => out.push('p'),
                        "nano" => out.push('n'),
                        "micro" => out.push('\u{00b5}'),
                        "milli" => out.push('m'),
                        "centi" => out.push('c'),
                        "deci" => out.push('d'),
                        "kilo" => out.push('k'),
                        "mega" => out.push('M'),
                        "giga" => out.push('G'),
                        "tera" => out.push('T'),
                        "peta" => out.push('P'),
                        "second" | "seconds" => out.push('s'),
                        "meter" | "metre" => out.push('m'),
                        "gram" => out.push('g'),
                        "kilogram" => out.push_str("kg"),
                        "hertz" => out.push_str("Hz"),
                        "newton" => out.push('N'),
                        "pascal" => out.push_str("Pa"),
                        "joule" => out.push('J'),
                        "watt" => out.push('W'),
                        "coulomb" => out.push('C'),
                        "volt" => out.push('V'),
                        "farad" => out.push('F'),
                        "ohm" => out.push('\u{03a9}'),
                        "siemens" => out.push('S'),
                        "tesla" => out.push('T'),
                        "henry" => out.push('H'),
                        "kelvin" => out.push('K'),
                        "celsius" | "degreeCelsius" => out.push_str("\u{00b0}C"),
                        "degree" => out.push('\u{00b0}'),
                        "mole" => out.push_str("mol"),
                        "candela" => out.push_str("cd"),
                        "radian" => out.push_str("rad"),
                        "electronvolt" => out.push_str("eV"),
                        "decibel" => out.push_str("dB"),
                        "percent" | "%" => out.push('%'),
                        "byte" => out.push('B'),
                        "bit" => out.push('b'),
                        "ampere" => out.push('A'),
                        "bar" => out.push_str("bar"),
                        "liter" | "litre" => out.push('L'),
                        "angstrom" => out.push_str("\u{00c5}"),
                        other => {
                            let _ = pending_per;
                            out.push_str(other);
                        }
                    }
                }
                TokenKind::ParamSlot(_) => {}
            }
        }
        out
    }

    fn format_si_angle(raw: &str) -> String {
        let parts: Vec<&str> = raw.split(';').map(|s| s.trim()).collect();
        match parts.as_slice() {
            [d] => format!("{d}\u{00b0}"),
            [d, m] => format!("{d}\u{00b0}{m}'"),
            [d, m, s, ..] => format!("{d}\u{00b0}{m}'{s}\""),
            _ => format!("{}\u{00b0}", raw.trim()),
        }
    }

    fn extract_author_year_from_cite(
        key: &str,
        custom_lbl: Option<&str>,
        fallback_num: usize,
    ) -> (String, String) {
        if let Some(lbl) = custom_lbl {
            if let Some((a, rest)) = lbl.split_once('(') {
                let yr = rest.trim_end_matches(')').trim();
                if !a.trim().is_empty() && !yr.is_empty() {
                    return (a.trim().to_string(), yr.to_string());
                }
            }
            return (lbl.to_string(), fallback_num.to_string());
        }
        // Infer capitalized surname + 4-digit year from standard BibTeX keys like `vaswani2017attention` or `knuth1984tex`!
        let mut letters = String::new();
        let mut digits = String::new();
        for ch in key.chars() {
            if ch.is_ascii_alphabetic() && digits.is_empty() {
                letters.push(ch);
            } else if ch.is_ascii_digit() && digits.len() < 4 {
                digits.push(ch);
            } else if !digits.is_empty() {
                break;
            }
        }
        let author = if letters.is_empty() {
            String::from("Ref.")
        } else {
            let mut c = letters.chars();
            let cap = match c.next() {
                Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
                None => letters,
            };
            format!("{cap} et al.")
        };
        let year = if digits.len() == 4 {
            digits
        } else {
            fallback_num.to_string()
        };
        (author, year)
    }
}

enum MathDelimiterEnd {
    SingleDollar,
    DoubleDollar,
    CloseParen,
    CloseBracket,
    EndEnv(String),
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

fn is_valid_radix_digit(ch: char, radix: u32) -> bool {
    match radix {
        8 => ('0'..='7').contains(&ch),
        10 => ch.is_ascii_digit(),
        16 => ch.is_ascii_digit() || ('A'..='F').contains(&ch) || ('a'..='f').contains(&ch),
        _ => false,
    }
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
        ("u", 'g') => '\u{011f}',
        ("=", 'a') => '\u{0101}',
        ("=", 'e') => '\u{0113}',
        ("=", 'o') => '\u{014d}',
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
        assert_eq!(
            vm.diagnostics.len(),
            0,
            "expected ZERO diagnostics booting pdflatex.ini, got: {:?}",
            vm.diagnostics
        );
        assert!(snap.hyphenation.pattern_count() > 4000);
        // Verify l3names.dtx aliased primitives (`\tex_expanded:D`) exist in `pdflatex.rtexfmt`!
        let tex_exp_id = snap
            .interner
            .lookup("tex_expanded:D")
            .expect("\\tex_expanded:D registered by l3names.dtx");
        assert!(matches!(snap.eqtb.cs(tex_exp_id), CsBinding::Primitive(_)));
    }
}
