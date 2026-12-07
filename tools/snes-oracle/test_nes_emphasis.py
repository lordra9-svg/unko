"""Unit tests for the shared emphasis-aware palette decoder.

No ROMs and no emulator: the table and the frames are synthetic.
"""

import os
import tempfile
import unittest

import nes_emphasis

BLACKS = (0x0D, 0x0E, 0x0F, 0x1D, 0x1E, 0x1F, 0x2E, 0x2F, 0x3E, 0x3F)
WHITES = (0x20, 0x30)


def rgb_int(entry):
    return (entry[0] << 16) | (entry[1] << 8) | entry[2]


def base_colour(colour):
    if colour in BLACKS:
        return (0, 0, 0)
    if colour in WHITES:
        return (0xFF, 0xFF, 0xFF)
    return ((colour * 3) & 0xFF, (colour * 5) & 0xFF, (colour * 7) & 0xFF)


def synthetic_table():
    """512 entries that repeat the real table's awkward corners.

    Duplicate blacks and whites within an emphasis, and one cross-emphasis
    collision: Mesen renders emphasis 1 and emphasis 6 identically for a
    colour with no red channel.
    """
    table = [base_colour(colour) for colour in range(64)]
    for emphasis in range(1, 8):
        for colour in range(64):
            r, g, b = base_colour(colour)
            r = r * (7 - emphasis) // 8
            g = g * (6 - emphasis % 6) // 6 if emphasis != 4 else g // 4
            b = b * (8 - emphasis) // 8
            table.append((r & 0xFF, g & 0xFF, b & 0xFF))
    # Make the red-only colour 1 collide between emphasis 1 and 6.
    table[nes_emphasis.index9(6, 1)] = table[nes_emphasis.index9(1, 1)]
    return table


def write_table(path, table):
    nes_emphasis.write_table(path, table, ['synthetic test table'])


class IndexTests(unittest.TestCase):
    def test_packs_emphasis_above_the_colour(self):
        self.assertEqual(nes_emphasis.index9(0, 0x3F), 0x03F)
        self.assertEqual(nes_emphasis.index9(7, 0x2A), 0x1EA)
        self.assertEqual(nes_emphasis.emphasis_of(0x1EA), 7)
        self.assertEqual(nes_emphasis.colour_of(0x1EA), 0x2A)

    def test_u16_is_little_endian(self):
        data = nes_emphasis.indices_to_u16([0x0F, 0x1EA, 0x100])
        self.assertEqual(data, bytes([0x0F, 0x00, 0xEA, 0x01, 0x00, 0x01]))


class TableTests(unittest.TestCase):
    def test_write_and_load_round_trip(self):
        table = synthetic_table()
        with tempfile.TemporaryDirectory() as tmp:
            path = os.path.join(tmp, 'palette.txt')
            write_table(path, table)
            self.assertEqual(nes_emphasis.load_table(path), table)

    def test_rejects_a_missing_entry(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = os.path.join(tmp, 'palette.txt')
            with open(path, 'w', encoding='ascii') as handle:
                for index in range(511):
                    handle.write('%03X 00 00 00\n' % index)
            with self.assertRaises(ValueError):
                nes_emphasis.load_table(path)

    def test_rejects_a_duplicate_entry(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = os.path.join(tmp, 'palette.txt')
            write_table(path, synthetic_table())
            with open(path, 'a', encoding='ascii') as handle:
                handle.write('000 01 02 03\n')
            with self.assertRaises(ValueError):
                nes_emphasis.load_table(path)


class LiveMapTests(unittest.TestCase):
    def test_live_palette_prefers_the_conventional_black(self):
        table = synthetic_table()
        palette = bytearray(32)
        palette[0] = 0x1D          # only a duplicate black is live
        self.assertEqual(nes_emphasis.live_maps(table, palette)[0][0], 0x1D)
        palette[1] = 0x0F          # the conventional black is live too
        self.assertEqual(nes_emphasis.live_maps(table, palette)[0][0], 0x0F)

    def test_maps_are_per_emphasis(self):
        table = synthetic_table()
        palette = bytearray(32)
        palette[0] = 0x01
        maps = nes_emphasis.live_maps(table, palette)
        self.assertEqual(maps[0][rgb_int(table[nes_emphasis.index9(0, 1)])], 1)
        self.assertEqual(maps[6][rgb_int(table[nes_emphasis.index9(6, 1)])], 1)


class DecodeTests(unittest.TestCase):
    def setUp(self):
        self.table = synthetic_table()
        self.palette = bytearray(range(32))

    def frame(self, rgb, count=None):
        return [rgb] * (nes_emphasis.PIXELS if count is None else count)

    def test_per_line_emphasis_is_used(self):
        colour = 0x11
        lines = [0] * 120 + [7] * 120
        pixels = ([rgb_int(self.table[nes_emphasis.index9(0, colour)])]
                  * (120 * nes_emphasis.WIDTH)
                  + [rgb_int(self.table[nes_emphasis.index9(7, colour)])]
                  * (120 * nes_emphasis.WIDTH))
        indices, stats = nes_emphasis.decode_frame(
            self.table, self.palette, pixels, lines=lines)
        self.assertEqual(indices[0], nes_emphasis.index9(0, colour))
        self.assertEqual(indices[nes_emphasis.PIXELS - 1],
                         nes_emphasis.index9(7, colour))
        self.assertEqual(stats['unmatched'], 0)
        self.assertIsNone(stats['emphasis'])

    def test_uniform_emphasis_is_reported(self):
        rgb = rgb_int(self.table[nes_emphasis.index9(7, 0x11)])
        indices, stats = nes_emphasis.decode_frame(
            self.table, self.palette, self.frame(rgb), lines=[7] * 240)
        self.assertEqual(stats['emphasis'], 7)
        self.assertEqual(indices[0], nes_emphasis.index9(7, 0x11))

    def test_black_uses_the_frames_emphasis(self):
        rgb = (0, 0, 0)
        indices, _stats = nes_emphasis.decode_frame(
            self.table, self.palette, self.frame(0), hint=3)
        self.assertEqual(indices[0], nes_emphasis.index9(3, 0x0F))

    def test_black_tie_breaks_on_the_first_state_without_a_hint(self):
        indices, _stats = nes_emphasis.decode_frame(
            self.table, self.palette, self.frame(0))
        self.assertEqual(indices[0], nes_emphasis.index9(0, 0x0F))

    def test_cross_emphasis_collision_follows_the_hint(self):
        rgb = rgb_int(self.table[nes_emphasis.index9(1, 1)])
        indices, _stats = nes_emphasis.decode_frame(
            self.table, self.palette, self.frame(rgb), lines=[6] * 240)
        self.assertEqual(indices[0], nes_emphasis.index9(6, 1))

    def test_cross_emphasis_collision_without_a_matching_hint_is_counted(self):
        rgb = rgb_int(self.table[nes_emphasis.index9(1, 1)])
        indices, stats = nes_emphasis.decode_frame(
            self.table, self.palette, self.frame(rgb), lines=[0] * 240)
        self.assertEqual(indices[0], nes_emphasis.index9(1, 1))
        self.assertEqual(stats['ambiguous'], nes_emphasis.PIXELS)

    def test_unique_emphasis_is_used_when_the_hint_does_not_match(self):
        rgb = rgb_int(self.table[nes_emphasis.index9(6, 2)])
        indices, stats = nes_emphasis.decode_frame(
            self.table, self.palette, self.frame(rgb), lines=[0] * 240)
        self.assertEqual(indices[0], nes_emphasis.index9(6, 2))
        self.assertEqual(stats['ambiguous'], nes_emphasis.PIXELS)

    def test_unknown_colour_is_unmatched_not_guessed(self):
        indices, stats = nes_emphasis.decode_frame(
            self.table, self.palette, [0x010203], lines=[0] * 240)
        self.assertEqual(indices, [nes_emphasis.UNMATCHED])
        self.assertEqual(stats['unmatched'], 1)

    def test_frame_vote_explains_the_majority_emphasis(self):
        palette = bytearray([0x21] * 32)
        palette[0] = 0x0F
        rgb = rgb_int(self.table[nes_emphasis.index9(5, 0x21)])
        pixels = [rgb] * 100 + [0] * 4
        indices, stats = nes_emphasis.decode_frame(self.table, palette, pixels)
        self.assertEqual(stats['emphasis'], 5)
        self.assertEqual(indices[0], nes_emphasis.index9(5, 0x21))
        self.assertEqual(indices[-1], nes_emphasis.index9(5, 0x0F))


class SampleTests(unittest.TestCase):
    def test_one_frame_sample_shift_is_detected(self):
        table = synthetic_table()
        # Pixel i shows pair i-1; the labels are recorded with the pixel.
        samples = []
        for index in range(520):
            emphasis = (index % 512) >> 6
            colour = (index % 512) & 0x3F
            shown = (index - 1) % 512
            samples.append((emphasis, colour,
                            table[nes_emphasis.index9(shown >> 6, shown & 0x3F)]))
        derived = nes_emphasis.table_from_samples(samples, base=table[:64])
        self.assertEqual(derived, table)

    def test_incomplete_samples_raise(self):
        with self.assertRaises(RuntimeError):
            nes_emphasis.table_from_samples([(0, 0, 0)] * 10)


if __name__ == '__main__':
    unittest.main()
