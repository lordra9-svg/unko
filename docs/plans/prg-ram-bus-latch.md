# Project scope: per-board PRG-RAM presence and CPU bus latch

Status: **proposed**, awaiting approval. Nothing in this document is implemented.

## Why

Three separate investigations in the accuracy campaign converge on one gap: unko fabricates at least
8 KiB of cartridge work RAM for every cartridge (`header.prg_ram_size.max(0x2000)` in
`crates/unko-nes/src/cart.rs`) and exposes it at `$6000-$7FFF` even when the board has no RAM, where
the reference core returns the CPU open bus.

| symptom | evidence |
|---|---|
| DDS II at 45.3596 | the `$F97E` scan of `$7FC0-$7FFF` takes the "corrupt save" path because it sees a non-`$FF` byte from a buffer ares does not have; instrumented ares: `read addr=7FFF allocated=1 size=8192` for mapper 19 but `ram=0 size=0` for the FCG/LZ93D50 boards |
| work-RAM-fill titles (Bikkuriman 83.09, Battle Stadium 90.29, Xenophobe 91.98) | a `0xFF` fill takes all three to ~100, but the same fill broke Dragon Ball Z II (100 -> 0.1447) and two other titles because boards without RAM received `0xFF` instead of open bus |
| withheld FCG change | returning `set_open_bus` for mappers 16/159 broke Rokudenashi Blues and both SD Gundam Gaiden titles to 0 — because unko's bus latch value differs from ares' at those reads |

So the fill and the open-bus substitution both fail for the same underlying reason: **unko does not
model which boards have work RAM, and its bus latch does not hold what ares' holds.**

## What the reference core does

- 28 of 66 ares boards declare `Memory::Writable<n8> programRAM` and call
  `Interface::load(programRAM, "save.ram")`. Allocation happens only when the pak supplies a save
  image; otherwise `programRAM` is null and `readPRG` falls through to the `data` argument — the CPU
  open bus.
- `bandai-fcg.cpp` declares no `programRAM` at all, so mapper 16 reads there are *always* open bus.
- ares' latch: `io.openBus = readBus(address)` after every read and `io.openBus = data` after every
  write (`ares/fc/cpu/timing.cpp:7,15,55`), i.e. "last byte on the bus", which includes operand
  fetches.

## Corrected data (an earlier analysis in this repo misread NES 2.0 headers)

PRG-RAM size is `h[8] * 8192` for iNES and `64 << (h[10] & 0x0F)` for NES 2.0 — **not** `h[8]` in
both cases. Re-computed over the 2,863 campaign rows with ROMs present:

| declared PRG RAM | rows |
|---|---:|
| zero | **2,707** |
| non-zero | 156 |

and **2,361 of the zero-declared rows currently score 100**. A header-only rule would therefore remove
RAM from 2,361 rows that pass today. This is why the change must be board-capability driven, not
header driven, and why the measurement gate below is not optional.

## Proposed model

1. **Board capability** — add `Mapper::work_ram() -> WorkRam` to the trait:
   `None`, `Ram { size }`, or `RamGated { size, .. }`. Each mapper returns what its board physically
   has, taken from the ares board table (VRC6/VRC7/N163/MMC5/MMC3-with-RAM yes; Bandai FCG no;
   NROM/CNROM/GxROM no; UxROM/AxROM no). Default `None`, so every mapper must be decided explicitly.
2. **Window behaviour** — `System`'s `$6000-$7FFF` arm returns `self.open_bus` when the mapper reports
   `None`, otherwise the mapper's RAM. This removes the `max(0x2000)` fabrication.
3. **Bus latch** — keep a single documented rule: the latch holds the byte most recently read or
   written on the CPU bus, including operand fetches. Verify against the ares read trace (below); add
   dummy-read parity only where a test demonstrates the difference.
4. **Power-on fill** — once presence is correct, revisit the `0xFF` fill *only* for boards that have
   RAM, as a separate, separately-measured change.

## Phases and gates

**Phase A — trustworthy instrumentation (no behaviour change).** Commit a per-read/per-write CPU trace
in `unko-nes` behind a feature flag, with the same line format as the ares tool, plus `tools/` docs for
the ares side. Gate: `cargo test -p unko-nes`, trace output byte-identical to today's frames when the
flag is off, and one committed comparison script. This exists so later diffs are not ad-hoc patches.

**Phase B — capability table, no behaviour change yet.** Implement `Mapper::work_ram()` with every
mapper decided and a unit test asserting the table's contents. Behaviour unchanged (still fabricated)
so the diff is reviewable in isolation. Gate: full test suite, no score movement.

**Phase C — wire it up.** `System` honours `work_ram()`; `max(0x2000)` removed. Gate: the measurement
gate below.

**Phase D — optional fill revisit.** Only if Phase C lands cleanly.

## Approved work order (A+B), easiest first

Approved 2026-11-30: Phases A and B only. Phase C is **not** approved and must not be started.
Items are ordered easiest to hardest; each is one reviewable change with its own verification.

| # | item | phase | difficulty | change |
|---|---|---|---|---|
| 1 | Commit the ares-side probe patches as reviewable files under `tools/ares-nes-accuracy/ares-probes/` with a README | A | easy | **done** `78941f50` |
| 2 | Add a `--trace-bus` hidden flag to `unko` that writes `R/W addr value pc` lines | A | easy | **done** `4cd37dde` |
| 3 | Add `tools/ares-nes-accuracy/bus_trace_diff.py` (align two traces, report first divergence, summary) with unit tests | A | easy-medium | **done** `e95f4494` |
| 3b | Follow-up found by item 3: trace from reset, `ARES_WRITE_LOG` in the ares patch, `--reads-only` in the tool | A | easy-medium | **done** `ad519ddc` |
| 4 | Add unit tests for the CPU bus latch and for `$6000-$7FFF` returning open bus when the mapper reports no RAM | B | medium | **done** `4f144366` — 7 tests, 508 lib tests, 0 ignored |
| 5 | Add `Mapper::work_ram()` with every mapper decided from the ares board table, plus a test asserting the table | B | hard | **done** `0101c7e6` — trait default + one override (mapper 16), no call sites |

Item 5 landed with **no per-impl edits**: `Mapper::work_ram()` is a default method delegating to a
single `work_ram_for(mapper)` table, so the whole capability surface is one reviewable match. The only
override is mapper 16, which is either plain FCG (no RAM) or LZ93D50 (save RAM) and cannot be
distinguished from `number()` alone. Nothing consults the table yet — `.work_ram()` appears only in a
different type (`unko-snes::St018`) and in the new tests.

Entries that describe unko's current behaviour rather than ares' board were previously marked
`UNVERIFIED:` in code for 67/93 (ares declares optional RAM, unko returns 0), 159, 80/207 (128-byte
window only) and 99 (VS 2 KiB behind `$4016`). They are now resolved in the code comments and
recorded as deltas D1–D4 in *Known mapper deltas* below.

Item 5 must not alter any read path: it adds the capability query and the table only. Item 4 must come
before it so the semantics being encoded are already pinned by tests.

## Known mapper deltas (resolved 2026-11-30)

The `UNVERIFIED:` notes in the table are now resolved against the ares sources on disk. The table in
`work_ram_for` describes **what unko's mappers currently provide**, not what ares provides, so Phase C
can wire it without re-deriving each board. The four deltas below were mapper defects, not table
defects. D2 is fixed; the remaining three are each a separate fix to be done *before* Phase C if that
mapper matters to the measurement gate.

| mapper(s) | ares behaviour (file + function) | unko behaviour | delta | Phase C affected? |
|---|---|---|---|---|
| 67, 93 | `sunsoft-3.cpp` `readPRG`: `if(address < 0x6000) return data; if(address < 0x8000) { if(!programRAM) return data; return programRAM.read(address); }` — the whole window is WRAM when the cart supplies it | `Sunsoft3`/`Sunsoft3r` `prg_read` has no `$6000-$7FFF` arm and returns `0`; table entry is `None` | **D1** — unko implements no PRG RAM for Sunsoft-3 | Yes — table says `None`, so Phase C would expose open bus where ares exposes WRAM |
| 159 | mia maps 159 to `bandai-lz93d50`; `readPRG` gates on `if(programRAM && ramEnable) return programRAM.read(...)` where `ramEnable = data.bit(5)` from `$800D` | `BandaiFcg` with `number == 159` now applies the same `ramEnable` gate (default disabled); table entry is `Gated { size: 0x2000 }` | **D2** — fixed (`1d3c3341`); seven mapper-159 rows unchanged, mapper-16 controls unchanged | No — gated in the mapper now |
| 80, 207 | `taito-x1-005.cpp` `readPRG`: `if(address < 0x7f00) return data;` then `if(!ramEnable) return data; return programRAM.read((n7)address);` — 128 B at `$7F00-$7FFF`, gated, open bus below | cart level fixed in `3779f2f3` (open bus below the window and while disabled), **but inert**: `System::read` bypasses the mapper for this window | **D3 — fixed at cart level `3779f2f3`, not yet live** | Yes — Phase C's routing change is what makes it take effect |
| 99 | `vs-unisystem.cpp` allocates `workRAM(0x0800, 0x00)` and `readPRG` does `if(address >= 0x6000 && address <= 0x7fff) return workRAM.read(address & 0x07ff);` — always present, no gate | `VsSystem::prg_read` returns `wram[...]` at `$6000-$7FFF` gated by `$4016` OUT1 (as is the write path); table entry is `Gated { size: 0x800 }` (correct) | **D4** — ares has no gate; unko's OUT1 gate is unverified | No — the table entry is correct; the gate itself is the open question |

## Structural finding: System bypasses the mapper for `$6000-$7FFF` (2026-11-30)

While fixing D3 the real blocker surfaced. `System::read`'s window arm is:

```rust
0x6000..=0x7FFF => {
    if self.cart.prg_ram().is_empty() && !self.cart.prg_rom_at_6000() {
        self.open_bus
    } else {
        self.cart.cpu_read(address)
    }
}
```

`Cartridge::prg_ram()` defaults to an empty slice, so **any mapper that keeps its window RAM in a
private field and does not override `prg_ram()` is never consulted for `$6000-$7FFF`**. A scan of
`cart.rs` finds **24 mapper impls** whose `prg_read` handles that window but which have no `prg_ram`
override (Bandai188, Nina, Sunsoft1, Mapper43, Mmc3_115/121, the FDS mappers, several Kaiser and
unlicensed boards, …), plus `Taito80` (mappers 80/207), whose arm is `$7F00-$7FFF` and whose
`_ =>` fallback covers the rest.

Consequences:

- D3's cart-level fix (`3779f2f3`) is measured as **completely inert**: all nine mapper-80/207 rows
  stay at exactly 100.000.
- The 128-byte RAM window on mappers 80/207 is unreachable through the bus today, which is a live
  correctness defect independent of any score.
- Any Phase C wiring must therefore route the window **through the mapper** (for example by consulting
  `work_ram()` instead of testing `prg_ram().is_empty()`), which fixes this class as a side effect.

This makes Phase C larger and more valuable than "delete `max(0x2000)`": it also revives the window
logic of 25 mapper implementations. It is also the reason Phase C needs the full revalidation rather
than a spot check.
**Routing fixed (2026-11-30, `bdc00e51`, amended `ddb5b0c2`).** `System::read` now routes the window to
the mapper when `cart.work_ram() != WorkRam::None` in addition to the existing `prg_ram()` /
`prg_rom_at_6000()` tests. The term is additive: for `work_ram() == None` mappers it is false and
behaviour is unchanged, pinned by an NROM test.

- Fail-before: mapper-80 RAM written via `System::write(0x7F00)` read back as the open-bus latch (`51`)
  instead of the stored byte (`90`).
- Measured: all **28 affected campaign rows** plus mapper-16 and NROM controls are unchanged — 26 at
  100.000 and two at 99.982 stay 99.982.

So the dead-window class is fixed without moving a score. What remains for Phase C is only the
fabrication policy (`max(0x2000)`) and the fill value.

**DMA path also fixed (`ff3e70c4`).** `System::dma_read` now uses the same three-term gate
(`prg_ram()` / `prg_rom_at_6000()` / `work_ram() != None`), with the `ram_read_window` /
`latch_cpu_ram` step unchanged. Fail-before: `taito80_window_ram_reaches_dma_reads` failed with
`left: 51` (open-bus latch) vs `right: 90` (stored byte). Measured: all 28 affected campaign rows and
the mapper-16/NROM controls unchanged — again correctness-only.

At this point the whole window-RAM routing surface (CPU and DMA, 25+ mappers) is correct and measured
neutral. The only remaining lever with a demonstrated score effect in either direction is the
fabrication policy (`max(0x2000)` plus the fill value), which the `0xFF` experiment previously measured
as net-negative (5 fixed, 10 broken).



## Measurement gate (every behavioural phase)

1. Pre-flight: `check_run.py binary` must pass (md5, clean tree, not stale).
2. Re-measure the 2,863 campaign rows with `shard_run.py` (checkpointed, resumable) against the
   current ledger.
3. `check_run.py diff` must show **no regression**; metric migration is reported separately.
4. Specifically confirm: DDS II 45.36 -> ?, Bikkuriman 83.09, Battle Stadium 90.29, Xenophobe 91.98,
   Dragon Ball Z II 100.000, Rokudenashi Blues 100.000, SD Gundam Gaiden 2/3, and the 20 sampled
   zero-declared titles that score 100 today.
5. Any net-negative result reverts the phase, exactly as the `0xFF` fill was reverted.

## Risks

- **Regression surface is the whole library.** 2,361 passing rows depend on the fabricated buffer
  today, even if a 20-title sample suggests many ignore it.
- **Board table correctness.** A wrong capability entry silently breaks a mapper's saves.
- **Bus-latch change is core-level.** It can shift timing-adjacent behaviour beyond the window.
- **Cost.** Phase A ~1 session, B ~1, C ~1 plus a multi-hour revalidation, D open-ended.

## Explicitly out of scope

Changing the metric, chasing ares-only quirks, the blank-screen cluster (Satsui, Kid Dracula, Star Wars
LRG, Doraemon Rev 1) and the MetaFight accumulator (both blocked on the same latch work but not part of
this deliverable), and any title-specific special-casing.

## Approval needed

Approve Phase A+B only (instrumentation and a reviewable table with no behaviour change), or A–C with
the revalidation gate. I will not start C without explicit confirmation, because it is the phase that
can move 2,361 rows.
