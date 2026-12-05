"""Unit tests for the PPU dot-phase differ.

Every case is synthetic: no ROMs, emulators or event logs from a run are
needed.  The tests cover the constant-offset report, the phase offset that
removes a whole CPU cycle of counter skew, frame-offset detection, a genuine
non-constant offset, local resync after a single-sided event and malformed
input.
"""

import contextlib
import io
import os
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

import dot_phase_diff as diff


def event(cycle, frame, scanline, dot, name, reason=None, **extra):
    fields = ["c=%d" % cycle, "f=%d" % frame, "y=%d" % scanline,
              "x=%d" % dot, "ev=%s" % name]
    if reason:
        fields.append("reason=%s" % reason)
    for key, value in extra.items():
        fields.append("%s=%s" % (key, value))
    return " ".join(fields)


class Harness(unittest.TestCase):
    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self._tmp.cleanup)
        self._index = 0

    def write(self, lines):
        self._index += 1
        path = os.path.join(self._tmp.name, "events-%d.log" % self._index)
        with open(path, "w", encoding="utf-8") as handle:
            handle.write("\n".join(lines) + "\n")
        return path

    def run_tool(self, unko, ares, *extra):
        stdout = io.StringIO()
        stderr = io.StringIO()
        with contextlib.redirect_stdout(stdout), contextlib.redirect_stderr(stderr):
            code = diff.main([*extra, self.write(unko), self.write(ares)])
        return code, stdout.getvalue(), stderr.getvalue()

    def report(self, unko, ares, *extra):
        code, out, err = self.run_tool(unko, ares, *extra)
        self.assertEqual(err, "")
        reports = {}
        for line in out.splitlines():
            fields = line.split()
            if fields and fields[0] in ("vblank_set", "nmi_assert", "read2002"):
                reports[fields[0]] = line
        return code, out, reports


class OffsetTests(Harness):
    def test_reports_a_constant_dot_offset(self):
        # unko raises the flag one dot after ares, in the next frame.
        ares = [event(100 + index * 3, index, 241, 0, "vblank_set")
                for index in range(3)]
        unko = [event(100 + index * 3, index + 1, 241, 1, "vblank_set")
                for index in range(3)]
        code, out, _ = self.run_tool(unko, ares)
        self.assertEqual(code, 0, out)
        self.assertIn("frame offset: unko = ares +1", out)
        self.assertIn("+1", out)
        self.assertIn("verdict: every class has one constant dot offset", out)

    def test_phase_offset_removes_a_whole_cpu_cycle(self):
        # The same $2002 read is five dots later and one CPU cycle later, so
        # the phase inside the cycle is two dots, not five.
        ares = [event(24 + index * 7, 0, 0, 71 + index * 21, "read2002")
                for index in range(3)]
        unko = [event(25 + index * 7, 1, 0, 76 + index * 21, "read2002")
                for index in range(3)]
        code, out, reports = self.report(unko, ares)
        self.assertEqual(code, 0, out)
        self.assertIn("dot offset histogram:   +5 x3", out)
        self.assertIn("phase offset histogram: +2 x3", out)
        self.assertIn("stable dot prefix:      3 pair(s) at +5", out)
        self.assertIn("stable phase prefix:    3 pair(s) at +2", out)
        self.assertIn("+5", reports["read2002"])
        self.assertIn("+2", reports["read2002"])

    def test_frame_offset_is_measured_not_assumed(self):
        ares = [event(50, 5, 241, 0, "vblank_set")]
        unko = [event(50, 7, 241, 1, "vblank_set")]
        code, out, _ = self.run_tool(unko, ares)
        self.assertEqual(code, 0, out)
        self.assertIn("frame offset: unko = ares +2", out)


class DivergenceTests(Harness):
    def test_non_constant_offset_reports_the_first_divergence(self):
        ares = [event(100, 0, 241, 0, "vblank_set"),
                event(200, 1, 241, 0, "vblank_set")]
        unko = [event(100, 1, 241, 1, "vblank_set"),
                event(200, 2, 241, 2, "vblank_set")]
        code, out, _ = self.report(unko, ares)
        self.assertEqual(code, 1, out)
        self.assertIn("dot offset histogram:   +1 x1, +2 x1", out)
        self.assertIn("y=241 x=2", out)
        self.assertIn("dot offset +2 differs from the modal +1", out)
        self.assertIn("verdict: offset is not constant", out)

    def test_resync_skips_a_single_sided_event(self):
        # ares emits one extra poll between two matching reads.  The tool must
        # not shift every later pair: it skips the extra event and reports it.
        ares = [event(100, 0, 10, 10, "read2002"),
                event(107, 0, 10, 31, "read2002"),
                event(114, 0, 10, 52, "read2002")]
        unko = [event(101, 1, 10, 15, "read2002"),
                event(115, 1, 10, 57, "read2002")]
        code, out, reports = self.report(unko, ares, "--window", "10")
        self.assertEqual(code, 1, out)
        self.assertIn("ares-only", out)
        self.assertIn("+5 x2", out)
        self.assertIn("first divergence: ares-only", out)

    def test_malformed_line_exits_two(self):
        code, out, err = self.run_tool(
            ["c=1 f=0 y=0 x=0 ev=vblank_set"],
            ["c=1 f=0 y=0 ev=vblank_set"],
        )
        self.assertEqual(code, 2)
        self.assertEqual(out, "")
        self.assertIn("missing x field", err)

    def test_empty_log_exits_two(self):
        code, _, err = self.run_tool([], ["c=1 f=0 y=0 x=0 ev=vblank_set"])
        self.assertEqual(code, 2)
        self.assertIn("event log is empty", err)

    def test_duplicate_body_field_keeps_the_position(self):
        # ares' spriteline event emits its own y= after the positional y=.
        line = event(10, 0, 7, 42, "spriteline", y=99)
        parsed = diff.parse_log(line)[0]
        self.assertEqual(parsed.scanline, 7)
        self.assertIn(("y#2", "99"), parsed.extra)


if __name__ == "__main__":
    unittest.main()
