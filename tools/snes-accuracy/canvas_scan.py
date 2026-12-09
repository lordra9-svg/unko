#!/usr/bin/env python3
"""Measure how many SNES ledger rows were captured on the wrong ares canvas.

The ledger's `region` field is compared with the canvas ares actually produces
when `ARES_REGION` is unset. ares then asks the mia database, which has no entry
for betas/protos/unlicensed/pirate/homebrew images; for those it can pick PAL,
dumping a 564x288 canvas that the old NTSC crop scored as if it were 564x242.
Older ledger rows can also have a stale `region` that disagrees with both the
header and ares.

This scan re-runs *only* the ares capture at the ledger's frame count, with
`ARES_REGION` deliberately unset (the historical behaviour), and compares the
canvas ares actually produced with the region the row claims. It never writes to
the ledger.

Usage:
    # Full population (unique SHA-256, ~40 min at 10 workers on this machine)
    python3 tools/snes-accuracy/canvas_scan.py --all --out /var/tmp/canvas-scan \
        --workers 10

    # Honest high-yield sample: every title that looks beta/proto/unl/pirate/
    # aftermarket/homebrew plus N per claimed-region stratum of the rest.
    python3 tools/snes-accuracy/canvas_scan.py --suspicious --per-stratum 20 \
        --out /var/tmp/canvas-scan-sample --workers 10

Output: `<out>/canvas-scan.jsonl` (one row per unique SHA-256), a resumable
key by SHA-256, and a summary on stdout. Exit status is 0 even when mismatches
are found; this is a measurement, not a gate.
"""

from __future__ import annotations

import argparse
import concurrent.futures
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import zipfile

import region as region_mod

_HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(_HERE))
CAPTURE = os.path.join(ROOT, "tools/snes-oracle/ares-capture.sh")
DEFAULT_LEDGER = os.path.join(ROOT, "compatibility/accuracy-snes.jsonl")
DEFAULT_DIR = os.environ.get(
    "UNKO_SNES_DIR",
    "/var/home/Lordra/ai/refs/Minerva_Myrient/No-Intro/"
    "Nintendo - Super Nintendo Entertainment System",
)

SUSPICIOUS = re.compile(
    r"\((Beta|Proto|Unl|Pirate|Aftermarket|Homebrew|Hack|Alt|Sample|Demo|"
    r"Competition|Program|Test|Kiosk|NP)[^)]*\)",
    re.I,
)
ROM_SUFFIXES = (".sfc", ".smc", ".swc", ".fig")


def is_suspicious(title):
    return bool(SUSPICIOUS.search(title or ""))


def load_rows(path):
    rows = []
    with open(path) as source:
        for line in source:
            line = line.strip()
            if not line:
                continue
            row = json.loads(line)
            if row.get("status") == "ok" and row.get("sha256"):
                rows.append(row)
    return rows


def dedupe(rows):
    """One representative per SHA-256; a pathed row wins, then the first."""
    by_sha = {}
    for row in rows:
        sha = row["sha256"]
        current = by_sha.get(sha)
        if current is None or (not current.get("path") and row.get("path")):
            by_sha[sha] = row
    return list(by_sha.values())


def rom_path(row):
    path = row.get("path")
    if path and os.path.exists(path):
        return path
    candidate = os.path.join(DEFAULT_DIR, (row.get("title") or "") + ".zip")
    return candidate if os.path.exists(candidate) else None


def _member_bytes(zf, name):
    data = zf.read(name)
    # Mirror run.py: strip a 512-byte copier header when the size says so.
    if len(data) % 1024 == 512:
        data = data[512:]
    return data


def extract_matching(zip_path, want_sha, out_path):
    """Extract the member whose SHA-256 matches, or return None."""
    with zipfile.ZipFile(zip_path) as zf:
        names = [
            n
            for n in zf.namelist()
            if n.lower().endswith(ROM_SUFFIXES) and not n.endswith("/")
        ]
        for name in names:
            data = _member_bytes(zf, name)
            if hashlib.sha256(data).hexdigest() == want_sha:
                with open(out_path, "wb") as out:
                    out.write(data)
                return name
    return None


def capture(job):
    """Run one ares capture with ARES_REGION unset and report the canvas."""
    result = {
        "sha256": job["sha256"],
        "title": job["title"],
        "claimed_region": job["claimed_region"],
        "claimed_canvas": "x".join(map(str, region_mod.expected_canvas(job["claimed_region"]))),
        "selected": job["selected"],
        "frames": job["frames"],
    }
    zip_path = rom_path(job)
    if not zip_path:
        result.update(verdict="no_rom", error="ROM archive not found")
        return result
    work = tempfile.mkdtemp(prefix="canvas-scan-", dir=job["tmp"])
    try:
        rom = os.path.join(work, "game.sfc")
        member = extract_matching(zip_path, job["sha256"], rom)
        if member is None:
            result.update(verdict="sha_mismatch", error=f"{zip_path}: no member matches SHA-256")
            return result
        result["member"] = member
        outdir = os.path.join(work, "ares")
        os.makedirs(outdir, exist_ok=True)
        env = os.environ.copy()
        env.pop("ARES_REGION", None)  # reproduce the historical natural choice
        env.pop("ARES_RAW_AUDIO", None)
        env["TMPDIR"] = work
        proc = subprocess.run(
            [CAPTURE, rom, str(job["frames"]), outdir],
            capture_output=True,
            text=True,
            env=env,
        )
        if proc.returncode != 0:
            result.update(
                verdict="capture_error",
                error=(proc.stderr or proc.stdout).strip().splitlines()[-1][:240]
                if (proc.stderr or proc.stdout).strip()
                else f"exit {proc.returncode}",
            )
            return result
        frame = os.path.join(outdir, "frame.raw")
        size = os.path.getsize(frame)
        result["actual_bytes"] = size
        try:
            width, height = region_mod.canvas_dims(size)
            result["actual_canvas"] = f"{width}x{height}"
        except ValueError:
            result["actual_canvas"] = "unknown"
        expected = region_mod.expected_bytes(job["claimed_region"])
        result["expected_bytes"] = expected
        result["verdict"] = "match" if size == expected else "mismatch"
        return result
    except Exception as error:  # noqa: BLE001 - surface one row's failure, keep scanning
        result.update(verdict="error", error=str(error)[:240])
        return result
    finally:
        shutil.rmtree(work, ignore_errors=True)


def select(rows, args):
    by_sha = dedupe(rows)
    if args.suspicious:
        suspicious = [r for r in by_sha if is_suspicious(r.get("title"))]
        rest = [r for r in by_sha if not is_suspicious(r.get("title"))]
        # Deterministic envelope: evenly spaced picks per claimed region.
        picked = list(suspicious)
        for claimed in ("NTSC", "PAL"):
            band = sorted(
                (r for r in rest if r.get("region") == claimed),
                key=lambda r: r["sha256"],
            )
            if args.per_stratum and len(band) > args.per_stratum:
                step = len(band) / args.per_stratum
                band = [band[int(i * step)] for i in range(args.per_stratum)]
            picked.extend(band)
        by_sha = picked
    by_sha.sort(key=lambda r: (r.get("region") or "", r.get("title") or ""))
    if args.limit:
        by_sha = by_sha[: args.limit]
    return by_sha


def summarise(results):
    from collections import Counter

    verdicts = Counter(r["verdict"] for r in results)
    print(f"captured {len(results)} unique ROMs")
    for verdict in sorted(verdicts):
        print(f"  {verdict:16s} {verdicts[verdict]}")
    mismatches = [r for r in results if r["verdict"] == "mismatch"]
    if results:
        print(f"canvas mismatch: {len(mismatches)}/{len(results)} "
              f"({100.0 * len(mismatches) / len(results):.1f}%)")
    by_claim = Counter(r["claimed_region"] for r in mismatches)
    for claimed in sorted(by_claim):
        print(f"  claimed {claimed}: {by_claim[claimed]} mismatched")
    by_canvas = Counter(r.get("actual_canvas") for r in mismatches)
    for canvas in sorted(by_canvas):
        print(f"  became {canvas}: {by_canvas[canvas]}")
    if mismatches:
        print("\nmismatched rows (title, claimed -> actual):")
        for r in mismatches:
            print(f"  {r['title']}  {r['claimed_region']} {r['claimed_canvas']}"
                  f" -> {r.get('actual_canvas')}")
    return mismatches


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--ledger", default=DEFAULT_LEDGER)
    ap.add_argument("--out", required=True)
    ap.add_argument("--frames", type=int, default=120)
    ap.add_argument("--workers", type=int, default=10)
    selection = ap.add_mutually_exclusive_group()
    selection.add_argument("--all", action="store_true", help="every unique SHA-256")
    selection.add_argument("--suspicious", action="store_true",
                           help="all suspicious titles plus a per-region sample")
    ap.add_argument("--per-stratum", type=int, default=20,
                    help="with --suspicious, picks per claimed region of the rest")
    ap.add_argument("--limit", type=int, default=None)
    ap.add_argument("--tmp", default=os.environ.get("TMPDIR", "/var/tmp"))
    args = ap.parse_args(argv)

    os.makedirs(args.out, exist_ok=True)
    out_path = os.path.join(args.out, "canvas-scan.jsonl")
    done = set()
    results = []
    if os.path.exists(out_path):
        with open(out_path) as source:
            for line in source:
                try:
                    row = json.loads(line)
                except json.JSONDecodeError:
                    continue
                done.add(row["sha256"])
                results.append(row)
    if done:
        print(f"resuming: {len(done)} rows already scanned", file=sys.stderr)

    rows = select(load_rows(args.ledger), args)
    jobs = [
        {
            "sha256": row["sha256"],
            "title": row.get("title"),
            "path": row.get("path"),
            "claimed_region": row.get("region") or "NTSC",
            "selected": "suspicious" if is_suspicious(row.get("title")) else "stratified",
            "frames": args.frames,
            "tmp": args.tmp,
        }
        for row in rows
        if row["sha256"] not in done
    ]
    print(f"scanning {len(jobs)} ROMs with {args.workers} workers -> {out_path}",
          file=sys.stderr)

    with open(out_path, "a") as sink, concurrent.futures.ProcessPoolExecutor(
        max_workers=args.workers
    ) as pool:
        futures = {pool.submit(capture, job): job for job in jobs}
        for index, future in enumerate(concurrent.futures.as_completed(futures)):
            result = future.result()
            results.append(result)
            sink.write(json.dumps(result) + "\n")
            sink.flush()
            if (index + 1) % 50 == 0:
                print(f"  {index + 1}/{len(jobs)}", file=sys.stderr)

    mismatches = summarise(results)
    return 0


if __name__ == "__main__":
    sys.exit(main())
