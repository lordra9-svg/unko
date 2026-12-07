#!/usr/bin/env python3
"""Decode the tight vblank-probe NROM's results.

Inputs are the read logs the oracles already produce:

  ares   ARES_PPU_READ_LOG=...       lines  f=<frame> y=<line> x=<dot> r=2 d=<byte>
  Mesen  nes_2002_read_log.lua       lines  READ <frame> <line> <dot> <byte>

or a WRAM status table (FCEUX text, Mesen S/P lines, Nestopia 2 KiB binary).
The probe reads are the last 64 $2002 reads; an ares log also contains the
one setup BIT, which is dropped.

The set transition is the last read with bit 7 clear followed by the first
read with bit 7 set; the clear transition is the reverse.  The bracket is the
distance between the two dots.  A 1-dot bracket means the event is pinned to a
single dot; a 2-dot bracket leaves the two adjacent dots unresolved, which is
the CPU's limit (a read is only schedulable on a 3-dot grid).
"""

from __future__ import annotations

import argparse
import re
import struct
import sys
from pathlib import Path

DOTS_PER_LINE = 341
NFRAMES = 64
NPHASES = 32


def _dot(line: int, dot: int) -> int:
    # Mesen reports the pre-render line as -1; it is PPU line 261.
    if line < 0:
        line = 261
    return line * DOTS_PER_LINE + dot


def ares_reads(path: Path) -> list[dict]:
    reads = []
    for text in path.read_text(errors='replace').splitlines():
        m = re.match(r'f=(\d+)\s+y=(\d+)\s+x=(\d+)\s+r=2\s+d=([0-9A-Fa-f]{2})', text)
        if not m:
            continue
        frame, line, dot, value = (int(m.group(1)), int(m.group(2)),
                                   int(m.group(3)), int(m.group(4), 16))
        reads.append({'frame': frame, 'line': line, 'dot': dot,
                      'where': _dot(line, dot), 'value': value})
    return reads[-NFRAMES:]


def mesen_reads(path: Path) -> list[dict]:
    reads = []
    for text in path.read_text(errors='replace').splitlines():
        m = re.match(r'READ\t(\d+)\t(-?\d+)\t(\d+)\t(\d+)', text)
        if not m:
            continue
        frame, line, dot, value = (int(m.group(1)), int(m.group(2)),
                                   int(m.group(3)), int(m.group(4)))
        reads.append({'frame': frame, 'line': line, 'dot': dot,
                      'where': _dot(line, dot), 'value': value})
    return reads[-NFRAMES:]


def fceux_status(path: Path) -> list[int]:
    text = path.read_text(errors='replace')
    m = re.search(r'^status\s+([0-9A-Fa-f ]+)$', text, re.M)
    if not m:
        raise ValueError(f'{path}: no status line')
    values = [int(part, 16) for part in m.group(1).split()]
    if len(values) != NFRAMES:
        raise ValueError(f'{path}: {len(values)} status entries')
    return values


def mesen_wram(path: Path) -> list[int]:
    values = {}
    for text in path.read_text(errors='replace').splitlines():
        m = re.match(r'S\t(\d+)\t(\d+)', text)
        if m:
            values[int(m.group(1))] = int(m.group(2))
    if len(values) != NFRAMES:
        raise ValueError(f'{path}: {len(values)} S entries')
    return [values[i] for i in range(NFRAMES)]


def nestopia_wram(path: Path) -> list[int]:
    data = path.read_bytes()
    if len(data) < 0x340:
        raise ValueError(f'{path}: {len(data)} bytes, need at least 0x340')
    return list(data[0x300:0x300 + NFRAMES])


def bracket(reads: list[dict], window: str):
    """Return (last_before, first_after, bracket) for a dot-bearing read log."""
    ordered = sorted(reads, key=lambda r: r['where'])
    if window == 'set':
        before = [r for r in ordered if not (r['value'] & 0x80)]
        after = [r for r in ordered if (r['value'] & 0x80)]
        if not before or not after:
            return None, None, None
        last = max(before, key=lambda r: r['where'])
        first = min(after, key=lambda r: r['where'])
    else:
        before = [r for r in ordered if (r['value'] & 0x80)]
        after = [r for r in ordered if not (r['value'] & 0x80)]
        if not before or not after:
            return None, None, None
        last = max(before, key=lambda r: r['where'])
        first = min(after, key=lambda r: r['where'])
    width = first['where'] - last['where']
    return last, first, width


def index_bracket(values: list[int], window: str):
    """Return (last_index, first_index) in probe order for a WRAM table."""
    if window == 'set':
        before = [i for i, v in enumerate(values) if not (v & 0x80)]
        after = [i for i, v in enumerate(values) if (v & 0x80)]
    else:
        before = [i for i, v in enumerate(values) if (v & 0x80)]
        after = [i for i, v in enumerate(values) if not (v & 0x80)]
    if not before or not after:
        return None, None
    return max(before), min(after)


def load(args):
    kind = args.kind
    if kind == 'ares':
        return ares_reads(Path(args.path))
    if kind == 'mesen':
        return mesen_reads(Path(args.path))
    if kind == 'fceux':
        return fceux_status(Path(args.path))
    if kind == 'mesen-wram':
        return mesen_wram(Path(args.path))
    if kind == 'nestopia':
        return nestopia_wram(Path(args.path))
    raise ValueError(kind)


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument('--kind', required=True,
                    choices=('ares', 'mesen', 'fceux', 'mesen-wram', 'nestopia'))
    ap.add_argument('--window', required=True, choices=('set', 'clear'))
    ap.add_argument('path')
    args = ap.parse_args()

    data = load(args)
    if isinstance(data, list) and data and isinstance(data[0], dict):
        last, first, width = bracket(data, args.window)
        if width is None:
            print(f'{args.kind} {args.window}: no transition in {len(data)} reads')
            return 1
        print(f'{args.kind} {args.window}: '
              f'last {last["line"]},{last["dot"]} (dot {last["where"]}) d={last["value"]:02X}, '
              f'first {first["line"]},{first["dot"]} (dot {first["where"]}) d={first["value"]:02X}, '
              f'bracket {width}')
    else:
        i0, i1 = index_bracket(data, args.window)
        if i0 is None:
            print(f'{args.kind} {args.window}: no transition in table')
            return 1
        print(f'{args.kind} {args.window}: '
              f'last index {i0} (phase {i0 // 2}{"AB"[i0 % 2]}), '
              f'first index {i1} (phase {i1 // 2}{"AB"[i1 % 2]}), '
              f'probe gap {i1 - i0}')
    return 0


if __name__ == '__main__':
    raise SystemExit(main())
