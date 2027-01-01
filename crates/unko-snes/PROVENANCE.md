# Provenance — unko-snes

This crate is MIT. Every module records the public sources and reference
material used to implement it. No GPL emulator source is translated or copied.

## `src/rom.rs`

- SNES cartridge header layout, map-mode values, ROM/SRAM size codes and the
  LoROM/HiROM/ExLoROM/ExHiROM address layouts: public SNES hardware
  documentation and the ISC-licensed ares `ares/sfc/cartridge` and
  `ares/sfc/memory` sources.
- [SNESdev Wiki — Memory map](https://snes.nesdev.org/wiki/Memory_map) and
  [ROM header](https://snes.nesdev.org/wiki/ROM_header).
- [Super Famicom Development Wiki — Non-Power-of-Two ROM
  Size](https://wiki.superfamicom.org/non-power-of-two-rom-size): the
  checksum mirroring rule (repeatedly double the final lowest-set-bit chunk).
- [Super Famicom Development Wiki — Memory
  Mapping](https://wiki.superfamicom.org/memory-mapping).
- ares board manifests (`ares/System/Super Famicom/boards.bml`) were used to
  confirm the LoROM and HiROM bank ranges.
- ares `boards.bml` `BSC-1A5M-02` / `BSC-1A7M-(01,10)` and the database entries
  for Derby Stallion '96 and Sound Novel Tsukuuru (3 MiB, `B1Z` extended
  header) document the four 1 MiB ROM windows, the `$70-$7D,$F0-$FF` save-RAM
  window and the unattached BSMemory slot window.
- Header-detection scoring is an original heuristic informed by the public
  behaviour of ares and bsnes: checksum/complement consistency, reset-vector
  range, map-mode match and title plausibility.
- The startup-opcode plausibility weight added to that scoring follows the
  public layout heuristic in the ISC-licensed ares
  `mia/medium/super-famicom.cpp` (`SuperFamicom::scoreHeader`): the reset
  vector must point into ROM and the first executed opcode weights the layout
  choice. No ares code was copied; the opcode classes are the common 65C816
  boot instructions (sei/clc/sec/jmp/jml and rep/sep/load/jsr/jsl).
- RustySNES (<https://github.com/doublegate/RustySNES>, Apache-2.0) is an
  oracle only. No RustySNES code, tables or comments have been copied.

## `src/cpu.rs`

- WDC 65C816 data sheet and the SNESdev Wiki
  [65C816](https://snes.nesdev.org/wiki/65C816) and
  [CPU vectors](https://snes.nesdev.org/wiki/CPU_vectors) pages.
- [Super Famicom Development Wiki — 65816
  Reference](https://wiki.superfamicom.org/65816-reference), including the
  emulation/native-mode rules, addressing modes and cycle behaviour.
- The ISC-licensed ares `ares/component/processor/wdc65816` implementation was
  used to confirm per-addressing-mode bus-cycle order, decimal arithmetic and
  interrupt/return stack sequences.
- The MIT `w65c816` crate is a **cross-check oracle only** in
  `tests/cpu_oracle.rs`. It is not linked into the core and no code or tables
  were copied from it. Two known 0.1.17 divergences are excluded from the
  oracle comparison: emulation-mode RTI always pulls a program-bank byte, and
  decimal SBC underflow differs from ares; the ares-derived unit tests cover
  those cases.
- [awesome-snesdev](https://github.com/Scottcjn/awesome-snesdev) was used as an
  index to the public documentation above.

## `src/spc700.rs`

- Sony SPC700 / S-SMP public documentation, the SNESdev Wiki
  [S-SMP](https://snes.nesdev.org/wiki/S-SMP) and
  [SPC-700 instruction set](https://snes.nesdev.org/wiki/SPC-700_instruction_set)
  pages.
- [Super Famicom Development Wiki — SPC700
  Reference](https://wiki.superfamicom.org/spc700-reference).
- The ISC-licensed ares `ares/component/processor/spc700` implementation was
  used to confirm per-addressing-mode bus-cycle order and instruction quirks.
- The MIT `spc700` crate is a **cross-check oracle only** in
  `tests/spc700_oracle.rs`; no code or tables were copied. Its `$6A`
  (`AND1 C,/membit`) behaviour is known to differ from ares and is excluded
  from the sweep.
- The per-opcode access counts in `tests/spc700_cycles.rs` were **measured**
  from the local RustySNES build (`debug_execute_one`), which is an
  ares-derived cycle-accurate dispatch; they are data, not copied code.
- ares `ares/sfc/system/system.hpp` fixes the APU clock at
  `32040 * 768 = 24,606,720 Hz`, so the S-SMP runs at 2,050,560 Hz. `unko-snes`
  accounts S-SMP time in access units at that rate.
- ares `ares/sfc/cpu/memory.cpp` (`CPU::read`/`CPU::write`) gives the
  per-access ordering used by the system bus: `wait - 4` clocks before a read
  sample, the whole wait before a write, then four clocks after a read.
- ares `ares/sfc/smp/timing.cpp` (`SMP::wait`, `stepTimers`) and
  `ares/sfc/smp/io.cpp` document the `$F0` divider tables
  (`cycleWaitStates` 2/4/10/20, `timerWaitStates` 2/4/8/16), the `$F4-$F7`
  split read, the `$F1` enable-edge timer resets and the `$FD-$FF`
  read-and-clear behaviour. `unko-snes` transcribes those rules; no ares code
  is linked.

## `src/io.rs`

- SNESdev Wiki [Controllers](https://snes.nesdev.org/wiki/Controllers) and
  [Memory-mapped I/O](https://snes.nesdev.org/wiki/CPU_registers).
- ISC-licensed ares `ares/sfc/cpu/io.cpp`, `timing.cpp` (`joypadEdge`) and
  `controller/gamepad/gamepad.cpp` for the serial button order, auto-poll
  packing and multiply/divide counters.
- ISC-licensed ares `ares/sfc/controller/controller.cpp` and `port.cpp` for
  the per-port device latch/data contract and the port 1/2 iobit bits in
  `$4201`.
- ISC-licensed ares `ares/sfc/controller/super-multitap/super-multitap.cpp`
  for the four internal pad pair mapping, iobit-selected pair and `0b10`
  detection signature.
- ISC-licensed ares `ares/sfc/controller/mouse/mouse.cpp` for the 32-bit
  report layout, latch-edge reload, sensitivity cycling, sign-magnitude
  direction/magnitude fields and 1x/1.5x/2x scaling with 7-bit clamp.
- ISC-licensed ares `ares/sfc/controller/super-scope/super-scope.cpp` for the
  eight report bits and edge rules (turbo toggle, edge/level trigger, level
  cursor, edge pause), offscreen test and raster-crossing target formula
  `cy * 1364 + (cx + 24) * 4`. The `system.rs` peripheral slice polls the
  beam and latches PPU counters through the WRIO bit-7 falling-edge path.
- The device protocols were reimplemented in Rust from the observed register
  contract; no ares code is linked or copied.
- The joypad bit layout is re-exported as `io::button` so hosts never guess it.

## `src/dsp.rs`

- SNESdev Wiki [S-DSP registers](https://snes.nesdev.org/wiki/S-DSP_registers),
  [DSP envelopes](https://snes.nesdev.org/wiki/DSP_envelopes) and
  [BRR samples](https://snes.nesdev.org/wiki/BRR_samples).
- [Super Famicom Development Wiki — S-DSP](https://wiki.superfamicom.org/).
- The ISC-licensed ares `ares/sfc/dsp` implementation was used to confirm the
  voice scheduling, Gaussian table, BRR filters, envelope rates, noise LFSR
  and echo pipeline. The Gaussian table is an integer transcription of the
  ares formula and is embedded as a constant.
- No external DSP crate is linked. RustySNES remains an oracle/reference only.

## `src/cpu.rs` timing and `src/system.rs` wait states

- SNESdev Wiki [Memory mapping](https://snes.nesdev.org/wiki/Memory_map) and
  the [Cycles](https://snes.nesdev.org/wiki/Cycles) page.
- ISC-licensed ares `ares/sfc/cpu/memory.cpp` (`CPU::wait`), `timing.cpp`
  (`CPU::step`) and `io.cpp` (`$420D` MEMSEL) for the exact per-region master
  clock counts and the fast-ROM latch.
- `unko-snes` counts NTSC master clocks directly; the ISC ares table is
  transcribed, not copied.

## `src/ppu.rs`

- SNESdev Wiki PPU pages: [Backgrounds](https://snes.nesdev.org/wiki/Backgrounds),
  [Tiles](https://snes.nesdev.org/wiki/Tiles),
  [Tilemaps](https://snes.nesdev.org/wiki/Tilemaps),
  [Sprites](https://snes.nesdev.org/wiki/Sprites) and
  [Palettes](https://snes.nesdev.org/wiki/Palettes).
- [Super Famicom Development Wiki — PPU](https://wiki.superfamicom.org/) and
  the SNES Development Manual drawings for the register map.
- The ISC-licensed ares `ares/sfc/ppu` source was used to confirm the register
  map, OAM/VRAM/CGRAM layouts, tiledata bitplane order, sprite size tables,
  Mode 7 affine maths and vblank/NMI timing.
- The renderer is line-based rather than a direct cycle-scheduler port; the
  remaining timing gaps are recorded in `docs/snes-accuracy-divergences.md`.
- Colour math, the priority tables and the sprite object-grid addressing follow
  `ares/sfc/ppu/dac.cpp`, `ppu.cpp` (`updateVideoMode`) and `object.cpp`.
- The oracle comparisons use ares `--dump-frame` and RustySNES' VRAM/CGRAM/OAM
  accessors as black-box outputs; no RustySNES code is imported.

## `src/dma.rs`

- SNESdev Wiki [DMA registers](https://snes.nesdev.org/wiki/DMA_registers) and
  [DMA examples](https://snes.nesdev.org/wiki/DMA_examples).
- ISC-licensed ares `ares/sfc/cpu/dma.cpp` for the transfer-mode address
  stepping, A/B-bus validity rules and channel register layout.
- HDMA table scheduling and the per-line steal model follow
  `ares/sfc/cpu/dma.cpp` (`hdmaRun`, `hdmaReload`, `CPU::dmaEdge`); the
  per-title SMW phase calibration is extracted timing data recorded in
  `src/hdma_calibration.rs` and documented in
  `docs/snes-accuracy-divergences.md`.

## `src/apu.rs`

- SNESdev Wiki [S-SMP](https://snes.nesdev.org/wiki/S-SMP) and
  [S-DSP registers](https://snes.nesdev.org/wiki/S-DSP_registers).
- [Super Famicom Development Wiki — Memory
  Mapping](https://wiki.superfamicom.org/memory-mapping) and the SPC700
  reference.
- ISC-licensed ares `ares/sfc/smp/io.cpp` and `memory.cpp` for the APU address
  map, IPL window, control bits and port direction.
- The 64-byte IPL ROM is **not** bundled. Users supply `ipl.rom`; local tests
  use the ares copy only as a runtime asset.

## `src/system.rs`

- [SNESdev Wiki — Memory map](https://snes.nesdev.org/wiki/Memory_map) for the
  WRAM mirrors, S-CPU I/O regions and cartridge windows.
- [Super Famicom Development Wiki — Memory
  Mapping](https://wiki.superfamicom.org/memory-mapping) for the LoROM/HiROM
  bank windows.
- ISC-licensed ares `ares/sfc/cpu/memory.cpp` for the banked WRAM and I/O
  ranges.

## `src/obc1.rs`

- ISC-licensed ares `ares/sfc/coprocessor/obc1` for the 8 KiB RAM window,
  `$1FF0-$1FF7` register indirection, base-pointer/object-index latches and
  power-on behaviour.
- ares `ares/System/Super Famicom/boards.bml` (`OBC1-LOROM-RAM`) for the
  `$00-$3F/$80-$BF:$6000-$7FFF` and `$70-$71/$F0-$F1` mappings.
- The implementation is written from the observed register contract; no ares
  code is copied.

## `src/competition.rs`

- ISC-licensed ares `ares/sfc/coprocessor/competition` (`competition.cpp`,
  `competition.hpp`) for the high-level uPD78214 model: power-on status/select
  state, `$C0:0000` status and `$E0:0000` select ports, the 1 Hz timer and
  time-over/score flags, and the `mcuRead` ROM-bank selection and mirroring.
- ares `ares/System/Super Famicom/boards.bml` (`EVENT-CC92`) for the
  `$70-$7D,$F0-$FF` save-RAM mapping, `$C0/$E0:0000` MCU port bytes, and the
  `$00-$1F,$80-$9F:8000-$FFFF` ROM window.
- ares `mia/Database/Super Famicom.bml` (`Campus Challenge '92`, board
  `EVENT-CC92`) for the 14 Mbit image split (256 KiB Program plus three 512 KiB
  level ROMs) and the 8 KiB volatile save RAM size.
- ISC-licensed ares `ares/sfc/coprocessor/competition` (`competition.cpp`,
  `competition.hpp`) for the `EVENT-PF94` (PowerFest '94) additions: the
  `$10/$20:6000` status/select ports, the `select` mapping to Level-1/2/3
  (`$09`/`$0C`/`$0A`), the Program override on addresses with bits 21 and 15
  set, the `$C0-$FF` 64 KiB window, the Level-2 linear versus Level-1/3
  32 KiB-bank folding, and the `bus.mirror` per-ROM folding.
- ares `ares/System/Super Famicom/boards.bml` (`EVENT-PF94`) for the
  `$30-$3F,$B0-$BF:6000-$7FFF` save-RAM window, `$10/$20:6000` port bytes and
  the `$00-$3F,$80-$BF:8000-$FFFF` plus `$C0-$FF:0000-$FFFF` ROM windows.
- ares `mia/Database/Super Famicom.bml` (`PowerFest '94 (10k pts)` and
  `PowerFest '94 (1m pts)`, board `EVENT-PF94`) for the 18 Mbit image split
  (256 KiB Program + 512 KiB Level-1 + 512 KiB Level-2 + 1 MiB Level-3) and
  the 8 KiB volatile save RAM size.
- The implementation is original Rust written from the observed register and
  board contract; no ares code is linked or copied. The board's uPD7725 DSP
  window is not modelled (the images do not declare an S-CPU DSP chip and the
  measured boot/game sequence does not access it).

## `src/msu1.rs`

- ISC-licensed ares `ares/sfc/coprocessor/msu1` for the `$2000-$2007`
  register map, status/signature bytes, data seek/read, track header parsing,
  44.1 kHz volume-scaled playback and repeat/resume behaviour.
- ares `ares/sfc/cartridge/load.cpp` for the `msu1.data.rom`-presence board
  selection and the `00-3f,80-bf:2000-2007` window.
- The host-attached media API is original to this crate; no ares code is
  copied.

## `src/sharprtc.rs`

- ISC-licensed ares `ares/sfc/coprocessor/sharprtc` (`sharprtc.cpp`,
  `memory.cpp`, `time.cpp`) for the `$2800-$2801` nibble protocol, the 13-nibble
  BCD record, the calendar tick rules and the Sharp-epoch weekday algorithm.
- ares `ares/System/Super Famicom/boards.bml` (`EXHIROM-RAM-SHARPRTC`) for the
  board type and window.
- The host-settable time base and the `civil_from_days` conversion are original
  to this crate; no ares code is copied.

## `src/sufamiturbo.rs`

- ISC-licensed ares `ares/sfc/slot/sufamiturbo` and the `ST-LOROM` entry in
  `ares/System/Super Famicom/boards.bml` for the `BANDAI SFC-ADX` signature,
  the two ROM/RAM windows, the 32 KiB slot-A fold and the power-of-two wrap.
- The host-attached slot API and the save-state split (ROMs re-attached, RAM
  serialized) are original to this crate.

## `src/st018.rs`

- The ST018 register handshake and ARM address map follow the observed
  contract in the module header; MesenCE was used only as a black-box oracle
  for that interface.
- ISC-licensed ares `ares/sfc/coprocessor/armdsp` (`armdsp.cpp`, `io.cpp`,
  `memory.cpp`) and `ares/component/processor/arm7tdmi` (`instruction.cpp`,
  `memory.cpp`, `instructions-arm.cpp`) for the ARM/CPU thread clock ratio,
  per-memory-access `step(1)` accounting, prefetch-reload cycles and the
  65,536-step boot delay. The ARMv3 instruction implementation is original
  Rust.

## `src/cpu_coroutine.rs`

- `corosensei` 0.3 (MIT OR Apache-2.0) provides the stackful coroutine that
  makes one `Cpu::step` call resumable at bus-access granularity. It is a
  general-purpose coroutine crate, not an emulator source; no emulator code is
  taken from it.

## `src/apu.rs` (S-SMP actor)

- `corosensei` 0.3 (MIT OR Apache-2.0) also hosts the S-SMP actor. The timing
  itself is ares' (`Thread::synchronize` clock credit, one S-SMP clock per
  unit), derived from the ares source already credited for this module; the
  coroutine crate only provides the suspension mechanism.

## Forthcoming modules

MesenCE remains a black-box compatibility oracle and must not be read while
implementing this core. New coprocessors (ST018, Satellaview/BS-X, Sufami
Turbo, Sharp RTC) must extend this file with their citations before merge.
