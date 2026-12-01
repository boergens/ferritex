// Ferritex Pure-WASM WebWorker + Origin Private File System (OPFS) Asset Manager
// Zero external dependencies — communicates directly with `ferritex_wasm.wasm` C-ABI.

const textEncoder = new TextEncoder();
const textDecoder = new TextDecoder();

class OpfsAssetCache {
  constructor() {
    this.memFallback = new Map();
    this.dirPromise = null;
    this.opfsAvailable = false;
    this.opfsHits = 0;
    this.httpFetches = 0;
  }

  async _getDir() {
    if (this.dirPromise !== null) return this.dirPromise;
    this.dirPromise = (async () => {
      try {
        if (self.navigator && self.navigator.storage && self.navigator.storage.getDirectory) {
          const root = await self.navigator.storage.getDirectory();
          const dir = await root.getDirectoryHandle('ferritex-opfs-v1', { create: true });
          this.opfsAvailable = true;
          return dir;
        }
      } catch (_) {
        this.opfsAvailable = false;
      }
      return null;
    })();
    return this.dirPromise;
  }

  _safeKey(key) {
    return key.replace(/[^a-zA-Z0-9._-]/g, '_');
  }

  async read(key) {
    if (this.memFallback.has(key)) {
      this.opfsHits++;
      return { bytes: this.memFallback.get(key), source: this.opfsAvailable ? 'opfs' : 'mem' };
    }
    const dir = await this._getDir();
    if (dir) {
      try {
        const fh = await dir.getFileHandle(this._safeKey(key), { create: false });
        const file = await fh.getFile();
        if (file.size > 0) {
          const buf = new Uint8Array(await file.arrayBuffer());
          this.memFallback.set(key, buf);
          this.opfsHits++;
          return { bytes: buf, source: 'opfs' };
        }
      } catch (_) {
        // Cache miss in OPFS
      }
    }
    return null;
  }

  async write(key, uint8) {
    this.memFallback.set(key, uint8);
    const dir = await this._getDir();
    if (dir) {
      try {
        const fh = await dir.getFileHandle(this._safeKey(key), { create: true });
        if (fh.createWritable) {
          const writable = await fh.createWritable();
          await writable.write(uint8);
          await writable.close();
        } else if (fh.createSyncAccessHandle) {
          const syncHandle = await fh.createSyncAccessHandle();
          syncHandle.truncate(0);
          syncHandle.write(uint8, { at: 0 });
          syncHandle.flush();
          syncHandle.close();
        }
      } catch (_) {
        // Ignore OPFS quota/lock errors; in-memory fallback remains populated
      }
    }
  }

  async getOrFetch(cacheKey, url) {
    const cached = await this.read(cacheKey);
    if (cached) return cached;
    const resp = await fetch(url);
    if (!resp.ok) return null;
    const bytes = new Uint8Array(await resp.arrayBuffer());
    this.httpFetches++;
    await this.write(cacheKey, bytes);
    return { bytes, source: 'http' };
  }
}

const cache = new OpfsAssetCache();
const missing404 = new Set();
let wasmExports = null;
let sessionPtr = 0;

function writeToWasm(uint8) {
  const len = Math.max(uint8.byteLength, 1);
  const ptr = wasmExports.ferritex_wasm_alloc(len);
  new Uint8Array(wasmExports.memory.buffer, ptr, uint8.byteLength).set(uint8);
  return { ptr, cap: len, len: uint8.byteLength };
}

function freeWasm(alloc) {
  wasmExports.ferritex_wasm_dealloc(alloc.ptr, alloc.cap);
}

function readWasmUtf8(ptr, len) {
  if (!len) return '';
  const slice = new Uint8Array(wasmExports.memory.buffer, ptr, len);
  return textDecoder.decode(slice);
}

async function instantiateWasm(wasmUrl) {
  const resp = await fetch(wasmUrl);
  if (!resp.ok) {
    throw new Error(`WASM fetch failed (${resp.status})`);
  }
  if (WebAssembly.instantiateStreaming) {
    try {
      const cloned = resp.clone();
      const { instance } = await WebAssembly.instantiateStreaming(cloned, {});
      return instance.exports;
    } catch (_) {
      // Fallback if Content-Type header wasn't application/wasm
    }
  }
  const bytes = await resp.arrayBuffer();
  const { instance } = await WebAssembly.instantiate(bytes, {});
  return instance.exports;
}

async function resolveMissingAssets() {
  let resolvedCount = 0;
  for (let pass = 0; pass < 2; pass++) {
    const missLen = wasmExports.ferritex_session_take_missing_json(sessionPtr);
    const missJson = readWasmUtf8(wasmExports.ferritex_session_aux_json_ptr(sessionPtr), missLen);
    let missingList = [];
    try {
      missingList = JSON.parse(missJson);
    } catch (_) {
      missingList = [];
    }
    const candidates = missingList.filter((p) => p && !missing404.has(p));
    if (candidates.length === 0) break;

    let passResolved = 0;
    for (const assetPath of candidates) {
      const encoded = assetPath.split('/').map(encodeURIComponent).join('/');
      const fetched = await cache.getOrFetch(`vfs:${assetPath}`, `/vfs/${encoded}`);
      if (!fetched) {
        missing404.add(assetPath);
        continue;
      }
      const nameBytes = textEncoder.encode(assetPath);
      const nameAlloc = writeToWasm(nameBytes);
      const dataAlloc = writeToWasm(fetched.bytes);
      if (assetPath.endsWith('.tfm')) {
        wasmExports.ferritex_session_insert_tfm(
          sessionPtr,
          nameAlloc.ptr,
          nameAlloc.len,
          dataAlloc.ptr,
          dataAlloc.len
        );
      } else if (assetPath.endsWith('.vf')) {
        wasmExports.ferritex_session_insert_vf(
          sessionPtr,
          nameAlloc.ptr,
          nameAlloc.len,
          dataAlloc.ptr,
          dataAlloc.len
        );
      } else {
        wasmExports.ferritex_session_insert_asset(
          sessionPtr,
          nameAlloc.ptr,
          nameAlloc.len,
          dataAlloc.ptr,
          dataAlloc.len
        );
      }
      freeWasm(nameAlloc);
      freeWasm(dataAlloc);
      passResolved++;
      resolvedCount++;
    }
    if (passResolved === 0) break;
  }
  return resolvedCount;
}

self.onmessage = async (ev) => {
  const msg = ev.data;
  try {
    if (msg.type === 'init') {
      const t0 = performance.now();
      wasmExports = await instantiateWasm(msg.wasmUrl || '/ferritex_wasm.wasm');
      sessionPtr = wasmExports.ferritex_session_new();

      let bundleSource = 'none';
      let bundleBytes = 0;
      let bundleEntries = 0;
      const bundleRes = await cache.getOrFetch(
        'texlive-core.ftxbundle',
        msg.bundleUrl || '/texlive-core.ftxbundle'
      );
      if (bundleRes && bundleRes.bytes.byteLength > 0) {
        bundleSource = bundleRes.source;
        bundleBytes = bundleRes.bytes.byteLength;
        const bAlloc = writeToWasm(bundleRes.bytes);
        bundleEntries = wasmExports.ferritex_session_load_bundle(sessionPtr, bAlloc.ptr, bAlloc.len);
        freeWasm(bAlloc);
      }

      const loadedTfms = wasmExports.ferritex_session_loaded_tfms(sessionPtr);
      const hyphenPatterns = wasmExports.ferritex_session_hyphen_patterns(sessionPtr);
      self.postMessage({
        type: 'ready',
        bootMs: performance.now() - t0,
        bundleSource,
        bundleBytes,
        bundleEntries,
        loadedTfms,
        hyphenPatterns,
        opfsAvailable: cache.opfsAvailable,
      });
      return;
    }

    if (!wasmExports || !sessionPtr) {
      throw new Error('WASM session not initialized');
    }

    if (msg.type === 'compile') {
      const srcBytes = textEncoder.encode(msg.source || '');
      const srcAlloc = writeToWasm(srcBytes);

      const t0 = performance.now();
      let jsonLen = msg.cold
        ? wasmExports.ferritex_session_compile_cold(sessionPtr, srcAlloc.ptr, srcAlloc.len)
        : wasmExports.ferritex_session_compile_incremental(sessionPtr, srcAlloc.ptr, srcAlloc.len);
      let engineMs = performance.now() - t0;

      // On-demand Tectonic-style OPFS/HTTP fetch for missing figures, .bbl, \input, or .tfm
      const newlyFetched = await resolveMissingAssets();
      if (newlyFetched > 0) {
        const t1 = performance.now();
        jsonLen = wasmExports.ferritex_session_compile_cold(sessionPtr, srcAlloc.ptr, srcAlloc.len);
        engineMs = performance.now() - t1;
      }
      freeWasm(srcAlloc);

      const jsonStr = readWasmUtf8(wasmExports.ferritex_session_json_ptr(sessionPtr), jsonLen);
      const payload = JSON.parse(jsonStr);
      self.postMessage({
        type: 'delta',
        id: msg.id,
        engineMs,
        newlyFetched,
        payload,
        opfs: {
          available: cache.opfsAvailable,
          hits: cache.opfsHits,
          httpFetches: cache.httpFetches,
          loadedTfms: wasmExports.ferritex_session_loaded_tfms(sessionPtr),
          hyphenPatterns: wasmExports.ferritex_session_hyphen_patterns(sessionPtr),
        },
      });
      return;
    }

    if (msg.type === 'synctex_forward') {
      const len = wasmExports.ferritex_session_synctex_forward(sessionPtr, msg.line >>> 0);
      const rect = JSON.parse(
        readWasmUtf8(wasmExports.ferritex_session_aux_json_ptr(sessionPtr), len)
      );
      self.postMessage({ type: 'synctex_forward_result', rect });
      return;
    }

    if (msg.type === 'synctex_inverse') {
      const len = wasmExports.ferritex_session_synctex_inverse(
        sessionPtr,
        msg.pageIndex >>> 0,
        Number(msg.xBp),
        Number(msg.yBp)
      );
      const loc = JSON.parse(
        readWasmUtf8(wasmExports.ferritex_session_aux_json_ptr(sessionPtr), len)
      );
      self.postMessage({ type: 'synctex_inverse_result', loc });
      return;
    }

    if (msg.type === 'export_pdf') {
      const t0 = performance.now();
      const pdfLen = wasmExports.ferritex_session_export_pdf(sessionPtr);
      const pdfPtr = wasmExports.ferritex_session_pdf_ptr(sessionPtr);
      const copy = new Uint8Array(pdfLen);
      copy.set(new Uint8Array(wasmExports.memory.buffer, pdfPtr, pdfLen));
      self.postMessage(
        { type: 'pdf_ready', buffer: copy.buffer, pdfMs: performance.now() - t0 },
        [copy.buffer]
      );
      return;
    }

    if (msg.type === 'export_synctex') {
      const nameBytes = textEncoder.encode(msg.filename || 'manuscript.tex');
      const nameAlloc = writeToWasm(nameBytes);
      const stxLen = wasmExports.ferritex_session_export_synctex(
        sessionPtr,
        nameAlloc.ptr,
        nameAlloc.len
      );
      freeWasm(nameAlloc);
      const stxPtr = wasmExports.ferritex_session_synctex_ptr(sessionPtr);
      const copy = new Uint8Array(stxLen);
      copy.set(new Uint8Array(wasmExports.memory.buffer, stxPtr, stxLen));
      self.postMessage({ type: 'synctex_file_ready', buffer: copy.buffer }, [copy.buffer]);
      return;
    }
  } catch (err) {
    self.postMessage({
      type: 'error',
      message: err && err.message ? err.message : String(err),
    });
  }
};
