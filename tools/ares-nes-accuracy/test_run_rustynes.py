"""Tests for the RustyNES palette-index harness.

The fast scorer packs each 16-bit frame into one integer so the +/-8 search is
C-level.  These tests pin it to ``rerun_index.index_metrics`` (the ares scorer)
on synthetic sequences, including the warm-up exclusion rule.
"""

import random
import unittest
from array import array

import rerun_index
import run_rustynes

PIXELS = run_rustynes.PIXELS


def frame_bytes(values):
    return array('H', values).tobytes()


def uniform(value):
    return frame_bytes([value] * PIXELS)


def content(seed, pixels=PIXELS):
    rng = random.Random(seed)
    return frame_bytes([rng.randrange(512) for _ in range(pixels)])


def as_sequence(frames, end):
    """A rerun_index sequence (array('H')) from frame byte strings."""
    out = array('H')
    for raw in frames[:end]:
        out.frombytes(raw)
    return out


class FrameTests(unittest.TestCase):
    def test_uniform_and_mismatch(self):
        blank = run_rustynes.Frame(uniform(7))
        same = run_rustynes.Frame(uniform(7))
        other = run_rustynes.Frame(uniform(8))
        self.assertTrue(blank.uniform)
        self.assertEqual(run_rustynes.mismatch(blank, same), 0)
        self.assertEqual(run_rustynes.mismatch(blank, other), PIXELS)

    def test_short_frame_is_rejected(self):
        with self.assertRaises(ValueError):
            run_rustynes.Frame(b'\x00' * 10)

    def test_partial_mismatch(self):
        values = [1] * PIXELS
        values[0] = 2
        values[-1] = 3
        self.assertEqual(
            run_rustynes.mismatch(
                run_rustynes.Frame(frame_bytes(values)),
                run_rustynes.Frame(frame_bytes([1] * PIXELS))),
            2)
        self.assertFalse(run_rustynes.Frame(frame_bytes(values)).uniform)


class ScorerParityTests(unittest.TestCase):
    """The fast scorer must reproduce rerun_index.index_metrics exactly."""

    def compare(self, ours_raw, ref_raw, start, end):
        ours = [run_rustynes.Frame(raw) for raw in ours_raw]
        ref = [run_rustynes.Frame(raw) for raw in ref_raw]
        fast = run_rustynes.index_metrics(ours, ref, start=start, end=end)
        slow = rerun_index.index_metrics(
            as_sequence(ours_raw, end), as_sequence(ref_raw, end),
            start=start, end=end)
        self.assertEqual(fast['video_pct'], slow['video_pct'])
        self.assertEqual(fast['final_video_pct'], slow['final_video_pct'])
        self.assertEqual(fast['excluded_frames'], slow['excluded_frames'])
        self.assertEqual(fast['scored_frames'], slow['scored_frames'])
        return fast

    def test_identical_frames_prefer_zero_shift(self):
        frames = [content(seed) for seed in range(4)]
        metrics = self.compare(frames, frames, 0, 4)
        self.assertEqual(metrics['video_pct'], 100.0)
        # rerun_index picks -8 on a tie because it scans -8 first; the harness
        # reports the smallest absolute alignment instead.
        self.assertEqual(metrics['index_shift'], 0)

    def test_real_offset_is_found(self):
        ours = [content(seed) for seed in range(8)]
        # ref frame i is ours frame i-1, so ref lags ours by one frame.
        ref = [content(0)] + ours[:-1]
        metrics = self.compare(ours, ref, 0, 8)
        self.assertEqual(metrics['index_shift'], 1)
        self.assertEqual(metrics['video_pct'], 100.0)

    def test_warm_up_exclusion_matches(self):
        ours = [uniform(0), uniform(0), content(1), content(2)]
        ref = [uniform(5), uniform(0), content(1), content(2)]
        metrics = self.compare(ours, ref, 0, 4)
        # Frame 0 is blank in both engines with different colours: excluded.
        self.assertEqual(metrics['excluded_frames'], 1)
        self.assertEqual(metrics['video_pct'], 100.0)

    def test_one_sided_blank_is_scored(self):
        ours = [content(3), content(1), content(2)]
        ref = [uniform(0), content(1), content(2)]
        metrics = self.compare(ours, ref, 0, 3)
        # Only frame 0 can be excluded; ours is not uniform, so the rule must
        # turn off immediately and score the divergence.
        self.assertEqual(metrics['excluded_frames'], 0)
        # Two of three frames match exactly; the one-sided blank frame is
        # scored as a divergence rather than excluded.
        self.assertGreater(metrics['video_pct'], 66)
        self.assertLess(metrics['video_pct'], 67)


class TraceMetricTests(unittest.TestCase):
    def test_rate_is_same_frame(self):
        ours = [(1, 2, 3), (4, 5, 6), (7, 8, 9)]
        ref = [(1, 0, 3), (4, 5, 0), (0, 8, 9)]
        self.assertEqual(run_rustynes.rate(ours, ref, 2, 0), round(2 / 3 * 100, 4))
        self.assertEqual(run_rustynes.rate(ours, ref, 2, 1), 50.0)

    def test_geometry_metrics_steady_and_shift(self):
        ours = [(0, 0, 100 + i) for i in range(40)]
        ref = [(0, 0, 100 + i) for i in range(40)]
        metrics = run_rustynes.geometry_metrics(ours, ref)
        self.assertEqual(metrics['geometry_pct'], 100.0)
        self.assertEqual(metrics['steady_geometry_pct'], 100.0)
        self.assertEqual(metrics['best_geometry_pct'], 100.0)
        self.assertEqual(metrics['geometry_shift'], 0)


class MergeTests(unittest.TestCase):
    def test_merge_preserves_order_and_overrides(self):
        baseline = [{'title': 'a', 'status': 'error'},
                    {'title': 'b', 'status': 'error'}]
        override = [{'title': 'b', 'status': 'ok'},
                    {'title': 'c', 'status': 'ok'}]
        merged = run_rustynes.merge_rows(baseline, override)
        self.assertEqual([row['title'] for row in merged], ['a', 'b', 'c'])
        self.assertEqual(merged[1]['status'], 'ok')

    def test_is_done_respects_since_and_retry(self):
        row = {'tested': '2026-12-08', 'status': 'error'}
        # By default a recorded error counts as measured (do not retry every
        # restart); --retry-errors makes it pending again.
        self.assertTrue(run_rustynes.is_done(row, '2026-12-08', False))
        self.assertFalse(run_rustynes.is_done(row, '2026-12-08', True))
        self.assertFalse(run_rustynes.is_done(row, '2026-12-09', True))
        ok = {'tested': '2026-12-08', 'status': 'ok'}
        self.assertTrue(run_rustynes.is_done(ok, '2026-12-08', True))


if __name__ == '__main__':
    unittest.main()