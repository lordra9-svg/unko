"""Region decision and ares canvas guard for the SNES accuracy harness.

The harness derives the video region from the cartridge header country byte,
but ares chooses its own region: `ARES_REGION` when set, otherwise the mia game
database. Homebrew, beta, proto, unlicensed and pirate images have no mia entry,
so ares can fall back to PAL even when the header says NTSC. The capture is then
564x288 while the harness crops 242 NTSC lines and silently scores the wrong
canvas. Older ledger rows can also carry a stale `region` field that disagrees
with the header. These helpers keep the region choice and the canvas check in
one place.
"""

from __future__ import annotations

import os

# Country names printed by snes-info (header.country_name()). Must match
# unko-snes' region_for_country: Europe and its national variants, China,
# Australia and Russia are 50 Hz PAL. Brazil's PAL-M is 60 Hz, so it stays NTSC.
PAL_COUNTRIES = frozenset(
    {
        "Europe",
        "Sweden",
        "Finland",
        "Denmark",
        "France",
        "Netherlands",
        "Norway",
        "Germany",
        "Italy",
        "China",
        "Australia",
        "Spain",
        "Russia",
    }
)

# ares' --dump-frame writes RGBA8: 564 columns, 242 lines at NTSC and 288 at PAL.
CANVAS_WIDTH = 564
CANVAS_HEIGHT = {"NTSC": 242, "PAL": 288}
BYTES_PER_PIXEL = 4


def region_for_country(country):
    """Return the ares region name ("NTSC" or "PAL") for a header country."""
    return "PAL" if (country or "").strip() in PAL_COUNTRIES else "NTSC"


def expected_canvas(region):
    """Return (width, height) that ares must dump for this region."""
    try:
        height = CANVAS_HEIGHT[region]
    except KeyError:
        raise ValueError(f"unknown region {region!r}; expected NTSC or PAL") from None
    return CANVAS_WIDTH, height


def expected_bytes(region):
    """Return the exact RGBA8 byte size ares must dump for this region."""
    width, height = expected_canvas(region)
    return width * height * BYTES_PER_PIXEL


def canvas_dims(size):
    """Decode an ares frame.raw byte size into (width, height)."""
    stride = CANVAS_WIDTH * BYTES_PER_PIXEL
    if size <= 0 or size % stride:
        raise ValueError(
            f"{size} bytes is not a whole {CANVAS_WIDTH}-column RGBA8 frame"
        )
    return CANVAS_WIDTH, size // stride


def check_canvas_size(size, region):
    """Fail loudly when an ares dump is not the canvas the region implies."""
    width, height = expected_canvas(region)
    expected = width * height * BYTES_PER_PIXEL
    # An interlaced frame stacks both fields, so the canvas is twice as tall.
    if size in (expected, expected * 2):
        return
    try:
        actual_w, actual_h = canvas_dims(size)
        actual = f"{size} bytes ({actual_w}x{actual_h})"
    except ValueError:
        actual = f"{size} bytes (not a 564-column RGBA8 frame)"
    raise RuntimeError(
        f"ares canvas does not match region {region}: "
        f"captured {actual}, expected {expected} bytes ({width}x{height}). "
        "Refusing to compare mismatched canvases; pin ARES_REGION and re-capture."
    )


def check_capture_canvas(path, region):
    """Check an existing ares frame.raw against the region's canvas."""
    check_canvas_size(os.path.getsize(path), region)
