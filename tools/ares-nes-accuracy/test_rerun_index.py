"""Unit tests for the ledger record builder in rerun_index.

No ROMs, ares, or subprocesses: every case exercises the pure record-building
logic directly.
"""

import json
import os
from array import array
import tempfile
import unittest
from unittest import mock

import rerun_index


def base_record():
    return {
        'system': 'nes', 'format': 'Headered', 'title': 'Some Game',
        'oracle': 'ares', 'frames': 120, 'tested': '2026-11-29',
        'sha256': 'abc123', 'status': 'ok', 'metric': 'nes-index',
    }


def score_values():
    return {key: float(index + 1) for index, key in enumerate(rerun_index.SCORE_FIELDS)}


def ok_metrics():
    metrics = score_values()
    metrics.update({'status': 'ok', 'tested': '2026-11-30', 'metric': 'nes-index'})
    return metrics


def failed_metrics():
    metrics = score_values()
    metrics.update({
        'status': 'error',
        'error': 'ares capture is a uniform blank frame (board unsupported by the oracle)',
        'tested': '2026-11-30',
        'metric': 'nes-index',
    })
    return metrics


class BuildRecordTests(unittest.TestCase):
    def test_failed_record_nulls_every_score_field(self):
        record = rerun_index.build_record(base_record(), failed_metrics())
        for key in rerun_index.SCORE_FIELDS:
            with self.subTest(field=key):
                self.assertIsNone(record[key])

    def test_failed_record_clears_stale_scores_absent_from_metrics(self):
        base = base_record()
        base.update({key: 99.0 for key in rerun_index.SCORE_FIELDS})
        metrics = {'status': 'error', 'error': 'boom'}
        record = rerun_index.build_record(base, metrics)
        for key in rerun_index.SCORE_FIELDS:
            with self.subTest(field=key):
                self.assertIsNone(record[key])

    def test_failed_record_keeps_metadata_and_error(self):
        record = rerun_index.build_record(base_record(), failed_metrics())
        self.assertEqual(record['title'], 'Some Game')
        self.assertEqual(record['sha256'], 'abc123')
        self.assertEqual(record['frames'], 120)
        self.assertEqual(record['tested'], '2026-11-30')
        self.assertEqual(record['metric'], 'nes-index')
        self.assertEqual(record['status'], 'error')
        self.assertIn('uniform blank frame', record['error'])

    def test_any_non_ok_status_nulls_scores(self):
        for status in ('error', 'unmeasured', 'failed'):
            with self.subTest(status=status):
                record = rerun_index.build_record(
                    base_record(), {'status': status, 'error': 'x'})
                for key in rerun_index.SCORE_FIELDS:
                    self.assertIsNone(record[key])

    def test_ok_record_keeps_every_score_field(self):
        record = rerun_index.build_record(base_record(), ok_metrics())
        values = score_values()
        for key in rerun_index.SCORE_FIELDS:
            with self.subTest(field=key):
                self.assertEqual(record[key], values[key])

    def test_ok_record_keeps_metadata(self):
        record = rerun_index.build_record(base_record(), ok_metrics())
        self.assertEqual(record['title'], 'Some Game')
        self.assertEqual(record['sha256'], 'abc123')
        self.assertEqual(record['frames'], 120)
        self.assertEqual(record['tested'], '2026-11-30')
        self.assertEqual(record['status'], 'ok')

    def test_ok_record_clears_stale_error_from_a_recovered_row(self):
        base = base_record()
        base['status'] = 'error'
        base['error'] = 'ares capture is a uniform blank frame (board unsupported by the oracle)'
        record = rerun_index.build_record(base, ok_metrics())
        self.assertEqual(record['status'], 'ok')
        self.assertNotIn('error', record)

    def test_ok_record_still_drops_legacy_score_fields(self):
        # The successful path drops legacy fields before merging new metrics.
        base = base_record()
        base.update({key: 50.0 for key in rerun_index.LEGACY_SCORE_FIELDS})
        record = rerun_index.build_record(
            base, {'status': 'ok', 'video_pct': 75.0})
        for key in rerun_index.LEGACY_SCORE_FIELDS:
            with self.subTest(field=key):
                self.assertNotIn(key, record)
        self.assertEqual(record['video_pct'], 75.0)


class OracleEnvTests(unittest.TestCase):
    def test_dendy_selects_dendy_machine(self):
        env = rerun_index.oracle_env('DENDY')
        self.assertEqual(env['ARES_SYSTEM'], 'Dendy')

    def test_pal_stays_header_driven_on_famicom(self):
        env = rerun_index.oracle_env('PAL')
        self.assertEqual(env['ARES_SYSTEM'], 'Famicom')

    def test_ntsc_none_and_empty_stay_on_famicom(self):
        for region in ('NTSC', None, ''):
            with self.subTest(region=region):
                env = rerun_index.oracle_env(region)
                self.assertEqual(env['ARES_SYSTEM'], 'Famicom')

    def test_audio_rate_is_set(self):
        self.assertEqual(rerun_index.oracle_env('NTSC')['ARES_AUDIO_RATE'], '44100')

    def test_region_variable_is_never_set(self):
        # ares-capture.sh does not read ARES_REGION; the machine name is the
        # only region control. A stray ARES_REGION would be silently ignored.
        for region in ('DENDY', 'PAL', 'NTSC', None, ''):
            with self.subTest(region=region):
                self.assertNotIn('ARES_REGION', rerun_index.oracle_env(region))


def aggregate(corrected_matches, total, frames=90, unavailable=0):
    return {
        'frames': frames,
        'total': total,
        'uncorrected_matches': total,
        'corrected_matches': corrected_matches,
        'oam_unavailable_frames': unavailable,
    }


class MergeSpriteAwareTests(unittest.TestCase):
    def test_pal_row_uses_the_corrected_score(self):
        metrics = {'video_pct': 99.0918, 'index_shift': 0}
        result = rerun_index.merge_sprite_aware(
            metrics, 'PAL', aggregate(1000, 1000))
        self.assertEqual(result['video_pct'], 100.0)
        self.assertEqual(result['uncorrected_video_pct'], 99.0918)
        self.assertIs(result['sprite_aware'], True)

    def test_ntsc_row_is_untouched_and_gains_no_keys(self):
        metrics = {'video_pct': 100.0, 'index_shift': -2}
        before = dict(metrics)
        result = rerun_index.merge_sprite_aware(
            metrics, 'NTSC', aggregate(1000, 1000))
        self.assertIs(result, metrics)
        self.assertEqual(result, before)
        self.assertNotIn('uncorrected_video_pct', result)
        self.assertNotIn('sprite_aware', result)

    def test_dendy_row_is_untouched(self):
        metrics = {'video_pct': 98.5, 'index_shift': 1}
        result = rerun_index.merge_sprite_aware(
            metrics, 'DENDY', aggregate(1000, 1000))
        self.assertEqual(result, {'video_pct': 98.5, 'index_shift': 1})

    def test_pal_row_records_the_uncorrected_provenance(self):
        metrics = {'video_pct': 99.1145}
        result = rerun_index.merge_sprite_aware(
            metrics, 'PAL', aggregate(9998, 10000))
        self.assertEqual(result['uncorrected_video_pct'], 99.1145)
        self.assertEqual(result['video_pct'], 99.98)
        self.assertTrue(result['sprite_aware'])

    def test_pal_row_with_no_oam_still_scores(self):
        # The score falls back to the uncorrected one and says why, instead
        # of raising for a title whose $4014 transfer cannot be sampled.
        metrics = {'video_pct': 99.5}
        result = rerun_index.merge_sprite_aware(
            metrics, 'PAL', aggregate(9950, 10000, unavailable=90))
        self.assertEqual(result['video_pct'], 99.5)
        self.assertEqual(result['uncorrected_video_pct'], 99.5)
        self.assertEqual(result['sprite_aware_oam'], 'unavailable')
        self.assertTrue(result['sprite_aware'])

    def test_frame_boundary_fallback_is_recorded(self):
        metrics = {'video_pct': 99.0}
        result = rerun_index.merge_sprite_aware(
            metrics, 'PAL', aggregate(9990, 10000),
            oam_fallback='frame-boundary OAM')
        self.assertEqual(result['sprite_aware_oam'], 'frame-boundary OAM')

    def test_empty_aggregate_leaves_the_plain_score(self):
        metrics = {'video_pct': 99.0}
        result = rerun_index.merge_sprite_aware(
            metrics, 'PAL', {'total': 0, 'frames': 0})
        self.assertEqual(result, {'video_pct': 99.0})


class SpriteFieldsOnFailureTests(unittest.TestCase):
    def test_failed_ntsc_record_gains_no_sprite_fields(self):
        record = rerun_index.build_record(
            base_record(), {'status': 'error', 'error': 'x'})
        self.assertNotIn('uncorrected_video_pct', record)
        self.assertNotIn('sprite_aware', record)
        self.assertNotIn('sprite_aware_oam', record)

    def test_failed_pal_record_nulls_the_corrected_score(self):
        base = base_record()
        base.update({'video_pct': 99.0, 'uncorrected_video_pct': 99.0,
                     'sprite_aware': True, 'sprite_aware_oam': 'unavailable'})
        record = rerun_index.build_record(
            base, {'status': 'error', 'error': 'x'})
        self.assertIsNone(record['uncorrected_video_pct'])
        self.assertNotIn('sprite_aware', record)
        self.assertNotIn('sprite_aware_oam', record)


class TargetTitlesTests(unittest.TestCase):
    def test_titles_file_matches_whole_titles_only(self):
        rows = [
            {'title': 'Foo (Europe)'},
            {'title': 'Foo (Europe) (Virtual Console)'},
            {'title': 'Bar'},
        ]
        with tempfile.TemporaryDirectory() as directory:
            ledger = os.path.join(directory, 'ledger.jsonl')
            with open(ledger, 'w') as handle:
                for row in rows:
                    handle.write(json.dumps(row) + '\n')
            titles = os.path.join(directory, 'titles.txt')
            with open(titles, 'w') as handle:
                handle.write('Foo (Europe)\nMissing (Europe)\n')
            argv = ['rerun_index.py', '--titles-file=' + titles]
            with mock.patch.object(rerun_index, 'LEDGER', ledger), \
                    mock.patch.object(rerun_index.sys, 'argv', argv):
                result = rerun_index.target_titles('', False, None)
        self.assertEqual(result, ['Foo (Europe)'])


class ParseMaxShiftTests(unittest.TestCase):
    def test_default_is_eight_and_argv_is_untouched(self):
        argv = ['A', '--all']
        max_shift, rest = rerun_index.parse_max_shift(argv)
        self.assertEqual(max_shift, 8)
        self.assertEqual(rest, argv)

    def test_space_separated_value_is_consumed(self):
        max_shift, rest = rerun_index.parse_max_shift(['A', '--max-shift', '8'])
        self.assertEqual(max_shift, 8)
        self.assertEqual(rest, ['A'])

    def test_equals_value_is_consumed(self):
        max_shift, rest = rerun_index.parse_max_shift(['--max-shift=8', 'A'])
        self.assertEqual(max_shift, 8)
        self.assertEqual(rest, ['A'])

    def test_non_integer_is_rejected(self):
        with self.assertRaises(SystemExit):
            rerun_index.parse_max_shift(['--max-shift', 'wide'])

    def test_negative_is_rejected(self):
        with self.assertRaises(SystemExit):
            rerun_index.parse_max_shift(['--max-shift=-1'])

    def test_missing_value_is_rejected(self):
        with self.assertRaises(SystemExit):
            rerun_index.parse_max_shift(['--max-shift'])


class IndexMetricsShiftWindowTests(unittest.TestCase):
    def _frames(self, count, pixels):
        seq = array('H')
        for frame in range(count):
            seq.extend(frame * 16 + x for x in range(pixels))
        return seq

    def test_default_is_the_wide_window_and_max_shift_overrides_it(self):
        pixels = 8
        with mock.patch.object(rerun_index, 'PIXELS', pixels):
            ours = self._frames(12, pixels)
            # ref has five leading frames, then exactly ours: ref[i + 5] == ours[i].
            ref = self._frames(5, pixels) + ours
            default = rerun_index.index_metrics(ours, ref, start=0, end=12)
            narrow = rerun_index.index_metrics(
                ours, ref, start=0, end=12, max_shift=3)
            wide = rerun_index.index_metrics(
                ours, ref, start=0, end=12, max_shift=8)
        # The default is now the +/-8 window, so it finds the exact +5 offset.
        self.assertEqual(default['index_shift'], 5)
        self.assertEqual(default['video_pct'], 100.0)
        self.assertEqual(default, wide)
        # A narrower override still cannot see the +5 alignment.
        self.assertNotEqual(narrow['index_shift'], 5)
        self.assertLess(narrow['video_pct'], 100.0)


if __name__ == '__main__':
    unittest.main()
