/// Identifies an input source file inside `ferritex-vfs`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct FileId(pub u16);

impl FileId {
    pub const MAIN: Self = Self(0);
    pub const BUILTIN: Self = Self(u16::MAX);
}

thread_local! {
    static HASH_OFFSETS: core::cell::Cell<bool> = const { core::cell::Cell::new(true) };
}

/// Run `f` with source spans hashing only their file, not their offsets and lines: a
/// checkpoint's state must not depend on where in the source its material came from, or no
/// checkpoint after a length-changing edit could match its old self (early cutoff).
pub fn hash_without_span_offsets<R>(f: impl FnOnce() -> R) -> R {
    let prev = HASH_OFFSETS.with(|c| c.replace(false));
    let r = f();
    HASH_OFFSETS.with(|c| c.set(prev));
    r
}

/// Source byte range and 1-based line number carried from tokenization through
/// layout boxes into `PageDisplayList` for instant SyncTeX forward/backward lookup.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct SourceSpan {
    pub file: FileId,
    pub start: u32,
    pub end: u32,
    pub line: u32,
}

impl core::hash::Hash for SourceSpan {
    fn hash<H: core::hash::Hasher>(&self, h: &mut H) {
        self.file.hash(h);
        if HASH_OFFSETS.with(|c| c.get()) {
            self.start.hash(h);
            self.end.hash(h);
            self.line.hash(h);
        }
    }
}

impl SourceSpan {
    /// Shift a main-file span that starts at or after `from` (old coordinates) by an edit
    /// that changed the source length by `byte_delta` and the line count by `line_delta`.
    #[inline]
    pub fn shift_after(&mut self, from: usize, byte_delta: isize, line_delta: i32) {
        if self.file == FileId::MAIN && (self.start != 0 || self.end != 0) && self.start as usize >= from {
            self.start = (self.start as isize + byte_delta).max(0) as u32;
            self.end = (self.end as isize + byte_delta).max(0) as u32;
            if self.line > 0 {
                self.line = (self.line as i64 + line_delta as i64).max(1) as u32;
            }
        }
    }

    #[inline]
    pub const fn new(file: FileId, start: u32, end: u32, line: u32) -> Self {
        Self {
            file,
            start,
            end,
            line,
        }
    }

    #[inline]
    pub const fn merge(self, other: Self) -> Self {
        if self.file.0 != other.file.0 {
            return self;
        }
        Self {
            file: self.file,
            start: if self.start < other.start {
                self.start
            } else {
                other.start
            },
            end: if self.end > other.end {
                self.end
            } else {
                other.end
            },
            line: if self.line <= other.line && self.line != 0 {
                self.line
            } else {
                other.line
            },
        }
    }
}
