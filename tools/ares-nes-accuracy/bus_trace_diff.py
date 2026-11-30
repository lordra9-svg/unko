#!/usr/bin/env python3
"""Compare two NES CPU bus traces and report the first divergence.

Both ``unko trace --trace-bus`` and the ares ``ARES_READ_LOG`` probe emit one
record per CPU bus access::

    R 8000 78 pc=8000
    W 2000 10 pc=8004

unko logs both reads and writes; the ares probe logs reads, and newer patch
builds can log writes too.  When only one side logs writes, pass
``--reads-only`` to drop every ``W`` record from both traces before comparing
and report how many were skipped.

The ``pc`` field does **not** mean the same thing in the two engines: unko logs
the instruction PC, while ares logs the address the bus was accessing.  It is
therefore excluded from comparison unless ``--check-pc`` is given.

Usage:
    bus_trace_diff.py [first] [options] LEFT RIGHT
    bus_trace_diff.py summary [options] LEFT RIGHT

``LEFT`` is normally the ares trace and ``RIGHT`` the unko trace.

Exit status: 0 identical after ignores, 1 divergence, 2 malformed input.
"""

import argparse
import os
import re
import sys
from collections import Counter
from dataclasses import dataclass
from typing import Optional

DEFAULT_ANCHOR = 0xFFFC
DEFAULT_MAX_LINES = 2_000_000
WINDOW = 3

LINE_RE = re.compile(
    r'^(?P<kind>[RW])[ \t]+'
    r'(?P<addr>[0-9A-Fa-f]{4})[ \t]+'
    r'(?P<value>[0-9A-Fa-f]{2})'
    r'(?:[ \t]+pc=(?P<pc>[0-9A-Fa-f]{4}))?[ \t]*$'
)


class TraceError(Exception):
    """A trace file could not be read or contained a malformed line."""

    def __init__(self, message, path=None, lineno=None):
        super().__init__(message)
        self.message = message
        self.path = path
        self.lineno = lineno


@dataclass(frozen=True)
class Record:
    kind: str
    addr: int
    value: int
    pc: Optional[int]
    raw: str
    lineno: int


def parse_addr(text):
    """Parse a hex address, accepting ``$2002``, ``0x2002`` and ``2002``."""
    value = str(text).strip()
    if value.startswith('$'):
        value = value[1:]
    elif value[:2].lower() == '0x':
        value = value[2:]
    return int(value, 16)


def read_trace(path, max_lines=DEFAULT_MAX_LINES):
    """Read *path* into a list of :class:`Record` (blank lines skipped)."""
    records = []
    try:
        handle = open(path, 'r', encoding='utf-8', errors='replace')
    except OSError as error:
        raise TraceError(f'cannot read {path}: {error}', path=path) from error
    with handle:
        for lineno, raw in enumerate(handle, 1):
            line = raw.rstrip('\n').rstrip('\r')
            if not line.strip():
                continue
            match = LINE_RE.match(line)
            if match is None:
                raise TraceError(
                    f'unrecognised trace line (want "R|W ADDR VALUE [pc=PC]"): '
                    f'{line!r}', path, lineno)
            records.append(Record(
                kind=match.group('kind').upper(),
                addr=int(match.group('addr'), 16),
                value=int(match.group('value'), 16),
                pc=(int(match.group('pc'), 16)
                    if match.group('pc') is not None else None),
                raw=line,
                lineno=lineno,
            ))
            if len(records) > max_lines:
                raise TraceError(
                    f'trace exceeds --max-lines {max_lines}', path, lineno)
    return records


def filter_records(records, ignored_addr):
    """Drop records whose address is in *ignored_addr*; return (kept, skipped)."""
    kept = []
    skipped = 0
    for record in records:
        if record.addr in ignored_addr:
            skipped += 1
        else:
            kept.append(record)
    return kept, skipped


def filter_reads(records):
    """Drop ``W`` records; return (kept, skipped)."""
    kept = [record for record in records if record.kind == 'R']
    return kept, len(records) - len(kept)


def filtered_index(records, raw_index, ignored_addr):
    """Index in the filtered list of the first kept record at/after *raw_index*."""
    return sum(1 for record in records[:raw_index]
               if record.addr not in ignored_addr)


def find_anchor(records, address):
    """Return the raw index of the first ``R`` to *address*, or ``None``."""
    for index, record in enumerate(records):
        if record.kind == 'R' and record.addr == address:
            return index
    return None


def records_equal(left, right, ignored_value, check_pc):
    """True when two aligned records match under the active comparison rules."""
    if left.kind != right.kind or left.addr != right.addr:
        return False
    if left.addr not in ignored_value and left.value != right.value:
        return False
    if check_pc and left.pc != right.pc:
        return False
    return True


def describe_difference(left, right, ignored_value, check_pc):
    """One-line human description of why two records differ."""
    if left is None:
        return 'left stream ended'
    if right is None:
        return 'right stream ended'
    if left.kind != right.kind:
        return f'kind {left.kind} vs {right.kind}'
    if left.addr != right.addr:
        return f'addr {left.addr:04X} vs {right.addr:04X}'
    if left.addr not in ignored_value and left.value != right.value:
        return f'value {left.value:02X} vs {right.value:02X}'
    if check_pc and left.pc != right.pc:
        return (f'pc {left.pc:04X} vs {right.pc:04X}'
                if left.pc is not None and right.pc is not None
                else f'pc {left.pc} vs {right.pc}')
    return 'records differ'


def align(left, right, start_left, start_right):
    """Return the aligned tails and their starting original line numbers."""
    return left[start_left:], right[start_right:]


def first_divergence(left, right, ignored_value, check_pc):
    """Return the aligned index of the first difference, or ``None``."""
    for index in range(min(len(left), len(right))):
        if not records_equal(left[index], right[index], ignored_value, check_pc):
            return index
    if len(left) != len(right):
        return min(len(left), len(right))
    return None


def record_at(records, index):
    return records[index] if 0 <= index < len(records) else None


def print_window(left, right, index, ignored_value, check_pc):
    """Print a side-by-side window around aligned *index*."""
    end = index + WINDOW + 1
    left_label = 'LEFT'
    right_label = 'RIGHT'
    print(f'{"":1} {"idx":>7}  {left_label:<32} | {right_label}')
    for position in range(max(0, index - WINDOW), end):
        left_record = record_at(left, position)
        right_record = record_at(right, position)
        left_text = left_record.raw if left_record else '<end>'
        right_text = right_record.raw if right_record else '<end>'
        marker = '>' if position == index else ' '
        print(f'{marker} {position:>7}  {left_text:<32} | {right_text}')
    if index < len(left) or index < len(right):
        print('reason: ' + describe_difference(
            record_at(left, index), record_at(right, index), ignored_value,
            check_pc))


def masked_count(records, ignored_value):
    return sum(1 for record in records if record.addr in ignored_value)


def common_verdict(counts, skipped, masked, writes_skipped=0):
    parts = [f'{counts[0]} compared', f'{skipped} skipped']
    if writes_skipped:
        parts.append(f'{writes_skipped} writes-dropped')
    if masked:
        parts.append(f'{masked} value-ignored')
    return ', '.join(parts)


def load_and_prepare(args):
    """Parse both traces, apply ignores, and resolve the alignment starts."""
    left_raw = read_trace(args.left, args.max_lines)
    right_raw = read_trace(args.right, args.max_lines)

    writes_skipped = 0
    if args.reads_only:
        left_raw, left_writes = filter_reads(left_raw)
        right_raw, right_writes = filter_reads(right_raw)
        writes_skipped = left_writes + right_writes

    if args.from_line is not None:
        start = args.from_line
        if start > len(left_raw) or start > len(right_raw):
            raise TraceError(
                f'--from-line {start} is past the end of a trace '
                f'({len(left_raw)} / {len(right_raw)} records)')
        raw_starts = (start, start)
    else:
        anchor = DEFAULT_ANCHOR if args.anchor is None else args.anchor
        left_anchor = find_anchor(left_raw, anchor)
        right_anchor = find_anchor(right_raw, anchor)
        missing = [name for name, found in
                   ((args.left, left_anchor), (args.right, right_anchor))
                   if found is None]
        if missing and args.anchor is None:
            # A trace that does not begin at reset (for example a read-only
            # view produced by an older runner) often lacks the reset vector
            # read.  The default anchor falls back to the first record; an
            # explicit --anchor is still an error.
            print(f'note: default anchor R {anchor:04X} not found in '
                  + ', '.join(missing)
                  + '; starting at the first record')
            raw_starts = (0, 0)
        elif missing:
            raise TraceError(
                f'anchor read R {anchor:04X} not found in '
                + ', '.join(missing)
                + ' (use --from-line 0 when the trace does not begin at reset)')
        else:
            raw_starts = (left_anchor, right_anchor)

    ignored_addr = set(args.ignore_addr)
    left, left_skipped = filter_records(left_raw, ignored_addr)
    right, right_skipped = filter_records(right_raw, ignored_addr)

    starts = (filtered_index(left_raw, raw_starts[0], ignored_addr),
              filtered_index(right_raw, raw_starts[1], ignored_addr))
    return left, right, starts, left_skipped + right_skipped, writes_skipped


def run_first(args):
    left_all, right_all, (start_left, start_right), skipped, writes_skipped = \
        load_and_prepare(args)
    left, right = align(left_all, right_all, start_left, start_right)
    ignored_value = set(args.ignore_value)
    masked = masked_count(left, ignored_value) + masked_count(right, ignored_value)
    counts = (len(left), len(right))

    index = first_divergence(left, right, ignored_value, args.check_pc)
    if index is None:
        print(f'verdict: identical ('
              f'{common_verdict(counts, skipped, masked, writes_skipped)})')
        return 0

    left_record = record_at(left, index)
    right_record = record_at(right, index)
    print(f'first divergence at index {index} '
          f'(line {left_record.lineno if left_record else "end"} vs '
          f'{right_record.lineno if right_record else "end"})')
    print_window(left, right, index, ignored_value, args.check_pc)
    print(f'verdict: divergence at index {index} '
          f'({describe_difference(left_record, right_record, ignored_value, args.check_pc)}; '
          f'{common_verdict(counts, skipped, masked, writes_skipped)})')
    return 1


def summarise_divergences(left, right, index, ignored_value, check_pc):
    """Count divergent positions from *index* onward and their addresses."""
    total = max(len(left), len(right))
    divergent = 0
    addresses = Counter()
    for position in range(index, total):
        left_record = record_at(left, position)
        right_record = record_at(right, position)
        if left_record is not None and right_record is not None and \
                records_equal(left_record, right_record, ignored_value, check_pc):
            continue
        divergent += 1
        if left_record is not None:
            addresses[left_record.addr] += 1
        if right_record is not None:
            addresses[right_record.addr] += 1
    return divergent, addresses


def run_summary(args):
    left_all, right_all, (start_left, start_right), skipped, writes_skipped = \
        load_and_prepare(args)
    left, right = align(left_all, right_all, start_left, start_right)
    ignored_value = set(args.ignore_value)
    masked = masked_count(left, ignored_value) + masked_count(right, ignored_value)
    counts = (len(left), len(right))

    left_label = os.path.basename(args.left) or 'left'
    right_label = os.path.basename(args.right) or 'right'
    print(f'{left_label}: {len(left_all)} records')
    print(f'{right_label}: {len(right_all)} records')
    print(f'aligned: {len(left)} vs {len(right)} records '
          f'(starts at line {start_left + 1} / {start_right + 1})')
    print(f'skipped: {skipped} ignored-address line(s)'
          + (f', {writes_skipped} write line(s) dropped' if writes_skipped
             else '')
          + (f', {masked} value-ignored line(s)' if masked else ''))

    index = first_divergence(left, right, ignored_value, args.check_pc)
    if index is None:
        print(f'matched: {len(left)} (all)')
        print('differing after first divergence: 0')
        print(f'verdict: identical ('
              f'{common_verdict(counts, skipped, masked, writes_skipped)})')
        return 0

    matched = index
    divergent, addresses = summarise_divergences(
        left, right, index, ignored_value, args.check_pc)
    print(f'matched before first divergence: {matched}')
    print(f'differing after first divergence: {divergent} '
          f'(of {max(len(left), len(right)) - index} aligned position(s))')
    print('most common diverging addresses:')
    for addr, count in addresses.most_common(10):
        print(f'  {addr:04X}: {count}')
    if not addresses:
        print('  (none)')
    print(f'verdict: divergence at index {index} '
          f'({matched} matched, {divergent} differing; '
          f'{common_verdict(counts, skipped, masked, writes_skipped)})')
    return 1


class ArgumentParser(argparse.ArgumentParser):
    def error(self, message):
        print(f'verdict: malformed input: {message}')
        raise SystemExit(2)


def make_parser():
    parser = ArgumentParser(
        description='Compare two NES CPU bus traces and report the first '
                    'divergence.')
    parser.add_argument('items', nargs='+', metavar='MODE|LEFT|RIGHT',
                        help='optional "first" or "summary", then the two '
                             'trace files (LEFT is normally ares)')
    parser.add_argument('--anchor', type=parse_addr, default=None,
                        metavar='ADDR',
                        help='reset-vector read address to align on '
                             '(default: FFFC, falling back to the first '
                             'record when absent)')
    parser.add_argument('--from-line', type=int, default=None, metavar='N',
                        help='align on parsed record N (0-based) instead of '
                             'the anchor')
    parser.add_argument('--ignore-addr', type=parse_addr, action='append',
                        default=[], metavar='ADDR',
                        help='drop all records at ADDR (repeatable)')
    parser.add_argument('--ignore-value', type=parse_addr, action='append',
                        default=[], metavar='ADDR',
                        help='compare kind/address but not value at ADDR '
                             '(repeatable)')
    parser.add_argument('--reads-only', action='store_true',
                        help='drop every W record from both traces before '
                             'comparison, so read streams can be compared '
                             'when only one side logs writes; the number of '
                             'dropped writes is reported')
    parser.add_argument('--check-pc', action='store_true',
                        help='also require the pc field to match')
    parser.add_argument('--max-lines', type=int, default=DEFAULT_MAX_LINES,
                        metavar='N',
                        help=f'maximum records per trace (default: '
                             f'{DEFAULT_MAX_LINES:,})')
    return parser


def main(argv=None):
    parser = make_parser()
    # parse_intermixed_args lets the mode/files positional accept options
    # placed before, between, or after them.
    args = parser.parse_intermixed_args(argv)

    if args.max_lines <= 0:
        print('verdict: malformed input: --max-lines must be positive')
        return 2
    if args.from_line is not None and args.from_line < 0:
        print('verdict: malformed input: --from-line must not be negative')
        return 2

    items = list(args.items)
    if items and items[0] in ('first', 'summary'):
        mode = items.pop(0)
    else:
        mode = 'first'
    if len(items) != 2:
        print('verdict: malformed input: expected LEFT and RIGHT trace files')
        return 2
    args.left, args.right = items

    try:
        if mode == 'summary':
            return run_summary(args)
        return run_first(args)
    except TraceError as error:
        location = ''
        if error.path is not None:
            location = error.path
            if error.lineno is not None:
                location += f':{error.lineno}'
            location = f' ({location})'
        print(f'verdict: malformed input{location}: {error.message}')
        return 2


if __name__ == '__main__':
    sys.exit(main())
