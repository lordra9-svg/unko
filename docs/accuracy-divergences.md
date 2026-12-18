# Accuracy divergences — NES

**Frozen on 2026-11-16; reopened on 2026-11-27** with the NMI-edge work
(`b76593d`). New dated entries are being added again. The 2026-11-15
AccuracyCoin snapshot below is the historical snapshot from before the freeze
and is not a current claim; the ledger is kept for the record and for the
deferred hardware-capture work.

This ledger records every known place where `unko-nes` does not
yet match the chosen reference (real hardware, then ares, then the public test
ROM). It is required by the accuracy charter in `docs/accuracy.md`. Add a dated
entry whenever a divergence is found, and remove it only when a test or a
hardware capture proves the behaviour matches.

Current snapshot: **2026-11-15**, AccuracyCoin v3.1.0, isolated battery
**146/146 non-DRAW rows passed** (146/151 total, 0 failed, 5 DRAW skips,
0 unrun).

The five skipped rows are the `DRAW` tests, which need a human-drawn reference
image. "ErrorCode N" below is the ROM's `value >> 2` index; the CLI reports
`value >> 1` as `code`.

## Open failures

None in AccuracyCoin. All non-DRAW rows pass.

### NMI edge and the `$2002` poll race (2026-11-27)

- **VBL/NMI edge moved to the VBL flag dot.** `Ppu::step_dot` now raises
  `nmi_line` on the same dot as `STATUS_VBLANK` at `(241, vblank_set_dot)`.
  The blargg `vbl_nmi` ROMs are the reference here: `vbl_nmi_disable` and
  `vbl_nmi_timing` measure the NMI edge against a `$2002` read and reject a
  line delayed past the flag, so the suite reaches 12/12 only with the edge on
  the flag dot. Regression test: `ppu::tests::vblank_sets_and_clears` (fails
  if the `+2`-dot delay is restored).
- **The previous `+2`-dot delay (`a20b8b9`) was an ares boot-pacing hack.** It
  matched ares' NMI timing so that tight `$2002` polling loops with NMI
  enabled no longer lost the race every frame. Removing it costs ares-scored
  boot pacing on one title but is the hardware-correct choice; accuracy
  outranks matching ares.
- **Ares-index score impact (re-measured 2026-11-27).** `Tokoro-san no Mamoru
  mo Semeru mo (Japan)` 99.9997% → 35.772% (`final_video_pct` 0.0 → 100.0,
  `index_shift` +1 → -3; `-3` is the true optimum, not a search boundary).
  `Dragon Quest III - Soshite Densetsu e... (Japan)` 100.0% → 99.9703%
  (final 100.0%). The other titles the `+2` delay was credited with
  (Cybernoid, Karate Kid, Garry Kitchen's Battletank, Ninja Jajamaru-kun,
  Gegege no Kitarou, Mystery Quest, Ninja Kid) stay at 100.0%; their earlier
  perfect scores came from the CNROM bus-conflict fix in the same commit, not
  from the delay.
- **Phase B (open).** The underlying race — a tight `$2002` poll with NMI
  enabled losing the frame — is not root-caused; the two-dot delay masked it.
  Real hardware raises the flag and NMI on the same dot, which makes the race
  visible in Tokoro's boot pacing. Investigate the CPU/PPU latch interaction
  next; do not restore the delay.

### FDS (2026-11-14)

- **`$4030.D1` DRAM-refresh watchdog IRQ** — **resolved**. Instrumenting the
  IRQ dispatch showed the second captured return address was pushed one NOP
  too early. The refresh counter overflow is detected at the end of a cycle,
  so the 3245 reload takes effect on the **following** cycle; `Fds` now models
  that one-cycle reload latency (`watchdog_reload_pending`) instead of
  reloading and counting in the same cycle. `FDS-4030D1-Addr` now renders
  **`67FF`/`6E25`**, exactly matching the Sharp Twin Famicom capture, and the
  first address is unchanged. Unit test:
  `fds_watchdog_reload_follows_the_refresh_overflow`. Responsible module:
  `cart.rs` (`Fds::clock_watchdog`).
- `FDS-4023-Test` and `FDS-Audio-Registers` are display-only dumps with no
  pass/fail line; their register dumps are captured but have no oracle yet.
- **FDS audio synthesis** — the model and its clock are verified against the
  reference emulator, not just against a replay. Two independent checks on
  2026-11-15:
  1. The reference bus was instrumented to log the CPU cycle of every
     `$4040-$408A`/`$4023` write. The cycles match Unko exactly (for example
     `19469058 $4089 $80`, `19469064 $4040 $00`, `19472910 $4080 $94`).
  2. Both emulators' per-CPU-cycle expansion samples were dumped (reference
     `Mapper::mix_audio`, Unko gain `[0,0,0,0,0,1]`) for 700 frames. After
     allowing for the reference dump starting one cycle later, the streams are
     **bit-identical for all 20,816,602 CPU cycles**, including the frame-653
     note change.
  This required one model fix: the wave/mod prescaler is free-running from
  reset and is **not** gated by the sound-enable bit. With that, the phase is
  `c ≡ 0 (mod 16)` like the reference.
- **FDS post-resampler stream** — **resolved**. The APU-muted, post-resampler
  stream is now byte-identical to the reference for the full 1,200-frame Zelda
  run (879,799 samples, 0 differing values). The residual was one extra
  leading resampler input: the first cycle executed by `run_frame` is one
  cycle ahead of the reference's first sampled cycle. `System` now drops that
  single sample, and the one-shot flag is serialized so save/restore (including
  run-ahead) keeps the phase aligned. The state magic moves to `UNKOST12`.
  fdsirqtests 21/21 and FDS-Mirroring-Test 3/3 remain green, and the whole
  workspace suite passes.

### Holy Mapperel (2026-11-14)

All 42 variants pass with `0000` after the MMC3 `$A001` read-only mode, MMC1
SNROM `$A000.4`, MMC1 CHR-RAM banking, MMC2 mirroring/latch-sync, FME-7
mirroring/`$6000` and TxSROM per-slot nametable fixes. No open Holy Mapperel
items remain.

### NESdev screen-suite status (2026-11-14)

Both previously open public failures now pass:

- `cpu_interrupts_v2/5-branch_delays_irq` — a taken in-page branch now
  samples the IRQ line before its operand fetch and skips the poll on its
  final idle cycle, so the whole delay table and CRC match.
- `dmc_dma_during_read4/dma_4016_read` — the APU register alias is applied
  only to the real DMC sample-fetch address, not to halt/alignment dummy reads;
  the ROM now prints `08 08 07 08 08` and passes.

The remaining default-NTSC failures in the public trees are not open accuracy
divergences:

- The seven PAL APU singles fail only when the ROM runs with NTSC timing and
  all pass with `UNKO_REGION=pal`.
- `mmc3_test_2/6-MMC3_alt`, `mmc3_test/6-MMC6` and
  `mmc3_irq_tests/5.MMC3_rev_A` pass with the alternate MMC3A/NEC revision
  selected (`UNKO_MMC3_ALT=1` or Settings → Advanced).
- `read_joy3/count_errors` is input-dependent (no controller script).

### CPU dummy fetches for RTS/RTI (2026-11-15)

- **`cpu_exec_space/test_cpu_exec_space_ppuio`** — **resolved**. The ROM
  executes an `RTS` fetched from the `$2001` open bus and then checks that the
  instruction read the next opcode byte at `$2002`, which clears the PPU write
  latch; a missing read makes the next `$2006` write the low half of the
  address and returns `$AA` from `$2411` instead of `$55` from `$2400`.
  `RTS` and `RTI` used internal cycles for their early cycles, so no bus
  access reached `$2002`. Both now read PC on cycle 2 and the pre-increment stack
  pointer on cycle 3; `RTS` also reads the pulled address on its last cycle
  before incrementing PC. Cycle counts are unchanged. The ROM now prints
  `PASSED` (previously the "`An RTS opcode should still do a dummy fetch`"
  failure), so the earlier note that blamed a one-byte `AND` fetch was wrong:
  the opcode was `RTS`, fetched from open bus. Unit coverage asserts the exact
  read sequence (`rts_and_rti_read_the_next_opcode_and_the_stack`) and the PPU
  latch side effect (`rts_dummy_fetch_clears_the_ppu_write_latch`).

### MMC3 A12 timing (2026-11-14)

The PPU-A12 filter is now six CPU cycles (18 PPU dots), matching the
documented/ares filter. `mmc3_test_2` passes 6/6; `mmc3_irq_tests` passes
6/6 with the alternate revision selected for revision A. AccuracyCoin and
the library audit are unaffected.

## CNROM submapper 2 and power-on RAM (2026-11-28)

Investigation of the six CNROM titles that score 0.000 on the ares index and of
the two adjacent outliers. No source change was made; this section records the
evidence and the decisions.

- **Power-on work RAM is unspecified; Unko keeps `$00`.** NESdev *CPU power up
  state* states that internal RAM has an unreliable state at power-up and that
  emulators commonly fill it with `$00`, `$FF` or a pattern; there is no single
  hardware truth to match. Unko defaults to `RamClear::Zero`
  (`crates/unko-nes/src/system.rs`); ares fills `$FF`. The consequence is
  visible on **`Minna no Taabou no Nakayoshi Daisakusen (Japan)`**: the game
  scans work RAM for a `$FF` terminator, finds none under the `$00` fill, stays
  in its PPU-stream loop, never enables rendering, and scores **0.000** at 120
  frames. Its **`(Rev 1)`** release scores **100.000**. **Superseded
  (2026-11-28): the power-on default became `RamClear::Random`,** a
  deterministic-per-ROM LCG fill. NESdev documents the power-on state as
  unreliable and recommends a random start state, so Unko no longer commits to
  `$00`; a soft reset leaves work RAM byte-identical. **Superseded again
  (2026-12-01, d057da19): the shipped default is now `RamClear::Fill` (0xFF),
  matching ares; `Random` remains an explicit option.** Re-measured with the
  branch CLI: Terminator 2 USA/Japan/Europe
  75.5-75.9 -> 99.99-100, Minna no Taabou 0.000 -> 100.000, Mickey Mousecapade
  and Fushigi no Kuni 87.2-87.5 -> 100.000, and 20 sampled 100.000 controls
  stayed at 100.000. See `compatibility/accuracy-ares.jsonl` for the rows.

- **Mapper 3 submapper 2 is already correct — no divergence.** Per the NES 2.0
  mapper 003 definition, submapper 1 has no bus conflicts and submapper 2 has
  bus conflicts (the CHR-bank latch receives the write value ANDed with the ROM
  byte visible at the write address). Unko performs that AND in
  `CnRom::prg_write` and ares does the same; all six candidate rows are
  submapper 2, so the 0.000 scores are not a submapper bug. *Known over-broad
  detail:* `CnRom` applies the bus conflict to submapper 0 and 1 as well, which
  is not correct for submapper 1, but it affects none of the measured rows.
  This is a known, unfixed, low-priority item.

- **`Fleet Commander (Japan)` is a capture-length limit, not a divergence.** At
  120 frames both engines are uniform, which is why it is excluded/unmeasured
  under the current metric; at 300 frames Unko renders normal content. It is a
  measurement-window limitation, not a rendering difference.

- **`Dynamite Bowl` — open, not fixed.** It scores **93.17%** / **94.51%** at a
  single global frame shift, but **38 of 90 frames are byte-identical** when
  each frame is allowed its own best shift, with the same pixel set changing
  colour across frames. That signature is a startup/animation-phase difference
  (reset or PPU-startup timing), not a mapper-3 issue. It remains open and
  unrelated to the CNROM submapper-2 result above.

## Expansion-audio parity (2026-11-12)

A per-cycle differential probe (`apudump` with the expansion-channel columns;
oracle `APU_TRACE` `RD` records) compared the summed expansion output against
RustyNES:

| Board | Title / frame | Result |
|---|---|---|
| MMC5 | *Just Breed*, frame 300 | all five APU channels, expansion mix and total match on 29,780/29,780 cycles |
| Namco 163 | *Erika to Satoru no Yume Bouken*, frame 400 | exact on 29,781/29,781 cycles |
| VRC7 | *Lagrange Point*, frame 400 | exact on 29,780/29,780 cycles |
| VRC6 | *Akumajou Densetsu*, frame 400 | APU pulse 1/triangle/noise/DMC exact; pulse 2 differs on ~12% of cycles and the expansion mix by one raw unit |
| Sunsoft 5B | *Gimmick!* frames 20 and 400 | frame 20 exact on every APU channel and the expansion mix; later frames diverge because of the oracle errors listed below |

As a control, **Batman (Japan)** (FME-7 without expansion audio) matches all
five APU channels, the mix and the total at frame 400, so the DMC and mapper
changes do not depend on the 5B.

The probe found and fixed a real mapper bug: **Sunsoft FME-7 (mapper 69)**
command 8 was decoded as a PRG bank instead of the `$6000` window's
RAM-enable/RAM-select/bank bits, nametable arrangement 0/1 was swapped, and
the cycle IRQ ignored the counter-enable bit, used a fictitious reload value
and asserted without the enable bit. After the fix *Gimmick!* boots and its
video matches RustyNES on 118/120 frames; before, it stayed on a blank
backdrop.

The VRC6 sawtooth difference is recorded rather than matched: RustyNES adds
the accumulator on seven steps per 14-step sweep, while the NESdev wiki and
Mesen add on six (even) steps and reset on the 14th. Unko follows the
wiki/Mesen schedule.

### 5B mixer and noise: the oracle is wrong

The same probe exposed three independent RustyNES errors in its Sunsoft 5B
model. Unko follows the AY-3-8910/YM2149 datasheet, the NESdev wiki and the
MiSTer `Sunsoft.sv` HDL, which agree:

1. **Mixer `$07` bit layout.** The register is `--CB Acba`: tone A/B/C in bits
   0/1/2 and noise A/B/C in bits 3/4/5, active low. RustyNES decodes it as
   interleaved tone bits 0/2/4 and noise bits 1/3/5. *Gimmick!* writes `$F8`
   (all three tones on, all noise off); RustyNES therefore enables noise A and
   its expansion output flickers at the noise rate, while Unko's three-tone
   output is steady. The project's earlier code used the correct layout; it
   was only briefly changed while comparing against the oracle and is back on
   the documented mapping.
2. **Noise clock.** A 5B tone toggles every `16 * period` CPU cycles and the
   noise LFSR shifts every `32 * period` cycles. RustyNES shifts the noise LFSR
   every `16 * period`, twice as fast. Unko matches the wiki/HDL/MAME.
3. **Noise LFSR reset.** The AY/YM noise register powers up at 1 (MAME
   `ay8910_reset_ym`, MiSTer HDL `17'h1`). Unko now uses 1 and the hardware
   shift input, bit 0 XOR bit 3 of the 17-bit register.

The envelope shape state machine now also follows the wiki's ten shapes:
`continue=0` holds at the end of its single ramp, `hold` freezes at the reached
level, and `alternate+hold` flips to the opposite end before holding (`$0B`
ends at 31, `$0F` at 0). The only commercial 5B game leaves the envelope off,
so this matters for homebrew work rather than *Gimmick!*.

Unit tests pin the tone half-period, the 32-cycle noise shift, the LFSR reset
value, the `--CB Acba` mixer mapping, the envelope step interval and the
hold/alternate shapes.

### DMC DAC mixing

The DMC's 7-bit counter output always reaches the mixer, "regardless the
channel is enabled or not"; `$4011` also updates it while automatic playback
is off (NESdev APU DMC; Mesen's `AddOutput` path does the same). Unko muted the
DAC when `$4015` bit 4 was clear or the buffer was empty, so *Gimmick!*'s
`$4011 = 2` produced 0 instead of 2. After the fix the whole of frame 20
(pulse 1/2, triangle, noise, DMC, expansion mix and total) matches the oracle
cycle-for-cycle.

## Known residual differences (no test failures)

These do not fail any suite and are documented exceptions under the charter.

- **Frame-origin phase / APU pulse phase.** The frame-complete point can land
  one CPU cycle (three PPU dots) away from the reference capture, alternating
  with frame parity. Video is unaffected (the per-dot PPU phase matches), but
  it moves the audio drain slice and the APU clock phase seen by a register
  write. A per-cycle channel trace shows triangle, noise and DMC outputs
  bit-identical and both pulse channels exactly one CPU cycle out of phase
  once continuous music starts (for example *The Legend of Zelda* from frame
  39: 4-16 transition cycles per frame, mixed-output delta <= 0.05, inaudible
  at 1.79 MHz). Controlled differential probe ROMs - enable, duty, timer and
  length writes, mid-note timer writes, duty resets and `$4017` writes at every
  cycle parity - are bit-identical, as is every frame before the music starts.
  Per-frame drained sample counts differ by at most one sample in 36 of 120
  frames, with the same total (87,304) over the run.

  Earlier sessions ported the reference's master-clock bus and a coupled
  CPU/PPU scheduler; both were measured and regressed video/audio parity, so
  the integer dot scheduler is kept. Closing this difference needs a hardware
  capture of the exact frame wrap, which is not available locally.

- **Gimmick! DMC reload-chain phase (4 cycles).** At the start of a sample
  Unko's second output update lands four CPU cycles before RustyNES's
  (`$4015` enable at frame 23, rate index C: gaps of 731 vs 735 cycles, then
  identical 106-cycle intervals and identical DAC values). RustyNES models the
  TriCNES detail that a load DMA's get completes three cycles before the byte
  timer boundary, so the boundary consumes the buffer and arms a four-cycle
  reload DMA; Unko does not insert that stall. The shift is 2.2 microseconds
  and inaudible, and no test ROM covers it; closing it needs a hardware
  capture or a direct port of the TriCNES DMC state machine, not a guess.
- **Gimmick! CPU wait-loop phase.** The sound driver waits on `$F0` in a
  two-instruction loop and its mapper-IRQ return address alternates between
  the loop head and the branch target. Unko and RustyNES take the interrupt
  after different loop instructions on alternating frames (a one-instruction,
  2-3 cycle phase difference), although the handler entry cycles and frame
  boundaries match. This changes when later APU register writes land relative
  to the frame, so the 5B and DMC traces drift after frame 22 even though the
  per-cycle channel model agrees at frame 20. The FME-7 counter itself follows
  the wiki (decrement per CPU cycle, `$0000 -> $FFFF` assert, write to `$D`
  acknowledges); the remaining difference is the CPU's interrupt-poll position
  inside a taken/not-taken branch, which needs a hardware trace to resolve.

### APU frame write window (2026-11-14)

The M-bit `$4017` reset now suppresses the half-frame step that would collide
with the reset landing, then emits the write's own quarter/half clocks. This
makes `extra/apu/apu_test_1..10` pass without changing AccuracyCoin.

## Recently closed (2026-11-13)

- **PAL APU frame counter.** Added the 2A07 periods
  (`8313/8314/8312/8313/1/1` for 4-step and
  `8313/8314/8312/8314/8312/1` for 5-step). All ten PAL APU tests now pass
  when PAL timing is selected.

## Recently closed (2026-11-12)

- **PPU Read Buffer.** A read from palette RAM returned the palette entry but
  the deferred `$2007` buffer fill then read `$3F00` itself instead of the
  nametable underneath it (`$2F00`), so test 7 saw zero instead of `$5A`.
  The buffer fill now masks palette addresses with `$2FFF`, matching the
  immediate palette-read path. Unit test
  `palette_read_loads_the_buffer_from_the_nametable_underneath`.
- **Palette RAM Quirks.** Passes once its PPU Read Buffer prerequisite passes.

## Multi-oracle note

Raw RGBA hashes are palette-sensitive, so the trace format now carries an
optional fourth field: a palette-independent geometry hash that re-maps each
distinct colour to its first-appearance index before hashing. Two frames with
identical pixels but different RGB palette tables have equal geometry hashes;
`unko diff` reports such a pair as "palette only". This separates "the RGB
tables differ" from "the emulators render different pixels" and makes the
ares/MesenCE captures usable even though their palettes differ from RustyNES
(see `docs/emulator-tooling.md`).

Verified with that hash: *Star Wars* (Namco, mapper 19) and *Juvei Quest*
(Namco, mapper 19) at frame 120 are pixel-identical to **both** ares and
MesenCE (0 of 61,440 pixels differ after canonicalising the palette), while
RustyNES reports a blank or divergent frame. RustyNES is therefore a false
negative for these titles; the oracle hierarchy must prefer ares/MesenCE for
geometry and behaviour whenever the primary oracle's palette or boot model is
suspect. (An earlier entry compared our frame 119 against the reference's
frame 120 and reported four differing colour pairs; that was a frame-index
offset in the comparison, not a rendering difference.)

A 20-frame sweep of the whole 7,073-image library with the geometry hash
(6,727 images comparable, 346 oracle load failures) gives video 84.3%,
palette-independent geometry 85.9%, and 573 images that need a frame shift.
Short 20-frame windows are dominated by boot and fade frames, so the number is
a regression tripwire rather than an accuracy grade. The mappers where
geometry is far above video parity (35: 35.0% -> 95.0%, 69: 41.0% -> 78.8%,
12: 45.0% -> 85.0%, 513: 0.0% -> 90.0%) differ only in output RGB. Sampling
*Batman - Return of the Joker* (mapper 69) shows why: at frame 300 all cores
render a uniform backdrop, ours in NES index `$00` (grey) and ares in black
(`$0F`), because palette RAM is uninitialised on real hardware and each core
picks a different power-on value. That is a display choice, not a rendering
defect, and the geometry hash correctly ignores it.

## Recently closed (2026-11-08)

- **`$2007` Stress Test.** The PPU data state machine now loads the read buffer
  four dots after a `$2007` read, from the per-dot background/sprite fetch byte
  (each VRAM read spans two dots). The `v` increment is deferred while
  rendering is enabled so the fetch pipeline is not disturbed, and applied
  immediately under forced blank so DMA dummy reads still advance `v`. The
  dummy tail fetch at dots 337-340 and the first sprite slot's pre-reset
  nametable read are modelled. The raw `$0500-$0654` array matches the test's
  170-byte answer key exactly, cross-checked against both the RustyNES and
  MesenCE reference arrays.

## Intentional approximations

- **DMC `$4015` enable latch.** A re-enable while a byte is shifting is held
  for three CPU cycles and the eventual transfer uses the shorter
  `[halt][put][get]` form. This is calibrated against AccuracyCoin; the exact
  silicon phase for every alignment is not modelled.
- **PPU mask write delay.** `$2001` writes take effect two PPU dots after the
  bus write (chosen to match the test phase), not a full register-latency
  model.
- **Mapper long tail.** Unlicensed mapper behaviour is best-effort with
  save-state round-trip; see the A4 notes in `docs/roadmap.md`.
- **No `Accuracy::CycleAccurate` badge** is exposed until the A5 gate passes.

## Recently closed

- `DMC DMA + OAM DMA`: the CPU-side completion of a fetch that outlives the
  OAM transfer now includes the trailing idle cycle, matching all 32
  answer-key bytes.

- `DMA Landing on Write`: the four-cycle load-DMA halt now also applies
  mid-byte, except inside the timer-rollover implicit-abort window.

- `NMI Overlap BRK` / `NMI Overlap IRQ`: an NMI detected before the status
  push now hijacks the vector (`$FFFA`) while keeping the BRK/IRQ `B` flag in
  the pushed status, and a simultaneous IRQ latch is dropped when the NMI is
  taken. Both answer keys match byte for byte.

- `DMA + $2002 Read`: an idle shift register now gives the load DMA the
  second-following-APU-cycle halt (four cycles after a get-cycle write), so its
  dummy reads hit the `$2002` data-read cycle.

- `Explicit DMA Abort`: the `$4015` stop delay is now 2–3 cycles and a fetch
  that has not halted yet is dropped, giving the ROM's 3-cycle and 1-cycle
  abort durations.
- `DMC DMA + OAM DMA` interleave (partial): halt/dummy cycles overlap the OAM
  transfer, the DMC get takes priority, and an OAM alignment cycle is added.

- `SH*` (`$93`, `$9F`, `$9B`, `$9C`, `$9E`): the `H+1` AND term is dropped when
  a DMA drives the bus on the cycle before the store.
- `Delta Modulation Channel` and `Implicit DMA Abort`: request-level enable
  latch and held-fetch handling.
- `Stale Sprite Shift Regs`: per-slot sprite latch moved to the middle of its
  fetch window, and dot 339 arms only occupied sprite slots.
- `Sprites On Scanline 0`: the pre-render sprite fetch treats the first
  non-empty stale secondary-OAM slot as sprite zero, so a Y=0 sprite is drawn
  from tile row 5 on line 0 when rendering is enabled after dot 66.
- `APU Register Activation`, `$2004 Stress`, `Implied Dummy Reads`,
  `Arbitrary Sprite zero`, `$2002 Flag Timing`, `Controller Strobing`.

## Tokoro-san no Mamoru mo Semeru mo — the hardware `$2002` race (2026-11-28)

`Tokoro-san no Mamoru mo Semeru mo (Japan)` measures **38.327% steady** with
**100.000 final** (`index_shift -3`, 6 skipped frames). Instrumenting per-frame
NMI takes and `$2002` reads at dot resolution over 120 frames produced only
**106 NMIs** — 14 frames without one in a periodic pattern (16, 18, 31, 33, 46,
48, 61, 63, …) and 5 suppression events.

- `RD2002 f=15 sl=241 dot=1 set=1 st=00` — a read on the dot the VBL flag
  becomes set returns 0 and suppresses the NMI for that frame.
- `RD2002 f=17 sl=241 dot=3 set=1 st=80` — a read one dot later returns 1 and
  does not suppress it.
- That is the documented `$2002` race; unko implements it and the
  `vbl_nmi_suppression` ROM passes (12/12 `vbl_nmi` with the ROMs present).
- **Status: deliberate hardware-correct divergence.** Matching ares would
  require removing hardware behaviour, so per the campaign's stop condition no
  change was made. The earlier ares-pacing `+2`-dot delay (`a20b8b9`) was
  removed because accuracy outranks matching ares.

## Digital Devil Story - Megami Tensei II — `$030D` sleep gate (2026-11-28)

**Status: open.** The cause is now identified — see the 2026-11-29 entry below — but the change that
fixes it was measured and **reverted** because it breaks more titles than it fixes.

`Digital Devil Story - Megami Tensei II (Japan)` measures **45.36%** (both
rows). The title screen is gated by a **128-tick sleep**, `$030D = 0x80`,
stored at `$E50B` and entered from `$DC31`; unko enters it, while ares **never
writes `$030D`** and draws at **frame 12**.

- unko takes exactly one NMI per frame from frame 12 and decrements `$030D`
  once per frame (`0x80` at f13 → `0x0B` at f130), so the RLE loader lands
  around frame 141, outside the scored window. Forcing `$030D → 0` makes unko
  run `$DC31`, so the script and mapper path work.
- ares' gated per-frame dump shows `$030D` going `FF` → `00` at the frame-5 RAM
  clear and staying `00`; it never enters the sleep. The "ares ticks the script
  ~10× faster" and dropped-NMI explanations are both refuted.
- `$03D7` is a **32-byte nametable row buffer**, not a flag: `$E2D8` fills it
  and `$FA00` flushes it to `$2007`. The earlier "$03D7 differs" attribution
  was a trace-pairing artefact.
- ares' env-gated PC trace over 60 frames (473,043 instructions) **never
  executes `$DC2x`/`$DC3x` or `$E50B`**, while unko reaches `$DC27` at cycle
  330,311 and calls `$E50B` from `$DC2E`.
- The divergence point is `$E04D`: the instruction is **`6C 69 00` =
  `JMP ($0069)`**, an indirect jump through zero page. Both engines execute
  `$E04D` twice, but unko's `$0069/$006A` points at `$DC27` while ares' does
  not — so the split is the value of that pointer, not the script code.
- A `RamClear::Fill` probe left the score unchanged (45.360), so the pointer
  difference is not the power-on RAM fill.
- Next step: dump `$0069/$006A` at `$E04D` in both engines.
- **Status: open.** Why unko dispatches the `$DC27`/`$DC31` command and ares
  skips it is a boot-branch difference before `$DC2B`; the cause is unknown.

### 2026-11-29 — PRG-RAM power-on fill: cause found, change measured, reverted

The `$030D` sleep is a cartridge work-RAM power-on fill dependency. Frame-aligned PC traces from
reset are identical through frame 2 and split at frame 5, instruction 5164, inside `$F97E`:

```text
F988  B1 79   LDA ($79),Y     ; $79/$7A = $7FC0, scans $7FFF downward
F98A  C9 FF   CMP #$FF
F98C  D0 05   BNE -> $F993    ; non-$FF -> "corrupt save" wipe path
```

unko seeded work RAM `0x00`, so the scan found a non-`$FF` byte, took the wipe path, wrote `$FF` over
`$7FC0-$7FFF`, reached `$0069 = $DC27` -> `$E50B`, and slept 128 ticks; the screen stays blank until
about frame 144. ares fills allocated work RAM `0xFF` (`Interface::load` ->
`memory.allocate(fp->size(), 0xff)`), so the scan falls through.

A uniform `PRG_RAM_POWER_ON = 0xFF` fill was implemented, measured at **45.3596 -> 100.0000** on both
DDS II rows, merged (`d1dc4082`), and then swept across every title that touches `$6000-$7FFF`
(all 2,889 campaign titles screened; 2,292 never address the window; every other title measured in
full, and each changed row re-run on the pre-change binary `e3eabe1c` to separate fill effects from
ledger drift).

It fixed five rows — DDS II x2, Battle Stadium 90.2915 -> 100, Bikkuriman 83.0925 -> 100, Ultima
96.0938 -> 100, Just Breed 99.9336 -> 99.9956 — and broke ten:

| title | `0x00` | `0xFF` |
|---|---:|---:|
| Dragon Ball Z II - Gekishin Freeza!! (Japan / Rev 1) | 100.0000 | 0.1447 |
| Dragon Ball Z - Kyoushuu! Saiya Jin (Japan) | 98.6024 | 0.0000 |
| Dragon Ball Z - Kyoushuu! Saiya Jin (Japan) (Rev 1) | 99.7101 | 0.0000 |
| Dragon Ball Z Gaiden - Saiya Jin Zetsumetsu Keikaku (Japan) | 100.0000 | 84.5115 |
| Mega Man 2 (USA) (Virtual Console) | 99.795 | 99.4876 |
| Mega Man 2 (World) (Mega Man Legacy Collection) | 99.942 | 99.7667 |
| Mega Man 2 (Europe) (Virtual Console) | 99.940 | 99.8208 |
| Rockman 2 (Japan) (Capcom Town) | 100.0000 | 99.9897 |
| Rockman 2 - Dr. Wily no Nazo (Japan) | 100.0000 | 99.9959 |
| Battle Formula (Japan)/(En), Super Spy Hunter (Europe)/(USA) | 99.51 / 99.47 | 99.51 / 99.46 |

Net: five rows leave below-100, ten enter it. **The change was reverted**; the reverted build is
byte-identical to the pre-change binary (`e3eabe1c`).

**Why one fill cannot serve both sets.** unko fabricates at least 8 KiB of work RAM for every
cartridge (`header.prg_ram_size.max(0x2000)`), while ares models some boards with no RAM at all
(`ares/fc/cartridge/board/bandai-fcg.cpp` declares no `programRAM`, so mapper 16 reads return open
bus). unko's `0x00` fill happened to match that open bus, which is why the Dragon Ball Z titles scored
100. The iNES header is no guide: Dragon Ball Z II declares 640 KiB of PRG RAM, Battle Stadium
declares zero, and both are wrong.

**Correct follow-up (not attempted):** expose work RAM only for boards that actually have it and open
bus otherwise, after which a `0xFF` fill could stand for boards with real RAM. That is a mapper-level
change.

Linked correction: the earlier classification of Battle Stadium and Bikkuriman as *transition phase*
is **withdrawn** — both are work-RAM-init dependencies, proven by this measurement. Dynamite Bowl
remains genuine phase (mapper 3, never addresses the window).

## Dynamite Bowl — ~4-frame screen-transition phase (2026-11-28)

`Dynamite Bowl (Japan)` ×4 measures **93.2–94.5%** (recorded 93.17 / 94.51).

- Nametables are byte-identical (0 of 1,024 bytes differ at frame 61) and tile
  `$75`'s CHR pattern bytes are identical.
- The per-frame top-content-row trace shows the engines agreeing on every
  sampled frame except the transition: unko switches screens at frame 64, ares
  at ~68.
- **Status: ~4-frame screen-transition phase**, not a mapper, CHR or nametable
  defect. It is the same class as the Zelda PAL and Terminator 2 phase rows, so
  no source change was made.

## Terminator 2 — dot-257 open-bus nametable quirk, accepted divergence (2026-11-28)

`Terminator 2 - Judgment Day (USA)` **99.9931** and `(Japan)` **99.9913**:
382 differing pixels over 6 frames, **one scanline per frame** (rows 74, 81,
93, 98, 99, 110), full width.

- The split is driven by a mid-frame `$2000` write, `0x89` → `0x88`, which
  differs only in nametable X. The MMC3 IRQ fires on the same scanline in both
  engines (`ly=108`), so the IRQ is not early or late.
- ares carries the known dot-257 quirk
  `if (io.lx==257 && rendering()) var.nametableX = cpu.io.openBus.bit(0)`;
  unko has no open-bus handling in `ppu.rs`, so the quirk is not implemented.
- Implementing the quirk measured **worse**: 99.9931 → **99.9772** (USA) and
  99.9913 → **99.8924** (Japan), with the SMB3, Kirby and Battletoads controls
  unchanged. It was reverted and nothing was committed.
- Three mechanisms were tried and each measured **worse** than shipped: the bus
  value override with the measured-correct `openBus=0x20` (**99.9772** USA /
  **99.8924** Japan), and the write-vs-copy ordering variant (identical
  numbers).
- Shipped values remain **99.9931** / **99.9913**: 382 pixels over 6 frames,
  one scanline each, **0.007%** of the scored area.
- Both engines report `data=0x89 openBus=0x20` at the dot-257 `$2000` write, so
  the bus byte is not the mechanism; ares' `var.nametableX` evidently is not the
  same latch as unko's `t` bit 10.
- **Status: accepted divergence.** Re-open only with a cycle-accurate PPU
  differential harness, not hypothesis-driven edits.

## Titles depending on undefined power-on RAM (2026-11-28)

Several titles depend on power-on RAM bytes that hardware leaves undefined.
NESdev *CPU power up state* says internal RAM is unreliable at power-on; unko
models this deliberately instead of reproducing ares' convention.

- Under the retired fixed `$00` default unko withheld `$FF` while ares fills
  `$FF`. `Minna no Taabou no Nakayoshi Daisakusen (Japan)` scans work RAM for a
  `$FF` terminator, finds none, and scores **0.000** (its `(Rev 1)` release
  scores **100.000**).
- `Super Pitfall (USA/Japan)` **41.5%** was CHR-RAM power-on fill under the
  retired 2026-11-28 `0x00` default (ares reads `0xFF`); a controlled
  `0x00 → 0xFF` experiment reached 99.955/100.000, and the shipped default
  now seeds CHR-RAM `0xFF` (commit e5380e38).
- `Mickey Mousecapade (USA)` and `Mickey Mouse - Fushigi no Kuni no Daibouken`
  **87.2–87.5%**, plus `Terminator 2` **75.5–75.9%**, were the same
  nonzero-RAM dependency class.
- At the time of this 2026-11-28 section the default was `RamClear::Random`,
  a deterministic-per-ROM LCG fill (explicitly not ares' `$FF`); since
  d057da19 (2026-12-01) the shipped default is `RamClear::Fill` (0xFF),
  matching ares. A soft reset leaves work RAM byte-identical; the current
  shipped CHR-RAM fill is `0xFF` (commit e5380e38), not the retired `0x00`
  of this 2026-11-28 section.
- **Status: not an emulator defect.** These games rely on undefined behaviour,
  so matching ares would bake an oracle convention into truth. The post-`Random`
  measurements (Minna 100.000, Mickey 100.000, T2 99.99–100, Super Pitfall
  41.5) are recorded in the CNROM section above, not claimed as a fix here.

## `01.len_ctr` — CHR-RAM fill, not a renderer bug (2026-12-08)

The blargg APU length-counter test `01.len_ctr.nes` is the test-ROM instance of
the same undefined-power-on class, surfaced by the AccuNES oracle. Its screen
is a `$01` status built from tiles 36/48/49 plus tile 0 filling every other
background cell; the ROM never writes CHR `$0000-$01FF` (the lowest CHR
address it stores to is `$0200`), so **tile 0 is whatever power-on fill the
emulator chose**.
Unko and ares seed CHR RAM `$FF`, so tile 0 is colour 3 and the screen is
white; AccuNES and MesenCE seed `$00`, so tile 0 is blank, falls through to
the `$3F00` backdrop (colour 15) and the `$01` is the intended white-on-black.
Palette RAM is identical in all four (`$3F00-$3F03` = `[15,48,48,48]`) and the
written tiles are byte-identical, so the split is the fill byte alone. The
shipped CHR-RAM fill is `$FF` (2026-12-01 fix above, which took Super Pitfall
41.49 -> 99.96); do not lower it for this ROM. Four-way evidence and the
AccuNES/MesenCE oracle caveat are in `docs/emulator-tooling.md`. No source
change.

## Castelian (Europe) and the Zelda PAL rows — oracle under suspicion (2026-11-28)

`Castelian (Europe)` measures **79.63%** and the three `Legend of Zelda, The
(Europe)` rows **97.44%** (Zelda PAL 92.031 → 97.444 after the PAL-mask
warm-up fix; the rest is a real PAL content difference).

- `Castelian (USA)` is 100.000 on the same code path and the screen is stable in
  both engines from frame 9, and no integer shift aligns the castle region.
- ares' Europe capture shows garbled font/alphabet tiles where unko shows
  coherent art; ares-Europe is only **75.5%** similar to ares-USA while
  unko-Europe is **97.5%** similar to unko-USA.
- unko PAL output is near-identical to unko NTSC (only animated waterfall
  sprites differ), while ares PAL differs from ares NTSC across the background.
- **Status: unverified — oracle under suspicion.** The PAL oracle cannot
  currently be validated, so the campaign's instruction is to treat it as
  suspect before chasing these rows.

## How to add an entry

1. Record the suite, test name, ROM version, emulator build/commit, and date.
2. Record the observed value and the expected value (answer key or capture).
3. State the likely responsible module and any experiment already tried.
4. Link the fixing commit when the entry is removed.

## Overlord (USA) (Beta) and power-on work RAM (2026-12-15)

The row previously carried the generic oracle error "ares capture is a uniform
blank frame (board unsupported by the oracle)". Re-measured on 2026-12-15:
the blank is power-on work-RAM policy, not the board or mapper. The unko build
for the 2026-12-15 measurements was commit `32cace4b` (branch base;
`git diff 32cace4b..46e7ce6d -- crates/` is empty). The prototype
restores an MMC1 PRG bank from uninitialised zero-page byte $69; with the
shipped RamClear::Fill (0xFF) the serial writer's first write resets MMC1 and
commits bank $1F, then the CPU halts on KIL at $8161. With RamClear::Zero or
RamClear::Random that does not happen, and unko matches Nestopia, Mesen and
FCEUX at 100.000% video over frames 30..119 (90/90 frames; shifts -1/0/+1 are
boot-frame offsets). A fresh ares capture also blanks under its 0xFF fill, so
the row stays unscored in the ares index. Full evidence is in
docs/plans/nes-below-100-triage.md. Status: not an emulator defect; the
default Fill policy (d057da19) is unchanged.

### Racket Attack (Europe): pose residual is power-on work RAM (2026-12-15)

The 2026-12-07 entry treated the title-screen serving/crouched pose split as a
boot-phase question shared by unko and ares. That premise is corrected: under
RamClear::Zero the pose changes and unko matches Nestopia, Mesen and FCEUX at
100.000% video over frames 30..119 (90/90 frames); under the shipped
RamClear::Fill (0xFF) it shows the serving pose and matches ares. The earlier
zero-WRAM refutation was a probe artefact. The unko build for the 2026-12-15
measurements was commit `32cace4b` (branch base;
`git diff 32cace4b..46e7ce6d -- crates/` is empty). OAM, CHR, active nametables
(vertical mirroring) and ctrl/mask/scroll are identical at frame 35; the visual
difference is game logic seeded from uninitialised work RAM from frame 2
onward. Not an emulator defect; the row stays unresolved under the ares index
because power-on RAM is undefined and the two oracle groups disagree. Evidence
in docs/plans/nes-below-100-triage.md.

### Konami Q-Ta (mapper 547): CHR banking fixed, residual is power-on WRAM (2026-12-17)

The four Konami Q-Ta rows (Idemitsu - Space College and the three NHK Gakuen
releases) previously carried the generic oracle error because ares renders a
uniform blank frame (board unsupported by the oracle). FCEUX 2.8.1 applies
mapper #547 as `KONAMI QTAi Board` with a valid capture
(`unmatched_pixels=0`). Commit `a1befe3d` fixes QTRAM shadow nametable writes,
keeps the separate 8 KiB CHR-RAM apart from the 128 KiB Kanji CHR-ROM, uses
the latched QTRAM byte for background CHR banks and `$D500`/A12 for sprite
CHR-RAM, corrects the 16 KiB PRG-RAM sizing, WRAM bank bits, the 0x24-entry
glyph page table, and QTRAM reconnect on save-state load. After the fix,
Idemitsu matches FCEUX at 99.2820% pixel agreement over frames 30..119 with
the shipped 0xFF PRG-RAM fill (NHK Sansu 5 Nen (Jou): 99.2871%); the steady
frame 60/119 residual is 448 pixels. A temporary zero-fill experiment
(reverted) matches FCEUX at 100% on frames 30..119 (90/90 exact frames,
99.993% pixel agreement), proving the residual is undefined power-on WRAM
left by the game's `$A666` `$6010` bank check falling into the `$A63E` text
table branch under 0xFF instead of FCEUX's zero-fill `$A64A` branch. Not an
emulator defect; the default Fill policy (0xFF, matching ares) is unchanged.
The rows remain unscored in the ares index, and evidence is in
docs/plans/nes-below-100-triage.md.
