//! Hand-written zlib (RFC 1950) / DEFLATE (RFC 1951) codec plus the CRC-32 used by PNG.
//!
//! * [`zlib_decompress_limited`] inflates with a hard output cap and verifies the Adler-32
//!   trailer, so a decompression bomb or a corrupted stream fails cleanly.
//! * [`zlib_compress`] is an LZ77 (hash chains, lazy/greedy matching) + Huffman encoder that
//!   picks the smallest of stored / fixed / dynamic coding per block.

use core::fmt;
use std::sync::OnceLock;

/// Output cap used by [`zlib_decompress`] (e.g. for content streams of embedded PDFs).
pub const DEFAULT_INFLATE_LIMIT: usize = 256 << 20;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InflateError {
    BadHeader(&'static str),
    /// The input ended in the middle of the stream or before the Adler-32 trailer.
    Truncated,
    Corrupt(&'static str),
    /// Decompressing would produce more than the given number of bytes.
    OutputLimit(usize),
    ChecksumMismatch {
        stored: u32,
        computed: u32,
    },
}

impl fmt::Display for InflateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BadHeader(why) => write!(f, "invalid zlib header: {why}"),
            Self::Truncated => write!(f, "compressed data is truncated"),
            Self::Corrupt(why) => write!(f, "corrupt compressed data: {why}"),
            Self::OutputLimit(limit) => {
                write!(f, "compressed data expands beyond the {limit}-byte limit")
            }
            Self::ChecksumMismatch { stored, computed } => write!(
                f,
                "Adler-32 mismatch (stored {stored:08x}, computed {computed:08x})"
            ),
        }
    }
}

impl std::error::Error for InflateError {}

impl From<InflateError> for String {
    fn from(e: InflateError) -> Self {
        e.to_string()
    }
}

pub fn adler32(data: &[u8]) -> u32 {
    adler32_update(1, data)
}

#[inline]
fn adler32_update(adler: u32, data: &[u8]) -> u32 {
    #[cfg(target_arch = "x86_64")]
    {
        adler32_update_sse2(adler, data)
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        adler32_update_scalar(adler, data)
    }
}

#[cfg(target_arch = "x86_64")]
#[inline]
fn adler32_update_sse2(adler: u32, data: &[u8]) -> u32 {
    use core::arch::x86_64::{
        __m128i, _mm_add_epi32, _mm_loadu_si128, _mm_madd_epi16, _mm_sad_epu8, _mm_setr_epi16,
        _mm_setr_epi32, _mm_setzero_si128, _mm_storeu_si128, _mm_unpackhi_epi8, _mm_unpacklo_epi8,
    };

    let mut a = adler & 0xffff;
    let mut b = adler >> 16;
    // SAFETY: SSE2 is guaranteed by the baseline x86_64 target ABI; all vector loads/stores are
    // unaligned (`_mm_loadu_si128` / `_mm_storeu_si128`) over bounds-checked `[u8; 16]` / `[u32; 4]`.
    unsafe {
        let zero = _mm_setzero_si128();
        let weights_lo = _mm_setr_epi16(16, 15, 14, 13, 12, 11, 10, 9);
        let weights_hi = _mm_setr_epi16(8, 7, 6, 5, 4, 3, 2, 1);

        for chunk in data.chunks(5552) {
            let (wide, rem) = chunk.as_chunks::<16>();
            if !wide.is_empty() {
                let mut v_s: __m128i = _mm_setr_epi32(a as i32, 0, 0, 0);
                let mut v_ps: __m128i = zero;
                let mut v_ws: __m128i = zero;
                for w in wide {
                    let v = _mm_loadu_si128(w.as_ptr().cast::<__m128i>());
                    v_ps = _mm_add_epi32(v_ps, v_s);
                    v_s = _mm_add_epi32(v_s, _mm_sad_epu8(v, zero));
                    let lo = _mm_unpacklo_epi8(v, zero);
                    let hi = _mm_unpackhi_epi8(v, zero);
                    let w_sum = _mm_add_epi32(
                        _mm_madd_epi16(lo, weights_lo),
                        _mm_madd_epi16(hi, weights_hi),
                    );
                    v_ws = _mm_add_epi32(v_ws, w_sum);
                }
                let mut s_arr = [0u32; 4];
                let mut ps_arr = [0u32; 4];
                let mut ws_arr = [0u32; 4];
                _mm_storeu_si128(s_arr.as_mut_ptr().cast::<__m128i>(), v_s);
                _mm_storeu_si128(ps_arr.as_mut_ptr().cast::<__m128i>(), v_ps);
                _mm_storeu_si128(ws_arr.as_mut_ptr().cast::<__m128i>(), v_ws);

                a = s_arr[0].wrapping_add(s_arr[2]);
                let ps_sum = ps_arr[0].wrapping_add(ps_arr[2]);
                let ws_sum = ws_arr[0]
                    .wrapping_add(ws_arr[1])
                    .wrapping_add(ws_arr[2])
                    .wrapping_add(ws_arr[3]);
                b = b
                    .wrapping_add(16u32.wrapping_mul(ps_sum))
                    .wrapping_add(ws_sum);
            }
            for &x in rem {
                a += x as u32;
                b += a;
            }
            a %= 65521;
            b %= 65521;
        }
    }
    (b << 16) | a
}

#[cfg(any(not(target_arch = "x86_64"), test))]
#[inline]
fn adler32_update_scalar(adler: u32, data: &[u8]) -> u32 {
    let mut a = adler & 0xffff;
    let mut b = adler >> 16;
    // 5552 is the largest n with 255 n (n + 1) / 2 + (n + 1) (65520) < 2^32.
    for chunk in data.chunks(5552) {
        let (wide, rem) = chunk.as_chunks::<16>();
        for w in wide {
            for &x in w {
                a += x as u32;
                b += a;
            }
        }
        for &x in rem {
            a += x as u32;
            b += a;
        }
        a %= 65521;
        b %= 65521;
    }
    (b << 16) | a
}

const fn crc_tables() -> [[u32; 256]; 8] {
    let mut tables = [[0u32; 256]; 8];
    let mut n = 0;
    while n < 256 {
        let mut c = n as u32;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 != 0 {
                0xedb8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
            k += 1;
        }
        tables[0][n] = c;
        n += 1;
    }
    let mut t = 1;
    while t < 8 {
        let mut n = 0;
        while n < 256 {
            let prev = tables[t - 1][n];
            tables[t][n] = tables[0][(prev & 0xff) as usize] ^ (prev >> 8);
            n += 1;
        }
        t += 1;
    }
    tables
}

static CRC_TABLES: [[u32; 256]; 8] = crc_tables();

/// CRC-32 (ISO 3309, as used for PNG chunks).
pub fn crc32(data: &[u8]) -> u32 {
    crc32_update(0, data)
}

/// Continue a CRC-32 over more data: `crc32_update(crc32(a), b) == crc32(a ++ b)`.
pub fn crc32_update(crc: u32, data: &[u8]) -> u32 {
    let mut c = !crc;
    let (chunks, rem) = data.as_chunks::<8>();
    for chunk in chunks {
        let lo = c ^ u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        let hi = u32::from_le_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]);
        c = CRC_TABLES[7][(lo & 0xff) as usize]
            ^ CRC_TABLES[6][((lo >> 8) & 0xff) as usize]
            ^ CRC_TABLES[5][((lo >> 16) & 0xff) as usize]
            ^ CRC_TABLES[4][(lo >> 24) as usize]
            ^ CRC_TABLES[3][(hi & 0xff) as usize]
            ^ CRC_TABLES[2][((hi >> 8) & 0xff) as usize]
            ^ CRC_TABLES[1][((hi >> 16) & 0xff) as usize]
            ^ CRC_TABLES[0][(hi >> 24) as usize];
    }
    for &b in rem {
        c = CRC_TABLES[0][((c ^ b as u32) & 0xff) as usize] ^ (c >> 8);
    }
    !c
}

const LEN_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LEN_EXTRA: [u8; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u8; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];
const CL_ORDER: [usize; 19] = [
    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
];

const fn fixed_lit_lengths() -> [u8; 288] {
    let mut ll = [0u8; 288];
    let mut i = 0;
    while i < 144 {
        ll[i] = 8;
        i += 1;
    }
    while i < 256 {
        ll[i] = 9;
        i += 1;
    }
    while i < 280 {
        ll[i] = 7;
        i += 1;
    }
    while i < 288 {
        ll[i] = 8;
        i += 1;
    }
    ll
}

static FIXED_LIT_LENS: [u8; 288] = fixed_lit_lengths();

#[inline]
fn reverse_bits(code: u32, len: u32) -> u32 {
    code.reverse_bits() >> (32 - len)
}

// ---------------------------------------------------------------------------------------------
// Inflate
// ---------------------------------------------------------------------------------------------

/// LSB-first bit reader. Bits past the end of the input read as zero, but are never consumed:
/// every consumer checks `cnt` first and reports [`InflateError::Truncated`].
struct BitReader<'a> {
    data: &'a [u8],
    pos: usize,
    buf: u64,
    cnt: u32,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            pos: 0,
            buf: 0,
            cnt: 0,
        }
    }

    #[inline]
    fn refill(&mut self) {
        while self.cnt <= 32 && self.pos + 4 <= self.data.len() {
            let word = u32::from_le_bytes([
                self.data[self.pos],
                self.data[self.pos + 1],
                self.data[self.pos + 2],
                self.data[self.pos + 3],
            ]) as u64;
            self.buf |= word << self.cnt;
            self.pos += 4;
            self.cnt += 32;
        }
        while self.cnt <= 56 && self.pos < self.data.len() {
            self.buf |= (self.data[self.pos] as u64) << self.cnt;
            self.pos += 1;
            self.cnt += 8;
        }
    }

    /// Read `n <= 32` bits.
    #[inline]
    fn bits(&mut self, n: u32) -> Result<u32, InflateError> {
        if n == 0 {
            return Ok(0);
        }
        if self.cnt < n {
            self.refill();
            if self.cnt < n {
                return Err(InflateError::Truncated);
            }
        }
        let v = (self.buf & ((1u64 << n) - 1)) as u32;
        self.buf >>= n;
        self.cnt -= n;
        Ok(v)
    }

    #[inline]
    fn align_to_byte(&mut self) {
        let r = self.cnt % 8;
        self.buf >>= r;
        self.cnt -= r;
    }

    /// Input bytes consumed so far (whole buffered bytes count as unread).
    fn consumed(&self) -> usize {
        self.pos - (self.cnt / 8) as usize
    }
}

const FAST_BITS: u32 = 11;
const FAST_MASK: u64 = (1 << FAST_BITS) - 1;

/// Canonical Huffman decoding table. `fast` packs `(code_len << 12) | symbol` for codes up to
/// `FAST_BITS` bits (`0` = longer than `FAST_BITS` or unassigned); longer codes use canonical search.
struct Huffman {
    fast: [u16; 1 << FAST_BITS],
    firstcode: [u32; 17],
    firstsymbol: [u32; 17],
    maxcode: [u32; 18],
    size: [u8; 288],
    value: [u16; 288],
}

impl Huffman {
    fn new(lengths: &[u8]) -> Result<Self, InflateError> {
        let mut h = Huffman {
            fast: [0; 1 << FAST_BITS],
            firstcode: [0; 17],
            firstsymbol: [0; 17],
            maxcode: [0; 18],
            size: [0; 288],
            value: [0; 288],
        };
        if lengths.len() > 288 {
            return Err(InflateError::Corrupt("too many Huffman symbols"));
        }
        let mut sizes = [0u32; 17];
        for &l in lengths {
            if l > 15 {
                return Err(InflateError::Corrupt("Huffman code length above 15"));
            }
            sizes[l as usize] += 1;
        }
        sizes[0] = 0;
        let mut next_code = [0u32; 16];
        let mut code = 0u32;
        let mut k = 0u32;
        for i in 1..16 {
            next_code[i] = code;
            h.firstcode[i] = code;
            h.firstsymbol[i] = k;
            code += sizes[i];
            if sizes[i] != 0 && code > (1 << i) {
                return Err(InflateError::Corrupt("oversubscribed Huffman code"));
            }
            h.maxcode[i] = code << (16 - i);
            code <<= 1;
            k += sizes[i];
        }
        h.maxcode[16] = 0x10000;
        for (sym, &s) in lengths.iter().enumerate() {
            if s == 0 {
                continue;
            }
            let s = s as usize;
            let c = (next_code[s] - h.firstcode[s] + h.firstsymbol[s]) as usize;
            h.size[c] = s as u8;
            h.value[c] = sym as u16;
            if s as u32 <= FAST_BITS {
                let packed = ((s as u16) << 12) | (sym as u16);
                let mut j = reverse_bits(next_code[s], s as u32) as usize;
                while j < (1 << FAST_BITS) {
                    h.fast[j] = packed;
                    j += 1 << s;
                }
            }
            next_code[s] += 1;
        }
        Ok(h)
    }

    #[inline]
    fn decode(&self, br: &mut BitReader<'_>) -> Result<u16, InflateError> {
        if br.cnt < 16 {
            br.refill();
        }
        let f = self.fast[(br.buf & FAST_MASK) as usize];
        if f != 0 {
            let s = (f >> 12) as u32;
            if s > br.cnt {
                return Err(InflateError::Truncated);
            }
            br.buf >>= s;
            br.cnt -= s;
            return Ok(f & 0x0fff);
        }
        let k = reverse_bits((br.buf & 0xffff) as u32, 16);
        let mut s = FAST_BITS + 1;
        while k >= self.maxcode[s as usize] {
            s += 1;
        }
        if s >= 16 {
            return Err(InflateError::Corrupt("invalid Huffman code"));
        }
        let idx = ((k >> (16 - s)) + self.firstsymbol[s as usize])
            .wrapping_sub(self.firstcode[s as usize]) as usize;
        if idx >= 288 || self.size[idx] as u32 != s {
            return Err(InflateError::Corrupt("invalid Huffman code"));
        }
        if s > br.cnt {
            return Err(InflateError::Truncated);
        }
        br.buf >>= s;
        br.cnt -= s;
        Ok(self.value[idx])
    }
}

fn fixed_huffman_tables() -> &'static (Huffman, Huffman) {
    static FIXED: OnceLock<(Huffman, Huffman)> = OnceLock::new();
    FIXED.get_or_init(|| {
        let lit = Huffman::new(&FIXED_LIT_LENS).expect("valid fixed lit");
        let dist = Huffman::new(&[5u8; 30]).expect("valid fixed dist");
        (lit, dist)
    })
}

/// Inflate a raw DEFLATE stream; returns the output and the number of input bytes consumed.
fn inflate_raw(data: &[u8], max_out: usize) -> Result<(Vec<u8>, usize), InflateError> {
    let mut br = BitReader::new(data);
    let mut out: Vec<u8> = Vec::with_capacity(data.len().saturating_mul(4).min(max_out).min(16 << 20));
    loop {
        let bfinal = br.bits(1)?;
        match br.bits(2)? {
            0 => {
                br.align_to_byte();
                let len = br.bits(16)? as usize;
                let nlen = br.bits(16)? as usize;
                if len != (!nlen & 0xffff) {
                    return Err(InflateError::Corrupt("stored block length check failed"));
                }
                if len > max_out - out.len() {
                    return Err(InflateError::OutputLimit(max_out));
                }
                let mut left = len;
                while left > 0 && br.cnt >= 8 {
                    out.push(br.bits(8)? as u8);
                    left -= 1;
                }
                let src = br
                    .data
                    .get(br.pos..)
                    .and_then(|s| s.get(..left))
                    .ok_or(InflateError::Truncated)?;
                out.extend_from_slice(src);
                br.pos += left;
            }
            1 => {
                let (lit, dist) = fixed_huffman_tables();
                inflate_block(&mut br, &mut out, lit, dist, max_out)?;
            }
            2 => {
                let hlit = br.bits(5)? as usize + 257;
                let hdist = br.bits(5)? as usize + 1;
                let hclen = br.bits(4)? as usize + 4;
                if hlit > 286 || hdist > 30 {
                    return Err(InflateError::Corrupt("too many length or distance codes"));
                }
                let mut cl_lens = [0u8; 19];
                for &i in &CL_ORDER[..hclen] {
                    cl_lens[i] = br.bits(3)? as u8;
                }
                let cl = Huffman::new(&cl_lens)?;
                let total = hlit + hdist;
                let mut lens = [0u8; 286 + 30];
                let mut n = 0;
                while n < total {
                    let sym = cl.decode(&mut br)?;
                    let (val, rep) = match sym {
                        0..=15 => (sym as u8, 1),
                        16 => {
                            if n == 0 {
                                return Err(InflateError::Corrupt("repeat with no length"));
                            }
                            (lens[n - 1], 3 + br.bits(2)? as usize)
                        }
                        17 => (0, 3 + br.bits(3)? as usize),
                        18 => (0, 11 + br.bits(7)? as usize),
                        _ => return Err(InflateError::Corrupt("invalid code length code")),
                    };
                    if n + rep > total {
                        return Err(InflateError::Corrupt("code lengths overflow"));
                    }
                    lens[n..n + rep].fill(val);
                    n += rep;
                }
                if lens[256] == 0 {
                    return Err(InflateError::Corrupt("missing end-of-block code"));
                }
                let lit = Huffman::new(&lens[..hlit])?;
                let dist = Huffman::new(&lens[hlit..total])?;
                inflate_block(&mut br, &mut out, &lit, &dist, max_out)?;
            }
            _ => return Err(InflateError::Corrupt("invalid block type")),
        }
        if bfinal == 1 {
            break;
        }
    }
    br.align_to_byte();
    Ok((out, br.consumed()))
}

#[inline]
fn copy_match(out: &mut Vec<u8>, d: usize, len: usize) {
    let start = out.len() - d;
    if d >= len {
        out.extend_from_within(start..start + len);
    } else if d == 1 {
        let b = out[start];
        out.resize(out.len() + len, b);
    } else {
        out.reserve(len);
        let mut rem = len;
        while rem > 0 {
            let step = (out.len() - start).min(rem);
            out.extend_from_within(start..start + step);
            rem -= step;
        }
    }
}

fn inflate_block(
    br: &mut BitReader<'_>,
    out: &mut Vec<u8>,
    lit: &Huffman,
    dist: &Huffman,
    max_out: usize,
) -> Result<(), InflateError> {
    // Fast loop when plenty of input bytes and output headroom remain.
    while br.pos + 8 <= br.data.len() && out.len().saturating_add(258) <= max_out {
        if br.cnt <= 32 {
            let word = u32::from_le_bytes([
                br.data[br.pos],
                br.data[br.pos + 1],
                br.data[br.pos + 2],
                br.data[br.pos + 3],
            ]) as u64;
            br.buf |= word << br.cnt;
            br.pos += 4;
            br.cnt += 32;
            if br.cnt <= 32 {
                let word2 = u32::from_le_bytes([
                    br.data[br.pos],
                    br.data[br.pos + 1],
                    br.data[br.pos + 2],
                    br.data[br.pos + 3],
                ]) as u64;
                br.buf |= word2 << br.cnt;
                br.pos += 4;
                br.cnt += 32;
            }
        }
        let f = lit.fast[(br.buf & FAST_MASK) as usize];
        if f != 0 {
            let s = (f >> 12) as u32;
            let sym = (f & 0x0fff) as usize;
            br.buf >>= s;
            br.cnt -= s;
            if sym < 256 {
                out.push(sym as u8);
                continue;
            }
            if sym == 256 {
                return Ok(());
            }
            let li = sym - 257;
            if li >= 29 {
                return Err(InflateError::Corrupt("invalid length code"));
            }
            let le = LEN_EXTRA[li] as u32;
            let len = LEN_BASE[li] as usize + ((br.buf & ((1u64 << le) - 1)) as usize);
            br.buf >>= le;
            br.cnt -= le;

            let df = dist.fast[(br.buf & FAST_MASK) as usize];
            let ds = if df != 0 {
                let ds_len = (df >> 12) as u32;
                br.buf >>= ds_len;
                br.cnt -= ds_len;
                (df & 0x0fff) as usize
            } else {
                dist.decode(br)? as usize
            };
            if ds >= 30 {
                return Err(InflateError::Corrupt("invalid distance code"));
            }
            let de = DIST_EXTRA[ds] as u32;
            let d = if br.cnt >= de {
                let v = (br.buf & ((1u64 << de) - 1)) as usize;
                br.buf >>= de;
                br.cnt -= de;
                DIST_BASE[ds] as usize + v
            } else {
                DIST_BASE[ds] as usize + br.bits(de)? as usize
            };
            if d > out.len() {
                return Err(InflateError::Corrupt("distance too far back"));
            }
            copy_match(out, d, len);
            continue;
        }
        // Longer Huffman literal/length code (> 9 bits): fall through to single-step decode.
        let sym = lit.decode(br)? as usize;
        if sym < 256 {
            out.push(sym as u8);
        } else if sym == 256 {
            return Ok(());
        } else {
            let li = sym - 257;
            if li >= 29 {
                return Err(InflateError::Corrupt("invalid length code"));
            }
            let len = LEN_BASE[li] as usize + br.bits(LEN_EXTRA[li] as u32)? as usize;
            let ds = dist.decode(br)? as usize;
            if ds >= 30 {
                return Err(InflateError::Corrupt("invalid distance code"));
            }
            let d = DIST_BASE[ds] as usize + br.bits(DIST_EXTRA[ds] as u32)? as usize;
            if d > out.len() {
                return Err(InflateError::Corrupt("distance too far back"));
            }
            copy_match(out, d, len);
        }
    }

    loop {
        let sym = lit.decode(br)? as usize;
        if sym < 256 {
            if out.len() >= max_out {
                return Err(InflateError::OutputLimit(max_out));
            }
            out.push(sym as u8);
        } else if sym == 256 {
            return Ok(());
        } else {
            let li = sym - 257;
            if li >= 29 {
                return Err(InflateError::Corrupt("invalid length code"));
            }
            let len = LEN_BASE[li] as usize + br.bits(LEN_EXTRA[li] as u32)? as usize;
            let ds = dist.decode(br)? as usize;
            if ds >= 30 {
                return Err(InflateError::Corrupt("invalid distance code"));
            }
            let d = DIST_BASE[ds] as usize + br.bits(DIST_EXTRA[ds] as u32)? as usize;
            if d > out.len() {
                return Err(InflateError::Corrupt("distance too far back"));
            }
            if len > max_out - out.len() {
                return Err(InflateError::OutputLimit(max_out));
            }
            copy_match(out, d, len);
        }
    }
}

/// Inflate a zlib stream, refusing to produce more than `max_out` bytes and verifying the
/// Adler-32 trailer. Bytes after the trailer are ignored.
pub fn zlib_decompress_limited(input: &[u8], max_out: usize) -> Result<Vec<u8>, InflateError> {
    if input.len() < 2 {
        return Err(InflateError::Truncated);
    }
    let (cmf, flg) = (input[0], input[1]);
    if cmf & 0x0f != 8 {
        return Err(InflateError::BadHeader("compression method is not deflate"));
    }
    if cmf >> 4 > 7 {
        return Err(InflateError::BadHeader("window size above 32 KiB"));
    }
    if !((cmf as u16) << 8 | flg as u16).is_multiple_of(31) {
        return Err(InflateError::BadHeader("header check bits"));
    }
    if flg & 0x20 != 0 {
        return Err(InflateError::BadHeader("preset dictionary"));
    }
    let (out, used) = inflate_raw(&input[2..], max_out)?;
    let trailer = input
        .get(2 + used..2 + used + 4)
        .ok_or(InflateError::Truncated)?;
    let stored = u32::from_be_bytes([trailer[0], trailer[1], trailer[2], trailer[3]]);
    let computed = adler32(&out);
    if stored != computed {
        return Err(InflateError::ChecksumMismatch { stored, computed });
    }
    Ok(out)
}

/// Inflate a zlib stream with the [`DEFAULT_INFLATE_LIMIT`] output cap and Adler-32 check.
pub fn zlib_decompress(input: &[u8]) -> Option<Vec<u8>> {
    zlib_decompress_limited(input, DEFAULT_INFLATE_LIMIT).ok()
}

// ---------------------------------------------------------------------------------------------
// Deflate
// ---------------------------------------------------------------------------------------------

#[cfg(test)]
mod parts_tests {
    use super::*;

    #[test]
    fn mixed_stored_and_compressed_parts_round_trip() {
        let a = b"%!PS-AdobeFont-1.0: CMR10 ".repeat(40);
        let b: Vec<u8> = (0..70_000u32)
            .map(|i| (i.wrapping_mul(2654435761) >> 13) as u8)
            .collect();
        let c = vec![b'0'; 512];
        let z = zlib_compress_parts(&[(&a, true), (&b, false), (&c, true)]);
        let mut all = a.clone();
        all.extend_from_slice(&b);
        all.extend_from_slice(&c);
        assert_eq!(zlib_decompress(&z).unwrap(), all);
        assert!(z.len() < all.len());
    }
}

/// Wrap raw bytes in a valid zlib stream of stored (uncompressed) blocks.
pub fn zlib_wrap_stored(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + (data.len() / 65535 + 1) * 5 + 6);
    // CMF = 0x78 (deflate, 32K window), FLG = 0x01 (0x7801 % 31 == 0)
    out.push(0x78);
    out.push(0x01);
    let mut w = BitWriter::new(out);
    write_stored(&mut w, data, true);
    let mut out = w.finish();
    out.extend_from_slice(&adler32(data).to_be_bytes());
    out
}

/// Combine `adler32(a)` and `adler32(b)` (`len_b = b.len()`) into `adler32(a || b)` in O(1).
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
#[inline]
fn adler32_combine(adler_a: u32, adler_b: u32, len_b: usize) -> u32 {
    const M: u64 = 65_521;
    let s1_a = (adler_a & 0xFFFF) as u64;
    let s2_a = (adler_a >> 16) as u64;
    let s1_b = (adler_b & 0xFFFF) as u64;
    let s2_b = (adler_b >> 16) as u64;
    let rem = (len_b as u64) % M;
    let s1 = (s1_a + s1_b + M - 1) % M;
    let s2 = (s2_a + s2_b + (rem * ((s1_a + M - 1) % M)) % M) % M;
    ((s2 as u32) << 16) | (s1 as u32)
}

/// Compress `data` into a standard RFC 1950/1951 zlib stream, splitting multi-megabyte buffers
/// (`>= 2 MiB` on non-Wasm targets) across up to 16 worker threads using byte-aligned
/// `Z_SYNC_FLUSH` empty stored blocks (`BFINAL=0, BTYPE=00, LEN=0`) between chunks.
pub fn zlib_compress_large(data: &[u8]) -> Vec<u8> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        const MIN_PARALLEL_BYTES: usize = 2 << 20;
        const TARGET_CHUNK_BYTES: usize = 2 << 20;
        if data.len() >= MIN_PARALLEL_BYTES {
            let avail = std::thread::available_parallelism().map_or(1, |n| n.get());
            let n_chunks = data.len().div_ceil(TARGET_CHUNK_BYTES).min(avail.clamp(1, 16));
            if n_chunks >= 2 {
                let chunk_sz = data.len().div_ceil(n_chunks);
                let slices: Vec<&[u8]> = data.chunks(chunk_sz).collect();
                let last_idx = slices.len() - 1;
                let parts: Vec<(Vec<u8>, u32, usize)> = std::thread::scope(|sc| {
                    let handles: Vec<_> = slices
                        .iter()
                        .enumerate()
                        .map(|(idx, &chunk)| {
                            sc.spawn(move || {
                                let adler = adler32(chunk);
                                let w = BitWriter::new(Vec::with_capacity(chunk.len() / 8 + 64));
                                let mut enc = Encoder::new(chunk, w);
                                let is_last = idx == last_idx;
                                enc.run(is_last);
                                if !is_last {
                                    // Byte-align this chunk with a 0-length non-final stored block
                                    // (`Z_SYNC_FLUSH`), so the next worker's deflate blocks start on
                                    // an exact byte boundary.
                                    write_stored(&mut enc.w, &[], false);
                                }
                                (enc.w.finish(), adler, chunk.len())
                            })
                        })
                        .collect();
                    handles
                        .into_iter()
                        .map(|h| h.join().expect("zlib_compress_large worker"))
                        .collect()
                });

                let body_len: usize = parts.iter().map(|(b, _, _)| b.len()).sum();
                let mut out = Vec::with_capacity(2 + body_len + 4);
                out.push(0x78);
                out.push(0x9c);
                let mut combined_adler = 1u32;
                let mut first = true;
                for (bytes, part_adler, part_len) in parts {
                    out.extend_from_slice(&bytes);
                    combined_adler = if first {
                        first = false;
                        part_adler
                    } else {
                        adler32_combine(combined_adler, part_adler, part_len)
                    };
                }
                out.extend_from_slice(&combined_adler.to_be_bytes());
                return out;
            }
        }
    }
    zlib_compress(data)
}

/// Compress `data` into a zlib stream (LZ77 + per-block choice of stored, fixed or dynamic
/// Huffman coding).
pub fn zlib_compress(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() / 4 + 64);
    // CMF = 0x78, FLG = 0x9c (default compression level, 0x789c % 31 == 0)
    out.push(0x78);
    out.push(0x9c);
    let mut enc = Encoder::new(data, BitWriter::new(out));
    enc.run(true);
    let mut out = enc.w.finish();
    out.extend_from_slice(&adler32(data).to_be_bytes());
    out
}

/// One zlib stream holding the concatenation of `parts`, compressing the parts marked `true`
/// and storing the others: the eexec-encrypted part of a Type 1 font program is
/// incompressible, and searching it for matches only costs time.
pub fn zlib_compress_parts(parts: &[(&[u8], bool)]) -> Vec<u8> {
    let total: usize = parts.iter().map(|p| p.0.len()).sum();
    let mut out = Vec::with_capacity(total + 64);
    out.push(0x78);
    out.push(0x9c);
    let mut w = BitWriter::new(out);
    let mut adler = 1u32;
    for &(data, compress) in parts {
        if data.is_empty() {
            continue;
        }
        adler = adler32_update(adler, data);
        if compress {
            let mut enc = Encoder::new(data, w);
            enc.run(false);
            w = enc.w;
        } else {
            write_stored(&mut w, data, false);
        }
    }
    write_stored(&mut w, &[], true);
    let mut out = w.finish();
    out.extend_from_slice(&adler.to_be_bytes());
    out
}

struct BitWriter {
    out: Vec<u8>,
    buf: u64,
    cnt: u32,
}

impl BitWriter {
    fn new(out: Vec<u8>) -> Self {
        Self {
            out,
            buf: 0,
            cnt: 0,
        }
    }

    /// Append the low `n <= 32` bits of `bits`, LSB first.
    #[inline]
    fn put(&mut self, bits: u32, n: u32) {
        self.buf |= (bits as u64) << self.cnt;
        self.cnt += n;
        if self.cnt >= 32 {
            self.out.extend_from_slice(&(self.buf as u32).to_le_bytes());
            self.buf >>= 32;
            self.cnt -= 32;
        }
    }

    fn align_to_byte(&mut self) {
        while self.cnt >= 8 {
            self.out.push(self.buf as u8);
            self.buf >>= 8;
            self.cnt -= 8;
        }
        if self.cnt > 0 {
            self.out.push(self.buf as u8);
            self.buf = 0;
            self.cnt = 0;
        }
    }

    fn finish(mut self) -> Vec<u8> {
        self.align_to_byte();
        self.out
    }
}

fn write_stored(w: &mut BitWriter, raw: &[u8], last: bool) {
    let mut chunks = raw.chunks(65535).peekable();
    if chunks.peek().is_none() {
        w.put(last as u32, 1);
        w.put(0, 2);
        w.align_to_byte();
        w.out.extend_from_slice(&[0, 0, 0xff, 0xff]);
        return;
    }
    while let Some(chunk) = chunks.next() {
        let fin = last && chunks.peek().is_none();
        w.put(fin as u32, 1);
        w.put(0, 2);
        w.align_to_byte();
        let len = chunk.len() as u16;
        w.out.extend_from_slice(&len.to_le_bytes());
        w.out.extend_from_slice(&(!len).to_le_bytes());
        w.out.extend_from_slice(chunk);
    }
}

/// Code lengths (at most `limit` bits) for the given symbol frequencies. At least two symbols
/// always get a code, so every code is complete and acceptable to strict decoders (zlib).
fn huffman_lengths(freq: &[u32], limit: u32) -> Vec<u8> {
    let mut lens = vec![0u8; freq.len()];
    let mut used: Vec<(u32, usize)> = freq
        .iter()
        .enumerate()
        .filter(|&(_, &f)| f > 0)
        .map(|(s, &f)| (f, s))
        .collect();
    let mut dummy = 0;
    while used.len() < 2 {
        while used.iter().any(|&(_, s)| s == dummy) {
            dummy += 1;
        }
        used.push((1, dummy));
    }
    used.sort_unstable();

    // Huffman tree over the sorted leaves (two-queue method); depth of every leaf.
    let n = used.len();
    let mut weight = [0u64; 576];
    let mut parent = [usize::MAX; 576];
    let mut depth = [0u32; 576];
    for (idx, &(f, _)) in used.iter().enumerate() {
        weight[idx] = f as u64;
    }
    let (mut leaf, mut node) = (0usize, n);
    for next in n..2 * n - 1 {
        let mut pick = || {
            if leaf < n && (node >= next || weight[leaf] <= weight[node]) {
                leaf += 1;
                leaf - 1
            } else {
                node += 1;
                node - 1
            }
        };
        let a = pick();
        let b = pick();
        weight[next] = weight[a] + weight[b];
        parent[a] = next;
        parent[b] = next;
    }
    for i in (0..2 * n - 2).rev() {
        depth[i] = depth[parent[i]] + 1;
    }

    // Count leaves per depth, then pull over-long codes up to `limit` (Kraft repair).
    let mut num = [0u32; 33];
    for d in &depth[..n] {
        num[(*d).min(32) as usize] += 1;
    }
    let limit = limit as usize;
    for i in limit + 1..=32 {
        num[limit] += num[i];
        num[i] = 0;
    }
    let mut total: u64 = (1..=limit).map(|i| (num[i] as u64) << (limit - i)).sum();
    while total > 1 << limit {
        num[limit] -= 1;
        for i in (1..limit).rev() {
            if num[i] != 0 {
                num[i] -= 1;
                num[i + 1] += 2;
                break;
            }
        }
        total -= 1;
    }
    // Most frequent symbols get the shortest codes.
    let mut j = n;
    for (i, &count) in num.iter().enumerate().take(limit + 1).skip(1) {
        for _ in 0..count {
            j -= 1;
            lens[used[j].1] = i as u8;
        }
    }
    lens
}

/// Bit-reversed canonical codes for `lens`, ready for LSB-first output.
fn canonical_codes<const N: usize>(lens: &[u8]) -> [u16; N] {
    let mut count = [0u32; 16];
    for &l in lens {
        count[l as usize] += 1;
    }
    count[0] = 0;
    let mut next = [0u32; 16];
    let mut code = 0u32;
    for bits in 1..16 {
        code = (code + count[bits - 1]) << 1;
        next[bits] = code;
    }
    let mut out = [0u16; N];
    for (i, &l) in lens.iter().enumerate() {
        if l != 0 {
            let c = next[l as usize];
            next[l as usize] += 1;
            out[i] = reverse_bits(c, l as u32) as u16;
        }
    }
    out
}

#[inline]
fn len_symbol(len: usize) -> usize {
    // `len` in 3..=258
    let x = len - 3;
    if x < 8 {
        257 + x
    } else if len == 258 {
        285
    } else {
        let nb = 31 - (x as u32).leading_zeros() as usize;
        257 + 4 * (nb - 1) + ((x >> (nb - 2)) & 3)
    }
}

#[inline]
fn dist_symbol(dist: usize) -> usize {
    // `dist` in 1..=32768
    let x = dist - 1;
    if x < 4 {
        x
    } else {
        let nb = 31 - (x as u32).leading_zeros() as usize;
        2 * nb + ((x >> (nb - 1)) & 1)
    }
}

const WSIZE: usize = 1 << 15;
const NIL: u32 = u32::MAX;
const MAX_MATCH: usize = 258;
const MIN_MATCH: usize = 3;
const MAX_CHAIN: usize = 16;
const NICE_MATCH: usize = 32;
const LAZY_LIMIT: usize = 12;
/// Symbols per block before the block is flushed with its own Huffman tables.
const BLOCK_SYMBOLS: usize = 1 << 15;
const MATCH_FLAG: u32 = 1 << 31;

struct Encoder<'a> {
    data: &'a [u8],
    w: BitWriter,
    head: Vec<u32>,
    prev: Vec<u32>,
    hash_shift: u32,
    prev_mask: usize,
    /// Literal (`byte`) or match (`MATCH_FLAG | (len - 3) << 16 | (dist - 1)`).
    syms: Vec<u32>,
    /// First input byte covered by `syms`.
    block_start: usize,
    /// Input bytes covered by `syms` so far.
    covered: usize,
}

impl<'a> Encoder<'a> {
    fn new(data: &'a [u8], w: BitWriter) -> Self {
        let hash_bits: u32 = if data.len() <= 4096 {
            12
        } else if data.len() <= 16384 {
            13
        } else {
            15
        };
        let prev_size = data.len().next_power_of_two().clamp(256, WSIZE);
        Self {
            data,
            w,
            head: vec![NIL; 1 << hash_bits],
            prev: vec![NIL; prev_size],
            hash_shift: 32 - hash_bits,
            prev_mask: prev_size - 1,
            syms: Vec::with_capacity(data.len().clamp(64, BLOCK_SYMBOLS)),
            block_start: 0,
            covered: 0,
        }
    }

    #[inline]
    fn hash(&self, i: usize) -> usize {
        let d = self.data;
        let v = (d[i] as u32) | ((d[i + 1] as u32) << 8) | ((d[i + 2] as u32) << 16);
        (v.wrapping_mul(0x9e37_79b1) >> self.hash_shift) as usize
    }

    /// Insert position `i` into the hash chains; returns the previous chain head.
    #[inline]
    fn insert(&mut self, i: usize) -> u32 {
        if i + MIN_MATCH > self.data.len() {
            return NIL;
        }
        let h = self.hash(i);
        let old = self.head[h];
        self.prev[i & self.prev_mask] = old;
        self.head[h] = i as u32;
        old
    }

    /// Longest match for position `i` along the chain starting at `cand`.
    #[inline]
    fn longest_match(
        &self,
        i: usize,
        mut cand: u32,
        prev_len: usize,
        max_chain: usize,
        nice: usize,
    ) -> (usize, usize) {
        let d = self.data;
        let max_len = MAX_MATCH.min(d.len() - i);
        if max_len < MIN_MATCH {
            return (0, 0);
        }
        let mut best = prev_len.max(MIN_MATCH - 1);
        if best >= max_len {
            return (0, 0);
        }
        let mut best_dist = 0;
        let mut chain = 0;
        let nice_cap = nice.min(max_len);
        let i01 = u16::from_le_bytes([d[i], d[i + 1]]);
        let mut best_end = u16::from_le_bytes([d[i + best - 1], d[i + best]]);
        let window_limit = self.prev.len().min(WSIZE);

        while cand != NIL && chain < max_chain {
            let c = cand as usize;
            if c >= i || i - c >= window_limit {
                break;
            }
            if best < max_len
                && u16::from_le_bytes([d[c + best - 1], d[c + best]]) == best_end
                && u16::from_le_bytes([d[c], d[c + 1]]) == i01
            {
                let mut l = 2usize;
                while l + 8 <= max_len {
                    let a = u64::from_le_bytes([
                        d[c + l],
                        d[c + l + 1],
                        d[c + l + 2],
                        d[c + l + 3],
                        d[c + l + 4],
                        d[c + l + 5],
                        d[c + l + 6],
                        d[c + l + 7],
                    ]);
                    let b = u64::from_le_bytes([
                        d[i + l],
                        d[i + l + 1],
                        d[i + l + 2],
                        d[i + l + 3],
                        d[i + l + 4],
                        d[i + l + 5],
                        d[i + l + 6],
                        d[i + l + 7],
                    ]);
                    let diff = a ^ b;
                    if diff != 0 {
                        l += (diff.trailing_zeros() / 8) as usize;
                        break;
                    }
                    l += 8;
                }
                if l + 8 > max_len {
                    while l < max_len && d[c + l] == d[i + l] {
                        l += 1;
                    }
                }
                if l > best {
                    best = l;
                    best_dist = i - c;
                    if l >= nice_cap {
                        break;
                    }
                    best_end = u16::from_le_bytes([d[i + best - 1], d[i + best]]);
                }
            }
            cand = self.prev[c & self.prev_mask];
            chain += 1;
        }
        if best_dist == 0 {
            (0, 0)
        } else {
            (best, best_dist)
        }
    }

    #[inline]
    fn literal(&mut self, b: u8) {
        self.syms.push(b as u32);
        self.covered += 1;
        self.maybe_flush();
    }

    #[inline]
    fn matched(&mut self, len: usize, dist: usize) {
        self.syms
            .push(MATCH_FLAG | ((len - MIN_MATCH) as u32) << 16 | (dist - 1) as u32);
        self.covered += len;
        self.maybe_flush();
    }

    #[inline]
    fn maybe_flush(&mut self) {
        if self.syms.len() >= BLOCK_SYMBOLS {
            self.flush_block(false);
        }
    }

    /// Greedy LZ77 on large buffers (`> 256 KB`), lazy matching on smaller streams.
    fn run(&mut self, last: bool) {
        let n = self.data.len();
        if n > 256_000 {
            let d = self.data;
            let mut i = 0;
            while i < n {
                if i > 0 && i + MIN_MATCH <= n && d[i] == d[i - 1] {
                    let b = d[i - 1];
                    if d[i + 1] == b && d[i + 2] == b {
                        let max_len = MAX_MATCH.min(n - i);
                        let pat = (b as u64) * 0x0101_0101_0101_0101;
                        let mut l = 3usize;
                        while l + 8 <= max_len {
                            let w = u64::from_le_bytes([
                                d[i + l],
                                d[i + l + 1],
                                d[i + l + 2],
                                d[i + l + 3],
                                d[i + l + 4],
                                d[i + l + 5],
                                d[i + l + 6],
                                d[i + l + 7],
                            ]);
                            let diff = w ^ pat;
                            if diff != 0 {
                                l += (diff.trailing_zeros() / 8) as usize;
                                break;
                            }
                            l += 8;
                        }
                        if l + 8 > max_len {
                            while l < max_len && d[i + l] == b {
                                l += 1;
                            }
                        }
                        self.matched(l, 1);
                        self.insert(i + l - 1);
                        i += l;
                        continue;
                    }
                }
                let cand = self.insert(i);
                let (len, dist) = if cand != NIL {
                    self.longest_match(i, cand, 0, 6, MAX_MATCH)
                } else {
                    (0, 0)
                };
                if len >= MIN_MATCH {
                    self.matched(len, dist);
                    if len <= 4 {
                        for p in i + 1..i + len {
                            self.insert(p);
                        }
                    } else {
                        self.insert(i + len - 1);
                    }
                    i += len;
                } else {
                    self.literal(d[i]);
                    i += 1;
                }
            }
            self.flush_block(last);
            return;
        }
        let mut i = 0;
        let mut pending: Option<(usize, usize)> = None;
        while i < n {
            let cand = self.insert(i);
            let prev_len = pending.map_or(0, |p| p.0);
            let (len, dist) = if cand != NIL && prev_len < LAZY_LIMIT {
                self.longest_match(i, cand, prev_len, MAX_CHAIN, NICE_MATCH)
            } else {
                (0, 0)
            };
            match pending {
                Some((plen, pdist)) if len <= plen => {
                    // Emit the match that starts at i - 1; i is already hashed.
                    self.matched(plen, pdist);
                    if plen <= 16 {
                        for p in i + 1..i - 1 + plen {
                            self.insert(p);
                        }
                    } else {
                        for p in i + 1..(i + 8).min(i - 1 + plen) {
                            self.insert(p);
                        }
                        let tail = (i - 1 + plen).saturating_sub(2).max(i + 8);
                        for p in tail..i - 1 + plen {
                            self.insert(p);
                        }
                    }
                    i = i - 1 + plen;
                    pending = None;
                    continue;
                }
                Some(_) => self.literal(self.data[i - 1]),
                None => {}
            }
            if len >= MIN_MATCH {
                pending = Some((len, dist));
            } else {
                pending = None;
                self.literal(self.data[i]);
            }
            i += 1;
        }
        if let Some((plen, pdist)) = pending {
            self.matched(plen, pdist);
        }
        self.flush_block(last);
    }

    fn flush_block(&mut self, last: bool) {
        let syms = std::mem::take(&mut self.syms);
        let raw = &self.data[self.block_start..self.block_start + self.covered];
        let mut lit_freq = [0u32; 286];
        let mut dist_freq = [0u32; 30];
        let mut extra_bits = 0u64;
        for &s in &syms {
            if s & MATCH_FLAG == 0 {
                lit_freq[s as usize] += 1;
            } else {
                let ls = len_symbol(((s >> 16) & 0xff) as usize + MIN_MATCH);
                let ds = dist_symbol((s & 0xffff) as usize + 1);
                lit_freq[ls] += 1;
                dist_freq[ds] += 1;
                extra_bits += LEN_EXTRA[ls - 257] as u64 + DIST_EXTRA[ds] as u64;
            }
        }
        lit_freq[256] = 1;

        let cost = |ll: &[u8], dl: &[u8]| -> u64 {
            let l: u64 = lit_freq
                .iter()
                .zip(ll)
                .map(|(&f, &b)| f as u64 * b as u64)
                .sum();
            let d: u64 = dist_freq
                .iter()
                .zip(dl)
                .map(|(&f, &b)| f as u64 * b as u64)
                .sum();
            l + d + extra_bits
        };

        // Dynamic tables.
        let lit_lens = huffman_lengths(&lit_freq, 15);
        let dist_lens = huffman_lengths(&dist_freq, 15);
        let hlit = 257.max(lit_lens.iter().rposition(|&l| l > 0).map_or(0, |p| p + 1));
        let hdist = 1.max(dist_lens.iter().rposition(|&l| l > 0).map_or(0, |p| p + 1));
        let mut all = [0u8; 286 + 30];
        all[..hlit].copy_from_slice(&lit_lens[..hlit]);
        all[hlit..hlit + hdist].copy_from_slice(&dist_lens[..hdist]);
        let rle = rle_code_lengths(&all[..hlit + hdist]);
        let mut cl_freq = [0u32; 19];
        for &(sym, _) in &rle {
            cl_freq[sym as usize] += 1;
        }
        let cl_lens = huffman_lengths(&cl_freq, 7);
        let hclen = 4.max(
            CL_ORDER
                .iter()
                .rposition(|&i| cl_lens[i] > 0)
                .map_or(0, |p| p + 1),
        );
        let rle_bits: u64 = rle
            .iter()
            .map(|&(sym, _)| cl_lens[sym as usize] as u64 + rle_extra_bits(sym) as u64)
            .sum();
        let dyn_bits = 3 + 14 + 3 * hclen as u64 + rle_bits + cost(&lit_lens, &dist_lens);

        let fixed_bits = 3 + cost(&FIXED_LIT_LENS[..286], &[5u8; 30]);
        let chunks = raw.len().div_ceil(65535).max(1) as u64;
        let stored_bits = (raw.len() as u64 + 5 * chunks) * 8 + 7;

        if stored_bits <= dyn_bits.min(fixed_bits) {
            write_stored(&mut self.w, raw, last);
        } else if fixed_bits <= dyn_bits {
            self.w.put(last as u32, 1);
            self.w.put(1, 2);
            let lc = canonical_codes::<288>(&FIXED_LIT_LENS);
            let dc = canonical_codes::<30>(&[5u8; 30]);
            self.write_symbols(&syms, &lc, &FIXED_LIT_LENS, &dc, &[5u8; 30]);
        } else {
            let w = &mut self.w;
            w.put(last as u32, 1);
            w.put(2, 2);
            w.put((hlit - 257) as u32, 5);
            w.put((hdist - 1) as u32, 5);
            w.put((hclen - 4) as u32, 4);
            for &i in &CL_ORDER[..hclen] {
                w.put(cl_lens[i] as u32, 3);
            }
            let clc = canonical_codes::<19>(&cl_lens);
            for &(sym, extra) in &rle {
                w.put(clc[sym as usize] as u32, cl_lens[sym as usize] as u32);
                let eb = rle_extra_bits(sym);
                if eb > 0 {
                    w.put(extra as u32, eb);
                }
            }
            let lc = canonical_codes::<286>(&lit_lens);
            let dc = canonical_codes::<30>(&dist_lens);
            self.write_symbols(&syms, &lc, &lit_lens, &dc, &dist_lens);
        }

        self.block_start += self.covered;
        self.covered = 0;
        self.syms = syms;
        self.syms.clear();
    }

    fn write_symbols(&mut self, syms: &[u32], lc: &[u16], ll: &[u8], dc: &[u16], dl: &[u8]) {
        let w = &mut self.w;
        for &s in syms {
            if s & MATCH_FLAG == 0 {
                w.put(lc[s as usize] as u32, ll[s as usize] as u32);
            } else {
                let len = ((s >> 16) & 0xff) as usize + MIN_MATCH;
                let dist = (s & 0xffff) as usize + 1;
                let ls = len_symbol(len);
                let mut code = lc[ls] as u32;
                let mut bits = ll[ls] as u32;
                let le = LEN_EXTRA[ls - 257] as u32;
                if le > 0 {
                    code |= ((len - LEN_BASE[ls - 257] as usize) as u32) << bits;
                    bits += le;
                }
                w.put(code, bits);

                let ds = dist_symbol(dist);
                let mut dcode = dc[ds] as u32;
                let mut dbits = dl[ds] as u32;
                let de = DIST_EXTRA[ds] as u32;
                if de > 0 {
                    dcode |= ((dist - DIST_BASE[ds] as usize) as u32) << dbits;
                    dbits += de;
                }
                w.put(dcode, dbits);
            }
        }
        w.put(lc[256] as u32, ll[256] as u32);
    }
}

/// Extra bits after a code-length symbol.
#[inline]
fn rle_extra_bits(sym: u8) -> u32 {
    match sym {
        16 => 2,
        17 => 3,
        18 => 7,
        _ => 0,
    }
}

/// Run-length code a sequence of code lengths with the code-length alphabet (0-15 literal,
/// 16 = repeat previous 3-6, 17 = 3-10 zeros, 18 = 11-138 zeros).
fn rle_code_lengths(lens: &[u8]) -> Vec<(u8, u8)> {
    let mut out = Vec::with_capacity(lens.len());
    let mut i = 0;
    while i < lens.len() {
        let l = lens[i];
        let mut run = 1;
        while i + run < lens.len() && lens[i + run] == l {
            run += 1;
        }
        if l == 0 {
            let mut r = run;
            while r >= 11 {
                let k = r.min(138);
                out.push((18, (k - 11) as u8));
                r -= k;
            }
            if r >= 3 {
                out.push((17, (r - 3) as u8));
                r = 0;
            }
            for _ in 0..r {
                out.push((0, 0));
            }
        } else {
            out.push((l, 0));
            let mut r = run - 1;
            while r >= 3 {
                let k = r.min(6);
                out.push((16, (k - 3) as u8));
                r -= k;
            }
            for _ in 0..r {
                out.push((l, 0));
            }
        }
        i += run;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
    }

    fn samples() -> Vec<Vec<u8>> {
        let mut rng = Rng(0x1234_5678_9abc_def1);
        let random: Vec<u8> = (0..70_000).map(|_| rng.next() as u8).collect();
        let text =
            b"Ferritex deflate test: the quick brown fox jumps over the lazy dog. ".repeat(2_000);
        let mut mixed = Vec::new();
        for i in 0..200_000u32 {
            mixed.push(if i % 7 == 0 {
                (rng.next() % 4) as u8
            } else {
                (i / 300) as u8
            });
        }
        vec![
            Vec::new(),
            vec![0],
            vec![7; 1],
            vec![0xab; 100_000],
            b"abcabcabcabcabcabcabcabcx".to_vec(),
            random,
            text,
            mixed,
            (0..=255u8).collect(),
        ]
    }

    #[test]
    fn compress_round_trips() {
        for data in samples() {
            let z = zlib_compress(&data);
            let back = zlib_decompress_limited(&z, data.len()).expect("round trip");
            assert_eq!(back, data);
            let s = zlib_wrap_stored(&data);
            assert_eq!(zlib_decompress_limited(&s, data.len()).unwrap(), data);
            // Compressible inputs must actually shrink.
            if data.len() >= 100_000 {
                assert!(
                    z.len() < data.len() / 2 || data.len() == 70_000,
                    "{}",
                    z.len()
                );
            }
        }
        assert!(zlib_compress(&[0xab; 100_000]).len() < 400);
    }

    #[test]
    fn symbol_mappings_match_the_tables() {
        for len in 3..=258 {
            let s = len_symbol(len) - 257;
            assert!(len >= LEN_BASE[s] as usize);
            assert!(len - (LEN_BASE[s] as usize) < 1 << LEN_EXTRA[s]);
        }
        for dist in 1..=32768 {
            let s = dist_symbol(dist);
            assert!(dist >= DIST_BASE[s] as usize);
            assert!(dist - (DIST_BASE[s] as usize) < 1 << DIST_EXTRA[s]);
        }
    }

    #[test]
    fn huffman_lengths_are_limited_and_complete() {
        // Fibonacci frequencies force deep trees.
        let mut freq = [0u32; 40];
        let (mut a, mut b) = (1u32, 1u32);
        for f in freq.iter_mut() {
            *f = a;
            let c = a.saturating_add(b);
            a = b;
            b = c;
        }
        for limit in [7, 15] {
            let lens = huffman_lengths(&freq[..30], limit);
            assert!(lens.iter().all(|&l| l as u32 <= limit && l > 0));
            let kraft: f64 = lens.iter().map(|&l| 0.5f64.powi(l as i32)).sum();
            assert!((kraft - 1.0).abs() < 1e-12, "kraft {kraft}");
        }
        assert_eq!(huffman_lengths(&[0, 5, 0], 15), vec![1, 1, 0]);
        assert_eq!(huffman_lengths(&[0, 0, 0], 7), vec![1, 1, 0]);
    }

    #[test]
    fn corrupt_streams_are_refused() {
        let data = b"Ferritex inflate verification payload ".repeat(30);
        let z = zlib_compress(&data);
        // Adler-32 trailer.
        let mut bad = z.clone();
        let n = bad.len();
        bad[n - 1] ^= 1;
        assert!(matches!(
            zlib_decompress_limited(&bad, usize::MAX),
            Err(InflateError::ChecksumMismatch { .. })
        ));
        // Missing trailer.
        assert_eq!(
            zlib_decompress_limited(&z[..n - 2], usize::MAX),
            Err(InflateError::Truncated)
        );
        // Trailing garbage after the trailer is ignored.
        let mut extra = z.clone();
        extra.extend_from_slice(b"garbage");
        assert_eq!(zlib_decompress_limited(&extra, usize::MAX).unwrap(), data);
        // Output cap.
        assert_eq!(
            zlib_decompress_limited(&z, data.len() - 1),
            Err(InflateError::OutputLimit(data.len() - 1))
        );
        // Header checks.
        assert!(zlib_decompress_limited(&[0x78, 0x9d, 3, 0], 10).is_err());
        assert!(zlib_decompress_limited(&[0x7a, 0x9c - 2, 3, 0], 10).is_err());
        assert!(zlib_decompress_limited(&[0x78, 0xbb, 0, 0, 0, 0, 3, 0], 10).is_err());
        // Every truncation and every single-bit flip fails cleanly or decodes to something
        // whose Adler-32 matched.
        for cut in 0..z.len() {
            assert!(zlib_decompress_limited(&z[..cut], usize::MAX).is_err());
        }
        for byte in 2..z.len() - 4 {
            for bit in 0..8 {
                let mut v = z.clone();
                v[byte] ^= 1 << bit;
                if let Ok(out) = zlib_decompress_limited(&v, 1 << 20) {
                    assert_eq!(out, data, "bit flip at {byte}:{bit} decoded differently");
                }
            }
        }
    }

    #[test]
    fn bomb_is_stopped_at_the_cap() {
        let zeros = vec![0u8; 8 << 20];
        let z = zlib_compress(&zeros);
        assert!(z.len() < 16 << 10, "{}", z.len());
        assert_eq!(
            zlib_decompress_limited(&z, 1 << 20),
            Err(InflateError::OutputLimit(1 << 20))
        );
        assert_eq!(zlib_decompress_limited(&z, 8 << 20).unwrap().len(), 8 << 20);
    }

    #[test]
    fn crc32_matches_reference_values() {
        assert_eq!(crc32(b""), 0);
        assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
        assert_eq!(crc32(b"IEND"), 0xae42_6082);
        assert_eq!(crc32_update(crc32(b"1234"), b"56789"), 0xcbf4_3926);
        assert_eq!(adler32(b"Wikipedia"), 0x11e6_0398);
        let max_bytes = vec![0xffu8; 20_000];
        let seed = (65520u32 << 16) | 65520u32;
        assert_eq!(adler32_update(seed, &max_bytes), adler32_update_scalar(seed, &max_bytes));
        for len in [0usize, 1, 15, 16, 17, 5551, 5552, 5553, 11104, 19999] {
            assert_eq!(adler32(&max_bytes[..len]), adler32_update_scalar(1, &max_bytes[..len]));
        }
    }

    #[test]
    fn parallel_large_zlib_roundtrips_and_combines_adler32() {
        let mut buf = Vec::with_capacity(5 << 20);
        for i in 0..(5 << 20) {
            buf.push(((i * 31 + (i >> 7) * 17) & 0xFF) as u8);
        }
        let z = zlib_compress_large(&buf);
        let tail_adler = u32::from_be_bytes(z[z.len() - 4..].try_into().unwrap());
        assert_eq!(tail_adler, adler32(&buf));
        let dec = zlib_decompress_limited(&z, 6 << 20).expect("valid RFC 1950/1951 stream");
        assert_eq!(dec, buf);
    }
}
