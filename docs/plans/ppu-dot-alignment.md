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

