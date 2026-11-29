#!/usr/bin/env python3
"""Pre-flight checks for an ares accuracy measurement run.

The harness has two ways to produce a misleading result:

* measuring a stale ``target/release/unko`` that predates the source, and
* reading a changed ledger row as a regression when it is stale-ledger drift.

This tool checks the binary the harness will use, verifies that repeated runs
of ``rerun_index.py`` score the same titles identically, and diffs two ledgers
with the same scoring precedence as ``build_shortfall.py``.

Usage:
    check_run.py binary
    check_run.py determinism --titles "Akuma-kun" "Bayou Billy" [--repeat N]
    check_run.py diff --baseline OLD.jsonl --current NEW.jsonl [--tolerance T]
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

from build_shortfall import score

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
BINARY = os.path.join(ROOT, 'target/release/unko')
LEDGER = os.path.join(ROOT, 'compatibility/accuracy-ares.jsonl')
CRATES = os.path.join(ROOT, 'crates')
RERUN = os.path.join(ROOT, 'tools/ares-nes-accuracy/rerun_index.py')
ORACLE = os.path.join(ROOT, 'tools/snes-oracle')


def newest_source(crates_dir):
    """Return ``(path, mtime)`` for the newest ``crates/*/src/**/*.rs`` file."""
    newest_path = None
    newest_mtime = None
    pattern = os.path.join(crates_dir, '*', 'src', '**', '*.rs')
    for path in glob.glob(pattern, recursive=True):
        try:
            mtime = os.path.getmtime(path)
        except OSError:
            continue
        if newest_mtime is None or mtime > newest_mtime:
            newest_path, newest_mtime = path, mtime
    return newest_path, newest_mtime


def is_stale(binary_mtime, newest_source_mtime):
    """True when the binary is older than the newest source file.

    A missing source tree (``None``) cannot prove staleness, so it is not stale.
    """
    if newest_source_mtime is None:
        return False
    return binary_mtime < newest_source_mtime


def md5_of(path):
    digest = hashlib.md5()
    with open(path, 'rb') as handle:
        for block in iter(lambda: handle.read(1 << 20), b''):
            digest.update(block)
    return digest.hexdigest()


def git_output(*args):
    try:
        return subprocess.check_output(
            ['git', *args], cwd=ROOT, text=True, stderr=subprocess.DEVNULL
        ).strip()
    except (OSError, subprocess.CalledProcessError):
        return None


def command_binary():
    """Print the harness binary and exit 1 when it is missing or stale."""
    newest_path, newest_mtime = newest_source(CRATES)
    head = git_output('rev-parse', 'HEAD') or 'unknown'
    status = git_output('status', '--porcelain')
    clean = 'yes' if status == '' else 'no'
    print(f'binary: {os.path.abspath(BINARY)}')
    if not os.path.exists(BINARY):
        print('md5: missing')
        print(f'head: {head}')
        print(f'clean: {clean}')
        if newest_path:
            print(f'newest source: {newest_path}')
        print('verdict: MISSING binary')
        return 1
    binary_mtime = os.path.getmtime(BINARY)
    print(f'md5: {md5_of(BINARY)}')
    print(f'head: {head}')
    print(f'clean: {clean}')
    if newest_path:
        print(f'newest source: {newest_path}')
    if is_stale(binary_mtime, newest_mtime):
        print('verdict: STALE binary is older than the newest Rust source')
        return 1
    print('verdict: OK binary is newer than the newest Rust source')
    return 0


def compare_scores(runs):
    """Return titles whose score differs across *runs* (a list of dicts)."""
    if not runs:
        return []
    titles = set()
    for run in runs:
        titles.update(run)
    moved = []
    for title in sorted(titles):
        values = [run.get(title) for run in runs]
        first = values[0]
        if any(value != first for value in values[1:]):
            moved.append((title, values))
    return moved


def read_ledger(path):
    rows = {}
    with open(path) as handle:
        for line in handle:
            line = line.strip()
            if not line:
                continue
            row = json.loads(line)
            rows[row.get('title')] = row
    return rows


def _prepare_tree(root):
    """Build a throwaway worktree copy that leaves the real ledger untouched."""
    tools = os.path.join(root, 'tools', 'ares-nes-accuracy')
    os.makedirs(tools)
    os.makedirs(os.path.join(root, 'compatibility'))
    shutil.copy(RERUN, os.path.join(tools, 'rerun_index.py'))
    shutil.copy(LEDGER, os.path.join(root, 'compatibility', 'accuracy-ares.jsonl'))
    # The binary and the ares capture helper are read-only inputs.
    os.symlink(os.path.join(ROOT, 'target'), os.path.join(root, 'target'))
    os.symlink(ORACLE, os.path.join(root, 'tools', 'snes-oracle'))
    return os.path.join(tools, 'rerun_index.py')


def command_determinism(titles, repeat):
    """Run rerun_index.py *repeat* times and assert identical scores."""
    runs = []
    for _ in range(repeat):
        root = tempfile.mkdtemp(prefix='check-run-', dir=os.environ.get('UNKO_ACC_TMP', '/tmp/opencode'))
        try:
            script = _prepare_tree(root)
            subprocess.run(
                [sys.executable, script, '--titles', *titles],
                cwd=root, check=True, capture_output=True, text=True,
            )
            rows = read_ledger(os.path.join(root, 'compatibility', 'accuracy-ares.jsonl'))
            runs.append({title: score(rows.get(title, {})) for title in titles})
        finally:
            shutil.rmtree(root, ignore_errors=True)
    moved = compare_scores(runs)
    for title, values in moved:
        print(f'MOVED {title}: ' + ', '.join('n/a' if value is None else f'{value:.4f}' for value in values))
    if moved:
        print(f'verdict: FAIL {len(moved)} of {len(titles)} titles changed between runs')
        return 1
    print(f'verdict: OK {len(titles)} titles identical across {repeat} runs')
    return 0


def is_migrated(baseline_row, current_row):
    """True when a row moved from a legacy metric to the index metric.

    Re-measuring a legacy row on the ``nes-index`` metric changes its score by
    construction, so that move must not be read as an accuracy change.
    """
    return (baseline_row.get('metric') != 'nes-index'
            and current_row.get('metric') == 'nes-index')


def diff_rows(baseline_rows, current_rows, tolerance=0.0001):
    """Classify rows common to both ledgers and list added/removed titles."""
    improved, regressed, migrated, unscored = [], [], [], []
    unchanged = 0
    for title in sorted(set(baseline_rows) & set(current_rows)):
        before = score(baseline_rows[title])
        after = score(current_rows[title])
        if is_migrated(baseline_rows[title], current_rows[title]):
            delta = (after - before
                     if before is not None and after is not None else None)
            migrated.append((title, before, after, delta))
            continue
        if before is None or after is None:
            unscored.append(title)
            continue
        delta = after - before
        if delta > tolerance:
            improved.append((title, before, after, delta))
        elif delta < -tolerance:
            regressed.append((title, before, after, delta))
        else:
            unchanged += 1
    return {
        'improved': improved,
        'regressed': regressed,
        'migrated': migrated,
        'unchanged': unchanged,
        'unscored': unscored,
        'added': sorted(set(current_rows) - set(baseline_rows)),
        'removed': sorted(set(baseline_rows) - set(current_rows)),
    }


def _print_changes(label, rows):
    print(f'{label} ({len(rows)}):')
    for title, before, after, delta in rows:
        before_text = 'n/a' if before is None else f'{before:.4f}'
        after_text = 'n/a' if after is None else f'{after:.4f}'
        delta_text = 'n/a' if delta is None else f'{delta:+.4f}'
        print(f'  {title}: {before_text} -> {after_text} ({delta_text})')


def command_diff(baseline_path, current_path, tolerance):
    result = diff_rows(read_ledger(baseline_path), read_ledger(current_path), tolerance)
    _print_changes('Improved', result['improved'])
    _print_changes('Regressed', result['regressed'])
    _print_changes('Migrated', result['migrated'])
    print(f'Unchanged: {result["unchanged"]}')
    if result['unscored']:
        print(f'Unscored (skipped): {len(result["unscored"])}')
    print(f'Added ({len(result["added"])}): ' + ', '.join(result['added']))
    print(f'Removed ({len(result["removed"])}): ' + ', '.join(result['removed']))
    if result['regressed']:
        print(f'verdict: FAIL {len(result["regressed"])} rows regressed beyond {tolerance}')
        return 1
    print('verdict: OK no row regressed')
    return 0


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    sub = parser.add_subparsers(dest='command', required=True)

    sub.add_parser('binary', help='check the harness binary')

    determinism = sub.add_parser('determinism', help='check repeated scores')
    determinism.add_argument('--titles', nargs='+', required=True)
    determinism.add_argument('--repeat', type=int, default=2)

    diff = sub.add_parser('diff', help='compare two ledgers')
    diff.add_argument('--baseline', required=True)
    diff.add_argument('--current', required=True)
    diff.add_argument('--tolerance', type=float, default=0.0001)

    args = parser.parse_args(argv)
    if args.command == 'binary':
        return command_binary()
    if args.command == 'determinism':
        return command_determinism(args.titles, args.repeat)
    return command_diff(args.baseline, args.current, args.tolerance)


if __name__ == '__main__':
    sys.exit(main())
