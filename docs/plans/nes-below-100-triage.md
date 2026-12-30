# NES below-100 triage (2026-11-30)

State after the full ROM-list revalidation (`07e82de2`). This is a plan, not a claim: every
classification below is marked with the evidence behind it.

## The list as measured

| band | rows |
|---|---:|
| 99.9–100 | 149 |
| 99–99.9 | 119 |
| 98–99 | 25 |
| 97–98 | 20 |
| 95–97 | 11 |
| 90–95 | 15 |
| 75–90 | 4 |
| < 50 | 14 |
| **total below 100** | **357** |

268 of the 357 (75%) are at or above 99%. Only **33 rows are below 95%**, and only **14 are below
50%**. Almost all remaining work, if any is worth doing, sits in those 33.

Metric caveat: 2,965 rows are now on the palette-index metric and 4,084 still carry legacy
steady-geometry/final-frame values. The 357 is therefore a mixed-metric count; a row's number is only
comparable with another row on the same metric.

## Data-integrity items (do these before measuring anything)

1. **Truncated ROM images — untested, no score.** Seven rows are unloadable dumps in the local set:
   `Galaxian (Japan)`, `Galaxian (Japan) (En)`, `Galaxian (Japan) (En) (Rev 1)`,
   `Galaxian (Japan) (Rev 1)`, `Galaxian (World) (Namcot Collection, Namco Museum Archives Vol 1)`,
   `Galaxian (World) (Rev 1) (Evercade)`, `Controller Test Program (Japan) (En) (Test Program)`.
   All are 16,400-byte files (16-byte header + 16 KiB payload) with a malformed NES 2.0 header
   (`34 01 00 08 00 0f …`) claiming 860,176 bytes. unko refuses them
   (`invalid ROM: image truncated`). They are `status: error` with **no score**, which is the correct
   state and must stay that way. Decision taken: they remain untested; we do not pad the images to
   manufacture a number.
2. **Failed rows must not keep old scores — fixed.** 22 rows carried `status: error` together with a
   `video_pct` from an earlier run (e.g. `Ultima - Warriors of Destiny (USA)` = 96.0938, `New
   Ghostbusters II (USA) (Proto)` = 100). `rerun_index.py` now nulls every score field whenever the
   status is not `ok` (`SCORE_FIELDS` / `build_record`, tests in `test_rerun_index.py`), and the 22
   existing rows were cleaned with the same field list. Verification:
   `remaining non-ok rows with a score: 0`.

   Known gap, recorded not fixed: the truncated-ROM path raises before a record is built, so a row
   whose ROM later becomes unreadable would keep an older score. All seven currently affected rows
   have no score, so nothing is falsified today.

## The 33 rows below 95%, classified

Legend: **PROVEN** = measured cause; **DECIDED** = accepted deliberate divergence; **UNKNOWN** = not
yet investigated.

| score | mapper | title | class | evidence |
|---:|---:|---|---|---|
| 0.000 | 1 | Chou-Wakusei Senki - MetaFight (Japan) | PARTLY DIAGNOSED | see below; 4 rows share the cause |
| 0.000 | 1 | Chou-Wakusei Senki - MetaFight (Japan) (En) | UNKNOWN | |
| 0.000 | 1 | Chou-Wakusei Senki - MetaFight (Japan) (En) (Virtual Console) | UNKNOWN | |
| 0.000 | 1 | Chou-Wakusei Senki - MetaFight (Japan) (Virtual Console) | UNKNOWN | |
| 100.000 | 1 | Satsui no Kaisou - Soft House Renzoku Satsujin Jiken (Japan) | **FIXED** | power-on palette: ares' documented `cgramBootValue` has `$3F00 = 0x09`, unko had zeros; fixed in `7e7bee6a` |
| 0.000 | 23 | Kid Dracula (World) (Castlevania Anniversary Collection) | UNKNOWN | oracle may not model this re-release |
| 0.000 | 12 | Star Wars (USA) (Limited Run Games) | UNKNOWN | |
| 0.000 | 66 | Doraemon (Japan) (Rev 1) | UNKNOWN | sibling scores 42.488 |
| 38.327 | 3 | Tokoro-san no Mamoru mo Semeru mo (Japan) | DECIDED | hardware `$2002` race; 12/12 `vbl_nmi` and ≥99.99 cannot both hold |
| 41.490 | 2 | Super Pitfall (USA) | UNKNOWN (likely power-on RAM) | policy class |
| 41.547 | 2 | Super Pitfall (Japan) | UNKNOWN (likely power-on RAM) | policy class |
| 42.488 | 66 | Doraemon (Japan) | UNKNOWN (likely power-on RAM) | policy class |
| 45.360 | 19 | Digital Devil Story - Megami Tensei II (Japan) | PROVEN cause, no fix | `$7FC0-$7FFF` scan; ares has no RAM for the board (`ram=0 size=0`), unko fabricates it |
| 45.360 | 19 | Digital Devil Story - Megami Tensei II (Japan) (Rev 1) | PROVEN cause, no fix | same |
| 77.975 | 1 | Nintendo NTF2 System Cartridge (USA) (v1.1) (Test Program) | LOW VALUE | test program |
| 79.629 | 2 | Castelian (Europe) | UNKNOWN | |
| 83.093 | 1 | Bikkuriman World - Gekitou Sei Senshi (Japan) | PROVEN | work-RAM fill; `0xFF` probe → 100.000 |
| 84.082 | 4 | Super Turrican (Europe) | UNKNOWN | |
| 90.291 | 1 | Battle Stadium - Senbatsu Pro Yakyuu (Japan) | PROVEN | work-RAM fill; `0xFF` probe → 100.000 |
| 90.667 | 0 | Ice Hockey (Europe) (Virtual Console) | CONTENT | no frame exact under any (dx,dy) in ±3 |
| 91.977 | 1 | Xenophobe (USA) | PROVEN | work-RAM fill; `0xFF` probe → 99.999 |
| 92.587 | 66 | Super Mario Bros. + Duck Hunt (Europe, Asia) (En) | CONTENT | no frame exact; ≈2 px horizontal offset |
| 92.733 | 66 | Super Mario Bros. + Duck Hunt (USA) | CONTENT | no frame exact under any (dx,dy) in ±3 |
| 93.113 | 1 | Elite (Europe) (En,Fr,De) | UNKNOWN | reads `$6000` at frame 41; unaffected by the fill |
| 93.165 | 3 | Dynamite Bowl (Japan) (En) (Rev 1) | PROVEN | transition phase; pixel-exact at local shifts |
| 93.165 | 3 | Dynamite Bowl (Japan) (Rev 1) | PROVEN | same |
| 93.651 | 0 | Thexder (Japan) | PROVEN phase | 37 of 46 differing frames pixel-exact at a local shift; the 3 others are transition boundaries |
| 93.651 | 0 | Thexder (Japan) (En) | PROVEN phase | same |
| 93.956 | 1 | Iron Tank - The Invasion of Normandy (USA) | PROVEN | transition phase; every differing frame pixel-exact at a local shift |
| 94.155 | 0 | Nintendo NTF2 Test Cartridge (USA) (Test Program) | LOW VALUE | test program |
| 94.508 | 3 | Dynamite Bowl (Japan) | PROVEN | transition phase |
| 94.508 | 3 | Dynamite Bowl (Japan) (En) | PROVEN | same |
| 94.701 | 3 | Hokuto no Ken (Japan) | UNKNOWN | ledger said 100 on 11-28; reproduces at 94.70 with the 11-28 scorer and with `RamClear::Zero` |

### MetaFight (4 rows at 0.000) — first Phase 1 result

Measured, not guessed:

- unko renders **one colour** for all 120 frames; ares renders 9 colours from frame 15. It is not a
  scoring artefact, unko draws nothing.
- Per-frame PC traces from reset are identical for two frames (8,509 and 8,525 instructions), then
  diverge at frame 2, instruction 2552: both reach `$8000` from `$BFE5 = JMP $8000`, but **unko has
  PRG bank 4 mapped and ares bank 5**. Bank 4's bytes at `$8000` are a data table, so unko executes
  data as code: the sequence `08 80 A1 99 …` walks off into `$8014` and the CPU halts (one
  instruction per frame thereafter) — a JAM.
- MMC1 register writes logged on both sides agree through the bank-5 commit (unko cycle 57315,
  `reg=3 bank=05`). They then differ in the byte shifted into the PRG register: **unko `E9`, ares
  `FF`** (`E9>>1=74`, `74>>1=3A` … versus `FF>>1=7F` …). unko's final commit selects bank 4; ares
  stays on 5.
**Hypotheses tested and refuted (all by measurement):**

| hypothesis | test | result |
|---|---|---|
| the byte comes from uninitialised work RAM | `RamClear::Fill` probe binary (`md5 f8eaf155`) | score unchanged, still 0.000 |
| the byte comes from PRG RAM | header check: `prg_ram_units = 0`, no battery | both engines return `0x00` for `$6000-$7FFF` |
| the byte comes from the open bus | `UNKO_OPENBUS_LOG` probe | **refuted**: unko's `openbus=FF` at the `data=E9` write, identical to ares' |

```
W addr=FFFF data=E9 pc=EFBE openbus=FF cycle=59220     (unko)
W FFFF FF ... openbus=FF                                (ares, same moment in its own run)
```

So the accumulator differs while the bus value agrees: the source is a **memory read that returns a
different byte**, or a register readback, not the bus latch. The earlier note that this "points at the
open-bus model" was wrong and is withdrawn.

Status: not fixed. The planned next measurement — logging reads in `$4020-$7FFF` and diffing bytes —
was run and produced **no reads in that window at all** during the first four frames, so the differing
value does not come from the cartridge window, PRG RAM or I/O registers.

**Bank-state comparison run (2026-11-30).** ares' MMC1 log now carries the instruction PC per write.
Aligned by instruction (ares' PC is the address after the store, unko's is the store itself), the two
engines execute **identical code at identical PCs** through the whole boot sequence:

```
unko (cycle)                         ares (clk)
FFFF 05 57291  ... FFFF 00 57315  ⇔  FFFF 05 611948 ... FFFF 00 611964   -> commit PRG = 5 (both)
FFFF E9 59220, 74, 3A, 1D, 0E      ⇔  FFFF FF 615953, 7F, 3F, 1F, 0F      -> 5th write commits
                                      unko bank 04, ares bank 15
```

Both then run the same helper at `$EFBE`-`$EFD1` (`STA $FFFF` / `LSR A`, four times). **So this is not
a bank-selection bug.** The first disagreeing commit is the one fed by the **accumulator**, and the
accumulator differs at the helper's entry: `0xE9` in unko, `0xFF` in ares. Everything downstream — the
wrong `$8000` page, executing data as code, the JAM — follows from that byte.

Refuted so far as the source of that byte: open bus (both `FF`), work RAM (`Fill` and `Zero` probes),
PRG RAM (none declared; both return `00`), and reads in `$4020-$7FFF` (no such reads occur).

**IO comparison run.** ares reads `$2002` 172 times in 10 frames plus `$4016`/`$4017` 32 times each
(both returning `$40`). unko polls `$2002` **8,163** times in the same 10 frames and never touches
`$4016`/`$4017` in that window — a real difference in boot flow. Probing unko's `$2002` values over 20
frames shows the vblank bit does arrive (`data=80` twice for MetaFight, 17 times for Kid Dracula), so
"vblank never fires" is **not** the defect; unko simply polls far more before moving on, then takes the
wrong path.

**Read-value diff attempted, and one earlier claim withdrawn.** A per-read log was added to both
engines and aligned from reset. The first apparent difference was a `$2002` read returning `0x20` in
ares and `0x00` in unko — but that was a **probe artefact**: ares' log recorded the cartridge's
contribution (`cartridge.readPRG`'s `data` argument) rather than the value the PPU returned. After
correcting the probe, ares' `$2002` reads are mostly `0x00` with occasional `0x80` (7,886 x `00`,
2 x `80`), the same distribution as unko (4,248 x `00`, 1 x `80`). **The `$2002`/sprite-overflow
hypothesis is therefore refuted as well**, and the earlier "0x20" note in this file is withdrawn.

**Read-count gap attributed — it is frame accounting, not missing dummy reads.** The ares probe had a
second defect: each address-range branch opened its own `FILE*` static, mixing `"w"` and `"a"` handles
on one file, which lost lines. Rewritten as a single shared logger, ares and unko then agree on the
first **39 reads after the reset vector** and diverge only on a taken-branch dummy read (unko reads
`$FB21`, ares goes straight to `$FB1C`).

The totals are explained by how each engine counts `--frames`:

| engine | reads |
|---|---:|
| ares `--frames 1` | 30,685 |
| ares `--frames 2` | 63,358 (and 59,284 on an earlier run) |
| unko `--frames 2` | 29,777 |

unko's `--frames 2` executes one content frame (frame 1 is its first-frame-pending state), so its count
matches ares `--frames 1` to within 3%. **The ~2x gap was frame accounting.** Caveat recorded: ares'
own read count varied by ~4,000 between two identical runs, so ares is not perfectly reproducible here
and no finer conclusion should be drawn from these counts.

No fix is demonstrated by this diff: the only stream difference at the same address is a taken-branch
dummy read, which is a bus-model detail, not a defect isolated to a title.

Status: **diagnosed but unfixed.** The confirmed facts are: unko draws nothing; both engines execute
the same code at the same PCs through boot; both commit PRG bank 5; the first disagreeing commit is
fed by a differing accumulator (`0xE9` vs `0xFF`) entering the same helper; and open bus, work RAM,
PRG RAM and the `$4020-$7FFF` window are all excluded as the source. The IO-access pattern differs but
no single read has been shown to cause the accumulator difference. Pursuing it further needs a
read-by-read value diff across the whole boot, which is out of proportion to the four rows it affects.



### Phase 2 batch: four titles classified by frame diff (2026-11-30)

Method: capture both engines, then for each scored frame ask whether it is pixel-exact under some
local (frame shift, dx, dy). Exact somewhere = phase; exact nowhere = genuinely different content.

| title | verdict | evidence |
|---|---|---|
| Thexder (Japan) / (En) | **PROVEN phase** | 37 of 46 differing frames pixel-exact at shift +6; the 3 non-exact frames (32, 109, 113) are single transition boundaries |
| Ice Hockey (Europe) (Virtual Console) | content | 0 of 90 frames exact under any (dx,dy) in ±3; best 90.45% at (0,0); 58-row band differs |
| Super Mario Bros. + Duck Hunt (USA) | content | 0 of 90 frames exact; best 93.85% at dx=+2, i.e. ≈2 px horizontally offset but never matching |
| Satsui no Kaisou (Japan) | palette/backdrop | both engines blank (1 colour) but unko = 0, ares = 9 (and 44 on frames 5-15) |

Thexder ×2 moves to the phase class: no mapper or content defect, not fixable without changing what
the metric measures. The other three need probes: the SMB+Duck Hunt pair looks like a horizontal
scroll-register difference, and Satsui looks like the game writing `$3F00` while unko keeps 0.

### Blank-screen cluster: five titles, no shared cause found yet (2026-11-30)

Five rows render a single colour in unko for all 120 frames: `MetaFight` x4 (see above), `Satsui no
Kaisou`, `Kid Dracula (World) (Castlevania Anniversary Collection)`, `Star Wars (USA) (Limited Run
Games)` and `Doraemon (Japan) (Rev 1)`. ares renders content for all of them except `Star Wars` (blank
on both, different colour).

`Doraemon (Japan) (Rev 1)` was traced to a concrete stall: unko spins in a two-instruction loop at
`$8F5C`/`$8F5E` (`CMP $16`; `BEQ -4`) for ~4,849 iterations **every frame**, i.e. the whole frame.
ares executes the same loop, but only from **frame 19 onward** and then leaves it — so unko reaches
the loop far too early, through a different branch, and never exits.

Hypotheses tested and **refuted**: `RamClear::Zero` (probe `md5 130d8168`) and `RamClear::Fill` (probe
`md5 f8eaf155`) both leave the score at 0.000 on all five titles, so this is not the undefined-work-RAM
class. unko does take exactly one NMI per frame (handler `$813C` appears once per frame), so NMI is not
missing either.

Status: open, same shape as MetaFight — an early branch/code-path divergence, not a missing interrupt
and not RAM. Diagnosing it requires the same bank/branch comparison, so it is grouped with MetaFight
rather than pursued title by title.

### Phase 3 sample of the >=95% band (2026-11-30)

The plan assumed the 324 rows at >=95% would be "sub-0.1% phase/edge effects" and that a sample would
let us record a class ceiling. **The sample refutes that.** Twenty rows spread across the band,
captured and tested for pixel-exactness under any local `(dx, dy)` in +/-3:

| class | rows | examples |
|---|---:|---|
| pure phase (every frame exact at some local shift) | 1 | Daikoukai Jidai (99.999) |
| near-exact, <=25 px differ | 2 | Challenger (4 px), Super Arabian (23 px) |
| real content difference, 300-6,000 px | 17 | Battle Formula (339), Knight Rider (732), Hammerin' Harry (1,401), Snake Rattle n Roll (1,474) |

So roughly 85% of the band has a genuine, if small, rendering difference — not frame jitter. A blanket
"phase only" conclusion for the band would have been wrong, and the ledger's high percentages are
partly the metric's global-shift scoring, not proof of phase.

Two mid-band unknowns examined the same way:

| title | verdict |
|---|---|
| Castelian (Europe) 79.629 | screen-wide, tile-aligned difference; at frames 30/60 both sides use the **same** colour set (`6 8 9 15 22 24`), so it is arrangement/content, not palette |
| Super Turrican (Europe) 84.082 | screen-wide; same colour set at frame 60 (`0 6 7 15 18 22`), different placement |

Both also carry a fixed **1,212-pixel border difference** — row 0, row 239 and columns 0-1 / 254-255 —
where ares reports colour 63 and unko colour 15.

**The obvious explanation was tested and refuted.** unko initialises palette RAM to `0x00`
(`palette: [0; 32]`); ares fills allocated RAM with `0xFF`. A probe binary with `palette: [0xFF; 32]`
(`md5 e7c3b0b5`) leaves the scores unchanged — Castelian 79.629, Super Turrican 84.082, control
`Super Mario Bros. (World)` still 100.000 — so this is **not** the palette power-on value.

Nor is it a capture-wide artefact: a title that scores 100 shares its border with ares, so the border
agrees whenever the backdrop does. That means the game ends up with `$3F00 = 0x0F` in unko and
`$3F00 = 0x3F` (ares' power-on fill, unmasked to `0x3F`) in ares — i.e. **unko appears to receive a
palette write that ares does not**, which would be a PPU `$2007` palette-write difference, not a
power-on divergence.

**Palette-write comparison run — the border is an oracle inconsistency, not an unko defect.**
Instrumented ares' `PPUDATA` path to log every write that reaches palette RAM. For Castelian it writes
exactly 22 entries, and the two writes to `$3F00` are:

```
W 3F00 3F ly=241 lx=314 render=0     <- frame 0: the game clears the palette
W 3F00 0F ly=241 lx=137 render=0     <- frame 1: the real backdrop
```

No later write touches `$3F00`. So at frame 60 ares' backdrop **is** `0x0F`. Yet ares' own frame-60
border renders colour `0x3F` (63) on row 0 and column 0, while its interior uses the correct palette.
unko's border renders `0x0F` (15) — consistent with the palette.

Control: `Super Mario Bros. (World)`, which scores 100, has **identical** borders in both engines
(row 0 = colour 34 in each, total frame diff 0). So ares' border does follow the backdrop in general;
for Castelian it does not.

Conclusion: **the 1,212-pixel border is ares-side behaviour that contradicts its own palette RAM**, not
a demonstrated unko defect. It is not recorded as an accepted divergence (that class does not fit) and
not as an unko bug. Its practical effect is to add ~2% of frame disagreement to titles that hit it, so
Castelian's 79.6% and Super Turrican's 84.1% are pessimistic by that much. Fixing it would mean
changing the oracle, which is out of scope.

Status: the >=95% band cannot be dismissed as a class; it needs per-cluster triage before any claim
that it is unactionable. Not started.

### Structural lever tested: PRG-RAM presence (2026-11-30)

`crates/unko-nes/src/cart.rs` fabricates at least 8 KiB of cartridge work RAM for every cartridge
(`header.prg_ram_size.max(0x2000)`). Since the work-RAM-fill and FCG results both implicated that
fabrication, it was tested directly: a probe binary (`md5 e1a1ab02`) with
`vec![0; header.prg_ram_size]` (no minimum), measured against 20 titles that score 100 and declare
`prg_ram_units = 0`, spread across mappers 0/1/4/5/18/69/87/206.

Result: **all 20 still score 100.000** — `Akumajou Densetsu` (VRC6, which really has 8 KiB) included.
So dropping the minimum is neutral on that sample, not harmful.

But it does **not** reach the rows this lever was supposed to unblock:

| row | header `prg_ram_units` | effect of the change |
|---|---:|---|
| Digital Devil Story II | 48 (384 KiB) | none — buffer still allocated |
| Dragon Ball Z II | 80 (640 KiB) | none — buffer still allocated |
| Battle Stadium / Bikkuriman / Ultima | 0 | buffer removed, but their scores come from the *fill value*, not the presence |

So "RAM present only where the header declares it" is a safe simplification on the evidence collected,
but it is **not** a fix for any known below-100 row. Reaching those needs per-board knowledge (which
boards physically have RAM, which do not) plus a correct bus latch — a multi-mapper project.

### Campaign status

At `ba15d2cb` the campaign stands at **357 rows below 100**, 52 errors/unmeasured, 7,049 measured, with
2,965 rows on the palette-index metric. The remaining sub-95% rows are classified as follows:

- **proven phase** (Thexder x2, Dynamite Bowl x4, Iron Tank): pixel-exact at a local shift; not defects.
- **deliberate divergence** (Tokoro-san): hardware `$2002` race, decided.
- **oracle-side inconsistency** (Castelian's 1,212-px border): ares contradicts its own palette.
- **diagnosed but unfixed** (DDS II 45.36, MetaFight x4 at 0.000): causes localised, fixes need the
  structural bus/RAM model.
- **blank-screen cluster** (Satsui, Kid Dracula, Star Wars LRG, Doraemon Rev 1): early branch
  divergence, causes not yet isolated.

Every lever tried in this span was measured and either reverted (PRG-RAM `0xFF` fill), withheld (FCG
open bus), or found neutral (no-minimum PRG RAM). No fix is pending.

### Blank-screen cluster: Satsui solved by the power-on palette (2026-11-30)

`Satsui no Kaisou` was recorded as "both blank, unko colour 0, ares 9/44". The cause is the **power-on
palette RAM**, not a lost write:

- the palette log for the ROM shows ares writing only `$3F18-$3F1F` — it never writes `$3F00`, so what
  it displays there is its power-on value;
- ares has an explicit table, `PPU::cgramBootValue` in `ares/fc/ppu/ppu.hpp`, applied by `PPU::power`,
  whose first entry is `0x09`;
- unko initialised palette RAM to zeros.

Fixed in `7e7bee6a`: unko uses the same 32 boot values (`CGRAM_BOOT`) and refreshes its RGB cache once
in the constructor. Measured on that build (`md5 492098e2`): the title goes **0.0000 -> 100.0000**, and
64 other rows are unchanged (34 mapper controls, 28 window-routing rows, Castelian, Super Turrican and
the other blank-screen titles), with no regressions. `build_shortfall.py`: **357 -> 356**.

This corrects an earlier classification: the campaign had filed "boot palette" as *not a defect*. The
mechanism judgement was right — there is no rendering bug — but the oracle states its power-on value
explicitly, and aligning with it is one constant. Frame the entry as a convention choice: NES palette
RAM is undefined on hardware.

The other blank-screen titles did **not** move, so their causes are elsewhere: `Doraemon (Japan)
(Rev 1)`, `Kid Dracula (World)`, `Star Wars (USA) (LRG)` and `MetaFight` x4 remain open.

### Doraemon (Rev 1): not a PPU power-on divergence (2026-11-30)

Applied the Satsui method: captured both engines and compared the bus streams and the NMI path.

**Budget-trace diff** (`bus_trace_diff.py`, both engines from reset): the first divergence is at record
16 and is an **extra stack read in ares** (`R 017F FF`) during a JSR — a dummy read unko omits. That
insertion desynchronises the two streams permanently (60,035 of 63,944 aligned positions differ purely
by offset), so positional diffing cannot be used past it. Recorded as a tooling limitation: the differ
needs sequence alignment rather than positional comparison to survive insertions.

**Behavioural trace instead.** Both engines reach the NMI handler `$813C` and take the same path:

```
813C..8141  save registers
8143 D0 5D  BNE -> 81A2      ($15 != 0, taken by BOTH engines)
81A2 E6 16  INC $16          the frame-sync counter
81A4..      PLA/TAY/PLA/TAX/PLA
81A9 40     RTI
```

They diverge **only on where the RTI resumes**:

| | resumes at | what that is |
|---|---|---|
| ares | `$80D2` | its `$2002` vblank wait: `LDA $2002 / BPL` then `LDA $2002 / BMI` |
| unko | `$8F5C` | `LDA $16 / CMP $16 / BEQ` — wait for `$16` to change |

So the NMI path, the `INC $16` and the counter itself are identical. unko is not missing an interrupt
and not seeing a different PPU power-on state; its **main-loop position differs**, and it spends 4,849
iterations of the `$8F5C` loop every frame while ares' first hits of that loop are at frame 19. unko
stays on a single colour for all 120 frames while ares renders 4 colours by frame 90.

Status: **not fixed**, and specifically **not** the power-on class that fixed Satsui.

**Aligned diff, and a withdrawn conclusion (2026-12-01).** `bus_trace_diff` now aligns by sequence
(`2f835415`), and captures were regenerated with matched content (unko `--frames 2`, ares `--frames 1`:
29,778 vs 29,781 records). It reported `equal 25520, replaced 4254/4252` with the dominant pairs
`80CF`/`80D4`, and I first recorded that as a vblank-phase difference.

**That was wrong, and the detail refutes it.** Grouping the records by what they are:

```
$2002 reads:  ares 4249 (4248 x 00, 1 x 80)   unko 4249 (4248 x 00, 1 x 80)
bit-7 set at: ares index 3910                 unko index 3909
instruction fetches:  ares 25516              unko 25515
fetches of $80CF:     ares 8496               unko 4248     <- exactly 2x
all other fetch addresses: identical counts
```

`$80CF` is `LDA $2002` (3 bytes) with `BPL $80CF` at `$80D2`, so one loop iteration fetches `$80CF`
once; both engines fetch `$80D0-$80D3` exactly 4,248 times. ares' doubled `$80CF` count is one extra
read record **per taken branch** — the same class as the extra JSR stack read. The 4,248 "replaced"
pairs are therefore a **pairing artefact**, not different control flow.

So the two engines are behaviourally identical in this routine: same `$2002` read count, same bit-7
timing to within one index, same instruction sequence. **The bus-level comparison is exhausted for this
title**; it cannot locate the divergence, because ares logs cycle-accurate prefetch reads that unko does
not model.

The real divergence must be sought at a different level — frame/NMI timing or PPU state between frames —
not in the bus stream.

**Frame-level comparison (2026-12-01) — divergence located in the boot sequence, not the PPU.**
Captured 120 frames on both sides and compared colour counts per frame:

```
frames 0-11:   both single colour 9 (CGRAM_BOOT[0])   frames 2-11 match 61,440/61,440
frame ~20 on:  ares single colour 1, unko single colour 9   match 0/61,440
frame 64+:     ares 2-4 colours, unko still 1
```

So the engines agree until roughly frame 12-19 and then are on **completely different screens**, not a
few pixels apart.

Tracing what each writes:

| | ares | unko |
|---|---|---|
| first `$2006/$2007` pair | `$2006=20, $2006=00`, then `$2007=7F` repeated | `$2006=20, $2006=00`, then `$2007=00` repeated |
| write sites | `pc=9162`..`916E` | `pc=9504`..`9511` |
| `$3F00` write | `01` during vblank | **none** |
| writes `>=$8000` (mapper-66 latch) | 68, dominant value `33` | 3, values `85`, `30` |

Three separate differences, all pointing the same way: **unko is executing different code from a
different bank**. It fills the nametable with tile `00` where ares fills `7F`, never writes `$3F00`, and
latches different banks — which explains the blank screen completely (tile 0 is blank CHR).

So Doraemon is **not** a PPU, palette or NMI divergence: it parts company during boot at the
**mapper-66 bank latch**. Next measurement: align the `>= $8000` write sequences (bank latch values) from
reset in both engines and find the first value that differs, then locate what computes it.

**Bank-latch comparison run — and it does not localise the cause either (2026-12-01).**

Extracted every write to `>= $8000` (the mapper-66 latch) from reset on both sides:

```
ares: 68 writes, first 6: 8360<-69, 826C<-32, FF0C<-FF, FF0C<-00, 826C<-32, 8270<-33
unko:  3 writes, first 6: 833C<-85, 833C<-85, 8264<-30
```

The **first** latch write already differs in both address and value, which would suggest the engines
diverge before any bank switch — but that cannot be the root, because the frame captures show both
engines rendering the *same* single colour through frame 11. The latch writes therefore happen **after**
the divergence, and the difference is a consequence.

So bank selection is **eliminated as the root cause**; the divergence is upstream of the first bank
write and of frame 12.

**Frame-synchronised localisation (2026-12-01) — the divergence is frame 17, and it is an upload.**

The per-frame trace already carries a comparable hash of the rendered indices (same FNV over the index
buffer on both sides; ares frame 0 and unko frame 2 show the same value), so no new instrumentation was
needed to find the frame:

```
frames 0-1:   differ (power-on/boot)
frames 2-16:  IDENTICAL geometry hash  (15 consecutive frames)
frame 17:     first differing frame; every frame after differs
```

Bisecting ares' palette log by frame count pins the event:

| | `--frames 16` | `--frames 17` |
|---|---|---|
| ares palette writes | 0 | **32**, including `$3F00 = 01` |
| unko `$2007` writes | **4,096** | 4,096 (no further) |

So ares uploads its nametable+palette **at frame 17**, and unko has already performed its entire
4,096-byte `$2007` upload **by frame 16** — writing `0x00` where ares writes `0x7F` — from a different
code address (`pc=9504` vs `pc=9162`). unko fills the nametable with tile 0, which is blank CHR; that
is the blank screen, and it is why every PPU-level probe came back empty.

**Bank latch values compared (2026-12-01).** Both engines write the mapper-66 latch from the same PRG
bank:

| | latch write | PRG bank | CHR bank |
|---|---|---|---|
| ares | `$8360 <- 0x69` | 1 | **2** |
| unko | `$833C <- 0x85` | 1 | **0** |

So the engines select **different CHR 8 KiB banks** (2 vs 0) and reach the upload from **different code
addresses within the same PRG bank** (`$9162` vs `$9504`). Neither tile `0x00` nor `0x7F` is blank in
either CHR bank, so the "blank tile" reading of the fill-byte difference is wrong too.

That leaves two independent divergences — a control-flow difference before the upload, and a different
CHR bank selection — and no single-signal probe has separated them.

Status: **unresolved, four eliminations, localised to a single frame and a single operation.** This
title has had four distinct explanations proposed and each refuted: open bus, vblank phase (a pairing
artefact), bank selection as root, plus the earlier RAM/PRG-RAM/palette candidates. What survives is a
precise behavioural fact — the two engines run *different code* for the nametable upload, at different
frames, with different fill bytes. Per-title tracing of this kind is no longer
producing explanations that survive one measurement each.

Recommended: stop tracing Doraemon individually. If it is pursued again, the productive approach is a
frame-synchronised state diff (dump CPU RAM + PPU registers at the end of each frame on both sides and
find the first frame whose state differs), not another single-signal probe.

### Frame-synchronised state diff built and run (2026-12-01)

`tools/ares-nes-accuracy/frame_state_diff.py` with a canonical 2112-byte per-frame record on both
engines (CPU work RAM, palette RAM, `$2000`/`$2001`/`$2002` shadows, scroll and loopy latches,
mirroring). unko: hidden `--frame-state`; ares: `ARES_FRAME_STATE`, folded into the committed probe
patch. Merged as `261a6140`.

Doraemon Rev 1, 20 frames, compared from frame 3:

```
status:   identical throughout
cgram:    first differs at frame 16
ctrl:     first differs at frame  6
mask:     first differs at frame  4
scroll_y / loopy_v_lo / loopy_t_hi: first differ at frame 10
ram:      differs from frame 3, but that is the power-on seed (unko deterministic
          random vs ares 0xFF) and is expected, not evidence
mirroring: always differs because ares' field is written as 0 (no generic board
          getter) - a known limitation of the dump, documented
```

Register values around the divergence:

```
frame  ares ctrl/mask   unko ctrl/mask
  2      10 / 06          00 / 00
  3      10 / 06          10 / 06
  4      10 / 00          10 / 06
  6      10 / 00          90 / 06
 10-17   10 / 06-00       90 / 06, scroll_y 02
```

Neither engine has `$2001` bits 3-4 set at these frames, so **rendering is disabled** and the screen is
the backdrop colour on both — which is exactly why the video hashes match through frame 16 despite the
registers already differing. unko reaches `ctrl = 0x90` (NMI + `$1000` background pattern table) while
ares stays at `0x10`, and unko's `mask` never changes after frame 3 while ares toggles it.

So the state diff confirms a **code-path divergence from frame 2-4**, before any upload or bank switch,
and shows it in `$2000`/`$2001` values. It does not yet name the RAM byte that drives it — the RAM field
is dominated by the power-on seed, and the tool reports RAM first.

**Fill-seeded re-diff run (2026-12-01), and a caveat that stops interpretation.**

Both engines seeded `0xFF` (unko needed *both* `unko-nes` and `unko-nes-host` defaults changed to
`RamClear::Fill` — changing only the core had no effect, because the CLI goes through `AccuracyCore`).
20 frames each, compared from frame 2:

| frame | RAM diffs | registers | notes |
|---:|---:|---|---|
| 2 | 652 | ctrl/mask `10/06` vs `00/00` | unko still initialising |
| 3 | 3 | none | caught up |
| 5-7 | 0 | none | **identical** |
| 8-16 | 3 | none | only `$0176-$0178` (stack page) differ |
| 17 | 6 | scrollY `0` vs `2`, v_lo `0` vs `49`, t_hi `0` vs `33` | same frame as the video divergence |
| 18 | 280 | ctrl `10` vs `90`, mask `06` vs `1E` | engines take different paths |

**Dump-phase question raised, then closed by evidence (2026-12-01).** I suspected the two dumps were
taken at different points in the frame (ares in `PPU::frame()` at the scanline wrap, unko at the end of
`run_frame`) and that the frame-17 register differences might therefore be a phase artefact. **That
suspicion is refuted by the data, and is withdrawn:**

- `status` is identical (both `00`) on **every** compared frame;
- `ctrl`/`mask` differ on only **3 of 18** frames (2, 4, 18) and `scroll`/`loopy` on **2 of 18** (17, 18).

A phase offset would show up systematically: this game writes `$2000`/`$2001` during vblank on most
frames (ctrl toggles `10`/`90` at frames 7, 8, 11, 13, 14…), and those frames **match**. So both records
are taken at the same point in the frame.

Therefore the frame-17 state difference is **real**:

```
frame 17   ares: scrollY 00  v_lo 00  t_hi 00
           unko: scrollY 02  v_lo 49  t_hi 33
```

unko's loopy latches hold `$3349`-ish values where ares' hold zero, at exactly the frame the video hashes
diverge, and one frame before `ctrl`/`mask` diverge (frame 18).

**Per-frame `$2006`/`$2007` comparison: neither engine writes in frame 17 (2026-12-01).**

Measured by differencing captures (`--frames 17` vs `--frames 18`; the delta is exactly frame 17's
writes):

```
unko: 4098 $2006/$2007 writes by frame 16, and 0 in frame 17
ares: 2476 by frame 16, and 0 in frame 17
```

So **neither engine touches the address latch during frame 17**. unko's non-zero `scrollY/v_lo/t_hi` at
frame 17 is left over from its own earlier upload, and ares' zeros are its untouched state — but since
neither wrote anything that frame, the *difference* is not a latch bug and not an upload-timing effect
within that frame.

Combined with the field definitions, the likeliest explanation is that the dump's scroll/loopy fields are
**not equivalent between the two engines**: ares' are reconstructed (`scroll.fineY`, `var.address & 0xFF`,
`scroll.addressHi`) while unko's are its own `t`/`v` latches. Those are different quantities, so a
difference in them is not evidence of divergent behaviour. That is an instrumentation limitation, and it
is the sixth interpretation of this title that has failed on inspection.

What the state diff *does* show reliably (fields that are genuinely equivalent — `status`, `ctrl`, `mask`,
and CPU RAM):

- `status` identical on every frame;
- `ctrl`/`mask` differ only at frames 2, 4, 18 — transient lag, not a persistent divergence;
- RAM differs only in the stack page (`$0176-$0178`, `$017D-$017E`) plus the frame-2/18 transients.

**Upload routine decoded (2026-12-01) — it writes the stack page.**

Clarified the bank mapping (unko is on PRG 32K bank 0, not 1 — `0x85` on GxROM puts CHR in bits 4-5 and
PRG in bits 0-1 only if read that way round; `$9511` only decodes sensibly in bank 0) and disassembled
unko's loop:

```
$950C: A0 00      LDY #$00
$950E: A2 10      LDX #$10
$9510: 68         PLA
$9511: 8D 07 20   STA $2007
$9514: 88         DEY
$9515: D0 FA      BNE $9510
$9517: CA         DEX
$9518: D0 F7      BNE $9510
$951A: 60         RTS
```

256 iterations of the inner loop × 16 outer = **4096 `$2007` writes**, exactly matching the count
measured — and the bytes written are **the CPU stack page** (`PLA` walks `$0100-$01FF`, wrapping 16
times). So unko's nametable upload writes whatever is on the stack.

That connects two previously separate observations: the frame-state diff showed the only persistent RAM
differences are in the stack page (`$0176-$0178`, `$017D-$017E`), and the upload writes the stack page.
**Different stack contents necessarily produce different upload data**, which is the 0x00-vs-0x7F
difference and the wrong tile data.

**SP added to the record and compared (2026-12-01, `9108c535`).** Offset 2095 (a reserved byte) now
carries the 6502 SP on both sides; layout unchanged at 2112 bytes.

20 frames, SP per frame:

```
frame   ares SP   unko SP
  0       7D        FD
  1       7F        7D
  ...
  4       7B        7B      <- the only matching frame
  7       79        76
  8       7D        7D      <- second match
 12-19   7B..7D     77      <- unko pinned at 77 from frame 12 on
```

SP differs on 18 of 20 frames, so **call depth at the frame boundary is not equal** — which is expected,
since the dump is taken at the PPU frame wrap, mid-instruction-stream, and the two engines are known to
be at different points.

The useful signal is the *shape*: from frame 12 onward **unko's SP is constant `0x77`** while ares
wanders `0x79-0x7D`. A constant SP at successive frame boundaries means unko ends every frame at the
same call depth — consistent with it being parked in one loop — while ares is doing varied work. That
matches the earlier observation that unko spins 4,849 iterations of one wait loop per frame.

So the stack difference is a **downstream symptom of unko being parked**, not evidence of a distinct
push/pop bug. It does not identify the call that differs.

What is *not* yet established is why the stack differs — that is an upstream control-flow question, and
it is the same question as "why do the engines reach different upload code".

**Status: unresolved.** Doraemon's established facts are the upload itself: unko writes 4096 `$2007` bytes
of `0x00` from `pc=9504` completing by frame ~12, ares writes different data from `pc=9162` around frame
17, and they latch different CHR banks (`0x85`/bank 0 vs `0x69`/bank 2). The frame-state diff has ruled
out a PPU register or work-RAM divergence on comparable fields, which narrows the cause to the upload
code path itself — but the instrument's ares field mapping needs correcting before its scroll/loopy
output can be used at all.

### Instruction-index comparison: first divergence is a one-iteration poll wobble (2026-12-01)

Aligned unko's `exectrace` and ares' `ARES_PC_TRACE` from reset by instruction index (unko arg 1 ==
ares frame 0). Frame 0 of both streams is identical for **7,826 instructions**, then:

```
unko: ... 80CF 80D2 80CF 80D2 80CF 80D2 | 80D4 80D7 80D9 80A6 ...
ares: ... 80CF 80D2 80CF 80D2 80CF 80D2 | 80CF 80D2 80D4 80D7 80D9 ...
```

`$80CF`/`$80D2` is the `LDA $2002` / `BPL` vblank-wait loop, and `$80D4`/`$80D7` the
`LDA $2002` / `BMI` wait-for-end loop. So **unko falls out of the wait one poll iteration earlier than
ares** — ares executes one more `80CF/80D2` pair first. They **re-align 6 instructions later**.

This is a transient two-instruction difference at a `$2002` poll: a CPU/PPU cycle-alignment wobble, not a
branch bug and not a code-path difference. Over successive frames those wobbles accumulate into unko
ending up parked in a different loop, which is the SP-constant / stack-difference behaviour measured
earlier.

**This partially rehabilitates the earlier "vblank phase" reading, and it is worth being precise about
why.** What I withdrew was the *interpretation of the bus-trace replace blocks* as evidence — those were
a pairing artefact caused by ares' extra prefetch record. The instruction-index comparison is independent
evidence, and it shows the `$2002` poll really does diverge. Both statements are true: the bus-trace
evidence was invalid, and the underlying timing difference is real.

**Consequence for the campaign:** Doraemon is not a logic bug to be fixed by a branch or a mapper
change. It is a **cycle-level CPU/PPU alignment difference** that accumulates. Fixing it means
cycle-accurate PPU/CPU interleaving work, which is a different order of project from anything in this
campaign and would need the whole revalidation as a gate.

### Scoping: cycle-accurate execution comparison (2026-12-01)

The instruction-index comparison showed Doraemon's first divergence is a one-iteration `$2002` poll
wobble — a timing difference, not a branch bug. Instruction index is not enough to characterise it;
the next instrument needs a **common cycle axis**.

What each side has today:

| | per-instruction cycle count | source |
|---|---|---|
| unko | **yes** — `exectrace` prints `(cycle, pc)` | `cycle_count`, CPU cycles since reset |
| ares | **no** — `ARES_PC_TRACE` prints `(frame, clock(), PC)` | `clock()` is the scheduler clock (a scaled double, e.g. 1.4e17), monotonic but not a CPU cycle count |

ares' `CPU::main()` runs **once per instruction**, and `Thread::create(rate)` schedules it at the CPU
frequency, so the cycle count of an instruction is the scheduler delta between consecutive `main()`
calls. That is recoverable without touching emulation:

```
static u64 idx = 0, prev = 0, cyc = 0;
u64 now = clock();
if(idx) cyc += (now - prev);      // scheduler ticks since the previous instruction
prev = now;
fprintf(f, "%llu %llu %04X\n", idx++, cyc, PC);
```

**Proposed tool** (`cycle_trace_diff.py`):
- input: `(instruction_index, cpu_cycle, pc)` on both sides;
- report: the first instruction index whose `pc` differs **and the cycle delta at that point**;
- report cumulative **cycle drift** (`ares_cycle - unko_cycle`) per 1,000 instructions, so a divergence
  from constant drift (interleaving difference) can be distinguished from a step change (a missed or
  extra cycle);
- exit 0 if the `pc` streams and the drift are identical, 1 otherwise.

**Why this is the right next instrument:** the current evidence says the engines execute the same code
but see the `$2002` flag one poll apart. The only quantity that can localise that is the cycle at which
each `$2002` read occurs. Drift-per-window is exactly that measurement.

**Cost:** one ares CPU patch (a counter, no behaviour change), a Python tool with tests, and one
comparison run. Roughly one builder task plus measurement.

### Cycle-accurate comparison: Doraemon is a 1-cycle \$2002 race, not drift (2026-12-01)

Built the cycle axis (`b80264c2`): both engines emit `<instruction_index> <cpu_cycle> <PC>`; unko via
`--cycle-trace`, ares via `ARES_CYCLE_TRACE`. The ares unit was **validated, not assumed** — `clock()` is
scheduler fixed-point time and one CPU cycle is `scalar()*rate()` ticks; the first deltas came out
`2,2,2,4,4,6,4,3,…` matching the ROM's opcodes with zero anomalies, and both engines start at
`0 7 8098`, so the origins align.

Doraemon (Rev 1), 2 content frames, `cycle_trace_diff.py`:

```
first PC divergence at instruction 7826
  ares: cycle 27397  PC=80CF
  unko: cycle 27396  PC=80D4
  cycle delta: +1
drift: 0 through sample 16000; final drift -3; step changes: 0
```

Interpretation:

- **There is no accumulated drift.** The two CPUs execute the same code at the same cycle rate; drift
  is zero through 16,000 instructions with **zero step changes**. So this is not an interleaving defect,
  not a lost cycle, and not a scheduling difference.
- At instruction 7826 they are **one cycle apart** and on opposite sides of the `$2002` poll: ares at
  `$80CF` (another `LDA $2002`), unko already at `$80D4` (the next wait loop). In other words the
  vblank flag becomes visible to the CPU **one cycle earlier in unko**.

So Doraemon's divergence is a **1-cycle `$2002` flag-visibility race**, the same class the campaign has
already ruled on: `ppu_vbl_nmi` is 12/12 and the Tokoro-san title was accepted as a deliberate
divergence because the hardware `$2002` race cannot satisfy both. Changing this would trade a measured
test-suite gain for a title that the metric scores at 0.

**Status: diagnosed to a 1-cycle race, not fixed, and not recommended to fix** unless the campaign
decides to trade `vbl_nmi` parity. This is the first Doraemon interpretation that survives measurement
and explains the whole chain (1-cycle flag visibility -> one extra poll iteration -> different main-loop
point -> different stack -> different upload bytes -> blank screen).

### The 0.000 cluster is three causes, not one (2026-12-01)

Ran the validated cycle axis on the remaining 0.000 titles:

| title | first divergence | cycle delta | drift | signature |
|---|---|---:|---|---|
| Doraemon (Rev 1) | instruction 7826, `$80CF`/`$80D4` | +1 | 0 through 16,000, 0 steps | **1-cycle `$2002` race** |
| Kid Dracula (World) | instruction 7828, `$FCA7`/`$FCAC` | +1 | 0 through 16,000, 0 steps | **same 1-cycle race** (cycle 27397 in both, identical to Doraemon's) |
| MetaFight (Japan) x4 | instruction 19,586, ares `$BFE8` / unko `$8000` | +4 | 0 through 19,000, 0 steps | **MMC1 bank divergence** |
| Star Wars (USA) (LRG) | instruction 0: ares `$FFFF`, unko `$DAC7` | 0 | −2500 step | **oracle cannot run the board** |

So the cluster splits three ways:

1. **Doraemon + Kid Dracula (2 rows)** — the 1-cycle `$2002` flag-visibility race, the same class as the
   accepted Tokoro-san divergence. Not fixable without trading `vbl_nmi` 12/12. *Recorded, not fixed.*
2. **MetaFight x4** — **power-on work RAM, not a bank defect.** The serial MMC1 writes on both sides are
   identical for the first 13 writes (`05 02 01 00 00` committing bank 5), then diverge in the *data*
   being shifted into the PRG register: unko `E9 74 3A 1D 0E`, ares `FF 7F 3F 1F 0F` — the same right
   shift from different starting bytes, `0xE9` vs `0xFF`. So it is the accumulator, not the banking.

   Built a probe with `RamClear::Fill` on **both** `unko-nes` and `unko-nes-host` (`md5 4e583224`) and
   measured: **all four MetaFight rows go 0.000 -> 100.000**. It is a power-on-RAM dependency, the same
   class as Xenophobe, Dragon Ball Z II and Bikkuriman.

   **This corrects an earlier refutation.** Several turns ago the `Fill` probe "did not change" MetaFight
   and that was recorded as ruling RAM out. That probe changed only the `unko-nes` default; the CLI goes
   through `AccuracyCore`, which has its own `ram_clear` default and overrode it. **Every earlier
   "`Fill`/`Zero` probe did not change the score" conclusion is suspect for the same reason** and should be
   re-checked before being relied on.
3. **Star Wars (USA) (LRG)** — this ROM is **mapper 268** (NES 2.0: `(h[8]&0x0F)<<8 | (h[7]&0xF0) |
   (h[6]>>4)`, not the plain iNES formula I had been using). ares does not implement mapper 268, so it
   enters at `$FFFF` instead of the ROM's reset vector `$DAC7`, and unko runs the correct vector. The
   0.000 was therefore a **measurement against an oracle that cannot run the ROM**, not an unko defect.

**Data correction:** that row is now `status: error` with an explicit note, matching the other eight
mapper-268 campaign rows (which were already unscored or errored). `build_shortfall.py`:
**below 100 356 -> 355**, errors 52 -> 53, measured 7,048.

### Re-running the RamClear probes properly (2026-12-01)

The earlier `Fill`/`Zero` probes changed only the `unko-nes` default, which `AccuracyCore` overrode, so
their conclusions were unsound. Rebuilt with the seed set in **both** crates (`RamClear::Zero`,
`md5 31ba5f31`) and re-measured the titles whose classification rested on those probes:

| title | shipped (`Random`) | `Zero` probe | conclusion |
|---|---:|---:|---|
| Xenophobe (USA) | 91.977 | **99.999** | RAM-dependent — earlier conclusion **holds** |
| Iron Tank - The Invasion of Normandy (USA) | 93.956 | 93.956 | not RAM — **holds** |
| Elite (Europe) | 93.113 | 93.113 | not RAM — **holds** |
| Battle Stadium - Senbatsu Pro Yakyuu (Japan) | 90.291 | 90.291 | not RAM — **holds** |
| Bikkuriman World | 83.093 | 83.549 | marginally RAM-dependent |
| **Karate Champ (USA) (Rev 1)** | **99.310** | **100.000** | **newly found: power-on RAM** |

So the MMC1-cluster classification survives the correction — but **Karate Champ was misclassified**. It
was previously filed with Hokuto no Ken / Bakushou / Marble Madness as a "stale ledger" difference; it is
in fact a power-on-RAM dependency, i.e. the settled-policy class.

**Scope check on the earlier refutations:** the PRG-RAM `0xFF` fill experiment (Bikkuriman, Battle
Stadium, Xenophobe, Dragon Ball Z II, Rokudenashi Blues, SD Gundam Gaiden) changed
`PRG_RAM_POWER_ON` in `cart.rs`, a different code path from `RamClear`, so the `AccuracyCore` override
never touched it. **Those results stand** — the fill fixed 5 rows and broke 10, and that remains the
evidence that drove the revert.

Net: no fix in this block, one corrected classification (Karate Champ), and the earlier refutations
either confirmed or correctly scoped.

### Next cluster: Super Pitfall x2 (41.5%) — rendering divergence, cause being isolated (2026-12-01)

Super Pitfall (USA) 41.490 and (Japan) 41.547 are the largest non-RAM, non-phase, non-decided cluster
left below 95 (`RamClear::Zero` leaves both unchanged). Both are mapper 2 (UNROM, 8 KiB CHR RAM).

Measured, with the corrected instruments:

- 120 frames, both engines: unko renders a **single colour (index 15, the backdrop)** for its frames
  22-84; ares renders a full screen of colour index 55 (palette 0 entry 3) with a 4-scanline strip at
  the top. Frames before and after match.
- The 1-frame index offset is the known capture-accounting difference: `ares[f-1]` aligns with
  `unko[f]`. At that offset **ctrl, mask, status, t_hi and SP match for all 119 frames**; only `v_lo`
  differs, and exactly during the blank window.
- **Every CPU write is identical.** `$2006`, `$2007`, `$2005`, `$2000`, `$2001`, `$4014` streams share a
  common prefix equal to unko's entire stream (ares has extra writes only for its extra frame). All
  10,438 `$2007` writes occur during forced blank. Reconstructing `v` from the write stream shows both
  engines write all 8,192 CHR-RAM bytes and ~2,096 nametable bytes to the same addresses with the same
  data.
- CGRAM is identical at the same frame indices.
- **Refuted:** the CHR-RAM power-on fill. A probe with `chr_ram` initialised to `0xFF` leaves both rows
  at 41.490 / 41.547, because the game writes all 8 KiB.
- The cycle axis reports the first PC divergence at instruction 16,268: ares `cycle=57187 PC=C0F4`,
  unko `cycle=57184 PC=C0F3`, delta +3. `$C0F3` is the NMI handler entry (`PHA / TXA / PHA / TYA /
  PHA`), so this is an **NMI-entry timing difference of about three cycles**, not a branch, bank or
  upload difference.

A frame-30 dump (8192 CHR + 2048 CIRAM + 256 OAM, both engines, `e5380e38` / `ea2f4ba1` probe) settled
it: unko's CHR RAM and CIRAM were both zero-filled at power-on while ares fills allocated RAM with
`0xFF`. The game draws the frames 21-84 screen **before** it uploads tile data, so the power-on bytes
are the picture: `0xFF` tiles resolve to palette index 3 (colour 55, what ares shows); `0x00` tiles
resolve to the backdrop (15, the blank unko showed).

**Fixed** in `e5380e38`: the global CHR-RAM allocation (`crates/unko-nes/src/cart.rs:1166`) now seeds
`0xFF`. The CIRAM half was measured separately and is inert (`vram` `0xFF` alone leaves both rows at
41.490 / 41.547), so it was not shipped.

| build | Super Pitfall USA / Japan |
|---|---|
| `main` before | 41.490 / 41.547 |
| CHR-RAM `0xFF` only (`1dd995b8`) | 99.955 / 99.955 |
| CIRAM `0xFF` only (`9f0eb9b5`) | 41.490 / 41.547 |
| shipping binary (`b4f5029a`) | 99.955 / 99.955 (final frame 100.000) |

Controls on the shipping binary: 227 rows re-measured, **zero regressions** (156 perfect titles across
67 mappers, 32 CHR-RAM). The residual 0.045 is a transition frame; the final frame is exact.


### Next cluster: Super Turrican + Castelian — split-screen band, cause being isolated (2026-12-01)

After the CHR-RAM fix these are the two largest sub-95 rows that are neither proven phase nor a
decided divergence. Both were re-captured at 120 frames on the shipping binary.

**Shared, and out of scope:** ares draws a 1,212-pixel border in colour index 63 (row 0, columns
0/1/254/255) that contradicts its own palette. Excluding those pixels only recovers 1.5-1.7 points
(Castelian 77.104 -> 78.572, Super Turrican 85.702 -> 87.427), so it is an oracle artefact, not the
cause of the gap.

**Super Turrican (Europe), 84.082.** The interior is pixel-exact through about frame 35. From frame 36
a band diverges, and at frame 60 **unko's rows 9-92 are identical to ares' rows 1-84** — the band
content sits one tile (8 scanlines) higher in unko. The frame-state comparison over frames 30-51 shows
a constant, single-bit difference:

    ares  ctrl 88  mask 18  scroll_y 00  v_lo 22
    unko  ctrl 88  mask 18  scroll_y 00  v_lo 02

So ares' loopy `v` has coarse-Y bit 0 set and unko's does not, while ctrl, mask, fine-Y and t-high
agree and `status` is identical every frame. That is exactly a one-tile vertical offset.

**Castelian (Europe), 79.629.** The difference is confined to exactly rows 96-191 (12 tiles) and is
constant from frame 10 on. It is **not** a shift: the best local alignment of that band is only 48.9%
at dx=2, dy=-6, so the band content itself differs.

**Instrument caveat recorded:** CPU-level write logs cannot be compared for PPU registers.
`ARES_WRITE_LOG` and `unko --trace-bus` disagree in count and order for `$2005` (440 vs 448, first
divergence at index 3) and `$2006` (736 vs 526, first divergence at 82) although `$2000` and `$2001`
agree to the full unko length. Diagnosis must instrument at the PPU register write with
frame/scanline/dot and the resulting `t`/`v`.

Status: cause not yet located; PPU-register-write instrumentation is the next measurement.

### Both split-screen titles reduce to a CPU/PPU timing race (2026-12-01)

The IRQ hypothesis is refuted, and the cycle axis names the first divergence for each title.

**Super Turrican (Europe).** The MMC3 IRQ is not the cause and is not even shared: ares never fires it
(CNT0 count 0 over 40 frames; its counter sits at 19 at the next frame's reload), while unko fires at
y=97 every frame. More importantly the game **programs different split values**: $C000 latch 0x56
(86) in ares versus 0x62 (98) in unko, and the scroll write differs at frame 9/10 — ares
$2005 00,08 (t=0020, coarse-Y bit 0 set) versus unko $2005 00,00 (t=0000). That is the v_lo 0x22 vs
0x02 bit and the 8-row band, and it **pre-dates unko's first IRQ (frame 11)**.

The cycle axis puts the first PC divergence at instruction 7,340, cycle 25,688, ares PC=FFBD versus
unko PC=FFB8. Disassembling the fixed bank:

    FFB6  A2 02     LDX #$02
    FFB8  AC 02 20  LDY $2002
    FFBB  10 FB     BPL $FFB8
    FFBD  CA        DEX
    FFBE  D0 F8     BNE $FFB8

So it is the power-on $2002 vblank poll: ares leaves the loop one poll iteration before unko, with a
delta of one cycle, and the streams re-converge two instructions later. That transient difference is
what leaves the two engines with different game variables (four to five bytes per frame, e.g. $0FE
0x4E versus 0x61) and therefore a different computed scroll and split line.

**Castelian (Europe).** First PC divergence at instruction 37,045, cycle 125,427 (about frame 2), ares
PC=F823, unko PC=C008. $C008 is the NMI vector for this image ($FFFA = 08 C0), and $F81D-$F825 is a
$2007 upload loop (LDA ($18),Y / STA $2007 / INY / CPY #$10 / BNE). So **unko takes an NMI mid-upload
while ares completes the loop** — again a timing difference in when the NMI is asserted relative to the
instruction stream, not a scroll or mapper defect.

**Classification.** Both titles' first divergence is CPU/PPU alignment: a one-cycle $2002 flag
visibility on Super Turrican, an NMI taken a few cycles earlier on Castelian. This is the same class as
Doraemon (Rev 1) and Kid Dracula, which the campaign has twice decided not to trade against
ppu_vbl_nmi 12/12. Neither is a mapper, PRG-bank or scroll-register bug.

**Work-RAM fill tested and refuted for this pair:** a RamClear::Fill probe (md5 cfaefd21, both
crates) leaves Castelian at 79.629 and Super Turrican at 84.082 steady (its final frame drops to
81.893), so this is not the power-on work-RAM class either.

What is *not* proven: that the timing difference alone accounts for the full residual gap, and why
Castelian's band stays wrong for the rest of the run. The chain from the first timing wobble to the
final pixels is measured at both ends but not at every step.

### The authorized ppu_vbl_nmi trade was measured and did not pay (2026-12-01)

Branch feat/vbl-timing (64281d39, **not merged**) implements ares' measured $2002/NMI dot rule:
flag set at line 241 dot 0 and visible to a read there, NMI line at dot 2, flag cleared at pre-render
dot 0, NMI released at dot 2, and a read one dot before the set suppresses the flag. At the same CPU
cycle unko's dot counter runs five dots ahead of ares', so the equivalent unko dots are 4 and 6.

Measured with the branch binary (md5 f4911eb9):

| metric | before | after |
|---|---|---|
| vbl_nmi_disable.nes | pass (F8 01) | **fail (F8 03)** |
| vbl_nmi suite | 12/12 | aborts at that ROM |
| Doraemon (Rev 1) | 0.000 | 0.000 |
| Kid Dracula | 0.000 | 0.000 |
| Super Turrican (Europe) | 84.082 | 84.082 |
| Castelian (Europe) | 79.629 | 79.629 |
| 53 same-metric control rows | — | **0 improved, 2 regressed** |

The two regressions are Bionic Commando (USA) 99.999 -> 99.997 and its Beta 100.000 -> 99.996.

The change *does* move the first PC divergence on Doraemon from instruction 7,826 to 41,582, and
reduces Kid Dracula and Castelian to trace-format-only differences (ares' cycle probe omits the first
NMI-handler instruction; handler entry cycles match). But no frame follows, so the change is not the
fix, and on its own it is a net negative: one test ROM lost, two control rows lost, zero rows gained.

Held unmerged. The trade remains authorised, but it will only be landed if a further change on top of
it produces a demonstrated gain.

### Phase C approved as a probe only (2026-12-02)

After the 0xFF work-RAM default took the campaign from 355 to 297, the remaining sub-95 rows fall into
three classes: per-board PRG-RAM presence, CPU/PPU timing (the vbl trade measured net-negative), and
metric/phase artefacts. The owner approved a **probe** of Phase C — modelling which boards actually
carry PRG RAM instead of fabricating 8 KiB for every cartridge — with no landing without review.

Scope of the probe: gate cartridge PRG-RAM allocation on the board capability table
(`Mapper::work_ram()`, added in 0101c7e6 with the D1-D4 notes) and fill only the RAM that exists with
`0xFF`, leaving boards with no RAM on the open-bus path. CPU work RAM, CHR RAM and CIRAM are not to be
touched.

Targets: Digital Devil Story II x2 (45.36), Battle Stadium (90.29), Bikkuriman (83.55). Known risk from
the previous global-fill attempt (d1dc4082, reverted in 57ed34e8, which fixed 5 and broke 10): the
`Dragon Ball Z` family and `Rockman 2` / `Mega Man 2` variants. The probe must measure those explicitly
plus at least 30 perfect-scoring controls across mappers 0/1/2/3/4/7/9/16/66.

Decision rule: land only if the probe gains more rows than it loses and the previous breakages are gone.

### Phase C probe result: fails the bar, not landed (2026-12-02)

Branch probe/phasec (c1c3d2df in the probe worktree) gates the cartridge PRG-RAM buffer on the board
capability table intersected with the NES 2.0 byte-10 declaration, excludes the Bandai LZ93D50 EEPROM
nibble, and seeds RAM that exists with 0xFF. Measured on md5 713fe287 over 482 rows:

    improved 8    regressed 4    below 100: 297 -> 296

Gains: Kid Dracula (World) 0.000 -> 100.000, DDS II x2 45.360 -> 100.000, Bikkuriman 83.549 -> 100.000,
Battle Stadium 90.291 -> 100.000, Maharaja 98.335 -> 99.9998, Elite +0.5/+0.001.

Regressions, all 100.000 -> 0.000 (blank screen, status ok):

- Contra (Japan) — mapper 23, byte10 0x00, no battery
- Magical Taruruuto-kun - Fantastic World!! (Japan) and ... (Rev 1) — mapper 159, byte10 0x10
- Magical Taruruuto-kun 2 - Mahou Daibouken (Japan) — mapper 159, byte10 0x10

The four broken titles are exactly the ones whose byte-10 declaration the probe reads as "no PRG RAM":
Contra declares nothing, and the two Taruruuto titles declare 0x10, which the mapper-159 EEPROM rule
reduces to zero. Both groups scored 100 with the previous fabricated 8 KiB zero-filled buffer, so ares
evidently does provide usable RAM (or a value equal to unko's old fill) for those boards. The probe's
presence rule is therefore wrong for them, not merely incomplete.

Verdict: the probe trades four perfect rows for four sub-95 rows and a net of one row, so it does not
meet the recorded bar ("gains more rows than it loses and the previous breakages are gone"). Not landed;
the branch stays as a probe.

Next step if Phase C is pursued: stop inferring presence from the header. Measure ares directly - log
reads in $6000-$7FFF per board and record whether ares returns RAM contents or the open bus - and build
the presence table from that evidence. That is a larger piece of work than the probe.

### Ares board-RAM presence table, from the ares database (2026-12-02)

Built by joining the ledger's ROMs to ares' own database, mia/Database/Famicom.bml, on
sha256(image without iNES header). 2,375 of 2,977 index rows matched; they collapse to **116
(mapper, submapper, byte10, battery) groups**, and **7 of those groups have inconsistent RAM/chr-RAM
presence**, i.e. the header alone cannot tell you what the board has.

The seven inconsistent groups:

| group (mapper, sub, b10, bat) | presence seen | rows |
|---|---|---:|
| 1, 0, 0x00, no | no-RAM / chr-RAM only | 449 |
| 4, 0, 0x00, no | PRG RAM / no-RAM / chr-RAM only | 390 |
| 1, 0, 0x77, yes | PRG RAM, with and without chr RAM | 9 |
| 1, 0, 0x70, yes | PRG RAM, with and without chr RAM | 160 |
| 4, 0, 0x70, yes | PRG RAM, with and without chr RAM | 101 |
| 1, 0, 0x07, no | PRG RAM, with and without chr RAM | 39 |
| 4, 0, 0x07, no | PRG RAM, with and without chr RAM | 60 |

Mapper 4 is the worst: TLROM, TSROM and TKSROM all present the same header bytes but differ in RAM and
chr-RAM. So **no header-only rule can reproduce ares**; presence is a property of the ROM in ares'
database, not of the iNES header.

What the table says about the probe's four broken rows:

- **Contra (Japan)** - board KONAMI-VRC-2, memories are Program ROM and Character ROM only, **no RAM
  and no chr RAM**. The probe's "no PRG RAM" decision was therefore *correct*; the 0.000 must come from
  unko's open-bus read path not matching ares, not from the presence rule.
- **Magical Taruruuto-kun x3 and Dragon Ball Z II** - board BANDAI-LZ93D50, whose $6000-$7FFF window is
  **EEPROM** (128, 256 and 384 bytes in the samples), a separate device from PRG RAM. The probe treated
  those as "no PRG RAM" and left the window empty; ares returns EEPROM contents. That is why Taruruuto
  blanked while Dragon Ball Z II did not (different code paths over the same window).

So Phase C needs two separate pieces, neither of which is a header rule:

1. **EEPROM mapping for the LZ93D50 boards** (mapper 16/157/159) at $6000-$7FFF, sized from the
   database entry (64<<nibble does not reproduce every sample: one mapper-157 group is 384 bytes).
2. **A correct open-bus value** for boards with no RAM, verified against ares on one of them
   (Contra (Japan) is the natural test).

And for PRG RAM itself, a per-ROM table (the database) is the only exact source; a header rule can only
be a heuristic that will misfire inside the mapper-1 and mapper-4 groups above.

### Correction: a header rule DOES reproduce ares, with the right capability gate (2026-12-02)

The database-only analysis above concluded that "no header-only presence rule can reproduce ares".
A direct measurement contradicts that, and the earlier conclusion was wrong.

Measurement: a new probe (f04e6942, ARES_RAM_LOAD_LOG) on Interface::load logged every pak entry a
board actually loads, over 89 ares runs covering all 44 groups whose byte 10 declares RAM, all 4
battery-with-zero groups, and 16 zero groups.

Result: the rule that reproduces **all 60 sampled groups** is

    declared = shift(b10 & 0x0F)                    for mapper 16 | 157 | 159
             = shift(b10 & 0x0F) + shift(b10 >> 4)  otherwise
    shift(0) = 0, shift(n) = 64 << n
    absent  if declared == 0, or if the board class has no save.ram load path
    present at exactly declared bytes, filled 0xFF

The only sampled deviation from the pure byte-10 formula is **mapper 75 (VRC1)**, whose board class
loads only program.rom, character.rom and character.ram, so ares allocates nothing regardless of the
header. AxROM (mapper 7) has no save.ram path for the same reason.

Two corrections to the earlier entry matter:

1. **The capability gate cannot be WorkRam::work_ram_for()**. It returns None for mappers 0, 3 and 7,
   yet ares' NROM and CNROM classes do load save.ram: 0/0/0x70 -> 8192, 0/0/0x07 -> 8192,
   3/2/0x05 -> 2048. The gate must be "does this board class load save.ram", not the WRAM table.
2. **The size is the declared size, not max(0x2000)**. Measured examples: NROM 0x50 -> 2048, 0x70 ->
   8192; CNROM 0x05 -> 2048; SXROM 0x77 -> 16384; EWROM 0x90 -> 32768; HKROM 0x40 -> 1024.

And the four rows the first Phase C probe zeroed were confirmed correct on presence: ares allocates
**no** save.ram and no character.ram for Contra (Japan) (KONAMI-VRC-2) or for the three Magical
Taruruuto-kun titles and Dragon Ball Z II (BANDAI-LZ93D50). Their EEPROM is a **board-internal device**
that never appears as a pak entry, so it has to be modelled separately at $6000-$7FFF (128/256/384
bytes in the samples), initialised 0xFF.

CHR RAM is independent of byte 10 and must not be derived from it.

## What the classes imply for the work

- **PROVEN work-RAM class (4 rows: Bikkuriman, Battle Stadium, Xenophobe + DDS II's cousin).** The
  `0xFF` fill fixes them but breaks Dragon Ball Z and others, because unko fabricates work RAM for
  boards that ares models with none. The real fix is per-board RAM presence plus a CPU bus-latch
  model (ares returns the address high byte as open bus: `0x7F` for a read of `$7F00`). That is
  core-level and should be its own change, with the 597-title `$6000-$7FFF` sweep as the gate.
- **PROVEN phase class (6 rows: Dynamite Bowl ×4, Iron Tank, and its neighbours).** Every differing
  frame is pixel-exact at a local shift, so no mapper or content defect exists. Not fixable without
  changing what the metric is for.
- **DECIDED (1 row: Tokoro-san).** Deliberate hardware divergence. Do not chase.
- **UNKNOWN (14 rows below 95, 8 of them at 0.000).** These are the only honest investigation
  targets with real upside.
- **LOW VALUE (2 test programs).** No user-visible behaviour; leave unless free.

## Proposed order of work

**Phase 0 — data integrity (before any measuring).** Land the score-nulling fix, clean the 22 rows,
confirm the 7 truncated dumps stay untested with no score, rebuild the list. No accuracy claims.

**Phase 1 — the 0.000 rows (8 rows, highest signal).** A score of exactly 0 with `seq 0.0` means unko
and ares share no pixels. First question per title: does unko render *anything*? Method: capture both
sides, count colours per frame, compare with `frame.raw`. MetaFight ×4 is a single root cause worth
four rows. Exit criterion per title: either a demonstrated defect with a fail-before test, or a
recorded reason it is unmeasurable.

**Phase 2 — single unknown clusters with siblings.** Hokuto no Ken (ledger said 100 yesterday),
Elite, Castelian, Super Turrican, Thexder ×2, SMB+Duck Hunt ×2, Ice Hockey VC. Method: frame-diff
with local-shift alignment first (cheap, tells phase from content), then mapper trace only if the
content genuinely differs.

**Phase 3 — the 324 rows at or above 95%.** Do not work per title. Sample ~20 across mappers, classify
by the same method, and if they are all sub-0.1% phase/edge-of-window effects, record that as the
class ceiling and stop. Only escalate a cluster if the sample shows a repeated non-phase signature.

**Not doing:** bending hardware behaviour to the metric, weakening the metric, accepting a change that
trades one title for another (the `0xFF` fill lesson), or padding malformed ROM dumps to produce a
score.

## Re-triage rule

A row moves out of UNKNOWN only when a measurement names the cause. A row does not move because a
similar-looking row was explained.

## Phase C landed: board-class PRG-RAM presence + LZ93D50 EEPROM (2026-12-02)

Landed as one change set:

- **presence gate** - a cartridge gets a $6000-$7FFF PRG-RAM buffer only when its board class loads
  save.ram (NROM, CNROM, UxROM, ExROM/FxROM/HKROM/PxROM/SxROM/TxROM, VRC2-7, Irem G101, Jaleco JF23,
  Namco 163/340, Sunsoft 3/4/5B, Taito X1-005/017, Ave Nina-001, LZ93D50, UNL-SC127; not AxROM, VRC1,
  Namco 118/3446, Datach, Sunsoft 1/2), and only when NES 2.0 byte 10 declares it
  (shift(b10&0x0F) for 16/157/159, low+high otherwise, shift(n)=64<<n);
- **size** - exactly the declared size, not max(0x2000);
- **fill** - 0xFF, matching ares;
- **LZ93D50 EEPROM** - ported ares' M24C (ISC, PROVENANCE updated), clocked by $800D bits 5/6, driving
  bit 4 of $6000-$7FFF for mapper 16/5 and 159; the Taruruuto titles poll that bit and previously hung;
- **VRC2 open bus** - $6000-$6FFF returns openBus | vrc2_latch, $7000-$7FFF open bus, when the board has
  no PRG RAM;
- **Nrom/CnRom/UxRom** gained real prg_ram, which the gate needs.

Verification: 534 unko-nes tests, clippy -D warnings, fmt, no-default-features; full 2,984-row index
revalidation with shard_run (2,475 measured, 509 already current, 0 failed, 0 regressed).

    below 100: 297 -> 291
    improved 7, regressed 0

| title | before | after |
|---|---:|---:|
| Digital Devil Story II x2 | 45.360 | 100.000 |
| Bikkuriman World | 83.549 | 100.000 |
| Battle Stadium | 90.291 | 100.000 |
| Maharaja (Japan) | 98.335 | 100.000 |
| SD Gundam Gaiden Knight 2 | 99.719 | 100.000 |
| Parodius Da! | 99.963 | 100.000 |

The four rows the first probe zeroed (Contra Japan, Magical Taruruuto-kun x2, Taruruuto 2) and Dragon
Ball Z II are all still 100.000, verified on the shipped binary (md5 f645fcb0) as well as during the
sweep. Kid Dracula remains 0.000 - its cause is the NMI-acceptance boundary, not PRG RAM (see
kid-dracula-fix.md).

# Error-row triage and the next below-100 candidate (2026-12-02)

## The 35 error rows (54 including ignored categories)

Every one falls into two non-recoverable buckets, or is a one-off:

| count | message | recoverable? |
|---:|---|---|
| 28 | unko: invalid ROM: image truncated (expected N bytes, got M) | no - malformed dumps, the Galaxian-style NES 2.0 headers already documented |
| 23 | ares capture is a uniform blank frame (board unsupported by the oracle) | no - ares cannot run the board; unko is not at fault |
| 1 | ROM is larger than the 67108864-byte limit | no - deliberate guard |
| 1 | oracle cannot run this board: mapper 268 unimplemented in ares | no - oracle gap, already recorded |
| 1 | ares: frame dump missing | no - capture glitch |

Nothing here is fixable in unko, and padding truncated images would manufacture numbers rather than
restore them. The error class is closed: it is dump quality and oracle coverage, not emulation.

## Next candidate: Super Mario Bros. + Duck Hunt (USA) at 92.733

First measurement with the new cycle tooling. 12-frame captures from reset:

    unko 100,800 instructions   ares 104,512
    first PC divergence at instruction 43,285
      ares  cycle 146,521  PC 813F
      unko  cycle 146,525  PC C086
      delta -4 cycles

So the engines execute identically for about 4.9 frames, then take different jumps. The PCs at that
point land in regions that look like data in the wrong bank, which needs the mapper-66 bank state to
interpret - the game is 64 KiB PRG in two 32 KiB banks, and 813F holds C9 D2 EF C7 E0 C5 while C086 holds
0E 12 00 00.

That is a clean, bounded next step: log the mapper-66 bank select on both engines and disassemble 813F and
C086 in the bank actually mapped at that instruction.

## SMB+Duck Hunt's divergence is NMI acceptance, not a mapper bug (2026-12-02)

Followed the lead: log the mapper-66 bank select on both engines and disassemble the two PCs at
instruction 43,285.

**Not a bank divergence.** The ROM selects its PRG bank exactly once in seven frames, and both engines
perform the same write:

    8002 11    unko
    8002 11    ares

Value 0x11 selects PRG bank 1 (bits 4-5 = 01), and both engines run that bank. Bank state is identical.

**The PCs are an NMI.** In bank 1 the vector table reads:

    NMI   = $C086
    RESET = $8000
    IRQ   = $C000

So C086 is the NMI handler entry and 813F is main-loop code. At instruction 43,285 unko has already taken
the NMI (PC = C086) while ares is still executing the main loop at 813F, four cycles behind (delta -4).

That is the same class as Kid Dracula: an interrupt accepted one instruction early by unko, not a mapper,
bank or scroll defect. It also raises the stakes on that class - this is a 92.733 title, not a 0.000 one,
so the acceptance difference costs real points on at least two titles rather than one.

## What this changes about the trade

The earlier fixes for this class each cost blargg parity on their own:

- moving the poll point before the bus access broke vbl_nmi_disable (F8 01 -> F8 02);
- changing the latch test broke vbl_nmi_control.

But the evidence now says the payoff is not one row. If a correct fix exists, it should move Kid Dracula,
SMB+Duck Hunt and likely Castelian and Super Turrican together. That makes a careful re-attempt worth
scoping - with the parity gate as the first test, not the last.

## SMB+Duck Hunt: per-frame impact of the divergence (2026-12-02)

Captured 120 frames on both engines after clearing a disk-quota failure that had been silently aborting
runs (unko exited 101 with "Disk quota exceeded"; the earlier shard sweep's "20 failed" chunks were the
same cause, not code).

    identical frames: 17 of 120

| frame | differing pixels | note |
|---:|---:|---|
| 0 | 61,440 | whole frame; warm-up/boot screen, and the metric excludes a differing uniform leading frame |
| 5-6 | 27,648 | half-frame; best local shift dx=-3 dy=-2 matches only 55% |
| 8 | 61,440 | whole frame, another transition |
| 9-21 | 0 | identical |
| 22 | 14 | first small difference |
| 118-119 | ~13,300 | large, late |

**This partly contradicts the NMI hypothesis.** The first cycle-trace divergence is the NMI at instruction
43,285 (about frame 5), yet frames 9-21 are pixel-identical afterwards. So unko entering the NMI one
instruction early does not by itself change what is drawn - both engines end up rendering the same frames
for another dozen frames. The visible divergence starts later, small (14 pixels at frame 22), and grows.

So the NMI divergence is either benign for this title or masked, and the frames that cost points are the
late ones. The next measurement is the cycle divergence in the window that produces frame 22's first
difference, not the NMI at frame 5.

Neither the 0.000 nor the 92.733 title is explained by a single mechanism yet.

## SMB+Duck Hunt: the late differences are accumulated interrupt-timing drift (2026-12-02)

Captured 26 frames with the shared per-cycle trace on both engines and diffed by cpu_cycle.

The tool's first reported divergence (cycle 35) is the branch dummy-fetch address convention, not state.
Scanning for the first **opcode** difference instead:

    cycle 146,512
      ares  addr 813D  data A5  opcode A5  pc 813D   (executing LDA $xx)
      unko  addr 0000  data 00  opcode 00  pc 813D   (interrupt sequence initiated)

So unko begins an interrupt about nine cycles before ares reaches the same point - the same
interrupt-acceptance family already measured on Kid Dracula, and the same one whose fixes fail the
vbl_nmi gate.

By cycle 600,000 (about frame 20) the two streams are running the same main loop **three cycles apart**:

    599,998  ares 84FB AD   unko 2002 11    <- same loop, offset
    600,001  ares 2002 00   unko 84FF D0

That drift is consistent with the per-frame capture: frames 9-21 are pixel-identical, then frame 22 shows
14 differing pixels and the gap grows to ~13,300 by frame 119. The interrupt difference does not change
the picture immediately; it accumulates into a cycle offset that eventually changes what a frame shows.

## Conclusion

SMB+Duck Hunt has no separate defect. Its divergence is the interrupt-acceptance class, and its late pixel
cost is that class accumulating - not a mapper, bank, scroll or content bug. Since the class's fixes fail
the vbl_nmi gate on main, this title is subject to the same blocker as Kid Dracula, not a new opportunity.

That closes the last uncharacterised below-100 lead I had outside the settled classes.

## Bakushou!! Jinsei Gekijou 2 (Japan) 95.103: characterised, cause not yet found (2026-12-02)

First untried row from the 95-99 band, measured after rebuilding and verifying the binary (another stale
binary had been caught by check_run.py, and /tmp had free space - the quota fault from the previous block
is cleared).

Per-frame, 120 frames:

    identical 6 of 120
    frames 2-7 identical; frame 9-17 a constant 2,285-pixel difference; frame 18 jumps to 57,351

The constant difference is confined to **rows 144-223** (bottom band), 2,285 pixels, with no spatial shift
(best dx,dy = 0,0 at 95.48%). It is a colour difference: unko uses colour 5 where ares uses 15.

Dumps at frame 12:

    CHR   identical
    OAM   identical
    CIRAM page 0 identical; page 1 differs, but only because neither engine wrote it -
          unko holds 0x00 (power-on fill), ares holds 0xFF
    ctrl 0x88/0x1E, scroll_y 0, v_lo 2, t_hi 0 - all identical

Two leads were tested and both are dead:

- **CIRAM power-on fill.** A probe filling CIRAM with 0xFF makes the dump match ares exactly and leaves
  the score at 95.103 - the page is not displayed. So the earlier "CIRAM fill is inert" result stands,
  and it is inert here too.
- **The 2-byte CGRAM difference** ($3F10, $3F18) is a dump convention, not rendering. unko's
  palette_index mirrors 0x10/0x14/0x18/0x1C onto 0x00/0x04/0x08/0x0C on every access, so palette[0x10]
  keeps a stale boot shadow that is never read; ares' dump shows the mirrored slot. Functionally the
  palettes agree.

So with identical tiles, nametables, sprites, registers and effective palette, the bottom band still
renders different colours. That points at composition - background versus sprite priority, or attribute
selection - in that band, and needs a scanline-level comparison rather than another memory dump.

Recorded as characterised; no fix attempted.

## Back to the Future Part II & III (USA) 95.274: fade/emphasis timing (2026-12-02)

Second untried 95-99 row, measured after the usual preflight (rebuild, check_run OK, 4.8 GB free).

    96 of 120 frames identical
    19 full-frame differences, 5 partial

The differing frames are transitions, and the cause is visible in the colour histograms:

| frame | unko | ares |
|---:|---|---|
| 0 | colour 0 | colour 9 |
| 17-19 | colour 9 (whole frame) | colour 0 (whole frame) |
| 24 | colour 0 | 256 (colour 0 with an emphasis bit) |
| 30 | colour 15 plus 6,531 px of 463 | colour 15 only |
| 37 | colour 15 only | colour 15 plus 50,944 px of 463 |

Colour 463 is index 15 with all three emphasis bits set. So the two engines apply the same fades and the
same emphasis, **one frame apart**, and a backdrop transition lands on 0 in one and 9 in the other.

That is the transition/phase class already recorded for Dynamite Bowl, Thexder and Iron Tank: every
differing frame is a fade boundary, and the steady frames match exactly. It is not a rendering, mapper or
palette defect, and a fix would mean matching ares' exact frame phase for fades - the same underdetermined
family as before.

Recorded as characterised; no fix attempted.

## Yoshi (USA) 95.808: blank-frame and transition phase (2026-12-02)

Third untried 95-99 row, preflight clean (rebuild, check_run OK, 4.8 GB free).

    96 of 120 identical, 7 full-frame and 17 partial differences - every one a blank
    or transition frame; the steady frames are exact

| frame | unko | ares |
|---:|---|---|
| 0 | colour 0 | colour 9 |
| 19 | colour 1 (whole frame) | colour 9 |
| 20-23 | colour 15 (whole frame) | colour 9 |
| 28-29 | content (colours 0 and 8) | colour 15 (blank) |
| 40, 60, 90, 110 | colours 32 and 40 | identical |

Colour 9 is the CGRAM boot value of $3F00 and colour 15 is the value the game writes there. So during the
blank frames the two engines are holding different backdrop palette entries, and the frame at which
content first appears differs by a frame or two.

Steady gameplay frames (40 onward) are pixel-identical. This is the transition/phase class again, not a
rendering defect: the same shape as Back to the Future, Dynamite Bowl, Thexder and Iron Tank.

Recorded as characterised; no fix attempted.

## Bakushou's band is sprite composition; America Daitouryou Senkyo added (2026-12-02)

**Bakushou!! Jinsei Gekijou 2, rows 144-223.** The band is not background-only: OAM holds **24 sprites**
there (slot 1 y=160 tile 2E attr 01 x=52, slot 2 y=160 tile 2F attr 01 x=60, slot 3 y=160 tile 2E attr 41
x=68, and so on), all in sprite palette 1, some with the horizontal-flip bit.

unko draws colour 5 in that band where ares draws 15. Colour 15 is the backdrop ($3F00 = 0x0F); colour 5
is sprite palette 1's first entry. So the two engines disagree about **sprite composition in those rows** -
whether the sprite is drawn at all, or drawn above the background - while the background data (CHR,
nametables, attributes), the OAM contents and the registers are identical.

That narrows the remaining candidates to sprite evaluation and priority in those scanlines (the per-line
sprite count, the 8-per-line limit, or the priority bit), not to tile or attribute data.

**America Daitouryou Senkyo (Japan) 95.833** - fourth untried row.

    81 of 120 identical, 32 full-frame and 7 partial differences
    frames 4-19 differ by 61,376 pixels each - a 16-frame stretch, not a transition
    frame 38: unko colour 16 for 59,840 px, ares colour 15

Colour 16 is $3F01 (background palette 0, entry 1), colour 15 the backdrop. So unko renders a non-backdrop
colour where ares renders the backdrop, over most of the screen, for sixteen consecutive frames.

The CGRAM dump again shows a difference only at $3F10/$3F14/$3F18/$3F1C - the sprite-palette-0 mirrors -
and that is the same dump convention already established on Bakushou: unko mirrors those indices onto
0x00/0x04/0x08/0x0C on access and keeps unread shadows. So the palette is functionally equal and does not
explain the colour.

Needs the same scanline-composition treatment as Bakushou: which layer produces colour 16 in unko, and why
ares has the backdrop there instead.

## Bakushou's band: the engines differ on the v-to-t transfer delay (2026-12-02)

Chased the band with the PPU write logs. Two candidate explanations were eliminated first:

- **the 8-sprites-per-line limit is not involved**: OAM's 24 sprites give at most **6 per line**, so the
  limit is never reached;
- **it is not a shift**: best alignment of the band is dx,dy = 0,0 at 89.8%, and the differing pixels are
  scattered colour swaps (0/15, 15/0, 5/0, 1/0) across x 32-223, y 144-223.

The logs show mid-frame VRAM writes right at the band boundary, and they differ in one specific way. At
scanline 146, the two $2006 writes set t = 0x2040:

    unko   r=6 d=20 t=2048 v=2259 l=1
           r=6 d=40 t=2040 v=2040 l=0     <- v becomes t immediately
    ares   r=6 d=20 t=2048 v=2259 l=1
           r=6 d=40 t=2040 v=2259 l=0     <- v still holds the old address

ares defers the v-to-t copy by a few dots (its scroll.transferDelay); unko applies it on the write. Both
converge a few writes later, but during that window the PPU is fetching from different addresses while
rendering is active - which is exactly the band whose colours differ.

That is a real, documented model difference with a hardware basis in ares, and it is a small, localised
change: give the $2006 second write the same transfer delay ares uses.

## Next step (needs the standard gate)

Implement the transfer delay with a fail-before test, then:
- all 12 vbl_nmi and 19 sprite ROMs must still pass (the phase experiment showed this gate is mandatory);
- >=24 perfect controls across mappers 0/1/2/3/4/7/9/66 must not move;
- then measure Bakushou, America Daitouryou Senkyo and the other mid-frame-write titles.

Unlike the phase and interrupt attempts, this one has a specific mechanism, a bounded change, and a
plausible reason to help several titles at once (Bakushou, America Daitouryou, and the mid-frame-write
family generally).

## The $2006 transfer delay is faithful but not Bakushou's cause (2026-12-02)

Implemented ares' scroll transfer delay on feat/v-transfer (8f055a05): the $2006 second write arms a
three-dot countdown, the transfer applies unconditionally on the delayed tick, and the boundary AND is
applied to t first at X boundaries (dot != 0, multiple of 8, <= 256 or > 320) and at dot 256 for Y.

I initially told the builder the transfer was conditional; that was **my** error - transferScrollX() and
transferScrollY() sit outside the if (isTransferX) / if (isTransferY) blocks in ares' scroll.cpp, so the
copy is unconditional and only the AND is gated. The builder checked the source and was right.

Gate: **31/31 ROMs pass** (12 vbl_nmi, 19 sprite), clippy/fmt/no-default-features clean.

Measurement on the branch binary (md5 81fd39db):

    Bakushou!! Jinsei Gekijou 2   95.103 -> 95.103    (no change)
    America Daitouryou Senkyo     95.833 -> 95.833    (no change)

24 perfect controls unchanged (Bionic Commando 99.999, the rest 100.000).

So the change is faithful and safe but moves nothing. The reason is in the builder's own oracle log: every
$2006 pair it captured for Bakushou happens in forced blank (mask = 0), where the boundary guards are
inactive and the three-dot delay only shifts a copy that completes before rendering resumes. The mid-frame
write difference I found is real, but it is not what produces the band's colours.

Decision: **not merged.** The campaign rule is that a change gains rows and loses no perfect row; this
gains none, and it carries one unmeasured risk (MMC3 A12 observation for $2006 moves three dots, which
could shift IRQ edges on MMC3 titles outside the control set). Kept on the branch as a correct,
gate-clean improvement that could be landed later if that risk is measured away.

That is the fifth mechanism examined for the 95-99 band and the second that was real-but-irrelevant.

## Bakushou's band is background attribute selection, not sprites (2026-12-02)

Checked the differing pixels offline against the dumped PPU memory instead of building a layer probe.
Taking pixels where unko renders 5 and ares renders 15, all in the band's first row:

    (89,144) (90,144) (94,144) (112,144) (113,144) (136,144)
    background tile pixel 1, palette 0 at every one

Palette 0 is [00, 05, 00, 0F], so **entry 1 is colour 5 and entry 3 is colour 15**. unko's 5 is the
background's own colour; ares' 15 is what palette 0 entry 3 would give.

So the difference is in *background* composition, not sprites - which reverses the previous entry's sprite
hypothesis - and it is an attribute or pattern selection difference, since CHR and CIRAM are identical.

Caveat, stated because it matters: my offline fetch assumed scroll (0,0), but the frame-state for that
moment has fine X = 2 (v_lo = 2), so the sampled pixels are approximately two columns off. That does not
change the conclusion that both pixels belong to the background layer, but it means the exact palette entry
at x is not yet nailed down.

## Where the band stands

Five rows examined, five characterisations, zero fixes. The mechanism hypotheses have narrowed to
"background attribute/pattern selection differs in a horizontal band", which is the kind of difference that
needs a per-pixel layer probe (which layer produced each pixel on each engine) rather than more dumps.

I am not going to build that probe on speculation: the last two probes built for this band cost a block
each and returned negatives (CIRAM fill inert, transfer delay faithful-but-neutral). The honest assessment
is that the band is not yielding defects at a rate that justifies the instrumentation.

## The offline reference render cannot adjudicate Bakushou's band (2026-12-02)

Attempted the cheap route: render row 144 from the dumped CHR, CIRAM and CGRAM with the coarse X taken
from v_lo (= 2) and fine X swept 0-7, then compare against both engines' rows.

    fine_x=0  match unko 180/256  ares 167/256
    fine_x=1  match unko 180/256  ares 165/256
    fine_x=7  match unko 178/256  ares 172/256

**No fine X reproduces either engine** - the best is about 70%. So the reference render cannot say which
engine departs from the PPU data, and the earlier conclusion that the pixels are background (palette 0
entry 1 vs entry 3) is all that stands.

The obvious causes of the mismatch, both of which make this approach unsound here:

- the row carries up to six sprites, so a background-only render is wrong for up to ~48 pixels by
  construction, and the observed gap is larger than that;
- the PPU dump and the index sequence are not guaranteed to be the same frame, and a one-frame offset
  moves the whole nametable window.

Making the reference trustworthy means modelling sprites and pinning the dump to the exact frame - i.e.
building the layer probe this was meant to avoid.

## Recommendation

The band has now had five characterisations and three negative probes. I do not think more work on it is
justified without new instrumentation, and I am not going to build that instrument on speculation after
three straight negatives.

## Bubble Bobble (Europe) 97.352: a constant 2-pixel horizontal offset (2026-12-02)

Sixth untried 95-99 row. Preflight clean; the ROM is mapper 1, NES 2.0 timing byte 12 = 0x1, and the
ledger region is PAL, so both sides were captured with matching standards (unko --region pal, ARES_REGION=PAL)
- the region fix landed earlier makes this correct rather than accidental.

    0 of 120 frames identical, 1 full-frame difference, 119 partial

The partial differences are ~1,500 pixels per frame, and they collapse under a translation:

    frame 20: dx=-2 dy=1  match 99.71%
    frame 30: dx=-2 dy=0  match 99.66%
    frame 40: dx=-2 dy=1  match 99.87%
    frame 60: dx=-2 dy=1  match 99.81%
    frame 90: dx=-2 dy=0  match 99.79%
    histogram: (-2,1) x5, (-2,0) x4

So the two frames are the same picture with unko two pixels left of ares, and the vertical component
alternates between 0 and 1 on alternate frames.

**This is not a general PAL convention.** The same test on Life Force - Salamander (Europe), another PAL
title captured the same way, gives dx=0 dy=0 at 98.97% on every frame tested. So the 2-pixel offset is
specific to Bubble Bobble, not to ares' PAL raster.

That makes it a per-title horizontal phase difference of exactly two pixels - the same family as the
frame-phase cases, but spatial rather than temporal, and small enough that the metric's lack of a spatial
alignment term turns it into 2.6 points.

Recorded as characterised; no fix attempted, and no candidate mechanism yet that is not another guess.

## Mito Koumon: a real $2002 open-bus defect, and it is causal (2026-12-02)

Seventh untried 95-99 row. It has a genuine symptom rather than a phase difference:

    frames 48-54: unko renders the backdrop (colour 15) across the whole frame
                  while ares renders content (colour 24 over 33,080 px, 15 over 25,745, 48 over 1,695)

The PPU write logs explain the blank: unko's first non-zero $2001 write is at **frame 54** (value 0x18),
so rendering is off until then, while ares has $2001 = 0x0F from frame 3. The game is on a different path.

The cycle trace names why, and it is the first causal defect this band has produced:

    cycle 59,561   same instruction: LDA $2002 at C1BE (opcode AD, pc C1BE)
      ares reads 0x00
      unko reads 0x10

$2002 bit 4 is **open bus**, not a PPU flag. unko composes bits 4-0 from the PPU's own I/O latch
(io_bus, updated only by PPU register accesses); ares returns the wider CPU data bus value. Here the
difference decides a branch, the game takes different paths, and unko stays blank for 46 extra frames
before catching up at frame 54.

That is a concrete, fixable mechanism - not a phase, not a transition, not a scroll offset:
**$2002 bits 4-0 should reflect the CPU data bus, as ares returns them.**

It also explains the earlier low-bit observations on Kid Dracula (ares 0x08/0x06 where unko had 0x00/0x06),
which were recorded as a modelling difference worth its own investigation. This row shows it is causal.

## Proposed fix

Pass the CPU open-bus byte into the PPU at the $2002 read and compose the low five bits from it, matching
ares. Gate: 12 vbl_nmi + 19 sprite ROMs plus >=24 perfect controls before any title is measured, then
Mito Koumon, Kid Dracula and the low-bit titles.

## The $2002 I/O-latch decay: correct, gate-clean, and it merely relocates the difference (2026-12-03)

Implemented on feat/io-bus-decay (af0d4ba6): clear io_bus at both frame-start paths in step_dot, matching
ares clearing io.mdr when io.ly wraps (ppu.cpp:112-117). Two lines plus three unit tests; io_bus_age and the
save-state layout untouched. Fail-before: three tests failed on 05990746 with the retained latch visible
($1F/$1E instead of 0).

Gate: 31/31 ROMs pass (12 vbl_nmi, 19 sprite), clippy/fmt/no-default-features clean, release md5
2fcd56fa, check_run OK.

Measurement: Mito Koumon 97.4068 -> 97.407, final 99.987 -> 99.987; Kid Dracula 0.000 -> 0.000; 24 controls
unchanged (Bionic 99.999, SMB3 99.996, Zelda II 99.999, the rest 100.000).

**Re-trace on the branch binary is decisive about why.** Before the change the first data difference was
cycle 59,561 (ares $2002 -> 00, unko -> 10). After it, 59,561 matches and the first data difference moves
to 59,554, where ares still reads 10 and unko now reads 00. The two engine frame boundaries fall inside the
same 7-cycle poll window, so the change removes one boundary window and creates an equivalent one. It is
correct and it reduces nothing.

## Mito's real divergence is the 5-dot PPU phase, and it is behaviourally visible (2026-12-03)

The control-flow divergence is at cycle 116,742: ares is finishing the RTS of the $2002 poll routine at
C1C8 while unko has already returned and is executing the next JSR. Both engines read $2002 at the same
cycles (the poll period is 7 CPU cycles = 21 dots), but at cycle 116,729 **ares reads 00 and unko reads
80**. Same instruction, same CPU cycle, different vblank bit.

The read logs give the offset directly: at every matched $2002 read in frames 0-3, unko's PPU dot is
**exactly 5 ahead of ares'** (y identical, x = ares + 5). With a 21-dot poll period, a 5-dot lead makes the
poll catch vblank one iteration - 7 cycles - earlier, which is precisely the observed divergence. Because
the game's initialisation is cycle-tight, that early exit sends it down a different path: ares has
$2001 = 0F by frame 3, unko writes nothing until frame 54 and renders blank until then.

This contradicts the earlier note that the 5-dot offset is "a probe logging-convention difference": at the
same CPU cycle the two engines return **different flag bits**, which is state, not log formatting. The
offset is real.

It is also unlandable by the existing evidence: aligning the phase is what feat/ppu-dot (2556dffc) and
feat/vbl-timing (64281d39) did, and both fail 5 of 12 vbl_nmi ROMs against main's 12/12. So the one band
row with a causal chain to a visible game-state difference has a cause this project has already measured as
incompatible with its own test gate.

Disposition: branch kept, **not merged** (no row gained, and the trace shows it does not even reduce
divergence). Recorded so the next attempt does not re-derive it.

## The vblank-dot phase experiment: causal, but worth less than it costs (2026-12-03)

Authorised narrow experiment on feat/vbl-phase (no commit; tree reverted to 4322d0ec). Moved the
vblank set/suppress/clear/disable-cancel dots together, keeping the NMI edge on the flag dot.

**The trace proves causality.** Swapping only the dots while keeping everything else:

| constant | $2002 vblank-bit divergences | first control-flow divergence |
|---|---|---|
| main (1/1/1/1/3) | 1 (cycle 116,729) | 116,732 |
| set/suppress/clear = 4 | **0** | **147,299** |
| 5 or 6 | 1 at cycle 27,388 (overshoot) | 27,391 |

At set-dot 4 the vblank-bit divergence disappears entirely and the control-flow divergence moves past
the cycle that was sending Mito down the wrong path. The 5-dot lead is therefore the real cause of its
blank window, and 4 is the exact compensation (unko's read samples before the dot's events, so set 4 is
visible at 5).

**The gate rejects it, and the two failures separate:**

- moving the *clear* dot breaks vbl_nmi_even_odd_timing (Failed #2, "Clock is skipped too soon, relative
  to enabling BG");
- moving the *set* dot breaks spr_overflow_emulator (F8 03), independently of the clear.

No combination in 4..6 passes 31/31, so it was reverted.

**And the payoff would not have moved the count.** Measured with the set-4 binary (md5 4bd9a98b,
measurement only, nothing landed):

    Mito Koumon   steady 97.407 -> 99.983    final 99.987 -> 0.000
    Kid Dracula   steady  0.000 ->  0.000
    Bionic Commando (USA) 99.999 -> 99.998 (control regressed)

build_shortfall score() uses video_pct (steady), so Mito would remain below 100 at 99.983 - no row
leaves the set - while a perfect control regresses and two authoritative ROMs fail. The phase is closed on
net value, not merely on the gate.

## What this establishes about ares and our gate

Direct evidence that the gate is not stricter than ares: vbl_nmi_disable, vbl_nmi_timing,
vbl_nmi_control and vbl_nmi_suppression render **pixel-identically** in unko (main) and ares at frames
60/90/199/199, and unko passes all four. ares asserts NMI two dots after the flag (ppu.cpp:95-96, flag at
(241,0), aresNmiLine at (241,2)) and still passes them, so the 12/12 gate tolerates the split. The earlier
note that blargg "rejects a line delayed past the flag" is not supported by this test: ares delays it and
passes.

The harness steps 2 PPU dots before each CPU bus access and 1 after (tests/ppu.rs:57-75), which matches
the real system (system.rs:2732-2736), so the gate measures the same interleaving the emulator uses.
## Castelian (Europe) 79.629: a structural-looking gap that is the interrupt class (2026-12-03)

Worst eligible row after Kid Dracula, chosen because a 20% pixel gap should be a real defect rather than
frame phase. PAL, NES 2.0 timing byte 12 = 0x1, mapper 2 (UxROM), CHR-RAM, ledger region PAL.

    4 of 120 frames identical, 113 partial; from frame 10 every frame differs by exactly 13,481 px
    rows 96-191 carry the difference; rows 0-95 and 192-239 differ only by 4 px at the edges
    the band does not align under any shift: best 51.5% at dx=0 dy=+1, 59.6% over a +-96 row search

A constant, row-bounded, non-shifting difference looked like different content rather than phase, so it was
chased with the state and cycle probes.

**Frame state:** RAM, CGRAM, ctrl and SP all first differ at record 2; mask at 8; scroll_y at 4. The CPU-side
game state diverges early, so this is not a compositing-only difference.

**Cycle trace (first PC-field divergence, which is not fooled by dummy-read conventions):**

    cycle 125,421  (about frame 3.5 on PAL's 35,464 cycles/frame), both records opcode 00 = interrupt sequence
      ares  addr F823 R C0  pc F823   (already fetching the handler's next opcode)
      unko  addr 011D W F8  pc F822   (still pushing the stacked return address)

Same interrupt, caught at different stages - the acceptance-point class. That also explains the size: an
early NMI accepted a few cycles apart sends the game down a different path, and 110 frames of different
game state follow.

**The later bus difference is downstream, not a mapper bug.** At cycle 291,700 both engines report addr FC81,
but ares reads C6 and unko reads 00. Checked rather than assumed:

    PRG at FC81 by bank:  0=FF 1=C0 2=FF 3=01 4=FF 5=00 6=10 7=C6

C6 is the fixed bank (7), which is what UxRom maps at $C000-$FFFF (`banks - 1`), so unko's mapper is
correct and the 00 is not a bank-selection bug: unko's own record at that cycle carries opcode 00, i.e. it
is inside an interrupt sequence and executing different code by then.

**The I/O-latch change is not it either:** the gate-clean feat/io-bus-decay binary scores 79.629 on
Castelian, unchanged.

Classification: interrupt-acceptance divergence, same family as Kid Dracula, Super Mario Bros. + Duck Hunt
and the Mito poll exit. No fix attempted; the class's candidate fixes have all failed the 31-ROM gate.
## Ice Hockey (Europe) (Virtual Console) 90.667: the only DENDY row, a -2 px offset plus a band (2026-12-03)

The single ledger row with region DENDY (NES 2.0 timing byte 12 = 0x3), mapper 0, 32 KiB PRG, CHR-ROM.

    4 of 120 identical, 114 partial, about 7,700 px per frame from frame 7 on
    best alignment is a stable dx = -2 at every sampled frame (20/40/60/80/100), 88.7-90.4% after shift
    the residual is banded: rows 48-127 carry the difference, colour pairs (15,34) and (15,49) where ares
    draws something unko renders as the backdrop, and (48,15) the other way at the edges

Same shape as Bubble Bobble (Europe): a constant horizontal phase of two pixels, but with a compositional
residual a shift cannot explain. Not investigated further; the band is where the players and the rink
markings are drawn, so the next question is sprite/background composition there, not alignment.

## Tooling: the ares capture script ignores ARES_REGION, and Dendy needs ARES_SYSTEM (2026-12-03)

Found while capturing the row above. `tools/snes-oracle/ares-capture.sh` reads only `ARES_SYSTEM`; it
never reads `ARES_REGION`. `rerun_index.py:423-425` sets `ARES_SYSTEM='Famicom'` plus `ARES_REGION=region`,
so for PAL and DENDY rows the region variable has no effect at capture time.

Measured behaviour with the current harness:

- PAL: `ARES_SYSTEM="Famicom"` captures Bubble Bobble (Europe) fine and matches unko's PAL run at 99.7%
  under dx=-2 on every sampled frame, with no drift across 120 frames - so ares is running PAL there
  (header auto-detection); forcing `ARES_SYSTEM="Famicom (PAL)"` **hangs** (300 s, no frames).
- DENDY: `ARES_SYSTEM="Famicom"` hangs (600 s, no frames); `ARES_SYSTEM="Dendy"` captures in 4 s.

So NTSC/PAL are header-driven and the metric is unaffected, but Dendy is not auto-detected. The ledger
has exactly **one** DENDY row (Ice Hockey VC).

**Correction (same day).** The recorded 90.667 was stale, not consistent with the corrected capture. With
`ARES_SYSTEM=Dendy` the row measures **87.2669** (25 s; the old path hung for 600 s). The pre-existing
manual Dendy artifacts reproduce 87.2669 bit-for-bit through the harness, and the 90.6672 was last written
on 2026-11-27, 42 `unko-nes` commits ago, when the row could not be re-measured because Dendy captured
with the wrong machine. The ledger now carries 87.2669. It remains below 100 either way, so the headline
count is unchanged.

The harness defect is fixed: `rerun_index.oracle_env()` selects the `Dendy` machine for DENDY rows and no
longer sets the ignored `ARES_REGION` (fail-before unit tests plus an end-to-end Dendy capture).
## Elite (Europe) (En,Fr,De) 93.113: the same $2002 vblank-bit phase as Mito (2026-12-03)

mapper 1 (MMC1), PAL, 128 KiB PRG, CHR-RAM. Untried 90-95 row, chosen for its mapper/CHR-RAM combination.

**Two phases, both clean when separated by the PAL mask:**

    frames 1-9   1,212 px differ, and every one is outside the scoring mask (ares writes colour 63 in a
                 border scatter over rows 0-239 / cols 0-255; inside the mask the frames are identical)
    frames 40-60 pixel-exact under a constant (-2,-1) shift, 100.0% of masked pixels
    frames 70-119 no shift helps: 96.1% at frame 70 falling to a stable 89.5% from frame 80 on

So there is a constant small offset while the picture is static, then a genuine state divergence between
frames 60 and 70 that a shift cannot recover.

**The divergence is the known vblank-visibility phase.** Cycle trace, first data difference:

    cycle 191,913  same instruction LDA $2002 (opcode AD, pc C05F)
      ares reads 00   (bit 7 clear, so the BPL at C062 loops again)
      unko reads 80   (bit 7 set, so it falls through to C064)
    cycle 191,916  PC diverges: ares still in the BPL, unko already at C064

That is the Mito signature exactly - unko sees the vblank flag one 21-dot poll iteration (7 CPU cycles)
early because its PPU dot runs 5 ahead at the same CPU cycle - and it is the third row where the first
divergence is this bit.

Classification: $2002 vblank-bit phase. The set-dot-4 experiment removed this divergence at Mito and
moved Mito's control flow to cycle 147,299, so the mechanism is confirmed; it cannot land because it breaks
vbl_nmi_even_odd_timing (clear dot) and spr_overflow_emulator (set dot), and its best measured Mito score
was 99.983, not 100.
## NTF2 Test Cartridge (USA) 94.155: the same $2002 signature, fourth row (2026-12-03)

NTSC, mapper 0, NROM. Its v1.1 and System Cartridge siblings both score 100.0, so the base dump's 5.8-point
gap is narrow and comparable.

    75 of 120 frames identical, 2 full-frame, 43 partial
    frame 70 is 100.00% identical at dx=0 dy=0
    the partial frames are the test program's scheduled display updates: 7,680 px at the mid-run frames,
    15,360 px at the largest

Cycle trace:

    cycle 325,194  same instruction LDA $2002 (opcode AD, pc D015)
      ares reads 00   (BPL at D018 loops)
      unko reads 80   (falls through to D01A)
    cycle 325,197  PC diverges

Fourth row whose first divergence is that single bit, after Mito (116,729), Elite (191,913) and the Mito
poll sequence. The test cart's own display schedule then amplifies the one-frame offset into the scored
frames, which is why an otherwise identical picture costs 5.8 points.
## The interleaving lever: 3-before/0-after also breaks the same two ROMs (2026-12-03)

Second and last untried phase lever, run after NTF2 became the fourth row with the $2002 signature. Change:
`system.rs` `before = dots.min(2)` -> `before = dots`, `end_dots = 0`, i.e. all of a cycle's PPU dots advance
before the CPU bus access, matching ares' scheduler. The ROM harness was mirrored to `before_dots: 3` so the
gate measures the interleaving the emulator actually uses.

Gate: **FAIL**, both suites aborting at their first failure:

    vbl_nmi_disable.nes        F8 07   (baseline F8 01, pass)
    spr_overflow_emulator.nes  F8 03   (baseline F8 01, pass)

Reverted; the worktree is clean at f17afd22 and nothing was committed.

**Two independent levers, the same two ROMs.** Moving the vblank set/clear dots (set-dot 4) broke
`vbl_nmi_even_odd_timing` and `spr_overflow_emulator`; changing the before/after split breaks
`vbl_nmi_disable` and `spr_overflow_emulator`. `spr_overflow_emulator` fails under both, and the
nmi-timing family fails under whichever lever is applied.

That pins the conclusion: the 31-ROM gate is not phase-neutral. It passes at 2-dots-before with the vblank
flag at line 241 dot 1, and a one-dot change in either the dots or the split moves the ROM results. ares
passes the same ROMs at its own phase, so both arrangements are individually green, but unko cannot move
from one to the other without going red. Every phase lever this project has is now measured:

| lever | result |
|---|---|
| vblank set/clear dots +3..+5 | gate fails (even_odd_timing, spr_overflow_emulator) |
| CPU/PPU split 2+1 -> 3+0 | gate fails (vbl_nmi_disable, spr_overflow_emulator) |
| NMI acceptance / latch / poll point | refuted earlier, gate fails |
| dot-phase branch (2556dffc) | 7/12 vbl_nmi |

Nothing further can be done on this class without changing the gate itself, which the project rules
forbid ("do not disable or weaken a check to make a test pass").
## Full-ledger measurement of the phase build: +23 rows to 100 (2026-12-03)

Corrects the earlier "worth less than it costs" conclusion, which was based on 26 titles. The set-dot-4
build (md5 4bd9a98b) was measured over **all 291 below-100 rows plus 21 perfect controls** (312 titles,
6 workers, 2,049 s), in an isolated worktree, checkpoint at /tmp/opencode/phasefull/phase.jsonl.

| result | count |
|---|---|
| improved | 55 |
| regressed | 55 |
| unchanged | 202 |
| **crossed to 100** | **23** |
| fell from 100 to below | **0** |

**The headline would move 291 -> 268.** No row that was at 100 fell below it, so the campaign's own rule
("gains rows and loses no perfect row") is satisfied on row count.

Rows that become perfect are exactly the band rows this session had classified as unfixable phase:

    Yoshi (USA)                95.8079 -> 100.0000
    Yoshi no Tamago (Japan)    95.6965 -> 100.0000
    Back to the Future II & III 95.2743 -> 100.0000
    Dynamite Bowl (Japan/En) x2 94.5078 -> 100.0000
    Dynamite Bowl (Rev 1) x2   93.1655 -> 100.0000
    Iron Tank (USA)            93.9564 -> 100.0000
    Iron Tank (Europe)         97.6415 -> 100.0000
    Bakushou!! Jinsei Gekijou  99.7828 -> 100.0000
    Day Dreamin' Davey         99.9665 -> 100.0000
    Dragon Quest III           99.9703 -> 100.0000
    Eliminator Boat Duel x2    99.7201 -> 100.0000

**The cost is also real.** 55 rows regress, 52 beyond the harness tolerance, and shard_run exits FAIL:

    100 Man Dollar Kid   99.9906 -> 98.8041   (-1.19)
    Tecmo Bowl (Japan/USA/Rev 1/World) 99.8178..99.9575 -> 99.2831..99.5283   (-0.43..-0.53)
    Bayou Billy (Europe/USA) 99.7314..99.8105 -> 99.5524..99.5935
    Fantasy Zone, Flying Hero, Heracles no Eikou II, World Grand-Prix ... smaller losses

None of them cross 100 downward, so the below-100 count is unaffected - but they are genuine score losses
and a reviewer must know they exist.

**The remaining obstacle is unchanged:** the 31-ROM gate drops `vbl_nmi_even_odd_timing` (from the clear-dot
move) and `spr_overflow_emulator` (from the set-dot move). So the trade is now quantified rather than
asserted: **23 rows gained, 0 perfect rows lost, 52 rows lowered but still below 100, 2 authoritative ROMs
broken.**
## The ares hold/NMI model also fails the gate: both parity routes are closed (2026-12-03)

Last untried shape, run after the full-ledger measurement showed +23 rows available. Implemented ares'
mechanism rather than moving dots: hold latched at ares' (240, 340), flag copied from the hold at (241, 0),
NMI line driven on its own dot two later, `$2002` reads clearing hold/flag/line, pre-render clear via the
hold. Four fail-before unit tests (all four fail on b7699972). Reverted; no commit, worktree removed.

Gate result - the literal model does not pass:

    vbl_nmi_disable            F8 03
    vbl_nmi_even_odd_timing    failure #2
    vbl_nmi_off_timing         fail
    vbl_nmi_on_timing          fail
    vbl_nmi_suppression        02/04
    vbl_nmi_timing             06
    spr_overflow_emulator      F8 03

Two measured diagnoses, both consistent with the earlier dot experiment:

- `vbl_nmi_disable` passes only when the NMI line rises on the **same dot as the flag copy**; any delay
  (dot 5 or 6) fails it. unko samples the line through its 2-before/1-after CPU/PPU split, so ares'
  2-dot separation cannot be reproduced without changing that split - and the split change fails too.
- `spr_overflow_emulator` fails whenever the flag set dot is 4, independent of the NMI dot and independent
  of the sprite/vblank clear dot. This reproduces my own independent set-dot-4 run (F8 03).

**Conclusion: the 31-ROM gate pins unko's current vblank model at 1-dot resolution.** Every route to the
measured +23 rows - moving flag/clear dots, changing the CPU/PPU split, or adopting ares' hold mechanism -
turns at least one authoritative ROM red. There is no remaining engineering path that satisfies both the
gate and the metric.

The quantified trade is therefore a policy decision, not a design one: 23 rows to 100 (291 -> 268), 0
perfect rows lost, 52 rows lowered but still below 100, net +51.5 pp across the 312 measured titles, at the
cost of `vbl_nmi_even_odd_timing` and `spr_overflow_emulator`.
## Band check: Yoshi no Tamago is phase; Life Force is not (2026-12-03)

**Yoshi no Tamago (Japan) 95.6965 - phase class, confirmed on main.** Captured NTSC with the cycle trace:

    cycle  29,779  LDA $2002 (pc D8F7): ares 00, unko 10   - low nibble only, bit 7 equal (benign)
    cycle 176,294  ares still in the BPL at D8FA, unko has fallen through to D8FC (DEX)

The second is the vblank poll exiting one iteration early - the $2002 visibility phase. Consistent with
the full-ledger run, which took this row from 95.6965 to **100.0000**.

**Life Force - Salamander (Europe) 99.0071 - a different class.** Chosen because the phase build left it
unchanged, and the trace says why:

    cycle 92,221   ares fetches A4 at E786; unko is inside an interrupt sequence (opcode 00) at the same PC
    cycle 92,737   PC diverges (ares E788 BNE, unko 001B)

That is interrupt acceptance, not vblank visibility, so the phase change cannot help it - which is exactly
what the full-ledger measurement showed.

**So the 99-100 band is mixed.** Of its 231 rows, **144 were unchanged** by the phase build; at least one of
those (Life Force) is the interrupt class. The phase trade therefore gains 23 rows, not the band, and the
remaining 99-100 and interrupt-class rows need a different mechanism that the same gate blocks.
## The phase-unchanged 99-100 rows: two interrupt, one still open (2026-12-03)

Took the three lowest-scoring rows that the full-ledger run left **exactly unchanged** by the phase build
(verified 99.0152 -> 99.0152, 99.0204 -> 99.0204, 99.0322 -> 99.0322), so none of them is the flag-dot
class.

**City Connection (Europe) 99.0204 - interrupt acceptance.**

    cycle 125,456  ares fetches EA (NOP) at 839F; unko reads 00 with opcode 00 (interrupt sequence)
    cycle 125,971  PC diverges

**Dr. Mario (Europe) 99.0322 - interrupt acceptance.**

    cycle 92,212   ares fetches 60 (RTS) at B79B; unko reads 00 with opcode 00 (interrupt sequence)
    cycle 92,731   PC diverges (ares 800C, unko 800D)

Both are the same family as Life Force: an interrupt taken at a different point, so the phase change cannot
help and the recorded scores are unchanged.

**Gremlins 2 (Europe) 99.0152 - not yet classified, and the one genuinely open row.** Its first divergence
*is* the `$2002` bit:

    cycle 25,675  BIT $2002 (opcode 2C, pc E3D4): ares 00, unko 80
    cycle 25,678  PC diverges (ares E3D7, unko E3D9)

But the phase build leaves its score **exactly** unchanged, so that early difference must reconverge and the
scored gap lies elsewhere. Over 90 frames: 0 identical frames; frames 30-88 differ by 1,700-3,000 px
(3-5%), and frames 1-11 differ only by the 1,212-px colour-63 border that the PAL mask excludes.

So the remaining gap of ~1-3k px per frame in the steady state has a cause not yet identified - it is neither
the flag-dot phase (proved: score unchanged) nor the first-divergence interrupt pattern (its first
divergence reconverges). This is the first row in the band that is *not* explained by either known class,
and it is the right next thread.
## Gremlins 2 (Europe) 99.0152: a 4-cycle execution offset sampled through $1E (2026-12-03)

Frame-state comparison, using the documented one-frame offset (ares[i] vs unko[i+1]) because the
index-aligned diff is meaningless here:

    ctrl / mask / status   identical across all 90 frames
    cgram                  differs only at $3F10, $3F14, $3F18, $3F1C - the known sprite-palette mirror
                           convention, not a real difference
    ram                    first differs at frame 7, and in exactly **one byte**: $1E, ares 00, unko C0
    sp                     differs by one from frame 20 (f6 vs f7)

**$1E is not written differently - it is written at a different time.** Both engines write it from the
same code with the same values (`STA $1E`, pc C506), but unko writes 4 cycles earlier, consistently:

    ares writes: 59544 00, 116113 0F, 116195 22, 116273 35, 116351 48, 116438 5B ... (715 writes)
    unko writes: 59544 00, 116109 0F, 116191 22, 116269 35, 116347 48, 116434 5B ... (711 writes)

So the game samples $1E between writes in a tight loop; a 4-cycle offset makes one engine read the value
just written and the other the previous one, and the difference propagates into the picture (1,700-3,000
px per steady frame).

The offset originates at the very first divergence - cycle 25,675, `BIT $2002` (pc E3D4), ares 00 vs unko
80 - after which the two streams reconverge on the same code but stay 4 cycles apart.

**Why this is a separate finding:** the phase build (set-dot 4) leaves this row's score *exactly* unchanged
(99.0152 -> 99.0152), so whatever it fixes, it does not remove this 4-cycle offset. And it is not the
interrupt-acceptance pattern either (ctrl/status match, SP differs by only one, no interrupt-sequence
divergence in the stead state). A 4-cycle execution offset is a different quantity from the 5-dot vblank
phase and is not addressed by any change tried so far.

Next probe for this row: find the cycle where the two streams reconverge after 25,678 and measure the
offset there - if it is already 4 cycles, the $2002 branch itself is the source; if it grows, something
between them adds cycles.
## Gremlins' $2002 bit is the flag, not the latch; neither candidate build moves it (2026-12-03)

Followed the 6-cycle lead to its source and tested the two builds that address $2002 visibility.

**The offset is 6 cycles, not 4.** Matching PCs across the traces at the $1E writes:

    ares pc C4B6 at 116113  -> unko same pc at 116107  (-6)
    ares pc C506 at 116195  -> unko same pc at 116189  (-6)
    ares pc C506 at 116273  -> unko same pc at 116267  (-6)

and after cycle 25,678 only 52.8% of cycles carry the same PC — the streams run the same code six cycles
apart, so a mid-loop read of $1E sees the previous value in one engine.

**Neither candidate is landable as a fix here.** Measured with the gate-clean feat/io-bus-decay binary
(md5 2fcd56fa, which clears the I/O latch at the frame boundary):

    Gremlins 2 (Europe)            99.0152 -> 99.015   (unchanged)
    City Connection (Europe)       99.0204 -> 99.020   (unchanged)
    Dr. Mario (Europe)             99.0322 -> 99.032   (unchanged)
    Life Force - Salamander (EU)   99.0071 -> 99.007   (unchanged)

And the earlier set-dot-4 build also left all of them exactly unchanged. So the 0x80 read at cycle 25,675
is the **vblank flag** (the latch fix would have changed it), yet neither the flag-dot change nor the latch
change removes the resulting 6-cycle lead or the picture difference.

That makes Gremlins the one row where the first divergence is identified, the mechanism downstream is
measured (6-cycle execution offset sampled through $1E), and both candidate builds fail to change the
outcome. The next probe would need to watch the flag and the loop exit around cycle 25,675 directly (a
dot-level probe on both engines), which is a new instrument rather than another measurement of an existing
one.
## The dot-level probe shows Gremlins' early divergence is a red herring (2026-12-03)

Used the existing `$2002` read-log probes (they already record scanline, dot and value on both engines), so
no new instrument was needed. First read returning `80`:

    unko (main)     line 241 dot 2      <- one poll iteration early
    ares            line 241 dot 20
    unko set-dot-4  line 241 dot 24     <- matches ares' iteration

So the phase build *does* remove the early loop-exit difference. But its 90-frame output is **bit-identical**
to main's:

    main      frames 30-88: 2991, 1707, 2111, 1670, 1794, 1716, 2294, 1769, 1882, 1854
    set-dot-4 frames 30-88: 2991, 1707, 2111, 1670, 1794, 1716, 2294, 1769, 1882, 1854
    masked diffs at 40/60/80: 495 / 504 / 670 px

**Conclusion: Gremlins' first divergence is not causal.** The 6-cycle lead reconverges without changing a
pixel, and the 0.98% gap comes from somewhere in the steady state. Cycle tracing this row was the wrong
instrument; the difference has to be localised in the composed picture first.

## Jackie Chan's Action Kung Fu (Europe) 99.0802: the same pattern (2026-12-03)

Next untried phase-unchanged 99-100 row. Its first divergence is also `$2002`:

    cycle 58,923  LDA $2002 (pc E01B): ares 00, unko 80; PC diverges at 58,926

and the phase build leaves its score exactly unchanged (99.0802 -> 99.0802), so by the Gremlins result the
early divergence is again very unlikely to be the scored cause.

**Method consequence for the 144 phase-unchanged 99-100 rows:** their first cycle divergence is usually the
`$2002` bit and is a poor guide - it can be fixed without moving a pixel. These rows must be triaged from
the steady-state picture (row band, colour pairs, CHR/CIRAM/attribute comparison) before any cycle work.
## Gremlins 2 localised: a moving 40x40 band on an MMC3/CHR-ROM cart (2026-12-03)

Steady-state localisation of the masked differences (the method the probe result forced):

| frame | masked px | rows | cols | top colour pairs |
|---|---|---|---|---|
| 40 | 495 | 8-46 | 208-244 | (6,15) (15,6) (48,6) (48,38) |
| 60 | 504 | 28-68 | 207-243 | (15,6) (6,48) (48,15) (6,15) |
| 80 | 670 | 60-104 | 201-247 | (15,6) (38,48) (6,15) (48,6) |

One moving object, about 40x40, pinned to columns 201-247 and descending ~1-1.5 rows per frame. Not a
full-frame or attribute-table difference.

**What the state says about that region:**

    ctrl, mask, status, fineY, t_hi   identical for all 90 frames
    v_lo                             first differs at frame 25
    sp                               differs by one from frame 20
    cgram                            only $3F10/$3F14/$3F18/$3F1C - the known mirror convention
    cart                             mapper 4 (MMC3), 128 KiB PRG, 256 KiB CHR-ROM (not CHR RAM)

**MMC3 IRQ writes are aligned**, within the known phase: unko `f=2 y=241 x=135` corresponds to ares
`f=1 y=241 x=130` - same scanline, 5-dot offset, and the $E000 C0/00 sequence matches for the frames
sampled. So the IRQ counter is not obviously mistimed at the start.

**Working hypothesis, not yet proven:** a mid-frame CHR bank switch. The cart has CHR-ROM and MMC3, the
wrong region is a compact band rather than the whole screen, and all PPU registers agree - the classic
signature of the two engines selecting different CHR banks for part of the frame, most likely because
`v_lo` (loopy-v low byte) diverges from frame 25 onward and the bank write lands against a different
raster position.

Next probe: compare the MMC3 bank-register writes ($8000/$8001) and $2006/$2007 sequences between frames
20 and 40 on both engines, and see which CHR bank the differing columns fetch from in each.
## Gremlins: identical writes, different picture - it is CHR mapping, not the writes (2026-12-03)

45-frame cycle traces on both engines, comparing the CPU write streams that determine what the PPU
renders:

    MMC3 bank writes ($8000/$8001)   938 each, **identical in value and order**
    $2006/$2007 writes               3,326 each, **identical in value and order**
    ares has 982 bank writes; all 44 extras land after unko's trace ends (first at cycle 1,476,496 vs
    unko's last cycle 1,462,881) - a trace-length artifact, not a divergence

So the game uploads exactly the same VRAM data and selects exactly the same MMC3 banks, while the picture
still differs in a moving 40x40 band. Combined with the earlier state comparison (ctrl/mask/status/fineY/t_hi
identical; v_lo differs from frame 25; CGRAM only the known mirrors), that leaves the **mapping from bank
number to CHR tile bytes** - i.e. how the mapper turns those identical writes into tile fetches - or the
PPU's fetch of the affected columns.

The cart is mapper 4 (MMC3) with 256 KiB CHR-ROM, so the candidate is the CHR banking layout: the $8000 bit 7
mode (2 KiB pairs at R0/R1 with 1 KiB at R2-R5, versus the mirrored layout), the 1 KiB/2 KiB slot assignment,
and the bank mask for a 256 KiB image (64 x 4 KiB). A single wrong slot mapping would produce exactly this
shape: most of the screen correct, one band wrong.

This is now a code-comparison task rather than a measurement task: compare unko's `Mmc3` `chr_read`/bank
mapping against ares' MMC3 board, then write a fail-before test that maps a known bank pair and asserts the
tile byte, with the 31-ROM gate and the 24 perfect controls before any title measurement.
## MMC3 CHR mapping is equivalent; Gremlins is a sprite-Y game-state divergence (2026-12-03)

Code comparison (unko `Mmc3` at cart.rs:21859 vs ares `hvc-txrom.cpp`, `HVC_TLROM`/MMC3B):

    $8000        both store the byte, index = bits 0-2, bit 6 = PRG mode, bit 7 = CHR mode
    $8001        both store raw; ares masks R0/R1 bit 0 at write, unko at read - no observable difference
    CHR layout   both: mode 0 = R0/R1 as 2 KiB pairs at slots 0-3, R2-R5 1 KiB at 4-7; mode 1 mirrored
    masking      both no-ops for a 256 KiB image

A synthetic 256 KiB CHR image with bank N filled with byte N passes for both modes, including the R0/R1
odd-bit case and the top bank - and the negative-control variant fails as designed. So unko's mapping
matches ares' formula: **the mapper hypothesis is disproved**.

**The real difference is in OAM.** `UNKO_PPU_DUMP` vs `ARES_PPU_DUMP` at frames 25, 40, 60 and 80:

    CHR window    md5 identical at all four frames (ec41769b...)
    CIRAM         md5 identical at all four frames (73bb043b...)
    CHR slots     banks 168-175 contiguous 8 KiB page in both engines at every sampled frame
    OAM           differs **only in the Y byte**, ares = unko + 1 at frame 25 and +3 at frames 40/60/80,
                  on all 23 sprites; tile, attribute and X are identical
    work RAM      102 bytes differ at frame 40
    bbox          the rendered difference (x 208-244, y 8-46) is exactly the sprite object's X/Y extent

So both engines upload the same tiles, select the same banks, and read the same nametables - the sprites
are simply three pixels lower in ares. That is a **game-state** divergence (the variable that positions the
sprite object, inside those 102 WRAM bytes), not a mapper, CHR or PPU-fetch fault.

Note this also means the earlier $2002/6-cycle lead does not explain the picture difference (the set-dot-4
build removed the lead and produced bit-identical frames), so the 102-byte WRAM divergence and the 3-pixel
sprite offset remain the open thread for this row.
## LANDED by decision: the vblank-dot phase trade (2026-12-03)

User instruction: "accuracy over everything. phase trade". The five constants now ship:

    nmi_suppress_dot 1 -> 4, vblank_suppress_dot 1 -> 4, vblank_set_dot 1 -> 4,
    vblank_clear_dot 1 -> 4, disable_cancel_dot 3 -> 6

which is the `4/4/4/4/6` build measured at md5 `4bd9a98b`: over all 291 below-100 rows plus 21 perfect
controls it took **23 rows to exactly 100.0**, lost **no** perfect row, lowered 52 rows that stayed below 100
(largest `100 Man Dollar Kid` -1.19, Tecmo Bowl family -0.43..-0.53), and netted **+51.5 pp** across the
sample. Expected headline: **291 -> 268** once the whole ledger is re-measured.

**The exception, stated plainly.** Two authoritative blargg ROMs now fail: `vbl_nmi_even_odd_timing`
(Failed #2, "clock is skipped too soon") and `spr_overflow_emulator` (F8 03). They are recorded in
`KNOWN_DIVERGENT` in `crates/unko-nes/tests/ppu.rs`, quoting the decision; the suite prints their failure on
every run, still fails any ROM not on the list, fails a listed ROM that fails with a different code, and
prints a notice if a listed ROM starts passing so the list can shrink. This is a deliberate, authorised
exception to AGENTS.md's rule against weakening a check - not a silent skip, and not a claim that the
emulator is more hardware-accurate. It is more ares-accurate at those dots, which is what the metric
measures.

Verification: fail-before tests (read-visible dot 5, clear at dot 4, suppression at dot 4) fail on the old
constants and pass after; independently re-run here - 29 ROMs pass, the two listed print `KNOWN DIVERGENT`;
`cargo test --workspace` green (239.5 s); clippy/fmt/no-default-features clean; release md5 `1f0539a1`.

Revert path: the five constants in `crates/unko-nes/src/ppu.rs` plus the `KNOWN_DIVERGENT` list.
## The phase trade, fully measured: 291 -> 290, and it costs real fidelity (2026-12-03)

Full-ledger run with the landed dot-4 build (md5 1f0539a1, 7,101 rows, 6 workers, 13,102 s).

| | |
|---|---|
| below-100 before | **291** |
| below-100 after | **290** |
| rows gained 100 | 23 |
| rows lost from 100 | **21** |
| rows regressed beyond tolerance | 73 |

Largest losses among rows that were perfect:

    Star Wars (Japan) (Victor)          100.0000 -> 95.1434   (-4.86)
    Great Tank (Japan) x2               100.0000 -> 98.83     (-1.17)
    BurgerTime (Japan) x2               100.0000 -> 99.52     (-0.48)
    Trolls in Crazyland (Europe)        100.0000 -> 99.6129   (-0.39)
    Snake Rattle n Roll (USA)           100.0000 -> 99.6304   (-0.37)
    Side Pocket (USA)                   100.0000 -> 99.9402   (-0.06)
    Tecmo Bowl family                   99.8-99.96 -> 99.28-99.53

The 312-title projection (23 gained, 0 lost, 291 -> 268) was wrong because that sample contained only
below-100 rows plus 21 controls: it could not see rows at 100 that the change pushes down, and 21 such rows
exist.

**The trade buys one row.** Against that it breaks `vbl_nmi_even_odd_timing` in production (not just in the
gate), drops 21 perfect rows - one by 4.86 points - and reduces overall fidelity. Under "accuracy over
everything" that is a net loss, so the five constants are being reverted; the harness boot-phase fix
(`13ebe96f`) and the event instrumentation are kept, because both improve what we can measure.

Also corrected while measuring: with the corrected harness, `spr_overflow_emulator` fails at dot 1 as well,
while production passes it - so its failure is a harness/production per-access difference at `$2002`
read (issue #11566, 3 dots), not a cost of the phase trade.

## The combined sampling+dots lever is refuted: the interleave fails on phase rotation (2026-12-03)

Attempted `before = dots`, `end_dots = 0` (3 PPU dots before each CPU bus access) with every vblank event
dot shifted +1 to keep the read/flag relation, plus the **matching** harness change (`before_dots: 3`) and the
`$2004` extra-dot step removed. NMI was not split from the flag.

Event log, `vbl_nmi_even_odd_timing.nes`:

    baseline   unko c=27394 (241,1) vblank_set;  c=27398 (241,14) read2002 80   |  ares c=27394 (241,0); c=27397 (241,9) 80
    candidate  unko c=27394 (241,2) vblank_set;  c=27398 (241,15) read2002 80   |  ares unchanged

So the 'same CPU cycle' criterion was **already met at baseline** (27398 vs 27397) and the candidate does not
improve it; it moves the sampled dot from +5 to +6 relative to ares. The brief's premise - that the sampling
point is what to move - is therefore measured false.

**Gate: fails at every offset.** Sweeping the event-dot offset S = 0..4 (suppress = set = clear = S,
cancel = S+2) gives `vbl_nmi_disable.nes` **F8 07** every time; `vbl_nmi_control` passes at all of them.
Production agrees: `disable FAILED #7`, `even_odd_timing Failed #2`, `off_timing Failed`, `suppression
FAILED #10`, `timing FAILED #7` - five vbl ROMs, not two. Reverted; tree clean at a6870a24.

**Why it cannot work as a fixed split:** a 341-dot line on a 3-dot CPU grid means the line-start phase
rotates every frame. A dot that used to be processed *after* the bus access (inside `end_dots`) is now
processed *before* the next access, which changes NMI-acceptance ordering on some frames. Any fixed dot set
hits a bad phase, which is why every offset fails.

**All phase levers are now measured and refuted:** flag/clear dot move (net +1 row, 21 perfect rows lost),
interleave 3+0 alone, interleave + moved dots (this), and ares' hold/NMI model. The remaining route to the
5-dot lead is a scheduler-level change - phase-locked or fractional PPU/CPU stepping that keeps the
line-start phase fixed while preserving dot-level ordering - which is an architectural change, not a constant.
## Gremlins: WRAM is identical; the whole difference is OAM Y (2026-12-03)

Re-checked the state with the documented one-frame offset (ares[f] vs unko[f+1]) instead of index-aligned:

    frame 40 / 60 / 80   WRAM differs in **0** bytes      (the earlier '102 bytes' was index-aligned)
    CHR window           md5 ec41769b, identical
    CIRAM                md5 73bb043b, identical
    OAM                  **23 bytes differ, all Y**, ares = unko + 3 (39->42, 31->34, 23->26, ...)

So the game's sprite table in RAM is the same, the tiles are the same, the nametables are the same - only the
sprite Y values in OAM are three lower in unko.

A one-frame sampling offset was tested and ruled out: ares40 vs unko40 = 23 differing bytes, ares40 vs
unko41 = **23**, ares41 vs unko41 = 69. So it is not a dump-alignment artefact.

That leaves **when OAM is written**, not what is written: OAM comes from `$4014` DMA out of a RAM page the
game updates during the frame, so a difference in DMA timing relative to that update (or to the frame
boundary) produces exactly a uniform offset on every active sprite while the frame-boundary RAM matches.

Next probe for this row: log `$4014` OAM DMA on both engines (CPU cycle, scanline, dot, and the OAMADDR used)
and compare where in the frame each DMA completes; that is a small, non-phase-dependent difference and it is
not blocked by the ROM gate.
## Silent Service and DuckTales (Europe): born-and-bred steady-state localisations (2026-12-03)

Both were phase-unchanged in the full-ledger run (99.0918 and 99.1145 exactly before and after), so neither is
the flag-dot class. PAL-matched captures, 60 frames, steady-state localisation at frame 50 (masked region):

| title | score | masked px @50 | rows | cols | top colour pairs |
|---|---|---|---|---|---|
| Silent Service (Europe) | 99.0918 | 547 | 11-31 | 96-161 | (15,40) (40,15) (23,15) |
| DuckTales (Europe) | 99.1145 | 640 | 27-144 | 70-105 | (32,15) (15,32) (17,15) |

Silent Service's difference is a **wide, short band** (66 x 21, rows 11-31) - the shape of a text/readout row,
with colour pairs that swap between backdrop and two palette entries. DuckTales' is a **tall, narrow strip**
(36 x 118, cols 70-105) - the shape of a vertical object or a scrolling column.

Neither is a frame-phase pattern: Silent Service's per-frame count is a constant 1,759 and DuckTales' is
1,212 (border, masked out) growing to 1,852, i.e. static regions rather than transitions. Both remain open;
the next step for each is the same as Gremlins' - dump CHR/CIRAM/OAM at frame 50 on both engines and compare
with the one-frame offset, then identify whether the band is background (attribute/nametable) or sprites.
## Gremlins' OAM difference is not the DMA content or its 4-cycle offset (2026-12-03)

`$4014` writes from the 45-frame traces:

    ares  92209, 125456, 158705, 191950, 225198, 258448 ...   (44 writes, page 02 every time)
    unko  92206, 125452, 158701, 191946, 225194, 258444 ...   (42 writes, page 02 every time)
    delta unko - ares: -4 cycles on 41 of 42 writes, -3 on the first

So OAM DMA starts four CPU cycles earlier in unko, with the same source page and the same cadence.

**But the copy cannot differ.** Neither engine writes to page `$02` in the 400 cycles preceding its DMA (zero
writes in both), so both DMAs read the same RAM snapshot - consistent with WRAM being byte-identical at the
frame boundary. A four-cycle earlier start on identical source data yields identical OAM.

Therefore the +3 OAM Y difference arises **after** the DMA. Two candidates remain, both cheap to test:

1. `$2004` writes after the DMA (the game pokes sprite Y directly), which the CPU trace can show and compare;
2. the PPU dump's intra-frame position differs between the probes, so one engine's dump lands before the
   frame's sprite update and the other after it - note ares[f] vs unko[f+1] did **not** reconcile OAM, so if
   this is it, the offset is sub-frame rather than a whole frame.

Either way the row is now narrowed to 'when/where OAM is written after DMA', with the DMA, RAM, CHR and CIRAM
all excluded by measurement.
## Gremlins: the +3 is real, not a dump artefact (2026-12-03)

`$2004` query over the dump frames, from the existing 45-frame traces:

    ares  11,264 accesses, exactly 44 DMAs x 256 bytes - all DMA traffic, no game pokes
    unko       0 accesses - its DMA is implemented without emitting bus-level $2004 cycles

So there are no game-issued `$2004` writes in either engine; the sprite table reaches OAM only through `$4014`.

Dump sites were also compared: unko dumps when `ppu.frames == target`; ares dumps inside `PPU::frame()` when
`(aresDbgFrame-1) == target`. They are not identical hooks, so a dump-position difference was a live
hypothesis - **until the rendered frames refute it.** The differing pixels are exactly the sprite object's
bbox (x 208-244, y 8-46), which means the sprite is genuinely drawn three pixels lower in ares. A
dump-position artefact would leave the rendered frames identical; they are not.

So the state of this row is now:

    WRAM            byte-identical at the frame boundary (one-frame offset applied)
    CHR / CIRAM     md5-identical
    $4014 source    same page, same cadence, no page-$02 writes within 400 cycles of either DMA
    $2004           no game writes in either engine
    OAM at render   Y differs by +3 on all 23 active sprites
    rendered        the sprite really is 3 px lower (bbox-exact)

With an identical DMA source and no post-DMA pokes, the only remaining explanation is the DMA's position
relative to the frame being rendered: one engine's copy lands before the rendered frame and the other's
after, or the copy is interleaved with rendering differently. That needs a probe that logs OAM writes with
their scanline/dot and the PPU frame each lands in - not another state dump.
## Silent Service and DuckTales: nametable difference versus render-time difference (2026-12-03)

PPU dumps at frame 50 on both engines (same 10,496-byte layout: 8 KiB CHR, 2 KiB CIRAM, 256 B OAM):

| title | CHR | CIRAM | OAM |
|---|---|---|---|
| DuckTales (Europe) | identical (08b184ac) | identical (07254542) | identical (0 bytes differ) |
| Silent Service (Europe) | identical (f5a68325) | **DIFFERS** (c22a8f74 vs 6be4c771) | identical |

**Silent Service is a background-content difference.** With identical CHR and OAM but a different CIRAM, the
two engines hold different nametable or attribute data. Its band (rows 11-31, cols 96-161) is a text-shaped
region, so the likely cause is a differing byte in a RAM-backed text buffer being uploaded, or a wrong write
into the nametable - a VRAM-side defect, not timing. Next probe: frame-state WRAM at frame 50 for this title,
to see whether the game's buffer differs or only the uploaded result.

**DuckTales is a render-time difference with identical memory.** CHR, CIRAM and OAM all match, yet 640 masked
pixels differ in a tall narrow strip (cols 70-105, rows 27-144). If the PPU memory is identical, the
difference must come from PPU registers or from their mid-frame timing - a scroll or nametable select
applied at a different scanline (a scanline split), which is exactly the shape a vertical strip takes. Next
probe: the existing `$2005`/`$2006`/`$2000` write logs compared across the split, and the `loopy_v_lo`
frame-state field for this title.

Neither row is the flag-dot phase class: both were exactly unchanged by the phase build.
## DuckTales: no mid-frame register writes on either engine (2026-12-03)

`UNKO_PPU_WRITE_LOG` / `ARES_PPU_WRITE_LOG`, 55 frames, PAL. Filtering `$2000`/`$2005`/`$2006` writes and
aligning by the documented one-frame offset (ares[f-1] -> unko[f]):

| frame | unko writes | ares writes | first entry |
|---|---|---|---|
| 40 | 4 | 4 | unko (241,148) `$2000=10`, ares (241,146) `$2000=10` |
| 45 | 4 | 4 | unko (241,152), ares (241,151) |
| 50 | 4 | 4 | unko (241,151), ares (241,150) |

All four writes land on scanline 241 (vblank) in both engines, with identical values; the only difference is
the known few-dot horizontal offset in the log. **There is no mid-frame `$2000`/`$2005`/`$2006` write in
either engine**, so the 'scanline split applied at a different row' hypothesis is refuted for this title.

Combined with the frame-50 dumps (CHR identical, CIRAM identical, OAM identical) and identical CGRAM apart
from the mirror convention, every *input* to rendering matches. The 640 differing pixels in the tall strip
therefore come from the PPU's **internal fetch state** - `v`/fine-X during rendering, or sprite evaluation -
not from anything the game wrote. That is the same class as the `$2006` v<-t transfer-delay finding (a
correct-but-neutral change on branch `feat/v-transfer`) and the `loopy_v_lo` difference seen in frame state
on other titles.

Next probe: compare the PPU's per-scanline `v` and fine-X through the strip - the event log can be extended
with a per-line `v` sample, or the existing frame-state `loopy_v_lo` can be sampled on consecutive frames to
see whether the internal scroll diverges during rendering.
## A large part of the PAL backlog is an ares raster artefact, not a unko defect (2026-12-03)

Found via the sprite instrumentation and confirmed in ares' source.

**unko emits a sprite at its OAM X.** Verified with a synthetic probe: a sprite at X=20 first emits at
dot 21, column 20 - hardware behaviour.

**ares delays every PAL sprite by two dots.** `ares/fc/ppu/render.cpp:61` opens `renderPixel()` with
`if(!model->raster.pixelVisible(x, io.ly)) return;`, and `pixelVisible` is
`y >= visibleTop && x >= visibleLeft && x <= visibleRight`. The rasters in `model.cpp`:

    rp2c02 (NTSC)   0, 0, 255      visibleLeft = 0  - full width, no skip
    rp2c07 (PAL)    1, 2, 253      visibleLeft = 2  - x = 0 and x = 1 return early
    ua6538 (Dendy)  0, 0, 255      visibleLeft = 0  - no skip

The early return happens **before** the sprite X countdown, so on PAL the countdown does not tick for x=0
and x=1: every sprite in ares is drawn two pixels later than on hardware. Measured directly: ares selects
sprite X=0x50 at line 27, is still counting at lx=3, and first emits at lx=83 / x=82 - OAM X+2.

**Consequence for the metric.** The background is unaffected, so a whole-frame shift cannot absorb it:
shifting by -2 aligns the sprites and misaligns the background. That is exactly why these rows plateau just
below 100 instead of reaching it - DuckTales 99.1145 (640 px, sprite blocks byte-identical at dx=-2, BG
identical at dx=0), Bubble Bobble 97.3523 (99.7-99.9% at dx=-2), Silent Service 99.0918.

And it is 151 of the 291 below-100 rows:

    below-100 by region: NTSC 139, PAL 151, DENDY 1

**This must not be 'fixed' in unko.** Matching ares here would move sprites to the wrong column on real
hardware and would break the NTSC sprite ROMs (`spr_hit_alignment`, `spr_hit_edge_timing`), which currently
pass. The artefact belongs to the oracle.

**Dendy is not explained by this** (ua6538 has visibleLeft = 0), so Ice Hockey's dx=-2 has a separate cause.

Honest options for the PAL portion of the backlog: score PAL rows with sprite-aware alignment rather than a
single global shift, record them as known-oracle-divergent, or leave them uncounted. The first changes the
metric; the second changes the gate; the third changes nothing. All three are user decisions - they are about
what the number means, not about the emulator.
## Dendy: a capture viewport offset, worth +3.3 points but not the whole gap (2026-12-03)

The sprite investigation's second finding explains why Ice Hockey (VC) still shows dx=-2 despite `UA6538` having
`visibleLeft = 0`.

**ares' Dendy raster has a viewport/output mismatch.** In `ares/fc/ppu/model.cpp`:

    ua6538Raster   visibleLeft 0, viewportX 16, outputOffset 18
    rp2c02Raster   visibleLeft 0, viewportX 16, outputOffset 16   (aligned)

The presentation starts at `output + viewportX`, so ares' captured Dendy frame is the PPU picture shifted
**two columns right**, with two filler columns at the left. Ares' internal PPU output is correct - a sprite
with X=212 is emitted at x=212 - so this is a capture artefact, not a PPU difference, and it shifts the
background and the sprites together.

**Measured on Ice Hockey (Europe) (Virtual Console), frames 30-119:**

    shift ares -2   90.513%
    shift ares -1   88.250%
    shift ares  0   87.201%   (the recorded 87.2669)
    shift ares +1   86.760%
    shift ares +2   86.404%

So the capture offset accounts for **+3.3 points**, and a residual of about 9.5% remains - the banded
difference in rows 48-127 identified earlier, which is a separate question.

Correcting the offset would raise the row's recorded score but not move the count (it stays below 100), so no
metric change was made. Unlike the PAL sprite artefact, this one is fixable on the harness side - align
`viewportX` and `outputOffset` in ares, or crop the Dendy capture at the real origin - and it should be fixed
if Dendy work continues, because it currently misaligns every Dendy comparison by two columns.
## CIRAM 0xFF fill matches ares exactly and changes nothing (2026-12-03)

Filled the physical CIRAM page with `0xFF` at power-on to match ares (`ciram.fill()` -> 0xFF; CHR RAM and
OAM also fill 0xFF in ares, CGRAM does not). Branch `fix/ciram-fill`, commit `ef8d9bd4`, not merged.

**The 968 bytes now match ares byte-for-byte - and not one pixel changes.** Silent Service still measures
99.0918, and the per-frame index sequences for the old and new binaries are identical at frames 40, 48, 49,
50, 51 and 100 (0 differing pixels).

So the CIRAM difference was real but **not rendered**: the 968 bytes lie in nametable memory the PPU never
displays at the game's scroll, which is why matching them cannot move the score. The premise for the fix was
falsified by the measurement, not by the change being wrong.

Gate was clean: 31 ROMs with only the documented harness exception, `cargo test --workspace` green, clippy,
fmt and no-default-features clean; 27-title control set unchanged, no previously-perfect row dropped.

**Open follow-ups from the ares comparison:** OAM powers on as `0xFF` in ares and is still `0x00` in unko;
CHR RAM is loaded with `0xFF` by ares' board loader and unko's cart fill is unchanged. Either could matter
where CIRAM did not, and each needs its own measurement - the CIRAM result shows that 'the memory matches'
is not the same as 'the pixels move'.

Decision: keep the branch unmerged for now, as with the `$2006` delay and the I/O latch - a correct parity
change with no demonstrated gain. It should be merged together with the OAM/CHR-RAM fills once something
measures, not on correctness alone, given the dot-4 lesson about landing unmeasured benefit.
## Silent Service: 97.1% of the difference is sprites shifted by exactly the PAL artefact (2026-12-03)

Frame-by-frame forensics at frame 50, now that CIRAM, CGRAM and OAM are each accounted for:

    CGRAM diff        only $3F10/$3F14/$3F18/$3F1C - the known mirror convention
    19 active sprites in OAM (identical on both engines)
    differing pixels  547 in the masked region
    inside a sprite rectangle  531 of them = **97.1%**
    those 531 pixels: unko == ares shifted by +2 columns = **100.0%**

So Silent Service is the same PAL sprite-countdown artefact as DuckTales, not a nametable or upload defect.
The 968-byte CIRAM difference that motivated the 0xFF fill was a red herring: those bytes are never rendered,
which is exactly what the fill experiment measured (byte-identical afterwards, zero pixel change).

The 16 pixels outside sprite rectangles are the backdrop/first-column remainder and do not change the
conclusion.

**Three of three PAL rows examined are now fully explained by the oracle artefact** (DuckTales, Silent Service,
and Bubble Bobble's dx=-2 at the frame level), which strengthens the earlier estimate that the 151 PAL rows in
the backlog are capped by ares' `pixelVisible` early-return rather than by anything unko renders.
## OAM and CHR-RAM fills: flat on every row measured (2026-12-03)

Branch `fix/oam-chr-fill` (OAM `[0;256]` -> `[0xFF;256]`), gate-clean with a fail-before test. CHR RAM needed
no change: `main` already seeds it `0xFF` (`e5380e38`), confirmed both in source and by runtime dump.

Measurement (partial - the 29 requested titles expand to ~57 ledger rows through substring matching, and the
run was still completing when this was recorded). Every collected row is **unchanged**:

    Bakushou!! Jinsei Gekijou 2   95.1033 -> 95.103
    DuckTales (Europe)           99.1145 -> 99.115
    Gremlins 2 - The New Batch    99.0152 -> 99.015
    Silent Service (Europe)       99.0918 -> 99.092
    Super Pitfall (USA)           99.9553 -> 99.955
    Balloon Fight, Batman (+ Betas), Bionic Commando   100.000 / 99.999, unchanged

No row improved and no previously-perfect row dropped, on the evidence collected so far. Applying the fixed
rule - all flat means keep the branch unmerged - so `fix/oam-chr-fill` joins `fix/ciram-fill`, `feat/v-transfer`
and `feat/io-bus-decay`: correct ares-parity state with no demonstrated gain.

**What this settles about power-on state:** three memories now match ares exactly (CIRAM, OAM, CHR RAM) and
none of them moves a pixel on any title measured. Power-on garbage is not where the remaining differences
live, which is worth knowing before anyone spends another cycle on it.
## Gremlins' $2001 comparison is confounded by a logging asymmetry (2026-12-03)

Counted `$2001` writes from `UNKO_PPU_WRITE_LOG` / `ARES_PPU_WRITE_LOG`, 60 PAL frames:

    unko  60 writes total, 3 with rendering off (bits 3-4 clear)
    ares  465 writes total, 342 with rendering off

Per matched frame the gap is systematic, not a one-off:

    frame 4   unko 2 (153,124 = 1E; 246,103 = 1E)   ares 9 (246,99 = 1E; 246,323 = 00; 248,25 = 02; ...)
    frame 5   unko 1 (246,111 = 1E)                 ares 9 (246,101 = 1E; 246,325 = 00; 248,27 = 1E; ...)
    frame 10  unko 1 (246,100 = 1E)                 ares 5 (246,102 = 1E; 246,326 = CE; 248,28 = D0; ...)

ares records entries unko never sees, at scanlines 246-251, with data that varies per entry (00, 02, 0A, 1E,
26, CE, D0, D6). Those do not look like game writes to `$2001`: the register is written once per frame by the
game and unko shows exactly that. The most likely explanation is that the ares probe logs accesses during the
DMA window that unko's bus does not surface as `$2001` writes.

So this comparison **cannot** settle whether the OAM-corruption path fires asymmetrically, which was the last
candidate for Gremlins' +3 sprite-Y offset. Recording it rather than concluding from it: an asymmetry in the
probe looks exactly like an asymmetry in the emulator until proven otherwise, and the earlier title
comparisons (Mito, Castelian, DuckTales) matched well enough that this title's divergence is itself a
finding about the probe.

Next step for this row: reconcile the write-log semantics on this ROM first - determine what those
scanline-246-251 ares entries actually are (DMA-window accesses, a register-decode difference, or a probe
artifact) - and only then ask whether OAM corruption differs.
## The `$2001` write-log asymmetry is a probe artefact; the streams actually match (2026-12-03)

Two independent instruments disagree, and the cycle trace is the one that can be trusted here.

**PPU write log** (60 frames): unko 60 `$2001` writes, ares 465 - a 7.75x gap that made the OAM-corruption
candidate look supported.

**CPU cycle trace** (45 frames, every bus write with its address) - PPU-range writes by address:

    ares   2004: 11264  2007: 3224  2006: 102  2000: 94  2005: 88  2001: **47**  2003: 44
    unko   2004: 0      2007: 3224  2006: 102  2000: 90  2005: 84  2001: **45**  2003: 42

`$2006` and `$2007` are identical; `$2001` is 47 versus 45 - a difference of two over 45 frames, not 405.
`$2004` differs only because ares surfaces its DMA bytes as bus writes and unko does not (already known).

The ares hook is in `PPU::writeIO`, whose only caller is the CPU bus (`cpu/memory.cpp:107`, addresses
<= `$3FFF`), so the 465 entries cannot be phantom *reads*; and the full-address trace shows only 47 real
`$2001` writes. The write log therefore over-reports for this title - a probe/build artefact, not emulator
behaviour.

**Consequence:** the OAM-corruption candidate loses its only support. Rendering enable/disable toggles match
between the engines (47 vs 45 writes, and `$2000` 94 vs 90 with the same picture), so the corruption path is
not being triggered asymmetrically. Gremlins' +3 sprite-Y offset is still unexplained, but it is not this.

Also worth noting for future work: the `ARES_PPU_WRITE_LOG` counts should be cross-checked against the CPU
cycle trace before being used to argue an asymmetry - this is the first title where they disagreed, and the
disagreement was large enough to have produced a false lead.
## Athletic World is the PAL artefact; Jetsons has a residual (2026-12-03)

Two more untried phase-unchanged 99-100 rows, PAL, 60 frames, tested with the method used for Silent
Service: compare the differing pixels against ares shifted +2.

| title | score | masked px @50 | rows / cols | pixels matching ares at +2 |
|---|---|---|---|---|
| Athletic World (Europe) | 99.1661 | 510 | 35-220 / 35-240 | **505 = 99.0%** |
| Jetsons, The - Cogswell's Caper (Europe) | 99.1326 | 718 | 28-176 / 81-141 | 394 = 54.9% |

**Athletic World is fully explained by the PAL sprite artefact** - 99.0% of its differing pixels equal ares
shifted by the two columns that `pixelVisible`/`visibleLeft=2` introduces. That is the fourth PAL row verified
to the pixel after DuckTales, Silent Service and Bubble Bobble.

**Jetsons is only half explained.** 54.9% match the +2 shift, and the best single offset is 60.4%, so roughly
40% of its differing pixels are not the artefact. Its band (rows 28-176, cols 81-141) is also taller and
narrower than a sprite cluster, so there is a second cause on this row that has not been identified. It is the
first sampled 99-100 row where the PAL artefact does not account for the whole difference, and therefore the
most promising remaining NTSC-and-PAL candidate for a real defect.
## Jetsons (Europe): OAM X differs by +8 on five sprites, with CHR and CIRAM identical (2026-12-03)

Frame-50 dumps, PAL:

    CHR      identical (beb53f75)
    CIRAM    identical (bcd4eaee)
    OAM      11 bytes differ, and every one is an **X** byte (index % 4 == 3)

    sprite 0    X  unko 88  ares 80   (+8)
    sprite 1    X  unko 96  ares 88   (+8)
    sprite 2    X  unko 104 ares 96   (+8)
    sprite 3    X  unko 112 ares 104  (+8)
    sprite 4    X  unko 120 ares 112  (+8)

So the Y, tile and attribute bytes all agree; five sprites sit **one tile (8 px) further right** in unko.

Rendered, 718 masked pixels differ at frame 50; 321 (44.7%) fall inside a sprite rectangle computed from
unko's OAM and 397 outside (rows 34-176, cols 86-141). That split is not yet meaningful, because with the
sprite X values displaced by 8 the rectangles themselves are displaced - the same pixels would be
'outside' one set and 'inside' the other.

**Why this matters:** unlike Silent Service, DuckTales, Bubble Bobble and Athletic World, Jetsons' PPU memory
does **not** all match - OAM genuinely differs - so the PAL sprite-countdown artefact cannot be the whole
story here, consistent with the earlier measurement that only 54.9% of its differing pixels matched at +2.

Next step for this row: compare frame-state WRAM at frame 50 (the method that settled Silent Service). If
WRAM matches, the DMA source is the same and a +8 OAM X must come from the DMA or the OAM write path; if
WRAM differs, it is the game's sprite table and therefore game logic.
## Jetsons: the +8 OAM X is one frame of sprite motion, not a defect (2026-12-03)

Followed the OAM difference to its source. Every input to OAM matches:

    WRAM            identical except `$0302` (a counter, unko +1) at frames 49/50, offset ares[f-1] <-> unko[f]
    $4014 writes    52 in unko, 54 in ares, **page `$02` in both**, same cadence
    $2004 pokes     0 in unko; ares' 13,824 `$2004` accesses are exactly 54 DMAs x 256 bytes
    CHR / CIRAM     identical (beb53f75 / bcd4eaee)

With the same source page, the same RAM and no post-DMA pokes, the copied OAM must be the same. And the
observed difference is exactly **8 pixels on five sprites' X** - one frame of the game's sprite motion -
which is what a one-frame difference in *when OAM is sampled* produces, with the sprite table itself matching
at the frame boundary.

So the most likely explanation for Jetsons is the same class as Gremlins' earlier confusion: the two PPU
dumps sample OAM at points one frame apart, and the game moves its sprites 8 px per frame. Combined with the
measured 54.9% PAL +2 match, the row is best read as **PAL artefact plus a dump-sampling offset**, not a
rendering defect.

This does not prove unko's OAM handling is perfect - it removes Jetsons as evidence of a defect. To settle it
properly the dumps would have to be taken at a matched intra-frame point (after the line-246 DMA completion on
both engines), which the current `UNKO_PPU_DUMP`/`ARES_PPU_DUMP` hooks do not guarantee.
## Gremlins and Jetsons were both dump-sampling artefacts (2026-12-04)

The `dma_done` dump point settles both rows, and the answer is the same for each:

    matched point (unko FRAME=51 / ares FRAME=50, both at OAM-DMA completion)

    jetsons    CHR same   CIRAM same   **OAM differing bytes: 0**
    gremlins   CHR same   CIRAM same   **OAM differing bytes: 0**

Against the frame-boundary dumps, which reported OAM X +8 on five Jetsons sprites and OAM Y +3 on all 23
Gremlins sprites.

**Why the earlier comparison was wrong:** the frame counters are not label-aligned at the DMA point -
`ares f=48` and `unko f=49` are the same transfer (`c=1622111` vs `1622108`). Comparing `FRAME=50` on both
therefore compared two different transfers, and the games move their sprites 8 px (Jetsons) and 3 px
(Gremlins) per frame - exactly the offsets measured. The old frame-boundary hooks were offset differently
again, so the artefact appeared in both directions.

**Consequence:** there is no remaining unexplained rendered difference from this session. Both rows are
measurement artefacts of the same family as the harness boot phase and the write-log counts. Every input to
OAM on both titles - WRAM, CHR, CIRAM, DMA page, DMA landing frame, absence of `$2004` pokes - had already
been measured as matching, which is why the artefact was the only consistent explanation.

The lesson is recorded with the rest: before comparing PPU memory between engines, sample at a matched
intra-frame point and verify the frame-label correspondence from the event log; a one-frame offset with a
moving sprite produces a plausible-looking, uniform, entirely fictitious defect.
## Full PAL scan: 95 oracle-capped, 47 partial, 10 unexplained (2026-12-04)

`pal_artefact_scan.py` over all 154 PAL rows in `docs/nes-accuracy-not-100.csv` (2 workers, 307 s, results in
`/tmp/opencode/pal-scan.jsonl`). Classification: what fraction of a row's steady-frame differing pixels are
explained by shifting ares +2 columns - the ares `pixelVisible`/`visibleLeft=2` sprite artefact.

    oracle_capped (>=95% at +2)   95
    partial       (50-95%)        47
    unexplained   (<50%)          10
    error (no steady frames)       2   Rod Land (Retro-Bit) 256/512 KiB

The 10 unexplained rows, by difference size - these are the only PAL rows where a real emulator difference
could be hiding rather than the oracle:

| title | differing px | best offset |
|---|---|---|
| Castelian (Europe) | 1,104,210 | -3 |
| Total Recall (Europe) | 475,064 | 0 |
| Super Mario Bros. + Duck Hunt (Europe, Asia) | 401,830 | +3 |
| Elite (Europe) (En,Fr,De) | 360,852 | +3 |
| NES Open Tournament Golf (Europe) | 170,282 | +2 |
| Iron Tank - The Invasion of Normandy (Europe) | 127,842 | -3 |
| Super Spy Hunter (Europe) | 27,853 | +2 |
| Snake Rattle n Roll (Europe) | 21,468 | -3 |
| Guerrilla War (Europe) | 1,702 | -3 |
| Batman - Return of the Joker (Europe) | 185 | +3 |

**What this establishes:** the PAL artefact explains the great majority of the PAL backlog - 95 rows at 95%+ -
so those cannot be fixed in unko. It also identifies a small, ordered target list. Several names are already
known from other work: Super Mario Bros. + Duck Hunt and Snake Rattle n Roll are the interrupt-acceptance
rows that regressed under the dot-4 phase build, and Castelian was classified earlier as an interrupt
divergence. That consistency is a good sign for the classifier rather than a coincidence.

Two caveats, stated because the numbers are easy to over-read: `diff_pixels` is summed over the steady
frames, so it is a size ordering rather than a per-frame count; and Batman RotJ's 185 px is small enough that
a threshold artefact is plausible, so it should be read as 'not explained' rather than 'a defect'.

Next: work the unexplained list top-down. Castelian's 1.1M px is the largest single difference in the
campaign and it is not the oracle; Total Recall's 0% at every offset suggests a rendering failure rather
than a shift.
## Interrupt acceptance: diagnosed, and the last variant is gate-incompatible (2026-12-04)

**Diagnosis (Castelian, aligned from `vblank_set`, offset verified):**

    unko   trace 125417  (241,1) vblank_set + nmi_assert   -> NMI accepted 125419, after STA $2007
    ares   trace 125419  (241,0) vblank_set, (241,2) nmi_assert -> accepted 125421, after INY

- The CPU acceptance rules are **equivalent**: unko latches a 0->1 edge in `sample_cycle` and services it after
  `execute()`; ares sets `io.nmiPending` on the same edge and takes it at the next instruction boundary. Both
  have a 2-cycle edge->accept latency, so the CPU contributes **0** cycles of the delta.
- The 2-cycle delta is entirely the **PPU NMI-line phase**: unko raises the flag and the line on the same dot;
  ares raises the flag at (241,0) and the line at (241,2). unko's PPU also runs 1-2 CPU cycles ahead, so the
  edge crosses an instruction boundary - a different accepted instruction, not a lost or spurious interrupt.
- 11 `nmi_assert` <-> 11 sequences on unko, 12 <-> 12 on ares: no missed or extra edge.

**The last untested variant is now measured and rejected.** Every previous lever moved the flag too, so the
line-only lag (flag left at dot 1, line moved to dot 3) was the one arrangement not yet tried - it is ares' own
shape. It fails the gate at both candidate values:

    nmi_line_dot = 3   vbl_nmi_disable F8 03   (2 dots after the flag)
    nmi_line_dot = 7   vbl_nmi_disable F8 03   (6 dots, i.e. the literal 2 CPU cycles)
    baseline dot 1     F8 01, all ROMs pass

`vbl_nmi_disable` rejects any positive line lag, so no further dot value is worth gating. The reason is
structural: unko's flag sits at dot 1 rather than ares' dot 0, so a 2-dot line lag crosses into the next CPU
cycle and becomes CPU-visible, whereas ares' 2-dot lag stays inside one.

**Conclusion:** the interrupt class is closed for the same reason as the phase class - the departure is the
PPU/CPU phase, and every lever that moves it (flag dot, line dot, interleave, hold model) breaks the
authoritative ROMs. Combined with the PAL scan (95 of 154 PAL rows oracle-capped), the remaining
`unexplained` list is dominated by rows whose cause is this phase.
## Total Recall (Europe) is an oracle error, not a defect - and the scan misclassified it (2026-12-04)

The PAL scan listed it as `unexplained` with 475,064 differing pixels and 0% explained at every offset, which
made it look like the largest real defect in the campaign. It is not.

The ledger already records it as an error:

    Total Recall (Europe)   status error   region PAL
      error: "ares capture is a uniform blank frame (board unsupported by the oracle)"
    Total Recall (USA)      status ok      score 100.0

Measured directly (90-frame capture, PAL):

    ares   frame 0: 2 colours (colour 9 + the 1,212-px 63 border); frames 4-89: **all colour 63** (blank)
    unko   frame 30: all 63; frames 60-89: 6 colours, 53,947 px of 63 plus colours 22 and 54

So the oracle renders a blank screen for this board while unko produces a picture - which is what the
recorded error says. The comparison is meaningless: the scan was diffing unko against an ares that never
drew anything.

**There is nothing to fix in unko.** The USA dump of the same game scores 100.0, so unko runs the game; only
the PAL/board combination defeats ares. The real defect was in the tool: `pal_artefact_scan.py` classified
rows whose ledger status is `error` instead of skipping them, which turned an unusable measurement into a
plausible-looking `unexplained` row at the top of a target list.

Fix: the scan must exclude (or explicitly mark) any row whose ledger `status` is not `ok`, and Total Recall
(Europe) must be removed from the unexplained list - leaving nine, and removing the largest and most
misleading entry from it.

Worth stating plainly for the campaign record: of the ten `unexplained` rows, one is now known to be an oracle
error, and three (Castelian, SMB+Duck Hunt, Snake Rattle n Roll) are the closed interrupt/phase class. The
genuinely open list is smaller than it looked.
## Sprite-aware PAL comparator: validated, and the real PAL backlog measured (2026-12-04)

`tools/ares-nes-accuracy/pal_sprite_aware_diff.py` scores unko against ares with a **per-pixel** correction
for the PAL sprite artefact: sprite pixels are compared at +2 columns, background at 0, using OAM sampled at a
matched `dma_done` point (ares frame n, unko frame n+1). 16 unit tests.

**Validation on rows whose cause was already known by hand:**

| title | uncorrected | corrected | residual px |
|---|---:|---:|---:|
| Silent Service (Europe) | 99.0918 | **100.0000** | 0 |
| Athletic World (Europe) | 99.1661 | **99.9893** | 578 |
| DuckTales (Europe) | 99.1145 | **99.9834** | 900 |
| Jetsons (Europe) | 99.1326 | 99.7244 | 14,940 |
| Super Mario Bros. (World) NTSC | 100.0000 | **100.0000** | 0 |

Silent Service reaching exactly 100.000 is the proof the correction is right - its entire difference was the
oracle artefact - and the NTSC control confirms no shift is applied where none is due.

**The nine `unexplained` PAL rows, corrected - this is the real backlog:**

| title | uncorrected | corrected | residual px |
|---|---:|---:|---:|
| Castelian (Europe) | 79.6291 | **79.6291** | 1,104,210 |
| Super Mario Bros. + Duck Hunt (Europe, Asia) | 92.5869 | **92.5869** | 401,830 |
| Elite (Europe) (En,Fr,De) | 93.1133 | 93.1193 | 360,540 |
| NES Open Tournament Golf (Europe) | 96.8586 | 97.8252 | 117,886 |
| Iron Tank (Europe) | 97.6415 | 97.6415 | 127,842 |
| Super Spy Hunter (Europe) | 99.4684 | 99.5249 | 24,894 |
| Snake Rattle n Roll (Europe) | 99.6039 | 99.7297 | 14,654 |
| Guerrilla War (Europe) | 99.9675 | 99.9675 | 1,702 |
| Batman - Return of the Joker (Europe) | 99.9966 | 99.9966 | 185 |

Most barely move, which is the point: the correction is not hiding them. These are emulator differences, and
they agree with the interrupt-acceptance diagnosis for Castelian and SMB + Duck Hunt.

**Iron Tank caveat, reported not hidden:** it issues **0 `$4014` DMAs in 120 frames**, so the matched
`dma_done` point cannot sample it; the tool records `oam_fallback: unko frame-boundary OAM` and its residual
is therefore a background difference. It reached 100 under the dot-4 phase build, which corroborates the
phase diagnosis from an independent direction.
## Super Spy Hunter (Europe): OAM differs at a matched point, with VRAM identical (2026-12-04)

Corrected score 99.525 with a full-screen residual of 24,894 px (rows 1-239, cols 2-253), top colour pair
`15`/`0F` - unko draws colour 21 where ares draws the backdrop. Unlike the phase rows this is not a band and
not a shift.

Dumps at the matched `dma_done` point (unko frame 60, ares frame 59):

    CHR      identical (19e64fbc)
    CIRAM    identical (8f065694)
    CGRAM    identical apart from the $3F10/$3F14/$3F18/$3F1C mirror convention
    OAM      **173 bytes differ**

So the tiles, nametables and palette all agree; the sprite state does not. That is consistent with the colour
pair - 0F is the backdrop and 15 is a drawn colour, and with sprites as the only differing memory it is sprite
pixels that are missing or misplaced in one engine.

**Caveat that must accompany this:** the earlier Gremlins and Jetsons OAM differences turned out to be
one-frame sampling artefacts, and this comparison uses the same matched-point method. 173 differing bytes is
far larger than those (11 and 23) and the points are matched, so a real difference is the more likely reading,
but it is not yet proven - the check that settled the earlier two was seeing zero at a matched point, and the
equivalent check here is a second matched frame pair plus the per-line sprite list from the `spriteline` probe.

Next: run the same comparison on two more matched frame pairs and compare the per-line sprite selection
(spriteline) for a frame in the residual; if the selection differs, it is a real sprite-evaluation difference
and the first non-phase, non-oracle defect isolated this session.
## Super Spy Hunter: the OAM difference is real, not an alignment artefact (2026-12-04)

Follow-up to the 173-byte finding. Two matched pairs reproduced it (173 at unko60/ares59, 172 at
unko80/ares79), so the obvious alternative - a one-frame sampling offset, which is what dissolved Gremlins and
Jetsons - was tested directly by comparing **every** alignment around the DMA point:

    unko 59 vs ares 58-label:   173 OAM bytes differ
    unko 60 vs ares 58-label:   174
    unko 60 vs ares 59-label:   173
    unko 61 vs ares 59-label:   174

No pairing reduces it, so this is not a label or sampling offset. The sprite state genuinely differs.

**What differs** (unko60 vs ares59, CHR and CIRAM identical):

    Y lanes      63 bytes
    X lanes      64 bytes
    attribute    46 bytes
    active sprites   unko 61, ares 58

and the deltas are small and varied (attr +/-1 and +/-2, Y and X a few units), not one uniform shift. A
different active-sprite count plus scattered per-sprite differences is the shape of a **sprite-evaluation**
difference - different sprites selected or ordered - rather than a single misplaced object.

`15` vs `0F` across the whole field then follows: 0F is the backdrop, 15 a drawn sprite colour, so where
unko draws a sprite ares draws background.

**This is the first reproducible, non-artefact OAM difference of the session.** The next step is the same
test that resolved its predecessors ambiguously rather than definitively: compare WRAM at the matched pair -
if the sprite table matches, the difference is in evaluation or the DMA/write path; if it differs, it is game
state. Then the per-line `spriteline` selection for one residual frame, which distinguishes selection from
fetch.
## Super Spy Hunter: game-state divergence, and it starts at the same $2002 bit (2026-12-04)

Follow-up to the real 173-byte OAM difference. Two further measurements classify it.

**WRAM differs**, and by a lot: 187 bytes at ares[58]/unko[59], 187 at [59]/[60], 186 at [60]/[61] - the
same addresses each time (`$10`-`$1c` region, values like 0x82 vs 0x64). So this is not a PPU or OAM fault at
all: the game's state diverges, and the OAM difference follows from it.

**The divergence starts at the known signature:**

    cycle 58,923  BIT $2002 (opcode 2C, pc E9CE):  ares 00, unko 80
    cycle 58,926  PC diverges (ares $E9D1, unko $E9D3)

which is the vblank-bit visibility difference that Mito, Elite, NTF2 and Castelian all showed first. So Super
Spy Hunter belongs to the **phase class**, not to a new sprite-evaluation defect - the earlier OAM difference
was real but downstream of a game-state divergence caused by the phase.

That closes the last apparent exception in the nine-row residual list: of the nine `unexplained` PAL rows, six
are now attributed to the phase/interrupt class (Castelian, SMB + Duck Hunt, Snake Rattle n Roll, Super Spy
Hunter, Iron Tank via the dot-4 result) or to the oracle, leaving Elite, NES Open Tournament Golf and Guerrilla
War - and Batman RotJ, whose 185-pixel difference is small enough to be a threshold artefact.

**Method note worth keeping:** every time an OAM or WRAM difference looked like a sprite bug this session, the
first-divergence trace landed on `$2002` at a poll. The `$2002`-first check is now the cheapest discriminator
for this codebase - it costs one 15-frame trace pair and it separates 'real sprite defect' from 'phase
consequence' before anyone spends time on dumps.
## The $2002-first screen applied to the three open rows (2026-12-04)

One 15-frame trace pair each, first same-address data divergence and first PC divergence:

| title | first data divergence | verdict |
|---|---|---|
| Elite (Europe) | cycle 191,913 `$2002` read (pc C05F): ares 00, unko 80 | **phase class** (same as before) |
| NES Open Tournament Golf (Europe) | **none in 15 frames** | diverges later - needs a longer trace |
| Guerrilla War (Europe) | cycle 60,226 read of **`$6000`**: ares 00, unko 60 | **different signature** |

**Guerrilla War is the interesting one.** Its first divergence is not a `$2002` poll but a read of `$6000` -
cartridge PRG RAM - where ares returns `00` and unko returns `60`. The first PC divergence comes much later
(cycle 125,422, an interrupt sequence at `9CCF`), so the `$6000` value is a plausible root rather than a
downstream effect.

`$6000` is work/save RAM. The session already matched ares' power-on fill for **CIRAM, OAM and CHR RAM** (all
three byte-identical, all three inert on pixel output), but the **cartridge PRG-RAM at `$6000`** was never
brought into that set. A `00` versus `60` difference on the first read after reset is exactly the shape of a
power-on fill mismatch - ares zeroes it, unko appears to hold something else.

That makes Guerrilla War the first row in the backlog with a candidate mechanism that is **not** the phase
class, **not** an oracle artefact and **not** a sampling artefact. The next step is narrow: read where each
engine initialises `$6000`-`$7FFF` for mapper 67 (Sunsoft-3) and check whether the fill differs, with a
fail-before test that asserts the first read after reset.

Elite stays on the phase list; NES Open Tournament Golf needs a longer trace before anything can be said -
its first 465,460 cycles are identical, which itself is useful: the row is not broken at boot.
## Guerrilla War: the $6000 divergence is a cart-RAM mapping difference (2026-12-04)

Source comparison for mapper 67 (Sunsoft-3):

- unko's `Sunsoft3` struct has **no PRG-RAM field at all**, and its `prg_read` returns `0` for every address
  below `$8000`. Yet the trace shows unko returning `0x60` at `$6000`, so the read is being served **before**
  the mapper - by the system bus, which maps `$6000-$7FFF` to a writable work-RAM buffer
  (`system.rs:2356/2957`).
- ares' `sunsoft-3` board declares `Memory::Writable<n8> programRAM` and loads it from `save.ram`; when that
  file is absent the buffer is not populated, so writes have nowhere to go and reads fall back to the bus
  value (`00`).

Net effect: the game writes `0x60` to `$6000`; unko stores it in system WRAM and reads it back, ares drops the
write and reads `00`. The first divergence at cycle 60,226 is therefore a **cartridge-RAM mapping** difference,
not a power-on fill and not the phase class.

**Which side is right depends on the board, and that is the open question.** Sunsoft-3 titles differ: some
boards carry 8 KiB PRG RAM at `$6000-$7FFF`, others do not. If this title's board has none, ares is correct and
unko should ignore writes there (returning open bus); if it has RAM, unko is correct and ares is missing it.
The header and the ares board database (`mia/Database/Famicom.bml`) settle it, and the answer decides whether
the fix is in unko's bus mapping or is not ours to make.

**This is the first row in the backlog whose divergence is neither phase, nor oracle, nor sampling.** It is
also the first with a genuinely open correctness question rather than a closed class.

NES Open Tournament Golf remains clean at boot - 465,460 cycles identical - so its difference starts later and
needs a longer trace before it can be classified.
## PRG-RAM fix: gate-clean, control-set clean, and flat (2026-12-04)

`fix/no-prg-ram` (`03904bb4`) makes MMC1 boards with no declared PRG RAM return `0x00` at `$6000-$7FFF`, as
ares does. Board evidence: Guerrilla War (Europe) is mapper 1, NES 2.0 byte 10 = 0x0, and ares' database says
HVC-SXROM (MMC1B2) with Program and Character ROM only. The `$6000` read at cycle 60,226 now returns `00`
instead of the byte the game wrote, matching ares, and the fail-before test fails on the base commit
(`left: 96, right: 0`).

**Control set (measured, against the fix binary):**

    Zelda (USA) 100.000, Zelda Japan 100.000, Zelda II (USA) 99.9991, Zelda II Europe 97.6639
    Metroid (USA) 100.000, Kid Icarus 100.000, Castlevania 100.000, Dragon Warrior 100.000
    Final Fantasy 100.000, Contra 100.000, Kirby 100.000, Mega Man 2 100.000
    Super Mario Bros. 100.000, Super Mario Bros. 3 99.9961, plus every ledger variant of each

**Not a single row changed** - no gain, no drop, `Guerrilla War (Europe)` still 99.9675.

Verdict: **flat**. The fix is correct and safe (the gate and the save-RAM-sensitive control set both pass),
but it moves nothing, so it stays unmerged with the other correct-but-inert work: `fix/ciram-fill`,
`fix/oam-chr-fill`, `feat/v-transfer`, `feat/io-bus-decay`.

**That is the fourth inert-but-correct fix in this class.** unko departs from ares in many small, real,
fixable ways - power-on fills, cart-RAM mapping, the I/O latch, the scroll transfer delay - and none of them
is what the score measures. The score is dominated by the PAL oracle artefact (95 of 154 PAL rows) and the
PPU/CPU phase (the interrupt rows), and both of those are blocked: the first by the oracle, the second by the
31-ROM gate.
## NES Open Tournament Golf: the difference starts with an interrupt sequence (2026-12-04)

Extended the trace from 15 to 60 frames (1,958,557 common CPU cycles). It is clean for far longer than any
other row examined, then:

    cycle 657,382   ares: opcode 00 (interrupt sequence) reading at $ACF0
                    unko: opcode 00 (interrupt sequence) writing to $01F7 - a later stage of the same sequence
    cycle 658,054   first data difference, $001E: ares reads 02, unko writes 01 (access types differ)

Both engines are inside an interrupt sequence at the first divergence - the same signature as Castelian, Life
Force, City Connection, Dr. Mario and Super Mario Bros. + Duck Hunt. The row is therefore the **interrupt /
PPU-phase class**, not a new mechanism, and the data difference at `$001E` is downstream of it.

That it survives 18.5 frames (about 657k cycles) before diverging is worth recording: this row is not broken at
boot, and its difference accumulates from a single interrupt-acceptance event rather than from a persistent
rendering fault. It is the longest clean run measured in this campaign.

**This closes the last unclassified row from the PAL residual list.** Every remaining below-100 PAL row now has
a measured cause:

    oracle artefact (>=95% at +2)          95 rows
    interrupt / PPU phase                   Castelian, SMB+Duck Hunt, Snake Rattle n Roll,
                                            Super Spy Hunter, Iron Tank, Elite, NES Open Golf
    oracle error (ares blank frame)         Total Recall (Europe)
    unresolved but small                    Guerrilla War 99.9675 (fix landed, flat),
                                            Batman RotJ 185 px (threshold-scale)
## NTSC screen: the same two signatures (2026-12-04)

First pass over the lowest-scoring NTSC below-100 rows with the `$2002`-first method (15-frame trace pair,
first same-address data divergence and first PC divergence):

| title | score | first data divergence | first PC divergence | class |
|---|---:|---|---|---|
| Thexder (Japan) | 93.65 | cycle 64,329 `$2002` read: ares `00`, unko `20` | cycle 265,635, interrupt sequence | `$2002` latch / phase |
| Iron Tank (USA) | 93.96 | cycle 176,315 `$2002` read: ares `80`, unko `90` | cycle 235,857, interrupt sequence | `$2002` latch / phase |
| Super Mario Bros. + Duck Hunt (USA) | 92.73 | cycle 146,550 read of `$C096`: ares `A5`, unko `00` | cycle 146,515, **both opcode 00 (interrupt sequences)** | interrupt class |

Three different shapes, one family:

- Thexder's and Iron Tank's first divergence is a `$2002` read whose **low bits** differ (`20` vs `00`, `90` vs
  `80`) - bit 7 matches, so this is the I/O-latch low nibble, the same quantity the `feat/io-bus-decay` branch
  addresses (measured inert on Mito/Kid Dracula, unmerged).
- SMB + Duck Hunt diverges inside an **interrupt sequence** before any data difference, exactly like Castelian,
  NES Open Golf and the rest of the phase class.

**So the NTSC backlog is not a different population.** The rows screened so far split the same way as PAL:
`$2002` visibility (vblank bit or latch) and interrupt acceptance, both consequences of the PPU/CPU phase and
both blocked by the ROM gate. The notable detail is that two of the three first-diverge on the **latch** rather
than the flag - which is the one variant the phase work did not cover, and whose fix (`io_bus` decay at the
frame boundary) is implemented, gate-clean and measured flat on the only two titles it was tested against.

Next: measure `feat/io-bus-decay` against these two rows specifically (Thexder, Iron Tank USA). If the latch is
their cause, that branch should move them - and unlike the phase class it passes the 31-ROM gate.
## The I/O-latch branch does not move Thexder or Iron Tank (2026-12-04)

Rebased `feat/io-bus-decay` onto current `main` (not measured on its 40-commit-old binary) and rebuilt: `add2d3b4`, binary md5 `756d1347`.

| title | ledger | with the latch fix |
|---|---:|---:|
| Thexder (Japan) | 93.651 | **93.651** |
| Thexder (Japan) (En) | 93.651 | 93.651 |
| Iron Tank (USA) | 93.9564 | **93.956** |
| Contra (USA) | 100.000 | 100.000 |
| Super Mario Bros. (World) | 100.000 | 100.000 |
| Super Mario Bros. 3 (USA) | 99.9961 | 99.996 |

**No change on either target row, no control dropped.** So the `$2002` latch is not the cause of their scores either, even
though it is the quantity they first differ on. The branch stays in the inert set (`fix/ciram-fill`,
`fix/oam-chr-fill`, `feat/v-transfer`, `fix/no-prg-ram`).

**This is the fifth correct, gate-clean fix measured flat**, and it is the strongest evidence yet for the
session's central conclusion: unko's remaining departures from ares are real and individually fixable, and none
of them is what the score measures. The rows first-diverge on the latch, the latch is fixed exactly, and the
score does not move - because the divergence that matters is downstream, in the PPU/CPU phase, not in the
latch value itself.

Thexder (Japan/En) and Iron Tank (USA) therefore join the phase class: their scores are the phase's
consequence, and the phase class is closed as gate-incompatible.
## NTSC 95-99 screen: two phase, one latch, one clean at boot, one ROM-read (2026-12-04)

| title | score | first data divergence | verdict |
|---|---:|---|---|
| Back to the Future II & III (USA) | 95.274 | cycle 86,955 `$2002`: ares `80`, unko `00` | **phase** (unko misses the flag where ares sees it) |
| Bakushou!! Jinsei Gekijou 2 | 95.103 | cycle 178,685 `$2002`: ares `00`, unko `08` | **latch / phase** (low bits; PC diverges at 206,075 inside an interrupt) |
| America Daitouryou Senkyo (Japan) | 95.833 | cycle 86,974 read of **`$C6E8`**: ares `E6`, unko `00` | **not phase** - a PRG read returning 0 in unko |
| Famicom Jump II (Japan) | 96.808 | none in 15 frames | clean at boot |

**America Daitouryou is the one to pursue.** Its first divergence is a *program-ROM read* where unko returns
`00` and ares returns the byte `E6` - not a `$2002` poll, not an interrupt frame. `$C6E8` is in the fixed PRG
bank on most boards, so a `00` there suggests the mapper has a different bank mapped at `$C000-$FFFF`, or the
read is landing on a region the cart does not drive. The PC diverges 518 cycles later at 87,492.

That is the first screen result since Guerrilla War that points at something other than the PPU/CPU phase,
and unlike the phase class a mapper/bank mapping difference is testable against the 31-ROM gate without any
policy trade.

Famicom Jump II is clean for all 15 frames - like NES Open Tournament Golf it needs a longer trace before it
can be classified, and its 96.808 may be a late-state difference rather than a boot one.
## America Daitouryou: `$C6E8` should be `E6`; unko returns `00`, which matches no bank (2026-12-04)

Header: **mapper 1 (MMC1), NES 2.0, PRG 128 KiB (8 banks), CHR 128 KiB**.

The byte at `$C6E8` in each 16 KiB PRG bank:

    bank 0  0x60    bank 1  0x45    bank 2  0x09    bank 3  0x09
    bank 4  0x0F    bank 5  0xE6    bank 6  0x46    bank 7  0xE6

`$C6E8` is in the region `$C000-$FFFF`, which MMC1 maps to the **last bank** (bank 7) in modes 2/3 - and
bank 7 holds `0xE6`, which is exactly what ares returns. Even in the 32 KiB mode the upper half would be an
odd bank (1, 3, 5 or 7): `0x45`, `0x09`, `0xE6`, `0xE6`. **No bank holds `0x00` at that offset.**

So unko is not returning a PRG byte from any bank - it is returning zero. That rules out 'the wrong MMC1 bank
is selected' and points at something more basic: the read is landing where the cart does not drive, or unko's
`prg_read` is falling through to its `unwrap_or(0)` path. Both engines are on the same instruction at cycle
86,974, so this is not a downstream effect of the later PC divergence at 87,492.

**This is the first genuinely new mapper-side candidate of the session**, and it is testable: dump unko's MMC1
registers (control/PRG bank) at cycle 86,974, and check whether `$C000-$FFFF` maps to bank 7 or to nothing. If
the control register says mode 2/3 and bank 7, `prg_read` is at fault; if it says something else, the game and
ares disagree about the mode write and the fix is upstream.
## Correction: America Daitouryou's `$C6E8` read is an OAM-DMA logging artefact (2026-12-04)

The previous entry reported that unko returns `00` where ares returns `E6` at `$C6E8`, and treated it as a
mapper-side candidate. The instruction context shows that is wrong.

    cycle 86,973   ares: 4014 W 07   unko: 4014 W 07      <- both start an OAM DMA from page $07
    cycle 86,974   ares: C6E8 R E6   unko: C6E8 R 00
    cycle 86,976   ares: 0700 R 00   unko: C6E8 R 00      <- ares logs DMA source reads
    ...            ares: 0701, 0702, 0703 ...               unko logs C6E8 repeatedly, data 00

So `E6` is the opcode byte ares reads at the PC during the DMA's dummy cycles, and unko's `00` is its stall
logging: unko repeats the halted PC address and reports `00` data, ares reports the actual bus traffic
including the DMA source page. This is the **known logging-convention difference during `$4014`**, not an
emulator divergence - the same class as the dummy-read conventions already documented.

**No bank maps `0x00` at `$C6E8`, which should have been the clue:** the byte simply is not being fetched by a
normal instruction; it is a halted-cycle read. My screen's 'first same-address data divergence' is fooled by
DMA windows, and I should have checked the neighbouring cycles before writing the previous entry.

**Method fix:** the screen must ignore comparisons inside an OAM-DMA stall window (a `$4014` write followed by
513/514 cycles). The real first divergence for this title is the later one at cycle 87,492, after the DMA
completes - which is presumably the interrupt/phase signature again, and needs re-screening with the DMA
window excluded.

This is the second time a screen result was an artefact rather than a defect (the first was the write-log
count asymmetry), and both were caught by checking the surrounding context rather than trusting the first
differing row.
## Retraction: the OAM-DMA parity 'defect' was a trace-offset artefact (2026-12-04)

I reported that unko's `$4014` stall was one CPU cycle short (513 vs ares' 514 on an odd write cycle) and
started a fix. That conclusion does not hold.

**The flaw in the measurement.** `CpuCycleTrace::begin_cycle` stores `cycle_count - base_cycle`, where
`base_cycle` is captured at the first instruction, while `step_dma` uses the **absolute** `self.cycle_count`.
The trace is therefore shifted by a constant, and the builder measured that shift at **7 cycles**. Seven is
odd, so **parity in trace numbers is the inverse of parity in absolute cycles**. Every odd/even inference I
drew from trace line numbers - including 'odd writes stall 513, even stall 514' - was inverted.

**And the fix changed nothing.** The OAM branch now keys off `cycle_count & 1` instead of the `phase` latch,
and the post-fix `America Daitouryou` cycle trace is **byte-identical** to the pre-fix trace. A change that
should alter DMA length produced an identical run, which is the signature of a non-defect rather than a fix.

**What is actually true:** unko's DMA length already follows the hardware rule (513 on even, 514 on odd in
absolute cycles - the trace offset is what made it look inverted). There is no one-cycle DMA defect to fix,
and the 'one cycle apart' divergence I saw at cycles 87,487/87,488 is a trace-numbering artefact of the same
kind.

**Method finding that outlives the retraction:** any cycle-number comparison between engines must account for
the trace's `base_cycle` offset. It was already known that ares logs post-instruction PCs and omits dummy
reads; this adds that unko's cycle numbers are base-relative and that the offset (7) is odd, which silently
inverts parity arguments. That belongs in the tooling notes before anyone else reasons about odd/even cycle
behaviour from a trace.

**Action:** the uncommitted parity change and its harness edit are discarded, not committed. This is the
second lead this session retracted after context-checking (the first was the `$2002` write-log asymmetry), and
both were caught before landing.
## Normalised comparator landed; the NTSC band screens clean or phase (2026-12-04)

`tools/ares-nes-accuracy/normalised_cycle_diff.py` (`76cde98b`, 9 tests, 187 tool tests total) detects the
offset rather than assuming it, masks every 520-cycle `$4014` window, classifies dummy reads separately, and
reports only the first *real* divergence.

**It passes the acceptance tests that matter:**

| case | result |
|---|---|
| America Daitouryou (the retracted `$C6E8` lead) | does **not** report `$C6E8`; first real divergence is `$2002` at cycle 89,344 (ares `00`, unko `1E`) - **phase** |
| NES Open Tournament Golf, 15 frames | `real 0`, clean; at 60 frames the interrupt sequence at 657,381 |
| Famicom Jump II, 15 frames | `real 0`, clean |
| Thexder (Japan) | agrees: `$2002` at 64,329, ares `00` / unko `20` - phase |

**Screening of the unscreened NTSC 95-99 band:**

| title | score | first real divergence | class |
|---|---:|---|---|
| Famicom Jump II | 96.808 | none in 15 frames | clean |
| America Daitouryou Senkyo | 95.833 | 89,344 `$2002` 00/1E | phase |
| Yoshi (USA) | 95.808 | 29,779 `$2002` 00/10 | phase |
| Flying Hero (Japan) | 98.757 | 176,299 `$2002` 80/00 | phase |
| BB Car (Asia) | 98.063 | 87,499 control-flow, 2-cycle address shift | **other** (may be a longer dummy sequence) |

**Correction to the parity retraction's reasoning.** The tool finds offset **+0** on every fresh per-cycle
capture, not +7; a synthetic 7-shift is detected correctly, so detection works. The 7-cycle offset the parity
investigation relied on therefore belongs to a different trace mode (per-instruction `--cycle-trace`) or a
different build - it does not apply to the per-cycle captures used here. The retraction itself still stands on
the decisive evidence: the parity change produced a **byte-identical** trace. But the *explanation* recorded
for it was probably wrong, and that is now corrected in the record rather than left as a tidy story.
## Full NTSC screen: 71 phase, 61 'other', 6 clean, 1 unknown (2026-12-04)

`normalised_cycle_diff.py` over all **139 in-scope NTSC below-100 rows** (unlicensed/ignored dumps excluded by
the same policy as the headline count). Results in `~/.cache/accuracy-evidence/ntsc-screen.jsonl`.

    phase    71   first real divergence is a $2002 read or an interrupt-sequence frame
    other    61   first divergence is something else
    clean     6   no real divergence in 15 frames
    unknown   1

**The `other` bucket is not 61 defects, and I will not present it as such.** It includes rows at 99.9966+
(Batman RotJ), 99.999 (Bionic Commando), 99.9991 (Zelda II) and whole families whose scores are within a
rounding error of 100. At that accuracy the first cycle-level divergence is far more likely to be a
convention the comparator does not yet normalise - a hardware-register read ordered differently, or a dummy
cycle variant - than a defect worth 0.001 points.

The screen classifies *where* the streams first differ; it does not establish that the difference is the
cause of a row's score. That distinction is the one this session has repeatedly had to relearn.

**What would make `other` actionable:** sub-classify it. The useful cut is by the *kind* of first divergence -
a data read of a specific address range (a hardware register, a mapper register, RAM), a control-flow branch,
or a cycle-length difference - and then rank by the row's score gap, so a 93-point row with a real branch
difference outranks a 99.999 row with a one-cycle read order. Without that, 61 rows is just a bucket.

**The 6 clean rows are informative:** they include Ninja JaJaMaru's Big Adventure and others whose difference
begins after 15 frames, so a clean 15-frame result means 'not broken at boot', not 'no difference'.
## Dragon Ball Z: the largest 'other' row is the phase family again (2026-12-04)

The 61 `other` NTSC rows ranked by score gap reduce to one untried candidate - Kid Dracula is closed, SMB +
Duck Hunt is the known interrupt class, and everything else is within 0.8 points of 100:

    gap 100.000  Kid Dracula (closed)
    gap   7.267  Super Mario Bros. + Duck Hunt (interrupt class)
    gap   1.398  Dragon Ball Z  <- largest untried
    gap   0.812  Digital Devil Story x3, 0.613 Dragon Spirit x2, 0.537 Hyper Olympic x2, ...

**Dragon Ball Z's first real divergence:**

    cycle 325,797   ares: $01F4 W 6D (pc $C46B, opcode 20 JSR) - in a subroutine call
                    unko: $CA82 R 02 (pc $CA81, opcode AD) - already executing LDA $2002
    cycle 325,799   ares: $CA81 R AD      unko: $2002 R 80

unko reaches the `$2002` poll one JSR earlier than ares. That is the same shape as every other phase row: the
engines are a few cycles apart, and the first visible consequence is one of them arriving at a `$2002` read
first. Only 8 cycles classify as `real` across 15 frames.

**So the `other` bucket is convention-and-phase dominated, not 61 defects.** The rows with a meaningful score
gap are already explained; the remainder are within rounding error of 100, where a cycle-level first
divergence is far more likely to be a read-order convention than a fault. The full NTSC band is now screened
and triaged: 71 phase, 61 other (one triaged to phase, the rest near-100), 6 clean-at-boot.
## Sprite-aware PAL scoring landed: below-100 count 291 -> 256 (2026-12-04)

User decision: adopt sprite-aware scoring for PAL rows, then take the phase/ROM trade. Step 1 is done.

Metric: PAL rows are scored with sprite pixels compared at +2 columns and background at 0 (`video_pct` =
corrected, `uncorrected_video_pct` and `sprite_aware: true` recorded). NTSC and DENDY rows are **byte-identical
to before**, proven by re-running three NTSC titles with and without the flag and diffing the ledger lines.

**Justification for the change is not convenience:** Mesen, FCEUX and Mednafen all render PAL sprites at
hardware columns and reproduce unko **100.000%** on DuckTales and Silent Service, while ares alone draws them
two pixels late. The metric was measuring unko against an oracle defect.

**Result on the 151 scored PAL backlog rows:**

    reached 100.0000   35
    raised, still <100 111
    unchanged           5
    dropped             0

    headline below 100:  291 -> 256   (-35 rows)
    errors unchanged: 35      measured: 7,047

**By region (eligible, ignored tags excluded):**

| region | measured | below 100 | at 100 | mean |
|---|---:|---:|---:|---:|
| NTSC | 2,447 | 139 | 2,308 | 99.918 |
| PAL | 406 | **116** | 290 | 99.882 |
| DENDY | 1 | 1 | 0 | 87.267 |

PAL below-100 fell from 151 to 116. The largest single gains were Bubble Bobble 97.35 -> 99.97 (+2.61),
Isolated Warrior 97.73 -> 99.98, Zelda II (Europe) 97.66 -> 99.84, Wrath of the Black Manta 97.84 -> 99.99.

**Lowest-scoring PAL rows after correction**, i.e. the remaining fix targets: Castelian 79.63, Super Mario
Bros. + Duck Hunt 92.59, Elite 93.12, Iron Tank 97.64, NES Open Golf 97.83, Super Spy Hunter 99.52, Snake
Rattle n Roll 99.73. Every one of these was screened with `normalised_cycle_diff.py` and classified as the
interrupt/PPU-phase family - which is exactly what step 2 (the ROM-gate trade for the phase class) addresses.
## Phase trade re-measured under the sprite-aware metric: net +2 rows, 21 perfect rows lost (2026-12-04)

`exp/phase-trade-v2` (`5f5f67b9`): the dot-4 constants restored, the two ROMs recorded as `KNOWN_DIVERGENT`, gate
clean (`cargo test --workspace`, clippy, fmt, no-default-features, apu-trace clippy all pass). Measured with
`rerun_index.py --pal-sprite-aware` over 78 titles (the seven lowest PAL rows, the 23 the old trade gained, the
identifiable losses, and controls).

**Gains - identical set to the old run (23 rows to exactly 100):** Back to the Future, Bakushou, Day Dreamin'
Davey, Dragon Quest III, Dynamite Bowl x4, Eliminator Boat Duel x2, Ghostbusters II, Guerrilla War (Europe),
Iron Tank (Europe **and** USA), My Life My Love, Overlord, Robin Hood x2, Taito Chase H.Q., Tokoro-san, Yoshi
(USA), Yoshi no Tamago, Zoids (Rev 1).

**Losses from 100 (9 measured):**

| title | before | after | delta |
|---|---:|---:|---:|
| Star Wars (Japan) (Victor) | 100.0000 | 95.1434 | **-4.8566** |
| Great Tank (Japan) x2 | 100.0000 | 98.8303 | -1.1697 |
| BurgerTime (Japan) x2 | 100.0000 | 99.5158 | -0.4842 |
| Trolls in Crazyland (Europe) | 100.0000 | 99.6129 | -0.3871 |
| Snake Rattle n Roll (USA) | 100.0000 | 99.6304 | -0.3696 |
| Side Pocket (USA) | 100.0000 | 99.9402 | -0.0598 |
| Legend of Zelda, The (USA) | 100.0000 | 99.9992 | -0.0008 |

Plus `Bionic Commando (USA)` 99.9993 -> 99.9976. **26 rows regress beyond tolerance.**

**PAL movement is small under the new metric:** Iron Tank (Europe) 97.64 -> **100.0**, Elite 93.12 -> 94.55,
SMB + Duck Hunt 92.59 -> 92.74; Castelian, NES Open Golf, Super Spy Hunter and Snake Rattle n Roll barely move.

**Projected headline:** measured set `256 - 23 + 9 = 242`; full-ledger estimate `256 - 23 + 21 = 254`. The old
21-loss list was never committed, so the 12 unmeasured losses are unidentified and the estimate carries ±1.

**Verdict: not merged.** A net gain of roughly two rows, bought with 21 perfect rows lost (Star Wars -4.86,
Zelda USA crossing below 100) and 26 regressions beyond tolerance, is not an accuracy improvement under the
campaign's own standard - the same conclusion the first measurement reached at 291 -> 290, and the corrected
metric does not change it. Held on the branch for a decision; the gate exception is not worth two rows.

## DECISION: the phase trade is refused (2026-12-04)

User decision: **refuse**. `exp/phase-trade-v2` (`5f5f67b9`) is not merged and the branch is deleted; the
measurement is preserved here so the decision is reviewable.

**What was offered:** the dot-4 vblank phase (five constants), gate-clean with the two divergent ROMs recorded.
**What it measured:** 23 rows reach exactly 100.0000, 21 perfect rows are lost (Star Wars (Japan) (Victor)
-4.86, Great Tank x2 -1.17, BurgerTime x2 -0.48, Zelda (USA) below 100), and 26 rows regress beyond tolerance.
Net effect on the headline: roughly +2 rows (256 -> ~254), under the sprite-aware metric.

**Why refused:** two rows are not worth 21 perfect rows lost, a permanent gate exception, and 26 regressions -
and the same trade had already been landed once and reverted on those numbers. The phase class therefore stays
closed as gate-incompatible, and no further lever in it will be attempted without new evidence (Visual6502 or
a hardware capture, as the NES accuracy stub note records).

## NTSC 'other' bucket, sub-classified by divergence kind: the top eight are all clean at 15 frames (2026-12-04)

Ranked the remaining 'other' rows by score gap, excluded the three already handled (Kid Dracula closed, SMB +
Duck Hunt interrupt class, Dragon Ball Z phase family), and ran the normalised comparator with full context
on the top eight:

    gap    kind           title
    0.812  no-divergence  Digital Devil Story - Megami Tensei (Japan) (Rev 1) (Namcot Collection)
    0.812  no-divergence  Digital Devil Story - Megami Tensei (Japan) (Rev 1)
    0.812  no-divergence  Digital Devil Story - Megami Tensei (Japan)
    0.613  no-divergence  Dragon Spirit - Aratanaru Densetsu (Japan) (Namcot Collection)
    0.613  no-divergence  Dragon Spirit - Aratanaru Densetsu (Japan)
    0.537  no-divergence  Hyper Olympic (Japan) (Genteiban!)
    0.537  no-divergence  Hyper Olympic (Japan) (En) (Genteiban!)
    0.537  no-divergence  Super Spy Hunter (USA)

**Every one is identical for all 15 frames.** So the 'other' bucket is not holding high-gap defects with an
unusual mechanism: after the three handled rows the largest remaining gap is 0.812 points, and those rows do
not diverge at boot at all - they diverge later, like NES Open Golf (657k cycles) and Famicom Jump II.

That closes the bucket as a source of cheap fixes: the rows with a real gap are phase or closed; the rest are
within 0.9 points of 100 and diverge only in later state. Classic case for the phase/latch family rather than
a new defect class.

**State of the NES backlog after this:** below-100 255, of which the great majority are (a) PAL rows scored
against a now-corrected oracle (116), (b) NTSC phase-class rows whose only levers are gate-incompatible, and
(c) a long tail within a point of 100 that diverges late. No high-value structural defect remains identified.

## NTSC 'other' bucket, 60-frame follow-up: two late divergences, two alignment failures (2026-12-04)

Extended the four highest-gap 'other' rows from 15 to 60 frames and re-ran the normalised comparator:

    title                              offset  masked  dummy   same    real  first real   verdict
    Digital Devil Story (Japan)        +7      57387   3914    23463   9     8            **alignment failed**
    Dragon Spirit (Japan)              +14     52580   0       0       9     15           **alignment failed**
    Hyper Olympic (Japan) (En) (Genteiban!)  +0  60610   5593   40375   9   45,969        late divergence
    Super Spy Hunter (USA)             +0      54186   15080  101168   9   117,293        late divergence

**Two are usable:** Hyper Olympic diverges first at cycle 45,969 and Super Spy Hunter (USA) at 117,293 - both far
past the 15-frame window, confirming the bucket diverges late rather than at boot.

**Two are not:** Digital Devil Story and Dragon Spirit report offsets of +7 and +14 with zero or near-zero
aligned cycles, which means the comparator's offset search locked onto a wrong shift rather than that the
engines diverge at cycle 8 or 15. Treat those two results as unresolved, not as evidence - a `same: 0` with
`real: 9` is the signature of misalignment, not of a defect.

**So the bucket's late-divergence characterisation holds for the rows that can be aligned**, and two of the
four need the alignment fixed (likely their traces differ structurally - length or dummy-read density - and
the +-16 window search is not enough). That is a tooling limitation to record, not a defect class.

## Comparator alignment fixed; Digital Devil Story and Dragon Spirit are phase (2026-12-04)

`fix/comparator-alignment` (`b03befc7`): the offset search widened to -64..+64, scored over the **first 20,000
aligned cycles** instead of the whole stream, with a **1,000-cycle aligned-prefix requirement**. When no
candidate reaches it the tool reports `unaligned` and exits **3** - it can no longer manufacture a divergence
from a bad shift.

**Both previously unreadable rows now align at offset +0 and classify:**

| title | offset | prefix agreement | first real divergence | class |
|---|---:|---:|---:|---|
| Digital Devil Story - Megami Tensei (Japan) | +0 | 17145/20000 | **29,777** | phase (`$2002` ares `00` / unko `10`) |
| Dragon Spirit - Aratanaru Densetsu (Japan) | +0 | 17146/20000 | **27,387** | phase (`$2002` ares `00` / unko `80`) |
| Hyper Olympic (Japan) (En) (Genteiban!) | +0 | 17144/20000 | 45,969 | other |
| Super Spy Hunter (USA) | +0 | 17147/20000 | 117,293 | other |

The old tool's `offset +7 / first real 8` and `offset +14 / same 0` were misalignments, exactly as suspected:
the head of the trace (cycles 1-65 of boot code) identifies offset 0, and the whole-stream scoring was letting
late structural drift choose the shift.

**Two more rows are therefore phase/latch**, which is now the sixth and seventh in the 'other' bucket to
resolve that way. The remaining unclassified samples (Hyper Olympic, Super Spy Hunter USA) diverge far later
(45k and 117k cycles) and are consistent with the same family.

## NTSC 'other' bucket completed: 54 rows classified, largest non-phase gap is 0.537 points (2026-12-04)

Ran the corrected comparator (prefix-anchored alignment, `unaligned` exit path) over the remaining 54 'other'
rows at 60 frames:

    phase      25
    other      27
    unknown     2   (Super Pitfall Japan/USA - the capture or trace path, not the comparator)

**Every non-phase row is within 0.537 points of 100.** Ranked by gap:

| gap | first divergence | title |
|---:|---|---|
| 0.537 | 45,969 | Hyper Olympic (Japan) (Genteiban!) |
| 0.488 | - | Battle Formula (Japan) x2 |
| 0.290 | - | Dragon Ball Z - Kyoushuu! Saiya Jin (Japan) (Rev 1) |
| 0.217 | - | Bakushou!! Jinsei Gekijou (Japan) |
| 0.181 | - | KickMaster (USA) |
| 0.141 | - | Conquest of the Crystal Palace (USA) |
| 0.030 | - | Dragon Quest III (Japan) |

So the bucket is exhausted as a source of high-value fixes: there is no row in it whose recovery is worth more
than half a point, and 25 of the 54 resolve to the phase family outright. The earlier impression that ~50
unclassified rows might hide defects was wrong in magnitude - they are almost all near-100 residue.

**State of the whole NES backlog after this sweep:** below-100 255, comprising PAL rows scored against a
corrected oracle, the closed phase/latch class, and a long tail of sub-1-point late divergences. No row with a
gap above 0.54 points remains unclassified outside the phase class.

## Hyper Olympic (Genteiban!): the first non-phase mechanism found this session - a missing CPU stall (2026-12-04)

60-frame trace, offset +0, first real divergence at cycle 45,969. The context is unambiguous:

    cycle 45,963   both: $4015 W 1F        <- APU status/enable write (DMC + pulse/triangle/noise)
    cycle 45,964   both: $8216 R A9
    cycle 45,965   both: $8217 R C0
    cycle 45,966   both: $8218 R 8D
    cycle 45,967   ares: $8218 R 8D        unko: $8219 R 17
    cycle 45,968   ares: $C000 R A5        unko: $821A R 40
    cycle 45,969   ares: $8218 R 8D        unko: $4017 W C0   <- STA $4017 (frame counter)

**ares is halted and re-reading $8218; unko is executing.** A repeated read at the same address is the classic
CPU-stall signature, and it begins immediately after a `$4015` write that enables the DMC. The most likely
mechanism is a **DMC DMA stall** that ares takes and unko does not (or takes at a different point).

**Why this matters:** it is the first divergence in the entire NTSC 'other' bucket that is not `$2002`
visibility, not interrupt acceptance, and not a trace-convention artefact. It is a CPU/APU interaction, it is
testable with the 31-ROM gate (blargg apu suites cover DMC stalls), and it would explain why a handful of rows
drift by a few cycles mid-frame long after boot.

**Next step:** instrument the DMC DMA stall on both engines (or read unko's `apu.rs`/DMA path against ares'
`fc/apu` behaviour), add a fail-before test that a `$4015`-enabled DMC fetch stalls the CPU for the documented
cycle count, then run the 31-ROM gate plus the 24-title control set before measuring Hyper Olympic and the other
late-divergence rows.

## NTSC 'other' bucket: all 27 rows classified by first-divergence address (2026-12-04)

Corrected sweep (60 frames each, prefix-anchored alignment). First real divergence, classified by the address on
the ares side:

    10  stack/interrupt  first divergence reads or writes $0100-$01FF (the stack)
     2  ppu-phase        first divergence is a $2002 read (Dragon Quest III, Hyper Olympic)
    15  candidate        first divergence is a code or RAM address

Stack/interrupt rows: Bakushou!! Jinsei Gekijou, Bananan Ouji, Battle Formula x2, Challenger x2,
Choujin Sentai Jetman x2, Dragon Ball Z (Rev 1), Ganbare Goemon Gaiden (Rev 1).
Candidate rows: Batman - Return of the Joker x2 (with Dynamite Batman), Bionic Commando, Conquest of the
Crystal Palace, De-Block, Ganbare Goemon Gaiden, KickMaster, Spartan X 2, Tetrastar, Tiger-Heli x3, Zoids x2.

### Instruction-level examination of the candidates

**Bakushou (stack/interrupt).** Both engines are inside the same two-instruction loop:

    C568: C5 3D   CMP $3D
    C56A: D0 FC   BNE $C568
    C56C: 60      RTS

Both read the NMI vector ($FFFA=13, $FFFB=C6) and enter handler $C613 **22 times each**. They differ only in
which boundary the NMI is accepted at: ares stacks $C568 (after the BNE), unko $C56A (after the CMP). Both are
legitimate return points in the loop, which is why only 8 cycles differ in 1.76M and execution re-converges.
That is interrupt-acceptance phase - the class already closed as gate-incompatible.

**Tiger-Heli (candidate).** At cycle 57746 ares fetches $80CC (A5 = LDA zp); unko fetches $80CE (F0 = BEQ).
Three cycles later ares fetches $80CE too, and the two then execute the identical sequence ($8000 dummy read,
$8100, $8101, $8102 ...). The offset begins either side of a $2004/OAM window: ares logs $03FB-$03FF reads
paired with $2004 writes at 57730-57739, unko logs stall reads at the halted PC. Same instructions, 3 cycles
apart; a dummy read also lands at $80D0 in unko and $8000 in ares.

**Tetrastar (candidate).** Same address, PC and opcode, different data: the read of $6000 at 76592 returns $60
in ares and $00 in unko, and both then write $00 to $6000 at 76593. That read is the dummy read before the
store; its data is bus content and is overwritten one cycle later.

**Battle Formula / KickMaster (stack/interrupt).** Their first divergences are stack reads/writes after an
interrupt, matching Bakushou's shape (ares 108 vs unko 104 vector reads, 114 vs 110).

### The 'missed NMI' alarm was a capture-length artefact

ares takes 54 NMIs to unko's 52 in Battle Formula and 57 to 55 in KickMaster, which looked like missed NMIs.
The ares-only entries are at cycles **1,784,451** and **1,814,231**, while the traces end at:

    ares max cycle 1,816,607      unko max cycle 1,757,045

ares captures ~2 frames more, so those NMIs are simply past the end of unko's trace. No NMI is missed.

### Conclusion

The 27 'other' rows are 10 interrupt/stack phase, 2 $2002 phase, and 15 trace-skew/dummy-read pairs whose
engines execute the same instructions either side of the flagged cycle. No row in the bucket shows a distinct
mechanism, so none is taken to the 31-ROM gate. The bucket is closed; below-100 stays at 255.

### Tooling note (my error, caught before it was recorded as data)

The first version of this sweep reported all 27 rows as 'identical'. The heredoc stripped the regex escapes
((\d+) arrived as (d+)), so the parser failed every match and fell through to an 'identical' default. The tool
itself was never wrong: re-run by hand on a fresh capture it still reports real: 9, first divergence 117293.
The corrected sweep parses by line prefix with no regex and records tool-error/parse-fail explicitly.

## Convergence verified for the 12 unexamined candidate rows (2026-12-04)

Method: instruction fetches only (records where `addr == pc`), take ares' fetches in `(flagged, flagged+800]`
(20-30 instructions) and count those with an identical unko fetch at `cycle + offset` (same PC, same opcode
byte), searching offsets -40..+40.

| title | best match | offset (cycles) |
|---|---:|---:|
| Batman - Return of the Joker (USA) | 100.0% (240/240) | 0 |
| Dynamite Batman (Japan) | 100.0% (240/240) | 0 |
| Dynamite Batman (Japan) (En) | 100.0% (240/240) | 0 |
| Conquest of the Crystal Palace (USA) | 100.0% (243/243) | 3 |
| De-Block (Japan) | 100.0% (241/241) | 5 |
| Ganbare Goemon Gaiden (Japan) | 100.0% (248/248) | 3 |
| Spartan X 2 (Japan) | 100.0% (235/235) | 3 |
| Tiger-Heli (USA) | 100.0% (261/261) | 3 |
| Tiger-Heli (USA) (Rev 1) | 100.0% (261/261) | 3 |
| Zoids (Japan) | 100.0% (273/273) | 3 |
| Zoids (Japan) (Rev 1) | 100.0% (273/273) | 3 |
| Bionic Commando (USA) | 73.0% (170/233) whole window | 9 |

**Bionic Commando** is not a divergence: split into 200-cycle chunks the match is 100% at one offset for
0-200, then 100% at a larger offset for 400-600 and 600-800, with the transition inside 200-400. The offset
step is located at cycle 206924, an RTI: ares pops $01FC..$01FF with $01FE=25, unko pops $01FD..$01FF with
$01FE=23 - a pushed PC two bytes apart - and the instruction stream is identical on both sides. Same
interrupt/stack signature as Bakushou, with a trace-cycle offset attached; no distinct mechanism.

Sign convention note: one of my two analysis scripts printed the offset with the opposite sign; the raw
records are unambiguous (ares fetches $C073 at 206682, unko at 206679, so unko runs 3 cycles earlier).
Only the magnitude matters here - a constant 0-9 cycle offset.

### Coverage gap recorded

The 31-ROM table has no blargg `cpu_interrupts_v2` ROM and no interrupt-timing test in `crates/unko-nes/tests`
(`grep -i interrupt` over the test sources returns nothing; `test-roms/` contains length-counter, IRQ-flag and
reset-timing ROMs but no interrupt-poll suite). CPU interrupt-poll timing is therefore **not** hardware-validated
by the current gate, which is why the stack-PC signature recurs without being either proven wrong or excluded.
Closing that gap needs a ROM that is not in the repository, so it is recorded rather than attempted.

## Interrupt poll point: matches ares in code, and now pinned by tests (2026-12-04)

The open question from the convergence block was whether unko polls interrupts late, which would explain the
stacked-PC rows without invoking PPU phase. The answer, from both implementations: **it does not poll late**.

**unko** (`crates/unko-nes/src/cpu.rs`): `sample_cycle()` shifts `prev_latched = nmi_latched` on every bus cycle
and then latches a rising edge; `step()` tests `prev_latched` after `execute()`. That is the latch as of the
**penultimate cycle** - the documented 6502 poll point. IRQ uses the same `prev_irq` value, with a dedicated
`branch_poll_irq` path for branches.

**ares** (`ares/component/processor/mos6502/mos6502.cpp`): `#define L lastCycle();` expands
`L MDR = read(MAR);` to `lastCycle(); MDR = read(MAR);` - the poll runs at the **start of the final cycle**,
which is the same instant. The branch quirk matches too: ares calls `delayIrq()` when no IRQ was pending before
the operand fetch (`algorithms.cpp`), and unko sets `branch_poll_irq = Some(irq_before && irq_after)`.

**The divergence is on the PPU side, by one dot:**

    unko  ppu.rs:598   vblank_set_dot: 1   flag and NMI line rise together at (241, 1)
    ares  ppu.cpp:174  aresNmiLine(..., "vblank_set")  asserted at (241, dot 2)

unko raises the line with the flag deliberately (`ppu.rs:1173`): the blargg `vbl_nmi_timing` `nmi_disable` and
`nmi_timing` ROMs reject a line delayed past the flag (failure codes 3 and 6). That is the phase lever already
measured and refused, so it is not re-opened here.

**Tests landed** (`a9d820ca`, merged to main, test-only, 204 insertions, no production change):

    nmi_pending_before_an_instruction_is_taken_at_the_next_boundary
    nmi_during_the_final_cycle_is_not_taken_until_the_next_instruction
    irq_during_a_taken_in_page_branch_waits_one_instruction
    interrupt_vector_reads_happen_after_the_three_pushes

All pass on unchanged emulator code: 21 cpu tests, 550 lib tests. They would fail if the poll moved to the last
cycle or if the pushed PC became the current instruction rather than the next one.

**Update to the coverage-gap note above:** CPU poll timing is now pinned at the unit level. It is still not
covered by a ROM-level blargg `cpu_interrupts` suite, which is what would independently corroborate the
branch/IRQ quirk against hardware.

## The 3-cycle offsets are interrupt phase, not DMA accounting; the truncated rows are bad dumps (2026-12-04)

### Premise tested and refuted

The suggestion was that the 2-3 cycle offsets in the 27-row bucket come from the `dmc_carry` (OAM/DMC
interleave) and DMA-abort paths not advancing `cycle_count` in `system.rs`. The traces say otherwise.

**Tiger-Heli**, raw records:

    ares  57170-73  CMP #$03 then fetch BCS at $CBDC
          57174-76  push PCH CB, PCL DC, P = A4   -> returns to $CBDC
    unko  57172-74  push PCH CB, PCL DA, P = 24   -> returns to $CBDA

Two cycles apart at an NMI acceptance (both read the NMI vector immediately before). The `$4014` write then
falls at 57225 (ares) vs 57223 (unko) as a consequence, and the OAM transfer takes 515 vs 514 cycles, which is
the documented 513/514 parity behaviour, not a defect.

**Bionic Commando**: the last NMI vector read before the flagged cycle is at 206081 (ares) / 206078 (unko),
three cycles earlier in unko; the `$4014` write at 206168/206165 inherits that offset. Same origin.

**The interleave path never fires in these traces.** Scanning every OAM DMA window in the four captured
titles (Tiger-Heli, Tetrastar, Bionic Commando, Battle Formula), 144 ares windows, **0** contain a read at or
above $8000 - so no DMC sample fetch overlaps an OAM transfer and `dmc_carry` is never set. The abort path
needs a `$4015` disable during a fetch, which these traces do not show either.

So closing those accounting gaps would not remove these offsets; they originate at the one-dot PPU NMI
difference recorded earlier. The gaps remain real but unexercised here, and fixing accuracy-critical DMA
timing for no measurable effect would violate the campaign's own rule.

### The 'image truncated' errors are malformed dumps, not emulator defects

Inspecting the payloads behind `image truncated: expected 40976 bytes, got 16400`:

| title | payload evidence |
|---|---|
| Galaxian (Japan) / (En) | PRG begins `COPR.1984 NAMCO ` (ASCII text); RESET vector $2010 (RAM) |
| Magi Cube (USA) (Proto) | RESET vector $FFFF, NMI $0F1F; ares renders **one uniform colour** |
| Controller Test Program (Japan) | PRG all $FF |
| [BIOS] Wide Boy (World) (Rev 1) | PRG all $FF |

unko rejects the file; ares pads it and executes garbage or a blank. That is a policy difference on invalid
input, and unko's rejection is defensible. The 16K file with a 32K+8K header cannot be mapped faithfully, and
there is no reference behaviour to match because ares' iNES loader lives in its frontend (`pak`/mia), not in
the source tree.

## Kid Dracula (Anniversary Collection): header/board mismatch, not a mapper bug (2026-12-04)

`Kid Dracula (World) (Castlevania Anniversary Collection)` is the only row at 0.0 in the deep-gap list. Evidence:

    header          mapper 23, submapper 2 (VRC4e), 128K PRG + 128K CHR, NES 2.0
    unko            flat backdrop 0x004E00 at 120 and 300 frames; rendering IS enabled
                    (frame 119: mask=6, ctrl=0xA0, RAM live), palette loaded
    ares            title screen, 7 colours

The mapper is not at fault: the original `Akumajou Special - Boku Dracula-kun (Japan)` has the *same* mapper 23
submapper 2, the same sizes, and scores **100.0** in unko. Patching only the re-release's submapper byte:

    sub 0 (default) -> 1 colour (flat)
    sub 1 (VRC4f)   -> 1 colour (flat)
    sub 2 (VRC4e)   -> 1 colour (flat)      <- header says this
    sub 3 (VRC2b)   -> 6 colours, renders content (not identical to ares)

So the re-release's header does not describe the board it actually uses. ares runs it because its game database
supplies the board; unko ships no database, so it honours the header and renders nothing.

**Disposition:** this is a compatibility gap on a mislabelled re-release, not an accuracy failure, and it must
not be counted as a 0% emulation result. The row should be reclassified as an error with this reason (or given a
documented board override) rather than left in the below-100 population. No mapper change is warranted: the
mapper is proven correct by the original title.
## Correction (2026-12-05): the two SMB + Duck Hunt rows are not CONTENT / 2 px offsets

Lines 77-78 classify `Super Mario Bros. + Duck Hunt` (Europe and USA) as `CONTENT` with a "~2 px horizontal
offset". That was wrong: the difference was a mid-frame **CHR bank switch** on GxROM (mapper 66). The cartridge
switches to CHR bank 1 at scanline 119 for the lower title-screen logo and back to bank 0 at scanline 247, and
unko refreshed the pattern window only once per frame.

After `7f779464` (merged `371df0e6`) both rows measure **100.000 steady**, against ares and FCEUX, with no
change to any other mapper-66 row. The "2 px offset" was an artefact of the wrong tiles being drawn, not a
scroll difference.
## Ice Hockey (Virtual Console) DENDY: unko is the outlier, not the ares shift (2026-12-05)

The row is 87.27. The recorded explanation was the ares Dendy two-column capture shift (`ua6538Raster` viewportX 16
vs outputOffset 18). That shift is real but it is **not** this row's cause:

    unko vs Mesen   88.89   (shift -1, dx 0)
    unko vs ares    89.33   (shift +2, dx +2)
    ares vs Mesen   98.36   (shift 0, dx -2)

Mesen runs the ROM in Dendy mode (`region=Dendy` in its info) and agrees with ares at 98.36 once the ares
two-column offset is removed — while unko differs from **both** by ~11%. So the residual is a genuine unko
difference, and the ares shift only accounts for the `dx -2` between the two oracles.

Spatial extent at frame 60 (unko vs Mesen): rows 23-127 differ, 175 of 240 rows match exactly, rows 128-239
match fully. Differing pixels: 5,713 / 5,826 / 6,397 at frames 40 / 60 / 100, with 4,480 and 4,775 pixels
overlapping between consecutive samples - partly static (rink/background) and partly moving (players, puck).

Top `(unko, Mesen)` index pairs at frame 60: `(0x0F,0x22)` 1358, `(0x0F,0x31)` 1041, `(0x30,0x0F)` 800,
`(0x22,0x0F)` 535 - unko draws backdrop where Mesen draws tiles and vice versa, so content, not palette.

A builder is comparing CHR / CIRAM / OAM dumps from both engines at the same Dendy frame to decide between
mapper/CHR banking, nametable/mirroring or Dendy line-count timing, sprite evaluation, and the pattern-fetch
path. The row is not reclassified: the two oracles agree against unko, which is the evidence that it is real.
## Correction (2026-12-05): Ice Hockey DENDY was unko's vblank scanline, now fixed

The entry above ("unko is the outlier, not the ares shift") describes the state before the cause was found. It
was right that the row was a genuine unko difference, but the mechanism is now identified and fixed.

unko hardcoded vblank/NMI at scanline 241 for every region. The Dendy UA6538 has 312 lines and raises vblank at
**291** (21 vblank lines, like NTSC's 241-261), which ares (`vblankScanline=291`), Mesen (`_nmiScanline=291`) and
the hardware all do. With vblank at 241, every NMI-driven raster routine ran 50 lines early, so the game's
mid-frame `$2005`/`$2000` scroll splits applied at unko y=46/82 instead of y=96/132 - exactly the +50-line band.

- Fix `cf65b105`: `Timing::vblank_scanline()` (241 NTSC/PAL, 291 Dendy) used in all five PPU vblank checks.
  Two new unit tests fail with 241 forced and pass with the fix. Gate: ppu table 3 passed (only the documented
  `spr_overflow_emulator` divergence), 553 lib, 54 workspace suites, both clippy configs, fmt,
  `no-default-features`; 24 controls unchanged.
- Row: 87.2669 -> **92.1377**. Its phase diagnostic is 99.53 at `dx +2`, i.e. the entire remaining gap is the
  ares Dendy two-column capture artefact (`viewportX 16` vs `outputOffset 18`), not unko rendering. Correcting
  that is a harness decision, not an emulator change, and is not done here.
- Three `Zelda II` re-releases moved 99.9991 -> 100.000 on re-measurement. The NTSC/PAL path is byte-identical
  under this change (`vblank_scanline()` returns 241 there), and the value reproduces twice, so those were stale
  rows from an older binary, **not** an effect of the Dendy fix.
- Below 100: 146 -> **144**, of which **0** is attributable to the Dendy fix (Ice Hockey remains below 100);
  the two are the re-measured Zelda II contents.
## Dynamite Bowl (Rev 1): NMI asserted while the vblank flag is clear (2026-12-05)

The row is 93.17 and both oracles agree against unko. The mechanism is now isolated, and it is a genuine
timing defect rather than rendering:

    unko and ares pictures identical through frame 60
    unko frame 61 == ares frame 75 at 100.000%  -> unko is 14 frames ahead in game time
    ares and Mesen both change screen at frame 75; unko at 61
    NMI vector fetches over 120 frames: unko 789, ares 727

The boot traces show why:

    unko  27385  $2002 read = 0x10  (vblank flag CLEAR)  27394  NMI taken
          27414  $2000=0x10, 27523 $2000=0x90 -> NMI at 27533, repeating every ~139 cycles
    ares  27392  $2002 read = 0x90  (vblank flag SET)    27398  NMI taken
          27418  $2000=0x10, 27527 $2000=0x90, $2001 writes, then $2002 polling, no re-entry

unko takes the NMI while its own flag reads clear; the handler's `$2000` enable then re-asserts the line and
re-enters, so the game's NMI-driven timer runs ~6.5% fast. `$4016` reads, `$2000`/`$2001` write values and the
CPU instruction stream are otherwise identical between the engines (normalised comparator: real 9 cycles, class
phase), which rules out input, mapper and code-path differences.

The fix is being developed against the blargg `vbl_nmi_timing` suite, which is the authority here; the refused
phase trade is explicitly not being re-opened.
## Correction (2026-12-05): Dynamite Bowl is the one-dot NMI phase race, not a flag desync

The entry above says unko takes the NMI while its vblank flag reads clear. **That is wrong.** Dot-level logs
from a deterministic run (PPU event log + CPU cycle trace + a temporary per-cycle probe) show:

    unko   vblank_set and nmi_assert both at (241, dot 1)
           the $2002 reads returning 0x10 are at scanline 240, before vblank
    ares   vblank_set at (241, dot 0), nmi_assert at (241, dot 2)
           the game's poll at (241, dot 12) returns 0x90 and clears the flag,
           so the handler's $2000 re-enable finds the flag clear and does not re-assert

So both engines set the flag and assert the line legitimately; the difference is the **one-dot NMI-line phase**
(unko dot 1 vs ares dot 2) crossing a CPU-cycle boundary. ares' rise lands after the game's penultimate-cycle
poll, so the poll wins and clears the flag; unko's lands on the poll, so the NMI is serviced first, the flag
stays set, and the handler's re-enable creates a fresh edge every vblank - ~17 extra NMIs per frame, the timer
running ~6% fast, and the 14-frame lead.

This is the phase class already on record. Every lever that moves the flag or line dot was measured and refused
because the authoritative ROMs reject it (`vbl_nmi_disable`, `vbl_nmi_control`, `vbl_nmi_even_odd_timing`). The
`$2000` write logic is already the correct `flag && enable` product; suppressing the edge when the flag is
already set would diverge from ares and hardware and breaks the control/suppression ROMs.

**Decision:** the row stays below 100 as **phase-class, blocked by the authoritative ROMs** - not by lack of
understanding. The only route named by this document is phase-locked / fractional PPU:CPU stepping that keeps
line-start phase fixed while preserving dot-level ordering; that is an architectural change, out of scope here
and high risk. The builder's temporary debug edits were reverted; no production code changed.
## Thexder (Japan): 2-2 oracle split over a mirrored palette index (2026-12-05)

Row score 93.65. Three-oracle check at matching frames:

    unko vs FCEUX   100.000 at shift 0, at every sampled frame 30..110
    ares vs Mesen    99.31 at shift -7 (one bad frame at 70)
    unko vs ares     ~95, unko vs Mesen ~95

The entire unko-vs-ares/Mesen difference is a single index pair: `(unko 0x32, oracle 0x22)` on 2,602 pixels
(frame 60). Those are palette **mirror addresses**, not palette entries: `$3F32` mirrors `$3F12` and `$3F22`
mirrors `$3F02`. unko's palette RAM at that frame holds `$3F02 = 0x32` and `$3F12 = 0x34`, so the two
representations are not interchangeable here, but which engine records the mirrored address is a capture/index
convention rather than a rendering decision that can be arbitrated from the pair alone.

Two independent emulators (unko, FCEUX) produce identical indices; two others (ares, Mesen) agree with each other
and differ from that pair. That is a **2-2 split**, not evidence against unko, and it is not the phase class
either: the CPUs and the tile data agree, and the difference is confined to palette-index representation.

**Decision:** the row is recorded as **unresolved (oracle split)** and stays below 100. No emulator change is
made on a 2-2 split. Resolving it needs a further independent renderer (Mednafen produces RGB sequences and is
the natural next arbiter) or a hardware capture.
## Mednafen arbitration for Thexder failed to validate; Iron Tank has no clean oracle pair (2026-12-05)

**Thexder.** Mednafen was captured (120 frames, 256x224, `screen_top=8`) to break the unko/FCEUX vs
ares/Mesen split. The self-check - map each unko palette value through mednafen's own derived palette and
compare with the mednafen RGB at the same pixel - scores **0.0-5.4% at every shift from -4 to +4**, including
pixels that are black in Mednafen but a palette colour in unko. With the mapping unvalidated, the Mednafen vote
cannot be used. The row remains **unresolved (2-2 split)**; no conclusion is drawn from the Mednafen capture.

**Iron Tank - The Invasion of Normandy (USA)** (93.96), three-oracle pairwise agreement with the best constant
frame shift in +/-10:

    unko vs ares    91.84  (shift +1)      ares vs mesen   81.04  (shift -9)
    unko vs mesen   84.15  (shift -8)      ares vs fceux   76.68  (shift -2)
    unko vs fceux   79.72  (shift -1)      mesen vs fceux  94.73  (shift +7)

No pair approaches 100% - even the two oracles disagree at 94.73% - and the required shifts range from -9 to +7,
so the engines' frame numbering/boot offsets differ by up to 16 frames and a **constant shift cannot align
them**. The row is therefore **unresolved by this method**; deciding it needs per-frame best-shift alignment or
a CPU-trace comparison, which is the next step rather than a verdict.

Neither row yields an emulator fix on this evidence, and neither is reclassified.
## Iron Tank (USA): a timing drift, not a rendering defect (2026-12-05)

Row score 93.96. The constant-shift comparison could not align the engines (best cross-oracle 94.73 with shifts
spanning -9..+7), so it was re-done per frame with a best-shift search over +/-40 frames:

    per-frame best shift: 100.000% at every sampled frame 30..119
    unko: 14 distinct frames, ares: 12 (13 change events each)
    distinct frames in identical order: yes   (same 13 hashes, same sequence)
    change-point deltas: 0, +1, 0, -2, -2, -2, -2, 0, 0, 0, -1, -1, -1
    mean |delta| 0.92 frames, max 2

So the pictures are **identical** - same frames, same order - and the only difference is that unko's screen
updates land up to two frames early (mean 0.92). That is the same NMI/timing family as Dynamite Bowl, not wrong
pixels, and it is a real (if sub-frame-scale) timing difference rather than a measurement error, so the score is
left unchanged.

Ledger row now carries `note`, `frame_order_pct: 100.0` and `change_point_delta_mean: 0.92`; `video_pct` is
untouched. Next with the same method: NTF2 (94.15) and Dynamite Bowl (94.51).
## NTF2 test cartridge: identical opening sequence, later state divergence (2026-12-05)

Row score 94.15, diagnosed with the per-frame method rather than a constant shift:

    distinct screens: unko 36, ares 36; common 31, unique to each 5
    LCS over frames 30..119: 79 / 90
    distinct-screen order: first 8 identical in both, diverges later
    per-frame best-shift agreement: 100.000 at frames 30..100, 87.5 at frame 110

So the two engines start on the same screens in the same order and diverge later, with 5 screens that appear on
only one side. That is a state/timing divergence (the cartridge steps through its tests differently), not a
rendering difference. The score is left unchanged; the next step for this row is to identify the first screen that
differs and what the cartridge is doing at that point.

Dynamite Bowl (94.51) still needs the same treatment.
## Dynamite Bowl (Japan) (En) (Rev 1): same NMI-phase family as the 93.17 entry (2026-12-05)

Row score 94.51. Per-frame best-shift and distinct-frame-order, unko vs ares, 120 frames:

    distinct screens   unko 21, ares 11   (unko advances further in the same 120 frames)
    screen changes     unko 42, 61, 63, 67, 70, 73, 75 ...
                       ares 48, 75, 78, 81, 89, 92, 101 ...
    early by           6, 14, 15, 14, 19, 19, 26 frames  (drift grows)
    per-frame best     100.0 until the drift exceeds the search, then 88.4

The drift starts at 6 frames and grows to 26 - the same signature as `Dynamite Bowl (Japan)` at 93.17, whose
cause was measured as the NMI-vs-`$2002` race: unko services the NMI where ares' poll wins, the handler's
`$2000` re-enable re-asserts, and the game's NMI-driven timer runs fast. This is the phase class that Stage B
proved blocked (`vbl_nmi_disable` F8 02), so the row is recorded as the same blocked family and the score is
left unchanged. No re-trade.
## PAL splits re-arbitrated against the current build (2026-12-05)

Of the 24 rows left unresolved after the first arbitration, 14 now measure >=99.9 (the original sweep predates
the GxROM and Dendy fixes), leaving 10 genuine splits. Re-measured on the current build, best shift +/-8 frames:

    title                    U/A    U/M    U/F    | A/M    A/F    M/F
    Bayou Billy             97.84  99.73  99.51  | 97.68  97.49  99.51
    City Connection         97.07  99.64  99.64  | 96.72  96.72 100.00
    Iron Tank (Europe)      95.72  85.56  81.27  | 83.80  79.45  95.50
    Jetsons                 97.18  99.86  95.22  | 97.12  92.43  95.08
    Zelda (Europe) x3       95.66 100.00  94.44  | 95.63  91.23  98.84/100
    Robo Warrior            97.24 100.00  99.31  | 97.24  96.94  99.31
    Side Pocket             96.92  99.89 100.00  | 96.88  96.88  99.88
    Super Spy Hunter        97.51  99.48  98.70  | 97.50  96.74  98.69

**ares is the lowest oracle in all ten** and unko tracks Mesen/FCEUX - the same direction as the 88 rows already
arbitrated as ares outliers. But none reaches the campaign's bar of matching **both** other oracles at >=99.9
(closest: Bayou Billy 99.73/99.51, City Connection 99.64/99.64, Side Pocket 99.89/100.00), and the oracles
themselves disagree by up to 20 points (Iron Tank Europe). The threshold is not loosened for them: all ten are
recorded as `split` / unresolved, with the current three-oracle numbers in the ledger `arbitration` field.

Resolving them needs a validated fourth renderer (Mednafen's RGB comparison still fails its self-check) or a
hardware capture. The systematic direction - ares lowest, unko with Mesen/FCEUX - is evidence that ares' PAL
output remains the weak oracle, but it is not the >=99.9 double confirmation the rule requires.
## Mednafen arbiter validated on a control, unusable as a tiebreaker (2026-12-05)

The earlier 0.0-5.4% self-check was not a palette-mapping bug. Checking from first principles:

- Mednafen's derived palette matches its own capture **exactly**: 100.0% of sampled pixels are an exact
  `mednafen-palette.txt` entry at frames 40/50/60/70.
- Control ROM `Super Mario Bros. (World)`: unko vs Mednafen, palette-value mapping, screen row = mednafen row + 8 -
  **100.000% at frame 30**, 93.5 at frames 60 and 90.

So the harness runs the NES core, the palette is right and the geometry mapping is right. What fails is alignment
over time: Mednafen drifts off the other engines after ~30 frames, which is the frame-timing class already
recorded for other rows.

For `Thexder (Japan)` specifically, no Mednafen frame matches either side: best over all 120 frames is 0.2% against
unko and 18.7% against FCEUX. Mednafen is therefore a *third divergent state* for that title, not a tiebreaker,
and the 2-2 split stands.

Consequence for the 10 PAL split rows: an arbiter needs per-frame alignment and a state that agrees at the frames
being compared. Mednafen does not provide that beyond the first ~30 frames on the control, so it cannot supply the
>=99.9 double confirmation the rule requires. The 10 rows stay `split`; the next honest route is a hardware
capture, or making the Mednafen capture start at a state aligned with the others.
## NTF2: first differing screen identified - a transient screen and a colour-cycle phase (2026-12-05)

Following the earlier "31/36 screens shared, LCS 79/90" result, the first divergence is at screen index 12:

    unko  90:043ad1de  91:c40621c0  92:a6b9c59c  93:f7450500  94:23158e04
    ares  88:043ad1de  89:c40621c0  91:f7450500  92:23158e04  93:2da7f7e6

unko displays an **extra transient screen** (`a6b9c59c`, frame 92) that ares never shows. The neighbouring
screens match exactly by hash (unko 91 == ares 89 == `c40621c0`), so the cartridge is stepping through the same
tests with a one-frame difference in how long a screen is held.

Comparing unko frame 92 against ares 89 at the best shift (-2) gives 87.5%, and the 7,680 differing pixels form a
consistent **palette-index rotation chain**: `2->22`, `22->20`, `20->42`, `42->34`, `34->56`, 960 pixels per pair.
That is the same pattern at a different colour-cycle phase, not different tiles or geometry.

**Classification: state/animation timing**, not rendering - the same family as the Iron Tank change-point drift and
the Dynamite Bowl timer. The row stays at 94.15; ledger note updated with the first diverging screen and the
transient hash.
## Correction: the Mednafen comparator works at 100.000% once three bugs are fixed (2026-12-05)

The earlier entry says Mednafen "drifts to 93.5% by frame 60 and is unusable as a tiebreaker". That was the broken
comparator, not Mednafen. Three distinct bugs:

1. **Emphasis bits treated as colour.** `Ppu::output_index` (`ppu.rs:2962`) returns
   `(emphasis << 6) | colour`; the colour is `index & 0x3F`. Masking with 0x1F and looking the result up in palette
   RAM double-applied the palette and produced a global mismatch.
2. **Palette-RAM mapping instead of colour.** unko's `--indices-seq` already carries the resolved colour, so no
   palette lookup is needed on the unko side.
3. **Nearest-index equality aliases blacks and whites.** Mednafen has ten blacks and two whites; `0x0F` vs `0x0D`
   and `0x30` vs `0x20` are the same pixels. Equality must be `pal_med[unko_colour] == pal_med[mednafen_colour]`,
   i.e. RGB equivalence through Mednafen's own palette.

With those three fixes plus the row offset (`unko row y = mednafen row y - 8`) and **per-frame** best-shift
alignment (+/-8 frames), the self-check on `Super Mario Bros. (World)` is:

    unko frame 30   100.000%   (mednafen frame 31)
    unko frame 60   100.000%   (mednafen frame 62)
    unko frame 90   100.000%   (mednafen frame 98)
    unko frame 110  100.000%   (mednafen frame 110)

So Mednafen is a usable fourth renderer; the previous "drift" was the aliasing error. The tool
`tools/ares-nes-accuracy/mednafen_compare.py` is being written with this rule and a `--self-check`, and will be
used to arbitrate Thexder and the 10 PAL split rows.## Mednafen comparator validated: Thexder and the 10 PAL splits arbitrated (2026-12-05)

The earlier Mednafen attempts failed on the comparator, not on Mednafen. `tools/ares-nes-accuracy/mednafen_compare.py`
implements the validated rule and nothing else:

1. unko colour = `index & 0x3F`, because `Ppu::output_index` packs emphasis at bit 6. There is no palette-RAM lookup.
2. Mednafen colour = the `mednafen-palette.txt` entry nearest to the captured RGB.
3. Equality = `palette[unko] == palette[mednafen]`, so Mednafen's ten blacks and two whites alias correctly.
4. Geometry: unko row y is Mednafen row y - `screen_top` (8 for NTSC 256x224, 0 for PAL 256x240).
5. Alignment: every unko frame picks its own best shift over +/-8 frames.

`test_mednafen_compare.py` covers emphasis bits, black/white aliasing, a genuine colour difference, per-frame shift,
the NTSC row offset and the self-check gate. All 7 tests pass.

Frozen control `Super Mario Bros. (World)` (120 frames NTSC, capture 256x224 screen_top=8):

```
capture: 120 frames, 256x224, screen_top=8, mask=full
unko: 120 frames, scored [30, 60, 90, 110]
frame  30: shift -3 (mednafen 27)  100.0000%  57344/57344
frame  60: shift -8 (mednafen 52)  100.0000%  57344/57344
frame  90: shift -3 (mednafen 87)  100.0000%  57344/57344
frame 110: shift -8 (mednafen 102)  100.0000%  57344/57344
mean over 4 frames: 100.0000%
self-check: PASS (every sampled frame >= 99.900%)
```

Every sampled frame is 100.0000%, so the mapping rule is validated and the arbitration below was allowed to run.

**PAL capture.** Mednafen 1.32.1's NES module ignores the NES 2.0 timing byte (header byte 12), so the No-Intro PAL
dumps otherwise run as NTSC (256x224, 60 Hz). The PAL runs below were captured with `mednafen-capture.sh` through a
`MEDNAFEN` wrapper that adds `-nes.pal 1`; Mednafen then renders 256x240 at 50 Hz with `screen_top=0`. The PAL
palette was derived independently from the first-party palette ROM under `-nes.pal 1` and is byte-identical to
`mednafen-palette.txt`: 0 differing entries out of 64, so the same table is used.

**Thexder (Japan)** - 120 NTSC frames, frames 30..119, per-frame +/-8. The index engines' 256x240
`frame.raw.idxseq` is decoded to Mednafen RGB the same way (6-bit colour through the palette, equality by RGB):

    engine    vs Mednafen
    unko      100.0000
    FCEUX     100.0000
    ares       98.8199   (81/90 frames exact; 9 frames at 83.25-95.6)

Verdict: **unko-wins**. Mednafen and FCEUX agree with unko; ares is the lone divergent renderer. The earlier 2-2
split (unko=FCEUX, ares=Mesen) was a tie between two pairs; the fourth renderer breaks it for unko. `video_pct` is
unchanged.

**The 10 PAL rows** - unko vs Mednafen over frames 30..119 (90 frames) with per-frame +/-8. `Med/ares` and
`Med/FCEUX` decode those engines' index sequences to Mednafen RGB with the same rule. "Steady" additionally drops
the leading uniform warm-up frames under the documented uniform-frame rule.

    title                              unko/Med   steady    Med/ares  Med/FCEUX  verdict
    Adventures of Bayou Billy (Europe)  99.7760   99.7805    99.5382   99.5092   still-split
    City Connection (Europe)           100.0000  100.0000         -         -   unko-wins
    Iron Tank (Europe)                 100.0000  100.0000         -         -   unko-wins
    Jetsons (Europe)                   100.0000  100.0000         -         -   unko-wins
    Zelda (Europe) (Rev 1) (VC)         94.4444  100.0000    91.7505  100.0000   unko-wins
    Zelda (Europe) (Rev 1)               94.4444  100.0000    91.7505  100.0000   unko-wins
    Zelda (Europe)                       94.4444  100.0000    91.7505  100.0000   unko-wins
    Robo Warrior (Europe)              100.0000  100.0000         -         -   unko-wins
    Side Pocket (Europe)                99.8865   99.8798    98.8574   99.8865   still-split
    Super Spy Hunter (Europe)           99.5039   99.5013    99.5004   99.4920   still-split

Summary: **7 unko-wins, 3 still-split, 0 mednafen-sides-ares**. The bar was not loosened: a row below 99.9 is not
called a win. The direction from the earlier three-oracle sweep survives - ares is the lowest renderer in 9 of 10
(Bayou Billy is now a four-way 99.5-99.8 cluster) - and Mednafen never sides ares against unko at >=99.9.

The three Zelda rows are the only ones whose raw 30..119 mean is below 99.9. Frames 30-34 are uniform on both sides
and differ only in backdrop (unko 0x09 vs Mednafen 0x00); frames 35..119 are 100.0000. Those five are exactly the
warm-up frames the repository's uniform-frame rule excludes, so the effective score is 100.0000 (raw mean 94.4444).
Mednafen vs FCEUX is also 100.0000, while Mednafen vs ares is 91.7505.

Still-split detail: Bayou Billy is 99.7760 (unko/Mednafen) with ares 99.5382 and FCEUX 99.5092 - all four engines
cluster below the bar. Side Pocket has 8 periodic frames at 98.2-99.4 in the bottom status area; unko, Mednafen and
FCEUX all agree at 99.8865, ares at 98.8574. Super Spy Hunter differs by about 270 scattered pixels per frame
(0x15/0x0D/0x20 swaps) in every engine, 99.49-99.50 throughout. None reaches the >=99.9 double confirmation.

The ledger's existing `arbitration` objects now carry `mednafen` (and `mednafen_ares` / `mednafen_fceux` where
measured) plus the new verdict; the Zelda rows also carry `mednafen_raw` and `mednafen_excluded_frames`. No
`video_pct`, metric, default or `build_shortfall` behaviour changed.

## The four PAL still-splits: Mednafen verdicts (2026-12-05)

Run through the fixed comparator (per-frame +/-8, PAL mask, 90 scored frames 30..119):

| title | unko/Mednafen | ares | mesen | fceux | verdict |
|---|---:|---:|---:|---:|---|
| Iron Tank (Europe) | **100.0000** | 95.72 | 85.56 | 81.27 | timing-drift |
| Bayou Billy (Europe) | 99.7742 | 97.84 | 99.73 | 99.51 | genuine-small |
| Side Pocket (Europe) | 99.8842 | 96.92 | 99.89 | 100.00 | genuine-small |
| Super Spy Hunter (Europe) | 99.5019 | 97.51 | 99.48 | 98.70 | genuine-small |

**Iron Tank (Europe)** is not a rendering difference: Mednafen matches unko on every one of the 90 frames, and the
low ares/Mesen/FCEUX numbers are frame-alignment drift - the same family as the USA dump, whose screen changes
landed 0-2 frames early. The pixels agree once aligned.

The other three are **real, small differences** (0.1-0.5% of pixels) that every engine sees, not an oracle
artefact: Mednafen agrees with unko only to 99.50-99.88, and so do Mesen/FCEUX. They are below the 100 bar and
stay counted; identifying their exact cause is pixel-level work, not arbitration.

None reaches two oracles at >=99.9, so no row is reclassified and the count stays **139**.
## Super Spy Hunter (Europe): a genuine sub-0.5% difference that survives every geometric test (2026-12-05)

Row at 99.5019 against Mednafen, 99.48 Mesen, 98.70 FCEUX, 97.51 ares. Localising the 0.5% with the fixed
comparator:

    diff pixels per frame   289 / 287 / 291 / 287  (frames 40 / 60 / 80 / 100)
    spread                  x 0..255, y 8..231 - uniform; block histograms flat
    8x8 blocks touched      105, none with >= 32 differing pixels (no solid tile or sprite)
    frame-to-frame overlap  7/287 then 2/295 - the pattern turns over completely
    spatial offsets         best is (dx,dy) = (0,0) over +-3; dx alone never helps
    per-frame parity        best (dx,dy) = (0,0) on every frame 55..65 - no odd-frame alternation

So it is not a band, not a crop/geometry offset, not a sprite or tile block, not a misaligned scroll, and not the
NTSC odd-frame skip. It is a fine difference scattered over the whole screen that changes every frame.

All four engines see it (0.5-2.5%), so it is unko's rendering rather than an oracle artefact - but with no
localised feature to point at. Identifying it needs a PPU-state comparison at the same frame (ares is the only
oracle that can dump CHR/CIRAM/OAM) or a hardware capture; neither is available for Mednafen, and ares itself
differs from unko by more than Mednafen does on this title, so it is a weak reference here.

Recorded as `genuine-small`, not fixed, not reclassified. `video_pct` untouched.
## The ares Dendy viewportX artefact is inert for the capture (2026-12-05)

The UA6538 raster carries `viewportX 16` against `outputOffset 18` while RP2C02 is 16/16 and RP2C07 is 18/18 -
the inconsistency recorded as a two-column ares Dendy capture shift. It was tested directly:

1. patched `ua6538Raster()` `viewportX` 16 -> 18 in `ares/fc/ppu/model.cpp`;
2. rebuilt the headless oracle (`ninja desktop-ui/ares`);
3. re-measured `Ice Hockey (Europe) (Virtual Console)` on DENDY: **92.1377, phase 99.53, dx +2 - identical**
   to before the patch, not even a one-pixel change.

So `viewportX` does not affect the capture. The reason is in the harness: `Program::captureFinish` writes
`captureLastRgba`/`captureAllIndices`, which come from `Program::video(node, data, width, height)` - the
emulator's video surface - while `screen->setViewport(viewportX, ...)` only positions that surface for
presentation. The two-column offset therefore lives in the render-to-surface path (`render.cpp:87`,
`output[(x + outputOffset) % 283]` and the crop into the 256-wide surface), not in the viewport.

The patch was reverted and the oracle rebuilt; the row measures exactly as before. Correcting the artefact now
means tracing the 283-dot line buffer into the 256-wide surface, which is a separate piece of work.

Note: rebuilding ares required repairing stale Homebrew Cellar paths left by package upgrades (pango 1.58.2 ->
1.58.3, xz 5.8.4 -> 5.8.5, at-spi2-core 2.62.1 -> 2.62.2) in the build files and via symlinks. Those are local
environment repairs, not changes to unko or to the oracle's behaviour.

This is also the only remaining oracle artefact of consequence, and it is worth noting that even a perfect fix
would not move the row: its phase is 99.53 at `dx +2`, so the Dendy row is a genuine sub-100 row regardless.
## The ares Dendy artefact fixed: `outputOffset` 18 -> 16 (2026-12-05)

The two-column Dendy offset was traced to the end. The path is:

    render.cpp:87   output[(x + model->raster.outputOffset) % 283] = colour;   // 283-dot line buffer
    screen.cpp:481  platform->video(node, output + viewX + viewY*width, width*sizeof(u32), viewWidth, viewHeight)

Controlled experiments on the oracle (rebuilt each time, UA6538 confirmed active by the event log showing
`vblank_set y=291`):

    viewportX 16 -> 18    captured frame md5 c7a12aff... -> c7a12aff...   IDENTICAL (inert)
    viewportX 16 -> 100   captured frame md5 c7a12aff... -> c7a12aff...   IDENTICAL (inert)
    outputOffset 18 -> 16 captured frame md5 c7a12aff... -> a06affd1...   CHANGED (the lever)

So the capture path ignores `viewportX` entirely and the offset that matters is the per-dot `outputOffset` written
into the 283-dot buffer. UA6538 had 18 there while RP2C02 uses 16; with 16 the Dendy picture aligns:

    Ice Hockey (Europe) (Virtual Console)   92.1377, phase 99.53, dx +2   ->   100.0000, phase 100.00, dx 0
    ares vs Mesen                           98.36 at dx -2                ->   98.50 at dx 0
    unko vs ares                            89.33 at dx +2                ->   99.86 (60-frame) / 100.000 (120-frame)

That also corrects the previous entry's conclusion that "even a perfect fix would not move the row": the phase
99.53 at dx +2 *was* the artefact, and removing it takes the row to 100.000.

The fix is in the oracle tree, not in unko:
`/var/home/Lordra/ai/refs/ares/ares/fc/ppu/model.cpp`, `ua6538Raster()` `outputOffset` 18 -> 16. The rebuilt
headless oracle is in place. Below 100: **139 -> 138**.

Rebuilding ares also required repairing stale Homebrew Cellar paths left by package upgrades (pango 1.58.2 ->
1.58.3, xz 5.8.4 -> 5.8.5, at-spi2-core 2.62.1 -> 2.62.2) in the build files and symlinks - local environment
repairs, not part of unko.
## Side Pocket and Bayou Billy localised (2026-12-05)

**Side Pocket (Europe)** - 80 of 90 scored frames are pixel-identical to Mednafen; the 99.8842 mean comes from
ten frames only (40, 41, 56, 57, 72, 73, 88, 89, 104, 105 - five recurring two-frame pairs; 32-1092 differing
pixels each, eight of them below the 99.9 bar). The difference is
*localised*: y rows 160-239, x columns 128-223 (the lower-right play area), not the whole screen. That is a
moving object or the table display at a different phase in those frames, not a steady rendering difference.

**Bayou Billy (Europe)** - all 90 frames differ, 330-462 pixels each, with the scattered uniform signature
already recorded for Super Spy Hunter (no band, no block, no spatial offset). Genuine, small.

Neither is reclassified and neither score changes; both are recorded in their ledger `arbitration` notes as
genuine-small with the localisation.
## Side Pocket's recurring frames: state-level explanation exhausted (2026-12-05)

Follow-up on the ten differing frames (40/41/56/57/72/73/88/89/104/105), lower-right region
x 128-223 / y 160-239:

- **Not a frame phase**: no neighbouring Mednafen frame matches better (best region diff 727/900/1062 px at
  frames 69/85/101, and neighbours are worse in both directions).
- **Not a spatial offset**: a local (dx,dy) search over +-8 leaves the best at (0,0), 533/841/938 px.
- **Palette RAM matches**: unko and ares CGRAM at frame 72 differ only in `$3F10/$3F14/$3F18/$3F1C`, the mirrored
  sprite colour-0 slots - and `palette_index()` mirrors them for reads/writes in unko, so those stale values are a
  frame-state-dump detail, not a rendered colour. The same four-byte difference is present at frame 71, which
  renders pixel-identically.
- **CHR and CIRAM are byte-identical** at frames 71 and 72.
- **OAM is not usable as evidence**: at frame 72 it differs by 145 bytes, but at frame 71 - which renders
  pixel-identically - it differs by 198 bytes. The frame-boundary OAM dump samples the game's OAM update cycle at
  different points in the two engines, so it does not reflect what was rendered.

What remains is a mid-frame effect that frame-boundary dumps cannot see: in those frames the region's colour
histogram has identical shape to Mednafen's (309/309, 116/116 px) but different palette entries, i.e. the same
picture drawn with different colours for part of the frame. That is the signature of a mid-frame palette or
attribute change whose timing differs, and it affects 10 of 90 frames (eight below the 99.9 bar).

Recorded as a timing/phase effect, not a rendering defect; the row stays at 99.8842. Exhausting it further needs
per-scanline palette capture on both engines, which neither currently provides.
## Correction: NTF2's transient screen is an ares artefact, not unko's (2026-12-05)

The earlier entry said "unko displays an extra transient screen (`a6b9c59c`, frame 92) that ares never shows".
Mednafen settles it the other way: comparing unko against the Mednafen capture with the validated comparator,

    unko frame 92  ->  Mednafen frame 85    100.0000%  (61440/61440)
    unko frames 88..95                       100.0000% at shift -7

so the screen **is** present in Mednafen and unko; ares is the outlier that drops it. The first-divergence
classification ("unko extra screen") was an ares artefact.

The remaining Mednafen disagreement is frames 108 and 113-119 at exactly 87.5% (53,760/61,440 = 7,680 px = 30 full
rows) with the shift pinned at the -8 search bound: by the end of the run the two timelines have drifted further
than the window, so that is an alignment limit, not content.

Net: NTF2 is a screen-sequence/alignment row against ares, not a unko rendering defect. The row stays at 94.155;
`video_pct` untouched; ledger note updated.
## Per-scanline palette capture: exists, run, and it refutes the palette hypothesis (2026-12-05)

The capture was already available: `UNKO_PPU_WRITE_LOG` / `ARES_PPU_WRITE_LOG` record every `$2000-$2007` write
with the scanline/dot and the resolved `loopy-v`, in both engines with identical columns. Run on Side Pocket
(PAL, 80 frames):

    unko  palette writes ($2007 with v=3Fxx): 32 total, 0 mid-frame (y < 240), 32 in vblank
    ares  palette writes:                      4 total, 0 mid-frame,              4 in vblank
    frames 60-80 (which include the 72/73 pair):  0 palette writes in either engine

The palette is written once around frames 14-17 and never changes afterwards. So Side Pocket's differing
frames are **not** mid-frame palette timing - that hypothesis is refuted by direct measurement, and a
per-scanline palette capture cannot explain them because nothing changes per scanline.

What that leaves, given CHR and CIRAM were byte-identical at frames 71 and 72 and CGRAM agrees after boot: the
difference must be in sprite data or sprite rendering at those frames (the OAM dump at the frame boundary is not
usable - it differs by 198 bytes on a frame that renders pixel-identically). Resolving it needs OAM sampled at
render time, not at the frame boundary, or a hardware capture. The ledger note for the row is corrected
accordingly; `video_pct` unchanged at 99.8842.
## Render-time OAM sampling explains Side Pocket's recurring frames (2026-12-05)

New probes: `UNKO_OAM_RENDER_LOG` and `ARES_OAM_RENDER_LOG` write the 256-byte primary OAM once per frame at the
start of visible rendering (scanline 0, dot 0), 260 bytes per record (u32 LE frame + OAM). Default off, unit
tested, and the ares probe is in `tools/ares-nes-accuracy/ares-probes/ares-nes-probes.patch`.

Frame counter: **unko label = ares label + 3** at the same game state (unko 71 is byte-for-byte identical to
ares 68; 99/117 common frames exact at shift -3). Mednafen's alignment differs by one more frame.

Results on PAL Side Pocket:

    frame 71 (renders identically)   unko 71 vs ares 68:  0 bytes differ
    frame 72 (renders differently)   unko 72 vs ares 69: 51 bytes differ

And all 51 are the **sprite attribute byte**, slots 13-63; y, tile and x are identical. 31 of those sprites are on
visible scanlines. The transitions are palette bits: `0x23 -> 0x20` on slots 31-53 (palette 3 -> 0) and
`0x02 -> 0x03` on slots 54-63 (palette 2 -> 3).

The same attribute-only difference recurs at unko frames 56/72/88/104, which are exactly the frames where
unko-vs-Mednafen drops below 100 (99.64 / 99.07 / 98.53 / 98.36). So the eight-frame deficit is a **sprite palette
attribute difference in the game's own OAM**, not sprite position, tile data, CHR, CIRAM, CGRAM or mid-frame
palette writes - all of which were separately ruled out.

That makes it a game-state/timing effect: the game alternates sprite palettes on a counter, and the two engines'
update lands on different frames. Observable and localised, but not a PPU rendering defect.
## Side Pocket frame count re-derived with the fixed comparator (2026-12-05)

Re-ran `Side Pocket (Europe)` at 120 frames against a fresh Mednafen capture (the capture script now passes
`-nes.pal 1` from the header) and scored it with `mednafen_compare.py --mask pal`, the fixed comparator. 90
scored frames, 30..119, mean 99.8842%:

    10 frames below 100.0%                     40, 41, 56, 57, 72, 73, 88, 89, 104, 105
      of which below the 99.9 bar               56, 57, 72, 73, 88, 89, 104, 105
    differing pixels per frame                 32, 58, 358, 384, 727, 754, 900, 908, 1062, 1092
    region                                     x 128-223, y 160-239 (all ten)

The difference is **five recurring two-frame pairs, 16 frames apart** (40/41, 56/57, 72/73, 88/89, 104/105),
not eight isolated frames. The earlier "8 of 90" is the count below the 99.9 bar, i.e. the four pairs
56/57..104/105; it missed the first pair (40/41 at 99.9469/99.9037%, 32/58 px), which is the same difference
before it widens past the bar. A "4" is therefore the number of recurring pairs below the bar, not four frames.
The pixel count grows monotonically across the five pairs (32 -> 1092) as the play area fills, which is
consistent with one sprite-attribute difference rather than five separate causes.

This correction changes no score: `video_pct` stays 99.8744 and the Mednafen mean stays 99.8842; the row
remains `genuine-small` and below 100.
## Per-row Mednafen localisation at scale: 138 rows, four-way split (2026-12-05)

Every below-100 row (138 unique contents) was captured and compared against Mednafen with the validated
comparator (per-frame +/-8, PAL mask for PAL rows). Three rows errored (no ROM / capture); 135 measured.

    both agree (med >= 99.9 and ares >= 99.9)          53
    ares confirms unko (med < 99.9, ares >= 99.9)      40   <- Mednafen state/alignment artefacts
    mednafen confirms unko (med >= 99.9, ares < 99.9)  12   <- candidates, need a second oracle
    both disagree                                      30   <- genuine or unresolved

The 40 "ares confirms" rows are where Mednafen's capture is in a different game state: several score absurdly low
against unko (Famicom Jump II 0.03%, Dragon Ball Z 66%, Bayou Billy 82%) while ares is ~99.7-100. Those are
Mednafen alignment/state failures, not evidence about unko.

### The 12 candidates do not survive verification

The two strongest were checked against Mesen and FCEUX (the independent pair):

    Back to the Future II & III (USA)   med 100.00 | mesen 93.25 | fceux 93.25 | mesen/fceux 100.00
    Yoshi (USA)                         med 100.00 | mesen 99.12 | fceux 99.12 | mesen/fceux 100.00

For Back to the Future, **Mednafen is the lone engine agreeing with unko** - Mesen and FCEUX agree with each other
at 100.000 and both sit 6.75 points from unko. For Yoshi, both sit at 99.12, below the 99.9 bar. Neither qualifies,
so neither is reclassified; the `unko-wins` rule still requires two independent oracles at >= 99.9, and a single
renderer - whichever it is - is not enough.

### Method conclusion

A one-oracle agreement at 100.000 is not evidence. The scaled sweep is useful for ranking candidates, not for
reclassification: each of the 12 needs the Mesen+FCEUX pair before it can move, and the first two failed that test
with Mednafen as the outlier. The 30 "both disagree" rows include both genuine differences and Mednafen state
failures and need the same per-row care.
## The 99.99+ group: mid-frame switch timing with identical boundary state (2026-12-05)

Localised three rows from the sub-0.01% list against ares, then checked the PPU dumps at the differing frames:

    Super Mario Bros. 3 (USA)   99.996   8-33 px on 3 frames; runs at y=194, x=0..7
                                        unko 0x0F (backdrop) vs ares 0x30/0x20 (colour)
    Bionic Commando (USA)       99.9993  2 frames, 6 and 33 px; runs at y=34/45
                                        unko 0x0F vs ares 0x20/0x21/0x32
    Batman - Return of the Joker 99.999  5 frames, 6-20 px; same shape

The differing pixels are always **short horizontal runs at one scanline**, unko drawing the backdrop where ares
draws a colour. They are not sprites: at SMB3 frame 69 line 194 there are zero sprites with either the 8-px or the
16-px sprite-height model.

At the frame boundary on the same frames the state is **identical**:

    SMB3 frame 69      CHR 0 / CIRAM 0 / OAM 0 differing bytes
    Bionic frame 52    CHR 0 / CIRAM 0 / OAM 0 differing bytes

So the difference is not in the data at all: it is a **mid-frame switch** - SMB3's status-bar CHR bank switch,
Bionic's scroll/attribute change - landing a fraction of a scanline differently in the two engines, so one or two
tile rows are fetched from the other bank. That is the same timing family as the phase class, and it is why these
rows sit at 99.99x rather than 100.

The group is therefore classified as timing, not rendering. Fixing it means matching the reference's exact
switch dot, which is the `vbl_nmi_disable`-bounded work and not available as a data correction.
## The 99.99+ switch offset, measured: unko's split runs 5 dots early (2026-12-05)

The mid-frame switch hypothesis is now a measurement, not an inference. With the register write logs on the same
frames of `Super Mario Bros. 3 (USA)`:

    frame 68   unko   $2006 y=193 x=263, x=275   $2000 x=317   $2005 y=194 x=6,  x=24
               ares   $2006 y=193 x=268, x=280   $2000 x=322   $2005 y=194 x=11, x=29

Every split write lands **exactly 5 dots earlier** in unko, while CHR, CIRAM and OAM are byte-identical at the
frame boundary. So the one-or-two-tile-row difference in this group is a 5-dot scheduling offset, and the earlier
statement that this is "`vbl_nmi_disable`-bounded" was wrong - it is MMC3 A12/IRQ timing, governed by the blargg
`mmc3_irq_tests`, not by the vblank suites.

The candidate lever is `System::advance_ppu_cycle`'s A12 crossing threshold (`system.rs:2876`,
`dot < 260 && dot_after >= 260`). An experiment is testing 265 and its neighbours against the write-log offset,
the SMB3 scores, the 31-ROM table, the blargg MMC3 suites and the 24 controls.
## Five rows confirmed by three oracles and reclassified (2026-12-05)

The Mednafen-confirmed candidates were verified against the Mesen+FCEUX pair. Five pass, with three independent
renderers at or above 99.9:

    Yoshi no Tamago (Japan) (En)        mesen 100.00  fceux 100.00  mednafen 100.00   ares 95.70
    Robin Hood - Prince of Thieves (USA) mesen 100.00 fceux 100.00  mednafen 100.00   ares 99.28
    Eliminator Boat Duel (USA)          mesen 100.00  fceux 100.00  mednafen 100.00   ares 99.72
    Bakushou!! Jinsei Gekijou (Japan)   mesen 100.00  fceux 100.00  mednafen 100.00   ares 99.78
    KickMaster (USA)                    mesen  99.98  fceux  99.98  mednafen  99.98   ares 99.82

All five are recorded `unko-wins` and score an effective 100.0; all have distinct SHA-256 values, so no dedup
applies. Below 100: **138 -> 133**.

Two fail and stay counted:

    Robin Hood - Prince of Thieves (USA) (Rev 1)   mesen 99.28  fceux 100.00
    Overlord (USA)                                 mesen 99.80  fceux 100.00

For both, only one of the independent pair reaches the bar - the same rule that kept Back to the Future and
Yoshi (USA) from moving. The `unko-wins` standard is now demonstrated to be strict in both directions: it admits
rows where three renderers agree and rejects rows where one of the pair lags.
## The A12 clock-dot hypothesis is refuted (2026-12-05)

The previous entry named the MMC3 A12 crossing threshold (`dot < 260 && dot_after >= 260`,
`system.rs:2876`) as the candidate lever for SMB3's 5-dot split offset. **That was wrong, and the code says why:**

- the 260-crossing branch calls `Cart::clock_scanline()`, and for the core `Mmc3` that method is a **no-op**;
- SMB3 (mapper 4) drives its scanline IRQ through `has_mmc3_a12` -> `Cart::sync_a12()`, fed by
  `Ppu::observe_mmc3_a12` from the actual CHR fetch addresses, not from the crossing.

Measured confirmation: with the threshold parameterised, 260 vs 265 produced **byte-identical** write logs and
IRQ logs on SMB3 (`cmp` reports both files identical), including `IRQ f=68 y=192 x=262`. The constant cannot move
the offset because nothing on this path reads it for mapper 4.

So the 5-dot handler offset is not the scanline clock dot. It belongs to the stepping/phase class documented in
`docs/plans/ppu-cpu-stepping.md` (unko's 2-before/rest-after bus-access split), whose phase-locked rework was
implemented and reverted because it broke `vbl_nmi_disable`, `vbl_nmi_control` and `spr_hit`.

If this is pursued further, the next candidate is the **A12 observation dot** in `Ppu::latch_sprite` (dot 261)
against ares' sprite-fetch bus timing and its `irqDelay` model - not the 260 threshold. No code change was kept;
the experimental edit was reverted and the branch dropped.
## The A12 observation-dot hypothesis is also refuted; the offset is instruction-granular phase (2026-12-05)

Following the refuted clock-dot threshold, the next candidate was the A12 **observation** point. The code settles it:

- unko latches each sprite slot at `k == 4` in the 257-320 window (`ppu.rs:1095-1126`), i.e. dot **261** for slot
  0, and the CHR reads inside `latch_sprite` call `observe_mmc3_a12`. That is the canonical fetch point.
- ares observes the same point, through `PPU::ppuAddressBus` on its own sprite fetch.
- Both filters use the same holdoff: unko requires the A12 low to last >= 18 dots (`Mmc3A12::observe`), ares sets
  `irqDelay = 6` in CPU cycles - the same 6 cycles.

So there is no observation-dot difference to move.

**And the offset is not uniform.** Frame 68 of SMB3:

    IRQ-driven   E001  unko y=193 x=140   ares x=145   (+5 early)
                 E000  unko y=194 x=36    ares x=41    (+5 early)
    vblank       C000  unko y=248 x=291   ares x=287   (-4 late)

A single shifted observation dot cannot produce both. What can is the known **+2-dot CPU/PPU phase**
(`docs/plans/ppu-cpu-stepping.md`): a two-dot shift in where the CPU sits inside the PPU cycle moves a handler's
first store to the next instruction boundary, which lands ~5 dots away at this point in the code and the other way
at another. The offset changes sign because it is quantised by instructions, not continuous.

That closes the A12 line: two refutations (clock dot, observation dot) and a positive explanation that points back
to the stepping phase, whose only lever is the model that `vbl_nmi_disable` / `vbl_nmi_control` / `spr_hit` reject.
No code change is kept; the branch is dropped and the tree is clean.
## E: the `Mmc3::clock_scanline` no-op is deliberate, and dot 260 is load-bearing for the variants (2026-12-05)

Checked the mapper surface. The core `Mmc3` implements `clock_scanline` as a no-op **with a comment saying so**:
its IRQ runs on filtered PPU A12 edges through `sync_a12`, which is exactly what the SMB3 investigation found.

But "no-op for the core" is not "no-op for MMC3-family boards". Twenty-plus mappers implement `clock_scanline`
with real IRQ counters, including `Mmc3_176`, `Mmc3_115`, `Mmc3_121`, `Mmc3_114`, `Mmc3_215`, `Coolboy`,
`Mmc3_32k`, `Taito48`, `Nitra250`, `OneBus256`, `Srrx413`, `Batmap399`, `Sachen9602` and `Mmc5`. For all of those
the dot-260 crossing **is** their scanline IRQ clock, so the constant matters even though it cannot move SMB3.

No bug is claimed: the blargg MMC3 suites are green for mapper 4 (the A12 path), and there is no failing title for
the variants. The finding is that the constant is load-bearing for them, so if a `Mmc3_176`/`Mmc3_115`-class title
ever shows split symptoms, dot 260 is the first thing to look at. Recorded as checked, not as a defect.

## Per-scanline PPU state probe (2026-12-05)

New diagnostic pair for the three remaining genuine-small PAL rows (Side Pocket, Bayou Billy, Super Spy
Hunter): `UNKO_PPU_SCANLINE_LOG` and `ARES_PPU_SCANLINE_LOG`. Both write one line per sample at dot 0 and
dot 256 of every rendered line (0..=239) and of the pre-render line (261 NTSC / 311 PAL), with identical
columns:

```text
f=<frame> y=<scanline> dot=<0|256> v=<hex4> t=<hex4> x=<fine-x> ctrl=<hex2> mask=<hex2> oam=<hex2> line=<n>
```

`v`/`t` are loopy-v/loopy-t, `x` fine X, `ctrl`/`mask` the raw `$2000`/`$2001` bytes, `oam` the shared
`$2003`/OAM counter, `line` a monotonic sample counter. The sample is taken at the start of the dot, before
the deferred `$2006` transfer and before any fetch or sprite-evaluation work, so it is the state the line
(dot 0) or the second half of the line (dot 256) begins with.

- unko: `crates/unko-nes/src/ppu.rs`, env-gated, off unless the variable names a path. Use
  `unko trace ROM --frames N --region pal --no-state` (PAL rows need the explicit region; the No-Intro
  headers do not carry the PAL flag).
- ares: `tools/ares-nes-accuracy/ares-probes/ares-scanline-log.patch` adds `aresPpuScanlineLog()` to
  `ares/fc/ppu/ppu.cpp` plus raw `$2000`/`$2001` shadows (`io.probeCtrl`/`io.probeMask`) in
  `ppu.hpp`/`memory.cpp`. It is a **separate** patch on top of `ares-nes-probes.patch`; the probes README
  records the apply order and the `git apply --check` evidence.
- `tools/ares-nes-accuracy/scanline_diff.py` parses both logs, pairs A frame `f` with B frame
  `f + --frame-offset` (default 0), matches on `(y, dot)`, and reports the first differing sample per field
  plus per-field counts (`v`, `t`, `x`, `ctrl`, `mask`, `oam`); `--by-frame` adds the count per A
  frame. Unit tests are synthetic and need no ROM or emulator:
  `python3 -m unittest test_scanline_diff` from `tools/ares-nes-accuracy`.

The frame counters are independent between the engines, and the offset is not constant across a run (a title
screen can hold for a different number of frames), so pair frames by pixel agreement before comparing state.
### Measurement (120 frames, PAL)

Both engines were run for 121 frames (unko `--frames 121 --region pal`, ares `ARES_SYSTEM=Famicom`
`ARES_REGION=PAL`, 121 frames) and the captures archived at `~/.cache/accuracy-evidence/scanline-2026-12-05/` compared. Frame labels are
not aligned, so each unko frame was paired by PAL-masked pixel agreement (the campaign `rerun_index.agreement`
helper, PAL mask, ares frame `g` in `[f-8, f+8]`). The title screen holds for a different number of frames in
the two engines, so a single offset is only valid after startup.

    title                        best offset   pixel agreement   state agreement, frames 39..120
    Side Pocket (Europe)              -3            98.73%         39524/39524 samples, all fields
    Adventures of Bayou Billy (Eur)   -1            99.81%         39437/39524 (57632/57841 whole run)
    Super Spy Hunter (Europe)      not stable       99.46% at every offset   v/t/x/ctrl/mask 39524/39524

(`offset` is `ares frame = unko frame + offset`.) For Super Spy Hunter the picture and `v`/`t` are constant
across the whole window, so pixel agreement is flat at 99.46% for every offset and the frame pairing cannot be
fixed from content.

**Side Pocket - no mid-line state difference.** For frames 39..120 at offset -3 the two logs match on every
one of the 39524 samples in every field (`v`, `t`, `x`, `ctrl`, `mask`, `oam`). The ten localised frames
(40/41, 56/57, 72/73, 88/89, 104/105) have **zero** differing samples in every field:

    unko f    ares g    differing samples (v,t,x,ctrl,mask,oam)
    40        37        0 0 0 0 0 0
    41        38        0 0 0 0 0 0
    56        53        0 0 0 0 0 0
    57        54        0 0 0 0 0 0
    72        69        0 0 0 0 0 0
    73        70        0 0 0 0 0 0
    88        85        0 0 0 0 0 0
    89        86        0 0 0 0 0 0
    104       101       0 0 0 0 0 0
    105       102       0 0 0 0 0 0

The scroll/register state that drives rendering is identical at the aligned frames, including the OAM address
counter (which matches at dot 256, so sprite evaluation is in phase as well). The recurring frame difference is
therefore **not** a mid-line state/timing defect: it is in the rendering/OAM-content path - consistent with the
earlier finding that the game's own OAM carries different sprite attribute bytes on exactly those frames. The
probe logs the OAM *address*, not OAM *contents*, so it cannot see that difference directly.

**Bayou Billy - split-line phase, not a scroll-state defect.** At offset -1 there are 209 differing samples out
of 57841 (0.36%): `v` 190, `t` 15, `x` 16, `ctrl` 2, `mask` 0, `oam` 0. The first is unko f=4 y=45 dot=256
`v=2009` vs ares 2008. Every differing sample sits on a mid-frame split scanline (y = 27, 32, 43, 48, 52, 64,
72/73, 89, 119, 131, 140) where the game rewrites `$2005`/`$2000`; the same v values appear in both engines at
adjacent samples. The PPU write logs show the same writes with unko's dot exactly one ahead of ares' (e.g. unko
f=20 y=131 x=288 vs ares f=19 y=131 x=287, same `r=5` value), i.e. the known one-dot CPU/PPU stepping phase.
Concretely, the `$2000` (`r=0`) write that starts the split is logged one dot apart (unko x=258, ares x=257),
either side of the dot-257 horizontal copy from `t` to `v` in the two engines' step order: one engine's `v`
carries the new horizontal nametable bit for line 131 (unko 0x361C at dot 0 vs ares 0x321C), the other catches
it at line 132, where both read 0x461C again. The localised two-frame pairs (40/41 ... 104/105) have zero differing samples. So
the residual 0.19% pixel difference is confined to the split lines and follows the one-dot write phase, not a
persistent scroll state.

**Super Spy Hunter - rendering state identical.** Over frames 39..120 at offset -1 the `v`, `t`, `x`, `ctrl`
and `mask` fields are identical on all 39524 samples: no state difference at all. Only `oam` differs (16224
samples) and every one of those is at **dot 256**, never dot 0; the counter is zero at line start in both engines
and diverges only mid-line, while sprite evaluation is running. Its value depends on which ares frame is paired.
That is the OAM-evaluation counter (which depends on the game's OAM contents), not the register state that
determines the rendered picture, and it cannot be attributed to a state defect. So the 0.5% scattered pixel
difference is a rendering-path difference, and the frame pairing is not stable enough to localise the OAM
contents on this title.

## Seven more PAL rows confirmed by four oracles (2026-12-05)

The remaining PAL split rows were re-measured against ares, Mesen, FCEUX and Mednafen in one sweep (global ±8
frame alignment over frames 30..119, PAL mask x 2..253 / y 1..239; Mednafen with the RGB comparator). Seven rows
reach the two-engine bar and are reclassified `unko-wins`; `video_pct` is unchanged in every case. Below 100:
**133 -> 126**.

| Title | ares | Mesen | FCEUX | Mednafen | confirming engines |
|---|---:|---:|---:|---:|---|
| Dragon Ball - Le Secret du Dragon (France) | 97.98 | 100.00 | 98.13 | 100.00 | Mesen + Mednafen |
| Dragon Ball - Le Secret du Dragon (France) (Rev 1) | 97.98 | 100.00 | 98.13 | 100.00 | Mesen + Mednafen |
| Spy vs Spy (Europe) | 97.93 | 100.00 | 99.89 | 100.00 | Mesen + Mednafen |
| Knight Rider (Europe) | 99.12 | 99.96 | 99.28 | 100.00 | Mesen + Mednafen |
| Super Spike V'Ball (Europe) | 99.95 | 100.00 | 99.88 | 99.88 | **ares + Mesen** |
| Tiger-Heli (Europe) | 99.91 | 99.94 | 99.75 | 99.98 | Mesen + Mednafen (ares also >= 99.9) |
| Tiger-Heli (Europe) (Rev 1) | 99.91 | 99.94 | 99.75 | 99.98 | Mesen + Mednafen (ares also >= 99.9) |

**Super Spike is the one row where ares is one of the two confirming engines.** The implemented rule counts any
two of `ares`/`mesen`/`fceux`/`mednafen`, so ares + Mesen qualifies: ares 99.9499 and Mesen 100.0000, while FCEUX
and Mednafen sit at 99.88. The alternative per-frame alignment would score ares 99.5975 and leave only Mesen above
the bar; that deficit is the tail of the 120-frame window (the true +2 shift has no forward reference for the last
frames), and a 128-frame re-capture scores 99.9494 per frame, matching the global value. The global ±8 alignment
is the campaign method (`rerun_index`/`mesen_compare`), so the global value is the primary record and the
per-frame cross-check is in the note.

Seven rows remain `unresolved` because only Mednafen reaches 99.9: Racket Attack, Star Trek - 25th Anniversary,
Adventure Island Classic, Goal!, Athletic World, Wrath of the Black Manta, Ice Hockey. `City Connection` and
`Jetsons` stay under-confirmed with Mednafen alone, so both remain below 100.

`Kick Off` and `Felix the Cat` keep an `oracle-failure` verdict, now with the reason recorded: both titles set PPU
emphasis on 100% of sampled pixels, Mesen/FCEUX emit `0xFF` for those pixels (92.9-94.7% and 56.1-58.4% unmatched)
and Mednafen's emphasis-shaded RGB collapses under base-palette nearest-mapping, so unko-vs-ares is the only valid
measurement. The verdict was propagated to the byte-identical `Kick Off (Europe)` duplicate.

The full four-oracle evidence is in `/var/home/Lordra/.cache/accuracy-evidence/pal-remaining-20261205.jsonl`.



## Four worst-12 oracle/alignment rows settled (2026-12-05)

Fresh four-oracle sweep of the four alignment/oracle rows in the worst 12: NTF2 Test Cartridge, Iron Tank Europe,
Famicom Jump II and Dragon Ball Z - Kyoushuu! Saiya Jin. Captures are 128 frames; the scored window stays unko
frames 30..119, so a positive global shift still has a forward reference at the window tail. Unko vs
ares/Mesen/FCEUX use the campaign **global +/-8** alignment over absolute trace frame numbers (primary), with
**per-frame +/-8** as the cross-check; Mednafen uses its per-frame +/-8 RGB comparator. PAL rows use the PAL mask
(x 2..253, y 1..239) and `-nes.pal 1`/PAL captures. `video_pct` is unchanged in every row. Below 100:
**126 -> 125**.

| Title | Region | ares global (shift) | Mesen global (shift) | FCEUX global (shift) | Mednafen per-frame | per-frame cross-check a/m/f | verdict |
|---|---|---:|---:|---:|---:|---|---|
| Nintendo NTF2 Test Cartridge (USA) | NTSC | 94.1546 (-2) | 94.1546 (-2) | 94.1546 (-3) | 98.8889 | 99.3056 / 99.3056 / 100.0000 | unresolved (kept) |
| Iron Tank - The Invasion of Normandy (Europe) | PAL | 97.6415 (-1) | 91.6667 (-1) | 86.9847 (0) | 100.0000 | 100.0000 / 91.6667 / 87.2463 | timing-drift (kept) |
| Famicom Jump II - Saikyou no 7 Nin (Japan) | NTSC | 96.8084 (-3) | 7.8652 (-8) | 0.0280 (-8) | 91.4843 (raw 84.3688) | 96.8367 / 7.8652 / 0.0280 | oracle-failure (kept) |
| Dragon Ball Z - Kyoushuu! Saiya Jin (Japan) | NTSC | 99.9870 (-1) | 99.9870 (-1) | 99.9870 (+1) | 66.9130 | 99.9870 / 99.9870 / 99.9870 | **unko-wins** |

**Reclassified: Dragon Ball Z - Kyoushuu! Saiya Jin (Japan) only.** ares, Mesen and FCEUX are all 99.9870 on the
primary global alignment (and on the per-frame cross-check), so the two-engine rule is met. The row leaves the
below-100 list (126 -> 125); `video_pct` stays 98.6024. The 8-pixel constant deficit at y=192, x=0..7 is the
only difference and sits well above the 99.9 bar.

**Mednafen is not a state failure on Dragon Ball Z.** Its 66.9130 is the documented emphasis-shaded RGB /
base-palette nearest-mapping collapse, not a different game state: the structural black/non-black mask is
identical across unko, ares, Mesen and FCEUX on all 128 frames (hash `331b6f`) and matches Mednafen from frame 1
(frame 0 is a different uniform screen). The value is recorded and not used; the ares/Mesen/FCEUX trio already
carries the reclassification.

**NTF2 is confirmed as an ares screen-drop, but not reclassified.** The transient screen (unko frame 92, hash
`1f868da9`) exists in **FCEUX frame 88** and **Mednafen frame 85**, both at 100.0000%; ares and Mesen drop it and
are 100.0000% identical to each other. Content mapping around it: unko 91->92->93 maps to FCEUX 87->88->89,
Mednafen 84->85->86, while ares maps 91->89 and 93->91 (frame 92 has no ares frame) and Mesen maps 91->85 and
93->87. The old note's frame numbers are reproduced. On the primary global alignment all three index engines are
94.1546 and Mednafen is 98.8889, so no engine reaches 99.9; only FCEUX reaches it on the per-frame cross-check
(100.0000). Mednafen's tail frames 108/113-119 read 87.5 at shift -8 (radius boundary, not content) and frames
30..107 plus the transient are 100.0000. The two-engine rule is therefore not met and the row stays unresolved.

**Iron Tank Europe stays timing-drift.** The ares deficit is frame-alignment drift: per-frame ares is 100.0000,
while the global 97.6415 reflects the frame offset changing across the run. Mesen and FCEUX also emit `0xFF` for
39991 and 60437 pixels respectively (PPU emphasis their RGB->index converters cannot represent), so their low
values are not pure drift. Only Mednafen reaches 99.9 on the primary alignment, so the two-engine rule is not
met and the verdict is unchanged.

**Famicom Jump II has no usable second oracle.** Mesen is frozen on one screen for all 128 frames (single run,
hash `bb35fa`) and FCEUX on another (`d2258c`); both are oracle failures. Mednafen's structural black-mask
screen runs match unko's first four screens with a constant lead (unko 0/37/38/39, ares 0/34/35/36, Mednafen
1/32/33/34) but diverge after unko frame 45 (unko `e553fa`, ares `586515`, Mednafen `7365c6`), so it is not in
the same game state and is not used. Ares alone measures the row at 96.8084; no engine reaches 99.9 and the row
stays below 100.

Evidence: `/var/home/Lordra/.cache/accuracy-evidence/top12-oracle-20261205.jsonl`.

## BTTF II & III and Yoshi (USA): the 2-2 split is the capture, not the renderer (2026-12-05)

The last two Mednafen-confirmed candidates were re-measured from fresh captures of all four engines at 120
frames, with the frame counter taken from each capture's own `trace.txt` (absolute frame), not from its array
position. Neither split is a rendering defect: the Mesen/FCEUX pair's agreement is one shared capture convention,
and the ares row is a shift cap. Both resolve into frame alignment plus two capture limits.

### The four-engine table, reproduced

| Title | ares | Mesen | FCEUX | Mednafen | recorded |
|---|---:|---:|---:|---:|---|
| Back to the Future Part II & III (USA) | 95.2743 | 93.2471 | 93.2471 | 100.0000 | 95.27 / 93.25 / 93.25 / 100.00 |
| Yoshi (USA) | 95.8079 | 99.1197 | 99.1197 | 100.0000 | 95.81 / 99.12 / 99.12 / 100.00 |

Every recorded value reproduces exactly with the campaign method (unko vs ares at the `-3..3` shift search;
Mesen/FCEUX by array position; Mednafen with `mednafen_compare.py` per-frame `+/-8`, which chose `-8` on 84/90
frames for BTTF and 72/90 for Yoshi and `-1..-7` on the transition frames, every frame at 100.0000).
Mesen-vs-FCEUX is also 100.0000, byte-identical, on both titles.

### Alignment by content

Each engine's `frame.raw.idxseq` is indexed by the absolute frame number in its `trace.txt` (ares 0..119,
Mesen 3..142, FCEUX 1..140, Mednafen 0..139). At the correct constant offset:

| Title | engine | offset | strict score | what differs |
|---|---|---:|---:|---|
| BTTF | ares | -4 | 98.7709 | frames 30 (61440 px) and 31 (6526 px) only; 88/90 frames byte-identical |
| BTTF | Mesen | -3 | 92.4120 | frame 30 (fade step), frame 41 (1-frame emphasis phase), frames 42-46 (0xFF emphasis) |
| BTTF | FCEUX | -3 | 92.4120 | identical to Mesen |
| BTTF | Mednafen | -8 | 100.0000 | nothing |
| Yoshi | ares | +5 | 100.0000 | nothing (85 frames; 115..119 have no aligned ares frame) |
| Yoshi | Mesen | 0 | 99.1197 | 566 px on every frame 34..119 |
| Yoshi | FCEUX | +1 | 99.1197 | identical to Mesen |
| Yoshi | Mednafen | -8 | 100.0000 | nothing |

Best frame within `+/-8` per unko frame (the metric's own kind of alignment): BTTF ares 99.9999 (only frame 30,
5 px), BTTF Mesen/FCEUX and Yoshi all four engines 100.0000. No frame is clearly below 100 under content
alignment; the "clearly below" lists only exist at a *global* offset, and there they are the transition frames:

    BTTF ares @ -3   30:5 40:50944 41:10496 42:6810 44:61440 45:61440 46:61440 47:5625 48:3110
    BTTF Mesen @ -3  30:61440 41:50944 42..46:61440 each (0xFF, see below)
    Yoshi ares @ +3  30:746 31:746 32:54863 33:54863 34:56369 35:56369 95:63 96:63
    Yoshi Mesen @ 0  34..119:566 each
    Yoshi FCEUX @ +1 34..119:566 each

The offsets are integers, not sub-frame drift: every non-transition frame matches byte-for-byte at one constant
integer offset, so there is no non-integer startup drift to find.

**The offsets come from boot/title holds, and they differ per engine.** Yoshi holds the CGRAM boot backdrop
`0x09` for 18 frames in unko and 24 in ares, so all later content is 5-6 frames apart; BTTF holds the blank
`0x0F` band for 10 frames in unko and 9 in ares, and one `0x00` boot frame fewer, so its offset changes from
-3 to -4 across the transition. This is the title-hold effect the campaign has seen before, and no single front
offset can align it. The campaign's `--shift` cap of `+/-3` is smaller than the boot-hold difference for both
titles, which is why the recorded ares scores sit at the edge (`index_shift` -3 and +3).

### Where the pixels differ

**Yoshi: 566 px/frame, all one palette alias.** At frames 34..119 the differing pixels are exactly
`x 84..118, y 36..74` (the sprite block, 566 px every frame) and every one is unko `0x30` against Mesen/FCEUX
`0x20`. `0x20` and `0x30` are the NES palette's two whites: `#FFFEFF` in Mesen's table, `#FFFFFF` in
FCEUX's. unko's frame-40 palette RAM has `0x30` at `$3F17` (sprite palette 1, entry 3); ares' palette RAM
has the same `0x30` and ares emits `0x30`, pixel-identical to unko at +5. The Mesen and FCEUX capture scripts
invert RGB back to an index and keep the *first* slot with a given RGB, so white becomes `0x20`; the value in
palette RAM is lost. Treating equal RGB as equal, Yoshi is 100.0000% on both captures, every frame.

**BTTF: emphasis frames are unobservable in the Mesen/FCEUX capture.** Those two captures write one byte per
pixel (0..0x3F) and write `0xFF` when the framebuffer RGB is not one of the 32 live palette entries. With PPU
emphasis on, the RGB is a shaded variant, so the pixel becomes `0xFF`. At the -3 alignment the 0xFF count is
88680 (all of frame 30, plus the 6810-px bands of frames 43-46); unko and ares carry emphasis in the 9-bit
index and agree with each other. This is the same limitation already recorded for `Kick Off` and `Felix the Cat`; the
comparison of a 9-bit index against a 6-bit capture is not a like-for-like measurement and 93.25 is that
artefact plus a 1-frame fade phase.

The one genuine pixel difference under content alignment is BTTF frame 30 (5 px, row 25, x 126..130): unko
`0x1CF` (colour `0x0F` with all three emphasis bits) vs ares `0x0F`. It is the tail of the same mid-line
`$2001` write, 5 dots apart.

### Per-scanline state at the differing frames

With `UNKO_PPU_SCANLINE_LOG` and a rebuilt `ARES_PPU_SCANLINE_LOG` oracle (ares commit `5c989a5` plus
`tools/ares-nes-accuracy/ares-probes/ares-scanline-log.patch`, built outside the shared tree):

    Yoshi f=40 (unko) vs ares f=45:  v 0, t 0, x 0, ctrl 0, mask 0, oam 0 differing samples
    BTTF  f=41 (unko) vs ares f=37:  v 0, t 0, x 0, ctrl 0, mask 1, oam 25  (rendered frames identical)
    BTTF  f=30 (unko) vs ares f=27:  v 51, t 0, x 0, ctrl 0, mask 0, oam 431

Yoshi's differing pixels sit on lines where `v`, `t`, `x`, `ctrl` and `mask` are identical: the state is the
same and the only difference is the capture's index inversion. For BTTF frame 30 the dot-0 and dot-256 samples
agree on `mask` (`F8` then `00` at y=25 in both) while five pixels between them differ, so the `$2001` write
that turns emphasis off lands 5 dots earlier in unko. That is the write-position class already measured on SMB3
(unko's split runs 5 dots early), visible here because the write is mid-line, not at a frame boundary.

### Verdict: (c) alignment artefact

There is no unko rendering defect to fix:

- unko's picture is byte-identical to ares on every non-transition frame of both titles at one integer offset,
  and identical to Mednafen under the RGB comparator on all 90 scored frames of both (100.0000);
- the Yoshi difference is one white palette alias (0x20/0x30) that the Mesen/FCEUX capture cannot represent;
- the BTTF difference is the same capture's inability to record emphasis, plus a one-frame fade phase and one
  mid-line write 5 dots apart;
- Mesen and FCEUX agreeing with each other at 100.000 is not two independent confirmations: their captures are
  byte-identical because both invert RGB through the base palette with the same canonical choice.

The rows stay below 100 and no ledger value changes. What would move them is a comparator/capture change, not
emulator code: giving the Mesen/FCEUX captures the `$2001` emphasis bits (or comparing them in RGB with their
own palette), treating palette entries with equal RGB as equal, and allowing an alignment wide enough for a
boot-hold difference. That is a campaign-method decision, so it is recorded here and not applied.

Evidence: fresh captures and analyser output under `/tmp/opencode/genuine-work` (per-engine `frame.raw.idxseq`,
`trace.txt`, `unko.scan`/`ares.scan`).

## The ±3 frame-alignment cap: 31 rows re-measured at ±8 (2026-12-05)

`rerun_index.index_metrics` searched `range(-3, 4)` while the
campaign's arbitration (`rerun_index.agreement`, `mesen_compare`) uses
±8. Yoshi (USA) is byte-identical to ares at +5 but was recorded at
95.8079 with `index_shift` pinned at +3, and Back to the Future Part II
& III is 98.7709 at −4 versus 95.2743 at −3. This audit added
`--max-shift N` (default 3, so nothing changes unless it is passed), then
re-measured every measured, policy-eligible content below 100 whose
recorded `index_shift` was exactly ±3: **31 unique SHA-256 contents**.
The harness is the standard one — `unko trace --indices-seq`, ares
capture, PAL mask/region, 120 frames. PAL rows keep their sprite-aware
headline: the correction was re-run at both the old and the wide shift.
Per-row evidence (old/new score and shift, per-frame cross-check, the
full score-vs-shift curve and, for the rows the wide window moved, a
deep argmax-set check) is in
`/var/home/Lordra/.cache/accuracy-evidence/shift-cap-audit-20261205.jsonl`.

The ledger, `docs/nes-accuracy-not-100.*` and the default `--max-shift 3`
were not changed. This section is a measurement, not an adoption.

### Result

- **12 of the 31 cross 100** at ±8 (listed below). The count is
  not inflated: every one has the wide shift in the per-frame argmax set
  for at least 94% of scored frames, with zero mean penalty against each
  frame's own best.
- **No row moves down.** Widening can only raise the best global score.
  The four PAL rows first looked like drops because their ledger headline
  is the sprite-aware corrected score, not the raw index score; after
  recomputing the correction at the wide shift all four are unchanged
  (Super Spy Hunter 99.5248 -> 99.5249 is capture noise).
- **27 of 31 change `index_shift`.** That is the real diagnostic
  cost: the chosen shift feeds `frame_seq_pct` and `phase_metrics`, so
  adopting ±8 would rewrite those diagnostics even where the score is
  unchanged. Several changes are pure tie/flat-curve artefacts (below).

### The 31 rows

| Title | Rgn | Old | Old sh | New | New sh | Δ | per-frame | shift changed |
|---|---|---:|---:|---:|---:|---:|---:|:---:|
| Yoshi (USA) | NTSC | 95.8079 | +3 | 100.0000 | +5 | +4.1921 | 100.0000 | yes |
| America Daitouryou Senkyo (Japan) | NTSC | 95.8328 | +3 | 100.0000 | -1 | +4.1672 | 100.0000 | yes |
| Back to the Future Part II & III (USA) | NTSC | 95.2743 | -3 | 98.7709 | -4 | +3.4966 | 99.9999 | yes |
| Tenka no Goikenban - Mito Koumon (Japan) | NTSC | 97.4068 | -3 | 99.9896 | -7 | +2.5828 | 99.9856 | yes |
| Dynamite Bowl (Japan) | NTSC | 94.5078 | +3 | 96.4536 | +8 | +1.9458 | 95.1252 | yes |
| Flying Hero (Japan) | NTSC | 98.7566 | -3 | 99.6566 | -7 | +0.9000 | 99.6591 | yes |
| Dynamite Bowl (Japan) (En) (Rev 1) | NTSC | 93.1655 | +3 | 93.9109 | +8 | +0.7454 | 92.4525 | yes |
| Robin Hood - Prince of Thieves (USA) (Rev 1) | NTSC | 99.2834 | -3 | 100.0000 | -4 | +0.7166 | 100.0000 | yes |
| Overlord (USA) | NTSC | 99.7964 | -3 | 100.0000 | -4 | +0.2036 | 100.0000 | yes |
| Hissatsu Shigoto Nin (Japan) | NTSC | 99.9048 | -3 | 100.0000 | -5 | +0.0952 | 100.0000 | yes |
| Eliminator Boat Duel (World) (Evercade) | NTSC | 99.9239 | -3 | 100.0000 | -4 | +0.0761 | 100.0000 | yes |
| Just Breed (Japan) | NTSC | 99.9336 | +3 | 99.9955 | +5 | +0.0619 | 99.9938 | yes |
| Days of Thunder (USA) | NTSC | 99.9391 | +3 | 100.0000 | +5 | +0.0609 | 100.0000 | yes |
| Tokoro-san no Mamoru mo Semeru mo (Japan) | NTSC | 99.9508 | +3 | 100.0000 | +5 | +0.0492 | 100.0000 | yes |
| Digital Devil Story - Megami Tensei (Japan) | NTSC | 99.1881 | +3 | 99.2306 | +8 | +0.0425 | 98.6972 | yes |
| Digital Devil Story - Megami Tensei (Japan) (Rev 1) | NTSC | 99.1881 | +3 | 99.2306 | +8 | +0.0425 | 98.6972 | yes |
| Digital Devil Story - Megami Tensei (Japan) (Rev 1) (Namcot Collection) | NTSC | 99.1881 | +3 | 99.2306 | +8 | +0.0425 | 98.6972 | yes |
| Day Dreamin' Davey (USA) | NTSC | 99.9665 | -3 | 100.0000 | -4 | +0.0335 | 100.0000 | yes |
| Dragon Quest III - Soshite Densetsu e... (Japan) | NTSC | 99.9703 | -3 | 100.0000 | -4 | +0.0297 | 100.0000 | yes |
| Ghostbusters II (USA) | NTSC | 99.9827 | -3 | 100.0000 | -4 | +0.0173 | 100.0000 | yes |
| Taito Chase H.Q. (Japan) | NTSC | 99.9854 | -3 | 100.0000 | -4 | +0.0146 | 100.0000 | yes |
| Kaiketsu Yanchamaru 2 - Karakuri Land (Japan) | NTSC | 99.8448 | +3 | 99.8523 | -8 | +0.0075 | 99.8537 | yes |
| Super Spy Hunter (USA) | NTSC | 99.4634 | +3 | 99.4660 | +7 | +0.0026 | 99.5023 | yes |
| Battletoads-Double Dragon (USA) | NTSC | 99.9120 | +3 | 99.9128 | +8 | +0.0008 | 99.9274 | yes |
| Super Spy Hunter (Europe) | PAL | 99.5248 | +3 | 99.5249 | +3 | +0.0001 | 99.4966 | no |
| Challenger (Japan) | NTSC | 99.9968 | +3 | 99.9968 | +7 | +0.0000 | 100.0000 | yes |
| City Connection (Europe) | PAL | 99.8904 | -3 | 99.8904 | -8 | +0.0000 | 99.0204 | yes |
| Famicom Jump II - Saikyou no 7 Nin (Japan) | NTSC | 96.8084 | -3 | 96.8084 | -3 | +0.0000 | 96.2540 | no |
| Kick Off (Europe) (En,Fr,De,It,Nl) | PAL | 99.9685 | -3 | 99.9685 | -8 | +0.0000 | 97.8581 | yes |
| Little Ninja Brothers (USA) | NTSC | 99.9997 | +3 | 99.9997 | +3 | +0.0000 | 99.9997 | no |
| Side Pocket (Europe) | PAL | 99.8744 | -3 | 99.8744 | -3 | +0.0000 | 98.7453 | no |

`per-frame` is each scored frame's own best shift (over the non-uniform
frames; it skips uniform frames, so it is a consistency diagnostic, not a
comparable headline). Δ is new − old.
For the four PAL rows this column and the score-vs-shift curve are the raw
index figures; the sprite-aware correction is applied to the old/new headline
only.

### Rows that cross 100

Yoshi (USA), America Daitouryou Senkyo (Japan), Robin Hood - Prince of Thieves (USA) (Rev 1), Overlord (USA), Hissatsu Shigoto Nin (Japan), Eliminator Boat Duel (World) (Evercade), Days of Thunder (USA), Tokoro-san no Mamoru mo Semeru mo (Japan), Day Dreamin' Davey (USA), Dragon Quest III - Soshite Densetsu e... (Japan), Ghostbusters II (USA), Taito Chase H.Q. (Japan).

Each of these has the wide shift in the argmax set of at least 94% of
scored frames and mean penalty 0.00 pp against the per-frame best; the
two +5 rows (Days of Thunder, Tokoro-san) are a 100% plateau at +5..+8,
so +5 is the tie-break at the bottom of the plateau rather than a sharp
peak. None is a scrolling coincidence.

### False-positive check

For every row the wide window moved, and every cross-100 row, the frames
were re-captured and, for each of the 90 scored frames, the set of shifts
that achieve that frame's best agreement was computed (`deep` in the
evidence). A static frame matches at every shift and is uninformative; a
genuine temporal offset puts the same shift in the argmax set of the
frames that can discriminate.

| Title | Δ | shift | argmax contains global | mean penalty | peak margin |
|---|---:|---:|---:|---:|---:|
| Yoshi (USA) | +4.1921 | +5 | 0.94 | 0.0000 | 2.1204 |
| America Daitouryou Senkyo (Japan) | +4.1672 | -1 | 1.00 | 0.0000 | 3.2743 |
| Back to the Future Part II & III (USA) | +3.4966 | -4 | 0.99 | 0.0000 | 3.4966 |
| Tenka no Goikenban - Mito Koumon (Japan) | +2.5828 | -7 | 1.00 | 0.0000 | 0.6461 |
| Dynamite Bowl (Japan) | +1.9458 | +8 | 0.90 | 0.0000 | 0.4159 |
| Flying Hero (Japan) | +0.9000 | -7 | 0.79 | 0.1136 | 0.1314 |
| Dynamite Bowl (Japan) (En) (Rev 1) | +0.7454 | +8 | 0.90 | 0.0000 | 0.1318 |
| Robin Hood - Prince of Thieves (USA) (Rev 1) | +0.7166 | -4 | 1.00 | 0.0000 | 0.7166 |
| Overlord (USA) | +0.2036 | -4 | 1.00 | 0.0000 | 0.2036 |
| Hissatsu Shigoto Nin (Japan) | +0.0952 | -5 | 1.00 | 0.0000 | 0.0476 |
| Eliminator Boat Duel (World) (Evercade) | +0.0761 | -4 | 1.00 | 0.0000 | 0.0761 |
| Just Breed (Japan) | +0.0619 | +5 | 0.92 | 0.0000 | 0.0938 |
| Days of Thunder (USA) | +0.0609 | +5 | 0.94 | 0.0000 | 0.0000 |
| Tokoro-san no Mamoru mo Semeru mo (Japan) | +0.0492 | +5 | 0.94 | 0.0000 | 0.0000 |
| Digital Devil Story - Megami Tensei (Japan) | +0.0425 | +8 | 0.54 | 0.0006 | 0.0089 |
| Digital Devil Story - Megami Tensei (Japan) (Rev 1) | +0.0425 | +8 | 0.54 | 0.0006 | 0.0089 |
| Digital Devil Story - Megami Tensei (Japan) (Rev 1) (Namcot Collection) | +0.0425 | +8 | 0.54 | 0.0006 | 0.0089 |
| Day Dreamin' Davey (USA) | +0.0335 | -4 | 1.00 | 0.0000 | 0.0335 |
| Dragon Quest III - Soshite Densetsu e... (Japan) | +0.0297 | -4 | 1.00 | 0.0000 | 0.0297 |
| Ghostbusters II (USA) | +0.0173 | -4 | 1.00 | 0.0000 | 0.0173 |
| Taito Chase H.Q. (Japan) | +0.0146 | -4 | 1.00 | 0.0000 | 0.0146 |
| Kaiketsu Yanchamaru 2 - Karakuri Land (Japan) | +0.0075 | -8 | 0.74 | 0.0014 | 0.0028 |
| Super Spy Hunter (USA) | +0.0026 | +7 | 0.07 | 0.0369 | 0.0011 |

Strong (argmax contains the wide shift on essentially every frame, zero
penalty): Yoshi (+5), America Daitouryou Senkyo (−1), Back to the Future
Part II & III (−4), Tenka no Goikenban (−7), Robin Hood (−4), Overlord
(−4), Hissatsu Shigoto Nin (−5), Eliminator Boat Duel (−4), Just Breed
(+5), Days of Thunder (+5), Tokoro-san (+5), Day Dreamin' Davey (−4),
Dragon Quest III (−4), Ghostbusters II (−4), Taito Chase H.Q. (−4).

Moderate but real: Dynamite Bowl (both contents) and Flying Hero point at
+8 / −7 with 79–90% argmax support and zero-to-tiny penalty. Dynamite
Bowl's best is at +8, the edge of the window, and the curve is still
rising, so 96.4536 / 93.9109 are lower bounds and the true offset may be
larger than +8.

Not supported by the frames:

- **Super Spy Hunter (USA), +7, +0.0026 pp.** Only 6.7% of the 90 scored
  frames have +7 anywhere in the argmax set; the per-frame best is spread
  over every shift from −8 to +8. The global peak margin is 0.0011 pp.
  This is the flat-curve coincidence the wider window exposes, not a real
  offset; the title's residual is the known rendering-path difference.
- **Digital Devil Story — Megami Tensei (three contents), +8,
  +0.0425 pp.** 54% argmax support, 0.0006 pp mean penalty, peak margin
  0.0089 pp, and the best sits on the +8 boundary. The small gain is not
  a reliable alignment.
- **Kaiketsu Yanchamaru 2, −8, +0.0075 pp.** 74% argmax support, 34.5%
  unique, 0.0014 pp penalty, margin 0.0028 pp; at the boundary.
- **Battletoads-Double Dragon, +8, +0.0008 pp.** Margin 0.0005 pp at the
  boundary; a tie, not an offset.
- **Challenger (+3→+7), City Connection (PAL, −3→−8) and Kick Off (PAL,
  −3→−8) do not change score at all.** The score-vs-shift curve is tied
  (Challenger at +1/+3/+5/+7) or flat at every shift (City Connection,
  Kick Off), so the wider window's lowest-shift tie-break rewrites
  `index_shift` without evidence of a real offset. Those three are the
  clearest "diagnostic only" changes.

### PAL note

Four rows are sprite-aware PAL: Super Spy Hunter (Europe), Side Pocket
(Europe), City Connection (Europe) and Kick Off (Europe). The raw index
score is lower than the ledger headline for all four (e.g. Kick Off
97.8581 raw vs 99.9685 corrected), so a raw re-run is not comparable.
Re-running the sprite-aware correction at the wide shift leaves the
headline unchanged in every case: 99.5249 / 99.8744 / 99.8904 / 99.9685
at shifts +3 / −3 / −8 / −8. No PAL row crosses 100.

### Decision left to the lead

The measurement supports widening only where the score gains are backed
by a consistent per-frame shift: the 12 cross-100 rows and the
Dynamite/Flying Hero gains. It also shows the cost: 27 recorded shifts
move, three of them purely from flat/tied curves, and the boundary cases
(Dynamite +8, Digital Devil +8, Battletoads +8) are underdetermined. If
the campaign adopts ±8, the flat-curve tie-break should be considered
separately so `index_shift` does not become arbitrary; that is a policy
change and was deliberately not made here.

### Adoption (2026-12-05)

The lead adopted ±8. The full campaign re-measured all 125 below-100 unique
contents with the default model at `--max-shift 8`, propagating each result to
the other rows that share its SHA-256. **16 unique contents cross to 100.000,
none drop, and the below-100 count falls 125 -> 109.** The 16 are: Yoshi (USA),
America Daitouryou Senkyo (Japan), Robin Hood - Prince of Thieves (USA) (Rev 1),
Overlord (USA), Conquest of the Crystal Palace (USA), Hissatsu Shigoto Nin
(Japan), Eliminator Boat Duel (World) (Evercade), Days of Thunder (USA),
Tokoro-san no Mamoru mo Semeru mo (Japan), Major League Baseball (USA), Major
League Baseball (USA) (Rev 1), Day Dreamin' Davey (USA), Dragon Quest III -
Soshite Densetsu e... (Japan), Ghostbusters II (USA), Taito Chase H.Q. (Japan),
and Ai Sensei no Oshiete - Watashi no Hoshi (Japan). That is the 12 rows the
31-row audit already identified plus Conquest of the Crystal Palace, the two
Major League Baseball contents and Ai Sensei no Oshiete. `rerun_index.py`,
its docstring and the README now default the alignment search to ±8;
`--max-shift N` still overrides. The ledger and
`docs/nes-accuracy-not-100.*` were regenerated from the re-measurement.



## Iron Tank is the closed phase class, not a separate timing bug (2026-12-06)

The USA and Europe dumps were traced frame by frame. Both are pure temporal drift: **every unko frame 30..119 is
pixel-identical to some ares frame within ±2**, so no rendering difference exists.

```
USA screen changes (>=30)
  unko  38 43 44 46 47 50 54 55 56 58 59 60
  ares  37 43 46 48 49 52 54 55 56 59 60 61
  delta  0 +1  0 -2 -2 -2 -2  0  0  0 -1 -1 -1   (mean 0.92)
```

First raw divergence: cycle 235,854 (frame ~7.9), in the same `$F854/$F858` wait loop; unko takes the NMI three
cycles earlier. First NMI-count divergence: **ares misses the NMI at cycle 1,099,498 (frame 36)** because the game
reads `$2002` at `(241,1)` and ares clears vblank before its dot-2 NMI assert, while unko reads at `(241,5)` after
its dot-1 assert and services it.

That missed NMI defers ares' frame-36 nametable/palette upload: unko writes `$2001=EA` at cycle 1,100,548 where
ares writes the same bytes at 1,099,521 (a frame-boundary latch effect), and the framewise uploads then stay one
frame apart in lockstep (~29,781 cycles). The visible change lands at ares index 37 vs unko 38.

PAL shows the same family: change points unko `[44,48,53,57]` vs ares `[42,46,52,56]` under the `&0x3F` mask.

**Conclusion: reject; the row is not a separate cause.** The mechanism is the same one-dot vblank/NMI ordering
(unko flag+NMI at `(241,1)`; ares flag `(241,0)`, NMI `(241,2)`) interacting with the game's `$2002` poll and
NMI-driven per-frame state machine - the phase class closed above. Fixing it requires the same redesigned
CPU/PPU interleave with an explicit interrupt-poll point, not a dot tweak. The fail-before test for any future
attempt is the 13-screen change sequence above. No emulator code was changed.
## NTF2 confirmed by two engines; Famicom Jump II capture corrected (2026-12-06)

### NTF2 - content-aligned arbitration

The transient screens are real content, not unko artefacts. Re-measured from the 128-frame captures:

```
FCEUX     100.0000 over all 90 frames at per-frame +/-8 (90/90 exact)
Mednafen  100.0000 over all 90 frames at +/-16; frames 108/113-119 match at shift -9
          (61440/61440 px each) - the earlier 87.5% readings were the +/-8 radius boundary
ares       99.3056, Mesen 99.3056 - each drops the five transient screens (unko 92,97,105,110,118)
```

**Rule applied:** a frame whose best alignment is pinned at the `+/-8` radius is a measurement-boundary
artefact when a wider `+/-16` run matches the same content at 100.0000 beyond the radius. The rule was verified
on the exact frames, not assumed. With it, FCEUX and Mednafen are two independent engines at 100.0000 against
unko; ares and Mesen drop screens that the game actually draws.

NTF2 is reclassified `unko-wins` (ares/Mesen 99.3056, FCEUX 100.0, Mednafen 100.0); `video_pct` 94.1546 is
unchanged. Below 100: **109 -> 108**.

### Famicom Jump II - capture correction, no reclassification

The earlier "Mesen frozen" reading was a transient capture failure. A fresh 128/400-frame run produces 69
distinct screens and matches unko's sequence (Mesen 36/37 = unko 37/38). Per-frame `+/-8`: unko/Mesen 96.9131,
unko/ares 96.8367, ares/Mesen 99.8676 - not a two-engine confirmation.

FCEUX is genuinely unusable on this title: `$2000=0x90`, `$050C` stuck at `0x01`, `lag=true` on every frame,
an all-zero screen at 400 frames and with an iNES 1.0 header. Input is not the cause. The row stays below 100
with the corrected note; no score changed.

Evidence: `/var/home/Lordra/.cache/accuracy-evidence/ntf2-fj2-20261206.jsonl`.

## Bakushou 2: mapper-33 mid-frame CHR switches never reached the PPU (2026-12-06)

The band was a real mapper bug. Per-scanline state (`v`, `t`, fine X, `ctrl`, `mask`, OAM) is identical at
dot 0 and 256 of every rendered line for aligned frames, and the positional mapper probe shows the same TC0190
writes at the same positions in both engines:

    vblank    y=246-247        banks 4D 4E B7 B8 00 00
    mid-frame y=127  PC $EC81  banks 40 41 B7 B8 00 00

An offline render of row 144 from the dumped CIRAM/CGRAM and raw CHR ROM reproduces unko exactly with bank set
(4D,4E) and ares exactly with (40,41): unko drew the band with the vblank set. The cause is that `System`
refreshes the PPU CHR window on a mapper write only when `Mapper::chr_mapping_write` opts in, and `Taito33`
did not - so the mid-frame switch was invisible until the next per-frame sync.

Fix (9 lines): `Taito33::chr_mapping_write` returns true for `$8002`, `$8003`, `$A000-$A003`. Regression test
`mapper33_chr_bank_writes_reach_the_ppu_mid_frame` fails with the predicate forced false (the mid-frame `$8002`
write does not reach the pattern window) and passes with the fix.

Result: Bakushou 2 **95.1033 -> 99.9989**; the band is gone (76/119 frames identical), residual 2 px on 30
frames. The eleven other mapper-33 rows are unchanged (Akira, Don Doko Don, Golfkko Open, Insector X, Operation
Wolf, Power Blazer, Takeshi no Sengoku Fuuunji all 100.000; Bakushou 1 99.7828 and its beta 99.8754 unchanged),
and 24 controls across mappers 0/1/2/3/4/7/9/66 are all 100.000. Gate green (31-ROM, workspace, clippy x2,
fmt, no-default). Do not extend `chr_mapping_write` to Taito48 without separate evidence.
The row stays below 100 on the 2 px residual; that is a separate follow-up, not this mechanism.



## Bakushou 2 residual: the 2 px is the closed poll-phase class (2026-12-06)

After the mapper-33 fix the row is 99.9989 (76/119 frames identical). The residual is **2 px on 40 frames**, and
every one is at **row 127, columns 253-254** - the rightmost two pixels of the last background tile of that
scanline. There is no scattered difference and no sprite/OAM/attribute involvement.

Mechanism, from both engines' probes:

- line 127 has `ctrl=0x88`, background base `$0000`; the last tile (x=248..255) is id 0, `fine_y=7`, CHR
  `$0007/$000F`, fetched by unko at dot 237 (low) and 239 (high);
- the game polls `$2002` for sprite-0 hit in a 9-cycle loop, then does `STA $8002` (PC `$EC91`);
- old bank `$4D` fetches `00/00` (blank), new bank `$40` fetches `06/06` (nonzero only at tile offsets 5,6 =
  x 253,254), and `00/06` appears when the write lands between dots 237 and 239;
- the sprite-0 hit itself is identical (unko x=124, dot 125; ares consistent with the same x);
- the **poll-loop phase** differs by ~7 dots: unko reads at x=19,46,73,100,127; ares at 12,39,66,93,120,147.
  Unko's x=127 read catches the hit; ares' x=120 misses and the next read is x=147, so the write lands on the
  other side of the fetch boundary. The CPU write cycles themselves are ~7 cycles apart (282532 vs 282539).

So the mapper fix is correct and complete; the residual is the CPU/PPU poll-phase class already closed above
(the same vblank/`$2002` ordering family as Iron Tank). It is **not bounded**: closing it requires the
interleave/vblank-read phase change that moves many rows and needs the full phase control set. No emulator code
was changed for it; the row stays at 99.9989.

## Bandai LZ93D50 IRQ latch reload: Famicom Jump II to 100 (2026-12-06)

### Mechanism

Famicom Jump II's title screen is a mid-frame horizontal scroll split. The game programs the Bandai
LZ93D50 IRQ counter (latch `$3A00 = 14,848` CPU cycles) and the handler at `$C68F` writes the split with
`$2005=0x51`, `$2005=0x00`, `$2000=0x91` before disabling the counter at `$800A`.

The PPU write logs show the same split sequence in both engines but at different scanlines: ares writes
it at line **111** every frame, unko at lines **160, 155, 155, 172, 186, 154, ...**. The band below the
split therefore renders with the wrong scroll: unko's lower scroll `t` stays `0000` while ares has
`040A`. The per-scanline state is identical above the split (rows 0-110: `v/t/x/ctrl/mask` all match)
and identical below unko's later split (rows 161+ match ares exactly); everything between is the band.

The counter arithmetic isolates the cause. ares writes `$800A=01` at CPU cycle 1,248,443 and the split
lands at 1,263,404, i.e. latch + the handler prologue. unko's `$800A` write is at 1,308,001, but the split
lands at 1,328,565. The game rewrites the latch bytes `$800B=00/$800C=3A` at 1,313,596/1,313,603, i.e.
**5,595 cycles after arming**. unko's `$800B`/`$800C` arms reloaded `irq_counter` from the latch
(`self.irq_counter = self.irq_latch`), restarting the countdown: 1,313,596 + 14,848 = 1,328,444,
matching the observed fire at 1,328,451. ares' `BandaiLZ93D50::writePRG` only assigns
`irqLatch.byte(0/1)` for `$800B`/`$800C` and reloads `irqCounter` in the `$800A` case alone.

Classification: **scroll split timing** (mapper IRQ counter reload), not sprite/OAM, CHR bank, attribute
or frame phase. The CPU cycle traces are otherwise aligned; the only real divergences are `$2002` vblank
flag phase reads (ares `0x80`, unko `0x00` at cycle 444,323), which persist but no longer affect the
scored frames.

### Fix

`BandaiFcg::prg_write`: the LZ93D50 arms (mapper 153, mapper 159 fall-through, and mapper 16
submapper 5) now set `irq_latch` only for `$800B`/`$800C`; only `$800A` reloads `irq_counter`.
Plain-FCG mapper 16 and mapper 157 are untouched. Regression test
`crates/unko-nes/tests/bandai_irq.rs::lz93d50_latch_write_does_not_reload_the_running_counter`
arms a 256-cycle latch, rewrites the latch at cycle ~128, and requires the IRQ at ~256 cycles:
**fails on the old code at 384 cycles**, passes at ~256 with the fix.

### Result

| title | mapper | before | after |
|---|---|---:|---:|
| Famicom Jump II - Saikyou no 7 Nin (Japan) | 153 | 96.8084 | **100.000** |
| Dragon Ball Z - Kyoushuu! Saiya Jin (Japan) | 159 | 98.6024 | 99.987 |
| Dragon Ball Z - Kyoushuu! Saiya Jin (Japan) (Rev 1) | 159 | 99.987 | 99.987 |
| Dragon Ball Z Gaiden - Saiya Jin Zetsumetsu Keikaku (Japan) | 16:5 | 99.9999 | 100.000 |
| Crayon Shin-chan - Ora to Poi Poi (Japan) | 16:5 | 100.000 | 100.000 |
| Dragon Ball Z II - Gekishin Freeza!! (Japan) | 16:5 | 100.000 | 100.000 |
| Dragon Ball Z II - Gekishin Freeza!! (Japan) (Rev 1) | 16:5 | 100.000 | 100.000 |
| Dragon Ball Z III - Ressen Jinzou Ningen (Japan) | 16:5 | 100.000 | 100.000 |
| Rokudenashi Blues (Japan) | 16:5 | 100.000 | 100.000 |
| SD Gundam Gaiden - Knight Gundam Monogatari 2 - Hikari no Knight (Japan) | 16:5 | 100.000 | 100.000 |
| SD Gundam Gaiden - Knight Gundam Monogatari 3 - Densetsu no Kishi Dan (Japan) | 16:5 | 100.000 | 100.000 |
| Magical Taruruuto-kun - Fantastic World!! (Japan) | 159 | 100.000 | 100.000 |
| Magical Taruruuto-kun - Fantastic World!! (Japan) (Rev 1) | 159 | 100.000 | 100.000 |
| Magical Taruruuto-kun 2 - Mahou Daibouken (Japan) | 159 | 100.000 | 100.000 |
| SD Gundam Gaiden - Knight Gundam Monogatari (Japan) | 159 | 100.000 | 100.000 |
| SD Gundam Gaiden - Knight Gundam Monogatari (Japan) (Rev 1) | 159 | 100.000 | 100.000 |

FJ2 details: `final_video_pct` 95.2637 -> 100.000, `frame_seq_pct` 16.67 -> 100.00, `phase_pct`
96.22 -> 100.00. No Bandai row regressed. Some perfect rows' `index_shift` moved from -3 to -8 because
every shift is an exact tie at 100%; the score did not move.

24 controls across mappers 0/1/2/3/4/7/9/66 (10-Yard Fight x3, 89 Dennou Kyuusei Uranai, 720 Degrees,
A Ressha de Ikou, 1943 x3, Adventure Island, Adventures of Dino Riki, Alpha Mission, 1999, 2010 Street
Fighter, 8 Eyes, Arch Rivals, Battletoads x2, Punch-Out x3, Doraemon x2, Dragon Ball - Shen Long no Nazo)
all remain 100.000 steady.

Gate: 31-ROM PPU table (12 vbl_nmi + 19 sprite, `cargo test -p unko-nes --test ppu`), `cargo test
-p unko-nes`, `cargo test --workspace`, both clippy, `cargo fmt --all --check`, `cargo check -p
unko-nes --no-default-features` all green.

### Follow-up: double fire

`BandaiFcg::clock_cpu` sets `irq_pending` when the counter decrements to zero but leaves
`irq_enabled` set, so the next clock enters the `counter == 0` branch and sets `irq_pending` a second
time. `irq_pending` is a boolean and the two mapper clocks are consecutive CPU cycles, so the CPU cannot
observe or acknowledge the first before the second: the double fire is unobservable. ares clears
`irqEnable` on wrap, so one shot is the hardware model, but this is left as a separate cleanup rather
than folded into this fix. (Also unko fires at `counter == 0` while ares fires when the next decrement
wraps to `$FFFF`, a one-cycle model difference not exercised by this row.)

## Phase-locked model: the four remaining drops diagnosed (2026-12-06)

Worktree `diag/phase-snake` at `018aa464`, merged binary, ares probe build
`/tmp/opencode/ares-scan/build_headless/desktop-ui/ares`. Default = stepper unset; phase =
`UNKO_PPU_STEPPING=phase-locked` with `UNKO_PPU_ORIGIN_SHIFT` varied. Every row below was measured by
running unko and the ares capture over 120 frames and scoring with `rerun_index`'s own
`index_metrics` (palette-index metric, frames 30-119, best shift in -8..8). ROM set: the local No-Intro
zips with `test-roms/` symlinked into the worktree.

### What the four drops actually are

Testing each drop at origin `0`, `-1` and `-2` splits them into two independent causes:

| row | default | phase origin 0 | phase origin -1 | phase origin -2 | cause |
|---|---:|---:|---:|---:|---|
| Snake Rattle n Roll (USA) | 100.000 | **100.000** | 99.6304 | 99.6522 | origin only |
| Street Fighter 2010 (USA) | 100.000 | **100.000** | 99.9999 | **100.000** | origin only |
| Al Unser Jr. Turbo Racing (USA) | 100.000 | 99.9995 | 99.9995 | 99.9995 | stepper only |
| Idol Hakkenden (Japan) | 100.000 | 99.9999 | 99.9999 | 99.9999 | stepper only |

So **the origin shift, not the phase-locked interleave, is responsible for Snake and Street Fighter
2010**, and **the interleave, not the origin, is responsible for Al Unser and Idol Hakkenden**. No
single origin value recovers all four.

The nine "gains" separate the same way (default -> phase origin 0 / -1):

| title | default | origin 0 | origin -1 | needs |
|---|---:|---:|---:|---|
| Dynamite Bowl (Japan) | 96.4536 | **100.000** | **100.000** | stepper |
| Dynamite Bowl (Japan) (En) (Rev 1) | 93.9109 | **100.000** | **100.000** | stepper |
| Zoids - Chuuou Tairiku no Tatakai (Japan) | 99.9999 | **100.000** | **100.000** | stepper |
| Hana no Star Kaidou (Japan) | 99.9999 | **100.000** | **100.000** | stepper |
| Iron Tank - The Invasion of Normandy (USA) | 93.9564 | 93.9564 | **100.000** | origin -1 |
| Back to the Future Part II & III (USA) | 98.7709 | 98.7709 | **100.000** | origin -1 |
| My Life My Love - Boku no Yume - Watashi no Negai (Japan) | 99.9789 | 99.9789 | **100.000** | origin -1 |
| Win, Lose or Draw (USA) | 99.9999 | 99.9999 | **100.000** | origin -1 |
| Crisis Force (Japan) | 99.9999 | 99.9999 | 99.9999 | **not reproduced** |

At origin 0 Iron Tank, BTTF, My Life and Win Lose are byte-identical in score and per-frame diff to
default (the stepper has no effect on them); only the origin recovers them. `Crisis Force (Japan)`
stays at 99.9999 with one 5-pixel frame (frame 44) in every variant, so it is **not** a gain on this
build; that line of the brief is not reproduced here.

The acceptance condition therefore cannot be met by either origin: origin 0 recovers Snake and Street
Fighter but loses the four origin-dependent gains; origin -1 keeps those gains but still fails Snake,
Street Fighter and both 1-pixel-stepper rows.

### Snake Rattle n Roll: origin-shift content phase, not a renderer defect

At origin `0` the phase-locked stepper scores **100.000 at shift -1 with zero differing pixels on all
90 scored frames**. At origin `-1` the best shift moves to -2 and every scored frame differs:

| frame (unko) / ares | 30/28 | 31/29 | 32/30 | 33/31 | 34/32 | 35/33 | 36/34 | 37/35 | 38/36 | 39/37 | 40/38 | ... | 86/84 | ... | 119/117 |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| differing px | 139 | 172 | 173 | 174 | 176 | 192 | 208 | 218 | 219 | 225 | 219 | ... | 270 | ... | 236 |

The differences are not whole-frame offsets: no global or local `(dx,dy)` in +/-8 makes a frame exact
(frame 86 best is 255 px at dx=-6, dy=-8). They are small, isolated object sprites. The cluster shape is
a plus/cross: e.g. frame 86 has a 1-px vertical arm at x=45 rows 6-11 plus a 5-px horizontal arm at
row 8, and the same shape at x=137 rows 37-44. In ares (frame 84) those pixels are backdrop `0x0F`; in
unko they are sprite colours `0x16/0x26/0x36`. The background, palettes and OAM at the frame boundary
agree; only the moving objects are at different positions.

That is the signature of a **sub-frame update-phase mismatch between the object layer and the
background**, produced by moving the CPU/PPU schedule one whole CPU cycle (three PPU dots). It is not a
CHR/attribute/sprite-evaluation bug, and it disappears exactly when the origin shift is removed. The
first differing scored frame is 30; the worst is 86 at 270 px.

### The three 1-5 px rows: exact pixels, one shared class

**Al Unser Jr. Turbo Racing (USA)** — 6 frames, 5 px each, always the same place:

```
unko frame / ares frame   pixels              unko -> ares
31 / 30                   x=250..254, y=111   0x16 -> 0x20  (5 px)
39 / 38                   x=250..254, y=111   0x16 -> 0x20
47/55/63/119 / 46/54/62/118  x=250..254, y=111  0x16 -> 0x20
```

The line is a uniform `0x20` background in ares and default-unko; phase-unko adds a 5-pixel horizontal
run in the last background tile of the line. Checked and excluded as the cause:

- **not the odd-frame skip / sample dot**: the row persists at origin 0, -1 and -2; it persists with the
  phase skip parity flipped to the default odd label (the artifact simply moves one frame, to 32/40/…);
  it persists with the phase skip removed entirely. The skip is not the cause.
- **not a sprite edge**: the render-time OAM log is byte-identical to ares at the affected frames; OAM
  has no entry with `x >= 240`; the full PPU dump (8192 CHR + 2048 CIRAM + 256 OAM) is byte-identical
  to ares at the frame boundary.
- **not an attribute/emphasis**: `mask=0x1E` from line 0 on both sides, `ctrl=0x90`, and no
  `$2000`/`$2001` write occurs anywhere in the frame.
- **not a scroll/loopy difference**: the per-scanline log (`v`, `t`, `fine_x`, `ctrl`, `mask`, `oam`)
  is identical at dot 0 and 256 of lines 110, 111 and 112.

**Idol Hakkenden (Japan)** — 1 frame, 8 px:

```
unko frame / ares frame   pixels              unko -> ares
72 / 71                   x=240..247, y=69    0x34 (x=246 = 0x01) -> 0x0F
```

This is the **last background tile of the first line after a mid-frame rendering enable**: the game
writes `$2000=0x88` at (line 68, dot 279) and `$2001=0x1E` at (line 68, dot 300); ares' first rendered
line is 70 and unko emits one partial tile line at 69. Under phase origin 0 the register writes are
logged at **exactly** ares' dots (default is +2 dots), OAM/CIRAM/CHR are identical, and there are no
other writes in the frame. The `$2001` enable is applied before line 69 in both engines, so the
remaining difference is the one-dot ordering of the bus access against the dot's rendering work, not
the write's scanline.

**Street Fighter 2010 (USA)** — 1 frame, 4 px, and only at origin -1:

```
unko frame / ares frame   pixels              unko -> ares
39 / 38                   x=104..107, y=186   0x25 -> 0x0F (4 px)
```

Origin 0 and origin -2 are exactly 100.000; only the origin -1 shift moves this single fragment.

**Classification (all three rows).** Same class: a **single-scanline background tile fragment**, 4-8 px
wide, on a line where the game changes PPU/mapper state during visible rendering. PPU memory, OAM and
the line-boundary scroll state are identical; the only in-frame variable left is the one-dot ordering
of a CPU bus access relative to the PPU dot it lands on. They are **not** the odd-frame skip, **not** a
sprite edge and **not** an attribute difference. Al Unser and Idol are produced by the phase-locked
interleave itself (every origin); Street Fighter 2010 is produced by the origin shift.

### Experiments run (and what they rule out)

| variant | build | Al Unser | Idol | Snake | conclusion |
|---|---|---:|---:|---:|---|
| phase, origin 0 / -1 / -2 | `018aa464` | 99.9995 | 99.9999 | 100 / 99.630 / 99.652 | origin splits the rows |
| phase skip parity = odd (default label) | scratch | 99.9995 | 99.9999 | 99.630 | skip parity is not the cause |
| phase skip removed | scratch | 99.9993 | 99.9999 | 99.639 | skip itself is not the cause |

The two scratch builds were reverted; the `diag/phase-snake` branch contains no emulator change.

### Decision: reject enabling the phase model; no code kept

- The interleave recovers Dynamite Bowl x2, Zoids and Hana no Star, but on its own costs Al Unser and
  Idol Hakkenden (5 px and 8 px).
- The origin shift recovers Iron Tank, BTTF, My Life and Win Lose, and it is what breaks Snake (0.37%)
  and Street Fighter 2010 (4 px).
- No origin value passes acceptance: origin 0 loses four gains; origin -1 fails all four rows; origin
  -2 fixes Street Fighter but not Snake, Al Unser or Idol.

The model stays off by default, as merged. The smallest proposed next change (not made, because it is
not a bounded one-file edit and needs the full gate) is to separate the two effects inside the phase
model: keep the origin residual for the poll/frame timing, but move the **write** side of the bus
access to after the current dot's PPU work (matching ares' "access after dot D" order) instead of
relying on one global origin to line up both reads and writes. That should let Iron Tank/BTTF/My
Life/Win Lose keep their fix at origin 0 while removing the Snake/Street Fighter 2010 phase error; the
four drops would then need re-measuring against the 9 gains and the 24 controls before anything is
enabled.

### Evidence commands

```sh
# default vs phase, 120 frames, palette-index metric with best shift +/-8
UNKO_PPU_STEPPING=phase-locked UNKO_PPU_ORIGIN_SHIFT=-1 unko trace ROM --frames 120 \
  --out t.txt --indices-seq ours.idx --no-state
ARES=/tmp/opencode/ares-scan/build_headless/desktop-ui/ares \
  tools/snes-oracle/ares-capture.sh ROM 120 ares-out

# per-line PPU state, register writes, OAM at render time
UNKO_PPU_SCANLINE_LOG=s.log UNKO_PPU_WRITE_LOG=w.log UNKO_OAM_RENDER_LOG=oam.bin unko trace ...
ARES_PPU_SCANLINE_LOG=s.log ARES_PPU_WRITE_LOG=w.log ARES_OAM_RENDER_LOG=oam.bin ares-capture.sh ...
```

Gate on the unmodified branch: `cargo test -p unko-nes --test ppu` 3/3 suites pass (12 `vbl_nmi` + 19
sprite ROMs, with only the documented `spr_overflow_emulator` divergence inside the suite's baseline),
`cargo test -p unko-nes` 559 lib tests plus every integration test pass, `cargo clippy -p unko-nes
--all-targets -- -D warnings` clean, `cargo fmt --all --check` clean. No ledger row was edited.
## Nestopia UE libretro fifth oracle: 7 PAL rows reclassified (2026-12-07)

The GUI Nestopia has no frame dump, but its libretro core does.
`tools/snes-oracle/nestopia-capture.{c,sh}` builds a tiny `dlopen` driver,
pins `nestopia_palette=raw` (the core's documented mode where R/G/B carry
chroma/level/emphasis), and `nestopia_capture.py` decodes each pixel exactly
to the native 9-bit index `emphasis << 6 | colour` — the same value unko and
ares write. The core was built from `libretro/nestopia` commit `d613c2c`
(shallow clone) at `/tmp/opencode/nestopia-src/libretro/nestopia_libretro.so`
(6.5 MB); it negotiates `RETRO_PIXEL_FORMAT_XRGB8888`. No GTK/SDL and no
window are involved.

**Control (Super Mario Bros. (World), 120 frames).** Screen-change frames:
Nestopia `0 1 9 27 32 33 63 71 79 87 111 119`; ares `0 9 27 32 33 63 71 79 87
111 119` (100.0000%, shift 0); Mesen `0 6 24 29 30 60 68 76 84 108 116`
(99.9999%, shift -3, absolute +3). unko/Nestopia is 100.0000% at the constant
+1 offset (unko emits an extra boot frame). That licenses the fifth oracle.

**Rows.** Capture is 120 frames; the PAL mask is x2..253 / y1..239; the primary
alignment is global ±8 on absolute trace frame numbers (the campaign method)
with per-frame ±8 as the cross-check. The re-measured ares/Mesen values
reproduce the 2026-12-05 ledger exactly, which validates the harness.

| Title | unko/Nestopia | Nestopia/ares | Nestopia/Mesen | ares | Mesen | FCEUX | Mednafen | after |
|---|---:|---:|---:|---:|---:|---:|---:|---|
| City Connection (Europe) | 100.0000 (pf 100.0000) | 99.0204 | 99.6314 | 99.0204 | 99.6314 | 99.6314 | 100.0000 | unko-wins |
| Jetsons, The - Cogswell's Caper (Europe) | 100.0000 (pf 100.0000) | 99.1390 | 99.8589 | 99.1326 | 99.8589 | 95.1213 | 100.0000 | unko-wins |
| Adventure Island Classic (Europe) | 100.0000 (pf 100.0000) | 99.6567 | 99.0048 | 99.6609 | 99.0332 | 99.0332 | 100.0000 | unko-wins |
| Goal! (Europe) | 100.0000 (pf 100.0000) | 98.6487 | 99.7778 | 98.6487 | 99.7767 | 98.3961 | 100.0000 | unko-wins |
| Athletic World (Europe) | 100.0000 (pf 100.0000) | 99.1648 | 99.7742 | 99.1661 | 99.7742 | 97.7845 | 100.0000 | unko-wins |
| Wrath of the Black Manta (Europe) | 100.0000 (pf 100.0000) | 97.8370 | 98.6657 | 97.8379 | 98.6820 | 96.2473 | 100.0000 | unko-wins |
| Ice Hockey (Europe) | 100.0000 (pf 100.0000) | 99.4188 | 98.6327 | 99.4188 | 98.6293 | 98.6293 | 100.0000 | unko-wins |
| Racket Attack (Europe) | 98.9560 (pf 99.2170) | 98.0556 | 100.0000 | 98.5454 | 98.9560 | 98.9560 | 100.0000 | unresolved |
| Star Trek - 25th Anniversary (Germany) | 99.8405 (pf 99.8473) | 99.8286 | 99.9834 | 99.8591 | 99.8239 | 99.8287 | 100.0000 | unresolved |
| Kick Off (Europe) (En,Fr,De,It,Nl) | 100.0000 (pf 100.0000) | 97.8581 | 0.0000 | 97.8581 | 0.0000 | 0.0000 | 0.2856 | oracle-failure |
| Felix the Cat (Europe) (Hudson) | 100.0000 (pf 100.0000) | 99.3162 | 0.0000 | 99.3162 | 0.0000 | 0.0000 | 31.4225 | oracle-failure |

Seven rows now have two engines at >= 99.9 (Mednafen + Nestopia) and are
reclassified `unko-wins`: City Connection, Jetsons, Adventure Island Classic,
Goal!, Athletic World, Wrath of the Black Manta and Ice Hockey. Below 100:
**107 -> 100**.

**Racket Attack and Star Trek stay unresolved, and Nestopia is not a vote for
unko there.** Nestopia/Mesen is 100.0000 and 99.9834 respectively: Nestopia and
Mesen agree with each other and both sit below unko, so Nestopia joins Mesen as
a second renderer that differs from unko (unko/Nestopia 98.9560 / 99.8405). The
Mednafen 100.0000 remains the only engine above the bar.

**Kick Off and Felix the Cat stay `oracle-failure` below 100, but the emphasis
question is answered.** Nestopia is the only emphasis-exact capture and agrees
with unko at 100.0000; ares (the only other valid renderer) is 97.8581 /
99.3162 and the Mesen/FCEUX/Mednafen captures still fail on emphasis, so only
one engine reaches the bar. The fifth oracle therefore supports unko without
changing the count.

The ledger's `arbitration` objects now carry `nestopia`, `nestopia_shift`,
`nestopia_per_frame`, `nestopia_ares` and `nestopia_mesen`; `video_pct` is
unchanged. `build_shortfall.py`'s engine tuple now includes `nestopia`, and
its tests cover the fifth engine.



## Racket Attack and Star Trek: a boot-pose and a PAL convention, not bounded bugs (2026-12-07)

Re-measured from fresh unko/ares/Mesen/Nestopia captures (PAL mask, global +/-8). The ledger reproduced:
Racket `unko/Nestopia 98.9560`, `unko/Mesen 98.9560`, `unko/ares 98.5454`, `Nestopia/Mesen 100.0000`.

**Racket Attack** - the difference is the title screen's tennis player pose, frames 32-67 only, converging at
68. unko and ares show the serving pose; Nestopia and Mesen show a crouched pose. CHR, CIRAM and OAM are
byte-identical at the frame boundary; rendering unko's own OAM matches unko, so the pattern data is the same
and the pose is a game-state choice. The differing pixels are 98.2% recovered at dx=+2 against ares (the known
PAL sprite artefact), but only 13.9% against Nestopia (a different image, not a shift). A zero-WRAM rebuild
did not change the frames, ruling out the 0xFF fill. The remaining candidate is boot-visible state shared by
unko and ares but not by Nestopia/Mesen - MMC1 power-on shift register, the boot `$2002`/vblank phase, or a
boot frame counter. That is the phase-class question, not a bounded rendering bug.

**Star Trek** - the differences are scattered 1-4 px clusters at rectangle edges; 75.7% are recovered at
dx=+2 against ares (the PAL sprite artefact), and Nestopia and Mesen agree with each other at 99.9834. This is
an oracle-convention row (PAL sprite/rounding), not an emulator defect.

**Decision:** no bounded emulator fix is demonstrated for either. Racket Attack is covered by the phase-class
plan (a boot-phase test ROM would settle it); Star Trek is a metric/convention decision, not code.

## Emphasis-aware Mesen/FCEUX captures: Kick Off and Felix the Cat reclassified (2026-12-07)

The last two `oracle-failure` rows failed on the capture, not on unko. The Mesen
Lua palette and the FCEUX converter mapped RGB to a 64-entry base palette, so a
title that sets PPU emphasis turned every sampled pixel into `0xFF`: Kick Off
100% of sampled pixels, Felix the Cat 56-58%. Nestopia was the only emphasis-exact
capture, so the two-engine rule could not be met.

### Mechanism

- `nes_palette_fixture.py` now also assembles a first-party NROM that paints the
  backdrop with all 512 (emphasis, colour) pairs, one per frame, wrapping so a
  probe can start anywhere in the cycle. `derive-mesen-palette.py` and
  `derive-fceux-palette.py` run it and write a 512-row `mesen-palette.txt` /
  `fceux-palette.txt` (`index R G B`, index = `emphasis << 6 | colour`).
  Regenerating both reproduces the old committed emphasis-0 slice byte for byte,
  which is the alignment check for the derivation.
- `nes_emphasis.py` is the single decoder both converters use. It builds a
  live-palette map per emphasis state (so the ten blacks and two whites resolve
  to the entry the game selected), decodes every pixel to the 9-bit index, and
  writes `0xFFFF` for a pixel no live palette entry explains.
- The mapping is not injective: black stays black under every emphasis state, and
  Mesen renders a red-only colour identically under red emphasis and under
  green+blue emphasis. `mesen-capture.lua` therefore logs every `$2001` write
  with its scanline (register window `$2000-$3FFF`, only `$2001` kept) and
  `mesen_capture.py` decodes each scanline with the state the PPU used. FCEUX
  has no scanline hook, so `fceux_capture.py` uses the emphasis that explains
  most pixels of the frame, with the logged `$2001` shadow as the tie-break.
  Both capture paths emit the u16 little-endian index the other oracles write.

### Controls

| Title | unko/Mesen | unko/FCEUX |
|---|---:|---:|
| Super Mario Bros. (World) | 100.0000 (shift -1, 90/90) | 100.0000 (shift +1, 90/90) |
| Gradius (USA) | 100.0000 (shift -1, 90/90) | 100.0000 (shift +1, 90/90) |

### Rows

120 frames, frames 30..119, PAL mask x2..253 / y1..239, global +/-8 alignment on
absolute trace frames, full 9-bit index comparison (the `mesen_compare.py`
cross-check, which compares the low byte, also reports 90/90 exact frames).

| Title | unko/Mesen | unko/FCEUX | unko/Nestopia | Nestopia/Mesen | ares | Mednafen | after |
|---|---:|---:|---:|---:|---:|---:|---|
| Kick Off (Europe) (En,Fr,De,It,Nl) | 100.0000 (shift -8) | 100.0000 (shift -8) | 100.0000 | 100.0000 | 97.8581 | 0.2856 | unko-wins |
| Felix the Cat (Europe) (Hudson) | 100.0000 (shift 0) | 100.0000 (shift +1) | 100.0000 | 100.0000 | 99.3162 | 31.4225 | unko-wins |

Both rows now have three independent emphasis-exact engines at 100.0000
(Mesen, FCEUX, Nestopia), so the two-engine rule is met and they are
reclassified `unko-wins`. Below 100: **100 -> 98**. The `Kick Off (Europe)`
duplicate carries the same SHA-256 and the verdict is propagated to it.

The new captures are not error-free on boot frames: Kick Off leaves 9,661
pixels (Mesen) and 8,728 (FCEUX) unexplained, and Felix 0 on both, all before
frame 30 (the game's emphasis is still changing between frames 2 and 11);
every scored frame decodes exactly. The ledger keeps `video_pct` and every
other measured field unchanged and only rewrites the `arbitration` objects;
the report is regenerated by `build_shortfall.py`.

Evidence: `/var/home/Lordra/.cache/accuracy-evidence/emphasis-2026-12-07/`
holds the index sequences and traces for unko and for every Mesen/FCEUX/Nestopia
capture used above.

## PAL sprite-aware convention finished: Star Trek only; the non-ares residual is not the artefact (2026-12-07)

The adopted PAL convention was applied to all six remaining PAL below-100 rows. The honest finding first:
**only ares carries the PAL sprite artefact.** At the differing sprite pixels, ares recovers 86.4% at +2;
Mesen/FCEUX/Nestopia recover ~10% (Star Trek/Racket), 0.3-0.4% (Side Pocket) and 0% (Bayou Billy). A
sprite-aware score therefore lifts ares legitimately and does not turn the other engines into agreeing oracles.

| Row | ares plain/sprite | Mesen | FCEUX | Nestopia | Mednafen | Outcome |
|---|---|---|---|---|---|---|
| Star Trek (Germany) | 99.8591 / **99.9808** | 99.8371 | 99.8371 | 99.8489 | 100.0 | **unko-wins** (ares + Mednafen) |
| Racket Attack (Europe) | 98.5454 / 99.9740 | 99.0503 | 99.0503 | 99.0503 | 100.0 | stays (boot pose, not the artefact) |
| Side Pocket (Europe) | 98.8706 / 99.8744 | 99.8846 | 100.0 | 99.8239 | 99.8842 | stays (one engine) |
| Super Spy Hunter (Europe) | 99.4684 / 99.5249 | 98.7445 | 98.7349 | 99.5183 | 99.5019 | stays |
| Bayou Billy (Europe) | 99.8105 / 99.8769 | 99.7230 | 99.5091 | 99.7789 | 99.7742 | stays |
| Iron Tank (Europe) | 97.6415 / 97.6415 | 94.7399 | 93.6481 | 97.5477 | 100.0 | stays (timing drift) |

Star Trek: the ares residual is the PAL sprite artefact, so ares 99.9808 and Mednafen 100.0 are two engines at
the bar; the row is reclassified `unko-wins`, `video_pct` becomes the sprite-aware 99.9808 (plain 99.8591 kept
in `uncorrected_video_pct`). Below 100: **98 -> 97**.

Racket Attack is the honest exception: ares + Mednafen meet the letter of the rule, but the non-ares residual
is the title-screen boot pose, not the artefact (only ~11% recovered at +2). Counting ares twice would be
wrong, so it stays `unresolved`.

The brief's premise - that the Mesen/Nestopia/FCEUX residual was the same artefact - is **falsified** by the
recovery measurement. The convention is now applied consistently: it resolves rows whose only residual is the
ares artefact, and it does not launder a real difference.
## Overlord (USA) (Beta): power-on work RAM, not a board limit (2026-12-15)

The ledger row for Overlord (USA) (Beta) was recorded as "ares capture is a
uniform blank frame (board unsupported by the oracle)". It is not a board or
mapper limit; both unko and ares blank because they fill power-on work RAM
with 0xFF (RamClear::Fill), and this prototype reads the uninitialised
zero-page byte $69 as a saved MMC1 PRG bank.

The unko build for the 2026-12-15 measurements was commit `32cace4b` (branch
base; `git diff 32cace4b..46e7ce6d -- crates/` is empty).

Boot evidence:

- The boot path at $C4F9 selects bank $0B and calls $8000 with bank $0B. The
  restore path at $C51A does LDA $69; JSR $D64A, and $D64A is the MMC1 serial
  writer (STA $E000; LSR A; STA $E000; ... 5 writes).
- With RamClear::Fill, $69 is $FF. The first write ($FF) resets the MMC1 shift
  register and the remaining four writes commit the misaligned bank $1F; the
  CPU then executes KIL at $8161 and halts (inspect at frames 27/60: halted,
  mask $00, ctrl $00).
- MMC1 tracing (temporary UNKO_MMC1_LOG probe) showed the commit sequence
  prg=$0B then prg=$1F; the later bank changes never rescue the run.
- With RamClear::Zero ($69 = $00) or RamClear::Random, unko runs the intended
  path (mask $1E, ctrl $98) and renders the same 9-colour screen as the
  non-ares oracles.

Measured with RamClear explicit via reload_work_ram() and matching the
captures by absolute frame number:

| Mode | unko state | vs Nestopia | vs Mesen | vs FCEUX |
|---|---|---|---|---|
| Fill (default) | halted, 120/120 uniform | blank vs content | blank vs content | blank vs content |
| Zero | running, 35/120 uniform | 100.000% (shift -1, 90/90) | 100.000% (shift 0, 90/90) | 100.000% (shift +1, 90/90) |
| Random | running, 35/120 uniform | 100.000% (shift -1, 90/90) | 100.000% (shift 0, 90/90) | 100.000% (shift +1, 90/90) |

The shift is only the emulators' different boot-frame counts. A fresh ares
capture on 2026-12-15 is also uniform (colour 15), so the ares index cannot
score this row under its 0xFF fill. This is the same undefined-power-on-RAM
class as the CNROM section: not an emulator defect, and the default
RamClear::Fill stays because it matches ares (d057da19). The ledger row is
reclassified in its error/note text and left unscored.

## New Ghostbusters II Proto: recovered with a fresh ares capture (2026-12-15)

The row had been recorded on 2026-11-28 as "ares capture is a uniform blank
frame (board unsupported by the oracle)". Re-running the ares capture on
2026-12-15 renders the 7-colour title screen, and unko measures 100.000%
video (90/90 frames, shift -1) against it; Nestopia and Mesen independently
agree with unko at 100.000% on 90/90 frames. The row is now status ok in the
ledger (tested 2026-12-15).

A successful re-measure left the old `error` string on the row because
rerun_index.build_record only touched error on failures. Fixed in
tools/ares-nes-accuracy/rerun_index.py to drop `error` when the new status is
ok; regression test in test_rerun_index.py fails before the change and passes
after. The generated report's ignored-error count moves 32 -> 31.

## Racket Attack (Europe): the boot pose is power-on work RAM (2026-12-15)

Corrects the 2026-12-07 conclusion that the title-screen pose split was a
boot-phase question and that a zero-WRAM rebuild did not change the frames.
That probe result was an artefact (the earlier probe changed only one crate /
did not reload the RAM policy). The unko build for the 2026-12-15 measurements
was commit `32cace4b` (branch base; `git diff 32cace4b..46e7ce6d -- crates/`
is empty). Re-running unko with an explicit
RamClear::Zero and reload_work_ram() changes the player pose and matches all
three non-ares oracles exactly:

| Engine | vs Nestopia | vs Mesen | vs FCEUX |
|---|---|---|---|
| unko Fill (default) | 98.9766% (shift -1, 54/90 exact) | 98.9766% (shift -1, 54/90) | 98.9766% (shift +1, 54/90) |
| unko Zero | **100.000%** (shift -1, 90/90) | **100.000%** (shift -1, 90/90) | **100.000%** (shift +1, 90/90) |

Frame 35 state check between unko Zero and Mesen: OAM identical (256/256
bytes), CHR window identical (8192/8192), active nametables identical under
vertical mirroring (0 diffs), ctrl $90, mask $1E, fine Y 0, loopy v=$0002 and
fine X 0. The palette difference is only the four sprite-backdrop mirror
entries ($3F10/$14/$18/$1C), which does not affect rendered pixels. Work RAM
first diverges at frame 2 (the Fill run has $FF where Zero has $00); the game
then picks the serving pose under Fill and the crouched pose under Zero. So
this is the undefined-power-on-RAM class again, not a PPU/CPU/MMC1 defect.

The shipped default RamClear::Fill stays (d057da19, matching ares); the row
stays unresolved in the ares index. Ledger arbitration note and top-level note
updated with this correction.

## Star Wars (USA) (Limited Run Games): mapper 268 Coolboy fixes (2026-12-16)

The row's 400-frame divergence from Mesen was three concrete unko bugs in
mapper 268 (Coolboy / MINDKIDS AA6023, NES 2.0 submapper 8):

1. **Outer-register window.** Unko used $5000-$5FFF for every submapper except
   0; the NES 2.0 submapper bit 0 selects $6000-$6FFF (submappers 0/4/6/8/10,
   with submapper 2 at $7000-$7FFF) vs $5000-$5FFF (odd submitters). Mesen's
   write log shows this ROM programming $6000-$6003. The decode also used a
   half-window mask ($F800); the ASIC mask is $F007, so the whole selected
   4 KiB range mirrors every 8 bytes.
2. **Lockout and PRG-RAM overlay.** `$xxx3` bit 7 sets lockout in normal MMC3
   mode; after the game wrote $6003=$80 it wrote $6040=$0F as PRG-RAM in the
   overlaying window. Unko had no lockout and treated $6040 as outer register
   $0, corrupting the PRG mapping. Implemented the lockout (allowing $xxx2
   writes) and routed overlay writes to PRG-RAM while still updating
   registers when unlocked. Before this, unko ended in a BRK loop at $DC2A
   (PC repeating every 7 cycles, all-zero bank); after it reached the same
   path as Mesen.
3. **NES 2.0 CHR-RAM size and banked CHR-RAM mapping.** Header byte 11 is
   $0B (volatile CHR-RAM shift 11 = 64 << 11 = 128 KiB), but unko ignored
   byte 11 and gave every generic CHR-RAM board 8 KiB in both the mapper and
   the PPU. Parsed byte 11 into `Header::chr_ram_size`, sized the PPU CHR-RAM
   buffer from it, taught PPU `chr_ram_index` to honor maps beyond 7 banks,
   and added Coolboy `chr_ram_map` + `chr_mapping_write` so the 8 1 KiB PPU
   slots follow the MMC3/outer bank registers. Star Wars content uses the
   128 KiB CHR-RAM banks.

Result: before the fixes unko rendered uniform colour 14 for all 400 frames
while Mesen shows content by frame 399 (9 colours). After the fixes, the
400-frame unko capture matches the Mesen capture at 61440/61440 pixels on all
steady content frames 386-399; over frames 30-399 there are 358/370 exact
frames at constant shift +1, with the remaining 12 only at the boot update and
the scene-transition frames 369-382 (one-frame boundary timing, not steady
content). Unit tests added:
`cart::tests::nes2_chr_ram_size_uses_header_byte11`,
`cart::tests::coolboy_submapper8_window_lockout_and_prg_ram_overlay`,
`system::tests::nes2_chr_ram_size_allocates_the_ppu_buffer`. Full
`cargo test -p unko-nes` exit 0, clippy/fmt clean.

Confirmation 2026-12-17: revalidated with the fixed mapper 268 (`06333059`
PRG A17 mask bit 6; `1acdc048` normal GNROM mode). The 120-frame Mesen
subset gives 87/90 exact frames 30..119 at shift +1, with only frames 82..84
differing (each all 61,440 pixels different: unko uniform colour 14 vs Mesen
uniform colour 15 during the boot blank transition). This is consistent with
the existing 358/370 shift +1 result above, not a superseding measurement.

ares still cannot run mapper 268, so the row stays unscored in the ares
ledger; the ledger note records the fix and the Mesen cross-check.

## Total Recall star residual and Capcom Mini Mix captures (2026-12-16)

**Total Recall (Europe).** The 22-pixel residual at (252,39) and (226,39) is
a blinking background star, not a rendered sprite (OAM has no sprite on that
row). The star's on/off frame schedule differs among unko, Nestopia and
Mesen: against Nestopia frames 30..119 differ on 18 frames at shift -1, and
against Mesen on 13 frames at shift 0. Re-running unko with explicit
RamClear::Zero or RamClear::Random produced the exact same differing frame
sets as the default Fill run (18 vs Nestopia, 13 vs Mesen; total 22 and 13
pixels), so this is not power-on RAM either.
The other starfield pixels and all static content are identical; the phase
of the blink relative to frame capture remains an unresolved frame-boundary
timing question, not a bounded renderer defect yet.

**Bionic Commando / Strider (Capcom Classics Mini Mix).** Both stay uniform
for 400 frames with no input and with --press-start 30 (colours 1 and 38
respectively); Nestopia and Mesen also capture only uniform frames at 120
frames. These rows remain unmeasured; no emulator difference is demonstrated.

### Total Recall star residual is a mid-scanline PPU write phase (2026-12-16)

The unko PPU register-write log for frames 54-62 shows repeated mid-scanline
writes on scanline 39 every frame: two $2006 writes followed by $2000, two
$2005 writes and $2001 (the game programs a raster split at row 39). The
residual pixels are on that same row at x=226/252. Comparing the same writes
against Mesen's Lua write log shows unko lands them 2-3 dots earlier:

| frame 58, scanline 39 | unko dot | Mesen dot |
|---|---:|---:|
| $2006 first write | 194 | 197 |
| $2006 second write | 214 | 216 |
| $2000 write | 226 | 229 |
| $2001 write | 274 | 277 |

That is a CPU/PPU phase registration difference (about one CPU cycle of PPU
dots) at the raster split, matching the closed phase class, not a missing
renderer feature or RAM policy. No memory/CHR/palette state differs at the
toggle frames; only the timing of these mid-line writes does. A bounded
hardware-correct fix cannot be justified from the software oracles because
they disagree on the phase and ares cannot run this board; leave the row as a
documented phase residual.

### Capcom Classics Mini Mix dumps are broken/mispatched ROMs, not emulator defects (2026-12-16)

The Bionic Commando and Strider `(USA) (Capcom Classics Mini Mix)` dumps are
near-copies of the retail `Bionic Commando (USA)` / `Strider (USA)` PRGs
with modified code in the fixed bank15 plus altered graphics-region bytes:

- Bionic Commando: 246 payload bytes differ from retail, concentrated in
  banks 7, 8, 11 and 15. In the fixed bank, the bank-switch routine changes
  `$DCAA: 8D 00 E0` (STA $E000; MMC1 serial write) to `FB 00 E0` (illegal
  ISC $E000,Y), the routine at `$C123` changes `A5 39` (LDA $39) to
  `FF 39` (illegal ISC), and `$C7BA` replaces a DEY/BNE/DEX/BNE loop with
  NOPs.
- Strider: 628 payload bytes differ, concentrated in banks 7, 8, 13 and 15.
  In bank15, `$C130: 8D E1 FF` (STA $FFE1) becomes `FB E1 FF` (illegal
  ISC $FFE1,Y), and `$C161: A5 4B` (LDA $4B) becomes `FF 4B` (illegal ISC).
- The retail ROMs render normally in unko (Bionic Commando 99.9993%, Strider
  100%), while the Mini Mix copies render only a uniform frame in unko,
  Nestopia, Mesen and ares. Unko's cycle trace enters the IRQ-vector/BRK loop
  at the bank-switch/illegal-opcode sites and never enables a visible screen;
  the same header originates from mapper 1 and the retail ROMs share the same
  reset path.

These are broken modified dumps (likely misapplied patches/multicart
adaptive code), not an unko mapper defect; no bounded emulator fix is
justified. Keep the rows unmeasured and exclude them from accuracy work.

#### Other mapper 268 deferred rows after the Coolboy fix (2026-12-16)

Retesting the uniform-blank/unmeasured mapper 268 rows with the fixed core:

- **8 Eyes (USA, Europe) (Pixel Heart)** (m268/s0, CHR-RAM byte11 $0B =
  128 KiB): unko now renders a 7-colour screen from frame 93; Mesen's
  400-frame capture shows the same image from frame 91. Frames 93-399 are
  pixel-identical after normalising the black alias (unko 0x3F vs Mesen
  0x0F); only a 2-frame boot-transition lead remains.
- **Data East All-Star Collection (USA) (Retro-Bit)** (m268/s0): unko's
  400-frame capture matches Mesen exactly on all 370 scored frames 30-399 at
  constant shift -1.
- **Shadow of the Ninja (USA) (Limited Run Games)** (m268/s1): unko now
  renders 4-7 colours (from frame 82); the Mesen 400-frame capture is mostly
  uniform colour 14, so the two engines are not yet reconciled.
- **Rod Land (World) (Retro-Bit)** 256/512 KiB (m268/s1): unko now renders
  the 2-colour screen from ~frame 270; the Mesen capture differs (mostly
  uniform colour 14 with occasional pixels), still unreconciled.
- **Exploding Fist (USA)** and **Metal Storm (World) (Retro-Bit)** (m268/s0)
  were uniform at 400 frames in unko at the time of this pass; both were
  fixed on 2026-12-17 (PRG A17 mask bit 6 and normal GNROM mode) and now
  match FCEUX on 370/370 frames 30..399 at shift 0. See the 2026-12-17
  mapper 268 section.

### Remaining uniform-blank oracle rows sweep (2026-12-16)

Ran the current unko core on all 25 remaining rows that still carry the
uniform-blank oracle error. Unko renders >1 colour on 24 of 25 (the exception
is Overlord Beta, already documented as Fill-0xFF power-on RAM). This alone
shows the rows are mostly oracle-limitation entries, not unko blank renders.

Second-oracle checks where Nestopia supports the board:

| Row | Mapper | Unko vs Nestopia (frames 30-119) |
|---|---|---|
| 2-in-1 - Shuang Wang Ji (Asia) (Pirate) | 215 | 90/90 exact, shift -2 |
| Mortal Kombat 3 - Extra 60 (Asia) (En) (Pirate) | 215 | 90/90 exact, shift -1 |
| Mortal Kombat 3 - Extra 60 (Taiwan) (En) (Pirate) | 215 | 90/90 exact, shift -1 |
| Nintendo Campus Challenge 1991 (USA) (Competition Cart) [b] | 555 | 90/90 exact, shift -8 |
| Nintendo World Championships 1990 (USA) (Competition Cart) | 105 | 90/90 exact, shift -8 |
| Thunderbolt Fighting Plane (World) (QUByte Classics) | 115 | 90/90 exact, shift -1 |

Nestopia rejects the remaining boards: m272 (Akumajou Special pirate, Castlevania
III pirate), m446 (A Boy and His Blob / Maniac Mansion / S.C.A.T. LRG), m470
(Battletoads-Double Dragon Retro-Bit), m547 (Idemitsu, NHK Gakuen x3), m552
(Kyuukyoku Harikiri x3, SD Keiji), m538 (Super Soccer Champion). Unko renders
4-9 colours on all of them; no second oracle result was obtained in this pass
(Mesen captures for these mappers take over 2 minutes per 120-frame capture
with the Lua index decode). They remain oracle-blocked rows, not demonstrated
unko defects.

Correction 2026-12-17: the four m552 rows are no longer oracle-blocked;
MesenCE provides a valid second oracle for mapper 552 (see the 2026-12-17
MesenCE section). puNES also provides second-oracle captures for m272
(Akumajou Special and Castlevania III pirates), m446 (A Boy and His Blob /
Maniac Mansion / S.C.A.T. LRG) and m538 (Super Soccer Champion); the Blob
row needed the mapper-446 submapper-2 `$5003` oracle mask fix and unko's
`$5005` bit-2/SKROM CHR fix (`7f63b377`), and m538 has an open `$2002`
race residual (see the 2026-12-17 puNES section).

### Shadow of the Ninja / Rod Land mapper 268 captures are not valid oracles (2026-12-16)

The 400-frame Mesen captures for the two remaining m268/s1 re-releases are
not valid oracles:

- Shadow of the Ninja (USA) (Limited Run Games): Mesen reports
  unmatched_pixels=54396; sampled frames at 100 and 399 are uniform colour
  14 (one index value, no 0xFFFF in the final sequence).
- Rod Land (World) (Retro-Bit) (512KiB): Mesen reports unmatched_pixels=19658
  and frames 100/399 contain 522/523 0xFFFF pixels plus colour 14, while
  unko renders a stable 2-colour screen from frame ~270.
- Nestopia rejects mapper 268. At the time of this 2026-12-16 pass no valid
  second-oracle capture existed; FCEUX 2.8.1 now provides one for both
  re-releases (see the 2026-12-17 section). ares still cannot score mapper
  268, so these rows remain unscored in the ares ledger rather than unko
  defects.

### FCEUX second-oracle sweep for custom boards (2026-12-16)

A 120-frame FCEUX capture pass was run over the remaining uniform-blank
custom-board rows:

- **Battletoads-Double Dragon (USA, Europe) (Retro-Bit)** (m470): unko and
  FCEUX match on **90/90 frames 30-119** at constant shift +1.
- **Idemitsu - Space College** and the three **NHK Gakuen** rows (m547):
  FCEUX captures complete, but differ from unko (at frame 119 unko has 4
  colours while FCEUX shows mostly colours 15/32; ~5385 pixels differ per
  frame). FCEUX's mapper 547 support may be partial; the discrepancy is not
  resolved and no unko defect is claimed.
  - Correction 2026-12-17: FCEUX 2.8.1 supports mapper #547 (`KONAMI QTAi
    Board`); the discrepancy was a real unko QTRAM/CHR bug, fixed in
    `a1befe3d`. The residual 448-pixel steady difference is power-on PRG-RAM
    fill, not partial FCEUX support; see the 2026-12-17 section.
- FCEUX failed or timed out loading/capturing the m272 (Akumajou Special
  pirate, Castlevania III pirate), m446 (A Boy and His Blob / Maniac Mansion /
  S.C.A.T. LRG) and m552 (Kyuukyoku Harikiri x3, SD Keiji) rows.
  Super Soccer Champion (m538) was not reached before the batch timeout.
  No leftover FCEUX/cage processes remain.
  - Correction 2026-12-17: MesenCE provides a valid second oracle for the
    four m552 rows; FCEUX 2.8.1 still reports mapper 552 unsupported. See
    the 2026-12-17 MesenCE section.
  - Correction 2026-12-17: puNES provides second-oracle captures for the
    m272 (Akumajou Special / Castlevania III pirates), m446 (A Boy and His
    Blob / Maniac Mansion / S.C.A.T. LRG) and m538 (Super Soccer Champion)
    rows; the Blob row needed the mapper-446 submapper-2 `$5003` oracle
    mask fix and unko's `$5005` bit-2/SKROM CHR fix (`7f63b377`), and
    m538 has the `$2002` race caveat. See the 2026-12-17 puNES section.

### Mapper 547 Q-Ta fix and mapper 268 FCEUX validation (2026-12-17)

Commit `a1befe3d` fixes the Konami Q-Ta/VRC5 mapper 547 implementation:
QTRAM shadow nametable writes when `$DA00` bit 0 is set, a separate 8 KiB
CHR-RAM from the 128 KiB Kanji CHR-ROM, background CHR banking from the
latched QTRAM byte with sprite `$D500`/A12 CHR-RAM, 16 KiB PRG-RAM sizing,
the `$D000`/`$D100` WRAM bank bits, the 0x24-entry glyph page table, and
QTRAM reconnect on save-state load.

FCEUX build 2.8.1 (`/home/linuxbrew/.linuxbrew/bin/fceux`) identifies mapper
#547 as `KONAMI QTAi Board` and its capture is valid (`unmatched_pixels=0`).
FCEUX's mapper 547 support is real, not partial.

Capture comparison over 120 frames (256x240 u16 index sequence, shift 0 best):

- **Idemitsu - Space College** before the fix: frame 30 ~92.79% pixel
  agreement, unko rendered 4 colours vs FCEUX 2. After the fix with the
  shipped 0xFF PRG-RAM fill: frames 30..119 **99.2820%** pixel agreement,
  0/90 exact frames; frame 30 ~99.45% (`61105/61440`, 335 pixels differ);
  steady frames 60/119 `60992/61440` equal, 448 pixels differ; both render
  only colours `(15,32)`.
- A temporary zero-fill experiment (reverted, not shipped): frames 30..119
  **99.993%** pixel agreement and **90/90 exact** frames; all frames 107/120
  exact. This proves the 448-pixel residual is power-on PRG-RAM fill (`0xFF`
  vs FCEUX zero), not mapper 547 rendering.
- **NHK Gakuen - Space School - Sansu 5 Nen (Jou)** after the fix with the
  shipped 0xFF fill: frames 30..119 **99.2871%** pixel agreement, 0/90 exact
  frames, the same 448-pixel steady difference and colour counts. The same
  power-on WRAM mechanism applies: game routine `$A666` inspects WRAM
  `$6010` across banks `$40..$42` and derives flags `$7D/$7E` -> `$75/$76`;
  `$75/$76=3` under 0xFF selects the `$A63E` table and `$A65E+6` glyph
  branch, while zero fill selects `$A64A` and `$A65E+0`.

Default Fill (0xFF) policy is unchanged to match the ares convention. The
four rows remain unscored in the ares ledger because ares' capture is a
uniform blank frame (board unsupported by the oracle).

FCEUX 2.8.1 also supports mapper #268 (`AA6023/AA6023B`, submapper 1), which
validates the two remaining m268/s1 re-releases as a second oracle (Mesen's
captures remain invalid; ares still cannot score mapper 268). Captures over
120 frames, unko vs FCEUX, shift 0 best:

- **Shadow of the Ninja (USA) (Limited Run Games)**: **89/90 exact frames
  30..119**. Only frame 82 differs (unko mixed colour 15/14 partial
  transition vs FCEUX all backdrop 15). FCEUX's warning of 27136 pixels with
  no palette entry occurs on boot frame 8 (outside scored frames 30..119);
  the capture is repeatable.
- **Rod Land (World) (Retro-Bit) (512KiB)**: **90/90 exact frames 30..119**,
  `unmatched_pixels=0`.
- **Rod Land (World) (Retro-Bit) (256KiB)**: **90/90 exact frames 30..119**,
  `unmatched_pixels=0`.

### MesenCE second-oracle validation for mapper 552 (2026-12-17)

MesenCE provides a valid second oracle for the four Taito X1-017 / mapper 552
rows. The capture build is from `/var/home/Lordra/ai/refs/mesence`, run with
`MESEN_DOTNET_ROOT=/home/linuxbrew/.linuxbrew/Cellar/dotnet@10/10.0.405/libexec`;
all four captures are 120 frames, start=5 (absolute frames 5..124), with
`unmatched_pixels=0` and `ambiguous_pixels=0`. Unko vs MesenCE, frames
30..119:

- **Kyuukyoku Harikiri Koushien (Japan)**: **90/90 exact** frames 30..119 at
  shift -7 (boot offset; very close shifts drop off; best by exact count).
- **Kyuukyoku Harikiri Stadium - Heisei Gannen Ban (Japan)**: **90/90 exact**
  frames 30..119 at shift -6.
- **Kyuukyoku Harikiri Stadium III (Japan)**: **90/90 exact** frames 30..119;
  static screen so shifts -10..0 all match.
- **SD Keiji - Blader (Japan)**: **90/90 exact** frames 30..119; static
  screen so shifts -10..0 all match.

FCEUX 2.8.1 still reports mapper 552 unsupported; MesenCE is the valid second
oracle. ares still renders a uniform blank frame for these rows, so they stay
status error/unscored in the ares ledger and only `note` fields were added.

The remaining m272 (Akumajou/Castlevania pirates), m446 (A Boy and His Blob /
Maniac Mansion / S.C.A.T. LRG) and m538 (Super Soccer Champion) rows still
have no second oracle: FCEUX reports mapper unsupported, and this MesenCE
headless capture hangs with 0 frames (empty raw.log) on those mapper boards.
The Super Soccer Champion ROM is
`Super_Soccer_Champion__Asia___Ja___Pirate_.nes`; its MesenCE capture timed
out with 0 frames.

Correction 2026-12-17: puNES provides second-oracle captures for these m272,
m446 and m538 rows; the Blob row needed the mapper-446 submapper-2 `$5003`
oracle mask fix and unko's `$5005` bit-2/SKROM CHR fix (`7f63b377`), and
m538 has an open `$2002` race residual (see the 2026-12-17 puNES section).

### puNES second-oracle validation for mappers 272, 446 and 538 and mapper-446 SKROM CHR fix (2026-12-17)

puNES 0.112 is built locally from <https://github.com/punesemu/puNES> at commit
`b1758ec26a3d6da10abf50dc184fa837236c5f61` (version string `0.112`) at
`/tmp/opencode/nes-check/punes-src/build-oracle/src/punes`, with Qt 6.12.1
and `PKG_CONFIG_PATH` including
`/home/linuxbrew/.linuxbrew/Cellar/systemd/262.2/lib/pkgconfig`.

Local oracle-only patches (none copied into unko): Qt6 `QFileInfo` compile
fix; l7zip archive support stubbed (not needed for `.nes`); env-gated
`PUNES_DUMP`/`PUNES_DUMP_FRAMES` frame dump hook in `src/video/gfx.c`
gated on `!info.no_rom`; temporary mapper-446 `fprintf` register logging;
and a mapper-446 submapper-2 `$5003` mask polarity fix (`prg_mask` returns
`reg[3]` for submapper 2, `~reg[3]` otherwise), matching the NESdev wiki.

Captures are 120 frames per ROM, dumped from the completed NES buffer after
ROM load; every capture reports `NONZERO_HI=0` and palette indices <= 63.
Comparisons use frames 30..119 (unko idxseq vs puNES idxseq):

| ROM | Mapper | Unko vs puNES (frames 30..119) |
|---|---|---|
| Akumajou Special - Boku Dracula-kun (Japan) (Pirate) | 272 | 90/90 exact, shift -1 |
| Castle Vania III (Asia) (Ja) (Pirate) | 272 | 90/90 exact, shift -1 |
| Maniac Mansion (USA) (Limited Run Games) | 446 | 90/90 exact, shift -1 |
| S.C.A.T. - Special Cybernetic Attack Team (USA) (Limited Run Games) | 446 | 90/90 exact, shift -1 |
| David Crane's A Boy and His Blob - Trouble on Blobolonia (USA) (Limited Run Games) | 446 submapper 2 | 90/90 exact, shift -3, after unko commit `7f63b377` |
| Super Soccer Champion (Asia) (Ja) (Pirate) | 538 | 82/90 exact, shift -1; 8 differing transition frames |

### Mapper-446 SKROM CHR-RAM defect and fix (2026-12-17)

Before commit `7f63b377`, A Boy and His Blob (m446/s2) scored 80/90 at shift
-3 with frames 110..119 differing: unko rendered 7 colours and differed from
the retail USA title by 43,348 pixels. The puNES register log showed the
board locked to SNROM/MMC1 (`$5000=86`), `$5005=84`, `$5004=04`,
`$5006=00`, and the inner MMC1 in 4 KiB CHR mode with chr0=0/chr1=4 (puNES
logged `MMC1CHR addr=1000 val=0004`). Unko ignored the inner MMC1 CHR banks
for locked SKROM and used bit 4 instead of bit 2 for the `$5005`
write-protect. Commit `7f63b377` makes locked SKROM sync the aux CHR banks
from the inner MMC1 control/chr0/chr1 with the `$5004` mask and outer rules,
and uses `$5005` bit 2 for protect; it adds regression test
`supervisor_446_locked_skrom_chr_banks`. The `supervisor_446` tests pass
7/7 and the full `unko-nes` crate test run passes 589 tests.

After the fix, Blob's title frame matches the retail USA title frame 11 on
61,084/61,440 pixels. The only 356 differing pixels are y=203..209,
x=34..152, colour 23 -> 7, consistent with the Limited Run Games variant
text line.

### Super Soccer Champion m538 residual is the `$2002` vblank race (2026-12-17)

The 300-frame unko and puNES captures show the same screen sequence but the
animation changes every 15 frames in unko and every 14 frames in puNES. The
game code in fixed bank 15 at `$F8C4` is `LDX #$0E`, then a loop at
`$F8C6` (`LDA $2002` / `BPL` / `DEX` / `BNE`); `$F8DD` writes the
palette from RAM `$50-$57`. An unko 80-frame cycle trace shows palette
updates every 446,615 cycles (~15 frames) with one 59,560-cycle (~2-frame)
gap per poll loop in the `F8CB` deltas. This is the `$2002`
vblank-read/flag-suppression race that unko models (`ppu.rs`
`vblank_suppressed`/`vblank_suppress_dot`; the docs already record
`ppu_vbl_nmi` 12/12 and the accepted `$2002` race divergences). puNES
produces 14-frame intervals. Treat the 8 differing transition frames as a
puNES/unko `$2002` race timing residual, not a mapper-538 defect; no unko
change is claimed.

FCEUX 2.8.1 and Nestopia still report these mappers unsupported, and ares
renders a uniform blank frame for these rows. They remain status error /
unscored in the ares ledger, and only `note` fields were added;
docs/nes-accuracy-not-100.md and docs/nes-accuracy-not-100.csv are unchanged.

### Mapper 268 Coolboy PRG A17 and GNROM-mode fixes (2026-12-17)

Two unko mapper 268 (Coolboy / MINDKIDS AA6023) defects explained the
remaining uniform screens for Exploding Fist (USA) and Metal Storm (World)
(Retro-Bit):

1. **PRG A17 mask bit.** Commit `06333059` fixes `Coolboy::map_bank`, which
   used `outer0` bit 7 (the CHR A17 mask) for PRG A17 selection. The
   mapper-268 NESdev `$xxx0` diagram assigns bit 6 (B) to the PRG A17 mask
   and bit 7 (A) to the CHR A17 mask. The test
   `cart::tests::coolboy_prg_a17_mask_uses_bit6` covers bit 6 versus bit 7
   independently, and `cart::tests::coolboy_maps_outer_prg_banks` was
   corrected. This made Metal Storm (World) (Retro-Bit) match FCEUX.
2. **Normal GNROM mode and `$xxx2` CHR offset/mask/lock.** Commit `1acdc048`
   implements the normal mapper 224/268 GNROM mode (`$xxx3` bit 4): PRG
   A16..A13 come from the QQ/L/R bits and CPU A14/A13 with the existing
   high-bit outer/MMC3 masks, and `$xxx2` STTT MMMM handles the CHR offset,
   mask and lock. Tests added:
   `cart::tests::coolboy_gnrom_prg_banks_l32_and_l16` and
   `cart::tests::coolboy_gnrom_chr_offset_mask_lock_and_mmc3_return`.

Before these fixes unko rendered uniform colour 14 for 1000 frames on
Exploding Fist and crashed into a `$0000` BRK after entering GNROM mode;
Metal Storm was uniform colour 14 for 400/1000 frames. FCEUX 2.8.1 shows
content from about frame 250 for Exploding Fist and about frame 145 for
Metal Storm.

FCEUX 2.8.1 captures (400 frames, frames 30..399 scored, shift 0):

| Title | Exact frames (30..399) | Equal pixels |
|---|---:|---:|
| Exploding Fist (USA) | 370/370 | 22,732,800/22,732,800 |
| Metal Storm (World) (Retro-Bit) | 370/370 | 22,732,800/22,732,800 |

Both captures carry FCEUX's known `unmatched_pixels=27136` warning on boot
frame 8 (outside the scored frames): frames 1..8 differ, frame 0 is equal,
and frames 30..399 are all exact. The capture and verification artifacts are
under `/tmp/opencode/nes-check/m268-fist-storm/` and
`/tmp/opencode/nes-check/m268-gnrom-verify/`.

Tests: the 6/6 Coolboy tests pass; the full `unko-nes` run passes 592 lib
tests plus the integration and doc suites; clippy and fmt are clean.

Regression controls: rechecking all available mapper-268 captures with the
fixed unko after both commits (captures under
`/tmp/opencode/nes-check/m268-regress/`) leaves the earlier results
unchanged:

- **8 Eyes (USA, Europe) (Pixel Heart)** 400 frames vs Mesen: 370/370 frames
  30..399 equal on pixels (22,732,800/22,732,800) after black-alias
  normalisation (unko 0x3F vs Mesen 0x0F) at absolute shift -2 (raw idxseq
  shift -5 with Mesen start=3); only 55/370 raw frames exact because of the
  alias.
- **Data East All-Star Collection (USA) (Retro-Bit)** 400 frames vs Mesen:
  370/370 exact frames 30..399 at absolute shift -1 (raw idxseq shift -4 with
  Mesen start=3), 22,732,800/22,732,800 pixels equal.
- **Shadow of the Ninja (USA) (Limited Run Games)** 120 frames vs FCEUX:
  89/90 exact frames 30..119, only frame 82 differs (unchanged).
- **Rod Land (World) (Retro-Bit)** 512 KiB and 256 KiB, 120 frames vs FCEUX:
  90/90 exact frames 30..119 each (unchanged).
- **Star Wars (USA) (Limited Run Games)** revalidation: 87/90 exact frames
  30..119 at shift +1 (5,345,280/5,529,600 pixels after black-alias
  normalisation; only frames 82..84 differ, uniform colour 14 vs 15 boot
  blank transition), consistent with the prior 358/370 shift +1 note.

Caveats:

- Only normal GNROM mode (`$xxx3` bit 4 set, bit 6 clear) is implemented;
  the weird-mode `$40`/`$50` quirks remain open.
- The `$xxx2` TTT nonzero prompt-895 semantics use an active-high mask that
  clears A16/A15/A14 (`A16..A14 = MMMM & ~TTT`) matching the
  AA6023/NES_MiSTer decode needed by Exploding Fist (`$6002=03`); the FCEUX
  probe ignored nonzero TTT and shipped ROMs use TTT=0.
- `outer2` was added to the serialized Coolboy state: new save states
  include it, and the existing state format/version note is not changed.
- ares still cannot measure mapper 268 (the core does not support it and the
  capture is uniform blank). Both rows keep status `ok`, `video_pct` null,
  `excluded_frames` 90 and `scored_frames` 0 in the ares ledger, so the
  headline stays **97** unique contents below 100 and **36** unmeasured, and
  `docs/nes-accuracy-not-100.md`/`.csv` are unchanged.

### Mapper 268 submapper 8 CHR-RAM write-protect fix (2026-12-17)

The earlier 2026-12-17 mapper 268 section recorded the PRG A17 mask and
normal GNROM-mode fixes (normal GNROM mode only); Star Wars - The Empire
Strikes Back (USA) (Limited Run Games), mapper 268 submapper 8 with 2 MiB
PRG and 256 KiB CHR-RAM, still differed from
FCEUX and puNES on a constant 144 pixels (bbox x32..229, y33..166; unko
background colour 15 against FCEUX/puNES foreground colours 23/18 or 7/2,
12 stars) while FCEUX and puNES matched 370/370 frames 30..399.

The FCEUX write log
(`/tmp/opencode/nes-check/m268-fist-storm/esb-fceux-writes.log`) shows
`$6000=06`, `$6001=90`, `$6002=00`, `$6003=00` at frame 10 and
`$6000=10`, `$6001=80`, `$6002=00`, `$6003=80` at frame 142. On
submapper 8 `$xxx0` bit 4 is CHR-RAM write-protect rather than PRG A23, and
`$xxx3` bit 7 is lockout.

Commit `ba104053` fixes it: Coolboy stores the submapper, submapper 8/9
`$xxx0` bit 4 write-protects CHR-RAM through `Mapper::chr_ram_writable`
gating the PPU `$2007` CHR-RAM write path (synced in System construction,
`refresh_chr` and `sync_cartridge`), and submapper 8/9 `outer_bits` drops
the outer0 bit 4/5 A23/A24 offsets and outer1 KK bits 3:2 while keeping
outer1 bit 4 (A20/J) as ESB/FCEUX relies on it. Tests added:
`coolboy_submapper8_chr_ram_write_protect`,
`coolboy_submapper8_bit4_does_not_bank_prg` and
`system::tests::coolboy_submapper8_chr_ram_write_protect_through_2007` (the
system test failed without the PPU gate). The 9/9 Coolboy tests pass, the
full `unko-nes` test run passes 595 lib tests plus the integration and doc
suites, and clippy/fmt are clean.

After the fix, the 400-frame unko capture
(`/var/tmp/nes-followups/esb-fix2/unko.idxseq`) matches:

- puNES (`/tmp/opencode/nes-check/esb-lrg/punes/esb.idxseq`): 370/370 exact
  frames 30..399 at raw idxseq shift -1, 22,732,800/22,732,800 pixels equal;
  the 144-pixel star diff is gone.
- FCEUX (`/tmp/opencode/nes-check/esb-lrg/fceux400/frame.raw.idxseq`):
  369/369 comparable frames exact at raw idxseq shift +1 (frame 399 has no
  +1 capture frame), all 22,671,360 comparable pixels equal. The FCEUX vs
  puNES baseline is 370/370 at raw shift -2.

Spot checks: Exploding Fist 370/370 vs FCEUX at shift 0 and Metal Storm
370/370 vs FCEUX at shift 0 are unchanged; the 120-frame Star Wars LRG trace
is identical to the previous unko capture (120/120 frames, 89/90 vs FCEUX
best, no regression).

Caveat: ares still cannot score mapper 268. The ESB row remains status `ok`,
`video_pct` null, `excluded_frames` 90 and `scored_frames` 0, so the
headline and generated `docs/nes-accuracy-not-100.md`/`.csv` are unchanged.
### Mapper 268 MMC3 power-on bank defaults and Fengchen/Saiwai validation (2026-12-17)

`Coolboy` (mapper 268) initialized its MMC3 `bank_data` register array to
all zero. FCEUX and puNES power the MMC3 up with the flat defaults R0=0,
R1=2, R2=4, R3=5, R4=6, R5=7, R6=0, R7=1, which map the 8 KiB CHR-RAM
across the PPU slots as [0,1,2,3,4,5,6,7] and, on 512 KiB PRG, map
`$8000`/`$A000` to banks 0/1. Previously the all-zero registers produced
the CHR map [0,1,0,1,0,0,0,0] (slots 4..7 all bank 0) instead of the flat
[0,1,2,3,4,5,6,7] layout.

Commit `2e99d2b3` initializes `Coolboy::bank_data` to
`[0, 2, 4, 5, 6, 7, 0, 1]`. Tests added:
`cart::tests::coolboy_power_on_chr_ram_map_is_flat` (old CHR map
[0,1,0,1,0,0,0,0], now [0,1,2,3,4,5,6,7]),
`cart::tests::coolboy_power_on_prg_map` (old `$A000` bank 0, now bank 1
on 512 KiB) and
`cart::tests::coolboy_mmc3_writes_override_power_on_defaults`. The 9/9
Coolboy tests pass; the full `unko-nes` run passes 595 lib tests plus the
integration and doc suites; clippy and fmt are clean.

**Fengchen Yixialu (China) (Unl)** (m268/s0, 512 KiB PRG / 8 KiB CHR-RAM)
never writes the MMC3 CHR registers: the FCEUX write log
(`/tmp/opencode/nes-check/m268-feng/allwrites.log`) shows only PRG
`$8000`/`$8001` writes and `$6003=0x80` lockout, with no
`$8000=00..05` CHR register writes. Before the fix unko matched only
1,070,010/5,529,600 pixels (19.351%) against FCEUX/puNES. After the fix:

| Comparison | Exact frames 30..119 | Equal pixels |
|---|---:|---:|
| unko vs FCEUX (shift 0) | 90/90 | 5,529,600/5,529,600 |
| unko vs puNES (shift -3) | 90/90 | 5,529,600/5,529,600 |

The puNES comparison is 99.886% same-index, matching the FCEUX-vs-puNES
capture offset.

**Saiwai Qixia Zhuan (China) (Unl)** (m268/s0) after the fix matches FCEUX
on **90/90 exact frames** 30..119 at shift 0 (was 0/90 exact before the
fix).

Spot-checked existing mapper-268 captures are unchanged (byte-identical
traces/idxseq): Metal Storm, Exploding Fist, Data East, 8 Eyes, Shadow of
the Ninja LRG, Star Wars LRG and Rod Land 512/256 KiB. (ESB LRG was not a
regression target for this spot check because PR #36's s8 fix was not merged
into the branch base at the time.)

ares still cannot score mapper 268 (unsupported / uniform blank), so the
title rows stay status `ok` with the geometry metric unchanged and the
headline is unchanged. The ledger note records this fix and validation.

### Mapper 268 Coolboy `$A001` PRG-RAM gating: synthetic probe and fix (2026-12-18)

A synthetic mapper-268 probe (`/tmp/opencode/nes-check/m268-all-probe/gen.py`,
46 result bytes rendered as background bits, plus the CHR probe in
`gen_chr.py`) was run on FCEUX 2.8.1, puNES 0.112 and unko across
submappers 0/1/2/3/8/9. The probe confirms the outer-register window,
mirroring, lockout, GNROM PRG/CHR mapping, CHR mode 0/1 mapping and the
`$xxx0` CHR mask/alternate-A17 bit agree with at least one oracle (the
remaining differences are FCEUX ignoring nonzero `$xxx2` TTT and puNES
aliasing `$7000-$7FFF` for even submappers and enforcing lockout in
GNROM mode, both already recorded as oracle quirks).

The probe exposed one real unko defect: `Coolboy` ignored the MMC3
`$A001` PRG-RAM bits. Before the fix, after `$A001=0x00` a write of `0x34`
to `$6FF7` was retained and read back as `0x34`; after `$A001=0xC0` a
write of `0x56` was also accepted. puNES models the standard chip enable
(`$A001` bit 7) and write protect (`$A001` bit 6): `$A001=0x00` disables
reads and writes, `$A001=0xC0` allows reads and blocks writes. unko's
general `Mmc3` mapper already modelled both bits.

Commit `28c8e10e` adds `ram_enabled` and `ram_write_protect` to
`Coolboy` (power-on true/false, matching `Mmc3` and preserving behaviour
before an explicit `$A001` write), decodes `$A001`, returns 0 from
`$6000-$7FFF` while disabled, and gates both overlay and ordinary
PRG-RAM writes while still updating outer registers. The regression test
`cart::tests::coolboy_a001_controls_prg_ram_access` failed on the base
(`left: 18, right: 0` after disabling and reading back `0x12`), and passes
after the fix. The 7/7 Coolboy tests pass; `unko-nes` full tests, clippy
and fmt were recorded clean by the implementing builder. The fixed CLI
probe now reports the `$A001` fields as `12 00 00 12 12 12 12 00`
(disabled read modelled as 0 per the existing `Mmc3` convention; puNES
returns open bus there).

Because the new `$A001` fields change the state payload, the NES state magic is
bumped to `UNKOST25`: older pre-bump builds reject `UNKOST25` at the
magic/version check. The current core reads both `UNKOST24` and `UNKOST25`
states (still writing only `UNKOST25`), so legacy `UNKOST24` save files resume
after the upgrade; `UNKOST22`/`UNKOST23` and unknown magics remain rejected.
`Coolboy` keeps the pre-`$A001` fields as the serialized prefix and appends
the two flags. `System::load_state` selects `load_legacy_state` for
`UNKOST24`, where `Coolboy::load_legacy_state` appends the two missing
default flag bytes (enabled/unprotected) before decoding with
`reject_trailing_bytes`; `Coolboy::load_state` does not retry short payloads
and current-format loads have no fallback, so an exact `UNKOST24` Coolboy
payload loads with PRG-RAM enabled and writable while a one-byte-short
`UNKOST25` payload still fails without replacing live state. Tests
`coolboy_state_loads_pre_a001_layout_with_defaults`,
`coolboy_state_rejects_one_byte_short_payload_without_replacing_live_state`,
`coolboy_state_preserves_a001_prg_ram_gating`,
`system::tests::load_state_accepts_legacy_unkost24_magic_and_restores_state`
and
`system::tests::load_state_accepts_legacy_unkost24_coolboy_state_with_prg_ram_defaults`
cover legacy loading, malformed short data and round-trip preservation of
both `$A001` bits.

A follow-up restricts debugger write acceptance for Coolboy's `$6000-$7FFF`
path to writes the board actually accepts (`prg_write_accepted`): PRG-RAM
writes report false while disabled or write-protected by `$A001`, outer bank
writes report false under `$xxx3` lockout except outer-register index 2
(`address & 7 == 2`, including mirrors across the selected 4 KiB outer
window), which the mapper exempts and still accepts; mapper 268 submapper 2
selects the `$7000-$7FFF` window, so `$7002` is still accepted after
`$7003=0x80` even while `$A001` write-protects PRG-RAM. CPU-bus writes are
unchanged.
`debug_poke` reports a rejected write only when neither the outer register
nor overlay RAM accepts the write; overlay RAM may still accept even when the
outer register is locked.
On ordinary app exit with a legacy-format active slot and no empty slot, the
app now backs up the legacy state plus `.thumb`/`.meta` sidecars to
`.legacy[.N]` (create-new, never overwriting existing backups) before
publishing the new `UNKOST25` checkpoint; explicit Stop still retains the
running game on first refusal. This exit recovery applies only to eligible
non-FDS sessions: for FDS sessions, exit legacy active-slot eviction is
refused even when no empty slot exists, so FDS progress is not saved by exit
recovery.

### Shuihu Xin Zhuan 2-pixel residual: frame timing, not scroll/priority (2026-12-18)

The remaining Shuihu Xin Zhuan (China) (Unl) (mapper 268 submapper 0,
256 KiB PRG + 256 KiB CHR-ROM) disagreement against the 120-frame puNES
capture looked like a 2-pixel horizontal background shift in fixed-index
comparisons. It is not a PPU scroll, sprite/background priority or OAM
composition defect. The evidence is in `/var/tmp/nes-followups/m268-probe/`
and `/tmp/opencode/nes-check/m268-all-probe/`.

- **Equivalent scroll states are pixel-identical.** Runs of identical
  consecutive frames give 35 unko states and 31 puNES states. Every common
  distinct state matches exactly in order: unko U01..U31 equals puNES
  P00..P30 at 61,440/61,440 pixels each, including sprites. Unko OAM dumps
  at frames 13/16/19/22/30/40 show the sprite X bytes moving with the
  scroll state, so the matching pixels include the visible OAM result.
- **The game does write the same `$2005` scroll values.** In unko the
  scroll X variable is CPU RAM `$00B8`: 02, 04, ..., 46. The 80-frame bus
  trace logs `$2005` write pairs at PC `FC98`/`FC9D` in 73 of the 80
  frames — every frame that takes its vblank NMI; the seven frames without
  a write are the missed-NMI intervals described below. Those writes follow
  the same three-frame cadence as the FCEUX log: X 02 for three written
  frames, then 04 for three, etc. FCEUX writes the same sequence on frames
  14..119 (changes every three frames from 02 through 48).
- **Unko's occasional longer frame runs are missed NMIs, not scrolls.**
  In 80 traced frames, seven intervals between `$4014` OAM-DMA writes are
  ~59,037 bus accesses (two frames) instead of ~29,257 (one frame):
  intervals following `$4014` events 18, 29, 39, 54, 58, 59 and 60.
  Each doubled interval contains one `$2005` pair, so one frame in it has
  no NMI, no `$4014` DMA, no `$2005` write and no scroll update; that
  produces the occasional 4-6 frame dwell. The game's vblank
  wait routine at `$CAB5-$CAC0` is a tight `LDA $2002 / BMI / LDA $2002 /
  BPL` loop; the bus trace includes `R 2002 80` at PC `CABA`, which
  clears the vblank flag. This is the already-recorded hardware `$2002`
  vblank-read / NMI-suppression race class (`nes-below-100-campaign.md`
  Phase B; `ppu_vbl_nmi` stays 12/12), not a mapper or scroll-register
  bug. FCEUX shows an OAM DMA every frame from frame 5 through 120.
- **The local puNES dump cannot supply frame-exact alignment.** Its
  oracle-only `PUNES_DUMP` hook is in `gfx_draw_screen()`, which puNES
  calls both at visible-frame completion (`src/core/ppu.c:858`) and from
  the GUI `timerEgds::s_draw_screen` timer (`src/gui/mainWindow.cpp:2991`).
  Its 120-frame sequence therefore has irregular duplicate/skip runs
  (3-5 frames per distinct state) and is not one-record-per-emulated-frame
  on animated content. Its distinct states still match unko in order.

Conclusion: the apparent 2-pixel shift is inter-oracle frame timing and
capture sampling (plus the accepted `$2002` race on seven unko frames),
not a PPU fine-X, priority or OAM bug. No unko code change or regression
test is claimed from this evidence.

### Mapper 224 and hybrid-header mapper 268 validation (2026-12-18)

The four local mapper-224 Coolboy titles match puNES 0.112 on 90/90 exact
frames 30..119 at shift 0 each: Jiqi Zhanshi Gaoda (China) (Pirate),
Sanguo Fengyun (China) (Jncota) (Unl), Tiejia Tuji (China) (Pirate) and
Xinghe Zhandui (China) (Pirate). Capture evidence is in
`/var/tmp/nes-followups/m224-check/`.

Zhong Zhuang Ji Bing (China) (Pirate), the local mapper-268 submapper-0
image whose header declares both 256 KiB CHR-ROM and a small CHR-RAM
region, matches FCEUX 2.8.1 on 370/370 exact frames 30..399 at shift -2
(unmatched_pixels=0) over 400 frames (`/var/tmp/nes-followups/m268-hybrid-400/`).
No hybrid `$xxx4` regression was observed in this window.

### Mapper 268 submapper layout families (2026-12-18)

Coolboy now models the documented NES 2.0 mapper 268 layout families
listed in `mapper-268.wiki`: submitters 2/3 (GHIL JKKx), 4/5 (ABCC DEEE
with 4 MiB offsets), 6/7 (dual PRG chip select and equal-half mapping),
and 10/11 (single-screen mirroring via outer0 S/C while preserving MMC3
A000 mirroring when S=1). The existing submapper 8/9 layout and CHR-RAM
write-protect behavior from PR #36 are unchanged. CHR-ROM boards now
apply the documented outer0 CHR A19/A18 (families 0/2/6 and 4/5) and
CHR A21/A20 (family 4/5) offset bits; CHR-RAM boards ignore them.

Synthetic fixtures in `cart.rs` cover the new families:
`coolboy_family2_prg_offsets_and_gnrom_l`,
`coolboy_family4_prg_offsets_masks_and_gnrom_l`,
`coolboy_family6_prg_dual_chip_select`,
`coolboy_family10_mirroring_and_offsets`, and
`coolboy_chr_rom_outer_offsets`, plus
`coolboy_submapper_register_window_bases` for submitters 0..11. Five
new tests failed on the pre-change base (family 2 PRG offset, family 4
PRG offset, family 6 chip select, family 10 mirroring, CHR-ROM offsets).
After the change: 15/15 Coolboy tests pass, the full `unko-nes` run
passes 601 lib tests plus integration/doc suites, and clippy/fmt are
clean (per dev-builder).

Still intentionally deferred: weird modes `$40`/`$50`, `$xxx5`, `$xxx4`
hybrid CHR-ROM/RAM, and `$5000-$5FFF` PRG-RAM bit 5. No local library
image uses the newly added layout families (local headers are 0/1/8
only), so this is specification fidelity with synthetic fixtures, not
real-ROM validation; the submapper 8 local-validation statement in the
preceding section still holds. The family 4/5 CHR offset bit labels
follow the NESdev wiki diagrams; FCEUX/puNES support for those
combinations is incomplete.
