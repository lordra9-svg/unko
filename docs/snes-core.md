# Using the SNES core (`unko-snes`) in your own emulator

`unko-snes` is a standalone, MIT-licensed Super Nintendo / Super Famicom core.
It has no dependency on `unko-core`, `unko-app` or any other Unko crate, so it
can be the backend of an independent emulator.

```text
your frontend ──► unko-snes (this crate)
              └► (optional) unko-snes-api + unko-snes-host ──► unko-core
```

`unko-snes-api` / `unko-snes-host` add Unko's system-generic `Core` adapter;
they are not needed for direct embedders. The core owns no window, audio
device, input backend or file paths.

## Add the dependency

```toml
[dependencies]
unko-snes = { git = "https://github.com/lordra9-svg/unko", branch = "main" }
```

The public surface is documented with `cargo doc -p unko-snes --open`.

## Boot sequence

The SNES needs the 64-byte S-SMP IPL ROM. It is user-supplied firmware and is
never bundled. Install it (and any coprocessor firmware) **before reset**:

```rust
use unko_snes::{Cartridge, Snes};

let rom = std::fs::read("game.sfc")?;
let ipl: [u8; 64] = std::fs::read("ipl.rom")?.try_into().unwrap();

let cart = Cartridge::from_bytes(&rom)?;   // strips a copier header, detects LoROM/HiROM
let mut snes = Snes::new(cart);
snes.set_ipl(ipl);

// Optional firmware for carts that need it:
// snes.set_cx4_firmware(&cx4_rom)?;        // CX4 / Mega Man X2-X3
// snes.set_dsp1_firmware(&dsp_rom)?;       // NEC DSP-1/2/3/4

snes.reset();
```

`Cartridge::from_bytes_lenient` is available for images with an unusual or
missing header; prefer `from_bytes` for normal dumps. `rom.header()` exposes
title, mapping, region, checksum and SRAM size.

## Frame loop

The PPU is dot/scanline driven and raises `frame_ready()` when a frame has been
composited:

```rust
loop {
    while !snes.ppu.frame_ready() {
        snes.step();                       // one S-CPU step (bus access granularity)
    }

    let width  = snes.ppu.frame_width();   // 256, or 512 in hi-res modes
    let height = snes.ppu.frame_height();  // 224/240, doubled when interlaced
    let rgba   = snes.ppu.frame_buffer();  // RGBA8888, width*height*4

    let mut audio = Vec::with_capacity(1_200);
    for (left, right) in snes.apu.drain_samples() { // native 32_040 Hz stereo i16
        audio.push(f32::from(left) / 32_768.0);
        audio.push(f32::from(right) / 32_768.0);
    }
    snes.ppu.acknowledge_frame();

    // present / play
}
```

- `step()` returns the master clocks consumed by that S-CPU step. A frame is
  roughly 357k master clocks on NTSC.
- `run_cycles(max_cycles, max_instructions)` is a convenience loop; it stops
  early on `STP`.
- The frame geometry can change per frame (hi-res, interlace, overscan), so
  query `frame_width()`/`frame_height()` each time.
- The S-DSP produces native 32,040 Hz stereo; resampling is the host's job
  (the Unko adapter reports the native rate and does not resample).

## Region and timing

Timing is taken from the cartridge header's region (NTSC/PAL). There is no
`set_region` override: a cartridge runs in the region it declares. `Snes`
exposes `clock`, PPU line/dot counters and DMA/HDMA state for debuggers.

## Input

Controller state uses the `$4218-$421F` auto-poll bit order
(`unko_snes::io::button`):

| Bit | Button | Bit | Button |
|---:|---|---:|---|
| 15 | B | 7 | A |
| 14 | Y | 6 | X |
| 13 | Select | 5 | L |
| 12 | Start | 4 | R |
| 11 | Up | 9 | Left |
| 10 | Down | 8 | Right |

Physical ports 0 and 1 are Controller Port 1 (`$4016`) and Controller Port 2
(`$4017`). Use `set_joypad(port, bits)` / `joypad(port)` for standard pads;
this is also the path the generic `unko_core::Core::set_input` adapter uses.
A standard `Gamepad` leaves the port D1/data2 line unconnected, so the console
reads it low: with no multitap attached, `$421C-$421F` (JOY3/JOY4) and the
serial `$4016/$4017` data2 bits are `$0000`/0. A `SuperMultitap` drives
data2 instead, feeding JOY3 or JOY4 as described below.

Select a port device with `set_port_device(port, device)` and query it with
`port_device(port)`. `PortDevice` is `Gamepad` (the default),
`SuperMultitap`, `Mouse` or `SuperScope`. Changing the device resets that
port's serial runtime state while keeping host-held inputs. The `Snes` methods
forward to the same API on `CpuIo` for standalone core users.

### Super Multitap

Attach `PortDevice::SuperMultitap` to either physical port. The multitap
occupies that port and provides four internal standard gamepads through
`set_multitap_joypad(port, slot, bits)` (`slot` 0..=3). While the latch is
high the port reports the multitap detection signature `0b10` (data1 low,
data2 high). Which pair is visible depends on the port's iobit:

- iobit high (WRIO bit 6 for port 1, bit 7 for port 2; the `$4201` power-on
  value is `$FF`, so it starts high) selects slots 0 and 1 on data1/data2;
- iobit low selects slots 2 and 3.

Serial reads clock both visible internal pads at once. During auto-poll the
selected pair feeds `JOY1`/`JOY3` when the multitap is on port 1, or
`JOY2`/`JOY4` when it is on port 2.

### SNES Mouse

Attach `PortDevice::Mouse`. `set_mouse(port, dx, dy, left, right)` adds signed
motion since the previous latch (`dx` positive right, `dy` positive down)
and sets the two buttons. Motion accumulates until a latch edge consumes it.
`set_mouse_sensitivity(port, sensitivity)` selects `MouseSensitivity::Slow`
(1x), `Normal` (1.5x) or `Fast` (2x); the mouse powers on at `Slow`, and
reading the port while the latch is high cycles Slow -> Normal -> Fast -> Slow
while returning 0 on both data lines.

Each serial report is 32 bits, MSB first:

| Bits | Field |
|---:|---|
| 0-7 | zero |
| 8 | right button |
| 9 | left button |
| 10-11 | sensitivity (0 slow, 1 normal, 2 fast) |
| 12-14 | zero |
| 15 | 1 (signature) |
| 16 + 17-23 | Y direction (0 down, 1 up) + 7-bit magnitude |
| 24 + 25-31 | X direction (0 right, 1 left) + 7-bit magnitude |

Magnitudes are clamped to 127 after sensitivity scaling, and zero displacement
reports direction 0. After the 32nd bit the data line stays high. Auto-poll
only reads the first 16 bits (buttons, sensitivity and signature); movement
requires serial reads after a latch. The mouse only drives data1, so data2 is
low.

### Super Scope

Attach `PortDevice::SuperScope` and set its crosshair and buttons with
`set_super_scope(port, SuperScopeInput)`, or individually with
`set_super_scope_position(port, x, y)`, `set_super_scope_trigger`,
`set_super_scope_cursor`, `set_super_scope_pause` and
`set_super_scope_turbo`. The default position is the centre of the
non-overscan screen (128, 120); coordinates are screen pixels with X right and
Y down, clamped to -16..=272 by -16..=256.

The serial report shifts out eight meaningful bits followed by ones:

| Bit | Field |
|---:|---|
| 0 | trigger value AND NOT offscreen |
| 1 | cursor (level sensitive) |
| 2 | turbo switch state (toggles on each rising edge) |
| 3 | pause edge (one report per press) |
| 4-5 | 0 |
| 6 | offscreen (`x < 0 \|\| x >= 256 \|\| y < 0 \|\| y >= vdisp`) |
| 7 | 0 (noise bit) |

The trigger is edge sensitive unless turbo is active, in which case it is
level sensitive. Auto-poll receives the eight bits followed by eight ones,
filling `JOY1` or `JOY2` according to the physical port; `JOY3`/`JOY4`
remain zero.

The light sensor is modelled from the PPU raster counters while the machine
steps. On Controller Port 2 (index 1; WRIO bit 7), the beam crossing the
crosshair at `line * 1364 + (x + 24) * 4` strobes iobit and latches the PPU
counters when WRIO bit 7 was high, exactly as the `$4201` falling edge does
for hardware light guns. As in ares, the model reads the raster counters
regardless of forced blank, and the overscan `SETINI` bit changes the
offscreen cutoff through `vdisp` (225 or 240 lines). A Super Scope on port 1
does not latch the PPU counters; there only its serial report and iobit state
are provided.

All three peripheral protocols are implemented as synthetic, unit-tested
device models from public documentation and ares behaviour. No game ROM or
hardware capture has been used to validate them, so they remain outside the
pixel-gate accuracy claims.

### Desktop app mapping

The Unko desktop shell exposes these devices in Settings -> Controllers for
the two SNES physical ports and passes them through `SnesAdapter`/`Player`:

- standard gamepads keep the existing keyboard/gamepad mapping on ports 0/1
  and the `Core::set_input` path;
- the app translates its logical NES-layout mask (A/B/Select/Start/D-pad) to
  the SNES auto-poll layout for standard gamepads and Super Multitap slots;
  logical bits without a host binding are ignored, so SNES X/Y/L/R are unbound
  in the current desktop UI;
- Super Multitap slots 0-3 receive the four logical players (keyboard port
  selection plus gamepads 1-4); with a Super Multitap on both physical ports
  each reads the same four logical players and is gated by its own physical
  port;
- SNES Mouse uses relative pointer motion and left/right buttons inside the
  viewport with the Slow/Normal/Fast sensitivity setting (default Slow);
- Super Scope maps the pointer to the 256x224 display (clamped), left click
  is the trigger, right click the cursor button, Enter or gamepad Start is
  Pause and Shift or gamepad Select toggles Turbo.

Only the active device on a port receives input, and switching devices resets
that device's host-held input. This frontend wiring is covered by synthetic
unit tests only, matching the core device models above.

## Audio and media

- `apu.drain_samples()` yields `(i16, i16)` stereo pairs from the S-DSP.
- `load_bsx_pack`, `set_msu1_data`, `set_msu1_track` and
  `drain_msu1_samples()` cover Satellaview packs and MSU1 streaming audio.
- `set_sufami_turbo_slot(slot, rom, ram)` populates the two Sufami Turbo slots.

## Save states and SRAM

- `save_state() -> Vec<u8>` writes the versioned `SNES` format
  (`SAVE_STATE_MAGIC`, `SAVE_STATE_VERSION`). The layout is not a stable
  cross-version file format. Save states include each controller port's
  attached device, host inputs and mutable peripheral state (multitap pair
  selectors, mouse report/latch state and Super Scope edge/latch/beam state);
  reset preserves attached devices and host-held inputs while clearing their
  serial runtime state.
- `load_state(&bytes)` validates the magic/version, WRAM/SRAM sizes and nested
  memory lengths. It rejects blobs larger than 64 MiB and decodes `bincode`
  with fixint encoding and a 64 MiB limit, so a malformed length cannot
  allocate without bound.
- `snapshot()`/`restore(&SnesState)` work with the structured state if you want
  to inspect or store it yourself.
- Battery SRAM lives on the cartridge: `snes.cart.sram()` and
  `snes.cart.load_sram(bytes)`. Persist it next to the ROM.

Treat save states as untrusted input: only load files you created or trust.

## Coprocessors and firmware

Implemented: SuperFX (GSU), SA-1, S-DD1, SPC7110 (+EXSPC7110), CX4, NEC
DSP-1/2/3/4, OBC1, MSU1, Sharp S-RTC, ST018 (ARMv3), the BS-X/Satellaview
memory controller and the two-slot Sufami Turbo base cartridge.

Firmware is user-supplied and never bundled: `set_ipl`, `set_cx4_firmware`,
`set_dsp1_firmware`, `load_st018_firmware`/`load_st018_data_rom`,
`load_bsx_pack`. A cart whose firmware is missing runs the base console. The
ST018 image is the 160 KiB `st018.rom` (or the split program/data images); the
BS-X retail image is itself the 1 MiB base-cartridge BIOS, so it is passed as
the ROM and needs no separate BIOS path. A BS Memory Pack is optional and
attached with `load_bsx_pack`.

Validation scope: the ST018 path renders `Hayazashi Nidan Morita Shougi 2
(Japan)` at 100.000% video and audio against ares over 120 frames with the
user-supplied `st018.rom` (and the fully drawn frame 100 of the MesenCE
reference capture is pixel-identical to our frame 103 at vertical offset 7).
The BS-X path matches the No-Intro Rev 1 `BS-X - Sore wa Namae o Nusumareta
Machi no Monogatari (Japan)` image at 100.0% video and audio in the 600-frame
ares run, with all 600/600 per-frame 256x224 RGBA crop hashes matching; its
120-frame row is 100.0/100.0 with both frames uniform-equal. Limits: live Satellaview
broadcast/server data and retail BS Memory Pack images are not validated, and
firmware remains user-supplied. `Hayazashi Nidan Morita Shougi (Japan)` is
cartridge type `$F6` (ST011, not ST018); `Shodan Morita Shougi (Japan)` is a
plain `$02` cart. See `docs/snes-accuracy-divergences.md` and
`docs/accuracy-status.md`.

## Determinism and testing

The core is deterministic: no wall-clock reads in emulation paths, no threads
in core code, and every coprocessor is stepped from explicit master-clock
credit. The `CPU_TRACE_LOG` environment variable can emit a PC trace for
debugging but does not affect emulation.

Validation kept in the repository:

- `cargo test -p unko-snes` (272 unit tests) and the integration tests under
  `crates/unko-snes/tests/` (CPU, SPC700, oracle differential tests);
- pixel gates against a calibrated ares oracle: Super Mario World 600/600
  presents, five reference titles 1200/1200, Mega Man X3 / Star Fox
  10000/10000, Mega Man X2 9996/10000 with torn presents proved;
- 600-frame audio gates: all seven reference titles bit-exact in the default
  configuration (see the root `README.md`);
- 212-entry test-ROM baseline;
- 500-image region/mapper-stratified No-Intro boot sweep (370 LoROM, 125
  HiROM, 5 ExHiROM; 381 NTSC / 119 PAL) at 300 frames per image with 0
  failures, recorded in `docs/snes-library-scan.md`.

Tests needing copyrighted ROMs are `#[ignore]` and read paths from environment
variables (`UNKO_SNES_ROM`, `UNKO_SNES_IPL`, `UNKO_SNES_CX4`,
`UNKO_SNES_FRAMES`, `UNKO_SNES_OUT`). See
`crates/unko-app/src/player.rs` for the gate harness and
`docs/test-rom-inventory.md` for the inventory.

## Using the Unko `Core` adapter (optional)

```rust
let core: Box<dyn unko_core::Core> = unko_snes_host::factory();
```

`unko-snes-host` implements `unko_core::Core` and `unko-snes-api::SnesCore`,
applies firmware via `SnesCore::set_firmware(kind, bytes)` before `load`, and
drains native-rate stereo audio. Direct embedders do not need it.

## Licence and provenance

MIT. ares `sfc/` (ISC) is the primary implementation source; MesenCE (GPL-3.0)
and RustySNES (Apache-2.0) are black-box oracles only. See `NOTICE`,
`licenses/ares-LICENSE.txt`, `crates/unko-snes/PROVENANCE.md` and
`docs/snes-accuracy-divergences.md`.
