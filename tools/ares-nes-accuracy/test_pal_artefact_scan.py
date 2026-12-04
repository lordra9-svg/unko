"""Unit tests for the PAL sprite-artefact classifier.

Pure: synthetic 256x240 index frames, no ROMs, no ares, no subprocesses.
"""

import unittest
from array import array

import pal_artefact_scan as scan
from rerun_index import HEIGHT, PIXELS, WIDTH

# A small renderable area inside the row, so the tests do not build a mask over
# the whole 256x240 canvas.  It deliberately stops short of the right edge.
MASK = [y * WIDTH + x for y in range(0, 2) for x in range(0, 12)]


def frame(rows):
    """Build a full frame from ``{y: {x: value}}``; everything else is 0."""
    out = array('H', [0]) * PIXELS
    for y, pixels in rows.items():
        for x, value in pixels.items():
            out[y * WIDTH + x] = value
    return out


def uniform(value):
    return array('H', [value]) * PIXELS


def content(value=1):
    out = uniform(0)
    out[0] = value
    return out


def background(value=1, x0=0, x1=11, rows=(0, 1)):
    return {y: {x: value for x in range(x0, x1 + 1)} for y in rows}


class MeasureTests(unittest.TestCase):
    def test_sprite_two_columns_late_is_fully_explained_at_plus2(self):
        # unko draws the sprite at x=2..5; ares draws it at x=4..7.
        ours = frame(background())
        ref = frame(background())
        for y in (0, 1):
            for x in range(2, 6):
                ours[y * WIDTH + x] = 5
            for x in range(4, 8):
                ref[y * WIDTH + x] = 5
        result = scan.measure_offsets(ours, ref, mask=MASK, start=0, end=1)
        # x=2,3 and x=6,7 differ on each row: 8 pixels in total.
        self.assertEqual(result['diff_pixels'], 8)
        self.assertEqual(result['plus2_explained_pct'], 100.0)
        self.assertEqual(result['zero_explained_pct'], 0.0)
        self.assertEqual(result['best_offset'], 2)
        self.assertEqual(scan.classify(
            result['diff_pixels'], result['plus2_explained_pct']),
            'oracle_capped')

    def test_half_the_differences_explained_is_partial(self):
        # Row 0 is the +2 sprite artefact (4 differing, all explained).  Row 1
        # is an unrelated colour difference (4 differing, none explained).
        ours = frame(background())
        ref = frame(background())
        for x in range(2, 6):
            ours[x] = 5
        for x in range(4, 8):
            ref[x] = 5
        for x in range(2, 6):
            ours[WIDTH + x] = 5
            ref[WIDTH + x] = 9
        result = scan.measure_offsets(ours, ref, mask=MASK, start=0, end=1)
        self.assertEqual(result['diff_pixels'], 8)
        self.assertEqual(result['plus2_explained_pct'], 50.0)
        self.assertEqual(result['best_offset'], 2)
        self.assertEqual(result['best_explained_pct'], 50.0)
        self.assertEqual(scan.classify(
            result['diff_pixels'], result['plus2_explained_pct']), 'partial')

    def test_unrelated_colour_difference_is_unexplained(self):
        ours = frame(background())
        ref = frame(background())
        for y in (0, 1):
            for x in range(2, 8):
                ours[y * WIDTH + x] = 5
                ref[y * WIDTH + x] = 9
        result = scan.measure_offsets(ours, ref, mask=MASK, start=0, end=1)
        self.assertEqual(result['diff_pixels'], 12)
        self.assertEqual(result['plus2_explained_pct'], 0.0)
        # Nothing is explained at any offset, so the tie-break keeps 0.
        self.assertEqual(result['best_offset'], 0)
        self.assertEqual(scan.classify(
            result['diff_pixels'], result['plus2_explained_pct']),
            'unexplained')

    def test_identical_frames_have_no_difference(self):
        ours = frame(background())
        result = scan.measure_offsets(ours, ours, mask=MASK, start=0, end=1)
        self.assertEqual(result['diff_pixels'], 0)
        self.assertIsNone(result['plus2_explained_pct'])
        self.assertIsNone(result['zero_explained_pct'])
        self.assertEqual(result['best_offset'], 0)
        self.assertIsNone(result['best_explained_pct'])
        self.assertEqual(scan.classify(result['diff_pixels'],
                                       result['plus2_explained_pct']),
                         'no_difference')

    def test_differing_uniform_warmup_frame_is_excluded(self):
        # Frame 0 is uniform on both sides with different colours, so it has
        # no hardware-defined answer; frame 1 is content and is scored.
        ours = uniform(5) + content(1)
        ref = uniform(7) + content(1)
        result = scan.measure_offsets(ours, ref, mask=MASK, start=0, end=2)
        self.assertEqual(result['excluded_frames'], 1)
        self.assertEqual(result['scored_frames'], 1)
        self.assertEqual(result['diff_pixels'], 0)

    def test_frame_shift_pairs_the_requested_reference_frame(self):
        # ours[0] is the changed frame, ref[1] the matching one.  Without a
        # shift frame 0 is compared with the unchanged reference; with +1 it
        # is compared with its equal.  A +2 shift has no reference frame.
        base = frame(background())
        changed = frame(background())
        for x in range(2, 8):
            changed[WIDTH + x] = 7
        ours = changed + base
        ref = base + changed
        unshifted = scan.measure_offsets(
            ours, ref, mask=MASK, start=0, end=1)
        self.assertGreater(unshifted['diff_pixels'], 0)
        shifted = scan.measure_offsets(
            ours, ref, mask=MASK, start=0, end=1, frame_shift=1)
        self.assertEqual(shifted['scored_frames'], 1)
        self.assertEqual(shifted['diff_pixels'], 0)
        outside = scan.measure_offsets(
            ours, ref, mask=MASK, start=0, end=1, frame_shift=2)
        self.assertEqual(outside['scored_frames'], 0)

    def test_out_of_range_shifted_lanes_never_match_index_zero(self):
        # A frame of index 0 against itself: at dx=+3 the three columns whose
        # reference falls past x=255 must not count as matches just because
        # the shift leaves zero lanes there.
        zeros = array('H', [0]) * PIXELS
        edge = [y * WIDTH + x
                for y in (0, 1) for x in (253, 254, 255)]
        result = scan.measure_offsets(
            zeros, zeros, mask=edge, start=0, end=1)
        self.assertEqual(result['diff_pixels'], 0)
        self.assertEqual(result['match_pct_by_offset']['0'], 100.0)
        # At +3 the valid columns stop at x=252, so none of this mask survives
        # and the out-of-range zero lanes must not be counted as matches.
        self.assertEqual(result['match_pct_by_offset']['3'], 0.0)


class ClassifyTests(unittest.TestCase):
    def test_exactly_ninety_five_is_oracle_capped(self):
        self.assertEqual(scan.classify(100, 95.0), 'oracle_capped')

    def test_below_ninety_five_is_partial(self):
        self.assertEqual(scan.classify(100, 94.9999), 'partial')

    def test_exactly_fifty_is_partial(self):
        self.assertEqual(scan.classify(100, 50.0), 'partial')

    def test_below_fifty_is_unexplained(self):
        self.assertEqual(scan.classify(100, 49.9999), 'unexplained')

    def test_zero_difference_wins_over_the_percentage(self):
        for value in (None, 0.0, 100.0):
            with self.subTest(value=value):
                self.assertEqual(scan.classify(0, value), 'no_difference')

    def test_missing_percentage_with_differences_is_unexplained(self):
        self.assertEqual(scan.classify(10, None), 'unexplained')


if __name__ == '__main__':
    unittest.main()