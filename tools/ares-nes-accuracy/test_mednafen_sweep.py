"""Unit tests for the Mednafen sweep's banding, classification and resume.

No ROMs, no emulator: selection and parsing run on synthetic ledger rows, and
the resume helpers parse hand-written JSONL. The end-to-end run_row is not
exercised here.
"""

import contextlib
import io
import json
import unittest

import build_shortfall
import mednafen_sweep


def row(title, sha, video=90.0, status='ok', region='NTSC', arbitration=None):
    record = {'title': title, 'status': status, 'metric': 'nes-index',
              'video_pct': video, 'sha256': sha, 'region': region}
    if arbitration is not None:
        record['arbitration'] = arbitration
    return record


def lines(*records):
    return [json.dumps(record) for record in records]


class AccuracyBandTests(unittest.TestCase):
    def test_band_boundaries(self):
        self.assertEqual(mednafen_sweep.accuracy_band(0.0), '0-50%')
        self.assertEqual(mednafen_sweep.accuracy_band(49.999), '0-50%')
        self.assertEqual(mednafen_sweep.accuracy_band(50.0), '50-90%')
        self.assertEqual(mednafen_sweep.accuracy_band(90.0), '90-99%')
        self.assertEqual(mednafen_sweep.accuracy_band(99.0), '99-100%')
        self.assertEqual(mednafen_sweep.accuracy_band(99.9999), '99-100%')

    def test_full_and_missing_scores(self):
        self.assertEqual(mednafen_sweep.accuracy_band(100.0), '100%')
        self.assertEqual(mednafen_sweep.accuracy_band(None), 'unmeasured')
        self.assertEqual(mednafen_sweep.accuracy_band('n/a'), 'unmeasured')


class ClassifyTests(unittest.TestCase):
    def test_both_agree(self):
        self.assertEqual(mednafen_sweep.classify(99.9, 99.9),
                         mednafen_sweep.BOTH_AGREE)
        self.assertEqual(mednafen_sweep.classify(100.0, 99.95),
                         mednafen_sweep.BOTH_AGREE)

    def test_only_one_confirms(self):
        self.assertEqual(mednafen_sweep.classify(99.95, 70.0),
                         mednafen_sweep.ARES_CONFIRMS)
        self.assertEqual(mednafen_sweep.classify(70.0, 100.0),
                         mednafen_sweep.MEDNAFEN_CONFIRMS)

    def test_neither_confirms(self):
        self.assertEqual(mednafen_sweep.classify(98.0, 99.89),
                         mednafen_sweep.BOTH_DISAGREE)
        self.assertEqual(mednafen_sweep.classify(None, None),
                         mednafen_sweep.BOTH_DISAGREE)

    def test_bar_is_inclusive_and_custom(self):
        self.assertEqual(mednafen_sweep.classify(99.9, 99.9),
                         mednafen_sweep.BOTH_AGREE)
        self.assertEqual(mednafen_sweep.classify(99.0, 99.0, bar=99.0),
                         mednafen_sweep.BOTH_AGREE)
        self.assertEqual(mednafen_sweep.classify(True, 100.0),
                         mednafen_sweep.MEDNAFEN_CONFIRMS)


class ParseTests(unittest.TestCase):
    def test_mean_and_scored_frames(self):
        text = ('frame  30: shift -3 (mednafen 27) 100.0000%  60228/60228\n'
                'mean over 90 frames: 99.8842%\n')
        self.assertEqual(mednafen_sweep.parse_mean(text), 99.8842)
        self.assertEqual(mednafen_sweep.parse_scored(text), 90)
        self.assertIsNone(mednafen_sweep.parse_mean('no result'))

    def test_low_frames_keeps_order_and_threshold(self):
        text = ('frame  40: shift -8 (mednafen 32)  99.9469%  60196/60228\n'
                'frame  41: shift -8 (mednafen 33)  99.8000%  60170/60228\n'
                'frame  42: shift -3 (mednafen 39) 100.0000%  60228/60228\n')
        low = mednafen_sweep.low_frames(text, threshold=99.9)
        self.assertEqual([item['frame'] for item in low], [41])
        self.assertEqual(low[0]['pct'], 99.8)


class ResumeTests(unittest.TestCase):
    def test_recorded_titles_skips_blank_and_broken_lines(self):
        text = ['{"title": "A", "status": "ok"}', '', 'not json',
                '{"title": "B", "status": "error"}']
        self.assertEqual(mednafen_sweep.recorded_titles(text), {'A', 'B'})

    def test_retry_errors_only_treats_ok_as_done(self):
        text = ['{"title": "A", "status": "ok"}',
                '{"title": "B", "status": "error"}',
                '{"title": "C", "status": "rom-missing"}']
        self.assertEqual(
            mednafen_sweep.recorded_titles(text, include_failed=False), {'A'})

    def test_select_rows_preserves_order(self):
        rows = [{'title': 'A'}, {'title': 'B'}, {'title': 'C'}]
        pending = mednafen_sweep.select_rows(rows, {'B'})
        self.assertEqual([item['title'] for item in pending], ['A', 'C'])

    def test_title_filter_is_case_insensitive_substring(self):
        self.assertEqual(mednafen_sweep.title_filter('Side, zelda'),
                         ['side', 'zelda'])
        self.assertIsNone(mednafen_sweep.title_filter(''))
        filters = mednafen_sweep.title_filter('SIDE')
        self.assertTrue(mednafen_sweep.matches('Side Pocket (Europe)', filters))
        self.assertFalse(mednafen_sweep.matches('Thexder (Japan)', filters))


class TargetSelectionTests(unittest.TestCase):
    def test_uses_the_report_population(self):
        records = [
            row('Low (USA)', 'aa', 90.0),
            row('Duplicate (Europe)', 'aa', 80.0),
            row('Ignored (Beta)', 'bb', 10.0),
            row('Perfect (USA)', 'cc', 100.0),
            row('Broken (USA)', 'dd', None, status='error'),
            row('Outlier (Europe)', 'ee', 70.0, arbitration={
                'ares': 70.0, 'mesen': 100.0, 'fceux': 100.0,
                'verdict': 'ares-outlier'}),
        ]
        with contextlib.redirect_stderr(io.StringIO()):
            targets = mednafen_sweep.below_100_targets(records)
        titles = [item['title'] for item in targets]
        # The ignored beta row is dropped, the duplicate collapses to the
        # lower score, the 100 and the error row are not targets, and the
        # arbitration row scores 100 so it leaves the list.
        self.assertEqual(titles, ['Duplicate (Europe)'])
        self.assertEqual(build_shortfall.score(targets[0]), 80.0)


if __name__ == '__main__':
    unittest.main()
