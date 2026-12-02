//! pdfTeX's random numbers (`\pdfuniformdeviate`, `\pdfnormaldeviate`, `\pdfsetrandomseed`),
//! which pdfTeX takes from METAPOST: pdftex.web §110–§127 (Knuth's additive generator, TAOCP
//! 3.6, with `make_frac`, `take_frac`, `m_log` and `ab_vs_cd`). Ported line by line so that a
//! seeded sequence is the same as pdfTeX's.

const FRACTION_HALF: i32 = 0o1000000000; // 2^27
const FRACTION_ONE: i32 = 0o2000000000; // 2^28
const FRACTION_FOUR: i32 = 0o10000000000; // 2^30
const EL_GORDO: i32 = 0o17777777777; // 2^31 - 1
const UNITY: i32 = 0o200000;

/// §117–§118: `spec_log[k]` is 2^27 ln(1/(1 - 2^-k)), rounded.
const SPEC_LOG: [i32; 29] = {
    let mut t = [0i32; 29];
    let head = [
        93032640, 38612034, 17922280, 8662214, 4261238, 2113709, 1052693, 525315, 262400, 131136,
        65552, 32772, 16385,
    ];
    let mut k = 1;
    while k <= 13 {
        t[k] = head[k - 1];
        k += 1;
    }
    while k <= 27 {
        t[k] = 1 << (27 - k);
        k += 1;
    }
    t[28] = 1;
    t
};

/// §112 make_frac: ⌊2^28 p/q + 1/2⌋.
fn make_frac(mut p: i32, mut q: i32) -> i32 {
    let mut negative = false;
    if p < 0 {
        p = -p;
        negative = true;
    }
    if q <= 0 {
        q = -q;
        negative = !negative;
    }
    if q == 0 {
        return 0;
    }
    let mut n = p / q;
    p %= q;
    if n >= 8 {
        return if negative { -EL_GORDO } else { EL_GORDO };
    }
    n = (n - 1) * FRACTION_ONE;
    // §113: f = ⌊2^28 (1 + p/q) + 1/2⌋
    let mut f: i32 = 1;
    loop {
        let be_careful = p - q;
        p = be_careful + p;
        if p >= 0 {
            f = f + f + 1;
        } else {
            f += f;
            p += q;
        }
        if f >= FRACTION_ONE {
            break;
        }
    }
    let be_careful = p - q;
    if be_careful + p >= 0 {
        f += 1;
    }
    if negative {
        -(f + n)
    } else {
        f + n
    }
}

/// §114 take_frac: ⌊q f / 2^28 + 1/2⌋.
fn take_frac(mut q: i32, mut f: i32) -> i32 {
    let mut negative = false;
    if f < 0 {
        f = -f;
        negative = true;
    }
    if q < 0 {
        q = -q;
        negative = !negative;
    }
    let mut n: i32;
    if f < FRACTION_ONE {
        n = 0;
    } else {
        n = f / FRACTION_ONE;
        f %= FRACTION_ONE;
        if q <= EL_GORDO / n {
            n *= q;
        } else {
            n = EL_GORDO;
        }
    }
    f += FRACTION_ONE;
    // §116: p = ⌊q f / 2^28 + 1/2⌋ - q
    let mut p: i32 = FRACTION_HALF;
    if q < FRACTION_FOUR {
        loop {
            if f & 1 == 1 {
                p = (p + q) / 2;
            } else {
                p /= 2;
            }
            f /= 2;
            if f == 1 {
                break;
            }
        }
    } else {
        loop {
            if f & 1 == 1 {
                p += (q - p) / 2;
            } else {
                p /= 2;
            }
            f /= 2;
            if f == 1 {
                break;
            }
        }
    }
    let be_careful = n - EL_GORDO;
    if be_careful + p > 0 {
        n = EL_GORDO - p;
    }
    if negative {
        -(n + p)
    } else {
        n + p
    }
}

/// §119 m_log: 2^24 ln x (x a scaled value); non-positive arguments give 0.
fn m_log(mut x: i32) -> i32 {
    if x <= 0 {
        return 0;
    }
    let mut y: i32 = 1302456956 + 4 - 100;
    let mut z: i32 = 27595 + 6553600;
    while x < FRACTION_FOUR {
        x += x;
        y -= 93032639;
        z -= 48782;
    }
    y += z / UNITY;
    let mut k: usize = 2;
    while x > FRACTION_FOUR + 4 {
        // §120
        let mut z = ((x - 1) / (1 << k)) + 1;
        while x < FRACTION_FOUR + z {
            z = (z + 1) / 2;
            k += 1;
        }
        y += SPEC_LOG[k];
        x -= z;
    }
    y / 8
}

/// §122 ab_vs_cd: the sign of ab - cd.
fn ab_vs_cd(mut a: i32, mut b: i32, mut c: i32, mut d: i32) -> i32 {
    // §123
    if a < 0 {
        a = -a;
        b = -b;
    }
    if c < 0 {
        c = -c;
        d = -d;
    }
    if d <= 0 {
        if b >= 0 {
            return if (a == 0 || b == 0) && (c == 0 || d == 0) { 0 } else { 1 };
        }
        if d == 0 {
            return if a == 0 { 0 } else { -1 };
        }
        let q = a;
        a = c;
        c = q;
        let q = -b;
        b = -d;
        d = q;
    } else if b <= 0 {
        if b < 0 && a > 0 {
            return -1;
        }
        return if c == 0 { 0 } else { -1 };
    }
    loop {
        let q = a / d;
        let r = c / b;
        if q != r {
            return if q > r { 1 } else { -1 };
        }
        let q = a % d;
        let r = c % b;
        if r == 0 {
            return if q == 0 { 0 } else { 1 };
        }
        if q == 0 {
            return -1;
        }
        a = b;
        b = q;
        c = d;
        d = r;
    }
}

/// The generator state (`randoms`, `j_random`, `random_seed`).
#[derive(Clone, Debug)]
pub struct MpRandom {
    randoms: [i32; 55],
    j: usize,
    seed: i32,
}

impl MpRandom {
    pub fn new(seed: i32) -> Self {
        let mut r = Self {
            randoms: [0; 55],
            j: 0,
            seed: 0,
        };
        r.init(seed);
        r
    }

    /// `\pdfrandomseed`.
    pub fn seed(&self) -> i32 {
        self.seed
    }

    /// §125 init_randoms (`\pdfsetrandomseed`).
    pub fn init(&mut self, seed: i32) {
        self.seed = seed;
        let mut j = seed.unsigned_abs() as i64;
        while j >= FRACTION_ONE as i64 {
            j /= 2;
        }
        let mut j = j as i32;
        let mut k: i32 = 1;
        for i in 0..55 {
            let jj = k;
            k = j - k;
            j = jj;
            if k < 0 {
                k += FRACTION_ONE;
            }
            self.randoms[(i * 21) % 55] = j;
        }
        self.new_randoms();
        self.new_randoms();
        self.new_randoms();
    }

    /// §124 new_randoms.
    fn new_randoms(&mut self) {
        for k in 0..24 {
            let mut x = self.randoms[k] - self.randoms[k + 31];
            if x < 0 {
                x += FRACTION_ONE;
            }
            self.randoms[k] = x;
        }
        for k in 24..55 {
            let mut x = self.randoms[k] - self.randoms[k - 24];
            if x < 0 {
                x += FRACTION_ONE;
            }
            self.randoms[k] = x;
        }
        self.j = 54;
    }

    fn next_random(&mut self) -> i32 {
        if self.j == 0 {
            self.new_randoms();
        } else {
            self.j -= 1;
        }
        self.randoms[self.j]
    }

    /// §126 unif_rand: uniform in 0 ≤ u < x (or x < u ≤ 0).
    pub fn unif_rand(&mut self, x: i32) -> i32 {
        let r = self.next_random();
        let ax = x.saturating_abs();
        let y = take_frac(ax, r);
        if y == ax {
            0
        } else if x > 0 {
            y
        } else {
            -y
        }
    }

    /// §127 norm_rand: a normal deviate (mean 0, standard deviation 65536).
    pub fn norm_rand(&mut self) -> i32 {
        loop {
            let mut x;
            let mut u;
            loop {
                let r = self.next_random();
                x = take_frac(112429, r - FRACTION_HALF);
                u = self.next_random();
                if x.abs() < u {
                    break;
                }
            }
            x = make_frac(x, u);
            let l = 139548960 - m_log(u);
            if ab_vs_cd(1024, l, x, x) >= 0 {
                return x;
            }
        }
    }
}
