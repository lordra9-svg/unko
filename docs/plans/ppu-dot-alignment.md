# PPU dot alignment project (scoped 2026-12-02)

## Problem

Four titles that no other lever explains share one root: the PPU's raster/fetch phase relative to the
CPU. At the same CPU cycle, unko's PPU dot counter runs **5 dots ahead of ares** (measured from
$2002 read logs: unko logs x = ares_x + 5). That constant offset decides which side of a $2002 poll each
engine is on, where a mid-frame $2007 write lands in the fetch pipeline, and therefore what a band of
scanlines renders.

Affected, with the measured first divergence:

| title | state | first divergence |
|---|---|---|
| Kid Dracula (World) | 0.000, renders only the backdrop | instruction 7828, $2002 poll, then a permanent split at 16338 |
| Castelian (Europe) | 79.629 | instruction 37045, NMI taken mid-upload |
| Super Turrican (Europe) | 84.082 | instruction 7340, $2002 poll, one-tile band |
| Ninja JaJaMaru's Big Adventure | 99.162 | 16/112 frames, band content differs, writes land 5 dots apart |

## What has already been tried, and what it proves

feat/vbl-timing (64281d39) implemented ares' flag/NMI **dot rule** alone: flag at line 241 dot 0, NMI at
dot 2, clear at pre-render dot 0, NMI release at dot 2, read-suppression one dot before.

Result on that binary (md5 f4911eb9): **net-negative** - 0 improved, 2 regressed (Bionic Commando
99.999 -> 99.997, Beta 100.000 -> 99.996), vbl_nmi_disable.nes pass -> F8 03, and none of the four
titles moved.

That is the important lesson: fixing only the flag's dot, while the raster stays 5 dots out of phase,
moves constants without moving the read. The project must align the **phase**, not just the rule.

## Plan

1. **Measure** the phase as a number, by matching CPU cycles between the two read logs (not record
   indices) across at least three titles. Confirm a constant 5, or characterise what it depends on. If it
   is not constant, stop - the project needs a different design.
2. **Align** the PPU start/advance to that phase, on top of the flag/NMI dot rule, with no per-title
   logic.
3. **Fail-before test** at CPU level: a synthetic bus that steps CPU cycles and asserts the PPU dot at a
   given cycle, plus a $2002 read at the boundary returning the ares value. It must fail on 4ab3cc51.
4. **Control set before anything else:** Kid Dracula, Castelian, Super Turrican, Ninja JaJaMaru,
   Doraemon (Rev 1), Tokoro-san, plus at least 24 perfect titles across mappers 0/1/2/3/4/7/9/66 -
   explicitly including Bionic Commando and its Beta, the two rows the flag-only branch regressed.
5. **Gate:** a vbl_nmi per-ROM table reported honestly, then the full 2,984-row shard_run revalidation on
   the candidate binary.

## Revert rule

One gain and no perfect row lost is the minimum to proceed to the full revalidation. Any perfect row
lost, or a net-zero result, means revert and record - exactly as the flag-only branch was handled.

## Risks

- The CPU/PPU interleave is core; a phase change touches every title.
- PAL and NTSC may not share the same phase; the control set must include both (the band work showed PAL
  rows are over-represented below 100).
- vbl_nmi is expected to move; that trade was authorised, but only in exchange for measured gains.
- A constant phase offset may be an artefact of capture framing rather than an emulator defect. Step 1
  exists to settle that before any code changes.


## Result: the phase is real, but it is not the targets' cause (2026-12-02)

Measured by joining the two read logs on CPU cycle (not record index):

| title | matched reads | unko_dot - ares_dot |
|---|---|---|
| Kid Dracula (World), NTSC | 8,167 | **+5 on 8,042**; the rest are line wraps of +5 |
| Castelian (Europe), PAL | 13,165 | +4 on 7,810, +5 on 5,189 (integer dither: unko advances 3-4 dots per CPU cycle, ares 3.2) |
| Super Turrican (Europe) | 7,921 | not comparable - different video standard (see below) |

A synthetic NROM probe (LDX #$00; LDA $2002; JMP) reads $2002 at line 0 dot 35 in ares; the aligned
build reads (0, 35), the baseline (0, 40).

The aligned branch (2556dffc, md5 e75e652d) moved the start dot from 340 to 335 and re-expressed the
flag/NMI rule at the shifted phase. With it, the read offset is **0 on 8,167 of 8,167 NTSC reads**, and
Doraemon and Tokoro-san both become frame-exact (Tokoro 99.9508 -> 100.0000, which removes one
below-100 row).

But **none of the four target titles moved**:

    Kid Dracula      0.0000 -> 0.0000
    Castelian       79.6291 -> 79.6291
    Super Turrican  84.0823 -> 84.0823
    Ninja JaJaMaru  99.1623 -> 99.1612

and the two Bionic Commando rows that sank the earlier flag-only branch regressed again (99.9993 ->
99.9966, 99.9996 -> 99.9965), with vbl_nmi_disable.nes still failing (F8 03).

**Verdict: not merged.** The phase measurement stands and is worth keeping as knowledge - the 5-dot
offset is exact on NTSC - but aligning it does not fix the titles it was scoped to, so the hypothesis
that the phase explains them is refuted. The branch is kept as a probe (feat/ppu-dot).

## What the project did surface: a region mismatch, not a timing one

Super Turrican's phase was not comparable because the two engines were running different video
standards. The ROM is NES 2.0 timing byte 12 = 0x2 (multi-region); unko maps only 1 -> PAL and 3 ->
DENDY, so it ran NTSC, while ares' database says PAL for that image.

A probe that forces PAL measures it at **97.976** instead of 84.082. A scan of all 7,047 ok rows against
the ares database (joined on sha256 without the header) finds **exactly one** video-standard mismatch -
this row. The fix belongs in the harness and the trace CLI, not in the header mapping: a blanket
"0x2 means PAL" rule would be wrong for other multi-region images.


## Correction: Super Turrican's score was measured against the wrong video standard (2026-12-02)

The row read 84.082 because the two engines were running different standards: the ROM is NES 2.0
timing byte 12 = 0x2 (multi-region), unko mapped only 1 -> PAL and 3 -> DENDY and therefore ran NTSC,
while the ares database says PAL for that image. The comparison was unko-NTSC against ares-PAL.

Measured properly, with both engines in PAL and the harness PAL mask applied (which is what the mask is
for - ares' PAL raster leaves a border unko does not replicate):

    84.0823  ->  99.9478

Two intermediate numbers that appeared while fixing this were artefacts and are recorded so they are not
mistaken for results:

- **97.976** came from a header-patched probe run through the NTSC path, i.e. PAL-vs-PAL but without the
  PAL mask;
- **99.948 from a post-construction set_region** was PAL timing applied after the PPU/APU phase had been
  primed with NTSC.

The landed fix is a constructor-level one: System::from_ines_timed, from_ines_traced_timed,
from_fds_timed and from_fds_traced_timed, routed through AccuracyCore::load and unko trace
--region ntsc|pal|dendy; rerun_index.py now passes the region to unko as well as setting ARES_REGION for
the oracle. The default path (no override, no ledger region) is unchanged, and twenty perfect NTSC
controls re-measured unchanged.

Effect on the campaign: **the count does not move**. 99.9478 is still below 100, so below-100 stays at
291. This corrects a wrong number on one row and removes the only video-standard mismatch in the ledger
(a scan of all 7,047 ok rows against the ares database found exactly this one).

## The PPU dot phase cannot land: it breaks the authoritative test ROMs (2026-12-02)

Starting the phase work turned up a blocking fact rather than a merge.

CI runs cargo test --workspace, and the ppu suite is part of it. On main that suite is 12/12 vbl_nmi plus
19/19 sprite. The aligned-phase branch is **7/12 vbl_nmi** (disable, even_odd_timing, off_timing,
suppression, timing all fail; the suite aborts at vbl_nmi_disable with F8 03).

That means the phase change cannot be merged at all: it would leave main's CI red permanently, and
AGENTS.md forbids weakening a check to make it pass. The "five ROM trade" is not a policy choice we can
take - it is a build that does not pass its own tests.

**What that implies about the 5-dot offset.** blargg's vbl_nmi suite is the authority on vblank/NMI
timing; if unko's current timing passes 12/12 and shifting the PPU five dots breaks five ROMs, then the
current timing is the correct one and the earlier "unko runs 5 dots ahead of ares" reading must be a
logging-convention difference between the two probes, not a phase error. The test harness mirrors
production exactly (ppu.dot = 35, before_dots = 2, 3 - before_dots after), so the failures are the
emulation's, not a harness artefact.

This also explains why aligning the phase fixed the $2002 read positions in the logs yet moved none of the
target titles: it was aligning two different measurement conventions, not the hardware.

## Consequence

The phase hypothesis is refuted by the authoritative suite, not merely unprofitable. feat/ppu-dot should
not be merged, and the revalidation started for it was stopped rather than spend compute proving a build
that cannot pass CI.

Kid Dracula, SMB+Duck Hunt, Castelian and Super Turrican therefore remain without a proven mechanism. What
is known is that main is blargg-correct, and that comparing unko and ares dot numbers across the two
probes is not a sound basis for a change.

