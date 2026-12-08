#!/usr/bin/env python3
"""Tests for the Nestopia raw-palette capture converter.

The C front-end and the libretro core are not required: these cover the
lossless raw-palette decode, the byte layout, region detection and the error
paths that guard a malformed capture.
"""

import os
import struct
import sys
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)

import nestopia_capture as N


class DecodeTests(unittest.TestCase):
    def test_every_native_index_round_trips(self):
        for index in range(512):
            red, green, blue = N.encode_pixel(index)
            decoded, clean = N.decode_pixel(red, green, blue)
            self.assertEqual(decoded, index)
            self.assertTrue(clean, 'index %#x encoded as %r' % (index, (red, green, blue)))

    def test_emphasis_is_part_of_the_index(self):
        # colour 0x0F (level 0, chroma 15) with all three emphasis bits set.
        self.assertEqual(N.decode_pixel(255, 0, 255), (0x1CF, True))
        # colour 0x1F is level 1, chroma 15: 0x1DF with all emphasis.
        self.assertEqual(N.decode_pixel(255, 85, 255), (0x1DF, True))

    def test_black_aliases_are_distinct_raw_values(self):
        # Raw mode keeps 0x0D/0x0E/0x0F apart; the palette, not the capture,
        # decides whether they alias to the same RGB.
        for value in (0x0D, 0x0E, 0x0F):
            red, green, blue = N.encode_pixel(value)
            self.assertEqual(N.decode_pixel(red, green, blue)[0], value)

    def test_dirty_pixel_is_flagged(self):
        self.assertFalse(N.decode_pixel(1, 2, 3)[1])
        self.assertFalse(N.decode_pixel(8, 0, 0)[1])    # between chroma steps
        self.assertFalse(N.decode_pixel(0, 70, 0)[1])   # between level steps


class RegionTests(unittest.TestCase):
    @staticmethod
    def header(byte7, byte9, byte12=0):
        data = bytearray(16)
        data[:4] = b'NES\x1a'
        data[7] = byte7
        data[9] = byte9
        data[12] = byte12
        return bytes(data)

    def test_ines_ntsc(self):
        self.assertEqual(N.detect_region(self.header(0x01, 0x00)), 'NTSC')

    def test_ines_pal(self):
        self.assertEqual(N.detect_region(self.header(0x01, 0x01)), 'PAL')

    def test_nes20_pal_timing(self):
        self.assertEqual(N.detect_region(self.header(0x08, 0x00, 0x01)), 'PAL')

    def test_nes20_ntsc_timing(self):
        self.assertEqual(N.detect_region(self.header(0x08, 0x00, 0x00)), 'NTSC')

    def test_short_or_headless_is_ntsc(self):
        self.assertEqual(N.detect_region(b''), 'NTSC')
        self.assertEqual(N.detect_region(b'not a nes rom'), 'NTSC')


class ConvertTests(unittest.TestCase):
    def make_capture(self, directory, frames):
        raw = bytearray()
        for frame in frames:
            for index in frame:
                raw += bytes(N.encode_pixel(index))
        with open(os.path.join(directory, 'frames.raw'), 'wb') as handle:
            handle.write(raw)

    def test_convert_writes_idxseq_trace_and_info(self):
        with tempfile.TemporaryDirectory() as tmp:
            frame0 = [0x00] * N.PIXELS
            frame1 = [0x1CF] * N.PIXELS
            self.make_capture(tmp, [frame0, frame1])
            wanted, dirty = N.convert(os.path.join(tmp, 'frames.raw'), 2, tmp,
                                      region='PAL')
            self.assertEqual(wanted, 2)
            self.assertEqual(dirty, 0)

            with open(os.path.join(tmp, 'frame.raw.idxseq'), 'rb') as handle:
                data = handle.read()
            self.assertEqual(len(data), 2 * N.PIXELS * 2)
            self.assertEqual(data[:2], struct.pack('<H', 0x0000))
            self.assertEqual(data[2 * N.PIXELS:2 * N.PIXELS + 2],
                             struct.pack('<H', 0x01CF))

            with open(os.path.join(tmp, 'trace.txt'), encoding='ascii') as handle:
                trace = handle.read().splitlines()
            self.assertEqual(trace[0], '# unko trace v1')
            self.assertEqual(trace[1], 'core nestopia')
            self.assertEqual(trace[2], 'frames 2')
            self.assertTrue(trace[3].startswith('frame 0 '))
            self.assertTrue(trace[4].startswith('frame 1 '))
            self.assertNotEqual(trace[3].split()[2], trace[4].split()[2])

            with open(os.path.join(tmp, 'info.txt'), encoding='ascii') as handle:
                info = dict(line.split('=', 1) for line in handle.read().splitlines())
            self.assertEqual(info['region'], 'PAL')
            self.assertEqual(info['source'], 'nestopia')
            self.assertEqual(info['geometry'], '256x240')
            self.assertEqual(info['screen_top'], '0')
            self.assertEqual(info['first_frame'], '0')
            self.assertEqual(info['last_frame'], '1')

    def test_convert_rejects_short_capture(self):
        with tempfile.TemporaryDirectory() as tmp:
            self.make_capture(tmp, [[0] * N.PIXELS])
            with self.assertRaises(ValueError):
                N.convert(os.path.join(tmp, 'frames.raw'), 2, tmp)

    def test_convert_counts_dirty_pixels(self):
        with tempfile.TemporaryDirectory() as tmp:
            with open(os.path.join(tmp, 'frames.raw'), 'wb') as handle:
                handle.write(bytes([1, 2, 3]) * N.PIXELS)
            _, dirty = N.convert(os.path.join(tmp, 'frames.raw'), 1, tmp)
            self.assertEqual(dirty, N.PIXELS)


class ScriptTests(unittest.TestCase):
    """The shell front-end must default to a real core, not a lost tmp path."""

    def read_script(self):
        with open(os.path.join(HERE, 'nestopia-capture.sh'), encoding='utf-8') as handle:
            return handle.read()

    def test_default_core_is_the_local_2_0_0_build(self):
        script = self.read_script()
        self.assertIn('NESTOPIA_CORE:-', script)
        self.assertIn('refs/nestopia-libretro', script)

    def test_no_dependency_on_the_old_tmp_path(self):
        self.assertNotIn('/tmp/opencode', self.read_script())

    def test_core_can_be_overridden(self):
        # The env override must still win over the built-in default.
        self.assertIn('${NESTOPIA_CORE:-', self.read_script())


if __name__ == '__main__':
    unittest.main()
