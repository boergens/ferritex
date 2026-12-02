#!/usr/bin/env python3
"""Compare line breaking with pdflatex: real paragraphs, one per page, at several widths.

Usage: tools/compare_linebreaks.py <ferritex-binary> [width-pt ...] [--extra '<TeX settings>'] [--show N]

Takes the 54 paragraphs of 250+ characters of the GNU GPL v3 text that Debian ships
(/usr/share/common-licenses/GPL-3; set GPL3_TEXT to use another copy), sets them with
\\hsize = width in an article, one paragraph per page, builds with both engines and compares
the lines of each page (pdftotext -layout). Default widths: 390 345 250 200.
On 2026-12-02 every paragraph broke identically at all four widths.

Run under a memory cap, e.g. systemd-run --user --scope -q -p MemoryMax=4G -p MemorySwapMax=0 ...
"""
import os
import re
import subprocess
import sys
import tempfile

LIGS = (("\ufb01", "fi"), ("\ufb02", "fl"), ("\ufb00", "ff"), ("\ufb03", "ffi"), ("\ufb04", "ffl"),
        ("\u2019", "'"), ("\u2018", "'"), ("\u201c", '"'), ("\u201d", '"'), ("''", '"'), ("``", '"'),
        ("\u2013", "-"), ("\u2014", "-"), ("--", "-"))


def paragraphs():
    raw = open(os.environ.get("GPL3_TEXT", "/usr/share/common-licenses/GPL-3"), encoding="utf-8").read()
    out = []
    for p in raw.split("\n\n"):
        p = re.sub(r"\s+", " ", p).strip()
        if len(p) < 250 or any(c in p for c in "<>{}\\#$%&_^~|"):
            continue
        out.append(p.replace('"', "''"))
    return out


def norm(line):
    for a, b in LIGS:
        line = line.replace(a, b)
    return re.sub(r"\s+", " ", line).strip()


def pages(pdf):
    text = subprocess.run(["pdftotext", "-layout", pdf, "-"], capture_output=True, text=True).stdout
    out = []
    for page in text.split("\f"):
        lines = [norm(l) for l in page.split("\n") if l.strip()]
        if lines and re.fullmatch(r"\d+", lines[-1]):
            lines = lines[:-1]  # page number
        if lines:
            out.append(lines)
    return out


def main():
    argv = sys.argv[1:]
    extra, show = "", 0
    if "--extra" in argv:
        i = argv.index("--extra"); extra = argv[i + 1]; del argv[i:i + 2]
    if "--show" in argv:
        i = argv.index("--show"); show = int(argv[i + 1]); del argv[i:i + 2]
    if not argv:
        sys.exit(__doc__)
    ferritex = os.path.abspath(argv[0])
    widths = [int(w) for w in argv[1:]] or [390, 345, 250, 200]
    paras = paragraphs()
    work = tempfile.mkdtemp(prefix="ftxlb-")
    for w in widths:
        name = f"pp{w}"
        body = "\n\n\\newpage\n".join(paras)
        with open(os.path.join(work, name + ".tex"), "w") as f:
            f.write(f"\\documentclass{{article}}\n\\begin{{document}}\n\\hsize={w}pt {extra}\n{body}\n\\end{{document}}\n")
        subprocess.run(["timeout", "60", ferritex, "build", name + ".tex", "-o", name + "_f.pdf"], cwd=work, capture_output=True)
        subprocess.run(["timeout", "120", "pdflatex", "-interaction=batchmode", "-jobname=" + name + "_p", name + ".tex"],
                       cwd=work, capture_output=True)
        a, b = pages(os.path.join(work, name + "_f.pdf")), pages(os.path.join(work, name + "_p.pdf"))
        diffs = [i for i, (x, y) in enumerate(zip(a, b)) if x != y]
        same = min(len(a), len(b)) - len(diffs)
        print(f"hsize={w}pt {extra}: paragraphs {len(a)}/{len(b)}, identical line breaks {same} "
              f"({100.0 * same / max(len(b), 1):.0f}%); differing: {diffs[:12]}")
        for i in diffs[:show]:
            for k in range(max(len(a[i]), len(b[i]))):
                x = a[i][k] if k < len(a[i]) else ""
                y = b[i][k] if k < len(b[i]) else ""
                if x != y:
                    print(f"  paragraph {i} line {k + 1}\n    ferritex: {x}\n    pdflatex: {y}")
                    break


if __name__ == "__main__":
    main()
