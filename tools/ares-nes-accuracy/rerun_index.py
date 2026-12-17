#!/usr/bin/env python3
"""Re-measure NES games with the palette-index metric.

Compares Unko and ares at the PPU's native 9-bit colour indices (emphasis and
greyscale included) instead of their RGB palettes, so visually identical
frames no longer score near zero when the two emulators use different RGB
tables.

Usage:
    rerun_index.py A            # every A entry in docs/nes-accuracy-not-100.csv
    rerun_index.py A --all      # every A entry in the ares ledger
    rerun_index.py --titles "Akuma-kun" "Bayou Billy"
    rerun_index.py A --pal-sprite-aware   # PAL rows use the corrected score
    rerun_index.py --titles-file=rows.txt --pal-sprite-aware
    rerun_index.py --titles-file=rows.txt --max-shift 8

The --pal-sprite-aware mode is opt-in and affects PAL rows only.  Their
video_pct becomes the per-pixel correct percentage from
pal_sprite_aware_diff (a differing sprite pixel is re-checked two columns
right; a background pixel is compared in place).  uncorrected_video_pct
keeps the plain shifted-index score and sprite_aware marks the row, so the
provenance of every headline number is visible.  NTSC and DENDY rows take the
unchanged plain path.

The primary score is the mean per-pixel index agreement over frames 30..119,
using the best +/-8 frame alignment (the default was widened from 3 on
2026-12-05 after the shift-cap audit; see docs/plans/nes-below-100-triage.md).
--max-shift N overrides that search window. The 2026-12-05 shift-cap audit
that used --max-shift 8 wrote per-row evidence to
/var/home/Lordra/.cache/accuracy-evidence/shift-cap-audit-20261205.jsonl.
In the leading warm-up run, uniform frames whose colours differ between
engines are excluded from the score (see agreement). The final frame and the fraction of frames with byte-identical
index hashes are kept as diagnostics.

A secondary scroll-phase diagnostic (phase_metrics) is printed alongside the
primary score. It lets each scored frame take its own small spatial offset so a
content-identical frame with a vertical/horizontal phase difference can be told
apart from a genuinely wrong frame. It never feeds back into video_pct.
"""

import csv
import hashlib
import json
import os
import re
import shutil
import struct
import subprocess
import sys
import tempfile
import zipfile
from array import array
from datetime import date
from functools import lru_cache
from operator import eq

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
UNKO = os.path.join(ROOT, 'target/release/unko')
CAPTURE = os.path.join(ROOT, 'tools/snes-oracle/ares-capture.sh')
NES_DIR = os.environ.get(
    'UNKO_NES_DIR',
    '/var/home/Lordra/ai/refs/Minerva_Myrient/No-Intro/Nintendo - Nintendo Entertainment System (Headered)',
)
LEDGER = os.path.join(ROOT, 'compatibility/accuracy-ares.jsonl')
SHORTFALL = os.path.join(ROOT, 'docs/nes-accuracy-not-100.csv')
FRAMES = int(os.environ.get('UNKO_ACC_FRAMES', '120'))
# Snapshot the run date once so every row written by this process carries the
# same day even if the batch crosses midnight.
RUN_DATE = date.today().isoformat()
WIDTH, HEIGHT = 256, 240
PIXELS = WIDTH * HEIGHT
# ares' RP2C07 (PAL) raster only draws PPU x=2..253 and y=1..239; the rest of
# its canvas is the fixed black backdrop. Mask those columns/rows so the
# comparison covers the area both cores actually render.
PAL_MASK = [y * WIDTH + x for y in range(1, HEIGHT) for x in range(2, 254)]
BAD = re.compile(r'(\((?:Unl|Pirate|Beta|Bios|Aftermarket|Proto|Demo)[^)]*\)|\[(?:BIOS|Bios)\])', re.I)

# Every field that records a measurement. A failed run must not keep a value
# from an earlier run: a score we did not measure this time is not a result.
SCORE_FIELDS = (
    'video_pct', 'final_video_pct', 'frame_seq_pct', 'palette_pct',
    'steady_geometry_pct', 'geometry_pct', 'best_geometry_pct',
    'same_index_geometry_pct', 'best_shift', 'index_shift',
    'phase_pct', 'phase_dy', 'phase_dx', 'phase_shift_dy_iqr',
    'excluded_frames', 'scored_frames', 'phase_frames',
    'phase_frames_skipped',
)
# Legacy score fields are dropped before a fresh measurement is merged, as
# they always have been. They are also in SCORE_FIELDS so a failure nulls them.
LEGACY_SCORE_FIELDS = ('geometry_pct', 'best_geometry_pct', 'best_shift',
                       'steady_geometry_pct', 'palette_pct')


def strip_article(title):
    title = title.strip()
    for article in ('The ', 'A ', 'An '):
        if title.startswith(article):
            return title[len(article):]
    return title


def load_seq(path):
    data = array('H')
    with open(path, 'rb') as handle:
        data.frombytes(handle.read())
    return data


def is_uniform(frame, mask=None):
    """True when every included pixel in *frame* is the same palette index.

    With *mask* None the whole frame is included, matching the original
    behaviour. Otherwise only the masked pixels count, so a frame whose
    renderable area is blank is uniform even when ares' clipped border is not.
    """
    if mask is None:
        return len(frame) > 0 and frame.count(frame[0]) == len(frame)
    if not mask:
        return False
    first = frame[mask[0]]
    return all(frame[offset] == first for offset in mask)


def agreement(ours, ref, shift, start=30, end=FRAMES, mask=None, exclude_uniform=True):
    same = total = excluded = scored = 0
    available = len(ref) // PIXELS
    # Only the leading warm-up run can be excluded. Palette RAM is unspecified
    # at power-on, so a blank frame whose colour *differs* between engines has
    # no hardware-defined answer. Frames where both engines agree on the
    # uniform colour already score 100 and must stay in the denominator, and
    # once either engine renders content every later frame is real output.
    in_prefix = exclude_uniform
    for index in range(start, end):
        other = index + shift
        if not 0 <= other < available:
            continue
        x = ours[index * PIXELS:(index + 1) * PIXELS]
        y = ref[other * PIXELS:(other + 1) * PIXELS]
        if in_prefix:
            x_uniform, y_uniform = is_uniform(x, mask), is_uniform(y, mask)
            if not (x_uniform and y_uniform):
                in_prefix = False
            else:
                anchor = mask[0] if mask is not None else 0
                if x[anchor] != y[anchor]:
                    # Different uniform colours can only contribute zero
                    # matching pixels, so dropping them from numerator and
                    # denominator can only raise the score: the metric is
                    # monotonic.
                    excluded += 1
                    continue
        scored += 1
        if mask is None:
            same += sum(map(eq, x, y))
            total += PIXELS
        else:
            same += sum(1 for offset in mask if x[offset] == y[offset])
            total += len(mask)
    return same, total, excluded, scored


def index_metrics(ours, ref, mask=None, start=30, end=None, max_shift=8):
    if end is None:
        end = FRAMES
    best_rate, best_shift = -1.0, 0
    for shift in range(-max_shift, max_shift + 1):
        same, total, _, _ = agreement(ours, ref, shift, start, end, mask)
        if total and same / total > best_rate:
            best_rate, best_shift = same / total, shift
    same, total, excluded, scored = agreement(ours, ref, best_shift, start, end, mask)
    # Keep the final-frame diagnostic raw (no uniform-frame exclusion) so it
    # retains its historical meaning. If the chosen shift has no aligned final
    # frame, keep the old 0.0 result rather than turning it into n/a.
    final_same, final_total, _, _ = agreement(
        ours, ref, best_shift, end - 1, end, mask, exclude_uniform=False)
    return {
        # None means every frame in the scoring range was excluded; reporting
        # 100 here (or dividing by zero) would invent a result.
        'video_pct': round(same / total * 100, 4) if total else None,
        'final_video_pct': round(final_same / final_total * 100, 4) if final_total else 0.0,
        'index_shift': best_shift,
        'excluded_frames': excluded,
        'scored_frames': scored,
    }


PHASE_DX = range(-8, 9)
PHASE_DY = range(-16, 17)
PHASE_MIN_OVERLAP = 0.5
PHASE_MIN_GAIN_PP = 5.0

# One 16-bit lane per pixel, packed little-endian. Reading a row as a big
# integer and XORing shifted rows lets the whole row be compared in C, which
# keeps the full dx/dy search affordable in pure Python.
ALL_LANES = ((1 << (16 * WIDTH)) - 1) // 0xFFFF
LOW8_LANES = ALL_LANES * 0xFF


@lru_cache(maxsize=4096)
def _lane_range(lo, hi):
    if lo > hi:
        return 0
    return ((1 << (16 * (hi + 1))) - (1 << (16 * lo))) // 0xFFFF


def _row_int(frame, y):
    row = frame[y * WIDTH:(y + 1) * WIDTH]
    return int.from_bytes(row.tobytes(), 'little')


def _frame_rows(frame):
    return [_row_int(frame, y) for y in range(HEIGHT)]


def _included_lanes(mask):
    """One bit per included lane for every row."""
    if mask is None:
        return [ALL_LANES] * HEIGHT
    included = [0] * HEIGHT
    for offset in mask:
        y, x = divmod(offset, WIDTH)
        included[y] |= 1 << (16 * x)
    return included


def _collapse8(value):
    value |= value >> 1
    value |= value >> 2
    value |= value >> 4
    return value & ALL_LANES


def _nonzero_lanes(xor):
    """Bit0 set per 16-bit lane that is non-zero."""
    low = _collapse8(xor & LOW8_LANES)
    high = _collapse8((xor >> 8) & LOW8_LANES)
    return low | high


def _offset_agreement(ours_rows, ref_rows, included, dx, dy, total_pixels):
    """Matches and overlap for ``ours[y, x]`` vs ``ref[y + dy, x + dx]``.

    Returns ``None`` when the overlap is under half of the compared area.
    """
    lo_y = max(0, -dy)
    hi_y = min(HEIGHT, HEIGHT - dy)
    lo_x = max(0, -dx)
    hi_x = min(WIDTH, WIDTH - dx)
    lane_range = _lane_range(lo_x, hi_x - 1)
    diff = total = 0
    shift = 16 * abs(dx)
    for y in range(lo_y, hi_y):
        lanes = included[y] & lane_range
        if not lanes:
            continue
        total += lanes.bit_count()
        row = ref_rows[y + dy]
        row = row >> shift if dx >= 0 else row << shift
        diff += (_nonzero_lanes(ours_rows[y] ^ row) & lanes).bit_count()
    if total < total_pixels * PHASE_MIN_OVERLAP:
        return None
    return total - diff, total


def _median(values):
    if not values:
        return 0
    ordered = sorted(values)
    middle = len(ordered) // 2
    if len(ordered) % 2:
        return float(ordered[middle])
    return (ordered[middle - 1] + ordered[middle]) / 2


def _percentile(ordered, fraction):
    """Linear-interpolation percentile over an already sorted list."""
    if not ordered:
        return 0.0
    if len(ordered) == 1:
        return float(ordered[0])
    position = fraction * (len(ordered) - 1)
    lower = int(position)
    upper = min(lower + 1, len(ordered) - 1)
    weight = position - lower
    return ordered[lower] * (1 - weight) + ordered[upper] * weight


def phase_metrics(ours, ref, shift, mask=None, start=30, end=None):
    """Scroll-phase diagnostic: per-frame spatial agreement.

    Frames are first aligned with the primary metric's global frame *shift*,
    then each scored frame may take its own small integer spatial offset
    (``dx in -8..=8``, ``dy in -16..=16``) within the overlapping region. This
    reports "same content, N pixels of scroll phase" separately from the
    primary score.

    Anti-inflation rules, all enforced here:
    - the same PAL *mask* as the primary metric;
    - frames where either side is uniform are ignored;
    - a non-zero offset is only accepted when it improves the frame by at
      least ``PHASE_MIN_GAIN_PP`` percentage points over offset (0, 0);
    - candidates whose overlap falls under half the compared area are ignored.
    """
    if end is None:
        end = FRAMES
    included = _included_lanes(mask)
    total_pixels = PIXELS if mask is None else len(mask)
    available = len(ref) // PIXELS
    same = total = scored = skipped = 0
    dy_values, dx_values = [], []
    for index in range(start, end):
        other = index + shift
        if not 0 <= other < available:
            continue
        x = ours[index * PIXELS:(index + 1) * PIXELS]
        y = ref[other * PIXELS:(other + 1) * PIXELS]
        if is_uniform(x, mask) or is_uniform(y, mask):
            continue
        ours_rows = _frame_rows(x)
        ref_rows = _frame_rows(y)
        # Base agreement at the frame's own (0, 0) offset.
        base = _offset_agreement(ours_rows, ref_rows, included, 0, 0, total_pixels)
        if base is None:
            skipped += 1
            continue
        base_same, base_total = base
        base_pct = base_same / base_total
        best_off = (0, 0)
        best_same, best_total, best_pct = base_same, base_total, base_pct
        for dy in PHASE_DY:
            for dx in PHASE_DX:
                result = _offset_agreement(
                    ours_rows, ref_rows, included, dx, dy, total_pixels)
                if result is None:
                    continue
                cand_same, cand_total = result
                cand_pct = cand_same / cand_total
                if cand_pct > best_pct:
                    best_off = (dx, dy)
                    best_same, best_total, best_pct = cand_same, cand_total, cand_pct
        if best_off != (0, 0) and (best_pct - base_pct) * 100 >= PHASE_MIN_GAIN_PP:
            chosen_same, chosen_total, chosen = best_same, best_total, best_off
        else:
            chosen_same, chosen_total, chosen = base_same, base_total, (0, 0)
        scored += 1
        same += chosen_same
        total += chosen_total
        dx_values.append(chosen[0])
        dy_values.append(chosen[1])
    ordered_dy = sorted(dy_values)
    iqr = _percentile(ordered_dy, 0.75) - _percentile(ordered_dy, 0.25)
    return {
        'phase_pct': round(same / total * 100, 4) if total else None,
        'phase_dy': round(_median(dy_values), 2),
        'phase_dx': round(_median(dx_values), 2),
        'phase_shift_dy_iqr': round(iqr, 2),
        'phase_frames': scored,
        'phase_frames_skipped': skipped,
    }


def parse_trace(path):
    frames = []
    for line in open(path):
        parts = line.split()
        if parts and parts[0] == 'frame':
            frames.append(tuple(int(value, 16) for value in parts[2:5]))
    return frames


def frame_sequence_pct(ours_trace, ref_trace, shift):
    ours = parse_trace(ours_trace)
    ref = parse_trace(ref_trace)
    count = min(len(ours), len(ref))
    if count <= 30:
        return 0.0
    matches = sum(
        1
        for index in range(30, count)
        if 0 <= index + shift < len(ref) and ours[index][2] == ref[index + shift][2]
    )
    return round(matches / (count - 30) * 100, 4)


def mapper_of(data):
    if len(data) < 16 or data[:4] != b'NES\x1a':
        return None
    mapper = (data[6] >> 4) | (data[7] & 0xF0)
    if data[7] & 0x08:
        mapper |= (data[8] & 0x0F) << 8
    return mapper


def detect_region(data):
    if len(data) < 16 or data[:4] != b'NES\x1a':
        return 'NTSC'
    if data[7] & 0x08:  # NES 2.0
        timing = data[12] & 0x03
        if timing == 1:
            return 'PAL'
        if timing == 3:
            return 'DENDY'
        return 'NTSC'
    return 'PAL' if data[9] & 0x01 else 'NTSC'


def build_record(base, metrics):
    """Merge *metrics* into *base*, never keeping a score from a failed run.

    On a non-``ok`` status every score-bearing field is written as ``None`` so
    a failed measurement cannot inherit a value from an earlier run, and the
    error text is kept. Metadata (``title``, ``sha256``, ``frames``,
    ``tested``, ``status``) is preserved. On ``ok`` a stale ``error`` from an
    earlier failed capture is removed, since an ok row has no failure to
    describe.
    """
    record = dict(base)
    for key in LEGACY_SCORE_FIELDS:
        record.pop(key, None)
    record.update(metrics)
    if record.get('status') != 'ok':
        for key in SCORE_FIELDS:
            record[key] = None
        # The sprite-aware fields are opt-in provenance, not scores.  Null the
        # PAL-only corrected score when it is present, and drop the markers so
        # a failed run cannot claim a correction it did not measure.  Don't add
        # either key to rows that never had them: NTSC/DENDY shapes stay put.
        if 'uncorrected_video_pct' in record:
            record['uncorrected_video_pct'] = None
        record.pop('sprite_aware', None)
        record.pop('sprite_aware_oam', None)
    else:
        record.pop('error', None)
    return record


def merge_sprite_aware(metrics, region, aggregate, oam_fallback=None):
    """Replace a PAL row's video_pct with the sprite-aware corrected score.

    metrics is the dict from index_metrics, region the row's video standard,
    and aggregate the frame aggregation from
    pal_sprite_aware_diff.measure_frame_pairs.  Only a PAL row is touched;
    NTSC and DENDY rows are returned unchanged and gain no keys, so re-running
    them with the mode on cannot alter their ledger line.

    The plain score is preserved as uncorrected_video_pct and sprite_aware
    records that the headline number is corrected.  When no OAM could be
    obtained for any steady frame the corrected score falls back to the
    uncorrected one and sprite_aware_oam says so: a title whose $4014
    transfer cannot be sampled still scores instead of erroring.
    """
    if region != 'PAL':
        return metrics
    total = aggregate.get('total') or 0
    if not total:
        return metrics
    corrected = round(aggregate['corrected_matches'] / total * 100, 4)
    metrics['uncorrected_video_pct'] = metrics['video_pct']
    metrics['video_pct'] = corrected
    metrics['sprite_aware'] = True
    if oam_fallback:
        metrics['sprite_aware_oam'] = oam_fallback
    if aggregate.get('oam_unavailable_frames') == aggregate.get('frames'):
        metrics['sprite_aware_oam'] = 'unavailable'
    return metrics


def sprite_aware_aggregate(title, rom, region, ours, ref, metrics, tmp):
    """Capture OAM and aggregate the sprite-aware comparison for one title.

    The comparator is imported lazily: it imports pal_artefact_scan, which
    imports this module, so a top-level import would be circular.  Returns
    (aggregate, oam_fallback); oam_fallback is the caveat string when the
    frame-boundary fallback was used, otherwise None.
    """
    import pal_sprite_aware_diff as aware
    from types import SimpleNamespace

    args = SimpleNamespace(
        tmp=tmp,
        cache=os.environ.get('UNKO_PAL_SCAN_CACHE', aware.DEFAULT_CACHE),
        capture_timeout=float(os.environ.get('UNKO_PAL_CAPTURE_TIMEOUT', '240')),
        oam_jobs=int(os.environ.get('UNKO_PAL_OAM_JOBS', '2')),
        frames=FRAMES,
        steady_start=aware.STEADY_START,
        sprite_height=0,
        top_pairs=6,
    )
    ref_frames = len(ref) // PIXELS
    frame_shift = metrics['index_shift']
    frames = aware.needed_frames(
        aware.STEADY_START, FRAMES, frame_shift, ref_frames)
    if not frames:
        return None, None
    root = aware.cache_root(args.cache, title)
    os.makedirs(root, exist_ok=True)
    modes = aware.ensure_frame_states(root, rom, region, FRAMES, args)
    oam_by_frame, _ = aware.ensure_oam(root, rom, region, frames, args)
    fallback = None
    if all(ares is None and unko is None
           for ares, unko in oam_by_frame.values()):
        resolved, _ = aware.ensure_frame_fallback(
            root, rom, region, frames, args)
        if any(value is not None
               for pair in resolved.values() for value in pair):
            oam_by_frame = resolved
            fallback = ('unko frame-boundary OAM; the title issues no $4014 '
                        'DMA, so the dma_done point is not available')
    aggregate = aware.measure_frame_pairs(
        ours, ref, frame_shift, ref_frames, PAL_MASK,
        aware.STEADY_START, FRAMES, modes, oam_by_frame)
    return aggregate, fallback


def oracle_env(region):
    """Environment for the ares capture; the machine name selects the region.

    ares-capture.sh reads only ``ARES_SYSTEM``; ares then derives the video
    standard from the ROM header for the Famicom machine, so PAL and NTSC need
    no override and stay on ``Famicom``. Dendy cannot be expressed by the
    header the way the oracle loads it, so it needs the dedicated ``Dendy``
    machine instead. ``ARES_REGION`` is never read by the capture script and
    must not be set.
    """
    return {
        'ARES_SYSTEM': 'Dendy' if region == 'DENDY' else 'Famicom',
        'ARES_AUDIO_RATE': '44100',
    }


def process(title, rom, sha, region, tmp, sprite_aware=False, max_shift=8):
    ours_seq = os.path.join(tmp, 'ours.idxseq')
    ours_trace = os.path.join(tmp, 'ours.trace')
    trace_cmd = [UNKO, 'trace', rom, '--frames', str(FRAMES), '--out', ours_trace,
                 '--indices-seq', ours_seq, '--no-state']
    # The ledger's region is what the oracle is told to use; give unko the same
    # timing override so the two runs are not scored across video standards.
    if region in ('PAL', 'DENDY'):
        trace_cmd += ['--region', region.lower()]
    subprocess.run(trace_cmd, check=True, capture_output=True)
    ref_dir = os.path.join(tmp, 'ares')
    shutil.rmtree(ref_dir, ignore_errors=True)
    env = os.environ.copy()
    env.update(oracle_env(region))
    env['TMPDIR'] = tmp
    subprocess.run([CAPTURE, rom, str(FRAMES), ref_dir], check=True,
                   capture_output=True, env=env)
    ours = load_seq(ours_seq)
    ref = load_seq(os.path.join(ref_dir, 'frame.raw.idxseq'))
    expected = FRAMES * PIXELS
    if len(ours) != expected or len(ref) != expected:
        raise RuntimeError(
            f'index sequences are incomplete ({len(ours)} / {len(ref)} of {expected})'
        )
    metrics = index_metrics(
        ours, ref, PAL_MASK if region == 'PAL' else None, max_shift=max_shift)
    if sprite_aware and region == 'PAL':
        aggregate, fallback = sprite_aware_aggregate(
            title, rom, region, ours, ref, metrics, tmp)
        if aggregate is not None:
            merge_sprite_aware(metrics, region, aggregate, fallback)
    # Diagnostic only: computed after (and never folded into) video_pct.
    metrics.update(phase_metrics(
        ours, ref, metrics['index_shift'], PAL_MASK if region == 'PAL' else None))
    last = ref[(FRAMES - 1) * PIXELS:FRAMES * PIXELS]
    ours_last = ours[(FRAMES - 1) * PIXELS:FRAMES * PIXELS]
    if len(set(last)) == 1 and len(set(ours_last)) > 1:
        metrics.update({
            'status': 'error',
            'error': 'ares capture is a uniform blank frame (board unsupported by the oracle)',
        })
    if region != 'PAL':
        # PAL hashes still contain ares' clipped border pixels, so the strict
        # frame-sequence diagnostic is only meaningful for NTSC.
        metrics['frame_seq_pct'] = frame_sequence_pct(
            ours_trace, os.path.join(ref_dir, 'trace.txt'), metrics['index_shift']
        )
    metrics.setdefault('status', 'ok')
    metrics.update({'tested': RUN_DATE, 'metric': 'nes-index'})
    if region != 'NTSC':
        metrics['region'] = region
    return metrics


def target_titles(letter, all_games, explicit, mappers=None, zero=False):
    ledger = [json.loads(line) for line in open(LEDGER)]
    # An explicit file matches whole titles exactly, unlike --titles, whose
    # substring match is convenient for a single search but would pull in
    # similarly named rows when it carries a whole backlog.
    titles_file = next((arg.split('=', 1)[1] for arg in sys.argv[1:]
                        if arg.startswith('--titles-file=')), None)
    if titles_file:
        by_title = {entry['title']: entry for entry in ledger}
        with open(titles_file) as handle:
            wanted = [line.strip() for line in handle if line.strip()]
        return [title for title in wanted if title in by_title]
    if '--index' in sys.argv[1:]:
        return [entry['title'] for entry in ledger
                if entry.get('metric') == 'nes-index' and not BAD.search(entry['title'])]
    if '--errors' in sys.argv[1:]:
        return [entry['title'] for entry in ledger
                if entry.get('metric') == 'nes-index'
                and entry.get('status') == 'error'
                and not BAD.search(entry['title'])]
    if zero:
        return [entry['title'] for entry in ledger
                if entry.get('metric') == 'nes-index'
                and entry.get('status') == 'ok'
                and entry.get('video_pct') == 0.0]
    if mappers:
        wanted = []
        for entry in ledger:
            if entry.get('system') != 'nes' or BAD.search(entry['title']):
                continue
            path = os.path.join(NES_DIR, entry['title'] + '.zip')
            if not os.path.exists(path):
                continue
            try:
                with zipfile.ZipFile(path) as archive:
                    member = [name for name in archive.namelist()
                              if name.lower().endswith(('.nes', '.unh'))][0]
                    header = archive.read(member)[:16]
            except Exception:
                continue
            if mapper_of(header) in mappers:
                wanted.append(entry['title'])
        return wanted
    if explicit:
        return [entry['title'] for entry in ledger if any(x.lower() in entry['title'].lower() for x in explicit)]
    if all_games:
        return [entry['title'] for entry in ledger
                if (entry.get('system') == 'nes' and not BAD.search(entry['title'])
                    and strip_article(entry['title'])[:1].upper() == letter.upper())]
    rows = list(csv.DictReader(open(SHORTFALL)))
    return [row['title'] for row in rows
            if not BAD.search(row['title'])
            and strip_article(row['title'])[:1].upper() == letter.upper()]


def _fmt_offset(value):
    if value is None:
        return 'n/a'
    if float(value).is_integer():
        return f"{int(value):+d}"
    return f"{value:+.2f}"


def _fmt_iqr(value):
    if value is None:
        return 'n/a'
    if float(value).is_integer():
        return f"{int(value)}"
    return f"{value:.2f}"


DEFAULT_MAX_SHIFT = 8


def parse_max_shift(argv):
    """Return (max_shift, argv without the --max-shift option).

    Both --max-shift N and --max-shift=N are accepted. The default is the
    +/-8 window adopted on 2026-12-05; pass --max-shift to override it.
    """
    max_shift = DEFAULT_MAX_SHIFT
    rest = []
    index = 0
    while index < len(argv):
        arg = argv[index]
        if arg == '--max-shift':
            if index + 1 >= len(argv):
                raise SystemExit('--max-shift requires an integer')
            value = argv[index + 1]
            index += 2
        elif arg.startswith('--max-shift='):
            value = arg.split('=', 1)[1]
            index += 1
        else:
            rest.append(arg)
            index += 1
            continue
        try:
            max_shift = int(value)
        except ValueError:
            raise SystemExit(f'--max-shift must be an integer, got {value!r}')
        if max_shift < 0:
            raise SystemExit('--max-shift must be non-negative')
    return max_shift, rest


def main():
    max_shift, argv = parse_max_shift(sys.argv[1:])
    args = [arg for arg in argv if not arg.startswith('--')]
    flags = {arg for arg in argv if arg.startswith('--')}
    explicit = None if args and len(args[0]) == 1 else args
    letter = args[0] if args and len(args[0]) == 1 else ''
    mapper_flag = next((arg for arg in argv if arg.startswith('--mappers=')), None)
    mappers = None
    if mapper_flag:
        mappers = {int(value, 0) for value in mapper_flag.split('=', 1)[1].split(',') if value}
    titles = target_titles(letter, '--all' in flags, explicit, mappers, '--zero' in flags)

    sprite_aware = '--pal-sprite-aware' in flags
    rows = [json.loads(line) for line in open(LEDGER)]
    by_sha = {row.get('sha256'): row for row in rows}
    tmp = tempfile.mkdtemp(prefix='rerun-', dir=os.environ.get('UNKO_ACC_TMP', '/tmp/opencode'))

    for title in sorted(titles):
        path = os.path.join(NES_DIR, title + '.zip')
        if not os.path.exists(path):
            print('MISSING', title, flush=True)
            continue
        try:
            with zipfile.ZipFile(path) as archive:
                member = [name for name in archive.namelist()
                          if name.lower().endswith(('.nes', '.unh'))][0]
                data = archive.read(member)
            rom = os.path.join(tmp, 'game.nes')
            open(rom, 'wb').write(data)
            sha = hashlib.sha256(data).hexdigest()
            record = by_sha.get(sha)
            region = detect_region(data)
            if record and record.get('region') in ('PAL', 'DENDY'):
                region = record['region']
            metrics = process(title, rom, sha, region, tmp,
                               sprite_aware=sprite_aware, max_shift=max_shift)
            targets = [row for row in rows if row.get('sha256') == sha]
            if not targets:
                record = {'system': 'nes', 'format': 'Headered', 'title': title,
                          'oracle': 'ares', 'frames': FRAMES, 'sha256': sha}
                rows.append(record)
                by_sha[sha] = record
                targets = [record]
            for record in targets:
                merged = build_record(record, metrics)
                record.clear()
                record.update(merged)
            steady = ('    n/a' if metrics['video_pct'] is None
                      else f"{metrics['video_pct']:8.3f}")
            final = ('    n/a' if metrics['final_video_pct'] is None
                     else f"{metrics['final_video_pct']:8.3f}")
            phase = ('    n/a' if metrics.get('phase_pct') is None
                     else f"{metrics['phase_pct']:8.2f}")
            print(f"{steady} steady {final} final "
                  f"{metrics.get('frame_seq_pct', 0):7.2f} seq "
                  f"shift {metrics['index_shift']:+d} "
                  f"skip {metrics['excluded_frames']:3d} "
                  f"phase {phase} "
                  f"dy {_fmt_offset(metrics.get('phase_dy'))} "
                  f"dx {_fmt_offset(metrics.get('phase_dx'))} "
                  f"iqr {_fmt_iqr(metrics.get('phase_shift_dy_iqr'))}  {title}",
                  flush=True)
        except Exception as error:  # noqa: BLE001 - report and continue the batch
            print('ERROR', title, str(error)[:200], flush=True)
        with open(LEDGER, 'w') as handle:
            for row in rows:
                handle.write(json.dumps(row, ensure_ascii=False) + '\n')
    shutil.rmtree(tmp, ignore_errors=True)


if __name__ == '__main__':
    # Run as a script, register this module under its importable name so the
    # lazily imported comparator (and pal_artefact_scan) share one copy of the
    # constants instead of re-executing this file as a second module.
    sys.modules.setdefault('rerun_index', sys.modules[__name__])
    main()
