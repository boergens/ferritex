use std::collections::HashMap;
use std::hash::BuildHasherDefault;

use crate::hash::DetHasher;

type DetHashMap<K, V> = HashMap<K, V, BuildHasherDefault<DetHasher>>;

const UNSET: u32 = u32::MAX;

/// Interned TeX control sequence identifier (e.g., `\vspace`, `\section`, or active `~`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct CsId(pub u32);

const ACTIVE_PREFIX: &str = "\x01active:";

/// Append-only symbol interner for TeX control sequence names and active characters.
/// Because IDs are assigned monotonically and never invalidated, all `CsId`s
/// remain valid across arbitrary Copy-on-Write checkpoint rollbacks without copying strings.
#[derive(Clone, Debug)]
pub struct SymbolInterner {
    map: DetHashMap<Box<str>, CsId>,
    names: Vec<Box<str>>,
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
            map: DetHashMap::default(),
            names: Vec::new(),
            single_ascii: Box::new([UNSET; 128]),
            active_ascii: Box::new([UNSET; 256]),
        }
    }

    #[inline]
    fn record_fast_caches(&mut self, name: &str, id: CsId) {
        let bytes = name.as_bytes();
        if bytes.len() == 1 && bytes[0] < 128 {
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

    #[inline]
    pub fn intern(&mut self, name: &str) -> CsId {
        let bytes = name.as_bytes();
        if bytes.len() == 1 && bytes[0] < 128 {
            let cached = self.single_ascii[bytes[0] as usize];
            if cached != UNSET {
                return CsId(cached);
            }
        }
        if let Some(&id) = self.map.get(name) {
            if bytes.len() == 1 && bytes[0] < 128 {
                self.single_ascii[bytes[0] as usize] = id.0;
            }
            return id;
        }
        let id = CsId(self.names.len() as u32);
        let boxed: Box<str> = name.into();
        self.names.push(boxed.clone());
        self.map.insert(boxed, id);
        self.record_fast_caches(name, id);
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
        }
        self.map.get(name).copied()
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
        let mut out = Self {
            map: DetHashMap::default(),
            names: Vec::new(),
            single_ascii: Box::new([UNSET; 128]),
            active_ascii: Box::new([UNSET; 256]),
        };
        out.map.reserve(names.len());
        for (i, name) in names.iter().enumerate() {
            let id = CsId(i as u32);
            out.record_fast_caches(name, id);
            out.map.insert(name.clone(), id);
        }
        out.names = names;
        out
    }

    /// Like [`SymbolInterner::from_names_vec`] for untrusted input (format files): a name that
    /// occurs twice would give two `CsId`s for one control sequence, so it is rejected.
    pub fn try_from_names_vec(names: Vec<Box<str>>) -> Result<Self, String> {
        if names.len() > u32::MAX as usize {
            return Err("too many control sequence names".into());
        }
        let mut out = Self {
            map: DetHashMap::default(),
            names: Vec::new(),
            single_ascii: Box::new([UNSET; 128]),
            active_ascii: Box::new([UNSET; 256]),
        };
        out.map.reserve(names.len());
        for (i, name) in names.iter().enumerate() {
            let id = CsId(i as u32);
            if out.map.insert(name.clone(), id).is_some() {
                return Err(format!("control sequence name {name:?} occurs twice"));
            }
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
