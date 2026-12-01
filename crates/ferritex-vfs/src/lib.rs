pub mod bundle;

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
    use std::path::{Path, PathBuf};
    use std::sync::OnceLock;

    struct TexmfGlobalIndex {
        /// Basename -> full path in `/usr/share/texlive/texmf-dist` or `/usr/share/texmf`
        by_basename: HashMap<Box<str>, Box<str>>,
        /// TFM basename -> `(PostScriptBaseFont, pfb_basename)` from `pdftex.map`
        pdftex_map: HashMap<Box<str>, (Box<str>, Box<str>)>,
    }

    static GLOBAL_INDEX: OnceLock<TexmfGlobalIndex> = OnceLock::new();

    fn global_texmf_index() -> &'static TexmfGlobalIndex {
        GLOBAL_INDEX.get_or_init(|| {
            let mut by_basename: HashMap<Box<str>, Box<str>> = HashMap::with_capacity(24_000);
            let roots = [
                ("/usr/share/texlive/texmf-dist", "/var/lib/texmf/ls-R-TEXLIVEDIST"),
                ("/usr/share/texmf", "/var/lib/texmf/ls-R-TEXMFMAIN"),
            ];

            for (root_dir, lsr_path) in roots {
                if let Ok(content) = std::fs::read_to_string(lsr_path) {
                    let mut cur_dir: Option<String> = None;
                    let mut active_subtree = false;
                    for raw_line in content.lines() {
                        let line = raw_line.trim();
                        if line.is_empty() || line.starts_with('%') {
                            continue;
                        }
                        if let Some(dir_rel) = line.strip_suffix(':') {
                            let clean_rel = dir_rel.trim_start_matches("./");
                            // Index only `./tex/` and `./fonts/` subtrees (~3ms instead of scanning `./doc/`)
                            active_subtree =
                                clean_rel.starts_with("tex/") || clean_rel.starts_with("fonts/");
                            if active_subtree {
                                cur_dir = Some(format!("{root_dir}/{clean_rel}"));
                            } else {
                                cur_dir = None;
                            }
                            continue;
                        }
                        if active_subtree {
                            if let Some(ref dir) = cur_dir {
                                // Prefer `tex/latex/` and `tex/generic/` over obscure subdirs by keeping first match
                                // unless overriding a non-latex path with `tex/latex/`.
                                let full = format!("{dir}/{line}");
                                let prioritize = dir.contains("/tex/latex/");
                                if prioritize || !by_basename.contains_key(line) {
                                    by_basename
                                        .insert(line.into(), full.into_boxed_str());
                                }
                            }
                        }
                    }
                }
            }

            let mut pdftex_map: HashMap<Box<str>, (Box<str>, Box<str>)> =
                HashMap::with_capacity(4_096);
            if let Ok(map_txt) =
                std::fs::read_to_string("/var/lib/texmf/fonts/map/pdftex/updmap/pdftex.map")
            {
                for line in map_txt.lines() {
                    let l = line.trim();
                    if l.is_empty() || l.starts_with('%') || l.starts_with('#') {
                        continue;
                    }
                    let mut parts = l.split_whitespace();
                    let Some(tfm_key) = parts.next() else {
                        continue;
                    };
                    let Some(ps_name) = parts.next() else {
                        continue;
                    };
                    let mut pfb_file: Option<&str> = None;
                    for token in parts {
                        if let Some(rest) = token.strip_prefix('<') {
                            let clean = rest.trim_start_matches('<');
                            if clean.ends_with(".pfb") {
                                pfb_file = Some(clean);
                            }
                        }
                    }
                    if let Some(pfb) = pfb_file {
                        pdftex_map.insert(tfm_key.into(), (ps_name.into(), pfb.into()));
                    }
                }
            }

            TexmfGlobalIndex {
                by_basename,
                pdftex_map,
            }
        })
    }

    /// High-speed memoized Native VFS backed by TeX Live's `ls-R` index + `pdftex.map`.
    pub struct NativeVfs {
        root_dir: PathBuf,
        overlay: MemoryVfs,
        file_cache: RwLock<HashMap<String, Option<Arc<[u8]>>>>,
        tfm_cache: RwLock<HashMap<String, Option<Arc<[u8]>>>>,
        vf_cache: RwLock<HashMap<String, Option<Arc<[u8]>>>>,
        pfb_cache: RwLock<HashMap<String, Option<(String, Arc<[u8]>)>>>,
    }

    impl NativeVfs {
        pub fn new(root_dir: impl AsRef<Path>) -> Self {
            Self {
                root_dir: root_dir.as_ref().to_path_buf(),
                overlay: MemoryVfs::new(),
                file_cache: RwLock::new(HashMap::new()),
                tfm_cache: RwLock::new(HashMap::new()),
                vf_cache: RwLock::new(HashMap::new()),
                pfb_cache: RwLock::new(HashMap::new()),
            }
        }

        pub fn root_dir(&self) -> &Path {
            &self.root_dir
        }

        pub fn set_overlay_file(&self, path: impl Into<String>, content: impl Into<Vec<u8>>) {
            self.overlay.insert_file(path, content);
        }

        /// Resolve an on-demand asset path for `/vfs/<asset>` HTTP/OPFS serving,
        /// strictly rejecting `..` path traversal while allowing workspace-relative
        /// figures/aux files and TeX Live `.tfm`/`.vf`/`.pfb`/`.sty` assets.
        pub fn resolve_asset_for_http(&self, raw_query: &str) -> Option<(&'static str, Arc<[u8]>)> {
            let clean = raw_query
                .trim()
                .trim_start_matches('/')
                .trim_start_matches("./");
            if clean.is_empty() || clean.contains("..") || clean.contains('\\') {
                return None;
            }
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
                        self.try_load_by_ext(stem, "pfb")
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

        fn try_load_disk_file(&self, raw_path: &str) -> Option<Arc<[u8]>> {
            let path = raw_path.trim().trim_start_matches("./");
            let with_ext = if path.contains('.') {
                None
            } else {
                Some(format!("{path}.tex"))
            };

            let mut local_cands = vec![self.root_dir.join(path), PathBuf::from(path)];
            if let Some(ref ext) = with_ext {
                local_cands.push(self.root_dir.join(ext));
            }
            for cand in &local_cands {
                if cand.is_file() {
                    if let Ok(bytes) = std::fs::read(cand) {
                        return Some(Arc::from(bytes.into_boxed_slice()));
                    }
                }
            }

            let idx = global_texmf_index();
            let basename = Path::new(path)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or(path);
            if let Some(full) = idx.by_basename.get(basename) {
                if let Ok(bytes) = std::fs::read(full.as_ref()) {
                    return Some(Arc::from(bytes.into_boxed_slice()));
                }
            }
            if let Some(ref ext) = with_ext {
                let base_ext = Path::new(ext)
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or(ext);
                if let Some(full) = idx.by_basename.get(base_ext) {
                    if let Ok(bytes) = std::fs::read(full.as_ref()) {
                        return Some(Arc::from(bytes.into_boxed_slice()));
                    }
                }
            }
            None
        }

        fn try_load_by_ext(&self, stem: &str, ext: &str) -> Option<Arc<[u8]>> {
            let clean = stem.trim().trim_end_matches(&format!(".{ext}"));
            let filename = format!("{clean}.{ext}");
            let local = self.root_dir.join(&filename);
            if local.is_file() {
                if let Ok(bytes) = std::fs::read(&local) {
                    return Some(Arc::from(bytes.into_boxed_slice()));
                }
            }
            let idx = global_texmf_index();
            if let Some(full) = idx.by_basename.get(filename.as_str()) {
                if let Ok(bytes) = std::fs::read(full.as_ref()) {
                    return Some(Arc::from(bytes.into_boxed_slice()));
                }
            }
            None
        }
    }

    impl VirtualFileSystem for NativeVfs {
        fn read_file(&self, path: &str) -> Option<Arc<[u8]>> {
            if let Some(buf) = self.overlay.files.read().unwrap().get(path.trim()).cloned() {
                return Some(buf);
            }
            let key = path.trim();
            if let Some(cached) = self.file_cache.read().unwrap().get(key).cloned() {
                return cached;
            }
            let loaded = self.try_load_disk_file(key);
            self.file_cache
                .write()
                .unwrap()
                .insert(key.to_string(), loaded.clone());
            loaded
        }

        fn read_tfm(&self, font_name: &str) -> Option<Arc<[u8]>> {
            let key = font_name.trim().trim_end_matches(".tfm");
            if let Some(buf) = self.overlay.tfms.read().unwrap().get(key).cloned() {
                return Some(buf);
            }
            if let Some(cached) = self.tfm_cache.read().unwrap().get(key).cloned() {
                return cached;
            }
            let loaded = self.try_load_by_ext(key, "tfm");
            self.tfm_cache
                .write()
                .unwrap()
                .insert(key.to_string(), loaded.clone());
            loaded
        }

        fn read_vf(&self, font_name: &str) -> Option<Arc<[u8]>> {
            let key = font_name.trim().trim_end_matches(".vf");
            if let Some(buf) = self.overlay.vfs_map.read().unwrap().get(key).cloned() {
                return Some(buf);
            }
            if let Some(cached) = self.vf_cache.read().unwrap().get(key).cloned() {
                return cached;
            }
            let loaded = self.try_load_by_ext(key, "vf");
            self.vf_cache
                .write()
                .unwrap()
                .insert(key.to_string(), loaded.clone());
            loaded
        }

        fn read_pfb_for_tfm(&self, tfm_name: &str) -> Option<(String, Arc<[u8]>)> {
            let key = tfm_name.trim().trim_end_matches(".tfm");
            if let Some(res) = self.overlay.pfbs.read().unwrap().get(key).cloned() {
                return Some(res);
            }
            if let Some(cached) = self.pfb_cache.read().unwrap().get(key).cloned() {
                return cached;
            }
            let idx = global_texmf_index();
            let loaded = if let Some((ps_name, pfb_file)) = idx.pdftex_map.get(key) {
                idx.by_basename
                    .get(pfb_file.as_ref())
                    .and_then(|full| std::fs::read(full.as_ref()).ok())
                    .map(|bytes| {
                        (
                            ps_name.to_string(),
                            Arc::from(bytes.into_boxed_slice()),
                        )
                    })
            } else {
                self.try_load_by_ext(key, "pfb")
                    .map(|arc| (key.to_ascii_uppercase(), arc))
            };
            self.pfb_cache
                .write()
                .unwrap()
                .insert(key.to_string(), loaded.clone());
            loaded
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
