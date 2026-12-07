#!/usr/bin/env python3
"""Turn a mesen-capture.sh stdout log into ares-compatible index dumps.

Usage: mesen_capture.py <raw.log> <frames> <outdir>

Writes, in the same layout as tools/snes-oracle/ares-capture.sh:

  frame.raw.idxseq  every captured frame, u16 little-endian NES colour
                    indices (emphasis << 6 | colour), 256x240 pixels each
  frame.raw.idx      the last captured frame
  trace.txt          "frame <absolute PPU frame> <fnv1a>" per frame; the hash is
                     FNV-1a over the same u16 little-endian bytes ares hashes
  info.txt           region, frame range, unmatched and ambiguous pixel counts

Mesen's Lua host attaches a few frames after boot, so the first captured frame
is not frame 0.  The absolute frame number is recorded rather than renumbered;
mesen_compare.py aligns on it.

The Lua script emits, per frame, the 32 live palette bytes, one emphasis value
per scanline (from the $2001 write log), a dictionary of the frame's unique RGB
values and one dictionary index per pixel.  nes_emphasis.decode_frame turns
that back into the PPU's 9-bit index.
"""

import sys

import nes_emphasis

HEIGHT = nes_emphasis.HEIGHT
PIXELS = nes_emphasis.PIXELS
TABLE = nes_emphasis.default_table('mesen-palette.txt')

FNV_OFFSET = 0xCBF29CE484222325
FNV_PRIME = 0x100000001B3
MASK64 = (1 << 64) - 1


def fnv1a(data):
    value = FNV_OFFSET
    for byte in data:
        value = ((value ^ byte) * FNV_PRIME) & MASK64
    return value


def parse_log(path, wanted):
    records = []
    info = None
    with open(path, 'rb') as handle:
        for raw in handle:
            line = raw.decode('latin1').rstrip('\r\n')
            if line.startswith('MESENCAP-INFO\t'):
                info = line[len('MESENCAP-INFO\t'):]
                continue
            if not line.startswith('MESENCAP\t'):
                continue
            parts = line.split('\t')
            if len(parts) != 6:
                continue
            try:
                frame = int(parts[1])
                palette = bytes.fromhex(parts[2])
                emphasis = [int(digit, 16) for digit in parts[3]]
                dictionary = [int(value, 16) for value in parts[4].split(',') if value]
            except ValueError:
                continue
            payload = parts[5]
            if (len(palette) != 32 or len(emphasis) != HEIGHT
                    or not dictionary or len(payload) != 2 * PIXELS):
                continue
            records.append({
                'frame': frame,
                'palette': palette,
                'emphasis': emphasis,
                'dictionary': dictionary,
                'payload': payload,
            })
            if len(records) >= wanted:
                break
    return records, info


def decode(record, table):
    """9-bit indices for one captured frame plus its conversion stats."""
    dictionary = record['dictionary']
    payload = record['payload']
    pixels = [dictionary[int(payload[offset:offset + 2], 16)]
              for offset in range(0, len(payload), 2)]
    return nes_emphasis.decode_frame(table, record['palette'], pixels,
                                     lines=record['emphasis'])


def main(argv):
    if len(argv) != 4:
        print('usage: mesen_capture.py <raw.log> <frames> <outdir>', file=sys.stderr)
        return 2
    log_path = argv[1]
    try:
        wanted = int(argv[2])
    except ValueError:
        print('mesen: <frames> must be an integer', file=sys.stderr)
        return 2
    if wanted <= 0:
        print('mesen: <frames> must be positive', file=sys.stderr)
        return 2
    outdir = argv[3]

    records, info = parse_log(log_path, wanted)
    if len(records) < wanted:
        print('mesen: only %d of %d frames in %s' % (len(records), wanted, log_path),
              file=sys.stderr)
        return 1

    first = records[0]['frame']
    expected = list(range(first, first + wanted))
    got = [record['frame'] for record in records]
    if got != expected:
        print('mesen: frames are not contiguous: %s..%s' % (got[0], got[-1]),
              file=sys.stderr)
        return 1

    try:
        table = nes_emphasis.load_table(TABLE)
    except (OSError, ValueError) as error:
        print('mesen: %s' % error, file=sys.stderr)
        return 1

    seq = bytearray()
    trace = []
    unmatched = ambiguous = 0
    emphasized = 0
    last_frame = None
    for record in records:
        indices, stats = decode(record, table)
        frame_bytes = nes_emphasis.indices_to_u16(indices)
        seq += frame_bytes
        last_frame = frame_bytes
        trace.append((record['frame'], fnv1a(frame_bytes)))
        unmatched += stats['unmatched']
        ambiguous += stats['ambiguous']
        if stats['emphasis']:
            emphasized += 1

    with open('%s/frame.raw.idxseq' % outdir, 'wb') as handle:
        handle.write(seq)
    with open('%s/frame.raw.idx' % outdir, 'wb') as handle:
        handle.write(last_frame)
    with open('%s/trace.txt' % outdir, 'w', encoding='ascii') as handle:
        handle.write('# unko trace v1\n')
        handle.write('core mesen\n')
        handle.write('frames %d\n' % len(records))
        for frame, digest in trace:
            handle.write('frame %d %016x\n' % (frame, digest))
    with open('%s/info.txt' % outdir, 'w', encoding='ascii') as handle:
        if info:
            handle.write(info + '\n')
        handle.write('frames=%d\n' % len(records))
        handle.write('first_frame=%d\n' % first)
        handle.write('last_frame=%d\n' % records[-1]['frame'])
        handle.write('emphasized_frames=%d\n' % emphasized)
        handle.write('unmatched_pixels=%d\n' % unmatched)
        handle.write('ambiguous_pixels=%d\n' % ambiguous)

    print('mesen: %d frames, absolute %d..%d, unmatched=%d ambiguous=%d'
          % (len(records), first, records[-1]['frame'], unmatched, ambiguous))
    if unmatched:
        print('mesen: warning: %d pixels had no palette entry (written as 0xFFFF)'
              % unmatched, file=sys.stderr)
    return 0


if __name__ == '__main__':
    sys.exit(main(sys.argv))
