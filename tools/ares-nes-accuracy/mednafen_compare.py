#!/usr/bin/env python3
"""Compare unko's NES colour-index capture with a Mednafen RGB capture.

Mednafen has no scripting interface and does not expose palette RAM, so its
capture is RGB (frame.raw.rgbseq).  unko's --indices-seq carries the PPU's
native output word (emphasis << 6 | colour), so the comparison is:

  * unko colour   = index & 0x3F, because emphasis is not part of the colour;
  * mednafen colour = the palette entry nearest to the captured RGB;
  * equality      = palette[unko_colour] == palette[mednafen_colour].

The last step matters because Mednafen's palette has ten blacks and two whites:
nearest-index equality aliases 0x0F against 0x0D, and 0x30 against 0x20.  RGB
equality through Mednafen's own palette accepts those aliases and still rejects
a genuine colour difference.  Do not map unko's index through palette RAM; its
value is already the resolved colour, and doing so would double-apply the
palette.

Geometry: Mednafen renders the NES picture without overscan.  NTSC capture is
256x224 and starts at screen row 8 (info.txt screen_top=8); PAL is 256x240 and
starts at row 0.  unko always emits 256x240, so unko row y is Mednafen row
y - screen_top.

Alignment: the two engines' frame counters drift after about thirty frames, so
each unko frame is scored against the Mednafen frame in +/-SHIFT that agrees
best.  A single constant shift is not used.

Usage:
  mednafen_compare.py --capture DIR --indices-seq PATH --frames N \
      [--palette PATH] [--start 30] [--end N] [--shift 8] [--mask full|pal]

  mednafen_compare.py --capture DIR --indices-seq PATH --frames N --self-check \
      [--sample 30,60,90,110] [--threshold 99.9]

--self-check scores the control frames named by --sample and exits non-zero
unless every one reaches --threshold (default 99.9).  It exists so the mapping
rule can be verified on a known-good title before an arbitration run.
"""

import argparse
import os
import re
import sys

WIDTH = 256
UNKO_HEIGHT = 240
UNKO_STRIDE = WIDTH * UNKO_HEIGHT * 2          # u16 LE colour words
HERE = os.path.dirname(os.path.abspath(__file__))
DEFAULT_PALETTE = os.path.join(HERE, '..', 'snes-oracle', 'mednafen-palette.txt')
DEFAULT_FRAME = re.compile(r'frame (\d+) [0-9a-fA-F]+$')


def load_palette(path):
    """value -> (r, g, b) from a 64-row "value R G B" hex table."""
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


def group_ids(palette):
    """Map each palette colour to the id of its RGB equivalence class.

    Mednafen's ten blacks collapse to one id and its two whites to another, so
    a single byte per pixel is enough and two pixels agree exactly when their
    group ids are equal.
    """
    classes = {}
    ids = [0] * 64
    for value in range(64):
        rgb = palette[value]
        if rgb not in classes:
            classes[rgb] = len(classes)
        ids[value] = classes[rgb]
    return ids


def nearest_palette_index(palette, rgb):
    """Index of the palette entry nearest to *rgb* (squared Euclidean)."""
    red, green, blue = rgb
    best = 0
    best_distance = None
    for value in range(64):
        pr, pg, pb = palette[value]
        distance = (red - pr) ** 2 + (green - pg) ** 2 + (blue - pb) ** 2
        if best_distance is None or distance < best_distance:
            best_distance = distance
            best = value
    return best


def load_indices(path, frames=None):
    """Load a unko --indices-seq file as a list of raw u16 LE frames."""
    with open(path, 'rb') as handle:
        data = handle.read()
    if len(data) % UNKO_STRIDE:
        raise ValueError('%s is not a whole number of 256x240 u16 frames' % path)
    count = len(data) // UNKO_STRIDE
    if frames is not None:
        count = min(count, frames)
    return [data[i * UNKO_STRIDE:(i + 1) * UNKO_STRIDE] for i in range(count)]


def load_capture(directory):
    """Read (frames by number, frame numbers, height, screen_top)."""
    numbers = []
    trace = os.path.join(directory, 'trace.txt')
    with open(trace, encoding='ascii') as handle:
        for line in handle:
            match = DEFAULT_FRAME.match(line.strip())
            if match:
                numbers.append(int(match.group(1)))
    if not numbers:
        raise ValueError('%s: trace.txt names no frames' % directory)
    with open(os.path.join(directory, 'frame.raw.rgbseq'), 'rb') as handle:
        data = handle.read()
    if len(data) % len(numbers):
        raise ValueError('%s: rgbseq does not split into %d frames'
                         % (directory, len(numbers)))
    stride = len(data) // len(numbers)
    if stride % (WIDTH * 3):
        raise ValueError('%s: frame stride %d is not a whole number of rows'
                         % (directory, stride))
    height = stride // (WIDTH * 3)
    frames = [data[i * stride:(i + 1) * stride] for i in range(len(numbers))]

    top = 0
    info = os.path.join(directory, 'info.txt')
    if os.path.exists(info):
        with open(info, encoding='ascii') as handle:
            for line in handle:
                if line.startswith('screen_top='):
                    top = int(line.split('=', 1)[1])
    return dict(zip(numbers, frames)), numbers, height, top


def pixel_coords(height, top, mask):
    """unko (y, x) coordinates that the Mednafen capture actually covers."""
    ys = range(max(0, top), min(UNKO_HEIGHT, top + height))
    if mask == 'pal':
        xs = range(2, 254)
        ys = [y for y in ys if 1 <= y < UNKO_HEIGHT]
    else:
        xs = range(WIDTH)
    return [(y, x) for y in ys for x in xs]


def unko_frame_groups(frame, coords, ids):
    out = bytearray(len(coords))
    for i, (y, x) in enumerate(coords):
        offset = (y * WIDTH + x) * 2
        colour = (frame[offset] | (frame[offset + 1] << 8)) & 0x3F
        out[i] = ids[colour]
    return bytes(out)


def mednafen_frame_groups(frame, coords, top, palette, ids, cache):
    out = bytearray(len(coords))
    for i, (y, x) in enumerate(coords):
        offset = ((y - top) * WIDTH + x) * 3
        rgb = frame[offset:offset + 3]
        group = cache.get(rgb)
        if group is None:
            group = ids[nearest_palette_index(palette, rgb)]
            cache[rgb] = group
        out[i] = group
    return bytes(out)


def agreement(engine, reference):
    """Number of equal pixels between two equal-length group-id byte strings."""
    if len(engine) != len(reference):
        raise ValueError('frame sizes differ')
    difference = int.from_bytes(engine, 'big') ^ int.from_bytes(reference, 'big')
    return difference.to_bytes(len(engine), 'big').count(0)


def best_shift(engine, reference, number, radius):
    """Best (rate, shift, mednafen frame) for one unko frame."""
    best = None
    for shift in range(-radius, radius + 1):
        other = number + shift
        if other not in reference:
            continue
        matched = agreement(engine, reference[other])
        rate = matched / len(engine)
        if best is None or rate > best[0]:
            best = (rate, shift, other, matched)
    return best


def parse_sample(text):
    values = []
    for item in text.split(','):
        item = item.strip()
        if item:
            values.append(int(item))
    return sorted(set(values))


def run(args):
    palette = load_palette(args.palette)
    ids = group_ids(palette)
    indices = load_indices(args.indices, args.frames)
    reference, numbers, height, top = load_capture(args.capture)
    coords = pixel_coords(height, top, args.mask)
    if not coords:
        raise ValueError('no pixels overlap between unko and the capture')

    limit = args.end if args.end is not None else len(indices)
    if args.self_check:
        scored = parse_sample(args.sample)
    else:
        scored = list(range(args.start, min(limit, len(indices))))

    print('capture: %d frames, %dx%d, screen_top=%d, mask=%s'
          % (len(numbers), WIDTH, height, top, args.mask))
    print('unko: %d frames, scored %s'
          % (len(indices), scored if args.self_check else
             '%d..%d' % (scored[0], scored[-1] + 1) if scored else 'none'))

    cache = {}
    results = []
    for number in scored:
        if not 0 <= number < len(indices):
            print('frame %d: missing from the unko capture' % number)
            results.append((number, None))
            continue
        engine = unko_frame_groups(indices[number], coords, ids)
        reference_groups = {}
        for candidate in range(number - args.shift, number + args.shift + 1):
            if candidate in reference and candidate not in reference_groups:
                reference_groups[candidate] = mednafen_frame_groups(
                    reference[candidate], coords, top, palette, ids, cache)
        found = best_shift(engine, reference_groups, number, args.shift)
        if found is None:
            print('frame %d: no Mednafen frame within +/-%d' % (number, args.shift))
            results.append((number, None))
            continue
        rate, shift, other, matched = found
        print('frame %3d: shift %+d (mednafen %d) %9.4f%%  %d/%d'
              % (number, shift, other, 100 * rate, matched, len(coords)))
        results.append((number, rate))

    good = [rate for _, rate in results if rate is not None]
    if good:
        mean = sum(good) / len(good)
        print('mean over %d frames: %.4f%%' % (len(good), 100 * mean))
    else:
        mean = None
        print('mean over 0 frames: n/a')

    if not args.self_check:
        return 0

    failures = []
    for number, rate in results:
        if rate is None or 100 * rate + 1e-9 < args.threshold:
            failures.append(number)
    if failures:
        print('self-check: FAIL (frames below %.3f%%: %s)'
              % (args.threshold, ', '.join(str(n) for n in failures)))
        return 1
    print('self-check: PASS (every sampled frame >= %.3f%%)' % args.threshold)
    return 0


def main(argv=None):
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('--capture', '--mednafen', dest='capture', required=True,
                        metavar='DIR', help='Mednafen capture directory')
    parser.add_argument('--indices', '--indices-seq', dest='indices', required=True,
                        metavar='PATH', help='unko --indices-seq file')
    parser.add_argument('--frames', type=int, default=None,
                        help='number of unko frames to read (default: whole file)')
    parser.add_argument('--palette', default=DEFAULT_PALETTE, metavar='FILE',
                        help='Mednafen palette value->RGB table')
    parser.add_argument('--start', type=int, default=30,
                        help='first unko frame to score (default 30)')
    parser.add_argument('--end', type=int, default=None,
                        help='one past the last unko frame to score (default: --frames)')
    parser.add_argument('--shift', type=int, default=8,
                        help='per-frame frame-alignment search radius (default 8)')
    parser.add_argument('--mask', choices=('full', 'pal'), default='full',
                        help='scoring region (default full; pal trims the PAL borders)')
    parser.add_argument('--self-check', action='store_true',
                        help='require every --sample frame to reach --threshold')
    parser.add_argument('--sample', default='30,60,90,110',
                        help='comma-separated control frames for --self-check')
    parser.add_argument('--threshold', type=float, default=99.9,
                        help='self-check per-frame threshold in percent (default 99.9)')
    args = parser.parse_args(argv)
    if args.frames is not None and args.frames <= 0:
        parser.error('--frames must be positive')
    if args.shift < 0:
        parser.error('--shift must be non-negative')
    try:
        return run(args)
    except (OSError, ValueError) as error:
        print('mednafen_compare: %s' % error, file=sys.stderr)
        return 2


if __name__ == '__main__':
    sys.exit(main())
