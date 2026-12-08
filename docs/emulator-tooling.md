# Reference-emulator tooling

Host: Fedora-family Linux (immutable). Toolchains are installed in the user
Homebrew prefix, not layered into the OS.

## Installed toolchain

`brew install`:

```
cmake ninja ccache llvm lld lldb clang-format sdl2 sdl3 qt@6
vulkan-loader vulkan-headers vulkan-tools vulkan-validationlayers glslang
libusb hidapi libevdev libxkbcommon libx11 libxrandr libxi libxinerama
libxcursor libxext libxxf86vm libsm libice xorgproto mesa wayland
wayland-protocols libdecor pugixml enet miniupnpc mbedtls lzo curl ffmpeg
zstd alsa-lib dbus icu4c dotnet nasm yasm autoconf automake libtool meson
git-lfs
```

Versions at install time:

```
cmake 4.4.5          ninja 1.13.2       clang 23.1.5
gcc 16.2.1           dotnet 10.0.403    rustc/cargo 1.99.1
SDL2 2.32.74 (compat) SDL3 3.4.20        Qt 6.12.0
Vulkan 1.4.363       GTK3 3.24.52
```

Vulkan devices are visible (`vulkaninfo --summary` reports the AMD GPU).

### Symlinks added for missing Fedora devel files

```
libGLX.so     -> /usr/lib64/libGLX.so.0
libOpenGL.so  -> /usr/lib64/libOpenGL.so.0
libudev.so    -> $HOMEBREW_PREFIX/opt/systemd/lib/libudev.so
libudev.h     -> $HOMEBREW_PREFIX/opt/systemd/include/libudev.h
```

These live in `$(brew --prefix)/lib` and `include`.

## ares

```
cd refs/ares
cmake -S . -B build_headless -G Ninja \
  -DARES_BUILD_LOCAL=ON -DARES_BUILD_OPTIONAL_TARGETS=OFF \
  -DCMAKE_BUILD_TYPE=Release \
  -DCMAKE_PREFIX_PATH=$(brew --prefix) \
  -DOpenGL_GL_PREFERENCE=GLVND
ninja -C build_headless -j"$(nproc)"
```

Binary: `refs/ares/build_headless/desktop-ui/ares`.
CMake fetched the ares prebuilt dependencies into `.deps`.

## MesenCE

Mesen's default link uses static libstdc++, which Fedora's minimal image does
not ship for x86_64. Build dynamically with the system GCC:

```
cd refs/mesence
make STATICLINK=false USE_GCC=true -j"$(nproc)"
```

Binary: `refs/mesence/bin/linux-x64/Release/linux-x64/publish/Mesen`
(`MesenCore.so` is next to it).

Requires SDL2 at runtime (provided by `sdl2-compat`). The UI pins the .NET 10
SDK in `UI/global.json`; install it with `brew install dotnet@10` and build with
`DOTNET_ROOT=$(brew --prefix dotnet@10)/libexec` and that keg's `bin` first in
`PATH`.

The 2026-12-08 rebuild used Homebrew clang (the makefile default) instead:
`make STATICLINK=false CXX=clang++ CC=clang LINKOPTIONS="-fuse-ld=lld"`.
`-fuse-ld=lld` is needed because the default `/usr/bin/ld` cannot read
clang's ThinLTO objects; `STATICLINK=false` because the 64-bit
`libstdc++.a` is absent (only the 32-bit one ships with GCC 16). The binary is
otherwise identical in shape (same Homebrew `ld.so`, now with a dynamic
`libstdc++`).

## Mednafen

Mednafen 1.32.1 is unpacked at `refs/mednafen-1.32.1` (upstream tarball kept
alongside for provenance). It is a black-box peer, not linked into Unko:

```
cd refs/mednafen-1.32.1
./configure --prefix="$PWD/inst"
make -j"$(nproc)"
```

Binary: `refs/mednafen-1.32.1/src/mednafen`.

The default `snes` module is a bsnes v0.059 fork (Cx4, DSP-1/2/4, OBC1, SA-1,
S-DD1, SPC7110, SuperFX, BS-X); `-force_module snes_faust` selects the
experimental MSU1/SPC-capable core. For headless captures set
`SDL_VIDEODRIVER=dummy` and `-sound 0` (or use the `qtrecord`/movie output).

## gopher64

Submodules were initialized. Built with SDL3 + parallel-rdp:

```
cd refs/gopher64
cargo build --release
```

Binary: `refs/gopher64/target/release/gopher64`.

## RustyNES

```
cd refs/rustynes
cargo build --release
```

The workspace release build completes with the stable 1.99.1 toolchain and
produces the libretro oracle `refs/rustynes/target/release/librustynes.so`.

## RustySNES

```
cd refs/RustySNES
PKG_CONFIG_PATH=$(brew --prefix systemd)/lib/pkgconfig cargo build --release
```

Produces the libretro/harness artefacts under `refs/RustySNES/target/release`.
`libudev.pc` comes from the Homebrew `systemd` keg; without it the
`libudev-sys` build script fails.

## Dolphin

Dolphin submodules were initialized. Configuration succeeded with Qt6, SDL2,
Vulkan, FFmpeg, and libudev:

```
cd refs/dolphin
cmake -S . -B build_headless -G Ninja -DCMAKE_BUILD_TYPE=Release \
  -DCMAKE_PREFIX_PATH="$(brew --prefix);$(brew --prefix)/opt/systemd"
ninja -C build_headless -j"$(nproc)"
```

Build directory used during validation: `build_headless`.
The full build completed (`1387/1387`) and produced:

```
build_headless/Binaries/dolphin-emu
Dolphin 66df2b4
```

## Submodule status

All reference-emulator submodules are initialized recursively:

```
refs/ares       0 uninitialized
refs/dolphin    0 uninitialized
refs/gopher64   0 uninitialized
refs/mesence    0 uninitialized
refs/rustynes   0 uninitialized
```

## Headless regression commands

`unko` carries the scriptable checks used for the audit and for change
gating:

- `corpus <dir> [--frames N] [--mapper ID] [--skip N] [--limit N] [--jobs N]`
  — smoke audit; reports loaded/rendering/blank/unsupported/failed, ranks
  unsupported mapper IDs and prints failing titles. Scans run in parallel:
  the default is logical CPUs minus one so the rest of the system keeps a
  core, `--jobs 1` restores the serial behaviour and `--jobs 0` uses every
  core. Results are merged by entry index, so the output is identical for
  every job count (7,101 images at 20 frames: 5.5 min serial, 42 s with the
  default; 120 frames: 4.9 min; 240 frames: 9.8 min). A full audit under
  eight competing CPU hogs still completes in 62 s with identical totals. `--parity` makes the quantitative
  differential audit the standard run: the oracle path comes from
  `--oracle PATH` or `UNKO_ORACLE`, `--frames` defaults to 120, and every
  image is executed by both the accuracy core and the reference producer with
  per-frame video/audio/geometry hashes compared at the same index. It prints
  overall and per-mapper identical-hash percentages, a palette-independent
  geometry percentage, and the lowest-parity titles. `--min-video PCT` /
  `--min-audio PCT` turn a shortfall into a non-zero exit status, so the same
  command gates CI.
- `boundary <rom|archive> [frames]` — prints the CPU cycle and PPU
  `(scanline, dot)` at which each frame completes, for comparing the frame
  boundary with a reference capture. The cycle deltas expose divider drift;
  `frame_cycle_accounting_holds_over_a_long_run` asserts the invariant in the
  unit suite.
- `signatures <dir> [--frames N] [--mapper ID] [--check FILE]` — hashes every
  frame of every image and compares against a local manifest, reporting
  changed/new/missing titles.
- `trace <rom> --frames N --out trace.txt [--no-state] [--audio-dir DIR]` and
  `diff a.trace b.trace [--skip N] [--video]` — per-frame video/audio hashes
  and the first divergent frame for one image. `--audio-dir` also writes the
  `f32` samples of each frame as `frame-NNNN.f32` (little-endian) for
  sample-level comparison with a reference capture. `--no-state` omits the
  save-state hash so a trace can be compared with a reference capture that has
  no state; `--skip N` ignores start-up frames and `--video` compares video
  only while the audio mixers are still being aligned.
- `parity a.trace b.trace [--window N]` — quantitative parity: same-index
  video/audio match counts, the first divergence of each, and the best
  alignment over ±N frames. This distinguishes a real rendering/audio defect
  from the known one-cycle frame-origin drift.
- `cargo run -p unko-nes --features apu-trace --example apudump --
  <rom> <frame>` — prints every channel's DAC output and the mixed value for
  each CPU cycle of one frame (`cycle p1 p2 tri noise dmc mixed`), matching
  the reference oracle's `APU_TRACE=<frame>` records. The feature is off by
  default so release builds carry no trace branch.
- `trace <disk.fds> --bios disksys.rom ... [--press-start N]` — traces a raw
  FDS disk image with a user-supplied BIOS. `--press-start N` holds Start for
  12 frames from frame `N` so a licence screen can be dismissed deterministically.
  The BIOS is never bundled or committed.

### Differential oracle

`trace` emits the `# unko trace v1` format: one `frame <index> <video>
<audio> [<geometry>]` line per frame using FNV-1a-64 over the RGBA8
framebuffer, over the `f32` audio samples and, when the producer emits it,
over a palette-independent frame description. A reference emulator only needs
to emit the same records; `diff` compares them frame by frame and reports the
first divergent video, geometry or audio hash.

The geometry hash (fourth field, optional) re-maps each distinct RGBA colour
to the index of its first appearance in scanline order and hashes those
indices. Any bijective palette therefore produces the same hash, while a real
tile, attribute, sprite or emphasis difference does not. It splits oracle
disagreement into "the RGB palette tables differ" and "the emulators render
different pixels": a video mismatch with an equal geometry hash is reported as
palette-only and is not a rendering defect. Traces from references that emit
only the original two hashes still compare; geometry is skipped for them.

The RustyNES adapter used for validation is a local, uncommitted black-box
tool (the GPL reference checkout never enters the repository): it loads the
ROM with `Nes::from_rom`, calls `run_frame`, and hashes the returned RGBA8
framebuffer, the `drain_audio()` samples and the canonical colour indices with
the same constants as `unko trace`. The ares/MesenCE wrappers emit the
original two-hash format, so their runs report video and audio only.

Current local result with the canonical 2C02 palette:

| Target | Identical frames |
|---|---|
| AccuracyCoin (60 frames) | 49/60 |
| Commercial NROM title (300 frames) | 297/300 |
| *Super Mario Bros.* NROM (600 frames) | video 599/600, audio 504/600 |
| *Super Mario Bros. 3* MMC3 (300 frames) | video 70/300, audio 228/300 (best audio shift −4: 259/300) |
| *The Legend of Zelda* MMC1 (600 frames) | video 598/600, audio 28/600 |

The Zelda figure is the clearest illustration of the residual limitation: the
video track matches almost exactly, while the continuously playing music makes
each frame's audio hash sensitive to where the 44.1 kHz drain lands. SMB's
sparser track tolerates the same sub-cycle phase difference far better, so the
audio number is a property of the drain-point alignment, not of a channel
implementation defect.

Two PPU defects were found and fixed with this harness:

- `$2007` completed reads masked the address with `$2FFF`, so CHR addresses
  above `$0FFF` read the wrong byte. A title-screen copy routine reading
  `$1EC0` obtained `$02` instead of `$20`; with `& $3FFF` the copied buffer
  and the whole title screen match the reference.
- 8x8 sprites selected their pattern table with PPUCTRL bit 4 (the background
  bit) instead of bit 3, garbling every sprite when the two tables differ.

The commercial title now differs only on frames 0, 9 and 27, where the first
scanline has a handful of backdrop-vs-black pixels while the PPU is still
starting up. Skipping those frames proves the long run explicitly:

```
unko diff video.trace reference.trace --skip 28 --video
ok: 272 frames (from 28, state not compared)
```

Audio now uses the same architecture as the reference: the non-linear mixer's
per-CPU-cycle value goes through a 256-phase, 32-tap Blackman-windowed-sinc
BLEP decimator to 44.1 kHz, then the NES front-loader's 90 Hz/440 Hz
high-pass and 14 kHz low-pass sections. The trace runs at 44.1 kHz and the
first `run_frame` reports the reset's power-on frame without executing, so
frame indices line up with the reference capture.

The per-CPU-cycle channel outputs and the mixed value are now bit-identical
on the frames compared (the pulse sequencers run at the APU rate, the
triangle DAC holds its step, and the console power-on phase/warm-up window
match). The system also leaves reset on CPU cycle 8 like the reference, which
keeps every frame start within one cycle of the reference capture. Audio
sample arrays are bit-identical for the first 38 frames of a commercial title
(28,428 of 85,818 samples over 120 frames); divergence starts when the
remaining one-cycle frame-boundary difference moves the drain point. On the
NROM title, 226 of 300 frame audio hashes match and 299 of 300 video hashes
match; frame-boundary alignment is within ±1 cycle (previously ±5).
- `run <rom> --dump-ppu` / `--break <hex>` — per-frame CPU/PPU/APU state and a
  PC breakpoint.
- `run <rom> --dump-chr PATH` — writes `PATH.chr` (the active 8 KiB CHR
  window, including shared mapper CHR), `PATH.oam`, `PATH.vram` and `PATH.ram`
  after the last frame. Useful for comparing a port against the oracle.

## Test-ROM verdicts

`unko text <rom|archive> [--frames N] [--bios PATH]` runs the image headless
and prints the first nametable as text: tile 0 becomes a space, printable
tiles become their ASCII character, everything else is `?`. Suites that print
with the standard ASCII-ordered font can then be scored from a script:

```
unko text refs/rustynes/tests/roms/blargg/mmc3_test/5-MMC3.nes --frames 600
...
 Passed
```

FDS images need `--bios PATH`. `--region ntsc|pal|dendy` and
`--mmc3-alt` select the timing and MMC3 revision needed by the PAL APU and
MMC3 revision suites. Holy Mapperel uses a custom font, but its
result digits still decode (`DETAILED TEST RESULT: 0000`).

Manifests and traces are local artifacts (they derive from game content) and
are never committed.

## Second-reference capture hosts

Both references are patched to emit the same trace contract as the RustyNES
oracle (`# unko trace v1`, per-frame FNV video/audio hashes), so either can be
used as `UNKO_ORACLE`:

```
refs/refcap/mesen-refcap <rom> <frames> [raw-prefix]
refs/refcap/ares-refcap  <rom> <frames> [--system NAME]
```

- **MesenCE**: `InteropDLL` now exports `InitializeCapture`, the per-frame
  `Capture*` hash/copy functions and `CaptureSetMaximumSpeed`. The library is
  rebuilt with `make core USE_GCC=true STATICLINK=false`; the host seeds the
  default NES palette (`NesDefaultVideoFilter::GetDefaultPalette`) because a
  GUI config normally supplies it. Output is 256x240 RGBA8 plus mono f32
  audio at the configured rate; optional `raw-prefix` writes
  `<prefix>.frame.rgba` and `<prefix>.audio.f32`.
- **ares**: `desktop-ui` accepts `--frames N`, `--dump-trace PATH`,
  `--dump-frame PATH` and `--dump-audio PATH`; the wrapper runs it under
  `cage` with `WLR_BACKENDS=headless`/`pixman` and crops the Famicom
  283x242 canvas to the 256x240 viewport.

The reference palettes and audio mixers differ from RustyNES, so their hashes
are not byte-identical to the primary oracle. Use them for board behaviour,
boot/render checks, frame counts and the oracle-blind mappers, not as a
replacement for the RustyNES parity gate. The hosts live outside the
repository with the reference trees and take ROM paths only at runtime.

## AccuNES - sixth NES oracle (2026-12-08)

[AccuNES](https://github.com/ammaroussema/accunes) is a GPL-3.0 Rust NES
emulator (~200k lines) with **no `#[test]` in the repository**; its CI only
builds. It is pinned at tag `release1.8.3`, commit
`4ea351a2746cd122f4f27c6c07a35adc1eb646e4` (2026-12-08). Do not track
`master`: it and the release tags move daily. It joins ares, MesenCE,
Mednafen, RustyNES and Nestopia as the sixth NES oracle.

### Licence boundary

AccuNES is **GPL-3.0**; Unko is MIT. No AccuNES code, and no crate that links
it, may enter the Unko tree. The differential host lives outside the
repository at `~/ai/refs/accunes-trace-host`, the same arrangement as
`~/ai/refs/rustynes-trace-host`: a GPL-3.0-or-later crate with a path
dependency on `accunes` and `default-features = false`. The Unko side carries
only `tools/ares-nes-accuracy/accunes_compare.py`, which shells out to the
external binary and skips cleanly when it is absent. No GPL source, binary or
vendored copy is committed.

### Build

```sh
cd ~/ai/refs/accunes
git checkout release1.8.3
cargo build --release --lib --no-default-features   # 43 s here

cd ~/ai/refs/accunes-trace-host
cargo build --release                                # 52 s here
```

The library does **not** need the desktop stack. `winit`, `wgpu`, `gtk3`,
`cpal`, `gilrs`, `rfd`, `arboard` and the rest are behind the `desktop`
feature, used only by `src/main.rs`/`gpu.rs`/`debugger.rs`; the library modules
compile with `--no-default-features`. `build.rs` compiles the vendored
`rcheevos` C sources with `cc`, which is expected. No GUI toolkit was
installed.

### Trace host

```
accunes-trace-host <rom> --frames N --out <path> \
    [--region ntsc|pal|dendy] [--press-start N] \
    [--geometry native|sorted-rgb] [--indices-seq PATH] \
    [--frame-out PATH] [--palette-out PATH]
```

It emits the `# unko trace v1` contract (`docs/emulator-tooling.md:211`):

```
# unko trace v1
core accunes@4ea351a2746cd122f4f27c6c07a35adc1eb646e4
frames <N>
frame <index> <video:016x> <audio:016x> <geometry:016x>
```

- **video** is FNV-1a-64 over the 256x240 RGBA8 framebuffer. AccuNES stores
  `screen` as `0xAARRGGBB`, so each word is expanded to `[R, G, B, A]`, the
  same byte order as Unko's `video()`.
- **audio** is a real `f32` stream, not a sentinel. AccuNES's
  `AudioRingBuffer` is fed at 44.1 kHz from its blip mixer; the host sets the
  output, discards the 30 ms priming silence after reset, and hashes the
  samples drained at each frame boundary. The emitted stream is AccuNES's own
  drain phase and mixer, so audio hashes are not expected to be byte-identical
  to Unko's. (The emulator computes 14 kHz/440 Hz/90 Hz coefficients but does
  not apply them in `flush_audio_frame`.)
- **geometry** is FNV-1a-64 over AccuNES's native 9-bit NES colour indices
  (`emphasis << 6 | colour`, `u16` little-endian) from `ppu_out`. This is the
  hash Unko's NES trace actually emits (`hash_indices`, fed by
  `video_indices()`) and the one the RustyNES host emits. The brief's
  `hash_geometry` (sorted-RGB index remap over RGBA8) is implemented as
  `--geometry sorted-rgb` for producers that expose no native indices; it is
  not the default because it is not what Unko emits for an NES core.
- `--press-start N` holds Start for frames `N..N+12`, matching Unko's
  `press_start` semantics. AccuNES's joypad byte maps Start to bit 4 (`0x10`);
  A=0x80, B=0x40, Select=0x20, Up=0x08, Down=0x04, Left=0x02, Right=0x01.

The host drives the emulator only through the library (`Cartridge::from_bytes`,
`Emulator::new`, `set_audio_output`, `load_cartridge`, `reset`,
`core_frame_advance`, `screen`, `ppu_out`). There is no window, audio device or
network access.

### Claim verification (our run, not the README)

The README claims 147/147 AccuracyCoin and all blargg tests. On this checkout
we measured:

- **AccuracyCoin**: **146/151 catalog rows pass, 0 fail, 5 skipped, 0 unrun.**
  The five skips are the `Power On State` DRAW rows (catalog addresses below
  `$0400`), the same rows Unko's catalog reports as skipped; all 146
  non-DRAW rows pass. This matches Unko's own 146/146 non-DRAW result. It is
  *not* the README's 147/147 figure: that number is not reproduced by our
  catalog/ROM.
- **blargg** (70 `.nes` in `test-roms/`, 1200-frame budget): **39 pass, 1
  fail, 30 no machine-readable verdict.**
  - The failure is `vbl_nmi_even_odd_timing.nes`:
    `Clock is skipped too late, relative to enabling BG` / `Failed #3`.
  - Passes include `dmc_basics`, `dmc_rates`, `instr_basics`, `instr_timing`,
    every `int_*` single, `oam_read`, every `spr_hit_*` and `spr_overflow_*`,
    `timing_test`, and the `vbl_nmi_*`/`vbl_timing` suite except the failure
    above.
  - The 30 without a verdict are mostly numeric/audio singles that show only
    `$01` and never write ASCII `Passed`/`Failed` (`01.len_ctr`..`11.*`,
    `len_ctr`, `len_table`, `lin_ctr`, `irq_flag`, `irq_timing`, `sprite_ram`),
    the DMC latency/pitch/status singles, the noise/square/sweep pitch tests,
    `oam_stress`, plus `nestest` and `AccuracyCoin` (not blargg verdicts).

The self-reported claims are therefore **not** taken on trust. AccuNES is a
useful sixth opinion, but its vote is that of an emulator that fails at least
one authoritative blargg timing test.

### Adapter

```
python3 tools/ares-nes-accuracy/accunes_compare.py ROM [--frames N] \
    [--region ntsc|pal|dendy] [--press-start N] [--host PATH] [--unko PATH]
```

The host is found through `UNKO_ACCUNES_HOST` (default
`~/ai/refs/accunes-trace-host/target/release/accunes-trace-host`). The script
runs `unko trace` and the host at the same frame count and scores the two
traces with the existing `rerun_index.frame_sequence_pct` helper (geometry
frame-sequence agreement over frames 30+); video and audio hash equality are
reported as supporting evidence. When the host is absent it prints a skip
notice and exits 0, like the Rust tests that skip when `test-roms/` is absent;
`--require-host` turns that into exit 2.

On three local ROMs at 120 frames:

| ROM | geometry frame-sequence | video | audio |
|---|---:|---:|---:|
| `instr_basics.nes` | 100.0000% | 0/90 | 0/90 |
| `vbl_nmi_basics.nes` | 100.0000% | 90/90 | 0/90 |
| `01.len_ctr.nes` | 0.0000% | 0/90 | 0/90 |

The first two confirm the host emits the same colour-index geometry as Unko
(`vbl_nmi_basics` matches RGB too, i.e. the palettes coincide for that frame).

### `01.len_ctr` arbitrated four ways (2026-12-08): not a renderer defect

At absolute frame 30 (the first frame the comparison scores; the picture is
identical from frame 29 through 119) the palette RAM is identical in every producer that exposes
it (`$3F00-$3F0F` = `[15,48,48,48]` in all four background palettes), yet
the frames split 2-2:

| producer | 256x240 colour-index agreement | background block (100..103,100..103) | CHR tile 0 |
|---|---:|---:|---:|
| Unko | — | 48 (white) | `$0000-$000F` = `$FF` |
| ares | 100.0000% with Unko | 48 (white) | `$FF` |
| AccuNES | 3.5417% with Unko | 15 (black) | `$00` |
| MesenCE | 100.0000% with AccuNES | 15 (black) | `$00` |

The tiles the ROM actually writes are byte-identical in all four engines
(tiles 32/$0200 and 36/48/49 at $0240/$0300/$0310), so the glyph row and the
left-8 backdrop columns agree pixel for pixel (block `(16..19,40..43)` is the
same in all four). The only used tile that differs is **tile 0**, and the ROM
never writes it: the lowest CHR address it stores to is `$0200` (tile 32),
so `$0000-$01FF` is never touched (verified from `UNKO_PPU_WRITE_LOG`). Tile 0 fills every
background cell outside the status row, so the power-on fill byte alone picks
the background colour:

- **Unko** (`crates/unko-nes/src/cart.rs`) and **ares**
  (`Interface::load` -> `Memory::allocate(..., 0xff)`) seed CHR RAM `$FF`;
  tile 0 is colour 3 and renders white.
- **AccuNES** (`chr_ram: vec![0u8; ...]`) and **MesenCE** seed it `$00`; tile
  0 is blank and falls through to the `$3F00` backdrop, colour 15, black.

CHR RAM has no hardware-defined power-on contents, so **neither fill is a PPU
defect**; the two conventions are simply different. Unko's `$FF` is the
deliberate, measured choice that fixes the Super Pitfall CHR-RAM dependency
(41.49 -> 99.96, `docs/accuracy-status.md`); switching it to `$00` to make this
one ROM agree would regress that class. A zeroed loader, and therefore both
`$00` oracles, produce the test's intended white-on-black `$01`.

**Oracle caveat.** On any ROM whose picture depends on undefined power-on
CHR-RAM (a displayed tile the ROM never writes), AccuNES's geometry vote is
not evidence of an Unko defect: it implements the `$00` convention while Unko
and ares implement `$FF`. MesenCE carries the same caveat. Discount the
geometry column for that class instead of changing Unko's fill.

## Build status summary

| Emulator | Revision | Status | Binary |
|---|---|---|---|
| ares | `99a40a4` + local hooks `997e05c` | built | `refs/ares/build_headless/desktop-ui/ares` |
| Dolphin | `66df2b4e18` | built | `build_headless/Binaries/dolphin-emu` |
| gopher64 | `5c6aacc` | built | `refs/gopher64/target/release/gopher64` |
| Mednafen | 1.32.1 | built | `refs/mednafen-1.32.1/src/mednafen` |
| MesenCE | `7756516` | built | `refs/mesence/bin/linux-x64/Release/linux-x64/publish/Mesen` |
| RustyNES | `b150717` | built | `refs/rustynes/target/release/librustynes.so` |
| AccuNES | `4ea351a2` | built (library; desktop features off) | `refs/accunes-trace-host/target/release/accunes-trace-host` |
| RustySNES | `c58065e` | built | `refs/RustySNES/target/release` |
| TriCNES | `c4f13fc` | source only (C#/.NET Framework) | `refs/tricnes` |

### Oracle refresh 2026-12-08

| Oracle | Before | After | What moved |
|---|---|---|---|
| ares | `5c989a5` (2026-11-22) | `99a40a4` (2026-12-02) | 16 upstream commits. One SNES change: `99a40a4 sfc: IRQ and HDMA request timing corrections`. The rest are PS1, arcade (Konami GV) and macOS. `git log 5c989a5..99a40a4 -- ares/fc/` is empty; the `ares/component/` changes are Konami GV SCSI/flash/eeprom only. |
| ares local hooks | 61 modified files, uncommitted | commit `997e05c` on branch `local/capture-hooks`, parent `99a40a4` | working tree clean; the next upstream update is a rebase |
| MesenCE | `a8e5d02` | `7756516` | one commit, Linux Alpine/musl build fix (`Lua/usocket.c`, `Utilities/CRC32.cpp`); no emulation change |
| RustySNES | `9f7a1d7` | `c58065e` | one commit, CI/reviewer scripts only; no crate change |
| FCEUX | 2.8.0 | 2.8.0 | already current: upstream `v2.8.0` released 2026-11-21 |
| Mednafen | 1.32.1 | 1.32.1 | already current: upstream 1.32.1 released 2024-04-05 |
| Nestopia UE (oracle = libretro core) | libretro `d613c2c` = `2.0.0` | libretro `d613c2c` = `2.0.0`, rebuilt bit-identical | The Homebrew `nestopia` GUI (1.53.2) is **not the oracle** and cannot produce a frame dump. The oracle is the libretro core at `refs/nestopia-libretro`, commit `d613c2c`, `NST_VERSION "2.0.0"`; the fork has no tags and tracks HEAD, so the pinned commit is the reproducibility anchor (see below) |

**ares hook reconciliation.** The 61-file local capture/telemetry patch (2,734
added lines) was re-applied onto `99a40a4` with a three-way apply. Only
`ares/sfc/cpu/timing.cpp` conflicted; `cpu.hpp`, `dma.cpp`, `irq.cpp` and
`desktop-ui/program/program.cpp` merged because the hooks sit in different
functions from upstream's edits. The added-line multiset before and after is
identical (2,734 lines both, no line only in the old or only in the new), and
every upstream line is still present: `hdmaRequested()`, the
`status.dmaTransferring` window in `dmaRun()`, the `else step(8 - dmaCounter())`
and `else if(!dmaEnable()) status.dmaActive = 0` branches, and the rewritten
`irqPoll()` V/H windows plus the removal of the old last-dot guard. **No hook
was dropped and no timing line was reverted.** In `timing.cpp` the HDMA-cost
capture (`hc0`/`hv`/`hm`/`hph`/`hwait`) still opens the `if(hdmaEnable())` block and
the `ARES_HDMA_COST` write still follows the post-step; upstream's new branches
now sit between them unchanged.

**Evidence.**

- **NES is bit-identical.** Kirby's Adventure (USA), Castlevania III -
  Dracula's Curse (USA) and Mega Man 2 (USA) (Virtual Console) — all ledger
  rows — at 120 frames: the per-frame video hash and geometry (index-pixel)
  hash are equal for all 120 frames, and `frame.raw.idxseq` (all frames) and
  the last `frame.raw` are byte-identical between `ares-pre-update` and the
  new binary. The trace's audio column is **not** comparable: it hashes the
  host-resampled stream, which differs between two runs of the same binary
  (measured three times), so it is not evidence either way. `run_nes.py`
  scores the geometry column, not the audio column.
- **SNES capture contract.** NTSC `test_hdma.smc`, 120 frames:
  `frame.raw` 545,952 B = 564x242x4, `audio.f32` 511,856 B (120 frames at
  32,040 Hz stereo f32 is 511,797 B; the difference is the final partial
  buffer), 120 trace lines, `frame.raw.idx`/`.idxseq` written, exit 0.
  `ARES_RAW_AUDIO` writes a byte-identical `i16` stream on repeat runs. PAL
  (`90 Minutes - European Prime Goal`, `ARES_REGION=PAL`): `frame.raw`
  649,728 B = 564x288x4, `audio.f32` 614,320 B. `ARES_REGION` changes every
  frame hash (NTSC vs forced PAL control: 120/120).
- **SNES delta is one frame in 1,800.** 11 commercial titles spanning the score
  bands (100.000 down to 61.422, plus one PAL) and 4 HDMA/IRQ test ROMs at 120
  frames: **0** video-hash and **0** geometry-hash changes, and
  `ARES_RAW_AUDIO` byte-identical on all 15. Extended to 600 frames on 7
  HDMA/DMA/IRQ test ROMs: one frame moved, `test_mdrhdma.sfc` frame 5,
  reproducible on repeat runs of each binary; 0 frames elsewhere and raw DSP
  audio identical. No measured title moved, so the 4432-row SNES ledger does
  not need a forced re-measure; a re-measure is warranted only for a title
  that reaches concurrent-DMA/HDMA behaviour inside its 120-frame window.
- **MesenCE.** Rebuilt (clang, `STATICLINK=false`, `-fuse-ld=lld` — the
  64-bit static `libstdc++.a` is not installed on this host). The capture
  shape is unchanged: `frame.raw.idxseq` 20 x 122,880 B, `frame.raw.idx`,
  `trace.txt`, `info.txt`. Old and new binaries agree on 18 of 19 aligned
  absolute frames; the one (frame 6) also differs between two runs of the new
  binary, i.e. boot nondeterminism, not the commit. Only NES images capture:
  the Lua script is 256x240, so a SNES image (224 lines) aborts the callback.
- **RustySNES.** `vram_dump`/`port_clock` rebuilt; VRAM/ARAM/WRAM/CGRAM/
  framebuffer/DSP dumps and the port trace are produced.
- **Nestopia UE: the capture core was already 2.0.0 (2026-12-08).** The
  premise that the harness runs a 1.53.2 core is wrong. The 0ldsk00l/nestopia
  `2.0.0` tag (`7b5c87d8`, 2026-09-13) is the **legacy win32 release**: it has
  no `libretro/` directory, and its README says the core moved to
  `gitlab.com/jgemu/nestopia` and is no longer maintained there. The 1.53.2 tag
  has no `libretro/` either (`b997300 Remove unmaintained codepaths` deleted
  it). The harness has never used 0ldsk00l: `nestopia-capture.sh` dlopens the
  **libretro fork** `github.com/libretro/nestopia`, which has no release tags.
  Its HEAD `d613c2c` (2026-11-30) defines `NST_VERSION "2.0.0"` (bumped at
  `224713b`), so `retro_get_system_info` reports `2.0.0 d613c2c`. The Homebrew
  `nestopia` GUI bottle is 1.53.2 and is **not the oracle**: it has no
  frame-dump interface, so the harness never runs it. The fork publishes **no
  release tags** and tracks HEAD, so the pinned commit `d613c2c` is the
  reproducibility anchor — a later `git pull && make` moves the core and must be
  re-pinned and re-checked. Rebuilding `d613c2c` from a clean clone produced a
  **bit-identical** core (`sha256 00b8fc17…`), so the 2026-12-07 arbitration
  already ran on 2.0.0.
- **Build recipe (2.0.0 and the 1.53.2 comparison core).** `git clone
  https://github.com/libretro/nestopia /var/home/Lordra/ai/refs/nestopia-libretro`
  then `TMPDIR=/var/tmp make -C …/nestopia-libretro/libretro -j2` →
  `…/libretro/nestopia_libretro.so`. The last commit that reports 1.53.2 is
  `843360d` (parent of `53775a1`, which bumped to 1.54.0); it is built the same
  way in a worktree at `refs/nestopia-libretro-1.53.2`. `nestopia-capture.sh`
  now defaults to the 2.0.0 core and honours `NESTOPIA_CORE`; the `/tmp/opencode`
  path is gone.
- **libretro ABI 1.53.2 → 2.0.0: no driver change needed.** Three
  `GET_VARIABLE` keys were added (`nestopia_audio_filter`,
  `nestopia_dmc_pop_reducer`, `nestopia_force_system` — all audio/system) and
  none removed; all eight keys the driver sets remain (raw palette, no NTSC
  filter, zero overscan, uncorrected aspect, no crosshair). The pixel format is
  still `RETRO_PIXEL_FORMAT_XRGB8888` and `retro_run` still emits one frame per
  call. The only other change is savestate-footer parsing, which the driver
  never exercises. `frame.raw.idxseq` is still 14,745,600 B for 120 frames
  (120 × 256 × 240 × 2) and `trace.txt` keeps its 3-line header, so the existing
  index scoring applies unchanged.
- **Capture delta 1.53.2 vs 2.0.0 (120 frames).** Three-title control —
  City Connection (PAL), Racket Attack (PAL) and Super Mario Bros. (World) —
  is byte-identical (0/120 differing frames each). Over the full 11-row
  arbitration set six titles are identical and five differ: Felix the Cat
  frames 20–22, Kick Off frames 4/9/11, Wrath of the Black Manta 16 frames
  (4,5,26,27,30,31,34,35,38,39,40,41,89,90,106,107), Star Trek 95 frames
  (25–119) and **Ice Hockey 114 frames (6–119)**. The score moves only where
  the difference is inside the scored window and the PAL mask: Ice Hockey
  unko/Nestopia **92.7281 → 100.0000**. Felix/Kick Off differ only before
  frame 30 and Wrath only outside the mask, so they stay 100.0000.
- **Arbitration re-check on 2.0.0 (2026-12-08).** Re-measured the 11 rows that
  carry `arbitration.nestopia` with the same metric (frames 30–119, global ±8,
  PAL mask x 2..253/y 1..239, 9-bit index). Ten reproduce the ledger exactly
  (seven PAL `unko-wins` rows 100.0000; Kick Off 100.0000; Felix 100.0000;
  Racket Attack 98.9560). Star Trek re-measures **99.8405**, matching the
  2026-12-07 prose, not the ledger's `nestopia: 99.8489`. **No verdict
  changes:** every `unko-wins` row still has two engines ≥ 99.9, Racket Attack
  stays `unresolved` (98.9560), and Star Trek stays `unko-wins` on ares +
  Mednafen. The ledger is not edited; the only proposed change is Star Trek's
  `nestopia` value (99.8489 → 99.8405). Note that Ice Hockey's `unko-wins`
  verdict depends on 2.0.0: on the 1.53.2 core it would score 92.7281 and the
  row would stay below 100.


## ROM metadata and provenance

The repository contains no references to third-party ROM catalog providers and
distributes no ROM metadata. A local mapper audit may use catalog `.dat` files
and a licensed ROM library; those live outside the repository, are never
committed, and are not part of any build, test or published artifact. The
audit output recorded in `docs/accuracy-status.md` describes results only
(mapper IDs, counts), not the external paths.
