#!/usr/bin/env python3
"""Compare two per-scanline PPU state logs.

```text
f=<frame> y=<scanline> dot=<0|256> v=<hex4> t=<hex4> x=<fine-x> ctrl=<hex2> mask=<hex2> oam=<hex2> line=<n>
```

`unko trace` writes the first format with `UNKO_PPU_SCANLINE_LOG` set and
the ares build writes it with `ARES_PPU_SCANLINE_LOG`; both sample dot 0 and
dot 256 of every rendered line (0..=239) and of the pre-render line. The two
engines label frames independently, so `--frame-offset` (default 0) pairs
sample key `(frame, y, dot)` in A with `(frame + offset, y, dot)` in B.

The report gives the first differing sample overall, the first differing
sample and the differing-sample count for each field (`v`, `t`, `x`,
`ctrl`, `mask`, `oam`), and with `--by-frame` the differing-sample count
per A frame.

Exit status: 0 identical, 1 any sample differs, 2 malformed or unalignable.

Usage:
    scanline_diff.py [--frame-offset N] [--by-frame] A B
"""

import argparse
import sys

FIELDS = ('v', 't', 'x', 'ctrl', 'mask', 'oam')
HEX_FIELDS = frozenset({'v', 't', 'ctrl', 'mask', 'oam'})
# Display width in hex digits, matching the log columns.
WIDTHS = {'v': 4, 't': 4, 'ctrl': 2, 'mask': 2, 'oam': 2}
REQUIRED = ('f', 'y', 'dot') + FIELDS


class MalformedInput(Exception):
    """The input is not a valid per-scanline state log."""


def parse_value(key, text, path, lineno):
    try:
        return int(text, 16 if key in HEX_FIELDS else 10)
    except ValueError as err:
        raise MalformedInput(
            f'{path}:{lineno}: bad {key} value {text!r}') from err


def parse_line(text, path, lineno):
    record = {}
    for token in text.split():
        if '=' not in token:
            raise MalformedInput(f'{path}:{lineno}: token {token!r} has no "="')
        key, value = token.split('=', 1)
        if key in record:
            raise MalformedInput(f'{path}:{lineno}: duplicate field {key!r}')
        record[key] = value
    missing = [key for key in REQUIRED if key not in record]
    if missing:
        raise MalformedInput(
            f'{path}:{lineno}: missing field(s) {", ".join(missing)}')
    parsed = {key: parse_value(key, record[key], path, lineno)
              for key in REQUIRED}
    if 'line' in record:
        parsed['line'] = parse_value('line', record['line'], path, lineno)
    return parsed


def parse_log(path):
    """Return `{(frame, y, dot): record}` for one log file."""
    samples = {}
    try:
        with open(path, 'r', encoding='utf-8', errors='replace') as handle:
            for lineno, text in enumerate(handle, 1):
                if not text.strip():
                    continue
                record = parse_line(text.strip(), path, lineno)
                key = (record['f'], record['y'], record['dot'])
                if key in samples:
                    raise MalformedInput(
                        f'{path}:{lineno}: duplicate sample '
                        f'f={key[0]} y={key[1]} dot={key[2]}')
                samples[key] = record
    except OSError as err:
        raise MalformedInput(f'{path}: {err}') from err
    if not samples:
        raise MalformedInput(f'{path}: no samples')
    return samples


def frame_range(samples):
    frames = [key[0] for key in samples]
    return min(frames), max(frames)


def compare(samples_a, samples_b, frame_offset=0):
    """Return the comparison between two parsed logs.

    A sample `(f, y, dot)` in A is matched with `(f + frame_offset, y, dot)`
    in B.
    """
    matched = []
    for key in sorted(samples_a):
        other = (key[0] + frame_offset, key[1], key[2])
        if other in samples_b:
            matched.append((key, other))
    result = {
        'matched': len(matched),
        'first': None,
        'field_first': {},
        'field_counts': {field: 0 for field in FIELDS},
        'by_frame': {},
    }
    for key, other in matched:
        record_a = samples_a[key]
        record_b = samples_b[other]
        differing = [field for field in FIELDS
                     if record_a[field] != record_b[field]]
        if not differing:
            continue
        if result['first'] is None:
            result['first'] = (key, other, differing[0],
                               record_a[differing[0]], record_b[differing[0]])
        result['by_frame'][key[0]] = result['by_frame'].get(key[0], 0) + 1
        for field in differing:
            result['field_counts'][field] += 1
            result['field_first'].setdefault(
                field, (key, other, record_a[field], record_b[field]))
    return result


def format_value(field, value):
    if field in HEX_FIELDS:
        return f'{value:0{WIDTHS[field]}X}'
    return str(value)


def format_sample(key):
    return f'f={key[0]} y={key[1]} dot={key[2]}'


def report(path_a, samples_a, path_b, samples_b, frame_offset, by_frame):
    first_a, last_a = frame_range(samples_a)
    first_b, last_b = frame_range(samples_b)
    print(f'A: {path_a} (samples={len(samples_a)}, frames={first_a}..{last_a})')
    print(f'B: {path_b} (samples={len(samples_b)}, frames={first_b}..{last_b})')
    print(f'frame offset: {frame_offset} (B frame = A frame + {frame_offset})')
    result = compare(samples_a, samples_b, frame_offset)
    if result['matched'] == 0:
        raise MalformedInput(
            f'no matched samples at frame offset {frame_offset}')
    print(f'matched samples: {result["matched"]}')
    if result['first'] is None:
        print('verdict: identical')
        return 0
    key, other, field, value_a, value_b = result['first']
    print(f'first differing sample: {format_sample(key)} (A) vs '
          f'{format_sample(other)} (B); field {field}: '
          f'{format_value(field, value_a)} vs {format_value(field, value_b)}')
    print('per field:')
    for name in FIELDS:
        if name not in result['field_first']:
            print(f'  {name}: identical')
            continue
        key, other, value_a, value_b = result['field_first'][name]
        print(f'  {name}: {result["field_counts"][name]} differing sample(s); '
              f'first {format_sample(key)} (A) vs {format_sample(other)} (B); '
              f'{format_value(name, value_a)} vs {format_value(name, value_b)}')
    if by_frame:
        print('differing samples per A frame:')
        for frame in sorted(result['by_frame']):
            print(f'  f={frame}: {result["by_frame"][frame]}')
    return 1


def main(argv=None):
    parser = argparse.ArgumentParser(
        description='Compare two per-scanline PPU state logs.')
    parser.add_argument('--frame-offset', type=int, default=0,
                        help='B frame = A frame + OFFSET (default 0)')
    parser.add_argument('--by-frame', action='store_true',
                        help='also print differing samples per A frame')
    parser.add_argument('files', nargs='+')
    parsed = parser.parse_args(argv)
    if len(parsed.files) != 2:
        parser.error('expected two log files')
    try:
        samples_a = parse_log(parsed.files[0])
        samples_b = parse_log(parsed.files[1])
        return report(parsed.files[0], samples_a, parsed.files[1], samples_b,
                      parsed.frame_offset, parsed.by_frame)
    except MalformedInput as err:
        print(f'scanline diff: {err}', file=sys.stderr)
        return 2


if __name__ == '__main__':
    sys.exit(main())
