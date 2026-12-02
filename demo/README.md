# Ferritex live vspace demo

Live at https://ferritex-live.pages.dev (public; kept out of search engines by a `noindex`
meta tag, an `X-Robots-Tag` header and `robots.txt`). Hosted as the Cloudflare Pages project
`ferritex-live`.

The page loads the Ferritex WebAssembly engine (`../web/ferritex_wasm.wasm`) and its font
bundle (`../web/texlive-core.ftxbundle`) and compiles `demo.tex` in the browser. A slider
sets the one `\vspace{<n>mm}` in section 3; every move runs
`ferritex_session_compile_incremental` and redraws the pages it reports as dirty. When the
slider stops, a second engine instance compiles the same source cold and the page says
whether every page matches (SVG compared with `data-line` attributes stripped).

## Files

| File | What |
|---|---|
| `demo.tex` | The document. Exactly one `\vspace{<n>mm}` on a line of its own; must not contain `</` or `@@` (it is embedded in a `<script>` block). |
| `page.tpl.html` | The page; `@@TEX@@` is replaced by `demo.tex`. |
| `build.py` | Writes `site/`: the page, engine and bundle copied from `../web`, Latin Modern OpenType fonts from `/usr/share/texmf/fonts/opentype/public` (GUST Font License, files unmodified; the optical sizes 5-17pt match the TFMs LaTeX uses at each size), `robots.txt`, `_headers`. |
| `tools/wasmcheck.mjs` | Runs the engine in Node outside a browser. With `sweep` it moves the gap over the whole slider range and compares each incremental result with a cold compile. |
| `tools/gappos.mjs` | Prints on which page and at which height the paragraphs around the gap land for a set of gap values. |

## Build and deploy

```sh
cd demo
python3 -I build.py
wrangler pages deploy ./site --project-name ferritex-live --branch main
```

If the engine changes, rebuild `../web/ferritex_wasm.wasm` first; `build.py` copies whatever is there.

## Check before deploying a changed document

```sh
systemd-run --user --scope -q -p MemoryMax=3G -p MemorySwapMax=0 \
  node tools/wasmcheck.mjs ../web/ferritex_wasm.wasm ../web/texlive-core.ftxbundle demo.tex /tmp/x sweep
```

On 2026-12-02 with the current `demo.tex` and engine: 723 slider positions from -10 to 170 mm,
0 mismatches against a cold compile, incremental compile median 0.46 ms in Node (p95 2.3 ms).

The document avoids constructs where the 2026-12-01 review found incremental results that differ
from a cold compile: list items, theorems or floats that straddle a page break, cross-references,
`\input` files, and more than one edit per update. Re-run the sweep after any change to `demo.tex`.
The memory cap matters: some inputs make the engine allocate without bound.
