# SNES oracle toolkit

Headless capture and comparison helpers for `unko-snes`. The primary oracle is
the locally built ares (patched for capture); RustySNES is the second oracle,
and Mednafen's accurate `snes` module is a third, RGB-only oracle.

## Oracles

| Oracle | Binary | What it gives |
|---|---|---|
| ares | `refs/ares/build_headless/desktop-ui/ares` | per-frame hash trace, last RGBA8 frame, full native-rate stereo PCM |
| RustySNES | `refs/RustySNES/target/release/{vram_dump,port_clock}` | VRAM/ARAM/WRAM/CGRAM/framebuffer dump, S-SMP/port traces |
| Mednafen (`snes` module) | `mednafen` 1.32.1 | lossless PNG recording of every rendered frame, recorded at **2x** the displayed picture; RGB only, no palette indices |

Pinned revisions (2026-12-08): ares `99a40a4` plus the local capture-hook
commit `997e05c` on branch `local/capture-hooks`; RustySNES `c58065e`. The
reconciliation and the old-vs-new evidence are in
`docs/emulator-tooling.md`, "Oracle refresh 2026-12-08".

### FPGA / hardware references (behavioural only)

The MiSTer SNES core and its Analogue Pocket port are **cycle-level hardware
implementations** of the 65C816, S-PPU, S-SMP, S-DSP and most coprocessors.
They are a third kind of reference: they answer "what does the hardware do at
this dot/cycle" when the software oracles disagree or when ares is ambiguous.
They are GPL-3.0 HDL and are **not** a code source for this MIT crate: use them
to confirm a timing/question, then write the Rust behaviour from the observed
contract, never by translation.

| Reference | Checkout | What it gives |
|---|---|---|
| MiSTer `SNES_MiSTer` | `refs/mister-snes` (GPL-3.0) | full RTL: `rtl/CPU.vhd`, `rtl/PPU.vhd`, `rtl/SMP.vhd`, `rtl/DSP.vhd`, `rtl/chip/` coprocessors |
| `srg320/SNES_MiSTer` | `refs/mister-snes-dev` (GPL-3.0) | the author's development repository (often ahead of the MiSTer-devel integration) |
| openfpga `openfpga-SNES` | `refs/openfpga-snes` (GPL-3.0) | Analogue Pocket port of the same RTL family |

The ares build in `refs/ares` carries local capture patches:

- `--frames N`, `--dump-trace path`, `--dump-frame path`, `--dump-audio path`
- `ARES_AUDIO_RATE=32040` forces the audio stream to the S-DSP's native rate,
  and `--dump-audio` writes the **whole** run's stereo samples as interleaved
  `f32` (`L,R,...`). The native rate is **32,040 Hz**, not 32,000: ares'
  `apuFrequency = 32040 * 768 = 24,606,720`, and one S-DSP sample is 768 of
  those clocks. Using 32,000 leaves the host resampler active and produces a
  structurally different (filtered) stream.
- `ARES_RAW_AUDIO=<path>` captures the S-DSP's **pre-resampler** output as
  interleaved `i16` (`L,R,...`) from `DSP::sample`, which is the bit-exact
  reference for PCM comparison.
- `ARES_REGION=PAL|NTSC` forces the console region. ares normally picks it from
  the mia game database, which has no entry for homebrew/test images; the forced
  name is `[Nintendo] Super Famicom (PAL)`. PAL capture dumps a 564x288 frame.
  Callers that compare canvases must pin the region: `ares-capture.sh` is
  shared with the NES harness and cannot infer a video region from the ROM, so
  it only validates that a set value is `NTSC` or `PAL`.
- `ARES_SKIP_POWERON=1` drops the capture's first callback. The hook still
  exists in the local ares build, but the SNES accuracy runner no longer sets
  it: the first callback matches unko frame 0 at 100.000% (verified 2026-12-15,
  Gokinjo Boukentai at `FRAMES=1`). With the DMA frame-boundary overrun fixed
  in `8a4df685` and no skip, Yam Yam also matches at 100.000% at 120 frames;
  the old note that the headless build records one frame ahead of ours, or
  that a fade differs by one brightness step, is superseded. Leave
  `ARES_SKIP_POWERON` unset for SNES captures; the NES harness alignment has
  not been re-validated on this rule.
- `ARES_CAPTURE_LOG=<path>` appends one line per captured present (index,
  master clock, geometry) for diagnosing capture timing.

Rebuild it with:

```sh
cd refs/ares/build_headless && ninja desktop-ui
```

(`ninja ares` only rebuilds the core library; `desktop-ui` is the app target.)

If CMake regeneration fails after a Homebrew upgrade, the cache references
deleted `Cellar/<pkg>/<version>` paths. Re-point them at the current versions
(a symlink such as `Cellar/dbus/1.16.2_1 -> Cellar/dbus/1.16.4` is enough).
On 2026-12-08 the only stale path was `Cellar/libxkbcommon/1.13.2`;
`1.13.2 -> 1.13.3` was enough to regenerate and rebuild.

The hooks are no longer an uncommitted working tree. Since 2026-12-08 they are
commit `997e05c` on branch `local/capture-hooks`, whose parent is upstream
`99a40a4`. Updating ares is now `git fetch && git rebase origin/HEAD` on that
branch; `git rebase --skip`-style hook loss is the thing to watch, so re-run
the evidence in `docs/emulator-tooling.md` ("Oracle refresh 2026-12-08") after
any future upstream move.

## Capture

```sh
# ares: <outdir>/frame.raw (RGBA8 564x242 NTSC / 564x288 PAL),
#        audio.f32 (stereo f32 at the native S-DSP rate), trace.txt
tools/snes-oracle/ares-capture.sh ROM.sfc 602 /tmp/ares-cap

# PAL: ares selects the region from its game database, so force it here. The
# local build accepts ARES_REGION=PAL (an oracle-only hook).
ARES_REGION=PAL tools/snes-oracle/ares-capture.sh ROM.sfc 602 /tmp/ares-cap-pal

# ours: <outdir>/frame.raw (RGBA8 256x224), audio.f32 (stereo f32 @ 32 kHz)
IPL=.../ipl.rom tools/snes-oracle/ours-capture.sh ROM.sfc 600 /tmp/ours-cap
```

ares' internal frame counter starts two vblanks later than ours, so capture
ares at `N` and ours at `N - 2` (or compare a static screen).

### What a finished capture looks like

`ares-capture.sh` waits for the patched build's own `_Exit(0)`; for a build
that does not exit it waits for the *exact* byte size of a complete index
stream, never for the size to merely stop changing. When either signal says the
run is over, `ares_capture.py` checks the directory and the script exits non-zero
rather than hand back a short stream:

| file | complete shape |
| --- | --- |
| `trace.txt` | header `frames N` with N equal to the request, then N `frame i ...` lines numbered 0..N-1 |
| `frame.raw` | RGBA8 over the captured window: a positive multiple of 4 bytes |
| `frame.raw.idx` | the last frame's u16 indices: `frame.raw` size / 2 bytes |
| `frame.raw.idxseq` | all frames' u16 indices: `frame.raw` size / 2 × N bytes |

A truncated `frame.raw.idxseq` is a different capture of the same ROM at the
same frame count, so it is rejected instead of scored. The script also deletes
every artifact it writes (`.idx`, `.idxseq`, `.rawidx`, audio) before it starts,
so a file left by an earlier run in the same directory cannot be mistaken for
this run's output.

### Pin the region

Callers that compare canvases must pin `ARES_REGION` (the SNES accuracy
runner does, from the cartridge header). Ares otherwise asks the mia database,
which has no entry for homebrew, betas, protos and unlicensed images. For a
given ROM and frame count the region can change the picture completely: Ardy
Lightfoot (Japan) at 400 frames is blank at NTSC and paints the game's "THIS
GAME PACK IS NOT DESIGNED FOR YOUR SUPER FAMICOM" screen from frame 9 at PAL.
Same script, same ROM, same frame count, two different captures.


## MSU1 fixtures

`gen-msu1-rom.py` builds a first-party LoROM that exercises the MSU1 window:
phase 1 paints CGRAM colour 0 with the two bytes read through `$2001` after a
seek to zero (`0x2211`), phase 2 paints the `$2000` status after selecting and
playing track 1 (`0x0032` = revision 2 + playing + repeat). It also writes
`msu1.data.rom` and `track-1.pcm` next to the ROM, which ares picks up
automatically.

Attach the same media to `snes-info` with:

```sh
MSU1_DATA=.../msu1.data.rom MSU1_TRACK=1:.../track-1.pcm \
  FRAMES=20 FRAME_OUT=/tmp/ours.raw \
  target/release/examples/snes-info msu1-test.sfc ipl.rom
```

`MSU1_AUDIO_OUT=<path>` writes the 44.1 kHz stereo track stream as interleaved
`i16`. The local ares build has an oracle-only `ARES_MSU1_AUDIO=<path>` hook
(the same i16 layout) and `ARES_MSU1_UNMUTE=1` to bypass the S-DSP mute flag,
because the fixture has no S-SMP driver to clear `$6C`. Compare with:

```sh
MSU1_UNMUTE=1 MSU1_AUDIO_OUT=/tmp/ours.i16 ... snes-info msu1-test.sfc ipl.rom
ARES_MSU1_UNMUTE=1 ARES_MSU1_AUDIO=/tmp/ares.i16 ...
  tools/snes-oracle/ares-capture.sh msu1-test.sfc 32 /tmp/ares-cap
tools/snes-oracle/diff-audio-raw.py /tmp/ours.i16 /tmp/ares.i16 \
  --ours-i16 --window 40000
```

The fixture at volume `0x80` is bit-exact: 0 differing samples over 20,000
stereo frames.

## Audio alignment

`diff-audio-raw.py` now searches alignment on the loudest 40,000-sample probe
inside the comparison window (the opening seconds of most games are silent and
match at every offset) and then compares the whole requested overlap. The probe
search covers every window including one ending at the end of the comparison
range, using the full window sum rather than a 64-sample stride, so audio that
starts only in the final frames is not skipped. When the probe ties at several
offsets, it does not automatically choose offset 0: tied candidates are ranked
first by differing samples on the common overlap (so nonperiodic samples inside
it establish a genuine shift), then by effective difference (which charges
shorter overlaps for omitted boundary samples), and only then by the smallest
`|offset|` and offset. A silent or constant tie therefore selects 0 instead of
the `-max-offset` boundary, while a genuine phase offset can still win on fewer
differing samples (for example `signal = [1000] * 600` with
`signal[10:12] = [0, 0]`, `ours = signal`, `ares = [1000, 1000] + signal` ties
every probe offset at 0 but selects offset 2). Synthetic tests in
`test_diff_audio_raw.py` cover the silent-probe tie, periodic-probe and
common-overlap ties, a tail-only +2 probe, real +/-2 offsets, a real mismatch
and the `--ours-i16`/`--window` CLI contract. Example:

```sh
tools/snes-oracle/diff-audio-raw.py /tmp/ours/audio.f32 /tmp/ares/raw.i16 \
  --window 700000
```

## Synthetic fixtures

`gen-overscan-rom.py` assembles a minimal LoROM that enables PPU overscan
(`SETINI` bit 2) and fills every active line with one colour, so the 240-line
geometry can be diffed against ares. It is hand-assembled in the script (no
external provenance):

```sh
tools/snes-oracle/gen-overscan-rom.py /tmp/overscan.sfc
tools/snes-oracle/ares-capture.sh /tmp/overscan.sfc 122 /tmp/os-ares
FRAMES=120 FRAME_OUT=/tmp/os-ours.raw \
  target/release/examples/snes-info /tmp/overscan.sfc "$IPL"
tools/snes-oracle/diff-frame.py /tmp/os-ours.raw /tmp/os-ares/frame.raw \
  --ours-h 240 --x0 26 --y0 0
```

The overscan frame is **100.000%** exact at crop (26, 0) in the ares 564x242
dump; the top row is the border ares leaves unwritten.

Our core picks the region from the cartridge header country byte
(`Region::Ntsc`/`Region::Pal`), which selects the master clock, the 262/312-line
frame geometry and the `$213F` PAL bit. `unko-snes` reports it as `region:` in
the example output.

## Compare

Video geometry (non-hires):

| Region | ares dump | crop | horizontal scale |
|---|---|---|---|
| NTSC | 564x242 | **(26, 9)** | 2 |
| PAL | 564x288 | **(22, 29)** | 2 |

i.e. our pixel `x` is ares columns `x0 + 2x` and `x0 + 2x + 1`. Both are verified
100.000% exact on a static screen.

```sh
tools/snes-oracle/diff-frame.py /tmp/ours-cap/frame.raw /tmp/ares-cap/frame.raw
# PAL needs the larger dump and the shifted crop:
tools/snes-oracle/diff-frame.py /tmp/ours-cap/frame.raw /tmp/ares-cap-pal/frame.raw \
  --ares-h 288 --x0 22 --y0 29
tools/snes-oracle/diff-audio.py /tmp/ours-cap/audio.f32 /tmp/ares-cap/audio.f32
```

`diff-frame.py` prints the exact-pixel fraction and mean channel error; pass
`--diff out.ppm` for a visual diff. `diff-audio.py` searches a small sample
offset (the two DSP phases can differ by a sample), then reports the first
sample above the tolerance, RMS and peak levels.

For a **bit-exact** PCM check, capture ares with `ARES_RAW_AUDIO=<path>` and
compare its pre-resampler i16 stream to our f32 dump:

```sh
ARES_RAW_AUDIO=/tmp/ares-cap/raw.i16 tools/snes-oracle/ares-capture.sh \
  test-roms/snes/jonasquinn-test-roms/blargg_near_cd_quality.smc 1202 /tmp/ares-cap
FRAMES=1200 AUDIO_OUT=/tmp/ours-cap/audio.f32 \
  target/release/examples/snes-info ROM.sfc "$IPL"
tools/snes-oracle/diff-audio-raw.py /tmp/ours-cap/audio.f32 /tmp/ares-cap/raw.i16
# offset -2: 0 differing samples over 639700 stereo frames
```

Our f32 stream is `i16 / 32768.0`, so `diff-audio-raw.py` recovers the integers
exactly; any non-zero count is a real DSP divergence, not a resampler artifact.

### Mednafen `snes` module capture

`mednafen-snes-capture.sh` is the third SNES oracle. It uses `-force_module
snes` (Mednafen's fork of bsnes v0.059), **not** `snes_faust` (the approximate
module). The mechanism is the one `mednafen-capture.sh` uses for the NES:
`-qtrecord` writes a lossless PNG movie, `ffmpeg` extracts raw rgb24, and
`mednafen_capture.py` splits it into frames. The NES script is untouched; the
SNES path is a separate script so the NES arbitration cannot change.

```sh
tools/snes-oracle/mednafen-snes-capture.sh ROM.sfc 120 /tmp/med-cap
# frame.raw.rgbseq  native picture, 3 bytes per pixel:
#                   256x224 NTSC / 256x239 PAL
# trace.txt         frame <n> <fnv1a of the RGB bytes>
# info.txt          region, geometry, recorded_geometry, doubling, source
```

**Region.** Mednafen's SNES module takes PAL/NTSC from the cartridge header's
country byte (`$00:FFD9` for LoROM/HiROM), not from a Mednafen flag. The
script reads it with the same LoROM/HiROM/ExLoROM/ExHiROM scoring as
`crates/unko-snes/src/rom.rs`. `MEDNAFEN_SNES_REGION=PAL|NTSC` overrides the
header for a bad dump and also decides the reported region and run length.

**Geometry: the recording is 2x the picture.** The SNES module's lcm size is
512x448 (NTSC) / 512x478 (PAL), and qtrecord expands the 256x224/256x239
DisplayRect by duplicating every pixel horizontally (`DecodeLine`) and every
line vertically (`WriteFrame`). The script therefore asks `ffprobe` for the
recorded geometry rather than assuming 256x224, and `mednafen_capture.py`
halves it and verifies that every 2x2 block really is uniform. On every control
title tested the answer was `doubling=exact`, so the decimation is lossless.
`info.txt` records both `geometry=256x224` and `recorded_geometry=512x448`.

**Measured crop against ares.** The offsets were measured from a first-party
frame-counter ROM (a flat full-screen backdrop), not eyeballed: ares' non-black
bounding box gives `x0=26, y0=9` for NTSC (564x242) and `x0=22, y0=29` for
PAL (564x288), with horizontal scale 2 in both. Mednafen's native 256x224 /
256x239 picture maps to ares with the existing `diff-frame.py` crop.

**Comparison: 5-bit colour, not raw RGB.** Mednafen expands each SNES BGR555
channel to 8 bits by shifting left three (31 -> 248); ares rounds (31 -> 255).
That is an **output-format difference, not an emulation difference**, so the
honest comparison is in the hardware's own 5-bit-per-channel colour space:
`--quantize-bits 5`. The option compares the top 5 bits of each channel and is
off by default; without it, a saturated white differs by 7 per channel even
when the two engines drew the same pixel. Example (Super Mario World (USA),
frame 119): **99.475% raw, 100.000% at 5 bits**, and every raw difference is a
248-vs-255 style expansion. 5-bit comparison cannot detect a difference confined
to the low 3 bits, which is no difference at all on real hardware: the SNES
palette is 15-bit BGR555.

**PAL visible height.** Mednafen's PAL picture is 256x239, while ares'
non-overscan PAL dump has 224 visible rows at `y0=29` with black below. Compare
the common visible area, not all 239 rows:

```sh
tools/snes-oracle/diff-frame.py /tmp/med-cap/frame-119.rgba /tmp/ares-cap/frame.raw \
  --ours-h 224 --ares-h 288 --x0 22 --y0 29 --quantize-bits 5
```

Comparing all 239 rows counts Mednafen row 224 (one coloured line past ares'
224-row window) against an ares border row: 99.582% on the flat fixture, versus
100.000% over the shared 224 rows.

**Hires limitation.** A real 512-wide hires mode makes the 2x2 test fail. The
converter reports `doubling=nonuniform:N` in `info.txt` and currently keeps the
top-left pixel of each block, i.e. it loses half the horizontal detail. That is
not a faithful hires capture; treat `doubling=exact` as the precondition for
using a Mednafen SNES capture in a pixel comparison.

## DSP-1 firmware

`unko-snes` never embeds the copyrighted NEC uPD7725 firmware. Point
`DSP1_ROM` at an 8 KiB `dsp1.rom`/`dsp1b.rom` dump when running a DSP-1 title
(the local ares tree has both under `mia/Firmware/Super Famicom/`):

```sh
DSP1_ROM=.../dsp1b.rom tools/snes-oracle/ours-capture.sh \
  "Super Mario Kart (USA).sfc" 600 /tmp/smk
# ares picks the board from its game database; capture the same frame index
# for animated titles (the 0/2-frame rule is only safe for static screens).
ARES_REGION=NTSC tools/snes-oracle/ares-capture.sh \
  "Super Mario Kart (USA).sfc" 600 /tmp/smk-ares
tools/snes-oracle/diff-frame.py /tmp/smk/frame.raw /tmp/smk-ares/frame.raw
```

Super Mario Kart (USA) is **99.981%** exact at the same frame (the 11 residual
pixels are two left-edge sprite columns).

The same core runs the DSP-2/3/4 firmware (8 KiB `dsp2.rom`/`dsp3.rom`/
`dsp4.rom`). Dungeon Master (DSP-2), SD Gundam GX (DSP-3) and Top Gear 3000
(DSP-4) are **100.000%** exact against ares at frame 600 (Top Gear also at
1,500); the local ares database has verification entries forcing their boards
and firmware identifiers.

The bundled `DSP1 Tech Demo` has an empty header table, so ares cannot infer
its board. The local ares database (`mia/Database/Super Famicom.bml`) carries a
verification entry keyed by the ROM's SHA-256 that forces `NEC-LOROM`; with it,
the demo's DSP-driven grid matches and the frame is **95.714%** (the remaining
difference is the demo's own sprite-font decompressor, not DSP arithmetic).

## CX4 firmware

`unko-snes` never embeds the copyrighted Hitachi HG51B data ROM. Point
`CX4_ROM` at a 3 KiB `cx4.rom` dump when running a CX4 title (the local ares
tree has one under `mia/Firmware/Super Famicom/`):

```sh
CX4_ROM=.../cx4.rom tools/snes-oracle/ours-capture.sh \
  "Mega Man X2 (USA).sfc" 600 /tmp/mmx2
ARES_REGION=NTSC tools/snes-oracle/ares-capture.sh \
  "Mega Man X2 (USA).sfc" 600 /tmp/mmx2-ares
tools/snes-oracle/diff-frame.py /tmp/mmx2/frame.raw /tmp/mmx2-ares/frame.raw
```

Mega Man X2 (USA) is **100.000%** exact at frames 30/45/60/90/300/600 and Mega
Man X3 (USA) at 300/600. Attach the firmware only to cartridges that declare a
CX4 (type `$F3`, LoROM); otherwise it would map over that cart's `$6000-$7FFF`
space.

## S-DD1 titles

The S-DD1 needs no firmware: it is detected from map mode `$22`/`$32` and the
decompressor runs against the cartridge's own compressed data.

```sh
tools/snes-oracle/ours-capture.sh "Star Ocean (Japan).sfc" 600 /tmp/so
ARES_REGION=NTSC tools/snes-oracle/ares-capture.sh \
  "Star Ocean (Japan).sfc" 600 /tmp/so-ares
tools/snes-oracle/diff-frame.py /tmp/so/frame.raw /tmp/so-ares/frame.raw
```

Street Fighter Alpha 2 (USA) is **100.000%** exact at frames 120/300/600 and
Star Ocean (Japan) at 120/600. Star Ocean's ENIX logo fade starts a few frames
earlier than ares (frame 90 is 94.046%) but converges by frame 120.

## S-CPU trace diffing against ares

The local ares build carries two more oracle hooks used to localise CPU bugs:

- `ARES_PC_TRACE=<path>` writes the S-CPU program counter for every step, with
  `ARES_PC_TRACE_SKIP` / `ARES_PC_TRACE_TAKE` bounding the window, and
  `ARES_PC_TRACE_FROM` / `ARES_PC_TRACE_TO` bounding it by frame. The take
  limit defaults to 2,000,000 instructions, which is exhausted long before
  frame 3000: set `ARES_PC_TRACE_TAKE` explicitly (e.g. `400000000`) for late
  frames or the file is empty.
- `ARES_SA1_PROBE=<path>` dumps the SA-1's I-RAM and BW-RAM plus the S-CPU
  registers the first time the S-CPU reaches `$00EF34`, and appends a short
  log of the interesting bytes.

`PC_TRACE=<path>` in `snes-info` writes the equivalent trace for our core. The
traces are comparable one-to-one after dropping ares' two power-on entries.
Polling loops (`CMP $2140`/`BNE`-style) legitimately differ in iteration count,
so canonicalise by removing every PC that participates in a repeated
1-3 instruction cycle before diffing: `tools/snes-oracle/diff-pc-trace.py` does
that step, and reports the first canonical divergence with twenty instructions
either side and the re-alignment after it.

Capture both sides from power-on, with no frame filter on ares and an explicit
take limit (the 2,000,000 default runs out long before 40 frames):

```sh
FRAMES=41 PC_TRACE=/var/tmp/ours.trace \
  target/release/examples/snes-info "Secret of Mana (USA).sfc" ipl.rom
ARES_REGION=NTSC ARES_PC_TRACE=/var/tmp/ares.trace ARES_PC_TRACE_TAKE=4000000 \
  tools/snes-oracle/ares-capture.sh "Secret of Mana (USA).sfc" 41 /var/tmp/ares-cap

tools/snes-oracle/diff-pc-trace.py /var/tmp/ours.trace /var/tmp/ares.trace
tools/snes-oracle/diff-pc-trace.py /var/tmp/ours.trace /var/tmp/ares.trace \
  --key pc+registers        # same path, but a register differs?
```

`--key pc` asks whether the cores executed different code; `--key pc+registers`
asks whether the path is the same and the data differs. The collapse itself is
always keyed on the PC alone, because a poll loop's registers change every
iteration. `--appended fail` (the default) refuses a trace whose clock column
jumps backwards, which is what a second `snes-info` run appended into the same
path looks like; `--appended last` keeps the final run instead, and a file cut
mid-line by a killed writer loses only the partial last line. Both are reported
on the `ours` header line.

Worked example (Secret of Mana (USA), 41 frames, 506,617 instructions against
ares' 520,102): the first canonical divergence is the vblank wait loop at
`$7E:A29F` (`LDA $4210` / `AND #$80` / `BEQ`). unko takes the NMI at the
`$7E:A2A1` boundary with `A=$1092` (the `LDA` already read the flag), ares at
the `$7E:A2A3` boundary with `A=$1000` (its read was one instruction earlier
and saw the flag clear), and the streams re-align three canonical instructions
later. `NMI_POLL` shows unko raising the flag at master clock 8,168,952 while
ares reads `$4210` at 8,168,952 and still sees `$12` (bit 7 clear), and takes
the NMI at 8,168,972 (`ARES_NMI_LOG`) against unko's 8,168,956 - a 16-clock,
one-instruction phase difference at the vblank edge, not a path difference.
`ARES_CPU_TRACE` puts both cores on the same instruction at the same master
clock through 8,168,934, so the offset is the NMI visibility, not CPU timing.

## SPC7110

No firmware is needed: the program ROM is the first MiB of the image and the
data ROM is the rest. `Momotarou Dentetsu Happy (Japan)` is a good oracle
because the cartridge runs a built-in SPC7110 self-test (press Start) and
prints its own verdict for the register file, the save-RAM buses, the data
port, the multiply/divide units and the decompression length:

```sh
SPC7110_STATE=1 JOYPAD0=4096 JOYPAD0_FROM=150 FRAMES=600 \
  ./target/release/examples/snes-info "Momotarou Dentetsu Happy (Japan).sfc" ipl.rom
```

`ALL OK` means every sub-test passed; the frame is also 100.000% identical to
ares at 120/300/600. Without input the cartridge halts on that screen, so a
frame diff alone only covers the self-test display.

`Super Power League 4` (type `$F5`) and `Tengai Makyou Zero` (type `$F9`, which
adds the Epson RTC at `$4840-$4842`) are both 100.000% identical to ares at
frames 300 and 600 as well. Clear any `time.rtc` save under ares' `Saves`
directory between runs so the RTC starts from the same state.

## Mid-frame sampling fixture

`gen-midline-brightness-rom.py` builds a LoROM that dims `$2100` from a V-IRQ at
a chosen scanline (default 100) and restores full brightness in NMI. The screen
is a solid white backdrop, so the frame shows a bright/dim boundary whose row
index is exactly where the renderer sampled `$2100`.

This answers a question no frame counter can: *when* within a line does each
renderer read the registers?

```sh
tools/snes-oracle/gen-midline-brightness-rom.py /tmp/mid.sfc 100
FRAMES=30 FRAME_OUT=/tmp/mid-o.raw ./target/release/examples/snes-info /tmp/mid.sfc ipl.rom
ARES_REGION=NTSC tools/snes-oracle/ares-capture.sh /tmp/mid.sfc 30 /tmp/mid-a
```

Measured: our first dim row is 100, ares' is 99 - ares samples a mid-line write
one scanline earlier than we do.

## Controller scripting

The patched ares build accepts scripted controller input so captures with a
peripheral are reproducible (needed for anything past a title screen):

```sh
# hold Start on port 1 from completed frame 150 onwards
ARES_JOYPAD0=4096 ARES_JOYPAD0_FROM=150 ares-capture.sh game.sfc 600 out

# or a timed sequence: frame:mask pairs, the last one at or before the current
# frame applies
ARES_JOYPAD_SEGMENTS="60:1000,90:0000,120:0080" ares-capture.sh game.sfc 600 out
```

Masks use the same bit order as `snes-info`'s `JOYPAD0`: B=15, Y=14, Select=13,
Start=12, Up=11, Down=10, Left=9, Right=8, A=7, X=6, L=5, R=4. When either
variable is set the harness allocates a Gamepad on the port if the headless
configuration has none, and `Gamepad::data()`/`latch()` serve the script instead
of the host input.

Verified: with `ARES_JOYPAD0=4096 ARES_JOYPAD0_FROM=20` the auto-poll result
register `$4218` reads `$1000` from frame 20 onwards (logged via
`ARES_JOY_POLL_LOG`), so the game sees a held Start exactly as our core does.

`gen-joypad-rom.py` builds a first-party ROM that publishes `$4218`/`$4219` as
CGRAM colour 0 (sampled once per frame after the auto-poll finishes, since the
registers are cleared while polling runs). It is a settled parity check: both
cores produce identical colours for every realistic mask - `0x0000`, `0x0080`
(A), `0x1000` (Start), `0x0010` (R), `0x0090` (A+R), `0x4800`
(Select+Left). Only a contradictory D-pad mask (`0xFFFF`) differs.

Note that `snes-info`'s `JOYPAD0`/`JOYPAD0_SEGMENTS` masks are parsed as **hex**,
matching ares' `strtoul(..., 0)` when written as `0x...`.

## Clean shutdown

The patched ares build exits the process itself once a capture is written
(`captureFinish(); std::_Exit(0)`). Without that, `quit()` only posts a GTK close
request that never arrives under `cage`, so ares wrote its files and then
lingered until something killed it, and a stalled capture could linger for the
whole wait loop.

`ares-capture.sh` waits for that clean exit (or for the frame and index-sequence
sizes to stop growing, for builds without the exit hook) before signalling
anything. This matters for long captures: `captureFinish()` writes trace ->
frame -> idx -> idxseq -> audio, so killing it shortly after `frame.raw`
appears can truncate `audio.f32`. At 400 frames the idx sequence is ~77 MB and
the old fixed grace period lost the audio entirely; 120/400/600-frame captures
are now verified to produce complete audio.

`ares-capture.sh` also runs the job under `setsid`, signals the whole process
group, escalates TERM to KILL, and gives up after `ARES_TIMEOUT` seconds
(default 600) instead of waiting forever. After a capture there should be no
`ares` or `cage` processes left:

```sh
tools/snes-oracle/ares-capture.sh game.sfc 120 /tmp/out; ps -eo comm | grep -E '^(ares|cage)$'
```

## Deterministic captures

ares seeds the power-on work-RAM pattern from the host clock, so two captures of
a game that reads uninitialised WRAM differ. `ares-capture.sh` therefore always
exports `ARES_DETERMINISTIC=1`, which makes the patched build use ares' own
"Deterministic Entropy" seed. `crates/unko-snes/src/random.rs` reproduces that
same generator, so our core starts from identical WRAM.

Reproducibility check:

```sh
for i in 1 2; do ARES_REGION=NTSC tools/snes-oracle/ares-capture.sh game.sfc 120 /tmp/a$i; done
cmp /tmp/a1/frame.raw /tmp/a2/frame.raw     # identical
```

## Frame-index fixture

`gen-frame-counter-rom.py` builds a 32 KiB first-party LoROM whose NMI handler
increments a 16-bit counter and publishes its low 10 bits into CGRAM colour 0
(blue = bits 0-4, green = bits 5-9). The main screen is off, so the whole frame
is one flat backdrop colour that encodes the frame index - which makes it
possible to check whether `ours-capture.sh`'s `FRAMES=N` and ares'
`--frames N` dump the *same* frame, something no game can tell you because they
are either static or need an oracle.

```sh
tools/snes-oracle/gen-frame-counter-rom.py /tmp/fc.sfc
FRAMES=300 CGRAM_OUT=/tmp/cg.bin ./target/release/examples/snes-info /tmp/fc.sfc ipl.rom
ARES_REGION=NTSC tools/snes-oracle/ares-capture.sh /tmp/fc.sfc 300 /tmp/fc-a300
```

Measured result: our CGRAM colour 0 is `0x12c` / `0x12d` / `0x12e` at frames
300 / 301 / 302, and the captured pixel is identical in both emulators at the
same frame number ((90,74,0) at 300, (99,74,0) at 301). So the two harnesses
agree exactly - any frame-to-frame difference seen between them is emulation,
not capture alignment.

## EXSPC7110 (7 MiB) fixture

No 7 MiB EXSPC7110 image exists in the local test set, so `gen-exspc7110-rom.py`
builds one: a 7 MiB image (1 MiB program, 5 MiB data, 1 MiB expansion) whose
header sits at the end of the program (`$FFD5`, map mode `0x3A`, type `0xF9`,
reset vector `$FFFC`) exactly like Momotarou Dentetsu Happy. The program reads
thirteen `$40-$4F:$0000-$FFFF` expansion addresses and stores them to
`$7E:1000`, so the expansion window is directly observable.

```sh
tools/snes-oracle/gen-exspc7110-rom.py /tmp/exspc7110.sfc
FRAMES=10 WRAM_OUT=/tmp/ex.wram target/release/examples/snes-info /tmp/exspc7110.sfc "$IPL"
# ares, at the same frame:
ARES_DETERMINISTIC=1 ARES_PPU_DUMP=/tmp/ex/cpu.txt ARES_PPU_DUMP_FRAME=9 \
  ARES_DUMP_BASE=/tmp/ex/ex ares-capture.sh /tmp/exspc7110.sfc 10 /tmp/ex
```

Both cores produce the same 13 bytes at `$7E:1000` and identical 128 KiB work
RAM ("$40:0000 = $A5, $40:0001 = $A4, ..., $4F:FFFF = $5A").

## GSU tracing

- `GSU_PLOT_LOG=<path>` / `ARES_GSU_PLOT_LOG`: one line per `PLOT` (`P x y
  colr`) and per `RPIX` (`R x y data`), prefixed with the frame. The two logs
  line up event for event (ares' frame number is one ahead), which is how the
  Star Fox divergence was shown to be outside the GSU.
- `WRAM_DIR=<dir>` / `ARES_WRAM_DIR` + `ARES_WRAM_FROM`, and `VRAM_DIR=<dir>`
  / `ARES_VRAM_DIR` + `ARES_VRAM_FROM`: per-frame dumps of work RAM (128 KiB)
  and VRAM (64 KiB) for bisecting where state first diverges. Note that
  frame-boundary WRAM diffs are usually just stack residue; VRAM is the
  displayed state and a much better signal.
- `GSU_RAM_OUT=<path>` / `GSU_RAM_DIR=<dir>` / `ARES_GSURAM_DIR` +
  `ARES_GSURAM_FROM`: dump the 32 KiB Game Pak work RAM (the GSU screen buffer
  lives in it) once, or per frame.

## CX4 instruction tracing

The CX4 has env-gated debug hooks used to localise divergence against ares:

- `CX4_TRACE=<path>` / `ARES_CX4_TRACE`: every S-CPU write into the CX4 data
  RAM (`D addr data`) and register window (`I addr data`), with `F <frame>`
  markers from `snes-info`.
- `CX4_WR_LOG=<path>` / `ARES_CX4_WR_LOG`: the firmware's own writes to the
  bitmap cells that differed (0x71E/0x71F/0x7D0/0x7D1).
- `CX4_INSN_LOG=<path>` + `CX4_INSN_FROM=<frame>` / `ARES_CX4_INSN_LOG` +
  `ARES_CX4_INSN_FROM`: one line per executed HG51B instruction with
  `t=<master clock> pb:pc opcode a p dpr ram mdr h=<register-file hash>` (ares
  also prints the GPRs), plus `CACHE v=<pb> x=<address>` lines for forced
  instruction-cache reloads and `prep pb=.. req=.. page=.. a0=.. a1=.. l=..` for the cache lookup
  that starts a reload (program bank, request address, chosen page, both
  residents and the lock bits, all sampled *before* the page is overwritten). The two logs line up event for event once the frame
  gates are aligned, so the first differing line names the instruction (or the
  reload) that diverged.
- `CX4_RAM_DIR=<dir>` / `ARES_CX4RAM_DIR` + `ARES_CX4RAM_FROM`: a dump of the
  3 KiB CX4 data RAM per frame.
- `CX4_HALT_HASH=<path>` / `ARES_CX4_HALT_HASH`: the data-RAM hash at every
  HG51B `halt()` (cache reloads included), so job *outputs* can be compared
  element for element. Ours has one extra power-on halt; the rest must match
  after that shift.
- `CX4_CPUWR_HASH=<path>` + `CX4_CPUWR_FROM/TO` / `ARES_CX4_CPUWR_HASH` +
  `ARES_CX4_CPUWR_FROM/TO`: hash the data RAM after every S-CPU write into the
  `$6000`/`$7000` window, with the live `pb`/`pc`/`running`/`busy`/instruction
  and halt counts. Frame numbers differ by one between the cores (ares' capture
  index lags), so align by the *content* of the first matching line.
- `VRAM_CX4_LOG=<path>` + `VRAM_CX4_FROM/TO` / the extended `ARES_VRAM_LOG`
  (+ `ARES_VRAM_FROM/TO`): the live CX4 state at every VRAM data-port write
  (`$2118`/`$2119`), i.e. exactly how far the coprocessor had progressed when
  the S-CPU copied its output into BG character data.
- `CX4_JOBS_LOG=<path>` / `ARES_CX4_JOBS`: one line per frame with the
  `$7F4F` job-start count, the `halt()` count, `$09CE`, `$09CF` and the
  cumulative S-CPU instruction count, to bisect the game's job cadence.
- `ARES_PRESENT_DIR=<dir>` + `ARES_PRESENT_FROM/TO`: the frame the desktop-ui
  actually shows (`Screen::refresh()`'s `_output`, after palette conversion),
  dumped as 564x242 RGBA - the correct frame-locked pixel reference.
  `ARES_PHASH=<path>` writes a matching 256x224 RGBA hash per present.
  Two caveats: ares' present index lags the emulated frame count (0 early,
  ~22 by frame 900 and ~40 by frame 1800 on Star Fox, because `runAhead()`
  skips presents), so match
  by *content* with a window that grows with the run; and the hook reads the
  PPU buffer while the emulator thread renders, so a present can be **torn**
  (rows from two adjacent frames). A torn present has no exact match and
  reproduces across runs; confirm it against `ARES_WRAM_DIR`/`ARES_VRAM_DIR`/
  `ARES_CGRAM_DIR`/`ARES_OAM_RAW` state at the same frame before treating a
  pixel difference as an emulation error.
- `CGRAM_DIR` / `OAM_DIR` (ours) and `ARES_CGRAM_DIR` / `ARES_OAM_RAW` (ares)
  dump the palette and sprite tables per frame, for exactly that state check.
- `PPU_LINE_LOG=<path>` + `PPU_LINE_FRAME` (or `PPU_LINE_FROM`/`PPU_LINE_TO`):
  our per-line `INIDISP` brightness, forced blank, `CGWSEL`/`CGADSUB`,
  `COLDATA` and the fixed colour. `BRIGHT_LOG=<path>` writes one line per frame.
  Matching ares hooks are `ARES_BRIGHT_LOG` (per line: frame, line, brightness,
  blank) and `ARES_CM_LOG` + `ARES_CM_FRAME` (per line: fixed colour,
  `blendMode`, mode/halve, brightness, blank). These are how the
  colour-math/sub-screen and brightness discrepancies were pinned.
- `PPU_PX_LOG=<path>` + `PPU_PX_FRAME`/`PPU_PX_LINE`/`PPU_PX_X0`/`PPU_PX_X1`:
  the winning main/sub layer, priority and palette index per DAC column, next
  to the ares side's `ARES_PX_LOG` + `ARES_PX_FRAME`/`ARES_PX_LINE`/
  `ARES_PX_X0`/`ARES_PX_X1` (which prints the same columns with the layers'
  CGRAM colours). This is how the object/background priority merge was pinned.
- `FRAME_FROM=<n>` limits our `FRAME_DIR`/`FRAME_EVERY` dumps to frames `>= n`,
  so a bisect window costs a few MB instead of the whole run.
- `NMI_POLL=<path>` / `ARES_NMI_POLL`: the master clock and S-CPU PC at every
  rising `vcounter(2) >= vdisp` poll, i.e. the exact NMI edge time. Ours logs
  `live_pc` (instruction start), ares logs `r.pc.d` (current byte).
- `CX4_FRAME_LOG=<path>` / `ARES_FRAME_LOG`: the master clock at the NMI entry
  (`$00:1FEF`), the handler's `RTI` (`$7E:2042`) and the state-machine entry
  (`$88C6`), one line per hit, to compare frame-level timing point by point.
- `CX4_SPIN_LOG=<path>` / `ARES_SPIN_LOG`: counts executions of the three
  `$7F5E` busy loop heads (`$7E2696`, `$7E26B8`, `$7E26C5`) and appends the
  running totals at every `$7F4F`, so consecutive lines give the per-job spin
  counts on both sides.
- `CX4_JOB_LOG=<path>` + `CX4_JOB_FROM/TO` / `ARES_CX4_JOB_LOG` +
  `ARES_CX4_JOB_FROM/TO`: the state at every `$7F4F` job request (halt flag,
  requested `pb`/`pc`, running/busy, CX4 instruction count and the S-CPU PC).
  The S-CPU PC is the instruction start in ours and `r.pc.d` (after the
  operand fetch) in ares, so the two differ by the instruction length. The
  line also carries the S-CPU stack pointer and eight bytes above it, which
  decodes to the `JSL` return frame and the caller of the WRAM dispatcher (the
  two cores must produce identical words).

**Keep these logs on the big filesystem**, not `/tmp/opencode`: that tmpfs has a
quota and `fs::write`/`writeln` failures there are silent (`let _ = ...`), which
once truncated a trace mid-run and looked like an emulation difference.

## Commercial test ROMs

Test ROMs used for parity work are unpacked from the No-Intro set into
`~/.cache/unko-roms/` (persistent). Do **not** stage them in `/tmp`: it is tmpfs
here and a host restart silently removes them (it cost a reboot's worth of Star
Fox captures). Titles currently staged:

- `Star Fox (USA).sfc` - release SuperFX/GSU title (intro frames 120/300/340
  are 100.000% exact against ares).
- `Mega Man X2 (USA).sfc`, `Mega Man X3 (USA).sfc` - CX4 titles.
- `exspc7110.sfc` - the generated 7 MiB EXSPC7110 fixture.

## Frame alignment

`ares-capture.sh ROM N` waits for ares' trace index `N-1`, which matches ours
for most titles, but the two harnesses can drift out of step (Star Fox is +1
frame by its frame 307 and +2 by 320). Always confirm a "divergence" by
comparing our frame against a range of ares captures: a phase offset shows up as
a *different* ares frame matching 100.000%, while a real rendering difference
matches nothing nearby. Static screens hide the offset, so a same-number match
is not proof of alignment.

### Aligning captures by content

`PRESENT_HASH=<path>` (ours) and `ARES_PRESENT_HASH=<path>` (ares) write
`frame <n> <fnv64>` per presented frame, hashed over the *same* 256x224 RGBA
pixel set (ares' canvas at crop (26,9), horizontal scale 2). Matching our frame
against a range of ares frames then proves alignment or divergence without
depending on frame numbering:

```sh
ARES_PRESENT_HASH=a.txt ares-capture.sh rom 920 out
FRAMES=920 PRESENT_HASH=o.txt target/release/examples/snes-info rom "$IPL"
```

Star Fox needs this: the two harnesses drift ~2% in presented frames, so
same-number comparisons read 83-99% while the content is actually identical.

## Regression baseline

`baseline.py` runs every ROM under `test-roms/snes/` for a fixed frame count and
writes a CSV of ROM hash, header, frame hash and audio hash. Run it before and
after a change to catch regressions without re-diffing every ROM by hand.

```sh
tools/snes-oracle/baseline.py --frames 600 --out /tmp/snes-baseline.csv
```

The manifest is intentionally not committed; compare two CSVs instead.

## Current baseline (2026-11-17)

- Video geometry: `spc_timer` at 600 frames vs ares at 602 — **100.000% exact**
  (57,344 / 57,344 pixels, mean |d| 0.000). PAL (`HblankEmuTest.sfc` at 300 vs
  ares `ARES_REGION=PAL` 302) is also **100.000% exact** at crop (22, 29) in
  ares' 564x288 dump, and the overscan fixture at 120 vs ares 122 is
  **100.000% exact** (61,440 / 61,440) at crop (26, 0) in ares' 564x242 dump.
- Audio: `blargg_near_cd_quality.smc` against ares' raw pre-resampler output is
  **bit-exact**: 0 differing samples over 639,700 stereo frames (1,200 frames)
  at a -1-frame alignment. (Before `$00F0-$00FF` reads were deferred to their
  own access clock it differed in 3 samples out of 319,805.)
- Regression manifest: all **212** ROMs under `test-roms/snes/` run to 180
  frames without an emulator error (`baseline.py --frames 180`).

The manifest is a regression guard, not a pass/fail oracle: compare two runs of
the same build inputs to detect changes, then use ares for the actual parity
comparison.

## SNES: MesenCE headless capture (third oracle, 2026-12-09)

`mesen-snes-capture.sh` runs MesenCE's SNES core as a third SNES oracle. It is
an external GPL-3.0 process (pinned at MesenCE `7756516`); no code from it
enters the repo or is linked. Binary:
`refs/mesence/bin/linux-x64/Release/linux-x64/publish/Mesen`.

```sh
tools/snes-oracle/mesen-snes-capture.sh ROM.sfc 120 /tmp/mesen-snes-cap
# frame.raw  last captured frame, RGBA8 in ares canvas geometry
#            (564x242 NTSC / 564x288 PAL)
# trace.txt  frame <ares frame> <fnv1a over the same RGBA canvas ares hashes>
# info.txt   region, Mesen label range, ares frame range, crop
```

**Mechanism.** MesenCE's built-in `--testRunner [lua script] [rom]` runs the
script headlessly at maximum speed with no video/audio/input and exits when the
script calls `emu.stop()`. No `cage` and no Wayland backend are needed (the NES
Mesen capture uses `--lua` and needs both). The Lua sandbox has no file I/O, so
`mesen-snes-capture.lua` prints each frame to stdout: region, overscan flag,
buffer size, a dictionary of the frame's unique RGB values and one 4-hex-digit
index per pixel. The index is 4 digits, not the NES script's 2, because
mid-frame CGRAM changes can exceed 256 colours. The wrapper forces the raw path
with `--video.videoFilter=None --snes.colorCorrection=None
--snes.highResBlendMode=None --snes.forceFixedResolution=false`.

**Frame offset.** The first `endFrame` callback reports `frameCount-1 == -1`,
so a Mesen label `f` is ares/unko frame `f+1`. Running `<frames>` endFrame
callbacks emits labels `-1 .. frames-2` and ends on the frame
`ares-capture.sh <rom> <frames>` writes, so the two captures align with no
manual offset. `info.txt` records both ranges.

**Geometry.** `getScreenSize()` returns 256x239 for a non-hires frame. The
224-line picture is centred at rows 7..230 (rows 0..6 and 231..238 are blank
padding), and `getScreenBuffer()` is a raw BGR555->RGB888 conversion, not a
filtered image. The converter rebuilds the ares canvas: NTSC visible at
`(26,9)` with horizontal scale 2; PAL visible at `(22,29)` with scale 2. The
border is opaque black, matching ares. There is no extra quantisation: the
reconstructed bytes are the same BGR555 expansion ares writes.

**Determinism.** Two settings are pinned in a fresh isolated
`XDG_CONFIG_HOME` per capture, so the user's `settings.json` cannot filter the
oracle and no save/battery state leaks between runs:

- `Snes.RamPowerOnState=AllZeros` - the default `Random` is seeded from
  `std::random_device`, so uninitialised VRAM/CGRAM differs run-to-run.
- `Snes.DisableFrameSkipping=true` - `--testRunner` runs at MaximumSpeed and
  skips frames, so `getScreenBuffer()` at `endFrame` otherwise returns a
  different frame on different runs (measured on Frogger and Brain Lord).

With both pinned, two captures of the same ROM are byte-identical.

**Measured.** Super Mario World (USA): at 500 frames, Mesen label 498 is
**byte-identical** to ares frame 499 (100.000% exact, mean |d| 0), and the FNV
of the reconstructed canvas is ares' trace hash `353d0ffacc3f8121`. At 120
frames the whole `frame.raw` is byte-identical to `ares-capture.sh`'s
(`638e03c364fb708d`). Ballz 3D, Brain Lord, 2048, Adventures of the Rocketeer,
ActRaiser, Donkey Kong Country and Secret of Mana are also byte-identical to
ares at 120 frames. So the oracle is exact, not approximate, when the frame is
aligned and the game does not expose a power-on-state or coprocessor
difference. F-Zero (USA) (Beta) is byte-identical at 120 NTSC frames only in
the trivial sense that ares and Mesen each emit an all-black frame (see below),
so it is not a rendered-frame comparison.

**Control set (2026-12-09, 120 frames, unko vs each engine through
`diff-frame.py`).** The ledger column is the committed
`compatibility/accuracy-snes.jsonl` score. `byte-identical` means ares' and
Mesen's whole `frame.raw` are equal; `blank` means they are equal only because
both are all-black. The eight `byte-identical` rows are the titles whose ares
and Mesen `frame.raw` are equal. Byte-identity alone does not prove a rendered
frame: at 120 frames ActRaiser (Europe) is all-black on all three engines
(blank-equal 100.000), and Secret of Mana (Europe) has an all-black unko frame
against a 241-pixel ares/Mesen logo (99.580, blank-vs-content). They are kept
as byte-identity controls, not rendered-pixel agreements.

| Title | Region | Ledger | ares vs unko | Mesen vs unko | ares == Mesen | Finding |
|---|---|---|---|---|---|---|
| Super Mario World (USA) | NTSC | 100.000 | 100.000 | 100.000 | byte-identical | confirms |
| Ballz 3D (USA) | NTSC | 99.956 | 99.956 | 99.956 | byte-identical | confirms |
| Brain Lord (USA) | NTSC | 99.702 | 99.702 | 99.702 | byte-identical | confirms |
| Ardy Lightfoot (Japan) | NTSC | 95.592 | 95.592 | **100.000** | no | **ares is a whole-frame black screen; 95.592 is blank-vs-content (see below)** |
| 2048 (World) | NTSC | 61.422 | 61.422 | 61.422 | byte-identical | confirms |
| F-Zero (USA) (Beta) | NTSC | 23.500 | 100.000 (blank) | 100.000 (blank) | blank | **all three blank at 120 NTSC; 23.500 is a PAL/NTSC geometry mix-up (see below)** |
| Adventures of the Rocketeer (Japan) | NTSC | 5.678 | 5.678 | 5.678 | byte-identical | confirms |
| ActRaiser (Europe) | PAL | 100.000 | 100.000 | 100.000 | byte-identical | controls; all three blank at 120 (see text) |
| Donkey Kong Country (Europe) | PAL | 99.885 | 99.885 | 99.885 | byte-identical | confirms |
| Secret of Mana (Europe) | PAL | 99.580 | 99.580 | 99.580 | byte-identical | controls; unko blank vs 241-px ares/Mesen logo (see text) |

PAL rows use the ares 564x288 canvas with the visible picture at `(22,29)`,
horizontal scale 2. `blank` scores are not render comparisons: a blank frame
has no hardware-defined colour. The two contested rows were re-measured twice
per engine and are resolved below; neither `stale ledger` nor `one row flips`
is a correct description.

### Contested rows: two-run determinism check (2026-12-09)

Each title was captured twice per engine at 120 frames into fresh directories:
`ares-capture.sh` with `ARES_REGION=NTSC`, `mesen-snes-capture.sh`, and
`snes-info` with `FRAMES=120`. The hashes below are SHA-256; the trace column
is the last-frame video hash (unko's `PRESENT_HASH`). Non-zero pixels are
counted on the 256x224 comparison grid (ares/Mesen sampled at `(26,9)`, scale
2) and exclude the black border.

```
Ardy Lightfoot (Japan)
  ares A/B  3c00d1826c967a69f973eaf10060cf565e72cad4f1e4fa0d174d63bdff59009f  video e90970c67938f965  non-zero 0    1 colour
  Mesen A/B 8fd6a65a95159398eeb602ab15d18e8bb7c4d19f1f8eb98c6ca89e8ae1cfbd16  video 32cc21a387eb0865  non-zero 2528 2 colours
  unko A/B  149eaeba857117d8058d7bf9e39924368d34658b21e8dbcb19b88f8f5a6765ea  video 260c1a3eac35c8f5  non-zero 2528 2 colours

F-Zero (USA) (Beta), 120 frames NTSC
  ares A/B  3c00d1826c967a69f973eaf10060cf565e72cad4f1e4fa0d174d63bdff59009f  video e90970c67938f965  non-zero 0    1 colour
  Mesen A/B 3c00d1826c967a69f973eaf10060cf565e72cad4f1e4fa0d174d63bdff59009f  video e90970c67938f965  non-zero 0    1 colour
  unko A/B  f07f9de0f87fd1fe5a0422b2be825c0cec5e7cec03b5744220152dd41deb5bad  video d9ee297ff4a52325  non-zero 0    1 colour
```

All four run combinations of each pair score the same, because each engine's
two runs are byte-identical:

| Title | ares vs unko | Mesen vs unko | ares vs Mesen |
|---|---|---|---|
| Ardy Lightfoot (Japan) | 95.592 | 100.000 | 95.592 |
| F-Zero (USA) (Beta), 120 NTSC | 100.000 (blank-equal) | 100.000 (blank-equal) | 100.000 (blank-equal) |

**Ardy Lightfoot.** No engine is nondeterministic. ares is stably blank, not
"missing a 105x37 object": every pixel is black, VRAM at frame 119 is 0 of
65,536 non-zero bytes, and a 600-frame capture (frames 0..599) has one video
hash (`e90970c67938f965`) and its last frame is still black. The 105x37 box
(x 72..176, y 79..115) is exactly the bounding box of the 2,528 white pixels
that unko and Mesen draw; 2,528/57,344 = 4.408%, hence 95.592% exact against a
black ares. That is a blank-vs-content score, not agreement between renderers,
so it cannot show that "unko is not the outlier". The blank is NTSC-specific:
`ARES_REGION=PAL` on the same Japan ROM renders a 4-colour frame (hash
`727a807f7d85ab09`). ares NTSC producing no VRAM content is stable and
reproducible; it is an ares-side finding, but it is not a localized rendering
bug with content in VRAM.

**F-Zero (USA) (Beta).** No engine is nondeterministic, and the committed
23.500 is not stale: it is the same ares binary under a different region.
With `ARES_REGION` unset, ares captures this ROM as PAL (a 649,728-byte
564x288 frame), stably: two PAL runs and one no-region run all produce
SHA-256
`110874882e4c465b99d58f5e27b896a3cd43f5329a3db8b5076da270eeccccd9`, video
hash `e404b6c8c562b061`, 258 colours. `diff-frame.py` with its default NTSC
geometry (564x242, crop 26,9) over that PAL frame scores exactly **23.500%**,
`uniform: mixed`; the correct PAL crop (288 rows, `(22,29)`) scores 14.057%,
still against an all-black unko frame. At 120 NTSC frames ares, Mesen and unko
are all black, so the 100.000 row is blank-equal. ares NTSC does render later:
in a 600-frame run the first non-black video hash is frame 127 and the final
frame has 258 colours, so 120 frames is simply before this beta boots in NTSC.

**Determinism conclusion.** Video is deterministic for all three engines on
both titles; ares' audio trace field is not (e.g. Ardy run A/B audio hashes
`04f68e4c813074ef` / `7be1785c61630f7f`), so use `cmp frame.raw` for the video
determinism claim and do not compare whole traces. Audio determinism was not
investigated here.

**Limitations.**

- Hi-res frames: `getScreenSize()` is 512x478 with the 448-line picture at
  rows 14..461. The converter refuses them rather than emit a misaligned frame.
- Overscan: when the game sets SETINI overscan, Mesen draws 239 lines at rows
  0..238. The converter refuses those too; both need a separate crop measured
  against ares. `Operation Logic Bomb (USA)` and `Super Mario World (Europe)`
  hit this at 120 frames.
- Power-on state: `AllZeros` is deterministic but is not ares/unko's
  Deterministic Entropy seed, so frames that display uninitialised VRAM/CGRAM
  (Frogger, Aerobiz) differ from ares by construction. Such rows are not a valid
  oracle comparison.
- Coprocessor firmware: MesenCE's DSP-1 path needs `dsp1.rom`; without it
  `InitCoprocessor` returns null and the game renders blank. `Michael
  Andretti's Indy Car Challenge` shows content in ares and black in both unko
  (no `DSP1_ROM`) and Mesen, a firmware-availability difference rather than a
  rendering disagreement.
- Region: Mesen auto-detects NTSC/PAL from the ROM header; the converter reads
  the region from `emu.getState()` and picks the matching ares canvas. There is
  no override switch in the capture.

## NES oracles: what this machine can run (survey, 2026-12-04)

Four further emulators were checked against the existing headless capture
interface (`<rom> <frames> <outdir>` -> `frame.raw.idxseq` + `trace.txt`).
No emulator source was read: each interface below was found by installing the
shipped build and running it, its `--help`, its own config files and its
shipped manuals.

| Emulator | Install on this host | Headless capture path | Verdict |
|---|---|---|---|
| FCEUX 2.8.0 (current; upstream `v2.8.0`, 2026-11-21) | `brew install fceux` (bottle, Qt6 + SDL2) | `--loadlua`; the Lua sandbox has `io` and `gui.gdscreenshot()` returns the raw 256x240 framebuffer | **built** |
| Mednafen 1.32.1 (current; upstream 1.32.1, 2024-04-05) | `brew install mednafen` (bottle, SDL2) | `-qtrecord` with `qtrecord.vcodec png` records every rendered frame losslessly; `ffmpeg` extracts it | **built** (bonus, not in the original list) |
| Nestopia UE — **oracle is the libretro core** at `refs/nestopia-libretro`, `d613c2c` (`NST_VERSION "2.0.0"`) | build the libretro core from `github.com/libretro/nestopia` (0ldsk00l's `2.0.0` tag is win32-only and has no `libretro/`; the Homebrew `nestopia` GUI 1.53.2 is **not** the oracle and cannot dump a frame) | the libretro core exposes `retro_run`/`video_refresh`; `nestopia-capture.sh` drives it through `dlopen` and records the raw framebuffer | **built** (libretro core) |
| puNES 0.111 | `flatpak install flathub io.github.punesemu.puNES` | Qt GUI, no CLI output (`--help` prints nothing), no window appeared under `cage`, screenshots are GUI-only | not built |
| NintendulatorNRS | Windows only; no host binary and no host Wine (a Fedora container has wine 11.0 in its repos) | GUI-only; would need Wine plus input injection | not built |

Effort ranking (lowest first): FCEUX (Lua writes the framebuffer, no palette
guesswork once palette RAM is reconstructed), Mednafen (CLI-only recording;
palette and overscan measured from its own output), Nestopia (libretro core +
tiny dlopen driver, native index through its `raw` palette; see below), puNES
(GUI input), NintendulatorNRS (Wine + GUI input).

## NES: Mesen headless capture (PAL sprite placement)

`mesen-capture.sh` mirrors `ares-capture.sh` for the local Mesen 2 build and
writes the same index layout:

```sh
tools/snes-oracle/mesen-capture.sh ROM.nes 124 /tmp/mesen-cap
# frame.raw.idxseq  all frames, u16 LE 9-bit NES indices
#                   (emphasis << 6 | colour), 256x240 each
# frame.raw.idx       last captured frame
# trace.txt           frame <absolute Mesen frame> <fnv1a of the u16 bytes>
# info.txt            region, absolute frame range, emphasised frame count,
#                     unmatched- and ambiguous-pixel counts
```

**Mechanism.** Mesen's Lua sandbox disables `io`/`os`/`dofile`, so a script
passed with `--lua` is the automation path and stdout is the only output. The
script must call `emu.resume()`; without it the registered `endFrame` callback
never fires. A window has to exist, so the harness runs Mesen under `cage` with
the headless Wayland backend, and `DOTNET_ROOT` must point at the runtime.
Mesen's Lua host attaches a few frames after boot, so the capture starts at an
absolute frame of 1-5 rather than 0; `trace.txt` records the real number and
`mesen_compare.py` aligns on it.

The frame is Mesen's RGB screen buffer, inverted back to the PPU's 9-bit index
(`emphasis << 6 | colour`) with `mesen-palette.txt`. That 512-entry table
(8 emphasis states x 64 colours) is derived from the emulator itself, not from
its source: `derive-mesen-palette.py` runs the first-party
`emphasis_rom()` from `nes_palette_fixture.py`, which paints the backdrop with
each (emphasis, colour) pair in turn, and records `emu.getPixel(0, 0)`. The
table's emphasis-0 slice is byte-identical to the old 64-entry palette, and
`nes_emphasis.py` is the single decoder the Mesen and FCEUX converters share.

Mesen shades the RGB for emphasis, and the shading is not invertible on its
own: black stays black under every emphasis state, and a colour with a zero
channel can render identically under two states. `mesen-capture.lua` therefore
also logs every `$2001` write with its scanline (it watches $2000-$3FFF because
PPU registers mirror, and Mesen's callback range filter misses a single
address), so each scanline is decoded with the state the PPU used. Pixels no
live palette entry explains are written as `0xFFFF` and counted in `info.txt`;
the shared decoder also counts pixels reassigned from another emphasis state.
The Lua script emits, per frame, the 32 live palette bytes, one emphasis value
per scanline, a dictionary of the frame's unique RGB values and one dictionary
index per pixel, so the stdout stream stays about the size of the old dump.

```sh
tools/snes-oracle/mesen_compare.py --mesen /tmp/mesen-cap --mask pal \
  --index ares=/tmp/ares-cap/frame.raw.idxseq --index unko=/tmp/unko.idxseq
```

`mesen_compare.py` reports the best per-pixel agreement over a shift range and
the sprite-offset test: among pixels that differ at offset 0 on the scoring
mask, how many match when the engine is sampled two columns to the left of
Mesen (the engine drew the pixel 2 px **late**) or to the right (2 px **early**).

**Measured (frames 30..119, PAL mask for PAL titles).**

| Title | ares vs Mesen | unko vs Mesen | ares 2 px late? |
|---|---|---|---|
| Super Mario Bros. (World), NTSC control | 99.999891% (shift 0, 89/90 exact) | 99.999891% (shift -1, 89/90 exact) | n/a (6 px on row 0 only) |
| DuckTales (Europe), PAL | 99.102669% (14/90 exact) | **100.000000%** (shift -1, 90/90) | 48,564 / 48,640 = **99.844%** |
| Silent Service (Europe), PAL | 99.091785% (0/90 exact) | **100.000000%** (90/90) | 49,230 / 49,230 = **100.000%** |

The NTSC control's single non-identical frame differs by six pixels on row 0:
Mesen draws the top row of a sprite that ares and unko clip. Every other scored
frame is pixel-identical across all three engines, so the harness is sound. On
both PAL titles Mesen matches unko exactly and the entire ares difference is
the 2 px-late PAL sprite artefact, i.e. **Mesen places PAL sprites at the
hardware columns, not two pixels late**.


### Three more oracles (2026-12-04)

FCEUX (index space) and Mednafen (RGB space, see above) were run on the same
NTSC control and PAL titles.  `ares`/`unko` sequences are 120 frames captured
with `unko trace ... --indices-seq` and `ares-capture.sh`; the oracle captures
are `fceux-capture.sh` / `mednafen-capture.sh` at 120 frames.

| Title | Oracle | ares vs oracle | unko vs oracle | oracle 2 px late? |
|---|---|---|---|---|
| Super Mario Bros. (World), NTSC control | FCEUX | **100.000000%** (shift +2, 89/89 exact) | **100.000000%** (shift +1, 90/90) | n/a (0 differing pixels) |
| Super Mario Bros. (World), NTSC control | Mednafen | **100.000000%** (shift 0, 90/90 exact) | **100.000000%** (shift -1, 90/90) | n/a (0 differing pixels) |
| DuckTales (Europe), PAL | FCEUX | 99.104526% (14/89 exact) | **100.000000%** (90/90) | 47,925 / 48,000 = **99.844%** |
| DuckTales (Europe), PAL | Mednafen | 99.102669% (14/90 exact) | **100.000000%** (90/90) | 48,564 / 48,640 = **99.844%** |
| Silent Service (Europe), PAL | FCEUX | 99.091785% (0/90 exact) | **100.000000%** (90/90) | 49,230 / 49,230 = **100.000%** |
| Silent Service (Europe), PAL | Mednafen | 99.091785% (0/90 exact) | **100.000000%** (90/90) | 49,230 / 49,230 = **100.000%** |

The NTSC control is the gate for each harness: both new oracles reproduce every
scored frame of both engines exactly, so the harness is right and the PAL
difference is emulation.  On both PAL titles the new oracles agree with unko on
every scored pixel and match Mesen to the frame, and the entire ares difference
is the 2 px-late sprite artefact.  Silent Service's best shift ties across the
whole range because the screen is static (one unique frame in 30..119); the
offset fraction is the meaningful number there.

FCEUX and Mednafen differ in one place: FCEUX is captured as palette indices and
compares exactly; Mednafen is RGB because its index is unobservable, so a pixel
that one engine draws as `$0F` black and the other as `$0D` black counts as
equal (all ten blacks are `#000000` in its palette).  Both conclusions agree.


## NES: Nestopia libretro headless capture

Nestopia UE's GUI has no frame-dump interface, but its libretro core has a
clean one. `nestopia-capture.sh` builds a small `dlopen` driver
(`nestopia-capture.c`) that calls `retro_run` and copies each XRGB8888
framebuffer into `frames.raw`; `nestopia_capture.py` converts that to the same
u16 index sequence the other NES oracles write.

```sh
# build the core once (no GTK/SDL needed). HEAD is d613c2c / NST_VERSION 2.0.0;
# the fork has no release tags, so the commit is the version.
git clone https://github.com/libretro/nestopia.git /var/home/Lordra/ai/refs/nestopia-libretro
make -C /var/home/Lordra/ai/refs/nestopia-libretro/libretro -j"$(nproc)"
# -> /var/home/Lordra/ai/refs/nestopia-libretro/libretro/nestopia_libretro.so

# The script defaults to that core; NESTOPIA_CORE=<path> overrides it.
NESTOPIA_CAPTURE=1 tools/snes-oracle/nestopia-capture.sh ROM.nes 120 /tmp/nestopia-cap
# frame.raw.idxseq  all frames, u16 LE native NES indices, 256x240
# trace.txt         frame <n> <fnv1a of the u16 bytes>
# info.txt          region, geometry, source
# frames.raw        the RGB24 dump the indices came from
```

**Why the index is exact, not a nearest-colour guess.** The driver pins
`nestopia_palette=raw`, a mode the core documents: each output pixel's RGB
channels carry the PPU's raw chroma (0..15), level (0..3) and emphasis
(0..7), so R=chroma*255/15, G=level*255/3, B=emphasis*255/7. Decoding recovers
the native 9-bit index `emphasis << 6 | colour` exactly. That is the same value
`unko trace --indices-seq`, `ares-capture.sh` and the emphasis-aware
Mesen/FCEUX captures write, so emphasis is preserved rather than collapsed
through a base palette (Mednafen still does that). The core negotiates
`RETRO_PIXEL_FORMAT_XRGB8888`; the driver converts to RGB24 in `frames.raw`.

**Configuration.** `nestopia_blargg_ntsc_filter=disabled` (the core's default is
`composite`) and `nestopia_overscan_*=0` (the default masks 8 rows top and
bottom) are required for a 1:1 256x240 picture. Region comes from the core
(`retro_get_region`), which reads the ROM header/database, so PAL dumps run at
50 Hz without an override. The capture is env-gated with `NESTOPIA_CAPTURE=1`
and `NESTOPIA_CORE` names the core (it defaults to the local 2.0.0 build from
the recipe above).

**Validation (Super Mario Bros. (World), 120 frames).** The screen-change
sequence is identical to ares and Mesen at their content offsets:

    nestopia  0 1 9 27 32 33 63 71 79 87 111 119
    ares      0   9 27 32 33 63 71 79 87 111 119   (100.0000%, shift 0)
    mesen     0   6 24 29 30 60 68 76 84 108 116   (99.9999%, shift -3; absolute +3)
    unko      0 1 2 10 28 33 34 64 72 80 88 112    (100.0000%, shift +1 after unko's extra boot frame)

Nestopia vs ares is 100.0000% over frames 30..119 (and 1..59); Nestopia vs
Mesen is 99.9999% (six pixels in 90 frames); unko vs Nestopia is 100.0000% at
the constant +1 offset. That is the control that licenses using Nestopia as a
fifth renderer.

**Version and the 2026-12-08 re-check.** The capture path runs the **libretro
fork**, not 0ldsk00l: the 0ldsk00l `2.0.0` tag is the win32-only legacy release
and has no `libretro/` directory (neither did 1.53.2). The Homebrew `nestopia`
GUI bottle (1.53.2) is **not the oracle**: it has no frame dump and is never run
by the harness. The oracle is the libretro core; the fork publishes **no release
tags** and tracks HEAD, so the pinned commit `d613c2c` (`NST_VERSION "2.0.0"`)
is the reproducibility anchor and a later `make` will drift. Rebuilding it is
bit-identical, so the 2026-12-07 arbitration already used 2.0.0. Re-measured on 2026-12-08, ten of the eleven
`arbitration.nestopia` rows reproduce exactly and no verdict changes. Ice
Hockey is the one title whose verdict depends on the version: the last
1.53.2-reporting core (`843360d`) scores unko/Nestopia **92.7281** there,
against **100.0000** on 2.0.0. Full recipe, ABI diff and per-title numbers:
`docs/emulator-tooling.md`, "Oracle refresh 2026-12-08".

NES ares captures use the same `ares-capture.sh` with `ARES_SYSTEM=Famicom`;
see `tools/ares-nes-accuracy/README.md` for the ledger and scoring tooling.

