#!/usr/bin/env python3
"""Bit-exact PCM comparison: our f32 stream vs ares' pre-resampler i16 stream.

Our harness writes `i16 / 32768.0` as f32, which represents every i16 exactly,
so the comparison is integer-exact after multiplying back. ares'
`ARES_RAW_AUDIO` writes interleaved i16 straight from `DSP::sample`.

The two DSP phases can differ by a few samples. Alignment is searched on the
loudest probe window across the stream, including the final window ending at
the comparison window's end (the opening seconds are silent and would match at
every offset). Equal-difference probe ties are ranked by differing samples on
the common overlap, then by effective difference (shorter overlaps are charged
for omitted boundary samples), and only then by the smallest |offset| and
offset; the whole overlap is compared at the chosen shift.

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


def overlap_n(a: array.array, b: array.array, offset: int, window: int) -> int:
    """Length of the full-stream overlap for `offset` without copying."""
    if offset >= 0:
        left, right = len(a) - offset, len(b)
    else:
        left, right = len(a), len(b) + offset
    return max(0, min(left, right, window))


def aligned_bounds(
    a: array.array, b: array.array, offset: int, start: int, window: int
) -> tuple[int, int, int]:
    """Start indices and length for `aligned` without copying the arrays."""
    a_start = start + max(offset, 0)
    b_start = start + max(-offset, 0)
    n = max(0, min(len(a) - a_start, len(b) - b_start, window))
    return a_start, b_start, n


DIFFERENCE_BLOCK = 4096


def count_differences(
    a: array.array,
    a_start: int,
    b: array.array,
    b_start: int,
    n: int,
) -> int:
    """Count differing samples between a[a_start:a_start+n] and b[b_start:].

    Compare whole blocks first: array equality is a C-level check, so silent or
    identical ranges are skipped without per-sample Python comparisons. Only
    differing blocks pay for `map(ne, ...)`.
    """
    difference = 0
    i = 0
    while i < n:
        j = min(i + DIFFERENCE_BLOCK, n)
        left = a[a_start + i:a_start + j]
        right = b[b_start + i:b_start + j]
        if left != right:
            difference += sum(map(ne, left, right))
        i = j
    return difference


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

    # A large valid shift near the stream end leaves less than half a probe
    # at the loudest window. Retrying those offsets at an earlier probe start
    # keeps the shift eligible instead of rejecting it on the overlap guard.
    fallback_start = min(
        probe_start, max(0, total_window - probe - args.max_offset)
    )

    probe_best = None
    candidates = []
    for offset in range(-args.max_offset, args.max_offset + 1):
        left, right, n = aligned(ares, ours, offset, probe_start, probe)
        if n < probe // 2:
            left, right, n = aligned(ares, ours, offset, fallback_start, probe)
        if n < probe // 2:
            continue
        difference = sum(map(ne, left[:n], right[:n]))
        if probe_best is None or difference < probe_best:
            probe_best = difference
            candidates = [offset]
        elif difference == probe_best:
            candidates.append(offset)

    offset = 0
    full_window = total_window if args.window else 1 << 62
    offset0_overlap_n = aligned(ares, ours, 0, 0, full_window)[2]
    if candidates:
        # A silent, constant or periodic probe can tie several offsets. Compare
        # the tied candidates on a common overlap first, so the nonperiodic
        # samples inside it establish a genuine shift before any candidate is
        # charged for omitted boundary samples; then fall back to the effective
        # difference and the smallest |offset|, so when the full streams still
        # tie offset 0 wins and a shorter silent overlap cannot win by ignoring
        # a real mismatch.
        candidates.sort(key=lambda candidate: (abs(candidate), candidate))
        common_n = min(
            overlap_n(ares, ours, candidate, full_window)
            for candidate in candidates
        )
        best = None
        for candidate in candidates:
            a_start, b_start, n = aligned_bounds(
                ares, ours, candidate, 0, full_window
            )
            common_difference = count_differences(
                ares, a_start, ours, b_start, common_n
            )
            difference = common_difference + count_differences(
                ares, a_start + common_n, ours, b_start + common_n, n - common_n
            )
            effective = difference + (offset0_overlap_n - n)
            key = (common_difference, effective, abs(candidate), candidate)
            if best is None or key < best[0]:
                best = (key, candidate)
                if common_difference == 0 and effective == 0:
                    break
        offset = best[1]
    a_start, b_start, n = aligned_bounds(ares, ours, offset, 0, full_window)
    total = count_differences(ares, a_start, ours, b_start, n)
    print(
        f"offset {offset}: {total} differing samples over {n} "
        f"({n // 2} stereo frames, {100.0 * (n - total) / n:.4f}% identical)"
    )
    return 0 if total == 0 else 1


if __name__ == "__main__":
    raise SystemExit(main())
