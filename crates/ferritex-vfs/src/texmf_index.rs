//! TeX Live file index: basename -> path (from the `ls-R` files) and TFM -> Type 1 font
//! (from `pdftex.map`).
//!
//! Parsing those files takes tens of milliseconds on a full TeX Live (166k `ls-R` lines),
//! which dominated the start-up of every `ferritex build`. Even reading a monolithic 8 MB
//! flat cache file into heap memory cost ~3.5 ms in page faults per CLI invocation.
//!
//! `FTXTIX03` splits the cache file into:
//! 1. A small resident header (~380 KB) containing the directory table, `pdftex.map` table,
//!    and a sparse fence-pointer index (the first filename of every 128-entry block).
//! 2. Self-contained 128-entry leaf blocks (~3 KB each) read on demand via `pread`
//!    (`FileExt::read_exact_at`) and memoized per block, so a warm CLI start reads <400 KB
//!    total in ~0.3 ms.

use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::RwLock;
use std::time::UNIX_EPOCH;

const MAGIC: &[u8; 8] = b"FTXTIX03";
const HEADER_LEN: usize = 40;
const BLOCK_ENTRIES: usize = 128;

enum BlockStore {
    #[cfg(unix)]
    Paged {
        file: File,
        cache: RwLock<HashMap<u32, Box<[u8]>>>,
    },
    Memory(Vec<u8>),
}

pub(crate) struct TexmfIndex {
    /// Resident prefix `[0..resident_len]` (header + tables + resident string pool).
    resident: Vec<u8>,
    n_dirs: usize,
    n_blocks: usize,
    n_map: usize,
    blocks_off: usize,
    map_off: usize,
    pool_off: usize,
    total_len: u64,
    store: BlockStore,
}

#[inline]
fn read_u16(d: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(d.get(at..at + 2)?.try_into().ok()?))
}

#[inline]
fn read_u32(d: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(d.get(at..at + 4)?.try_into().ok()?))
}

#[inline]
fn read_u64(d: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(d.get(at..at + 8)?.try_into().ok()?))
}

#[inline]
fn read_pool_bytes(pool: &[u8], off: u32) -> Option<&[u8]> {
    let at = off as usize;
    let len = read_u16(pool, at)? as usize;
    pool.get(at + 2..at + 2 + len)
}

#[inline]
fn read_pool_str(pool: &[u8], off: u32) -> Option<&str> {
    std::str::from_utf8(read_pool_bytes(pool, off)?).ok()
}

#[inline]
fn push_pool_str(pool: &mut Vec<u8>, s: &str) -> u32 {
    let off = pool.len() as u32;
    let len = s.len().min(u16::MAX as usize);
    pool.extend_from_slice(&(len as u16).to_le_bytes());
    pool.extend_from_slice(&s.as_bytes()[..len]);
    off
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
        .or_else(|| std::env::var_os("HOME").map(|d| PathBuf::from(d).join(".cache/ferritex")))
        .or_else(|| {
            std::env::var_os("USER")
                .map(|u| std::env::temp_dir().join(format!("ferritex-cache-{}", u.to_string_lossy())))
        })?;
    Some(dir.join("texmf-index-v3.bin"))
}

impl TexmfIndex {
    pub(crate) fn load_or_build(trees: &[(&str, &str)], map_path: &str, subtrees: &[&str]) -> Self {
        let key = source_key(trees, map_path);
        let cache = cache_file();
        if let Some(path) = &cache {
            if let Some(idx) = Self::open_cached(path, key) {
                return idx;
            }
        }
        let data = Self::build(trees, map_path, subtrees, key);
        if let Some(path) = &cache {
            if write_atomically(path, &data).is_ok() {
                if let Some(idx) = Self::open_cached(path, key) {
                    return idx;
                }
            }
        }
        Self::from_bytes(data, key).unwrap_or(Self {
            resident: Vec::new(),
            n_dirs: 0,
            n_blocks: 0,
            n_map: 0,
            blocks_off: 0,
            map_off: 0,
            pool_off: 0,
            total_len: 0,
            store: BlockStore::Memory(Vec::new()),
        })
    }

    fn open_cached(path: &Path, key: u64) -> Option<Self> {
        #[cfg(unix)]
        {
            let mut file = File::open(path).ok()?;
            let file_len = file.metadata().ok()?.len();
            if file_len < HEADER_LEN as u64 {
                return None;
            }
            let mut hdr = [0u8; HEADER_LEN];
            file.read_exact(&mut hdr).ok()?;
            if &hdr[..8] != MAGIC || read_u64(&hdr, 8)? != key {
                return None;
            }
            let total_len = read_u64(&hdr, 32)?;
            if total_len != file_len {
                return None;
            }
            let resident_len = read_u32(&hdr, 28)? as usize;
            if resident_len < HEADER_LEN || (resident_len as u64) > file_len {
                return None;
            }
            let mut resident = vec![0u8; resident_len];
            resident[..HEADER_LEN].copy_from_slice(&hdr);
            file.read_exact(&mut resident[HEADER_LEN..]).ok()?;
            Self::from_resident(
                resident,
                key,
                file_len,
                BlockStore::Paged {
                    file,
                    cache: RwLock::new(HashMap::new()),
                },
            )
        }
        #[cfg(not(unix))]
        {
            let data = std::fs::read(path).ok()?;
            Self::from_bytes(data, key)
        }
    }

    /// Parse the `ls-R` files and `pdftex.map` into the `FTXTIX03` paged binary format.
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
                    let in_subtree = subtrees.iter().any(|s| {
                        rel.strip_prefix(s)
                            .is_some_and(|rest| rest.starts_with('/'))
                    });
                    cur = if in_subtree {
                        let mut full = String::with_capacity(root.len() + 1 + rel.len());
                        full.push_str(root);
                        full.push('/');
                        full.push_str(rel);
                        dirs.push(full);
                        cur_is_latex = rel.starts_with("tex/latex/");
                        Some((dirs.len() - 1) as u32)
                    } else {
                        None
                    };
                    continue;
                }
                if let Some(d) = cur {
                    if cur_is_latex || !by_name.contains_key(line) {
                        by_name.insert(line, d);
                    }
                }
            }
        }
        let mut names: Vec<(&str, u32)> = by_name.into_iter().collect();
        names.sort_unstable_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));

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
        map.sort_unstable_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));

        let mut pool: Vec<u8> = Vec::with_capacity(512 << 10);
        let mut dir_recs: Vec<(u32, u32)> = Vec::with_capacity(dirs.len());
        for d in &dirs {
            let off = pool.len() as u32;
            pool.extend_from_slice(d.as_bytes());
            dir_recs.push((off, d.len() as u32));
        }

        let mut map_recs: Vec<(u32, u32, u32)> = Vec::with_capacity(map.len());
        for (tfm, (ps, pfb)) in &map {
            let tfm_off = push_pool_str(&mut pool, tfm);
            let ps_off = push_pool_str(&mut pool, ps);
            let pfb_off = push_pool_str(&mut pool, pfb);
            map_recs.push((tfm_off, ps_off, pfb_off));
        }

        let mut block_payloads: Vec<u8> = Vec::with_capacity(names.len() * 22);
        // Each block fence record: `(first_key_pool_off: u32, payload_rel_off: u32, payload_len: u32)`
        let mut block_recs: Vec<(u32, u32, u32)> =
            Vec::with_capacity(names.len().div_ceil(BLOCK_ENTRIES));
        for chunk in names.chunks(BLOCK_ENTRIES) {
            let first_off = push_pool_str(&mut pool, chunk[0].0);
            let rel_off = block_payloads.len() as u32;
            block_payloads.extend_from_slice(&(chunk.len() as u16).to_le_bytes());
            for &(name, dir) in chunk {
                let nlen = name.len().min(u16::MAX as usize);
                block_payloads.extend_from_slice(&(nlen as u16).to_le_bytes());
                block_payloads.extend_from_slice(&name.as_bytes()[..nlen]);
                block_payloads.extend_from_slice(&dir.to_le_bytes());
            }
            let blen = (block_payloads.len() as u32) - rel_off;
            block_recs.push((first_off, rel_off, blen));
        }

        let resident_len = HEADER_LEN
            + dir_recs.len() * 8
            + block_recs.len() * 12
            + map_recs.len() * 12
            + pool.len();
        let total_len = (resident_len + block_payloads.len()) as u64;

        let mut out = Vec::with_capacity(total_len as usize);
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&key.to_le_bytes());
        out.extend_from_slice(&(dir_recs.len() as u32).to_le_bytes());
        out.extend_from_slice(&(block_recs.len() as u32).to_le_bytes());
        out.extend_from_slice(&(map_recs.len() as u32).to_le_bytes());
        out.extend_from_slice(&(resident_len as u32).to_le_bytes());
        out.extend_from_slice(&total_len.to_le_bytes());

        for &(off, len) in &dir_recs {
            out.extend_from_slice(&off.to_le_bytes());
            out.extend_from_slice(&len.to_le_bytes());
        }
        for &(first_off, rel_off, blen) in &block_recs {
            out.extend_from_slice(&first_off.to_le_bytes());
            out.extend_from_slice(&rel_off.to_le_bytes());
            out.extend_from_slice(&blen.to_le_bytes());
        }
        for &(tfm_off, ps_off, pfb_off) in &map_recs {
            out.extend_from_slice(&tfm_off.to_le_bytes());
            out.extend_from_slice(&ps_off.to_le_bytes());
            out.extend_from_slice(&pfb_off.to_le_bytes());
        }
        out.extend_from_slice(&pool);
        out.extend_from_slice(&block_payloads);
        out
    }

    fn from_resident(
        resident: Vec<u8>,
        key: u64,
        file_len: u64,
        store: BlockStore,
    ) -> Option<Self> {
        if resident.get(..8)? != MAGIC || read_u64(&resident, 8)? != key {
            return None;
        }
        let n_dirs = read_u32(&resident, 16)? as u64;
        let n_blocks = read_u32(&resident, 20)? as u64;
        let n_map = read_u32(&resident, 24)? as u64;
        let resident_len = read_u32(&resident, 28)? as u64;
        let total_len = read_u64(&resident, 32)?;
        if resident_len != resident.len() as u64 || total_len != file_len || resident_len > total_len {
            return None;
        }
        let dirs_bytes = n_dirs.checked_mul(8)?;
        let blocks_bytes = n_blocks.checked_mul(12)?;
        let map_bytes = n_map.checked_mul(12)?;
        let blocks_off = (HEADER_LEN as u64).checked_add(dirs_bytes)?;
        let map_off = blocks_off.checked_add(blocks_bytes)?;
        let pool_off = map_off.checked_add(map_bytes)?;
        if pool_off > resident_len {
            return None;
        }
        Some(Self {
            resident,
            n_dirs: n_dirs as usize,
            n_blocks: n_blocks as usize,
            n_map: n_map as usize,
            blocks_off: blocks_off as usize,
            map_off: map_off as usize,
            pool_off: pool_off as usize,
            total_len,
            store,
        })
    }

    /// Validate an in-memory binary index (`None` triggers a rebuild).
    fn from_bytes(mut data: Vec<u8>, key: u64) -> Option<Self> {
        let file_len = data.len() as u64;
        if data.get(..8)? != MAGIC {
            return None;
        }
        let resident_len = read_u32(&data, 28)? as usize;
        if resident_len < HEADER_LEN || resident_len > data.len() {
            return None;
        }
        let tail = data.split_off(resident_len);
        Self::from_resident(data, key, file_len, BlockStore::Memory(tail))
    }

    #[inline]
    fn pool(&self) -> &[u8] {
        &self.resident[self.pool_off..]
    }

    fn read_block(&self, block_idx: usize, rel_off: u32, blen: u32) -> Option<Box<[u8]>> {
        let resident_len = self.resident.len() as u64;
        let abs_end = resident_len
            .checked_add(rel_off as u64)?
            .checked_add(blen as u64)?;
        if abs_end > self.total_len {
            return None;
        }
        match &self.store {
            #[cfg(unix)]
            BlockStore::Paged { file, cache } => {
                let key = block_idx as u32;
                if let Some(hit) = cache.read().unwrap().get(&key) {
                    return Some(hit.clone());
                }
                use std::os::unix::fs::FileExt;
                let mut buf = vec![0u8; blen as usize];
                file.read_exact_at(&mut buf, resident_len + rel_off as u64).ok()?;
                let boxed = buf.into_boxed_slice();
                let mut w = cache.write().unwrap();
                if w.len() >= 256 {
                    w.clear();
                }
                w.insert(key, boxed.clone());
                Some(boxed)
            }
            BlockStore::Memory(tail) => {
                let s = rel_off as usize;
                let e = s.checked_add(blen as usize)?;
                Some(tail.get(s..e)?.to_vec().into_boxed_slice())
            }
        }
    }

    /// Full path of a file in the indexed trees.
    pub(crate) fn lookup(&self, basename: &str) -> Option<Box<str>> {
        if self.n_blocks == 0 {
            return None;
        }
        let target = basename.as_bytes();
        let pool = self.pool();

        // Binary search fence pointers for the last block whose `first_key <= target`.
        let (mut lo, mut hi) = (0usize, self.n_blocks);
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            let rec_at = self.blocks_off + mid * 12;
            let first_off = read_u32(&self.resident, rec_at)?;
            let first_key = read_pool_bytes(pool, first_off)?;
            if first_key <= target {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        if lo == 0 {
            return None;
        }
        let block_idx = lo - 1;
        let rec_at = self.blocks_off + block_idx * 12;
        let rel_off = read_u32(&self.resident, rec_at + 4)?;
        let blen = read_u32(&self.resident, rec_at + 8)?;
        let block = self.read_block(block_idx, rel_off, blen)?;

        let count = read_u16(&block, 0)? as usize;
        let mut at = 2usize;
        for _ in 0..count {
            let nlen = read_u16(&block, at)? as usize;
            let cand = block.get(at + 2..at + 2 + nlen)?;
            let dir = read_u32(&block, at + 2 + nlen)? as usize;
            at += 6 + nlen;
            match cand.cmp(target) {
                std::cmp::Ordering::Less => continue,
                std::cmp::Ordering::Greater => return None,
                std::cmp::Ordering::Equal => {
                    if dir >= self.n_dirs {
                        return None;
                    }
                    let dir_rec = HEADER_LEN + dir * 8;
                    let d_off = read_u32(&self.resident, dir_rec)? as usize;
                    let d_len = read_u32(&self.resident, dir_rec + 4)? as usize;
                    let dir_path =
                        std::str::from_utf8(pool.get(d_off..d_off.checked_add(d_len)?)?).ok()?;
                    let mut full = String::with_capacity(dir_path.len() + 1 + basename.len());
                    full.push_str(dir_path);
                    full.push('/');
                    full.push_str(basename);
                    return Some(full.into_boxed_str());
                }
            }
        }
        None
    }

    /// `(PostScript name, .pfb file)` for a TFM listed in `pdftex.map`.
    pub(crate) fn map_entry(&self, tfm: &str) -> Option<(&str, &str)> {
        let target = tfm.as_bytes();
        let pool = self.pool();
        let (mut lo, mut hi) = (0usize, self.n_map);
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            let rec_at = self.map_off + mid * 12;
            let tfm_off = read_u32(&self.resident, rec_at)?;
            let cand = read_pool_bytes(pool, tfm_off)?;
            match cand.cmp(target) {
                std::cmp::Ordering::Less => lo = mid + 1,
                std::cmp::Ordering::Greater => hi = mid,
                std::cmp::Ordering::Equal => {
                    let ps_off = read_u32(&self.resident, rec_at + 4)?;
                    let pfb_off = read_u32(&self.resident, rec_at + 8)?;
                    let ps = read_pool_str(pool, ps_off)?;
                    let pfb = read_pool_str(pool, pfb_off)?;
                    return Some((ps, pfb));
                }
            }
        }
        None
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
        // Also test paged FileExt::read_exact_at path on disk.
        let bin_path = dir.join("test-v3.bin");
        std::fs::write(&bin_path, &bytes).unwrap();
        let paged = TexmfIndex::open_cached(&bin_path, key).expect("open paged index");
        assert_eq!(paged.lookup("article.cls").as_deref(), Some(format!("{root}/tex/latex/base/article.cls").as_str()));
        assert_eq!(paged.lookup("cmr10.tfm").as_deref(), Some(format!("{root}/fonts/tfm/cm/cmr10.tfm").as_str()));
        assert_eq!(paged.lookup("readme.txt"), None);
        // A stale key or a corrupt file is rejected (and would be rebuilt).
        assert!(TexmfIndex::from_bytes(bytes.clone(), key ^ 1).is_none());
        for cut in [9, 30, bytes.len() - 1] {
            assert!(TexmfIndex::from_bytes(bytes[..cut].to_vec(), key).is_none());
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
