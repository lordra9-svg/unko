# Per-ROM accuracy campaign (started 2026-11-25)

This is the oracle campaign that follows the smoke catalog. It is deliberately
separate from the compatibility statuses: a game can **run** and still have a
low oracle match.

## NES stage — RustyNES historical pass (2026-11-25)

**Superseded (2026-12-08):** the numbers in this section use the retired
exact-frame hash metric. The current palette-index re-measure is in the 2026-12-08 section below;
this history is kept for provenance.

**Primary NES oracle is now ares.** A full 7,101-ROM ares pass is running;
this section records the earlier RustyNES pass and remains as secondary
evidence.

Oracle: a local RustyNES trace host built against `refs/rustynes` (GPL-3.0,
kept outside the MIT tree at `~/ai/refs/rustynes-trace-host`). Its
`run_nes.py` drives one ROM at a time. The host emits the same
`# unko trace v1` records as `unko trace`.

Method, one ROM at a time:

1. Extract the first `.nes` member from the No-Intro ZIP.
2. Run `unko trace <rom> --frames 120 --out ours.trace`.
3. Run the RustyNES host for 120 frames.
4. Compare each frame with the palette-independent **geometry hash** (and the
   raw RGBA hash). The ledger records full-run and steady-state (frame 30+)
   percentages.
5. Append one JSON record to `compatibility/accuracy.jsonl` and `fsync` it.

The ledger is resumable: records already present are skipped. The page loads
the ledger over `games.json` by SHA-256.

Audio is recorded but **not scored as exact PCM**: RustyNES exposes a
DC-blocked frontend stream, not its mixer raw stream, so the sample stream is
not directly comparable to our f32 output.

The NES set is 7,101 headered images. The serial run completed in about 6,206
seconds (~1.14 ROMs/s): **6,726 measured**, **375 errors**, **0 skipped**.

| Metric | Result |
|---|---:|
| Measured ROMs | 6,726 |
| Errors | 375 |
| Steady-state geometry 100% | 4,889 (72.7% of measured) |
| Steady-state geometry >= 98% | 5,143 (76.5%) |
| Steady-state geometry >= 90% | 5,553 (82.6%) |
| Median full-run geometry | 98.3333% |
| Median steady-state geometry | 100.0000% |

The 375 errors are predominantly RustyNES unsupported mappers (336), plus 20
truncated/iNES-invalid images and a handful of IConfig/load failures. Full-run
geometry is never exactly 100% because the first boot frames differ; that is
why the steady window starts at frame 30. Headerless NES images remain
**Unsupported** because they have no iNES header to load.

Games below 100% steady-state geometry, plus oracle/load errors, are listed in
[`nes-accuracy-not-100.md`](nes-accuracy-not-100.md) with the full
[`CSV`](nes-accuracy-not-100.csv).

### Argus (Japan) — RustyNES oracle disagreement

Argus is mapper 87. RustyNES renders a spurious tile-0 overlay on the title
screen; Unko does not. The ares Famicom capture matches Unko at **100%
steady-state geometry** from frame 30. An ares record for Argus is in
`compatibility/accuracy-ares.jsonl`, and Argus is excluded from the NES
below-100 list as a known oracle disagreement rather than an Unko rendering
failure.

### Akuma-kun - Makai no Wana (Japan) — mapper 16 CHR refresh

Akuma-kun is a Bandai FCG mapper-16 title (NES 2.0 submapper 4). Two defects
made the title screen corrupt:

- FCG registers live in `$6000-$7FFF`, but the mapper also accepted the same
  register writes at `$8000-$FFFF`.
- CHR-bank writes did not refresh the PPU's CHR-ROM copy, so the tile bank
  selected by the game was not visible to rendering.

Both are fixed and covered by `mapper16_chr_registers_are_at_the_6000_window
_and_refresh_the_ppu_copy`. The corrected frame matches RustyNES exactly; ares
reports 83.73% exact pixels and 99.71% palette-normalized on the final frame.
The ares record now carries those calibrated values.

### Adventures of Bayou Billy, The (USA/Europe) — MMC1 mid-frame CHR split

Bayou Billy's title screen writes a new CHR bank at scanline ~146 so the logo
and the menu/copyright text use different tile sets. MMC1 latches the bank on
the fifth serial write, but the PPU's CHR copy was only synchronised once per
frame, so the lower half of the screen rendered from the logo bank and came
out blank.

`Mmc1::chr_mapping_write` now reports `$8000-$FFFF` writes, which refreshes the
PPU window immediately; `mmc1_chr_bank_write_refreshes_the_pattern_window_mid_
frame` covers the 8 KiB and 4 KiB modes. The corrected screen matches RustyNES
(99.5% exact); ares renders the scanline-skewed logo differently, so the three
Bayou records now carry calibrated pixel values (79.6-79.8% exact, 83.7%
palette-normalized).

### Crisis Force / Cobra Triangle / Crayon Shin-chan — mapper fixes

Three mapper defects surfaced while re-measuring the C list:

- **VRC4 IRQ (mappers 21/23/25/27/183/308).** The counter was decremented every
  CPU cycle. VRC4 has a scanline mode (341/3 prescaler) and a CPU-cycle mode;
  `$F002` bit 2 selects one and `$F003` re-applies the stored acknowledge bit.
  Crisis Force hung before palette initialisation and now boots.
- **HVC-AxROM (mapper 7).** The board powers on with the last 32 KiB bank and
  has no bus conflict. Starting in bank 0 (and ANDing writes with the ROM)
  left Cobra Triangle in a reset loop. Both are fixed and covered by
  `axrom_powers_on_in_last_bank_and_ignores_bus_conflicts`.
- **Mapper 16 submapper 5.** LZ93D50 boards keep their CHR/PRG/mirroring
  registers at `$8000-$800F`; submapper 4 (FCG) uses `$6000-$7FFF`. Crayon
  Shin-chan now matches ares; the FCG path (Akuma-kun) is unchanged.
- **Mapper 185 (HVC-CNROM-SEC).** Seicross, Mighty Bomb Jack, Spy vs Spy,
  B-Wings, Bird Week, Othello and the Sansuu games gate CHR behind a security
  key and read `$FF` until it is written. The key is not in the iNES header,
  so the core identifies the 16 known images by an FNV hash of PRG+CHR and
  unlocks on the matching write. All 16 now measure 100%.
- **CNROM (mapper 3).** The latch now applies the board's bus conflict and
  refreshes the PPU CHR window immediately. Tokoro-san, Major League Baseball
  and Mickey Mousecapade reach 100% final frames.
- **NMI timing.** The NMI line now rises two dots after the `$2002` vblank
  flag, matching ares. Games that poll `$2002` in a tight loop while NMI is
  enabled were losing the race and taking tens of extra frames to boot;
  Tokoro-san's title now appears at the same frame as ares.
- **VRC2A (mapper 22).** VRC2A resolves CHR registers at half their written
  value; TwinBee 3 and Ganbare Pennant Race went to 100%.
- **Jaleco SS88006 (mapper 18) and JF-13 (mapper 86).** SS88006 bank
  registers now power on as banks 0,1,2 and CHR 0..7, mirroring uses the
  JF-24A encoding (0=horizontal, 1=vertical), the IRQ supports all four
  reload widths with the correct `$F000`/`$F001` semantics, and CHR writes
  refresh the PPU immediately. JF-13 treats bit 6 as CHR A12 and uses only
  PRG bits 4-5. Terao, Pizza Pop, Toukon Club, Magic John, Plasma Ball and
  Moero!! Pro Yakyuu went from 26-84% to 100%.
- **VRC2 raster CHR and save RAM.** VRC2/4 CHR registers now refresh the PPU
  window immediately (Konami games switch banks at raster splits), and VRC2
  boards with 8 KiB WRAM map it at `$6000-$7FFF` instead of returning the
  open-bus latch. Ganbare Goemon Gaiden and its revision went from 65% / 0%
  to 100% / 99.999%, and Gaiden 2 to 100%.

### Air Fortress (Japan) — PPU register writes during warm-up

The core used to drop `$2000`/`$2001`/`$2005` writes during the ~29,658-cycle
post-reset PPU warm-up window. Air Fortress enables NMI in that window and
never writes `$2000` again, so it hung in its frame-wait loop with rendering
off. The registers now latch writes immediately; the warm-up only describes
the unstable output, not ignored registers. The regression test became
`warmup_does_not_swallow_register_writes`, and Air Fortress now matches ares.

### Palette-index metric (2026-11-27)

Sorted-RGB "geometry" still scored visually identical frames near zero when
the two emulators' palettes ordered the same NES colours differently (for
example Adventures of Lolo 3 and Alfred Chicken during fades). The campaign is
being re-run letter by letter with a stricter, palette-independent metric:

- Both cores dump the PPU's **native 9-bit colour index** per pixel
  (`emphasis << 6 | CGRAM colour`, greyscale applied), before either RGB
  palette. Unko exposes it as `unko trace --indices-seq`; the ares capture
  writes `frame.raw.idxseq`.
- `video_pct` is the mean per-pixel index agreement over frames 30-119 using
  the best +/-3 frame alignment.
- `final_video_pct` is the last frame's agreement, and `frame_seq_pct` is the
  fraction of frames whose index hashes are byte-identical (a strict
  diagnostic).

This removes per-emulator RGB differences from the score while still catching
every tile, attribute, emphasis, scroll and sprite difference. Re-runs use
`tools/ares-nes-accuracy/rerun_index.py <letter>`; the older `run_nes.py` and
`run_pal.py` records remain in the ledger until their letter is revisited.

The walk-through skips dumps tagged `(Unl)`, `(Pirate)`, `(Beta)`, `(Bios)`,
`(Aftermarket)`, `(Proto)` or `(Demo)`, plus `[BIOS]` images;
`build_shortfall.py` keeps them out of the actionable list but still reports
how many were ignored.

The headless performance benchmark now waits for vblank before enabling
rendering, so it measures the real background renderer. (Previously the PPU
warm-up window swallowed the single `$2001` write, making the benchmark a
backdrop-only fast path.) The CI budget is 150 fps accordingly (recalibrated
from 200 on 2026-12-11; see `.github/workflows/ci.yml`).

## NES stage — palette-index re-measure against RustyNES (2026-12-08)

**This section supersedes the 2026-11-25 RustyNES numbers above.** The old
pass used an exact-frame RGBA/geometry hash with a +/-5 alignment. That is not
the metric the campaign uses now, and its 0-at-100 result is an artefact of
comparing exact frame hashes across two RGB palettes, not an accuracy
measurement. The history is kept for provenance.

Oracle: upstream RustyNES at commit **`e4401b7`** (branch `main`, 2026-11-23).
The local GPL trace host was rebuilt against that checkout and the
`fix/mapper-224` branch was deliberately **not** measured: our mapper-224 PR is
a contribution to RustyNES, not a fact about the oracle. Every row in
`compatibility/accuracy.jsonl` now carries `oracle: rustynes`,
`oracle_commit: e4401b7`, `tested: 2026-12-08` and `metric: nes-index`.

### Metric

`video_pct` is the mean per-pixel agreement on the PPU's native 9-bit palette
index, `(emphasis << 6) | colour` (greyscale included), over **frames 30-119**
with the best alignment searched over **+/-8 frames**. Leading warm-up frames
are excluded only while both engines render a uniform frame of different
colours; the exclusion stops at the first frame where either engine renders
content. This is the same rule as
`tools/ares-nes-accuracy/rerun_index.py`, the scorer behind the ares ledger.
RustyNES exposes its native index framebuffer, and the trace host writes the
whole sequence (`--indices-seq`), so the score is computed from indices rather
than inferred from RGB. Harness:
`tools/ares-nes-accuracy/run_rustynes.py`; its fast scorer is pinned to
`rerun_index.index_metrics` by unit tests.

Secondary fields kept from the old schema:

- `geometry_pct` is now **exact native-index frame-hash agreement** on the same
  frame; `steady_geometry_pct` is the same over frames 30+, and
  `best_geometry_pct` uses the +/-8 window (`geometry_shift` records its
  alignment). It is **not** the old unique-RGB "geometry" hash.
- `audio_pct` is exact per-frame audio-hash agreement. It remains a diagnostic,
  not an audio-accuracy score: RustyNES exposes a DC-blocked frontend stream,
  not its mixer's raw samples.
- PAL rows are **not** ares-masked with the `x=2..253, y=1..239` crop.
  RustyNES renders the full 256x240 canvas, so that mask would discard pixels
  both cores render. `region` is recorded for PAL and Dendy rows.

### Before / after

| Metric | 2026-11-25 exact-frame hash | 2026-12-08 palette-index +/-8 |
|---|---:|---:|
| Ledger rows | 7,101 | 7,101 |
| Measured | 6,726 | 6,497 |
| Errors | 375 | 604 |
| Exactly 100.0% | 0 | 4,997 |
| At or above 99.9999% | 0 | 5,188 |
| Mean | 85.5704 | 96.5376 |
| Median | 98.3333 | 100.0 |

Score bands (measured rows):

| Band | 2026-11-25 | 2026-12-08 |
|---|---:|---:|
| 0-50% | 895 | 191 |
| 50-90% | 424 | 183 |
| 90-99% | 4,086 | 282 |
| 99-100% (not 100) | 1,321 | 844 |
| 100.0% | 0 | 4,997 |

`best_shift` distribution: the old geometry search (0..+/-5) was
`0:5,436, +/-1:695, +/-2:120, +/-3:65, +/-4:54, +/-5:356`; the new index
search (0..+/-8) is `0:5,569, +/-1:554, +/-2:92, +/-3:88, +/-4:18, +/-5:21,
+/-6..+/-8:155`. Both are centred on 0; the old ledger's problem was the
exact-frame hash, not a global frame offset. The new search prefers the
smallest absolute shift when several shifts score identically (the ares scorer
takes the first, `-8`, on a tie); the score itself is unchanged.

### Movement and oracle disagreements

All **5,188** rows at or above 99.9999% are new at that level because the old
metric had no row at 100. No row fell from 100 for the same reason. The 229
rows that were measured on 2026-11-25 and are now errors are captures that
cannot be scored honestly: 136 RustyNES final frames are uniform blank, 86 had
no scorable steady-window frame (both engines uniform with different colours
throughout), and 7 are new unko panics (`cart.rs` division by zero). A ROM
over the 64 MiB limit was already an error in both passes and is not part of
that 229. A failed capture is an error, never a score of 0 or 100.

Biggest score increases (old metric -> new):

- `Virus (USA) (Proto 3) (PC10) [b]`: 0.00 -> 100.00
- `Seicross (Japan) (En)` / `(Rev 1)`: 0.83 -> 100.00
- `Nightman vs. Justice Incarnate (World) (Proto)`: 0.83 -> 100.00
- `Wheel of Fortune Featuring Vanna White (USA)` / `(Beta)`: 1.67 -> 100.00
- `Untouchables, The (USA)`: 1.67 -> 100.00
- `IronSword - Wizards & Warriors II (USA)` / `(Europe)`: 1.67 -> 100.00
- `Mighty Bomb Jack (Japan) (En) (Rev 1)`: 2.50 -> 100.00

Biggest score decreases are **RustyNES divergences exposed by the index
metric, not unko regressions**. For example, `Adventures of Dr. Franken, The
(USA) (Proto)` and `Fester's Quest (USA) (Demo)` fall from 99.17/97.50 to 0.00
against RustyNES, while ares scores both at 100.00 with unko. `Hudson Hawk
(Europe)` and `Mickey's Adventure in Numberland (USA)` likewise score 100.00
against ares and 0.00 against RustyNES: RustyNES's index frame omits the PPU
emphasis bits (unko = RustyNES + 64 for Hudson Hawk, +448 for Mickey). The
remaining large drops are prototype/pirate/homebrew titles (Addams Family
Pugsley's Scavenger Hunt Beta 1 99.17 -> 0; Dancing Blocks 99.17 -> 0;
9999999-in-1 Novel Diamond 98.33 -> 0; Sokoban Proto 98.33 -> 0; Quan Ba 4
96.67 -> 0; NESert Golfing v1.0-v1.5 98.33-99.17 -> 2.85). Only 6 of the 191
rows below 50% are not tagged prototype/beta/pirate/homebrew. Hudson Hawk and
Mickey's Adventure are the ares-confirmed emphasis divergences above; Bionic
Commando (Capcom Classics Mini Mix) has no ares score because the ares capture
is also blank, and Super Pitfall is 39.87%. None of the six is evidence of a
harness fault.

### Error breakdown and mapper priorities

604 errors: **337 UnsupportedMapper**, **136** RustyNES final frame uniform
blank, **86** no scorable frames, **36** unko capture failures (28 truncated
images, 7 divisor-zero panics, 1 ROM over the 64 MiB limit), and **9** RustyNES
`InvalidConfig` load failures. The `UnsupportedMapper` count is 337, not the
336 in the 2026-11-25 prose; the eight mappers below account for 115 of them.

Upstream `e4401b7` still lacks these mappers, so the rows remain errors:

| Mapper | Rows blocked | Status |
|---|---:|---|
| 224 | 40 | Covered by PR #687; clears when that merges |
| 319 | 17 | Next priority |
| 59 | 13 | |
| 196 | 12 | |
| 108 | 11 | |
| 558 | 10 | |
| 216 | 6 | |
| 199 | 6 | |
| 222 / 27 / 168 | 6 each | |
| 256 / 332 / 515 / 551 / 187 | 5 each | |
| remaining mappers | 179 across 97 ids | 1-4 rows each |

PR #687 (mapper 224) is the largest single win; after it, 319, 59, 196, 108 and
558 are the next-largest groups. No mapper from the eight is present in
upstream `e4401b7`, so none of these rows was silently promoted.

### Cart divide-by-zero re-measure (2026-12-08)

Commit **`729ae75b`** (on `main` `b439fac4`) fixes the zero-PRG-RAM divide by
zero: a NES 2.0 image that declares no PRG-RAM leaves the `$6000-$7FFF` buffer
empty, and 16 mapper arms indexed that empty buffer. The window now floats
(reads 0, writes ignored) through `wram_byte()`/`wram_write()`. Mapper ids:
19, 24, 26, 35, 83, 85, 90, 162, 177, 209, 210, 211, 215, 224, 240, 241.

The seven rows in the pass above that recorded `error` with
`attempt to calculate the remainder with a divisor of zero` were re-measured
with the fixed release binary (md5 `36b60e83e1aca4affa8e6a5cb96fc4d1`, built
from `b439fac4`; `check_run.py binary` reported it newer than the sources).
They are six unique titles; Mortal Kombat 3 has two identical rows.

| Title | video_pct | audio_pct | best_shift | geometry_pct | steady | best_geometry | geo_shift |
|---|---:|---:|---:|---:|---:|---:|---:|
| 2-in-1 - Shuang Wang Ji (Asia) (Pirate) | 100.0 | 66.6667 | -1 | 26.6667 | 14.4444 | 93.2773 | -1 |
| Mortal Kombat 3 - Extra 60 (Taiwan) (En) (Pirate) (x2) | 100.0 | 68.3333 | 0 | 94.1667 | 100.0 | 94.1667 | 0 |
| Sand Emperor (World) (Demo 5c) (NTSC) (Aftermarket) (Unl) | 100.0 | 23.3333 | +1 | 36.6667 | 23.3333 | 94.958 | +1 |
| Sand Emperor (World) (Demo 5c) (PAL) (Aftermarket) (Unl) | 100.0 | 22.5 | 0 | 95.0 | 100.0 | 95.0 | 0 |
| Sand Emperor (World) (Demo 5d9) (Aftermarket) (Unl) | 100.0 | 20.0 | 0 | 95.0 | 100.0 | 95.0 | 0 |
| Super Aladdin - The Return of Jafar (Asia) (Ja) (Pirate) | 100.0 | 7.5 | -1 | 84.1667 | 87.7778 | 93.2773 | -1 |

Every row scores `video_pct: 100.0`. The totals move from 604 errors / 6,497
measured / 4,997 at exactly 100.0 / mean 96.5376 to **597 / 6,504 / 5,004 /
96.5413**. The unko capture-failure bucket falls from 36 to 29 (28 truncated
images plus 1 ROM over the 64 MiB limit), so the "7 divisor-zero panics" above
are resolved.

**The ares ledger does not contradict this.** `compatibility/accuracy-ares.jsonl`
already lists the same seven SHA-256s as `status: ok`, but those rows are
stale: the six NTSC rows carry `tested: 2026-11-26`, and the PAL row was
re-measured at `tested: 2026-12-02` (commit `652a863f`, 00:23) - all before
`fa17575c` (2026-12-02, 15:55) added `work_ram_for_image()`, which left the
buffer empty. Both harnesses invoke the same `unko trace ... --no-state`;
`rerun_index.py` only adds `--region pal|dendy` for non-NTSC rows. The ares
pass would panic identically on the pre-fix code, so this is a fixed
regression, not a harness-specific repro. The ares rows were not re-run here
and stay stale until a separate ares re-measure.

### ares rows refreshed for the same divide-by-zero provenance (2026-12-09)

The ares rows for the same seven SHA-256s were re-measured with the fixed
release binary (md5 `fb2c23a9908d8a5eae17f050dce16ef6`, built from `c0a915eb`;
`check_run.py binary` reported it newer than the sources) because their
`tested` dates (six NTSC rows 2026-11-26, the PAL row 2026-12-02) predate
`fa17575c` and the divide-by-zero fix. Only those seven rows changed; the other
7,094 ledger lines are byte-identical.

| Title | before | after |
|---|---|---|
| 2-in-1 - Shuang Wang Ji (Asia) (Pirate) | steady 0.0 | error: ares uniform blank (mapper 215) |
| Mortal Kombat 3 - Extra 60 (Asia) (En) (Pirate) | steady 13.7931 | error: ares uniform blank (mapper 215) |
| Mortal Kombat 3 - Extra 60 (Taiwan) (En) (Pirate) | steady 13.7931 | error: ares uniform blank (mapper 215) |
| Sand Emperor (World) (Demo 5c) (NTSC) (Aftermarket) (Unl) | steady 100.0 | index 100.0 |
| Sand Emperor (World) (Demo 5c) (PAL) (Aftermarket) (Unl) | index 100.0 | index 100.0 |
| Sand Emperor (World) (Demo 5d9) (Aftermarket) (Unl) | steady 100.0 | index 100.0 |
| Super Aladdin - The Return of Jafar (Asia) (Ja) (Pirate) | steady 0.0 | index 99.6746 |

The three mapper-215 rows now record the ares oracle's uniform-blank error
instead of a stale geometry score; ares cannot render that board. All seven
titles are policy-ignored dumps, so the headline is unchanged:
`below 97 errors 36 measured 2644 index 2644` before and after.

## NES stage — RustyNES v3.7.2 mapper rows re-measured (2026-12-10)

Oracle: upstream RustyNES **`v3.7.2`** (`41630c2`, tag `v3.7.2`). Nine mappers
that were `UnsupportedMapper` in the 2026-12-08 pass now have arms in
`crates/rustynes-mappers/src/lib.rs`: 59, 108, 196, 199, 216, 222, 224, 319,
558. The GPL trace host at `~/ai/refs/rustynes-trace-host` was rebuilt against
that checkout; it still emits `# unko trace v1` and
`tools/ares-nes-accuracy/run_rustynes.py` reads it unchanged. `unko` was a
release build of the same commit (`566fe5d7`).

### Selection

Rows in `compatibility/accuracy.jsonl` with `status: error` whose error names
`UnsupportedMapper(<id>)` for one of those nine ids: **121 rows**, **114
distinct titles**. Seven titles (`62-in-1 Hi Game 2000`, `Bubble Bobble`
(v1.1 Whirlwind Manu), `Dragon Ninja`, `Magic Jewelry II`, `Meikyuu Jiin
Dababa`, `Pro Wres`, `Super 98 - 51-in-1`) carry two byte-identical rows each,
which is the 121/114 difference. The requested counts were verified, not
assumed:

| Mapper | Rows |
|---|---:|
| 224 | 40 |
| 319 | 17 |
| 59 | 13 |
| 196 | 12 |
| 108 | 11 |
| 558 | 10 |
| 216 | 6 |
| 199 | 6 |
| 222 | 6 |

### Result

Every one of the 121 rows now loads in RustyNES; none is an
`UnsupportedMapper` any more. "Renders" below means both engines draw a
non-uniform frame somewhere in the frames 30-119 scoring window; it is checked
against the captured index sequences, not inferred from the score.

| Outcome | Rows | Titles |
|---|---:|---:|
| Loaded — both engines render | 108 | 103 |
| Loaded — unko draws nothing (uniform in frames 90-119) | 6 | 4 |
| Loaded — RustyNES draws nothing (uniform final frame) | 7 | 7 |
| Failed to load | 0 | 0 |

The 7 oracle-blank rows (mapper 319 ×1, 558 ×3, 224 ×1, 216 ×2) are recorded
`status: error` with `rustynes final frame is uniform blank (oracle did not
render the board)`. That is the harness refusing to score a capture, not an
unko failure: unko draws a non-uniform frame on all 30 tail frames for each of
them. This is the new failure mode in the error total, and it says nothing
about accuracy.

The 6 unko-blank rows are `status: ok` but must not be read as low scores:
`Master Fighter II` (196) 0.000, `Pro Wres` (108, two rows) 0.000,
`Temple Labyrinth Dababa` (108) 0.9424, `Meikyuu Jiin Dababa` (108, two rows)
1.6683. Unko's final frame is a single uniform colour on all 30 tail frames
while RustyNES draws a menu. That is a real divergence, but the captured frame
is a blank screen, not a mis-rendered one.

Score distribution of the **108 rows that render**, 120 frames, palette-index
metric, +/-8 alignment:

| Band | Rows |
|---|---:|
| 0-50% | 4 |
| 50-90% | 8 |
| 90-99% | 5 |
| 99-100% (not 100) | 5 |
| 100.0% | 86 |

86 rows are exactly 100.0000, 89 are at or above 99.9999 and 91 at or above
99. Median 100.0, mean 93.7603. The four 0-50 rows are all mapper-108
`Bubble Bobble` dumps: both engines render, but unko's frame holds only 2-4
distinct palette indices against the oracle's 12, so unko's mapper-108 CHR
banking is displaying the wrong tiles. The 50-90 rows are mapper 319
`Super Game 4-in-1` multicarts plus `Olympic 2000 - 1000000-in-1`, whose menus
are laid out differently. `Super Mario 14` (196) scores 100.0 even though its
final frame is blank in both engines — it renders for 23 of the last 30 frames,
which is why the classification uses the window and not frame 119 alone.

### Totals

The 121 rows are the only ledger lines that changed: 121 replaced, 6,980
byte-identical, no row outside the selection touched.

| Metric | Before (2026-12-09) | After |
|---|---:|---:|
| Ledger rows | 7,101 | 7,101 |
| Measured | 6,504 | 6,618 |
| Errors | 597 | 483 |
| Exactly 100.0% | 5,004 | 5,090 |
| At or above 99.9999% | 5,195 | 5,284 |
| Mean | 96.5413 | 96.4091 |
| Median | 100.0 | 100.0 |

The mean falls because 108 new rows enter with a median of 100 but 17 of them
below 99, including four at 0.000. Error breakdown: **216 `UnsupportedMapper`**
(was 337), **143** RustyNES final frame uniform blank (was 136; +7 above),
**86** no scorable frames, **29** unko capture failures, **9** RustyNES
`InvalidConfig` load failures — 483 total.

The mappers below are still absent upstream and their rows remain
`UnsupportedMapper`:

| Mapper | Rows left |
|---|---:|
| 27 / 168 | 6 each |
| 256 / 332 / 515 / 551 / 187 | 5 each |
| 519 / 355 / 313 / 263 / 594 / 446 / 529 / 123 / 547 / 552 / 117 / 264 | 4 each |
| remaining | 1-3 each across the long tail |

### ares primary headline

`build_shortfall.py` reads the ares ledger and did not move:
`below 97 errors 36 measured 2644 index 2644` before and after.

## Primary NES oracle: ares

The local ares capture build now emits a fourth trace field:
`frame N <rgba> <audio> <geometry>`. The geometry hash is the same
first-appearance RGBA index hash used by `unko trace`, so the page can compare
ares and RustyNES on the same metric.

The ares host runs through:

```sh
python3 tools/ares-nes-accuracy/run_nes.py [limit]
```

It uses `ARES_SYSTEM=Famicom`, `ARES_AUDIO_RATE=44100`, 120 frames and a
-3..3 frame alignment search; records append to
`compatibility/accuracy-ares.jsonl`. The full 7,101-ROM pass completed in
about **5h 03m**.

| Metric | Result |
|---|---:|
| Archives | 7,101 |
| Measured | 7,069 |
| Errors | 32 |
| 100% by the relevant metric | 4,370 / 7,069 (61.8%) |
| Best full-run median | 98.3193% |
| Steady median (NTSC) | 100.0% |

PAL was calibrated after the first ares pass. The initial ares geometry hash was
sensitive to colour ordering and reported many PAL titles as 0%. The corrected
PAL runner sets `ARES_REGION=PAL`, uses the 283x288 PAL canvas cropped to
256x240, and records the final-frame exact-pixel percentage (plus a sorted
palette-normalized percentage). NTSC keeps the steady-state geometry metric.

ares is the **primary** NES oracle; RustyNES remains a secondary cross-check
and its records are still shown as **R**. The ares pass has fewer unloadable
images (32 errors vs 375). Argus showed that RustyNES can also render
incorrectly; PAL needed a separate calibrated frame metric.

ares audio is not scored: its host stream is resampled/filtered differently
from our f32 output.

## SNES stage — complete (2026-11-26)

The SNES oracle is the calibrated ares capture pipeline in
`tools/snes-oracle/`; the runner is `tools/snes-accuracy/run.py`.

- All **4,642** SNES archives in title order
- **120 frames**, ares captured at 122 to match its frame counter
- final RGBA frame compared at the calibrated crop/scale
- raw S-DSP PCM compared sample-for-sample
- `ARES_REGION=PAL` and the 288-line crop for the 761 PAL records
- records append to `compatibility/accuracy-snes.jsonl`, resumable

| Metric | Result |
|---|---:|
| Archives | 4,642 |
| Measured | 4,606 |
| Errors | 36 |
| Final-frame exact | 3,379 / 4,606 (73.4%) |
| Final-frame >= 99% | 78.3% |
| Final-frame >= 95% | 84.6% |
| Final-frame median | 100.0% |
| Final-frame mean | 92.539% |
| Audio exact | 4,315 / 4,606 (93.7%) |
| Audio >= 99% | 95.0% |
| Audio median | 100.0% |
| Video + audio both exact | 3,273 / 4,606 (71.0%) |

> **Refresh (2026-12-13):** the SNES ledger was re-measured in full. Current
> counts are 4,292 scored, 96.9% exact on the row own metric, 93.4% audio exact, 90.8%
> both exact and 133 below 100 (the coprocessor re-measure moved 15 rows to 100). The capture now skips the partial power-on
> present and captures one extra present, so the last frame compared is the
> same frame; 59 of the 65 affected rows return to 100. See
> [`accuracy-status.md`](accuracy-status.md). The table above is the
> 2026-11-25 measurement and stays as the historical record.
>
> **Correction (2026-12-15):** the 2026-12-13 block above is the historical
> interim-rule measurement (skip + extra present). After the DMA frame-boundary
> fix (`8a4df685`) and corrected runner (`e8107ff3`), the 65 `frame_rule: last`
> rows plus Morita Shougi 2 were re-measured without `ARES_SKIP_POWERON` at
> `FRAMES=120`. Counts after that re-measure were 4,292 scored, 4,158 exact on
> the row own metric (96.9%), 93.3% audio exact, 90.8% both exact and 134 below
> 100. Only the 66 re-measured rows use the corrected no-skip rule; the
> remaining 2026-12-13 rows have not yet been re-measured and still carry their
> earlier-rule measurements, so a full corrected refresh remains a follow-up.
>
> **Follow-up (2026-12-15):** after the ST018 ARM cycle-timing alignment, DRAM
> refresh/HDMA phase alignment and HDMA idle-edge APU peer synchronization,
> the two Morita rows were re-measured to 100.000% video and audio at 120
> frames under the corrected no-skip rule. That pass left the ledger at 4,292
> scored, 4,160 exact on the row own metric, 93.4% audio exact, 90.8% both
> exact and 132 below 100.
>
> **Follow-up (2026-12-15):** after the ares-exact auto-joypad start edge
> (`counter_cpu` edge, vdisp and hcounter range) and NMI latch/hold timing
> fixes, Donald in Maui Mallard (Europe) and Res Arcana - Diana Ray - Uranai
> no Meikyuu (Japan) were re-measured to 100.000% video and audio at 120
> frames under the corrected no-skip rule. The 8-title regression is 100.0
> video for all titles, with Super Metroid, Donkey Kong Country and Secret of
> Mana audio also 100.0. Current counts are 4,292 scored, 4,162 exact on the
> row own metric (97.0%), 93.4% audio exact, 90.8% both exact and 130 below
> 100; the broader 2026-12-13 rows still await a full corrected refresh.
>
> **Full below-100 refresh (2026-12-15):** all 130 below-100 rows were
> re-measured on the current core under the corrected no-skip rule (116 rows
> at 120 frames, 14 at their existing 400 frames). 62 rows moved to 100.000%
> video, 60 kept the same below-100 score and 8 changed while staying below
> 100 (Hameln no Violin Hiki 94.514 -> 94.362, Power Rangers Zeo - Battle
> Racers 97.393 -> 92.892 and World Class Rugby (Europe) (Beta) 59.199 ->
> 52.300 moved lower; only below-100 rows were selected, so no previously
> perfect ledger row was altered and perfect rows were not re-measured). Current counts are 4,292
> scored, 4,224 exact on the row own metric (98.4%), 93.6% audio exact, 92.2%
> both exact and 68 below 100 (66 unique contents). The remaining 4,114 rows
> measured on 2026-12-13 still carry their earlier-rule measurements and await
> the full corrected refresh.
>
> **Full corrected refresh and tennis rescore (2026-12-19):** the 4,114 rows
> still carrying 2026-12-13 measurements were re-measured under the corrected
> no-skip rule. The pass exposed 14 video regressions and 15 newly unscored
> rows from an ungated ST018 firmware attach; gating
> `Snes::load_st018_firmware` on the ST018 cartridge header restored all 14
> videos and rescored all 15 rows (116 SA-1, GSU and ST018 rows re-measured;
> 37 ledger lines changed, 79 byte-identical). The three geometry-unsupported
> tennis rows were then re-measured at 120/last after the standard-gamepad
> data2 auto-poll fix: Smash Tennis (Europe) and (Beta) 100.000 video /
> 98.7152 audio, Super Family Tennis (Japan) 100.000 video / 100.000 audio,
> updated in place. Current counts are **4,299 scored, 4,230 exact video
> (98.4%), 4,093 audio exact over all rows (4,091 scored), 4,030 both exact
> (93.7%), 69 below 100 (67 unique contents), 18 unscored, 0 errors and 0
> geometry-unsupported**. The 18 unscored are 15 non-game/unloadable images
> (11 enhancement-chip/BIOS images, the headerless Satellaview program with
> two Cassette Kensaki rows sharing one SHA, and two 8 KiB throughput dumps)
> and 3 real game rows with no score (Aladdin 2000 ares capture failed,
> Natsume Championship Wrestling blank-differing excluded, Pocky & Rocky
> ours-never-rendered), none counted below 100. See
> [`accuracy-status.md`](accuracy-status.md) and
> [`plans/snes-zero-triage.md`](plans/snes-zero-triage.md).
>
> **Below-100 triage, layout detection and DSP firmware (2026-12-19):** the
> 69 below-100 rows were triaged (65 of 67 unique captures reproduced the
> ledger; two deterministic build drifts were updated). Header/layout
> detection now rejects reset vectors below `$8000`, checks printable titles
> and startup-opcode plausibility, and maps reset targets through the real bus
> mapping; 38 ledger rows (32 unique SHAs) were re-measured, 17 below-100 rows
> moved to 100.0 video and no previously-100 row dropped. DSP firmware
> selection now chooses `dsp2.rom`/`dsp3.rom`/`dsp4.rom` for the documented
> DSP-2/3/4 cartridges by SHA-256/title; all 44 DSP-family rows were
> re-measured (41 unchanged), recovering Planet's Champ and Top Gear 3000
> (Europe) to 100.0 and moving Top Gear 3000 (USA) audio to 100.0. Current
> counts are **4,299 scored, 4,250 exact video (98.8%), 4,095 audio exact
> over all rows (4,093 scored), 4,050 both exact (94.2%), 49 below 100 (48
> unique contents), 18 unscored, 0 errors**. Per-row classifications for the
> original 69 rows are in
> [`plans/snes-zero-triage.md`](plans/snes-zero-triage.md).
>
> **Raw-audio alignment and tail probe (2026-12-19):**
> `tools/snes-oracle/diff-audio-raw.py` broke equal probe differences toward
> the `-max_offset` boundary instead of offset 0, and its probe loop skipped
> the final window ending at the comparison range's end. All 206 rows with
> numeric audio below 100 were re-measured at their stored frame rules (157 at
> 120/last, 38 at 400/first-both-rendered, 11 at 400/last; 204 unique captures,
> 0 errors): the smallest-|offset| tie-break recovered 91 rows and the
> tail-window probe recovered one more (Super Bomberman 3 (Europe), bit-exact
> at +44), for **92 audio rows recovered to 100.000** and 119 changed ledger
> lines. Fresh video did not change; only `audio_pct` and `tested` changed in
> the ledger, with identity/order/duplicate-SHA consistency preserved. Current
> counts are **4,299 scored, 4,250 exact video (98.8%), 4,187 audio exact over
> all rows (4,185 scored; 97.3%), 4,142 both exact (96.3%), 49 video rows below
> 100 (48 unique contents), 114 audio rows below 100 (113 unique contents), 18
> unscored, 0 errors**. The 4,250 exact-audio target remains 63 rows short; the
> 114 remaining audio rows and sample evidence are triaged in
> [`plans/snes-zero-triage.md`](plans/snes-zero-triage.md).
>
> **2026-12-21 (WAI cadence + DSP echo `_readonly` full refresh).** The
> corrected full rescan of the final branch (WAI + DSP echo `_readonly`, with
> existing frame methods preserved) was merged into the ledger. Audio gained
> 100 on Final Fantasy - Mystic Quest (USA), (USA) (Rev 1), Final Fantasy USA -
> Mystic Quest (Japan), Jungle Strike (Europe) and Jungle Strike (USA) (5 rows).
> Jungle Strike - Uketsugareta Kyouki (Japan) declined 98.8839 -> 98.4819 audio
> (already non-exact). Stale video rows corrected (reproduced on pre-WAI
> `4ed0dd2b`, WAI-only `ad990cb4`, and final `d147b1a1`): Krusty's Super
> Fun House (Europe) and (Europe) (Rev 1) video 100 -> 1.454 (audio 100;
> pre-existing brightness/quantization delta 10/159 vs 9/143); Rockfall (World)
> (Unl) video 43.192 -> 2.935; Zombies (Europe) (Beta) uniform equal -> no.
> Three stale pass-B method changes (Hayazashi Nidan Morita Shougi (Japan),
> Mega Man X2 (USA), Mega Man X3 (USA)) were intentionally skipped (4 rows kept
> old method/values). Three rescan concurrency artifacts (River City Girls Zero
> (World) (Es) (Switch), Pachio-kun Special 2 (Japan), Power Rangers Zeo -
> Battle Racers (USA)) were re-run serially at 100/100 and remain 100.
>
> **2026-12-21/22 (controller auto-poll shared-shift full rescan3).** After the
> controller auto-poll shared-shift fix (`56be9e8c`), the full corrected
> rescan3 was merged into the ledger. Audio gained 100 on 16 rows (Crystal
> Beans from Dungeon Explorer (Japan), Fever Pitch Soccer (Europe) (Beta) and
> (En,Fr,De,Es,It), Itou Hatasu Rokudan no Shougi Doujou (Japan), Kunio-kun no
> Dodge Ball Da yo Zenin Shuugou! - Tournament Special (Japan), MazezaM
> (World) (Proto 2) (Aftermarket) (Unl), NHL '97 (USA) (Beta), NHL 95 (Europe)
> and (USA), NHL 97 (USA) and (USA) (Rev 1), Smash Tennis (Europe) and (Beta),
> Super Power League 2 (Japan) and (Japan) (Rev 1), and Tetris & Dr. Mario
> (USA)) and video gained 100 on 4 rows (16 BIT XMAS 2012 - Snowball Fight
> (World) (Aftermarket) (Unl), Daibakushou Jinsei Gekijou - Zukkoke Salaryman
> Hen (Japan) and (Japan) (Rev 1) (NP), and Super Bomberman - Panic Bomber
> World (Japan)). Doom (USA) improved 89.1735 -> 92.5264 and NHL 96 (USA)
> 89.5145 -> 94.494 without reaching 100; Head-On Soccer (USA) moved 52.0879 ->
> 52.0876 (still non-exact). Three stale pass-B method rows (Hayazashi Nidan
> Morita Shougi (Japan), Mega Man X2 (USA), Mega Man X3 (USA)) were skipped;
> serial-verified video rows and Super Power League 4 (Japan) remained 100.
>
> **2026-12-22 (0x69 deferred direct-direct compare I/O full rescan4).** After
> the 0x69 deferred direct-direct compare I/O read fix (`ff58a6bb`), the full
> corrected rescan4 was merged into the ledger. Audio gained 100 on 5 rows
> (Borderline (World) (Aftermarket) (Unl), Little Medusa (USA) (Aftermarket)
> (Unl), Little Medusa (USA) (Demo) (Aftermarket) (Unl), Super Shadow of the
> Beast (USA) (Proto), Wario's Woods (Europe)); HyperZone (Europe) improved
> 98.7248 -> 99.493, The Pagemaster (USA) 70.3226 -> 89.2848 and Star Trek -
> Deep Space Nine - Crossroads of Time (USA) (Beta 1) 79.0944 -> 98.9066
> without reaching 100; video was unchanged, no row regressed and 4 stale
> pass-B method changes were skipped. Current counts are **4,299 scored,
> 4,252 exact video (98.9%), 4,213 audio exact over all rows (4,211 scored;
> 97.9%), 4,170 both exact (97.0%), 47 video rows below 100 (46 unique
> contents), 88 audio rows below 100 (87 unique contents), 18 unscored, 0
> errors**. The 4,250 exact-audio target remains 37 rows short.
>
> **2026-12-22 (remaining inline SPC700 I/O deference full rescan5).** After
> deferring the remaining inline SPC700 I/O reads to access clocks
> (`7155eb95`), the full corrected rescan5 was merged into the ledger. Audio
> gained 100 on 11 rows (Big Sky Trooper (Europe), Fun 'n Games (Europe),
> Head-On Soccer (USA), Kouryuu Densetsu Villgust - Kieta Shoujo (Japan) and
> (Japan) (Rev 1), Kunio no Oden (Japan) and (Japan) (Beta), Lion King, The
> (Japan) and (World) (Ja) (Disney Classic Games), Noughts & Crosses (USA)
> (Possible Proto) (Nintendo Gateway System), Super Family Gelaende (Japan)
> (NP)); video gained 100 on 2 rows (Super Formation Soccer 94 - World Cup
> Edition (Japan) and Super Formation Soccer 94 - World Cup Final Data
> (Japan)); Air Cavalry (Europe) improved 97.5733 -> 99.2194 and Isozuri -
> Ritou Hen (Japan) 78.3638 -> 82.2353 without reaching 100; Doom (USA) moved
> 92.5264 -> 92.5262 (1 sample, non-exact); 4 stale pass-B method rows were
> skipped; serial reverify confirmed Hercules (USA) (Pirate) remained 100
> video (71.7026 audio) and Wizardry VI remained 100 audio; the two video
> gains and 11 enhancement-chip rows were kept. Current counts are **4,299
> scored, 4,254 exact video (99.0%),
> 4,224 audio exact over all rows (4,222 scored; 97.8%), 4,183 both exact
> (97.3%), 45 video rows below 100 (44 unique contents), 77 audio rows below
> 100 (76 unique contents), 18 unscored, 0 errors**. The 4,250 exact-audio
> target remains 26 rows short.
>
> **2026-12-22 (CPU lastCycle before final write full rescan6).** After the CPU
> lastCycle before-final-write fix (`966f995a`), the full corrected rescan6
> was merged into the ledger. Audio gained 100 on 21 rows (16 Zhang Mahjong II -
> Xingzuo Nulang Pian (Hong Kong) (Unl), 2048 (World) (Aftermarket) (Unl),
> Garry Kitchen's Super Battletank - War in the Gulf (USA) (Rev 1), HyperZone
> (Europe), Keeper (Japan), Monster Maker III - Hikari no Majutsushi (Japan),
> Monster Maker Kids - Ousama ni Naritai (Japan), NHL 96 (USA), Shougi Saikyou
> (Japan), Star Trek - Deep Space Nine - Crossroads of Time (USA) (Beta 1),
> Stone Protectors (USA), Stone Protectors (World) (Steam), Super Battletank
> (Europe), Super Battletank (Japan), Super Famista 4 (Japan) and (Japan)
> (Rev 1), Super Punch-Out!! (Japan) (NP), (USA) and (World) (GameCube),
> Tactical Soccer (Japan), Young Merlin (Europe)); Fighter's History -
> Mizoguchi Kikiippatsu!! (Japan) improved 88.9347 -> 88.9395, while Nigel
> Mansell F-1 Challenge (Japan) 96.91 -> 91.8084, Nigel Mansell's World
> Championship Racing (Europe) (Rev 1) 84.234 -> 98.3727, (Germany) (En)
> 89.511 -> 88.3882 and (USA) 94.7192 -> 91.8651 stayed non-exact (the (USA)
> row also moved co_rendered/ours_rendered 287 -> 288). Video was unchanged;
> Mortal Kombat II Kyuukyoku Shinken's capture failure was serial-reverified
> 100/100, 4 stale pass-B method rows were skipped, and the 11 enhancement-chip
> rows were kept. Current counts are **4,299 scored, 4,254 exact video
> (99.0%), 4,245 audio exact over all rows (4,243 scored; 98.7%), 4,204 both
> exact (97.8%), 45 video rows below 100 (44 unique contents), 56 audio rows
> below 100 (55 unique contents), 18 unscored, 0 errors**; this left the 4,250
> exact-audio target 5 rows short.
>
> **2026-12-23 (CPU lastCycle IRQ/NMI poll phase full rescan7).** After the CPU
> lastCycle IRQ/NMI poll phase fix (`87716678`, from `5f842513`), the full
> corrected rescan7 was merged into the ledger. Audio gained 100 on 17 rows
> (Fighter's History - Mizoguchi Kikiippatsu!! (Japan), Goal! (USA), Jungle
> Strike - Uketsugareta Kyouki (Japan), Lemmings 2 - The Tribes (USA),
> Mega-lo-Mania (Europe) (En,Fr,De) (Beta), Nosferatu (Japan), Nosferatu (USA),
> Peace Keepers, The (USA), Secret of Mana (Europe), Secret of Mana (Europe)
> (Rev 1), Street Fighter II (Japan), Street Fighter II (Japan) (Capcom Town),
> Street Fighter II (Japan) (Virtual Console), Super Buster Bros. (USA), Super
> Buster Bros. (USA) (Beta), Super Buster Bros. (USA) (Rev 1) (Beta) and Super
> Pang (Japan)) with one exact audio regression, Mega-lo-Mania (Europe)
> (En,Fr,De) 100 -> 99.8421 (serial-reverified); video gained 100 on 5 rows
> (Krusty's Super Fun House (Europe) and (Europe) (Rev 1) 1.454 -> 100,
> Nosferatu (Japan) 99.503 -> 100, Super Professional Baseball II (Japan)
> 99.547 -> 100, World Class Rugby (Europe) (Beta) 52.3 -> 100) with both Star
> Glider (Japan) (Demo) and Star Glider (Japan) (Demo) (1992-09-23), which
> share SHA d8f3b252d6af, losing 100 -> 99.972 (serial-reverified). Non-exact
> changes were Nigel Mansell F-1 Challenge
> (Japan) 91.8084 -> 91.0188, Nigel Mansell's World Championship Racing
> (Europe) 84.1923 -> 99.9629, (Germany) (En) 88.3882 -> 89.511, (USA) 91.8651
> -> 91.8099, The Pagemaster (USA) 89.2848 -> 96.9201, Stunt Race FX (USA)
> (Rev 1) 54.5988 -> 54.5977 and Wild Trax (Japan) (En) (Rev 1) 54.5988 ->
> 54.6009. Four stale pass-B method rows (Hayazashi Nidan Morita Shougi, Mega
> Man X2, Mega Man X3, Power Rangers Zeo) were skipped, 11 enhancement-chip
> rows were kept, and serial rechecks confirmed the Mega-lo-Mania loss, Nigel
> Europe, Pagemaster, and the Krusty/World Class Rugby/Nosferatu/SPBII/Star
> Glider video changes at their correct frames/rules. Current counts are
> **4,299 scored, 4,257 exact video (99.0%), 4,261 audio exact over all rows
> (4,259 scored; 99.1%), 4,222 both exact (98.2%), 42 video rows below 100 (40
> unique contents), 40 audio rows below 100 (39 unique contents), 18 unscored,
> 0 errors**. The 4,250 exact-audio target is now met, with 4,261 exact audio
> rows (11 rows above target).
>
> **2026-12-23 (PLD lastCycle + V=0 IRQ hcounter6 full rescan8).** After the
> PLD lastCycle + V=0 IRQ hcounter6 fix (`a61e685e`), the full corrected
> rescan8 was merged into the ledger. The only changed row is Mega-lo-Mania
> (Europe) (En,Fr,De) audio 99.8421 -> 100.0, serial-verified at
> 400/first-both-rendered; video was unchanged, 4 stale pass-B method rows were
> skipped and the 11 enhancement-chip rows were kept. Current counts are
> **4,299 scored, 4,257 exact video (99.0%), 4,262 audio exact over all rows
> (4,260 scored; 99.1%), 4,223 both exact (98.2%), 42 video rows below 100 (40
> unique contents), 39 audio rows below 100 (38 unique contents), 18 unscored,
> 0 errors**. The 4,250 exact-audio target is met at 12 rows above target.
>
> **2026-12-23 (LoROM/ExLoROM SRAM bank bit mapping full rescan9).** After the
> LoROM/ExLoROM SRAM bank bit mapping fix (`647eeff8`), the full corrected
> rescan9 was merged into the ledger. The only changed scored row is
> Thoroughbred Breeder III (Japan) video 99.608 -> 100.0, serial-verified.
> Picross NP Vol. 6 and Super Turrican 2 Beta2 capture failures were
> serial-reverified 100/100, 4 stale pass-B method rows were skipped and the
> 11 enhancement-chip rows were kept; audio was unchanged. Current counts are
> **4,299 scored, 4,258 exact video (99.0%), 4,262 audio exact over all rows
> (4,260 scored; 99.1%), 4,224 both exact (98.3%), 41 video rows below 100 (39
> unique contents), 39 audio rows below 100 (38 unique contents), 18 unscored,
> 0 errors**. The 4,250 exact-audio target remains met at 12 rows above target.
>
> **2026-12-23 (OAM biased-Y + `$213C` actual 2-clock latch + HDMA timing full
> rescan10).** After the OAM biased-Y + `$213C` actual 2-clock latch + HDMA
> timing fix (`380157eb`), the full corrected rescan10 was merged into the
> ledger. Audio gained 100 on 7 rows (Ashita no Joe (Japan), Nigel Mansell F-1
> Challenge (Japan), Nigel Mansell's World Championship Racing (Europe),
> (Europe) (Rev 1), (Germany) (En), (USA) and Troddlers (USA)). Video gained
> 100 on 3 rows (Star Glider (Japan) (Demo) and (Demo) (1992-09-23) 99.972 ->
> 100, Shodan Morita Shougi (Japan) 91.445 -> 100; serial-verified). Non-exact
> changes were Daibakushou Jinsei Gekijou - Dokidoki Seishun Hen (Japan)
> 95.7377 -> 95.7126, Hercules (USA) (Pirate) 71.7026 -> 71.601 and Pipe Dream
> (Japan) 71.0171 -> 68.3673. Four stale pass-B method rows were skipped and
> the 11 enhancement-chip rows were kept; Aladdin 2000 capture failed but the
> row was already unscored. Current counts are **4,299 scored, 4,261 exact
> video (99.1%), 4,269 audio exact over all rows (4,267 scored; 99.3%), 4,234
> both exact (98.5%), 38 video rows below 100 (37 unique contents), 32 audio
> rows below 100 (31 unique contents), 18 unscored, 0 errors**. The 4,250
> exact-audio target is met at 19 rows above target.
>
> **2026-12-23 (CGRAM low-byte latch full rescan11).** After the CGRAM low-byte
> latch fix (`e4cd52c3`), the full corrected rescan11 was merged into the
> ledger. Three video rows gained 100 (Bug's Life, A (USA) (Pirate) 89.732 ->
> 100, Emmitt Smith Football (USA) 99.721 -> 100, Porky Pig's Haunted Holiday
> (USA) (Beta 2) (Subgames) 79.688 -> 100); Super Siika (World) (Aftermarket)
> (Unl) improved 60.915 -> 61.731 without reaching 100; audio was unchanged.
> The 4 stale pass-B method rows (Hayazashi Nidan Morita Shougi (Japan),
> Mega Man X2 (USA), Mega Man X3 (USA), Power Rangers Zeo - Battle Racers
> (USA)) were skipped so the existing 120/last method and values remain; all
> four stay 100 video (including Power Rangers Zeo - Battle Racers 100.0, so
> there is no Zeo regression), where the fresh pass-B rows had proposed 400
> frames. The 11 enhancement-chip rows were kept and Aladdin 2000's capture
> failure left its already-unscored row unscored. Current counts are **4,299
> scored, 4,264 exact video (99.2%), 4,269 audio exact over all rows (4,267
> scored; 99.3%), 4,237 both exact (98.5%), 35 video rows below 100 (34 unique
> contents), 32 audio rows below 100 (31 unique contents), 18 unscored, 0
> errors**. The 4,250 exact-audio target is met at 19 rows above target.
>
> **2026-12-23 (GSU RAM 0xFF power-on full rescan12).** After the GSU RAM 0xFF
> power-on fix (`3449af71`), the full corrected rescan12 was merged into the
> ledger. Super Mario World 2 - Yoshi's Island (Europe) (En,Fr,De) video gained
> 100 (99.475 -> 100.0). Non-exact audio improvements were Stunt Race FX (USA)
> (Rev 1) 54.5977 -> 70.4609 and Wild Trax (Japan) (En) (Rev 1) 54.6009 ->
> 69.7459. Two transient full-rescan oracle capture failures were serially
> re-verified at 100.0 video / 100.0 audio and restored: Pachi-Slot Land -
> Pachipachi Coin no Densetsu (Japan) and Sonic The Hedgehog (USA) (Pirate)
> (Alt). The 4 stale pass-B method rows (Hayazashi Nidan Morita Shougi (Japan),
> Mega Man X2 (USA), Mega Man X3 (USA), Power Rangers Zeo - Battle Racers
> (USA)) were skipped keeping their existing 120/last rows; the 11
> enhancement-chip rows were kept and Aladdin 2000's capture failure left its
> already-unscored row unscored. Current counts are **4,299 scored, 4,265
> exact video (99.2%), 4,269 audio exact over all rows (4,267 scored; 99.3%),
> 4,238 both exact (98.6%), 34 video rows below 100 (33 unique contents), 32
> audio rows below 100 (31 unique contents), 18 unscored, 0 errors**. The
> 4,250 exact-audio target is met at 19 rows above target.
>
> **2026-12-24 (rescan18 full scan + EVENT-CC92 competition cart).** The full
> rescan18 on `9bcbb703` (direct colour `6aebf52e`, HDMA live state
> `0885511e`, mosaic `f3d713db`, display power-on `ebd0c84c`, open-bus MDR
> `7e7440de`, mode7 hflip `7f5659f7`, vblank re-arm `9bcbb703`) was merged
> with the EVENT-CC92 competition-cart fix `8f24289a`; intermediate rescans
> 13-17 were superseded by rescan18 and are not recorded as full ledger
> history. Video gained 100 on 16 rows (Ardy Lightfoot (Japan) 95.592 -> 100,
> Blues Brothers, The (Japan) (En) 97.618 -> 100 and (USA) 97.543 -> 100, Deae
> Tonosama Appare Ichiban (Japan) 0 -> 100, Energy Breaker (Japan) 13.395 ->
> 100, Hameln no Violin Hiki (Japan) 94.362 -> 100, Hanafuda Ou (Japan) 92.777
> -> 100, Itoi Shigesato no Bass Tsuri No. 1 (Japan) 99.648 -> 100, JWP Joshi
> Pro Wres - Pure Wrestle Queens (Japan) 90.47 -> 100, Nakajima Satoru
> Kanshuu - Super F-1 Hero (Japan) 9.375 -> 100, Pachinko Monogatari -
> Pachi-Slot mo Aru deyo!! (Japan) 96.917 -> 100, Rin Kaihou Kudan no Igo
> Taidou (Japan) 93.715 -> 100, Romance of the Three Kingdoms II (USA) 98.314
> -> 100, Super Sangokushi II (Japan) and (Rev 1) 96.6 -> 100, Wondrous Magic
> (Japan) 95.592 -> 100). Audio gained 100 on 8 rows (Deae Tonosama Appare
> Ichiban (Japan) 99.4291 -> 100, Hana no Keiji - Kumo no Kanata ni (Japan)
> 89.3343 -> 100, Nintendo Campus Challenge 1992 (USA, Europe) (Competition
> Cart) 99.5988 -> 100, Nintendo Challenge (Japan) (En) (Competition Cart)
> 99.5988 -> 100, Radical Psycho Machine Racing (USA) (Beta) and (Beta)
> (1991-08-14) 82.3966 -> 100, Super Bases Loaded (USA) 62.5612 -> 100, Super
> Professional Baseball (Japan) 92.7256 -> 100). Non-exact audio shifts were
> Hercules (USA) (Pirate) 71.601 -> 71.1156 and Pipe Dream (Japan) 68.3673 ->
> 70.9999. Nintendo Challenge (Japan), Nintendo Campus Challenge 1992 and
> Magical Quest (Europe) (Rev 1) were serially re-verified on `8f24289a` at
> 100.0 video/audio; without EVENT-CC92 the competition carts showed 0 video /
> 68.6 audio. The 4 stale pass-B method rows (Hayazashi Nidan Morita Shougi,
> Mega Man X2 (USA), Mega Man X3 (USA), Power Rangers Zeo - Battle Racers
> (USA)) were skipped, retaining their 120/last rows at 100.0, the 11
> enhancement-chip rows were kept and Aladdin 2000's capture failure left its
> already-unscored row unscored. At rescan18 counts were **4,299 scored, 4,281
> exact video (99.6%), 4,277 audio exact over all rows (4,275 scored; 99.4%),
> 4,261 both exact (99.1%), 18 video rows below 100 (17 unique contents), 24
> audio rows below 100 (24 unique contents), 18 unscored, 0 errors**. The 4,250
> exact-audio target is met at 27 rows above target.
>
> **2026-12-24 (serial post-rescan18 Derby Stallion 96 update).** The
> BSC-1A5M-02 3 MiB mapping fix (`f704cd45`) was applied serially after
> rescan18 (not a second full rescan): Derby Stallion 96 (Japan) video went
> 68.867 -> 100.0 (audio 100.0, serial-verified at 120 frames), while Sound
> Novel Tsukuru (Japan) was already 100/100 without change. Current counts are
> **4,299 scored, 4,282 exact video (99.6%), 4,277 audio exact over all rows
> (4,275 scored; 99.4%), 4,262 both exact (99.1%), 17 video rows below 100 (16
> unique contents), 24 audio rows below 100 (24 unique contents), 18 unscored,
> 0 errors**. The 4,250 exact-audio target remains met at 27 rows above
> target.
>
> **2026-12-24 (serial post-rescan18 PowerFest 94 update).** The EVENT-PF94
> PowerFest 94 competition board model (`680f9acf`) was applied serially after
> rescan18 (not a second full rescan): both PowerFest 94 (USA) Competition Cart
> rows (1m and 10k points) went 71.402 -> 100.0 video and 25.2826 -> 100.0
> audio at 400 frames, serial-verified on the final binary. Current counts are
> **4,299 scored, 4,284 exact video (99.6%), 4,279 audio exact over all rows
> (4,277 scored; 99.4%), 4,264 both exact (99.1%), 15 video rows below 100 (14
> unique contents), 22 audio rows below 100 (22 unique contents), 18 unscored,
> 0 errors**. The 4,250 exact-audio target remains met at 29 rows above target
> (all rows).
>
> **2026-12-24 (serial post-rescan18 Super Siika update).** The ares-performance
> CGRAM latch behavior fix (`b7651a4c`, cherry-pick of `5fd1ec3e`) was applied
> serially after rescan18 (not a second full rescan): Super Siika (World)
> (Aftermarket) (Unl) video went 61.731 -> 100.0 while audio stayed 100.0 at 120
> frames, serial-verified on the final binary. Current counts are **4,299
> scored, 4,285 exact video (99.6%), 4,279 audio exact over all rows (4,277
> scored; 99.4%), 4,265 both exact (99.2%), 14 video rows below 100 (13 unique
> contents), 22 audio rows below 100 (22 unique contents), 18 unscored, 0
> errors**. The 4,250 exact-audio target remains met at 29 rows above target
> (all rows).
>
> **2026-12-24 (serial post-rescan18 Best of the Best update).** The PPU
> write-only register open-bus/MDR read fix (`2d3d8f06`, cherry-pick of exp
> `377f99e3`, matching ares `PPU::readIO`) was applied serially after rescan18
> (not a second full rescan): Best of the Best - Championship Karate (Europe),
> (Europe) (Beta 1) and (Europe) (Beta 2) video all went 42.259 -> 100.0 while
> audio stayed 100.0 at 120 frames, serial-verified on the final binary; the USA
> variant was already 100/100. Current counts are **4,299 scored, 4,288 exact
> video (99.6%), 4,279 audio exact over all rows (4,277 scored; 99.4%), 4,268
> both exact (99.2%), 11 video rows below 100 (10 unique contents), 22 audio
> rows below 100 (22 unique contents), 18 unscored, 0 errors**. The 4,250
> exact-audio target remains met at 29 rows above target (all rows).
>
> **2026-12-24 (serial post-rescan18 Pagemaster update).** The HTIME=0
> horizontal IRQ poll alignment fix (`73f39740`, cherry-pick of exp
> `2fd18abf`, matching ares `CPU::irqPoll` hcounter-6) was applied serially
> after rescan18 (not a second full rescan): Pagemaster, The (USA) audio went
> 96.9201 -> 100.0 while video stayed 100.0 at 400 frames, serial-verified on
> the final binary. Current counts are **4,299 scored, 4,288 exact video
> (99.6%), 4,280 audio exact over all rows (4,278 scored; 99.5%), 4,269 both
> exact (99.3%), 11 video rows below 100 (10 unique contents), 21 audio rows
> below 100 (21 unique contents), 18 unscored, 0 errors**. The 4,250
> exact-audio target remains met at 30 rows above target (all rows).
>
> **2026-12-24 (rescan19 full scan on `aab158a8`).** The full rescan19 on
> `aab158a8` (timer-2 reset on `$F1` writes) re-measured all 4,317 rows and
> was merged into the ledger. Audio gained 100 on 10 rows (Air Cavalry (Europe)
> 99.2194 -> 100, Air Cavalry (USA) 98.5543 -> 100, Bishoujo Senshi Sailor
> Moon - Another Story (Japan) 65.5647 -> 100, Daibakushou Jinsei Gekijou -
> Dokidoki Seishun Hen (Japan) 95.7126 -> 100, Doom (USA) 92.5262 -> 100,
> Isozuri - Ritou Hen (Japan) 82.2353 -> 100, NFL Football Game (USA) (Proto)
> 95.0774 -> 100, Super Off Road (Europe) 67.4353 -> 100, Super Off Road
> (Japan) (En) 81.5877 -> 100, Taikyoku Igo - Goliath (Japan) 68.2277 -> 100);
> video was unchanged. Non-exact audio shift was Pipe Dream (Japan) 70.9999 ->
> 70.6953. Four rows whose parallel rescan scores were transient
> capture/timing artifacts were serially re-verified and restored: Hat Trick
> Hero (Japan) (En) and Heiwa Pachinko World 3 (Japan) at 100/100 @120 frames,
> Super Famista 4 (Japan) at 400 frames first-both-rendered and Tecmo Super NBA
> Basketball (USA) (SNS-XM) at 400 frames, all 100/100. The 4 stale pass-B
> method rows (Hayazashi Nidan Morita Shougi, Mega Man X2 (USA), Mega Man X3
> (USA), Power Rangers Zeo - Battle Racers (USA)) were skipped, retaining their
> existing 120/last rows; the 11 enhancement-chip rows were kept and Aladdin
> 2000's capture failure left its already-unscored row unscored. Current counts
> are **4,299 scored, 4,288 exact video (99.7%), 4,290 audio exact over all
> rows (4,288 scored; 99.7%), 4,279 both exact (99.5%), 11 video rows below 100
> (10 unique contents), 11 audio rows below 100 (11 unique contents), 18
> unscored, 0 errors**. The 4,250 exact-audio target remains met at 40 rows
> above target (all rows).
>
> **2026-12-25 (serial Pipe Dream update after HDMA direction-bit fix).** The
> HDMA transfer direction-bit fix (`30135095`, cherry-pick of exp `c6a9ce27`,
> matching ares `Channel::transfer` where DMAP bit 7 selects B->A) was applied
> after rescan19: the power-on channel 6 state has DMAP=$FF, so Pipe Dream
> (Japan) enabling channel 6 via $420C=0x40 without configuring it read the B
> bus and wrote the A bus instead of writing its wrapped target $2100
> (INIDISP); the old A->B path clobbered INIDISP with 0 every scanline. Pipe
> Dream (Japan) was serial-verified at 120 frames on the final binary: video
> went 0.0 -> 100.0 (matches the ares blue field) and audio went 70.6953 ->
> 68.5198 (still non-exact). Current counts are **4,299 scored, 4,289 exact
> video (99.8%), 4,290 audio exact over all rows (4,288 scored; 99.7%), 4,279
> both exact (99.5%), 10 video rows below 100 (9 unique contents), 11 audio
> rows below 100 (11 unique contents), 18 unscored, 0 errors**. The 4,250
> exact-audio target remains met at 40 rows above target (all rows).
>
> **2026-12-25 (HDMA reload read + inline HDMA-during-DMA timing).** The
> ares-faithful HDMA timing fix (`e39a37c5`) makes `Channel::hdmaReload`
> perform its unconditional first table-counter read on every line, even while
> the low seven bits of `lineCounter` still count down the current block, and
> services pending HDMA inside general-purpose DMA at ares `CPU::dmaEdge`
> points: align the transfer to the DMA clock, consume the raw queued HDMA cost
> under the `dmaTransferring` age gate, and pause a same-channel DMA with the
> trailing stall rounding. Both changes have regression tests. Serial
> verification at 120 frames on the final binary: Pipe Dream (Japan) audio
> 68.5198 -> 70.6753 (video stays 100.0) and Hercules (USA) (Pirate) audio
> 71.1156 -> 71.1187; both remain non-exact. Residual 113 exact is 102/113
> unchanged (no exact losses or gains) and controls are 17/17. Current counts
> are **4,299 scored, 4,289 exact video (99.8%), 4,290 audio exact over all
> rows (4,288 scored; 99.7%), 4,279 both exact (99.5%), 10 video rows below 100
> (9 unique contents), 11 audio rows below 100 (11 unique contents), 18
> unscored, 0 errors**. The 4,250 exact-audio target remains met at 40 rows
> above target (all rows).
>
> **2026-12-25 (HDMA APU port writes through the step APU actor).** The
> HDMA-to-APU peer-routing fix (`a7a5c16d`, cherry-picked from `80612e46`)
> routes HDMA $2140-$2143 writes to the peer-owned APU: during `Snes::step`
> the real APU lives in the `ApuPeer` while `self.apu` is a placeholder, so
> HDMA channel writes to $2140-$2143 were lost. Writes are now buffered with
> the HDMA trigger clock and applied to the peer in FIFO order while
> synchronizing the S-SMP (ares `CPU::writeAPU` ares/sfc/cpu/io.cpp:158,
> `SMP::portWrite` ares/sfc/smp/io.cpp:20,
> `CPU::hdmaRun`/`Channel::hdmaTransfer` ares/sfc/cpu/dma.cpp:30-41,199-221).
> Serial verification at 120 frames on the final binary: N-Warp Daisakusen
> (World) (Aftermarket) (Unl) audio 24.3536 -> 100.0 (exact) and (World)
> (v1.1) (Aftermarket) (Unl) audio 22.6873 -> 100.0 (exact), video stays
> 100.0. Residual 113 exact is 102/113 -> 104/113, no exact losses; both
> N-Warp rows gained and no other residual row changed; controls are 17/17.
> Current counts are **4,299 scored, 4,289 exact video (99.8%), 4,292 audio
> exact over all rows (4,290 scored; 99.8%), 4,281 both exact (99.6%), 10
> video rows below 100 (9 unique contents), 9 audio rows below 100 (9 unique
> contents), 18 unscored, 0 errors**. The 4,250 exact-audio target remains met
> at 42 rows above target (all rows).

The 36 errors are 15 unsupported 512x448 interlaced images, 11 archives with
no SNES member, 2 headerless/invalid images, 2 too-small images, 3 missing
ares frame dumps, 2 ares capture stalls and 1 unsupported 512x480 image.

Final-frame video parity is noisy on animated games and mode transitions; low
values are not necessarily rendering errors. Audio parity is much more stable.
The PAL correction deliberately reran all 761 PAL records after fixing country
detection; without it, PAL games were compared with NTSC geometry.

## Page integration

`compatibility/app.js` fetches `accuracy.jsonl` alongside `games.json` and
shows the NES geometry percentage and steady-state percentage in the Accuracy
column. The column is empty for entries without a record. The page is deployed
per system, not per ROM.
