# CPU/PPU interleave: the interrupt poll tick and the frame-parity bug (2026-12-06)

Base: `exp/phase-origin` (`942cf6d1`), event phase 0, origin `-1`, gate green, Dynamite Bowl
x2 = 100.000, BTTF = 100, Great Tank = 98.830, Snake = 99.630. The question for this phase was
*when the CPU samples the NMI line relative to the PPU's dot-2 assert* - the interrupt-poll tick.

**Result: the poll tick already matches ares. The remaining one-dot error was the odd-frame
pre-render skip running on the wrong frame parity.** Fixing the parity makes the CPU/PPU dot
phase zero on every `$2002` read, restores Great Tank to 100.000, and keeps Dynamite Bowl at
100.000.

## 1. The ares tick model

ares' master clock is `6 x colorburst` = 21.477 MHz (ares/fc/system/system.cpp:57). Both the CPU
and PPU threads are created on that clock with integer dividers (ares/fc/cpu/cpu.hpp:21,
ares/fc/ppu/ppu.hpp:24):

| unit | ares rate | ticks |
|---|---|---|
| CPU cycle | `cpuDivider = 12` master ticks | 1.789 MHz |
| PPU dot | `raster.clockDivider = 4` master ticks | 5.369 MHz |
| dots per CPU cycle | 12 / 4 | 3 (exact on NTSC) |

`CPU::step` advances by `rate()` and synchronizes (ares/fc/cpu/cpu.cpp:127). `CPU::main`
executes a whole instruction; every bus access is `step(rate())` **after** the access
(ares/fc/cpu/timing.cpp:1-16). The PPU loop processes one dot, then `Thread::step(rate())`, then
`Thread::synchronize(cpu)` (ares/fc/ppu/ppu.cpp:186-212).

Scheduler order at a CPU cycle boundary: the PPU is synchronized up to the CPU clock, so when the
CPU performs the access at clock `T = 12n` the PPU has already run the dot at `4k = T` (the CPU
runs in the same wall tick immediately after the dot event). The access is therefore observed
*after* dot `D = T/4`'s logic, and the event log records `x = D` as the last processed dot. This is
what ares' own log shows at `(241,2)`: `nmi_assert` is written before the `$2002` read at the same
`(c,x)`.

PPU events (ares/fc/ppu/ppu.cpp:193-207):

| event | tick |
|---|---|
| vblank hold set | `(vbs-1, 340)` |
| hold copied to the visible flag | `(vbs, 0)` |
| NMI line evaluated from `nmiEnable && nmiFlag` | `(vbs, 2)` |
| hold cleared / flag copied | `(L-1, 340)` then `(L-1, 0)` |
| NMI line released | `(L-1, 2)` |
| odd-frame pre-render dot skipped | `field == 1 && rendering`, applied at `(L-1, 340)` (ares/fc/ppu/render.cpp:240-256) |

### Interrupt poll tick

`MOS6502` marks the last cycle of every instruction with `L`, which expands to `lastCycle()`
*inside the instruction body, before the final bus access* (ares/component/processor/mos6502/
instruction.cpp, instructions.cpp:9-24). `CPU::lastCycle` latches
`interruptPending = irqPending() | nmiPending` (ares/fc/cpu/timing.cpp:20-31), and `CPU::main`
consumes `interruptPending` at the top of the next call - i.e. at the instruction boundary
(ares/fc/cpu/cpu.cpp:57-79).

So ares samples the NMI **as of the penultimate cycle's end / the start of the final cycle**, and
the NMI edge itself is latched by `CPU::nmiLine` when the PPU evaluates dot 2, independent of the
poll. Taken in-page branches defer the IRQ one instruction but still poll the NMI
(`delayIrq()`, algorithms.cpp:100-118).

## 2. unko's phase model against that

- `System::begin_cycle` increments the cycle counter; the CPU bus access runs there.
- `System::end_cycle` calls `advance_scheduled_cycle`, which delivers
  `floor((N + origin) * cpu_divider / ppu_divider)` cumulative dots (origin `-1` = the measured
  whole-cycle residual). The access therefore sits on the cycle boundary before that cycle's three
  dots; the dot-order constants then place the boundary dot's logic on the correct side, which the
  `$2002` read-offset measurement below checks directly.
- `Cpu::sample_cycle` runs after `end_cycle`, i.e. after the cycle's dots; it edge-detects
  `bus.nmi_line()` into the sticky `nmi_latched`.
- `Cpu::step` takes the NMI when `prev_latched` was set - the latch as of the **penultimate**
  cycle's sample, which is the start of the final cycle.

That is the same tick as ares' `lastCycle()`. The poll point is **not** one tick off; no
`UNKO_CPU_PPU_POLL` variant was needed.

### What was actually one tick off: the odd-frame skip parity

ares skips the pre-render line's dot 340 when `io.field == 1`; `io.field` starts at 0 on the first
frame after power. unko's completed-frame counter is one ahead of `io.field` (the documented
`unko FRAME = ares FRAME + 1` offset: the reset sequence completes the power-on frame before the
first traced frame), but the skip tested the **odd label**:

    ares:  skip when field  == 1       (ares frames 1, 3, 5 ...)
    unko:  skip when frames & 1 == 1   -> ares frames 0, 2, 4 ...  (the opposite frame)

The engines therefore made the pre-render line one dot shorter on *opposite* frames. Because
`341*262 = 89342` is not divisible by 3, losing that dot shifts the CPU/PPU phase by one dot; the
error alternates 0 / -1 across frames and disappears whenever rendering is off.

Consequence in `$2002` polling: the CPU access lands one dot earlier (dot 339 instead of 340) on the
`vbs-1` line, before the dot-340 `nmiHold := 1`. A `$2002` read there does not clear the hold, the
vblank flag is set at `(vbs,0)`, the NMI is asserted at dot 2, and the game takes an NMI ares
suppresses.

## 3. Evidence

### 3.1 First instruction-level divergence (cycle traces)

`unko trace --cycle-trace` vs `ARES_CYCLE_TRACE`, Great Tank (Japan), 60 frames, phase-locked /
origin -1. The streams are **PC- and cycle-identical for 373,323 instructions** up to
instruction 373,324:

    index    ares_cycle  unko_cycle  ares  unko
    373321   1039933     1039933     C44C  C44C
    373322   1039937     1039937     C44F  C44F
    373323   1039940     1039940     C44C  C44C
    373324   1039944     1039947     C44F  C21D   <- first divergence

`$C44C: AD 02 20  LDA $2002` / `$C44F: 10 FB  BPL $C44C` is the vblank poll loop. ares branches
back and keeps polling; unko takes the NMI and enters the handler at `$C21D`. There is no missing
or extra CPU cycle before it: the divergence is the interrupt *decision*, not a cycle count.

### 3.2 The decision is the frame parity

PPU event logs at the frame boundary:

    c=1012542  ares  f=33 (261,337) odd_sample rendering=1 skip=1 field=1  -> odd_skip
    c=1012542  unko  f=34 (261,337) odd_sample rendering=1 frame_odd=0     -> no skip

so ares skipped dot 340 and unko did not. At the poll:

    ares  (240,340) read2002 d=00  -> hold cleared -> (241,0) vblank_clear -> no nmi_assert
    unko  (240,339) read2002 d=00  -> hold stands  -> (241,0) vblank_set   -> (241,2) nmi_assert

After the parity fix every `read2002` pair has dot offset 0:

| Great Tank read2002 pairs keyed by CPU cycle | before fix | after fix |
|---|---:|---:|
| dot offset +0 | 28,230 | **53,730 (all)** |
| dot offset -1 | 8,751 | 0 |
| dot offset +340 (line wrap) | 26 | 0 |

and the streams at the divergence now agree: `(241,2) nmi_assert` then `read2002 d=80` in both
engines.

### 3.3 The `$2002`-at-`(vbs,2)` re-assert is correct

The earlier observation "ares suppresses the NMI, unko re-asserts it" was the parity bug, not the
re-assert. ares' own log for Dynamite Bowl at `c=1307957`:

    nmi_assert vblank_set
    read2002 d=80
    vblank_clear reason=read2002
    nmi_release reason=read2002

The dot-2 evaluation runs before the `$2002` read at the same dot (the access is after the dot's
logic), the read clears the flag, and the edge stays latched. unko's `nmi_release_pending` /
dot-5 release reproduces exactly that, so it stays.

## 4. Variant matrix

| variant | gate | phase | Dynamite Bowl (Rev 1) | Great Tank | decision |
|---|---|---|---|---|---|
| baseline, origin -1 | green | 0 (mean; 0/-1 dither by frame) | 100.000 | 98.830 | reject |
| poll at the final-cycle tick | not built | - | - | - | not needed: poll already matches ares |
| remove the `(vbs,2)` re-assert | not built | - | - | - | refuted by ares' own event order |
| **odd skip on ares' field parity** | green: 12/12 `vbl_nmi`, 558 lib tests, workspace, both clippy, fmt, no-default | **0 on every read** | **100.000** | **100.000** | **keep** |

Controls and secondary rows, phase-locked + origin -1, `--max-shift 8` (120 frames). "default" is
the ledger value for the shipped stepper. "phase baseline" for Great Tank, Dynamite Bowl (Rev 1),
Snake, Battletoads-Double Dragon and both Bionic rows was re-measured for this note on a release
binary built from the parent commit `942cf6d1` in a separate worktree with the same env; the
Dynamite Bowl (Japan) and BTTF baselines are the phase-campaign record
(`docs/plans/ppu-cpu-stepping.md`, Stage C: 94.51 -> 100 and 95.27 -> 100).

| title | default | phase baseline | with parity fix |
|---|---:|---:|---:|
| Great Tank (Japan) | 100.000 | 98.830 | **100.000** |
| Great Tank (Japan) (SNK 40th) | 100.000 | 98.830 | **100.000** |
| Dynamite Bowl (Japan) (En) (Rev 1) | 93.911 | 100.000 | **100.000** |
| Dynamite Bowl (Japan) | 96.454 | 100.000 | **100.000** |
| Back to the Future Part II & III (USA) | 98.771 | 100.000 | **100.000** |
| Snake Rattle n Roll (USA) | 100.000 | 99.630 | 99.630 |
| Battletoads-Double Dragon (USA) | 99.913 | 99.913 | 99.912 |
| Bionic Commando (USA) | 99.999 | 99.996 | 99.998 |
| Bionic Commando (USA) (Beta) | 100.000 | 99.996 | 99.997 |

24 controls (mappers 0/1/2/3/4/7/9/66): Super Mario Bros. (World), Duck Hunt (World),
Excitebike (Japan, USA) (En), Donkey Kong (Japan) (En), Legend of Zelda, The (USA), Metroid (USA),
Mega Man 2 (USA), Kid Icarus (USA, Europe), Contra (USA), Castlevania (USA), Mega Man (USA),
Gradius (USA), Adventure Island (USA), Arkanoid (USA), Kirby's Adventure (USA), Batman (Japan) (En),
Ninja Gaiden (USA), Battletoads (USA), R.C. Pro-Am (USA), Mike Tyson's Punch-Out!! (Japan, USA) (En),
Bionic Commando (USA), Bionic Commando (USA) (Beta), Gauntlet (USA),
Super Mario Bros. + Duck Hunt (USA).

**22 of the 24 are 100.000, unchanged.** The two Bionic rows are the phase model's pre-existing
small losses (99.996 baseline) and both *improve* with the parity fix. No previously-perfect row
drops. Snake Rattle n Roll stays at 99.630: that regression belongs to the phase model itself and
is not addressed by the parity rule. Battletoads-Double Dragon moves 99.913 -> 99.912 (one frame,
~0.001), which is the only negative movement in the set.

## 5. Change

`crates/unko-nes/src/ppu.rs`: under the phase-locked stepper only, skip the pre-render dot when
`frames & 1 == 0` (unko's label for ares' `field == 1`). The default 2-before/rest-after stepper
keeps its calibrated odd label and is byte-identical. Regression test
`phase_locked_odd_skip_uses_the_ares_field_parity` fails on the old condition and passes on the
new one.

Why gated: the default split is calibrated against the blargg suite with its own dot offsets; this
experiment changes only the phase-locked schedule. Whether the default path should also use the
ares parity is a separate decision with its own full-ROM measurement.

## 6. Risks / open items

- The parity change touches every rendered frame of every title under the switch, so the control
  set is the real gate, not the two anchors.
- PAL/Dendy: the phase-locked stepper is NTSC-only (`phase_stepping_gate`), so this change cannot
  reach PAL; the 35 PAL regressions of the phase model are untouched.
- The frame-label offset (`unko FRAME = ares FRAME + 1`) is load-bearing here. If the reset
  sequence ever stops consuming the power-on frame, this parity rule becomes wrong. The regression
  test pins the relationship for the phase-locked model.
## Read/write phase split: rejected, the origin stays a single coupled knob (2026-12-06)

Base: `4a0e2f80`, branch `exp/read-write-phase`. The hypothesis was that the phase-locked bus
access could use one origin for reads and another for writes: reads at `-1` for the `$2002` poll
(Great Tank, Iron Tank, BTTF), writes after the cycle's PPU dots at the origin-0 position for the
mid-frame split (Snake, Street Fighter 2010). The switch
`UNKO_CPU_PPU_WRITE_PHASE=post-dot` (default off) delivered a normal write cycle's scheduled dots
in `begin_cycle` before the bus access, leaving `end_cycle` nothing to do; reads and the default
stepper were untouched. Gate: 12/12 `vbl_nmi` and the 31-ROM table under the split, 562 lib
under the split, `cargo test --workspace` / both clippy / fmt / no-default on the default path (all
pass), a fail-before test pinned the write access moving from the cycle-start dot to the third dot,
and the default path was byte-identical. The split was then measured against the anchors and
rejected; no code is kept.

### Measured matrix (`--max-shift 8`, 120 frames)

"split `-1`" is the new switch with the origin lever at `-1`; "split `0`" is the same code with
the origin at `0`. The no-split columns are the triage record (`nes-below-100-triage.md`).

| row | no split `-1` | no split `0` | split `-1` | split `0` | needs |
|---|---:|---:|---:|---:|---|
| Snake Rattle n Roll (USA) | 99.630 | **100.000** | 99.630 | **100.000** | origin 0 |
| Street Fighter 2010 (USA) | 99.9999 | **100.000** | **100.000** | **100.000** | write +3 |
| Great Tank (Japan) | **100.000** | **100.000** | **100.000** | 99.941 | not write +3 at origin 0 |
| Famicom Jump II (Japan) | **100.000** | **100.000** | **100.000** | **100.000** | - |
| Dynamite Bowl (Japan) (En) (Rev 1) | **100.000** | **100.000** | **100.000** | **100.000** | - |
| Dynamite Bowl (Japan) | **100.000** | **100.000** | **100.000** | **100.000** | - |
| Iron Tank (USA) | **100.000** | 93.956 | **100.000** | 93.956 | origin -1 |
| Back to the Future II & III (USA) | **100.000** | 98.771 | **100.000** | 98.771 | origin -1 |
| Al Unser Jr. Turbo Racing (USA) | 99.9995 | 99.9995 | **100.000** | **100.000** | write +3 |
| Idol Hakkenden (Japan) | 99.9999 | 99.9999 | **100.000** | **100.000** | write +3 |

The 24 controls were not measured: an anchor ("must hold" Snake or Great Tank) fails in every
built variant, so the keep condition cannot be met.

### Why the split cannot close the gap

The split moves *when inside a CPU cycle* the write is observed: at the origin-`-1` schedule a
write now sees the cycle's third dot instead of the cycle-start dot, which is exactly where a read
sits under an origin-`0` schedule. It does not move the cumulative dot schedule, so every cycle
boundary, and with it the PPU event phase, is unchanged.

- Four rows react to the access position: Street Fighter 2010 (4 px), Al Unser (5 px) and Idol
  (8 px) become exact, and the origin-`-1` gains hold.
- Snake is invariant: 99.630 with writes at the cycle start and 99.630 with writes three dots
  later. Its residual is the global schedule phase (the object layer moves against the background
  while OAM and the frame boundary agree), which the origin sets; moving a CPU write within its
  cycle does not change it.
- Iron Tank and BTTF are invariant in the other direction: 93.956 / 98.771 at origin `0` with or
  without the split, 100 at origin `-1`. They need the origin, not the write access.

So Snake needs origin `0` and Iron Tank/BTTF need origin `-1`, and the write split moves neither.
The third listed variant (write one dot later) was not built: Snake is unchanged between the two
built write offsets, and a one-dot lead between them has no mechanism to alter its schedule phase.

### Decision

Reject. The acceptance condition (four holds, four gains, no control drop) fails on Snake in every
variant that keeps the four origin-`-1` gains, and on Great Tank/Iron Tank/BTTF in every variant
that keeps Snake. Closing this route: decoupling the two behaviours needs a scheduler that changes
the *event* phase independently of the CPU's access position (or shifts the DMA stall boundaries),
not another bus-access ordering. The phase model stays unmerged and off; no code change is kept.

## Event phase decoupled from the schedule: rejected, the event phase is hardware-fixed (2026-12-07)

Base: `d0af80c7`, branch `exp/event-phase`. This is the lever the read/write split pointed at:
keep the CPU schedule at origin `-1` (so the `$2002` polls keep the phase Great Tank, Iron Tank
and BTTF need) and move only the **PPU event evaluation** - the vblank hold/copy, the NMI
assert/release and their `$2002`/`$2000` windows - by a whole CPU cycle, so a mid-frame split
sees the origin-`0` event phase. Switch `UNKO_PPU_EVENT_PHASE=<dots>` (default `0`,
phase-locked only). A positive value evaluates each event that many dots earlier in the real
stream, a negative value later; the dot/scanline counters, the fetch pipeline, the odd-frame skip,
the odd-sample dot and the CPU bus access never move.

**Result: the phase-locked model stays green at event phase 0, and every nonzero offset fails the
12-ROM `vbl_nmi` gate. No offset is a candidate, so no anchor was measured. The phase class is
closed.**

### 1. Implementation

The event schedule is keyed on fixed `(line, dot)` coordinates. `Ppu::event_position()` returns
the coordinate of the current position with `event_phase` subtracted (the position at which the
schedule believes it is), wrapping to the neighbouring line when an event crosses a line boundary;
events evaluated "as the counter enters" their dot use `entered_position()` so the pre-wrap dot
`dots_per_line` maps to dot 0 of the next line before the wrap runs. At `event_phase == 0`, or
outside the phase-locked stepper, `event_position()` is the identity, so the default path and the
phase-locked origin-`-1` path are byte-identical (the gate below re-proves it).

Moved with the phase: the hold set at `(vbs-1, 340)`, its clear at `(pre_render-1, 340)`, the
hold-to-flag copy at `(vbs, 0)`, the pre-render flag clear at `(pre_render, 0)`, the NMI assert
at `(vbs, 2)` and release at `(pre_render, 2)`, the post-assert release at `(vbs, 5)`, and the
`$2002`/`$2000` suppression, cancel and re-assert windows that guard them. The set and the clear
move together, so the vblank interval is preserved for any offset.

### 2. Gate: phase 0 green, every offset red

`UNKO_PPU_STEPPING=phase-locked UNKO_PPU_ORIGIN_SHIFT=-1 cargo test -p unko-nes --test ppu`:
all three targets pass, 12/12 `vbl_nmi` ROMs, only the recorded `spr_overflow_emulator` F8 03
harness divergence. `cargo test -p unko-nes` passes (561 lib tests and every integration target)
and `cargo clippy -p unko-nes --all-targets -- -D warnings` is clean on the default path.

`UNKO_PPU_EVENT_PHASE=<offset>` on top of that:

| offset | failing ROMs | report |
|---:|---|---|
| `+1` | `vbl_nmi_even_odd_timing`, `spr_hit_timing_order` | Failed #3 "Clock is skipped too late, relative to enabling BG"; F8 03 |
| `+3` | `vbl_nmi_even_odd_timing`, `spr_hit_timing_basics` | Failed #3 same message; F8 05 |
| `-3` | `vbl_nmi_even_odd_timing` | Failed #2 "Clock is skipped too soon, relative to enabling BG" |

A narrower variant that moved only the vblank-start events and left the pre-render clear on its
real dot was also built: it fails `vbl_nmi_clear_timing` at every offset (`-3` reports F8 02,
"cleared 3 or more PPU clocks too early" in the suite's readme), because moving the set without
the clear changes the set-to-clear interval the ROM measures. Moving both (the table above) fixes
`clear_timing` and fails `even_odd_timing` instead. There is no combination that passes both.

### 3. Why no offset can be green

`vbl_nmi_even_odd_timing` enables BG at a dot derived from the flag/NMI phase and then checks
whether the pre-render clock was skipped. The failure is symmetric: a positive offset makes the
skip "too late", a negative offset "too soon", moving one step per dot of offset. The ROM is
measuring the **position of the vblank event within the frame**, which is exactly the quantity the
lever changes, and that position is hardware-fixed. `vbl_nmi_clear_timing` independently pins the
set-to-clear interval, so the set cannot be moved without the clear. Only the flag copy and the
NMI assert are observable to a split, so any offset that could change a split's phase is an offset
that the suite rejects. The event phase and the CPU schedule cannot be decoupled this way.

### 4. Change

`crates/unko-nes/src/ppu.rs` adds `event_phase` (runtime configuration, `#[serde(skip)]`) and
the three coordinate helpers; `crates/unko-nes/src/system.rs` parses `UNKO_PPU_EVENT_PHASE`
(clamped to -8..=8, default 0, ignored unless the phase-locked stepper is on); the gate harness in
`crates/unko-nes/tests/ppu.rs` mirrors the parse. The lever ships **off**. Regression tests
`phase_locked_event_phase_moves_vblank_events_without_the_dot_counter` (the three vblank events
move by exactly the offset and the dot counter does not; it fails when the offset is ignored) and
`event_phase_parsing_defaults_to_zero_and_keeps_sign` pin the behaviour.

### 5. Decision and what remains

The phase class is closed: the origin lever is the only way to set the phase, and it is one coupled
knob. Snake Rattle n Roll needing origin `0` while Iron Tank/BTTF need `-1` is not a scheduler
degree of freedom - the vblank event phase is fixed relative to the frame boundary and the blargg
suite enforces exactly that. No anchors were measured (the rule is anchors only for a gate-green
variant) and no ledger row changed. The phase-locked model stays unmerged and off; the switch is
kept as the recorded negative result.

## Stage-1 baseline for Route A (2026-12-07)

The cycle-by-cycle baseline the ares-faithful scheduler will be measured
against is in `docs/plans/phase-baseline.md`: the first divergence for Great
Tank, Dynamite Bowl (Rev 1), Iron Tank and Snake under the default and
phase-locked configurations, the event-phase table as it stands, and the gaps
stage 2 must close. It is produced by
`tools/ares-nes-accuracy/phase_baseline.py`.

