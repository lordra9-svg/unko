#!/usr/bin/env python3
"""Sweep every below-100 NES row against a fresh Mednafen capture.

This formalises the ad-hoc /tmp/scale.py run: it selects the unique-content
below-100 rows from the ares ledger with the same score and policy filter
build_shortfall.py uses, captures each row with unko and Mednafen, scores it
with mednafen_compare.py, and appends one JSON record per row.

Usage:
    mednafen_sweep.py --out /tmp/sweep.jsonl [--limit 10] [--titles "Side Pocket"]
    mednafen_sweep.py --titles "Thexder, Zelda" --rom-dir /path/to/no-intro

Selection and scoring reuse build_shortfall.score, build_shortfall.IGNORED and
build_shortfall.dedupe_by_content, so the sweep population is exactly the
report's below-100 list (arbitration included) rather than a parallel rule.

Per row the tool runs:

    unko trace <rom> --frames N --out ... --indices-seq ... --no-state \
        --region <pal|ntsc>
    mednafen-capture.sh <rom> N <capture dir>     # PAL support in the script
    mednafen_compare.py --capture <dir> --indices <idxseq> --frames N \
        --mask <pal|full>

and records the mean agreement, the scored-frame count and the frames below
100%. The region comes from the ledger row (default NTSC); PAL rows set
MEDNAFEN_NES_PAL=1, NTSC rows 0, so the capture script does not depend on the
header alone. DENDY rows are recorded as skipped (Mednafen has no Dendy mode).

Resume: --out is JSON Lines. Every row already recorded is skipped unless
--retry-errors is given (which re-runs rows whose last status is not "ok"),
so an interrupted sweep continues where it stopped.

Classification: classify(ares, mednafen) labels a row as both-agree,
ares-confirms-unko, mednafen-confirms-unko or both-disagree at the same 99.9
bar build_shortfall uses. accuracy_band() buckets the ares score the way the
report's band table does. Neither reclassifies anything; this tool only ranks
candidates for the Mesen+FCEUX pair.
"""

import argparse
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import zipfile
from datetime import date

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
sys.path.insert(0, HERE)

import build_shortfall  # noqa: E402

BAR = 99.9
BOTH_AGREE = 'both-agree'
ARES_CONFIRMS = 'ares-confirms-unko'
MEDNAFEN_CONFIRMS = 'mednafen-confirms-unko'
BOTH_DISAGREE = 'both-disagree'

# Same buckets as build_shortfall's report table.
BANDS = ((0.0, 50.0, '0-50%'), (50.0, 90.0, '50-90%'),
         (90.0, 99.0, '90-99%'), (99.0, 100.0, '99-100%'))

DEFAULT_OUT = os.path.join(
    os.environ.get('XDG_CACHE_HOME', os.path.expanduser('~/.cache')),
    'accuracy-evidence', 'mednafen-sweep.jsonl')
DEFAULT_ROM_DIR = os.environ.get('NES_ROM_DIR', '')
DEFAULT_UNKO = os.environ.get('UNKO',
                              os.path.join(ROOT, 'target', 'release', 'unko'))
CAPTURE_SCRIPT = os.path.join(ROOT, 'tools', 'snes-oracle',
                              'mednafen-capture.sh')
COMPARE_SCRIPT = os.path.join(HERE, 'mednafen_compare.py')

MEAN_RE = re.compile(r'mean over (\d+) frames: ([0-9.]+)%')
FRAME_RE = re.compile(r'frame\s+(\d+):.*?([0-9.]+)%')


def is_number(value):
    return isinstance(value, (int, float)) and not isinstance(value, bool)


def accuracy_band(value):
    """Bucket a score the way build_shortfall's band table does."""
    if not is_number(value):
        return 'unmeasured'
    for low, high, label in BANDS:
        if low <= value < high:
            return label
    return '100%' if value >= 100.0 else 'out-of-range'


def classify(ares, mednafen, bar=BAR):
    """Four-way verdict for an ares score and a Mednafen mean."""
    ares_ok = is_number(ares) and ares >= bar
    mednafen_ok = is_number(mednafen) and mednafen >= bar
    if ares_ok and mednafen_ok:
        return BOTH_AGREE
    if ares_ok:
        return ARES_CONFIRMS
    if mednafen_ok:
        return MEDNAFEN_CONFIRMS
    return BOTH_DISAGREE


def parse_records(lines):
    """JSON objects from an output JSONL, skipping blank/broken lines."""
    records = []
    for line in lines:
        line = line.strip()
        if not line:
            continue
        try:
            record = json.loads(line)
        except (ValueError, TypeError):
            continue
        if isinstance(record, dict):
            records.append(record)
    return records


def recorded_titles(lines, include_failed=True):
    """Titles already present in the output, for resume.

    With include_failed (the default) every recorded title is done; without
    it only rows whose last status is "ok" count, so errors are retried.
    """
    titles = set()
    for record in parse_records(lines):
        title = record.get('title')
        if not title:
            continue
        if include_failed or record.get('status') == 'ok':
            titles.add(title)
    return titles


def select_rows(rows, done):
    """Rows whose title is not in done, preserving order."""
    return [row for row in rows if row.get('title') not in done]


def below_100_targets(rows):
    """Unique-content below-100 rows, exactly the report's population."""
    measured = [row for row in rows if row.get('status') == 'ok']
    eligible = [
        row for row in measured
        if build_shortfall.score(row) is not None
        and not build_shortfall.IGNORED.search(row['title'])
    ]
    contents, _, _ = build_shortfall.dedupe_by_content(eligible)
    targets = [row for row in contents if build_shortfall.score(row) < 100]
    targets.sort(key=lambda row: (build_shortfall.score(row), row['title']))
    return targets


def title_filter(value):
    """Comma-separated case-insensitive substrings, or None."""
    if not value:
        return None
    return [part.strip().lower() for part in value.split(',') if part.strip()]


def matches(title, filters):
    if not filters:
        return True
    lowered = title.lower()
    return any(needle in lowered for needle in filters)


def region_of(record):
    return (record.get('region') or 'NTSC').upper()


def find_rom(rom_dir, title):
    """Path to <title>.zip or <title>.nes under rom_dir, or None."""
    for name in (title + '.zip', title + '.nes'):
        path = os.path.join(rom_dir, name)
        if os.path.exists(path):
            return path
    return None


def extract_rom(archive, destination):
    """Write the first .nes member of a zip to destination."""
    with zipfile.ZipFile(archive) as bundle:
        names = [name for name in bundle.namelist()
                 if name.lower().endswith('.nes')]
        if not names:
            raise ValueError('%s holds no .nes member' % archive)
        with bundle.open(names[0]) as source, open(destination, 'wb') as out:
            shutil.copyfileobj(source, out)
    return destination


def parse_mean(text):
    match = MEAN_RE.search(text)
    return float(match.group(2)) if match else None


def parse_scored(text):
    match = MEAN_RE.search(text)
    return int(match.group(1)) if match else 0


def low_frames(text, threshold=100.0):
    """[{frame, pct}] for every scored frame below threshold, in order."""
    found = []
    for line in text.splitlines():
        match = FRAME_RE.match(line.strip())
        if match and float(match.group(2)) < threshold:
            found.append({'frame': int(match.group(1)),
                          'pct': float(match.group(2))})
    return found


def stable_slug(title):
    return ''.join(char if char.isalnum() else '_' for char in title)[:40]


def run_row(record, rom_dir, unko, frames, work_root, timeout, keep):
    """Measure one row and return its JSON record.

    Missing ROMs, capture failures and comparator errors are recorded as a
    status instead of aborting the sweep.
    """
    title = record['title']
    region = region_of(record)
    result = {
        'title': title,
        'region': region,
        'ares': build_shortfall.score(record),
        'tested': date.today().isoformat(),
    }
    if region == 'DENDY':
        result.update(status='skipped-dendy',
                      note='Mednafen has no Dendy timing mode')
        return result
    if not rom_dir:
        result.update(status='rom-missing', error='no --rom-dir given')
        return result
    rom = find_rom(rom_dir, title)
    if rom is None:
        result.update(status='rom-missing',
                      error='%s.zip / %s.nes not found' % (title, title))
        return result

    work = tempfile.mkdtemp(prefix=stable_slug(title) + '-', dir=work_root)
    try:
        local = os.path.join(work, 'game.nes')
        if rom.lower().endswith('.zip'):
            extract_rom(rom, local)
        else:
            shutil.copyfile(rom, local)

        idxseq = os.path.join(work, 'unko.idxseq')
        trace = os.path.join(work, 'unko.trace')
        subprocess.run(
            [unko, 'trace', local, '--frames', str(frames), '--out', trace,
             '--indices-seq', idxseq, '--no-state',
             '--region', region.lower()],
            check=True, capture_output=True, timeout=timeout)

        capture = os.path.join(work, 'mednafen')
        env = dict(os.environ)
        env['TMPDIR'] = work
        env['MEDNAFEN_NES_PAL'] = '1' if region == 'PAL' else '0'
        subprocess.run(
            ['bash', CAPTURE_SCRIPT, local, str(frames), capture],
            check=True, capture_output=True, env=env, timeout=timeout)

        mask = 'pal' if region == 'PAL' else 'full'
        comparison = subprocess.run(
            [sys.executable, COMPARE_SCRIPT, '--capture', capture,
             '--indices', idxseq, '--frames', str(frames), '--mask', mask],
            capture_output=True, text=True, timeout=timeout)
        if comparison.returncode != 0:
            raise RuntimeError((comparison.stderr or comparison.stdout)[:160])
        mean = parse_mean(comparison.stdout)
        if mean is None:
            raise RuntimeError('no mean: %s'
                               % (comparison.stdout or comparison.stderr)[:160])
        low = low_frames(comparison.stdout)
        result.update(
            status='ok',
            mednafen=mean,
            scored_frames=parse_scored(comparison.stdout),
            low_count=len(low),
            low_frames=low,
            band=accuracy_band(result['ares']),
            classification=classify(result['ares'], mean),
        )
    except (OSError, RuntimeError, ValueError,
            subprocess.SubprocessError, zipfile.BadZipFile) as error:
        result.update(status='error', error=str(error)[:200])
    finally:
        if keep:
            print('kept', work, file=sys.stderr)
        else:
            shutil.rmtree(work, ignore_errors=True)
    return result


def append_record(path, record):
    directory = os.path.dirname(path)
    if directory:
        os.makedirs(directory, exist_ok=True)
    with open(path, 'a', encoding='utf-8') as handle:
        handle.write(json.dumps(record) + '\n')


def load_targets(ledger_path):
    with open(ledger_path, encoding='utf-8') as handle:
        rows = [json.loads(line) for line in handle if line.strip()]
    return below_100_targets(rows)


def build_parser():
    parser = argparse.ArgumentParser(
        description=__doc__,
        formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('--out', default=DEFAULT_OUT,
                        help='output JSONL (default: %(default)s)')
    parser.add_argument('--limit', type=int, default=None,
                        help='maximum rows to run this invocation')
    parser.add_argument('--titles', default=None,
                        help='comma-separated case-insensitive title substrings')
    parser.add_argument('--rom-dir', default=DEFAULT_ROM_DIR,
                        help='directory of <title>.zip or <title>.nes')
    parser.add_argument('--ledger', default=build_shortfall.LEDGER,
                        help='ares ledger JSONL')
    parser.add_argument('--unko', default=DEFAULT_UNKO,
                        help='unko binary (default: %(default)s)')
    parser.add_argument('--frames', type=int, default=120,
                        help='frames to capture (default: %(default)s)')
    parser.add_argument('--work-dir', default=None,
                        help='parent for per-row scratch (default: system temp)')
    parser.add_argument('--timeout', type=float, default=900.0,
                        help='per-command timeout in seconds')
    parser.add_argument('--retry-errors', action='store_true',
                        help='re-run titles whose last output status is not ok')
    parser.add_argument('--keep', action='store_true',
                        help='keep per-row scratch directories')
    parser.add_argument('--dry-run', action='store_true',
                        help='print the pending selection and exit')
    return parser


def main(argv=None):
    args = build_parser().parse_args(argv)
    if args.limit is not None and args.limit < 0:
        print('mednafen_sweep: --limit must be non-negative', file=sys.stderr)
        return 2
    if args.frames <= 0:
        print('mednafen_sweep: --frames must be positive', file=sys.stderr)
        return 2

    try:
        targets = load_targets(args.ledger)
    except (OSError, ValueError) as error:
        print('mednafen_sweep: %s' % error, file=sys.stderr)
        return 2

    done = set()
    if os.path.exists(args.out):
        with open(args.out, encoding='utf-8') as handle:
            done = recorded_titles(handle, include_failed=not args.retry_errors)
    pending = select_rows(targets, done)

    filters = title_filter(args.titles)
    pending = [row for row in pending if matches(row['title'], filters)]
    if args.limit is not None:
        pending = pending[:args.limit]

    print('targets %d, done %d, pending %d'
          % (len(targets), len(done), len(pending)), flush=True)
    if not pending:
        return 0
    if args.dry_run:
        for row in pending:
            print('%8.4f  %-4s  %s'
                  % (build_shortfall.score(row), region_of(row), row['title']))
        return 0
    if not args.rom_dir:
        print('mednafen_sweep: --rom-dir (or $NES_ROM_DIR) is required to run',
              file=sys.stderr)
        return 2

    for index, row in enumerate(pending, 1):
        record = run_row(row, args.rom_dir, args.unko, args.frames,
                         args.work_dir, args.timeout, args.keep)
        append_record(args.out, record)
        mean = record.get('mednafen')
        shown = '%.4f' % mean if mean is not None else '-'
        print('%d/%d %-7s %-10s %s'
              % (index, len(pending), record['status'], shown, row['title']),
              flush=True)
    return 0


if __name__ == '__main__':
    sys.exit(main())
