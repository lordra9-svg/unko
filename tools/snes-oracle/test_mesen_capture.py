"""Unit tests for the Mesen capture parser and comparator.

No ROMs, Mesen, or subprocesses: the log, index sequences and trace are built
synthetically.
"""

import contextlib
import io
import os
import tempfile
import unittest

import mesen_capture
import mesen_compare

WIDTH = 256
HEIGHT = 240
PIXELS = WIDTH * HEIGHT


def capture_line(frame, value, unmatched=0):
    return 'MESENCAP\t%d\t%d\t%s\n' % (frame, unmatched, ('%02X' % value) * PIXELS)


def write_log(path, lines):
    with open(path, 'w', encoding='ascii') as handle:
        handle.write('MESENCAP-INFO\tregion=Ntsc\tstart=5\n')
        handle.writelines(lines)
        handle.write('MESENCAP-END\t%d\n' % len(lines))


def write_seq(path, frames):
    with open(path, 'wb') as handle:
        for frame in frames:
            handle.write(mesen_capture.u16le(frame))


def quiet(func, *args):
    with contextlib.redirect_stdout(io.StringIO()), \
            contextlib.redirect_stderr(io.StringIO()):
        return func(*args)


class ParserTests(unittest.TestCase):
    def test_writes_u16_sequence_and_trace(self):
        with tempfile.TemporaryDirectory() as tmp:
            log = os.path.join(tmp, 'raw.log')
            write_log(log, [capture_line(5, 0x0F), capture_line(6, 0x2A)])
            self.assertEqual(quiet(mesen_capture.main, ['mesen_capture.py', log, '2', tmp]), 0)

            with open(os.path.join(tmp, 'frame.raw.idxseq'), 'rb') as handle:
                seq = handle.read()
            self.assertEqual(len(seq), 2 * PIXELS * 2)
            self.assertEqual(seq[0:2], b'\x0f\x00')
            self.assertEqual(seq[2 * PIXELS:2 * PIXELS + 2], b'\x2a\x00')

            with open(os.path.join(tmp, 'frame.raw.idx'), 'rb') as handle:
                last = handle.read()
            self.assertEqual(len(last), PIXELS * 2)
            self.assertEqual(last[0:2], b'\x2a\x00')

            expected = mesen_capture.fnv1a(bytes([0x0F, 0x00]) * PIXELS)
            with open(os.path.join(tmp, 'trace.txt'), encoding='ascii') as handle:
                trace = handle.read()
            self.assertIn('frame 5 %016x' % expected, trace)

    def test_rejects_gap(self):
        with tempfile.TemporaryDirectory() as tmp:
            log = os.path.join(tmp, 'raw.log')
            write_log(log, [capture_line(5, 0x0F), capture_line(7, 0x2A)])
            self.assertEqual(quiet(mesen_capture.main, ['mesen_capture.py', log, '2', tmp]), 1)

    def test_rejects_short_capture(self):
        with tempfile.TemporaryDirectory() as tmp:
            log = os.path.join(tmp, 'raw.log')
            write_log(log, [capture_line(5, 0x0F)])
            self.assertEqual(quiet(mesen_capture.main, ['mesen_capture.py', log, '2', tmp]), 1)


class ComparatorTests(unittest.TestCase):
    def test_aligns_on_absolute_mesen_frame(self):
        with tempfile.TemporaryDirectory() as tmp:
            mesen_dir = os.path.join(tmp, 'mesen')
            os.mkdir(mesen_dir)
            mesen_frames = [bytes([0x11]) * PIXELS, bytes([0x22]) * PIXELS]
            write_seq(os.path.join(mesen_dir, 'frame.raw.idxseq'), mesen_frames)
            with open(os.path.join(mesen_dir, 'trace.txt'), 'w', encoding='ascii') as handle:
                handle.write('# unko trace v1\ncore mesen\nframes 2\n')
                handle.write('frame 5 %016x\nframe 6 %016x\n'
                             % (mesen_capture.fnv1a(mesen_capture.u16le(mesen_frames[0])),
                                mesen_capture.fnv1a(mesen_capture.u16le(mesen_frames[1]))))

            engine_path = os.path.join(tmp, 'engine.idxseq')
            write_seq(engine_path, mesen_frames)

            out = io.StringIO()
            with contextlib.redirect_stdout(out):
                rc = mesen_compare.main([
                    '--mesen', mesen_dir, '--index', 'engine=' + engine_path,
                    '--start', '0', '--end', '2', '--mask', 'full',
                ])
            self.assertEqual(rc, 0)
            text = out.getvalue()
            self.assertIn('best_shift=+5', text)
            self.assertIn('mean=100.000000%', text)
            self.assertIn('+2 diff=0', text)


def test_palette():
    """64 distinct RGB triples, enough to catch index/RGB mix-ups."""
    return {value: bytes(((value * 4) & 0xFF, (value * 7 + 3) & 0xFF,
                          (value * 11 + 5) & 0xFF)) for value in range(64)}


def rgb_frame(values, top, height):
    """reference RGB frame for screen rows top..top+height-1."""
    table = test_palette()
    out = bytearray()
    for y in range(top, top + height):
        for x in range(WIDTH):
            out += table[values[y * WIDTH + x]]
    return bytes(out)


def write_rgb_capture(tmp, frames, top, height):
    directory = os.path.join(tmp, 'rgb')
    os.mkdir(directory)
    with open(os.path.join(directory, 'frame.raw.rgbseq'), 'wb') as handle:
        for number in frames:
            values = [((x + y) % 64) for y in range(HEIGHT) for x in range(WIDTH)]
            handle.write(rgb_frame(values, top, height))
    with open(os.path.join(directory, 'trace.txt'), 'w', encoding='ascii') as handle:
        handle.write('# unko trace v1\ncore mednafen\nframes %d\n' % len(frames))
        for index, number in enumerate(frames):
            handle.write('frame %d %016x\n' % (number, index))
    with open(os.path.join(directory, 'info.txt'), 'w', encoding='ascii') as handle:
        handle.write('screen_top=%d\n' % top)
    palette = os.path.join(tmp, 'palette.txt')
    with open(palette, 'w', encoding='ascii') as handle:
        table = test_palette()
        for value in range(64):
            r, g, b = table[value]
            handle.write('%02X %02X %02X %02X\n' % (value, r, g, b))
    return directory, palette


class RgbReferenceTests(unittest.TestCase):
    def test_cropped_rgb_reference_aligns_and_matches(self):
        with tempfile.TemporaryDirectory() as tmp:
            directory, palette = write_rgb_capture(tmp, [5, 6], top=8, height=224)
            engine = os.path.join(tmp, 'engine.idxseq')
            write_seq(engine, [bytes([((x + y) % 64) for y in range(HEIGHT)
                                      for x in range(WIDTH)])])
            out = io.StringIO()
            with contextlib.redirect_stdout(out):
                rc = mesen_compare.main([
                    '--mesen', directory, '--index', 'engine=' + engine,
                    '--start', '0', '--end', '1', '--reference-format', 'rgb',
                    '--engine-palette', palette,
                ])
            self.assertEqual(rc, 0)
            text = out.getvalue()
            self.assertIn('best_shift=+5', text)
            self.assertIn('mean=100.000000%', text)

    def test_two_pixel_late_engine_is_detected(self):
        with tempfile.TemporaryDirectory() as tmp:
            directory, palette = write_rgb_capture(tmp, [0], top=8, height=224)
            engine = os.path.join(tmp, 'engine.idxseq')
            # engine column x holds what the oracle draws at x-2.
            frame = bytes([(((x - 2) + y) % 64) if x >= 2 else 0
                           for y in range(HEIGHT) for x in range(WIDTH)])
            write_seq(engine, [frame])
            out = io.StringIO()
            with contextlib.redirect_stdout(out):
                mesen_compare.main([
                    '--mesen', directory, '--index', 'engine=' + engine,
                    '--start', '0', '--end', '1', '--reference-format', 'rgb',
                    '--engine-palette', palette,
                ])
            text = out.getvalue()
            self.assertIn('late(engine[x]==oracle[x-2])', text)
            self.assertIn('(100.000%)', text)


if __name__ == '__main__':
    unittest.main()
