use core::hash::{Hash, Hasher};
use std::sync::Arc;

use crate::cow_table::CowPageTable;
use crate::hash::DetHasher;
use crate::interner::CsId;
use crate::scaled::{GlueSpec, Scaled};
use crate::span::SourceSpan;

/// Standard TeX character category codes (`0..=15`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
#[repr(u8)]
pub enum CatCode {
    Escape = 0,      // \
    BeginGroup = 1,  // {
    EndGroup = 2,    // }
    MathShift = 3,   // $
    AlignTab = 4,    // &
    EndOfLine = 5,   // \r, \n
    Param = 6,       // #
    Superscript = 7, // ^
    Subscript = 8,   // _
    Ignored = 9,     // \0
    Space = 10,      // ' ', \t
    Letter = 11,     // A-Z, a-z
    #[default]
    Other = 12,      // digits, punctuation
    Active = 13,     // ~
    Comment = 14,    // %
    Invalid = 15,    // \x7f
}

impl CatCode {
    pub fn from_u8(v: u8) -> Option<Self> {
        Some(match v {
            0 => Self::Escape,
            1 => Self::BeginGroup,
            2 => Self::EndGroup,
            3 => Self::MathShift,
            4 => Self::AlignTab,
            5 => Self::EndOfLine,
            6 => Self::Param,
            7 => Self::Superscript,
            8 => Self::Subscript,
            9 => Self::Ignored,
            10 => Self::Space,
            11 => Self::Letter,
            12 => Self::Other,
            13 => Self::Active,
            14 => Self::Comment,
            15 => Self::Invalid,
            _ => return None,
        })
    }

    pub fn default_for_char(ch: char) -> Self {
        match ch {
            '\\' => Self::Escape,
            '{' => Self::BeginGroup,
            '}' => Self::EndGroup,
            '$' => Self::MathShift,
            '&' => Self::AlignTab,
            // Only ^^M is an end-of-line character (tex.web §232); ^^J is "other" in plain
            // TeX and LaTeX (it is LaTeX's \newlinechar and appears in \typeout{...^^J...}).
            '\r' => Self::EndOfLine,
            '#' => Self::Param,
            '^' => Self::Superscript,
            '_' => Self::Subscript,
            '\0' => Self::Ignored,
            ' ' | '\t' => Self::Space,
            'a'..='z' | 'A'..='Z' => Self::Letter,
            '~' => Self::Active,
            '%' => Self::Comment,
            '\x7f' => Self::Invalid,
            _ => Self::Other,
        }
    }
}

/// Token representation flowing through the TeX Mouth and Macro Expander.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TokenKind {
    ControlSeq(CsId),
    Char { ch: char, cat: CatCode },
    /// Parameter reference `#1..#9` inside a parsed macro body (`1..=9`).
    ParamSlot(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Token {
    pub kind: TokenKind,
    pub span: SourceSpan,
}

impl Token {
    #[inline]
    pub const fn new(kind: TokenKind, span: SourceSpan) -> Self {
        Self { kind, span }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct MacroId(pub u32);

/// Supports full TeX82 delimited macro parameter templates (`\def\proclaim #1. #2\par{...}`,
/// `\def\if@12{}`, `\newcommand{\foo}[2][opt]{...}`).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct MacroDef {
    pub name: CsId,
    pub param_count: u8,
    /// Required literal tokens before `#1` (or consumed when `param_count == 0`, as in `\def\if@12{}`).
    pub prefix_tokens: Vec<Token>,
    /// Delimiter tokens following each `#k` (`empty` = undelimited standard TeX argument).
    pub param_delimiters: Vec<Vec<Token>>,
    pub optional_default: Option<Vec<Token>>,
    pub long: bool,
    pub outer: bool,
    pub protected: bool,
    pub body: Vec<Token>,
}

/// Append-only arena of parsed macro definitions.
#[derive(Clone, Debug, Default)]
pub struct MacroArena {
    defs: Vec<Arc<MacroDef>>,
    /// Definitions `0..format_len` came from the loaded format (the arena only grows after).
    format_len: u32,
}

impl MacroArena {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn from_defs(defs: Vec<Arc<MacroDef>>) -> Self {
        Self { defs, format_len: 0 }
    }

    /// Keep only the definitions `live` marks (indexed by id), in their order, and return
    /// the old-id -> new-id map (`u32::MAX` for dropped ones). The format boundary moves to
    /// the number of kept format definitions.
    pub fn compact(&mut self, live: &[bool]) -> Vec<u32> {
        let mut map = vec![u32::MAX; self.defs.len()];
        let mut kept = Vec::with_capacity(live.iter().filter(|&&b| b).count());
        let mut kept_format = 0u32;
        for (i, def) in self.defs.drain(..).enumerate() {
            if live.get(i).copied().unwrap_or(false) {
                map[i] = kept.len() as u32;
                if (i as u32) < self.format_len {
                    kept_format += 1;
                }
                kept.push(def);
            }
        }
        self.defs = kept;
        self.format_len = kept_format;
        map
    }

    /// Record that every definition so far belongs to the format.
    pub fn mark_format_boundary(&mut self) {
        self.format_len = self.defs.len() as u32;
    }

    /// Whether `id` was defined by the format (not by the document).
    #[inline]
    pub fn is_from_format(&self, id: MacroId) -> bool {
        id.0 < self.format_len
    }

    pub fn defs_slice(&self) -> &[Arc<MacroDef>] {
        &self.defs
    }

    pub fn alloc(&mut self, def: MacroDef) -> MacroId {
        let id = MacroId(self.defs.len() as u32);
        self.defs.push(Arc::new(def));
        id
    }

    /// Append an already shared definition (format compaction).
    pub fn push_shared(&mut self, def: Arc<MacroDef>) -> MacroId {
        let id = MacroId(self.defs.len() as u32);
        self.defs.push(def);
        id
    }

    #[inline]
    pub fn get(&self, id: MacroId) -> &MacroDef {
        &self.defs[id.0 as usize]
    }

    /// A shared handle to a definition (cheap to clone, unlike the `MacroDef` itself).
    #[inline]
    pub fn get_arc(&self, id: MacroId) -> Arc<MacroDef> {
        Arc::clone(&self.defs[id.0 as usize])
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.defs.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.defs.is_empty()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
#[repr(u8)]
pub enum FontStyle {
    #[default]
    Roman = 0,
    Bold = 1,
    Italic = 2,
    BoldItalic = 3,
    Typewriter = 4,
    MathItalic = 5,
    MathSymbol = 6,
    MathExtension = 7,
}

impl FontStyle {
    /// Number of styles; `FontKey::styled` uses `style as u16` as a built-in font slot id.
    pub const COUNT: usize = 8;

    /// Strict decoder for untrusted data (format files): `None` for anything but `0..=7`.
    pub fn try_from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::Roman),
            1..=7 => Some(Self::from_u8(v)),
            _ => None,
        }
    }

    pub fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Bold,
            2 => Self::Italic,
            3 => Self::BoldItalic,
            4 => Self::Typewriter,
            5 => Self::MathItalic,
            6 => Self::MathSymbol,
            7 => Self::MathExtension,
            _ => Self::Roman,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FontKey {
    pub style: FontStyle,
    pub size_sp: Scaled,
    pub tfm_id: u16,
    /// `microtype` / `pdfTeX` horizontal font expansion in permille (`0` = 100%, `+20` = 102.0%, `-15` = 98.5%).
    pub expand_permille: i16,
}

impl Default for FontKey {
    fn default() -> Self {
        Self {
            style: FontStyle::Roman,
            size_sp: Scaled::from_pt_int(10),
            tfm_id: 0,
            expand_permille: 0,
        }
    }
}

impl FontKey {
    #[inline]
    pub const fn styled(style: FontStyle, size_sp: Scaled) -> Self {
        Self {
            style,
            size_sp,
            tfm_id: style as u16,
            expand_permille: 0,
        }
    }
}

/// Stored TeX `\box0..255` register representation inside `Eqtb`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct BoxRegData {
    pub is_vbox: bool,
    pub width: Scaled,
    pub height: Scaled,
    pub depth: Scaled,
    pub tokens: Vec<Token>,
    pub plain_text: String,
    /// The typeset contents, when the box was built by the layout engine.
    pub material: Option<BoxMaterial>,
}

/// Typeset contents of a box register. The layout crate builds and reads the list; the core
/// only stores it. Equality and hashing go by `fingerprint`, a hash of the contents, so that
/// `Eqtb::state_hash` stays deterministic.
#[derive(Clone)]
pub struct BoxMaterial {
    pub fingerprint: u128,
    pub list: Arc<dyn core::any::Any + Send + Sync>,
}

impl PartialEq for BoxMaterial {
    fn eq(&self, other: &Self) -> bool {
        self.fingerprint == other.fingerprint
    }
}

impl Eq for BoxMaterial {}

impl Hash for BoxMaterial {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.fingerprint.hash(state);
    }
}

impl core::fmt::Debug for BoxMaterial {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "BoxMaterial({:032x})", self.fingerprint)
    }
}

/// Character code table selector (`256` entries per table in `Eqtb::char_codes`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(usize)]
pub enum CodeTable {
    MathCode = 0,
    DelCode = 256,
    SfCode = 512,
    LcCode = 768,
    UcCode = 1024,
}

/// pdfTeX / `microtype` per-character protrusion & font-expansion tables (`256` entries each).
/// `LpCode` and `RpCode` are stored in thousandths of `1em`; `EfCode` is expansion factor (`1000 = 1.0`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(usize)]
pub enum MicrotypeTable {
    LpCode = 0,
    RpCode = 256,
    EfCode = 512,
}

/// Well-known integer register slots (`0..4096` e-TeX user `\count0..4095`, `4096..` internal TeX/e-TeX/pdfTeX parameters).
pub struct CountReg;
impl CountReg {
    pub const USER_LIMIT: usize = 4096;
    pub const PAGE_NO: usize = 0;
    pub const SECTION_NO: usize = 4096;
    pub const SUBSECTION_NO: usize = 4097;
    pub const SUBSUBSECTION_NO: usize = 4098;
    pub const EQUATION_NO: usize = 4099;
    pub const FIGURE_NO: usize = 4100;
    pub const TABLE_NO: usize = 4101;
    pub const PRETOLERANCE: usize = 4102;
    pub const TOLERANCE: usize = 4103;
    pub const LINE_PENALTY: usize = 4104;
    pub const HYPHEN_PENALTY: usize = 4105;
    pub const CLUB_PENALTY: usize = 4106;
    pub const WIDOW_PENALTY: usize = 4107;
    pub const ITEM_DEPTH: usize = 4108;
    pub const ENUM_I: usize = 4109;
    pub const THEOREM_NO: usize = 4110;
    pub const FOOTNOTE_NO: usize = 4111;
    // Full TeX82 integer parameters
    pub const HBADNESS: usize = 4112;
    pub const VBADNESS: usize = 4113;
    pub const EXHYPHEN_PENALTY: usize = 4114;
    pub const BINOP_PENALTY: usize = 4115;
    pub const REL_PENALTY: usize = 4116;
    pub const DISPLAY_WIDOW_PENALTY: usize = 4117;
    pub const BROKEN_PENALTY: usize = 4118;
    pub const PREDISPLAY_PENALTY: usize = 4119;
    pub const POSTDISPLAY_PENALTY: usize = 4120;
    pub const INTERLINE_PENALTY: usize = 4121;
    pub const FLOATING_PENALTY: usize = 4122;
    pub const OUTPUT_PENALTY: usize = 4123;
    pub const DOUBLE_HYPHEN_DEMERITS: usize = 4124;
    pub const FINAL_HYPHEN_DEMERITS: usize = 4125;
    pub const ADJ_DEMERITS: usize = 4126;
    pub const LOOSENESS: usize = 4127;
    pub const PAUSING: usize = 4128;
    pub const HOLDING_INSERTS: usize = 4129;
    pub const TRACING_ONLINE: usize = 4130;
    pub const TRACING_MACROS: usize = 4131;
    pub const TRACING_STATS: usize = 4132;
    pub const TRACING_PARAGRAPHS: usize = 4133;
    pub const TRACING_PAGES: usize = 4134;
    pub const TRACING_OUTPUT: usize = 4135;
    pub const TRACING_LOST_CHARS: usize = 4136;
    pub const TRACING_COMMANDS: usize = 4137;
    pub const TRACING_RESTORES: usize = 4138;
    pub const LANGUAGE: usize = 4139;
    pub const UCHYPH: usize = 4140;
    pub const LEFT_HYPHEN_MIN: usize = 4141;
    pub const RIGHT_HYPHEN_MIN: usize = 4142;
    pub const GLOBAL_DEFS: usize = 4143;
    pub const MAX_DEAD_CYCLES: usize = 4144;
    pub const HANG_AFTER: usize = 4145;
    pub const FAM: usize = 4146;
    pub const MAG: usize = 4147;
    pub const ESCAPE_CHAR: usize = 4148;
    pub const DEFAULT_HYPHEN_CHAR: usize = 4149;
    pub const DEFAULT_SKEW_CHAR: usize = 4150;
    pub const ENDLINE_CHAR: usize = 4151;
    pub const NEWLINE_CHAR: usize = 4152;
    pub const DELIMITER_FACTOR: usize = 4153;
    pub const TIME: usize = 4154;
    pub const DAY: usize = 4155;
    pub const MONTH: usize = 4156;
    pub const YEAR: usize = 4157;
    pub const SHOW_BOX_BREADTH: usize = 4158;
    pub const SHOW_BOX_DEPTH: usize = 4159;
    pub const ERROR_CONTEXT_LINES: usize = 4160;
    pub const SPACE_FACTOR: usize = 4161;
    pub const INSERT_PENALTIES: usize = 4162;
    // e-TeX & pdfTeX integer parameters
    pub const ETEX_VERSION: usize = 4163;
    pub const PDFTEX_VERSION: usize = 4164;
    pub const PDF_OUTPUT: usize = 4165;
    pub const PDF_MINOR_VERSION: usize = 4166;
    pub const PDF_MAJOR_VERSION: usize = 4167;
    pub const PDF_COMPRESS_LEVEL: usize = 4168;
    pub const PDF_OBJ_COMPRESS_LEVEL: usize = 4169;
    pub const PDF_DECIMAL_DIGITS: usize = 4170;
    pub const PDF_PK_RESOLUTION: usize = 4171;
    pub const PDF_SHELL_ESCAPE: usize = 4172;
    pub const PDF_GENTOUNICODE: usize = 4173;
    pub const PDF_DRAFTMODE: usize = 4174;
    pub const PDF_PROTRUDE_CHARS: usize = 4175;
    pub const PDF_ADJUST_SPACING: usize = 4176;
    pub const SUPPRESS_FONT_NOT_FOUND: usize = 4177;
    pub const INTERACTION_MODE: usize = 4178;
    pub const LAST_NODE_TYPE: usize = 4179;
    pub const LAST_PENALTY: usize = 4180;
    pub const BADNESS: usize = 4181;
    pub const DEAD_CYCLES: usize = 4182;
    pub const PREV_GRAF: usize = 4183;
    pub const SAVING_HYPH_CODES: usize = 4184;
    pub const SAVING_VDISCARDS: usize = 4185;
    pub const LAST_LINE_FIT: usize = 4186;
    pub const PREDISPLAY_DIRECTION: usize = 4187;
    pub const TEXXET_STATE: usize = 4188;
    pub const TRACING_ASSIGNS: usize = 4189;
    pub const TRACING_GROUPS: usize = 4190;
    pub const TRACING_IFS: usize = 4191;
    pub const TRACING_NESTING: usize = 4192;
    pub const TRACING_SCAN_TOKENS: usize = 4193;
    pub const SYNCTEX: usize = 4194;
    pub const PDF_MISC_INT: usize = 4195;
    pub const PDF_LAST_XIMAGE: usize = 4196;
    pub const PDF_LAST_XIMAGE_PAGES: usize = 4197;
    pub const COLUMN_COUNT: usize = 4198;
    pub const PAGE_BG_RGBA: usize = 4199;
    // Legacy custom counter slots `4200..4224` kept unused; widened pool lives at `4300..4428`.
    pub const CUSTOM_COUNTER_BASE: usize = 4300;
    pub const CUSTOM_COUNTER_LIMIT: usize = 4428;
    // Milestone 5: `microtype` font expansion, letterspacing, algorithms, listings, & appendix
    pub const FONT_EXPAND_STRETCH: usize = 4224;
    pub const FONT_EXPAND_SHRINK: usize = 4225;
    pub const FONT_EXPAND_STEP: usize = 4226;
    pub const ALGORITHM_NO: usize = 4227;
    pub const LISTING_NO: usize = 4228;
    pub const APPENDIX_MODE: usize = 4229;
    pub const LETTERSPACE_PERMILLE: usize = 4230;
    /// LaTeX's \flushbottom (1) or \raggedbottom (0): whether page glue stretches to \vsize.
    pub const FLUSH_BOTTOM: usize = 4231;
    /// The class's size option in pt (10, 11, 12), which selects LaTeX's size tables.
    pub const CLASS_PT: usize = 4232;
    /// 1 when the document class is article, report or book (whose layouts the engine
    /// follows exactly); 0 for others, which get the engine's approximations.
    pub const STANDARD_CLASS: usize = 4233;
    /// Math packages the document loaded (bits: 1 amsmath, 2 amsfonts, 4 physics), for math
    /// layout.
    pub const MATH_PACKAGES: usize = 4234;
    /// Active enumerate label style (0 = default `1.`, 1 = `(1)`, 2 = `1)`, 3 = `(a)`, 4 = `a)`,
    /// 5 = `(i)`, 6 = `i)`, 7 = `(A)`, 8 = `(I)`).
    pub const ENUM_LABEL_STYLE: usize = 4235;
    /// Legacy custom dimen cursor (superseded by `NEXT_ALLOC_SKIP` / `NEXT_ALLOC_DIMEN`).
    pub const NEXT_CUSTOM_DIMEN: usize = 4236;
    /// Legacy scratch slot (every named LaTeX count/counter now has a dedicated slot below).
    pub const LATEX_MISC_COUNT: usize = 4237;
    /// Active class kind (`bits 0..=7`) and layout flags (`bits 8..`), written by the VM's
    /// native class layer and read by the layout engine.
    pub const LAYOUT_CLASS: usize = 4238;
    /// Packed allocator state for `\newread`, `\newwrite`, `\newfam`, `\newinsert`.
    pub const NEXT_ALLOC_REG: usize = 4239;
    /// pdfTeX integer parameters Ferritex stores but does not act on (\pdfgamma, ...):
    /// `4240 + i` for the i-th name in the VM's PDF_INT_PARAMS (`4240..4258`).
    pub const PDF_INT_PARAMS_BASE: usize = 4240;
    // Dedicated LaTeX integer parameters & standard class counters (`4260..=4275`)
    pub const LATEX_INTERDISPLAYLINE_PENALTY: usize = 4260;
    pub const LATEX_INTERFOOTNOTELINE_PENALTY: usize = 4261;
    pub const LATEX_SECNUMDEPTH: usize = 4262;
    pub const LATEX_TOCDEPTH: usize = 4263;
    pub const LATEX_BOTTOMNUMBER: usize = 4264;
    pub const LATEX_TOPNUMBER: usize = 4265;
    pub const LATEX_TOTALNUMBER: usize = 4266;
    pub const LATEX_DBLTOPNUMBER: usize = 4267;
    pub const PART_NO: usize = 4268;
    pub const CHAPTER_NO: usize = 4269;
    pub const PARAGRAPH_NO: usize = 4270;
    pub const SUBPARAGRAPH_NO: usize = 4271;
    pub const ENUM_II: usize = 4272;
    pub const ENUM_III: usize = 4273;
    pub const ENUM_IV: usize = 4274;
    pub const MPFOOTNOTE_NO: usize = 4275;
    // Kernel scratch integer registers (`4276..=4280`)
    pub const LATEX_COUNT_AT: usize = 4276;
    pub const LATEX_TEMPCNT_A: usize = 4277;
    pub const LATEX_TEMPCNT_B: usize = 4278;
    pub const LATEX_TEMPCNT_C: usize = 4279;
    pub const LATEX_MSCOUNT: usize = 4280;
    /// `sectsty`/`titlesec` section font flags and the IEEE conference bit.
    pub const SECTION_STYLE: usize = 4281;
    /// Packed caption, pagestyle, and `floatpag` flags (dedicated slot `4282`).
    pub const CAPTION_PAGESTYLE_FLAGS: usize = 4282;
    pub const CAP_FLAG_SMALL: i32 = 1 << 0;
    pub const CAP_FLAG_FOOTNOTE: i32 = 1 << 1;
    pub const CAP_FLAG_SCRIPT: i32 = 1 << 2;
    pub const CAP_FLAG_BF_LABEL: i32 = 1 << 3;
    pub const CAP_FLAG_IT_TEXT: i32 = 1 << 4;
    pub const PS_FLAG_EXPLICIT_NONEMPTY: i32 = 1 << 5;
    pub const PS_FLAG_EXPLICIT_EMPTY: i32 = 1 << 6;
    pub const FLOATPAG_FLAG_EMPTY: i32 = 1 << 7;
    pub const FLOATPAG_FLAG_HEADINGS: i32 = 1 << 8;
    pub const PS_FLAG_P1_EMPTY: i32 = 1 << 9;
    pub const ARXIV_HDR_FLAG_RHEAD: i32 = 1 << 10;
    pub const CAP_FLAG_PKG_LOADED: i32 = 1 << 11;
    /// Citation/bibliography mode and flags (`vm/latex/references.rs`). It shared slot 4282
    /// with `CAPTION_PAGESTYLE_FLAGS` until 2026-12-04, so `\pagestyle` changed citations.
    pub const CITE_STATE: usize = 4283;
    // Per-type register allocator cursors (`4284..=4289`)
    pub const NEXT_ALLOC_COUNT: usize = 4284;
    pub const NEXT_ALLOC_DIMEN: usize = 4285;
    pub const NEXT_ALLOC_SKIP: usize = 4286;
    pub const NEXT_ALLOC_MUSKIP: usize = 4287;
    pub const NEXT_ALLOC_TOKS: usize = 4288;
    pub const NEXT_ALLOC_BOX: usize = 4289;
    /// Nonzero in a format dumped with `ferritex initex --pure`: pages are made by TeX's own
    /// page builder and `\output` (tex.web §980-1028) and `\shipout` ships real pages.
    pub const TEX_OUTPUT_ROUTINE: usize = 4290;
    // Native `\newcount` allocator pool (`4428..4608`), above `CUSTOM_COUNTER_BASE..CUSTOM_COUNTER_LIMIT`
    pub const ALLOC_BASE: usize = 4428;
    pub const ALLOC_LIMIT: usize = 4608;
    pub const TOTAL_SLOTS: usize = 4608;
}

/// Well-known dimension register slots (`0..4096` e-TeX user `\dimen0..4095`, `4096..` internal parameters).
pub struct DimenReg;
impl DimenReg {
    pub const USER_LIMIT: usize = 4096;
    pub const HSIZE: usize = 4096;
    pub const VSIZE: usize = 4097;
    pub const PARINDENT: usize = 4098;
    pub const HOFFSET: usize = 4099;
    pub const VOFFSET: usize = 4100;
    pub const PDF_PAGE_WIDTH: usize = 4101;
    pub const PDF_PAGE_HEIGHT: usize = 4102;
    pub const LINESKIP_LIMIT: usize = 4103;
    pub const EMERGENCY_STRETCH: usize = 4104;
    pub const HFUZZ: usize = 4105;
    pub const VFUZZ: usize = 4106;
    pub const OVERFULL_RULE: usize = 4107;
    pub const MAX_DEPTH: usize = 4108;
    pub const SPLIT_MAX_DEPTH: usize = 4109;
    pub const BOX_MAX_DEPTH: usize = 4110;
    pub const DELIMITER_SHORTFALL: usize = 4111;
    pub const NULL_DELIMITER_SPACE: usize = 4112;
    pub const SCRIPT_SPACE: usize = 4113;
    pub const MATH_SURROUND: usize = 4114;
    pub const PREDISPLAY_SIZE: usize = 4115;
    pub const DISPLAY_WIDTH: usize = 4116;
    pub const DISPLAY_INDENT: usize = 4117;
    pub const HANG_INDENT: usize = 4118;
    pub const PREV_DEPTH: usize = 4119;
    pub const PAGE_GOAL: usize = 4120;
    pub const PAGE_TOTAL: usize = 4121;
    pub const PAGE_SHRINK: usize = 4122;
    pub const PAGE_STRETCH: usize = 4123;
    pub const PAGE_DEPTH: usize = 4124;
    pub const PAGE_FIL_STRETCH: usize = 4125;
    pub const PAGE_FILL_STRETCH: usize = 4126;
    pub const PAGE_FILLL_STRETCH: usize = 4127;
    pub const LAST_KERN: usize = 4128;
    pub const PDF_HORIGIN: usize = 4129;
    pub const PDF_VORIGIN: usize = 4130;
    pub const PDF_PX_DIMEN: usize = 4131;
    pub const PDF_MISC_DIMEN: usize = 4132;
    pub const COLUMN_SEP: usize = 4133;
    pub const COLUMN_SEP_RULE: usize = 4134;
    pub const FULL_TEXTWIDTH: usize = 4135;
    /// \pdfeachlineheight, \pdfeachlinedepth, \pdffirstlineheight, \pdflastlinedepth.
    pub const PDF_EACH_LINE_HEIGHT: usize = 4136;
    pub const PDF_EACH_LINE_DEPTH: usize = 4137;
    pub const PDF_FIRST_LINE_HEIGHT: usize = 4138;
    pub const PDF_LAST_LINE_DEPTH: usize = 4139;
    /// Standard LaTeX scratch/layout dimension registers (`\oddsidemargin`, `\topmargin`,
    /// `\tabcolsep`, `\fboxsep`, `\fboxrule`, etc.) below `TOTAL_SLOTS`.
    pub const LATEX_ODDSIDEMARGIN: usize = 4140;
    pub const LATEX_EVENSIDEMARGIN: usize = 4141;
    pub const LATEX_TOPMARGIN: usize = 4142;
    pub const LATEX_HEADHEIGHT: usize = 4143;
    pub const LATEX_HEADSEP: usize = 4144;
    pub const LATEX_FOOTSKIP: usize = 4145;
    pub const LATEX_TABCOLSEP: usize = 4146;
    pub const LATEX_ARRAYCOLSEP: usize = 4147;
    pub const LATEX_FBOXSEP: usize = 4148;
    pub const LATEX_FBOXRULE: usize = 4149;
    pub const LATEX_MISC_DIMEN: usize = 4150;
    pub const COLUMNWIDTH: usize = 4151;
    pub const LATEX_MAXDIMEN: usize = 4155;
    pub const LATEX_ZERO_DIMEN: usize = 4156;
    pub const LATEX_ONE_PT: usize = 4157;
    pub const LATEX_JOT: usize = 4158;
    pub const LATEX_ARRAYRULEWIDTH: usize = 4159;
    // Dedicated LaTeX & package dimension registers (`4160..=4201`)
    pub const LATEX_LINEWIDTH: usize = 4160;
    pub const LATEX_DOUBLERULESEP: usize = 4161;
    pub const LATEX_EXTRAROWHEIGHT: usize = 4162;
    pub const LATEX_MARGINPARWIDTH: usize = 4163;
    pub const LATEX_MARGINPARSEP: usize = 4164;
    pub const LATEX_MARGINPARPUSH: usize = 4165;
    pub const LATEX_UNITLENGTH: usize = 4166;
    pub const LATEX_LABELWIDTH: usize = 4167;
    pub const LATEX_LABELSEP: usize = 4168;
    pub const LATEX_LEFTMARGIN: usize = 4169;
    pub const LATEX_LEFTMARGINI: usize = 4170;
    pub const LATEX_LEFTMARGINII: usize = 4171;
    pub const LATEX_LEFTMARGINIII: usize = 4172;
    pub const LATEX_LEFTMARGINIV: usize = 4173;
    pub const LATEX_LEFTMARGINV: usize = 4174;
    pub const LATEX_LEFTMARGINVI: usize = 4175;
    pub const LATEX_RIGHTMARGIN: usize = 4176;
    pub const LATEX_LISTPARINDENT: usize = 4177;
    pub const LATEX_ITEMINDENT: usize = 4178;
    pub const LATEX_FOOTNOTESEP: usize = 4179;
    pub const LATEX_BIBINDENT: usize = 4180;
    pub const LATEX_HEAVYRULEWIDTH: usize = 4181;
    pub const LATEX_LIGHTRULEWIDTH: usize = 4182;
    pub const LATEX_CMIDRULEWIDTH: usize = 4183;
    pub const LATEX_ABOVERULESEP: usize = 4184;
    pub const LATEX_BELOWRULESEP: usize = 4185;
    pub const LATEX_ABOVETOPSEP: usize = 4186;
    pub const LATEX_BELOWBOTTOMSEP: usize = 4187;
    pub const LATEX_DEFAULTADDSPACE: usize = 4188;
    pub const LATEX_CMIDRULESEP: usize = 4189;
    pub const LATEX_CMIDRULEKERN: usize = 4190;
    pub const LATEX_LTCAPWIDTH: usize = 4191;
    pub const LATEX_ULDEPTH: usize = 4192;
    pub const LATEX_ALG_THISTLM: usize = 4193;
    pub const LATEX_XYMATRIXCOLSEP: usize = 4194;
    pub const LATEX_XYMATRIXROWSEP: usize = 4195;
    pub const LATEX_NORMALLINESKIPLIMIT: usize = 4196;
    pub const LATEX_COLRULEWIDTH: usize = 4197;
    pub const LATEX_FBWIDTH: usize = 4198;
    pub const LATEX_HEADRULEWIDTH: usize = 4199;
    pub const LATEX_FOOTRULEWIDTH: usize = 4200;
    pub const LATEX_PGFPLOTBARWIDTH: usize = 4201;
    // Kernel & epsf scratch dimension registers (`4202..=4213`)
    pub const LATEX_DIMEN_AT: usize = 4202;
    pub const LATEX_DIMEN_AT_I: usize = 4203;
    pub const LATEX_DIMEN_AT_II: usize = 4204;
    pub const LATEX_TEMPDIM_A: usize = 4205;
    pub const LATEX_TEMPDIM_B: usize = 4206;
    pub const LATEX_TEMPDIM_C: usize = 4207;
    pub const EPSF_XSIZE: usize = 4208;
    pub const EPSF_YSIZE: usize = 4209;
    pub const EPSF_TSIZE: usize = 4210;
    pub const EPSF_RSIZE: usize = 4211;
    pub const EPSF_FRAMEMARGIN: usize = 4212;
    pub const EPSF_FRAMETHICKNESS: usize = 4213;
    // Native `\newdimen` allocator pool (`4224..4608`)
    pub const ALLOC_BASE: usize = 4224;
    pub const ALLOC_LIMIT: usize = 4608;
    pub const TOTAL_SLOTS: usize = 4608;
}

/// Well-known glue register slots (`0..4096` e-TeX user `\skip0..4095`, `4096..` internal parameters).
pub struct SkipReg;
impl SkipReg {
    pub const USER_LIMIT: usize = 4096;
    pub const BASELINESKIP: usize = 4096;
    pub const PARSKIP: usize = 4097;
    pub const LINESKIP: usize = 4098;
    pub const TOPSKIP: usize = 4099;
    pub const ABOVE_DISPLAY_SKIP: usize = 4100;
    pub const BELOW_DISPLAY_SKIP: usize = 4101;
    pub const SPACE_SKIP: usize = 4102;
    pub const ABOVE_DISPLAY_SHORT_SKIP: usize = 4103;
    pub const BELOW_DISPLAY_SHORT_SKIP: usize = 4104;
    pub const LEFT_SKIP: usize = 4105;
    pub const RIGHT_SKIP: usize = 4106;
    pub const SPLIT_TOPSKIP: usize = 4107;
    pub const TAB_SKIP: usize = 4108;
    pub const XSPACE_SKIP: usize = 4109;
    pub const PARFILL_SKIP: usize = 4110;
    pub const LAST_SKIP: usize = 4111;
    pub const LATEX_FLOATSEP: usize = 4112;
    pub const LATEX_TEXTFLOATSEP: usize = 4113;
    pub const LATEX_INTEXTSEP: usize = 4114;
    pub const LATEX_ABOVECAPTIONSKIP: usize = 4115;
    pub const LATEX_BELOWCAPTIONSKIP: usize = 4116;
    pub const LATEX_ITEMSEP: usize = 4117;
    pub const LATEX_TOPSEP: usize = 4118;
    pub const LATEX_MISC_SKIP: usize = 4119;
    pub const LATEX_ZERO_SKIP: usize = 4124;
    pub const LATEX_SMALLSKIP_AMOUNT: usize = 4125;
    pub const LATEX_MEDSKIP_AMOUNT: usize = 4126;
    pub const LATEX_BIGSKIP_AMOUNT: usize = 4127;
    // Dedicated LaTeX & package skip registers (`4128..=4138`)
    pub const LATEX_DBLFLOATSEP: usize = 4128;
    pub const LATEX_DBLTEXTFLOATSEP: usize = 4129;
    pub const LATEX_PARTOPSEP: usize = 4130;
    pub const LATEX_PARSEP: usize = 4131;
    pub const LATEX_HIDESKIP: usize = 4132;
    pub const LATEX_NORMALBASELINESKIP: usize = 4133;
    pub const LATEX_NORMALLINESKIP: usize = 4134;
    pub const LATEX_BIBSEP: usize = 4135;
    pub const LATEX_BIBHANG: usize = 4136;
    pub const LATEX_ALGORITHMICINDENT: usize = 4137;
    pub const LATEX_HEADWIDTH: usize = 4138;
    // Kernel scratch skip registers (`4139..=4142`)
    pub const LATEX_SKIP_AT: usize = 4139;
    pub const LATEX_TEMPSKIP_A: usize = 4140;
    pub const LATEX_TEMPSKIP_B: usize = 4141;
    pub const LATEX_TEMPSKIP_C: usize = 4142;
    // Native `\newskip` & `\newlength` allocator pool (`4160..4608`)
    pub const ALLOC_BASE: usize = 4160;
    pub const ALLOC_LIMIT: usize = 4608;
    pub const TOTAL_SLOTS: usize = 4608;
}

/// Math glue register slots (`0..4096` e-TeX user `\muskip0..4095`, `4096..` internal).
pub struct MuskipReg;
impl MuskipReg {
    pub const USER_LIMIT: usize = 4096;
    pub const THIN_MUSKIP: usize = 4096;
    pub const MED_MUSKIP: usize = 4097;
    pub const THICK_MUSKIP: usize = 4098;
    pub const LATEX_MUSKIP_AT: usize = 4099;
    pub const LATEX_URLMUSKIP: usize = 4100;
    pub const ALLOC_BASE: usize = 4112;
    pub const ALLOC_LIMIT: usize = 4352;
    pub const TOTAL_SLOTS: usize = 4352;
}

/// Token register slots (`0..4096` e-TeX user `\toks0..4095`, `4096..` internal `\output`, `\everypar`, `\everyeof`, etc.).
pub struct ToksReg;
impl ToksReg {
    pub const USER_LIMIT: usize = 4096;
    pub const OUTPUT: usize = 4096;
    pub const EVERY_PAR: usize = 4097;
    pub const EVERY_MATH: usize = 4098;
    pub const EVERY_DISPLAY: usize = 4099;
    pub const EVERY_HBOX: usize = 4100;
    pub const EVERY_VBOX: usize = 4101;
    pub const EVERY_JOB: usize = 4102;
    pub const EVERY_CR: usize = 4103;
    pub const ERR_HELP: usize = 4104;
    pub const EVERY_EOF: usize = 4105;
    pub const PDF_PAGES_ATTR: usize = 4106;
    pub const PDF_PAGE_ATTR: usize = 4107;
    pub const PDF_PAGE_RESOURCES: usize = 4108;
    pub const PDF_PK_MODE: usize = 4109;
    pub const PDF_MISC_TOKS: usize = 4110;
    pub const LATEX_TOKS_AT: usize = 4111;
    pub const LATEX_TEMPTOKEN_A: usize = 4112;
    pub const LATEX_TEMPTOKEN_B: usize = 4113;
    pub const LATEX_HEADLINE: usize = 4114;
    pub const LATEX_FOOTLINE: usize = 4115;
    /// `arxiv.sty` running header string (`<SHORT TITLE> - <DATE>`, dedicated slot `4123`).
    pub const ARXIV_RUNNING_HEADER: usize = 4123;
    /// Conference info for `acmart`/`aamas` running headers (`ConfShort, Date, Venue`).
    pub const ACM_CONF: usize = 4120;
    /// Short title, short authors and publication metadata for journal running heads.
    pub const RUNNING_TITLE: usize = 4124;
    pub const RUNNING_AUTHOR: usize = 4125;
    pub const PUBYEAR: usize = 4126;
    pub const ALLOC_BASE: usize = 4128;
    pub const ALLOC_LIMIT: usize = 4352;
    pub const TOTAL_SLOTS: usize = 4352;
}

/// Box register slots (`0..4096` e-TeX user `\box0..4095`, `4096..` kernel scratch & `\newbox`/`\newsavebox` pool).
pub struct BoxReg;
impl BoxReg {
    pub const USER_LIMIT: usize = 4096;
    pub const LATEX_VOID_BOX: usize = 4096;
    pub const LATEX_STRUT_BOX: usize = 4097;
    pub const LATEX_TEMPBOX_A: usize = 4098;
    pub const LATEX_TEMPBOX_B: usize = 4099;
    pub const LATEX_ROOT_BOX: usize = 4100;
    pub const LATEX_TMP_BOX: usize = 4101;
    pub const LATEX_PHANTOM_MEASURE: usize = 4102;
    pub const LATEX_PHANTOM_OUT: usize = 4103;
    pub const LATEX_SBOX_FALLBACK: usize = 4104;
    pub const ALLOC_BASE: usize = 4112;
    pub const ALLOC_LIMIT: usize = 4352;
    pub const TOTAL_SLOTS: usize = 4352;
}

/// The largest e-TeX register number (`\count`, `\dimen`, `\skip`, `\muskip`, `\toks`, `\box`).
pub const MAX_REG_NUM: usize = 32767;

/// First table slot of the registers numbered 4096 and above.
pub const HIGH_REG_BASE: usize = 8192;

const _: () = assert!(CountReg::TOTAL_SLOTS <= HIGH_REG_BASE);
const _: () = assert!(DimenReg::TOTAL_SLOTS <= HIGH_REG_BASE);
const _: () = assert!(SkipReg::TOTAL_SLOTS <= HIGH_REG_BASE);
const _: () = assert!(MuskipReg::TOTAL_SLOTS <= HIGH_REG_BASE);
const _: () = assert!(ToksReg::TOTAL_SLOTS <= HIGH_REG_BASE);
const _: () = assert!(BoxReg::TOTAL_SLOTS <= MAX_REG_NUM);

/// Table slot of register `n` (`0..=MAX_REG_NUM`) in the count, dimen, skip, muskip and toks
/// tables. Registers below 4096 use their own number; higher ones live above all internal
/// parameters (which occupy `4096..HIGH_REG_BASE`), so no register aliases a parameter.
/// Box registers have no parameters and use `n` directly.
#[inline]
pub const fn reg_slot(n: usize) -> usize {
    if n < 4096 {
        n
    } else {
        n - 4096 + HIGH_REG_BASE
    }
}

/// Inverse of [`reg_slot`]: the register number stored in `slot`, or `None` for the slot of an
/// internal parameter.
#[inline]
pub const fn slot_reg(slot: usize) -> Option<usize> {
    if slot < 4096 {
        Some(slot)
    } else if slot >= HIGH_REG_BASE {
        Some(slot - HIGH_REG_BASE + 4096)
    } else {
        None
    }
}

/// Control sequence resolution inside `Eqtb`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum CsBinding {
    #[default]
    Undefined,
    Primitive(u16),
    Macro(MacroId),
    LetChar(char, CatCode),
    CharDef(u16),
    MathCharDef(u16),
    CountDef(u16),
    DimenDef(u16),
    SkipDef(u16),
    MuskipDef(u16),
    ToksDef(u16),
    FontDef(u16),
}

/// Group nesting level at which an eqtb entry got its current value (tex.web §221 `eq_level`,
/// §253 `xeq_level`). `0` is TeX's `level_one`, the outermost level; TeX's `level_zero` (never
/// defined) needs no separate value because restoring always stores the saved value back.
type Level = u8;

/// Page size of the per-entry level tables (one byte per entry).
const LEVEL_PAGE: usize = 256;

type LevelTable = CowPageTable<Level, LEVEL_PAGE>;

/// Deepest group nesting (tex.web §274 `new_save_level`: TeX Live's `max_quarterword` is 255
/// and `cur_level` starts at `level_one` = 1, so at most 254 groups can be open at once).
pub const MAX_GROUP_LEVEL: u32 = 254;

/// TeX Live's default `save_size` (texmf.cnf), in save-stack entries.
pub const DEFAULT_SAVE_SIZE: usize = 200_000;

/// One entry of the save stack (tex.web §268). A restore entry holds the old value and the
/// level it had been defined at (`restore_old_value`, §268/§276).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum SaveEntry {
    GroupBoundary(u32),
    AfterGroupToken(Token),
    Cs(CsId, CsBinding, Level),
    Cat(u32, CatCode, Level),
    Code(usize, i32, Level),
    MicrotypeCode(usize, i32, Level),
    Count(usize, i32, Level),
    Dimen(usize, Scaled, Level),
    Skip(usize, GlueSpec, Level),
    Muskip(usize, GlueSpec, Level),
    Toks(usize, Option<Arc<Vec<Token>>>, Level),
    BoxReg(usize, Option<Arc<BoxRegData>>, Level),
    MathFam(usize, u16, Level),
    Font(FontKey, Level),
    Color(u32, Level),
}

impl Default for SaveEntry {
    fn default() -> Self {
        Self::GroupBoundary(0)
    }
}

/// tex.web §277 `eq_define` / §278 `eq_word_define` (with e-TeX's "reassigning" shortcut) and
/// §279 `geq_define` / `geq_word_define` for one slot of a value table with its level table.
/// Returns the old value and level when they must be pushed on the save stack (§276 `eq_save`).
#[inline]
fn define_slot<T: Clone + Hash + PartialEq, const P: usize>(
    values: &mut CowPageTable<T, P>,
    levels: &mut LevelTable,
    idx: usize,
    val: T,
    global: bool,
    cur_level: Level,
) -> Option<(T, Level)> {
    if global {
        // §279: no save; the new value lives at `level_one`, so `unsave` will retain it.
        values.set(idx, val);
        levels.set(idx, 0);
        return None;
    }
    // e-TeX §277/§278: an identical local value changes nothing, not even the level.
    if *values.get(idx) == val {
        return None;
    }
    let old_level = *levels.get(idx);
    let saved = if old_level == cur_level {
        // Already saved (or outermost level): TeX just overwrites (§277 `eq_destroy`).
        None
    } else {
        levels.set(idx, cur_level);
        Some((values.get(idx).clone(), old_level))
    };
    values.set(idx, val);
    saved
}

/// tex.web §283: store a saved value back, unless the slot holds a global value (level one),
/// in which case the saved value is discarded ("retaining").
#[inline]
fn restore_slot<T: Clone + Hash + PartialEq, const P: usize>(
    values: &mut CowPageTable<T, P>,
    levels: &mut LevelTable,
    idx: usize,
    old: T,
    old_level: Level,
) {
    if *levels.get(idx) != 0 {
        values.set(idx, old);
        levels.set(idx, old_level);
    }
}

/// Per-entry definition levels of every value table in `Eqtb` (tex.web §221/§253). Kept apart
/// from the values so the value tables (and the format code that reads them) are unchanged.
#[derive(Clone, Debug)]
struct EqLevels {
    cs: LevelTable,
    cat: LevelTable,
    code: LevelTable,
    microtype: LevelTable,
    count: LevelTable,
    dimen: LevelTable,
    skip: LevelTable,
    muskip: LevelTable,
    toks: LevelTable,
    boxes: LevelTable,
    math_fam: LevelTable,
    font: Level,
    color: Level,
}

impl EqLevels {
    fn new() -> Self {
        let t = |n: usize| LevelTable::new(0, n);
        Self {
            cs: t(1024),
            cat: t(256),
            code: t(1280),
            microtype: t(768),
            count: t(CountReg::TOTAL_SLOTS),
            dimen: t(DimenReg::TOTAL_SLOTS),
            skip: t(SkipReg::TOTAL_SLOTS),
            muskip: t(MuskipReg::TOTAL_SLOTS),
            toks: t(ToksReg::TOTAL_SLOTS),
            boxes: t(BoxReg::TOTAL_SLOTS),
            math_fam: t(64),
            font: 0,
            color: 0,
        }
    }

    fn tables(&self) -> [&LevelTable; 11] {
        [
            &self.cs,
            &self.cat,
            &self.code,
            &self.microtype,
            &self.count,
            &self.dimen,
            &self.skip,
            &self.muskip,
            &self.toks,
            &self.boxes,
            &self.math_fam,
        ]
    }
}

/// Flat 256-entry category-code table inline inside `Eqtb` (zero `Arc`/block indirection on
/// every lexer character lookup, while keeping `get`/`set`/`table_hash`/`shared_blocks` for
/// format files and checkpoint diagnostics).
#[derive(Clone, Copy, Debug)]
pub(crate) struct CatCodeTable {
    pub(crate) entries: [CatCode; 256],
}

impl CatCodeTable {
    fn new() -> Self {
        let mut entries = [CatCode::Other; 256];
        for cp in 0u8..=127u8 {
            entries[cp as usize] = CatCode::default_for_char(cp as char);
        }
        Self { entries }
    }

    #[inline(always)]
    pub(crate) fn get(&self, index: usize) -> &CatCode {
        &self.entries[index]
    }

    #[inline(always)]
    pub(crate) fn set(&mut self, index: usize, val: CatCode) {
        self.entries[index] = val;
    }

    #[inline]
    pub(crate) fn table_hash(&self) -> u64 {
        let mut h = DetHasher::with_seed(0x517c_c1b7_2722_0a95);
        for &c in &self.entries {
            h.write_u8(c as u8);
        }
        h.finish()
    }

    pub(crate) fn shared_blocks(&self, other: &Self) -> usize {
        (0..4)
            .filter(|&b| self.entries[b * 64..(b + 1) * 64] == other.entries[b * 64..(b + 1) * 64])
            .count()
    }

    #[inline]
    pub(crate) fn block_count(&self) -> usize {
        4
    }
}

/// Copy-on-Write Equivalence Table (`Eqtb`) + lexical `SaveStack`.
#[derive(Clone, Debug)]
pub struct Eqtb {
    pub(crate) cs_bindings: CowPageTable<CsBinding, 64>,
    pub(crate) catcodes: CatCodeTable,
    pub(crate) char_codes: CowPageTable<i32, 64>,
    pub(crate) microtype_codes: CowPageTable<i32, 64>,
    pub(crate) counts: CowPageTable<i32, 64>,
    pub(crate) dimens: CowPageTable<Scaled, 64>,
    pub(crate) skips: CowPageTable<GlueSpec, 64>,
    pub(crate) muskips: CowPageTable<GlueSpec, 64>,
    pub(crate) toks: CowPageTable<Option<Arc<Vec<Token>>>, 64>,
    pub(crate) boxes: CowPageTable<Option<Arc<BoxRegData>>, 64>,
    pub(crate) math_fams: CowPageTable<u16, 64>,
    levels: EqLevels,
    save_stack: Arc<Vec<SaveEntry>>,
    /// Capacity of the save stack (TeX's `save_size`); exceeding it sets `save_overflow`.
    pub save_size: usize,
    save_overflow: bool,
    group_level: u32,
    global_defs: i32,
    current_font: FontKey,
    current_color_rgba: u32,
}

impl Default for Eqtb {
    fn default() -> Self {
        Self::new()
    }
}

impl Eqtb {
    pub fn new() -> Self {
        let catcodes = CatCodeTable::new();

        // INITEX defaults for \mathcode, \delcode, \sfcode, \lccode, \uccode
        let mut char_codes = CowPageTable::new(0i32, 1280);
        for x in 0usize..256 {
            let mc = match x as u8 {
                b'A'..=b'Z' | b'a'..=b'z' => (x as i32) + 0x7100,
                b'0'..=b'9' => (x as i32) + 0x7000,
                _ => x as i32,
            };
            char_codes.set(CodeTable::MathCode as usize + x, mc);
            let dc = if x == (b'.' as usize) { 0 } else { -1 };
            char_codes.set(CodeTable::DelCode as usize + x, dc);
            let sf = if (b'A'..=b'Z').contains(&(x as u8)) {
                999
            } else {
                1000
            };
            // plain.tex's and latex.ltx's \nonfrenchspacing (more space after punctuation)
            // and `\sfcode`\)=0` etc. (transparent closing marks).
            let sf = match x as u8 {
                b'.' | b'?' | b'!' => 3000,
                b':' => 2000,
                b';' => 1500,
                b',' => 1250,
                b')' | b'\'' | b']' => 0,
                _ => sf,
            };
            char_codes.set(CodeTable::SfCode as usize + x, sf);
            if (b'A'..=b'Z').contains(&(x as u8)) {
                char_codes.set(CodeTable::LcCode as usize + x, (x as i32) + 32);
                char_codes.set(CodeTable::UcCode as usize + x, x as i32);
            } else if (b'a'..=b'z').contains(&(x as u8)) {
                char_codes.set(CodeTable::LcCode as usize + x, x as i32);
                char_codes.set(CodeTable::UcCode as usize + x, (x as i32) - 32);
            }
        }

        let mut counts = CowPageTable::new(0i32, CountReg::TOTAL_SLOTS);
        counts.set(CountReg::PAGE_NO, 1);
        counts.set(CountReg::PRETOLERANCE, 100);
        counts.set(CountReg::TOLERANCE, 200);
        counts.set(CountReg::LINE_PENALTY, 10);
        counts.set(CountReg::HYPHEN_PENALTY, 50);
        counts.set(CountReg::EXHYPHEN_PENALTY, 50);
        // latex.ltx / plain.tex values (IniTeX would start them at 0)
        counts.set(CountReg::DOUBLE_HYPHEN_DEMERITS, 10_000);
        counts.set(CountReg::FINAL_HYPHEN_DEMERITS, 5_000);
        counts.set(CountReg::ADJ_DEMERITS, 10_000);
        counts.set(CountReg::HBADNESS, 1_000);
        counts.set(CountReg::VBADNESS, 1_000);
        counts.set(CountReg::CLUB_PENALTY, 150);
        counts.set(CountReg::WIDOW_PENALTY, 150);
        counts.set(CountReg::LEFT_HYPHEN_MIN, 2);
        counts.set(CountReg::RIGHT_HYPHEN_MIN, 3);
        counts.set(CountReg::UCHYPH, 1);
        counts.set(CountReg::MAX_DEAD_CYCLES, 25);
        counts.set(CountReg::HANG_AFTER, 1);
        counts.set(CountReg::MAG, 1000);
        counts.set(CountReg::ESCAPE_CHAR, b'\\' as i32);
        counts.set(CountReg::ENDLINE_CHAR, b'\r' as i32);
        counts.set(CountReg::YEAR, 2026);
        counts.set(CountReg::MONTH, 11);
        counts.set(CountReg::DAY, 30);
        counts.set(CountReg::TIME, 720);
        counts.set(CountReg::SPACE_FACTOR, 1000);
        counts.set(CountReg::ETEX_VERSION, 2);
        counts.set(CountReg::PDFTEX_VERSION, 140);
        counts.set(CountReg::PDF_OUTPUT, 1);
        counts.set(CountReg::PDF_MAJOR_VERSION, 1);
        counts.set(CountReg::PDF_MINOR_VERSION, 7);
        counts.set(CountReg::PDF_COMPRESS_LEVEL, 9);
        counts.set(CountReg::PDF_OBJ_COMPRESS_LEVEL, 2);
        counts.set(CountReg::PDF_DECIMAL_DIGITS, 3);
        counts.set(CountReg::PDF_PK_RESOLUTION, 600);
        counts.set(CountReg::PDF_GENTOUNICODE, 1);
        counts.set(CountReg::INTERACTION_MODE, 2);
        counts.set(CountReg::LAST_NODE_TYPE, -1);
        counts.set(CountReg::COLUMN_COUNT, 1);
        counts.set(CountReg::NEXT_CUSTOM_DIMEN, 3900);
        counts.set(CountReg::NEXT_ALLOC_COUNT, CountReg::ALLOC_BASE as i32);
        counts.set(CountReg::NEXT_ALLOC_DIMEN, DimenReg::ALLOC_BASE as i32);
        counts.set(CountReg::NEXT_ALLOC_SKIP, SkipReg::ALLOC_BASE as i32);
        counts.set(CountReg::NEXT_ALLOC_MUSKIP, MuskipReg::ALLOC_BASE as i32);
        counts.set(CountReg::NEXT_ALLOC_TOKS, ToksReg::ALLOC_BASE as i32);
        counts.set(CountReg::NEXT_ALLOC_BOX, BoxReg::ALLOC_BASE as i32);
        counts.set(CountReg::CLASS_PT, 10);

        let mut dimens = CowPageTable::new(Scaled::ZERO, DimenReg::TOTAL_SLOTS);
        dimens.set(DimenReg::PDF_PAGE_WIDTH, Scaled::from_pt_f64(614.295));
        dimens.set(DimenReg::PDF_PAGE_HEIGHT, Scaled::from_pt_f64(794.96999));
        dimens.set(DimenReg::HSIZE, Scaled::from_pt_f64(390.0));
        dimens.set(DimenReg::FULL_TEXTWIDTH, Scaled::from_pt_f64(390.0));
        dimens.set(DimenReg::COLUMN_SEP, Scaled::from_pt_f64(18.0));
        dimens.set(DimenReg::VSIZE, Scaled::from_pt_f64(592.0));
        dimens.set(DimenReg::HOFFSET, Scaled::from_pt_f64(112.1475));
        dimens.set(DimenReg::VOFFSET, Scaled::from_pt_f64(92.0));
        dimens.set(DimenReg::PARINDENT, Scaled::from_pt_f64(15.0));
        dimens.set(DimenReg::LINESKIP_LIMIT, Scaled::ZERO);
        dimens.set(DimenReg::HFUZZ, Scaled::from_pt_f64(0.1));
        dimens.set(DimenReg::VFUZZ, Scaled::from_pt_f64(0.1));
        dimens.set(DimenReg::MAX_DEPTH, Scaled::from_pt_f64(4.0));
        dimens.set(DimenReg::SPLIT_MAX_DEPTH, Scaled::MAX_DIMEN);
        dimens.set(DimenReg::BOX_MAX_DEPTH, Scaled::MAX_DIMEN);
        dimens.set(DimenReg::DISPLAY_WIDTH, Scaled::from_pt_f64(390.0));
        dimens.set(DimenReg::PAGE_GOAL, Scaled::from_pt_f64(592.0));
        dimens.set(DimenReg::PDF_HORIGIN, Scaled::from_pt_f64(72.27));
        dimens.set(DimenReg::PDF_VORIGIN, Scaled::from_pt_f64(72.27));
        dimens.set(DimenReg::PDF_PX_DIMEN, Scaled::from_pt_f64(1.00375));
        dimens.set(DimenReg::LATEX_TABCOLSEP, Scaled::from_pt_f64(6.0));
        dimens.set(DimenReg::LATEX_ARRAYCOLSEP, Scaled::from_pt_f64(5.0));
        dimens.set(DimenReg::LATEX_FBOXSEP, Scaled::from_pt_f64(3.0));
        dimens.set(DimenReg::LATEX_FBOXRULE, Scaled::from_pt_f64(0.4));
        dimens.set(DimenReg::LATEX_MAXDIMEN, Scaled::MAX_DIMEN);
        dimens.set(DimenReg::LATEX_ONE_PT, Scaled::ONE_PT);
        dimens.set(DimenReg::LATEX_JOT, Scaled::from_pt_int(3));
        dimens.set(DimenReg::LATEX_ARRAYRULEWIDTH, Scaled::from_pt_f64(0.4));

        let mut skips = CowPageTable::new(GlueSpec::ZERO, SkipReg::TOTAL_SLOTS);
        skips.set(
            SkipReg::BASELINESKIP,
            GlueSpec::fixed(Scaled::from_pt_f64(12.0)),
        );
        skips.set(
            SkipReg::PARSKIP,
            GlueSpec::new(Scaled::ZERO, Scaled::ONE_PT, Scaled::ZERO),
        );
        skips.set(SkipReg::LINESKIP, GlueSpec::fixed(Scaled::ONE_PT));
        skips.set(
            SkipReg::TOPSKIP,
            GlueSpec::fixed(Scaled::from_pt_f64(10.0)),
        );
        skips.set(
            SkipReg::SPLIT_TOPSKIP,
            GlueSpec::fixed(Scaled::from_pt_f64(10.0)),
        );
        skips.set(
            SkipReg::ABOVE_DISPLAY_SKIP,
            GlueSpec::new(
                Scaled::from_pt_f64(10.0),
                Scaled::from_pt_f64(2.0),
                Scaled::from_pt_f64(5.0),
            ),
        );
        skips.set(
            SkipReg::BELOW_DISPLAY_SKIP,
            GlueSpec::new(
                Scaled::from_pt_f64(10.0),
                Scaled::from_pt_f64(2.0),
                Scaled::from_pt_f64(5.0),
            ),
        );
        skips.set(SkipReg::PARFILL_SKIP, GlueSpec::hfil());
        skips.set(
            SkipReg::LATEX_SMALLSKIP_AMOUNT,
            GlueSpec::new(Scaled::from_pt_int(3), Scaled::ONE_PT, Scaled::ONE_PT),
        );
        skips.set(
            SkipReg::LATEX_MEDSKIP_AMOUNT,
            GlueSpec::new(
                Scaled::from_pt_int(6),
                Scaled::from_pt_int(2),
                Scaled::from_pt_int(2),
            ),
        );
        skips.set(
            SkipReg::LATEX_BIGSKIP_AMOUNT,
            GlueSpec::new(
                Scaled::from_pt_int(12),
                Scaled::from_pt_int(4),
                Scaled::from_pt_int(4),
            ),
        );

        let muskips = CowPageTable::new(GlueSpec::ZERO, MuskipReg::TOTAL_SLOTS);
        let mut microtype_codes = CowPageTable::new(0i32, 768);
        for x in 0usize..256 {
            microtype_codes.set(MicrotypeTable::EfCode as usize + x, 1000);
        }

        Self {
            cs_bindings: CowPageTable::new(CsBinding::Undefined, 1024),
            catcodes,
            char_codes,
            microtype_codes,
            counts,
            dimens,
            skips,
            muskips,
            toks: CowPageTable::new(None, ToksReg::TOTAL_SLOTS),
            boxes: CowPageTable::new(None, BoxReg::TOTAL_SLOTS),
            math_fams: CowPageTable::new(0u16, 64),
            levels: EqLevels::new(),
            save_stack: Arc::new(Vec::new()),
            save_size: DEFAULT_SAVE_SIZE,
            save_overflow: false,
            group_level: 0,
            global_defs: 0,
            current_font: FontKey::default(),
            current_color_rgba: 0x0000_00ff,
        }
    }

    #[inline]
    pub(crate) fn sync_cached_params(&mut self) {
        self.global_defs = *self.counts.get(CountReg::GLOBAL_DEFS);
    }

    #[inline]
    fn push_save(&mut self, entry: SaveEntry) {
        // tex.web §273 `check_full_save_stack`: the VM polls `save_overflowed` and stops the
        // run with "TeX capacity exceeded, sorry [save size=...]".
        if self.save_stack.len() >= self.save_size {
            self.save_overflow = true;
        }
        Arc::make_mut(&mut self.save_stack).push(entry);
    }

    /// True once the save stack has grown past `save_size` (TeX's "save size" overflow).
    #[inline]
    pub fn save_overflowed(&self) -> bool {
        self.save_overflow
    }

    /// Calls `f` with every macro id a control sequence is bound to, now or in a saved
    /// (outer-group) value; `n_cs` is the number of control sequence names.
    pub fn for_each_macro_id(&self, n_cs: usize, mut f: impl FnMut(MacroId)) {
        for i in 0..n_cs {
            if let CsBinding::Macro(m) = *self.cs_bindings.get(i) {
                f(m);
            }
        }
        for entry in self.save_stack.iter() {
            if let SaveEntry::Cs(_, CsBinding::Macro(m), _) = entry {
                f(*m);
            }
        }
    }

    /// Renumbers macro bindings (current and saved) after the arena was compacted. Levels
    /// are untouched: this is not an assignment.
    pub fn remap_macro_ids(&mut self, n_cs: usize, map: impl Fn(MacroId) -> MacroId) {
        for i in 0..n_cs {
            if let CsBinding::Macro(m) = *self.cs_bindings.get(i) {
                self.cs_bindings.set(i, CsBinding::Macro(map(m)));
            }
        }
        if !self.save_stack.is_empty() {
            for entry in Arc::make_mut(&mut self.save_stack).iter_mut() {
                if let SaveEntry::Cs(_, CsBinding::Macro(m), _) = entry {
                    *m = map(*m);
                }
            }
        }
    }

    /// Number of entries on the save stack (TeX's `save_ptr`).
    #[inline]
    pub fn save_stack_len(&self) -> usize {
        self.save_stack.len()
    }

    #[inline]
    fn cur_level(&self) -> Level {
        self.group_level as Level
    }

    #[inline(always)]
    fn effective_global(&self, global: bool) -> bool {
        let gd = self.global_defs;
        if gd == 0 {
            global
        } else {
            gd > 0
        }
    }

    /// tex.web §274 `new_save_level`. Returns `false` (and opens nothing) when `MAX_GROUP_LEVEL`
    /// groups are already open; the caller reports "TeX capacity exceeded, sorry [grouping
    /// levels=255]".
    #[inline]
    pub fn begin_group(&mut self) -> bool {
        if self.group_level >= MAX_GROUP_LEVEL {
            return false;
        }
        self.push_save(SaveEntry::GroupBoundary(self.group_level));
        self.group_level += 1;
        true
    }

    /// tex.web §280 `save_for_after`.
    pub fn push_aftergroup(&mut self, tok: Token) {
        if self.group_level > 0 {
            self.push_save(SaveEntry::AfterGroupToken(tok));
        }
    }

    /// Ends current lexical group, restoring scoped mutations and returning any `\aftergroup`
    /// tokens (tex.web §281 `unsave`, §282 "Clear off top level from save_stack").
    pub fn end_group_with_aftergroup(&mut self) -> (bool, Vec<Token>) {
        if self.group_level == 0 {
            return (false, Vec::new());
        }
        let mut after_tokens = Vec::new();
        let stack = Arc::make_mut(&mut self.save_stack);
        let lv = &mut self.levels;
        while let Some(entry) = stack.pop() {
            match entry {
                SaveEntry::GroupBoundary(prev_level) => {
                    self.group_level = prev_level;
                    after_tokens.reverse();
                    return (true, after_tokens);
                }
                SaveEntry::AfterGroupToken(tok) => after_tokens.push(tok),
                SaveEntry::Cs(id, old, l) => {
                    restore_slot(&mut self.cs_bindings, &mut lv.cs, id.0 as usize, old, l)
                }
                SaveEntry::Cat(cp, old, l) => {
                    let idx = cp as usize;
                    if *lv.cat.get(idx) != 0 {
                        self.catcodes.set(idx, old);
                        lv.cat.set(idx, l);
                    }
                }
                SaveEntry::Code(idx, old, l) => {
                    restore_slot(&mut self.char_codes, &mut lv.code, idx, old, l)
                }
                SaveEntry::MicrotypeCode(idx, old, l) => {
                    restore_slot(&mut self.microtype_codes, &mut lv.microtype, idx, old, l)
                }
                SaveEntry::Count(idx, old, l) => {
                    restore_slot(&mut self.counts, &mut lv.count, idx, old, l);
                    if idx == CountReg::GLOBAL_DEFS {
                        self.global_defs = *self.counts.get(CountReg::GLOBAL_DEFS);
                    }
                }
                SaveEntry::Dimen(idx, old, l) => {
                    restore_slot(&mut self.dimens, &mut lv.dimen, idx, old, l)
                }
                SaveEntry::Skip(idx, old, l) => {
                    restore_slot(&mut self.skips, &mut lv.skip, idx, old, l)
                }
                SaveEntry::Muskip(idx, old, l) => {
                    restore_slot(&mut self.muskips, &mut lv.muskip, idx, old, l)
                }
                SaveEntry::Toks(idx, old, l) => {
                    restore_slot(&mut self.toks, &mut lv.toks, idx, old, l)
                }
                SaveEntry::BoxReg(idx, old, l) => {
                    restore_slot(&mut self.boxes, &mut lv.boxes, idx, old, l)
                }
                SaveEntry::MathFam(idx, old, l) => {
                    restore_slot(&mut self.math_fams, &mut lv.math_fam, idx, old, l)
                }
                SaveEntry::Font(old, l) => {
                    if lv.font != 0 {
                        self.current_font = old;
                        lv.font = l;
                    }
                }
                SaveEntry::Color(old, l) => {
                    if lv.color != 0 {
                        self.current_color_rgba = old;
                        lv.color = l;
                    }
                }
            }
        }
        self.group_level = 0;
        after_tokens.reverse();
        (true, after_tokens)
    }

    pub fn end_group(&mut self) -> bool {
        self.end_group_with_aftergroup().0
    }

    #[inline]
    pub fn group_level(&self) -> u32 {
        self.group_level
    }

    #[inline]
    pub fn cs(&self, id: CsId) -> CsBinding {
        *self.cs_bindings.get(id.0 as usize)
    }

    #[inline]
    pub fn set_cs(&mut self, id: CsId, binding: CsBinding, global: bool) {
        let g = self.effective_global(global);
        let lvl = self.cur_level();
        let idx = id.0 as usize;
        if let Some((old, l)) =
            define_slot(&mut self.cs_bindings, &mut self.levels.cs, idx, binding, g, lvl)
        {
            self.push_save(SaveEntry::Cs(id, old, l));
        }
    }

    #[inline(always)]
    pub fn catcode_ascii(&self, b: u8) -> CatCode {
        self.catcodes.entries[b as usize]
    }

    #[inline(always)]
    pub fn catcode(&self, ch: char) -> CatCode {
        let cp = ch as u32;
        if cp < 256 {
            self.catcodes.entries[cp as usize]
        } else if ch.is_alphabetic() {
            CatCode::Letter
        } else {
            CatCode::Other
        }
    }

    pub fn set_catcode(&mut self, ch: char, cat: CatCode, global: bool) {
        let g = self.effective_global(global);
        let lvl = self.cur_level();
        let cp = (ch as u32).min(255);
        let idx = cp as usize;
        if g {
            self.catcodes.set(idx, cat);
            self.levels.cat.set(idx, 0);
            return;
        }
        let old = self.catcodes.entries[idx];
        if old == cat {
            return;
        }
        let old_level = *self.levels.cat.get(idx);
        let saved = if old_level == lvl {
            None
        } else {
            self.levels.cat.set(idx, lvl);
            Some((old, old_level))
        };
        self.catcodes.set(idx, cat);
        if let Some((old_val, l)) = saved {
            self.push_save(SaveEntry::Cat(cp, old_val, l));
        }
    }

    #[inline]
    pub fn code(&self, table: CodeTable, ch_code: usize) -> i32 {
        *self.char_codes.get(table as usize + (ch_code & 0xff))
    }

    pub fn set_code(&mut self, table: CodeTable, ch_code: usize, val: i32, global: bool) {
        let g = self.effective_global(global);
        let lvl = self.cur_level();
        let idx = table as usize + (ch_code & 0xff);
        if let Some((old, l)) =
            define_slot(&mut self.char_codes, &mut self.levels.code, idx, val, g, lvl)
        {
            self.push_save(SaveEntry::Code(idx, old, l));
        }
    }

    #[inline]
    pub fn char_to_microtype_slot(ch: char) -> Option<usize> {
        let cp = ch as u32;
        if cp < 128 {
            Some(cp as usize)
        } else {
            match ch {
                '\u{2013}' => Some(0x80), // en-dash
                '\u{2014}' => Some(0x81), // em-dash
                '\u{2018}' => Some(0x82), // left single quote
                '\u{2019}' => Some(0x83), // right single quote
                '\u{201c}' => Some(0x84), // left double quote
                '\u{201d}' => Some(0x85), // right double quote
                _ if cp < 256 => Some(cp as usize),
                _ => None,
            }
        }
    }

    #[inline]
    pub fn microtype_code(&self, table: MicrotypeTable, ch_code: usize) -> i32 {
        *self.microtype_codes.get(table as usize + (ch_code & 0xff))
    }

    pub fn set_microtype_code(
        &mut self,
        table: MicrotypeTable,
        ch_code: usize,
        val: i32,
        global: bool,
    ) {
        let g = self.effective_global(global);
        let lvl = self.cur_level();
        let idx = table as usize + (ch_code & 0xff);
        if let Some((old, l)) =
            define_slot(&mut self.microtype_codes, &mut self.levels.microtype, idx, val, g, lvl)
        {
            self.push_save(SaveEntry::MicrotypeCode(idx, old, l));
        }
    }

    #[inline]
    pub fn lpcode_for_char(&self, ch: char) -> i32 {
        Self::char_to_microtype_slot(ch)
            .map(|s| self.microtype_code(MicrotypeTable::LpCode, s))
            .unwrap_or(0)
    }

    #[inline]
    pub fn rpcode_for_char(&self, ch: char) -> i32 {
        Self::char_to_microtype_slot(ch)
            .map(|s| self.microtype_code(MicrotypeTable::RpCode, s))
            .unwrap_or(0)
    }

    #[inline]
    pub fn efcode_for_char(&self, ch: char) -> i32 {
        Self::char_to_microtype_slot(ch)
            .map(|s| self.microtype_code(MicrotypeTable::EfCode, s))
            .unwrap_or(1000)
    }

    /// Populates standard `microtype` (`mt-cmr.cfg` / `mt-ptm.cfg`) optical margin protrusion
    /// values (in thousandths of `1em`, scaled by `factor_permille / 1000`, default `1000`).
    pub fn seed_default_microtype_protrusion(&mut self, factor_permille: i32, global: bool) {
        let scale = |v: i32| -> i32 {
            ((v as i64 * factor_permille as i64) / 1000).clamp(-1000, 1000) as i32
        };
        let lp_defaults: &[(char, i32)] = &[
            ('(', 65),
            ('[', 50),
            ('"', 180),
            ('`', 160),
            ('\u{2018}', 160),
            ('\u{201c}', 180),
            ('A', 40),
            ('J', 40),
            ('T', 55),
            ('V', 55),
            ('W', 45),
            ('Y', 55),
            ('v', 40),
            ('w', 35),
            ('y', 40),
        ];
        let rp_defaults: &[(char, i32)] = &[
            ('.', 195),
            (',', 195),
            (':', 140),
            (';', 140),
            ('!', 80),
            ('?', 80),
            ('-', 167),
            ('\u{2013}', 150),
            ('\u{2014}', 200),
            (')', 65),
            (']', 50),
            ('\'', 160),
            ('"', 180),
            ('\u{2019}', 160),
            ('\u{201d}', 180),
            ('/', 100),
            ('A', 40),
            ('F', 40),
            ('K', 35),
            ('L', 50),
            ('T', 55),
            ('V', 55),
            ('W', 45),
            ('Y', 55),
            ('k', 35),
            ('r', 45),
            ('t', 35),
            ('v', 40),
            ('w', 35),
            ('y', 40),
        ];
        for &(ch, v) in lp_defaults {
            if let Some(slot) = Self::char_to_microtype_slot(ch) {
                self.set_microtype_code(MicrotypeTable::LpCode, slot, scale(v), global);
            }
        }
        for &(ch, v) in rp_defaults {
            if let Some(slot) = Self::char_to_microtype_slot(ch) {
                self.set_microtype_code(MicrotypeTable::RpCode, slot, scale(v), global);
            }
        }
    }

    #[inline]
    pub fn count(&self, idx: usize) -> i32 {
        *self.counts.get(idx)
    }

    #[inline]
    pub fn set_count(&mut self, idx: usize, val: i32, global: bool) {
        let g = self.effective_global(global);
        let lvl = self.cur_level();
        if idx == CountReg::GLOBAL_DEFS {
            self.global_defs = val;
        }
        if let Some((old, l)) = define_slot(&mut self.counts, &mut self.levels.count, idx, val, g, lvl)
        {
            self.push_save(SaveEntry::Count(idx, old, l));
        }
    }

    #[inline]
    pub fn dimen(&self, idx: usize) -> Scaled {
        *self.dimens.get(idx)
    }

    #[inline]
    pub fn set_dimen(&mut self, idx: usize, val: Scaled, global: bool) {
        let g = self.effective_global(global);
        let lvl = self.cur_level();
        if let Some((old, l)) = define_slot(&mut self.dimens, &mut self.levels.dimen, idx, val, g, lvl)
        {
            self.push_save(SaveEntry::Dimen(idx, old, l));
        }
    }

    #[inline]
    pub fn skip(&self, idx: usize) -> GlueSpec {
        *self.skips.get(idx)
    }

    pub fn set_skip(&mut self, idx: usize, val: GlueSpec, global: bool) {
        let g = self.effective_global(global);
        let lvl = self.cur_level();
        if let Some((old, l)) = define_slot(&mut self.skips, &mut self.levels.skip, idx, val, g, lvl)
        {
            self.push_save(SaveEntry::Skip(idx, old, l));
        }
    }

    #[inline]
    pub fn muskip(&self, idx: usize) -> GlueSpec {
        *self.muskips.get(idx)
    }

    pub fn set_muskip(&mut self, idx: usize, val: GlueSpec, global: bool) {
        let g = self.effective_global(global);
        let lvl = self.cur_level();
        if let Some((old, l)) =
            define_slot(&mut self.muskips, &mut self.levels.muskip, idx, val, g, lvl)
        {
            self.push_save(SaveEntry::Muskip(idx, old, l));
        }
    }

    #[inline]
    pub fn toks(&self, idx: usize) -> Option<&Arc<Vec<Token>>> {
        self.toks.get(idx).as_ref()
    }

    pub fn set_toks(&mut self, idx: usize, val: Option<Arc<Vec<Token>>>, global: bool) {
        let g = self.effective_global(global);
        let lvl = self.cur_level();
        if let Some((old, l)) = define_slot(&mut self.toks, &mut self.levels.toks, idx, val, g, lvl)
        {
            self.push_save(SaveEntry::Toks(idx, old, l));
        }
    }

    #[inline]
    pub fn box_reg(&self, idx: usize) -> Option<&Arc<BoxRegData>> {
        self.boxes.get(idx).as_ref()
    }

    pub fn set_box_reg(&mut self, idx: usize, val: Option<Arc<BoxRegData>>, global: bool) {
        let g = self.effective_global(global);
        let lvl = self.cur_level();
        if let Some((old, l)) = define_slot(&mut self.boxes, &mut self.levels.boxes, idx, val, g, lvl)
        {
            self.push_save(SaveEntry::BoxReg(idx, old, l));
        }
    }

    /// Change a box register in place, without an assignment: TeX voids a register used by
    /// `\box`/`\unhbox` (tex.web §1079, §1110) and changes `\wd`/`\ht`/`\dp` in the box node
    /// itself (§1247). Neither goes through the save stack, so neither is undone by the end of
    /// a group the register was not saved in.
    pub fn replace_box_reg_in_place(&mut self, idx: usize, val: Option<Arc<BoxRegData>>) {
        self.boxes.set(idx, val);
    }

    #[inline]
    pub fn math_fam_font(&self, script_tier: usize, fam: usize) -> u16 {
        *self.math_fams.get((script_tier.min(2) * 16) + (fam & 15))
    }

    pub fn set_math_fam_font(&mut self, script_tier: usize, fam: usize, font_id: u16, global: bool) {
        let g = self.effective_global(global);
        let lvl = self.cur_level();
        let idx = (script_tier.min(2) * 16) + (fam & 15);
        if let Some((old, l)) =
            define_slot(&mut self.math_fams, &mut self.levels.math_fam, idx, font_id, g, lvl)
        {
            self.push_save(SaveEntry::MathFam(idx, old, l));
        }
    }

    #[inline]
    pub fn font(&self) -> FontKey {
        self.current_font
    }

    /// Scalar version of `define_slot` for single-entry state (current font, color).
    #[inline]
    fn define_scalar<T: PartialEq + Copy>(
        slot: &mut T,
        level: &mut Level,
        val: T,
        global: bool,
        cur_level: Level,
    ) -> Option<(T, Level)> {
        if global {
            *slot = val;
            *level = 0;
            return None;
        }
        if *slot == val {
            return None;
        }
        let saved = if *level == cur_level {
            None
        } else {
            let old = (*slot, *level);
            *level = cur_level;
            Some(old)
        };
        *slot = val;
        saved
    }

    pub fn set_font(&mut self, font: FontKey, global: bool) {
        let g = self.effective_global(global);
        let lvl = self.cur_level();
        if let Some((old, l)) =
            Self::define_scalar(&mut self.current_font, &mut self.levels.font, font, g, lvl)
        {
            self.push_save(SaveEntry::Font(old, l));
        }
    }

    #[inline]
    pub fn color_rgba(&self) -> u32 {
        self.current_color_rgba
    }

    pub fn set_color_rgba(&mut self, rgba: u32, global: bool) {
        let g = self.effective_global(global);
        let lvl = self.cur_level();
        if let Some((old, l)) = Self::define_scalar(
            &mut self.current_color_rgba,
            &mut self.levels.color,
            rgba,
            g,
            lvl,
        ) {
            self.push_save(SaveEntry::Color(old, l));
        }
    }

    /// Sub-microsecond 128-bit deterministic state fingerprint across all CoW tables
    /// and active lexical scope entries.
    pub fn state_hash(&self) -> u128 {
        let cs_h = self.cs_bindings.table_hash();
        let cat_h = self.catcodes.table_hash();
        let cod_h = self.char_codes.table_hash();
        let mt_h = self.microtype_codes.table_hash();
        let cnt_h = self.counts.table_hash();
        let dim_h = self.dimens.table_hash();
        let skp_h = self.skips.table_hash();
        let msk_h = self.muskips.table_hash();
        let tok_h = self.toks.table_hash();
        let box_h = self.boxes.table_hash();
        let fam_h = self.math_fams.table_hash();
        // Levels decide what a later group end restores, so they are part of the state. At
        // the outermost level every level is `level_one` (tex.web §270: no entry has a level
        // above `cur_level`), so they need no hashing there.
        let mut lvl_h = 0u64;
        if self.group_level > 0 {
            let mut h = DetHasher::with_seed(0x0a28_2f8e_c35d_4b19);
            for t in self.levels.tables() {
                h.write_u64(t.table_hash());
            }
            h.write_u8(self.levels.font);
            h.write_u8(self.levels.color);
            lvl_h = h.finish();
        }

        let mut h1 = DetHasher::with_seed(0x243f_6a88_85a3_08d3);
        let mut h2 = DetHasher::with_seed(0x1319_8a2e_0370_7344);
        for h in [&mut h1, &mut h2] {
            h.write_u64(cs_h);
            h.write_u64(cat_h);
            h.write_u64(cod_h);
            h.write_u64(mt_h);
            h.write_u64(cnt_h);
            h.write_u64(dim_h);
            h.write_u64(skp_h);
            h.write_u64(msk_h);
            h.write_u64(tok_h);
            h.write_u64(box_h);
            h.write_u64(fam_h);
            h.write_u64(lvl_h);
            h.write_u32(self.group_level);
            h.write_usize(self.save_stack.len());
            for entry in self.save_stack.iter() {
                entry.hash(h);
            }
            self.current_font.hash(h);
            h.write_u32(self.current_color_rgba);
        }
        ((h1.finish() as u128) << 64) | (h2.finish() as u128)
    }

    /// Diagnostics helper: total CoW blocks shared with another `Eqtb` snapshot.
    pub fn shared_cow_blocks(&self, other: &Self) -> (usize, usize) {
        let level_tables = self.levels.tables();
        let lvl_shared: usize = level_tables
            .iter()
            .zip(other.levels.tables())
            .map(|(a, b)| a.shared_blocks(b))
            .sum();
        let lvl_total: usize = level_tables.iter().map(|t| t.block_count()).sum();
        let shared = lvl_shared
            + self.cs_bindings.shared_blocks(&other.cs_bindings)
            + self.catcodes.shared_blocks(&other.catcodes)
            + self.char_codes.shared_blocks(&other.char_codes)
            + self.microtype_codes.shared_blocks(&other.microtype_codes)
            + self.counts.shared_blocks(&other.counts)
            + self.dimens.shared_blocks(&other.dimens)
            + self.skips.shared_blocks(&other.skips)
            + self.muskips.shared_blocks(&other.muskips)
            + self.toks.shared_blocks(&other.toks)
            + self.boxes.shared_blocks(&other.boxes)
            + self.math_fams.shared_blocks(&other.math_fams);
        let total = lvl_total
            + self.cs_bindings.block_count()
            + self.catcodes.block_count()
            + self.char_codes.block_count()
            + self.microtype_codes.block_count()
            + self.counts.block_count()
            + self.dimens.block_count()
            + self.skips.block_count()
            + self.muskips.block_count()
            + self.toks.block_count()
            + self.boxes.block_count()
            + self.math_fams.block_count();
        (shared, total)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every named register slot of a bank (`impl CountReg { .. }` etc.) must be distinct:
    /// two features sharing a slot corrupt each other silently (citation mode and caption
    /// flags shared count 4282 until 2026-12-04). Range markers (`*_BASE`, `*_LIMIT`,
    /// `TOTAL_SLOTS`) may coincide with a register. Engine-private registers belong in this
    /// file, so this test sees all of them.
    #[test]
    fn named_register_slots_are_unique_per_bank() {
        let src = include_str!("eqtb.rs");
        for bank in ["CountReg", "DimenReg", "SkipReg", "MuskipReg", "ToksReg", "BoxReg"] {
            let start = src.find(&format!("\nimpl {bank} {{")).expect(bank);
            let body = &src[start..];
            let body = &body[..body.find("\n}\n").expect(bank)];
            let mut seen: std::collections::HashMap<u64, &str> = std::collections::HashMap::new();
            for line in body.lines() {
                let line = line.trim();
                let Some(rest) = line.strip_prefix("pub const ") else { continue };
                let Some((name, rest)) = rest.split_once(": usize = ") else { continue };
                let Ok(value) = rest.trim_end_matches(';').trim().parse::<u64>() else { continue };
                if name.ends_with("_BASE") || name.ends_with("_LIMIT") || name == "TOTAL_SLOTS" {
                    continue;
                }
                if let Some(other) = seen.insert(value, name) {
                    panic!("{bank}: {other} and {name} share slot {value}");
                }
            }
        }
    }

    #[test]
    fn global_assignment_survives_enclosing_group_end() {
        // tex.web §283: `\count1=1 {\count1=2 \global\count1=3 }` leaves 3.
        let mut eq = Eqtb::new();
        eq.set_count(1, 1, false);
        eq.begin_group();
        eq.set_count(1, 2, false);
        eq.set_count(1, 3, true);
        eq.end_group();
        assert_eq!(eq.count(1), 3);

        // `\count1=1 {{\count1=2 {\global\count1=7 }} ... }`: 7 at every level.
        eq.set_count(1, 1, false);
        eq.begin_group();
        eq.begin_group();
        eq.set_count(1, 2, false);
        eq.begin_group();
        eq.set_count(1, 7, true);
        eq.end_group();
        eq.end_group();
        assert_eq!(eq.count(1), 7);
        eq.end_group();
        assert_eq!(eq.count(1), 7);
    }

    #[test]
    fn local_after_global_is_undone_and_global_value_stays() {
        let mut eq = Eqtb::new();
        let id = CsId(5);
        let letter = |ch| CsBinding::LetChar(ch, CatCode::Letter);
        eq.set_cs(id, letter('a'), false);
        eq.begin_group();
        eq.set_cs(id, letter('b'), false);
        eq.set_cs(id, letter('c'), true);
        eq.set_cs(id, letter('d'), false);
        eq.end_group();
        assert_eq!(eq.cs(id), letter('c'));
    }

    #[test]
    fn repeated_local_assignments_save_once_per_level() {
        let mut eq = Eqtb::new();
        eq.begin_group();
        let base = eq.save_stack_len();
        for v in 0..1000 {
            eq.set_count(1, v, false);
            eq.set_dimen(2, Scaled::from_sp(v), false);
            eq.set_font(FontKey::styled(FontStyle::Bold, Scaled::from_sp(v + 1)), false);
        }
        assert_eq!(eq.save_stack_len(), base + 3);
        eq.end_group();
        assert_eq!(eq.count(1), 0);
        assert_eq!(eq.dimen(2), Scaled::ZERO);
        assert_eq!(eq.font(), FontKey::default());
        assert_eq!(eq.save_stack_len(), 0);
    }

    #[test]
    fn globaldefs_and_aftergroup_order() {
        let mut eq = Eqtb::new();
        eq.set_count(1, 1, false);
        eq.set_count(CountReg::GLOBAL_DEFS, 1, false);
        eq.begin_group();
        eq.set_count(1, 9, false);
        eq.end_group();
        assert_eq!(eq.count(1), 9);
        eq.set_count(CountReg::GLOBAL_DEFS, -1, false);
        eq.begin_group();
        eq.set_count(1, 4, true);
        eq.end_group();
        assert_eq!(eq.count(1), 9);
        eq.set_count(CountReg::GLOBAL_DEFS, 0, false);

        let tok = |ch| {
            Token::new(TokenKind::Char { ch, cat: CatCode::Letter }, SourceSpan::default())
        };
        eq.begin_group();
        eq.push_aftergroup(tok('A'));
        eq.push_aftergroup(tok('B'));
        let (closed, after) = eq.end_group_with_aftergroup();
        assert!(closed);
        assert_eq!(after, vec![tok('A'), tok('B')]);
    }

    #[test]
    fn group_nesting_is_limited_like_tex() {
        let mut eq = Eqtb::new();
        for _ in 0..MAX_GROUP_LEVEL {
            assert!(eq.begin_group());
        }
        assert!(!eq.begin_group());
        assert_eq!(eq.group_level(), MAX_GROUP_LEVEL);
        eq.set_count(1, 5, false);
        while eq.end_group() {}
        assert_eq!(eq.count(1), 0);
    }

    #[test]
    fn save_stack_overflow_is_flagged() {
        let mut eq = Eqtb::new();
        eq.save_size = 100;
        eq.begin_group();
        let tok = Token::new(TokenKind::ParamSlot(1), SourceSpan::default());
        for _ in 0..99 {
            eq.push_aftergroup(tok);
        }
        assert!(!eq.save_overflowed());
        eq.push_aftergroup(tok);
        assert!(eq.save_overflowed());
    }

    #[test]
    fn levels_are_part_of_the_state_hash() {
        // Same values, but one is local and one global: a later group end differs.
        let mut a = Eqtb::new();
        let mut b = Eqtb::new();
        a.begin_group();
        b.begin_group();
        a.set_count(1, 5, false);
        b.set_count(1, 5, false);
        b.set_count(1, 5, true);
        assert_ne!(a.state_hash(), b.state_hash());
        a.end_group();
        b.end_group();
        assert_eq!(a.count(1), 0);
        assert_eq!(b.count(1), 5);
    }

    #[test]
    fn private_register_slots_stay_disjoint_from_etex_user_registers() {
        for n in [0usize, 1, 255, 3500, 3870, 4095, 4096, 5000, MAX_REG_NUM] {
            let s = reg_slot(n);
            assert!(s < 4096 || s >= HIGH_REG_BASE, "reg_slot({n}) = {s}");
            assert_eq!(slot_reg(s), Some(n));
        }
        for private in CountReg::USER_LIMIT..CountReg::TOTAL_SLOTS {
            assert_eq!(slot_reg(private), None);
        }
        assert_eq!(CountReg::TOTAL_SLOTS % 256, 0);
        assert_eq!(DimenReg::TOTAL_SLOTS % 256, 0);
        assert_eq!(SkipReg::TOTAL_SLOTS % 256, 0);
        assert_eq!(MuskipReg::TOTAL_SLOTS % 256, 0);
        assert_eq!(ToksReg::TOTAL_SLOTS % 256, 0);
        assert_eq!(BoxReg::TOTAL_SLOTS % 256, 0);
    }
}
