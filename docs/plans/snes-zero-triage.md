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
