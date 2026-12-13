"""Synthetic tests for the interlaced last-frame comparator in run.py."""

import os
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

import run


class InterlacedComparatorTest(unittest.TestCase):
    def _frames(self, width, height, field, overscan):
        # Build one field of a deterministic pattern, interleaved into the
        # unko frame and into ares rows 2*(y+9)+field at x0=26 (512) or x*2 (256).
        ours = bytearray(width * height * 4)
        ares = bytearray(564 * 484 * 4)
        for y in range(224):
            src = 2 * (y + (9 if overscan else 0)) + field
            for x in range(width):
                pixel = bytes(((x + y) & 0xFF, (2 * x) & 0xFF, (3 * y) & 0xFF, 0xFF))
                o = (src * width + x) * 4
                ours[o:o + 4] = pixel
                scale = 2 if width == 256 else 1
                a = ((2 * (y + 9) + field) * 564 + 26 + x * scale) * 4
                ares[a:a + 4] = pixel
        return bytes(ours), bytes(ares)

    def _score(self, width, field, overscan):
        ours, ares = self._frames(width, 448, field, overscan)
        with tempfile.TemporaryDirectory() as tmp:
            ours_path = os.path.join(tmp, "ours.raw")
            ares_path = os.path.join(tmp, "ares.raw")
            with open(ours_path, "wb") as fh:
                fh.write(ours)
            with open(ares_path, "wb") as fh:
                fh.write(ares)
            flags = 0x02 | (0x04 if overscan else 0) | (0x08 if field else 0)
            return run.compare_interlaced_last(
                ours_path, ares_path, "NTSC", 0, width, 448 if not overscan else 480, flags)

    def test_hires_interlaced_matches_one_to_one(self):
        video, uniform = self._score(512, field=1, overscan=False)
        self.assertEqual(video, 100.0)
        self.assertEqual(uniform, "no")

    def test_256_interlaced_still_scales_twice(self):
        video, uniform = self._score(256, field=0, overscan=False)
        self.assertEqual(video, 100.0)

    def test_other_field_does_not_match(self):
        ours, _ = self._frames(512, 448, 1, False)
        wrong, _ = self._frames(512, 448, 0, False)
        self.assertNotEqual(ours, wrong)


if __name__ == "__main__":
    unittest.main()
