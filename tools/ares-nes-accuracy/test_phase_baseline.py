"""Unit tests for the CPU/PPU interleave baseline harness.

Every case is synthetic: no ROMs, emulators or captures are needed. The tests
cover the instruction summary, the per-cycle first divergence, the event-phase
alignment (including the frame-label offset and one-sided diagnostic classes)
and the rendered report.
"""

import os
import sys
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

import cpu_cycle_diff
import cycle_trace_diff
import dot_phase_diff
import phase_baseline as baseline


def event(cycle, frame, scanline, dot, name, reason="", **extra):
    return dot_phase_diff.Event(
        cycle=cycle,
        frame=frame,
        scanline=scanline,
        dot=dot,
        event=name,
        reason=reason,
        extra=tuple(sorted(extra.items())),
    )


def record(addr, rw, data, opcode, pc):
    return cpu_cycle_diff.Record(addr=addr, rw=rw, data=data, opcode=opcode, pc=pc)


class InstructionSummaryTests(unittest.TestCase):
    def test_identical_streams_have_no_divergence(self):
        text = "0 7 8098\n1 9 809A\n2 11 80A0\n"
        summary = baseline.instruction_summary(
            cycle_trace_diff.parse_trace(text), cycle_trace_diff.parse_trace(text)
        )
        self.assertIsNone(summary["first"])
        self.assertEqual(summary["differing"], 0)
        self.assertEqual(summary["final_drift"], 0)

    def test_reports_index_cycles_and_pcs(self):
        ares = cycle_trace_diff.parse_trace("0 7 8098\n1 9 809A\n2 11 80A0\n")
        unko = cycle_trace_diff.parse_trace("0 7 8098\n1 9 809A\n2 14 80A3\n")
        summary = baseline.instruction_summary(ares, unko)
        first = summary["first"]
        self.assertEqual(first["index"], 2)
        self.assertEqual(first["ares_cycle"], 11)
        self.assertEqual(first["unko_cycle"], 14)
        self.assertEqual(first["ares_pc"], 0x80A0)
        self.assertEqual(first["unko_pc"], 0x80A3)
        self.assertEqual(summary["differing"], 1)
        self.assertEqual(summary["final_drift"], -3)


class NearestEventTests(unittest.TestCase):
    def test_closest_event_wins(self):
        events = [event(10, 1, 241, 2, "nmi_assert"), event(20, 1, 300, 0, "read2002")]
        chosen, delta = baseline.nearest_event(events, 14)
        self.assertEqual(chosen.event, "nmi_assert")
        self.assertEqual(delta, -4)

    def test_priority_beats_a_closer_diagnostic_sample(self):
        events = [
            event(11, 1, 200, 0, "vsample"),
            event(13, 1, 241, 2, "nmi_assert"),
        ]
        chosen, delta = baseline.nearest_event(events, 11, baseline.EVENT_PRIORITY)
        self.assertEqual(chosen.event, "nmi_assert")
        self.assertEqual(delta, 2)

    def test_empty_log(self):
        self.assertEqual(baseline.nearest_event([], 5), (None, None))

    def test_events_near_returns_both_sides_of_a_vblank(self):
        events = [
            event(10, 1, 241, 0, "vblank_set"),
            event(11, 1, 241, 2, "nmi_assert"),
            event(30, 1, 250, 0, "read2002"),
        ]
        chosen = baseline.events_near(
            events, 12, window=8, priority=baseline.EVENT_PRIORITY
        )
        self.assertEqual([item.event for item in chosen], ["nmi_assert", "vblank_set"])


class EventPhaseTests(unittest.TestCase):
    def test_frame_offset_comes_from_the_first_labels(self):
        unko = [event(100, 1, 241, 1, "vblank_set")]
        ares = [event(99, 0, 241, 0, "vblank_set")]
        self.assertEqual(baseline.frame_offset_from_labels(unko, ares), 1)

    def test_trim_drops_edge_frames_on_both_sides(self):
        unko = [event(100, 1, 241, 1, "vblank_set"),
                event(300, 2, 241, 1, "vblank_set"),
                event(500, 3, 241, 1, "vblank_set")]
        ares = [event(99, 0, 241, 0, "vblank_set"),
                event(101, 0, 241, 2, "nmi_assert"),
                event(299, 1, 241, 0, "vblank_set"),
                event(301, 1, 241, 2, "nmi_assert"),
                event(499, 2, 241, 0, "vblank_set"),
                event(501, 2, 241, 2, "nmi_assert")]
        trimmed_unko, trimmed_ares = baseline.trim_to_shared_frames(unko, ares, 1)
        self.assertEqual([event.frame for event in trimmed_unko], [2])
        self.assertEqual([event.frame for event in trimmed_ares], [1, 1])

    def test_trim_needs_a_complete_frame(self):
        unko = [event(100, 1, 241, 1, "vblank_set")]
        ares = [event(99, 0, 241, 0, "vblank_set")]
        with self.assertRaises(ValueError):
            baseline.trim_to_shared_frames(unko, ares, 1)

    def test_constant_offset_rows(self):
        unko = [event(100, 1, 241, 1, "vblank_set"),
                event(300, 2, 241, 1, "vblank_set"),
                event(500, 3, 241, 1, "vblank_set"),
                event(700, 4, 241, 1, "vblank_set")]
        ares = [event(99, 0, 241, 0, "vblank_set"),
                event(299, 1, 241, 0, "vblank_set"),
                event(499, 2, 241, 0, "vblank_set"),
                event(699, 3, 241, 0, "vblank_set")]
        rows, offset = baseline.event_phase_rows(unko, ares)
        self.assertEqual(offset, 1)
        row = {item["class"]: item for item in rows}["vblank_set"]
        self.assertTrue(row["comparable"])
        self.assertEqual(row["pairs"], 2)
        self.assertEqual(row["dot"], 1)
        self.assertTrue(row["dot_constant"])
        self.assertIsNone(row["first_divergence"])

    def test_one_sided_class_is_not_a_divergence(self):
        unko = [event(100, 1, 241, 1, "vblank_set"),
                event(300, 2, 241, 1, "vblank_set"),
                event(500, 3, 241, 1, "vblank_set"),
                event(700, 4, 241, 1, "vblank_set")]
        ares = [event(99, 0, 241, 0, "vblank_set"),
                event(299, 1, 241, 0, "vblank_set"),
                event(350, 1, 10, 5, "spriteline"),
                event(499, 2, 241, 0, "vblank_set"),
                event(699, 3, 241, 0, "vblank_set")]
        rows, _ = baseline.event_phase_rows(unko, ares)
        row = {item["class"]: item for item in rows}["spriteline"]
        self.assertFalse(row["comparable"])
        self.assertEqual(row["pairs"], 0)
        self.assertIsNone(row["first_divergence"])

    def test_non_constant_dot_offset_is_reported(self):
        unko = [event(100, 1, 241, 1, "vblank_set"),
                event(300, 2, 241, 1, "vblank_set"),
                event(500, 3, 241, 1, "vblank_set"),
                event(700, 4, 241, 1, "vblank_set")]
        ares = [event(99, 0, 241, 0, "vblank_set"),
                event(299, 1, 241, 0, "vblank_set"),
                event(499, 2, 241, 3, "vblank_set"),
                event(699, 3, 241, 0, "vblank_set")]
        rows, _ = baseline.event_phase_rows(unko, ares)
        row = {item["class"]: item for item in rows}["vblank_set"]
        self.assertFalse(row["dot_constant"])
        self.assertIsNotNone(row["first_divergence"])


class CycleSummaryTests(unittest.TestCase):
    def test_2002_data_difference_is_classified_phase(self):
        ares = {
            1: record(0xC000, "R", 0xAD, 0xAD, 0xC000),
            2: record(0x2002, "R", 0x80, 0xAD, 0xC000),
            3: record(0xC001, "R", 0x10, 0x10, 0xC001),
        }
        unko = {
            1: record(0xC000, "R", 0xAD, 0xAD, 0xC000),
            2: record(0x2002, "R", 0x00, 0xAD, 0xC000),
            3: record(0xC001, "R", 0x10, 0x10, 0xC001),
        }
        result = baseline.cycle_summary(ares, unko)
        self.assertEqual(result["first"].cycle, 2)
        self.assertEqual(result["first"].kind, "phase ($2002 data)")

    def test_identical_cycles_are_clean(self):
        text = "1 C000 R AD AD C000\n2 2002 R 00 AD C000\n"
        parsed = cpu_cycle_diff.parse_trace(text)
        result = baseline.cycle_summary(parsed, parsed)
        self.assertIsNone(result["first"])


class ReportTests(unittest.TestCase):
    def _traces(self):
        inst = "0 7 8098\n1 9 809A\n"
        return {
            "ares_inst": cycle_trace_diff.parse_trace(inst),
            "unko_inst": cycle_trace_diff.parse_trace(inst),
            "ares_cycles": {
                1: record(0xC000, "R", 0xAD, 0xAD, 0xC000),
                2: record(0x2002, "R", 0x80, 0xAD, 0xC000),
            },
            "unko_cycles": {
                1: record(0xC000, "R", 0xAD, 0xAD, 0xC000),
                2: record(0x2002, "R", 0x00, 0xAD, 0xC000),
            },
            "ares_events": [
                event(2, 0, 241, 2, "read2002"),
                event(99, 1, 241, 0, "vblank_set"),
                event(299, 2, 241, 0, "vblank_set"),
            ],
            "unko_events": [
                event(2, 1, 241, 5, "read2002"),
                event(100, 2, 241, 1, "vblank_set"),
                event(300, 3, 241, 1, "vblank_set"),
            ],
        }

    def test_report_names_the_first_divergence_tuple(self):
        result = baseline.report(self._traces())
        lines = baseline.format_report("Synthetic", "default", 1, result)
        text = "\n".join(lines)
        self.assertIn("first divergence: cpu_cycle 2 | phase ($2002 data)", text)
        self.assertIn("PC: ares C000 opcode AD | unko C000 opcode AD", text)
        self.assertIn(
            "PPU events within +/-8 cycles: unko [read2002 f=1 y=241 x=5 c=2",
            text,
        )
        self.assertIn("prefix before cpu_cycle 2", text)
        self.assertIn(
            "event phase (unko - ares), prefix before cpu_cycle 2, "
            "frame offset unko = ares +1",
            text,
        )


if __name__ == "__main__":
    unittest.main()
