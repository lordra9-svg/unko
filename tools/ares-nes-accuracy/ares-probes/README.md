# ares NES probes

`ares-nes-probes.patch` is a unified diff against ares commit
`5c989a5aded0672f67270c8e37199f93d616b7b5`. It touches **only `ares/fc/**`**
(the NES/Famicom core); it contains no SNES, host, UI, or MIA changes.

The instrumentation is **inert unless the relevant environment variable is
set.** Every hook is a `getenv()` guard around a `fprintf`/`fwrite`; with the
variables unset the emulator behaviour is unchanged.

The regenerated patch includes the `aresNmiLine()` wrapper used by
`ARES_NMI_LINE_LOG`. That wrapper was already present in the reference tree and
is kept deliberately: it centralises every `cpu.nmiLine()` call so the PPU
event log below can report NMI-line transitions with their reason. It replaces
direct `cpu.nmiLine()` calls but does not change the level or timing of the
line.

Each variable below is enumerated from the patch itself, not from memory.

Note on the set: the patch actually contains 23 unique `getenv()` names.
Two variables expected by the original brief, `ARES_WINREAD_LOG` and
`ARES_IO_LOG`, are **not** present in this patch; the CHR/CIRAM/PPU dump and
frame variables are present but were not in the expected list. Note also that the
literal acceptance grep `getenv("[A-Z_]*")` silently omits the three names
containing digits (`ARES_MMC1_LOG`, `ARES_N163_LOG`, `ARES_03D7_LOG`); use
`getenv("[A-Z0-9_]*")` to enumerate the full set.

## Probes

### `ARES_RAM_LOAD_LOG`
Board RAM allocation probe for both `Interface::load` overloads in
`ares/fc/cartridge/board/board.cpp`. Records, for every pak entry a board tries
to load, whether the pak contained it and at what size:

```text
board=<board> kind=<readable|writable> name=<entry> found=<0|1> size=<bytes>
```

The file is opened with append, so one ROM yields one line per entry the board
requests (`program.rom`, `save.ram`, `character.ram`, ...). `found=0` means the
pak had no such entry: ares allocated nothing for it. This is the ground truth
for board RAM presence because ares allocates board RAM only when mia's pak
contains the entry, and fills it with `0xFF`; presence is a property of the ROM
entry in ares' database, not of the iNES header.

- Question: does the board allocate PRG RAM (`save.ram`) and/or CHR RAM
  (`character.ram`), and at what size, independently of the header?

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
- `ares/fc/ppu/ppu.cpp` `PPU::frame` (frame selected by `ARES_PPU_DUMP_FRAME`, default 30),
  or `PPU::oamDmaEvent` when `ARES_PPU_DUMP_POINT=dma_done`:
  binary file, 10,496 bytes in this order:
  - 8192 bytes of CHR (all eight pattern-table pages, via `cartridge.readCHR`);
  - 2048 bytes of CIRAM (the physical nametable RAM page);
  - 256 bytes of primary OAM.
- `ARES_PPU_DUMP_POINT` selects where the dump samples. Unset or `frame` is
  the original completed-frame boundary in `PPU::frame`. `dma_done` writes it
  from `PPU::oamDmaEvent` on the cycle the selected frame's 256-byte `$4014`
  copy lands its last byte, so OAM is the page the game just transferred rather
  than a later boundary state.
- Question: what is the full PPU memory state at a chosen point, byte for
  byte, so a render mismatch can be localised to memory state versus rendering?
- Companion `UNKO_PPU_DUMP` / `UNKO_PPU_DUMP_FRAME`: unko writes the same layout
  from `System::run_frame` after the selected completed frame (point `frame`),
  or from the `$4014` completion hook (point `dma_done`). Both dumps are off
  unless their path variable is set. For the `frame` point ares records frame
  index `aresDbgFrame - 1`, the same index `ARES_FRAME_STATE` uses, so pick the
  pair with the same frame alignment as the frame-state records and confirm it
  on a frame whose CHR upload has settled (the two hooks sit at slightly
  different points inside the boundary, so the matching index can differ by one
  or two).
- Frame label at `dma_done`: ares compares `aresDbgFrame` directly, which
  during intra-frame work is still the frame being rendered (`n`). The unko
  completed-frame counter is one ahead at the same transfer, so a matched
  intra-frame dump pairs `ares FRAME=n` with `unko FRAME=n+1` --- e.g.
  `ares f=48` and `unko f=49` are the same DMA transfer. This is why the
  Gremlins/Jetsons OAM comparison shows zero differing bytes only when the
  labels are offset by one.

### `ARES_PPU_WRITE_LOG` / `UNKO_PPU_WRITE_LOG`
PPU-register write tracing, positioned at the PPU rather than on the CPU bus.
- ares: `ares/fc/ppu/memory.cpp` `PPU::writeIO`, after the register is applied.
- unko: `crates/unko-nes/src/ppu.rs` `Ppu::write_register`, after the register is
  applied. Off unless the variable names a path (unko opens it on the first
  register write).
- Line format, identical on both sides:
  ```text
  f=<frame> y=<scanline> x=<dot> r=<register 0-7> d=<value> t=<loopy-t> v=<loopy-v> l=<write latch>
  ```
  `f` is `aresDbgFrame` on ares and the PPU frame counter on unko; `t`/`v` are
  the loopy registers **after** the write (ares `scroll.data`/`var.data`).
- Question: at which scanline/dot does a scroll or address write land, and what
  did it do to `t`/`v`? This is the only comparable view of PPU register
  traffic; see the incomparability note below.
- Limitation: at the time of writing, ares' falling-edge/`irqDelay` model means
  its MMC3 counter does not decrement once per scanline even though unko's
  does; do not infer IRQ timing from this log alone (use `ARES_MMC3_IRQ_LOG`).

### `ARES_PPU_READ_LOG` / `UNKO_PPU_READ_LOG`
`$2002` (PPUSTATUS) read tracing, to tell an IRQ-timed split from a sprite-0
poll.
- ares: `ares/fc/ppu/memory.cpp` `PPU::readIO` case 2.
- unko: `crates/unko-nes/src/ppu.rs` `Ppu::read_register` case 2.
- Line format:
  ```text
  f=<frame> y=<scanline> x=<dot> r=2 d=<value>
  ```
  Bit 6 of `d` is the sprite-0 hit and bit 7 the vblank flag, so a polling loop
  shows up as repeated reads at the same scanline with bit 6 clear then set.

### `ARES_PPU_EVENT_LOG` / `UNKO_PPU_EVENT_LOG`
Dot/cycle event tracing for the vblank flag, the NMI line and the odd-frame
skip. The two engines write the same columns, so they can be aligned by CPU
cycle:

```text
c=<cpu-cycle> f=<frame> y=<scanline> x=<dot> ev=<event> [key=value ...]
```

Events: `vblank_set`; `vblank_clear` with `reason=set_dot|pre_render|read2002`;
`nmi_assert`/`nmi_release` with the reason; `odd_sample`
(`rendering=<0|1>`, `frame_odd=<n>`, and on ares `skip=<0|1> field=<n>`);
`odd_skip` when the pre-render dot 340 is actually skipped; `read2002`
with the value sampled (`d=<value>`) on every `$2002` read; `vsample`
once per scanline at dot 0, the start-of-line internal scroll:
`v=<loopy-v 0..7FFF> fx=<fine-x> nt=<nametable 0..3>` (the nametable is
`(v>>10)&3`, so it is redundant but convenient). Dot 0 runs before any
background fetch or address increment, so `v` is exactly the address the line
begins with rather than a mid-fetch value; and `oamdma`
(`phase=start|done page=<hex> oam_addr=<hex>`) for a `$4014` sprite transfer.
`start` is emitted on the CPU cycle of the `$4014` write, `done` on the cycle
the 256th byte is written; `oam_addr` is the OAM address the transfer began at
(it wraps back there after 256 writes, so both lines report the same base).

- ares: `ares/fc/ppu/ppu.cpp` (flag set at `(vbs,0)`, clear at `(L-1,0)`, the
  `aresNmiLine()` transitions) and `ares/fc/ppu/memory.cpp` (`$2002` reads);
  the skip sample/skip are in `ares/fc/ppu/render.cpp`. `c` is
  `CPU::cycleCount()`, i.e. `(clockBase+clock())/(scalar()*rate())`.
- unko: `crates/unko-nes/src/ppu.rs`; `c` is `System`'s CPU `cycle_count`
  stamped onto the PPU before each advance. The file is opened once and each
  line is flushed.
- At the same CPU cycle unko's `cycle_count` is one above ares' `cycleCount()`
  in these runs; subtract one before comparing.
- Note that `x` is each engine's own PPU dot. unko's dot runs ahead of ares's
  at the same CPU cycle, so compare event *cycles* and relative order, not
  absolute `x`.

### `ARES_PPU_SCANLINE_LOG` / `UNKO_PPU_SCANLINE_LOG`
Per-scanline PPU state sampling for comparing the two engines at the same
point in the frame. One line per sample at **dot 0 and dot 256** of every
rendered line (0..=239) and of the pre-render line (261 NTSC / 311 PAL), in
both engines with identical columns:

```text
f=<frame> y=<scanline> dot=<0|256> v=<hex4> t=<hex4> x=<fine-x> ctrl=<hex2> mask=<hex2> oam=<hex2> line=<n>
```

- `v` is loopy-v, `t` loopy-t, `x` fine X, `ctrl`/`mask` the last bytes
  written to `$2000`/`$2001` (ares keeps them as `io.probeCtrl`/
  `io.probeMask`; its decomposed fields cannot reproduce the register byte
  once a `$2005`/`$2006` write has changed t's nametable bits), `oam` the
  shared `$2003`/OAM counter, and `line` a monotonic sample counter.
- The sample is taken at the start of the dot, before the deferred `$2006`
  transfer, the fetches or sprite evaluation, so it is the state the line
  (dot 0) or the second half of the line (dot 256) begins with. Both hooks sit
  at that same point (unko at the top of `step_dot`, ares at the top of
  `PPU::step`'s loop before `scrollTransferDelay()`).
- ares: `ares/fc/ppu/ppu.cpp` `aresPpuScanlineLog()` called from
  `PPU::step`. unko: `crates/unko-nes/src/ppu.rs`, `line = 482 per frame`
  on PAL.
- The frame counters are not aligned between the two engines and the offset is
  not necessarily constant across a run (a title screen can hold for a
  different number of frames). Pair frames by pixel agreement first, then
  compare; `tools/ares-nes-accuracy/scanline_diff.py --frame-offset N`
  compares A frame `f` with B frame `f + N` and reports the first
  difference per field and per-field counts.
- Files are opened once and each line is flushed, so the probe survives the
  headless capture's hard exit. Nothing is written when the variables are
  unset.

### `ARES_MMC3_IRQ_LOG` / `UNKO_MMC3_IRQ_LOG`
MMC3 (`$C000`/`$C001`/`$E000`/`$E001`) counter-register writes and IRQ
assertions, with the PPU position.
- ares: `ares/fc/cartridge/board/hvc-txrom.cpp` `writePRG` (register writes) and
  `ppuAddressBus` (counter reaching zero, IRQ line rising). The frame counter is
  `aresDbgFrame`, declared `extern` in `ares/fc/fc.hpp`.
- unko: `crates/unko-nes/src/system.rs` (`mmc3_irq_log`, called from the CPU bus
  write path and from `advance_ppu_cycle`); the counter itself is
  `Mmc3::sync_a12` in `crates/unko-nes/src/cart.rs`.
- ares line formats:
  ```text
  W f=<frame> y=<scanline> x=<dot> a=<register> d=<value> latch=<n> cnt=<n> en=<0|1>
  CNT0 f=<frame> y=<scanline> x=<dot> en=<0|1> line=<0|1>
  IRQ f=<frame> y=<scanline> x=<dot>
  ```
  `CNT0` fires whenever the counter reaches zero regardless of `en`; `IRQ` only
  when the line actually rises.
- unko line formats (extra counter state):
  ```text
  W <addr> <value> f=<frame> y=<scanline> x=<dot> latch=<n> cnt=<n> reload=<0|1> en=<0|1>
  IRQ f=<frame> y=<scanline> x=<dot> latch=<n> cnt=<n> reload=<0|1> en=<0|1>
  ```
- Question: does the IRQ fire on the same scanline in both engines, and does the
  game program the same latch value?

### Incomparability with the CPU-bus trace
`ARES_WRITE_LOG` / `ARES_READ_LOG` / `unko trace --trace-bus` are **not**
comparable for PPU registers, even though `$2000`/`$2001` happen to agree:
- ares writes OAM DMA as 258 `$2004` writes at one scanline (the DMA loop is not
  interleaved with PPU dots), which unko's PPU never sees; and
- the number and ordering of `$2005`/`$2006` records differ (measured: `$2005`
  440 vs 448, first divergence at index 3; `$2006` 736 vs 526, first divergence
  at index 82).
Use the PPU-level probes above instead. Even those do not align dots one-to-one
between the two engines during DMA, because the DMA stall is modelled
differently; compare register values and scanlines, not absolute dots across a
DMA.

### Companion variables
`ARES_CHR_FRAME`, `ARES_CIRAM_FRAME`, and `ARES_PPU_DUMP_FRAME` are read (via
`getenv`) only to choose the dump frame in `PPU::frame`; they are not probes by
themselves. `UNKO_PPU_DUMP_FRAME` does the same for the unko side.

## How to apply

In a clean ares clone checked out at commit
`5c989a5aded0672f67270c8e37199f93d616b7b5`, in this order:

```sh
git apply ares-nes-probes.patch            # instrumentation (ares/fc only)
git apply ares-dendy-output-offset.patch   # behavioural Dendy viewport fix
git apply ares-scanline-log.patch          # per-scanline state probe
```

`ares-scanline-log.patch` is a separate file (like
`ares-dendy-output-offset.patch`) and applies **on top of** the main probe
patch: it adds the `io.probeCtrl`/`io.probeMask` shadows and the
`aresPpuScanlineLog()` hook to files the main patch already edits, so it does
not apply to a bare checkout. Verified with `git apply --check`,
`git apply` and `git apply --reverse --check` on a clone at the pinned commit
with `ares-nes-probes.patch` and `ares-dendy-output-offset.patch` already
applied.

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

### ARES_CYCLE_TRACE and interrupt entry

The cycle trace now records the **handler-entry instruction** for NMI and IRQ. When an interrupt is
taken, one extra record is emitted at the vector PC after the interrupt sequence and before the first
handler instruction, and its cpu_cycle is the count after that sequence - i.e. the cycle at which the
handler's first instruction begins, which is what unko's trace logs.

Why: without it, ares' next record was the handler's *second* instruction, so aligning the two traces by
instruction index shifted them by one after every interrupt. That produced false "divergences" that
re-converged (Castelian, Kid Dracula) and could mask a real one. With the record, Doraemon and Castelian
report the same first divergence as before the change, and Kid Dracula's real divergence became visible
as NMI-acceptance timing.

The reset path is unchanged: a reset emits exactly one record at the reset vector.

### ARES_CPU_CYCLE_TRACE / UNKO_CPU_CYCLE_TRACE - shared per-cycle CPU trace

One line per CPU cycle, identical columns and conventions on both engines:

    <cpu_cycle> <addr> <R|W> <data> <opcode> <pc>

- cpu_cycle - cumulative CPU cycles since reset, same origin on both sides;
- addr - the address on the CPU bus this cycle;
- R|W - direction;
- data - byte read, or byte written;
- opcode - opcode of the instruction in progress (00 for interrupt sequences);
- pc - PC at the START of that instruction (not the post-instruction PC).

This exists because the older bus and PC traces do not share conventions: ares logged the
post-instruction PC and omitted some dummy reads, which made cross-engine cycle comparison unsound and
produced at least one wrong hypothesis. Compare with tools/ares-nes-accuracy/cpu_cycle_diff.py, which
aligns strictly on cpu_cycle.

## ares-dendy-output-offset.patch (behavioural, not a probe)

Unlike the probes above, this file is a **behavioural fix to the oracle**, not instrumentation.
ua6538Raster() carried outputOffset 18 while RP2C02 uses 16 and RP2C07 uses 18 together with its own
viewportX; the mismatch shifted every Dendy capture two columns against the other engines. With 16:

    Ice Hockey (Europe) (Virtual Console)   92.1377, phase 99.53, dx +2  ->  100.0000, phase 100.00, dx 0
    ares vs Mesen                           98.36 at dx -2              ->  98.50 at dx 0

git apply --reverse --check passes against the patched tree. Apply this patch to a fresh ares checkout before
building the headless oracle; without it Dendy rows regress by two columns and Ice Hockey drops back to 92.14.
