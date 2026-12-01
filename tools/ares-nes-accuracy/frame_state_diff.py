#!/usr/bin/env python3
"""Compare two canonical per-frame state record files.

Both ``unko trace --frame-state FILE`` and the ares ``ARES_FRAME_STATE`` probe
append one fixed-size little-endian record per emulated frame.  The record is
2112 bytes with no padding::

    offset  size  field
    0       4     magic "FST1"
    4       4     frame index (u32)
    8       2048  CPU work RAM $0000-$07FF
    2056    32    palette RAM $3F00-$3F1F
    2088    1     canonical ctrl (bits 7-2 of $2000, bits 1-0 loopy-t nametable)
    2089    1     PPU $2001 shadow (mask)
    2090    1     PPU $2002 shadow (status, as last exposed)
    2091    1     loopy-t fine Y (bits 12-14)
    2092    1     PPU $2006 loopy-v low byte
    2093    1     PPU $2006 loopy-t high byte
    2094    1     mirroring mode (0=one-low,1=one-high,2=vertical,3=horizontal)
    2095    1     CPU stack pointer (SP)
    2096    16    reserved, zero

A register field is compared only when both engines can produce the same
quantity.  When one side cannot, it writes the sentinel ``0xFF`` and the pair
is reported as skipped, never as a difference.  Only fields in
``UNAVAILABLE_FIELDS`` may carry the sentinel (currently ``mirroring``: ares
has no generic mirroring getter); a real ``0xFF`` in any other field is a
value.  See ``tools/ares-nes-accuracy/README.md`` for the per-field
equivalence table.

Usage:
    frame_state_diff.py [first] [options] LEFT RIGHT
    frame_state_diff.py summary [options] LEFT RIGHT

``LEFT`` is normally the ares dump and ``RIGHT`` the unko dump.  ``first``
(the default) prints the first frame whose record differs, the first differing
field with a human name, and a per-field summary for that frame.  ``summary``
prints the first differing frame and, for each field, the first frame it
differs in.

Exit status: 0 identical, 1 any frame differs, 2 malformed input.
"""

import argparse
import os
import sys

MAGIC = b'FST1'
RECORD_SIZE = 2112
RAM_OFFSET = 8
RAM_LEN = 2048
CGRAM_OFFSET = 2056
CGRAM_LEN = 32
CGRAM_BASE = 0x3F00

# Register fields after the palette, in table order.
REGISTER_FIELDS = (
    ('ctrl', 2088),
    ('mask', 2089),
    ('status', 2090),
    ('scroll_y', 2091),
    ('loopy_v_lo', 2092),
    ('loopy_t_hi', 2093),
    ('mirroring', 2094),
    ('sp', 2095),
)
RESERVED_START = 2096
RESERVED_LEN = 16

# Sentinel written by a side that cannot produce a comparable value for a
# field.  Only the fields listed here may carry it; see the equivalence table
# in the README.  ``mirroring`` is unavailable on ares (its board interface
# has no generic mirroring getter), so an ares-side 0xFF means "not recorded".
UNAVAILABLE = 0xFF
UNAVAILABLE_FIELDS = frozenset({'mirroring'})


class MalformedInput(Exception):
    """The input is not a valid frame-state record file."""


def parse_records(path):
    """Return a list of ``(frame_index, record_bytes)`` for ``path``."""
    try:
        with open(path, 'rb') as handle:
            data = handle.read()
    except OSError as err:
        raise MalformedInput(f'{path}: {err}') from err
    if not data:
        raise MalformedInput(f'{path}: empty file')
    if len(data) % RECORD_SIZE != 0:
        raise MalformedInput(
            f'{path}: size {len(data)} is not a multiple of {RECORD_SIZE}')
    records = []
    previous = None
    for offset in range(0, len(data), RECORD_SIZE):
        record = data[offset:offset + RECORD_SIZE]
        if record[0:4] != MAGIC:
            raise MalformedInput(
                f'{path}: bad magic at record {offset // RECORD_SIZE}')
        index = int.from_bytes(record[4:8], 'little')
        if previous is not None and index != previous + 1:
            raise MalformedInput(
                f'{path}: frame index {index} follows {previous}')
        previous = index
        records.append((index, record))
    return records


def field_unavailable(name, value):
    """Whether ``value`` is the "unavailable" sentinel for ``name``."""
    return name in UNAVAILABLE_FIELDS and value == UNAVAILABLE


def pair_unavailable(name, record_a, record_b, offset):
    return (field_unavailable(name, record_a[offset])
            or field_unavailable(name, record_b[offset]))


def unavailable_summary(record_a, record_b):
    """Return ``(names, ares_count, unko_count)`` for skipped fields."""
    names = []
    ares_count = 0
    unko_count = 0
    for name, offset in REGISTER_FIELDS:
        if not pair_unavailable(name, record_a, record_b, offset):
            continue
        names.append(name)
        if field_unavailable(name, record_a[offset]):
            ares_count += 1
        if field_unavailable(name, record_b[offset]):
            unko_count += 1
    return names, ares_count, unko_count


def format_skipped(summary):
    """Format the skipped-field line, or ``None`` when nothing was skipped."""
    names, ares_count, unko_count = summary
    if not names:
        return None
    return (f'skipped: {len(names)} field(s) unavailable '
            f'(ares {ares_count}, unko {unko_count}): {", ".join(names)}')


def field_diff(record_a, record_b):
    """Return ``(name, detail)`` for the first differing field, or ``None``.

    ``detail`` is a human-readable ``old vs new`` string.  Fields that are
    unavailable on either side are not differences and are skipped.
    """
    for i in range(RAM_LEN):
        if record_a[RAM_OFFSET + i] != record_b[RAM_OFFSET + i]:
            address = i
            return ('ram',
                    f'RAM ${address:04X}: '
                    f'{record_a[RAM_OFFSET + i]:02X} vs '
                    f'{record_b[RAM_OFFSET + i]:02X}')
    for i in range(CGRAM_LEN):
        if record_a[CGRAM_OFFSET + i] != record_b[CGRAM_OFFSET + i]:
            address = CGRAM_BASE + i
            return ('cgram',
                    f'cgram[${address:04X}]: '
                    f'{record_a[CGRAM_OFFSET + i]:02X} vs '
                    f'{record_b[CGRAM_OFFSET + i]:02X}')
    for name, offset in REGISTER_FIELDS:
        if record_a[offset] == record_b[offset]:
            continue
        if pair_unavailable(name, record_a, record_b, offset):
            continue
        return (name,
                f'{name}: {record_a[offset]:02X} vs {record_b[offset]:02X}')
    for i in range(RESERVED_LEN):
        offset = RESERVED_START + i
        if record_a[offset] != record_b[offset]:
            return ('reserved',
                    f'reserved[{offset}]: '
                    f'{record_a[offset]:02X} vs {record_b[offset]:02X}')
    return None


def field_status(record_a, record_b):
    """Return a list of ``(name, changed, detail, unavailable)`` per field."""
    status = []
    ram_changed = sum(
        1 for i in range(RAM_LEN)
        if record_a[RAM_OFFSET + i] != record_b[RAM_OFFSET + i])
    status.append(('ram', ram_changed > 0,
                   f'{ram_changed} byte{"s" if ram_changed != 1 else ""} differ',
                   False))
    cgram_changed = sum(
        1 for i in range(CGRAM_LEN)
        if record_a[CGRAM_OFFSET + i] != record_b[CGRAM_OFFSET + i])
    status.append(('cgram', cgram_changed > 0,
                   f'{cgram_changed} byte{"s" if cgram_changed != 1 else ""} differ',
                   False))
    for name, offset in REGISTER_FIELDS:
        if pair_unavailable(name, record_a, record_b, offset):
            detail = (f'{record_a[offset]:02X} vs {record_b[offset]:02X} '
                      f'(unavailable)')
            status.append((name, False, detail, True))
            continue
        changed = record_a[offset] != record_b[offset]
        detail = (f'{record_a[offset]:02X} vs {record_b[offset]:02X}'
                  if changed else f'{record_a[offset]:02X}')
        status.append((name, changed, detail, False))
    return status



def _bounded_frames(records, start, end):
    return [(index, record) for index, record in records
            if (start is None or index >= start) and
            (end is None or index <= end)]


def _compare(records_a, records_b, start, end):
    """Yield ``(frame, record_a_or_None, record_b_or_None)`` in frame order."""
    a = dict(_bounded_frames(records_a, start, end))
    b = dict(_bounded_frames(records_b, start, end))
    for frame in sorted(set(a) | set(b)):
        yield frame, a.get(frame), b.get(frame)


def _format_missing(frame, left, right):
    if left is None:
        return f'frame {frame}: missing from LEFT'
    return f'frame {frame}: missing from RIGHT'


def run_first(records_a, records_b, start, end):
    first_frame = None
    first_detail = None
    first_pair = None
    sample_pair = None
    for frame, left, right in _compare(records_a, records_b, start, end):
        if left is None or right is None:
            first_frame = frame
            first_detail = _format_missing(frame, left, right)
            break
        if sample_pair is None:
            sample_pair = (left, right)
        diff = field_diff(left, right)
        if diff is not None:
            first_frame = frame
            first_detail = diff[1]
            first_pair = (left, right)
            break
    if first_frame is None:
        print('verdict: identical')
        if sample_pair is not None:
            skipped = format_skipped(unavailable_summary(*sample_pair))
            if skipped is not None:
                print(skipped)
        return 0
    print(f'first differing frame: {first_frame}')
    print(f'first differing field: {first_detail}')
    if first_pair is not None:
        print(f'frame {first_frame} field summary:')
        for name, changed, detail, unavailable in field_status(*first_pair):
            marker = '-' if unavailable else ('*' if changed else ' ')
            print(f'  {marker} {name}: {detail}')
        skipped = format_skipped(unavailable_summary(*first_pair))
        if skipped is not None:
            print(skipped)
    return 1


def run_summary(records_a, records_b, start, end):
    first_frame = None
    first_by_field = {}
    sample_pair = None
    saw_any = False
    for frame, left, right in _compare(records_a, records_b, start, end):
        saw_any = True
        if left is None or right is None:
            if first_frame is None:
                first_frame = frame
            for name, _offset in (('ram', 0), ('cgram', 0)) + REGISTER_FIELDS:
                first_by_field.setdefault(name, frame)
            continue
        if sample_pair is None:
            sample_pair = (left, right)
        diff = field_diff(left, right)
        if diff is not None and first_frame is None:
            first_frame = frame
        for name, changed, _detail, _unavailable in field_status(left, right):
            if changed:
                first_by_field.setdefault(name, frame)
    if not saw_any:
        raise MalformedInput('no frames in the requested range')
    if first_frame is None:
        print('verdict: identical')
        if sample_pair is not None:
            skipped = format_skipped(unavailable_summary(*sample_pair))
            if skipped is not None:
                print(skipped)
        return 0
    print(f'first differing frame: {first_frame}')
    print('first differing frame per field:')
    unavailable_names = set()
    if sample_pair is not None:
        unavailable_names = set(unavailable_summary(*sample_pair)[0])
    for name, _offset in (('ram', 0), ('cgram', 0)) + REGISTER_FIELDS:
        if name in unavailable_names:
            print(f'  {name}: skipped (unavailable)')
        elif name in first_by_field:
            print(f'  {name}: {first_by_field[name]}')
        else:
            print(f'  {name}: identical')
    if sample_pair is not None:
        skipped = format_skipped(unavailable_summary(*sample_pair))
        if skipped is not None:
            print(skipped)
    return 1



def main(argv=None):
    parser = argparse.ArgumentParser(
        description='Compare two canonical per-frame state record files.')
    # argparse cannot easily express an optional mode before two positionals;
    # parse manually so `first LEFT RIGHT`, `summary LEFT RIGHT` and the
    # default `LEFT RIGHT` all work.
    args = list(sys.argv[1:] if argv is None else argv)
    mode = 'first'
    if args and args[0] in ('first', 'summary'):
        mode = args.pop(0)
    parser.add_argument('--from-frame', type=int, default=None)
    parser.add_argument('--to-frame', type=int, default=None)
    parser.add_argument('files', nargs='+')
    parsed = parser.parse_args(args)
    if len(parsed.files) != 2:
        parser.error('expected LEFT and RIGHT record files')
    if parsed.from_frame is not None and parsed.to_frame is not None:
        if parsed.from_frame > parsed.to_frame:
            parser.error('--from-frame is greater than --to-frame')
    try:
        records_a = parse_records(parsed.files[0])
        records_b = parse_records(parsed.files[1])
        if mode == 'summary':
            code = run_summary(records_a, records_b,
                               parsed.from_frame, parsed.to_frame)
        else:
            code = run_first(records_a, records_b,
                             parsed.from_frame, parsed.to_frame)
    except MalformedInput as err:
        print(f'frame-state diff: {err}', file=sys.stderr)
        return 2
    return code


if __name__ == '__main__':
    sys.exit(main())
