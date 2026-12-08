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


## SNES 0.000 settled: what the metric means, and 120 frames is too short (2026-12-08)

### What `video_pct = 0.0` denoted

`tools/snes-oracle/diff-frame.py` scores `exact / compared_pixels`, where a pixel is exact when its RGB
delta is zero. It had no notion of a blank/uniform frame, so:

- two engines rendering the **same** uniform colour already scored **100.000%** (verified again:
  `Aerobiz (USA)` at 60 frames is `uniform: equal`, video 100.0);
- two engines rendering a uniform frame with **different** colours scored **0.000%**, even though neither
  had rendered content (the actual 0.000 class: grey 0x9f vs 0x8f, black vs grey, etc.);
- one blank against rendered content scored 0.000% (a real miss).

So the runner did **not** exclude uniform frames (the NES runner does), and the ledger's 0.000 tail was a
mixture of differing-blank artefacts and real differences, not one defect class.

### Decision: classify the compared region, exclude and flag differing blanks

`diff-frame.py` now classifies exactly the compared region (after crop) as `equal` (both blank, same
colour), `differing` (both blank, different colours), `mixed` (one blank, one rendering) or `no`. The
runner maps that to:

| classification | ledger | reasoning |
| --- | --- | --- |
| `equal` | `video_pct` stays 100.000, `uniform: "equal"` | nothing to render, both agree |
| `differing` | `video_pct: null`, `uniform: "excluded"`, `uniform_note` | no content and no hardware-defined blank colour |
| `mixed` | `video_pct` kept (a miss), `uniform: "mixed"` | one engine rendered, the other did not |
| `no` | `video_pct` kept, `uniform: "no"` | normal content comparison |

`differing` is **not** rewritten to 100: a terminal solid-colour screen cannot be distinguished from a
genuinely wrong solid-colour screen in a single frame, so the row is excluded and flagged rather than
hidden as a pass. This is the single-frame analogue of the NES leading-warm-up exclusion. A null
`video_pct` means "unscored", never "0"; any below-100 count must treat it that way.

Tests: `tools/snes-oracle/test_diff_frame.py` (identical uniform -> 100.000, differing uniform ->
`differing`, one blank vs content -> `mixed`, content -> `no`) and
`tools/snes-accuracy/test_frame_metric.py` (the runner mapping above).

### Input and capture length

Both engines already supported scripted input (`snes-info`: `JOYPAD0`/`JOYPAD0_FROM`/
`JOYPAD0_SEGMENTS`; ares: `ARES_JOYPAD0`/`_FROM`/`_SEGMENTS`); the runner never passed it. It now
accepts `UNKO_ACC_PRESS_START=<frame>` (hold Start on port 1 from that frame),
`UNKO_ACC_JOYPAD0=<0x mask>` / `UNKO_ACC_JOYPAD0_FROM`, and `UNKO_ACC_JOYPAD_SEGMENTS`. All are
opt-in, so existing ledger comparisons are unchanged by default.

A 400-frame capture was also blocked by a harness race: `ares-capture.sh` killed ares 0.2 s after
`frame.raw.idxseq` became non-zero, but `captureFinish()` writes trace -> frame -> idx -> idxseq -> audio.
At 400 frames the ~77 MB idxseq was still streaming, so `audio.f32` was never written (the runner failed
with "ares: ... audio.f32: No such file"). The wrapper now waits for the patched build's clean `_Exit(0)`,
with stable-size fallback for builds that do not exit. Verified at 120/400/600 frames (audio
512,000 / 1,705,928 / 2,559,216 B).

### Sample re-measurement (10 of the 36 remaining 0.000 rows)

Temp ledger, committed rows untouched. `400+Start` = 400 frames, Start from frame 150; `400` = same
length without input.

| title | 120 | 400 | 400+Start | class |
| --- | --- | --- | --- | --- |
| 3x3 Eyes - Juuma Houkan (Japan) | 0.000 no | 0.000 no | 0.000 no | real difference |
| Bill Walsh College Football (USA) | excluded (differing) | **100.000** | 96.366 no | 120-frame/boot artefact |
| Deae Tonosama Appare Ichiban (Japan) | 0.000 mixed | 40.846 mixed | 22.457 mixed | real difference (ours blank at 120) |
| EarthBound (USA) | 0.000 no | 0.000 no | 0.000 no | real difference |
| Jissen Pachi-Slot Hisshouhou! Twin (Japan) | 0.000 no | 63.785 no | **100.000** | length + input artefact |
| John Madden NFL Pro Football '94 (Japan) | excluded (differing) | **100.000** | **100.000** | 120-frame/boot artefact |
| Mario Paint (Japan, USA) (En) (Beta) | 0.000 no | 84.267 no | 84.267 no | real difference |
| NHL 97 (USA) | 0.000 mixed | 1.376 mixed | 87.545 mixed | real difference (state-dependent) |
| Pipe Dream (Japan) | 0.000 no | **100.000** | **100.000** | 120-frame/boot artefact |
| Zero4 Champ RR-Z (Japan) | 0.000 no | **100.000** | **100.000** | 120-frame/boot artefact |

Tally: **4 pure capture-length artefacts** (Bill Walsh, John Madden, Pipe Dream, Zero4 all reach 100 at
400 frames with no input), **1 length+input artefact** (Jissen needs Start), **5 real differences**
(3x3 Eyes, EarthBound, Deae Tonosama, Mario Paint, NHL 97). Bill Walsh is 96.366 with Start and 100 without:
the input changed the game state, so the input-less 400-frame row is the clean measurement. The two
`excluded` rows at 120 are exactly the differing-blank class the new metric flags; both resolve to content
at 400.

Caveat: these 10 were the extreme zero rows, the population most likely to be boot screens. The recovery
rate among the wider below-100 set is unknown.

### Implication for the 1,108-row backlog

- The metric change itself only reclassifies `differing` uniform rows; it does not raise content scores.
  Its value is that null/excluded rows stop masquerading as 0% rendering failures and become reviewable.
- The larger effect is capture length. Four of ten sampled zeros reach 100% at 400 frames with no input,
  so the ledger's default `FRAMES=120` is too short for slow-boot titles, and the same may hold across
  much of the 1,108 below-100 rows.
- Do **not** bulk-rewrite the ledger from this sample. The next step is a deliberate 400-600 frame pass
  (with an optional documented Start schedule for titles that need it), recorded with its own `frames`
  field, before any of the below-100 rows are treated as rendering defects. The existing 4,432 rows all
  carry `frames: 120`; the 400-frame pass is roughly 3.3x the earlier ~9.6 h estimate (~32 h) and has not
  been launched.
