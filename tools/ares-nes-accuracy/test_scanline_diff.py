"""Unit tests for the per-scanline PPU state log differ.

Every case writes synthetic log lines; no ROMs or emulators are needed.
"""

import contextlib
import io
import os
import tempfile
import unittest

import scanline_diff


def make_line(frame, y, dot, v=0, t=0, x=0, ctrl=0, mask=0, oam=0, line=0):
    return (f'f={frame} y={y} dot={dot} v={v:04X} t={t:04X} x={x} '
            f'ctrl={ctrl:02X} mask={mask:02X} oam={oam:02X} line={line}\n')


def write_lines(path, lines):
    with open(path, 'w', encoding='utf-8') as handle:
        handle.write(''.join(lines))


def run(args):
    stdout = io.StringIO()
    stderr = io.StringIO()
    with contextlib.redirect_stdout(stdout), contextlib.redirect_stderr(stderr):
        try:
            code = scanline_diff.main(args)
        except SystemExit as err:  # argparse usage errors
            code = err.code
    return code, stdout.getvalue(), stderr.getvalue()


class ParseTests(unittest.TestCase):
    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self._tmp.cleanup)

    def path(self, name, lines):
        path = os.path.join(self._tmp.name, name)
        write_lines(path, lines)
        return path

    def test_parse_reads_hex_and_decimal_fields(self):
        path = self.path('a.log', [make_line(3, 7, 256, v=0x26AD, t=0x2F01,
                                             x=5, ctrl=0x90, mask=0x1E,
                                             oam=0xFC, line=9)])
        samples = scanline_diff.parse_log(path)
        self.assertEqual(samples[(3, 7, 256)]['v'], 0x26AD)
        self.assertEqual(samples[(3, 7, 256)]['t'], 0x2F01)
        self.assertEqual(samples[(3, 7, 256)]['x'], 5)
        self.assertEqual(samples[(3, 7, 256)]['ctrl'], 0x90)
        self.assertEqual(samples[(3, 7, 256)]['mask'], 0x1E)
        self.assertEqual(samples[(3, 7, 256)]['oam'], 0xFC)
        self.assertEqual(samples[(3, 7, 256)]['line'], 9)

    def test_parse_skips_blank_lines(self):
        path = self.path('a.log', ['\n', make_line(0, 0, 0), '\n'])
        self.assertEqual(len(scanline_diff.parse_log(path)), 1)

    def test_missing_field_is_malformed(self):
        path = self.path('a.log', ['f=0 y=0 dot=0 v=0000 t=0000 x=0 ctrl=00\n'])
        with self.assertRaises(scanline_diff.MalformedInput):
            scanline_diff.parse_log(path)

    def test_bad_hex_value_is_malformed(self):
        path = self.path('a.log', [make_line(0, 0, 0).replace('v=0000', 'v=zzzz')])
        with self.assertRaises(scanline_diff.MalformedInput):
            scanline_diff.parse_log(path)

    def test_duplicate_sample_is_malformed(self):
        path = self.path('a.log', [make_line(0, 0, 0), make_line(0, 0, 0)])
        with self.assertRaises(scanline_diff.MalformedInput):
            scanline_diff.parse_log(path)

    def test_empty_file_is_malformed(self):
        path = self.path('a.log', [])
        with self.assertRaises(scanline_diff.MalformedInput):
            scanline_diff.parse_log(path)


class CompareTests(unittest.TestCase):
    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self._tmp.cleanup)

    def paths(self, lines_a, lines_b):
        path_a = os.path.join(self._tmp.name, 'unko.log')
        path_b = os.path.join(self._tmp.name, 'ares.log')
        write_lines(path_a, lines_a)
        write_lines(path_b, lines_b)
        return path_a, path_b

    def compare(self, lines_a, lines_b, *extra):
        path_a, path_b = self.paths(lines_a, lines_b)
        return run([*extra, path_a, path_b])

    def test_identical_logs_exit_zero(self):
        lines = [make_line(0, 0, 0, v=0x2000), make_line(0, 0, 256, v=0x2001)]
        code, out, _ = self.compare(lines, lines)
        self.assertEqual(code, 0)
        self.assertIn('verdict: identical', out)
        self.assertIn('matched samples: 2', out)

    def test_frame_offset_pairs_frames(self):
        lines_a = [make_line(4, 1, 256, v=0x26AD, t=0x0001)]
        lines_b = [make_line(3, 1, 256, v=0x26AD, t=0x0001)]
        code, out, _ = self.compare(lines_a, lines_b, '--frame-offset', '-1')
        self.assertEqual(code, 0)
        self.assertIn('matched samples: 1', out)

    def test_frame_offset_is_applied_to_b_frames(self):
        lines_a = [make_line(4, 1, 256, v=0x26AD)]
        lines_b = [make_line(5, 1, 256, v=0x26AD)]
        code, out, _ = self.compare(lines_a, lines_b, '--frame-offset', '1')
        self.assertEqual(code, 0)
        code, _, _ = self.compare(lines_a, lines_b)
        self.assertEqual(code, 2)

    def test_first_divergence_ordered_by_frame_line_dot(self):
        # The differing sample is not the first line of either file.
        lines_a = [make_line(0, 0, 256), make_line(1, 5, 0),
                   make_line(1, 5, 256, v=0x26AD)]
        lines_b = [make_line(0, 0, 256), make_line(1, 5, 0),
                   make_line(1, 5, 256, v=0x26AE)]
        code, out, _ = self.compare(lines_a, lines_b)
        self.assertEqual(code, 1)
        self.assertIn(
            'first differing sample: f=1 y=5 dot=256 (A) vs '
            'f=1 y=5 dot=256 (B); field v: 26AD vs 26AE', out)

    def test_field_counts_and_first_per_field(self):
        lines_a = [make_line(0, 0, 0, v=0x2000, t=0x2000),
                   make_line(0, 0, 256, v=0x2001, mask=0x1E),
                   make_line(0, 1, 0, v=0x2002)]
        lines_b = [make_line(0, 0, 0, v=0x2000, t=0x2001),
                   make_line(0, 0, 256, v=0x2002, mask=0x1F),
                   make_line(0, 1, 0, v=0x2002)]
        code, out, _ = self.compare(lines_a, lines_b)
        self.assertEqual(code, 1)
        self.assertIn('  v: 1 differing sample(s); first f=0 y=0 dot=256', out)
        self.assertIn('  t: 1 differing sample(s); first f=0 y=0 dot=0', out)
        self.assertIn('  mask: 1 differing sample(s); first f=0 y=0 dot=256', out)
        self.assertIn('  x: identical', out)
        self.assertIn('  ctrl: identical', out)
        self.assertIn('  oam: identical', out)

    def test_by_frame_counts(self):
        lines_a = [make_line(0, 0, 0, v=0x2000), make_line(0, 0, 256, v=0x2000),
                   make_line(1, 0, 0, v=0x2000)]
        lines_b = [make_line(0, 0, 0, v=0x2001), make_line(0, 0, 256, v=0x2002),
                   make_line(1, 0, 0, v=0x2003)]
        code, out, _ = self.compare(lines_a, lines_b, '--by-frame')
        self.assertEqual(code, 1)
        self.assertIn('differing samples per A frame:\n  f=0: 2\n  f=1: 1', out)

    def test_no_matched_samples_exit_two(self):
        lines_a = [make_line(0, 0, 0)]
        lines_b = [make_line(9, 0, 0)]
        code, _, err = self.compare(lines_a, lines_b)
        self.assertEqual(code, 2)
        self.assertIn('no matched samples', err)


if __name__ == '__main__':
    unittest.main()
