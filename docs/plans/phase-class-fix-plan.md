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