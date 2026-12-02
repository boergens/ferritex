# Ferritex

Ferritex is a TeX engine written from scratch in Rust, with no external crates. The goal is an
engine that is both **complete**, running real `latex.ltx`, classes and packages with output that
matches pdfTeX, and **fast**, recompiling a document after an edit in milliseconds by resuming
from per-page checkpoints instead of starting over.

It is not there yet. Today Ferritex is a fast prototype. It typesets plain TeX documents and a
subset of LaTeX that it emulates natively in Rust, and it has some correctness gaps that this
README lists openly. The plan below closes them one at a time, each change checked against pdfTeX.

Live demo: <https://ferritex-live.pages.dev>. The WebAssembly build compiles a LaTeX document in your
browser while a slider changes one `\vspace`.

## What works today

- **Plain TeX:** the macro processor boots TeX Live's unmodified `plain.tex` and `hyphen.tex` into a
  binary format file (`.rtexfmt`). About 78% of plain's macros have a byte-identical `\meaning` with
  pdfTeX; the rest differ in how `\meaning` prints.
- **Fonts:** TFM, VF and Type 1 (`.pfb`) parsers, checked against `tftopl` and `vftovp` on 44 and 21 fonts.
  Knuth–Liang hyphenation matches pdfTeX's `\showhyphens`.
- **Output:** PDF with one embedded Type 1 font per TeX font (found through `pdftex.map`), glyphs
  chosen by name, ToUnicode maps for copy and search, and composed accents. Links and outlines.
  The PDFs pass `qpdf --check`, mutool and Ghostscript. Also SVG pages for live preview, and SyncTeX
  for single-file documents.
- **Errors and logs:** `ferritex build` prints the terminal output (`\message`, `\show`, errors) like
  TeX, writes `<jobname>.log`, reports `file:line: error:` on stderr and exits 1 on errors.
- **Differential test suite:** 263 small plain-TeX cases are compared with pdfTeX's output
  (`crates/ferritex-layout/tests/texcore/`); 140 match today and the rest are tracked as known failures.
- **Incremental recompiles:** a checkpoint is taken at every page; an edit resumes from the last
  checkpoint before it. In the 21-page document of `ferritex bench`, a one-`\vspace` change
  recompiles in about 1–16 ms, plus up to about 14 ms to render the changed pages as SVG. Early
  cutoff (stopping once the pages after the edit come out unchanged) rarely fires yet, so an edit on
  page 1 costs as much as a cold compile (about 14 ms) or more.
- **Web:** the WebAssembly build has no dependencies and talks over a small C ABI (`crates/ferritex-wasm`).

## Known gaps

From a review on 2026-12-01; the most important ones:

- **LaTeX is emulated, not run.** About 215 LaTeX commands are reimplemented in Rust. `latex.ltx` does
  not load yet: it derails at the first `\cs_end:` in expl3, because `\csname` scanning matches the name
  `\endcsname` rather than its meaning. Unknown classes, packages and commands are silently ignored.
- **TeX-core bugs that swallow input or compute wrong values:**
  - `\ifnum\count1=1\else` and `\ifcase#1\or` swallow the rest of the document.
  - `\global` assignments are undone when a group ends.
  - `\edef\r{\the\count1}` runs into the following text.
  - `\numexpr` truncates instead of rounding.
  - `\dimexpr` ignores operator precedence.
  - Dimensions are converted with floating point instead of TeX's integer arithmetic.
- **No resource limits.** `\def\a{\a}\a` allocates memory without bound, and deeply nested input
  overflows the stack.
- **Typesetting gaps:**
  - PDF fonts are embedded whole and streams are not compressed, so files are large.
  - TFM ligatures are not applied.
  - Math layout is approximate: delimiters don't grow, and there are no cramped styles.
  - The page builder ignores penalty values.
- **Incremental edge cases:** the incremental result can differ from a cold compile.
  - Two edits in one update: the second is dropped.
  - A list item or theorem split by a page break loses text.
  - Forward `\ref`s go stale.
  - Edits to `\input` files are not seen.
  - Pages reused by early cutoff keep the source positions of the old text, so SyncTeX and
    click-to-source point to the wrong bytes after an edit that changed the length of the source.

## Roadmap

1. **Visible failures and safety:**
   - diagnostics, a log file and exit codes;
   - TeX's capacity limits (input stack, expansion depth, memory) instead of unbounded growth;
   - validated format and bundle loading;
   - a locked-down `serve` (done: confined to the document directory and TeX Live, same-origin
     only, bounded HTTP requests).
2. **TeX core against pdfTeX:** a differential test suite that runs small documents through both engines.
   Fix the core bugs above until the suite passes.
3. **Real LaTeX:** `latex.ltx` loads, then article and the common packages run as macros. The native
   emulation layer is retired command by command.
4. **Typesetting fidelity:**
   - real fonts in the PDF, with ToUnicode and subsetting;
   - ligatures;
   - math layout by TeXbook Appendix G;
   - the page builder with penalties, inserts and `\output`.
5. **Fast and correct incremental compiles:** complete checkpoints, cutoff only past the end of the
   edit, and dependency tracking for labels and input files. Every incremental result is verifiable
   against a cold compile.

## Building

Rust (stable) and a TeX Live installation are needed. Fonts, `hyphen.tex` and `plain.tex` are read
from TeX Live; the paths currently assume Debian/Ubuntu (`/usr/share/texlive`, `/var/lib/texmf`).

```sh
cargo build --release              # the `ferritex` CLI in target/release/
cargo test --release --workspace

target/release/ferritex build examples/plain_paper.tex
target/release/ferritex initex plain.tex -o plain.rtexfmt
target/release/ferritex build examples/plain_paper.tex --fmt plain.rtexfmt
```

WebAssembly build and the font bundle for the browser:

```sh
rustup target add wasm32-unknown-unknown
cargo build --release -p ferritex-wasm --target wasm32-unknown-unknown
cp target/wasm32-unknown-unknown/release/ferritex_wasm.wasm web/
target/release/ferritex bundle -o web/texlive-core.ftxbundle
```

The bundle packs TeX Live font files (Computer Modern under the SIL OFL, URW fonts under the GPL
with font exception) and `hyphen.tex`. It is generated, not stored in this repository.

## Layout

| Crate | What |
|---|---|
| `ferritex-core` | Fixed-point arithmetic, equivalence tables with copy-on-write pages, format files, hyphenation, image decoding |
| `ferritex-vfs` | File access: TeX Live lookup on disk, in-memory files, asset bundles |
| `ferritex-fonts` | TFM, VF and Type 1 font parsing |
| `ferritex-vm` | Tokenizer, macro expansion, primitives, the native LaTeX layer, TikZ subset |
| `ferritex-layout` | Line breaking, page building, math layout, checkpoints and incremental recompiles |
| `ferritex-render` | SVG pages, live-preview deltas, SyncTeX |
| `ferritex-pdf` | PDF writer |
| `ferritex-wasm` | WebAssembly C ABI |
| `ferritex-cli` | `ferritex` command line, development server, benchmarks |

Also: `web/` (browser studio), `editors/vscode-ferritex/` (VS Code extension), `demo/` (the live demo
site), `examples/` (sample documents).

## License

MIT; see [LICENSE](LICENSE).
