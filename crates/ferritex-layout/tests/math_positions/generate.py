#!/usr/bin/env python3
"""Record pdfTeX's glyph positions for the math regression test (tests/math_positions.rs).

For every case in cases.txt (a body for the default preamble, or a whole document when it
starts with \\documentclass) this runs `pdflatex` and reads every glyph's font and origin
on page 1 with `mutool draw -F stext` (leaving out the spaces MuPDF synthesizes). Positions are converted from PDF points (bp) to TeX
points (pt) and written to expected.txt as `FONT x y` lines (y from the top of the page).

Usage: python3 generate.py   (needs pdflatex and mutool; writes expected.txt next to it)
"""
import os
import re
import subprocess
import sys
import tempfile
import xml.etree.ElementTree as ET

HERE = os.path.dirname(os.path.abspath(__file__))
PREAMBLE = '\\documentclass{article}\n\\usepackage{amsmath,amssymb}\n\\begin{document}\n'
BP_TO_PT = 72.27 / 72.0


def cases():
    out = []
    for line in open(os.path.join(HERE, 'cases.txt'), encoding='utf-8'):
        if line.startswith('=== '):
            out.append((line[4:].strip(), []))
        elif out:
            out[-1][1].append(line)
    return [(n, ''.join(b).strip('\n')) for n, b in out]


def document(body):
    if body.startswith('\\documentclass'):
        return body + '\n'
    return PREAMBLE + body + '\n\\end{document}\n'


def glyphs(pdf):
    xml = subprocess.check_output(['mutool', 'draw', '-q', '-F', 'stext', '-o', '-', pdf, '1'])
    root = ET.fromstring(xml)
    out = []
    for font in root.iter('font'):
        name = re.sub(r'^[A-Z]{6}\+', '', font.get('name', ''))
        prev_right = None
        for ch in font.iter('char'):
            if ch.get('c') == ' ':
                # MuPDF's synthesized word spaces, not glyphs.
                prev_right = None
                continue
            q = ch.get('quad').split()
            if q[0] == q[2] and q[0] == prev_right:
                # A ligature's ToUnicode text ("fi") comes out as several characters: the
                # extra ones are empty quads at the ligature glyph's right edge.
                continue
            prev_right = q[2]
            x = float(ch.get('x')) * BP_TO_PT
            y = float(ch.get('y')) * BP_TO_PT
            out.append((name, x, y))
    return out


def main():
    lines = ['# pdfTeX glyph origins (pt from the top left of page 1), recorded by generate.py',
             '# from pdflatex and `mutool draw -F stext`.']
    for name, body in cases():
        with tempfile.TemporaryDirectory() as d:
            with open(os.path.join(d, 'case.tex'), 'w', encoding='utf-8') as f:
                f.write(document(body))
            subprocess.run(['pdflatex', '-interaction=nonstopmode', 'case.tex'], cwd=d,
                           stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, check=False)
            pdf = os.path.join(d, 'case.pdf')
            if not os.path.exists(pdf):
                sys.exit(f'{name}: pdflatex made no PDF')
            gs = glyphs(pdf)
        lines.append(f'=== {name}')
        for font, x, y in gs:
            lines.append(f'{font} {x:.3f} {y:.3f}')
    with open(os.path.join(HERE, 'expected.txt'), 'w', encoding='utf-8') as f:
        f.write('\n'.join(lines) + '\n')


if __name__ == '__main__':
    main()
