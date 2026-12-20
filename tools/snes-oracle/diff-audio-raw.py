#!/usr/bin/env python3
"""Bit-exact PCM comparison: our f32 stream vs ares' pre-resampler i16 stream.

Our harness writes `i16 / 32768.0` as f32, which represents every i16 exactly,
so the comparison is integer-exact after multiplying back. ares'
`ARES_RAW_AUDIO` writes interleaved i16 straight from `DSP::sample`.

The two DSP phases can differ by a few samples. Alignment is searched on the
loudest probe window across the stream, including the final window ending at
the comparison window's end (the opening seconds are silent and would match at
every offset); equal-difference ties prefer the smallest |offset|, then the
whole overlap is compared.

Usage: diff-audio-raw.py ours.f32 ares.i16 [--max-offset N] [--window N]
"""
from __future__ import annotations

import array
import argparse
from operator import ne


def load_f32_as_i16(path: str) -> array.array:
    samples = array.array("f")
    samples.frombytes(open(path, "rb").read())
    return array.array("h", (int(round(value * 32768.0)) for value in samples))


def load_i16(path: str) -> array.array:
    samples = array.array("h")
    samples.frombytes(open(path, "rb").read())
    return samples


def aligned(a: array.array, b: array.array, offset: int, start: int, window: int):
    """Compare a[start + offset:] against b[start:], limited to `window`."""
    if offset >= 0:
        left, right = a[start + offset:], b[start:]
    else:
        left, right = a[start:], b[start - offset:]
    n = min(len(left), len(right), window)
    return left, right, n


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("ours")
    parser.add_argument("ares")
    parser.add_argument(
        "--ours-i16",
        action="store_true",
        help="the 'ours' file is already interleaved i16 (MSU1 stream) "
        "instead of the S-DSP f32 stream",
    )
    parser.add_argument("--max-offset", type=int, default=256)
    parser.add_argument(
        "--window",
        type=int,
        default=0,
        help="samples to compare (0 = the whole overlap); alignment uses a "
        "40,000-sample probe in the middle of that window",
    )
    args = parser.parse_args()

    ours = load_i16(args.ours) if args.ours_i16 else load_f32_as_i16(args.ours)
    ares = load_i16(args.ares)
    print(f"ours samples: {len(ours)} ({len(ours) // 2} stereo frames)")
    print(f"ares samples: {len(ares)} ({len(ares) // 2} stereo frames)")

    total_window = args.window or min(len(ours), len(ares))
    probe = min(40_000, total_window // 2, len(ours), len(ares))
    # Pick the loudest probe window: the opening seconds of most games are
    # silent, and silence matches at every offset. Cover the tail as well:
    # audio that starts only in the final frames must not leave the probe
    # silent (the old stride loop stopped at the last full probe before
    # total_window, skipping the window that ends at total_window).
    last_start = total_window - probe
    starts = list(range(0, last_start + 1, probe))
    if not starts or starts[-1] != last_start:
        starts.append(last_start)
    best_energy, probe_start = -1, 0
    for start in starts:
        energy = sum(abs(value) for value in ares[start:start + probe])
        if energy > best_energy:
            best_energy, probe_start = energy, start

    best = None
    for offset in range(-args.max_offset, args.max_offset + 1):
        left, right, n = aligned(ares, ours, offset, probe_start, probe)
        if n < probe // 2:
            continue
        difference = sum(map(ne, left[:n], right[:n]))
        # A silent (or constant) probe matches equally at every offset. Break
        # such ties toward the smallest |offset| so the default is offset 0,
        # not the -max_offset boundary; a genuine phase offset still wins on
        # the lower difference count.
        key = (difference, abs(offset), offset)
        if best is None or key < best[0]:
            best = (key, offset)

    offset = best[1] if best is not None else 0
    left, right, n = aligned(ares, ours, offset, 0, total_window if args.window else 1 << 62)
    total = sum(map(ne, left[:n], right[:n]))
    print(
        f"offset {offset}: {total} differing samples over {n} "
        f"({n // 2} stereo frames, {100.0 * (n - total) / n:.4f}% identical)"
    )
    return 0 if total == 0 else 1


if __name__ == "__main__":
    raise SystemExit(main())
