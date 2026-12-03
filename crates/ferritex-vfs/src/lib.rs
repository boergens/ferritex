pub mod bundle;
#[cfg(not(target_arch = "wasm32"))]
mod texmf_index;

use std::collections::HashMap;
use std::sync::{Arc, RwLock};

pub use bundle::{AssetBundle, BundleEntry, BUNDLE_MAGIC};

/// Host-agnostic Virtual File System trait so `ferritex` core crates compile
/// cleanly to both Native (`x86_64`/`aarch64`) and Browser (`wasm32-unknown-unknown`).
pub trait VirtualFileSystem: Send + Sync {
    /// Read a `.tex` / `.ltx` / `.sty` / `.cls` / `.def` / `.fd` / `.bbl` file by name.
    fn read_file(&self, path: &str) -> Option<Arc<[u8]>>;

    /// Check if a source/aux file exists without necessarily loading it.
    fn file_exists(&self, path: &str) -> bool {
        self.read_file(path).is_some()
    }

    /// Read a paper/workspace-local file (e.g. a bundled `.sty` or `.cls`),
    /// NEVER resolving against system TeX Live (`texmf`) trees.
    fn read_local_file(&self, _path: &str) -> Option<Arc<[u8]>> {
        None
    }

    /// Read a binary TeX Font Metric (`.tfm`) file by font basename (e.g. `"cmr10"`).
    fn read_tfm(&self, font_name: &str) -> Option<Arc<[u8]>>;

    /// Read a binary Knuth Virtual Font (`.vf`) file if one exists (e.g. `"ptmr7t"`).
    fn read_vf(&self, _font_name: &str) -> Option<Arc<[u8]>> {
        None
    }

    /// Read a binary Adobe Type1 (`.pfb`) outline font for a given TFM name (via `pdftex.map` or direct match).
    fn read_pfb_for_tfm(&self, _tfm_name: &str) -> Option<(String, Arc<[u8]>)> {
        None
    }
}

/// Pure in-memory VFS usable in both `wasm32-unknown-unknown` and unit tests,
/// with Tectonic-style `AssetBundle` hydration and on-demand missing-asset tracking
/// for lazy HTTP / OPFS fetching in Browser WebWorkers.
#[derive(Default)]
pub struct MemoryVfs {
    files: RwLock<HashMap<String, Arc<[u8]>>>,
    tfms: RwLock<HashMap<String, Arc<[u8]>>>,
    vfs_map: RwLock<HashMap<String, Arc<[u8]>>>,
    pfbs: RwLock<HashMap<String, (String, Arc<[u8]>)>>,
    missing_assets: RwLock<Vec<String>>,
}

impl MemoryVfs {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert_file(&self, path: impl Into<String>, data: impl Into<Vec<u8>>) {
        let arc: Arc<[u8]> = Arc::from(data.into().into_boxed_slice());
        self.insert_file_arc(path, arc);
    }

    pub fn insert_file_arc(&self, path: impl Into<String>, arc: Arc<[u8]>) {
        let raw = path.into();
        let clean = raw.trim().trim_start_matches("./").to_string();
        self.files.write().unwrap().insert(clean.clone(), arc);
        self.remove_missing(&clean);
    }

    pub fn insert_tfm(&self, font_name: impl Into<String>, data: impl Into<Vec<u8>>) {
        let arc: Arc<[u8]> = Arc::from(data.into().into_boxed_slice());
        self.insert_tfm_arc(font_name, arc);
    }

    pub fn insert_tfm_arc(&self, font_name: impl Into<String>, arc: Arc<[u8]>) {
        let key = font_name
            .into()
            .trim()
            .trim_end_matches(".tfm")
            .to_string();
        let tfm_asset = format!("{key}.tfm");
        self.tfms.write().unwrap().insert(key, arc);
        self.remove_missing(&tfm_asset);
    }

    pub fn insert_vf(&self, font_name: impl Into<String>, data: impl Into<Vec<u8>>) {
        let arc: Arc<[u8]> = Arc::from(data.into().into_boxed_slice());
        self.insert_vf_arc(font_name, arc);
    }

    pub fn insert_vf_arc(&self, font_name: impl Into<String>, arc: Arc<[u8]>) {
        let key = font_name
            .into()
            .trim()
            .trim_end_matches(".vf")
            .to_string();
        let vf_asset = format!("{key}.vf");
        self.vfs_map.write().unwrap().insert(key, arc);
        self.remove_missing(&vf_asset);
    }

    pub fn insert_pfb(
        &self,
        tfm_name: impl Into<String>,
        ps_name: impl Into<String>,
        data: impl Into<Vec<u8>>,
    ) {
        let arc: Arc<[u8]> = Arc::from(data.into().into_boxed_slice());
        self.insert_pfb_arc(tfm_name, ps_name, arc);
    }

    pub fn insert_pfb_arc(
        &self,
        tfm_name: impl Into<String>,
        ps_name: impl Into<String>,
        arc: Arc<[u8]>,
    ) {
        let key = tfm_name
            .into()
            .trim()
            .trim_end_matches(".tfm")
            .to_string();
        let pfb_asset = format!("{key}.pfb");
        self.pfbs
            .write()
            .unwrap()
            .insert(key, (ps_name.into(), arc));
        self.remove_missing(&pfb_asset);
    }

    /// Hydrate all entries from an `AssetBundle` (`FTXBND01`) in memory.
    pub fn load_bundle(&self, bundle: &AssetBundle) -> usize {
        for entry in bundle.entries() {
            match entry {
                BundleEntry::File { path, data } => {
                    self.insert_file_arc(path.clone(), Arc::clone(data));
                }
                BundleEntry::Tfm { font_name, data } => {
                    self.insert_tfm_arc(font_name.clone(), Arc::clone(data));
                }
                BundleEntry::Vf { font_name, data } => {
                    self.insert_vf_arc(font_name.clone(), Arc::clone(data));
                }
                BundleEntry::Pfb {
                    tfm_name,
                    ps_name,
                    data,
                } => {
                    self.insert_pfb_arc(tfm_name.clone(), ps_name.clone(), Arc::clone(data));
                }
            }
        }
        bundle.len()
    }

    /// Parse and hydrate a binary `FTXBND01` bundle directly from raw bytes.
    pub fn load_bundle_bytes(&self, bytes: &[u8]) -> Result<usize, String> {
        let bundle = AssetBundle::from_bytes(bytes)?;
        Ok(self.load_bundle(&bundle))
    }

    /// Drain and return all deduplicated missing asset paths recorded since the last call.
    pub fn take_missing_assets(&self) -> Vec<String> {
        let mut guard = self.missing_assets.write().unwrap();
        std::mem::take(&mut *guard)
    }

    /// Inspect recorded missing asset paths without draining.
    pub fn peek_missing_assets(&self) -> Vec<String> {
        self.missing_assets.read().unwrap().clone()
    }

    pub fn clear_missing_assets(&self) {
        self.missing_assets.write().unwrap().clear();
    }

    fn record_missing(&self, asset: &str) {
        let clean = asset.trim().trim_start_matches("./");
        if clean.is_empty() {
            return;
        }
        let mut guard = self.missing_assets.write().unwrap();
        if !guard.iter().any(|existing| existing == clean) {
            guard.push(clean.to_string());
        }
    }

    fn remove_missing(&self, asset: &str) {
        let clean = asset.trim().trim_start_matches("./");
        let mut guard = self.missing_assets.write().unwrap();
        guard.retain(|existing| existing != clean);
    }
}

impl VirtualFileSystem for MemoryVfs {
    fn read_file(&self, path: &str) -> Option<Arc<[u8]>> {
        let clean = path.trim().trim_start_matches("./");
        let found = {
            let guard = self.files.read().unwrap();
            guard.get(clean).cloned().or_else(|| {
                guard.get(path.trim()).cloned().or_else(|| {
                    if !clean.contains('.') {
                        guard.get(&format!("{clean}.tex")).cloned()
                    } else {
                        None
                    }
                })
            })
        };
        if found.is_none() {
            if !clean.contains('.') && !clean.is_empty() {
                self.record_missing(&format!("{clean}.tex"));
            } else {
                self.record_missing(clean);
            }
        }
        found
    }

    fn read_local_file(&self, path: &str) -> Option<Arc<[u8]>> {
        let clean = path.trim().trim_start_matches("./");
        if clean.is_empty() || clean.starts_with('/') {
            return None;
        }
        let guard = self.files.read().unwrap();
        guard
            .get(clean)
            .cloned()
            .or_else(|| guard.get(path.trim()).cloned())
    }

    fn read_tfm(&self, font_name: &str) -> Option<Arc<[u8]>> {
        let key = font_name.trim().trim_end_matches(".tfm");
        let found = self.tfms.read().unwrap().get(key).cloned();
        if found.is_none() && !key.is_empty() {
            self.record_missing(&format!("{key}.tfm"));
        }
        found
    }

    fn read_vf(&self, font_name: &str) -> Option<Arc<[u8]>> {
        let key = font_name.trim().trim_end_matches(".vf");
        self.vfs_map.read().unwrap().get(key).cloned()
    }

    fn read_pfb_for_tfm(&self, tfm_name: &str) -> Option<(String, Arc<[u8]>)> {
        let key = tfm_name.trim().trim_end_matches(".tfm");
        self.pfbs.read().unwrap().get(key).cloned()
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub mod native {
    use super::*;
    use crate::texmf_index::TexmfIndex;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::OnceLock;
    use std::time::SystemTime;

    /// TeX Live trees whose `ls-R` index is loaded: `(tree root, ls-R file)`.
    const TEXMF_TREES: [(&str, &str); 2] = [
        (
            "/usr/share/texlive/texmf-dist",
            "/var/lib/texmf/ls-R-TEXLIVEDIST",
        ),
        ("/usr/share/texmf", "/var/lib/texmf/ls-R-TEXMFMAIN"),
    ];

    /// The subtrees of each TeX Live tree that are indexed, and that a confined
    /// [`NativeVfs`] may read by path.
    const TEXMF_SUBTREES: [&str; 2] = ["tex", "fonts"];

    /// Bound on the entries of each lookup cache; a full cache is simply cleared.
    const MAX_CACHE_ENTRIES: usize = 4096;

    const PDFTEX_MAP: &str = "/var/lib/texmf/fonts/map/pdftex/updmap/pdftex.map";

    static GLOBAL_INDEX: OnceLock<TexmfIndex> = OnceLock::new();

    /// The TeX Live file index, loaded from the user's cache when the `ls-R` files and
    /// `pdftex.map` have not changed (see `texmf_index.rs`).
    fn global_texmf_index() -> &'static TexmfIndex {
        GLOBAL_INDEX
            .get_or_init(|| TexmfIndex::load_or_build(&TEXMF_TREES, PDFTEX_MAP, &TEXMF_SUBTREES))
    }

    /// Identity of a file's current contents: size, modification time and (on Unix)
    /// inode. Saving by renaming a new file into place changes the inode even when
    /// size and mtime happen to match.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    struct FileStamp {
        len: u64,
        modified: Option<SystemTime>,
        inode: u64,
    }

    impl FileStamp {
        /// Stamp of the regular file at `path` (following symlinks), if there is one.
        fn of(path: &Path) -> Option<Self> {
            let meta = std::fs::metadata(path).ok()?;
            if !meta.is_file() {
                return None;
            }
            #[cfg(unix)]
            let inode = std::os::unix::fs::MetadataExt::ino(&meta);
            #[cfg(not(unix))]
            let inode = 0;
            Some(Self {
                len: meta.len(),
                modified: meta.modified().ok(),
                inode,
            })
        }
    }

    /// Where a cached lookup was satisfied from.
    #[derive(Clone, Debug, PartialEq, Eq)]
    enum Source {
        /// A file outside the TeX Live index (normally in the document directory). Its
        /// stamp is checked before every reuse, so edits are seen immediately.
        Local { path: PathBuf, stamp: FileStamp },
        /// A file from the TeX Live index. Its contents are treated as immutable; only
        /// the name is re-resolved once per generation, in case a local file now
        /// shadows it.
        Texmf(Box<str>),
    }

    impl Source {
        fn read(&self) -> Option<Arc<[u8]>> {
            let path = match self {
                Source::Local { path, .. } => path.as_path(),
                Source::Texmf(full) => Path::new(full.as_ref()),
            };
            let bytes = std::fs::read(path).ok()?;
            Some(Arc::from(bytes.into_boxed_slice()))
        }

        /// Whether cached contents from this source may be reused as they are.
        fn unchanged(&self) -> bool {
            match self {
                Source::Local { path, stamp } => FileStamp::of(path) == Some(*stamp),
                Source::Texmf(_) => true,
            }
        }
    }

    enum CacheEntry<T> {
        Hit {
            value: T,
            source: Source,
            generation: u64,
        },
        /// A failed lookup, trusted only within the generation that recorded it.
        Miss { generation: u64 },
    }

    type LookupCache<T> = RwLock<HashMap<String, CacheEntry<T>>>;

    /// Lexically normalizes the percent-decoded path of a `/vfs/<path>` request.
    ///
    /// The result is always relative to the VFS root: empty segments (leading or
    /// repeated slashes) and `.` are dropped, and `..` removes the previous segment.
    /// Returns `None` for a path that would climb above the root, contains a
    /// backslash or NUL, or is empty.
    pub fn normalize_http_asset_path(raw: &str) -> Option<String> {
        let raw = raw.trim();
        if raw.contains('\\') || raw.contains('\0') {
            return None;
        }
        let mut segments: Vec<&str> = Vec::new();
        for segment in raw.split('/') {
            match segment {
                "" | "." => {}
                ".." => {
                    segments.pop()?;
                }
                other => segments.push(other),
            }
        }
        if segments.is_empty() {
            return None;
        }
        Some(segments.join("/"))
    }

    /// High-speed memoized Native VFS backed by TeX Live's `ls-R` index + `pdftex.map`.
    ///
    /// Lookups are cached per name. Files found through the TeX Live index stay cached
    /// for the life of the VFS; any other file is revalidated (size, mtime, inode)
    /// before each reuse; failed lookups are remembered only until the next
    /// [`NativeVfs::refresh`], which a long-lived owner such as `ferritex serve` calls
    /// before every compile.
    ///
    /// [`NativeVfs::new`] reads paths like TeX Live's default `openin_any = a`:
    /// relative names against the root directory (then the working directory),
    /// absolute names as they are. [`NativeVfs::new_confined`] reads only files whose
    /// canonical path lies under the canonical root directory or the indexed TeX Live
    /// subtrees.
    pub struct NativeVfs {
        root_dir: PathBuf,
        /// `Some` for a confined VFS: the canonical directories it may read from.
        allowed_roots: Option<Vec<PathBuf>>,
        overlay: MemoryVfs,
        generation: AtomicU64,
        file_cache: LookupCache<Arc<[u8]>>,
        tfm_cache: LookupCache<Arc<[u8]>>,
        vf_cache: LookupCache<Arc<[u8]>>,
        pfb_cache: LookupCache<(String, Arc<[u8]>)>,
        /// Cached `(generation, local .tfm/.vf/.pfb basenames)` in `root_dir` so loading ~75
        /// standard TFMs does one `readdir` instead of 75 failing `stat` syscalls.
        root_font_files: RwLock<Option<(u64, std::collections::HashSet<Box<str>>)>>,
    }

    impl NativeVfs {
        pub fn new(root_dir: impl AsRef<Path>) -> Self {
            Self {
                root_dir: root_dir.as_ref().to_path_buf(),
                allowed_roots: None,
                overlay: MemoryVfs::new(),
                generation: AtomicU64::new(0),
                file_cache: RwLock::new(HashMap::new()),
                tfm_cache: RwLock::new(HashMap::new()),
                vf_cache: RwLock::new(HashMap::new()),
                pfb_cache: RwLock::new(HashMap::new()),
                root_font_files: RwLock::new(None),
            }
        }

        /// A VFS that reads nothing outside `root_dir` and the TeX Live subtrees it
        /// indexes. Every candidate path (absolute, with `..`, or through symlinks) is
        /// canonicalized first and then checked against those directories; relative
        /// names are not looked up in the working directory. `ferritex serve` uses
        /// this so that its clients cannot read arbitrary local files.
        pub fn new_confined(root_dir: impl AsRef<Path>) -> Self {
            let root = root_dir.as_ref();
            let root = if root.as_os_str().is_empty() {
                Path::new(".")
            } else {
                root
            };
            let mut allowed = Vec::new();
            if let Ok(canonical) = std::fs::canonicalize(root) {
                allowed.push(canonical);
            }
            for (tree, _) in TEXMF_TREES {
                for sub in TEXMF_SUBTREES {
                    if let Ok(canonical) = std::fs::canonicalize(Path::new(tree).join(sub)) {
                        allowed.push(canonical);
                    }
                }
            }
            let mut vfs = Self::new(root);
            vfs.allowed_roots = Some(allowed);
            vfs
        }

        pub fn is_confined(&self) -> bool {
            self.allowed_roots.is_some()
        }

        /// Starts a new lookup generation: forgets failed lookups, and makes the next
        /// lookup of every cached name resolve it on disk again (cached contents are
        /// reused when it resolves to the same unchanged file). Call it before each
        /// compile, or before any lookup that must see files created since the last.
        pub fn refresh(&self) {
            fn drop_misses<T>(cache: &LookupCache<T>) {
                cache
                    .write()
                    .unwrap()
                    .retain(|_, entry| matches!(entry, CacheEntry::Hit { .. }));
            }
            self.generation.fetch_add(1, Ordering::AcqRel);
            drop_misses(&self.file_cache);
            drop_misses(&self.tfm_cache);
            drop_misses(&self.vf_cache);
            drop_misses(&self.pfb_cache);
        }

        pub fn root_dir(&self) -> &Path {
            &self.root_dir
        }

        pub fn set_overlay_file(&self, path: impl Into<String>, content: impl Into<Vec<u8>>) {
            self.overlay.insert_file(path, content);
        }

        /// Resolve an on-demand asset path for `/vfs/<asset>` HTTP/OPFS serving:
        /// workspace-relative figures/aux files and TeX Live `.tfm`/`.vf`/`.pfb`/`.sty`
        /// assets.
        ///
        /// `raw_path` is the percent-decoded URL path below `/vfs/`; it is normalized
        /// with [`normalize_http_asset_path`], so it is always taken relative to the
        /// root. Only a confined VFS ([`NativeVfs::new_confined`]) serves anything.
        pub fn resolve_asset_for_http(&self, raw_path: &str) -> Option<(&'static str, Arc<[u8]>)> {
            if !self.is_confined() {
                return None;
            }
            let normalized = normalize_http_asset_path(raw_path)?;
            let clean = normalized.as_str();
            if let Some(stem) = clean.strip_suffix(".tfm") {
                return self
                    .read_tfm(stem)
                    .map(|b| ("application/octet-stream", b));
            }
            if let Some(stem) = clean.strip_suffix(".vf") {
                return self
                    .read_vf(stem)
                    .map(|b| ("application/octet-stream", b));
            }
            if let Some(stem) = clean.strip_suffix(".pfb") {
                return self
                    .read_pfb_for_tfm(stem)
                    .map(|(_, b)| ("application/octet-stream", b))
                    .or_else(|| {
                        self.resolve_by_ext(stem, "pfb")
                            .and_then(|source| source.read())
                            .map(|b| ("application/octet-stream", b))
                    });
            }
            let mime = if clean.ends_with(".png") {
                "image/png"
            } else if clean.ends_with(".jpg") || clean.ends_with(".jpeg") {
                "image/jpeg"
            } else if clean.ends_with(".pdf") {
                "application/pdf"
            } else if clean.ends_with(".rtexfmt") || clean.ends_with(".ftxbundle") {
                "application/octet-stream"
            } else {
                "text/plain; charset=utf-8"
            };
            self.read_file(clean).map(|b| (mime, b))
        }

        /// Admits a local candidate path: it must be a regular file and, for a
        /// confined VFS, its canonical path must lie under an allowed directory.
        fn admit_local(&self, candidate: &Path) -> Option<Source> {
            let stamp = FileStamp::of(candidate)?;
            let Some(allowed) = &self.allowed_roots else {
                return Some(Source::Local {
                    path: candidate.to_path_buf(),
                    stamp,
                });
            };
            let canonical = std::fs::canonicalize(candidate).ok()?;
            if !allowed.iter().any(|root| canonical.starts_with(root)) {
                return None;
            }
            Some(Source::Local {
                path: canonical,
                stamp,
            })
        }

        fn index_source(basename: &str) -> Option<Source> {
            let full = global_texmf_index().lookup(basename)?;
            // `ls-R` also lists directories (`\input hyphen` must not stop at the
            // `tex/generic/hyphen` directory but go on to `hyphen.tex`).
            if !Path::new(full.as_ref()).is_file() {
                return None;
            }
            Some(Source::Texmf(full))
        }

        /// Where `read_file(raw_path)` reads from right now.
        fn resolve_file(&self, raw_path: &str) -> Option<Source> {
            let path = raw_path.trim().trim_start_matches("./");
            let with_ext = if path.contains('.') {
                None
            } else {
                Some(format!("{path}.tex"))
            };

            let mut local_cands = vec![self.root_dir.join(path)];
            if !self.is_confined() {
                // TeX's default: also relative to the working directory, or as given
                // when absolute (`root_dir.join` already covers absolute paths).
                local_cands.push(PathBuf::from(path));
            }
            if let Some(ref ext) = with_ext {
                local_cands.push(self.root_dir.join(ext));
            }
            for cand in &local_cands {
                if let Some(source) = self.admit_local(cand) {
                    return Some(source);
                }
            }

            let basename = Path::new(path)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or(path);
            if let Some(source) = Self::index_source(basename) {
                return Some(source);
            }
            let ext = with_ext?;
            let base_ext = Path::new(&ext)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or(&ext);
            Self::index_source(base_ext)
        }

        /// Where `<stem>.<ext>` is read from right now: the root directory first,
        /// then the TeX Live index.
        fn resolve_by_ext(&self, stem: &str, ext: &str) -> Option<Source> {
            let clean = stem.trim();
            let clean = clean
                .strip_suffix(ext)
                .and_then(|p| p.strip_suffix('.'))
                .unwrap_or(clean);
            let filename = format!("{clean}.{ext}");
            let check_local = if !clean.contains('/') && !clean.contains('\\') {
                self.root_may_have_font_file(&filename)
            } else {
                true
            };
            if check_local {
                if let Some(local) = self.admit_local(&self.root_dir.join(&filename)) {
                    return Some(local);
                }
            }
            Self::index_source(&filename)
        }

        fn root_may_have_font_file(&self, filename: &str) -> bool {
            let gen = self.generation.load(Ordering::Acquire);
            if let Some((g, ref set)) = *self.root_font_files.read().unwrap() {
                if g == gen {
                    return set.contains(filename);
                }
            }
            let Ok(rd) = std::fs::read_dir(&self.root_dir) else {
                return true;
            };
            let mut set = std::collections::HashSet::new();
            for entry in rd.flatten() {
                if let Some(name) = entry.file_name().to_str() {
                    if name.ends_with(".tfm") || name.ends_with(".vf") || name.ends_with(".pfb") {
                        set.insert(Box::<str>::from(name));
                    }
                }
            }
            let present = set.contains(filename);
            *self.root_font_files.write().unwrap() = Some((gen, set));
            present
        }

        /// The Type 1 font file for `tfm_name`: via `pdftex.map` when it lists the
        /// font, else `<tfm_name>.pfb`.
        fn resolve_pfb(&self, tfm_name: &str) -> Option<Source> {
            match global_texmf_index().map_entry(tfm_name) {
                Some((_, pfb_file)) => Self::index_source(pfb_file),
                None => self.resolve_by_ext(tfm_name, "pfb"),
            }
        }

        /// Cached lookup of `key`. A cached value is returned as is while its source
        /// is unchanged within the current generation; otherwise the name is resolved
        /// again (`resolve`) and the file read again (`load`) only if it now resolves
        /// to a different or modified file.
        fn cached<T: Clone>(
            &self,
            cache: &LookupCache<T>,
            key: &str,
            resolve: impl FnOnce() -> Option<Source>,
            load: impl FnOnce(&Source) -> Option<T>,
        ) -> Option<T> {
            let generation = self.generation.load(Ordering::Acquire);
            let previous = match cache.read().unwrap().get(key) {
                None => None,
                Some(CacheEntry::Miss { generation: g }) if *g == generation => return None,
                Some(CacheEntry::Miss { .. }) => None,
                Some(CacheEntry::Hit {
                    value,
                    source,
                    generation: g,
                }) => {
                    if *g == generation && source.unchanged() {
                        return Some(value.clone());
                    }
                    Some((value.clone(), source.clone()))
                }
            };

            let fresh = resolve().and_then(|source| {
                let value = match previous {
                    Some((value, old)) if old == source => Some(value),
                    _ => load(&source),
                }?;
                Some((value, source))
            });

            let mut map = cache.write().unwrap();
            if map.len() >= MAX_CACHE_ENTRIES && !map.contains_key(key) {
                map.clear();
            }
            match fresh {
                Some((value, source)) => {
                    let entry = CacheEntry::Hit {
                        value: value.clone(),
                        source,
                        generation,
                    };
                    map.insert(key.to_string(), entry);
                    Some(value)
                }
                None => {
                    map.insert(key.to_string(), CacheEntry::Miss { generation });
                    None
                }
            }
        }
    }

    impl VirtualFileSystem for NativeVfs {
        fn read_file(&self, path: &str) -> Option<Arc<[u8]>> {
            let key = path.trim();
            if let Some(buf) = self.overlay.files.read().unwrap().get(key).cloned() {
                return Some(buf);
            }
            self.cached(
                &self.file_cache,
                key,
                || self.resolve_file(key),
                Source::read,
            )
        }

        fn read_local_file(&self, path: &str) -> Option<Arc<[u8]>> {
            let key = path.trim();
            if key.is_empty() || key.starts_with('/') {
                return None;
            }
            if let Some(buf) = self.overlay.read_local_file(key) {
                return Some(buf);
            }
            let rel = normalize_http_asset_path(key)?;
            let eff_root = if self.root_dir.as_os_str().is_empty() {
                Path::new(".")
            } else {
                self.root_dir.as_path()
            };
            let cand = eff_root.join(&rel);
            let _stamp = FileStamp::of(&cand)?;
            let canonical = std::fs::canonicalize(&cand).ok()?;
            let canon_root = std::fs::canonicalize(eff_root).ok()?;
            if !canonical.starts_with(&canon_root) {
                return None;
            }
            for (tree, _) in TEXMF_TREES {
                let tp = Path::new(tree);
                if canonical.starts_with(tp)
                    || std::fs::canonicalize(tp)
                        .ok()
                        .is_some_and(|ct| canonical.starts_with(ct))
                {
                    return None;
                }
            }
            let bytes = std::fs::read(&canonical).ok()?;
            Some(Arc::from(bytes.into_boxed_slice()))
        }

        fn read_tfm(&self, font_name: &str) -> Option<Arc<[u8]>> {
            let key = font_name.trim().trim_end_matches(".tfm");
            if let Some(buf) = self.overlay.tfms.read().unwrap().get(key).cloned() {
                return Some(buf);
            }
            let resolve = || self.resolve_by_ext(key, "tfm");
            self.cached(&self.tfm_cache, key, resolve, Source::read)
        }

        fn read_vf(&self, font_name: &str) -> Option<Arc<[u8]>> {
            let key = font_name.trim().trim_end_matches(".vf");
            if let Some(buf) = self.overlay.vfs_map.read().unwrap().get(key).cloned() {
                return Some(buf);
            }
            let resolve = || self.resolve_by_ext(key, "vf");
            self.cached(&self.vf_cache, key, resolve, Source::read)
        }

        fn read_pfb_for_tfm(&self, tfm_name: &str) -> Option<(String, Arc<[u8]>)> {
            let key = tfm_name.trim().trim_end_matches(".tfm");
            if let Some(res) = self.overlay.pfbs.read().unwrap().get(key).cloned() {
                return Some(res);
            }
            let load = |source: &Source| {
                let ps_name = match global_texmf_index().map_entry(key) {
                    Some((ps_name, _)) => ps_name.to_string(),
                    None => key.to_ascii_uppercase(),
                };
                source.read().map(|data| (ps_name, data))
            };
            self.cached(&self.pfb_cache, key, || self.resolve_pfb(key), load)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asset_bundle_roundtrip_and_missing_tracking() {
        let mut bundle = AssetBundle::new();
        bundle.add_file("hyphen.tex", &b"\\patterns{a1b}"[..]);
        bundle.add_tfm("cmr10.tfm", &b"\x00\x0b\x00\x02tfmdata"[..]);
        bundle.add_vf("ptmr7t.vf", &b"\xf7\xcavfdata"[..]);
        bundle.add_pfb("cmr10", "CMR10", &b"\x80\x01pfbdata"[..]);

        let raw = bundle.to_bytes();
        assert_eq!(&raw[0..8], BUNDLE_MAGIC);

        let vfs = MemoryVfs::new();
        assert!(vfs.read_file("figs/plot.png").is_none());
        assert!(vfs.read_tfm("cmcsc10").is_none());
        assert!(vfs.read_file("hyphen.tex").is_none());
        assert_eq!(
            vfs.peek_missing_assets(),
            vec![
                String::from("figs/plot.png"),
                String::from("cmcsc10.tfm"),
                String::from("hyphen.tex")
            ]
        );

        let count = vfs.load_bundle_bytes(&raw).expect("valid FTXBND01 bundle");
        assert_eq!(count, 4);
        assert_eq!(
            vfs.read_file("hyphen.tex").as_deref(),
            Some(&b"\\patterns{a1b}"[..])
        );
        assert_eq!(
            vfs.read_tfm("cmr10").as_deref(),
            Some(&b"\x00\x0b\x00\x02tfmdata"[..])
        );
        assert_eq!(
            vfs.read_vf("ptmr7t").as_deref(),
            Some(&b"\xf7\xcavfdata"[..])
        );
        let (ps, pfb) = vfs.read_pfb_for_tfm("cmr10").expect("cmr10 pfb");
        assert_eq!(ps, "CMR10");
        assert_eq!(&pfb[..], b"\x80\x01pfbdata");

        // Hydrating `hyphen.tex` removes it from missing_assets automatically!
        let remaining = vfs.take_missing_assets();
        assert_eq!(
            remaining,
            vec![String::from("figs/plot.png"), String::from("cmcsc10.tfm")]
        );
        assert!(vfs.take_missing_assets().is_empty());
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod native_tests {
    use super::native::{normalize_http_asset_path, NativeVfs};
    use super::VirtualFileSystem;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, SystemTime};

    /// A fresh directory under the system temp dir, removed on drop.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            static COUNTER: AtomicUsize = AtomicUsize::new(0);
            let n = COUNTER.fetch_add(1, Ordering::SeqCst);
            let dir =
                std::env::temp_dir().join(format!("ferritex-vfs-{tag}-{}-{n}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).expect("create temp dir");
            Self(dir)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn text(bytes: Option<std::sync::Arc<[u8]>>) -> Option<String> {
        bytes.map(|b| String::from_utf8_lossy(&b).into_owned())
    }

    fn write(path: &Path, content: &str) {
        std::fs::write(path, content).expect("write test file");
    }

    #[test]
    fn http_asset_paths_are_normalized_relative_to_root() {
        let norm = |p: &str| normalize_http_asset_path(p);
        assert_eq!(norm(".//etc/hostname").as_deref(), Some("etc/hostname"));
        assert_eq!(norm("/etc/hostname").as_deref(), Some("etc/hostname"));
        assert_eq!(norm("a//b/./c.png").as_deref(), Some("a/b/c.png"));
        assert_eq!(norm("figs/../main.tex").as_deref(), Some("main.tex"));
        assert_eq!(norm("x...y.tex").as_deref(), Some("x...y.tex"));
        assert_eq!(norm(".."), None);
        assert_eq!(norm("../etc/passwd"), None);
        assert_eq!(norm("a/../../etc/passwd"), None);
        assert_eq!(norm("./.././etc"), None);
        assert_eq!(norm("a\\..\\b"), None);
        assert_eq!(norm("a\0b"), None);
        assert_eq!(norm(""), None);
        assert_eq!(norm("/./"), None);
    }

    #[cfg(unix)]
    #[test]
    fn confined_vfs_refuses_files_outside_its_root() {
        use std::os::unix::fs::symlink;

        let tmp = TempDir::new("confine");
        let root = tmp.path().join("doc");
        std::fs::create_dir_all(root.join("figs")).unwrap();
        write(&root.join("main.tex"), "main");
        write(&root.join("figs/plot.png"), "png");
        let secret = tmp.path().join("secret.txt");
        write(&secret, "secret");
        write(&tmp.path().join("outside.tfm"), "tfm");
        symlink(&secret, root.join("link.txt")).unwrap();
        symlink(tmp.path(), root.join("outside")).unwrap();
        symlink(root.join("main.tex"), root.join("alias.tex")).unwrap();

        let vfs = NativeVfs::new_confined(&root);
        assert!(vfs.is_confined());
        assert_eq!(text(vfs.read_file("main.tex")).as_deref(), Some("main"));
        assert_eq!(text(vfs.read_file("./main")).as_deref(), Some("main"));
        let abs_main = root.join("main.tex");
        assert_eq!(
            text(vfs.read_file(abs_main.to_str().unwrap())).as_deref(),
            Some("main")
        );
        // A symlink that stays inside the root is fine.
        assert_eq!(text(vfs.read_file("alias.tex")).as_deref(), Some("main"));

        let abs_secret = secret.to_str().unwrap();
        assert_eq!(vfs.read_file(abs_secret), None);
        assert_eq!(vfs.read_file("../secret.txt"), None);
        assert_eq!(vfs.read_file("figs/../../secret.txt"), None);
        assert_eq!(vfs.read_file("link.txt"), None);
        assert_eq!(vfs.read_file("outside/secret.txt"), None);
        assert_eq!(vfs.read_tfm("../outside"), None);
        assert!(NativeVfs::new(&root).read_tfm("../outside").is_some());

        let (mime, bytes) = vfs.resolve_asset_for_http("figs/plot.png").unwrap();
        assert_eq!((mime, &bytes[..]), ("image/png", &b"png"[..]));
        assert!(vfs.resolve_asset_for_http("main.tex").is_some());
        assert!(vfs.resolve_asset_for_http("figs/../main.tex").is_some());
        // `/vfs/.%2F/<abs>` and `/vfs//<abs>` decode to these; both stay under the root.
        let dot_slash = format!(".//{}", abs_secret.trim_start_matches('/'));
        assert!(vfs.resolve_asset_for_http(&dot_slash).is_none());
        assert!(vfs
            .resolve_asset_for_http(&format!("/{abs_secret}"))
            .is_none());
        assert!(vfs.resolve_asset_for_http(abs_secret).is_none());
        assert!(vfs.resolve_asset_for_http("../secret.txt").is_none());
        assert!(vfs.resolve_asset_for_http("link.txt").is_none());
        assert!(vfs.resolve_asset_for_http("outside/secret.txt").is_none());

        // The CLI keeps TeX's default of reading any path, but never serves HTTP.
        let open = NativeVfs::new(&root);
        assert_eq!(text(open.read_file(abs_secret)).as_deref(), Some("secret"));
        assert_eq!(text(open.read_file("link.txt")).as_deref(), Some("secret"));
        assert!(open.resolve_asset_for_http("main.tex").is_none());
    }

    #[test]
    fn edited_files_are_reread() {
        let tmp = TempDir::new("edit");
        let file = tmp.path().join("chapter.tex");
        for vfs in [
            NativeVfs::new(tmp.path()),
            NativeVfs::new_confined(tmp.path()),
        ] {
            write(&file, "first");
            assert_eq!(text(vfs.read_file("chapter.tex")).as_deref(), Some("first"));
            write(&file, "second version");
            assert_eq!(
                text(vfs.read_file("chapter.tex")).as_deref(),
                Some("second version")
            );

            // Same size and inode: only the modification time tells the versions apart.
            write(&file, "AAAA");
            let stamp = SystemTime::now() - Duration::from_secs(60);
            std::fs::File::options()
                .write(true)
                .open(&file)
                .unwrap()
                .set_modified(stamp)
                .unwrap();
            assert_eq!(text(vfs.read_file("chapter.tex")).as_deref(), Some("AAAA"));
            write(&file, "BBBB");
            std::fs::File::options()
                .write(true)
                .open(&file)
                .unwrap()
                .set_modified(stamp + Duration::from_secs(5))
                .unwrap();
            assert_eq!(text(vfs.read_file("chapter.tex")).as_deref(), Some("BBBB"));

            std::fs::remove_file(&file).unwrap();
            assert_eq!(vfs.read_file("chapter.tex"), None);
        }
    }

    #[test]
    fn misses_do_not_outlive_a_refresh() {
        let tmp = TempDir::new("miss");
        let vfs = NativeVfs::new_confined(tmp.path());
        assert_eq!(vfs.read_file("late.tex"), None);
        assert_eq!(vfs.read_tfm("zzlatefont"), None);
        write(&tmp.path().join("late.tex"), "late");
        write(&tmp.path().join("zzlatefont.tfm"), "tfm");
        // Within one generation (one compile) the miss stands ...
        assert_eq!(vfs.read_file("late.tex"), None);
        // ... and the next compile sees the new files.
        vfs.refresh();
        assert_eq!(text(vfs.read_file("late.tex")).as_deref(), Some("late"));
        assert_eq!(text(vfs.read_file("late")).as_deref(), Some("late"));
        assert_eq!(text(vfs.read_tfm("zzlatefont")).as_deref(), Some("tfm"));
    }

    #[test]
    fn tex_live_directories_are_skipped() {
        // `ls-R` lists the `tex/generic/hyphen` directory under the name `hyphen`.
        let tmp = TempDir::new("hyphen");
        for vfs in [
            NativeVfs::new(tmp.path()),
            NativeVfs::new_confined(tmp.path()),
        ] {
            let Some(full) = vfs.read_file("hyphen.tex") else {
                return; // No TeX Live index on this machine.
            };
            assert_eq!(vfs.read_file("hyphen").as_deref(), Some(&full[..]));
        }
    }

    #[test]
    fn local_file_shadowing_tex_live_is_noticed_after_refresh() {
        let tmp = TempDir::new("shadow");
        let vfs = NativeVfs::new_confined(tmp.path());
        let Some(system) = vfs.read_file("article.cls") else {
            return; // No TeX Live index on this machine.
        };
        assert_ne!(&system[..], b"local");
        write(&tmp.path().join("article.cls"), "local");
        vfs.refresh();
        assert_eq!(text(vfs.read_file("article.cls")).as_deref(), Some("local"));
        std::fs::remove_file(tmp.path().join("article.cls")).unwrap();
        assert_eq!(vfs.read_file("article.cls").as_deref(), Some(&system[..]));
    }

    #[test]
    fn read_local_file_never_resolves_tex_live_or_records_missing() {
        use crate::MemoryVfs;
        let mem = MemoryVfs::new();
        assert_eq!(mem.read_local_file("nonexistent.sty"), None);
        assert!(mem.peek_missing_assets().is_empty());
        mem.insert_file("mymacros.sty", &b"\\def\\x{1}"[..]);
        assert_eq!(
            mem.read_local_file("./mymacros.sty").as_deref(),
            Some(&b"\\def\\x{1}"[..])
        );
        assert_eq!(mem.read_local_file("/etc/passwd"), None);

        let tmp = TempDir::new("local_only");
        write(&tmp.path().join("mymacros.sty"), "\\newcommand{\\foo}{bar}");
        let vfs = NativeVfs::new(tmp.path());
        assert_eq!(
            text(vfs.read_local_file("mymacros.sty")).as_deref(),
            Some("\\newcommand{\\foo}{bar}")
        );
        // Must NEVER fall back to TeX Live's `article.cls` or escape via `..`!
        assert_eq!(vfs.read_local_file("article.cls"), None);
        assert_eq!(vfs.read_local_file("../mymacros.sty"), None);
        assert_eq!(
            vfs.read_local_file("/usr/share/texlive/texmf-dist/tex/latex/base/article.cls"),
            None
        );
    }
}
