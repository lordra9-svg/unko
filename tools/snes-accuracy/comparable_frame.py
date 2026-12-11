#!/usr/bin/env python3
"""Pick a comparable frame from two per-frame index sequences.

A published SNES score used to compare one fixed frame index. That measures
when the harness looked, not what the emulator drew: at 120 frames a slow-boot
title is still blank and at 400 frames a title may have faded to black, so 83 of
83 low rows are one-side-blank and the USA 400-frame pass produced 25
"declining" scores that are single-frame snapshot artefacts.

This module reads the all-frames index streams (unko `IDXSEQ_OUT`, ares
`frame.raw.idxseq`) and selects the **first frame at which neither side is
uniform**. Uniformity is the notion `diff-frame.py` already uses: over exactly
the pixels that are compared, one side holds a single colour. The selector is
deterministic and deliberately not score-maximising.

Classification:

* `both-rendered` - a selected frame exists; `video_pct` is the index
  agreement over the compared pixels at that frame.
* `no-content` - both sides uniform for the whole window; `video_pct` is
  `None` and the row is never scored 100.
* `ours-never-rendered` / `ares-never-rendered` - one side is uniform
  throughout while the other renders. A named finding, not a score.
* `no-overlap` - both sides render, but never on the same frame. Also a named
  finding; there is no honest pair to compare.

A blank-equal pair can therefore never score 100: if the selected frame were
uniform on either side it would not have been selected.
"""

from __future__ import annotations

import argparse
import sys
from array import array

NO_CONTENT = "no-content"
BOTH_RENDERED = "both-rendered"
OURS_NEVER_RENDERED = "ours-never-rendered"
ARES_NEVER_RENDERED = "ares-never-rendered"
NO_OVERLAP = "no-overlap"

FRAME_RULE = "first-both-rendered"


def _read(path, width, height):
    """Return (data, bytes-per-frame, frame-count) for a u16 LE sequence."""
    if width <= 0 or height <= 0:
        raise ValueError(f"{path}: invalid geometry {width}x{height}")
    stride = width * height * 2
    with open(path, "rb") as handle:
        data = handle.read()
    if len(data) % stride:
        raise ValueError(
            f"{path}: {len(data)} bytes are not a whole number of "
            f"{width}x{height} u16 frames (does the title switch overscan, "
            f"hi-res or interlace mid-run?)"
        )
    return data, stride, len(data) // stride


def _u16(data, start, count):
    values = array("H")
    values.frombytes(data[start:start + count * 2])
    if sys.byteorder != "little":
        values.byteswap()
    return values


def _uniform(values):
    """True when every compared pixel has the same value (single colour)."""
    return not values or min(values) == max(values)


def _crop(frame, width, x0, y0, sx, crop_width, crop_height):
    """Extract the window `diff-frame.py` compares.

    Ours pixel (x, y) is compared with ares pixel (x0 + x*sx, y0 + y).
    """
    out = array("H")
    for y in range(crop_height):
        start = (y0 + y) * width + x0
        out.extend(frame[start:start + crop_width * sx:sx])
    return out


def analyse(
    ours_path,
    ares_path,
    *,
    ours_width,
    ours_height,
    ares_width,
    ares_height,
    x0=26,
    y0=9,
    sx=2,
):
    """Return the comparable-frame decision for two index sequences.

    The crop arguments are the same ones `diff-frame.py` uses, so the region
    checked for uniformity is exactly the region the RGBA score compares.
    """
    if x0 < 0 or y0 < 0 or sx < 1:
        raise ValueError(f"invalid crop x0={x0} y0={y0} sx={sx}")
    if x0 + (ours_width - 1) * sx >= ares_width:
        raise ValueError("crop window is wider than the ares frame")
    if y0 + ours_height > ares_height:
        raise ValueError("crop window is taller than the ares frame")

    ours_data, ours_stride, ours_frames = _read(ours_path, ours_width, ours_height)
    ares_data, ares_stride, ares_frames = _read(ares_path, ares_width, ares_height)
    if ours_frames != ares_frames:
        raise ValueError(
            f"frame count differs: ours {ours_frames}, ares {ares_frames}"
        )

    pixels = ours_width * ours_height
    selected = None
    selected_ours = None
    selected_ares = None
    co_rendered = 0
    ours_rendered = 0
    ares_rendered = 0

    for index in range(ours_frames):
        ours = _u16(ours_data, index * ours_stride, pixels)
        ares_full = _u16(ares_data, index * ares_stride, ares_width * ares_height)
        ares = _crop(ares_full, ares_width, x0, y0, sx, ours_width, ours_height)

        ours_blank = _uniform(ours)
        ares_blank = _uniform(ares)
        if not ours_blank:
            ours_rendered += 1
        if not ares_blank:
            ares_rendered += 1
        if not ours_blank and not ares_blank:
            co_rendered += 1
            if selected is None:
                selected = index
                selected_ours = ours
                selected_ares = ares

    if selected is not None:
        agree = sum(1 for a, b in zip(selected_ours, selected_ares) if a == b)
        video_pct = 100.0 * agree / pixels
        content_class = BOTH_RENDERED
    else:
        video_pct = None
        if ours_rendered == 0 and ares_rendered == 0:
            content_class = NO_CONTENT
        elif ours_rendered == 0:
            content_class = OURS_NEVER_RENDERED
        elif ares_rendered == 0:
            content_class = ARES_NEVER_RENDERED
        else:
            content_class = NO_OVERLAP

    return {
        "frame_rule": FRAME_RULE,
        "frames": ours_frames,
        "content_class": content_class,
        "selected_frame": selected,
        "co_rendered_frames": co_rendered,
        "ours_rendered_frames": ours_rendered,
        "ares_rendered_frames": ares_rendered,
        "video_pct": video_pct,
    }


def main(argv=None):
    parser = argparse.ArgumentParser(
        description="Select the first frame at which both index sequences render.",
        formatter_class=argparse.RawDescriptionHelpFormatter,
        epilog=__doc__,
    )
    parser.add_argument("--ours", required=True, help="unko IDXSEQ_OUT path")
    parser.add_argument("--ours-width", type=int, default=256)
    parser.add_argument("--ours-height", type=int, default=224)
    parser.add_argument("--ares", required=True, help="ares frame.raw.idxseq path")
    parser.add_argument("--ares-width", type=int, default=564)
    parser.add_argument("--ares-height", type=int, default=242)
    parser.add_argument("--x0", type=int, default=26)
    parser.add_argument("--y0", type=int, default=9)
    parser.add_argument("--sx", type=int, default=2)
    parser.add_argument("--json", action="store_true", help="print a JSON object")
    args = parser.parse_args(argv)

    result = analyse(
        args.ours,
        args.ares,
        ours_width=args.ours_width,
        ours_height=args.ours_height,
        ares_width=args.ares_width,
        ares_height=args.ares_height,
        x0=args.x0,
        y0=args.y0,
        sx=args.sx,
    )
    if args.json:
        import json

        print(json.dumps(result))
    else:
        for key, value in result.items():
            if key == "video_pct" and value is not None:
                value = f"{value:.3f}"
            print(f"{key + ':':<22}{value}")
    return 0 if result["content_class"] == BOTH_RENDERED else 1


if __name__ == "__main__":
    raise SystemExit(main())
