"""Synthetic tests for diff-frame.py's uniform-frame classification.

No ROMs and no emulator: both framebuffers are generated here. The geometry is
the default NTSC one (ares 564x242, visible 256x224 at 26,9, horizontal scale
2), so the tests also pin the crop used by the runner.
"""

import os
import re
import subprocess
import sys
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
DIFF = os.path.join(HERE, "diff-frame.py")

OURS_W, OURS_H = 256, 224
ARES_W, ARES_H = 564, 242
X0, Y0, SX = 26, 9, 2


def write_frame(path, width, height, pixel):
    buffer = bytearray(width * height * 4)
    for y in range(height):
        for x in range(width):
            r, g, b, a = pixel(x, y)
            offset = (y * width + x) * 4
            buffer[offset:offset + 4] = bytes((r, g, b, a))
    with open(path, "wb") as handle:
        handle.write(buffer)


def write_pair(directory, ours_pixel, ares_pixel, border=(0xFF, 0x00, 0xFF, 0xFF)):
    ours = os.path.join(directory, "ours.raw")
    ares = os.path.join(directory, "ares.raw")
    write_frame(ours, OURS_W, OURS_H, ours_pixel)

    def ares_pixel_in_region(x, y):
        if X0 <= x < X0 + OURS_W * SX and Y0 <= y < Y0 + OURS_H:
            return ares_pixel((x - X0) // SX, y - Y0)
        return border

    write_frame(ares, ARES_W, ARES_H, ares_pixel_in_region)
    return ours, ares


def run(ours, ares, *extra):
    process = subprocess.run(
        [sys.executable, DIFF, ours, ares, *extra], capture_output=True, text=True
    )
    return process.returncode, process.stdout


class UniformClassificationTests(unittest.TestCase):
    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory()
        self.directory = self._tmp.name

    def tearDown(self):
        self._tmp.cleanup()

    def test_identical_uniform_scores_100(self):
        # Two engines agreeing on the same blank frame: full agreement.
        ours, ares = write_pair(
            self.directory,
            lambda x, y: (0x10, 0x20, 0x30, 0xFF),
            lambda x, y: (0x10, 0x20, 0x30, 0xFF),
        )
        code, out = run(ours, ares)
        self.assertEqual(code, 0)
        self.assertIn("exact:       57344 (100.000%)", out)
        self.assertIn("uniform:     equal", out)

    def test_identical_uniform_scores_100_ignores_ares_border(self):
        # The border outside the cropped visible area must not make the
        # compared region non-uniform.
        ours, ares = write_pair(
            self.directory,
            lambda x, y: (0x00, 0x00, 0x00, 0xFF),
            lambda x, y: (0x00, 0x00, 0x00, 0xFF),
            border=(0xFF, 0xFF, 0x00, 0xFF),
        )
        code, out = run(ours, ares)
        self.assertEqual(code, 0)
        self.assertIn("uniform:     equal", out)

    def test_differing_uniform_is_classified_not_hidden(self):
        # Both blank, different colours: raw exact is 0, but the classification
        # lets the runner exclude and flag it instead of counting a mismatch.
        ours, ares = write_pair(
            self.directory,
            lambda x, y: (0x90, 0x90, 0x90, 0xFF),
            lambda x, y: (0x80, 0x80, 0x80, 0xFF),
        )
        code, out = run(ours, ares)
        self.assertEqual(code, 1)
        self.assertIn("exact:       0 (0.000%)", out)
        self.assertIn("uniform:     differing", out)

    def test_one_blank_against_content_is_mixed(self):
        # Ours never rendered; ares did. This is a real miss, not agreement.
        ours, ares = write_pair(
            self.directory,
            lambda x, y: (0x00, 0x00, 0x00, 0xFF),
            lambda x, y: (0x20, 0x40, 0x80, 0xFF) if x % 2 else (0xF0, 0x10, 0x10, 0xFF),
        )
        code, out = run(ours, ares)
        self.assertEqual(code, 1)
        self.assertIn("uniform:     mixed", out)

    def test_content_frame_is_not_uniform(self):
        pattern = lambda x, y: ((x * 7) % 256, (y * 5) % 256, ((x + y) * 3) % 256, 0xFF)
        ours, ares = write_pair(self.directory, pattern, pattern)
        code, out = run(ours, ares)
        self.assertEqual(code, 0)
        self.assertIn("uniform:     no", out)


class QuantizeTests(unittest.TestCase):
    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory()
        self.directory = self._tmp.name

    def tearDown(self):
        self._tmp.cleanup()

    def test_mednafen_expansion_difference_is_visible_by_default(self):
        # Mednafen expands 5-bit 31 to 248, ares rounds to 255.
        ours, ares = write_pair(
            self.directory,
            lambda x, y: (248, 248, 248, 0xFF),
            lambda x, y: (255, 255, 255, 0xFF),
        )
        code, out = run(ours, ares)
        self.assertEqual(code, 1)
        self.assertIn("exact:       0 (0.000%)", out)
        self.assertIn("uniform:     differing", out)

    def test_quantize_bits_5_compares_the_native_channel(self):
        ours, ares = write_pair(
            self.directory,
            lambda x, y: (248, 248, 248, 0xFF),
            lambda x, y: (255, 255, 255, 0xFF),
        )
        code, out = run(ours, ares, "--quantize-bits", "5")
        self.assertEqual(code, 0)
        self.assertIn("quantized:   top 5 bits per channel", out)
        self.assertIn("exact:       57344 (100.000%)", out)
        self.assertIn("uniform:     equal", out)


OVERSCAN_H = 240
# ares writes a fixed 564x242 (NTSC) dump and puts the 240-line overscan field
# at the top of it, so the crop for a full 240-row comparison starts at row 0.
OVERSCAN_ARES_Y0 = 0


def write_overscan_pair(directory, pattern, top=0, height=OVERSCAN_H,
                        ares_top=OVERSCAN_ARES_Y0):
    """Write an overscan pair: our rows `top..top+height-1` against an ares dump.

    The ares dump is the same 564x242 canvas as the progressive fixture, but the
    240-line field occupies rows `ares_top..ares_top+239` (border below), which
    is where ares puts it. `top` lets a test hand the comparator the canonical
    224-row window (our rows 9..232) instead of the whole field.
    """
    ours = os.path.join(directory, "ours.raw")
    ares = os.path.join(directory, "ares.raw")
    write_frame(ours, OURS_W, height, lambda x, y: pattern(x, top + y))

    def ares_pixel(x, y):
        field_y = y - ares_top
        if X0 <= x < X0 + OURS_W * SX and 0 <= field_y < OVERSCAN_H:
            return pattern((x - X0) // SX, field_y)
        return (0xFF, 0x00, 0xFF, 0xFF)  # border ares leaves around the field

    write_frame(ares, ARES_W, ARES_H, ares_pixel)
    return ours, ares


def exact_pct(stdout):
    match = re.search(r"exact:\s+\d+\s+\(([0-9.]+)%\)", stdout)
    return float(match.group(1)) if match else None


class OverscanOffsetTests(unittest.TestCase):
    """A 240-line frame is aligned at ares row 0, not at the progressive row 9.

    The four overscan titles in the ledger were scored with ares row 1, which
    shifts every compared row by one; Pagemaster (USA) read 65.542% and Rampart
    (USA) 39.777% for that reason alone.
    """

    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory()
        self.directory = self._tmp.name

    def tearDown(self):
        self._tmp.cleanup()

    @staticmethod
    def pattern(x, y):
        return ((x * 3) % 256, (y * 5) % 256, (x + y * 7) % 256, 0xFF)

    def test_full_overscan_frame_is_exact_at_row_zero(self):
        ours, ares = write_overscan_pair(self.directory, self.pattern)
        code, out = run(ours, ares, "--ours-h", str(OVERSCAN_H),
                        "--y0", str(OVERSCAN_ARES_Y0))
        self.assertEqual(code, 0)
        self.assertIn("exact:       61440 (100.000%)", out)

    def test_old_row_one_offset_is_materially_worse(self):
        # The value run.py used before 2026-12-10. Every row is off by one, so
        # only a frame that is mostly blank could score well here.
        ours, ares = write_overscan_pair(self.directory, self.pattern)
        code, out = run(ours, ares, "--ours-h", str(OVERSCAN_H), "--y0", "1")
        self.assertEqual(code, 1)
        self.assertLess(exact_pct(out), 50.0)

    def test_canonical_window_is_exact_at_row_nine(self):
        # The canonical 224-row window of a 240-line frame (our rows 9..232)
        # against the same dump: the same alignment, at ares row 9. This is the
        # measurement the geometry branch reported as y0=9 -> 100.000%.
        ours, ares = write_overscan_pair(self.directory, self.pattern, top=9,
                                         height=224)
        code, out = run(ours, ares, "--y0", "9")
        self.assertEqual(code, 0)
        self.assertIn("exact:       57344 (100.000%)", out)

    def test_canonical_window_is_materially_worse_at_row_one(self):
        ours, ares = write_overscan_pair(self.directory, self.pattern, top=9,
                                         height=224)
        code, out = run(ours, ares, "--y0", "1")
        self.assertEqual(code, 1)
        self.assertLess(exact_pct(out), 50.0)

    def test_crop_past_the_dump_is_a_named_error(self):
        # y0=9 with a 240-row frame reads rows 9..248 of a 242-row dump. That is
        # a geometry mistake, so it must not surface as an IndexError.
        ours, ares = write_overscan_pair(self.directory, self.pattern)
        process = subprocess.run(
            [sys.executable, DIFF, ours, ares, "--ours-h", str(OVERSCAN_H),
             "--y0", "9"],
            capture_output=True, text=True,
        )
        self.assertNotEqual(process.returncode, 0)
        self.assertIn("crop does not fit", process.stderr)
        self.assertNotIn("Traceback", process.stderr)


if __name__ == "__main__":
    unittest.main()
