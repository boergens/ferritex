#!/usr/bin/env python3
"""Build the Ferritex live-vspace demo into ./site.

Copies the current WebAssembly engine and font bundle from ../web, the Latin Modern
OpenType fonts from TeX Live, and fills page.tpl.html with demo.tex.
Run from anywhere: python3 -I build.py
"""
import shutil
from pathlib import Path

HERE = Path(__file__).resolve().parent
WEB = HERE.parent / "web"
SITE = HERE / "site"
LM = Path("/usr/share/texmf/fonts/opentype/public")
FONTS = [
    LM / "lm/lmroman10-regular.otf",
    LM / "lm/lmroman10-bold.otf",
    LM / "lm/lmroman10-italic.otf",
    LM / "lm/lmroman10-bolditalic.otf",
    LM / "lm/lmmono10-regular.otf",
    LM / "lm-math/latinmodern-math.otf",
] + [LM / f"lm/lmroman{n}-regular.otf" for n in (5, 6, 7, 8, 9, 12, 17)] \
  + [LM / f"lm/lmroman{n}-bold.otf" for n in (5, 6, 7, 8, 9, 12)] \
  + [LM / f"lm/lmroman{n}-italic.otf" for n in (7, 8, 9, 12)] \
  + [LM / f"lm/lmmono{n}-regular.otf" for n in (8, 9, 12)]


def main() -> None:
    tex = (HERE / "demo.tex").read_text()
    if "</" in tex or "@@" in tex:
        raise SystemExit("demo.tex must not contain '</' or '@@' (it is embedded in a <script> block)")
    if tex.count("\\vspace{") != 1 or "mm}" not in tex:
        raise SystemExit("demo.tex must contain exactly one \\vspace{<n>mm} on a line of its own")
    page = (HERE / "page.tpl.html").read_text().replace("@@TEX@@", tex)

    if SITE.exists():
        shutil.rmtree(SITE)
    (SITE / "fonts").mkdir(parents=True)
    (SITE / "index.html").write_text(page)
    shutil.copy2(WEB / "ferritex_wasm.wasm", SITE / "ferritex_wasm.wasm")
    shutil.copy2(WEB / "texlive-core.ftxbundle", SITE / "texlive-core.ftxbundle")
    for f in FONTS:
        shutil.copy2(f, SITE / "fonts" / f.name)
    (SITE / "robots.txt").write_text("User-agent: *\nDisallow: /\n")
    (SITE / "_headers").write_text(
        "/*\n"
        "  X-Robots-Tag: noindex, nofollow\n"
        "/*.ftxbundle\n"
        "  Content-Type: application/octet-stream\n"
    )
    total = sum(p.stat().st_size for p in SITE.rglob("*") if p.is_file())
    print(f"built {SITE} ({total / 1e6:.1f} MB)")


if __name__ == "__main__":
    main()
