#!/usr/bin/env python3
"""Re-measurement of the SNES below-100 ledger rows.

The committed ledger was measured at 120 frames, which is too short for slow
boot/title sequences. This tool estimates how much of the 1,108-row below-100
backlog is a capture-length/input artefact rather than a rendering difference,
without rewriting the committed ledger.

Pipeline
--------
1. `select`: read `compatibility/accuracy-snes.jsonl`, keep rows with
   `status == "ok"` and a numeric `video_pct < 100` (null means unscored,
   never 0), dedupe by SHA-256, then sample deterministically per
   score-band x region stratum (`--all` selects the whole population).
2. `run`: split the sample into shards and run `run.py` in parallel with a
   temporary ledger per shard, so the runner cannot skip a done key.
3. `summary`: classify every measured title and print the per-stratum table.
4. `merge`: for a same-frame pass, classify each result as `offset-fixed`,
   `excluded`, `real` or `error`, and write the joined results.
5. `apply`: write the successful results back into the committed ledger.

Dedupe rule: the population is filtered first, then rows sharing a SHA-256 are
collapsed to the representative with a known `path` (most of the committed
ledger has only a title and SHA), then the lexicographically smallest path. That
is deterministic and keeps one measurable row per unique ROM content.

Input schedule: `start` is 400 frames with Start held on port 1 from completed
frame 150 (the documented default); `plain` is 400 frames with no input. The
campaign runs both, so a title that only needs Start to leave a boot screen and
one whose clean attract-mode frame is 100 are not confused with a real
difference. A title counts as recovered if either schedule reaches 100.000% on
content (not just two matching blank frames).
"""

from __future__ import annotations

import argparse
import collections
import concurrent.futures
import glob
import hashlib
import json
import os
import subprocess
import sys

BANDS = ("zero", "0-50", "50-90", "90-99", "99-100")
REGIONS = ("NTSC", "PAL")
SCHEDULES = ("start", "plain", "control")
DEFAULT_SEED = 20261208


def band_of(video_pct):
    """Return the score band for a numeric percentage, or None if unscored."""
    if not isinstance(video_pct, (int, float)):
        return None
    if video_pct >= 100:
        return "100"
    if video_pct == 0:
        return "zero"
    if video_pct < 50:
        return "0-50"
    if video_pct < 90:
        return "50-90"
    if video_pct < 99:
        return "90-99"
    return "99-100"


def load_ledger(path):
    rows = []
    with open(path, encoding="utf-8") as handle:
        for line in handle:
            line = line.strip()
            if not line:
                continue
            rows.append(json.loads(line))
    return rows


def _path_rank(row):
    """Prefer a row with a path, then the lexicographically smallest path."""
    path = str(row.get("path") or "")
    return (0, path) if path else (1, "")


def dedupe_by_sha(rows):
    """Collapse rows sharing a SHA-256 to the best path (dedupe rule)."""
    kept = {}
    anonymous = []
    for row in rows:
        sha = row.get("sha256")
        if not sha:
            anonymous.append(row)
            continue
        current = kept.get(sha)
        if current is None or _path_rank(row) < _path_rank(current):
            kept[sha] = row
    return list(kept.values()) + anonymous


def resolve_paths(rows, rom_dir):
    """Fill in a missing `path` from the No-Intro title, warning on misses."""
    resolved = []
    missing = []
    for row in rows:
        if not row.get("path") and rom_dir and row.get("title"):
            candidate = os.path.join(rom_dir, row["title"] + ".zip")
            if os.path.exists(candidate):
                row = dict(row, path=candidate)
            else:
                missing.append(row.get("title", "?"))
        resolved.append(row)
    return resolved, missing


def population(rows):
    """status ok, numeric video_pct below 100, one row per unique content."""
    below = [
        row
        for row in rows
        if row.get("status") == "ok"
        and isinstance(row.get("video_pct"), (int, float))
        and row["video_pct"] < 100
    ]
    return dedupe_by_sha(below)


def region_of(row):
    return row.get("region") if row.get("region") in REGIONS else "NTSC"


def allocate(total, counts):
    """Allocate ``total`` seats across keys in ``counts`` proportionally.

    Every non-empty key gets one seat when ``total`` allows it; the remainder is
    handed out by largest deficit from the proportional quota, capped by the
    available count. Ties are broken by available count then key name, so the
    result is deterministic.
    """
    keys = [key for key, count in counts.items() if count > 0]
    if not keys or total <= 0:
        return {key: 0 for key in keys}
    available = sum(counts[key] for key in keys)
    seats = min(total, available)
    alloc = {key: 0 for key in keys}
    if seats >= len(keys):
        for key in keys:
            alloc[key] = 1
    remaining = seats - sum(alloc.values())
    while remaining > 0:
        candidates = [key for key in keys if alloc[key] < counts[key]]
        if not candidates:
            break
        key = max(
            candidates,
            key=lambda item: (
                seats * counts[item] / available - alloc[item],
                counts[item],
                item,
            ),
        )
        alloc[key] += 1
        remaining -= 1
    return alloc


def stable_hash(seed, row):
    sha = str(row.get("sha256") or row.get("path") or row.get("title", ""))
    return hashlib.sha256(f"{seed}:{sha}".encode("utf-8")).hexdigest()


def stratified_sample(rows, per_band=12, seed=DEFAULT_SEED):
    """Pick up to ``per_band`` rows per score band, split across regions."""
    pop = population(rows)
    by_band = collections.OrderedDict((band, []) for band in BANDS)
    for row in pop:
        band = band_of(row.get("video_pct"))
        if band in by_band:
            by_band[band].append(row)

    sample = []
    for band, band_rows in by_band.items():
        region_counts = collections.Counter(region_of(row) for row in band_rows)
        for region, count in allocate(per_band, region_counts).items():
            if count <= 0:
                continue
            pool = [row for row in band_rows if region_of(row) == region]
            pool.sort(key=lambda row: stable_hash(seed, row))
            sample.extend(pool[:count])
    sample.sort(
        key=lambda row: (
            band_of(row.get("video_pct")),
            region_of(row),
            row.get("title", ""),
        )
    )
    return sample


def select_all(rows):
    """The whole deduped below-100 population, in a deterministic order.

    This is the full re-measurement population: every unique ROM content that
    the committed ledger records as `status == "ok"` with a numeric
    `video_pct < 100`. Sorting by title then SHA makes the manifest independent
    of ledger line order.
    """
    population_rows = population(rows)
    population_rows.sort(
        key=lambda row: (
            str(row.get("title") or "").casefold(),
            str(row.get("sha256") or ""),
        )
    )
    return population_rows


def shard(rows, shards):
    """Round-robin the sample into at most ``shards`` balanced lists."""
    buckets = [[] for _ in range(max(1, shards))]
    ordered = sorted(
        rows, key=lambda row: str(row.get("sha256") or row.get("path", ""))
    )
    for index, row in enumerate(ordered):
        buckets[index % len(buckets)].append(row)
    return [bucket for bucket in buckets if bucket]


def write_jsonl(path, rows):
    os.makedirs(os.path.dirname(os.path.abspath(path)), exist_ok=True)
    with open(path, "w", encoding="utf-8") as handle:
        for row in rows:
            handle.write(json.dumps(row) + "\n")


def classify_results(results):
    """Classify one title from its per-schedule result rows.

    * recovered         - a content frame reaches 100.000% (uniform != equal)
    * real              - some schedule rendered content below 100
    * uniform_equal     - only two matching blank frames (no content)
    * uniform_differing - only a flagged differing blank (video_pct null)
    * error             - no successful capture
    """
    # The 120-frame control is analysed separately: it tells us whether a row
    # was already fixed by same-frame pairing, not whether it needed 400 frames.
    oks = [
        row
        for row in results
        if row.get("status") == "ok" and row.get("schedule") != "control"
    ]
    if not oks:
        return "error", None
    if any(
        row.get("video_pct") == 100 and row.get("uniform") != "equal" for row in oks
    ):
        return "recovered", 100.0
    scored = [
        row["video_pct"]
        for row in oks
        if isinstance(row.get("video_pct"), (int, float)) and row["video_pct"] < 100
    ]
    if scored:
        return "real", max(scored)
    if any(row.get("uniform") == "equal" for row in oks):
        return "uniform_equal", None
    if any(row.get("video_pct") is None for row in oks):
        return "uniform_differing", None
    return "error", None


def control_matched(results):
    """True if the 120-frame same-frame control matched rendered content."""
    return any(
        row.get("schedule") == "control"
        and row.get("status") == "ok"
        and row.get("video_pct") == 100
        and row.get("uniform") != "equal"
        for row in results
    )


def classify_same_frame(result):
    """Classify one same-frame 120 re-measurement against the old ledger row.

    The four classes are deliberately exclusive:

    * `offset-fixed` - content matches at 100.000% (`uniform != equal`): the old
      two-frame offset was the cause.
    * `excluded` - matching blank (`uniform == "equal"`) or a flagged differing
      blank (`video_pct is None`): there is no content to score, so this is not
      a recovery and not a below-100 failure.
    * `real` - a numeric `video_pct` below 100: still a content difference.
    * `error` - no successful capture. A failed capture is never a recovery.
    """
    if result.get("status") != "ok":
        return "error"
    video = result.get("video_pct")
    if isinstance(video, (int, float)):
        if video >= 100:
            return "excluded" if result.get("uniform") == "equal" else "offset-fixed"
        return "real"
    return "excluded"


def merge_results(sample, results_dir, schedule=None):
    """Join the re-measured rows back onto the sample.

    Returns `(merged, missing, duplicates)`; `missing` is a sample row with no
    result at all, which is an error, not a recovery. When `schedule` is given,
    only that schedule's shard ledgers are read, so a stale control shard cannot
    leak into a same-frame run.
    """
    results = load_results(results_dir)
    merged = []
    missing = []
    duplicates = []
    for row in sample:
        key = row.get("sha256") or row.get("path")
        rows = results.get(key, [])
        if schedule is not None:
            rows = [item for item in rows if item.get("schedule") == schedule]
        if not rows:
            missing.append(row)
            continue
        if len(rows) > 1:
            duplicates.append((row, len(rows)))
        result = rows[-1]
        out = dict(row)
        for field in (
            "frames",
            "tested",
            "region",
            "country",
            "video_pct",
            "audio_pct",
            "status",
            "uniform",
            "uniform_note",
            "error",
        ):
            if field in result:
                out[field] = result[field]
        out["class"] = classify_same_frame(result)
        merged.append(out)
    return merged, missing, duplicates


def apply_result(row, result):
    """Return the ledger row updated from one successful re-measurement.

    Only the fields the frame metric defines are rewritten, plus the capture
    metadata (`frames`, `tested`, `status`, `audio_pct`). A differing blank
    carries `video_pct: null` and `uniform: "excluded"`; stale uniform fields
    are removed when the new result has none. Returns `None` when the result is
    not a successful capture of the same content.
    """
    if not result or result.get("status") != "ok":
        return None
    if not row.get("sha256") or row.get("sha256") != result.get("sha256"):
        return None
    updated = dict(row)
    for field in ("video_pct", "audio_pct", "frames", "tested", "status"):
        if field in result:
            updated[field] = result[field]
    for field in ("uniform", "uniform_note"):
        if field in result:
            updated[field] = result[field]
        else:
            updated.pop(field, None)
    return updated


def apply_ledger(rows, results, tested=None):
    """Apply every successful result to all ledger rows of the same content.

    Byte-identical duplicate lines share a SHA-256 and describe the same ROM
    content, so one re-measurement updates all of them. Rows without a result
    (not re-measured) and failed results are left exactly as they were.
    """
    ok = {}
    errors = 0
    for result in results:
        if result.get("status") != "ok":
            errors += 1
            continue
        sha = result.get("sha256")
        if not sha:
            continue
        if tested:
            result = dict(result, tested=tested)
        ok[sha] = result
    applied = set()
    updated_rows = []
    changed = 0
    for row in rows:
        result = ok.get(row.get("sha256"))
        new = apply_result(row, result) if result is not None else None
        if new is None:
            updated_rows.append(row)
        else:
            applied.add(row["sha256"])
            updated_rows.append(new)
            changed += 1
    stats = {
        "rows": changed,
        "contents": len(applied),
        "results_ok": len(ok),
        "results_unused": len(set(ok) - applied),
        "errors": errors,
    }
    return updated_rows, stats


def schedule_env(schedule, frames, press_start, tmp_root, control_frames=0):
    env = os.environ.copy()
    for key in (
        "UNKO_ACC_PRESS_START",
        "UNKO_ACC_JOYPAD0",
        "UNKO_ACC_JOYPAD0_FROM",
        "UNKO_ACC_JOYPAD_SEGMENTS",
    ):
        env.pop(key, None)
    if schedule == "control":
        frames = control_frames
    env.update(
        {
            "UNKO_ACC_FRAMES": str(frames),
            "UNKO_ACC_TMP": tmp_root,
            "TMPDIR": "/var/tmp",
        }
    )
    if schedule == "start":
        env["UNKO_ACC_PRESS_START"] = str(press_start)
    return env


def run_campaign(
    sample,
    workdir,
    workers,
    frames,
    press_start,
    tmp_root,
    schedules,
    control_frames=0,
    resume=False,
):
    """Run every (schedule, shard) pair through run.py with a temp ledger.

    `resume=True` keeps the shard ledgers from an interrupted run. `run.py`
    treats the ledger as its done key, so it skips rows already measured and
    appends only the remainder. The manifest is still checked against the
    existing one: resuming with a different selection or shard count would
    attach results to the wrong rows, so that is refused instead of guessed.
    """
    results_dir = os.path.join(workdir, "results")
    os.makedirs(results_dir, exist_ok=True)
    if not resume:
        # A rerun with a different worker count must not merge a previous run's
        # shards, so clear this run's result files first.
        for stale in glob.glob(os.path.join(results_dir, "*.jsonl")) + glob.glob(
            os.path.join(results_dir, "*.log")
        ):
            os.remove(stale)
    root = os.path.dirname(
        os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
    )
    run_py = os.path.join(root, "tools", "snes-accuracy", "run.py")

    if "control" in schedules and control_frames <= 0:
        raise SystemExit("schedule 'control' needs --control-frames <n>")

    tasks = []
    for schedule in schedules:
        for index, rows in enumerate(shard(sample, workers)):
            manifest = os.path.join(
                results_dir, f"{schedule}-{index:02d}.manifest.jsonl"
            )
            ledger = os.path.join(results_dir, f"{schedule}-{index:02d}.jsonl")
            if resume and os.path.exists(manifest):
                if load_ledger(manifest) != rows:
                    raise SystemExit(
                        f"resume mismatch: {manifest} does not match this "
                        "selection; use a clean workdir"
                    )
            else:
                write_jsonl(manifest, rows)
            if os.path.exists(ledger) and not resume:
                os.remove(ledger)
            env = schedule_env(
                schedule, frames, press_start, tmp_root, control_frames
            )
            env["UNKO_MANIFEST"] = manifest
            env["UNKO_ACC_LEDGER"] = ledger
            log = os.path.join(results_dir, f"{schedule}-{index:02d}.log")
            tasks.append((schedule, index, ledger, log, env))

    def launch(task):
        schedule, index, _ledger, log, env = task
        with open(log, "w", encoding="utf-8") as handle:
            process = subprocess.run(
                ["nice", "-n", "19", sys.executable, run_py],
                cwd=root,
                env=env,
                stdout=handle,
                stderr=subprocess.STDOUT,
            )
        return schedule, index, process.returncode, log

    with concurrent.futures.ThreadPoolExecutor(max_workers=max(1, workers)) as pool:
        for schedule, index, code, log in pool.map(launch, tasks):
            print(f"{schedule} shard {index}: exit {code} ({log})", flush=True)
    return results_dir


def load_results(results_dir):
    by_sha = collections.defaultdict(list)
    for path in sorted(glob.glob(os.path.join(results_dir, "*.jsonl"))):
        if path.endswith(".manifest.jsonl"):
            continue
        schedule = os.path.basename(path).split("-", 1)[0]
        for row in load_ledger(path):
            row["schedule"] = schedule
            key = row.get("sha256") or row.get("path")
            by_sha[key].append(row)
    return by_sha


def summarize(sample, results_dir, stream=sys.stdout):
    results = load_results(results_dir)
    table = collections.OrderedDict()
    classified = []
    for row in sample:
        key = row.get("sha256") or row.get("path")
        schedule_rows = results.get(key, [])
        cls, best = classify_results(schedule_rows)
        band = band_of(row.get("video_pct"))
        region = region_of(row)
        table.setdefault((band, region), []).append((row, cls, best, schedule_rows))
        classified.append((row, cls, best, schedule_rows))

    header = (
        f"{'band':<8}{'region':<6}{'n':>3}{'recov':>7}{'u-eq':>6}"
        f"{'u-diff':>7}{'real':>6}{'err':>5}"
    )
    print(header, file=stream)
    print("-" * len(header), file=stream)
    totals = collections.Counter()
    for (band, region), entries in table.items():
        counts = collections.Counter(cls for _, cls, _, _ in entries)
        totals.update(counts)
        print(
            f"{band:<8}{region:<6}{len(entries):>3}{counts['recovered']:>7}"
            f"{counts['uniform_equal']:>6}{counts['uniform_differing']:>7}"
            f"{counts['real']:>6}{counts['error']:>5}",
            file=stream,
        )
    print("-" * len(header), file=stream)
    n = len(sample)
    print(
        f"{'total':<14}{n:>3}{totals['recovered']:>7}{totals['uniform_equal']:>6}"
        f"{totals['uniform_differing']:>7}{totals['real']:>6}{totals['error']:>5}",
        file=stream,
    )
    scored = n - totals["error"]
    if scored:
        print(
            f"recovered {totals['recovered']}/{scored} scored "
            f"({100.0 * totals['recovered'] / scored:.1f}%), "
            f"excluded {totals['uniform_equal'] + totals['uniform_differing']}, "
            f"real {totals['real']}, error {totals['error']}",
            file=stream,
        )
    control_present = any(
        row.get("schedule") == "control"
        for entries in table.values()
        for _row, _cls, _best, schedule_rows in entries
        for row in schedule_rows
    )
    if control_present:
        matched = sum(
            1
            for entries in table.values()
            for _row, cls, _best, schedule_rows in entries
            if cls == "recovered" and control_matched(schedule_rows)
        )
        recovered = totals["recovered"]
        print(
            f"120-frame control matched {matched}/{recovered} of the 400-frame "
            f"recoveries already (frame-offset fix); {recovered - matched} needed "
            f"400 frames (length/input)",
            file=stream,
        )
    return classified, totals


def print_detail(classified, stream=sys.stdout):
    print(file=stream)
    print(
        f"{'ledger':>8}  {'best':>10}  {'class':<17}title / schedule results",
        file=stream,
    )
    for row, cls, best, schedule_rows in classified:
        per = "; ".join(
            f"{r.get('schedule')}:"
            + (
                "error"
                if r.get("status") != "ok"
                else (
                    "null"
                    if r.get("video_pct") is None
                    else f"{r['video_pct']:.3f}"
                )
                + f"/{r.get('uniform') or '-'}"
            )
            for r in sorted(schedule_rows, key=lambda item: item.get("schedule", ""))
        )
        best_text = "n/a" if best is None else f"{best:.3f}"
        print(
            f"{row.get('video_pct'):>8.3f}  {best_text:>10}  {cls:<17}"
            f"{row.get('title')} [{per}]",
            file=stream,
        )


def cmd_select(args):
    rows = load_ledger(args.ledger)
    pop = population(rows)
    if args.all:
        sample = select_all(rows)
    else:
        sample = stratified_sample(rows, per_band=args.per_band, seed=args.seed)
    sample, missing = resolve_paths(sample, args.rom_dir)
    for row in sample:
        row["band"] = band_of(row.get("video_pct"))
        row["ledger_video_pct"] = row.get("video_pct")
        row["ledger_tested"] = row.get("tested")
    write_jsonl(args.out, sample)
    if missing:
        print(f"warning: {len(missing)} sampled titles have no ROM zip:")
        for title in missing:
            print(f"  {title}")
    counts = collections.Counter(
        (band_of(row.get("video_pct")), region_of(row)) for row in pop
    )
    picked = collections.Counter((row["band"], region_of(row)) for row in sample)
    print(f"ledger rows: {len(rows)}  population: {len(pop)}  sample: {len(sample)}")
    for band in BANDS:
        for region in REGIONS:
            print(
                f"  {band:<8}{region:<6} population {counts[(band, region)]:>4}"
                f"  picked {picked[(band, region)]:>3}"
            )
    print(f"wrote {args.out}")


def _excluded_subtype(row):
    """Split the excluded class into matching and differing blanks."""
    if row.get("class") != "excluded":
        return ""
    if row.get("uniform") == "equal":
        return "u-equal"
    if row.get("uniform") == "excluded" or row.get("video_pct") is None:
        return "u-diff"
    return "other"


def cmd_merge(args):
    sample = load_ledger(args.sample)
    results_dir = os.path.join(args.workdir, "results")
    merged, missing, duplicates = merge_results(sample, results_dir, args.schedule)
    write_jsonl(args.out, merged)

    table = collections.OrderedDict()
    for row in merged:
        band = row.get("band") or band_of(row.get("ledger_video_pct")) or "?"
        table.setdefault(band, []).append(row)
    header = (
        f"{'band':<8}{'n':>4}{'offset':>7}{'u-eq':>6}{'u-diff':>7}"
        f"{'real':>6}{'error':>6}"
    )
    print(header)
    print("-" * len(header))
    totals = collections.Counter()
    for band in list(BANDS) + ["?"]:
        entries = table.get(band)
        if not entries:
            continue
        counts = collections.Counter(row["class"] for row in entries)
        totals.update(counts)
        subs = collections.Counter(
            _excluded_subtype(row) for row in entries if row["class"] == "excluded"
        )
        print(
            f"{band:<8}{len(entries):>4}{counts['offset-fixed']:>7}"
            f"{subs['u-equal']:>6}{subs['u-diff']:>7}"
            f"{counts['real']:>6}{counts['error']:>6}"
        )
    print("-" * len(header))
    subs = collections.Counter(
        _excluded_subtype(row) for row in merged if row["class"] == "excluded"
    )
    print(
        f"{'total':<8}{len(merged):>4}{totals['offset-fixed']:>7}"
        f"{subs['u-equal']:>6}{subs['u-diff']:>7}"
        f"{totals['real']:>6}{totals['error']:>6}"
    )
    print(
        f"sample {len(sample)}  measured {len(merged)}  "
        f"missing (no capture, error) {len(missing)}"
    )
    if missing:
        print("missing titles:")
        for row in missing:
            print(f"  {row.get('title')}")
    if duplicates:
        print(f"warning: {len(duplicates)} contents have more than one result row")
    if args.detail:
        print()
        for row in merged:
            old = row.get("ledger_video_pct")
            old_text = "null" if old is None else f"{old:.3f}"
            new = row.get("video_pct")
            new_text = "null" if new is None else f"{new:.3f}"
            print(
                f"{old_text:>8} -> {new_text:>8}  {row['class']:<13}"
                f"{row.get('uniform') or '-':<10}{row.get('title')}"
            )
    print(f"wrote {args.out}")


def cmd_apply(args):
    rows = load_ledger(args.ledger)
    results = load_ledger(args.results)
    updated, stats = apply_ledger(rows, results, tested=args.tested)
    if len(updated) != len(rows):
        raise SystemExit(
            f"refusing to write: {len(rows)} rows in, {len(updated)} rows out"
        )
    print(
        f"rows {len(rows)}  updated rows {stats['rows']}  "
        f"contents {stats['contents']}  successful results {stats['results_ok']}  "
        f"unused results {stats['results_unused']}  failed results {stats['errors']}"
    )
    if args.dry_run:
        print("dry run: ledger not written")
        return
    tmp = args.ledger + ".tmp"
    write_jsonl(tmp, updated)
    os.replace(tmp, args.ledger)
    print(f"wrote {args.ledger}")


def cmd_run(args):
    sample = load_ledger(args.sample)
    schedules = [item.strip() for item in args.schedules.split(",") if item.strip()]
    for schedule in schedules:
        if schedule not in SCHEDULES:
            raise SystemExit(f"unknown schedule {schedule!r}")
    results = run_campaign(
        sample,
        args.workdir,
        args.workers,
        args.frames,
        args.press_start,
        args.tmp_root,
        schedules,
        args.control_frames,
        args.resume,
    )
    print(f"results in {results}")


def cmd_summary(args):
    sample = load_ledger(args.sample)
    results_dir = os.path.join(args.workdir, "results")
    classified, _totals = summarize(sample, results_dir)
    if args.detail:
        print_detail(classified)


def build_parser():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    sub = parser.add_subparsers(dest="command", required=True)

    select = sub.add_parser("select", help="sample strata from the ledger")
    select.add_argument(
        "--ledger",
        default="compatibility/accuracy-snes.jsonl",
        help="committed ledger to read",
    )
    select.add_argument("--out", required=True, help="sample/manifest JSONL to write")
    select.add_argument("--per-band", type=int, default=12)
    select.add_argument(
        "--all",
        action="store_true",
        help="select the whole deduped below-100 population, not a sample",
    )
    select.add_argument("--seed", type=int, default=DEFAULT_SEED)
    select.add_argument(
        "--rom-dir",
        default=os.environ.get(
            "UNKO_SNES_DIR",
            "/var/home/Lordra/ai/refs/Minerva_Myrient/No-Intro/"
            "Nintendo - Super Nintendo Entertainment System",
        ),
        help="No-Intro directory used to resolve title-only ledger rows",
    )
    select.set_defaults(func=cmd_select)

    run = sub.add_parser("run", help="run the sample in shards")
    run.add_argument("--sample", required=True)
    run.add_argument("--workdir", required=True)
    run.add_argument("--workers", type=int, default=7)
    run.add_argument("--frames", type=int, default=400)
    run.add_argument("--press-start", type=int, default=150)
    run.add_argument("--schedules", default="start,plain")
    run.add_argument(
        "--control-frames",
        type=int,
        default=0,
        help="frame count for the optional 'control' schedule (0 disables it)",
    )
    run.add_argument(
        "--tmp-root",
        default="/var/home/Lordra/.cache/unko-snes-acc",
        help="build/capture scratch (not /tmp)",
    )
    run.add_argument(
        "--resume",
        action="store_true",
        help="keep existing shard ledgers; run.py skips rows already measured",
    )
    run.set_defaults(func=cmd_run)

    merge = sub.add_parser(
        "merge", help="join shard results onto the sample and classify them"
    )
    merge.add_argument("--sample", required=True)
    merge.add_argument("--workdir", required=True)
    merge.add_argument("--out", required=True, help="merged result JSONL to write")
    merge.add_argument(
        "--schedule",
        default=None,
        help="only read this schedule's shard ledgers (e.g. plain)",
    )
    merge.add_argument("--detail", action="store_true")
    merge.set_defaults(func=cmd_merge)

    apply_cmd = sub.add_parser(
        "apply", help="write successful re-measurements into the committed ledger"
    )
    apply_cmd.add_argument(
        "--ledger",
        default="compatibility/accuracy-snes.jsonl",
        help="ledger to update in place",
    )
    apply_cmd.add_argument("--results", required=True, help="merged result JSONL")
    apply_cmd.add_argument(
        "--tested",
        default=None,
        help="override the tested date recorded by the capture",
    )
    apply_cmd.add_argument("--dry-run", action="store_true")
    apply_cmd.set_defaults(func=cmd_apply)

    summary = sub.add_parser("summary", help="classify the measured sample")
    summary.add_argument("--sample", required=True)
    summary.add_argument("--workdir", required=True)
    summary.add_argument("--detail", action="store_true")
    summary.set_defaults(func=cmd_summary)
    return parser


def main(argv=None):
    parser = build_parser()
    args = parser.parse_args(argv)
    args.func(args)


if __name__ == "__main__":
    main()
