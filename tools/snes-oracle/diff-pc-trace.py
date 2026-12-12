#!/usr/bin/env python3
"""Canonicalising S-CPU trace diff: unko `PC_TRACE` vs ares `ARES_PC_TRACE`.

The two harnesses already write the same per-step state in two formats:

    ours   <clock> BB:PPPP d=DDDD b=BB a=AAAA x=XXXX y=YYYY   (uppercase)
    ares   BBPPPP d=dddd b=bb a=aaaa x=xxxx y=yyyy            (lowercase, no clock)

A line-by-line diff cannot get past the first polling loop.  A wait loop such as

    C3:00CE  CMP $2140
    C3:00D1  BNE $00CE

legitimately runs a different number of iterations in the two cores (the S-SMP
echoes at a different phase, an interrupt lands at a different instruction), and
one extra iteration shifts every following line, so the first difference is the
loop rather than any real divergence.

Both streams are therefore canonicalised first: every cycle of period 1-3
instructions that repeats back to back collapses to a single iteration.

  * Loop identity is the **PC only**, whatever --key says.  A poll loop's
    registers change with every iteration (the byte read, the counter), so a
    collapse keyed on registers would never fire.  The first iteration's
    registers are the ones kept, which is what makes "same path, different
    data" a decidable question afterwards.
  * The scan is greedy and left to right, so the canonical form is
    deterministic: at each position the shortest period 1-3 that repeats at
    least twice wins and the whole run is consumed once.
  * Straight-line code is unaffected: two consecutive identical PCs (period 1)
    or a repeated 2-3 instruction block can only occur through a branch, since
    the PC advances with every instruction.

After the collapse the streams are compared element by element on --key:

    --key pc            "different path": the canonical instruction sequence
                        differs, i.e. the cores executed different code
    --key pc+registers  "same path, different data": the path agrees but
                        D/B/A/X/Y differs at a matched instruction

The report gives the canonical length of each side, the first canonical index
that differs, --context canonical instructions either side of it with full
registers, and whether (and where) the streams re-align afterwards.

Appended and truncated files
----------------------------
`snes-info` appends to an existing `PC_TRACE` path, so capturing twice into the
same file silently concatenates two runs and the second run's clock column jumps
backwards.  That is a hard error by default; pass `--appended last` to keep the
final run instead.  A file cut mid-line by a killed writer drops the partial last
line and says so.  ares' trace has no clock column and its take limit truncates
silently, so a short ares file is only visible as a shorter stream; the report
states that.

Exit status: 0 = canonical streams equal, 1 = divergence, 2 = unusable input.

Examples:

    tools/snes-oracle/diff-pc-trace.py ours.trace ares.trace
    tools/snes-oracle/diff-pc-trace.py ours.trace ares.trace --key pc+registers
    tools/snes-oracle/diff-pc-trace.py ours.trace ares.trace --appended last
"""
from __future__ import annotations

import argparse
import re
import sys
from pathlib import Path

# Field order inside an Insn tuple.
CLOCK, PC, D, B, A, X, Y = range(7)

OURS_LINE = re.compile(
    r'^(\d+)\s+([0-9A-Fa-f]{2}):([0-9A-Fa-f]{4})\s+'
    r'd=([0-9A-Fa-f]{1,4})\s+b=([0-9A-Fa-f]{1,2})\s+'
    r'a=([0-9A-Fa-f]{1,4})\s+x=([0-9A-Fa-f]{1,4})\s+y=([0-9A-Fa-f]{1,4})'
    r'(?:\s+s=[0-9A-Fa-f]{1,4}\s+p=[0-9A-Fa-f]{1,2})?\s*$',
    re.IGNORECASE,
)
ARES_LINE = re.compile(
    r'^([0-9A-Fa-f]{6})\s+'
    r'd=([0-9A-Fa-f]{1,4})\s+b=([0-9A-Fa-f]{1,2})\s+'
    r'a=([0-9A-Fa-f]{1,4})\s+x=([0-9A-Fa-f]{1,4})\s+y=([0-9A-Fa-f]{1,4})'
    r'(?:\s+s=[0-9A-Fa-f]{1,4}\s+p=[0-9A-Fa-f]{1,2})?\s*$',
    re.IGNORECASE,
)

# ares runs two power-on steps our core does not: a reset fetch at $00:0000 and
# a duplicated $00:8004.  Dropping both leaves the streams starting at the same
# instruction ($00:8004 on both sides, measured).
ARES_POWER_ON = (0x000000, 0x008004)


class TraceError(Exception):
    """The input cannot be compared; the message says what to do about it."""


def parse_ours(path: Path, appended: str = 'fail') -> tuple[list[tuple], str]:
    """Read a unko PC_TRACE file.  Returns (insns, note); note is '' or a
    description of the appended/truncated handling that was applied."""
    insns: list[tuple] = []
    jumps: list[tuple[int, int, int]] = []  # (insn index of the restart, prev, new)
    bad: list[int] = []
    previous = None
    total = 0

    with open(path, encoding='utf-8', errors='replace') as handle:
        for lineno, text in enumerate(handle, 1):
            total = lineno
            match = OURS_LINE.match(text)
            if not match:
                if text.strip():
                    bad.append(lineno)
                continue
            clock = int(match.group(1))
            pc = (int(match.group(2), 16) << 16) | int(match.group(3), 16)
            if previous is not None and clock <= previous:
                jumps.append((len(insns), previous, clock))
            previous = clock
            insns.append((
                clock,
                pc,
                int(match.group(4), 16),
                int(match.group(5), 16),
                int(match.group(6), 16),
                int(match.group(7), 16),
                int(match.group(8), 16),
            ))

    if bad and bad != [total]:
        raise TraceError(
            f'{path}: line {bad[0]} is not a PC_TRACE line '
            "('<clock> BB:PPPP d=.. b=.. a=.. x=.. y=..'); refusing a partially "
            'parsed trace'
        )
    note = f'dropped a partial last line ({total})' if bad else ''

    if jumps:
        where = jumps[-1][0]
        detail = ', '.join(
            f'insn {index + 1} (clock {new} after {old})' for index, old, new in jumps
        )
        if appended == 'fail':
            raise TraceError(
                f'{path}: the clock column jumps backwards at {detail}: the file is '
                f'{total} lines but one run is only {where} instructions, so two '
                'captures were appended to the same path. Re-capture into a fresh '
                'path, or pass --appended last to use the final run'
            )
        insns = insns[where:]
        note = (
            f'{len(jumps)} appended run(s) dropped ({detail}); using the final run, '
            f'{len(insns)} lines'
        )

    if not insns:
        raise TraceError(f'{path}: no PC_TRACE instructions found')
    return insns, note


def parse_ares(path: Path) -> tuple[list[tuple], int]:
    """Read an ares ARES_PC_TRACE file.  Returns (insns, dropped power-on count)."""
    insns: list[tuple] = []
    bad: list[int] = []
    total = 0

    with open(path, encoding='utf-8', errors='replace') as handle:
        for lineno, text in enumerate(handle, 1):
            total = lineno
            match = ARES_LINE.match(text)
            if not match:
                if text.strip():
                    bad.append(lineno)
                continue
            insns.append((
                None,
                int(match.group(1), 16),
                int(match.group(2), 16),
                int(match.group(3), 16),
                int(match.group(4), 16),
                int(match.group(5), 16),
                int(match.group(6), 16),
            ))

    if bad and bad != [total]:
        raise TraceError(
            f'{path}: line {bad[0]} is not an ARES_PC_TRACE line '
            "('BBPPPP d=.. b=.. a=.. x=.. y=..'); refusing a partially parsed trace"
        )
    if not insns:
        raise TraceError(f'{path}: no ARES_PC_TRACE instructions found')

    dropped = 0
    while dropped < len(insns) and insns[dropped][PC] == ARES_POWER_ON[0]:
        dropped += 1
    while (
        dropped + 1 < len(insns)
        and insns[dropped][PC] == ARES_POWER_ON[1]
        and insns[dropped + 1][PC] == ARES_POWER_ON[1]
    ):
        dropped += 1
    return insns[dropped:], dropped


def canonicalise(insns: list[tuple], max_period: int = 3) -> list[tuple[int, tuple]]:
    """Collapse repeated 1..max_period-instruction cycles to one iteration.

    Returns (raw index, insn) pairs so a canonical index can be reported as the
    trace line it came from.  Loop identity is the PC only: see the module
    docstring for why registers must not take part in the collapse.
    """
    pcs = [insn[PC] for insn in insns]
    count = len(pcs)
    out: list[tuple[int, tuple]] = []
    index = 0

    while index < count:
        period = 0
        for candidate in range(1, max_period + 1):
            if (
                index + 2 * candidate <= count
                and pcs[index:index + candidate]
                == pcs[index + candidate:index + 2 * candidate]
            ):
                period = candidate
                break
        if not period:
            out.append((index, insns[index]))
            index += 1
            continue

        repeats = 2
        block = pcs[index:index + period]
        while (
            index + (repeats + 1) * period <= count
            and block == pcs[index + repeats * period:index + (repeats + 1) * period]
        ):
            repeats += 1

        for offset in range(period):
            out.append((index + offset, insns[index + offset]))
        index += repeats * period

    return out


def comparison_key(insn: tuple, key: str) -> tuple:
    if key == 'pc':
        return (insn[PC],)
    return (insn[PC], insn[D], insn[B], insn[A], insn[X], insn[Y])


def format_insn(insn: tuple) -> str:
    pc = insn[PC]
    text = (
        f'{pc >> 16:02X}:{pc & 0xFFFF:04X} d={insn[D]:04X} b={insn[B]:02X} '
        f'a={insn[A]:04X} x={insn[X]:04X} y={insn[Y]:04X}'
    )
    if insn[CLOCK] is not None:
        text += f' c={insn[CLOCK]}'
    return text


def find_resync(
    ours: list[tuple], ares: list[tuple], start: int, scan: int, run: int
) -> tuple[int, int] | None:
    """Smallest skip pair (ours, ares) at or after `start` where the streams
    match for `run` canonical instructions again.  (0, 0) is excluded: it is the
    divergence itself."""
    ours_len, ares_len = len(ours), len(ares)
    for total in range(0, 2 * scan + 1):
        for skip_ours in range(0, total + 1):
            skip_ares = total - skip_ours
            if skip_ours == 0 and skip_ares == 0:
                continue
            i, j = start + skip_ours, start + skip_ares
            if i + run > ours_len or j + run > ares_len:
                continue
            if ours[i] != ares[j]:
                continue
            if ours[i:i + run] == ares[j:j + run]:
                return (i, j)
    return None


def report(args: argparse.Namespace) -> int:
    ours_path = Path(args.ours)
    ares_path = Path(args.ares)

    ours, ours_note = parse_ours(ours_path, args.appended)
    ares, ares_dropped = parse_ares(ares_path)

    print(f'ours  {ours_path}')
    print(f'      {len(ours)} instructions, clocks {ours[0][CLOCK]}..{ours[-1][CLOCK]}')
    if ours_note:
        print(f'      {ours_note}')
    print(f'ares  {ares_path}')
    print(
        f'      {len(ares) + ares_dropped} instructions, '
        f'{ares_dropped} power-on entries dropped, {len(ares)} compared'
    )
    print('      (no clock column, so a take-limit truncation is not detectable here)')

    ours_canonical = canonicalise(ours, args.max_period)
    ares_canonical = canonicalise(ares, args.max_period)
    ours_keys = [comparison_key(insn, args.key) for _, insn in ours_canonical]
    ares_keys = [comparison_key(insn, args.key) for _, insn in ares_canonical]

    print('')
    print(f'key             {args.key}')
    print(f'canonical ours  {len(ours_canonical)} (from {len(ours)} instructions)')
    print(f'canonical ares  {len(ares_canonical)} (from {len(ares)} instructions)')

    common = min(len(ours_keys), len(ares_keys))
    first = next((i for i in range(common) if ours_keys[i] != ares_keys[i]), None)

    print('')
    if first is None and len(ours_keys) == len(ares_keys):
        print('result          identical canonical streams')
        return 0

    if first is None:
        first = common
        print(f'result          canonical streams agree for {common} instructions, '
              'then one side ends')
        for side, canonical in (
            ('ours', ours_canonical),
            ('ares', ares_canonical),
        ):
            for index in range(first, min(first + args.context, len(canonical))):
                print(f'  extra {side} [{index}] raw line '
                      f'{canonical[index][0] + 1} {format_insn(canonical[index][1])}')
        print('')
        print('resync          not applicable: one stream is a strict prefix of the other')
        return 1

    print(f'first difference at canonical index {first}')
    print(f'  ours raw line {ours_canonical[first][0] + 1}')
    print(f'  ares raw line {ares_canonical[first][0] + 1}')

    low = max(0, first - args.context)
    high = min(common, first + args.context + 1)
    print('')
    print(f'context (canonical {low}..{high - 1}, ">" marks the divergence)')
    for index in range(low, high):
        marker = '>' if index == first else ' '
        state = 'diff' if ours_keys[index] != ares_keys[index] else 'same'
        print(f'{marker} {index} {state} ours {format_insn(ours_canonical[index][1])}')
        print(f'  {index} {state} ares {format_insn(ares_canonical[index][1])}')

    print('')
    resync = find_resync(ours_keys, ares_keys, first, args.resync_scan, args.resync_run)
    if resync is None:
        print(f'resync          none within {args.resync_scan} canonical instructions '
              f'(a run of {args.resync_run} was needed)')
    else:
        i, j = resync
        print(f'resync          ours {i} / ares {j}: skipped {i - first} ours and '
              f'{j - first} ares instructions, then {args.resync_run} matched')
        print(f'  ours raw line {ours_canonical[i][0] + 1}: '
              f'{format_insn(ours_canonical[i][1])}')
        print(f'  ares raw line {ares_canonical[j][0] + 1}: '
              f'{format_insn(ares_canonical[j][1])}')
        following = min(args.context, len(ours_keys) - i, len(ares_keys) - j)
        for offset in range(following):
            print(f'  +{offset} ours {format_insn(ours_canonical[i + offset][1])}')
            print(f'      ares {format_insn(ares_canonical[j + offset][1])}')

    return 1


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        description='Canonicalising PC trace diff (unko PC_TRACE vs ares ARES_PC_TRACE).',
        epilog='Exit status: 0 identical, 1 divergence, 2 unusable input.',
    )
    parser.add_argument('ours', help='unko PC_TRACE file (with a clock column)')
    parser.add_argument('ares', help='ares ARES_PC_TRACE file (no clock column)')
    parser.add_argument(
        '--key',
        choices=('pc', 'pc+registers'),
        default='pc',
        help='what the comparison keys on: "pc" asks whether the cores took the '
             'same path; "pc+registers" asks whether the path and the register '
             'file agree (default: pc)',
    )
    parser.add_argument(
        '--context',
        type=int,
        default=20,
        help='canonical instructions to print either side of the divergence '
             '(default: 20)',
    )
    parser.add_argument(
        '--max-period',
        type=int,
        default=3,
        help='longest repeated cycle to collapse; the documented method uses 3 '
             '(default: 3)',
    )
    parser.add_argument(
        '--appended',
        choices=('fail', 'last'),
        default='fail',
        help='what to do when the clock column jumps backwards, i.e. two runs '
             'were appended to one file: "fail" with a message (default) or take '
             'the final run',
    )
    parser.add_argument(
        '--resync-scan',
        type=int,
        default=512,
        help='how far past the divergence to look for a re-alignment (default: 512)',
    )
    parser.add_argument(
        '--resync-run',
        type=int,
        default=32,
        help='matched canonical instructions that count as a re-alignment '
             '(default: 32)',
    )
    return parser


def main(argv: list[str] | None = None) -> int:
    args = build_parser().parse_args(argv)
    if (
        args.context < 0
        or args.max_period < 1
        or args.resync_scan < 0
        or args.resync_run < 1
    ):
        print('diff-pc-trace: --context/--max-period/--resync-scan/--resync-run '
              'out of range', file=sys.stderr)
        return 2
    try:
        return report(args)
    except TraceError as error:
        print(f'diff-pc-trace: {error}', file=sys.stderr)
        return 2


if __name__ == '__main__':
    sys.exit(main())