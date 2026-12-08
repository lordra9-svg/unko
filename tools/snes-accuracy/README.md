# SNES accuracy sample

Runs the first N SNES archives (default: all) through the calibrated ares
capture pipeline and appends one record per game to
`compatibility/accuracy-snes.jsonl`.

```sh
python3 tools/snes-accuracy/run.py 100
```

Per ROM:

- extract the first `.sfc`/`.smc` member and strip a 512-byte copier header
- run `target/release/examples/snes-info` for the frame/audio capture
- run `tools/snes-oracle/ares-capture.sh` at the **same** frame count as unko
  (unko@N and ares@N are the same emulated frame; adding an offset compares N
  against N+2 and collapses every animated screen to 0.000%)
- compare the final RGBA frame with `diff-frame.py` (NTSC/PAL/hires flags)
- compare raw S-DSP PCM with `diff-audio-raw.py`

`diff-frame.py` also classifies the compared region as `equal`, `differing`,
`mixed` or `no`. `equal` stays a 100.000 score; `differing` (both blank,
different colours) is recorded as `video_pct: null`, `uniform: "excluded"`
with a `uniform_note`, because a blank screen has no hardware-defined colour;
`mixed` (one blank, one rendering) and `no` are scored normally. A null
`video_pct` means "unscored", not "0%".

Controller input is opt-in and is passed to both engines unchanged:

```sh
# hold Start on port 1 from completed frame 150
UNKO_ACC_PRESS_START=150 UNKO_ACC_FRAMES=400 python3 tools/snes-accuracy/run.py

# or any mask / timed sequence (0x prefix works for both parsers)
UNKO_ACC_JOYPAD0=0x1000 UNKO_ACC_JOYPAD0_FROM=150 ...
UNKO_ACC_JOYPAD_SEGMENTS="60:0x1000,90:0x0000" ...
```

120 frames is the default for comparability, but it is too short for slow-boot
titles: in the 2026-12-08 sample four of ten 0.000 rows reached 100% at 400
frames with no input. Record any longer pass with its own `frames` value rather
than overwriting the 120-frame rows.

The ledger is resumable by source path and SHA-256. The No-Intro set has 4,642
archives but only 4,432 unique ROM contents (210 are byte-identical dated
re-releases, skipped by the SHA resume key); the ledger holds one row per unique
content. PAL carts set `ARES_REGION=PAL` and use the 288-line crop. A future
600-frame pass can deepen the same ledger.
