# SNES accuracy sample

Runs the first N SNES archives (default: all) through the calibrated ares
capture pipeline and appends one record per game to
`compatibility/accuracy-snes.jsonl`.

```sh
python3 tools/snes-accuracy/run.py 100
```

Per ROM:

- extract the first `.sfc`/`.smc` member and strip a 512-byte copier header
- run `target/release/examples/snes-info` for the frame/audio capture
- run `tools/snes-oracle/ares-capture.sh` at the **same** frame count as unko
  without `ARES_SKIP_POWERON` (ares' first present matches unko frame 0;
  capturing `FRAMES` presents compares unko@N with ares@N, while adding an
  offset compares N against N+2 and collapses every animated screen to 0.000%)
- compare the final RGBA frame with `diff-frame.py` (NTSC/PAL/hires flags)
- compare raw S-DSP PCM with `diff-audio-raw.py`

Coprocessor firmware is resolved from the local ares paths unless overridden
by `UNKO_DSP1_ROM`, `UNKO_DSP2_ROM`, `UNKO_DSP3_ROM`, `UNKO_DSP4_ROM`,
`UNKO_CX4_ROM` or `UNKO_ST018_ROM`; a cartridge declaring one of those chips
without a matching image prints a missing-firmware warning (the capture then
measures a hung core, not a rendering comparison). No firmware is committed.

The cartridge type byte `$03`-`$05` only identifies the NEC DSP family, not
the concrete chip. `run.py` selects the firmware deterministically from the
documented DSP-2/3/4 cartridge identities (SHA-256, with title-prefix fallback
for variants): Dungeon Master (Europe/Japan/Rev 1/USA) is DSP-2 and gets
`dsp2.rom`; SD Gundam GX (Japan) is DSP-3 and gets `dsp3.rom`; Planet's
Champ TG 3000 (Japan) and Top Gear 3000 (Europe/USA) are DSP-4 and get
`dsp4.rom`. Everything else defaults to `dsp1.rom`. The sibling files are
taken from the firmware directory of `DSP1_ROM` (the same directory as the
default local ares path). An explicitly set `UNKO_DSP1_ROM` continues to
override the firmware for every NEC DSP cartridge; a per-chip `UNKO_DSPn_ROM`
overrides that chip only. Selection never probes or scores against ares.

BS-X retail images are themselves the 1 MiB
base-cartridge image and are passed as the ROM; no separate BS-X BIOS path is
needed. The optional BS Memory Pack is attached in `snes-info` through
`BSX_PACK` and is not auto-resolved by `run.py`.

`diff-frame.py` also classifies the compared region as `equal`, `differing`,
`mixed` or `no`. `equal` stays a 100.000 score; `differing` (both blank,
different colours) is recorded as `video_pct: null`, `uniform: "excluded"`
with a `uniform_note`, because a blank screen has no hardware-defined colour;
`mixed` (one blank, one rendering) and `no` are scored normally. A null
`video_pct` means "unscored", not "0%".

## Comparable-frame mode

The default still scores one fixed frame (`--frame-rule last`). That index
measures when the harness looked, not what the emulator drew: a slow-boot title
is blank at 120 frames and a title that fades out is black at 400, which is why
83 of 83 low rows were one-side-blank. `--frame-rule first-both-rendered`
uses `comparable_frame.py` on the two all-frames index streams
(`IDXSEQ_OUT` from `snes-info`, `frame.raw.idxseq` from ares) and selects
the first frame at which neither side is uniform over exactly the pixels
`diff-frame.py` compares. The selection is deterministic and not
score-maximising.

In this mode the row also carries `frame_rule`, `selected_frame`,
`selected_geometry`, `selected_reduction`, `co_rendered_frames`,
`unsupported_frames` and `content_class` (`both-rendered`, `no-content`,
`ours-never-rendered`, `ares-never-rendered`, `no-overlap`,
`hires-unsupported` or `geometry-unsupported`). Only `both-rendered`
produces a score: `video_pct` is the native-colour index agreement at the
selected frame (`video_metric: "index"`), never the RGBA agreement. The other
classes record `video_pct: null`, so a blank-equal pair can never score
100.000.

```sh
UNKO_ACC_FRAMES=400 python3 tools/snes-accuracy/run.py --frame-rule first-both-rendered
```

### Per-frame geometry and the canonical window

ares writes a fixed 564x242 (NTSC) or 564x288 (PAL) canvas, but unko writes the
frame's native geometry, and a title can switch it between frames. `snes-info`
therefore writes `<IDXSEQ_OUT>.index` beside the raw stream: a version line,
`# unko idxseq index v1`, then one `frame offset width height flags` line per
frame. `flags` is a bit set: `0x01` hi-res (512-wide), `0x02` interlace,
`0x04` overscan, `0x08` odd (second) field. The raw `IDXSEQ_OUT` stream is
unchanged and stays byte-compatible with ares' `frame.raw.idxseq`; a reader
that ignores the index falls back to the old fixed-stride interpretation and
still refuses a stream whose size is not a whole number of frames.

Every unko frame is reduced to the one canonical 256x224 window that
`diff-frame.py` takes from ares at `x0=26, y0=9, sx=2` (NTSC):

| unko frame | canonical reduction | what is discarded |
| --- | --- | --- |
| 256x224 progressive | used as-is | nothing |
| 256x239/240 overscan | rows 9..232 | 9 top rows (border plus lines 1-8) and the bottom rows outside the window (lines 233-238 for a 239-line frame, 233-239 for 240); ares drops its 8-row vertical offset in overscan, so its canonical window starts at active line 9 |
| 256x448 interlaced | the current field, every other row | the other field, which holds the previous frame's rows; it is not merged |
| 256x480 interlaced overscan | the current field (240 rows), then rows 9..232 | the other field, plus the same 16 out-of-window rows |
| 512-wide hi-res | not reduced | classified `hires-unsupported` and never scored |

An unsupported frame is never silently dropped: the row records
`unsupported_frames`, `hires_frames` and `geometry_unsupported_frames`. If a supported co-rendered frame
exists, the first one is selected and the unsupported frames are reported
alongside it. If none exists, `content_class` is `hires-unsupported` (or
`geometry-unsupported`), never a score.

The RGBA path (`--frame-rule last`) compares the whole captured frame, so the
crop depends on the frame height; `frame_crop.py` holds that table. ares starts
its 240-line field 9 rows above its 224-line picture, so a 240-row frame is
compared against ares rows 0..239 (NTSC) or 20..259 (PAL) — the progressive
9 / 29 minus 9, not the progressive offset itself, and not row 1, which is what
the runner used before 2026-12-10 and why the ledger's overscan rows were
compared one row off (nine in PAL). It is the same alignment as the canonical
window: progressive row 0 and overscan row 9 both land on ares row 9 (NTSC) /
29 (PAL).

Controller input is opt-in and is passed to both engines unchanged:

```sh
# hold Start on port 1 from completed frame 150
UNKO_ACC_PRESS_START=150 UNKO_ACC_FRAMES=400 python3 tools/snes-accuracy/run.py

# or any mask / timed sequence (0x prefix works for both parsers)
UNKO_ACC_JOYPAD0=0x1000 UNKO_ACC_JOYPAD0_FROM=150 ...
UNKO_ACC_JOYPAD_SEGMENTS="60:0x1000,90:0x0000" ...
```

120 frames is the default for comparability, but it is too short for slow-boot
titles: in the 2026-12-08 sample four of ten 0.000 rows reached 100% at 400
frames with no input. Record any longer pass with its own `frames` value rather
than overwriting the 120-frame rows.

The ledger is resumable by source path and SHA-256. The No-Intro set has 4,642
archives but only 4,432 unique ROM contents (210 are byte-identical dated
re-releases, skipped by the SHA resume key); the ledger holds one row per unique
content. `ARES_REGION` is always pinned to the header's region (`NTSC` or
`PAL`); leaving it unset lets ares fall back to its mia database, which has no
entry for betas/protos/unlicensed/homebrew images and can then pick PAL for an
NTSC header. After the capture the harness checks `frame.raw` is exactly
564x242 (NTSC) or 564x288 (PAL) and refuses to score a mismatched canvas. A
future 600-frame pass can deepen the same ledger.

## DAT validation

The set and the ledger are checked against the No-Intro DAT (clrmamepro text, not
XML) by `dat_scan.py`. It hashes every archive's single member once (size, CRC32,
MD5, SHA1, SHA256), classifies each against the DAT's `rom ( name ... )` identity,
and cross-checks the ledger's `sha256` and `title`.

```sh
python3 tools/snes-accuracy/dat_scan.py scan --out "$WORK/scan.json" --shard 0/4  # 1/4..3/4 too
python3 tools/snes-accuracy/dat_scan.py report --results "$WORK"/scan-*.json \
  --json-out "$WORK/report.json" --ledger compatibility/accuracy-snes.jsonl
```

`exact` means the SHA1 matches and the ZIP name is the DAT ROM name; `renamed`
means the content is in the DAT under a different name (a mislabelled archive,
which can move a game between release regions); `not_in_dat` means no SHA1
match. The report lists renamed archives with their region implication, DAT
entries with no local ZIP, and ledger rows whose SHA-256 or title does not match
the set. The DAT path, version and SHA-256 are recorded in the report so a later
scan can tell whether the DAT moved. The 2026-12-09 scan is in
`docs/plans/snes-zero-triage.md`.

The 2026-12-09 alignment applied that scan. `compatibility/snes-rename-manifest.json`
is the rollback record: all 240 pairs with the archive member's SHA-256. 33 had a
free DAT name and were renamed; the other 207 were byte-identical duplicates of an
already `exact` archive, so they were retired to quarantine instead of overwritten.
`apply_renames.py` reads the manifest, re-checks each member hash and is
idempotent. The set directory resolves from `--set`, then `UNKO_SNES_SET`, and
otherwise the tool exits with a message naming both and the path recorded in the
manifest. That recorded `set` is provenance, not authority: a resolved directory
that differs from it is refused unless `--allow-set-mismatch` is passed, so a
manifest cannot land on the wrong set by accident.

The post-change scan is 3,624 exact / 0 renamed / 811 not_in_dat / 122 missing over
4,435 archives; the 207 retired duplicates are why exact is 3,624 rather than
3,831 (3,624 + 207), since they never added distinct exact names.

### Restoring the renames

`--restore` selects the inverse operation and, like the forward path, is a dry
run unless `--apply` is given (`--restore` cannot be combined with `--check`):

```sh
python3 tools/snes-accuracy/apply_renames.py --set "$SET" --restore          # report
python3 tools/snes-accuracy/apply_renames.py --set "$SET" --restore --apply  # do it
```

For a `rename` entry it moves `<new>.zip` back to the old name after checking
the member SHA-256. For a `retire` entry it rebuilds the old archive as a
one-member ZIP around the member of the correctly named archive (that member's
SHA-256 is checked first) and writes it atomically in the set directory. Both
refuse rather than overwrite an old name that holds different content, and a
pair that is already restored reports `already`. Restore never reads or writes
the quarantine.

Restore guarantees the member bytes and their SHA-256, not the container bytes:
the rebuilt ZIP will not be byte-identical to the archive that was retired (its
compression, member metadata and central directory are not reproducible). The
quarantine from the original apply is the fallback if a rebuild is ever wrong -
it still holds the original container. `test_apply_renames.py` proves the round
trip: apply then restore on a synthetic set returns the original names and
member hashes.

## Release-region partition

`regions.py` partitions the committed below-100 population by No-Intro release
region (the title tag) and applies the same exclusion policy as the NES scan
(`tools/ares-nes-accuracy/build_shortfall.py` `IGNORED`: unlicensed, pirate,
beta, BIOS, aftermarket, prototype and demo dumps are reported but not worked).
A multi-region tag such as `(USA, Europe)` is assigned to its first recognised
region.

```sh
# per region: unique contents below 100, eligible, ignored, and the eligible list
python3 tools/snes-accuracy/regions.py --report

# one region's detail
python3 tools/snes-accuracy/regions.py --report --region USA

# a runner worklist (resolves title-only rows from the No-Intro set)
python3 tools/snes-accuracy/regions.py --region USA --write-worklist "$WORK/usa.jsonl"
```

The release region is the title tag, not the cartridge header: the header
country is a video-timing field with no "World", and it disagrees with the
release tag on 15 of the 106 measured below-100 contents that carry one.
`video_region()` still decodes the header country with `region.py` (the title
tag is only a fallback when the header is missing or "Unknown") and is what the
runner pins `ARES_REGION` to.

## Stratified re-measurement (not a ledger rewrite)

`stratified.py` samples the committed below-100 rows and re-measures them at a
longer frame count without touching the committed ledger. It selects by score
band x region, runs `run.py` in shards with a temporary ledger per shard, and
classifies each title as recovered, excluded/agree (matching blanks), excluded
(differing blank), real, or error.

```sh
# 1. deterministic sample/manifest (JSONL)
python3 tools/snes-accuracy/stratified.py select \
  --ledger compatibility/accuracy-snes.jsonl --out "$WORK/sample.jsonl" --per-band 12

# 2. 400 frames with Start@150 and with no input, plus a 120-frame
#    same-frame control to separate the old frame-offset fix from length
python3 tools/snes-accuracy/stratified.py run \
  --sample "$WORK/sample.jsonl" --workdir "$WORK/campaign" \
  --workers 8 --frames 400 --press-start 150 \
  --schedules start,plain,control --control-frames 120

# 3. per-stratum table and per-title detail
python3 tools/snes-accuracy/stratified.py summary \
  --sample "$WORK/sample.jsonl" --workdir "$WORK/campaign" --detail
```

Put `$WORK` on `/var/home` or `/var/tmp`, not `/tmp`. The sample is deduped by
SHA-256 (a pathed row wins, then the smallest path); 4,341 of the 4,432 ledger
rows have no path, so title-only rows are resolved from the No-Intro filename.
The 2026-12-08 run measured 60 titles (1,044 unique contents after dedupe) and is
recorded in `docs/plans/snes-zero-triage.md`. Most committed rows predate the
same-frame pairing fix, so the 120-frame control is what separates a frame-offset
recovery from one that needed 400 frames; the summary prints that split.

### Full-population same-frame pass

The same runner can re-measure the whole below-100 population at 120 frames,
with unko and ares on the same frame index and no scripted input:

```sh
python3 tools/snes-accuracy/stratified.py select \
  --ledger compatibility/accuracy-snes.jsonl --out "$WORK/full.jsonl" --all
python3 tools/snes-accuracy/stratified.py run \
  --sample "$WORK/full.jsonl" --workdir "$WORK/campaign" \
  --workers 8 --frames 120 --schedules plain [--resume]
python3 tools/snes-accuracy/stratified.py merge \
  --sample "$WORK/full.jsonl" --workdir "$WORK/campaign" --schedule plain \
  --out "$WORK/merged.jsonl" [--detail]
python3 tools/snes-accuracy/stratified.py apply \
  --ledger compatibility/accuracy-snes.jsonl --results "$WORK/merged.jsonl" [--dry-run]
```

`select --all` uses the same SHA-256 dedupe and selection rule as the sample
(`status == "ok"`, numeric `video_pct < 100`). `merge` classifies each
measurement as `offset-fixed` (content at 100.000%), `excluded` (matching or
differing blank, not a recovery), `real` (numeric score below 100) or `error`
(no successful capture). `apply` writes only successful captures, to every
ledger row sharing that SHA-256 (byte-identical duplicates are the same ROM
content); rows without a result, and failed captures, are left untouched.
`run --resume` keeps the shard ledgers and lets `run.py`'s done key skip rows
already measured; it refuses a manifest that does not match the selection.
