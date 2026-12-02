"""Unit tests for the CPU bus trace differ.

No ROMs, emulators, or network are needed: every case writes small synthetic
traces and exercises the comparison logic in-process.
"""

import contextlib
import io
import os
import tempfile
import unittest

import bus_trace_diff


RESET = 'R FFFC 00 pc=0000'


def run(args):
    """Run ``main`` and return ``(exit_code, stdout)``."""
    stdout = io.StringIO()
    with contextlib.redirect_stdout(stdout):
        code = bus_trace_diff.main(args)
    return code, stdout.getvalue()


class TraceDiffTests(unittest.TestCase):
    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self._tmp.cleanup)

    def write(self, name, lines):
        path = os.path.join(self._tmp.name, name)
        with open(path, 'w', encoding='utf-8') as handle:
            handle.write('\n'.join(lines) + '\n')
        return path

    def compare(self, left, right, *extra, mode='first'):
        left_path = self.write('ares.txt', left)
        right_path = self.write('unko.txt', right)
        return run([mode, *extra, left_path, right_path])

    def test_identical_traces_exit_zero(self):
        lines = [RESET, 'R 8000 78 pc=8000', 'W 2000 10 pc=8004']
        code, out = self.compare(lines, lines)
        self.assertEqual(code, 0)
        self.assertIn('verdict: identical', out)

    def test_value_difference_reports_position(self):
        left = [RESET, 'R 8000 78 pc=8000', 'R 8001 EA pc=8001']
        right = [RESET, 'R 8000 79 pc=8000', 'R 8001 EA pc=8001']
        code, out = self.compare(left, right)
        self.assertEqual(code, 1)
        self.assertIn('first divergence at left index 1 / right index 1', out)
        self.assertIn('value 78 vs 79', out)
        self.assertIn('R 8000 78', out)
        self.assertIn('R 8000 79', out)

    def test_extra_record_is_absorbed(self):
        # An extra record on the left is a deletion, not a divergence.
        left = [RESET, 'R 8000 78 pc=8000', 'R 8002 00 pc=8001',
                'R 8001 EA pc=8001']
        right = [RESET, 'R 8000 78 pc=8000', 'R 8001 EA pc=8001']
        code, out = self.compare(left, right)
        self.assertEqual(code, 0)
        self.assertNotIn('first divergence', out)
        self.assertIn('verdict: identical modulo', out)
        self.assertIn('1 insertion(s) into left', out)

    def test_address_change_detected(self):
        left = [RESET, 'R 8000 78 pc=8000', 'R 8001 EA pc=8001']
        right = [RESET, 'R 8000 78 pc=8000', 'R 8002 00 pc=8001']
        code, out = self.compare(left, right)
        self.assertEqual(code, 1)
        self.assertIn('addr 8001 vs 8002', out)

    def test_extra_record_does_not_mask_later_value_change(self):
        left = [RESET, 'R 8000 78 pc=8000', 'R 8001 EA pc=8001',
                'R 017F FF pc=80A5', 'R 8002 10 pc=8002',
                'R 8003 20 pc=8003']
        right = [RESET, 'R 8000 78 pc=8000', 'R 8001 EA pc=8001',
                 'R 8002 10 pc=8002', 'R 8003 21 pc=8003']
        code, out = self.compare(left, right)
        self.assertEqual(code, 1)
        self.assertIn('first divergence at left index 5 / right index 4', out)
        self.assertIn('value 20 vs 21', out)
        self.assertIn('skipped before divergence: 0 inserted / 1 deleted', out)
        self.assertNotIn('addr 017F', out)

    def test_interleaved_insertions_and_deletion_counts(self):
        left = [RESET, 'R 8000 01 pc=8000', 'R 8001 02 pc=8001',
                'R 8002 03 pc=8002', 'R 8003 04 pc=8003',
                'R 8004 05 pc=8004', 'R 8005 06 pc=8005']
        right = [RESET, 'R 8000 01 pc=8000', 'R 9000 07 pc=8001',
                 'R 8001 02 pc=8002', 'R 8002 03 pc=8003',
                 'R 8004 05 pc=8004', 'R 9001 08 pc=8005',
                 'R 8005 06 pc=8006']
        code, out = self.compare(left, right, mode='summary')
        self.assertEqual(code, 0)
        self.assertIn('equal: 6', out)
        self.assertIn('inserted (only in right): 2', out)
        self.assertIn('deleted (only in left): 1', out)
        self.assertIn('replaced: 0 left / 0 right', out)
        self.assertIn('verdict: identical modulo 2 inserted / 1 deleted', out)

    def test_default_anchor_skips_differing_reset_prefix(self):
        left = ['R 0000 11 pc=8000', RESET, 'R 8000 78 pc=8000']
        right = ['R 0000 22 pc=8000', RESET, 'R 8000 78 pc=8000']
        code, out = self.compare(left, right)
        self.assertEqual(code, 0)
        self.assertIn('verdict: identical', out)

    def test_from_line_skips_differing_prefix(self):
        left = ['R 0000 11 pc=8000', 'R 8000 78 pc=8000']
        right = ['R 0000 22 pc=8000', 'R 8000 78 pc=8000']
        code, out = self.compare(left, right, '--from-line', '1')
        self.assertEqual(code, 0)
        self.assertIn('verdict: identical', out)

    def test_missing_anchor_is_malformed(self):
        lines = ['R 8000 78 pc=8000']
        code, out = self.compare(lines, lines, '--anchor', 'FFFC')
        self.assertEqual(code, 2)
        self.assertIn('anchor read R FFFC not found', out)
        self.assertIn('verdict: malformed input', out)

    def test_default_anchor_falls_back_when_absent(self):
        lines = ['R 8000 78 pc=8000']
        code, out = self.compare(lines, lines)
        self.assertEqual(code, 0)
        self.assertIn('default anchor R FFFC not found', out)
        self.assertIn('verdict: identical', out)

    def test_ignore_addr_suppresses_and_counts(self):
        left = [RESET, 'R 2002 AA pc=8000', 'R 8000 78 pc=8000']
        right = [RESET, 'R 2002 BB pc=8000', 'R 8000 78 pc=8000']
        code, out = self.compare(left, right, '--ignore-addr', '$2002')
        self.assertEqual(code, 0)
        self.assertIn('verdict: identical', out)
        self.assertIn('2 skipped', out)

    def test_ignore_value_masks_value_only(self):
        left = [RESET, 'R 2002 AA pc=8000', 'R 8000 78 pc=8000']
        right = [RESET, 'R 2002 BB pc=8000', 'R 8000 78 pc=8000']
        code, out = self.compare(left, right, '--ignore-value', '2002')
        self.assertEqual(code, 0)
        self.assertIn('verdict: identical', out)
        self.assertIn('2 value-ignored', out)

    def test_malformed_line_exits_two(self):
        lines = [RESET, 'R 8000 ZZ pc=8000']
        code, out = self.compare(lines, lines)
        self.assertEqual(code, 2)
        self.assertIn('verdict: malformed input', out)
        self.assertIn('unrecognised trace line', out)

    def test_pc_difference_ignored_by_default(self):
        left = [RESET, 'R 8000 78 pc=8000']
        right = [RESET, 'R 8000 78 pc=8004']
        code, out = self.compare(left, right)
        self.assertEqual(code, 0)
        self.assertIn('verdict: identical', out)

    def test_check_pc_detects_pc_difference(self):
        left = [RESET, 'R 8000 78 pc=8000']
        right = [RESET, 'R 8000 78 pc=8004']
        code, out = self.compare(left, right, '--check-pc')
        self.assertEqual(code, 1)
        self.assertIn('first divergence at left index 1 / right index 1', out)
        self.assertIn('pc 8000 vs 8004', out)

    def test_max_lines_bounds_input(self):
        lines = [RESET, 'R 8000 78 pc=8000', 'R 8001 EA pc=8001']
        code, out = self.compare(lines, lines, '--max-lines', '2')
        self.assertEqual(code, 2)
        self.assertIn('exceeds --max-lines 2', out)

    def test_summary_reports_counts_and_top_addresses(self):
        left = [RESET, 'R 8000 78 pc=8000', 'R 8001 EA pc=8001',
                'R 8000 78 pc=8002']
        right = [RESET, 'R 8002 00 pc=8000', 'R 8002 00 pc=8001',
                 'R 8002 00 pc=8002']
        code, out = self.compare(left, right, mode='summary')
        self.assertEqual(code, 1)
        self.assertIn('equal: 1', out)
        self.assertIn('inserted (only in right): 0', out)
        self.assertIn('deleted (only in left): 0', out)
        self.assertIn('replaced: 3 left / 3 right', out)
        self.assertIn('matched before first divergence: 1', out)
        self.assertIn('8002: 3', out)
        self.assertIn('verdict: divergence at left index 1 / right index 1', out)

    def test_summary_identical(self):
        lines = [RESET, 'R 8000 78 pc=8000']
        code, out = self.compare(lines, lines, mode='summary')
        self.assertEqual(code, 0)
        self.assertIn('matched: 2 (all)', out)
        self.assertIn('verdict: identical', out)

    def test_kind_difference_detected(self):
        left = [RESET, 'W 2000 10 pc=8004']
        right = [RESET, 'R 2000 10 pc=8004']
        code, out = self.compare(left, right)
        self.assertEqual(code, 1)
        self.assertIn('kind W vs R', out)

    def test_reads_only_drops_unilateral_writes(self):
        left = [RESET, 'R 8000 78 pc=8000', 'W 8001 09 pc=8000']
        right = [RESET, 'R 8000 78 pc=8000']
        code, out = self.compare(left, right, '--reads-only')
        self.assertEqual(code, 0)
        self.assertIn('verdict: identical', out)
        self.assertIn('1 writes-dropped', out)

    def test_reads_only_drops_bilateral_writes_and_counts(self):
        left = [RESET, 'W 2000 10 pc=8004', 'R 8000 78 pc=8000']
        right = [RESET, 'W 2000 11 pc=8004', 'R 8000 78 pc=8000']
        code, out = self.compare(left, right, '--reads-only')
        self.assertEqual(code, 0)
        self.assertIn('verdict: identical', out)
        self.assertIn('2 writes-dropped', out)

    def test_reads_only_still_detects_read_divergence(self):
        left = [RESET, 'W 2000 10 pc=8004', 'R 8000 78 pc=8000']
        right = [RESET, 'R 8000 79 pc=8000']
        code, out = self.compare(left, right, '--reads-only')
        self.assertEqual(code, 1)
        self.assertIn('value 78 vs 79', out)
        self.assertNotIn('kind R vs W', out)

    def test_reads_only_summary_reports_dropped_writes(self):
        left = [RESET, 'W 2000 10 pc=8004', 'R 8000 78 pc=8000']
        right = [RESET, 'R 8000 78 pc=8000']
        code, out = self.compare(left, right, '--reads-only', mode='summary')
        self.assertEqual(code, 0)
        self.assertIn('1 write line(s) dropped', out)
        self.assertIn('verdict: identical', out)

    def test_reads_only_drops_writes_before_alignment(self):
        left = [RESET, 'R 8000 78 pc=8000', 'W 2000 10 pc=8000',
                'R 8001 EA pc=8001']
        right = [RESET, 'R 8000 78 pc=8000', 'R 8001 EA pc=8001']
        code, out = self.compare(left, right, '--reads-only', mode='summary')
        self.assertEqual(code, 0)
        self.assertIn('1 write line(s) dropped', out)
        self.assertIn('inserted (only in right): 0', out)
        self.assertIn('deleted (only in left): 0', out)
        self.assertIn('verdict: identical', out)

    def test_truncated_stream_is_absorbed(self):
        # The right stream simply ends earlier: a deletion, not a divergence.
        left = [RESET, 'R 8000 78 pc=8000', 'R 8001 EA pc=8001']
        right = [RESET, 'R 8000 78 pc=8000']
        code, out = self.compare(left, right)
        self.assertEqual(code, 0)
        self.assertIn('verdict: identical modulo', out)
        self.assertIn('1 deletion(s) from right', out)
        self.assertNotIn('first divergence', out)


if __name__ == '__main__':
    unittest.main()
