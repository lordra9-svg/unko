"""Unit tests for the FCEUX capture converter.

No ROMs and no emulator: frames.raw, frames.txt and the palette are synthetic.
"""

import contextlib
import io
import os
import tempfile
import unittest

import fceux_capture

WIDTH = 256
HEIGHT = 240
PIXELS = WIDTH * HEIGHT
STRIDE = PIXELS * 4

# A tiny palette table: 64 entries, with the duplicate blacks and whites the
# real FCEUX palette has.
TABLE = {}
for value in range(64):
    if value in (0x0D, 0x0E, 0x0F, 0x1D, 0x1E, 0x1F, 0x2E, 0x2F, 0x3E, 0x3F):
        TABLE[value] = (0, 0, 0)
    elif value in (0x20, 0x30):
        TABLE[value] = (255, 255, 255)
    else:
        TABLE[value] = (value, value * 2 % 256, value * 3 % 256)


def write_palette(path):
    with open(path, 'w', encoding='ascii') as handle:
        handle.write('# test palette\n')
        for value in range(64):
            r, g, b = TABLE[value]
            handle.write('%02X %02X %02X %02X\n' % (value, r, g, b))


def frame_bytes(value):
    out = bytearray()
    for _ in range(PIXELS):
        r, g, b = TABLE[value]
        out += bytes((r, g, b, 0))
    return bytes(out)


def write_inputs(tmp, frames, palette_value=None):
    with open(os.path.join(tmp, 'frames.raw'), 'wb') as handle:
        for _, value in frames:
            handle.write(frame_bytes(value))
    with open(os.path.join(tmp, 'frames.txt'), 'w', encoding='ascii') as handle:
        for number, value in frames:
            live = value if palette_value is None else palette_value
            palette = bytes([live] * 32).hex().upper()
            handle.write('frame %d %s\n' % (number, palette))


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


class PaletteTests(unittest.TestCase):
    def test_duplicates_prefer_the_conventional_value(self):
        inverter = fceux_capture.inverter(TABLE)
        self.assertEqual(inverter[(0, 0, 0)], 0x0F)
        self.assertEqual(inverter[(255, 255, 255)], 0x20)

    def test_live_palette_overrides_the_canonical_choice(self):
        # SMB keeps 0x30 white in its palette; the frame's own bytes must win
        # over the converter's default of 0x20.
        live, _ = fceux_capture.frame_inverter(TABLE, fceux_capture.inverter(TABLE),
                                               bytes([0x30] * 32))
        self.assertEqual(live[(255, 255, 255)], 0x30)


class ConvertTests(unittest.TestCase):
    def test_writes_index_sequence_trace_and_info(self):
        with tempfile.TemporaryDirectory() as tmp:
            palette = os.path.join(tmp, 'palette.txt')
            write_palette(palette)
            write_inputs(tmp, [(1, 0x11), (2, 0x30)])
            frames, unmatched, fallback = fceux_capture.convert(
                os.path.join(tmp, 'frames.raw'), os.path.join(tmp, 'frames.txt'),
                2, tmp, palette_path=palette, region='PAL')
            self.assertEqual(frames, [1, 2])
            self.assertEqual((unmatched, fallback), (0, 0))

            with open(os.path.join(tmp, 'frame.raw.idxseq'), 'rb') as handle:
                seq = handle.read()
            self.assertEqual(len(seq), 2 * PIXELS * 2)
            self.assertEqual(seq[0:2], b'\x11\x00')
            self.assertEqual(seq[2 * PIXELS:2 * PIXELS + 2], b'\x30\x00')

            with open(os.path.join(tmp, 'info.txt'), encoding='ascii') as handle:
                info = handle.read()
            self.assertIn('region=PAL', info)
            self.assertIn('unmatched_pixels=0', info)

    def test_missing_live_palette_falls_back_and_is_counted(self):
        with tempfile.TemporaryDirectory() as tmp:
            palette = os.path.join(tmp, 'palette.txt')
            write_palette(palette)
            # 0x05 is not the value the frame's palette bytes mention, so the
            # fallback table resolves it and the count records the fallback.
            write_inputs(tmp, [(0, 0x05)], palette_value=0x11)
            _, unmatched, fallback = fceux_capture.convert(
                os.path.join(tmp, 'frames.raw'), os.path.join(tmp, 'frames.txt'),
                1, tmp, palette_path=palette)
            self.assertEqual(unmatched, 0)
            self.assertEqual(fallback, PIXELS)

    def test_rejects_a_gap_in_the_frame_numbers(self):
        with tempfile.TemporaryDirectory() as tmp:
            palette = os.path.join(tmp, 'palette.txt')
            write_palette(palette)
            write_inputs(tmp, [(1, 0x11), (3, 0x12)])
            with self.assertRaises(ValueError):
                fceux_capture.convert(
                    os.path.join(tmp, 'frames.raw'), os.path.join(tmp, 'frames.txt'),
                    2, tmp, palette_path=palette)

    def test_rejects_a_truncated_raw_stream(self):
        with tempfile.TemporaryDirectory() as tmp:
            palette = os.path.join(tmp, 'palette.txt')
            write_palette(palette)
            write_inputs(tmp, [(1, 0x11)])
            with open(os.path.join(tmp, 'frames.raw'), 'ab') as handle:
                handle.truncate(STRIDE - 1)
            with self.assertRaises(ValueError):
                fceux_capture.convert(
                    os.path.join(tmp, 'frames.raw'), os.path.join(tmp, 'frames.txt'),
                    1, tmp, palette_path=palette)


if __name__ == '__main__':
    unittest.main()
