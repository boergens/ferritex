//! The native math parser: TeX's math mode (tex.web §1136–§1206) building `math_ast` mlists.
//!
//! Characters, `\mathchardef`s and `\mathchar`s follow their math codes (LaTeX's fontmath.ltx
//! values unless the format or document changed them). LaTeX's and amsmath's math commands
//! are implemented by name, following their definitions in latex.ltx, fontmath.ltx and
//! amsmath.sty, so that each produces the noads TeX would see. Section numbers are tex.web's.

use super::*;
use crate::math_ast::{
    fam, latex_math_sizes, ArrayKind, BigDelimiter, Delimiter, DisplayKind, DisplayRow, Fraction,
    Limits, MathArray, MathChar, MathClass, MathEnv, MathField, MathFormula, MathGlueKind,
    MathItem, MathPhantom, MathStyleCmd, MathText, Noad, NoadKind,
};
use crate::math_symbols::{lookup, AMS_MATH_SYMBOLS, MATH_ACCENTS, MATH_DELIMITERS, MATH_SYMBOLS};

/// Bits of `\count` `CountReg::MATH_PACKAGES`: which math packages the document loaded.
pub(crate) const MATH_PKG_AMSMATH: i32 = 1;
pub(crate) const MATH_PKG_AMSFONTS: i32 = 2;
pub(crate) const MATH_PKG_PHYSICS: i32 = 4;

/// What ended a scanned math list.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum MathStop {
    /// `$` (and the second `$` of `$$`).
    Shift,
    CloseParen,
    CloseBracket,
    /// `\end{...}` of the environment being scanned.
    EndEnv,
    /// `}` closing a math group.
    Brace,
    /// `\right` closing a `\left` group.
    Right(Delimiter, SourceSpan),
    /// `&` in an alignment.
    Amp,
    /// `\\` or `\cr` in an alignment.
    Cr,
    Eof,
}

/// Which stoppers a math list accepts.
#[derive(Clone, Debug, Default)]
pub(crate) struct MathEnd {
    pub shift: bool,
    pub double: bool,
    pub paren: bool,
    pub bracket: bool,
    pub brace: bool,
    pub right: bool,
    pub align: bool,
    pub env: Option<String>,
}

impl MathEnd {
    fn group() -> Self {
        Self {
            brace: true,
            ..Self::default()
        }
    }
}

/// `\tag`, `\notag` of a display row.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) enum RowTag {
    #[default]
    Auto,
    NoTag,
    Tag(String, bool),
}

/// State of a formula being scanned (what TeX keeps in eqtb and the semantic nest).
pub(crate) struct MathState {
    /// `\fam` (−1: none).
    fam: i32,
    /// Inside `\boldsymbol`: the bold math version's families.
    bold: bool,
    /// Inside `\operatorname`: amsmath's `\newmcodes@` (`-`, `*`, `.`, `/`, `:`, `'` are text).
    opname: bool,
    /// Minimum `Eqtb::group_level()` owned by the enclosing structural math group (so a stray
    /// `\endgroup` inside math cannot pop the math group itself).
    group_floor: u32,
    /// The formula is displayed (amsmath's `\if@display`).
    pub display: bool,
    pub tag: RowTag,
    /// The row's number came from `\leqno`.
    pub leqno: bool,
    pub labels: Vec<String>,
}

impl MathState {
    pub(crate) fn new(display: bool) -> Self {
        Self {
            fam: -1,
            bold: false,
            opname: false,
            group_floor: 0,
            display,
            tag: RowTag::Auto,
            leqno: false,
            labels: Vec::new(),
        }
    }
}

/// A math list under construction, with TeX's `incompleat_noad` (§1181).
#[derive(Default)]
struct MList {
    items: Vec<MathItem>,
    frac: Option<PendingFraction>,
}

struct PendingFraction {
    /// Items before this index stay outside the fraction (a `\left` or `\middle` and what
    /// precedes it, §1185).
    start: usize,
    num: Vec<MathItem>,
    thickness: Option<Scaled>,
    left: Delimiter,
    right: Delimiter,
    span: SourceSpan,
}

impl MList {
    fn push(&mut self, it: MathItem) {
        self.items.push(it);
    }

    fn noad(&mut self, kind: NoadKind, nucleus: MathField, span: SourceSpan) {
        self.items.push(MathItem::noad(kind, nucleus, span));
    }

    /// `fin_mlist` (§1184–§1185).
    fn finish(mut self) -> Vec<MathItem> {
        if let Some(f) = self.frac.take() {
            let den = self.items.split_off(f.start.min(self.items.len()));
            let frac = Fraction {
                num: f.num,
                den,
                thickness: f.thickness,
                left: f.left,
                right: f.right,
            };
            self.items.push(MathItem::noad(
                NoadKind::Fraction(Box::new(frac)),
                MathField::Empty,
                f.span,
            ));
        }
        self.items
    }
}

/// LaTeX's math codes for the characters fontmath.ltx declares (others: class 0, family 0).
fn latex_mathcode(ch: char) -> u32 {
    match ch {
        'a'..='z' | 'A'..='Z' => 0x7100 + ch as u32,
        '0'..='9' => 0x7000 + ch as u32,
        '!' => 0x5021,
        '(' => 0x4028,
        ')' => 0x5029,
        '*' => 0x2203,
        '+' => 0x202B,
        ',' => 0x613B,
        '-' => 0x2200,
        '.' => 0x013A,
        '/' => 0x013D,
        ':' => 0x303A,
        ';' => 0x603B,
        '<' => 0x313C,
        '=' => 0x303D,
        '>' => 0x313E,
        '?' => 0x503F,
        '[' => 0x405B,
        ']' => 0x505D,
        '|' => 0x026A,
        '\'' => 0x8000,
        c if (c as u32) < 256 => c as u32,
        _ => 0x8000,
    }
}

/// LaTeX's `\delcode`s (fontmath.ltx).
fn latex_delcode(ch: char) -> Option<u32> {
    Some(match ch {
        '(' => 0x028300,
        ')' => 0x029301,
        '[' => 0x05B302,
        ']' => 0x05D303,
        '<' => 0x26830A,
        '>' => 0x26930B,
        '/' => 0x02F30E,
        '|' => 0x26A30C,
        '.' => 0,
        _ => return None,
    })
}

/// The bold math version's family for a family (`\boldsymbol`).
fn bold_fam(f: u8) -> u8 {
    match f {
        fam::RM => fam::BF,
        fam::MI => fam::BOLD_MI,
        fam::SY => fam::BOLD_SY,
        other => other,
    }
}

/// A noad's class and character from a 15-bit math code (`set_math_char`, §1155).
fn resolve_mathchar(mc: u32, st: &MathState) -> (NoadKind, MathChar) {
    let mut class = (mc >> 12) & 7;
    let mut f = ((mc >> 8) & 0xf) as u8;
    let code = (mc & 0xff) as u8;
    if class == 7 {
        if (0..16).contains(&st.fam) {
            f = st.fam as u8;
        }
        class = 0;
    }
    if st.bold {
        f = bold_fam(f);
    }
    (
        NoadKind::from_class(MathClass::from_digit(class)),
        MathChar::new(f, code),
    )
}

fn scripts_allowed(n: &Noad) -> bool {
    !matches!(
        n.kind,
        NoadKind::Left(_) | NoadKind::Right(_) | NoadKind::Middle(_)
    )
}

/// `{...}` as a noad field (§1186): one Ord noad without scripts gives its nucleus.
fn collapse_field(mut items: Vec<MathItem>) -> MathField {
    if items.len() == 1 {
        if let MathItem::Noad(n) = &items[0] {
            if n.kind == NoadKind::Ord && n.sup.is_empty() && n.sub.is_empty() {
                let Some(MathItem::Noad(n)) = items.pop() else { unreachable!() };
                return n.nucleus;
            }
        }
    }
    MathField::List(items)
}

fn char_field(f: u8, code: u8) -> MathField {
    MathField::Char(MathChar::new(f, code))
}

fn empty_ord(span: SourceSpan) -> MathItem {
    MathItem::noad(NoadKind::Ord, MathField::Empty, span)
}

/// Operator names of latex.ltx (`\mathop{\operator@font ...}`), whether they take limits in
/// display style (no `\nolimits`; amsmath's `\qopname\relax m`), and their text.
fn log_like(name: &str) -> Option<(bool, &'static str)> {
    Some(match name {
        "log" => (false, "log"),
        "lg" => (false, "lg"),
        "ln" => (false, "ln"),
        "lim" => (true, "lim"),
        "limsup" => (true, "lim\u{1}sup"),
        "liminf" => (true, "lim\u{1}inf"),
        "sin" => (false, "sin"),
        "arcsin" => (false, "arcsin"),
        "sinh" => (false, "sinh"),
        "cos" => (false, "cos"),
        "arccos" => (false, "arccos"),
        "cosh" => (false, "cosh"),
        "tan" => (false, "tan"),
        "arctan" => (false, "arctan"),
        "tanh" => (false, "tanh"),
        "cot" => (false, "cot"),
        "coth" => (false, "coth"),
        "sec" => (false, "sec"),
        "csc" => (false, "csc"),
        "max" => (true, "max"),
        "min" => (true, "min"),
        "sup" => (true, "sup"),
        "inf" => (true, "inf"),
        "arg" => (false, "arg"),
        "ker" => (false, "ker"),
        "dim" => (false, "dim"),
        "hom" => (false, "hom"),
        "det" => (true, "det"),
        "exp" => (false, "exp"),
        "Pr" => (true, "Pr"),
        "gcd" => (true, "gcd"),
        "deg" => (false, "deg"),
        "injlim" => (true, "inj\u{1}lim"),
        "projlim" => (true, "proj\u{1}lim"),
        "argmin" => (true, "arg\u{1}min"),
        "argmax" => (true, "arg\u{1}max"),
        "Tr" => (false, "Tr"),
        "tr" => (false, "tr"),
        "rank" => (false, "rank"),
        "diag" => (false, "diag"),
        "sgn" => (false, "sgn"),
        "sign" => (false, "sign"),
        "erf" => (false, "erf"),
        "erfc" => (false, "erfc"),
        "sech" => (false, "sech"),
        "csch" => (false, "csch"),
        "lcm" => (false, "lcm"),
        "Var" => (false, "Var"),
        "Cov" => (false, "Cov"),
        "curl" => (false, "curl"),
        "poly" => (false, "poly"),
        "polylog" => (false, "polylog"),
        "cond" => (false, "cond"),
        _ => return None,
    })
}

/// TeX source for math commands LaTeX and amsmath define as combinations of other commands
/// (fontmath.ltx, amsmath.sty), scanned in their place.
/// siunitx (3.4.6) symbols of the units and prefixes `si_unit_source` handles.
fn si_unit_symbol(name: &str) -> Option<&'static str> {
    Some(match name {
        "ampere" => "A",
        "candela" => "cd",
        "kelvin" => "K",
        "kilogram" => "kg",
        "gram" => "g",
        "metre" | "meter" => "m",
        "mole" => "mol",
        "second" => "s",
        "becquerel" => "Bq",
        "coulomb" => "C",
        "farad" => "F",
        "gray" => "Gy",
        "hertz" => "Hz",
        "henry" => "H",
        "joule" => "J",
        "katal" => "kat",
        "lumen" => "lm",
        "lux" => "lx",
        "newton" => "N",
        "ohm" => "\\Omega",
        "pascal" => "Pa",
        "radian" => "rad",
        "siemens" => "S",
        "sievert" => "Sv",
        "steradian" => "sr",
        "tesla" => "T",
        "volt" => "V",
        "watt" => "W",
        "weber" => "Wb",
        "day" => "d",
        "hectare" => "ha",
        "hour" => "h",
        "litre" | "liter" => "L",
        "minute" => "min",
        "tonne" => "t",
        "dalton" => "Da",
        "electronvolt" => "eV",
        "bel" => "B",
        "decibel" => "dB",
        "neper" => "Np",
        "percent" => "\\%",
        "bit" => "bit",
        "byte" => "B",
        "bar" => "bar",
        "degree" => "{}^{\\circ}",
        "celsius" | "degreeCelsius" => "{}^{\\circ}C",
        "angstrom" => "\\mathring{A}",
        "arcminute" => "{}'",
        "arcsecond" => "{}''",
        _ => return None,
    })
}

fn si_prefix_symbol(name: &str) -> Option<&'static str> {
    Some(match name {
        "yocto" => "y",
        "zepto" => "z",
        "atto" => "a",
        "femto" => "f",
        "pico" => "p",
        "nano" => "n",
        "milli" => "m",
        "centi" => "c",
        "deci" => "d",
        "deca" | "deka" => "da",
        "hecto" => "h",
        "kilo" => "k",
        "mega" => "M",
        "giga" => "G",
        "tera" => "T",
        "peta" => "P",
        "exa" => "E",
        "zetta" => "Z",
        "yotta" => "Y",
        _ => return None,
    })
}

/// A siunitx unit macro list as siunitx prints it in math, and whether the number-unit
/// `quantity-product` applies: each unit in `\mathrm` (a powered one as `\mathrm{mol}^{-1}`:
/// `\__siunitx_unit_format_power:` applies the font before the superscript), separated by
/// `inter-unit-product = \,`, with `per-mode = power`. `None` for input this does not cover
/// (literal units, µ, Å, °C, ...), which keeps the plain-text rendering.
fn si_unit_source(vm: &TexVm<'_>, toks: &[Token]) -> Option<(String, bool)> {
    let mut units: Vec<(String, i32)> = Vec::new();
    let mut prefix = String::new();
    let mut per = false;
    let mut pre_power = 1;
    let mut angle_only = true;
    for t in toks {
        match t.kind {
            TokenKind::Char { cat: CatCode::Space, .. } | TokenKind::Char { ch: '.' | '~', .. } => {}
            TokenKind::ControlSeq(id) => {
                let name = vm.interner.resolve(id);
                if let Some(p) = si_prefix_symbol(name) {
                    prefix.push_str(p);
                } else if let Some(sym) = si_unit_symbol(name) {
                    angle_only &= matches!(name, "degree" | "arcminute" | "arcsecond") && prefix.is_empty();
                    let sign = if std::mem::take(&mut per) { -1 } else { 1 };
                    units.push((format!("{}{sym}", std::mem::take(&mut prefix)), sign * pre_power));
                    pre_power = 1;
                } else {
                    match name {
                        "per" => per = true,
                        "square" => pre_power = 2,
                        "cubic" => pre_power = 3,
                        "squared" | "cubed" => {
                            let p = if name == "squared" { 2 } else { 3 };
                            let last = units.last_mut()?;
                            last.1 *= p;
                        }
                        _ => return None,
                    }
                }
            }
            _ => return None,
        }
    }
    if units.is_empty() || !prefix.is_empty() {
        return None;
    }
    let mut src = String::new();
    for (k, (sym, power)) in units.iter().enumerate() {
        if k > 0 {
            src.push_str("\\,");
        }
        src.push_str("\\mathrm{");
        src.push_str(sym);
        src.push('}');
        if *power != 1 {
            src.push_str(&format!("^{{{power}}}"));
        }
    }
    Some((src, !angle_only))
}

fn composite(name: &str, amsmath: bool) -> Option<&'static str> {
    Some(match name {
        // latex.ltx: the math branches of `\S`, `\P`, `\dag`, `\ddag`.
        "S" => "\\mathsection",
        "P" => "\\mathparagraph",
        "dag" => "{\\dagger}",
        "ddag" => "{\\ddagger}",
        "neq" | "ne" => "\\not=",
        "mapsto" => "\\mapstochar\\rightarrow",
        "longmapsto" => "\\mapstochar\\longrightarrow",
        "joinrel" => "\\mathrel{\\mkern-3mu}",
        "relbar" => "\\mathrel{\\smash-}",
        "Relbar" => "\\mathrel{=}",
        "longrightarrow" => "\\relbar\\joinrel\\rightarrow",
        "Longrightarrow" => "\\Relbar\\joinrel\\Rightarrow",
        "longleftarrow" => "\\leftarrow\\joinrel\\relbar",
        "Longleftarrow" => "\\Leftarrow\\joinrel\\Relbar",
        "longleftrightarrow" => "\\leftarrow\\joinrel\\rightarrow",
        "Longleftrightarrow" => "\\Leftarrow\\joinrel\\Rightarrow",
        "iff" => "\\;\\Longleftrightarrow\\;",
        "implies" => "\\;\\Longrightarrow\\;",
        "impliedby" => "\\;\\Longleftarrow\\;",
        "hookrightarrow" => "\\lhook\\joinrel\\rightarrow",
        "hookleftarrow" => "\\leftarrow\\joinrel\\rhook",
        "models" => "\\mathrel{|}\\joinrel\\Relbar",
        "bowtie" => "\\mathrel\\triangleright\\joinrel\\mathrel\\triangleleft",
        "doteq" => "\\mathrel{\\mathop{\\kern0pt =}\\limits^{\\textstyle.}}",
        "int" => "\\intop\\nolimits",
        "oint" => "\\ointop\\nolimits",
        "iint" => "\\intop\\mkern-6mu\\mathchoice{\\mkern-3mu}{}{}{}\\intop\\nolimits",
        "iiint" => {
            "\\intop\\mkern-6mu\\mathchoice{\\mkern-3mu}{}{}{}\\intop\\mkern-6mu\\mathchoice{\\mkern-3mu}{}{}{}\\intop\\nolimits"
        }
        "hbar" => "{\\mathchar'26\\mkern-9muh}",
        "surd" => "{\\mathchar\"1270}",
        "colon" if amsmath => {
            "\\nobreak\\mskip2mu\\mathpunct{}\\nonscript\\mkern-\\thinmuskip{:}\\mskip6mu plus1mu\\relax"
        }
        "mathellipsis" => "\\mathinner{\\ldotp\\ldotp\\ldotp}",
        // mathtools.
        "vcentcolon" => "\\mathrel{\\mathop\\mathchar\"303A}",
        "dblcolon" => "\\vcentcolon\\mathrel{\\mkern-.9mu}\\vcentcolon",
        "coloneqq" | "colonequals" => "\\vcentcolon\\mathrel{\\mkern-1.2mu}=",
        "Coloneqq" => "\\dblcolon\\mathrel{\\mkern-1.2mu}=",
        "coloneq" => "\\vcentcolon\\mathrel{\\mkern-1.2mu}\\mathrel{-}",
        "eqqcolon" | "equalscolon" => "=\\mathrel{\\mkern-1.2mu}\\vcentcolon",
        "eqcolon" => "\\mathrel{-}\\mathrel{\\mkern-1.2mu}\\vcentcolon",
        "dotsb" | "dotsm" | "dotsi" if !amsmath => "\\cdots",
        // latexsym / amsfonts / amssymb aliases
        "Box" => "\\square",
        "Diamond" => "\\lozenge",
        "leadsto" => "\\rightsquigarrow",
        "lhd" => "\\mathbin{\\mathchar\"0443}",
        "rhd" => "\\mathbin{\\mathchar\"0442}",
        "unlhd" => "\\mathbin{\\mathchar\"0445}",
        "unrhd" => "\\mathbin{\\mathchar\"0444}",
        "Join" => "\\mathrel{\\mathchar\"056F\\mkern-13.8mu\\mathchar\"056E}",
        "checkmark" => "{\\mathchar\"0458}",
        "yen" => "{\\mathchar\"0455}",
        "circledR" => "{\\mathchar\"0472}",
        "maltese" => "{\\mathchar\"047A}",
        "lbrack" => "[",
        "rbrack" => "]",
        "llbracket" => "[\\mkern-2.5mu[",
        "rrbracket" => "]\\mkern-2.5mu]",
        "llangle" => "\\langle\\mkern-3mu\\langle",
        "rrangle" => "\\rangle\\mkern-3mu\\rangle",
        "mapsfrom" => "\\leftarrow\\mkern-3mu\\mapstochar",
        "longmapsfrom" => "\\longleftarrow\\mkern-3mu\\mapstochar",
        "Mapsto" => "\\mapstochar\\Rightarrow",
        "dashrightarrow" | "dasharrow" => "\\mathrel{-\\mkern-3mu\\rightarrow}",
        "dashleftarrow" => "\\mathrel{\\leftarrow\\mkern-3mu-}",
        "iiiint" => "\\iint\\mkern-6mu\\iint",
        "idotsint" => "\\intop\\cdots\\intop\\nolimits",
        "ointclockwise" | "varointclockwise" | "ointctrclockwise" | "fint" => "\\oint",
        "bigtimes" => "\\mathop{\\mathchar\"0202}",
        "openone" => "{\\mathrm{1}}",
        "dif" => "\\mathrm{d}",
        "la" => "\\lesssim",
        "ga" => "\\gtrsim",
        "sun" => "\\odot",
        "earth" => "\\oplus",
        "degr" | "arcdeg" => "{}^{\\circ}",
        "arcmin" => "{}'",
        "arcsec" => "{}''",
        "Perp" | "bigperp" | "indep" => "\\perp\\mkern-9mu\\perp",
        "restriction" => "\\upharpoonright",
        "given" => "\\mid",
        "varprojlim" | "varinjlim" => "\\lim",
        "reals" | "RR" => "\\mathbb{R}",
        "squared" => "{}^{2}",
        "cubed" => "{}^{3}",
        "mleftright" => "",
        // upgreek upright/slanted Greek fallbacks
        "upalpha" => "\\alpha",
        "upbeta" => "\\beta",
        "upgamma" => "\\gamma",
        "updelta" => "\\delta",
        "upepsilon" => "\\epsilon",
        "upvarepsilon" => "\\varepsilon",
        "upzeta" => "\\zeta",
        "upeta" => "\\eta",
        "uptheta" => "\\theta",
        "upvartheta" => "\\vartheta",
        "upiota" => "\\iota",
        "upkappa" => "\\kappa",
        "uplambda" => "\\lambda",
        "upmu" => "\\mu",
        "upnu" => "\\nu",
        "upxi" => "\\xi",
        "uppi" => "\\pi",
        "upvarpi" => "\\varpi",
        "uprho" => "\\rho",
        "upvarrho" => "\\varrho",
        "upsigma" => "\\sigma",
        "upvarsigma" => "\\varsigma",
        "uptau" => "\\tau",
        "upupsilon" => "\\upsilon",
        "upphi" => "\\phi",
        "upvarphi" => "\\varphi",
        "upchi" => "\\chi",
        "uppsi" => "\\psi",
        "upomega" => "\\omega",
        "Upgamma" => "\\Gamma",
        "Updelta" => "\\Delta",
        "Uptheta" => "\\Theta",
        "Uplambda" => "\\Lambda",
        "Upxi" => "\\Xi",
        "Uppi" => "\\Pi",
        "Upsigma" => "\\Sigma",
        "Upupsilon" => "\\Upsilon",
        "Upphi" => "\\Phi",
        "Uppsi" => "\\Psi",
        "Upomega" => "\\Omega",
        _ => return None,
    })
}

impl<'a> TexVm<'a> {
    /// Which math packages the document loaded (`MATH_PKG_*` bits).
    fn math_packages(&self) -> i32 {
        self.eqtb.count(CountReg::MATH_PACKAGES)
    }

    /// The parameters a formula started now is typeset with.
    pub(crate) fn math_env(&self) -> Box<MathEnv> {
        let mut env = MathEnv::default();
        let pkgs = self.math_packages();
        env.amsmath = pkgs & MATH_PKG_AMSMATH != 0;
        env.ams_cmex = pkgs & MATH_PKG_AMSFONTS != 0;
        let mut format_fams = false;
        for (f, row) in env.fam_slots.iter_mut().enumerate() {
            for (tier, slot) in row.iter_mut().enumerate() {
                *slot = self.eqtb.math_fam_font(tier, f);
                format_fams |= *slot != 0;
            }
        }
        env.sizes = if env.fam_slots[0][0] != 0 {
            [0, 1, 2].map(|t| {
                let s = env.fam_slots[0][t];
                if s != 0 {
                    self.fonts.slot_font_key(s).size_sp
                } else {
                    Scaled::from_pt_int(10)
                }
            })
        } else {
            latex_math_sizes(self.eqtb.font().size_sp)
        };
        let thin = self.eqtb.muskip(MuskipReg::THIN_MUSKIP);
        let med = self.eqtb.muskip(MuskipReg::MED_MUSKIP);
        let thick = self.eqtb.muskip(MuskipReg::THICK_MUSKIP);
        let params_set = thin != GlueSpec::ZERO
            || med != GlueSpec::ZERO
            || thick != GlueSpec::ZERO
            || self.eqtb.dimen(DimenReg::SCRIPT_SPACE) != Scaled::ZERO;
        if params_set || format_fams {
            env.thin_mu_skip = thin;
            env.med_mu_skip = med;
            env.thick_mu_skip = thick;
            env.script_space = self.eqtb.dimen(DimenReg::SCRIPT_SPACE);
            env.null_delimiter_space = self.eqtb.dimen(DimenReg::NULL_DELIMITER_SPACE);
            env.delimiter_shortfall = self.eqtb.dimen(DimenReg::DELIMITER_SHORTFALL);
            env.delimiter_factor = self.eqtb.count(CountReg::DELIMITER_FACTOR);
            env.bin_op_penalty = self.eqtb.count(CountReg::BINOP_PENALTY);
            env.rel_penalty = self.eqtb.count(CountReg::REL_PENALTY);
        }
        env.math_surround = self.eqtb.dimen(DimenReg::MATH_SURROUND);
        Box::new(env)
    }

    /// LaTeX's math parameters (fontmath.ltx, latex.ltx), set when a class is loaded.
    pub(crate) fn init_latex_math_parameters(&mut self) {
        let mu = |w: i32, st: i32, sh: i32| {
            GlueSpec::new(Scaled(w << 16), Scaled(st << 16), Scaled(sh << 16))
        };
        self.eqtb.set_muskip(MuskipReg::THIN_MUSKIP, mu(3, 0, 0), true);
        self.eqtb.set_muskip(MuskipReg::MED_MUSKIP, mu(4, 2, 4), true);
        self.eqtb.set_muskip(MuskipReg::THICK_MUSKIP, mu(5, 5, 0), true);
        self.eqtb.set_dimen(DimenReg::SCRIPT_SPACE, Scaled::from_pt_f64(0.5), true);
        self.eqtb.set_dimen(DimenReg::NULL_DELIMITER_SPACE, Scaled::from_pt_f64(1.2), true);
        self.eqtb.set_dimen(DimenReg::DELIMITER_SHORTFALL, Scaled::from_pt_int(5), true);
        self.eqtb.set_count(CountReg::DELIMITER_FACTOR, 901, true);
        self.eqtb.set_count(CountReg::BINOP_PENALTY, 700, true);
        self.eqtb.set_count(CountReg::REL_PENALTY, 500, true);
        self.eqtb.set_count(CountReg::PREDISPLAY_PENALTY, 10_000, true);
        self.eqtb.set_count(CountReg::DISPLAY_WIDOW_PENALTY, 50, true);
    }

    /// LaTeX's display skips for the class size (size10.clo, size11.clo, size12.clo
    /// `\normalsize`).
    pub(crate) fn set_latex_display_skips(&mut self, class_pt: i32) {
        self.set_latex_display_skips_scoped(class_pt, false);
    }

    pub(crate) fn set_latex_display_skips_scoped(&mut self, class_pt: i32, global: bool) {
        let pt = Scaled::from_pt_f64;
        let cls_kind = self.eqtb.count(crate::vm::latex::classes::LAYOUT_CLASS_REG) & 0xFF;
        let (above, short_above, short_below) = if cls_kind == 1 {
            // IEEEtran.cls: \abovedisplayskip 1.5ex plus {3..6}pt minus {1..4}pt
            let ex = self.fonts.ex_height(self.eqtb.font());
            let ex_1_5 = Scaled::from_sp((ex.sp() * 3) / 2);
            let (st, sh) = match class_pt {
                9 => (pt(3.0), pt(1.0)),
                11 => (pt(5.0), pt(3.0)),
                12 => (pt(6.0), pt(4.0)),
                _ => (pt(4.0), pt(2.0)),
            };
            let ab = GlueSpec::new(ex_1_5, st, sh);
            (
                ab,
                GlueSpec::new(Scaled::ZERO, st, Scaled::ZERO),
                ab,
            )
        } else {
            match class_pt {
                11 => (
                    GlueSpec::new(pt(11.0), pt(3.0), pt(6.0)),
                    GlueSpec::new(Scaled::ZERO, pt(3.0), Scaled::ZERO),
                    GlueSpec::new(pt(6.5), pt(3.5), pt(3.0)),
                ),
                12 => (
                    GlueSpec::new(pt(12.0), pt(3.0), pt(7.0)),
                    GlueSpec::new(Scaled::ZERO, pt(3.0), Scaled::ZERO),
                    GlueSpec::new(pt(6.5), pt(3.5), pt(3.0)),
                ),
                _ => (
                    GlueSpec::new(pt(10.0), pt(2.0), pt(5.0)),
                    GlueSpec::new(Scaled::ZERO, pt(3.0), Scaled::ZERO),
                    GlueSpec::new(pt(6.0), pt(3.0), pt(3.0)),
                ),
            }
        };
        self.eqtb.set_skip(SkipReg::ABOVE_DISPLAY_SKIP, above, global);
        self.eqtb.set_skip(SkipReg::BELOW_DISPLAY_SKIP, above, global);
        self.eqtb.set_skip(SkipReg::ABOVE_DISPLAY_SHORT_SKIP, short_above, global);
        self.eqtb.set_skip(SkipReg::BELOW_DISPLAY_SHORT_SKIP, short_below, global);
    }

    /// The math code of a character: the format's or document's `\mathcode` if it differs
    /// from INITEX's default, else LaTeX's (fontmath.ltx).
    fn math_code_of(&self, ch: char) -> u32 {
        let c = ch as u32;
        if c > 255 {
            return 0x8000;
        }
        let eq = self.eqtb.code(CodeTable::MathCode, c as usize) as u32;
        let initex = if ch.is_ascii_alphabetic() {
            0x7100 + c
        } else if ch.is_ascii_digit() {
            0x7000 + c
        } else {
            c
        };
        if eq != initex {
            eq
        } else {
            latex_mathcode(ch)
        }
    }

    /// Open an `Eqtb` save-stack group for a math list (`math_shift_group`, `math_group`,
    /// `math_left_group`, alignment cell), checking both `MAX_GROUP_LEVEL` and native stack.
    fn enter_math_group(&mut self) -> bool {
        if !self.enter_math_nesting() {
            return false;
        }
        self.guard.math_depth -= 1;
        if !self.eqtb.begin_group() {
            self.overflow(
                "grouping levels",
                ferritex_core::eqtb::MAX_GROUP_LEVEL as usize + 1,
            );
            return false;
        }
        true
    }

    /// Pop one math save-stack group, restoring `Eqtb` and re-inserting any `\aftergroup` tokens.
    fn leave_math_group(&mut self) {
        let (_, after_toks) = self.eqtb.end_group_with_aftergroup();
        if !after_toks.is_empty() {
            self.push_tokens(after_toks);
        }
    }

    /// Unwind `Eqtb` groups back to `base_level` (cleaning up both the math structural group and
    /// any unclosed `\begingroup` opened inside it).
    fn unwind_math_groups(&mut self, base_level: u32) {
        while self.eqtb.group_level() > base_level {
            self.leave_math_group();
        }
    }

    /// `$...$`, `\(...\)` or `\ensuremath`: a formula in text style.
    pub(crate) fn scan_inline_formula(&mut self, end: MathEnd) -> MathFormula {
        let env = self.math_env();
        let prev = self.in_math;
        self.in_math = true;
        let mut st = MathState::new(false);
        let mut l = MList::default();
        let base_level = self.eqtb.group_level();
        if self.enter_math_group() {
            st.group_floor = self.eqtb.group_level();
            self.scan_math_into(&mut l, &end, &mut st);
            self.unwind_math_groups(base_level);
        }
        self.in_math = prev;
        MathFormula {
            list: l.finish(),
            env,
        }
    }

    /// A math command met in horizontal mode (a `\mathchardef` symbol, a physics command):
    /// TeX would complain "Missing $ inserted"; the layer typesets it as a formula of its own.
    pub(crate) fn math_command_as_formula(&mut self, cs: CsId, span: SourceSpan) -> MathFormula {
        let env = self.math_env();
        let prev = self.in_math;
        self.in_math = true;
        let mut st = MathState::new(false);
        let mut l = MList::default();
        let base_level = self.eqtb.group_level();
        if self.enter_math_group() {
            st.group_floor = self.eqtb.group_level();
            let tok = Token::new(TokenKind::ControlSeq(cs), span);
            let _ = self.math_control_sequence(cs, tok, &mut l, &MathEnd::default(), &mut st);
            self.unwind_math_groups(base_level);
        }
        self.in_math = prev;
        MathFormula {
            list: l.finish(),
            env,
        }
    }

    /// A display: `$$...$$`, `\[...\]`, `equation` (one row) or an amsmath alignment
    /// (rows split at `\\`, cells at `&`). Rows get equation numbers when `numbered`.
    pub(crate) fn scan_display(
        &mut self,
        end: MathEnd,
        kind: DisplayKind,
        numbered: bool,
    ) -> (Vec<DisplayRow>, Box<MathEnv>) {
        let env = self.math_env();
        let prev = self.in_math;
        self.in_math = true;
        let mut rows = Vec::new();
        let multi = kind != DisplayKind::Single;
        let end = MathEnd {
            align: multi,
            ..end
        };
        let base_level = self.eqtb.group_level();
        if self.enter_math_group() {
            let mut cells: Vec<Vec<MathItem>> = Vec::new();
            let mut st = MathState::new(true);
            st.group_floor = self.eqtb.group_level();
            loop {
                let mut l = MList::default();
                let stop = if multi {
                    let cell_base = self.eqtb.group_level();
                    if self.enter_math_group() {
                        let prev_floor = st.group_floor;
                        st.group_floor = self.eqtb.group_level();
                        let (fam, bold, opname) = (st.fam, st.bold, st.opname);
                        let s = self.scan_math_into(&mut l, &end, &mut st);
                        (st.fam, st.bold, st.opname) = (fam, bold, opname);
                        st.group_floor = prev_floor;
                        self.unwind_math_groups(cell_base);
                        s
                    } else {
                        MathStop::Eof
                    }
                } else {
                    self.scan_math_into(&mut l, &end, &mut st)
                };
                cells.push(l.finish());
                if stop == MathStop::Amp {
                    continue;
                }
                let row_end = stop != MathStop::Cr;
                let empty_last = row_end
                    && !rows.is_empty()
                    && cells.iter().all(|c| c.is_empty())
                    && st.tag == RowTag::Auto
                    && st.labels.is_empty();
                if !empty_last {
                    // `multline` has one number, on its last row.
                    let numbered_row = numbered && (kind != DisplayKind::Multline || row_end);
                    let tag_left = std::mem::take(&mut st.leqno);
                    let tag = self.display_row_tag(numbered_row, &mut st);
                    rows.push(DisplayRow {
                        cells: std::mem::take(&mut cells),
                        tag,
                        tag_left,
                    });
                }
                cells.clear();
                st.tag = RowTag::Auto;
                st.labels.clear();
                if row_end {
                    break;
                }
            }
            self.unwind_math_groups(base_level);
        }
        self.in_math = prev;
        (rows, env)
    }

    /// The equation number of a finished display row, defining its labels.
    fn display_row_tag(&mut self, numbered: bool, st: &mut MathState) -> Option<String> {
        let tag = match std::mem::take(&mut st.tag) {
            RowTag::NoTag => None,
            RowTag::Tag(t, star) => {
                self.last_ref_value = t.clone();
                Some(if star { t } else { format!("({t})") })
            }
            RowTag::Auto if numbered => {
                let n = self.eqtb.count(CountReg::EQUATION_NO) + 1;
                self.eqtb.set_count(CountReg::EQUATION_NO, n, true);
                let s = self.format_equation_number(n);
                self.last_ref_value = s.clone();
                self.last_ref_kind = String::from("Equation");
                Some(format!("({s})"))
            }
            RowTag::Auto => None,
        };
        let value = self.last_ref_value.clone();
        let page = self.eqtb.count(CountReg::PAGE_NO).max(1);
        for key in st.labels.drain(..) {
            self.labels.insert(key.clone(), value.clone());
            self.label_kinds.insert(key.clone(), String::from("Equation"));
            self.label_pages.insert(key, page);
        }
        tag
    }

    /// Scan math material into `l` until one of `end`'s stoppers.
    fn scan_math_into(&mut self, l: &mut MList, end: &MathEnd, st: &mut MathState) -> MathStop {
        loop {
            let Some(tok) = self.next_expanded_token() else {
                return MathStop::Eof;
            };
            let span = tok.span;
            match tok.kind {
                TokenKind::Char { ch, cat } => match cat {
                    CatCode::MathShift => {
                        if end.shift {
                            if end.double {
                                if let Some(t2) = self.next_raw_token() {
                                    if !matches!(
                                        t2.kind,
                                        TokenKind::Char {
                                            cat: CatCode::MathShift,
                                            ..
                                        }
                                    ) {
                                        self.back_input(t2);
                                    }
                                }
                            }
                            return MathStop::Shift;
                        }
                        if end.brace || end.right {
                            // "Missing } inserted": let the formula end here.
                            self.back_input(tok);
                            return MathStop::Eof;
                        }
                    }
                    CatCode::BeginGroup => {
                        let item = self.scan_math_group_noad(st, span);
                        l.push(item);
                    }
                    CatCode::EndGroup => {
                        if end.brace {
                            return MathStop::Brace;
                        }
                        if end.right {
                            self.back_input(tok);
                            return MathStop::Eof;
                        }
                    }
                    CatCode::Superscript | CatCode::Subscript => {
                        self.math_script(l, cat == CatCode::Superscript, st, span);
                    }
                    CatCode::AlignTab => {
                        if end.align {
                            return MathStop::Amp;
                        }
                    }
                    CatCode::Letter | CatCode::Other => self.math_char_token(ch, l, st, span),
                    _ => {}
                },
                TokenKind::ControlSeq(id) => {
                    if let Some(stop) = self.math_control_sequence(id, tok, l, end, st) {
                        return stop;
                    }
                }
                TokenKind::ParamSlot(_) => {}
            }
        }
    }

    /// A math group `{...}` (the `{` has been read): its items, with `Eqtb` and `\fam` restored after.
    fn scan_math_group(&mut self, st: &mut MathState) -> Vec<MathItem> {
        let base_level = self.eqtb.group_level();
        if !self.enter_math_group() {
            return Vec::new();
        }
        let prev_floor = st.group_floor;
        st.group_floor = self.eqtb.group_level();
        let (fam, bold, opname) = (st.fam, st.bold, st.opname);
        let mut l = MList::default();
        self.scan_math_into(&mut l, &MathEnd::group(), st);
        st.fam = fam;
        st.bold = bold;
        st.opname = opname;
        st.group_floor = prev_floor;
        self.unwind_math_groups(base_level);
        l.finish()
    }

    /// `{...}` in a math list: an Ord noad (§1186: a lone Ord gives its nucleus, a lone
    /// accent replaces the Ord).
    fn scan_math_group_noad(&mut self, st: &mut MathState, span: SourceSpan) -> MathItem {
        let mut items = self.scan_math_group(st);
        if items.len() == 1 {
            if let MathItem::Noad(n) = &items[0] {
                let collapses = (n.kind == NoadKind::Ord && n.sup.is_empty() && n.sub.is_empty())
                    || matches!(n.kind, NoadKind::Accent(_));
                if collapses {
                    return items.pop().unwrap_or_else(|| empty_ord(span));
                }
            }
        }
        MathItem::noad(NoadKind::Ord, MathField::List(items), span)
    }

    /// `scan_math` (§1151): the contents of a noad field.
    fn scan_math_field(&mut self, st: &mut MathState) -> MathField {
        loop {
            let Some(tok) = self.next_expanded_token() else {
                return MathField::Empty;
            };
            match tok.kind {
                TokenKind::Char {
                    cat: CatCode::Space,
                    ..
                } => continue,
                TokenKind::Char {
                    cat: CatCode::BeginGroup,
                    ..
                } => {
                    let items = self.scan_math_group(st);
                    return collapse_field(items);
                }
                TokenKind::Char {
                    ch,
                    cat: CatCode::Letter | CatCode::Other,
                } => {
                    let mut l = MList::default();
                    self.math_char_token(ch, &mut l, st, tok.span);
                    return collapse_field(l.finish());
                }
                TokenKind::ControlSeq(id) => {
                    if self.interner.resolve(id) == "relax" {
                        continue;
                    }
                    let mut l = MList::default();
                    if let Some(stop) =
                        self.math_control_sequence(id, tok, &mut l, &MathEnd::default(), st)
                    {
                        let _ = stop;
                    }
                    let items = l.finish();
                    if items.len() == 1 {
                        if let MathItem::Noad(n) = &items[0] {
                            if n.sup.is_empty() && n.sub.is_empty() {
                                if let MathField::Char(c) = n.nucleus {
                                    // A math character's class does not matter in a field.
                                    return MathField::Char(c);
                                }
                            }
                        }
                    }
                    return collapse_field(items);
                }
                _ => {
                    self.back_input(tok);
                    return MathField::Empty;
                }
            }
        }
    }

    /// A letter or other character in math mode (§1151, §1155).
    fn math_char_token(&mut self, ch: char, l: &mut MList, st: &mut MathState, span: SourceSpan) {
        if st.opname {
            // amsmath `\newmcodes@`.
            let code = match ch {
                '\'' => Some(0x27),
                '*' => Some(0x2A),
                '.' => Some(0x613A),
                '-' => Some(0x2D),
                '/' => Some(0x2F),
                ':' => Some(0x603A),
                _ => None,
            };
            if let Some(mc) = code {
                let (kind, c) = resolve_mathchar(mc, st);
                l.noad(kind, MathField::Char(c), span);
                return;
            }
        }
        let mc = self.math_code_of(ch);
        if mc == 0x8000 {
            if ch == '\'' {
                self.math_prime(l, st, span);
            }
            return;
        }
        let (kind, c) = resolve_mathchar(mc, st);
        l.noad(kind, MathField::Char(c), span);
    }

    /// LaTeX's math prime (`\active@math@prime`, `\prim@s`): `'`s become a superscript of
    /// `\prime`s, taking a following `^` argument along.
    fn math_prime(&mut self, l: &mut MList, st: &mut MathState, span: SourceSpan) {
        let prime = MathItem::ord_char(MathChar::new(fam::SY, 0x30), span);
        let mut items = vec![prime.clone()];
        loop {
            let Some(t) = self.next_raw_token() else { break };
            match t.kind {
                TokenKind::Char { ch: '\'', .. } => {
                    items.push(prime.clone());
                    continue;
                }
                TokenKind::Char {
                    cat: CatCode::Superscript,
                    ..
                } => {
                    match self.scan_math_field(st) {
                        MathField::List(more) => items.extend(more),
                        MathField::Empty => {}
                        f => items.push(MathItem::noad(NoadKind::Ord, f, span)),
                    }
                    break;
                }
                _ => {
                    self.back_input(t);
                    break;
                }
            }
        }
        self.attach_script(l, true, collapse_field(items), span);
    }

    /// `sub_sup` (§1176): put a script on the last noad, or on a new empty Ord.
    fn attach_script(&mut self, l: &mut MList, sup: bool, field: MathField, span: SourceSpan) {
        let reuse = match l.items.last() {
            Some(MathItem::Noad(n)) if scripts_allowed(n) => {
                let f = if sup { &n.sup } else { &n.sub };
                if !f.is_empty() {
                    self.report(
                        Severity::Error,
                        span,
                        if sup { "Double superscript" } else { "Double subscript" },
                    );
                    false
                } else {
                    true
                }
            }
            _ => false,
        };
        if !reuse {
            l.push(empty_ord(span));
        }
        if let Some(MathItem::Noad(n)) = l.items.last_mut() {
            if sup {
                n.sup = field;
            } else {
                n.sub = field;
            }
        }
    }

    fn math_script(&mut self, l: &mut MList, sup: bool, st: &mut MathState, span: SourceSpan) {
        let field = self.scan_math_field(st);
        self.attach_script(l, sup, field, span);
    }

    /// A delimiter after `\left`, `\right`, `\big` & co. (`scan_delimiter`, §1160).
    fn scan_math_delimiter(&mut self) -> Delimiter {
        loop {
            let Some(tok) = self.next_expanded_token() else {
                return Delimiter::NULL;
            };
            match tok.kind {
                TokenKind::Char {
                    cat: CatCode::Space,
                    ..
                } => continue,
                TokenKind::Char { ch, .. } => {
                    let dc = self.eqtb.code(CodeTable::DelCode, (ch as u32).min(255) as usize);
                    if (ch as u32) < 256 && dc >= 0 && !(dc == 0 && ch != '.') {
                        return Delimiter::from_code(dc as u32);
                    }
                    if let Some(d) = latex_delcode(ch) {
                        return Delimiter::from_code(d);
                    }
                    self.report(Severity::Error, tok.span, "Missing delimiter (. inserted)");
                    self.back_input(tok);
                    return Delimiter::NULL;
                }
                TokenKind::ControlSeq(id) => {
                    // If `id` was `\let`-aliased to a registered primitive (e.g. `\let\euclnorm\norm`),
        // resolve the primitive's canonical name so math dispatch handles it directly rather
        // than falling through to `dispatch_primitive` -> `math_command_as_formula` recursion.
        let raw_name = self.interner.resolve(id).to_string();
        let name = match self.eqtb.cs(id) {
            CsBinding::Primitive(p) => super::prim_name(p)
                .map(str::to_string)
                .unwrap_or_else(|| raw_name.clone()),
            _ => raw_name.clone(),
        };
                    if name == "relax" {
                        continue;
                    }
                    if name == "delimiter" {
                        let v = self.read_integer();
                        return Delimiter::from_code((v & 0xFF_FFFF) as u32);
                    }
                    if name == "slash" {
                        if let Some(d) = latex_delcode('/') {
                            return Delimiter::from_code(d);
                        }
                    }
                    let n = match name.as_str() {
                        "{" => "lbrace",
                        "}" => "rbrace",
                        "|" => "Vert",
                        "llangle" => "langle",
                        "rrangle" => "rangle",
                        "llbracket" => "lbrack",
                        "rrbracket" => "rbrack",
                        other => other,
                    };
                    if let Some(d) = lookup(MATH_DELIMITERS, n) {
                        return Delimiter::from_code(d & 0xFF_FFFF);
                    }
                    if let CsBinding::MathCharDef(mc) = self.eqtb.cs(id) {
                        // plain's `\delimiter`-less symbols: use the small character.
                        let mc = mc as u32;
                        return Delimiter {
                            small: MathChar::new(((mc >> 8) & 0xf) as u8, (mc & 0xff) as u8),
                            large: MathChar::default(),
                        };
                    }
                    self.report(Severity::Error, tok.span, "Missing delimiter (. inserted)");
                    self.back_input(tok);
                    return Delimiter::NULL;
                }
                _ => return Delimiter::NULL,
            }
        }
    }

    /// `\left`: the list up to the matching `\right`, as an Inner noad (§1191).
    fn math_left(&mut self, d: Delimiter, st: &mut MathState, span: SourceSpan) -> MathItem {
        let base_level = self.eqtb.group_level();
        if !self.enter_math_group() {
            return empty_ord(span);
        }
        let prev_floor = st.group_floor;
        st.group_floor = self.eqtb.group_level();
        let (f, bold, opname) = (st.fam, st.bold, st.opname);
        let mut l = MList::default();
        l.noad(NoadKind::Left(d), MathField::Empty, span);
        let end = MathEnd {
            right: true,
            ..MathEnd::default()
        };
        let stop = self.scan_math_into(&mut l, &end, st);
        st.fam = f;
        st.bold = bold;
        st.opname = opname;
        st.group_floor = prev_floor;
        self.unwind_math_groups(base_level);
        let (rd, rspan) = match stop {
            MathStop::Right(rd, rs) => (rd, rs),
            _ => {
                self.report(Severity::Error, span, "Missing \\right. inserted");
                (Delimiter::NULL, span)
            }
        };
        let mut items = l.finish();
        items.push(MathItem::noad(NoadKind::Right(rd), MathField::Empty, rspan));
        MathItem::noad(NoadKind::Inner, MathField::List(items), span)
    }

    /// A noad of class `kind` whose nucleus is scanned (`math_comp`, §1158).
    fn math_comp(&mut self, kind: NoadKind, l: &mut MList, st: &mut MathState, span: SourceSpan) {
        let f = self.scan_math_field(st);
        l.noad(kind, f, span);
    }

    /// A braced argument scanned as math with family `f` (`\mathrm`, `\mathbb`, ...): an Ord
    /// noad from the group (LaTeX's `\use@mathgroup` makes a math group).
    fn math_alphabet(&mut self, f: i32, l: &mut MList, st: &mut MathState, span: SourceSpan) {
        let saved = st.fam;
        st.fam = f;
        let field = self.scan_math_field(st);
        st.fam = saved;
        let item = match field {
            MathField::List(items) => MathItem::noad(NoadKind::Ord, MathField::List(items), span),
            other => MathItem::noad(NoadKind::Ord, other, span),
        };
        l.push(item);
    }

    fn rewrite_blackboard_field(&mut self, cmd_name: &str, field: &mut MathField) {
        match field {
            MathField::Char(mc) if mc.fam == fam::AMSB => {
                let ch = mc.code as char;
                if cmd_name == "mathds" && (ch == '1' || ch.is_ascii_uppercase()) {
                    if self.vfs.read_tfm("dsrom10").is_some() {
                        let fk = self
                            .fonts
                            .shared_font("dsrom10", self.eqtb.font().size_sp, self.vfs);
                        *field = MathField::Text(Box::new(MathText {
                            text: ch.to_string(),
                            font: fk,
                            scales_with_style: true,
                        }));
                    } else if ch == '1' {
                        *mc = MathChar::new(fam::BF, b'1');
                    }
                } else if ch.is_ascii_uppercase() && cmd_name != "bbold" {
                    // Keep `fam::AMSB` (`msbm10` uppercase blackboard bold A..Z).
                } else if ch == '1' && cmd_name != "bbold" && self.vfs.read_tfm("dsrom10").is_some() {
                    let fk = self
                        .fonts
                        .shared_font("dsrom10", self.eqtb.font().size_sp, self.vfs);
                    *field = MathField::Text(Box::new(MathText {
                        text: String::from("1"),
                        font: fk,
                        scales_with_style: true,
                    }));
                } else if (ch.is_ascii_digit() || ch.is_ascii_alphabetic())
                    && self.vfs.read_tfm("bbold10").is_some()
                {
                    let fk = self
                        .fonts
                        .shared_font("bbold10", self.eqtb.font().size_sp, self.vfs);
                    *field = MathField::Text(Box::new(MathText {
                        text: ch.to_string(),
                        font: fk,
                        scales_with_style: true,
                    }));
                } else if ch == 'k' {
                    *mc = MathChar::new(fam::AMSB, 0x7C);
                } else if !ch.is_ascii_uppercase() {
                    *mc = MathChar::new(fam::BF, mc.code);
                }
            }
            MathField::List(items) => {
                for it in items {
                    if let MathItem::Noad(noad) = it {
                        self.rewrite_blackboard_field(cmd_name, &mut noad.nucleus);
                    }
                }
            }
            _ => {}
        }
    }

    fn math_alphabet_blackboard(
        &mut self,
        cmd_name: &str,
        l: &mut MList,
        st: &mut MathState,
        span: SourceSpan,
    ) {
        let saved = st.fam;
        st.fam = fam::AMSB as i32;
        let mut field = self.scan_math_field(st);
        st.fam = saved;
        self.rewrite_blackboard_field(cmd_name, &mut field);
        let item = match field {
            MathField::List(items) => MathItem::noad(NoadKind::Ord, MathField::List(items), span),
            other => MathItem::noad(NoadKind::Ord, other, span),
        };
        l.push(item);
    }

    /// Characters of an operator name in the roman family (`\operator@font`), spaces ignored,
    /// `\u{1}` standing for `\,`.
    fn opname_items(text: &str, span: SourceSpan) -> Vec<MathItem> {
        let mut v = Vec::with_capacity(text.len());
        for ch in text.chars() {
            match ch {
                ' ' => {}
                '\u{1}' => v.push(MathItem::Glue {
                    spec: MathEnv::default().thin_mu_skip,
                    kind: MathGlueKind::Mu,
                }),
                c if (c as u32) < 128 => v.push(MathItem::ord_char(MathChar::new(fam::RM, c as u8), span)),
                _ => {}
            }
        }
        v
    }

    /// `\mathop{\operator@font <text>}` with amsmath's `\kern\z@` in front.
    fn push_operator(&mut self, text: &str, limits: Limits, l: &mut MList, span: SourceSpan) {
        let mut items = Vec::with_capacity(text.len() + 1);
        if self.math_packages() & MATH_PKG_AMSMATH != 0 {
            items.push(MathItem::Kern {
                width: Scaled::ZERO,
                mu: false,
            });
        }
        items.extend(Self::opname_items(text, span));
        l.noad(NoadKind::Op(limits), collapse_field(items), span);
    }

    /// Consume optional `to <dimen>` or `spread <dimen>` before `\hbox`/`\vbox`/`\vtop` in math.
    fn consume_optional_box_spec(&mut self) {
        if self.try_consume_keyword("to") || self.try_consume_keyword("spread") {
            let _ = self.read_stream_dimen();
        }
    }

    /// Read a balanced `{...}` (or single non-space token) without expanding inside `{...}`.
    fn read_raw_box_or_word_tokens(&mut self) -> Vec<Token> {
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

    /// Text in math (`\text`, `\mbox`, `\hbox`, ...) in the current text font, or in `style` of
    /// it. Runs inside its own `Eqtb` group in horizontal mode (`in_math = false`), so font/size
    /// declarations (`\tiny`, `\bf`, `\fontsize`, ...) take effect on the text box and never leak
    /// out into the surrounding formula or paragraph.
    fn math_text_item(&mut self, scales: bool, style: Option<FontStyle>, span: SourceSpan) -> MathItem {
        let raw_toks = self.read_raw_box_or_word_tokens();
        let base_level = self.eqtb.group_level();
        if !self.enter_math_group() {
            return empty_ord(span);
        }
        let prev_math = self.in_math;
        let prev_hmode = self.in_hmode_hint;
        self.in_math = false;
        self.in_hmode_hint = true;

        let initial_font = self.eqtb.font();
        if let Some(s) = style {
            self.eqtb
                .set_font(FontKey::styled(s, initial_font.size_sp), false);
        }
        let outer_math_sizes = latex_math_sizes(initial_font.size_sp);

        let outer_stack = std::mem::take(&mut self.input_stack);
        let outer_input_tokens = std::mem::replace(&mut self.guard.input_tokens, 0);
        self.push_tokens(raw_toks);

        let mut segments: Vec<MathItem> = Vec::new();
        let mut buf = String::new();
        let mut size_explicit = false;
        let mut group_stack: Vec<bool> = Vec::new();

        let flush_buf = |buf: &mut String,
                         font: FontKey,
                         size_explicit: bool,
                         segments: &mut Vec<MathItem>| {
            if buf.is_empty() {
                return;
            }
            let text = std::mem::take(buf);
            segments.push(MathItem::noad(
                NoadKind::Ord,
                MathField::Text(Box::new(MathText {
                    text,
                    font,
                    scales_with_style: scales && !size_explicit,
                })),
                span,
            ));
        };

        while let Some(tok) = self.next_expanded_token() {
            if self.dont_expand {
                continue;
            }
            match tok.kind {
                TokenKind::Char { ch, cat } => match cat {
                    CatCode::BeginGroup => {
                        flush_buf(&mut buf, self.eqtb.font(), size_explicit, &mut segments);
                        group_stack.push(size_explicit);
                        let _ = self.enter_math_group();
                    }
                    CatCode::EndGroup => {
                        flush_buf(&mut buf, self.eqtb.font(), size_explicit, &mut segments);
                        if let Some(prev_exp) = group_stack.pop() {
                            size_explicit = prev_exp;
                            if self.eqtb.group_level() > base_level + 1 {
                                self.leave_math_group();
                            }
                        }
                    }
                    CatCode::MathShift => {
                        flush_buf(&mut buf, self.eqtb.font(), size_explicit, &mut segments);
                        let mut double = false;
                        if let Some(t2) = self.next_raw_token() {
                            if matches!(
                                t2.kind,
                                TokenKind::Char {
                                    cat: CatCode::MathShift,
                                    ..
                                }
                            ) {
                                double = true;
                            } else {
                                self.back_input(t2);
                            }
                        }
                        let formula = self.scan_inline_formula(MathEnd {
                            shift: true,
                            double,
                            ..Default::default()
                        });
                        if !formula.list.is_empty() {
                            let mut inner = Vec::with_capacity(formula.list.len() + 1);
                            if size_explicit {
                                let cur_sz = self.eqtb.font().size_sp;
                                let mstyle = if cur_sz <= outer_math_sizes[2] {
                                    MathStyleCmd::ScriptScript
                                } else if cur_sz <= outer_math_sizes[1] {
                                    MathStyleCmd::Script
                                } else {
                                    MathStyleCmd::Text
                                };
                                inner.push(MathItem::Style(mstyle));
                            } else if !scales {
                                inner.push(MathItem::Style(MathStyleCmd::Text));
                            }
                            inner.extend(formula.list);
                            segments.push(MathItem::noad(
                                NoadKind::Ord,
                                MathField::List(inner),
                                tok.span,
                            ));
                        }
                    }
                    CatCode::Space => buf.push(' '),
                    CatCode::Active if ch == '~' => buf.push(' '),
                    _ => buf.push(ch),
                },
                TokenKind::ControlSeq(id) => {
                    let raw_name = self.interner.resolve(id).to_string();
                    let binding = self.eqtb.cs(id);
                    let prim_opt = match binding {
                        CsBinding::Primitive(p) => PrimId::from_u16(p),
                        _ => None,
                    };
                    match raw_name.as_str() {
                        "'" | "`" | "\"" | "^" | "~" | "=" | "H" | "v" | "u" | "c" | "."
                        | "d" | "b" | "k" | "r" | "t"
                            if matches!(prim_opt, Some(PrimId::LatexAccent) | None) =>
                        {
                            let base = self.read_braced_or_word_text();
                            let base_ch = base.chars().next().unwrap_or(' ');
                            buf.push(apply_latex_accent(&raw_name, base_ch));
                            continue;
                        }
                        "hspace" => {
                            flush_buf(&mut buf, self.eqtb.font(), size_explicit, &mut segments);
                            let _ = self.consume_optional_star();
                            let arg = self.read_braced_or_word_text();
                            let g = self.parse_glue_from_str(&arg);
                            segments.push(MathItem::Glue {
                                spec: g,
                                kind: MathGlueKind::Normal,
                            });
                            continue;
                        }
                        _ => {}
                    }
                    match binding {
                        CsBinding::FontDef(slot) => {
                            flush_buf(&mut buf, self.eqtb.font(), size_explicit, &mut segments);
                            let global = self.take_global_flag();
                            let fk = self.fonts.slot_font_key(slot);
                            self.eqtb.set_font(fk, global);
                            self.flush_after_assignment();
                            size_explicit = true;
                        }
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
                        CsBinding::Primitive(p) => match PrimId::from_u16(p) {
                            Some(
                                prim @ (PrimId::SizeTiny
                                | PrimId::SizeScript
                                | PrimId::SizeFootnote
                                | PrimId::SizeSmall
                                | PrimId::SizeNormal
                                | PrimId::SizeLarge1
                                | PrimId::SizeLarge2
                                | PrimId::SizeLarge3
                                | PrimId::SizeHuge1
                                | PrimId::SizeHuge2),
                            ) => {
                                flush_buf(&mut buf, self.eqtb.font(), size_explicit, &mut segments);
                                let _ = self.dispatch_primitive(prim, id, tok.span);
                                size_explicit = true;
                            }
                            Some(
                                prim @ (PrimId::SwitchBf
                                | PrimId::SwitchIt
                                | PrimId::SwitchTt
                                | PrimId::SwitchRm
                                | PrimId::TextBf
                                | PrimId::TextIt
                                | PrimId::Emph
                                | PrimId::TextTt
                                | PrimId::TextRm
                                | PrimId::TextColor
                                | PrimId::Color
                                | PrimId::TextWrapPass
                                | PrimId::TextSc
                                | PrimId::NfssFontCmd
                                | PrimId::Wave3FontTextCmd),
                            ) => {
                                flush_buf(&mut buf, self.eqtb.font(), size_explicit, &mut segments);
                                let prev_sz = self.eqtb.font().size_sp;
                                if let Some(StomachCommand::Char { ch, .. }) =
                                    self.dispatch_primitive(prim, id, tok.span)
                                {
                                    buf.push(ch);
                                }
                                if self.eqtb.font().size_sp != prev_sz {
                                    size_explicit = true;
                                }
                            }
                            Some(PrimId::BeginGroup) => {
                                flush_buf(&mut buf, self.eqtb.font(), size_explicit, &mut segments);
                                group_stack.push(size_explicit);
                                let _ = self.enter_math_group();
                            }
                            Some(PrimId::EndGroup | PrimId::DeferredEndGroup) => {
                                flush_buf(&mut buf, self.eqtb.font(), size_explicit, &mut segments);
                                if let Some(prev_exp) = group_stack.pop() {
                                    size_explicit = prev_exp;
                                    if self.eqtb.group_level() > base_level + 1 {
                                        self.leave_math_group();
                                    }
                                }
                            }
                            Some(PrimId::MaybeItalicCorrection) => {}
                            Some(PrimId::Hskip) => {
                                flush_buf(&mut buf, self.eqtb.font(), size_explicit, &mut segments);
                                let g = self.read_stream_glue();
                                segments.push(MathItem::Glue {
                                    spec: g,
                                    kind: MathGlueKind::Normal,
                                });
                            }
                            Some(PrimId::Kern) => {
                                flush_buf(&mut buf, self.eqtb.font(), size_explicit, &mut segments);
                                let w = self.read_stream_dimen();
                                segments.push(MathItem::Kern {
                                    width: w,
                                    mu: false,
                                });
                            }
                            Some(PrimId::OpenInlineMath) => {
                                flush_buf(&mut buf, self.eqtb.font(), size_explicit, &mut segments);
                                let formula = self.scan_inline_formula(MathEnd {
                                    paren: true,
                                    ..Default::default()
                                });
                                if !formula.list.is_empty() {
                                    segments.push(MathItem::noad(
                                        NoadKind::Ord,
                                        MathField::List(formula.list),
                                        tok.span,
                                    ));
                                }
                            }
                            Some(PrimId::Hbox | PrimId::Vbox | PrimId::Vtop | PrimId::Vcenter) => {
                                flush_buf(&mut buf, self.eqtb.font(), size_explicit, &mut segments);
                                self.consume_optional_box_spec();
                                let item = self.math_text_item(false, None, tok.span);
                                segments.push(item);
                            }
                            Some(
                                prim @ (PrimId::SetBox
                                | PrimId::Raise
                                | PrimId::Lower
                                | PrimId::MoveLeft
                                | PrimId::MoveRight
                                | PrimId::Shipout),
                            ) => {
                                flush_buf(&mut buf, self.eqtb.font(), size_explicit, &mut segments);
                                let mut sub = MList::default();
                                let mut sub_st = MathState::new(false);
                                sub_st.group_floor = self.eqtb.group_level();
                                self.math_box_primitive(prim, &mut sub, &mut sub_st, tok.span);
                                segments.extend(sub.finish());
                            }
                            Some(
                                PrimId::OpenDisplayMath
                                | PrimId::MathOnly
                                | PrimId::PhysicsMathMacro
                                | PrimId::NativeMathCmd
                                | PrimId::SiNum
                                | PrimId::SiUnit
                                | PrimId::SiQty,
                            ) => {
                                let plain = self.tokens_to_plain_text(&[tok]);
                                buf.push_str(&plain);
                            }
                            Some(prim) => {
                                let plain = self.tokens_to_plain_text(&[tok]);
                                if !plain.is_empty() {
                                    buf.push_str(&plain);
                                } else if let Some(StomachCommand::Char { ch, .. }) =
                                    self.dispatch_primitive(prim, id, tok.span)
                                {
                                    buf.push(ch);
                                }
                            }
                            None => {}
                        },
                        _ => {
                            let plain = self.tokens_to_plain_text(&[tok]);
                            buf.push_str(&plain);
                        }
                    }
                }
                TokenKind::ParamSlot(_) => {}
            }
        }

        let final_font = self.eqtb.font();
        flush_buf(&mut buf, final_font, size_explicit, &mut segments);

        // Unwind any unclosed inner groups before restoring `outer_stack`, then pop the box's
        // own group so `\aftergroup` on the box itself lands in `outer_stack`.
        while self.eqtb.group_level() > base_level + 1 {
            let _ = self.eqtb.end_group();
        }
        while self.pop_frame().is_some() {}
        if self.guard.stop.is_none() {
            self.input_stack = outer_stack;
            self.guard.input_tokens = outer_input_tokens;
        }
        self.in_math = prev_math;
        self.in_hmode_hint = prev_hmode;
        self.unwind_math_groups(base_level);

        match segments.len() {
            0 => MathItem::noad(
                NoadKind::Ord,
                MathField::Text(Box::new(MathText {
                    text: String::new(),
                    font: final_font,
                    scales_with_style: scales && !size_explicit,
                })),
                span,
            ),
            1 => segments.pop().unwrap(),
            _ => MathItem::noad(NoadKind::Ord, MathField::List(segments), span),
        }
    }

    /// Handle box-opening primitives (`\setbox`, `\hbox`, `\vbox`, `\vtop`, `\raise`, `\lower`,
    /// `\moveleft`, `\moveright`, `\shipout`) inside math mode without pushing an unclosed
    /// `OpenBox` onto `self.box_nest`.
    fn math_box_primitive(
        &mut self,
        prim: PrimId,
        l: &mut MList,
        st: &mut MathState,
        span: SourceSpan,
    ) {
        match prim {
            PrimId::Hbox | PrimId::Vbox | PrimId::Vtop => {
                self.consume_optional_box_spec();
                let item = self.math_text_item(false, None, span);
                l.push(item);
            }
            PrimId::Vcenter => {
                self.consume_optional_box_spec();
                self.math_comp(NoadKind::VCenter, l, st, span);
            }
            PrimId::Raise | PrimId::Lower | PrimId::MoveLeft | PrimId::MoveRight => {
                let _amount = self.read_stream_dimen();
                let pname = match prim {
                    PrimId::Raise => "raise",
                    PrimId::Lower => "lower",
                    PrimId::MoveLeft => "moveleft",
                    _ => "moveright",
                };
                self.approximate(span, format!("math: \\{pname} shift dropped"));
                while let Some(tok) = self.next_expanded_token() {
                    match tok.kind {
                        TokenKind::Char {
                            cat: CatCode::Space,
                            ..
                        } => continue,
                        TokenKind::ControlSeq(cid) => match self.eqtb.cs(cid) {
                            CsBinding::Primitive(p) => match PrimId::from_u16(p) {
                                Some(PrimId::Relax) => continue,
                                Some(PrimId::Hbox | PrimId::Vbox | PrimId::Vtop) => {
                                    self.consume_optional_box_spec();
                                    let item = self.math_text_item(false, None, tok.span);
                                    l.push(item);
                                    break;
                                }
                                Some(PrimId::Vcenter) => {
                                    self.consume_optional_box_spec();
                                    self.math_comp(NoadKind::VCenter, l, st, tok.span);
                                    break;
                                }
                                Some(PrimId::BoxUse | PrimId::CopyBox) => {
                                    let idx = self.scan_register_num();
                                    if let Some(b) = self.eqtb.box_reg(idx).cloned() {
                                        if PrimId::from_u16(p) == Some(PrimId::BoxUse) {
                                            self.eqtb.replace_box_reg_in_place(idx, None);
                                        }
                                        l.push(self.text_item_from(b.plain_text.clone(), tok.span));
                                    }
                                    break;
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
            }
            PrimId::SetBox | PrimId::Shipout => {
                let (global, reg_opt) = if prim == PrimId::SetBox {
                    let g = self.take_global_flag();
                    let idx = self.scan_register_num();
                    self.consume_optional_equals();
                    (g, Some(idx))
                } else {
                    (false, None)
                };
                while let Some(tok) = self.next_expanded_token() {
                    match tok.kind {
                        TokenKind::Char {
                            cat: CatCode::Space,
                            ..
                        } => continue,
                        TokenKind::ControlSeq(cid) => match self.eqtb.cs(cid) {
                            CsBinding::Primitive(p) => match PrimId::from_u16(p) {
                                Some(PrimId::Relax) => continue,
                                Some(
                                    bprim @ (PrimId::Hbox
                                    | PrimId::Vbox
                                    | PrimId::Vtop
                                    | PrimId::Vcenter),
                                ) => {
                                    self.consume_optional_box_spec();
                                    let raw = self.read_raw_box_or_word_tokens();
                                    let plain = self.tokens_to_plain_text(&raw);
                                    if let Some(idx) = reg_opt {
                                        let data = BoxRegData {
                                            is_vbox: bprim != PrimId::Hbox,
                                            width: Scaled::ZERO,
                                            height: Scaled::ZERO,
                                            depth: Scaled::ZERO,
                                            tokens: raw,
                                            plain_text: plain,
                                            material: None,
                                        };
                                        self.eqtb.set_box_reg(idx, Some(Arc::new(data)), global);
                                        self.flush_after_assignment();
                                    }
                                    break;
                                }
                                Some(PrimId::BoxUse | PrimId::CopyBox) => {
                                    let src_idx = self.scan_register_num();
                                    let data = self.eqtb.box_reg(src_idx).cloned();
                                    if PrimId::from_u16(p) == Some(PrimId::BoxUse) {
                                        self.eqtb.replace_box_reg_in_place(src_idx, None);
                                    }
                                    if let Some(idx) = reg_opt {
                                        self.eqtb.set_box_reg(idx, data, global);
                                        self.flush_after_assignment();
                                    }
                                    break;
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
            }
            _ => {}
        }
    }

    /// `\begin{...}` of an environment inside a formula.
    fn math_environment(&mut self, env: &str, l: &mut MList, st: &mut MathState, span: SourceSpan) {
        let pb = |c: &str| lookup(MATH_DELIMITERS, c).map_or(Delimiter::NULL, |d| Delimiter::from_code(d & 0xFF_FFFF));
        let paren = Delimiter::from_code(0x028300);
        let rparen = Delimiter::from_code(0x029301);
        let (kind, cols, left, right, trim) = match env {
            "matrix" => (ArrayKind::Array, Vec::new(), None, None, true),
            "pmatrix" => (ArrayKind::Array, Vec::new(), Some(paren), Some(rparen), true),
            "bmatrix" => (
                ArrayKind::Array,
                Vec::new(),
                Some(Delimiter::from_code(0x05B302)),
                Some(Delimiter::from_code(0x05D303)),
                true,
            ),
            "Bmatrix" => (ArrayKind::Array, Vec::new(), Some(pb("lbrace")), Some(pb("rbrace")), true),
            "vmatrix" => (ArrayKind::Array, Vec::new(), Some(pb("vert")), Some(pb("vert")), true),
            "Vmatrix" => (ArrayKind::Array, Vec::new(), Some(pb("Vert")), Some(pb("Vert")), true),
            "smallmatrix" => (ArrayKind::SmallMatrix, Vec::new(), None, None, false),
            "cases" | "dcases" | "rcases" | "drcases" => (
                ArrayKind::Cases,
                Vec::new(),
                if env.contains("rcases") { Some(Delimiter::NULL) } else { Some(pb("lbrace")) },
                if env.contains("rcases") { Some(pb("rbrace")) } else { Some(Delimiter::NULL) },
                false,
            ),
            "tikzcd" => {
                let _ = self.try_read_bracket_tokens();
                (ArrayKind::Array, Vec::new(), None, None, true)
            }
            "aligned" | "alignedat" | "gathered" | "split" => {
                let _ = self.try_read_bracket_tokens();
                if env == "alignedat" {
                    let _ = self.read_braced_or_word_text();
                }
                (ArrayKind::Aligned, Vec::new(), None, None, false)
            }
            "array" | "subarray" => {
                let _ = self.try_read_bracket_tokens();
                let spec = self.read_braced_or_word_text();
                let expanded_spec = Self::expand_repeat_col_spec(&spec);
                let cols: Vec<u8> = expanded_spec
                    .bytes()
                    .filter(|b| matches!(b, b'l' | b'c' | b'r'))
                    .collect();
                if expanded_spec.contains('|') {
                    self.approximate(span, "math array: vertical rules dropped");
                }
                if expanded_spec.contains(['@', '!', 'p', 'm', 'b', '>', '<']) {
                    self.approximate(span, "math array: column spec beyond l/c/r ignored");
                }
                if env == "subarray" {
                    (ArrayKind::Substack, cols, None, None, false)
                } else {
                    (ArrayKind::Array, cols, None, None, false)
                }
            }
            _ => (ArrayKind::Array, Vec::new(), None, None, false),
        };
        let rows = self.scan_math_rows(Some(env.to_string()), st);
        let mut arr = self.new_math_array(kind, rows, cols, trim);
        if env == "gathered" {
            arr.cols = vec![b'c'];
            arr.kind = ArrayKind::Aligned;
        }
        if kind == ArrayKind::Cases {
            arr.stretch_permille = 1200;
        }
        let gathered = env == "gathered";
        let array_noad = MathItem::noad(NoadKind::Ord, MathField::Array(Box::new(arr)), span);
        if matches!(kind, ArrayKind::Aligned | ArrayKind::SmallMatrix) {
            // amsmath's `\null` in front of `\vcenter`, with `\,` for `gathered` and
            // `smallmatrix` (`aligned`'s `\alignedspace@left` adds it only after a negative
            // skip, option `alignedleftspaceyesifneg`).
            l.noad(NoadKind::Ord, MathField::List(Vec::new()), span);
            if gathered || kind == ArrayKind::SmallMatrix {
                l.push(MathItem::Glue {
                    spec: MathEnv::default().thin_mu_skip,
                    kind: MathGlueKind::Mu,
                });
            }
        }
        match (left, right) {
            (Some(ld), Some(rd)) => {
                let items = vec![
                    MathItem::noad(NoadKind::Left(ld), MathField::Empty, span),
                    array_noad,
                    MathItem::noad(NoadKind::Right(rd), MathField::Empty, span),
                ];
                l.noad(NoadKind::Inner, MathField::List(items), span);
            }
            _ => l.push(array_noad),
        }
        if kind == ArrayKind::SmallMatrix {
            l.push(MathItem::Glue {
                spec: MathEnv::default().thin_mu_skip,
                kind: MathGlueKind::Mu,
            });
        }
    }

    fn new_math_array(
        &mut self,
        kind: ArrayKind,
        rows: Vec<Vec<Vec<MathItem>>>,
        cols: Vec<u8>,
        trim_outer: bool,
    ) -> MathArray {
        let font = self.eqtb.font();
        MathArray {
            kind,
            rows,
            cols,
            trim_outer,
            baselineskip: self.eqtb.skip(SkipReg::BASELINESKIP).width,
            stretch_permille: 1000,
            col_sep: Scaled::from_pt_int(5),
            quad: self.fonts.em_quad(font),
        }
    }

    /// Rows and cells of an alignment inside a formula, up to `\end{env}` (or `}` for
    /// `\substack`).
    fn scan_math_rows(&mut self, env: Option<String>, st: &mut MathState) -> Vec<Vec<Vec<MathItem>>> {
        let base_level = self.eqtb.group_level();
        if !self.enter_math_group() {
            return Vec::new();
        }
        let outer_floor = st.group_floor;
        st.group_floor = self.eqtb.group_level();
        let brace = env.is_none();
        let end = MathEnd {
            align: true,
            brace,
            env,
            ..MathEnd::default()
        };
        let mut rows: Vec<Vec<Vec<MathItem>>> = Vec::new();
        let mut cells: Vec<Vec<MathItem>> = Vec::new();
        let (f, bold, opname) = (st.fam, st.bold, st.opname);
        loop {
            let mut l = MList::default();
            let cell_base = self.eqtb.group_level();
            let stop = if self.enter_math_group() {
                let prev_floor = st.group_floor;
                st.group_floor = self.eqtb.group_level();
                let s = self.scan_math_into(&mut l, &end, st);
                (st.fam, st.bold, st.opname) = (f, bold, opname);
                st.group_floor = prev_floor;
                self.unwind_math_groups(cell_base);
                s
            } else {
                MathStop::Eof
            };
            cells.push(l.finish());
            match stop {
                MathStop::Amp => continue,
                MathStop::Cr => rows.push(std::mem::take(&mut cells)),
                _ => {
                    if !(cells.len() == 1 && cells[0].is_empty() && !rows.is_empty()) {
                        rows.push(std::mem::take(&mut cells));
                    }
                    break;
                }
            }
        }
        (st.fam, st.bold, st.opname) = (f, bold, opname);
        st.group_floor = outer_floor;
        self.unwind_math_groups(base_level);
        rows
    }

    /// `\\` in an alignment: consume `*` and apply positive `[<dimen>]` row depth strut.
    fn scan_cr_extra_space(&mut self, l: &mut MList, span: SourceSpan) {
        let _ = self.consume_optional_star();
        if let Some(opt_toks) = self.try_read_bracket_tokens() {
            let exp = self.expand_token_vec(opt_toks);
            let s = self.tokens_to_serialized_tex(&exp);
            let extra = self.parse_dimen_from_str(&s);
            if extra > Scaled::ZERO {
                let bs = self.eqtb.skip(SkipReg::BASELINESKIP).width;
                let dp_base = if bs.sp() > 0 {
                    Scaled::from_sp(((bs.sp() as i64) * 3 / 10) as i32)
                } else {
                    Scaled::from_pt_f64(3.6)
                };
                l.noad(
                    NoadKind::Ord,
                    MathField::Strut {
                        width: Scaled::ZERO,
                        height: Scaled::ZERO,
                        depth: dp_base + extra,
                    },
                    span,
                );
            } else if extra < Scaled::ZERO {
                self.approximate(span, "math alignment: extra row space \\\\[...] dropped");
            }
        }
    }

    /// amsmath's `\dots` (`\mdots@`): `\cdots` before a binary operator or relation,
    /// `\ldots` otherwise, with a thin space before a closing delimiter or the formula's end.
    fn ams_dots(&mut self, kind: &str, l: &mut MList, st: &mut MathState, span: SourceSpan) {
        let next = self.next_raw_token();
        let (is_bin, is_punct, closes) = match next.map(|t| t.kind) {
            Some(TokenKind::Char { ch, cat }) => (
                matches!(ch, '+' | '=' | '<' | '>' | '-' | '*' | ':'),
                matches!(ch, ',' | ';' | '.'),
                ch == ')' || ch == ']' || cat == CatCode::MathShift,
            ),
            Some(TokenKind::ControlSeq(id)) => {
                let n = self.interner.resolve(id).to_string();
                let class = match self.eqtb.cs(id) {
                    CsBinding::MathCharDef(mc) => Some((mc >> 12) & 7),
                    _ => lookup(MATH_SYMBOLS, &n)
                        .or_else(|| lookup(AMS_MATH_SYMBOLS, &n))
                        .map(|mc| (mc >> 12) & 7),
                };
                let dotsb_macro = matches!(
                    n.as_str(),
                    "not" | "neq" | "ne" | "iff" | "implies" | "impliedby" | "longrightarrow"
                        | "Longrightarrow" | "longleftarrow" | "Longleftarrow" | "mapsto"
                        | "longmapsto" | "hookrightarrow" | "hookleftarrow"
                        | "longleftrightarrow" | "Longleftrightarrow" | "doteq"
                );
                (
                    dotsb_macro || matches!(class, Some(2) | Some(3)),
                    false,
                    matches!(
                        n.as_str(),
                        "rbrack" | "}" | "rbrace" | "rangle" | "rceil" | "rfloor" | "rgroup"
                            | "rmoustache" | "right" | "bigr" | "biggr" | "Bigr" | "Biggr" | ")" | "]"
                    ),
                )
            }
            _ => (false, false, true),
        };
        if let Some(t) = next {
            self.back_input(t);
        }
        let thin = MathItem::Glue {
            spec: MathEnv::default().thin_mu_skip,
            kind: MathGlueKind::Mu,
        };
        let dot = |code: u16| MathChar::new(((code >> 8) & 0xf) as u8, (code & 0xff) as u8);
        let ldotp = dot(0x013A);
        let cdotp = dot(0x0201);
        let inner = |c: MathChar| {
            let items = vec![
                MathItem::noad(NoadKind::Punct, MathField::Char(c), span),
                MathItem::noad(NoadKind::Punct, MathField::Char(c), span),
                MathItem::noad(NoadKind::Punct, MathField::Char(c), span),
            ];
            MathItem::noad(NoadKind::Inner, MathField::List(items), span)
        };
        let _ = st;
        match kind {
            // `\cdots` (`\extrap@\@cdots`).
            "cdots" | "dotsb" | "dotsm" => {
                l.push(inner(cdotp));
                if is_punct || closes {
                    l.push(thin);
                }
            }
            "dotsi" => {
                l.push(MathItem::Glue {
                    spec: negate_mu(MathEnv::default().thin_mu_skip),
                    kind: MathGlueKind::Mu,
                });
                l.push(inner(cdotp));
            }
            "dotsc" => {
                l.push(inner(ldotp));
                if is_punct || closes {
                    l.push(thin);
                }
            }
            "dotso" | "ldots" => {
                l.push(inner(ldotp));
                if closes || (kind == "dotso" && is_punct) {
                    l.push(thin);
                }
            }
            _ => {
                // `\dots`.
                if is_bin {
                    l.push(inner(cdotp));
                    if closes {
                        l.push(thin);
                    }
                } else {
                    l.push(inner(ldotp));
                    if closes {
                        l.push(thin);
                    }
                }
            }
        }
    }

    /// A control sequence in math mode. Returns a stop when it ends the list being scanned.
    fn math_control_sequence(
        &mut self,
        id: CsId,
        tok: Token,
        l: &mut MList,
        end: &MathEnd,
        st: &mut MathState,
    ) -> Option<MathStop> {
        let span = tok.span;
        match self.eqtb.cs(id) {
            CsBinding::MathCharDef(mc) => {
                let (kind, c) = resolve_mathchar(mc as u32, st);
                l.noad(kind, MathField::Char(c), span);
                return None;
            }
            CsBinding::CharDef(c) => {
                let mc = self.math_code_of(((c & 0xff) as u8) as char);
                if mc != 0x8000 {
                    let (kind, c) = resolve_mathchar(mc, st);
                    l.noad(kind, MathField::Char(c), span);
                }
                return None;
            }
            CsBinding::FontDef(slot) => {
                let global = self.take_global_flag();
                let fk = self.fonts.slot_font_key(slot);
                self.eqtb.set_font(fk, global);
                self.flush_after_assignment();
                return None;
            }
            _ => {}
        }
        // If `id` was `\let`-aliased to a registered primitive (e.g. `\let\euclnorm\norm`),
        // resolve the primitive's canonical name so math dispatch handles it directly rather
        // than falling through to `dispatch_primitive` -> `math_command_as_formula` recursion.
        let raw_name = self.interner.resolve(id).to_string();
        let name = match self.eqtb.cs(id) {
            CsBinding::Primitive(p) => super::prim_name(p)
                .map(str::to_string)
                .unwrap_or_else(|| raw_name.clone()),
            _ => raw_name.clone(),
        };
        let ams = self.math_packages() & MATH_PKG_AMSMATH != 0;
        let amsfonts = self.math_packages() & MATH_PKG_AMSFONTS != 0;
        let mu_glue = |g: GlueSpec| MathItem::Glue {
            spec: g,
            kind: MathGlueKind::Mu,
        };
        match name.as_str() {
            // ---- stoppers ----
            ")" if end.paren => return Some(MathStop::CloseParen),
            "]" if end.bracket => return Some(MathStop::CloseBracket),
            "\\" | "cr" | "crcr" | "newline" if end.align => {
                if name == "\\" {
                    self.scan_cr_extra_space(l, span);
                }
                return Some(MathStop::Cr);
            }
            "\\" | "cr" | "crcr" | "newline" => {
                if name == "\\" {
                    self.scan_cr_extra_space(l, span);
                }
            }
            "endaligned" | "endgathered" | "endlgathered" | "endrgathered" | "endsplit" => {
                if end
                    .env
                    .as_deref()
                    .map_or(false, |e| format!("end{e}") == name)
                {
                    return Some(MathStop::EndEnv);
                }
            }
            "endequation"
            | "endgather"
            | "endalign"
            | "endmultline"
            | "endflalign"
            | "endeqnarray" => {
                if end.env.is_some() {
                    return Some(MathStop::EndEnv);
                }
            }
            "end" => {
                let env = self.read_braced_or_word_text();
                let env = env.trim();
                if end.env.as_deref() == Some(env) {
                    return Some(MathStop::EndEnv);
                }
                if end.brace || end.right || end.env.is_some() {
                    // Not ours: unwind to the list it belongs to.
                    let mut toks = vec![tok];
                    toks.push(Token::new(
                        TokenKind::Char {
                            ch: '{',
                            cat: CatCode::BeginGroup,
                        },
                        span,
                    ));
                    toks.extend(Self::str_to_tokens(env, span));
                    toks.push(Token::new(
                        TokenKind::Char {
                            ch: '}',
                            cat: CatCode::EndGroup,
                        },
                        span,
                    ));
                    self.push_tokens(toks);
                    return Some(MathStop::Eof);
                }
            }
            "right" | "mright" => {
                let d = self.scan_math_delimiter();
                if end.right {
                    return Some(MathStop::Right(d, span));
                }
                self.report(Severity::Error, span, "Extra \\right.");
            }
            "middle" => {
                let d = self.scan_math_delimiter();
                if end.right {
                    // e-TeX: a right noad of subtype middle inside the left group; a
                    // fraction started before it ends there (delim_ptr, §1185).
                    if let Some(f) = l.frac.take() {
                        let den = l.items.split_off(f.start.min(l.items.len()));
                        let frac = Fraction {
                            num: f.num,
                            den,
                            thickness: f.thickness,
                            left: f.left,
                            right: f.right,
                        };
                        l.noad(NoadKind::Fraction(Box::new(frac)), MathField::Empty, f.span);
                    }
                    l.noad(NoadKind::Middle(d), MathField::Empty, span);
                } else {
                    self.report(Severity::Error, span, "Extra \\middle.");
                }
            }
            "left" | "mleft" => {
                let d = self.scan_math_delimiter();
                let item = self.math_left(d, st, span);
                l.push(item);
            }
            // ---- TeX's math primitives ----
            "mathchar" => {
                let v = self.read_integer();
                if (0..0x8000).contains(&v) {
                    let (kind, c) = resolve_mathchar(v as u32, st);
                    l.noad(kind, MathField::Char(c), span);
                }
            }
            "delimiter" => {
                let v = self.read_integer().max(0) as u32;
                let (kind, c) = resolve_mathchar((v >> 12) & 0x7fff, st);
                l.noad(kind, MathField::Char(c), span);
            }
            "mathaccent" => {
                let v = self.read_integer().max(0) as u32;
                let (_, c) = resolve_mathchar(v & 0x7fff, st);
                self.math_comp(NoadKind::Accent(c), l, st, span);
            }
            "radical" => {
                let v = self.read_integer().max(0) as u32;
                self.math_comp(NoadKind::Radical(Delimiter::from_code(v & 0xFF_FFFF)), l, st, span);
            }
            "sqrtsign" => {
                self.math_comp(NoadKind::Radical(Delimiter::from_code(0x270370)), l, st, span);
            }
            "sqrt" => {
                match self.try_read_bracket_tokens() {
                    Some(toks) if !toks.is_empty() => {
                        // latex.ltx `\root#1\of`: `\mkern5mu\raise.6\dimen@\copy\rootbox
                        // \mkern-10mu\box\z@`, the index in scriptscript style.
                        let index = self.scan_tokens_as_group(toks, st);
                        let rad = self.scan_math_field(st);
                        let radical = vec![MathItem::noad(
                            NoadKind::Radical(Delimiter::from_code(0x270370)),
                            rad,
                            span,
                        )];
                        l.noad(NoadKind::Ord, MathField::Root(Box::new((index, radical))), span);
                    }
                    _ => {
                        self.math_comp(NoadKind::Radical(Delimiter::from_code(0x270370)), l, st, span);
                    }
                }
            }
            "over"
            | "@@over"
            | "atop"
            | "@@atop"
            | "above"
            | "@@above"
            | "overwithdelims"
            | "@@overwithdelims"
            | "atopwithdelims"
            | "@@atopwithdelims"
            | "abovewithdelims"
            | "@@abovewithdelims" => {
                let (left, right) = if name.ends_with("withdelims") {
                    (self.scan_math_delimiter(), self.scan_math_delimiter())
                } else {
                    (Delimiter::NULL, Delimiter::NULL)
                };
                let thickness = match name.trim_start_matches('@') {
                    "atop" | "atopwithdelims" => Some(Scaled::ZERO),
                    "above" | "abovewithdelims" => Some(self.read_stream_dimen()),
                    _ => None,
                };
                if l.frac.is_some() {
                    self.report(Severity::Error, span, "Ambiguous; you need another { and }");
                } else {
                    // The numerator starts after the last \left or \middle (delim_ptr).
                    let start = l
                        .items
                        .iter()
                        .rposition(|it| {
                            matches!(
                                it,
                                MathItem::Noad(Noad {
                                    kind: NoadKind::Left(_) | NoadKind::Middle(_),
                                    ..
                                })
                            )
                        })
                        .map_or(0, |i| i + 1);
                    let num = l.items.split_off(start);
                    l.frac = Some(PendingFraction {
                        start,
                        num,
                        thickness,
                        left,
                        right,
                        span,
                    });
                }
            }
            "displaystyle" => l.push(MathItem::Style(MathStyleCmd::Display)),
            "textstyle" => l.push(MathItem::Style(MathStyleCmd::Text)),
            "scriptstyle" => l.push(MathItem::Style(MathStyleCmd::Script)),
            "scriptscriptstyle" => l.push(MathItem::Style(MathStyleCmd::ScriptScript)),
            "mathchoice" => {
                let mut lists: [Vec<MathItem>; 4] = Default::default();
                for slot in lists.iter_mut() {
                    *slot = match self.scan_math_field(st) {
                        MathField::List(v) => v,
                        MathField::Empty => Vec::new(),
                        f => vec![MathItem::noad(NoadKind::Ord, f, span)],
                    };
                }
                l.push(MathItem::Choice(Box::new(lists)));
            }
            "limits" | "nolimits" | "displaylimits" => {
                let lim = match name.as_str() {
                    "limits" => Limits::Limits,
                    "nolimits" => Limits::NoLimits,
                    _ => Limits::Normal,
                };
                match l.items.last_mut() {
                    Some(MathItem::Noad(Noad {
                        kind: NoadKind::Op(x),
                        ..
                    })) => *x = lim,
                    _ => self.report(
                        Severity::Error,
                        span,
                        "Limit controls must follow a math operator",
                    ),
                }
            }
            "mathord" => self.math_comp(NoadKind::Ord, l, st, span),
            "mathop" => self.math_comp(NoadKind::Op(Limits::Normal), l, st, span),
            "mathbin" => self.math_comp(NoadKind::Bin, l, st, span),
            "mathrel" => self.math_comp(NoadKind::Rel, l, st, span),
            "mathopen" => self.math_comp(NoadKind::Open, l, st, span),
            "mathclose" => self.math_comp(NoadKind::Close, l, st, span),
            "mathpunct" => self.math_comp(NoadKind::Punct, l, st, span),
            "mathinner" => self.math_comp(NoadKind::Inner, l, st, span),
            "underline" => self.math_comp(NoadKind::Under, l, st, span),
            "overline" => self.math_comp(NoadKind::Over, l, st, span),
            "vcenter" => self.math_comp(NoadKind::VCenter, l, st, span),
            "mskip" => {
                let g = self.scan_glue(Level::Mu);
                l.push(mu_glue(g));
            }
            "mkern" => {
                let (w, _) = self.scan_dimen(true, false, None);
                l.push(MathItem::Kern {
                    width: Scaled(w),
                    mu: true,
                });
            }
            "hskip" => {
                let g = self.read_stream_glue();
                l.push(MathItem::Glue {
                    spec: g,
                    kind: MathGlueKind::Normal,
                });
            }
            "kern" => {
                let w = self.read_stream_dimen();
                l.push(MathItem::Kern { width: w, mu: false });
            }
            "hspace" => {
                let _ = self.consume_optional_star();
                let arg = self.read_braced_or_word_text();
                let g = self.parse_glue_from_str(&arg);
                l.push(MathItem::Glue {
                    spec: g,
                    kind: MathGlueKind::Normal,
                });
            }
            "penalty" => {
                let p = self.read_integer();
                l.push(MathItem::Penalty(p));
            }
            "nobreak" => l.push(MathItem::Penalty(10_000)),
            "allowbreak" => l.push(MathItem::Penalty(0)),
            "break" => l.push(MathItem::Penalty(-10_000)),
            "mspace" => {
                let arg = self.read_braced_or_word_text();
                self.push_scantokens_str(&format!("\\mskip {}\\relax}}", arg.trim()), span);
                let items = self.scan_math_group(st);
                l.items.extend(items);
            }
            "leftroot" | "uproot" => {
                if self.peek_is_begin_group() {
                    let _ = self.read_macro_arg();
                } else {
                    let _ = self.read_integer();
                }
            }
            "nonscript" => l.push(MathItem::Glue {
                spec: GlueSpec::ZERO,
                kind: MathGlueKind::NonScript,
            }),
            "fam" => {
                self.consume_optional_equals();
                st.fam = self.read_integer();
            }
            "relax" | "protect" | "m@th" | "nolinebreak" | "displaybreak" | "ignorespaces"
            | "leavevmode" | "unskip" | "noindent" | "par" | "limits@" | "DOTSB" | "DOTSI"
            | "DOTSX" | "mathversion" | "boldmath" | "unboldmath" | "xspace" | "allowdisplaybreaks" => {
                if matches!(name.as_str(), "mathversion") {
                    let _ = self.read_braced_or_word_text();
                } else if matches!(name.as_str(), "displaybreak" | "allowdisplaybreaks") {
                    let _ = self.try_read_bracket_tokens();
                }
            }
            // ---- spaces (latex.ltx `\tmspace`, plain) ----
            "," | "thinspace" => l.push(mu_glue(self.eqtb.muskip(MuskipReg::THIN_MUSKIP).max_or(MathEnv::default().thin_mu_skip))),
            ":" | ">" | "medspace" => l.push(mu_glue(self.eqtb.muskip(MuskipReg::MED_MUSKIP).max_or(MathEnv::default().med_mu_skip))),
            ";" | "thickspace" => l.push(mu_glue(self.eqtb.muskip(MuskipReg::THICK_MUSKIP).max_or(MathEnv::default().thick_mu_skip))),
            "!" | "negthinspace" => l.push(mu_glue(negate_mu(self.eqtb.muskip(MuskipReg::THIN_MUSKIP).max_or(MathEnv::default().thin_mu_skip)))),
            "negmedspace" => l.push(mu_glue(negate_mu(self.eqtb.muskip(MuskipReg::MED_MUSKIP).max_or(MathEnv::default().med_mu_skip)))),
            "negthickspace" => l.push(mu_glue(negate_mu(self.eqtb.muskip(MuskipReg::THICK_MUSKIP).max_or(MathEnv::default().thick_mu_skip)))),
            "quad" | "qquad" | "enspace" | "enskip" => {
                let q = self.fonts.em_quad(self.eqtb.font());
                let w = match name.as_str() {
                    "qquad" => Scaled(2 * q.0),
                    "quad" => q,
                    _ => Scaled(q.0 / 2),
                };
                if name == "enspace" {
                    l.push(MathItem::Kern { width: w, mu: false });
                } else {
                    l.push(MathItem::Glue {
                        spec: GlueSpec::fixed(w),
                        kind: MathGlueKind::Normal,
                    });
                }
            }
            " " | "nobreakspace" => {
                if name == "nobreakspace" {
                    l.push(MathItem::Penalty(10_000));
                }
                let g = self.fonts.space_glue(self.eqtb.font());
                l.push(MathItem::Glue {
                    spec: g,
                    kind: MathGlueKind::Normal,
                });
            }
            // ---- fractions (latex.ltx / amsmath `\frac`, `\genfrac`) ----
            "frac" | "dfrac" | "tfrac" | "cfrac" | "binom" | "dbinom" | "tbinom" | "genfrac" => {
                let (ld, rd, thick, style) = match name.as_str() {
                    "genfrac" => {
                        let lt = self.read_macro_arg();
                        let rt = self.read_macro_arg();
                        let th = self.read_braced_or_word_text();
                        let sty = self.read_braced_or_word_text();
                        let ld = self.delimiter_from_tokens(lt);
                        let rd = self.delimiter_from_tokens(rt);
                        let thick = if th.trim().is_empty() {
                            None
                        } else {
                            Some(self.parse_dimen_from_str(&th))
                        };
                        let style = match sty.trim() {
                            "0" => Some(MathStyleCmd::Display),
                            "1" => Some(MathStyleCmd::Text),
                            "2" => Some(MathStyleCmd::Script),
                            "3" => Some(MathStyleCmd::ScriptScript),
                            _ => None,
                        };
                        (ld, rd, thick, style)
                    }
                    n => {
                        let binom = n.contains("binom");
                        let (ld, rd) = if binom {
                            (Delimiter::from_code(0x028300), Delimiter::from_code(0x029301))
                        } else {
                            (Delimiter::NULL, Delimiter::NULL)
                        };
                        let style = match n {
                            "dfrac" | "dbinom" | "cfrac" => Some(MathStyleCmd::Display),
                            "tfrac" | "tbinom" => Some(MathStyleCmd::Text),
                            _ => None,
                        };
                        (ld, rd, binom.then_some(Scaled::ZERO), style)
                    }
                };
                let num = match self.scan_math_field(st) {
                    MathField::List(v) => v,
                    MathField::Empty => Vec::new(),
                    f => vec![MathItem::noad(NoadKind::Ord, f, span)],
                };
                let den = match self.scan_math_field(st) {
                    MathField::List(v) => v,
                    MathField::Empty => Vec::new(),
                    f => vec![MathItem::noad(NoadKind::Ord, f, span)],
                };
                let frac = MathItem::noad(
                    NoadKind::Fraction(Box::new(Fraction {
                        num,
                        den,
                        thickness: thick,
                        left: ld,
                        right: rd,
                    })),
                    MathField::Empty,
                    span,
                );
                // `{\begingroup#1\endgroup\over#2}`, or `{<style>{...}}` (`\@genfrac`).
                let field = match style {
                    None => MathField::List(vec![frac]),
                    Some(s) => MathField::List(vec![
                        MathItem::Style(s),
                        MathItem::noad(NoadKind::Ord, MathField::List(vec![frac]), span),
                    ]),
                };
                l.noad(NoadKind::Ord, field, span);
            }
            "choose" | "brack" | "brace" => {
                let (a, b) = match name.as_str() {
                    "choose" => (0x028300, 0x029301),
                    "brack" => (0x05B302, 0x05D303),
                    _ => (0x4266308, 0x5267309),
                };
                if l.frac.is_none() {
                    let start = l
                        .items
                        .iter()
                        .rposition(|it| {
                            matches!(
                                it,
                                MathItem::Noad(Noad {
                                    kind: NoadKind::Left(_) | NoadKind::Middle(_),
                                    ..
                                })
                            )
                        })
                        .map_or(0, |i| i + 1);
                    let num = l.items.split_off(start);
                    l.frac = Some(PendingFraction {
                        start,
                        num,
                        thickness: Some(Scaled::ZERO),
                        left: Delimiter::from_code(a & 0xFF_FFFF),
                        right: Delimiter::from_code(b & 0xFF_FFFF),
                        span,
                    });
                }
            }
            // ---- operators ----
            "operatorname" | "operatorname*" | "operatornamewithlimits" => {
                let star = name == "operatornamewithlimits" || self.consume_optional_star();
                let text = self.read_braced_or_word_text();
                let lim = if star { Limits::Normal } else { Limits::NoLimits };
                // amsmath: `\mathop{\kern\z@\operator@font #1}`, `\newmcodes@` inside.
                let mut items = Vec::with_capacity(text.len() + 1);
                if ams {
                    items.push(MathItem::Kern {
                        width: Scaled::ZERO,
                        mu: false,
                    });
                }
                let saved = (st.fam, st.opname);
                st.fam = 0;
                st.opname = true;
                let mut sub = MList::default();
                for ch in text.chars() {
                    match ch {
                        ' ' => {}
                        c => self.math_char_token(c, &mut sub, st, span),
                    }
                }
                (st.fam, st.opname) = saved;
                items.extend(sub.finish());
                l.noad(NoadKind::Op(lim), collapse_field(items), span);
            }
            n if log_like(n).is_some() => {
                let (lim, text) = log_like(n).unwrap_or((false, ""));
                self.push_operator(
                    text,
                    if lim { Limits::Normal } else { Limits::NoLimits },
                    l,
                    span,
                );
                if self.math_packages() & MATH_PKG_PHYSICS != 0 {
                    self.physics_operator_braces(n, l, st, span);
                }
            }
            "bmod" => {
                // latex.ltx / amsmath `\bmod`.
                l.push(MathItem::Glue {
                    spec: GlueSpec::ZERO,
                    kind: MathGlueKind::NonScript,
                });
                l.push(mu_glue(negate_mu(MathEnv::default().med_mu_skip)));
                l.push(MathItem::Kern {
                    width: Scaled(5 << 16),
                    mu: true,
                });
                l.noad(NoadKind::Bin, MathField::List(Self::opname_items("mod", span)), span);
                l.push(MathItem::Penalty(900));
                l.push(MathItem::Kern {
                    width: Scaled(5 << 16),
                    mu: true,
                });
                l.push(MathItem::Glue {
                    spec: GlueSpec::ZERO,
                    kind: MathGlueKind::NonScript,
                });
                l.push(mu_glue(negate_mu(MathEnv::default().med_mu_skip)));
            }
            "pmod" | "pod" | "mod" => {
                let arg = match self.scan_math_field(st) {
                    MathField::List(v) => v,
                    MathField::Empty => Vec::new(),
                    f => vec![MathItem::noad(NoadKind::Ord, f, span)],
                };
                l.push(MathItem::Penalty(0));
                let kern = |mu: i32| MathItem::Kern {
                    width: Scaled(mu << 16),
                    mu: true,
                };
                let thin = mu_glue(MathEnv::default().thin_mu_skip);
                let mod_word = MathItem::noad(
                    NoadKind::Ord,
                    MathField::List(Self::opname_items("mod", span)),
                    span,
                );
                if name == "mod" {
                    // amsmath `\mod`.
                    l.push(kern(if st.display { 18 } else { 12 }));
                    l.push(mod_word);
                    l.push(thin.clone());
                    l.push(thin);
                    l.items.extend(arg);
                } else {
                    let open = MathItem::noad(NoadKind::Open, char_field(0, b'('), span);
                    let close = MathItem::noad(NoadKind::Close, char_field(0, b')'), span);
                    if ams {
                        // amsmath `\pod{...}`: `\allowbreak\mkern18mu` (display) or 8mu.
                        l.push(kern(if st.display { 18 } else { 8 }));
                        l.push(open);
                        if name == "pmod" {
                            l.push(mod_word);
                            l.push(kern(6));
                        }
                        l.items.extend(arg);
                        l.push(close);
                    } else {
                        // latex.ltx `\pmod`: `\mkern18mu({\operator@font mod}\,\,#1)`.
                        l.push(kern(18));
                        l.push(open);
                        if name == "pmod" {
                            l.push(mod_word);
                            l.push(thin.clone());
                            l.push(thin);
                        }
                        l.items.extend(arg);
                        l.push(close);
                    }
                }
            }
            // ---- alphabets ----
            "mathrm" => self.math_alphabet(fam::RM as i32, l, st, span),
            "mathnormal" => self.math_alphabet(fam::MI as i32, l, st, span),
            "mathcal" | "EuScript" | "mathbcal" => self.math_alphabet(fam::SY as i32, l, st, span),
            "mathbb" | "mathbbm" | "mathds" | "bbold" | "Bbb" => {
                self.math_alphabet_blackboard(&name, l, st, span)
            }
            "mathbf" => self.math_alphabet(fam::BF as i32, l, st, span),
            "mathit" => self.math_alphabet(fam::IT as i32, l, st, span),
            "mathsf" => self.math_alphabet(fam::SF as i32, l, st, span),
            "mathtt" => self.math_alphabet(fam::TT as i32, l, st, span),
            "mathfrak" | "frak" => self.math_alphabet(fam::FRAK as i32, l, st, span),
            "mathscr" | "scr" => self.math_alphabet(fam::SCR as i32, l, st, span),
            "bold" => self.math_alphabet(fam::BF as i32, l, st, span),
            "vb" | "va" | "vu" => {
                let _ = self.consume_optional_star();
                let saved = st.bold;
                st.bold = true;
                let f = self.scan_math_field(st);
                st.bold = saved;
                l.noad(NoadKind::Ord, f, span);
            }
            "lefteqn" => self.math_comp(NoadKind::Ord, l, st, span),
            "rm" | "rmfamily" | "upshape" | "normalfont" | "mdseries" => st.fam = fam::RM as i32,
            "bf" | "bfseries" => st.fam = fam::BF as i32,
            "it" | "itshape" | "sl" | "slshape" | "em" => st.fam = fam::IT as i32,
            "sf" | "sffamily" => st.fam = fam::SF as i32,
            "tt" | "ttfamily" => st.fam = fam::TT as i32,
            "cal" => st.fam = fam::SY as i32,
            "mit" => st.fam = fam::MI as i32,
            "boldsymbol" | "bm" | "pmb" | "mathbfit" => {
                let saved = st.bold;
                st.bold = true;
                let f = self.scan_math_field(st);
                st.bold = saved;
                match f {
                    MathField::Char(c) => {
                        // `\boldsymbol\alpha` keeps the symbol's class.
                        l.noad(NoadKind::Ord, MathField::Char(c), span);
                    }
                    other => l.noad(NoadKind::Ord, other, span),
                }
            }
            // ---- text ----
            "text" | "intertext" | "shortintertext" => {
                let item = self.math_text_item(ams, None, span);
                l.push(item);
            }
            "textrm" | "textup" | "textnormal" | "textmd" => {
                let item = self.math_text_item(ams, Some(FontStyle::Roman), span);
                l.push(item);
            }
            "textit" | "emph" | "textsl" => {
                let item = self.math_text_item(ams, Some(FontStyle::Italic), span);
                l.push(item);
            }
            "textbf" => {
                let item = self.math_text_item(ams, Some(FontStyle::Bold), span);
                l.push(item);
            }
            "texttt" => {
                let item = self.math_text_item(ams, Some(FontStyle::Typewriter), span);
                l.push(item);
            }
            "hbox" | "vbox" | "vtop" => {
                self.consume_optional_box_spec();
                let item = self.math_text_item(false, None, span);
                l.push(item);
            }
            "mbox" | "fbox" | "textsf" => {
                let item = self.math_text_item(false, None, span);
                l.push(item);
            }
            "textsc" => {
                let item = self.math_smallcaps_item(span);
                l.push(item);
            }
            "raisebox" => {
                let _ = self.read_macro_arg();
                let _ = self.try_read_bracket_tokens();
                let _ = self.try_read_bracket_tokens();
                self.approximate(span, "math: \\raisebox shift dropped");
                let item = self.math_text_item(false, None, span);
                l.push(item);
            }
            "makebox" | "framebox" => {
                let w = self.try_read_bracket_tokens();
                let _ = self.try_read_bracket_tokens();
                if w.is_some() || name == "framebox" {
                    self.approximate(span, format!("math: \\{name} width/frame dropped"));
                }
                let item = self.math_text_item(false, None, span);
                l.push(item);
            }
            "parbox" => {
                let _ = self.try_read_bracket_tokens();
                let _ = self.try_read_bracket_tokens();
                let _ = self.try_read_bracket_tokens();
                let _ = self.read_macro_arg();
                self.approximate(span, "math: \\parbox set as one line");
                let item = self.math_text_item(false, None, span);
                l.push(item);
            }
            "scalebox" => {
                let _ = self.read_macro_arg();
                let _ = self.try_read_bracket_tokens();
                self.approximate(span, "\\scalebox: scaling dropped");
                let f = self.scan_math_field(st);
                l.noad(NoadKind::Ord, f, span);
            }
            "resizebox" => {
                let _ = self.consume_optional_star();
                let _ = self.read_macro_arg();
                let _ = self.read_macro_arg();
                self.approximate(span, "math: \\resizebox scaling dropped");
                let f = self.scan_math_field(st);
                l.noad(NoadKind::Ord, f, span);
            }
            "rotatebox" => {
                let _ = self.try_read_bracket_tokens();
                let _ = self.read_macro_arg();
                self.approximate(span, "\\rotatebox: rotation dropped");
                let f = self.scan_math_field(st);
                l.noad(NoadKind::Ord, f, span);
            }
            "llap" | "rlap" => {
                self.approximate(span, format!("math: \\{name} width not zeroed"));
                let f = self.scan_math_field(st);
                l.noad(NoadKind::Ord, f, span);
            }
            "mathpalette" => {
                let cmd = self.read_macro_arg();
                let arg = self.read_macro_arg();
                let mut toks = cmd;
                toks.extend(self.tokenize_tex_snippet("{\\textstyle}{", span));
                toks.extend(arg);
                toks.push(Token::new(
                    TokenKind::Char {
                        ch: '}',
                        cat: CatCode::EndGroup,
                    },
                    span,
                ));
                let items = self.scan_tokens_as_group(toks, st);
                l.items.extend(items);
            }
            "scalerel" | "stretchrel" | "scaleto" | "stretchto" | "hstretch" | "vstretch" => {
                let _ = self.consume_optional_star();
                let _ = self.try_read_bracket_tokens();
                self.approximate(span, format!("math: \\{name} scaling dropped"));
                let a = self.scan_math_field(st);
                if matches!(name.as_str(), "scaleto" | "stretchto" | "hstretch" | "vstretch") {
                    let _ = self.read_macro_arg();
                } else {
                    let _b = self.scan_math_field(st);
                }
                l.noad(NoadKind::Ord, a, span);
            }
            "ThisStyle" => {
                let body = self.read_macro_arg();
                let items = self.scan_tokens_as_group(body, st);
                l.items.extend(items);
            }
            "SavedStyle" | "MoveEqLeft" | "hline" | "hdashline" => {
                if name == "MoveEqLeft" {
                    let _ = self.try_read_bracket_tokens();
                }
            }
            "toprule" | "midrule" | "bottomrule" | "addlinespace" => {
                let _ = self.try_read_bracket_tokens();
            }
            "cline" | "cdashline" | "Xhline" => {
                let _ = self.read_macro_arg();
            }
            "cmidrule" | "tabucline" => {
                let _ = self.try_read_bracket_tokens();
                let _ = self.try_read_paren_text();
                let _ = self.read_macro_arg();
            }
            "specialrule" => {
                for _ in 0..3 {
                    let _ = self.read_macro_arg();
                }
            }
            "ce" => {
                let raw = self.read_macro_arg();
                let tex = self.format_mhchem_tokens(&raw);
                let toks = self.tokenize_tex_snippet(&tex, span);
                let items = self.scan_tokens_as_group(toks, st);
                l.items.extend(items);
            }
            "tensor" => {
                let _ = self.consume_optional_star();
                let base = self.scan_math_field(st);
                let scripts = self.read_macro_arg();
                l.noad(NoadKind::Ord, base, span);
                let items = self.scan_tokens_as_group(scripts, st);
                l.items.extend(items);
            }
            "cancelto" => {
                let _v = self.read_macro_arg();
                self.approximate(span, "math: \\cancel strike-out dropped");
                let x = self.scan_math_field(st);
                l.noad(NoadKind::Ord, x, span);
            }
            "displaylines" => {
                if self.peek_is_begin_group() {
                    let _ = self.next_expanded_token();
                    let rows = self.scan_math_rows(None, st);
                    let arr = self.new_math_array(ArrayKind::Aligned, rows, vec![b'c'], false);
                    l.noad(NoadKind::Ord, MathField::Array(Box::new(arr)), span);
                }
            }
            // ---- accents ----
            "Hat" | "Check" | "Tilde" | "Acute" | "Grave" | "Dot" | "Ddot" | "Breve" | "Bar"
            | "Vec" | "widebar" | "overbar" | "vv" | "vect" | "yvect" | "svect" => {
                let mapped = match name.as_str() {
                    "Hat" => "hat",
                    "Check" => "check",
                    "Tilde" => "tilde",
                    "Acute" => "acute",
                    "Grave" => "grave",
                    "Dot" => "dot",
                    "Ddot" => "ddot",
                    "Breve" => "breve",
                    "Vec" | "vv" | "vect" | "yvect" | "svect" => "vec",
                    _ => "bar",
                };
                if name == "vv" {
                    let _ = self.consume_optional_star();
                }
                let code = lookup(MATH_ACCENTS, mapped).unwrap_or(0x7016) as u32;
                let (_, c) = resolve_mathchar(code, st);
                self.math_comp(NoadKind::Accent(c), l, st, span);
            }
            "dddot" | "ddddot" => {
                let base = self.scan_math_field(st);
                let count = if name == "ddddot" { 4 } else { 3 };
                let dots: Vec<MathItem> = (0..count)
                    .map(|_| MathItem::ord_char(MathChar::new(fam::RM, b'.'), span))
                    .collect();
                let mut op = Noad::new(NoadKind::Op(Limits::Limits), base, span);
                op.sup = MathField::List(dots);
                l.noad(NoadKind::Ord, MathField::List(vec![MathItem::Noad(op)]), span);
            }
            "accentset" | "underaccent" => {
                let acc = self.scan_math_field(st);
                let base = self.scan_math_field(st);
                let mut op = Noad::new(NoadKind::Op(Limits::Limits), base, span);
                if name == "underaccent" {
                    op.sub = acc;
                } else {
                    op.sup = acc;
                }
                l.noad(NoadKind::Ord, MathField::List(vec![MathItem::Noad(op)]), span);
            }
            "undertilde" | "utilde" => {
                let base = self.scan_math_field(st);
                let mut op = Noad::new(NoadKind::Op(Limits::Limits), base, span);
                op.sub = char_field(fam::SY, 0x18);
                l.noad(NoadKind::Ord, MathField::List(vec![MathItem::Noad(op)]), span);
            }
            "buildrel" => {
                let mut top_toks = Vec::new();
                let mut depth = 0i32;
                while let Some(t) = self.next_raw_token() {
                    match t.kind {
                        TokenKind::Char { cat: CatCode::BeginGroup, .. } => depth += 1,
                        TokenKind::Char { cat: CatCode::EndGroup, .. } => depth = (depth - 1).max(0),
                        TokenKind::ControlSeq(cid) if depth == 0 && self.interner.resolve(cid) == "over" => {
                            break;
                        }
                        _ => {}
                    }
                    top_toks.push(t);
                }
                let top = collapse_field(self.scan_tokens_as_group(top_toks, st));
                let base = self.scan_math_field(st);
                let mut op = Noad::new(NoadKind::Op(Limits::Limits), base, span);
                op.sup = top;
                l.noad(NoadKind::Rel, MathField::List(vec![MathItem::Noad(op)]), span);
            }
            "sideset" => {
                let pre = self.scan_math_field(st);
                let post = self.scan_math_field(st);
                let op = self.scan_math_field(st);
                if !pre.is_empty() {
                    l.noad(NoadKind::Ord, pre, span);
                }
                l.noad(NoadKind::Op(Limits::Limits), op, span);
                if !post.is_empty() {
                    l.noad(NoadKind::Ord, post, span);
                }
            }
            "prescript" => {
                let sup = self.scan_math_field(st);
                let sub = self.scan_math_field(st);
                let arg = self.scan_math_field(st);
                let mut pre = Noad::new(NoadKind::Ord, MathField::Empty, span);
                pre.sup = sup;
                pre.sub = sub;
                l.push(MathItem::Noad(pre));
                l.noad(NoadKind::Ord, arg, span);
            }
            "centernot" => {
                let (_, not_c) = resolve_mathchar(0x3236, st);
                l.noad(NoadKind::Rel, MathField::Char(not_c), span);
                let f = self.scan_math_field(st);
                l.noad(NoadKind::Rel, f, span);
            }
            "mathlarger" | "mathsmaller" | "larger" | "smaller" => {
                let _ = self.try_read_bracket_tokens();
                if matches!(name.as_str(), "mathlarger" | "mathsmaller") {
                    let f = self.scan_math_field(st);
                    l.noad(NoadKind::Ord, f, span);
                }
            }
            "qed" | "qedhere" | "IEEEQED" | "IEEEQEDclosed" | "IEEEQEDopen" => {
                let (_, sq) = resolve_mathchar(0x0403, st);
                l.noad(NoadKind::Ord, MathField::Char(sq), span);
            }
            "Set" | "Braket" | "Bra" | "Ket" => {
                let body = self.read_macro_arg();
                let (open_s, close_s) = match name.as_str() {
                    "Set" => ("\\left\\{", "\\right\\}"),
                    "Bra" => ("\\left\\langle ", "\\right\\rvert"),
                    "Ket" => ("\\left\\lvert ", "\\right\\rangle"),
                    _ => ("\\left\\langle ", "\\right\\rangle"),
                };
                let mut expanded_mid = Vec::with_capacity(body.len() + 8);
                let mut d = 0i32;
                let mid_id = self.interner.intern("middle");
                for t in body {
                    match t.kind {
                        TokenKind::Char { cat: CatCode::BeginGroup, .. } => {
                            d += 1;
                            expanded_mid.push(t);
                        }
                        TokenKind::Char { cat: CatCode::EndGroup, .. } => {
                            d = (d - 1).max(0);
                            expanded_mid.push(t);
                        }
                        TokenKind::Char { ch: '|', .. } if d == 0 && matches!(name.as_str(), "Set" | "Braket") => {
                            expanded_mid.push(Token::new(TokenKind::ControlSeq(mid_id), t.span));
                            expanded_mid.push(t);
                        }
                        _ => expanded_mid.push(t),
                    }
                }
                let mut full = self.tokenize_tex_snippet(open_s, span);
                full.extend(expanded_mid);
                full.extend(self.tokenize_tex_snippet(close_s, span));
                let items = self.scan_tokens_as_group(full, st);
                l.items.extend(items);
            }
            "xymatrix" => {
                // Skip optional `@R=...`, `@C=...`, `@1`, `@!0` spacing specs before `{`.
                let mut guard = 0usize;
                while guard < 64 && !self.peek_is_begin_group() {
                    guard += 1;
                    let Some(t) = self.next_raw_token() else {
                        break;
                    };
                    if self.is_begin_group_token(&t) {
                        self.back_input(t);
                        break;
                    }
                }
                if self.peek_is_begin_group() {
                    let _ = self.next_expanded_token();
                    let rows = self.scan_math_rows(None, st);
                    let mut arr = self.new_math_array(ArrayKind::Array, rows, Vec::new(), true);
                    arr.col_sep = Scaled::from_pt_int(14);
                    l.noad(NoadKind::Ord, MathField::Array(Box::new(arr)), span);
                }
            }
            "ar" => {
                self.scan_xypic_arrow(l, st, span);
            }
            "arrow" | "rar" | "lar" | "dar" | "uar" | "drar" | "urar" | "dlar" | "ular" => {
                self.scan_tikzcd_arrow(&name, l, st, span);
            }
            n if lookup(MATH_ACCENTS, n).is_some() => {
                let code = lookup(MATH_ACCENTS, n).unwrap_or(0) as u32;
                let (_, c) = resolve_mathchar(code, st);
                self.math_comp(NoadKind::Accent(c), l, st, span);
            }
            "overbrace" | "underbrace" => {
                let f = self.scan_math_field(st);
                let list = match f {
                    MathField::List(v) => v,
                    MathField::Empty => Vec::new(),
                    other => vec![MathItem::noad(NoadKind::Ord, other, span)],
                };
                l.noad(
                    NoadKind::Op(Limits::Limits),
                    MathField::Brace(Box::new((name == "overbrace", list))),
                    span,
                );
            }
            "cong" | "notin" => {
                // fontmath.ltx: `\cong` is `\mathrel{\mathpalette\@vereq\sim}` (∼ over =);
                // `\notin` is `\mathrel{\mathpalette\c@ncel\in}` (`\mkern1mu/` laid over ∈).
                let rows = if name == "cong" {
                    vec![
                        vec![vec![MathItem::noad(NoadKind::Rel, char_field(fam::SY, 0x18), span)]],
                        vec![vec![MathItem::noad(NoadKind::Rel, char_field(fam::RM, b'='), span)]],
                    ]
                } else {
                    vec![
                        vec![vec![
                            MathItem::Kern {
                                width: Scaled(1 << 16),
                                mu: true,
                            },
                            MathItem::ord_char(MathChar::new(fam::MI, 0x3D), span),
                        ]],
                        vec![vec![MathItem::noad(NoadKind::Rel, char_field(fam::SY, 0x32), span)]],
                    ]
                };
                let kind = if name == "cong" { ArrayKind::VerEq } else { ArrayKind::Overlay };
                let arr = self.new_math_array(kind, rows, Vec::new(), false);
                l.noad(NoadKind::Rel, MathField::Array(Box::new(arr)), span);
            }
            "overset" | "underset" | "stackrel" => {
                let top = self.scan_math_field(st);
                let base = self.scan_math_field(st);
                // amsmath `\binrel@`: the result has the class of the base if it is a
                // binary operator or relation.
                let base_class = self.field_class(&base);
                let mut op_items = Vec::with_capacity(2);
                if name != "stackrel" {
                    op_items.push(MathItem::Kern {
                        width: Scaled::ZERO,
                        mu: false,
                    });
                }
                match base {
                    MathField::List(v) => op_items.extend(v),
                    MathField::Empty => {}
                    other => op_items.push(MathItem::noad(NoadKind::Ord, other, span)),
                }
                let mut op = Noad::new(NoadKind::Op(Limits::Limits), collapse_field(op_items), span);
                if name == "underset" {
                    op.sub = top;
                } else {
                    op.sup = top;
                }
                let kind = if name == "stackrel" {
                    NoadKind::Rel
                } else {
                    match base_class {
                        Some(NoadKind::Rel) => NoadKind::Rel,
                        Some(NoadKind::Bin) => NoadKind::Bin,
                        _ => NoadKind::Ord,
                    }
                };
                l.noad(kind, MathField::List(vec![MathItem::Noad(op)]), span);
            }
            "xrightarrow" | "xleftarrow" | "xleftrightarrow" | "xRightarrow" | "xLeftarrow"
            | "xLeftrightarrow" | "xhookrightarrow" | "xhookleftarrow" | "xmapsto"
            | "xrightleftharpoons" | "xLongleftarrow" | "xLongrightarrow"
            | "xLongleftrightarrow" | "xlongequal" => {
                let sub_opt = self
                    .try_read_bracket_tokens()
                    .map(|t| collapse_field(self.scan_tokens_as_group(t, st)));
                let sup_field = self.scan_math_field(st);
                let arrow_sym = match name.as_str() {
                    "xleftarrow" | "xhookleftarrow" => MathChar::new(fam::SY, 0x20),
                    "xleftrightarrow" => MathChar::new(fam::SY, 0x24),
                    "xRightarrow" | "xLongrightarrow" => MathChar::new(fam::SY, 0x29),
                    "xLeftarrow" | "xLongleftarrow" => MathChar::new(fam::SY, 0x28),
                    "xLeftrightarrow" | "xLongleftrightarrow" => MathChar::new(fam::SY, 0x2C),
                    "xlongequal" => MathChar::new(fam::RM, b'='),
                    _ => MathChar::new(fam::SY, 0x21),
                };
                let mut op = Noad::new(
                    NoadKind::Op(Limits::Limits),
                    MathField::Char(arrow_sym),
                    span,
                );
                op.sup = sup_field;
                if let Some(sub_f) = sub_opt {
                    op.sub = sub_f;
                }
                l.noad(NoadKind::Rel, MathField::List(vec![MathItem::Noad(op)]), span);
            }
            "overrightarrow" | "overleftarrow" | "overleftrightarrow" | "underrightarrow"
            | "underleftarrow" | "underleftrightarrow" => {
                let base = self.scan_math_field(st);
                let arrow_sym = match name.as_str() {
                    "overleftarrow" | "underleftarrow" => MathChar::new(fam::SY, 0x20),
                    "overleftrightarrow" | "underleftrightarrow" => MathChar::new(fam::SY, 0x24),
                    _ => MathChar::new(fam::SY, 0x21),
                };
                let mut op = Noad::new(NoadKind::Op(Limits::Limits), base, span);
                if name.starts_with("under") {
                    op.sub = MathField::Char(arrow_sym);
                } else {
                    op.sup = MathField::Char(arrow_sym);
                }
                l.noad(NoadKind::Ord, MathField::List(vec![MathItem::Noad(op)]), span);
            }
            "nicefrac" | "sfrac" => {
                let _ = self.try_read_bracket_tokens();
                let num = self.scan_math_field(st);
                let den = self.scan_math_field(st);
                let mut n_top = Noad::new(NoadKind::Ord, MathField::Empty, span);
                n_top.sup = num;
                l.push(MathItem::Noad(n_top));
                l.push(MathItem::Kern {
                    width: Scaled(-(2 << 16)),
                    mu: true,
                });
                l.noad(NoadKind::Ord, char_field(fam::MI, 0x3D), span);
                l.push(MathItem::Kern {
                    width: Scaled(-(1 << 16)),
                    mu: true,
                });
                let mut n_bot = Noad::new(NoadKind::Ord, MathField::Empty, span);
                n_bot.sub = den;
                l.push(MathItem::Noad(n_bot));
            }
            "bordermatrix" => {
                let body = self.read_macro_arg();
                let mut matrix_src = String::from("\\begin{pmatrix}");
                let mut i = 0usize;
                while i < body.len() {
                    match body[i].kind {
                        TokenKind::ControlSeq(cid) if self.interner.resolve(cid) == "cr" => {
                            matrix_src.push_str("\\\\");
                        }
                        _ => {
                            matrix_src.push_str(&self.tokens_to_serialized_tex(&body[i..=i]));
                        }
                    }
                    i += 1;
                }
                matrix_src.push_str("\\end{pmatrix}");
                self.push_scantokens_str(&matrix_src, span);
            }
            "bBigg@" => {
                let f_str = self.read_braced_or_word_text();
                let factor = f_str.trim().parse::<f64>().unwrap_or(1.5).clamp(0.5, 4.0);
                let permille = (factor * 1000.0).round() as u16;
                let kernel = 8.5 * factor;
                let d = if self.peek_is_begin_group() {
                    let grp = self.read_macro_arg();
                    self.delimiter_from_tokens(grp)
                } else {
                    self.scan_math_delimiter()
                };
                let big = MathField::Big(BigDelimiter {
                    delim: d,
                    ams_factor_permille: if ams { permille } else { 0 },
                    kernel_height: Scaled::from_pt_f64(kernel),
                });
                l.noad(NoadKind::Ord, big, span);
            }
            // ---- delimiters ----
            "big" | "Big" | "bigg" | "Bigg" | "biggg" | "Biggg" | "bigl" | "Bigl" | "biggl"
            | "Biggl" | "bigggl" | "Bigggl" | "bigr" | "Bigr" | "biggr" | "Biggr" | "bigggr"
            | "Bigggr" | "bigm" | "Bigm" | "biggm" | "Biggm" => {
                let base = name.trim_end_matches(['l', 'r', 'm']);
                let base = if base.is_empty() { "big" } else { base };
                let (permille, kernel) = match base {
                    "Big" => (1500, 11.5),
                    "bigg" => (2000, 14.5),
                    "Bigg" | "biggg" | "Biggg" => (2500, 17.5),
                    _ => (1000, 8.5),
                };
                // In latex.ltx / amsmath.sty, `\Big` & co. are 1-argument macros (`\Big{\langle}`
                // as well as `\Big\langle`).
                let d = if self.peek_is_begin_group() {
                    let grp = self.read_macro_arg();
                    self.delimiter_from_tokens(grp)
                } else {
                    self.scan_math_delimiter()
                };
                let big = MathField::Big(BigDelimiter {
                    delim: d,
                    ams_factor_permille: if ams { permille } else { 0 },
                    kernel_height: Scaled::from_pt_f64(kernel),
                });
                let kind = match name.chars().last() {
                    Some('l') if name.len() > base.len() => NoadKind::Open,
                    Some('r') if name.len() > base.len() => NoadKind::Close,
                    Some('m') if name.len() > base.len() => NoadKind::Rel,
                    _ => NoadKind::Ord,
                };
                l.noad(kind, big, span);
            }
            // ---- dots ----
            "dots" | "ldots" | "hdots" | "cdots" | "dotsc" | "dotsb" | "dotsm" | "dotsi" | "dotso"
                if ams || matches!(name.as_str(), "dots" | "ldots" | "hdots" | "cdots") =>
            {
                let dname = if name == "hdots" { "ldots" } else { name.as_str() };
                if ams {
                    self.ams_dots(dname, l, st, span);
                } else {
                    let c = if dname == "cdots" {
                        MathChar::new(fam::SY, 0x01)
                    } else {
                        MathChar::new(fam::MI, 0x3A)
                    };
                    let items = (0..3)
                        .map(|_| MathItem::noad(NoadKind::Punct, MathField::Char(c), span))
                        .collect();
                    l.noad(NoadKind::Inner, MathField::List(items), span);
                }
            }
            "vdots" | "ddots" | "iddots" | "adots" | "Ddots" => {
                l.noad(
                    if name == "vdots" { NoadKind::Ord } else { NoadKind::Inner },
                    MathField::Dots(name != "vdots"),
                    span,
                );
            }
            // ---- phantoms ----
            "phantom" | "vphantom" | "hphantom" | "smash" | "mathstrut" => {
                if name == "smash" {
                    let _ = self.try_read_bracket_tokens();
                }
                let list = if name == "mathstrut" {
                    vec![MathItem::noad(NoadKind::Open, char_field(0, b'('), span)]
                } else {
                    match self.scan_math_field(st) {
                        MathField::List(v) => v,
                        MathField::Empty => Vec::new(),
                        f => vec![MathItem::noad(NoadKind::Ord, f, span)],
                    }
                };
                let (keep_width, keep_height, visible) = match name.as_str() {
                    "phantom" => (true, true, false),
                    "vphantom" | "mathstrut" => (false, true, false),
                    "hphantom" => (true, false, false),
                    _ => (true, false, true),
                };
                if name == "smash" {
                    // `\mathsm@sh`: `{}` in front.
                    l.noad(NoadKind::Ord, MathField::List(Vec::new()), span);
                }
                l.noad(
                    NoadKind::Ord,
                    MathField::Phantom(Box::new(MathPhantom {
                        list,
                        keep_width,
                        keep_height,
                        visible,
                    })),
                    span,
                );
            }
            "strut" => {
                let bs = self.eqtb.skip(SkipReg::BASELINESKIP).width;
                l.noad(
                    NoadKind::Ord,
                    MathField::Strut {
                        width: Scaled::ZERO,
                        height: Scaled::xn_over_d(bs.0, 7, 10),
                        depth: Scaled::xn_over_d(bs.0, 3, 10),
                    },
                    span,
                );
            }
            "null" => l.noad(NoadKind::Ord, MathField::List(Vec::new()), span),
            // ---- environments, labels, tags ----
            "begin" => {
                let env = self.read_braced_or_word_text();
                let env = env.trim().to_string();
                self.math_environment(&env, l, st, span);
            }
            "aligned" | "gathered" | "lgathered" | "rgathered" | "split" => {
                self.math_environment(&name, l, st, span);
            }
            "substack" => {
                // `\subarray{c}#1\endsubarray`: the rows of the braced argument.
                if self.peek_is_begin_group() {
                    let _ = self.next_expanded_token();
                    let rows = self.scan_math_rows(None, st);
                    let arr = self.new_math_array(ArrayKind::Substack, rows, vec![b'c'], false);
                    l.noad(NoadKind::Ord, MathField::Array(Box::new(arr)), span);
                }
            }
            "label" => {
                let key = self.read_braced_or_word_text();
                let key = key.trim().to_string();
                if st.display {
                    st.labels.push(key);
                } else {
                    let n = self.eqtb.count(CountReg::EQUATION_NO).max(1);
                    let v = self.format_equation_number(n);
                    self.labels.insert(key, v);
                }
            }
            "tag" => {
                let star = self.consume_optional_star();
                let t = self.read_braced_or_word_text();
                st.tag = RowTag::Tag(t.trim().to_string(), star);
            }
            "nonumber" | "notag" => st.tag = RowTag::NoTag,
            "raisetag" => {
                let _ = self.read_macro_arg();
                self.approximate(span, "\\raisetag: tag shift ignored");
            }
            "stackMath" | "stackText" => {}
            "ensurestackMath" => {
                let f = self.scan_math_field(st);
                l.noad(NoadKind::Ord, f, span);
            }
            "stackon" | "stackunder" | "stackanchor" => {
                let _ = self.try_read_bracket_tokens();
                let base = self.scan_math_field(st);
                let other = self.scan_math_field(st);
                let mut op = Noad::new(NoadKind::Op(Limits::Limits), base, span);
                if name == "stackon" {
                    op.sup = other;
                } else {
                    op.sub = other;
                }
                l.noad(NoadKind::Ord, MathField::List(vec![MathItem::Noad(op)]), span);
            }
            // `\/` in math is a kern of width zero (§1112).
            "/" => l.push(MathItem::Kern {
                width: Scaled::ZERO,
                mu: false,
            }),
            "eqno" | "leqno" if st.display => {
                // §1140–§1142: the rest of the display is the equation number, set in text
                // style; the built-in layer keeps it as text.
                let mut toks = Vec::new();
                while let Some(t) = self.next_raw_token() {
                    let stop = match t.kind {
                        TokenKind::Char {
                            cat: CatCode::MathShift,
                            ..
                        } => end.shift,
                        TokenKind::ControlSeq(cid) => {
                            let n = self.interner.resolve(cid);
                            (n == "]" && end.bracket) || n == "end"
                        }
                        _ => false,
                    };
                    if stop {
                        self.back_input(t);
                        break;
                    }
                    toks.push(t);
                }
                let toks = self.expand_token_vec(toks);
                let text = self.tokens_to_plain_text(&toks);
                st.tag = RowTag::Tag(text.trim().to_string(), true);
                st.leqno = name == "leqno";
            }
            "ensuremath" => {
                if self.peek_is_begin_group() {
                    let _ = self.next_expanded_token();
                    let items = self.scan_math_group(st);
                    l.items.extend(items);
                }
            }
            "textcolor" | "colorbox" => {
                let _ = self.try_read_bracket_tokens();
                let _ = self.read_macro_arg();
                self.approximate(span, format!("math: \\{name} colour dropped"));
                let f = self.scan_math_field(st);
                l.noad(NoadKind::Ord, f, span);
            }
            "color" => {
                let _ = self.try_read_bracket_tokens();
                let _ = self.read_macro_arg();
                self.approximate(span, "math: \\color colour dropped");
            }
            "boxed" | "Aboxed" | "mathclap" | "mathllap" | "mathrlap" | "smashoperator"
            | "cancel" | "bcancel" | "xcancel" | "slashed" => {
                if name == "smashoperator" {
                    let _ = self.try_read_bracket_tokens();
                }
                let what = match name.as_str() {
                    "boxed" | "Aboxed" => "frame dropped",
                    "cancel" | "bcancel" | "xcancel" => "strike-out dropped",
                    "slashed" => "slash dropped",
                    _ => "width not zeroed",
                };
                self.approximate(span, format!("math: \\{name} {what}"));
                let f = self.scan_math_field(st);
                l.noad(NoadKind::Ord, f, span);
            }
            "multicolumn" => {
                let _n = self.read_macro_arg();
                let _al = self.read_macro_arg();
                self.approximate(span, "math array: \\multicolumn span ignored");
                let f = self.scan_math_field(st);
                l.noad(NoadKind::Ord, f, span);
            }
            "{" | "lbrace" => l.noad(NoadKind::Open, char_field(fam::SY, 0x66), span),
            "}" | "rbrace" => l.noad(NoadKind::Close, char_field(fam::SY, 0x67), span),
            "|" => l.noad(NoadKind::Ord, char_field(fam::SY, 0x6B), span),
            "_" => l.noad(NoadKind::Ord, char_field(fam::RM, b'_'), span),
            // latex.ltx: `\chardef\%="25` and so on, `\$` is `\mathdollar` ("0024).
            "%" | "&" | "#" | "$" => {
                let c = name.as_bytes()[0];
                let (kind, mc) = resolve_mathchar(self.math_code_of(c as char), st);
                l.noad(kind, MathField::Char(mc), span);
            }
            // siunitx's `\qty` unless physics (which has its own) is loaded.
            "SI" | "qty" if name == "SI" || self.math_packages() & MATH_PKG_PHYSICS == 0 => {
                if self.try_read_bracket_tokens().is_some_and(|t| !t.is_empty()) {
                    self.approximate(span, "siunitx: local [...] options ignored");
                }
                let v = self.read_macro_arg();
                let u = self.read_macro_arg();
                let s = self.tokens_to_plain_text(&v);
                self.push_si_number(&s, l, span);
                if let Some((src, product)) = si_unit_source(self, &u) {
                    // `quantity-product = \,`, empty for `\degree`, `\arcminute`, `\arcsecond`.
                    if product {
                        l.push(mu_glue(MathEnv::default().thin_mu_skip));
                    }
                    self.push_scantokens_str(&format!("{src}}}"), span);
                    let items = self.scan_math_group(st);
                    l.items.extend(items);
                } else {
                    let unit = self.format_si_unit_tokens(&u);
                    if !unit.is_empty() {
                        if unit != "\u{00b0}" {
                            l.push(mu_glue(MathEnv::default().thin_mu_skip));
                        }
                        let item = self.si_unit_item(unit, span);
                        l.push(item);
                    }
                }
            }
            // ---- physics ----
            "abs" | "absolutevalue" | "norm" | "ev" | "expval" | "expectationvalue" | "bra" | "ket"
            | "braket" | "ip" | "innerproduct" | "ketbra" | "dyad" | "outerproduct" | "mel"
            | "matrixel" | "matrixelement" | "qty" | "quantity" | "dd" | "differential" | "dv"
            | "derivative" | "pdv" | "partialderivative" | "pderivative" | "order" => {
                self.physics_macro(&name, l, st, span);
            }
            // ---- siunitx ----
            "num" => {
                if self.try_read_bracket_tokens().is_some_and(|t| !t.is_empty()) {
                    self.approximate(span, "siunitx: local [...] options ignored");
                }
                let v = self.read_macro_arg();
                let s = self.tokens_to_plain_text(&v);
                self.push_si_number(&s, l, span);
            }
            "si" | "unit" => {
                if self.try_read_bracket_tokens().is_some_and(|t| !t.is_empty()) {
                    self.approximate(span, "siunitx: local [...] options ignored");
                }
                let u = self.read_macro_arg();
                if let Some((src, _)) = si_unit_source(self, &u) {
                    self.push_scantokens_str(&format!("{src}}}"), span);
                    let items = self.scan_math_group(st);
                    l.items.extend(items);
                } else {
                    let text = self.format_si_unit_tokens(&u);
                    let item = self.si_unit_item(text, span);
                    l.push(item);
                }
            }
            "ang" => {
                if self.try_read_bracket_tokens().is_some_and(|t| !t.is_empty()) {
                    self.approximate(span, "siunitx: local [...] options ignored");
                }
                let a = self.read_macro_arg();
                let raw = self.tokens_to_plain_text(&a);
                let parts: Vec<&str> = raw.split(';').map(str::trim).collect();
                let suffixes = ["{}^{\\circ}", "{}'", "{}''"];
                for (idx, part) in parts.iter().take(3).enumerate() {
                    if !part.is_empty() {
                        self.push_si_number(part, l, span);
                        self.push_scantokens_str(&format!("{}}}", suffixes[idx]), span);
                        let items = self.scan_math_group(st);
                        l.items.extend(items);
                    }
                }
            }
            "Call" => {
                let fname = self.read_braced_or_word_text();
                l.push(self.text_item_from(fname.trim().to_string(), span));
                let args = match self.scan_math_field(st) {
                    MathField::List(v) => v,
                    MathField::Empty => Vec::new(),
                    f => vec![MathItem::noad(NoadKind::Ord, f, span)],
                };
                l.noad(NoadKind::Open, char_field(0, b'('), span);
                l.items.extend(args);
                l.noad(NoadKind::Close, char_field(0, b')'), span);
            }
            _ => {
                // Symbols (fontmath.ltx, amsmath, amssymb), then composites.
                let sym = if amsfonts {
                    lookup(AMS_MATH_SYMBOLS, &name).or_else(|| lookup(MATH_SYMBOLS, &name))
                } else {
                    lookup(MATH_SYMBOLS, &name).or_else(|| lookup(AMS_MATH_SYMBOLS, &name))
                };
                if let Some(mc) = sym {
                    let (kind, c) = resolve_mathchar(mc as u32, st);
                    l.noad(kind, MathField::Char(c), span);
                    return None;
                }
                if let Some(d) = lookup(MATH_DELIMITERS, &name) {
                    // `\delimiter` in math: the small character with the class.
                    let (kind, c) = resolve_mathchar((d >> 12) & 0x7fff | ((d >> 24) << 12), st);
                    l.noad(kind, MathField::Char(c), span);
                    return None;
                }
                let comp = if amsfonts && name == "hbar" {
                    None
                } else {
                    composite(&name, ams)
                };
                if let Some(src) = comp {
                    self.push_scantokens_str(&format!("{src}}}"), span);
                    let items = self.scan_math_group(st);
                    l.items.extend(items);
                    return None;
                }
                match self.eqtb.cs(id) {
                    CsBinding::Undefined => {
                        self.report(Severity::Error, span, format!("Undefined control sequence \\{name}"));
                    }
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
                    CsBinding::Primitive(p) => match PrimId::from_u16(p) {
                        Some(PrimId::MathOnly) => self.report(
                            Severity::Warning,
                            span,
                            format!("\\{raw_name} is not supported in math yet; ignored"),
                        ),
                        Some(
                            PrimId::PhysicsMathMacro
                            | PrimId::NativeMathCmd
                            | PrimId::SiNum
                            | PrimId::SiUnit
                            | PrimId::SiQty,
                        ) => {
                            // Never re-enter `math_command_as_formula` from inside math mode.
                        }
                        Some(
                            prim @ (PrimId::SizeTiny
                            | PrimId::SizeScript
                            | PrimId::SizeFootnote
                            | PrimId::SizeSmall
                            | PrimId::SizeNormal
                            | PrimId::SizeLarge1
                            | PrimId::SizeLarge2
                            | PrimId::SizeLarge3
                            | PrimId::SizeHuge1
                            | PrimId::SizeHuge2),
                        ) => {
                            // latex.ltx `\@nomath`: warn and apply in the current group so
                            // `${\tiny \mbox{...}}$` sees the size while math glyphs keep their
                            // math-family sizes and the outer text font is restored on group end.
                            self.report(
                                Severity::Warning,
                                span,
                                format!("Command \\{raw_name} invalid in math mode"),
                            );
                            let prev = self.in_math;
                            let _ = self.dispatch_primitive(prim, id, span);
                            self.in_math = prev;
                        }
                        Some(PrimId::BeginGroup) => {
                            self.open_group();
                        }
                        Some(PrimId::EndGroup | PrimId::DeferredEndGroup) => {
                            if self.eqtb.group_level() > st.group_floor {
                                self.leave_math_group();
                            }
                        }
                        Some(
                            prim @ (PrimId::SetBox
                            | PrimId::Hbox
                            | PrimId::Vbox
                            | PrimId::Vtop
                            | PrimId::Vcenter
                            | PrimId::Raise
                            | PrimId::Lower
                            | PrimId::MoveLeft
                            | PrimId::MoveRight
                            | PrimId::Shipout),
                        ) => {
                            self.math_box_primitive(prim, l, st, span);
                        }
                        Some(prim) => {
                            // An assignment or other command with no math meaning: carry it
                            // out and drop whatever it would typeset.
                            let prev = self.in_math;
                            let _ = self.dispatch_primitive(prim, id, span);
                            self.in_math = prev;
                        }
                        None => {}
                    },
                    _ => {}
                }
            }
        }
        None
    }

    /// The class a field would get as a noad (for amsmath's `\binrel@`).
    fn field_class(&self, f: &MathField) -> Option<NoadKind> {
        match f {
            MathField::List(items) if items.len() == 1 => match &items[0] {
                MathItem::Noad(n) => Some(n.kind.clone()),
                _ => None,
            },
            _ => None,
        }
    }

    /// Scan `toks` (an argument read without expansion) as a math group.
    fn scan_tokens_as_group(&mut self, mut toks: Vec<Token>, st: &mut MathState) -> Vec<MathItem> {
        toks.push(Token::new(
            TokenKind::Char {
                ch: '}',
                cat: CatCode::EndGroup,
            },
            SourceSpan::default(),
        ));
        self.push_tokens(toks);
        self.scan_math_group(st)
    }

    /// A delimiter given as macro-argument tokens (`\genfrac`'s first two arguments).
    fn delimiter_from_tokens(&mut self, toks: Vec<Token>) -> Delimiter {
        if toks.is_empty() {
            return Delimiter::NULL;
        }
        let mut toks = toks;
        toks.push(Token::new(TokenKind::ControlSeq(self.frozen_relax_cs), SourceSpan::default()));
        self.push_tokens(toks);
        let d = self.scan_math_delimiter();
        // Drop what is left of the argument, up to the marker.
        while let Some(t) = self.next_raw_token() {
            if matches!(t.kind, TokenKind::ControlSeq(id) if id == self.frozen_relax_cs) {
                break;
            }
        }
        d
    }

    /// A siunitx unit in math mode: `\mathrm{...}` characters, units separated by `\,`
    /// (`inter-unit-product`); characters the roman font lacks stay text.
    fn si_unit_item(&self, unit: String, span: SourceSpan) -> MathItem {
        if !unit.chars().all(|c| c.is_ascii_alphanumeric() || c == ' ') {
            return self.text_item_from(unit, span);
        }
        let mut items = Vec::with_capacity(unit.len());
        for c in unit.chars() {
            if c == ' ' {
                items.push(MathItem::Glue {
                    spec: MathEnv::default().thin_mu_skip,
                    kind: MathGlueKind::Mu,
                });
            } else {
                items.push(MathItem::ord_char(MathChar::new(fam::RM, c as u8), span));
            }
        }
        self.group_item(items, span)
    }

    fn text_item_from(&self, text: String, span: SourceSpan) -> MathItem {
        let font = self.eqtb.font();
        MathItem::noad(
            NoadKind::Ord,
            MathField::Text(Box::new(MathText {
                text,
                font: FontKey::styled(FontStyle::Roman, font.size_sp),
                scales_with_style: true,
            })),
            span,
        )
    }

    fn math_smallcaps_item(&mut self, span: SourceSpan) -> MathItem {
        let raw = self.read_raw_box_or_word_tokens();
        let exp = self.expand_token_vec(raw);
        let txt = self.tokens_to_plain_text(&exp);
        let base_sz = self.eqtb.font().size_sp;
        let small_sz = Scaled::round_xn_over_d(base_sz.sp(), 800, 1000);
        let chars: Vec<char> = txt.chars().collect();
        let mut segments: Vec<MathItem> = Vec::new();
        let mut i = 0usize;
        while i < chars.len() {
            if chars[i].is_ascii_lowercase() {
                let start = i;
                while i < chars.len() && chars[i].is_ascii_lowercase() {
                    i += 1;
                }
                let run: String = chars[start..i]
                    .iter()
                    .map(|c| c.to_ascii_uppercase())
                    .collect();
                segments.push(MathItem::noad(
                    NoadKind::Ord,
                    MathField::Text(Box::new(MathText {
                        text: run,
                        font: FontKey::styled(FontStyle::Roman, small_sz),
                        scales_with_style: false,
                    })),
                    span,
                ));
            } else {
                let start = i;
                while i < chars.len() && !chars[i].is_ascii_lowercase() {
                    i += 1;
                }
                let run: String = chars[start..i].iter().collect();
                segments.push(MathItem::noad(
                    NoadKind::Ord,
                    MathField::Text(Box::new(MathText {
                        text: run,
                        font: FontKey::styled(FontStyle::Roman, base_sz),
                        scales_with_style: false,
                    })),
                    span,
                ));
            }
        }
        if segments.len() == 1 {
            segments.pop().unwrap()
        } else {
            MathItem::noad(NoadKind::Ord, MathField::List(segments), span)
        }
    }

    /// siunitx `\num`: digits in the roman family, `\pm`, `e` exponents as `\times 10^{...}`.
    fn push_si_number(&mut self, raw: &str, l: &mut MList, span: SourceSpan) {
        let s = raw.trim().replace("+-", "\u{00b1}").replace("\\pm", "\u{00b1}");
        let (mantissa, exp) = match s.find(|c| c == 'e' || c == 'E') {
            Some(i) if !s[..i].trim().is_empty() && !s[i + 1..].trim().is_empty() => {
                (s[..i].trim().to_string(), Some(s[i + 1..].trim().trim_start_matches('+').to_string()))
            }
            _ => (s.clone(), None),
        };
        let st = MathState::new(false);
        for ch in mantissa.chars() {
            match ch {
                '\u{00b1}' => l.noad(NoadKind::Bin, char_field(fam::SY, 0x06), span),
                '-' => l.noad(NoadKind::Bin, char_field(fam::SY, 0x00), span),
                c if c.is_whitespace() => {}
                c => {
                    let (kind, mc) = resolve_mathchar(latex_mathcode(c), &st);
                    l.noad(kind, MathField::Char(mc), span);
                }
            }
        }
        if let Some(e) = exp {
            l.noad(NoadKind::Bin, char_field(fam::SY, 0x02), span);
            l.noad(NoadKind::Ord, char_field(fam::RM, b'1'), span);
            let mut ten = Noad::new(NoadKind::Ord, char_field(fam::RM, b'0'), span);
            let sup: Vec<MathItem> = e
                .chars()
                .filter_map(|c| match c {
                    '-' => Some(MathItem::noad(NoadKind::Bin, char_field(fam::SY, 0x00), span)),
                    c if c.is_ascii_digit() => Some(MathItem::ord_char(MathChar::new(fam::RM, c as u8), span)),
                    _ => None,
                })
                .collect();
            ten.sup = collapse_field(sup);
            l.push(MathItem::Noad(ten));
        }
    }

    /// The physics package's bracket and derivative commands (physics.sty).
    fn physics_macro(&mut self, name: &str, l: &mut MList, st: &mut MathState, span: SourceSpan) {
        let star = self.consume_optional_star();
        let arg_list = |me: &mut Self, st: &mut MathState| match me.scan_math_field(st) {
            MathField::List(v) => v,
            MathField::Empty => Vec::new(),
            f => vec![MathItem::noad(NoadKind::Ord, f, span)],
        };
        let d = |n: &str| lookup(MATH_DELIMITERS, n).map_or(Delimiter::NULL, |v| Delimiter::from_code(v & 0xFF_FFFF));
        // `\left<l> ... \middle ... \right<r>` as an Inner noad.
        let lr = |left: Delimiter, parts: Vec<Vec<MathItem>>, mids: &[Delimiter], right: Delimiter| {
            let mut items = vec![MathItem::noad(NoadKind::Left(left), MathField::Empty, span)];
            for (i, p) in parts.into_iter().enumerate() {
                if i > 0 {
                    items.push(MathItem::noad(NoadKind::Middle(mids[i - 1]), MathField::Empty, span));
                }
                items.push(MathItem::noad(NoadKind::Ord, MathField::List(p), span));
            }
            items.push(MathItem::noad(NoadKind::Right(right), MathField::Empty, span));
            MathItem::noad(NoadKind::Inner, MathField::List(items), span)
        };
        // physics `\argopen`/`\argclose`: `\mathopen{}\mathclose\bgroup\left ... \right\egroup`.
        let arg_group = |inner: MathItem, l: &mut MList| {
            l.noad(NoadKind::Open, MathField::List(Vec::new()), span);
            l.noad(NoadKind::Close, MathField::List(vec![inner]), span);
        };
        let diffd = || MathItem::noad(NoadKind::Ord, char_field(fam::RM, b'd'), span);
        match name {
            "abs" | "absolutevalue" | "norm" => {
                let x = arg_list(self, st);
                let (a, b) = if name == "norm" { (d("lVert"), d("rVert")) } else { (d("lvert"), d("rvert")) };
                if star {
                    l.noad(NoadKind::Open, MathField::Char(a.small), span);
                    l.noad(NoadKind::Ord, MathField::List(x), span);
                    l.noad(NoadKind::Close, MathField::Char(b.small), span);
                } else {
                    arg_group(lr(a, vec![x], &[], b), l);
                }
            }
            "ket" => {
                let x = arg_list(self, st);
                l.push(lr(d("lvert"), vec![x], &[], d("rangle")));
            }
            "bra" => {
                let x = arg_list(self, st);
                l.push(lr(d("langle"), vec![x], &[], d("rvert")));
            }
            "braket" | "ip" | "innerproduct" => {
                let a = arg_list(self, st);
                let b = if self.peek_is_begin_group() { arg_list(self, st) } else { a.clone() };
                l.push(lr(d("langle"), vec![a, b], &[d("vert")], d("rangle")));
            }
            "ketbra" | "dyad" | "outerproduct" => {
                let a = arg_list(self, st);
                let b = if self.peek_is_begin_group() { arg_list(self, st) } else { a.clone() };
                l.push(lr(d("lvert"), vec![a, Vec::new(), b], &[d("rangle"), d("langle")], d("rvert")));
            }
            "ev" | "expval" | "expectationvalue" => {
                let a = arg_list(self, st);
                if self.peek_is_begin_group() {
                    let psi = arg_list(self, st);
                    l.push(lr(d("langle"), vec![psi.clone(), a, psi], &[d("vert"), d("vert")], d("rangle")));
                } else {
                    l.push(lr(d("langle"), vec![a], &[], d("rangle")));
                }
            }
            "mel" | "matrixel" | "matrixelement" => {
                let a = arg_list(self, st);
                let op = arg_list(self, st);
                let b = arg_list(self, st);
                l.push(lr(d("langle"), vec![a, op, b], &[d("vert"), d("vert")], d("rangle")));
            }
            "qty" | "quantity" => {
                // `\qty(...)`, `\qty[...]`, `\qty{...}`, `\qty|...|`.
                let Some(t) = self.next_raw_token() else { return };
                let (open, close_ch) = match t.kind {
                    TokenKind::Char { ch: '(', .. } => (Delimiter::from_code(0x028300), ')'),
                    TokenKind::Char { ch: '[', .. } => (Delimiter::from_code(0x05B302), ']'),
                    TokenKind::Char { ch: '|', .. } => (d("lvert"), '|'),
                    TokenKind::Char { cat: CatCode::BeginGroup, .. } => {
                        let x = self.scan_math_group(st);
                        l.push(lr(d("lbrace"), vec![x], &[], d("rbrace")));
                        return;
                    }
                    _ => {
                        self.back_input(t);
                        l.noad(NoadKind::Open, char_field(0, b'('), span);
                        l.noad(NoadKind::Close, char_field(0, b')'), span);
                        return;
                    }
                };
                let close = match close_ch {
                    ')' => Delimiter::from_code(0x029301),
                    ']' => Delimiter::from_code(0x05D303),
                    _ => d("rvert"),
                };
                let x = self.scan_until_char(close_ch, st);
                l.push(lr(open, vec![x], &[], close));
            }
            "dd" | "differential" => {
                let order = self.try_read_bracket_tokens();
                let mut dnoad = diffd();
                if let (Some(o), MathItem::Noad(n)) = (order, &mut dnoad) {
                    let s = self.tokens_to_plain_text(&o);
                    n.sup = collapse_field(Self::digits_items(&s, span));
                }
                if self.peek_is_begin_group() {
                    let x = arg_list(self, st);
                    let mut items = vec![dnoad];
                    items.extend(x);
                    l.noad(NoadKind::Inner, MathField::List(items), span);
                } else {
                    l.push(dnoad);
                }
            }
            "dv" | "derivative" | "pdv" | "partialderivative" | "pderivative" => {
                let order = self
                    .try_read_bracket_tokens()
                    .map(|o| self.tokens_to_plain_text(&o));
                let first = arg_list(self, st);
                let second = if self.peek_is_begin_group() { Some(arg_list(self, st)) } else { None };
                let sym_field = if name == "dv" || name == "derivative" {
                    char_field(fam::RM, b'd')
                } else {
                    char_field(fam::MI, 0x40)
                };
                let sym = || MathItem::noad(NoadKind::Ord, sym_field.clone(), span);
                let with_order = |mut it: MathItem| {
                    if let (Some(o), MathItem::Noad(n)) = (&order, &mut it) {
                        n.sup = collapse_field(Self::digits_items(o, span));
                    }
                    it
                };
                let (f, x) = match second {
                    Some(x) => (Some(first), x),
                    None => (None, first),
                };
                let mut num = vec![with_order(sym())];
                if let Some(f) = f {
                    num.extend(f);
                }
                let mut den = vec![sym()];
                let mut xs = x;
                if order.is_some() {
                    let base = MathItem::noad(NoadKind::Ord, MathField::List(std::mem::take(&mut xs)), span);
                    den.push(with_order(base));
                } else {
                    den.extend(xs);
                }
                let frac = MathItem::noad(
                    NoadKind::Fraction(Box::new(Fraction {
                        num,
                        den,
                        thickness: None,
                        left: Delimiter::NULL,
                        right: Delimiter::NULL,
                    })),
                    MathField::Empty,
                    span,
                );
                l.noad(NoadKind::Ord, MathField::List(vec![frac]), span);
            }
            "order" => {
                let x = arg_list(self, st);
                l.noad(NoadKind::Ord, char_field(fam::SY, b'O'), span);
                arg_group(lr(Delimiter::from_code(0x028300), vec![x], &[], Delimiter::from_code(0x029301)), l);
            }
            _ => {}
        }
    }

    /// physics.sty's `\trigbraces` (`\sin`, `\log`, ...: `m o d()`) and `\opbraces`
    /// (`\exp`, `\det`, `\Pr`: `m g o d()`): an argument right after the operator becomes an
    /// auto-sized `\argopen ... \argclose` group (`\mathopen{}\mathclose\bgroup\left`...).
    fn physics_operator_braces(&mut self, name: &str, l: &mut MList, st: &mut MathState, span: SourceSpan) {
        let trig = matches!(
            name,
            "sin" | "cos" | "tan" | "csc" | "sec" | "cot" | "arcsin" | "arccos" | "arctan"
                | "sinh" | "cosh" | "tanh" | "coth" | "log" | "ln"
        );
        let op = matches!(name, "exp" | "det" | "Pr");
        if !trig && !op {
            return;
        }
        let d = |code: u32| Delimiter::from_code(code);
        let group = |me: &mut Self, l: &mut MList, open: Delimiter, close: Delimiter, items: Vec<MathItem>, braced: bool| {
            let body = if braced {
                // `{#9}` in `\fbraces`.
                vec![me.group_item(items, span)]
            } else {
                items
            };
            let mut inner = vec![MathItem::noad(NoadKind::Left(open), MathField::Empty, span)];
            inner.extend(body);
            inner.push(MathItem::noad(NoadKind::Right(close), MathField::Empty, span));
            l.noad(NoadKind::Open, MathField::List(Vec::new()), span);
            l.noad(
                NoadKind::Close,
                MathField::List(vec![MathItem::noad(NoadKind::Inner, MathField::List(inner), span)]),
                span,
            );
        };
        let Some(t) = self.next_raw_token() else { return };
        match t.kind {
            TokenKind::Char { ch: '(', .. } => {
                let items = self.scan_until_char(')', st);
                group(self, l, d(0x028300), d(0x029301), items, op);
            }
            TokenKind::Char { ch: '[', .. } => {
                let opt = self.scan_until_char(']', st);
                if op {
                    group(self, l, d(0x05B302), d(0x05D303), opt, true);
                    return;
                }
                // `\trigbraces`: `#1^{#2}\argopen(#3\argclose)`, or `#1 [#2]` without `(`.
                let Some(t2) = self.next_raw_token() else { return };
                if matches!(t2.kind, TokenKind::Char { ch: '(', .. }) {
                    if let Some(MathItem::Noad(n)) = l.items.last_mut() {
                        n.sup = collapse_field(opt);
                    }
                    let items = self.scan_until_char(')', st);
                    group(self, l, d(0x028300), d(0x029301), items, false);
                } else {
                    self.back_input(t2);
                    l.noad(NoadKind::Open, char_field(fam::RM, b'['), span);
                    l.items.extend(opt);
                    l.noad(NoadKind::Close, char_field(fam::RM, b']'), span);
                }
            }
            TokenKind::Char { cat: CatCode::BeginGroup, .. } if op => {
                let items = self.scan_math_group(st);
                let lb = lookup(MATH_DELIMITERS, "lbrace").map_or(Delimiter::NULL, |v| d(v & 0xFF_FFFF));
                let rb = lookup(MATH_DELIMITERS, "rbrace").map_or(Delimiter::NULL, |v| d(v & 0xFF_FFFF));
                group(self, l, lb, rb, items, true);
            }
            _ => self.back_input(t),
        }
    }

    /// `{...}` around `items` as a math list item (§1186: a lone Ord stays itself).
    fn group_item(&self, mut items: Vec<MathItem>, span: SourceSpan) -> MathItem {
        if items.len() == 1 {
            if let MathItem::Noad(n) = &items[0] {
                if (n.kind == NoadKind::Ord && n.sup.is_empty() && n.sub.is_empty())
                    || matches!(n.kind, NoadKind::Accent(_))
                {
                    return items.pop().unwrap_or_else(|| empty_ord(span));
                }
            }
        }
        MathItem::noad(NoadKind::Ord, MathField::List(items), span)
    }

    fn digits_items(s: &str, span: SourceSpan) -> Vec<MathItem> {
        let st = MathState::new(false);
        s.trim()
            .chars()
            .filter(|c| !c.is_whitespace())
            .map(|c| {
                let (kind, mc) = resolve_mathchar(latex_mathcode(c), &st);
                MathItem::noad(kind, MathField::Char(mc), span)
            })
            .collect()
    }

    /// Math material up to the character `close` at group level 0 (physics `\qty(...)`).
    fn scan_until_char(&mut self, close: char, st: &mut MathState) -> Vec<MathItem> {
        let mut toks = Vec::new();
        let mut depth = 0i32;
        while let Some(t) = self.next_raw_token() {
            match t.kind {
                TokenKind::Char { cat: CatCode::BeginGroup, .. } => depth += 1,
                TokenKind::Char { cat: CatCode::EndGroup, .. } => depth -= 1,
                TokenKind::Char { ch, .. } if ch == close && depth == 0 => break,
                _ => {}
            }
            toks.push(t);
        }
        self.scan_tokens_as_group(toks, st)
    }

    /// Parse `xy`-pic `\ar@[style][dir]^{sup}_{sub}` inside `\xymatrix{...}` or math mode.
    fn scan_xypic_arrow(&mut self, l: &mut MList, st: &mut MathState, span: SourceSpan) {
        let mut dir = String::new();
        let mut sup_items: Vec<MathItem> = Vec::new();
        let mut sub_items: Vec<MathItem> = Vec::new();
        let mut guard = 0usize;

        while guard < 64 {
            guard += 1;
            let Some(tok) = self.next_raw_token() else {
                break;
            };
            match tok.kind {
                TokenKind::Char {
                    cat: CatCode::Space,
                    ..
                } => continue,
                TokenKind::Char { ch: '@', .. } => {
                    let Some(m) = self.next_raw_token() else {
                        break;
                    };
                    if self.is_begin_group_token(&m) {
                        let _ = self.read_balanced_group_already_opened();
                    } else if let TokenKind::Char { ch, .. } = m.kind {
                        let close = match ch {
                            '/' => Some('/'),
                            '(' => Some(')'),
                            '<' => Some('>'),
                            _ => None,
                        };
                        if let Some(cl) = close {
                            let mut d = 0i32;
                            while let Some(t2) = self.next_raw_token() {
                                match t2.kind {
                                    TokenKind::Char { cat: CatCode::BeginGroup, .. } => d += 1,
                                    TokenKind::Char { cat: CatCode::EndGroup, .. } => d = (d - 1).max(0),
                                    TokenKind::Char { ch: c2, .. } if c2 == cl && d == 0 => break,
                                    _ => {}
                                }
                            }
                        }
                    }
                }
                TokenKind::Char { ch: '[', .. } => {
                    let mut d = 0i32;
                    let mut buf = String::new();
                    while let Some(t2) = self.next_raw_token() {
                        match t2.kind {
                            TokenKind::Char { cat: CatCode::BeginGroup, .. } => d += 1,
                            TokenKind::Char { cat: CatCode::EndGroup, .. } => d = (d - 1).max(0),
                            TokenKind::Char { ch: ']', .. } if d == 0 => break,
                            TokenKind::Char { ch: c2, .. } if !c2.is_whitespace() => buf.push(c2),
                            _ => {}
                        }
                    }
                    dir = buf;
                }
                TokenKind::Char { ch: '"', .. } => {
                    while let Some(t2) = self.next_raw_token() {
                        if matches!(t2.kind, TokenKind::Char { ch: '"', .. }) {
                            break;
                        }
                    }
                }
                TokenKind::Char {
                    cat: CatCode::Superscript | CatCode::Subscript,
                    ..
                }
                | TokenKind::Char { ch: '^' | '_' | '|', .. } => {
                    let is_sub = matches!(
                        tok.kind,
                        TokenKind::Char { cat: CatCode::Subscript, .. }
                            | TokenKind::Char { ch: '_', .. }
                    );
                    // Optional xy-pic label placement modifier: `-`, `.`, `!`, or `(0.5)`
                    loop {
                        let Some(p) = self.next_raw_token() else {
                            break;
                        };
                        match p.kind {
                            TokenKind::Char { cat: CatCode::Space, .. } => continue,
                            TokenKind::Char { ch: '-' | '.' | '!', .. } => continue,
                            TokenKind::Char { ch: '(', .. } => {
                                while let Some(t2) = self.next_raw_token() {
                                    if matches!(t2.kind, TokenKind::Char { ch: ')', .. }) {
                                        break;
                                    }
                                }
                                continue;
                            }
                            _ => {
                                self.back_input(p);
                                break;
                            }
                        }
                    }
                    // Read the label token or braced group
                    let mut lbl_toks = Vec::new();
                    while let Some(lt) = self.next_raw_token() {
                        if matches!(lt.kind, TokenKind::Char { cat: CatCode::Space, .. }) {
                            continue;
                        }
                        if self.is_begin_group_token(&lt) {
                            lbl_toks = self.read_balanced_group_already_opened();
                        } else {
                            lbl_toks.push(lt);
                        }
                        break;
                    }
                    if !lbl_toks.is_empty() {
                        let scanned = self.scan_tokens_as_group(lbl_toks, st);
                        if is_sub {
                            sub_items.extend(scanned);
                        } else {
                            sup_items.extend(scanned);
                        }
                    }
                }
                _ => {
                    self.back_input(tok);
                    break;
                }
            }
        }

        let is_right = !dir.is_empty() && dir.chars().all(|c| c == 'r');
        let is_left = !dir.is_empty() && dir.chars().all(|c| c == 'l');
        if is_right || is_left {
            let sym = if is_left {
                MathChar::new(fam::SY, 0x20)
            } else {
                MathChar::new(fam::SY, 0x21)
            };
            let mut op = Noad::new(NoadKind::Op(Limits::Limits), MathField::Char(sym), span);
            if !sup_items.is_empty() {
                op.sup = collapse_field(sup_items);
            }
            if !sub_items.is_empty() {
                op.sub = collapse_field(sub_items);
            }
            l.noad(NoadKind::Rel, MathField::List(vec![MathItem::Noad(op)]), span);
        } else {
            if !sup_items.is_empty() || !sub_items.is_empty() {
                let mut op = Noad::new(NoadKind::Ord, MathField::Empty, span);
                if !sup_items.is_empty() {
                    op.sup = collapse_field(sup_items);
                }
                if !sub_items.is_empty() {
                    op.sub = collapse_field(sub_items);
                }
                l.push(MathItem::Noad(op));
            }
        }
    }

    /// Parse `tikz-cd` `\arrow[...]` / `\arrow{r}{f}` / `\rar[...]` inside `tikzcd` or math mode.
    fn scan_tikzcd_arrow(&mut self, cmd: &str, l: &mut MList, st: &mut MathState, span: SourceSpan) {
        let mut is_left = cmd.starts_with('l');
        let mut is_right = cmd.starts_with('r') || cmd == "arrow";
        let mut label_toks: Vec<Token> = Vec::new();

        if let Some(opt_toks) = self.try_read_bracket_tokens() {
            let opt_txt = self.tokens_to_plain_text(&opt_toks);
            for part in opt_txt.split(',') {
                let t = part.trim();
                if t == "l" || t == "ll" || t == "leftarrow" {
                    is_left = true;
                    is_right = false;
                } else if !t.is_empty() && t.chars().all(|c| matches!(c, 'd' | 'u')) {
                    is_left = false;
                    is_right = false;
                }
            }
            // Extract quoted `"label"` tokens from `[r, "f"']` if present
            let mut in_q = false;
            for t in opt_toks {
                if matches!(t.kind, TokenKind::Char { ch: '"', .. }) {
                    if in_q {
                        break;
                    }
                    in_q = true;
                    continue;
                }
                if in_q {
                    label_toks.push(t);
                }
            }
        }

        if cmd == "arrow" && self.peek_is_begin_group() {
            let dir_toks = self.read_macro_arg();
            let d_s = self.tokens_to_plain_text(&dir_toks);
            let dt = d_s.trim();
            is_left = !dt.is_empty() && dt.chars().all(|c| c == 'l');
            is_right = !dt.is_empty() && dt.chars().all(|c| c == 'r');
            let _ = self.try_read_bracket_tokens();
            if self.peek_is_begin_group() {
                label_toks = self.read_macro_arg();
                let _ = self.try_read_bracket_tokens();
            }
        }

        let sup_items = if label_toks.is_empty() {
            Vec::new()
        } else {
            self.scan_tokens_as_group(label_toks, st)
        };

        if is_right || is_left {
            let sym = if is_left {
                MathChar::new(fam::SY, 0x20)
            } else {
                MathChar::new(fam::SY, 0x21)
            };
            let mut op = Noad::new(NoadKind::Op(Limits::Limits), MathField::Char(sym), span);
            if !sup_items.is_empty() {
                op.sup = collapse_field(sup_items);
            }
            l.noad(NoadKind::Rel, MathField::List(vec![MathItem::Noad(op)]), span);
        } else if !sup_items.is_empty() {
            let mut op = Noad::new(NoadKind::Ord, MathField::Empty, span);
            op.sup = collapse_field(sup_items);
            l.push(MathItem::Noad(op));
        }
    }

    pub(crate) fn expand_repeat_col_spec(spec: &str) -> String {
        let mut out = String::with_capacity(spec.len() + 8);
        let mut chars = spec.chars().peekable();
        while let Some(ch) = chars.next() {
            if ch == '*' && out.len() < 512 {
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
                let mut sub = String::new();
                if matches!(chars.peek(), Some('{')) {
                    chars.next();
                    let mut d = 1i32;
                    while let Some(c2) = chars.next() {
                        if c2 == '{' {
                            d += 1;
                            sub.push(c2);
                        } else if c2 == '}' {
                            d -= 1;
                            if d == 0 {
                                break;
                            }
                            sub.push(c2);
                        } else {
                            sub.push(c2);
                        }
                    }
                }
                let rep = n_str.trim().parse::<usize>().unwrap_or(1).min(64);
                let expanded_sub = Self::expand_repeat_col_spec(&sub);
                for _ in 0..rep {
                    if out.len() + expanded_sub.len() > 1024 {
                        break;
                    }
                    out.push_str(&expanded_sub);
                }
            } else {
                out.push(ch);
            }
        }
        out
    }
}

fn negate_mu(g: GlueSpec) -> GlueSpec {
    GlueSpec {
        width: -g.width,
        stretch: -g.stretch,
        shrink: -g.shrink,
        ..g
    }
}

/// `\thinmuskip` & co. as set, or LaTeX's value when the layer has not set it.
trait OrDefault {
    fn max_or(self, d: GlueSpec) -> GlueSpec;
}

impl OrDefault for GlueSpec {
    fn max_or(self, d: GlueSpec) -> GlueSpec {
        if self == GlueSpec::ZERO {
            d
        } else {
            self
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use ferritex_core::eqtb::{Eqtb, FontStyle, MacroArena, SkipReg};
    use ferritex_core::interner::SymbolInterner;
    use ferritex_core::scaled::Scaled;
    use ferritex_core::HyphenationDict;
    use ferritex_fonts::FontSystem;
    use ferritex_vfs::MemoryVfs;

    use crate::vm::{Severity, StomachCommand, TexVm};

    #[test]
    fn math_size_switches_do_not_leak_font_or_baselineskip_from_eqtb() {
        let vfs = MemoryVfs::new();
        let eqtb = Eqtb::new();
        let mut interner = SymbolInterner::new();
        let mut macros = MacroArena::new();
        let mut fonts = FontSystem::load_from_vfs(&vfs);
        let mut hyphen = HyphenationDict::new();

        let src = br#"\documentclass[11pt]{article}
\usepackage{amsmath}
\newcommand\lsim{\mathrel{\rlap{\lower4pt\hbox{\hskip1pt$\sim$}}\raise1pt\hbox{$<$}}}
\begin{document}
\count0=7
\def\outerval{OUTER}
BEFORE
$d_{{\rm {\tiny fl}}}$
MID1
\begin{equation}
\ddot{d}_{{\rm {\tiny fl}}}-c^{2}_{\gamma}\nabla^{2}d_{{\rm {\tiny fl}}}=\nabla^{2}\Phi_{+}\,.
\end{equation}
MID2
\begin{align}
\count0=99 x_{{\tiny 0}} &= 1 + \the\count0 \\
y &= \the\count0
\end{align}
MID3
$\text{\tiny tiny text}$
MID4
$\left( \count0=55 \def\outerval{INNER} x \right)$
MID5:\the\count0:\outerval:$\Delta z \lsim 0.1$
AFTER
\end{document}
"#;

        let mut vm = TexVm::new(eqtb, &mut interner, &mut macros, &mut fonts, &mut hyphen, &vfs);
        vm.mount_main_source(Arc::from(&src[..]), 0, 1);

        let expected_size = Scaled::from_pt_f64(10.95);
        let expected_bls = Scaled::from_pt_f64(13.6);
        let mut body_chars: Vec<(char, Scaled, FontStyle, Scaled, u32)> = Vec::new();
        let mut out_text = String::new();

        while let Some(cmd) = vm.next_stomach_command() {
            match cmd {
                StomachCommand::Char { ch, font, .. } => {
                    out_text.push(ch);
                    body_chars.push((
                        ch,
                        font.size_sp,
                        font.style,
                        vm.eqtb.skip(SkipReg::BASELINESKIP).width,
                        vm.eqtb.group_level(),
                    ));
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
        assert!(errors.is_empty(), "unexpected VM errors: {errors:?}");

        // `\tiny` directly in math mode (4 occurrences: 1 inline, 2 in equation, 1 in align)
        // emits a LaTeX font warning, whereas `\text{\tiny tiny text}` is in text mode (no warning).
        let tiny_warnings = vm
            .diagnostics
            .iter()
            .filter(|d| {
                d.severity == Severity::Warning
                    && d.message == "Command \\tiny invalid in math mode"
            })
            .count();
        assert_eq!(
            tiny_warnings, 4,
            "expected 4 math-mode \\tiny warnings, got {tiny_warnings}: {:?}",
            vm.diagnostics
        );

        assert!(
            out_text.contains("BEFORE")
                && out_text.contains("MID1")
                && out_text.contains("MID2")
                && out_text.contains("MID3")
                && out_text.contains("MID4")
                && out_text.contains("MID5:7:OUTER:")
                && out_text.contains("AFTER"),
            "unexpected body text output: {out_text}"
        );

        let base_group = body_chars[0].4;
        for &(ch, sz, style, bls, glvl) in &body_chars {
            assert_eq!(
                sz, expected_size,
                "body char '{ch}' font size leaked: got {}pt, expected 10.95pt",
                sz.to_pt_f64()
            );
            assert_eq!(
                style,
                FontStyle::Roman,
                "body char '{ch}' font style leaked: got {style:?}"
            );
            assert_eq!(
                bls, expected_bls,
                "body char '{ch}' baselineskip leaked: got {}pt, expected 13.6pt",
                bls.to_pt_f64()
            );
            assert_eq!(
                glvl, base_group,
                "Eqtb group_level drifted at body char '{ch}': got {glvl}, expected {base_group}"
            );
        }
    }
}
