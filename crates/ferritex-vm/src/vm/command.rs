//! The VM's output: `StomachCommand` and the types it carries to the layout engine, plus diagnostics.

use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ColAlign {
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum TableVAlign {
    Top,
    #[default]
    Center,
    Bottom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum ColKind {
    #[default]
    Auto,
    Paragraph {
        width: Scaled,
        valign: TableVAlign,
        justify: bool,
    },
    StretchX {
        valign: TableVAlign,
        justify: bool,
        weight_permille: u16,
        proportional_natural: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ColSpec {
    pub align: ColAlign,
    pub kind: ColKind,
}

impl Default for ColSpec {
    fn default() -> Self {
        Self {
            align: ColAlign::Left,
            kind: ColKind::Auto,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct ColBoundarySpec {
    pub suppress_left_pad: bool,
    pub suppress_right_pad: bool,
    pub vrules_before: u8,
    pub vrules_after: u8,
    pub sep_cell: Option<TableCell>,
    pub extracolsep_stretch: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TableTargetWidth {
    /// `tabularx` / `tabulary` / `tabu to <w>`: stretch `X` (or `L`/`C`/`R`/`J`) columns.
    TabularX(Scaled),
    /// `tabular*`: stretch inter-column gaps via `@{\extracolsep{\fill}}` (or evenly across inner gaps).
    TabularStar(Scaled),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct TableSpec {
    pub cols: Vec<ColSpec>,
    /// Length `cols.len() + 1`: `boundaries[0]` is left outer edge, `boundaries[j]` is between
    /// col `j-1` and col `j`, and `boundaries[N]` is right outer edge.
    pub boundaries: Vec<ColBoundarySpec>,
    pub target_width: Option<TableTargetWidth>,
    pub valign: TableVAlign,
    /// `\arraystretch` * 1000 (`1000` = `1.0`).
    pub arraystretch_permille: i32,
    /// True forPlain TeX `\halign` (0pt outer padding, natural template spacing rather than `\tabcolsep`).
    pub is_halign: bool,
}

impl TableSpec {
    pub fn from_aligns(col_aligns: &[ColAlign], arraystretch_permille: i32) -> Self {
        let cols: Vec<ColSpec> = col_aligns
            .iter()
            .map(|&align| ColSpec {
                align,
                kind: ColKind::Auto,
            })
            .collect();
        let n = cols.len().max(1);
        Self {
            cols,
            boundaries: vec![ColBoundarySpec::default(); n + 1],
            target_width: None,
            valign: TableVAlign::Center,
            arraystretch_permille: arraystretch_permille.max(250),
            is_halign: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum MultiRowWidth {
    #[default]
    Natural,
    ColSpec,
    Fixed(Scaled),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MultiRowSpec {
    pub nrows: i32,
    pub vpos: TableVAlign,
    pub width: MultiRowWidth,
    pub vmove: Scaled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct TableCellMeta {
    pub is_multicolumn: bool,
    pub mc_vrules_left: u8,
    pub mc_vrules_right: u8,
    pub mc_suppress_left_pad: bool,
    pub mc_suppress_right_pad: bool,
    pub mc_par_spec: Option<(Scaled, TableVAlign, bool)>,
    pub multirow: Option<MultiRowSpec>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PartialRule {
    /// 0-based inclusive start column.
    pub start_col: usize,
    /// 0-based inclusive end column.
    pub end_col: usize,
    pub thickness: Scaled,
    pub trim_left: Scaled,
    pub trim_right: Scaled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BoxTransformSpec {
    /// `\scalebox{sx}[sy]{...}` in micro-units (`1_000_000` = `1.0`).
    Scale {
        sx_micro: i64,
        sy_micro: i64,
    },
    /// `\resizebox[*]{width}{height}{...}` (`None` = `!` proportional).
    Resize {
        width: Option<Scaled>,
        height: Option<Scaled>,
        totalheight: bool,
        max_only: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum LongtableSection {
    #[default]
    Body,
    FirstHead,
    Head,
    Foot,
    LastFoot,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct NestedTableData {
    pub spec: TableSpec,
    pub col_aligns: Vec<ColAlign>,
    pub rows: Vec<TableRow>,
    pub valign: TableVAlign,
    pub tight_left: bool,
    pub tight_right: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum TableCellSegment {
    Text {
        text: String,
        bold: bool,
    },
    Math(MathFormula),
    Image {
        asset_path: String,
        width: Scaled,
        height: Scaled,
        page_num: u32,
        angle_milli_deg: i32,
        crop: Option<ferritex_core::ImageCrop>,
        memo_key: u128,
        span: SourceSpan,
    },
    NestedTable(Box<NestedTableData>),
    CellMeta(Box<TableCellMeta>),
    DiagBox {
        backslash: bool,
        opt_width: Option<Scaled>,
        left: Box<TableCell>,
        right: Box<TableCell>,
    },
    ScaledCell {
        spec: BoxTransformSpec,
        inner: Box<TableCell>,
    },
    InlineRule {
        width: Scaled,
        height: Scaled,
        depth: Scaled,
        color_rgba: u32,
        span: SourceSpan,
    },
    LineBreak {
        extra_vspace: Scaled,
    },
    VSkip(Scaled),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TableCell {
    pub segments: Vec<TableCellSegment>,
    pub col_span: usize,
    pub align_override: Option<ColAlign>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum TableRow {
    Rule {
        thickness: Scaled,
    },
    BooktabsRule {
        thickness: Scaled,
        above_sep: Scaled,
        below_sep: Scaled,
    },
    PartialRules {
        rules: Vec<PartialRule>,
        above_sep: Scaled,
        below_sep: Scaled,
        closed: bool,
    },
    Cells(Vec<TableCell>),
    Caption {
        prefix: Option<String>,
        content: TableCell,
        labels: Vec<String>,
    },
    SectionMark(LongtableSection),
}

#[derive(Clone, Debug, PartialEq)]
pub enum AlgoDisplayRow {
    Math {
        rows: Vec<DisplayRow>,
        kind: DisplayKind,
        env: Box<MathEnv>,
        color_rgba: u32,
        span: SourceSpan,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Algo2eStyle {
    #[default]
    Plain,
    Ruled,
    Boxed,
    BoxRuled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Algo2eLineMode {
    #[default]
    NoLine,
    Lined,
    Vlined,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Algo2eEndMode {
    #[default]
    ShortEnd,
    LongEnd,
    NoEnd,
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct AlgoPkgConfig {
    pub algo2e_loaded: bool,
    pub algo2e_env_only: bool,
    pub algo2e_style: Algo2eStyle,
    pub algo2e_line_mode: Algo2eLineMode,
    pub algo2e_end_mode: Algo2eEndMode,
    pub algo2e_lines_numbered: bool,
    pub algo2e_print_semicolon: bool,
    pub alg_noend: bool,
    pub alg_suppressed_ends: Vec<String>,
    pub alg_custom_texts: Vec<(String, String)>,
}

#[derive(Clone, Debug)]
pub struct AlgoBlockMeta {
    pub is_algo2e: bool,
    pub style: Algo2eStyle,
    pub caption_prefix: Option<String>,
    pub caption_body: Vec<TitleInline>,
    pub indent_step_sp: Option<Scaled>,
    pub destinations: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TocEntry {
    /// -1 = part, 0 = chapter, 1 = section, 2 = subsection, 3 = subsubsection, 4 = paragraph, 5 = subparagraph
    pub level: i8,
    pub number: Option<String>,
    pub title: String,
    pub rich_title: Vec<TitleInline>,
    pub page: i32,
    pub dest: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AlgorithmicLine {
    pub line_number: Option<u32>,
    pub indent_level: u8,
    pub vline_levels: Vec<u8>,
    pub vline_end_ticks: Vec<u8>,
    pub flush_left_header: bool,
    pub keyword_prefix: Option<String>,
    pub rich_prefix: Vec<TitleInline>,
    pub body: TableCell,
    pub rich_body: Vec<TitleInline>,
    pub keyword_suffix: Option<String>,
    pub comment: Option<TableCell>,
    pub rich_comment: Vec<TitleInline>,
    pub slash_comment: bool,
    pub display_math: Option<AlgoDisplayRow>,
    pub extra_vspace_before: Scaled,
    pub labels: Vec<String>,
}

/// Font style of a rich inline text span inside `\title`, `\author`, or `\date`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum RichStyleKind {
    /// Inherit the enclosing block's base font style (`Roman` in `article` title,
    /// `Bold` in `llncs`/`amsart` title, `Italic` in affiliation rows).
    #[default]
    Inherit,
    Roman,
    Bold,
    Italic,
    BoldItalic,
    Typewriter,
    /// Character from `cmsy` / `cmmi` (`FontStyle::MathSymbol` / `FontStyle::MathItalic`).
    MathSym(FontStyle),
    /// Character from TS1 (`tcrm...`) using the resolved slot id in `FontSystem`.
    Ts1(u16),
}

/// Pre-evaluated rich inline item carried in `StomachCommand::MakeTitle`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum TitleInline {
    Text {
        text: String,
        style: RichStyleKind,
        /// Relative font size scale in permille of the block's base size (`1000` = `1.0x`).
        scale_permille: u16,
        color_rgba: Option<u32>,
    },
    Space {
        non_breaking: bool,
    },
    HSkip {
        glue: GlueSpec,
        /// Non-zero when scaled to `1em` of the target block font (`1000` = `1em`, `2000` = `2em`).
        em_permille: i32,
    },
    HKern {
        width: Scaled,
    },
    ItalicCorrection,
    MaybeItalicCorrection,
    DiscretionaryHyphen,
    /// LaTeX's `\_` / `\textunderscore` rule (`0.3em` wide, `0.4pt` thick).
    UnderscoreRule,
    LineBreak {
        extra_vspace: Scaled,
    },
    Math(MathFormula),
    Thanks {
        marker: String,
        items: Vec<TitleInline>,
    },
}

/// One line inside an author column (`\author{Name \\ Affiliation}`).
#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct AuthorRow {
    pub items: Vec<TitleInline>,
    pub is_affiliation: bool,
    pub plain_text: String,
}

/// Structured author columns (separated by `\and`), each containing one or more rows.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct AuthorBlock {
    pub columns: Vec<Vec<AuthorRow>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
    /// The native LaTeX layer knowingly did less than LaTeX would (an argument read and
    /// ignored, a command approximated). Not shown on the terminal: written to the log and
    /// counted, so benchmarks can report how much of a "clean" build was approximated.
    Approximation,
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
    /// pdfTeX's initial random seed: (microseconds * 1000) + (epoch seconds mod 10^6)
    /// (pdftex.web §1517); the microseconds are 0 here, so the seed follows the job date.
    pub random_seed: i32,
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
        let random_seed = secs.rem_euclid(1_000_000) as i32;
        Self { year, month, day, minutes, random_seed }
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
    /// `\vsplit<reg> to <height>` where a box is expected (tex.web §1082, §977); the layout
    /// engine splits the register's list and disposes of the top part with `context`.
    VSplit {
        reg: u16,
        height: Scaled,
        context: BoxContext,
        outer_hmode: bool,
        span: SourceSpan,
    },
    /// A `\write` whatsit (TeX mode): written when the page holding it is shipped out.
    DeferredWrite {
        stream: i32,
        toks: Vec<Token>,
    },
    /// `\prevdepth := depth` for the current vertical list (tex.web §1242).
    SetPrevDepth {
        depth: Scaled,
    },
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
    /// Something other than expansion came between two characters (`f{}i`, `f\relax i`,
    /// a font switch): they are in different ligature/kern runs (tex.web §1038).
    CharBoundary,
    /// `\-` (tex.web §1117): a discretionary with the font's hyphen character before the break.
    DiscretionaryHyphen {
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
    Unskip,
    HKern {
        width: Scaled,
    },
    /// `\/`: the italic correction of the preceding character (tex.web §1113).
    ItalicCorrection,
    /// LaTeX's `\maybe@ic` → `\sw@slant`: the italic correction of the last character, put
    /// before a trailing skip and penalty.
    MaybeItalicCorrection,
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
        spec: TableSpec,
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
        rich: Vec<TitleInline>,
        font_size: Scaled,
        span: SourceSpan,
    },
    MakeTitle {
        title: String,
        author: String,
        date: String,
        rich_title: Vec<TitleInline>,
        rich_author: AuthorBlock,
        rich_date: Vec<TitleInline>,
        span: SourceSpan,
    },
    SectionHeading {
        level: u8,
        number: Option<String>,
        title: String,
        rich_title: Vec<TitleInline>,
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
        /// amsthm's proof environment (italic head, QED box at the end).
        proof: bool,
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
        formula: MathFormula,
        color_rgba: u32,
        span: SourceSpan,
    },
    DisplayMath {
        rows: Vec<DisplayRow>,
        kind: DisplayKind,
        /// Started by LaTeX's `\[` (which, without amsmath, puts `\nointerlineskip
        /// \makebox[.6\linewidth]{}` in front when it starts a paragraph).
        from_bracket: bool,
        env: Box<MathEnv>,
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
        meta: Option<AlgoBlockMeta>,
        span: SourceSpan,
        safe_offset: u32,
        line: u32,
    },
    TableOfContents {
        heading: String,
        entries: Vec<TocEntry>,
        has_chapters: bool,
        hyperref_enabled: bool,
        toc_link_rgba: Option<u32>,
        toc_border_rgba: Option<u32>,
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
        crop: Option<ferritex_core::ImageCrop>,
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
    ResetCentering,
    RecordLabel {
        key: String,
        value: String,
    },
    /// `\hbox`, `\vbox` or `\vtop` opened its group (tex.web §1083 `begin_box`): the commands
    /// up to the matching `EndBox` are the box's contents.
    BeginBox {
        kind: BoxKind,
        spec: BoxSpec,
        span: SourceSpan,
    },
    /// The box group ended (§1086 `package`): pack the contents and dispose of the box
    /// (§1075 `box_end`). `outer_hmode` tells whether the enclosing list is horizontal.
    EndBox {
        context: BoxContext,
        outer_hmode: bool,
        span: SourceSpan,
    },
    /// Use a box register (`\box`, `\copy`, `\unhbox`, ...; `\raise\box`...). `unwrap` is
    /// set for `\unhbox`-type commands.
    PlaceBox {
        data: Arc<BoxRegData>,
        context: BoxContext,
        unwrap: bool,
        outer_hmode: bool,
        span: SourceSpan,
    },
}

/// Which kind of box is being built.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BoxKind {
    H,
    V,
    Vtop,
}

/// Box size specification (tex.web §645 `scan_spec`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BoxSpec {
    Natural,
    To(Scaled),
    Spread(Scaled),
    Transform(BoxTransformSpec),
}

/// What happens to a finished box (tex.web §1075 `box_end`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BoxContext {
    /// `\setbox<n>` (`\global\setbox` when `global`).
    SetBox { reg: u16, global: bool },
    /// Appended to the current list.
    Append,
    /// `\raise`/`\lower`: appended to a horizontal list, moved down by the amount.
    Shift(Scaled),
    /// `\moveleft`/`\moveright`: appended to a vertical list, moved right by the amount.
    MoveRight(Scaled),
    /// Built and dropped (`\shipout`, which the page builder handles itself).
    Discard,
    /// `\shipout` with TeX's own output routine (`CountReg::TEX_OUTPUT_ROUTINE`): the box
    /// becomes a page (tex.web §638 `ship_out`).
    ShipOut,
    /// The output routine's group (tex.web §1025 `output_group`): its vertical list goes back
    /// to the contribution list when the group ends (§1100).
    Output,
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
    pub hidelinks: bool,
    pub link_rgba: u32,
    pub cite_rgba: u32,
    pub url_rgba: u32,
    pub link_border_rgba: u32,
    pub cite_border_rgba: u32,
    pub url_border_rgba: u32,
}

impl Default for HyperrefConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            colorlinks: false,
            hidelinks: false,
            link_rgba: 0xdc26_26ff,
            cite_rgba: 0x16a3_4aff,
            url_rgba: 0xc026_d3ff,
            link_border_rgba: 0xff00_00ff,
            cite_border_rgba: 0x00ff_00ff,
            url_border_rgba: 0x00ff_ffff,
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
