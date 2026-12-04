# Handover: continuing work on Ferritex

Updated 2026-12-03 on `main`. Read this file, then `README.md`, then skim `git log` (commit
bodies state what changed, why, and before → after measurements).

## 1. What this is and where it stands

Ferritex is a TeX/LaTeX engine in Rust with no external crates (`crates/`, MIT licence,
<https://github.com/boergens/ferritex>). The owner's goal: **extremely fast and full-featured**,
with output that matches pdfTeX/pdflatex closely, multi-core parallel compilation on large
documents, and edits recompiled in milliseconds.

Measured on 2026-12-03 (Linux, release build):

| Check | Result |
|---|---|
| TeX core vs pdfTeX (`crates/ferritex-layout/tests/texcore/`) | 363 of 365 small plain-TeX cases identical (known failures: `param_char_other`, `write_deferred`) |
| Line breaking vs pdflatex (`tools/compare_linebreaks.py`) | 54 of 54 real paragraphs break identically at 390, 345, 250 and 200pt |
| Math vs pdflatex (`crates/ferritex-layout/tests/math_positions.rs`) | 1031 pdfTeX glyphs reproduced within 0.05pt |
| Native LaTeX semantics vs pdflatex (`crates/ferritex-layout/tests/native_semantics.rs`) | 246 of 246 register, counter, box, `\settowidth` and `\phantom` checks match pdflatex + `incremental == cold` |
| Class & `geometry` registers vs pdflatex (`ClassProfile`) | 132 of 136 class/option/package cases match all 11 layout registers within 0.02pt |
| 30-paper synthetic corpus (`ferritex corpus --count 30 --with-pdflatex`) | **30 / 30 (100.0%) PASS**, 30/30 exact pages, 30/30 `incremental == cold` (layout & spans), median 19.5 ms (51× faster than pdflatex), worst edit+SVG 5.6 ms |
| `ferritex bench` (28-page + 280-page monograph) | **8 / 8 PASS**: 28p CLI 44.0 ms (11.5× vs pdflatex), 14/14 `incremental == cold`, 28p SVG 1.3 ms; **280p monograph**: 293 ms parallel 2-pass compile, 18.4 ms PDF, 4.0 ms SVG, 1.5 ms SyncTeX |
| 2,491 real arXiv + Hugging Face papers (`tools/bench_arxiv.py --pdflatex-sample 400`) | **Fidelity (`n=361` pdflatex refs):** strict pass **8/361 (2.2%)**, median recall/precision **0.918 / 0.930**, exact pages **98/361 (27.1%)** (**30.6%** on error-free builds), within ±1 page **198/361 (54.8%)** (**59.3%** on error-free builds). **Robustness (`n=2,491`):** **0 crashes**, **0 timeouts**, max wall **819 ms**, p50 **109.6 ms** (13.9× faster than pdflatex), zero-error **2,018/2,491 (81.0%)**, median **5** logged approximations/paper |
| Real LaTeX format boot | `ferritex initex pdflatex.ini` boots `latex.ltx` + `expl3` in **9.9 s** (`FTXFMT07`, reload 13.8 ms) |

### Architectural direction (owner decision, 2026-12-04; supersedes 2026-12-03)

1. **The real class and package definitions define LaTeX.** latex.ltx, the `.cls`/`.sty` files
   (TeX Live's and the paper's own) are what a document means; Ferritex must run them rather than
   replace them. A 10-paper deep dive on fresh arXiv papers (2026-12-04, §1a) showed that nearly
   every intent error came from native code standing in for a definition it did not match.
2. **Speed comes from caching and guarded fast paths, not from replacement.**
   - Cache the state after the preamble (class + packages + options) as a format/checkpoint keyed
     by a hash of the preamble and of every file it read. First build of a template ~0.5 s, every
     later build reloads in ~15 ms (a dumped LaTeX format reloads in 15 ms today).
   - Native Rust implementations become *fast paths*: one is bound to a macro only while the
     macro's current definition equals the body it implements (hash guard at `\def` time). A class
     that redefines `\@startsection`, `\@makecaption`, ... gets its own definition interpreted.
     Each fast path is tested against the interpreter on the same input.
3. **No 8-bit `inputenc` byte hacks.**
4. **Measure fidelity honestly and count approximations** (`vm.approximate`), including packages
   and options that are ignored. Score by word positions against pdflatex, not page counts.

### 1a. Deep dive 2026-12-04: 10 random arXiv papers (2612.05834 ... 2612.06285)

Pages matched exactly in 3/10 (19/20 on the tuned `problematic-20` set). Root causes, by reach:

- **Name-based class/package dispatch overrides intent.** Known class names never read the shipped
  `.cls` (iopart's `\eqnobysec` undefined); unknown local classes > 24 KiB
  (`MAX_LOCAL_CLS_BYTES`, `local_files.rs`) silently become article (sn-jnl; 124/178 local classes
  in the corpus); after running a local class, ~90 `PROTECTED_STRUCTURAL_CMDS` are put back over
  its definitions; jheppub/acl.sty are replaced by hard-coded older layouts.
- **Strings instead of token lists/boxes:** theorem notes, `\item[..]` labels, `\@author`,
  `\setlength` values (`\setlength{\x}{\macro}` = 0pt), accents outside a fixed table.
- **Tables split on raw `&`/`\\` before expansion** (`\ifdefined...\fi` across rows fails); cells
  are flat segment lists (a `\setbox` in a cell is typeset); invented auto-shrink of wide tables.
- **Hand-numbered private registers:** `CITE_STATE_REG` (references.rs) = `CAPTION_PAGESTYLE_FLAGS`
  = 4282 (`\pagestyle{plain}` turns amsart citations into "(1)", `\bibliographystyle` shrinks
  captions).
- **Fixed font slots, not NFSS** (no small caps, `times` leaves sans/tt, no OpenType/fontspec).
- **Non-TeX heuristics tuned to benchmark papers** (36pt emergency-stretch retry in
  `paragraphs.rs`, table auto-shrink in `engine/tables.rs`). The 2,491-paper corpus has only
  2016-2020 papers.

### 1b. Pure LaTeX / TeX mode (`ferritex initex <ini> --pure`)

`--pure` dumps a format (`<name>+pure`) without the native LaTeX layer and with pdfTeX's
INITEX parameter values, and sets `CountReg::TEX_OUTPUT_ROUTINE`: pages are then made by TeX's
own page builder and `\output` (`crates/ferritex-layout/src/engine/tex_output.rs`), not by
the native page builder. Status 2026-12-04:

- Done: build_page/fire_up/`\box255`/`\outputpenalty`/dead cycles/`\end` (§980-1028, §1054,
  §1100), `\shipout` (§638), faithful `vpack` (§668), `\vsplit` (§968-977), box registers that
  keep their lists (`\unvbox`, `\unhbox`), deferred `\write` whatsits (§1341, §1366),
  `\prevdepth` assignments, global `\deadcycles`/`\insertpenalties`/`\pagegoal`...
- Measured: plain TeX (`\input pdftexconfig \input plain` as `--pure`) on 55 GPL paragraphs:
  2718/2718 words at pdftex's positions, same 4 pages. A one-paragraph article with real
  latex.ltx + article.cls: identical to pdflatex (incl. the page number).
- Next blockers, in order:
  1. **`\halign` is a native table parser** (`parse_halign_body`, `vm/dispatch.rs`), not
     tex.web §768-812: LaTeX's `tabular`/`array`/`eqnarray`, amsmath `align`, and the author
     block of `\maketitle` run into it (the job silently stops).
  2. **`\insert`** (only class 254 as a native footnote) and **marks** (`\topmark` etc.).
  3. **Math is parsed natively**, not executed in math mode ("invalid in math mode" errors).
  4. Smaller: `trivlist`/`center` "missing `\item`"; `\leaders` dropped; `\discretionary`
     pre/post text; incremental and parallel builds fall back to a serial cold build.

## 2. Rules that keep this project healthy

1. **Measure against pdflatex; never trust memory of TeX's behaviour.** Extract exact numbers from
   pdfTeX using `\showlists` / `\showbox` (`\showboxdepth=2 \showboxbreadth=1000`,
   `max_print_line=3000 pdflatex ...`), `\typeout{\the\leftmargini}`, `tftopl <font>.tfm`, and
   `tools/compare_words.py`. Read `latex.ltx`, `article.cls`, `size10.clo`, and woven `tex.web` /
   `pdftex.web` (`/usr/share/doc/texlive-doc/generic/knuth-pdf/`).
2. **Cap memory for every run of the engine, a test binary, or a probe.** Use
   `systemd-run --user --scope -q -p MemoryMax=10G -p MemorySwapMax=0 cargo test ...` and a `4G`
   scope for single runs. All scoped multi-threading goes through `ferritex_core::parallel`
   (`<= 12` process-wide background workers, `1 MiB` data-parallel stacks, synchronous fallback on
   thread-spawn error) so tight `RLIMIT_AS` sandboxes never panic.
3. **Commit only when `cargo test --release --workspace --no-fail-fast` passes with 0 warnings**
   (and check `cargo build --release -p ferritex-wasm --target wasm32-unknown-unknown` when
   touching `#[cfg(not(target_arch = "wasm32"))]` code; `cargo build --release` rebuilds the CLI).
4. **Check `incremental == cold` and `parallel == serial`** after touching the engine, VM state,
   or checkpoints: `incremental_fuzz`, `parallel_compile`, `native_semantics`, `bench`, and
   `corpus --count 30 --with-pdflatex`.
5. **Commit messages:** short subject, body stating what changed, why, and before → after
   measurements, ending with `Co-Authored-By:`. After script-generated edits, read `git diff` for
   unintended removals.
6. **Shared registries:**
   - Append new `PrimId` variants strictly at the end of `enum PrimId` in
     `crates/ferritex-vm/src/vm/prims.rs` (update `PrimId::LAST`; `< 64` names per `PrimId`).
   - Allocate engine-private registers in `crates/ferritex-core/src/eqtb.rs` above `4096` and
     below `TOTAL_SLOTS <= HIGH_REG_BASE (8192)` — never inside the e-TeX user range `0..4096`.
     Bump `FORMAT_VERSION` in `crates/ferritex-core/src/format.rs` whenever format contents change.

## 3. Build, test, measure

```sh
cargo build --release                       # target/release/ferritex (cargo test does not rebuild it)
cargo test --release --workspace --no-fail-fast
cargo build --release -p ferritex-wasm --target wasm32-unknown-unknown
target/release/ferritex build doc.tex [-o out.pdf] [--synctex] [--fmt x.rtexfmt]
target/release/ferritex bench               # 28p + 280p monograph: speed, incremental == cold, vs pdflatex
target/release/ferritex corpus --count 30 --with-pdflatex --out-dir /tmp/c
target/release/ferritex initex pdflatex.ini [--pure] -o pdflatex.rtexfmt   # --pure: no native LaTeX layer (§1b)
tools/compare_words.py target/release/ferritex doc.tex
tools/compare_linebreaks.py target/release/ferritex
python3 tools/bench_arxiv.py --corpus-dir bench-data/arxiv --pdflatex-sample 400 --jobs 24 --out-dir bench-data/arxiv/latest-run
```

## 4. Map of the code

Pipeline: **VM** (tokens, expansion, primitives, native LaTeX layer, local `.sty`/`.cls` loader)
emits `StomachCommand`s → **engine** (`StomachBuilder` + checkpoint-sharded multi-core Pass 2)
ships `ShippedPage`s → parallel **PDF / SVG / SyncTeX** writers.

| Where | What |
|---|---|
| `ferritex-core/src/eqtb.rs` | COW equivalence table, save stack, dedicated private register slots (`4096..4608`), `MacroArena` |
| `ferritex-core/src/format.rs` | Format files (`FTXFMT07`), validation, dump-time macro compaction |
| `ferritex-core/src/parallel.rs` | Process-budgeted (`<= 12` workers), compact-stack, panic-free scoped parallelism (`par_chunks`, `par_work_steal`, `par_join`) |
| `ferritex-core/src/{scaled,latex_sizes,mprand,zlib,graphics,checkpoint,span}.rs` | TeX arithmetic; `size10/11/12.clo`; random numbers; SSE2/parallel deflate & PNG/JPEG/PDF asset inspection; checkpoints; spans |
| `ferritex-vfs/src/` | TeX Live `FTXTIX03` `ls-R` index, local-only file lookup (`read_local_file`), in-memory & asset bundles |
| `ferritex-fonts/src/` | TFM/VF/PFB parsing, `FontSystem` (design sizes, virtual fonts, `\fontdimen`) |
| `ferritex-vm/src/vm.rs` + `vm/{prims,command,dispatch,expand,macros,input,text,pdftex,tex_prims,scan,math}.rs` | Core TeX VM: expansion, conditionals, scanning, math parser, primitives, diagnostics (`Severity::Approximation`) |
| `ferritex-vm/src/vm/latex/` | Native LaTeX layer split by topic: `registry`, `classes` (`ClassProfile`), `local_files`, `document`, `environments`, `text`, `floats`, `tables`, `algorithms`, `references`, `graphics`, `math_decls`, `programming`, `verbatim` |
| `ferritex-layout/src/engine.rs` + `engine/{incremental,parallel,commands,paragraphs,tables,latex_blocks,pages,pack,geometry}.rs` | `IncrementalEngine`, checkpoint-sharded multi-core Pass-2 (`parallel.rs`), `StomachBuilder`, page builder, floats, rich `\maketitle` |
| `ferritex-layout/src/{linebreak,ligkern,boxes}.rs`, `math_layout/` | Knuth–Plass, ligatures/kerns & hyphenation reconstitution, Appendix G math layout |
| `ferritex-pdf/src/{lib,pdffonts,type1,glyphs,glyph_unicode}.rs` | Multi-core PDF writer: parallel XObject `/Resources` templates, two-phase parallel page stream building + compression, Type 1 subsetting, `ToUnicode` |
| `ferritex-render/src/{lib,synctex}.rs` | Multi-core SVG rendering, live-preview deltas, parallel SyncTeX |
| `ferritex-cli/`, `ferritex-wasm/` | CLI, synthetic corpus & reference comparison, dev server, WebAssembly C ABI |

## 5. Work queue (most valuable first)

1. **Top ranked native-layer approximations (`wave5-unified/report.md` §2b):**
   - Rich `tabular` layout (`TableRow` / `ColAlign` in `vm/command.rs` + `engine/tables.rs`):
     vertical column rules `|` (961 papers), `\multirow` row spans (366 papers), partial
     `\cline{i-j}` / `\cmidrule{i-j}` rules (357 papers), wrapped `p{..}`/`m{..}`/`b{..}`/`X`
     paragraph cells (257 papers), multi-line cells (207 papers), and nested `tabular` (121 papers).
   - True small-caps font metrics for `\textsc` (`cmcsc10`, 246 papers), `\resizebox`/`\rotatebox`
     transform matrices on arbitrary boxes, running headers (`\pagestyle`/`\markboth`), and
     `\tableofcontents`.
2. **Remaining corpus/layout precision:**
   - `\vspace` in horizontal mode (`\vadjust` semantics instead of ending paragraph).
   - Position glyphs inside PDF runs by TFM widths when Type 1 `/Widths` drift by >0.02pt.
   - Implicit `\clearpage` before `\chapter` in `report`/`book` (also gives parallel Pass 2
     exact chapter phase-lock on `report`/`book` theses).
3. **Math & TeX core leftovers:**
   - Math-mode `\eqno`/`\leqno`/`\tag` + `leqno`/`fleqn` class options; `mu_to_sp` in `vm/scan.rs`.
   - `texcore` ratchets `param_char_other` and `write_deferred`; full `\discretionary` pre/post text.
4. **Portability & CI:**
   - `kpsewhich` / `$TEXMF*` fallback in `ferritex-vfs` for non-Debian TeX Live layouts.
   - Add `clippy` and `rustfmt` checks to `.github/workflows/ci.yml`.
