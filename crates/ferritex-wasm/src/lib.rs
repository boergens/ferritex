use ferritex_core::FormatSnapshot;
use ferritex_layout::IncrementalEngine;
use ferritex_pdf::write_pdf_with_fonts;
use ferritex_render::{
    push_json_escaped, serialize_live_delta_json_with_vfs, synctex_forward_json,
    synctex_inverse_json, write_synctex,
};
use ferritex_vfs::MemoryVfs;
use ferritex_vm::ResourceLimits;

/// Stack of the wasm32-unknown-unknown target (Rust's default `-z stack-size`).
const WASM_STACK: usize = 1 << 20;

/// Self-contained pure-WASM (`wasm32-unknown-unknown`) / WebWorker incremental compilation session.
/// Zero `wasm-bindgen` or external crate dependencies: communicates over a clean linear-memory C-ABI.
pub struct WasmCompilerSession {
    vfs: MemoryVfs,
    engine: IncrementalEngine,
    loaded_format: Option<FormatSnapshot>,
    last_json: String,
    last_aux_json: String,
    last_pdf: Vec<u8>,
    last_synctex: Vec<u8>,
    limits: ResourceLimits,
}

impl Default for WasmCompilerSession {
    fn default() -> Self {
        Self::new()
    }
}

impl WasmCompilerSession {
    pub fn new() -> Self {
        let vfs = MemoryVfs::new();
        let mut engine = IncrementalEngine::new(&vfs);
        let limits = ResourceLimits::default().with_thread_stack(WASM_STACK);
        engine.limits = limits;
        vfs.clear_missing_assets();
        Self {
            vfs,
            engine,
            loaded_format: None,
            last_json: String::new(),
            last_aux_json: String::new(),
            last_pdf: Vec::new(),
            last_synctex: Vec::new(),
            limits,
        }
    }

    fn rebuild_engine(&mut self) {
        self.engine = match &self.loaded_format {
            Some(snap) => IncrementalEngine::from_format(snap.clone(), &self.vfs),
            None => IncrementalEngine::new(&self.vfs),
        };
        self.engine.limits = self.limits;
        self.vfs.clear_missing_assets();
    }

    /// Step budget per compile (`None`: unlimited); a runaway document then stops with
    /// "interrupted: step limit reached" instead of blocking the worker.
    pub fn set_step_limit(&mut self, max_steps: Option<u64>) {
        self.limits.max_steps = max_steps;
        self.engine.limits = self.limits;
    }

    /// Hydrate a Tectonic-style `FTXBND01` asset bundle (`.tfm`, `.vf`, `.pfb`, `hyphen.tex`)
    /// and refresh `FontSystem` + Knuth–Liang hyphenation patterns.
    pub fn load_bundle(&mut self, bundle_bytes: &[u8]) -> Result<usize, String> {
        let count = self.vfs.load_bundle_bytes(bundle_bytes)?;
        self.rebuild_engine();
        Ok(count)
    }

    pub fn load_format(&mut self, fmt_bytes: &[u8]) -> Result<(), String> {
        let snap = FormatSnapshot::from_bytes(fmt_bytes)?;
        snap.validate_primitive_ids(ferritex_vm::max_primitive_id())?;
        self.loaded_format = Some(snap);
        self.rebuild_engine();
        Ok(())
    }

    pub fn clear_format(&mut self) {
        if self.loaded_format.take().is_some() {
            self.rebuild_engine();
        }
    }

    pub fn load_tfm(&mut self, name: &str, bytes: Vec<u8>) {
        self.vfs.insert_tfm(name, bytes);
        self.rebuild_engine();
    }

    pub fn load_vf(&mut self, name: &str, bytes: Vec<u8>) {
        self.vfs.insert_vf(name, bytes);
        self.rebuild_engine();
    }

    pub fn load_pfb(&mut self, tfm_name: &str, ps_name: &str, bytes: Vec<u8>) {
        self.vfs.insert_pfb(tfm_name, ps_name, bytes);
    }

    pub fn insert_asset(&mut self, path: &str, bytes: Vec<u8>) {
        self.vfs.insert_file(path, bytes);
        self.engine.box_memo.clear();
        if path.trim().eq_ignore_ascii_case("hyphen.tex") {
            self.rebuild_engine();
        }
    }

    pub fn take_missing_assets_json(&mut self) -> &str {
        let missing = self.vfs.take_missing_assets();
        let mut out = String::with_capacity(missing.len() * 24 + 4);
        out.push('[');
        for (i, item) in missing.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push('"');
            push_json_escaped(&mut out, item);
            out.push('"');
        }
        out.push(']');
        self.last_aux_json = out;
        &self.last_aux_json
    }

    pub fn compile_cold(&mut self, source: &[u8]) -> &str {
        self.vfs.clear_missing_assets();
        let upd = self.engine.compile_cold(source, &self.vfs);
        let mut render_us = 0;
        self.last_json = serialize_live_delta_json_with_vfs(
            &upd,
            self.engine.pages(),
            Some(&self.vfs),
            &mut render_us,
        );
        &self.last_json
    }

    pub fn compile_incremental(&mut self, source: &[u8]) -> &str {
        self.vfs.clear_missing_assets();
        let upd = self.engine.compile_incremental(source, &self.vfs);
        let mut render_us = 0;
        self.last_json = serialize_live_delta_json_with_vfs(
            &upd,
            self.engine.pages(),
            Some(&self.vfs),
            &mut render_us,
        );
        &self.last_json
    }

    pub fn synctex_forward_json(&mut self, line: u32) -> &str {
        self.last_aux_json = synctex_forward_json(self.engine.pages(), line);
        &self.last_aux_json
    }

    pub fn synctex_inverse_json(&mut self, page_index: usize, x_bp: f64, y_bp: f64) -> &str {
        self.last_aux_json = synctex_inverse_json(self.engine.pages(), page_index, x_bp, y_bp);
        &self.last_aux_json
    }

    pub fn export_pdf(&mut self) -> &[u8] {
        self.last_pdf = write_pdf_with_fonts(
            self.engine.pages(),
            Some(&self.engine.fonts),
            Some(&self.vfs),
        );
        &self.last_pdf
    }

    pub fn export_synctex(&mut self, input_filename: &str) -> &[u8] {
        self.last_synctex = write_synctex(input_filename, self.engine.pages());
        &self.last_synctex
    }

    pub fn loaded_font_count(&self) -> usize {
        self.engine.fonts.loaded_real_tfms
    }

    pub fn hyphen_pattern_count(&self) -> usize {
        self.engine.hyphenation.pattern_count()
    }
}

#[no_mangle]
pub extern "C" fn ferritex_wasm_alloc(size: usize) -> *mut u8 {
    let mut buf = Vec::<u8>::with_capacity(size.max(1));
    let ptr = buf.as_mut_ptr();
    core::mem::forget(buf);
    ptr
}

/// # Safety
/// `ptr` must have been allocated via `ferritex_wasm_alloc` with `cap`.
#[no_mangle]
pub unsafe extern "C" fn ferritex_wasm_dealloc(ptr: *mut u8, cap: usize) {
    if !ptr.is_null() {
        drop(Vec::from_raw_parts(ptr, 0, cap.max(1)));
    }
}

#[no_mangle]
pub extern "C" fn ferritex_session_new() -> *mut WasmCompilerSession {
    Box::into_raw(Box::new(WasmCompilerSession::new()))
}

/// # Safety
/// `session` must be a valid pointer returned by `ferritex_session_new` (or null).
#[no_mangle]
pub unsafe extern "C" fn ferritex_session_free(session: *mut WasmCompilerSession) {
    if !session.is_null() {
        drop(Box::from_raw(session));
    }
}

/// # Safety
/// `session` must be valid and `(bundle_ptr, bundle_len)` must point to valid `FTXBND01` bytes.
#[no_mangle]
pub unsafe extern "C" fn ferritex_session_load_bundle(
    session: *mut WasmCompilerSession,
    bundle_ptr: *const u8,
    bundle_len: usize,
) -> u32 {
    let sess = &mut *session;
    let slice = core::slice::from_raw_parts(bundle_ptr, bundle_len);
    sess.load_bundle(slice).map(|n| n as u32).unwrap_or(0)
}

/// # Safety
/// `session` must be valid and `(fmt_ptr, fmt_len)` must point to valid `.rtexfmt` bytes.
#[no_mangle]
pub unsafe extern "C" fn ferritex_session_load_format(
    session: *mut WasmCompilerSession,
    fmt_ptr: *const u8,
    fmt_len: usize,
) -> u32 {
    let sess = &mut *session;
    let slice = core::slice::from_raw_parts(fmt_ptr, fmt_len);
    u32::from(sess.load_format(slice).is_ok())
}

/// # Safety
/// `session` must be a valid pointer from `ferritex_session_new`.
#[no_mangle]
pub unsafe extern "C" fn ferritex_session_clear_format(session: *mut WasmCompilerSession) {
    (*session).clear_format();
}

/// Step budget per compile; `0` (or a negative or non-finite value) means unlimited.
///
/// # Safety
/// `session` must be a valid pointer from `ferritex_session_new`.
#[no_mangle]
pub unsafe extern "C" fn ferritex_session_set_step_limit(
    session: *mut WasmCompilerSession,
    max_steps: f64,
) {
    let limit = (max_steps.is_finite() && max_steps >= 1.0).then_some(max_steps as u64);
    (*session).set_step_limit(limit);
}

/// # Safety
/// `session` and slice pointers must be valid.
#[no_mangle]
pub unsafe extern "C" fn ferritex_session_insert_asset(
    session: *mut WasmCompilerSession,
    path_ptr: *const u8,
    path_len: usize,
    data_ptr: *const u8,
    data_len: usize,
) {
    let sess = &mut *session;
    let path = String::from_utf8_lossy(core::slice::from_raw_parts(path_ptr, path_len));
    let data = core::slice::from_raw_parts(data_ptr, data_len).to_vec();
    sess.insert_asset(&path, data);
}

/// # Safety
/// `session` and slice pointers must be valid.
#[no_mangle]
pub unsafe extern "C" fn ferritex_session_insert_tfm(
    session: *mut WasmCompilerSession,
    name_ptr: *const u8,
    name_len: usize,
    data_ptr: *const u8,
    data_len: usize,
) {
    let sess = &mut *session;
    let name = String::from_utf8_lossy(core::slice::from_raw_parts(name_ptr, name_len));
    let data = core::slice::from_raw_parts(data_ptr, data_len).to_vec();
    sess.load_tfm(&name, data);
}

/// # Safety
/// `session` and slice pointers must be valid.
#[no_mangle]
pub unsafe extern "C" fn ferritex_session_insert_vf(
    session: *mut WasmCompilerSession,
    name_ptr: *const u8,
    name_len: usize,
    data_ptr: *const u8,
    data_len: usize,
) {
    let sess = &mut *session;
    let name = String::from_utf8_lossy(core::slice::from_raw_parts(name_ptr, name_len));
    let data = core::slice::from_raw_parts(data_ptr, data_len).to_vec();
    sess.load_vf(&name, data);
}

/// # Safety
/// `session` and slice pointers must be valid.
#[no_mangle]
pub unsafe extern "C" fn ferritex_session_insert_pfb(
    session: *mut WasmCompilerSession,
    tfm_ptr: *const u8,
    tfm_len: usize,
    ps_ptr: *const u8,
    ps_len: usize,
    data_ptr: *const u8,
    data_len: usize,
) {
    let sess = &mut *session;
    let tfm_name = String::from_utf8_lossy(core::slice::from_raw_parts(tfm_ptr, tfm_len));
    let ps_name = String::from_utf8_lossy(core::slice::from_raw_parts(ps_ptr, ps_len));
    let data = core::slice::from_raw_parts(data_ptr, data_len).to_vec();
    sess.load_pfb(&tfm_name, &ps_name, data);
}

/// # Safety
/// `session` must be valid. Read returned byte count from `ferritex_session_aux_json_ptr`.
#[no_mangle]
pub unsafe extern "C" fn ferritex_session_take_missing_json(
    session: *mut WasmCompilerSession,
) -> usize {
    (*session).take_missing_assets_json().len()
}

/// # Safety
/// `session` must be valid.
#[no_mangle]
pub unsafe extern "C" fn ferritex_session_loaded_tfms(
    session: *const WasmCompilerSession,
) -> u32 {
    (*session).loaded_font_count() as u32
}

/// # Safety
/// `session` must be valid.
#[no_mangle]
pub unsafe extern "C" fn ferritex_session_hyphen_patterns(
    session: *const WasmCompilerSession,
) -> u32 {
    (*session).hyphen_pattern_count() as u32
}

/// # Safety
/// `session` must be a valid pointer from `ferritex_session_new`, and `(src_ptr, src_len)` a valid slice.
#[no_mangle]
pub unsafe extern "C" fn ferritex_session_compile_cold(
    session: *mut WasmCompilerSession,
    src_ptr: *const u8,
    src_len: usize,
) -> usize {
    let sess = &mut *session;
    let slice = core::slice::from_raw_parts(src_ptr, src_len);
    sess.compile_cold(slice).len()
}

/// # Safety
/// `session` must be a valid pointer from `ferritex_session_new`, and `(src_ptr, src_len)` a valid slice.
#[no_mangle]
pub unsafe extern "C" fn ferritex_session_compile_incremental(
    session: *mut WasmCompilerSession,
    src_ptr: *const u8,
    src_len: usize,
) -> usize {
    let sess = &mut *session;
    let slice = core::slice::from_raw_parts(src_ptr, src_len);
    sess.compile_incremental(slice).len()
}

/// # Safety
/// `session` must be a valid pointer from `ferritex_session_new`.
#[no_mangle]
pub unsafe extern "C" fn ferritex_session_json_ptr(
    session: *const WasmCompilerSession,
) -> *const u8 {
    (*session).last_json.as_ptr()
}

/// # Safety
/// `session` must be valid. Read returned byte count from `ferritex_session_aux_json_ptr`.
#[no_mangle]
pub unsafe extern "C" fn ferritex_session_synctex_forward(
    session: *mut WasmCompilerSession,
    line: u32,
) -> usize {
    (*session).synctex_forward_json(line).len()
}

/// # Safety
/// `session` must be valid. Read returned byte count from `ferritex_session_aux_json_ptr`.
#[no_mangle]
pub unsafe extern "C" fn ferritex_session_synctex_inverse(
    session: *mut WasmCompilerSession,
    page_index: u32,
    x_bp: f64,
    y_bp: f64,
) -> usize {
    (*session)
        .synctex_inverse_json(page_index as usize, x_bp, y_bp)
        .len()
}

/// # Safety
/// `session` must be valid.
#[no_mangle]
pub unsafe extern "C" fn ferritex_session_aux_json_ptr(
    session: *const WasmCompilerSession,
) -> *const u8 {
    (*session).last_aux_json.as_ptr()
}

/// # Safety
/// `session` must be valid. Read returned byte count from `ferritex_session_pdf_ptr`.
#[no_mangle]
pub unsafe extern "C" fn ferritex_session_export_pdf(
    session: *mut WasmCompilerSession,
) -> usize {
    (*session).export_pdf().len()
}

/// # Safety
/// `session` must be valid.
#[no_mangle]
pub unsafe extern "C" fn ferritex_session_pdf_ptr(
    session: *const WasmCompilerSession,
) -> *const u8 {
    (*session).last_pdf.as_ptr()
}

/// # Safety
/// `session` and `(name_ptr, name_len)` must be valid.
#[no_mangle]
pub unsafe extern "C" fn ferritex_session_export_synctex(
    session: *mut WasmCompilerSession,
    name_ptr: *const u8,
    name_len: usize,
) -> usize {
    let sess = &mut *session;
    let name = String::from_utf8_lossy(core::slice::from_raw_parts(name_ptr, name_len));
    sess.export_synctex(&name).len()
}

/// # Safety
/// `session` must be valid.
#[no_mangle]
pub unsafe extern "C" fn ferritex_session_synctex_ptr(
    session: *const WasmCompilerSession,
) -> *const u8 {
    (*session).last_synctex.as_ptr()
}

#[cfg(test)]
mod tests {
    use super::*;
    use ferritex_vfs::AssetBundle;

    #[test]
    fn wasm_c_abi_lifecycle_bundle_synctex_and_pdf() {
        unsafe {
            let sess = ferritex_session_new();
            assert!(!sess.is_null());

            // 1. Hydrate an `FTXBND01` bundle over the C-ABI
            let mut bundle = AssetBundle::new();
            bundle.add_file("hyphen.tex", &b"\\patterns{hy3ph}"[..]);
            let bundle_bytes = bundle.to_bytes();
            let b_ptr = ferritex_wasm_alloc(bundle_bytes.len());
            core::ptr::copy_nonoverlapping(bundle_bytes.as_ptr(), b_ptr, bundle_bytes.len());
            let loaded = ferritex_session_load_bundle(sess, b_ptr, bundle_bytes.len());
            ferritex_wasm_dealloc(b_ptr, bundle_bytes.len());
            assert_eq!(loaded, 1);
            assert!(ferritex_session_hyphen_patterns(sess) >= 1);

            // 2. Cold compile a document referencing an external `\input{extra_sec}`
            let src = br#"\documentclass{article}
\begin{document}
\section{Pure WASM Studio}
\vspace{2mm}
\input{extra_sec}
We prove $E = mc^2$ in browser linear memory.
\end{document}
"#;
            let json_len = ferritex_session_compile_cold(sess, src.as_ptr(), src.len());
            let json_str = std::str::from_utf8(core::slice::from_raw_parts(
                ferritex_session_json_ptr(sess),
                json_len,
            ))
            .unwrap();
            assert!(json_str.contains("\"total_pages\":1"));

            // 3. Check on-demand missing asset discovery (`extra_sec.tex`)
            let miss_len = ferritex_session_take_missing_json(sess);
            let miss_json = std::str::from_utf8(core::slice::from_raw_parts(
                ferritex_session_aux_json_ptr(sess),
                miss_len,
            ))
            .unwrap();
            assert!(
                miss_json.contains("extra_sec.tex"),
                "expected missing extra_sec.tex, got {miss_json}"
            );

            // 4. Inject the missing asset and incrementally recompile with an edited `\vspace`
            let path = b"extra_sec.tex";
            let data = b"Injected dynamically from OPFS cache.\n";
            ferritex_session_insert_asset(
                sess,
                path.as_ptr(),
                path.len(),
                data.as_ptr(),
                data.len(),
            );
            let edited_src = br#"\documentclass{article}
\begin{document}
\section{Pure WASM Studio}
\vspace{6mm}
\input{extra_sec}
We prove $E = mc^2$ in browser linear memory.
\end{document}
"#;
            let inc_len =
                ferritex_session_compile_incremental(sess, edited_src.as_ptr(), edited_src.len());
            let inc_json = std::str::from_utf8(core::slice::from_raw_parts(
                ferritex_session_json_ptr(sess),
                inc_len,
            ))
            .unwrap();
            assert!(
                inc_json.contains("Injected") && inc_json.contains("OPFS"),
                "expected OPFS injected words in SVG delta, got {inc_json}"
            );

            // 5. Verify Forward & Inverse SyncTeX over C-ABI
            let fwd_len = ferritex_session_synctex_forward(sess, 6);
            let fwd_json = std::str::from_utf8(core::slice::from_raw_parts(
                ferritex_session_aux_json_ptr(sess),
                fwd_len,
            ))
            .unwrap();
            assert!(fwd_json.contains("\"found\":true"));

            let inv_len = ferritex_session_synctex_inverse(sess, 0, 120.0, 160.0);
            let inv_json = std::str::from_utf8(core::slice::from_raw_parts(
                ferritex_session_aux_json_ptr(sess),
                inv_len,
            ))
            .unwrap();
            assert!(inv_json.contains("\"found\":true"));

            // 6. Export archival PDF 1.7 & `.synctex` from linear memory
            let pdf_len = ferritex_session_export_pdf(sess);
            let pdf_bytes =
                core::slice::from_raw_parts(ferritex_session_pdf_ptr(sess), pdf_len);
            assert!(pdf_bytes.starts_with(b"%PDF-1.7"));

            let name = b"studio.tex";
            let stx_len = ferritex_session_export_synctex(sess, name.as_ptr(), name.len());
            let stx_bytes =
                core::slice::from_raw_parts(ferritex_session_synctex_ptr(sess), stx_len);
            assert!(stx_bytes.starts_with(b"SyncTeX Version:1"));

            ferritex_session_free(sess);
        }
    }
}
