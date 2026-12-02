# Ferritex

Ferritex is a TeX engine written from scratch in Rust, with no external crates. The goal is an
engine that is both **complete**, running real `latex.ltx`, classes and packages with output that
matches pdfTeX, and **fast**, recompiling a document after an edit in milliseconds by resuming
from per-page checkpoints instead of starting over.

It is not there yet, but the core is close. Plain TeX runs on a TeX engine that matches pdfTeX
on a differential test suite; LaTeX documents run on a LaTeX layer emulated natively in Rust whose
layout follows the standard classes closely enough that, on the reference pages below, every word
lands where pdflatex puts it. The gaps that remain are listed openly below; each change is checked
against pdfTeX.

Live demo: <https://ferritex-live.pages.dev>. The WebAssembly build compiles a LaTeX document in your
browser while a slider changes one `\vspace`.

Contributors (human or AI) start with [HANDOVER.md](HANDOVER.md): how the work is checked
against pdflatex, a map of the code, and the work queue.

## What works today

Numbers measured on 2026-12-02 on the repository's test documents (Linux, release build).

- **TeX engine:** TeX's expansion (conditionals, `\csname`, `\edef`, `\meaning`), the save stack, boxes
  built from their contents, TeX's integer and dimension arithmetic, e-TeX expressions, and TeX's
  capacity limits with TeX's error messages. Every primitive of pdfTeX is defined.
  **363 of 365** small plain-TeX cases give the same output as pdfTeX
  (`crates/ferritex-layout/tests/texcore/`; the 2 known failures are listed there).
- **Paragraphs and pages:** Knuth–Plass line breaking after tex.web, with TFM ligatures and kerns,
  hyphenation inside ligatures (TeX's reconstitution), discretionaries and the space factor. On 54
  real paragraphs set at four widths, **every paragraph breaks into the same lines as pdflatex's**.
  The page builder uses TeX's page cost (`\maxdepth`, `\topskip`, `\flushbottom`).
- **LaTeX layout:** fonts at LaTeX's design sizes (cmr7, cmr12, cmr17, ...), the size commands of
  size10/11/12.clo, article.cls's `\maketitle`, abstract (one and two columns), sectioning, automatic
  italic correction, and LaTeX's text symbols (OT1, OMS, TS1). On reference pages with a title,
  authors, abstract, sections and text at 10, 11 and 12pt, in one and two columns, every word is at
  pdflatex's position to 0.05bp. Across a 30-paper test corpus (`ferritex corpus`), the page count
  equals pdflatex's in 27 papers.
- **Real LaTeX:** `latex.ltx` with expl3 boots into a format (`ferritex initex pdflatex.ini`) in 11 s
  (pdfTeX: 4.2 s), using 0.5 GB of memory and giving a 3.3 MB format. Only the Greek hyphenation
  loaders report errors (see gaps). Documents still run on the native layer (see gaps).
- **Output:** PDF with subset, compressed Type 1 fonts (found through `pdftex.map`), font descriptors
  and ToUnicode maps as pdfTeX writes them, links and outlines; checked with qpdf, mutool and
  Ghostscript. SVG pages for live preview. SyncTeX for documents made of several files.
- **Speed:** `ferritex build` of the 27-page benchmark document takes 65 ms (pdflatex: 505 ms for
  the two runs it needs). Font programs are parsed and packed on all cores. After an edit, Ferritex
  retypesets from the page before it and stops as soon as the following pages come out as before:
  inserting a word in the middle of that document takes 1.3 ms, against 20 ms for a cold compile.
  Every incremental result is checked against a cold compile in the test suite (random edits) and
  in `ferritex bench` and `ferritex corpus`.
- **Errors and logs:** `ferritex build` prints TeX's terminal output, writes `<jobname>.log`, reports
  `file:line: error:` on stderr and exits 1 on errors.
- **Web:** the WebAssembly build has no dependencies and talks over a small C ABI (`crates/ferritex-wasm`).

## Known gaps

- **Math layout** is approximate: TeXbook Appendix G (font parameters for scripts, fractions,
  radicals, delimiters, operator limits, inter-atom spacing) is being implemented now. Most remaining
  differences from pdflatex in the test corpus are in math.
- **Documents do not run on real LaTeX yet.** They run on the native layer: about 260 LaTeX
  commands and environments reimplemented in Rust, plus emulations of common packages (amsmath,
  graphicx, hyperref, natbib, TikZ subset, ...). Other packages are ignored with a warning. Classes
  other than article, report and book (IEEEtran, acmart, revtex) are approximated.
- **Input is read as Unicode,** not as bytes like pdfTeX. That is why the Greek hyphenation loaders
  take their Unicode-engine branch while booting `latex.ltx`, and it will matter for `inputenc`.
- **Page builder:** no general `\insert` and `\output` routines; float placement approximates
  LaTeX's algorithm.
- **Smaller ones:** `\pdfmatch` (regular expressions) is not implemented; `\discretionary` sets only
  its no-break text; table cells, list labels and equation numbers get no ligatures or kerns; PDFs can
  be larger than pdflatex's when glyphs come from fallback fonts.

## Roadmap

1. **Math by Appendix G** (in progress), checked glyph by glyph against pdflatex.
2. **Real LaTeX:** run documents on `latex.ltx` and the class and package files, reading input as
   bytes like pdfTeX, and retire the native layer command by command. Make the format boot as fast
   as pdfTeX's.
3. **Page builder:** `\insert`, `\output`, and LaTeX's float placement.
4. **Speed:** keep every edit in the low milliseconds as documents grow (early cutoff, cached font
   work in `ferritex serve`), and measure every change against cold compiles.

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
