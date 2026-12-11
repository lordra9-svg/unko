"""The crop every captured frame geometry is compared with.

`run.py` dispatches on the byte size of the unko frame and hands the same
arguments to `tools/snes-oracle/diff-frame.py`. This module holds that table on
its own so it can be tested without a ROM, an emulator or a capture.

The 224-line (progressive) and 240-line (overscan) frames need a different
vertical offset, because ares places the two fields differently in its fixed
564x242 (NTSC) / 564x288 (PAL) dump:

* 224 lines: the picture sits below a 9-row (NTSC) / 29-row (PAL) border, so
  the crop starts at ares row 9 / 29.
* 240 lines: ares starts the overscan field 9 rows above that picture, so the
  crop starts at ares row 0 / 20. Comparing a 240-row frame at row 1 (the old
  value) shifts every row by one: Pagemaster (USA) 65.542%, Rampart (USA)
  39.777%; PAL at 29 shifts by nine: Pagemaster (Europe) 89.453%. Row 9 does not
  fit at all (9 + 240 > 242) and is now rejected by `diff-frame.py`.

Both are the same alignment for the canonical 224-row window: progressive
frame row 0 and overscan frame row 9 both land on ares row 9 (NTSC) / 29 (PAL),
which is what `comparable_frame.py` reduces every geometry to.
"""

NTSC = "NTSC"
PAL = "PAL"

# Frame sizes the runner knows how to crop: (width, height, columns per pixel).
_GEOMETRY = {
    256 * 224 * 4: (256, 224, 2),
    256 * 240 * 4: (256, 240, 2),
    512 * 224 * 4: (512, 224, 1),
    512 * 240 * 4: (512, 240, 1),
}

# ares dump geometry and the row its picture starts on, per region.
_ARES = {
    NTSC: {"height": 242, "x0": 26, "progressive_y0": 9, "overscan_y0": 0},
    PAL: {"height": 288, "x0": 22, "progressive_y0": 29, "overscan_y0": 20},
}


def frame_crop_args(region, size):
    """Return the `diff-frame.py` arguments for one captured frame size.

    `region` is `NTSC` or `PAL`; `size` is the byte length of the unko RGBA
    frame. Raises `ValueError` for a geometry the comparator cannot crop.
    """
    try:
        width, height, sx = _GEOMETRY[size]
    except KeyError:
        raise ValueError(f"unsupported frame geometry {size} bytes") from None
    ares = _ARES[region]
    y0 = ares["overscan_y0"] if height == 240 else ares["progressive_y0"]
    args = [
        "--ours-w", str(width),
        "--ours-h", str(height),
        "--ares-h", str(ares["height"]),
        "--x0", str(ares["x0"]),
        "--y0", str(y0),
    ]
    if sx != 2:
        args += ["--sx", str(sx)]
    return args
