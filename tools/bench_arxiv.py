#!/usr/bin/env python3
r"""Benchmark Ferritex across thousands of real arXiv + Hugging Face LaTeX papers.

Designed to be safe on untrusted wild archives, fast across multi-core machines,
and honest about every failure mode:
  - Safe archive extraction (tar.gz or single-file .gz; blocks path traversal,
    symlinks/devices, and decompression bombs).
  - Memory and CPU time caps on every child process (`RLIMIT_AS`, timeouts,
    `ferritex --time-limit-ms`, and `pdflatex -no-shell-escape`).
  - Differential comparison against `pdflatex` (all papers via `--with-pdflatex`
    or a stratified sample via `--pdflatex-sample N`), computing page-count
    agreement and content-stream word LCS recall/precision (matching
    `crates/ferritex-cli/src/corpus/reference.rs`).
  - Empirical leaderboards of `\documentclass`, `\usepackage`, unsupported-package
    warnings, and undefined control sequences across real papers to guide native
    Rust package inlining.

Usage:
  tools/bench_arxiv.py [--corpus-dir bench-data/arxiv]
                       [--ferritex target/release/ferritex]
                       [--limit 2500] [--pdflatex-sample 300] [--jobs 16]
                       [--out-dir bench-data/arxiv/latest-run]
"""

import argparse
from collections import Counter, defaultdict
from concurrent.futures import ProcessPoolExecutor, as_completed
import gzip
import hashlib
import io
import json
import math
import os
from pathlib import Path
import random
import re
import resource
import shutil
import subprocess
import sys
import tarfile
import tempfile
import time
import unicodedata

MAX_EXTRACT_FILES = 600
MAX_EXTRACT_TOTAL_BYTES = 80 * 1024 * 1024  # 80 MB uncompressed cap per paper
MAX_SINGLE_FILE_BYTES = 32 * 1024 * 1024

RE_COMMENT = re.compile(r"(?<!\\)%[^\n]*")
RE_DOCCLASS = re.compile(r"\\document(?:class|style)\s*(?:\[[^\]]*\])?\s*\{([^}]+)\}")
RE_USEPACKAGE = re.compile(r"\\(?:usepackage|RequirePackage)\s*(?:\[[^\]]*\])?\s*\{([^}]+)\}")
RE_INPUT = re.compile(r"\\(?:input|include|subfile)\s*\{([^}]+)\}")
RE_UNDEF_CS = re.compile(r"Undefined control sequence\s*(\\[A-Za-z@]+|\\.)?")
RE_APPROX = re.compile(r"^Ferritex approximation: (.*?)(?: on input line \d+.*)?\.$", re.M)
RE_APPROX_TOTAL = re.compile(r"(\d+) approximations?\.")
RE_UNSUP_PKG = re.compile(r"Package [`']([^']+)' is not supported")
RE_UNSUP_CLS = re.compile(r"Document class [`']([^']+)' is not (?:fully )?supported")
RE_PDFLATEX_PAGES = re.compile(r"Output written on .*?\((\d+)\s+page")


def strip_tex_comments(text: str) -> str:
    return RE_COMMENT.sub("", text)


def safe_extract_bundle(archive_path: Path, dest_dir: Path) -> tuple[bool, str]:
    """Safely extract a `.tar.gz` or single-file `.gz` bundle into `dest_dir`."""
    try:
        raw = archive_path.read_bytes()
    except Exception as exc:
        return False, f"read_error: {exc}"

    # Case 1: try as gzipped tar archive
    try:
        with tarfile.open(fileobj=io.BytesIO(raw), mode="r:gz") as tf:
            total_bytes = 0
            file_count = 0
            dest_real = dest_dir.resolve()
            for member in tf:
                if member.issym() or member.islnk() or member.ischr() or member.isblk() or member.isfifo():
                    continue
                rel = os.path.normpath(member.name).lstrip("/\\")
                if not rel or rel == "." or rel.startswith("..") or "/../" in f"/{rel}/":
                    continue
                target = (dest_real / rel).resolve()
                if target != dest_real and dest_real not in target.parents:
                    continue
                if member.isdir():
                    target.mkdir(parents=True, exist_ok=True)
                    continue
                if not member.isfile():
                    continue
                if member.size < 0 or member.size > MAX_SINGLE_FILE_BYTES:
                    return False, f"member_too_large: {member.size}"
                total_bytes += member.size
                file_count += 1
                if file_count > MAX_EXTRACT_FILES or total_bytes > MAX_EXTRACT_TOTAL_BYTES:
                    return False, "archive_exceeds_unpack_limits"
                fobj = tf.extractfile(member)
                if fobj is None:
                    continue
                target.parent.mkdir(parents=True, exist_ok=True)
                target.write_bytes(fobj.read(MAX_SINGLE_FILE_BYTES + 1))
            return True, "tar.gz"
    except tarfile.ReadError:
        pass
    except Exception as exc:
        return False, f"tar_error: {exc}"

    # Case 2: single-file gzipped .tex
    try:
        with gzip.GzipFile(fileobj=io.BytesIO(raw)) as gz:
            data = gz.read(MAX_SINGLE_FILE_BYTES + 1)
        if len(data) > MAX_SINGLE_FILE_BYTES:
            return False, "single_gz_too_large"
        if data.startswith(b"%PDF-"):
            return False, "pdf_only"
        (dest_dir / "main.tex").write_bytes(data)
        return True, "single_gz"
    except Exception as exc:
        return False, f"gzip_error: {exc}"


def parse_00readme(work_dir: Path) -> tuple[list[str], set[str], bool]:
    """Return (toplevel_files, ignored_files, force_postscript) from 00README.XXX if present."""
    toplevel: list[str] = []
    ignored: set[str] = set()
    postscript_only = False
    for cand in ("00README.XXX", "00readme.xxx", "00README.txt"):
        p = work_dir / cand
        if p.is_file():
            for line in p.read_text(encoding="latin-1", errors="replace").splitlines():
                parts = line.strip().split()
                if len(parts) >= 2:
                    fname, directive = parts[0], parts[1].lower()
                    if directive == "toplevelfile":
                        toplevel.append(fname)
                    elif directive == "ignore":
                        ignored.add(fname)
                    elif directive in ("landscape", "keepcomments"):
                        pass
            break
    return toplevel, ignored, postscript_only


def find_main_tex_and_metadata(work_dir: Path) -> dict:
    """Identify the main `.tex` entrypoint and collect class/package usage across `.tex` files."""
    toplevel_readme, ignored_readme, _ = parse_00readme(work_dir)

    tex_files: list[Path] = []
    sty_files: set[str] = set()
    cls_files: set[str] = set()
    bbl_stems: set[str] = set()
    eps_only = False
    has_eps = False
    has_pdf_png_jpg = False

    for root, _, files in os.walk(work_dir):
        for fn in files:
            p = Path(root) / fn
            rel = p.relative_to(work_dir).as_posix()
            low = fn.lower()
            if low.endswith((".tex", ".ltx")) and rel not in ignored_readme:
                tex_files.append(p)
            elif low.endswith(".sty"):
                sty_files.add(fn[:-4])
            elif low.endswith(".cls"):
                cls_files.add(fn[:-4])
            elif low.endswith(".bbl"):
                bbl_stems.add(p.relative_to(work_dir).with_suffix("").as_posix())
            elif low.endswith((".eps", ".ps")):
                has_eps = True
            elif low.endswith((".pdf", ".png", ".jpg", ".jpeg")):
                has_pdf_png_jpg = True

    if has_eps and not has_pdf_png_jpg:
        eps_only = True

    if not tex_files:
        return {"kind": "no_tex", "main_tex": None, "documentclass": None, "packages": []}

    parsed_tex: dict[ str, str ] = {}
    included_targets: set[str] = set()
    packages_seen: list[str] = []
    pkg_set: set[str] = set()

    for p in tex_files:
        rel = p.relative_to(work_dir).as_posix()
        raw_txt = p.read_text(encoding="utf-8", errors="replace")
        clean = strip_tex_comments(raw_txt)
        parsed_tex[rel] = clean
        for m in RE_INPUT.finditer(clean):
            target = m.group(1).strip()
            if not target.lower().endswith((".tex", ".ltx")):
                target_tex = target + ".tex"
            else:
                target_tex = target
            base_dir = p.parent.relative_to(work_dir).as_posix()
            norm = os.path.normpath(os.path.join("" if base_dir == "." else base_dir, target_tex)).lstrip("./")
            included_targets.add(norm)
            included_targets.add(target_tex.lstrip("./"))
        for m in RE_USEPACKAGE.finditer(clean):
            for pkg in m.group(1).split(","):
                pkg = pkg.strip()
                if pkg and len(pkg) <= 64 and "\\" not in pkg and pkg not in pkg_set:
                    pkg_set.add(pkg)
                    packages_seen.append(pkg)

    # Rank candidate main .tex files
    candidates: list[tuple[int, str, str | None, str]] = []
    preferred_names = {"main.tex": 35, "ms.tex": 35, "paper.tex": 32, "article.tex": 28, "root.tex": 25}
    penalized_prefixes = ("supp", "appendix", "rebuttal", "response", "cover", "letter")

    for rel, clean in parsed_tex.items():
        m_cls = RE_DOCCLASS.search(clean)
        has_begin_doc = "\\begin{document}" in clean
        has_plain_bye = "\\bye" in clean

        if not m_cls and not has_begin_doc and not has_plain_bye and len(parsed_tex) > 1:
            continue

        score = 0
        if rel in toplevel_readme:
            score += 500
        if m_cls:
            score += 200
        if has_begin_doc:
            score += 150
        if rel not in included_targets:
            score += 100
        else:
            score -= 150

        depth = rel.count("/")
        score -= depth * 40

        stem = rel[:-4] if rel.lower().endswith((".tex", ".ltx")) else rel
        if stem in bbl_stems:
            score += 90

        bname = os.path.basename(rel).lower()
        score += preferred_names.get(bname, 0)
        if bname.startswith(penalized_prefixes):
            score -= 80

        # Tie-break slightly toward larger root file when no .bbl matches
        score += min(25, len(clean) // 4000)

        doc_cls = m_cls.group(1).strip() if m_cls else None
        kind = "latex" if (m_cls or has_begin_doc) else ("plain_tex" if has_plain_bye else "fragment")
        candidates.append((score, rel, doc_cls, kind))

    if not candidates:
        # Fallback: largest root-level .tex
        best_rel = max(parsed_tex.keys(), key=lambda r: (-r.count("/"), len(parsed_tex[r])))
        return {
            "kind": "fragment",
            "main_tex": best_rel,
            "documentclass": None,
            "bundled_cls": False,
            "packages": packages_seen,
            "bundled_stys": sorted(pkg_set & sty_files),
            "eps_only": eps_only,
        }

    candidates.sort(key=lambda x: (-x[0], x[1]))
    _, best_rel, doc_cls, kind = candidates[0]
    return {
        "kind": kind,
        "main_tex": best_rel,
        "documentclass": doc_cls,
        "bundled_cls": bool(doc_cls and doc_cls in cls_files),
        "packages": packages_seen,
        "bundled_stys": sorted(pkg_set & sty_files),
        "eps_only": eps_only,
    }


def make_rlimit_preexec(mem_mb: int):
    mem_bytes = mem_mb * 1024 * 1024

    def _apply():
        try:
            resource.setrlimit(resource.RLIMIT_AS, (mem_bytes, mem_bytes))
        except Exception:
            pass

    return _apply


def run_bounded(
    cmd: list[str],
    cwd: Path,
    timeout_s: float,
    mem_mb: int = 2560,
    extra_env: dict[str, str] | None = None,
) -> dict:
    env = os.environ.copy()
    if extra_env:
        env.update(extra_env)
    t0 = time.monotonic()
    try:
        proc = subprocess.run(
            cmd,
            cwd=str(cwd),
            env=env,
            capture_output=True,
            text=True,
            errors="replace",
            timeout=timeout_s,
            preexec_fn=make_rlimit_preexec(mem_mb),
        )
        wall_ms = (time.monotonic() - t0) * 1000.0
        return {
            "timed_out": False,
            "exit_code": proc.returncode,
            "wall_ms": wall_ms,
            "stdout": proc.stdout,
            "stderr": proc.stderr,
        }
    except subprocess.TimeoutExpired as exc:
        wall_ms = (time.monotonic() - t0) * 1000.0
        return {
            "timed_out": True,
            "exit_code": None,
            "wall_ms": wall_ms,
            "stdout": (exc.stdout or "") if isinstance(exc.stdout, str) else "",
            "stderr": (exc.stderr or "") if isinstance(exc.stderr, str) else "",
        }


def pdf_page_count(pdf_path: Path) -> int | None:
    if not pdf_path.is_file() or pdf_path.stat().st_size < 64:
        return None
    r = run_bounded(["pdfinfo", str(pdf_path)], cwd=pdf_path.parent, timeout_s=8.0, mem_mb=1024)
    if r["timed_out"] or r["exit_code"] != 0:
        return None
    for line in r["stdout"].splitlines():
        if line.startswith("Pages:"):
            try:
                return int(line.split(":", 1)[1].strip())
            except ValueError:
                return None
    return None


def pdftotext_raw(pdf_path: Path) -> str | None:
    if not pdf_path.is_file() or pdf_path.stat().st_size < 64:
        return None
    r = run_bounded(
        ["pdftotext", "-raw", "-enc", "UTF-8", str(pdf_path), "-"],
        cwd=pdf_path.parent,
        timeout_s=10.0,
        mem_mb=1024,
    )
    if r["timed_out"] or r["exit_code"] != 0:
        return None
    return r["stdout"]


def normalize_words(text: str) -> list[str]:
    """Matches `crates/ferritex-cli/src/corpus/reference.rs::normalize_words`."""
    lig_map = {
        "\ufb00": "ff",
        "\ufb01": "fi",
        "\ufb02": "fl",
        "\ufb03": "ffi",
        "\ufb04": "ffl",
        "\ufb05": "st",
        "\ufb06": "st",
        "\u00ad": "-",
        "\u2010": "-",
        "\u2011": "-",
        "µ": "μ",
    }
    expanded_chars = [lig_map.get(ch, ch) for ch in text]
    expanded = "".join(expanded_chars)

    joined: list[str] = []
    pending: str | None = None
    for tok in expanded.split():
        if pending is not None:
            if tok and tok[0].islower():
                tok = pending + tok
            else:
                joined.append(pending + "-")
            pending = None
        if len(tok) > 1 and tok.endswith("-"):
            pending = tok[:-1]
        else:
            joined.append(tok)
    if pending is not None:
        joined.append(pending)

    words: list[str] = []
    for tok in joined:
        # Decompose accents so base Latin letters match precomposed vs combining forms
        decomposed = unicodedata.normalize("NFD", tok)
        cur: list[str] = []
        for ch in decomposed:
            if ch == "-" or ("\u0300" <= ch <= "\u036f"):
                continue
            if ch.isalnum():
                low = ch.lower()
                cur.append("μ" if low == "µ" else low)
            elif cur:
                words.append("".join(cur))
                cur = []
        if cur:
            words.append("".join(cur))
    return words


def bit_parallel_lcs_len(a: list[str], b: list[str]) -> int:
    """Bit-parallel LCS length in Python big-ints (`O(|a|*|b|/word)` fast C-level bit ops)."""
    if len(a) > len(b):
        a, b = b, a
    m = len(a)
    if m == 0:
        return 0
    masks: dict[str, int] = defaultdict(int)
    for i, tok in enumerate(a):
        masks[tok] |= 1 << i
    all_ones = (1 << m) - 1
    v = all_ones
    for tok in b:
        mask = masks.get(tok, 0)
        if not mask:
            continue
        u = v & mask
        v = ((v + u) | (v - u)) & all_ones
    # Zero bits in v equal the LCS length!
    return m - v.bit_count()


def unwrap_tex_log(text: str, width: int = 79) -> str:
    """Undo TeX's log line wrapping at `max_print_line` (79): a line of exactly `width`
    characters continues on the next line."""
    out: list[str] = []
    buf = ""
    for line in text.splitlines():
        buf += line
        if len(line) != width:
            out.append(buf)
            buf = ""
    if buf:
        out.append(buf)
    return "\n".join(out)


def parse_ferritex_diagnostics(stderr_text: str, log_text: str, stdout_text: str = "") -> dict:
    errors: list[str] = []
    undef_macros: list[str] = []
    unsup_pkgs: list[str] = []
    unsup_classes: list[str] = []

    for line in stderr_text.splitlines():
        s = line.strip()
        if ": error:" in s or s.startswith("error:"):
            msg = s.split("error:", 1)[1].strip()
            errors.append(msg)
            m_u = RE_UNDEF_CS.search(msg)
            if m_u and m_u.group(1):
                undef_macros.append(m_u.group(1))

    for src in (stderr_text, log_text):
        for m in RE_UNSUP_PKG.finditer(src):
            pkg = m.group(1)
            if pkg not in unsup_pkgs:
                unsup_pkgs.append(pkg)
        for m in RE_UNSUP_CLS.finditer(src):
            cls = m.group(1)
            if cls not in unsup_classes:
                unsup_classes.append(cls)
        if not undef_macros:
            for m in RE_UNDEF_CS.finditer(src):
                if m.group(1) and m.group(1) not in undef_macros:
                    undef_macros.append(m.group(1))

    approx_kinds = Counter(m.group(1).strip() for m in RE_APPROX.finditer(unwrap_tex_log(log_text)))
    m_total = RE_APPROX_TOTAL.search(stdout_text)
    approx_total = int(m_total.group(1)) if m_total else sum(approx_kinds.values())

    first_err = errors[0] if errors else None
    if not first_err:
        err_cat = "none"
    elif "Undefined control sequence" in first_err:
        err_cat = "undefined_control_sequence"
    elif "File `" in first_err or "not found" in first_err.lower():
        err_cat = "missing_file"
    elif "capacity exceeded" in first_err.lower() or "step limit" in first_err.lower() or "time limit" in first_err.lower():
        err_cat = "capacity_or_budget_limit"
    elif "Missing $" in first_err or "Display math" in first_err or "math" in first_err.lower():
        err_cat = "math_mode_mismatch"
    elif "Runaway argument" in first_err or "File ended while scanning" in first_err:
        err_cat = "runaway_or_eof_scanning"
    elif "Missing number" in first_err or "Illegal unit" in first_err:
        err_cat = "number_or_dimen_scan"
    else:
        err_cat = "other_tex_error"

    return {
        "error_count": len(errors),
        "first_error": first_err,
        "error_category": err_cat,
        "undefined_macros": undef_macros[:15],
        "unsupported_packages": unsup_pkgs,
        "unsupported_classes": unsup_classes,
        "approximations": approx_total,
        "approximation_kinds": dict(approx_kinds.most_common(20)),
    }


def evaluate_one_paper(task: dict) -> dict:
    rec = task["record"]
    corpus_dir = Path(task["corpus_dir"])
    ferritex_bin = Path(task["ferritex_bin"])
    run_pdflatex_flag = task["run_pdflatex"]
    ftx_time_limit_ms = task["ftx_time_limit_ms"]
    pdflatex_timeout_s = task["pdflatex_timeout_s"]

    archive_path = corpus_dir / rec["rel_path"]
    work_root = Path(tempfile.mkdtemp(prefix="ftx-arxiv-"))
    try:
        ok_unpack, unpack_kind = safe_extract_bundle(archive_path, work_root)
        if not ok_unpack:
            return {
                "paper_id": rec["paper_id"],
                "source": rec["source"],
                "category": rec.get("category", "mixed"),
                "status": "unpack_skipped",
                "unpack_detail": unpack_kind,
            }

        meta = find_main_tex_and_metadata(work_root)
        main_rel = meta.get("main_tex")
        if not main_rel or meta["kind"] == "no_tex":
            return {
                "paper_id": rec["paper_id"],
                "source": rec["source"],
                "category": rec.get("category", "mixed"),
                "status": "no_main_tex",
                "unpack_detail": unpack_kind,
            }

        main_path = work_root / main_rel
        compile_cwd = main_path.parent
        tex_arg = main_path.name
        ftx_pdf = compile_cwd / "__ferritex_bench.pdf"

        ftx_run = run_bounded(
            [
                str(ferritex_bin),
                "build",
                tex_arg,
                "-o",
                str(ftx_pdf),
                "--time-limit-ms",
                str(ftx_time_limit_ms),
                "--step-limit",
                "25000000",
            ],
            cwd=compile_cwd,
            timeout_s=(ftx_time_limit_ms / 1000.0) + 6.0,
            mem_mb=3072,
        )

        exit_code = ftx_run["exit_code"]
        crashed = (
            not ftx_run["timed_out"]
            and exit_code is not None
            and (exit_code < 0 or exit_code == 101 or "panicked at" in ftx_run["stderr"])
        )

        stem = Path(tex_arg).stem
        ftx_log_path = compile_cwd / f"{stem}.log"
        ftx_log = (
            ftx_log_path.read_text(encoding="utf-8", errors="replace")
            if ftx_log_path.is_file()
            else ""
        )
        diag = parse_ferritex_diagnostics(ftx_run["stderr"], ftx_log, ftx_run.get("stdout") or "")

        ftx_pages = pdf_page_count(ftx_pdf)
        ftx_pdf_sha256 = (
            hashlib.sha256(ftx_pdf.read_bytes()).hexdigest() if ftx_pdf.is_file() else None
        )
        ftx_text = pdftotext_raw(ftx_pdf) if ftx_pages else None
        ftx_words_list = normalize_words(ftx_text) if ftx_text else []

        result = {
            "paper_id": rec["paper_id"],
            "source": rec["source"],
            "category": rec.get("category", "mixed"),
            "status": "evaluated",
            "tex_kind": meta["kind"],
            "main_tex": main_rel,
            "documentclass": meta["documentclass"],
            "bundled_cls": meta["bundled_cls"],
            "packages": meta["packages"],
            "bundled_stys": meta["bundled_stys"],
            "eps_only": meta["eps_only"],
            "ftx": {
                "exit_code": exit_code,
                "timed_out": ftx_run["timed_out"],
                "crashed": crashed,
                "wall_ms": round(ftx_run["wall_ms"], 2),
                "pdf_written": ftx_pages is not None and ftx_pages > 0,
                "pages": ftx_pages,
                "pdf_sha256": ftx_pdf_sha256,
                "word_count": len(ftx_words_list),
                **diag,
            },
            "ref": None,
        }

        if run_pdflatex_flag:
            # Run pdflatex in an isolated copy so auxiliary files never cross-contaminate
            ref_dir = Path(tempfile.mkdtemp(prefix="ftx-pdfref-"))
            try:
                shutil.copytree(work_root, ref_dir / "src", symlinks=False)
                ref_cwd = (ref_dir / "src" / main_rel).parent
                pass_ms: list[float] = []
                clean_exit = False
                ref_err = None
                for _ in range(2):
                    pr = run_bounded(
                        [
                            "pdflatex",
                            "-no-shell-escape",
                            "-interaction=nonstopmode",
                            "-file-line-error",
                            tex_arg,
                        ],
                        cwd=ref_cwd,
                        timeout_s=pdflatex_timeout_s,
                        mem_mb=3072,
                        extra_env={"max_print_line": "1000"},
                    )
                    pass_ms.append(round(pr["wall_ms"], 2))
                    rlog_path = ref_cwd / f"{stem}.log"
                    rlog = (
                        rlog_path.read_text(encoding="latin-1", errors="replace")
                        if rlog_path.is_file()
                        else pr["stdout"]
                    )
                    if pr["timed_out"]:
                        ref_err = "timeout"
                        break
                    if pr["exit_code"] != 0:
                        for ln in rlog.splitlines():
                            if ln.startswith("! ") or (".tex:" in ln and ": " in ln):
                                ref_err = ln.strip()[:160]
                                break
                        ref_err = ref_err or f"exit_{pr['exit_code']}"
                    else:
                        clean_exit = True
                    if "Rerun to get" not in rlog:
                        break

                ref_pdf = ref_cwd / f"{stem}.pdf"
                ref_pages = pdf_page_count(ref_pdf)
                ref_text = pdftotext_raw(ref_pdf) if ref_pages else None
                ref_words = normalize_words(ref_text) if ref_text else []

                recall = None
                precision = None
                if ref_pages and ref_words:
                    common = bit_parallel_lcs_len(ref_words, ftx_words_list)
                    recall = round(common / len(ref_words), 4)
                    precision = round(common / len(ftx_words_list), 4) if ftx_words_list else 0.0

                result["ref"] = {
                    "ok": bool(ref_pages and len(ref_words) > 0),
                    "clean_exit": clean_exit,
                    "pass_ms": pass_ms,
                    "total_ms": round(sum(pass_ms), 2),
                    "pages": ref_pages,
                    "word_count": len(ref_words),
                    "error": ref_err,
                    "recall": recall,
                    "precision": precision,
                    "page_diff": (ftx_pages - ref_pages) if (ftx_pages is not None and ref_pages is not None) else None,
                }
            finally:
                shutil.rmtree(ref_dir, ignore_errors=True)

        return result
    finally:
        shutil.rmtree(work_root, ignore_errors=True)


def pct(vals: list[float], q: float) -> float:
    if not vals:
        return 0.0
    s = sorted(vals)
    idx = min(len(s) - 1, max(0, int(math.ceil(q * len(s))) - 1))
    return s[idx]


def build_markdown_report(results: list[dict], wall_s: float, args) -> str:
    evaluated = [r for r in results if r.get("status") == "evaluated"]
    skipped = [r for r in results if r.get("status") != "evaluated"]

    by_source = Counter(r["source"] for r in evaluated)
    crashed = [r for r in evaluated if r["ftx"]["crashed"]]
    timed_out = [r for r in evaluated if r["ftx"]["timed_out"]]
    clean_ok = [
        r
        for r in evaluated
        if r["ftx"]["exit_code"] == 0 and r["ftx"]["pdf_written"] and r["ftx"]["word_count"] > 0
    ]
    pdf_with_text = [r for r in evaluated if r["ftx"]["pdf_written"] and r["ftx"]["word_count"] > 0]
    ftx_times = [r["ftx"]["wall_ms"] for r in evaluated if not r["ftx"]["timed_out"]]

    # Reference comparison stats
    ref_ran = [r for r in evaluated if r.get("ref") is not None]
    ref_ok = [r for r in ref_ran if r["ref"]["ok"] and r["ref"]["word_count"] > 0]
    both_pdf = [r for r in ref_ok if r["ftx"]["pdf_written"]]
    recalls = [r["ref"]["recall"] for r in ref_ok if r["ref"]["recall"] is not None]
    precs = [r["ref"]["precision"] for r in ref_ok if r["ref"]["precision"] is not None]
    exact_pages = [r for r in both_pdf if r["ref"]["page_diff"] == 0]
    within_1_page = [r for r in both_pdf if r["ref"]["page_diff"] is not None and abs(r["ref"]["page_diff"]) <= 1]
    strict_pass = [
        r
        for r in ref_ok
        if r["ftx"]["exit_code"] == 0
        and r["ref"]["page_diff"] == 0
        and (r["ref"]["recall"] or 0.0) >= 0.98
        and (r["ref"]["precision"] or 0.0) >= 0.98
    ]
    high_recall_90 = [r for r in ref_ok if (r["ref"]["recall"] or 0.0) >= 0.90]
    high_recall_95 = [r for r in ref_ok if (r["ref"]["recall"] or 0.0) >= 0.95]

    # Aggregations for package-inlining roadmap
    cls_counts = Counter()
    cls_clean = Counter()
    cls_recalls: dict[str, list[float]] = defaultdict(list)

    pkg_counts = Counter()
    bundled_sty_counts = Counter()
    unsup_pkg_counts = Counter()
    undef_cs_counts = Counter()
    err_cat_counts = Counter()

    for r in evaluated:
        cls = r.get("documentclass") or f"<{r.get('tex_kind', 'unknown')}>"
        cls_counts[cls] += 1
        if r["ftx"]["exit_code"] == 0 and r["ftx"]["pdf_written"] and r["ftx"]["word_count"] > 0:
            cls_clean[cls] += 1
        if r.get("ref") and r["ref"].get("ok") and r["ref"].get("recall") is not None:
            cls_recalls[cls].append(r["ref"]["recall"])

        for p in set(r.get("packages", [])):
            pkg_counts[p] += 1
        for bs in set(r.get("bundled_stys", [])):
            bundled_sty_counts[bs] += 1
        for up in set(r["ftx"].get("unsupported_packages", [])):
            unsup_pkg_counts[up] += 1
        for cs in set(r["ftx"].get("undefined_macros", [])):
            undef_cs_counts[cs] += 1
        if r["ftx"]["error_category"] != "none":
            err_cat_counts[r["ftx"]["error_category"]] += 1

    lines: list[str] = []
    lines.append("# Ferritex Real-World arXiv + Hugging Face Benchmark Report\n")
    lines.append(
        f"- **Total papers processed:** {len(results)} ({len(evaluated)} TeX papers evaluated, "
        f"{len(skipped)} non-TeX/skipped) in **{wall_s:.1f}s** (`--jobs {args.jobs}`)\n"
        f"- **Sources evaluated:** `arxiv_bulk` (all disciplines) = **{by_source['arxiv_bulk']}**, "
        f"`hf` (`Vidushee/ArXiv-Papers-150K`, 9 AI/ML/CS/stat categories) = **{by_source['hf']}**"
        + (f", `s3` = **{by_source['s3']}**" if by_source["s3"] else "")
        + "\n"
    )

    n_ev = max(1, len(evaluated))
    approx_counts = [r["ftx"].get("approximations", 0) for r in evaluated]
    approx_kind_totals = Counter()
    approx_kind_papers = Counter()
    for r in evaluated:
        for k, v in (r["ftx"].get("approximation_kinds") or {}).items():
            approx_kind_totals[k] += v
            approx_kind_papers[k] += 1

    lines.append("## Headline: fidelity against pdflatex\n")
    if ref_ran:
        n_ref_ok_h = max(1, len(ref_ok))
        lines.append(
            "Measured on the papers where `pdflatex` produced a reference PDF. A paper passes strictly when Ferritex "
            "reports 0 errors, has exactly pdflatex's page count, and finds >= 98% of pdflatex's words in order "
            "(recall) with >= 98% precision.\n"
        )
        lines.append("| Fidelity (pdflatex-compilable papers) | Result |")
        lines.append("|---|---|")
        lines.append(f"| **Strict pass** | **{len(strict_pass)} / {len(ref_ok)}** ({100.0 * len(strict_pass) / n_ref_ok_h:.1f}%) |")
        lines.append(f"| **Median word recall / precision** | **{pct(recalls, 0.50):.3f}** / **{pct(precs, 0.50):.3f}** |")
        lines.append(f"| **Exact page count / within ±1 page** | **{len(exact_pages)} / {len(ref_ok)}** ({100.0 * len(exact_pages) / n_ref_ok_h:.1f}%) / **{len(within_1_page)} / {len(ref_ok)}** ({100.0 * len(within_1_page) / n_ref_ok_h:.1f}%) |")
        lines.append(f"| **Word recall >= 0.95 / >= 0.90** | **{len(high_recall_95)}** ({100.0 * len(high_recall_95) / n_ref_ok_h:.1f}%) / **{len(high_recall_90)}** ({100.0 * len(high_recall_90) / n_ref_ok_h:.1f}%) |")
        lines.append("")
    else:
        lines.append("_No pdflatex reference was run (`--pdflatex-sample 0`): fidelity is unmeasured. Re-run with `--pdflatex-sample N` or `--with-pdflatex`._\n")
    lines.append(
        f"Approximations (places where the native LaTeX layer knowingly did less than LaTeX; listed in each `.log`): "
        f"median **{pct([float(a) for a in approx_counts], 0.50):.0f}** per paper, mean **{sum(approx_counts) / n_ev:.1f}**; "
        f"**{sum(1 for a in approx_counts if a == 0)} / {len(evaluated)}** papers have none.\n"
    )
    lines.append(
        "_The zero-error build rate below measures robustness (Ferritex finished without reporting an error), "
        "not correctness: a build can be error-free and still differ from pdflatex._\n"
    )

    lines.append("## 1. Robustness & Speed (All Evaluated Papers)\n")
    lines.append("| Metric | Result |")
    lines.append("|---|---|")
    lines.append(f"| **Panics / crashes (`exit 101` or signal)** | **{len(crashed)} / {len(evaluated)}** ({100.0 * len(crashed) / n_ev:.2f}%) |")
    lines.append(f"| **Timeouts (`>{args.ftx_time_limit_ms} ms` budget)** | **{len(timed_out)} / {len(evaluated)}** ({100.0 * len(timed_out) / n_ev:.2f}%) |")
    lines.append(f"| **Zero-error builds producing non-empty PDF** | **{len(clean_ok)} / {len(evaluated)}** ({100.0 * len(clean_ok) / n_ev:.1f}%) |")
    lines.append(f"| **Produced readable PDF with text (incl. error recovery)** | **{len(pdf_with_text)} / {len(evaluated)}** ({100.0 * len(pdf_with_text) / n_ev:.1f}%) |")
    lines.append(
        f"| **`ferritex build` wall time (p50 / p95 / mean)** | **{pct(ftx_times, 0.50):.1f} ms** / **{pct(ftx_times, 0.95):.1f} ms** / **{(sum(ftx_times) / max(1, len(ftx_times))):.1f} ms** |"
    )
    lines.append("")

    if ref_ran:
        n_ref_ok = max(1, len(ref_ok))
        pdf_totals = [r["ref"]["total_ms"] for r in ref_ok]
        pdf_firsts = [r["ref"]["pass_ms"][0] for r in ref_ok if r["ref"]["pass_ms"]]
        ftx_on_ref = [r["ftx"]["wall_ms"] for r in ref_ok]
        speedup_total = (pct(pdf_totals, 0.50) / max(0.1, pct(ftx_on_ref, 0.50))) if ftx_on_ref else 0.0
        speedup_1pass = (pct(pdf_firsts, 0.50) / max(0.1, pct(ftx_on_ref, 0.50))) if ftx_on_ref else 0.0

        lines.append(f"## 2. Differential Comparison vs `pdflatex` ({len(ref_ran)} sampled papers)\n")
        lines.append(
            f"Note: `pdflatex -no-shell-escape -interaction=nonstopmode` produced a reference PDF on **{len(ref_ok)} / {len(ref_ran)}** "
            f"({100.0 * len(ref_ok) / len(ref_ran):.1f}%) wild tarballs under the current TeX Live installation "
            f"(failures in upstream tarballs are typically `.eps`-only PostScript papers needing `latex+dvips` or obsolete `.sty` files). "
            f"Fidelity below is measured on the **{len(ref_ok)}** papers where `pdflatex` produced a reference PDF:\n"
        )
        lines.append("| Differential Check (on `pdflatex`-compilable papers) | Result |")
        lines.append("|---|---|")
        lines.append(
            f"| **Median speed: `ferritex` vs `pdflatex`** | **{pct(ftx_on_ref, 0.50):.1f} ms** vs **{pct(pdf_totals, 0.50):.1f} ms** (**{speedup_total:.1f}x faster** total; **{speedup_1pass:.1f}x** vs 1st pass {pct(pdf_firsts, 0.50):.1f} ms) |"
        )
        lines.append(f"| **Ferritex produced non-empty PDF** | **{len([r for r in ref_ok if r['ftx']['pdf_written'] and r['ftx']['word_count'] > 0])} / {len(ref_ok)}** ({100.0 * len([r for r in ref_ok if r['ftx']['pdf_written'] and r['ftx']['word_count'] > 0]) / n_ref_ok:.1f}%) |")
        lines.append(f"| **Word recall ≥ 0.95 / ≥ 0.90** | **{len(high_recall_95)} / {len(ref_ok)}** ({100.0 * len(high_recall_95) / n_ref_ok:.1f}%) / **{len(high_recall_90)} / {len(ref_ok)}** ({100.0 * len(high_recall_90) / n_ref_ok:.1f}%) |")
        lines.append(f"| **Median word recall / precision (across all {len(ref_ok)} papers)** | **{pct(recalls, 0.50):.3f}** / **{pct(precs, 0.50):.3f}** |")
        lines.append(f"| **Exact page count match / within ±1 page** | **{len(exact_pages)} / {len(ref_ok)}** ({100.0 * len(exact_pages) / n_ref_ok:.1f}%) / **{len(within_1_page)} / {len(ref_ok)}** ({100.0 * len(within_1_page) / n_ref_ok:.1f}%) |")
        lines.append(f"| **Strict corpus pass (0 errors, exact pages, recall & prec ≥ 0.98)** | **{len(strict_pass)} / {len(ref_ok)}** ({100.0 * len(strict_pass) / n_ref_ok:.1f}%) |")
        lines.append("")

    if approx_kind_totals:
        lines.append("## 2b. Most Frequent Approximations (native-layer gaps to fix next)\n")
        lines.append("| Approximation | Papers | Occurrences |")
        lines.append("|---|---:|---:|")
        for k, papers in approx_kind_papers.most_common(25):
            lines.append(f"| {k} | {papers} | {approx_kind_totals[k]} |")
        lines.append("")

    lines.append("## 3. Top Document Classes (`\\documentclass`) — Native Inlining Targets\n")
    lines.append("| Document Class | Papers | Zero-Error Build | Median Word Recall (sample) |")
    lines.append("|---|---:|---:|---:|")
    for cls, cnt in cls_counts.most_common(18):
        ok_c = cls_clean[cls]
        recs = cls_recalls.get(cls, [])
        med_r = f"{pct(recs, 0.50):.3f} (n={len(recs)})" if recs else "-"
        lines.append(f"| `{cls}` | {cnt} | {ok_c}/{cnt} ({100.0 * ok_c / cnt:.0f}%) | {med_r} |")
    lines.append("")

    lines.append("## 4. Top Packages Overall & Top Unsupported Packages (Highest-ROI to Inline)\n")
    lines.append("### 4a. Most Requested Packages Across Corpus (`\\usepackage`)\n")
    lines.append("| Package | Papers | Status in Ferritex |")
    lines.append("|---|---:|---|")
    for pkg, cnt in pkg_counts.most_common(20):
        ign = unsup_pkg_counts.get(pkg, 0)
        status = f"Unsupported/ignored ({ign} warns)" if ign > 0 else "Built-in native support"
        lines.append(f"| `{pkg}` | {cnt} | {status} |")
    lines.append("")

    lines.append("### 4b. Top Currently Unsupported Packages Flagged by Ferritex\n")
    lines.append("| Package (`\\usepackage`) | Papers Warned | Bundled `.sty` in Paper Tarball? |")
    lines.append("|---|---:|---:|")
    for pkg, cnt in unsup_pkg_counts.most_common(25):
        b_cnt = bundled_sty_counts.get(pkg, 0)
        b_str = f"Yes ({b_cnt} papers)" if b_cnt else "No (TeX Live)"
        lines.append(f"| `{pkg}` | {cnt} | {b_str} |")
    lines.append("")

    lines.append("## 5. Top Undefined Control Sequences & Error Categories\n")
    lines.append("### Error Categories (first error per failing paper)\n")
    lines.append("| Category | Papers |")
    lines.append("|---|---:|")
    for cat, cnt in err_cat_counts.most_common(10):
        lines.append(f"| `{cat}` | {cnt} |")
    lines.append("")

    if undef_cs_counts:
        lines.append("### Top Undefined Control Sequences (`Undefined control sequence \\...`)\n")
        lines.append("| Control Sequence | Distinct Papers Hitting It |")
        lines.append("|---|---:|")
        for cs, cnt in undef_cs_counts.most_common(25):
            lines.append(f"| `{cs}` | {cnt} |")
        lines.append("")

    if crashed:
        lines.append("## 6. Crash / Panic List (Must Fix First!)\n")
        for r in crashed[:20]:
            lines.append(f"- `{r['paper_id']}` (`{r['source']}` / `{r['main_tex']}`): exit `{r['ftx']['exit_code']}`")
        lines.append("")

    return "\n".join(lines) + "\n"


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--corpus-dir", default="bench-data/arxiv", help="Directory containing manifest.jsonl")
    ap.add_argument("--ferritex", default="target/release/ferritex", help="Path to release ferritex binary")
    ap.add_argument("--limit", type=int, default=0, help="Max papers to run (0 = all in manifest)")
    ap.add_argument(
        "--pdflatex-sample",
        type=int,
        default=300,
        help="Number of papers to also compile with pdflatex for fidelity comparison (-1 = all, 0 = none)",
    )
    ap.add_argument("--with-pdflatex", action="store_true", help="Run pdflatex on EVERY evaluated paper")
    ap.add_argument("--ftx-time-limit-ms", type=int, default=8000, help="Per-paper Ferritex time limit (ms)")
    ap.add_argument("--pdflatex-timeout-s", type=float, default=25.0, help="Per-pass pdflatex timeout (s)")
    ap.add_argument("--jobs", type=int, default=max(4, (os.cpu_count() or 8) // 2), help="Worker processes")
    ap.add_argument("--seed", type=int, default=42, help="Deterministic RNG seed for stratified sampling")
    ap.add_argument("--out-dir", default="bench-data/arxiv/latest-run", help="Directory for results.jsonl and report.md")
    args = ap.parse_args()

    corpus_dir = Path(args.corpus_dir).resolve()
    manifest_path = corpus_dir / "manifest.jsonl"
    ferritex_bin = Path(args.ferritex).resolve()
    out_dir = Path(args.out_dir).resolve()
    out_dir.mkdir(parents=True, exist_ok=True)

    if not manifest_path.is_file():
        sys.exit(f"error: manifest not found at {manifest_path} (run tools/fetch_arxiv_bench.py first)")
    if not ferritex_bin.is_file():
        sys.exit(f"error: ferritex binary not found at {ferritex_bin} (run cargo build --release)")

    records = []
    with manifest_path.open("r", encoding="utf-8") as mf:
        for line in mf:
            if line.strip():
                records.append(json.loads(line))

    rng = random.Random(args.seed)
    if args.limit > 0 and len(records) > args.limit:
        # Stratified sample preserving source mix
        rng.shuffle(records)
        records = records[: args.limit]

    n_total = len(records)
    if args.with_pdflatex or args.pdflatex_sample < 0:
        ref_ids = {r["paper_id"] for r in records}
    elif args.pdflatex_sample > 0:
        # Stratified sample evenly across sources
        by_src: dict[str, list[dict]] = defaultdict(list)
        for r in records:
            by_src[r["source"]].append(r)
        picked: list[str] = []
        per_src = max(1, args.pdflatex_sample // max(1, len(by_src)))
        for src, items in sorted(by_src.items()):
            copy_items = list(items)
            rng.shuffle(copy_items)
            picked.extend(x["paper_id"] for x in copy_items[:per_src])
        if len(picked) < min(args.pdflatex_sample, n_total):
            picked_set = set(picked)
            rest = [r["paper_id"] for r in records if r["paper_id"] not in picked_set]
            rng.shuffle(rest)
            picked.extend(rest[: min(args.pdflatex_sample, n_total) - len(picked)])
        ref_ids = set(picked)
    else:
        ref_ids = set()

    print(
        f"Running Ferritex benchmark on {n_total} papers "
        f"(pdflatex differential oracle on {len(ref_ids)} papers, jobs={args.jobs})...",
        flush=True,
    )

    tasks = [
        {
            "record": r,
            "corpus_dir": str(corpus_dir),
            "ferritex_bin": str(ferritex_bin),
            "run_pdflatex": r["paper_id"] in ref_ids,
            "ftx_time_limit_ms": args.ftx_time_limit_ms,
            "pdflatex_timeout_s": args.pdflatex_timeout_s,
        }
        for r in records
    ]

    t0 = time.monotonic()
    results: list[dict] = []
    results_jsonl = out_dir / "results.jsonl"
    with results_jsonl.open("w", encoding="utf-8") as out_f:
        with ProcessPoolExecutor(max_workers=args.jobs) as pool:
            futs = [pool.submit(evaluate_one_paper, t) for t in tasks]
            for idx, fut in enumerate(as_completed(futs), 1):
                res = fut.result()
                results.append(res)
                out_f.write(json.dumps(res, sort_keys=True) + "\n")
                if idx % 200 == 0 or idx == n_total:
                    elapsed = time.monotonic() - t0
                    ev = sum(1 for x in results if x.get("status") == "evaluated")
                    pdfs = sum(
                        1
                        for x in results
                        if x.get("status") == "evaluated" and x["ftx"]["pdf_written"]
                    )
                    print(
                        f"  [{idx:4d}/{n_total}] {elapsed:5.1f}s | evaluated={ev}, pdf_written={pdfs}",
                        flush=True,
                    )

    wall_s = time.monotonic() - t0
    report_md = build_markdown_report(results, wall_s, args)
    report_path = out_dir / "report.md"
    report_path.write_text(report_md, encoding="utf-8")
    print("\n" + report_md, flush=True)
    print(f"Saved detailed per-paper JSONL -> {results_jsonl}")
    print(f"Saved markdown summary report  -> {report_path}")


if __name__ == "__main__":
    main()
