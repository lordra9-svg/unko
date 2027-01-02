# Unko

A multi-platform, multi-core emulator shell in Rust with three isolated,
independently usable cores: NES (`unko-nes`), SNES (`unko-snes`) and N64
(`unko-n64`). The base `unko_core::Core` contract is system-generic; system-
specific controls live in the `unko-*-api` extension traits. Each core has no
dependency on the shell, so it can back an independent emulator (see
`docs/nes-core.md` and `docs/snes-core.md`).

> Formerly `multi-emu` / `multiemu`. Host crates: `unko-core`, `unko-rom`,
> `unko-cli`, `unko-app`. NES core: `unko-nes`. Adapter: `unko-nes-host`
> (registry id `nes_accuracy_core`). SNES core: `unko-snes`.

**Repository:** <https://github.com/lordra9-svg/unko>
**Compatibility:** [per-game tracker](https://lordra9-svg.github.io/unko/) · [evidence notes](docs/compatibility.md)
**Security:** [`SECURITY.md`](SECURITY.md) · audit: [`docs/security.md`](docs/security.md)

[![CI](https://github.com/lordra9-svg/unko/actions/workflows/ci.yml/badge.svg)](https://github.com/lordra9-svg/unko/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/lordra9-svg/unko)](https://github.com/lordra9-svg/unko/releases)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

## Status

The shell is usable end-to-end: library scanning, a Dolphin-inspired desktop
UI, GPU shaders, speed controls, cheats, ten named save-state slots with
thumbnails, exact rewind, 0-4 frame run-ahead and input-movie recording. It
runs the NES core headlessly or in a window, outputs RGBA video and f32 audio,
plays through cpal, accepts keyboard/SDL3 gamepad/touch/peripheral input,
records WAV/PNG/GIF and verifies determinism. FDS images use a user-supplied
`disksys.rom`. The same UI builds for Windows, macOS, Linux, iOS and Android.
An offscreen wgpu/Vulkan renderer and opt-in wgpu presenter are available
behind `--features vulkan`; the glow path remains the default presenter.

The three cores are independent crates: `unko-nes`, `unko-snes` and
`unko-n64` do not depend on `unko-core`, the app or each other. The host crates
(`unko-*-host`) are optional `unko_core::Core` adapters. Integration guides:

- NES: [`docs/nes-core.md`](docs/nes-core.md)
- SNES: [`docs/snes-core.md`](docs/snes-core.md)
- N64: scaffold status and validation limits in
  [`docs/n64-validation.md`](docs/n64-validation.md)

Accuracy milestone **A5** is complete. The **A6/A7** NES breadth and capture
work was frozen on 2026-11-16 and reopened by the December accuracy campaign;
its measured state is the NES section below. VS. System and PlayChoice-10
remain paused by the owner pending a 2C05 title, a good DualSystem dump and
PC10 images.

The SNES track: the isolated `unko-snes` crate has ROM parsing and checksum
validation, LoROM/HiROM/ExLoROM/ExHiROM mapping, a cycle-stepped 65C816, the
full SPC700, an APU wrapper with IPL/ports, the S-DSP voice pipeline with
bit-exact pre-resampler PCM on the blargg oracle, a dot/scanline PPU with modes
0-7, hires, interlace, sprites, windows, mosaic, subscreen/colour math and
HDMA, S-CPU DMA/HDMA, APU timers, and the SuperFX, SA-1, SDD1, SPC7110, CX4,
DSP-1/2/3/4, OBC1 and MSU1 (data + 44.1 kHz audio) coprocessors.

Every reference title is **pixel-identical to the calibrated ares oracle**:
Super Mario World 600/600 presents (the last one uses the documented per-title
HDMA phase calibration), Zelda / Super Mario All-Stars / F-Zero / Donkey Kong
Country / Chrono Trigger 1200/1200, Mega Man X3 and Star Fox 10000/10000, and
Mega Man X2 9996/10000 with only three proved torn presents excluded. The 212
test-ROM baseline and the `unko-snes` test suite are green. The hardware-derived AccuracySNES cart passes end to end: **311 pass / 0 fail** on both the
NTSC and PAL builds (one regional skip each, 35 unscored golden vectors), plus the dedicated
**HiROM 2/2** and **ExHiROM 1/1** mapping carts. Retail-music audio is measured per title against ares'
pre-resampler stream with its exact DSP thread clocks: **all seven reference
titles are bit-exact on the 600-frame gate in the default configuration**
(Donkey Kong Country, Zelda, F-Zero, Castlevania IV, Super Mario All-Stars,
Chrono Trigger and Mega Man X2; 0 differing samples over 639,656 interleaved
i16). The S-SMP schedule and DSP phase are selected from the cartridge header
(CX4 carts use the thread-clock/pull schedule and phase 2; others use
plan/credit and phase 0), which resolved the earlier per-title residuals. The
SNES ledger in `docs/snes-accuracy-divergences.md` keeps the detailed history. The reference oracles are
ares (primary, ISC), MesenCE (GPL-3.0, black-box), Mednafen 1.32.1 (GPL-2.0,
black-box) and RustySNES (Apache-2.0).

Reference gates:

- `nestest` golden log: **8,980 / 8,980** lines exact
- blargg `instr_timing`, `instr_basics`, `cpu_exec_space`, `cpu_dummy_reads`
  and the five `cpu_interrupts_v2` singles: pass
- `ppu_vbl_nmi` **12/12**, `ppu_sprites` **19/19**, blargg APU/DMC **13/13**
- mapper matrix (Holy Mapperel, blargg MMC3, MMC5, VRC2a, MMC1-A12):
  **65/65**
- AccuracyCoin v3.1.0 isolated: **146/146 non-DRAW**, 0 failed, 5 DRAW skips
- `cargo test --workspace`: **1,175 passed, 0 failed** (6 ignored); clippy/fmt clean
- VS. System: mapper 99, cabinet input, UniSystem/DualSystem parsing,
  2C03/2C04/2C05 palettes and 2C05 security; 13 repaired local images boot
  (including Gumshoe's outer bank)

Licensed-library audit (7,101 images):

| Scanned | Loaded | Unsupported mapper IDs | Load/run failures | Draw @ 120 |
|---:|---:|---:|---:|---:|
| 7,101 | 7,073 (99.6%) | 0 | 28 (truncated dumps) | 6,503 |

SNES library sweep (2026-11-25, 300 frames per image, batches of five):

| Scanned | Loaded + completed | Failures | LoROM / HiROM / ExHiROM | NTSC / PAL | Countries |
|---:|---:|---:|---|---|---|
| 500 | 500 | 0 | 370 / 125 / 5 | 381 / 119 | Japan 196 · USA/Canada 185 · Europe 119 |

The 500-image sample is deduplicated by SHA-256, includes strict and lenient
headers, and is a boot/load smoke sweep rather than a pixel/audio oracle:
[`docs/snes-library-scan.md`](docs/snes-library-scan.md).

Full No-Intro import (2026-11-25, 21,983 archives, 30-frame smoke):

| Supported runs / verified | Load/run failures | Unsupported formats | Page |
|---:|---:|---:|---|
| 14,207 | 329 | 7,447 | [`Compatibility tracker`](https://lordra9-svg.github.io/unko/) |

Accuracy uses **ares as the primary oracle**; RustyNES remains a secondary NES
cross-check. Re-runs now compare the PPU's native **NES palette indices** over
frames 30+ (`video_pct`), which removes per-emulator RGB palette differences;
records not yet revisited keep their historical steady-geometry values. The
A-Z walk-through re-measured 893 games: 669 are at >=99% index agreement (324
exactly 100%), and the actionable below-100 list fell from 2,699 to 529 (that
walk-through's figure; the current count is 97 - see NES compatibility and
accuracy). The first full ares NES pass (7,101 headered images) measured 7,069
with 32 errors and 61.8% at 100% on the older metric. The RustyNES pass measured
6,726 / 7,101 with 72.7% steady-state; Argus exposed a RustyNES mapper-87
rendering defect
while ares matched Unko. Full SNES stage (ares; 4,642
archives, totals count ledger rows (duplicate rows can exist for identical content); latest full rescan19 on 2026-12-24
on `aab158a8` after the timer-2 reset on `$F1` writes fix; earlier full
rescan18 was on `9bcbb703` with the EVENT-CC92 competition-cart fix
`8f24289a`, plus the serial 2026-12-24 Derby Stallion 96 update after the
BSC-1A5M-02 3 MiB mapping fix `f704cd45`, plus the serial PowerFest 94
competition-cart update after the EVENT-PF94 board model `680f9acf`, plus the
serial Super Siika update after the ares-performance CGRAM latch fix
`b7651a4c`, plus the serial Best of the Best Championship Karate update after
the PPU write-only register open-bus/MDR read fix `2d3d8f06`, plus the serial
Pagemaster update after the HTIME=0 H-IRQ poll alignment fix `73f39740`):
**4,299 scored, no
harness errors**, **99.7%** exact video on the row own metric (4,288), **99.7%**
raw-audio exact over scored rows (4,288; 4,290 over all rows), **99.5%** both
exact (4,279), **11** rows below 100 (10 unique contents), **11** audio rows
below 100 (11 unique contents) and **18** unscored. The unscored split is 15 non-game/unloadable images (11
enhancement-chip/BIOS images, a headerless Satellaview program with two
Cassette Kensaki title rows sharing one SHA, and two 8 KiB throughput dumps)
plus 3 real game rows with no score (Aladdin 2000 ares capture failed, Natsume
Championship Wrestling blank-differing excluded, Pocky & Rocky
ours-never-rendered). The 2026-12-19 full corrected refresh re-measured the
4,114 rows still carrying 2026-12-13 measurements; the ST018 attach gate was
fixed (14 regressions and 15 newly unscored rows restored), the layout fix
recovered 17 below-100 rows, the DSP firmware selection fix recovered Planet's
Champ and Top Gear 3000 (Europe), and the three
Smash Tennis / Super Family Tennis rows were rescored 100.000 video after the
standard-gamepad data2 auto-poll fix (Smash Tennis audio 98.7152 twice, Super
Family Tennis audio 100.000). The raw-audio alignment pass fixed the
equal-probe offset tie in `tools/snes-oracle/diff-audio-raw.py` (offset 0
instead of the -max_offset boundary) and its skipped final probe window,
re-measured all 206 rows with numeric audio below 100 at their stored frame
rules and recovered 92 rows to 100.000 audio (4,095 -> 4,187 exact audio over
all rows); the subsequent 2026-12-21 to 2026-12-24 full rescans raised exact audio to
4,277 over all rows (4,275 scored) by rescan18, meeting the 4,250 exact-audio
target by 27 rows, with the remaining 24 audio rows characterised in
`docs/plans/snes-zero-triage.md`. The
2026-12-23 rescan9 after the LoROM/ExLoROM SRAM bank bit mapping fix
(`647eeff8`) gained Thoroughbred Breeder III (Japan) video 99.608 -> 100.0
(serial-verified), bringing exact video to 4,258 and both exact to 4,224. The
2026-12-23 rescan10 after the OAM biased-Y + `$213C` actual 2-clock latch +
HDMA timing fix (`380157eb`) gained 7 audio rows and 3 video rows (Star Glider
(Japan) (Demo) and (Demo) (1992-09-23) 99.972 -> 100 and Shodan Morita Shougi
(Japan) 91.445 -> 100, serial-verified), bringing exact video to 4,261, exact
audio to 4,269 over all rows (4,267 scored) and both exact to 4,234;
Daibakushou Jinsei Gekijou - Dokidoki Seishun Hen (Japan), Hercules (USA)
(Pirate) and Pipe Dream (Japan) moved slightly lower while staying non-exact,
4 stale pass-B method rows were skipped, the 11 enhancement-chip rows were
kept, and Aladdin 2000's capture failure left its already-unscored row
unscored. The 2026-12-23 rescan11 after the CGRAM low-byte latch fix
(`e4cd52c3`) gained 3 video rows (Bug's Life, A (USA) (Pirate) 89.732 -> 100,
Emmitt Smith Football (USA) 99.721 -> 100, Porky Pig's Haunted Holiday (USA)
(Beta 2) (Subgames) 79.688 -> 100); Super Siika (World) (Aftermarket) (Unl)
improved 60.915 -> 61.731 without reaching 100; audio was unchanged. The 4
stale pass-B method rows (Hayazashi Nidan Morita Shougi (Japan), Mega Man X2
(USA), Mega Man X3 (USA), Power Rangers Zeo - Battle Racers (USA)) were
skipped so the existing 120/last method and values remain; all four stay 100
video (including Power Rangers Zeo - Battle Racers 100.0, so no Zeo
regression), whereas the fresh pass-B rows had proposed 400 frames. The 11
enhancement-chip rows were kept and Aladdin 2000's capture failure left its
already-unscored row unscored, bringing exact video to 4,264, both exact to
4,237 and below-100 video rows to 35 (34 unique contents). The 2026-12-23
rescan12 after the GSU RAM 0xFF power-on fix (`3449af71`) gained Super Mario
World 2 - Yoshi's Island (Europe) (En,Fr,De) video 99.475 -> 100.0; Stunt Race
FX (USA) (Rev 1) audio improved 54.5977 -> 70.4609 and Wild Trax (Japan) (En)
(Rev 1) audio improved 54.6009 -> 69.7459 (both still non-exact). Two transient
full-rescan oracle capture failures were serially re-verified at 100.0 video /
100.0 audio and restored: Pachi-Slot Land - Pachipachi Coin no Densetsu
(Japan) and Sonic The Hedgehog (USA) (Pirate) (Alt). The 4 stale pass-B method
rows (Hayazashi Nidan Morita Shougi (Japan), Mega Man X2 (USA), Mega Man X3
(USA), Power Rangers Zeo - Battle Racers (USA)) were skipped keeping their
existing 120/last rows; the 11 enhancement-chip rows were kept and Aladdin
2000's capture failure left its already-unscored row unscored, bringing exact
video to 4,265, audio exact unchanged at 4,269 over all rows (4,267 scored),
both exact to 4,238 and below-100 video rows to 34 (33 unique contents).
The 2026-12-24 rescan18 full scan on `9bcbb703` (direct colour `6aebf52e`,
HDMA live state `0885511e`, mosaic `f3d713db`, display power-on `ebd0c84c`,
open-bus MDR `7e7440de`, mode7 hflip `7f5659f7`, vblank re-arm `9bcbb703`)
was merged with the EVENT-CC92 competition-cart fix `8f24289a`; intermediate
rescans 13-17 were superseded by rescan18 and are not recorded as full ledger
history. Video gained 100 on 16 rows (Ardy Lightfoot (Japan) 95.592 -> 100,
Blues Brothers, The (Japan) (En) 97.618 -> 100 and (USA) 97.543 -> 100, Deae
Tonosama Appare Ichiban (Japan) 0 -> 100, Energy Breaker (Japan) 13.395 -> 100,
Hameln no Violin Hiki (Japan) 94.362 -> 100, Hanafuda Ou (Japan) 92.777 -> 100,
Itoi Shigesato no Bass Tsuri No. 1 (Japan) 99.648 -> 100, JWP Joshi Pro Wres -
Pure Wrestle Queens (Japan) 90.47 -> 100, Nakajima Satoru Kanshuu - Super F-1
Hero (Japan) 9.375 -> 100, Pachinko Monogatari - Pachi-Slot mo Aru deyo!!
(Japan) 96.917 -> 100, Rin Kaihou Kudan no Igo Taidou (Japan) 93.715 -> 100,
Romance of the Three Kingdoms II (USA) 98.314 -> 100, Super Sangokushi II
(Japan) and (Rev 1) 96.6 -> 100, Wondrous Magic (Japan) 95.592 -> 100). Audio
gained 100 on 8 rows (Deae Tonosama Appare Ichiban (Japan) 99.4291 -> 100,
Hana no Keiji - Kumo no Kanata ni (Japan) 89.3343 -> 100, Nintendo Campus
Challenge 1992 (USA, Europe) (Competition Cart) 99.5988 -> 100, Nintendo
Challenge (Japan) (En) (Competition Cart) 99.5988 -> 100, Radical Psycho
Machine Racing (USA) (Beta) and (Beta) (1991-08-14) 82.3966 -> 100, Super
Bases Loaded (USA) 62.5612 -> 100, Super Professional Baseball (Japan) 92.7256
-> 100). Non-exact audio shifts were Hercules (USA) (Pirate) 71.601 -> 71.1156
and Pipe Dream (Japan) 68.3673 -> 70.9999. Nintendo Challenge (Japan), Nintendo
Campus Challenge 1992 and Magical Quest (Europe) (Rev 1) were serially
re-verified on `8f24289a` at 100.0 video/audio; without EVENT-CC92 the
competition carts showed 0 video / 68.6 audio. The 4 stale pass-B method rows
(Hayazashi Nidan Morita Shougi, Mega Man X2 (USA), Mega Man X3 (USA), Power
Rangers Zeo - Battle Racers (USA)) were skipped, retaining their 120/last rows
at 100.0, the 11 enhancement-chip rows were kept and Aladdin 2000's capture
failure left its already-unscored row unscored. At rescan18 exact video is
4,281, audio exact is 4,277 over all rows (4,275 scored), both exact is 4,261
and below-100
rows are 18 video (17 unique contents) and 24 audio (24 unique contents); the
4,250 exact-audio target is met at 27 rows above target.
The 2026-12-24 BSC-1A5M-02 3 MiB mapping fix (`f704cd45`) was applied serially
after rescan18 (not a second full rescan): Derby Stallion 96 (Japan) video went
68.867 -> 100.0 (audio 100.0, serial-verified at 120 frames), while Sound Novel
Tsukuru (Japan) was already 100/100 without change. That is +1 exact video and
+1 both exact with audio unchanged: exact video is now 4,282, audio exact is
4,277 over all rows (4,275 scored), both exact is 4,262 and below-100 rows are
17 video (16 unique contents) and 24 audio (24 unique contents); the 4,250
exact-audio target remains met at 27 rows above target.
The 2026-12-24 EVENT-PF94 PowerFest 94 competition board model (`680f9acf`) was
applied serially after rescan18 (not a second full rescan): both PowerFest 94
(USA) Competition Cart rows (1m and 10k points) went 71.402 -> 100.0 video and
25.2826 -> 100.0 audio at 400 frames, serial-verified on the final binary. That
is +2 exact video and +2 exact audio over all rows (+2 scored audio) and +2 both
exact: exact video is now 4,284, audio exact is 4,279 over all rows (4,277
scored), both exact is 4,264 and below-100 rows are 15 video (14 unique
contents) and 22 audio (22 unique contents); the 4,250 exact-audio target is
met at 29 rows above target (all rows).
The 2026-12-24 ares-performance CGRAM latch behavior fix (`b7651a4c`,
cherry-pick of `5fd1ec3e`) was applied serially after rescan18 (not a second
full rescan): Super Siika (World) (Aftermarket) (Unl) video went 61.731 ->
100.0 while audio stayed 100.0 at 120 frames, serial-verified on the final
binary. That is +1 exact video and +1 both exact with audio unchanged: exact
video is now 4,285, audio exact is 4,279 over all rows (4,277 scored), both
exact is 4,265 and below-100 rows are 14 video (13 unique contents) and 22
audio (22 unique contents); the 4,250 exact-audio target remains met at 29
rows above target (all rows).
The 2026-12-24 PPU write-only register open-bus/MDR read fix (`2d3d8f06`,
cherry-pick of exp `377f99e3`, matching ares `PPU::readIO`) was applied serially
after rescan18 (not a second full rescan): Best of the Best - Championship
Karate (Europe), (Europe) (Beta 1) and (Europe) (Beta 2) video all went
42.259 -> 100.0 while audio stayed 100.0 at 120 frames, serial-verified on the
final binary; the USA variant was already 100/100. That is +3 exact video and
+3 both exact with audio unchanged: exact video is now 4,288, audio exact is
4,279 over all rows (4,277 scored), both exact is 4,268 and below-100 rows are
11 video (10 unique contents) and 22 audio (22 unique contents); the 4,250
exact-audio target remains met at 29 rows above target (all rows).
The 2026-12-24 HTIME=0 horizontal IRQ poll alignment fix (`73f39740`,
cherry-pick of exp `2fd18abf`, matching ares `CPU::irqPoll` hcounter-6) was
applied serially after rescan18 (not a second full rescan): Pagemaster, The
(USA) audio went 96.9201 -> 100.0 while video stayed 100.0 at 400 frames,
serial-verified on the final binary. That is +1 exact audio over all rows (+1
scored audio) and +1 both exact with video unchanged: exact video is 4,288,
audio exact is 4,280 over all rows (4,278 scored), both exact is 4,269 and
below-100 rows are 11 video (10 unique contents) and 21 audio (21 unique
contents); the 4,250 exact-audio target remains met at 30 rows above target
(all rows).
The 2026-12-24 rescan19 full scan on `aab158a8` (timer-2 reset on `$F1`
writes) re-measured all 4,317 rows. Audio gained 100 on 10 rows (Air Cavalry
(Europe) 99.2194 -> 100, Air Cavalry (USA) 98.5543 -> 100, Bishoujo Senshi
Sailor Moon - Another Story (Japan) 65.5647 -> 100, Daibakushou Jinsei
Gekijou - Dokidoki Seishun Hen (Japan) 95.7126 -> 100, Doom (USA) 92.5262 ->
100,
Isozuri - Ritou Hen (Japan) 82.2353 -> 100, NFL Football Game (USA) (Proto)
95.0774 -> 100, Super Off Road (Europe) 67.4353 -> 100, Super Off Road (Japan)
(En) 81.5877 -> 100, Taikyoku Igo - Goliath (Japan) 68.2277 -> 100); video was
unchanged. Non-exact audio shift was Pipe Dream (Japan) 70.9999 -> 70.6953.
Four rows whose parallel rescan scores were transient capture/timing artifacts
were serially re-verified and restored: Hat Trick Hero (Japan) (En) and Heiwa
Pachinko World 3 (Japan) at 100/100 @120 frames, Super Famista 4 (Japan) at
400 frames first-both-rendered and Tecmo Super NBA Basketball (USA) (SNS-XM) at
400 frames, all 100/100. The 4 stale pass-B method rows (Hayazashi Nidan
Morita Shougi, Mega Man X2 (USA), Mega Man X3 (USA), Power Rangers Zeo - Battle
Racers (USA)) were skipped, retaining their existing 120/last rows; the 11
enhancement-chip rows were kept and Aladdin 2000's capture failure left its
already-unscored row unscored. At rescan19 the ledger has 4,299 scored, exact
video 4,288, exact audio 4,290 over all rows (4,288 scored), both exact 4,279,
and below-100 rows are 11 video (10 unique contents) and 11 audio (11 unique
contents); the 4,250 exact-audio target is met at 40 rows above target (all
rows).
The 2026-12-25 serial HDMA fixes (`30135095` direction bit, `e39a37c5`
unconditional per-line HDMA reload read and inline HDMA-during-DMA timing)
left both changed rows non-exact: Pipe Dream (Japan) audio 68.5198 -> 70.6753
with video 100.0, and Hercules (USA) (Pirate) audio 71.1156 -> 71.1187.
Residual 113 exact is 102/113 unchanged and controls are 17/17. The ledger
at that point had 4,317 rows, 4,299 scored, 4,289 exact video (99.8%), 4,290
exact audio over all rows (4,288 scored; 99.7%), 4,279 both exact (99.5%),
10 video and 11 audio rows below 100, and 18 unscored.
The 2026-12-25 HDMA APU port write fix (`a7a5c16d`, cherry-picked from
`80612e46`) routes HDMA $2140-$2143 writes to the peer-owned APU: during
`Snes::step` the real APU lives in the `ApuPeer` while `self.apu` is a
placeholder, so HDMA channel writes to $2140-$2143 were lost. Writes are now
buffered with the HDMA trigger clock and applied to the peer in FIFO order
while synchronizing the S-SMP (ares `CPU::writeAPU` ares/sfc/cpu/io.cpp:158,
`SMP::portWrite` ares/sfc/smp/io.cpp:20,
`CPU::hdmaRun`/`Channel::hdmaTransfer` ares/sfc/cpu/dma.cpp:30-41,199-221).
Serial verification at 120 frames on the final binary: N-Warp Daisakusen
(World) (Aftermarket) (Unl) audio 24.3536 -> 100.0 (exact) and (World) (v1.1)
(Aftermarket) (Unl) audio 22.6873 -> 100.0 (exact), video stays 100.0.
Residual 113 exact is 102/113 -> 104/113, no exact losses; both N-Warp rows
gained and no other residual row changed; controls are 17/17. The ledger now
has 4,317 rows, 4,299 scored, 4,289 exact video (99.8%), 4,292 exact audio
over all rows (4,290 scored; 99.8%), 4,281 both exact (99.6%), 10 video rows
below 100 (9 unique contents), 9 audio rows below 100 (9 unique contents), and
18 unscored; the 4,250 exact-audio target is met at 42 rows above target (all
rows).
The 2026-12-15 corrected-alignment and below-100 passes remain in the ledger
history.
The 73.4% this line carried before was a 2026-11-25 headline that predates the
crop/alignment fixes and the index-metric rows; the ledger is the source of
truth. Details:
[`docs/accuracy-campaign.md`](docs/accuracy-campaign.md).

Details: [`docs/library-scan.md`](docs/library-scan.md).

Details: [`docs/accuracy-status.md`](docs/accuracy-status.md),
[`docs/accuracy-divergences.md`](docs/accuracy-divergences.md),
[`docs/snes-accuracy-divergences.md`](docs/snes-accuracy-divergences.md),
[`docs/snes-library-scan.md`](docs/snes-library-scan.md),
[`docs/library-scan.md`](docs/library-scan.md),
[`docs/accuracy-campaign.md`](docs/accuracy-campaign.md),
[`compatibility/README.md`](compatibility/README.md),
[`docs/compatibility.md`](docs/compatibility.md),
[`docs/mapper-audit.md`](docs/mapper-audit.md),
[`docs/test-rom-inventory.md`](docs/test-rom-inventory.md),
[`docs/oracle-feature-matrix.md`](docs/oracle-feature-matrix.md),
[`docs/emulator-tooling.md`](docs/emulator-tooling.md),
[`docs/systems.md`](docs/systems.md).

## NES compatibility and accuracy

Measured against the calibrated ares oracle (120 frames, palette-index, ±8
alignment; five independent renderers for arbitration). Generated report and
CSV: [`docs/nes-accuracy-not-100.md`](docs/nes-accuracy-not-100.md) and
[`.csv`](docs/nes-accuracy-not-100.csv); per-game page: the
[compatibility tracker](https://lordra9-svg.github.io/unko/).

- 2,644 unique measured ROM contents (2,853 policy-eligible rows deduplicated
  by SHA-256)
- 2,547 at 100.000% (96.33%); mean 99.9884%
- 97 below 100: 2 below 95, 5 at 95-99, 18 at 99-99.9, 72 at 99.9-100
- 36 unmeasurable: 20 boards ares cannot run, 7 malformed images, 7
  uniform-frame captures, 1 header/board mismatch, 1 mapper ares lacks
- 119 rows arbitrated: 88 ares-outlier + 31 unko-wins across five renderers
  (ares primary; Mesen, FCEUX, Mednafen, Nestopia)

### What is left to 100%

- **Phase class** — Dynamite Bowl x2, Iron Tank x2, Back to the Future II &
  III, Mito Koumon, Snake Rattle n Roll, Street Fighter 2010, and Bakushou's
  2 px residual: a CPU/PPU timing offset against ares. The opt-in phase model
  is gate-green but rejected as a default (it fixes some rows and loses
  others); the last one-dot question needs the logic-analyser capture in
  [`docs/plans/logic-analyser-capture.md`](docs/plans/logic-analyser-capture.md).
- **Genuine small differences** — Side Pocket (OAM content), Super Spy
  Hunter x2, Bayou Billy x2, Racket Attack (title-screen boot pose): sub-0.5%
  rendering/state differences, not mapper decoding.
- **The 72 at 99.9-100** — one- or two-pixel residuals, mostly the phase
  class.
- **The 36 unmeasurable** — external: oracle boards, malformed dumps, uniform
  captures. They are not unko defects.
- **Already fixed on the way** — mapper-33 mid-frame CHR switches (Bakushou
  95.10 -> 99.999), Bandai LZ93D50 IRQ reload (Famicom Jump II -> 100), plus
  the earlier Dendy output offset, GxROM CHR window and ±8 alignment.

Every remaining row is classified in
[`docs/plans/nes-below-100-triage.md`](docs/plans/nes-below-100-triage.md);
the phase-class route is in
[`docs/plans/phase-class-fix-plan.md`](docs/plans/phase-class-fix-plan.md).

## NetPlay

`unko-netplay` uses **GGRS** (`gschup/ggrs`) for rollback on direct UDP, UDP
hole punching and the `unko-relay` room server. GGRS owns input exchange,
repeat-last prediction, rollback scheduling, time synchronization and checksum
desync detection; the adapter maps its save/load/advance requests onto `Core`.
2-4 players, a unique slot per instance, a fixed 0-16 frame input delay, UPnP-
IGD mapping, STUN fallback and a manual public endpoint are supported. The
window reports the active engine, frame, confirmed frame, rollbacks, predicted
frames, deepest rollback and desync reports. Netplay disables rewind, movies
and run-ahead. The legacy input-framing session remains for tests and
`netplay_harness --engine legacy`. See [`docs/netplay.md`](docs/netplay.md).

## Project stats

| Metric | Value |
|---|---:|
| Workspace crates | 11 |
| First-party Rust lines | ~129,200 |
| Workspace tests | 1,175 pass, 0 failed |
| AccuracyCoin non-DRAW rows | 146 / 146 |
| NES contents below 100% (2026-12-08) | 97 of 2,644 |
| Licensed library images | 7,101 |

Measured on the local checkout, 2026-11-22. Test/accuracy figures are re-run in
CI; performance budgets are in [`docs/performance.md`](docs/performance.md).

## Layout

```text
crates/
  unko-core/         # generic Core, SystemId, registry, frame/audio/state types
  unko-rom/          # discovery, .zip/.7z/.rar, iNES/NES 2.0/UNIF metadata
  unko-nes/          # standalone reference-parity NES core
  unko-nes-api/      # NesCore: devices, FDS, Vs., debugger, filters
  unko-nes-host/     # Core + NesCore adapter
  unko-nes-dev/      # AccuracyCoin battery, mapper suite, harnesses
  unko-snes/         # standalone SNES core (CPU/PPU/APU/DSP + coprocessors)
  unko-rom-manager/  # standalone DAT audit, 1G1R, fixdat, rebuild
  unko-netplay/      # GGRS rollback, hole-punch/relay adapters, legacy session
  unko-cli/          # info/scan/run/text/verify/trace/diff/bench/corpus
  unko-app/          # desktop shell (Dolphin-inspired UX)
  xtask/             # Rust repository automation (former scripts)
```

Architecture, systems, roadmap, frontend, platform and licensing notes are in
[`docs/`](docs/); start with
[`docs/architecture.md`](docs/architecture.md) and
[`docs/roadmap.md`](docs/roadmap.md).

## Build and run

```sh
cargo build --release
cargo run -p unko-cli -- scan roms
cargo run -p unko-cli -- info "roms/.../game.zip"
cargo run -p unko-cli -- run "roms/.../game.zip" --frames 120 --out shot.ppm
cargo run -p unko-cli -- text "roms/.../test.nes" --frames 600
```

ROMs may be loose `.nes`/`.fds` files or inside ZIP/7z/RAR archives; `run`
writes the last frame as a binary PPM. `cargo run --release -p xtask -- pgo <rom-dir>` produces a
profile-guided build (about 10-13% faster).

## Desktop app

```sh
cargo run -p unko-app --release
cargo run -p unko-app --release -- --rom "roms/.../game.zip"
```

Library defaults to `roms/` under the portable data folder (`--roms DIR` to
change). Settings covers video/audio/palette/filters, controller ports, hotkeys,
paths and advanced core options. Start+Select opens the controller menu; single
Start/Select stay with the game. Keyboard: arrows, X=A, Z=B, Enter=Start,
Shift=Select, Space=pause, F5/F8=save/load, F9/F10=step, Backspace=rewind,
Tab=fast-forward, F11=fullscreen.

Port devices: NES Zapper, Arkanoid paddle, SNES/Subor mouse, Power Pad/Family
Trainer, Family BASIC/Subor keyboards, Famicom microphone, tape loopback,
Miracle Piano (SysEx replies and 49-key on-screen keyboard), Datach scanner
(X24C02/X24C01) and Four Score. The debugger shows CPU/PPU/APU state,
disassembly, palette/OAM and memory editors plus PC breakpoints.

The **ROM Manager** audits Logiqx/No-Intro DATs, selects 1G1R, exports
fixdat/CSV, verifies per-ROM matches, writes deterministic ZIP/7z sets and
rebuilds output. It is backed by the standalone `unko-rom-manager` crate and
has no dependency on the NES core or shell. See
[`docs/rom-manager-comparison.md`](docs/rom-manager-comparison.md).

The portable data root holds `unko.conf`, `roms/`, `saves/` and the FDS BIOS.
Resolution order: `--data-dir`/`--home`, `UNKO_HOME`/`UNKO_DATA_DIR`,
`--portable`, `unko.conf` beside the executable, CWD, writable executable
folder, then the platform data directory. Settings → Paths shows the active
root. Mobile entry points and packaging are in
[`docs/platforms.md`](docs/platforms.md).

## Testing, accuracy and benchmarks

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo run -p xtask -- license-audit
cargo run --release -p xtask -- snes-scan --dir roms/snes --frames 300 --batch 5
cargo run --release -p unko-cli -- bench --synthetic 3000 --min-fps 300
```

Tests needing public ROMs look under `test-roms/` and skip cleanly when absent;
no ROMs are committed. Save states are checked functionally across all 294
constructing mapper boards, plus byte-exact re-save for the common set.

AccuracyCoin (supply the ROM/catalog):

```sh
cargo run -p unko-nes-dev --release --example accuracycoin -- \
  test-roms/AccuracyCoin.nes test-roms/AccuracyCoin.tsv --isolated
```

Mapper suite (local RustyNES ROM tree):

```sh
cargo run --release -p unko-nes-dev --example mapper_suite -- \
  /path/to/rustynes/tests/roms
```

Current development-machine performance: synthetic NROM **~785 fps**
(13x real-time); the CI floor is 300 fps. See
[`docs/performance.md`](docs/performance.md).

## Embedding the NES core

`unko-nes` does not depend on `unko-core`, the CLI, the desktop shell or any
Unko state.

```toml
[dependencies]
unko-nes = { git = "https://github.com/lordra9-svg/unko", branch = "main" }
```

```rust
let mut nes = unko_nes::System::from_ines(&std::fs::read("game.nes")?)?;
nes.set_sample_rate(48_000.0);
nes.set_controller(0, 0);
nes.run_frame();
let rgba = nes.video();   // 256 × 240 RGBA8
let audio = nes.audio();  // mono f32 for the frame
# Ok::<(), Box<dyn std::error::Error>>(())
```

Save states, cheats and debugger helpers are default features;
`default-features = false` gives a lean core. For the host interface use
`unko-nes-host`, which implements `unko_core::Core` and
`unko_nes_api::NesCore`.

## Licensing and security

Project code is MIT. `unko-nes` includes ISC-licensed adaptations from ares;
see [`NOTICE`](NOTICE), [`licenses/`](licenses/) and
`crates/unko-nes/PROVENANCE.md`. Third-party crates are listed in `NOTICE`;
`xtask license-audit` checks the dependency license allowlist. Security
notes and the audit report are in [`docs/security.md`](docs/security.md).

This repository contains **no ROMs, BIOS images or copyrighted firmware**.
Bring legally obtained dumps.
