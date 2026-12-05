"""Unit tests for the normalised per-cycle CPU trace differ.

Every case is synthetic: no ROMs or emulators are needed.  The tests cover the
three conventions the tool exists to normalise - the cycle offset (including an
odd offset), $4014 DMA windows and dummy reads - plus genuine data and
control-flow divergences and the ambiguity stop condition.
"""

import contextlib
import io
import os
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

import normalised_cycle_diff as diff


def line(cycle, addr=0x8000, rw="R", data=0xEA, opcode=0xEA, pc=0x8000):
    return "%d %04X %s %02X %02X %04X" % (
        cycle, addr, rw, data, opcode, pc)


def unique(cycle):
    """A non-periodic record so only the true offset aligns."""
    addr = 0x8000 + (cycle * 3) % 0x4000
    return line(cycle, addr=addr, data=(cycle * 7) & 0xFF,
                opcode=(cycle * 11) & 0xFF, pc=addr)


def payload(seed):
    """A record payload independent of the cycle number it is written at."""
    addr = 0x8000 + (seed * 3) % 0x4000
    return addr, (seed * 7) & 0xFF, (seed * 11) & 0xFF, addr


class Harness(unittest.TestCase):
    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self._tmp.cleanup)
        self._index = 0

    def write(self, lines):
        self._index += 1
        path = os.path.join(self._tmp.name, "trace-%d.txt" % self._index)
        with open(path, "w", encoding="utf-8") as handle:
            handle.write("\n".join(lines) + "\n")
        return path

    def parse(self, lines):
        return diff.cpu_cycle_diff.parse_trace("\n".join(lines) + "\n")

    def run_tool(self, ares, unko, *extra):
        stdout = io.StringIO()
        stderr = io.StringIO()
        with contextlib.redirect_stdout(stdout), contextlib.redirect_stderr(stderr):
            code = diff.main([*extra, self.write(ares), self.write(unko)])
        return code, stdout.getvalue(), stderr.getvalue()


class OffsetTests(Harness):
    def test_detects_odd_offset_instead_of_assuming_zero(self):
        # unko's cycle numbers are seven cycles lower than ares.  Seven is odd,
        # so any parity argument from the raw numbers would be inverted.
        ares = []
        unko = []
        for index in range(200):
            addr, data, opcode, pc = payload(index)
            ares.append(line(8 + index, addr=addr, data=data,
                             opcode=opcode, pc=pc))
            unko.append(line(1 + index, addr=addr, data=data,
                             opcode=opcode, pc=pc))
        left = self.parse(ares)
        right = self.parse(unko)
        alignment = diff.determine_offset(left, right)
        self.assertEqual(alignment.offset, 7)
        # The scored prefix starts at the beginning of the traces, so a
        # trace shorter than the window contributes all of its cycles.
        self.assertEqual(alignment.matches, 200)
        self.assertEqual(alignment.prefix, 200)
        code, out, err = self.run_tool(ares, unko)
        self.assertEqual(code, 0, err)
        self.assertIn("offset: +7 (ares_cycle = unko_cycle +7)", out)
        self.assertIn("no real divergence", out)

    def test_rejects_ambiguous_offset(self):
        # A seven-cycle repeating pattern gives every multiple of seven the
        # same score and the same prefix, so the tool must stop rather than
        # guess.  The trace must be long enough for each candidate to fill the
        # whole scored window; a short trace would favour the offset with the
        # longest overlap.
        length = diff.ALIGN_WINDOW + 2 * diff.OFFSET_LIMIT + 100
        ares = [
            line(cycle, addr=0x8000 + (cycle - 1) % 7, data=(cycle - 1) % 7 + 1)
            for cycle in range(1, length + 1)
        ]
        unko = list(ares)
        # The two streams are identical, but a period-7 trace cannot tell
        # offset 0 from +7 (or -7) from the bus data alone.
        with self.assertRaises(diff.AlignmentError):
            diff.determine_offset(self.parse(ares), self.parse(unko))

    def test_detects_offset_outside_the_old_window(self):
        # The true relationship is ares_cycle = unko_cycle + 40.  The old
        # -16..+16 search could not express it, so it was forced onto a wrong
        # shift and reported a divergence.  The wider window must recover +40
        # and leave the stream clean.
        count = diff.ALIGN_WINDOW + 4000
        ares = []
        unko = []
        for index in range(count):
            addr, data, opcode, pc = payload(index)
            unko.append(line(1 + index, addr=addr, data=data,
                             opcode=opcode, pc=pc))
            ares.append(line(41 + index, addr=addr, data=data,
                             opcode=opcode, pc=pc))
        alignment = diff.determine_offset(self.parse(ares), self.parse(unko))
        self.assertEqual(alignment.offset, 40)
        self.assertEqual(alignment.matches, diff.ALIGN_WINDOW)
        code, out, err = self.run_tool(ares, unko)
        self.assertEqual(code, 0, err)
        self.assertIn("offset: +40 (ares_cycle = unko_cycle +40)", out)
        self.assertIn("no real divergence", out)

    def test_short_matching_run_is_unaligned_not_divergent(self):
        # The streams agree for only 500 cycles and are unrelated afterwards.
        # No constant offset explains the pair, so the first mismatch must be
        # reported as unaligned (exit 3), not as a real divergence.
        count = diff.ALIGN_WINDOW + 4000
        ares = []
        unko = []
        state_a = 1
        state_b = 7
        for index in range(count):
            if index < 500:
                addr, data, opcode, pc = payload(index)
                record = line(1 + index, addr=addr, data=data,
                              opcode=opcode, pc=pc)
                ares.append(record)
                unko.append(record)
                continue
            state_a = (state_a * 1103515245 + 12345) & 0x7FFFFFFF
            state_b = (state_b * 1664525 + 1013904223) & 0x7FFFFFFF
            addr = 0x8000 + state_a % 0x4000
            ares.append(line(1 + index, addr=addr, data=(state_a >> 8) & 0xFF,
                             opcode=(state_a >> 16) & 0xFF, pc=addr))
            addr = 0x8000 + state_b % 0x4000
            unko.append(line(1 + index, addr=addr, data=(state_b >> 8) & 0xFF,
                             opcode=(state_b >> 16) & 0xFF, pc=addr))
        code, out, err = self.run_tool(ares, unko)
        self.assertEqual(code, 3, err)
        self.assertIn("unaligned", out)
        self.assertNotIn("first real divergence", out)


class DmaTests(Harness):
    def test_masks_dma_window_on_both_sides(self):
        ares = []
        unko = []
        for cycle in range(1, 1301):
            ares.append(unique(cycle))
            if 101 <= cycle <= 600:
                # Inside the $4014 window the engines disagree completely:
                # ares logs source reads, unko logs the halted PC with 00.
                unko.append(line(cycle, addr=0xC000, data=0x00,
                                 opcode=0x8D, pc=0xC000))
                ares[-1] = line(cycle, addr=0x0700 + (cycle & 0xFF),
                                data=(cycle * 3) & 0xFF,
                                opcode=0x8D, pc=0xC000)
            else:
                unko.append(ares[-1])
        # Put a real $4014 write in both streams before the window.
        ares[99] = line(100, addr=0x4014, rw="W", data=0x07,
                        opcode=0x8D, pc=0xC000)
        unko[99] = ares[99]
        code, out, err = self.run_tool(ares, unko)
        self.assertEqual(code, 0, err)
        self.assertIn("masked: ", out)
        self.assertIn("no real divergence", out)
        self.assertNotIn("first real divergence", out)

    def test_divergence_after_the_window_is_real(self):
        ares = [unique(cycle) for cycle in range(1, 1401)]
        unko = list(ares)
        ares[99] = line(100, addr=0x4014, rw="W", data=0x07,
                        opcode=0x8D, pc=0xC000)
        unko[99] = ares[99]
        ares[699] = line(700, addr=0x2002, data=0x00,
                         opcode=0xAD, pc=0xC100)
        unko[699] = line(700, addr=0x2002, data=0x80,
                         opcode=0xAD, pc=0xC100)
        code, out, err = self.run_tool(ares, unko)
        self.assertEqual(code, 1, err)
        self.assertIn("first real divergence at cpu_cycle 700", out)


class DummyReadTests(Harness):
    def test_zero_marker_is_dummy(self):
        ares = [unique(cycle) for cycle in range(1, 61)]
        unko = list(ares)
        ares[29] = line(30, addr=0xC000, data=0xAD, opcode=0x8D, pc=0xC001)
        unko[29] = line(30, addr=0x0000, data=0x00, opcode=0x8D, pc=0xC001)
        code, out, err = self.run_tool(ares, unko)
        self.assertEqual(code, 0, err)
        self.assertIn("no real divergence", out)
        self.assertIn("dummy-read: ", out)

    def test_branch_target_versus_fallthrough_is_dummy(self):
        ares = [unique(cycle) for cycle in range(1, 61)]
        unko = list(ares)
        # Same BPL at pc C013: ares logs the target, unko the fall-through.
        ares[29] = line(30, addr=0xC010, data=0x20, opcode=0xD0, pc=0xC013)
        unko[29] = line(30, addr=0xC015, data=0x20, opcode=0xD0, pc=0xC013)
        code, out, err = self.run_tool(ares, unko)
        self.assertEqual(code, 0, err)
        self.assertIn("no real divergence", out)


class RealDivergenceTests(Harness):
    def test_same_address_data_difference_is_real_and_phase(self):
        ares = [unique(cycle) for cycle in range(1, 61)]
        unko = list(ares)
        ares[24] = line(25, addr=0x2002, data=0x00, opcode=0xAD, pc=0xC100)
        unko[24] = line(25, addr=0x2002, data=0x80, opcode=0xAD, pc=0xC100)
        code, out, err = self.run_tool(ares, unko)
        self.assertEqual(code, 1, err)
        self.assertIn("first real divergence at cpu_cycle 25", out)
        self.assertIn("data (ares 00, unko 80)", out)
        self.assertIn("class: phase ($2002 data)", out)

    def test_control_flow_difference_is_real_and_other(self):
        ares = [unique(cycle) for cycle in range(1, 61)]
        unko = list(ares)
        ares[29] = line(30, addr=0xC100, data=0x4C, opcode=0x4C, pc=0xC100)
        unko[29] = line(30, addr=0xD200, data=0x20, opcode=0x20, pc=0xD200)
        for cycle in range(31, 61):
            ares[cycle - 1] = line(cycle, addr=0xC100 + cycle,
                                   data=cycle & 0xFF, opcode=0x4C, pc=0xC100)
            unko[cycle - 1] = line(cycle, addr=0xD200 + cycle,
                                   data=(cycle + 1) & 0xFF, opcode=0x20,
                                   pc=0xD200)
        code, out, err = self.run_tool(ares, unko)
        self.assertEqual(code, 1, err)
        self.assertIn("first real divergence at cpu_cycle 30", out)
        self.assertIn("class: other", out)

    def test_summary_prints_only_classification(self):
        ares = [unique(cycle) for cycle in range(1, 61)]
        unko = list(ares)
        ares[24] = line(25, addr=0x2002, data=0x00, opcode=0xAD, pc=0xC100)
        unko[24] = line(25, addr=0x2002, data=0x80, opcode=0xAD, pc=0xC100)
        code, out, err = self.run_tool(ares, unko, "--summary")
        self.assertEqual(code, 1, err)
        self.assertIn("first real 25; class phase ($2002 data)", out)
        self.assertNotIn("context:", out)


if __name__ == "__main__":
    unittest.main()
