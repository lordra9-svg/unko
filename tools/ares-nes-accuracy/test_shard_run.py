"""Unit tests for the resumable shard driver.

No ROMs, ares, or subprocesses: every case exercises the pure selection,
resume, chunking, error-detection, merge, and ledger I/O logic directly.
"""

import json
import os
import queue
import tempfile
import unittest
from unittest import mock

import shard_run


def row(title, **fields):
    record = {'title': title, 'system': 'nes', 'status': 'ok'}
    record.update(fields)
    return record


class SelectTitlesTests(unittest.TestCase):
    def test_default_list_skips_excluded_dumps_and_other_systems(self):
        rows = [
            row('Mario'),
            row('Pirate Game (Unl)'),
            row('Beta Build (Beta)'),
            row('Dump [BIOS]'),
            row('PAL Game (Europe)'),
            row('Something', system='snes'),
        ]
        self.assertEqual(shard_run.select_titles(rows), ['Mario', 'PAL Game (Europe)'])

    def test_titles_file_overrides_ledger_and_preserves_order(self):
        rows = [row('Mario'), row('Zelda')]
        with tempfile.TemporaryDirectory() as tmp:
            path = os.path.join(tmp, 'titles.txt')
            with open(path, 'w') as handle:
                handle.write('Zelda\n\nMario\nZelda\n')
            self.assertEqual(
                shard_run.select_titles(rows, titles_file=path), ['Zelda', 'Mario'])

    def test_limit_truncates_work_list(self):
        rows = [row('A'), row('B'), row('C')]
        self.assertEqual(shard_run.select_titles(rows, limit=2), ['A', 'B'])
        self.assertEqual(shard_run.select_titles(rows, limit=0), [])

    def test_absent_row_is_not_finished(self):
        self.assertFalse(shard_run.is_finished(None, '2026-11-29'))


class ResumeTests(unittest.TestCase):
    def test_ok_on_or_after_since_is_skipped(self):
        known = {'A': row('A', tested='2026-11-29'),
                 'B': row('B', tested='2026-11-30')}
        self.assertEqual(
            shard_run.filter_resume(['A', 'B'], known, '2026-11-29'), ([], 2))

    def test_old_date_or_error_or_missing_row_is_rerun(self):
        known = {'Old': row('Old', tested='2026-11-28'),
                 'Bad': row('Bad', tested='2026-11-29', status='error')}
        todo, skipped = shard_run.filter_resume(
            ['Old', 'Bad', 'New'], known, '2026-11-29')
        self.assertEqual(todo, ['Old', 'Bad', 'New'])
        self.assertEqual(skipped, 0)

    def test_date_compare_is_inclusive_and_lexicographic(self):
        known = {'A': row('A', tested='2026-11-29')}
        self.assertEqual(shard_run.filter_resume(['A'], known, '2026-11-29'), ([], 1))
        self.assertEqual(shard_run.filter_resume(['A'], known, '2026-11-30'),
                         (['A'], 0))


class ChunkTests(unittest.TestCase):
    def test_chunks_respect_size(self):
        titles = [f'Title {index}' for index in range(7)]
        chunks = shard_run.chunk_titles(titles, 3)
        self.assertEqual([len(chunk) for chunk in chunks], [3, 3, 1])
        self.assertEqual([title for chunk in chunks for title in chunk], titles)

    def test_empty_list_has_no_chunks(self):
        self.assertEqual(shard_run.chunk_titles([], 25), [])

    def test_argv_cap_splits_before_byte_limit(self):
        titles = ['x' * 400 for _ in range(10)]
        chunks = shard_run.chunk_titles(titles, 25, max_argv_bytes=1000,
                                        overhead=500)
        self.assertGreater(len(chunks), 1)
        for chunk in chunks:
            spent = 500 + sum(len(title) + 1 for title in chunk)
            self.assertLessEqual(spent, 1000)

    def test_oversized_single_title_gets_its_own_chunk(self):
        titles = ['tiny', 'y' * 5000, 'also tiny']
        chunks = shard_run.chunk_titles(titles, 25, max_argv_bytes=1000,
                                        overhead=500)
        self.assertIn(['y' * 5000], chunks)

    def test_zero_chunk_size_is_rejected(self):
        with self.assertRaises(ValueError):
            shard_run.chunk_titles(['A'], 0)


class ErrorDetectionTests(unittest.TestCase):
    def test_error_line_marks_only_that_title(self):
        stdout = ('  99.000 steady  98.0 final   0.00 seq  shift +0 skip   0 '
                  'phase    n/a dy +0 dx +0 iqr 0  Foo 2\n'
                  'ERROR Foo 2 index sequences are incomplete\n')
        self.assertEqual(
            shard_run.failing_titles(stdout, ['Foo', 'Foo 2']), ['Foo 2'])

    def test_nonzero_exit_without_error_line_fails_whole_chunk(self):
        ok, failed = shard_run.chunk_outcome(1, '', ['A', 'B'])
        self.assertFalse(ok)
        self.assertEqual(failed, ['A', 'B'])

    def test_clean_run_is_ok(self):
        ok, failed = shard_run.chunk_outcome(0, ' 90.000 steady  A\n', ['A'])
        self.assertTrue(ok)
        self.assertEqual(failed, [])

    def test_nonzero_exit_with_error_line_reports_that_title(self):
        ok, failed = shard_run.chunk_outcome(
            1, 'ERROR B boom\n', ['A', 'B'])
        self.assertFalse(ok)
        self.assertEqual(failed, ['B'])


class MergeTests(unittest.TestCase):
    def test_merge_replaces_measured_keeps_skipped_and_preserves_order(self):
        baseline = [row('A', tested='2026-11-01'),
                    row('B', tested='2026-11-01'),
                    row('C', tested='2026-11-01')]
        measured = {'B': row('B', tested='2026-11-29', video_pct=95.0)}
        merged = shard_run.merge_rows(baseline, measured)
        self.assertEqual([entry['title'] for entry in merged], ['A', 'B', 'C'])
        self.assertEqual(merged[1], measured['B'])
        self.assertEqual(merged[0], baseline[0])
        self.assertEqual(merged[2], baseline[2])

    def test_merge_does_not_lose_rows_or_duplicate_titles(self):
        baseline = [row('A'), row('B')]
        measured = {'A': row('A'), 'New': row('New'), 'Zed': row('Zed')}
        merged = shard_run.merge_rows(baseline, measured)
        titles = [entry['title'] for entry in merged]
        self.assertEqual(titles, ['A', 'B', 'New', 'Zed'])
        self.assertEqual(len(titles), len(set(titles)))

    def test_overlay_fills_titles_from_an_earlier_run(self):
        baseline = [row('A', tested='2026-11-01'),
                    row('B', tested='2026-11-01')]
        overlay = [row('A', tested='2026-11-28', video_pct=90.0)]
        merged = shard_run.merge_rows(baseline, {'B': row('B', tested='2026-11-29')},
                                      overlay)
        self.assertEqual(merged[0], overlay[0])
        self.assertEqual(merged[1]['tested'], '2026-11-29')

    def test_measured_wins_over_overlay(self):
        baseline = [row('A', tested='2026-11-01')]
        overlay = [row('A', tested='2026-11-28', video_pct=80.0)]
        measured = {'A': row('A', tested='2026-11-29', video_pct=99.0)}
        merged = shard_run.merge_rows(baseline, measured, overlay)
        self.assertEqual(merged[0], measured['A'])


class CheckpointTests(unittest.TestCase):
    def setUp(self):
        self.baseline = [row('A', tested='2026-11-01'),
                         row('B', tested='2026-11-01'),
                         row('C', tested='2026-11-01')]
        self.overlay = [row('A', tested='2026-11-28', video_pct=80.0)]

    def test_partial_checkpoint_is_the_merge_and_reloads_as_overlay(self):
        measured = {'B': row('B', tested='2026-11-29', video_pct=95.0)}
        expected = shard_run.merge_rows(self.baseline, measured, self.overlay)
        with tempfile.TemporaryDirectory() as tmp:
            out = os.path.join(tmp, 'out.jsonl')
            progress = shard_run.Progress()
            progress.measured = dict(measured)
            shard_run.checkpoint(progress, self.baseline, self.overlay, out)
            written = shard_run.read_rows(out)
            self.assertEqual(written, expected)
            # A restart treats --out as an overlay: merging it again with no new
            # measurements must reproduce the same rows.
            self.assertEqual(
                shard_run.merge_rows(self.baseline, {}, written), expected)

    def test_failed_chunk_still_writes_the_checkpoint(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = os.path.join(tmp, 'root')
            os.makedirs(os.path.join(root, 'compatibility'))
            ledger = os.path.join(root, 'compatibility', 'accuracy-ares.jsonl')
            with open(ledger, 'w') as handle:
                for entry in self.baseline:
                    handle.write(json.dumps(entry) + '\n')
            out = os.path.join(tmp, 'out.jsonl')
            jobs = queue.Queue()
            jobs.put((0, ['A', 'B']))
            progress = shard_run.Progress()
            failure = mock.Mock(returncode=1, stdout='', stderr='boom')
            with mock.patch.object(shard_run, 'run_chunk', return_value=failure):
                shard_run.worker_loop(0, root, 'unused', jobs, progress, 0, 0.0,
                                      1, self.baseline, [], out)
            self.assertEqual(progress.failed, ['A', 'B'])
            self.assertTrue(os.path.exists(out))
            self.assertEqual(shard_run.read_rows(out), self.baseline)

    def test_growing_checkpoints_converge_without_duplication(self):
        with tempfile.TemporaryDirectory() as tmp:
            out = os.path.join(tmp, 'out.jsonl')
            progress = shard_run.Progress()
            progress.measured = {'B': row('B', tested='2026-11-29')}
            shard_run.checkpoint(progress, self.baseline, self.overlay, out)
            first = shard_run.read_rows(out)
            progress.measured['C'] = row('C', tested='2026-11-29')
            shard_run.checkpoint(progress, self.baseline, self.overlay, out)
            second = shard_run.read_rows(out)
            final = shard_run.merge_rows(self.baseline, progress.measured,
                                         self.overlay)
            self.assertEqual(second, final)
            self.assertEqual(len(first), len(second))
            titles = [entry['title'] for entry in second]
            self.assertEqual(len(titles), len(set(titles)))


class LedgerIoTests(unittest.TestCase):
    def test_write_then_read_roundtrips_order_and_fields(self):
        rows = [row('A', tested='2026-11-29', video_pct=99.5), row('B')]
        with tempfile.TemporaryDirectory() as tmp:
            path = os.path.join(tmp, 'out', 'ledger.jsonl')
            shard_run.write_rows(path, rows)
            self.assertEqual(shard_run.read_rows(path), rows)
            with open(path) as handle:
                self.assertNotIn('', handle.read().splitlines())

    def test_read_rows_skips_blank_lines(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = os.path.join(tmp, 'ledger.jsonl')
            with open(path, 'w') as handle:
                handle.write(json.dumps(row('A')) + '\n\n')
            self.assertEqual(shard_run.read_rows(path), [row('A')])


if __name__ == '__main__':
    unittest.main()
