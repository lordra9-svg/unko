# System and core entries

Every system the shell intends to support, the candidate cores, and the
licensing decision. Only cores marked **linkable** can ship inside the MIT
binary; the rest are references, oracles, or separate processes.

Status: `shipped` · `planned` · `deferred` · `reference-only`

## NES / Famicom — shipped

| | |
|---|---|
| Core | `unko-nes` (standalone Rust crate, MIT + documented ISC ares adaptations) |
| Adapter | `crates/unko-nes-host` (`Core` + `NesCore` implementation) |
| Accuracy bar | reference parity; see `docs/accuracy.md` |
| Scope | licensed library, iNES/NES 2.0/UNIF/FDS loading, PAL/Dendy, expansion audio, Zapper, Famicom 3D System, Karaoke Studio microphone, Miracle Piano replies, Datach X24C02/X24C01, VS. (mapper 99, cabinet input, RGB PPUs 2C03/2C04/2C05), NSF, 405 enhanced video |
| Status | default and only NES core; 146/146 non-DRAW AccuracyCoin rows; 7,073/7,101 images load (99.6%), 0 unsupported mapper IDs, 28 truncated dumps; 6,490 render by 120 frames |

The former TetaNES compatibility core was retired after the accuracy core
gained save states and became the default. A future NES core can be registered
beside it; the host chooses by `CoreInfo.id`.

## SNES / Super Famicom — shipped

| | |
|---|---|
| Core | `unko-snes` (standalone Rust crate, MIT) |
| Adapter | `crates/unko-snes-host` (`Core` + `SnesCore`) — shipped |
| Implementation source | **ares `sfc/`** (C++, ISC) — primary behavioural source |
| Oracles | **MesenCE `Core/SNES`** (C++, GPL-3.0) — reference only · **Mednafen 1.32.1** (C++, GPL-2.0) — black-box peer only · **RustySNES** (Rust, Apache-2.0) — oracle/reference only |
| Size | ares 19.9k LOC; Mesen 35.7k LOC |
| Coverage target | 65816, SPC700, S-DSP, dot/scanline PPU, SuperFX, SA-1, SDD1, SPC7110, CX4, DSP1-4, OBC1, ST018, MSU1, Satellaview, Sufami Turbo, BS-X |
| Status | isolated core started 2026-11-16: ROM parsing/checksums/mapping, SRAM, cycle-exact 65C816 timing, full SPC700, APU IPL/ports/timers, S-DSP, dot/scanline PPU modes 0-7 with hires/interlace, sprites, windows, mosaic and subscreen/colour math, DMA/HDMA and the memory map. Coprocessors: SuperFX, SA-1, SDD1, SPC7110 (+EXSPC7110 expansion), CX4, NEC DSP-1/2/3/4, OBC1, ST018, MSU1 (data ROM + 44.1 kHz audio), Sharp S-RTC, the two-slot Sufami Turbo base cartridge and the BS-X/Satellaview memory controller. Every reference title is pixel-identical to the calibrated ares oracle (SMW 600/600, five 1200/1200 titles, MMX3/Star Fox 10000/10000, MMX2 9996/10000 with torn presents proved), the 212 test-ROM baseline is green, and the blargg S-DSP PCM oracle is bit-exact. ST018 is validated on retail `Hayazashi Nidan Morita Shougi 2 (Japan)` at 100.000% video/audio against ares at 120 frames with user-supplied firmware (and whole-frame parity with the MesenCE reference capture); BS-X is validated on the retail Rev 1 image: the 600-frame ares run is 100.0/100.0 video/audio with 600/600 per-frame 256x224 crop hashes matching (the 120-frame row is 100.0/100.0 uniform-equal). Live Satellaview broadcast/server data and retail BS Memory Pack images remain unvalidated. Retail audio: all seven reference titles (DKC, Zelda, F-Zero, Castlevania IV, Super Mario All-Stars, Chrono Trigger, Mega Man X2) are bit-exact on the 600-frame gate in one configuration; the S-SMP schedule and DSP phase are selected from the cartridge header (CX4 carts use the thread-clock/pull schedule and phase 2, others plan/credit and phase 0). A 500-image region/mapper-stratified library sweep (370 LoROM, 125 HiROM, 5 ExHiROM; 381 NTSC / 119 PAL) completed 300 frames on all 500 images with 0 failures; this is a boot/load smoke sweep, not a pixel/audio oracle (`docs/snes-library-scan.md`). |

Why an isolated Rust core: the SNES crate has no `unko-core` or shell
dependency, exactly like `unko-nes`. Its integration guide is
`docs/snes-core.md`. ares remains the primary implementation
source because it is ISC and closest to the silicon; MesenCE remains the
compatibility oracle and must not be read while implementing the core. The
adapter crate is added only after the core has a stable CPU/bus/frame surface,
mirroring the `unko-nes` / `unko-nes-host` split.

RustySNES (<https://github.com/doublegate/RustySNES>, Apache-2.0) joins the
oracle set as a second pure-Rust implementation. It is useful for black-box
differential runs and for checking feature coverage, but it is not copied,
translated file by file, or used to generate tables without an explicit
provenance review. The MIT `w65c816` crate is a CPU cross-check oracle only.

Reference documentation: [SNESdev Wiki](https://snes.nesdev.org/wiki/SNESdev_Wiki),
[Super Famicom Development Wiki](https://wiki.superfamicom.org/) and
[awesome-snesdev](https://github.com/Scottcjn/awesome-snesdev).

Integration: implement the core in `unko-snes`, then add `unko-snes-host` with
the generic `Core` plus a SNES extension trait. Do not port Mesen code.

## Nintendo 64 — scaffold shipped

| | |
|---|---|
| Core | `unko-n64` (standalone Rust scaffold, MIT) |
| Adapter | `crates/unko-n64-host` (`Core` + `N64Adapter`) — shipped |
| Reference | ares `n64/` (ISC) and gopher64 (GPL-3.0, structural reference only) |
| Coverage | VR4300 interpreter + TLB/FPU/CP0, RSP scalar/vector subset, RDP fill/edgewalker/combiner/blender/texture/LOD/depth, VI presentation, AI DMA + resampling, MI interrupts |
| Status | boots a cartridge's IPL3 (PIF HLE) and renders/plays synthetic command streams; validates with synthetic tests. No standard cartridge image was available locally, so real-game validation is pending a user-supplied `UNKO_N64_ROM`; see `docs/n64-validation.md` |

Why ares: ISC, genuinely low-level, recompilers, 64DD/Aleck 64, and the same
framework as the other systems. gopher64 proves the Rust shape but is GPL, so
it is read-only. N64 requires Vulkan; the shell's renderer plan must account
for that before this milestone starts.

## GameCube / Wii — deferred

| | |
|---|---|
| Candidate | **Dolphin** (C++, GPL-2.0-or-later) |
| Size | 476k LOC core; 47k PowerPC/JIT; 95k video backends; 17k DSP |
| Status | deferred; not a registry entry |
| Reason | GPL-2.0+ cannot link into an MIT binary, and Dolphin is an application with no embedding ABI |

If GC/Wii is pursued, the only defensible shape is a **separate GPL process**
launched by the shell, with its own distribution and source offer — a legal and
product decision, not a core adapter. Do not plan it as a `unko-core`
implementation.

## Registry policy

1. A system may have more than one core; the host chooses by `CoreInfo.id`.
2. A core enters the registry only if its license permits distribution with
   this project (MIT/ISC/Apache-2.0/0BSD/Zlib/public domain).
3. Reference implementations are never linked, vendored, translated file by
   file, or used to generate tables.
4. Third-party notices and license texts live in `NOTICE` and `licenses/`.

## Order

1. NES — shipped and frozen as done on 2026-11-16; outstanding fixes are
   deferred to a later date. Core guide: `docs/nes-core.md`.
2. SNES — shipped standalone core with ares as the implementation source and
   the `unko-snes-host` adapter. Core guide: `docs/snes-core.md`.
3. N64 — shipped scaffold core + adapter; real-game validation and broader GPU
   coverage remain (`docs/n64-validation.md`).
4. GC/Wii — optional external Dolphin process, only if the product needs it.

## NES backends

| Core id | Crate | Role |
|---|---|---|
| `nes_accuracy_core` | `unko-nes-host` | reference-parity NES backend; links `unko-nes` |

The stable registry id remains `nes_accuracy_core` so existing save-state
filenames and trace headers keep working. The reusable core crate is
`unko-nes`; `unko-nes-host` is only the `unko_core` adapter. Select with
`--core nes_accuracy_core` in the CLI; it is also the default.
