#!/usr/bin/env python3
"""Turn a fceux-capture.sh run into ares-compatible index dumps.

Usage: fceux_capture.py <outdir> <frames>
       fceux_capture.py --region ROM.nes

Writes, in the same layout as tools/snes-oracle/ares-capture.sh:

  frame.raw.idxseq  every captured frame, u16 little-endian NES palette
                    indices, 256x240 pixels each
  frame.raw.idx     the last captured frame
  trace.txt         "frame <FCEUX frameCount> <fnv1a>" per frame; the hash is
                    FNV-1a over the same u16 little-endian bytes ares hashes
  info.txt          region, frame range, unmatched-pixel count

The raw input is fceux-capture.lua's frames.raw (256x240 32-bit RGBx) and
frames.txt (one "frame <n>" line per frame).  Pixels are inverted back to NES
palette bytes with fceux-palette.txt, the table derive-fceux-palette.py reads
out of FCEUX itself.

FCEUX's palette repeats an RGB triple for several palette values (ten blacks,
two whites).  The framebuffer alone cannot distinguish them, so the Lua script
reconstructs the 32 live palette bytes from $2006/$2007 writes and frames.txt
records them per frame.  A pixel is resolved against the colours actually in
the palette; anything else falls back to the conventional representative
(0x0F for black, 0x20 for white) and is counted in info.txt.
"""

import os
import sys

WIDTH = 256
HEIGHT = 240
PIXELS = WIDTH * HEIGHT
RAW_STRIDE = PIXELS * 4

FNV_OFFSET = 0xCBF29CE484222325
FNV_PRIME = 0x100000001B3
MASK64 = (1 << 64) - 1

# Preferred palette byte when several values share one RGB triple.
CANONICAL = {(0x00, 0x00, 0x00): 0x0F, (0xFF, 0xFF, 0xFF): 0x20}

HERE = os.path.dirname(os.path.abspath(__file__))
DEFAULT_PALETTE = os.path.join(HERE, 'fceux-palette.txt')


def fnv1a(data):
    value = FNV_OFFSET
    for byte in data:
        value = ((value ^ byte) * FNV_PRIME) & MASK64
    return value


def u16le(index_bytes):
    out = bytearray(2 * len(index_bytes))
    out[0::2] = index_bytes
    return out


def detect_region(data):
    """iNES/NES 2.0 timing bits, the same rule rerun_index.py uses."""
    if len(data) < 16 or data[:4] != b'NES\x1a':
        return 'NTSC'
    if data[7] & 0x08:  # NES 2.0
        return 'PAL' if (data[12] & 0x03) == 1 else 'NTSC'
    return 'PAL' if data[9] & 0x01 else 'NTSC'


def load_palette(path):
    """value -> (r, g, b) from fceux-palette.txt."""
    table = {}
    with open(path, encoding='ascii') as handle:
        for line in handle:
            line = line.strip()
            if not line or line.startswith('#'):
                continue
            value, r, g, b = line.split()
            table[int(value, 16)] = (int(r, 16), int(g, 16), int(b, 16))
    missing = [value for value in range(64) if value not in table]
    if missing:
        raise ValueError('%s is missing palette values: %s' % (path, missing))
    return table


def inverter(table):
    """RGB triple -> palette byte, preferring the canonical duplicate."""
    rgb_to_value = {}
    for value in range(64):
        rgb = table[value]
        keep = rgb_to_value.get(rgb)
        if keep is None:
            rgb_to_value[rgb] = value
        elif rgb in CANONICAL:
            rgb_to_value[rgb] = CANONICAL[rgb]
        elif value < keep:
            rgb_to_value[rgb] = value
    return rgb_to_value


def parse_frames(path, wanted):
    """[(frame, palette bytes or None)] for the first wanted frames."""
    frames = []
    with open(path, encoding='ascii') as handle:
        for line in handle:
            parts = line.split()
            if len(parts) < 2 or parts[0] != 'frame':
                continue
            palette = None
            if len(parts) >= 3 and len(parts[2]) == 64:
                palette = bytes.fromhex(parts[2])
            frames.append((int(parts[1]), palette))
    if len(frames) < wanted:
        raise ValueError('only %d of %d frames recorded' % (len(frames), wanted))
    return frames[:wanted]


def frame_inverter(table, fallback, palette):
    """RGB -> palette value, preferring the values live in this frame."""
    if not palette:
        return fallback, 0
    live = {}
    for value in palette:
        rgb = table[value & 0x3F]
        if rgb in live and live[rgb] != value:
            if rgb in CANONICAL:
                live[rgb] = CANONICAL[rgb]
            continue
        live[rgb] = value
    return live, len(live)


def convert(raw_path, frame_path, wanted, outdir, palette_path=DEFAULT_PALETTE,
            region=''):
    table = load_palette(palette_path)
    fallback = inverter(table)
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
    unmatched = 0
    fallback_pixels = 0
    for number in range(wanted):
        chunk = raw[number * RAW_STRIDE:(number + 1) * RAW_STRIDE]
        rgb_to_value, _live = frame_inverter(table, fallback, frames[number][1])
        indices = bytearray(PIXELS)
        for pixel in range(PIXELS):
            o = pixel * 4
            key = (chunk[o], chunk[o + 1], chunk[o + 2])
            value = rgb_to_value.get(key)
            if value is None:
                value = fallback.get(key)
                if value is not None:
                    fallback_pixels += 1
            if value is None:
                value = 0xFF
                unmatched += 1
            indices[pixel] = value
        seq += u16le(indices)
        last_index = indices

    numbers = [frame for frame, _palette in frames]
    expected = list(range(numbers[0], numbers[0] + wanted))
    if numbers != expected:
        raise ValueError('frames are not contiguous: %d..%d'
                         % (numbers[0], numbers[-1]))

    with open(os.path.join(outdir, 'frame.raw.idxseq'), 'wb') as handle:
        handle.write(seq)
    with open(os.path.join(outdir, 'frame.raw.idx'), 'wb') as handle:
        handle.write(u16le(last_index))

    with open(os.path.join(outdir, 'trace.txt'), 'w', encoding='ascii') as handle:
        handle.write('# unko trace v1\n')
        handle.write('core fceux\n')
        handle.write('frames %d\n' % wanted)
        for number, (frame, _palette) in enumerate(frames):
            chunk = seq[number * PIXELS * 2:(number + 1) * PIXELS * 2]
            handle.write('frame %d %016x\n' % (frame, fnv1a(chunk)))

    with open(os.path.join(outdir, 'info.txt'), 'w', encoding='ascii') as handle:
        if region:
            handle.write('region=%s\n' % region)
        handle.write('source=fceux\n')
        handle.write('frames=%d\n' % wanted)
        handle.write('first_frame=%d\n' % numbers[0])
        handle.write('last_frame=%d\n' % numbers[-1])
        handle.write('fallback_pixels=%d\n' % fallback_pixels)
        handle.write('unmatched_pixels=%d\n' % unmatched)

    return numbers, unmatched, fallback_pixels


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
        frames, unmatched, fallback = convert(os.path.join(outdir, 'frames.raw'),
                                              os.path.join(outdir, 'frames.txt'),
                                              wanted, outdir, region=region)
    except (OSError, ValueError) as error:
        print('fceux: %s' % error, file=sys.stderr)
        return 1

    print('fceux: %d frames, absolute %d..%d, unmatched=%d fallback=%d'
          % (len(frames), frames[0], frames[-1], unmatched, fallback))
    if unmatched:
        print('fceux: warning: %d pixels had no palette entry (written as 0xFF)'
              % unmatched, file=sys.stderr)
    return 0


if __name__ == '__main__':
    sys.exit(main(sys.argv))
