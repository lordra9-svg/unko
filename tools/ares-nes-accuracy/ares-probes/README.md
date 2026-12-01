# ares NES probes

`ares-nes-probes.patch` is a unified diff against ares commit
`5c989a5aded0672f67270c8e37199f93d616b7b5`. It touches **only `ares/fc/**`**
(the NES/Famicom core); it contains no SNES, host, UI, or MIA changes.

The instrumentation is **inert unless the relevant environment variable is
set.** Every hook is a `getenv()` guard around a `fprintf`/`fwrite`; with the
variables unset the emulator behaviour is unchanged.

Each variable below is enumerated from the patch itself, not from memory.

Note on the set: the patch actually contains 18 unique `getenv()` names.
Two variables expected by the original brief, `ARES_WINREAD_LOG` and
`ARES_IO_LOG`, are **not** present in this patch; the CHR/CIRAM/PPU dump and
frame variables are present but were not in the expected list. Note also that the
literal acceptance grep `getenv("[A-Z_]*")` silently omits the three names
containing digits (`ARES_MMC1_LOG`, `ARES_N163_LOG`, `ARES_03D7_LOG`); use
`getenv("[A-Z0-9_]*")` to enumerate the full set.

## Probes

### `ARES_WRAM_LOG`
Work-RAM/cartridge-RAM read tracing for three boards (same variable, per-board
format). Appends in most hooks; the MMC1 hook opens with `"w"` (truncates).
- `ares/fc/cartridge/board/bandai-fcg.cpp` `BandaiFCG::readPRG` (address `< 0x8000`):
  `FCG  addr=%04X openbus=%02X\n`
- `ares/fc/cartridge/board/bandai-lz93d50.cpp` `BandaiLZ93D50::readPRG` (0x6000-0x7fff):
  `LZ   addr=%04X ram=%d size=%u enable=%d data=%02X\n`
- `ares/fc/cartridge/board/hvc-sxrom.cpp` `HVC_SxROM::readPRG` (0x6000-0x7fff):
  `MMC1 addr=%04X ram=%d size=%u disable=%d data=%02X\n`
- Question: is the game reading cart work RAM, with what board state and enable/disable flags?

### `ARES_MMC1_LOG`
- `ares/fc/cartridge/board/hvc-sxrom.cpp` `HVC_SxROM::writeIO`:
  `W %04X %02X delay=%d count=%d prg=%d clk=%llu pc=%04X\n`
- Question: what byte is written to the MMC1 serial port, and at what write-delay / shift state?

### `ARES_N163_LOG`
- `ares/fc/cartridge/board/namco-163.cpp` `Namco163` PRG read handler (address `< 0x8000`):
  `read addr=%04X allocated=%d size=%u data=%02X\n`
- Question: is the Namco 163 work RAM allocated, and what does a work-RAM read return?

### `ARES_PC_TRACE`
- `ares/fc/cpu/cpu.cpp` `CPU::main`:
  `%llu %llu %04X\n` (frame counter, CPU clock, PC)
- Question: what is the exact per-instruction PC/clock stream around a failure?

### `ARES_PTR_LOG`
- `ares/fc/cpu/cpu.cpp` `CPU::main` at `PC == 0xE020` (opens `"a"`):
  `E020 f=%llu Y=%02X m6D=%02X m6E=%02X\n`
- `ares/fc/cpu/cpu.cpp` `CPU::main` at `PC == 0xE04D` (opens `"w"`):
  `E04D f=%llu clk=%llu ram69=%02X ram6A=%02X\n`
- Question: what are the RAM/Y values at two specific code addresses in one test ROM?

### `ARES_READ_LOG`
- `ares/fc/cpu/memory.cpp` `aresReadLog()` called from `CPU::readBus`:
  `R %04X %02X pc=%04X\n`
- Question: what does every CPU bus read return, and from which PC?

### `ARES_WRITE_LOG`
- `ares/fc/cpu/memory.cpp` `aresWriteLog()` called from `CPU::writeBus`:
  `W %04X %02X pc=%04X\n` (the value written and `cpu.PC`).
- Question: what does every CPU bus write store, and from which PC?

`ARES_READ_LOG` and `ARES_WRITE_LOG` share one logger (`aresBusLog`) and one
file handle. Point both variables at the **same path** to get a single
interleaved read+write stream in bus order; that is the form the `unko trace
--trace-bus` output can be diffed against. With only one variable set, only
that direction is written. Two separate paths are not supported by the shared
handle: everything goes to the `ARES_WRITE_LOG` path when both are set.

### `ARES_PTRW_LOG`
- `ares/fc/cpu/memory.cpp` `CPU::writeBus` (writes to 0x0069, 0x006A, 0x006D, 0x006E):
  `W%04X f=%llu data=%02X pc=%04X\n`
- Question: who writes the four observer RAM bytes, when, and with what value?

### `ARES_03D7_LOG`
- `ares/fc/cpu/memory.cpp` `CPU::writeBus` (address 0x03D7):
  `%llu %llu %04X %02X\n` (frame counter, CPU clock, PC, data)
- Question: what is the timing and source of writes to the 0x03D7 RAM byte?

### `ARES_CHR_DUMP`
- `ares/fc/ppu/ppu.cpp` `PPU::frame` (frame selected by `ARES_CHR_FRAME`, default 61):
  binary file, 32 bytes: 16 bytes from CHR 0x750-0x75F, then 16 from 0x1750-0x175F.
- Question: what do two CHR tiles look like at a chosen frame (for visual/PPU comparison)?

### `ARES_CIRAM_DUMP`
- `ares/fc/ppu/ppu.cpp` `PPU::frame` (frame selected by `ARES_CIRAM_FRAME`, default 61):
  binary file, 0x400 bytes of CIRAM (nametable RAM).
- Question: what is the full nametable RAM contents at a chosen frame?

### `ARES_PPU_DUMP`
- `ares/fc/ppu/ppu.cpp` `PPU::frame` (frame selected by `ARES_PPU_DUMP_FRAME`, default 30):
  binary file, 10,496 bytes in this order:
  - 8192 bytes of CHR (all eight pattern-table pages, via `cartridge.readCHR`);
  - 2048 bytes of CIRAM (the physical nametable RAM page);
  - 256 bytes of primary OAM.
- Question: what is the full PPU memory state at a frame boundary, byte for
  byte, so a render mismatch can be localised to memory state versus rendering?
- Companion `UNKO_PPU_DUMP` / `UNKO_PPU_DUMP_FRAME`: unko writes the same layout
  from `System::run_frame` after the selected completed frame. Both dumps are
  off unless their path variable is set. ares records frame index
  `aresDbgFrame - 1`, the same index `ARES_FRAME_STATE` uses, so pick the pair
  with the same frame alignment as the frame-state records and confirm it on a
  frame whose CHR upload has settled (the two hooks sit at slightly different
  points inside the boundary, so the matching index can differ by one or two).

### Companion variables
`ARES_CHR_FRAME`, `ARES_CIRAM_FRAME`, and `ARES_PPU_DUMP_FRAME` are read (via
`getenv`) only to choose the dump frame in `PPU::frame`; they are not probes by
themselves. `UNKO_PPU_DUMP_FRAME` does the same for the unko side.

## How to apply

In a clean ares clone checked out at commit
`5c989a5aded0672f67270c8e37199f93d616b7b5`:

```sh
git apply ares-nes-probes.patch
```

## How to verify

Against a tree that already has the patch applied, this must exit 0:

```sh
git apply --reverse --check ares-nes-probes.patch
```

## `ARES_CYCLE_TRACE` — per-instruction cycle trace

Writes `<instruction_index> <cpu_cycle> <PC>` once per executed instruction, where `cpu_cycle` is the
CPU cycle count since reset at the start of the instruction. Pairs with `unko trace --cycle-trace`.

**Units, and why the naive delta is wrong.** `Thread::clock()` is the scheduler's fixed-point time, not
a CPU cycle count: one CPU cycle is `scalar() * rate()` ticks, where `scalar() = Second / frequency`.
Dividing the delta by `scalar() * rate()` gives exact CPU cycles.

**Dependency on the local scheduler patch.** The scheduler subtracts a common clock offset at each frame
boundary, so a plain `clock()` delta underflows `u64` across a frame and injects ~3.55 M phantom cycles.
The probe therefore uses `_clockBase + clock()`, and **`_clockBase` comes from the pre-existing local
scheduler modification** under `ares/ares/scheduler/` — which is *not* part of this patch (it is kept
NES-only). A clean ares checkout at the pinned commit will **not** compile this probe without that
scheduler change; the probe is usable only in the reference checkout that carries it, or after applying
that scheduler patch separately.

**Validation performed:** the first deltas are `2, 2, 2, 4, 4, 6, 4, 3, 4, 3, …`, matching the ROM bytes
(`A2 7F` LDX #2, `9A` TXS 2, `A9 00` LDA #2, `8D 01 20` STA abs 4, `20 CF 80` JSR 6, `AD 02 20` LDA abs 4,
`10 FB` BPL taken 3), with 0 anomalous deltas across the run. Both engines' first line is
`0 7 8098`, so the cycle origins align.
