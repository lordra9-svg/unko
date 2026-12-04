"""Unit tests for the per-pixel PAL sprite-aware comparator.

Pure: synthetic 256x240 index frames and OAM bytes, no ROMs, no ares, no
subprocesses.
"""

import unittest
from array import array

import pal_sprite_aware_diff as aware
from rerun_index import HEIGHT, PIXELS, WIDTH

# A small renderable region so the tests do not build the whole canvas in every
# assertion.  It is wide and tall enough for all of the fixtures below.
REGION = [y * WIDTH + x for y in range(0, 40) for x in range(0, 60)]
STRIPE_REGION = [y * WIDTH + x for y in range(8, 20) for x in range(24, 44)]
EDGE_REGION = [y * WIDTH + x for y in range(8, 20) for x in range(248, 256)]


def blank():
    return array('H', [0]) * PIXELS


def fill(frame, x0, x1, y0, y1, value):
    """Fill the half-open rectangle ``[x0, x1) x [y0, y1)``."""
    for y in range(y0, y1):
        base = y * WIDTH
        for x in range(x0, x1):
            frame[base + x] = value


def oam_with(*sprites):
    """Build a 256-byte OAM with ``(x, y, tile, attr)`` in the first slots."""
    oam = bytearray([0xFF] * 256)
    for slot, (x, y, tile, attr) in enumerate(sprites):
        base = slot * 4
        oam[base:base + 4] = bytes([y, tile, attr, x])
    return bytes(oam)


def lane_set(rows, y, x):
    return bool((rows[y] >> (16 * x)) & 1)


class SpriteRectTests(unittest.TestCase):
    def test_y_is_one_scanline_above_the_first_visible_row(self):
        oam = oam_with((10, 9, 0x00, 0x00))
        self.assertEqual(list(aware.sprite_rects(oam)), [(10, 10, 18, 18)])

    def test_eight_by_sixteen_spans_sixteen_rows(self):
        oam = oam_with((10, 9, 0x00, 0x00))
        self.assertEqual(list(aware.sprite_rects(oam, sprite_height=16)),
                         [(10, 10, 18, 26)])

    def test_eight_by_sixteen_with_the_ares_shift(self):
        oam = oam_with((10, 9, 0x00, 0x00))
        self.assertEqual(list(aware.sprite_rects(oam, sprite_height=16,
                                                 x_shift=2)),
                         [(12, 10, 20, 26)])

    def test_hidden_and_below_the_frame_sprites_have_no_rectangle(self):
        self.assertEqual(list(aware.sprite_rects(oam_with())), [])
        # Y=0xFF is the conventional hidden value; Y=239 puts the first row
        # at scanline 240, outside the visible frame.
        self.assertEqual(list(aware.sprite_rects(oam_with((10, 0xFF, 0, 0)))),
                         [])
        self.assertEqual(list(aware.sprite_rects(oam_with((10, 239, 0, 0)))),
                         [])

    def test_partial_bottom_and_right_edges_are_clipped(self):
        oam = oam_with((10, 230, 0, 0))
        self.assertEqual(list(aware.sprite_rects(oam, sprite_height=16)),
                         [(10, 231, 18, HEIGHT)])
        oam = oam_with((250, 9, 0, 0))
        self.assertEqual(list(aware.sprite_rects(oam)), [(250, 10, 256, 18)])
        oam = oam_with((255, 9, 0, 0))
        self.assertEqual(list(aware.sprite_rects(oam)), [(255, 10, 256, 18)])

    def test_a_shifted_sprite_past_the_right_edge_has_no_rectangle(self):
        oam = oam_with((254, 9, 0, 0))
        self.assertEqual(list(aware.sprite_rects(oam, x_shift=2)), [])


class SpriteMaskTests(unittest.TestCase):
    def test_union_of_ares_shifted_and_unko_unshifted_rectangles(self):
        ares = oam_with((10, 9, 0, 0))
        unko = oam_with((30, 9, 0, 0))
        rows = aware.build_sprite_rows([
            (ares, 8, True, 2),
            (unko, 8, True, 0),
        ])
        # ares renders 10..17 at 12..19; unko stays at 30..37.
        for x in list(range(12, 20)) + list(range(30, 38)):
            self.assertTrue(lane_set(rows, 10, x), f'x={x} not masked')
        for x in (10, 11, 20, 29, 38):
            self.assertFalse(lane_set(rows, 10, x), f'x={x} unexpectedly masked')

    def test_disabled_sprites_contribute_nothing(self):
        oam = oam_with((10, 9, 0, 0))
        rows = aware.build_sprite_rows([(oam, 8, False, 0)])
        self.assertEqual(sum(aware._nonzero_lanes(row).bit_count() for row in rows),
                         0)


class CompareTests(unittest.TestCase):
    def test_only_sprites_shifted_by_two_score_100_corrected(self):
        ours = blank()
        ref = blank()
        fill(ours, 0, 60, 0, 40, 1)
        fill(ref, 0, 60, 0, 40, 1)
        # unko draws the sprite at 10..17, ares at 12..19.
        fill(ours, 10, 18, 10, 18, 5)
        fill(ref, 12, 20, 10, 18, 5)
        oam = oam_with((10, 9, 0x00, 0x00))
        rows = aware.build_sprite_rows([
            (oam, 8, True, 2),
            (oam, 8, True, 0),
        ])
        result = aware.compare_frame(ours, ref, rows, REGION)
        self.assertEqual(result['corrected_matches'], result['total'])
        self.assertEqual(result['residual'], 0)
        self.assertLess(result['uncorrected_matches'], result['total'])

    def test_only_background_shifted_by_two_is_not_corrected(self):
        ours = blank()
        ref = blank()
        fill(ours, 10, 15, 10, 18, 2)
        fill(ref, 12, 17, 10, 18, 2)
        rows = aware.build_sprite_rows([])
        result = aware.compare_frame(ours, ref, rows, REGION)
        self.assertEqual(result['corrected_matches'],
                         result['uncorrected_matches'])
        self.assertGreater(result['residual'], 0)

    def test_both_shifted_fixes_the_sprite_and_leaves_the_background(self):
        ours = blank()
        ref = blank()
        fill(ours, 10, 18, 10, 18, 5)
        fill(ref, 12, 20, 10, 18, 5)
        fill(ours, 30, 35, 10, 18, 2)
        fill(ref, 32, 37, 10, 18, 2)
        oam = oam_with((10, 9, 0x00, 0x00))
        rows = aware.build_sprite_rows([
            (oam, 8, True, 2),
            (oam, 8, True, 0),
        ])
        result = aware.compare_frame(ours, ref, rows, REGION)
        # Four background columns (30,31 and 34,35) differ on eight rows.
        self.assertEqual(result['residual'], 32)
        self.assertGreater(result['corrected_matches'],
                           result['uncorrected_matches'])
        self.assertLess(result['corrected_matches'], result['total'])

    def test_eight_by_sixteen_sprite_is_corrected_on_all_sixteen_rows(self):
        ours = blank()
        ref = blank()
        fill(ours, 10, 18, 10, 26, 5)
        fill(ref, 12, 20, 10, 26, 5)
        oam = oam_with((10, 9, 0x00, 0x00))
        rows = aware.build_sprite_rows([
            (oam, 16, True, 2),
            (oam, 16, True, 0),
        ])
        result = aware.compare_frame(ours, ref, rows, REGION)
        self.assertEqual(result['corrected_matches'], result['total'])
        self.assertEqual(result['residual'], 0)

    def test_plus_two_past_the_right_edge_stays_residual(self):
        ours = blank()
        ref = blank()
        fill(ours, 248, 256, 8, 20, 1)
        fill(ref, 248, 256, 8, 20, 1)
        # The sprite is visible at 254..255 in unko; ares' +2 copy would be
        # at 256..257, outside the frame, so it cannot be corrected.
        fill(ours, 254, 256, 10, 18, 5)
        oam = oam_with((254, 9, 0x00, 0x00))
        rows = aware.build_sprite_rows([
            (oam, 8, True, 2),
            (oam, 8, True, 0),
        ])
        result = aware.compare_frame(ours, ref, rows, EDGE_REGION)
        self.assertEqual(result['residual'], 16)
        self.assertLess(result['corrected_matches'], result['total'])
        self.assertTrue(all(pair[1] is None
                            for pair in result['pairs']))

    def test_an_agreeing_pixel_inside_a_sprite_rect_is_not_rewritten(self):
        # The rectangle covers a background stripe.  Both engines agree at 0;
        # comparing at +2 would break the stripe, so the agreeing pixel must
        # stay a match.  This is what keeps transparent sprite pixels from
        # inventing differences.
        ours = blank()
        ref = blank()
        fill(ours, 0, 20, 10, 18, 1)
        fill(ref, 0, 20, 10, 18, 1)
        fill(ours, 12, 13, 10, 18, 7)
        fill(ref, 12, 13, 10, 18, 7)
        oam = oam_with((10, 9, 0x00, 0x00))
        rows = aware.build_sprite_rows([(oam, 8, True, 0)])
        result = aware.compare_frame(ours, ref, rows, REGION)
        self.assertEqual(result['corrected_matches'], result['total'])
        self.assertEqual(result['residual'], 0)

    def test_residual_pairs_report_the_shifted_reference_value(self):
        ours = blank()
        ref = blank()
        fill(ours, 0, 20, 10, 18, 1)
        fill(ref, 0, 20, 10, 18, 1)
        fill(ours, 10, 18, 10, 18, 5)
        fill(ref, 12, 20, 10, 18, 9)  # shifted but a different colour
        oam = oam_with((10, 9, 0x00, 0x00))
        rows = aware.build_sprite_rows([
            (oam, 8, True, 2),
            (oam, 8, True, 0),
        ])
        result = aware.compare_frame(ours, ref, rows, REGION)
        self.assertGreater(result['residual'], 0)
        self.assertIn((5, 9), result['pairs'])


class MeasureFramePairsTests(unittest.TestCase):
    def _pair(self, ours, ref, shift=0, frames=1):
        seq_ours = array('H')
        seq_ref = array('H')
        for _ in range(frames):
            seq_ours.extend(ours)
            seq_ref.extend(ref)
        return seq_ours, seq_ref

    def test_no_oam_still_scores_as_uncorrected(self):
        ours = blank()
        ref = blank()
        fill(ours, 0, 60, 0, 40, 1)
        fill(ref, 0, 60, 0, 40, 1)
        seq_ours, seq_ref = self._pair(ours, ref)
        result = aware.measure_frame_pairs(
            seq_ours, seq_ref, 0, 1, REGION, 0, 1, None,
            {0: (None, None)})
        self.assertEqual(result['frames'], 1)
        self.assertEqual(result['oam_unavailable_frames'], 1)
        self.assertEqual(result['corrected_matches'],
                         result['uncorrected_matches'])

    def test_sprite_pixels_are_corrected_with_both_oam_sources(self):
        ours = blank()
        ref = blank()
        fill(ours, 0, 60, 0, 40, 1)
        fill(ref, 0, 60, 0, 40, 1)
        fill(ours, 10, 18, 10, 18, 5)
        fill(ref, 12, 20, 10, 18, 5)
        oam = oam_with((10, 9, 0x00, 0x00))
        seq_ours, seq_ref = self._pair(ours, ref)
        result = aware.measure_frame_pairs(
            seq_ours, seq_ref, 0, 1, REGION, 0, 1, None,
            {0: (oam, oam)})
        self.assertEqual(result['corrected_matches'], result['total'])
        self.assertEqual(result['oam_unavailable_frames'], 0)
        self.assertLess(result['uncorrected_matches'], result['total'])

    def test_missing_oam_frame_is_counted_but_not_dropped(self):
        ours = blank()
        ref = blank()
        fill(ours, 0, 60, 0, 40, 1)
        fill(ref, 0, 60, 0, 40, 1)
        seq_ours, seq_ref = self._pair(ours, ref, frames=2)
        result = aware.measure_frame_pairs(
            seq_ours, seq_ref, 0, 2, REGION, 0, 2, None,
            {0: (None, None)})
        self.assertEqual(result['frames'], 2)
        self.assertEqual(result['oam_unavailable_frames'], 2)


class MiscTests(unittest.TestCase):
    def test_empty_sprite_mask_compares_every_region_pixel(self):
        rows = aware.build_sprite_rows([])
        self.assertEqual(aware.compare_frame(blank(), blank(), rows, REGION)
                         ['total'], len(REGION))


if __name__ == '__main__':
    unittest.main()