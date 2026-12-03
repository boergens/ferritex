const UNSET: u32 = u32::MAX;

/// Interned TeX control sequence identifier (e.g., `\vspace`, `\section`, or active `~`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct CsId(pub u32);

const ACTIVE_PREFIX: &str = "\x01active:";

#[derive(Clone, Copy, Debug)]
struct InternSlot {
    /// Upper 16 bits: hash tag; lower 16 bits: `name.len().min(0xffff)`.
    tag_len: u32,
    /// Assigned `CsId` or `UNSET` when empty.
    id: u32,
}

impl InternSlot {
    const EMPTY: Self = Self {
        tag_len: 0,
        id: UNSET,
    };
}

#[inline]
fn hash_bytes_fast(bytes: &[u8]) -> u64 {
    const K: u64 = 0x517c_c1b7_2722_0a95;
    let len = bytes.len();
    let mut h = (len as u64).wrapping_mul(K);
    let mut i = 0;
    while i + 8 <= len {
        let w = u64::from_le_bytes([
            bytes[i],
            bytes[i + 1],
            bytes[i + 2],
            bytes[i + 3],
            bytes[i + 4],
            bytes[i + 5],
            bytes[i + 6],
            bytes[i + 7],
        ]);
        h = (h.rotate_left(5) ^ w).wrapping_mul(K);
        i += 8;
    }
    if i + 4 <= len {
        let w = u32::from_le_bytes([bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]]) as u64;
        h = (h.rotate_left(5) ^ w).wrapping_mul(K);
        i += 4;
    }
    while i < len {
        h = (h.rotate_left(5) ^ bytes[i] as u64).wrapping_mul(K);
        i += 1;
    }
    h ^ (h >> 32)
}

#[inline]
fn slot_tag_len(hash: u64, len: usize) -> u32 {
    ((hash as u32) & 0xffff_0000) | (len.min(0xffff) as u32)
}

/// Append-only symbol interner for TeX control sequence names and active characters.
/// Because IDs are assigned monotonically and never invalidated, all `CsId`s
/// remain valid across arbitrary Copy-on-Write checkpoint rollbacks without copying strings.
#[derive(Clone, Debug)]
pub struct SymbolInterner {
    slots: Vec<InternSlot>,
    names: Vec<Box<str>>,
    empty_id: u32,
    /// O(1) lookup table for single-byte ASCII control sequences (`\,`, `\\`, `\@`, ...).
    single_ascii: Box<[u32; 128]>,
    /// O(1) lookup table for active characters in `U+0000..=U+00FF` (`~`, `^^M`, UTF-8 lead bytes).
    active_ascii: Box<[u32; 256]>,
}

impl Default for SymbolInterner {
    fn default() -> Self {
        Self::new()
    }
}

impl SymbolInterner {
    pub fn new() -> Self {
        Self {
            slots: vec![InternSlot::EMPTY; 1024],
            names: Vec::with_capacity(512),
            empty_id: UNSET,
            single_ascii: Box::new([UNSET; 128]),
            active_ascii: Box::new([UNSET; 256]),
        }
    }

    #[inline]
    fn record_fast_caches(&mut self, name: &str, id: CsId) {
        let bytes = name.as_bytes();
        if bytes.is_empty() {
            self.empty_id = id.0;
        } else if bytes.len() == 1 && bytes[0] < 128 {
            self.single_ascii[bytes[0] as usize] = id.0;
        } else if let Some(rest) = name.strip_prefix(ACTIVE_PREFIX) {
            let mut chars = rest.chars();
            if let (Some(ch), None) = (chars.next(), chars.next()) {
                if (ch as u32) < 256 {
                    self.active_ascii[ch as usize] = id.0;
                }
            }
        }
    }

    #[cold]
    fn grow_and_rehash(&mut self) {
        let new_cap = (self.slots.len() * 2).max(64);
        let mut new_slots = vec![InternSlot::EMPTY; new_cap];
        let mask = new_cap - 1;
        for (i, name) in self.names.iter().enumerate() {
            let bytes = name.as_bytes();
            let h = hash_bytes_fast(bytes);
            let tl = slot_tag_len(h, bytes.len());
            let mut idx = (h as usize) & mask;
            while new_slots[idx].id != UNSET {
                idx = (idx + 1) & mask;
            }
            new_slots[idx] = InternSlot {
                tag_len: tl,
                id: i as u32,
            };
        }
        self.slots = new_slots;
    }

    #[inline]
    pub fn intern(&mut self, name: &str) -> CsId {
        let bytes = name.as_bytes();
        if bytes.len() == 1 && bytes[0] < 128 {
            let cached = self.single_ascii[bytes[0] as usize];
            if cached != UNSET {
                return CsId(cached);
            }
        } else if bytes.is_empty() && self.empty_id != UNSET {
            return CsId(self.empty_id);
        }

        let mask = self.slots.len() - 1;
        let h = hash_bytes_fast(bytes);
        let tl = slot_tag_len(h, bytes.len());
        let mut idx = (h as usize) & mask;
        loop {
            let slot = self.slots[idx];
            if slot.id == UNSET {
                break;
            }
            if slot.tag_len == tl && self.names[slot.id as usize].as_bytes() == bytes {
                return CsId(slot.id);
            }
            idx = (idx + 1) & mask;
        }

        let id = CsId(self.names.len() as u32);
        let boxed: Box<str> = name.into();
        self.names.push(boxed);
        self.record_fast_caches(name, id);
        if self.names.len() * 2 > self.slots.len() {
            self.grow_and_rehash();
        } else {
            self.slots[idx] = InternSlot {
                tag_len: tl,
                id: id.0,
            };
        }
        id
    }

    /// Intern an active character (`CatCode::Active = 13`, such as `~`, `'`, `^^M`)
    /// into a distinct namespace from single-letter control sequences (`\~` vs `~`).
    #[inline]
    pub fn intern_active(&mut self, ch: char) -> CsId {
        if (ch as u32) < 256 {
            let cached = self.active_ascii[ch as usize];
            if cached != UNSET {
                return CsId(cached);
            }
        }
        let mut buf = [0u8; 12];
        buf[..ACTIVE_PREFIX.len()].copy_from_slice(ACTIVE_PREFIX.as_bytes());
        let encoded = ch.encode_utf8(&mut buf[ACTIVE_PREFIX.len()..]);
        let len = ACTIVE_PREFIX.len() + encoded.len();
        let key = core::str::from_utf8(&buf[..len]).unwrap();
        let id = self.intern(key);
        if (ch as u32) < 256 {
            self.active_ascii[ch as usize] = id.0;
        }
        id
    }

    #[inline]
    pub fn resolve_active_char(&self, id: CsId) -> Option<char> {
        let s = self.resolve(id);
        s.strip_prefix(ACTIVE_PREFIX).and_then(|rest| rest.chars().next())
    }

    #[inline]
    pub fn lookup(&self, name: &str) -> Option<CsId> {
        let bytes = name.as_bytes();
        if bytes.len() == 1 && bytes[0] < 128 {
            let cached = self.single_ascii[bytes[0] as usize];
            return (cached != UNSET).then_some(CsId(cached));
        } else if bytes.is_empty() {
            return (self.empty_id != UNSET).then_some(CsId(self.empty_id));
        }
        let mask = self.slots.len() - 1;
        let h = hash_bytes_fast(bytes);
        let tl = slot_tag_len(h, bytes.len());
        let mut idx = (h as usize) & mask;
        loop {
            let slot = self.slots[idx];
            if slot.id == UNSET {
                return None;
            }
            if slot.tag_len == tl && self.names[slot.id as usize].as_bytes() == bytes {
                return Some(CsId(slot.id));
            }
            idx = (idx + 1) & mask;
        }
    }

    #[inline]
    pub fn resolve(&self, id: CsId) -> &str {
        self.names
            .get(id.0 as usize)
            .map(|b| b.as_ref())
            .unwrap_or("<unknown>")
    }

    #[inline]
    pub fn names_slice(&self) -> &[Box<str>] {
        &self.names
    }

    pub fn from_names_vec(names: Vec<Box<str>>) -> Self {
        let cap = names.len().saturating_mul(2).next_power_of_two().max(64);
        let mut out = Self {
            slots: vec![InternSlot::EMPTY; cap],
            names: Vec::new(),
            empty_id: UNSET,
            single_ascii: Box::new([UNSET; 128]),
            active_ascii: Box::new([UNSET; 256]),
        };
        let mask = cap - 1;
        for (i, name) in names.iter().enumerate() {
            let id = CsId(i as u32);
            out.record_fast_caches(name, id);
            let bytes = name.as_bytes();
            let h = hash_bytes_fast(bytes);
            let tl = slot_tag_len(h, bytes.len());
            let mut idx = (h as usize) & mask;
            while out.slots[idx].id != UNSET {
                if out.slots[idx].tag_len == tl && names[out.slots[idx].id as usize].as_bytes() == bytes {
                    break;
                }
                idx = (idx + 1) & mask;
            }
            out.slots[idx] = InternSlot {
                tag_len: tl,
                id: id.0,
            };
        }
        out.names = names;
        out
    }

    /// Like [`SymbolInterner::from_names_vec`] for untrusted input (format files): a name that
    /// occurs twice would give two `CsId`s for one control sequence, so it is rejected.
    pub fn try_from_names_vec(names: Vec<Box<str>>) -> Result<Self, String> {
        if names.len() >= (1usize << 29) {
            return Err("too many control sequence names".into());
        }
        let cap = names.len().saturating_mul(2).next_power_of_two().max(64);
        let mut out = Self {
            slots: vec![InternSlot::EMPTY; cap],
            names: Vec::new(),
            empty_id: UNSET,
            single_ascii: Box::new([UNSET; 128]),
            active_ascii: Box::new([UNSET; 256]),
        };
        let mask = cap - 1;
        for (i, name) in names.iter().enumerate() {
            let id = CsId(i as u32);
            let bytes = name.as_bytes();
            let h = hash_bytes_fast(bytes);
            let tl = slot_tag_len(h, bytes.len());
            let mut idx = (h as usize) & mask;
            while out.slots[idx].id != UNSET {
                if out.slots[idx].tag_len == tl
                    && names[out.slots[idx].id as usize].as_bytes() == bytes
                {
                    return Err(format!("control sequence name {name:?} occurs twice"));
                }
                idx = (idx + 1) & mask;
            }
            out.slots[idx] = InternSlot {
                tag_len: tl,
                id: id.0,
            };
            out.record_fast_caches(name, id);
        }
        out.names = names;
        Ok(out)
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.names.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.names.is_empty()
    }
}
