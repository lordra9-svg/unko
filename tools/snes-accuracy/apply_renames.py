#!/usr/bin/env python3
"""Apply the committed DAT rename manifest to the No-Intro set, and undo it.

The DAT scan (dat_scan.py) found 240 archives whose content the DAT identifies
under a different name. This tool is the only thing that touches the set, and it
does so from the committed manifest (compatibility/snes-rename-manifest.json)
rather than from a fresh scan, so the exact 240 pairs and their member SHA-256
are reviewable before and after.

Set resolution
--------------

The set directory comes from, in order:

1. ``--set DIR``;
2. ``$UNKO_SNES_SET``;
3. otherwise the tool exits with a message naming both mechanisms and the set
   path the manifest recorded.

``manifest["set"]`` is provenance (where the manifest was generated), not
authority. When the resolved directory differs from it, the tool refuses unless
``--allow-set-mismatch`` is passed, and the error names both paths. That keeps a
manifest from being applied to the wrong set by accident; an explicit flag is
required for that deliberate case.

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

Restore (the inverse)
---------------------

``--restore`` selects the inverse operation; it cannot be combined with
``--check``, and like the forward path it is a dry run unless ``--apply`` is
also given. For each entry:

* rename - move ``<new>.zip`` back to ``<old>`` after checking the member
  SHA-256. Refused if the old name already exists, if the new name is missing,
  or if the hash differs.
* retire - rebuild ``<old>`` as a ZIP containing the member of the correctly
  named ``<new>.zip``, after verifying that member's SHA-256 against the
  manifest. The archive is written atomically (temp file then rename in the
  same directory). Refused if the old name already exists with different
  content.

A pair that is already restored is reported as "already", not as an error.
Restore never touches the quarantine and writes only inside the set directory.

The rebuilt ZIP's container bytes will not equal the original container - the
compression, member metadata and central directory are not reproducible. The
manifest guarantees the *member* bytes and member SHA-256, not the container.
The quarantine still holds the original archive if a rebuild is ever in doubt.

Usage::

    # report only, change nothing
    python3 tools/snes-accuracy/apply_renames.py --set "$SET" --check

    # apply; retire actions need a quarantine directory on a writable volume
    python3 tools/snes-accuracy/apply_renames.py --set "$SET" \
        --quarantine "$WORK/retired-duplicates" --apply

    # put the retired archives back (dry run first)
    python3 tools/snes-accuracy/apply_renames.py --set "$SET" --restore
    python3 tools/snes-accuracy/apply_renames.py --set "$SET" --restore --apply
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import shutil
import sys
import tempfile
import zipfile

import dat_scan

DEFAULT_MANIFEST = os.path.join(
    os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__)))),
    "compatibility",
    "snes-rename-manifest.json",
)

SET_ENV = "UNKO_SNES_SET"

STATE_ORDER = ("apply", "restore", "already", "refuse")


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


def resolve_set_dir(cli_set, manifest, environ=None):
    """Resolve the set directory from --set, then $UNKO_SNES_SET.

    ``manifest["set"]`` is only provenance: it is named in the failure message
    so the operator knows which set the manifest was generated against.
    """
    if cli_set:
        return cli_set
    env = os.environ if environ is None else environ
    from_env = env.get(SET_ENV)
    if from_env:
        return from_env
    recorded = manifest.get("set")
    provenance = (
        f"the manifest was generated against {recorded}"
        if recorded
        else "the manifest records no set path"
    )
    raise SystemExit(
        "no set directory: pass --set DIR or set UNKO_SNES_SET; " + provenance
    )


def check_set_dir(set_dir, manifest, allow_mismatch=False):
    """Refuse a resolved directory that differs from the manifest's provenance."""
    recorded = manifest.get("set")
    if not recorded:
        return
    if os.path.realpath(set_dir) == os.path.realpath(recorded):
        return
    if allow_mismatch:
        print(
            f"warning: applying a manifest recorded against {recorded} "
            f"to {set_dir} (--allow-set-mismatch)",
            file=sys.stderr,
        )
        return
    raise SystemExit(
        f"set directory {set_dir} does not match the manifest's recorded set "
        f"{recorded}; pass --allow-set-mismatch to use a different directory"
    )


def read_single_member(path):
    """Return (member name, member bytes) for the archive's only ROM member."""
    with zipfile.ZipFile(path) as archive:
        members = [info for info in archive.infolist() if not info.is_dir()]
        if len(members) != 1:
            raise dat_scan.ZipSetError(
                f"{os.path.basename(path)} holds {len(members)} members; "
                "the No-Intro set is one ROM per archive"
            )
        return members[0].filename, archive.read(members[0])


def member_sha256(path):
    """SHA-256 of the single ROM member, matching dat_scan's record."""
    _, data = read_single_member(path)
    return hashlib.sha256(data).hexdigest()


def safe_member_sha256(path):
    """Like member_sha256, but None when the archive cannot be read."""
    try:
        return member_sha256(path)
    except (dat_scan.ZipSetError, zipfile.BadZipFile, OSError):
        return None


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


def plan_restore_entry(entry, set_dir):
    """Return (state, detail) for one entry's restore, changing nothing.

    "state" is "restore", "already" or "refuse".
    """
    old_path = os.path.join(set_dir, entry["old"])
    new_path = os.path.join(set_dir, entry["new"] + ".zip")
    old_exists = os.path.exists(old_path)
    new_exists = os.path.exists(new_path)

    if entry["action"] == "rename":
        if old_exists and new_exists:
            return "refuse", "old and new names both exist; refusing to overwrite"
        if old_exists:
            if safe_member_sha256(old_path) == entry["sha256"]:
                return "already", "already restored to the old name"
            return "refuse", "old name exists with a different member hash"
        if not new_exists:
            return "refuse", "renamed archive is missing"
        if safe_member_sha256(new_path) != entry["sha256"]:
            return "refuse", "renamed archive member hash does not match the manifest"
        return "restore", f"restore <- {entry['new']}.zip"

    # retire
    if not new_exists:
        return "refuse", "correctly named archive is missing; cannot rebuild"
    if safe_member_sha256(new_path) != entry["sha256"]:
        return "refuse", "correctly named archive member hash does not match the manifest"
    if old_exists:
        if safe_member_sha256(old_path) == entry["sha256"]:
            return "already", "duplicate already restored"
        return "refuse", "old name already exists with different content"
    return "restore", "rebuild from the correctly named archive"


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


def write_zip_atomic(destination, member_name, data, mode=None):
    """Write a one-member ZIP to destination via a temp file in the same dir."""
    directory = os.path.dirname(destination) or "."
    handle, temp_path = tempfile.mkstemp(
        prefix="." + os.path.basename(destination) + ".",
        suffix=".tmp",
        dir=directory,
    )
    os.close(handle)
    try:
        with zipfile.ZipFile(temp_path, "w", zipfile.ZIP_DEFLATED) as archive:
            archive.writestr(member_name, data)
        if mode is not None:
            os.chmod(temp_path, mode)
        os.replace(temp_path, destination)
    except BaseException:
        try:
            os.unlink(temp_path)
        except OSError:
            pass
        raise


def restore_entry(entry, set_dir):
    """Perform one planned restore; the caller has already validated it."""
    old_path = os.path.join(set_dir, entry["old"])
    new_path = os.path.join(set_dir, entry["new"] + ".zip")
    if entry["action"] == "rename":
        os.replace(new_path, old_path)
        return
    member_name, data = read_single_member(new_path)
    if hashlib.sha256(data).hexdigest() != entry["sha256"]:
        raise ManifestError(
            f"{os.path.basename(new_path)} changed after planning; refusing to rebuild"
        )
    mode = os.stat(new_path).st_mode & 0o777
    write_zip_atomic(old_path, member_name, data, mode=mode)


def run(manifest, set_dir, quarantine=None, apply=False, restore=False):
    """Plan every entry, optionally apply, and return the result counts."""
    if not os.path.isdir(set_dir):
        raise SystemExit(f"set directory {set_dir} does not exist")
    if restore:
        results = {"restore": [], "already": [], "refuse": []}
        for entry in manifest["entries"]:
            state, detail = plan_restore_entry(entry, set_dir)
            results[state].append({"entry": entry, "detail": detail})
            if state == "restore" and apply:
                restore_entry(entry, set_dir)
        return results

    results = {"apply": [], "already": [], "refuse": []}
    for entry in manifest["entries"]:
        state, detail = plan_entry(entry, set_dir, quarantine)
        results[state].append({"entry": entry, "detail": detail})
        if state == "apply" and apply:
            apply_entry(entry, set_dir, quarantine)
    return results


def format_results(results, stream=None):
    stream = sys.stdout if stream is None else stream
    for state in STATE_ORDER:
        rows = results.get(state)
        if rows is None:
            continue
        print(f"{state}: {len(rows)}", file=stream)
        for item in rows:
            entry = item["entry"]
            print(f"  {entry['old']}  [{entry['action']}]  {item['detail']}", file=stream)


def format_provenance(set_dir, manifest, stream=None):
    stream = sys.stdout if stream is None else stream
    print(f"set: {set_dir}", file=stream)
    recorded = manifest.get("set")
    if recorded:
        print(f"manifest set (provenance): {recorded}", file=stream)


def build_parser():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--manifest", default=DEFAULT_MANIFEST)
    parser.add_argument(
        "--set",
        dest="set_dir",
        help=f"No-Intro ZIP directory (default: ${SET_ENV})",
    )
    parser.add_argument(
        "--allow-set-mismatch",
        action="store_true",
        help="allow a set directory other than the manifest's recorded path",
    )
    parser.add_argument(
        "--quarantine",
        help="directory that receives retired duplicates (required for retire actions)",
    )
    parser.add_argument(
        "--apply",
        action="store_true",
        help="perform the moves (forward or --restore); default is a dry run",
    )
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument(
        "--check",
        action="store_true",
        help="explicit dry run (the default); kept for the brief's vocabulary",
    )
    mode.add_argument(
        "--restore",
        action="store_true",
        help="undo the manifest instead of applying it (dry run unless --apply)",
    )
    return parser


def main(argv=None):
    args = build_parser().parse_args(argv)
    if args.apply and args.check:
        raise SystemExit("--apply and --check are mutually exclusive")
    manifest = load_manifest(args.manifest)
    set_dir = resolve_set_dir(args.set_dir, manifest)
    check_set_dir(set_dir, manifest, allow_mismatch=args.allow_set_mismatch)
    format_provenance(set_dir, manifest)
    results = run(
        manifest,
        set_dir,
        args.quarantine,
        apply=args.apply,
        restore=args.restore,
    )
    format_results(results)
    if results["refuse"]:
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())