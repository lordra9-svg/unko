#!/usr/bin/env python3
"""Partition the SNES below-100 ledger by release region.

The owner's campaign works the SNES backlog one release region at a time, USA
first. This tool is the partition step shared by every region pass: it answers
"how many unique contents in this region are below 100, how many are in policy,
and which rows does the runner take" without rewriting the ledger.

Two different "regions" appear in this harness and they must not be conflated:

* **Release region** - the No-Intro title tag (``(Japan)``, ``(USA)``,
  ``(Europe)``, ``(World)`` ...). This is the scheduling partition. It is read
  from the title because the cartridge header cannot express it: the header
  country is a video-timing field with no "World", and for the measured
  below-100 rows that do carry a recorded country it disagrees with the release
  tag on 15 of 106 contents (World-tagged homebrew with a Japan/Germany/USA
  header, Europe-tagged re-releases with a Japan header). The 2026-12-09
  partition table (Japan 174, USA 131, Europe 71, World 50, ...) is the title
  tag, and 69 of the 80 USA-tagged eligible contents have no header country in
  the ledger at all, so a header-first key would silently drop them.
* **Video region** - NTSC or PAL, decoded from the header country by
  ``region.region_for_country`` (reused here, not reimplemented) and used by
  ``run.py`` to pin ``ARES_REGION`` and pick the crop. The title tag is only a
  fallback for rows whose header country is missing or literally "Unknown";
  a header country always wins.

A multi-region tag such as ``(USA, Europe)`` or ``(Japan, USA)`` is assigned to
its first recognised region (USA and Japan respectively), matching the
2026-12-09 counts. That is the only rule that reproduces the USA set the owner
measured.

Policy: the exclusion regex is the NES scan's, copied from
``tools/ares-nes-accuracy/build_shortfall.py`` (``IGNORED``) with the same
campaign intent - unlicensed, pirate, beta, BIOS, aftermarket, prototype and
demo dumps are not part of the walk-through. ``test_regions.py`` compares this
copy with that file so the two scans cannot drift silently.

Usage::

    # the region table plus the eligible list for every region
    python3 tools/snes-accuracy/regions.py --report

    # only one region's detail
    python3 tools/snes-accuracy/regions.py --report --region USA

    # the USA runner worklist (resolves missing paths from the No-Intro set)
    python3 tools/snes-accuracy/regions.py --region USA \
        --write-worklist "$WORK/usa.jsonl"
"""

from __future__ import annotations

import argparse
import json
import os
import re
import sys

import region as region_mod

# Copied from tools/ares-nes-accuracy/build_shortfall.py (IGNORED). Origin:
# the NES shortfall scan's campaign policy. Keep this byte-identical to that
# literal; test_regions.py reads it from build_shortfall.py and fails on drift.
IGNORED = re.compile(
    r'(\((?:Unl|Pirate|Beta|Bios|Aftermarket|Proto|Demo)[^)]*\)|\[(?:BIOS|Bios)\])',
    re.I,
)

# No-Intro release tags, in the order they are shown in the report. Tags not in
# this set (Rev 1, En, NP, Program, ...) are not release regions.
RELEASE_REGIONS = (
    "Japan",
    "USA",
    "Europe",
    "World",
    "Australia",
    "Germany",
    "France",
    "Spain",
    "Italy",
    "Netherlands",
    "Sweden",
    "Finland",
    "Denmark",
    "Norway",
    "Korea",
    "China",
    "Brazil",
    "Canada",
    "Hong Kong",
    "Taiwan",
    "Russia",
    # Added 2026-12-09 from the DAT scan: Peru is a tag in the 2026.11.14 DAT
    # (nine Peruvian pirate dumps); Scandinavia and Latin America are No-Intro
    # tags the ledger has used. Without these, a correctly named archive lands
    # in Unknown.
    "Peru",
    "Scandinavia",
    "Latin America",
)
UNKNOWN_REGION = "Unknown"

# Title-tag fallback for the *video* region when the header country is absent
# or "Unknown". World is 60 Hz on the No-Intro set unless the title says
# otherwise; 240p Test Suite's own (NTSC)/(PAL) tags are separate words and do
# not reach this table, so the header still decides those ROMs.
PAL_TITLE_REGIONS = frozenset(
    {
        "Europe",
        "Australia",
        "Germany",
        "France",
        "Spain",
        "Italy",
        "Netherlands",
        "Sweden",
        "Finland",
        "Denmark",
        "Norway",
        "China",
        "Russia",
        # Scandinavia is PAL; Peru and Latin America are NTSC.
        "Scandinavia",
    }
)

_TAG = re.compile(r"\(([^)]*)\)")
DEFAULT_ROM_DIR = os.environ.get(
    "UNKO_SNES_DIR",
    "/var/home/Lordra/ai/refs/Minerva_Myrient/No-Intro/"
    "Nintendo - Super Nintendo Entertainment System",
)


def load_ledger(path):
    """Read a JSONL ledger, skipping blank lines."""
    rows = []
    with open(path, encoding="utf-8") as handle:
        for line in handle:
            line = line.strip()
            if line:
                rows.append(json.loads(line))
    return rows


def title_tags(title):
    """Return the parenthesised tags of a No-Intro title, in order."""
    return _TAG.findall(title or "")


def release_region(title):
    """Return the release region from a No-Intro title.

    The first parenthesised tag that names a release region wins; a
    comma-separated tag is scanned left to right, so ``(USA, Europe)`` is USA
    and ``(Japan, USA)`` is Japan. Titles without a recognised tag are
    ``Unknown`` rather than guessed.
    """
    for tag in title_tags(title):
        for part in tag.split(","):
            part = part.strip()
            if part in RELEASE_REGIONS:
                return part
    return UNKNOWN_REGION


def video_region(title, country=None):
    """Return "NTSC"/"PAL" for a row, preferring the header country.

    ``region.region_for_country`` is the single decoder; the title tag is a
    documented fallback only when the header country is missing or literally
    "Unknown". Returns None when neither source can decide.
    """
    country = (country or "").strip()
    if country and country.lower() != "unknown":
        return region_mod.region_for_country(country)
    release = release_region(title)
    if release == UNKNOWN_REGION:
        return None
    return "PAL" if release in PAL_TITLE_REGIONS else "NTSC"


def score(row):
    """Return the numeric video percentage, or None when unscored."""
    value = row.get("video_pct")
    if isinstance(value, (int, float)) and not isinstance(value, bool):
        return value
    return None


def is_ignored(row):
    """True when the title tag puts the dump outside the campaign policy."""
    return bool(IGNORED.search(row.get("title") or ""))


def dedupe_contents(rows):
    """Collapse byte-identical rows to one representative per SHA-256.

    ``rows`` must already be the below-100, status-ok population. A group is
    represented by an eligible row when one exists (so a policy-eligible dump
    is never hidden by an ignored re-release), then by the lowest score, then
    by title, so a failure cannot disappear into a higher-scoring duplicate.
    Rows without a SHA-256 are kept individually.
    """
    by_sha = {}
    anonymous = []
    for row in rows:
        sha = row.get("sha256")
        if not sha:
            anonymous.append(row)
            continue
        by_sha.setdefault(sha, []).append(row)

    def rank(row):
        value = score(row)
        return (
            1 if is_ignored(row) else 0,
            value if value is not None else float("inf"),
            str(row.get("title") or ""),
        )

    return [min(group, key=rank) for group in by_sha.values()] + anonymous


def below_population(rows):
    """status ok, numeric video_pct below 100, one row per unique content."""
    below = [
        row
        for row in rows
        if row.get("status") == "ok"
        and score(row) is not None
        and score(row) < 100
    ]
    return dedupe_contents(below)


def partition(rows):
    """Group the below-100 population by release region.

    Returns ``{region: {"below": [...], "eligible": [...], "ignored": [...]}}``
    with regions in ``RELEASE_REGIONS`` order and ``Unknown`` last. Only the
    eligible list is the worklist; ignored rows are reported, not dropped.
    """
    groups = {}
    for row in below_population(rows):
        groups.setdefault(release_region(row.get("title")), []).append(row)
    ordered = {}
    for name in list(RELEASE_REGIONS) + [UNKNOWN_REGION]:
        members = groups.get(name)
        if not members:
            continue
        members.sort(key=lambda row: (-(score(row) or 0.0), str(row.get("title"))))
        eligible = [row for row in members if not is_ignored(row)]
        ignored = [row for row in members if is_ignored(row)]
        ordered[name] = {
            "below": members,
            "eligible": eligible,
            "ignored": ignored,
        }
    return ordered


def resolve_path(row, rom_dir):
    """Return a path to the ROM zip, falling back to ``<title>.zip``."""
    path = row.get("path")
    if path and os.path.exists(path):
        return path
    if rom_dir and row.get("title"):
        candidate = os.path.join(rom_dir, row["title"] + ".zip")
        if os.path.exists(candidate):
            return candidate
    return None


def worklist_rows(rows, rom_dir):
    """Turn eligible ledger rows into runner manifest rows.

    ``run.py`` only needs ``system``/``format``/``title``/``path``; the other
    fields keep the measurement attributable to a ledger row. A row whose ROM
    zip cannot be found is still written, with ``path`` left absent, so the
    runner reports it instead of the worklist silently shrinking.
    """
    manifest = []
    for row in rows:
        item = {
            "system": "snes",
            "format": "SNES",
            "title": row.get("title"),
            "sha256": row.get("sha256"),
            "release_region": release_region(row.get("title")),
            "video_region": video_region(row.get("title"), row.get("country")),
            "ledger_video_pct": score(row),
            "ledger_tested": row.get("tested"),
        }
        path = resolve_path(row, rom_dir)
        if path:
            item["path"] = path
        manifest.append(item)
    return manifest


def format_report(groups, stream=sys.stdout, detail_region=None):
    """Print the per-region table, then each region's eligible list."""
    header = f"{'region':<12}{'below':>7}{'eligible':>10}{'ignored':>9}"
    print("SNES below-100 unique contents by release region", file=stream)
    print("(policy: NES build_shortfall.py IGNORED title tags excluded)", file=stream)
    print(header, file=stream)
    print("-" * len(header), file=stream)
    totals = {"below": 0, "eligible": 0, "ignored": 0}
    for name, group in groups.items():
        counts = {key: len(group[key]) for key in totals}
        for key in totals:
            totals[key] += counts[key]
        print(
            f"{name:<12}{counts['below']:>7}{counts['eligible']:>10}"
            f"{counts['ignored']:>9}",
            file=stream,
        )
    print("-" * len(header), file=stream)
    print(
        f"{'total':<12}{totals['below']:>7}{totals['eligible']:>10}"
        f"{totals['ignored']:>9}",
        file=stream,
    )

    names = [detail_region] if detail_region is not None else list(groups)
    for name in names:
        group = groups.get(name)
        if group is None:
            print(f"\n{name}: no below-100 contents", file=stream)
            continue
        print(
            f"\n{name}: {len(group['below'])} below, "
            f"{len(group['eligible'])} eligible, {len(group['ignored'])} ignored",
            file=stream,
        )
        for row in group["eligible"]:
            print(
                f"  {score(row):8.3f}  {video_region(row.get('title'), row.get('country'))}"
                f"  {row.get('title')}",
                file=stream,
            )
        for row in group["ignored"]:
            print(f"  [ignored]  {row.get('title')}", file=stream)


def write_worklist(path, rows):
    """Write runner manifest rows as JSONL, creating parent directories."""
    os.makedirs(os.path.dirname(os.path.abspath(path)), exist_ok=True)
    with open(path, "w", encoding="utf-8") as handle:
        for row in rows:
            handle.write(json.dumps(row) + "\n")


def _default_ledger():
    root = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
    return os.path.join(root, "compatibility", "accuracy-snes.jsonl")


def build_parser():
    parser = argparse.ArgumentParser(
        description="Partition the SNES below-100 ledger by release region."
    )
    parser.add_argument(
        "--ledger",
        default=_default_ledger(),
        help="committed ledger to read",
    )
    parser.add_argument(
        "--report", action="store_true", help="print the region table and eligible lists"
    )
    parser.add_argument(
        "--region",
        help="restrict --report detail and --write-worklist to one release region",
    )
    parser.add_argument(
        "--write-worklist",
        metavar="PATH",
        help="write the eligible rows of --region as runner JSONL",
    )
    parser.add_argument(
        "--rom-dir",
        default=DEFAULT_ROM_DIR,
        help="No-Intro directory used to resolve title-only ledger rows",
    )
    return parser


def main(argv=None):
    args = build_parser().parse_args(argv)
    if not args.report and not args.write_worklist:
        raise SystemExit("nothing to do: pass --report and/or --write-worklist")
    if args.write_worklist and not args.region:
        raise SystemExit("--write-worklist needs --region <name>")

    groups = partition(load_ledger(args.ledger))
    if args.report:
        format_report(groups, detail_region=args.region)
    if args.write_worklist:
        group = groups.get(args.region)
        rows = worklist_rows(group["eligible"], args.rom_dir) if group else []
        write_worklist(args.write_worklist, rows)
        missing = sum(1 for row in rows if not row.get("path"))
        print(
            f"wrote {len(rows)} {args.region} rows to {args.write_worklist}"
            + (f" ({missing} without a resolved ROM path)" if missing else ""),
            file=sys.stderr,
        )
    return 0


if __name__ == "__main__":
    sys.exit(main())