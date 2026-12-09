#!/usr/bin/env python3
"""Turn a mesen-snes-capture.sh stdout log into an ares-geometry RGBA frame.

Usage: mesen_snes_capture.py <raw.log> <frames> <outdir>

Writes, in the layout the SNES comparison already uses:

  frame.raw   the last captured frame as RGBA8 in ares canvas geometry
              (564x242 NTSC / 564x288 PAL), visible picture at the crop the
              ares capture uses ((26,9) / (22,29), horizontal scale 2)
  trace.txt   "frame <ares frame> <fnv1a>" per frame; the hash is FNV-1a over
              the same full RGBA canvas ares hashes, so the two traces align
              by content when the emulation agrees
  info.txt    region, Mesen label range, ares frame range, geometry

Mesen's Lua host reports the first rendered frame as label -1 (frameCount is 0
at the first endFrame), so a Mesen label f is ares/unko frame f+1.  The trace
therefore records label+1; info.txt keeps the raw labels.

The Lua stream carries, per frame, the region, the overscan flag, the buffer
size, a dictionary of the frame's unique RGB values and one 4-hex-digit index
per pixel.  A raw integer dump of a 512x478 frame is too large to stream; the
dictionary keeps the common case small while allowing SNES mid-frame palette
changes to exceed 256 colours.
"""

import sys

# ares canvas geometry, measured against ares at 120/500 frames (2026-12-09):
#   NTSC 564x242, visible 224 lines at (26,9), each unko pixel is two columns
#   PAL  564x288, visible 224 lines at (22,29)
CANVAS = {
    'ntsc': (564, 242, 26, 9),
    'pal': (564, 288, 22, 29),
}
# Mesen's 256x239 PPU buffer centres the 224-line picture at rows 7..230 when
# the game has overscan off; rows 0..6 and 231..238 are blank padding.
VISIBLE_TOP = 7
VISIBLE_HEIGHT = 224
INDEX_DIGITS = 4

FNV_OFFSET = 0xCBF29CE484222325
FNV_PRIME = 0x100000001B3
MASK64 = (1 << 64) - 1


def fnv1a(data):
    value = FNV_OFFSET
    for byte in data:
        value = ((value ^ byte) * FNV_PRIME) & MASK64
    return value


def region_key(region):
    key = str(region).strip().lower()
    if key in ('ntsc', 'pal'):
        return key
    raise ValueError('unknown region %r (expected Ntsc or Pal)' % (region,))


def parse_log(path, wanted):
    records = []
    info = None
    with open(path, 'rb') as handle:
        for raw in handle:
            line = raw.decode('latin1').rstrip('\r\n')
            if line.startswith('MESENSNES-INFO\t'):
                info = line[len('MESENSNES-INFO\t'):]
                continue
            if not line.startswith('MESENSNES\t'):
                continue
            parts = line.split('\t')
            if len(parts) != 8:
                continue
            try:
                frame = int(parts[1])
                overscan = parts[3] == '1'
                width = int(parts[4])
                height = int(parts[5])
                dictionary = [int(value, 16) for value in parts[6].split(',') if value]
            except ValueError:
                continue
            payload = parts[7]
            if (not dictionary or width <= 0 or height <= 0
                    or len(payload) != INDEX_DIGITS * width * height):
                continue
            records.append({
                'frame': frame,
                'region': parts[2],
                'overscan': overscan,
                'width': width,
                'height': height,
                'dictionary': dictionary,
                'payload': payload,
            })
            if len(records) >= wanted:
                break
    return records, info


def reconstruct_canvas(record):
    """RGBA8 ares canvas for one captured frame."""
    key = region_key(record['region'])
    cw, ch, x0, y0 = CANVAS[key]
    width = record['width']
    height = record['height']
    if width != 256 or height != 239:
        raise ValueError(
            'unsupported Mesen geometry %dx%d (only 256x239 non-hires is '
            'aligned; hi-res 512x478 needs a separate crop)' % (width, height))
    if record['overscan']:
        raise ValueError(
            'overscan frame: Mesen draws 239 lines at rows 0..238, which this '
            'capture does not align to the ares canvas')

    lut = [bytes(((value >> 16) & 0xFF, (value >> 8) & 0xFF, value & 0xFF, 0xFF))
           for value in record['dictionary']]
    raw = bytes.fromhex(record['payload'])
    # The 4-hex index is big-endian; the common case fits in one byte.
    if max(raw[0::2]) == 0:
        slots = raw[1::2]
    else:
        slots = [(raw[i] << 8) | raw[i + 1] for i in range(0, len(raw), 2)]

    canvas = bytearray(b'\x00\x00\x00\xff' * (cw * ch))
    for y in range(VISIBLE_HEIGHT):
        base = (VISIBLE_TOP + y) * width
        row = b''.join(lut[slot] for slot in slots[base:base + width])
        doubled = bytearray(width * 8)
        doubled[0::8] = row[0::4]
        doubled[1::8] = row[1::4]
        doubled[2::8] = row[2::4]
        doubled[3::8] = row[3::4]
        doubled[4::8] = row[0::4]
        doubled[5::8] = row[1::4]
        doubled[6::8] = row[2::4]
        doubled[7::8] = row[3::4]
        offset = ((y0 + y) * cw + x0) * 4
        canvas[offset:offset + len(doubled)] = doubled
    return bytes(canvas)


def main(argv):
    if len(argv) != 4:
        print('usage: mesen_snes_capture.py <raw.log> <frames> <outdir>',
              file=sys.stderr)
        return 2
    log_path = argv[1]
    try:
        wanted = int(argv[2])
    except ValueError:
        print('mesen-snes: <frames> must be an integer', file=sys.stderr)
        return 2
    if wanted <= 0:
        print('mesen-snes: <frames> must be positive', file=sys.stderr)
        return 2
    outdir = argv[3]

    records, info = parse_log(log_path, wanted)
    if len(records) < wanted:
        print('mesen-snes: only %d of %d frames in %s'
              % (len(records), wanted, log_path), file=sys.stderr)
        return 1

    first = records[0]['frame']
    expected = list(range(first, first + wanted))
    got = [record['frame'] for record in records]
    if got != expected:
        print('mesen-snes: frames are not contiguous: %s..%s'
              % (got[0], got[-1]), file=sys.stderr)
        return 1

    canvases = []
    trace = []
    for record in records:
        try:
            canvas = reconstruct_canvas(record)
        except ValueError as error:
            print('mesen-snes: frame %d: %s' % (record['frame'], error),
                  file=sys.stderr)
            return 1
        canvases.append(canvas)
        trace.append((record['frame'] + 1, fnv1a(canvas)))

    with open('%s/frame.raw' % outdir, 'wb') as handle:
        handle.write(canvases[-1])
    with open('%s/trace.txt' % outdir, 'w', encoding='ascii') as handle:
        handle.write('# unko trace v1\n')
        handle.write('core mesen-snes\n')
        handle.write('frames %d\n' % len(records))
        for frame, digest in trace:
            handle.write('frame %d %016x\n' % (frame, digest))
    with open('%s/info.txt' % outdir, 'w', encoding='ascii') as handle:
        if info:
            handle.write(info + '\n')
        region = region_key(records[0]['region'])
        cw, ch, x0, y0 = CANVAS[region]
        handle.write('frames=%d\n' % len(records))
        handle.write('mesen_first_frame=%d\n' % first)
        handle.write('mesen_last_frame=%d\n' % records[-1]['frame'])
        handle.write('frame_offset=1\n')
        handle.write('first_frame=%d\n' % trace[0][0])
        handle.write('last_frame=%d\n' % trace[-1][0])
        handle.write('region=%s\n' % region.upper())
        handle.write('canvas=%dx%d\n' % (cw, ch))
        handle.write('crop=%d,%d\n' % (x0, y0))
        handle.write('width=%d\n' % records[0]['width'])
        handle.write('height=%d\n' % records[0]['height'])
        handle.write('overscan=%d\n' % (1 if records[0]['overscan'] else 0))

    print('mesen-snes: %d frames, Mesen %d..%d -> ares %d..%d'
          % (len(records), first, records[-1]['frame'],
             trace[0][0], trace[-1][0]))
    return 0


if __name__ == '__main__':
    sys.exit(main(sys.argv))
