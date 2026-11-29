"""Unit tests for the accuracy pre-flight checks.

No ROMs, ares, or network are needed: every case exercises the scoring,
staleness, and repeat-comparison logic directly.
"""

import contextlib
import io
import json
import os
import tempfile
import unittest

import check_run


def row(title, **fields):
    record = {'title': title, 'status': 'ok'}
    record.update(fields)
    return record


class DiffScoringTests(unittest.TestCase):
    def test_nes_index_uses_video_pct_over_steady(self):
        # A nes-index row must score on video_pct even when a stale
        # steady_geometry_pct field is still present.
        baseline = {'A': row('A', metric='nes-index', video_pct=80.0,
                             steady_geometry_pct=100.0)}
        current = {'A': row('A', metric='nes-index', video_pct=90.0,
                            steady_geometry_pct=100.0)}
        result = check_run.diff_rows(baseline, current)
        self.assertEqual(len(result['improved']), 1)
        self.assertEqual(result['improved'][0][1:3], (80.0, 90.0))

    def test_legacy_uses_steady_geometry(self):
        baseline = {'A': row('A', steady_geometry_pct=95.0)}
        current = {'A': row('A', steady_geometry_pct=90.0)}
        result = check_run.diff_rows(baseline, current)
        self.assertEqual(len(result['regressed']), 1)
        self.assertEqual(result['regressed'][0][1:3], (95.0, 90.0))

    def test_video_pct_precedes_best_geometry(self):
        baseline = {'A': row('A', video_pct=70.0, best_geometry_pct=50.0)}
        current = {'A': row('A', video_pct=70.0, best_geometry_pct=99.0)}
        result = check_run.diff_rows(baseline, current)
        self.assertEqual(result['unchanged'], 1)
        self.assertEqual(result['improved'], [])

    def test_best_geometry_is_the_last_fallback(self):
        baseline = {'A': row('A', best_geometry_pct=40.0)}
        current = {'A': row('A', best_geometry_pct=60.0)}
        result = check_run.diff_rows(baseline, current)
        self.assertEqual(len(result['improved']), 1)

    def test_tolerance_ignores_small_drift(self):
        baseline = {'A': row('A', video_pct=90.0)}
        current = {'A': row('A', video_pct=90.00005)}
        self.assertEqual(check_run.diff_rows(baseline, current)['unchanged'], 1)
        # With no tolerance the same move is an improvement.
        result = check_run.diff_rows(baseline, current, tolerance=0.0)
        self.assertEqual(len(result['improved']), 1)

    def test_regression_beyond_tolerance(self):
        baseline = {'A': row('A', video_pct=90.0)}
        current = {'A': row('A', video_pct=89.9)}
        result = check_run.diff_rows(baseline, current)
        self.assertEqual(len(result['regressed']), 1)
        self.assertEqual(result['unchanged'], 0)

    def test_added_and_removed_are_reported_not_failed(self):
        baseline = {'Gone': row('Gone', video_pct=50.0)}
        current = {'New': row('New', video_pct=50.0)}
        result = check_run.diff_rows(baseline, current)
        self.assertEqual(result['added'], ['New'])
        self.assertEqual(result['removed'], ['Gone'])
        self.assertEqual(result['improved'], [])
        self.assertEqual(result['regressed'], [])

    def test_unscored_rows_are_skipped(self):
        baseline = {'A': row('A')}
        current = {'A': row('A')}
        result = check_run.diff_rows(baseline, current)
        self.assertEqual(result['unscored'], ['A'])
        self.assertEqual(result['unchanged'], 0)


def write_ledger(path, rows):
    with open(path, 'w') as handle:
        for record in rows:
            handle.write(json.dumps(record) + '\n')


class MigrationTests(unittest.TestCase):
    def test_legacy_to_index_drop_is_migrated_not_regressed(self):
        baseline = {'A': row('A', steady_geometry_pct=99.0)}
        current = {'A': row('A', metric='nes-index', video_pct=60.0)}
        result = check_run.diff_rows(baseline, current)
        self.assertEqual(len(result['migrated']), 1)
        self.assertEqual(result['migrated'][0][0], 'A')
        self.assertEqual(result['migrated'][0][1:3], (99.0, 60.0))
        self.assertEqual(result['regressed'], [])
        self.assertEqual(result['unchanged'], 0)

    def test_legacy_to_index_improvement_is_migrated_not_improved(self):
        baseline = {'A': row('A', steady_geometry_pct=60.0)}
        current = {'A': row('A', metric='nes-index', video_pct=99.0)}
        result = check_run.diff_rows(baseline, current)
        self.assertEqual(len(result['migrated']), 1)
        self.assertEqual(result['improved'], [])
        self.assertEqual(result['unchanged'], 0)

    def test_index_to_index_drop_still_regresses(self):
        baseline = {'A': row('A', metric='nes-index', video_pct=99.0)}
        current = {'A': row('A', metric='nes-index', video_pct=60.0)}
        result = check_run.diff_rows(baseline, current)
        self.assertEqual(len(result['regressed']), 1)
        self.assertEqual(result['migrated'], [])

    def test_legacy_to_legacy_still_compares_scores(self):
        baseline = {'A': row('A', steady_geometry_pct=95.0)}
        current = {'A': row('A', steady_geometry_pct=90.0)}
        result = check_run.diff_rows(baseline, current)
        self.assertEqual(len(result['regressed']), 1)
        self.assertEqual(result['migrated'], [])

    def test_command_diff_migration_alone_exits_zero(self):
        with tempfile.TemporaryDirectory() as tmp:
            baseline_path = os.path.join(tmp, 'baseline.jsonl')
            current_path = os.path.join(tmp, 'current.jsonl')
            write_ledger(baseline_path, [row('A', steady_geometry_pct=99.0)])
            write_ledger(current_path,
                         [row('A', metric='nes-index', video_pct=60.0)])
            stdout = io.StringIO()
            with contextlib.redirect_stdout(stdout):
                code = check_run.command_diff(baseline_path, current_path, 0.0001)
        self.assertEqual(code, 0)
        self.assertIn('Migrated (1):', stdout.getvalue())
        self.assertIn('Unchanged: 0', stdout.getvalue())


class StalenessTests(unittest.TestCase):
    def test_binary_older_than_source_is_stale(self):
        self.assertTrue(check_run.is_stale(100.0, 200.0))

    def test_binary_newer_than_source_is_not_stale(self):
        self.assertFalse(check_run.is_stale(200.0, 100.0))

    def test_equal_mtime_is_not_stale(self):
        self.assertFalse(check_run.is_stale(100.0, 100.0))

    def test_missing_source_is_not_stale(self):
        self.assertFalse(check_run.is_stale(100.0, None))


class DeterminismTests(unittest.TestCase):
    def test_identical_runs_have_no_moved_titles(self):
        runs = [{'A': 90.0, 'B': 50.0}, {'A': 90.0, 'B': 50.0}]
        self.assertEqual(check_run.compare_scores(runs), [])

    def test_moved_score_is_reported(self):
        runs = [{'A': 90.0}, {'A': 91.0}]
        self.assertEqual(
            check_run.compare_scores(runs), [('A', [90.0, 91.0])])

    def test_none_to_value_counts_as_moved(self):
        runs = [{'A': None}, {'A': 0.0}]
        self.assertEqual(check_run.compare_scores(runs), [('A', [None, 0.0])])


if __name__ == '__main__':
    unittest.main()
