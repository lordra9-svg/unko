#!/usr/bin/env python3
"""Turn a mednafen-capture.sh recording into an oracle capture directory.

Usage: mednafen_capture.py <outdir> <frames> [--rom ROM.nes] [--region PAL|NTSC]

Reads <outdir>/frames.raw (ffmpeg's raw rgb24 output: 256x224 NTSC or 256x240
PAL, three bytes per pixel) and writes:

  frame.raw.rgbseq  the first <frames> frames, 256x224x3 each
  trace.txt         "frame <n> <fnv1a>" per frame, hashing the RGB bytes
  info.txt          region, frame range, source

The capture is kept in RGB rather than palette indices on purpose.  Mednafen
has no scripting interface and hides palette RAM, so the ten blacks and two
whites of its NES palette are indistinguishable in the output; converting to
indices would invent a choice.  mesen_compare.py --reference-format rgb maps
the engines' indices through --engine-palette and compares colours, which is
exact for every colour Mednafen can actually distinguish.
"""

import os
import sys

WIDTH = 256
HEIGHT = 224          # NTSC; PAL records 240 rows, see --geometry
PIXELS = WIDTH * HEIGHT
STRIDE = PIXELS * 3

FNV_OFFSET = 0xCBF29CE484222325
FNV_PRIME = 0x100000001B3
MASK64 = (1 << 64) - 1


def fnv1a(data):
    value = FNV_OFFSET
    for byte in data:
        value = ((value ^ byte) * FNV_PRIME) & MASK64
    return value


def detect_region(data):
    """iNES/NES 2.0 timing bits, the same rule rerun_index.py uses."""
    if len(data) < 16 or data[:4] != b'NES\x1a':
        return 'NTSC'
    if data[7] & 0x08:  # NES 2.0
        return 'PAL' if (data[12] & 0x03) == 1 else 'NTSC'
    return 'PAL' if data[9] & 0x01 else 'NTSC'


def convert(raw_path, wanted, outdir, region='', height=HEIGHT):
    stride = WIDTH * height * 3
    with open(raw_path, 'rb') as handle:
        raw = handle.read()
    available = len(raw) // stride
    if available < wanted:
        raise ValueError('%s holds %d frames, %d requested'
                         % (raw_path, available, wanted))
    raw = raw[:wanted * stride]

    with open(os.path.join(outdir, 'frame.raw.rgbseq'), 'wb') as handle:
        handle.write(raw)
    with open(os.path.join(outdir, 'trace.txt'), 'w', encoding='ascii') as handle:
        handle.write('# unko trace v1\n')
        handle.write('core mednafen\n')
        handle.write('frames %d\n' % wanted)
        for number in range(wanted):
            chunk = raw[number * stride:(number + 1) * stride]
            handle.write('frame %d %016x\n' % (number, fnv1a(chunk)))
    with open(os.path.join(outdir, 'info.txt'), 'w', encoding='ascii') as handle:
        if region:
            handle.write('region=%s\n' % region)
        handle.write('source=mednafen\n')
        handle.write('geometry=%dx%d\n' % (WIDTH, height))
        # Mednafen crops the NES overscan: NTSC 224 rows are screen rows 8..231,
        # PAL 240 rows are the full screen 0..239.
        top = 8 if height == 224 else 0
        handle.write('screen_top=%d\n' % top)
        handle.write('frames=%d\n' % wanted)
        handle.write('first_frame=0\n')
        handle.write('last_frame=%d\n' % (wanted - 1))
    return wanted


def main(argv):
    region = ''
    explicit_region = ''
    height = HEIGHT
    if '--region' in argv:
        index = argv.index('--region')
        if index + 1 >= len(argv):
            print('mednafen: --region needs PAL or NTSC', file=sys.stderr)
            return 2
        explicit_region = argv[index + 1]
        if explicit_region not in ('PAL', 'NTSC', 'DENDY'):
            print('mednafen: --region must be PAL, NTSC or DENDY', file=sys.stderr)
            return 2
        argv = argv[:index] + argv[index + 2:]
    if '--geometry' in argv:
        index = argv.index('--geometry')
        if index + 1 >= len(argv):
            print('mednafen: --geometry needs WxH', file=sys.stderr)
            return 2
        width, _, value = argv[index + 1].partition('x')
        if int(width) != WIDTH or int(value) <= 0:
            print('mednafen: unexpected geometry %s' % argv[index + 1], file=sys.stderr)
            return 2
        height = int(value)
        argv = argv[:index] + argv[index + 2:]
    if '--rom' in argv:
        index = argv.index('--rom')
        if index + 1 >= len(argv):
            print('mednafen: --rom needs a path', file=sys.stderr)
            return 2
        with open(argv[index + 1], 'rb') as handle:
            region = detect_region(handle.read())
        argv = argv[:index] + argv[index + 2:]
    if explicit_region:
        region = explicit_region
    if len(argv) != 3:
        print('usage: mednafen_capture.py <outdir> <frames> [--rom ROM.nes]',
              file=sys.stderr)
        return 2
    outdir = argv[1]
    try:
        wanted = int(argv[2])
    except ValueError:
        print('mednafen: <frames> must be an integer', file=sys.stderr)
        return 2
    if wanted <= 0:
        print('mednafen: <frames> must be positive', file=sys.stderr)
        return 2

    try:
        convert(os.path.join(outdir, 'frames.raw'), wanted, outdir, region, height)
    except (OSError, ValueError) as error:
        print('mednafen: %s' % error, file=sys.stderr)
        return 1
    print('mednafen: %d frames, %dx%d' % (wanted, WIDTH, height))
    return 0


if __name__ == '__main__':
    sys.exit(main(sys.argv))
