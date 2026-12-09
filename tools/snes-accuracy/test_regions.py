"""Unit tests for the SNES release-region partition.

No ROMs and no emulator: the ledger is synthetic and the ROM directory holds
empty zip placeholders, so a checked-in test always runs.
"""

import ast
import io
import json
import os
import re
import tempfile
import unittest

import regions


class ReleaseRegionTests(unittest.TestCase):
    def test_single_region_tags(self):
        cases = {
            "Super Mario World (USA)": "USA",
            "Super Mario World (Japan) (Rev 1)": "Japan",
            "Super Mario World (Europe) (En,Fr,De)": "Europe",
            "16 BIT XMAS 2011 (World) (Aftermarket) (Unl)": "World",
            "Lothar Matthaeus Super Soccer (Germany)": "Germany",
            "MechWarrior (France)": "France",
            "Smurfs Travel the World, The (Europe) (En,Fr,De,Es)": "Europe",
            # Added 2026-12-09: Peru is in the DAT; Scandinavia and Latin
            # America are No-Intro tags the ledger has used.
            "Bananas de Pijamas (Peru) (En) (Pirate)": "Peru",
            "Soul Blazer (Scandinavia) (En)": "Scandinavia",
            "Super Copa (Latin America) (Es,Pt)": "Latin America",
        }
        for title, expected in cases.items():
            self.assertEqual(regions.release_region(title), expected, title)

    def test_multi_region_tag_uses_the_first_recognised_region(self):
        # The owner's 2026-12-09 counts put Earth Defense Force (USA, Europe)
        # in the USA set, so the first part wins.
        self.assertEqual(
            regions.release_region("Earth Defense Force (USA, Europe) (Switch Online)"),
            "USA",
        )
        self.assertEqual(
            regions.release_region("Mario Paint (Japan, USA) (En)"), "Japan"
        )

    def test_non_region_tags_are_skipped(self):
        self.assertEqual(
            regions.release_region("Sonic Blast Man II (USA) (Rev 1) (En)"), "USA"
        )
        self.assertEqual(
            regions.release_region("240p Test Suite (World) (v1.03) (NTSC)"), "World"
        )

    def test_unknown_without_a_region_tag(self):
        self.assertEqual(regions.release_region("No Tags Here"), "Unknown")
        self.assertEqual(regions.release_region(""), "Unknown")
        self.assertEqual(regions.release_region(None), "Unknown")


class VideoRegionTests(unittest.TestCase):
    def test_header_country_wins(self):
        # A Japan-tagged re-release whose header says Europe must be PAL; the
        # release tag is not a video-region source when the header is known.
        self.assertEqual(regions.video_region("Game (Japan)", "Europe"), "PAL")
        self.assertEqual(regions.video_region("Game (Europe)", "USA / Canada"), "NTSC")
        self.assertEqual(regions.video_region("Game (USA)", "Japan"), "NTSC")

    def test_missing_or_unknown_header_falls_back_to_the_title(self):
        self.assertEqual(regions.video_region("Game (Japan)"), "NTSC")
        self.assertEqual(regions.video_region("Game (USA)", ""), "NTSC")
        self.assertEqual(regions.video_region("Game (Europe)", "Unknown"), "PAL")
        self.assertEqual(regions.video_region("Game (Australia)", None), "PAL")
        self.assertEqual(regions.video_region("Game (World)"), "NTSC")
        # The new release tags: Scandinavia is PAL, Peru and Latin America NTSC.
        self.assertEqual(regions.video_region("Game (Scandinavia)"), "PAL")
        self.assertEqual(regions.video_region("Game (Peru)"), "NTSC")
        self.assertEqual(regions.video_region("Game (Latin America)"), "NTSC")

    def test_undecidable_returns_none(self):
        self.assertIsNone(regions.video_region("No Tags Here", "Unknown"))


class IgnoredPolicyTests(unittest.TestCase):
    def test_policy_tags_are_excluded(self):
        for title in (
            "Game (USA) (Beta)",
            "Game (USA) (Proto 1)",
            "Game (USA) (Demo) (1994-06-21)",
            "Game (USA) (Pirate)",
            "Game (World) (Aftermarket) (Unl)",
            "Game (USA) (Bios)",
            "[BIOS] Super NES CD-ROM - Boot ROM",
        ):
            self.assertTrue(regions.is_ignored({"title": title}), title)

    def test_ordinary_tags_are_not_excluded(self):
        for title in (
            "Game (USA)",
            "Game (Japan) (Rev 1)",
            "Game (USA) (En,Ja)",
            "Game (World) (Evercade)",
            "Game (USA) (Competition Cart)",
            "Game (USA) (Sample)",
        ):
            self.assertFalse(regions.is_ignored({"title": title}), title)

    def test_regex_is_identical_to_the_nes_policy(self):
        """The SNES policy must not drift from build_shortfall.py's IGNORED."""
        path = os.path.join(
            os.path.dirname(__file__), "..", "ares-nes-accuracy", "build_shortfall.py"
        )
        with open(path, encoding="utf-8") as source:
            tree = ast.parse(source.read(), filename=path)
        literal = None
        for node in ast.walk(tree):
            if not isinstance(node, ast.Assign):
                continue
            if not any(
                isinstance(target, ast.Name) and target.id == "IGNORED"
                for target in node.targets
            ):
                continue
            call = node.value
            self.assertIsInstance(call, ast.Call)
            self.assertEqual(getattr(call.func, "attr", None), "compile")
            literal = call.args[0].value
            flags = [
                keyword for keyword in call.keywords if keyword.arg == "flags"
            ]
            if flags:
                self.assertEqual(ast.unparse(flags[0].value), "re.I")
        self.assertIsNotNone(literal, "IGNORED not found in build_shortfall.py")
        self.assertEqual(regions.IGNORED.pattern, literal)
        self.assertTrue(regions.IGNORED.flags & re.I)


def _row(title, video_pct, sha=None, status="ok", **extra):
    row = {"title": title, "video_pct": video_pct, "status": status}
    if sha:
        row["sha256"] = sha
    row.update(extra)
    return row


class DedupeTests(unittest.TestCase):
    def test_lowest_score_represents_duplicate_content(self):
        rows = [
            _row("Game A (USA)", 100.0, sha="s1"),
            _row("Game B (USA)", 42.0, sha="s1"),
        ]
        kept = regions.dedupe_contents(rows)
        self.assertEqual(len(kept), 1)
        self.assertEqual(kept[0]["video_pct"], 42.0)

    def test_eligible_row_beats_an_ignored_duplicate(self):
        rows = [
            _row("Game (USA) (Beta)", 1.0, sha="s1"),
            _row("Game (USA)", 90.0, sha="s1"),
        ]
        kept = regions.dedupe_contents(rows)
        self.assertEqual([row["title"] for row in kept], ["Game (USA)"])

    def test_rows_without_a_sha_are_kept(self):
        kept = regions.dedupe_contents([_row("Game (USA)", 50.0)])
        self.assertEqual(len(kept), 1)


class PartitionAndReportTests(unittest.TestCase):
    def setUp(self):
        self.rows = [
            _row("Alpha (USA)", 50.0, sha="a"),
            _row("Beta (USA)", 90.0, sha="b"),
            _row("Gamma (USA) (Beta)", 10.0, sha="c"),
            _row("Delta (Japan)", 20.0, sha="d"),
            # Duplicate content of the Japan row: counted once.
            _row("Delta (Japan) (Rev 1)", 20.0, sha="d"),
            # Unscored and error rows are not below 100.
            _row("Epsilon (USA)", None, sha="e", status="ok"),
            _row("Zeta (USA)", None, sha="f", status="error"),
        ]

    def test_partition_counts_unique_contents(self):
        groups = regions.partition(self.rows)
        self.assertEqual(set(groups), {"Japan", "USA"})
        self.assertEqual(len(groups["USA"]["below"]), 3)
        self.assertEqual(len(groups["USA"]["eligible"]), 2)
        self.assertEqual(len(groups["USA"]["ignored"]), 1)
        self.assertEqual(len(groups["Japan"]["below"]), 1)
        self.assertEqual(
            [row["title"] for row in groups["Japan"]["below"]], ["Delta (Japan)"]
        )

    def test_report_prints_the_table_and_the_eligible_list(self):
        out = io.StringIO()
        regions.format_report(regions.partition(self.rows), stream=out)
        text = out.getvalue()
        self.assertIn("USA", text)
        self.assertIn("Alpha (USA)", text)
        self.assertNotIn("[ignored]  Alpha", text)
        self.assertIn("[ignored]  Gamma (USA) (Beta)", text)
        # Duplicate content is one row: the representative, not its re-release.
        self.assertIn("Delta (Japan)", text)
        self.assertNotIn("Delta (Japan) (Rev 1)", text)
        self.assertNotIn("Epsilon (USA)", text)

    def test_report_detail_can_select_one_region(self):
        out = io.StringIO()
        regions.format_report(
            regions.partition(self.rows), stream=out, detail_region="USA"
        )
        text = out.getvalue()
        self.assertIn("Alpha (USA)", text)
        self.assertNotIn("Delta (Japan)", text)

    def test_worklist_has_the_runner_shape_and_resolves_paths(self):
        with tempfile.TemporaryDirectory(dir=os.environ.get("TMPDIR") or None) as rom_dir:
            with open(os.path.join(rom_dir, "Alpha (USA).zip"), "wb") as handle:
                handle.write(b"")
            groups = regions.partition(self.rows)
            manifest = regions.worklist_rows(groups["USA"]["eligible"], rom_dir)
        self.assertEqual(len(manifest), 2)
        by_title = {row["title"]: row for row in manifest}
        self.assertEqual(by_title["Alpha (USA)"]["system"], "snes")
        self.assertEqual(by_title["Alpha (USA)"]["path"], os.path.join(rom_dir, "Alpha (USA).zip"))
        self.assertNotIn("path", by_title["Beta (USA)"])
        self.assertEqual(by_title["Beta (USA)"]["release_region"], "USA")

    def test_cli_writes_only_the_requested_region(self):
        with tempfile.TemporaryDirectory(dir=os.environ.get("TMPDIR") or None) as work:
            ledger = os.path.join(work, "ledger.jsonl")
            with open(ledger, "w", encoding="utf-8") as handle:
                for row in self.rows:
                    handle.write(json.dumps(row) + "\n")
            out = os.path.join(work, "usa.jsonl")
            code = regions.main(
                ["--ledger", ledger, "--region", "USA", "--write-worklist", out]
            )
            self.assertEqual(code, 0)
            with open(out, encoding="utf-8") as handle:
                written = [json.loads(line) for line in handle]
        self.assertEqual({row["title"] for row in written}, {"Alpha (USA)", "Beta (USA)"})

    def test_write_worklist_requires_a_region(self):
        with self.assertRaises(SystemExit):
            regions.main(["--write-worklist", "/var/tmp/unused.jsonl"])

    def test_new_regions_partition_out_of_unknown(self):
        rows = [
            _row("Peru Game (Peru) (Es)", 50.0, sha="p"),
            _row("Nordic Game (Scandinavia) (En)", 50.0, sha="s"),
            _row("LatAm Game (Latin America) (Es,Pt)", 50.0, sha="l"),
        ]
        groups = regions.partition(rows)
        self.assertEqual(set(groups), {"Peru", "Scandinavia", "Latin America"})
        self.assertEqual(len(groups["Peru"]["below"]), 1)


if __name__ == "__main__":
    unittest.main()