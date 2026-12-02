use std::collections::HashMap;
use std::hash::BuildHasherDefault;

use crate::hash::DetHasher;

type DetHashMap<K, V> = HashMap<K, V, BuildHasherDefault<DetHasher>>;

/// Interned TeX control sequence identifier (e.g., `\vspace`, `\section`, or active `~`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct CsId(pub u32);

const ACTIVE_PREFIX: &str = "\x01active:";

/// Append-only symbol interner for TeX control sequence names and active characters.
/// Because IDs are assigned monotonically and never invalidated, all `CsId`s
/// remain valid across arbitrary Copy-on-Write checkpoint rollbacks without copying strings.
#[derive(Clone, Debug, Default)]
pub struct SymbolInterner {
    map: DetHashMap<Box<str>, CsId>,
    names: Vec<Box<str>>,
}

impl SymbolInterner {
    pub fn new() -> Self {
        Self::default()
    }

    #[inline]
    pub fn intern(&mut self, name: &str) -> CsId {
        if let Some(&id) = self.map.get(name) {
            return id;
        }
        let id = CsId(self.names.len() as u32);
        let boxed: Box<str> = name.into();
        self.names.push(boxed.clone());
        self.map.insert(boxed, id);
        id
    }

    /// Intern an active character (`CatCode::Active = 13`, such as `~`, `'`, `^^M`)
    /// into a distinct namespace from single-letter control sequences (`\~` vs `~`).
    #[inline]
    pub fn intern_active(&mut self, ch: char) -> CsId {
        let mut key = String::with_capacity(ACTIVE_PREFIX.len() + 4);
        key.push_str(ACTIVE_PREFIX);
        key.push(ch);
        self.intern(&key)
    }

    #[inline]
    pub fn resolve_active_char(&self, id: CsId) -> Option<char> {
        let s = self.resolve(id);
        s.strip_prefix(ACTIVE_PREFIX).and_then(|rest| rest.chars().next())
    }

    #[inline]
    pub fn lookup(&self, name: &str) -> Option<CsId> {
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
        let mut map = DetHashMap::default();
        for (i, name) in names.iter().enumerate() {
            map.insert(name.clone(), CsId(i as u32));
        }
        Self { map, names }
    }

    /// Like [`SymbolInterner::from_names_vec`] for untrusted input (format files): a name that
    /// occurs twice would give two `CsId`s for one control sequence, so it is rejected.
    pub fn try_from_names_vec(names: Vec<Box<str>>) -> Result<Self, String> {
        if names.len() > u32::MAX as usize {
            return Err("too many control sequence names".into());
        }
        let mut map = DetHashMap::default();
        map.reserve(names.len());
        for (i, name) in names.iter().enumerate() {
            if map.insert(name.clone(), CsId(i as u32)).is_some() {
                return Err(format!("control sequence name {name:?} occurs twice"));
            }
        }
        Ok(Self { map, names })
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
