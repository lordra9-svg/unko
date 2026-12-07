# Phase-class fix plan

**Status: proposal.** The phase model is merged off by default. This document is the plan for the only
route that can enable it: replacing the ad-hoc CPU/PPU stepping with a faithful scheduler, with hardware
or purpose-built test ROMs as the disambiguator. It is a multi-week effort with a real chance of failure.

## What is blocked

The phase class is the set of rows where unko differs from ares by a small timing offset: Dynamite Bowl
x2, Iron Tank x2, BTTF, Mito Koumon, Snake Rattle n Roll, Street Fighter 2010. The measured facts:

- the PPU event phase (flag hold/copy, NMI assert/release) is fixed relative to the frame by the
  `vbl_nmi` suites; moving it by any offset fails `even_odd_timing` and/or `clear_timing`;
- the CPU access phase (origin) trades the poll-sensitive rows against the split-sensitive rows:
  origin 0 keeps Snake/SF2010 and loses Iron Tank/BTTF; origin -1 does the reverse;
- the field-parity fix gives 9 gains but leaves Snake (99.63) and three 1-5 px rows;
- the read/write split fixes the 1-5 px rows but not Snake;
- the event-phase decoupling fails the hardware tests.

The coupling is that unko's CPU/PPU interleave is an approximation (a per-access split or a cumulative
schedule with one global phase). The hardware has more structure: the CPU bus access happens at a defined
tick within a cycle, the PPU consumes dots on a shared timeline, and the NMI is edge-latched at the PPU
dot but sampled by the CPU at the instruction's final cycle. Reproducing both behaviours needs that
structure, not another offset.

## Route A - ares-faithful scheduler (primary)

ares is ISC, may be adapted with attribution (`PROVENANCE.md`), and passes the same hardware suites. Port
its scheduler model rather than inventing one.

**Target invariants** (already documented in `docs/plans/cpu-ppu-interleave.md`):
- one timeline: CPU cycles consume a rational number of PPU dots per cycle;
- the bus access at a fixed tick within the cycle (ares: before the PPU processes that tick);
- the interrupt edge latched at the PPU dot; the CPU samples it at the instruction's final cycle;
- PPU events at the ares dots (hold at `vbs-1,340`, copy at `vbs,0`, NMI at `vbs,2`, clear/release at
  `L-2,340` / `L-1,2`).

**Stages**, each behind `UNKO_CPU_PPU_INTERLEAVE=ares`, default off, committed separately:

1. **Model + differential harness.** Finish the tick table; add a cycle-by-cycle unko-vs-ares diff for
   Great Tank, Dynamite Bowl, Iron Tank, Snake, reporting the first divergence in
   `(cycle, PC, PPU dot, event)`. Deliverable: the harness and a baseline divergence report.
2. **Scheduler core.** Replace the 2-before/rest-after split and the cumulative schedule with the
   ares-style timeline. No behaviour claim yet; the default stays on the old path. Gate: 31-ROM, lib,
   workspace, clippy x2, fmt, no-default, both modes.
3. **Bus access + interrupt poll.** Move the access to the ares tick and the NMI sample to the
   instruction's final cycle; make the `$2002` read see the flag at the correct tick. Gate every step on
   the 12 `vbl_nmi` and 19 sprite ROMs; the anchors are Great Tank 100 and Dynamite Bowl (Rev 1) 100.
4. **Anchors and the four drops.** Measure the 9 gains, the 4 drops, the 24 controls with the full
   default-vs-phase pair (the same method used on 2026-12-06). Keep only if no perfect row drops.
5. **Full revalidation.** 2,652 unique contents, default vs the new model, then the arbitration re-run
   for the 115 arbitrated rows (the model changes unko's output).
6. **Enablement.** Flip the default, re-gate, refresh the ledger and report, push.

**Kill criteria:** if stage 3 cannot hold both anchors with a green gate, stop and keep the model off; if
stage 5 shows any perfect-row drop, do not enable.

## Route B - hardware capture (the disambiguator)

Only needed if the software oracles disagree on a semantic question the ROMs do not settle (e.g. the
`$2002` read on the flag-set dot). One real NES, a logic analyser on PPU `A12`/`/RD`/`/WR` and the CPU
`/NMI`, and a ROM that reads `$2002` at each dot around vblank. Cost: hardware (~$100-250) and a day of
setup. This is the definitive oracle; it does not replace the scheduler work, it answers the questions
the scheduler must implement.

## Route C - targeted test ROMs (cheap evidence, parallel)

Write our own ROMs to measure what blargg does not:
- a `$2002` read at each dot around the vblank set, recording the observed flag and whether the NMI fired;
- a CHR-bank write at a known dot, then reading back the fetched tile;
- the split-write timing vs the sprite-0 hit.

Run on ares, Mesen, FCEUX, Mednafen, Nestopia. Agreement narrows the semantics; disagreement escalates to
Route B. This is days, not weeks, and can start before the scheduler port.

## Effort and risk

- Route A: high risk, weeks. It touches every mapper, DMA path and APU interaction. ares is the safest
  reference; the 31-ROM and blargg suites are the guard.
- Route B: low risk, hardware cost; only if needed.
- Route C: low risk, days; useful regardless.

## The alternative

Accept the phase class. It is a small number of rows (the phase model would move 9 gains but lose Snake
and the 1-5 px rows), the two genuine splits and the two emphasis rows are being fixed independently, and
the remaining 36 error rows are external. The project rule ("no perfect row may drop") means the phase
model cannot ship until Route A or B lands.

## Recommendation

Start with Route C (targeted ROMs) because it is cheap and tells us whether Route B is needed. Run Route A
stage 1 (the differential harness) in parallel. Do not promise enablement; the anchors decide.

## Route C results (2026-12-07): the `$2002` set and the NMI edge

First-party NROM, `tools/snes-oracle/gen-vblank-probe-rom.py` (16 KiB PRG + 8 KiB CHR, hand-assembled;
no third-party source). It contains one `LDA $2002`, inside the NMI handler, and a one-cycle-granular
phase sweep (`set` variant: ~one frame after the NMI, across the next frame's set; `clear` variant:
~20 scanlines after the NMI, across the pre-render clear). The handler turns NMI output off for its
whole duration and the main loop re-enables it after RTI, so a handler that spans the probed frame's
assert cannot be re-entered. A free-running 16-bit counter in the main loop is sampled at each entry;
a two-frame gap marks a frame whose NMI the probe suppressed. Results are written to
`$0300..$033F` (bit 7 of each read) and `$03C0..$03FF` (suppressed), and painted as two 8x8 solid-tile
grids, so the same ROM is readable through a RAM dump or a captured frame.

### Resolution

A CPU cycle is exactly three NTSC PPU dots, so every software sample is a multiple of three dots. The
sweep uses exact one-cycle steps (`PHA`/`NOP` snippets) and the odd-frame pre-render dot skip moves the
CPU/PPU phase by one dot on alternate frames, so the grid visits two residues. The **set** bracket is
not two dots, however: the read sits inside an NMI handler whose entry is quantised by the main loop's
instruction boundary, and that jitter (up to ~20 dots) widens the set bracket to **23 dots** in
ares/Mesen. The **clear** bracket is **4 dots** because the probe is 20 scanlines from the anchor and
the jitter is amortised. A one-dot absolute sweep is not reachable from the CPU; the honest resolution
is "which side of the read grid the event falls on", 3 dots per phase step.

### Per-engine measurements

`dot` is the PPU dot within the frame (`scanline * 341 + dot`); the ares event log and Mesen's Lua
`$2002` read callback report it directly. FCEUX and Nestopia expose no PPU position, so their column is
the **phase entry** (the sweep index, one CPU cycle = three dots per step); entries are directly
comparable across engines because the delay code is identical. Mednafen's QuickTime capture was
recorded but its frame indexing did not reproduce the WRAM table, so it is marked readout-blocked
rather than guessed.

| engine | set: last read `0x00` | set: first read `0x80` | set bracket | set: first entry | clear: last `0x80` | clear: first `0x00` | clear bracket | clear: last entry | NMI |
|---|---|---|---:|---|---|---:|---:|---|---|
| ares (patched) | (240, 318) | **(241, 0)** | 23 dots | 15 | (260, 340) | (261, 3) | 4 dots | 8 | **(241, 2)** |
| Mesen | (240, 325) | (241, 7) | 23 dots | 15 | (260, 338) | (261, 1) | 4 dots | 10 | not exposed (entry write on line 241) |
| FCEUX 2.8 | not exposed | not exposed | - | 18 | not exposed | not exposed | - | 10 | not exposed |
| Nestopia UE | not exposed | not exposed | - | 18 | not exposed | not exposed | - | 8 | not exposed |
| Mednafen 1.32 | readout-blocked | - | - | - | - | - | - | - | - |

ares also logs the events themselves: `vblank_set (241,0)`, `nmi_assert (241,2)`,
`vblank_clear (261,0)`. unko's own event log puts set and assert both at `(241,1)` and clear at
`(261,1)`; the probe's ares/Mesen/FCEUX/Nestopia data is consistent with both 1-dot variants inside the
bracket and does not arbitrate between them.

### Verdict

- **The flag is readable on the set dot in ares.** Its first `0x80` read is exactly `(241,0)`, the
  logged `vblank_set` dot. No oracle reads the flag earlier than dot 0. Mesen's first read after the
  set is `(241,7)`; FCEUX and Nestopia transition three phase steps (9 dots) later, inside the
  NMI-entry jitter. The four measured engines **agree on the set within the probe's resolution**.
- **The clear is at `(261,0)` to within 2 dots.** ares and Mesen both bracket it 4 dots wide
  (last `0x80` at `(260,340)`/`(260,338)`, first `0x00` at `(261,3)`/`(261,1)`); FCEUX/Nestopia are
  two phase steps apart. Agreement.
- **The NMI edge is ares-only: `(241,2)`.** Only ares exposes it. Mesen's handler-entry `$2000` write
  lands on line 241 (`x` 56..209 across the run), consistent with an assert near the start of the
  line but not dot-pinned. No oracle supports a dot-1 assert.
- **The 1-dot alternatives are not excluded.** The flag could be copied at dot 1 and the NMI asserted
  at dot 1 in the engines that did not sample dot 0/1; the probe's grid never landed there outside
  ares, and the 23-dot set bracket is wider than one dot. The oracle consensus therefore *favours*
  the ares model (flag dot 0, NMI dot 2); it does not settle the 1-dot question, so Route B still owns
  it if the scheduler needs it.

### Reproduction

```sh
python3 tools/snes-oracle/gen-vblank-probe-rom.py /tmp/vblank-set.nes
python3 tools/snes-oracle/gen-vblank-probe-rom.py /tmp/vblank-clear.nes
# ares (per-read dots and events)
ARES_SYSTEM=Famicom ARES_PPU_EVENT_LOG=/tmp/ares.events \
  tools/snes-oracle/ares-capture.sh /tmp/vblank-set.nes 170 /tmp/ares-set
grep -E 'read2002|vblank_set|nmi_assert|vblank_clear' /tmp/ares.events
# Mesen (per-read dots)
#   Mesen --lua tools/snes-oracle/nes_2002_read_log.lua /tmp/vblank-set.nes
# Mesen RAM table
#   Mesen --lua tools/snes-oracle/nes_wram_dump.lua /tmp/vblank-set.nes   (@FRAME@ = 150)
# FCEUX RAM table (@FRAME@ = 150, @OUT@ = a path)
#   fceux --loadlua tools/snes-oracle/nes_wram_dump_fceux.lua /tmp/vblank-set.nes
# Nestopia RAM dump (the driver's NESTOPIA_WRAM hook)
#   NESTOPIA_WRAM=/tmp/nest.bin NESTOPIA_CORE=.../nestopia_libretro.so \
#     tools/snes-oracle/nestopia-capture.sh /tmp/vblank-set.nes 170 /tmp/nest-out
# tests (no emulator)
(cd tools/snes-oracle && python3 -m unittest test_vblank_probe_rom)
```