# Per-dot CPU/PPU ownership: design, prototype and rejection (2026-12-07)

**Status: design note and an off-by-default prototype. Reject as a default.** Route A stage 3 of
`docs/plans/phase-class-fix-plan.md`, following the rejected uniform read tick in
`docs/plans/phase-baseline.md`. Base `main` `f8f80a26`; branch `exp/per-dot-ownership`. There is no
ledger change, no accuracy claim and no score matrix: the prototype does not move the target rows, so
the full 9-gain / 4-drop / 24-control measurement was not justified.

The question was whether a single timeline, where the CPU bus access and the PPU dot work are ordered
per tick, can make a `$2002` read observe ares' ownership point without the global read shift that broke
Great Tank / Iron Tank within ~35 frames. The answer is that the shipped phase-locked model already
implements the ares-observable ownership semantics on NTSC, and the remaining Dynamite Bowl / Snake gap
is not an ownership-ordering error.

## 1. The ares model

### 1.1 Threads on one master clock

ares' master clock is `6 x colorburst` = 21.477 MHz for NTSC (`ares/fc/system/system.cpp:57`). Each
component is a cooperative thread with an integer divider on that clock
(`ares/fc/cpu/cpu.hpp:21`, `ares/fc/ppu/ppu.hpp:24`):

| unit | ares divider | rate |
|---|---:|---:|
| CPU cycle | 12 master ticks | 1.789 MHz |
| PPU dot | 4 master ticks | 5.369 MHz |
| dots per CPU cycle | 12 / 4 | 3 (exact on NTSC) |

`Thread::setFrequency` converts the frequency to a fixed-point scalar and `Thread::step(clocks)`
adds `scalar * clocks` to the thread clock (`ares/scheduler/thread.cpp:37-51, 70-72`).
`Thread::append` gives each thread a `uniqueID` and seeds its clock at
`maximum() + uniqueID`; `Scheduler::power(cpu)` then resets every clock to its `uniqueID`
(`ares/scheduler/scheduler.cpp:59-92`). The CPU is created first, then the APU, then the PPU, so at
power the CPU, APU and PPU clocks differ by whole master ticks. That phase offset is part of the
model; it is not a free parameter.

Synchronization is local and directional
(`ares/scheduler/thread.cpp:81-100`):

```cpp
while(thread.clock() < clock()) {
  ...
  co_switch(thread.handle());
}
```

A thread that has just advanced runs every other thread whose clock is still behind it. The PPU uses
this after every dot; the CPU uses it after every bus access.

### 1.2 CPU: access first, advance second, poll at the final cycle

`CPU::read`/`write` perform the bus access, then `step(rate())` (12 master ticks), then
`Thread::synchronize()` (`ares/fc/cpu/timing.cpp:1-16`). So a cycle's access happens at the cycle's
**start** clock; the clock advances only after the access. The CPU's accumulated clock is therefore
`12n` at the `n`-th access (0-based), and the PPU has been synchronized to at least that value by the
previous access.

`CPU::main` consumes `io.interruptPending` at the instruction boundary and either enters the NMI/IRQ
sequence or executes an instruction (`ares/fc/cpu/cpu.cpp:57-79`). `CPU::lastCycle` latches the
pending state before the instruction's final bus access
(`ares/fc/cpu/timing.cpp:20-23`):

```cpp
io.interruptPending = irqPending() | io.nmiPending;
```

`CPU::nmiLine` is edge-sensitive (`0 -> 1` sets `nmiPending`) and `irqLine`/`apuLine` are
level-sensitive (`ares/fc/cpu/timing.cpp:120-129`). The NMI vector clears `nmiPending`. In-page
branches defer the IRQ one instruction but still poll the NMI (`delayIrq()`).

### 1.3 PPU: one dot per step, dot counter, flag/NMI latch

`PPU::step` processes one dot slot, advances the PPU clock by 4, and synchronizes the CPU
(`ares/fc/ppu/ppu.cpp:186-212`):

```cpp
... dot logic ...
Thread::step(rate());
Thread::synchronize(cpu);
io.lx++;
```

The PPU dot counter is `io.ly`/`io.lx`; `scanline()` resets `lx` and increments `ly`, and
`frame()` increments `io.field` and exits the scheduler at the frame boundary
(`ares/fc/ppu/ppu.cpp:214-230`). The vblank/flag/NMI events are fixed dots
(`ares/fc/ppu/ppu.cpp:193-207`):

| event | tick |
|---|---|
| `io.nmiHold = 1` | `(vblankScanline - 1, 340)` |
| `io.nmiFlag = io.nmiHold` (visible VBL) | `(vblankScanline, 0)` |
| `nmiLine(nmiEnable && nmiFlag)` | `(vblankScanline, 2)` |
| sprite-zero/overflow cleared | `(vlines - 2, 340)` |
| `io.nmiHold = 0` | `(vlines - 2, 340)` |
| flag cleared | `(vlines - 1, 0)` |
| NMI line released | `(vlines - 1, 2)` |
| odd-frame pre-render dot skipped | `(vlines - 1, 340)` when `io.field == 1` and rendering |

The skip is the one place the PPU does **not** call `step(1)`
(`ares/fc/ppu/render.cpp:240-265`): the coordinate jumps to the next line but the PPU clock does not
advance for the skipped dot. The next real dot starts at the same master tick and advances the clock
once. The skipped coordinate is permanently lost for that frame; the clock is not.

`$2002` (`ares/fc/ppu/memory.cpp:25-44`) returns the current `io.nmiFlag`, clears `io.nmiHold`,
drives `nmiLine(false)`, then clears the visible flag. A `$2000` write re-evaluates the line from
`nmiEnable && nmiHold && nmiFlag`. Both are visible to the CPU access at the same dot because the PPU
runs its dot logic before the CPU is resumed.

### 1.4 The ownership point

Let `C = 12n` be the CPU clock at the `n`-th access and `P` the PPU clock. The scheduler resumes
the CPU only while `P > C`, and the PPU keeps processing dots while `P <= C`. Therefore the access
observes **all dots whose start tick is strictly less than `C`**. The CPU-side synchronize runs the
PPU only while `P < C`, so a dot starting exactly at `C` has not run when the access happens; the tie
belongs to the CPU. On NTSC the PPU tick phase is not a multiple of 12 at the measured power-on
alignment (the CPU/APU/PPU `uniqueID` offsets are 0/1/2), so a strict tie is not the ordinary case;
the rule still defines the boundary the software model has to reproduce.

| CPU tick | PPU dots consumed before the access | access observes |
|---:|---|---|
| 0 (first access) | 0 | power-on PPU state |
| 12 | 3 | dots 0..2 of the first CPU cycle |
| 24 | 6 | dots 0..5 |
| `12n` | `3n` | all dots with start tick < `12n` |

The access is the *only* point where the CPU reads PPU state. The NMI edge is latched by the PPU at
its own dot, but the CPU decides whether to take it at `lastCycle()` (the start of the instruction's
final cycle), not at the edge and not at the instruction boundary after it.

## 2. The unko delta

unko's CPU is instruction-oriented and the `CpuBus` is synchronous. The relevant path is
`crates/unko-nes/src/cpu.rs` and `crates/unko-nes/src/system.rs`:

- `Cpu::read/write/idle` call `bus.begin_cycle(...)`, perform the access, call `bus.end_cycle()`,
  then `self.sample_cycle(bus)`.
- `System::begin_cycle` increments `cycle_count`; the bus access happens inside `System::read/write`
  between `begin_cycle` and `end_cycle`.
- `System::end_cycle` delivers the cycle's PPU dots: the default split gives two dots before the
  access and one after (NTSC), the phase-locked model delivers the whole cycle after the access.
- `Cpu::sample_cycle` runs **after** the dots and edge-detects `bus.nmi_line()` into `nmi_latched`;
  `Cpu::step` takes the NMI when `prev_latched` was set, i.e. the latch as of the penultimate cycle's
  sample / the start of the final cycle. That is the same tick as ares' `lastCycle()`; the
  `docs/plans/cpu-ppu-interleave.md` measurement found the poll point already correct.
- `System::advance_scheduled_cycle` delivers
  `floor((n + origin) * cpu_divider / ppu_divider)` cumulative dots by the end of CPU cycle `n`
  (`phase_cycles`/`phase_dots`). `origin = -1` is the measured residual: the access in cycle `n`
  observes the dots delivered by cycle `n - 1`. `UNKO_PPU_STEPPING=phase-locked` keeps the
  diagnostic origin lever; `UNKO_CPU_PPU_INTERLEAVE=ares` fixes it to `-1`.
- The phase-locked PPU event path reproduces ares' split dots: hold at `(vbs-1,340)`, flag copy at
  `(vbs,0)`, NMI at `(vbs,2)`, clear/release at `(L-1,0)`/`(L-1,2)`, and the odd-frame skip on
  ares' field parity. The default split keeps its calibrated same-dot events.

The tick-level delta is therefore narrow:

| concern | ares | unko phase-locked | unko default |
|---|---|---|---|
| access tick | cycle start, before that cycle's dots | cycle start, before that cycle's dots | 2 dots into the cycle |
| dots per CPU cycle | 3 exact on NTSC | 3 exact on NTSC | 2 before + 1 after |
| origin | CPU/PPU thread clocks | `origin = -1` (measured residual) | none |
| NMI edge | PPU dot, edge-latched | PPU dot, edge-latched (`nmi_pending`) | same-dot edge |
| NMI sample | `lastCycle()` before final access | `prev_latched` (penultimate sample) | same |
| odd skip | PPU clock not stepped | coordinate skipped, slot charged | coordinate skipped, slot charged |

The last row is the only place a naive "skip costs no master time" reading changes behaviour. The
prototype tested both readings; the measured result is below.

## 3. Prototype behind `UNKO_CPU_PPU_OWNERSHIP=ares`

The switch is NTSC-only, default off, and independent of `UNKO_CPU_PPU_INTERLEAVE`. It sets the
phase-locked event model (so the ares event dots and field parity apply) but replaces the cumulative
target with an explicit per-dot loop:

- `System` gains `ownership`, `ownership_cpu` (12 ticks per CPU cycle) and `ownership_ppu`
  (4 ticks per executed dot slot).
- `ownership_advance_cycle` moves the CPU clock by one cycle, computes the ownership point
  `ownership_cpu - 12` (the measured ares residual), and runs `ownership_step_dot` until the PPU
  clock reaches it.
- `ownership_step_dot` runs one `Ppu::step_dot` and charges one 4-tick slot. The PPU sets a
  transient `skipped_dot` flag on the odd-frame skip; the slot-charging variant still charges the slot
  (the next real dot reuses the skipped coordinate's tick), while the experimental skip-free variant
  did not.
- The bus access remains between `begin_cycle` and `end_cycle`; `end_cycle` advances the ownership
  timeline after the access, so the next access observes the ownership point. The interrupt path is
  untouched: the PPU latches the edge at its dot and `Cpu::sample_cycle`/the penultimate-cycle sample
  decides the interrupt.

The prototype was committed twice so the two readings are reproducible:
`ed0a0a20` (skip costs no master time) and `48c2c986` (skipped dot charged to the timeline).

## 4. Measurements

`tools/ares-nes-accuracy/phase_baseline.py` now has `--config ownership`
(`UNKO_CPU_PPU_OWNERSHIP=ares`). 60 frames, same traces as the stage-1 baseline; the ares side is
the patched headless build.

### 4.1 Slot-charging variant: identical to the phase-locked model

| ROM | ownership result | phase-locked baseline |
|---|---|---|
| Great Tank (Japan) | no divergence; 598,024 instructions identical; every event class dot/phase 0 | identical |
| Iron Tank - The Invasion of Normandy (USA) | no divergence; 598,987 instructions identical; every event class dot/phase 0 | identical |
| Dynamite Bowl (Japan) (En) (Rev 1) | first divergence `cpu_cycle 86951` (phase/interrupt sequence); drift 430,052/498,570, final +448 | `86951` |
| Snake Rattle n Roll (USA) | first divergence `cpu_cycle 108806` (other, `$2007` buffered read); drift 431,630/558,702, final -4,013 | `108806` |

So the explicit per-dot loop, with the skip charged to the timeline, is behaviourally identical to
`UNKO_PPU_STEPPING=phase-locked` / `UNKO_CPU_PPU_INTERLEAVE=ares`. It adds no new behaviour and
does not move Dynamite Bowl or Snake.

### 4.2 Skip-free variant: breaks both anchors at the first skip

`ed0a0a20` charged no master time for the skipped dot, so a cycle containing the skip executed a
fourth dot. Result:

| ROM | first divergence | note |
|---|---|---|
| Great Tank (Japan) | `cpu_cycle 1039930` (frame ~35) | first odd-frame skip; `$2002` lands one dot late |
| Iron Tank (USA) | `cpu_cycle 1099495` (frame ~35) | same |
| Dynamite Bowl (Rev 1) | `86951` | unchanged, before its frame-3 skip effect |
| Snake Rattle n Roll | `108806` | unchanged |

The unko skip event itself moves one CPU cycle earlier after the first skip
(`c=1131664` vs ares `1131665`), which is the one-dot phase error the anchors reject. This is the
same failure shape as the stage-3 uniform read shift: moving the access by one dot at the wrong time
breaks Great Tank / Iron Tank within ~35 frames.

The physical reason is worth stating. ares does not step the PPU clock on the skipped dot, but the
next real dot starts at the same master tick and steps the clock once. The CPU is not resumed between
those two coordinate events. Over the cycle, the CPU still advances by 12 ticks, and the missing PPU
clock is not converted into an extra dot before the next access. Charging the slot reproduces the
observable ares CPU-cycle-to-dot relation; forcing the catch-up dot does not.

### 4.3 Scheduler conformance ROM

`tools/snes-oracle/run-scheduler-conformance.py` builds subtest 1 (poll tick / NMI ownership) and
decodes the `$0300..` signature. Running the same ROM under `UNKO_CPU_PPU_OWNERSHIP=ares` and
reading the `--frame-state` WRAM record gives a signature **identical to ares, entry for entry**:

| engine | fired | suppressed | in-loop | iterations | differing entries vs ares |
|---|---:|---:|---:|---|---:|
| ares | 43/64 | 21 | 42/64 | 15..55 | - |
| unko, ownership | 43/64 | 21 | 42/64 | 15..55 | 0 |
| unko, phase-locked | 43/64 | 21 | 42/64 | 15..55 | 0 |
| unko, default | 40/64 | 24 | 39/64 | 26..59 | 40 |

The synthetic test confirms the phase-locked poll tick and the ownership loop both match ares, but it
**does not discriminate** between them. The phase model was already correct at this measurement, which
is consistent with `docs/plans/cpu-ppu-interleave.md`: the poll tick is not the remaining error.

## 5. Conclusion: reject as a default

**The per-dot ownership model, faithfully implemented, reduces to the phase-locked model on NTSC.**
The explicit loop reproduces the same access ticks, the same event dots and the same interrupt
sample; the only variant that changes behaviour (skip-free catch-up) breaks Great Tank and Iron Tank
at the first odd-frame skip, exactly where the anchors live. The conformance ROM is already satisfied
by the phase model. There is therefore no ownership-ordering change that both holds the two
instruction-identical anchors and moves Dynamite Bowl / Snake.

The remaining Dynamite / Snake gap is not ownership ordering:

- **Snake Rattle n Roll:** the first instruction divergence is at `176301`; the first *real* cycle
  divergence at `108806` is a `$2007` buffered-read data difference (`0x0C` vs `0x00`), not a
  timing event. The later NMI divergence follows a `$2002` poll that cleared the vblank hold at
  `(240,340)`, i.e. the absolute access tick, not the ordering of the dot at that tick.
- **Dynamite Bowl:** the divergence is the poll's absolute dot. The phase inside the CPU cycle is
  already 0; unko reads `$2002` at `(241,0)` and clears the flag before the ares dot-2
  `nmi_assert`, while ares reads at `(241,3)`. That is a whole-cycle difference in where the read
  lands, which the stage-3 global shift showed cannot be fixed uniformly: Great Tank / Iron Tank /
  BTTF need origin `-1`, Dynamite Bowl / Snake want the read one cycle later.

Closing that gap needs a decision the tick model cannot make: either hardware capture (Route B) or a
purpose-built ROM that pins the `$2002` read tick against the dot-2 edge independently of the game's
instruction stream. The per-dot ownership route is not that fix.

The switch stays off by default. The default path is byte-identical (SMB event log
`sha256 ee70a7ef52fbdc1d42fc7d709731156d26f0be0972889d86c6ecfd6258e354da`), the gate is green in
both modes, and no accuracy ledger or score row was changed.

## 6. Gate

Both modes were run on the final tree (`CARGO_TARGET_DIR=/var/home/Lordra/.cache/ownership`,
`TMPDIR=/var/tmp`, `CARGO_BUILD_JOBS=2`):

| check | default | `UNKO_CPU_PPU_OWNERSHIP=ares` |
|---|---|---|
| `cargo test -p unko-nes --test ppu` (31-ROM table) | 3/3 pass | 3/3 pass |
| `cargo test -p unko-nes` | 563 lib + all integration targets pass | same |
| `cargo test --workspace` | pass: 57 result groups, 1,292 tests | pass: 57 result groups, 1,292 tests |
| `cargo clippy --workspace --all-targets -- -D warnings` | clean | clean |
| `cargo clippy -p unko-nes --features apu-trace --all-targets -- -D warnings` | clean | clean |
| `cargo fmt --all --check` | clean | clean (mode-independent) |
| `cargo check -p unko-nes --no-default-features` | clean | clean |
| SMB (World), 60 frames, `UNKO_PPU_EVENT_LOG` | `sha256 ee70a7ef52fbdc1d42fc7d709731156d26f0be0972889d86c6ecfd6258e354da` | not claimed |

The 31-ROM table is the existing `vbl_nmi`/sprite suite; only the documented
`spr_overflow_emulator` harness entry diverges. No score matrix was run because the prototype does
not improve the target rows.

## 7. Reproduce

```sh
export CARGO_TARGET_DIR=/var/home/Lordra/.cache/ownership TMPDIR=/var/tmp
cargo build --release -p unko-cli
python3 tools/ares-nes-accuracy/phase_baseline.py ROM --frames 60 --config ownership \
  --unko "$CARGO_TARGET_DIR/release/unko"
UNKO_CPU_PPU_OWNERSHIP=ares cargo test -p unko-nes
```

Conformance signature:

```sh
python3 tools/snes-oracle/run-scheduler-conformance.py --engine ares --out /var/tmp/conf
UNKO_CPU_PPU_OWNERSHIP=ares "$CARGO_TARGET_DIR/release/unko" trace \
  /var/tmp/conf/conformance-1.nes --frames 170 --no-state --frame-state /var/tmp/conf/unko.fst
# decode the last FST1 record's WRAM with analyse-scheduler-conformance.decode
```
