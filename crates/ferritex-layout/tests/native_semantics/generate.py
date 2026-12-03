#!/usr/bin/env python3
"""Record pdflatex ground-truth outputs for tests/native_semantics.rs.

For every case in cases.txt, runs `pdflatex` once and records:
  - every `>> KEY=...` line emitted via `\\typeout{>> KEY=...}`
  - for cases that typeset visible glyphs (`phantom_rule_and_makebox`), every glyph's
    font and `(x, y)` origin in TeX points on page 1 via `mutool draw -F stext`
    (matching tests/math_positions/generate.py).

No `pdflatex` is needed at `cargo test` time; `expected.txt` is checked in.

Usage: python3 crates/ferritex-layout/tests/native_semantics/generate.py
"""
import os
import re
import subprocess
import sys
import tempfile
import xml.etree.ElementTree as ET

HERE = os.path.dirname(os.path.abspath(__file__))
BP_TO_PT = 72.27 / 72.0
GLYPH_CASES = {"phantom_rule_and_makebox"}


def load_cases():
    out = []
    with open(os.path.join(HERE, "cases.txt"), encoding="utf-8") as f:
        for line in f:
            if line.startswith("=== "):
                out.append((line[4:].strip(), []))
            elif out:
                out[-1][1].append(line)
    return [(n, "".join(b).strip("\n") + "\n") for n, b in out]


def extract_glyphs(pdf_path):
    xml = subprocess.check_output(
        ["mutool", "draw", "-q", "-F", "stext", "-o", "-", pdf_path, "1"]
    )
    root = ET.fromstring(xml)
    out = []
    for font in root.iter("font"):
        name = re.sub(r"^[A-Z]{6}\+", "", font.get("name", ""))
        prev_right = None
        for ch in font.iter("char"):
            if ch.get("c") == " ":
                prev_right = None
                continue
            q = ch.get("quad").split()
            if q[0] == q[2] and q[0] == prev_right:
                continue
            prev_right = q[2]
            x = float(ch.get("x")) * BP_TO_PT
            y = float(ch.get("y")) * BP_TO_PT
            out.append((name, ch.get("c", ""), x, y))
    return out


def main():
    out_lines = [
        "# Ground-truth native-layer semantics recorded from pdflatex by generate.py.",
        "# `>> KEY=VALUE` lines come from \\typeout; `@GLYPH FONT CHAR X_PT Y_PT` from page 1.",
    ]
    total_checks = 0
    for name, src in load_cases():
        with tempfile.TemporaryDirectory() as d:
            tex_path = os.path.join(d, "case.tex")
            with open(tex_path, "w", encoding="utf-8") as f:
                f.write(src)
            env = dict(os.environ, max_print_line="10000")
            proc = subprocess.run(
                ["pdflatex", "-interaction=nonstopmode", "case.tex"],
                cwd=d,
                env=env,
                text=True,
                capture_output=True,
            )
            if proc.returncode != 0:
                sys.stderr.write(proc.stdout[-2000:] + "\n")
                sys.exit(f"{name}: pdflatex failed with exit code {proc.returncode}")
            typeouts = [
                ln.strip()
                for ln in proc.stdout.splitlines()
                if ln.strip().startswith(">> ")
            ]
            out_lines.append(f"=== {name}")
            out_lines.extend(typeouts)
            total_checks += len(typeouts)
            if name in GLYPH_CASES:
                pdf_path = os.path.join(d, "case.pdf")
                if not os.path.exists(pdf_path):
                    sys.exit(f"{name}: expected case.pdf from pdflatex")
                for font, ch, x, y in extract_glyphs(pdf_path):
                    out_lines.append(f"@GLYPH {font} {ch} {x:.3f} {y:.3f}")
                    total_checks += 1

    exp_path = os.path.join(HERE, "expected.txt")
    with open(exp_path, "w", encoding="utf-8") as f:
        f.write("\n".join(out_lines) + "\n")
    print(f"Wrote {exp_path} ({total_checks} ground-truth assertions)")


if __name__ == "__main__":
    main()
