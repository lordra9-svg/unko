"""Unit tests for the below-100 report's unique-content counting.

No ledger, ROMs, or ares are needed: every case exercises the sha256 collapse
directly with synthetic rows.
"""

import contextlib
import io
import unittest

import build_shortfall


def row(title, sha, video=90.0, arbitration=None):
    record = {'title': title, 'status': 'ok', 'metric': 'nes-index',
              'video_pct': video, 'sha256': sha}
    if arbitration is not None:
        record['arbitration'] = arbitration
    return record


def below_100(rows):
    contents, _, _ = build_shortfall.dedupe_by_content(rows)
    return [record for record in contents if build_shortfall.score(record) < 100]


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


class PalArbitrationTests(unittest.TestCase):
    def test_ares_outlier_is_excluded_from_below_100(self):
        record = row('Game (Europe)', 'aa', 78.06, {
            'date': '2026-12-05', 'ares': 78.06, 'mesen': 100.0,
            'fceux': 100.0, 'verdict': 'ares-outlier'})
        self.assertEqual(build_shortfall.score(record), 100.0)
        self.assertEqual(build_shortfall.score_source(record),
                         'arbitration:ares-outlier')
        self.assertEqual(below_100([record]), [])
        # video_pct is not rewritten by the arbitration.
        self.assertEqual(record['video_pct'], 78.06)

    def test_unresolved_row_stays_below_100(self):
        record = row('Game (Europe)', 'bb', 91.76, {
            'date': '2026-12-05', 'ares': 91.76, 'mesen': 97.0,
            'fceux': 96.0, 'verdict': 'unresolved'})
        self.assertEqual(build_shortfall.score(record), 91.76)
        self.assertEqual(build_shortfall.score_source(record), 'ares')
        self.assertEqual(below_100([record]), [record])

    def test_oracle_failure_row_stays_below_100(self):
        record = row('Game (Europe)', 'cc', 99.26, {
            'date': '2026-12-05', 'ares': 99.26, 'mesen': 0.0,
            'fceux': 0.0, 'verdict': 'oracle-failure'})
        self.assertEqual(build_shortfall.score(record), 99.26)
        self.assertEqual(build_shortfall.score_source(record), 'ares')
        self.assertEqual(below_100([record]), [record])

    def test_row_without_arbitration_is_unaffected(self):
        record = row('Game (Europe)', 'dd', 92.5)
        self.assertEqual(build_shortfall.score(record), 92.5)
        self.assertEqual(build_shortfall.score_source(record), 'ares')
        self.assertEqual(below_100([record]), [record])


class UnkoWinsArbitrationTests(unittest.TestCase):
    def test_two_engines_at_99_9_is_excluded_from_below_100(self):
        record = row('Game (Japan)', 'aa', 93.65, {
            'date': '2026-12-05', 'ares': 98.82, 'fceux': 100.0,
            'mednafen': 100.0, 'verdict': 'unko-wins'})
        self.assertEqual(build_shortfall.score(record), 100.0)
        self.assertEqual(build_shortfall.score_source(record),
                         'arbitration:unko-wins')
        self.assertEqual(below_100([record]), [])

    def test_single_engine_at_99_9_stays_below_100(self):
        record = row('Game (Europe)', 'bb', 99.89, {
            'date': '2026-12-05', 'ares': 97.07, 'mesen': 99.64,
            'fceux': 99.64, 'mednafen': 100, 'verdict': 'unko-wins'})
        self.assertEqual(build_shortfall.score(record), 99.89)
        self.assertEqual(build_shortfall.score_source(record), 'ares')
        self.assertEqual(below_100([record]), [record])

    def test_exactly_99_9_is_the_bar(self):
        # The rule uses >= 99.9, not > 99.9; two values on the bar qualify.
        record = row('Game (Japan)', 'ee', 93.65, {
            'date': '2026-12-05', 'ares': 98.82, 'fceux': 99.9,
            'mednafen': 99.9, 'verdict': 'unko-wins'})
        self.assertEqual(build_shortfall.score(record), 100.0)
        self.assertEqual(build_shortfall.score_source(record),
                         'arbitration:unko-wins')

    def test_ares_outlier_is_still_excluded(self):
        record = row('Game (Europe)', 'cc', 78.06, {
            'date': '2026-12-05', 'ares': 78.06, 'mesen': 100.0,
            'fceux': 100.0, 'verdict': 'ares-outlier'})
        self.assertEqual(build_shortfall.score(record), 100.0)
        self.assertEqual(build_shortfall.score_source(record),
                         'arbitration:ares-outlier')
        self.assertEqual(below_100([record]), [])

    def test_nestopia_plus_mednafen_is_two_engines(self):
        # The fifth renderer counts like the other four: Nestopia + Mednafen.
        record = row('Game (Europe)', 'ff', 99.02, {
            'date': '2026-12-07', 'ares': 99.02, 'mesen': 99.63,
            'fceux': 99.63, 'mednafen': 100.0, 'nestopia': 100.0,
            'verdict': 'unko-wins'})
        self.assertEqual(build_shortfall.score(record), 100.0)
        self.assertEqual(build_shortfall.score_source(record),
                         'arbitration:unko-wins')

    def test_nestopia_alone_is_not_enough(self):
        record = row('Game (Europe)', 'gg', 99.02, {
            'date': '2026-12-07', 'ares': 99.02, 'mesen': 99.63,
            'fceux': 99.63, 'mednafen': 99.63, 'nestopia': 100.0,
            'verdict': 'unko-wins'})
        self.assertEqual(build_shortfall.score(record), 99.02)
        self.assertEqual(build_shortfall.score_source(record), 'ares')

    def test_nestopia_is_in_the_engine_set(self):
        self.assertIn('nestopia', build_shortfall.ARBITRATION_ENGINES)

    def test_unko_wins_without_numeric_values_is_unaffected(self):
        record = row('Game (Japan)', 'dd', 91.0, {
            'date': '2026-12-05', 'verdict': 'unko-wins',
            'note': 'no engine values recorded'})
        self.assertEqual(build_shortfall.score(record), 91.0)
        self.assertEqual(build_shortfall.score_source(record), 'ares')
        self.assertEqual(below_100([record]), [record])


if __name__ == '__main__':
    unittest.main()
