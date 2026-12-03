# Ferritex

Ferritex is a TeX/LaTeX engine written from scratch in Rust, with no external crates. Its goal is
an engine that is **faithful to pdfTeX/pdflatex**, **heavily multi-core on large documents**, and
**instantaneous on edits**, recompiling from per-page copy-on-write checkpoints in a few
milliseconds instead of starting over.

Live demo: <https://ferritex-live.pages.dev> (WebAssembly build running in the browser).
Contributors (human or AI) start with [HANDOVER.md](HANDOVER.md): engineering rules, architecture
map, verification tools, and the prioritized work queue.

## What works today

Measured on 2026-12-03 on Linux (`cargo build --release`):

- **TeX core & line breaking:** TeX's expansion (`\csname`, `\edef`, `\meaning`, conditionals),
  save stack, boxes, integer/dimension arithmetic, e-TeX expressions, and capacity limits.
  **363 of 365** plain-TeX differential cases match pdfTeX (`crates/ferritex-layout/tests/texcore/`).
  Knuth–Plass line breaking with TFM ligatures, kerns, and hyphenation reconstitution matches
  pdflatex on **54 of 54** paragraphs across four line widths (`tools/compare_linebreaks.py`).
- **Math & native LaTeX layer:** Appendix G math layout reproduces **1,031** pdfTeX math glyphs
  within `0.05pt` (`tests/math_positions.rs`). Every LaTeX length, skip, counter, and allocator
  register has its own dedicated slot (`246/246` checks in `tests/native_semantics.rs`),
  `ClassProfile` matches all 11 page-geometry registers within `0.02pt` across **132 of 136**
  class/package configurations, rich `\maketitle` supports math and font styles, and paper-local
  `.sty`/`.cls` files execute safely through the VM.
- **Synthetic & real-world benchmarks:**
  - **30-paper synthetic corpus (`ferritex corpus --count 30 --with-pdflatex`):** **30/30 (100%)**
    pass against pdflatex with exact page counts, `30/30` `incremental == cold`, median cold CLI
    build **19.5 ms** (**51× faster** than pdflatex), and worst incremental edit+SVG **5.6 ms**.
  - **2,491 arXiv + Hugging Face papers (`tools/bench_arxiv.py`):** **0 crashes**, **0 timeouts**,
    max build time **819 ms**, median **109.6 ms** (**13.9× faster** than pdflatex); on the 361
    pdflatex-compilable reference papers: median word recall/precision **0.918 / 0.930**, exact
    page count **27.1%** (**30.6%** on zero-error builds), within ±1 page **54.8%** (**59.3%** on
    zero-error builds), and strict pass **8/361 (2.2%)**. Silent native-layer simplifications are
    logged and counted as `approximations` rather than hidden.
- **Multi-core large-document compilation & incremental live preview:**
  - Second-pass cross-reference builds (`>= 12` pages) shard across CPU cores from Pass-1 COW
    checkpoints with 128-bit `state_hash` verification and early-cutoff stitching (`100%`
    bit-identical to serial builds).
  - PDF XObject `/Resources` indexing, multi-megabyte PNG deflate, two-phase page content-stream
    generation + compression, SVG page rendering, and SyncTeX generation all scale across cores via
    a bounded, panic-free worker pool (`ferritex_core::parallel`).
  - A **280-page (465-section) monograph** compiles cold in **293 ms** (2 passes), writes a 1.7 MB
    PDF in **18.4 ms**, renders all 280 SVG pages in **4.0 ms**, and writes SyncTeX in **1.5 ms**
    (`ferritex bench`). Mid-document single-word edits recompile in **~1.5 ms**.

## Known gaps

- **Complex tables & transforms** (ranked in `bench_arxiv.py` §2b): `tabular` vertical rules (`|`),
  `\multirow` row spans, partial `\cline`/`\cmidrule` spans, wrapped `p{}`/`X` paragraph columns,
  true small-caps (`cmcsc10`), and arbitrary-angle `\rotatebox` are approximated and logged.
- **TeX core & page builder edge cases:** general `\insert`/`\output` routines, `\vspace` in
  horizontal mode (`\vadjust`), and two `texcore` cases (`param_char_other`, `write_deferred`).
- **TeX Live paths:** `ferritex-vfs` currently indexes Debian/Ubuntu TeX Live paths
  (`/usr/share/texlive`, `/var/lib/texmf`); `kpsewhich` fallback is planned.

## Building

Rust (stable) and a TeX Live installation are needed:

```sh
cargo build --release                        # target/release/ferritex
cargo test --release --workspace --no-fail-fast

target/release/ferritex build examples/arxiv_ml_twocol.tex
target/release/ferritex bench
target/release/ferritex corpus --count 30 --with-pdflatex
```

WebAssembly build and browser font bundle:

```sh
rustup target add wasm32-unknown-unknown
cargo build --release -p ferritex-wasm --target wasm32-unknown-unknown
cp target/wasm32-unknown-unknown/release/ferritex_wasm.wasm web/
target/release/ferritex bundle -o web/texlive-core.ftxbundle
```

## Crate layout

| Crate | Responsibility |
|---|---|
| `ferritex-core` | Fixed-point arithmetic, COW `Eqtb` & dedicated registers, formats (`FTXFMT07`), bounded parallel runtime (`parallel.rs`), hyphenation, deflate & image codecs |
| `ferritex-vfs` | TeX Live `ls-R` index, paper-local file access (`read_local_file`), asset bundles |
| `ferritex-fonts` | TFM, VF and Type 1 font parsing and optical design-size resolution |
| `ferritex-vm` | TeX lexer, macro expansion, primitives, math parser, TikZ subset, modular native LaTeX layer (`vm/latex/`), local `.sty`/`.cls` loader |
| `ferritex-layout` | Knuth–Plass line breaking, Appendix G math, page builder, rich `\maketitle`, COW checkpoints, incremental & multi-core parallel Pass-2 engine (`engine/parallel.rs`) |
| `ferritex-render` | Multi-core SVG page & live-delta rendering, parallel SyncTeX |
| `ferritex-pdf` | Multi-core PDF writer, embedded PDF `/Resources` cloner, Type 1 subsetting, `ToUnicode` |
| `ferritex-wasm` | WebAssembly C ABI |
| `ferritex-cli` | `ferritex` CLI (`build`, `bench`, `corpus`, `initex`, `bundle`, `serve`) |

## License

MIT; see [LICENSE](LICENSE).
