"""Unit tests for the MesenCE SNES capture parser and canvas reconstruction.

No ROMs, Mesen, or subprocesses: the log lines are built synthetically.  The
geometry constants under test are the ones measured against ares on
2026-12-09 (see tools/snes-oracle/README.md).
"""

import contextlib
import io
import os
import tempfile
import unittest

import mesen_snes_capture as cap

NTSC = (564, 242, 26, 9)
PAL = (564, 288, 22, 29)


def frame_line(label, slots, dictionary, region='Ntsc', overscan=0,
               width=256, height=239):
    return 'MESENSNES\t%d\t%s\t%d\t%d\t%d\t%s\t%s\n' % (
        label, region, overscan, width, height,
        ','.join('%06X' % value for value in dictionary),
        ''.join('%04X' % slot for slot in slots))


def write_log(path, lines, start=-1, region='Ntsc', overscan=0):
    with open(path, 'w', encoding='ascii') as handle:
        handle.write('MESENSNES-INFO\tregion=%s\tstart=%d\twidth=256'
                     '\theight=239\toverscan=%d\n' % (region, start, overscan))
        handle.writelines(lines)
        handle.write('MESENSNES-END\t%d\n' % len(lines))


def quiet(func, *args):
    with contextlib.redirect_stdout(io.StringIO()), \
            contextlib.redirect_stderr(io.StringIO()):
        return func(*args)


def uniform_frame(label, colour, region='Ntsc', overscan=0):
    slots = [0] * (256 * 239)
    return frame_line(label, slots, [colour], region=region, overscan=overscan)


class FnvTests(unittest.TestCase):
    def test_known_vectors(self):
        self.assertEqual(cap.fnv1a(b''), 0xCBF29CE484222325)
        self.assertEqual(cap.fnv1a(b'a'), 0xAF63DC4C8601EC8C)
        self.assertEqual(cap.fnv1a(b'foobar'), 0x85944171F73967E8)


class GeometryTests(unittest.TestCase):
    def test_ntsc_canvas_crop_and_doubling(self):
        # One red pixel at Mesen (x=10, y=20); rows 7..230 are visible, so the
        # canvas row is 9 + (20 - 7) = 22.
        slots = [0] * (256 * 239)
        slots[20 * 256 + 10] = 1
        record = {
            'region': 'Ntsc', 'overscan': False, 'width': 256, 'height': 239,
            'dictionary': [0x000000, 0xFF0000],
            'payload': ''.join('%04X' % slot for slot in slots),
        }
        canvas = cap.reconstruct_canvas(record)
        self.assertEqual(len(canvas), 564 * 242 * 4)
        self.assertEqual(canvas[0:4], b'\x00\x00\x00\xff')
        x = 26 + 2 * 10
        y = 9 + 20 - 7
        for dx in (0, 1):
            o = (y * 564 + x + dx) * 4
            self.assertEqual(canvas[o:o + 4], b'\xff\x00\x00\xff')
        # Mesen row 0 is blank padding and must not reach the canvas.
        self.assertEqual(canvas[(0 * 564 + 26) * 4:(0 * 564 + 26) * 4 + 4],
                         b'\x00\x00\x00\xff')

    def test_pal_canvas_crop(self):
        record = {
            'region': 'Pal', 'overscan': False, 'width': 256, 'height': 239,
            'dictionary': [0x00FF00],
            'payload': '0000' * (256 * 239),
        }
        canvas = cap.reconstruct_canvas(record)
        self.assertEqual(len(canvas), 564 * 288 * 4)
        x = 22
        y = 29
        o = (y * 564 + x) * 4
        self.assertEqual(canvas[o:o + 4], b'\x00\xff\x00\xff')

    def test_rejects_hires_geometry(self):
        record = {
            'region': 'Ntsc', 'overscan': False, 'width': 512, 'height': 478,
            'dictionary': [0], 'payload': '0000' * (512 * 478),
        }
        with self.assertRaises(ValueError):
            cap.reconstruct_canvas(record)

    def test_rejects_overscan(self):
        record = {
            'region': 'Ntsc', 'overscan': True, 'width': 256, 'height': 239,
            'dictionary': [0], 'payload': '0000' * (256 * 239),
        }
        with self.assertRaises(ValueError):
            cap.reconstruct_canvas(record)

    def test_handles_more_than_256_dictionary_entries(self):
        dictionary = [0] * 300
        dictionary[299] = 0x123456
        slots = [0] * (256 * 239)
        slots[7 * 256 + 0] = 299
        record = {
            'region': 'Ntsc', 'overscan': False, 'width': 256, 'height': 239,
            'dictionary': dictionary,
            'payload': ''.join('%04X' % slot for slot in slots),
        }
        canvas = cap.reconstruct_canvas(record)
        o = (9 * 564 + 26) * 4
        self.assertEqual(canvas[o:o + 4], b'\x12\x34\x56\xff')


class ParserTests(unittest.TestCase):
    def test_parses_region_overscan_and_frame(self):
        with tempfile.TemporaryDirectory() as tmp:
            log = os.path.join(tmp, 'raw.log')
            write_log(log, [uniform_frame(5, 0x112233)], start=5)
            records, info = cap.parse_log(log, 1)
            self.assertEqual(len(records), 1)
            self.assertEqual(records[0]['frame'], 5)
            self.assertEqual(records[0]['region'], 'Ntsc')
            self.assertFalse(records[0]['overscan'])
            self.assertEqual(records[0]['width'], 256)
            self.assertEqual(records[0]['height'], 239)
            self.assertIn('start=5', info)

    def test_ignores_truncated_lines(self):
        with tempfile.TemporaryDirectory() as tmp:
            log = os.path.join(tmp, 'raw.log')
            with open(log, 'w', encoding='ascii') as handle:
                handle.write('MESENSNES-INFO\tregion=Ntsc\tstart=5\n')
                handle.write(uniform_frame(5, 0))
                # Seven fields: the payload is missing, so this line is skipped.
                handle.write('MESENSNES\t6\tNtsc\t0\t256\t239\t000000\n')
            records, _ = cap.parse_log(log, 2)
            self.assertEqual([record['frame'] for record in records], [5])


class MainTests(unittest.TestCase):
    def _write_two_frames(self, tmp, labels=(-1, 0)):
        log = os.path.join(tmp, 'raw.log')
        lines = [uniform_frame(labels[0], 0x000000),
                 uniform_frame(labels[1], 0xFFFFFF)]
        write_log(log, lines, start=labels[0])
        return log

    def test_writes_last_canvas_trace_and_info(self):
        with tempfile.TemporaryDirectory() as tmp:
            log = self._write_two_frames(tmp)
            self.assertEqual(quiet(cap.main, ['x', log, '2', tmp]), 0)

            with open(os.path.join(tmp, 'frame.raw'), 'rb') as handle:
                frame = handle.read()
            self.assertEqual(len(frame), 564 * 242 * 4)
            # Last frame is white over the visible area, black elsewhere.
            self.assertEqual(frame[(9 * 564 + 26) * 4:(9 * 564 + 26) * 4 + 4],
                             b'\xff\xff\xff\xff')
            self.assertEqual(frame[0:4], b'\x00\x00\x00\xff')

            with open(os.path.join(tmp, 'trace.txt'), encoding='ascii') as handle:
                trace = handle.read()
            self.assertIn('core mesen-snes', trace)
            self.assertIn('frames 2', trace)
            # Mesen labels -1,0 -> ares frames 0,1.
            self.assertIn('frame 0 ', trace)
            self.assertIn('frame 1 ', trace)

            with open(os.path.join(tmp, 'info.txt'), encoding='ascii') as handle:
                info = handle.read()
            self.assertIn('frame_offset=1', info)
            self.assertIn('last_frame=1', info)
            self.assertIn('canvas=564x242', info)
            self.assertIn('crop=26,9', info)

    def test_trace_hash_is_fnv_of_reconstructed_canvas(self):
        with tempfile.TemporaryDirectory() as tmp:
            log = self._write_two_frames(tmp)
            self.assertEqual(quiet(cap.main, ['x', log, '2', tmp]), 0)
            record = {
                'region': 'Ntsc', 'overscan': False, 'width': 256, 'height': 239,
                'dictionary': [0xFFFFFF],
                'payload': '0000' * (256 * 239),
            }
            expected = cap.fnv1a(cap.reconstruct_canvas(record))
            with open(os.path.join(tmp, 'trace.txt'), encoding='ascii') as handle:
                self.assertIn('frame 1 %016x' % expected, handle.read())

    def test_rejects_gap(self):
        with tempfile.TemporaryDirectory() as tmp:
            log = os.path.join(tmp, 'raw.log')
            write_log(log, [uniform_frame(0, 0), uniform_frame(2, 0)], start=0)
            self.assertEqual(quiet(cap.main, ['x', log, '2', tmp]), 1)

    def test_rejects_short_capture(self):
        with tempfile.TemporaryDirectory() as tmp:
            log = os.path.join(tmp, 'raw.log')
            write_log(log, [uniform_frame(0, 0)], start=0)
            self.assertEqual(quiet(cap.main, ['x', log, '2', tmp]), 1)

    def test_rejects_hi_res_frame(self):
        with tempfile.TemporaryDirectory() as tmp:
            log = os.path.join(tmp, 'raw.log')
            line = frame_line(0, [0] * (512 * 478), [0], width=512, height=478)
            write_log(log, [line], start=0)
            self.assertEqual(quiet(cap.main, ['x', log, '1', tmp]), 1)


if __name__ == '__main__':
    unittest.main()
