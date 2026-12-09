#!/usr/bin/env python3
"""Validate the No-Intro SNES set and the accuracy ledger against the DAT.

The SNES campaign partitions games by the No-Intro region tag in the title,
and every ledger row's SHA-256 was computed from a ZIP member. Neither was
ever checked against the authoritative DAT, so a mislabelled archive would
move a game into the wrong region without anyone noticing. This tool hashes
every archive once, then answers three questions from that record:

* does each ZIP's content exist in the DAT, and under which name?
* which DAT entries have no local archive?
* does every ledger row's SHA-256 and title match the archive it claims?

"What the DAT says the file is called" is the ``rom ( name ... )`` value, not
the ``game ( name ... )`` value: the game name is not unique in this DAT
(``16 BIT XMAS 2011 - Christmas Craze (World)`` names two different dumps) and
drops the ``(Alt)``/``(Aftermarket)`` tags the ZIP filenames carry. The ROM
name is the per-file identity, so the ZIP stem is compared with the ROM name
stem, both without the ``.zip``/``.sfc`` extension.

Hashing (~10 GB of reads) is separated from classification: ``scan`` writes a
JSON record of sizes and hashes, ``report`` classifies from that record and
never touches the archives again. A scan can be split with ``--shard I/N`` and
the shard files merged by passing several ``--results``.

The DAT is clrmamepro text, not XML, so it is read by a small tokenizer and a
recursive parser (``parse_dat``) rather than an XML library.

Usage::

    python3 tools/snes-accuracy/dat_scan.py scan --out "$WORK/scan-0.json" --shard 0/4
    python3 tools/snes-accuracy/dat_scan.py report --results "$WORK"/scan-*.json

The DAT file and the ROM set are read-only inputs; nothing here writes to the
set, the DAT or the ledger.
"""

from __future__ import annotations

import argparse
import glob
import hashlib
import json
import os
import re
import sys
import zipfile
import zlib
from dataclasses import dataclass

import regions

DEFAULT_DAT = "/var/home/Lordra/.cache/no-intro/snes-metadat.dat"
DEFAULT_SET = regions.DEFAULT_ROM_DIR
_REPO_ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
DEFAULT_LEDGER = os.path.join(_REPO_ROOT, "compatibility", "accuracy-snes.jsonl")

# Recorded in every report so a later scan can tell which DAT it used.
DAT_SOURCE = "https://github.com/libretro/libretro-database metadat/no-intro/"

_HEX = {
    "crc": (8, re.compile(r"^[0-9A-Fa-f]{8}$")),
    "md5": (32, re.compile(r"^[0-9A-Fa-f]{32}$")),
    "sha1": (40, re.compile(r"^[0-9A-Fa-f]{40}$")),
}

_TOKEN_RE = re.compile(
    r'(?P<open>\()|(?P<close>\))|"(?P<quoted>(?:[^"\\]|\\.)*)"|(?P<word>[^\s()"]+)'
)
_ESCAPE_RE = re.compile(r"\\(.)")


class DatError(ValueError):
    """The DAT is not the clrmamepro shape this tool understands."""


class ZipSetError(ValueError):
    """A ZIP in the set is not the single-member shape the set promises."""


@dataclass(frozen=True)
class DatEntry:
    """One ``rom`` entry, keyed by the game block it belongs to."""

    game: str
    name: str
    size: int
    crc32: str
    md5: str
    sha1: str
    region: str

    @property
    def stem(self) -> str:
        return os.path.splitext(self.name)[0]

    @property
    def tag_region(self) -> str:
        """Release region from the ROM name tag, as the campaign partitions."""
        return regions.release_region(self.stem)


def tokenize(text: str):
    """Split clrmamepro text into (kind, value) tokens.

    Kinds are ``open``, ``close`` and ``word``. A quoted string becomes one
    ``word`` token with the quotes removed and backslash escapes unwrapped, so
    a name containing parentheses or spaces stays a single value.
    """
    tokens = []
    pos = 0
    length = len(text)
    while pos < length:
        match = _TOKEN_RE.match(text, pos)
        if match is None:
            if text[pos].isspace():
                pos += 1
                continue
            raise DatError(f"unexpected character {text[pos]!r} at offset {pos}")
        pos = match.end()
        if match.group("open") is not None:
            tokens.append(("open", None))
        elif match.group("close") is not None:
            tokens.append(("close", None))
        elif match.group("word") is not None:
            tokens.append(("word", match.group("word")))
        else:
            tokens.append(("word", _ESCAPE_RE.sub(r"\1", match.group("quoted"))))
    return tokens


def _parse_value(tokens, i):
    if i >= len(tokens):
        raise DatError("unexpected end of DAT while reading a value")
    kind, value = tokens[i]
    if kind == "open":
        return _parse_items(tokens, i + 1)
    if kind == "close":
        raise DatError("unexpected ')' where a value was expected")
    return value, i + 1


def _parse_items(tokens, i):
    items = []
    while True:
        if i >= len(tokens):
            raise DatError("unterminated block at end of DAT")
        kind, value = tokens[i]
        if kind == "close":
            return items, i + 1
        if kind != "word":
            raise DatError(f"expected a key inside a block, found {kind!r}")
        nested, i = _parse_value(tokens, i + 1)
        items.append((value, nested))


def _number(text: str, what: str) -> int:
    value = text.strip()
    try:
        return int(value, 16) if value.lower().startswith("0x") else int(value, 10)
    except ValueError:
        raise DatError(f"{what} {text!r} is not a decimal or 0x number") from None


def _digest(text: str, field: str) -> str:
    width, pattern = _HEX[field]
    value = text.strip()
    if not pattern.match(value):
        raise DatError(f"{field} {text!r} is not {width} hex digits")
    return value.lower()


def _entry_from_rom(items, game: str, region: str) -> DatEntry:
    fields = {}
    for key, value in items:
        if isinstance(value, str):
            fields.setdefault(key, value)
    missing = [key for key in ("name", "size", "crc", "md5", "sha1") if key not in fields]
    if missing:
        raise DatError(f"rom in game {game!r} is missing {', '.join(missing)}")
    return DatEntry(
        game=game,
        name=fields["name"],
        size=_number(fields["size"], "size"),
        crc32=_digest(fields["crc"], "crc"),
        md5=_digest(fields["md5"], "md5"),
        sha1=_digest(fields["sha1"], "sha1"),
        region=region,
    )


def parse_dat(text: str):
    """Parse clrmamepro text into (header dict, [DatEntry])."""
    tokens = tokenize(text)
    header = {}
    entries = []
    i = 0
    while i < len(tokens):
        kind, key = tokens[i]
        if kind != "word":
            raise DatError(f"expected a top-level key, found {kind!r}")
        value, i = _parse_value(tokens, i + 1)
        if key == "clrmamepro":
            if not isinstance(value, list):
                raise DatError("clrmamepro header is not a block")
            header = {k: v for k, v in value if isinstance(v, str)}
        elif key == "game":
            if not isinstance(value, list):
                raise DatError(f"game {key!r} is not a block")
            game_name = None
            region = ""
            rom_blocks = []
            for field, field_value in value:
                if field == "name" and isinstance(field_value, str):
                    game_name = field_value
                elif field == "region" and isinstance(field_value, str):
                    region = field_value
                elif field == "rom":
                    if not isinstance(field_value, list):
                        raise DatError(f"rom in game {game_name!r} is not a block")
                    rom_blocks.append(field_value)
            if not rom_blocks:
                raise DatError(f"game {game_name!r} has no rom entry")
            for rom in rom_blocks:
                entries.append(_entry_from_rom(rom, game_name, region))
    if not entries:
        raise DatError("no game entries found; this does not look like a DAT")
    return header, entries


def read_dat(path: str):
    """Read and parse a DAT file, returning (header, entries, sha256, size)."""
    with open(path, "rb") as handle:
        raw = handle.read()
    try:
        text = raw.decode("utf-8-sig")
    except UnicodeDecodeError as error:
        raise DatError(f"{path} is not UTF-8: {error}") from error
    header, entries = parse_dat(text)
    return header, entries, hashlib.sha256(raw).hexdigest(), len(raw)


class DatIndex:
    """SHA-1 and ROM-name lookups over a parsed DAT."""

    def __init__(self, entries):
        self.entries = list(entries)
        self.by_sha1 = {}
        for entry in self.entries:
            self.by_sha1.setdefault(entry.sha1, []).append(entry)

    def classify(self, zip_stem: str, sha1: str):
        """Classify one archive against the DAT.

        Returns a dict with ``status`` in ``exact``/``renamed``/``not_in_dat``
        and, when matched, the DAT entry and its candidates. A ``renamed``
        match also says whether the only difference is letter case, because
        that cannot move a game between regions and should not be reported as
        if it might.
        """
        matches = self.by_sha1.get((sha1 or "").lower())
        if not matches:
            return {"status": "not_in_dat"}
        exact = [entry for entry in matches if entry.stem == zip_stem]
        if exact:
            return {
                "status": "exact",
                "dat": exact[0],
                "candidates": [entry.stem for entry in matches],
            }
        entry = matches[0]
        return {
            "status": "renamed",
            "dat": entry,
            "candidates": [entry.stem for entry in matches],
            "case_only": entry.stem.lower() == zip_stem.lower(),
        }


def analyse_zip(path: str):
    """Hash the single member of a ZIP into a scan record."""
    with zipfile.ZipFile(path) as archive:
        members = [info for info in archive.infolist() if not info.is_dir()]
        if len(members) != 1:
            raise ZipSetError(
                f"{os.path.basename(path)} holds {len(members)} members; "
                "the No-Intro set is one ROM per archive"
            )
        member = members[0]
        data = archive.read(member)
    return {
        "zip": os.path.basename(path),
        "member": member.filename,
        "size": len(data),
        "crc32": format(zlib.crc32(data) & 0xFFFFFFFF, "08x"),
        "md5": hashlib.md5(data).hexdigest(),
        "sha1": hashlib.sha1(data).hexdigest(),
        "sha256": hashlib.sha256(data).hexdigest(),
    }


def zip_paths(set_dir: str):
    """The set's ZIPs in a stable order, so shards are deterministic."""
    return sorted(glob.glob(os.path.join(set_dir, "*.zip")))


def shard_of(paths, index: int, count: int):
    if count < 1:
        raise ValueError("shard count must be at least 1")
    if not 0 <= index < count:
        raise ValueError(f"shard index {index} is outside 0..{count - 1}")
    return list(paths[index::count])


def _stem(filename: str) -> str:
    base = os.path.basename(filename)
    return base[:-4] if base.lower().endswith(".zip") else base


def cross_check(ledger_rows, records):
    """Check ledger SHA-256 and title against the scanned archive set."""
    by_sha = {}
    for record in records:
        by_sha.setdefault(record["sha256"], []).append(record)
    no_sha = []
    unknown_sha = []
    title_mismatch = []
    for row in ledger_rows:
        sha = row.get("sha256")
        title = row.get("title") or ""
        if not sha:
            no_sha.append(row)
            continue
        hits = by_sha.get(sha)
        if not hits:
            unknown_sha.append(row)
            continue
        if not any(_stem(hit["zip"]) == title for hit in hits):
            title_mismatch.append(
                {"row": row, "zips": sorted(_stem(hit["zip"]) for hit in hits)}
            )
    return {
        "rows": len(ledger_rows),
        "unique_sha256": len({row.get("sha256") for row in ledger_rows if row.get("sha256")}),
        "no_sha": no_sha,
        "unknown_sha": unknown_sha,
        "title_mismatch": title_mismatch,
    }


@dataclass
class ScanSummary:
    exact: int = 0
    renamed: int = 0
    renamed_case_only: int = 0
    not_in_dat: int = 0
    total: int = 0

    def as_dict(self):
        return {
            "total": self.total,
            "exact": self.exact,
            "renamed": self.renamed,
            "renamed_case_only": self.renamed_case_only,
            "not_in_dat": self.not_in_dat,
        }


def classify_records(records, index: DatIndex):
    """Attach a classification and region implication to every scan record."""
    classified = []
    summary = ScanSummary(total=len(records))
    used_sha1 = set()
    for record in records:
        result = index.classify(_stem(record["zip"]), record["sha1"])
        record = dict(record)
        record["status"] = result["status"]
        if result["status"] == "exact":
            summary.exact += 1
        elif result["status"] == "renamed":
            summary.renamed += 1
            if result["case_only"]:
                summary.renamed_case_only += 1
            entry = result["dat"]
            record["dat_name"] = entry.stem
            record["dat_game"] = entry.game
            record["dat_region_field"] = entry.region
            record["region_before"] = regions.release_region(_stem(record["zip"]))
            record["region_after"] = entry.tag_region
            record["case_only"] = result["case_only"]
        else:
            summary.not_in_dat += 1
        if result["status"] != "not_in_dat":
            used_sha1.add(result["dat"].sha1)
        classified.append(record)
    missing = [entry for entry in index.entries if entry.sha1 not in used_sha1]
    return classified, summary, missing


def region_label(tag_region: str, dat_region: str) -> str:
    """Render a region, naming the DAT's region field when the tag has none.

    ``regions.RELEASE_REGIONS`` is the campaign's partition key and has no
    entry for Peru, Scandinavia or Latin America, so a correctly named archive
    can still land in ``Unknown``. Printing the DAT field next to it keeps the
    truth visible without pretending the partition knows the region.
    """
    if tag_region != "Unknown" or not dat_region:
        return tag_region
    return f"Unknown (DAT: {dat_region})"


def ledger_region_disagreements(ledger_rows, records, index: DatIndex):
    """Ledger rows whose title's region tag disagrees with the DAT's name.

    This is the defect the scan exists to find: the archive is mislabelled, so
    the row was scheduled under the wrong region even though its content is
    known.
    """
    by_sha = {}
    for record in records:
        by_sha.setdefault(record["sha256"], []).append(record)
    findings = []
    for row in ledger_rows:
        title = row.get("title") or ""
        hits = by_sha.get(row.get("sha256") or "")
        if not hits:
            continue
        for hit in hits:
            result = index.classify(_stem(hit["zip"]), hit["sha1"])
            if result["status"] != "renamed":
                continue
            entry = result["dat"]
            # Letter case cannot move a game between regions; a case-only
            # rename would otherwise show up as "Unknown -> Region".
            if result["case_only"]:
                break
            before = regions.release_region(title)
            after = entry.tag_region
            if before != after:
                findings.append(
                    {
                        "title": title,
                        "zip": hit["zip"],
                        "dat_name": entry.stem,
                        "region_before": before,
                        "region_after": after,
                        "dat_region": entry.region,
                        "case_only": result["case_only"],
                    }
                )
                break
    return findings


def not_in_dat_tag_classes(records):
    """Group unmatched archives by the non-region tags their names carry.

    This reports what the names say (aftermarket, unlicensed, beta, ...) and
    does not guess why a title is absent from this DAT version.
    """
    counts = {}
    for record in records:
        if record["status"] != "not_in_dat":
            continue
        tags = re.findall(r"\(([^)]*)\)", _stem(record["zip"]))
        labels = []
        for tag in tags:
            for part in tag.split(","):
                part = part.strip()
                if part in regions.RELEASE_REGIONS:
                    continue
                if re.match(
                    r"^(Unl|Pirate|Beta|Proto|Demo|Aftermarket|Sample|BIOS)", part
                ):
                    labels.append(part)
        key = ", ".join(labels) if labels else "(no marker tag)"
        counts[key] = counts.get(key, 0) + 1
    return dict(sorted(counts.items(), key=lambda item: (-item[1], item[0])))


def load_results(paths):
    """Merge scan JSON files, refusing mismatched DAT versions or duplicates."""
    records = []
    errors = []
    dat = None
    seen = set()
    for path in paths:
        with open(path, encoding="utf-8") as handle:
            payload = json.load(handle)
        meta = payload.get("dat", {})
        if dat is None:
            dat = meta
        elif (meta.get("sha256"), meta.get("version")) != (
            dat.get("sha256"),
            dat.get("version"),
        ):
            raise SystemExit(
                f"{path} was scanned against DAT {meta.get('version')} "
                f"({meta.get('sha256')}), not {dat.get('version')} ({dat.get('sha256')})"
            )
        for record in payload.get("records", []):
            key = record["zip"]
            if key in seen:
                raise SystemExit(f"{key} appears in more than one shard result")
            seen.add(key)
            records.append(record)
        errors.extend(payload.get("errors", []))
    return dat, records, errors


def ledger_renamed_rows(ledger_rows, records, index: DatIndex):
    """Count ledger rows whose archive name differs from the DAT's name."""
    by_sha = {}
    for record in records:
        by_sha.setdefault(record["sha256"], []).append(record)
    count = 0
    for row in ledger_rows:
        for hit in by_sha.get(row.get("sha256") or "", ()):
            if index.classify(_stem(hit["zip"]), hit["sha1"])["status"] == "renamed":
                count += 1
                break
    return count


def format_report(dat, records, errors, ledger_rows, index, stream=None):
    """Print the scan table, the renamed list and the ledger failures."""
    stream = stream or sys.stdout
    classified, summary, missing = classify_records(records, index)
    check = cross_check(ledger_rows, records) if ledger_rows is not None else None
    findings = ledger_region_disagreements(ledger_rows or [], records, index)
    renamed_rows = ledger_renamed_rows(ledger_rows or [], records, index)
    tag_counts = not_in_dat_tag_classes(classified)

    print(f"DAT: {dat.get('name', '?')} version {dat.get('version', '?')}", file=stream)
    print(
        f"     sha256 {dat.get('sha256')} ({dat.get('bytes', '?')} bytes)",
        file=stream,
    )
    print(f"     source {dat.get('source', DAT_SOURCE)}", file=stream)
    print(
        f"     {len(index.entries)} rom entries, {len(index.by_sha1)} distinct SHA-1",
        file=stream,
    )
    print(file=stream)
    print(f"Archives scanned: {summary.total} (+{len(errors)} unreadable)", file=stream)
    print(f"  exact            {summary.exact}", file=stream)
    print(
        f"  renamed          {summary.renamed} "
        f"(of which case-only {summary.renamed_case_only})",
        file=stream,
    )
    print(f"  not_in_dat       {summary.not_in_dat}", file=stream)
    print(f"  DAT entries with no local archive: {len(missing)}", file=stream)
    if errors:
        print(f"  unreadable archives: {len(errors)}", file=stream)
    print(file=stream)

    renamed = [record for record in classified if record["status"] == "renamed"]
    moves = [record for record in renamed if record["region_before"] != record["region_after"]]
    if renamed:
        print(
            f"Renamed archives ({len(renamed)}, of which {len(moves)} move region):",
            file=stream,
        )
        for record in sorted(renamed, key=lambda item: item["zip"]):
            marker = " [case only]" if record.get("case_only") else ""
            after = region_label(record["region_after"], record.get("dat_region_field", ""))
            print(
                f"  {record['zip']}  ->  {record['dat_name']}  "
                f"[{record['region_before']} -> {after}]{marker}",
                file=stream,
            )
        print(file=stream)

    if findings:
        print(
            f"Ledger rows whose region tag disagrees with the DAT ({len(findings)}):",
            file=stream,
        )
        for finding in sorted(findings, key=lambda item: item["title"]):
            marker = " [case only]" if finding["case_only"] else ""
            after = region_label(finding["region_after"], finding.get("dat_region", ""))
            print(
                f"  {finding['title']}  ->  {finding['dat_name']}  "
                f"[{finding['region_before']} -> {after}]{marker}",
                file=stream,
            )
        print(file=stream)

    if check is not None:
        print(
            f"Ledger: {check['rows']} rows, {check['unique_sha256']} distinct SHA-256",
            file=stream,
        )
        print(
            f"  rows backed by a renamed archive: {renamed_rows} "
            f"({len(findings)} of them change region)",
            file=stream,
        )
        print(f"  rows with no SHA-256 recorded: {len(check['no_sha'])}", file=stream)
        for row in check["no_sha"]:
            print(f"    {row.get('title')!r}", file=stream)
        print(
            f"  rows whose SHA-256 is not in the set: {len(check['unknown_sha'])}",
            file=stream,
        )
        for row in check["unknown_sha"]:
            print(f"    {row.get('title')!r} sha256={row.get('sha256')}", file=stream)
        print(
            "  rows whose title is not the matched archive's name: "
            f"{len(check['title_mismatch'])}",
            file=stream,
        )
        for item in check["title_mismatch"]:
            print(f"    {item['row'].get('title')!r} -> {item['zips']}", file=stream)
        print(file=stream)

    if tag_counts:
        print("not_in_dat archives by name marker:", file=stream)
        for label, count in tag_counts.items():
            print(f"  {count:5d}  {label}", file=stream)
        print(file=stream)

    if missing:
        print(
            f"First 20 DAT entries with no local archive (of {len(missing)}):",
            file=stream,
        )
        for entry in missing[:20]:
            print(f"  {entry.stem}  [{entry.region or '?'}]", file=stream)
        print(file=stream)

    return {
        "dat": dat,
        "summary": summary.as_dict(),
        "renamed": renamed,
        "missing_from_local": [
            {
                "name": entry.stem,
                "region": entry.tag_region or entry.region,
                "sha1": entry.sha1,
            }
            for entry in missing
        ],
        "ledger": check,
        "ledger_renamed_rows": renamed_rows,
        "ledger_region_disagreements": findings,
        "not_in_dat_tag_classes": tag_counts,
        "errors": errors,
    }


def build_parser():
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="command", required=True)

    scan = sub.add_parser("scan", help="hash one shard of the set into a JSON record")
    scan.add_argument("--dat", default=DEFAULT_DAT)
    scan.add_argument("--set", dest="set_dir", default=DEFAULT_SET)
    scan.add_argument("--out", required=True)
    scan.add_argument("--shard", default="0/1", help="I/N, default 0/1")

    report = sub.add_parser("report", help="classify scan results and check the ledger")
    report.add_argument("--dat", default=DEFAULT_DAT)
    report.add_argument("--results", nargs="+", required=True)
    report.add_argument("--ledger", default=DEFAULT_LEDGER)
    report.add_argument("--json-out")
    return parser


def main(argv=None):
    args = build_parser().parse_args(argv)

    if args.command == "scan":
        index_text, count_text = (args.shard.split("/", 1) + ["1"])[:2]
        index, count = int(index_text), int(count_text)
        header, entries, sha256, size = read_dat(args.dat)
        records = []
        errors = []
        for path in shard_of(zip_paths(args.set_dir), index, count):
            try:
                record = analyse_zip(path)
            except (ZipSetError, zipfile.BadZipFile, OSError) as error:
                errors.append(
                    {
                        "zip": os.path.basename(path),
                        "error": str(error),
                        "shard": args.shard,
                    }
                )
                continue
            record["shard"] = args.shard
            records.append(record)
        payload = {
            "dat": {
                "path": args.dat,
                "name": header.get("name", ""),
                "version": header.get("version", ""),
                "sha256": sha256,
                "bytes": size,
                "source": DAT_SOURCE,
                "entries": len(entries),
            },
            "set": args.set_dir,
            "shard": args.shard,
            "records": records,
            "errors": errors,
        }
        with open(args.out, "w", encoding="utf-8") as handle:
            json.dump(payload, handle, indent=1)
            handle.write("\n")
        print(f"{args.out}: {len(records)} archives, {len(errors)} errors")
        return 0

    header, entries, sha256, size = read_dat(args.dat)
    dat = {
        "path": args.dat,
        "name": header.get("name", ""),
        "version": header.get("version", ""),
        "sha256": sha256,
        "bytes": size,
        "source": DAT_SOURCE,
        "entries": len(entries),
    }
    index = DatIndex(entries)
    scanned_dat, records, errors = load_results(sorted(args.results))
    if scanned_dat:
        for key in ("sha256", "version"):
            if scanned_dat.get(key) and scanned_dat.get(key) != dat.get(key):
                raise SystemExit(
                    f"scan results were made against DAT {scanned_dat.get('version')} "
                    f"({scanned_dat.get('sha256')}), not the DAT on disk "
                    f"({dat.get('version')}, {sha256})"
                )
    ledger_rows = None
    if args.ledger and os.path.exists(args.ledger):
        ledger_rows = regions.load_ledger(args.ledger)
    elif args.ledger:
        print(f"ledger {args.ledger} not found; skipping the ledger check", file=sys.stderr)
    report = format_report(dat, records, errors, ledger_rows, index)
    if args.json_out:
        classified, _, _ = classify_records(records, index)
        report["archives"] = classified
        with open(args.json_out, "w", encoding="utf-8") as handle:
            json.dump(report, handle, indent=1)
            handle.write("\n")
        print(f"wrote {args.json_out}")
    return 0


if __name__ == "__main__":
    sys.exit(main())