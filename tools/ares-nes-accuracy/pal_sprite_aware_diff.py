#!/usr/bin/env python3
"""Score NES titles against ares with a per-pixel PAL sprite correction.

ares' ``renderPixel()`` returns before advancing the sprite X counter when
``!pixelVisible(x)``, and the RP2C07 (PAL) raster starts at
``visibleLeft = 2``.  Every sprite pixel therefore appears two columns later
in ares while background pixels are unaffected.  A whole-frame shift cannot
represent that: it fixes the sprites and breaks the background (or the other
way round), which is why the PAL rows of the primary index metric plateau just
below 100 (95 of 154 rows are >=95% explained by +2 - see
``pal_artefact_scan.py``).

This tool measures the difference that remains after correcting each pixel by
the rule the artefact actually follows: a pixel that differs at offset 0 and
falls inside a visible sprite rectangle is re-checked against ares two columns
to the right; every other pixel is compared at the same column.  A pixel that
already agrees is left alone: sprite rectangles also cover transparent and
occluded pixels, and rewriting an agreeing background pixel as if it were a
sprite would invent a difference that the artefact does not cause.

Sprite rectangles come from primary OAM.  For each steady frame ``n`` (the
ares frame index) the tool samples ares with
``ARES_PPU_DUMP_POINT=dma_done`` / ``ARES_PPU_DUMP_FRAME=n`` and unko with
``UNKO_PPU_DUMP_POINT=dma_done`` / ``UNKO_PPU_DUMP_FRAME=n+1`` - the
documented one-frame label offset between the two counters at the same
intra-frame transfer (see ``tools/ares-nes-accuracy/ares-probes/README.md``).
Both OAMs are used.  ares' rectangle is shifted +2 to where it actually
renders the sprite; unko's stays at its OAM X.  The union is the sprite mask.

Sprite height is not a property of the sprite attribute: PPUCTRL bit 5 makes
*every* sprite 8x16, and the OAM tile bit 0 then selects the pattern table.
The tool therefore reads PPUCTRL from the per-frame state record that
``rerun_index``'s oracle already exposes (``--frame-state`` on unko,
``ARES_FRAME_STATE`` on ares) and falls back to 8x8 when that record is not
available.  ``--sprite-height`` overrides the detection for a diagnostic run.

What is reported per title:

``uncorrected_pct``
    agreement with ares at offset 0, identical to the primary index metric's
    steady-frame score.
``corrected_pct``
    agreement after the per-pixel sprite correction.  A row near 100 is the
    oracle artefact; a row that stays materially below 100 has a real
    difference left over.
``residual_pixels``
    pixels that still differ after correction.  ``residual_rows``,
    ``residual_cols`` and ``top_residual_pairs`` localise them by row band,
    column band and the most common ``(unko index, ares index)`` colour pairs.

Usage:
    pal_sprite_aware_diff.py --titles "DuckTales (Europe)" --out /tmp/pal.jsonl
    pal_sprite_aware_diff.py --titles-file rows.txt --jobs 4 --oam-jobs 4
    pal_sprite_aware_diff.py --titles "Castelian (Europe)" --sprite-height 8

Sequences and OAM dumps are cached in ``--cache`` (default
``$UNKO_PAL_SCAN_CACHE`` or ``/tmp/opencode/pal-artefact-cache``, shared with
``pal_artefact_scan.py``).  ``--out`` is JSON Lines, one row per title.  This
is a read-only diagnostic: it writes neither the ledger nor ``docs/``.
"""

import argparse
import collections
import concurrent.futures
import json
import os
import shutil
import subprocess
import tempfile
from datetime import date

import pal_artefact_scan as scan
from rerun_index import (
    CAPTURE, FRAMES, HEIGHT, NES_DIR, PAL_MASK, PIXELS, UNKO, WIDTH,
    _frame_rows, _included_lanes, _lane_range, _nonzero_lanes,
    detect_region, is_uniform, load_seq, oracle_env,
)

# PPU dump layout shared by ares and unko: 8 KiB CHR, 2 KiB CIRAM, 256 B OAM.
OAM_OFFSET = 8192 + 2048
OAM_SIZE = 256
PPU_DUMP_SIZE = OAM_OFFSET + OAM_SIZE
# Canonical per-frame state record (see System::start_frame_state_dump).
FRAME_STATE_LEN = 2112
FRAME_STATE_CTRL = 2088
FRAME_STATE_MASK = 2089

STEADY_START = scan.STEADY_START
DEFAULT_CACHE = scan.DEFAULT_CACHE
RUN_DATE = date.today().isoformat()
SPRITE_8 = 8
SPRITE_16 = 16
NOT_CACHED = object()


def _pct(part, whole):
    """Percentage rounded like the ledger, or None when there is no divisor."""
    return round(part / whole * 100, 4) if whole else None


def sprite_rects(oam, sprite_height=SPRITE_8, x_shift=0):
    """Yield the visible sprite rectangles in OAM order.

    Each rectangle is ``(x0, y0, x1, y1)`` with the right and bottom edges
    exclusive, clipped to the 256x240 frame.  OAM's Y byte is one scanline
    above the sprite's first visible row, so a sprite at ``Y`` covers rows
    ``Y+1 .. Y+sprite_height-1``; ``Y == 0xFF`` and a sprite whose first row
    is below the frame are invisible.  ``x_shift`` moves the rectangle to the
    right; the tool uses +2 for ares because that is where its PAL renderer
    actually draws the sprite.
    """
    for index in range(64):
        base = index * 4
        y, _tile, _attr, x = oam[base:base + 4]
        if y == 0xFF:
            continue
        top = y + 1
        bottom = top + sprite_height
        if bottom <= 0 or top >= HEIGHT:
            continue
        left = x + x_shift
        right = left + 8
        left, right = max(0, left), min(WIDTH, right)
        top, bottom = max(0, top), min(HEIGHT, bottom)
        if left < right and top < bottom:
            yield (left, top, right, bottom)


def build_sprite_rows(sources):
    """Build one 16-bit lane mask per row from sprite rectangle sources.

    ``sources`` is an iterable of ``(oam_bytes, sprite_height, sprite_enabled,
    x_shift)``.  A disabled source contributes nothing.  Lane *x* of a row is
    bit ``16*x``, matching the packing ``rerun_index`` uses.
    """
    rows = [0] * HEIGHT
    for oam, sprite_height, enabled, x_shift in sources:
        if not enabled:
            continue
        for left, top, right, bottom in sprite_rects(oam, sprite_height, x_shift):
            lanes = _lane_range(left, right - 1)
            for y in range(top, bottom):
                rows[y] |= lanes
    return rows


def _iter_lane_columns(bits):
    """Yield the column of every set lane bit (bit *16*x)."""
    while bits:
        low = bits & -bits
        yield (low.bit_length() - 1) // 16
        bits ^= low


def compare_frame(ours_frame, ref_frame, sprite_rows, region_mask=None):
    """Compare one pair of frames with the per-pixel sprite correction.

    ``sprite_rows`` is the row-lane mask from :func:`build_sprite_rows` for
    this frame pair.  ``region_mask`` is a list of pixel offsets to score
    (``PAL_MASK`` for PAL) or None for the whole frame.

    A background pixel is compared at offset 0.  A sprite pixel that differs
    at 0 is re-checked at +2; one that already agrees is left as a match.
    A sprite pixel whose +2 column falls past the right edge cannot be
    corrected and stays a residual, matching the out-of-range rule in
    ``pal_artefact_scan.measure_offsets``.
    """
    included = _included_lanes(region_mask)
    ours_rows = _frame_rows(ours_frame)
    ref_rows = _frame_rows(ref_frame)
    valid2 = _lane_range(0, WIDTH - 3)
    total = 0
    uncorrected_matches = 0
    corrected_matches = 0
    residual = 0
    row_min = row_max = None
    col_min = col_max = None
    pairs = collections.Counter()
    for y in range(HEIGHT):
        lanes = included[y]
        if not lanes:
            continue
        sprites = sprite_rows[y] & lanes
        background = lanes & ~sprites
        ours = ours_rows[y]
        ref = ref_rows[y]
        equal0 = ~_nonzero_lanes(ours ^ ref)
        equal2 = (valid2 & ~_nonzero_lanes(ours ^ (ref >> 32))) if sprites else 0
        total += lanes.bit_count()
        uncorrected_matches += (equal0 & lanes).bit_count()
        # A sprite pixel that already agrees at 0 is not rewritten: the
        # rectangle also covers transparent/occluded pixels that are really
        # background.  Only a differing sprite pixel is re-checked at +2.
        corrected_matches += (background & equal0).bit_count()
        corrected_matches += (sprites & (equal0 | equal2)).bit_count()
        residual_bits = (background & ~equal0) | (sprites & ~equal0 & ~equal2)
        count = residual_bits.bit_count()
        if not count:
            continue
        residual += count
        if row_min is None:
            row_min = y
        row_max = y
        for x in _iter_lane_columns(residual_bits):
            if col_min is None or x < col_min:
                col_min = x
            if col_max is None or x > col_max:
                col_max = x
            sprite = bool((sprites >> (16 * x)) & 1)
            ref_x = x + 2 if sprite else x
            ref_value = ref_frame[y * WIDTH + ref_x] if ref_x < WIDTH else None
            pair = (ours_frame[y * WIDTH + x], ref_value)
            pairs[pair] += 1
    return {
        'total': total,
        'uncorrected_matches': uncorrected_matches,
        'corrected_matches': corrected_matches,
        'residual': residual,
        'residual_rows': None if row_min is None else [row_min, row_max],
        'residual_cols': None if col_min is None else [col_min, col_max],
        'pairs': pairs,
    }


def masked_pixel_count(sprite_rows):
    """Number of lanes the sprite mask covers (one frame)."""
    return sum(_nonzero_lanes(row).bit_count() for row in sprite_rows)


def read_oam(path):
    """Return the 256 OAM bytes of a PPU dump, or None if it is absent/short."""
    try:
        with open(path, 'rb') as handle:
            data = handle.read()
    except OSError:
        return None
    if len(data) < PPU_DUMP_SIZE:
        return None
    return data[OAM_OFFSET:OAM_OFFSET + OAM_SIZE]


def read_frame_modes(path, frames):
    """Read per-frame PPUCTRL/PPUMASK from a canonical frame-state file.

    Returns a list of ``{'sprite16': bool, 'sprites': bool}`` or None when the
    file is missing/malformed/short.  ``frames`` is the number of steady-frame
    records the caller expects; a short file is treated as unavailable rather
    than half-read.
    """
    if not path or not os.path.isfile(path):
        return None
    size = os.path.getsize(path)
    if size < frames * FRAME_STATE_LEN:
        return None
    modes = []
    with open(path, 'rb') as handle:
        for _ in range(frames):
            record = handle.read(FRAME_STATE_LEN)
            if record[:4] != b'FST1':
                return None
            ctrl = record[FRAME_STATE_CTRL]
            mask = record[FRAME_STATE_MASK]
            modes.append({
                'sprite16': bool(ctrl & 0x20),
                'sprites': bool(mask & 0x10),
            })
    return modes


def frame_mode(modes, index, override_height=None):
    """Return ``(sprite_height, sprites_enabled)`` for one frame index."""
    mode = None
    if modes is not None and 0 <= index < len(modes):
        mode = modes[index]
    height = override_height
    if height is None:
        height = SPRITE_16 if (mode and mode['sprite16']) else SPRITE_8
    enabled = bool(mode['sprites']) if mode is not None else True
    return height, enabled


def cache_root(cache_dir, title):
    return os.path.join(cache_dir, scan.slug(title))


def oam_path(root, engine, frame, point='dma_done'):
    suffix = '' if point == 'dma_done' else f'.{point}'
    return os.path.join(root, 'oam', engine, f'{frame:03d}{suffix}.oam')


def frame_state_path(root, engine):
    return os.path.join(root, f'frame-state-{engine}.bin')


def read_cached_oam(root, engine, frame, point='dma_done'):
    """Return cached OAM bytes, None for a cached no-DMA frame, or NOT_CACHED."""
    path = oam_path(root, engine, frame, point)
    if os.path.isfile(path):
        try:
            with open(path, 'rb') as handle:
                data = handle.read()
        except OSError:
            return NOT_CACHED
        return data if len(data) == OAM_SIZE else NOT_CACHED
    if os.path.isfile(path + '.missing'):
        return None
    return NOT_CACHED


def write_cached_oam(root, engine, frame, oam, point='dma_done'):
    path = oam_path(root, engine, frame, point)
    os.makedirs(os.path.dirname(path), exist_ok=True)
    if oam is None:
        open(path + '.missing', 'wb').close()
        return
    tmp = path + '.tmp'
    with open(tmp, 'wb') as handle:
        handle.write(oam)
    os.replace(tmp, path)
    try:
        os.unlink(path + '.missing')
    except OSError:
        pass


def capture_ares_oam(rom, region, frame, workdir, timeout):
    """Capture ares' OAM at the DMA completion inside frame *frame*."""
    dump = os.path.join(workdir, 'ares.bin')
    outdir = os.path.join(workdir, 'ares-out')
    env = os.environ.copy()
    env.update(oracle_env(region))
    env['TMPDIR'] = workdir
    env['ARES_PPU_DUMP'] = dump
    env['ARES_PPU_DUMP_POINT'] = 'dma_done'
    env['ARES_PPU_DUMP_FRAME'] = str(frame)
    subprocess.run([CAPTURE, rom, str(frame + 1), outdir], check=True,
                   capture_output=True, env=env, timeout=timeout)
    return read_oam(dump)


def capture_unko_oam(rom, region, frame, workdir, timeout,
                     point='dma_done'):
    """Capture unko's OAM for the transfer at ares frame *frame*.

    The unko completed-frame counter is one ahead at the same intra-frame
    transfer, so ares frame *frame* is unko dump label *frame+1*.  Reaching
    that label needs one more completed frame than the label itself.

    ``point='frame'`` is the fallback for a title that never issues ``$4014``:
    it samples the completed-frame boundary instead of a DMA completion.  That
    is not a matched intra-frame point, so its row is marked as a fallback.
    """
    dump = os.path.join(workdir, 'unko.bin')
    trace = os.path.join(workdir, 'unko.trace')
    env = os.environ.copy()
    env['UNKO_PPU_DUMP'] = dump
    env['UNKO_PPU_DUMP_POINT'] = point
    env['UNKO_PPU_DUMP_FRAME'] = str(frame + 1)
    command = [os.environ.get('UNKO_BIN') or UNKO, 'trace', rom,
               '--frames', str(frame + 2), '--out', trace, '--no-state']
    if region in ('PAL', 'DENDY'):
        command += ['--region', region.lower()]
    subprocess.run(command, check=True, capture_output=True, env=env,
                   timeout=timeout)
    return read_oam(dump)


def capture_engine_oam(engine, rom, region, frame, args,
                       point='dma_done'):
    workdir = tempfile.mkdtemp(prefix=f'pal-oam-{engine}-', dir=args.tmp)
    try:
        if engine == 'ares':
            return capture_ares_oam(rom, region, frame, workdir,
                                    args.capture_timeout)
        return capture_unko_oam(rom, region, frame, workdir,
                                args.capture_timeout, point)
    finally:
        shutil.rmtree(workdir, ignore_errors=True)


def ensure_frame_states(root, rom, region, frames, args):
    """Capture/extract per-frame PPUCTRL for both engines.

    Returns ``{engine: modes_or_None}``.  A missing file is not fatal: the
    scorer falls back to 8x8, and the row records that the detection was not
    available.
    """
    os.makedirs(root, exist_ok=True)
    result = {}
    for engine in ('ares', 'unko'):
        path = frame_state_path(root, engine)
        modes = read_frame_modes(path, frames)
        result[engine] = modes
        if modes is not None:
            continue
        workdir = tempfile.mkdtemp(prefix=f'pal-fs-{engine}-', dir=args.tmp)
        try:
            target = os.path.join(workdir, 'states.bin')
            if engine == 'ares':
                outdir = os.path.join(workdir, 'out')
                env = os.environ.copy()
                env.update(oracle_env(region))
                env['TMPDIR'] = workdir
                env['ARES_FRAME_STATE'] = target
                subprocess.run([CAPTURE, rom, str(frames), outdir],
                               check=True, capture_output=True, env=env,
                               timeout=args.capture_timeout)
            else:
                trace = os.path.join(workdir, 'trace.txt')
                command = [os.environ.get('UNKO_BIN') or UNKO, 'trace', rom,
                           '--frames', str(frames), '--out', trace,
                           '--no-state', '--frame-state', target]
                if region in ('PAL', 'DENDY'):
                    command += ['--region', region.lower()]
                subprocess.run(command, check=True, capture_output=True,
                               timeout=args.capture_timeout)
            modes = read_frame_modes(target, frames)
            if modes is not None:
                tmp = path + '.tmp'
                shutil.copyfile(target, tmp)
                os.replace(tmp, path)
            result[engine] = modes
        except (OSError, subprocess.SubprocessError):
            result[engine] = None
        finally:
            shutil.rmtree(workdir, ignore_errors=True)
    return result


def needed_frames(start, end, frame_shift, ref_frames):
    """The ares frame indices paired with the scored unko frames."""
    frames = []
    for index in range(start, end):
        other = index + frame_shift
        if 0 <= other < ref_frames:
            frames.append(other)
    return sorted(set(frames))


def ensure_oam(root, rom, region, frames, args):
    """Capture every needed OAM dump, then resolve fallbacks in order.

    Returns ``(oam_by_frame, stats)`` where ``oam_by_frame[frame]`` is
    ``(ares_oam, unko_oam)`` (either may be None) and ``stats`` counts
    cache/capture/fallback outcomes.
    """
    stats = {'captured': 0, 'cached': 0, 'missing': 0, 'failed': 0,
             'fallback': 0}
    pending = []
    for frame in frames:
        for engine in ('ares', 'unko'):
            cached = read_cached_oam(root, engine, frame)
            if cached is NOT_CACHED:
                pending.append((engine, frame))
            else:
                stats['cached'] += 1
    if pending:
        with concurrent.futures.ThreadPoolExecutor(
                max_workers=args.oam_jobs) as pool:
            futures = {
                pool.submit(capture_engine_oam, engine, rom, region, frame,
                            args): (engine, frame)
                for engine, frame in pending
            }
            for future in concurrent.futures.as_completed(futures):
                engine, frame = futures[future]
                try:
                    oam = future.result()
                except (OSError, subprocess.SubprocessError) as error:
                    stats['failed'] += 1
                    stats.setdefault('errors', []).append(
                        f'{engine} frame {frame}: {str(error)[:160]}')
                    continue
                write_cached_oam(root, engine, frame, oam)
                if oam is None:
                    stats['missing'] += 1
                else:
                    stats['captured'] += 1
    resolved = {}
    last = {'ares': None, 'unko': None}
    for frame in frames:
        pair = {}
        for engine in ('ares', 'unko'):
            value = read_cached_oam(root, engine, frame)
            if value is NOT_CACHED:
                value = None
            pair[engine] = value
        # No DMA in this frame means OAM did not change: carry the previous
        # transfer forward.  If ares has no dump but unko does, use unko's
        # OAM for the missing side (and count it).
        for engine in ('ares', 'unko'):
            if pair[engine] is None:
                other = 'unko' if engine == 'ares' else 'ares'
                if pair[other] is not None:
                    pair[engine] = pair[other]
                    stats['fallback'] += 1
                elif last[engine] is not None:
                    pair[engine] = last[engine]
                    stats['fallback'] += 1
        for engine in ('ares', 'unko'):
            if pair[engine] is not None:
                last[engine] = pair[engine]
        resolved[frame] = (pair['ares'], pair['unko'])
    return resolved, stats


def ensure_frame_fallback(root, rom, region, frames, args):
    """Fallback OAM for a title that never issues ``$4014``.

    The matched ``dma_done`` point cannot sample OAM when the game writes
    ``$2004`` directly.  This captures unko's completed-frame boundary state
    and returns it for both mask sources; the caller records the caveat.  It
    is deliberately a per-title fallback, not the normal path.
    """
    stats = {'captured': 0, 'cached': 0, 'missing': 0, 'failed': 0,
             'point': 'frame'}
    pending = []
    for frame in frames:
        cached = read_cached_oam(root, 'unko', frame, point='frame')
        if cached is NOT_CACHED:
            pending.append(frame)
        else:
            stats['cached'] += 1
    if pending:
        with concurrent.futures.ThreadPoolExecutor(
                max_workers=args.oam_jobs) as pool:
            futures = {
                pool.submit(capture_engine_oam, 'unko', rom, region, frame,
                            args, 'frame'): frame
                for frame in pending
            }
            for future in concurrent.futures.as_completed(futures):
                frame = futures[future]
                try:
                    oam = future.result()
                except (OSError, subprocess.SubprocessError):
                    stats['failed'] += 1
                    continue
                write_cached_oam(root, 'unko', frame, oam, point='frame')
                if oam is None:
                    stats['missing'] += 1
                else:
                    stats['captured'] += 1
    resolved = {}
    last = None
    for frame in frames:
        value = read_cached_oam(root, 'unko', frame, point='frame')
        if value is NOT_CACHED or value is None:
            value = last
        if value is not None:
            last = value
        resolved[frame] = (value, value)
    return resolved, stats


def measure_frame_pairs(ours, ref, frame_shift, ref_frames, mask,
                        steady_start, end, modes, oam_by_frame,
                        override=None):
    """Aggregate the per-pixel sprite-aware comparison over steady frames.

    Pure: no captures and no subprocesses.  ``ours`` and ``ref`` are flat u16
    index sequences, ``modes`` is the per-frame PPUCTRL/MASK list (or None),
    and ``oam_by_frame`` maps an ares frame index to ``(ares_oam, unko_oam)``.

    A frame with no OAM from either engine is compared with an empty sprite
    mask, so it still contributes its background (uncorrected) agreement
    instead of being dropped; ``oam_unavailable_frames`` counts those frames
    so the caller can decide whether that is acceptable.  Raises only when
    there is no steady frame to compare at all.
    """
    aggregate = {
        'frames': 0,
        'total': 0,
        'uncorrected_matches': 0,
        'corrected_matches': 0,
        'residual': 0,
        'sprite_pixels': 0,
        'sprite16_frames': 0,
        'oam_unavailable_frames': 0,
        'pairs': collections.Counter(),
        'rows': None,
        'cols': None,
    }
    in_prefix = True
    excluded = 0
    for index in range(steady_start, end):
        other = index + frame_shift
        if not 0 <= other < ref_frames:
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
        ares_oam, unko_oam = oam_by_frame.get(other, (None, None))
        if ares_oam is None and unko_oam is None:
            aggregate['oam_unavailable_frames'] += 1
        ares_height, ares_enabled = frame_mode(
            modes.get('ares') if modes else None, other, override)
        unko_height, unko_enabled = frame_mode(
            modes.get('unko') if modes else None, other + 1, override)
        sources = []
        if ares_oam is not None:
            sources.append((ares_oam, ares_height, ares_enabled, 2))
        if unko_oam is not None:
            sources.append((unko_oam, unko_height, unko_enabled, 0))
        sprite_rows = build_sprite_rows(sources)
        result = compare_frame(ours_frame, ref_frame, sprite_rows, mask)
        aggregate['frames'] += 1
        aggregate['total'] += result['total']
        aggregate['uncorrected_matches'] += result['uncorrected_matches']
        aggregate['corrected_matches'] += result['corrected_matches']
        aggregate['residual'] += result['residual']
        aggregate['sprite_pixels'] += masked_pixel_count(sprite_rows)
        if ares_height == SPRITE_16 or unko_height == SPRITE_16:
            aggregate['sprite16_frames'] += 1
        aggregate['pairs'].update(result['pairs'])
        for key, value in (('rows', result['residual_rows']),
                           ('cols', result['residual_cols'])):
            if value is None:
                continue
            current = aggregate[key]
            if current is None:
                aggregate[key] = list(value)
            else:
                current[0] = min(current[0], value[0])
                current[1] = max(current[1], value[1])
    if not aggregate['frames']:
        raise RuntimeError('no steady frames to compare')
    aggregate['excluded_frames'] = excluded
    return aggregate


def read_titles_file(path):
    with open(path) as handle:
        return [line.strip() for line in handle if line.strip()]


def collect_titles(args):
    """Titles from --titles/--titles-file, or the PAL backlog by default."""
    titles = []
    if args.titles:
        titles.extend(args.titles)
    if args.titles_file:
        titles.extend(read_titles_file(args.titles_file))
    if not titles:
        titles = scan.backlog_titles()
    ordered, seen = [], set()
    for title in titles:
        if title not in seen:
            seen.add(title)
            ordered.append(title)
    if args.limit is not None:
        ordered = ordered[:max(args.limit, 0)]
    return ordered


def scan_title(title, args, by_title, by_sha):
    """Measure one title and return its JSON row."""
    row = {'system': 'nes', 'title': title, 'tool': 'pal_sprite_aware_diff',
           'tested': RUN_DATE, 'frames': args.frames}
    path = os.path.join(NES_DIR, title + '.zip')
    if not os.path.exists(path):
        row.update({'status': 'missing', 'error': f'ROM not found: {path}'})
        return row
    workdir = tempfile.mkdtemp(prefix='pal-sprite-', dir=args.tmp)
    try:
        rom, sha = scan.extract_rom(path, workdir)
        record = by_title.get(title) or by_sha.get(sha) or {}
        with open(rom, 'rb') as handle:
            region = detect_region(handle.read(16))
        if record.get('region') in ('PAL', 'DENDY'):
            region = record['region']
        frame_shift = (args.frame_shift if args.frame_shift is not None
                       else record.get('index_shift') or 0)
        row.update({'sha256': sha, 'region': region,
                    'frame_shift': frame_shift})
        ours_path, ref_path, source = scan.obtain_sequences(
            title, rom, region, args.frames, args.cache)
        ours = load_seq(ours_path)
        ref = load_seq(ref_path)
        expected = args.frames * PIXELS
        if len(ours) * 2 < expected or len(ref) * 2 < expected:
            raise RuntimeError(
                f'incomplete index sequence ({len(ours)} / {len(ref)} '
                f'frames worth, need {args.frames})')
        row['sequence_source'] = source
        ref_frames = len(ref) // PIXELS
        frames = needed_frames(args.steady_start, args.frames, frame_shift,
                               ref_frames)
        if not frames:
            raise RuntimeError('no frame pair is inside both sequences')
        root = cache_root(args.cache, title)
        modes = ensure_frame_states(root, rom, region, args.frames, args)
        oam_by_frame, oam_stats = ensure_oam(root, rom, region, frames, args)
        oam_fallback = None
        if all(ares is None and unko is None
               for ares, unko in oam_by_frame.values()):
            fallback, fallback_stats = ensure_frame_fallback(
                root, rom, region, frames, args)
            if any(value is not None
                   for pair in fallback.values() for value in pair):
                oam_by_frame = fallback
                oam_fallback = ('unko frame-boundary OAM; the title issues '
                                'no $4014 DMA, so the dma_done point is not '
                                'available')
                oam_stats = fallback_stats
        row['frame_state'] = {
            engine: ('ok' if value is not None else 'unavailable')
            for engine, value in modes.items()
        }
        row['oam_capture'] = oam_stats
        if oam_fallback:
            row['oam_fallback'] = oam_fallback
        override = args.sprite_height if args.sprite_height in (8, 16) else None
        mask = PAL_MASK if region == 'PAL' else None
        aggregate = measure_frame_pairs(
            ours, ref, frame_shift, ref_frames, mask,
            args.steady_start, args.frames, modes, oam_by_frame, override)
        if aggregate['oam_unavailable_frames'] == aggregate['frames']:
            raise RuntimeError(
                'OAM could not be obtained at the dma_done point for any '
                'steady frame (no $4014 transfer?)')
        row.update({
            'scored_frames': aggregate['frames'],
            'excluded_frames': aggregate['excluded_frames'],
            'compared_pixels': aggregate['total'],
            'uncorrected_pct': _pct(aggregate['uncorrected_matches'],
                                    aggregate['total']),
            'diff_pixels': aggregate['total'] - aggregate['uncorrected_matches'],
            'corrected_pct': _pct(aggregate['corrected_matches'],
                                  aggregate['total']),
            'residual_pixels': aggregate['residual'],
            'residual_rows': aggregate['rows'],
            'residual_cols': aggregate['cols'],
            'sprite_pixels': aggregate['sprite_pixels'],
            'sprite16_frames': aggregate['sprite16_frames'],
            'oam_unavailable_frames': aggregate['oam_unavailable_frames'],
            'top_residual_pairs': [
                [list(pair), count]
                for pair, count in aggregate['pairs'].most_common(
                    args.top_pairs)
            ],
            'status': 'ok',
        })
        return row
    except Exception as error:  # noqa: BLE001 - one bad title must not stop a batch
        row.update({'status': 'error', 'error': str(error)[:300]})
        return row
    finally:
        shutil.rmtree(workdir, ignore_errors=True)


def format_pair(pair):
    """Compact rendering of a residual colour pair."""
    ours, ref = pair
    ref_text = 'n/a' if ref is None else f'{ref:02X}'
    return f'{ours:02X}/{ref_text}'


def print_header():
    print(f"{'title':<48} {'region':<4} {'uncorr':>8} {'corr':>8} "
          f"{'resid':>8} {'rows':>9} {'cols':>9}  top pair", flush=True)


def print_row(row):
    if row.get('status') != 'ok':
        print(f"{row['title'][:48]:<48} {'-':<4} "
              f"{'':>8} {'':>8} {'':>8} {'':>9} {'':>9}  "
              f"{row.get('status')}: {row.get('error', '')[:50]}", flush=True)
        return
    rows = row.get('residual_rows') or ['', '']
    cols = row.get('residual_cols') or ['', '']
    top = row.get('top_residual_pairs') or []
    pair = (f"{format_pair(top[0][0])} x{top[0][1]}" if top else '-')
    print(f"{row['title'][:48]:<48} {row['region']:<4} "
          f"{row['uncorrected_pct']:8.3f} {row['corrected_pct']:8.3f} "
          f"{row['residual_pixels']:8d} "
          f"{str(rows[0]) + '-' + str(rows[1]):>9} "
          f"{str(cols[0]) + '-' + str(cols[1]):>9}  {pair}", flush=True)


def parse_args(argv=None):
    parser = argparse.ArgumentParser(
        description='Score titles against ares with a per-pixel PAL sprite '
                    'correction (sprite pixels at +2, background at 0).')
    parser.add_argument('--titles', nargs='+',
                        help='titles to scan (default: PAL backlog)')
    parser.add_argument('--titles-file',
                        help='one title per line, in scan order')
    parser.add_argument('--limit', type=int,
                        help='scan at most N titles (smoke runs)')
    parser.add_argument('--out', help='write one JSON row per title to this path')
    parser.add_argument('--jobs', type=int, default=1,
                        help='titles scanned in parallel (default 1)')
    parser.add_argument('--oam-jobs', type=int, default=2,
                        help='per-title OAM captures in parallel (default 2)')
    parser.add_argument('--cache', default=DEFAULT_CACHE,
                        help=f'sequence/OAM cache (default {DEFAULT_CACHE})')
    parser.add_argument('--frames', type=int, default=FRAMES,
                        help=f'frames to capture (default {FRAMES})')
    parser.add_argument('--steady-start', type=int, default=STEADY_START,
                        help=f'first steady frame (default {STEADY_START})')
    parser.add_argument('--frame-shift', type=int, default=None,
                        help='override the ledger index_shift used for frame pairing')
    parser.add_argument('--sprite-height', type=int, default=0,
                        choices=(0, 8, 16),
                        help='force 8 or 16; 0 (default) reads PPUCTRL per frame')
    parser.add_argument('--top-pairs', type=int, default=6,
                        help='residual colour pairs to report (default 6)')
    parser.add_argument('--capture-timeout', type=float, default=240.0,
                        help='seconds per ares/unko capture (default 240)')
    parser.add_argument('--tmp', default=os.environ.get(
                        'UNKO_ACC_TMP', '/tmp/opencode'),
                        help='parent for per-title temporary directories')
    args = parser.parse_args(argv)
    if args.jobs < 1:
        parser.error('--jobs must be at least 1')
    if args.oam_jobs < 1:
        parser.error('--oam-jobs must be at least 1')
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
    by_title, by_sha = scan.read_ledger()
    print(f'scanning {len(titles)} title(s), {args.jobs} title worker(s), '
          f'{args.oam_jobs} OAM worker(s), frames '
          f'{args.steady_start}..{args.frames - 1}', flush=True)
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
                scan.checkpoint(args.out, completed)
    if args.out:
        scan.checkpoint(args.out, completed)
        print(f'wrote {len(completed)} row(s) to {args.out}', flush=True)
    return 1 if failed else 0


if __name__ == '__main__':
    raise SystemExit(main())