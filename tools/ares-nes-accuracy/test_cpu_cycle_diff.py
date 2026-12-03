"""Unit tests for the per-cycle CPU trace differ.

No ROMs or emulators are needed: every case writes small synthetic traces and
exercises the comparison logic in-process.
"""

import contextlib
import io
import os
import tempfile
import unittest

import cpu_cycle_diff


def line(cycle, addr="8000", rw="R", data="EA", opcode="EA", pc="8000"):
    return "%d %s %s %s %s %s" % (cycle, addr, rw, data, opcode, pc)


def run(args):
    """Run ``main`` and return ``(exit_code, stdout, stderr)``."""
    stdout = io.StringIO()
    stderr = io.StringIO()
    with contextlib.redirect_stdout(stdout), contextlib.redirect_stderr(stderr):
        code = cpu_cycle_diff.main(args)
    return code, stdout.getvalue(), stderr.getvalue()


class CpuCycleDiffTests(unittest.TestCase):
    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self._tmp.cleanup)

    def write(self, name, lines):
        path = os.path.join(self._tmp.name, name)
        with open(path, "w", encoding="utf-8") as handle:
            handle.write("\n".join(lines) + "\n")
        return path

    def compare(self, left, right, *extra):
        left_path = self.write("ares.txt", left)
        right_path = self.write("unko.txt", right)
        return run([*extra, left_path, right_path])

    def test_identical_traces_exit_zero(self):
        lines = [line(1), line(2, addr="8001", data="00"), line(3, addr="8002", data="80")]
        code, out, err = self.compare(lines, lines)
        self.assertEqual(code, 0, err)
        self.assertIn("identical over 3 cycles (1..3)", out)

    def test_single_addr_difference_reports_cycle(self):
        left = [line(1), line(2, addr="FCA7"), line(3)]
        right = [line(1), line(2, addr="FCAC"), line(3)]
        code, out, err = self.compare(left, right)
        self.assertEqual(code, 1, err)
        self.assertIn("first divergence at cpu_cycle 2", out)
        self.assertIn("differing: addr (ares FCA7, unko FCAC)", out)

    def test_single_data_difference_reports_cycle(self):
        # This is the Kid Dracula finding: same address/opcode/PC, different
        # value read from $2002.
        left = [line(1), line(2, addr="2002", data="00", opcode="2C", pc="FCA7"), line(3)]
        right = [line(1), line(2, addr="2002", data="80", opcode="2C", pc="FCA7"), line(3)]
        code, out, err = self.compare(left, right)
        self.assertEqual(code, 1, err)
        self.assertIn("first divergence at cpu_cycle 2", out)
        self.assertIn("differing: data (ares 00, unko 80)", out)

    def test_missing_cycle_is_reported(self):
        left = [line(1), line(2), line(3)]
        right = [line(1), line(3)]
        code, out, err = self.compare(left, right)
        self.assertEqual(code, 1, err)
        self.assertIn("first divergence at cpu_cycle 2", out)
        self.assertIn("missing cycle (unko has no record)", out)
        self.assertIn("<missing>", out)

    def test_differing_opcode_with_equal_addresses(self):
        left = [line(1, addr="8000", data="78", opcode="78")]
        right = [line(1, addr="8000", data="78", opcode="D8")]
        code, out, err = self.compare(left, right)
        self.assertEqual(code, 1, err)
        self.assertIn("differing: opcode (ares 78, unko D8)", out)

    def test_differing_pc_is_reported(self):
        left = [line(1, pc="8000")]
        right = [line(1, pc="8001")]
        code, out, err = self.compare(left, right)
        self.assertEqual(code, 1, err)
        self.assertIn("differing: pc (ares 8000, unko 8001)", out)

    def test_differing_rw_is_reported(self):
        left = [line(1, rw="R")]
        right = [line(1, rw="W")]
        code, out, err = self.compare(left, right)
        self.assertEqual(code, 1, err)
        self.assertIn("differing: rw (ares R, unko W)", out)

    def test_malformed_field_count_exit_two(self):
        left = self.write("ares.txt", [line(1)])
        right = self.write("unko.txt", ["1 8000 R EA"])
        code, out, err = run([left, right])
        self.assertEqual(code, 2)
        self.assertIn("malformed trace", err)
        self.assertIn("expected 6 fields", err)

    def test_malformed_hex_exit_two(self):
        left = self.write("ares.txt", [line(1)])
        right = self.write("unko.txt", ["1 8000 R EA EA 80GG"])
        code, out, err = run([left, right])
        self.assertEqual(code, 2)
        self.assertIn("pc must be 4 hex digits", err)

    def test_out_of_order_cycles_exit_two(self):
        left = self.write("ares.txt", [line(1), line(3), line(2)])
        right = self.write("unko.txt", [line(1)])
        code, out, err = run([left, right])
        self.assertEqual(code, 2)
        self.assertIn("not greater than", err)

    def test_duplicate_cycle_exit_two(self):
        left = self.write("ares.txt", [line(1), line(1)])
        right = self.write("unko.txt", [line(1)])
        code, out, err = run([left, right])
        self.assertEqual(code, 2)
        self.assertIn("not greater than", err)

    def test_from_and_to_cycle_restrict_range(self):
        left = [line(1), line(2, addr="AAAA"), line(3), line(4)]
        right = [line(1), line(2, addr="BBBB"), line(3), line(4)]
        code, out, err = self.compare(left, right, "--from-cycle", "3", "--to-cycle", "4")
        self.assertEqual(code, 0, err)
        self.assertIn("identical over 2 cycles (3..4)", out)

    def test_max_report_caps_printed_blocks(self):
        left = [line(c, addr="AAAA") for c in range(1, 6)]
        right = [line(c, addr="BBBB") for c in range(1, 6)]
        code, out, err = self.compare(left, right, "--max-report", "2")
        self.assertEqual(code, 1, err)
        self.assertIn("first divergence at cpu_cycle 1", out)
        self.assertIn("divergence 2 at cpu_cycle 2", out)
        self.assertNotIn("divergence 3", out)
        self.assertIn("... 3 more divergence(s) not shown (--max-report 2)", out)
        self.assertIn("divergences in range: 5", out)

    def test_context_is_eight_cycles_each_side(self):
        left = [line(c) for c in range(1, 21)]
        right = [line(c) for c in range(1, 21)]
        right[9] = line(10, addr="FFFF")
        code, out, err = self.compare(left, right)
        self.assertEqual(code, 1, err)
        self.assertIn("first divergence at cpu_cycle 10", out)
        self.assertIn("  %-10d" % 2, out)
        self.assertIn("  %-10d" % 18, out)
        self.assertNotIn("  %-10d" % 1, out)
        self.assertNotIn("  %-10d" % 19, out)

    def test_ignore_data_skips_a_value_only_difference(self):
        left = [line(1, data="00")]
        right = [line(1, data="80")]
        code, out, err = self.compare(left, right, "--ignore-data")
        self.assertEqual(code, 0, err)
        self.assertIn("identical over 1 cycles (1..1)", out)

    def test_blank_lines_are_ignored(self):
        left = self.write("ares.txt", [line(1), "", line(2), "   "])
        right = self.write("unko.txt", [line(1), line(2)])
        code, out, err = run([left, right])
        self.assertEqual(code, 0, err)


if __name__ == "__main__":
    unittest.main()