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
use ferritex_core::eqtb::{reg_slot, slot_reg};
use scan::Level;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ColAlign {
    Left,
    Center,
    Right,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum TableCellSegment {
    Text { text: String, bold: bool },
    Math(MathFormula),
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
    // e-TeX mu glue (appended to keep `.rtexfmt` primitive ids stable)
    MuExpr,
    MuToGlue,
    GlueToMu,
    // LaTeX page-bottom declarations
    FlushBottom,
    RaggedBottom,
    // TikZ preamble command (the TikZ emulator needs no libraries loaded)
    UseTikzLibrary,
    // TeX math-mode primitives (\over, \left, \mathchar, ...), handled by name in math
    MathOnly,
    // pdfTeX `extension` commands, dispatched by name
    PdfExtension,
    // pdfTeX `last_item`s: \pdflastobj, \pdfrandomseed, \parshapelength, ...
    PdfLastItem,
    // pdfTeX `convert`s: \pdfuniformdeviate, \pdffontname, ...
    PdfConvert,
    // \knbscode-style font/character integers
    PdfFontCharInt,
    PdfNoLigatures,
    // \/ (italic correction)
    ItalicCorrection,
    // \pdfprimitive
    PdfPrimitive,
    // \beginL..\endR, \pagediscards, \splitdiscards: no effect here
    NoOpPrimitive,
    // \pdfcopyfont, \letterspacefont
    CopyFont,
    // `\-`: a discretionary hyphen (tex.web §1117)
    DiscHyphen,
    // LaTeX: \frenchspacing, \nonfrenchspacing, \@, \raggedright, \raggedleft
    FrenchSpacing,
    NonFrenchSpacing,
    AtSpaceFactor,
    RaggedRight,
    RaggedLeft,
    // LaTeX's \maybe@ic after/inside \textit{..} & co. (internal)
    MaybeItalicCorrection,
    // The \endgroup of \end{env}, run after the environment's end code (internal)
    DeferredEndGroup,
    // LaTeX text symbols (\textbackslash, \textendash, \ldots, ...), dispatched by name
    TextSymbol,
    // Wave 1 native LaTeX2e / arXiv package & class primitives (appended to keep ids stable)
    SwitchEm,
    SwitchFontMisc,
    TextWrapPass,
    NewEnvironment,
    NewCounter,
    PrintCounter,
    Xspace,
    LatexNoopZero,
    LatexNoopOptOneArg,
    LatexNoopTwoArgs,
    LatexBoxCmd,
    AuthorMeta,
    MultiRow,
    SubFloat,
    EpsFig,
    DeclarePairedDelimiter,
    IeeeParStart,
    NewLength,
    TextSuperSub,
    LatexFootnoteMark,
    GeometryCmd,
    // Wave 2 native LaTeX2e / arXiv primitives (appended to keep ids stable)
    NativeMathCmd,
    NewIf,
    AtIfUndefined,
    AtBeginDocument,
    IfthenCmd,
    NfssFontCmd,
    Algo2eBlock,
    Algo2eKw,
    Algo2eDef,
    AlgNewCommand,
    IncludePdf,
    ConferenceMeta,
    JournalMeta,
    BibMeta,
    AcronymCmd,
    TableColorCmd,
    PictureCmd,
    CenterDecl,
    QedCmd,
    // Wave 3 native LaTeX2e / Plain TeX / arXiv primitives (appended to keep ids stable)
    AllocReg,
    PlainGlueBreak,
    EtoolboxExpand,
    EtoolboxStmt,
    TikzStandaloneCmd,
    Wave3MetaCmd,
    Wave3MetaCmd2,
    Wave3TheoremCmd,
    Wave3TableCaptionCmd,
    Wave3FontTextCmd,
    Wave3ListCmd,
    Wave3AlgoCmd,
    Wave3PkgMacroCmd,
    Wave3BibAstroCmd,
    Wave3PolishCmd,
    Wave3PolishCmd2,
    // New primitives go above this line; then update `PrimId::LAST`.
}

/// The largest primitive id this build knows, for validating format files.
pub fn max_primitive_id() -> u16 {
    PrimId::LAST as u16
}

/// Whether a `CsBinding::Primitive` value from a format names a primitive of this build
/// (the low bits a `PrimId`, the high bits which of its names).
pub fn is_known_primitive(value: u16) -> bool {
    PrimId::from_u16(value).is_some()
}

/// TeX82/e-TeX/pdfTeX primitives (names that share a `PrimId` still get distinct binding
/// values, see [`prim_values`]). The first name listed for a `PrimId` gets the plain value
/// `PrimId as u16`, so `\relax` must come before the other names mapped to `PrimId::Relax`.
static CORE_PRIMS: &[(&str, PrimId)] = &[
    ("par", PrimId::Par),
    ("relax", PrimId::Relax),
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
    ("muexpr", PrimId::MuExpr),
    ("mutoglue", PrimId::MuToGlue),
    ("gluetomu", PrimId::GlueToMu),
    ("csname", PrimId::Csname),
    ("endcsname", PrimId::Endcsname),
    ("string", PrimId::StringPrim),
    ("meaning", PrimId::Meaning),
    ("romannumeral", PrimId::RomanNumeral),
    ("the", PrimId::The),
    ("number", PrimId::Number),
    ("jobname", PrimId::Jobname),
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
    ("-", PrimId::DiscHyphen),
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
    // TeX math primitives and pdfTeX extensions completing pdfTeX's primitive set
    ("above", PrimId::MathOnly),
    ("abovewithdelims", PrimId::MathOnly),
    ("atop", PrimId::MathOnly),
    ("atopwithdelims", PrimId::MathOnly),
    ("over", PrimId::MathOnly),
    ("overwithdelims", PrimId::MathOnly),
    ("delimiter", PrimId::MathOnly),
    ("eqno", PrimId::MathOnly),
    ("leqno", PrimId::MathOnly),
    ("left", PrimId::MathOnly),
    ("middle", PrimId::MathOnly),
    ("right", PrimId::MathOnly),
    ("displaylimits", PrimId::MathOnly),
    ("limits", PrimId::MathOnly),
    ("nolimits", PrimId::MathOnly),
    ("mathaccent", PrimId::MathOnly),
    ("mathchar", PrimId::MathOnly),
    ("mathchoice", PrimId::MathOnly),
    ("mathbin", PrimId::MathOnly),
    ("mathclose", PrimId::MathOnly),
    ("mathinner", PrimId::MathOnly),
    ("mathop", PrimId::MathOnly),
    ("mathopen", PrimId::MathOnly),
    ("mathord", PrimId::MathOnly),
    ("mathpunct", PrimId::MathOnly),
    ("mathrel", PrimId::MathOnly),
    ("overline", PrimId::MathOnly),
    ("underline", PrimId::MathOnly),
    ("displaystyle", PrimId::MathOnly),
    ("scriptscriptstyle", PrimId::MathOnly),
    ("scriptstyle", PrimId::MathOnly),
    ("textstyle", PrimId::MathOnly),
    ("nonscript", PrimId::MathOnly),
    ("radical", PrimId::MathOnly),
    ("pdfannot", PrimId::PdfExtension),
    ("pdffakespace", PrimId::PdfExtension),
    ("pdffontattr", PrimId::PdfExtension),
    ("pdfglyphtounicode", PrimId::PdfExtension),
    ("pdfincludechars", PrimId::PdfExtension),
    ("pdfinterwordspaceoff", PrimId::PdfExtension),
    ("pdfinterwordspaceon", PrimId::PdfExtension),
    ("pdfnobuiltintounicode", PrimId::PdfExtension),
    ("pdfobj", PrimId::PdfExtension),
    ("pdfrefobj", PrimId::PdfExtension),
    ("pdfrefxform", PrimId::PdfExtension),
    ("pdfrunninglinkoff", PrimId::PdfExtension),
    ("pdfrunninglinkon", PrimId::PdfExtension),
    ("pdfsetrandomseed", PrimId::PdfExtension),
    ("pdfsnaprefpoint", PrimId::PdfExtension),
    ("pdfsnapy", PrimId::PdfExtension),
    ("pdfsnapycomp", PrimId::PdfExtension),
    ("pdfspacefont", PrimId::PdfExtension),
    ("pdfstartthread", PrimId::PdfExtension),
    ("pdfthread", PrimId::PdfExtension),
    ("pdfxform", PrimId::PdfExtension),
    ("setlanguage", PrimId::PdfExtension),
    ("parshapedimen", PrimId::PdfLastItem),
    ("parshapeindent", PrimId::PdfLastItem),
    ("parshapelength", PrimId::PdfLastItem),
    ("pdflastannot", PrimId::PdfLastItem),
    ("pdflastlink", PrimId::PdfLastItem),
    ("pdflastobj", PrimId::PdfLastItem),
    ("pdflastxform", PrimId::PdfLastItem),
    ("pdflastximagecolordepth", PrimId::PdfLastItem),
    ("pdflastxpos", PrimId::PdfLastItem),
    ("pdflastypos", PrimId::PdfLastItem),
    ("pdfrandomseed", PrimId::PdfLastItem),
    ("pdfretval", PrimId::PdfLastItem),
    ("leftmarginkern", PrimId::PdfConvert),
    ("rightmarginkern", PrimId::PdfConvert),
    ("pdffontname", PrimId::PdfConvert),
    ("pdffontobjnum", PrimId::PdfConvert),
    ("pdffontsize", PrimId::PdfConvert),
    ("pdfinsertht", PrimId::PdfConvert),
    ("pdflastmatch", PrimId::PdfConvert),
    ("pdfmatch", PrimId::PdfConvert),
    ("pdfnormaldeviate", PrimId::PdfConvert),
    ("pdfpageref", PrimId::PdfConvert),
    ("pdfuniformdeviate", PrimId::PdfConvert),
    ("pdfxformname", PrimId::PdfConvert),
    ("pdfximagebbox", PrimId::PdfConvert),
    ("knaccode", PrimId::PdfFontCharInt),
    ("knbccode", PrimId::PdfFontCharInt),
    ("knbscode", PrimId::PdfFontCharInt),
    ("shbscode", PrimId::PdfFontCharInt),
    ("stbscode", PrimId::PdfFontCharInt),
    ("tagcode", PrimId::PdfFontCharInt),
    ("pdfnoligatures", PrimId::PdfNoLigatures),
    ("/", PrimId::ItalicCorrection),
    ("pdfprimitive", PrimId::PdfPrimitive),
    ("beginL", PrimId::NoOpPrimitive),
    ("beginR", PrimId::NoOpPrimitive),
    ("endL", PrimId::NoOpPrimitive),
    ("endR", PrimId::NoOpPrimitive),
    ("pagediscards", PrimId::NoOpPrimitive),
    ("splitdiscards", PrimId::NoOpPrimitive),
    ("pdfcopyfont", PrimId::CopyFont),
    ("letterspacefont", PrimId::CopyFont),
];

/// LaTeX-layer commands implemented natively (not registered for pure INITEX runs).
static LATEX_PRIMS: &[(&str, PrimId)] = &[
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
    (".", PrimId::LatexAccent),
    ("d", PrimId::LatexAccent),
    ("b", PrimId::LatexAccent),
    ("k", PrimId::LatexAccent),
    ("r", PrimId::LatexAccent),
    ("t", PrimId::LatexAccent),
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
    ("frenchspacing", PrimId::FrenchSpacing),
    ("nonfrenchspacing", PrimId::NonFrenchSpacing),
    ("@", PrimId::AtSpaceFactor),
    ("raggedright", PrimId::RaggedRight),
    ("raggedleft", PrimId::RaggedLeft),
    ("__ferritex_maybe_ic", PrimId::MaybeItalicCorrection),
    ("__ferritex_endgroup", PrimId::DeferredEndGroup),
    // LaTeX's text symbols (OT1/OMS/OML definitions of latex.ltx and ot1enc.def)
    ("textbackslash", PrimId::TextSymbol),
    ("textbar", PrimId::TextSymbol),
    ("textless", PrimId::TextSymbol),
    ("textgreater", PrimId::TextSymbol),
    ("textbraceleft", PrimId::TextSymbol),
    ("textbraceright", PrimId::TextSymbol),
    ("textbullet", PrimId::TextSymbol),
    ("textperiodcentered", PrimId::TextSymbol),
    ("textasteriskcentered", PrimId::TextSymbol),
    ("textdagger", PrimId::TextSymbol),
    ("textdaggerdbl", PrimId::TextSymbol),
    ("textsection", PrimId::TextSymbol),
    ("textparagraph", PrimId::TextSymbol),
    ("textasciicircum", PrimId::TextSymbol),
    ("textasciitilde", PrimId::TextSymbol),
    ("textunderscore", PrimId::TextSymbol),
    ("textdollar", PrimId::TextSymbol),
    ("textendash", PrimId::TextSymbol),
    ("textemdash", PrimId::TextSymbol),
    ("textquoteleft", PrimId::TextSymbol),
    ("textquoteright", PrimId::TextSymbol),
    ("textquotedblleft", PrimId::TextSymbol),
    ("textquotedblright", PrimId::TextSymbol),
    ("textexclamdown", PrimId::TextSymbol),
    ("textquestiondown", PrimId::TextSymbol),
    ("i", PrimId::TextSymbol),
    ("j", PrimId::TextSymbol),
    ("pounds", PrimId::TextSymbol),
    ("textsterling", PrimId::TextSymbol),
    ("dots", PrimId::TextSymbol),
    ("ldots", PrimId::TextSymbol),
    ("textellipsis", PrimId::TextSymbol),
    ("slash", PrimId::TextSymbol),
    ("SS", PrimId::TextSymbol),
    ("LaTeXe", PrimId::TextSymbol),
    ("copyright", PrimId::TextSymbol),
    ("textcopyright", PrimId::TextSymbol),
    ("textregistered", PrimId::TextSymbol),
    ("texttrademark", PrimId::TextSymbol),
    ("textvisiblespace", PrimId::TextSymbol),
    ("textcompwordmark", PrimId::TextSymbol),
    ("guillemotleft", PrimId::TextSymbol),
    ("guillemotright", PrimId::TextSymbol),
    ("guilsinglleft", PrimId::TextSymbol),
    ("guilsinglright", PrimId::TextSymbol),
    ("quotedblbase", PrimId::TextSymbol),
    ("quotesinglbase", PrimId::TextSymbol),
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
    ("usetikzlibrary", PrimId::UseTikzLibrary),
    ("usepgflibrary", PrimId::UseTikzLibrary),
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
    ("__ferritex_maketitle", PrimId::MakeTitle),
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
    // Font switches & text wrappers
    ("em", PrimId::SwitchEm),
    ("upshape", PrimId::SwitchFontMisc),
    ("mdseries", PrimId::SwitchFontMisc),
    ("sffamily", PrimId::SwitchFontMisc),
    ("sf", PrimId::SwitchFontMisc),
    ("slshape", PrimId::SwitchIt),
    ("scshape", PrimId::SwitchFontMisc),
    ("sc", PrimId::SwitchFontMisc),
    ("protect", PrimId::Relax),
    ("textsf", PrimId::TextWrapPass),
    ("textup", PrimId::TextWrapPass),
    ("textmd", PrimId::TextWrapPass),
    ("textnormal", PrimId::TextWrapPass),
    ("text", PrimId::LatexBoxCmd),
    ("textsuperscript", PrimId::TextSuperSub),
    ("textsubscript", PrimId::TextSuperSub),
    ("newlength", PrimId::NewLength),
    ("footnotemark", PrimId::LatexFootnoteMark),
    ("footnotetext", PrimId::LatexFootnoteMark),
    ("geometry", PrimId::GeometryCmd),
    ("newgeometry", PrimId::GeometryCmd),
    ("restoregeometry", PrimId::LatexNoopZero),
    ("tikzset", PrimId::LatexNoopOptOneArg),
    ("pgfplotsset", PrimId::LatexNoopOptOneArg),
    ("todo", PrimId::LatexNoopOptOneArg),
    ("linenumbers", PrimId::LatexNoopZero),
    ("nolinenumbers", PrimId::LatexNoopZero),
    ("fancyhf", PrimId::LatexNoopOptOneArg),
    ("fancyhead", PrimId::LatexNoopOptOneArg),
    ("fancyfoot", PrimId::LatexNoopOptOneArg),
    ("lhead", PrimId::LatexNoopOptOneArg),
    ("chead", PrimId::LatexNoopOptOneArg),
    ("rhead", PrimId::LatexNoopOptOneArg),
    ("lfoot", PrimId::LatexNoopOptOneArg),
    ("cfoot", PrimId::LatexNoopOptOneArg),
    ("rfoot", PrimId::LatexNoopOptOneArg),
    ("subjclass", PrimId::AuthorMeta),
    ("journal", PrimId::AuthorMeta),
    ("pacs", PrimId::AuthorMeta),
    ("preprint", PrimId::AuthorMeta),
    ("abstract", PrimId::TextWrapPass),
    ("newcite", PrimId::CiteT),
    ("shortcite", PrimId::Cite),
    ("citename", PrimId::CiteAuthor),
    ("adjustbox", PrimId::ResizeBox),
    ("textsl", PrimId::TextIt),
    ("uline", PrimId::TextWrapPass),
    ("underline", PrimId::TextWrapPass),
    ("uwave", PrimId::TextWrapPass),
    ("uuline", PrimId::TextWrapPass),
    ("sout", PrimId::TextWrapPass),
    ("xout", PrimId::TextWrapPass),
    ("hl", PrimId::TextWrapPass),
    ("ul", PrimId::TextWrapPass),
    ("st", PrimId::TextWrapPass),
    ("MakeUppercase", PrimId::TextSc),
    ("MakeLowercase", PrimId::TextWrapPass),
    ("ensuremath", PrimId::TextWrapPass),
    ("urlprefix", PrimId::LatexNoopZero),
    ("doi", PrimId::Url),
    ("eprint", PrimId::Url),
    ("path", PrimId::Url),
    // Environments & counters
    ("newenvironment", PrimId::NewEnvironment),
    ("renewenvironment", PrimId::NewEnvironment),
    ("provideenvironment", PrimId::NewEnvironment),
    ("newcounter", PrimId::NewCounter),
    ("numberwithin", PrimId::NewCounter),
    ("counterwithin", PrimId::NewCounter),
    ("counterwithout", PrimId::NewCounter),
    ("arabic", PrimId::PrintCounter),
    ("roman", PrimId::PrintCounter),
    ("Roman", PrimId::PrintCounter),
    ("alph", PrimId::PrintCounter),
    ("Alph", PrimId::PrintCounter),
    ("fnsymbol", PrimId::PrintCounter),
    ("value", PrimId::PrintCounter),
    ("xspace", PrimId::Xspace),
    // Zero-arg document/layout/package switches
    ("IEEEpeerreviewmaketitle", PrimId::LatexNoopZero),
    ("IEEEoverridecommandlockouts", PrimId::LatexNoopZero),
    ("overrideIEEEmargins", PrimId::LatexNoopZero),
    ("IEEEdisplaynontitleabstractindextext", PrimId::LatexNoopZero),
    ("IEEEnormalspace", PrimId::LatexNoopZero),
    ("sloppy", PrimId::LatexNoopZero),
    ("fussy", PrimId::LatexNoopZero),
    ("normalem", PrimId::LatexNoopZero),
    ("ULforem", PrimId::LatexNoopZero),
    ("singlespacing", PrimId::LatexNoopZero),
    ("onehalfspacing", PrimId::LatexNoopZero),
    ("doublespacing", PrimId::LatexNoopZero),
    ("tableofcontents", PrimId::LatexNoopZero),
    ("listoffigures", PrimId::LatexNoopZero),
    ("listoftables", PrimId::LatexNoopZero),
    ("DontPrintSemicolon", PrimId::LatexNoopZero),
    ("SetAlgoLined", PrimId::LatexNoopZero),
    ("SetAlgoNoLine", PrimId::LatexNoopZero),
    ("LinesNumbered", PrimId::LatexNoopZero),
    ("ContinuedFloat", PrimId::LatexNoopZero),
    ("frontmatter", PrimId::LatexNoopZero),
    ("mainmatter", PrimId::LatexNoopZero),
    ("backmatter", PrimId::LatexNoopZero),
    ("balance", PrimId::LatexNoopZero),
    ("flushend", PrimId::LatexNoopZero),
    ("leavevmode", PrimId::LatexNoopZero),
    ("null", PrimId::LatexNoopZero),
    ("strut", PrimId::LatexNoopZero),
    ("mathstrut", PrimId::LatexNoopZero),
    ("hrulefill", PrimId::Hfill),
    ("dotfill", PrimId::Hfill),
    ("cleardoublepage", PrimId::NewPage),
    ("allowdisplaybreaks", PrimId::LatexNoopOptOneArg),
    ("displaybreak", PrimId::LatexNoopOptOneArg),
    ("linebreak", PrimId::LatexNoopOptOneArg),
    ("nolinebreak", PrimId::LatexNoopOptOneArg),
    ("nopagebreak", PrimId::LatexNoopOptOneArg),
    // One-arg (with optional `[...]`) configuration & metadata commands
    ("pagestyle", PrimId::LatexNoopOptOneArg),
    ("thispagestyle", PrimId::LatexNoopOptOneArg),
    ("pagenumbering", PrimId::LatexNoopOptOneArg),
    ("nocite", PrimId::LatexNoopOptOneArg),
    ("captionsetup", PrimId::LatexNoopOptOneArg),
    ("subcaptionsetup", PrimId::LatexNoopOptOneArg),
    ("DeclareGraphicsExtensions", PrimId::LatexNoopOptOneArg),
    ("mathtoolsset", PrimId::LatexNoopOptOneArg),
    ("setlist", PrimId::LatexNoopOptOneArg),
    ("floatstyle", PrimId::LatexNoopOptOneArg),
    ("restylefloat", PrimId::LatexNoopOptOneArg),
    ("selectlanguage", PrimId::LatexNoopOptOneArg),
    ("setstretch", PrimId::LatexNoopOptOneArg),
    ("enlargethispage", PrimId::LatexNoopOptOneArg),
    ("urlstyle", PrimId::LatexNoopOptOneArg),
    ("RequirePackage", PrimId::UsePackage),
    ("RestyleAlgo", PrimId::LatexNoopOptOneArg),
    // Two-arg configuration commands
    ("markboth", PrimId::LatexNoopTwoArgs),
    ("markright", PrimId::LatexNoopOptOneArg),
    ("newcolumntype", PrimId::LatexNoopTwoArgs),
    ("DeclareGraphicsRule", PrimId::LatexNoopTwoArgs),
    ("SetKwInput", PrimId::LatexNoopTwoArgs),
    ("SetKwData", PrimId::LatexNoopTwoArgs),
    ("SetKwFunction", PrimId::LatexNoopTwoArgs),
    ("SetKwInOut", PrimId::LatexNoopTwoArgs),
    ("SetKwBlock", PrimId::LatexNoopTwoArgs),
    ("SetKwComment", PrimId::LatexNoopTwoArgs),
    ("SetKwProg", PrimId::LatexNoopTwoArgs),
    ("SetKw", PrimId::LatexNoopTwoArgs),
    ("addcontentsline", PrimId::LatexNoopTwoArgs),
    ("newfloat", PrimId::LatexNoopTwoArgs),
    ("crefname", PrimId::LatexNoopTwoArgs),
    ("Crefname", PrimId::LatexNoopTwoArgs),
    ("PassOptionsToPackage", PrimId::LatexNoopTwoArgs),
    ("PassOptionsToClass", PrimId::LatexNoopTwoArgs),
    ("foreignlanguage", PrimId::LatexNoopTwoArgs),
    // Boxes, rules, phantoms
    ("mbox", PrimId::LatexBoxCmd),
    ("fbox", PrimId::LatexBoxCmd),
    ("framebox", PrimId::LatexBoxCmd),
    ("makebox", PrimId::LatexBoxCmd),
    ("parbox", PrimId::LatexBoxCmd),
    ("raisebox", PrimId::LatexBoxCmd),
    ("centerline", PrimId::LatexBoxCmd),
    ("leftline", PrimId::LatexBoxCmd),
    ("rightline", PrimId::LatexBoxCmd),
    ("llap", PrimId::LatexBoxCmd),
    ("rlap", PrimId::LatexBoxCmd),
    ("sbox", PrimId::LatexBoxCmd),
    ("savebox", PrimId::LatexBoxCmd),
    ("usebox", PrimId::LatexBoxCmd),
    ("newsavebox", PrimId::LatexBoxCmd),
    ("rule", PrimId::LatexBoxCmd),
    ("phantom", PrimId::LatexBoxCmd),
    ("hphantom", PrimId::LatexBoxCmd),
    ("vphantom", PrimId::LatexBoxCmd),
    ("smash", PrimId::LatexBoxCmd),
    // Class author & frontmatter macros
    ("address", PrimId::AuthorMeta),
    ("affil", PrimId::AuthorMeta),
    ("IEEEauthorblockN", PrimId::AuthorMeta),
    ("IEEEauthorblockA", PrimId::AuthorMeta),
    ("IEEEmembership", PrimId::AuthorMeta),
    ("IEEEauthorrefmark", PrimId::AuthorMeta),
    ("name", PrimId::AuthorMeta),
    ("inst", PrimId::AuthorMeta),
    ("institution", PrimId::AuthorMeta),
    ("streetaddress", PrimId::AuthorMeta),
    ("city", PrimId::AuthorMeta),
    ("state", PrimId::AuthorMeta),
    ("country", PrimId::AuthorMeta),
    ("postcode", PrimId::AuthorMeta),
    ("orcid", PrimId::AuthorMeta),
    ("ead", PrimId::AuthorMeta),
    ("cortext", PrimId::AuthorMeta),
    ("corref", PrimId::AuthorMeta),
    ("fntext", PrimId::AuthorMeta),
    ("fnref", PrimId::AuthorMeta),
    ("titlerunning", PrimId::AuthorMeta),
    ("authorrunning", PrimId::AuthorMeta),
    ("tocauthor", PrimId::AuthorMeta),
    ("toctitle", PrimId::AuthorMeta),
    ("subtitle", PrimId::AuthorMeta),
    // Tables, subfloats, graphics, paired delimiters, drop-caps
    ("multirow", PrimId::MultiRow),
    ("multicolumn", PrimId::MultiRow),
    ("makecell", PrimId::MultiRow),
    ("subfloat", PrimId::SubFloat),
    ("subfigure", PrimId::SubFloat),
    ("captionof", PrimId::SubFloat),
    ("epsfig", PrimId::EpsFig),
    ("psfig", PrimId::EpsFig),
    ("DeclarePairedDelimiter", PrimId::DeclarePairedDelimiter),
    ("DeclarePairedDelimiterX", PrimId::DeclarePairedDelimiter),
    ("IEEEPARstart", PrimId::IeeeParStart),
    ("PARstart", PrimId::IeeeParStart),
    ("citenum", PrimId::Cite),
    ("citeonline", PrimId::Cite),
    ("Citep", PrimId::Cite),
    ("Citet", PrimId::CiteT),
    // Math alphabets & bold-math commands registered in Eqtb so `\let\bb\mathbb` and hmode work
    ("mathbb", PrimId::PhysicsMathMacro),
    ("mathcal", PrimId::PhysicsMathMacro),
    ("mathbf", PrimId::PhysicsMathMacro),
    ("mathrm", PrimId::PhysicsMathMacro),
    ("mathit", PrimId::PhysicsMathMacro),
    ("mathsf", PrimId::PhysicsMathMacro),
    ("mathtt", PrimId::PhysicsMathMacro),
    ("mathfrak", PrimId::PhysicsMathMacro),
    ("mathscr", PrimId::PhysicsMathMacro),
    ("bm", PrimId::PhysicsMathMacro),
    ("boldsymbol", PrimId::PhysicsMathMacro),
    ("pmb", PrimId::PhysicsMathMacro),
    ("mathbbm", PrimId::PhysicsMathMacro),
    ("mathds", PrimId::PhysicsMathMacro),
    ("bbold", PrimId::PhysicsMathMacro),
    ("hdots", PrimId::TextSymbol),
    // Wave 2: TeX/LaTeX kernel conditionals & hooks
    ("newif", PrimId::NewIf),
    ("@ifundefined", PrimId::AtIfUndefined),
    ("AtBeginDocument", PrimId::AtBeginDocument),
    ("AtEndDocument", PrimId::AtBeginDocument),
    ("AtEndOfClass", PrimId::AtBeginDocument),
    ("AtEndOfPackage", PrimId::AtBeginDocument),
    ("newboolean", PrimId::IfthenCmd),
    ("provideboolean", PrimId::IfthenCmd),
    ("setboolean", PrimId::IfthenCmd),
    ("ifthenelse", PrimId::IfthenCmd),
    // Wave 2: NFSS font & line sizing
    ("fontsize", PrimId::NfssFontCmd),
    ("selectfont", PrimId::NfssFontCmd),
    ("linespread", PrimId::NfssFontCmd),
    ("ninept", PrimId::NfssFontCmd),
    ("boldmath", PrimId::NfssFontCmd),
    ("unboldmath", PrimId::NfssFontCmd),
    ("usefont", PrimId::NfssFontCmd),
    ("DeclareMathAlphabet", PrimId::NfssFontCmd),
    ("SetMathAlphabet", PrimId::NfssFontCmd),
    ("DeclareSymbolFont", PrimId::NfssFontCmd),
    ("SetSymbolFont", PrimId::NfssFontCmd),
    ("DeclareMathSymbol", PrimId::NfssFontCmd),
    ("DeclareMathDelimiter", PrimId::NfssFontCmd),
    ("DeclareMathAccent", PrimId::NfssFontCmd),
    ("DeclareMathVersion", PrimId::NfssFontCmd),
    ("DeclareFontShape", PrimId::NfssFontCmd),
    ("DeclareFontFamily", PrimId::NfssFontCmd),
    ("DeclareTextFontCommand", PrimId::NfssFontCmd),
    ("ProvideTextCommandDefault", PrimId::NfssFontCmd),
    // Wave 2: algorithm2e structured blocks, keywords, and definition commands
    ("For", PrimId::Algo2eBlock),
    ("ForPar", PrimId::Algo2eBlock),
    ("ForEach", PrimId::Algo2eBlock),
    ("ForAll", PrimId::Algo2eBlock),
    ("While", PrimId::Algo2eBlock),
    ("lFor", PrimId::Algo2eBlock),
    ("lForEach", PrimId::Algo2eBlock),
    ("lForAll", PrimId::Algo2eBlock),
    ("lWhile", PrimId::Algo2eBlock),
    ("If", PrimId::Algo2eBlock),
    ("uIf", PrimId::Algo2eBlock),
    ("lIf", PrimId::Algo2eBlock),
    ("eIf", PrimId::Algo2eBlock),
    ("leIf", PrimId::Algo2eBlock),
    ("ElseIf", PrimId::Algo2eBlock),
    ("uElseIf", PrimId::Algo2eBlock),
    ("lElseIf", PrimId::Algo2eBlock),
    ("Else", PrimId::Algo2eBlock),
    ("uElse", PrimId::Algo2eBlock),
    ("lElse", PrimId::Algo2eBlock),
    ("Repeat", PrimId::Algo2eBlock),
    ("Switch", PrimId::Algo2eBlock),
    ("Case", PrimId::Algo2eBlock),
    ("uCase", PrimId::Algo2eBlock),
    ("lCase", PrimId::Algo2eBlock),
    ("Other", PrimId::Algo2eBlock),
    ("lOther", PrimId::Algo2eBlock),
    ("Begin", PrimId::Algo2eBlock),
    ("KwIn", PrimId::Algo2eKw),
    ("KwOut", PrimId::Algo2eKw),
    ("KwData", PrimId::Algo2eKw),
    ("KwResult", PrimId::Algo2eKw),
    ("KwHData", PrimId::Algo2eKw),
    ("Input", PrimId::Algo2eKw),
    ("Output", PrimId::Algo2eKw),
    ("KwTo", PrimId::Algo2eKw),
    ("KwRet", PrimId::Algo2eKw),
    ("Return", PrimId::Algo2eKw),
    ("BlankLine", PrimId::Algo2eKw),
    ("Indp", PrimId::Algo2eKw),
    ("Indm", PrimId::Algo2eKw),
    ("tcp", PrimId::Algo2eKw),
    ("tcc", PrimId::Algo2eKw),
    ("TitleOfAlgo", PrimId::Algo2eKw),
    ("SetAlgoLined", PrimId::Algo2eKw),
    ("SetAlgoNoLine", PrimId::Algo2eKw),
    ("SetAlgoVlined", PrimId::Algo2eKw),
    ("DontPrintSemicolon", PrimId::Algo2eKw),
    ("PrintSemicolon", PrimId::Algo2eKw),
    ("LinesNumbered", PrimId::Algo2eKw),
    ("LinesNotNumbered", PrimId::Algo2eKw),
    ("RestyleAlgo", PrimId::Algo2eKw),
    ("AlgoDisplayBlockMarkers", PrimId::Algo2eKw),
    ("AlgoDontDisplayBlockMarkers", PrimId::Algo2eKw),
    ("SetKwInOut", PrimId::Algo2eDef),
    ("SetKwInput", PrimId::Algo2eDef),
    ("SetKwHangingKw", PrimId::Algo2eDef),
    ("SetKwData", PrimId::Algo2eDef),
    ("SetKwFunction", PrimId::Algo2eDef),
    ("SetKw", PrimId::Algo2eDef),
    ("SetKwBlock", PrimId::Algo2eDef),
    ("SetKwFor", PrimId::Algo2eDef),
    ("SetKwIF", PrimId::Algo2eDef),
    ("SetKwRepeat", PrimId::Algo2eDef),
    ("SetKwSwitch", PrimId::Algo2eDef),
    ("algnewcommand", PrimId::AlgNewCommand),
    ("algrenewcommand", PrimId::AlgNewCommand),
    ("algrenewcomment", PrimId::AlgNewCommand),
    ("BState", PrimId::AlgNewCommand),
    ("Statex", PrimId::AlgNewCommand),
    ("floatname", PrimId::AlgNewCommand),
    // Wave 2: pdfpages, conference & journal styles, citations, acronyms, tables, picture, QED
    ("includepdf", PrimId::IncludePdf),
    ("cvprfinalcopy", PrimId::ConferenceMeta),
    ("iccvfinalcopy", PrimId::ConferenceMeta),
    ("wacvfinalcopy", PrimId::ConferenceMeta),
    ("aclfinalcopy", PrimId::ConferenceMeta),
    ("naaclfinalcopy", PrimId::ConferenceMeta),
    ("emnlpfinalcopy", PrimId::ConferenceMeta),
    ("eaclfinalcopy", PrimId::ConferenceMeta),
    ("colingfinalcopy", PrimId::ConferenceMeta),
    ("cvprPaperID", PrimId::ConferenceMeta),
    ("iccvPaperID", PrimId::ConferenceMeta),
    ("wacvPaperID", PrimId::ConferenceMeta),
    ("defPaperID", PrimId::ConferenceMeta),
    ("icmltitle", PrimId::ConferenceMeta),
    ("icmltitlerunning", PrimId::ConferenceMeta),
    ("icmlauthor", PrimId::ConferenceMeta),
    ("icmladdress", PrimId::ConferenceMeta),
    ("icmlaffiliation", PrimId::ConferenceMeta),
    ("icmlcorrespondingauthor", PrimId::ConferenceMeta),
    ("icmlkeywords", PrimId::ConferenceMeta),
    ("icmlEqualContribution", PrimId::ConferenceMeta),
    ("printAffiliationsAndNotice", PrimId::ConferenceMeta),
    ("aistatsauthor", PrimId::ConferenceMeta),
    ("aistatsaddress", PrimId::ConferenceMeta),
    ("aistatstitle", PrimId::ConferenceMeta),
    ("setcopyright", PrimId::JournalMeta),
    ("copyrightyear", PrimId::JournalMeta),
    ("acmYear", PrimId::JournalMeta),
    ("acmPrice", PrimId::JournalMeta),
    ("acmConference", PrimId::JournalMeta),
    ("acmBooktitle", PrimId::JournalMeta),
    ("acmDOI", PrimId::JournalMeta),
    ("acmISBN", PrimId::JournalMeta),
    ("settopmatter", PrimId::JournalMeta),
    ("ccsdesc", PrimId::JournalMeta),
    ("numberofauthors", PrimId::JournalMeta),
    ("alignauthor", PrimId::JournalMeta),
    ("affaddr", PrimId::JournalMeta),
    ("shortauthors", PrimId::JournalMeta),
    ("shorttitle", PrimId::JournalMeta),
    ("pubyear", PrimId::JournalMeta),
    ("pagerange", PrimId::JournalMeta),
    ("firstpageno", PrimId::JournalMeta),
    ("ShortHeadings", PrimId::JournalMeta),
    ("addr", PrimId::JournalMeta),
    ("orcidID", PrimId::JournalMeta),
    ("emailAdd", PrimId::JournalMeta),
    ("mailsa", PrimId::JournalMeta),
    ("mailsb", PrimId::JournalMeta),
    ("mailsc", PrimId::JournalMeta),
    ("correspondingauthor", PrimId::JournalMeta),
    ("IEEEcompsocitemizethanks", PrimId::JournalMeta),
    ("IEEEcompsocthanksitem", PrimId::JournalMeta),
    ("surname", PrimId::JournalMeta),
    ("fnm", PrimId::JournalMeta),
    ("onlinecite", PrimId::Cite),
    ("citealp", PrimId::Cite),
    ("citealt", PrimId::CiteT),
    ("Citealp", PrimId::Cite),
    ("Citealt", PrimId::CiteT),
    ("citeyearpar", PrimId::Cite),
    ("subref", PrimId::Ref),
    ("appendices", PrimId::Appendix),
    ("addvspace", PrimId::Vspace),
    ("enspace", PrimId::ThinSpace),
    ("bstctlcite", PrimId::BibMeta),
    ("bibpunct", PrimId::BibMeta),
    ("addbibresource", PrimId::BibMeta),
    ("urldef", PrimId::BibMeta),
    ("makeindex", PrimId::BibMeta),
    ("index", PrimId::BibMeta),
    ("printindex", PrimId::BibMeta),
    ("fancypagestyle", PrimId::BibMeta),
    ("modulolinenumbers", PrimId::BibMeta),
    ("linenumbers", PrimId::BibMeta),
    ("nolinenumbers", PrimId::BibMeta),
    ("epstopdfsetup", PrimId::BibMeta),
    ("tikzstyle", PrimId::BibMeta),
    ("usepgfplotslibrary", PrimId::UseTikzLibrary),
    ("pgfplotsset", PrimId::UseTikzLibrary),
    ("acrodef", PrimId::AcronymCmd),
    ("newacronym", PrimId::AcronymCmd),
    ("acro", PrimId::AcronymCmd),
    ("ac", PrimId::AcronymCmd),
    ("acp", PrimId::AcronymCmd),
    ("acf", PrimId::AcronymCmd),
    ("acs", PrimId::AcronymCmd),
    ("acl", PrimId::AcronymCmd),
    ("Ac", PrimId::AcronymCmd),
    ("Acp", PrimId::AcronymCmd),
    ("acrshort", PrimId::AcronymCmd),
    ("acrlong", PrimId::AcronymCmd),
    ("acrfull", PrimId::AcronymCmd),
    ("gls", PrimId::AcronymCmd),
    ("glspl", PrimId::AcronymCmd),
    ("Gls", PrimId::AcronymCmd),
    ("Glspl", PrimId::AcronymCmd),
    ("newrefformat", PrimId::BibMeta),
    ("cellcolor", PrimId::TableColorCmd),
    ("rowcolor", PrimId::TableColorCmd),
    ("columncolor", PrimId::TableColorCmd),
    ("arrayrulecolor", PrimId::TableColorCmd),
    ("doublerulesepcolor", PrimId::TableColorCmd),
    ("arraybackslash", PrimId::TableColorCmd),
    ("extracolsep", PrimId::TableColorCmd),
    ("hhline", PrimId::TableColorCmd),
    ("cdashline", PrimId::TableColorCmd),
    ("hdotsfor", PrimId::TableColorCmd),
    ("put", PrimId::PictureCmd),
    ("multiput", PrimId::PictureCmd),
    ("linethickness", PrimId::PictureCmd),
    ("thinlines", PrimId::PictureCmd),
    ("thicklines", PrimId::PictureCmd),
    ("oval", PrimId::PictureCmd),
    ("circle", PrimId::PictureCmd),
    ("line", PrimId::PictureCmd),
    ("vector", PrimId::PictureCmd),
    ("qbezier", PrimId::PictureCmd),
    ("center", PrimId::CenterDecl),
    ("endcenter", PrimId::CenterDecl),
    ("flushleft", PrimId::CenterDecl),
    ("endflushleft", PrimId::CenterDecl),
    ("flushright", PrimId::CenterDecl),
    ("endflushright", PrimId::CenterDecl),
    ("proof", PrimId::CenterDecl),
    ("endproof", PrimId::CenterDecl),
    ("acknowledgments", PrimId::CenterDecl),
    ("acknowledgements", PrimId::CenterDecl),
    ("qed", PrimId::QedCmd),
    ("qedhere", PrimId::QedCmd),
    ("smartqed", PrimId::QedCmd),
    ("ding", PrimId::QedCmd),
    ("nicefrac", PrimId::QedCmd),
    ("sfrac", PrimId::QedCmd),
    ("import", PrimId::QedCmd),
    ("subimport", PrimId::QedCmd),
    ("FloatBarrier", PrimId::QedCmd),
    ("@fb@secFB", PrimId::QedCmd),
    ("shortstack", PrimId::QedCmd),
    ("titleformat", PrimId::BibMeta),
    ("titlespacing", PrimId::BibMeta),
    ("setcitestyle", PrimId::BibMeta),
    ("printbibliography", PrimId::BibMeta),
    ("IncMargin", PrimId::Algo2eKw),
    ("DecMargin", PrimId::Algo2eKw),
    ("IEEEtitleabstractindextext", PrimId::JournalMeta),
    ("fnms", PrimId::JournalMeta),
    ("snm", PrimId::JournalMeta),
    ("editor", PrimId::JournalMeta),
    ("conferenceinfo", PrimId::JournalMeta),
    ("accepted", PrimId::JournalMeta),
    ("revised", PrimId::JournalMeta),
    ("onecolumngrid", PrimId::OneColumn),
    ("twocolumngrid", PrimId::TwoColumn),
    // Wave 3: Plain TeX / LaTeX register allocators
    ("newcount", PrimId::AllocReg),
    ("newdimen", PrimId::AllocReg),
    ("newskip", PrimId::AllocReg),
    ("newmuskip", PrimId::AllocReg),
    ("newbox", PrimId::AllocReg),
    ("newtoks", PrimId::AllocReg),
    ("newfam", PrimId::AllocReg),
    ("newread", PrimId::AllocReg),
    ("newwrite", PrimId::AllocReg),
    ("newinsert", PrimId::AllocReg),
    ("newhelp", PrimId::AllocReg),
    // Wave 3: Plain TeX breaks, glue, and box measurement
    ("break", PrimId::PlainGlueBreak),
    ("nobreak", PrimId::PlainGlueBreak),
    ("allowbreak", PrimId::PlainGlueBreak),
    ("goodbreak", PrimId::PlainGlueBreak),
    ("filbreak", PrimId::PlainGlueBreak),
    ("smallbreak", PrimId::PlainGlueBreak),
    ("medbreak", PrimId::PlainGlueBreak),
    ("bigbreak", PrimId::PlainGlueBreak),
    ("eject", PrimId::PlainGlueBreak),
    ("supereject", PrimId::PlainGlueBreak),
    ("bye", PrimId::PlainGlueBreak),
    ("offinterlineskip", PrimId::PlainGlueBreak),
    ("nointerlineskip", PrimId::PlainGlueBreak),
    ("normalbaselines", PrimId::PlainGlueBreak),
    ("enskip", PrimId::PlainGlueBreak),
    ("thinspace", PrimId::PlainGlueBreak),
    ("negthinspace", PrimId::PlainGlueBreak),
    ("medspace", PrimId::PlainGlueBreak),
    ("thickspace", PrimId::PlainGlueBreak),
    ("negmedspace", PrimId::PlainGlueBreak),
    ("negthickspace", PrimId::PlainGlueBreak),
    ("mspace", PrimId::PlainGlueBreak),
    ("hglue", PrimId::PlainGlueBreak),
    ("vglue", PrimId::PlainGlueBreak),
    ("topglue", PrimId::PlainGlueBreak),
    ("openup", PrimId::PlainGlueBreak),
    ("settowidth", PrimId::PlainGlueBreak),
    ("settoheight", PrimId::PlainGlueBreak),
    ("settodepth", PrimId::PlainGlueBreak),
    // Wave 3: Expandable etoolbox / xparse / kernel conditionals & utilities
    ("ifdef", PrimId::EtoolboxExpand),
    ("ifundef", PrimId::EtoolboxExpand),
    ("ifcsdef", PrimId::EtoolboxExpand),
    ("ifcsundef", PrimId::EtoolboxExpand),
    ("ifdefempty", PrimId::EtoolboxExpand),
    ("ifcsempty", PrimId::EtoolboxExpand),
    ("ifstrequal", PrimId::EtoolboxExpand),
    ("ifstrempty", PrimId::EtoolboxExpand),
    ("ifblank", PrimId::EtoolboxExpand),
    ("notblank", PrimId::EtoolboxExpand),
    ("iftoggle", PrimId::EtoolboxExpand),
    ("nottoggle", PrimId::EtoolboxExpand),
    ("ifbool", PrimId::EtoolboxExpand),
    ("notbool", PrimId::EtoolboxExpand),
    ("ifnumcomp", PrimId::EtoolboxExpand),
    ("ifdimcomp", PrimId::EtoolboxExpand),
    ("ifboolexpr", PrimId::EtoolboxExpand),
    ("csuse", PrimId::EtoolboxExpand),
    ("@nameuse", PrimId::EtoolboxExpand),
    ("expandonce", PrimId::EtoolboxExpand),
    ("@slowromancap", PrimId::EtoolboxExpand),
    ("Romannum", PrimId::EtoolboxExpand),
    ("romannum", PrimId::EtoolboxExpand),
    ("magstep", PrimId::EtoolboxExpand),
    ("magstephalf", PrimId::EtoolboxExpand),
    ("IfNoValueTF", PrimId::EtoolboxExpand),
    ("IfValueTF", PrimId::EtoolboxExpand),
    ("IfBooleanTF", PrimId::EtoolboxExpand),
    ("IfNoValueT", PrimId::EtoolboxExpand),
    ("IfNoValueF", PrimId::EtoolboxExpand),
    ("IfValueT", PrimId::EtoolboxExpand),
    ("IfValueF", PrimId::EtoolboxExpand),
    ("IfBooleanT", PrimId::EtoolboxExpand),
    ("IfBooleanF", PrimId::EtoolboxExpand),
    // Wave 3: etoolbox / xparse / kernel statements, patching, hooks, and loops
    ("newtoggle", PrimId::EtoolboxStmt),
    ("providetoggle", PrimId::EtoolboxStmt),
    ("toggletrue", PrimId::EtoolboxStmt),
    ("togglefalse", PrimId::EtoolboxStmt),
    ("settoggle", PrimId::EtoolboxStmt),
    ("csdef", PrimId::EtoolboxStmt),
    ("csgdef", PrimId::EtoolboxStmt),
    ("csedef", PrimId::EtoolboxStmt),
    ("csxdef", PrimId::EtoolboxStmt),
    ("@namedef", PrimId::EtoolboxStmt),
    ("cslet", PrimId::EtoolboxStmt),
    ("csletcs", PrimId::EtoolboxStmt),
    ("g@addto@macro", PrimId::EtoolboxStmt),
    ("appto", PrimId::EtoolboxStmt),
    ("gappto", PrimId::EtoolboxStmt),
    ("preto", PrimId::EtoolboxStmt),
    ("gpreto", PrimId::EtoolboxStmt),
    ("eappto", PrimId::EtoolboxStmt),
    ("xappto", PrimId::EtoolboxStmt),
    ("patchcmd", PrimId::EtoolboxStmt),
    ("pretocmd", PrimId::EtoolboxStmt),
    ("apptocmd", PrimId::EtoolboxStmt),
    ("AtBeginEnvironment", PrimId::EtoolboxStmt),
    ("AtEndEnvironment", PrimId::EtoolboxStmt),
    ("BeforeBeginEnvironment", PrimId::EtoolboxStmt),
    ("AfterEndEnvironment", PrimId::EtoolboxStmt),
    ("AfterEndPreamble", PrimId::EtoolboxStmt),
    ("@ifnextchar", PrimId::EtoolboxStmt),
    ("@ifstar", PrimId::EtoolboxStmt),
    ("@for", PrimId::EtoolboxStmt),
    ("IfFileExists", PrimId::EtoolboxStmt),
    ("InputIfFileExists", PrimId::EtoolboxStmt),
    ("DeclareUnicodeCharacter", PrimId::EtoolboxStmt),
    ("@addtoreset", PrimId::EtoolboxStmt),
    ("newcommandtwoopt", PrimId::EtoolboxStmt),
    ("NewDocumentCommand", PrimId::EtoolboxStmt),
    ("RenewDocumentCommand", PrimId::EtoolboxStmt),
    ("ProvideDocumentCommand", PrimId::EtoolboxStmt),
    ("DeclareDocumentCommand", PrimId::EtoolboxStmt),
    ("NewDocumentEnvironment", PrimId::EtoolboxStmt),
    ("RenewDocumentEnvironment", PrimId::EtoolboxStmt),
    ("ProvideDocumentEnvironment", PrimId::EtoolboxStmt),
    ("DeclareDocumentEnvironment", PrimId::EtoolboxStmt),
    // Wave 3: Standalone TikZ / PGF / Xy-pic commands
    ("draw", PrimId::TikzStandaloneCmd),
    ("filldraw", PrimId::TikzStandaloneCmd),
    ("node", PrimId::TikzStandaloneCmd),
    ("coordinate", PrimId::TikzStandaloneCmd),
    ("clip", PrimId::TikzStandaloneCmd),
    ("shade", PrimId::TikzStandaloneCmd),
    ("shadedraw", PrimId::TikzStandaloneCmd),
    ("pgfdeclarelayer", PrimId::TikzStandaloneCmd),
    ("pgfsetlayers", PrimId::TikzStandaloneCmd),
    ("pgfplotscreateplotcyclelist", PrimId::TikzStandaloneCmd),
    ("pgfdeclareimage", PrimId::TikzStandaloneCmd),
    ("pgfplotstableread", PrimId::TikzStandaloneCmd),
    ("pgfmathparse", PrimId::TikzStandaloneCmd),
    ("pgfmathsetmacro", PrimId::TikzStandaloneCmd),
    ("pgfmathtruncatemacro", PrimId::TikzStandaloneCmd),
    ("xyoption", PrimId::TikzStandaloneCmd),
    ("CompileMatrices", PrimId::TikzStandaloneCmd),
    ("SelectTips", PrimId::TikzStandaloneCmd),
    ("UseAllTwocells", PrimId::TikzStandaloneCmd),
    ("LaTeXdiagrams", PrimId::TikzStandaloneCmd),
    // Wave 3: Conference, journal, and author frontmatter macros (part 1)
    ("nipsfinalcopy", PrimId::Wave3MetaCmd),
    ("iclrfinalcopy", PrimId::Wave3MetaCmd),
    ("ijcaifinalcopy", PrimId::Wave3MetaCmd),
    ("aaai", PrimId::Wave3MetaCmd),
    ("nocopyright", PrimId::Wave3MetaCmd),
    ("CopyrightYear", PrimId::Wave3MetaCmd),
    ("Copyright", PrimId::Wave3MetaCmd),
    ("copyrightnotice", PrimId::Wave3MetaCmd),
    ("permission", PrimId::Wave3MetaCmd),
    ("copyrightetc", PrimId::Wave3MetaCmd),
    ("crdata", PrimId::Wave3MetaCmd),
    ("isbn", PrimId::Wave3MetaCmd),
    ("acmSubmissionID", PrimId::Wave3MetaCmd),
    ("acmBadgeR", PrimId::Wave3MetaCmd),
    ("acmBadgeL", PrimId::Wave3MetaCmd),
    ("printccsdesc", PrimId::Wave3MetaCmd),
    ("twoauthors", PrimId::Wave3MetaCmd),
    ("threeauthors", PrimId::Wave3MetaCmd),
    ("fourauthors", PrimId::Wave3MetaCmd),
    ("twoaffiliations", PrimId::Wave3MetaCmd),
    ("secondlinename", PrimId::Wave3MetaCmd),
    ("authorinfo", PrimId::Wave3MetaCmd),
    ("affiliations", PrimId::Wave3MetaCmd),
    ("emails", PrimId::Wave3MetaCmd),
    ("noaffiliation", PrimId::Wave3MetaCmd),
    ("alsoaffiliation", PrimId::Wave3MetaCmd),
    ("Name", PrimId::Wave3MetaCmd),
    ("Email", PrimId::Wave3MetaCmd),
    ("Author", PrimId::Wave3MetaCmd),
    ("AuthorNames", PrimId::Wave3MetaCmd),
    ("Address", PrimId::Wave3MetaCmd),
    ("corres", PrimId::Wave3MetaCmd),
    ("firstnote", PrimId::Wave3MetaCmd),
    ("secondnote", PrimId::Wave3MetaCmd),
    ("sthanks", PrimId::Wave3MetaCmd),
    ("thanksto", PrimId::Wave3MetaCmd),
    ("saythanks", PrimId::Wave3MetaCmd),
    ("authornote", PrimId::Wave3MetaCmd),
    ("titlenote", PrimId::Wave3MetaCmd),
    ("subtitlenote", PrimId::Wave3MetaCmd),
    ("tnoteref", PrimId::Wave3MetaCmd),
    ("tnotetext", PrimId::Wave3MetaCmd),
    ("thanksref", PrimId::Wave3MetaCmd),
    ("thankstext", PrimId::Wave3MetaCmd),
    ("endnotetext", PrimId::Wave3MetaCmd),
    ("endnote", PrimId::Wave3MetaCmd),
    ("theendnotes", PrimId::Wave3MetaCmd),
    ("footref", PrimId::Wave3MetaCmd),
    ("icmlsetsymbol", PrimId::Wave3MetaCmd),
    ("jmlrheading", PrimId::Wave3MetaCmd),
    ("jmlrworkshop", PrimId::Wave3MetaCmd),
    ("jmlrvolume", PrimId::Wave3MetaCmd),
    ("jmlryear", PrimId::Wave3MetaCmd),
    ("firstpage", PrimId::Wave3MetaCmd),
    ("lastpage", PrimId::Wave3MetaCmd),
    // Wave 3: Conference, journal, and IEEE/AMS/Springer metadata (part 2)
    ("IEEEpubid", PrimId::Wave3MetaCmd2),
    ("IEEEpubidadjcol", PrimId::Wave3MetaCmd2),
    ("IEEEcompsoctitleabstractindextext", PrimId::Wave3MetaCmd2),
    ("IEEEdisplaynotcompsoctitleabstractindextext", PrimId::Wave3MetaCmd2),
    ("IEEEraisesectionheading", PrimId::Wave3MetaCmd2),
    ("IEEEtriggeratref", PrimId::Wave3MetaCmd2),
    ("IEEEtriggercmd", PrimId::Wave3MetaCmd2),
    ("IEEEQED", PrimId::Wave3MetaCmd2),
    ("IEEEQEDclosed", PrimId::Wave3MetaCmd2),
    ("IEEEQEDopen", PrimId::Wave3MetaCmd2),
    ("IEEEyessubnumber", PrimId::Wave3MetaCmd2),
    ("IEEEnosubnumber", PrimId::Wave3MetaCmd2),
    ("journalname", PrimId::Wave3MetaCmd2),
    ("submitjournal", PrimId::Wave3MetaCmd2),
    ("received", PrimId::Wave3MetaCmd2),
    ("submitted", PrimId::Wave3MetaCmd2),
    ("datereceived", PrimId::Wave3MetaCmd2),
    ("dateaccepted", PrimId::Wave3MetaCmd2),
    ("jdate", PrimId::Wave3MetaCmd2),
    ("pubvolume", PrimId::Wave3MetaCmd2),
    ("articletype", PrimId::Wave3MetaCmd2),
    ("articlenumber", PrimId::Wave3MetaCmd2),
    ("runtitle", PrimId::Wave3MetaCmd2),
    ("runauthor", PrimId::Wave3MetaCmd2),
    ("runningtitle", PrimId::Wave3MetaCmd2),
    ("runningauthor", PrimId::Wave3MetaCmd2),
    ("runninghead", PrimId::Wave3MetaCmd2),
    ("shortauthor", PrimId::Wave3MetaCmd2),
    ("shortauthorlist", PrimId::Wave3MetaCmd2),
    ("authormark", PrimId::Wave3MetaCmd2),
    ("titlemark", PrimId::Wave3MetaCmd2),
    ("headers", PrimId::Wave3MetaCmd2),
    ("dedicatory", PrimId::Wave3MetaCmd2),
    ("urladdr", PrimId::Wave3MetaCmd2),
    ("subclass", PrimId::Wave3MetaCmd2),
    ("MSC", PrimId::Wave3MetaCmd2),
    ("PACS", PrimId::Wave3MetaCmd2),
    ("Keywords", PrimId::Wave3MetaCmd2),
    ("kwd", PrimId::Wave3MetaCmd2),
    ("category", PrimId::Wave3MetaCmd2),
    ("terms", PrimId::Wave3MetaCmd2),
    ("widetext", PrimId::Wave3MetaCmd2),
    ("endwidetext", PrimId::Wave3MetaCmd2),
    ("ack", PrimId::CenterDecl),
    ("acks", PrimId::CenterDecl),
    ("acknowledgment", PrimId::CenterDecl),
    ("acknowledgement", PrimId::CenterDecl),
    // Wave 3: Theorem styles, theorem declarations, and siunitx declarations
    ("newtheoremstyle", PrimId::Wave3TheoremCmd),
    ("declaretheorem", PrimId::Wave3TheoremCmd),
    ("declaretheoremstyle", PrimId::Wave3TheoremCmd),
    ("newmdtheoremenv", PrimId::Wave3TheoremCmd),
    ("newframedtheorem", PrimId::Wave3TheoremCmd),
    ("theoremclass", PrimId::Wave3TheoremCmd),
    ("newdefinition", PrimId::Wave3TheoremCmd),
    ("newproof", PrimId::Wave3TheoremCmd),
    ("spnewtheorem", PrimId::Wave3TheoremCmd),
    ("theorembodyfont", PrimId::Wave3TheoremCmd),
    ("theoremheaderfont", PrimId::Wave3TheoremCmd),
    ("theoremsymbol", PrimId::Wave3TheoremCmd),
    ("theoremseparator", PrimId::Wave3TheoremCmd),
    ("theoremprework", PrimId::Wave3TheoremCmd),
    ("theorempostwork", PrimId::Wave3TheoremCmd),
    ("DeclareSIUnit", PrimId::Wave3TheoremCmd),
    ("numrange", PrimId::Wave3TheoremCmd),
    // Wave 3: Tables, captions, subcaptions, and float setup
    ("hdashline", PrimId::Wave3TableCaptionCmd),
    ("Xhline", PrimId::Wave3TableCaptionCmd),
    ("@xhline", PrimId::Wave3TableCaptionCmd),
    ("svhline", PrimId::Wave3TableCaptionCmd),
    ("botrule", PrimId::Wave3TableCaptionCmd),
    ("colrule", PrimId::Wave3TableCaptionCmd),
    ("heavyrule", PrimId::Wave3TableCaptionCmd),
    ("topline", PrimId::Wave3TableCaptionCmd),
    ("midline", PrimId::Wave3TableCaptionCmd),
    ("bottomline", PrimId::Wave3TableCaptionCmd),
    ("firsthline", PrimId::Wave3TableCaptionCmd),
    ("lasthline", PrimId::Wave3TableCaptionCmd),
    ("hlineB", PrimId::Wave3TableCaptionCmd),
    ("clineB", PrimId::Wave3TableCaptionCmd),
    ("vline", PrimId::Wave3TableCaptionCmd),
    ("tabincell", PrimId::Wave3TableCaptionCmd),
    ("thead", PrimId::Wave3TableCaptionCmd),
    ("pbox", PrimId::Wave3TableCaptionCmd),
    ("backslashbox", PrimId::Wave3TableCaptionCmd),
    ("diagbox", PrimId::Wave3TableCaptionCmd),
    ("slashbox", PrimId::Wave3TableCaptionCmd),
    ("rowcolors", PrimId::Wave3TableCaptionCmd),
    ("hiderowcolors", PrimId::Wave3TableCaptionCmd),
    ("showrowcolors", PrimId::Wave3TableCaptionCmd),
    ("tablefootnote", PrimId::Wave3TableCaptionCmd),
    ("tnote", PrimId::Wave3TableCaptionCmd),
    ("tablenotemark", PrimId::Wave3TableCaptionCmd),
    ("tablenotetext", PrimId::Wave3TableCaptionCmd),
    ("tablefoot", PrimId::Wave3TableCaptionCmd),
    ("tablebib", PrimId::Wave3TableCaptionCmd),
    ("tablehead", PrimId::Wave3TableCaptionCmd),
    ("tablecaption", PrimId::Wave3TableCaptionCmd),
    ("tabletypesize", PrimId::Wave3TableCaptionCmd),
    ("tablecolumns", PrimId::Wave3TableCaptionCmd),
    ("tablewidth", PrimId::Wave3TableCaptionCmd),
    ("tablenum", PrimId::Wave3TableCaptionCmd),
    ("tablecomments", PrimId::Wave3TableCaptionCmd),
    ("tablerefs", PrimId::Wave3TableCaptionCmd),
    ("colhead", PrimId::Wave3TableCaptionCmd),
    ("twocolhead", PrimId::Wave3TableCaptionCmd),
    ("nodata", PrimId::Wave3TableCaptionCmd),
    ("subcaption", PrimId::Wave3TableCaptionCmd),
    ("subcaptionbox", PrimId::Wave3TableCaptionCmd),
    ("DeclareCaptionLabelSeparator", PrimId::Wave3TableCaptionCmd),
    ("DeclareCaptionLabelFormat", PrimId::Wave3TableCaptionCmd),
    ("DeclareCaptionFormat", PrimId::Wave3TableCaptionCmd),
    ("DeclareCaptionStyle", PrimId::Wave3TableCaptionCmd),
    ("DeclareCaptionSubType", PrimId::Wave3TableCaptionCmd),
    ("floatsetup", PrimId::Wave3TableCaptionCmd),
    ("newfloatcommand", PrimId::Wave3TableCaptionCmd),
    ("ffigbox", PrimId::Wave3TableCaptionCmd),
    ("ttabbox", PrimId::Wave3TableCaptionCmd),
    ("floatpagestyle", PrimId::Wave3TableCaptionCmd),
    ("afterpage", PrimId::Wave3TableCaptionCmd),
    ("makesavenoteenv", PrimId::Wave3TableCaptionCmd),
    // Wave 3: NFSS fonts, text symbols, soul/psfrag, and sectioning
    ("eightpt", PrimId::Wave3FontTextCmd),
    ("tenpt", PrimId::Wave3FontTextCmd),
    ("fontencoding", PrimId::Wave3FontTextCmd),
    ("fontfamily", PrimId::Wave3FontTextCmd),
    ("fontseries", PrimId::Wave3FontTextCmd),
    ("fontshape", PrimId::Wave3FontTextCmd),
    ("@setfontsize", PrimId::Wave3FontTextCmd),
    ("DeclareSymbolFontAlphabet", PrimId::Wave3FontTextCmd),
    ("DeclareFontSubstitution", PrimId::Wave3FontTextCmd),
    ("DeclareTextSymbol", PrimId::Wave3FontTextCmd),
    ("DeclareTextCommand", PrimId::Wave3FontTextCmd),
    ("textcircled", PrimId::Wave3FontTextCmd),
    ("textquotedbl", PrimId::Wave3FontTextCmd),
    ("textquotesingle", PrimId::Wave3FontTextCmd),
    ("texttildelow", PrimId::Wave3FontTextCmd),
    ("texttimes", PrimId::Wave3FontTextCmd),
    ("textpm", PrimId::Wave3FontTextCmd),
    ("textdiv", PrimId::Wave3FontTextCmd),
    ("texteuro", PrimId::Wave3FontTextCmd),
    ("euro", PrimId::Wave3FontTextCmd),
    ("textcent", PrimId::Wave3FontTextCmd),
    ("textyen", PrimId::Wave3FontTextCmd),
    ("textbrokenbar", PrimId::Wave3FontTextCmd),
    ("textnumero", PrimId::Wave3FontTextCmd),
    ("textordfeminine", PrimId::Wave3FontTextCmd),
    ("textordmasculine", PrimId::Wave3FontTextCmd),
    ("nth", PrimId::Wave3FontTextCmd),
    ("faGithub", PrimId::Wave3FontTextCmd),
    ("faGlobe", PrimId::Wave3FontTextCmd),
    ("faEnvelope", PrimId::Wave3FontTextCmd),
    ("sethlcolor", PrimId::Wave3FontTextCmd),
    ("setul", PrimId::Wave3FontTextCmd),
    ("setulcolor", PrimId::Wave3FontTextCmd),
    ("soulregister", PrimId::Wave3FontTextCmd),
    ("useunder", PrimId::Wave3FontTextCmd),
    ("MakeOuterQuote", PrimId::Wave3FontTextCmd),
    ("bookmarksetup", PrimId::Wave3FontTextCmd),
    ("psfrag", PrimId::Wave3FontTextCmd),
    ("psset", PrimId::Wave3FontTextCmd),
    ("setkeys", PrimId::Wave3FontTextCmd),
    ("lstinputlisting", PrimId::Wave3FontTextCmd),
    ("subfile", PrimId::Wave3FontTextCmd),
    ("part", PrimId::Wave3FontTextCmd),
    ("chapter", PrimId::Wave3FontTextCmd),
    ("subparagraph", PrimId::Wave3FontTextCmd),
    ("sectionfont", PrimId::Wave3FontTextCmd),
    ("subsectionfont", PrimId::Wave3FontTextCmd),
    ("subsubsectionfont", PrimId::Wave3FontTextCmd),
    ("paragraphfont", PrimId::Wave3FontTextCmd),
    ("allsectionsfont", PrimId::Wave3FontTextCmd),
    ("phantomsection", PrimId::Wave3FontTextCmd),
    // Wave 3: enumitem, paralist, list, and ragged2e
    ("setitemize", PrimId::Wave3ListCmd),
    ("setenumerate", PrimId::Wave3ListCmd),
    ("setdescription", PrimId::Wave3ListCmd),
    ("SetEnumitemKey", PrimId::Wave3ListCmd),
    ("SetLabelAlign", PrimId::Wave3ListCmd),
    ("AddEnumerateCounter", PrimId::Wave3ListCmd),
    ("newlist", PrimId::Wave3ListCmd),
    ("renewlist", PrimId::Wave3ListCmd),
    ("setdefaultleftmargin", PrimId::Wave3ListCmd),
    ("setdefaultitem", PrimId::Wave3ListCmd),
    ("setdefaultenum", PrimId::Wave3ListCmd),
    ("list", PrimId::Wave3ListCmd),
    ("endlist", PrimId::Wave3ListCmd),
    ("justify", PrimId::Wave3ListCmd),
    ("Centering", PrimId::Centering),
    ("RaggedRight", PrimId::RaggedRight),
    ("RaggedLeft", PrimId::RaggedLeft),
    ("reversemarginpar", PrimId::Wave3ListCmd),
    ("normalmarginpar", PrimId::Wave3ListCmd),
    ("marginnote", PrimId::Wave3ListCmd),
    // Wave 3: algorithm2e, algorithmic, algorithmicx, and glossaries
    ("algsetup", PrimId::Wave3AlgoCmd),
    ("SetCommentSty", PrimId::Wave3AlgoCmd),
    ("SetAlFnt", PrimId::Wave3AlgoCmd),
    ("SetAlCapFnt", PrimId::Wave3AlgoCmd),
    ("SetAlCapNameFnt", PrimId::Wave3AlgoCmd),
    ("SetAlCapHSkip", PrimId::Wave3AlgoCmd),
    ("SetArgSty", PrimId::Wave3AlgoCmd),
    ("SetKwSty", PrimId::Wave3AlgoCmd),
    ("SetDataSty", PrimId::Wave3AlgoCmd),
    ("SetFuncSty", PrimId::Wave3AlgoCmd),
    ("SetNlSty", PrimId::Wave3AlgoCmd),
    ("SetAlgoSkip", PrimId::Wave3AlgoCmd),
    ("SetInd", PrimId::Wave3AlgoCmd),
    ("NoCaptionOfAlgo", PrimId::Wave3AlgoCmd),
    ("RestoreCaptionOfAlgo", PrimId::Wave3AlgoCmd),
    ("nl", PrimId::Wave3AlgoCmd),
    ("Fn", PrimId::Wave3AlgoCmd),
    ("algdef", PrimId::Wave3AlgoCmd),
    ("algblock", PrimId::Wave3AlgoCmd),
    ("algblockdefx", PrimId::Wave3AlgoCmd),
    ("algcblock", PrimId::Wave3AlgoCmd),
    ("algloop", PrimId::Wave3AlgoCmd),
    ("Comment", PrimId::Wave3AlgoCmd),
    ("State", PrimId::Wave3AlgoCmd),
    ("Require", PrimId::Wave3AlgoCmd),
    ("Ensure", PrimId::Wave3AlgoCmd),
    ("STATE", PrimId::Wave3AlgoCmd),
    ("FOR", PrimId::Wave3AlgoCmd),
    ("ENDFOR", PrimId::Wave3AlgoCmd),
    ("IF", PrimId::Wave3AlgoCmd),
    ("ELSIF", PrimId::Wave3AlgoCmd),
    ("ELSE", PrimId::Wave3AlgoCmd),
    ("ENDIF", PrimId::Wave3AlgoCmd),
    ("WHILE", PrimId::Wave3AlgoCmd),
    ("ENDWHILE", PrimId::Wave3AlgoCmd),
    ("REPEAT", PrimId::Wave3AlgoCmd),
    ("UNTIL", PrimId::Wave3AlgoCmd),
    ("RETURN", PrimId::Wave3AlgoCmd),
    ("COMMENT", PrimId::Wave3AlgoCmd),
    ("abovespace", PrimId::Wave3AlgoCmd),
    ("belowspace", PrimId::Wave3AlgoCmd),
    ("makeglossaries", PrimId::Wave3AlgoCmd),
    ("printglossary", PrimId::Wave3AlgoCmd),
    ("printglossaries", PrimId::Wave3AlgoCmd),
    ("newglossaryentry", PrimId::Wave3AlgoCmd),
    // Wave 3: LaTeX package/class preamble commands & pdfpages/imsart/fixme
    ("NeedsTeXFormat", PrimId::Wave3PkgMacroCmd),
    ("ProvidesPackage", PrimId::Wave3PkgMacroCmd),
    ("ProvidesClass", PrimId::Wave3PkgMacroCmd),
    ("ProvidesFile", PrimId::Wave3PkgMacroCmd),
    ("DeclareOption", PrimId::Wave3PkgMacroCmd),
    ("ExecuteOptions", PrimId::Wave3PkgMacroCmd),
    ("ProcessOptions", PrimId::Wave3PkgMacroCmd),
    ("@latex@error", PrimId::Wave3PkgMacroCmd),
    ("@latex@warning", PrimId::Wave3PkgMacroCmd),
    ("PackageError", PrimId::Wave3PkgMacroCmd),
    ("PackageWarning", PrimId::Wave3PkgMacroCmd),
    ("ClassError", PrimId::Wave3PkgMacroCmd),
    ("ClassWarning", PrimId::Wave3PkgMacroCmd),
    ("includepdfset", PrimId::Wave3PkgMacroCmd),
    ("startlocaldefs", PrimId::Wave3PkgMacroCmd),
    ("endlocaldefs", PrimId::Wave3PkgMacroCmd),
    ("draft", PrimId::Wave3PkgMacroCmd),
    ("fxsetup", PrimId::Wave3PkgMacroCmd),
    ("FXRegisterAuthor", PrimId::Wave3PkgMacroCmd),
    ("acrodefplural", PrimId::Wave3PkgMacroCmd),
    ("newcites", PrimId::Wave3PkgMacroCmd),
    // Wave 3: Bibliography (harvard/revtex/mcite/amsrefs/elsarticle) & astronomy macros
    ("biboptions", PrimId::Wave3BibAstroCmd),
    ("citestyle", PrimId::Wave3BibAstroCmd),
    ("shortcites", PrimId::Wave3BibAstroCmd),
    ("defcitealias", PrimId::Wave3BibAstroCmd),
    ("citetalias", PrimId::Wave3BibAstroCmd),
    ("citepalias", PrimId::Wave3BibAstroCmd),
    ("yrcite", PrimId::Wave3BibAstroCmd),
    ("citeyearNP", PrimId::Wave3BibAstroCmd),
    ("citeNP", PrimId::Wave3BibAstroCmd),
    ("citeA", PrimId::Wave3BibAstroCmd),
    ("citepads", PrimId::Wave3BibAstroCmd),
    ("citetads", PrimId::Wave3BibAstroCmd),
    ("citeads", PrimId::Wave3BibAstroCmd),
    ("harvarditem", PrimId::Wave3BibAstroCmd),
    ("harvardand", PrimId::Wave3BibAstroCmd),
    ("harvardyearleft", PrimId::Wave3BibAstroCmd),
    ("harvardyearright", PrimId::Wave3BibAstroCmd),
    ("bysame", PrimId::Wave3BibAstroCmd),
    ("bibinfo", PrimId::Wave3BibAstroCmd),
    ("bibfield", PrimId::Wave3BibAstroCmd),
    ("EndOfBibitem", PrimId::Wave3BibAstroCmd),
    ("mciteSetBstSublistMode", PrimId::Wave3BibAstroCmd),
    ("mciteSetBstMaxWidthForm", PrimId::Wave3BibAstroCmd),
    ("mciteSetBstMidEndSepPunct", PrimId::Wave3BibAstroCmd),
    ("mcitedefaultmidpunct", PrimId::Wave3BibAstroCmd),
    ("mcitedefaultseppunct", PrimId::Wave3BibAstroCmd),
    ("mcitedefaultendpunct", PrimId::Wave3BibAstroCmd),
    ("bib", PrimId::Wave3BibAstroCmd),
    ("ion", PrimId::Wave3BibAstroCmd),
    ("fdg", PrimId::Wave3BibAstroCmd),
    ("farcm", PrimId::Wave3BibAstroCmd),
    ("farcs", PrimId::Wave3BibAstroCmd),
    ("fs", PrimId::Wave3BibAstroCmd),
    ("fd", PrimId::Wave3BibAstroCmd),
    ("fh", PrimId::Wave3BibAstroCmd),
    ("fm", PrimId::Wave3BibAstroCmd),
    ("micron", PrimId::Wave3BibAstroCmd),
    ("bsp", PrimId::Wave3BibAstroCmd),
    ("newauthor", PrimId::Wave3BibAstroCmd),
    // Wave 3 polish: stackengine, hyperref/bbl, supertabular, everypage, bytefield, class macros
    ("AddThispageHook", PrimId::Wave3PolishCmd),
    ("AddEverypageHook", PrimId::Wave3PolishCmd),
    ("@starttoc", PrimId::Wave3PolishCmd),
    ("AtBeginDvi", PrimId::Wave3PolishCmd),
    ("MakeSorted", PrimId::Wave3PolishCmd),
    ("MakeSortedPerPage", PrimId::Wave3PolishCmd),
    ("theorempostheader", PrimId::Wave3PolishCmd),
    ("mdfsetup", PrimId::Wave3PolishCmd),
    ("tikzfading", PrimId::Wave3PolishCmd),
    ("mdfdefinestyle", PrimId::Wave3PolishCmd),
    ("DeclareCaptionFont", PrimId::Wave3PolishCmd),
    ("defstackgap", PrimId::Wave3PolishCmd),
    ("setstackgap", PrimId::Wave3PolishCmd),
    ("DefineVerbatimEnvironment", PrimId::Wave3PolishCmd),
    ("Xcline", PrimId::Wave3PolishCmd),
    ("citeN", PrimId::Wave3PolishCmd),
    ("shortciteN", PrimId::Wave3PolishCmd),
    ("citeANP", PrimId::Wave3PolishCmd),
    ("nameref", PrimId::Wave3PolishCmd),
    ("Nameref", PrimId::Wave3PolishCmd),
    ("harvardurl", PrimId::Wave3PolishCmd),
    ("hyper@linkstart", PrimId::Wave3PolishCmd),
    ("hyper@linkend", PrimId::Wave3PolishCmd),
    ("hyper@anchorend", PrimId::Wave3PolishCmd),
    ("acresetall", PrimId::Wave3PolishCmd),
    ("bodymatter", PrimId::Wave3PolishCmd),
    ("btasfinalcopy", PrimId::Wave3PolishCmd),
    ("twosides", PrimId::Wave3PolishCmd),
    ("twosidesedge", PrimId::Wave3PolishCmd),
    ("endfirsthead", PrimId::Wave3PolishCmd),
    ("endhead", PrimId::Wave3PolishCmd),
    ("endfoot", PrimId::Wave3PolishCmd),
    ("endlastfoot", PrimId::Wave3PolishCmd),
    ("sansmath", PrimId::Wave3PolishCmd),
    ("helveticabold", PrimId::Wave3PolishCmd),
    ("makezeustitle", PrimId::Wave3PolishCmd),
    ("Hy@raisedlink", PrimId::Wave3PolishCmd),
    ("reflectbox", PrimId::Wave3PolishCmd),
    ("object", PrimId::Wave3PolishCmd),
    ("Centerstack", PrimId::Wave3PolishCmd),
    ("Vectorstack", PrimId::Wave3PolishCmd),
    ("Shortstack", PrimId::Wave3PolishCmd),
    ("stackMath", PrimId::Wave3PolishCmd),
    ("stackText", PrimId::Wave3PolishCmd),
    ("ensurestackMath", PrimId::Wave3PolishCmd),
    ("stackon", PrimId::Wave3PolishCmd),
    ("stackunder", PrimId::Wave3PolishCmd),
    ("stackanchor", PrimId::Wave3PolishCmd),
    ("authorblockN", PrimId::Wave3PolishCmd2),
    ("authorblockA", PrimId::Wave3PolishCmd2),
    ("authorrefmark", PrimId::Wave3PolishCmd2),
    ("volume", PrimId::Wave3PolishCmd2),
    ("prepnum", PrimId::Wave3PolishCmd2),
    ("shortouvrage", PrimId::Wave3PolishCmd2),
    ("correspondance", PrimId::Wave3PolishCmd2),
    ("correspondence", PrimId::Wave3PolishCmd2),
    ("corauth", PrimId::Wave3PolishCmd2),
    ("corauthref", PrimId::Wave3PolishCmd2),
    ("altaffilmark", PrimId::Wave3PolishCmd2),
    ("affilmark", PrimId::Wave3PolishCmd2),
    ("altaffiltext", PrimId::Wave3PolishCmd2),
    ("tablefootmark", PrimId::Wave3PolishCmd2),
    ("tablefoottext", PrimId::Wave3PolishCmd2),
    ("tmark", PrimId::Wave3PolishCmd2),
    ("article", PrimId::Wave3PolishCmd2),
    ("nodepart", PrimId::Wave3PolishCmd2),
    ("algrenewtext", PrimId::Wave3PolishCmd2),
    ("algnotext", PrimId::Wave3PolishCmd2),
    ("sidecaption", PrimId::Wave3PolishCmd2),
    ("savesymbol", PrimId::Wave3PolishCmd2),
    ("restoresymbol", PrimId::Wave3PolishCmd2),
    ("bitbox", PrimId::Wave3PolishCmd2),
    ("wordbox", PrimId::Wave3PolishCmd2),
    ("bitheader", PrimId::Wave3PolishCmd2),
    ("fancyheadoffset", PrimId::Wave3PolishCmd2),
    ("fancyfootoffset", PrimId::Wave3PolishCmd2),
    ("textonehalf", PrimId::Wave3PolishCmd2),
    ("textonequarter", PrimId::Wave3PolishCmd2),
    ("textthreequarters", PrimId::Wave3PolishCmd2),
    ("textdegree", PrimId::Wave3PolishCmd2),
    ("degree", PrimId::Wave3PolishCmd2),
    ("textmu", PrimId::Wave3PolishCmd2),
    ("textcelsius", PrimId::Wave3PolishCmd2),
    ("equation", PrimId::Wave3PolishCmd2),
    ("endequation", PrimId::Wave3PolishCmd2),
    ("raisetag", PrimId::Wave3PolishCmd2),
    ("symbol", PrimId::Wave3PolishCmd2),
];

static COUNT_PARAMS: &[(&str, usize)] = &[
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
    ("pdfadjustinterwordglue", CountReg::PDF_INT_PARAMS_BASE + 0),
    ("pdfappendkern", CountReg::PDF_INT_PARAMS_BASE + 1),
    ("pdfforcepagebox", CountReg::PDF_INT_PARAMS_BASE + 2),
    ("pdfgamma", CountReg::PDF_INT_PARAMS_BASE + 3),
    ("pdfimageapplygamma", CountReg::PDF_INT_PARAMS_BASE + 4),
    ("pdfimagegamma", CountReg::PDF_INT_PARAMS_BASE + 5),
    ("pdfimagehicolor", CountReg::PDF_INT_PARAMS_BASE + 6),
    ("pdfimageresolution", CountReg::PDF_INT_PARAMS_BASE + 7),
    ("pdfmovechars", CountReg::PDF_INT_PARAMS_BASE + 8),
    ("pdfomitinfodict", CountReg::PDF_INT_PARAMS_BASE + 9),
    ("pdfomitprocset", CountReg::PDF_INT_PARAMS_BASE + 10),
    ("pdfoptionalwaysusepdfpagebox", CountReg::PDF_INT_PARAMS_BASE + 11),
    ("pdfoptionpdfinclusionerrorlevel", CountReg::PDF_INT_PARAMS_BASE + 12),
    ("pdfoptionpdfminorversion", CountReg::PDF_INT_PARAMS_BASE + 13),
    ("pdfpagebox", CountReg::PDF_INT_PARAMS_BASE + 14),
    ("pdfprependkern", CountReg::PDF_INT_PARAMS_BASE + 15),
    ("pdfptexuseunderscore", CountReg::PDF_INT_PARAMS_BASE + 16),
    ("pdfuniqueresname", CountReg::PDF_INT_PARAMS_BASE + 17),
];

static DIMEN_PARAMS: &[(&str, usize)] = &[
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
    ("pdfeachlineheight", DimenReg::PDF_EACH_LINE_HEIGHT),
    ("pdfeachlinedepth", DimenReg::PDF_EACH_LINE_DEPTH),
    ("pdffirstlineheight", DimenReg::PDF_FIRST_LINE_HEIGHT),
    ("pdflastlinedepth", DimenReg::PDF_LAST_LINE_DEPTH),
];

static SKIP_PARAMS: &[(&str, usize)] = &[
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

static MUSKIP_PARAMS: &[(&str, usize)] = &[
    ("thinmuskip", MuskipReg::THIN_MUSKIP),
    ("medmuskip", MuskipReg::MED_MUSKIP),
    ("thickmuskip", MuskipReg::THICK_MUSKIP),
];

static TOKS_PARAMS: &[(&str, usize)] = &[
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

/// Arena size below which macro collection never runs.
const MACRO_GC_MIN: usize = 200_000;

/// Control sequences the native math parser handles by name. When a format booted from
/// latex.ltx defines one of them as a macro (`\sqrt` with `\@ifnextchar`), math mode leaves
/// it unexpanded for the native parser as long as it still has the format's definition, as
/// the native layer takes over `\section` & co.: the math parser does not execute
/// assignments such as `\futurelet` inside math. A user's redefinition expands as usual.
/// Generated from the match arms of `vm/math.rs` (`math_control_sequence`, `composite`,
/// `log_like`) and the names handled before; keep them in step.
const NATIVE_MATH_NAMES: &[&str] = &[
    " ", "!", ")", ",", ":", ";", ">", "Big", "Bigg", "Biggm", "Biggr", "Bigl",
    "Bigm", "Bigr", "Box", "Call", "Coloneqq", "DOTSB", "DOTSI", "DOTSX", "Delta", "Diamond",
    "Gamma", "Im", "Join",
    "Lambda", "Leftarrow", "Leftrightarrow", "Longleftarrow", "Longleftrightarrow",
    "Longrightarrow", "Omega", "Phi", "Pi", "Pr", "Psi", "Re", "Relbar", "Rightarrow", "SI",
    "Sigma", "Theta", "Upsilon", "Vert", "Xi", "]", "_", "above", "abovewithdelims", "abs",
    "aleph", "allowbreak", "alpha", "ang", "approx", "arccos", "arcsin", "arctan", "arg", "argmax",
    "argmin", "ast", "atop", "atopwithdelims", "backslash", "bar", "begin", "beta", "bf", "bigcap",
    "bigcup", "bigg", "biggl", "biggm", "biggr", "bigl", "bigm", "bigoplus", "bigotimes", "bigr",
    "bigsqcup", "bigvee", "bigwedge", "binom", "blacksquare", "bm", "bmod", "bold", "boldmath",
    "boldsymbol", "bordermatrix", "bot", "bowtie", "boxed", "bra", "brace", "brack", "braket",
    "bullet", "cal",
    "cap", "cdot", "cdots", "cfrac", "checkmark", "chi", "choose", "circ", "circledR", "colon",
    "coloneq", "coloneqq",
    "color", "colorbox", "cong", "coprod", "cos", "cosh", "cot", "coth", "cr", "crcr", "csc",
    "cup", "dbinom", "dblcolon", "dd", "ddot", "ddots", "deg", "delimiter", "delta", "derivative",
    "det", "dfrac", "differential", "dim", "displaylimits", "displaystyle", "div", "dot", "doteq",
    "dots", "dotsb", "dotsi", "dotsm", "dv", "dyad", "ell", "emph", "emptyset", "end", "enskip",
    "enspace", "ensuremath", "epsilon", "eqcolon", "eqqcolon", "equiv", "eta", "ev", "exists",
    "exp", "fam", "fbox", "forall", "frac", "gamma", "gcd", "ge", "genfrac", "geq", "geqslant",
    "gets", "gg", "gtrsim", "hat", "hbar", "hbox", "hdots", "hom", "hookleftarrow",
    "hookrightarrow",
    "hphantom", "hskip", "hspace", "iff", "iiint", "iint", "impliedby", "implies", "in", "inf",
    "infty", "injlim", "innerproduct", "int", "intertext", "iota", "ip", "it", "joinrel", "kappa",
    "ker", "kern", "ket", "ketbra", "lVert", "label", "lambda", "land", "langle", "lbrace",
    "lbrack", "lceil", "ldots", "le", "leadsto", "leavevmode", "left", "leftarrow",
    "leftrightarrow", "leq", "leqslant",
    "lesssim", "lfloor", "lg", "lhd", "lim", "liminf", "limits", "limits@", "limsup", "ll",
    "llbracket", "ln",
    "lnot",
    "log", "longleftarrow", "longleftrightarrow", "longmapsto", "longrightarrow", "lor", "lvert",
    "lefteqn",
    "maltese", "mapsto", "mathaccent", "mathbb", "mathbf", "mathbin", "mathcal", "mathchar",
    "mathchoice",
    "mathclose", "mathellipsis", "mathfrak", "mathinner", "mathit", "mathnormal", "mathop",
    "mathopen", "mathord", "mathpunct", "mathrel", "mathrm", "mathscr", "mathsf", "mathstrut",
    "mathtt", "mathversion", "matrixel", "matrixelement", "max", "mbox", "medspace", "mel", "mid",
    "middle", "min", "mit", "mkern", "mod", "models", "mp", "mskip", "mu", "nabla", "ne", "neg",
    "negmedspace", "negthickspace", "negthinspace", "neq", "newline", "ni", "nicefrac", "nmid",
    "nobreak",
    "nobreakspace", "noindent", "nolimits", "nonscript", "nonumber", "norm", "not", "notag",
    "notin", "nu", "null", "num", "oint", "omega", "ominus", "operatorname", "operatorname*",
    "operatornamewithlimits",
    "oplus", "order", "otimes", "outerproduct", "over", "overbrace", "overleftarrow",
    "overleftrightarrow", "overline", "overrightarrow", "overset",
    "overwithdelims", "par", "parallel", "partial", "partialderivative", "pderivative", "pdv",
    "penalty", "perp", "phantom", "phi", "pi", "pm", "pmb", "pmod", "pod", "prec", "preceq",
    "prod", "projlim", "propto", "psi", "qquad", "qty", "quad", "quantity", "rVert", "radical",
    "rangle", "rbrace", "rbrack", "rceil", "relbar", "rfloor", "rhd", "rho", "right",
    "rightarrow", "rm", "rrbracket", "rvert",
    "scriptscriptstyle", "scriptstyle", "sec", "setminus", "sf", "sfrac", "si", "sigma", "sim",
    "simeq",
    "sin", "sinh", "smallsetminus", "smash", "sqcap", "sqcup", "sqrt", "sqrtsign", "square",
    "stackrel", "star", "strut", "subset", "subseteq", "subsetneq", "substack", "succ", "succeq",
    "sum", "sup", "supset", "supseteq", "supsetneq", "surd", "tag", "tan", "tanh", "tau", "tbinom",
    "text", "textbf", "textcolor", "textit", "textnormal", "textrm", "textsc", "textsf", "textsl",
    "textstyle", "texttt", "textup", "tfrac", "theta", "thickspace", "thinspace", "tilde", "times",
    "to", "top", "triangle", "triangleq", "tt", "twoheadrightarrow", "unboldmath", "underbrace",
    "underleftarrow", "underleftrightarrow", "underline", "underrightarrow", "underset", "unit",
    "unlhd", "unrhd", "unskip", "upsilon", "varepsilon", "varnothing", "varphi",
    "varpi", "varrho", "varsigma", "vartheta", "vcentcolon", "vcenter", "vdash", "vdots", "vec",
    "vee", "vphantom", "wedge", "widehat", "widetilde", "wp", "xLeftarrow", "xLeftrightarrow",
    "xRightarrow", "xhookleftarrow", "xhookrightarrow", "xi", "xleftarrow", "xleftrightarrow",
    "xmapsto", "xrightarrow", "xrightleftharpoons", "yen", "zeta", "{", "|", "}",
    // Wave 3 math symbols, accents, delimiters, operators, and commutative diagram commands
    "Acute", "Bar", "Bbb", "Biggg", "Bigggl", "Bigggr", "Biggl", "Bra", "Braket", "Breve",
    "Check", "Cov", "Ddot", "Ddots", "Dot", "Grave", "Hat", "Ket", "Mapsto", "Perp", "Set",
    "Tilde", "Tr", "Updelta", "Upgamma", "Uplambda", "Upomega", "Upphi", "Uppi", "Uppsi",
    "Upsigma", "Uptheta", "Upupsilon", "Upxi", "Var", "Vec", "accentset", "acute", "adots",
    "ar", "arcmin", "arcsec", "arrow", "big", "biggg", "bigggl", "bigggr", "bigperp",
    "bigtimes", "breve", "buildrel", "centernot", "check", "csch", "dar", "ddddot", "dddot",
    "degr", "diag", "dif", "dlar", "drar", "earth", "erf", "erfc", "fint", "frak", "ga",
    "grave", "iddots", "idotsint", "iiiint", "indep", "la", "lar", "larger", "lcm", "leftroot",
    "llangle", "longmapsfrom", "mapsfrom", "mathlarger", "mathpalette", "mathring",
    "mathsmaller", "mspace", "ointclockwise", "ointctrclockwise", "openone", "overbar",
    "prescript", "rank", "rar", "rrangle", "scalerel", "scr", "sech", "sgn", "sideset", "sign",
    "smaller", "stretchrel", "sun", "tr", "uar", "ular", "underaccent", "undertilde",
    "upalpha", "upbeta", "upchi", "updelta", "upepsilon", "upeta", "upgamma", "upiota",
    "upkappa", "uplambda", "upmu", "upnu", "upomega", "upphi", "uppi", "uppsi", "uprho",
    "uproot", "upsigma", "uptau", "uptheta", "upupsilon", "upvarepsilon", "upvarphi",
    "upvarpi", "upvarrho", "upvarsigma", "upvartheta", "upxi", "upzeta", "urar", "utilde",
    "va", "vb", "vert", "vu", "vv", "widebar", "xLongleftarrow", "xLongleftrightarrow",
    "xLongrightarrow", "xlongequal", "xymatrix",
    "aligned", "dasharrow", "dashleftarrow", "dashrightarrow", "dotsc", "dotso", "endaligned",
    "endgathered", "endlgathered", "endrgathered", "endsplit", "ensurestackMath", "gathered",
    "lgathered", "rgathered", "split",
];

/// A `CsBinding::Primitive` value keeps the `PrimId` in its low bits and, in the high bits,
/// which of the names sharing that `PrimId` it is (`\leaders`/`\cleaders`/`\xleaders`,
/// `\unkern`/`\unpenalty`, ...). TeX tells such primitives apart by their chr_code, so `\ifx`
/// (tex.web §507) and `\meaning` (§227 print_cmd_chr) must see distinct values.
const PRIM_ID_BITS: u16 = 10;
const PRIM_ID_MASK: u16 = (1 << PRIM_ID_BITS) - 1;

/// Binding value of each entry of `CORE_PRIMS` followed by `LATEX_PRIMS`.
fn prim_values() -> &'static [u16] {
    static VALUES: std::sync::OnceLock<Vec<u16>> = std::sync::OnceLock::new();
    VALUES.get_or_init(|| {
        let mut seen = [0u16; 1 << PRIM_ID_BITS];
        CORE_PRIMS
            .iter()
            .chain(LATEX_PRIMS.iter())
            .map(|&(_, prim)| {
                let n = &mut seen[prim as usize];
                assert!(*n < (1 << (16 - PRIM_ID_BITS)), "too many names for {prim:?}");
                let v = (prim as u16) | (*n << PRIM_ID_BITS);
                *n += 1;
                v
            })
            .collect()
    })
}

/// The primitive's own name for a binding value (what `\meaning` prints), if it is one of
/// the registered primitives.
fn prim_name(value: u16) -> Option<&'static str> {
    let idx = prim_values().iter().position(|&v| v == value)?;
    Some(if idx < CORE_PRIMS.len() {
        CORE_PRIMS[idx].0
    } else {
        LATEX_PRIMS[idx - CORE_PRIMS.len()].0
    })
}

impl PrimId {
    /// The last variant of the enum; `from_u16` accepts `1..=LAST`.
    pub const LAST: PrimId = PrimId::Wave3PolishCmd2;

    pub fn from_u16(v: u16) -> Option<Self> {
        const _: () = assert!((PrimId::LAST as u16) <= PRIM_ID_MASK);
        let v = v & PRIM_ID_MASK;
        if v >= 1 && v <= (Self::LAST as u16) {
            Some(unsafe { core::mem::transmute::<u16, PrimId>(v) })
        } else {
            None
        }
    }
}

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
}

/// A box under construction in the VM (its group is open).
#[derive(Clone, Copy, Debug)]
struct OpenBox {
    /// Group level inside the box; the box ends when the level drops below it.
    level: u32,
    kind: BoxKind,
    context: BoxContext,
    /// `in_hmode_hint` of the enclosing list.
    outer_hmode: bool,
    span: SourceSpan,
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
    /// Capacity limits, budgets and input-stack bookkeeping (`limits.rs`).
    guard: RunGuard,
    /// Boxes whose group is open, innermost last (TeX's semantic nest for boxes).
    box_nest: Vec<OpenBox>,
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
            guard: RunGuard::new(),
            box_nest: Vec::new(),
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

    pub fn register_latex_layer(&mut self) {
        {
            // LaTeX high-level authoring & structural builtins (active when not dumping pure `plain.tex`)
            let values = &prim_values()[CORE_PRIMS.len()..];
            for (&(name, _), &value) in LATEX_PRIMS.iter().zip(values) {
                let id = self.interner.intern(name);
                self.eqtb.set_cs(id, CsBinding::Primitive(value), true);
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
                ("oddsidemargin", DimenReg::LATEX_ODDSIDEMARGIN),
                ("evensidemargin", DimenReg::LATEX_EVENSIDEMARGIN),
                ("topmargin", DimenReg::LATEX_TOPMARGIN),
                ("headheight", DimenReg::LATEX_HEADHEIGHT),
                ("headsep", DimenReg::LATEX_HEADSEP),
                ("footskip", DimenReg::LATEX_FOOTSKIP),
                ("tabcolsep", DimenReg::LATEX_TABCOLSEP),
                ("arraycolsep", DimenReg::LATEX_ARRAYCOLSEP),
                ("fboxsep", DimenReg::LATEX_FBOXSEP),
                ("fboxrule", DimenReg::LATEX_FBOXRULE),
                ("doublerulesep", DimenReg::LATEX_MISC_DIMEN),
                ("extrarowheight", DimenReg::LATEX_MISC_DIMEN),
                ("marginparwidth", DimenReg::LATEX_MISC_DIMEN),
                ("marginparsep", DimenReg::LATEX_MISC_DIMEN),
                ("marginparpush", DimenReg::LATEX_MISC_DIMEN),
                ("unitlength", DimenReg::LATEX_MISC_DIMEN),
                ("bibsep", DimenReg::LATEX_MISC_DIMEN),
                ("labelwidth", DimenReg::LATEX_MISC_DIMEN),
                ("labelsep", DimenReg::LATEX_MISC_DIMEN),
                ("leftmargin", DimenReg::LATEX_MISC_DIMEN),
                ("rightmargin", DimenReg::LATEX_MISC_DIMEN),
                ("listparindent", DimenReg::LATEX_MISC_DIMEN),
                ("itemindent", DimenReg::LATEX_MISC_DIMEN),
                ("algorithmicindent", DimenReg::LATEX_MISC_DIMEN),
                ("heavyrulewidth", DimenReg::LATEX_MISC_DIMEN),
                ("lightrulewidth", DimenReg::LATEX_MISC_DIMEN),
                ("cmidrulewidth", DimenReg::LATEX_MISC_DIMEN),
                ("aboverulesep", DimenReg::LATEX_MISC_DIMEN),
                ("belowrulesep", DimenReg::LATEX_MISC_DIMEN),
            ];
            for (name, reg) in latex_dimens {
                let id = self.interner.intern(name);
                self.eqtb.set_cs(id, CsBinding::DimenDef(reg as u16), true);
            }

            let latex_skips = [
                ("floatsep", SkipReg::LATEX_FLOATSEP),
                ("textfloatsep", SkipReg::LATEX_TEXTFLOATSEP),
                ("intextsep", SkipReg::LATEX_INTEXTSEP),
                ("dblfloatsep", SkipReg::LATEX_FLOATSEP),
                ("dbltextfloatsep", SkipReg::LATEX_TEXTFLOATSEP),
                ("abovecaptionskip", SkipReg::LATEX_ABOVECAPTIONSKIP),
                ("belowcaptionskip", SkipReg::LATEX_BELOWCAPTIONSKIP),
                ("itemsep", SkipReg::LATEX_ITEMSEP),
                ("topsep", SkipReg::LATEX_TOPSEP),
                ("partopsep", SkipReg::LATEX_MISC_SKIP),
                ("parsep", SkipReg::LATEX_MISC_SKIP),
                ("Urlmuskip", SkipReg::LATEX_MISC_SKIP),
            ];
            for (name, reg) in latex_skips {
                let id = self.interner.intern(name);
                self.eqtb.set_cs(id, CsBinding::SkipDef(reg as u16), true);
            }

            // Standard engine/class/conference conditionals (`ifpdf.sty`, `IEEEtran.cls`, `cvpr.sty`, `acl.sty`)
            for true_if in ["ifpdf", "ifCLASSINFOpdf", "ifcvprfinal", "ificcvfinal", "ifaclfinal", "ifwacvfinal"] {
                let id = self.interner.intern(true_if);
                self.eqtb
                    .set_cs(id, CsBinding::Primitive(PrimId::IfTrue as u16), true);
            }
            for false_if in [
                "ifxetex",
                "ifluatex",
                "ifvtex",
                "ifCLASSOPTIONcompsoc",
                "ifCLASSOPTIONcaptionsoff",
                "ifCLASSOPTIONpeerreview",
                "ifCLASSOPTIONconference",
                "if@twocolumn",
            ] {
                let id = self.interner.intern(false_if);
                self.eqtb
                    .set_cs(id, CsBinding::Primitive(PrimId::IfFalse as u16), true);
            }

            for (cname, creg) in [
                ("interdisplaylinepenalty", CountReg::LATEX_MISC_COUNT),
                ("secnumdepth", CountReg::LATEX_MISC_COUNT),
                ("tocdepth", CountReg::LATEX_MISC_COUNT),
                ("c@secnumdepth", CountReg::LATEX_MISC_COUNT),
                ("c@tocdepth", CountReg::LATEX_MISC_COUNT),
                ("bottomnumber", CountReg::LATEX_MISC_COUNT),
                ("topnumber", CountReg::LATEX_MISC_COUNT),
                ("totalnumber", CountReg::LATEX_MISC_COUNT),
                ("dbltopnumber", CountReg::LATEX_MISC_COUNT),
            ] {
                let id = self.interner.intern(cname);
                if matches!(self.eqtb.cs(id), CsBinding::Undefined) {
                    self.eqtb.set_cs(id, CsBinding::CountDef(creg as u16), true);
                }
            }

            // Common LaTeX spacing factor & kernel helper macros (`\@firstoftwo`, `\@secondoftwo`, `\space`, etc.)
            for (mname, pcount, mbody) in [
                ("arraystretch", 0u8, Self::str_to_other_tokens("1", SourceSpan::default())),
                ("baselinestretch", 0u8, Self::str_to_other_tokens("1", SourceSpan::default())),
                (
                    "@firstoftwo",
                    2u8,
                    vec![Token::new(TokenKind::ParamSlot(1), SourceSpan::default())],
                ),
                (
                    "@secondoftwo",
                    2u8,
                    vec![Token::new(TokenKind::ParamSlot(2), SourceSpan::default())],
                ),
                (
                    "@firstofone",
                    1u8,
                    vec![Token::new(TokenKind::ParamSlot(1), SourceSpan::default())],
                ),
                ("@gobble", 1u8, Vec::new()),
                ("@gobbletwo", 2u8, Vec::new()),
                (
                    "space",
                    0u8,
                    vec![Token::new(
                        TokenKind::Char {
                            ch: ' ',
                            cat: CatCode::Space,
                        },
                        SourceSpan::default(),
                    )],
                ),
                ("And", 0u8, vec![
                    Token::new(TokenKind::ControlSeq(self.interner.intern("quad")), SourceSpan::default()),
                ]),
                ("AND", 0u8, vec![
                    Token::new(TokenKind::ControlSeq(self.interner.intern("quad")), SourceSpan::default()),
                ]),
                ("sep", 0u8, Self::str_to_other_tokens(", ", SourceSpan::default())),
                (
                    "enquote",
                    1u8,
                    {
                        let mut v = Self::str_to_other_tokens("\u{201C}", SourceSpan::default());
                        v.push(Token::new(TokenKind::ParamSlot(1), SourceSpan::default()));
                        v.extend(Self::str_to_other_tokens("\u{201D}", SourceSpan::default()));
                        v
                    },
                ),
                ("degree", 0u8, Self::str_to_other_tokens("\u{00B0}", SourceSpan::default())),
                ("textdegree", 0u8, Self::str_to_other_tokens("\u{00B0}", SourceSpan::default())),
                ("celsius", 0u8, Self::str_to_other_tokens("\u{00B0}C", SourceSpan::default())),
                ("micro", 0u8, Self::str_to_other_tokens("\u{00B5}", SourceSpan::default())),
                ("fill", 0u8, Self::str_to_other_tokens("0pt plus 1fill", SourceSpan::default())),
                ("nobreakdash", 0u8, Vec::new()),
                ("at", 0u8, Self::str_to_other_tokens(", ", SourceSpan::default())),
                ("httilde", 0u8, Self::str_to_other_tokens("~", SourceSpan::default())),
                ("lq", 0u8, Self::str_to_other_tokens("`", SourceSpan::default())),
                ("rq", 0u8, Self::str_to_other_tokens("'", SourceSpan::default())),
                ("eg", 0u8, Self::str_to_other_tokens("e.g.", SourceSpan::default())),
                ("ie", 0u8, Self::str_to_other_tokens("i.e.", SourceSpan::default())),
                ("etal", 0u8, Self::str_to_other_tokens("et al.", SourceSpan::default())),
                ("etc", 0u8, Self::str_to_other_tokens("etc.", SourceSpan::default())),
                ("wrt", 0u8, Self::str_to_other_tokens("w.r.t.", SourceSpan::default())),
                ("keywordname", 0u8, Self::str_to_other_tokens("Keywords", SourceSpan::default())),
                (
                    "texorpdfstring",
                    2u8,
                    vec![Token::new(TokenKind::ParamSlot(1), SourceSpan::default())],
                ),
                ("apj", 0u8, Self::str_to_other_tokens("ApJ", SourceSpan::default())),
                ("apjl", 0u8, Self::str_to_other_tokens("ApJL", SourceSpan::default())),
                ("apjs", 0u8, Self::str_to_other_tokens("ApJS", SourceSpan::default())),
                ("mnras", 0u8, Self::str_to_other_tokens("MNRAS", SourceSpan::default())),
                ("aap", 0u8, Self::str_to_other_tokens("A&A", SourceSpan::default())),
                ("aj", 0u8, Self::str_to_other_tokens("AJ", SourceSpan::default())),
                ("pasp", 0u8, Self::str_to_other_tokens("PASP", SourceSpan::default())),
                ("pasj", 0u8, Self::str_to_other_tokens("PASJ", SourceSpan::default())),
                ("araa", 0u8, Self::str_to_other_tokens("ARA&A", SourceSpan::default())),
                ("jcap", 0u8, Self::str_to_other_tokens("JCAP", SourceSpan::default())),
                ("prd", 0u8, Self::str_to_other_tokens("Phys. Rev. D", SourceSpan::default())),
                ("prl", 0u8, Self::str_to_other_tokens("Phys. Rev. Lett.", SourceSpan::default())),
                ("pra", 0u8, Self::str_to_other_tokens("Phys. Rev. A", SourceSpan::default())),
                ("prb", 0u8, Self::str_to_other_tokens("Phys. Rev. B", SourceSpan::default())),
                ("prc", 0u8, Self::str_to_other_tokens("Phys. Rev. C", SourceSpan::default())),
                ("pre", 0u8, Self::str_to_other_tokens("Phys. Rev. E", SourceSpan::default())),
                ("nat", 0u8, Self::str_to_other_tokens("Nature", SourceSpan::default())),
                ("physrep", 0u8, Self::str_to_other_tokens("Phys. Rep.", SourceSpan::default())),
                ("aapr", 0u8, Self::str_to_other_tokens("A&A Rev.", SourceSpan::default())),
                ("aaps", 0u8, Self::str_to_other_tokens("A&AS", SourceSpan::default())),
                ("solphys", 0u8, Self::str_to_other_tokens("Sol. Phys.", SourceSpan::default())),
                ("ssr", 0u8, Self::str_to_other_tokens("Space Sci. Rev.", SourceSpan::default())),
                ("cjaa", 0u8, Self::str_to_other_tokens("ChJAA", SourceSpan::default())),
                ("jgr", 0u8, Self::str_to_other_tokens("JGR", SourceSpan::default())),
                ("grl", 0u8, Self::str_to_other_tokens("GRL", SourceSpan::default())),
                ("icarus", 0u8, Self::str_to_other_tokens("Icarus", SourceSpan::default())),
                ("planss", 0u8, Self::str_to_other_tokens("Planet. Space Sci.", SourceSpan::default())),
                ("baas", 0u8, Self::str_to_other_tokens("BAAS", SourceSpan::default())),
                ("memras", 0u8, Self::str_to_other_tokens("MmRAS", SourceSpan::default())),
                ("qjras", 0u8, Self::str_to_other_tokens("QJRAS", SourceSpan::default())),
                ("pasa", 0u8, Self::str_to_other_tokens("PASA", SourceSpan::default())),
                ("actaa", 0u8, Self::str_to_other_tokens("Acta Astron.", SourceSpan::default())),
                ("nar", 0u8, Self::str_to_other_tokens("New Astron. Rev.", SourceSpan::default())),
                ("na", 0u8, Self::str_to_other_tokens("New Astron.", SourceSpan::default())),
                ("rmxaa", 0u8, Self::str_to_other_tokens("Rev. Mexicana Astron. Astrofis.", SourceSpan::default())),
                ("procspie", 0u8, Self::str_to_other_tokens("Proc. SPIE", SourceSpan::default())),
                ("jcp", 0u8, Self::str_to_other_tokens("J. Chem. Phys.", SourceSpan::default())),
                ("rmp", 0u8, Self::str_to_other_tokens("Rev. Mod. Phys.", SourceSpan::default())),
                // Control <return> (\^^M) and control <tab> (\^^I) = control <space> (\ ), as in
                // plain.tex line 505 and latex.ltx lines 569-570.
                (
                    "\r",
                    0u8,
                    vec![Token::new(
                        TokenKind::ControlSeq(self.interner.intern(" ")),
                        SourceSpan::default(),
                    )],
                ),
                (
                    "\t",
                    0u8,
                    vec![Token::new(
                        TokenKind::ControlSeq(self.interner.intern(" ")),
                        SourceSpan::default(),
                    )],
                ),
                // LaTeX / Plain TeX kernel constants, NFSS defaults, and localization names
                ("@empty", 0u8, Vec::new()),
                ("empty", 0u8, Vec::new()),
                ("@plus", 0u8, Self::str_to_other_tokens("plus", SourceSpan::default())),
                ("@minus", 0u8, Self::str_to_other_tokens("minus", SourceSpan::default())),
                ("@width", 0u8, Self::str_to_other_tokens("width", SourceSpan::default())),
                ("@height", 0u8, Self::str_to_other_tokens("height", SourceSpan::default())),
                ("@depth", 0u8, Self::str_to_other_tokens("depth", SourceSpan::default())),
                ("m@ne", 0u8, Self::str_to_other_tokens("-1", SourceSpan::default())),
                ("@ptsize", 0u8, Self::str_to_other_tokens("0", SourceSpan::default())),
                ("f@size", 0u8, Self::str_to_other_tokens("10", SourceSpan::default())),
                ("f@baselineskip", 0u8, Self::str_to_other_tokens("12", SourceSpan::default())),
                ("encodingdefault", 0u8, Self::str_to_other_tokens("OT1", SourceSpan::default())),
                ("rmdefault", 0u8, Self::str_to_other_tokens("cmr", SourceSpan::default())),
                ("sfdefault", 0u8, Self::str_to_other_tokens("cmss", SourceSpan::default())),
                ("ttdefault", 0u8, Self::str_to_other_tokens("cmtt", SourceSpan::default())),
                ("bfdefault", 0u8, Self::str_to_other_tokens("bx", SourceSpan::default())),
                ("mddefault", 0u8, Self::str_to_other_tokens("m", SourceSpan::default())),
                ("itdefault", 0u8, Self::str_to_other_tokens("it", SourceSpan::default())),
                ("sldefault", 0u8, Self::str_to_other_tokens("sl", SourceSpan::default())),
                ("scdefault", 0u8, Self::str_to_other_tokens("sc", SourceSpan::default())),
                ("updefault", 0u8, Self::str_to_other_tokens("n", SourceSpan::default())),
                ("familydefault", 0u8, Self::str_to_other_tokens("cmr", SourceSpan::default())),
                ("seriesdefault", 0u8, Self::str_to_other_tokens("m", SourceSpan::default())),
                ("shapedefault", 0u8, Self::str_to_other_tokens("n", SourceSpan::default())),
                ("pgfmathresult", 0u8, Self::str_to_other_tokens("0", SourceSpan::default())),
                ("coordindex", 0u8, Self::str_to_other_tokens("0", SourceSpan::default())),
                ("labelitemi", 0u8, Self::str_to_other_tokens("\u{2022}", SourceSpan::default())),
                ("labelitemii", 0u8, Self::str_to_other_tokens("--", SourceSpan::default())),
                ("labelitemiii", 0u8, Self::str_to_other_tokens("*", SourceSpan::default())),
                ("labelitemiv", 0u8, Self::str_to_other_tokens("\u{00b7}", SourceSpan::default())),
                ("theequation", 0u8, Self::str_to_tokens("\\arabic{equation}", SourceSpan::default())),
                ("thesection", 0u8, Self::str_to_tokens("\\arabic{section}", SourceSpan::default())),
                ("thesubsection", 0u8, Self::str_to_tokens("\\arabic{section}.\\arabic{subsection}", SourceSpan::default())),
                ("thefigure", 0u8, Self::str_to_tokens("\\arabic{figure}", SourceSpan::default())),
                ("thetable", 0u8, Self::str_to_tokens("\\arabic{table}", SourceSpan::default())),
                ("thepage", 0u8, Self::str_to_tokens("\\arabic{page}", SourceSpan::default())),
                ("thefootnote", 0u8, Self::str_to_tokens("\\arabic{footnote}", SourceSpan::default())),
                ("figurename", 0u8, Self::str_to_other_tokens("Figure", SourceSpan::default())),
                ("tablename", 0u8, Self::str_to_other_tokens("Table", SourceSpan::default())),
                ("refname", 0u8, Self::str_to_other_tokens("References", SourceSpan::default())),
                ("bibname", 0u8, Self::str_to_other_tokens("Bibliography", SourceSpan::default())),
                ("contentsname", 0u8, Self::str_to_other_tokens("Contents", SourceSpan::default())),
                ("abstractname", 0u8, Self::str_to_other_tokens("Abstract", SourceSpan::default())),
                ("appendixname", 0u8, Self::str_to_other_tokens("Appendix", SourceSpan::default())),
                ("indexname", 0u8, Self::str_to_other_tokens("Index", SourceSpan::default())),
                ("proofname", 0u8, Self::str_to_other_tokens("Proof", SourceSpan::default())),
                ("theoremname", 0u8, Self::str_to_other_tokens("Theorem", SourceSpan::default())),
                ("lemmaname", 0u8, Self::str_to_other_tokens("Lemma", SourceSpan::default())),
                ("propositionname", 0u8, Self::str_to_other_tokens("Proposition", SourceSpan::default())),
                ("corollaryname", 0u8, Self::str_to_other_tokens("Corollary", SourceSpan::default())),
                ("definitionname", 0u8, Self::str_to_other_tokens("Definition", SourceSpan::default())),
                ("remarkname", 0u8, Self::str_to_other_tokens("Remark", SourceSpan::default())),
                ("examplename", 0u8, Self::str_to_other_tokens("Example", SourceSpan::default())),
                ("ackname", 0u8, Self::str_to_other_tokens("Acknowledgments", SourceSpan::default())),
                ("algorithmicrequire", 0u8, Self::str_to_other_tokens("Require:", SourceSpan::default())),
                ("algorithmicensure", 0u8, Self::str_to_other_tokens("Ensure:", SourceSpan::default())),
                ("algorithmicinput", 0u8, Self::str_to_other_tokens("Input:", SourceSpan::default())),
                ("algorithmicoutput", 0u8, Self::str_to_other_tokens("Output:", SourceSpan::default())),
                ("algorithmicdo", 0u8, Self::str_to_other_tokens("do", SourceSpan::default())),
                ("algorithmicthen", 0u8, Self::str_to_other_tokens("then", SourceSpan::default())),
                ("algorithmicelse", 0u8, Self::str_to_other_tokens("else", SourceSpan::default())),
                ("algorithmicif", 0u8, Self::str_to_other_tokens("if", SourceSpan::default())),
                ("algorithmicfor", 0u8, Self::str_to_other_tokens("for", SourceSpan::default())),
                ("algorithmicforall", 0u8, Self::str_to_other_tokens("for all", SourceSpan::default())),
                ("algorithmicwhile", 0u8, Self::str_to_other_tokens("while", SourceSpan::default())),
                ("algorithmicrepeat", 0u8, Self::str_to_other_tokens("repeat", SourceSpan::default())),
                ("algorithmicuntil", 0u8, Self::str_to_other_tokens("until", SourceSpan::default())),
                ("algorithmicreturn", 0u8, Self::str_to_other_tokens("return", SourceSpan::default())),
                ("algorithmicend", 0u8, Self::str_to_other_tokens("end", SourceSpan::default())),
                ("captionsenglish", 0u8, Vec::new()),
                ("natexlab", 1u8, vec![Token::new(TokenKind::ParamSlot(1), SourceSpan::default())]),
                ("showarticletitle", 1u8, vec![Token::new(TokenKind::ParamSlot(1), SourceSpan::default())]),
                (
                    "MR",
                    1u8,
                    {
                        let mut v = Self::str_to_other_tokens("MR ", SourceSpan::default());
                        v.push(Token::new(TokenKind::ParamSlot(1), SourceSpan::default()));
                        v
                    },
                ),
                ("aplett", 0u8, Self::str_to_other_tokens("Astrophys. Lett.", SourceSpan::default())),
                ("apspr", 0u8, Self::str_to_other_tokens("Astrophys. Space Phys. Res.", SourceSpan::default())),
                ("bain", 0u8, Self::str_to_other_tokens("Bull. Astron. Inst. Netherlands", SourceSpan::default())),
                ("fcp", 0u8, Self::str_to_other_tokens("Fund. Cosmic Phys.", SourceSpan::default())),
                ("gca", 0u8, Self::str_to_other_tokens("Geochim. Cosmochim. Acta", SourceSpan::default())),
                ("grl", 0u8, Self::str_to_other_tokens("Geophys. Res. Lett.", SourceSpan::default())),
                ("jcp", 0u8, Self::str_to_other_tokens("J. Chem. Phys.", SourceSpan::default())),
                ("jgr", 0u8, Self::str_to_other_tokens("J. Geophys. Res.", SourceSpan::default())),
                ("jqsrt", 0u8, Self::str_to_other_tokens("JQSRT", SourceSpan::default())),
                ("memsai", 0u8, Self::str_to_other_tokens("Mem. Soc. Astron. Italiana", SourceSpan::default())),
                ("nphysa", 0u8, Self::str_to_other_tokens("Nucl. Phys. A", SourceSpan::default())),
                ("physscr", 0u8, Self::str_to_other_tokens("Phys. Scr", SourceSpan::default())),
                ("planss", 0u8, Self::str_to_other_tokens("Planet. Space Sci.", SourceSpan::default())),
                ("procspie", 0u8, Self::str_to_other_tokens("Proc. SPIE", SourceSpan::default())),
                ("sovast", 0u8, Self::str_to_other_tokens("Soviet Ast.", SourceSpan::default())),
                ("jcap", 0u8, Self::str_to_other_tokens("JCAP", SourceSpan::default())),
                ("nar", 0u8, Self::str_to_other_tokens("New A Rev.", SourceSpan::default())),
                ("icarus", 0u8, Self::str_to_other_tokens("Icarus", SourceSpan::default())),
                ("actaa", 0u8, Self::str_to_other_tokens("Acta Astron.", SourceSpan::default())),
                ("rmxaa", 0u8, Self::str_to_other_tokens("Rev. Mexicana Astron. Astrofis.", SourceSpan::default())),
                ("psj", 0u8, Self::str_to_other_tokens("Planet. Sci. J.", SourceSpan::default())),
            ] {
                let id = self.interner.intern(mname);
                if matches!(self.eqtb.cs(id), CsBinding::Undefined) {
                    let mid = self.macros.alloc(MacroDef {
                        name: id,
                        param_count: pcount,
                        prefix_tokens: Vec::new(),
                        param_delimiters: vec![Vec::new(); pcount as usize],
                        optional_default: None,
                        long: true,
                        outer: false,
                        protected: false,
                        body: mbody,
                    });
                    self.eqtb.set_cs(id, CsBinding::Macro(mid), true);
                }
            }

            // Bind pure math symbols (`fontmath.ltx`, `amsmath.sty`, `amssymb.sty`) and native math
            // commands in Eqtb when not already bound by a loaded `.rtexfmt`, so moving arguments
            // (`\section{$\alpha$}`, `\author{A$^\dagger$}`, `\footnote{$x \in X$}`) and `\let`
            // aliases (`\let\eps\varepsilon`) never fail with `Undefined control sequence`.
            for &(sname, mc) in crate::math_symbols::MATH_SYMBOLS
                .iter()
                .chain(crate::math_symbols::AMS_MATH_SYMBOLS.iter())
            {
                if matches!(sname, "colon" | "hbar" | "not" | "square") {
                    continue;
                }
                let id = self.interner.intern(sname);
                if matches!(self.eqtb.cs(id), CsBinding::Undefined) {
                    self.eqtb.set_cs(id, CsBinding::MathCharDef(mc), true);
                }
            }
            for &mname in NATIVE_MATH_NAMES {
                let id = self.interner.intern(mname);
                if matches!(self.eqtb.cs(id), CsBinding::Undefined) {
                    self.eqtb.set_cs(
                        id,
                        CsBinding::Primitive(PrimId::NativeMathCmd as u16),
                        true,
                    );
                }
            }
            for &(aname, _) in crate::math_symbols::MATH_ACCENTS {
                let id = self.interner.intern(aname);
                if matches!(self.eqtb.cs(id), CsBinding::Undefined) {
                    self.eqtb.set_cs(
                        id,
                        CsBinding::Primitive(PrimId::NativeMathCmd as u16),
                        true,
                    );
                }
            }
            for &(dname, _) in crate::math_symbols::MATH_DELIMITERS {
                let id = self.interner.intern(dname);
                if matches!(self.eqtb.cs(id), CsBinding::Undefined) {
                    self.eqtb.set_cs(
                        id,
                        CsBinding::Primitive(PrimId::NativeMathCmd as u16),
                        true,
                    );
                }
            }

            // Plain TeX / LaTeX preallocated registers, character defs, and group aliases
            for (bname, bval) in [
                ("bgroup", CsBinding::LetChar('{', CatCode::BeginGroup)),
                ("egroup", CsBinding::LetChar('}', CatCode::EndGroup)),
                ("sp", CsBinding::LetChar('^', CatCode::Superscript)),
                ("sb", CsBinding::LetChar('_', CatCode::Subscript)),
                ("endgraf", CsBinding::Primitive(PrimId::Par as u16)),
                ("endline", CsBinding::Primitive(PrimId::Cr as u16)),
                ("do", CsBinding::Primitive(PrimId::Relax as u16)),
                ("active", CsBinding::CharDef(13)),
                ("@ne", CsBinding::CharDef(1)),
                ("tw@", CsBinding::CharDef(2)),
                ("thr@@", CsBinding::CharDef(3)),
                ("sixt@@n", CsBinding::CharDef(16)),
                ("@cclv", CsBinding::CharDef(255)),
                ("@cclvi", CsBinding::MathCharDef(256)),
                ("@m", CsBinding::MathCharDef(1000)),
                ("@M", CsBinding::MathCharDef(10000)),
                ("@MM", CsBinding::MathCharDef(20000)),
                ("footins", CsBinding::CharDef(254)),
                ("topins", CsBinding::CharDef(253)),
                ("voidb@x", CsBinding::CharDef(252)),
                ("strutbox", CsBinding::CharDef(251)),
                ("@tempboxa", CsBinding::CharDef(249)),
                ("rootbox", CsBinding::CharDef(248)),
                ("interfootnotelinepenalty", CsBinding::CountDef(CountReg::LATEX_MISC_COUNT as u16)),
                ("@tempcnta", CsBinding::CountDef(3490)),
                ("@tempcntb", CsBinding::CountDef(3491)),
                ("mscount", CsBinding::CountDef(3492)),
                ("maxdimen", CsBinding::DimenDef(DimenReg::LATEX_MAXDIMEN as u16)),
                ("z@", CsBinding::DimenDef(DimenReg::LATEX_ZERO_DIMEN as u16)),
                ("normallineskiplimit", CsBinding::DimenDef(DimenReg::LATEX_ZERO_DIMEN as u16)),
                ("p@", CsBinding::DimenDef(DimenReg::LATEX_ONE_PT as u16)),
                ("jot", CsBinding::DimenDef(DimenReg::LATEX_JOT as u16)),
                ("arrayrulewidth", CsBinding::DimenDef(DimenReg::LATEX_ARRAYRULEWIDTH as u16)),
                ("colrulewidth", CsBinding::DimenDef(DimenReg::LATEX_ARRAYRULEWIDTH as u16)),
                ("@tempdima", CsBinding::DimenDef(3490)),
                ("@tempdimb", CsBinding::DimenDef(3491)),
                ("@tempdimc", CsBinding::DimenDef(3492)),
                ("epsfxsize", CsBinding::DimenDef(3493)),
                ("epsfysize", CsBinding::DimenDef(3494)),
                ("epsftsize", CsBinding::DimenDef(3495)),
                ("epsfrsize", CsBinding::DimenDef(3496)),
                ("epsfframemargin", CsBinding::DimenDef(3497)),
                ("epsfframethickness", CsBinding::DimenDef(3498)),
                ("FBwidth", CsBinding::DimenDef(DimenReg::HSIZE as u16)),
                ("z@skip", CsBinding::SkipDef(SkipReg::LATEX_ZERO_SKIP as u16)),
                ("smallskipamount", CsBinding::SkipDef(SkipReg::LATEX_SMALLSKIP_AMOUNT as u16)),
                ("medskipamount", CsBinding::SkipDef(SkipReg::LATEX_MEDSKIP_AMOUNT as u16)),
                ("bigskipamount", CsBinding::SkipDef(SkipReg::LATEX_BIGSKIP_AMOUNT as u16)),
                ("normalbaselineskip", CsBinding::SkipDef(SkipReg::BASELINESKIP as u16)),
                ("normallineskip", CsBinding::SkipDef(SkipReg::LINESKIP as u16)),
                ("hideskip", CsBinding::SkipDef(SkipReg::LATEX_MISC_SKIP as u16)),
                ("@tempskipa", CsBinding::SkipDef(3490)),
                ("@tempskipb", CsBinding::SkipDef(3491)),
                ("@temptokena", CsBinding::ToksDef(3490)),
                ("headline", CsBinding::ToksDef(3491)),
                ("footline", CsBinding::ToksDef(3492)),
                ("mathalpha", CsBinding::CharDef(7)),
                ("reset@font", CsBinding::Primitive(PrimId::SwitchRm as u16)),
                ("fnmsep", CsBinding::LetChar(',', CatCode::Other)),
                ("headrulewidth", CsBinding::DimenDef(DimenReg::LATEX_ARRAYRULEWIDTH as u16)),
                ("footrulewidth", CsBinding::DimenDef(DimenReg::LATEX_ZERO_DIMEN as u16)),
                ("pgfplotbarwidth", CsBinding::DimenDef(DimenReg::LATEX_JOT as u16)),
                ("ifbtasfinal", CsBinding::Primitive(PrimId::IfTrue as u16)),
            ] {
                let id = self.interner.intern(bname);
                if matches!(self.eqtb.cs(id), CsBinding::Undefined) {
                    self.eqtb.set_cs(id, bval, true);
                }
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

    /// pdfTeX's `scan_pdf_ext_toks`: an expanded general text.
    fn scan_pdf_ext_toks(&mut self) -> String {
        let raw = self.read_general_box_group();
        let exp = self.expand_token_vec(raw);
        self.tokens_to_write_string(&exp)
    }

    /// A pdfTeX rule specification `[width d] [height d] [depth d]`.
    fn scan_pdf_rule_spec(&mut self) {
        while self.try_consume_keyword("width")
            || self.try_consume_keyword("height")
            || self.try_consume_keyword("depth")
        {
            let _ = self.read_stream_dimen();
        }
    }

    /// pdfTeX `extension` commands (pdftex.web §1524 ff.), by name. Ferritex writes its own
    /// PDF objects, so the ones that would add raw PDF objects only consume their syntax.
    fn pdf_extension(&mut self, name: &str) {
        match name {
            "pdfglyphtounicode" => {
                let glyph = self.scan_pdf_ext_toks();
                let uni = self.scan_pdf_ext_toks();
                self.glyph_to_unicode.insert(glyph, uni);
            }
            "pdfsetrandomseed" => {
                let seed = self.read_integer();
                self.rng().init(seed);
            }
            "setlanguage" | "pdfsnapycomp" | "pdfrefobj" => {
                let _ = self.read_integer();
            }
            "pdfsnapy" => {
                let _ = self.read_stream_glue();
            }
            "pdfnobuiltintounicode" => {
                let _ = self.read_font_ident();
            }
            "pdfspacefont" => {
                self.consume_optional_equals();
                let _ = self.read_font_ident();
            }
            "pdffontattr" | "pdfincludechars" => {
                let _ = self.read_font_ident();
                let _ = self.scan_pdf_ext_toks();
            }
            "pdfannot" => {
                if self.try_consume_keyword("reserveobjnum") {
                    return;
                }
                if self.try_consume_keyword("useobjnum") {
                    let _ = self.read_integer();
                }
                self.scan_pdf_rule_spec();
                let _ = self.scan_pdf_ext_toks();
            }
            "pdfobj" => {
                if self.try_consume_keyword("reserveobjnum") {
                    return;
                }
                if self.try_consume_keyword("useobjnum") {
                    let _ = self.read_integer();
                }
                if self.try_consume_keyword("stream") && self.try_consume_keyword("attr") {
                    let _ = self.scan_pdf_ext_toks();
                }
                let _ = self.try_consume_keyword("file");
                let _ = self.scan_pdf_ext_toks();
            }
            "pdfxform" => {
                if self.try_consume_keyword("attr") {
                    let _ = self.scan_pdf_ext_toks();
                }
                if self.try_consume_keyword("resources") {
                    let _ = self.scan_pdf_ext_toks();
                }
                let _ = self.read_integer();
            }
            "pdfrefxform" => {
                self.scan_pdf_rule_spec();
                let _ = self.read_integer();
            }
            "pdfstartthread" | "pdfthread" => {
                self.scan_pdf_rule_spec();
                if self.try_consume_keyword("attr") {
                    let _ = self.scan_pdf_ext_toks();
                }
                if self.try_consume_keyword("num") {
                    let _ = self.read_integer();
                } else if self.try_consume_keyword("name") {
                    let _ = self.scan_pdf_ext_toks();
                }
            }
            // \pdffakespace, \pdfinterwordspaceon/off, \pdfrunninglinkon/off,
            // \pdfsnaprefpoint: whatsits without arguments that do not change the layout.
            _ => {}
        }
    }

    /// pdfTeX `convert` commands (§494–§498), as the text they expand to.
    fn pdf_convert(&mut self, name: &str, span: SourceSpan) -> String {
        match name {
            "pdfuniformdeviate" => {
                let n = self.read_integer();
                self.rng().unif_rand(n).to_string()
            }
            "pdfnormaldeviate" => self.rng().norm_rand().to_string(),
            "leftmarginkern" | "rightmarginkern" | "pdfinsertht" => {
                let _ = self.read_integer();
                "0.0pt".to_string()
            }
            "pdffontname" => {
                let fk = self.read_font_ident();
                format!("F{}", fk.tfm_id + 1)
            }
            "pdffontobjnum" => {
                let _ = self.read_font_ident();
                "0".to_string()
            }
            "pdffontsize" => {
                let fk = self.read_font_ident();
                format!("{}", fk.size_sp)
            }
            "pdflastmatch" => {
                let _ = self.read_integer();
                "-1->".to_string()
            }
            "pdfmatch" => {
                let _ = self.try_consume_keyword("icase");
                if self.try_consume_keyword("subcount") {
                    let _ = self.read_integer();
                }
                let _ = self.scan_pdf_ext_toks();
                let _ = self.scan_pdf_ext_toks();
                self.report(
                    Severity::Warning,
                    span,
                    "\\pdfmatch (regular expressions) is not supported; it gives -1".to_string(),
                );
                "-1".to_string()
            }
            "pdfpageref" => {
                let _ = self.read_integer();
                "0".to_string()
            }
            "pdfxformname" => {
                let n = self.read_integer();
                format!("Fm{n}")
            }
            "pdfximagebbox" => {
                let _ = self.read_integer();
                let _ = self.read_integer();
                "0.0pt".to_string()
            }
            _ => String::new(),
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
    fn close_group(&mut self) {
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

    /// Set the capacity limits and budgets of this run (TeX Live's defaults otherwise). Call it
    /// on the thread that will drive the VM: the native stack guard is measured from here.
    pub fn set_limits(&mut self, limits: ResourceLimits) {
        self.guard.limits = limits;
        self.guard.stack_base = crate::limits::stack_address();
        self.eqtb.save_size = limits.save_size;
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.guard.deadline = limits.max_millis.map(|ms| {
                std::time::Instant::now() + std::time::Duration::from_millis(ms)
            });
        }
    }

    pub fn limits(&self) -> &ResourceLimits {
        &self.guard.limits
    }

    /// Why the run stopped early (capacity exceeded or budget used up), if it did.
    pub fn run_stop(&self) -> Option<&RunStop> {
        self.guard.stop.as_ref()
    }

    /// tex.web §94 `overflow`: "TeX capacity exceeded, sorry [<what>=<size>]". This is a fatal
    /// error: the VM reads no more input, so every caller unwinds and the engine finishes with
    /// what it has.
    fn overflow(&mut self, what: &'static str, size: usize) {
        if self.guard.stop.is_some() {
            return;
        }
        let span = self.current_error_span();
        self.report(
            Severity::Error,
            span,
            format!("TeX capacity exceeded, sorry [{what}={size}]"),
        );
        self.stop_run(RunStop::Capacity(what, size));
    }

    /// Report a capacity overflow detected by the layout engine and stop the run.
    pub fn capacity_exceeded(&mut self, what: &'static str, size: usize) {
        self.overflow(what, size);
    }

    /// Stop the run because a step or time budget ran out.
    fn interrupt(&mut self, why: &'static str) {
        if self.guard.stop.is_some() {
            return;
        }
        let span = self.current_error_span();
        self.report(Severity::Error, span, format!("interrupted: {why}"));
        self.stop_run(RunStop::Interrupted(why));
    }

    fn stop_run(&mut self, stop: RunStop) {
        self.guard.stop = Some(stop);
        // Free the input (it may be what exhausted memory); `next_raw_token` returns `None`
        // from now on.
        self.input_stack.clear();
        self.guard.input_tokens = 0;
    }

    /// Location for an error message: the innermost file being read.
    fn current_error_span(&self) -> SourceSpan {
        for frame in self.input_stack.iter().rev() {
            if let InputFrame::Source { file_id, pos, line, .. } = frame {
                return SourceSpan::new(*file_id, *pos as u32, *pos as u32, *line);
            }
        }
        SourceSpan::new(FileId::MAIN, self.outer_main_offset, self.outer_main_offset, self.outer_main_line)
    }

    /// Count one step of the run (a token list or file pushed onto the input stack) against
    /// the step and time budgets. Returns `false` when the run has been stopped.
    #[inline]
    fn count_step(&mut self) -> bool {
        let g = &mut self.guard;
        g.steps += 1;
        if let Some(max) = g.limits.max_steps {
            if g.steps > max {
                self.interrupt("step limit reached");
                return false;
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        if g.steps & 0x3fff == 0 {
            if let Some(deadline) = g.deadline {
                if std::time::Instant::now() >= deadline {
                    self.interrupt("time limit reached");
                    return false;
                }
            }
        }
        true
    }

    /// Pop the top input frame (TeX's `pop_input` / `end_token_list`), keeping the token count
    /// of the input stack up to date.
    #[inline]
    fn pop_frame(&mut self) -> Option<InputFrame> {
        let mut frame = self.input_stack.pop();
        if let Some(f) = &mut frame {
            self.guard.input_tokens = self.guard.input_tokens.saturating_sub(f.token_len());
            if let InputFrame::Macro { args, .. } = f {
                for mut v in args.drain(..) {
                    if self.token_vec_pool.len() < 256 && v.capacity() <= 4096 {
                        v.clear();
                        self.token_vec_pool.push(v);
                    }
                }
            }
        }
        frame
    }

    /// Pop finished token lists off the top of the input stack ("conserve stack space",
    /// tex.web §325 `back_input`, §390 `macro_call`), so that tail calls such as
    /// `\def\a{\a}\a` run in constant space.
    #[inline]
    fn pop_finished_token_frames(&mut self) {
        while self.input_stack.last().is_some_and(InputFrame::is_finished) {
            self.pop_frame();
        }
    }

    /// Push a token list or file onto the input stack (`push_input`, tex.web §321), enforcing
    /// TeX's `stack_size`, `max_in_open` and (approximately) `main_memory`.
    fn push_frame(&mut self, frame: InputFrame) {
        if self.guard.stop.is_some() || !self.count_step() {
            return;
        }
        self.pop_finished_token_frames();
        if self.input_stack.len() >= self.guard.limits.stack_size {
            self.overflow("input stack size", self.guard.limits.stack_size);
            return;
        }
        match &frame {
            InputFrame::Tokens { .. } | InputFrame::Macro { .. } | InputFrame::Backed { .. } => {
                let n = frame.token_len();
                self.guard.input_tokens += n;
                if self.guard.input_tokens > self.guard.limits.main_memory {
                    // The running count may over-estimate; recount before failing.
                    let exact: usize =
                        self.input_stack.iter().map(InputFrame::token_len).sum::<usize>() + n;
                    self.guard.input_tokens = exact;
                    if exact > self.guard.limits.main_memory {
                        self.overflow("main memory size", self.guard.limits.main_memory);
                        return;
                    }
                }
            }
            InputFrame::Source { .. } => {
                // tex.web §328 `begin_file_reading`: "text input levels".
                let open = self
                    .input_stack
                    .iter()
                    .filter(|f| matches!(f, InputFrame::Source { .. }))
                    .count();
                if open >= self.guard.limits.max_in_open {
                    self.overflow("text input levels", self.guard.limits.max_in_open);
                    return;
                }
            }
        }
        self.input_stack.push(frame);
    }

    fn next_raw_token(&mut self) -> Option<Token> {
        if self.guard.stop.is_some() {
            return None;
        }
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
                if tok.kind == TokenKind::ControlSeq(self.noexpand_marker_cs) {
                    // tex.web §358: the token after a dont_expand marker is delivered as is,
                    // and if it is expandable it means \relax (no_expand_flag) this once.
                    if let Some(t) = top.next_raw_token(&self.eqtb, self.interner, self.par_cs) {
                        self.dont_expand = self.token_is_expandable(t);
                        return Some(t);
                    }
                    continue;
                }
                self.dont_expand = false;
                if self.scan_status.status != ScannerStatus::Normal && self.is_outer_macro(tok) {
                    // §357: an \outer macro where it is not allowed.
                    match self.check_outer_validity(Some(tok), tok.span) {
                        OuterRecovery::Deliver(t) => return Some(t),
                        OuterRecovery::Stop => return None,
                        OuterRecovery::Continue => continue,
                    }
                }
                return Some(tok);
            }
            // e-TeX §362: when a file or `\scantokens` pseudo-file ends, `\everyeof` is
            // inserted first (once), and the file is closed when it is reached again; not
            // after `\endinput` (force_eof).
            if let Some(InputFrame::Source {
                eof_seen,
                snippet: false,
                force_eof,
                ..
            }) = self.input_stack.last_mut()
            {
                if !*eof_seen && !*force_eof {
                    *eof_seen = true;
                    if let Some(eof_toks) = self.eqtb.toks(ToksReg::EVERY_EOF).cloned() {
                        if !eof_toks.is_empty() {
                            self.push_tokens((*eof_toks).clone());
                            continue;
                        }
                    }
                }
            }
            let popped = self.pop_frame();
            if let Some(InputFrame::Source {
                snippet: false,
                file_id,
                pos,
                line,
                ..
            }) = popped
            {
                if self.scan_status.status == ScannerStatus::Normal {
                    continue;
                }
                // §362: check_outer_validity at the end of a file.
                let at = SourceSpan::new(file_id, pos as u32, pos as u32, line);
                match self.check_outer_validity(None, at) {
                    OuterRecovery::Deliver(t) => return Some(t),
                    OuterRecovery::Stop => return None,
                    OuterRecovery::Continue => continue,
                }
            }
        }
    }

    /// Whether `tok` is a control sequence that is an `\outer` macro.
    fn is_outer_macro(&self, tok: Token) -> bool {
        match tok.kind {
            TokenKind::ControlSeq(id) => match self.eqtb.cs(id) {
                CsBinding::Macro(mid) => self.macros.get(mid).outer,
                _ => false,
            },
            _ => false,
        }
    }

    /// tex.web §336 check_outer_validity: a file ended (`outer` is `None`) or an `\outer`
    /// macro turned up while TeX was skipping conditional text, defining a macro, reading
    /// macro arguments or absorbing a token list. The `\outer` macro is backed up and replaced
    /// by a space (§337); recovery tokens are inserted (§339): a frozen `\fi` when skipping, a
    /// `}` for definitions and token lists; a runaway argument ends the macro call.
    fn check_outer_validity(&mut self, outer: Option<Token>, span: SourceSpan) -> OuterRecovery {
        let status = self.scan_status.status;
        if let Some(t) = outer {
            self.back_input(t);
        }
        let after = match outer {
            Some(_) => OuterRecovery::Deliver(Token::new(
                TokenKind::Char {
                    ch: ' ',
                    cat: CatCode::Space,
                },
                span,
            )),
            None => OuterRecovery::Continue,
        };
        let esc = self.escape_prefix_str();
        if status == ScannerStatus::Skipping {
            let (name, unless, line) = self.cond_stack.last().map_or(("if", false, 0), |f| {
                (Self::prim_id_name(f.cur_if), f.unless, f.line)
            });
            let unless = if unless { format!("{esc}unless") } else { String::new() };
            self.report(
                Severity::Error,
                span,
                format!("Incomplete {unless}{esc}{name}; all text was ignored after line {line}"),
            );
            let fi = self.interner.intern(FROZEN_FI);
            self.push_tokens(vec![Token::new(TokenKind::ControlSeq(fi), span)]);
            return after;
        }
        // §338 Tell the user what has run away and try to recover.
        let what = match status {
            ScannerStatus::Defining => "definition",
            ScannerStatus::Matching => "use",
            _ => "text",
        };
        let who = self
            .scan_status
            .warning_index
            .map_or_else(String::new, |id| self.sprint_cs(id));
        let head = if outer.is_some() {
            "Forbidden control sequence found"
        } else {
            "File ended"
        };
        self.report(Severity::Error, span, format!("{head} while scanning {what} of {who}"));
        if status == ScannerStatus::Matching {
            self.scan_status.aborted_call = true;
            return OuterRecovery::Stop;
        }
        let rbrace = Token::new(
            TokenKind::Char {
                ch: '}',
                cat: CatCode::EndGroup,
            },
            span,
        );
        self.back_input(rbrace);
        after
    }

    /// Runs `f` with `scanner_status` set to normal, as TeX does where `\outer` macros are
    /// allowed (`\ifx`, `\ifdefined`, `\noexpand`, `\string`, `\meaning`).
    fn with_normal_scanner<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> T {
        let saved = self.scan_status.status;
        self.scan_status.status = ScannerStatus::Normal;
        let r = f(self);
        self.scan_status.status = saved;
        r
    }

    /// Insert a token list into the input (TeX's `back_list` / `begin_token_list`). Finished
    /// token lists are dropped first (tex.web §325/§390), so tail-recursive macros run in
    /// constant input-stack depth.
    fn push_tokens(&mut self, tokens: Vec<Token>) {
        if !tokens.is_empty() {
            self.push_frame(InputFrame::Tokens { tokens, cursor: 0 });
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

    /// The name TeX prints for a control sequence (`frozen_relax` prints as `relax`,
    /// `frozen_fi` as `fi`).
    fn cs_print_name(&self, id: CsId) -> &str {
        if id == self.frozen_relax_cs {
            return "relax";
        }
        let name = self.interner.resolve(id);
        name.strip_prefix("\x01frozen_").unwrap_or(name)
    }

    /// Whether TeX would expand this token (its command code exceeds max_command, §209):
    /// macros, expandable primitives and undefined control sequences.
    fn token_is_expandable(&mut self, tok: Token) -> bool {
        !matches!(self.exp_class(tok), ExpClass::Unexpandable)
    }

    /// Classifies a token for the expansion loops (see [`ExpClass`]).
    fn exp_class(&mut self, tok: Token) -> ExpClass {
        let id = match tok.kind {
            TokenKind::ControlSeq(id) => id,
            TokenKind::Char {
                ch,
                cat: CatCode::Active,
            } => {
                let aid = self.interner.intern_active(ch);
                // Ferritex keeps undefined active characters as characters.
                if matches!(self.eqtb.cs(aid), CsBinding::Undefined) {
                    return ExpClass::Unexpandable;
                }
                aid
            }
            _ => return ExpClass::Unexpandable,
        };
        match self.eqtb.cs(id) {
            CsBinding::Undefined => ExpClass::Undefined,
            CsBinding::Macro(mid) => {
                if self.macros.get(mid).protected {
                    ExpClass::Protected
                } else {
                    ExpClass::Expandable
                }
            }
            CsBinding::Primitive(p) => match PrimId::from_u16(p) {
                Some(prim @ (PrimId::The | PrimId::Unexpanded | PrimId::Detokenize)) => {
                    ExpClass::The(prim)
                }
                Some(prim) if Self::prim_is_expandable(prim) => ExpClass::Expandable,
                // LaTeX layer: `\ref` expands to its text inside expanded token lists.
                Some(PrimId::Ref | PrimId::EqRef)
                    if self.suppress_protected || !self.hyperref_cfg.enabled =>
                {
                    ExpClass::Expandable
                }
                _ => ExpClass::Unexpandable,
            },
            _ => ExpClass::Unexpandable,
        }
    }

    /// Primitives handled by `expand_token_once` (TeX's command codes above max_command).
    fn prim_is_expandable(prim: PrimId) -> bool {
        matches!(
            prim,
            PrimId::PdfConvert
                | PrimId::PdfPrimitive
                | PrimId::Expandafter
                | PrimId::Noexpand
                | PrimId::Csname
                | PrimId::StringPrim
                | PrimId::Meaning
                | PrimId::RomanNumeral
                | PrimId::Jobname
                | PrimId::EtexRevision
                | PrimId::PdftexRevision
                | PrimId::PdftexBanner
                | PrimId::PdfCreationDate
                | PrimId::Today
                | PrimId::FontName
                | PrimId::The
                | PrimId::Number
                | PrimId::Expanded
                | PrimId::Unexpanded
                | PrimId::Detokenize
                | PrimId::ScanTokens
                | PrimId::EndInput
                | PrimId::PrintCounter
                | PrimId::AtIfUndefined
                | PrimId::EtoolboxExpand
                | PrimId::PdfStrcmp
                | PrimId::PdfMdfiveSum
                | PrimId::PdfFileSize
                | PrimId::PdfFileModDate
                | PrimId::PdfFileDump
                | PrimId::PdfEscapeString
                | PrimId::PdfEscapeName
                | PrimId::PdfEscapeHex
                | PrimId::PdfUnescapeHex
                | PrimId::TopMark
                | PrimId::FirstMark
                | PrimId::BotMark
                | PrimId::TopMarks
                | PrimId::FirstMarks
                | PrimId::BotMarks
                | PrimId::PdfColorstackInit
                | PrimId::Unless
                | PrimId::Or
                | PrimId::Else
                | PrimId::Fi
                | PrimId::Input
        ) || Self::is_if_test(prim)
    }

    /// TeX's `if_test` command: the conditionals proper (`\unless` is not one).
    fn is_if_test(prim: PrimId) -> bool {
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

    /// `expand_token_once` with TeX Live's expansion depth limit (`expand_depth`, checked in
    /// tex.ch's `expand`; pdfTeX §1782 shares the counter with `\numexpr`): recursive expansion
    /// (`\expandafter`, `\number`, `\csname`, conditionals ...) stops with "TeX capacity
    /// exceeded, sorry [expansion depth=10000]" instead of overflowing the native stack.
    #[inline]
    fn expand_token_once(&mut self, tok: Token) -> Result<Vec<Token>, Token> {
        // Fast path: characters other than active ones never expand.
        if let TokenKind::Char { cat, .. } = tok.kind {
            if cat != CatCode::Active {
                return Err(tok);
            }
        }
        if !self.enter_expansion() {
            return Ok(Vec::new());
        }
        let r = self.expand_token_once_unguarded(tok);
        self.leave_expansion();
        r
    }

    /// TeX Live's `incr(expand_depth_count); if expand_depth_count>=expand_depth then
    /// overflow(...)`, plus the native stack guard. Returns `false` when the run stopped.
    #[inline]
    pub(crate) fn enter_expansion(&mut self) -> bool {
        let depth = self.guard.expand_depth;
        if depth + 1 >= self.guard.limits.expand_depth {
            self.overflow("expansion depth", self.guard.limits.expand_depth);
            return false;
        }
        // Shallow nesting cannot exhaust the stack; only look at it once expansion recurses.
        if depth >= 32 && self.guard.native_stack_exhausted() {
            self.overflow("native stack size", self.guard.limits.native_stack_bytes);
            return false;
        }
        self.guard.expand_depth += 1;
        true
    }

    #[inline]
    pub(crate) fn leave_expansion(&mut self) {
        self.guard.expand_depth -= 1;
    }

    /// Single-step expansion (`\expandafter` semantics: expands `tok` at most ONE step).
    /// Mark-and-sweep the macro arena when it has doubled since the last collection: keep
    /// the definitions a control sequence is bound to (now or in a saved outer value) and
    /// renumber. The arena is append-only otherwise, and expl3's boot redefines scratch
    /// macros millions of times (2.8M definitions, 18k reachable, several GB).
    #[inline]
    fn maybe_collect_macros(&mut self) {
        if self.macros.len() < self.macro_gc_at {
            return;
        }
        let n_cs = self.interner.len();
        let mut live = vec![false; self.macros.len()];
        self.eqtb.for_each_macro_id(n_cs, |m| live[m.0 as usize] = true);
        let map = self.macros.compact(&live);
        self.eqtb.remap_macro_ids(n_cs, |m| ferritex_core::eqtb::MacroId(map[m.0 as usize]));
        self.macro_gc_at = (self.macros.len() * 2).max(MACRO_GC_MIN);
    }

    /// Whether `cs` is a native math name bound to a macro the format defined (not the
    /// document); see `NATIVE_MATH_NAMES`.
    fn is_native_math_kernel(&mut self, cs: CsId, mid: ferritex_core::eqtb::MacroId) -> bool {
        if !self.macros.is_from_format(mid) {
            return false;
        }
        let interner = &*self.interner;
        self.native_math_ids
            .get_or_insert_with(|| NATIVE_MATH_NAMES.iter().filter_map(|n| interner.lookup(n)).collect())
            .contains(&cs)
    }

    fn expand_token_once_unguarded(&mut self, tok: Token) -> Result<Vec<Token>, Token> {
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

        self.scan_status.cur_cs = Some(cs_id);
        match self.eqtb.cs(cs_id) {
            CsBinding::Macro(mid) if self.in_math && self.is_native_math_kernel(cs_id, mid) => Err(tok),
            CsBinding::Macro(mid) => {
                let mdef = self.macros.get_arc(mid);
                if mdef.protected && self.suppress_protected {
                    return Err(tok);
                }
                Ok(self.instantiate_macro(&mdef, cs_id, tok.span))
            }
            CsBinding::LetChar(ch, cat) => Err(Token::new(TokenKind::Char { ch, cat }, tok.span)),
            CsBinding::Primitive(p) => match PrimId::from_u16(p) {
                Some(PrimId::PdfConvert) => {
                    let name = prim_name(p).unwrap_or("");
                    let text = self.pdf_convert(name, tok.span);
                    Ok(Self::str_to_other_tokens(&text, tok.span))
                }
                Some(PrimId::PrintCounter) => {
                    let kind = prim_name(p).unwrap_or("arabic");
                    let cname = self.read_braced_or_word_text();
                    let val = self.read_latex_counter_value(cname.trim());
                    let text = Self::format_counter_style(kind, val);
                    Ok(Self::str_to_other_tokens(&text, tok.span))
                }
                Some(PrimId::AtIfUndefined) => {
                    let cname = self.read_braced_or_word_text();
                    let true_toks = self.read_macro_arg();
                    let false_toks = self.read_macro_arg();
                    let is_undef = match self.interner.lookup(cname.trim()) {
                        None => true,
                        Some(cid) => match self.eqtb.cs(cid) {
                            CsBinding::Undefined => true,
                            CsBinding::Primitive(pv) => PrimId::from_u16(pv) == Some(PrimId::Relax),
                            _ => false,
                        },
                    };
                    Ok(if is_undef { true_toks } else { false_toks })
                }
                Some(PrimId::EtoolboxExpand) => Ok(self.eval_etoolbox_expand(cs_id, tok.span)),
                Some(PrimId::PdfPrimitive) => {
                    // pdftex.web §1767: the primitive meaning of the next control sequence,
                    // even if it has been redefined.
                    let Some(next) = self.next_raw_token() else {
                        return Ok(Vec::new());
                    };
                    let TokenKind::ControlSeq(id) = next.kind else {
                        return Ok(vec![next]);
                    };
                    let name = self.interner.resolve(id).to_string();
                    let found = CORE_PRIMS
                        .iter()
                        .zip(prim_values())
                        .find(|((n, _), _)| *n == name)
                        .map(|(_, &v)| v);
                    match found {
                        Some(v) => {
                            let frozen = self.interner.intern(&format!("\x01primitive:{name}"));
                            self.eqtb.set_cs(frozen, CsBinding::Primitive(v), true);
                            Ok(vec![Token::new(TokenKind::ControlSeq(frozen), next.span)])
                        }
                        None => Ok(vec![next]),
                    }
                }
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
                    let Some(target) = self.with_normal_scanner(|vm| vm.next_raw_token()) else {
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
                    let Some(target) = self.with_normal_scanner(|vm| vm.next_raw_token()) else {
                        return Ok(Vec::new());
                    };
                    Ok(self.stringify_token(target, tok.span))
                }
                Some(PrimId::Meaning) => {
                    let Some(target) = self.with_normal_scanner(|vm| vm.next_raw_token()) else {
                        return Ok(Vec::new());
                    };
                    // A \noexpand'ed expandable token means \relax (tex.web §358, §296).
                    let s = if self.dont_expand {
                        format!("{}relax", self.escape_prefix_str())
                    } else {
                        self.format_meaning(target)
                    };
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
                // pdfTeX: \expanded is scan_toks(false, true); the result is inserted.
                Some(PrimId::Expanded) => Ok(self.scan_toks_expanded()),
                // e-TeX: outside \edef and friends, \unexpanded and \detokenize just insert
                // their token list (ins_the_toks, tex.web §478); it is read again normally.
                Some(prim @ (PrimId::Unexpanded | PrimId::Detokenize)) => {
                    Ok(self.the_like_toks(prim, tok.span))
                }
                Some(PrimId::ScanTokens) => {
                    let raw = self.scan_general_text();
                    let txt = self.tokens_to_serialized_tex(&raw);
                    self.push_frame(InputFrame::from_scantokens(
                        Arc::from(txt.as_bytes()),
                        tok.span.line.max(1),
                    ));
                    Ok(Vec::new())
                }
                Some(PrimId::EndInput) => {
                    // tex.web §1336/§362: force_eof for the innermost file; the rest of its
                    // current line is still read.
                    for frame in self.input_stack.iter_mut().rev() {
                        if frame.force_eof() {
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
                    // e-TeX §1765: negate the boolean conditional that follows.
                    let Some(next_tok) = self.next_raw_token() else {
                        return Ok(Vec::new());
                    };
                    match self.token_prim(next_tok) {
                        Some(cond) if Self::is_if_test(cond) && cond != PrimId::IfCase => {
                            self.conditional(cond, true, next_tok.span);
                        }
                        _ => {
                            let esc = self.escape_prefix_str();
                            let what = self.format_meaning(next_tok);
                            self.report(
                                Severity::Error,
                                next_tok.span,
                                format!("You can't use `{esc}unless' before `{what}'"),
                            );
                            self.back_input(next_tok);
                        }
                    }
                    Ok(Vec::new())
                }
                Some(cond) if Self::is_if_test(cond) => {
                    self.conditional(cond, false, tok.span);
                    Ok(Vec::new())
                }
                Some(PrimId::Fi) => {
                    self.fi_or_else(FI_CODE, tok);
                    Ok(Vec::new())
                }
                Some(PrimId::Else) => {
                    self.fi_or_else(ELSE_CODE, tok);
                    Ok(Vec::new())
                }
                Some(PrimId::Or) => {
                    self.fi_or_else(OR_CODE, tok);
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
                        self.push_frame(InputFrame::from_source(fid, bytes, 0, 1));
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

    /// Pull next fully expanded non-expandable token (TeX's get_x_token, §380). After a
    /// `\noexpand`ed expandable token `self.dont_expand` is set: it then means `\relax`.
    fn next_expanded_token(&mut self) -> Option<Token> {
        // No cap on the number of expansions in a row: TeX has none (`\def\a{\a}\a` loops
        // forever in constant space). Runaway input ends at TeX's capacity limits or the
        // run's step/time budget (`ResourceLimits`).
        loop {
            let tok = self.next_raw_token()?;
            if self.dont_expand {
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
                | "mathtools"
                | "bm"
                | "bbm"
                | "dsfont"
                | "mathrsfs"
                | "rsfso"
                | "latexsym"
                | "booktabs"
                | "multirow"
                | "array"
                | "tabularx"
                | "longtable"
                | "makecell"
                | "colortbl"
                | "dcolumn"
                | "threeparttable"
                | "graphicx"
                | "graphics"
                | "epsfig"
                | "epstopdf"
                | "xcolor"
                | "color"
                | "hyperref"
                | "cleveref"
                | "url"
                | "cite"
                | "natbib"
                | "geometry"
                | "fullpage"
                | "microtype"
                | "times"
                | "mathptmx"
                | "newtxtext"
                | "newtxmath"
                | "ptm"
                | "helvet"
                | "courier"
                | "palatino"
                | "mathpazo"
                | "siunitx"
                | "units"
                | "nicefrac"
                | "xfrac"
                | "algorithm"
                | "algorithmic"
                | "algpseudocode"
                | "algorithmicx"
                | "algorithm2e"
                | "listings"
                | "tikz"
                | "pgfplots"
                | "physics"
                | "braket"
                | "inputenc"
                | "fontenc"
                | "textcomp"
                | "babel"
                | "lmodern"
                | "verbatim"
                | "fancyvrb"
                | "comment"
                | "caption"
                | "subcaption"
                | "subfigure"
                | "subfig"
                | "float"
                | "placeins"
                | "afterpage"
                | "rotating"
                | "pdflscape"
                | "enumitem"
                | "enumerate"
                | "xspace"
                | "setspace"
                | "ulem"
                | "soul"
                | "authblk"
                | "ifpdf"
                | "ifxetex"
                | "ifluatex"
                | "ifthen"
                | "etoolbox"
                | "xparse"
                | "calc"
                | "balance"
                | "flushend"
                | "dblfloatfix"
                | "stfloats"
                | "fixltx2e"
                | "footmisc"
                | "footnote"
                | "wrapfig"
                | "multicol"
                | "todonotes"
                | "lipsum"
                | "amscd"
                | "lineno"
                | "paralist"
                | "adjustbox"
                | "stmaryrd"
                | "spconf"
                | "appendix"
                | "gensymb"
                | "amstext"
                | "amsbsy"
                | "framed"
                | "csquotes"
                | "cancel"
                | "slashed"
                | "pdfpages"
                | "pifont"
                | "hhline"
                | "txfonts"
                | "pxfonts"
                | "blindtext"
                | "makeidx"
                | "upgreek"
                | "lscape"
                | "cases"
                | "indentfirst"
                | "bbold"
                | "epsf"
                | "psfrag"
                | "relsize"
                | "wasysym"
                | "arydshln"
                | "tikz-cd"
                | "fix-cm"
                | "titlesec"
                | "pgf"
                | "ragged2e"
                | "mathabx"
                | "euscript"
                | "acronym"
                | "glossaries"
                | "import"
                | "sidecap"
                | "overpic"
                | "thm-restate"
                | "thmtools"
                | "empheq"
                | "breqn"
                | "filecontents"
                | "CJK"
                | "CJKutf8"
                | "xy"
                | "jmlr2e"
                | "jcappub"
                | "jheppub"
                | "biblatex"
                | "doi"
                | "orcidlink"
                | "eucal"
                | "amsopn"
                | "mdframed"
                | "tabu"
                | "floatrow"
                | "breakurl"
                | "commath"
                | "changepage"
                | "tablefootnote"
                | "parskip"
                | "ae"
                | "aecompl"
                | "grffile"
                | "accents"
                | "pbox"
                | "hyphenat"
                | "etex"
                | "esint"
                | "tcolorbox"
                | "diagbox"
                | "slashbox"
                | "pdfsync"
                | "arxiv"
                | "amsxtra"
                | "tocbibind"
                | "standalone"
                | "pgfplotstable"
                | "extarrows"
                | "theorem"
                | "xifthen"
                | "twoopt"
                | "nth"
                | "chngcntr"
                | "capt-of"
                | "xypic"
                | "fancybox"
                | "ntheorem"
                | "tabulary"
                | "scalerel"
                | "stackengine"
                | "alltt"
                | "cuted"
                | "esvect"
                | "centernot"
                | "pstricks"
                | "mwe"
                | "iopams"
                | "sectsty"
                | "varwidth"
                | "boxedminipage"
                | "amsrefs"
                | "subfiles"
                | "bookmark"
                | "fontawesome"
                | "fontawesome5"
                | "marginnote"
                | "silence"
                | "faktor"
                | "mathdots"
                | "boldline"
                | "fixme"
                | "endnotes"
                | "textpos"
                | "soulutf8"
                | "subdepth"
                | "cmap"
                | "mciteplus"
                | "aas_macros"
                | "deluxetable"
                | "everypage"
                | "delarray"
                | "mdwlist"
                | "crop"
                | "supertabular"
                | "MnSymbol"
                | "algcompatible"
                | "dirtytalk"
                | "eufrak"
                | "nameref"
                | "marvosym"
                | "eqparbox"
                | "mdwtab"
                | "nccmath"
                | "textgreek"
                | "pict2e"
                | "babelbib"
                | "epic"
                | "time"
                | "bbding"
                | "tikz-3dplot"
                | "mathpartir"
                | "environ"
                | "mathalfa"
                | "bytefield"
                | "savesym"
                | "perpage"
        ) || [
            "neurips", "nips", "icml", "iclr", "cvpr", "iccv", "eccv", "wacv", "acl", "emnlp",
            "naacl", "eacl", "coling", "aaai", "ijcai", "aistats",
        ]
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
        if self.guard.stop.is_some() {
            // After a fatal error TeX says nothing more (tex.web §93 `succumb`); code that
            // is unwinding may still notice "missing" input.
            return;
        }
        let message = message.into();
        if self.diagnostics.len() >= 4_096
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
            return Some(self.sprint_cs(id));
        }
        None
    }

    /// tex.web §263 sprint_cs: a control sequence's name with the escape character; the
    /// empty name (null_cs) prints as `\csname\endcsname`.
    fn sprint_cs(&self, id: CsId) -> String {
        let esc = self.escape_prefix_str();
        let name = self.cs_print_name(id);
        if name.is_empty() {
            format!("{esc}csname{esc}endcsname")
        } else {
            format!("{esc}{name}")
        }
    }

    fn stringify_token(&self, tok: Token, span: SourceSpan) -> Vec<Token> {
        match tok.kind {
            TokenKind::ControlSeq(id) => {
                if let Some(active_ch) = self.interner.resolve_active_char(id) {
                    return Self::str_to_other_tokens(&active_ch.to_string(), span);
                }
                Self::str_to_other_tokens(&self.sprint_cs(id), span)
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
        // Registers print as `\count23`; internal parameters print their own name (tex.web
        // §237 print_param, §247, §224). Register slots are mapped by `eqtb::reg_slot`.
        let reg_meaning = |kind: &str, table: &[(&'static str, usize)], v: u16| -> String {
            match slot_reg(v as usize) {
                Some(n) => format!("{esc}{kind}{n}"),
                None => match table.iter().find(|&&(_, reg)| reg == v as usize) {
                    Some(&(name, _)) => format!("{esc}{name}"),
                    None => format!("{esc}{kind}{v}"),
                },
            }
        };
        match self.eqtb.cs(id) {
            CsBinding::Undefined => String::from("undefined"),
            CsBinding::LetChar(ch, cat) => Self::format_char_meaning(ch, cat),
            CsBinding::Primitive(v) if PrimId::from_u16(v) == Some(PrimId::NullFont) => {
                String::from("select font nullfont")
            }
            CsBinding::Primitive(v) => {
                let mut s = match prim_name(v) {
                    Some(name) => format!("{esc}{name}"),
                    None => format!("{esc}{}", self.interner.resolve(id)),
                };
                // tex.web §296: a mark primitive also shows the current mark text.
                if matches!(
                    PrimId::from_u16(v),
                    Some(PrimId::TopMark | PrimId::FirstMark | PrimId::BotMark)
                ) {
                    s.push(':');
                    let mark = self.marks_store.get(&0).cloned().unwrap_or_default();
                    s.push_str(&self.tokens_to_serialized_tex(&mark));
                }
                s
            }
            CsBinding::CharDef(v) => format!("{esc}char\"{v:X}"),
            CsBinding::MathCharDef(v) => format!("{esc}mathchar\"{v:X}"),
            CsBinding::CountDef(v) => reg_meaning("count", COUNT_PARAMS, v),
            CsBinding::DimenDef(v) => reg_meaning("dimen", DIMEN_PARAMS, v),
            CsBinding::SkipDef(v) => reg_meaning("skip", SKIP_PARAMS, v),
            CsBinding::MuskipDef(v) => reg_meaning("muskip", MUSKIP_PARAMS, v),
            CsBinding::ToksDef(v) => reg_meaning("toks", TOKS_PARAMS, v),
            CsBinding::FontDef(slot) => {
                // tex.web §1261: "select font <name>[ at <size>pt]".
                let fk = self.fonts.slot_font_key(slot);
                let mut s = format!("select font {}", self.fonts.slot_tfm_name(slot));
                let ds = self.fonts.tfm_for_key(fk).design_size();
                if fk.size_sp.sp() > 0 && fk.size_sp != ds {
                    s.push_str(" at ");
                    ferritex_core::scaled::print_scaled(&mut s, fk.size_sp.sp());
                    s.push_str("pt");
                }
                s
            }
            CsBinding::Macro(mid) => {
                let mdef = self.macros.get(mid).clone();
                // tex.web §1295 / e-TeX: `\protected\long\outer macro:`.
                let mut out = String::new();
                if mdef.protected {
                    out.push_str(&esc);
                    out.push_str("protected");
                }
                if mdef.long {
                    out.push_str(&esc);
                    out.push_str("long");
                }
                if mdef.outer {
                    out.push_str(&esc);
                    out.push_str("outer");
                }
                if mdef.protected || mdef.long || mdef.outer {
                    out.push(' ');
                }
                out.push_str("macro:");
                out.push_str(&self.macro_text(&mdef));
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
                    // tex.web §262 print_cs.
                    if let Some(ac) = self.interner.resolve_active_char(id) {
                        out.push(ac);
                    } else {
                        let name = self.cs_print_name(id);
                        out.push_str(&esc);
                        if name.is_empty() {
                            out.push_str("csname");
                            out.push_str(&esc);
                            out.push_str("endcsname");
                        } else {
                            out.push_str(name);
                        }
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

    /// scan_toks(false, true) followed by token_show (`\message`, `\special`, pdfTeX's
    /// string primitives): the closing brace is found during expansion.
    fn read_expanded_general_string(&mut self) -> String {
        let exp = self.scan_toks_expanded();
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

    /// Where diagnostic output goes (tex.web §245 begin_diagnostic): the log, and the
    /// terminal too when `\tracingonline` is positive.
    fn diagnostic_selector(&self) -> Selector {
        if self.eqtb.count(CountReg::TRACING_ONLINE) > 0 {
            Selector::TermAndLog
        } else {
            Selector::LogOnly
        }
    }

    /// Expand a macro call: read the arguments and push the replacement text as a frame that
    /// is read in place (tex.web §389 macro_call). Returns no tokens (the frame is pushed);
    /// callers push the result as usual.
    fn instantiate_macro(&mut self, mdef: &Arc<MacroDef>, called: CsId, call_span: SourceSpan) -> Vec<Token> {
        let tracing = self.eqtb.count(CountReg::TRACING_MACROS) > 0;
        if tracing {
            // tex.web §401 Show the text of the macro being expanded.
            let sel = self.diagnostic_selector();
            let mut text = self.tokens_to_serialized_tex(&[Token::new(
                TokenKind::ControlSeq(called),
                call_span,
            )]);
            text.push_str(&self.macro_text(mdef));
            self.transcript.print_ln(sel);
            self.transcript.print(sel, &text);
            self.transcript.print_nl(sel, "");
        }
        let Some(args) = self.read_macro_args(mdef, called) else {
            return Vec::new();
        };
        if tracing {
            // §400: `#k<-argument`, at most 1000 characters of it.
            let sel = self.diagnostic_selector();
            for (k, arg) in args.iter().enumerate() {
                let mut shown = self.tokens_to_serialized_tex(arg);
                if shown.chars().count() > 1000 {
                    shown = shown.chars().take(1000).collect::<String>();
                    shown.push_str(&self.escape_prefix_str());
                    shown.push_str("ETC.");
                }
                self.transcript.print_nl(sel, &format!("#{}<-{shown}", k + 1));
                self.transcript.print_nl(sel, "");
            }
        }

        if !mdef.body.is_empty() {
            self.push_frame(InputFrame::Macro {
                def: Arc::clone(mdef),
                args,
                pos: 0,
                in_arg: None,
                span: call_span,
            });
        }
        Vec::new()
    }

    /// A macro's parameter text and body as `\meaning` shows them after `macro:` (§294).
    fn macro_text(&self, mdef: &MacroDef) -> String {
        let mut out = String::new();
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

    /// Reads the arguments of a macro call (tex.web §389 macro_call) with scanner_status =
    /// matching; `None` when a runaway argument ended the call (§339, §396).
    fn read_macro_args(&mut self, mdef: &MacroDef, called: CsId) -> Option<Vec<Vec<Token>>> {
        let saved = self.scan_status;
        self.scan_status.status = ScannerStatus::Matching;
        self.scan_status.warning_index = Some(called);
        self.scan_status.aborted_call = false;
        let args = self.read_macro_args_inner(mdef);
        let aborted = self.scan_status.aborted_call;
        self.scan_status.status = saved.status;
        self.scan_status.warning_index = saved.warning_index;
        self.scan_status.aborted_call = saved.aborted_call;
        (!aborted).then_some(args)
    }

    fn read_macro_args_inner(&mut self, mdef: &MacroDef) -> Vec<Vec<Token>> {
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
                if self.scan_status.aborted_call {
                    break;
                }
            }
        }
        args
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
    /// After an explicit `{` only explicit braces count, as in TeX's token lists (§473);
    /// a group opened by `\bgroup` is closed by the matching `\egroup` (box bodies).
    fn read_general_box_group(&mut self) -> Vec<Token> {
        while let Some(tok) = self.next_expanded_token() {
            match tok.kind {
                TokenKind::Char {
                    cat: CatCode::Space,
                    ..
                } => continue,
                TokenKind::Char {
                    cat: CatCode::BeginGroup,
                    ..
                } => return self.read_balanced_group_already_opened(),
                _ if self.is_begin_group_token(&tok) => {
                    return self.read_balanced_group_already_opened_general();
                }
                _ => return vec![tok],
            }
        }
        Vec::new()
    }

    /// An empty token vector, reused from a finished frame when one is available.
    #[inline]
    fn pooled_token_vec(&mut self) -> Vec<Token> {
        self.token_vec_pool.pop().unwrap_or_default()
    }

    fn read_balanced_group_already_opened(&mut self) -> Vec<Token> {
        let mut out = self.pooled_token_vec();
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

    /// Expands a token list the way TeX expands the text of a `\write` (tex.web §1371
    /// write_out): `{`-less list + `}` + end_write sentinel is inserted and read with
    /// scan_toks(false, true), so look-ahead (a number after `\the\count1`) stops at the
    /// list's end instead of reading on into the surrounding input. Tokens left before the
    /// sentinel (an extra `}` in the list) are dropped with "Unbalanced write command".
    fn expand_token_vec(&mut self, mut raw_tokens: Vec<Token>) -> Vec<Token> {
        let span = raw_tokens.last().map_or_else(SourceSpan::default, |t| t.span);
        raw_tokens.push(Token::new(
            TokenKind::Char {
                ch: '}',
                cat: CatCode::EndGroup,
            },
            span,
        ));
        raw_tokens.push(Token::new(TokenKind::ControlSeq(self.end_write_cs), span));
        self.push_tokens(raw_tokens);
        let expanded = self.scan_toks_body(false, true, 0, self.par_cs);
        let mut unbalanced = false;
        while let Some(tok) = self.next_raw_token() {
            if tok.kind == TokenKind::ControlSeq(self.end_write_cs) {
                break;
            }
            unbalanced = true;
        }
        if self.input_stack.last().is_some_and(InputFrame::is_finished) {
            self.pop_frame();
        }
        if unbalanced {
            self.report(Severity::Error, span, "Unbalanced write command");
        }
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
                        // \and: the title layout starts a new author tabular here.
                        "and" => s.push('\u{1F}'),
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
                        "i" => s.push('\u{0131}'),
                        "j" => s.push('\u{0237}'),
                        "alpha" => s.push('\u{03b1}'),
                        "beta" => s.push('\u{03b2}'),
                        "gamma" => s.push('\u{03b3}'),
                        "delta" => s.push('\u{03b4}'),
                        "epsilon" | "varepsilon" => s.push('\u{03b5}'),
                        "zeta" => s.push('\u{03b6}'),
                        "eta" => s.push('\u{03b7}'),
                        "theta" | "vartheta" => s.push('\u{03b8}'),
                        "iota" => s.push('\u{03b9}'),
                        "kappa" => s.push('\u{03ba}'),
                        "lambda" => s.push('\u{03bb}'),
                        "mu" => s.push('\u{03bc}'),
                        "nu" => s.push('\u{03bd}'),
                        "xi" => s.push('\u{03be}'),
                        "pi" | "varpi" => s.push('\u{03c0}'),
                        "rho" | "varrho" => s.push('\u{03c1}'),
                        "sigma" | "varsigma" => s.push('\u{03c3}'),
                        "tau" => s.push('\u{03c4}'),
                        "upsilon" => s.push('\u{03c5}'),
                        "phi" | "varphi" => s.push('\u{03c6}'),
                        "chi" => s.push('\u{03c7}'),
                        "psi" => s.push('\u{03c8}'),
                        "omega" => s.push('\u{03c9}'),
                        "Gamma" => s.push('\u{0393}'),
                        "Delta" => s.push('\u{0394}'),
                        "Theta" => s.push('\u{0398}'),
                        "Lambda" => s.push('\u{039b}'),
                        "Xi" => s.push('\u{039e}'),
                        "Pi" => s.push('\u{03a0}'),
                        "Sigma" => s.push('\u{03a3}'),
                        "Upsilon" => s.push('\u{03a5}'),
                        "Phi" => s.push('\u{03a6}'),
                        "Psi" => s.push('\u{03a8}'),
                        "Omega" => s.push('\u{03a9}'),
                        "dagger" | "dag" => s.push('\u{2020}'),
                        "ddagger" | "ddag" => s.push('\u{2021}'),
                        "ast" | "star" => s.push('*'),
                        "in" => s.push('\u{2208}'),
                        "notin" => s.push('\u{2209}'),
                        "leq" | "le" | "leqslant" => s.push('\u{2264}'),
                        "geq" | "ge" | "geqslant" => s.push('\u{2265}'),
                        "neq" | "ne" => s.push('\u{2260}'),
                        "approx" => s.push('\u{2248}'),
                        "sim" => s.push('\u{223c}'),
                        "equiv" => s.push('\u{2261}'),
                        "times" => s.push('\u{00d7}'),
                        "cdot" => s.push('\u{00b7}'),
                        "pm" => s.push('\u{00b1}'),
                        "infty" => s.push('\u{221e}'),
                        "to" | "rightarrow" | "longrightarrow" | "xrightarrow" => s.push('\u{2192}'),
                        "leftarrow" | "longleftarrow" | "xleftarrow" => s.push('\u{2190}'),
                        "Rightarrow" | "Longrightarrow" | "implies" => s.push('\u{21d2}'),
                        "Leftrightarrow" | "Longleftrightarrow" | "iff" => s.push('\u{21d4}'),
                        "sum" => s.push('\u{2211}'),
                        "prod" => s.push('\u{220f}'),
                        "int" => s.push('\u{222b}'),
                        "partial" => s.push('\u{2202}'),
                        "nabla" => s.push('\u{2207}'),
                        "forall" => s.push('\u{2200}'),
                        "exists" => s.push('\u{2203}'),
                        "subset" => s.push('\u{2282}'),
                        "subseteq" => s.push('\u{2286}'),
                        "cup" => s.push('\u{222a}'),
                        "cap" => s.push('\u{2229}'),
                        "ell" => s.push('\u{2113}'),
                        "Box" | "square" => s.push('\u{25a1}'),
                        "checkmark" => s.push('\u{2713}'),
                        "ldots" | "dots" | "hdots" | "cdots" => s.push_str("..."),
                        "'" | "`" | "\"" | "^" | "~" | "=" | "H" | "v" | "u" | "c" | "." | "d"
                        | "b" | "k" | "r" | "t" => {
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
                    // tex.web §516: quotes delimit parts of a name and are not part of it.
                    return self.tokens_to_plain_text(&exp).replace('"', "");
                }
                TokenKind::Char { ch, .. } => {
                    // Quotes (§516) group a name with spaces and are dropped.
                    let mut quoted = ch == '"';
                    let mut name = String::new();
                    if ch != '"' {
                        name.push(ch);
                    }
                    while let Some(t2) = self.next_expanded_token() {
                        match t2.kind {
                            TokenKind::Char { ch: '"', .. } => quoted = !quoted,
                            TokenKind::Char {
                                cat: CatCode::Space,
                                ch: c2,
                            } if quoted => name.push(c2),
                            TokenKind::Char {
                                cat: CatCode::Space,
                                ..
                            } => break,
                            TokenKind::ControlSeq(id) if id == self.par_cs => {
                                self.back_input(t2);
                                break;
                            }
                            TokenKind::ControlSeq(_) => {
                                self.back_input(t2);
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

    fn evaluate_conditional(&mut self, cond: PrimId) -> bool {
        match cond {
            PrimId::IfTrue => true,
            PrimId::IfFalse | PrimId::IfInner => false,
            PrimId::IfEof => {
                // tex.web §501: true when the stream is closed; a stream at the end of its
                // file is closed by the \read that finds no more lines (§486).
                let s = self.read_integer();
                !(0..=15).contains(&s) || self.open_in[s as usize].is_none()
            }
            PrimId::IfVmode => !self.in_hmode_hint && !self.in_math,
            PrimId::IfHmode => self.in_hmode_hint && !self.in_math,
            PrimId::IfMmode => self.in_math,
            PrimId::IfInCsname => self.in_csname,
            PrimId::IfVoid => {
                let idx = self.scan_register_num();
                self.eqtb.box_reg(idx).is_none()
            }
            PrimId::IfHbox => {
                let idx = self.scan_register_num();
                self.eqtb.box_reg(idx).map_or(false, |b| !b.is_vbox)
            }
            PrimId::IfVbox => {
                let idx = self.scan_register_num();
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
                // e-TeX §1766: get_next; a \noexpand'ed token means \relax, so is defined.
                let Some(tok) = self.with_normal_scanner(|vm| vm.next_raw_token()) else {
                    return false;
                };
                if self.dont_expand {
                    return true;
                }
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
                // tex.web §506: compare (character code, command code) pairs.
                let (m1, n1) = self.if_char_operand();
                let (m2, n2) = self.if_char_operand();
                if cond == PrimId::If {
                    n1 == n2
                } else {
                    m1 == m2
                }
            }
            PrimId::IfOdd => (self.read_integer() & 1) != 0,
            PrimId::IfNum | PrimId::IfPdfAbsNum => {
                let mut lhs = self.read_integer();
                let rel = self.read_relation_op(cond);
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
                let rel = self.read_relation_op(cond);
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
                // tex.web §507: two get_next calls, no expansion.
                let a = self.with_normal_scanner(|vm| vm.next_raw_token());
                let a_noexp = self.dont_expand;
                let b = self.with_normal_scanner(|vm| vm.next_raw_token());
                let b_noexp = self.dont_expand;
                match (a, b) {
                    (Some(ta), Some(tb)) => self.tokens_ifx_equal(ta, a_noexp, tb, b_noexp),
                    _ => false,
                }
            }
            _ => false,
        }
    }

    /// One operand of `\if`/`\ifcat` (tex.web §506, get_x_token_or_active_char): returns
    /// (command code, character code); anything that is not a character is (relax, 256).
    fn if_char_operand(&mut self) -> (u8, u32) {
        const NOT_A_CHAR: (u8, u32) = (16, 256);
        let Some(tok) = self.next_expanded_token() else {
            return NOT_A_CHAR;
        };
        if self.dont_expand {
            // `\noexpand` before an active character makes it count as that character.
            return match tok.kind {
                TokenKind::Char {
                    ch,
                    cat: CatCode::Active,
                } => (CatCode::Active as u8, ch as u32),
                _ => NOT_A_CHAR,
            };
        }
        match tok.kind {
            TokenKind::Char { ch, cat } => (cat as u8, ch as u32),
            TokenKind::ControlSeq(id) => match self.eqtb.cs(id) {
                CsBinding::LetChar(ch, cat) => (cat as u8, ch as u32),
                _ => NOT_A_CHAR,
            },
            TokenKind::ParamSlot(_) => NOT_A_CHAR,
        }
    }

    /// `\ifx` (tex.web §507/§508): equal command codes and modifiers; macros compare by
    /// their whole token lists. A `\noexpand`ed expandable token is (relax, no_expand_flag).
    fn tokens_ifx_equal(&mut self, ta: Token, a_noexp: bool, tb: Token, b_noexp: bool) -> bool {
        if a_noexp || b_noexp {
            return a_noexp && b_noexp;
        }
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
                // tex.web §508: same cmd (long/outer) and identical token lists, parameter
                // text (delimiters included) as well as replacement text.
                let same = |x: &[Token], y: &[Token]| {
                    x.len() == y.len() && x.iter().zip(y).all(|(a, b)| a.kind == b.kind)
                };
                let da = self.macros.get(ma);
                let db = self.macros.get(mb);
                da.param_count == db.param_count
                    && da.long == db.long
                    && da.outer == db.outer
                    && da.protected == db.protected
                    && same(&da.prefix_tokens, &db.prefix_tokens)
                    && da.param_delimiters.len() == db.param_delimiters.len()
                    && da
                        .param_delimiters
                        .iter()
                        .zip(&db.param_delimiters)
                        .all(|(x, y)| same(x, y))
                    && match (&da.optional_default, &db.optional_default) {
                        (None, None) => true,
                        (Some(x), Some(y)) => same(x, y),
                        _ => false,
                    }
                    && same(&da.body, &db.body)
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

    /// The relation of `\ifnum`/`\ifdim` (tex.web §503): the next non-blank token after
    /// expansion must be `<`, `=` or `>` (category 12); otherwise "Missing = inserted".
    fn read_relation_op(&mut self, cond: PrimId) -> char {
        while let Some(tok) = self.next_expanded_token() {
            match tok.kind {
                TokenKind::Char {
                    cat: CatCode::Space,
                    ..
                } => continue,
                TokenKind::Char {
                    ch: c @ ('<' | '=' | '>'),
                    cat: CatCode::Other,
                } => return c,
                _ => {
                    let esc = self.escape_prefix_str();
                    let name = Self::prim_id_name(cond);
                    self.report(
                        Severity::Error,
                        tok.span,
                        format!("Missing = inserted for {esc}{name}"),
                    );
                    self.back_input(tok);
                    return '=';
                }
            }
        }
        '='
    }

    /// The first registered name of a primitive (for error messages).
    fn prim_id_name(prim: PrimId) -> &'static str {
        CORE_PRIMS
            .iter()
            .chain(LATEX_PRIMS.iter())
            .find(|&&(_, p)| p == prim)
            .map_or("?", |&(n, _)| n)
    }

    /// tex.web §498 `conditional` (with e-TeX's `\unless`): push the condition stack (§495),
    /// decide, then either wait for `\else`/`\fi` or skip to them (§500).
    fn conditional(&mut self, this_if: PrimId, is_unless: bool, span: SourceSpan) {
        self.cond_stack.push(CondFrame {
            limit: IF_CODE,
            cur_if: this_if,
            unless: is_unless,
            line: span.line,
        });
        self.if_level = self.cond_stack.len() as i32;
        let save_cond = self.cond_stack.len();
        let code = if this_if == PrimId::IfCase {
            // §509: pass `n` cases, then wait for `\or`, `\else` or `\fi`.
            let mut n = self.read_integer();
            loop {
                if n == 0 {
                    self.change_if_limit(OR_CODE, save_cond);
                    return;
                }
                let code = self.pass_text();
                if self.cond_stack.len() == save_cond {
                    if code == OR_CODE {
                        n -= 1;
                    } else {
                        break code;
                    }
                } else if code == FI_CODE {
                    self.pop_cond();
                }
            }
        } else {
            let mut b = self.evaluate_conditional(this_if);
            if is_unless {
                b = !b;
            }
            if b {
                self.change_if_limit(ELSE_CODE, save_cond);
                return;
            }
            // §500: skip to `\else` or `\fi`; conditionals opened while the condition was
            // evaluated (`\if\iftrue ab...`) are closed by the `\fi`s met on the way.
            loop {
                let code = self.pass_text();
                if self.cond_stack.len() == save_cond {
                    if code != OR_CODE {
                        break code;
                    }
                    let esc = self.escape_prefix_str();
                    self.report(Severity::Error, span, format!("Extra {esc}or"));
                } else if code == FI_CODE {
                    self.pop_cond();
                }
            }
        };
        if code == FI_CODE {
            self.pop_cond();
        } else if let Some(top) = self.cond_stack.last_mut() {
            top.limit = FI_CODE; // wait for `\fi`
        }
    }

    /// §496 Pop the condition stack.
    fn pop_cond(&mut self) {
        self.cond_stack.pop();
        self.if_level = self.cond_stack.len() as i32;
    }

    /// §497 change_if_limit: set the limit of the conditional that was `save_cond` deep.
    fn change_if_limit(&mut self, limit: u8, save_cond: usize) {
        if let Some(frame) = save_cond
            .checked_sub(1)
            .and_then(|i| self.cond_stack.get_mut(i))
        {
            frame.limit = limit;
        }
    }

    /// tex.web §494 pass_text: skip tokens without expansion up to the `\fi`, `\else` or
    /// `\or` of the current nesting level (all recognised by meaning); returns its code.
    fn pass_text(&mut self) -> u8 {
        let saved_status = self.scan_status.status;
        self.scan_status.status = ScannerStatus::Skipping;
        let code = self.pass_text_inner();
        self.scan_status.status = saved_status;
        code
    }

    fn pass_text_inner(&mut self) -> u8 {
        let mut level = 0u32;
        loop {
            let Some(tok) = self.next_raw_token() else {
                // §336: the input ended while conditional text was being skipped; TeX
                // complains and inserts a frozen `\fi`.
                let esc = self.escape_prefix_str();
                let (name, unless, line) = self.cond_stack.last().map_or(("if", false, 0), |f| {
                    (Self::prim_id_name(f.cur_if), f.unless, f.line)
                });
                let unless = if unless { format!("{esc}unless") } else { String::new() };
                self.report(
                    Severity::Error,
                    SourceSpan::default(),
                    format!("Incomplete {unless}{esc}{name}; all text was ignored after line {line}"),
                );
                return FI_CODE;
            };
            if self.dont_expand {
                continue; // means \relax
            }
            let id = match tok.kind {
                TokenKind::ControlSeq(id) => id,
                TokenKind::Char {
                    ch,
                    cat: CatCode::Active,
                } => self.interner.intern_active(ch),
                _ => continue,
            };
            let CsBinding::Primitive(p) = self.eqtb.cs(id) else {
                continue;
            };
            match PrimId::from_u16(p) {
                Some(PrimId::Fi) => {
                    if level == 0 {
                        return FI_CODE;
                    }
                    level -= 1;
                }
                Some(PrimId::Else) if level == 0 => return ELSE_CODE,
                Some(PrimId::Or) if level == 0 => return OR_CODE,
                Some(prim) if Self::is_if_test(prim) => level += 1,
                _ => {}
            }
        }
    }

    /// tex.web §510: `\fi`, `\else` or `\or` met by expansion. While the condition is still
    /// being evaluated a frozen `\relax` is inserted before it (§379 insert_relax), so that
    /// `\ifnum\count1=1\else` ends the number; otherwise it ends or skips the conditional.
    fn fi_or_else(&mut self, code: u8, tok: Token) {
        let limit = self.cond_stack.last().map_or(0, |f| f.limit);
        if code > limit {
            if limit == IF_CODE {
                let relax = Token::new(TokenKind::ControlSeq(self.frozen_relax_cs), tok.span);
                self.push_tokens(vec![relax, tok]);
            } else {
                let esc = self.escape_prefix_str();
                let name = match code {
                    FI_CODE => "fi",
                    ELSE_CODE => "else",
                    _ => "or",
                };
                self.report(Severity::Error, tok.span, format!("Extra {esc}{name}"));
            }
        } else {
            let mut c = code;
            while c != FI_CODE {
                c = self.pass_text();
            }
            self.pop_cond();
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

        // tex.web §473 scan_toks(macro_def = true, xpand = \edef/\xdef).
        let saved_status = self.scan_status;
        self.scan_status.status = ScannerStatus::Defining;
        self.scan_status.warning_index = Some(name_id);
        let (template, has_body) = self.scan_param_text();
        self.scan_status.status = saved_status.status;
        self.scan_status.warning_index = saved_status.warning_index;
        let mut body = if has_body {
            self.scan_toks_body(true, expand_body, template.param_count, name_id)
        } else {
            Vec::new()
        };
        if let Some(tb) = template.hash_brace {
            body.push(tb); // §473: the `{` of a `#{` parameter text ends the body too
        }

        let mid = self.macros.alloc(MacroDef {
            name: name_id,
            param_count: template.param_count,
            prefix_tokens: template.prefix_tokens,
            param_delimiters: template.param_delimiters,
            optional_default: None,
            long,
            outer,
            protected,
            body,
        });
        self.eqtb.set_cs(name_id, CsBinding::Macro(mid), global);
        self.maybe_collect_macros();
        self.flush_after_assignment();
    }

    /// tex.web §474-§476: the parameter text of `\def` up to its `{`, read without
    /// expansion. The flag is false after "Missing { inserted" (an explicit `}` came first:
    /// the definition gets an empty body and nothing more is read).
    fn scan_param_text(&mut self) -> (MacroTemplate, bool) {
        let mut tpl = MacroTemplate {
            prefix_tokens: Vec::new(),
            param_delimiters: Vec::new(),
            param_count: 0,
            hash_brace: None,
        };
        loop {
            let Some(tok) = self.next_raw_token() else {
                return (tpl, false); // runaway definition
            };
            match tok.kind {
                TokenKind::Char {
                    cat: CatCode::BeginGroup,
                    ..
                } => return (tpl, true),
                TokenKind::Char {
                    cat: CatCode::EndGroup,
                    ..
                } => {
                    // §475 Express shock at the missing left brace.
                    self.report(Severity::Error, tok.span, "Missing { inserted");
                    return (tpl, false);
                }
                TokenKind::Char {
                    cat: CatCode::Param,
                    ..
                } => {
                    // §476: a parameter number, or `#{`.
                    let Some(next) = self.next_raw_token() else {
                        return (tpl, false);
                    };
                    if let TokenKind::Char {
                        cat: CatCode::BeginGroup,
                        ..
                    } = next.kind
                    {
                        tpl.hash_brace = Some(next);
                        tpl.push_delimiter(next);
                        return (tpl, true);
                    }
                    if tpl.param_count == 9 {
                        self.report(Severity::Error, next.span, "You already have nine parameters");
                        continue; // the `#` and the token after it are ignored
                    }
                    tpl.param_count += 1;
                    tpl.param_delimiters.push(Vec::new());
                    let expected = (b'0' + tpl.param_count) as char;
                    if next.kind
                        != (TokenKind::Char {
                            ch: expected,
                            cat: CatCode::Other,
                        })
                    {
                        self.report(
                            Severity::Error,
                            next.span,
                            "Parameters must be numbered consecutively",
                        );
                        self.back_input(next); // back_error
                    }
                }
                _ => tpl.push_delimiter(tok),
            }
        }
    }

    /// tex.web §473/§477 (pdfTeX §503/§504): the balanced text of a token list whose left
    /// brace has been read. Only explicit character tokens of category 1 and 2 count as
    /// braces. With `xpand`, expandable tokens are expanded as they come (so the closing
    /// brace is found *during* expansion), protected macros stay, and the results of
    /// `\the`, `\unexpanded`, `\detokenize` are appended without further expansion (§478).
    /// With `macro_def`, `#n` becomes a parameter slot and `##` a single `#` (§479).
    fn scan_toks_body(
        &mut self,
        macro_def: bool,
        xpand: bool,
        param_count: u8,
        warning_cs: CsId,
    ) -> Vec<Token> {
        let mut out = Vec::new();
        let mut unbalance = 1u32;
        let prev_sup = self.suppress_protected;
        if xpand {
            self.suppress_protected = true;
        }
        // §473: scanner_status := defining or absorbing; warning_index := the command.
        let saved_status = self.scan_status;
        self.scan_status.status = if macro_def {
            ScannerStatus::Defining
        } else {
            ScannerStatus::Absorbing
        };
        self.scan_status.warning_index = Some(warning_cs);
        loop {
            // A runaway body (`\def\b{x\b}\edef\a{\b}`) fills TeX's memory (§120 get_avail).
            if out.len() > self.guard.limits.main_memory {
                self.overflow("main memory size", self.guard.limits.main_memory);
                break;
            }
            let tok = if xpand {
                match self.next_unexpandable_for_toks(&mut out) {
                    Some(t) => t,
                    None => break,
                }
            } else {
                match self.next_raw_token() {
                    Some(t) => t,
                    None => break,
                }
            };
            if tok.kind == TokenKind::ControlSeq(self.end_write_cs) {
                // The end of an `expand_token_vec` list: never read past it.
                self.back_input(tok);
                break;
            }
            match tok.kind {
                TokenKind::Char {
                    cat: CatCode::BeginGroup,
                    ..
                } => unbalance += 1,
                TokenKind::Char {
                    cat: CatCode::EndGroup,
                    ..
                } => {
                    unbalance -= 1;
                    if unbalance == 0 {
                        break;
                    }
                }
                TokenKind::Char {
                    cat: CatCode::Param,
                    ..
                } if macro_def => {
                    // §479 Look for parameter number or ##.
                    let next = if xpand {
                        self.next_expanded_token()
                    } else {
                        self.next_raw_token()
                    };
                    let Some(next) = next else {
                        out.push(tok);
                        break;
                    };
                    match next.kind {
                        TokenKind::Char {
                            cat: CatCode::Param,
                            ..
                        } => out.push(next),
                        TokenKind::Char {
                            ch: d @ '1'..='9',
                            cat: CatCode::Other,
                        } if (d as u8 - b'0') <= param_count => {
                            out.push(Token::new(TokenKind::ParamSlot(d as u8 - b'0'), tok.span));
                        }
                        _ => {
                            let esc = self.escape_prefix_str();
                            let name = self.cs_print_name(warning_cs).to_string();
                            self.report(
                                Severity::Error,
                                next.span,
                                format!("Illegal parameter number in definition of {esc}{name}"),
                            );
                            self.back_input(next);
                            out.push(tok);
                        }
                    }
                    continue;
                }
                _ => {}
            }
            out.push(tok);
        }
        self.suppress_protected = prev_sup;
        self.scan_status.status = saved_status.status;
        self.scan_status.warning_index = saved_status.warning_index;
        out
    }

    /// pdfTeX §504 "Expand the next part of the input": expand until a token that is not
    /// expandable (or a protected macro, or a `\noexpand`ed one) turns up and return it;
    /// `\the`-like results are appended to `out` directly.
    fn next_unexpandable_for_toks(&mut self, out: &mut Vec<Token>) -> Option<Token> {
        let mut budget = 0usize;
        loop {
            let tok = self.next_raw_token()?;
            if self.dont_expand {
                return Some(tok);
            }
            match self.exp_class(tok) {
                ExpClass::Unexpandable | ExpClass::Protected => return Some(tok),
                ExpClass::The(prim) => {
                    let toks = self.the_like_toks(prim, tok.span);
                    out.extend(toks);
                }
                ExpClass::Undefined => {
                    // §370: "Undefined control sequence"; the token is dropped.
                    let esc = self.escape_prefix_str();
                    let name = match tok.kind {
                        TokenKind::ControlSeq(id) => self.cs_print_name(id).to_string(),
                        _ => String::new(),
                    };
                    self.report(
                        Severity::Error,
                        tok.span,
                        format!("Undefined control sequence {esc}{name}"),
                    );
                }
                ExpClass::Expandable => match self.expand_token_once(tok) {
                    Ok(repl) => self.push_tokens(repl),
                    Err(_) => return Some(tok),
                },
            }
            budget += 1;
            if budget > MAX_EXPANSIONS_PER_TOKEN {
                self.report(Severity::Error, tok.span, "macro expansion depth limit exceeded");
                return Some(tok);
            }
        }
    }

    /// `\the`, `\unexpanded`, `\detokenize` (tex.web §465 the_toks, e-TeX §1688).
    fn the_like_toks(&mut self, prim: PrimId, span: SourceSpan) -> Vec<Token> {
        match prim {
            PrimId::Unexpanded => self.scan_general_text(),
            PrimId::Detokenize => {
                let raw = self.scan_general_text();
                let txt = self.tokens_to_serialized_tex(&raw);
                Self::str_to_other_tokens(&txt, span)
            }
            _ => self.eval_the_tokens(span),
        }
    }

    /// tex.web §403 scan_left_brace: skip blanks and `\relax`es (after expansion); the next
    /// token must be a left brace (explicit or implicit like `\bgroup`). Otherwise TeX says
    /// "Missing { inserted", backs the token up and proceeds as if a `{` had been there.
    fn scan_left_brace(&mut self) {
        loop {
            let Some(tok) = self.next_expanded_token() else {
                return;
            };
            if self.dont_expand {
                continue; // means \relax
            }
            match tok.kind {
                TokenKind::Char {
                    cat: CatCode::Space,
                    ..
                } => continue,
                TokenKind::Char {
                    cat: CatCode::BeginGroup,
                    ..
                } => return,
                TokenKind::ControlSeq(id) => match self.eqtb.cs(id) {
                    CsBinding::LetChar(_, CatCode::BeginGroup) => return,
                    CsBinding::Primitive(p) if PrimId::from_u16(p) == Some(PrimId::Relax) => {
                        continue
                    }
                    _ => {}
                },
                _ => {}
            }
            self.report(Severity::Error, tok.span, "Missing { inserted");
            self.back_input(tok);
            return;
        }
    }

    /// e-TeX's scan_general_text / TeX's scan_toks(false, false): `{`, then a balanced text
    /// read without expansion (explicit braces only).
    fn scan_general_text(&mut self) -> Vec<Token> {
        let who = self.scan_status.cur_cs.unwrap_or(self.par_cs);
        self.scan_left_brace();
        self.scan_toks_body(false, false, 0, who)
    }

    /// scan_toks(false, true): `{`, then a balanced text read with expansion
    /// (`\message`, `\special`, `\mark`, `\expanded`, pdfTeX's string primitives).
    fn scan_toks_expanded(&mut self) -> Vec<Token> {
        let who = self.scan_status.cur_cs.unwrap_or(self.par_cs);
        self.scan_left_brace();
        self.scan_toks_body(false, true, 0, who)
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

        let old_binding = self.eqtb.cs(name_id);
        let mut body = Self::compile_param_slots(&raw_body);
        if matches!(old_binding, CsBinding::Primitive(_))
            && body.iter().any(|t| t.kind == TokenKind::ControlSeq(name_id))
        {
            let orig_name = format!("__ftx_orig_prim_{}", self.interner.resolve(name_id));
            let orig_id = self.interner.intern(&orig_name);
            self.eqtb.set_cs(orig_id, old_binding, true);
            for t in &mut body {
                if t.kind == TokenKind::ControlSeq(name_id) {
                    t.kind = TokenKind::ControlSeq(orig_id);
                }
            }
        }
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
        self.maybe_collect_macros();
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

    /// LaTeX's `\@ifstar`: look at the next token without expanding it (`\futurelet`), so
    /// that `\renewcommand\sqrt` reads `\sqrt` itself, not its expansion.
    fn consume_optional_star(&mut self) -> bool {
        let mut skipped = Vec::new();
        while let Some(tok) = self.next_raw_token() {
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

    /// `\normalsize`, `\large`, ...: the size and `\baselineskip` of size10/11/12.clo.
    fn set_latex_size(&mut self, size: LatexSize) {
        let class_pt = self.base_font_pt.round() as i32;
        let (pt, bls) = latex_size_pt(class_pt, size);
        let mut fk = self.eqtb.font();
        fk.size_sp = Scaled::from_pt_f64(pt);
        self.eqtb.set_font(fk, false);
        self.eqtb.set_skip(SkipReg::BASELINESKIP, GlueSpec::fixed(Scaled::from_pt_f64(bls)), false);
        if size == LatexSize::Normal {
            self.set_latex_display_skips(class_pt);
        }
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

    fn dispatch_primitive(
        &mut self,
        prim: PrimId,
        cs_id: CsId,
        span: SourceSpan,
    ) -> Option<StomachCommand> {
        self.scan_status.cur_cs = Some(cs_id);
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
                            // tex.web §1221: only an `=` of category 12 is the optional equals.
                            TokenKind::Char {
                                ch: '=',
                                cat: CatCode::Other,
                            } if !saw_eq => {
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
                // tex.web §1221: `get_r_token` (skipping spaces), then two tokens that are put
                // back; the control sequence gets the meaning of the second one.
                let global = self.take_global_flag();
                let lhs = loop {
                    match self.next_raw_token() {
                        Some(t) if matches!(t.kind, TokenKind::Char { cat: CatCode::Space, .. }) => {
                        }
                        Some(t) => break t,
                        None => return None,
                    }
                };
                let Some(mid_tok) = self.next_raw_token() else {
                    return None;
                };
                let peek_opt = self.next_raw_token();
                if let (Some(target_id), Some(peek_tok)) =
                    (self.token_to_definable_cs(lhs), peek_opt)
                {
                    self.assign_let_target(target_id, peek_tok, global);
                    self.push_tokens(vec![mid_tok, peek_tok]);
                    // §1269: the `\afterassignment` token comes before the two tokens.
                    self.flush_after_assignment();
                } else {
                    self.back_input(mid_tok);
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
                // §1224 shorthand_def: scan_char_num, scan_fifteen_bit_int or scan_register_num
                self.scan_optional_equals();
                let num = match prim {
                    PrimId::CharDef => self.scan_char_num() as u16,
                    PrimId::MathCharDef => self.scan_fifteen_bit_int() as u16,
                    _ => reg_slot(self.scan_register_num()) as u16,
                };
                if let Some(id) = target {
                    let b = match prim {
                        PrimId::CharDef => CsBinding::CharDef(num),
                        PrimId::MathCharDef => CsBinding::MathCharDef(num),
                        PrimId::CountDef => CsBinding::CountDef(num),
                        PrimId::DimenDef => CsBinding::DimenDef(num),
                        PrimId::SkipDef => CsBinding::SkipDef(num),
                        PrimId::MuskipDef => CsBinding::MuskipDef(num),
                        _ => CsBinding::ToksDef(num),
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
                // §1232 def_code: scan_char_num, optional equals, scan_int, range check
                let global = self.take_global_flag();
                let ch_idx = self.scan_char_num();
                self.scan_optional_equals();
                let mut val = self.read_integer();
                let max = match prim {
                    PrimId::Catcode => 15,
                    PrimId::Mathcode => 0x8000,
                    PrimId::Sfcode => 0x7fff,
                    PrimId::Delcode => 0xff_ffff,
                    _ => 255,
                };
                if (val < 0 && prim != PrimId::Delcode) || val > max {
                    let msg = if prim == PrimId::Delcode {
                        format!("Invalid code ({val}), should be at most {max}")
                    } else {
                        format!("Invalid code ({val}), should be in the range 0..{max}")
                    };
                    self.report(Severity::Error, span, msg);
                    val = 0;
                }
                match prim {
                    PrimId::Catcode => {
                        if let Some(cat) = CatCode::from_u8(val as u8) {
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
                let mut grp = self.scan_general_text(); // §1288 scan_toks(false, false)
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
                // §576: a new font gets \defaulthyphenchar and \defaultskewchar.
                let hc = self.eqtb.count(CountReg::DEFAULT_HYPHEN_CHAR);
                let sc = self.eqtb.count(CountReg::DEFAULT_SKEW_CHAR);
                self.fonts.set_hyphenchar(slot, hc);
                self.fonts.set_skewchar(slot, sc);
                if let Some(id) = target_cs {
                    let name = self.interner.resolve(id).to_string();
                    self.fonts.set_id_text(slot, &name);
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
            // §1253: font assignments are always global.
            PrimId::HyphenChar => {
                let _ = self.take_global_flag();
                let fk = self.read_font_ident();
                self.consume_optional_equals();
                let hc = self.read_integer();
                self.fonts.set_hyphenchar(fk.tfm_id, hc);
                self.flush_after_assignment();
                None
            }
            PrimId::FontDimen => {
                let _ = self.take_global_flag();
                let param = self.read_integer();
                let fk = self.read_font_ident();
                self.consume_optional_equals();
                let val = self.read_stream_dimen();
                if let Err(k) = self.fonts.set_font_dimen(fk.tfm_id, param.max(0) as usize, val) {
                    self.font_dimen_error(fk, k, span);
                }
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
                        self.back_input(tok);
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
                let glue = if prim == PrimId::Mskip {
                    // §1057 scan_glue(mu_val); §716 math_glue converts mu to sp
                    let g = self.scan_glue(Level::Mu);
                    let mut c = g;
                    c.width = Scaled(self.mu_to_sp(g.width.0));
                    if g.stretch_order == GlueOrder::Normal {
                        c.stretch = Scaled(self.mu_to_sp(g.stretch.0));
                    }
                    if g.shrink_order == GlueOrder::Normal {
                        c.shrink = Scaled(self.mu_to_sp(g.shrink.0));
                    }
                    c
                } else {
                    self.read_stream_glue()
                };
                self.in_hmode_hint = true;
                Some(StomachCommand::HSkip { glue, span })
            }
            PrimId::Kern | PrimId::Mkern => {
                let d = if prim == PrimId::Mkern {
                    // §1057 scan_dimen(mu); §717 math_kern converts mu to sp
                    let (w, _) = self.scan_dimen(true, false, None);
                    Scaled(self.mu_to_sp(w))
                } else {
                    self.read_stream_dimen()
                };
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
            PrimId::ThinSpace => Some(StomachCommand::HSkip {
                glue: GlueSpec::fixed(Scaled::from_pt_f64(1.6667)),
                span,
            }),
            PrimId::ItalicCorr => Some(StomachCommand::ItalicCorrection),
            PrimId::DiscHyphen => {
                self.in_hmode_hint = true;
                Some(StomachCommand::DiscretionaryHyphen {
                    font: self.eqtb.font(),
                    color_rgba: self.eqtb.color_rgba(),
                    span,
                })
            }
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
                    if matches!(name.as_str(), "toprule" | "midrule" | "bottomrule") {
                        let _ = self.try_read_bracket_tokens();
                    }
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
                    // Inside a `\vbox` the rule is exactly what TeX puts there.
                    let pad = if self.box_nest.last().is_some_and(|b| b.kind != BoxKind::H) {
                        Scaled::ZERO
                    } else {
                        Scaled::from_pt_f64(1.0)
                    };
                    Some(StomachCommand::HRule {
                        height: h_opt.unwrap_or_else(|| Scaled::from_pt_f64(0.4))
                            + d_opt.unwrap_or(Scaled::ZERO),
                        width_opt: w_opt,
                        vspace_before: pad,
                        vspace_after: pad,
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
                // tex.web §1241: `\setbox<n>=<box>`; the box is built by the following
                // commands and assigned when its group ends (§1077).
                let global = self.take_global_flag();
                let idx = self.scan_register_num() as u16;
                self.consume_optional_equals();
                self.scan_box(BoxContext::SetBox { reg: idx, global }, span)
            }
            PrimId::Hbox | PrimId::Vbox | PrimId::Vtop | PrimId::Vcenter => {
                let kind = match prim {
                    PrimId::Hbox => BoxKind::H,
                    PrimId::Vtop => BoxKind::Vtop,
                    _ => BoxKind::V,
                };
                self.begin_box(kind, BoxContext::Append, span)
            }
            PrimId::BoxUse | PrimId::CopyBox | PrimId::Unhbox | PrimId::Unhcopy
            | PrimId::Unvbox | PrimId::Unvcopy => {
                let idx = self.scan_register_num();
                let data = self.eqtb.box_reg(idx).cloned();
                // §1079, §1110: `\box` and `\unhbox` leave the register void.
                if matches!(prim, PrimId::BoxUse | PrimId::Unhbox | PrimId::Unvbox) {
                    self.eqtb.replace_box_reg_in_place(idx, None);
                }
                let unwrap = !matches!(prim, PrimId::BoxUse | PrimId::CopyBox);
                if matches!(prim, PrimId::Unhbox | PrimId::Unhcopy) {
                    self.in_hmode_hint = true;
                }
                self.box_end(data, BoxContext::Append, unwrap, span)
            }
            PrimId::LastBox => None,
            PrimId::Wd | PrimId::Ht | PrimId::Dp => {
                // §1247: the dimension is changed in the box itself (no assignment, so no
                // save stack entry); a void register stays void.
                let _ = self.take_global_flag();
                let idx = self.scan_register_num();
                self.consume_optional_equals();
                let val = self.read_stream_dimen();
                if let Some(cur) = self.eqtb.box_reg(idx) {
                    let mut cur = (**cur).clone();
                    match prim {
                        PrimId::Wd => cur.width = val,
                        PrimId::Ht => cur.height = val,
                        _ => cur.depth = val,
                    }
                    self.eqtb.replace_box_reg_in_place(idx, Some(Arc::new(cur)));
                }
                self.flush_after_assignment();
                None
            }
            PrimId::Raise | PrimId::Lower | PrimId::MoveLeft | PrimId::MoveRight => {
                // tex.web §1073: the box is shifted by the amount (down for `\lower`, right
                // for `\moveright`).
                let amount = self.read_stream_dimen();
                let context = match prim {
                    PrimId::Raise => BoxContext::Shift(-amount),
                    PrimId::Lower => BoxContext::Shift(amount),
                    PrimId::MoveLeft => BoxContext::MoveRight(-amount),
                    _ => BoxContext::MoveRight(amount),
                };
                self.scan_box(context, span)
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
            PrimId::Shipout => self.scan_box(BoxContext::Discard, span),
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
                let text = self.printable_for_output(&text);
                self.transcript.message(&text);
                None
            }
            PrimId::ErrMessage => {
                let text = self.read_expanded_general_string();
                let text = self.printable_for_output(&text);
                self.report(Severity::Error, span, text);
                None
            }
            PrimId::MathOnly => {
                // tex.web §1046 insert_dollar_sign: a math-only command outside math.
                let esc = self.escape_prefix_str();
                let name = self.bound_prim_name(cs_id);
                self.report(Severity::Error, span, format!("Missing $ inserted (before {esc}{name})"));
                None
            }
            PrimId::PdfExtension => {
                let name = self.bound_prim_name(cs_id);
                self.pdf_extension(name);
                None
            }
            PrimId::PdfLastItem => {
                // §1049 report_illegal_case
                let esc = self.escape_prefix_str();
                let name = self.bound_prim_name(cs_id);
                self.report(Severity::Error, span, format!("You can't use `{esc}{name}' here"));
                None
            }
            PrimId::PdfFontCharInt => {
                let _ = self.take_global_flag();
                let _ = self.read_font_ident();
                let _ = self.scan_char_num();
                self.consume_optional_equals();
                let _ = self.read_integer();
                self.flush_after_assignment();
                None
            }
            PrimId::PdfNoLigatures => {
                let _ = self.read_font_ident();
                None
            }
            PrimId::ItalicCorrection => Some(StomachCommand::ItalicCorrection),
            PrimId::NoOpPrimitive | PrimId::PdfConvert | PrimId::PdfPrimitive => None,
            PrimId::CopyFont => {
                // \pdfcopyfont\cs\font, \letterspacefont\cs\font n: the copy shares the font.
                let global = self.take_global_flag();
                let name = self.bound_prim_name(cs_id);
                let mut target = None;
                while let Some(t) = self.next_raw_token() {
                    if !matches!(t.kind, TokenKind::Char { cat: CatCode::Space, .. }) {
                        target = self.token_to_definable_cs(t);
                        break;
                    }
                }
                let fk = self.read_font_ident();
                if name == "letterspacefont" {
                    let _ = self.read_integer();
                }
                if let Some(id) = target {
                    self.eqtb.set_cs(id, CsBinding::FontDef(fk.tfm_id), global);
                }
                self.flush_after_assignment();
                None
            }
            PrimId::FrenchSpacing | PrimId::NonFrenchSpacing => {
                // latex.ltx: \frenchspacing sets these \sfcode's to 1000; \nonfrenchspacing to
                // 3000 (.?!), 2000 (:), 1500 (;), 1250 (,).
                let french = prim == PrimId::FrenchSpacing;
                for (c, sf) in [('.', 3000), ('?', 3000), ('!', 3000), (':', 2000), (';', 1500), (',', 1250)] {
                    let v = if french { 1000 } else { sf };
                    self.eqtb.set_code(CodeTable::SfCode, c as usize, v, false);
                }
                None
            }
            PrimId::AtSpaceFactor => {
                // latex.ltx: \def\@{\spacefactor\@m{}}
                if self.in_hmode_hint {
                    self.eqtb.set_count(CountReg::SPACE_FACTOR, 1000, false);
                }
                Some(StomachCommand::CharBoundary)
            }
            PrimId::RaggedRight | PrimId::RaggedLeft => {
                // latex.ltx \raggedright: \rightskip 0pt plus 1fil, \leftskip 0pt,
                // \finalhyphendemerits 0, \parindent 0pt (\raggedleft swaps the skips).
                let fil = GlueSpec { width: Scaled::ZERO, stretch: Scaled::ONE_PT, stretch_order: GlueOrder::Fil, shrink: Scaled::ZERO, shrink_order: GlueOrder::Normal };
                let (l, r) = if prim == PrimId::RaggedRight { (GlueSpec::ZERO, fil) } else { (fil, GlueSpec::ZERO) };
                self.eqtb.set_skip(SkipReg::LEFT_SKIP, l, false);
                self.eqtb.set_skip(SkipReg::RIGHT_SKIP, r, false);
                self.eqtb.set_count(CountReg::FINAL_HYPHEN_DEMERITS, 0, false);
                self.eqtb.set_dimen(DimenReg::PARINDENT, Scaled::ZERO, false);
                None
            }
            PrimId::TextSymbol => {
                let name = self.bound_prim_name(cs_id);
                let snippet = match name {
                    "textunderscore" => Some("\\kern.06em\\vbox{\\hrule width.3em}"),
                    "dots" | "ldots" | "hdots" | "textellipsis" => {
                        Some(".\\kern\\fontdimen3\\font.\\kern\\fontdimen3\\font.\\kern\\fontdimen3\\font")
                    }
                    "slash" => Some("/\\penalty\\exhyphenpenalty"),
                    "SS" => Some("SS"),
                    "LaTeXe" => Some("\\LaTeX\\kern.15em2$_{\\textstyle\\varepsilon}$"),
                    "textcompwordmark" => Some("\\kern0pt"),
                    _ => None,
                };
                self.in_hmode_hint = true;
                if let Some(snip) = snippet {
                    self.push_scantokens_str(snip, span);
                    return None;
                }
                // OT1 text font characters; OMS (cmsy) and OML (cmmi) ones as \ensuremath does.
                let cur = self.eqtb.font();
                let in_style = |style: FontStyle| FontKey::styled(style, cur.size_sp);
                let (ch, font) = match name {
                    "textbackslash" => ('\\', in_style(FontStyle::MathSymbol)),
                    "textbar" => ('|', in_style(FontStyle::MathSymbol)),
                    "textbraceleft" => ('{', in_style(FontStyle::MathSymbol)),
                    "textbraceright" => ('}', in_style(FontStyle::MathSymbol)),
                    "textbullet" => ('\u{2022}', self.ts1_font()),
                    "textperiodcentered" => ('\u{00b7}', self.ts1_font()),
                    "textasteriskcentered" => ('\u{2217}', in_style(FontStyle::MathSymbol)),
                    "textdagger" => ('\u{2020}', self.ts1_font()),
                    "textdaggerdbl" => ('\u{2021}', self.ts1_font()),
                    "textsection" => ('\u{00a7}', self.ts1_font()),
                    "textparagraph" => ('\u{00b6}', self.ts1_font()),
                    "textless" => ('<', in_style(FontStyle::MathItalic)),
                    "textgreater" => ('>', in_style(FontStyle::MathItalic)),
                    "pounds" | "textsterling" => ('\u{00a3}', self.ts1_font()),
                    "textasciicircum" => ('\u{02c6}', cur),
                    "textasciitilde" => ('\u{02dc}', cur),
                    "textdollar" => ('$', self.ts1_font()),
                    "textendash" => ('\u{2013}', cur),
                    "textemdash" => ('\u{2014}', cur),
                    "textquoteleft" => ('\u{2018}', cur),
                    "textquoteright" => ('\u{2019}', cur),
                    "textquotedblleft" => ('\u{201c}', cur),
                    "textquotedblright" => ('\u{201d}', cur),
                    "textexclamdown" => ('\u{00a1}', cur),
                    "textquestiondown" => ('\u{00bf}', cur),
                    "i" => ('\u{0131}', cur),
                    "j" => ('\u{0237}', cur),
                    "copyright" | "textcopyright" => ('\u{00a9}', self.ts1_font()),
                    "textregistered" => ('\u{00ae}', self.ts1_font()),
                    "texttrademark" => ('\u{2122}', self.ts1_font()),
                    "textvisiblespace" => ('\u{2423}', cur),
                    "guillemotleft" => ('\u{00ab}', cur),
                    "guillemotright" => ('\u{00bb}', cur),
                    "guilsinglleft" => ('\u{2039}', cur),
                    "guilsinglright" => ('\u{203a}', cur),
                    "quotedblbase" => ('\u{201e}', cur),
                    "quotesinglbase" => ('\u{201a}', cur),
                    _ => return None,
                };
                Some(StomachCommand::Char {
                    ch,
                    font,
                    color_rgba: self.eqtb.color_rgba(),
                    span,
                })
            }
            PrimId::DeferredEndGroup => {
                self.close_group();
                None
            }
            PrimId::MaybeItalicCorrection => {
                // latex.ltx \maybe@ic: if the current font is upright and the next token is
                // not in \nocorrlist (`,` and `.`), add the italic correction of the last
                // character (\sw@slant moves a trailing skip and penalty after it).
                let fk = self.eqtb.font();
                let slant = self.fonts.tfm_for_key(fk).font_dimen(1, fk.size_sp);
                if slant.sp() > 0 || !self.in_hmode_hint {
                    return None;
                }
                let next = self.next_raw_token();
                if let Some(t) = next {
                    self.back_input(t);
                    if matches!(t.kind, TokenKind::Char { ch: ',' | '.', .. }) {
                        return None;
                    }
                }
                Some(StomachCommand::MaybeItalicCorrection)
            }
            PrimId::FlushBottom | PrimId::RaggedBottom => {
                let v = i32::from(prim == PrimId::FlushBottom);
                let global = core::mem::take(&mut self.pending_global);
                self.eqtb.set_count(CountReg::FLUSH_BOTTOM, v, global);
                None
            }
            PrimId::TypeOut => {
                // LaTeX `\typeout`: `\immediate\write` to an unopened stream (terminal and log).
                let raw = self.scan_general_text();
                let exp = self.expand_token_vec(raw);
                let written = self.tokens_to_write_string(&exp);
                self.transcript.write_line(Selector::TermAndLog, &written);
                None
            }
            PrimId::Write => {
                // tex.web §1352: the text is scanned without expansion (scan_toks(false, false))
                // and expanded when written (§1371 write_out); writes are all immediate here.
                let stream = self.read_integer();
                let raw = self.scan_general_text();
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
                if let Some(cs_target) = target_cs {
                    let body = self.read_toks(stream, prim == PrimId::ReadLine, span);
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
                    self.maybe_collect_macros();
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
                if self.in_document {
                    let _ = self.try_read_bracket_tokens();
                    let _ = self.read_braced_or_word_text();
                    return None;
                }
                let mut want_twocol = false;
                let mut explicit_onecol = false;
                let mut nonacm = false;
                let mut twoside_opt: Option<bool> = None;
                if let Some(opts) = self.try_read_bracket_tokens() {
                    let opt_str = self.tokens_to_plain_text(&opts);
                    if opt_str.contains("nonacm") {
                        nonacm = true;
                    }
                    if opt_str.contains("oneside") {
                        twoside_opt = Some(false);
                    } else if opt_str.contains("twoside") {
                        twoside_opt = Some(true);
                    }
                    if opt_str.contains("12pt") {
                        self.base_font_pt = 12.0;
                        self.define_simple_macro("@ptsize", 0, "2", span);
                    } else if opt_str.contains("11pt") {
                        self.base_font_pt = 11.0;
                        self.define_simple_macro("@ptsize", 0, "1", span);
                    } else if opt_str.contains("9pt") {
                        self.base_font_pt = 9.0;
                        self.define_simple_macro("@ptsize", 0, "0", span);
                    }
                    self.eqtb.set_count(CountReg::CLASS_PT, self.base_font_pt.round() as i32, true);
                    if opt_str.contains("onecolumn") || opt_str.contains("preprint") {
                        explicit_onecol = true;
                    } else if opt_str.contains("twocolumn") {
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
                    "article"
                        | "ieeetran"
                        | "ieeeconf"
                        | "acmart"
                        | "revtex4-2"
                        | "revtex4-1"
                        | "revtex4"
                        | "sigconf"
                        | "amsart"
                        | "llncs"
                        | "elsarticle"
                        | "svjour3"
                        | "aa"
                        | "mnras"
                        | "scrartcl"
                        | "iopart"
                        | "eptcs"
                        | "aastex63"
                        | "aastex631"
                        | "aastex62"
                        | "aastex"
                        | "emulateapj"
                        | "imsart"
                        | "jmlr"
                        | "siamltex"
                        | "siamart"
                        | "siamart190516"
                        | "ieeecolor"
                        | "ifacconf"
                        | "jhep"
                        | "svjour"
                        | "svjour2"
                        | "svmult"
                        | "new_tlp"
                        | "jfpda"
                        | "ieeetran4pscc"
                        | "sig-alternate"
                        | "sig-alternate-05-2015"
                        | "sigplanconf"
                        | "elsart"
                        | "elsart3p"
                        | "elsart5p"
                        | "ws-ijmpa"
                        | "ws-p8-50x6-00"
                        | "pos"
                        | "jinst"
                        | "appolb"
                        | "actapoly"
                        | "mdpi"
                        | "iopconfser"
                        | "jpconf"
                        | "spie"
                        | "lncs"
                        | "entcs"
                        | "lipics-v2019"
                        | "lipics-v2021"
                        | "lipics"
                        | "acmsmall"
                        | "acmlarge"
                        | "acmtog"
                        | "sigchi"
                        | "vgtc"
                        | "standalone"
                        | "subfiles"
                        | "lmcs"
                        | "ectjedit"
                        | "eptcs-modified"
                        | "zeus_paper"
                        | "frontiersscns"
                        | "ws-procs9x6"
                        | "copernicus"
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
                    "ieeetran"
                        | "ieeeconf"
                        | "acmart"
                        | "revtex4-2"
                        | "revtex4-1"
                        | "revtex4"
                        | "sigconf"
                        | "aa"
                        | "mnras"
                ) {
                    if !explicit_onecol {
                        want_twocol = true;
                    }
                    if matches!(cls_lower.as_str(), "ieeetran" | "ieeeconf") {
                        self.fonts.activate_times_virtual_fonts(self.vfs);
                    }
                }
                self.init_latex_math_parameters();
                self.set_latex_size(LatexSize::Normal);

                let conference = matches!(
                    cls_lower.as_str(),
                    "ieeetran"
                        | "ieeeconf"
                        | "acmart"
                        | "revtex4-2"
                        | "revtex4-1"
                        | "revtex4"
                        | "sigconf"
                        | "aa"
                        | "mnras"
                );
                let standard = matches!(cls_lower.as_str(), "article" | "report" | "book");
                self.eqtb.set_count(CountReg::STANDARD_CLASS, i32::from(standard), true);
                let cls_kind = match cls_lower.as_str() {
                    "ieeetran" | "ieeeconf" | "ieeecolor" => 1,
                    "revtex4-2" | "revtex4-1" | "revtex4" => 2,
                    "acmart" | "sigconf" => 3,
                    _ if conference => 4,
                    _ => 0,
                };
                self.eqtb.set_count(4238, cls_kind | if nonacm { 512 } else { 0 }, true);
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
                    let math_bits = match single_pkg {
                        "amsmath" | "mathtools" => math::MATH_PKG_AMSMATH,
                        // physics loads amsmath.
                        "physics" => math::MATH_PKG_AMSMATH | math::MATH_PKG_PHYSICS,
                        "amssymb" | "amsfonts" => math::MATH_PKG_AMSFONTS,
                        _ => 0,
                    };
                    if math_bits != 0 {
                        let v = self.eqtb.count(CountReg::MATH_PACKAGES) | math_bits;
                        self.eqtb.set_count(CountReg::MATH_PACKAGES, v, true);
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
                self.eqtb.set_count(4238, self.eqtb.count(4238) | 256, true);
                None
            }
            PrimId::MakeTitle
                if self.eqtb.count(CountReg::STANDARD_CLASS) != 0
                    && self.eqtb.count(CountReg::COLUMN_COUNT) >= 2
                    && self.interner.resolve(cs_id) == "maketitle" =>
            {
                // article.cls in two-column mode: \twocolumn[\@maketitle], the title block
                // set across the full text width above both columns.
                self.open_group();
                let full_tw = self.eqtb.dimen(DimenReg::FULL_TEXTWIDTH);
                self.eqtb.set_dimen(DimenReg::HSIZE, full_tw, false);
                let inner = self.interner.intern("__ferritex_maketitle");
                let end_id = self.interner.intern("__ferritex_endspanhdr");
                self.push_tokens(vec![
                    Token::new(TokenKind::ControlSeq(inner), span),
                    Token::new(TokenKind::ControlSeq(end_id), span),
                ]);
                Some(StomachCommand::SetColumns {
                    columns: 2,
                    spanning_header: true,
                })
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
                        proof: false,
                        span,
                    });
                }

                match env.as_str() {
                    "document" => {
                        if self.in_document {
                            self.env_stack.push(String::from("__nested_document"));
                            return None;
                        }
                        self.in_document = true;
                        if !self.at_begin_document_hooks.is_empty() {
                            let hooks = core::mem::take(&mut self.at_begin_document_hooks);
                            let mut combined = Vec::new();
                            for h in hooks {
                                combined.extend(h);
                            }
                            self.push_tokens(combined);
                        }
                        let (safe_offset, line) = self.current_safe_main_cursor();
                        return Some(StomachCommand::BeginDocument { safe_offset, line });
                    }
                    "abstract" => {
                        self.open_group();
                        self.env_stack.push(env.clone());
                        self.push_env_hook(&format!("__ftx_env_beg_{env}"));
                        return Some(StomachCommand::BeginAbstract { span });
                    }
                    "tabular" | "tabular*" | "tabularx" | "tabulary" | "longtable"
                    | "supertabular" | "mpsupertabular" | "xtabular" => {
                        if matches!(env.as_str(), "tabular*" | "tabularx" | "tabulary") {
                            let _ = self.read_braced_or_word_text();
                        }
                        let _ = self.try_read_bracket_tokens();
                        let col_spec = self.read_braced_or_word_text();
                        let (col_aligns, rows) = self.parse_latex_tabular(&col_spec, &env);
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
                    "deluxetable" | "deluxetable*" => {
                        let col_spec = self.read_braced_or_word_text();
                        let _ = self.try_read_bracket_tokens();
                        let (col_aligns, rows) = self.parse_deluxetable(&col_spec, &env);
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
                    "comment" | "filecontents" | "filecontents*" | "CCSXML" | "pspicture"
                    | "pspicture*" | "pgfpicture" | "forest" | "bchart" | "dependency"
                    | "tikzonimage" | "fmffile" => {
                        let _ = self.read_raw_verbatim_env(&env);
                        return None;
                    }
                    "equation" | "equation*" | "displaymath" | "align" | "align*" | "gather"
                    | "gather*" | "multline" | "multline*" | "flalign" | "flalign*"
                    | "eqnarray" | "eqnarray*" | "alignat" | "alignat*" | "xalignat"
                    | "xalignat*" | "xxalignat" | "IEEEeqnarray" | "IEEEeqnarray*"
                    | "numcases" | "subnumcases" | "empheq" | "dmath" | "dmath*" | "tikzcd" => {
                        if matches!(
                            env.as_str(),
                            "IEEEeqnarray" | "IEEEeqnarray*" | "empheq" | "tikzcd"
                        ) {
                            let _ = self.try_read_bracket_tokens();
                        }
                        if env.starts_with("alignat")
                            || env.starts_with("xalignat")
                            || env == "xxalignat"
                            || env.starts_with("IEEEeqnarray")
                            || env == "numcases"
                            || env == "subnumcases"
                            || env == "empheq"
                        {
                            let _ = self.read_braced_or_word_text();
                        }
                        self.in_hmode_hint = false;
                        let numbered = !env.ends_with('*')
                            && env != "displaymath"
                            && env != "xxalignat"
                            && env != "tikzcd";
                        let base = env.trim_end_matches('*');
                        let kind = match base {
                            "equation" | "displaymath" => DisplayKind::Single,
                            "gather" => DisplayKind::Gather,
                            "multline" => DisplayKind::Multline,
                            _ => DisplayKind::Align,
                        };
                        let (rows, menv) = self.scan_display(
                            math::MathEnd {
                                env: Some(env.clone()),
                                ..Default::default()
                            },
                            kind,
                            numbered,
                        );
                        let (safe_offset, line) = self.current_safe_main_cursor();
                        return Some(StomachCommand::DisplayMath {
                            rows,
                            kind,
                            from_bracket: false,
                            env: menv,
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
                            proof: false,
                            span,
                        });
                    }
                    "proof" | "IEEEproof" => {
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
                            proof: true,
                            span,
                        });
                    }
                    "math" => {
                        self.in_hmode_hint = true;
                        let formula = self.scan_inline_formula(math::MathEnd {
                            env: Some(String::from("math")),
                            ..Default::default()
                        });
                        return Some(StomachCommand::InlineMath {
                            formula,
                            color_rgba: self.eqtb.color_rgba(),
                            span,
                        });
                    }
                    "itemize" | "enumerate" | "description" | "compactitem" | "compactenum"
                    | "compactdesc" | "inparaenum" | "inparaitem" | "itemize*" | "enumerate*"
                    | "description*" => {
                        let is_enum_env = matches!(
                            env.as_str(),
                            "enumerate" | "enumerate*" | "compactenum" | "inparaenum"
                        );
                        let opt = self
                            .try_read_bracket_tokens()
                            .map(|t| self.tokens_to_plain_text(&t));
                        self.open_group();
                        let depth = self.eqtb.count(CountReg::ITEM_DEPTH) + 1;
                        self.eqtb.set_count(CountReg::ITEM_DEPTH, depth, false);
                        if is_enum_env {
                            self.eqtb.set_count(CountReg::ENUM_I, 0, false);
                            let style = opt
                                .as_deref()
                                .map(Self::parse_enumerate_label_style)
                                .unwrap_or(0);
                            self.eqtb
                                .set_count(CountReg::ENUM_LABEL_STYLE, style, false);
                        }
                        self.env_stack.push(if is_enum_env {
                            String::from("enumerate")
                        } else if env.contains("desc") {
                            String::from("description")
                        } else {
                            String::from("itemize")
                        });
                        return None;
                    }
                    "list" => {
                        let _default_lbl = self.read_macro_arg();
                        let decls = self.read_macro_arg();
                        self.open_group();
                        let depth = self.eqtb.count(CountReg::ITEM_DEPTH) + 1;
                        self.eqtb.set_count(CountReg::ITEM_DEPTH, depth, false);
                        self.env_stack.push(String::from("list"));
                        self.push_tokens(decls);
                        return None;
                    }
                    "wrapfigure" | "wraptable" => {
                        let _lines = self.try_read_bracket_tokens();
                        let _place = self.read_braced_or_word_text();
                        let _overhang = self.try_read_bracket_tokens();
                        let w_toks = self.read_macro_arg();
                        let w_str = self.tokens_to_serialized_tex(&w_toks);
                        let sub_w = self.parse_dimen_from_str(&w_str);
                        self.open_group();
                        if sub_w.sp() > 0 {
                            self.eqtb.set_dimen(DimenReg::HSIZE, sub_w, false);
                        }
                        self.env_stack.push(env);
                        return Some(StomachCommand::BeginFloat {
                            placement_spec: String::from("h"),
                            spanning: false,
                            top_rule: false,
                        });
                    }
                    "multicols" | "multicols*" => {
                        let cols = self
                            .read_braced_or_word_text()
                            .trim()
                            .parse::<u8>()
                            .unwrap_or(2)
                            .clamp(1, 2);
                        let _pre = self.try_read_bracket_tokens();
                        self.open_group();
                        self.env_stack.push(env);
                        return Some(StomachCommand::SetColumns {
                            columns: cols,
                            spanning_header: false,
                        });
                    }
                    "adjustbox" => {
                        let _cfg = self.read_macro_arg();
                        self.open_group();
                        self.env_stack.push(env);
                        return None;
                    }
                    "flushleft" | "FlushLeft" => {
                        self.open_group();
                        self.env_stack.push(env);
                        let fil = GlueSpec {
                            width: Scaled::ZERO,
                            stretch: Scaled::ONE_PT,
                            stretch_order: GlueOrder::Fil,
                            shrink: Scaled::ZERO,
                            shrink_order: GlueOrder::Normal,
                        };
                        self.eqtb.set_skip(SkipReg::LEFT_SKIP, GlueSpec::ZERO, false);
                        self.eqtb.set_skip(SkipReg::RIGHT_SKIP, fil, false);
                        self.eqtb.set_dimen(DimenReg::PARINDENT, Scaled::ZERO, false);
                        return None;
                    }
                    "flushright" | "FlushRight" => {
                        self.open_group();
                        self.env_stack.push(env);
                        let fil = GlueSpec {
                            width: Scaled::ZERO,
                            stretch: Scaled::ONE_PT,
                            stretch_order: GlueOrder::Fil,
                            shrink: Scaled::ZERO,
                            shrink_order: GlueOrder::Normal,
                        };
                        self.eqtb.set_skip(SkipReg::LEFT_SKIP, fil, false);
                        self.eqtb.set_skip(SkipReg::RIGHT_SKIP, GlueSpec::ZERO, false);
                        self.eqtb.set_dimen(DimenReg::PARINDENT, Scaled::ZERO, false);
                        return None;
                    }
                    "subequations"
                    | "titlepage"
                    | "frontmatter"
                    | "quote"
                    | "quotation"
                    | "verse"
                    | "sloppypar"
                    | "framed"
                    | "shaded"
                    | "tcolorbox"
                    | "threeparttable"
                    | "tablenotes"
                    | "landscape"
                    | "spacing"
                    | "IEEEbiography"
                    | "IEEEbiographynophoto"
                    | "keyword"
                    | "keywords"
                    | "IEEEkeywords"
                    | "AMS"
                    | "widetext"
                    | "ruledtabular"
                    | "@twocolumnfalse"
                    | "trivlist"
                    | "indented"
                    | "icmlauthorlist"
                    | "acronym"
                    | "tabbing"
                    | "addmargin"
                    | "CJK"
                    | "CJK*"
                    | "savenotes"
                    | "NoHyper"
                    | "linenomath"
                    | "linenomath*"
                    | "mdframed"
                    | "adjustwidth"
                    | "adjustwidth*"
                    | "singlespace"
                    | "onehalfspace"
                    | "doublespace"
                    | "displayquote"
                    | "blockquote"
                    | "alltt"
                    | "turn"
                    | "rotate"
                    | "sideways"
                    | "turnpage"
                    | "textblock"
                    | "textblock*"
                    | "biography"
                    | "TitlePage"
                    | "IAENGkeywords"
                    | "bibunit"
                    | "bibdiv"
                    | "mathpar"
                    | "program"
                    | "floatrow"
                    | "bytefield" => {
                        if matches!(
                            env.as_str(),
                            "tcolorbox"
                                | "tablenotes"
                                | "IEEEbiography"
                                | "acronym"
                                | "addmargin"
                                | "mdframed"
                                | "biography"
                                | "bibunit"
                                | "floatrow"
                                | "bytefield"
                        ) {
                            let _ = self.try_read_bracket_tokens();
                        }
                        if matches!(
                            env.as_str(),
                            "spacing"
                                | "IEEEbiography"
                                | "IEEEbiographynophoto"
                                | "addmargin"
                                | "turn"
                                | "rotate"
                                | "biography"
                                | "bytefield"
                        ) {
                            let _ = self.read_braced_or_word_text();
                        }
                        if matches!(env.as_str(), "CJK" | "CJK*" | "adjustwidth" | "adjustwidth*") {
                            let _ = self.read_braced_or_word_text();
                            let _ = self.read_braced_or_word_text();
                        }
                        if matches!(env.as_str(), "textblock" | "textblock*") {
                            let _ = self.read_braced_or_word_text();
                            let _ = self.try_read_bracket_tokens();
                            let _ = self.try_read_paren_text();
                        }
                        self.open_group();
                        self.env_stack.push(env.clone());
                        if matches!(
                            env.as_str(),
                            "keyword" | "keywords" | "IEEEkeywords" | "AMS" | "IAENGkeywords"
                        ) {
                            self.push_scantokens_str("\\par\\noindent\\textbf{Keywords: }", span);
                        }
                        self.push_env_hook(&format!("__ftx_env_beg_{env}"));
                        return None;
                    }
                    "acknowledgments" | "acknowledgements" | "acknowledgment"
                    | "acknowledgement" | "Acknowledgement" | "Acknowledgements" | "ack"
                    | "acks" => {
                        self.open_group();
                        self.env_stack.push(env);
                        let (safe_offset, line) = self.current_safe_main_cursor();
                        return Some(StomachCommand::SectionHeading {
                            level: 2,
                            number: None,
                            title: String::from("Acknowledgments"),
                            span,
                            safe_offset,
                            line,
                        });
                    }
                    "biblist" => {
                        let _ = self.consume_optional_star();
                        let _ = self.try_read_bracket_tokens();
                        self.open_group();
                        self.env_stack.push(env);
                        let (safe_offset, line) = self.current_safe_main_cursor();
                        return Some(StomachCommand::SectionHeading {
                            level: 1,
                            number: None,
                            title: String::from("References"),
                            span,
                            safe_offset,
                            line,
                        });
                    }
                    "picture" => {
                        let _ = self.try_read_paren_text();
                        let _ = self.try_read_paren_text();
                        self.open_group();
                        self.env_stack.push(env);
                        return None;
                    }
                    "overpic" => {
                        let opt_s = self
                            .try_read_bracket_tokens()
                            .map(|t| self.tokens_to_serialized_tex(&t))
                            .unwrap_or_default();
                        let raw_file = self.read_braced_or_word_text();
                        self.open_group();
                        self.env_stack.push(env);
                        self.in_hmode_hint = true;
                        return Some(self.build_includegraphics_cmd(&opt_s, &raw_file, span));
                    }
                    "restatable" | "restatable*" => {
                        let opt_note = self
                            .try_read_bracket_tokens()
                            .map(|t| self.tokens_to_plain_text(&t));
                        let inner_env = self.read_braced_or_word_text();
                        let macro_name = self.read_braced_or_word_text();
                        let mclean = macro_name.trim().trim_start_matches('\\');
                        if !mclean.is_empty() {
                            self.define_simple_macro(mclean, 0, "", span);
                        }
                        self.open_group();
                        let n = self.eqtb.count(CountReg::THEOREM_NO) + 1;
                        self.eqtb.set_count(CountReg::THEOREM_NO, n, true);
                        self.last_ref_value = n.to_string();
                        let cap = {
                            let mut c = inner_env.trim().chars();
                            match c.next() {
                                Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
                                None => String::from("Theorem"),
                            }
                        };
                        let header = match opt_note {
                            Some(note) if !note.is_empty() => format!("{cap} {n} ({note})."),
                            _ => format!("{cap} {n}."),
                        };
                        let fk = self.apply_font_style_transform(FontStyle::Italic);
                        self.eqtb.set_font(fk, false);
                        self.env_stack.push(env);
                        return Some(StomachCommand::BeginTheoremLike {
                            header,
                            italic_body: true,
                            proof: false,
                            span,
                        });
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
                    "subfigure" | "subtable" | "minipage" | "boxedminipage" | "varwidth" => {
                        let _pos = self.try_read_bracket_tokens();
                        let _ht = self.try_read_bracket_tokens();
                        let _inner = self.try_read_bracket_tokens();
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
                    "figure" | "figure*" | "table" | "table*" | "algorithm" | "algorithm*"
                    | "algorithm2e" | "algorithm2e*" | "sidewaysfigure" | "sidewaysfigure*"
                    | "sidewaystable" | "sidewaystable*" | "SCfigure" | "SCfigure*"
                    | "SCtable" | "SCtable*" | "listing" | "listing*" => {
                        if env.starts_with("SC") {
                            let _ = self.try_read_bracket_tokens();
                        }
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
                    "verbatim" | "verbatim*" | "Verbatim" | "BVerbatim" | "LVerbatim"
                    | "lstlisting" | "minted" => {
                        self.in_hmode_hint = false;
                        if matches!(env.as_str(), "Verbatim" | "BVerbatim" | "LVerbatim") {
                            let _ = self.try_read_raw_lstlisting_brackets();
                        }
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
                        if let Some(env_cs) = self.interner.lookup(&env) {
                            if self.is_cs_defined_not_relax(env_cs) {
                                self.open_group();
                                self.env_stack.push(env.clone());
                                self.push_env_hook(&format!("__ftx_env_beg_{env}"));
                                self.push_tokens(vec![Token::new(
                                    TokenKind::ControlSeq(env_cs),
                                    span,
                                )]);
                                return None;
                            }
                        }
                        if let Some((title_label, italic_body)) = Self::fallback_theorem_env(&env) {
                            let numbered = !env.ends_with('*');
                            let opt_note = self
                                .try_read_bracket_tokens()
                                .map(|t| self.tokens_to_plain_text(&t));
                            self.open_group();
                            let base_hdr = if numbered {
                                let n = self.eqtb.count(CountReg::THEOREM_NO) + 1;
                                self.eqtb.set_count(CountReg::THEOREM_NO, n, true);
                                self.last_ref_value = n.to_string();
                                self.last_ref_kind = String::from(title_label);
                                format!("{title_label} {n}")
                            } else {
                                String::from(title_label)
                            };
                            let header = match opt_note {
                                Some(note) if !note.is_empty() => format!("{base_hdr} ({note})."),
                                _ => format!("{base_hdr}."),
                            };
                            if italic_body {
                                let fk = self.apply_font_style_transform(FontStyle::Italic);
                                self.eqtb.set_font(fk, false);
                            }
                            self.env_stack.push(env.clone());
                            self.push_env_hook(&format!("__ftx_env_beg_{env}"));
                            return Some(StomachCommand::BeginTheoremLike {
                                header,
                                italic_body,
                                proof: false,
                                span,
                            });
                        }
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
                    if let Some(pos) = self.env_stack.iter().rposition(|e| e == "__nested_document")
                    {
                        self.env_stack.remove(pos);
                        for frame in self.input_stack.iter_mut().rev() {
                            if frame.force_eof() {
                                break;
                            }
                        }
                        return None;
                    }
                    return Some(StomachCommand::EndDocument);
                }
                if let Some(pos) = self.env_stack.iter().rposition(|e| e == &env) {
                    self.env_stack.remove(pos);
                }
                self.push_env_hook(&format!("__ftx_env_end_{env}"));
                if env == "abstract" {
                    // latex.ltx \end: the environment's end code (\endquotation's \par) runs
                    // inside the group; the \endgroup follows.
                    let eg = self.interner.intern("__ferritex_endgroup");
                    self.push_tokens(vec![Token::new(TokenKind::ControlSeq(eg), span)]);
                    return Some(StomachCommand::EndAbstract { span });
                }
                if let Some(end_cs) = self.interner.lookup(&format!("end{env}")) {
                    if self.is_cs_defined_not_relax(end_cs) {
                        let eg = self.interner.intern("__ferritex_endgroup");
                        self.push_tokens(vec![
                            Token::new(TokenKind::ControlSeq(end_cs), span),
                            Token::new(TokenKind::ControlSeq(eg), span),
                        ]);
                        return None;
                    }
                }
                self.close_group();
                if self.theorem_defs.contains_key(&env) || Self::fallback_theorem_env(&env).is_some()
                {
                    return Some(StomachCommand::EndTheoremLike {
                        qed_box: false,
                        span,
                    });
                }
                match env.as_str() {
                    "abstract" => Some(StomachCommand::EndAbstract { span }),
                    "titlepage" => {
                        let (safe_offset, line) = self.current_safe_main_cursor();
                        Some(StomachCommand::NewPage {
                            clear_page: true,
                            safe_offset,
                            line,
                        })
                    }
                    "proof" | "IEEEproof" => Some(StomachCommand::EndTheoremLike {
                        qed_box: true,
                        span,
                    }),
                    "theorem" | "lemma" | "proposition" | "corollary" | "definition" | "remark"
                    | "restatable" | "restatable*" => {
                        Some(StomachCommand::EndTheoremLike {
                            qed_box: false,
                            span,
                        })
                    }
                    "center" => Some(StomachCommand::SetCentering(false)),
                    "subfigure" | "subtable" | "minipage" | "boxedminipage" | "varwidth" => {
                        Some(StomachCommand::EndSubfigure { span })
                    }
                    "figure" | "figure*" | "table" | "table*" | "algorithm" | "algorithm*"
                    | "algorithm2e" | "algorithm2e*" | "sidewaysfigure" | "sidewaysfigure*"
                    | "sidewaystable" | "sidewaystable*" | "wrapfigure" | "wraptable"
                    | "SCfigure" | "SCfigure*" | "SCtable" | "SCtable*" | "listing"
                    | "listing*" => {
                        Some(StomachCommand::EndFloat {
                            glue: GlueSpec::fixed(Scaled::from_pt_f64(6.0)),
                            bottom_rule: env.starts_with("algorithm"),
                            span,
                        })
                    }
                    "multicols" | "multicols*" => Some(StomachCommand::SetColumns {
                        columns: 1,
                        spanning_header: false,
                    }),
                    "itemize" | "enumerate" | "description" | "compactitem" | "compactenum"
                    | "compactdesc" | "inparaenum" | "inparaitem" | "itemize*" | "enumerate*"
                    | "description*" | "list" => {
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
                let list_kind = self
                    .env_stack
                    .iter()
                    .rev()
                    .find(|e| matches!(e.as_str(), "itemize" | "enumerate" | "description" | "list"))
                    .map(|s| s.as_str())
                    .unwrap_or("itemize");
                let marker = if let Some(c) = custom {
                    c
                } else if list_kind == "enumerate" {
                    let n = self.eqtb.count(CountReg::ENUM_I) + 1;
                    self.eqtb.set_count(CountReg::ENUM_I, n, false);
                    Self::format_enumerate_item(n, self.eqtb.count(CountReg::ENUM_LABEL_STYLE))
                } else if list_kind == "description" {
                    String::new()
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
                // latex.ltx \DeclareTextFontCommand: {\switch \check@icl #1 \check@icr}, where
                // both checks are \maybe@ic (the right one after the group); \text@command
                // drops them for an empty or blank argument and \nocorr at either end.
                let blank = body.iter().all(|t| {
                    matches!(t.kind, TokenKind::Char { cat: CatCode::Space, .. })
                });
                let nocorr_id = self.interner.intern("nocorr");
                let is_nocorr = |t: Option<&Token>| {
                    t.is_some_and(|t| t.kind == TokenKind::ControlSeq(nocorr_id))
                };
                let (left_ic, right_ic) = if blank {
                    (false, false)
                } else {
                    let first = is_nocorr(body.first());
                    let last = body.len() > 1 && is_nocorr(body.last());
                    match (first, last) {
                        (true, false) => (false, true),
                        (true, true) => (false, false),
                        (false, true) => (true, false),
                        (false, false) => (true, true),
                    }
                };
                let ic_id = self.interner.intern("__ferritex_maybe_ic");
                let ic = Token::new(TokenKind::ControlSeq(ic_id), span);
                let mut seq = Vec::with_capacity(body.len() + 5);
                seq.push(lbrace);
                seq.push(Token::new(TokenKind::ControlSeq(sw_id), span));
                if left_ic {
                    seq.push(ic);
                }
                seq.extend(body);
                seq.push(rbrace);
                if right_ic && self.in_hmode_hint {
                    seq.push(ic);
                }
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
                self.set_latex_size(LatexSize::Tiny);
                None
            }
            PrimId::SizeScript => {
                self.set_latex_size(LatexSize::Script);
                None
            }
            PrimId::SizeFootnote => {
                self.set_latex_size(LatexSize::Footnote);
                None
            }
            PrimId::SizeSmall => {
                self.set_latex_size(LatexSize::Small);
                None
            }
            PrimId::SizeNormal => {
                self.set_latex_size(LatexSize::Normal);
                None
            }
            PrimId::SizeLarge1 => {
                self.set_latex_size(LatexSize::Large);
                None
            }
            PrimId::SizeLarge2 => {
                self.set_latex_size(LatexSize::Large2);
                None
            }
            PrimId::SizeLarge3 => {
                self.set_latex_size(LatexSize::Large3);
                None
            }
            PrimId::SizeHuge1 => {
                self.set_latex_size(LatexSize::Huge);
                None
            }
            PrimId::SizeHuge2 => {
                self.set_latex_size(LatexSize::Huge2);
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
            PrimId::UseTikzLibrary => {
                // `\usetikzlibrary{positioning,calc}`: the emulator has no library modules.
                let _ = self.read_braced_or_word_text();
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
                let url = self.read_verbatim_url_arg(false);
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
                let url = self.read_verbatim_url_arg(true);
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
                let mut skipped = Vec::new();
                let mut opened_brace = false;
                while let Some(t) = self.next_raw_token() {
                    match t.kind {
                        TokenKind::Char {
                            cat: CatCode::Space,
                            ..
                        } => skipped.push(t),
                        TokenKind::Char {
                            cat: CatCode::BeginGroup,
                            ..
                        } => {
                            opened_brace = true;
                            stmt_toks = self.read_balanced_group_already_opened();
                            break;
                        }
                        _ => {
                            skipped.push(t);
                            self.push_tokens(skipped);
                            break;
                        }
                    }
                }
                if !opened_brace {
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
                let val_toks = self.read_macro_arg();
                let val_txt = self.tokens_to_serialized_tex(&val_toks);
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
                                if idx as usize == DimenReg::FULL_TEXTWIDTH
                                    && self.eqtb.count(CountReg::COLUMN_COUNT) <= 1
                                    && next.sp() > 0
                                {
                                    let pw = self.eqtb.dimen(DimenReg::PDF_PAGE_WIDTH);
                                    self.eqtb.set_dimen(DimenReg::HSIZE, next, false);
                                    if pw > next {
                                        self.eqtb.set_dimen(
                                            DimenReg::HOFFSET,
                                            Scaled::from_sp((pw.sp() - next.sp()) / 2),
                                            false,
                                        );
                                    }
                                }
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
                let reg = self.ensure_latex_counter(cname.trim());
                let next = if prim == PrimId::AddToCounter {
                    self.eqtb.count(reg) + val
                } else {
                    val
                };
                self.eqtb.set_count(reg, next, true);
                None
            }
            PrimId::StepCounter => {
                let cname = self.read_braced_or_word_text();
                let reg = self.ensure_latex_counter(cname.trim());
                let next = self.eqtb.count(reg) + 1;
                self.eqtb.set_count(reg, next, true);
                self.last_ref_value = next.to_string();
                None
            }
            // §1224 `register`: `\count<n>=...` etc.
            PrimId::Count | PrimId::Dimen | PrimId::Skip | PrimId::Muskip => {
                let global = self.take_global_flag();
                let level = match prim {
                    PrimId::Count => Level::Int,
                    PrimId::Dimen => Level::Dimen,
                    PrimId::Skip => Level::Glue,
                    _ => Level::Mu,
                };
                self.assign_register_prim(level, global);
                None
            }
            // §1226 `toks_register`
            PrimId::Toks => {
                let global = self.take_global_flag();
                let slot = reg_slot(self.scan_register_num());
                self.assign_toks(slot, global);
                None
            }
            PrimId::Mark => {
                // tex.web §1101: scan_toks(false, true).
                let exp = self.scan_toks_expanded();
                self.marks_store.insert(0, exp);
                None
            }
            PrimId::Marks => {
                let cls = self.read_integer().max(0) as usize;
                let exp = self.scan_toks_expanded();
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
                let n = self.read_integer().max(0) as usize;
                // tex.web §1248: `get_node(2n+1)` for the shape overflows main memory first.
                if n.saturating_mul(2).saturating_add(1) > self.guard.limits.main_memory {
                    self.overflow("main memory size", self.guard.limits.main_memory);
                    return None;
                }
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
                let star = self.consume_optional_star();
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
                let op_toks = self.read_macro_arg();
                if let Some(name_id) = target_cs {
                    let op_cs = self
                        .interner
                        .intern(if star { "operatorname*" } else { "operatorname" });
                    let mut body = Vec::with_capacity(op_toks.len() + 3);
                    body.push(Token::new(TokenKind::ControlSeq(op_cs), span));
                    body.push(Token::new(
                        TokenKind::Char {
                            ch: '{',
                            cat: CatCode::BeginGroup,
                        },
                        span,
                    ));
                    body.extend(op_toks);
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
                    self.maybe_collect_macros();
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
                    let reg = if self.next_custom_counter < CountReg::CUSTOM_COUNTER_LIMIT {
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
                        self.push_frame(InputFrame::from_source(fid, bytes, 0, 1));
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
                // An accent over nothing (`\^{}`) is the accent character alone.
                let combined = match (acc_name.as_str(), base_str.trim().is_empty()) {
                    ("^", true) => '\u{02c6}',
                    ("~", true) => '\u{02dc}',
                    _ => apply_latex_accent(&acc_name, base_ch),
                };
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
                    // \dag, \ddag, \S, \P are \textdagger & co.: TS1 since LaTeX 2020.
                    let font = if matches!(gname, "dag" | "ddag" | "S" | "P") {
                        self.ts1_font()
                    } else {
                        self.eqtb.font()
                    };
                    return Some(StomachCommand::Char {
                        ch,
                        font,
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
                let (rows, env) = self.scan_display(
                    math::MathEnd {
                        bracket: true,
                        ..Default::default()
                    },
                    DisplayKind::Single,
                    false,
                );
                let (safe_offset, line) = self.current_safe_main_cursor();
                Some(StomachCommand::DisplayMath {
                    rows,
                    kind: DisplayKind::Single,
                    from_bracket: true,
                    env,
                    color_rgba: self.eqtb.color_rgba(),
                    span,
                    safe_offset,
                    line,
                })
            }
            PrimId::OpenInlineMath => {
                self.in_hmode_hint = true;
                let formula = self.scan_inline_formula(math::MathEnd {
                    paren: true,
                    ..Default::default()
                });
                Some(StomachCommand::InlineMath {
                    formula,
                    color_rgba: self.eqtb.color_rgba(),
                    span,
                })
            }
            PrimId::EscapedChar if self.interner.resolve(cs_id) == "_" => {
                // \_ is \textunderscore: \leavevmode\kern.06em\vbox{\hrule\@width.3em}.
                self.in_hmode_hint = true;
                self.push_scantokens_str("\\kern.06em\\vbox{\\hrule width.3em}", span);
                None
            }
            PrimId::EscapedChar if self.interner.resolve(cs_id) == "$" => {
                // \$ is \textdollar, from TS1 since LaTeX 2020.
                self.in_hmode_hint = true;
                let font = self.ts1_font();
                Some(StomachCommand::Char {
                    ch: '$',
                    font,
                    color_rgba: self.eqtb.color_rgba(),
                    span,
                })
            }
            PrimId::EscapedChar => {
                let name = self.interner.resolve(cs_id);
                let ch = name.chars().next().unwrap_or(' ');
                self.in_hmode_hint = true;
                if ch == ' ' {
                    // `\ ` (tex.web §1041 `append_normal_space`): \spaceskip or the font's
                    // interword glue, whatever the space factor.
                    let space_skip = self.eqtb.skip(SkipReg::SPACE_SKIP);
                    let glue = if space_skip == GlueSpec::ZERO {
                        self.fonts.space_glue(self.eqtb.font())
                    } else {
                        space_skip
                    };
                    Some(StomachCommand::HSkip { glue, span })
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
                // latex.ltx: \TeX = T\kern-.1667em\lower.5ex\hbox{E}\kern-.125emX\@
                self.in_hmode_hint = true;
                self.push_scantokens_str("T\\kern-.1667em\\lower.5ex\\hbox{E}\\kern-.125emX\\@", span);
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
                // latex.ltx: L\kern-.36em{\sbox\z@ T\vbox to\ht\z@{\hbox{<\sf@size> A}\vss}}
                // \kern-.15em\TeX, with \sf@size the script size (\scriptsize).
                self.in_hmode_hint = true;
                self.push_scantokens_str(
                    "L\\kern-.36em{\\setbox0\\hbox{T}\\vbox to\\ht0{\\hbox{\\scriptsize A}\\vss}}\\kern-.15em\\TeX",
                    span,
                );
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
                    self.push_frame(InputFrame::from_source(fid, bytes, 0, 1));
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
                        // U+001E marks an affiliation row (set in italics).
                        self.author_text.push('\u{1E}');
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
            PrimId::SiNum | PrimId::SiUnit | PrimId::SiQty
                if !self.in_math && !self.interner.resolve(cs_id).ends_with("range") =>
            {
                // siunitx sets numbers and units in math (`number-mode = math`,
                // `unit-mode = math`), also in text.
                self.in_hmode_hint = true;
                let formula = self.math_command_as_formula(cs_id, span);
                Some(StomachCommand::InlineMath {
                    formula,
                    color_rgba: self.eqtb.color_rgba(),
                    span,
                })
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
                        format!("{v1}\\,{u_s} to {v2}\\,{u_s}")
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
                        format!("{v_s}\\,{u_s}")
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
                self.in_hmode_hint = true;
                let formula = self.math_command_as_formula(cs_id, span);
                Some(StomachCommand::InlineMath {
                    formula,
                    color_rgba: self.eqtb.color_rgba(),
                    span,
                })
            }
            PrimId::SwitchEm => {
                let cur = self.eqtb.font();
                let next_style = match cur.style {
                    FontStyle::Italic => FontStyle::Roman,
                    FontStyle::BoldItalic => FontStyle::Bold,
                    FontStyle::Bold => FontStyle::BoldItalic,
                    _ => FontStyle::Italic,
                };
                self.eqtb
                    .set_font(FontKey::styled(next_style, cur.size_sp), false);
                None
            }
            PrimId::SwitchFontMisc => {
                let name = self.bound_prim_name(cs_id);
                let cur = self.eqtb.font();
                let next_style = match name {
                    "upshape" => match cur.style {
                        FontStyle::BoldItalic | FontStyle::Bold => FontStyle::Bold,
                        _ => FontStyle::Roman,
                    },
                    "mdseries" => match cur.style {
                        FontStyle::BoldItalic | FontStyle::Italic => FontStyle::Italic,
                        _ => FontStyle::Roman,
                    },
                    _ => FontStyle::Roman,
                };
                self.eqtb
                    .set_font(FontKey::styled(next_style, cur.size_sp), false);
                None
            }
            PrimId::TextWrapPass => {
                let name = self.bound_prim_name(cs_id);
                let body = self.read_macro_arg();
                if name == "MakeLowercase" {
                    let s = self.tokens_to_plain_text(&body).to_lowercase();
                    self.push_tokens(Self::str_to_other_tokens(&s, span));
                } else if name == "ensuremath" {
                    if self.in_math {
                        self.push_tokens(body);
                    } else {
                        let mut wrapped = Vec::with_capacity(body.len() + 2);
                        wrapped.push(Token::new(
                            TokenKind::Char {
                                ch: '$',
                                cat: CatCode::MathShift,
                            },
                            span,
                        ));
                        wrapped.extend(body);
                        wrapped.push(Token::new(
                            TokenKind::Char {
                                ch: '$',
                                cat: CatCode::MathShift,
                            },
                            span,
                        ));
                        self.push_tokens(wrapped);
                    }
                } else {
                    let mut wrapped = Vec::with_capacity(body.len() + 2);
                    wrapped.push(Token::new(
                        TokenKind::Char {
                            ch: '{',
                            cat: CatCode::BeginGroup,
                        },
                        span,
                    ));
                    wrapped.extend(body);
                    wrapped.push(Token::new(
                        TokenKind::Char {
                            ch: '}',
                            cat: CatCode::EndGroup,
                        },
                        span,
                    ));
                    self.push_tokens(wrapped);
                }
                None
            }
            PrimId::NewEnvironment => {
                let mode = match self.bound_prim_name(cs_id) {
                    "renewenvironment" => 1u8,
                    "provideenvironment" => 2u8,
                    _ => 0u8,
                };
                self.handle_newenvironment(mode);
                None
            }
            PrimId::NewCounter => {
                let name = self.bound_prim_name(cs_id);
                let _ = self.consume_optional_star();
                if name == "newcounter" {
                    let cname = self.read_braced_or_word_text();
                    let _within = self.try_read_bracket_tokens();
                    let _ = self.ensure_latex_counter(cname.trim());
                } else {
                    let _ = self.try_read_bracket_tokens();
                    let _c1 = self.read_braced_or_word_text();
                    if name != "counterwithout" {
                        let _c2 = self.read_braced_or_word_text();
                    } else if self.peek_is_begin_group() {
                        let _c2 = self.read_braced_or_word_text();
                    }
                }
                None
            }
            PrimId::PrintCounter => {
                let kind = self.bound_prim_name(cs_id);
                let cname = self.read_braced_or_word_text();
                let val = self.read_latex_counter_value(cname.trim());
                let text = Self::format_counter_style(kind, val);
                self.push_tokens(Self::str_to_other_tokens(&text, span));
                None
            }
            PrimId::Xspace => {
                if let Some(next) = self.next_expanded_token() {
                    let no_space = match next.kind {
                        TokenKind::Char {
                            cat: CatCode::Space | CatCode::EndGroup,
                            ..
                        } => true,
                        TokenKind::Char { ch, .. } => matches!(
                            ch,
                            '.' | ',' | ';' | ':' | '!' | '?' | '\'' | ')' | ']' | '}' | '-' | '/' | '~'
                        ),
                        _ => false,
                    };
                    self.back_input(next);
                    if !no_space {
                        self.in_hmode_hint = true;
                        return Some(StomachCommand::Space {
                            font: self.eqtb.font(),
                            non_breaking: false,
                            span,
                        });
                    }
                }
                None
            }
            PrimId::LatexNoopZero => {
                let name = self.bound_prim_name(cs_id);
                if name == "urlprefix" {
                    self.in_hmode_hint = true;
                    self.push_tokens(Self::str_to_other_tokens("URL ", span));
                }
                None
            }
            PrimId::LatexNoopOptOneArg => {
                let name = self.bound_prim_name(cs_id);
                let _ = self.consume_optional_star();
                let _ = self.try_read_bracket_tokens();
                if !matches!(
                    name,
                    "allowdisplaybreaks" | "displaybreak" | "linebreak" | "nolinebreak" | "nopagebreak"
                ) {
                    let _ = self.read_macro_arg();
                }
                None
            }
            PrimId::LatexNoopTwoArgs => {
                let name = self.bound_prim_name(cs_id);
                let _ = self.consume_optional_star();
                let _ = self.read_macro_arg();
                let _ = self.try_read_bracket_tokens();
                let _ = self.try_read_bracket_tokens();
                let _ = self.read_macro_arg();
                if matches!(
                    name,
                    "DeclareGraphicsRule" | "addcontentsline" | "newfloat" | "crefname" | "Crefname"
                ) {
                    let _ = self.read_macro_arg();
                    if name == "newfloat" {
                        let _ = self.try_read_bracket_tokens();
                    }
                }
                None
            }
            PrimId::LatexBoxCmd => self.handle_latex_box_cmd(cs_id, span),
            PrimId::AuthorMeta => self.handle_author_meta_cmd(cs_id, span),
            PrimId::MultiRow => {
                let name = self.bound_prim_name(cs_id);
                if name == "makecell" {
                    let _ = self.consume_optional_star();
                    let _ = self.try_read_bracket_tokens();
                    let body = self.read_macro_arg();
                    self.push_tokens(body);
                } else if name == "multicolumn" {
                    let _n = self.read_macro_arg();
                    let _align = self.read_macro_arg();
                    let body = self.read_macro_arg();
                    self.push_tokens(body);
                } else {
                    // `\multirow[vpos]{nrows}[bigstruts]{width}[vmove]{text}`
                    let _ = self.try_read_bracket_tokens();
                    let _nrows = self.read_macro_arg();
                    let _ = self.try_read_bracket_tokens();
                    let _width = self.read_macro_arg();
                    let _ = self.try_read_bracket_tokens();
                    let body = self.read_macro_arg();
                    self.push_tokens(body);
                }
                None
            }
            PrimId::SubFloat => {
                let name = self.bound_prim_name(cs_id);
                if name == "captionof" {
                    let _ = self.consume_optional_star();
                    let kind = self.read_braced_or_word_text();
                    let _ = self.try_read_bracket_tokens();
                    let body = self.read_macro_arg();
                    let is_tab = kind.trim().starts_with("table");
                    let reg = if is_tab {
                        CountReg::TABLE_NO
                    } else {
                        CountReg::FIGURE_NO
                    };
                    let n = self.eqtb.count(reg) + 1;
                    self.eqtb.set_count(reg, n, true);
                    self.last_ref_value = n.to_string();
                    self.last_ref_kind = String::from(if is_tab { "Table" } else { "Figure" });
                    let prefix = if is_tab {
                        format!("Table {n}: ")
                    } else {
                        format!("Figure {n}: ")
                    };
                    let mut seq = Self::str_to_tokens(&format!("\\par\\noindent\\textbf{{{prefix}}}"), span);
                    seq.extend(body);
                    seq.extend(Self::str_to_tokens("\\par", span));
                    self.push_tokens(seq);
                    return None;
                }
                // `\subfloat[list_cap][subcap]{body}` or `\subfigure[subcap]{body}`
                let opt1 = self.try_read_bracket_tokens();
                let opt2 = self.try_read_bracket_tokens();
                let subcap = opt2.or(opt1);
                let body = self.read_macro_arg();
                let sub_idx = self.eqtb.count(CountReg::ENUM_I) + 1;
                self.eqtb.set_count(CountReg::ENUM_I, sub_idx, true);
                let letter = ((b'a' + ((sub_idx - 1).clamp(0, 25) as u8)) as char).to_string();
                let mut seq = Vec::with_capacity(body.len() + 16);
                seq.push(Token::new(
                    TokenKind::Char {
                        ch: '{',
                        cat: CatCode::BeginGroup,
                    },
                    span,
                ));
                seq.extend(body);
                if let Some(cap_toks) = subcap {
                    if !cap_toks.is_empty() {
                        seq.extend(Self::str_to_other_tokens(&format!(" ({letter}) "), span));
                        seq.extend(cap_toks);
                    }
                }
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
            PrimId::EpsFig => {
                // `\epsfig{file=foo.eps,width=3in}` / `\psfig{figure=foo.eps,width=3in}`
                let spec = self.read_braced_or_word_text();
                let mut file_name = String::new();
                let mut rest_opts = Vec::new();
                for kv in spec.split(',') {
                    let trimmed = kv.trim();
                    if let Some((k, v)) = trimmed.split_once('=') {
                        let kt = k.trim();
                        if matches!(kt, "file" | "figure") {
                            file_name = v.trim().to_string();
                        } else {
                            rest_opts.push(trimmed.to_string());
                        }
                    }
                }
                if file_name.is_empty() {
                    return None;
                }
                self.in_hmode_hint = true;
                Some(self.build_includegraphics_cmd(&rest_opts.join(","), &file_name, span))
            }
            PrimId::DeclarePairedDelimiter => {
                let is_x = self.bound_prim_name(cs_id).ends_with('X');
                let target_toks = self.read_macro_arg();
                let mut target_id = None;
                for t in target_toks {
                    if let Some(id) = self.token_to_definable_cs(t) {
                        target_id = Some(id);
                        break;
                    }
                }
                let param_count = if is_x {
                    self.try_read_bracket_tokens()
                        .and_then(|t| self.tokens_to_plain_text(&t).trim().parse::<u8>().ok())
                        .unwrap_or(1)
                } else {
                    1
                };
                let l_delim = self.read_macro_arg();
                let r_delim = self.read_macro_arg();
                let inner_body = if is_x {
                    self.read_macro_arg()
                } else {
                    vec![Token::new(TokenKind::ParamSlot(1), span)]
                };
                if let Some(name_id) = target_id {
                    let mut raw = Vec::new();
                    raw.extend(l_delim);
                    raw.extend(inner_body);
                    raw.extend(r_delim);
                    let body = Self::compile_param_slots(&raw);
                    let mid = self.macros.alloc(MacroDef {
                        name: name_id,
                        param_count,
                        prefix_tokens: Vec::new(),
                        param_delimiters: vec![Vec::new(); param_count as usize],
                        optional_default: None,
                        long: false,
                        outer: false,
                        protected: false,
                        body,
                    });
                    self.eqtb.set_cs(name_id, CsBinding::Macro(mid), true);
                    self.maybe_collect_macros();
                }
                None
            }
            PrimId::IeeeParStart => {
                let first = self.read_macro_arg();
                let second = self.read_macro_arg();
                let mut seq = Vec::with_capacity(first.len() + second.len() + 4);
                seq.extend(Self::str_to_tokens("\\noindent\\textbf{", span));
                seq.extend(first);
                seq.push(Token::new(
                    TokenKind::Char {
                        ch: '}',
                        cat: CatCode::EndGroup,
                    },
                    span,
                ));
                seq.extend(second);
                self.push_tokens(seq);
                None
            }
            PrimId::NewLength => {
                let target_toks = self.read_macro_arg();
                for t in target_toks {
                    if let Some(id) = self.token_to_definable_cs(t) {
                        if matches!(self.eqtb.cs(id), CsBinding::DimenDef(_) | CsBinding::SkipDef(_)) {
                            break;
                        }
                        let cur = self.eqtb.count(CountReg::NEXT_CUSTOM_DIMEN).clamp(3900, 4090);
                        self.eqtb
                            .set_count(CountReg::NEXT_CUSTOM_DIMEN, (cur + 1).min(4090), true);
                        self.eqtb.set_cs(id, CsBinding::DimenDef(cur as u16), true);
                        self.eqtb.set_dimen(cur as usize, Scaled::ZERO, true);
                        break;
                    }
                }
                None
            }
            PrimId::TextSuperSub => {
                let is_sub = self.bound_prim_name(cs_id) == "textsubscript";
                let body = self.read_macro_arg();
                let txt = self.tokens_to_plain_text(&body);
                let op = if is_sub { '_' } else { '^' };
                self.in_hmode_hint = true;
                self.push_scantokens_str(&format!("${op}{{\\mathrm{{{txt}}}}}$"), span);
                None
            }
            PrimId::LatexFootnoteMark => {
                let name = self.bound_prim_name(cs_id);
                let num_opt = self
                    .try_read_bracket_tokens()
                    .and_then(|t| self.tokens_to_plain_text(&t).trim().parse::<i32>().ok());
                if name == "footnotemark" {
                    let n = match num_opt {
                        Some(v) => v,
                        None => {
                            let v = self.eqtb.count(CountReg::FOOTNOTE_NO) + 1;
                            self.eqtb.set_count(CountReg::FOOTNOTE_NO, v, true);
                            v
                        }
                    };
                    self.in_hmode_hint = true;
                    self.push_scantokens_str(&format!("$^{{\\mathrm{{{n}}}}}$"), span);
                    None
                } else {
                    let txt = self.read_braced_or_word_text();
                    let n = num_opt.unwrap_or_else(|| self.eqtb.count(CountReg::FOOTNOTE_NO).max(1));
                    Some(StomachCommand::Footnote {
                        marker: n.to_string(),
                        inline_superscript: false,
                        text: txt,
                        font_size: Scaled::from_pt_f64(8.0),
                        span,
                    })
                }
            }
            PrimId::GeometryCmd => {
                let cfg = self.read_braced_or_word_text();
                for kv in cfg.split(',') {
                    if let Some((k, v)) = kv.split_once('=') {
                        let kt = k.trim();
                        if matches!(kt, "margin" | "hmargin") {
                            let m = self.parse_dimen_from_str(v);
                            if m.sp() > 0 {
                                let pw = self.eqtb.dimen(DimenReg::PDF_PAGE_WIDTH);
                                let ph = self.eqtb.dimen(DimenReg::PDF_PAGE_HEIGHT);
                                let full_tw = pw - m - m;
                                if full_tw.sp() > 0 {
                                    self.eqtb.set_dimen(DimenReg::HOFFSET, m, true);
                                    self.eqtb.set_dimen(DimenReg::FULL_TEXTWIDTH, full_tw, true);
                                    if self.eqtb.count(CountReg::COLUMN_COUNT) <= 1 {
                                        self.eqtb.set_dimen(DimenReg::HSIZE, full_tw, true);
                                    }
                                }
                                if kt == "margin" && (ph - m - m).sp() > 0 {
                                    self.eqtb.set_dimen(DimenReg::VOFFSET, m, true);
                                    self.eqtb.set_dimen(DimenReg::VSIZE, ph - m - m, true);
                                }
                            }
                        } else if kt == "textwidth" {
                            let tw = self.parse_dimen_from_str(v);
                            if tw.sp() > 0 {
                                let pw = self.eqtb.dimen(DimenReg::PDF_PAGE_WIDTH);
                                self.eqtb.set_dimen(DimenReg::FULL_TEXTWIDTH, tw, true);
                                if self.eqtb.count(CountReg::COLUMN_COUNT) <= 1 {
                                    self.eqtb.set_dimen(DimenReg::HSIZE, tw, true);
                                    if pw > tw {
                                        self.eqtb.set_dimen(
                                            DimenReg::HOFFSET,
                                            Scaled::from_sp((pw.sp() - tw.sp()) / 2),
                                            true,
                                        );
                                    }
                                }
                            }
                        }
                    }
                }
                None
            }
            PrimId::NativeMathCmd => {
                self.in_hmode_hint = true;
                let formula = self.math_command_as_formula(cs_id, span);
                Some(StomachCommand::InlineMath {
                    formula,
                    color_rgba: self.eqtb.color_rgba(),
                    span,
                })
            }
            PrimId::NewIf => {
                if let Some(tok) = self.next_raw_token() {
                    if let Some(if_id) = self.token_to_definable_cs(tok) {
                        let full = self.interner.resolve(if_id).to_string();
                        self.eqtb.set_cs(
                            if_id,
                            CsBinding::Primitive(PrimId::IfFalse as u16),
                            false,
                        );
                        let stem = full.strip_prefix("if").unwrap_or(&full);
                        self.define_simple_macro(
                            &format!("{stem}true"),
                            0,
                            &format!("\\let\\{full}\\iftrue"),
                            span,
                        );
                        self.define_simple_macro(
                            &format!("{stem}false"),
                            0,
                            &format!("\\let\\{full}\\iffalse"),
                            span,
                        );
                    }
                }
                None
            }
            PrimId::AtIfUndefined => {
                let cname = self.read_braced_or_word_text();
                let true_toks = self.read_macro_arg();
                let false_toks = self.read_macro_arg();
                let is_undef = match self.interner.lookup(cname.trim()) {
                    None => true,
                    Some(cid) => match self.eqtb.cs(cid) {
                        CsBinding::Undefined => true,
                        CsBinding::Primitive(pv) => PrimId::from_u16(pv) == Some(PrimId::Relax),
                        _ => false,
                    },
                };
                self.push_tokens(if is_undef { true_toks } else { false_toks });
                None
            }
            PrimId::AtBeginDocument => {
                let name = self.bound_prim_name(cs_id);
                let toks = self.read_macro_arg();
                if name == "AtBeginDocument" {
                    if self.in_document {
                        self.push_tokens(toks);
                    } else {
                        self.at_begin_document_hooks.push(toks);
                    }
                } else if matches!(name, "AtEndOfClass" | "AtEndOfPackage") {
                    self.push_tokens(toks);
                }
                None
            }
            PrimId::IfthenCmd => {
                let name = self.bound_prim_name(cs_id).to_string();
                match name.as_str() {
                    "newboolean" | "provideboolean" => {
                        let bname = self.read_braced_or_word_text();
                        let b = bname.trim();
                        if !b.is_empty() {
                            let if_id = self.interner.intern(&format!("if{b}"));
                            if name == "newboolean"
                                || matches!(self.eqtb.cs(if_id), CsBinding::Undefined)
                            {
                                self.eqtb.set_cs(
                                    if_id,
                                    CsBinding::Primitive(PrimId::IfFalse as u16),
                                    false,
                                );
                            }
                            self.define_simple_macro(
                                &format!("{b}true"),
                                0,
                                &format!("\\let\\if{b}\\iftrue"),
                                span,
                            );
                            self.define_simple_macro(
                                &format!("{b}false"),
                                0,
                                &format!("\\let\\if{b}\\iffalse"),
                                span,
                            );
                        }
                    }
                    "setboolean" => {
                        let bname = self.read_braced_or_word_text();
                        let val = self.read_braced_or_word_text();
                        let b = bname.trim();
                        let is_true = val.trim().eq_ignore_ascii_case("true");
                        let if_id = self.interner.intern(&format!("if{b}"));
                        self.eqtb.set_cs(
                            if_id,
                            CsBinding::Primitive(if is_true {
                                PrimId::IfTrue as u16
                            } else {
                                PrimId::IfFalse as u16
                            }),
                            false,
                        );
                    }
                    "ifthenelse" => {
                        let cond_toks = self.read_macro_arg();
                        let then_toks = self.read_macro_arg();
                        let else_toks = self.read_macro_arg();
                        let cond_ok = self.eval_ifthenelse_cond(&cond_toks);
                        self.push_tokens(if cond_ok { then_toks } else { else_toks });
                    }
                    _ => {}
                }
                None
            }
            PrimId::NfssFontCmd => {
                let name = self.bound_prim_name(cs_id).to_string();
                match name.as_str() {
                    "fontsize" => {
                        let sz_s = self.read_braced_or_word_text();
                        let bls_s = self.read_braced_or_word_text();
                        let sz = self.parse_nfss_size(&sz_s);
                        let bls = self.parse_nfss_size(&bls_s);
                        if sz.sp() > 0 {
                            let mut fk = self.eqtb.font();
                            fk.size_sp = sz;
                            self.eqtb.set_font(fk, false);
                        }
                        if bls.sp() > 0 {
                            self.eqtb
                                .set_skip(SkipReg::BASELINESKIP, GlueSpec::fixed(bls), false);
                        }
                    }
                    "selectfont" | "boldmath" | "unboldmath" => {}
                    "linespread" => {
                        let f_s = self.read_braced_or_word_text();
                        if let Ok(factor) = f_s.trim().parse::<f64>() {
                            if factor > 0.1 && factor < 10.0 {
                                let cur = self.eqtb.skip(SkipReg::BASELINESKIP).width;
                                let base = if cur.sp() > 0 {
                                    cur
                                } else {
                                    Scaled::from_pt_f64(self.base_font_pt * 1.2)
                                };
                                let next = Scaled::from_sp(((base.sp() as f64) * factor) as i32);
                                self.eqtb
                                    .set_skip(SkipReg::BASELINESKIP, GlueSpec::fixed(next), false);
                            }
                        }
                    }
                    "ninept" => {
                        let mut fk = self.eqtb.font();
                        fk.size_sp = Scaled::from_pt_f64(9.0);
                        self.eqtb.set_font(fk, false);
                        self.eqtb.set_skip(
                            SkipReg::BASELINESKIP,
                            GlueSpec::fixed(Scaled::from_pt_f64(11.0)),
                            false,
                        );
                    }
                    "usefont" => {
                        let _enc = self.read_braced_or_word_text();
                        let _fam = self.read_braced_or_word_text();
                        let ser = self.read_braced_or_word_text();
                        let shp = self.read_braced_or_word_text();
                        let style = if ser.contains('b') && shp.contains('i') {
                            FontStyle::BoldItalic
                        } else if ser.contains('b') {
                            FontStyle::Bold
                        } else if shp.contains('i') || shp.contains('s') {
                            FontStyle::Italic
                        } else {
                            FontStyle::Roman
                        };
                        let mut fk = self.eqtb.font();
                        fk.style = style;
                        self.eqtb.set_font(fk, false);
                    }
                    "DeclareMathAlphabet" => {
                        let cmd_toks = self.read_macro_arg();
                        let _enc = self.read_braced_or_word_text();
                        let _fam = self.read_braced_or_word_text();
                        let _ser = self.read_braced_or_word_text();
                        let _shp = self.read_braced_or_word_text();
                        for t in cmd_toks {
                            if let Some(id) = self.token_to_definable_cs(t) {
                                if matches!(self.eqtb.cs(id), CsBinding::Undefined) {
                                    let cname = self.interner.resolve(id).to_string();
                                    self.define_simple_macro(&cname, 1, "\\mathcal{#1}", span);
                                }
                                break;
                            }
                        }
                    }
                    "SetMathAlphabet" | "SetSymbolFont" | "DeclareFontShape" => {
                        for _ in 0..6 {
                            let _ = self.read_macro_arg();
                        }
                    }
                    "DeclareSymbolFont" | "DeclareMathDelimiter" => {
                        for _ in 0..5 {
                            let _ = self.read_macro_arg();
                        }
                    }
                    "DeclareMathSymbol" | "DeclareMathAccent" => {
                        let cmd_toks = self.read_macro_arg();
                        let _kind = self.read_macro_arg();
                        let _fam = self.read_macro_arg();
                        let _slot = self.read_macro_arg();
                        for t in cmd_toks {
                            if let Some(id) = self.token_to_definable_cs(t) {
                                if matches!(self.eqtb.cs(id), CsBinding::Undefined) {
                                    self.eqtb.set_cs(
                                        id,
                                        CsBinding::Primitive(PrimId::LatexNoopZero as u16),
                                        false,
                                    );
                                }
                                break;
                            }
                        }
                    }
                    "DeclareMathVersion" => {
                        let _ = self.read_macro_arg();
                    }
                    "DeclareFontFamily" => {
                        for _ in 0..3 {
                            let _ = self.read_macro_arg();
                        }
                    }
                    "DeclareTextFontCommand" => {
                        let cmd_toks = self.read_macro_arg();
                        let _decl = self.read_macro_arg();
                        for t in cmd_toks {
                            if let Some(id) = self.token_to_definable_cs(t) {
                                let cname = self.interner.resolve(id).to_string();
                                self.define_simple_macro(&cname, 1, "{#1}", span);
                                break;
                            }
                        }
                    }
                    "ProvideTextCommandDefault" => {
                        let cmd_toks = self.read_macro_arg();
                        let body = self.read_macro_arg();
                        for t in cmd_toks {
                            if let Some(id) = self.token_to_definable_cs(t) {
                                if matches!(self.eqtb.cs(id), CsBinding::Undefined) {
                                    let mid = self.macros.alloc(MacroDef {
                                        name: id,
                                        param_count: 0,
                                        prefix_tokens: Vec::new(),
                                        param_delimiters: Vec::new(),
                                        optional_default: None,
                                        long: true,
                                        outer: false,
                                        protected: false,
                                        body,
                                    });
                                    self.eqtb.set_cs(id, CsBinding::Macro(mid), false);
                                }
                                break;
                            }
                        }
                    }
                    _ => {}
                }
                None
            }
            PrimId::Algo2eBlock => {
                let name = self.bound_prim_name(cs_id).to_string();
                let _ = self.consume_optional_star();
                let _c1 = self.try_read_paren_text();
                match name.as_str() {
                    "Else" | "uElse" | "lElse" | "Other" | "lOther" | "Begin" => {
                        let body = self.read_macro_arg();
                        let kw = match name.as_str() {
                            "Other" | "lOther" => "otherwise",
                            "Begin" => "begin",
                            _ => "else",
                        };
                        let mut out = self.tokenize_tex_snippet(
                            &format!("\\par\\noindent\\textbf{{{kw}}} "),
                            span,
                        );
                        out.extend(body);
                        out.extend(self.tokenize_tex_snippet("\\par", span));
                        self.push_tokens(out);
                    }
                    "eIf" | "leIf" => {
                        let cond = self.read_macro_arg();
                        let _c2 = self.try_read_paren_text();
                        let then_b = self.read_macro_arg();
                        let _c3 = self.try_read_paren_text();
                        let else_b = self.read_macro_arg();
                        let mut out = self.tokenize_tex_snippet("\\par\\noindent\\textbf{if} ", span);
                        out.extend(cond);
                        out.extend(self.tokenize_tex_snippet(" \\textbf{then}\\par ", span));
                        out.extend(then_b);
                        out.extend(self.tokenize_tex_snippet("\\par\\noindent\\textbf{else}\\par ", span));
                        out.extend(else_b);
                        out.extend(self.tokenize_tex_snippet("\\par", span));
                        self.push_tokens(out);
                    }
                    "Repeat" => {
                        let body = self.read_macro_arg();
                        let _c2 = self.try_read_paren_text();
                        let cond = self.read_macro_arg();
                        let mut out = self.tokenize_tex_snippet("\\par\\noindent\\textbf{repeat}\\par ", span);
                        out.extend(body);
                        out.extend(self.tokenize_tex_snippet("\\par\\noindent\\textbf{until} ", span));
                        out.extend(cond);
                        out.extend(self.tokenize_tex_snippet("\\par", span));
                        self.push_tokens(out);
                    }
                    _ => {
                        let cond = self.read_macro_arg();
                        let _c2 = self.try_read_paren_text();
                        let body = self.read_macro_arg();
                        let (kw1, kw2) = match name.as_str() {
                            "For" | "lFor" => ("for", "do"),
                            "ForPar" => ("for", "do in parallel"),
                            "ForEach" | "lForEach" => ("foreach", "do"),
                            "ForAll" | "lForAll" => ("forall", "do"),
                            "While" | "lWhile" => ("while", "do"),
                            "ElseIf" | "uElseIf" | "lElseIf" => ("else if", "then"),
                            "Switch" => ("switch", "do"),
                            "Case" | "uCase" | "lCase" => ("case", ":"),
                            _ => ("if", "then"),
                        };
                        let inline = name.starts_with('l');
                        let sep = if inline { " " } else { "\\par " };
                        let mut out = self.tokenize_tex_snippet(
                            &format!("\\par\\noindent\\textbf{{{kw1}}} "),
                            span,
                        );
                        out.extend(cond);
                        out.extend(self.tokenize_tex_snippet(
                            &format!(" \\textbf{{{kw2}}}{sep}"),
                            span,
                        ));
                        out.extend(body);
                        out.extend(self.tokenize_tex_snippet("\\par", span));
                        self.push_tokens(out);
                    }
                }
                None
            }
            PrimId::Algo2eKw => {
                let name = self.bound_prim_name(cs_id).to_string();
                match name.as_str() {
                    "KwIn" | "Input" => {
                        let arg = self.read_macro_arg();
                        let mut out = self.tokenize_tex_snippet("\\par\\noindent\\textbf{Input:} ", span);
                        out.extend(arg);
                        out.extend(self.tokenize_tex_snippet("\\par", span));
                        self.push_tokens(out);
                    }
                    "KwOut" | "Output" => {
                        let arg = self.read_macro_arg();
                        let mut out = self.tokenize_tex_snippet("\\par\\noindent\\textbf{Output:} ", span);
                        out.extend(arg);
                        out.extend(self.tokenize_tex_snippet("\\par", span));
                        self.push_tokens(out);
                    }
                    "KwData" | "KwHData" => {
                        let arg = self.read_macro_arg();
                        let mut out = self.tokenize_tex_snippet("\\par\\noindent\\textbf{Data:} ", span);
                        out.extend(arg);
                        out.extend(self.tokenize_tex_snippet("\\par", span));
                        self.push_tokens(out);
                    }
                    "KwResult" => {
                        let arg = self.read_macro_arg();
                        let mut out = self.tokenize_tex_snippet("\\par\\noindent\\textbf{Result:} ", span);
                        out.extend(arg);
                        out.extend(self.tokenize_tex_snippet("\\par", span));
                        self.push_tokens(out);
                    }
                    "KwTo" => {
                        self.push_tex_snippet(" \\textbf{to} ", span);
                    }
                    "KwRet" | "Return" => {
                        self.push_tex_snippet("\\textbf{return} ", span);
                    }
                    "BlankLine" => {
                        self.push_tex_snippet("\\par\\smallskip", span);
                    }
                    "tcp" | "tcc" => {
                        let _ = self.consume_optional_star();
                        let _ = self.try_read_bracket_tokens();
                        let cmt = self.read_macro_arg();
                        let mut out = self.tokenize_tex_snippet(" \\texttt{// ", span);
                        out.extend(cmt);
                        out.extend(self.tokenize_tex_snippet("}", span));
                        self.push_tokens(out);
                    }
                    "TitleOfAlgo" => {
                        let t = self.read_macro_arg();
                        let mut out = self.tokenize_tex_snippet("\\par\\noindent\\textbf{", span);
                        out.extend(t);
                        out.extend(self.tokenize_tex_snippet("}\\par", span));
                        self.push_tokens(out);
                    }
                    "RestyleAlgo" | "IncMargin" | "DecMargin" => {
                        let _ = self.read_macro_arg();
                    }
                    _ => {}
                }
                None
            }
            PrimId::Algo2eDef => {
                let name = self.bound_prim_name(cs_id).to_string();
                match name.as_str() {
                    "SetKwInOut" | "SetKwInput" | "SetKwHangingKw" => {
                        let cmd = self.read_braced_or_word_text();
                        let label = self.read_braced_or_word_text();
                        let c = cmd.trim().trim_start_matches('\\');
                        if !c.is_empty() {
                            self.define_simple_macro(
                                c,
                                1,
                                &format!("\\par\\noindent\\textbf{{{}:}} #1\\par", label.trim()),
                                span,
                            );
                        }
                    }
                    "SetKwData" | "SetKw" => {
                        let cmd = self.read_braced_or_word_text();
                        let kw = self.read_braced_or_word_text();
                        let c = cmd.trim().trim_start_matches('\\');
                        if !c.is_empty() {
                            let sty = if name == "SetKw" { "\\textbf" } else { "\\textit" };
                            self.define_simple_macro(
                                c,
                                0,
                                &format!("{sty}{{{}}}", kw.trim()),
                                span,
                            );
                        }
                    }
                    "SetKwFunction" => {
                        let cmd = self.read_braced_or_word_text();
                        let fn_str = self.read_braced_or_word_text();
                        let c = cmd.trim().trim_start_matches('\\');
                        if !c.is_empty() {
                            self.define_simple_macro(
                                c,
                                1,
                                &format!("\\texttt{{{}}}(#1)", fn_str.trim()),
                                span,
                            );
                        }
                    }
                    "SetKwBlock" | "SetKwRepeat" => {
                        let cmd = self.read_braced_or_word_text();
                        let kw1 = self.read_braced_or_word_text();
                        let _kw2 = self.read_braced_or_word_text();
                        let c = cmd.trim().trim_start_matches('\\');
                        if !c.is_empty() {
                            let pcnt = if name == "SetKwRepeat" { 2 } else { 1 };
                            self.define_simple_macro(
                                c,
                                pcnt,
                                &format!("\\par\\noindent\\textbf{{{}}} #1\\par", kw1.trim()),
                                span,
                            );
                        }
                    }
                    "SetKwFor" => {
                        let cmd = self.read_braced_or_word_text();
                        let kw1 = self.read_braced_or_word_text();
                        let kw2 = self.read_braced_or_word_text();
                        let _kw3 = self.read_braced_or_word_text();
                        let c = cmd.trim().trim_start_matches('\\');
                        if !c.is_empty() {
                            self.define_simple_macro(
                                c,
                                2,
                                &format!(
                                    "\\par\\noindent\\textbf{{{}}} #1 \\textbf{{{}}}\\par #2\\par",
                                    kw1.trim(),
                                    kw2.trim()
                                ),
                                span,
                            );
                        }
                    }
                    "SetKwIF" => {
                        let c_if = self.read_braced_or_word_text();
                        let c_elif = self.read_braced_or_word_text();
                        let c_else = self.read_braced_or_word_text();
                        for _ in 0..5 {
                            let _ = self.read_macro_arg();
                        }
                        for (cn, p_id) in [
                            (c_if.trim(), PrimId::Algo2eBlock),
                            (c_elif.trim(), PrimId::Algo2eBlock),
                            (c_else.trim(), PrimId::Algo2eBlock),
                        ] {
                            let clean = cn.trim_start_matches('\\');
                            if !clean.is_empty() {
                                let id = self.interner.intern(clean);
                                if matches!(self.eqtb.cs(id), CsBinding::Undefined) {
                                    self.eqtb
                                        .set_cs(id, CsBinding::Primitive(p_id as u16), false);
                                }
                            }
                        }
                    }
                    "SetKwSwitch" => {
                        for _ in 0..9 {
                            let _ = self.read_macro_arg();
                        }
                    }
                    _ => {}
                }
                None
            }
            PrimId::AlgNewCommand => {
                let name = self.bound_prim_name(cs_id).to_string();
                match name.as_str() {
                    "algnewcommand" | "algrenewcommand" => {
                        let _ = self.try_read_bracket_tokens();
                        let newcmd_id = self.interner.intern("providecommand");
                        return self.dispatch_primitive(PrimId::NewCommand, newcmd_id, span);
                    }
                    "algrenewcomment" => {
                        let _ = self.read_macro_arg();
                    }
                    "BState" | "Statex" => {
                        self.push_tex_snippet("\\par\\noindent ", span);
                    }
                    "floatname" => {
                        let _ = self.read_braced_or_word_text();
                        let _ = self.read_braced_or_word_text();
                    }
                    _ => {}
                }
                None
            }
            PrimId::IncludePdf => {
                let local_opt = self
                    .try_read_bracket_tokens()
                    .map(|t| self.tokens_to_serialized_tex(&t))
                    .unwrap_or_default();
                let global_opt = self
                    .interner
                    .lookup("__ftx_incpdf_opts")
                    .and_then(|id| match self.eqtb.cs(id) {
                        CsBinding::Macro(mid) => {
                            Some(self.tokens_to_serialized_tex(&self.macros.get(mid).body))
                        }
                        _ => None,
                    })
                    .unwrap_or_default();
                let opt_s = if global_opt.is_empty() {
                    local_opt
                } else if local_opt.is_empty() {
                    global_opt
                } else {
                    format!("{global_opt},{local_opt}")
                };
                let raw_file = self.read_braced_or_word_text();
                if let Some((resolved_path, _, _, raw_total)) = self.try_resolve_graphic(&raw_file)
                {
                    let total_pages = if raw_total <= 1
                        && resolved_path.to_ascii_lowercase().ends_with(".pdf")
                    {
                        self.estimate_pdf_total_pages(&resolved_path, raw_total)
                    } else {
                        raw_total
                    };
                    let pages = Self::parse_includepdf_pages(&opt_s, total_pages);
                    if pages.len() <= 1 {
                        self.in_hmode_hint = true;
                        let p = pages.first().copied().unwrap_or(1);
                        let spec = format!("width=\\textwidth,page={p}");
                        return Some(self.build_includegraphics_cmd(&spec, &raw_file, span));
                    }
                    let clean_file = raw_file.trim();
                    let mut snippet = String::new();
                    for p in pages {
                        snippet.push_str(&format!(
                            "\\clearpage\\noindent\\includegraphics[width=\\textwidth,page={p}]{{{clean_file}}}\\clearpage"
                        ));
                    }
                    self.push_tex_snippet(&snippet, span);
                    return None;
                }
                self.report(
                    Severity::Warning,
                    span,
                    format!(
                        "PDF file `{}' for \\includepdf not found; skipped",
                        raw_file.trim()
                    ),
                );
                None
            }
            PrimId::ConferenceMeta => {
                let name = self.bound_prim_name(cs_id).to_string();
                match name.as_str() {
                    "cvprfinalcopy" | "iccvfinalcopy" | "wacvfinalcopy" | "aclfinalcopy"
                    | "naaclfinalcopy" | "emnlpfinalcopy" | "eaclfinalcopy"
                    | "colingfinalcopy" | "icmlEqualContribution" => {}
                    "icmltitle" | "aistatstitle" => {
                        self.title_text = self.read_braced_or_word_text();
                    }
                    "icmlauthor" => {
                        let aname = self.read_braced_or_word_text();
                        let _aff = self.read_braced_or_word_text();
                        if !self.author_text.is_empty() {
                            self.author_text.push_str(", ");
                        }
                        self.author_text.push_str(aname.trim());
                    }
                    "aistatsauthor" => {
                        let aname = self.read_braced_or_word_text();
                        if !self.author_text.is_empty() {
                            self.author_text.push_str(", ");
                        }
                        self.author_text.push_str(aname.trim());
                    }
                    "icmlaffiliation" | "icmlcorrespondingauthor" => {
                        let _ = self.read_macro_arg();
                        let _ = self.read_macro_arg();
                    }
                    "printAffiliationsAndNotice" => {
                        let _ = self.read_macro_arg();
                        if !self.title_text.is_empty() {
                            return Some(StomachCommand::MakeTitle {
                                title: self.title_text.clone(),
                                author: self.author_text.clone(),
                                date: self.date_text.clone(),
                                span,
                            });
                        }
                    }
                    _ => {
                        let _ = self.try_read_bracket_tokens();
                        let _ = self.read_macro_arg();
                    }
                }
                None
            }
            PrimId::JournalMeta => {
                let name = self.bound_prim_name(cs_id).to_string();
                match name.as_str() {
                    "alignauthor" => {
                        self.push_tex_snippet(" \\quad ", span);
                    }
                    "addr" | "IEEEcompsocthanksitem" => {
                        self.push_tex_snippet(" ", span);
                    }
                    "affaddr"
                    | "IEEEcompsocitemizethanks"
                    | "IEEEtitleabstractindextext"
                    | "surname"
                    | "fnm"
                    | "fnms"
                    | "snm" => {
                        let body = self.read_macro_arg();
                        self.push_tokens(body);
                    }
                    "conferenceinfo" => {
                        let _ = self.read_macro_arg();
                        let _ = self.read_macro_arg();
                    }
                    "acmConference" => {
                        let _ = self.try_read_bracket_tokens();
                        for _ in 0..3 {
                            let _ = self.read_macro_arg();
                        }
                    }
                    "ShortHeadings" => {
                        let _ = self.read_macro_arg();
                        let _ = self.read_macro_arg();
                    }
                    _ => {
                        let _ = self.try_read_bracket_tokens();
                        let _ = self.read_macro_arg();
                    }
                }
                None
            }
            PrimId::BibMeta => {
                let name = self.bound_prim_name(cs_id).to_string();
                match name.as_str() {
                    "bibpunct" => {
                        let _ = self.try_read_bracket_tokens();
                        for _ in 0..6 {
                            let _ = self.read_macro_arg();
                        }
                    }
                    "urldef" => {
                        let cmd_toks = self.read_macro_arg();
                        let _url_cs = self.next_raw_token();
                        let target = self.read_verbatim_url_arg(true);
                        for t in cmd_toks {
                            if let Some(id) = self.token_to_definable_cs(t) {
                                let cname = self.interner.resolve(id).to_string();
                                self.define_simple_macro(
                                    &cname,
                                    0,
                                    &format!("\\texttt{{{}}}", target.replace('%', "\\%")),
                                    span,
                                );
                                break;
                            }
                        }
                    }
                    "fancypagestyle" | "newrefformat" => {
                        let _ = self.read_macro_arg();
                        let _ = self.read_macro_arg();
                    }
                    "titleformat" => {
                        let _ = self.consume_optional_star();
                        let _cmd = self.read_macro_arg();
                        if self.consume_optional_star() {
                            let _fmt = self.read_macro_arg();
                        } else {
                            let _shape = self.try_read_bracket_tokens();
                            let _fmt = self.read_macro_arg();
                            if self.peek_is_begin_group() {
                                let _label = self.read_macro_arg();
                            }
                            if self.peek_is_begin_group() {
                                let _sep = self.read_macro_arg();
                            }
                            if self.peek_is_begin_group() {
                                let _before = self.read_macro_arg();
                            }
                            let _after = self.try_read_bracket_tokens();
                        }
                    }
                    "titlespacing" => {
                        let _ = self.consume_optional_star();
                        for _ in 0..4 {
                            if self.peek_is_begin_group() {
                                let _ = self.read_macro_arg();
                            }
                        }
                        let _ = self.try_read_bracket_tokens();
                    }
                    "printbibliography" => {
                        let _ = self.try_read_bracket_tokens();
                    }
                    "makeindex" | "printindex" | "linenumbers" | "nolinenumbers" => {
                        let _ = self.try_read_bracket_tokens();
                    }
                    "modulolinenumbers" => {
                        let _ = self.try_read_bracket_tokens();
                    }
                    "tikzstyle" => {
                        let _ = self.read_macro_arg();
                        self.consume_optional_equals();
                        if self.try_read_bracket_tokens().is_none() {
                            let _ = self.read_macro_arg();
                        }
                    }
                    _ => {
                        let _ = self.try_read_bracket_tokens();
                        let _ = self.read_macro_arg();
                    }
                }
                None
            }
            PrimId::AcronymCmd => {
                let name = self.bound_prim_name(cs_id).to_string();
                match name.as_str() {
                    "acrodef" | "acro" => {
                        let key = self.read_braced_or_word_text();
                        let short = self
                            .try_read_bracket_tokens()
                            .map(|t| self.tokens_to_plain_text(&t))
                            .unwrap_or_else(|| key.trim().to_string());
                        let long = self.read_braced_or_word_text();
                        let k = key.trim().to_string();
                        if name == "acro" {
                            let msg = format!(
                                "\\par\\noindent\\textbf{{{}}} --- {}\\par",
                                short.trim(),
                                long.trim()
                            );
                            let toks = self.tokenize_tex_snippet(&msg, span);
                            self.push_tokens(toks);
                        }
                        self.define_simple_macro(
                            &format!("__ftx_acr_s_{k}"),
                            0,
                            short.trim(),
                            span,
                        );
                        self.define_simple_macro(
                            &format!("__ftx_acr_l_{k}"),
                            0,
                            long.trim(),
                            span,
                        );
                    }
                    "newacronym" => {
                        let _ = self.try_read_bracket_tokens();
                        let key = self.read_braced_or_word_text();
                        let short = self.read_braced_or_word_text();
                        let long = self.read_braced_or_word_text();
                        let k = key.trim();
                        self.define_simple_macro(
                            &format!("__ftx_acr_s_{k}"),
                            0,
                            short.trim(),
                            span,
                        );
                        self.define_simple_macro(
                            &format!("__ftx_acr_l_{k}"),
                            0,
                            long.trim(),
                            span,
                        );
                    }
                    _ => {
                        let _ = self.consume_optional_star();
                        let _ = self.try_read_bracket_tokens();
                        let key = self.read_braced_or_word_text();
                        let k = key.trim();
                        let plural = name.ends_with('p') || name.ends_with("pl");
                        let short_opt = self
                            .interner
                            .lookup(&format!("__ftx_acr_s_{k}"))
                            .and_then(|id| match self.eqtb.cs(id) {
                                CsBinding::Macro(mid) => {
                                    Some(self.tokens_to_plain_text(&self.macros.get(mid).body))
                                }
                                _ => None,
                            });
                        let long_opt = self
                            .interner
                            .lookup(&format!("__ftx_acr_l_{k}"))
                            .and_then(|id| match self.eqtb.cs(id) {
                                CsBinding::Macro(mid) => {
                                    Some(self.tokens_to_plain_text(&self.macros.get(mid).body))
                                }
                                _ => None,
                            });
                        let out_str = if let (Some(sh), Some(lg)) = (short_opt, long_opt) {
                            match name.as_str() {
                                "acf" | "acrfull" => format!("{lg} ({sh})"),
                                "acl" | "acrlong" => lg,
                                _ => format!("{sh}{}", if plural { "s" } else { "" }),
                            }
                        } else {
                            format!("{k}{}", if plural { "s" } else { "" })
                        };
                        self.push_tokens(Self::str_to_other_tokens(&out_str, span));
                    }
                }
                None
            }
            PrimId::TableColorCmd => {
                let name = self.bound_prim_name(cs_id).to_string();
                match name.as_str() {
                    "arraybackslash" => {}
                    "hdotsfor" => {
                        let _ = self.try_read_bracket_tokens();
                        let ncols = self.read_braced_or_word_text();
                        let n = ncols.trim().parse::<usize>().unwrap_or(1).max(1);
                        let toks = self.tokenize_tex_snippet(
                            &format!("\\multicolumn{{{n}}}{{c}}{{\\ldots}}"),
                            span,
                        );
                        self.push_tokens(toks);
                    }
                    _ => {
                        let _ = self.try_read_bracket_tokens();
                        let _ = self.read_macro_arg();
                    }
                }
                None
            }
            PrimId::PictureCmd => {
                let name = self.bound_prim_name(cs_id).to_string();
                match name.as_str() {
                    "put" => {
                        let _ = self.try_read_paren_text();
                        let body = self.read_macro_arg();
                        self.push_tokens(body);
                    }
                    "multiput" => {
                        let _ = self.try_read_paren_text();
                        let _ = self.try_read_paren_text();
                        let _n = self.read_braced_or_word_text();
                        let body = self.read_macro_arg();
                        self.push_tokens(body);
                    }
                    "linethickness" => {
                        let _ = self.read_macro_arg();
                    }
                    "thinlines" | "thicklines" => {}
                    "oval" => {
                        let _ = self.try_read_paren_text();
                        let _ = self.try_read_bracket_tokens();
                    }
                    "circle" => {
                        let _ = self.consume_optional_star();
                        let _ = self.read_macro_arg();
                    }
                    "line" | "vector" => {
                        let _ = self.try_read_paren_text();
                        let _ = self.read_macro_arg();
                    }
                    "qbezier" => {
                        let _ = self.try_read_bracket_tokens();
                        let _ = self.try_read_paren_text();
                        let _ = self.try_read_paren_text();
                        let _ = self.try_read_paren_text();
                    }
                    _ => {}
                }
                None
            }
            PrimId::CenterDecl => {
                let name = self.bound_prim_name(cs_id).to_string();
                match name.as_str() {
                    "center" => return Some(StomachCommand::SetCentering(true)),
                    "endcenter" => return Some(StomachCommand::SetCentering(false)),
                    "proof" => {
                        let _ = self.try_read_bracket_tokens();
                        return Some(StomachCommand::BeginTheoremLike {
                            header: String::from("Proof."),
                            italic_body: false,
                            proof: true,
                            span,
                        });
                    }
                    "endproof" => {
                        return Some(StomachCommand::EndTheoremLike {
                            qed_box: true,
                            span,
                        });
                    }
                    "acknowledgments" | "acknowledgements" | "acknowledgment"
                    | "acknowledgement" | "ack" | "acks" => {
                        let (safe_offset, line) = self.current_safe_main_cursor();
                        return Some(StomachCommand::SectionHeading {
                            level: 2,
                            number: None,
                            title: String::from("Acknowledgments"),
                            span,
                            safe_offset,
                            line,
                        });
                    }
                    _ => {}
                }
                None
            }
            PrimId::QedCmd => {
                let name = self.bound_prim_name(cs_id).to_string();
                match name.as_str() {
                    "qed" => {
                        let snip = if self.in_math {
                            "\\square"
                        } else {
                            "\\hfill $\\square$"
                        };
                        let toks = self.tokenize_tex_snippet(snip, span);
                        self.push_tokens(toks);
                    }
                    "qedhere" => {
                        let snip = if self.in_math { "\\square" } else { "$\\square$" };
                        let toks = self.tokenize_tex_snippet(snip, span);
                        self.push_tokens(toks);
                    }
                    "smartqed" | "FloatBarrier" | "@fb@secFB" => {}
                    "shortstack" => {
                        let _ = self.try_read_bracket_tokens();
                        let body = self.read_macro_arg();
                        self.push_tokens(body);
                    }
                    "ding" => {
                        let n_s = self.read_braced_or_word_text();
                        let n = n_s.trim().parse::<u32>().unwrap_or(0);
                        let sym = match n {
                            51 | 52 => "\u{2713}",
                            53..=56 => "\u{2717}",
                            72 | 73 => "\u{2605}",
                            108 => "\u{25cf}",
                            109 => "\u{25cb}",
                            110 => "\u{25a0}",
                            115 => "\u{25b2}",
                            116 => "\u{25bc}",
                            117 => "\u{25c6}",
                            172..=181 => {
                                let c = char::from_u32(0x2460 + (n - 172)).unwrap_or('*');
                                self.in_hmode_hint = true;
                                return Some(StomachCommand::Char {
                                    ch: c,
                                    font: self.eqtb.font(),
                                    color_rgba: self.eqtb.color_rgba(),
                                    span,
                                });
                            }
                            182..=191 => {
                                let c = char::from_u32(0x2776 + (n - 182)).unwrap_or('*');
                                self.in_hmode_hint = true;
                                return Some(StomachCommand::Char {
                                    ch: c,
                                    font: self.eqtb.font(),
                                    color_rgba: self.eqtb.color_rgba(),
                                    span,
                                });
                            }
                            _ => "*",
                        };
                        self.push_tokens(Self::str_to_other_tokens(sym, span));
                    }
                    "nicefrac" | "sfrac" => {
                        let _ = self.try_read_bracket_tokens();
                        let num = self.read_macro_arg();
                        let den = self.read_macro_arg();
                        let mut out = self.tokenize_tex_snippet("$\\nicefrac{", span);
                        out.extend(num);
                        out.extend(self.tokenize_tex_snippet("}{", span));
                        out.extend(den);
                        out.extend(self.tokenize_tex_snippet("}$", span));
                        self.push_tokens(out);
                    }
                    "import" | "subimport" => {
                        let _ = self.consume_optional_star();
                        let dir = self.read_braced_or_word_text();
                        let file = self.read_braced_or_word_text();
                        let d = dir.trim().trim_end_matches('/');
                        let f = file.trim().trim_start_matches('/');
                        let joined = if d.is_empty() || d == "." {
                            f.to_string()
                        } else {
                            format!("{d}/{f}")
                        };
                        if let Some(bytes) = self.lookup_virtual_or_vfs_bytes(&joined) {
                            let has_ext =
                                joined.rsplit('/').next().map_or(false, |b| b.contains('.'));
                            let shown = if has_ext {
                                joined
                            } else {
                                format!("{joined}.tex")
                            };
                            let fid = self.register_input_file(&shown);
                            self.push_frame(InputFrame::from_source(fid, bytes, 0, 1));
                        }
                    }
                    _ => {}
                }
                None
            }
            PrimId::AllocReg => self.handle_alloc_reg(cs_id),
            PrimId::PlainGlueBreak => self.handle_plain_glue_break(cs_id, span),
            PrimId::EtoolboxExpand => {
                let toks = self.eval_etoolbox_expand(cs_id, span);
                self.push_tokens(toks);
                None
            }
            PrimId::EtoolboxStmt => self.handle_etoolbox_stmt(cs_id, span),
            PrimId::TikzStandaloneCmd => self.handle_tikz_standalone_cmd(cs_id, span),
            PrimId::Wave3MetaCmd => self.handle_wave3_meta_cmd(cs_id, span),
            PrimId::Wave3MetaCmd2 => self.handle_wave3_meta_cmd2(cs_id, span),
            PrimId::Wave3TheoremCmd => self.handle_wave3_theorem_cmd(cs_id, span),
            PrimId::Wave3TableCaptionCmd => self.handle_wave3_table_caption_cmd(cs_id, span),
            PrimId::Wave3FontTextCmd => self.handle_wave3_font_text_cmd(cs_id, span),
            PrimId::Wave3ListCmd => self.handle_wave3_list_cmd(cs_id, span),
            PrimId::Wave3AlgoCmd => self.handle_wave3_algo_cmd(cs_id, span),
            PrimId::Wave3PkgMacroCmd => self.handle_wave3_pkg_macro_cmd(cs_id, span),
            PrimId::Wave3BibAstroCmd => self.handle_wave3_bib_astro_cmd(cs_id, span),
            PrimId::Wave3PolishCmd | PrimId::Wave3PolishCmd2 => {
                self.handle_wave3_polish_cmd(cs_id, span)
            }
            _ => None,
        }
    }

    fn alloc_general_user_reg(&mut self) -> usize {
        let raw = self.eqtb.count(CountReg::NEXT_ALLOC_REG);
        let cur = (raw & 0xFFFF).clamp(3500, 3899);
        let next = (cur + 1).min(3899);
        let updated = (raw & !0xFFFF) | (next & 0xFFFF);
        self.eqtb.set_count(CountReg::NEXT_ALLOC_REG, updated, true);
        cur as usize
    }

    fn read_definable_cs_arg(&mut self) -> Option<CsId> {
        let toks = self.read_macro_arg();
        for t in toks {
            if let Some(id) = self.token_to_definable_cs(t) {
                return Some(id);
            }
        }
        None
    }

    fn push_env_hook(&mut self, hook_name: &str) {
        if let Some(hid) = self.interner.lookup(hook_name) {
            if let CsBinding::Macro(mid) = self.eqtb.cs(hid) {
                let body = self.macros.get(mid).body.clone();
                if !body.is_empty() {
                    self.push_tokens(body);
                }
            }
        }
    }

    fn fallback_theorem_env(env: &str) -> Option<(&'static str, bool)> {
        let base = env.trim_end_matches('*');
        Some(match base {
            "thm" | "Theorem" => ("Theorem", true),
            "lem" | "Lemma" => ("Lemma", true),
            "prop" | "Proposition" => ("Proposition", true),
            "cor" | "Corollary" => ("Corollary", true),
            "conj" | "conjecture" | "Conjecture" => ("Conjecture", true),
            "claim" | "Claim" => ("Claim", true),
            "claims" | "Claims" => ("Claims", true),
            "fact" | "Fact" => ("Fact", true),
            "facts" | "Facts" => ("Facts", true),
            "property" | "Property" => ("Property", true),
            "properties" | "Properties" => ("Properties", true),
            "hypothesis" | "Hypothesis" => ("Hypothesis", true),
            "hypotheses" | "Hypotheses" => ("Hypotheses", true),
            "assumption" | "Assumption" => ("Assumption", true),
            "assumptions" | "Assumptions" => ("Assumptions", true),
            "observation" | "Observation" => ("Observation", true),
            "observations" | "Observations" => ("Observations", true),
            "criterion" | "Criterion" => ("Criterion", true),
            "axiom" | "Axiom" => ("Axiom", true),
            "postulate" | "Postulate" => ("Postulate", true),
            "defn" | "defi" | "Definition" => ("Definition", false),
            "rem" | "rmk" | "Remark" | "remarks" | "Remarks" => ("Remark", false),
            "example" | "Example" | "exmp" | "ex" => ("Example", false),
            "examples" | "Examples" => ("Examples", false),
            "exercise" | "Exercise" => ("Exercise", false),
            "exercises" | "Exercises" => ("Exercises", false),
            "problem" | "Problem" => ("Problem", false),
            "problems" | "Problems" => ("Problems", false),
            "question" | "Question" => ("Question", false),
            "questions" | "Questions" => ("Questions", false),
            "notation" | "Notation" => ("Notation", false),
            "case" | "Case" => ("Case", false),
            "step" | "Step" => ("Step", false),
            "condition" | "Condition" => ("Condition", false),
            "convention" | "Convention" => ("Convention", false),
            "note" | "Note" => ("Note", false),
            "discussion" | "Discussion" => ("Discussion", false),
            "summary" | "Summary" => ("Summary", false),
            _ => return None,
        })
    }

    fn parse_includepdf_pages(opt_s: &str, total_pages: u32) -> Vec<u32> {
        let total = total_pages.max(1);
        let mut items: Vec<&str> = Vec::new();
        let mut d = 0i32;
        let mut start = 0usize;
        for (idx, ch) in opt_s.char_indices() {
            match ch {
                '{' => d += 1,
                '}' => d = (d - 1).max(0),
                ',' if d == 0 => {
                    items.push(&opt_s[start..idx]);
                    start = idx + 1;
                }
                _ => {}
            }
        }
        items.push(&opt_s[start..]);

        let mut pages_spec: Option<&str> = None;
        for kv in items {
            if let Some((k, v)) = kv.split_once('=') {
                if matches!(k.trim(), "pages" | "page") {
                    pages_spec = Some(v.trim());
                }
            }
        }
        let Some(raw_spec) = pages_spec else {
            return vec![1];
        };
        let clean = raw_spec
            .trim()
            .trim_start_matches('{')
            .trim_end_matches('}')
            .trim();
        if clean.is_empty() {
            return vec![1];
        }
        let mut pages = Vec::new();
        for part in clean.split(',') {
            let p = part.trim().trim_matches(|c| c == '{' || c == '}').trim();
            if p.is_empty() {
                continue;
            }
            if p == "-" {
                for n in 1..=total.min(500) {
                    pages.push(n);
                }
            } else if let Some((a_raw, b_raw)) = p.split_once('-') {
                let a_s = a_raw.trim();
                let b_s = b_raw.trim();
                let p_start = if a_s.is_empty() {
                    1
                } else if a_s.eq_ignore_ascii_case("last") {
                    total
                } else {
                    a_s.parse::<u32>().unwrap_or(1).max(1)
                };
                let p_end = if b_s.is_empty() || b_s.eq_ignore_ascii_case("last") {
                    total
                } else {
                    b_s.parse::<u32>().unwrap_or(p_start).max(1)
                };
                let lo = p_start.min(total);
                let hi = p_end.min(total);
                if lo <= hi {
                    for n in lo..=hi {
                        if pages.len() >= 500 {
                            break;
                        }
                        pages.push(n);
                    }
                } else {
                    let mut n = lo;
                    while n >= hi && pages.len() < 500 {
                        pages.push(n);
                        if n == 1 {
                            break;
                        }
                        n -= 1;
                    }
                }
            } else if p.eq_ignore_ascii_case("last") {
                pages.push(total);
            } else if let Ok(n) = p.parse::<u32>() {
                pages.push(n.clamp(1, total));
            }
        }
        if pages.is_empty() {
            vec![1]
        } else {
            pages
        }
    }

    fn parse_deluxetable(&mut self, col_spec: &str, target_env: &str) -> (Vec<ColAlign>, Vec<TableRow>) {
        let mut col_aligns = Vec::new();
        for ch in col_spec.chars() {
            match ch {
                'l' | 'p' => col_aligns.push(ColAlign::Left),
                'c' => col_aligns.push(ColAlign::Center),
                'r' | 'd' => col_aligns.push(ColAlign::Right),
                _ => {}
            }
        }
        if col_aligns.is_empty() {
            col_aligns.push(ColAlign::Left);
        }

        let mut header_tokens: Vec<Token> = Vec::new();
        let mut data_tokens: Vec<Token> = Vec::new();
        let mut in_data = false;

        while let Some(tok) = self.next_raw_token() {
            if let TokenKind::ControlSeq(id) = tok.kind {
                let cname = self.interner.resolve(id).to_string();
                match cname.as_str() {
                    "end" => {
                        let sub = self.read_braced_or_word_text();
                        if sub.trim() == target_env
                            || matches!(sub.trim(), "deluxetable" | "deluxetable*")
                        {
                            break;
                        }
                        if in_data {
                            data_tokens.push(tok);
                            data_tokens.push(Token::new(
                                TokenKind::Char {
                                    ch: '{',
                                    cat: CatCode::BeginGroup,
                                },
                                tok.span,
                            ));
                            data_tokens.extend(Self::str_to_tokens(sub.trim(), tok.span));
                            data_tokens.push(Token::new(
                                TokenKind::Char {
                                    ch: '}',
                                    cat: CatCode::EndGroup,
                                },
                                tok.span,
                            ));
                        }
                        continue;
                    }
                    "tablecaption" if !in_data => {
                        let cap_toks = self.read_macro_arg();
                        let n = self.eqtb.count(CountReg::TABLE_NO) + 1;
                        self.eqtb.set_count(CountReg::TABLE_NO, n, true);
                        self.last_ref_value = n.to_string();
                        self.last_ref_kind = String::from("Table");
                        let mut ci = 0usize;
                        while ci < cap_toks.len() {
                            if let TokenKind::ControlSeq(lid) = cap_toks[ci].kind {
                                if self.interner.resolve(lid) == "label" {
                                    ci += 1;
                                    while ci < cap_toks.len()
                                        && matches!(
                                            cap_toks[ci].kind,
                                            TokenKind::Char {
                                                cat: CatCode::Space,
                                                ..
                                            }
                                        )
                                    {
                                        ci += 1;
                                    }
                                    if ci < cap_toks.len()
                                        && self.is_begin_group_token(&cap_toks[ci])
                                    {
                                        ci += 1;
                                        let start = ci;
                                        let mut d = 1i32;
                                        while ci < cap_toks.len() && d > 0 {
                                            if self.is_begin_group_token(&cap_toks[ci]) {
                                                d += 1;
                                            } else if self.is_end_group_token(&cap_toks[ci]) {
                                                d -= 1;
                                            }
                                            ci += 1;
                                        }
                                        let key = self
                                            .tokens_to_plain_text(
                                                &cap_toks[start..ci.saturating_sub(1)],
                                            )
                                            .trim()
                                            .to_string();
                                        if !key.is_empty() {
                                            let pg = self.eqtb.count(CountReg::PAGE_NO).max(1);
                                            self.labels.insert(key.clone(), n.to_string());
                                            self.label_kinds.insert(key.clone(), String::from("Table"));
                                            self.label_pages.insert(key, pg);
                                        }
                                        continue;
                                    }
                                }
                            }
                            ci += 1;
                        }
                        continue;
                    }
                    "tablehead" if !in_data => {
                        header_tokens = self.read_macro_arg();
                        continue;
                    }
                    "tabletypesize" | "tablewidth" | "tablenum" | "tablecolumns" if !in_data => {
                        let _ = self.read_macro_arg();
                        continue;
                    }
                    "startdata" => {
                        in_data = true;
                        continue;
                    }
                    "enddata" => {
                        in_data = false;
                        continue;
                    }
                    "cutinhead" | "sidehead" if in_data => {
                        let txt = self.read_macro_arg();
                        data_tokens.extend(self.tokenize_tex_snippet(
                            &format!("\\\\ \\multicolumn{{{}}}{{c}}{{\\textbf{{", col_aligns.len()),
                            tok.span,
                        ));
                        data_tokens.extend(txt);
                        data_tokens.extend(self.tokenize_tex_snippet("}} \\\\ ", tok.span));
                        continue;
                    }
                    _ => {}
                }
            }
            if in_data {
                data_tokens.push(tok);
            }
        }

        let mut rows = vec![TableRow::Rule {
            thickness: Scaled::from_pt_f64(0.8),
        }];
        if !header_tokens.is_empty() {
            let hdr_rows = self.parse_alignment_rows(&header_tokens, None);
            rows.extend(hdr_rows);
            rows.push(TableRow::Rule {
                thickness: Scaled::from_pt_f64(0.45),
            });
        }
        let body_rows = self.parse_alignment_rows(&data_tokens, None);
        rows.extend(body_rows);
        rows.push(TableRow::Rule {
            thickness: Scaled::from_pt_f64(0.8),
        });
        (col_aligns, rows)
    }

    fn handle_alloc_reg(&mut self, cs_id: CsId) -> Option<StomachCommand> {
        let name = self.bound_prim_name(cs_id).to_string();
        let _ = self.take_global_flag();
        let Some(target_id) = self.read_definable_cs_arg() else {
            return None;
        };
        match name.as_str() {
            "newhelp" => {
                let help_toks = self.read_macro_arg();
                let slot = self.alloc_general_user_reg();
                self.eqtb.set_cs(target_id, CsBinding::ToksDef(slot as u16), true);
                self.eqtb
                    .set_toks(slot, Some(Arc::new(help_toks)), true);
            }
            "newcount" => {
                let slot = self.alloc_general_user_reg();
                self.eqtb.set_cs(target_id, CsBinding::CountDef(slot as u16), true);
                self.eqtb.set_count(slot, 0, true);
            }
            "newdimen" => {
                let slot = self.alloc_general_user_reg();
                self.eqtb.set_cs(target_id, CsBinding::DimenDef(slot as u16), true);
                self.eqtb.set_dimen(slot, Scaled::ZERO, true);
            }
            "newskip" => {
                let slot = self.alloc_general_user_reg();
                self.eqtb.set_cs(target_id, CsBinding::SkipDef(slot as u16), true);
                self.eqtb.set_skip(slot, GlueSpec::ZERO, true);
            }
            "newmuskip" => {
                let slot = self.alloc_general_user_reg();
                self.eqtb.set_cs(target_id, CsBinding::MuskipDef(slot as u16), true);
                self.eqtb.set_muskip(slot, GlueSpec::ZERO, true);
            }
            "newtoks" => {
                let slot = self.alloc_general_user_reg();
                self.eqtb.set_cs(target_id, CsBinding::ToksDef(slot as u16), true);
                self.eqtb.set_toks(slot, None, true);
            }
            "newbox" => {
                let slot = self.alloc_general_user_reg();
                self.eqtb.set_cs(target_id, CsBinding::CharDef(slot as u16), true);
                self.eqtb.replace_box_reg_in_place(slot, None);
            }
            "newread" => {
                let raw = self.eqtb.count(CountReg::NEXT_ALLOC_REG);
                let seq = (raw >> 16) & 0xF;
                let stream = (1 + (seq % 15)) as u16;
                let updated = (raw & !(0xF << 16)) | (((seq + 1) & 0xF) << 16);
                self.eqtb.set_count(CountReg::NEXT_ALLOC_REG, updated, true);
                self.eqtb.set_cs(target_id, CsBinding::CharDef(stream), true);
            }
            "newwrite" => {
                let raw = self.eqtb.count(CountReg::NEXT_ALLOC_REG);
                let seq = (raw >> 20) & 0xF;
                let stream = (1 + (seq % 15)) as u16;
                let updated = (raw & !(0xF << 20)) | (((seq + 1) & 0xF) << 20);
                self.eqtb.set_count(CountReg::NEXT_ALLOC_REG, updated, true);
                self.eqtb.set_cs(target_id, CsBinding::CharDef(stream), true);
            }
            "newfam" => {
                let raw = self.eqtb.count(CountReg::NEXT_ALLOC_REG);
                let seq = (raw >> 24) & 0xF;
                let fam_no = (4 + (seq % 12)) as u16;
                let updated = (raw & !(0xF << 24)) | (((seq + 1) & 0xF) << 24);
                self.eqtb.set_count(CountReg::NEXT_ALLOC_REG, updated, true);
                self.eqtb.set_cs(target_id, CsBinding::CharDef(fam_no), true);
            }
            "newinsert" => {
                let raw = self.eqtb.count(CountReg::NEXT_ALLOC_REG);
                let seq = (raw >> 28) & 0x7;
                let ins_no = (240 - seq) as usize;
                let updated = (raw & !(0x7 << 28)) | (((seq + 1) & 0x7) << 28);
                self.eqtb.set_count(CountReg::NEXT_ALLOC_REG, updated, true);
                self.eqtb.set_cs(target_id, CsBinding::CharDef(ins_no as u16), true);
                self.eqtb.set_count(ins_no, 1000, true);
                self.eqtb.set_dimen(ins_no, Scaled::MAX_DIMEN, true);
                self.eqtb.set_skip(ins_no, GlueSpec::ZERO, true);
            }
            _ => {}
        }
        self.flush_after_assignment();
        None
    }

    fn handle_plain_glue_break(&mut self, cs_id: CsId, span: SourceSpan) -> Option<StomachCommand> {
        let name = self.bound_prim_name(cs_id).to_string();
        match name.as_str() {
            "break" | "nobreak" | "allowbreak" | "goodbreak" | "filbreak" => {
                let p = match name.as_str() {
                    "break" => -10_000,
                    "nobreak" => 10_000,
                    "allowbreak" => 0,
                    "goodbreak" => -500,
                    _ => -200,
                };
                if self.in_hmode_hint && name != "filbreak" {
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
            "smallbreak" | "medbreak" | "bigbreak" => {
                self.in_hmode_hint = false;
                let g = match name.as_str() {
                    "smallbreak" => self.eqtb.skip(SkipReg::LATEX_SMALLSKIP_AMOUNT),
                    "medbreak" => self.eqtb.skip(SkipReg::LATEX_MEDSKIP_AMOUNT),
                    _ => self.eqtb.skip(SkipReg::LATEX_BIGSKIP_AMOUNT),
                };
                let (safe_offset, line) = self.current_safe_main_cursor();
                Some(StomachCommand::VSkip {
                    glue: g,
                    star: false,
                    span,
                    safe_offset,
                    line,
                })
            }
            "eject" | "supereject" => {
                self.in_hmode_hint = false;
                let (safe_offset, line) = self.current_safe_main_cursor();
                Some(StomachCommand::NewPage {
                    clear_page: name == "supereject",
                    safe_offset,
                    line,
                })
            }
            "bye" => Some(StomachCommand::EndDocument),
            "offinterlineskip" | "nointerlineskip" | "normalbaselines" => None,
            "enskip" => {
                let q = self.fonts.em_quad(self.eqtb.font());
                Some(StomachCommand::HSkip {
                    glue: GlueSpec::fixed(Scaled::from_sp(q.sp() / 2)),
                    span,
                })
            }
            "thinspace" => Some(StomachCommand::HSkip {
                glue: GlueSpec::fixed(Scaled::from_pt_f64(1.6667)),
                span,
            }),
            "negthinspace" => Some(StomachCommand::HSkip {
                glue: GlueSpec::fixed(Scaled::from_pt_f64(-1.6667)),
                span,
            }),
            "medspace" => Some(StomachCommand::HSkip {
                glue: GlueSpec::fixed(Scaled::from_pt_f64(2.2222)),
                span,
            }),
            "thickspace" => Some(StomachCommand::HSkip {
                glue: GlueSpec::fixed(Scaled::from_pt_f64(2.7778)),
                span,
            }),
            "negmedspace" => Some(StomachCommand::HSkip {
                glue: GlueSpec::fixed(Scaled::from_pt_f64(-2.2222)),
                span,
            }),
            "negthickspace" => Some(StomachCommand::HSkip {
                glue: GlueSpec::fixed(Scaled::from_pt_f64(-2.7778)),
                span,
            }),
            "mspace" => {
                let spec = self.read_braced_or_word_text();
                let num_s = spec.trim().trim_end_matches("mu").trim();
                let mu = num_s.parse::<f64>().unwrap_or(0.0);
                let em_sp = self.fonts.em_quad(self.eqtb.font()).sp() as f64;
                let w = Scaled::from_sp(((em_sp / 18.0) * mu).round() as i32);
                Some(StomachCommand::HSkip {
                    glue: GlueSpec::fixed(w),
                    span,
                })
            }
            "hglue" => {
                let g = self.read_stream_glue();
                Some(StomachCommand::HSkip { glue: g, span })
            }
            "vglue" | "topglue" => {
                let g = self.read_stream_glue();
                let (safe_offset, line) = self.current_safe_main_cursor();
                Some(StomachCommand::VSkip {
                    glue: g,
                    star: true,
                    span,
                    safe_offset,
                    line,
                })
            }
            "openup" => {
                let d = self.read_stream_dimen();
                let mut cur = self.eqtb.skip(SkipReg::BASELINESKIP);
                cur.width += d;
                self.eqtb.set_skip(SkipReg::BASELINESKIP, cur, false);
                None
            }
            "settowidth" | "settoheight" | "settodepth" => {
                let target_toks = self.read_macro_arg();
                let text_toks = self.read_macro_arg();
                let exp = self.expand_token_vec(text_toks);
                let plain = self.tokens_to_plain_text(&exp);
                let em = self.fonts.em_quad(self.eqtb.font()).sp();
                let measured = if plain.is_empty() {
                    Scaled::ZERO
                } else {
                    match name.as_str() {
                        "settowidth" => {
                            let n_chars = plain.chars().count().min(200) as i32;
                            Scaled::from_sp((em / 2).saturating_mul(n_chars))
                        }
                        "settoheight" => Scaled::from_sp((em * 7) / 10),
                        _ => Scaled::from_sp(em / 5),
                    }
                };
                for t in target_toks {
                    if let TokenKind::ControlSeq(id) = t.kind {
                        match self.eqtb.cs(id) {
                            CsBinding::DimenDef(idx) => {
                                self.eqtb.set_dimen(idx as usize, measured, false);
                            }
                            CsBinding::SkipDef(idx) => {
                                self.eqtb
                                    .set_skip(idx as usize, GlueSpec::fixed(measured), false);
                            }
                            _ => {}
                        }
                    }
                }
                None
            }
            _ => None,
        }
    }

    fn is_cs_defined_not_relax(&self, cid: CsId) -> bool {
        match self.eqtb.cs(cid) {
            CsBinding::Undefined => false,
            CsBinding::Primitive(pv) => PrimId::from_u16(pv) != Some(PrimId::Relax),
            _ => true,
        }
    }

    fn eval_tokens_as_int(&mut self, toks: Vec<Token>) -> i32 {
        let saved = core::mem::take(&mut self.input_stack);
        self.push_tokens(toks);
        let v = self.read_integer();
        self.input_stack = saved;
        v
    }

    fn eval_tokens_as_dimen(&mut self, toks: Vec<Token>) -> Scaled {
        let saved = core::mem::take(&mut self.input_stack);
        self.push_tokens(toks);
        let v = self.read_stream_dimen();
        self.input_stack = saved;
        v
    }

    fn eval_etoolbox_boolexpr(&mut self, expr_toks: &[Token]) -> bool {
        let mut i = 0usize;
        let skip_ws = |toks: &[Token], idx: &mut usize| {
            while *idx < toks.len()
                && matches!(
                    toks[*idx].kind,
                    TokenKind::Char {
                        cat: CatCode::Space,
                        ..
                    }
                )
            {
                *idx += 1;
            }
        };
        let read_word = |vm: &Self, toks: &[Token], idx: &mut usize| -> String {
            skip_ws(toks, idx);
            let mut w = String::new();
            while *idx < toks.len() {
                match toks[*idx].kind {
                    TokenKind::Char {
                        ch,
                        cat: CatCode::Letter,
                    } => {
                        w.push(ch);
                        *idx += 1;
                    }
                    TokenKind::ControlSeq(cid) if w.is_empty() => {
                        *idx += 1;
                        return vm.interner.resolve(cid).to_string();
                    }
                    _ => break,
                }
            }
            w
        };
        let read_group_slice = |vm: &Self, toks: &[Token], idx: &mut usize| -> Vec<Token> {
            skip_ws(toks, idx);
            if *idx < toks.len() && vm.is_begin_group_token(&toks[*idx]) {
                *idx += 1;
                let start = *idx;
                let mut d = 1i32;
                while *idx < toks.len() && d > 0 {
                    if vm.is_begin_group_token(&toks[*idx]) {
                        d += 1;
                    } else if vm.is_end_group_token(&toks[*idx]) {
                        d -= 1;
                    }
                    *idx += 1;
                }
                return toks[start..idx.saturating_sub(1)].to_vec();
            }
            if *idx < toks.len() {
                let t = toks[*idx];
                *idx += 1;
                return vec![t];
            }
            Vec::new()
        };

        let mut acc = false;
        let mut pending_op = 0u8;
        let mut negate_next = false;

        while i < expr_toks.len() {
            skip_ws(expr_toks, &mut i);
            if i >= expr_toks.len() {
                break;
            }
            if matches!(expr_toks[i].kind, TokenKind::Char { ch: '(', .. }) {
                i += 1;
                let start = i;
                let mut pd = 1i32;
                while i < expr_toks.len() && pd > 0 {
                    match expr_toks[i].kind {
                        TokenKind::Char { ch: '(', .. } => pd += 1,
                        TokenKind::Char { ch: ')', .. } => pd -= 1,
                        _ => {}
                    }
                    i += 1;
                }
                let sub = &expr_toks[start..i.saturating_sub(1)];
                let mut val = self.eval_etoolbox_boolexpr(sub);
                if negate_next {
                    val = !val;
                    negate_next = false;
                }
                acc = if pending_op == 1 { acc && val } else { acc || val };
                continue;
            }
            let kw = read_word(self, expr_toks, &mut i);
            match kw.as_str() {
                "not" => {
                    negate_next = !negate_next;
                }
                "and" => {
                    pending_op = 1;
                }
                "or" => {
                    pending_op = 0;
                }
                "togl" | "bool" => {
                    let g = read_group_slice(self, expr_toks, &mut i);
                    let exp = self.expand_token_vec(g);
                    let tname = self.tokens_to_plain_text(&exp);
                    let clean = tname.trim();
                    let mut val = false;
                    for cand in [format!("etb@tgl@{clean}"), format!("if{clean}")] {
                        if let Some(cid) = self.interner.lookup(&cand) {
                            if let CsBinding::Primitive(pv) = self.eqtb.cs(cid) {
                                if PrimId::from_u16(pv) == Some(PrimId::IfTrue) {
                                    val = true;
                                    break;
                                }
                            }
                        }
                    }
                    if negate_next {
                        val = !val;
                        negate_next = false;
                    }
                    acc = if pending_op == 1 { acc && val } else { acc || val };
                }
                "test" => {
                    let mut g = read_group_slice(self, expr_toks, &mut i);
                    g.extend(self.tokenize_tex_snippet("{1}{0}", SourceSpan::default()));
                    let exp = self.expand_token_vec(g);
                    let s = self.tokens_to_plain_text(&exp);
                    let mut val = s.trim().starts_with('1');
                    if negate_next {
                        val = !val;
                        negate_next = false;
                    }
                    acc = if pending_op == 1 { acc && val } else { acc || val };
                }
                _ => {
                    i += 1;
                }
            }
        }
        acc
    }

    fn eval_etoolbox_expand(&mut self, cs_id: CsId, span: SourceSpan) -> Vec<Token> {
        let name = prim_name(match self.eqtb.cs(cs_id) {
            CsBinding::Primitive(p) => p,
            _ => 0,
        })
        .unwrap_or_else(|| self.interner.resolve(cs_id))
        .to_string();

        match name.as_str() {
            "ifdef" | "ifundef" => {
                let cmd_toks = self.read_macro_arg();
                let true_toks = self.read_macro_arg();
                let false_toks = self.read_macro_arg();
                let is_def = cmd_toks
                    .into_iter()
                    .find_map(|t| self.token_to_definable_cs(t))
                    .map_or(false, |cid| self.is_cs_defined_not_relax(cid));
                let take_true = if name == "ifdef" { is_def } else { !is_def };
                if take_true { true_toks } else { false_toks }
            }
            "ifcsdef" | "ifcsundef" => {
                let cname_toks = self.read_macro_arg();
                let exp = self.expand_token_vec(cname_toks);
                let cname = self.tokens_to_plain_text(&exp);
                let true_toks = self.read_macro_arg();
                let false_toks = self.read_macro_arg();
                let is_def = self
                    .interner
                    .lookup(cname.trim())
                    .map_or(false, |cid| self.is_cs_defined_not_relax(cid));
                let take_true = if name == "ifcsdef" { is_def } else { !is_def };
                if take_true { true_toks } else { false_toks }
            }
            "ifdefempty" | "ifcsempty" => {
                let target_toks = self.read_macro_arg();
                let cid_opt = if name == "ifdefempty" {
                    target_toks
                        .into_iter()
                        .find_map(|t| self.token_to_definable_cs(t))
                } else {
                    let exp = self.expand_token_vec(target_toks);
                    let cname = self.tokens_to_plain_text(&exp);
                    self.interner.lookup(cname.trim())
                };
                let true_toks = self.read_macro_arg();
                let false_toks = self.read_macro_arg();
                let is_empty = cid_opt.map_or(false, |cid| match self.eqtb.cs(cid) {
                    CsBinding::Macro(mid) => self.macros.get(mid).body.is_empty(),
                    _ => false,
                });
                if is_empty { true_toks } else { false_toks }
            }
            "ifstrequal" => {
                let a = self.read_macro_arg();
                let b = self.read_macro_arg();
                let true_toks = self.read_macro_arg();
                let false_toks = self.read_macro_arg();
                if self.tokens_to_serialized_tex(&a) == self.tokens_to_serialized_tex(&b) {
                    true_toks
                } else {
                    false_toks
                }
            }
            "ifstrempty" | "ifblank" | "notblank" => {
                let arg = self.read_macro_arg();
                let true_toks = self.read_macro_arg();
                let false_toks = self.read_macro_arg();
                let is_blank = arg.iter().all(|t| {
                    matches!(
                        t.kind,
                        TokenKind::Char {
                            cat: CatCode::Space,
                            ..
                        }
                    )
                });
                let take_true = match name.as_str() {
                    "ifstrempty" => arg.is_empty(),
                    "ifblank" => is_blank,
                    _ => !is_blank,
                };
                if take_true { true_toks } else { false_toks }
            }
            "iftoggle" | "nottoggle" | "ifbool" | "notbool" => {
                let name_toks = self.read_macro_arg();
                let exp = self.expand_token_vec(name_toks);
                let tname = self.tokens_to_plain_text(&exp);
                let clean = tname.trim();
                let true_toks = self.read_macro_arg();
                let false_toks = self.read_macro_arg();
                let mut is_on = false;
                for cand in [format!("etb@tgl@{clean}"), format!("if{clean}")] {
                    if let Some(cid) = self.interner.lookup(&cand) {
                        if let CsBinding::Primitive(pv) = self.eqtb.cs(cid) {
                            if PrimId::from_u16(pv) == Some(PrimId::IfTrue) {
                                is_on = true;
                                break;
                            }
                        }
                    }
                }
                let take_true = if name.starts_with("not") { !is_on } else { is_on };
                if take_true { true_toks } else { false_toks }
            }
            "ifnumcomp" => {
                let lhs_toks = self.read_macro_arg();
                let op_toks = self.read_macro_arg();
                let rhs_toks = self.read_macro_arg();
                let true_toks = self.read_macro_arg();
                let false_toks = self.read_macro_arg();
                let lhs = self.eval_tokens_as_int(lhs_toks);
                let op = self.tokens_to_plain_text(&op_toks);
                let rhs = self.eval_tokens_as_int(rhs_toks);
                let ok = match op.trim() {
                    "<" => lhs < rhs,
                    ">" => lhs > rhs,
                    _ => lhs == rhs,
                };
                if ok { true_toks } else { false_toks }
            }
            "ifdimcomp" => {
                let lhs_toks = self.read_macro_arg();
                let op_toks = self.read_macro_arg();
                let rhs_toks = self.read_macro_arg();
                let true_toks = self.read_macro_arg();
                let false_toks = self.read_macro_arg();
                let lhs = self.eval_tokens_as_dimen(lhs_toks);
                let op = self.tokens_to_plain_text(&op_toks);
                let rhs = self.eval_tokens_as_dimen(rhs_toks);
                let ok = match op.trim() {
                    "<" => lhs < rhs,
                    ">" => lhs > rhs,
                    _ => lhs == rhs,
                };
                if ok { true_toks } else { false_toks }
            }
            "ifboolexpr" => {
                let expr_toks = self.read_macro_arg();
                let true_toks = self.read_macro_arg();
                let false_toks = self.read_macro_arg();
                if self.eval_etoolbox_boolexpr(&expr_toks) {
                    true_toks
                } else {
                    false_toks
                }
            }
            "csuse" | "@nameuse" => {
                let name_toks = self.read_macro_arg();
                let exp = self.expand_token_vec(name_toks);
                let cname = self.tokens_to_plain_text(&exp);
                if let Some(cid) = self.interner.lookup(cname.trim()) {
                    if !matches!(self.eqtb.cs(cid), CsBinding::Undefined) {
                        return vec![Token::new(TokenKind::ControlSeq(cid), span)];
                    }
                }
                Vec::new()
            }
            "expandonce" => {
                let arg = self.read_macro_arg();
                if arg.len() == 1 {
                    if let TokenKind::ControlSeq(cid) = arg[0].kind {
                        if let CsBinding::Macro(mid) = self.eqtb.cs(cid) {
                            let mdef = self.macros.get(mid);
                            if mdef.param_count == 0 && mdef.prefix_tokens.is_empty() {
                                return mdef.body.clone();
                            }
                        }
                    }
                }
                arg
            }
            "@slowromancap" => {
                let mut skipped = Vec::new();
                let mut opened_brace = false;
                while let Some(t) = self.next_raw_token() {
                    match t.kind {
                        TokenKind::Char {
                            cat: CatCode::Space,
                            ..
                        } => skipped.push(t),
                        TokenKind::Char {
                            cat: CatCode::BeginGroup,
                            ..
                        } => {
                            opened_brace = true;
                            break;
                        }
                        _ => {
                            skipped.push(t);
                            self.push_tokens(skipped);
                            break;
                        }
                    }
                }
                if opened_brace {
                    let grp = self.read_balanced_group_already_opened();
                    let exp = self.expand_token_vec(grp);
                    let s = self.tokens_to_plain_text(&exp);
                    let out = if let Ok(n) = s.trim().parse::<i32>() {
                        Self::to_roman_lower(n).to_ascii_uppercase()
                    } else {
                        s.to_ascii_uppercase()
                    };
                    Self::str_to_other_tokens(&out, span)
                } else {
                    let mut buf = String::new();
                    while let Some(tok) = self.next_expanded_token() {
                        match tok.kind {
                            TokenKind::Char { ch: '@', .. } => break,
                            TokenKind::Char { ch, .. } => buf.push(ch.to_ascii_uppercase()),
                            _ => break,
                        }
                    }
                    Self::str_to_other_tokens(&buf, span)
                }
            }
            "Romannum" | "romannum" => {
                let grp = self.read_macro_arg();
                let exp = self.expand_token_vec(grp);
                let s = self.tokens_to_plain_text(&exp);
                let n = s.trim().parse::<i32>().unwrap_or(0);
                let r = Self::to_roman_lower(n);
                let out = if name == "Romannum" {
                    r.to_ascii_uppercase()
                } else {
                    r
                };
                Self::str_to_other_tokens(&out, span)
            }
            "magstephalf" => Self::str_to_other_tokens("1095", span),
            "magstep" => {
                let n = self.read_integer();
                let s = match n {
                    0 => "1000",
                    1 => "1200",
                    2 => "1440",
                    3 => "1728",
                    4 => "2074",
                    _ => "2488",
                };
                Self::str_to_other_tokens(s, span)
            }
            "IfNoValueTF" | "IfValueTF" | "IfBooleanTF" | "IfNoValueT" | "IfNoValueF"
            | "IfValueT" | "IfValueF" | "IfBooleanT" | "IfBooleanF" => {
                let arg = self.read_macro_arg();
                let s = self.tokens_to_plain_text(&arg);
                let st = s.trim();
                let is_noval = st.is_empty() || st == "-NoValue-" || st == "\\BooleanFalse";
                let is_bool_true =
                    st == "*" || st == "\\BooleanTrue" || st.eq_ignore_ascii_case("true");
                let cond = if name.starts_with("IfNoValue") {
                    is_noval
                } else if name.starts_with("IfValue") {
                    !is_noval
                } else {
                    is_bool_true
                };
                if name.ends_with("TF") {
                    let t_toks = self.read_macro_arg();
                    let f_toks = self.read_macro_arg();
                    if cond { t_toks } else { f_toks }
                } else if name.ends_with('T') {
                    let t_toks = self.read_macro_arg();
                    if cond { t_toks } else { Vec::new() }
                } else {
                    let f_toks = self.read_macro_arg();
                    if !cond { f_toks } else { Vec::new() }
                }
            }
            _ => Vec::new(),
        }
    }

    fn parse_xparse_argspec(
        &self,
        spec_toks: &[Token],
        span: SourceSpan,
    ) -> (u8, Option<Vec<Token>>) {
        let mut param_count = 0u8;
        let mut first_opt: Option<Vec<Token>> = None;
        let mut i = 0usize;
        while i < spec_toks.len() && param_count < 9 {
            match spec_toks[i].kind {
                TokenKind::Char {
                    cat: CatCode::Space,
                    ..
                } => {
                    i += 1;
                }
                TokenKind::Char { ch: '+' | '!', .. } => {
                    i += 1;
                }
                TokenKind::Char { ch: 'm' | 'g' | 's' | 'v', .. } => {
                    param_count += 1;
                    i += 1;
                }
                TokenKind::Char { ch: 'o', .. } => {
                    if param_count == 0 {
                        first_opt = Some(Self::str_to_other_tokens("-NoValue-", span));
                    }
                    param_count += 1;
                    i += 1;
                }
                TokenKind::Char { ch: 'O' | 'G', .. } => {
                    i += 1;
                    while i < spec_toks.len()
                        && matches!(
                            spec_toks[i].kind,
                            TokenKind::Char {
                                cat: CatCode::Space,
                                ..
                            }
                        )
                    {
                        i += 1;
                    }
                    let mut def_toks = Vec::new();
                    if i < spec_toks.len() && self.is_begin_group_token(&spec_toks[i]) {
                        i += 1;
                        let start = i;
                        let mut d = 1i32;
                        while i < spec_toks.len() && d > 0 {
                            if self.is_begin_group_token(&spec_toks[i]) {
                                d += 1;
                            } else if self.is_end_group_token(&spec_toks[i]) {
                                d -= 1;
                            }
                            i += 1;
                        }
                        def_toks = spec_toks[start..i.saturating_sub(1)].to_vec();
                    }
                    if param_count == 0 {
                        first_opt = Some(def_toks);
                    }
                    param_count += 1;
                }
                TokenKind::Char { ch: 'd' | 'r', .. } => {
                    param_count += 1;
                    i = (i + 3).min(spec_toks.len());
                }
                TokenKind::Char { ch: 'D' | 'R', .. } => {
                    i = (i + 3).min(spec_toks.len());
                    if i < spec_toks.len() && self.is_begin_group_token(&spec_toks[i]) {
                        i += 1;
                        let mut d = 1i32;
                        while i < spec_toks.len() && d > 0 {
                            if self.is_begin_group_token(&spec_toks[i]) {
                                d += 1;
                            } else if self.is_end_group_token(&spec_toks[i]) {
                                d -= 1;
                            }
                            i += 1;
                        }
                    }
                    param_count += 1;
                }
                TokenKind::Char { ch: 'u', .. } => {
                    i += 1;
                    if i < spec_toks.len() && self.is_begin_group_token(&spec_toks[i]) {
                        i += 1;
                        let mut d = 1i32;
                        while i < spec_toks.len() && d > 0 {
                            if self.is_begin_group_token(&spec_toks[i]) {
                                d += 1;
                            } else if self.is_end_group_token(&spec_toks[i]) {
                                d -= 1;
                            }
                            i += 1;
                        }
                    }
                    param_count += 1;
                }
                _ => {
                    i += 1;
                }
            }
        }
        (param_count, first_opt)
    }

    fn handle_etoolbox_stmt(&mut self, cs_id: CsId, span: SourceSpan) -> Option<StomachCommand> {
        let name = self.bound_prim_name(cs_id).to_string();
        match name.as_str() {
            "newtoggle" | "providetoggle" => {
                let global = self.take_global_flag();
                let tname = self.read_braced_or_word_text();
                let clean = tname.trim();
                if !clean.is_empty() {
                    let tid = self.interner.intern(&format!("etb@tgl@{clean}"));
                    if name == "newtoggle" || matches!(self.eqtb.cs(tid), CsBinding::Undefined) {
                        self.eqtb
                            .set_cs(tid, CsBinding::Primitive(PrimId::IfFalse as u16), global);
                    }
                }
            }
            "toggletrue" | "togglefalse" => {
                let global = self.take_global_flag();
                let tname = self.read_braced_or_word_text();
                let clean = tname.trim();
                if !clean.is_empty() {
                    let tid = self.interner.intern(&format!("etb@tgl@{clean}"));
                    let pv = if name == "toggletrue" {
                        PrimId::IfTrue as u16
                    } else {
                        PrimId::IfFalse as u16
                    };
                    self.eqtb.set_cs(tid, CsBinding::Primitive(pv), global);
                }
            }
            "settoggle" => {
                let global = self.take_global_flag();
                let tname = self.read_braced_or_word_text();
                let val = self.read_braced_or_word_text();
                let clean = tname.trim();
                if !clean.is_empty() {
                    let tid = self.interner.intern(&format!("etb@tgl@{clean}"));
                    let pv = if val.trim().eq_ignore_ascii_case("true") {
                        PrimId::IfTrue as u16
                    } else {
                        PrimId::IfFalse as u16
                    };
                    self.eqtb.set_cs(tid, CsBinding::Primitive(pv), global);
                }
            }
            "csdef" | "csgdef" | "csedef" | "csxdef" | "@namedef" => {
                let cname_toks = self.read_macro_arg();
                let exp = self.expand_token_vec(cname_toks);
                let cname = self.tokens_to_plain_text(&exp);
                let target_id = self.interner.intern(cname.trim());
                self.back_input(Token::new(TokenKind::ControlSeq(target_id), span));
                let is_global = matches!(name.as_str(), "csgdef" | "csxdef");
                let is_expanded = matches!(name.as_str(), "csedef" | "csxdef");
                self.pending_long = true;
                self.handle_def(is_global, is_expanded);
            }
            "cslet" => {
                let global = self.take_global_flag();
                let cname_toks = self.read_macro_arg();
                let exp = self.expand_token_vec(cname_toks);
                let cname = self.tokens_to_plain_text(&exp);
                let target_id = self.interner.intern(cname.trim());
                self.consume_optional_equals();
                if let Some(rhs) = self.next_raw_token() {
                    self.assign_let_target(target_id, rhs, global);
                }
            }
            "csletcs" => {
                let global = self.take_global_flag();
                let c1_toks = self.read_macro_arg();
                let c2_toks = self.read_macro_arg();
                let e1 = self.expand_token_vec(c1_toks);
                let e2 = self.expand_token_vec(c2_toks);
                let n1 = self.tokens_to_plain_text(&e1);
                let n2 = self.tokens_to_plain_text(&e2);
                let id1 = self.interner.intern(n1.trim());
                let id2 = self.interner.intern(n2.trim());
                let b = self.eqtb.cs(id2);
                self.eqtb.set_cs(id1, b, global);
            }
            "g@addto@macro" | "appto" | "gappto" | "preto" | "gpreto" | "eappto" | "xappto" => {
                let is_global = matches!(
                    name.as_str(),
                    "g@addto@macro" | "gappto" | "gpreto" | "xappto"
                ) || self.take_global_flag();
                let is_pre = matches!(name.as_str(), "preto" | "gpreto");
                let is_exp = matches!(name.as_str(), "eappto" | "xappto");
                let target_opt = self.read_definable_cs_arg();
                let raw_code = self.read_macro_arg();
                let code = if is_exp {
                    self.expand_token_vec(raw_code)
                } else {
                    raw_code
                };
                if let Some(tid) = target_opt {
                    let compiled = Self::compile_param_slots(&code);
                    match self.eqtb.cs(tid) {
                        CsBinding::Macro(mid) => {
                            let mut mdef = self.macros.get(mid).clone();
                            if is_pre {
                                let mut combined = compiled;
                                combined.extend(mdef.body);
                                mdef.body = combined;
                            } else {
                                mdef.body.extend(compiled);
                            }
                            let new_mid = self.macros.alloc(mdef);
                            self.eqtb.set_cs(tid, CsBinding::Macro(new_mid), is_global);
                            self.maybe_collect_macros();
                        }
                        CsBinding::Undefined => {
                            let new_mid = self.macros.alloc(MacroDef {
                                name: tid,
                                param_count: 0,
                                prefix_tokens: Vec::new(),
                                param_delimiters: Vec::new(),
                                optional_default: None,
                                long: true,
                                outer: false,
                                protected: false,
                                body: compiled,
                            });
                            self.eqtb.set_cs(tid, CsBinding::Macro(new_mid), is_global);
                            self.maybe_collect_macros();
                        }
                        _ => {}
                    }
                }
            }
            "patchcmd" => {
                let target_opt = self.read_definable_cs_arg();
                let search_raw = self.read_macro_arg();
                let repl_raw = self.read_macro_arg();
                let succ_toks = self.read_macro_arg();
                let fail_toks = self.read_macro_arg();
                let mut patched = false;
                if let Some(tid) = target_opt {
                    match self.eqtb.cs(tid) {
                        CsBinding::Macro(mid) => {
                            let mut mdef = self.macros.get(mid).clone();
                            let needle = Self::compile_param_slots(&search_raw);
                            let repl = Self::compile_param_slots(&repl_raw);
                            if needle.is_empty() {
                                mdef.body.extend(repl);
                                let new_mid = self.macros.alloc(mdef);
                                self.eqtb.set_cs(tid, CsBinding::Macro(new_mid), false);
                                patched = true;
                            } else if mdef.body.len() >= needle.len() {
                                for pos in 0..=(mdef.body.len() - needle.len()) {
                                    if tokens_match_template(
                                        &mdef.body[pos..pos + needle.len()],
                                        &needle,
                                    ) {
                                        mdef.body.splice(pos..pos + needle.len(), repl);
                                        let new_mid = self.macros.alloc(mdef);
                                        self.eqtb.set_cs(tid, CsBinding::Macro(new_mid), false);
                                        patched = true;
                                        break;
                                    }
                                }
                            }
                            self.maybe_collect_macros();
                        }
                        CsBinding::Primitive(_) | CsBinding::Undefined => {
                            patched = true;
                        }
                        _ => {}
                    }
                }
                self.push_tokens(if patched { succ_toks } else { fail_toks });
            }
            "pretocmd" | "apptocmd" => {
                let target_opt = self.read_definable_cs_arg();
                let code_raw = self.read_macro_arg();
                let succ_toks = self.read_macro_arg();
                let fail_toks = self.read_macro_arg();
                let mut ok = false;
                if let Some(tid) = target_opt {
                    match self.eqtb.cs(tid) {
                        CsBinding::Macro(mid) => {
                            let mut mdef = self.macros.get(mid).clone();
                            let code = Self::compile_param_slots(&code_raw);
                            if name == "pretocmd" {
                                let mut combined = code;
                                combined.extend(mdef.body);
                                mdef.body = combined;
                            } else {
                                mdef.body.extend(code);
                            }
                            let new_mid = self.macros.alloc(mdef);
                            self.eqtb.set_cs(tid, CsBinding::Macro(new_mid), false);
                            self.maybe_collect_macros();
                            ok = true;
                        }
                        CsBinding::Primitive(_) | CsBinding::Undefined => {
                            ok = true;
                        }
                        _ => {}
                    }
                }
                self.push_tokens(if ok { succ_toks } else { fail_toks });
            }
            "AtBeginEnvironment" | "BeforeBeginEnvironment" | "AtEndEnvironment"
            | "AfterEndEnvironment" => {
                let env = self.read_braced_or_word_text();
                let code = self.read_macro_arg();
                let hook_name = if name.contains("Begin") {
                    format!("__ftx_env_beg_{}", env.trim())
                } else {
                    format!("__ftx_env_end_{}", env.trim())
                };
                let hid = self.interner.intern(&hook_name);
                match self.eqtb.cs(hid) {
                    CsBinding::Macro(mid) => {
                        let mut mdef = self.macros.get(mid).clone();
                        mdef.body.extend(code);
                        let new_mid = self.macros.alloc(mdef);
                        self.eqtb.set_cs(hid, CsBinding::Macro(new_mid), true);
                    }
                    _ => {
                        let new_mid = self.macros.alloc(MacroDef {
                            name: hid,
                            param_count: 0,
                            prefix_tokens: Vec::new(),
                            param_delimiters: Vec::new(),
                            optional_default: None,
                            long: true,
                            outer: false,
                            protected: false,
                            body: code,
                        });
                        self.eqtb.set_cs(hid, CsBinding::Macro(new_mid), true);
                    }
                }
                self.maybe_collect_macros();
            }
            "AfterEndPreamble" => {
                let toks = self.read_macro_arg();
                if self.in_document {
                    self.push_tokens(toks);
                } else {
                    self.at_begin_document_hooks.push(toks);
                }
            }
            "@ifnextchar" => {
                let ch_toks = self.read_macro_arg();
                let true_toks = self.read_macro_arg();
                let false_toks = self.read_macro_arg();
                let target = ch_toks.first().copied();
                let mut peek_opt = None;
                while let Some(t) = self.next_raw_token() {
                    if matches!(
                        t.kind,
                        TokenKind::Char {
                            cat: CatCode::Space,
                            ..
                        }
                    ) {
                        continue;
                    }
                    peek_opt = Some(t);
                    break;
                }
                let matched = match (target, peek_opt) {
                    (Some(a), Some(b)) => match (a.kind, b.kind) {
                        (TokenKind::Char { ch: ca, .. }, TokenKind::Char { ch: cb, .. }) => {
                            ca == cb
                        }
                        (TokenKind::ControlSeq(ia), TokenKind::ControlSeq(ib)) => ia == ib,
                        _ => false,
                    },
                    _ => false,
                };
                let mut out = if matched { true_toks } else { false_toks };
                if let Some(p) = peek_opt {
                    out.push(p);
                }
                self.push_tokens(out);
            }
            "@ifstar" => {
                let true_toks = self.read_macro_arg();
                let false_toks = self.read_macro_arg();
                if self.consume_optional_star() {
                    self.push_tokens(true_toks);
                } else {
                    self.push_tokens(false_toks);
                }
            }
            "@for" => {
                let mut var_cs = None;
                while let Some(t) = self.next_raw_token() {
                    if matches!(
                        t.kind,
                        TokenKind::Char {
                            cat: CatCode::Space,
                            ..
                        }
                    ) {
                        continue;
                    }
                    var_cs = self.token_to_definable_cs(t);
                    break;
                }
                while let Some(t) = self.next_raw_token() {
                    if matches!(t.kind, TokenKind::Char { ch: '=', .. }) {
                        break;
                    }
                }
                let mut list_toks = Vec::new();
                while let Some(t) = self.next_raw_token() {
                    if let TokenKind::ControlSeq(cid) = t.kind {
                        if self.interner.resolve(cid) == "do" {
                            break;
                        }
                    }
                    list_toks.push(t);
                }
                let body_toks = self.read_macro_arg();
                if let Some(vid) = var_cs {
                    let list_exp = self.expand_token_vec(list_toks);
                    let is_ws_only = list_exp.iter().all(|t| {
                        matches!(
                            t.kind,
                            TokenKind::Char {
                                cat: CatCode::Space,
                                ..
                            }
                        )
                    });
                    if !is_ws_only {
                        let mut items: Vec<Vec<Token>> = vec![Vec::new()];
                        let mut d = 0i32;
                        for t in list_exp {
                            match t.kind {
                                TokenKind::Char {
                                    cat: CatCode::BeginGroup,
                                    ..
                                } => {
                                    d += 1;
                                    items.last_mut().unwrap().push(t);
                                }
                                TokenKind::Char {
                                    cat: CatCode::EndGroup,
                                    ..
                                } => {
                                    d = (d - 1).max(0);
                                    items.last_mut().unwrap().push(t);
                                }
                                TokenKind::Char { ch: ',', .. } if d == 0 => {
                                    items.push(Vec::new());
                                }
                                _ => items.last_mut().unwrap().push(t),
                            }
                        }
                        let def_id = self.interner.intern("def");
                        let mut expanded_loop = Vec::new();
                        for item in items {
                            expanded_loop.push(Token::new(TokenKind::ControlSeq(def_id), span));
                            expanded_loop.push(Token::new(TokenKind::ControlSeq(vid), span));
                            expanded_loop.push(Token::new(
                                TokenKind::Char {
                                    ch: '{',
                                    cat: CatCode::BeginGroup,
                                },
                                span,
                            ));
                            expanded_loop.extend(item);
                            expanded_loop.push(Token::new(
                                TokenKind::Char {
                                    ch: '}',
                                    cat: CatCode::EndGroup,
                                },
                                span,
                            ));
                            expanded_loop.extend(body_toks.iter().copied());
                        }
                        self.push_tokens(expanded_loop);
                    }
                }
            }
            "IfFileExists" | "InputIfFileExists" => {
                let fname_raw = self.read_braced_or_word_text();
                let true_toks = self.read_macro_arg();
                let false_toks = self.read_macro_arg();
                let clean = fname_raw.trim();
                let cand_tex = if clean.contains('.') {
                    clean.to_string()
                } else {
                    format!("{clean}.tex")
                };
                let found_bytes = self
                    .lookup_virtual_or_vfs_bytes(clean)
                    .map(|b| (clean.to_string(), b))
                    .or_else(|| {
                        self.lookup_virtual_or_vfs_bytes(&cand_tex)
                            .map(|b| (cand_tex, b))
                    });
                let sty_emulated = clean
                    .strip_suffix(".sty")
                    .map_or(false, Self::is_emulated_package);
                if let Some((shown, bytes)) = found_bytes {
                    if name == "InputIfFileExists" {
                        let fid = self.register_input_file(&shown);
                        self.push_frame(InputFrame::from_source(fid, bytes, 0, 1));
                    }
                    self.push_tokens(true_toks);
                } else if sty_emulated && name == "IfFileExists" {
                    self.push_tokens(true_toks);
                } else {
                    self.push_tokens(false_toks);
                }
            }
            "DeclareUnicodeCharacter" | "@addtoreset" => {
                let _ = self.read_macro_arg();
                let _ = self.read_macro_arg();
            }
            "newcommandtwoopt" => {
                let _ = self.consume_optional_star();
                let target_opt = self.read_definable_cs_arg();
                let param_count = self
                    .try_read_bracket_tokens()
                    .and_then(|t| self.tokens_to_plain_text(&t).trim().parse::<u8>().ok())
                    .unwrap_or(0);
                let opt1 = self.try_read_bracket_tokens();
                let _opt2 = self.try_read_bracket_tokens();
                let raw_body = self.read_macro_arg();
                if let Some(tid) = target_opt {
                    let mid = self.macros.alloc(MacroDef {
                        name: tid,
                        param_count,
                        prefix_tokens: Vec::new(),
                        param_delimiters: vec![Vec::new(); param_count as usize],
                        optional_default: opt1,
                        long: true,
                        outer: false,
                        protected: false,
                        body: Self::compile_param_slots(&raw_body),
                    });
                    self.eqtb.set_cs(tid, CsBinding::Macro(mid), false);
                    self.maybe_collect_macros();
                }
            }
            "NewDocumentCommand"
            | "RenewDocumentCommand"
            | "ProvideDocumentCommand"
            | "DeclareDocumentCommand" => {
                let target_opt = self.read_definable_cs_arg();
                let spec_toks = self.read_macro_arg();
                let raw_body = self.read_macro_arg();
                if let Some(tid) = target_opt {
                    if name == "ProvideDocumentCommand"
                        && !matches!(self.eqtb.cs(tid), CsBinding::Undefined)
                    {
                        return None;
                    }
                    let (param_count, optional_default) =
                        self.parse_xparse_argspec(&spec_toks, span);
                    let mid = self.macros.alloc(MacroDef {
                        name: tid,
                        param_count,
                        prefix_tokens: Vec::new(),
                        param_delimiters: vec![Vec::new(); param_count as usize],
                        optional_default,
                        long: true,
                        outer: false,
                        protected: false,
                        body: Self::compile_param_slots(&raw_body),
                    });
                    self.eqtb.set_cs(tid, CsBinding::Macro(mid), false);
                    self.maybe_collect_macros();
                }
            }
            "NewDocumentEnvironment"
            | "RenewDocumentEnvironment"
            | "ProvideDocumentEnvironment"
            | "DeclareDocumentEnvironment" => {
                let env_name = self.read_braced_or_word_text();
                let spec_toks = self.read_macro_arg();
                let beg_raw = self.read_macro_arg();
                let end_raw = self.read_macro_arg();
                let clean = env_name.trim();
                if !clean.is_empty() {
                    let beg_id = self.interner.intern(clean);
                    let end_id = self.interner.intern(&format!("end{clean}"));
                    if name == "ProvideDocumentEnvironment"
                        && !matches!(self.eqtb.cs(beg_id), CsBinding::Undefined)
                    {
                        return None;
                    }
                    let (param_count, optional_default) =
                        self.parse_xparse_argspec(&spec_toks, span);
                    let beg_mid = self.macros.alloc(MacroDef {
                        name: beg_id,
                        param_count,
                        prefix_tokens: Vec::new(),
                        param_delimiters: vec![Vec::new(); param_count as usize],
                        optional_default,
                        long: true,
                        outer: false,
                        protected: false,
                        body: Self::compile_param_slots(&beg_raw),
                    });
                    let end_clean: Vec<Token> = Self::compile_param_slots(&end_raw)
                        .into_iter()
                        .filter(|t| !matches!(t.kind, TokenKind::ParamSlot(_)))
                        .collect();
                    let end_mid = self.macros.alloc(MacroDef {
                        name: end_id,
                        param_count: 0,
                        prefix_tokens: Vec::new(),
                        param_delimiters: Vec::new(),
                        optional_default: None,
                        long: true,
                        outer: false,
                        protected: false,
                        body: end_clean,
                    });
                    self.eqtb.set_cs(beg_id, CsBinding::Macro(beg_mid), false);
                    self.eqtb.set_cs(end_id, CsBinding::Macro(end_mid), false);
                    self.maybe_collect_macros();
                }
            }
            _ => {}
        }
        None
    }

    fn handle_tikz_standalone_cmd(
        &mut self,
        cs_id: CsId,
        span: SourceSpan,
    ) -> Option<StomachCommand> {
        let name = self.bound_prim_name(cs_id).to_string();
        match name.as_str() {
            "draw" | "filldraw" | "node" | "coordinate" | "clip" | "shade" | "shadedraw" => {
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
                let body_str = format!("\\{name} {}", self.tokens_to_serialized_tex(&stmt_toks));
                self.in_hmode_hint = true;
                return Some(self.build_tikz_stomach_command(None, &body_str, span));
            }
            "CompileMatrices" | "UseAllTwocells" | "LaTeXdiagrams" => {}
            "pgfdeclarelayer" | "pgfsetlayers" | "xyoption" => {
                let _ = self.read_macro_arg();
            }
            "SelectTips" | "pgfplotscreateplotcyclelist" => {
                let _ = self.read_macro_arg();
                let _ = self.read_macro_arg();
            }
            "pgfdeclareimage" => {
                let _ = self.try_read_bracket_tokens();
                let _ = self.read_macro_arg();
                let _ = self.read_macro_arg();
            }
            "pgfplotstableread" => {
                let _ = self.try_read_bracket_tokens();
                let _ = self.read_macro_arg();
                let mut skipped = Vec::new();
                while let Some(t) = self.next_raw_token() {
                    match t.kind {
                        TokenKind::Char {
                            cat: CatCode::Space,
                            ..
                        } => skipped.push(t),
                        TokenKind::ControlSeq(cid) => {
                            let cname = self.interner.resolve(cid).to_string();
                            self.define_simple_macro(&cname, 0, "", span);
                            break;
                        }
                        _ => {
                            skipped.push(t);
                            self.push_tokens(skipped);
                            break;
                        }
                    }
                }
            }
            "pgfmathparse" => {
                let _ = self.read_macro_arg();
                self.define_simple_macro("pgfmathresult", 0, "0", span);
            }
            "pgfmathsetmacro" | "pgfmathtruncatemacro" => {
                let target_opt = self.read_definable_cs_arg();
                let expr_toks = self.read_macro_arg();
                let exp = self.expand_token_vec(expr_toks);
                let val_s = self.tokens_to_plain_text(&exp);
                let out = val_s
                    .trim()
                    .parse::<f64>()
                    .map(|v| {
                        if name == "pgfmathtruncatemacro" {
                            (v as i64).to_string()
                        } else {
                            v.to_string()
                        }
                    })
                    .unwrap_or_else(|_| String::from("0"));
                if let Some(tid) = target_opt {
                    let cname = self.interner.resolve(tid).to_string();
                    self.define_simple_macro(&cname, 0, &out, span);
                }
            }
            _ => {}
        }
        None
    }

    fn handle_wave3_meta_cmd(&mut self, cs_id: CsId, span: SourceSpan) -> Option<StomachCommand> {
        let name = self.bound_prim_name(cs_id).to_string();
        match name.as_str() {
            "nipsfinalcopy" | "iclrfinalcopy" | "ijcaifinalcopy" | "nocopyright"
            | "printccsdesc" | "noaffiliation" | "theendnotes" => {}
            "Author" => {
                let a = self.read_braced_or_word_text();
                if self.author_text.is_empty() {
                    self.author_text = a;
                }
            }
            "Name" | "AuthorNames" | "affiliations" | "emails" | "Address" => {
                let _ = self.try_read_bracket_tokens();
                let body = self.read_macro_arg();
                if self.in_document {
                    self.push_tokens(body);
                }
            }
            "twoauthors" => {
                let a1 = self.read_braced_or_word_text();
                let _aff1 = self.read_macro_arg();
                let a2 = self.read_braced_or_word_text();
                let _aff2 = self.read_macro_arg();
                self.author_text = format!("{}, {}", a1.trim(), a2.trim());
            }
            "threeauthors" => {
                let a1 = self.read_braced_or_word_text();
                let _aff1 = self.read_macro_arg();
                let a2 = self.read_braced_or_word_text();
                let _aff2 = self.read_macro_arg();
                let a3 = self.read_braced_or_word_text();
                let _aff3 = self.read_macro_arg();
                self.author_text = format!("{}, {}, {}", a1.trim(), a2.trim(), a3.trim());
            }
            "fourauthors" => {
                let mut names = Vec::new();
                for _ in 0..4 {
                    names.push(self.read_braced_or_word_text().trim().to_string());
                    let _ = self.read_macro_arg();
                }
                self.author_text = names.join(", ");
            }
            "twoaffiliations" | "icmlsetsymbol" => {
                let _ = self.read_macro_arg();
                let _ = self.read_macro_arg();
            }
            "authorinfo" => {
                let aname = self.read_braced_or_word_text();
                let _aff = self.read_macro_arg();
                let _email = self.read_macro_arg();
                if !self.author_text.is_empty() {
                    self.author_text.push_str(", ");
                }
                self.author_text.push_str(aname.trim());
            }
            "jmlrheading" => {
                for _ in 0..6 {
                    let _ = self.read_macro_arg();
                }
                if self.peek_is_begin_group() {
                    let _ = self.read_macro_arg();
                }
            }
            "thankstext" => {
                let _ = self.try_read_bracket_tokens();
                let _a1 = self.read_macro_arg();
                if self.peek_is_begin_group() {
                    let _a2 = self.read_macro_arg();
                }
            }
            "endnote" | "sthanks" | "authornote" | "titlenote" | "subtitlenote" => {
                let _ = self.try_read_bracket_tokens();
                let txt = self.read_braced_or_word_text();
                if self.in_document && !txt.trim().is_empty() {
                    let n = self.eqtb.count(CountReg::FOOTNOTE_NO) + 1;
                    self.eqtb.set_count(CountReg::FOOTNOTE_NO, n, true);
                    self.in_hmode_hint = true;
                    return Some(StomachCommand::Footnote {
                        marker: n.to_string(),
                        inline_superscript: true,
                        text: txt,
                        font_size: Scaled::from_pt_f64(8.0),
                        span,
                    });
                }
            }
            _ => {
                let _ = self.consume_optional_star();
                let _ = self.try_read_bracket_tokens();
                let _ = self.read_macro_arg();
            }
        }
        None
    }

    fn handle_wave3_meta_cmd2(&mut self, cs_id: CsId, span: SourceSpan) -> Option<StomachCommand> {
        let name = self.bound_prim_name(cs_id).to_string();
        match name.as_str() {
            "IEEEpubidadjcol" | "IEEEyessubnumber" | "IEEEnosubnumber" | "widetext"
            | "endwidetext" => {}
            "IEEEQED" | "IEEEQEDclosed" | "IEEEQEDopen" => {
                let snip = if self.in_math {
                    "\\square"
                } else {
                    "\\hfill $\\square$"
                };
                self.push_tex_snippet(snip, span);
            }
            "IEEEcompsoctitleabstractindextext"
            | "IEEEdisplaynotcompsoctitleabstractindextext"
            | "IEEEraisesectionheading" => {
                let body = self.read_macro_arg();
                self.push_tokens(body);
            }
            "headers" => {
                let _ = self.read_macro_arg();
                let _ = self.read_macro_arg();
            }
            "category" => {
                let _ = self.read_macro_arg();
                let _ = self.read_macro_arg();
                let _ = self.read_macro_arg();
                let _ = self.try_read_bracket_tokens();
            }
            _ => {
                let _ = self.consume_optional_star();
                let _ = self.try_read_bracket_tokens();
                let _ = self.read_macro_arg();
            }
        }
        None
    }

    fn handle_wave3_theorem_cmd(
        &mut self,
        cs_id: CsId,
        span: SourceSpan,
    ) -> Option<StomachCommand> {
        let name = self.bound_prim_name(cs_id).to_string();
        match name.as_str() {
            "newtheoremstyle" => {
                for _ in 0..9 {
                    let _ = self.read_macro_arg();
                }
            }
            "declaretheoremstyle" => {
                let _ = self.try_read_bracket_tokens();
                let _ = self.read_macro_arg();
                let _ = self.try_read_bracket_tokens();
            }
            "declaretheorem" => {
                let opts1 = self
                    .try_read_bracket_tokens()
                    .map(|t| self.tokens_to_plain_text(&t))
                    .unwrap_or_default();
                let env_name = self.read_braced_or_word_text().trim().to_string();
                let opts2 = self
                    .try_read_bracket_tokens()
                    .map(|t| self.tokens_to_plain_text(&t))
                    .unwrap_or_default();
                let opts = format!("{opts1},{opts2}");
                let mut title = {
                    let mut c = env_name.chars();
                    match c.next() {
                        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
                        None => String::from("Theorem"),
                    }
                };
                let mut numbered = true;
                let mut within_section = false;
                let mut italic_body = true;
                for kv in opts.split(',') {
                    let item = kv.trim();
                    if item == "numbered=no" || item == "numbered=false" {
                        numbered = false;
                    } else if let Some((k, v)) = item.split_once('=') {
                        let kt = k.trim();
                        let vt = v.trim().trim_matches(|c| c == '{' || c == '}');
                        match kt {
                            "name" | "title" => title = vt.to_string(),
                            "numberwithin" | "within" | "parent" => {
                                within_section = vt == "section";
                            }
                            "style" => {
                                italic_body = !matches!(vt, "definition" | "remark");
                            }
                            _ => {}
                        }
                    }
                }
                let reg = if self.next_custom_counter < CountReg::CUSTOM_COUNTER_LIMIT {
                    let r = self.next_custom_counter;
                    self.next_custom_counter += 1;
                    r
                } else {
                    CountReg::THEOREM_NO
                };
                if !env_name.is_empty() {
                    self.theorem_defs.insert(
                        env_name,
                        TheoremEnvSpec {
                            title,
                            numbered,
                            counter_reg: reg,
                            within_section,
                            italic_body,
                        },
                    );
                }
            }
            "newmdtheoremenv" | "newframedtheorem" => {
                let _ = self.try_read_bracket_tokens();
                let nt_id = self.interner.intern("newtheorem");
                return self.dispatch_primitive(PrimId::NewTheorem, nt_id, span);
            }
            "newdefinition" => {
                let prev = self.theorem_style;
                self.theorem_style = TheoremStyleKind::Definition;
                let nt_id = self.interner.intern("newtheorem");
                let r = self.dispatch_primitive(PrimId::NewTheorem, nt_id, span);
                self.theorem_style = prev;
                return r;
            }
            "newproof" => {
                let _ = self.consume_optional_star();
                let env_name = self.read_braced_or_word_text().trim().to_string();
                let title = self.read_braced_or_word_text().trim().to_string();
                let _qed = self.try_read_bracket_tokens();
                if !env_name.is_empty() {
                    self.theorem_defs.insert(
                        env_name,
                        TheoremEnvSpec {
                            title,
                            numbered: false,
                            counter_reg: CountReg::THEOREM_NO,
                            within_section: false,
                            italic_body: false,
                        },
                    );
                }
            }
            "spnewtheorem" => {
                let star = self.consume_optional_star();
                let env_name = self.read_braced_or_word_text().trim().to_string();
                let _shared = self.try_read_bracket_tokens();
                let title = self.read_braced_or_word_text().trim().to_string();
                let within_opt = self
                    .try_read_bracket_tokens()
                    .map(|t| self.tokens_to_plain_text(&t));
                let _cap_font = self.read_macro_arg();
                let body_font_toks = self.read_macro_arg();
                let body_font_s = self.tokens_to_plain_text(&body_font_toks);
                let italic_body = body_font_s.contains("it");
                let reg = if self.next_custom_counter < CountReg::CUSTOM_COUNTER_LIMIT {
                    let r = self.next_custom_counter;
                    self.next_custom_counter += 1;
                    r
                } else {
                    CountReg::THEOREM_NO
                };
                if !env_name.is_empty() {
                    self.theorem_defs.insert(
                        env_name,
                        TheoremEnvSpec {
                            title,
                            numbered: !star,
                            counter_reg: reg,
                            within_section: within_opt.as_deref().map(str::trim) == Some("section"),
                            italic_body,
                        },
                    );
                }
            }
            "DeclareSIUnit" => {
                let _ = self.try_read_bracket_tokens();
                let cmd_opt = self.read_definable_cs_arg();
                let unit_txt = self.read_braced_or_word_text();
                if let Some(cid) = cmd_opt {
                    let cname = self.interner.resolve(cid).to_string();
                    self.define_simple_macro(&cname, 0, unit_txt.trim(), span);
                }
            }
            "numrange" => {
                let _ = self.try_read_bracket_tokens();
                let a = self.read_braced_or_word_text();
                let b = self.read_braced_or_word_text();
                self.push_tex_snippet(&format!("{}--{}", a.trim(), b.trim()), span);
            }
            _ => {
                let _ = self.read_macro_arg();
            }
        }
        None
    }

    fn handle_wave3_table_caption_cmd(
        &mut self,
        cs_id: CsId,
        span: SourceSpan,
    ) -> Option<StomachCommand> {
        let name = self.bound_prim_name(cs_id).to_string();
        match name.as_str() {
            "hdashline" | "svhline" | "botrule" | "colrule" | "topline" | "midline"
            | "bottomline" | "firsthline" | "lasthline" => {
                self.in_hmode_hint = false;
                return Some(StomachCommand::HRule {
                    height: Scaled::from_pt_f64(0.45),
                    width_opt: None,
                    vspace_before: Scaled::from_pt_f64(2.0),
                    vspace_after: Scaled::from_pt_f64(2.0),
                    span,
                });
            }
            "Xhline" | "@xhline" | "heavyrule" | "hlineB" => {
                let _ = self.read_macro_arg();
                self.in_hmode_hint = false;
                return Some(StomachCommand::HRule {
                    height: Scaled::from_pt_f64(0.8),
                    width_opt: None,
                    vspace_before: Scaled::from_pt_f64(2.5),
                    vspace_after: Scaled::from_pt_f64(2.5),
                    span,
                });
            }
            "clineB" => {
                let _ = self.read_macro_arg();
                let _ = self.read_macro_arg();
                self.in_hmode_hint = false;
                return Some(StomachCommand::HRule {
                    height: Scaled::from_pt_f64(0.4),
                    width_opt: None,
                    vspace_before: Scaled::from_pt_f64(1.5),
                    vspace_after: Scaled::from_pt_f64(1.5),
                    span,
                });
            }
            "vline" => {
                self.in_hmode_hint = true;
                return Some(StomachCommand::InlineRule {
                    width: Scaled::from_pt_f64(0.4),
                    height: Scaled::from_pt_f64(8.0),
                    depth: Scaled::from_pt_f64(2.0),
                    color_rgba: self.eqtb.color_rgba(),
                    span,
                });
            }
            "tabincell" => {
                let _align = self.read_macro_arg();
                let body = self.read_macro_arg();
                let mut filtered = Vec::with_capacity(body.len());
                for t in body {
                    if let TokenKind::ControlSeq(cid) = t.kind {
                        if matches!(self.interner.resolve(cid), "\\" | "newline" | "cr") {
                            filtered.push(Token::new(
                                TokenKind::Char {
                                    ch: ' ',
                                    cat: CatCode::Space,
                                },
                                span,
                            ));
                            continue;
                        }
                    }
                    filtered.push(t);
                }
                self.push_tokens(filtered);
            }
            "thead" => {
                let _ = self.try_read_bracket_tokens();
                let body = self.read_macro_arg();
                self.push_tokens(body);
            }
            "pbox" => {
                let _ = self.try_read_bracket_tokens();
                let _w = self.read_macro_arg();
                let body = self.read_macro_arg();
                self.push_tokens(body);
            }
            "backslashbox" | "diagbox" | "slashbox" => {
                let _ = self.try_read_bracket_tokens();
                let a = self.read_macro_arg();
                let b = self.read_macro_arg();
                let mut out = a;
                out.extend(Self::str_to_other_tokens(" / ", span));
                out.extend(b);
                self.push_tokens(out);
            }
            "rowcolors" => {
                let _ = self.try_read_bracket_tokens();
                let _ = self.read_macro_arg();
                let _ = self.read_macro_arg();
                let _ = self.read_macro_arg();
            }
            "hiderowcolors" | "showrowcolors" => {}
            "tablefootnote" => {
                let fn_id = self.interner.intern("footnote");
                return self.dispatch_primitive(PrimId::Footnote, fn_id, span);
            }
            "tnote" | "tablenotemark" => {
                let mk = self.read_braced_or_word_text();
                self.in_hmode_hint = true;
                self.push_scantokens_str(&format!("$^{{\\mathrm{{{}}}}}$", mk.trim()), span);
            }
            "tablenotetext" => {
                let mk = self.read_braced_or_word_text();
                let txt = self.read_macro_arg();
                let mut out = self.tokenize_tex_snippet(
                    &format!("\\par\\noindent\\footnotesize $^{{\\mathrm{{{}}}}}$ ", mk.trim()),
                    span,
                );
                out.extend(txt);
                out.extend(self.tokenize_tex_snippet("\\par", span));
                self.push_tokens(out);
            }
            "tablefoot" | "tablebib" | "tablecomments" | "tablerefs" => {
                let txt = self.read_macro_arg();
                let mut out = self.tokenize_tex_snippet("\\par\\noindent\\footnotesize ", span);
                out.extend(txt);
                out.extend(self.tokenize_tex_snippet("\\par", span));
                self.push_tokens(out);
            }
            "tablecaption" => {
                let cap_id = self.interner.intern("caption");
                return self.dispatch_primitive(PrimId::Caption, cap_id, span);
            }
            "colhead" | "twocolhead" => {
                let txt = self.read_macro_arg();
                let mut out = self.tokenize_tex_snippet("\\textbf{", span);
                out.extend(txt);
                out.push(Token::new(
                    TokenKind::Char {
                        ch: '}',
                        cat: CatCode::EndGroup,
                    },
                    span,
                ));
                self.push_tokens(out);
            }
            "nodata" => {
                self.push_tex_snippet("---", span);
            }
            "subcaption" => {
                let _ = self.consume_optional_star();
                let _ = self.try_read_bracket_tokens();
                let body = self.read_macro_arg();
                let sub_idx = self.eqtb.count(CountReg::ENUM_I) + 1;
                self.eqtb.set_count(CountReg::ENUM_I, sub_idx, true);
                let letter = ((b'a' + ((sub_idx - 1).clamp(0, 25) as u8)) as char).to_string();
                let in_table = self.env_stack.iter().any(|e| e.starts_with("table"));
                let parent_n = if in_table {
                    self.eqtb.count(CountReg::TABLE_NO) + 1
                } else {
                    self.eqtb.count(CountReg::FIGURE_NO) + 1
                };
                self.last_ref_value = format!("{parent_n}{letter}");
                let mut out = self.tokenize_tex_snippet(
                    &format!("\\par\\noindent\\footnotesize ({letter}) "),
                    span,
                );
                out.extend(body);
                out.extend(self.tokenize_tex_snippet("\\par", span));
                self.push_tokens(out);
            }
            "subcaptionbox" => {
                let _ = self.consume_optional_star();
                let _list_opt = self.try_read_bracket_tokens();
                let heading = self.read_macro_arg();
                let _w_opt = self.try_read_bracket_tokens();
                let _pos_opt = self.try_read_bracket_tokens();
                let body = self.read_macro_arg();
                let sub_idx = self.eqtb.count(CountReg::ENUM_I) + 1;
                self.eqtb.set_count(CountReg::ENUM_I, sub_idx, true);
                let letter = ((b'a' + ((sub_idx - 1).clamp(0, 25) as u8)) as char).to_string();
                let mut out = Vec::with_capacity(body.len() + heading.len() + 12);
                out.push(Token::new(
                    TokenKind::Char {
                        ch: '{',
                        cat: CatCode::BeginGroup,
                    },
                    span,
                ));
                out.extend(body);
                if !heading.is_empty() {
                    out.extend(Self::str_to_other_tokens(&format!(" ({letter}) "), span));
                    out.extend(heading);
                }
                out.push(Token::new(
                    TokenKind::Char {
                        ch: '}',
                        cat: CatCode::EndGroup,
                    },
                    span,
                ));
                self.push_tokens(out);
            }
            "DeclareCaptionLabelSeparator"
            | "DeclareCaptionLabelFormat"
            | "DeclareCaptionFormat"
            | "DeclareCaptionStyle" => {
                let _ = self.consume_optional_star();
                let _ = self.read_macro_arg();
                let _ = self.read_macro_arg();
            }
            "DeclareCaptionSubType" => {
                let _ = self.consume_optional_star();
                let _ = self.try_read_bracket_tokens();
                let _ = self.read_macro_arg();
            }
            "newfloatcommand" => {
                let cmd_s = self.read_braced_or_word_text();
                let _ftype = self.read_macro_arg();
                let _ = self.try_read_bracket_tokens();
                let _ = self.try_read_bracket_tokens();
                let clean = cmd_s.trim().trim_start_matches('\\');
                if !clean.is_empty() {
                    let id = self.interner.intern(clean);
                    self.eqtb.set_cs(
                        id,
                        CsBinding::Primitive(PrimId::Wave3TableCaptionCmd as u16),
                        false,
                    );
                }
            }
            "ffigbox" | "ttabbox" => {
                let _ = self.try_read_bracket_tokens();
                let _ = self.try_read_bracket_tokens();
                let _ = self.try_read_bracket_tokens();
                let cap = self.read_macro_arg();
                let obj = self.read_macro_arg();
                let mut out = obj;
                out.extend(cap);
                self.push_tokens(out);
            }
            "afterpage" => {
                let body = self.read_macro_arg();
                self.push_tokens(body);
            }
            _ => {
                let _ = self.try_read_bracket_tokens();
                let _ = self.read_macro_arg();
            }
        }
        None
    }

    fn handle_wave3_font_text_cmd(
        &mut self,
        cs_id: CsId,
        span: SourceSpan,
    ) -> Option<StomachCommand> {
        let name = self.bound_prim_name(cs_id).to_string();
        match name.as_str() {
            "eightpt" => {
                let mut fk = self.eqtb.font();
                fk.size_sp = Scaled::from_pt_f64(8.0);
                self.eqtb.set_font(fk, false);
                self.eqtb.set_skip(
                    SkipReg::BASELINESKIP,
                    GlueSpec::fixed(Scaled::from_pt_f64(9.5)),
                    false,
                );
            }
            "tenpt" => {
                let mut fk = self.eqtb.font();
                fk.size_sp = Scaled::from_pt_f64(10.0);
                self.eqtb.set_font(fk, false);
                self.eqtb.set_skip(
                    SkipReg::BASELINESKIP,
                    GlueSpec::fixed(Scaled::from_pt_f64(12.0)),
                    false,
                );
            }
            "fontencoding" => {
                let _ = self.read_braced_or_word_text();
            }
            "fontfamily" => {
                let fam = self.read_braced_or_word_text();
                let ft = fam.trim();
                let style = if ft.contains("tt") || ft == "pcr" || ft == "zi4" {
                    FontStyle::Typewriter
                } else {
                    FontStyle::Roman
                };
                let fk = FontKey::styled(style, self.eqtb.font().size_sp);
                self.eqtb.set_font(fk, false);
            }
            "fontseries" => {
                let ser = self.read_braced_or_word_text();
                if ser.trim().starts_with('b') || ser.trim() == "sb" {
                    let fk = self.apply_font_style_transform(FontStyle::Bold);
                    self.eqtb.set_font(fk, false);
                } else if ser.trim() == "m" {
                    let cur = self.eqtb.font();
                    let next = if cur.style == FontStyle::BoldItalic {
                        FontStyle::Italic
                    } else if cur.style == FontStyle::Bold {
                        FontStyle::Roman
                    } else {
                        cur.style
                    };
                    self.eqtb.set_font(FontKey::styled(next, cur.size_sp), false);
                }
            }
            "fontshape" => {
                let shp = self.read_braced_or_word_text();
                let st = shp.trim();
                if st == "it" || st == "sl" {
                    let fk = self.apply_font_style_transform(FontStyle::Italic);
                    self.eqtb.set_font(fk, false);
                } else if st == "n" || st == "up" {
                    let cur = self.eqtb.font();
                    let next = if cur.style == FontStyle::BoldItalic {
                        FontStyle::Bold
                    } else if cur.style == FontStyle::Italic {
                        FontStyle::Roman
                    } else {
                        cur.style
                    };
                    self.eqtb.set_font(FontKey::styled(next, cur.size_sp), false);
                }
            }
            "@setfontsize" => {
                let _cmd = self.read_macro_arg();
                let sz_s = self.read_braced_or_word_text();
                let bls_s = self.read_braced_or_word_text();
                let sz = self.parse_nfss_size(&sz_s);
                let bls = self.parse_nfss_size(&bls_s);
                if sz.sp() > 0 {
                    let mut fk = self.eqtb.font();
                    fk.size_sp = sz;
                    self.eqtb.set_font(fk, false);
                }
                if bls.sp() > 0 {
                    self.eqtb
                        .set_skip(SkipReg::BASELINESKIP, GlueSpec::fixed(bls), false);
                }
            }
            "DeclareSymbolFontAlphabet" => {
                let cmd_opt = self.read_definable_cs_arg();
                let _fam = self.read_macro_arg();
                if let Some(cid) = cmd_opt {
                    if matches!(self.eqtb.cs(cid), CsBinding::Undefined) {
                        let cname = self.interner.resolve(cid).to_string();
                        self.define_simple_macro(&cname, 1, "\\mathcal{#1}", span);
                    }
                }
            }
            "DeclareFontSubstitution" => {
                for _ in 0..4 {
                    let _ = self.read_macro_arg();
                }
            }
            "DeclareTextSymbol" => {
                let cmd_opt = self.read_definable_cs_arg();
                let _enc = self.read_macro_arg();
                let _slot = self.read_macro_arg();
                if let Some(cid) = cmd_opt {
                    if matches!(self.eqtb.cs(cid), CsBinding::Undefined) {
                        self.eqtb.set_cs(
                            cid,
                            CsBinding::Primitive(PrimId::LatexNoopZero as u16),
                            false,
                        );
                    }
                }
            }
            "DeclareTextCommand" => {
                let cmd_opt = self.read_definable_cs_arg();
                let _enc = self.read_macro_arg();
                let pcnt = self
                    .try_read_bracket_tokens()
                    .and_then(|t| self.tokens_to_plain_text(&t).trim().parse::<u8>().ok())
                    .unwrap_or(0);
                let opt_def = self.try_read_bracket_tokens();
                let raw_body = self.read_macro_arg();
                if let Some(cid) = cmd_opt {
                    if matches!(self.eqtb.cs(cid), CsBinding::Undefined) {
                        let mid = self.macros.alloc(MacroDef {
                            name: cid,
                            param_count: pcnt,
                            prefix_tokens: Vec::new(),
                            param_delimiters: vec![Vec::new(); pcnt as usize],
                            optional_default: opt_def,
                            long: true,
                            outer: false,
                            protected: false,
                            body: Self::compile_param_slots(&raw_body),
                        });
                        self.eqtb.set_cs(cid, CsBinding::Macro(mid), false);
                    }
                }
            }
            "textcircled" => {
                let arg = self.read_braced_or_word_text();
                let t = arg.trim();
                self.in_hmode_hint = true;
                if let Ok(n) = t.parse::<u32>() {
                    if (1..=20).contains(&n) {
                        if let Some(ch) = char::from_u32(0x2460 + (n - 1)) {
                            return Some(StomachCommand::Char {
                                ch,
                                font: self.eqtb.font(),
                                color_rgba: self.eqtb.color_rgba(),
                                span,
                            });
                        }
                    }
                }
                self.push_tokens(Self::str_to_other_tokens(&format!("({t})"), span));
            }
            "textquotedbl"
            | "textquotesingle"
            | "texttildelow"
            | "texttimes"
            | "textpm"
            | "textdiv"
            | "texteuro"
            | "euro"
            | "textcent"
            | "textyen"
            | "textbrokenbar"
            | "textnumero"
            | "textordfeminine"
            | "textordmasculine" => {
                let ch = match name.as_str() {
                    "textquotedbl" => '"',
                    "textquotesingle" => '\'',
                    "texttildelow" => '~',
                    "texttimes" => '\u{00d7}',
                    "textpm" => '\u{00b1}',
                    "textdiv" => '\u{00f7}',
                    "texteuro" | "euro" => '\u{20ac}',
                    "textcent" => '\u{00a2}',
                    "textyen" => '\u{00a5}',
                    "textbrokenbar" => '\u{00a6}',
                    "textnumero" => '\u{2116}',
                    "textordfeminine" => '\u{00aa}',
                    _ => '\u{00ba}',
                };
                self.in_hmode_hint = true;
                return Some(StomachCommand::Char {
                    ch,
                    font: self.eqtb.font(),
                    color_rgba: self.eqtb.color_rgba(),
                    span,
                });
            }
            "nth" => {
                let _ = self.consume_optional_star();
                let s = self.read_braced_or_word_text();
                let n = s.trim().parse::<i64>().unwrap_or(0);
                let rem100 = n.abs() % 100;
                let suf = if (11..=13).contains(&rem100) {
                    "th"
                } else {
                    match n.abs() % 10 {
                        1 => "st",
                        2 => "nd",
                        3 => "rd",
                        _ => "th",
                    }
                };
                self.in_hmode_hint = true;
                self.push_scantokens_str(
                    &format!("{}$^{{\\mathrm{{{suf}}}}}$", s.trim()),
                    span,
                );
            }
            "faGithub" => self.push_tokens(Self::str_to_other_tokens("[GitHub]", span)),
            "faGlobe" => self.push_tokens(Self::str_to_other_tokens("[Web]", span)),
            "faEnvelope" => self.push_tokens(Self::str_to_other_tokens("[Email]", span)),
            "setul" | "soulregister" | "setkeys" => {
                let _ = self.read_macro_arg();
                let _ = self.read_macro_arg();
            }
            "useunder" => {
                let _ = self.read_macro_arg();
                let _ = self.read_macro_arg();
                let _ = self.read_macro_arg();
            }
            "psfrag" => {
                let _ = self.consume_optional_star();
                let _tag = self.read_macro_arg();
                for _ in 0..4 {
                    if self.try_read_bracket_tokens().is_none() {
                        break;
                    }
                }
                let _repl = self.read_macro_arg();
            }
            "lstinputlisting" => {
                let opt_s = self.try_read_raw_lstlisting_brackets().unwrap_or_default();
                let fname = self.read_braced_or_word_text();
                let (caption, _, line_numbers) = self.parse_lstlisting_options(&opt_s);
                let lines = self
                    .lookup_virtual_or_vfs_bytes(fname.trim())
                    .map(|b| {
                        String::from_utf8_lossy(&b)
                            .lines()
                            .map(|l| l.to_string())
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default();
                self.in_hmode_hint = false;
                let (safe_offset, line) = self.current_safe_main_cursor();
                return Some(StomachCommand::CodeBlock {
                    lines,
                    caption,
                    line_numbers,
                    span,
                    safe_offset,
                    line,
                });
            }
            "subfile" => {
                let fname = self.read_braced_or_word_text();
                let clean = fname.trim();
                let cand_tex = if clean.ends_with(".tex") {
                    clean.to_string()
                } else {
                    format!("{clean}.tex")
                };
                if let Some((shown, bytes)) = self
                    .lookup_virtual_or_vfs_bytes(clean)
                    .map(|b| (clean.to_string(), b))
                    .or_else(|| {
                        self.lookup_virtual_or_vfs_bytes(&cand_tex)
                            .map(|b| (cand_tex, b))
                    })
                {
                    let fid = self.register_input_file(&shown);
                    self.push_frame(InputFrame::from_source(fid, bytes, 0, 1));
                }
            }
            "part" | "chapter" | "subparagraph" => {
                self.in_hmode_hint = false;
                let star = self.consume_optional_star();
                let _ = self.try_read_bracket_tokens();
                let title = self.read_braced_or_word_text();
                let (level, number) = if name == "subparagraph" {
                    (3, None)
                } else if star {
                    (1, None)
                } else {
                    let n = self.eqtb.count(CountReg::SECTION_NO) + 1;
                    self.eqtb.set_count(CountReg::SECTION_NO, n, true);
                    self.eqtb.set_count(CountReg::SUBSECTION_NO, 0, true);
                    self.eqtb.set_count(CountReg::SUBSUBSECTION_NO, 0, true);
                    let s = n.to_string();
                    self.last_ref_value = s.clone();
                    self.last_ref_kind = if name == "chapter" {
                        String::from("Chapter")
                    } else {
                        String::from("Part")
                    };
                    (1, Some(s))
                };
                let (safe_offset, line) = self.current_safe_main_cursor();
                return Some(StomachCommand::SectionHeading {
                    level,
                    number,
                    title,
                    span,
                    safe_offset,
                    line,
                });
            }
            "phantomsection" => {}
            _ => {
                let _ = self.try_read_bracket_tokens();
                let _ = self.read_macro_arg();
            }
        }
        None
    }

    fn handle_wave3_list_cmd(&mut self, cs_id: CsId, span: SourceSpan) -> Option<StomachCommand> {
        let name = self.bound_prim_name(cs_id).to_string();
        match name.as_str() {
            "setitemize" | "setenumerate" | "setdescription" => {
                let _ = self.try_read_bracket_tokens();
                let _ = self.read_macro_arg();
            }
            "SetEnumitemKey" | "SetLabelAlign" => {
                let _ = self.read_macro_arg();
                let _ = self.read_macro_arg();
            }
            "AddEnumerateCounter" | "renewlist" => {
                let _ = self.read_macro_arg();
                let _ = self.read_macro_arg();
                let _ = self.read_macro_arg();
            }
            "newlist" => {
                let lname = self.read_braced_or_word_text();
                let btype = self.read_braced_or_word_text();
                let _depth = self.read_macro_arg();
                let clean = lname.trim();
                if !clean.is_empty() {
                    let target = if btype.contains("enum") {
                        "enumerate"
                    } else if btype.contains("desc") {
                        "description"
                    } else {
                        "itemize"
                    };
                    self.define_simple_macro(clean, 0, &format!("\\begin{{{target}}}"), span);
                    self.define_simple_macro(
                        &format!("end{clean}"),
                        0,
                        &format!("\\end{{{target}}}"),
                        span,
                    );
                }
            }
            "setdefaultleftmargin" => {
                for _ in 0..6 {
                    let _ = self.read_macro_arg();
                }
            }
            "setdefaultitem" | "setdefaultenum" => {
                for _ in 0..4 {
                    let _ = self.read_macro_arg();
                }
            }
            "list" => {
                let _lbl = self.read_macro_arg();
                let decls = self.read_macro_arg();
                let depth = self.eqtb.count(CountReg::ITEM_DEPTH) + 1;
                self.eqtb.set_count(CountReg::ITEM_DEPTH, depth, false);
                self.push_tokens(decls);
            }
            "endlist" => {
                let depth = (self.eqtb.count(CountReg::ITEM_DEPTH) - 1).max(0);
                self.eqtb.set_count(CountReg::ITEM_DEPTH, depth, false);
                self.in_hmode_hint = false;
                let (safe_offset, line) = self.current_safe_main_cursor();
                return Some(StomachCommand::EndParagraph {
                    span,
                    safe_offset,
                    line,
                });
            }
            "justify" => {
                self.eqtb.set_skip(SkipReg::LEFT_SKIP, GlueSpec::ZERO, false);
                self.eqtb.set_skip(SkipReg::RIGHT_SKIP, GlueSpec::ZERO, false);
            }
            "reversemarginpar" | "normalmarginpar" => {}
            "marginnote" => {
                let _ = self.try_read_bracket_tokens();
                let _ = self.read_macro_arg();
                let _ = self.try_read_bracket_tokens();
            }
            _ => {}
        }
        None
    }

    fn handle_wave3_algo_cmd(&mut self, cs_id: CsId, span: SourceSpan) -> Option<StomachCommand> {
        let name = self.bound_prim_name(cs_id).to_string();
        match name.as_str() {
            "NoCaptionOfAlgo"
            | "RestoreCaptionOfAlgo"
            | "nl"
            | "abovespace"
            | "belowspace"
            | "makeglossaries"
            | "printglossaries" => {}
            "printglossary" => {
                let _ = self.try_read_bracket_tokens();
            }
            "newglossaryentry" => {
                let key = self.read_braced_or_word_text();
                let kv_toks = self.read_macro_arg();
                let kv_s = self.tokens_to_plain_text(&kv_toks);
                let mut disp = key.trim().to_string();
                for part in kv_s.split(',') {
                    if let Some((k, v)) = part.split_once('=') {
                        if k.trim() == "name" {
                            let vt = v.trim().trim_matches(|c| c == '{' || c == '}').trim();
                            if !vt.is_empty() {
                                disp = vt.to_string();
                            }
                            break;
                        }
                    }
                }
                let k = key.trim();
                if !k.is_empty() {
                    self.define_simple_macro(&format!("__ftx_acr_s_{k}"), 0, &disp, span);
                    self.define_simple_macro(&format!("__ftx_acr_l_{k}"), 0, &disp, span);
                }
            }
            "SetInd" => {
                let _ = self.read_macro_arg();
                let _ = self.read_macro_arg();
            }
            "Fn" => {
                let _ = self.try_read_paren_text();
                let hdr = self.read_macro_arg();
                let body = self.read_macro_arg();
                let mut out = self.tokenize_tex_snippet("\\par\\noindent\\textbf{Function} ", span);
                out.extend(hdr);
                out.extend(self.tokenize_tex_snippet("\\par ", span));
                out.extend(body);
                out.extend(self.tokenize_tex_snippet("\\par", span));
                self.push_tokens(out);
            }
            "algblock" => {
                let _ = self.try_read_bracket_tokens();
                let s_kw = self.read_braced_or_word_text();
                let e_kw = self.read_braced_or_word_text();
                let s_c = s_kw.trim().trim_start_matches('\\');
                let e_c = e_kw.trim().trim_start_matches('\\');
                if !s_c.is_empty() {
                    self.define_simple_macro(s_c, 0, &format!("\\par\\noindent\\textbf{{{s_c}}} "), span);
                }
                if !e_c.is_empty() {
                    self.define_simple_macro(e_c, 0, "\\par", span);
                }
            }
            "algblockdefx" => {
                let _ = self.try_read_bracket_tokens();
                let s_kw = self.read_braced_or_word_text();
                let e_kw = self.read_braced_or_word_text();
                let n1 = self
                    .try_read_bracket_tokens()
                    .and_then(|t| self.tokens_to_plain_text(&t).trim().parse::<u8>().ok())
                    .unwrap_or(0);
                let _ = self.try_read_bracket_tokens();
                let _s_txt = self.read_macro_arg();
                if self.try_read_bracket_tokens().is_some() {
                    let _ = self.try_read_bracket_tokens();
                }
                if self.peek_is_begin_group() {
                    let _e_txt = self.read_macro_arg();
                }
                let s_c = s_kw.trim().trim_start_matches('\\');
                let e_c = e_kw.trim().trim_start_matches('\\');
                if !s_c.is_empty() {
                    self.define_simple_macro(
                        s_c,
                        n1,
                        &format!("\\par\\noindent\\textbf{{{s_c}}} "),
                        span,
                    );
                }
                if !e_c.is_empty() {
                    self.define_simple_macro(e_c, 0, "\\par", span);
                }
            }
            "algcblock" => {
                let _ = self.try_read_bracket_tokens();
                let _prev = self.read_macro_arg();
                let s_kw = self.read_braced_or_word_text();
                let e_kw = self.read_braced_or_word_text();
                let s_c = s_kw.trim().trim_start_matches('\\');
                let e_c = e_kw.trim().trim_start_matches('\\');
                if !s_c.is_empty() {
                    self.define_simple_macro(s_c, 0, &format!("\\par\\noindent\\textbf{{{s_c}}} "), span);
                }
                if !e_c.is_empty() {
                    self.define_simple_macro(e_c, 0, "\\par", span);
                }
            }
            "algloop" => {
                let kw = self.read_braced_or_word_text();
                let c = kw.trim().trim_start_matches('\\');
                if !c.is_empty() {
                    self.define_simple_macro(c, 0, &format!("\\par\\noindent\\textbf{{{c}}} "), span);
                }
            }
            "algdef" => {
                let _ = self.try_read_bracket_tokens();
                let _ = self.read_macro_arg();
                for _ in 0..8 {
                    if self.try_read_bracket_tokens().is_some() {
                        continue;
                    }
                    if self.peek_is_begin_group() {
                        let _ = self.read_macro_arg();
                        continue;
                    }
                    break;
                }
            }
            "State" | "STATE" => {
                self.push_tex_snippet("\\par\\noindent ", span);
            }
            "Require" => {
                self.push_tex_snippet("\\par\\noindent\\textbf{Require:} ", span);
            }
            "Ensure" => {
                self.push_tex_snippet("\\par\\noindent\\textbf{Ensure:} ", span);
            }
            "Comment" | "COMMENT" => {
                let _ = self.try_read_bracket_tokens();
                let cmt = self.read_macro_arg();
                let mut out = self.tokenize_tex_snippet(" \\hfill // ", span);
                out.extend(cmt);
                self.push_tokens(out);
            }
            "FOR" | "IF" | "ELSIF" | "WHILE" | "UNTIL" => {
                let _ = self.try_read_bracket_tokens();
                let cond = self.read_macro_arg();
                let (kw1, kw2) = match name.as_str() {
                    "FOR" => ("for", " do"),
                    "IF" => ("if", " then"),
                    "ELSIF" => ("else if", " then"),
                    "WHILE" => ("while", " do"),
                    _ => ("until", ""),
                };
                let mut out =
                    self.tokenize_tex_snippet(&format!("\\par\\noindent\\textbf{{{kw1}}} "), span);
                out.extend(cond);
                if !kw2.is_empty() {
                    out.extend(self.tokenize_tex_snippet(&format!("\\textbf{{{kw2}}}"), span));
                }
                self.push_tokens(out);
            }
            "ELSE" => self.push_tex_snippet("\\par\\noindent\\textbf{else}", span),
            "REPEAT" => self.push_tex_snippet("\\par\\noindent\\textbf{repeat}", span),
            "ENDFOR" | "ENDIF" | "ENDWHILE" => self.push_tex_snippet("\\par", span),
            "RETURN" => self.push_tex_snippet("\\textbf{return} ", span),
            _ => {
                let _ = self.read_macro_arg();
            }
        }
        None
    }

    fn handle_wave3_pkg_macro_cmd(
        &mut self,
        cs_id: CsId,
        span: SourceSpan,
    ) -> Option<StomachCommand> {
        let name = self.bound_prim_name(cs_id).to_string();
        match name.as_str() {
            "NeedsTeXFormat" | "ProvidesPackage" | "ProvidesClass" | "ProvidesFile" => {
                let _ = self.read_macro_arg();
                let _ = self.try_read_bracket_tokens();
            }
            "DeclareOption" => {
                if self.consume_optional_star() {
                    let _ = self.read_macro_arg();
                } else {
                    let _ = self.read_macro_arg();
                    let _ = self.read_macro_arg();
                }
            }
            "ExecuteOptions" | "fxsetup" => {
                let _ = self.read_macro_arg();
            }
            "ProcessOptions" => {
                let _ = self.consume_optional_star();
            }
            "includepdfset" => {
                let opts = self.read_macro_arg();
                let opt_s = self.tokens_to_serialized_tex(&opts);
                self.define_simple_macro("__ftx_incpdf_opts", 0, &opt_s, span);
            }
            "@latex@error" => {
                let msg = self.read_braced_or_word_text();
                let _help = self.read_macro_arg();
                self.report(Severity::Warning, span, msg);
            }
            "PackageError" | "ClassError" => {
                let pkg = self.read_braced_or_word_text();
                let msg = self.read_braced_or_word_text();
                let _help = self.read_macro_arg();
                self.report(Severity::Warning, span, format!("{}: {}", pkg.trim(), msg.trim()));
            }
            "@latex@warning" => {
                let _ = self.read_macro_arg();
            }
            "PackageWarning" | "ClassWarning" => {
                let _ = self.read_macro_arg();
                let _ = self.read_macro_arg();
            }
            "startlocaldefs" | "endlocaldefs" | "draft" => {}
            "FXRegisterAuthor" => {
                let pfx = self.read_braced_or_word_text();
                let _env = self.read_macro_arg();
                let _author = self.read_macro_arg();
                let p = pfx.trim();
                if !p.is_empty() {
                    for suf in ["note", "warning", "error", "fatal"] {
                        let id = self.interner.intern(&format!("{p}{suf}"));
                        self.eqtb.set_cs(
                            id,
                            CsBinding::Primitive(PrimId::LatexNoopOptOneArg as u16),
                            false,
                        );
                    }
                }
            }
            "acrodefplural" => {
                let _ = self.read_macro_arg();
                let _ = self.try_read_bracket_tokens();
                let _ = self.read_macro_arg();
            }
            "newcites" => {
                let sufs = self.read_braced_or_word_text();
                let _hdr = self.read_macro_arg();
                for s in sufs.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                    for (stem, prim) in [
                        ("cite", PrimId::Cite),
                        ("citep", PrimId::Cite),
                        ("citet", PrimId::CiteT),
                        ("nocite", PrimId::LatexNoopOptOneArg),
                        ("bibliographystyle", PrimId::BibStyle),
                        ("bibliography", PrimId::Bibliography),
                    ] {
                        let id = self.interner.intern(&format!("{stem}{s}"));
                        self.eqtb
                            .set_cs(id, CsBinding::Primitive(prim as u16), true);
                    }
                }
            }
            _ => {}
        }
        None
    }

    fn handle_wave3_bib_astro_cmd(
        &mut self,
        cs_id: CsId,
        span: SourceSpan,
    ) -> Option<StomachCommand> {
        let name = self.bound_prim_name(cs_id).to_string();
        match name.as_str() {
            "biboptions"
            | "citestyle"
            | "shortcites"
            | "mciteSetBstSublistMode"
            | "mciteSetBstMaxWidthForm"
            | "mcitedefaultmidpunct"
            | "mcitedefaultseppunct"
            | "mcitedefaultendpunct" => {
                let _ = self.read_macro_arg();
            }
            "mciteSetBstMidEndSepPunct" => {
                let _ = self.read_macro_arg();
                let _ = self.read_macro_arg();
                let _ = self.read_macro_arg();
            }
            "defcitealias" => {
                let key = self.read_braced_or_word_text();
                let alias = self.read_braced_or_word_text();
                let kt = key.trim().to_string();
                if !kt.is_empty() {
                    self.citation_labels.insert(kt, alias.trim().to_string());
                }
            }
            "citetalias" | "citeA" | "citetads" => {
                let ct_id = self.interner.intern("citet");
                return self.dispatch_primitive(PrimId::CiteT, ct_id, span);
            }
            "citepalias" | "yrcite" | "citeyearNP" | "citeNP" | "citepads" | "citeads" => {
                let c_id = self.interner.intern("cite");
                return self.dispatch_primitive(PrimId::Cite, c_id, span);
            }
            "harvarditem" => {
                let _abbr = self.try_read_bracket_tokens();
                let full = self.read_braced_or_word_text();
                let year = self.read_braced_or_word_text();
                let key = self.read_braced_or_word_text();
                let kt = key.trim().to_string();
                let next_id = self.citations.len() + 1;
                let id = *self.citations.entry(kt.clone()).or_insert(next_id);
                let clean_lbl = format!("{} ({})", full.trim(), year.trim());
                self.citation_labels.insert(kt.clone(), clean_lbl);
                let marker = format!("[{id}]");
                return Some(StomachCommand::ListItem {
                    marker,
                    indent: Scaled::from_pt_f64(24.0),
                    dest: Some(format!("cite:{kt}")),
                    span,
                });
            }
            "harvardand" => self.push_tokens(Self::str_to_other_tokens("and", span)),
            "harvardyearleft" => self.push_tokens(Self::str_to_other_tokens("(", span)),
            "harvardyearright" => self.push_tokens(Self::str_to_other_tokens(")", span)),
            "bysame" => self.push_tex_snippet("---", span),
            "bibinfo" | "bibfield" => {
                let _field = self.read_macro_arg();
                let content = self.read_macro_arg();
                self.push_tokens(content);
            }
            "EndOfBibitem" | "bsp" => {}
            "newauthor" => self.push_tex_snippet("\\par\\noindent ", span),
            "bib" => {
                let _ = self.consume_optional_star();
                let key = self.read_braced_or_word_text();
                let _btype = self.read_braced_or_word_text();
                let kv_toks = self.read_macro_arg();
                let kt = key.trim().to_string();
                let next_id = self.citations.len() + 1;
                let id = *self.citations.entry(kt.clone()).or_insert(next_id);
                let mut parts: Vec<Vec<Token>> = Vec::new();
                let mut i = 0usize;
                while i < kv_toks.len() {
                    if self.is_begin_group_token(&kv_toks[i]) {
                        i += 1;
                        let start = i;
                        let mut d = 1i32;
                        while i < kv_toks.len() && d > 0 {
                            if self.is_begin_group_token(&kv_toks[i]) {
                                d += 1;
                            } else if self.is_end_group_token(&kv_toks[i]) {
                                d -= 1;
                            }
                            i += 1;
                        }
                        let inner = &kv_toks[start..i.saturating_sub(1)];
                        if !inner.is_empty()
                            && !inner
                                .iter()
                                .any(|t| matches!(t.kind, TokenKind::Char { ch: '=', .. }))
                        {
                            parts.push(inner.to_vec());
                        }
                    } else {
                        i += 1;
                    }
                }
                let mut formatted = Vec::new();
                for (idx, p) in parts.into_iter().enumerate() {
                    if idx > 0 {
                        formatted.extend(Self::str_to_other_tokens(", ", span));
                    }
                    formatted.extend(p);
                }
                formatted.extend(self.tokenize_tex_snippet(".\\par", span));
                self.push_tokens(formatted);
                return Some(StomachCommand::ListItem {
                    marker: format!("[{id}]"),
                    indent: Scaled::from_pt_f64(24.0),
                    dest: Some(format!("cite:{kt}")),
                    span,
                });
            }
            "ion" => {
                let elem = self.read_braced_or_word_text();
                let stage = self.read_braced_or_word_text();
                let st_s = if let Ok(n) = stage.trim().parse::<i32>() {
                    Self::to_roman_lower(n).to_ascii_uppercase()
                } else {
                    stage.trim().to_ascii_uppercase()
                };
                self.in_hmode_hint = true;
                self.push_tex_snippet(&format!("{}\\,{{\\small {st_s}}}", elem.trim()), span);
            }
            "fdg" => {
                self.in_hmode_hint = true;
                self.push_scantokens_str(".$^\\circ$", span);
            }
            "farcm" => {
                self.in_hmode_hint = true;
                self.push_scantokens_str(".$'$", span);
            }
            "farcs" => {
                self.in_hmode_hint = true;
                self.push_scantokens_str(".$''$", span);
            }
            "fs" | "fd" | "fh" | "fm" => {
                let ch = &name[1..];
                self.in_hmode_hint = true;
                self.push_scantokens_str(&format!(".$^{{\\mathrm{{{ch}}}}}$"), span);
            }
            "micron" => {
                self.in_hmode_hint = true;
                self.push_scantokens_str("$\\mu$m", span);
            }
            _ => {}
        }
        None
    }

    fn estimate_pdf_total_pages(&self, resolved_path: &str, initial: u32) -> u32 {
        let Some(bytes) = self.vfs.read_file(resolved_path) else {
            return initial;
        };
        fn scan_text_for_pages(text: &str) -> (u32, u32) {
            let mut page_objs = 0u32;
            let mut max_count = 0u32;
            let mut pos = 0usize;
            while let Some(rel) = text[pos..].find("/Type") {
                let type_pos = pos + rel;
                let after = type_pos + 5;
                let rest = text[after..].trim_start();
                if rest.starts_with("/Pages") {
                    let d_start = text[..type_pos].rfind("<<").unwrap_or(type_pos.saturating_sub(256));
                    let d_end = text[after..]
                        .find(">>")
                        .map_or((after + 256).min(text.len()), |i| after + i);
                    let dict = &text[d_start..d_end];
                    if let Some(c_idx) = dict.find("/Count") {
                        let num_s = dict[c_idx + 6..].trim_start();
                        let digits: String =
                            num_s.chars().take_while(|c| c.is_ascii_digit()).collect();
                        if let Ok(n) = digits.parse::<u32>() {
                            max_count = max_count.max(n);
                        }
                    }
                } else if rest.starts_with("/Page") {
                    let next_ch = rest.as_bytes().get(5).copied().unwrap_or(b' ');
                    if !next_ch.is_ascii_alphabetic() {
                        page_objs += 1;
                    }
                }
                pos = after;
            }
            (page_objs, max_count)
        }

        let raw_text = String::from_utf8_lossy(&bytes);
        let (mut total_page_objs, mut max_pages_count) = scan_text_for_pages(&raw_text);
        // Check PDF `/Linearized` header `/N <pages>` if present in the first 1 KiB
        let head = String::from_utf8_lossy(&bytes[..bytes.len().min(1024)]);
        if head.contains("/Linearized") {
            if let Some(n_idx) = head.find("/N") {
                let after_n = &head[n_idx + 2..];
                if after_n.starts_with(|c: char| c.is_ascii_whitespace()) {
                    let digits: String = after_n
                        .trim_start()
                        .chars()
                        .take_while(|c| c.is_ascii_digit())
                        .collect();
                    if let Ok(n) = digits.parse::<u32>() {
                        max_pages_count = max_pages_count.max(n);
                    }
                }
            }
        }
        if max_pages_count > 1 {
            return max_pages_count;
        }
        if total_page_objs > 1 {
            return total_page_objs;
        }

        // PDF 1.5+ compressed `/ObjStm` streams: inflate small streams via `zlib_decompress_limited`
        let mut cursor = 0usize;
        while cursor + 16 < bytes.len() {
            let Some(s_rel) = bytes[cursor..]
                .windows(6)
                .position(|w| w == b"stream")
            else {
                break;
            };
            let s_pos = cursor + s_rel;
            // Ensure `stream` is not the tail of `endstream`
            if s_pos >= 3 && &bytes[s_pos - 3..s_pos] == b"end" {
                cursor = s_pos + 6;
                continue;
            }
            let hdr_start = s_pos.saturating_sub(256);
            let hdr = String::from_utf8_lossy(&bytes[hdr_start..s_pos]);
            let mut data_start = s_pos + 6;
            if bytes.get(data_start) == Some(&b'\r') {
                data_start += 1;
            }
            if bytes.get(data_start) == Some(&b'\n') {
                data_start += 1;
            }
            let Some(e_rel) = bytes[data_start..]
                .windows(9)
                .position(|w| w == b"endstream")
            else {
                break;
            };
            let data_end = data_start + e_rel;
            cursor = data_end + 9;
            if hdr.contains("/ObjStm") && (data_end - data_start) <= (512 << 10) {
                let mut slice = &bytes[data_start..data_end];
                while slice.last().is_some_and(|&b| b == b'\n' || b == b'\r' || b == b' ') {
                    slice = &slice[..slice.len() - 1];
                }
                if let Ok(inflated) =
                    ferritex_core::zlib::zlib_decompress_limited(slice, 4 << 20)
                {
                    let inf_txt = String::from_utf8_lossy(&inflated);
                    let (po, mc) = scan_text_for_pages(&inf_txt);
                    total_page_objs += po;
                    max_pages_count = max_pages_count.max(mc);
                }
            }
        }
        if max_pages_count > 0 {
            max_pages_count
        } else {
            total_page_objs.max(initial)
        }
    }

    fn handle_wave3_polish_cmd(
        &mut self,
        cs_id: CsId,
        span: SourceSpan,
    ) -> Option<StomachCommand> {
        let name = self.bound_prim_name(cs_id).to_string();
        match name.as_str() {
            "hyper@linkend" | "hyper@anchorend" | "acresetall" | "bodymatter"
            | "btasfinalcopy" | "twosides" | "twosidesedge" | "endfirsthead" | "endhead"
            | "endfoot" | "endlastfoot" | "sansmath" | "helveticabold" | "stackMath"
            | "stackText" | "endequation" => {}
            "makezeustitle" => {
                return Some(StomachCommand::MakeTitle {
                    title: self.title_text.clone(),
                    author: self.author_text.clone(),
                    date: self.date_text.clone(),
                    span,
                });
            }
            "mdfdefinestyle" | "DeclareCaptionFont" | "defstackgap" | "setstackgap"
            | "hyper@linkstart" | "altaffiltext" => {
                let _ = self.read_macro_arg();
                let _ = self.read_macro_arg();
            }
            "Xcline" => {
                let _ = self.read_macro_arg();
                let _ = self.read_macro_arg();
                self.in_hmode_hint = false;
                return Some(StomachCommand::HRule {
                    height: Scaled::from_pt_f64(0.5),
                    width_opt: None,
                    vspace_before: Scaled::from_pt_f64(1.5),
                    vspace_after: Scaled::from_pt_f64(1.5),
                    span,
                });
            }
            "DefineVerbatimEnvironment" => {
                let env_name = self.read_braced_or_word_text();
                let _base = self.read_macro_arg();
                let _opts = self.read_macro_arg();
                let clean = env_name.trim();
                if !clean.is_empty() {
                    self.define_simple_macro(clean, 0, "\\ttfamily", span);
                    self.define_simple_macro(&format!("end{clean}"), 0, "\\par", span);
                }
            }
            "citeN" | "shortciteN" => {
                let ct_id = self.interner.intern("citet");
                return self.dispatch_primitive(PrimId::CiteT, ct_id, span);
            }
            "citeANP" => {
                let ca_id = self.interner.intern("citeauthor");
                return self.dispatch_primitive(PrimId::CiteAuthor, ca_id, span);
            }
            "nameref" | "Nameref" => {
                let ar_id = self.interner.intern("autoref");
                return self.dispatch_primitive(PrimId::AutoRef, ar_id, span);
            }
            "harvardurl" => {
                let url_id = self.interner.intern("url");
                return self.dispatch_primitive(PrimId::Url, url_id, span);
            }
            "Hy@raisedlink" | "reflectbox" | "object" | "ensurestackMath" => {
                let _ = self.try_read_bracket_tokens();
                let body = self.read_macro_arg();
                self.push_tokens(body);
            }
            "Centerstack" | "Vectorstack" | "Shortstack" => {
                let _ = self.try_read_bracket_tokens();
                let body = self.read_macro_arg();
                let mut filtered = Vec::with_capacity(body.len());
                for t in body {
                    if let TokenKind::ControlSeq(cid) = t.kind {
                        if matches!(self.interner.resolve(cid), "\\" | "newline" | "cr") {
                            filtered.push(Token::new(
                                TokenKind::Char {
                                    ch: ' ',
                                    cat: CatCode::Space,
                                },
                                span,
                            ));
                            continue;
                        }
                    }
                    filtered.push(t);
                }
                self.push_tokens(filtered);
            }
            "stackon" | "stackunder" | "stackanchor" => {
                let _ = self.try_read_bracket_tokens();
                let base = self.read_macro_arg();
                let _other = self.read_macro_arg();
                self.push_tokens(base);
            }
            "authorblockN" | "authorblockA" | "authorrefmark" => {
                return self.handle_author_meta_cmd(cs_id, span);
            }
            "tablefootmark" => {
                let mk = self.read_braced_or_word_text();
                self.in_hmode_hint = true;
                self.push_scantokens_str(&format!("$^{{\\mathrm{{{}}}}}$", mk.trim()), span);
            }
            "tablefoottext" => {
                let mk = self.read_braced_or_word_text();
                let txt = self.read_macro_arg();
                let mut out = self.tokenize_tex_snippet(
                    &format!("\\par\\noindent\\footnotesize $^{{\\mathrm{{{}}}}}$ ", mk.trim()),
                    span,
                );
                out.extend(txt);
                out.extend(self.tokenize_tex_snippet("\\par", span));
                self.push_tokens(out);
            }
            "tmark" | "sidecaption" => {
                let _ = self.try_read_bracket_tokens();
            }
            "article" => {
                let _ = self.try_read_bracket_tokens();
                let _atype = self.read_macro_arg();
                self.title_text = self.read_braced_or_word_text();
            }
            "algrenewtext" => {
                let _kw = self.read_macro_arg();
                let _ = self.try_read_bracket_tokens();
                let _txt = self.read_macro_arg();
            }
            "algnotext" => {
                let _ = self.try_read_bracket_tokens();
                let _kw = self.read_macro_arg();
            }
            "savesymbol" => {
                let sname = self.read_braced_or_word_text();
                let clean = sname.trim();
                if let Some(sid) = self.interner.lookup(clean) {
                    let b = self.eqtb.cs(sid);
                    let orig_id = self.interner.intern(&format!("orig{clean}"));
                    self.eqtb.set_cs(orig_id, b, false);
                }
            }
            "restoresymbol" => {
                let pfx = self.read_braced_or_word_text();
                let sname = self.read_braced_or_word_text();
                let clean = sname.trim();
                let target_id = self.interner.intern(&format!("{}{clean}", pfx.trim()));
                if let Some(orig_id) = self.interner.lookup(&format!("orig{clean}")) {
                    let b = self.eqtb.cs(orig_id);
                    self.eqtb.set_cs(target_id, b, false);
                }
            }
            "bitbox" | "wordbox" => {
                let _ = self.try_read_bracket_tokens();
                let _sz = self.read_macro_arg();
                let content = self.read_macro_arg();
                let mut out = content;
                out.extend(Self::str_to_other_tokens(" ", span));
                self.push_tokens(out);
            }
            "bitheader" => {
                let _ = self.try_read_bracket_tokens();
                let _ = self.read_macro_arg();
            }
            "textonehalf" | "textonequarter" | "textthreequarters" | "textdegree" | "degree"
            | "textmu" | "textcelsius" => {
                let ch = match name.as_str() {
                    "textonehalf" => '\u{00bd}',
                    "textonequarter" => '\u{00bc}',
                    "textthreequarters" => '\u{00be}',
                    "textmu" => '\u{00b5}',
                    "textcelsius" => '\u{2103}',
                    _ => '\u{00b0}',
                };
                self.in_hmode_hint = true;
                return Some(StomachCommand::Char {
                    ch,
                    font: self.eqtb.font(),
                    color_rgba: self.eqtb.color_rgba(),
                    span,
                });
            }
            "symbol" => {
                let s = self.read_braced_or_word_text();
                let st = s.trim();
                let code = if let Some(hex) = st.strip_prefix('"') {
                    u32::from_str_radix(hex.trim(), 16).unwrap_or(42)
                } else if let Some(oct) = st.strip_prefix('\'') {
                    u32::from_str_radix(oct.trim(), 8).unwrap_or(42)
                } else {
                    st.parse::<u32>().unwrap_or(42)
                };
                let ch = decode_cmr_slot_to_unicode((code & 0xff) as u8);
                self.in_hmode_hint = true;
                return Some(StomachCommand::Char {
                    ch,
                    font: self.eqtb.font(),
                    color_rgba: self.eqtb.color_rgba(),
                    span,
                });
            }
            "equation" => {
                self.in_hmode_hint = false;
                let enclosing = self
                    .env_stack
                    .last()
                    .cloned()
                    .unwrap_or_else(|| String::from("equation"));
                let (rows, menv) = self.scan_display(
                    math::MathEnd {
                        env: Some(enclosing.clone()),
                        ..Default::default()
                    },
                    DisplayKind::Single,
                    true,
                );
                if enclosing != "equation" {
                    if let Some(pos) = self.env_stack.iter().rposition(|e| e == &enclosing) {
                        self.env_stack.remove(pos);
                    }
                    self.close_group();
                }
                let (safe_offset, line) = self.current_safe_main_cursor();
                return Some(StomachCommand::DisplayMath {
                    rows,
                    kind: DisplayKind::Single,
                    from_bracket: false,
                    env: menv,
                    color_rgba: self.eqtb.color_rgba(),
                    span,
                    safe_offset,
                    line,
                });
            }
            _ => {
                let _ = self.consume_optional_star();
                let _ = self.try_read_bracket_tokens();
                let _ = self.read_macro_arg();
            }
        }
        None
    }

    fn define_simple_macro(
        &mut self,
        name: &str,
        param_count: u8,
        body_tex: &str,
        span: SourceSpan,
    ) {
        let id = self.interner.intern(name);
        let body = self.tokenize_tex_snippet(body_tex, span);
        let mid = self.macros.alloc(MacroDef {
            name: id,
            param_count,
            prefix_tokens: Vec::new(),
            param_delimiters: vec![Vec::new(); param_count as usize],
            optional_default: None,
            long: true,
            outer: false,
            protected: false,
            body,
        });
        self.eqtb.set_cs(id, CsBinding::Macro(mid), false);
    }

    fn push_tex_snippet(&mut self, s: &str, span: SourceSpan) {
        let toks = self.tokenize_tex_snippet(s, span);
        self.push_tokens(toks);
    }

    fn tokenize_tex_snippet(&mut self, s: &str, span: SourceSpan) -> Vec<Token> {
        let mut out = Vec::with_capacity(s.len());
        let mut chars = s.chars().peekable();
        while let Some(ch) = chars.next() {
            match ch {
                '\\' => {
                    let Some(&next) = chars.peek() else {
                        break;
                    };
                    if next.is_ascii_alphabetic() || next == '@' {
                        let mut name = String::new();
                        while let Some(&c2) = chars.peek() {
                            if c2.is_ascii_alphabetic() || c2 == '@' {
                                name.push(c2);
                                chars.next();
                            } else {
                                break;
                            }
                        }
                        while matches!(chars.peek(), Some(' ' | '\t')) {
                            chars.next();
                        }
                        let id = self.interner.intern(&name);
                        out.push(Token::new(TokenKind::ControlSeq(id), span));
                    } else {
                        let c2 = chars.next().unwrap();
                        let id = self.interner.intern(&c2.to_string());
                        out.push(Token::new(TokenKind::ControlSeq(id), span));
                    }
                }
                '#' => {
                    if let Some(&d) = chars.peek() {
                        if ('1'..='9').contains(&d) {
                            chars.next();
                            out.push(Token::new(TokenKind::ParamSlot((d as u8) - b'0'), span));
                            continue;
                        }
                    }
                    out.push(Token::new(
                        TokenKind::Char {
                            ch: '#',
                            cat: CatCode::Param,
                        },
                        span,
                    ));
                }
                '{' => out.push(Token::new(
                    TokenKind::Char {
                        ch: '{',
                        cat: CatCode::BeginGroup,
                    },
                    span,
                )),
                '}' => out.push(Token::new(
                    TokenKind::Char {
                        ch: '}',
                        cat: CatCode::EndGroup,
                    },
                    span,
                )),
                '$' => out.push(Token::new(
                    TokenKind::Char {
                        ch: '$',
                        cat: CatCode::MathShift,
                    },
                    span,
                )),
                '&' => out.push(Token::new(
                    TokenKind::Char {
                        ch: '&',
                        cat: CatCode::AlignTab,
                    },
                    span,
                )),
                '^' => out.push(Token::new(
                    TokenKind::Char {
                        ch: '^',
                        cat: CatCode::Superscript,
                    },
                    span,
                )),
                '_' => out.push(Token::new(
                    TokenKind::Char {
                        ch: '_',
                        cat: CatCode::Subscript,
                    },
                    span,
                )),
                '~' => out.push(Token::new(
                    TokenKind::Char {
                        ch: '~',
                        cat: CatCode::Active,
                    },
                    span,
                )),
                ' ' | '\t' | '\n' | '\r' => out.push(Token::new(
                    TokenKind::Char {
                        ch: ' ',
                        cat: CatCode::Space,
                    },
                    span,
                )),
                c if c.is_ascii_alphabetic() => out.push(Token::new(
                    TokenKind::Char {
                        ch: c,
                        cat: CatCode::Letter,
                    },
                    span,
                )),
                c => out.push(Token::new(
                    TokenKind::Char {
                        ch: c,
                        cat: CatCode::Other,
                    },
                    span,
                )),
            }
        }
        out
    }

    fn try_read_paren_text(&mut self) -> Option<String> {
        let mut skipped = Vec::new();
        while let Some(tok) = self.next_raw_token() {
            match tok.kind {
                TokenKind::Char {
                    cat: CatCode::Space,
                    ..
                } => skipped.push(tok),
                TokenKind::Char { ch: '(', .. } => {
                    let mut out = Vec::new();
                    let mut depth = 1i32;
                    while let Some(inner) = self.next_raw_token() {
                        match inner.kind {
                            TokenKind::Char { ch: '(', .. } => {
                                depth += 1;
                                out.push(inner);
                            }
                            TokenKind::Char { ch: ')', .. } => {
                                depth -= 1;
                                if depth == 0 {
                                    break;
                                }
                                out.push(inner);
                            }
                            _ => out.push(inner),
                        }
                    }
                    return Some(self.tokens_to_plain_text(&out));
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

    fn parse_nfss_size(&mut self, raw: &str) -> Scaled {
        let s = raw.trim();
        if s.is_empty() {
            return Scaled::ZERO;
        }
        if let Ok(pt) = s.parse::<f64>() {
            return Scaled::from_pt_f64(pt);
        }
        self.parse_dimen_from_str(s)
    }

    fn eval_ifthenelse_cond(&mut self, cond_toks: &[Token]) -> bool {
        let mut i = 0usize;
        while i < cond_toks.len() {
            if let TokenKind::ControlSeq(cid) = cond_toks[i].kind {
                let cname = self.interner.resolve(cid).to_string();
                match cname.as_str() {
                    "NOT" | "not" => {
                        return !self.eval_ifthenelse_cond(&cond_toks[i + 1..]);
                    }
                    "boolean" => {
                        let rest = &cond_toks[i + 1..];
                        let bname = self
                            .tokens_to_plain_text(rest)
                            .split_whitespace()
                            .next()
                            .unwrap_or("")
                            .to_string();
                        if let Some(if_id) = self.interner.lookup(&format!("if{bname}")) {
                            if let CsBinding::Primitive(p) = self.eqtb.cs(if_id) {
                                return PrimId::from_u16(p) == Some(PrimId::IfTrue);
                            }
                        }
                        return false;
                    }
                    "isundefined" => {
                        for t in &cond_toks[i + 1..] {
                            if let TokenKind::ControlSeq(tid) = t.kind {
                                return matches!(self.eqtb.cs(tid), CsBinding::Undefined);
                            }
                        }
                        return true;
                    }
                    "equal" => {
                        let mut groups: Vec<String> = Vec::new();
                        let mut j = i + 1;
                        while j < cond_toks.len() && groups.len() < 2 {
                            if matches!(
                                cond_toks[j].kind,
                                TokenKind::Char {
                                    cat: CatCode::BeginGroup,
                                    ..
                                }
                            ) {
                                let mut d = 1i32;
                                let start = j + 1;
                                j += 1;
                                while j < cond_toks.len() && d > 0 {
                                    match cond_toks[j].kind {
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
                                    j += 1;
                                }
                                let slice = &cond_toks[start..j.saturating_sub(1)];
                                let exp = self.expand_token_vec(slice.to_vec());
                                groups.push(self.tokens_to_plain_text(&exp));
                            } else {
                                j += 1;
                            }
                        }
                        return groups.len() == 2 && groups[0].trim() == groups[1].trim();
                    }
                    _ => {}
                }
            }
            i += 1;
        }
        let exp = self.expand_token_vec(cond_toks.to_vec());
        let plain = self.tokens_to_plain_text(&exp);
        if let Some((l, r)) = plain.split_once('=') {
            return l.trim() == r.trim();
        }
        false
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
                // An active character is a control sequence: an undefined one makes the
                // target undefined too.
                let aid = self.interner.intern_active(ch);
                let b = self.eqtb.cs(aid);
                self.eqtb.set_cs(target_id, b, global);
            }
            TokenKind::Char { ch, cat } => {
                self.eqtb
                    .set_cs(target_id, CsBinding::LetChar(ch, cat), global);
            }
            _ => {}
        }
    }

    /// `\advance`, `\multiply`, `\divide` (§1236–§1240).
    fn handle_arithmetic_op(&mut self, op: PrimId, global: bool) {
        self.do_register_command(op, global);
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

    fn tokens_to_write_string(&self, tokens: &[Token]) -> String {
        let raw = self.tokens_to_serialized_tex(tokens);
        self.printable_for_output(&raw)
    }

    /// tex.web §59 print for terminal, log and `\write` files: the `\newlinechar` ends the
    /// line, other unprintable characters (below 32, and 127) appear in `^^` notation (§49).
    fn printable_for_output(&self, raw: &str) -> String {
        let nlc = self.eqtb.count(CountReg::NEWLINE_CHAR);
        let nl_ch = if (0..=255).contains(&nlc) {
            Some((nlc as u8) as char)
        } else {
            None
        };
        if !raw.chars().any(|c| (c as u32) < 32 || c == '\x7f') && nl_ch.map_or(true, |n| !raw.contains(n)) {
            return raw.to_string();
        }
        let mut out = String::with_capacity(raw.len() + 8);
        for c in raw.chars() {
            if Some(c) == nl_ch {
                out.push('\n');
            } else if (c as u32) < 32 || c == '\x7f' {
                out.push_str("^^");
                out.push(((c as u8) ^ 0x40) as char);
            } else {
                out.push(c);
            }
        }
        out
    }

    /// tex.web §482-§486 read_toks (e-TeX §1761 for `\readline`): lines are read until the
    /// braces balance; an unmatched `}` drops the rest of its line. When the file ends the
    /// stream is closed (so `\ifeof` becomes true only now) and the line read is empty.
    fn read_toks(&mut self, stream: i32, is_readline: bool, span: SourceSpan) -> Vec<Token> {
        let mut out = Vec::new();
        let mut depth = 0u32;
        loop {
            let line = match usize::try_from(stream).ok().filter(|&s| s < 16) {
                Some(s) => match &mut self.open_in[s] {
                    Some((lines, cur)) => {
                        if *cur < lines.len() {
                            *cur += 1;
                            Some(lines[*cur - 1].clone())
                        } else {
                            self.open_in[s] = None; // §486: a_close; read_open := closed
                            if depth > 0 {
                                let esc = self.escape_prefix_str();
                                self.report(Severity::Error, span, format!("File ended within {esc}read"));
                            }
                            Some(String::new())
                        }
                    }
                    None => None, // terminal input: not available
                },
                None => None,
            };
            let toks = self.tokenize_read_line(line.as_deref(), is_readline, span);
            if is_readline {
                return toks;
            }
            for tok in toks {
                match tok.kind {
                    TokenKind::Char {
                        cat: CatCode::BeginGroup,
                        ..
                    } => depth += 1,
                    TokenKind::Char {
                        cat: CatCode::EndGroup,
                        ..
                    } => {
                        if depth == 0 {
                            break; // §483: an unmatched `}` aborts the line
                        }
                        depth -= 1;
                    }
                    _ => {}
                }
                out.push(tok);
            }
            if depth == 0 || line.is_none() {
                return out;
            }
            if matches!(usize::try_from(stream).ok().filter(|&s| s < 16), Some(s) if self.open_in[s].is_none())
            {
                return out; // the file ended within the read
            }
        }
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

    fn parse_latex_tabular(&mut self, col_spec: &str, target_env: &str) -> (Vec<ColAlign>, Vec<TableRow>) {
        let mut col_aligns = Vec::new();
        let mut chars = col_spec.chars().peekable();
        while let Some(ch) = chars.next() {
            match ch {
                'l' | 'p' | 'm' | 'b' | 'X' | 'L' | 'J' => col_aligns.push(ColAlign::Left),
                'c' | 'C' => col_aligns.push(ColAlign::Center),
                'r' | 'R' => col_aligns.push(ColAlign::Right),
                // Skip `{...}` arguments of `p{3cm}`, `@{...}`, `>{...}`, `<{...}`, `!{...}`, `*{N}{...}`
                '@' | '>' | '<' | '!' | 'w' | 'W' | 'D' | 'S' => {
                    while matches!(chars.peek(), Some(' ' | '\t')) {
                        chars.next();
                    }
                    if matches!(chars.peek(), Some('{')) {
                        chars.next();
                        let mut d = 1i32;
                        while let Some(c2) = chars.next() {
                            if c2 == '{' {
                                d += 1;
                            } else if c2 == '}' {
                                d -= 1;
                                if d == 0 {
                                    break;
                                }
                            }
                        }
                    }
                }
                '*' => {
                    // `*{num}{cols}`: expand repeated column spec!
                    while matches!(chars.peek(), Some(' ' | '\t')) {
                        chars.next();
                    }
                    let mut n_str = String::new();
                    if matches!(chars.peek(), Some('{')) {
                        chars.next();
                        while let Some(c2) = chars.next() {
                            if c2 == '}' {
                                break;
                            }
                            n_str.push(c2);
                        }
                    }
                    while matches!(chars.peek(), Some(' ' | '\t')) {
                        chars.next();
                    }
                    let mut sub_spec = String::new();
                    if matches!(chars.peek(), Some('{')) {
                        chars.next();
                        let mut d = 1i32;
                        while let Some(c2) = chars.next() {
                            if c2 == '{' {
                                d += 1;
                                sub_spec.push(c2);
                            } else if c2 == '}' {
                                d -= 1;
                                if d == 0 {
                                    break;
                                }
                                sub_spec.push(c2);
                            } else {
                                sub_spec.push(c2);
                            }
                        }
                    }
                    let rep = n_str.trim().parse::<usize>().unwrap_or(1).min(64);
                    for _ in 0..rep {
                        for sc in sub_spec.chars() {
                            match sc {
                                'l' | 'p' | 'm' | 'b' | 'X' | 'L' | 'J' => {
                                    col_aligns.push(ColAlign::Left)
                                }
                                'c' | 'C' => col_aligns.push(ColAlign::Center),
                                'r' | 'R' => col_aligns.push(ColAlign::Right),
                                _ => {}
                            }
                        }
                    }
                }
                '{' => {
                    let mut d = 1i32;
                    while let Some(c2) = chars.next() {
                        if c2 == '{' {
                            d += 1;
                        } else if c2 == '}' {
                            d -= 1;
                            if d == 0 {
                                break;
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        if col_aligns.is_empty() {
            col_aligns.push(ColAlign::Left);
        }

        let is_table_env = |name: &str| {
            let t = name.trim();
            t == target_env
                || matches!(
                    t,
                    "tabular" | "tabular*" | "tabularx" | "tabulary" | "longtable"
                )
        };

        let mut body_tokens = Vec::new();
        let mut env_depth = 1i32;
        while let Some(tok) = self.next_raw_token() {
            if let TokenKind::ControlSeq(id) = tok.kind {
                let name = self.interner.resolve(id).to_string();
                if name == "begin" {
                    let sub = self.read_braced_or_word_text();
                    if is_table_env(&sub) {
                        env_depth += 1;
                    }
                    body_tokens.push(tok);
                    body_tokens.push(Token::new(
                        TokenKind::Char {
                            ch: '{',
                            cat: CatCode::BeginGroup,
                        },
                        tok.span,
                    ));
                    body_tokens.extend(Self::str_to_tokens(sub.trim(), tok.span));
                    body_tokens.push(Token::new(
                        TokenKind::Char {
                            ch: '}',
                            cat: CatCode::EndGroup,
                        },
                        tok.span,
                    ));
                    continue;
                } else if name == "end" {
                    let sub = self.read_braced_or_word_text();
                    if is_table_env(&sub) {
                        env_depth -= 1;
                        if env_depth == 0 {
                            break;
                        }
                    }
                    body_tokens.push(tok);
                    body_tokens.push(Token::new(
                        TokenKind::Char {
                            ch: '{',
                            cat: CatCode::BeginGroup,
                        },
                        tok.span,
                    ));
                    body_tokens.extend(Self::str_to_tokens(sub.trim(), tok.span));
                    body_tokens.push(Token::new(
                        TokenKind::Char {
                            ch: '}',
                            cat: CatCode::EndGroup,
                        },
                        tok.span,
                    ));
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

        let mut brace_depth = 0i32;
        let mut inner_env_depth = 0i32;

        while i < tokens.len() {
            let tok = tokens[i];
            i += 1;
            match tok.kind {
                TokenKind::Char {
                    cat: CatCode::BeginGroup,
                    ..
                } => {
                    brace_depth += 1;
                    cur_cells.last_mut().unwrap().push(tok);
                }
                TokenKind::Char {
                    cat: CatCode::EndGroup,
                    ..
                } => {
                    brace_depth = (brace_depth - 1).max(0);
                    cur_cells.last_mut().unwrap().push(tok);
                }
                TokenKind::Char {
                    cat: CatCode::AlignTab,
                    ..
                } if brace_depth == 0 && inner_env_depth == 0 => {
                    cur_cells.push(Vec::new());
                }
                TokenKind::ControlSeq(id) => {
                    let name = self.interner.resolve(id).to_string();
                    if name == "begin" {
                        inner_env_depth += 1;
                        cur_cells.last_mut().unwrap().push(tok);
                        continue;
                    } else if name == "end" {
                        inner_env_depth = (inner_env_depth - 1).max(0);
                        cur_cells.last_mut().unwrap().push(tok);
                        continue;
                    }
                    if brace_depth > 0 || inner_env_depth > 0 {
                        cur_cells.last_mut().unwrap().push(tok);
                        continue;
                    }
                    match name.as_str() {
                        "\\" | "cr" | "crcr" | "tabularnewline" => {
                            flush_cells(self, &mut cur_cells, &mut rows, templates);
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
                            if i < tokens.len()
                                && matches!(tokens[i].kind, TokenKind::Char { ch: '*', .. })
                            {
                                i += 1;
                            }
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
                        "hline" | "toprule" | "midrule" | "bottomrule" | "hdashline"
                        | "svhline" | "botrule" | "colrule" | "topline" | "midline"
                        | "bottomline" | "firsthline" | "lasthline" => {
                            flush_cells(self, &mut cur_cells, &mut rows, templates);
                            if matches!(name.as_str(), "toprule" | "midrule" | "bottomrule") {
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
                            let thick = if matches!(
                                name.as_str(),
                                "toprule" | "bottomrule" | "topline" | "bottomline"
                            ) {
                                Scaled::from_pt_f64(0.8)
                            } else {
                                Scaled::from_pt_f64(0.45)
                            };
                            rows.push(TableRow::Rule { thickness: thick });
                        }
                        "cline" | "cmidrule" | "specialrule" | "addlinespace" | "Xhline"
                        | "@xhline" | "heavyrule" | "hlineB" | "clineB" | "Xcline"
                        | "cdashline" => {
                            flush_cells(self, &mut cur_cells, &mut rows, templates);
                            let skip_delim = |tokens: &[Token], i: &mut usize, open: char, close: char| {
                                while *i < tokens.len()
                                    && matches!(tokens[*i].kind, TokenKind::Char { cat: CatCode::Space, .. })
                                {
                                    *i += 1;
                                }
                                if *i < tokens.len()
                                    && matches!(tokens[*i].kind, TokenKind::Char { ch, .. } if ch == open)
                                {
                                    *i += 1;
                                    while *i < tokens.len() {
                                        let t2 = tokens[*i];
                                        *i += 1;
                                        if matches!(t2.kind, TokenKind::Char { ch, .. } if ch == close) {
                                            break;
                                        }
                                    }
                                }
                            };
                            skip_delim(tokens, &mut i, '[', ']');
                            skip_delim(tokens, &mut i, '(', ')');
                            let skip_brace = |vm: &Self, tokens: &[Token], i: &mut usize| {
                                while *i < tokens.len()
                                    && matches!(tokens[*i].kind, TokenKind::Char { cat: CatCode::Space, .. })
                                {
                                    *i += 1;
                                }
                                if *i < tokens.len() && vm.is_begin_group_token(&tokens[*i]) {
                                    *i += 1;
                                    let mut d = 1i32;
                                    while *i < tokens.len() && d > 0 {
                                        let nt = tokens[*i];
                                        *i += 1;
                                        if vm.is_begin_group_token(&nt) {
                                            d += 1;
                                        } else if vm.is_end_group_token(&nt) {
                                            d -= 1;
                                        }
                                    }
                                }
                            };
                            if name != "addlinespace" {
                                skip_brace(self, tokens, &mut i);
                                if name == "clineB" || name == "Xcline" {
                                    skip_brace(self, tokens, &mut i);
                                } else if name == "specialrule" {
                                    skip_brace(self, tokens, &mut i);
                                    skip_brace(self, tokens, &mut i);
                                }
                                rows.push(TableRow::Rule {
                                    thickness: Scaled::from_pt_f64(0.35),
                                });
                            }
                        }
                        "morecmidrules" | "endhead" | "endfirsthead" | "endfoot" | "endlastfoot" => {
                            flush_cells(self, &mut cur_cells, &mut rows, templates);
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
        // In restricted horizontal mode (table cells), `$$$` is an empty `$ $` plus `$`.
        let mut norm_tokens = Vec::with_capacity(raw_tokens.len());
        let mut ti = 0usize;
        while ti < raw_tokens.len() {
            if ti + 2 < raw_tokens.len()
                && matches!(
                    raw_tokens[ti].kind,
                    TokenKind::Char {
                        cat: CatCode::MathShift,
                        ..
                    }
                )
                && matches!(
                    raw_tokens[ti + 1].kind,
                    TokenKind::Char {
                        cat: CatCode::MathShift,
                        ..
                    }
                )
                && matches!(
                    raw_tokens[ti + 2].kind,
                    TokenKind::Char {
                        cat: CatCode::MathShift,
                        ..
                    }
                )
            {
                norm_tokens.push(raw_tokens[ti + 2]);
                ti += 3;
                continue;
            }
            norm_tokens.push(raw_tokens[ti]);
            ti += 1;
        }
        // Isolate `self.input_stack` so cell evaluation can NEVER read past `raw_tokens`
        // into tokens following `\end{tabular}` / `\halign`!
        let saved_stack = core::mem::take(&mut self.input_stack);
        let saved_hmode = self.in_hmode_hint;
        self.open_group();
        self.in_hmode_hint = true;
        self.push_tokens(norm_tokens);

        let mut col_span = 1usize;
        let mut align_override = None;

        // Check for leading `\multicolumn{N}{align}{content}` inside the cell!
        if let Some(first_tok) = self.next_expanded_token() {
            let is_multicol = matches!(
                first_tok.kind,
                TokenKind::ControlSeq(id) if self.interner.resolve(id) == "multicolumn"
            );
            if is_multicol {
                let n_str = self.read_braced_or_word_text();
                col_span = n_str.trim().parse::<usize>().unwrap_or(1).clamp(1, 64);
                let align_str = self.read_braced_or_word_text();
                for ch in align_str.chars() {
                    match ch {
                        'l' | 'p' | 'm' | 'b' | 'X' => {
                            align_override = Some(ColAlign::Left);
                            break;
                        }
                        'c' => {
                            align_override = Some(ColAlign::Center);
                            break;
                        }
                        'r' => {
                            align_override = Some(ColAlign::Right);
                            break;
                        }
                        _ => {}
                    }
                }
                let content = self.read_macro_arg();
                self.push_tokens(content);
            } else {
                self.back_input(first_tok);
            }
        }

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
                StomachCommand::InlineMath { formula, .. } => {
                    if !cur_text.is_empty() {
                        segments.push(TableCellSegment::Text {
                            text: core::mem::take(&mut cur_text),
                            bold: cur_bold,
                        });
                    }
                    if !formula.list.is_empty() {
                        segments.push(TableCellSegment::Math(formula));
                        seen_content = true;
                    }
                }
                StomachCommand::DisplayMath { rows, env, .. } => {
                    if !cur_text.is_empty() {
                        segments.push(TableCellSegment::Text {
                            text: core::mem::take(&mut cur_text),
                            bold: cur_bold,
                        });
                    }
                    let mut combined = Vec::new();
                    for r in rows {
                        for cell in r.cells {
                            combined.extend(cell);
                        }
                    }
                    if !combined.is_empty() {
                        segments.push(TableCellSegment::Math(crate::math_ast::MathFormula {
                            list: combined,
                            env,
                        }));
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
            col_span,
            align_override,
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
            self.back_input(tok);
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
        // article.cls: \if@twocolumn ... \flushbottom \else \if@twoside \flushbottom \else \raggedbottom \fi \fi
        self.eqtb.set_count(CountReg::FLUSH_BOTTOM, i32::from(twocolumn || twoside), true);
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
        let target = match target {
            LinkTarget::ExternalUrl(mut u) => {
                if u.len() > 2048 {
                    u.truncate(u.floor_char_boundary(2048));
                }
                LinkTarget::ExternalUrl(u)
            }
            other => other,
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
            // `epstopdf` fallback: when `foo.eps` or `foo.ps` is requested, check pre-converted PDFs.
            let lower = clean.to_ascii_lowercase();
            if lower.ends_with(".eps") || lower.ends_with(".ps") {
                let dot = clean.rfind('.').unwrap_or(clean.len());
                let stem = &clean[..dot];
                for alt in [
                    format!("{pref}{stem}-eps-converted-to.pdf"),
                    format!("{pref}{stem}.pdf"),
                    format!("{pref}{stem}.png"),
                ] {
                    if let Some(bytes) = self.vfs.read_file(&alt) {
                        if let Some(meta) = inspect_graphic_bytes(&bytes) {
                            return Some((
                                alt,
                                meta.natural_width,
                                meta.natural_height,
                                meta.page_count,
                            ));
                        }
                    }
                }
            }
        }
        None
    }

    /// Read a URL argument of `\url` / `\path` / `\doi` / `\href` without `%` acting as a comment
    /// when reading directly from an `InputFrame::Source` stream.
    fn read_verbatim_url_arg(&mut self, allow_any_delim: bool) -> String {
        if let Some(InputFrame::Source {
            bytes,
            pos,
            line,
            state,
            ..
        }) = self.input_stack.last_mut()
        {
            let len = bytes.len();
            let mut p = *pos;
            let mut extra_lines = 0u32;
            while p < len && matches!(bytes[p], b' ' | b'\t') {
                p += 1;
            }
            if p < len && bytes[p] == b'*' && allow_any_delim {
                p += 1;
                while p < len && matches!(bytes[p], b' ' | b'\t') {
                    p += 1;
                }
            }
            if p < len && matches!(bytes[p], b'\r' | b'\n') {
                if bytes[p] == b'\r' && p + 1 < len && bytes[p + 1] == b'\n' {
                    p += 2;
                } else {
                    p += 1;
                }
                extra_lines += 1;
                while p < len && matches!(bytes[p], b' ' | b'\t') {
                    p += 1;
                }
            }
            if p < len {
                let open = bytes[p];
                if open == b'{' {
                    p += 1;
                    let start = p;
                    let mut depth = 1i32;
                    while p < len && depth > 0 {
                        let b = bytes[p];
                        p += 1;
                        if b == b'\\' && p < len && matches!(bytes[p], b'{' | b'}' | b'%' | b'\\' | b'#' | b'&' | b'_') {
                            p += 1;
                            continue;
                        }
                        if b == b'\n' {
                            extra_lines += 1;
                        } else if b == b'{' {
                            depth += 1;
                        } else if b == b'}' {
                            depth -= 1;
                        }
                    }
                    let end = p.saturating_sub(1).max(start);
                    *pos = p;
                    *line += extra_lines;
                    *state = ScannerState::MidLine;
                    let raw = String::from_utf8_lossy(&bytes[start..end]);
                    return raw
                        .replace("\\%", "%")
                        .replace("\\#", "#")
                        .replace("\\_", "_")
                        .replace("\\&", "&")
                        .replace("\\~", "~");
                } else if allow_any_delim && !open.is_ascii_alphanumeric() && open != b'\\' && open != b'%' {
                    p += 1;
                    let start = p;
                    while p < len && bytes[p] != open && bytes[p] != b'\n' && bytes[p] != b'\r' {
                        p += 1;
                    }
                    let end = p;
                    if p < len && bytes[p] == open {
                        p += 1;
                    }
                    *pos = p;
                    *line += extra_lines;
                    *state = ScannerState::MidLine;
                    return String::from_utf8_lossy(&bytes[start..end]).into_owned();
                }
            }
        }
        self.read_braced_or_word_text()
    }

    fn handle_newenvironment(&mut self, overwrite_mode: u8) {
        let global = self.take_global_flag();
        let _ = self.consume_optional_star();
        let env_name = self.read_braced_or_word_text();
        let clean = env_name.trim();
        if clean.is_empty() {
            return;
        }
        let param_count = if let Some(num_toks) = self.try_read_bracket_tokens() {
            self.tokens_to_plain_text(&num_toks)
                .trim()
                .parse::<u8>()
                .unwrap_or(0)
        } else {
            0
        };
        let optional_default = self.try_read_bracket_tokens();
        let beg_raw = self.read_macro_arg();
        let end_raw = self.read_macro_arg();

        let beg_id = self.interner.intern(clean);
        let end_id = self.interner.intern(&format!("end{clean}"));
        if overwrite_mode == 2 && !matches!(self.eqtb.cs(beg_id), CsBinding::Undefined) {
            return;
        }
        // Do not clobber built-in structural primitives (`\document`, `\tabular`, `\align`, etc.)
        if matches!(
            clean,
            "document"
                | "tabular"
                | "tabular*"
                | "tabularx"
                | "longtable"
                | "equation"
                | "equation*"
                | "align"
                | "align*"
                | "gather"
                | "gather*"
                | "multline"
                | "multline*"
                | "tikzpicture"
                | "verbatim"
                | "lstlisting"
        ) {
            return;
        }
        let beg_mid = self.macros.alloc(MacroDef {
            name: beg_id,
            param_count,
            prefix_tokens: Vec::new(),
            param_delimiters: vec![Vec::new(); param_count as usize],
            optional_default,
            long: true,
            outer: false,
            protected: false,
            body: Self::compile_param_slots(&beg_raw),
        });
        let end_mid = self.macros.alloc(MacroDef {
            name: end_id,
            param_count: 0,
            prefix_tokens: Vec::new(),
            param_delimiters: Vec::new(),
            optional_default: None,
            long: true,
            outer: false,
            protected: false,
            body: Self::compile_param_slots(&end_raw),
        });
        self.eqtb.set_cs(beg_id, CsBinding::Macro(beg_mid), global);
        self.eqtb.set_cs(end_id, CsBinding::Macro(end_mid), global);
        self.maybe_collect_macros();
    }

    fn ensure_latex_counter(&mut self, cname: &str) -> usize {
        if let Some(reg) = Self::counter_name_to_reg(cname) {
            return reg;
        }
        let c_cs = self.interner.intern(&format!("c@{cname}"));
        if let CsBinding::CountDef(idx) = self.eqtb.cs(c_cs) {
            return idx as usize;
        }
        let reg = if self.next_custom_counter < CountReg::CUSTOM_COUNTER_LIMIT {
            let r = self.next_custom_counter;
            self.next_custom_counter += 1;
            r
        } else {
            CountReg::THEOREM_NO
        };
        self.eqtb.set_cs(c_cs, CsBinding::CountDef(reg as u16), true);
        let the_cs = self.interner.intern(&format!("the{cname}"));
        if matches!(self.eqtb.cs(the_cs), CsBinding::Undefined) {
            let body = Self::str_to_tokens(&format!("\\arabic{{{cname}}}"), SourceSpan::default());
            let mid = self.macros.alloc(MacroDef {
                name: the_cs,
                param_count: 0,
                prefix_tokens: Vec::new(),
                param_delimiters: Vec::new(),
                optional_default: None,
                long: false,
                outer: false,
                protected: false,
                body,
            });
            self.eqtb.set_cs(the_cs, CsBinding::Macro(mid), true);
        }
        reg
    }

    fn read_latex_counter_value(&self, cname: &str) -> i32 {
        if let Some(reg) = Self::counter_name_to_reg(cname) {
            return self.eqtb.count(reg);
        }
        if let Some(c_cs) = self.interner.lookup(&format!("c@{cname}")) {
            if let CsBinding::CountDef(idx) = self.eqtb.cs(c_cs) {
                return self.eqtb.count(idx as usize);
            }
        }
        0
    }

    fn format_counter_style(style: &str, val: i32) -> String {
        match style {
            "roman" => Self::to_roman_lower(val),
            "Roman" => Self::to_roman_lower(val).to_ascii_uppercase(),
            "alph" => {
                if (1..=26).contains(&val) {
                    ((b'a' + (val - 1) as u8) as char).to_string()
                } else {
                    val.to_string()
                }
            }
            "Alph" => {
                if (1..=26).contains(&val) {
                    ((b'A' + (val - 1) as u8) as char).to_string()
                } else {
                    val.to_string()
                }
            }
            "fnsymbol" => match val {
                1 => "*".into(),
                2 => "\u{2020}".into(),
                3 => "\u{2021}".into(),
                4 => "\u{00a7}".into(),
                5 => "\u{00b6}".into(),
                _ => "*".into(),
            },
            _ => val.to_string(),
        }
    }

    fn to_roman_lower(mut n: i32) -> String {
        if n <= 0 || n > 4999 {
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
        for (v, s) in table {
            while n >= v {
                out.push_str(s);
                n -= v;
            }
        }
        out
    }

    fn parse_enumerate_label_style(opt: &str) -> i32 {
        let s = opt.trim();
        if s.contains("(\\alph") || s.contains("(a)") {
            3
        } else if s.contains("\\alph") || s.contains("a)") {
            4
        } else if s.contains("(\\roman") || s.contains("(i)") {
            5
        } else if s.contains("\\roman") || s.contains("i)") {
            6
        } else if s.contains("(\\arabic") || s.contains("(1)") {
            1
        } else if s.contains("1)") {
            2
        } else if s.contains("(\\Alph") || s.contains("(A)") {
            7
        } else if s.contains("(\\Roman") || s.contains("(I)") {
            8
        } else {
            0
        }
    }

    fn format_enumerate_item(n: i32, style: i32) -> String {
        match style {
            1 => format!("({n})"),
            2 => format!("{n})"),
            3 => format!("({})", Self::format_counter_style("alph", n)),
            4 => format!("{})", Self::format_counter_style("alph", n)),
            5 => format!("({})", Self::format_counter_style("roman", n)),
            6 => format!("{})", Self::format_counter_style("roman", n)),
            7 => format!("({})", Self::format_counter_style("Alph", n)),
            8 => format!("({})", Self::format_counter_style("Roman", n)),
            _ => format!("{n}."),
        }
    }

    fn handle_latex_box_cmd(&mut self, cs_id: CsId, span: SourceSpan) -> Option<StomachCommand> {
        let name = self.bound_prim_name(cs_id);
        match name {
            "mbox" | "fbox" | "text" => {
                let body = self.read_macro_arg();
                let mut seq = Self::str_to_tokens("\\hbox{", span);
                seq.extend(body);
                seq.push(Token::new(
                    TokenKind::Char {
                        ch: '}',
                        cat: CatCode::EndGroup,
                    },
                    span,
                ));
                self.in_hmode_hint = true;
                self.push_tokens(seq);
                None
            }
            "makebox" | "framebox" => {
                let width_opt = self.try_read_bracket_tokens();
                let align_opt = self.try_read_bracket_tokens();
                let body = self.read_macro_arg();
                self.in_hmode_hint = true;
                if let Some(wt) = width_opt {
                    let ws = self.tokens_to_serialized_tex(&wt);
                    let w = self.parse_dimen_from_str(&ws);
                    let al = align_opt
                        .map(|t| self.tokens_to_plain_text(&t))
                        .unwrap_or_else(|| "c".into());
                    let mut seq = Self::str_to_tokens(&format!("\\hbox to {}sp{{", w.sp()), span);
                    if !al.contains('l') {
                        seq.extend(Self::str_to_tokens("\\hss ", span));
                    }
                    seq.extend(body);
                    if !al.contains('r') {
                        seq.extend(Self::str_to_tokens("\\hss", span));
                    }
                    seq.push(Token::new(
                        TokenKind::Char {
                            ch: '}',
                            cat: CatCode::EndGroup,
                        },
                        span,
                    ));
                    self.push_tokens(seq);
                } else {
                    let mut seq = Self::str_to_tokens("\\hbox{", span);
                    seq.extend(body);
                    seq.push(Token::new(
                        TokenKind::Char {
                            ch: '}',
                            cat: CatCode::EndGroup,
                        },
                        span,
                    ));
                    self.push_tokens(seq);
                }
                None
            }
            "parbox" => {
                let _pos = self.try_read_bracket_tokens();
                let _ht = self.try_read_bracket_tokens();
                let _inner = self.try_read_bracket_tokens();
                let w_toks = self.read_macro_arg();
                let w_str = self.tokens_to_serialized_tex(&w_toks);
                let w = self.parse_dimen_from_str(&w_str);
                let body = self.read_macro_arg();
                self.open_group();
                if w.sp() > 0 {
                    self.eqtb.set_dimen(DimenReg::HSIZE, w, false);
                }
                let mut seq = body;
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
            "raisebox" => {
                let lift_toks = self.read_macro_arg();
                let _ht = self.try_read_bracket_tokens();
                let _dp = self.try_read_bracket_tokens();
                let body = self.read_macro_arg();
                let lift_s = self.tokens_to_serialized_tex(&lift_toks);
                let lift = self.parse_dimen_from_str(&lift_s);
                let mut seq = Self::str_to_tokens(&format!("\\raise {}sp\\hbox{{", lift.sp()), span);
                seq.extend(body);
                seq.push(Token::new(
                    TokenKind::Char {
                        ch: '}',
                        cat: CatCode::EndGroup,
                    },
                    span,
                ));
                self.in_hmode_hint = true;
                self.push_tokens(seq);
                None
            }
            "centerline" | "leftline" | "rightline" => {
                let body = self.read_macro_arg();
                let mut seq = Self::str_to_tokens("\\hbox to \\hsize{", span);
                if name != "leftline" {
                    seq.extend(Self::str_to_tokens("\\hss ", span));
                }
                seq.extend(body);
                if name != "rightline" {
                    seq.extend(Self::str_to_tokens("\\hss", span));
                }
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
            "llap" | "rlap" => {
                let body = self.read_macro_arg();
                let mut seq = Self::str_to_tokens("\\hbox to 0pt{", span);
                if name == "llap" {
                    seq.extend(Self::str_to_tokens("\\hss ", span));
                }
                seq.extend(body);
                if name == "rlap" {
                    seq.extend(Self::str_to_tokens("\\hss", span));
                }
                seq.push(Token::new(
                    TokenKind::Char {
                        ch: '}',
                        cat: CatCode::EndGroup,
                    },
                    span,
                ));
                self.in_hmode_hint = true;
                self.push_tokens(seq);
                None
            }
            "rule" => {
                let lift = self
                    .try_read_bracket_tokens()
                    .map(|t| {
                        let s = self.tokens_to_serialized_tex(&t);
                        self.parse_dimen_from_str(&s)
                    })
                    .unwrap_or(Scaled::ZERO);
                let w_s = self.read_braced_or_word_text();
                let h_s = self.read_braced_or_word_text();
                let w = self.parse_dimen_from_str(&w_s);
                let h = self.parse_dimen_from_str(&h_s);
                self.in_hmode_hint = true;
                Some(StomachCommand::InlineRule {
                    width: w.max(Scaled::ZERO),
                    height: (h + lift).max(Scaled::ZERO),
                    depth: (-lift).max(Scaled::ZERO),
                    color_rgba: self.eqtb.color_rgba(),
                    span,
                })
            }
            "newsavebox" => {
                let target_toks = self.read_macro_arg();
                for t in target_toks {
                    if let Some(id) = self.token_to_definable_cs(t) {
                        let slot = self.alloc_general_user_reg();
                        self.eqtb.set_cs(id, CsBinding::CharDef(slot as u16), true);
                        break;
                    }
                }
                None
            }
            "sbox" | "savebox" => {
                let box_toks = self.read_macro_arg();
                if name == "savebox" {
                    let _ = self.try_read_bracket_tokens();
                    let _ = self.try_read_bracket_tokens();
                }
                let body = self.read_macro_arg();
                let mut reg = 250u16;
                for t in box_toks {
                    if let TokenKind::ControlSeq(id) = t.kind {
                        if let CsBinding::CharDef(c) = self.eqtb.cs(id) {
                            reg = (c.clamp(0, 4095)) as u16;
                        }
                    }
                }
                let mut seq = Self::str_to_tokens(&format!("\\setbox{reg}=\\hbox{{"), span);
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
            "usebox" => {
                let box_toks = self.read_macro_arg();
                let mut reg = 250usize;
                for t in box_toks {
                    if let TokenKind::ControlSeq(id) = t.kind {
                        if let CsBinding::CharDef(c) = self.eqtb.cs(id) {
                            reg = c.clamp(0, 4095) as usize;
                        }
                    }
                }
                let data = self.eqtb.box_reg(reg).cloned();
                self.box_end(data, BoxContext::Append, false, span)
            }
            "smash" => {
                let _ = self.try_read_bracket_tokens();
                let body = self.read_macro_arg();
                self.push_tokens(body);
                None
            }
            "phantom" | "hphantom" | "vphantom" => {
                let _body = self.read_macro_arg();
                None
            }
            _ => None,
        }
    }

    fn handle_author_meta_cmd(&mut self, cs_id: CsId, span: SourceSpan) -> Option<StomachCommand> {
        let name = self.bound_prim_name(cs_id);
        let _ = self.try_read_bracket_tokens();
        match name {
            "IEEEauthorblockN" | "IEEEauthorblockA" | "IEEEmembership" => {
                let body = self.read_macro_arg();
                let txt = self.tokens_to_plain_text(&body);
                let trimmed = txt.trim();
                // Inside `\author{...}` this is expanded/serialized, or at top level add to author_text
                if self.in_hmode_hint {
                    self.push_tokens(body);
                } else if !trimmed.is_empty() && !self.author_text.contains(trimmed) {
                    if !self.author_text.is_empty() {
                        self.author_text.push('\n');
                    }
                    if name != "IEEEauthorblockN" {
                        self.author_text.push('\u{1E}');
                    }
                    self.author_text.push_str(trimmed);
                }
                None
            }
            "IEEEauthorrefmark" | "inst" | "corref" | "fnref" => {
                let arg = self.read_braced_or_word_text();
                let clean = arg.trim();
                if !clean.is_empty() && self.in_hmode_hint {
                    self.push_scantokens_str(&format!("$^{{\\mathrm{{{clean}}}}}$"), span);
                }
                None
            }
            "name" => {
                let txt = self.read_braced_or_word_text();
                let trimmed = txt.trim();
                if !trimmed.is_empty() {
                    self.author_text = trimmed.to_string();
                }
                None
            }
            "address" | "affil" | "institution" => {
                let txt = self.read_braced_or_word_text();
                let trimmed = txt.trim();
                if !trimmed.is_empty() && !self.author_text.contains(trimmed) {
                    if !self.author_text.is_empty() {
                        self.author_text.push('\n');
                    }
                    self.author_text.push('\u{1E}');
                    self.author_text.push_str(trimmed);
                }
                None
            }
            _ => {
                let _ = self.read_macro_arg();
                None
            }
        }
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
        self.push_frame(InputFrame::from_snippet(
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
            self.push_frame(InputFrame::from_snippet(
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

        // Verify checkpointed Eqtb preserves packed allocator state in CountReg::NEXT_ALLOC_REG.
        let ckpt = checkpoint_eqtb.expect("captured Eqtb checkpoint");
        assert!(ckpt.count(CountReg::NEXT_ALLOC_REG) > 3500);
        assert_eq!(
            ckpt.count(CountReg::NEXT_ALLOC_REG),
            vm.eqtb.count(CountReg::NEXT_ALLOC_REG)
        );
    }
}
