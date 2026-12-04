#!/usr/bin/env python3
"""Compare engine index sequences against a mesen-capture.sh capture.

Usage:
  mesen_compare.py --mesen DIR --index ares=PATH [--index unko=PATH] ... \
      [--start 30] [--end 120] [--mask pal]

Each --index sequence is a frame.raw.idxseq from unko or ares: raw u16 LE NES
palette indices, 256x240 per frame, starting at frame 0.  The Mesen capture
directory holds frame.raw.idxseq plus trace.txt, whose lines name the absolute
Mesen frame of each captured frame.  Aligning is therefore by absolute PPU
frame, not by position in the file.

For each engine this prints the best per-pixel agreement over a shift range,
the fraction of frames that match exactly, and the sprite-offset test: among
pixels that differ at offset 0 on the chosen region mask, how many match when
the engine is sampled against Mesen two columns to the left (the engine drew the
pixel 2 px late) or two columns to the right (the engine drew it 2 px early).
"""

import argparse
import os
import re
import sys

WIDTH = 256
HEIGHT = 240
PIXELS = WIDTH * HEIGHT
PAL_MASK = [y * WIDTH + x for y in range(1, HEIGHT) for x in range(2, 254)]


def load_seq(path):
    with open(path, 'rb') as handle:
        data = handle.read()
    stride = PIXELS * 2
    if len(data) % stride:
        raise ValueError('%s is not a whole number of 256x240 u16 frames' % path)
    return [data[i * stride:(i + 1) * stride][0::2] for i in range(len(data) // stride)]


def load_mesen(directory):
    seq = load_seq(os.path.join(directory, 'frame.raw.idxseq'))
    frames = []
    trace = os.path.join(directory, 'trace.txt')
    with open(trace, encoding='ascii') as handle:
        for line in handle:
            match = re.match(r'frame (\d+) [0-9a-fA-F]+$', line.strip())
            if match:
                frames.append(int(match.group(1)))
    if len(frames) != len(seq):
        raise ValueError('%s: trace has %d frames, idxseq has %d'
                         % (directory, len(frames), len(seq)))
    return {frame: seq[i] for i, frame in enumerate(frames)}


def project(frame, mask):
    if mask is None:
        return frame
    return bytes(frame[i] for i in mask)


def agree(a, b):
    return sum(x == y for x, y in zip(a, b))


def offset_stats(engine_frames, mesen_frames, pairs, mask):
    diff = late = early = 0
    for eng, mes in pairs:
        for i in mask:
            if eng[i] == mes[i]:
                continue
            diff += 1
            x = i % WIDTH
            if x >= 2 and mes[i - 2] == eng[i]:
                late += 1
            if x + 2 < WIDTH and mes[i + 2] == eng[i]:
                early += 1
    return diff, late, early


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__,
                                     formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('--mesen', required=True, metavar='DIR',
                        help='mesen-capture.sh output directory')
    parser.add_argument('--index', action='append', default=[], metavar='NAME=PATH',
                        help='engine name and its frame.raw.idxseq (repeatable)')
    parser.add_argument('--start', type=int, default=30,
                        help='first engine frame to score (default 30)')
    parser.add_argument('--end', type=int, default=120,
                        help='one past the last engine frame to score (default 120)')
    parser.add_argument('--mask', choices=('pal', 'full'), default='pal',
                        help='scoring region: PAL_MASK or the whole frame')
    parser.add_argument('--shift-min', type=int, default=-6)
    parser.add_argument('--shift-max', type=int, default=6)
    args = parser.parse_args(argv)

    mask = PAL_MASK if args.mask == 'pal' else None
    mesen = load_mesen(args.mesen)
    print('mesen: %d frames, absolute %d..%d'
          % (len(mesen), min(mesen), max(mesen)))

    for item in args.index:
        if '=' not in item:
            parser.error('--index expects NAME=PATH, got %r' % item)
        name, path = item.split('=', 1)
        engine = load_seq(path)
        eng_proj = {f: project(engine[f], mask)
                    for f in range(args.start, min(args.end, len(engine)))}
        mes_proj = {f: project(frame, mask)
                    for f, frame in mesen.items()}

        best = None
        for shift in range(args.shift_min, args.shift_max + 1):
            pairs = [(f, f + shift) for f in eng_proj if (f + shift) in mes_proj]
            if not pairs:
                continue
            total = sum(agree(eng_proj[f], mes_proj[m]) for f, m in pairs)
            rate = total / (len(pairs) * (len(mask) if mask else PIXELS))
            if best is None or rate > best[0]:
                best = (rate, shift, pairs)
        if best is None:
            print('engine %s: no frames overlap the Mesen capture' % name)
            continue

        rate, shift, pairs = best
        zero = [(f, f) for f in eng_proj if f in mes_proj]
        zero_rate = (sum(agree(eng_proj[f], mes_proj[m]) for f, m in zero)
                     / (len(zero) * (len(mask) if mask else PIXELS))) if zero else float('nan')
        exact = sum(1 for f, m in pairs if agree(eng_proj[f], mes_proj[m]) ==
                    (len(mask) if mask else PIXELS))
        print('engine %s:' % name)
        print('  best_shift=%+d mean=%.6f%% paired=%d exact=%d/%d zero_shift=%.6f%%'
              % (shift, 100 * rate, len(pairs), exact, len(pairs), 100 * zero_rate))

        raw_pairs = [(engine[f], mesen[m]) for f, m in pairs]
        diff, late, early = offset_stats(engine, mesen, raw_pairs,
                                         mask if mask else range(PIXELS))
        if diff:
            print('  +2 diff=%d late(engine[x]==mesen[x-2])=%d (%.3f%%) '
                  'early(engine[x]==mesen[x+2])=%d (%.3f%%)'
                  % (diff, late, 100 * late / diff, early, 100 * early / diff))
        else:
            print('  +2 diff=0 (no differing pixels)')
    return 0


if __name__ == '__main__':
    sys.exit(main())
