#!/usr/bin/env python3
"""Turn a mesen-capture.sh stdout log into ares-compatible index dumps.

Usage: mesen_capture.py <raw.log> <frames> <outdir>

Writes, in the same layout as tools/snes-oracle/ares-capture.sh:

  frame.raw.idxseq  every captured frame, u16 little-endian NES palette
                    indices, 256x240 pixels each
  frame.raw.idx     the last captured frame
  trace.txt         "frame <absolute PPU frame> <fnv1a>" per frame; the hash is
                    FNV-1a over the same u16 little-endian bytes ares hashes,
                    and the absolute frame is Mesen's own frameCount - 1

Mesen's Lua host attaches a few frames after boot, so the first captured frame
is not frame 0.  The absolute frame number is recorded rather than renumbered;
mesen_compare.py aligns on it.
"""

import sys

WIDTH = 256
HEIGHT = 240
PIXELS = WIDTH * HEIGHT

FNV_OFFSET = 0xCBF29CE484222325
FNV_PRIME = 0x100000001B3
MASK64 = (1 << 64) - 1


def fnv1a(data):
    value = FNV_OFFSET
    for byte in data:
        value = ((value ^ byte) * FNV_PRIME) & MASK64
    return value


def u16le(index_bytes):
    out = bytearray(2 * len(index_bytes))
    out[0::2] = index_bytes
    return out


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
            if len(parts) != 4:
                continue
            try:
                frame = int(parts[1])
                unmatched = int(parts[2])
            except ValueError:
                continue
            payload = parts[3]
            if len(payload) != 2 * PIXELS:
                continue
            records.append((frame, unmatched, bytes.fromhex(payload)))
            if len(records) >= wanted:
                break
    return records, info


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

    first = records[0][0]
    expected = list(range(first, first + wanted))
    got = [record[0] for record in records]
    if got != expected:
        print('mesen: frames are not contiguous: %s..%s' % (got[0], got[-1]),
              file=sys.stderr)
        return 1

    unmatched = sum(record[1] for record in records)
    bad = sum(1 for record in records for value in record[2] if value > 0x3F and value != 0xFF)

    seq = bytearray()
    for _frame, _unmatched, pixels in records:
        seq += u16le(pixels)
    with open('%s/frame.raw.idxseq' % outdir, 'wb') as handle:
        handle.write(seq)
    with open('%s/frame.raw.idx' % outdir, 'wb') as handle:
        handle.write(u16le(records[-1][2]))

    with open('%s/trace.txt' % outdir, 'w', encoding='ascii') as handle:
        handle.write('# unko trace v1\n')
        handle.write('core mesen\n')
        handle.write('frames %d\n' % len(records))
        for frame, _unmatched, pixels in records:
            handle.write('frame %d %016x\n' % (frame, fnv1a(u16le(pixels))))

    with open('%s/info.txt' % outdir, 'w', encoding='ascii') as handle:
        if info:
            handle.write(info + '\n')
        handle.write('frames=%d\n' % len(records))
        handle.write('first_frame=%d\n' % first)
        handle.write('last_frame=%d\n' % records[-1][0])
        handle.write('unmatched_pixels=%d\n' % unmatched)

    print('mesen: %d frames, absolute %d..%d, unmatched=%d'
          % (len(records), first, records[-1][0], unmatched))
    if unmatched:
        print('mesen: warning: %d pixels had no palette entry (written as 0xFF)'
              % unmatched, file=sys.stderr)
    if bad:
        print('mesen: warning: %d indices are neither 0..63 nor 0xFF' % bad,
              file=sys.stderr)
    return 0


if __name__ == '__main__':
    sys.exit(main(sys.argv))
