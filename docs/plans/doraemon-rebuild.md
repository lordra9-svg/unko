# What must change for Doraemon (Japan) (Rev 1) to score

Measured 2026-12-01. This answers one question: what would have to be *rebuilt* for this title to reach
100%, based on measurements rather than hypotheses. Five earlier explanations were each refuted; the
ones below survive their own tests.

## Current state

| build | score |
|---|---:|
| shipped (`RamClear::Random`) | **0.000** |
| `RamClear::Zero` probe (`md5 31ba5f31`) | **99.149** |
| `RamClear::Fill` probe | not measured for this title (untested — do not assume) |

So **99.149 of the missing 100 points are the power-on work-RAM seed**, and 0.85 points remain after it.

## Why the seed decides it

The measured chain, each link verified independently:

1. unko's nametable upload is a stack copy: `$950C` is `LDY #0 / LDX #$10 / PLA / STA $2007 / DEY / BNE
   / DEX / BNE` — 256 stack bytes written 16 times = 4,096 `$2007` writes, matching the observed count.
2. Therefore **whatever is on the stack becomes tile data**. With the random seed the stack contains
   `0x00`s where ares (filled `0xFF`) has different values, so the upload writes `0x00` where ares writes
   `0x7F`.
3. Frame captures: the two engines render the identical single colour through frame 11, diverge at frame
   17, and ares shows 2-4 colours by frame 64 while unko stays blank. unko fills the nametable with tile
   `00`, which is not blank CHR but is the wrong tile for this screen.
4. The cycle axis shows **zero drift and zero step changes** through 19,000 instructions, with the first
   PC divergence at instruction 7,826 / cycle 27,396 — ares one cycle later at a `$2002` poll. That is a
   1-cycle flag-visibility race, not a control-flow bug.

## What "rebuilt" would mean — three separate items

**1. A power-on work-RAM policy change (worth ~99 points).** This is not a bug fix in Doraemon; it is the
`RamClear` default. `Random` is the current, deliberate policy (hardware RAM is undefined; NESdev
recommends a random power-on state). Switching to `Zero` takes Doraemon from 0.000 to 99.149 — and, per
the same probe run, also takes MetaFight 0.000 -> 100.000, Xenophobe 91.977 -> 99.999 and Hokuto no Ken
94.701 -> 100.000. **But the same class of change, filling with `0xFF`, was measured to break ten titles**
including Dragon Ball Z II (100.000 -> 0.1447). So the policy cannot be changed on this title's evidence
alone: any switch needs the full revalidation gate, and `Random -> Zero` is a different fill from
`Random -> Fill` and has **not** been measured across the library.

**2. The residual 0.85 points are a `$2002` race, and fixing them costs test-suite parity.** After the
seed, the remaining divergence is the 1-cycle vblank-flag visibility difference. The campaign has already
ruled on this twice: `ppu_vbl_nmi` is 12/12, and Tokoro-san was accepted as a deliberate divergence
because the hardware `$2002` race cannot satisfy both. Changing it would trade a measured suite gain for
one title. **Recommendation: do not rebuild this.**

**3. Nothing in the mapper, PPU or CPU needs rebuilding for this title.** The cycle axis shows the two
CPUs agree on code, cycle rate and history; there is no lost cycle, no interleaving defect and no bank
bug. The MMC1/PRG banking theory was never relevant here (this ROM is mapper 66).

## Bottom line

Doraemon does **not** need an emulator fix. It needs a **policy decision** about power-on work RAM, worth
~99 points for this title and several others, with a measured risk (the `0xFF` variant broke 10 titles)
that can only be retired by a full revalidation. The last 0.85 points are a race this project has
deliberately chosen not to trade away.

If the policy is ever revisited, the sequence is: build `RamClear::Zero` across both crates → full
2,863-row revalidation → revert on net-negative, exactly as the `0xFF` fill was handled.
