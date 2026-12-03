"""Unit tests for the ledger record builder in rerun_index.

No ROMs, ares, or subprocesses: every case exercises the pure record-building
logic directly.
"""

import unittest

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


if __name__ == '__main__':
    unittest.main()
