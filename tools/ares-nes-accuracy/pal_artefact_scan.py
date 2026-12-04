#!/usr/bin/env python3
"""Classify a PAL title's steady-frame pixel difference against the ares
sprite-column artefact.

ares' ``renderPixel()`` returns early for ``x < visibleLeft`` *before* it
advances the sprite X counter, and the RP2C07 (PAL) raster has
``visibleLeft = 2``.  ares therefore draws every sprite two columns later than
unko, while the background is unaffected.  A whole-frame shift cannot absorb
that difference without misaligning the background, which is why the affected
PAL rows plateau just below 100 on the primary index metric.

For each title this tool captures the same 120-frame index sequences that
``rerun_index.py`` scores, then looks only at the differing pixels in the
steady frames (frame 30 onwards).  It reports how many of those pixels agree
with ares when the column comparison is offset by +2, by 0, and at every other
offset in -3..+3, and classifies the row:

``oracle_capped``
    >= 95% of the differing pixels are explained by +2 columns.  This is the
    ares PAL sprite artefact, not an unko rendering bug.
``partial``
    50-95% explained.  Some sprites/effects match the artefact but something
    else also differs.
``unexplained``
    < 50% explained.  The difference is not the +2 column artefact.
``no_difference``
    No differing pixels at all in the steady frames.

The sequences are cached per title so a later scan can reuse them.  Nothing in
the ledger, the metric, or ``docs/`` is written.

Usage:
    pal_artefact_scan.py --titles "DuckTales (Europe)" --out /tmp/pal.jsonl
    pal_artefact_scan.py --titles-file pal-backlog.txt --jobs 4
    pal_artefact_scan.py --limit 5            # first PAL rows of the backlog

Cached sequences live in ``--cache`` (default
``$UNKO_PAL_SCAN_CACHE`` or ``/tmp/opencode/pal-artefact-cache``) as
``<cache>/<slug>/unko.idxseq`` and ``<cache>/<slug>/ares.idxseq``.

The temporal frame alignment is the ledger's ``index_shift`` for the title
(the same alignment the primary metric chose); ``--frame-shift`` overrides it.
"""

import argparse
import concurrent.futures
import csv
import hashlib
import json
import os
import re
import shutil
import subprocess
import tempfile
import zipfile
from datetime import date

import rerun_index
from rerun_index import (
    CAPTURE, FRAMES, HEIGHT, NES_DIR, PAL_MASK, PIXELS, SHORTFALL, UNKO,
    WIDTH, _frame_rows, _included_lanes, _lane_range, _nonzero_lanes,
    detect_region, is_uniform, load_seq, oracle_env,
)

LEDGER = rerun_index.LEDGER
RUN_DATE = date.today().isoformat()

# Frame 30 onwards is the primary metric's steady range.  Frames before it can
# still contain power-on/palette warm-up noise that has nothing to do with the
# sprite artefact.
STEADY_START = 30
OFFSETS = tuple(range(-3, 4))

# 95% is the oracle-capped line: the clean verified PAL rows measured 97-100%
# of their differing pixels matching ares at +2, while the one mixed case
# (Jetsons) measured 54.9%.  95% keeps the clean rows on the capped side and
# leaves a wide band below it before the row is called unexplained.
ORACLE_CAPPED_MIN_PCT = 95.0
PARTIAL_MIN_PCT = 50.0

CLASSES = ('oracle_capped', 'partial', 'unexplained', 'no_difference')
DEFAULT_CACHE = os.environ.get(
    'UNKO_PAL_SCAN_CACHE', '/tmp/opencode/pal-artefact-cache')


def _pct(part, whole):
    """Percentage rounded like the ledger, or None when there is no divisor."""
    return round(part / whole * 100, 4) if whole else None


def classify(diff_pixels, plus2_explained_pct):
    """Return the artefact class for one measured row.

    ``plus2_explained_pct`` is the fraction of pixels that differ at offset 0
    and then agree when the reference is read at +2 columns.  It may be None
    only when there are no differing pixels.
    """
    if diff_pixels == 0:
        return 'no_difference'
    if plus2_explained_pct is None:
        # Defensive: a caller that lost the percentage must not invent
        # oracle_capped or crash.
        return 'unexplained'
    if plus2_explained_pct >= ORACLE_CAPPED_MIN_PCT:
        return 'oracle_capped'
    if plus2_explained_pct >= PARTIAL_MIN_PCT:
        return 'partial'
    return 'unexplained'


def measure_offsets(ours, ref, mask=None, start=STEADY_START, end=None,
                    frame_shift=0, offsets=OFFSETS):
    """Compare two index sequences at several column offsets.

    ``ours`` and ``ref`` are flat ``u16`` index sequences, ``PIXELS`` values
    per frame.  ``mask`` is a list of pixel offsets to include (None means the
    whole frame; PAL callers pass ``PAL_MASK``).  Frames are paired as
    ``ref[index + frame_shift]``, matching ``rerun_index.agreement``.

    A positive offset ``dx`` compares ``ours[y, x]`` with ``ref[y, x + dx]``,
    so +2 asks whether ares has the same content two columns later.  Lanes
    that fall outside 0..255 are treated as mismatches, never as a match on
    index 0.

    The returned ``explained_pct_by_offset`` divides by the pixels that differ
    at offset 0, which is the classification denominator.  The
    ``best_offset``/``best_explained_pct`` pick the offset that explains the
    most of those pixels.  The ``match_pct_by_offset`` values divide by every
    compared pixel and are the context the primary metric reports; compare
    them to see why a whole-frame shift is not a fix.
    """
    if end is None:
        end = len(ref) // PIXELS
    included = _included_lanes(mask)
    # One lane range per offset: the columns whose shifted reference column is
    # still inside the 256-pixel row.
    ranges = {
        dx: _lane_range(max(0, -dx), min(WIDTH, WIDTH - dx) - 1)
        for dx in offsets
    }
    matches = {dx: 0 for dx in offsets}
    explained = {dx: 0 for dx in offsets}
    diff_pixels = 0
    scored = 0
    excluded = 0
    # Same warm-up rule as the primary metric: in the leading run where both
    # engines render a uniform frame, a frame whose uniform colour differs has
    # no hardware-defined answer and is dropped from both sides.
    in_prefix = True
    for index in range(start, end):
        other = index + frame_shift
        if not 0 <= other < len(ref) // PIXELS:
            continue
        ours_frame = ours[index * PIXELS:(index + 1) * PIXELS]
        ref_frame = ref[other * PIXELS:(other + 1) * PIXELS]
        if in_prefix:
            if is_uniform(ours_frame, mask) and is_uniform(ref_frame, mask):
                anchor = mask[0] if mask is not None else 0
                if ours_frame[anchor] != ref_frame[anchor]:
                    excluded += 1
                    continue
            else:
                in_prefix = False
        ours_rows = _frame_rows(ours_frame)
        ref_rows = _frame_rows(ref_frame)
        scored += 1
        for y in range(HEIGHT):
            lanes = included[y]
            if not lanes:
                continue
            ours_row = ours_rows[y]
            ref_row = ref_rows[y]
            differs = _nonzero_lanes(ours_row ^ ref_row) & lanes
            diff_pixels += differs.bit_count()
            for dx in offsets:
                shift = 16 * abs(dx)
                shifted = (ref_row >> shift) if dx >= 0 else (ref_row << shift)
                valid = lanes & ranges[dx]
                equal = valid & ~_nonzero_lanes(ours_row ^ shifted)
                matches[dx] += equal.bit_count()
                explained[dx] += (differs & equal).bit_count()
    masked_pixels = sum(lanes.bit_count() for lanes in included) * scored
    # "Best" is the offset that explains the most of the pixels that differ at
    # 0, which is what the artefact is about.  Ties go to the smaller |dx|,
    # then to the better overall match, so a no-difference row reports 0.
    best = min(offsets, key=lambda dx: (-explained[dx], abs(dx),
                                        -matches[dx], dx))
    return {
        'scored_frames': scored,
        'excluded_frames': excluded,
        'masked_pixels': masked_pixels,
        'diff_pixels': diff_pixels,
        'diff_pct': _pct(diff_pixels, masked_pixels),
        'plus2_explained_pct': _pct(explained.get(2, 0), diff_pixels),
        'zero_explained_pct': _pct(explained.get(0, 0), diff_pixels),
        'best_offset': best,
        'best_match_pct': _pct(matches[best], masked_pixels),
        'best_explained_pct': _pct(explained[best], diff_pixels),
        'match_pct_by_offset': {
            str(dx): _pct(matches[dx], masked_pixels) for dx in offsets
        },
        'explained_pct_by_offset': {
            str(dx): _pct(explained[dx], diff_pixels) for dx in offsets
        },
    }


def slug(title):
    """Filesystem-safe cache key for a title."""
    safe = re.sub(r'[^A-Za-z0-9._-]+', '-', title).strip('-')
    return safe[:120] or 'title'


def sequence_size(frames):
    return frames * PIXELS * 2


def read_ledger():
    """Return ``(by_title, by_sha)`` for the accuracy ledger."""
    by_title, by_sha = {}, {}
    if not os.path.exists(LEDGER):
        return by_title, by_sha
    with open(LEDGER) as handle:
        for line in handle:
            line = line.strip()
            if not line:
                continue
            row = json.loads(line)
            by_title[row.get('title')] = row
            if row.get('sha256'):
                by_sha[row.get('sha256')] = row
    return by_title, by_sha


def backlog_titles():
    """PAL rows in the not-100 shortfall, i.e. the triage backlog."""
    by_title, _ = read_ledger()
    if not os.path.exists(SHORTFALL):
        return []
    with open(SHORTFALL) as handle:
        return [row['title'] for row in csv.DictReader(handle)
                if by_title.get(row['title'], {}).get('region') == 'PAL']


def read_titles_file(path):
    with open(path) as handle:
        return [line.strip() for line in handle if line.strip()]


def collect_titles(args):
    titles = []
    if args.titles:
        titles.extend(args.titles)
    if args.titles_file:
        titles.extend(read_titles_file(args.titles_file))
    if not titles:
        titles = backlog_titles()
    ordered, seen = [], set()
    for title in titles:
        if title not in seen:
            seen.add(title)
            ordered.append(title)
    if args.limit is not None:
        ordered = ordered[:max(args.limit, 0)]
    return ordered


def extract_rom(path, workdir):
    with zipfile.ZipFile(path) as archive:
        members = [name for name in archive.namelist()
                   if name.lower().endswith(('.nes', '.unh'))
                   and not name.endswith('/')]
        if not members:
            raise RuntimeError('no .nes member in archive')
        data = archive.read(members[0])
    rom = os.path.join(workdir, 'game.nes')
    with open(rom, 'wb') as handle:
        handle.write(data)
    return rom, hashlib.sha256(data).hexdigest()


def capture_sequences(rom, region, frames, workdir):
    """Capture unko and ares index sequences; return their paths.

    The orchestration mirrors ``rerun_index.process`` but skips its scoring, so
    a scan does not pay for the phase search it does not use.  Constants,
    ``oracle_env`` and the loaders are imported from ``rerun_index``.
    """
    ours = os.path.join(workdir, 'unko.idxseq')
    trace = os.path.join(workdir, 'unko.trace')
    command = [os.environ.get('UNKO_BIN') or UNKO, 'trace', rom,
               '--frames', str(frames), '--out', trace,
               '--indices-seq', ours, '--no-state']
    if region in ('PAL', 'DENDY'):
        command += ['--region', region.lower()]
    subprocess.run(command, check=True, capture_output=True)
    ref_dir = os.path.join(workdir, 'ares')
    shutil.rmtree(ref_dir, ignore_errors=True)
    env = os.environ.copy()
    env.update(oracle_env(region))
    env['TMPDIR'] = workdir
    subprocess.run([CAPTURE, rom, str(frames), ref_dir], check=True,
                   capture_output=True, env=env)
    return ours, os.path.join(ref_dir, 'frame.raw.idxseq')


def cached_sequences(cache_dir, title, frames):
    root = os.path.join(cache_dir, slug(title))
    ours = os.path.join(root, 'unko.idxseq')
    ref = os.path.join(root, 'ares.idxseq')
    size = sequence_size(frames)
    if (os.path.exists(ours) and os.path.exists(ref)
            and os.path.getsize(ours) == size and os.path.getsize(ref) == size):
        return root, ours, ref
    return root, None, None


def obtain_sequences(title, rom, region, frames, cache_dir):
    """Return ``(ours_path, ref_path, source)``, capturing into the cache."""
    root, ours, ref = cached_sequences(cache_dir, title, frames)
    os.makedirs(root, exist_ok=True)
    if ours is not None:
        return ours, ref, 'cache'
    captured_ours, captured_ref = capture_sequences(rom, region, frames, root)
    # Keep the cache layout for the next run: unko is already in place; the
    # ares capture writes under its own directory, so copy it up.
    if os.path.abspath(captured_ours) != os.path.abspath(os.path.join(root, 'unko.idxseq')):
        shutil.copyfile(captured_ours, os.path.join(root, 'unko.idxseq'))
    shutil.copyfile(captured_ref, os.path.join(root, 'ares.idxseq'))
    # Keep only the two sequences; the raw frame, audio and trace are not part
    # of the cache and would add hundreds of megabytes per title.
    shutil.rmtree(os.path.join(root, 'ares'), ignore_errors=True)
    for name in ('unko.trace',):
        try:
            os.unlink(os.path.join(root, name))
        except OSError:
            pass
    return (os.path.join(root, 'unko.idxseq'),
            os.path.join(root, 'ares.idxseq'), 'capture')


def scan_title(title, args, by_title, by_sha):
    """Measure one title and return its JSON row."""
    row = {'system': 'nes', 'title': title, 'tool': 'pal_artefact_scan',
           'tested': RUN_DATE, 'frames': args.frames}
    path = os.path.join(NES_DIR, title + '.zip')
    if not os.path.exists(path):
        row.update({'status': 'missing', 'classification': None,
                    'error': f'ROM not found: {path}'})
        return row
    workdir = tempfile.mkdtemp(prefix='palscan-', dir=args.tmp)
    try:
        rom, sha = extract_rom(path, workdir)
        record = by_title.get(title) or by_sha.get(sha) or {}
        with open(rom, 'rb') as handle:
            region = detect_region(handle.read(16))
        if record.get('region') in ('PAL', 'DENDY'):
            region = record['region']
        frame_shift = (args.frame_shift if args.frame_shift is not None
                       else record.get('index_shift') or 0)
        row.update({'sha256': sha, 'region': region,
                    'frame_shift': frame_shift})
        ours_path, ref_path, source = obtain_sequences(
            title, rom, region, args.frames, args.cache)
        ours = load_seq(ours_path)
        ref = load_seq(ref_path)
        expected = sequence_size(args.frames)
        if len(ours) * 2 < expected or len(ref) * 2 < expected:
            raise RuntimeError(
                f'incomplete index sequence ({len(ours)} / {len(ref)} '
                f'frames worth, need {args.frames})')
        mask = PAL_MASK if region == 'PAL' else None
        result = measure_offsets(ours, ref, mask=mask,
                                 start=args.steady_start, end=args.frames,
                                 frame_shift=frame_shift)
        if result['scored_frames'] == 0:
            raise RuntimeError('no steady frames to compare')
        row.update(result)
        row['classification'] = classify(
            result['diff_pixels'], result['plus2_explained_pct'])
        row['status'] = 'ok'
        row['source'] = source
        return row
    except Exception as error:  # noqa: BLE001 - one bad title must not stop a batch
        row.update({'status': 'error', 'classification': None,
                    'error': str(error)[:300]})
        return row
    finally:
        shutil.rmtree(workdir, ignore_errors=True)


def read_jsonl(path):
    rows = []
    if not os.path.exists(path):
        return rows
    with open(path) as handle:
        for line in handle:
            line = line.strip()
            if line:
                rows.append(json.loads(line))
    return rows


def write_jsonl(path, rows):
    """Atomically write *rows* as JSON Lines."""
    directory = os.path.dirname(os.path.abspath(path))
    os.makedirs(directory, exist_ok=True)
    handle, tmp_path = tempfile.mkstemp(prefix='.palscan-', dir=directory)
    try:
        with os.fdopen(handle, 'w') as out:
            for row in rows:
                out.write(json.dumps(row, ensure_ascii=False) + '\n')
        os.replace(tmp_path, path)
    except Exception:
        try:
            os.unlink(tmp_path)
        except OSError:
            pass
        raise


def checkpoint(path, rows):
    """Upsert *rows* into the JSONL output so a restart keeps earlier titles."""
    merged = {row.get('title'): row for row in read_jsonl(path)}
    merged.update({row.get('title'): row for row in rows})
    write_jsonl(path, [merged[title] for title in sorted(merged)])


def _fmt(value, width=7, digits=2):
    if value is None:
        return f"{'n/a':>{width}}"
    return f"{value:{width}.{digits}f}"


def print_header():
    print(f"{'title':<52} {'region':<4} {'diffpx':>8} {'+2expl':>7} "
          f"{'0match':>7} {'+2match':>7} {'best':>4} {'bexpl':>7}  class",
          flush=True)


def print_row(row):
    if row.get('status') != 'ok':
        print(f"{row['title'][:52]:<52} {'-':<4} "
              f"{'':>8} {'':>7} {'':>7} {'':>7} {'':>4} {'':>7}  "
              f"{row.get('status')}: {row.get('error', '')[:60]}", flush=True)
        return
    matches = row['match_pct_by_offset']
    print(f"{row['title'][:52]:<52} {row['region']:<4} "
          f"{row['diff_pixels']:8d} "
          f"{_fmt(row['plus2_explained_pct'])} "
          f"{_fmt(matches['0'])} "
          f"{_fmt(matches['2'])} "
          f"{row['best_offset']:+4d} "
          f"{_fmt(row['best_explained_pct'])}  {row['classification']}",
          flush=True)


def parse_args(argv=None):
    parser = argparse.ArgumentParser(
        description='Classify PAL steady-frame differences against the ares '
                    '+2 column sprite artefact.')
    parser.add_argument('--titles', nargs='+',
                        help='titles to scan (default: PAL backlog)')
    parser.add_argument('--titles-file',
                        help='one title per line, in scan order')
    parser.add_argument('--limit', type=int,
                        help='scan at most N titles (smoke runs)')
    parser.add_argument('--out', help='write one JSON row per title to this path')
    parser.add_argument('--jobs', type=int, default=1,
                        help='parallel captures (default 1)')
    parser.add_argument('--cache', default=DEFAULT_CACHE,
                        help=f'sequence cache directory (default {DEFAULT_CACHE})')
    parser.add_argument('--frames', type=int, default=FRAMES,
                        help=f'frames to capture (default {FRAMES})')
    parser.add_argument('--steady-start', type=int, default=STEADY_START,
                        help=f'first steady frame (default {STEADY_START})')
    parser.add_argument('--frame-shift', type=int, default=None,
                        help='override the ledger index_shift used for frame pairing')
    parser.add_argument('--tmp', default=os.environ.get(
                        'UNKO_ACC_TMP', '/tmp/opencode'),
                        help='parent for per-title temporary directories')
    args = parser.parse_args(argv)
    if args.jobs < 1:
        parser.error('--jobs must be at least 1')
    if args.frames < 1:
        parser.error('--frames must be at least 1')
    if not 0 <= args.steady_start < args.frames:
        parser.error('--steady-start must be in [0, --frames)')
    if args.titles_file is not None and not os.path.isfile(args.titles_file):
        parser.error(f'--titles-file not found: {args.titles_file}')
    return args


def main(argv=None):
    args = parse_args(argv)
    os.makedirs(args.cache, exist_ok=True)
    os.makedirs(args.tmp, exist_ok=True)
    titles = collect_titles(args)
    if not titles:
        print('no titles to scan', flush=True)
        return 0
    by_title, by_sha = read_ledger()
    print(f'scanning {len(titles)} title(s), {args.jobs} worker(s), '
          f'frames {args.steady_start}..{args.frames - 1}', flush=True)
    print_header()

    failed = 0
    completed = []
    with concurrent.futures.ThreadPoolExecutor(max_workers=args.jobs) as pool:
        futures = {
            pool.submit(scan_title, title, args, by_title, by_sha): title
            for title in titles
        }
        for future in concurrent.futures.as_completed(futures):
            row = future.result()
            completed.append(row)
            print_row(row)
            if row.get('status') != 'ok':
                failed += 1
            if args.out:
                checkpoint(args.out, completed)
    if args.out:
        checkpoint(args.out, completed)
        print(f'wrote {len(completed)} row(s) to {args.out}', flush=True)

    counts = {}
    for row in completed:
        key = row.get('classification') or row.get('status')
        counts[key] = counts.get(key, 0) + 1
    summary = ', '.join(f'{key} {counts[key]}' for key in sorted(counts))
    print(f'summary: {summary}', flush=True)
    return 1 if failed else 0


if __name__ == '__main__':
    raise SystemExit(main())