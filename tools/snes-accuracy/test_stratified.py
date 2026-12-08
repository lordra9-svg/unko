"""Unit tests for the stratified SNES re-measurement selection and scoring.

No ROMs and no emulator: the ledger rows are synthetic.
"""

import unittest

import stratified


def row(title, video, region="NTSC", sha=None, status="ok", path=None):
    return {
        "system": "snes",
        "title": title,
        "region": region,
        "video_pct": video,
        "status": status,
        "sha256": sha if sha is not None else ("sha-" + title),
        "path": path if path is not None else ("/roms/" + title + ".zip"),
    }


class BandTests(unittest.TestCase):
    def test_band_boundaries(self):
        self.assertIsNone(stratified.band_of(None))
        self.assertIsNone(stratified.band_of("100"))
        self.assertEqual(stratified.band_of(0), "zero")
        self.assertEqual(stratified.band_of(0.001), "0-50")
        self.assertEqual(stratified.band_of(49.999), "0-50")
        self.assertEqual(stratified.band_of(50), "50-90")
        self.assertEqual(stratified.band_of(89.999), "50-90")
        self.assertEqual(stratified.band_of(90), "90-99")
        self.assertEqual(stratified.band_of(98.999), "90-99")
        self.assertEqual(stratified.band_of(99), "99-100")
        self.assertEqual(stratified.band_of(99.999), "99-100")
        self.assertEqual(stratified.band_of(100), "100")


class PopulationTests(unittest.TestCase):
    def test_keeps_only_ok_below_100(self):
        rows = [
            row("a", 99.5),
            row("b", 100.0),
            row("c", 0.0),
            row("d", None),
            row("e", 42.0, status="error"),
        ]
        kept = stratified.population(rows)
        self.assertEqual({r["title"] for r in kept}, {"a", "c"})

    def test_dedupes_by_sha_keeping_smallest_path(self):
        rows = [
            row("z-title", 10.0, sha="dup", path="/roms/z.zip"),
            row("a-title", 10.0, sha="dup", path="/roms/a.zip"),
            row("unique", 20.0, sha="other", path="/roms/u.zip"),
        ]
        kept = stratified.population(rows)
        self.assertEqual(len(kept), 2)
        chosen = [r for r in kept if r["sha256"] == "dup"][0]
        self.assertEqual(chosen["title"], "a-title")

    def test_dedupe_is_stable_across_input_order(self):
        rows = [
            row("z-title", 10.0, sha="dup", path="/roms/z.zip"),
            row("a-title", 10.0, sha="dup", path="/roms/a.zip"),
        ]
        forward = stratified.population(rows)
        backward = stratified.population(list(reversed(rows)))
        self.assertEqual([r["title"] for r in forward], [r["title"] for r in backward])

    def test_rows_without_sha_stay(self):
        rows = [{"title": "nosha", "video_pct": 5.0, "status": "ok", "path": "/roms/x"}]
        self.assertEqual(len(stratified.population(rows)), 1)

    def test_pathed_row_wins_over_pathless_duplicate(self):
        rows = [
            {"title": "pathless", "video_pct": 10.0, "status": "ok", "sha256": "dup"},
            row("pathed", 10.0, sha="dup", path="/roms/p.zip"),
        ]
        kept = stratified.population(rows)
        self.assertEqual(len(kept), 1)
        self.assertEqual(kept[0]["title"], "pathed")


class ResolvePathTests(unittest.TestCase):
    def test_keeps_existing_path(self):
        rows = [row("a", 10.0, path="/explicit/a.zip")]
        resolved, missing = stratified.resolve_paths(rows, "/roms")
        self.assertEqual(resolved[0]["path"], "/explicit/a.zip")
        self.assertEqual(missing, [])

    def test_fills_path_from_title_when_present(self):
        import os
        import tempfile

        with tempfile.TemporaryDirectory() as directory:
            open(os.path.join(directory, "game.zip"), "wb").close()
            rows = [{"title": "game", "video_pct": 10.0, "status": "ok"}]
            resolved, missing = stratified.resolve_paths(rows, directory)
            self.assertEqual(resolved[0]["path"], os.path.join(directory, "game.zip"))
            self.assertEqual(missing, [])

    def test_reports_a_missing_rom(self):
        rows = [{"title": "absent", "video_pct": 10.0, "status": "ok"}]
        resolved, missing = stratified.resolve_paths(rows, "/nonexistent-rom-dir")
        self.assertNotIn("path", resolved[0])
        self.assertEqual(missing, ["absent"])


class AllocateTests(unittest.TestCase):
    def test_never_exceeds_available(self):
        self.assertEqual(stratified.allocate(12, {"NTSC": 3, "PAL": 0}), {"NTSC": 3})

    def test_splits_proportionally_with_at_least_one(self):
        alloc = stratified.allocate(12, {"NTSC": 189, "PAL": 26})
        self.assertEqual(sum(alloc.values()), 12)
        self.assertGreaterEqual(alloc["PAL"], 1)
        self.assertGreater(alloc["NTSC"], alloc["PAL"])

    def test_single_region_gets_everything(self):
        self.assertEqual(stratified.allocate(12, {"NTSC": 200}), {"NTSC": 12})

    def test_no_population(self):
        self.assertEqual(stratified.allocate(12, {"NTSC": 0, "PAL": 0}), {})

    def test_deterministic(self):
        counts = {"NTSC": 100, "PAL": 20}
        self.assertEqual(stratified.allocate(12, counts), stratified.allocate(12, counts))


def synthetic_population():
    rows = []
    bands = {"zero": 0.0, "0-50": 20.0, "50-90": 70.0, "90-99": 95.0, "99-100": 99.5}
    for band, value in bands.items():
        for i in range(30):
            region = "PAL" if i % 5 == 0 else "NTSC"
            rows.append(row(f"{band}-{i}", value, region=region, sha=f"{band}-{i}"))
    return rows


class StratifiedSampleTests(unittest.TestCase):
    def test_caps_each_band_and_spreads_regions(self):
        sample = stratified.stratified_sample(synthetic_population(), per_band=12)
        self.assertEqual(len(sample), 60)
        by_band = {}
        for entry in sample:
            by_band.setdefault(stratified.band_of(entry["video_pct"]), []).append(entry)
        self.assertEqual(set(by_band), set(stratified.BANDS))
        for band_rows in by_band.values():
            self.assertLessEqual(len(band_rows), 12)
            self.assertEqual(
                {stratified.region_of(entry) for entry in band_rows}, {"NTSC", "PAL"}
            )

    def test_deterministic_for_seed(self):
        first = stratified.stratified_sample(synthetic_population(), seed=7)
        second = stratified.stratified_sample(synthetic_population(), seed=7)
        self.assertEqual([r["sha256"] for r in first], [r["sha256"] for r in second])

    def test_seed_changes_selection(self):
        first = stratified.stratified_sample(synthetic_population(), seed=7)
        second = stratified.stratified_sample(synthetic_population(), seed=8)
        self.assertNotEqual([r["sha256"] for r in first], [r["sha256"] for r in second])

    def test_never_exceeds_available(self):
        rows = [row(f"t{i}", 20.0, sha=f"s{i}") for i in range(3)]
        self.assertEqual(len(stratified.stratified_sample(rows, per_band=12)), 3)


class ShardTests(unittest.TestCase):
    def test_partitions_every_row_once(self):
        rows = [row(f"t{i}", 20.0, sha=f"s{i}") for i in range(11)]
        shards = stratified.shard(rows, 4)
        self.assertEqual(len(shards), 4)
        flat = [r["sha256"] for bucket in shards for r in bucket]
        self.assertEqual(sorted(flat), sorted(r["sha256"] for r in rows))
        sizes = [len(bucket) for bucket in shards]
        self.assertLessEqual(max(sizes) - min(sizes), 1)

    def test_empty_sample(self):
        self.assertEqual(stratified.shard([], 4), [])


class ClassifyTests(unittest.TestCase):
    def test_recovered_on_content(self):
        cls, best = stratified.classify_results(
            [{"status": "ok", "video_pct": 100.0, "uniform": "no"}]
        )
        self.assertEqual((cls, best), ("recovered", 100.0))

    def test_uniform_equal_is_not_a_content_recovery(self):
        cls, best = stratified.classify_results(
            [{"status": "ok", "video_pct": 100.0, "uniform": "equal"}]
        )
        self.assertEqual((cls, best), ("uniform_equal", None))

    def test_differing_blank_is_excluded(self):
        cls, best = stratified.classify_results(
            [{"status": "ok", "video_pct": None, "uniform": "excluded"}]
        )
        self.assertEqual((cls, best), ("uniform_differing", None))

    def test_low_score_is_real(self):
        cls, best = stratified.classify_results(
            [{"status": "ok", "video_pct": 63.785, "uniform": "no"}]
        )
        self.assertEqual((cls, best), ("real", 63.785))

    def test_mixed_blank_is_real(self):
        cls, best = stratified.classify_results(
            [{"status": "ok", "video_pct": 1.376, "uniform": "mixed"}]
        )
        self.assertEqual((cls, best), ("real", 1.376))

    def test_error_wins_only_when_nothing_succeeded(self):
        self.assertEqual(
            stratified.classify_results([{"status": "error"}]),
            ("error", None),
        )

    def test_one_error_does_not_hide_a_real_result(self):
        cls, best = stratified.classify_results(
            [
                {"status": "error"},
                {"status": "ok", "video_pct": 40.0, "uniform": "no"},
            ]
        )
        self.assertEqual((cls, best), ("real", 40.0))

    def test_recovery_beats_a_failing_other_schedule(self):
        cls, best = stratified.classify_results(
            [
                {"status": "ok", "video_pct": 96.0, "uniform": "no"},
                {"status": "ok", "video_pct": 100.0, "uniform": "no"},
            ]
        )
        self.assertEqual((cls, best), ("recovered", 100.0))

    def test_real_beats_blank_equal_from_the_other_schedule(self):
        cls, best = stratified.classify_results(
            [
                {"status": "ok", "video_pct": 100.0, "uniform": "equal"},
                {"status": "ok", "video_pct": 40.0, "uniform": "no"},
            ]
        )
        self.assertEqual((cls, best), ("real", 40.0))

    def test_control_is_not_part_of_the_400_frame_verdict(self):
        # A 120-frame control match says the frame-offset fix already handled
        # the row; it does not make a 400-frame difference disappear.
        cls, best = stratified.classify_results(
            [
                {"schedule": "plain", "status": "ok", "video_pct": 40.0, "uniform": "no"},
                {"schedule": "control", "status": "ok", "video_pct": 100.0, "uniform": "no"},
            ]
        )
        self.assertEqual((cls, best), ("real", 40.0))


class ControlTests(unittest.TestCase):
    def test_matched_only_on_content(self):
        self.assertTrue(
            stratified.control_matched(
                [{"schedule": "control", "status": "ok", "video_pct": 100.0, "uniform": "no"}]
            )
        )
        self.assertFalse(
            stratified.control_matched(
                [{"schedule": "control", "status": "ok", "video_pct": 100.0, "uniform": "equal"}]
            )
        )
        self.assertFalse(
            stratified.control_matched(
                [{"schedule": "control", "status": "ok", "video_pct": 99.0, "uniform": "no"}]
            )
        )
        self.assertFalse(
            stratified.control_matched(
                [{"schedule": "plain", "status": "ok", "video_pct": 100.0, "uniform": "no"}]
            )
        )


class SelectAllTests(unittest.TestCase):
    def test_returns_every_unique_below_100_content(self):
        rows = [
            row("z", 10.0, sha="dup", path="/roms/z.zip"),
            row("a", 10.0, sha="dup", path="/roms/a.zip"),
            row("done", 100.0, sha="done"),
            row("unscored", None, sha="null"),
            row("failed", 42.0, status="error", sha="err"),
            row("zero", 0.0, sha="zero"),
        ]
        selected = stratified.select_all(rows)
        self.assertEqual({r["sha256"] for r in selected}, {"dup", "zero"})
        self.assertEqual([r["title"] for r in selected], ["a", "zero"])

    def test_order_is_independent_of_ledger_order(self):
        rows = [row("b", 5.0, sha="b"), row("a", 6.0, sha="a")]
        self.assertEqual(
            [r["title"] for r in stratified.select_all(rows)],
            [r["title"] for r in stratified.select_all(list(reversed(rows)))],
        )


class SameFrameClassifyTests(unittest.TestCase):
    def test_content_at_100_is_the_frame_offset_fix(self):
        self.assertEqual(
            stratified.classify_same_frame(
                {"status": "ok", "video_pct": 100.0, "uniform": "no"}
            ),
            "offset-fixed",
        )

    def test_matching_blank_is_excluded_not_recovered(self):
        self.assertEqual(
            stratified.classify_same_frame(
                {"status": "ok", "video_pct": 100.0, "uniform": "equal"}
            ),
            "excluded",
        )

    def test_differing_blank_is_excluded(self):
        self.assertEqual(
            stratified.classify_same_frame(
                {"status": "ok", "video_pct": None, "uniform": "excluded"}
            ),
            "excluded",
        )

    def test_below_100_is_real(self):
        self.assertEqual(
            stratified.classify_same_frame(
                {"status": "ok", "video_pct": 63.785, "uniform": "no"}
            ),
            "real",
        )

    def test_failed_capture_is_an_error_never_a_recovery(self):
        self.assertEqual(
            stratified.classify_same_frame(
                {"status": "error", "video_pct": 100.0, "uniform": "no"}
            ),
            "error",
        )


class MergeResultsTests(unittest.TestCase):
    def write_results(self, directory, rows, name="plain-00.jsonl"):
        import json
        import os

        results = os.path.join(directory, "results")
        os.makedirs(results, exist_ok=True)
        with open(os.path.join(results, name), "w", encoding="utf-8") as handle:
            for entry in rows:
                handle.write(json.dumps(entry) + "\n")
        return results

    def test_classifies_and_reports_missing(self):
        import tempfile

        with tempfile.TemporaryDirectory() as directory:
            results = self.write_results(
                directory,
                [
                    {"sha256": "a", "status": "ok", "video_pct": 100.0, "uniform": "no"},
                    {"sha256": "b", "status": "ok", "video_pct": 40.0, "uniform": "no"},
                    {"sha256": "c", "status": "ok", "video_pct": 0.0, "uniform": "no"},
                    {"sha256": "d", "status": "ok", "video_pct": 100.0, "uniform": "equal"},
                    {"sha256": "e", "status": "error"},
                    {"sha256": "f", "status": "ok", "video_pct": None, "uniform": "excluded"},
                ],
            )
            sample = [row(name, 10.0, sha=name) for name in "abcdefg"]
            merged, missing, duplicates = stratified.merge_results(
                sample, results, "plain"
            )
            classes = {entry["sha256"]: entry["class"] for entry in merged}
            self.assertEqual(classes["a"], "offset-fixed")
            self.assertEqual(classes["b"], "real")
            self.assertEqual(classes["d"], "excluded")
            self.assertEqual(classes["e"], "error")
            self.assertEqual(classes["f"], "excluded")
            self.assertEqual([entry["title"] for entry in missing], ["g"])
            self.assertEqual(duplicates, [])

    def test_other_schedules_are_ignored(self):
        import tempfile

        with tempfile.TemporaryDirectory() as directory:
            results = self.write_results(
                directory,
                [{"sha256": "a", "status": "ok", "video_pct": 10.0, "uniform": "no"}],
                name="control-00.jsonl",
            )
            sample = [row("a", 10.0, sha="a")]
            merged, missing, _duplicates = stratified.merge_results(
                sample, results, "plain"
            )
            self.assertEqual(merged, [])
            self.assertEqual(len(missing), 1)


class ApplyTests(unittest.TestCase):
    def result(self, sha="s", **fields):
        base = {
            "sha256": sha,
            "status": "ok",
            "video_pct": 100.0,
            "audio_pct": 100.0,
            "frames": 120,
            "tested": "2026-12-08",
            "uniform": "no",
        }
        base.update(fields)
        return base

    def test_updates_only_the_measurement_fields(self):
        old = row("a", 12.0, sha="s")
        old.update({"frames": 120, "tested": "2026-11-25", "audio_pct": 90.0})
        new = stratified.apply_result(old, self.result())
        self.assertEqual(new["video_pct"], 100.0)
        self.assertEqual(new["audio_pct"], 100.0)
        self.assertEqual(new["frames"], 120)
        self.assertEqual(new["tested"], "2026-12-08")
        self.assertEqual(new["status"], "ok")
        self.assertEqual(new["uniform"], "no")
        self.assertEqual(new["title"], "a")
        self.assertEqual(old["video_pct"], 12.0)

    def test_differing_blank_is_recorded_as_null_and_excluded(self):
        import frame_metric

        fields = frame_metric.video_fields(None, "differing")
        new = stratified.apply_result(
            row("a", 0.0, sha="s"),
            self.result(
                video_pct=None,
                uniform="excluded",
                uniform_note=fields["uniform_note"],
            ),
        )
        self.assertIsNone(new["video_pct"])
        self.assertEqual(new["uniform"], "excluded")
        self.assertIn("excluded", new["uniform_note"])

    def test_stale_uniform_fields_are_removed_when_absent(self):
        old = row("a", 12.0, sha="s")
        old.update({"uniform": "excluded", "uniform_note": "stale"})
        result = self.result()
        result.pop("uniform")
        new = stratified.apply_result(old, result)
        self.assertNotIn("uniform", new)
        self.assertNotIn("uniform_note", new)

    def test_error_result_is_not_applied(self):
        old = row("a", 12.0, sha="s")
        self.assertIsNone(
            stratified.apply_result(old, self.result(status="error"))
        )

    def test_different_content_is_not_applied(self):
        self.assertIsNone(
            stratified.apply_result(row("a", 12.0, sha="a"), self.result(sha="b"))
        )

    def test_duplicate_rows_of_one_content_are_all_updated(self):
        rows = [row("a", 12.0, sha="s"), row("b", 12.0, sha="s")]
        updated, stats = stratified.apply_ledger(rows, [self.result()])
        self.assertEqual([r["video_pct"] for r in updated], [100.0, 100.0])
        self.assertEqual(stats["rows"], 2)
        self.assertEqual(stats["contents"], 1)

    def test_unmeasured_rows_are_left_untouched(self):
        rows = [row("a", 12.0, sha="a"), row("b", 20.0, sha="b")]
        updated, _stats = stratified.apply_ledger(rows, [self.result(sha="a")])
        self.assertIs(updated[1], rows[1])
        self.assertEqual(updated[0]["video_pct"], 100.0)

    def test_tested_override_is_recorded(self):
        rows = [row("a", 12.0, sha="s")]
        updated, _stats = stratified.apply_ledger(
            rows, [self.result()], tested="2026-12-09"
        )
        self.assertEqual(updated[0]["tested"], "2026-12-09")


if __name__ == "__main__":
    unittest.main()
