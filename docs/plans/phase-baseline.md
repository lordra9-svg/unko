# Cycle-by-cycle baseline: the CPU/PPU interleave as it stands (2026-12-07)

**Status: measurement.** Route A, stage 1 of `docs/plans/phase-class-fix-plan.md`.
Base `main` `bfc739cb`, branch `diag/cycle-harness`. There is no emulator change
and no ledger change in this stage; the harness and this report are the
deliverable for stage 2.

## 1. Method

The harness `tools/ares-nes-accuracy/phase_baseline.py` runs both engines on
one ROM with every trace enabled and prints the first CPU/PPU divergence plus
the per-event-class dot/phase table:

    python3 tools/ares-nes-accuracy/phase_baseline.py "$ROM" --frames 60 --config default
    python3 tools/ares-nes-accuracy/phase_baseline.py "$ROM" --frames 60 --config phase-locked

`default` is the shipped 2-before/rest-after stepper. `phase-locked` is the
off-by-default model:

    UNKO_PPU_STEPPING=phase-locked UNKO_PPU_ORIGIN_SHIFT=-1

Both engines are run at 60 frames (ares traces one extra label frame, which the
harness trims). The traces are the same ones the existing tools use:

| trace | unko | ares |
|---|---|---|
| per instruction | `--cycle-trace FILE` | `ARES_CYCLE_TRACE` |
| per cycle | `UNKO_CPU_CYCLE_TRACE` | `ARES_CPU_CYCLE_TRACE` |
| PPU events | `UNKO_PPU_EVENT_LOG` | `ARES_PPU_EVENT_LOG` |

The first divergence is the first real pair from `normalised_cycle_diff`
(DMA masked, dummy-read conventions absorbed), not the first raw column
mismatch. The instruction drift is the number of aligned instruction indices
whose PC differs, the final `ares - unko` cycle drift, and the number of drift
step changes from `cycle_trace_diff`. The event table is measured over the
prefix before the first divergence; after the CPU streams diverge, per-class
event pairing is no longer meaningful and the tools report noise.

**Caveat on the event cycle column.** The event log's `c=` field is the
engine's internal PPU/CPU counter, not the per-cycle trace clock. Example
(Great Tank, phase-locked): both engines log `vblank_set` at `c=235859` and
`nmi_assert` at `c=235860`, while the CPU interrupt sequence starts at trace
cycle 235857. The dot coordinate (`y=,x=`) is the reliable comparison; the
`c` column is reported as logged and is not used to order events against the
per-cycle trace. This affects the default stepper too and is worth fixing in
stage 2 (record the CPU cycle at the PPU tick).

## 2. The tick model as it stands

### 2.1 ares (the target)

ares' master clock is `6 x colorburst` = 21.477 MHz. CPU cycles are 12 master
ticks and PPU dots are 4, so a CPU cycle is exactly 3 dots on NTSC. The CPU
runs in the same wall tick immediately after the PPU dot, so a bus access at
clock `T = 12n` observes the dot at `4k = T` after that dot's logic.

| event | ares tick |
|---|---|
| vblank hold set | `(vbs-1, 340)` |
| hold copied to the visible flag | `(vbs, 0)` |
| NMI line evaluated | `(vbs, 2)` |
| hold cleared | `(L-2, 340)` |
| flag cleared / NMI released | `(L-1, 0)` / `(L-1, 2)` |
| odd-frame dot skipped | `(L-1, 340)` when `field == 1` and rendering |

The interrupt is latched by `CPU::lastCycle` at the start of the instruction's
final cycle and consumed at the next instruction boundary.

### 2.2 unko default

Two PPU dots run before the bus access and the rest after it, per access. On
NTSC that is 2 before + 1 after. Event dots are not the ares dots; measured on
Great Tank / Iron Tank, default (unko - ares):

| class | dot offset | phase offset |
|---|---:|---:|
| `vblank_set` | +1 | +1 |
| `nmi_assert` | -1 | +2 |
| `nmi_release` | +5 | +2 |
| `vblank_clear` | +1 | +2 |
| `read2002` | +5 | +2 |
| `odd_sample` | +2 | +2 |

The odd skip is also on the opposite frame from ares in this mode. The raw
event logs show it directly: unko logs `odd_skip` at frames 35, 37, 39 ...,
ares at 33, 35, 37 ... with the same dot (261,340) but a cycle counter one
frame apart, so a naive pairing reports dot 0 and a whole-frame cycle skew
(`phase -89340`). That is the known default odd-label convention; the
phase-locked model uses the ares parity and pairs at phase 0.

### 2.3 unko phase-locked, origin -1

`System::end_cycle` delivers `floor((N - 1) * 3)` cumulative dots, so the bus
access sits on the cycle boundary before that cycle's dots. On Great Tank and
Iron Tank every event class has dot offset 0 and phase offset 0 (the `vsample`
phase column is not meaningful because `vsample` is a per-scanline sample, not
a state transition; its dot offset is 0). The odd skip uses the ares field
parity and matches:

| class | dot offset | phase offset |
|---|---:|---:|
| `vblank_set` | 0 | 0 |
| `nmi_assert` | 0 | 0 |
| `nmi_release` | 0 | 0 |
| `vblank_clear` | 0 | 0 |
| `read2002` | 0 | 0 |
| `odd_sample` / `odd_skip` | 0 / 0 | 0 / 0 |

## 3. Per-ROM first divergence (60 frames)

"First cycle" is the first real per-cycle pair; the PC and opcode are the
per-cycle record at that cycle (PC is the instruction start), written
ares / unko. "First PC" is the first instruction-index divergence. "Drift" is
differing PCs / aligned PCs, final cycle delta, drift step changes.

| ROM | config | first cycle, PC, class | events at the divergence | first PC divergence | drift |
|---|---|---|---|---|---|
| Great Tank (Japan) | default | 235856, F858 B0 / 00, phase (interrupt sequence) | unko nmi_assert (241,1); ares vblank_set (241,0) then nmi_assert (241,2) | index 81293, ares 235863 F854 / unko 235867 C21D | 44,665 / 599,441, +4252, 75 steps |
| Great Tank (Japan) | phase-locked | none | - | identical 598,024 instructions | 0 / 598,024, 0, 0 steps |
| Dynamite Bowl (Japan) (En) (Rev 1) | default | 27391, A3C1 AD / 00, phase (interrupt sequence) | unko read2002 (240,337) then nmi_assert (241,1); ares read2002 (240,332) then vblank_set (241,0) | index 7831, ares 27399 A3C4 / unko 27402 9A00 | 416,551 / 508,635, +36,165, 172 steps |
| Dynamite Bowl (Japan) (En) (Rev 1) | phase-locked | 86951, D78E 00 / 10, phase (interrupt sequence) | unko read2002 (241,0) after the flag copy; ares nmi_assert (241,2) and read2002 (241,3) | index 24711, ares 86964 9A00 / unko 86958 D790 | 430,052 / 498,570, +448, 129 steps |
| Iron Tank (USA) | default | 235856, F858 B0 / 00, phase (interrupt sequence) | unko nmi_assert (241,1); ares vblank_set (241,0) then nmi_assert (241,2) | index 81293, ares 235863 F854 / unko 235867 C21D | 130,914 / 598,995, +25, 125 steps |
| Iron Tank (USA) | phase-locked | none | - | identical 598,987 instructions | 0 / 598,987, 0, 0 steps |
| Snake Rattle n Roll (USA) | default | 27387, D2E1 AD / AD, phase ($2002 data) | unko read2002 returns 0x80, ares returns 0x00 at the same cycle | index 7828, ares 27397 D2E1 / unko 27396 D2E6 | 4 / 559,823, +1, 1 step |
| Snake Rattle n Roll (USA) | phase-locked | 108806, C3FD AD / AD, other ($2007 data 0x0C vs 0x00) | no state event within 8 cycles | index 53124, both cycle 176301, ares 0208 / unko 0203 | 431,630 / 558,702, -4,013, 421 steps |

### 3.1 Great Tank and Iron Tank (shared engine)

Default: at cycle 235856 both records still name PC F858 (the instruction
start PC), but ares fetches B0 (the poll branch) while unko's opcode is 00 (the
interrupt sequence). The NMI line is asserted at (241,1) in unko and (241,2) in
ares, one dot apart; the CPU's final-cycle sample therefore takes the interrupt
one poll earlier in unko. The instruction streams separate at index 81293 and
the final drift is small for Iron Tank (+25) and larger for Great Tank (+4252).
Neither is a cycle-count bug at the divergence; it is the interrupt decision.

Phase-locked: the per-cycle and per-instruction streams are byte-identical for
the whole 60 frames (598,024 / 598,987 instructions, drift 0, no step
changes), and every event class is at dot and phase 0. This is the strongest
anchor available for stage 2: the scheduler must preserve it.

### 3.2 Dynamite Bowl

Default: unko starts the interrupt at cycle 27391 while ares is still in the
poll loop; ares' next $2002 read returns 0x90 and it takes the interrupt four
cycles later. The instruction streams then diverge at index 7831 (ares A3C4,
unko 9A00) and the final drift is +36,165 cycles. The event table over the
first frame shows the default read2002 at dot +5 / phase +2.

Phase-locked: the dot and phase offsets are 0 before the divergence, but the
first real divergence still occurs at cycle 86951, in the vblank race on the
Dynamite Bowl poll loop. The event log makes the mechanism explicit:

    unko  (241,0) vblank_set, then read2002 d=80 at (241,0): the read clears
          the flag before dot 2, so no nmi_assert is logged and this vblank
          raises no NMI
    ares  (241,0) vblank_set, (241,2) nmi_assert, then read2002 d=80 at (241,3):
          the NMI edge was latched at dot 2 and the CPU takes it

The phase inside the CPU cycle is the same in both engines (0); the absolute
dot of the poll read is not. This is the origin coupling in its purest form:
origin -1 puts the poll on dot 0 (missing the dot-2 edge), origin 0 would put
it on dot 3 (matching ares) but the same lever loses Great Tank / Iron Tank /
BTTF.

### 3.3 Snake Rattle n Roll

Default: unko's $2002 read returns 0x80 at cycle 27387 and ares' returns 0x00;
ares sees 0x80 at its cycle 27394. Both engines eventually see the flag, but
the poll loop exits seven cycles apart. This is the smallest default divergence measured here
(4 differing PCs, final drift +1). The read2002 prefix is dot +5 / phase +2.

Phase-locked: the first real per-cycle divergence is not the phase class. At
cycle 108806 the $2007 read returns 0x00 in unko and 0x0C in ares after the
same $2006 address write; the two later $2007 reads agree. This is a buffered
data difference (class "other"), not a CPU/PPU timing difference, and it does
not change control flow at that point (the instruction streams are still
identical). Stage 2 should not expect the scheduler to fix it; it is listed
here so it is not mistaken for the phase failure.

The first instruction divergence is at index 53124, cycle 176301 in both
engines: ares takes an NMI to 0208 while unko stays at 0203. The event log
shows unko reading $2002 at (241,20) with d=0x05 and ares reading (241,2) with
d=0x85; unko's poll read at (240,340) had already cleared the vblank hold, so
the flag was suppressed. Again the phase is right and the absolute access dot
is one CPU cycle earlier than ares.

## 4. What stage 2 must close

1. **One timeline.** The default stepper's access split gives every event a
   different nonzero dot and phase offset. The phase-locked model already
   removes those offsets on Great Tank / Iron Tank; the remaining design work
   is the cycle-to-dot ownership, not the event dot constants.
2. **Absolute access tick, not just phase.** Dynamite Bowl and Snake
   phase-locked have a zero phase but still diverge because the poll read lands
   one CPU cycle (3 dots) earlier than ares. The scheduler must reproduce the
   whole-cycle alignment and decide the $2002 read tick together. A global
   origin cannot do both: origin -1 keeps Great Tank / Iron Tank / BTTF, origin
   0 keeps Snake (and fixes the Dynamite Bowl poll), as the earlier experiments
   measured.
3. **NMI latch vs poll.** The edge is latched at the PPU dot and sampled by the
   CPU at the instruction's final cycle. Both are already modelled; the
   remaining error is that the dot that is "the final cycle" depends on the
   whole-cycle alignment. This is the quantity to pin with a scheduler test
   (an assert at (vbs,2) followed by a read at (vbs,0)/(vbs,3) should give the
   ares decisions).
4. **Odd-skip parity.** Keep the phase-locked parity fix; the default stepper
   still skips on the opposite frame and the report shows the one-frame event
   skew. Do not change the default path in stage 2 without its own measurement.
5. **Trace correlation.** The event `c` column is not the per-cycle trace
   clock. Stage 2 should either stamp events with the CPU trace cycle or add a
   separate correlation field, so the first divergence can be read as one tuple
   without an offset caveat.

## 5. Reproduce

    # one ROM, one configuration
    TMPDIR=/var/tmp nice -n 19 \
      python3 tools/ares-nes-accuracy/phase_baseline.py \
      "/path/to/Great Tank (Japan).nes" --frames 60 --config default

    # the raw tools the harness composes
    python3 tools/ares-nes-accuracy/cycle_trace_diff.py first ARES UNKO
    python3 tools/ares-nes-accuracy/normalised_cycle_diff.py --summary ARES UNKO
    python3 tools/ares-nes-accuracy/dot_phase_diff.py UNKO_EVENTS ARES_EVENTS

The harness tests are synthetic and need no ROMs:

    python3 -m unittest tools/ares-nes-accuracy/test_phase_baseline.py

## 6. Scope and limits

- 60 frames per run; the interesting divergences happen in frames 1-8 and the
  streams are compared over the whole run.
- One dump was used per title (the No-Intro headered set): Great Tank (Japan),
  Dynamite Bowl (Japan) (En) (Rev 1), Iron Tank - The Invasion of Normandy
  (USA), Snake Rattle n Roll (USA). The SNK 40th Great Tank re-release and the
  Japanese Dynamite Bowl are separate dumps and were not run here.
- The event table is measured only before the first divergence. After that
  point the per-class pairing is not meaningful; the report says so rather than
  presenting noisy offsets as a phase measurement.
- A first divergence is an execution-level result, not a video score. Dynamite
  Bowl is documented at 100.000 under the phase model even though its
  instruction stream diverges here; the two measures answer different
  questions.
- No emulator code, ledger, or default path changed. The phase-locked model
  remains opt-in.

## 7. Stage 2 result: the ares timeline is the phase model (2026-12-07)

**Status: measurement and an off-by-default switch.** Route A stage 2 of
`docs/plans/phase-class-fix-plan.md`. Branch `exp/scheduler-core`, base `main`
`d16c9954`. There is no behaviour claim and no ledger change; the default
stepper is byte-identical.

### 7.1 The switch

`UNKO_CPU_PPU_INTERLEAVE=ares` (default off, NTSC only) selects the ares-style
timeline:

- one master timeline: `advance_scheduled_cycle` delivers
  `floor((n + origin) * cpu_divider / ppu_divider)` cumulative dots by the end
  of CPU cycle `n`, so NTSC and Dendy consume exactly three dots per CPU cycle
  and PAL repeats `3,3,3,3,4`;
- the CPU bus access runs in `begin_cycle`, before that cycle's dots, so it
  observes the previous cycle's cumulative position - the ares tick;
- the PPU consumes the cycle's dots after the access (in `end_cycle`), with the
  ares event dots and the RP2C02 odd-frame parity;
- the schedule origin is fixed at the measured ares residual (one whole CPU
  cycle, `ARES_ACCESS_ORIGIN = -1`). Unlike the phase-locked experiment,
  `UNKO_PPU_ORIGIN_SHIFT` is ignored: the tick is part of the timeline, not a
  tunable residual. PAL and Dendy keep the split stepper byte-identically.

The implementation reuses the off-by-default cumulative scheduler. In other
words, the phase-locked model *already is* the stage-2 timeline; the new
switch fixes the origin and removes the lever. Unit tests pin the arithmetic
(NTSC/Dendy three dots per cycle, PAL `3,3,3,3,4`), the ares access tick, the
fixed origin, and the NTSC-only gate (`ares_timeline_*` in
`crates/unko-nes/src/system.rs`).

### 7.2 Per-ROM result (60 frames)

`phase_baseline.py --config ares` against the phase-locked column of section 3.
All three trace files (per-instruction, per-cycle, PPU events) are byte-identical
between the two configurations for every ROM:

| ROM | first per-cycle divergence | first instruction divergence | drift |
|---|---|---|---|
| Great Tank (Japan) | none | identical, 598,024 instructions | 0/598,024, +0, 0 steps |
| Iron Tank (USA) | none | identical, 598,987 instructions | 0/598,987, +0, 0 steps |
| Dynamite Bowl (Japan) (En) (Rev 1) | 86951, phase (interrupt sequence) | index 24711; ares 86964 `9A00` / unko 86958 `D790` | 430,052/498,570, +448, 129 steps |
| Snake Rattle n Roll (USA) | 108806, other (`$2007` data) | index 53124; both 176301, ares `0208` / unko `0203` | 431,630/558,702, -4,013, 421 steps |

The stage-2 success criterion (no worse than the phase model) is met by
equality: no ROM diverges earlier, and the two identical-anchor ROMs stay
instruction-identical.

### 7.3 Conclusion and the smallest stage-3 delta

**The ares timeline is behaviourally identical to the phase-locked model**, so
the phase model already implements the stage-2 core. The remaining work is not
more scheduler arithmetic; it is the interrupt-poll tick.

The smallest stage-3 delta is the **absolute `$2002` poll cycle**, not the phase
inside the cycle. The phase is already 0; Dynamite Bowl and Snake still read
`$2002` one CPU cycle (three dots) earlier than ares. In Dynamite Bowl at
(241,0) unko's poll clears the flag before ares' dot-2 `nmi_assert`, while ares
reads at (241,3) after the edge. A global origin cannot fix this: Great Tank,
Iron Tank and BTTF need origin -1, Dynamite Bowl and Snake want origin 0 (the
coupling recorded in `docs/plans/cpu-ppu-interleave.md`). Stage 3 must make the
`$2002` read observe the flag and latch the NMI at the instruction's final
cycle (ares' `lastCycle()` latches `interruptPending` before the final bus
access), instead of moving every access by a whole-cycle origin.

One observation goes with it: the phase model advances its cumulative dot
counter across the skipped pre-render dot - the skip is one of the dots in the
cycle's batch - whereas ares' skip does not execute `step(1)` and does not
advance the PPU clock. That makes the CPU-cycle-to-dot-coordinate relation
differ by one dot on skip frames, which is why the `$2002` dot offset dithers
by frame instead of being constant. It is the second thing stage 3 should
check after the poll tick, not a change to make here.

The event `c` correlation caveat of section 1 also remains for stage 3.

### 7.4 Gate

Both modes, on this branch:

| check | result |
|---|---|
| `cargo test -p unko-nes --test ppu` | 3/3 pass (12 `vbl_nmi` + 19 sprite; documented `spr_overflow_emulator` harness entry) |
| `cargo test -p unko-nes` | 563 lib tests and every integration target pass |
| `UNKO_CPU_PPU_INTERLEAVE=ares cargo test -p unko-nes --test ppu` | 3/3 pass |
| `UNKO_CPU_PPU_INTERLEAVE=ares cargo test -p unko-nes` | 563 lib tests and every integration target pass |
| `cargo test --workspace` | pass |
| `cargo clippy -p unko-nes --features apu-trace --all-targets -- -D warnings` | clean |
| `cargo clippy --workspace --all-targets -- -D warnings` | clean |
| `cargo fmt --all --check` | clean |
| `cargo check -p unko-nes --no-default-features` | clean |
| SMB (World), 60 frames, default path, `UNKO_PPU_EVENT_LOG` | `sha256 ee70a7ef52fbdc1d42fc7d709731156d26f0be0972889d86c6ecfd6258e354da`, matches the recorded baseline |
| `python3 -m unittest tools/ares-nes-accuracy/test_phase_baseline.py` | 15 tests OK |

Reproduce:

    python3 tools/ares-nes-accuracy/phase_baseline.py ROM --frames 60 --config ares
    UNKO_CPU_PPU_INTERLEAVE=ares cargo test -p unko-nes --test ppu

## Stage 3 result: a uniform read tick cannot reach ares parity (2026-12-07)

The last lever was to make a PPU register read observe the ares tick (`UNKO_CPU_PPU_READ_TICK=ares`,
delivering part or all of the pending cycle's PPU dots before a `$2000-$3FFF` read), so the `$2002` poll sees
the same flag ares sees. Baseline reproduced exactly: Great Tank/Iron Tank instruction-identical at origin -1,
Dynamite first divergence 86951, Snake 108806.

Variant matrix (ares timeline + read tick, 60 frames), first divergence per ROM:

| shift | Great Tank | Iron Tank | Dynamite | Snake |
|---|---|---|---|---|
| 3 dots (full cycle) | **27392** `$2002 data` | **27392** `$2002 data` | not measured | not measured |
| 1 dot | **1,039,930** (f~35) | **1,099,497** | unchanged 86951 | PC div later (89,716) |
| 2 dots | **1,039,930** | **1,337,735** | unchanged 86951 | **worse: 27394** |

No variant is gate-green, so the gate and the score matrix were not run. The structural finding is the
important part: **the read cannot be a global shift.** Great Tank and Iron Tank are instruction-identical
precisely because their polls land on the ares dots; moving every PPU read by even one dot changes poll
decisions at the vblank edges and breaks them within ~35 frames. A read-tick switch would have to be
conditioned on something ares-faithful, not on ROM identity, and no such condition was found.

The remaining route is therefore the one the plan already named in its largest form: match ares' CPU/PPU
**thread synchronization** (a per-dot ownership model), not move only PPU register reads. That is larger than
this brief.

Two instrument notes for any future attempt: at the 1-dot Great Tank divergence the unko per-cycle trace shows
`$2002 R 80` while the event log at the same `c` says `read2002 d=00` (x=320) - the trace and event log need
to agree before a shifted-read result is trusted; and the first full-batch run hit the `/tmp` tmpfs quota, so
Dynamite/Snake full-batch rows are missing rather than failed (runs moved to `/var/tmp`).

Rejected. The experimental patch is saved at `/tmp/opencode/stage3-read-tick.patch`; no code was merged, the
default path was not modified, and the phase class remains closed with this as its last measured lever.
