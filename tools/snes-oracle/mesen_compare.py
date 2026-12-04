#!/usr/bin/env python3
"""Compare engine index sequences against an oracle capture directory.

Usage:
  mesen_compare.py --mesen DIR --index ares=PATH [--index unko=PATH] ... \
      [--start 30] [--end 120] [--mask pal]

Each --index sequence is a frame.raw.idxseq from unko or ares: raw u16 LE NES
palette indices, 256x240 per frame, starting at frame 0.  The capture directory
holds trace.txt, whose lines name the absolute emulator frame of each captured
frame, so aligning is by frame number, not by position in the file.

The capture directory normally holds frame.raw.idxseq (Mesen, FCEUX): one NES
palette byte per pixel, 256x240.  With --reference-format rgb it holds
frame.raw.rgbseq instead: three bytes per pixel, 256xHEIGHT with only the rows
the emulator renders.  Mednafen records 256x224 for NTSC (screen rows 8..231)
and 256x240 for PAL; --reference-top (or the capture's info.txt screen_top=)
says where row 0 starts.  Engines are compared in RGB, mapping their palette
indices through --engine-palette.  That mode treats colours the oracle's palette
maps to the same RGB as equal, which is the only honest comparison when the
oracle's index itself is unobservable (Mednafen has ten blacks and two whites).

For each engine this prints the best per-pixel agreement over a shift range,
the fraction of frames that match exactly, and the sprite-offset test: among
pixels that differ at offset 0 on the chosen region mask, how many match when
the engine is sampled against the oracle two columns to the left (the engine
drew the pixel 2 px late) or two columns to the right (2 px early).
"""

import argparse
import os
import re
import sys

WIDTH = 256
HEIGHT = 240
PIXELS = WIDTH * HEIGHT
PAL_MASK = [(y, x) for y in range(1, HEIGHT) for x in range(2, 254)]


def load_seq(path):
    with open(path, 'rb') as handle:
        data = handle.read()
    stride = PIXELS * 2
    if len(data) % stride:
        raise ValueError('%s is not a whole number of 256x240 u16 frames' % path)
    return [data[i * stride:(i + 1) * stride][0::2] for i in range(len(data) // stride)]


def load_palette(path):
    """value -> (r, g, b) from a 64-row "value R G B" table."""
    table = {}
    with open(path, encoding='ascii') as handle:
        for line in handle:
            line = line.strip()
            if not line or line.startswith('#'):
                continue
            value, r, g, b = line.split()
            table[int(value, 16)] = bytes((int(r, 16), int(g, 16), int(b, 16)))
    if len(table) != 64:
        raise ValueError('%s does not hold 64 palette entries' % path)
    return table


def load_reference(directory, key):
    """(frames, frame numbers); the frame stride is inferred from the trace.

    Mesen and FCEUX write 256x240, Mednafen 256x224; the trace names how many
    frames there are, so the stride is len(data) / frames and the height is
    stride / (256 * key).
    """
    numbers = []
    with open(os.path.join(directory, 'trace.txt'), encoding='ascii') as handle:
        for line in handle:
            match = re.match(r'frame (\d+) [0-9a-fA-F]+$', line.strip())
            if match:
                numbers.append(int(match.group(1)))
    if not numbers:
        raise ValueError('%s: trace.txt names no frames' % directory)
    name = 'frame.raw.idxseq' if key == 1 else 'frame.raw.rgbseq'
    with open(os.path.join(directory, name), 'rb') as handle:
        data = handle.read()
    if len(data) % len(numbers):
        raise ValueError('%s: %d bytes do not split into %d frames'
                         % (name, len(data), len(numbers)))
    stride = len(data) // len(numbers)
    unit = 2 if key == 1 else 3          # idx frames are u16 LE in the file
    if stride % (WIDTH * unit):
        raise ValueError('%s: frame stride %d is not a whole number of rows'
                         % (name, stride))
    frames = []
    for i in range(len(numbers)):
        frame = data[i * stride:(i + 1) * stride]
        frames.append(frame[0::2] if key == 1 else frame)
    return frames, numbers


def project(frame, indices, key):
    out = bytearray()
    for index in indices:
        o = index * key
        out += frame[o:o + key]
    return bytes(out)


def agree(a, b, key):
    return sum(1 for i in range(0, len(a), key) if a[i:i + key] == b[i:i + key])


def offset_stats(engine_pixels, reference, mask, key, top):
    diff = late = early = 0
    width = WIDTH
    height = len(reference) // (WIDTH * key)
    for y, x in mask:
        ry = y - top
        if ry < 0 or ry >= height:
            continue
        eng = engine_pixels(x, y)
        mes = reference[(ry * width + x) * key:(ry * width + x + 1) * key]
        if eng == mes:
            continue
        diff += 1
        if x >= 2:
            start = (ry * width + x - 2) * key
            if reference[start:start + key] == eng:
                late += 1
        if x + 2 < width:
            start = (ry * width + x + 2) * key
            if reference[start:start + key] == eng:
                early += 1
    return diff, late, early


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__,
                                     formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('--mesen', '--reference', required=True, metavar='DIR',
                        help='capture directory (mesen-capture.sh, fceux-capture.sh, '
                             'mednafen-capture.sh)')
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
    parser.add_argument('--reference-format', choices=('idx', 'rgb'), default='idx',
                        help='capture pixel format (default idx)')
    parser.add_argument('--reference-top', type=int, default=None,
                        help='screen row the reference frame starts at (default: '
                             'the capture\'s info.txt screen_top=, else 0)')
    parser.add_argument('--engine-palette', metavar='FILE',
                        help='oracle palette value->RGB table, required for rgb')
    args = parser.parse_args(argv)

    key = 1 if args.reference_format == 'idx' else 3
    palette = None
    if key == 3:
        if not args.engine_palette:
            parser.error('--reference-format rgb needs --engine-palette')
        palette = load_palette(args.engine_palette)

    mask = PAL_MASK if args.mask == 'pal' else [(y, x) for y in range(HEIGHT)
                                                for x in range(WIDTH)]
    seq, numbers = load_reference(args.mesen, key)
    reference = {number: frame for number, frame in zip(numbers, seq)}
    print('reference: %d frames, absolute %d..%d'
          % (len(seq), min(reference), max(reference)))

    top = args.reference_top
    if top is None:
        top = 0
        info = os.path.join(args.mesen, 'info.txt')
        if os.path.exists(info):
            with open(info, encoding='ascii') as handle:
                for line in handle:
                    if line.startswith('screen_top='):
                        top = int(line.split('=', 1)[1])
    ref_height = len(seq[0]) // (WIDTH * key)
    mask = [(y, x) for y, x in mask if 0 <= y - top < ref_height]
    ref_indices = [(y - top) * WIDTH + x for y, x in mask]
    ref_proj = {number: project(frame, ref_indices, key)
                for number, frame in reference.items()}

    def engine_key(frame, x, y):
        value = frame[y * WIDTH + x]
        return bytes([value]) if key == 1 else palette[value]

    for item in args.index:
        if '=' not in item:
            parser.error('--index expects NAME=PATH, got %r' % item)
        name, path = item.split('=', 1)
        engine = load_seq(path)

        eng_proj = {}
        for number in range(args.start, min(args.end, len(engine))):
            frame = engine[number]
            out = bytearray()
            for y, x in mask:
                out += engine_key(frame, x, y)
            eng_proj[number] = bytes(out)

        best = None
        for shift in range(args.shift_min, args.shift_max + 1):
            pairs = [(number, number + shift) for number in eng_proj
                     if (number + shift) in reference]
            if not pairs:
                continue
            total = sum(agree(eng_proj[number], ref_proj[other], key)
                        for number, other in pairs)
            rate = total / (len(pairs) * len(mask))
            if best is None or rate > best[0]:
                best = (rate, shift, pairs)
        if best is None:
            print('engine %s: no frames overlap the reference capture' % name)
            continue

        rate, shift, pairs = best
        zero = [(number, number) for number in eng_proj if number in reference]
        zero_rate = (sum(agree(eng_proj[number], ref_proj[other], key)
                         for number, other in zero)
                     / (len(zero) * len(mask))) if zero else float('nan')
        exact = sum(1 for number, other in pairs
                    if agree(eng_proj[number], ref_proj[other], key) == len(mask))
        print('engine %s:' % name)
        print('  best_shift=%+d mean=%.6f%% paired=%d exact=%d/%d zero_shift=%.6f%%'
              % (shift, 100 * rate, len(pairs), exact, len(pairs), 100 * zero_rate))

        diff = late = early = 0
        for number, other in pairs:
            frame = engine[number]
            reference_frame = reference[other]
            d, l, e = offset_stats(
                lambda x, y, frame=frame: engine_key(frame, x, y),
                reference_frame, mask, key, top)
            diff += d
            late += l
            early += e
        if diff:
            print('  +2 diff=%d late(engine[x]==oracle[x-2])=%d (%.3f%%) '
                  'early(engine[x]==oracle[x+2])=%d (%.3f%%)'
                  % (diff, late, 100 * late / diff, early, 100 * early / diff))
        else:
            print('  +2 diff=0 (no differing pixels)')
    return 0


if __name__ == '__main__':
    sys.exit(main())
