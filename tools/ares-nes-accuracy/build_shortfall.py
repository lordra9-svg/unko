#!/usr/bin/env python3
"""Rebuild the NES below-100 list from the ares ledger."""

import csv
import json
import os
import re
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
LEDGER = os.path.join(ROOT, 'compatibility/accuracy-ares.jsonl')
OUT_MD = os.path.join(ROOT, 'docs/nes-accuracy-not-100.md')
OUT_CSV = os.path.join(ROOT, 'docs/nes-accuracy-not-100.csv')
# Campaign policy: unlicensed/pirate/beta/bios/aftermarket/prototype dumps are
# not part of the walk-through.
IGNORED = re.compile(r'(\((?:Unl|Pirate|Beta|Bios|Aftermarket|Proto|Demo)[^)]*\)|\[(?:BIOS|Bios)\])', re.I)


def arbitration_verdict(record):
    """Return the recorded PAL three-oracle verdict, if any."""
    arbitration = record.get('arbitration')
    if isinstance(arbitration, dict):
        return arbitration.get('verdict')
    return None


# Engines whose unko-vs-engine agreement is recorded on an arbitration object.
# Nestopia joined the four original renderers on 2026-12-07; its capture writes
# the same native 9-bit index as unko and ares, so it is a like-for-like oracle.
ARBITRATION_ENGINES = ('ares', 'mesen', 'fceux', 'mednafen', 'nestopia')
# A row is only reclassified when at least this many engines are at or above
# the same 99.9 bar used by the ares-outlier rule. 'unko-wins' alone is not
# enough: it must be backed by two independent agreeing renderers.
UNKO_WINS_CONFIRMATIONS = 2


def unko_wins_reclassified(record):
    """True when an 'unko-wins' row has two engines agreeing with unko at >= 99.9."""
    if arbitration_verdict(record) != 'unko-wins':
        return False
    arbitration = record.get('arbitration')
    if not isinstance(arbitration, dict):
        return False
    confirmed = 0
    for engine in ARBITRATION_ENGINES:
        value = arbitration.get(engine)
        if isinstance(value, (int, float)) and not isinstance(value, bool) and value >= 99.9:
            confirmed += 1
    return confirmed >= UNKO_WINS_CONFIRMATIONS


def score_source(record):
    """Say where the effective score came from, for the report header."""
    if arbitration_verdict(record) == 'ares-outlier':
        return 'arbitration:ares-outlier'
    if unko_wins_reclassified(record):
        return 'arbitration:unko-wins'
    return 'ares'


def score(record):
    # Two documented arbitration outcomes get an explicit effective 100.0
    # rather than their ares value; video_pct itself is left untouched.
    #  * ares-outlier: a PAL row double-confirmed by Mesen and FCEUX at >= 99.9
    #    with ares as the lone outlier.
    #  * unko-wins: a row where at least two of the recorded unko-vs-engine
    #    values (ares, mesen, fceux, mednafen, nestopia) are >= 99.9, so unko
    #    is backed by two independent renderers. A split with one agreeing
    #    engine stays below 100.
    # Rows marked oracle-failure or unresolved, still-split/split rows, and
    # rows without arbitration keep the ares score.
    if arbitration_verdict(record) == 'ares-outlier':
        return 100.0
    if unko_wins_reclassified(record):
        return 100.0
    if record.get('metric') == 'nes-index':
        return record.get('video_pct')
    if record.get('steady_geometry_pct') is not None:
        return record.get('steady_geometry_pct')
    if record.get('video_pct') is not None:
        return record.get('video_pct')
    return record.get('best_geometry_pct')


def dedupe_by_content(rows):
    """Count each distinct ROM content (sha256) once.

    Re-release SKUs that share a SHA-256 are byte-identical here, so counting
    each row overstates both the backlog and the measured total. Collapse a
    group to one representative: prefer a policy-eligible (non-ignored) row,
    and among those keep the lowest score so a failure can never be hidden.

    Rows without a sha256 are kept individually rather than dropped. Returns
    (representatives, collapsed, warnings); warnings holds the groups whose
    scores disagreed, which are still collapsed to the lowest.
    """
    by_sha = {}
    contents = []
    warnings = []
    for row in rows:
        sha = row.get('sha256')
        if not sha:
            contents.append(row)
            continue
        by_sha.setdefault(sha, []).append(row)
    collapsed = 0
    for sha, group in by_sha.items():
        collapsed += len(group) - 1
        group_scores = sorted({score(row) for row in group})
        eligible = [row for row in group if not IGNORED.search(row['title'])]
        candidates = eligible or group
        representative = min(candidates, key=score)
        if len(group_scores) > 1:
            warnings.append((sha, group))
            titles = ', '.join(row['title'] for row in group)
            print(f"warning: sha256 {sha} has disagreeing scores {group_scores} "
                  f"for {titles}; using {score(representative):.2f} "
                  f"({representative['title']})", file=sys.stderr)
        contents.append(representative)
    return contents, collapsed, warnings


def main():
    rows = [json.loads(line) for line in open(LEDGER)]
    measured = [row for row in rows if row.get('status') == 'ok']
    # A status-ok record without a score (e.g. every frame was excluded) is not
    # below 100 and not an oracle error, but it must not silently leave the
    # backlog either. Surface it as an unmeasured row.
    unscored = []
    for row in measured:
        if score(row) is None:
            record = dict(row)
            record['status'] = 'unmeasured'
            record['error'] = record.get('error') or 'no scored frames (all frames excluded)'
            unscored.append(record)
    errors = [row for row in rows if row.get('status') != 'ok'] + unscored
    below_all = [row for row in measured if score(row) is not None and score(row) < 100]
    ignored = [row for row in below_all if IGNORED.search(row['title'])]
    errors_all = [row for row in errors if not IGNORED.search(row['title'])]
    ignored_errors = [row for row in errors if IGNORED.search(row['title'])]
    errors = errors_all
    # Count each distinct ROM content once. The dedup applies to the measured,
    # scored, policy-eligible set so the below list and the measured total use
    # the same population (and therefore the same metric).
    measured_eligible = [
        row for row in measured
        if score(row) is not None and not IGNORED.search(row['title'])
    ]
    contents, collapsed, _ = dedupe_by_content(measured_eligible)
    below = [row for row in contents if score(row) < 100]
    below.sort(key=lambda row: (score(row), row['title']))
    errors.sort(key=lambda row: row['title'])
    # How many measured rows now carry the PAL arbitration marker. This is the
    # population the report must call out; the dedup above may collapse a
    # marked row into an unmarked re-release of the same SHA-256.
    reclassified = [
        row for row in measured
        if arbitration_verdict(row) == 'ares-outlier'
    ]
    # Rows the unko-wins rule moves: two independent engines agree with unko
    # at >= 99.9 even though ares does not. Counted separately so the header
    # explains both arbitration outcomes rather than only ares-outlier.
    unko_wins = [
        row for row in measured
        if unko_wins_reclassified(row)
    ]

    with open(OUT_CSV, 'w', newline='') as handle:
        writer = csv.writer(handle)
        writer.writerow([
            'title', 'status', 'accuracy_pct', 'metric', 'steady_geometry_pct',
            'video_pct', 'final_video_pct', 'frame_seq_pct', 'palette_pct',
            'best_geometry_pct', 'same_index_geometry_pct', 'frames', 'error', 'sha256',
        ])
        for row in below + errors:
            index_metric = row.get('metric') == 'nes-index'
            metric = ('index' if index_metric else
                      ('steady geometry' if row.get('steady_geometry_pct') is not None
                       else 'final-frame pixel'))
            writer.writerow([
                row.get('title', ''), row.get('status', ''),
                score(row) if score(row) is not None else '', metric,
                row.get('steady_geometry_pct', ''), row.get('video_pct', ''),
                row.get('final_video_pct', ''), row.get('frame_seq_pct', ''),
                row.get('palette_pct', ''), row.get('best_geometry_pct', ''),
                row.get('geometry_pct', ''), row.get('frames', ''),
                row.get('error', ''), row.get('sha256', ''),
            ])

    buckets = [('0-50%', 0, 50), ('50-90%', 50, 90), ('90-99%', 90, 99), ('99-100%', 99, 100)]
    index_measured = [row for row in contents if row.get('metric') == 'nes-index']
    lines = [
        '# NES games not at 100% accuracy (ares primary)',
        '',
        'Generated from `compatibility/accuracy-ares.jsonl` - **ares** primary, 120 frames. RustyNES remains secondary.',
        '',
        '**Metric:** newly re-run letters use the NES palette-index agreement over frames 30+ (`video_pct`), with the best alignment searched over ±8 frames; records not yet revisited keep their historical steady-geometry or final-frame value.',
        '',
        '**ares-outlier (PAL, 2026-12-05):** one of the two reclassification rules. A PAL row is reclassified when Unko agrees with **both** Mesen and FCEUX at >= 99.9% while ares disagrees. Such a row gets an explicit effective score of 100.0 (`score_source=arbitration:ares-outlier`) and leaves the below-100 list; `video_pct` is unchanged. Rows marked `oracle-failure` or `unresolved` keep their ares score and stay below 100. '
        f'This rule reclassified **{len(reclassified)}** measured rows.',
        '',
        '**unko-wins (2026-12-05, fifth engine 2026-12-07):** the second rule. A row is reclassified when its `arbitration.verdict` is `unko-wins` and at least **two** of the five recorded unko-vs-engine values (`ares`, `mesen`, `fceux`, `mednafen`, `nestopia`) are >= 99.9%. Any two count, and `ares` is one of the five: Super Spike V\'Ball qualifies on ares + Mesen, while the rows confirmed by Mesen + Mednafen do not involve ares. Such a row gets an explicit effective score of 100.0 (`score_source=arbitration:unko-wins`); `video_pct` is unchanged. A row with only one agreeing engine stays below 100. '
        f'This rule reclassified **{len(unko_wins)}** measured rows (20 on 2026-12-05, 7 with the Nestopia fifth oracle on 2026-12-07). '
        'Together the two rules account for '
        f'**{len(reclassified) + len(unko_wins)}** of the measured rows; ares remains the primary oracle for every row that no rule reclassifies.',
        '',
        '**Counting:** each distinct ROM content (identified by its SHA-256) is counted once. '
        'Re-release SKUs that share a SHA-256 are collapsed to their lowest-scoring representative, '
        'so a failure can never be hidden. Today '
        f'{len(measured_eligible):,} policy-eligible measured rows collapse to '
        f'{len(contents):,} unique contents ({collapsed:,} duplicate re-releases).',
        '',
        f'- NES archives: **{len(rows)}**',
        f'- Measured rows (policy-eligible): **{len(measured_eligible)}**',
        f'- Unique measured contents (SHA-256): **{len(contents)}**',
        f'- Duplicate re-releases collapsed: **{collapsed}**',
        f'- Reclassified by ares-outlier arbitration: **{len(reclassified)}**',
        f'- Reclassified by unko-wins arbitration: **{len(unko_wins)}**',
        f'- Measured contents with the palette-index metric: **{len(index_measured)}**',
        f'- Below 100% by the relevant ares metric (unique contents): **{len(below)}**',
        f'- Ignored tagged dump rows below 100%: **{len(ignored)}**',
        f'- No measurement / oracle error: **{len(errors)}**',
        f'- Ignored tagged dumps with errors: **{len(ignored_errors)}**',
        f'- Total needing attention: **{len(below) + len(errors)}**',
        '',
        '| Band | Games |',
        '|---|---:|',
    ]
    for label, low, high in buckets:
        count = sum(1 for row in below if low <= score(row) < high)
        lines.append(f'| {label} | {count} |')
    lines += [
        '',
        'Full list: [`nes-accuracy-not-100.csv`](nes-accuracy-not-100.csv)',
        '',
        '## Worst 50 measured games',
        '',
        '| Accuracy | Metric | Game |',
        '|---:|---|---|',
    ]
    for row in below[:50]:
        if row.get('metric') == 'nes-index':
            metric = 'index'
        elif row.get('steady_geometry_pct') is not None:
            metric = 'steady'
        elif row.get('region') == 'PAL':
            metric = 'PAL frame'
        else:
            metric = 'frame'
        lines.append(f"| {score(row):.2f}% | {metric} | {row['title'].replace('|', '\\|')} |")
    lines += ['', '## No measurement / oracle errors', '', '| Game | Error |', '|---|---|']
    for row in errors[:50]:
        lines.append(f"| {row['title'].replace('|', '\\|')} | {(row.get('error') or '').replace('|', '\\|')[:180]} |")
    if len(errors) > 50:
        lines.append(f'| ... | {len(errors) - 50} more in the CSV |')
    lines.append('')
    open(OUT_MD, 'w').write('\n'.join(lines) + '\n')
    print(f'below {len(below)} errors {len(errors)} measured {len(contents)} index {len(index_measured)}')


if __name__ == '__main__':
    main()
