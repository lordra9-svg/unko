"""Unit tests for the Mednafen capture converter.

No ROMs and no emulator: the raw rgb24 stream is synthetic.
"""

import contextlib
import io
import os
import tempfile
import unittest

import mednafen_capture

WIDTH = 256
COLOR = bytes((10, 20, 30))


def write_raw(path, frames, height):
    with open(path, 'wb') as handle:
        for number in range(frames):
            frame = bytearray(COLOR * (WIDTH * height))
            frame[0] = number % 256
            handle.write(bytes(frame))


def quiet(func, *args):
    with contextlib.redirect_stdout(io.StringIO()), \
            contextlib.redirect_stderr(io.StringIO()):
        return func(*args)


class RegionTests(unittest.TestCase):
    def test_nes2_pal_bit(self):
        data = bytearray(16)
        data[:4] = b'NES\x1a'
        data[7] = 0x08
        data[12] = 0x01
        self.assertEqual(mednafen_capture.detect_region(bytes(data)), 'PAL')


class RegionOverrideTests(unittest.TestCase):
    def test_region_option_overrides_the_rom_header(self):
        with tempfile.TemporaryDirectory() as tmp:
            rom = os.path.join(tmp, 'game.nes')
            with open(rom, 'wb') as handle:
                header = bytearray(16)
                header[:4] = b'NES\x1a'
                handle.write(header)          # no timing bit: NTSC
            write_raw(os.path.join(tmp, 'frames.raw'), 2, 224)
            code = quiet(mednafen_capture.main,
                         ['mednafen_capture.py', tmp, '2', '--rom', rom,
                          '--region', 'PAL', '--geometry', '256x224'])
            self.assertEqual(code, 0)
            with open(os.path.join(tmp, 'info.txt'), encoding='ascii') as handle:
                self.assertIn('region=PAL', handle.read())

    def test_region_option_rejects_an_unknown_value(self):
        with tempfile.TemporaryDirectory() as tmp:
            code = quiet(mednafen_capture.main,
                         ['mednafen_capture.py', tmp, '2', '--region', 'SECAM'])
            self.assertEqual(code, 2)


class ConvertTests(unittest.TestCase):
    def test_ntsc_geometry_is_cropped_224_rows(self):
        with tempfile.TemporaryDirectory() as tmp:
            write_raw(os.path.join(tmp, 'frames.raw'), 2, 224)
            mednafen_capture.convert(os.path.join(tmp, 'frames.raw'), 2, tmp,
                                     region='NTSC', height=224)
            with open(os.path.join(tmp, 'frame.raw.rgbseq'), 'rb') as handle:
                data = handle.read()
            self.assertEqual(len(data), 2 * WIDTH * 224 * 3)
            with open(os.path.join(tmp, 'info.txt'), encoding='ascii') as handle:
                info = handle.read()
            self.assertIn('geometry=256x224', info)
            self.assertIn('screen_top=8', info)
            self.assertIn('region=NTSC', info)

    def test_pal_records_240_rows_without_a_crop(self):
        with tempfile.TemporaryDirectory() as tmp:
            write_raw(os.path.join(tmp, 'frames.raw'), 2, 240)
            mednafen_capture.convert(os.path.join(tmp, 'frames.raw'), 2, tmp,
                                     region='PAL', height=240)
            with open(os.path.join(tmp, 'info.txt'), encoding='ascii') as handle:
                info = handle.read()
            self.assertIn('geometry=256x240', info)
            self.assertIn('screen_top=0', info)

    def test_rejects_a_short_recording(self):
        with tempfile.TemporaryDirectory() as tmp:
            write_raw(os.path.join(tmp, 'frames.raw'), 1, 224)
            with self.assertRaises(ValueError):
                mednafen_capture.convert(os.path.join(tmp, 'frames.raw'), 2, tmp,
                                         height=224)

    def test_trace_hashes_every_frame(self):
        with tempfile.TemporaryDirectory() as tmp:
            write_raw(os.path.join(tmp, 'frames.raw'), 3, 224)
            mednafen_capture.convert(os.path.join(tmp, 'frames.raw'), 3, tmp,
                                     height=224)
            with open(os.path.join(tmp, 'trace.txt'), encoding='ascii') as handle:
                lines = [line for line in handle if line.startswith('frame ')]
            self.assertEqual(len(lines), 3)
            self.assertTrue(lines[0].startswith('frame 0 '))


if __name__ == '__main__':
    unittest.main()
