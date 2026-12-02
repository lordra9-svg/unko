#!/usr/bin/env python3
"""Resumable, parallel driver for the NES accuracy harness.

``rerun_index.py`` measures one title at a time (~20 s each) and rewrites the
whole ledger after every row, so a single serial pass over the ~7,000-title
ledger takes tens of hours and a dropped connection loses the pass. This driver
splits the work into title chunks, keeps one temporary worktree per worker so
ledgers never contend, checkpoints every finished chunk into ``--out``, and
skips titles that ``--out`` (or the repository ledger, when ``--out`` does not
exist yet) already shows as measured on/after ``--since``.

Usage:
    shard_run.py --out PATH [--jobs N] [--chunk M] [--retries K]
                 [--since YYYY-MM-DD] [--titles-file PATH] [--limit N]

``--out`` is both the checkpoint and the final merged ledger: a restart with the
same ``--out`` re-reads the finished rows and resumes where the previous run
stopped. The repository ledger is only written when ``--out`` names it.

Exit status is 1 when a title still fails after the last retry, or when a row
regresses beyond tolerance against the repository ledger. Otherwise 0.
"""

import argparse
import json
import os
import queue
import shutil
import subprocess
import sys
import tempfile
import threading
import time
from datetime import date

import check_run
from build_shortfall import IGNORED

LEDGER = check_run.LEDGER

DEFAULT_TMP = '/tmp/opencode'
DEFAULT_JOBS = 4
MAX_JOBS = 8
DEFAULT_CHUNK = 25
DEFAULT_RETRIES = 2
# POSIX caps a single argv at 128 KiB; stay well under it because the ares
# capture helper is invoked with the same environment.
MAX_ARGV_BYTES = 60000
# Interpreter, script path and the --titles flag.
ARGV_OVERHEAD = 512
ERROR_PREFIX = 'ERROR '


def today_harness():
    """The harness' own run date.

    ``rerun_index.py`` stamps every row with ``date.today()`` (local), so the
    resume default must use the same clock. A UTC default would appear to be in
    the future for up to a day on hosts behind UTC, and freshly measured rows
    would never count as finished.
    """
    return date.today().isoformat()


def read_rows(path):
    """Parse a JSONL ledger into a list of rows, preserving file order."""
    rows = []
    with open(path) as handle:
        for line in handle:
            line = line.strip()
            if line:
                rows.append(json.loads(line))
    return rows


def rows_by_title(rows):
    """Index rows by title; a later duplicate wins, matching ``read_ledger``."""
    return {row.get('title'): row for row in rows}


def write_rows(path, rows):
    """Write *rows* atomically so a crash cannot leave a half ledger."""
    directory = os.path.dirname(os.path.abspath(path))
    os.makedirs(directory, exist_ok=True)
    handle, tmp_path = tempfile.mkstemp(prefix='.shard-', dir=directory)
    try:
        with os.fdopen(handle, 'w') as out:
            for row in rows:
                out.write(json.dumps(row, ensure_ascii=False) + '\n')
        # mkstemp is 0600; keep the ledger readable like the committed one.
        os.chmod(tmp_path, 0o644)
        os.replace(tmp_path, path)
    except Exception:
        try:
            os.unlink(tmp_path)
        except OSError:
            pass
        raise


def select_titles(rows, titles_file=None, limit=None, excluded=IGNORED):
    """Return the work list, in ledger order unless a titles file overrides it.

    The default campaign list is every NES row outside the excluded-dump
    policy. A titles file is one title per line and keeps its own order;
    duplicates and blank lines are dropped so a title is never measured twice.
    """
    if titles_file is None:
        titles = [row['title'] for row in rows
                  if row.get('system') == 'nes' and not excluded.search(row['title'])]
        ordered = titles
    else:
        ordered = []
        seen = set()
        with open(titles_file) as handle:
            for line in handle:
                title = line.strip()
                if title and title not in seen:
                    seen.add(title)
                    ordered.append(title)
    if limit is not None:
        ordered = ordered[:max(limit, 0)]
    return ordered


def resume_key(row):
    """The date a row was last measured, as an ISO string ('' when absent)."""
    return str(row.get('tested') or '')


def is_finished(row, since):
    """True when *row* is an ``ok`` measurement on or after *since*."""
    if not row:
        return False
    return row.get('status') == 'ok' and resume_key(row) >= since


def filter_resume(titles, known, since):
    """Split *titles* into (still to run, already finished), preserving order."""
    todo, skipped = [], 0
    for title in titles:
        if is_finished(known.get(title), since):
            skipped += 1
        else:
            todo.append(title)
    return todo, skipped


def chunk_titles(titles, chunk_size, max_argv_bytes=MAX_ARGV_BYTES,
                 overhead=ARGV_OVERHEAD):
    """Split *titles* into chunks bounded by count and by argv byte length."""
    if chunk_size < 1:
        raise ValueError('chunk size must be at least 1')
    chunks, current, used = [], [], overhead
    for title in titles:
        cost = len(title.encode('utf-8')) + 1
        if current and (len(current) >= chunk_size or used + cost > max_argv_bytes):
            chunks.append(current)
            current, used = [], overhead
        current.append(title)
        used += cost
    if current:
        chunks.append(current)
    return chunks


def error_payloads(stdout):
    """Return the text after ``ERROR `` for every error line in *stdout*."""
    return [line[len(ERROR_PREFIX):] for line in stdout.splitlines()
            if line.startswith(ERROR_PREFIX)]


def failing_titles(stdout, titles):
    """Titles in *titles* that the harness reported on an ``ERROR`` line.

    The harness prints ``ERROR <title> <message>``, so the title is the longest
    candidate that prefixes the payload. Matching longest-first keeps a title
    like ``Foo`` from claiming the error printed for ``Foo 2``.
    """
    ordered = sorted(titles, key=len, reverse=True)
    failed = set()
    for payload in error_payloads(stdout):
        for title in ordered:
            if payload == title or payload.startswith(title + ' '):
                failed.add(title)
                break
    return [title for title in titles if title in failed]


def chunk_outcome(returncode, stdout, titles):
    """Return ``(ok, failed_titles)`` for one ``rerun_index.py`` invocation.

    A non-zero exit retries the whole chunk, so every title is reported as
    failing unless the output pins the error to specific titles.
    """
    failed = failing_titles(stdout, titles)
    if returncode != 0 and not failed:
        failed = list(titles)
    return not failed, failed


def merge_rows(baseline_rows, measured, overlay_rows=None):
    """Merge measured and checkpoint rows into *baseline_rows* order.

    *measured* maps title -> row from this run and wins outright. When a
    checkpoint (*overlay_rows*) is supplied, its rows fill in titles that were
    finished by an earlier run, so a restart never drops measured work. Titles
    that appear in neither baseline nor checkpoint are appended in sorted order.
    """
    overlay = rows_by_title(overlay_rows or [])
    merged = []
    seen = set()
    for row in baseline_rows:
        title = row.get('title')
        if title in measured:
            merged.append(measured[title])
        elif title in overlay:
            merged.append(overlay[title])
        else:
            merged.append(row)
        seen.add(title)
    for title in sorted(set(measured) | set(overlay)):
        if title in seen:
            continue
        row = measured.get(title)
        merged.append(row if row is not None else overlay[title])
        seen.add(title)
    return merged


class Progress:
    """Counters shared by the worker threads."""

    def __init__(self):
        self.lock = threading.Lock()
        self.checkpoint_lock = threading.Lock()
        self.measured = {}
        self.failed = []
        self.failures = []
        self.attempted = set()
        self.retried_chunks = 0
        self.retry_attempts = 0


def checkpoint(progress, baseline_rows, overlay_rows, out):
    """Atomically write the merged ledger for every chunk finished so far.

    The snapshot of ``progress.measured`` is taken under the worker lock and the
    merge (thousands of rows) runs outside it, so checkpointing does not stall
    the workers measuring. ``checkpoint_lock`` serialises writers so two chunks
    finishing together cannot interleave, and an older snapshot cannot overwrite
    a newer one. Returns the number of merged rows written.
    """
    with progress.checkpoint_lock:
        with progress.lock:
            measured = dict(progress.measured)
        merged = merge_rows(baseline_rows, measured, overlay_rows)
        write_rows(out, merged)
    return len(merged)


def run_chunk(root, script, titles):
    return subprocess.run(
        [sys.executable, script, '--titles', *titles],
        cwd=root, capture_output=True, text=True,
    )


def worker_loop(worker_id, root, script, jobs, progress, retries, delay,
                chunk_total, baseline_rows, overlay_rows, out):
    """Consume chunks from *jobs* in the worker's own temporary tree.

    Only rows that the harness actually changed are recorded. An unchanged row
    means the title was skipped (``MISSING``) or failed, so the merge falls back
    to the baseline/checkpoint row instead of rewriting it from a stale copy.
    """
    ledger = os.path.join(root, 'compatibility', 'accuracy-ares.jsonl')
    start_rows = rows_by_title(read_rows(ledger))
    while True:
        try:
            number, titles = jobs.get_nowait()
        except queue.Empty:
            break
        attempts = 0
        rows = {}
        try:
            while True:
                result = run_chunk(root, script, titles)
                ok, failed = chunk_outcome(result.returncode, result.stdout, titles)
                if ok or attempts >= retries:
                    break
                attempts += 1
                with progress.lock:
                    progress.retry_attempts += 1
                reason = error_payloads(result.stdout)
                detail = reason[0] if reason else f'exit {result.returncode}'
                print(f'worker {worker_id}: chunk {number + 1}/{chunk_total} '
                      f'retry {attempts}: {detail[:160]}', flush=True)
                time.sleep(delay)
            detail = (result.stderr or '').strip()[-200:]
            rows = rows_by_title(read_rows(ledger))
        except (OSError, ValueError, subprocess.SubprocessError) as error:
            failed = list(titles)
            detail = f'{type(error).__name__}: {error}'[:200]
        with progress.lock:
            progress.attempted.update(titles)
            if attempts:
                progress.retried_chunks += 1
            if failed:
                progress.failed.extend(failed)
                for title in failed:
                    progress.failures.append((title, detail))
            for title in titles:
                if title in failed:
                    continue
                row = rows.get(title)
                if row is not None and row != start_rows.get(title):
                    progress.measured[title] = row
        status = f'{len(titles) - len(failed)} changed'
        if failed:
            status += f', {len(failed)} failed'
        if attempts:
            status += f', {attempts} retry'
        print(f'worker {worker_id}: chunk {number + 1}/{chunk_total} {status}',
              flush=True)
        # Every finished chunk is durable in --out, so a crash loses at most the
        # chunks still in flight. A failed chunk is checkpointed too: the rows it
        # did measure before failing must survive.
        rows_written = checkpoint(progress, baseline_rows, overlay_rows, out)
        print(f'checkpoint: {rows_written} rows', flush=True)


def prepare_worker(index, tmp_base):
    root = tempfile.mkdtemp(prefix=f'shard-{index}-', dir=tmp_base)
    return root, check_run._prepare_tree(root)


def measure(chunks, jobs, retries, delay, tmp_base, baseline_rows, overlay_rows,
            out):
    """Run every chunk in parallel; return the populated Progress."""
    progress = Progress()
    work = queue.Queue()
    for number, titles in enumerate(chunks):
        work.put((number, titles))
    roots = []
    threads = []
    try:
        for index in range(jobs):
            root, script = prepare_worker(index, tmp_base)
            roots.append(root)
            thread = threading.Thread(
                target=worker_loop,
                args=(index, root, script, work, progress, retries, delay,
                      len(chunks), baseline_rows, overlay_rows, out),
                daemon=True,
            )
            thread.start()
            threads.append(thread)
        for thread in threads:
            thread.join()
    finally:
        for root in roots:
            shutil.rmtree(root, ignore_errors=True)
    return progress


def print_changes(label, rows):
    print(f'{label} ({len(rows)}):')
    for title, before, after, delta in rows:
        print(f'  {title}: {before:.4f} -> {after:.4f} ({delta:+.4f})')


def parse_args(argv=None):
    parser = argparse.ArgumentParser(
        description='Resumable, parallel driver for the NES accuracy harness.')
    parser.add_argument('--out', required=True,
                        help='checkpoint and merged ledger path')
    parser.add_argument('--jobs', type=int, default=DEFAULT_JOBS,
                        help=f'worker processes (default {DEFAULT_JOBS}, max {MAX_JOBS})')
    parser.add_argument('--chunk', type=int, default=DEFAULT_CHUNK,
                        help=f'titles per invocation (default {DEFAULT_CHUNK})')
    parser.add_argument('--retries', type=int, default=DEFAULT_RETRIES,
                        help=f'retries per failed chunk (default {DEFAULT_RETRIES})')
    parser.add_argument('--since', default=today_harness(),
                        help='resume date YYYY-MM-DD (default: today, harness local date)')
    parser.add_argument('--titles-file',
                        help='measure these titles (one per line) instead of the ledger')
    parser.add_argument('--limit', type=int,
                        help='truncate the work list (for smoke runs)')
    args = parser.parse_args(argv)
    if not 1 <= args.jobs <= MAX_JOBS:
        parser.error(f'--jobs must be between 1 and {MAX_JOBS}')
    if args.chunk < 1:
        parser.error('--chunk must be at least 1')
    if args.retries < 0:
        parser.error('--retries must not be negative')
    if args.titles_file is not None and not os.path.isfile(args.titles_file):
        parser.error(f'--titles-file not found: {args.titles_file}')
    return args


def main(argv=None):
    args = parse_args(argv)

    # Mandatory pre-flight: the harness has twice measured a stale binary.
    if check_run.command_binary() != 0:
        print('aborting: binary pre-flight failed')
        return 1

    baseline_rows = read_rows(LEDGER)
    overlay_rows = []
    if os.path.abspath(args.out) != os.path.abspath(LEDGER) and os.path.exists(args.out):
        overlay_rows = read_rows(args.out)
        print(f'checkpoint: resuming from {args.out} ({len(overlay_rows)} rows)')

    known = rows_by_title(baseline_rows)
    known.update(rows_by_title(overlay_rows))

    titles = select_titles(baseline_rows, args.titles_file, args.limit, IGNORED)
    todo, skipped = filter_resume(titles, known, args.since)
    chunks = chunk_titles(todo, args.chunk)
    jobs = max(1, min(args.jobs, len(chunks))) if chunks else 0

    print(f'worklist: {len(titles)} title(s), {skipped} already ok on/after {args.since}')
    print(f'todo: {len(todo)} title(s) in {len(chunks)} chunk(s), {jobs} worker(s)')

    if chunks:
        tmp_base = os.environ.get('UNKO_ACC_TMP', DEFAULT_TMP)
        os.makedirs(tmp_base, exist_ok=True)
        progress = measure(chunks, jobs, args.retries, 2.0, tmp_base,
                           baseline_rows, overlay_rows, args.out)
        measured, failed = progress.measured, progress.failed
        retried_chunks, retry_attempts = progress.retried_chunks, progress.retry_attempts
        failures = progress.failures
        # A worker that died before its queue drained would otherwise leave
        # titles silently unmeasured; treat them as failed.
        unattempted = [title for title in todo if title not in progress.attempted]
        failed = failed + unattempted
        failures = failures + [(title, 'chunk never ran') for title in unattempted]
    else:
        measured, failed = {}, []
        retried_chunks = retry_attempts = 0
        failures = []

    merged = merge_rows(baseline_rows, measured, overlay_rows)
    write_rows(args.out, merged)

    merged_by_title = rows_by_title(merged)
    # "Measured" counts rows the harness touched on/after --since, including a
    # harness-status error: that is a measurement, not a driver failure.
    measured_count = sum(1 for title in todo
                         if resume_key(merged_by_title.get(title) or {}) >= args.since)
    print(f'measured: {measured_count}')
    print(f'skipped: {skipped}')
    print(f'retried: {retried_chunks} chunk(s), {retry_attempts} extra attempt(s)')
    print(f'failed: {len(failed)}')
    for title, detail in failures:
        print(f'  {title}: {detail}')

    result = check_run.diff_rows(rows_by_title(baseline_rows), merged_by_title)
    print_changes('Improved', result['improved'])
    print_changes('Regressed', result['regressed'])
    print(f'Unchanged: {result["unchanged"]}')
    if result['unscored']:
        print(f'Unscored (skipped): {len(result["unscored"])}')
    if result['added']:
        print(f'Added ({len(result["added"])}): ' + ', '.join(result['added']))
    if result['removed']:
        print(f'Removed ({len(result["removed"])}): ' + ', '.join(result['removed']))
    print(f'ledger: {os.path.abspath(args.out)}')

    if result['regressed']:
        print(f'verdict: FAIL {len(result["regressed"])} rows regressed beyond tolerance'
              + (f'; {len(failed)} title(s) failed' if failed else ''))
        return 1
    if failed:
        print(f'verdict: FAIL {len(failed)} title(s) failed after retries')
        return 1
    print('verdict: OK no row regressed and no title failed')
    return 0


if __name__ == '__main__':
    sys.exit(main())
