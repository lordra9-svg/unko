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

Frame geometry
--------------

ares writes a fixed 564x242 (NTSC) or 564x288 (PAL) canvas. unko writes the
frame's native geometry, which can change between frames: 256x224 normally,
256x240 with overscan (239 active lines), 448/480 high when interlaced, and
512-wide in hi-res modes. `snes-info` therefore writes `<IDXSEQ_OUT>.index`
beside the raw stream: a version line and one
`frame offset width height flags` line per frame. The raw stream itself stays
byte-compatible with ares' `frame.raw.idxseq`. Without an index the reader
falls back to a single fixed geometry, which is what ares still provides.

The comparison has one canonical geometry: the same 256x224 window
`diff-frame.py` already takes from ares at `x0=26, y0=9, sx=2` (NTSC). Each
unko frame is reduced to that window before uniformity and equality are
measured:

* 224-line progressive: used as-is.
* 239/240-line overscan: rows 9..232. With overscan ares' DAC row pointer loses
  the 8-row vertical offset, so its canonical window starts at active line 9
  instead of line 1; the top nine rows (border plus lines 1-8) and the bottom
  seven (lines 233-239) fall outside the canonical window and are discarded.
* 448/480-line interlaced: the current field (every other row) is taken to get
  224 (or 240, then the overscan crop). The other field is the previous frame's
  rows and is discarded explicitly; it is not merged into the comparison.
* 512-wide hi-res: classified `hires-unsupported` and never scored. It is not
  cropped to `something plausible`.

A frame whose geometry cannot be reduced has a named class and is never
silently dropped: the result records how many frames were unsupported and, if
no supported co-rendered frame exists, the row's class says why.

Classification:

* `both-rendered` - a selected frame exists; `video_pct` is the index
  agreement over the compared pixels at that frame.
* `no-content` - both sides uniform for the whole window; `video_pct` is
  `None` and the row is never scored 100.
* `ours-never-rendered` / `ares-never-rendered` - one side is uniform
  throughout while the other renders. A named finding, not a score.
* `no-overlap` - both sides render, but never on the same frame. Also a named
  finding; there is no honest pair to compare.
* `hires-unsupported` / `geometry-unsupported` - no supported co-rendered
  frame exists and at least one frame could not be reduced to the canonical
  window.

A blank-equal pair can therefore never score 100: if the selected frame were
uniform on either side it would not have been selected.
"""

from __future__ import annotations

import argparse
import os
import sys
from array import array
from typing import NamedTuple

NO_CONTENT = "no-content"
BOTH_RENDERED = "both-rendered"
OURS_NEVER_RENDERED = "ours-never-rendered"
ARES_NEVER_RENDERED = "ares-never-rendered"
NO_OVERLAP = "no-overlap"
HIRES_UNSUPPORTED = "hires-unsupported"
GEOMETRY_UNSUPPORTED = "geometry-unsupported"

FRAME_RULE = "first-both-rendered"

# Canonical comparison geometry: the window `diff-frame.py` takes from ares'
# 564x242 canvas for a 256x224 unko frame.
CANONICAL_WIDTH = 256
CANONICAL_HEIGHT = 224

# The overscan crop starts at row 9. ares removes the 8-row vertical offset when
# the SNES overscan area is enabled, and the canonical window starts at active
# line 9 in both NTSC (y0=9) and PAL (y0=29, 20-row border), so the row offset
# inside a 240-line frame is 9 regardless of region.
OVERSCAN_TOP = 9

INDEX_SUFFIX = ".index"
INDEX_VERSION = "unko idxseq index v1"

FLAG_HIRES = 0x01
FLAG_INTERLACE = 0x02
FLAG_OVERSCAN = 0x04
FLAG_FIELD = 0x08


class FrameGeometry(NamedTuple):
    """One frame's placement in the unko index stream."""

    offset: int
    width: int
    height: int
    flags: int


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


def _read_index(path):
    """Parse the per-frame geometry index that `snes-info` writes."""
    geometries = []
    expected_offset = 0
    with open(path, "r", encoding="ascii") as handle:
        header = handle.readline().strip()
        if header != f"# {INDEX_VERSION}":
            raise ValueError(f"{path}: not a {INDEX_VERSION!r} file ({header!r})")
        for line_number, line in enumerate(handle, start=2):
            line = line.strip()
            if not line or line.startswith("#"):
                continue
            fields = line.split()
            if len(fields) != 5:
                raise ValueError(
                    f"{path}:{line_number}: expected 'frame offset width height "
                    f"flags', got {line!r}"
                )
            frame, offset, width, height, flags = (int(v) for v in fields)
            if frame != len(geometries):
                raise ValueError(
                    f"{path}:{line_number}: frame {frame} out of order "
                    f"(expected {len(geometries)})"
                )
            if width <= 0 or height <= 0:
                raise ValueError(
                    f"{path}:{line_number}: invalid geometry {width}x{height}"
                )
            if offset != expected_offset:
                raise ValueError(
                    f"{path}:{line_number}: offset {offset} does not follow the "
                    f"previous frame (expected {expected_offset})"
                )
            expected_offset += width * height * 2
            geometries.append(FrameGeometry(offset, width, height, flags))
    if not geometries:
        raise ValueError(f"{path}: index contains no frames")
    return geometries, expected_offset


def _read_ours(path, index_path, width, height):
    """Read the unko stream with its per-frame geometry, or a fixed fallback."""
    with open(path, "rb") as handle:
        data = handle.read()
    if index_path is None or not os.path.exists(index_path):
        if width <= 0 or height <= 0:
            raise ValueError(f"{path}: invalid geometry {width}x{height}")
        stride = width * height * 2
        if len(data) % stride:
            raise ValueError(
                f"{path}: {len(data)} bytes are not a whole number of "
                f"{width}x{height} u16 frames and no geometry index was found "
                f"at {index_path or path + INDEX_SUFFIX} (does the title switch "
                f"overscan, hi-res or interlace mid-run?)"
            )
        count = len(data) // stride
        return data, [
            FrameGeometry(index * stride, width, height, 0)
            for index in range(count)
        ]
    geometries, expected_size = _read_index(index_path)
    if expected_size != len(data):
        raise ValueError(
            f"{path}: stream is {len(data)} bytes but {index_path} describes "
            f"{expected_size} bytes"
        )
    return data, geometries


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


def _canonical(frame, geometry, width=CANONICAL_WIDTH, height=CANONICAL_HEIGHT):
    """Reduce one unko frame to the canonical comparison window.

    Returns `(pixels, reduction_label)` on success and `(None, class)` when
    the geometry cannot be reduced without inventing pixels.
    """
    if geometry.width != width:
        if geometry.width > width:
            return None, HIRES_UNSUPPORTED
        return None, GEOMETRY_UNSUPPORTED

    shape = geometry.height
    if shape == height:
        rows = range(height)
        if width == CANONICAL_WIDTH and height == CANONICAL_HEIGHT:
            label = f"{width}x{height} progressive (no reduction)"
        else:
            label = f"{width}x{shape} fixed (no reduction)"
    elif shape in (239, 240):
        if OVERSCAN_TOP + height > shape:
            return None, GEOMETRY_UNSUPPORTED
        rows = range(OVERSCAN_TOP, OVERSCAN_TOP + height)
        bottom = shape - OVERSCAN_TOP - height
        label = (
            f"overscan {shape}->{height} (rows {OVERSCAN_TOP}"
            f"..{OVERSCAN_TOP + height - 1}; dropped {OVERSCAN_TOP} top "
            f"+ {bottom} bottom)"
        )
    elif shape in (448, 480):
        field = 1 if geometry.flags & FLAG_FIELD else 0
        if shape == 448:
            start = field
            label = (
                f"interlace 448->{height} (field {field}; every other row, "
                f"second field discarded)"
            )
        else:
            start = OVERSCAN_TOP * 2 + field
            label = (
                f"interlace overscan 480->{height} (field {field}; current "
                f"field rows {start}..{start + 2 * (height - 1)}, second field "
                f"discarded)"
            )
        rows = range(start, start + height * 2, 2)
    else:
        return None, GEOMETRY_UNSUPPORTED

    out = array("H")
    for y in rows:
        start = y * geometry.width
        out.extend(frame[start:start + width])
    return out, label


def analyse(
    ours_path,
    ares_path,
    *,
    ours_width=CANONICAL_WIDTH,
    ours_height=CANONICAL_HEIGHT,
    ares_width,
    ares_height,
    x0=26,
    y0=9,
    sx=2,
    ours_index=None,
):
    """Return the comparable-frame decision for two index sequences.

    `ours_width`/`ours_height` are the canonical window, not the raw unko
    geometry; the per-frame geometry comes from `ours_index` (by default
    `ours_path + ".index"` when that file exists, otherwise a single fixed
    `ours_width`x`ours_height` stream). The crop arguments are the same ones
    `diff-frame.py` uses, so the region checked for uniformity is exactly the
    region the RGBA score compares.
    """
    if x0 < 0 or y0 < 0 or sx < 1:
        raise ValueError(f"invalid crop x0={x0} y0={y0} sx={sx}")
    if ours_width <= 0 or ours_height <= 0:
        raise ValueError(f"invalid canonical geometry {ours_width}x{ours_height}")
    if x0 + (ours_width - 1) * sx >= ares_width:
        raise ValueError("crop window is wider than the ares frame")
    if y0 + ours_height > ares_height:
        raise ValueError("crop window is taller than the ares frame")

    if ours_index is None:
        candidate = ours_path + INDEX_SUFFIX
        if os.path.exists(candidate):
            ours_index = candidate
    ours_data, geometries = _read_ours(
        ours_path, ours_index, ours_width, ours_height
    )
    ares_data, ares_stride, ares_frames = _read(ares_path, ares_width, ares_height)
    ours_frames = len(geometries)
    if ours_frames != ares_frames:
        raise ValueError(
            f"frame count differs: ours {ours_frames}, ares {ares_frames}"
        )

    selected = None
    selected_ours = None
    selected_ares = None
    selected_geometry = None
    selected_reduction = None
    co_rendered = 0
    ours_rendered = 0
    ares_rendered = 0
    reduced_frames = 0
    unsupported = {HIRES_UNSUPPORTED: 0, GEOMETRY_UNSUPPORTED: 0}

    for index, geometry in enumerate(geometries):
        ours_full = _u16(
            ours_data, geometry.offset, geometry.width * geometry.height
        )
        ours, reduction = _canonical(
            ours_full, geometry, ours_width, ours_height
        )
        ares_full = _u16(ares_data, index * ares_stride, ares_width * ares_height)
        ares = _crop(ares_full, ares_width, x0, y0, sx, ours_width, ours_height)

        ares_blank = _uniform(ares)
        if not ares_blank:
            ares_rendered += 1

        if ours is None:
            unsupported[reduction] += 1
            continue

        if geometry.width != ours_width or geometry.height != ours_height:
            reduced_frames += 1
        ours_blank = _uniform(ours)
        if not ours_blank:
            ours_rendered += 1
        if not ours_blank and not ares_blank:
            co_rendered += 1
            if selected is None:
                selected = index
                selected_ours = ours
                selected_ares = ares
                selected_geometry = f"{geometry.width}x{geometry.height}"
                selected_reduction = reduction

    if selected is not None:
        agree = sum(1 for a, b in zip(selected_ours, selected_ares) if a == b)
        video_pct = 100.0 * agree / (ours_width * ours_height)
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
        # A geometry we cannot reduce is a limitation of the measurement, not
        # evidence that the title rendered nothing. Name it above the other
        # classes when no supported co-rendered frame exists.
        if unsupported[HIRES_UNSUPPORTED]:
            content_class = HIRES_UNSUPPORTED
        elif unsupported[GEOMETRY_UNSUPPORTED]:
            content_class = GEOMETRY_UNSUPPORTED

    return {
        "frame_rule": FRAME_RULE,
        "frames": ours_frames,
        "content_class": content_class,
        "selected_frame": selected,
        "selected_geometry": selected_geometry,
        "selected_reduction": selected_reduction,
        "co_rendered_frames": co_rendered,
        "ours_rendered_frames": ours_rendered,
        "ares_rendered_frames": ares_rendered,
        "reduced_frames": reduced_frames,
        "unsupported_frames": sum(unsupported.values()),
        "hires_frames": unsupported[HIRES_UNSUPPORTED],
        "geometry_unsupported_frames": unsupported[GEOMETRY_UNSUPPORTED],
        "video_pct": video_pct,
    }


def main(argv=None):
    parser = argparse.ArgumentParser(
        description="Select the first frame at which both index sequences render.",
        formatter_class=argparse.RawDescriptionHelpFormatter,
        epilog=__doc__,
    )
    parser.add_argument("--ours", required=True, help="unko IDXSEQ_OUT path")
    parser.add_argument(
        "--ours-index",
        help="per-frame geometry index (default: <ours>.index when present)",
    )
    parser.add_argument("--ours-width", type=int, default=CANONICAL_WIDTH)
    parser.add_argument("--ours-height", type=int, default=CANONICAL_HEIGHT)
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
        ours_index=args.ours_index,
    )
    if args.json:
        import json

        print(json.dumps(result))
    else:
        for key, value in result.items():
            if key == "video_pct" and value is not None:
                value = f"{value:.3f}"
            print(f"{key + ':':<28}{value}")
    return 0 if result["content_class"] == BOTH_RENDERED else 1


if __name__ == "__main__":
    raise SystemExit(main())
