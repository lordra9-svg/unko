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


class SnesRegionTests(unittest.TestCase):
    @staticmethod
    def _rom(offset, map_mode, country, size):
        rom = bytearray(size)
        header = offset
        rom[header:header + 21] = b'TEST ROM'.ljust(21, b'\0')
        rom[header + 0x15] = map_mode
        rom[header + 0x16] = 0
        rom[header + 0x17] = 0x08
        rom[header + 0x18] = 0
        rom[header + 0x19] = country
        rom[header + 0x1C:header + 0x20] = b'\0\0\0\0'
        rom[header + 0x3C:header + 0x3E] = (0x8000).to_bytes(2, 'little')
        checksum = sum(rom) & 0xFFFF
        rom[header + 0x1C:header + 0x1E] = ((~checksum) & 0xFFFF).to_bytes(2, 'little')
        rom[header + 0x1E:header + 0x20] = checksum.to_bytes(2, 'little')
        return bytes(rom)

    def test_lorom_europe_is_pal(self):
        rom = self._rom(0x7FC0, 0x20, 2, 0x8000)
        self.assertEqual(mednafen_capture.detect_snes_region(rom), 'PAL')

    def test_hirom_usa_is_ntsc(self):
        rom = self._rom(0xFFC0, 0x21, 1, 0x10000)
        self.assertEqual(mednafen_capture.detect_snes_region(rom), 'NTSC')

    def test_copier_header_is_stripped(self):
        rom = self._rom(0x7FC0, 0x20, 2, 0x8000)
        self.assertEqual(len(rom) % 1024, 0)
        padded = b'\xAA' * 512 + rom
        self.assertEqual(len(padded) % 1024, 512)
        self.assertEqual(mednafen_capture.detect_snes_region(padded), 'PAL')

    def test_cli_prints_the_region(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = os.path.join(tmp, 'pal.sfc')
            with open(path, 'wb') as handle:
                handle.write(self._rom(0x7FC0, 0x20, 2, 0x8000))
            output = io.StringIO()
            with contextlib.redirect_stdout(output):
                code = mednafen_capture.main(
                    ['mednafen_capture.py', '--snes-region', path])
            self.assertEqual(code, 0)
            self.assertEqual(output.getvalue().strip(), 'PAL')


def write_doubled_raw(path, frames, width, height):
    """A synthetic SNES recording: every 2x2 block is one native pixel."""
    with open(path, 'wb') as handle:
        for number in range(frames):
            frame = bytearray(width * height * 3)
            for y in range(height // 2):
                for x in range(width // 2):
                    colour = bytes(((x + number) % 256, (y * 3) % 256,
                                    (number * 7) % 256))
                    for dy in range(2):
                        for dx in range(2):
                            offset = ((2 * y + dy) * width + 2 * x + dx) * 3
                            frame[offset:offset + 3] = colour
            handle.write(bytes(frame))


class SnesConvertTests(unittest.TestCase):
    def test_decimates_to_the_native_picture(self):
        with tempfile.TemporaryDirectory() as tmp:
            raw = os.path.join(tmp, 'frames.raw')
            write_doubled_raw(raw, 2, 512, 448)
            wanted, mismatched = mednafen_capture.convert_snes(
                raw, 2, tmp, region='PAL', geometry=(512, 448))
            self.assertEqual((wanted, mismatched), (2, 0))
            with open(os.path.join(tmp, 'frame.raw.rgbseq'), 'rb') as handle:
                data = handle.read()
            self.assertEqual(len(data), 2 * 256 * 224 * 3)
            # Native pixel (10, 20) is block (10, 20) of the recording.
            offset = (20 * 256 + 10) * 3
            self.assertEqual(data[offset:offset + 3], bytes((10, 60, 0)))
            with open(os.path.join(tmp, 'info.txt'), encoding='ascii') as handle:
                info = handle.read()
            self.assertIn('system=snes', info)
            self.assertIn('region=PAL', info)
            self.assertIn('geometry=256x224', info)
            self.assertIn('recorded_geometry=512x448', info)
            self.assertIn('doubling=exact', info)
            self.assertIn('screen_top=0', info)

    def test_nonuniform_doubling_is_reported(self):
        with tempfile.TemporaryDirectory() as tmp:
            raw = os.path.join(tmp, 'frames.raw')
            write_doubled_raw(raw, 1, 512, 448)
            with open(raw, 'r+b') as handle:
                handle.seek((0 * 512 + 1) * 3)   # right half of block (0, 0)
                handle.write(b'\xAB\xCD\xEF')
            wanted, mismatched = mednafen_capture.convert_snes(
                raw, 1, tmp, region='NTSC', geometry=(512, 448))
            self.assertEqual(wanted, 1)
            self.assertEqual(mismatched, 1)
            with open(os.path.join(tmp, 'info.txt'), encoding='ascii') as handle:
                self.assertIn('doubling=nonuniform:1', handle.read())

    def test_rejects_a_short_recording(self):
        with tempfile.TemporaryDirectory() as tmp:
            raw = os.path.join(tmp, 'frames.raw')
            write_doubled_raw(raw, 1, 512, 448)
            with self.assertRaises(ValueError):
                mednafen_capture.convert_snes(raw, 2, tmp, geometry=(512, 448))

    def test_rejects_an_odd_recording_geometry(self):
        with tempfile.TemporaryDirectory() as tmp:
            with self.assertRaises(ValueError):
                mednafen_capture.convert_snes(
                    os.path.join(tmp, 'missing.raw'), 1, tmp, geometry=(511, 448))

    def test_cli_needs_a_geometry(self):
        with tempfile.TemporaryDirectory() as tmp:
            write_doubled_raw(os.path.join(tmp, 'frames.raw'), 1, 512, 448)
            code = quiet(mednafen_capture.main,
                         ['mednafen_capture.py', tmp, '1', '--system', 'snes'])
            self.assertEqual(code, 2)

    def test_cli_end_to_end(self):
        with tempfile.TemporaryDirectory() as tmp:
            write_doubled_raw(os.path.join(tmp, 'frames.raw'), 2, 512, 448)
            code = quiet(mednafen_capture.main,
                         ['mednafen_capture.py', tmp, '2', '--system', 'snes',
                          '--region', 'NTSC', '--geometry', '512x448'])
            self.assertEqual(code, 0)
            with open(os.path.join(tmp, 'info.txt'), encoding='ascii') as handle:
                info = handle.read()
            self.assertIn('geometry=256x224', info)
            self.assertIn('region=NTSC', info)


if __name__ == '__main__':
    unittest.main()
