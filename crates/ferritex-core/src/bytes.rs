//! Bounds-checked byte reader shared by every binary-file parser (format dumps, asset bundles,
//! TFM/VF/PFB fonts, PNG/JPEG images).
//!
//! All offset arithmetic is `checked_*`, so a hostile length field can never wrap a `usize`
//! (which matters on 32-bit `wasm32`, where `pos + len` overflows long before memory runs out).
//! Allocation sizes taken from file data should go through [`ByteReader::count`], which
//! refuses counts that could not possibly fit into the bytes that remain.

use core::fmt;

/// Error produced by [`ByteReader`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReadError {
    /// A read of `needed` bytes at `offset` ran past the end of the data.
    Eof {
        offset: usize,
        needed: usize,
        available: usize,
    },
    /// A count field promised more items than the remaining bytes (or the parser's cap) allow.
    TooMany {
        offset: usize,
        what: &'static str,
        count: u64,
        limit: u64,
    },
    /// An absolute seek target lies outside the data.
    BadSeek { target: u64, len: usize },
}

impl fmt::Display for ReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Eof {
                offset,
                needed,
                available,
            } => write!(
                f,
                "unexpected end of data at byte {offset}: needed {needed} byte(s), {available} left"
            ),
            Self::TooMany {
                offset,
                what,
                count,
                limit,
            } => write!(
                f,
                "implausible {what} count {count} at byte {offset} (at most {limit} possible)"
            ),
            Self::BadSeek { target, len } => {
                write!(f, "offset {target} lies outside the {len}-byte data")
            }
        }
    }
}

impl std::error::Error for ReadError {}

impl From<ReadError> for String {
    fn from(e: ReadError) -> Self {
        e.to_string()
    }
}

pub type ReadResult<T> = Result<T, ReadError>;

/// Cursor over a byte slice whose every accessor returns `Err` instead of panicking.
#[derive(Clone, Debug)]
pub struct ByteReader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> ByteReader<'a> {
    #[inline]
    pub const fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    /// Reader positioned at absolute offset `pos` (which may equal `data.len()`).
    pub fn at(data: &'a [u8], pos: usize) -> ReadResult<Self> {
        let mut r = Self::new(data);
        r.seek(pos)?;
        Ok(r)
    }

    #[inline]
    pub fn position(&self) -> usize {
        self.pos
    }

    /// Total length of the underlying data.
    #[inline]
    pub fn len(&self) -> usize {
        self.data.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.data.is_empty()
    }

    #[inline]
    pub fn remaining(&self) -> usize {
        self.data.len() - self.pos
    }

    #[inline]
    pub fn is_at_end(&self) -> bool {
        self.pos >= self.data.len()
    }

    /// The whole underlying slice.
    #[inline]
    pub fn data(&self) -> &'a [u8] {
        self.data
    }

    /// The unread remainder.
    #[inline]
    pub fn rest(&self) -> &'a [u8] {
        &self.data[self.pos..]
    }

    pub fn seek(&mut self, pos: usize) -> ReadResult<()> {
        if pos > self.data.len() {
            return Err(ReadError::BadSeek {
                target: pos as u64,
                len: self.data.len(),
            });
        }
        self.pos = pos;
        Ok(())
    }

    pub fn skip(&mut self, n: usize) -> ReadResult<()> {
        self.bytes(n).map(|_| ())
    }

    #[inline]
    fn eof(&self, needed: usize) -> ReadError {
        ReadError::Eof {
            offset: self.pos,
            needed,
            available: self.remaining(),
        }
    }

    /// Borrow the next `n` bytes.
    #[inline]
    pub fn bytes(&mut self, n: usize) -> ReadResult<&'a [u8]> {
        if n > self.remaining() {
            return Err(self.eof(n));
        }
        let s = &self.data[self.pos..self.pos + n];
        self.pos += n;
        Ok(s)
    }

    /// Like [`ByteReader::bytes`] for a length read from the file as `u64`/`u32`.
    pub fn bytes_u64(&mut self, n: u64) -> ReadResult<&'a [u8]> {
        if n > self.remaining() as u64 {
            return Err(ReadError::Eof {
                offset: self.pos,
                needed: usize::try_from(n).unwrap_or(usize::MAX),
                available: self.remaining(),
            });
        }
        self.bytes(n as usize)
    }

    #[inline]
    pub fn array<const N: usize>(&mut self) -> ReadResult<[u8; N]> {
        let s = self.bytes(N)?;
        let mut out = [0u8; N];
        out.copy_from_slice(s);
        Ok(out)
    }

    #[inline]
    pub fn peek_u8(&self) -> Option<u8> {
        self.data.get(self.pos).copied()
    }

    #[inline]
    pub fn u8(&mut self) -> ReadResult<u8> {
        Ok(self.array::<1>()?[0])
    }

    #[inline]
    pub fn u16_le(&mut self) -> ReadResult<u16> {
        Ok(u16::from_le_bytes(self.array()?))
    }

    #[inline]
    pub fn u16_be(&mut self) -> ReadResult<u16> {
        Ok(u16::from_be_bytes(self.array()?))
    }

    #[inline]
    pub fn u32_le(&mut self) -> ReadResult<u32> {
        Ok(u32::from_le_bytes(self.array()?))
    }

    #[inline]
    pub fn u32_be(&mut self) -> ReadResult<u32> {
        Ok(u32::from_be_bytes(self.array()?))
    }

    #[inline]
    pub fn i32_le(&mut self) -> ReadResult<i32> {
        Ok(i32::from_le_bytes(self.array()?))
    }

    #[inline]
    pub fn i32_be(&mut self) -> ReadResult<i32> {
        Ok(i32::from_be_bytes(self.array()?))
    }

    #[inline]
    pub fn u64_le(&mut self) -> ReadResult<u64> {
        Ok(u64::from_le_bytes(self.array()?))
    }

    /// Unsigned big-endian integer of `k` (`1..=4`) bytes, as used by DVI/VF opcodes.
    pub fn uint_be(&mut self, k: usize) -> ReadResult<u32> {
        let s = self.bytes(k.clamp(1, 4))?;
        Ok(s.iter().fold(0u32, |v, &b| (v << 8) | b as u32))
    }

    /// Sign-extended big-endian integer of `k` (`1..=4`) bytes.
    pub fn sint_be(&mut self, k: usize) -> ReadResult<i32> {
        let s = self.bytes(k.clamp(1, 4))?;
        let first = (s[0] as i8) as i32;
        Ok(s[1..].iter().fold(first, |v, &b| (v << 8) | b as i32))
    }

    /// Validate an item count read from the file before using it to size an allocation or a
    /// loop: every item occupies at least `min_item_size` bytes of what remains, and there are
    /// at most `limit` of them.
    pub fn count(
        &self,
        count: u64,
        min_item_size: usize,
        limit: usize,
        what: &'static str,
    ) -> ReadResult<usize> {
        let by_bytes = if min_item_size == 0 {
            u64::MAX
        } else {
            (self.remaining() / min_item_size) as u64
        };
        let max = by_bytes.min(limit as u64);
        if count > max {
            return Err(ReadError::TooMany {
                offset: self.pos,
                what,
                count,
                limit: max,
            });
        }
        Ok(count as usize)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_both_endians_and_stops_at_eof() {
        let data = [1u8, 2, 3, 4, 5, 6, 7, 8, 9];
        let mut r = ByteReader::new(&data);
        assert_eq!(r.u16_le().unwrap(), 0x0201);
        assert_eq!(r.u16_be().unwrap(), 0x0304);
        assert_eq!(r.u32_be().unwrap(), 0x0506_0708);
        assert_eq!(r.remaining(), 1);
        assert!(matches!(r.u32_le(), Err(ReadError::Eof { needed: 4, .. })));
        // A failed read does not move the cursor.
        assert_eq!(r.u8().unwrap(), 9);
        assert!(r.u8().is_err());
        assert!(r.is_at_end());
    }

    #[test]
    fn huge_lengths_never_wrap() {
        let data = [0u8; 16];
        let mut r = ByteReader::at(&data, 8).unwrap();
        assert!(r.bytes(usize::MAX).is_err());
        assert!(r.bytes(usize::MAX - 4).is_err());
        assert!(r.bytes_u64(u64::MAX).is_err());
        assert!(r.skip(usize::MAX).is_err());
        assert!(ByteReader::at(&data, 17).is_err());
        assert_eq!(r.position(), 8);
        assert_eq!(r.sint_be(2).unwrap(), 0);
        assert_eq!(r.uint_be(4).unwrap(), 0);
    }

    #[test]
    fn count_is_checked_against_remaining_bytes_and_cap() {
        let data = [0u8; 40];
        let r = ByteReader::new(&data);
        assert_eq!(r.count(10, 4, 100, "item").unwrap(), 10);
        assert!(r.count(11, 4, 100, "item").is_err());
        assert!(r.count(u64::MAX, 4, usize::MAX, "item").is_err());
        assert!(r.count(5, 1, 4, "item").is_err());
        assert_eq!(r.count(1_000, 0, 1_000, "item").unwrap(), 1_000);
    }

    #[test]
    fn signed_reads_sign_extend() {
        let data = [0xff, 0xfe, 0x80, 0x00, 0x00];
        let mut r = ByteReader::new(&data);
        assert_eq!(r.sint_be(1).unwrap(), -1);
        assert_eq!(r.sint_be(1).unwrap(), -2);
        assert_eq!(r.sint_be(3).unwrap(), -0x80_0000);
    }
}
