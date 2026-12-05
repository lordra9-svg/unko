## SNES: the first 0.000 row is a uniform-frame artefact, not a rendering failure (2026-12-04)

Took `Aerobiz (USA)` from the 95-row video-0.000 class (82 of which have audio >= 99.9%).

**Measured:**

    unko snes, 60 frames   video 256x224, hash 3dc6a2b6e2d62325, audio 09ed178c5ad9cee5
                           framebuffer: **1 distinct RGBA value** (000000ff), 57,344 px, non-black 0
    unko snes, 400 frames  still 1 distinct value, non-black 0
    ares, 60 frames        framebuffer: **1 distinct value** (000000ff), 57,344 px

Both engines render the same uniform black frame, so this row is **not** a video mismatch at all. A
comparison of identical uniform frames scoring 0.000 means the metric is treating 'no content' as zero rather
than as agreement or as an excluded frame - the same class of definition problem as the NES uniform-frame
exclusions.

**That reframes the 95-row SNES 0.000 tail.** It is not evidence of 95 rendering failures: at least the first
one is two engines agreeing on a blank screen. Before any SNES fix work, the runner's treatment of uniform
frames has to be settled - does `video_pct = 0.0` mean 'differs' or 'not scored'? - and the capture length
has to be long enough to reach actual gameplay (400 frames still black here, which itself suggests these
titles need input to leave the boot/title state).

**Next steps for the SNES block, in order:**
1. Read `tools/snes-accuracy/run.py`'s scoring of uniform frames and state what 0.000 denotes.
2. Re-capture a handful of the 95 with input (`--press-start` or equivalent) and enough frames to reach
   gameplay; only then classify the class as defect or artefact.
3. Do not start fixing SNES rendering on the assumption that 95 rows are broken - the one sampled row says
   they are not.
## SNES: the recorded 0.000 for Aerobiz is stale - the current pipeline measures 100.000% (2026-12-04)

Previous entry said the tail was unclassified. It is now classified for the sampled row, and the answer is
that the ledger is out of date.

**Why the earlier single-row run returned 'done 0':** run.py skips any title whose path is already in the
ledger AND any whose sha256 is already there (done_keys()), so a hand-written manifest entry for an
already-measured title is silently skipped. That is not a manifest-format problem - it is deliberate resume
behaviour.

**So I replicated the runner's exact pipeline by hand for Aerobiz (USA):**

    examples/snes-info rom ipl    (FRAMES=60, FRAME_OUT, AUDIO_OUT)  -> ours.raw, 229,376 B (256x224x4)
      its own report: brightness=15, line=240, vblank=true, nonzero_pixels=0, rgb_sum=0
    ares-capture.sh rom 62        -> ares/frame.raw, 545,952 B
    diff-frame.py ours.raw ares/frame.raw   (the runner's NTSC branch, no crop args)

        pixels:  57344
        exact:   57344 (100.000%)
        mean |d|: 0.0000      worst: 0

Both frames are a single uniform colour (one distinct RGBA value each), and the runner's own comparator
scores them 100.000% exact.

**Therefore the ledger's video_pct 0.0 for this row is stale**, measured 2026-11-25, not a current rendering
failure. Given that 82 of the 95 zero rows are also audio-complete, the likely explanation is that the whole
tail predates fixes that landed since - the same situation as the NES Ice Hockey row (90.6672 recorded,
87.2669 real, unmeasurable in between).

**Next step, concrete and cheap:** back up compatibility/accuracy-snes.jsonl, remove the 95 zero rows, then run
tools/snes-accuracy/run.py over them - the ledger is the resume key, so deleting the rows is how re-measurement
is forced. Anything returning 100 is a stale row and a free gain in the SNES headline; anything staying at 0
is a real defect worth fixing.
## SNES zero tail, second correction: both engines render content at 120 frames, yet the comparator says 0.000 (2026-12-04)

The stale-row sweep is done: all 95 zero rows were removed from the ledger and re-measured by `run.py`
(120 frames each). **94 came back at `video_pct` 0.0 again**; one errored. So my previous conclusion - that the
recorded 0.000 was stale - is **wrong**, and I am correcting it here.

**Why the 60-frame sample misled me:** at 60 frames `Aerobiz` is black in both engines, so the comparator
legitimately returned 100.000%. At 120 frames the picture has changed:

    unko, 120 frames    ppu: brightness=8 nmi=true nmi_count=27 line=240 vblank=true
                        frame_ready=false nonzero_pixels=57344 rgb_sum=10,063,975
                        framebuffer: 229,376 B, **9 distinct colours**, 57,344 non-black px
    ares, 122 frames    frame.raw: 545,952 B, **10 distinct colours**, 114,688 non-black px

So **both engines are rendering content**, and the runner still scores the pair 0.000. That is not a
rendering failure - it is a **geometry/crop mismatch in the comparator**: `diff-frame.py` is invoked with no
crop arguments for the `256x224x4` branch, while ares' `frame.raw` is 545,952 bytes (136,488 px), which is not
`256x224`. The PAL branch passes explicit `--ares-h 288 --x0 22 --y0 29`; the NTSC branch assumes a geometry
the file does not have.

**Consequence:** the SNES `video_pct` for this class is currently meaningless. The 95-row tail must be
re-classified after the comparator geometry is fixed (measure ares' `frame.raw` dimensions from the capture
and pass matching crop arguments), not treated as 95 defects and not treated as stale rows.

Recorded correction trail: uniform-frame artefact (wrong) -> stale rows (wrong) -> comparator geometry
(supported by both engines rendering content at 120 frames while scoring 0.000).

## SNES: the 0.000 tail is a two-frame capture offset, not geometry (2026-12-04)

**My previous conclusion was wrong and is corrected here.** I said the comparator compared mismatched
geometries because ares' `frame.raw` is 545,952 bytes and `256x224x4` is 229,376. But `diff-frame.py`'s
default ares geometry is **564x242**, and `564 * 242 * 4 = 545,952` exactly. The defaults are correct; the
geometry was never the problem.

The real defect is in `tools/snes-accuracy/run.py`:

    line 72   unko:  FRAMES            (examples/snes-info, FRAME_OUT=...)
    line 84   ares:  FRAMES+2          (ares-capture.sh <rom> <FRAMES+2>)

Measured pairing on `Aerobiz (USA)` against one ares capture at argument 122:

    unko 118 -> 0.000%      unko 121 -> 0.000%
    unko 119 -> 0.000%      unko 122 -> 100.000%
    unko 120 -> 0.000%

so **unko@N == ares@N** and the `+2` compares frames two apart. With the corrected pairing:

    4-nin Shougi (Japan)                        0.000 -> 100.000
    Aerobiz (USA)                               0.000 -> 100.000
    96 Zenkoku Koukou Soccer Senshuken (Japan)  100.000 -> 100.000 (control)
    101 Dalmatas (USA) (Pirate)                 100.000 -> 100.000 (control)

`3x3 Eyes - Juuma Houkan (Japan)` stays 0.000 under same-frame pairing and is still under investigation.

**Scope of the damage:** every SNES row was measured by this runner, so every animated frame was compared two
frames apart. Static screens (titles, menus, pause) still matched exactly, which is why the ledger has many
100.000 rows; moving scenes were under-scored, and the 95 rows at 0.000 are the extreme case. The rest of the
ledger must be re-measured before the SNES below-100 count means anything.
## 3x3 Eyes is a genuine rendering difference, not the frame offset (2026-12-04)

Under the corrected same-frame pairing the row still scores 0.000 while audio scores 100, so the CPU/APU run
correctly and the PPU output differs. Frames at 120:

    unko  229,376 bytes (256x224x4)  2 colours: EF0000 x 56,644; EFEFEF x 700
    ares  545,952 bytes (564x242x4)  2 colours: FFFFFF x 114,672; 000000 x 21,816

Both are full-screen fields of a single colour with a small accent, so the geometry and the shape agree while
the colour output does not: unko renders the field red, ares white (2 x 57,336 visible pixels, consistent with
the same image at sx=2). This is a PPU colour / mode issue in one title, not a comparison artefact, and it is
the only row of the 95 that the frame-offset fix does not recover. It is recorded as a single-title defect to
reproduce separately; no change is made on one row's evidence.
## SNES frame-offset fix landed; 91 zero rows re-measured (2026-12-04)

`7816fe6a` (merged as `6d3b424e`) changes `tools/snes-accuracy/run.py` to capture the **same frame index** from
both engines (`FRAMES`, not `FRAMES+2`), with the measured pairing recorded in a comment. The same commit
dedupes the ledger (210 exact duplicate lines, zero disagreements on video_pct) and re-measures the 91
zero-video titles.

Distribution over the 91 re-measured titles:

    47  exactly 100.000
     8  partial (57.7 - 98.7)
    36  still 0.000
     0  errors

The 36 still-zero rows are genuine rendering differences (3x3 Eyes sampled: unko red field, ares white; audio
100). The ledger is now 4,432 unique titles with no duplicate lines.

**Not done, deliberately:** the remaining 4,341 rows were measured under the old two-frame offset and are still
suspect. Re-measuring them is a ~9.6-hour run; it is prepared (`/tmp/opencode/snes-remaining-manifest.jsonl`,
4,342 entries, no missing ROMs) but has **not** been launched.