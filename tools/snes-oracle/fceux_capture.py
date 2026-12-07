#!/usr/bin/env python3
"""Turn a fceux-capture.sh run into ares-compatible index dumps.

Usage: fceux_capture.py <outdir> <frames> [--rom ROM.nes]
       fceux_capture.py --region ROM.nes

Writes, in the same layout as tools/snes-oracle/ares-capture.sh:

  frame.raw.idxseq  every captured frame, u16 little-endian NES colour
                    indices (emphasis << 6 | colour), 256x240 pixels each
  frame.raw.idx     the last captured frame
  trace.txt         "frame <FCEUX frameCount> <fnv1a>" per frame; the hash is
                    FNV-1a over the same u16 little-endian bytes ares hashes
  info.txt          region, frame range, unmatched and ambiguous pixel counts

The raw input is fceux-capture.lua's frames.raw (256x240 32-bit RGBx) and
frames.txt (one "frame <n> <palette bytes> <$2001 shadow>" line per frame).
Pixels are inverted back to the PPU's 9-bit index with fceux-palette.txt, the
512-entry emphasis-aware table derive-fceux-palette.py reads out of FCEUX.

FCEUX's palette repeats an RGB triple for several palette values (ten blacks,
two whites).  The framebuffer alone cannot distinguish them, so the Lua script
reconstructs the 32 live palette bytes from $2006/$2007 writes and frames.txt
records them per frame.  nes_emphasis decodes against those live entries, so a
pixel resolves to the value the game selected.
"""

import os
import sys

import nes_emphasis

PIXELS = nes_emphasis.PIXELS
RAW_STRIDE = PIXELS * 4

FNV_OFFSET = 0xCBF29CE484222325
FNV_PRIME = 0x100000001B3
MASK64 = (1 << 64) - 1

HERE = os.path.dirname(os.path.abspath(__file__))
DEFAULT_PALETTE = os.path.join(HERE, 'fceux-palette.txt')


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


def parse_frames(path, wanted):
    """[(frame, palette bytes or None, $2001 shadow or None)]."""
    frames = []
    with open(path, encoding='ascii') as handle:
        for line in handle:
            parts = line.split()
            if len(parts) < 2 or parts[0] != 'frame':
                continue
            palette = None
            if len(parts) >= 3 and len(parts[2]) == 64:
                palette = bytes.fromhex(parts[2])
            mask = None
            if len(parts) >= 4 and len(parts[3]) == 2:
                mask = int(parts[3], 16)
            frames.append((int(parts[1]), palette, mask))
    if len(frames) < wanted:
        raise ValueError('only %d of %d frames recorded' % (len(frames), wanted))
    return frames[:wanted]


def frame_pixels(chunk):
    """The frame's RGB pixels as 0xRRGGBB integers."""
    return [chunk[offset] << 16 | chunk[offset + 1] << 8 | chunk[offset + 2]
            for offset in range(0, RAW_STRIDE, 4)]


def convert(raw_path, frame_path, wanted, outdir, palette_path=DEFAULT_PALETTE,
            region=''):
    table = nes_emphasis.load_table(palette_path)
    frames = parse_frames(frame_path, wanted)

    with open(raw_path, 'rb') as handle:
        raw = handle.read()
    wanted_bytes = wanted * RAW_STRIDE
    if len(raw) < wanted_bytes:
        # The Lua string is one byte short of the full buffer (FCEUX's
        # gdscreenshot drops the final NUL), so the last frame may miss the
        # alpha byte of pixel (255, 239).  Only that one byte is affected.
        raise ValueError('%s holds %d bytes, expected %d'
                         % (raw_path, len(raw), wanted_bytes))

    seq = bytearray()
    last_index = None
    unmatched = ambiguous = 0
    emphasized = 0
    for number in range(wanted):
        chunk = raw[number * RAW_STRIDE:(number + 1) * RAW_STRIDE]
        frame_number, palette, mask = frames[number]
        if palette is None:
            raise ValueError('frame %d has no palette bytes' % frame_number)
        hint = None if mask is None else (mask >> 5) & 0x07
        indices, stats = nes_emphasis.decode_frame(
            table, palette, frame_pixels(chunk), hint=hint)
        last_index = nes_emphasis.indices_to_u16(indices)
        seq += last_index
        unmatched += stats['unmatched']
        ambiguous += stats['ambiguous']
        if stats['emphasis']:
            emphasized += 1

    numbers = [frame for frame, _palette, _mask in frames]
    expected = list(range(numbers[0], numbers[0] + wanted))
    if numbers != expected:
        raise ValueError('frames are not contiguous: %d..%d'
                         % (numbers[0], numbers[-1]))

    with open(os.path.join(outdir, 'frame.raw.idxseq'), 'wb') as handle:
        handle.write(seq)
    with open(os.path.join(outdir, 'frame.raw.idx'), 'wb') as handle:
        handle.write(last_index)

    with open(os.path.join(outdir, 'trace.txt'), 'w', encoding='ascii') as handle:
        handle.write('# unko trace v1\n')
        handle.write('core fceux\n')
        handle.write('frames %d\n' % wanted)
        for number, frame in enumerate(numbers):
            chunk = seq[number * PIXELS * 2:(number + 1) * PIXELS * 2]
            handle.write('frame %d %016x\n' % (frame, fnv1a(chunk)))

    with open(os.path.join(outdir, 'info.txt'), 'w', encoding='ascii') as handle:
        if region:
            handle.write('region=%s\n' % region)
        handle.write('source=fceux\n')
        handle.write('frames=%d\n' % wanted)
        handle.write('first_frame=%d\n' % numbers[0])
        handle.write('last_frame=%d\n' % numbers[-1])
        handle.write('emphasized_frames=%d\n' % emphasized)
        handle.write('ambiguous_pixels=%d\n' % ambiguous)
        handle.write('unmatched_pixels=%d\n' % unmatched)

    return numbers, unmatched, ambiguous


def main(argv):
    if len(argv) == 3 and argv[1] == '--region':
        with open(argv[2], 'rb') as handle:
            print(detect_region(handle.read()))
        return 0
    region = ''
    if '--rom' in argv:
        index = argv.index('--rom')
        if index + 1 >= len(argv):
            print('fceux: --rom needs a path', file=sys.stderr)
            return 2
        with open(argv[index + 1], 'rb') as handle:
            region = detect_region(handle.read())
        argv = argv[:index] + argv[index + 2:]
    if len(argv) != 3:
        print('usage: fceux_capture.py <outdir> <frames> [--rom ROM.nes]',
              file=sys.stderr)
        return 2
    outdir = argv[1]
    try:
        wanted = int(argv[2])
    except ValueError:
        print('fceux: <frames> must be an integer', file=sys.stderr)
        return 2
    if wanted <= 0:
        print('fceux: <frames> must be positive', file=sys.stderr)
        return 2

    try:
        frames, unmatched, ambiguous = convert(
            os.path.join(outdir, 'frames.raw'),
            os.path.join(outdir, 'frames.txt'), wanted, outdir, region=region)
    except (OSError, ValueError) as error:
        print('fceux: %s' % error, file=sys.stderr)
        return 1

    print('fceux: %d frames, absolute %d..%d, unmatched=%d ambiguous=%d'
          % (len(frames), frames[0], frames[-1], unmatched, ambiguous))
    if unmatched:
        print('fceux: warning: %d pixels had no palette entry (written as 0xFFFF)'
              % unmatched, file=sys.stderr)
    return 0


if __name__ == '__main__':
    sys.exit(main(sys.argv))
