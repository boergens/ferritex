//! Math lists as TeX builds them in math mode: noads and the few nodes that can appear in an
//! mlist (tex.web §680–§698). The layout turns them into boxes with `mlist_to_hlist`
//! (§719–§767, The TeXbook's Appendix G).

use ferritex_core::{FontKey, GlueSpec, Scaled, SourceSpan};

/// TeX's math classes, the first hex digit of a `\mathcode` (class 7, "variable family", is
/// resolved to Ord by the parser).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum MathClass {
    Ord = 0,
    Op = 1,
    Bin = 2,
    Rel = 3,
    Open = 4,
    Close = 5,
    Punct = 6,
    Inner = 7,
}

impl MathClass {
    pub fn from_digit(d: u32) -> Self {
        match d {
            1 => Self::Op,
            2 => Self::Bin,
            3 => Self::Rel,
            4 => Self::Open,
            5 => Self::Close,
            6 => Self::Punct,
            _ => Self::Ord,
        }
    }
}

/// A math character (TeX's `math_char` field): family 0–15 and character code.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct MathChar {
    pub fam: u8,
    pub code: u8,
}

impl MathChar {
    pub const fn new(fam: u8, code: u8) -> Self {
        Self { fam, code }
    }
}

/// The families the built-in LaTeX layer uses. 0–3 are TeX's (operators, letters, symbols,
/// largesymbols); the others stand for symbol fonts and math alphabets LaTeX allocates on
/// demand (`AMSa`, `AMSb`, `\mathbf`, ...). A format's `\textfont` settings take precedence.
pub mod fam {
    pub const RM: u8 = 0;
    pub const MI: u8 = 1;
    pub const SY: u8 = 2;
    pub const EX: u8 = 3;
    /// amssymb's `AMSa` (msam).
    pub const AMSA: u8 = 4;
    /// amssymb's `AMSb` (msbm); also `\mathbb`.
    pub const AMSB: u8 = 5;
    /// `\mathbf` (OT1/cmr/bx/n).
    pub const BF: u8 = 6;
    /// `\mathit` (OT1/cmr/m/it).
    pub const IT: u8 = 7;
    /// `\mathsf` (OT1/cmss/m/n).
    pub const SF: u8 = 8;
    /// `\mathtt` (OT1/cmtt/m/n).
    pub const TT: u8 = 9;
    /// `\mathfrak` (U/euf/m/n).
    pub const FRAK: u8 = 10;
    /// `\boldsymbol` letters (OML/cmm/b/it).
    pub const BOLD_MI: u8 = 11;
    /// `\boldsymbol` symbols (OMS/cmsy/b/n).
    pub const BOLD_SY: u8 = 12;
    /// `\mathscr` (U/rsfs/m/n).
    pub const SCR: u8 = 13;
}

/// A delimiter field (§683): a small and a large variant; both zero is the null delimiter.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Delimiter {
    pub small: MathChar,
    pub large: MathChar,
}

impl Delimiter {
    pub const NULL: Self = Self {
        small: MathChar { fam: 0, code: 0 },
        large: MathChar { fam: 0, code: 0 },
    };

    /// From a 24-bit `\delcode` / `\delimiter` value (the class digit, if any, is ignored).
    pub const fn from_code(code: u32) -> Self {
        Self {
            small: MathChar {
                fam: ((code >> 20) & 0xf) as u8,
                code: ((code >> 12) & 0xff) as u8,
            },
            large: MathChar {
                fam: ((code >> 8) & 0xf) as u8,
                code: (code & 0xff) as u8,
            },
        }
    }

    pub fn is_null(&self) -> bool {
        *self == Self::NULL
    }
}

/// Horizontal material inside a formula: `\text{...}`, `\mbox{...}`, `\hbox{...}`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct MathText {
    pub text: String,
    /// The text font when the box was made (style and size).
    pub font: FontKey,
    /// amsmath's `\text`: typeset at the size of the current math style (`\textdef@`);
    /// otherwise (`\mbox`, `\hbox`) at `font`'s size.
    pub scales_with_style: bool,
}

/// `\phantom`, `\vphantom`, `\hphantom`, `\smash` (latex.ltx `\ph@nt`, `\smash`): a box with
/// the dimensions of the formula, empty or not.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct MathPhantom {
    pub list: Vec<MathItem>,
    /// Keep the width (`\phantom`, `\hphantom`) or make it zero (`\vphantom`).
    pub keep_width: bool,
    /// Keep height and depth (`\phantom`, `\vphantom`) or make them zero (`\hphantom`, `\smash`).
    pub keep_height: bool,
    /// Draw the contents (`\smash`).
    pub visible: bool,
}

/// amsmath's `\big` & co. (`\bBigg@`), or the LaTeX kernel's: a delimiter grown around an
/// empty box, typeset in text style.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BigDelimiter {
    pub delim: Delimiter,
    /// amsmath: the size in units of `\big@size` (1.2 times the height plus depth of `(` in
    /// the text font), times 1000 (1000, 1500, 2000, 2500). The box is a `\vcenter`.
    pub ams_factor_permille: u16,
    /// The kernel's fixed `\vbox to` height (8.5pt, 11.5pt, 14.5pt, 17.5pt) when not amsmath.
    pub kernel_height: Scaled,
}

/// How cells of an array-like construction are set (LaTeX/amsmath environment semantics).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ArrayKind {
    /// `array` and amsmath's `matrix` family: `$...$` cells in text style, `\arraycolsep` on
    /// both sides of each column, `\arraystretch` struts, centred on the axis.
    Array,
    /// amsmath `cases`: `array` with `@{}l@{\quad}l@{}` and `\arraystretch` 1.2.
    Cases,
    /// amsmath `\substack` / `subarray`: script-style rows, baselineskip from the script fonts.
    Substack,
    /// amsmath `aligned` / `gathered` / `split`: display-style rows, `rl` column pairs,
    /// `\jot` between rows.
    Aligned,
    /// amsmath `smallmatrix`: script-style cells.
    SmallMatrix,
    /// fontmath.ltx `\@vereq` (`\cong`): rows centred over each other with `\lineskip`
    /// −.5pt, lowered .5pt, in the current style.
    VerEq,
    /// plain/latex.ltx `\ooalign` (`\c@ncel` of `\notin`): rows centred on one baseline, in
    /// the current style.
    Overlay,
}

/// An array inside a formula (`matrix`, `cases`, `array`, `\substack`, `aligned`).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct MathArray {
    pub kind: ArrayKind,
    pub rows: Vec<Vec<Vec<MathItem>>>,
    /// Column alignments (`l`, `c`, `r`); missing columns use the last entry (or `c`).
    pub cols: Vec<u8>,
    /// Remove `\arraycolsep` at the outer edges (amsmath's `\matrix` does this with
    /// `\hskip -\arraycolsep`).
    pub trim_outer: bool,
    /// `\baselineskip` when the array was made (struts are `.7` and `.3` of it).
    pub baselineskip: Scaled,
    /// `\arraystretch` times 1000.
    pub stretch_permille: u16,
    /// `\arraycolsep`.
    pub col_sep: Scaled,
    /// 1em of the text font (`@{\quad}` in `cases`).
    pub quad: Scaled,
}

/// Contents of a noad field (§681): `math_char`, `sub_box` or `sub_mlist`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum MathField {
    #[default]
    Empty,
    Char(MathChar),
    List(Vec<MathItem>),
    Text(Box<MathText>),
    Phantom(Box<MathPhantom>),
    Big(BigDelimiter),
    Array(Box<MathArray>),
    /// A fixed space with a rule's dimensions (an empty box; `\vbox to` struts and the like).
    Strut {
        width: Scaled,
        height: Scaled,
        depth: Scaled,
    },
    /// `\sqrt[index]{...}` (latex.ltx `\root ... \of`): the index list and the radical's list.
    Root(Box<(Vec<MathItem>, Vec<MathItem>)>),
    /// `\overbrace` (true) / `\underbrace` (false) of a list (latex.ltx: a `\vbox` with
    /// `\downbracefill` / `\upbracefill`).
    Brace(Box<(bool, Vec<MathItem>)>),
    /// `\vdots` (false) or `\ddots` (true) (fontmath.ltx boxes of text-font periods).
    Dots(bool),
}

impl MathField {
    pub fn is_empty(&self) -> bool {
        matches!(self, Self::Empty)
    }
}

/// `\limits`, `\nolimits` or neither (`\displaylimits`, the default) on an Op noad (§682).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Limits {
    #[default]
    Normal,
    Limits,
    NoLimits,
}

/// A generalized fraction (§683): `\over`, `\atop`, `\above` and their `withdelims` forms.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Fraction {
    pub num: Vec<MathItem>,
    pub den: Vec<MathItem>,
    /// Rule thickness; `None` is TeX's `default_code` (the font's default rule thickness).
    pub thickness: Option<Scaled>,
    pub left: Delimiter,
    pub right: Delimiter,
}

/// Noad types (§682–§687).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum NoadKind {
    Ord,
    Op(Limits),
    Bin,
    Rel,
    Open,
    Close,
    Punct,
    Inner,
    Radical(Delimiter),
    /// `\mathaccent`: the accent character.
    Accent(MathChar),
    /// `\overline`.
    Over,
    /// `\underline`.
    Under,
    VCenter,
    Fraction(Box<Fraction>),
    /// `\left`, `\right` and e-TeX's `\middle`.
    Left(Delimiter),
    Right(Delimiter),
    Middle(Delimiter),
}

impl NoadKind {
    pub fn from_class(class: MathClass) -> Self {
        match class {
            MathClass::Ord => Self::Ord,
            MathClass::Op => Self::Op(Limits::Normal),
            MathClass::Bin => Self::Bin,
            MathClass::Rel => Self::Rel,
            MathClass::Open => Self::Open,
            MathClass::Close => Self::Close,
            MathClass::Punct => Self::Punct,
            MathClass::Inner => Self::Inner,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Noad {
    pub kind: NoadKind,
    pub nucleus: MathField,
    pub sup: MathField,
    pub sub: MathField,
    pub span: SourceSpan,
}

impl Noad {
    pub fn new(kind: NoadKind, nucleus: MathField, span: SourceSpan) -> Self {
        Self {
            kind,
            nucleus,
            sup: MathField::Empty,
            sub: MathField::Empty,
            span,
        }
    }
}

/// `\displaystyle` … `\scriptscriptstyle` (§688; the cramped variants cannot be selected).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MathStyleCmd {
    Display,
    Text,
    Script,
    ScriptScript,
}

/// Glue in a math list (§732): `\mskip` (mu units), `\hskip` and the like, or `\nonscript`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MathGlueKind {
    Normal,
    /// The spec is in mu (65536 = 1mu).
    Mu,
    /// `\nonscript`: cancels a following glue or kern in script styles.
    NonScript,
}

/// An item of a math list: a noad or one of the nodes TeX allows in an mlist (§730).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum MathItem {
    Noad(Noad),
    Style(MathStyleCmd),
    Choice(Box<[Vec<MathItem>; 4]>),
    Glue {
        spec: GlueSpec,
        kind: MathGlueKind,
    },
    /// `\kern` or (with `mu`) `\mkern`; the width is in mu when `mu` is set.
    Kern {
        width: Scaled,
        mu: bool,
    },
    Penalty(i32),
}

impl MathItem {
    pub fn noad(kind: NoadKind, nucleus: MathField, span: SourceSpan) -> Self {
        Self::Noad(Noad::new(kind, nucleus, span))
    }
    pub fn ord_char(c: MathChar, span: SourceSpan) -> Self {
        Self::noad(NoadKind::Ord, MathField::Char(c), span)
    }
}

/// The math parameters TeX reads when it converts a formula (§699–§701, §716, §1194 ff.),
/// fixed when the formula is finished.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct MathEnv {
    /// Font sizes of text, script and scriptscript style (LaTeX's `\DeclareMathSizes`).
    pub sizes: [Scaled; 3],
    /// amsfonts is loaded: the cmex family comes in cmex7–cmex10 at the requested size;
    /// otherwise it is `sfixed*cmex10` (cmex10 at 10pt for every size).
    pub ams_cmex: bool,
    /// amsmath is loaded (operator names start with `\kern0pt`, `\big` sizes scale).
    pub amsmath: bool,
    /// Font slots a format assigned with `\textfont`, `\scriptfont`, `\scriptscriptfont`
    /// (0: not set; the built-in family table is used).
    pub fam_slots: [[u16; 3]; 16],
    pub thin_mu_skip: GlueSpec,
    pub med_mu_skip: GlueSpec,
    pub thick_mu_skip: GlueSpec,
    pub script_space: Scaled,
    pub null_delimiter_space: Scaled,
    pub delimiter_shortfall: Scaled,
    pub delimiter_factor: i32,
    pub bin_op_penalty: i32,
    pub rel_penalty: i32,
    pub math_surround: Scaled,
}

impl Default for MathEnv {
    /// plain.tex's and LaTeX's values for a 10pt document.
    fn default() -> Self {
        let mu = |w: i32, st: i32, sh: i32| {
            GlueSpec::new(Scaled(w << 16), Scaled(st << 16), Scaled(sh << 16))
        };
        Self {
            sizes: [
                Scaled::from_pt_int(10),
                Scaled::from_pt_int(7),
                Scaled::from_pt_int(5),
            ],
            ams_cmex: false,
            amsmath: false,
            fam_slots: [[0; 3]; 16],
            thin_mu_skip: mu(3, 0, 0),
            med_mu_skip: mu(4, 2, 4),
            thick_mu_skip: mu(5, 5, 0),
            script_space: Scaled::from_pt_f64(0.5),
            null_delimiter_space: Scaled::from_pt_f64(1.2),
            delimiter_shortfall: Scaled::from_pt_int(5),
            delimiter_factor: 901,
            bin_op_penalty: 700,
            rel_penalty: 500,
            math_surround: Scaled::ZERO,
        }
    }
}

/// LaTeX's math sizes for a text size (fontmath.ltx `\DeclareMathSizes`; other sizes use
/// `\defaultscriptratio` .7 and `\defaultscriptscriptratio` .5).
pub fn latex_math_sizes(text: Scaled) -> [Scaled; 3] {
    const TABLE: &[(f64, f64, f64)] = &[
        (5.0, 5.0, 5.0),
        (6.0, 5.0, 5.0),
        (7.0, 5.0, 5.0),
        (8.0, 6.0, 5.0),
        (9.0, 6.0, 5.0),
        (10.0, 7.0, 5.0),
        (10.95, 8.0, 6.0),
        (12.0, 8.0, 6.0),
        (14.4, 10.0, 7.0),
        (17.28, 12.0, 10.0),
        (20.74, 14.4, 12.0),
        (24.88, 20.74, 17.28),
    ];
    for &(t, s, ss) in TABLE {
        if Scaled::from_pt_f64(t) == text {
            return [text, Scaled::from_pt_f64(s), Scaled::from_pt_f64(ss)];
        }
    }
    // latex.ltx \check@mathfonts: \sf@size = .7 * size, \ssf@size = .5 * size, rounded to
    // what \@setmathsize prints (a decimal number of points).
    let ratio = |r: f64| {
        let pt = (text.to_pt_f64() * r * 100.0).round() / 100.0;
        Scaled::from_pt_f64(pt)
    };
    [text, ratio(0.7), ratio(0.5)]
}

/// A finished formula with the parameters it is typeset with.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct MathFormula {
    pub list: Vec<MathItem>,
    pub env: Box<MathEnv>,
}

/// How a display environment arranges its rows (the built-in LaTeX layer's emulation of
/// `equation`, amsmath's `align` family and the like).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DisplayKind {
    /// `$$...$$`, `\[...\]`, `equation`: one formula (rows only from `\\` misuse).
    Single,
    /// amsmath `align`, `flalign`, `alignat`, `eqnarray`: `rl` column pairs.
    Align,
    /// amsmath `gather`: centred rows.
    Gather,
    /// amsmath `multline`: first row left, last row right, others centred.
    Multline,
}

/// One row of a display: its cells (split at `&`) and its equation number, if any.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct DisplayRow {
    pub cells: Vec<Vec<MathItem>>,
    pub tag: Option<String>,
    /// The number is on the left (`\leqno`).
    pub tag_left: bool,
}
