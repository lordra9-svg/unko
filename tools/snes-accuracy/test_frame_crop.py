"""The capture-size -> crop table `run.py` uses.

No ROMs: the table is data. The end-to-end behaviour of the arguments (a
240-row frame scoring 100.000 at the chosen row and materially worse at the row
the runner used before 2026-12-10) is pinned with synthetic frames in
`tools/snes-oracle/test_diff_frame.py`.
"""

import os
import sys
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

from frame_crop import frame_crop_args


def args_dict(args):
    out = {}
    index = 0
    while index < len(args):
        out[args[index]] = args[index + 1]
        index += 2
    return out


class FrameCropTests(unittest.TestCase):
    def test_ntsc_progressive_uses_the_comparator_defaults(self):
        self.assertEqual(
            args_dict(frame_crop_args("NTSC", 256 * 224 * 4)),
            {
                "--ours-w": "256",
                "--ours-h": "224",
                "--ares-h": "242",
                "--x0": "26",
                "--y0": "9",
            },
        )

    def test_pal_progressive_keeps_its_measured_crop(self):
        self.assertEqual(
            args_dict(frame_crop_args("PAL", 256 * 224 * 4)),
            {
                "--ours-w": "256",
                "--ours-h": "224",
                "--ares-h": "288",
                "--x0": "22",
                "--y0": "29",
            },
        )

    def test_ntsc_overscan_starts_at_ares_row_zero(self):
        # ares places the 240-line field at the top of the 564x242 dump. Row 1
        # (the old value) shifted every compared row by one; row 9 does not fit.
        crop = args_dict(frame_crop_args("NTSC", 256 * 240 * 4))
        self.assertEqual(crop["--ours-h"], "240")
        self.assertEqual(crop["--ares-h"], "242")
        self.assertEqual(crop["--y0"], "0")

    def test_pal_overscan_starts_at_ares_row_twenty(self):
        crop = args_dict(frame_crop_args("PAL", 256 * 240 * 4))
        self.assertEqual(crop["--ours-h"], "240")
        self.assertEqual(crop["--ares-h"], "288")
        self.assertEqual(crop["--y0"], "20")

    def test_overscan_offset_is_nine_rows_above_progressive(self):
        for region in ("NTSC", "PAL"):
            progressive = args_dict(frame_crop_args(region, 256 * 224 * 4))
            overscan = args_dict(frame_crop_args(region, 256 * 240 * 4))
            self.assertEqual(
                int(progressive["--y0"]) - int(overscan["--y0"]), 9,
                f"{region}: overscan crop should start 9 ares rows higher",
            )

    def test_hires_rows_use_one_ares_column_per_pixel(self):
        crop = args_dict(frame_crop_args("NTSC", 512 * 240 * 4))
        self.assertEqual(crop["--ours-w"], "512")
        self.assertEqual(crop["--sx"], "1")
        self.assertEqual(crop["--y0"], "0")

    def test_every_crop_fits_inside_the_ares_dump(self):
        for region in ("NTSC", "PAL"):
            for width, height in ((256, 224), (256, 240), (512, 224), (512, 240)):
                crop = args_dict(frame_crop_args(region, width * height * 4))
                self.assertLessEqual(
                    int(crop["--y0"]) + int(crop["--ours-h"]),
                    int(crop["--ares-h"]),
                    f"{region} {width}x{height}: crop runs past the ares dump",
                )
                sx = int(crop.get("--sx", "2"))
                self.assertLess(
                    int(crop["--x0"]) + (int(crop["--ours-w"]) - 1) * sx,
                    int(crop["--ares-w"]) if "--ares-w" in crop else 564,
                )

    def test_unknown_geometry_is_rejected(self):
        with self.assertRaises(ValueError):
            frame_crop_args("NTSC", 256 * 256 * 4)


if __name__ == "__main__":
    unittest.main()
