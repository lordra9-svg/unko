import os
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

import cycle_trace_diff as diff


def trace(*rows):
    return "".join("%d %d %04X\n" % row for row in rows)


class ParseTests(unittest.TestCase):
    def test_parses_three_fields(self):
        entries = diff.parse_trace("0 7 8098\n1 9 809A\n")
        self.assertEqual(entries, [(0, 7, 0x8098), (1, 9, 0x809A)])

    def test_rejects_field_count(self):
        with self.assertRaises(diff.TraceFormatError):
            diff.parse_trace("0 7\n")

    def test_rejects_bad_pc(self):
        with self.assertRaises(diff.TraceFormatError):
            diff.parse_trace("0 7 809\n")
        with self.assertRaises(diff.TraceFormatError):
            diff.parse_trace("0 7 80ZZ\n")

    def test_rejects_negative_and_decimal_errors(self):
        with self.assertRaises(diff.TraceFormatError):
            diff.parse_trace("0 -1 8098\n")
        with self.assertRaises(diff.TraceFormatError):
            diff.parse_trace("0 7h 8098\n")

    def test_rejects_non_increasing_index(self):
        with self.assertRaises(diff.TraceFormatError):
            diff.parse_trace("1 7 8098\n1 9 809A\n")

    def test_rejects_empty(self):
        with self.assertRaises(diff.TraceFormatError):
            diff.parse_trace("\n")


class AlignTests(unittest.TestCase):
    def test_identical_streams(self):
        ares = diff.parse_trace(trace((0, 7, 0x8098), (1, 9, 0x809A)))
        unko = diff.parse_trace(trace((0, 7, 0x8098), (1, 9, 0x809A)))
        aligned = diff.align(ares, unko)
        self.assertIsNone(diff.first_divergence(aligned))
        lines, ok = diff.format_first(aligned, context=1)
        self.assertTrue(ok)
        self.assertIn("identical", lines[0])

    def test_pc_divergence_reports_index_and_cycle_delta(self):
        ares = diff.parse_trace(trace((0, 7, 0x8098), (1, 9, 0x809A), (2, 11, 0x80A0)))
        unko = diff.parse_trace(trace((0, 7, 0x8098), (1, 9, 0x809A), (2, 14, 0x80A3)))
        aligned = diff.align(ares, unko)
        lines, ok = diff.format_first(aligned, context=1)
        self.assertFalse(ok)
        self.assertIn("instruction 2", lines[0])
        self.assertIn("cycle delta at divergence (ares - unko): -3", lines[3])

    def test_align_skips_missing_indices(self):
        ares = diff.parse_trace(trace((0, 7, 0x8098), (1, 9, 0x809A), (2, 11, 0x80A0)))
        unko = diff.parse_trace(trace((0, 7, 0x8098), (2, 11, 0x80A0)))
        aligned = diff.align(ares, unko)
        self.assertEqual([entry[0] for entry in aligned], [0, 2])

    def test_from_index_ignores_earlier_divergence(self):
        ares = diff.parse_trace(trace((0, 7, 0x8098), (1, 9, 0x809A)))
        unko = diff.parse_trace(trace((0, 7, 0x8099), (1, 9, 0x809A)))
        aligned = diff.align(ares, unko, from_index=1)
        self.assertIsNone(diff.first_divergence(aligned))

    def test_max_lines_caps_comparison(self):
        ares = diff.parse_trace(trace((0, 7, 0x8098), (1, 9, 0x8099)))
        unko = diff.parse_trace(trace((0, 7, 0x8098), (1, 9, 0x809A)))
        aligned = diff.align(ares, unko, max_lines=1)
        self.assertEqual(len(aligned), 1)
        self.assertIsNone(diff.first_divergence(aligned))


class DriftTests(unittest.TestCase):
    def _stream(self, count, cycles):
        return diff.parse_trace("".join(
            "%d %d %04X\n" % (index, cycles[index], 0x8000 + index)
            for index in range(count)
        ))

    def test_zero_drift_has_no_steps(self):
        ares = self._stream(5000, [index * 2 for index in range(5000)])
        unko = self._stream(5000, [index * 2 for index in range(5000)])
        aligned = diff.align(ares, unko)
        lines, ok = diff.format_drift(aligned)
        self.assertTrue(ok)
        self.assertIn("step changes: 0", lines)

    def test_constant_drift_has_no_steps(self):
        ares = self._stream(5000, [index * 2 + 7 for index in range(5000)])
        unko = self._stream(5000, [index * 2 for index in range(5000)])
        samples = diff.drift_samples(diff.align(ares, unko))
        self.assertEqual(samples[0], (0, 7))
        self.assertEqual(samples[1], (1000, 7))
        self.assertEqual(diff.step_changes(samples), [])

    def test_single_step_change_is_reported(self):
        ares = self._stream(5000, [index * 2 + (5 if index >= 2000 else 0)
                                   for index in range(5000)])
        unko = self._stream(5000, [index * 2 for index in range(5000)])
        lines, ok = diff.format_drift(diff.align(ares, unko))
        self.assertFalse(ok)
        self.assertIn("step changes: 1", lines)
        self.assertTrue(any("step at instruction 2000: +5" in line for line in lines))

    def test_short_trace_samples_first_entry(self):
        ares = self._stream(10, [index * 2 + 3 for index in range(10)])
        unko = self._stream(10, [index * 2 for index in range(10)])
        samples = diff.drift_samples(diff.align(ares, unko))
        self.assertEqual(samples, [(0, 3)])


class MainTests(unittest.TestCase):
    def _write(self, text):
        handle = tempfile.NamedTemporaryFile("w", suffix=".cycle", delete=False)
        handle.write(text)
        handle.close()
        self.addCleanup(os.unlink, handle.name)
        return handle.name

    def test_exit_zero_for_identical(self):
        ares = self._write(trace((0, 7, 0x8098), (1, 9, 0x809A)))
        unko = self._write(trace((0, 7, 0x8098), (1, 9, 0x809A)))
        self.assertEqual(diff.main(["first", ares, unko]), 0)
        self.assertEqual(diff.main(["drift", ares, unko]), 0)

    def test_exit_one_for_divergence(self):
        ares = self._write(trace((0, 7, 0x8098), (1, 9, 0x809A)))
        unko = self._write(trace((0, 7, 0x8098), (1, 9, 0x8099)))
        self.assertEqual(diff.main(["first", ares, unko]), 1)

    def test_exit_two_for_malformed(self):
        ares = self._write("nonsense\n")
        unko = self._write(trace((0, 7, 0x8098)))
        self.assertEqual(diff.main(["first", ares, unko]), 2)


if __name__ == "__main__":
    unittest.main()
