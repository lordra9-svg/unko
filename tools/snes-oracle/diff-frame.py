#!/usr/bin/env python3
"""Compare an unko-snes RGBA frame with an ares RGBA frame.

Default geometry is NTSC non-hires: ares renders 564x242 and contains the
256x224 visible frame at (26, 9) with horizontal scale 2 (each of our pixels is
two ares columns). Override with --x0/--y0/--sx if a demo uses another mode.

The final `uniform:` line classifies the compared region as `equal` (both
sides blank with the same colour), `differing` (both blank, different
colours), `mixed` (one blank, one rendering) or `no`. The raw `exact`
percentage is unchanged; callers decide how to score a `differing` blank.

Mednafen's SNES module expands each 5-bit SNES channel to 8 bits by shifting
left three (31 -> 248), while ares rounds to 255.  That is an output-format
difference, not emulation.  --quantize-bits 5 compares both sides in the
hardware's 5-bit-per-channel space so the expansion cancels; the default 8
compares the raw bytes and is what every existing caller uses.

Exit status: 0 if every compared pixel is identical, 1 otherwise.
"""
from __future__ import annotations

import argparse
import sys


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("ours")
    ap.add_argument("ares")
    ap.add_argument("--ours-w", type=int, default=256)
    ap.add_argument("--ours-h", type=int, default=224)
    ap.add_argument("--ares-w", type=int, default=564)
    ap.add_argument("--ares-h", type=int, default=242)
    ap.add_argument("--x0", type=int, default=26)
    ap.add_argument("--y0", type=int, default=9)
    ap.add_argument("--sx", type=int, default=2)
    ap.add_argument("--diff", help="write a PPM diff image here")
    ap.add_argument("--quantize-bits", type=int, default=8, choices=range(1, 9),
                    metavar="N",
                    help="compare the top N bits of each channel (default 8)")
    args = ap.parse_args()
    channel_mask = (0xFF << (8 - args.quantize_bits)) & 0xFF

    ours = open(args.ours, "rb").read()
    ares = open(args.ares, "rb").read()
    need_o = args.ours_w * args.ours_h * 4
    need_a = args.ares_w * args.ares_h * 4
    if len(ours) < need_o:
        sys.exit(f"{args.ours}: {len(ours)} bytes, need {need_o}")
    if len(ares) < need_a:
        sys.exit(f"{args.ares}: {len(ares)} bytes, need {need_a}")

    exact = 0
    total = 0
    error = 0
    worst = 0
    diff = bytearray(args.ours_w * args.ours_h * 3)
    # Uniformity is measured over exactly the pixels that are compared, so the
    # crop/window geometry above cannot hide a blank screen behind a border.
    # A uniform frame carries no content: palette RAM is unspecified for a
    # blank screen, so two blank frames whose colours differ are agreement on
    # "nothing rendered", not a pixel mismatch. Track each side separately so
    # one blank against rendered content is still a scored miss.
    ours_uniform = True
    ours_colour = None
    ares_uniform = True
    ares_colour = None
    for y in range(args.ours_h):
        for x in range(args.ours_w):
            oi = (y * args.ours_w + x) * 4
            ax = args.x0 + x * args.sx
            ay = args.y0 + y
            ai = (ay * args.ares_w + ax) * 4
            op = bytes((ours[oi] & channel_mask, ours[oi + 1] & channel_mask,
                        ours[oi + 2] & channel_mask))
            ap = bytes((ares[ai] & channel_mask, ares[ai + 1] & channel_mask,
                        ares[ai + 2] & channel_mask))
            d = abs(op[0] - ap[0]) + abs(op[1] - ap[1]) + abs(op[2] - ap[2])
            total += 1
            error += d
            worst = max(worst, d)
            if d == 0:
                exact += 1
            if ours_uniform:
                if ours_colour is None:
                    ours_colour = op
                elif op != ours_colour:
                    ours_uniform = False
            if ares_uniform:
                if ares_colour is None:
                    ares_colour = ap
                elif ap != ares_colour:
                    ares_uniform = False
            di = (y * args.ours_w + x) * 3
            diff[di] = min(255, d)
            diff[di + 1] = min(255, d)
            diff[di + 2] = min(255, d)

    if ours_uniform and ares_uniform:
        uniform = "equal" if ours_colour == ares_colour else "differing"
    elif ours_uniform or ares_uniform:
        uniform = "mixed"
    else:
        uniform = "no"

    print(f"pixels:      {total}")
    if args.quantize_bits != 8:
        print(f"quantized:   top {args.quantize_bits} bits per channel")
    print(f"exact:       {exact} ({100.0 * exact / total:.3f}%)")
    print(f"mean |d|:    {error / total:.4f} (sum of R,G,B abs deltas)")
    print(f"worst |d|:   {worst}")
    print(f"ours uniform: {'yes' if ours_uniform else 'no'}")
    print(f"ares uniform: {'yes' if ares_uniform else 'no'}")
    print(f"uniform:     {uniform}")

    if args.diff:
        with open(args.diff, "wb") as f:
            f.write(b"P6\n%d %d\n255\n" % (args.ours_w, args.ours_h))
            f.write(diff)
        print(f"diff image:  {args.diff}")

    return 0 if exact == total else 1


if __name__ == "__main__":
    raise SystemExit(main())
