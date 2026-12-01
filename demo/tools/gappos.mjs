import fs from 'node:fs';
const [wasmPath, bundlePath, texPath] = process.argv.slice(2);
const enc = new TextEncoder(), dec = new TextDecoder();
const { instance } = await WebAssembly.instantiate(fs.readFileSync(wasmPath), {});
const X = instance.exports;
const put = (b) => { const c = Math.max(b.byteLength, 1); const p = X.ferritex_wasm_alloc(c); new Uint8Array(X.memory.buffer, p, b.byteLength).set(b); return { p, c, l: b.byteLength }; };
const s = X.ferritex_session_new();
const bb = put(fs.readFileSync(bundlePath)); X.ferritex_session_load_bundle(s, bb.p, bb.l);
const lines = fs.readFileSync(texPath, 'utf8').split('\n');
const V = lines.findIndex((l) => /^\\vspace\{/.test(l));
let pi = V - 1; while (!lines[pi].trim()) pi--; let ni = V + 1; while (!lines[ni].trim()) ni++;
const PL = pi + 1, NL = ni + 1;
console.log('vspace line', V + 1, 'prev', PL, 'next', NL);
const pages = [];
for (const v of [-10, 0, 12, 60, 100, 110, 120, 130, 140, 150, 160]) {
  const L = lines.slice(); L[V] = `\\vspace{${v.toFixed(1)}mm}`;
  const a = put(enc.encode(L.join('\n')));
  const n = X.ferritex_session_compile_incremental(s, a.p, a.l);
  const d = JSON.parse(dec.decode(new Uint8Array(X.memory.buffer, X.ferritex_session_json_ptr(s), n)));
  for (const p of d.dirty_pages) pages[p.index] = p.svg; pages.length = d.stats.total_pages;
  const where = (line) => { const out = []; pages.forEach((svg, i) => { const ys = [...svg.matchAll(new RegExp(`<text x="([\\d.]+)" y="([\\d.]+)"[^>]*data-line="${line}"`, 'g'))].map((m) => +m[2]); if (ys.length) out.push(`p${i + 1}:${Math.min(...ys)}-${Math.max(...ys)}`); }); return out.join(' '); };
  const pn = pages.map((svg) => { const ys = [...svg.matchAll(/<text x="[\d.]+" y="([\d.]+)"/g)].map((m) => +m[1]); return Math.max(...ys); });
  console.log(`v=${v} pages=${d.stats.total_pages} resumed=${d.stats.resumed_from_page} rebuilt=${d.dirty_pages.map((p) => p.index + 1)} prev[${where(PL)}] next[${where(NL)}] maxY=${pn.join(',')}`);
}
