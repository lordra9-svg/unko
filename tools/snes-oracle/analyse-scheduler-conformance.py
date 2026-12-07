#!/usr/bin/env python3
"""Decode the scheduler-conformance NROM signatures.

Subtest 1 writes six 64-byte tables:

    $0300 status   the $2002 byte read at NMI handler entry
    $0340 fired    1 when the NMI was taken
    $0380 yrem     Y at NMI entry (0xFF when it was not)
    $03C0 pclo     interrupted PC low
    $0400 pchi     interrupted PC high
    $0440 seen     last poll read before the boundary

Index = frame counter; phase = index // 2 and frame = index % 2, so entries
2p and 2p+1 are the A/B pair for ladder phase p.

Inputs are the readouts the oracles already produce:

    ares-writes   ARES_WRITE_LOG lines  W <addr> <byte> pc=<pc>
    bin           2 KiB CPU work RAM (Nestopia NESTOPIA_WRAM / a raw dump)
    pairs         "<addr> <byte>" (hex) per line, for a generic Lua dump

The ares write log contains the whole run; the last write to each table
address wins.  The poll loop address is the one the generator reports
(POLL_INSTRUCTIONS[0]); pass it with --poll.
"""

from __future__ import annotations

import argparse
import re
import sys
from pathlib import Path

STATUS = 0x0300
FIRED = 0x0340
YREM = 0x0380
PCLO = 0x03C0
PCHI = 0x0400
SEEN = 0x0440
NFRAMES = 64
NITER = 64

# The shared poll loop: LDA $2002 (3), STA zp (2), DEY (1), BNE (2), RTS (1).
POLL_LAYOUT = (0, 3, 5, 6, 8)
POLL_NAMES = ('LDA', 'STA', 'DEY', 'BNE', 'RTS')


def load_ares_writes(path: Path) -> bytearray:
    wram = bytearray(0x800)
    for line in path.read_text(errors='replace').splitlines():
        m = re.match(r'W ([0-9A-Fa-f]{4}) ([0-9A-Fa-f]{2})', line)
        if not m:
            continue
        addr = int(m.group(1), 16)
        if STATUS <= addr < SEEN + 0x40:
            wram[addr] = int(m.group(2), 16)
    return wram


def load_bin(path: Path) -> bytearray:
    data = path.read_bytes()
    if len(data) < 0x480:
        raise ValueError(f'{path}: {len(data)} bytes, need at least 0x480')
    wram = bytearray(0x800)
    wram[:len(data)] = data[:0x800]
    return wram


def load_pairs(path: Path) -> bytearray:
    wram = bytearray(0x800)
    for line in path.read_text(errors='replace').splitlines():
        m = re.match(r'\s*([0-9A-Fa-f]{4})[:\s]+([0-9A-Fa-f]{2})\s*$', line)
        if not m:
            continue
        wram[int(m.group(1), 16)] = int(m.group(2), 16)
    return wram


LOADERS = {'ares-writes': load_ares_writes, 'bin': load_bin,
           'pairs': load_pairs}


def poll_name(pc: int, poll: int) -> str:
    for offset, name in zip(POLL_LAYOUT, POLL_NAMES):
        if pc == poll + offset:
            return name
    return 'outside'


def decode(wram: bytearray, poll: int) -> list:
    entries = []
    for index in range(NFRAMES):
        fired = wram[FIRED + index]
        yrem = wram[YREM + index]
        pc = (wram[PCHI + index] << 8) | wram[PCLO + index]
        entries.append({
            'index': index,
            'phase': index // 2,
            'frame': index % 2,
            'status': wram[STATUS + index],
            'fired': fired,
            'yrem': yrem if fired else None,
            'iteration': (NITER - yrem) if fired else None,
            'pc': pc if fired else None,
            'ins': poll_name(pc, poll) if fired else '-',
            'seen': wram[SEEN + index],
        })
    return entries


def format_table(entries: list) -> str:
    lines = ['idx ph fr fired status yrem it  pc     ins     seen',
             '--- -- -- ----- ------ ---- --  ----   ------  ----']
    for e in entries:
        it = '-' if e['iteration'] is None else str(e['iteration'])
        pc = '----' if e['pc'] is None else f"{e['pc']:04X}"
        lines.append(
            f"{e['index']:3d} {e['phase']:2d} {e['frame']}  {e['fired']:5d} "
            f"{e['status']:02X}     {e['yrem'] if e['yrem'] is not None else 0xFF:02X}  "
            f"{it:>3s} {pc}   {e['ins']:6s}  {e['seen']:02X}")
    return '\n'.join(lines)


def summarise(entries: list) -> dict:
    fired = [e for e in entries if e['fired']]
    suppressed = [e for e in entries if not e['fired']]
    inside = [e for e in fired if e['ins'] != 'outside']
    return {
        'fired': len(fired),
        'suppressed': len(suppressed),
        'inside_loop': len(inside),
        'outside_loop': len(fired) - len(inside),
        'iterations': sorted({e['iteration'] for e in inside}),
        'seen_80': sum(1 for e in fired if e['seen'] == 0x80),
        'status_80': sum(1 for e in fired if e['status'] & 0x80),
    }


def main(argv=None) -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument('--kind', required=True, choices=sorted(LOADERS))
    ap.add_argument('--poll', type=lambda s: int(s, 0), default=0xC121,
                    help='address of the shared LDA $2002 (default 0xC121)')
    ap.add_argument('--summary', action='store_true',
                    help='print the summary instead of the per-entry table')
    ap.add_argument('path')
    args = ap.parse_args(argv)

    wram = LOADERS[args.kind](Path(args.path))
    entries = decode(wram, args.poll)
    if args.summary:
        print(summarise(entries))
    else:
        print(format_table(entries))
    return 0


if __name__ == '__main__':
    raise SystemExit(main())
