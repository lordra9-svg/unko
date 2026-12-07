#!/usr/bin/env python3
"""Turn a nestopia-capture.sh RGB dump into an ares/Mesen-style index capture.

Usage: nestopia_capture.py <outdir> <frames> [--rom ROM.nes] [--region PAL|NTSC]

The front-end pins the core to its "raw" palette, where each pixel's RGB
channels carry the PPU's raw chroma (0..15), level (0..3) and emphasis
(0..7): R = chroma * 255 / 15, G = level * 255 / 3, B = emphasis * 255 / 7.
Decoding is therefore exact, not a nearest-colour guess, and yields the same
9-bit native index unko's --indices-seq writes (emphasis << 6 | colour).

Writes, in the same u16 index layout ares/Mesen write (the campaign's
rerun_index/agreement compares the full 9-bit value):

  frame.raw.idxseq  every captured frame, u16 little-endian indices, 256x240
  trace.txt         "frame <n> <fnv1a>" per frame, hashing the u16 bytes
  info.txt          region, geometry, source, frame range

The frame numbers are the emulator's own (retro_run calls starting at 0), so
the comparator aligns them against unko/ares by shift.
"""

import os
import sys

WIDTH = 256
HEIGHT = 240
PIXELS = WIDTH * HEIGHT
STRIDE = PIXELS * 3

# Raw-palette channel scales.  The chroma and level steps are exact integer
# divisions; emphasis (255 / 7) is not, so B accepts +/-1 of rounding.
CHROMA_STEP = 17      # 255 / 15
LEVEL_STEP = 85       # 255 / 3
EMPHASIS_STEP = 255 / 7

FNV_OFFSET = 0xCBF29CE484222325
FNV_PRIME = 0x100000001B3
MASK64 = (1 << 64) - 1


def fnv1a(data):
    value = FNV_OFFSET
    for byte in data:
        value = ((value ^ byte) * FNV_PRIME) & MASK64
    return value


def decode_pixel(red, green, blue):
    """Decode one raw-palette RGB triplet to (index, clean).

    index is emphasis << 6 | colour.  clean is False when the channels are
    not within rounding of a raw-palette value (the core should never emit
    that with palette=raw, so a dirty pixel means the capture is not what it
    claims to be).
    """
    chroma = int(red / CHROMA_STEP + 0.5)
    level = int(green / LEVEL_STEP + 0.5)
    emphasis = int(blue / EMPHASIS_STEP + 0.5)
    clean = (
        0 <= chroma <= 15
        and 0 <= level <= 3
        and 0 <= emphasis <= 7
        and abs(red - chroma * CHROMA_STEP) <= 1
        and abs(green - level * LEVEL_STEP) <= 1
        and abs(blue - emphasis * EMPHASIS_STEP) <= 1
    )
    return chroma | (level << 4) | (emphasis << 6), clean


def encode_pixel(index):
    """Inverse of decode_pixel: native index -> raw-palette RGB triplet."""
    chroma = index & 0x0F
    level = (index >> 4) & 0x03
    emphasis = (index >> 6) & 0x07
    return (chroma * CHROMA_STEP, level * LEVEL_STEP,
            int(emphasis * EMPHASIS_STEP + 0.5))


def detect_region(data):
    """iNES/NES 2.0 timing bits, the same rule mednafen_capture.py uses."""
    if len(data) < 16 or data[:4] != b'NES\x1a':
        return 'NTSC'
    if data[7] & 0x08:  # NES 2.0
        return 'PAL' if (data[12] & 0x03) == 1 else 'NTSC'
    return 'PAL' if data[9] & 0x01 else 'NTSC'


def convert(raw_path, wanted, outdir, region=''):
    with open(raw_path, 'rb') as handle:
        raw = handle.read()
    available = len(raw) // STRIDE
    if available < wanted:
        raise ValueError('%s holds %d frames, %d requested'
                         % (raw_path, available, wanted))
    raw = raw[:wanted * STRIDE]

    indices = bytearray()
    dirty = 0
    for offset in range(0, wanted * STRIDE, 3):
        index, clean = decode_pixel(raw[offset], raw[offset + 1], raw[offset + 2])
        if not clean:
            dirty += 1
        indices += bytes((index & 0xFF, (index >> 8) & 0xFF))

    frame_stride = PIXELS * 2
    with open(os.path.join(outdir, 'frame.raw.idxseq'), 'wb') as handle:
        handle.write(indices)
    with open(os.path.join(outdir, 'trace.txt'), 'w', encoding='ascii') as handle:
        handle.write('# unko trace v1\n')
        handle.write('core nestopia\n')
        handle.write('frames %d\n' % wanted)
        for number in range(wanted):
            chunk = indices[number * frame_stride:(number + 1) * frame_stride]
            handle.write('frame %d %016x\n' % (number, fnv1a(chunk)))
    with open(os.path.join(outdir, 'info.txt'), 'w', encoding='ascii') as handle:
        if region:
            handle.write('region=%s\n' % region)
        handle.write('source=nestopia\n')
        handle.write('pixel_format=raw-index\n')
        handle.write('geometry=%dx%d\n' % (WIDTH, HEIGHT))
        handle.write('screen_top=0\n')
        handle.write('frames=%d\n' % wanted)
        handle.write('first_frame=0\n')
        handle.write('last_frame=%d\n' % (wanted - 1))
        if dirty:
            handle.write('dirty_pixels=%d\n' % dirty)
    if dirty:
        print('nestopia: warning: %d pixels do not decode as raw-palette RGB'
              % dirty, file=sys.stderr)
    return wanted, dirty


def main(argv):
    region = ''
    explicit_region = ''
    if '--region' in argv:
        index = argv.index('--region')
        if index + 1 >= len(argv):
            print('nestopia: --region needs PAL or NTSC', file=sys.stderr)
            return 2
        explicit_region = argv[index + 1]
        if explicit_region not in ('PAL', 'NTSC'):
            print('nestopia: --region must be PAL or NTSC', file=sys.stderr)
            return 2
        argv = argv[:index] + argv[index + 2:]
    if '--rom' in argv:
        index = argv.index('--rom')
        if index + 1 >= len(argv):
            print('nestopia: --rom needs a path', file=sys.stderr)
            return 2
        with open(argv[index + 1], 'rb') as handle:
            region = detect_region(handle.read())
        argv = argv[:index] + argv[index + 2:]
    if explicit_region:
        region = explicit_region
    if len(argv) != 3:
        print('usage: nestopia_capture.py <outdir> <frames> [--rom ROM.nes]',
              file=sys.stderr)
        return 2
    outdir = argv[1]
    try:
        wanted = int(argv[2])
    except ValueError:
        print('nestopia: <frames> must be an integer', file=sys.stderr)
        return 2
    if wanted <= 0:
        print('nestopia: <frames> must be positive', file=sys.stderr)
        return 2
    try:
        convert(os.path.join(outdir, 'frames.raw'), wanted, outdir, region)
    except (OSError, ValueError) as error:
        print('nestopia: %s' % error, file=sys.stderr)
        return 1
    print('nestopia: %d frames, %dx%d' % (wanted, WIDTH, HEIGHT))
    return 0


if __name__ == '__main__':
    sys.exit(main(sys.argv))
