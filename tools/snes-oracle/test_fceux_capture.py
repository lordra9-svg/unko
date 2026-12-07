"""Unit tests for the FCEUX capture converter.

No ROMs and no emulator: frames.raw, frames.txt and the palette are synthetic.
"""

import contextlib
import io
import os
import tempfile
import unittest

import fceux_capture
import nes_emphasis

WIDTH = 256
HEIGHT = 240
PIXELS = WIDTH * HEIGHT
STRIDE = PIXELS * 4

BLACKS = (0x0D, 0x0E, 0x0F, 0x1D, 0x1E, 0x1F, 0x2E, 0x2F, 0x3E, 0x3F)
WHITES = (0x20, 0x30)


def base_colour(colour):
    if colour in BLACKS:
        return (0, 0, 0)
    if colour in WHITES:
        return (0xFF, 0xFF, 0xFF)
    return ((colour * 3) & 0xFF, (colour * 5) & 0xFF, (colour * 7) & 0xFF)


def table():
    entries = [base_colour(colour) for colour in range(64)]
    for emphasis in range(1, 8):
        for colour in range(64):
            r, g, b = base_colour(colour)
            entries.append(((r * (8 - emphasis)) // 8 & 0xFF,
                            (g * (7 - emphasis % 7)) // 7 & 0xFF,
                            (b * emphasis) // 8 & 0xFF))
    return entries


def write_palette(path):
    nes_emphasis.write_table(path, table(), ['synthetic test table'])


def frame_bytes(rgb):
    entry = bytes((rgb[0], rgb[1], rgb[2], 0))
    return entry * PIXELS


def write_inputs(tmp, frames, palette=None):
    """frames: [(number, colour, mask)] rendered with *palette* (default [colour])."""
    entries = table()
    with open(os.path.join(tmp, 'frames.raw'), 'wb') as handle:
        for _number, colour, mask in frames:
            emphasis = (mask >> 5) & 0x07
            handle.write(frame_bytes(entries[nes_emphasis.index9(emphasis, colour)]))
    with open(os.path.join(tmp, 'frames.txt'), 'w', encoding='ascii') as handle:
        for number, colour, mask in frames:
            live = palette or [colour] + [0] * 31
            handle.write('frame %d %s %02X\n'
                         % (number, bytes(live).hex().upper(), mask))


def quiet(func, *args):
    with contextlib.redirect_stdout(io.StringIO()), \
            contextlib.redirect_stderr(io.StringIO()):
        return func(*args)


class RegionTests(unittest.TestCase):
    def test_ines_and_nes2_timing_bits(self):
        ines = bytearray(16)
        ines[:4] = b'NES\x1a'
        self.assertEqual(fceux_capture.detect_region(bytes(ines)), 'NTSC')
        ines[9] = 1
        self.assertEqual(fceux_capture.detect_region(bytes(ines)), 'PAL')

        nes2 = bytearray(16)
        nes2[:4] = b'NES\x1a'
        nes2[7] = 0x08
        nes2[12] = 0x01
        self.assertEqual(fceux_capture.detect_region(bytes(nes2)), 'PAL')
        nes2[12] = 0x02
        self.assertEqual(fceux_capture.detect_region(bytes(nes2)), 'NTSC')


class ConvertTests(unittest.TestCase):
    def test_writes_9bit_index_sequence_trace_and_info(self):
        with tempfile.TemporaryDirectory() as tmp:
            palette = os.path.join(tmp, 'palette.txt')
            write_palette(palette)
            write_inputs(tmp, [(1, 0x11, 0x0A), (2, 0x11, 0xEA)])
            frames, unmatched, ambiguous = fceux_capture.convert(
                os.path.join(tmp, 'frames.raw'), os.path.join(tmp, 'frames.txt'),
                2, tmp, palette_path=palette, region='PAL')
            self.assertEqual(frames, [1, 2])
            self.assertEqual((unmatched, ambiguous), (0, 0))

            with open(os.path.join(tmp, 'frame.raw.idxseq'), 'rb') as handle:
                seq = handle.read()
            self.assertEqual(len(seq), 2 * PIXELS * 2)
            self.assertEqual(seq[0:2], b'\x11\x00')
            # PPUMASK 0xEA has all three emphasis bits; the index is 0x1D1.
            self.assertEqual(seq[2 * PIXELS:2 * PIXELS + 2], b'\xd1\x01')

            with open(os.path.join(tmp, 'info.txt'), encoding='ascii') as handle:
                info = handle.read()
            self.assertIn('region=PAL', info)
            self.assertIn('unmatched_pixels=0', info)
            self.assertIn('emphasized_frames=1', info)

    def test_live_palette_resolves_duplicate_white(self):
        with tempfile.TemporaryDirectory() as tmp:
            palette = os.path.join(tmp, 'palette.txt')
            write_palette(palette)
            # The frame's palette keeps 0x30 white; the converter must not
            # fall back to the conventional 0x20.
            with open(os.path.join(tmp, 'frames.raw'), 'wb') as handle:
                handle.write(frame_bytes(base_colour(0x30)))
            with open(os.path.join(tmp, 'frames.txt'), 'w', encoding='ascii') as handle:
                handle.write('frame 0 %s 0A\n'
                             % bytes([0x30] + [0] * 31).hex().upper())
            fceux_capture.convert(
                os.path.join(tmp, 'frames.raw'), os.path.join(tmp, 'frames.txt'),
                1, tmp, palette_path=palette)
            with open(os.path.join(tmp, 'frame.raw.idxseq'), 'rb') as handle:
                seq = handle.read()
            self.assertEqual(seq[0:2], b'\x30\x00')

    def test_unmatched_pixel_is_counted_not_guessed(self):
        with tempfile.TemporaryDirectory() as tmp:
            palette = os.path.join(tmp, 'palette.txt')
            write_palette(palette)
            with open(os.path.join(tmp, 'frames.raw'), 'wb') as handle:
                handle.write(frame_bytes((1, 2, 3)))
            with open(os.path.join(tmp, 'frames.txt'), 'w', encoding='ascii') as handle:
                handle.write('frame 0 %s 0A\n' % bytes([0x11] + [0] * 31).hex().upper())
            _frames, unmatched, _ambiguous = fceux_capture.convert(
                os.path.join(tmp, 'frames.raw'), os.path.join(tmp, 'frames.txt'),
                1, tmp, palette_path=palette)
            self.assertEqual(unmatched, PIXELS)
            with open(os.path.join(tmp, 'frame.raw.idxseq'), 'rb') as handle:
                seq = handle.read()
            self.assertEqual(seq[0:2], b'\xff\xff')

    def test_rejects_a_frame_without_palette_bytes(self):
        with tempfile.TemporaryDirectory() as tmp:
            palette = os.path.join(tmp, 'palette.txt')
            write_palette(palette)
            write_inputs(tmp, [(0, 0x11, 0x0A)])
            with open(os.path.join(tmp, 'frames.txt'), 'w', encoding='ascii') as handle:
                handle.write('frame 0\n')
            with self.assertRaises(ValueError):
                fceux_capture.convert(
                    os.path.join(tmp, 'frames.raw'), os.path.join(tmp, 'frames.txt'),
                    1, tmp, palette_path=palette)

    def test_rejects_a_gap_in_the_frame_numbers(self):
        with tempfile.TemporaryDirectory() as tmp:
            palette = os.path.join(tmp, 'palette.txt')
            write_palette(palette)
            write_inputs(tmp, [(1, 0x11, 0x0A), (3, 0x12, 0x0A)])
            with self.assertRaises(ValueError):
                fceux_capture.convert(
                    os.path.join(tmp, 'frames.raw'), os.path.join(tmp, 'frames.txt'),
                    2, tmp, palette_path=palette)

    def test_rejects_a_truncated_raw_stream(self):
        with tempfile.TemporaryDirectory() as tmp:
            palette = os.path.join(tmp, 'palette.txt')
            write_palette(palette)
            write_inputs(tmp, [(1, 0x11, 0x0A)])
            with open(os.path.join(tmp, 'frames.raw'), 'ab') as handle:
                handle.truncate(STRIDE - 1)
            with self.assertRaises(ValueError):
                fceux_capture.convert(
                    os.path.join(tmp, 'frames.raw'), os.path.join(tmp, 'frames.txt'),
                    1, tmp, palette_path=palette)


if __name__ == '__main__':
    unittest.main()
