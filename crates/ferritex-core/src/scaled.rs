use core::fmt;
use core::ops::{Add, AddAssign, Neg, Sub, SubAssign};

// ---------------------------------------------------------------------------------------------
// TeX's fixed-point arithmetic (tex.web §99–§108, etex.ch "expressions"), reproduced exactly.
// Every function that can overflow returns `None` where TeX would set `arith_error`.
// ---------------------------------------------------------------------------------------------

/// `unity` (§101): 1.0 in scaled arithmetic.
pub const UNITY: i32 = 0o200000;
/// `two` (§101): 2.0 in scaled arithmetic.
pub const TWO: i32 = 0o400000;
/// `infinity` (§445): the largest positive integer TeX accepts.
pub const INFINITY: i32 = 0o17777777777;
/// `max_dimen` (§421): $2^{30}-1$ sp, the largest legal dimension.
pub const MAX_DIMEN: i32 = 0o7777777777;

/// `half` (§100): half of an integer, rounding odd values up.
#[inline]
pub const fn half(x: i32) -> i32 {
    if x & 1 != 0 {
        (x + 1) / 2
    } else {
        x / 2
    }
}

/// `round_decimals` (§102): converts the decimal fraction `.d0 d1 ... d(k-1)` (at most 17
/// digits, each `0..=9`) to the nearest scaled value in `0..=unity`.
pub fn round_decimals(digits: &[u8]) -> i32 {
    let mut a: i32 = 0;
    for &d in digits.iter().rev() {
        a = (a + d as i32 * TWO) / 10;
    }
    (a + 1) / 2
}

/// `print_scaled` (§103): appends `s` as a decimal with the fewest digits that read back as
/// `s` (at most five), e.g. `10.0`, `0.1`, `72.26999`. No unit is appended.
pub fn print_scaled(out: &mut String, s: i32) {
    let mut s = s as i64; // so that -2^31 can be negated
    if s < 0 {
        out.push('-');
        s = -s;
    }
    let ip = s / UNITY as i64;
    // print_int (§65) without allocating
    let mut buf = [0u8; 12];
    let mut n = buf.len();
    let mut v = ip;
    loop {
        n -= 1;
        buf[n] = b'0' + (v % 10) as u8;
        v /= 10;
        if v == 0 {
            break;
        }
    }
    for &b in &buf[n..] {
        out.push(b as char);
    }
    out.push('.');
    let mut s = 10 * (s % UNITY as i64) + 5;
    let mut delta: i64 = 10;
    loop {
        if delta > UNITY as i64 {
            s += 0o100000 - 50000; // round the last digit
        }
        out.push((b'0' + (s / UNITY as i64) as u8) as char);
        s = 10 * (s % UNITY as i64);
        delta *= 10;
        if s <= delta {
            break;
        }
    }
}

/// `mult_and_add` (§105): `n*x+y`, or `None` if the result exceeds `max_answer` in absolute value.
pub const fn mult_and_add(n: i32, x: i32, y: i32, max_answer: i32) -> Option<i32> {
    let (mut n, mut x, y, m) = (n as i64, x as i64, y as i64, max_answer as i64);
    if n < 0 {
        x = -x;
        n = -n;
    }
    if n == 0 {
        Some(y as i32)
    } else if x <= (m - y) / n && -x <= (m + y) / n {
        Some((n * x + y) as i32)
    } else {
        None
    }
}

/// `nx_plus_y` (§105): `n*x+y` for dimensions (limit $2^{30}-1$).
#[inline]
pub const fn nx_plus_y(n: i32, x: i32, y: i32) -> Option<i32> {
    mult_and_add(n, x, y, MAX_DIMEN)
}

/// `mult_integers` (§105): `n*x` for integers (limit $2^{31}-1$).
#[inline]
pub const fn mult_integers(n: i32, x: i32) -> Option<i32> {
    mult_and_add(n, x, 0, INFINITY)
}

/// `x_over_n` (§106): `x` divided by `n`, truncated towards zero, with TeX's remainder
/// (same sign as `x`). Division by zero gives `None`.
pub const fn x_over_n(x: i32, n: i32) -> Option<(i32, i32)> {
    if n == 0 {
        return None;
    }
    let (mut x, mut n) = (x as i64, n as i64);
    let mut negative = false;
    if n < 0 {
        x = -x;
        n = -n;
        negative = true;
    }
    let (q, mut r) = if x >= 0 { (x / n, x % n) } else { (-((-x) / n), -((-x) % n)) };
    if negative {
        r = -r;
    }
    // `-2^31 / -1` wraps like TeX's 32-bit integers (pdfTeX itself traps here).
    Some((q as i32, r as i32))
}

/// `xn_over_d` (§107): `x*n/d` truncated towards zero, for `0 <= n,d < 2^16`, together with the
/// remainder (same sign as `x`). `None` if the quotient reaches $2^{30}$ (`arith_error`).
pub const fn xn_over_d(x: i32, n: i32, d: i32) -> Option<(i32, i32)> {
    let positive = x >= 0;
    let p = (x as i64).abs() * n as i64;
    let d = d as i64;
    let (q, r) = (p / d, p % d);
    if q >= 0o10000000000 {
        return None;
    }
    if positive {
        Some((q as i32, r as i32))
    } else {
        Some((-q as i32, -r as i32))
    }
}

/// e-TeX `quotient`: `n/d` rounded to the nearest integer (halves away from zero);
/// `None` for division by zero.
pub const fn quotient(n: i32, d: i32) -> Option<i32> {
    if d == 0 {
        return None;
    }
    let negative = (d < 0) != (n < 0);
    let (n, d) = ((n as i64).abs(), (d as i64).abs());
    let mut a = n / d;
    let r = n - a * d;
    if 2 * r >= d {
        a += 1;
    }
    Some(if negative { -a } else { a } as i32)
}

/// e-TeX `fract`: `x*n/d` rounded to the nearest integer (halves away from zero), or `None`
/// if `d=0` or the result exceeds `max_answer` in absolute value.
pub const fn fract(x: i32, n: i32, d: i32, max_answer: i32) -> Option<i32> {
    if d == 0 {
        return None;
    }
    if x == 0 {
        return Some(0);
    }
    let negative = (x < 0) ^ (n < 0) ^ (d < 0);
    let num = (x as i64).unsigned_abs() as u128 * (n as i64).unsigned_abs() as u128;
    let d = (d as i64).unsigned_abs() as u128;
    let a = (2 * num + d) / (2 * d); // floor(xn/d + 1/2)
    if a > max_answer as u128 {
        return None;
    }
    let a = a as i64;
    Some(if negative { -a } else { a } as i32)
}

/// e-TeX `add_or_sub`: `x+y` (or `x-y`), or `None` if the result exceeds `max_answer`.
pub const fn add_or_sub(x: i32, y: i32, max_answer: i32, negative: bool) -> Option<i32> {
    let r = if negative { x as i64 - y as i64 } else { x as i64 + y as i64 };
    if r > max_answer as i64 || r < -(max_answer as i64) {
        None
    } else {
        Some(r as i32)
    }
}

/// Unit conversion ratios of §458 (`num`/`denom` per point), plus `pt` itself.
/// Keywords are matched by the scanner; this maps the canonical lower-case spelling.
pub const fn unit_ratio(unit: &[u8]) -> Option<(i32, i32)> {
    match unit {
        b"pt" => Some((1, 1)),
        b"in" => Some((7227, 100)),
        b"pc" => Some((12, 1)),
        b"cm" => Some((7227, 254)),
        b"mm" => Some((7227, 2540)),
        b"bp" => Some((7227, 7200)),
        b"dd" => Some((1238, 1157)),
        b"cc" => Some((14856, 1157)),
        _ => None,
    }
}

/// §458: scales the integer part `cur_val` and fraction `f` (in units of $2^{-16}$) by
/// `num/denom`, returning the new `(cur_val, f)`; `None` on overflow.
pub const fn convert_units(cur_val: i32, f: i32, num: i32, denom: i32) -> Option<(i32, i32)> {
    if num == 1 && denom == 1 {
        return Some((cur_val, f));
    }
    let Some((v, rem)) = xn_over_d(cur_val, num, denom) else {
        return None;
    };
    let f = ((num as i64 * f as i64 + 0o200000 * rem as i64) / denom as i64) as i32;
    Some((v + f / 0o200000, f % 0o200000))
}

/// `attach_fraction` (§453): `cur_val*unity+f`, or `None` if `cur_val >= 2^14`.
#[inline]
pub const fn attach_fraction(cur_val: i32, f: i32) -> Option<i32> {
    if cur_val >= 0o40000 {
        None
    } else {
        Some(cur_val * UNITY + f)
    }
}

/// Knuth's exact 32-bit fixed-point length unit: `1 pt = 65536 sp`.
/// Avoids floating-point drift across architectures (x86_64 vs wasm32).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Scaled(pub i32);

impl Scaled {
    pub const ZERO: Self = Self(0);
    pub const ONE_PT: Self = Self(65_536);
    pub const MAX_DIMEN: Self = Self(MAX_DIMEN); // < 16384 pt (TeX infinity guard)

    #[inline]
    pub const fn from_sp(sp: i32) -> Self {
        Self(sp)
    }

    #[inline]
    pub const fn sp(self) -> i32 {
        self.0
    }

    #[inline]
    pub const fn from_pt_int(pt: i32) -> Self {
        Self(pt.saturating_mul(65_536))
    }

    #[inline]
    pub fn from_pt_f64(pt: f64) -> Self {
        Self((pt * 65_536.0).round() as i32)
    }

    /// TeX's `xn_over_d` (§107): `x*n/d` truncated towards zero; on overflow the result is
    /// clamped to `±max_dimen` (callers that must report "Arithmetic overflow" use
    /// [`xn_over_d`] directly).
    #[inline]
    pub const fn xn_over_d(x: i32, n: i32, d: i32) -> Self {
        match xn_over_d(x, n, d) {
            Some((q, _)) => Self(q),
            None => Self(if x >= 0 { MAX_DIMEN } else { -MAX_DIMEN }),
        }
    }

    /// pdfTeX's `round_xn_over_d`: `x*num/den` rounded to the nearest integer (halves away
    /// from zero), as pdfTeX uses for character protrusion and font expansion amounts.
    #[inline]
    pub const fn round_xn_over_d(x: i32, num: i64, den: i64) -> Self {
        let prod = (x as i64) * num;
        let adjusted = if prod >= 0 {
            (prod + den / 2) / den
        } else {
            (prod - den / 2) / den
        };
        Self(adjusted as i32)
    }

    /// Exact TeX conversion of the decimal `int_part.frac_digits` in a physical `unit`
    /// (`pt`, `in`, `pc`, `cm`, `mm`, `bp`, `dd`, `cc`, `sp`), as `scan_dimen` does it
    /// (§452 `round_decimals`, §458 conversion, §453 `attach_fraction`).
    /// `None` for an unknown unit or a result that is too large.
    pub fn from_decimal_unit(int_part: i32, frac_digits: &[u8], unit: &[u8]) -> Option<Self> {
        let f = round_decimals(&frac_digits[..frac_digits.len().min(17)]);
        if unit == b"sp" {
            return Some(Self(int_part));
        }
        let (num, denom) = unit_ratio(unit)?;
        let (v, f) = convert_units(int_part, f, num, denom)?;
        attach_fraction(v, f).map(Self)
    }

    /// Parse a floating/decimal value in a TeX unit (`pt`, `mm`, `cm`, `in`, `bp`, `pc`, `dd`, `cc`, `sp`, `em`, `ex`).
    pub fn from_unit(value_f64: f64, unit: &str, em_sp: Self, ex_sp: Self) -> Option<Self> {
        let sp_f64 = match unit {
            "sp" => value_f64,
            "pt" => value_f64 * 65_536.0,
            "pc" => value_f64 * 12.0 * 65_536.0,
            "in" => value_f64 * 72.27 * 65_536.0,
            "bp" => value_f64 * (72.27 / 72.0) * 65_536.0,
            "cm" => value_f64 * (72.27 / 2.54) * 65_536.0,
            "mm" => value_f64 * (72.27 / 25.4) * 65_536.0,
            "dd" => value_f64 * (1238.0 / 1157.0) * 65_536.0,
            "cc" => value_f64 * 12.0 * (1238.0 / 1157.0) * 65_536.0,
            "em" => value_f64 * (em_sp.0 as f64),
            "ex" => value_f64 * (ex_sp.0 as f64),
            "fil" | "fill" | "filll" => value_f64 * 65_536.0,
            _ => return None,
        };
        Some(Self(sp_f64.round().clamp(-1_073_741_823.0, 1_073_741_823.0) as i32))
    }

    /// Convert TeX `Scaled` (`sp`) to TeX points (`72.27 pt/in`).
    #[inline]
    pub fn to_pt_f64(self) -> f64 {
        (self.0 as f64) / 65_536.0
    }

    /// Convert TeX `Scaled` (`sp`) to PDF/PostScript big points (`72 bp/in`).
    #[inline]
    pub fn to_bp_f64(self) -> f64 {
        (self.0 as f64) * (72.0 / 72.27) / 65_536.0
    }

    #[inline]
    pub const fn abs(self) -> Self {
        Self(self.0.saturating_abs())
    }

    #[inline]
    pub const fn max(self, other: Self) -> Self {
        if self.0 >= other.0 {
            self
        } else {
            other
        }
    }

    #[inline]
    pub const fn min(self, other: Self) -> Self {
        if self.0 <= other.0 {
            self
        } else {
            other
        }
    }

    /// Scale a TFM fix_word (`design_units * 2^20`) by `at_size` exactly as TeX's
    /// `store_scaled` does (§571–§575): for sizes of 128pt and more, `z` is halved until it is
    /// below $2^{23}$, which loses low-order bits.
    #[inline]
    pub const fn from_tfm_fix_word(fix_word: i32, at_size: Self) -> Self {
        let mut z = at_size.0 as i64;
        if z < 0x80_0000 {
            // alpha=16, beta=16: identical to (fix*z) >> 20
            return Self((((fix_word as i64) * z) >> 20) as i32);
        }
        // §572: replace z by z' and compute alpha, beta
        let mut alpha: i64 = 16;
        while z >= 0o40000000 {
            z /= 2;
            alpha += alpha;
        }
        let beta = 256 / alpha;
        let alpha = alpha * z;
        let fw = fix_word as u32;
        let (a, b, c, d) = (fw >> 24, (fw >> 16) & 0xff, (fw >> 8) & 0xff, fw & 0xff);
        let (b, c, d) = (b as i64, c as i64, d as i64);
        let sw = ((((d * z) / 0o400) + (c * z)) / 0o400 + (b * z)) / beta;
        Self(if a == 0 { sw } else { sw - alpha } as i32)
    }

    /// TeX's `print_scaled` (§103) followed by `pt`.
    pub fn to_tex_string(self) -> String {
        let mut s = String::with_capacity(12);
        print_scaled(&mut s, self.0);
        s.push_str("pt");
        s
    }
}

impl fmt::Debug for Scaled {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:.4}pt", self.to_pt_f64())
    }
}

/// Prints like TeX's `print_scaled` (§103) followed by `pt`: `10.0pt`, `0.1pt`, `72.26999pt`.
impl fmt::Display for Scaled {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut s = String::with_capacity(12);
        print_scaled(&mut s, self.0);
        f.write_str(&s)?;
        f.write_str("pt")
    }
}

impl Add for Scaled {
    type Output = Self;
    #[inline]
    fn add(self, rhs: Self) -> Self {
        Self(self.0.saturating_add(rhs.0))
    }
}

impl AddAssign for Scaled {
    #[inline]
    fn add_assign(&mut self, rhs: Self) {
        self.0 = self.0.saturating_add(rhs.0);
    }
}

impl Sub for Scaled {
    type Output = Self;
    #[inline]
    fn sub(self, rhs: Self) -> Self {
        Self(self.0.saturating_sub(rhs.0))
    }
}

impl SubAssign for Scaled {
    #[inline]
    fn sub_assign(&mut self, rhs: Self) {
        self.0 = self.0.saturating_sub(rhs.0);
    }
}

impl Neg for Scaled {
    type Output = Self;
    #[inline]
    fn neg(self) -> Self {
        Self(self.0.saturating_neg())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
#[repr(u8)]
pub enum GlueOrder {
    #[default]
    Normal = 0,
    Fil = 1,
    Fill = 2,
    Filll = 3,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct GlueSpec {
    pub width: Scaled,
    pub stretch: Scaled,
    pub stretch_order: GlueOrder,
    pub shrink: Scaled,
    pub shrink_order: GlueOrder,
}

impl GlueSpec {
    pub const ZERO: Self = Self {
        width: Scaled::ZERO,
        stretch: Scaled::ZERO,
        stretch_order: GlueOrder::Normal,
        shrink: Scaled::ZERO,
        shrink_order: GlueOrder::Normal,
    };

    #[inline]
    pub const fn fixed(width: Scaled) -> Self {
        Self {
            width,
            stretch: Scaled::ZERO,
            stretch_order: GlueOrder::Normal,
            shrink: Scaled::ZERO,
            shrink_order: GlueOrder::Normal,
        }
    }

    #[inline]
    pub const fn new(width: Scaled, stretch: Scaled, shrink: Scaled) -> Self {
        Self {
            width,
            stretch,
            stretch_order: GlueOrder::Normal,
            shrink,
            shrink_order: GlueOrder::Normal,
        }
    }

    #[inline]
    pub const fn hfil() -> Self {
        Self {
            width: Scaled::ZERO,
            stretch: Scaled::ONE_PT,
            stretch_order: GlueOrder::Fil,
            shrink: Scaled::ZERO,
            shrink_order: GlueOrder::Normal,
        }
    }

    #[inline]
    pub const fn hfill() -> Self {
        Self {
            width: Scaled::ZERO,
            stretch: Scaled::ONE_PT,
            stretch_order: GlueOrder::Fill,
            shrink: Scaled::ZERO,
            shrink_order: GlueOrder::Normal,
        }
    }
}
