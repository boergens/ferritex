use core::fmt;
use core::ops::{Add, AddAssign, Neg, Sub, SubAssign};

/// Knuth's exact 32-bit fixed-point length unit: `1 pt = 65536 sp`.
/// Avoids floating-point drift across architectures (x86_64 vs wasm32).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Scaled(pub i32);

impl Scaled {
    pub const ZERO: Self = Self(0);
    pub const ONE_PT: Self = Self(65_536);
    pub const MAX_DIMEN: Self = Self(0x3fff_ffff); // < 16384 pt (TeX infinity guard)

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

    /// Exact integer rational scaling `(x * num) / den` using 64-bit intermediates.
    #[inline]
    pub const fn xn_over_d(x: i32, num: i64, den: i64) -> Self {
        let prod = (x as i64) * num;
        // Round toward nearest integer symmetrically
        let adjusted = if prod >= 0 {
            (prod + den / 2) / den
        } else {
            (prod - den / 2) / den
        };
        Self(adjusted as i32)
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

    /// Scale a TFM fix_word (`design_units * 2^20`) by `at_size`.
    #[inline]
    pub const fn from_tfm_fix_word(fix_word: i32, at_size: Self) -> Self {
        let prod = (fix_word as i64) * (at_size.0 as i64);
        Self((prod >> 20) as i32)
    }
}

impl fmt::Debug for Scaled {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:.4}pt", self.to_pt_f64())
    }
}

impl fmt::Display for Scaled {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:.5}pt", self.to_pt_f64())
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
