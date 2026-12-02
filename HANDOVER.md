# Handover: continuing work on Ferritex

Written 2026-12-02 for the next agent (Gemini) taking over from Claude. Read this file, then
`README.md`, then skim `git log` (the commit bodies explain what changed, why, and what was
measured). Everything below was measured on 2026-12-02 at commit `d3ea308` or later.

## 1. What this is and where it stands

Ferritex is a TeX/LaTeX engine in Rust with no external crates (`crates/`, MIT licence,
<https://github.com/boergens/ferritex>). The owner's goal: **extremely fast and full-featured**,
with output that matches pdfTeX/pdflatex exactly, and edits recompiled in milliseconds.

Today:

| Check | Result |
|---|---|
| TeX core vs pdfTeX (`crates/ferritex-layout/tests/texcore/`) | 363 of 365 small plain-TeX cases identical (known failures: `param_char_other`, `write_deferred`) |
| Line breaking vs pdflatex (`tools/compare_linebreaks.py`) | 54 of 54 real paragraphs break identically at 390, 345, 250 and 200pt |
| Math vs pdflatex (`crates/ferritex-layout/tests/math_positions.rs`) | 1031 pdfTeX glyphs reproduced within 0.05pt |
| Article layout vs pdflatex (`tools/compare_words.py`) | title, authors, abstract (1 and 2 columns), sections, amsthm theorems and proofs, text symbols: every word at pdflatex's position to 0.05bp at 10/11/12pt |
| 30-paper corpus (`ferritex corpus --count 30 --with-pdflatex`) | 12/30 papers pass the full comparison; page count equal in 29/30; incremental == cold in 30/30 |
| `ferritex bench` (28-page document) | every check passes: same page count as pdflatex, text recall 1.000, incremental == cold 14/14 edits |
| Speed | `ferritex build` of the bench document 67 ms (pdflatex: 505 ms for its two runs); inserting one word mid-document recompiles in 1.3 ms (cold: 21 ms) |
| Real LaTeX | `ferritex initex pdflatex.ini` boots latex.ltx + expl3 in 11.3 s (pdfTeX: 4.2 s), 0.5 GB, 3.3 MB format; clean except three Greek hyphenation loaders |

Documents are typeset by a **native LaTeX layer** (about 260 LaTeX commands reimplemented in
Rust in `crates/ferritex-vm/src/vm.rs`, plus emulations of amsmath, amsthm, graphicx,
hyperref, natbib, siunitx, physics, a TikZ subset, ...). Running documents on the real
`latex.ltx` and package files is the long-term direction (section 6).

Live demo: <https://ferritex-live.pages.dev> (WebAssembly; a slider changes one `\vspace` and
the document recompiles incrementally). See `demo/README.md`.

## 2. Rules that kept this project healthy

1. **Measure against pdflatex; never trust memory of TeX's behaviour.** Before changing
   layout, get the exact numbers from pdfTeX itself:
   - `\showlists` / `\showbox` with `\showboxdepth=2 \showboxbreadth=1000` and
     `max_print_line=3000 pdflatex ...` give every glue, kern and box of a page (this is how
     the abstract, amsthm and `\twocolumn` spacing were matched exactly);
   - `\typeout{\the\leftmargini}` and friends give register values;
   - `tftopl <font>.tfm` gives TFM widths and lig/kern programs;
   - read the real sources: `kpsewhich latex.ltx`, `article.cls`, `size10.clo`, `ot1cmr.fd`,
     `ts1enc.def`, `amsthm.sty`; the woven `tex.web`/`pdftex.web` listings are at
     `/usr/share/doc/texlive-doc/generic/knuth-pdf/{tex/tex.pdf,pdftex/pdftex.pdf}`
     (`pdftotext` them and search; cite § numbers in code comments).
   Then compare word positions (`tools/compare_words.py`) or glyph positions.
2. **Cap memory for every run of the engine, a test binary, or a probe.** Some inputs are
   deliberately unbounded (runaway macros in the limits tests, booting latex.ltx). Use
   `systemd-run --user --scope -q -p MemoryMax=10G -p MemorySwapMax=0 cargo test ...` and
   `ulimit -v 4000000` (or a 4G scope) for single runs. An uncapped test binary once grew to
   57 GiB and froze the machine's session for hours.
3. **Commit only when `cargo test --release --workspace --no-fail-fast` passes** (gate the
   commit on the test log; without `--no-fail-fast` one failing crate hides the rest). The
   texcore test is a ratchet: when a known failure starts passing, remove it from
   `known_failures.txt`.
4. **Check incremental == cold** after anything touching the engine, VM state or checkpoints:
   `crates/ferritex-layout/tests/incremental_fuzz.rs` (deeper runs:
   `FERRITEX_FUZZ_STEPS=400 FERRITEX_FUZZ_SEED=7 cargo test --release -p ferritex-layout --test incremental_fuzz`),
   plus the corpus and bench checks.
5. **Commit messages:** a short subject, then a body saying what changed, why, and what was
   measured (before → after). The commits so far end with a `Co-Authored-By:` line for the AI
   model that wrote them; keep doing that with your own model name.
6. **After script-generated edits, read `git diff` for removed lines.** A patch once deleted
   four unrelated primitive handlers; a catch-all match arm kept it compiling.
7. **Shared registries:** new primitives are appended at the end of `enum PrimId` in
   `vm.rs` (update `PrimId::LAST`); engine-private eqtb registers (`CountReg::…` etc. in
   `ferritex-core/src/eqtb.rs`) need a free slot below `TOTAL_SLOTS` (two branches once took
   the same slot). Any change to what a format file stores needs `FORMAT_VERSION` bumped in
   `ferritex-core/src/format.rs`.

## 3. Build, test, measure

```sh
cargo build --release                       # target/release/ferritex (cargo test does not rebuild it)
cargo test --release --workspace --no-fail-fast
target/release/ferritex build doc.tex [-o out.pdf] [--synctex] [--fmt x.rtexfmt]
target/release/ferritex bench               # 28-page document: speed, incremental == cold, vs pdflatex
target/release/ferritex corpus --count 30 --with-pdflatex --out-dir /tmp/c   # 30 generated papers vs pdflatex
target/release/ferritex initex pdflatex.ini -o pdflatex.rtexfmt             # boot real LaTeX
tools/compare_words.py target/release/ferritex doc.tex      # word positions vs pdflatex
tools/compare_linebreaks.py target/release/ferritex         # line breaks vs pdflatex
```

TeX Live is needed (Debian paths `/usr/share/texlive`); CI (`.github/workflows/ci.yml`) runs on
Ubuntu 24.04 with apt's TeX Live, which is older than the local one: compare results with that
in mind. Useful test files: `texcore.rs` (pdfTeX differential cases in
`tests/texcore/cases/*.txt`, expected output generated by `generate.py` with pdfTeX),
`math_positions.rs` (+ `math_positions/generate.py` to re-record from pdflatex),
`ligatures.rs`, `boxes.rs`, `limits.rs`, `diagnostics.rs`, `format_robustness.rs`,
`incremental_fuzz.rs`, `crates/ferritex-pdf/tests/fonts.rs`.

Profiling works: `perf record --call-graph dwarf` on a build with
`CARGO_PROFILE_RELEASE_DEBUG=line-tables-only` in a separate `CARGO_TARGET_DIR`.

## 4. Map of the code

Pipeline: **VM** (tokens, expansion, primitives, native LaTeX layer) emits `StomachCommand`s
→ **engine** (`StomachBuilder`: paragraphs, page builder, floats) ships `ShippedPage`s →
**PDF / SVG / SyncTeX** writers.

| Where | What |
|---|---|
| `ferritex-core/src/eqtb.rs` | equivalence table with copy-on-write pages, save stack, register slots, `MacroArena` |
| `ferritex-core/src/format.rs` | format files (`FTXFMT06`), validation, dump-time macro compaction |
| `ferritex-core/src/{scaled,latex_sizes,mprand,zlib,checkpoint,span}.rs` | TeX arithmetic; size10/11/12.clo tables; pdfTeX's random numbers; deflate; checkpoints; source spans |
| `ferritex-fonts/src/lib.rs` | TFM/VF/PFB parsing, `FontSystem` (slots, LaTeX design sizes via `resolve`, `\fontdimen` arrays, `shared_font`) |
| `ferritex-vm/src/lexer.rs` | input frames: files (line-based, as tex.web), token lists, macro text read in place |
| `ferritex-vm/src/vm.rs` | the VM: expansion, conditionals, all primitives (`CORE_PRIMS`), the native LaTeX layer (`LATEX_PRIMS`, environments in `PrimId::BeginEnv`/`EndEnv`), INITEX/format build, macro GC |
| `ferritex-vm/src/vm/scan.rs`, `vm/math.rs`, `tikz.rs` | number/dimension scanning (tex.web), math parser, TikZ subset |
| `ferritex-layout/src/engine.rs` | `IncrementalEngine` (cold/incremental compiles, checkpoints, early cutoff, span shifting) and `StomachBuilder` (paragraphs, headings, title, abstract, theorems, floats, columns, page builder) |
| `ferritex-layout/src/{linebreak,ligkern,boxes}.rs`, `math_layout/` | Knuth–Plass, TeX's main loop for ligatures/kerns and hyphenation reconstitution, list items, Appendix G math |
| `ferritex-pdf/src/{lib,pdffonts,type1,glyphs}.rs` | PDF writer, Type 1 subsetting, glyph lookup by name, ToUnicode |
| `ferritex-render/src/` | SVG (Latin Modern optical sizes), live-preview deltas, SyncTeX |
| `ferritex-cli/src/{main,corpus,server}.rs` | CLI, corpus generator/reference comparison, development server |
| `ferritex-wasm/`, `web/`, `demo/`, `editors/vscode-ferritex/` | WebAssembly ABI, browser studio, live demo, VS Code extension |

Things that are easy to get wrong:
- The VM and the engine share one `Eqtb`. When an environment ends, the VM closes its group
  before the engine sees the returned command; end code that must run inside the group
  (the abstract's last paragraph) uses the `__ferritex_endgroup` (`PrimId::DeferredEndGroup`)
  pattern. Other environments have not been audited for this.
- Checkpoints are taken only at safe points in outer vertical mode
  (`StomachBuilder::at_safe_point`, `TexVm::in_outer_vertical_mode`). Checkpoint hashes ignore
  source offsets (`hash_without_span_offsets`); spans in reused pages and checkpoints are
  shifted by the edit (`shift_carryover_spans`). Keep absolute source positions out of
  anything hashed for early cutoff.
- Fonts: standard styles resolve to LaTeX's design-size TFMs (`FontSystem::resolve`); text
  symbols come from OT1 (cmr), OMS/OML (cmsy/cmmi) or TS1 (tcrm…) as latex.ltx defines them.
- With a format booted from real latex.ltx, native names win where the native layer
  implements them (`register_latex_layer`, `NATIVE_MATH_NAMES`); mixing the two is fragile.

## 5. Work queue (most valuable first)

Each item names the evidence; verify fixes with the tools in section 3.

1. **Remaining layout differences found in the corpus** (none of them math):
   - `\vspace` in horizontal mode ends the paragraph; LaTeX uses `\vadjust` (a display after
     it gets an extra empty line and the short skip; +5.4pt in bio-tables).
   - Page glue is stretched on `\raggedbottom` pages (abstract body moves 4–11pt).
   - Two-column float placement (ml-twocol/short: pdflatex puts Table 1 at the bottom of
     column 1); LaTeX's float algorithm is only approximated.
   - IEEEtran geometry off by 0.17/0.48pt and lines short (astro-ieeetran/long: 3 pages vs 2,
     text recall 0.74); acmart: `\institution` undefined (pl-acmart recall about 0.8).
   - `\setlength{\textwidth}{…}` in the preamble is ignored; `\noindent\begin{tabular}` lands
     about 130pt to the right; algorithmic `\State \Return` gives blank numbered lines.
   - The PDF writer places glyphs inside a run by the Type 1 `/Widths` instead of TFM widths
     (up to 0.05pt drift at 10pt, more at 17pt); pdfTeX positions by TFM widths.
2. **Math leftovers:** `\eqno`/`\leqno`/`\tag` contents are set as text, not math; class
   options `leqno`/`fleqn`; siunitx units with µ, Å, °C, `\SIrange`/`\qtyrange`/`\numrange`/`\ang`;
   `mu_to_sp` in `vm/scan.rs` uses the text quad (math layout itself converts correctly).
3. **TeX core:** `param_char_other` (a `MacroDef` must remember its parameter character) and
   `write_deferred` (needs real whatsits at `\shipout`); `\discretionary` sets only its
   no-break text; `\pdfnoligatures` ignored; `\pdfmatch` (regex) returns -1; `\parshape`
   reads as 0; table cells, list labels and equation numbers get no ligatures or kerns.
4. **Speed of the real-LaTeX boot** (11.3 s vs 4.2 s): the profile is spread over token
   fetching (`TexVm::next_raw_token`, `InputFrame::next_raw_token`, about 30%) and expansion;
   allocation was reduced but did not change the time. Needs systematic work on the hot loop.
5. **Run documents on real LaTeX** (section 6), then retire the native layer piece by piece.
6. **Page builder:** `\insert` and `\output` routines in general; LaTeX's float placement.
7. **Memory in long documents:** the macro arena is append-only during document runs (it is
   collected only in INITEX, `maybe_collect_macros`); collecting it there would need the
   checkpoints as roots.

## 6. Open decision for the owner

**Byte-level input.** pdfTeX reads files as bytes ("é" is two input characters, which LaTeX's
`inputenc` reassembles); Ferritex reads UTF-8 characters, like XeTeX/LuaTeX. This does not
affect documents on the native layer, but real LaTeX packages detect the engine type this
way (the Greek hyphenation loaders already take the Unicode-engine branch during the boot).
Recommendation given to the owner: read bytes exactly like pdfTeX when running real LaTeX.
The owner had not answered when this was written; ask before building it.

## 7. Practicalities

- The demo is deployed to Cloudflare Pages (project `ferritex-live`) with the owner's
  Cloudflare login; follow `demo/README.md` (build the wasm, `ferritex bundle`, run the slider
  sweep in `demo/tools/wasmcheck.mjs`, then deploy). If you cannot deploy, leave it to the owner.
- The owner wants to hear about anything that slowed you down (missing tools, unclear docs,
  flaky steps) with a concrete suggested fix, and prefers being asked over workarounds.
