#!/usr/bin/env python3
"""Regenerate the expected output of the TeX-core differential suite with pdfTeX.

Each case in cases/<group>.txt is a plain-TeX snippet that reports results with \\S
(writes `>> \\meaning<arg>` to the terminal) or with `\\immediate\\write16{>> ...}`.
This script runs every case through pdfTeX with a pure plain.tex format (e-TeX mode)
and stores the `>> ` lines in expected/<group>.txt. The Rust test (../texcore.rs)
runs the same snippets through Ferritex and compares.

Usage: python3 -I generate.py [group ...]
Needs pdftex and TeX Live's plain.tex.
"""
import os
import pathlib
import subprocess
import sys
import tempfile

HERE = pathlib.Path(__file__).resolve().parent
PRELUDE = (HERE / "prelude.tex").read_text()


def parse_cases(path):
    cases, cur = [], None
    for line in path.read_text().split("\n"):
        if line.startswith("=== "):
            cur = [line[4:].strip(), []]
            cases.append(cur)
        elif cur is not None:
            cur[1].append(line)
    return [(name, "\n".join(body).strip("\n")) for name, body in cases]


def build_format(workdir):
    subprocess.run(
        ["pdftex", "-ini", "-etex", "-jobname=pplain", "-interaction=nonstopmode", r"\input plain \dump"],
        cwd=workdir, check=True, capture_output=True,
    )
    return workdir / "pplain.fmt"


def run_case(fmt, name, code):
    with tempfile.TemporaryDirectory() as d:
        d = pathlib.Path(d)
        # Fixture files (files/*) are available in the working directory of every case.
        for f in sorted((HERE / "files").glob("*")):
            (d / f.name).write_bytes(f.read_bytes())
        (d / "case.tex").write_text(PRELUDE + code + "\n\\end\n")
        env = dict(os.environ, max_print_line="100000")
        try:
            r = subprocess.run(
                ["pdftex", f"-fmt={fmt.with_suffix('')}", "-interaction=nonstopmode", "case.tex"],
                cwd=d, capture_output=True, timeout=30, env=env,
            )
        except subprocess.TimeoutExpired:
            sys.exit(f"pdftex timed out on case {name}")
        out = r.stdout.decode("latin-1")
        return [line.rstrip() for line in out.split("\n") if line.startswith(">> ")]


def main():
    groups = sys.argv[1:] or sorted(p.stem for p in (HERE / "cases").glob("*.txt"))
    (HERE / "expected").mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory() as fd:
        fmt = build_format(pathlib.Path(fd))
        for g in groups:
            lines, n = [], 0
            for name, code in parse_cases(HERE / "cases" / f"{g}.txt"):
                lines.append(f"=== {name}")
                lines.extend(run_case(fmt, name, code))
                n += 1
            (HERE / "expected" / f"{g}.txt").write_text("\n".join(lines) + "\n")
            print(f"{g}: {n} cases")


if __name__ == "__main__":
    main()
