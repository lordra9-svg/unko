"""Unit tests for the DAT rename/retire applier.

No ROMs: each test builds a one-member ZIP with synthetic bytes and a manifest
entry that names its member hash. The tool's only inputs are the manifest and
the directory, so the tests are fully checked in.
"""

import hashlib
import json
import os
import tempfile
import unittest
import zipfile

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


if __name__ == "__main__":
    unittest.main()