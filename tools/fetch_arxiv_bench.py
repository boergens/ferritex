#!/usr/bin/env python3
"""Fetch thousands of real arXiv LaTeX source bundles without touching arxiv.org.

Sources (zero load on arxiv.org interactive servers):
  1. Official arXiv bulk `.tar` archives (`arXiv_src_YYMM_NNN.tar`) mirrored on
     Internet Archive (`https://archive.org/download/arXiv_src_...`), covering all
     arXiv disciplines (math, physics, astro-ph, cond-mat, hep-th, q-bio, stat, cs).
  2. Hugging Face `Vidushee/ArXiv-Papers-150K` raw source `.tar` shards across all
     9 categories (cs.LG, cs.CV, cs.CL, cs.AI, stat.ML, cs.NE, cs.RO, cs.SD, eess.AS),
     streamed directly over HTTPS so multi-category samples do not require pulling
     hundreds of gigabytes.
  3. Optional official AWS S3 Requester Pays (`s3://arxiv/src/`, `--s3-shards ...`)
     when an AWS IAM principal with requester-pays `s3:GetObject` access is configured.

Usage:
  tools/fetch_arxiv_bench.py [--out-dir bench-data/arxiv]
                             [--arxiv-count 1250] [--hf-count 1250]
                             [--max-paper-mb 12.0] [--jobs 4]
"""

import argparse
from concurrent.futures import ThreadPoolExecutor, as_completed
import gzip
import hashlib
import io
import json
import os
from pathlib import Path
import subprocess
import sys
import tarfile
import threading
import time
import urllib.parse
import urllib.request

USER_AGENT = "ferritex-bench-fetcher/0.1 (https://github.com/boergens/ferritex)"

DEFAULT_ARCHIVE_ORG_SHARDS = [
    "arXiv_src_2010_090",
    "arXiv_src_2010_080",
    "arXiv_src_2010_076",
    "arXiv_src_2007_054",
    "arXiv_src_2006_047",
    "arXiv_src_1902_017",
    "arXiv_src_1804_026",
    "arXiv_src_1804_029",
]

HF_REPO = "Vidushee/ArXiv-Papers-150K"
HF_CATEGORIES = [
    "cs.LG",
    "cs.CV",
    "cs.CL",
    "cs.AI",
    "stat.ML",
    "cs.NE",
    "cs.RO",
    "cs.SD",
    "eess.AS",
]


def http_open(url: str, timeout: int = 45):
    req = urllib.request.Request(url, headers={"User-Agent": USER_AGENT})
    return urllib.request.urlopen(req, timeout=timeout)


def looks_like_tex_bundle(raw_gz: bytes) -> bool:
    """Return True if `raw_gz` is a valid gzip whose payload is a tar or TeX text (not PDF/HTML/PS)."""
    try:
        with gzip.GzipFile(fileobj=io.BytesIO(raw_gz)) as gz:
            head = gz.read(2048)
    except Exception:
        return False
    if not head:
        return False
    if head.startswith(b"%PDF-") or head.startswith(b"%!PS-Adobe"):
        return False
    # POSIX ustar magic at offset 257, or GNU tar, or plausible TeX source
    if len(head) > 262 and head[257:262] == b"ustar":
        return True
    try:
        # Try opening as tar directly from memory prefix if full decompression works
        with tarfile.open(fileobj=io.BytesIO(raw_gz), mode="r:gz") as tf:
            for idx, m in enumerate(tf):
                if m.name.lower().endswith((".tex", ".ltx", "00readme.xxx")):
                    return True
                if idx > 60:
                    break
            return False
    except tarfile.ReadError:
        # Single-file gzipped .tex submission
        lower = head.lower()
        return (
            b"\\documentclass" in lower
            or b"\\documentstyle" in lower
            or b"\\begin{document}" in lower
            or b"\\input" in lower
            or b"\\bye" in lower
        )
    except Exception:
        return False


def normalize_paper_id(member_name: str) -> str:
    base = os.path.basename(member_name)
    for ext in (".tar.gz", ".tgz", ".gz"):
        if base.endswith(ext):
            base = base[: -len(ext)]
            break
    return base.replace("/", "_")


def discover_more_archive_org_shards(existing: list[str], limit: int = 40) -> list[str]:
    q = urllib.parse.quote("identifier:arXiv_src_2*")
    url = (
        f"https://archive.org/advancedsearch.php?q={q}"
        f"&fl[]=identifier,item_size&sort[]=identifier+desc&rows={limit}&output=json"
    )
    out = list(existing)
    seen = set(out)
    try:
        with http_open(url, timeout=15) as r:
            docs = json.loads(r.read().decode())["response"]["docs"]
        for d in docs:
            ident = d.get("identifier", "")
            size = int(d.get("item_size") or 0)
            if ident and ident not in seen and size > 50_000_000:
                out.append(ident)
                seen.add(ident)
    except Exception as exc:
        print(f"[warn] Archive.org shard discovery fallback: {exc}", file=sys.stderr)
    return out


def resolve_archive_org_tar_url(shard_id: str) -> str | None:
    meta_url = f"https://archive.org/metadata/{shard_id}"
    with http_open(meta_url, timeout=20) as r:
        meta = json.loads(r.read().decode())
    for f in meta.get("files", []):
        name = f.get("name", "")
        if name.endswith(".tar"):
            return f"https://archive.org/download/{shard_id}/{urllib.parse.quote(name)}"
    return None


def list_hf_category_parts(category: str) -> list[str]:
    api_url = f"https://huggingface.co/api/datasets/{HF_REPO}/tree/main/{urllib.parse.quote(category)}"
    with http_open(api_url, timeout=20) as r:
        items = json.loads(r.read().decode())
    parts = [
        it["path"]
        for it in items
        if it.get("type") == "file" and it.get("path", "").endswith(".tar")
    ]
    parts.sort()
    return parts


class ManifestStore:
    def __init__(self, out_dir: Path):
        self.out_dir = out_dir
        self.manifest_path = out_dir / "manifest.jsonl"
        self.lock = threading.Lock()
        self.seen_ids: set[str] = set()
        self.counts = {"arxiv_bulk": 0, "hf": 0, "s3": 0}
        if self.manifest_path.is_file():
            with self.manifest_path.open("r", encoding="utf-8") as f:
                for line in f:
                    line = line.strip()
                    if not line:
                        continue
                    try:
                        rec = json.loads(line)
                    except json.JSONDecodeError:
                        continue
                    rel = rec.get("rel_path", "")
                    if rel and (out_dir / rel).is_file():
                        pid = rec["paper_id"]
                        self.seen_ids.add(pid)
                        src = rec.get("source", "")
                        if src in self.counts:
                            self.counts[src] += 1

    def claim_and_save(
        self,
        paper_id: str,
        source: str,
        shard: str,
        category: str,
        rel_path: str,
        raw_bytes: bytes,
        target_for_source: int,
    ) -> bool:
        with self.lock:
            if self.counts[source] >= target_for_source:
                return False
            if paper_id in self.seen_ids:
                return False
            self.seen_ids.add(paper_id)
            self.counts[source] += 1

        dest = self.out_dir / rel_path
        dest.parent.mkdir(parents=True, exist_ok=True)
        tmp = dest.with_suffix(dest.suffix + ".tmp")
        tmp.write_bytes(raw_bytes)
        tmp.replace(dest)
        digest = hashlib.sha256(raw_bytes).hexdigest()
        rec = {
            "paper_id": paper_id,
            "source": source,
            "shard": shard,
            "category": category,
            "rel_path": rel_path,
            "bytes": len(raw_bytes),
            "sha256": digest,
        }
        with self.lock:
            with self.manifest_path.open("a", encoding="utf-8") as mf:
                mf.write(json.dumps(rec, sort_keys=True) + "\n")
        return True

    def source_done(self, source: str, target: int) -> bool:
        with self.lock:
            return self.counts[source] >= target


def stream_archive_org_shard(
    shard_id: str,
    store: ManifestStore,
    target_total: int,
    per_shard_cap: int,
    max_bytes: int,
) -> tuple[str, int, int]:
    saved = 0
    skipped = 0
    if store.source_done("arxiv_bulk", target_total):
        return (shard_id, 0, 0)
    tar_url = resolve_archive_org_tar_url(shard_id)
    if not tar_url:
        return (shard_id, 0, 0)

    with http_open(tar_url, timeout=60) as resp:
        with tarfile.open(fileobj=resp, mode="r|*") as tf:
            for member in tf:
                if store.source_done("arxiv_bulk", target_total) or saved >= per_shard_cap:
                    break
                if not member.isfile():
                    continue
                name = member.name
                if not name.endswith((".gz", ".tar.gz", ".tgz")):
                    skipped += 1
                    continue
                if member.size <= 64 or member.size > max_bytes:
                    skipped += 1
                    continue
                fobj = tf.extractfile(member)
                if fobj is None:
                    continue
                raw = fobj.read()
                if not looks_like_tex_bundle(raw):
                    skipped += 1
                    continue
                pid = normalize_paper_id(name)
                prefix = pid.split(".")[0] if "." in pid else pid[:4]
                rel_path = f"papers/arxiv_bulk/{prefix}/{pid}.gz"
                if store.claim_and_save(
                    pid, "arxiv_bulk", shard_id, "mixed", rel_path, raw, target_total
                ):
                    saved += 1
    return (shard_id, saved, skipped)


def stream_hf_category(
    category: str,
    store: ManifestStore,
    target_total: int,
    per_cat_cap: int,
    max_bytes: int,
) -> tuple[str, int, int]:
    saved = 0
    skipped = 0
    if store.source_done("hf", target_total):
        return (category, 0, 0)
    parts = list_hf_category_parts(category)
    for part_path in parts:
        if store.source_done("hf", target_total) or saved >= per_cat_cap:
            break
        url = f"https://huggingface.co/datasets/{HF_REPO}/resolve/main/{ urllib.parse.quote(part_path) }"
        with http_open(url, timeout=60) as resp:
            with tarfile.open(fileobj=resp, mode="r|*") as tf:
                for member in tf:
                    if store.source_done("hf", target_total) or saved >= per_cat_cap:
                        break
                    if not member.isfile():
                        continue
                    name = member.name
                    if not name.endswith((".gz", ".tar.gz", ".tgz")):
                        skipped += 1
                        continue
                    if member.size <= 64 or member.size > max_bytes:
                        skipped += 1
                        continue
                    fobj = tf.extractfile(member)
                    if fobj is None:
                        continue
                    raw = fobj.read()
                    if not looks_like_tex_bundle(raw):
                        skipped += 1
                        continue
                    pid = normalize_paper_id(name)
                    rel_path = f"papers/hf/{category}/{pid}.tar.gz"
                    if store.claim_and_save(
                        pid, "hf", part_path, category, rel_path, raw, target_total
                    ):
                        saved += 1
    return (category, saved, skipped)


def fetch_s3_shards(
    s3_keys: list[str],
    store: ManifestStore,
    target_total: int,
    max_bytes: int,
    out_dir: Path,
) -> int:
    """Optional S3 Requester Pays fetcher (`s3://arxiv/src/<key>`)."""
    saved = 0
    tmp_dir = out_dir / "_s3_tmp"
    tmp_dir.mkdir(parents=True, exist_ok=True)
    for key in s3_keys:
        if store.source_done("s3", target_total):
            break
        s3_uri = key if key.startswith("s3://") else f"s3://arxiv/src/{key}"
        local_tar = tmp_dir / os.path.basename(s3_uri)
        cmd = ["aws", "s3", "cp", s3_uri, str(local_tar), "--request-payer", "requester"]
        proc = subprocess.run(cmd, capture_output=True, text=True)
        if proc.returncode != 0:
            print(
                f"[warn] S3 download failed for {s3_uri} (check requester-pays IAM policy):\n"
                f"       {proc.stderr.strip()}",
                file=sys.stderr,
            )
            break
        try:
            with tarfile.open(local_tar, mode="r:*") as tf:
                for member in tf:
                    if store.source_done("s3", target_total):
                        break
                    if not member.isfile() or not member.name.endswith((".gz", ".tar.gz", ".tgz")):
                        continue
                    if member.size <= 64 or member.size > max_bytes:
                        continue
                    fobj = tf.extractfile(member)
                    if fobj is None:
                        continue
                    raw = fobj.read()
                    if not looks_like_tex_bundle(raw):
                        continue
                    pid = normalize_paper_id(member.name)
                    rel_path = f"papers/s3/{pid}.gz"
                    if store.claim_and_save(
                        pid, "s3", os.path.basename(s3_uri), "mixed", rel_path, raw, target_total
                    ):
                        saved += 1
        finally:
            local_tar.unlink(missing_ok=True)
    return saved


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--out-dir", default="bench-data/arxiv", help="Output corpus directory")
    ap.add_argument("--arxiv-count", type=int, default=1250, help="Target papers from official arXiv_src bulk tars")
    ap.add_argument("--hf-count", type=int, default=1250, help="Target papers from Hugging Face ArXiv-Papers-150K")
    ap.add_argument("--s3-shards", nargs="*", default=[], help="Optional s3://arxiv/src/ tar filenames")
    ap.add_argument("--s3-count", type=int, default=0, help="Target papers from S3 requester-pays shards")
    ap.add_argument("--max-paper-mb", type=float, default=12.0, help="Max compressed size per paper archive (MB)")
    ap.add_argument("--jobs", type=int, default=4, help="Concurrent shard download streams")
    args = ap.parse_args()

    out_dir = Path(args.out_dir).resolve()
    out_dir.mkdir(parents=True, exist_ok=True)
    max_bytes = int(args.max_paper_mb * 1024 * 1024)

    store = ManifestStore(out_dir)
    t0 = time.monotonic()
    print(
        f"Corpus directory : {out_dir}\n"
        f"Existing papers  : arxiv_bulk={store.counts['arxiv_bulk']}, hf={store.counts['hf']}, s3={store.counts['s3']}\n"
        f"Target papers    : arxiv_bulk={args.arxiv_count}, hf={args.hf_count}, s3={args.s3_count} "
        f"(max {args.max_paper_mb:.1f} MB/paper, jobs={args.jobs})",
        flush=True,
    )

    # 1. Fetch from official arXiv_src bulk tars (via Archive.org mirror) + Hugging Face shards in parallel
    shards = list(DEFAULT_ARCHIVE_ORG_SHARDS)
    if args.arxiv_count > 1000:
        shards = discover_more_archive_org_shards(shards, limit=max(30, args.arxiv_count // 100))

    # Spread target across shards / categories so the benchmark isn't dominated by one month or one conference
    while not store.source_done("arxiv_bulk", args.arxiv_count) or not store.source_done("hf", args.hf_count):
        before = dict(store.counts)
        futures = []
        with ThreadPoolExecutor(max_workers=args.jobs) as pool:
            if not store.source_done("arxiv_bulk", args.arxiv_count) and shards:
                rem_arxiv = args.arxiv_count - store.counts["arxiv_bulk"]
                batch_shards = shards[: max(1, min(len(shards), max(args.jobs, (rem_arxiv // 180) + 2)))]
                shards = shards[len(batch_shards) :]
                per_shard = max(80, (rem_arxiv // len(batch_shards)) + 40)
                for sh in batch_shards:
                    futures.append(
                        (
                            "arxiv_bulk",
                            sh,
                            pool.submit(
                                stream_archive_org_shard,
                                sh,
                                store,
                                args.arxiv_count,
                                per_shard,
                                max_bytes,
                            ),
                        )
                    )

            if not store.source_done("hf", args.hf_count):
                rem_hf = args.hf_count - store.counts["hf"]
                per_cat = max(25, (rem_hf // len(HF_CATEGORIES)) + 25)
                for cat in HF_CATEGORIES:
                    futures.append(
                        (
                            "hf",
                            cat,
                            pool.submit(
                                stream_hf_category,
                                cat,
                                store,
                                args.hf_count,
                                per_cat,
                                max_bytes,
                            ),
                        )
                    )

            if not futures:
                break

            for kind, label, fut in futures:
                try:
                    name, saved, skipped = fut.result()
                    print(
                        f"  [{kind:<10}] {name:<22} +{saved:4d} papers (skipped {skipped:4d}) | "
                        f"totals: arxiv_bulk={store.counts['arxiv_bulk']}, hf={store.counts['hf']}",
                        flush=True,
                    )
                except Exception as exc:
                    print(f"  [warn] {kind} {label} stream ended early: {exc}", file=sys.stderr, flush=True)

        # Avoid infinite loop if network/shards yielded zero progress
        if store.counts == before and not shards:
            break
        # If HF already ran part_000..N in one pass and still short, break if no progress
        if store.counts == before:
            break

    if args.s3_shards and args.s3_count > 0:
        fetch_s3_shards(args.s3_shards, store, args.s3_count, max_bytes, out_dir)

    elapsed = time.monotonic() - t0
    total_papers = sum(store.counts.values())
    total_bytes = 0
    if store.manifest_path.is_file():
        with store.manifest_path.open("r", encoding="utf-8") as mf:
            for line in mf:
                if line.strip():
                    total_bytes += json.loads(line).get("bytes", 0)

    print(
        f"\nDone in {elapsed:.1f}s: {total_papers} unique LaTeX paper bundles "
        f"({total_bytes / (1024 * 1024):.1f} MB compressed)\n"
        f"  arxiv_bulk : {store.counts['arxiv_bulk']}\n"
        f"  hf         : {store.counts['hf']}\n"
        f"  s3         : {store.counts['s3']}\n"
        f"  manifest   : {store.manifest_path}",
        flush=True,
    )


if __name__ == "__main__":
    main()
