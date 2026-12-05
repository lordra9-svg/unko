# NES below-100 campaign — measured triage (2026-11-28)

Scope: the ares ledger `compatibility/accuracy-ares.jsonl` (7,101 records, 7,051 `ok`,
50 `error`) and the campaign policy already implemented in
`tools/ares-nes-accuracy/build_shortfall.py` (unlicensed/pirate/beta/BIOS/aftermarket/proto
dumps excluded from the walk-through).

## What "524 below 100" actually is

The reported number is stale. Re-running the policy on the current ledger:

| measure | count |
|---|---|
| all measured records below 100 | 2,381 |
| excluded by policy (Unl/Pirate/Beta/BIOS/Aftermarket/Proto) | 1,853 |
| **campaign list (policy) below 100** | **528** |
| campaign-list load errors | 27 |

**After the 2026-11-28 full re-measure** (branch `tools/metric-exclude-uniform-frames`,
commits `ad108aa` + `7590387`): campaign list **519**, exact-100 rows **4,670** (was 4,370),
9 rows unmeasured (both engines uniform for all 90 frames), 2 rows newly `error` because ares
itself captures a blank frame. 134 rows rose from warm-up exclusion; 39 fell slightly and
**every one has `excluded_frames == 0`** — those were stale, measured before commit `146fc27`,
and the drop is the NMI change, not the metric. Real target set is now **58 rows below 95%
across 45 base titles**.

So the backlog is **528**, not 524, and the 1,853 excluded rows must never be mixed into it.

A second trap: the ledger spans two metric eras. 5,614 records predate the index metric and
carry `geometry_pct`, which is a naive same-frame score and is below 100 for 5,613 of 5,614
records *by construction* (e.g. Argus: `geometry_pct` 77.5, `steady_geometry_pct` 100.0).
`build_shortfall.py::score()` already prefers `steady_geometry_pct`, then `video_pct`. Any
report that reads `geometry_pct` directly invents thousands of false failures. Do not do that.

## Shape of the 528

| band | rows |
|---|---|
| > 99.99 (roughly 1–50 pixels) | 161 |
| 99.9–99.99 | 67 |
| 99–99.9 | 120 |
| 95–99 | 68 |
| 75–95 | 62 |
| 50–75 | 19 |
| 10–50 | 10 |
| < 10 | 21 |

416 of 528 (79%) are ≥ 95%. 228 are ≥ 99.9%. Only 112 rows are below 95% and therefore
plausibly real content divergence.

Tight-band structure (161 rows > 99.99): all `metric: nes-index`, all 120 frames,
**131 of 161 have `index_shift = -1`**, 137 of 161 have `final_video_pct = 100`, and values
cluster at exactly 99.9999 (48 rows) — one or two differing pixels. This is a frame-phase /
metric-alignment signature, not 161 independent bugs.

## Clusters (base title, not row)

112 rows below 95% collapse to 80 base titles; 19 base titles have multiple variants:

- Zelda (10 rows, all 91.11, shift −1, final 100) — one root cause, flagship.
- Dynamite Bowl (4 rows, 93.0, final 0).
- Swords and Serpents (3 rows, 61–63).
- Rambo (3 rows, 83.33), Terminator 2 (3 rows, known open), Digital Devil Story II (2, known open).
- Hebereke (2, 90.3), Tecmo Super Bowl (2, 81.11), Fantasy Zone (2, 84.42),
  Major League Baseball (2, 65.56), Iron Tank (2, 90–92), Oeka Kids (2), Thexder (2).
- Twenty rows at 0.00 / final 0.0 are *not* one cluster: headers span mapper 12 sub 1/8,
  mapper 1, mapper 4, mapper 23 sub 2, mapper 25 sub 3, mapper 26, mapper 3 sub 2,
  mapper 68 sub 1 and mapper 152. Mapper 152 is implemented and unit-tested, so "0%" here
  means a session/boot or CHR-window problem, not a missing mapper.

## Decision log

**2026-11-28 — boot palette is not scored.** The Zelda cluster was root-caused and dismissed as a
non-bug: 8 fully-differing frames out of the 90 scored frames is exactly 91.111%, and frames
38–119 are byte-identical to ares. The 8 frames are the warm-up blank screen, rendered from
`$3F00` before the guest writes it. Unko boots palette RAM to 0, ares to `cgramBootValue[0] = 0x09`;
NESdev *PPU power up state* says palette RAM is **unspecified** at power-on and the warm-up screen
is a solid colour based on `$3F00`. No hardware evidence prefers either byte.

Decision (user): keep palette boot at 0 (no ares constant baked in) and stop scoring frames whose
content is hardware-unspecified. Metric rule: **a frame is scored only if at least one of the two
frames is non-uniform; if both are uniform the frame leaves the numerator and denominator**. A
uniform-vs-content frame is still scored as 0, so real divergence cannot be hidden.

## Mapper map of the 58 rows below 95% (measured 2026-11-28)

Every remaining hard row resolves to a zip under the No-Intro tree; headers read directly.

> **Correction (2026-11-28):** an earlier version of this table decoded the iNES
> mapper as `(flags6>>4) | (flags7 & 0xF0)` and mislabelled four NES 2.0 titles as
> mapper 12. NES 2.0 adds `(byte8 & 0x0F) << 8`. Those four are **mapper 268
> (Coolboy)**; mapper 12 has **no** rows below 95%. Re-derived with the correct
> decode.

| mapper | sub | rows | titles |
|---|---|---|---|
| 1 | 0 | 12 | 100 Man Dollar Kid (58.9), Bikkuriman World (69.6), Treasure Master (73.1), NTF2 System Cart (77.5), Prince Valiant (89.9), Battle Stadium (90.3), … |
| 3 | 2 | 8 | Minna no Taabou (0.00), Tokoro-san (38.3), Mickey Mouse ×2, Dynamite Bowl ×4 |
| 2 | 2 | 5 | Super Pitfall ×2 (41.5), Swords and Serpents ×3 (61–63), Castelian (79.6) |
| 0 | 0 | 4 | Ice Hockey VC (90.7), Thexder ×2 (93.7), NTF2 Test (94.2) |
| 4 | 0/3 | 4 | Terminator 2 ×3 (75.5–75.9), Super Turrican (84.1) |
| 268 | 0/1/8 | 4 | Rod Land ×2 (0.00), Star Wars LRG (0.00), 8 Eyes (71.3) — **no ares oracle** |
| 19 | 3 | 2 | Digital Devil Story II ×2 (45.4) |
| 69 | 0 | 2 | Hebereke ×2 (90.3) |
| 68 | 1 | 2 | Nantettatte!! Baseball ×2 (0.00) |
| 96 | 0 | 2 | Oeka Kids ×2 (86–88) |
| 66 | 0 | 2 | Super Mario Bros. + Duck Hunt ×2 (92.6) |
| 154, 48, 23/2, 80, 25/1, 5 | | 6 | Devil Man (27.7), Flintstones (90.4), Kid Dracula (0.00), Kyonshiizu 2 (94.9), Racer Mini Yonku (26.6), Suikoden (38.9) |

Mapper 26 (Esper Dream 2, Mouryou Senki Madara) and mapper 152 (Gegege no Kitarou 2,
Pocket Zaurus, Arkanoid II) are no longer in this table: both were fixed and measure 100.000.

**Rejected hypothesis (do not re-run):** the mapper-2/2 cluster is *not* a missing bus
conflict. ares maps mapper 2 to `HVC-UOROM` and `hvc-uxrom.cpp::writePRG` assigns
`programBank = data` with no AND, exactly like `UxRom::prg_write`. Its `readPRG` fixes
`$C000` to the last bank, which unko also does. All six ROMs are 128 KiB PRG / 8 KiB CHR RAM,
vertical, no battery. So the 41–80% scores have a different cause.

## Widened-shift probe — measured 2026-11-28, rejected

A scratch copy of `rerun_index.py` (window −32..+32, writing only to
`/tmp/opencode/shiftprobe/`) re-measured the 51 rows below 95%. It is **not** a
licence to widen the metric.

Why it is rejected as-is:

- Agreement skips frames whose shifted partner falls outside 0..119. A +27 shift
  compares only 63 of the 90 scored frames, so the denominator shrinks and a
  static boot screen can score 100. `Battle Stadium` jumped to `100.000 steady`
  with `0.000 final` and `70.00 seq` — a perfect score built from a subset.
- Optima cluster hard on the window edges (`+32`, `−32`, `+27`, `−26`), which
  means the true offset is outside the range or the match is degenerate. A score
  that improves by relaxing the window is not evidence of accuracy.

What it *is* useful for: separating boot-phase from content divergence. Titles
whose score barely moves when the window is widened have a real content bug and
are the right targets:

| title | ±3 | wide | reading |
|---|---|---|---|
| Digital Devil Story II ×2 | 45.36 | 47.19 | real content divergence |
| Terminator 2 (Japan) | 75.88 | 76.45 | real |
| Castelian (Europe) | 79.63 | 79.63 | real |
| Devil Man (Japan) | 27.69 | 27.72 | real |
| Racer Mini Yonku | 26.63 | 26.63 | real |
| Treasure Master | 73.10 | 74.10 | real |
| Swords and Serpents (Europe) | 61.11 | 61.11 | real |
| Battle Stadium / Mickey Mouse / Dynamite Bowl | 90–94 | 96–100 | boot-phase dominated |
| Super Pitfall ×2 | 41.5 | 58.1 at +32 (edge) | inconclusive |

**Decision:** keep the metric at ±3. These titles need a content-anchored
comparison (align on the first frame with content), not a wider blind window.
That is a separate, testable change and must not be slipped in as a score fix.

## Fixes landed (2026-11-28)

| commit | fix | rows |
|---|---|---|
| `3722108` | VRC6b (m26) applied the A0/A1 swap to `$6000-$7FFF` PRG-RAM writes; only `$8000-$FFFF` registers are swapped | Esper Dream 2, Mouryou Senki Madara → 100 |
| `ccb6ff4` | m152 bus-conflict byte now read via `prg_read(address)`, so `$C000-$FFFF` uses the fixed last bank instead of the switchable one | Gegege no Kitarou 2, Pocket Zaurus, Arkanoid II → 100 |
| `0fb005b` | PPU presented the live buffer; the CPU instruction in flight stepped 5–8 dots into the next frame's scanline 0 and overwrote x=0..k. Now latches the completed frame at vblank (scanline 241) | Lolo 2/3, Asmik-kun Land, Parasol Henbee → 100 |

| `dd57116` | m154 (Namco 3453) shares `DxRom` with 76/88/95/206 but sets **CHR A16** on its four 1 KiB banks at `$1000-$1FFF`; the shared core read the lower 64 KiB | Devil Man 27.686 → 100 |

| `3a019fd` | VRC4b (m25 sub 1) wires chip A0/A1 to CPU A1/A0, so registers are `$x000,$x002,$x001,$x003`; unko used the VRC4f order and swapped every CHR nibble pair. Also widened `$9000-$9003` to mirroring 0/1 and swap 2/3, matching ares | Racer 26.63 → 99.994, Gradius II 98.71 → 100, Bio Miracle 97.23 → 100 |

The third was the first *class* fix: 5 of 9 sampled near-miss titles had **every**
differing pixel on scanline 0, x<8, on 2–3 frames of 90. Static scenes hid it;
palette fades exposed it. Verified by removing the latch: the regression test
fails, and the five titles drop back to 99.999x.

Follow-up metric fix (`42b2649`): the warm-up uniformity test ignored the PAL
mask. It tested all 256x240 pixels and anchored the colour comparison at
`x[0]`, which for PAL is a clipped border pixel. ares' 63-pixel border made a
genuinely blank PAL boot frame look non-uniform, so 5 frames were scored
instead of excluded. Zelda PAL 92.031 → 97.444 (the rest is a real PAL content
difference — unko PAL renders the NTSC image, ares PAL does not). NTSC is
unaffected (`mask is None` path unchanged).

Also from the frame-latch fix: `Legend of Zelda, The (USA)` went 98.7952 →
**100.000**. Its single frame-37 miss was the next-frame leakage, not a content
bug — the earlier "real content boundary" reading was wrong.

### Cycle-level differential harness (2026-11-28)

Built the observation tool the remaining clusters need, instead of more per-title guessing.

- **unko side (already in repo):** `crates/unko-nes/examples/exectrace.rs` —
  `cargo run -p unko-nes --features apu-trace --example exectrace -- <rom> <frame>`
  runs `<frame>` frames, then prints `cycle pc` for the next frame.
- **ares side (local build only, env-gated):** `ares/fc/ppu/ppu.cpp` defines
  `u64 aresDbgFrame` and increments it in `PPU::frame()`; `ares/fc/cpu/cpu.cpp` writes
  `frame pc` per instruction to `$ARES_PC_TRACE` when that variable is set. No effect on
  normal runs. Rebuild with `ninja -j2` in `refs/ares/build_headless`.

**First result on DDS II.** Run ares with `--frames 20` and `ARES_PC_TRACE=…`, unko with
`exectrace <rom> 11`, then align on the nametable-clear sequence:

- ares timeline: `F80C/F80F` spin (f0–f4), scheduler `FD7E` (f5), clear `EFEE/EFF1/EFF2` (f6),
  main loop `F898/F89A` (f7), draw routines `EF65` (f9) and `EFB5` (f10).
- unko timeline: `F80C/F80F` at f6, `F9A3/F9A5` at f9, main loop only by f31.
- Aligned on `EFF7`/`F970`: **5,741 instructions identical**, then the traces split at a
  frame boundary — unko takes the NMI at `F8BC`, ares is still in the `F898` main loop.
- The `$EFEE` loop is `STA $2007; INY; BNE` inner / `DEX; BNE` outer (2 KiB clear), so aligning
  on it mid-loop produces false divergences — this cost one wrong reading.

**Cycle stamps added** (`frame clock pc`), and the diff now works by aligning on a shared
program point rather than frame number. Comparing ares' frame 7 against unko's frame 13 —
both the NMI immediately after the nametable clear — gives **31 identical instructions**, then
a real split:

```
F90F  AD D7 03   LDA $03D7
F912  F0 03      BEQ -> $F917
F914  20 F3 F9   JSR $F9F3     <- unko takes this
F917  20 70 F9   JSR $F970     <- ares takes this
F91A  EE 01 03   INC $0301
F91D  20 A8 FC   JSR $FCA8
```

So the two engines disagree on **`$03D7`** at the same program point: nonzero in ares (falls
through to `$F970`, the draw path), zero in unko (branches to `$F9F3`, the script/sleep path
that ends up setting `$030D = 0x80`). That is the DDS II divergence at instruction level, and
it explains why unko sleeps while ares draws.

**`$03D7` write log (2026-11-28).** ares, 20 frames, frame/clock/PC/value:

```
f5  FD80  00
f8  E2E5  0F
f8  FA13  00
f11 E2E5  0F
f11 EE26  00
```

So ares only ever holds `0x0F` between the `E2E5` write and the following `FA13`/`EE26`
clear, i.e. briefly. That matters: at the NMI *before* the `E2E5` write the flag is `00` and
ares should take the same `$F9F3` branch as unko. The earlier "ares takes `$F917`" pairing
therefore came from an NMI *after* an `E2E5` write, so the two traces were compared at
slightly different points after all. The attribution to `$03D7` stands as the observable
difference, but which NMI pairs with which is not yet settled.

**unko-side hook failed and was reverted.** A log inserted in `impl CpuBus for System::write`
(`system.rs:2559`) produced **zero** lines — not for `$03D7`, not even for `$030D`, which
provably changes — so `unko trace` does not route CPU writes through that method in this
build. Any further write-level comparison must first find the bus path the trace core actually
uses; the worktree was restored clean.

**Disassembly correction (2026-11-28): `$03D7` is not a flag — it is a 32-byte nametable row
buffer.** Around the write site:

```
E2D8  A9 0F        LDA #$0F
E2DA  9D D7 03     STA $03D7,X      ; fill buffer
E2DD  E8           INX
E2DE  A0 00        LDY #0
E2E0  B1 BB        LDA ($BB),Y
E2E2  9D D7 03     STA $03D7,X
...
FA00  A0 00        LDY #0
FA02  B9 D7 03     LDA $03D7,Y     ; flush buffer to VRAM
FA05  8D 07 20     STA $2007
FA08  C8           INY
FA09  C0 20        CPY #$20
FA0B  90 F5        BCC $FA02
FA0D  20 E1 FA     JSR $FAE1
FA10  8D D7 03     STA $03D7        ; clear first byte
FA13  60           RTS
```

So `$F912 LDA $03D7 / BEQ` is testing **"is the row buffer empty?"**, not a persistent game
state. That makes the earlier "$03D7 differs between ares and unko" attribution **pairing
artefact**: at an NMI where the buffer holds a pending row, ares would also take `$F9F3`. The
buffer explanation supersedes that reading.

The one difference that does survive the disassembly is the sleep call itself:

```
E50B  8D 0D 03   STA $030D      ; A = 0x80 -> sleep 128
E50E  F0 0D      BEQ ...
E510  20 69 FD   JSR $FD69      ; yield to scheduler
E513  AD 0B 03   LDA $030B
E516  D0 05      BNE ...
E518  CE 0D 03   DEC $030D
E51B  D0 F3      BNE ...
E51D  60        RTS
```

unko's write log shows `pc=E2E2 $03D7=0F`, `pc=E50B $030D=80`, `pc=FA10 $03D7=00` — i.e. it
takes the sleep. ares writes `$03D7` at `E2E5/FA13` on the same schedule but **never** writes
`$030D`. So the live question is narrower than "$03D7": why the `JSR $E50B` (with A=0x80) is
reached in unko and not in ares. There are 40 `JSR $E50B` call sites, so the next step is
pinning which caller runs.

**Caller identified (2026-11-28).** Logging the stack return address at the `$030D` store:

```
WRITE pc=E50B a=030D v=80 ret=DC31
WRITE pc=E518 a=030D v=80 ret=DC31
```

So the sleep is entered from **`$DC31`** — the script-engine region around `$DC27`/`$DC2E` that
the earlier ares trace never executed at all (0 hits for `DC27`, `DC2B`, `DC31` across 20
frames). The question is therefore not "why is `$030D` different" but **"why does the script
engine dispatch this command in unko and not in ares"**, which is a script-pointer/state
question in `$0300-$0317`.

Method note: the probe only fires when placed at the top of `System::write`. Inserted inside
the `if address < 0x2000` block it silently never ran, and a stale cargo fingerprint made a
rebuild look successful (`strings` showed the old format string). If a probe appears to do
nothing, verify the binary actually contains the new format string before concluding anything —
that cost two wasted builds here.

Not yet determined: **what sets `$03D7`**. The ROM has 38 `STA $03D7` sites plus 7 indexed
writes, so the next step is logging writes to `$03D7` in both engines from the clear onward and
finding the first one whose value differs. That is a targeted follow-up, not another hunt.

Note on method: aligning `F8BC` by *frame number* rather than program point would compare
different points and is invalid (ares runs this sequence around frames 7-9, unko around 13).

### Dot-257 open-bus quirk — implemented, measured, rejected (2026-11-28)

Implemented the ares-faithful `$2000` dot-257 override (rendering on, dot 257, `t` nametable X
from the CPU open bus) with synthetic test `ppu_ctrl_dot_257_reads_open_bus_nametable_x`
(fails before with `left: 1024 right: 0`, passes after). Measured 120 frames:

| title | baseline | with quirk |
|---|---|---|
| Terminator 2 (USA) | 99.9931 | **99.9772** |
| Terminator 2 (Japan) | 99.9913 | **99.8924** |
| Terminator 2 (Europe, PAL) | 100.0000 | 100.0000 |
| Super Mario Bros. 3 (USA) | 99.9961 | 99.9961 |
| Kirby's Adventure (USA) | 100.0000 | 100.0000 |
| Battletoads (USA) | 100.0000 | 100.0000 |

T2 got **worse**, controls held, so the change was reverted per the pre-agreed rule and nothing
was committed. The likely reason is bus phase: ares' `openBus` at that instant is not the
pre-write value unko supplied. Resolving it is a bus-ordering question, not a PPU one — do not
re-attempt the quirk without settling what the CPU bus holds at a dot-257 write.

### Dynamite Bowl — no scroll shift, ares renders backdrop where unko draws (2026-11-28)

Frame 61 at the best global shift (+3): 6,058 differing pixels across rows 48–122. A search over
±16 px in x and y finds **no alignment that improves it** (every offset stays at 31.55% of the
band), so this is not a scroll or tilemap-offset error.

The differing pixels are not tile-shaped either — they are distributed evenly across every
column-mod-8 and row-mod-8 class — and the palette pairs are decisive:

```
(ours 12, ares 15) x4375
(ours  1, ares 15) x1683
```

ares paints **index 15 (backdrop)** across a region where unko draws actual tiles. So unko is
drawing content ares leaves blank, not the other way round. That is a different failure from a
wrong CHR bank (which would show wrong tiles on both sides) and from a scroll shift.

**Nametable comparison at frame 61 (2026-11-28): byte-identical.** Dumped all 1,024 bytes of
CIRAM from both engines at frame 61 (`ARES_CIRAM_DUMP` in the local ares build, and an
`UNKO_CIRAM_DUMP` probe in `System::run_frame`):

```
bytes differing: 0
row 10 unko: 75 75 75 75 75 75 75 75
row 10 ares: 75 75 75 75 75 75 75 75
```

Zero differences. **This overturns the previous entry's claim that it is not a CHR-bank
problem.** With identical nametables the engines are fetching the same tile indices, so pixels
can only differ through the **pattern data (CHR bank / CHR contents)** or, in principle, the
palette — but palette cannot change a colour *index*, only its RGB, so CHR is the live
candidate. The remaining difference is that ares renders tile `$75` as blank (backdrop 15)
while unko renders non-zero bits (indices 12/1).

So Dynamite Bowl is back to being a CHR-bank/pattern question after all, and the earlier
"wrong CHR bank would show wrong tiles on both sides" reasoning was wrong: a wrong bank makes
*one* engine draw different art, which is exactly the observed signature.

**CHR and nametable both identical — the difference is where content appears (2026-11-28).**
Dumped tile `$75`'s pattern bytes through the mapped CHR from both engines at frame 61:

```
unko tile75:    7f ff ff ff ff ff ff 7f 7f ff ff ff ff 7f 1f 00
ares tile75:    7f ff ff ff ff ff ff 7f 7f ff ff ff ff 7f 1f 00
identical: True
```

So nametable (0/1024 differing) **and** CHR are identical. Yet the rendered frames differ, and the
row profile explains how:

```
ares content rows: 137..166   (30 rows)
unko content rows:  48..166   (105 rows)
```

Both engines **agree exactly on rows 137–166** and differ only where **ares is blank (index 15)
on rows 48–136 while unko draws**. With identical nametables and identical CHR, that is not a
tilemap, CHR-bank or palette error — the two are showing the same screen at a **different
vertical scroll/animation phase**, and the ±3 global shift does not compensate for it because
the content is moving upward over time.

This supersedes both earlier framings for this title ("wrong CHR bank" and "unko draws a region
ares considers empty"). Dynamite Bowl is a **scroll-phase** difference, which is why no shift
search over a single frame and no CHR/nametable comparison could settle it.

**Per-frame top-content-row (2026-11-28), which settles the shape of it:**

```
frame  unko_top  ares_top  delta
   48      137       137     0
   52      137       137     0
   56      137       137     0
   60      137       137     0
   64       48       137   -89   <- only this frame differs
   68       48        48     0
   72..116  48        48     0
```

The two engines agree on every sampled frame except the **transition**: unko switches screens at
frame 64, ares at ~68. So the 94.5% score comes from a handful of transition frames, not from a
persistent band (my earlier "105 vs 30 content rows" reading was a single-frame snapshot taken
mid-transition). This is a **~4-frame screen-change phase offset** — the same class as Zelda PAL
and Terminator 2, and not fixable by a mapper/CHR/nametable change.

**Repository incident (same session).** A server restart truncated four loose git objects and
left `docs/plans/nes-below-100-campaign.md` at 0 bytes. The commit was already pushed, so
recovery was: delete the empty objects, `git fetch --refetch --filter=blob:none origin main`,
then `git checkout origin/main -- <file>`. `git fsck --full` is clean afterwards and the ledger
reads 7,101 records / 351 / 36 / 4,859, unchanged. No `git reset --hard` was used (destructive,
needs approval); the safe checkout restored the file.

### Dynamite Bowl is not the same defect

Its residual is **broad bands**, not one scanline: frame 61 touches 75 rows (48–122), frames 64
and 85 touch 104–105 rows (48–166), with per-row counts rising smoothly. That is a region
rendered from the wrong tilemap/scroll, not a latch boundary, so it needs a different
investigation from T2.

## Terminator 2 — one-scanline split narrowed to the dot-257 latch (2026-11-28)

`Terminator 2 - Judgment Day (USA)` is 99.9931% and `(Japan)` 99.991%: 382 differing pixels
over 6 frames, **one scanline per frame** (rows 74, 81, 93, 98, 99, 110), full width, pairs
`(48,15)`, `(16,15)`, `(15,0)`, `(0,15)`. Not animation phase (per-frame local shifts still
leave 25–98 px).

Cause narrowed: the split is driven by a **mid-frame `$2000` write**, not `$2005/$2006`.
`$2000 = 0x89` (nametable X = 1) at scanline L, then `0x88` ~20 lines later; the two values
differ only in bit 0. MMC3 IRQ fires on the same scanline in both engines (`ly=108`), so the
IRQ is **not** early or late.

The differing row is always `L+1`. unko switches nametable at `L+1` when the write lands
before PPU dot 257 and `L+2` after, matching the `t→v` copy at dot 257; ares is inverted on
those frames. So the write lands within a few cycles of dot 257. ares carries the known
quirk `if(io.lx==257 && rendering()) var.nametableX = cpu.io.openBus.bit(0)`; **unko has no
open-bus handling in `ppu.rs` at all** (no `open_bus` references), so the quirk is not
implemented.

**Not landed.** The change is knife-edge (a few cycles around dot 257) and would move split
behaviour for every title, so it needs a synthetic mid-frame `$2000` test plus split-heavy
controls (SMB3, Kirby, Battletoads) before it can be trusted. The remaining ambiguity is
whether the offset is the missing open-bus quirk or a 1–3 cycle CPU path difference.

## Digital Devil Story II — draw path found, gate not explained (2026-11-28)

Both titles sit at 45.36%. The boot/draw pipeline is now mapped:

- Reset clears the nametable at `$EFD1`/`$EED1` (8 KiB of `$2007`), then enters the
  main loop `$F898 INC $FB / JMP $F898`. All game logic runs in NMI `$F8BC` through the
  cooperative task scheduler `$FCEF`/`$FD69`, one task per NMI (`$FD57`).
- The first script task `$C000` runs command `$14` at `$DC27`, which sets the sleep
  counter `$030D = 0x80` (128) and yields. After the sleep expires, `$DC31` runs the RLE
  nametable loader `$EECA` (ROM pointer `$DDCC`, bank 27) — the title screen.
- Forcing `$030D → 0` makes unko execute `$DC31` and start the `$2006/$2007` RLE load, so
  the script and the mapper path are fine; **the gate is the `$030D` sleep**.
- Measured in unko: `$030D` goes 0x80 at frame 12 to ~0x33 at frame 129 — only ~77
  decrements across 117 frames (≈0.66/frame), so the draw lands around frame 140, outside
  the 30–119 window. ares draws at **frame 12**.
- Ruled out: controller input, power-on RAM fill (Zero/Fill/Random all identical after the
  frame-6 clear; `$0460` is set deterministically at `$F9C0`), mapper IRQ (never enabled),
  N163 chip RAM (never read during boot), and the old "operand bytes" note.

**Measured (2026-11-28), refuting the dropped-NMI hypothesis:** with a temporary counter in
the NMI path and a per-frame dump of `$030D`/`$030B`/`$030E`, unko takes **exactly one NMI per
frame** from the first one at frame 12 (`nmi_total` 1 at f12, 2 at f13, 118 at f129, 119 at
f130), and `$030D` decrements **exactly once per frame** (0x80 at f13 → 0x0B at f130). The
earlier "≈0.66/frame" figure was a measurement artifact (the counter is zero before the NMI
starts, then set to 0x80).

So unko is internally consistent: one NMI, one decrement, sleep expires around frame 141 and
the loader runs then. Nothing is dropped, and there is no local defect to fix in the NMI path.
The open question is therefore why **ares** shows the title at frame 12 — it must either tick
this script far more often or take a different boot branch. Settling that requires ares-side
RAM (`$030D`, `$030B`, `$030E` per frame), i.e. a gated dump in the local ares build.

**Decisive ares measurement (2026-11-28):** added an env-gated per-frame dump to the local
ares build (`PPU::frame` prints `cpu.ram[$030D/$030B/$030E]`) and ran DDS II for 130 frames:

```
ARESNES f=0..4   n030D=FF n030B=FF n030E=FF
ARESNES f=5      n030D=00 n030B=00 n030E=00
ARESNES f=8..130 n030D=00 n030B=00 n030E=01
```

ares' `$030D` is **never 0x80** — it goes from the power-on `FF` straight to `00` when the game
clears RAM at frame 5, and stays `00` for the whole run. So ares **never enters the 128-tick
sleep at all**; it takes a different boot path and runs the RLE loader almost immediately.
The "ares ticks the script ~10× faster" idea is therefore refuted, as is any dropped-NMI
explanation on the unko side.

The remaining question is narrower and single: why the script command at `$DC27` is taken by
unko and skipped by ares. That is a boot-branch difference before `$DC2B`, not a timing or
interrupt question. ares' source patch has been reverted and rebuilt; the oracle binary is
back to stock (env-gated dump removed).

Unresolved: why ares reaches the same task ~10× sooner. Either ares ticks the scheduler
more than once per frame, or the engines diverge in a boot branch/PPU timing before
`$DC2B`, or unko is dropping NMIs early (which would also bear on the open `$2002` poll
race). Deciding it needs ares-side RAM (`$030D`, `$030B`, `$030E`) per frame, which means a
gated dump in the local ares build. The `0.66/frame` decrement rate is itself suspicious and
is the most concrete lead.

## Mapper 2 submapper 2 cluster — resolved as non-bugs (2026-11-28)

`Super Pitfall (USA/Japan)` at 41.5% is **CHR-RAM power-on fill**, not a mapper defect.
The guest runs normally (title screen rendered by frame 119); the game clears the nametable
to tile `$FF` and has not yet uploaded that tile. unko's CHR-RAM starts at `0x00`
(`cart.rs:1045`, `vec![0; size]`), so tile `$FF` decodes to colour 0; ares' CHR-RAM reads
`0xFF`, so the same tile decodes to palette entry 3. Frames 22–85 differ for that reason and
the rest is the same content one frame later. A controlled `0x00 → 0xFF` experiment lifted both
titles to 99.955/100.000 and changed nothing else in the cluster.

CHR RAM is **undefined at power-on** just like palette RAM, so this stays `0x00` under the
same policy as the boot-palette decision. Baking `0xFF` to match ares would touch every
CHR-RAM title and encode an oracle convention as truth.

`Castelian (Europe)` at 79.63% is the **PAL content question**, not mapper 2: `Castelian (USA)`
is 100.000 on the same code path, the screen is stable in both engines from frame 9, and no
integer shift aligns the castle region. ares' Europe capture shows garbled font/alphabet tiles
where unko shows coherent art, and ares-Europe is only 75.5% similar to ares-USA while
unko-Europe is 97.5% similar to unko-USA. Worth treating the PAL oracle as suspect before
chasing these rows.

Not bugs, recorded so they are not re-chased:
- `Minna no Taabou` needs `$FF` in work RAM; policy is `$00` (see the divergence ledger).
- Mapper 268 (Rod Land ×2, Star Wars LRG, 8 Eyes) — **ares has no mapper 268**, so
  those rows are oracle-unmeasurable, not failures.
- `100 Man Dollar Kid` 58.89% was the retired geometry metric; it is 99.99% under the index metric.
- Digital Devil Story II: the old "$F639/$F63B/$F63D operand bytes" note is **wrong**.
  Those are normal sprite-loop instructions (`DEC $5C; BMI +3; JMP $F59E; RTS`).
  The real symptom is that the game never writes the nametable at all (cleared once
  at reset, never redrawn) while the CPU runs its main loop and NMI normally.

## Terminator 2 — resolved as power-on RAM (2026-11-28)

`Terminator 2 - Judgment Day (USA/Europe)` and `Terminator 2 (Japan)` at 75.5–75.9% are the
**power-on work-RAM fill**, not a mapper or MMC3 bug.

600-frame capture, USA ROM: ares' first non-uniform frame is 24 and shows the scrolling
`TERMINATOR 2 / JUDGMENT DAY` logo, then the legal screen, cycling past 600. unko's first
non-uniform frame is 23 and jumps straight to the face/logo art, then "THE STORY" — the retail
intro is skipped entirely, which the 120-frame metric window then scores against ares' logo.

Controlled fills: `Zero` 75.92 (intro skipped); `Fill` ($FF) **99.9931** with 562/600 frames
byte-identical; `Random` **identical to Fill** (same 38 differing frames). So the game depends on
RAM being **nonzero**, not on any particular value. The trigger is a contiguous 82-byte region
`$0696–$06E7`; setting any single byte there to `$FF` reproduces ares' intro. Boot code at `$FF8B`
zeroes only `$78/$79` and the warm-up counters, never that region; the first divergent
instruction is `$C749` (`BCC`) on the uninitialised pointer low byte in `$89/$8A`.

Decision unchanged: `RamClear::Zero` stays. This is the **fourth** cluster in that class
(Minna no Taabou, Super Pitfall ×2, Mickey Mouse ×2, Terminator 2 ×3) — about 8 campaign rows
that are measured against an oracle convention rather than a hardware-defined value.

**Update 2026-11-28:** superseded by the `RamClear::Random` power-on default. The nonzero fill
restores the retail intros (Terminator 2 75.5-75.9 -> 99.99-100; Minna no Taabou 0 -> 100;
Mickey Mousecapade/Fushigi 87.2-87.5 -> 100) while the Super Pitfall rows stay at 41.5.

## RETRACTED: "RAM-default measurements do not reproduce" (2026-11-28)

That entry was **wrong**. A fresh build from `main` reproduces the ledger exactly:

```
Terminator 2 (USA)            99.993   (ledger 99.9931)
Terminator 2 (Japan)          99.991
Terminator 2 (Europe)        100.000
Minna no Taabou (Japan)      100.000
Mickey Mousecapade (USA)     100.000
Mickey Fushigi (Japan) (En)  100.000
```

The 75.912 / 0.000 figures came from **stale build artefacts** — the same trap as the earlier
"cargo said Finished but did not recompile". Two binaries I treated as current were not
(`md5sum` of the `target/release/unko` used by the phase-metric worktree differed from the
freshly built one). Re-measuring after replacing the symlink/hardlink produced the ledger
values, so `6229793`'s justification stands and the campaign count of 351 is correct.

Rule going forward: before trusting any measurement, `md5sum` the binary actually used against a
fresh build in a clean worktree with its own `CARGO_TARGET_DIR`.

The decision above still holds on its own merits (hardware RAM is undefined; random models it
better than a fixed value), but it was **not** re-justified by a measurement failure.

### Mapper 68 follow-up: the CPU executes below cartridge space (2026-11-29)

`exectrace` on the `Nantettatte!!` ROM (frame 2, 3, 6) shows the CPU running, but **not in
cartridge space**:

```
frame 2: hot PCs 5DB4 5DB7 5DBA 5DBD
frame 3: hot PCs 5EF8 5EFB 5EFE 5F01
frame 6: hot PCs 5F52 5F55 5F58 5F5B
```

Those are `$5xxx` addresses, i.e. below `$8000` and outside the Sunsoft4 PRG-RAM window
(`$6000-$7FFF`). The CPU is executing open-bus/garbage, which is why `mask`/`ctrl` stay `00` and
no NMI is ever taken — the reset vector pointed into unmapped space.

Header check: this is NES 2.0 with **PRG 9 × 16 KiB = 144 KiB** and CHR 128 KiB, confirmed from
byte 4 and the file size (278,544 = 16 + 147,456 + 131,072). So the ROM has **nine** 16 KiB
banks, while ares' `sunsoft-4.cpp` uses an `n3` bank (0–7) and `~0` for `$C000` — ares can only
address eight. That asymmetry is the thing to resolve: either the 9th bank is the reset bank and
unko maps it (in which case the vector should be valid and something else is wrong), or the
mapping differs from ares in a way that reads a bogus vector.

Next step: dump the mapped bank and the bytes read for `$FFFC/$FFFD` at reset, and compare with
the ROM's actual vector location, before changing any decode.

### T2 dot-257: accepted divergence after a third failed attempt (2026-11-29)

Implemented the write-vs-copy ordering fix as well: track whether this dot's `copy_horizontal`
already ran, and on a dot-257 `$2000` write apply the open-bus nametable X to `t` and, when the
copy had already run, to `v` as well.

Measured result: **identical to the previous attempt** — T2 USA 99.9772, Japan 99.8924, controls
unchanged (SMB3 99.9961, Kirby 100, Battletoads 100). So neither application point reproduces ares'
behaviour, which means the open-bus override is not the mechanism at all for these frames.

Three attempts with different mechanisms have now each measured **worse** than the shipped code
(99.9931 / 99.9913). Per the rule stated before the attempt — *"if it fails a third time, T2 should
be recorded as an accepted 0.007% divergence"* — T2 stops here.

**Status: accepted divergence.** 382 pixels over 6 frames, one scanline each, 0.007% of the
scored area. Re-open only with a cycle-accurate PPU differential harness, not with further
hypothesis-driven edits.

Probe reverted; nothing committed.

## T2 dot-257: bus value matches, so the defect is the application point (2026-11-29)

Instrumented both engines at the exact event — a `$2000` write while rendering on dot 257 — logging
the written data, the CPU open bus, scanline and PC.

```
unko: D257 sl=99  dot=257 data=89 openBus=20 pc=C4C5
ares: sl=109 dot=257 data=89 openBus=20 pc=C4C8   (also sl 92, 91, 73)
```

**Both report `openBus=0x20` and `data=0x89`.** ares overrides nametable X from `openBus.bit(0)`
= **0**; unko takes it from `data.bit(0)` = **1** — which is exactly the one-scanline split. So the
open-bus byte is *not* the missing piece; earlier attempts failed because they assumed it was.

Implemented the override anyway with the now-correct bus value (bit 10 of `t` from `open_bus & 1`,
gated on dot 257 + `mask & 0x18`), and re-measured:

| title | shipped | with quirk |
|---|---:|---:|
| Terminator 2 (USA) | 99.9931 | **99.9772** |
| Terminator 2 (Japan) | 99.9913 | **99.8924** |
| SMB3 / Kirby / Battletoads | 99.9961 / 100 / 100 | unchanged |

Still worse, with the correct bus byte. So the divergence is the **application point**: ares writes
`var.nametableX` (the `t` latch) and its dot-257 `t → v` copy happens *after* the write, whereas in
unko the CPU write at dot 257 lands after that dot's `copy_horizontal` has already run, so the
override takes effect a copy late. Fixing this needs the write-vs-copy ordering at dot 257, not a
bus value.

Probe reverted; ares restored and rebuilt; nothing committed.

### `$6D/$6E` matches at the first dispatch, diverges at the second (2026-11-29)

Logged `$6D/$6E` and Y in both engines:

| | `$6D/$6E` (first dispatch) | reads |
|---|---|---|
| unko | `$F81F` (`m6D=1F m6E=F8`), Y = 03/02/01 | E021/E026/E02B |
| ares | `$F81F` (`W006D=1F W006E=F8`) | same table |

So the table pointer and the Y sequence **match exactly** at the first dispatch — the two cores walk
the same script table there. ares then rewrites the pointer at f11 to `$EE28` (`W006D=28 W006E=EE`),
while unko's corresponding write has not yet been captured (the write hook still only records
`$0069/$006A`; extending it to `$006D/$006E` is the next one-line change).

Working conclusion: the DDS II split is **which table `$6D/$6E` points at for the second dispatch**,
not the fetch code, not RAM fill, and not the `$2002`/NMI path.

#### `$03D7` write log: both engines fill the buffer, unko ~4 frames later (2026-11-29)

| | ares | unko |
|---|---|---|
| buffer written `$0F` | f8 (`E2E5`), f11 (`E2E5`) | f12 (`E2E2`) |
| buffer cleared after | f8 (`FA13`), f11 (`EE26`) | f12 (`FA10`) |
| zero-fills before that | f5 (`FD80`) | f6 (`FD7E`), then `F9A3` f6-f9, `F9D3` f10 |

So the row buffer **is** filled to `$0F` in both engines, with the same value, then cleared — the
handling is equivalent. What differs is **when**: ares reaches the draw path at frame 8, unko at
frame 12. Because the `$F912` branch runs before unko's first draw, unko sees an empty buffer and
takes `$F9F3`, zeroing `$6D/$6E` and entering the sleep.

**REFUTED in the same session.** A wider shift search (160-frame captures, ±24) tops out at
**47.186% at shift −21** — not ~100 at any offset. So DDS II is *not* a uniform draw-pacing phase:
the draw timing differs (ares draws at f8, unko at f12) **and** the rendered content differs
independently. The pacing observation stands as a fact about the buffer, but it does not explain the
score.

DDS II therefore remains **open**, with two measured facts and no fix:
- the `$F912` branch is taken by unko because its `$03D7` row buffer is empty at that moment;
- an arbitrary frame shift cannot align the two engines' output, so content diverges beyond pacing.

### Per-frame routine timeline, and a correction to the branch reading (2026-11-29)

Counted hits of the key routines per frame in both engines' traces:

| frame | ares | unko |
|---|---|---|
| 7 | `F970` x2 | `F9A3` x1050 |
| 8 | `E2E5` x8 (draw), `F970` x1 | `F9A3` x2699 |
| 10 | — | `F9A3` x1744 |
| 11 | `E2E5` x8, `F970` x2 | — |
| 12 | `F970` x1 | `F970` x2 |
| 13 | — | `E2E2` x8 (draw), `F970` x1 |

So the split is at **frame 7**: ares runs the `F970` draw path, unko runs `F9A3`.

**Correction:** the `$F912` reading earlier in this file was backwards. Disassembly is

```
F90F  AD D7 03   LDA $03D7
F912  F0 03      BEQ -> $F917
F914  20 F3 F9   JSR $F9F3
F917  20 70 F9   JSR $F970
```

so `BEQ` (buffer **zero**) jumps to **`$F917` / `$F970` (the draw path)**, while a **non-zero**
buffer falls through to `$F9F3`. That is the opposite of what was written above, and it matters:
both engines have `$03D7 == 0` at frame 7, so both *should* take `F970` — yet unko runs `F9A3`.

That means unko is not taking the `$F912` branch into `$F9F3` at frame 7 at all; it reaches `F9A3`
from a different caller. The branch attribution in the earlier entry is therefore **withdrawn**.

DDS II status: **open, accepted as unresolved** for now. Five eliminations (RAM fill, script fetch,
buffer handling, uniform frame phase, and now the branch attribution) with no demonstrated cause.
Re-open only with a cycle-accurate differential against ares' scheduler, not further hypothesis.

### Follow-up attempt: open-bus window for mappers 16/159, measured and withheld (2026-11-29)

Implemented the change described above (mappers 16 and 159 return `set_open_bus` at `$6000-$7FFF`,
window writes dropped; 153 and 157 untouched) on branch `fix/fcg-open-bus` and measured it.

Neutral, as intended: Dragon Ball Z II 100.0000 (both rows), Dragon Ball Z Gaiden 100.0000, Dragon
Ball Z - Kyoushuu 98.6024/99.7101, and the unrelated controls unchanged (Battle Stadium 90.2915,
Bikkuriman 83.0925, DDS II 45.3596, Just Breed 99.9336, Ultima 96.0938).

**But three titles collapsed:**

| title | before | after |
|---|---:|---:|
| Rokudenashi Blues (Japan) | 100.0000 | 0.0000 |
| SD Gundam Gaiden - Knight Gundam Monogatari 3 (Japan) | 100.0000 | 0.0000 |
| SD Gundam Gaiden - Knight Gundam Monogatari 2 (Japan) | 99.7192 | 0.0291 |

**Why.** ares' "open bus" is the **address-high latch**: for a read of `$7F00` the reference core
returns `data = 0x7F` (all 16,952 logged reads of that address in SD Gundam 2). unko's `open_bus`
field is a last-value latch updated on writes and reads of other regions, so substituting it returns
a different byte and the games take a different branch. The old hardcoded `0` happened to be close
enough for them.

**Conclusion: not merged.** Returning open bus is only correct once unko models the CPU bus latch
(address high byte during a read), which is a core-level accuracy change with wide effects and was not
attempted. Branch deleted; `main` unchanged. The real prerequisite for both this and the `0xFF` fill is
that bus model, not another board-level substitution.

## Full ROM-list revalidation (2026-11-29/30)

First complete re-measurement of the campaign list with the final tooling.

Run: `shard_run.py --jobs 8 --chunk 25`, 2,889 campaign titles, 114 chunks, checkpointed per chunk.
Result: **2,830 measured, 52 skipped (already current), 7 failed, 3 chunks retried** (all recovered).

The pre-flight verified the harness binary (`md5 bf4202df`, clean tree at `9995b79c`), and a repeat
measurement of every changed row reproduced each value, so the changes are stable, not capture noise.

**Improved (5 rows, all confirmed at 100 on a repeat run):**

| title | before | after |
|---|---:|---:|
| Target - Renegade (USA) / (World) (Evercade) | 87.0083 | 100.0000 |
| Kyuukyoku Harikiri Stadium (Japan) / '88 Senshu Shin Data Version | 98.8855 | 100.0000 |
| Mirai Shinwa Jarvas (Japan) | 99.7257 | 100.0000 |

**Lower than the ledger recorded (4 rows), each reproduced on the current binary:**

| title | ledger | now |
|---|---:|---:|
| Hokuto no Ken (Japan) | 100.0000 | 94.7005 |
| Karate Champ (USA) (Rev 1) | 100.0000 | 99.3103 |
| Bakushou!! Ai no Gekijou (Japan) | 100.0000 | 99.9964 |
| Marble Madness (USA) | 100.0000 | 99.9418 |

Attribution was checked and **excluded** for three of the four possible causes: the 2026-11-28 scorer
produces the same numbers as today's, the `RamClear::Zero` probe produces the same numbers as
`Random`, and the emulator binary is unchanged since the revert (`e3eabe1c`). What changed is the
measurement stack between 11-28 and now, not the emulator. These rows are stale ledger entries.

**7 failures — truncated ROM images, not emulator faults.** `unko trace` rejects them:

```
unko: invalid ROM: image truncated: expected 40976 bytes, got 16400
```

`Galaxian (Japan) (En)` and five sibling dumps (16,400-byte files whose headers claim far more). ares
loads them; unko refuses. Whether to pad truncated images (matching common emulator behaviour) or keep
rejecting them is a product decision, not an accuracy claim, so nothing was changed. The rows keep
their previous values.

**15 rows no longer produce a score** (they were legacy `steady_geometry` 100): compilations and BASIC
carts such as `Family BASIC` (all revisions), `FamicomBox (Japan) (Menu Cart)`, `Playbox BASIC`,
`Data East All-Star Collection`, `Metal Storm (World) (Retro-Bit)`. They are `status: ok` with no
scored frames, so `build_shortfall.py` surfaces them as unmeasured. Follow-up: determine whether unko
renders a blank screen where ares renders content, or whether both are blank menus.

**Headline counts after the revalidation:** below 100 = **357** (was 329), errors/unmeasured = **52**
(was 39), measured 7,049, rows on the palette-index metric **2,965** (was 1,426).

The increase is a measurement-honesty effect, not an emulator regression: 1,539 more rows are now on
the strict index metric, which is less forgiving than the legacy steady-geometry score. The 329 and the
357 are not comparable headlines.

## Bandai FCG / LZ93D50 boards have no PRG RAM in ares (2026-11-29)

Direct evidence from the reference core, instrumented at `readPRG`:

```
MMC1 addr=6000 ram=1 size=8192 disable=0 data=60        <- Battle Stadium
LZ   addr=6000 ram=0 size=0    enable=1 data=60         <- Dragon Ball Z II (mapper 16, sub 5)
LZ   addr=6000 ram=0 size=0    enable=1 data=60         <- Dragon Ball Z - Kyoushuu (mapper 159)
```

`ares/fc/cartridge/board/bandai-lz93d50.cpp` holds `programRAM` but only allocates it when the pak
provides a save image; for these carts it is unallocated (`ram=0 size=0`), so `readPRG` falls through
to `return data` — the CPU open bus. `hvc-sxrom.cpp` by contrast has `ram=1 size=8192` and returns
`$FF`-filled RAM, which is why Battle Stadium, Bikkuriman and Ultima want the `0xFF` fill while the
Dragon Ball Z titles do not.

unko fabricates at least 8 KiB of PRG RAM for every cartridge and lets `BandaiFcg` (mappers 16, 153,
157) read it for `$6000-$7FFF`, returning `0` when the enable bit is clear. That is the structural
inaccuracy behind the reverted fill: the Dragon Ball Z titles only matched ares because unko's `0x00`
fill happened to equal the open bus they observed.

Note the headers are worthless here: Dragon Ball Z II declares 640 KiB of PRG RAM, Dragon Ball Z -
Kyoushuu declares 0, and ares allocates **nothing** for either.

**Next:** `BandaiFcg` (mappers 16 and 159) should return the CPU open bus at `$6000-$7FFF` instead of a
fabricated buffer, using the existing `Mapper::set_open_bus` seam. Mapper 153 keeps its own `wram`;
mapper 157 keeps its Datach barcode path. The `0xFF` fill should only be reconsidered afterwards, and
only for boards that really have RAM.

## DDS II cause found, fill change measured, then reverted (2026-11-29)

The `$030D` sleep was five eliminations deep with no cause. The cause turned out to be the cartridge
work-RAM power-on byte — but the change that exploits it turned out to be net negative, so it was
reverted. Both halves of that are recorded here.

**How it was found.** Aligning unko's per-frame `exectrace` output to ares' continuous PC trace from
reset showed frames 0-2 instruction-for-instruction identical, then a split at frame 5, instruction
5164, inside the `$F97E` routine:

```
F986  A0 3F     LDY #$3F
F988  B1 79     LDA ($79),Y      ; $79/$7A = $7FC0 -> scans $7FFF downward
F98A  C9 FF     CMP #$FF
F98C  D0 05     BNE -> $F993     ; non-$FF found -> "corrupt save" wipe path
F98E  88        DEY
F98F  10 F7     BPL -> $F988
```

unko's `$7FFF` was not `$FF`, so it took the wipe path, wrote `$FF` across `$7FC0-$7FFF`, reached
`$0069 = $DC27` -> `$E50B`, and slept 128 ticks. ares' byte was `$FF`, so it fell through to `$F9C8`.

unko seeded cartridge work RAM with `0x00`; ares allocates work RAM and fills it `0xFF`
(`ares/fc/cartridge/board/board.cpp`, `Interface::load`: `memory.allocate(fp->size(), 0xff)`),
confirmed by instrumenting `readPRG` in `ares/fc/cartridge/board/namco-163.cpp`
(`read addr=7FFF allocated=1 size=8192`), so it was not open bus from a missing save file.

**The change that was tried.** A single `PRG_RAM_POWER_ON = 0xFF` constant used by every
`$6000-$7FFF` work-RAM allocation (shared loader buffer, the self-allocating board buffers, and their
resize fills). It was measured at 45.3596 -> 100.0000 on both DDS II rows and merged as
`d1dc4082`, then swept.

**Sweep design.** A probe reporting the *first* CPU access to `$6000-$7FFF` was run over all 2,889
campaign-eligible titles: 2,292 never address the window (unaffected by construction, the byte is
unobservable), 414 read first, 183 write first. Every title that touches the window was then measured
in full against ares and diffed against the pre-change ledger, with each changed row re-run on the
pre-change binary (`e3eabe1c`) to separate the fill's effect from stale-ledger drift.

**What the sweep found — the change helps and hurts.**

Fixed by `0xFF` (pre-change binary reproduces the old score, shipped binary differs):

| title | `0x00` | `0xFF` |
|---|---:|---:|
| Digital Devil Story - Megami Tensei II (Japan / Rev 1) | 45.3596 | 100.0000 |
| Battle Stadium - Senbatsu Pro Yakyuu (Japan) | 90.2915 | 100.0000 |
| Bikkuriman World - Gekitou Sei Senshi (Japan) | 83.0925 | 100.0000 |
| Ultima - Warriors of Destiny (USA) | 96.0938 | 100.0000 |
| Just Breed (Japan) | 99.9336 | 99.9956 |

Broken by `0xFF`:

| title | `0x00` | `0xFF` |
|---|---:|---:|
| Dragon Ball Z II - Gekishin Freeza!! (Japan / Rev 1) | 100.0000 | **0.1447** |
| Dragon Ball Z - Kyoushuu! Saiya Jin (Japan) | 98.6024 | **0.0000** |
| Dragon Ball Z - Kyoushuu! Saiya Jin (Japan) (Rev 1) | 99.7101 | **0.0000** |
| Dragon Ball Z Gaiden - Saiya Jin Zetsumetsu Keikaku (Japan) | 100.0000 | **84.5115** |
| Mega Man 2 (USA) (Virtual Console) | 99.795 | 99.4876 |
| Mega Man 2 (World) (Mega Man Legacy Collection) | 99.942 | 99.7667 |
| Mega Man 2 (Europe) (Virtual Console) | 99.940 | 99.8208 |
| Rockman 2 (Japan) (Capcom Town) | 100.0000 | 99.9897 |
| Rockman 2 - Dr. Wily no Nazo (Japan) | 100.0000 | 99.9959 |
| Battle Formula (Japan) / (En) | 99.5118 | 99.5072 |
| Super Spy Hunter (Europe) / (USA) | 99.4684 / 99.4634 | 99.4636 / 99.4629 |

Five rows leave below-100, ten enter it: the fill is a net **+5 rows below 100**. That is why it was
reverted rather than kept.

**Why one fill cannot satisfy both sets.** `crates/unko-nes/src/cart.rs` fabricates at least 8 KiB of
work RAM for every cartridge (`header.prg_ram_size.max(0x2000)`), while ares models some boards with
no RAM at all — `ares/fc/cartridge/board/bandai-fcg.cpp` declares no `programRAM`, so mapper 16 reads
return open bus there. unko's `0x00` fill happened to match that open bus, which is why the Dragon
Ball Z titles scored 100 before. A global `0xFF` makes those reads `$FF` and the games take a wrong
branch. The header is no guide: Dragon Ball Z II declares 640 KiB of PRG RAM, Battle Stadium declares
zero, and both are lies.

**The real follow-up.** The defect is not the fill value, it is exposing fabricated work RAM for
boards that have none. Fixing that (per-board RAM presence, with open bus otherwise) would let a
0xFF fill stand for boards that really do have RAM. That is a mapper-level change and was not
attempted here.

**Status.** Reverted in `revert:` commits; `crates/unko-nes` is byte-identical to the pre-change
build (`e3eabe1c`). DDS II remains open at 45.3596, and the earlier "Battle Stadium / Bikkuriman are
transition phase" classifications must now be read as *work-RAM-init dependency*, not phase — the
phase explanation was withdrawn by measurement.

**Ledger drift noted separately.** Re-measurement revealed rows whose committed scores no longer
reproduce on *either* binary (Mega Man 2 (Virtual Console) 100 -> 99.795, Crystalis (Beta)
100 -> 99.843, Marble Madness 100 -> 99.942, Argus 100 -> 95.54 on the palette-index metric). Those
are stale ledger entries, independent of this change, and are not corrected here.

## DDS II root cause: the `$F912` row-buffer branch, not the pointer (2026-11-29)

Extending the write hook to `$006D/$006E` settles it:

```
unko: W006D pc=E00D val=1F f=6    W006E pc=E012 val=F8 f=6   -> table $F81F (same as ares)
      W006D pc=F9A3 val=00 f=6..   W006E pc=F9A3 val=00 f=6..  -> pointer cleared every frame
ares: W006D pc=E00F val=28 f=11   W006E pc=E014 val=EE f=11   -> table $EE28
```

Both engines set the same table `$F81F` at f6. Then **unko zeroes `$6D/$6E` from `$F9A3` on every
frame**, while ares advances the pointer to `$EE28`. `$F9A3` is the routine reached from `$F912`,
whose `BEQ` is taken when `$03D7` (the 32-byte row buffer) is empty. So:

- unko: `$03D7 == 0` at `$F912` -> `JSR $F9F3` -> buffer-clear path -> `$6D/$6E` zeroed
- ares: `$03D7 != 0` -> `JSR $F970` -> draw path -> pointer advances to `$EE28`

**The DDS II divergence is therefore the row-buffer state at `$F912`**, i.e. an upstream question of
whether the row buffer holds a pending nametable row. Everything downstream (pointer, script dispatch,
sleep) follows from it. Not RAM fill, not `$2002`/NMI, not the fetch code — each was eliminated by
measurement.

## DDS II: the divergence is the script pointer `$6D/$6E` (2026-11-29)

Instrumented reads/writes of `$0069/$006A` in both engines at the `$E04D` dispatch.

| | first dispatch | second dispatch |
|---|---|---|
| unko | `$D793` (f6) | **`$DC27`** (f12) → sleep |
| ares | `$D793` (f5) | **`$C093`** (f11) → no sleep |

The first dispatch **matches exactly**. The second differs, so everything before it is aligned and
the divergence is the pointer value itself.

Disassembly around the store:

```
E020  B1 6D     LDA ($6D),Y
E022  88        DEY
E023  85 6A     STA $6A
E025  B1 6D     LDA ($6D),Y
E027  88        DEY
E028  85 69     STA $69
```

So `$0069/$006A` is a **little-endian value fetched from the table pointed at by `$6D/$6E`**, indexed
by Y. unko's `$6D/$6E/Y` yields `$DC27`; ares' yields `$C093`. (The differing store PCs in the log,
`E024/E029` vs `E026/E02B`, are just the two cores reporting PC at different points inside the same
two instructions — not a different code path.)

Next step: dump `$6D/$6E` and Y at `$E020` in both engines, then find the last write to `$6D/$6E`
before that point. That is where the script pointer diverges.

Note: a probe hook placed inside the `if address < 0x2000` block in `System::write` silently never
runs — the earlier `$030D` lesson repeated here and cost a run. Hooks must go at the top of
`fn write`.

## Iron Tank is transition phase, not a decode defect (2026-11-29)

`Iron Tank - The Invasion of Normandy (USA)` at 93.956% (best global shift +1). Per-frame map:

```
frame  diff
   36  61440      42   3929      47   4101      54   7820
   37  61440      44  61440      50  61440      55  61440
   46  61440      53  61440
```

Frames 35, 60 and 90 are **identical**; the divergence is confined to a transition window (frames
36-55) where both engines walk the same colour-count sequence 1 -> 2 -> 3 -> 5 -> 6 and land on
6 colours, identical, by frame 60.

Per-frame alignment settles it: **every differing frame is pixel-exact at some local shift** —

```
f36 best diff 0 at +0    f44 best diff 0 at +2    f50 best diff 0 at +2
f42 best diff 0 at +0    f46 best diff 0 at +2    f53/54/55 best diff 0 at +0
```

So this is another frame-phase transition (same class as Dynamite Bowl and the Hebereke-style
transitions), not a mapper or content defect. No code change is possible or warranted.

## MMC1 mid-range cluster is mixed (2026-11-29)

Built a probe binary with `RamClear::Zero` as the default and re-measured the four MMC1 rows:

| title | Random (shipped) | Zero (probe) |
|---|---:|---:|
| Xenophobe (USA) | 91.977 | **99.999** |
| Iron Tank - The Invasion of Normandy (USA) | 93.956 | 93.956 |
| Elite (Europe) | 93.113 | 93.113 |
| Battle Stadium - Senbatsu Pro Yakyuu (Japan) | 90.291 | 90.291 |

So **Xenophobe is a power-on-RAM dependency** (it was 99.999 before the random default landed),
i.e. the settled policy class — not an MMC1 defect. The other three are **unaffected by RAM** and
remain genuine unknowns.

Note Iron Tank's `(Beta)` is 100.000 while the retail row is 93.956, and Elite/Battle Stadium both
sit at a `+3` shift with `final 0.000` — the latter two look like frame-phase boundary cases
rather than decode errors, consistent with the phase clusters.

Probe reverted; nothing committed to the emulator.

## Mapper-hook audit exhausted (2026-11-29)

Re-ran the audit over the 27 remaining sub-95% rows: mapper number → struct → whether the struct
implements `chr_mapping_write`.

- Every remaining row whose mapper **banks CHR** already has the hook (`Mmc1`, `CnRom`, `Vrc`,
  `Namco163`, `Mmc3`).
- The only board that banks CHR without the hook is **GxRom (mapper 66)** — `Super Mario Bros. +
  Duck Hunt` ×2 (92.6–92.7%) and `Doraemon` (0.00 / 42.49).
- Tested it directly: added `chr_mapping_write` returning true for `$8000..` to `GxRom`, rebuilt,
  re-measured. **No change** — SMB+Duck Hunt 92.733 → 92.733, Doraemon 42.488 → 42.488. Hypothesis
  dead; the probe was reverted and nothing committed.
- `Nrom`/`UxRom` rows do not bank CHR at all, so the hook is irrelevant there.

So the mapper-hook seam that produced m48/m69/m96/MMC5/m68 is now **exhausted**: no remaining
sub-95 row is explained by a missing CHR-window or in-frame signal.

## Bikkuriman is boot phase; mapper-68 titles never boot (2026-11-29)

**Bikkuriman World — 83.09% is boot phase, not decode.** Best alignment over ±40 frames is
**+23 (97.015%)**, matching the earlier MMC1 investigation (`ours[45] == ares[68]` etc.). Content
is identical; the engines differ in how fast the boot runs. No mapper change can fix this.

**`Nantettatte!! Baseball` ×2 (mapper 68, 0.00%) never boots at all.** Probe over 120 frames:
`mask=00 ctrl=00 nmi=0` for every frame — the CPU never initialises, rendering is never enabled
and no NMI is ever taken. That is a 0% row with a defect signature, not a phase.

Source comparison (`Sunsoft4` vs ares `sunsoft-4.cpp`) found three divergences worth testing:

| | ares | unko |
|---|---|---|
| `$F000` PRG bank | `data.bit(0,2)` — **3 bits** | `value & 0x0F` — 4 bits, then `% banks` (9 for a 144 KiB ROM) |
| `$C000/$D000` nametable bank | `data \| 0x80` | `value & 0x7F` |
| `$F000` option control | `optionDisable = data.bit(3)`, `$6000` write when `!ramEnable` arms `optionTimer = 1024*105` | neither modelled |

The PRG bank width is the prime suspect for a reset-time failure (144 KiB = 9 banks, so 4-bit
+ modulo-9 maps differently from ares' 3-bit mask). Next step: log `$8000-$FFFF` writes and the
resulting banks on this title, then fix the demonstrated difference with a fail-before test.

## Suikoden (MMC5) — recon, not a tilemap bug (2026-11-29)

`Suikoden - Tenmei no Chikai (Japan)` measures 38.889% (best shift −3). The capture shows why
this is not a rendering-content defect:

```
frame 35:  diff 0        unko colours 1  ares colours 1
frame 60:  diff 0        unko colours 1  ares colours 1
frame 90:  diff 61440    unko colours 1  ares colours 1   (both uniform, different palette entry)
frame 119: diff 61440    unko colours 1  ares colours 1
```

Both engines render a **single uniform colour** for the whole 120-frame window; the score is
measuring which palette entry a blank screen uses. Extending to 600 frames: unko stays at **one
colour** all the way to frame 599, while ares reaches **two** colours from ~frame 200 — so unko
never draws anything at all.

Therefore MMC5's banking/split/EXRAM surface (all implemented and unit-tested) is not implicated
at this stage: the question is why unko never enables rendering. Next step is an execution trace
(mask/PC) rather than a mapper comparison.

## PAL oracle cannot be validated (2026-11-28)

While investigating `Castelian (Europe)` I tried to capture the same ROM under both ares regions.
`ARES_REGION=NTSC` **stalls the headless capture**; `PAL` always completes:

```
Castelian (Europe): PAL ok (14,745,600 bytes) ... NTSC: ares: capture stalled after 600s, killed
Castelian (USA):    NTSC FAILED ... PAL ok (7,372,800 bytes)
```

So the PAL rows cannot currently be validated against a second region configuration, which is
why the Castelian/Zelda PAL cluster is recorded as **oracle under suspicion** rather than as an
emulator defect. This is the fact behind that ledger entry.

## RAM-default measurements do not reproduce (2026-11-28) — RETRACTED

### Decision: keep `RamClear::Random`, correct the ledger (2026-11-28)

Ruled on accuracy, not on the metric: hardware internal RAM is **undefined** at power-on
(NESdev *CPU power up state*), and its "best practice" is a random startup state. A fixed `$00`
is one arbitrary convention; ares' `$FF` is another. A per-ROM deterministic random fill models
hardware more honestly than either fixed value, so `Random` stays.

What changes is the *claim*. The seed history confirms the discrepancy:

```
commit 6229793  -  let mut state = 0x5EED_1234_ABCD_EF01u64;
                +  let mut state = self.cart.fingerprint() ^ 0x5EED_1234_ABCD_EF01;
```

The justifying measurements were taken before that seed change, so the cluster rows in the
ledger describe a fill that no longer ships. They must be replaced with measured values from the
shipped seed, and the campaign count corrected accordingly. Matching ares' `$FF` is explicitly
**not** a goal here — if a title only renders under `$FF`, that title depends on undefined
behaviour.



Re-measuring two titles whose ledger rows justified merge `6229793` (random power-on RAM):

```
ledger:   Terminator 2 (USA)  99.9931      Minna no Taabou (Japan)  100.000
measured: Terminator 2 (USA)  75.9120      Minna no Taabou (Japan)    0.000
```

Reproduced with **two** independently built binaries (current `main` and the original
`unko-ramsweep-target` binary from 09:25), so it is not a stale-binary artefact, and the ares
tree carries only env-gated dumps. The likely cause is the **seed change**: the justifying
measurements were taken with the constant seed, while commit `6229793` shipped
`cart.fingerprint() ^ 0x5EED...`, which produces different bytes and different behaviour.

Consequence: the RAM-cluster rows (T2 ×2-3, Minna, Mickey ×2) and therefore the campaign count
derived from them are **not trustworthy** as recorded. They need re-measurement, and the random
default needs re-justifying on its shipped seed (or reverting).

## Phase B resolved: the lost NMIs are the hardware `$2002` race (2026-11-28)

Instrumented Tokoro-san for per-frame NMI takes and `$2002` reads at dot resolution.

- **120 frames produced only 106 NMIs** — 14 frames without one, in a periodic pattern
  (16, 18, 31, 33, 46, 48, 61, 63, …), with 5 suppression events.
- The read log shows why:

```
TOK f=15 nmi=14 sup=0
RD2002 f=15 sl=241 dot=1 set=1 st=00      <- read on the exact flag-set dot
TOK f=16 nmi=14 sup=1                     <- NMI suppressed for that frame
TOK f=17 nmi=15 sup=1
RD2002 f=17 sl=241 dot=3 set=1 st=80      <- one dot later: flag reads 1, no suppression
```

Reading `$2002` on the dot the VBL flag becomes set returns 0 and suppresses the NMI; a read one
dot later returns 1 and does not. That is exactly the documented `$2002` race, and unko implements
it — the `vbl_nmi_suppression` ROM passes.

So Tokoro-san loses ~14 NMIs per 120 frames because its poll loop lands **exactly** on the flag
dot, and unko correctly suppresses each one. There is no defect here to fix: matching ares on
this title would require *removing* the hardware race.

**Phase B conclusion: the binodal criterion cannot be met without diverging from hardware.**
12/12 `vbl_nmi` holds; Tokoro stays at 38.327 and is recorded as a deliberate hardware-correct
divergence, not a bug. Per the plan's own stop condition, no change is made.

## Phase B baseline re-verified (2026-11-28)

On current `main`, before any further `$2002`/NMI work:

- `cargo test -p unko-nes vbl_nmi -- --nocapture` — **suite passes**. Per-ROM output shows all
  12: six print `Passed` (`basics`, `control`, `even_odd_timing`, `off_timing`, `on_timing`,
  `set_time`) and six report via `F8=01` (`clear_timing`, `disable`, `even_odd_frames`,
  `frame_basics`, `suppression`, `timing`). 12/12 with ROMs present.
- `Tokoro-san ... rerun_index.py` → `38.327 steady / 100.000 final / shift -3 / skip 6`.

So the binodal acceptance target is exactly as recorded: 12/12 holds, Tokoro needs ≥ 99.99.
Any change to `$2002`/NMI must be measured against both, and must be reverted if it trades one
for the other (previous attempts: the deferred-latch change regressed Tokoro to 9.756).

## Phase B attempt — rejected (2026-11-28)

A builder proposed consuming a deferred NMI latch inside `Cpu::sample_cycle`
(`bus.take_nmi()` + `nmi_suppressed()`), on top of `$2002`/NMI tracing. It compiled,
but **regressed `Tokoro-san` from 38.327 to 9.756**, and came with no test, no
measurement and no written mechanism. Reverted; nothing merged.

Phase B therefore remains open with the same acceptance: 12/12 blargg `vbl_nmi`
ROMs **and** Tokoro-san ≥ 99.99. The next attempt must produce the first divergent
event at dot resolution *before* changing CPU/NMI semantics, and must show the
12-ROM suite passing alongside the measurement.

## Retracted hypothesis: "the runner never passes --region" (2026-11-28)

I claimed `rerun_index.py` ran unko in NTSC against ares in PAL. **Wrong.** Verified:

- `unko trace` has **no** `--region` option — `./target/release/unko trace … --region pal`
  prints `unko: unknown option --region`. The `--region` flag exists only on the `text`
  subcommand. Passing it from Python would break every run.
- `System::header_timing` (`system.rs:772`) already selects PAL/DENDY from NES 2.0 byte 12
  or iNES byte 9, which is the same rule as `rerun_index.detect_region`. So `unko trace`
  already runs these ROMs as PAL; an explicit flag would select the identical timing.
- A header-vs-ledger scan of all 496 PAL + 1 DENDY rows found **0 region mismatches**, and
  re-measuring reproduces the recorded numbers exactly.

So the PAL numbers are correct inputs, and the PAL divergence is a real emulator difference,
not a harness one. Region *does* change output (patching Zelda's timing byte 1→0 changes
59/60 frame hashes), so the lever exists — it is just already applied.

Remaining PAL lead (unresolved): unko PAL output is near-identical to unko NTSC (only the
animated waterfall sprites differ), while ares PAL differs from ares NTSC across the
background. Something makes ares take a different path under PAL.

## Order of work

Batch 0 (this branch): Zelda cluster. Highest rows-per-fix, final frame already identical,
and the answer decides a policy question: if the divergence is intro/fade frame phase, it
applies to ~180 rows with `final_video_pct == 100` and must be resolved as a metric/policy
decision, not 180 title fixes.

Batch 1: the remaining 0.00 / final 0.0 rows, grouped by mapper. Two per mapper first
(Fleet Commander + Minna no Taabou, mapper 3 sub 2; Pocket Zaurus + Gegege no Kitarou 2,
mapper 152), each as its own change.

Batch 2: Dynamite Bowl (4 rows, final 0) and Swords and Serpents (3 rows) — real content,
single base title each.

Batch 3: the > 99.99 band. Only after Batch 0 answers whether −1 shift is harness phase.
If it is, fix the metric/normalisation once; do not chase 131 one-pixel diffs individually.

## Guardrails

- One base title per branch; one builder at a time in this checkout (shared git index).
- Every claim carries `rerun_index.py` before/after output. No ledger edit without measurement.
- No title-specific special-casing, no patching to the answer key, no metric weakening.
- A fix must add a regression test that fails before it and passes after.
- Gates: `cargo test -p unko-nes`, `cargo clippy -p unko-nes --all-targets -D warnings`,
  `cargo fmt --all --check`; workspace gate before any merge.
- Stop and report on: divergence traced to a harness phase artifact (policy decision),
  a mapper/scheduler redesign, missing `test-roms/`, or a failing baseline.

## Correction (2026-12-05): the GxROM CHR hook does fix SMB + Duck Hunt

The note above that the GxROM `chr_mapping_write` hook produced "no change" is superseded. On GxROM the
multi-game carts switch CHR banks **mid-frame** for the title-screen split:

    GNROM f=60 y=119 x=2   a=BF03 v=11   -> CHR bank 1
    GNROM f=60 y=247 x=136 a=BF02 v=10   -> CHR bank 0

unko copied the 8 KiB pattern window once per frame, so it never saw the scanline-119 switch and drew the lower
third of the title screen with bank 0 tiles. The earlier test measured the frame-boundary dumps, which match
byte-for-byte precisely because the game writes bank 0 back during vblank - the wrong boundary to look at.

With the hook implemented (`7f779464`, merged `371df0e6`, fail-before test
`gxrom_chr_bank_write_refreshes_the_pattern_window_mid_frame`), both rows measure **100.000** steady:

    Super Mario Bros. + Duck Hunt (Europe, Asia) (En)   92.587 -> 100.000
    Super Mario Bros. + Duck Hunt (USA)                 92.733 -> 100.000

All 26 mapper-66 ledger rows were re-measured; no row dropped.