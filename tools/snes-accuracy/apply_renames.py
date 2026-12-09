#!/usr/bin/env python3
"""Apply the committed DAT rename manifest to the No-Intro set.

The DAT scan (dat_scan.py) found 240 archives whose content the DAT identifies
under a different name. This tool is the only thing that touches the set, and it
does so from the committed manifest (compatibility/snes-rename-manifest.json)
rather than from a fresh scan, so the exact 240 pairs and their member SHA-256
are reviewable before and after.

Two actions appear in the manifest:

* rename - the DAT name is free, so the archive is renamed in place.
* retire - the DAT name already exists as an exact archive with the same member
  SHA-256 (a byte-identical duplicate under a stale name). The stale duplicate
  is moved to --quarantine rather than overwritten, which keeps the rollback
  record honest and leaves the correctly named archive in place. Nothing is
  deleted.

Safety:

* the member SHA-256 is recomputed before any move and must equal the
  manifest's value;
* a rename whose target already exists is refused (no overwrite);
* a retire whose correctly named target is missing is refused (never drop the
  only copy);
* re-running is safe: a pair whose old name is gone and whose target exists
  with the matching hash is reported as "already".

Usage::

    # report only, change nothing
    python3 tools/snes-accuracy/apply_renames.py --set "$SET" --check

    # apply; retire actions need a quarantine directory on a writable volume
    python3 tools/snes-accuracy/apply_renames.py --set "$SET" \
        --quarantine "$WORK/retired-duplicates" --apply
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import shutil
import sys
import zipfile

import dat_scan

DEFAULT_MANIFEST = os.path.join(
    os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__)))),
    "compatibility",
    "snes-rename-manifest.json",
)


class ManifestError(ValueError):
    """The manifest is not the shape this tool understands."""


def load_manifest(path):
    with open(path, encoding="utf-8") as handle:
        payload = json.load(handle)
    entries = payload.get("entries")
    if not isinstance(entries, list) or not entries:
        raise ManifestError(f"{path} has no entries")
    seen = set()
    for entry in entries:
        for key in ("old", "new", "sha256", "action"):
            if not entry.get(key):
                raise ManifestError(f"entry {entry!r} is missing {key}")
        if entry["action"] not in ("rename", "retire"):
            raise ManifestError(f"entry {entry['old']} has action {entry['action']!r}")
        if entry["old"] in seen:
            raise ManifestError(f"{entry['old']} appears twice")
        seen.add(entry["old"])
    return payload


def member_sha256(path):
    """SHA-256 of the single ROM member, matching dat_scan's record."""
    with zipfile.ZipFile(path) as archive:
        members = [info for info in archive.infolist() if not info.is_dir()]
        if len(members) != 1:
            raise dat_scan.ZipSetError(
                f"{os.path.basename(path)} holds {len(members)} members; "
                "the No-Intro set is one ROM per archive"
            )
        data = archive.read(members[0])
    return hashlib.sha256(data).hexdigest()


def plan_entry(entry, set_dir, quarantine):
    """Return (state, detail) for one manifest entry without changing anything.

    "state" is "apply", "already" or "refuse".
    """
    old_path = os.path.join(set_dir, entry["old"])
    new_path = os.path.join(set_dir, entry["new"] + ".zip")
    old_exists = os.path.exists(old_path)
    new_exists = os.path.exists(new_path)

    if entry["action"] == "rename":
        if not old_exists and new_exists:
            if member_sha256(new_path) == entry["sha256"]:
                return "already", "target already holds the manifest member"
            return "refuse", "target exists with a different member hash"
        if old_exists and new_exists:
            return "refuse", "target already exists; refusing to overwrite"
        if not old_exists:
            return "refuse", "source is missing and target is absent"
        if member_sha256(old_path) != entry["sha256"]:
            return "refuse", "source member hash does not match the manifest"
        return "apply", f"rename -> {entry['new']}.zip"

    # retire
    if not new_exists:
        return "refuse", "correctly named target is missing; refusing to retire"
    if member_sha256(new_path) != entry["sha256"]:
        return "refuse", "target member hash does not match the manifest"
    if not old_exists:
        return "already", "duplicate already retired"
    if member_sha256(old_path) != entry["sha256"]:
        return "refuse", "duplicate member hash does not match the manifest"
    if not quarantine:
        return "refuse", "retire needs --quarantine"
    return "apply", f"retire -> {os.path.join(quarantine, entry['old'])}"


def apply_entry(entry, set_dir, quarantine):
    """Perform one planned entry; the caller has already validated it."""
    old_path = os.path.join(set_dir, entry["old"])
    new_path = os.path.join(set_dir, entry["new"] + ".zip")
    if entry["action"] == "rename":
        os.replace(old_path, new_path)
        return
    os.makedirs(quarantine, exist_ok=True)
    destination = os.path.join(quarantine, entry["old"])
    if os.path.exists(destination):
        raise ManifestError(f"{destination} already exists in quarantine")
    shutil.move(old_path, destination)


def run(manifest, set_dir, quarantine=None, apply=False):
    """Plan every entry, optionally apply, and return the result counts."""
    if not os.path.isdir(set_dir):
        raise SystemExit(f"set directory {set_dir} does not exist")
    results = {"apply": [], "already": [], "refuse": []}
    for entry in manifest["entries"]:
        state, detail = plan_entry(entry, set_dir, quarantine)
        results[state].append({"entry": entry, "detail": detail})
        if state == "apply" and apply:
            apply_entry(entry, set_dir, quarantine)
    return results


def format_results(results, stream=sys.stdout):
    for state in ("apply", "already", "refuse"):
        rows = results[state]
        print(f"{state}: {len(rows)}", file=stream)
        for item in rows:
            entry = item["entry"]
            print(f"  {entry['old']}  [{entry['action']}]  {item['detail']}", file=stream)


def build_parser():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--manifest", default=DEFAULT_MANIFEST)
    parser.add_argument("--set", dest="set_dir", required=True, help="No-Intro ZIP directory")
    parser.add_argument(
        "--quarantine",
        help="directory that receives retired duplicates (required for retire actions)",
    )
    parser.add_argument(
        "--apply", action="store_true", help="perform the moves; default is a dry run"
    )
    parser.add_argument(
        "--check",
        action="store_true",
        help="explicit dry run (the default); kept for the brief's vocabulary",
    )
    return parser


def main(argv=None):
    args = build_parser().parse_args(argv)
    if args.apply and args.check:
        raise SystemExit("--apply and --check are mutually exclusive")
    manifest = load_manifest(args.manifest)
    results = run(manifest, args.set_dir, args.quarantine, apply=args.apply)
    format_results(results)
    if results["refuse"]:
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())