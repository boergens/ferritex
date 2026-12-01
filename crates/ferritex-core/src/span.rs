/// Identifies an input source file inside `ferritex-vfs`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct FileId(pub u16);

impl FileId {
    pub const MAIN: Self = Self(0);
    pub const BUILTIN: Self = Self(u16::MAX);
}

/// Source byte range and 1-based line number carried from tokenization through
/// layout boxes into `PageDisplayList` for instant SyncTeX forward/backward lookup.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct SourceSpan {
    pub file: FileId,
    pub start: u32,
    pub end: u32,
    pub line: u32,
}

impl SourceSpan {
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
