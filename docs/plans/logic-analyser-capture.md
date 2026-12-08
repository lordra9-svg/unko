
# Logic-analyser capture plan: the vblank flag and NMI dot

**Status: plan.** The purpose-built ROM (`tools/snes-oracle/gen-read-tick-pin-rom.py`) pins the `$2002` read
independently of the instruction stream and shows the software engines split: ares flag visible dot 0 / NMI
dot 2, Mesen and nestang dot 1 / dot 1. No further software can settle it. This plan captures the real 2C02.

## Objective

On a real NTSC NES running the pin ROM, measure:
1. the PPU dot at which a `$2002` read first returns bit 7 set (flag visibility dot);
2. the dot at which the CPU `/NMI` pin is asserted (NMI dot);
3. the dot at which the flag clears / the line releases;
and compare to ares (0/2), Mesen (1/1), nestang (1/1).

## Equipment

| item | why | rough cost |
|---|---|---|
| NTSC NES (front- or top-loader) | the 2C02 and 2A03 under test | $50-100 |
| Flash cart (EverDrive N8 / N8 Pro, or PowerPak) | runs the NROM pin ROM; mapper 0 | $100 |
| Logic analyser, >= 8 channels, >= 50 MHz, 100 MHz preferred | dot = 5.37 MHz; sample >= 8x for clean edge counting | $100-400 |
| Sigrok/PulseView | open-source capture and decoding | free |
| Probe clips / a cartridge breakout | access the buses | $30-60 |
| Soldering iron + fine wire | the CPU `/NMI` is not on the cartridge edge | already owned |

Total roughly $300-650, one to two days of setup and capture.

## Signals to capture

The flag is internal; observe its consequences and the timing references:

```
CPU /NMI           1 ch   the NMI line the PPU drives (CPU pin 6 / motherboard pad)
CPU /RD, /WR       2 ch   the $2002 read cycle and data direction
CPU A0-A2 + D7     4 ch   decode $2002 and the bit-7 value at the read (or PPU A0-A2 / PPU D7)
PPU /RD, /WR       2 ch   confirm the PPU register access (optional cross-check)
PPU A12            1 ch   the sprite/pattern fetch line: a reliable per-line dot reference
PPU master clock   1 ch   21.477 MHz: count master clocks -> dots exactly (100 MHz sampling)
```

Minimum usable set: CPU `/NMI`, CPU `/RD`, CPU A0-A2, CPU D7, PPU master clock (6 channels). Add PPU A12 if
the master clock is hard to reach.

The CPU `/NMI` is **not** on the cartridge connector; it must be probed on the motherboard (a fine wire to the
CPU pin or the PPU's NMI output pin). The cartridge edge has the CPU/PPU address and data buses and the PPU
`/RD`/`/WR`, which is why a breakout cart helps for the rest.

## Procedure

1. Flash the pin ROM (read variant first) with the EverDrive; boot to the ROM.
2. Trigger on the first `$2002` read after a stable frame (CPU `/RD` low with A0-A2 = 2); capture 2-3 frames
   at 100 MHz.
3. Repeat with the nmi variant and trigger on `/NMI` falling.
4. Save the captures (Sigrok `.sr`) and export a CSV/VCD to the repo-adjacent evidence cache, not the repo.

## Analysis

- Count master clocks from the PPU frame start (pre-render line 261 dot 0, or the first fetch pattern) to each
  event; 4 master clocks = 1 dot, 12 = 1 CPU cycle.
- Decode the `$2002` read: the dot of the CPU `/RD` cycle and the data bit 7 at that cycle; the APU-anchored
  ROM sweeps the read by 1 dot per frame, so each frame's read dot is known from the ROM's schedule.
- Decode `/NMI`: the first master clock where it goes low; convert to dot.
- Build the table: read dot -> bit 7 (last 0 / first 0x80), NMI dot, clear dot.
- Cross-check against the emulator tables; the disagreement is exactly one dot locally, so the capture must be
  unambiguous (sample at 100 MHz, no aliasing; repeat three runs).

## What it decides

- If the real NES flag is visible at dot 0 and NMI at dot 2: ares is right; the phase model's ares ordering
  is hardware-faithful and Dynamite/Snake are ares-parity rows.
- If flag 1 / NMI 1: Mesen and nestang are right; the phase model's flag-dot split is ares-specific and the
  scheduler should not adopt it as hardware truth.
- Either way, the read-tick ownership for Dynamite/Snake gets a hardware reference, and stage 3 can be
  re-evaluated against it rather than against ares alone.

## Risks

- Probing the motherboard voids nothing but is fiddly; the CPU `/NMI` and PPU pins are fine-pitch.
- The NES's PPU dot counter is not exposed; the master clock and A12 pattern are the reconstruction path, and
  the first-frame alignment must be established from the ROM's known schedule (the APU anchor gives it).
- A front-loader's cartridge slot is easier for a breakout; a top-loader is easier to open.
- This is measurement hardware; it cannot be done in the repository. The deliverable is the capture + decoder,
  not a code change.

## If a MiSTer is already owned

SignalTap on the FPGA (or the nestang RTL, already done) is a cheaper intermediate. It is an implementation,
not the 2C02; the real NES remains the arbiter. The nestang result (dot 1 / dot 1) is already recorded.