#!/usr/bin/env python3
"""Measure the NES ledger against the RustyNES oracle with the current metric.

The 2026-11-25 RustyNES pass compared exact-frame RGBA hashes and a +/-5
geometry hash.  That is not comparable to the ares ledger, which scores
palette-index agreement over frames 30..119 with the best +/-8 frame alignment
(``tools/ares-nes-accuracy/rerun_index.py``).  This harness ports that scorer:
the primary ``video_pct`` is the mean per-pixel agreement on the PPU's native
9-bit palette indices (``emphasis << 6 | colour``) over frames 30..119, with
the best alignment searched over +/-8 frames.

RustyNES exposes the same native index framebuffer as unko and ares
(``Nes::index_framebuffer``), so the palette-index metric is faithful rather
than inferred from RGB.  The trace host writes the full index sequence with
``--indices-seq``; both traces then carry the same
``frame <n> <rgba> <audio> <index-hash>`` record.

Secondary fields kept from the old schema:

* ``geometry_pct`` / ``steady_geometry_pct`` - exact native-index frame-hash
  agreement over the whole run / frames 30+, and ``best_geometry_pct`` with the
  same +/-8 window (``geometry_shift`` records its alignment).
* ``audio_pct`` - exact per-frame audio-hash agreement.  This is a diagnostic
  only: RustyNES exposes a DC-blocked frontend stream, not its mixer's raw
  samples, so it is not an audio-accuracy score.

The pass is resumable and sharded.  ``--out`` is the checkpoint and the merged
ledger; each worker writes ``<out>.shard<i>`` first, and a restart merges any
surviving shards before it builds the work list.  Scratch lives under
``UNKO_ACC_TMP`` (default ``/var/home``), never ``/tmp``.

Usage:
    run_rustynes.py --out PATH [--jobs N] [--frames N] [--limit N]
                    [--titles-file PATH] [--since YYYY-MM-DD] [--retry-errors]
                    [--oracle-commit REV] [--report]

Worker mode (internal):
    run_rustynes.py --worker --titles-file PATH --shard PATH --out PATH
"""

import argparse
import glob
import hashlib
import json
import os
import shutil
import subprocess
import sys
import tempfile
import zipfile
from datetime import date

import rerun_index

ROOT = rerun_index.ROOT
UNKO = os.environ.get('UNKO_BIN', rerun_index.UNKO)
LEDGER = os.path.join(ROOT, 'compatibility/accuracy.jsonl')
NES_DIR = rerun_index.NES_DIR
RUN_DATE = date.today().isoformat()
FRAMES = rerun_index.FRAMES
PIXELS = rerun_index.PIXELS
WIDTH = rerun_index.WIDTH
HEIGHT = rerun_index.HEIGHT
DEFAULT_MAX_SHIFT = 8
DEFAULT_JOB = 4
MAX_JOBS = 8
DEFAULT_HOST = os.environ.get(
    'RUSTYNES_TRACE_HOST',
    '/var/home/Lordra/ai/refs/rustynes-trace-host/target/release/rustynes-trace-host',
)
DEFAULT_TMP = os.environ.get(
    'UNKO_ACC_TMP',
    '/var/home/Lordra/.cache/accuracy-evidence/rustynes-tmp',
)
DEFAULT_ORACLE_COMMIT = os.environ.get('RUSTYNES_ORACLE_COMMIT', 'e4401b7')
TIMEOUT = float(os.environ.get('RUSTYNES_TIMEOUT', '300'))

# One bit in every 16-bit lane.  Used both to test a frame for uniformity and
# to count differing lanes after folding a XOR down to one bit per pixel.
LANE_UNIT = ((1 << (16 * PIXELS)) - 1) // 0xFFFF

SCORE_FIELDS = (
    'video_pct', 'final_video_pct', 'index_shift', 'best_shift',
    'excluded_frames', 'scored_frames', 'audio_pct',
    'geometry_pct', 'steady_geometry_pct', 'best_geometry_pct',
    'geometry_shift',
)


class Frame:
    """One frame of native palette indices, as a big integer.

    ``value`` is the frame's 16-bit little-endian lanes packed into one int;
    ``first`` is pixel 0.  A uniform frame is exactly ``first * LANE_UNIT``.
    Comparing two frames is a XOR and a lane count in C, which keeps a full
    +/-8 search over 90 frames cheap enough for 7,000 titles.
    """

    __slots__ = ('value', 'first', 'uniform')

    def __init__(self, raw):
        if len(raw) != PIXELS * 2:
            raise ValueError(f'short frame: {len(raw)} bytes, want {PIXELS * 2}')
        self.value = int.from_bytes(raw, 'little')
        self.first = int.from_bytes(raw[:2], 'little')
        self.uniform = self.value == self.first * LANE_UNIT


def mismatch(a, b):
    """Number of 16-bit lanes that differ between two packed frames."""
    x = a.value ^ b.value
    x |= x >> 1
    x |= x >> 2
    x |= x >> 4
    x |= x >> 8
    return (x & LANE_UNIT).bit_count()


def load_frames(path, frames):
    expected = frames * PIXELS * 2
    with open(path, 'rb') as handle:
        data = handle.read()
    if len(data) != expected:
        raise ValueError(
            f'index sequence is incomplete: {len(data)} of {expected} bytes')
    size = PIXELS * 2
    return [Frame(data[offset:offset + size])
            for offset in range(0, expected, size)]


def agreement_count(ours, ref, shift, start, end):
    """Port of ``rerun_index.agreement`` for an unmasked frame.

    Returns ``(matches, total, excluded, scored)`` with the same leading
    warm-up rule: a uniform frame whose colour differs is excluded, and the
    exclusion stops at the first frame where either engine renders content.
    """
    same = total = excluded = scored = 0
    available = len(ref)
    in_prefix = True
    for index in range(start, end):
        other = index + shift
        if not 0 <= other < available:
            continue
        left, right = ours[index], ref[other]
        if in_prefix:
            if not (left.uniform and right.uniform):
                in_prefix = False
            elif left.first != right.first:
                excluded += 1
                continue
        scored += 1
        total += PIXELS
        same += PIXELS - mismatch(left, right)
    return same, total, excluded, scored


def index_metrics(ours, ref, start=30, end=None, max_shift=DEFAULT_MAX_SHIFT):
    """Palette-index score with the current +/-8 alignment.

    The score is exactly ``rerun_index.index_metrics`` for an unmasked frame.
    The reported alignment prefers the smallest absolute shift among ties;
    the ares scorer takes the first shift in its loop (-8) even when several
    shifts score identically, which would turn every perfect title into a
    spurious ``best_shift=-8``.
    """
    if end is None:
        end = len(ours)
    results = {}
    for shift in range(-max_shift, max_shift + 1):
        same, total, excluded, scored = agreement_count(
            ours, ref, shift, start, end)
        results[shift] = (same, total, excluded, scored)
    eligible = [shift for shift, (_, total, _, _) in results.items() if total]
    if not eligible:
        return {
            'video_pct': None,
            'final_video_pct': None,
            'index_shift': 0,
            'excluded_frames': 0,
            'scored_frames': 0,
        }
    best_rate = max(results[shift][0] / results[shift][1] for shift in eligible)
    best_shift = min(
        (shift for shift in eligible
         if abs(results[shift][0] / results[shift][1] - best_rate) < 1e-12),
        key=lambda shift: (abs(shift), shift))
    same, total, excluded, scored = results[best_shift]
    final_same, final_total = final_agreement(ours, ref, best_shift, end)
    return {
        'video_pct': round(same / total * 100, 4),
        'final_video_pct': round(final_same / final_total * 100, 4)
        if final_total else 0.0,
        'index_shift': best_shift,
        'excluded_frames': excluded,
        'scored_frames': scored,
    }


def final_agreement(ours, ref, shift, end):
    """Unmasked, no-exclusion agreement for the final frame (diagnostic)."""
    index = end - 1
    other = index + shift
    if not 0 <= other < len(ref):
        return 0, 0
    return PIXELS - mismatch(ours[index], ref[other]), PIXELS


def parse_trace(path):
    """Return ``[(rgba_hash, audio_hash, index_hash), ...]`` from a trace."""
    frames = []
    with open(path, errors='replace') as handle:
        for line in handle:
            parts = line.split()
            if len(parts) >= 5 and parts[0] == 'frame':
                frames.append(tuple(int(value, 16) for value in parts[2:5]))
    return frames


def rate(ours, ref, field, start=0):
    """Percentage of frames whose *field* hash is identical (same frame)."""
    count = min(len(ours), len(ref))
    values = range(start, count)
    if not values:
        return 0.0
    matches = sum(1 for index in values
                  if ours[index][field] == ref[index][field])
    return round(matches / len(values) * 100, 4)


def geometry_metrics(ours_trace, ref_trace):
    """Exact native-index frame hashes: whole-run, steady and best-aligned."""
    count = min(len(ours_trace), len(ref_trace))
    if count == 0:
        raise ValueError('empty trace')
    ours, ref = ours_trace[:count], ref_trace[:count]
    best_pct, best_shift = -1.0, 0
    for shift in range(-DEFAULT_MAX_SHIFT, DEFAULT_MAX_SHIFT + 1):
        pairs = [(ours[i][2], ref[i + shift][2])
                 for i in range(count) if 0 <= i + shift < count]
        if not pairs:
            continue
        pct = sum(1 for a, b in pairs if a == b) / len(pairs) * 100
        # Prefer the smallest absolute shift on a tie, same as the index score.
        if pct > best_pct + 1e-12 or (
                abs(pct - best_pct) < 1e-12
                and (abs(shift), shift) < (abs(best_shift), best_shift)):
            best_pct, best_shift = pct, shift
    return {
        'geometry_pct': rate(ours, ref, 2, 0),
        'steady_geometry_pct': rate(ours, ref, 2, 30),
        'best_geometry_pct': round(best_pct, 4),
        'geometry_shift': best_shift,
    }


def extract_zip(path, destination):
    with zipfile.ZipFile(path) as archive:
        names = [name for name in archive.namelist()
                 if name.lower().endswith(('.nes', '.unh'))
                 and not name.endswith('/')]
        if not names:
            raise RuntimeError('no .nes member')
        data = archive.read(names[0])
    with open(destination, 'wb') as handle:
        handle.write(data)
    return data


def run(cmd, cwd, tmp):
    env = os.environ.copy()
    env['TMPDIR'] = tmp
    return subprocess.run(
        ['nice', '-n', '19', *cmd],
        cwd=cwd, env=env, capture_output=True, text=True, timeout=TIMEOUT,
    )


def measure(title, args, tmp):
    path = os.path.join(args.nes_dir, title + '.zip')
    record = {
        'system': 'nes',
        'format': 'Headered',
        'title': title,
        'oracle': 'rustynes',
        'oracle_commit': args.oracle_commit,
        'frames': args.frames,
        'tested': RUN_DATE,
        'metric': 'nes-index',
    }
    if not os.path.exists(path):
        record['status'] = 'error'
        record['error'] = f'ROM zip not found: {path}'
        return record
    rom = os.path.join(tmp, 'game.nes')
    ours_trace_path = os.path.join(tmp, 'ours.trace')
    ref_trace_path = os.path.join(tmp, 'ref.trace')
    ours_seq = os.path.join(tmp, 'ours.idxseq')
    ref_seq = os.path.join(tmp, 'ref.idxseq')
    try:
        data = extract_zip(path, rom)
        record['sha256'] = hashlib.sha256(data).hexdigest()
        region = rerun_index.detect_region(data)
        if region != 'NTSC':
            record['region'] = region
        proc = run(
            [args.unko, 'trace', rom, '--frames', str(args.frames),
             '--out', ours_trace_path, '--indices-seq', ours_seq,
             '--no-state'],
            ROOT, tmp,
        )
        if proc.returncode != 0:
            raise RuntimeError(
                'ours: ' + (proc.stderr or proc.stdout).strip()[:200])
        proc = run(
            [args.host, rom, str(args.frames), '--indices-seq', ref_seq],
            ROOT, tmp,
        )
        if proc.returncode != 0:
            raise RuntimeError(
                'rustynes: ' + (proc.stderr or proc.stdout).strip()[:200])
        with open(ref_trace_path, 'w') as handle:
            handle.write(proc.stdout)
        ours_frames = load_frames(ours_seq, args.frames)
        ref_frames = load_frames(ref_seq, args.frames)
        if ref_frames[-1].uniform and not ours_frames[-1].uniform:
            raise RuntimeError(
                'rustynes final frame is uniform blank '
                '(oracle did not render the board)')
        metrics = index_metrics(
            ours_frames, ref_frames, max_shift=args.max_shift)
        if metrics['video_pct'] is None:
            raise RuntimeError('no scored frames (all frames excluded)')
        ours_trace = parse_trace(ours_trace_path)
        ref_trace = parse_trace(ref_trace_path)
        metrics['best_shift'] = metrics['index_shift']
        metrics.update(geometry_metrics(ours_trace, ref_trace))
        metrics['audio_pct'] = rate(ours_trace, ref_trace, 1, 0)
        metrics['status'] = 'ok'
        record.update(metrics)
        return record
    except subprocess.TimeoutExpired:
        record['status'] = 'error'
        record['error'] = f'timed out after {TIMEOUT:.0f}s'
    except Exception as error:  # noqa: BLE001 - one bad ROM must not stop a shard
        record['status'] = 'error'
        # Keep the scratch path out of the ledger so identical failures compare.
        message = str(error).replace(rom, '<rom>')
        if isinstance(error, RuntimeError):
            record['error'] = message[:300]
        else:
            record['error'] = f'{type(error).__name__}: {message}'[:300]
    for field in SCORE_FIELDS:
        record[field] = None
    return record


def read_rows(path):
    rows = []
    if not os.path.exists(path):
        return rows
    with open(path) as handle:
        for line in handle:
            line = line.strip()
            if line:
                try:
                    rows.append(json.loads(line))
                except ValueError:
                    continue
    return rows


def write_rows(path, rows):
    directory = os.path.dirname(os.path.abspath(path))
    os.makedirs(directory, exist_ok=True)
    handle, tmp_path = tempfile.mkstemp(prefix='.rustynes-', dir=directory)
    try:
        with os.fdopen(handle, 'w') as out:
            for row in rows:
                out.write(json.dumps(row, ensure_ascii=False) + '\n')
        os.chmod(tmp_path, 0o644)
        os.replace(tmp_path, path)
    except Exception:
        try:
            os.unlink(tmp_path)
        except OSError:
            pass
        raise


def merge_rows(baseline, overrides):
    """Overlay rows by title, preserving baseline order and appending new."""
    by_title = {row.get('title'): row for row in overrides}
    merged = []
    seen = set()
    for row in baseline:
        title = row.get('title')
        merged.append(by_title.get(title, row))
        seen.add(title)
    for title in sorted(set(by_title) - seen):
        merged.append(by_title[title])
    return merged


def is_done(row, since, retry_errors):
    if not row:
        return False
    if str(row.get('tested') or '') < since:
        return False
    return row.get('status') == 'ok' or not retry_errors


def select_titles(args, baseline):
    if args.titles_file:
        with open(args.titles_file) as handle:
            return [line.strip() for line in handle if line.strip()]
    titles = [row.get('title') for row in baseline
              if row.get('system') == 'nes' and row.get('title')]
    if args.limit is not None:
        titles = titles[:max(args.limit, 0)]
    return titles


def shard_files(out):
    return sorted(glob.glob(out + '.shard*'))


def recover_shards(out):
    """Merge any surviving shard files into ``out`` and remove them."""
    pending = []
    for path in shard_files(out):
        pending.extend(read_rows(path))
    if not pending:
        return
    merged = merge_rows(read_rows(out), pending)
    write_rows(out, merged)
    for path in shard_files(out):
        os.unlink(path)
    print(f'recovered {len(pending)} row(s) from a previous shard')


def worker_main(args, tmp):
    done = {}
    for row in read_rows(args.out):
        done[row.get('title')] = row
    for row in read_rows(args.shard):
        done[row.get('title')] = row
    with open(args.titles_file) as handle:
        titles = [line.strip() for line in handle if line.strip()]
    todo = [title for title in titles
            if not is_done(done.get(title), args.since, args.retry_errors)]
    if not todo:
        print(f'worker {args.worker_id}: nothing to do', flush=True)
        return 0
    failed = 0
    with open(args.shard, 'a') as handle:
        for index, title in enumerate(todo, 1):
            record = measure(title, args, tmp)
            handle.write(json.dumps(record, ensure_ascii=False) + '\n')
            handle.flush()
            os.fsync(handle.fileno())
            if record.get('status') == 'ok':
                score = record.get('video_pct')
                print(f'worker {args.worker_id}: [{index}/{len(todo)}] '
                      f'{score:8.3f} {title}', flush=True)
            else:
                failed += 1
                print(f'worker {args.worker_id}: [{index}/{len(todo)}] '
                      f'ERROR {title}: {record.get("error")}', flush=True)
    print(f'worker {args.worker_id}: done, {failed} error(s)', flush=True)
    return 0


def report(out, baseline, since):
    rows = read_rows(out)
    measured = [row for row in rows if str(row.get('tested') or '') >= since]
    carried = len(rows) - len(measured)
    ok = [row for row in measured if row.get('status') == 'ok']
    errors = [row for row in measured if row.get('status') != 'ok']
    scores = [row['video_pct'] for row in ok if row.get('video_pct') is not None]
    print(f'ledger rows: {len(rows)}  measured on/after {since}: {len(measured)}  '
          f'carried over: {carried}')
    print(f'measured: {len(ok)}  errors: {len(errors)}')
    if scores:
        exact = sum(1 for value in scores if value == 100.0)
        near = sum(1 for value in scores if value >= 99.9999)
        print(f'at exactly 100: {exact}  >=99.9999: {near}  '
              f'mean: {sum(scores) / len(scores):.4f}')
        for low, high in ((0, 50), (50, 90), (90, 99), (99, 100)):
            count = sum(1 for value in scores if low <= value < high)
            print(f'  {low:>2}-{high:<3}: {count}')
        print(f'  == 100: {exact}')
    shifts = {}
    for row in ok:
        key = row.get('best_shift')
        shifts[key] = shifts.get(key, 0) + 1
    print('best_shift: ' + ', '.join(
        f'{shift}:{count}' for shift, count in sorted(
            shifts.items(), key=lambda item: (item[0] is None, item[0]))))
    mappers = {}
    prefixes = {}
    for row in errors:
        message = (row.get('error') or '')
        if 'UnsupportedMapper(' in message:
            number = message.split('UnsupportedMapper(', 1)[1].split(')', 1)[0]
            mappers[number] = mappers.get(number, 0) + 1
        prefixes[message.split(':', 1)[0][:60]] = (
            prefixes.get(message.split(':', 1)[0][:60], 0) + 1)
    print('errors by kind:')
    for key, count in sorted(prefixes.items(), key=lambda item: -item[1]):
        print(f'  {count:5d}  {key}')
    if mappers:
        print('UnsupportedMapper rows:')
        for number, count in sorted(mappers.items(), key=lambda item: -item[1]):
            print(f'  {count:5d}  mapper {number}')
    if baseline:
        before = read_rows(baseline)
        before_ok = [row for row in before
                     if row.get('status') == 'ok'
                     and row.get('video_pct') is not None]
        before_scores = [row['video_pct'] for row in before_ok]
        if before_scores:
            before_at100 = sum(1 for value in before_scores if value >= 99.9999)
            print(f'before ({baseline}): measured {len(before_ok)}  '
                  f'at 100 {before_at100}  '
                  f'mean {sum(before_scores) / len(before_scores):.4f}')


def parse_args(argv=None):
    parser = argparse.ArgumentParser(description='RustyNES NES accuracy harness')
    parser.add_argument('--out', required=True, help='checkpoint and merged ledger')
    parser.add_argument('--jobs', type=int, default=DEFAULT_JOB)
    parser.add_argument('--frames', type=int, default=FRAMES)
    parser.add_argument('--max-shift', type=int, default=DEFAULT_MAX_SHIFT)
    parser.add_argument('--limit', type=int)
    parser.add_argument('--titles-file')
    parser.add_argument('--since', default=RUN_DATE)
    parser.add_argument('--retry-errors', action='store_true')
    parser.add_argument('--oracle-commit', default=DEFAULT_ORACLE_COMMIT)
    parser.add_argument('--host', default=DEFAULT_HOST)
    parser.add_argument('--unko', default=UNKO,
                        help='unko binary (default target/release/unko)')
    parser.add_argument('--skip-preflight', action='store_true',
                        help='skip the stale-binary check (external --unko)')
    parser.add_argument('--nes-dir', default=NES_DIR)
    parser.add_argument('--report', action='store_true')
    parser.add_argument('--baseline', help='old ledger for the report')
    parser.add_argument('--worker', action='store_true', help=argparse.SUPPRESS)
    parser.add_argument('--worker-id', type=int, default=0, help=argparse.SUPPRESS)
    parser.add_argument('--shard', help=argparse.SUPPRESS)
    args = parser.parse_args(argv)
    if not 1 <= args.jobs <= MAX_JOBS:
        parser.error(f'--jobs must be between 1 and {MAX_JOBS}')
    if args.frames < 1:
        parser.error('--frames must be at least 1')
    if args.max_shift < 0:
        parser.error('--max-shift must be non-negative')
    if args.titles_file and not os.path.isfile(args.titles_file):
        parser.error(f'--titles-file not found: {args.titles_file}')
    return args


def main(argv=None):
    args = parse_args(argv)
    if args.report:
        report(args.out, args.baseline, args.since)
        return 0
    if not os.path.exists(args.host):
        print(f'aborting: RustyNES trace host not found: {args.host}')
        return 1
    if os.path.abspath(args.out) == os.path.abspath(LEDGER) and not args.skip_preflight:
        from check_run import command_binary
        if command_binary() != 0:
            print('aborting: binary pre-flight failed')
            return 1
    os.makedirs(DEFAULT_TMP, exist_ok=True)

    if args.worker:
        tmp = tempfile.mkdtemp(prefix=f'rustynes-{args.worker_id}-', dir=DEFAULT_TMP)
        try:
            return worker_main(args, tmp)
        finally:
            shutil.rmtree(tmp, ignore_errors=True)

    # Resume: fold surviving shards into the checkpoint before planning work.
    recover_shards(args.out)
    baseline = read_rows(args.out)
    if not baseline:
        baseline = read_rows(LEDGER)
    known = {row.get('title'): row for row in baseline}
    titles = select_titles(args, baseline)
    todo = [title for title in titles
            if not is_done(known.get(title), args.since, args.retry_errors)]
    print(f'worklist: {len(titles)}  already done: {len(titles) - len(todo)}  '
          f'todo: {len(todo)}')
    if not todo:
        write_rows(args.out, merge_rows(baseline, []))
        report(args.out, args.baseline, args.since)
        return 0

    jobs = max(1, min(args.jobs, len(todo)))
    run_dir = tempfile.mkdtemp(prefix=f'rustynes-run-{os.getpid()}-', dir=DEFAULT_TMP)
    processes = []
    try:
        for index in range(jobs):
            chunk = todo[index::jobs]
            titles_file = os.path.join(run_dir, f'titles-{index}.txt')
            with open(titles_file, 'w') as handle:
                handle.write('\n'.join(chunk) + '\n')
            shard = f'{args.out}.shard{index}'
            command = [
                sys.executable, os.path.abspath(__file__),
                '--worker', '--worker-id', str(index),
                '--titles-file', titles_file, '--shard', shard,
                '--out', args.out, '--frames', str(args.frames),
                '--max-shift', str(args.max_shift), '--since', args.since,
                '--oracle-commit', args.oracle_commit,
                '--host', args.host, '--unko', args.unko,
                '--nes-dir', args.nes_dir,
            ]
            if args.skip_preflight:
                command.append('--skip-preflight')
            if args.retry_errors:
                command.append('--retry-errors')
            processes.append(subprocess.Popen(command, cwd=ROOT))
        codes = [process.wait() for process in processes]
    finally:
        shutil.rmtree(run_dir, ignore_errors=True)

    overrides = []
    for path in shard_files(args.out):
        overrides.extend(read_rows(path))
    merged = merge_rows(baseline, overrides)
    write_rows(args.out, merged)
    for path in shard_files(args.out):
        os.unlink(path)
    print(f'merged {len(overrides)} measured row(s) into {args.out}')
    report(args.out, args.baseline, args.since)
    return 0 if all(code == 0 for code in codes) else 1


if __name__ == '__main__':
    sys.exit(main())