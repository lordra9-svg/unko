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

## Route C tight probe (2026-12-07): main-loop read, 2-dot set bracket

The 23-dot set bracket above comes from the NMI handler's entry quantisation, not from the PPU event.
A second first-party NROM, `tools/snes-oracle/gen-vblank-probe-tight-rom.py`, removes that jitter and
re-measures the same two edges. The original generator is unchanged; its result stays reproducible.

### Design

The probe is a free-running main-loop program, not a handler. It anchors once at the first NMI (the
handler disables NMI and sets a flag; the main loop then waits 60 cycles and enters the loop), and every
loop iteration is exactly **59,561 CPU cycles = 178,683 PPU dots = two NTSC frames**. Two frames are an
exact number of CPU cycles because 89,342 + 89,341 is divisible by three, so the CPU/PPU phase at the
start of every iteration is identical: no handler entry, no drift. Each iteration contains two
`LDA $2002` reads, one in each frame, separated by **89,343 dots = 29,781 cycles**. That is one dot
more than the even frame, so the second read's offset from its frame's event differs from the first's by
one dot (even second frame) or two dots (odd second frame).

The existing one-cycle `PHA`/`NOP` ladder supplies phases 0 and 2..31 (3 dots per phase); phase 1 is
the one cycle 2/3-cycle instructions cannot express, so it is realised by making the preceding coarse
delay one cycle longer. Thirty-two phases sweep 93 dots, centred on the event. Each coarse delay is an
exact cycle count, and every delay loop is kept inside one 256-byte page: the 6502 adds a cycle to a
taken branch that crosses a page, which would otherwise lengthen a slot by hundreds of cycles. The
generator asserts each slot is exactly 59,561 cycles and the test simulates the emitted delay loops,
including page crossings.

The read value and the ladder phase are stored at `$0300..$033F` and `$03C0..$03FF`, and painted as the
same two 8x8 solid-tile grids (status rows 8..15, ladder rows 17..24, columns 12..19). The status cell
is red when bit 7 was set; the ladder grid shows the phase modulo four, so the WRAM table is the
authoritative phase record.

### Resolution

A CPU read is schedulable only on the 3-dot CPU grid, and there is no sub-cycle PPU-to-CPU signal. The
two frame parities give two residues, one or two dots apart; the union of the 32-phase ladder and the
two residues has 1- and 2-dot gaps. The event is therefore bracketed to **at most two dots**. A 1-dot
bracket occurs only when the event happens to fall in the 1-dot residue gap; the 2-dot case occurs when
it falls in the 2-dot gap. The tight probe cannot place a read on the intermediate dot, so 2 dots is the
guaranteed CPU-only limit, not a measurement error. (A sprite-0 hit does not help: its CPU-visible
quantisation is the polling loop length, which is wider than one dot.)

### Per-engine measurements (2026-12-07)

`dot` is `scanline * 341 + dot` within the frame; `(240,339)` is 82,179 and `(241,0)` is 82,181.
ares and Mesen expose per-read dots; FCEUX and Nestopia expose only the WRAM status table, so their
columns are the **phase entry** (probe index 2k and 2k+1 are the A and B reads of phase k). Their
transitions are phase-adjacent; the exact dot width is the A/B residue separation (one or two dots),
which those engines do not expose. Mednafen's painted status table is non-monotonic (see below).

| engine | set: last `0x00` | set: first `0x80` | set bracket | clear: last `0x80` | clear: first `0x00` | clear bracket | NMI |
|---|---|---|---:|---|---|---:|---|
| ares (patched) | (240,339) 82,179 | **(241,0) 82,181** | **2 dots** | (260,340) 89,000 | (261,0) 89,001 | **1 dot** | **(241,2)** |
| Mesen | (240,340) 82,180 | (241,1) 82,182 | 2 dots | (261,0) 89,001 | (261,1) 89,002 | 1 dot | not exposed |
| FCEUX 2.8 | index 26 = phase 13A | index 27 = phase 13B | 1-2 dots (phase-adjacent A/B; exact unexposed) | index 28 = phase 14A | index 29 = phase 14B | 1-2 dots (phase-adjacent A/B; exact unexposed) | not exposed |
| Nestopia UE | index 21 = phase 10B | index 22 = phase 11A | 1-2 dots (phase-adjacent B/A; exact unexposed) | index 23 = phase 11B | index 24 = phase 12A | 1-2 dots (phase-adjacent B/A; exact unexposed) | not exposed |
| Mednafen 1.32 | readout-blocked | - | - | - | - | - | - |

Mednafen's painted status grid is not a single 0-to-1 transition: the set run's ones are at probe
phases 3, 8, 13, 18, 22 and 27 (both A and B of each), and the clear run is similarly striped. The
59,561-cycle two-frame loop therefore does not phase-lock to Mednafen's NES frame timing, so its table
cannot be decoded as a bracket; it is marked blocked rather than guessed. The 170-frame capture itself
completed and the ladder grid is correct, so this is a timing-model mismatch, not a failed capture.

### Verdict

- **The set bracket is 2 dots in ares and Mesen, down from 23.** ares: last `0x00` at (240,339), first
  `0x80` at (241,0); Mesen: (240,340) to (241,1). Both brackets contain exactly two adjacent dots.
- **ares pins its own set to dot 0.** Its first `0x80` is (241,0), the logged `vblank_set` dot, so a copy
  at (241,1) is excluded in ares. The remaining two-dot cell is (240,340)..(241,0).
- **Mesen does not sample (241,0)**, so its first `0x80` at (241,1) is consistent with a copy at either
  (241,0) or (241,1); it cannot exclude dot 0.
- **FCEUX and Nestopia expose only the residue pair.** FCEUX's set is phase 13A->13B and clear
  14A->14B; Nestopia's set is 10B->11A and clear 11B->12A. Both are phase-adjacent, i.e. inside the
  same 1-2-dot residue gap, but the absolute dot is not exposed.
- **The cross-engine dot-0 vs dot-1 question is still not settled.** ares excludes a dot-1 copy; Mesen
  misses dot 0; FCEUX/Nestopia have no dot. The tight probe narrows every engine to at most two
  adjacent dots, but the engines' first-1 dots still differ by one (ares (241,0), Mesen (241,1)). Route B
  (hardware) still owns the absolute dot if the scheduler needs it. This is a sharper negative result
  than the 23-dot Route C run: the CPU-only probe cannot do better than two dots, and the remaining
  one-dot disagreement is inside that bound, not a probe artefact.
- **The clear is 1 dot in ares and Mesen**, but the two engines disagree by one dot about which dot it
  is: ares (260,340)->(261,0), Mesen (261,0)->(261,1). The same one-dot cell appears on the clear.

### Reproduction

```sh
python3 tools/snes-oracle/gen-vblank-probe-tight-rom.py /tmp/vblank-tight-set.nes
python3 tools/snes-oracle/gen-vblank-probe-tight-rom.py /tmp/vblank-tight-clear.nes

# ares: per-read dots and event log
ARES_SYSTEM=Famicom ARES_PPU_EVENT_LOG=/tmp/ares-tight.events ARES_PPU_READ_LOG=/tmp/ares-tight.reads tools/snes-oracle/ares-capture.sh /tmp/vblank-tight-set.nes 170 /tmp/ares-tight-set
grep -E 'vblank_set|nmi_assert|vblank_clear' /tmp/ares-tight.events
python3 tools/snes-oracle/analyse-vblank-probe-tight.py --kind ares --window set /tmp/ares-tight.reads

# Mesen: per-read dots (stdout)
#   Mesen --lua tools/snes-oracle/nes_2002_read_log.lua /tmp/vblank-tight-set.nes > /tmp/mesen-tight.txt
python3 tools/snes-oracle/analyse-vblank-probe-tight.py --kind mesen --window set /tmp/mesen-tight.txt

# FCEUX: RAM table (@FRAME@ = 150, @OUT@ = a path)
#   fceux --loadlua tools/snes-oracle/nes_wram_dump_fceux.lua /tmp/vblank-tight-set.nes
python3 tools/snes-oracle/analyse-vblank-probe-tight.py --kind fceux --window set /tmp/fceux-tight.txt

# Nestopia: RAM dump
#   NESTOPIA_WRAM=/tmp/nest-tight.bin NESTOPIA_CORE=.../nestopia_libretro.so tools/snes-oracle/nestopia-capture.sh /tmp/vblank-tight-set.nes 170 /tmp/nest-tight
python3 tools/snes-oracle/analyse-vblank-probe-tight.py --kind nestopia --window set /tmp/nest-tight.bin

# generator and decoder tests (no emulator)
(cd tools/snes-oracle && python3 -m unittest test_vblank_probe_tight_rom test_vblank_probe_tight_analysis)
```



## Route B-RTL (2026-12-07): nestang FPGA core under Verilator

Route B needs real hardware, but a third *implementation* can be consulted first: the nestang FPGA NES
core (SystemVerilog, GPL-3.0), a from-scratch 2C02 model. It is an implementation, not the chip, so it
is weaker evidence than a logic analyser, but it is independent of ares and Mesen and its RTL states the
flag and NMI dots explicitly. **License position:** GPL-3.0, external oracle only. The clone
(`nand2mario/nestang@5b24a71`), the diagnostic patches and the probe ROM live in `/tmp`; no RTL was
copied or linked into unko, no ROM is committed, and the only repository change is this section.

### Toolchain and build

- Verilator **5.054** installed with `brew install verilator` (the host is Bazzite/Fedora atomic;
  system packages were not needed). SDL2 **2.32.74** is already present (`sdl2-config --version`).
- `cd /tmp/opencode/nestang/verilator && make build` verilates `nestang_top` with `--trace-fst`.
  Binary: `obj_dir/Vnestang_top` (built into `/var/tmp/nestang-obj` because `/tmp` is a 16 GiB tmpfs
  with ~4 GiB free; the clone itself stays in `/tmp`, and `obj_dir` is a symlink).
- Three local build fixes were needed for Verilator 5.054, all confined to the clone:
  - `src/mappers/generic.sv`: `wire prg_allow;` duplicated Mapper28's ANSI output port; the duplicate
    was commented out (the other mappers keep their own declaration).
  - `verilator/Makefile`: added `-Wno-fatal` (the core has dozens of width/pin warnings that newer
    Verilator treats as errors) and the brew include path for `lz4` (the FST writer includes `lz4.h`).
  - the build was run with `CPLUS_INCLUDE_PATH=$(brew --prefix)/include` so `verilated_fst_c.cpp`
    finds the same `lz4` headers.

### The ROM

The tight probe ROM (`tools/snes-oracle/gen-vblank-probe-tight-rom.py`, set and clear variants) is
loaded with nestang's own convention: `hexdump -ve '1/1 "%02x\n"' probe.nes > src/roms/probe.hex`,
`INES_SIZE = 24592` (16 KiB PRG + 8 KiB CHR + 16-byte header) and
`$readmemh("roms/probe.hex", INES)` in `src/game_data.v`. The probe's 59,561-cycle superframe (two
NTSC frames) phase-locks in nestang; the full 32-phase sweep needs 64 frames (`NFRAMES = 64`), so the
run used 70 frames. A headless exit (`NESTANG_HEADLESS=1`, `NESTANG_MAX_FRAMES=70`) was added to
`verilator/sim_main.cpp`; no display or SDL driver is initialised. The ROM boots, takes the first NMI
(the handler disables NMI at `(241,57)`, the probe's anchor) and produces all 64 probe reads.

### Dot-level trace

The top level does not export the PPU dot, so a local `$display` monitor was added inside `src/ppu.v`
next to the `set_nmi`/`clear_nmi` logic. It prints `(scanline, cycle)` at `entering_vblank`,
`exiting_vblank`, the `nmi` wire edges, and every `$2002` read with the flag bit the CPU receives.
`cycle` is the dot; the internal pre-render scanline is `-1`/511, which maps to frame line 261. The
probe's own read grid independently brackets the same events.

| event | nestang RTL | ares (patched) | Mesen |
|---|---|---|---|
| vblank flag latch set (`nmi_occured`/`is_in_vblank`) | **(241,0)** | (241,0) logged | - |
| first `$2002` read returning `0x80` | **(241,1)** | (241,0) | (241,1) |
| NMI line assert | **(241,1)** | (241,2) | not exposed |
| vblank flag latch clear | **(261,0)** | (261,0) logged | - |
| first `$2002` read returning `0x00` after clear | **(261,1)** | (261,0) | (261,1) |
| `$2002` read at the set dot | `0x00` at (241,0), `0x80` at (241,1) | `0x80` at (241,0) | first `0x80` at (241,1) |

The probe agrees with the trace on both edges. Set: last `0x00` at (241,0), first `0x80` at (241,1),
adjacent dots, so the probe pins the CPU-visible copy to **(241,1)** (a 1-dot bracket). Clear: last
`0x80` at (261,0), first sampled `0x00` at (261,2) with (261,1) not sampled by the grid; the RTL
resolves it to **(261,1)**. The NMI release is not measured cleanly because the probe disables NMI in
its handler; `nmi = nmi_occured && vbl_enable` means the wire drops whenever NMI is disabled or the
flag is cleared.

### Verdict

- nestang's CPU-visible `$2002` flag copies at **(241,1)**: **Mesen's dot**, not ares's dot 0. unko
  also copies at (241,1) today, so on this question unko, Mesen and nestang agree against ares.
- nestang asserts NMI at **(241,1)**, one dot before ares's (241,2), and on the same dot as its own
  flag. Its `nmi` output is literally `nmi_occured && vbl_enable`: one latch serves both the flag and
  the NMI, so this core **cannot** express ares's 2-dot flag/NMI split. That structural fact is the
  useful result - it is a design choice of nestang, not a chip measurement.
- The clear is at (261,0) internally and visible at (261,1): Mesen's timing, one dot after ares's log.
- Caveats: nestang is an FPGA implementation with its own simplifications (one flag/NMI latch, its own
  cycle-counter alignment, NMI sampled by a T65 core), not the 2C02. It cannot settle the flag-vs-NMI
  dot question on its own; it adds a third implementation that sides with Mesen. Hardware (Route B)
  is still the arbiter.

### Reproduction

```sh
# toolchain (host: Bazzite/Fedora atomic; SDL2 already from brew)
brew install verilator            # 5.054

# external oracle (GPL-3.0; keep outside unko)
git clone https://github.com/nand2mario/nestang.git /tmp/opencode/nestang
cd /tmp/opencode/nestang && git checkout 5b24a71

# probe ROMs
python3 /path/to/unko/tools/snes-oracle/gen-vblank-probe-tight-rom.py /tmp/vblank-tight-set.nes
python3 /path/to/unko/tools/snes-oracle/gen-vblank-probe-tight-rom.py /tmp/vblank-tight-clear.nes
hexdump -ve '1/1 "%02x\n"' /tmp/vblank-tight-set.nes   > src/roms/vblank-tight-set.hex
hexdump -ve '1/1 "%02x\n"' /tmp/vblank-tight-clear.nes > src/roms/vblank-tight-clear.hex
# src/game_data.v: INES_SIZE = 24592; $readmemh("roms/vblank-tight-set.hex", INES)
# src/ppu.v: local $display on entering_vblank / exiting_vblank / nmi edges / $2002 reads
# verilator/sim_main.cpp: NESTANG_HEADLESS / NESTANG_MAX_FRAMES exit path

cd verilator
CPLUS_INCLUDE_PATH=$(brew --prefix)/include make build
cd obj_dir
NESTANG_HEADLESS=1 NESTANG_MAX_FRAMES=70 ./Vnestang_top -c 0 > /tmp/nestang-set.log
# rebuild with vblank-tight-clear.hex and repeat for the clear window
```

## Route A stage 3 target: scheduler conformance suite (2026-12-07)

The vblank probes above measure *when* the flag and the NMI edge appear. The
phase class is decided one level down: *which instruction boundary observes the
NMI* and what the poll read sees at that boundary. This suite is the synthetic
target for that question. It is first-party NROM built on the same hand-
assembled 6502 infrastructure as the tight probe; no third-party code.

### Layout and design

One ROM per subtest rather than one ROM with a test index. Each subtest needs
its own reset, PPU/mapper setup and anchor, so a dispatcher would add a second
phase perturbation and a shared failure mode; the common signature layout still
lets one decoder read every measured subtest. Subtest 1 is measured, subtest 2
reuses the tight probe unchanged, and 3-6 are scaffolded (their id, result
layout and resolution are in the generator's SUBTESTS registry).

Subtest 1 is a chain of 64 frame stubs. Every frame is re-anchored on the
vblank NMI, so no exact superframe budget has to be maintained:

* the NMI handler reads the interrupted PC from the stack (PCL at $0103,X,
  PCH at $0104,X after the handler's preamble PHA), records Y remaining in
  the poll loop, the $2002 byte at handler entry and the last poll read, then
  returns with RTI so the loop always completes;
* the frame stub delays, enables NMI, runs a one-CPU-cycle PHA/NOP ladder,
  and JSRs a shared poll loop (LDA $2002 / STA seen / DEY / BNE / RTS);
* the suppressed path (a poll read cleared the flag before the dot-2 NMI
  evaluation) pads by the handler cost, so both paths reach the next frame at
  the same cycle.

Two consecutive frames use the same ladder phase and opposite frame parity
(index = 2*phase + parity), so each phase gets an A/B pair; the parity term
keeps the two-frame total at the exact 59,561 CPU cycles and the PPU's
fractional frame supplies the 1-dot residue. The signature is six 64-byte
tables at $0300 (status), $0340 (fired), $0380 (yrem), $03C0 (pclo),
$0400 (pchi), $0440 (seen); status and fired are also painted as 8x8
solid-tile grids.

### ares signature (2026-12-07)

tools/snes-oracle/gen-scheduler-conformance-rom.py 1 plus the ares set build,
170 frames, ARES_PPU_EVENT_LOG / ARES_WRITE_LOG. The write log reconstructed
$0300..$047F (last write per address wins) and
analyse-scheduler-conformance.py decoded it against the shared poll loop at
$C121.

| measure | ares |
|---|---|
| fired / suppressed | 43 / 21 of 64 |
| interrupted PC inside the poll loop | 42 / 43 fired |
| $2002 at handler entry with bit 7 set | 25 / 43 fired |
| Y-remaining -> iteration range (fired, in-loop) | 15..30 (outliers 35, 55 from a resync) |
| window position: vblank set minus first poll read | ~350 cycles (loop is 768) |

The staircase is present: as the ladder phase rises the NMI is taken at
progressively earlier loop iterations, and the interrupted PC cycles through
LDA $2002 ($C121), STA ($C124), DEY ($C126) and BNE ($C127).
status is $80 when the handler read the flag first and $00 when a poll
read had already cleared it before the boundary. The 21 suppressed entries are
genuine: the ares event log shows no nmi_assert on those frames, because the
poll read landed on the vblank-set dot (or the dot after it) and cleared the
flag before the dot-2 evaluation. That is the synthesised Dynamite Bowl /
Snake behaviour.

### Honest limits

* The phase -> iteration map is **not strictly monotonic** at the
  one-iteration level: A/B pairs sometimes differ by one iteration, and one
  frame (phase 13 A) drops out and the chain re-syncs a few iterations later.
  The table is a conformance signature, not a calibrated table; the claim is
  the mechanism (in-loop PC, boundary $2002, suppression) and the
  ~1-cycle-per-phase read offset, not an exact per-phase iteration.
* A few seen bytes read $FF in the suppressed region; they are not claimed.
  The status/fired/yrem/pc tables are the measurement.
* The read grid is 12 CPU cycles (36 dots), so a run of suppressed phases is
  expected when the read grid crosses the 2-dot flag window; the width of the
  suppressed band is not a 2-dot measurement.
* **The unobservable dot between two consecutive CPU samples is not covered.**
  A CPU read only exists on the 3-dot grid; the A/B residues narrow the event
  to 1-3 dots, but the absolute dot of the NMI edge is subtest 2 / Route B.
* Subtests 3 (sprite-0 hit), 4 (odd-frame skip), 5 (DMA stall) and 6
  (mid-frame CHR-RAM switch) are scaffolded and **pending**. Subtest 6 needs a
  CHR-RAM board; NROM has CHR-ROM, so it would test fetch timing only.
* Engines: only ares is measured. Mesen, FCEUX, Nestopia and Mednafen are
  printed as not run by the runner; their WRAM readout is the next step.

### Reproduction

    python3 tools/snes-oracle/gen-scheduler-conformance-rom.py 1 /tmp/conf-1.nes
    ARES_SYSTEM=Famicom ARES_PPU_EVENT_LOG=/tmp/conf/events.txt \
      ARES_WRITE_LOG=/tmp/conf/writes.txt \
      tools/snes-oracle/ares-capture.sh /tmp/conf-1.nes 170 /tmp/conf/video
    python3 tools/snes-oracle/analyse-scheduler-conformance.py \
      --kind ares-writes --summary /tmp/conf/writes.txt
    # generator/decoder tests (no emulator)
    (cd tools/snes-oracle && python3 -m unittest test_scheduler_conformance_rom)


## Route C read-tick pin (2026-12-07): APU-anchored read, dot-0 vs dot-1

The poll-loop probes above cannot settle the flag dot because the read's dot
depends on the game/loop's own branches. This ROM removes the instruction
stream from the measured interval: the APU frame-counter IRQ anchors a
compile-time exact delay, then exactly one `LDA $2002` observes the flag. The
value is stored and nothing branches on it.

### Design

- **Reference.** The APU frame-counter IRQ (4-step mode, `$4017 = 0`) fires
  every 29,830 CPU cycles. It is independent of the PPU and of `$2002`. The
  APU counter is started just after a vblank, so the first IRQ targets the next
  vblank and the phase does not wrap during the run.
- **Deterministic read dot.** The main loop is a five-cycle `NOP`/`JMP` loop.
  The IRQ handler rewrites the saved return address to the loop head, so every
  APU IRQ is taken at the same main-loop phase. The handler duration mod 5 is
  constant because the per-frame delay step is a multiple of five. The NMI
  handler is 18 cycles plus the 7-cycle interrupt sequence = 25 cycles (a
  multiple of five) and preserves A.
- **Sweep.** 128 frames. The APU reference drifts 49.33 CPU cycles (148 PPU
  dots) later relative to vblank each APU frame. The delay is reduced by 50
  cycles per frame, so the scheduled read moves 1.5 dots *earlier* relative to
  vblank each frame (two dots on an even frame, one on an odd frame). The union
  of that drift with the 3-dot CPU read grid gives a 1- or 2-dot bracket.
- **Two variants.** `read` disables NMI for the whole run and stores the
  `$2002` bit 7. `nmi` makes no `$2002` read; it enables NMI and samples the
  NMI handler's flag at the same scheduled dots. The read's own flag clear
  makes a same-frame NMI-edge read ambiguous, so the NMI edge uses this second
  reference (the brief's "disable NMI around the measured window or use a
  second reference").
- Results are stored in `$0300..$037F` and painted as a 16x8 solid-tile grid.
  No third-party code is used; the 6502 is hand-assembled by
  `tools/snes-oracle/gen-read-tick-pin-rom.py`.

### Resolution

The read variant's transition is in the stable part of the run (the first few
APU IRQs have a startup transient). ares and Mesen bracket the flag in **2
dots**; nestang's RTL monitor samples the adjacent dots and brackets it in
**1 dot**. A CPU read only exists on the 3-dot grid, so one dot is the best a
software read can do; the APU drift supplies the missing residues.

### Per-engine read variant

`dot` is `scanline * 341 + dot`; `(241,0)` is 82,181. "Last `0x00`" is the
last read with bit 7 clear in frame order; "first `0x80`" is the first with
bit 7 set.

| engine | last read `0x00` | first read `0x80` | bracket | note |
|---|---|---|---:|---|
| ares (patched) | `(240,339)` 82,179 | **`(241,0)` 82,181** | **2 dots** | reads `0x80` on the logged `vblank_set` dot |
| Mesen | `(240,340)` 82,180 | `(241,1)` 82,182 | **2 dots** | does not sample `(241,0)` |
| nestang RTL | **`(241,0)` 82,181** | `(241,1)` 82,182 | **1 dot** | `(241,0)` reads `0x00` |
| FCEUX 2.8 | not run | - | - | no dot readout; not inferred |
| Nestopia UE | not run | - | - | no dot readout; not inferred |
| Mednafen 1.32 | blocked | - | - | prior probe's frame/loop model did not reproduce the table |

### NMI variant

| engine | NMI edge | fired flag | note |
|---|---|---|---|
| ares (patched) | **`(241,2)`** | 1 after the edge, 0 before; table transition 21->22 | `nmi_assert` event log; the 25-cycle handler delay makes the fired table a qualitative ordering check, not a dot ruler |
| Mesen | not exposed | clean transition 26->27, **2 samples** | `NMI` Lua event reports CPU handler entry `(241,26..30)`, not the PPU assert |
| nestang RTL | **`(241,1)`** | monitor `nmi_wire_rise` every frame | flag latch at `(241,0)`, wire rises at `(241,1)` |
| FCEUX / Nestopia / Mednafen | not run / blocked | - | no NMI dot exposed |

### Verdict

- **ares: the flag is visible at dot 0.** The scheduled read at `(241,0)`
  returns `0x80`; the previous sample at `(240,339)` returns `0x00`. ares'
  logged `vblank_set` is also `(241,0)`.
- **nestang: the flag is visible at dot 1.** Its read at `(241,0)` returns
  `0x00` and `(241,1)` returns `0x80`. This is a direct contradiction of
  ares on the sampled dot, not a poll-loop artifact.
- **Mesen cannot choose dot 0 or dot 1.** Its first `0x80` is `(241,1)`, but
  its grid never samples `(241,0)`; a copy at either dot is consistent with its
  data.
- **NMI edge: ares dot 2, nestang dot 1.** Mesen's Lua event is a CPU handler
  entry and is not dot-pinned, so it is not evidence for either edge.
- The remaining disagreement is a genuine implementation split. Hardware
  (Route B) still owns the absolute dot; a software read cannot place a sample
  between two CPU cycles.

### Reproduction

    python3 tools/snes-oracle/gen-read-tick-pin-rom.py /tmp/read-tick-pin-read.nes
    python3 tools/snes-oracle/gen-read-tick-pin-rom.py /tmp/read-tick-pin-nmi.nes

    # ares: per-read dots, NMI/vblank events, and the WRAM table via frame-state
    ARES_SYSTEM=Famicom ARES_PPU_READ_LOG=/tmp/ares-read.txt \
      ARES_PPU_EVENT_LOG=/tmp/ares-events.txt \
      ARES_FRAME_STATE=/tmp/ares-state.bin \
      tools/snes-oracle/ares-capture.sh /tmp/read-tick-pin-read.nes 170 /tmp/ares-read
    ARES_SYSTEM=Famicom ARES_PPU_EVENT_LOG=/tmp/ares-nmi-events.txt \
      ARES_FRAME_STATE=/tmp/ares-nmi-state.bin \
      tools/snes-oracle/ares-capture.sh /tmp/read-tick-pin-nmi.nes 170 /tmp/ares-nmi

    # Mesen: reads/NMI entries and the RESULT table, then stops at frame 150
    # (same headless env as mesen-capture.sh)
    Mesen --lua tools/snes-oracle/nes_read_tick_log.lua /tmp/read-tick-pin-read.nes

    # nestang (external GPL-3.0 RTL oracle, /tmp only):
    hexdump -ve '1/1 "%02x\n"' /tmp/read-tick-pin-read.nes > src/roms/pin-read.hex
    # src/game_data.v: INES_SIZE = 24592; $readmemh("roms/pin-read.hex", INES)
    cd verilator && make build
    cd obj_dir && NESTANG_HEADLESS=1 NESTANG_MAX_FRAMES=170 ./Vnestang_top -c 0 \
      > /tmp/nestang-read.log

    # generator tests (no emulator, no ROM committed)
    (cd tools/snes-oracle && python3 -m unittest test_read_tick_pin_rom)

The ROMs are generated into `/tmp`; no `.nes` is committed. The frame-state
record is 2,112 bytes per frame and the CPU RAM image starts at byte 8, so
`RESULT` is `frame_state[-2112+8+0x300 : ... +0x380]`.
