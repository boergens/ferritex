//! TeX Live file index: basename -> path (from the `ls-R` files) and TFM -> Type 1 font
//! (from `pdftex.map`).
//!
//! Parsing those files takes tens of milliseconds on a full TeX Live (166k `ls-R` lines),
//! which dominated the start-up of every `ferritex build`. The index is therefore kept in
//! a compact binary file in the user's cache directory, keyed by the size and modification
//! time of the source files, and searched in place (binary search over sorted records), so
//! a warm start is one file read.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

const MAGIC: &[u8; 8] = b"FTXTIX01";

pub(crate) struct TexmfIndex {
    data: Vec<u8>,
    dirs: Vec<(u32, u32)>,
    /// Offsets of entry records `u16 len, name, u32 dir`, sorted by name.
    entries: Vec<u32>,
    /// Offsets of map records `u16 len, tfm, u16 len, ps name, u16 len, pfb`, sorted by tfm.
    map: Vec<u32>,
}

fn read_u16(d: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(d.get(at..at + 2)?.try_into().ok()?))
}

fn read_u32(d: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(d.get(at..at + 4)?.try_into().ok()?))
}

fn read_str(d: &[u8], at: usize) -> Option<(&str, usize)> {
    let len = read_u16(d, at)? as usize;
    let s = std::str::from_utf8(d.get(at + 2..at + 2 + len)?).ok()?;
    Some((s, at + 2 + len))
}

fn push_str(out: &mut Vec<u8>, s: &str) {
    let len = s.len().min(u16::MAX as usize);
    out.extend_from_slice(&(len as u16).to_le_bytes());
    out.extend_from_slice(&s.as_bytes()[..len]);
}

/// Stamp of the source files; any change in size or mtime rebuilds the index.
fn source_key(trees: &[(&str, &str)], map_path: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut mix = |bytes: &[u8]| {
        for &b in bytes {
            h = (h ^ b as u64).wrapping_mul(0x0100_0000_01b3);
        }
    };
    mix(MAGIC);
    for path in trees.iter().map(|(_, l)| *l).chain(std::iter::once(map_path)) {
        mix(path.as_bytes());
        if let Ok(md) = std::fs::metadata(path) {
            mix(&md.len().to_le_bytes());
            let ns = md
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_nanos());
            mix(&ns.to_le_bytes());
        }
    }
    h
}

fn cache_file() -> Option<PathBuf> {
    let dir = std::env::var_os("FERRITEX_CACHE_DIR")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("XDG_CACHE_HOME").map(|d| PathBuf::from(d).join("ferritex")))
        .or_else(|| std::env::var_os("HOME").map(|d| PathBuf::from(d).join(".cache/ferritex")))?;
    Some(dir.join("texmf-index-v1.bin"))
}

impl TexmfIndex {
    pub(crate) fn load_or_build(trees: &[(&str, &str)], map_path: &str, subtrees: &[&str]) -> Self {
        let key = source_key(trees, map_path);
        let cache = cache_file();
        if let Some(path) = &cache {
            if let Ok(data) = std::fs::read(path) {
                if let Some(idx) = Self::from_bytes(data, key) {
                    return idx;
                }
            }
        }
        let data = Self::build(trees, map_path, subtrees, key);
        if let Some(path) = &cache {
            let _ = write_atomically(path, &data);
        }
        Self::from_bytes(data, key).unwrap_or(Self {
            data: Vec::new(),
            dirs: Vec::new(),
            entries: Vec::new(),
            map: Vec::new(),
        })
    }

    /// Parse the `ls-R` files and `pdftex.map` into the binary format.
    fn build(trees: &[(&str, &str)], map_path: &str, subtrees: &[&str], key: u64) -> Vec<u8> {
        let contents: Vec<(&str, String)> = trees
            .iter()
            .filter_map(|(root, lsr)| std::fs::read_to_string(lsr).ok().map(|c| (*root, c)))
            .collect();
        let mut dirs: Vec<String> = Vec::new();
        let mut by_name: HashMap<&str, u32> = HashMap::with_capacity(160_000);
        for (root, content) in &contents {
            let mut cur: Option<u32> = None;
            let mut cur_is_latex = false;
            for raw in content.lines() {
                let line = raw.trim();
                if line.is_empty() || line.starts_with('%') {
                    continue;
                }
                if let Some(rel) = line.strip_suffix(':') {
                    let rel = rel.trim_start_matches("./");
                    cur = if subtrees.iter().any(|s| rel.starts_with(&format!("{s}/"))) {
                        dirs.push(format!("{root}/{rel}"));
                        cur_is_latex = rel.starts_with("tex/latex/");
                        Some((dirs.len() - 1) as u32)
                    } else {
                        None
                    };
                    continue;
                }
                if let Some(d) = cur {
                    // Keep the first match, except that tex/latex/ wins over other trees.
                    if cur_is_latex || !by_name.contains_key(line) {
                        by_name.insert(line, d);
                    }
                }
            }
        }
        let mut names: Vec<(&str, u32)> = by_name.into_iter().collect();
        names.sort_unstable_by(|a, b| a.0.cmp(b.0));

        let mut map: HashMap<String, (String, String)> = HashMap::with_capacity(8192);
        if let Ok(txt) = std::fs::read_to_string(map_path) {
            for line in txt.lines() {
                let l = line.trim();
                if l.is_empty() || l.starts_with('%') || l.starts_with('#') {
                    continue;
                }
                let mut parts = l.split_whitespace();
                let (Some(tfm), Some(ps)) = (parts.next(), parts.next()) else {
                    continue;
                };
                let pfb = parts
                    .filter_map(|t| t.strip_prefix('<'))
                    .map(|t| t.trim_start_matches('<'))
                    .find(|t| t.ends_with(".pfb"));
                if let Some(pfb) = pfb {
                    map.insert(tfm.to_string(), (ps.to_string(), pfb.to_string()));
                }
            }
        }
        let mut map: Vec<(String, (String, String))> = map.into_iter().collect();
        map.sort_unstable_by(|a, b| a.0.cmp(&b.0));

        let mut out = Vec::with_capacity(4 << 20);
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&key.to_le_bytes());
        out.extend_from_slice(&(dirs.len() as u32).to_le_bytes());
        out.extend_from_slice(&(names.len() as u32).to_le_bytes());
        out.extend_from_slice(&(map.len() as u32).to_le_bytes());
        for d in &dirs {
            push_str(&mut out, d);
        }
        for (name, dir) in &names {
            push_str(&mut out, name);
            out.extend_from_slice(&dir.to_le_bytes());
        }
        for (tfm, (ps, pfb)) in &map {
            push_str(&mut out, tfm);
            push_str(&mut out, ps);
            push_str(&mut out, pfb);
        }
        out
    }

    /// Validate and index a binary index (every offset checked; `None` means rebuild).
    fn from_bytes(data: Vec<u8>, key: u64) -> Option<Self> {
        if data.get(..8)? != MAGIC || read_u32(&data, 8)? as u64 | ((read_u32(&data, 12)? as u64) << 32) != key {
            return None;
        }
        let n_dirs = read_u32(&data, 16)? as usize;
        let n_entries = read_u32(&data, 20)? as usize;
        let n_map = read_u32(&data, 24)? as usize;
        if n_dirs.max(n_entries).max(n_map) > data.len() {
            return None;
        }
        let mut at = 28usize;
        let mut dirs = Vec::with_capacity(n_dirs);
        for _ in 0..n_dirs {
            let (s, next) = read_str(&data, at)?;
            dirs.push(((at + 2) as u32, s.len() as u32));
            at = next;
        }
        let mut entries = Vec::with_capacity(n_entries);
        for _ in 0..n_entries {
            let (_, next) = read_str(&data, at)?;
            let dir = read_u32(&data, next)? as usize;
            if dir >= n_dirs {
                return None;
            }
            entries.push(at as u32);
            at = next + 4;
        }
        let mut map = Vec::with_capacity(n_map);
        for _ in 0..n_map {
            map.push(at as u32);
            let (_, a) = read_str(&data, at)?;
            let (_, b) = read_str(&data, a)?;
            let (_, c) = read_str(&data, b)?;
            at = c;
        }
        if at != data.len() {
            return None;
        }
        Some(Self { data, dirs, entries, map })
    }

    fn entry_name(&self, off: u32) -> &str {
        read_str(&self.data, off as usize).map_or("", |(s, _)| s)
    }

    /// Full path of a file in the indexed trees.
    pub(crate) fn lookup(&self, basename: &str) -> Option<Box<str>> {
        let i = self
            .entries
            .binary_search_by(|&off| self.entry_name(off).cmp(basename))
            .ok()?;
        let off = self.entries[i] as usize;
        let (name, next) = read_str(&self.data, off)?;
        let dir = read_u32(&self.data, next)? as usize;
        let (d_off, d_len) = *self.dirs.get(dir)?;
        let dir_path = std::str::from_utf8(&self.data[d_off as usize..(d_off + d_len) as usize]).ok()?;
        Some(format!("{dir_path}/{name}").into_boxed_str())
    }

    /// `(PostScript name, .pfb file)` for a TFM listed in `pdftex.map`.
    pub(crate) fn map_entry(&self, tfm: &str) -> Option<(&str, &str)> {
        let i = self
            .map
            .binary_search_by(|&off| self.entry_name(off).cmp(tfm))
            .ok()?;
        let at = self.map[i] as usize;
        let (_, a) = read_str(&self.data, at)?;
        let (ps, b) = read_str(&self.data, a)?;
        let (pfb, _) = read_str(&self.data, b)?;
        Some((ps, pfb))
    }
}

fn write_atomically(path: &Path, data: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    std::fs::write(&tmp, data)?;
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_caches_and_looks_up() {
        let dir = std::env::temp_dir().join(format!("ferritex-tix-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let lsr = dir.join("ls-R");
        std::fs::write(
            &lsr,
            "% ls-R\n./tex/plain/base:\nplain.tex\n\n./tex/latex/base:\nplain.tex\narticle.cls\n\n./doc/x:\nreadme.txt\n\n./fonts/tfm/cm:\ncmr10.tfm\n",
        )
        .unwrap();
        let map = dir.join("pdftex.map");
        std::fs::write(&map, "cmr10 CMR10 <cmr10.pfb\n% comment\nptmr8r NimbusRomNo9L-Regu \"TeXBase1Encoding ReEncodeFont\" <8r.enc <utmr8a.pfb\n").unwrap();
        let root = dir.to_string_lossy().to_string();
        let lsr_s = lsr.to_string_lossy().to_string();
        let map_s = map.to_string_lossy().to_string();
        let trees = [(root.as_str(), lsr_s.as_str())];
        let key = source_key(&trees, &map_s);
        let bytes = TexmfIndex::build(&trees, &map_s, &["tex", "fonts"], key);
        let idx = TexmfIndex::from_bytes(bytes.clone(), key).expect("valid index");
        assert_eq!(idx.lookup("article.cls").as_deref(), Some(format!("{root}/tex/latex/base/article.cls").as_str()));
        // tex/latex/ wins over the first match
        assert_eq!(idx.lookup("plain.tex").as_deref(), Some(format!("{root}/tex/latex/base/plain.tex").as_str()));
        assert_eq!(idx.lookup("cmr10.tfm").as_deref(), Some(format!("{root}/fonts/tfm/cm/cmr10.tfm").as_str()));
        assert_eq!(idx.lookup("readme.txt"), None, "doc/ is not indexed");
        assert_eq!(idx.map_entry("ptmr8r"), Some(("NimbusRomNo9L-Regu", "utmr8a.pfb")));
        assert_eq!(idx.map_entry("cmr10"), Some(("CMR10", "cmr10.pfb")));
        assert_eq!(idx.map_entry("nosuch"), None);
        // A stale key or a corrupt file is rejected (and would be rebuilt).
        assert!(TexmfIndex::from_bytes(bytes.clone(), key ^ 1).is_none());
        for cut in [9, 30, bytes.len() - 1] {
            assert!(TexmfIndex::from_bytes(bytes[..cut].to_vec(), key).is_none());
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
