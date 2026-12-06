# PPU/CPU stepping rework (phase-locked)

## Why

The one-dot phase difference is the last structural class left in the NES backlog:

    unko   vblank flag and NMI line rise together at (241, dot 1)
    ares   flag at (241, dot 0), NMI line at (241, dot 2)   (ares/fc/ppu/ppu.cpp:169-174)
    Mesen  _nmiScanline = 291 for Dendy, same shape

It costs rows directly (Ice Hockey DENDY 92.14 with its residual at `dx +2`; Dynamite Bowl 93.17 through the
NMI-vs-`$2002` race) and indirectly through every NMI-driven raster routine.

Every *constant* lever was measured and refused: moving the flag dot, the line dot, a 3+0 interleave, the combined
model and the ares hold model each break `vbl_nmi_disable`, `vbl_nmi_control` or `vbl_nmi_even_odd_timing`. The
problem is not the constant; it is that the stepping model fixes the CPU/PPU phase at 2-dots-before/rest-after
per bus access, so any dot change moves everything at once.

## Current model (unko)

    system.rs:1684  next_cpu_dots(): ppu_credit += cpu_divider; dots = credit / ppu_divider   (3 on NTSC)
    begin_cycle():  advance_ppu_cycle(before = dots.min(2))
    end_cycle():    advance_ppu_cycle(end_dots = dots - before)

Each CPU cycle advances 2 PPU dots before the bus access and the remainder after. The phase is therefore pinned at
2/1 (NTSC) and (2,1) or (2,2) for PAL/Dendy, and the vblank dot follows from it.

## Reference model (ares)

`CPU::step(rate)` advances the CPU thread and synchronizes; the PPU thread consumes its own rate on the same
scheduler timeline (ares/fc/cpu/cpu.cpp:127). There is no per-access split: the ratio is a fixed rational and the
scheduler's accumulated time decides how many dots land between two CPU cycles. The flag and NMI dots are then
independent constants on top of a stable schedule.

## Target invariant

For every CPU cycle `c`, the PPU dot count elapsed by the **end** of `c` is exactly
`floor(c * ppu_rate / cpu_rate)` (integer maths, no per-access split), and the bus access happens at a fixed
fraction within that cycle matching the reference. Dot ordering inside the PPU is unchanged.

## Stages

**A - measure, no behaviour change.**
Extract the reference schedule from ares (event log on a fixed ROM), build `tools/ares-nes-accuracy/dot_phase_diff.py`
to compare unko's `UNKO_PPU_EVENT_LOG` with ares' `ARES_PPU_EVENT_LOG` per CPU cycle, and add a unit test that pins
the current 2/1 split so any change is visible. Deliver the exact ares dot offsets per cycle.

**B - implement behind a switch.**
`UNKO_PPU_STEPPING=phase-locked`: cumulative dot model, bus access at the measured fraction, no default change.
Assertions: dots per cycle and per line match the reference within the model's own arithmetic. Compare event logs
on 3-5 ROMs, then run the full gate.

**C - enable only on evidence.**
If stage B is gate-green and the dot phase matches ares, enable by default, measure the phase-class rows and the 24
controls, and keep or revert on the numbers.

## Gate (mandatory at B and C)

    cargo test -p unko-nes --test ppu -- --nocapture        # 31-ROM table, only spr_overflow_emulator divergent
    blargg vbl_nmi_timing: nmi_disable, nmi_timing, even_odd; ppu_vbl_nmi; sprite hit; MMC3 IRQ
    cargo test -p unko-nes ; cargo test --workspace
    cargo clippy --workspace --all-targets -- -D warnings
    cargo clippy -p unko-nes --features apu-trace --all-targets -- -D warnings
    cargo fmt --all --check ; cargo check -p unko-nes --no-default-features
    controls: the 24 titles, no previously-perfect row may drop

## Risk and rollback

High: this is the stepper every mapper, DMA path and APU interaction rides on. Default off in stage B, one commit
per stage, revert by dropping the branch. No ledger or accuracy claim until stage C is measured.
## Stage A result: the phase offset is constant per event class (2026-12-05)

Measured on `Super Mario Bros. (World)`, 60 frames, both engines' dot-level event logs, aligned per event class
by frame and resynced locally (`dot_phase_diff.py`):

    class        pairs   dot offset   constant   phase offset
    nmi_assert      54       -1          yes          +2
    vblank_set      59       +1          yes          +1
    read2002     14548       +5          no           +2
    odd_sample      59       +2          yes      +2 / +5
    vsample      15459        0          yes          +3

`dot offset` is the raw PPU-dot difference; `phase offset` removes whole CPU cycles (`dot - 3 * cycle delta`) and
is the quantity the stepper has to reproduce. The two structured events are **constant**: unko asserts the vblank
flag one dot after ares and the NMI line one dot before it, with a stable 1-2 dot phase inside the 3-dot CPU
cycle. `read2002` is not constant because it is a software-issued read whose CPU cycle varies with the program.

That result is what justifies the rework over a constant tweak: the error is not a single dot value, it is the
position of every event inside its CPU cycle, which the 2-before/rest-after split fixes at 2/1. Stage B changes
the schedule, not the dot constants.
## Stage B result: blocked — the schedule alone breaks the authoritative ROMs (2026-12-05)

The cumulative schedule (bus access at the cycle-start dot, `floor(c * cpu_divider / ppu_divider)` dots per
cycle, behind `UNKO_PPU_STEPPING=phase-locked`) was implemented, measured, then reverted. Result:

**Switch-on ROM table: FAILED.**

    --- vbl_nmi_disable.nes --- pc E535 cyc 4809423 F8 02
    --- vbl_nmi_basics.nes / vbl_nmi_control.nes / spr_hit_*.nes --- F8 00/01
    test result: FAILED. 2 passed; 1 failed   (failures: vbl_nmi_suite)

Default mode (switch unset) stays green: `cargo test --workspace` pass, 3 passed in the 31-ROM table with only
`spr_overflow_emulator` divergent, both clippy configs, fmt, `no-default-features` all pass.

**Event-log comparison**, SMB 60 frames, priming clock kept, log `c=` origin counting the priming cycle:

    class        raw dot   phase
    read2002        +3        0     <- the bus-access move does fix this once the origin is right
    nmi_assert      -1       -1     <- cannot become 0 by any cycle-origin shift
    vblank_set      +1       -2

unko emits the NMI at `(241,1)` and ares at `(241,2)`, so `dot_offset = -1` and no integer cycle shift makes the
phase 0. The same holds for the flag (`(241,1)` vs `(241,0)`). The only remaining fix is moving those dots to
ares' constants — the constant lever already measured and refused, and the switch-on gate reproduces exactly that
rejection (`vbl_nmi_disable` F8 02).

**Conclusion:** the phase-locked stepping rework does not unlock the class. The schedule change fixes the
software-visible `read2002` phase but the structured events are pinned by the dot constants, and those constants
are load-bearing for the authoritative hardware tests. The worktree is clean at `44d52828`, nothing was merged,
and the experimental patch is preserved at `~/.cache/accuracy-evidence/archive-2026-12-05/patches/stage-b-blocked.patch`.
## Stage C result: schedule + ares event dots together — rejected at the gate (2026-12-05)

The untested combination from the Stage B conclusion was implemented behind the same switch, commit
`036dac8b` on branch `exp/stepping-dots` (series archived at `~/.cache/accuracy-evidence/archive-2026-12-05/branches/exp_stepping-dots/`):

- the Stage B cumulative schedule (bus access at the cycle-start dot, `floor(c * cpu / ppu)` dots per cycle);
- **and** ares' two-event split: `STATUS_VBLANK` at dot 0, NMI line at dot 2 of the vblank scanline,
  with `latch_visible_frame` left at dot 1 and the pending-edge/suppression semantics unchanged.

### The dots moved exactly as intended

`UNKO_PPU_EVENT_LOG` vs `ARES_PPU_EVENT_LOG`, SMB and SMB3, `dot_phase_diff.py`:

| class | switch off (dot) | switch on (dot) |
|---|---:|---:|
| `vblank_set` | +1 | **0** |
| `nmi_assert` | −1 | **0** |
| `read2002` | +5 (modal) | **+3** |

Dynamite Bowl shows the same raw-dot movement (`vblank_set` +1→0, `nmi_assert` −1→0, `read2002` +5→+3).
So the event positions now match ares; the residual "phase" column is a whole-cycle origin skew, not a dot offset.

### Default path is untouched

Switch unset: SMB event log is byte-identical to the `main` baseline (`sha256 ee70a7ef…`), the 31-ROM table
passes (3/3, only `spr_overflow_emulator` divergent), 554 lib tests pass, workspace/clippy/fmt/no-default all
green.

### Switch on: fixed `disable`/`control`, broke five other ROMs and the DMC path

```
vbl_nmi_disable            PASS      (the Stage B failure)
vbl_nmi_control            PASS
vbl_nmi_clear_timing       F8 07     regressed
vbl_nmi_suppression        F8 06     regressed
vbl_nmi_even_odd_frames    F8 03     regressed
vbl_nmi_even_odd_timing    Failed #3 "Clock is skipped too late"
vbl_nmi_on_timing          Failed
vbl_nmi_set_time           Failed
sprite suite               18/19, spr_overflow_emulator F8 03 (already divergent)
mmc3_irq_tests             6/6 pass
```

Two lib tests also fail under the switch: the default 2/1 split pin (it asserts the default unconditionally) and
`dmc_dma_stealing_matches_the_reference_benchmark` (left 56,823 / right 54,264) — the cumulative schedule
changes DMC DMA stealing.

### Why, and the narrowed follow-up

This is structural, not a constant to tune: the suppression and clear windows
(`nmi_suppress_dot` / `vblank_suppress_dot` / `vblank_clear_dot` = 1) and the DMC DMA path are still keyed to
the old same-dot model. Making those schedule-aware is the next bounded step, together with making the split
pin mode-aware. Do not retry the same commit without them — it fails the same way.

The branch is kept at `036dac8b` for that follow-up. The switch stays off by default; nothing was merged and no
accuracy row moved.
## Stage C full-ledger result: the phase model is net-negative as a default (2026-12-05)

The gate-green phase model (`exp/phase-campaign`, cherry-picked onto main `3d7a4b58`) was revalidated
against all 2,652 unique measured contents with `UNKO_PPU_STEPPING=phase-locked` and the corrected ±8
alignment. Every row was re-measured; the eight shard ledgers were merged by SHA-256.

**Result: 27 rows move below-100 -> 100.000, 42 rows move 100.000 -> below. Net below-100: 125 -> 140.**
The model is rejected as a default.

### Gains (27, all NTSC)

```
Dynamite Bowl (Japan) (En) (Rev 1)   93.17 -> 100.000
Dynamite Bowl (Japan)                94.51 -> 100.000
Back to the Future Part II & III     95.27 -> 100.000
Yoshi (USA)                          95.81 -> 100.000
America Daitouryou Senkyo            95.83 -> 100.000
+ 22 rows between 99.28 and 99.999
```

Twelve of the 27 also cross with the default model at ±8 alone (the shift-cap audit), so the phase
model's own contribution is the remaining 15, including both Dynamite Bowl dumps, BTTF, and America.

### Regressions (42: 35 PAL, 7 NTSC)

```
Great Tank (Japan)                   100 -> 90.03    (also the SNK 40th re-release)
Snake Rattle n Roll (USA)            100 -> 99.63
Fuzzical Fighter (Japan)             100 -> 99.9998
Al Unser Jr. Turbo Racing (USA)      100 -> 99.9999
Idol Hakkenden (Japan)               100 -> 99.9999
Street Fighter 2010 (USA)            100 -> 99.9999
35 PAL/Europe rows                   100 -> 99.03 .. 99.92
```

The concentration in PAL rows (35 of 42) points at the vblank window constants being NTSC-specific:
the split model applies `vblank_scanline` generically, but RP2C07/PAL and Dendy need their own event
dots. The NTSC drops are separate: Great Tank at 90.03 is large and needs its own diagnosis; Snake
Rattle n Roll at 99.63 is a second; five rows sit at 99.9998-99.9999, one or two pixels.

### Decision

- Do not enable the model by default. The project rule (no perfect row may drop) is violated by 42 rows.
- Keep the branch (gate-green, default byte-identical, 24 controls clean) as the base for a region-gated
  follow-up: NTSC-only would remove the 35 PAL regressions and keep the 27 NTSC gains, leaving 7 NTSC
  drops to fix (Great Tank and Snake Rattle n Roll first).
- The optional ±8 alignment is independent and is being measured separately with the default model;
  widening the search can only raise scores, and the shift-cap audit found 12 boundary rows crossing
  with zero drops.
## NTSC gate: +15 phase-only gains, but Great Tank is a hardware-race conflict (2026-12-06)

The phase model was gated to `Region::Ntsc` (`3198c52a`): PAL/Dendy take the old split path, and the gate is
re-evaluated on region change. Verification:

- gate green in both configurations (31 ROMs, 555 lib tests, workspace, clippy x2, fmt, no-default);
- PAL byte-identical to `main` on Side Pocket and Iron Tank Europe (event log, idxseq, trace all identical);
- switch-off byte-identical on SMB; switch-on moves `vblank_set` 1->0 and `nmi_assert` 1->2.

**Scores vs shipped main (±8): 15 phase-only gains, 8 drops (7 games).** The other 12 of the campaign's 27
gains already cross at ±8 on main.

```
gains   BTTF 98.77->100, Battletoads-DD 99.91->100, Crisis Force 99.9999->100,
        Dynamite Bowl x2 96.45/93.91->100, Eliminator 99.72->100, Hana no Star 99.9999->100,
        Indiana Jones 99.9999->100, My Life My Love 99.98->100, Robin Hood 99.28->100,
        Tecmo Bowl 99.96->100, Win Lose or Draw 99.9999->100, Yoshi no Tamago 95.70->100,
        Zoids x2 99.9999->100
drops   Great Tank (Japan) 100->90.03, Great Tank (SNK) 100->90.03, Snake Rattle n Roll 100->99.63,
        Fuzzical Fighter / Al Unser Jr. / Idol Hakkenden / Street Fighter 2010 100->99.9998-9999,
        Hissatsu Shigoto Nin 100->99.9997
```

The 35 PAL regressions are gone; the gate does its job. The 24 controls are all 100.000.

### Great Tank is a `$2002` race, not a mapper bug

Frames 36-59 only (60-119 pixel-identical). The screen is a title flash of the PPU emphasis bits:
indices alternate `0x0F` <-> `0x1CF`, `$2001` `0x0A` <-> `0xEA`. Geometry, tiles, sprites, OAM and scroll are
identical; only the emphasis bit differs. The game times the flash from a dense `$2002` polling loop (a read
every 21 dots), not an NMI handler. At its frame 43/vblank dot 0 ares returns `$2002 d=80`; the phase model
reads at dot 0, returns `d=00`, sets `vblank_suppressed`, and the game misses the write.

A candidate fix (dot-0 `$2002` returns the flag set, as ares does) takes Great Tank to 100.0000 in a scratch
build, but it removes the documented hardware `$2002` race that the project deliberately preserves (the
Tokoro-san case, where a read on the flag-set dot returns 0 and suppresses the NMI). It was not committed.

So the NTSC model is net +7 rows (109 -> 102) but violates "no perfect row may drop" through Great Tank and
Snake Rattle n Roll. Enabling it requires deciding whether ares' dot-0 read or the hardware race is right, or
arbitrating Great Tank against Mesen/FCEUX/Mednafen under the phase model. Until then the branch stays
unmerged and off by default.
## Four-oracle arbitration of the eight NTSC drops (2026-12-06)

Measurement only: `main` is `685787db`, the phase model is `exp/phase-ntsc` (`3198c52a`, NTSC gate
active), and no ledger value or score was changed. Branch `measure/phase-arbitration`, release binary
`/var/home/Lordra/.cache/arbphase/release/unko`, `UNKO_PPU_STEPPING=phase-locked`. Each row was captured
for 128 frames against ares, Mesen 2, FCEUX 2.8 and Mednafen 1.32.1 and scored with the campaign
comparator (`rerun_index`/`mesen_compare` method): **primary global +/-8 over absolute trace frame
numbers** (uniform-prefix exclusion, unko frames 30..119), **secondary per-frame +/-8 cross-check**,
Mednafen per-frame +/-8 RGB. The phase-on ares numbers reproduce the gate session exactly
(Great Tank 90.0259, Snake Rattle 99.6280, 99.9997-99.9999 for the rest).

The eight rows are seven games: the two Great Tank dumps render identically. The table also carries
the **same binary with the switch off** (`main` byte-for-byte in the tested cases) to separate a
phase effect from a stale oracle baseline.

| Title | main vs ares | phase ares global (shift) | phase ares per-frame | Mesen global (shift) | FCEUX global (shift) | Mednafen | verdict |
|---|---:|---:|---:|---:|---:|---:|---|
| Great Tank (Japan) | 100.0000 (-1) | **90.0259** (-1) | 100.0000 (90/90 exact) | 89.0280 (-4) | 84.8841 (-3) | 100.0000 | cadence regression |
| Great Tank (SNK 40th) | 100.0000 (-1) | **90.0259** (-1) | 100.0000 (90/90 exact) | 89.0280 (-4) | 84.8841 (-3) | 100.0000 | cadence regression |
| Snake Rattle n Roll (USA) | 100.0000 (-1) | **99.6280** (-2) | 99.6520 | 99.6164 (-2) | 99.6142 (0) | 99.6402 | real divergence |
| Fuzzical Fighter (Japan) | **99.9998** (-1) | 99.9998 (-1) | 99.9998 | 99.9998 | 99.9998 | 99.9998 | baseline drift |
| Al Unser Jr. Turbo Racing (USA) | 100.0000 (-1) | 99.9999 (-2) | 99.9999 | 99.9999 (-2) | 99.9988 (0) | 99.9999 | real, 5 px |
| Idol Hakkenden (Japan) | 100.0000 (-1) | 99.9999 (-1) | 99.9999 | 99.9999 (-1) | 99.9999 (+1) | 99.9998 | real, 8 px |
| Street Fighter 2010 (USA) | 100.0000 (+0) | 99.9999 (-1) | 99.9999 | 99.9999 (-2) | 99.9999 (0) | 99.9999 | real, 6 px |
| Hissatsu Shigoto Nin (Japan) | 100.0000 (-5) | 99.9997 (-5) | 100.0000 | 99.9997 (+2) | 99.9513 (+8) | 100.0000 | alignment boundary |

**Answer: ares is the outlier on none of the eight rows.** The drops split into four classes, and the
two-engine rule does not identify an ares artefact on any of them. On the five rows where two or more
independent engines reach 99.9, ares is also >=99.9 and the engines agree with ares on the differing
pixels; on the two large rows no two independent engines reach 99.9. The pixel work:

### Great Tank: real cadence regression, not an ares artefact

The flash is a full-screen emphasis applied to the whole frame. The rendered index is `0x0F` (no
emphasis) <-> `0xCF` (emphasis bits 5+6, i.e. `$2001` emphasis = 3) on all 61,440 pixels; the recorded
last `$2001` write is `0x0A` <-> `0xEA`. Per-frame emphasis (own frame numbers, frames 36-59):

```
phase-on  1111111 000 1111 0000 11 00 11 00
ares      111111 00 11 00 11 00 1111 0000
Mesen     . . . . 1 . . 1 1 1 1 . . 1 1 . . 1 1 . . . (0xFF on emphasised non-black only)
FCEUX     . . . . . . 1 . . . 1 1 . . 1 1 . . . . 1 1 1 1
```

Mesen and FCEUX have no emphasis entries in their RGB->index tables: an emphasised non-black pixel is
written `0xFF` and an emphasised black pixel is written as base black, so their 0xFF counts are only a
lower bound and they cannot score the emphasis bits. Mednafen renders emphasis in RGB.

**The global 90.0259 is real but it is a frame-cadence change, and the per-frame 100 hides it.** At
per-frame +/-8 the phase capture is pixel-identical to ares on all 90 scored frames (90/90 exact); the
screens are the same, but they are shown on different frames. Emphasis-invariant non-black screen-run
boundaries for frames 30-70:

```
ares      41 45 49 53
Mednafen  40 45 49 55
main      42 46 50 54   (ares + 1)
phase-on  42 47 55 59   (1-6 frames behind)
```

Two independent engines (ares and Mednafen) share the faster cadence; the phase model falls behind by
up to six frames by the fourth screen. The `$2002` race is not merely an oracle artefact: it changes how
long the game holds each flash screen. The candidate dot-0 `$2002` fix should be evaluated with this
cadence in mind, not only with the pixel score.

### The six remaining rows

- **Snake Rattle n Roll: real divergence, and ares was the outlier on main.** Phase-on differs from ares
  on 20,568 px over all 90 scored frames (~200-267 px/frame; unko draws `0x0F` where ares draws `0x08`/
  `0x28`/`0x38`, a sprite edge). But main is 100.0000 vs ares and only 99.6394/99.6370/99.6754 vs Mesen/
  FCEUX/Mednafen, so the 100 baseline was an ares-only match. Phase-on lands at the multi-engine
  consensus (~99.61-99.64 vs all four). No engine reaches 99.9, so this is a genuine multi-engine
  divergence, not an ares artefact of the phase drop.
- **Fuzzical Fighter: not a phase drop at all.** The switch-off binary also scores 99.9998 against the
  current four captures, at different pixels (12 px at frames 53/73/75) from the phase capture (10 px at
  37/49/93/97/101). The ledger's 100 was tested 2026-12-02; the local ares binary is dated 2026-12-05.
  The recorded 100 predates the current oracle build. This row should be removed from the drop list, not
  attributed to the phase model.
- **Al Unser Jr. (5 px), Idol Hakkenden (8 px), Street Fighter 2010 (6 px): real but sub-0.1%.** In each
  case ares, Mesen and Mednafen agree with each other on the reference value at the differing pixels and
  the phase capture is the only one that differs (frame 116 x250-254, frame 72 x240-247, frame 51
  x105-111). These are one-frame sprite-edge differences. They are real unko changes at the 99.9999
  level, not ares artefacts, and are far above the 99.9 bar in both directions.
- **Hissatsu Shigoto Nin: alignment boundary, not a rendering difference.** The 15 px (frame 113) exist
  only at the global shift -5; per-frame ares and Mesen are 100.0000. FCEUX's 99.9513 is present on main
  too (99.9516) and is a separate pre-existing oracle difference. Not a phase regression.

### Implication for enabling the NTSC model

The gate's "8 drops" overstates the risk and misattributes most of it:

- **2 rows (Great Tank x2)** are a real cadence regression that the global metric reports correctly and
  the per-frame metric masks. This is the row the dot-0 `$2002` decision has to settle.
- **1 row (Snake Rattle)** is a real divergence from all four engines, but ares was the outlier on main,
  so the 100 -> 99.63 drop is the loss of an ares-only match.
- **3 rows (Al Unser, Idol, Street Fighter)** are 5-8 px on one frame: real, negligible.
- **1 row (Hissatsu)** is a global-alignment boundary.
- **1 row (Fuzzical)** is a stale oracle baseline, not a phase effect.

No row is reclassifiable as an ares artefact under the campaign rule. The NTSC model should stay off:
the two real findings (Great Tank cadence, Snake Rattle divergence) are exactly what the gate exists to
catch, and neither is explained by the oracle. The next step is the dot-0 `$2002` decision on Great Tank,
then a re-measure of Snake Rattle and a re-capture of the Fuzzical baseline against the current ares.

Evidence: `/var/home/Lordra/.cache/accuracy-evidence/phase-arbitration-20261206.jsonl` (eight JSONL
records: measured scores, pairwise engine scores, phase-vs-main pixel sets with coordinates, and the
Great Tank cadence/emphasis table).

## Flag-set ordering fix: Great Tank and Snake are fixed, but the phase gains are coupled to the same race (2026-12-06)

The ordering fix (`exp/phase-flagdot`, `d56bd6af`) sets the vblank hold at `(vbs-1, 340)`, copies it to the
flag at `(vbs, 0)` before the dot-0 bus access, asserts NMI at dot 2, mirrors the clear at `(L-2,340)/(L-1,0)`,
and moves the phase-locked pre-render clear to the wrap. It is **gate-green in both modes** (31 ROMs, 555 lib,
workspace, clippy x2, fmt, no-default; DMC test passes) and default-byte-identical.

### Result against main (47 rows measured: 15 phase gains, 24 controls, 8 former drops)

```
fixed       Great Tank x2 90.03 -> 100.000
            Snake Rattle n Roll 99.63 -> 100.000
            Hissatsu Shigoto Nin 99.9997 -> 100.000
            Fuzzical, Al Unser, Idol Hakkenden, Street Fighter 2010 -> 99.9995..99.9999 (1-5 px)
gains       Hana no Star Kaidou, Zoids x2, Indiana Jones (Taito)  99.9999 -> 100
            (4 rows)
lost gains  Dynamite Bowl x2  100 -> 96.45 / 93.91 (back to main)
            BTTF II & III     100 -> 98.77 (back to main)
            Battletoads-DD    100 -> 99.91 (back to main)
controls    24/24 at 100.000
net         +4 gains, -4 drops of 1-5 px, 0 net rows
```

The four remaining drops are 1-5 pixel differences (Al Unser 5 px, Fuzzical/SF2010 2 px, Idol 1 px), not the
severe cadence regression.

### Why

The same dot-0 `$2002` behaviour that lets Great Tank's poll see the flag is what produced the phase model's
Dynamite Bowl/BTTF/Battletoads gains. Making the flag visible at dot 0 fixes the cadence and removes the gains;
leaving it invisible keeps the gains and breaks the cadence. They are two sides of one ordering decision, not
independent bugs.

So neither variant is enableable under "no perfect row may drop": the old NTSC model is +15/-8 with two severe
drops, and this one is net zero with four 1-5 px drops. Closing the phase model here. The only remaining route
is a deeper scheduler model that reproduces both behaviours via the NMI assert's absolute CPU-cycle position —
a stepper redesign, not a dot tweak. The branch stays unmerged and off.
## Whole-cycle origin shift: phase 0 is reachable, but it is the coupling (2026-12-06)

`exp/phase-origin` (`942cf6d1`) adds `UNKO_PPU_ORIGIN_SHIFT` (clamped -2..=0, read only when the NTSC
phase-locked gate is on) and computes the schedule from `floor((cycles + origin) * cpu_divider / ppu_divider)`.
With `-1` the event phase goes from +3 to **0** on every class (SMB and SMB3; `read2002` modal 0), and the
lever is real (cycle counts and frame hashes move).

**Gate: green.** 12/12 `vbl_nmi`, 31-ROM table, 19 sprite (only `spr_overflow_emulator`), MMC3 65/65,
557 lib, workspace, clippy x2, fmt, no-default; default byte-identical.

**Scores (origin 0 -> -1, `--max-shift 8`):**

```
Great Tank (Japan)               100.000 -> 98.830   lost
Snake Rattle n Roll              100.000 -> 99.630   lost
Dynamite Bowl (Japan) (En)(Rev1)  93.911 -> 100.000  gained
Dynamite Bowl (Japan)             96.454 -> 100.000  gained
BTTF II & III                     98.771 -> 100.000  gained
Battletoads-Double Dragon         99.913 ->  99.913  no gain
24 controls                      100.000 -> 100.000  unchanged
```

This is the old phase-model trade exactly: the whole-cycle origin is the **same coupling** as the dot-0 flag
decision. An origin of 0 keeps Great Tank and Snake but loses the Dynamite Bowl/BTTF gains; an origin of -1
does the reverse. There is no single value that reproduces both, and no dot/window/origin tweak can.

**Final closure of the phase model.** Reproducing both behaviours requires decoupling the CPU's interrupt
sampling from the PPU flag-read ordering — a redesigned per-cycle CPU/PPU interleave (ares-style scheduler
with the interrupt poll point modelled explicitly), not another offset. The experiment branches
(`exp/phase-ntsc`, `exp/phase-flagdot`, `exp/phase-origin`) stay unmerged and off. Main remains at ±8, 109
below 100.