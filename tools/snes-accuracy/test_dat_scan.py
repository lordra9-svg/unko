"""Unit tests for the SNES DAT scan.

No ROMs and no real DAT: the DAT text, archives and ledger are synthetic, so a
checked-in test always runs. The one test that reads the real DAT skips when
it is absent.
"""

import contextlib
import hashlib
import io
import json
import os
import tempfile
import unittest
import zipfile
import zlib

import dat_scan

# The DAT the 2026-12-09 scan used; pinned so a later run can tell it moved.
PINNED_DAT_SHA256 = "c46a41df05343c66c0a4d40cb13570ea9806a8539318667656fcbc835ae1c568"


def digest_block(name, data, region="USA", game=None):
    """A clrmamepro game block for ``data`` stored under ``name``."""
    game = game if game is not None else os.path.splitext(name)[0]
    return (
        "game (\n"
        f'\tname "{game}"\n'
        f'\tregion "{region}"\n'
        f"\trom ( name \"{name}\" size {len(data)} "
        f"crc {zlib.crc32(data) & 0xFFFFFFFF:08X} "
        f"md5 {hashlib.md5(data).hexdigest().upper()} "
        f"sha1 {hashlib.sha1(data).hexdigest().upper()} )\n"
        ")\n"
    )


def dat_text(blocks, version="2026.11.14"):
    return (
        "clrmamepro (\n"
        '\tname "Synthetic Set"\n'
        '\tdescription "Synthetic Set"\n'
        f'\tversion "{version}"\n'
        '\textensions "bin|sfc"\n'
        ")\n" + "".join(blocks)
    )


def write_zip(path, name, data):
    with zipfile.ZipFile(path, "w", zipfile.ZIP_STORED) as archive:
        archive.writestr(name, data)


class TokenizerTests(unittest.TestCase):
    def test_quoted_string_is_one_value_with_parens_and_spaces(self):
        tokens = dat_scan.tokenize('rom ( name "Foo (USA) (Rev 1).sfc" )')
        self.assertEqual(
            tokens,
            [
                ("word", "rom"),
                ("open", None),
                ("word", "name"),
                ("word", "Foo (USA) (Rev 1).sfc"),
                ("close", None),
            ],
        )

    def test_escaped_quote_and_backslash_are_unwrapped(self):
        tokens = dat_scan.tokenize(r'name "He said \"hi\" \\ bye"')
        self.assertEqual(tokens[1], ("word", 'He said "hi" \\ bye'))

    def test_unclosed_quote_is_an_error(self):
        with self.assertRaises(dat_scan.DatError):
            dat_scan.tokenize('name "unterminated')


class ParseTests(unittest.TestCase):
    def test_header_and_entry_fields(self):
        data = b"hello"
        header, entries = dat_scan.parse_dat(dat_text([digest_block("Foo (USA).sfc", data)]))
        self.assertEqual(header["version"], "2026.11.14")
        self.assertEqual(header["extensions"], "bin|sfc")
        self.assertEqual(len(entries), 1)
        entry = entries[0]
        self.assertEqual(entry.name, "Foo (USA).sfc")
        self.assertEqual(entry.stem, "Foo (USA)")
        self.assertEqual(entry.size, 5)
        self.assertEqual(entry.crc32, format(zlib.crc32(data) & 0xFFFFFFFF, "08x"))
        self.assertEqual(entry.md5, hashlib.md5(data).hexdigest())
        self.assertEqual(entry.sha1, hashlib.sha1(data).hexdigest())
        self.assertEqual(entry.region, "USA")
        self.assertEqual(entry.tag_region, "USA")

    def test_hex_numbers_are_accepted(self):
        self.assertEqual(dat_scan._number("0x10", "size"), 16)
        self.assertEqual(dat_scan._number("16", "size"), 16)

    def test_bad_crc_is_rejected(self):
        block = digest_block("Foo (USA).sfc", b"x").replace(
            f"crc {zlib.crc32(b'x') & 0xFFFFFFFF:08X}", "crc XYZ"
        )
        with self.assertRaises(dat_scan.DatError):
            dat_scan.parse_dat(dat_text([block]))

    def test_missing_sha1_is_rejected(self):
        block = digest_block("Foo (USA).sfc", b"x")
        block = block.replace(f" sha1 {hashlib.sha1(b'x').hexdigest().upper()} )", " )")
        with self.assertRaises(dat_scan.DatError):
            dat_scan.parse_dat(dat_text([block]))

    def test_unterminated_block_is_rejected(self):
        with self.assertRaises(dat_scan.DatError):
            dat_scan.parse_dat("game ( name \"Foo (USA)\" region \"USA\"")

    def test_no_games_is_rejected(self):
        with self.assertRaises(dat_scan.DatError):
            dat_scan.parse_dat(dat_text([]))

    def test_game_name_may_repeat_without_merging_entries(self):
        # The real DAT names two different dumps with one game name; the ROM
        # name is the per-file identity.
        blocks = [
            digest_block("Alt A (World).sfc", b"a", game="Same Game (World)"),
            digest_block("Alt B (World).sfc", b"b", game="Same Game (World)"),
        ]
        _, entries = dat_scan.parse_dat(dat_text(blocks))
        self.assertEqual(
            [entry.name for entry in entries],
            ["Alt A (World).sfc", "Alt B (World).sfc"],
        )

    @unittest.skipUnless(
        os.path.exists(dat_scan.DEFAULT_DAT), "real No-Intro DAT not present"
    )
    def test_real_dat_parses(self):
        # Structural check for any DAT at the path; the pinned 2026.11.14 file
        # is checked exactly, and a different version skips rather than fails.
        header, entries, sha256, size = dat_scan.read_dat(dat_scan.DEFAULT_DAT)
        self.assertGreater(len(entries), 1000)
        self.assertEqual(len({entry.sha1 for entry in entries}), len(entries))
        self.assertEqual(len(sha256), 64)
        self.assertGreater(size, 0)
        if sha256 != PINNED_DAT_SHA256:
            self.skipTest(f"local DAT {sha256} is not the pinned 2026.11.14")
        self.assertEqual(header["version"], "2026.11.14")
        self.assertEqual(len(entries), 3746)


class ZipTests(unittest.TestCase):
    def test_analyse_zip_hashes_the_member_not_the_archive(self):
        data = b"not a real rom"
        with tempfile.TemporaryDirectory() as work:
            path = os.path.join(work, "Foo (USA).zip")
            write_zip(path, "Foo (USA).sfc", data)
            record = dat_scan.analyse_zip(path)
        self.assertEqual(record["zip"], "Foo (USA).zip")
        self.assertEqual(record["member"], "Foo (USA).sfc")
        self.assertEqual(record["size"], len(data))
        self.assertEqual(record["crc32"], format(zlib.crc32(data) & 0xFFFFFFFF, "08x"))
        self.assertEqual(record["md5"], hashlib.md5(data).hexdigest())
        self.assertEqual(record["sha1"], hashlib.sha1(data).hexdigest())
        self.assertEqual(record["sha256"], hashlib.sha256(data).hexdigest())

    def test_multi_member_archive_is_refused(self):
        with tempfile.TemporaryDirectory() as work:
            path = os.path.join(work, "Multi.zip")
            with zipfile.ZipFile(path, "w") as archive:
                archive.writestr("a.sfc", b"a")
                archive.writestr("b.sfc", b"b")
            with self.assertRaises(dat_scan.ZipSetError):
                dat_scan.analyse_zip(path)

    def test_shards_partition_the_set_exactly_once(self):
        paths = [f"/set/{i:03d}.zip" for i in range(10)]
        merged = []
        for index in range(3):
            merged.extend(dat_scan.shard_of(paths, index, 3))
        self.assertEqual(sorted(merged), paths)
        self.assertEqual(len(merged), len(set(merged)))

    def test_shard_bounds_are_checked(self):
        with self.assertRaises(ValueError):
            dat_scan.shard_of([], 3, 3)
        with self.assertRaises(ValueError):
            dat_scan.shard_of([], 0, 0)


class ClassifyTests(unittest.TestCase):
    def setUp(self):
        self.data = b"rom bytes"
        self.other = b"other rom"
        _, entries = dat_scan.parse_dat(
            dat_text(
                [
                    digest_block("Foo (USA).sfc", self.data),
                    digest_block("Bar (Japan).sfc", self.other),
                ]
            )
        )
        self.index = dat_scan.DatIndex(entries)

    def test_exact(self):
        result = self.index.classify("Foo (USA)", hashlib.sha1(self.data).hexdigest())
        self.assertEqual(result["status"], "exact")
        self.assertEqual(result["dat"].name, "Foo (USA).sfc")

    def test_renamed_by_hash(self):
        result = self.index.classify("Foo (Japan)", hashlib.sha1(self.data).hexdigest())
        self.assertEqual(result["status"], "renamed")
        self.assertEqual(result["dat"].stem, "Foo (USA)")
        self.assertFalse(result["case_only"])

    def test_case_only_rename_is_flagged(self):
        result = self.index.classify("foo (usa)", hashlib.sha1(self.data).hexdigest())
        self.assertEqual(result["status"], "renamed")
        self.assertTrue(result["case_only"])

    def test_unknown_hash_is_not_in_dat(self):
        result = self.index.classify("Foo (USA)", "0" * 40)
        self.assertEqual(result["status"], "not_in_dat")

    def test_upper_case_hash_still_matches(self):
        result = self.index.classify(
            "Foo (USA)", hashlib.sha1(self.data).hexdigest().upper()
        )
        self.assertEqual(result["status"], "exact")


class SummaryTests(unittest.TestCase):
    def records_for(self, *pairs):
        return [
            {"zip": name + ".zip", "sha1": sha1, "sha256": sha1 + "0"}
            for name, sha1 in pairs
        ]

    def test_counts_and_missing_dat_entries(self):
        data = b"a"
        _, entries = dat_scan.parse_dat(
            dat_text(
                [
                    digest_block("Foo (USA).sfc", data),
                    digest_block("Gone (Europe).sfc", b"never local"),
                ]
            )
        )
        index = dat_scan.DatIndex(entries)
        records = self.records_for(
            ("Foo (USA)", hashlib.sha1(data).hexdigest()),
            ("Bar (Japan)", hashlib.sha1(data).hexdigest()),
            ("Homebrew (World)", "f" * 40),
        )
        _, summary, missing = dat_scan.classify_records(records, index)
        self.assertEqual(summary.exact, 1)
        self.assertEqual(summary.renamed, 1)
        self.assertEqual(summary.not_in_dat, 1)
        self.assertEqual(summary.total, 3)
        self.assertEqual([entry.stem for entry in missing], ["Gone (Europe)"])

    def test_case_only_is_counted_within_renamed(self):
        data = b"a"
        _, entries = dat_scan.parse_dat(dat_text([digest_block("Foo (USA).sfc", data)]))
        index = dat_scan.DatIndex(entries)
        records = self.records_for(("foo (usa)", hashlib.sha1(data).hexdigest()))
        _, summary, _ = dat_scan.classify_records(records, index)
        self.assertEqual(summary.renamed, 1)
        self.assertEqual(summary.renamed_case_only, 1)

    def test_not_in_dat_tag_classes_do_not_guess(self):
        records = [
            {"zip": "A (World) (Aftermarket) (Unl).zip", "status": "not_in_dat"},
            {"zip": "B (USA) (Beta).zip", "status": "not_in_dat"},
            {"zip": "C (Japan).zip", "status": "not_in_dat"},
            {"zip": "D (USA).zip", "status": "exact"},
        ]
        counts = dat_scan.not_in_dat_tag_classes(records)
        self.assertEqual(counts["Aftermarket, Unl"], 1)
        self.assertEqual(counts["Beta"], 1)
        self.assertEqual(counts["(no marker tag)"], 1)


class CrossCheckTests(unittest.TestCase):
    def setUp(self):
        self.sha_ok = "a" * 64
        self.records = [
            {"zip": "Foo (USA).zip", "sha256": self.sha_ok},
            {"zip": "Foo (Europe).zip", "sha256": "b" * 64},
        ]

    def test_matching_row_passes(self):
        result = dat_scan.cross_check(
            [{"title": "Foo (USA)", "sha256": self.sha_ok}], self.records
        )
        self.assertEqual(result["no_sha"], [])
        self.assertEqual(result["unknown_sha"], [])
        self.assertEqual(result["title_mismatch"], [])
        self.assertEqual(result["unique_sha256"], 1)

    def test_unknown_sha_is_reported(self):
        result = dat_scan.cross_check(
            [{"title": "Foo (USA)", "sha256": "c" * 64}], self.records
        )
        self.assertEqual(len(result["unknown_sha"]), 1)
        self.assertEqual(result["unknown_sha"][0]["title"], "Foo (USA)")

    def test_row_without_a_sha_is_reported_separately(self):
        # The enhancement-chip rows carry no SHA-256; they are a different
        # failure from a SHA-256 that is not in the set.
        result = dat_scan.cross_check([{"title": "DSP1 (World)"}], self.records)
        self.assertEqual(len(result["no_sha"]), 1)
        self.assertEqual(result["unknown_sha"], [])

    def test_title_mismatch_is_reported(self):
        result = dat_scan.cross_check(
            [{"title": "Foo (Japan)", "sha256": self.sha_ok}], self.records
        )
        self.assertEqual(len(result["title_mismatch"]), 1)
        self.assertEqual(result["title_mismatch"][0]["zips"], ["Foo (USA)"])

    def test_duplicate_content_matches_when_any_archive_has_the_title(self):
        records = [
            {"zip": "Foo (USA).zip", "sha256": "d" * 64},
            {"zip": "Foo (USA) (Rev 1).zip", "sha256": "d" * 64},
        ]
        result = dat_scan.cross_check(
            [{"title": "Foo (USA) (Rev 1)", "sha256": "d" * 64}], records
        )
        self.assertEqual(result["title_mismatch"], [])


class RegionImplicationTests(unittest.TestCase):
    def test_renamed_archive_reports_old_and_true_region(self):
        data = b"mislabelled"
        _, entries = dat_scan.parse_dat(dat_text([digest_block("Game (USA).sfc", data)]))
        index = dat_scan.DatIndex(entries)
        records = [
            {
                "zip": "Game (Japan).zip",
                "sha1": hashlib.sha1(data).hexdigest(),
                "sha256": hashlib.sha256(data).hexdigest(),
            }
        ]
        findings = dat_scan.ledger_region_disagreements(
            [{"title": "Game (Japan)", "sha256": hashlib.sha256(data).hexdigest()}],
            records,
            index,
        )
        self.assertEqual(len(findings), 1)
        self.assertEqual(findings[0]["region_before"], "Japan")
        self.assertEqual(findings[0]["region_after"], "USA")

    def test_case_only_rename_is_not_a_region_finding(self):
        data = b"case"
        _, entries = dat_scan.parse_dat(dat_text([digest_block("Game (USA).sfc", data)]))
        index = dat_scan.DatIndex(entries)
        records = [
            {
                "zip": "game (usa).zip",
                "sha1": hashlib.sha1(data).hexdigest(),
                "sha256": hashlib.sha256(data).hexdigest(),
            }
        ]
        findings = dat_scan.ledger_region_disagreements(
            [{"title": "game (usa)", "sha256": hashlib.sha256(data).hexdigest()}],
            records,
            index,
        )
        self.assertEqual(findings, [])


class EndToEndTests(unittest.TestCase):
    def build(self, work):
        roms = {
            "Foo (USA).zip": ("Foo (USA).sfc", b"foo"),
            "Bar (Japan).zip": ("Bar (USA).sfc", b"bar"),
            "Baz (World).zip": ("Baz (World).sfc", b"baz"),
        }
        set_dir = os.path.join(work, "set")
        os.makedirs(set_dir)
        blocks = [
            digest_block("Foo (USA).sfc", b"foo"),
            digest_block("Bar (USA).sfc", b"bar"),
            digest_block("Gone (Europe).sfc", b"gone"),
        ]
        dat_path = os.path.join(work, "set.dat")
        with open(dat_path, "w", encoding="utf-8") as handle:
            handle.write(dat_text(blocks))
        ledger_path = os.path.join(work, "ledger.jsonl")
        rows = [
            {"title": "Foo (USA)", "sha256": hashlib.sha256(b"foo").hexdigest()},
            {"title": "Bar (Japan)", "sha256": hashlib.sha256(b"bar").hexdigest()},
            {"title": "Baz (USA)", "sha256": hashlib.sha256(b"baz").hexdigest()},
            {"title": "Ghost (USA)", "sha256": "e" * 64},
        ]
        with open(ledger_path, "w", encoding="utf-8") as handle:
            for row in rows:
                handle.write(json.dumps(row) + "\n")
        for filename, (member, data) in roms.items():
            write_zip(os.path.join(set_dir, filename), member, data)
        return set_dir, dat_path, ledger_path

    def test_scan_shards_merge_into_one_report(self):
        with tempfile.TemporaryDirectory() as work:
            set_dir, dat_path, ledger_path = self.build(work)
            shards = []
            for index in range(2):
                out = os.path.join(work, f"scan-{index}.json")
                with contextlib.redirect_stdout(io.StringIO()):
                    code = dat_scan.main(
                        [
                            "scan",
                            "--dat",
                            dat_path,
                            "--set",
                            set_dir,
                            "--out",
                            out,
                            "--shard",
                            f"{index}/2",
                        ]
                    )
                self.assertEqual(code, 0)
                shards.append(out)
            json_out = os.path.join(work, "report.json")
            with contextlib.redirect_stdout(io.StringIO()):
                code = dat_scan.main(
                    [
                        "report",
                        "--dat",
                        dat_path,
                        "--results",
                        *shards,
                        "--ledger",
                        ledger_path,
                        "--json-out",
                        json_out,
                    ]
                )
            self.assertEqual(code, 0)
            with open(json_out, encoding="utf-8") as handle:
                report = json.load(handle)
        self.assertEqual(report["summary"]["total"], 3)
        self.assertEqual(report["summary"]["exact"], 1)
        self.assertEqual(report["summary"]["renamed"], 1)
        self.assertEqual(report["summary"]["not_in_dat"], 1)
        self.assertEqual(len(report["archives"]), 3)
        self.assertEqual(
            [entry["name"] for entry in report["missing_from_local"]],
            ["Gone (Europe)"],
        )
        self.assertEqual(report["ledger"]["rows"], 4)
        self.assertEqual(report["ledger"]["no_sha"], [])
        self.assertEqual(len(report["ledger"]["unknown_sha"]), 1)
        self.assertEqual(len(report["ledger"]["title_mismatch"]), 1)
        self.assertEqual(len(report["ledger_region_disagreements"]), 1)
        self.assertEqual(report["ledger_region_disagreements"][0]["region_before"], "Japan")
        self.assertEqual(report["ledger_region_disagreements"][0]["region_after"], "USA")

    def test_report_refuses_results_from_another_dat(self):
        with tempfile.TemporaryDirectory() as work:
            set_dir, dat_path, ledger_path = self.build(work)
            out = os.path.join(work, "scan.json")
            with contextlib.redirect_stdout(io.StringIO()):
                dat_scan.main(
                    ["scan", "--dat", dat_path, "--set", set_dir, "--out", out]
                )
            with open(out, encoding="utf-8") as handle:
                payload = json.load(handle)
            payload["dat"]["sha256"] = "0" * 64
            with open(out, "w", encoding="utf-8") as handle:
                json.dump(payload, handle)
            with self.assertRaises(SystemExit):
                with contextlib.redirect_stdout(io.StringIO()):
                    dat_scan.main(
                        ["report", "--dat", dat_path, "--results", out, "--ledger", ledger_path]
                    )

    def test_duplicate_archive_across_shards_is_refused(self):
        with tempfile.TemporaryDirectory() as work:
            set_dir, dat_path, _ = self.build(work)
            out = os.path.join(work, "scan.json")
            with contextlib.redirect_stdout(io.StringIO()):
                dat_scan.main(["scan", "--dat", dat_path, "--set", set_dir, "--out", out])
            with self.assertRaises(SystemExit):
                with contextlib.redirect_stdout(io.StringIO()):
                    dat_scan.main(["report", "--dat", dat_path, "--results", out, out])


if __name__ == "__main__":
    unittest.main()