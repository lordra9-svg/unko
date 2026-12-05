"""Unit tests for the below-100 report's unique-content counting.

No ledger, ROMs, or ares are needed: every case exercises the sha256 collapse
directly with synthetic rows.
"""

import contextlib
import io
import unittest

import build_shortfall


def row(title, sha, video=90.0):
    return {'title': title, 'status': 'ok', 'metric': 'nes-index',
            'video_pct': video, 'sha256': sha}


class DedupeByContentTests(unittest.TestCase):
    def test_byte_identical_releases_count_once(self):
        rows = [row('Game (USA)', 'aa'), row('Game (Europe)', 'aa')]
        contents, collapsed, warnings = build_shortfall.dedupe_by_content(rows)
        self.assertEqual(len(contents), 1)
        self.assertEqual(collapsed, 1)
        self.assertEqual(warnings, [])

    def test_lowest_score_wins_so_a_failure_is_not_hidden(self):
        rows = [row('Game (USA)', 'aa', 100.0), row('Game (Europe)', 'aa', 80.0)]
        with contextlib.redirect_stderr(io.StringIO()):
            contents, _, _ = build_shortfall.dedupe_by_content(rows)
        self.assertEqual(len(contents), 1)
        self.assertEqual(build_shortfall.score(contents[0]), 80.0)
        self.assertEqual(contents[0]['title'], 'Game (Europe)')

    def test_disagreement_warns_naming_the_group(self):
        rows = [row('Game (USA)', 'deadbeef', 100.0),
                row('Game (Europe)', 'deadbeef', 80.0)]
        stderr = io.StringIO()
        with contextlib.redirect_stderr(stderr):
            contents, _, warnings = build_shortfall.dedupe_by_content(rows)
        message = stderr.getvalue()
        self.assertIn('deadbeef', message)
        self.assertIn('80', message)
        self.assertEqual(len(warnings), 1)
        self.assertEqual(len(contents), 1)
        self.assertEqual(build_shortfall.score(contents[0]), 80.0)

    def test_rows_without_sha_are_kept_individually(self):
        rows = [row('A', None), row('B', None), row('C', None)]
        contents, collapsed, _ = build_shortfall.dedupe_by_content(rows)
        self.assertEqual(len(contents), 3)
        self.assertEqual(collapsed, 0)

    def test_policy_eligible_row_is_preferred(self):
        # The beta-tagged duplicate must not represent the group when a
        # policy-eligible release of the same content exists.
        rows = [row('Game (USA) (Beta)', 'aa'), row('Game (USA)', 'aa')]
        contents, collapsed, _ = build_shortfall.dedupe_by_content(rows)
        self.assertEqual(len(contents), 1)
        self.assertEqual(collapsed, 1)
        self.assertEqual(contents[0]['title'], 'Game (USA)')


if __name__ == '__main__':
    unittest.main()
