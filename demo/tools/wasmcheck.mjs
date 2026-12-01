// Drive the shipped Ferritex wasm the way the demo page will, outside a browser.
// usage: node wasmcheck.mjs <wasm> <bundle> <demo.tex> <outdir> [sweep]
import fs from 'node:fs';

const [wasmPath, bundlePath, texPath, outDir, mode] = process.argv.slice(2);
const enc = new TextEncoder();
const dec = new TextDecoder();
const { instance } = await WebAssembly.instantiate(fs.readFileSync(wasmPath), {});
const X = instance.exports;

function put(bytes) {
  const cap = Math.max(bytes.byteLength, 1);
  const ptr = X.ferritex_wasm_alloc(cap);
  new Uint8Array(X.memory.buffer, ptr, bytes.byteLength).set(bytes);
  return { ptr, cap, len: bytes.byteLength };
}
function free(a) { X.ferritex_wasm_dealloc(a.ptr, a.cap); }
function str(ptr, len) { return len ? dec.decode(new Uint8Array(X.memory.buffer, ptr, len)) : ''; }

function newSession() {
  const s = X.ferritex_session_new();
  const b = put(fs.readFileSync(bundlePath));
  const n = X.ferritex_session_load_bundle(s, b.ptr, b.len);
  free(b);
  return { s, entries: n };
}
function compile(sess, src, cold) {
  const a = put(enc.encode(src));
  const t0 = performance.now();
  const len = cold ? X.ferritex_session_compile_cold(sess.s, a.ptr, a.len)
                   : X.ferritex_session_compile_incremental(sess.s, a.ptr, a.len);
  const ms = performance.now() - t0;
  free(a);
  const json = JSON.parse(str(X.ferritex_session_json_ptr(sess.s), len));
  const mlen = X.ferritex_session_take_missing_json(sess.s);
  const missing = JSON.parse(str(X.ferritex_session_aux_json_ptr(sess.s), mlen) || '[]');
  return { ms, json, missing };
}

const template = fs.readFileSync(texPath, 'utf8');
const withV = (mm) => template.replace(/\\vspace\{[-0-9.]+mm\}/, `\\vspace{${mm.toFixed(1)}mm}`);
fs.mkdirSync(outDir, { recursive: true });

const A = newSession();
console.log('bundle entries', A.entries, 'tfms', X.ferritex_session_loaded_tfms(A.s), 'patterns', X.ferritex_session_hyphen_patterns(A.s));
const V0 = Number(process.env.V ?? 12);
const first = compile(A, withV(V0), true);
console.log('cold ms', first.ms.toFixed(2), 'stats', JSON.stringify(first.json.stats), 'missing', JSON.stringify(first.missing), 'diags', JSON.stringify(first.json.diagnostics));
for (const p of first.json.dirty_pages) fs.writeFileSync(`${outDir}/page${p.index + 1}.svg`, p.svg);

if (mode === 'sweep') {
  // incremental session A follows the slider; a fresh session B compiles each value cold
  const pagesA = [];
  for (const p of first.json.dirty_pages) pagesA[p.index] = p.svg;
  const norm = (svg) => svg.replace(/ data-line="\d+"/g, '');
  let mism = 0, steps = 0; const times = [];
  const values = [];
  for (let v = 12; v <= 170; v += 0.5) values.push(v);
  for (let v = 170; v >= -10; v -= 0.5) values.push(v);
  for (let v = -10; v <= 12; v += 0.5) values.push(v);
  const B = newSession();
  for (const v of values) {
    const r = compile(A, withV(v), false);
    times.push(r.ms);
    for (const p of r.json.dirty_pages) pagesA[p.index] = p.svg;
    pagesA.length = r.json.stats.total_pages;
    const c = compile(B, withV(v), true);
    const pagesB = [];
    for (const p of c.json.dirty_pages) pagesB[p.index] = p.svg;
    steps++;
    const bad = [];
    for (let i = 0; i < Math.max(pagesA.length, pagesB.length); i++) {
      if (norm(pagesA[i] || '') !== norm(pagesB[i] || '')) bad.push(i + 1);
    }
    if (bad.length) { mism++; if (mism <= 8) console.log(`v=${v} mismatch pages ${bad} (inc pages ${pagesA.length}, cold ${pagesB.length}) stats ${JSON.stringify(r.json.stats)}`); }
  }
  times.sort((a, b) => a - b);
  console.log(`steps ${steps} mismatches ${mism} | incremental ms p50 ${times[times.length >> 1].toFixed(2)} p95 ${times[Math.floor(times.length * 0.95)].toFixed(2)} max ${times[times.length - 1].toFixed(2)}`);
}
