"""Unit tests for the Mednafen RGB comparator.

No ROMs, no emulator: the rgbseq/idxseq inputs are synthetic and the palette is
a small deterministic table with the aliasing Mednafen really has (duplicate
blacks and whites).
"""

import contextlib
import io
import os
import struct
import tempfile
import unittest

import mednafen_compare

WIDTH = 256
HEIGHT = 240
PIXELS = WIDTH * HEIGHT

# Distinct known colours used by the cases below.
BASE = 0x00
RED = 0x16
GREEN = 0x17
BLACK = 0x0F
WHITE = 0x20


def write_palette(path):
    lines = ['# synthetic Mednafen palette']
    for value in range(64):
        if value in (0x0D, 0x0F, 0x1D, 0x2E):
            r, g, b = 0x00, 0x00, 0x00
        elif value in (0x20, 0x30):
            r, g, b = 0xFF, 0xFF, 0xFF
        elif value == RED:
            r, g, b = 0x70, 0x20, 0x10
        elif value == GREEN:
            r, g, b = 0x10, 0x80, 0x30
        elif value == BASE:
            r, g, b = 0x01, 0x02, 0x03
        else:
            r = (value * 3 + 1) & 0xFF
            g = (value * 5 + 2) & 0xFF
            b = (value * 7 + 3) & 0xFF
        lines.append('%02X %02X %02X %02X' % (value, r, g, b))
    with open(path, 'w', encoding='ascii') as handle:
        handle.write('\n'.join(lines) + '\n')


def rgba_frame(palette, colour, height, blocks=()):
    """A 256xheight RGB frame, uniform then with (colour, y, x, h, w) blocks."""
    frame = bytearray(palette[colour] * (WIDTH * height))
    for patch, y0, x0, patch_h, patch_w in blocks:
        row = palette[patch] * patch_w
        for y in range(y0, y0 + patch_h):
            offset = (y * WIDTH + x0) * 3
            frame[offset:offset + len(row)] = row
    return bytes(frame)


def idx_frame(colour, blocks=()):
    """A 256x240 unko index frame, uniform then with (colour, y, x, h, w)."""
    frame = bytearray(struct.pack('<H', colour) * PIXELS)
    for patch, y0, x0, patch_h, patch_w in blocks:
        row = struct.pack('<H', patch) * patch_w
        for y in range(y0, y0 + patch_h):
            offset = (y * WIDTH + x0) * 2
            frame[offset:offset + len(row)] = row
    return bytes(frame)


def write_capture(directory, frames, palette, top=0, height=HEIGHT):
    os.makedirs(directory, exist_ok=True)
    with open(os.path.join(directory, 'frame.raw.rgbseq'), 'wb') as handle:
        for frame in frames:
            handle.write(frame)
    with open(os.path.join(directory, 'trace.txt'), 'w', encoding='ascii') as handle:
        handle.write('# unko trace v1\ncore mednafen\nframes %d\n' % len(frames))
        for number in range(len(frames)):
            handle.write('frame %d %016x\n' % (number, 0))
    with open(os.path.join(directory, 'info.txt'), 'w', encoding='ascii') as handle:
        handle.write('source=mednafen\ngeometry=%dx%d\nscreen_top=%d\nframes=%d\n'
                     % (WIDTH, height, top, len(frames)))


def write_indices(path, frames):
    with open(path, 'wb') as handle:
        for frame in frames:
            handle.write(frame)


class Base(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.root = self.tmp.name
        self.palette_path = os.path.join(self.root, 'palette.txt')
        write_palette(self.palette_path)
        self.palette = mednafen_compare.load_palette(self.palette_path)
        self.capture = os.path.join(self.root, 'capture')
        self.indices = os.path.join(self.root, 'unko.idxseq')

    def tearDown(self):
        self.tmp.cleanup()

    def run_main(self, argv):
        stdout = io.StringIO()
        stderr = io.StringIO()
        with contextlib.redirect_stdout(stdout), contextlib.redirect_stderr(stderr):
            code = mednafen_compare.main(
                ['--palette', self.palette_path, '--capture', self.capture,
                 '--indices', self.indices] + argv)
        return code, stdout.getvalue()


class MappingTests(Base):
    def test_emphasis_bits_are_not_part_of_the_colour(self):
        # unko packs emphasis at bit 6; the colour is index & 0x3F.
        write_indices(self.indices, [idx_frame(RED | 0x80)])
        write_capture(self.capture, [rgba_frame(self.palette, RED, HEIGHT)],
                      self.palette)
        code, output = self.run_main(['--frames', '1', '--start', '0'])
        self.assertEqual(code, 0)
        self.assertIn('100.0000%', output)

    def test_black_and_white_aliases_are_accepted(self):
        # unko 0x0F vs Mednafen's nearest black (0x0D) and unko 0x20 vs its
        # nearest white (0x20/0x30) are the same RGB.
        write_indices(self.indices, [idx_frame(BLACK), idx_frame(WHITE)])
        write_capture(self.capture, [
            rgba_frame(self.palette, BLACK, HEIGHT),
            rgba_frame(self.palette, WHITE, HEIGHT),
        ], self.palette)
        code, output = self.run_main(['--frames', '2', '--start', '0', '--end', '2'])
        self.assertEqual(code, 0)
        lines = [line for line in output.splitlines() if line.startswith('frame ')]
        self.assertEqual(len(lines), 2)
        self.assertTrue(all('100.0000%' in line for line in lines))

    def test_a_genuine_colour_difference_is_rejected(self):
        write_indices(self.indices, [idx_frame(RED)])
        write_capture(self.capture, [rgba_frame(self.palette, GREEN, HEIGHT)],
                      self.palette)
        code, output = self.run_main(['--frames', '1', '--start', '0'])
        self.assertEqual(code, 0)
        self.assertIn('0.0000%', output)

    def test_ntsc_geometry_maps_unko_row_y_to_capture_row_y_minus_top(self):
        write_indices(self.indices, [idx_frame(RED)])
        write_capture(self.capture, [rgba_frame(self.palette, RED, 224)],
                      self.palette, top=8, height=224)
        code, output = self.run_main(['--frames', '1', '--start', '0'])
        self.assertEqual(code, 0)
        self.assertIn('100.0000%', output)
        self.assertIn('%d/%d' % (224 * WIDTH, 224 * WIDTH), output)


class AlignmentTests(Base):
    def test_each_frame_picks_its_own_shift(self):
        # unko frame 5 matches mednafen frame 8 (+3); unko frame 6 matches
        # mednafen frame 6 (0).  A single constant shift cannot explain both.
        unko = [idx_frame(BASE) for _ in range(7)]
        unko[5] = idx_frame(BASE, blocks=[(RED, 10, 10, 64, 64)])
        unko[6] = idx_frame(BASE, blocks=[(GREEN, 40, 100, 64, 64)])
        mednafen = [rgba_frame(self.palette, BASE, HEIGHT) for _ in range(9)]
        mednafen[8] = rgba_frame(self.palette, BASE, HEIGHT,
                                 blocks=[(RED, 10, 10, 64, 64)])
        mednafen[6] = rgba_frame(self.palette, BASE, HEIGHT,
                                 blocks=[(GREEN, 40, 100, 64, 64)])
        write_indices(self.indices, unko)
        write_capture(self.capture, mednafen, self.palette)
        code, output = self.run_main(['--frames', '7', '--start', '5'])
        self.assertEqual(code, 0)
        self.assertIn('frame   5: shift +3 (mednafen 8)', output)
        self.assertIn('frame   6: shift +0 (mednafen 6)', output)
        self.assertEqual(output.count('100.0000%'), 3)  # two frames and the mean


class SelfCheckTests(Base):
    def test_passes_when_every_control_frame_matches(self):
        write_indices(self.indices, [idx_frame(RED), idx_frame(GREEN)])
        write_capture(self.capture, [
            rgba_frame(self.palette, RED, HEIGHT),
            rgba_frame(self.palette, GREEN, HEIGHT),
        ], self.palette)
        code, output = self.run_main(
            ['--frames', '2', '--self-check', '--sample', '0,1'])
        self.assertEqual(code, 0)
        self.assertIn('self-check: PASS', output)

    def test_fails_when_a_control_frame_does_not_match(self):
        write_indices(self.indices, [idx_frame(RED), idx_frame(RED)])
        write_capture(self.capture, [
            rgba_frame(self.palette, RED, HEIGHT),
            rgba_frame(self.palette, GREEN, HEIGHT),
        ], self.palette)
        code, output = self.run_main(
            ['--frames', '2', '--self-check', '--sample', '0,1', '--shift', '0'])
        self.assertEqual(code, 1)
        self.assertIn('self-check: FAIL', output)


if __name__ == '__main__':
    unittest.main()
