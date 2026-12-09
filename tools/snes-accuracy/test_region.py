"""Unit tests for the SNES region decision and ares canvas guard.

No ROMs and no emulator: the guard takes a byte count or a synthetic fixture.
"""

import os
import tempfile
import unittest

import region


class RegionForCountryTests(unittest.TestCase):
    def test_pal_countries(self):
        for country in (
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
        ):
            self.assertEqual(region.region_for_country(country), "PAL", country)

    def test_ntsc_countries(self):
        # USA/Canada, Japan, Korea and Brazil (PAL-M is 60 Hz) stay NTSC.
        for country in ("USA / Canada", "Japan", "Korea", "Brazil", "Unknown", "", None):
            self.assertEqual(region.region_for_country(country), "NTSC", repr(country))

    def test_whitespace_is_stripped(self):
        self.assertEqual(region.region_for_country(" Europe\n"), "PAL")


class CanvasTests(unittest.TestCase):
    def test_expected_canvas(self):
        self.assertEqual(region.expected_canvas("NTSC"), (564, 242))
        self.assertEqual(region.expected_canvas("PAL"), (564, 288))
        self.assertEqual(region.expected_bytes("NTSC"), 545952)
        self.assertEqual(region.expected_bytes("PAL"), 649728)

    def test_unknown_region_is_rejected(self):
        with self.assertRaises(ValueError):
            region.expected_canvas("PAL-M")

    def test_canvas_dims(self):
        self.assertEqual(region.canvas_dims(545952), (564, 242))
        self.assertEqual(region.canvas_dims(649728), (564, 288))

    def test_canvas_dims_rejects_a_partial_frame(self):
        with self.assertRaises(ValueError):
            region.canvas_dims(545952 + 3)

    def test_matching_size_passes(self):
        region.check_canvas_size(545952, "NTSC")
        region.check_canvas_size(649728, "PAL")

    def test_mismatched_size_reports_both_numbers(self):
        # The defect: an NTSC header scored against a 564x288 PAL capture.
        with self.assertRaises(RuntimeError) as caught:
            region.check_canvas_size(649728, "NTSC")
        message = str(caught.exception)
        self.assertIn("649728", message)
        self.assertIn("545952", message)
        self.assertIn("288", message)
        self.assertIn("242", message)
        self.assertIn("NTSC", message)

    def test_non_frame_size_reports_both_numbers(self):
        with self.assertRaises(RuntimeError) as caught:
            region.check_canvas_size(1234, "PAL")
        message = str(caught.exception)
        self.assertIn("1234", message)
        self.assertIn("649728", message)
        self.assertIn("PAL", message)


class CheckCaptureCanvasTests(unittest.TestCase):
    def _fixture(self, size):
        handle, path = tempfile.mkstemp(prefix="frame-", suffix=".raw", dir=os.environ.get("TMPDIR") or None)
        with os.fdopen(handle, "wb") as out:
            out.truncate(size)
        self.addCleanup(os.unlink, path)
        return path

    def test_accepts_the_expected_canvas(self):
        region.check_capture_canvas(self._fixture(649728), "PAL")

    def test_rejects_a_different_canvas(self):
        path = self._fixture(649728)
        with self.assertRaises(RuntimeError):
            region.check_capture_canvas(path, "NTSC")


if __name__ == "__main__":
    unittest.main()
