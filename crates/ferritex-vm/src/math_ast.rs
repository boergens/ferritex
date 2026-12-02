use ferritex_core::{FontStyle, Scaled, SourceSpan};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MathAccentKind {
    Hat,
    Tilde,
    Bar,
    Vec,
    Dot,
    Acute,
    Grave,
    Ddot,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum MathAtomKind {
    Ord(char),
    RomanChar(char),
    BoldChar(char),
    Symbol(&'static str),
    BigOp(&'static str),
    BinOp(&'static str),
    RelOp(&'static str),
    OpenDelim(char),
    CloseDelim(char),
    Punct(char),
    OperatorName(String),
    Space(Scaled),
    Frac {
        num: Vec<MathNode>,
        den: Vec<MathNode>,
        has_rule: bool,
        left_delim: Option<char>,
        right_delim: Option<char>,
    },
    Sqrt {
        radicand: Vec<MathNode>,
    },
    Accent {
        kind: MathAccentKind,
        base: Vec<MathNode>,
    },
    Matrix {
        rows: Vec<Vec<Vec<MathNode>>>,
        left_delim: Option<char>,
        right_delim: Option<char>,
    },
    Group(Vec<MathNode>),
    Styled {
        style: FontStyle,
        inner: Vec<MathNode>,
    },
    Text(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct MathAtom {
    pub kind: MathAtomKind,
    pub span: SourceSpan,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct MathNode {
    pub nucleus: MathAtom,
    pub sup: Option<Vec<MathNode>>,
    pub sub: Option<Vec<MathNode>>,
    pub span: SourceSpan,
}

/// Decodes a 15-bit Knuth `\mathchardef` / `\mathchar` code `("cfffss` -> `(class, fam, slot)`)
/// from `plain.tex` into a `MathAtomKind`.
pub fn decode_knuth_mathchar(mc: u16) -> MathAtomKind {
    let class = (mc >> 12) & 0x07;
    let fam = (mc >> 8) & 0x0f;
    let slot = (mc & 0xff) as u8;

    match (fam, slot) {
        // Family 0 (`cmr10`) uppercase Greek (`0x00..=0x0A`)
        (0, 0x00) => MathAtomKind::Symbol("\u{0393}"), // Gamma
        (0, 0x01) => MathAtomKind::Symbol("\u{0394}"), // Delta
        (0, 0x02) => MathAtomKind::Symbol("\u{0398}"), // Theta
        (0, 0x03) => MathAtomKind::Symbol("\u{039b}"), // Lambda
        (0, 0x04) => MathAtomKind::Symbol("\u{039e}"), // Xi
        (0, 0x05) => MathAtomKind::Symbol("\u{03a0}"), // Pi
        (0, 0x06) => MathAtomKind::Symbol("\u{03a3}"), // Sigma
        (0, 0x07) => MathAtomKind::Symbol("\u{03a5}"), // Upsilon
        (0, 0x08) => MathAtomKind::Symbol("\u{03a6}"), // Phi
        (0, 0x09) => MathAtomKind::Symbol("\u{03a8}"), // Psi
        (0, 0x0A) => MathAtomKind::Symbol("\u{03a9}"), // Omega

        // Family 1 (`cmmi10`) lowercase Greek & special math italic symbols
        (1, 0x0B) => MathAtomKind::Symbol("\u{03b1}"), // alpha
        (1, 0x0C) => MathAtomKind::Symbol("\u{03b2}"), // beta
        (1, 0x0D) => MathAtomKind::Symbol("\u{03b3}"), // gamma
        (1, 0x0E) => MathAtomKind::Symbol("\u{03b4}"), // delta
        (1, 0x0F) => MathAtomKind::Symbol("\u{03f5}"), // epsilon (lunate, as in cmmi)
        (1, 0x22) => MathAtomKind::Symbol("\u{03b5}"), // varepsilon
        (1, 0x10) => MathAtomKind::Symbol("\u{03b6}"), // zeta
        (1, 0x11) => MathAtomKind::Symbol("\u{03b7}"), // eta
        (1, 0x12) => MathAtomKind::Symbol("\u{03b8}"), // theta
        (1, 0x23) => MathAtomKind::Symbol("\u{03d1}"), // vartheta
        (1, 0x13) => MathAtomKind::Symbol("\u{03b9}"), // iota
        (1, 0x14) => MathAtomKind::Symbol("\u{03ba}"), // kappa
        (1, 0x15) => MathAtomKind::Symbol("\u{03bb}"), // lambda
        (1, 0x16) => MathAtomKind::Symbol("\u{03bc}"), // mu
        (1, 0x17) => MathAtomKind::Symbol("\u{03bd}"), // nu
        (1, 0x18) => MathAtomKind::Symbol("\u{03be}"), // xi
        (1, 0x19) => MathAtomKind::Symbol("\u{03c0}"), // pi
        (1, 0x24) => MathAtomKind::Symbol("\u{03d6}"), // varpi
        (1, 0x1A) => MathAtomKind::Symbol("\u{03c1}"), // rho
        (1, 0x25) => MathAtomKind::Symbol("\u{03f1}"), // varrho
        (1, 0x1B) => MathAtomKind::Symbol("\u{03c3}"), // sigma
        (1, 0x26) => MathAtomKind::Symbol("\u{03c2}"), // varsigma
        (1, 0x1C) => MathAtomKind::Symbol("\u{03c4}"), // tau
        (1, 0x1D) => MathAtomKind::Symbol("\u{03c5}"), // upsilon
        (1, 0x1E) => MathAtomKind::Symbol("\u{03d5}"), // phi (straight, as in cmmi)
        (1, 0x27) => MathAtomKind::Symbol("\u{03c6}"), // varphi
        (1, 0x1F) => MathAtomKind::Symbol("\u{03c7}"), // chi
        (1, 0x20) => MathAtomKind::Symbol("\u{03c8}"), // psi
        (1, 0x21) => MathAtomKind::Symbol("\u{03c9}"), // omega
        (1, 0x3A) => MathAtomKind::RomanChar('.'),
        (1, 0x3B) => MathAtomKind::Punct(','),
        (1, 0x3C) => MathAtomKind::RelOp("<"),
        (1, 0x3D) => MathAtomKind::RomanChar('/'),
        (1, 0x3E) => MathAtomKind::RelOp(">"),
        (1, 0x40) => MathAtomKind::Symbol("\u{2202}"), // partial
        (1, 0x60) => MathAtomKind::Symbol("\u{2113}"), // ell

        // Family 2 (`cmsy10`) operators, relations, arrows, set symbols
        (2, 0x00) => MathAtomKind::BinOp("\u{2212}"), // minus
        (2, 0x01) => MathAtomKind::BinOp("\u{22c5}"), // cdot
        (2, 0x02) => MathAtomKind::BinOp("\u{00d7}"), // times
        (2, 0x03) => MathAtomKind::BinOp("*"),
        (2, 0x06) => MathAtomKind::BinOp("\u{00b1}"), // pm
        (2, 0x07) => MathAtomKind::BinOp("\u{2213}"), // mp
        (2, 0x08) => MathAtomKind::BinOp("\u{2295}"), // oplus
        (2, 0x0A) => MathAtomKind::BinOp("\u{2297}"), // otimes
        (2, 0x0F) => MathAtomKind::BinOp("\u{2022}"), // bullet
        (2, 0x11) => MathAtomKind::RelOp("\u{2261}"), // equiv
        (2, 0x12) => MathAtomKind::RelOp("\u{2286}"), // subseteq
        (2, 0x13) => MathAtomKind::RelOp("\u{2287}"), // supseteq
        (2, 0x14) => MathAtomKind::RelOp("\u{2264}"), // leq
        (2, 0x15) => MathAtomKind::RelOp("\u{2265}"), // geq
        (2, 0x18) => MathAtomKind::RelOp("\u{223c}"), // sim
        (2, 0x19) => MathAtomKind::RelOp("\u{2248}"), // approx
        (2, 0x1A) => MathAtomKind::RelOp("\u{2282}"), // subset
        (2, 0x1B) => MathAtomKind::RelOp("\u{2283}"), // supset
        (2, 0x20) => MathAtomKind::RelOp("\u{2190}"), // leftarrow
        (2, 0x21) => MathAtomKind::RelOp("\u{2192}"), // rightarrow
        (2, 0x24) => MathAtomKind::RelOp("\u{2194}"), // leftrightarrow
        (2, 0x28) => MathAtomKind::RelOp("\u{21d0}"), // Leftarrow
        (2, 0x29) => MathAtomKind::RelOp("\u{21d2}"), // Rightarrow
        (2, 0x2C) => MathAtomKind::RelOp("\u{21d4}"), // Leftrightarrow
        (2, 0x2F) => MathAtomKind::RelOp("\u{221d}"), // propto
        (2, 0x30) => MathAtomKind::RomanChar('\''),   // prime
        (2, 0x31) => MathAtomKind::Symbol("\u{221e}"), // infty
        (2, 0x32) => MathAtomKind::RelOp("\u{2208}"), // in
        (2, 0x38) => MathAtomKind::Symbol("\u{2200}"), // forall
        (2, 0x39) => MathAtomKind::Symbol("\u{2203}"), // exists
        (2, 0x3B) => MathAtomKind::Symbol("\u{2205}"), // emptyset
        (2, 0x5B) => MathAtomKind::BinOp("\u{222a}"), // cup
        (2, 0x5C) => MathAtomKind::BinOp("\u{2229}"), // cap
        (2, 0x66) => MathAtomKind::OpenDelim('{'),
        (2, 0x67) => MathAtomKind::CloseDelim('}'),
        (2, 0x68) => MathAtomKind::OpenDelim('<'),
        (2, 0x69) => MathAtomKind::CloseDelim('>'),
        (2, 0x6A) => MathAtomKind::OpenDelim('|'),
        (2, 0x72) => MathAtomKind::Symbol("\u{2207}"), // nabla

        // Family 3 (`cmex10`) big operators
        (3, 0x50) => MathAtomKind::BigOp("\u{2211}"), // sum
        (3, 0x51) => MathAtomKind::BigOp("\u{220f}"), // prod
        (3, 0x52 | 0x48) => MathAtomKind::BigOp("\u{222b}"), // int / oint
        (3, 0x53) => MathAtomKind::BigOp("\u{22c3}"), // bigcup
        (3, 0x54) => MathAtomKind::BigOp("\u{22c2}"), // bigcap
        (3, 0x4C) => MathAtomKind::BigOp("\u{2295}"), // bigoplus
        (3, 0x4E) => MathAtomKind::BigOp("\u{2297}"), // bigotimes

        _ => {
            let ch = if (0x21..=0x7e).contains(&slot) {
                slot as char
            } else {
                '?'
            };
            match class {
                1 => MathAtomKind::BigOp("\u{2211}"),
                2 => MathAtomKind::BinOp("+"),
                3 => MathAtomKind::RelOp("="),
                4 => MathAtomKind::OpenDelim(ch),
                5 => MathAtomKind::CloseDelim(ch),
                6 => MathAtomKind::Punct(ch),
                _ => {
                    if ch.is_ascii_alphabetic() && fam == 1 {
                        MathAtomKind::Ord(ch)
                    } else {
                        MathAtomKind::RomanChar(ch)
                    }
                }
            }
        }
    }
}
