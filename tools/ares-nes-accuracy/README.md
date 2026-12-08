# ares NES accuracy host

Second NES oracle for the compatibility catalog. The binary is built from
upstream ares `99a40a4` plus the local capture hooks committed as `997e05c`
on branch `local/capture-hooks` (see `docs/emulator-tooling.md`, "Oracle
refresh 2026-12-08"). It uses `refs/ares/build_headless/desktop-ui/ares` with:

- `ARES_SYSTEM=Famicom`
- `ARES_AUDIO_RATE=44100`
- the capture patch that writes per-frame NES colour-index hashes in
  `trace.txt` and the raw index sequence next to the RGBA dump

The patch adds `captureGeometryHashes` to `Program` and emits:

```
frame N <rgba-hash> <audio-hash> <index-hash>
```

The third hash is FNV-1a over the PPU's native 9-bit colour indices
(`emphasis << 6 | CGRAM colour`, greyscale applied), two little-endian bytes
per pixel. That matches `unko trace` exactly and ignores the two emulators'
different RGB palettes. The Famicom capture crops NTSC 283x242 to 256x240 and
PAL 283x288 to 256x240 at x=18.

`ares-capture.sh` also writes `frame.raw.idx` (last frame) and
`frame.raw.idxseq` (all frames, `u16` LE, 256x240 each).

Run the current metric from the repository root:

```sh
python3 tools/ares-nes-accuracy/rerun_index.py A          # A entries below 100%
python3 tools/ares-nes-accuracy/rerun_index.py A --all    # every A record
```

It upserts records in `compatibility/accuracy-ares.jsonl`, runs 120 frames, and
records:

- `video_pct` - mean per-pixel index agreement, frames 30+, best `-8..8`
  alignment (the primary score; the default was widened from 3 on
  2026-12-05). `--max-shift N` overrides that search to `-N..N`. The
  2026-12-05 `--max-shift 8` audit wrote its per-row evidence to
  `/var/home/Lordra/.cache/accuracy-evidence/shift-cap-audit-20261205.jsonl`
- `final_video_pct` - last-frame agreement
- `frame_seq_pct` - fraction of frames whose index hashes are byte-identical
- `excluded_frames` - frames removed from the score because both engines
  rendered a uniform frame (see below)
- `scored_frames` - frames that contributed to `video_pct`

### Warm-up uniform-frame exclusion (2026-11-28)

Palette RAM has no hardware-defined power-on contents (NESdev, *PPU power up
state*); ares' boot palette byte is an implementation convention, not hardware
truth. Scoring a blank warm-up frame where the two engines disagree therefore
measures an unknowable value.

Find the leading contiguous run of aligned frames starting at frame 30 in which
both frames are uniform (every pixel the same palette index). Within that run,
exclude a frame only when the Unko and ares uniform colours differ. Stop the run
at the first frame where either side is non-uniform; every frame at or after
that is always scored. An equal-uniform frame is scored normally (100), and a
differing uniform frame after the run is scored (a miss), not excluded. Because
an excluded frame can only have contributed zero matching pixels, removing it
from the numerator and denominator can only raise the score: the metric is
monotonic. The rule is applied per aligned frame inside the `-8..8` shift search,
so best-shift selection uses it too. If only one engine is uniform the frame is
scored normally and contributes 0 when the pixels disagree, so a real divergence
cannot be hidden. A title whose whole scoring range is excluded reports
`video_pct: null` (printed as `n/a`), never a fake 100.

`final_video_pct` stays raw: the last-frame diagnostic is computed without
uniform-frame exclusion.

`build_shortfall.py` regenerates `docs/nes-accuracy-not-100.{md,csv}`.

`run_nes.py` and `run_pal.py` are the historical first-pass runners (sorted-RGB
geometry for NTSC, final-frame RGB for PAL). Their records stay in the ledger
until the corresponding letter is re-measured with `rerun_index.py`.

## Frame-state diff (`ARES_FRAME_STATE` / `--frame-state`)

Both engines can append a canonical per-frame state record, and
`frame_state_diff.py` compares them:

```sh
unko trace ROM --frames N --no-state --frame-state unko.fst
ARES_FRAME_STATE=ares.fst tools/snes-oracle/ares-capture.sh ROM N outdir
python3 tools/ares-nes-accuracy/frame_state_diff.py summary ares.fst unko.fst
python3 tools/ares-nes-accuracy/frame_state_diff.py first ares.fst unko.fst
```

Each record is 2112 bytes, little-endian, no padding: `FST1`, frame index,
2048 bytes of CPU work RAM, 32 palette bytes, ctrl/mask/status, fine Y, loopy-v
low byte, loopy-t high byte, mirroring, the CPU stack pointer (SP, offset
2095), then reserved zeros. The field table is also in the `unko trace` help
text and in the `frame_state_diff.py` docstring.

The ares hook appends from `PPU::frame()`, which runs exactly once per emulated
frame (the same place the existing CHR/CIRAM frame dumps run). Its sources are
`cpu.ram`, `cgram`, `ppu.io`, `ppu.scroll`, `ppu.var` and `cpu.S` (the 6502
stack pointer).

### Field equivalence table

A register field is compared only when both engines can produce the **same
quantity**.  When one side cannot, that side writes the sentinel `0xFF` and the
pair is skipped, never reported as a difference.  This is an explicit decision
per field, not a blanket rule:

| Off  | Field        | unko source                          | ares source                                  | Decision |
|------|--------------|--------------------------------------|----------------------------------------------|----------|
| 0    | magic        | `FST1`                               | `FST1`                                       | equivalent |
| 4    | frame index  | record counter                       | `aresDbgFrame`                               | equivalent |
| 8    | work RAM     | `cpu.ram[0x0000..0x0800]`            | `cpu.ram[0x0000..0x0800]`                    | equivalent |
| 2056 | palette RAM  | `ppu.palette` (6-bit, mirrors)       | `cgram` (6-bit, mirrors)                     | equivalent |
| 2088 | ctrl         | `(ctrl & 0xFC) \| ((t >> 10) & 3)`   | `io` bits 7-2 \| `scroll.nametable`          | reconstructible |
| 2089 | mask         | `ppu.mask` (last `$2001`)            | `io` grayscale/edges/enables/emphasis        | reconstructible |
| 2090 | status       | `ppu.status` bits 7-5 (bits 0-4 zero) | `io.nmiFlag`, `io.spriteZeroHit`, `sprite.spriteOverflow` | reconstructible |
| 2091 | scroll fineY | `(t >> 12) & 7`                      | `scroll.fineY`                               | equivalent |
| 2092 | loopy-v low  | `v & 0xFF`                           | `var.address & 0xFF`                         | equivalent |
| 2093 | loopy-t high | `(t >> 8) & 0xFF` (bit 15 never set) | `scroll.addressHi` (bits 8-14)           | equivalent |
| 2094 | mirroring    | `cart.mirroring()` (0..3)            | none — ares boards map CIRAM themselves      | **unavailable** |
| 2095 | stack pointer| `cpu.registers.sp`                   | `cpu.S`                                      | equivalent |
| 2096 | reserved     | zeros                                | zeros                                        | equivalent |

Notes on the reconstructible rows:

- **ctrl.** ares keeps bits 7-2 of `$2000` in `io`, but it does not keep a
  separate copy of the low two nametable bits: it stores them in
  `scroll.nametable`, which is also rewritten by a `$2006` high-byte write.
  unko was changed to record the same canonical quantity,
  `(ctrl & 0xFC) | ((t >> 10) & 3)`, so both sides produce identical bytes.
  This is the *only* `$2000`-low-bit quantity ares stores.
- **mask.** Every `$2001` bit has an exact `io` field (`io.emphasis` is 3 bits
  placed at 5-7); unko applies its two-dot mask delay before the frame ends.
- **status.** Only bits 5-7 exist in both engines; unko never stores bits 0-4
  in `ppu.status` (they are synthesised on read), and ares has no stored
  `$2002` value either, so the three stored flags are reassembled exactly.

`scroll.fineY`, `var.address & 0xFF` and `scroll.addressHi` are **not**
approximations: `scroll` is ares' loopy-t register and `var` is its loopy-v
register, the same registers unko records.  The earlier note calling them
reconstructions was wrong.

**mirroring** is the one unavailable field.  ares' board interface has no
generic mirroring getter, so the ares record writes `0xFF` and
`frame_state_diff.py` reports the pair as
`skipped: N field(s) unavailable (ares X, unko Y)` instead of a difference.
unko keeps its real value (0..3, so it can never collide with the sentinel).
The differ knows which fields may carry the sentinel, so a legitimate `0xFF`
in `ctrl`, `mask`, `sp` or `loopy_v_lo` is still compared.

unko's `--frames N` calls `run_frame` N times and writes N records (frame 0 is
the power-on frame); ares' first `PPU::frame()` is frame 0 too, so the same `N`
gives the same record count. Power-on work RAM is undefined on real hardware
and the two engines seed it differently, so frame 0 RAM usually differs; look
at `summary` for the first frame each field diverges in.

## PPU dot phase (`UNKO_PPU_EVENT_LOG` / `ARES_PPU_EVENT_LOG`)

Both engines write the same dot-level event line:

    c=<cpu-cycle> f=<frame> y=<scanline> x=<dot> ev=<event> [key=value ...]

`dot_phase_diff.py` pairs the two streams per event class and reports the
histogram of the PPU dot offset, the phase offset inside the CPU cycle
(`dot_offset - 3 * cycle_delta`), whether each is constant, and the first
divergence:

    UNKO_PPU_EVENT_LOG=unko.events unko trace ROM --frames 60 --no-state
    ARES_SYSTEM=Famicom ARES_PPU_EVENT_LOG=ares.events \
      tools/snes-oracle/ares-capture.sh ROM 60 ares-out
    python3 tools/ares-nes-accuracy/dot_phase_diff.py \
      --classes vblank_set,nmi_assert,read2002 unko.events ares.events

The phase column is the one a phase-locked CPU/PPU stepper has to reproduce.
A `read2002` phase of +2 dots means unko performs the bus access two PPU dots
after the ares cycle-start dot (the current 2/1 split), independent of a whole
CPU cycle of counter skew. Exit status is 0 when every class has a constant
offset and no event was skipped, 1 when not, and 2 for malformed input. The
events are diagnostic only: unset variables record nothing and cost no work.

## Interleave baseline (`phase_baseline.py`)

`phase_baseline.py` runs one ROM through both engines with all three traces
and reports the first per-cycle divergence as `(cycle, PC, PPU dot/event,
class)`, the instruction drift, and the event-phase table over the prefix
before that divergence:

    python3 tools/ares-nes-accuracy/phase_baseline.py ROM --frames 60 --config default
    python3 tools/ares-nes-accuracy/phase_baseline.py ROM --frames 60 --config phase-locked

`phase-locked` applies `UNKO_PPU_STEPPING=phase-locked UNKO_PPU_ORIGIN_SHIFT=-1`.
The event table uses the frame-label offset (unko = ares + 1) and trims one
frame from each edge, so a missing per-frame heartbeat is not mistaken for a
divergence. It is measurement only; the report it produced is
`docs/plans/phase-baseline.md`. Unit tests are synthetic and need no ROMs:

    python3 -m unittest tools/ares-nes-accuracy/test_phase_baseline.py
