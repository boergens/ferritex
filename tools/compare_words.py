#!/usr/bin/env python3
"""Compare where every word lands in Ferritex's and pdflatex's output for one .tex file.

Usage: tools/compare_words.py <ferritex-binary> <file.tex> [--tol 0.05] [--all]

Builds the file with both engines in a temporary directory and compares the word boxes that
`pdftotext -bbox` reports (left, right, bottom edge in bp). Both PDFs embed the same Computer
Modern Type 1 fonts and Ferritex writes font descriptors as pdfTeX does, so equal boxes mean
equal positions. Prints the words that differ by more than the tolerance (default 0.05bp).

Needs pdflatex and pdftotext (poppler-utils). Run it under a memory cap, e.g.
  systemd-run --user --scope -q -p MemoryMax=4G -p MemorySwapMax=0 tools/compare_words.py ...
"""
import os
import re
import shutil
import subprocess
import sys
import tempfile

WORD = re.compile(r'<word xMin="([\d.]+)" yMin="([\d.]+)" xMax="([\d.]+)" yMax="([\d.]+)">([^<]*)</word>')


def words(pdf):
    out = subprocess.run(["pdftotext", "-bbox", pdf, "-"], capture_output=True, text=True).stdout
    return [(m.group(5), float(m.group(1)), float(m.group(3)), float(m.group(4))) for m in WORD.finditer(out)]


def main():
    args = [a for a in sys.argv[1:] if not a.startswith("--")]
    if len(args) != 2:
        sys.exit(__doc__)
    ferritex, tex = os.path.abspath(args[0]), os.path.abspath(args[1])
    tol = 0.05
    if "--tol" in sys.argv:
        tol = float(sys.argv[sys.argv.index("--tol") + 1])
    show_all = "--all" in sys.argv
    work = tempfile.mkdtemp(prefix="ftxcmp-")
    try:
        src = os.path.join(work, "doc.tex")
        shutil.copy(tex, src)
        # Other files next to the .tex (\input, images, .bib) are needed by both engines.
        for f in os.listdir(os.path.dirname(tex)):
            p = os.path.join(os.path.dirname(tex), f)
            if os.path.isfile(p) and not os.path.exists(os.path.join(work, f)):
                shutil.copy(p, os.path.join(work, f))
        subprocess.run(["pdflatex", "-interaction=nonstopmode", "doc.tex"], cwd=work, capture_output=True, timeout=120)
        subprocess.run([ferritex, "build", "doc.tex", "-o", "doc.ftx.pdf"], cwd=work, capture_output=True, timeout=60)
        a = words(os.path.join(work, "doc.pdf"))
        b = words(os.path.join(work, "doc.ftx.pdf"))
        bad = 0
        for x, y in zip(a, b):
            off = x[0] != y[0] or abs(x[1] - y[1]) > tol or abs(x[2] - y[2]) > tol or abs(x[3] - y[3]) > tol
            if off:
                bad += 1
            if off or show_all:
                mark = "  <--" if off else ""
                print(f"{x[0]:>16} {x[1]:8.2f}-{x[2]:8.2f} {x[3]:8.2f} | {y[0]:>16} {y[1]:8.2f}-{y[2]:8.2f} {y[3]:8.2f}{mark}")
        print(f"pdflatex {len(a)} words, ferritex {len(b)} words, {bad} of the compared words differ (tolerance {tol}bp)")
    finally:
        shutil.rmtree(work, ignore_errors=True)


if __name__ == "__main__":
    main()
