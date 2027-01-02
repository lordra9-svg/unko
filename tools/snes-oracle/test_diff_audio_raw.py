"""Synthetic tests for diff-audio-raw.py's probe alignment.

No ROMs and no emulator: both PCM streams are generated here. The regression
case is an equal stream whose probe window is silent; every offset ties at
zero differences, and the tool must pick offset 0 rather than the
`-max-offset` boundary.
"""

import array
import os
import re
import struct
import subprocess
import sys
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
DIFF = os.path.join(HERE, "diff-audio-raw.py")

SAMPLES = 600


def loud(count=SAMPLES):
    """A non-repeating, non-silent i16 pattern."""
    return [((i * 37) % 20001) - 10000 for i in range(count)]


def write_i16(path, samples):
    with open(path, "wb") as handle:
        handle.write(array.array("h", samples).tobytes())


def write_f32(path, samples):
    with open(path, "wb") as handle:
        handle.write(
            struct.pack("<%df" % len(samples), *(value / 32768.0 for value in samples))
        )


def run(ours, ares, *extra):
    process = subprocess.run(
        [sys.executable, DIFF, ours, ares, *extra], capture_output=True, text=True
    )
    return process.returncode, process.stdout


class AlignmentTests(unittest.TestCase):
    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory()
        self.directory = self._tmp.name

    def tearDown(self):
        self._tmp.cleanup()

    def write_ours(self, samples):
        path = os.path.join(self.directory, "ours.f32")
        write_f32(path, samples)
        return path

    def write_ares(self, samples):
        path = os.path.join(self.directory, "ares.i16")
        write_i16(path, samples)
        return path

    def test_equal_streams_with_silent_probe_choose_offset_zero(self):
        # The probe window is silent (as in many game captures), so every
        # offset matches it equally. The non-silent tail lies past the probe
        # windows the offset search can reach, so the old first-minimum rule
        # picked -max_offset, shifted the tail out of the compared overlap and
        # scored an identical stream below 100%. Offset 0 must be chosen and
        # report the whole 600 samples at 100%.
        signal = [0] * (SAMPLES - 40) + [1000] * 40
        code, out = run(self.write_ours(signal), self.write_ares(list(signal)))
        self.assertEqual(code, 0)
        self.assertRegex(out, r"offset 0: 0 differing samples over 600 ")
        self.assertIn("100.0000% identical", out)

    def test_fully_silent_equal_streams_choose_offset_zero(self):
        # Every offset ties at 0 over a completely silent stream. The tie must
        # select offset 0 and compare the full window, not -max_offset with a
        # shortened overlap.
        signal = [0] * SAMPLES
        code, out = run(self.write_ours(signal), self.write_ares(list(signal)))
        self.assertEqual(code, 0)
        self.assertRegex(out, r"offset 0: 0 differing samples over 600 ")
        self.assertIn("100.0000% identical", out)

    def test_tail_probe_finds_genuine_offset(self):
        # The early audio is silent and the loud content lies in the final
        # window the old probe loop skipped. With a real +2 stream offset the
        # tail probe must align on +2 and compare all 600 samples at 100%.
        signal = [0] * 450 + loud(150)
        ares = [0, 0] + signal
        code, out = run(self.write_ours(signal), self.write_ares(ares))
        self.assertEqual(code, 0)
        self.assertRegex(out, r"offset 2: 0 differing samples over 600 ")
        self.assertIn("100.0000% identical", out)

    def test_shifted_stream_near_end_finds_valid_offset(self):
        # The loudest probe sits near the stream end, so the real +200 offset
        # leaves fewer than half a probe of overlap at that probe start. The
        # search must retry the offset at an earlier fallback probe start
        # instead of discarding it; the old tool discarded it and reported a
        # wrong offset at 0%.
        ours = list(range(1, 301)) + list(range(10000, 10300))
        ares = [0] * 200 + ours[:400]
        code, out = run(self.write_ours(ours), self.write_ares(ares))
        self.assertEqual(code, 0)
        self.assertRegex(out, r"offset 200: 0 differing samples over 400 ")
        self.assertIn("100.0000% identical", out)

    def test_genuine_positive_offset_is_selected(self):
        # ares carries two leading samples before our stream: the real
        # alignment is +2, as in the MSU1 stream lead.
        signal = loud()
        ares = [0, 0] + signal
        code, out = run(self.write_ours(signal), self.write_ares(ares))
        self.assertEqual(code, 0)
        self.assertRegex(out, r"offset 2: 0 differing samples over 600 ")
        self.assertIn("100.0000% identical", out)

    def test_genuine_negative_offset_is_selected(self):
        # Our stream starts two samples late: the real alignment is -2.
        signal = loud()
        ours = [0, 0] + signal
        code, out = run(self.write_ours(ours), self.write_ares(signal))
        self.assertEqual(code, 0)
        self.assertRegex(out, r"offset -2: 0 differing samples over 600 ")
        self.assertIn("100.0000% identical", out)

    def test_real_mismatch_still_reports_below_100(self):
        ares = loud()
        ours = list(ares)
        ours[-1] += 1
        code, out = run(self.write_ours(ours), self.write_ares(ares))
        self.assertEqual(code, 1)
        self.assertRegex(out, r"offset 0: 1 differing samples over 600 ")
        self.assertIn("99.8333% identical", out)
        self.assertNotIn("100.0000% identical", out)

    def test_periodic_tail_tie_is_broken_by_full_overlap(self):
        # The loudest probe lies in the periodic tail, where offsets 0 and 4
        # tie at zero differences, while the ramp before it only aligns at
        # offset 4. The tie must be resolved on the full overlap, not by the
        # smallest |offset|.
        signal = [i // 2 for i in range(100)] + [0] * 100 + [
            1000, 1000, -1000, -1000
        ] * 100
        ares = [0] * 4 + signal
        code, out = run(self.write_ours(signal), self.write_ares(ares))
        self.assertEqual(code, 0)
        self.assertRegex(out, r"offset 4: 0 differing samples over 600 ")
        self.assertIn("100.0000% identical", out)

    def test_tied_periodic_probe_prefers_exact_shift_over_dropped_samples(self):
        # Both streams are mostly periodic, with one nonperiodic sample, and
        # ares starts with the pattern followed by signal[:-4]. The probe ties
        # offsets 0 and 4, and the full overlap is exact at offset 4 over 596
        # samples while offset 0 has 2 mismatches over 600. Charging the 4
        # omitted boundary samples to offset 4 made offset 0 win; the common
        # overlap must resolve the tie in favour of the exact shift.
        signal = [1000, 1000, -1000, -1000] * 150
        signal[10] = 0
        ares = [1000, 1000, -1000, -1000] + signal[:-4]
        code, out = run(self.write_ours(signal), self.write_ares(ares))
        self.assertEqual(code, 0)
        self.assertRegex(out, r"offset 4: 0 differing samples over 596 ")
        self.assertIn("100.0000% identical", out)

    def test_shorter_silent_overlap_cannot_drop_boundary_mismatches(self):
        # Offset 2 overlaps only 598 samples and avoids the two trailing
        # mismatches, while offset 0 reports them over the full 600. A
        # shorter overlap must account for the dropped samples so it cannot
        # win; the old tool chose offset 2 at 100%.
        ours = [0] * 598 + [1, 1]
        ares = [0] * 600
        code, out = run(self.write_ours(ours), self.write_ares(ares))
        self.assertEqual(code, 1)
        self.assertRegex(out, r"offset 0: 2 differing samples over 600 ")
        self.assertNotIn("100.0000% identical", out)

    def test_large_tied_silent_stream_reports_final_mismatch(self):
        # A silent stream ties every offset in the probe and the common
        # overlap; block-wise equality must still find the single differing
        # sample at the end and keep offset 0, over several comparison blocks.
        samples = 20_000
        ours = os.path.join(self.directory, "ours.i16")
        write_i16(ours, [0] * (samples - 1) + [1])
        code, out = run(
            ours, self.write_ares([0] * samples), "--ours-i16"
        )
        self.assertEqual(code, 1)
        self.assertRegex(out, r"offset 0: 1 differing samples over 20000 ")
        self.assertIn("99.9950% identical", out)

    def test_ours_i16_flag_and_window_contract_unchanged(self):
        # MSU1 compares an interleaved i16 stream directly with --ours-i16 and
        # --window; keep accepting both and reporting the same summary line.
        signal = loud(400)
        ours = os.path.join(self.directory, "ours.i16")
        write_i16(ours, signal)
        code, out = run(
            ours, self.write_ares(signal), "--ours-i16", "--window", "400"
        )
        self.assertEqual(code, 0)
        self.assertRegex(out, r"offset 0: 0 differing samples over 400 ")
        self.assertIn("100.0000% identical", out)
        self.assertRegex(out, re.compile(r"ours samples: 400 \(200 stereo frames\)"))


if __name__ == "__main__":
    unittest.main()
