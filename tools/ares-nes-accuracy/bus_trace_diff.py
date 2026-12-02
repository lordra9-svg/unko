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

Records are compared as sequences, not position by position: an extra or
missing record on one side (a dummy read, for example) is absorbed as an
insertion or deletion instead of shifting every later record into a false
divergence.  Identical runs act as anchors; the gaps between them are aligned
with :class:`difflib.SequenceMatcher`.  ``first`` reports the first ``replace``
block (records on both sides that are not insertions/deletions), so a stream
that differs only by insertions/deletions exits 0 with an "identical modulo"
verdict.

Exit status: 0 identical after ignores (or differing only by absorbed
insertions/deletions), 1 semantic divergence, 2 malformed input.
"""

import argparse
import difflib
import os
import re
import sys
from collections import Counter
from dataclasses import dataclass
from typing import Optional

DEFAULT_ANCHOR = 0xFFFC
DEFAULT_MAX_LINES = 2_000_000
# Sequence alignment: bounded windows handed to difflib once the traces are
# too long for a whole-stream SequenceMatcher, which is quadratic on the
# highly repetitive bus records.  Only the first ALIGN_COMMIT records of each
# window are committed, so the next window re-checks the boundary.
ALIGN_WINDOW = 256
ALIGN_COMMIT = 128
DISPLAY_LIMIT = 20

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
    """Return the aligned tails (records after the resolved starts)."""
    return left[start_left:], right[start_right:]


def record_key(record, ignored_value, check_pc):
    """Hashable comparison key: equal keys iff the records compare equal."""
    if record.addr in ignored_value:
        key = (record.kind, record.addr)
    else:
        key = (record.kind, record.addr, record.value)
    if check_pc:
        key = key + (record.pc,)
    return key


@dataclass
class Opcode:
    """One edit-script operation over ``left[i1:i2]`` / ``right[j1:j2]``."""

    tag: str
    i1: int
    i2: int
    j1: int
    j2: int


def _gap_tag(i1, i2, j1, j2):
    if i1 == i2:
        return 'insert'
    if j1 == j2:
        return 'delete'
    return 'replace'


def _append_op(ops, op):
    """Append *op*, merging contiguous equal (or same-tag gap) blocks."""
    if op.i1 == op.i2 and op.j1 == op.j2:
        return
    if (ops and ops[-1].tag == op.tag
            and ops[-1].i2 == op.i1 and ops[-1].j2 == op.j1):
        last = ops[-1]
        ops[-1] = Opcode(op.tag, last.i1, op.i2, last.j1, op.j2)
        return
    ops.append(op)


def _anchored_opcodes(a, b):
    """Align two long key streams in bounded windows.

    The Doraemon traces have no identical runs longer than about seven
    records (each engine logs its own dummy reads), so a k-gram anchor search
    degenerates.  Instead this scans long identical runs as anchors and, at
    each mismatch, runs an exact :class:`difflib.SequenceMatcher` over a
    bounded window and commits the part that cannot be affected by records
    outside the window.  That keeps the edit script exact locally and bounds
    the cost at ``len(a) / COMMIT`` window alignments.
    """
    ops = []
    n, m = len(a), len(b)
    i = j = 0
    while i < n and j < m:
        if a[i] == b[j]:
            start_i, start_j = i, j
            while i < n and j < m and a[i] == b[j]:
                i += 1
                j += 1
            _append_op(ops, Opcode('equal', start_i, i, start_j, j))
            continue

        local = difflib.SequenceMatcher(
            None, a[i:i + ALIGN_WINDOW], b[j:j + ALIGN_WINDOW],
            autojunk=False).get_opcodes()
        consumed_i = consumed_j = 0
        committed = 0
        for tag, i1, i2, j1, j2 in local:
            if i2 > ALIGN_COMMIT or j2 > ALIGN_COMMIT:
                break
            _append_op(ops, Opcode(tag, i + i1, i + i2, j + j1, j + j2))
            consumed_i, consumed_j = i2, j2
            committed += 1
        if committed == 0:
            tag, i1, i2, j1, j2 = local[0]
            _append_op(ops, Opcode(tag, i + i1, i + i2, j + j1, j + j2))
            consumed_i, consumed_j = i2, j2
        i += consumed_i
        j += consumed_j
    if i < n:
        _append_op(ops, Opcode('delete', i, n, j, j))
    if j < m:
        _append_op(ops, Opcode('insert', i, i, j, m))
    return ops


def _refine_replace(op, a, b):
    """Split equal prefixes/suffixes out of a ``replace`` opcode."""
    parts = []
    overlap = min(op.i2 - op.i1, op.j2 - op.j1)
    prefix = 0
    while prefix < overlap and a[op.i1 + prefix] == b[op.j1 + prefix]:
        prefix += 1
    suffix = 0
    while (suffix < overlap - prefix
           and a[op.i2 - 1 - suffix] == b[op.j2 - 1 - suffix]):
        suffix += 1
    if prefix:
        parts.append(Opcode('equal', op.i1, op.i1 + prefix,
                            op.j1, op.j1 + prefix))
    mi1, mi2 = op.i1 + prefix, op.i2 - suffix
    mj1, mj2 = op.j1 + prefix, op.j2 - suffix
    if mi1 < mi2 or mj1 < mj2:
        parts.append(Opcode(_gap_tag(mi1, mi2, mj1, mj2),
                            mi1, mi2, mj1, mj2))
    if suffix:
        parts.append(Opcode('equal', op.i2 - suffix, op.i2,
                            op.j2 - suffix, op.j2))
    return parts


def align_opcodes(left, right, ignored_value, check_pc):
    """Return the sequence-alignment edit script for two record lists."""
    a = [record_key(record, ignored_value, check_pc) for record in left]
    b = [record_key(record, ignored_value, check_pc) for record in right]
    if max(len(a), len(b)) <= ALIGN_WINDOW:
        raw = difflib.SequenceMatcher(
            None, a, b, autojunk=False).get_opcodes()
        ops = [Opcode(*opcode) for opcode in raw]
    else:
        ops = _anchored_opcodes(a, b)

    refined = []
    for op in ops:
        if op.tag == 'replace':
            refined.extend(_refine_replace(op, a, b))
        else:
            refined.append(op)
    merged = []
    for op in refined:
        _append_op(merged, op)
    return merged


def first_replace(opcodes):
    """First ``replace`` opcode (a semantic divergence), or ``None``."""
    for op in opcodes:
        if op.tag == 'replace':
            return op
    return None


def print_records(label, records, start, stop):
    """Print ``records[start:stop]`` (bounded) with their stream positions."""
    shown = min(stop - start, DISPLAY_LIMIT)
    for index in range(start, start + shown):
        record = records[index]
        print(f'  {label} [{index}] line {record.lineno}: {record.raw}')
    if stop - start > shown:
        print(f'  {label} ... {stop - start - shown} more record(s)')


def skipped_counts(opcodes, stop_op=None):
    """Inserted/deleted records before *stop_op* (or over the whole script)."""
    inserted = deleted = 0
    for op in opcodes:
        if op is stop_op:
            break
        if op.tag == 'insert':
            inserted += op.j2 - op.j1
        elif op.tag == 'delete':
            deleted += op.i2 - op.i1
    return inserted, deleted


def record_at(records, index):
    return records[index] if 0 <= index < len(records) else None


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

    opcodes = align_opcodes(left, right, ignored_value, args.check_pc)
    divergence = first_replace(opcodes)
    inserted_total, deleted_total = skipped_counts(opcodes)

    if divergence is None:
        if inserted_total or deleted_total:
            left_only, right_only = deleted_total, inserted_total
            print(f'verdict: identical modulo {left_only} record(s) only in '
                  f'left / {right_only} record(s) only in right '
                  f'({left_only} insertion(s) into left, '
                  f'{right_only} insertion(s) into right; '
                  f'{right_only} deletion(s) from left, '
                  f'{left_only} deletion(s) from right; '
                  f'{common_verdict(counts, skipped, masked, writes_skipped)})')
        else:
            print(f'verdict: identical ('
                  f'{common_verdict(counts, skipped, masked, writes_skipped)})')
        return 0

    inserted, deleted = skipped_counts(opcodes, stop_op=divergence)
    left_record = record_at(left, divergence.i1)
    right_record = record_at(right, divergence.j1)
    print(f'first divergence at left index {divergence.i1} / '
          f'right index {divergence.j1} '
          f'(line {left_record.lineno if left_record else "end"} vs '
          f'{right_record.lineno if right_record else "end"})')
    print(f'skipped before divergence: {inserted} inserted / '
          f'{deleted} deleted')
    print('replaced records:')
    print_records('left', left, divergence.i1, divergence.i2)
    print_records('right', right, divergence.j1, divergence.j2)
    print('reason: ' + describe_difference(
        left_record, right_record, ignored_value, args.check_pc))
    print(f'verdict: divergence at left index {divergence.i1} / '
          f'right index {divergence.j1} '
          f'({describe_difference(left_record, right_record, ignored_value, args.check_pc)}; '
          f'{common_verdict(counts, skipped, masked, writes_skipped)})')
    return 1


def summarise_divergences(left, right, opcodes, ignored_value, check_pc):
    """Count ``replace`` records and their most common diverging addresses."""
    replaced_left = replaced_right = 0
    addresses = Counter()
    for op in opcodes:
        if op.tag != 'replace':
            continue
        replaced_left += op.i2 - op.i1
        replaced_right += op.j2 - op.j1
        for index in range(op.i1, op.i2):
            addresses[left[index].addr] += 1
        for index in range(op.j1, op.j2):
            addresses[right[index].addr] += 1
    return replaced_left, replaced_right, addresses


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

    opcodes = align_opcodes(left, right, ignored_value, args.check_pc)
    equal = sum(op.i2 - op.i1 for op in opcodes if op.tag == 'equal')
    inserted = sum(op.j2 - op.j1 for op in opcodes if op.tag == 'insert')
    deleted = sum(op.i2 - op.i1 for op in opcodes if op.tag == 'delete')
    replaced_left, replaced_right, addresses = summarise_divergences(
        left, right, opcodes, ignored_value, args.check_pc)

    print(f'equal: {equal}')
    print(f'inserted (only in right): {inserted}')
    print(f'deleted (only in left): {deleted}')
    print(f'replaced: {replaced_left} left / {replaced_right} right')
    print('most common diverging addresses (replace blocks):')
    for addr, count in addresses.most_common(10):
        print(f'  {addr:04X}: {count}')
    if not addresses:
        print('  (none)')

    divergence = first_replace(opcodes)
    if divergence is None:
        print(f'matched: {equal} (all)')
        if inserted or deleted:
            print(f'verdict: identical modulo {inserted} inserted / '
                  f'{deleted} deleted ('
                  f'{common_verdict(counts, skipped, masked, writes_skipped)})')
        else:
            print(f'verdict: identical ('
                  f'{common_verdict(counts, skipped, masked, writes_skipped)})')
        return 0

    inserted_before, deleted_before = skipped_counts(
        opcodes, stop_op=divergence)
    matched_before = sum(
        op.i2 - op.i1 for op in opcodes if op.tag == 'equal'
        and op.i2 <= divergence.i1)
    print(f'matched before first divergence: {matched_before}')
    print(f'skipped before first divergence: {inserted_before} inserted / '
          f'{deleted_before} deleted')
    print(f'verdict: divergence at left index {divergence.i1} / '
          f'right index {divergence.j1} '
          f'({matched_before} matched, {replaced_left} left / '
          f'{replaced_right} right replaced; '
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
