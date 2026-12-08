"""Unit tests for the SNES frame-diff scoring decision.

No ROMs and no emulator: the comparator output is synthetic text.
"""

import unittest

import frame_metric


class ParseUniformTests(unittest.TestCase):
    def test_reads_the_classification(self):
        for value in ("equal", "differing", "mixed", "no"):
            text = f"pixels: 57344\nexact: 0 (0.000%)\nuniform:     {value}\n"
            self.assertEqual(frame_metric.parse_uniform(text), value)

    def test_missing_classification_is_none(self):
        self.assertIsNone(frame_metric.parse_uniform("pixels: 57344\n"))


class VideoFieldsTests(unittest.TestCase):
    def test_identical_uniform_stays_scored(self):
        # Two engines agreeing on the same blank frame must score 100.
        self.assertEqual(
            frame_metric.video_fields(100.0, "equal"),
            {"video_pct": 100.0, "uniform": "equal"},
        )

    def test_differing_uniform_is_excluded_and_flagged(self):
        # Two blank frames with different colours carry no content; do not
        # record a 0% rendering failure for them.
        fields = frame_metric.video_fields(0.0, "differing")
        self.assertIsNone(fields["video_pct"])
        self.assertEqual(fields["uniform"], "excluded")
        self.assertIn("excluded", fields["uniform_note"])

    def test_one_blank_against_content_is_a_scored_miss(self):
        self.assertEqual(
            frame_metric.video_fields(0.0, "mixed"),
            {"video_pct": 0.0, "uniform": "mixed"},
        )

    def test_normal_content_keeps_the_percentage(self):
        self.assertEqual(
            frame_metric.video_fields(42.5, "no"),
            {"video_pct": 42.5, "uniform": "no"},
        )

    def test_absent_classification_keeps_the_percentage(self):
        self.assertEqual(frame_metric.video_fields(99.0, None), {"video_pct": 99.0})


if __name__ == "__main__":
    unittest.main()
