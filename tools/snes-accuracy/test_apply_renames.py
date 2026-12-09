"""Unit tests for the DAT rename/retire applier.

No ROMs: each test builds a one-member ZIP with synthetic bytes and a manifest
entry that names its member hash. The tool's only inputs are the manifest and
the directory, so the tests are fully checked in.
"""

import contextlib
import hashlib
import io
import json
import os
import tempfile
import unittest
import zipfile
from unittest import mock

import apply_renames


def write_zip(path, data=b"rom-bytes"):
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as archive:
        archive.writestr("member.sfc", data)
    return hashlib.sha256(data).hexdigest()


def entry(old, new, sha, action="rename"):
    return {
        "old": old,
        "new": new,
        "sha256": sha,
        "action": action,
    }


class ApplyRenameTests(unittest.TestCase):
    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory(dir=os.environ.get("TMPDIR") or None)
        self.set_dir = self._tmp.name
        self.quarantine = os.path.join(self.set_dir, "quarantine")

    def tearDown(self):
        self._tmp.cleanup()

    def manifest(self, *entries):
        return {"entries": list(entries)}

    def test_rename_moves_the_archive(self):
        sha = write_zip(os.path.join(self.set_dir, "Old Name.zip"))
        results = apply_renames.run(
            self.manifest(entry("Old Name.zip", "New Name", sha)),
            self.set_dir,
            apply=True,
        )
        self.assertEqual(len(results["apply"]), 1)
        self.assertFalse(os.path.exists(os.path.join(self.set_dir, "Old Name.zip")))
        self.assertTrue(os.path.exists(os.path.join(self.set_dir, "New Name.zip")))

    def test_rename_is_idempotent(self):
        sha = write_zip(os.path.join(self.set_dir, "Old Name.zip"))
        manifest = self.manifest(entry("Old Name.zip", "New Name", sha))
        apply_renames.run(manifest, self.set_dir, apply=True)
        results = apply_renames.run(manifest, self.set_dir, apply=True)
        self.assertEqual(len(results["already"]), 1)
        self.assertEqual(len(results["apply"]), 0)
        self.assertEqual(len(results["refuse"]), 0)

    def test_rename_refuses_to_overwrite_an_existing_target(self):
        sha = write_zip(os.path.join(self.set_dir, "Old Name.zip"))
        write_zip(os.path.join(self.set_dir, "New Name.zip"), b"different")
        results = apply_renames.run(
            self.manifest(entry("Old Name.zip", "New Name", sha)),
            self.set_dir,
            apply=True,
        )
        self.assertEqual(len(results["refuse"]), 1)
        self.assertTrue(os.path.exists(os.path.join(self.set_dir, "Old Name.zip")))
        with zipfile.ZipFile(os.path.join(self.set_dir, "New Name.zip")) as archive:
            self.assertEqual(archive.read("member.sfc"), b"different")

    def test_retire_moves_the_duplicate_to_quarantine(self):
        sha = write_zip(os.path.join(self.set_dir, "Stale Name.zip"))
        write_zip(os.path.join(self.set_dir, "Dat Name.zip"), b"rom-bytes")
        results = apply_renames.run(
            self.manifest(entry("Stale Name.zip", "Dat Name", sha, action="retire")),
            self.set_dir,
            quarantine=self.quarantine,
            apply=True,
        )
        self.assertEqual(len(results["apply"]), 1)
        self.assertFalse(os.path.exists(os.path.join(self.set_dir, "Stale Name.zip")))
        self.assertTrue(os.path.exists(os.path.join(self.quarantine, "Stale Name.zip")))
        self.assertTrue(os.path.exists(os.path.join(self.set_dir, "Dat Name.zip")))

    def test_retire_refuses_when_the_target_is_missing(self):
        sha = write_zip(os.path.join(self.set_dir, "Stale Name.zip"))
        results = apply_renames.run(
            self.manifest(entry("Stale Name.zip", "Dat Name", sha, action="retire")),
            self.set_dir,
            quarantine=self.quarantine,
            apply=True,
        )
        self.assertEqual(len(results["refuse"]), 1)
        self.assertTrue(os.path.exists(os.path.join(self.set_dir, "Stale Name.zip")))

    def test_hash_mismatch_is_refused(self):
        write_zip(os.path.join(self.set_dir, "Old Name.zip"), b"not-the-rom")
        results = apply_renames.run(
            self.manifest(entry("Old Name.zip", "New Name", "0" * 64)),
            self.set_dir,
            apply=True,
        )
        self.assertEqual(len(results["refuse"]), 1)
        self.assertTrue(os.path.exists(os.path.join(self.set_dir, "Old Name.zip")))

    def test_check_mode_changes_nothing(self):
        sha = write_zip(os.path.join(self.set_dir, "Old Name.zip"))
        results = apply_renames.run(
            self.manifest(entry("Old Name.zip", "New Name", sha)),
            self.set_dir,
            apply=False,
        )
        self.assertEqual(len(results["apply"]), 1)
        self.assertTrue(os.path.exists(os.path.join(self.set_dir, "Old Name.zip")))
        self.assertFalse(os.path.exists(os.path.join(self.set_dir, "New Name.zip")))


class ManifestTests(unittest.TestCase):
    def test_rejects_an_unknown_action(self):
        with tempfile.TemporaryDirectory(dir=os.environ.get("TMPDIR") or None) as work:
            path = os.path.join(work, "manifest.json")
            with open(path, "w", encoding="utf-8") as handle:
                json.dump({"entries": [entry("a.zip", "b", "0" * 64, action="move")]}, handle)
            with self.assertRaises(apply_renames.ManifestError):
                apply_renames.load_manifest(path)

    def test_rejects_duplicate_old_names(self):
        with tempfile.TemporaryDirectory(dir=os.environ.get("TMPDIR") or None) as work:
            path = os.path.join(work, "manifest.json")
            duplicate = entry("a.zip", "b", "0" * 64)
            with open(path, "w", encoding="utf-8") as handle:
                json.dump({"entries": [duplicate, dict(duplicate)]}, handle)
            with self.assertRaises(apply_renames.ManifestError):
                apply_renames.load_manifest(path)

    def test_committed_manifest_parses(self):
        manifest = apply_renames.load_manifest(apply_renames.DEFAULT_MANIFEST)
        counts = manifest["counts"]
        self.assertEqual(counts["total"], len(manifest["entries"]))
        self.assertEqual(
            counts["rename"] + counts["retire"], counts["total"]
        )
        for item in manifest["entries"]:
            self.assertEqual(len(item["sha256"]), 64)
            self.assertTrue(item["new"])


def write_manifest(path, payload):
    with open(path, "w", encoding="utf-8") as handle:
        json.dump(payload, handle)
    return path


def member_names(path):
    with zipfile.ZipFile(path) as archive:
        return [info.filename for info in archive.infolist() if not info.is_dir()]


class SetResolutionTests(unittest.TestCase):
    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory(dir=os.environ.get("TMPDIR") or None)
        self.addCleanup(self._tmp.cleanup)
        self.root = self._tmp.name
        self.set_dir = os.path.join(self.root, "set")
        self.recorded_dir = os.path.join(self.root, "recorded")
        os.makedirs(self.set_dir)
        os.makedirs(self.recorded_dir)
        self.manifest_path = os.path.join(self.root, "manifest.json")
        self.write_manifest(self.recorded_dir)

    def write_manifest(self, set_path):
        return write_manifest(
            self.manifest_path,
            {
                "set": set_path,
                "entries": [entry("Old Name.zip", "New Name", "0" * 64)],
            },
        )

    def test_set_flag_wins_over_environment(self):
        manifest = {"set": "/manifest/set"}
        resolved = apply_renames.resolve_set_dir(
            "/cli/set", manifest, {"UNKO_SNES_SET": "/env/set"}
        )
        self.assertEqual(resolved, "/cli/set")

    def test_environment_used_when_flag_absent(self):
        manifest = {"set": "/manifest/set"}
        resolved = apply_renames.resolve_set_dir(
            None, manifest, {"UNKO_SNES_SET": "/env/set"}
        )
        self.assertEqual(resolved, "/env/set")

    def test_neither_names_both_mechanisms_and_provenance(self):
        with self.assertRaises(SystemExit) as caught:
            apply_renames.resolve_set_dir(None, {"set": "/manifest/set"}, {})
        message = str(caught.exception)
        self.assertIn("--set", message)
        self.assertIn("UNKO_SNES_SET", message)
        self.assertIn("/manifest/set", message)

    def test_cli_without_set_exits_with_message(self):
        with mock.patch.dict(os.environ, {"UNKO_SNES_SET": ""}):
            with self.assertRaises(SystemExit) as caught:
                apply_renames.main(["--manifest", self.manifest_path])
        message = str(caught.exception)
        self.assertIn("--set", message)
        self.assertIn("UNKO_SNES_SET", message)
        self.assertIn(self.recorded_dir, message)

    def test_mismatch_is_refused(self):
        with mock.patch.dict(os.environ, {"UNKO_SNES_SET": ""}):
            with self.assertRaises(SystemExit) as caught:
                apply_renames.main(
                    ["--manifest", self.manifest_path, "--set", self.set_dir]
                )
        message = str(caught.exception)
        self.assertIn(self.set_dir, message)
        self.assertIn(self.recorded_dir, message)
        self.assertIn("--allow-set-mismatch", message)

    def test_mismatch_allowed_with_flag(self):
        with mock.patch.dict(os.environ, {"UNKO_SNES_SET": ""}):
            with contextlib.redirect_stdout(io.StringIO()):
                with contextlib.redirect_stderr(io.StringIO()) as err:
                    code = apply_renames.main(
                        [
                            "--manifest",
                            self.manifest_path,
                            "--set",
                            self.set_dir,
                            "--allow-set-mismatch",
                            "--check",
                        ]
                    )
        self.assertIsInstance(code, int)
        self.assertIn("--allow-set-mismatch", err.getvalue())

    def test_provenance_is_reported(self):
        self.write_manifest(self.set_dir)
        with mock.patch.dict(os.environ, {"UNKO_SNES_SET": ""}):
            with contextlib.redirect_stdout(io.StringIO()) as out:
                apply_renames.main(
                    ["--manifest", self.manifest_path, "--set", self.set_dir, "--check"]
                )
        output = out.getvalue()
        self.assertIn(f"set: {self.set_dir}", output)
        self.assertIn(self.set_dir, output)
        self.assertIn("manifest set (provenance)", output)


class RestoreRenameTests(unittest.TestCase):
    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory(dir=os.environ.get("TMPDIR") or None)
        self.addCleanup(self._tmp.cleanup)
        self.set_dir = os.path.join(self._tmp.name, "set")
        os.makedirs(self.set_dir)
        self.quarantine = os.path.join(self._tmp.name, "quarantine")

    def make_manifest(self):
        return {
            "entries": [entry("Old Name.zip", "New Name", self.sha)],
        }

    def apply_manifest(self):
        manifest = self.make_manifest()
        apply_renames.run(manifest, self.set_dir, apply=True)
        return manifest

    def test_restore_rename_moves_back_with_verified_hash(self):
        self.sha = write_zip(os.path.join(self.set_dir, "Old Name.zip"))
        manifest = self.apply_manifest()
        results = apply_renames.run(manifest, self.set_dir, apply=True, restore=True)
        self.assertEqual(len(results["restore"]), 1)
        old_path = os.path.join(self.set_dir, "Old Name.zip")
        self.assertTrue(os.path.exists(old_path))
        self.assertFalse(os.path.exists(os.path.join(self.set_dir, "New Name.zip")))
        self.assertEqual(apply_renames.member_sha256(old_path), self.sha)

    def test_restore_rename_is_idempotent(self):
        self.sha = write_zip(os.path.join(self.set_dir, "Old Name.zip"))
        manifest = self.apply_manifest()
        apply_renames.run(manifest, self.set_dir, apply=True, restore=True)
        results = apply_renames.run(manifest, self.set_dir, apply=True, restore=True)
        self.assertEqual(len(results["already"]), 1)
        self.assertEqual(len(results["restore"]), 0)
        self.assertEqual(len(results["refuse"]), 0)

    def test_cli_restore_commits_with_apply(self):
        self.sha = write_zip(os.path.join(self.set_dir, "Old Name.zip"))
        manifest_path = write_manifest(
            os.path.join(self._tmp.name, "manifest.json"),
            {
                "set": self.set_dir,
                "entries": [entry("Old Name.zip", "New Name", self.sha)],
            },
        )
        argv = ["--manifest", manifest_path, "--set", self.set_dir]
        with mock.patch.dict(os.environ, {"UNKO_SNES_SET": ""}):
            with contextlib.redirect_stdout(io.StringIO()):
                with contextlib.redirect_stderr(io.StringIO()):
                    self.assertEqual(apply_renames.main(argv + ["--apply"]), 0)
                    self.assertEqual(
                        apply_renames.main(argv + ["--restore", "--apply"]), 0
                    )
        self.assertTrue(os.path.exists(os.path.join(self.set_dir, "Old Name.zip")))
        self.assertFalse(os.path.exists(os.path.join(self.set_dir, "New Name.zip")))

    def test_restore_rename_refuses_when_old_holds_other_content(self):
        self.sha = hashlib.sha256(b"rom-bytes").hexdigest()
        old_path = os.path.join(self.set_dir, "Old Name.zip")
        write_zip(old_path, b"different")
        results = apply_renames.run(
            self.make_manifest(), self.set_dir, apply=True, restore=True
        )
        self.assertEqual(len(results["refuse"]), 1)
        with zipfile.ZipFile(old_path) as archive:
            self.assertEqual(archive.read("member.sfc"), b"different")

    def test_restore_rename_refuses_when_new_is_missing(self):
        self.sha = "0" * 64
        manifest = self.make_manifest()
        results = apply_renames.run(manifest, self.set_dir, apply=True, restore=True)
        self.assertEqual(len(results["refuse"]), 1)
        self.assertFalse(os.path.exists(os.path.join(self.set_dir, "Old Name.zip")))

    def test_restore_rename_refuses_a_hash_mismatch(self):
        self.sha = write_zip(os.path.join(self.set_dir, "New Name.zip"), b"not-the-rom")
        manifest = {"entries": [entry("Old Name.zip", "New Name", "0" * 64)]}
        results = apply_renames.run(manifest, self.set_dir, apply=True, restore=True)
        self.assertEqual(len(results["refuse"]), 1)
        self.assertFalse(os.path.exists(os.path.join(self.set_dir, "Old Name.zip")))
        self.assertTrue(os.path.exists(os.path.join(self.set_dir, "New Name.zip")))

    def test_restore_rename_refuses_when_both_names_exist(self):
        self.sha = write_zip(os.path.join(self.set_dir, "Old Name.zip"))
        manifest = self.apply_manifest()
        write_zip(os.path.join(self.set_dir, "Old Name.zip"), b"other")
        results = apply_renames.run(manifest, self.set_dir, apply=True, restore=True)
        self.assertEqual(len(results["refuse"]), 1)
        self.assertTrue(os.path.exists(os.path.join(self.set_dir, "New Name.zip")))


class RestoreRetireTests(unittest.TestCase):
    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory(dir=os.environ.get("TMPDIR") or None)
        self.addCleanup(self._tmp.cleanup)
        self.set_dir = os.path.join(self._tmp.name, "set")
        os.makedirs(self.set_dir)
        self.quarantine = os.path.join(self._tmp.name, "quarantine")
        self.stale = os.path.join(self.set_dir, "Stale Name.zip")
        self.dat = os.path.join(self.set_dir, "Dat Name.zip")

    def make_manifest(self):
        return {
            "entries": [
                entry("Stale Name.zip", "Dat Name", self.sha, action="retire"),
            ],
        }

    def apply_manifest(self):
        manifest = self.make_manifest()
        apply_renames.run(manifest, self.set_dir, quarantine=self.quarantine, apply=True)
        return manifest

    def test_restore_retire_rebuilds_the_zip(self):
        self.sha = write_zip(self.stale)
        write_zip(self.dat, b"rom-bytes")
        manifest = self.apply_manifest()
        self.assertFalse(os.path.exists(self.stale))
        results = apply_renames.run(manifest, self.set_dir, apply=True, restore=True)
        self.assertEqual(len(results["restore"]), 1)
        self.assertTrue(os.path.exists(self.stale))
        self.assertEqual(apply_renames.member_sha256(self.stale), self.sha)
        self.assertEqual(member_names(self.stale), ["member.sfc"])
        with zipfile.ZipFile(self.stale) as archive:
            self.assertEqual(archive.read("member.sfc"), b"rom-bytes")

    def test_restore_retire_is_idempotent(self):
        self.sha = write_zip(self.stale)
        write_zip(self.dat, b"rom-bytes")
        manifest = self.apply_manifest()
        apply_renames.run(manifest, self.set_dir, apply=True, restore=True)
        results = apply_renames.run(manifest, self.set_dir, apply=True, restore=True)
        self.assertEqual(len(results["already"]), 1)
        self.assertEqual(len(results["refuse"]), 0)

    def test_restore_retire_refuses_when_old_holds_other_bytes(self):
        self.sha = write_zip(self.stale)
        write_zip(self.dat, b"rom-bytes")
        manifest = self.apply_manifest()
        write_zip(self.stale, b"different")
        results = apply_renames.run(manifest, self.set_dir, apply=True, restore=True)
        self.assertEqual(len(results["refuse"]), 1)
        with zipfile.ZipFile(self.stale) as archive:
            self.assertEqual(archive.read("member.sfc"), b"different")

    def test_restore_retire_refuses_when_new_is_missing(self):
        self.sha = write_zip(self.stale)
        write_zip(self.dat, b"rom-bytes")
        manifest = self.apply_manifest()
        os.remove(self.dat)
        results = apply_renames.run(manifest, self.set_dir, apply=True, restore=True)
        self.assertEqual(len(results["refuse"]), 1)
        self.assertFalse(os.path.exists(self.stale))

    def test_restore_retire_refuses_when_new_hash_differs(self):
        self.sha = write_zip(self.stale)
        write_zip(self.dat, b"rom-bytes")
        manifest = self.apply_manifest()
        write_zip(self.dat, b"changed-after-apply")
        results = apply_renames.run(manifest, self.set_dir, apply=True, restore=True)
        self.assertEqual(len(results["refuse"]), 1)
        self.assertFalse(os.path.exists(self.stale))


class RoundTripTests(unittest.TestCase):
    def test_apply_then_restore_returns_the_original_set(self):
        with tempfile.TemporaryDirectory(dir=os.environ.get("TMPDIR") or None) as work:
            set_dir = os.path.join(work, "set")
            quarantine = os.path.join(work, "quarantine")
            os.makedirs(set_dir)
            alpha = os.path.join(set_dir, "Alpha (Japan) (Sample).zip")
            beta = os.path.join(set_dir, "Beta (Japan) (Rev 1).zip")
            beta_dat = os.path.join(set_dir, "Beta (Japan).zip")
            gamma = os.path.join(set_dir, "Gamma (USA).zip")
            alpha_sha = write_zip(alpha, b"alpha-rom")
            beta_sha = write_zip(beta, b"beta-rom")
            write_zip(beta_dat, b"beta-rom")
            gamma_sha = write_zip(gamma, b"gamma-rom")
            original = {
                "Alpha (Japan) (Sample).zip": alpha_sha,
                "Beta (Japan) (Rev 1).zip": beta_sha,
                "Beta (Japan).zip": beta_sha,
                "Gamma (USA).zip": gamma_sha,
            }
            manifest = {
                "entries": [
                    entry(
                        "Alpha (Japan) (Sample).zip",
                        "Alpha (Japan)",
                        alpha_sha,
                        action="rename",
                    ),
                    entry(
                        "Beta (Japan) (Rev 1).zip",
                        "Beta (Japan)",
                        beta_sha,
                        action="retire",
                    ),
                ]
            }

            applied = apply_renames.run(
                manifest, set_dir, quarantine=quarantine, apply=True
            )
            self.assertEqual(len(applied["apply"]), 2)

            restored = apply_renames.run(manifest, set_dir, apply=True, restore=True)
            self.assertEqual(len(restored["restore"]), 2)

            self.assertEqual(set(os.listdir(set_dir)), set(original))
            for name, sha in original.items():
                path = os.path.join(set_dir, name)
                self.assertEqual(apply_renames.member_sha256(path), sha, name)

            # Restore rebuilds into the set and leaves the quarantine untouched.
            quarantined = os.path.join(quarantine, "Beta (Japan) (Rev 1).zip")
            self.assertTrue(os.path.exists(quarantined))
            self.assertEqual(apply_renames.member_sha256(quarantined), beta_sha)

if __name__ == "__main__":
    unittest.main()
