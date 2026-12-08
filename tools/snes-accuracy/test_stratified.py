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


if __name__ == "__main__":
    unittest.main()
