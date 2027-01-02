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
## SNES stratified 400-frame pass: about 40% is a real difference; most of the "recovery" is the frame-offset fix, not capture length (2026-12-08)

This pass estimates what the 1,108 below-100 rows actually contain. The committed ledger is **not** rewritten:
the measurement uses a sample manifest and per-shard temp ledgers, and the 4,432 committed rows are untouched.

### Method

- **Population.** Committed rows with `status == "ok"` and a numeric `video_pct < 100`: **1,108 rows**.
  Collapsing byte-identical SHA-256 duplicates (keep the row with a known path, then the smallest path)
  leaves **1,044 unique ROM contents**; 64 of the 1,108 are duplicate-content lines and are not double-counted.
  Null `video_pct` (unscored) was already 0 rows at the time of selection.
- **Strata.** Score band (zero, 0-50, 50-90, 90-99, 99-100) x region (NTSC/PAL); 12 per band allocated by
  region population, giving 10 NTSC + 2 PAL per band, so **60 titles**. Selection is deterministic
  (seed 20261208) and reproducible with `stratified.py select`.
- **Measurement.** 400 frames on both engines at the same frame index. Every title was measured twice at 400:
  `plain` (no input) and `start` (`UNKO_ACC_PRESS_START=150`, Start held on port 1
  from completed frame 150). 8 sharded workers; **180/180 captures returned `status: ok`, 0 errors**
  (two 400-frame schedules plus the control below).
- **120-frame same-frame control.** **1,000 of the 1,044 population rows were measured on 2026-11-25**, before
  `7816fe6a` fixed the two-frame offset; only 44 were re-measured on 2026-12-04. A 400-frame recovery
  therefore conflates the pairing fix with capture length. Every title was also run at **120 frames, no input,
  with the current same-frame runner** (`control`). A recovery that already matches the control is the
  frame-offset fix; one that only matches at 400 is length/input. This is the decomposition the table reports.
- **Mapper/board spread was not possible from the data.** The committed ledger has no mapper/board field, and
  4,341 of 4,432 rows have no `path`; the sample is spread by band, region, and title/SHA only. Paths for
  title-only rows were resolved from the No-Intro filename.
- **Classification.** `offset-fixed` = 400-frame content 100 and the 120 control also 100;
  `length-fixed` = 400-frame content 100 but the 120 control below 100 (capture length or input);
  `excluded` = only matching blank frames (`uniform_equal`) or a flagged differing blank
  (`uniform_differing`); `real` = content below 100 at 400 on both `plain` and
  `start` (best score shown); `error` = no successful capture. Blank-equal frames are excluded,
  not counted as recovery, even though the metric would score them 100.
- **Region labels are stale in the old ledger.** 106 of the 1,044 population rows are labelled NTSC but carry
  PAL-looking names (for example `MechWarrior (France)`), and the old rows have no `country`.
  The re-measure itself decodes the country in the core and uses the PAL crop when appropriate; only the sample
  weights use the old region label, so the NTSC/PAL split is approximate.

### Per-stratum result

| band | region | population | sampled | offset-fixed | length-fixed | excluded | real | error |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| zero | NTSC | 29 | 10 | 0 | 4 | 0 | 6 | 0 |
| zero | PAL | 7 | 2 | 0 | 0 | 0 | 2 | 0 |
| 0-50 | NTSC | 144 | 10 | 3 | 2 | 0 | 5 | 0 |
| 0-50 | PAL | 23 | 2 | 0 | 0 | 1 | 1 | 0 |
| 50-90 | NTSC | 199 | 10 | 5 | 0 | 1 | 4 | 0 |
| 50-90 | PAL | 41 | 2 | 1 | 0 | 0 | 1 | 0 |
| 90-99 | NTSC | 344 | 10 | 4 | 2 | 0 | 4 | 0 |
| 90-99 | PAL | 50 | 2 | 0 | 0 | 2 | 0 | 0 |
| 99-100 | NTSC | 181 | 10 | 4 | 3 | 0 | 3 | 0 |
| 99-100 | PAL | 26 | 2 | 1 | 0 | 0 | 1 | 0 |

Aggregate over the 60 sampled titles: **18 offset-fixed**, **11 length-fixed**, **4 excluded**, **27 real**, **0 error**. Unweighted that is 30.0% offset, 18.3% length, 6.7% excluded, 45.0% real.

### Estimate for the full 1,044-row population

The sample is stratified, so the point estimate is the population-weighted rate, not the unweighted one.
Weights are the per-stratum population counts from the deduped ledger; intervals are normal-approximation
stratified-proportion intervals.

- **Frame-offset fix only: 37.0%** (95% CI 23.3 to 50.7), about **386 rows** [243, 530] of 1,044.
- **Capture length/input: 15.7%** (95% CI 5.5 to 25.8), about **164 rows** [57, 270].
- **Excluded (matching/differing blanks): 7.8%** (95% CI 3.9 to 11.7), about **81 rows** [41, 122].
- **Still a real content difference at 400: 39.5%** (95% CI 25.8 to 53.3), about **413 rows** [269, 557].
- **Capture errors: 0.0%** (0 observed in 180 captures).

The offset and length estimates are a partition of the same 29 recoveries, so their marginal intervals are
indicative and not independent; the total recovered rate (52.7%, 95% CI 38.9 to 66.4) is the firmer number.

So the 52.7% "recovered to 100" figure splits into **37.0% already fixed by same-frame pairing** and only
**15.7% that needed 400 frames** (or input). The real-difference estimate is **39.5%**, not 45%, and the
dominant artefact in this ledger is the old two-frame offset, not capture length. An unweighted band-only
cross-check gives the same shape (offset 30.0%, length 18.3%, real 45.0%).

### What this pass does and does not prove

- **It says the 120-frame ledger is not a clean defect list.** About half of the sampled below-100 rows
  match at 120 or 400 under the current runner. The biggest single cause is the two-frame offset that
  `7816fe6a` fixed after 1,000 of these rows were recorded; capture length is the smaller effect.
- **It does not say those titles are correct throughout.** A 400-frame snapshot can land on a static title/menu
  that happens to match. "Recovered" means "matches at frame 400 on this schedule", not "gameplay is
  pixel-identical". Two concrete cases: `Monopoly (Japan)` is 100.000 plain but 83.923 with Start, and
  `3-jigen Kakutou Ballz` is 100.000 plain but 15.163 with Start. A fixed row still needs state
  coverage before any accuracy claim is raised.
- **400 frames is not monotonically better.** Four rows match at the 120 control but are not content-100 at 400:
  `Iron Commando` (control 100, 400 92.679) and `Krusty's Super Fun House` (control 100,
  400 99.913) are `real` at 400; `PGA European Tour` and `Brett Hull Hockey 95`
  are content-100 at the control but end at 400 as two matching blank frames (excluded). The 400-frame snapshot
  can be worse or blank, so neither frame count alone ranks how real a difference is.
- **Matching blanks are excluded, not recovered.** `Brett Hull Hockey 95` was 88.647 at 120 and 100 at
  the control, but at 400 both engines render the same blank; that is not evidence of correct rendering. The
  four blank cases are excluded from the recovered rate.
- **Sample size and precision.** 60 titles, 12 per band, only 2 PAL per band. The intervals do not capture the
  deterministic-hash selection model, input-schedule choice, or the stale region labels. Treat the point
  estimate as an order-of-magnitude composition, not a precise count.
- **No full 1,108-row pass was run.** This measured 60 titles. A full 400-frame pass is roughly 32 h if run
  sequentially; `stratified.py run` can shard it, but it was not launched here and no ledger rows
  were rewritten.
- **Overlap with the earlier 10-row sample.** The zero band contains six of those titles; they reproduce exactly
  (Bill Walsh 100.000 plain, Deae 40.846, EarthBound 0.000, John Madden 100.000, Mario Paint 84.267, NHL 97
  87.545), which is a harness cross-check, not independent evidence.
- One sampled row is `[BIOS] Super NES CD-ROM - Boot ROM`, not a game. It is in the ledger population
  and is scored `real` at 75.696 on both schedules; it is not a rendering target.

### Reproduce

```sh
python3 tools/snes-accuracy/stratified.py select --ledger compatibility/accuracy-snes.jsonl --out "$WORK/sample.jsonl" --per-band 12
python3 tools/snes-accuracy/stratified.py run --sample "$WORK/sample.jsonl" --workdir "$WORK/campaign" --workers 8 --frames 400 --press-start 150 --schedules start,plain,control --control-frames 120
python3 tools/snes-accuracy/stratified.py summary --sample "$WORK/sample.jsonl" --workdir "$WORK/campaign" --detail
```

`$WORK` must be on `/var/home` or `/var/tmp`, not `/tmp` (a 13/16 GB tmpfs).
The summary re-reads the shard ledgers; it never writes the committed ledger. The 2026-12-08 run above
executed the control into a second workdir and copied its ledgers next to the 400-frame shards; a fresh run
does all three schedules in one invocation.

### Full per-title sample

| ledger 120 (old) | control 120 | plain 400 | start 400 | class | title |
| ---: | ---: | ---: | ---: | --- | --- |
| 32.031 | 100.000 no | 100.000 no | 100.000 no | offset | DinoCity (USA) |
| 40.880 | 100.000 no | 92.679 no | 92.679 no | real | Iron Commando (World) (v1.1) (Steam) (NTSC) |
| 7.445 | 15.330 no | 0.000 no | 0.000 no | real | Mick & Mack as the Global Gladiators (USA) (Proto) [b] |
| 5.505 | 5.505 no | 100.000 no | 83.923 no | length | Monopoly (Japan) |
| 31.131 | 100.000 no | 100.000 no | 100.000 no | offset | SM Choukyoushi Hitomi Vol. 1 (Japan) (Unl) |
| 2.253 | 83.214 no | 86.033 no | 100.000 no | length | Skipp and Friends - Unexpected Journey (World) (Aftermarket) (Unl) |
| 0.249 | 0.249 no | 0.000 mixed | 0.000 mixed | real | Super Kyuukyoku Harikiri Stadium 2 (Japan) |
| 0.249 | 100.000 no | 100.000 no | 100.000 no | offset | Tecmo Secret of the Stars (USA) |
| 40.465 | 40.465 no | 40.465 no | 40.465 no | real | Teenage Queen (World) (v1.4) (PAL) (Aftermarket) (Unl) |
| 20.424 | 20.424 mixed | 20.424 mixed | 20.424 mixed | real | Wolfenstein 3D (USA) (Beta 1) |
| 1.454 | 100.000 no | 99.913 no | 99.913 no | real | Krusty's Super Fun House (Europe) (Rev 1) |
| 1.655 | 100.000 no | 100.000 equal | 100.000 equal | excluded | PGA European Tour (Europe) |
| 88.647 | 100.000 no | 100.000 equal | 100.000 equal | excluded | Brett Hull Hockey 95 (USA) |
| 64.200 | 100.000 no | 100.000 no | 100.000 no | offset | Cliffhanger (USA) |
| 68.867 | 68.867 mixed | 68.185 mixed | 66.879 mixed | real | Derby Stallion 96 (Japan) |
| 86.033 | 88.041 no | 55.654 no | 95.231 no | real | Hayazashi Nidan Morita Shougi (Japan) |
| 88.088 | 88.088 mixed | 88.088 mixed | 88.088 mixed | real | Killer Instinct (USA) (Beta) |
| 69.240 | 100.000 no | 100.000 no | 100.000 no | offset | MechWarrior (France) |
| 87.083 | 100.000 no | 100.000 no | 100.000 no | offset | Pinkie (World) (Aftermarket) (Unl) |
| 68.741 | 100.000 no | 100.000 no | 100.000 no | offset | St. Andrews - Eikou to Rekishi no Old Course (Japan) |
| 89.739 | 100.000 no | 100.000 no | 100.000 no | offset | Tiny Toon Adventures - Dotabata Daiundoukai (Japan) |
| 75.696 | 75.696 no | 75.696 no | 75.696 no | real | [BIOS] Super NES CD-ROM - Boot ROM (Japan) (En) (Proto) |
| 85.761 | 100.000 no | 100.000 no | 100.000 no | offset | 90 Minutes - European Prime Goal (Europe) (Beta) |
| 89.453 | 89.453 no | 41.799 no | 100.000 equal | real | Pagemaster, The (Europe) |
| 96.723 | 100.000 no | 100.000 no | 100.000 no | offset | Air Management II - Koukuu Ou o Mezase (Japan) |
| 95.865 | 100.000 no | 100.000 no | 100.000 no | offset | Ken Griffey Jr.'s Winning Run (USA) |
| 95.082 | 100.000 no | 100.000 no | 100.000 no | offset | Lothar Matthaeus Super Soccer (Germany) |
| 92.086 | 100.000 no | 100.000 no | 100.000 no | offset | Magical Quest Starring Mickey Mouse, The (Germany) (Rev 1) |
| 98.950 | 100.000 equal | 100.000 no | 100.000 no | length | Pop'n TwinBee (Japan) |
| 96.600 | 96.600 mixed | 98.314 mixed | 95.811 no | real | Romance of the Three Kingdoms II (USA) |
| 98.717 | 98.717 mixed | 45.278 no | 45.278 no | real | Special Tee Shot (USA) (Proto) |
| 98.879 | 98.879 no | 100.000 no | 100.000 no | length | Super Mahjong Taikai (Japan) (Rev 4) |
| 94.535 | 96.058 no | 97.918 no | 97.918 no | real | Super Nobunaga no Yabou - Bushou Fuuunroku (Japan) |
| 96.466 | 96.466 no | 58.730 no | 57.196 no | real | Ultra Baseball Jitsumei Ban 2 (Japan) (Beta) |
| 91.989 | 94.142 no | 100.000 equal | 100.000 equal | excluded | Side Pocket (Europe) |
| 92.416 | 92.416 no | 100.000 equal | 100.000 equal | excluded | Smurfs Travel the World, The (Europe) (En,Fr,De,Es) |
| 99.956 | 99.956 no | 100.000 no | 15.163 no | length | 3-jigen Kakutou Ballz (Japan) (En) (Sample) |
| 99.721 | 79.081 no | 99.721 no | 99.128 no | real | Emmitt Smith Football (USA) |
| 99.700 | 100.000 no | 100.000 no | 100.000 no | offset | Gouketsuji Ichizoku (Japan) |
| 99.641 | 100.000 no | 100.000 no | 99.717 no | offset | Jeff's Shoot'Em Up (USA) (Proto) |
| 99.280 | 99.541 mixed | 82.495 mixed | 82.495 mixed | real | Jet Pilot Rising (World) (De) (v1.1) (Aftermarket) (Unl) |
| 99.651 | 100.000 no | 100.000 no | 100.000 no | offset | NFL Football (Japan) (En) |
| 99.970 | 99.974 no | 97.552 no | 100.000 no | length | Sonic Blast Man II (USA) |
| 99.167 | 99.167 no | 94.219 no | 94.219 no | real | Super Chinese World 2 - Uchuuichi Butou Taikai (Japan) |
| 99.677 | 99.557 no | 100.000 no | 100.000 no | length | Sydney Hunter and the Caverns of Death (USA) (Aftermarket) (Unl) |
| 99.644 | 100.000 no | 100.000 no | 100.000 no | offset | Tsuyoshi Shikkari Shinasai - Taisen Puzzle Dama (Japan) |
| 99.157 | 99.157 no | 46.839 no | 43.302 no | real | Super Mario World (Europe) (Rev 1) |
| 99.407 | 100.000 no | 100.000 no | 100.000 no | offset | Teenage Mutant Ninja Turtles - Tournament Fighters (Australia) |
| 0.000 | excluded | 100.000 no | 96.366 no | length | Bill Walsh College Football (USA) |
| 0.000 | 0.000 mixed | 40.846 mixed | 22.457 mixed | real | Deae Tonosama Appare Ichiban (Japan) |
| 0.000 | excluded | 100.000 no | 100.000 no | length | Dun Quest - Majin Fuuin no Densetsu (Japan) |
| 0.000 | 0.000 no | 0.000 no | 0.000 no | real | EarthBound (USA) |
| 0.000 | excluded | 100.000 no | 100.000 no | length | John Madden NFL Pro Football '94 (Japan) |
| 0.000 | 0.000 no | 84.267 no | 84.267 no | real | Mario Paint (Japan, USA) (En) (Beta) |
| 0.000 | 0.000 mixed | 1.357 mixed | 85.822 mixed | real | NHL 95 (USA) |
| 0.000 | 0.000 no | 0.000 no | 0.000 no | real | Sure Instinct (World) (v1.0) (NTSC) (Aftermarket) (Unl) |
| 0.000 | 0.000 no | 0.000 no | 0.000 no | real | Sure Instinct (World) (v1.0.1) (NTSC) (Aftermarket) (Unl) |
| 0.000 | 0.000 no | 100.000 equal | 100.000 no | length | Zenkoku Koukou Soccer 2 (Japan) |
| 0.000 | 0.000 mixed | 1.376 mixed | 0.000 mixed | real | NHL 96 (Europe) |
| 0.000 | 0.000 mixed | 1.376 mixed | 87.545 mixed | real | NHL 97 (Europe) |

## SNES full same-frame 120 re-measure: 504 of 1,044 below-100 contents were the old frame offset (2026-12-08)

The stratified pass estimated that about 37% of the below-100 backlog was the pre-`7816fe6a` two-frame
offset. This pass measured **every** unique below-100 content at the same frame index, so the composition is a
count rather than an estimate. It measures 120 frames only: it answers the frame-offset question, not the
capture-length question the stratified 400-frame pass covers.

### Population and selection rule

Exactly the committed `compatibility/accuracy-snes.jsonl` at `b82962f1`, rows with

    status == "ok"  and  isinstance(video_pct, (int, float))  and  video_pct < 100

deduped by SHA-256 (a row with a `path` wins, then the smallest path): **1,044 unique contents** from
**1,108 rows** (64 duplicate-content lines, all themselves below 100). `video_pct: null` is not 0 and was
not selected; the 36 null rows in the ledger are all `status: "error"` from 2026-11-25 and were left alone.
The population fingerprint (SHA-256 of the sorted content SHAs) is
`3557ef25da654ed2304f38693eca6ffefb262cafd409b76f23a411f41aa8f9ea`; 1,000 contents were last measured
2026-11-25 (pre-fix) and 44 on 2026-12-04.

### Measurement

- 8 shards, fresh temp ledger per shard (so `run.py`'s done key could not skip a title), 120 frames on
  both engines at the **same** frame index, no scripted input, current `run.py` including the uniform-frame
  classification.
- The 8 shard manifests held 130-131 contents each; all ROM zips resolved from the No-Intro set.
- 1,044 of 1,044 captures returned `status: "ok"`; 0 errors. No result is a recovery unless it
  returned content at 100.000%.

### Result

| band | contents | offset-fixed | excluded (equal) | excluded (differing) | real | error |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| zero | 36 | 0 | 0 | 4 | 32 | 0 |
| 0-50 | 167 | 69 | 8 | 0 | 90 | 0 |
| 50-90 | 240 | 126 | 10 | 0 | 104 | 0 |
| 90-99 | 394 | 180 | 19 | 0 | 195 | 0 |
| 99-100 | 207 | 129 | 4 | 0 | 74 | 0 |
| **total** | **1,044** | **504** | **41** | **4** | **495** | **0** |

Classes are exclusive: **offset-fixed** = numeric 100.000 with `uniform != equal`; **excluded** = two
matching blank frames (`uniform: equal`) or a differing blank (`video_pct: null`,
`uniform: excluded`), never counted as recovery; **real** = numeric below 100; **error** = no successful
capture. Excluded and error rows are not counted as 0 or as below-100.

Aggregate: **504 offset-fixed (48.3%)**, **45 excluded** (41 matching blank + 4 differing
blank, 4.3%), **495 real** (47.4%), **0 error**. All 504 offset-fixed contents were last measured
2026-11-25, before the pairing fix; none were 2026-12-04 same-frame rows, so no offset-fixed row needs a
different explanation. The 44 contents last measured on 2026-12-04 did not reach 100 in this pass (they are
among the 495 real and 45 excluded).

### Ledger update

Only the re-measured contents were written: **1,044 contents / 1,108 rows** (the 64
duplicate-content rows share a SHA and receive the same measurement). Fields written: `video_pct`,
`audio_pct`, `frames` (120), `tested` (2026-12-08), `status`, and the metric's `uniform` /
`uniform_note`. 4 differing-blank rows became `video_pct: null` + `uniform: excluded` with the
note; 41 matching-blank contents (43 rows) stay 100.000 with `uniform: equal`. Rows outside the population
(3,324 rows, including the 36 pre-existing `status: error` null rows) are byte-identical.

Video moves over the 1,108 rows: 574 rows moved to 100.000, 4 to null/excluded,
168 changed to a different below-100 value, and 362 kept their old below-100
value. Row counts per class (contents + duplicate-content rows): offset-fixed 531, matching blank 43,
differing blank 4, real 530. Audio also moved because it was captured at the same, now-corrected frame
index: 18 rows improved, 0 declined. `frames` and `status` are unchanged.

**Below-100 unique contents: 1,044 before -> 495 after** (all re-measured `real` contents). The
45 excluded contents are no longer below-100 and are not 0; they are unscored/blank. 0
contents had no successful capture and keep their old below-100 rows.

### What this does and does not prove

- It replaces the stratified 37% estimate with a direct count over the whole population.
- "offset-fixed" means "matches at frame 120 with no input". It does not prove gameplay parity through a
  title, animation, or input state; the stratified pass already found rows that match at one frame and not
  another.
- The 44 contents last measured 2026-12-04 did not reach 100; no offset-fixed row was already a
  same-frame measurement.
- The ledger's `region` labels are still the old ones; `run.py` decoded the actual country but `apply`
  deliberately does not rewrite `region`/add `path` in this change.
- Excluded rows are a review list, not a pass: a terminal solid-colour frame cannot be distinguished from a
  wrong solid-colour frame in one frame. Two of the four differing blanks (Bill Walsh College Football,
  John Madden NFL Pro Football '94) reached content 100 at 400 frames in the earlier 10-row sample, so the
  120-frame exclusion is not evidence of a permanent blank.

### Reproduce

```sh
python3 tools/snes-accuracy/stratified.py select --ledger compatibility/accuracy-snes.jsonl \
  --out "$WORK/full.jsonl" --all
python3 tools/snes-accuracy/stratified.py run --sample "$WORK/full.jsonl" \
  --workdir "$WORK/campaign" --workers 8 --frames 120 --schedules plain --resume
python3 tools/snes-accuracy/stratified.py merge --sample "$WORK/full.jsonl" \
  --workdir "$WORK/campaign" --schedule plain --out "$WORK/merged.jsonl" --detail
python3 tools/snes-accuracy/stratified.py apply --ledger compatibility/accuracy-snes.jsonl \
  --results "$WORK/merged.jsonl" --dry-run
```

`$WORK` on `/var/home` or `/var/tmp`, not `/tmp`.

## SNES ledger region correction: 254 contents / 292 rows were measured on the wrong region or canvas (2026-12-09)

`tools/snes-accuracy/run.py` used to leave `ARES_REGION` unset. ares then chose the region for
`--dump-frame` from its mia database. Betas, protos, aftermarket/unlicensed and homebrew images have no mia
entry, so ares could fall back to PAL even when the cartridge header (and the recorder's `region` field)
said NTSC. `run.py` still cropped 242 NTSC lines from the resulting 564x288 frame and recorded a number.
The same population also contained rows whose ledger `region` label disagreed with the header even though
the capture itself had been PAL and therefore scored correctly. `c43c99af` pins `ARES_REGION` to the
header region and refuses any canvas that is not 564x242 (NTSC) or 564x288 (PAL).

### Population scanned

The canvas scan covered the 4,187 unique contents seen by `canvas_scan.py --all` (4,432 ledger rows, 4,396
`status: "ok"`). **254 unique contents / 292 ledger rows** mismatched:

| category | unique | rows | what it is |
| --- | ---: | ---: | --- |
| `mia_fallback_wrong_region` | 119 | 144 | header == ledger region; ares ignored it and dumped 564x288 |
| `ledger_region_stale` | 128 | 140 | header != ledger `region`; the capture was already the header region |
| interlaced (564x484 or 564x576) | 7 | 8 | ares dumped an interlaced canvas |
| **total** | **254** | **292** | |

### Re-measurement

All 254 contents were re-run through the fixed harness at 120 frames, the same invocation as the ledger,
with `ARES_REGION` pinned and the canvas guard active. 247 contents returned `status: "ok"`; the 7
interlaced contents were rejected by the guard (8 rows). The pass reproduced the stored
`corrected-results.jsonl` exactly on region, status, `video_pct`, `uniform` and `audio_pct`.

- **Stale labels (128 contents / 140 rows):** every score reproduced exactly; only `region` was corrected
  to the header region. 0 rows failed to reproduce.
- **mia fallback (119 contents / 144 rows):** no 100 -> below-100 regression. 53 contents / 66 rows moved
  from below 100 to 100.000. **43 contents / 54 rows are content agreement (`uniform: no`); 10 contents
  / 12 rows are blank-equal (`uniform: equal`).** The blank-equal rows are a metric artefact, not a
  rendering recovery. Another 15 contents (16 rows) moved to a different below-100 score, 3 contents (3
  rows) kept the same below-100 score, and 48 contents (59 rows) were already 100.000 and are all
  blank-equal.
- **Interlaced (7 contents / 8 rows):** now `status: "error"` with the score fields removed and an error
  saying the canvas is 564x484/564x576 and the harness has no vertical crop. A 1.296% measured against the
  wrong crop is not a score; leaving it would be worse than admitting it is unscorable.

### Totals

| metric | before | after | change |
| --- | ---: | ---: | ---: |
| below-100 unique contents | 495 | 435 | -60 |
| below-100 rows | 530 | 456 | -74 |
| at-100 rows | 3,862 | 3,928 | +66 |
| at-100 unique contents | 3,688 | 3,741 | +53 |
| measured (`status: "ok"`) rows | 4,396 | 4,388 | -8 |
| measured unique contents | 4,187 | 4,180 | -7 |
| error rows | 36 | 44 | +8 |
| error unique contents | 23 | 30 | +7 |

**The previous below-100 count was inflated by harness error: 60 unique contents / 74 rows.** Of the 60
unique contents, 43 are genuine content agreement, 10 are blank-equal artefacts, and 7 are interlaced rows
that cannot be scored at all; the 74 rows split 54 / 12 / 8. The stale-label rows never inflated the
totals because their scores were already correct. The at-100 count still includes blank-equal rows: the 48
mia contents (59 rows) that were already 100.000 are `uniform: equal`, not content agreement.

### Interlaced rows now marked error

| title | old score | canvas |
| --- | ---: | --- |
| Super Family Tennis (Japan) | 4.640 | 564x484 |
| Blues Brothers, The (Japan) | 1.296 | 564x484 |
| Blues Brothers, The (Japan) (En) | 1.296 | 564x484 |
| Blues Brothers, The (USA) | 1.262 | 564x484 |
| Blues Brothers, The (Europe) | 1.175 | 564x576 |
| Blues Brothers, The (Europe) (Beta) | 1.021 | 564x576 |
| Smash Tennis (Europe) | 6.951 | 564x576 |
| Smash Tennis (Europe) (Beta) | 7.258 | 564x576 |

### Reproduce

```sh
python3 tools/snes-accuracy/canvas_scan.py --all --out "$WORK/canvas-scan"
# join with the header probe, then re-run every mismatched content at 120 frames:
UNKO_MANIFEST="$WORK/mismatch.jsonl" UNKO_ACC_LEDGER="$WORK/corrected.jsonl" \
  UNKO_ACC_FRAMES=120 TMPDIR="$WORK" python3 tools/snes-accuracy/run.py
```

Only the 292 mismatched rows were rewritten. All 4,140 rows outside the population are byte-identical
(`git diff --numstat`: 292 insertions / 292 deletions; 0 stale score changes; 0 100 -> below-100
regressions).


## SNES region partition + USA pass: 10 content agreements, 15 blank-equal, 54 still below 100 (2026-12-09)

The SNES below-100 backlog was partitioned by release region so the same pass
can be repeated per region. **USA was worked first**; Japan, Europe, World,
Germany, France, Spain and Australia are untouched in this change.

### Partition

`tools/snes-accuracy/regions.py` is the reusable partition step. It reads the
committed ledger, keeps `status: "ok"` rows with a numeric `video_pct < 100`,
collapses byte-identical SHA-256 rows to one content (an eligible row wins, then
the lowest score), and applies the NES scan's `IGNORED` policy from
`tools/ares-nes-accuracy/build_shortfall.py` (unlicensed, pirate, beta, BIOS,
aftermarket, prototype, demo). `test_regions.py` asserts the copied regex is
identical to `build_shortfall.py`, so the two scans cannot drift silently.

The partition key is the **No-Intro release tag** in the title, not the header
country. The header country is a video-timing field with no "World"; of the 106
measured below-100 contents that carry a recorded country it disagrees with the
release tag on 15, and 69 of the 80 USA eligible contents have no header country
in the ledger at all. The table below is exactly the owner's 2026-12-09 count,
which only the title tag reproduces. The header country is still decoded by
`region.py` (reused, not reimplemented) for the **video** region and the ares
pin; the title tag is its fallback only when the header is missing or
"Unknown". All 80 USA contents are NTSC.

| region | below 100 (unique) | eligible | ignored |
| --- | ---: | ---: | ---: |
| Japan | 174 | 163 | 11 |
| USA | 131 | 80 | 51 |
| Europe | 71 | 52 | 19 |
| World | 50 | 14 | 36 |
| Australia | 1 | 1 | 0 |
| Germany | 3 | 3 | 0 |
| France | 3 | 3 | 0 |
| Spain | 2 | 2 | 0 |
| **total** | **435** | **318** | **117** |

### Method

- 80 USA eligible contents, one ledger row each, all resolved from the No-Intro
  set with no missing ROM.
- 400 frames on both engines at the same frame index, no scripted input, with
  `ARES_REGION` pinned from the header and the 564x242 canvas guard active.
- 8 sharded workers; **80/80 captures `status: "ok"`, 0 errors**.
- Only those 80 ledger rows were rewritten (`video_pct`, `audio_pct`, `frames`,
  `tested`, `status`, `uniform`/`uniform_note`). A pre/post JSON row diff shows
  **80 changed rows, all and only the USA eligible set; 4,352 rows byte-identical;
  0 rows regressed from 100; 0 new errors**. Other regions' below-100 counts are
  unchanged.

### Classification at 400 frames

| class | definition | contents |
| --- | --- | ---: |
| content-agreement | 100.000, `uniform: no` | **10** |
| blank-equal | 100.000, `uniform: equal` | **15** |
| blank-differing | `video_pct: null`, `uniform: excluded` | 1 |
| real-difference | numeric below 100, both sides rendering (`uniform: no`) | 34 |
| one-side-blank | numeric below 100, one side blank (`uniform: mixed`) | 20 |
| error | no successful capture | 0 |

**The number that actually recovered is 10; 15 more merely became blank-equal.**
The blank-differing row is unscored, not recovered. Below-100 USA contents:
**131 -> 105** (the 26 that left are 10 + 15 + 1); eligible **80 -> 54**.
Whole-ledger below-100 unique contents: **435 -> 409**.

Content agreement, all 10:

| 120 (old) | 400 | title |
| ---: | ---: | --- |
| 99.956 | 100.000 | Ballz 3D - Fighting at Its Ballziest (USA) |
| 98.717 | 100.000 | Operation Logic Bomb - The Ultimate Search & Destroy (USA) |
| 98.669 | 100.000 | Tecmo Super NBA Basketball (USA) (SNS-NA) |
| 98.669 | 100.000 | Tecmo Super NBA Basketball (USA) (SNS-XM) |
| 90.726 | 100.000 | NBA Showdown (USA) |
| 46.350 | 100.000 | Stone Protectors (USA) |
| 8.613 | 100.000 | Irem Skins Game, The (USA) |
| 8.613 | 100.000 | Irem Skins Game, The (USA) (Arcade) |
| 3.054 | 100.000 | Rocketeer, The (USA) |
| 1.454 | 100.000 | Krusty's Super Fun House (USA) |

### The 36 rows still blank at 400

Uniformity was re-checked per side over exactly the pixels `run.py` compares
(unko 256x224; ares crop x0=26, y0=9, sx=2). For unko, "first render" is the
first frame on a 10-frame grid (then 2-frame) whose RGB values are not all
equal; ares' window is exact from `frame.raw.idxseq`. Sampling at 10-frame
intervals cannot rule out a sub-100 ms flash, but it does rule out a permanent
blank.

| title | 120 (old) | 400 | class | unko first render | ares render window | at 400 |
| --- | ---: | ---: | --- | --- | --- | --- |
| Natsume Championship Wrestling (USA) | 92.557 | null | blank-differing | 70 | 67-306 | unko blank, ares blank |
| Brain Lord (USA) | 99.702 | 100.000 | blank-equal | 105 | 105-285 | unko blank, ares blank |
| Combatribes, The (USA) | 96.271 | 100.000 | blank-equal | 70 | 65-298 | unko blank, ares blank |
| Earth Defense Force (USA) | 6.046 | 100.000 | blank-equal | none (10f grid) | 117-334 | unko blank, ares blank |
| Earth Defense Force (USA, Europe) (Switch Online) | 6.046 | 100.000 | blank-equal | none (10f grid) | 117-334 | unko blank, ares blank |
| Head-On Soccer (USA) | 96.739 | 100.000 | blank-equal | 20 | 17-382 | unko blank, ares blank |
| Michael Andretti's Indy Car Challenge (USA) | 0.000 | 100.000 | blank-equal | none (10f grid) | 101-384 | unko blank, ares blank |
| Michael Andretti's Indy Car Challenge (USA) (Sample) | 0.000 | 100.000 | blank-equal | none (10f grid) | 101-384 | unko blank, ares blank |
| Nosferatu (USA) | 99.503 | 100.000 | blank-equal | none (10f grid) | 98-366 | unko blank, ares blank |
| Secret of Evermore (USA) | 95.864 | 100.000 | blank-equal | 70 | 70-321 | unko blank, ares blank |
| Sterling Sharpe - End 2 End (USA) | 98.330 | 100.000 | blank-equal | 110 | 106-327 | unko blank, ares blank |
| Super Bases Loaded (USA) | 98.333 | 100.000 | blank-equal | 105 | 100-387 | unko blank, ares blank |
| Tetris Attack (USA) (En,Ja) | 99.402 | 100.000 | blank-equal | 100 | 100-337 | unko blank, ares blank |
| Top Gear 3000 (USA) | 84.056 | 100.000 | blank-equal | none (10f grid) | 62-296 | unko blank, ares blank |
| True Golf Classics - Wicked 18 (USA) | 1.597 | 100.000 | blank-equal | 100 | 99-382 | unko blank, ares blank |
| Ultima - The False Prophet (USA) | 96.570 | 100.000 | blank-equal | none (10f grid) | 112-381 | unko blank, ares blank |
| Doom (USA) | 89.172 | 91.912 | one-side-blank | none (10f grid) | 5-399 | unko blank, ares content |
| Jungle Book, The (USA) | 90.309 | 90.309 | one-side-blank | none (10f grid) | 51-399 | unko blank, ares content |
| Madden NFL 96 (USA) | 87.558 | 84.576 | one-side-blank | 85 | 98-399 | unko blank, ares content |
| Madden NFL 96 (USA) (Sample) | 87.558 | 84.576 | one-side-blank | 85 | 98-399 | unko blank, ares content |
| Mighty Max (USA) (Auto Demo) | 5.333 | 5.397 | one-side-blank | none (10f grid) | 76-399 | unko blank, ares content |
| NHL 95 (USA) | 0.000 | 1.357 | one-side-blank | none (10f grid) | 111-399 | unko blank, ares content |
| NHL 96 (USA) | 0.000 | 1.376 | one-side-blank | none (10f grid) | 113-399 | unko blank, ares content |
| NHL 97 (USA) | 0.000 | 1.376 | one-side-blank | none (10f grid) | 113-399 | unko blank, ares content |
| NHL 97 (USA) (Rev 1) | 0.000 | 1.376 | one-side-blank | none (10f grid) | 113-399 | unko blank, ares content |
| PowerFest 94 (USA) (Competition Cart, 10k points) | 72.189 | 71.402 | one-side-blank | none (10f grid) | 99-399 | unko blank, ares content |
| PowerFest 94 (USA) (Competition Cart, 1m points) | 72.189 | 71.402 | one-side-blank | none (10f grid) | 99-399 | unko blank, ares content |
| Romance of the Three Kingdoms II (USA) | 96.600 | 98.314 | one-side-blank | none (10f grid) | 94-399 | unko blank, ares content |
| Secret of Mana (USA) | 99.135 | 99.135 | one-side-blank | none (10f grid) | 25-399 | unko blank, ares content |
| Secret of Mana (USA) (Virtual Console) | 99.135 | 99.135 | one-side-blank | none (10f grid) | 25-399 | unko blank, ares content |
| Spider-Man (USA) | 67.336 | 68.438 | one-side-blank | none (10f grid) | 47-399 | unko blank, ares content |
| Stunt Race FX (USA) (Rev 1) | 99.091 | 0.673 | one-side-blank | none (10f grid) | 75-399 | unko blank, ares content |
| Super Goal! 2 (USA) | 0.417 | 0.417 | one-side-blank | renders at 400 | 15-359 | unko content, ares blank |
| Super Mario World 2 - Yoshi's Island (USA) | 99.475 | 50.164 | one-side-blank | none (10f grid) | 77-399 | unko blank, ares content |
| Super Mario World 2 - Yoshi's Island (USA) (Rev 1) | 99.475 | 50.164 | one-side-blank | none (10f grid) | 77-399 | unko blank, ares content |
| Young Merlin (USA) | 69.252 | 22.020 | one-side-blank | none (10f grid) | 101-399 | unko blank, ares content |

**Blank-equal is not the same as parity.** Seven of the 15 blank-equal rows are
blank *only because 400 frames lands after both engines' or ares' render
window*: unko never produced a non-blank frame at any 10-frame sample, while
ares rendered at frames 62-384 (Earth Defense Force x2, Michael Andretti x2,
Nosferatu, Top Gear 3000, Ultima). Their old scores (0.000, 6.046, 84.056,
96.570, 99.503) were measuring that one-side blank. Eight more blank-equal rows
(unko first render 20-110) rendered on both sides and then returned to black.
The one blank-differing row rendered on both sides, then showed the same blank
with different colours at 400.

For the 19 unko-blank rows, 17 never showed content on unko at a 10-frame
sample while ares was still rendering at 399; Madden NFL 96 (and its Sample
duplicate) rendered at frame 85 and then went blank. Super Goal! 2 is the
opposite: unko renders at 400 while ares rendered 15-359 and then went blank.

### Rows whose score got worse

None regressed **from 100** (none of the 80 was at 100 before). Of the 79
scored rows, 45 improved, 25 declined, 9 kept the same value, and 1 became null.
The declines are single-frame snapshot effects: the 120-frame row compared an
earlier, often static screen; the 400-frame row lands on a different state, and
for 10 of the 25 one side is blank at 400. The largest declines are Stunt Race
FX 99.091 -> 0.673 (unko blank), Pocky & Rocky 93.379 -> 0.893 (both render, the
animated scene differs), Rampart 99.167 -> 39.777, Nigel Mansell 91.510 ->
40.653 and Yoshi's Island 99.475 -> 50.164 (unko blank). The full 25 are below.

| 120 (old) | 400 | class | title |
| ---: | ---: | --- | --- |
| 99.091 | 0.673 | one-side-blank | Stunt Race FX (USA) (Rev 1) |
| 93.379 | 0.893 | real-difference | Pocky & Rocky (USA) |
| 99.167 | 39.777 | real-difference | Rampart (USA) |
| 91.510 | 40.653 | real-difference | Nigel Mansell's World Championship Racing (USA) |
| 99.475 | 50.164 | one-side-blank | Super Mario World 2 - Yoshi's Island (USA) |
| 99.475 | 50.164 | one-side-blank | Super Mario World 2 - Yoshi's Island (USA) (Rev 1) |
| 69.252 | 22.020 | one-side-blank | Young Merlin (USA) |
| 96.029 | 52.656 | real-difference | Tetris & Dr. Mario (USA) |
| 96.309 | 65.542 | real-difference | Pagemaster, The (USA) |
| 97.393 | 76.842 | real-difference | Power Rangers Zeo - Battle Racers (USA) |
| 63.049 | 54.241 | real-difference | Super Tennis (USA) |
| 63.049 | 54.241 | real-difference | Super Tennis (USA) (Arcade) |
| 98.013 | 93.729 | real-difference | Rendering Ranger R2 (USA) (Limited Run Games) |
| 98.441 | 94.639 | real-difference | BlaZeon - The Bio-Cyborg Challenge (USA) |
| 99.618 | 95.888 | real-difference | Mighty Morphin Power Rangers - The Fighting Edition (USA) |
| 87.558 | 84.576 | one-side-blank | Madden NFL 96 (USA) |
| 87.558 | 84.576 | one-side-blank | Madden NFL 96 (USA) (Sample) |
| 95.729 | 92.839 | real-difference | Hunt for Red October, The (USA) |
| 95.729 | 92.839 | real-difference | Tom and Jerry (USA) |
| 99.974 | 97.552 | real-difference | Sonic Blast Man II (USA) |
| 99.969 | 97.552 | real-difference | Sonic Blast Man (USA) |
| 91.652 | 89.805 | real-difference | Pitfall - The Mayan Adventure (USA) |
| 72.189 | 71.402 | one-side-blank | PowerFest 94 (USA) (Competition Cart, 10k points) |
| 72.189 | 71.402 | one-side-blank | PowerFest 94 (USA) (Competition Cart, 1m points) |
| 94.700 | 94.575 | real-difference | Chessmaster, The (USA) |

`audio_pct` also declined for 29 of the 80. `diff-audio-raw.py` compares the
whole captured stream, so a 400-frame run is 3.3x longer and any DSP phase
difference accumulates; this is a capture-length property, not evidence of an
audio regression. Audio improved for 16 rows and was unchanged for 35.

### USA rows still below 100 (next-pass worklist, 54)

All 54 are eligible; 34 render on both sides (`uniform: no`), 20 are
one-side-blank (`uniform: mixed`).

| score | title |
| ---: | --- |
| 99.721 | Emmitt Smith Football (USA) |
| 99.677 | True Golf Classics - Waialae Country Club (USA) |
| 99.167 | Goal! (USA) |
| 99.135 | Secret of Mana (USA) |
| 99.135 | Secret of Mana (USA) (Virtual Console) |
| 98.622 | Peace Keepers, The (USA) |
| 98.314 | Romance of the Three Kingdoms II (USA) |
| 97.552 | Sonic Blast Man (USA) |
| 97.552 | Sonic Blast Man II (USA) |
| 97.271 | Uncharted Waters (USA) |
| 97.257 | Lord of Darkness (USA) |
| 97.064 | Ys III - Wanderers from Ys (USA) |
| 96.654 | Mecarobot Golf (USA) |
| 95.888 | Mighty Morphin Power Rangers - The Fighting Edition (USA) |
| 94.639 | BlaZeon - The Bio-Cyborg Challenge (USA) |
| 94.575 | Chessmaster, The (USA) |
| 93.729 | Rendering Ranger R2 (USA) (Limited Run Games) |
| 92.839 | Hunt for Red October, The (USA) |
| 92.839 | Tom and Jerry (USA) |
| 91.912 | Doom (USA) |
| 91.229 | NTF 2.5 Test Cartridge (USA) (Rev A) |
| 90.309 | Jungle Book, The (USA) |
| 89.997 | Mega Man X2 (USA) |
| 89.997 | Mega Man X3 (USA) |
| 89.805 | Pitfall - The Mayan Adventure (USA) |
| 84.576 | Madden NFL 96 (USA) |
| 84.576 | Madden NFL 96 (USA) (Sample) |
| 78.782 | Taz-Mania (USA) |
| 78.782 | Taz-Mania (USA) (Rev 1) |
| 77.651 | Football Fury (USA) |
| 76.842 | Power Rangers Zeo - Battle Racers (USA) |
| 71.402 | PowerFest 94 (USA) (Competition Cart, 10k points) |
| 71.402 | PowerFest 94 (USA) (Competition Cart, 1m points) |
| 68.438 | Spider-Man (USA) |
| 65.542 | Pagemaster, The (USA) |
| 63.396 | Metal Marines (USA) |
| 54.241 | Super Tennis (USA) |
| 54.241 | Super Tennis (USA) (Arcade) |
| 52.656 | Tetris & Dr. Mario (USA) |
| 50.164 | Super Mario World 2 - Yoshi's Island (USA) |
| 50.164 | Super Mario World 2 - Yoshi's Island (USA) (Rev 1) |
| 42.320 | Noughts & Crosses (USA) (Possible Proto) (Nintendo Gateway System) |
| 40.653 | Nigel Mansell's World Championship Racing (USA) |
| 39.777 | Rampart (USA) |
| 22.020 | Young Merlin (USA) |
| 5.397 | Mighty Max (USA) (Auto Demo) |
| 1.376 | NHL 96 (USA) |
| 1.376 | NHL 97 (USA) |
| 1.376 | NHL 97 (USA) (Rev 1) |
| 1.357 | NHL 95 (USA) |
| 0.893 | Pocky & Rocky (USA) |
| 0.673 | Stunt Race FX (USA) (Rev 1) |
| 0.417 | Super Goal! 2 (USA) |
| 0.000 | EarthBound (USA) |

Separately, the 7 blank-equal rows whose unko side never rendered while ares
did (Earth Defense Force x2, Michael Andretti x2, Nosferatu, Top Gear 3000,
Ultima) are no longer below 100 but are still unko rendering failures. Do not
treat them as fixed.

### Reproduce

```sh
# partition table + the USA worklist
python3 tools/snes-accuracy/regions.py --report
python3 tools/snes-accuracy/regions.py --region USA --write-worklist "$WORK/usa.jsonl"

# 400-frame pass (8 shards, no input, region pinned by run.py)
python3 tools/snes-accuracy/stratified.py run \
  --sample "$WORK/usa.jsonl" --workdir "$WORK/campaign" \
  --workers 8 --frames 400 --schedules plain
python3 tools/snes-accuracy/stratified.py merge \
  --sample "$WORK/usa.jsonl" --workdir "$WORK/campaign" --schedule plain \
  --out "$WORK/usa-merged.jsonl" --detail
python3 tools/snes-accuracy/stratified.py apply \
  --ledger compatibility/accuracy-snes.jsonl --results "$WORK/usa-merged.jsonl" --dry-run
```

`$WORK` on `/var/home` or `/var/tmp`, not `/tmp`.

## SNES DAT scan: the set and the ledger, checked against No-Intro 2026.11.14 (2026-12-09)

The campaign partitions games by the No-Intro region tag in the title, and every ledger
row's SHA-256 came from a ZIP member, but neither had been checked against the
authoritative DAT. A mislabelled archive would silently move a game into the wrong
region. `tools/snes-accuracy/dat_scan.py` now hashes every archive once and classifies
it; this note records what the first full scan found.

**DAT provenance.** `/var/home/Lordra/.cache/no-intro/snes-metadat.dat`, extracted from
`https://github.com/libretro/libretro-database` `metadat/no-intro/`.

```
name      Nintendo - Super Nintendo Entertainment System
version   2026.11.14
sha256    c46a41df05343c66c0a4d40cb13570ea9806a8539318667656fcbc835ae1c568
bytes     880732
entries   3746 rom entries (3,746 distinct SHA-1)
```

The SHA-256 above is the pin: a later scan that sees a different one is looking at a
different DAT and its counts are not comparable.

**Method.** The DAT is clrmamepro text, not XML, so it is tokenized and parsed directly
(`parse_dat`; quoted strings, parentheses and decimal/hex numbers all handled). Every
ZIP's single member is read once and hashed for size, CRC32, MD5, SHA1 and SHA256; the
SHA1 is looked up in the DAT. `exact` means the SHA1 matches and the ZIP stem equals the
DAT *ROM* name stem (the per-file identity - the `game` name is not unique and drops
tags), `renamed` means the SHA1 matches under a different name, `not_in_dat` means no
SHA1 match. Hashing and classification are separate: the scan writes JSON, the report
classifies from it, so the set is read exactly once.

```sh
# 8 shards, ~10 GB of reads; $WORK on /var, never /tmp
mkdir -p "$WORK/datscan"
for i in 0 1 2 3 4 5 6 7; do
  nice -n 19 env TMPDIR=/var/tmp python3 tools/snes-accuracy/dat_scan.py scan \
    --out "$WORK/datscan/scan-$i.json" --shard $i/8 &
done; wait
python3 tools/snes-accuracy/dat_scan.py report \
  --results "$WORK"/datscan/scan-*.json --json-out "$WORK/datscan/report.json"

# tests
python3 -m unittest discover -s tools/snes-accuracy -p 'test_*.py'
```

## Counts

| class | archives |
|---|---:|
| scanned (all 4,642 ZIPs, 0 unreadable) | 4642 |
| `exact` | 3591 |
| `renamed` | 240 (5 case-only, 46 change region) |
| `not_in_dat` | 811 |
| DAT entries with no local ZIP | 122 |

3,831 archives match 3,624 distinct DAT entries by SHA1 (the extra 207 share content
with another archive); those 3,624 plus the 122 missing account for all 3,746 entries.
The set itself holds 4221 unique contents under 4,642 names. The 240 renamed
archives are the defect this scan was for, but 194 only change non-region tags
(`(Proto)` date dropped, `(Wii)` -> `(Virtual Console)`, name respelling). **46 move
region** and are listed first below.

## Region moves among the renamed archives (46)

| archive name (wrong tag) | DAT name (true tag) | region |
|---|---|---|
| Bananas de Pijamas (USA) (Pirate).zip | Bananas de Pijamas (Peru) (En) (Pirate) | USA -> Unknown (DAT: Peru) |
| Cool World (Spain) (En).zip | Cool World (Europe) | Spain -> Europe |
| Copa Libertadores 3 (USA) (Es) (Pirate).zip | Copa Libertadores 3 (Peru) (Es) (Pirate) | USA -> Unknown (DAT: Peru) |
| DSP1 Tech Demo (USA) (Tech Demo).zip | DSP1 Tech Demo (World) (Tech Demo) | USA -> World |
| Descentralizado 1993 (USA) (Pirate).zip | Descentralizado 1993 (Peru) (Ja) (Pirate) | USA -> Unknown (DAT: Peru) |
| Firemen, The (Europe) (Beta).zip | Firemen, The (USA) (Proto) | Europe -> USA |
| Fork Parker's Crunch Out (World) (Aftermarket) (Unl).zip | Fork Parker's Crunch Out (USA) (Aftermarket) (Unl) | World -> USA |
| Futbol Excitante (USA) (Es) (Pirate).zip | Futbol Excitante (Peru) (Es) (Pirate) | USA -> Unknown (DAT: Peru) |
| Futebol Brasileiro 96 (USA) (Pt) (Pirate).zip | Futebol Brasileiro 96 (Brazil) (Pirate) | USA -> Brazil |
| Gourmet Warriors (World) (Aftermarket) (Unl).zip | Gourmet Warriors (USA) (Piko Interactive) | World -> USA |
| Iron Commando (World) (Piko Interactive).zip | Iron Commando (Europe) (Piko Interactive) | World -> Europe |
| Moto-X (World) (Aftermarket) (Unl).zip | Moto-X (USA) (Aftermarket) (Unl) | World -> USA |
| Mr. Bloppy Saves the World (World) (Aftermarket) (Unl).zip | Mr. Bloppy Saves the World (USA) (Piko Interactive) | World -> USA |
| Nightmare Busters (USA, Europe) (Unl).zip | Nightmare Busters (World) (Super Fighter Team) (Unl) | USA -> World |
| Putty Squad (Europe) (Beta).zip | Putty Squad (USA) (Proto) | Europe -> USA |
| Rayman (USA) (Proto).zip | Rayman (Europe) (Proto) | USA -> Europe |
| River City Girls Zero (USA) (De) (Switch).zip | River City Girls Zero (World) (De) (Switch) | USA -> World |
| River City Girls Zero (USA) (Es) (Switch).zip | River City Girls Zero (World) (Es) (Switch) | USA -> World |
| River City Girls Zero (USA) (Fr) (Switch).zip | River City Girls Zero (World) (Fr) (Switch) | USA -> World |
| River City Girls Zero (USA) (It) (Switch).zip | River City Girls Zero (World) (It) (Switch) | USA -> World |
| River City Girls Zero (USA) (Ja) (Switch).zip | River City Girls Zero (World) (Ja) (Switch) | USA -> World |
| River City Girls Zero (USA) (Ko) (Switch).zip | River City Girls Zero (World) (Ko) (Switch) | USA -> World |
| River City Girls Zero (USA) (Original Translation, Switch).zip | River City Girls Zero (World) (Switch) (Original Translation) | USA -> World |
| River City Girls Zero (USA) (RCG Translation, Switch).zip | River City Girls Zero (World) (Switch) (RCG Translation) | USA -> World |
| River City Girls Zero (USA) (Zh-Hans) (Steam).zip | River City Girls Zero (World) (Zh-Hans) (Steam) | USA -> World |
| River City Girls Zero (USA) (Zh-Hans) (Switch).zip | River City Girls Zero (World) (Zh-Hans) (Switch) | USA -> World |
| River City Girls Zero (USA) (Zh-Hant) (Steam).zip | River City Girls Zero (World) (Zh-Hant) (Steam) | USA -> World |
| River City Girls Zero (USA) (Zh-Hant) (Switch).zip | River City Girls Zero (World) (Zh-Hant) (Switch) | USA -> World |
| Ronaldinho Soccer 97 (USA) (Pt) (Pirate).zip | Ronaldinho Soccer 97 (Brazil) (Pirate) | USA -> Brazil |
| SA1 Demonstration Program (Unknown).zip | SA1 Demonstration Program (World) (Tech Demo) | Unknown -> World |
| Sextris (USA) (Pirate).zip | Sextris (Peru) (En) (Pirate) | USA -> Unknown (DAT: Peru) |
| Socks the Cat Rocks the Hill (World) (Unl).zip | Socks the Cat Rocks the Hill (USA, Europe) (Second Dimension) (Unl) | World -> USA |
| Sonic Blast Man (Spain) (En).zip | Sonic Blast Man (Europe) | Spain -> Europe |
| Soul Blazer (Scandinavia) (En).zip | Soul Blazer (Europe) | Unknown -> Europe |
| Stone Protectors (USA) (Steam) (Unl).zip | Stone Protectors (World) (Steam) | USA -> World |
| Street Fighter V (World) (Pirate).zip | Street Fighter V (USA) (Pirate) | World -> USA |
| Super 3D Noah's Ark (World) (Aftermarket) (Unl).zip | Super Noah's Ark 3D (USA) (Piko Interactive) (Unl) | World -> USA |
| Super Campeones (USA) (Es) (Pirate).zip | Super Campeones (Peru) (Es) (Pirate) | USA -> Unknown (DAT: Peru) |
| Super Campeones 4 (USA) (Es) (Pirate).zip | Super Campeones 4 (Peru) (Es) (Pirate) | USA -> Unknown (DAT: Peru) |
| Super Copa (Latin America) (Es,Pt).zip | Super Copa (USA) (Es,Pt) | Unknown -> USA |
| Super Descentralizado 1995 (USA) (Es) (Pirate).zip | Super Descentralizado 1995 (Peru) (Es) (Pirate) | USA -> Unknown (DAT: Peru) |
| Super Descentralizado II (USA) (Es) (Pirate).zip | Super Descentralizado II (Peru) (Es) (Pirate) | USA -> Unknown (DAT: Peru) |
| Super Puyo Puyo 2 (USA, Europe) (Ja) (Switch Online).zip | Super Puyo Puyo 2 (World) (Ja) (Switch Online) | USA -> World |
| Super Thor Quest (World) (Aftermarket) (Unl).zip | Super Thor Quest (USA) (Aftermarket) (Unl) | World -> USA |
| Tom & Jerry (USA) (Proto) (1994-07-11).zip | Tom vs Jerry - The Chase Is On! (Europe) (Proto 1) | USA -> Europe |
| Tom vs Jerry - The Chase Is On! (USA) (Proto) (1995-04-28).zip | Tom vs Jerry - The Chase Is On! (Europe) (Proto 2) | USA -> Europe |

### Renamed archives whose region tag is unchanged (194)

```
3-jigen Kakutou Ballz (Japan) (Sample).zip  ->  3-jigen Kakutou Ballz (Japan) (En) (Sample)  [Japan]
3-jigen Kakutou Ballz (Japan).zip  ->  3-jigen Kakutou Ballz (Japan) (En)  [Japan]
Akagawa Jirou - Majotachi no Nemuri (Japan) (Rev 1).zip  ->  Akagawa Jirou - Majo-tachi no Nemuri (Japan) (Rev 1)  [Japan]
Akagawa Jirou - Majotachi no Nemuri (Japan).zip  ->  Akagawa Jirou - Majo-tachi no Nemuri (Japan)  [Japan]
Angelique (Japan) (Premium Box).zip  ->  Angelique - Premium Box (Japan)  [Japan]
Apocalypse II (Europe) (Proto 2) (1997-10-28).zip  ->  Apocalypse II (Europe) (Proto 2)  [Europe]
Armored Police - Metal Jack (USA) (Proto 2) (1992-07-30).zip  ->  Armored Police - Metal Jack (USA) (Proto 2)  [USA]
Aryol (Japan).zip  ->  Ugoku E Ver. 2.0 - Aryol (Japan) (En,Ja)  [Japan]
Assault Suits Valken (World) (Switch).zip  ->  Assault Suits Valken (World) (En) (Switch)  [World]
Atlas, The - Renaissance Voyager (Japan) (Rev 1) (NP).zip  ->  Atlas, The - Renaissance Voyager (Japan) (Rev 1)  [Japan]
Atmosfear (USA) (Proto) (1994-07-12).zip  ->  Atmosfear (USA) (Proto)  [USA]
Barbie Super Model (USA).zip  ->  Barbie - Super Model (USA)  [USA]
Barbie Vacation Adventure (USA) (Proto).zip  ->  Barbie - Vacation Adventure (USA) (Proto)  [USA]
Bishoujo Senshi Sailor Moon S - Kondo wa Puzzle de Oshioki yo! (Japan).zip  ->  Bishoujo Senshi Sailor Moon S - Kondo wa Puzzle de Oshioki yo!! (Japan)  [Japan]
Blue Crystalrod, The (Japan).zip  ->  Blue Crystal Rod, The (Japan)  [Japan]
Blues Brothers, The (Japan).zip  ->  Blues Brothers, The (Japan) (En)  [Japan]
Brunswick World Tournament of Champions (USA).zip  ->  Brunswick World - Tournament of Champions (USA)  [USA]
California Games II (Japan).zip  ->  California Games II (Japan) (En,Ja)  [Japan]
Chaos Drop (Europe) (Proto 1) (1993-03-03).zip  ->  Chaos Drop (Europe) (Proto 1)  [Europe]
Chaos Drop (Europe) (Proto 2) (1993-03-10).zip  ->  Chaos Drop (Europe) (Proto 2)  [Europe]
Chou Gojira - Super Godzilla (Japan) (Rev 1).zip  ->  Chou Gojira (Japan) (Rev 1)  [Japan]
Chou Gojira - Super Godzilla (Japan).zip  ->  Chou Gojira (Japan)  [Japan]
Clay Fighter (World) (Evercade).zip  ->  Clay Fighter (World) (Evercade) (Fixed)  [World]
Clay Fighter 2 - Judgment Clay (World) (Evercade).zip  ->  Clay Fighter 2 - Judgment Clay (World) (Evercade) (Fixed)  [World]
Clockwerx (Japan).zip  ->  ClockWerx (Japan)  [Japan] [case only]
Contra Spirits (Japan) (En).zip  ->  Contra Spirits (Japan)  [Japan]
Controller Test Cassette (Japan).zip  ->  Controller Test Cassette (Japan) (En)  [Japan]
Crash Dummy - Dr. Zabu o Sukuidase (Japan).zip  ->  Crash Dummy - Dr. Zabu o Sukuidase (Japan) (En)  [Japan]
Creepy Bird (World) (v1.02) (Digital Release) (Aftermarket) (Unl).zip  ->  Creepy Bird (World) (v1.02) (Digital) (Aftermarket) (Unl)  [World]
Creepy Bird (World) (v1.02) (Retro-Bit Generations) (Aftermarket) (Unl).zip  ->  Creepy Bird (World) (v1.02) (Digital) (Retro-Bit Generations) (Aftermarket) (Unl)  [World]
Darius Twin (World) (Darius Cozmic Collection).zip  ->  Darius Twin (World) (En) (Darius Cozmic Collection)  [World]
David Crane's Amazing Tennis (Japan).zip  ->  Amazing Tennis (Japan) (En)  [Japan]
Down the World - Mervil's Ambition (Japan) (Demo).zip  ->  Down the World - Mervil's Ambition (Japan) (Auto Demo)  [Japan]
DuckTales (World) (REV-A) (Aftermarket) (Unl).zip  ->  DuckTales (World) (REV-A) (NES Conversion) (Aftermarket) (Unl)  [World]
DuckTales (World) (REV-B) (Aftermarket) (Unl).zip  ->  DuckTales (World) (REV-B) (NES Conversion) (Aftermarket) (Unl)  [World]
DuckTales (World) (REV-C) (Aftermarket) (Unl).zip  ->  DuckTales (World) (REV-C) (NES Conversion) (Aftermarket) (Unl)  [World]
DuckTales (World) (REV-F) (Aftermarket) (Unl).zip  ->  DuckTales (World) (REV-F) (NES Conversion) (Aftermarket) (Unl)  [World]
Earthworm Jim 2 (World) (Evercade).zip  ->  Earthworm Jim 2 (World) (Evercade) (Fixed)  [World]
Elfaria - The Isle of the Blest (Japan).zip  ->  Elfaria - A Fantastic Theater (Japan)  [Japan]
Eurit (USA) (Proto) (1995-05-24).zip  ->  Eurit (USA) (Proto)  [USA]
Eyra - The Crow Maiden (World) (Demo) (2021-09-10) (Aftermarket) (Unl).zip  ->  Eyra - The Crow Maiden (World) (Demo 1) (Aftermarket) (Unl)  [World]
Eyra - The Crow Maiden (World) (Demo) (2022-06-07) (Aftermarket) (Unl).zip  ->  Eyra - The Crow Maiden (World) (Demo 2) (Aftermarket) (Unl)  [World]
Finalset (Japan).zip  ->  Finalset (Japan) (En)  [Japan]
Firearm (USA) (Proto) (1993-12-17).zip  ->  Firearm (USA) (Proto)  [USA]
Fireteam Rogue (USA) (Proto 2) (1995-01-16).zip  ->  Fireteam Rogue (USA) (Proto 2)  [USA]
Frank Thomas Big Hurt Baseball (Japan) (En).zip  ->  Frank Thomas Big Hurt (Japan) (En)  [Japan]
Ganbare Goemon 2 - Kiteretsu Shougun Magginesu (Japan) (Virtual Console).zip  ->  Ganbare Goemon 2 - Kiteretsu Shougun McGuiness (Japan) (Virtual Console)  [Japan]
Ganbare Goemon 2 - Kiteretsu Shougun Magginesu (Japan).zip  ->  Ganbare Goemon 2 - Kiteretsu Shougun McGuiness (Japan)  [Japan]
Gargoyles (USA) (Proto) (1994-07-19).zip  ->  Gargoyles (USA) (Proto)  [USA]
Garry Kitchen's Super Battletank (Europe).zip  ->  Super Battletank (Europe)  [Europe]
Genocide 2 (Japan).zip  ->  Genocide 2 (Japan) (En)  [Japan]
Ghoul Patrol (Europe) (Beta).zip  ->  Ghoul Patrol (Europe) (Sample)  [Europe]
GunForce - Battle Fire Engulfed Terror Island (Europe) (Proto).zip  ->  GunForce (Europe) (Proto)  [Europe]
Hammer Lock Wrestling (USA).zip  ->  Hammerlock Wrestling (USA)  [USA]
Hind Strike (USA) (Unl).zip  ->  Hind Strike (USA) (Aftermarket) (Unl)  [USA]
Horizontal Shooter (World) (Demo) (Aftermarket) (Unl).zip  ->  Horizontal Shooter (World) (Demo 1) (Aftermarket) (Unl)  [World]
Horizontal Shooter (World) (v1.1) (Demo) (Aftermarket) (Unl).zip  ->  Horizontal Shooter (World) (Demo 2) (Aftermarket) (Unl)  [World]
Iron Commando (World) (QUByte Classics).zip  ->  Iron Commando (World) (QUByte Classics) (PAL)  [World]
Jaleco Rally Big Run - The Supreme 4WD Challenge (Japan) (En) (Rev 1).zip  ->  Jaleco Rally - Big Run - The Supreme 4WD Challenge (Japan) (En) (Rev 1)  [Japan]
Jaleco Rally Big Run - The Supreme 4WD Challenge (Japan) (En).zip  ->  Jaleco Rally - Big Run - The Supreme 4WD Challenge (Japan) (En)  [Japan]
Jikkyou Powerful Pro Yakyuu - Basic Ban '98 (Japan).zip  ->  Jikkyou Powerful Pro Yakyuu - Basic '98 (Japan)  [Japan]
Jimmy Connors Pro Tennis Tour (Japan).zip  ->  Jimmy Connors Pro Tennis Tour (Japan) (En)  [Japan]
Kachou Shima Kousaku (Japan).zip  ->  Kachou Shima Kousaku - Super Business Adventure (Japan)  [Japan]
Kaite Tsukutte Asoberu Dezaemon (Japan).zip  ->  Dezaemon (Japan)  [Japan]
Kaizou Choujin Shubibinman Zero (Japan).zip  ->  Kaizou Choujin Shubibinman Zero (Japan) (Columbus Circle)  [Japan]
Kamai-tachi no Yoru (Japan).zip  ->  Kamaitachi no Yoru (Japan)  [Japan]
Kevin Keegan's Player Manager (Europe) (Auto Demo) (1993-10-20).zip  ->  Kevin Keegan's Player Manager (Europe) (Auto Demo)  [Europe]
Kevin Keegan's Player Manager (Europe) (Demo 2) (1993-06-18).zip  ->  Kevin Keegan's Player Manager (Europe) (Demo 2)  [Europe]
Kevin Keegan's Player Manager (Europe) (Sample).zip  ->  Kevin Keegan's Player Manager (Europe) (Demo 1)  [Europe]
Kikou Keisatsu Metal Jack (Japan).zip  ->  Armored Police - Metal Jack (Japan)  [Japan]
Krusty World (Japan).zip  ->  Krusty World (Japan) (En)  [Japan]
Kuusou Kagaku Sekai Gulliver Boy (Japan).zip  ->  Kuusou Kagaku Sekai - Gulliver Boy (Japan)  [Japan]
Legend (World) (Aftermarket) (Unl).zip  ->  Legend (World) (Piko Interactive)  [World]
Legend of Zelda, The (World) (Digital) (REV-F) (Aftermarket) (Pirate).zip  ->  Legend of Zelda, The (World) (REV-F) (Digital) (NES Conversion) (Aftermarket) (Pirate)  [World]
Legend of Zelda, The (World) (Digital) (REV-G) (Aftermarket) (Pirate).zip  ->  Legend of Zelda, The (World) (REV-G) (Digital) (NES Conversion) (Aftermarket) (Pirate)  [World]
Lion King, The (World) (Disney Classic Games).zip  ->  Lion King, The (World) (En) (Disney Classic Games)  [World]
Maerchen Adventure Cotton 100% (Japan) (Columbus Circle) (Reprint).zip  ->  Maerchen Adventure Cotton 100% (Japan) (Columbus Circle)  [Japan]
Magical Drop 2 (Japan) (Bunka Housou Special Version).zip  ->  Magical Drop 2 - Bunka Housou Special Version (Japan)  [Japan]
Major Title (Japan).zip  ->  Major Title (Japan) (En)  [Japan]
Mask (Japan).zip  ->  Mask (Japan) (En)  [Japan]
Masters - Harukanaru Augusta 2 (Japan).zip  ->  Harukanaru Augusta 2 - Masters (Japan)  [Japan]
Masters New - Harukanaru Augusta 3 (Japan) (Rev 1).zip  ->  Harukanaru Augusta 3 - Masters New (Japan) (Rev 1)  [Japan]
Masters New - Harukanaru Augusta 3 (Japan).zip  ->  Harukanaru Augusta 3 - Masters New (Japan)  [Japan]
MazezaM (World) (v0.95) (Proto) (Aftermarket) (Unl).zip  ->  MazezaM (World) (Proto 1) (Aftermarket) (Unl)  [World]
MazezaM (World) (v0.97) (Proto) (Aftermarket) (Unl).zip  ->  MazezaM (World) (Proto 2) (Aftermarket) (Unl)  [World]
Mega Man II (World) (REV-B) (Aftermarket) (Pirate).zip  ->  Mega Man II (World) (REV-B) (NES Conversion) (Aftermarket) (Unl)  [World]
Mega Man II (World) (REV-C) (Aftermarket) (Pirate).zip  ->  Mega Man II (World) (REV-C) (NES Conversion) (Aftermarket) (Unl)  [World]
Mega Man IV (World) (REV-A) (Aftermarket) (Pirate).zip  ->  Mega Man IV (World) (REV-A) (NES Conversion) (Aftermarket) (Unl)  [World]
Mega Man IV (World) (REV-D) (Aftermarket) (Pirate).zip  ->  Mega Man IV (World) (REV-D) (NES Conversion) (Aftermarket) (Unl)  [World]
Mega Man IV (World) (REV-E) (Aftermarket) (Pirate).zip  ->  Mega Man IV (World) (REV-E) (NES Conversion) (Aftermarket) (Unl)  [World]
Mer Wars (USA) (Proto) (1993-12-15).zip  ->  Mer Wars (USA) (Proto)  [USA]
Metal Jack (USA) (Proto) (1992-07-30).zip  ->  Armored Police - Metal Jack (USA) (Proto 2)  [USA]
Metal Jack (USA) (Proto) (Earlier).zip  ->  Armored Police - Metal Jack (USA) (Proto 1)  [USA]
Metroid (World) (REV-E) (Aftermarket) (Pirate).zip  ->  Metroid (World) (REV-E) (NES Conversion) (Aftermarket) (Unl)  [World]
Miracle Girls (Japan).zip  ->  Miracle Girls - Tomomi to Mikage no Fushigi Sekai no Daibouken (Japan)  [Japan]
Mr. Bloopy - Saves the World (USA) (Demo) (1994-06-21) (Level 11-G).zip  ->  Mr. Bloopy Saves the World (USA) (Proto 1) (Level 11-G)  [USA]
Mr. Bloopy - Saves the World (USA) (Demo) (1994-06-22) (Levels-B).zip  ->  Mr. Bloopy Saves the World (USA) (Proto 1) (Levels-B)  [USA]
Mr. Bloopy - Saves the World (USA) (Proto) (1995-02-16).zip  ->  Mr. Bloopy Saves the World (USA) (Proto 2)  [USA]
Mr. Bloopy Saves the World (USA) (Demo) (1994-06-21) (Level 11-G).zip  ->  Mr. Bloopy Saves the World (USA) (Proto 1) (Level 11-G)  [USA]
Mr. Bloopy Saves the World (USA) (Demo) (1994-06-22) (Levels-B).zip  ->  Mr. Bloopy Saves the World (USA) (Proto 1) (Levels-B)  [USA]
Mr. Bloopy Saves the World (USA) (Proto) (1995-02-16).zip  ->  Mr. Bloopy Saves the World (USA) (Proto 2)  [USA]
Mr. Do! (Japan).zip  ->  Mr. Do! (Japan) (En)  [Japan]
Mr. Tuff (Europe) (En,Fr,De) (Proto) (1994-06-21).zip  ->  Mr. Tuff (Europe) (En,Fr,De) (Proto 1)  [Europe]
Mr. Tuff (Europe) (En,Fr,De) (Proto) (1994-07-12).zip  ->  Mr. Tuff (Europe) (En,Fr,De) (Proto 2)  [Europe]
Mr. Tuff (Europe) (En,Fr,De,Es,It) (Proto) (1994-12-05).zip  ->  Mr. Tuff (Europe) (En,Fr,De,Es,It) (Proto 3)  [Europe]
NBA Jam (USA) (Beta).zip  ->  NBA Jam (USA) (Sample)  [USA]
NFL Football (USA) (Proto).zip  ->  NFL Football Game (USA) (Proto)  [USA]
NFL Pro Football '94 (Japan).zip  ->  John Madden NFL Pro Football '94 (Japan)  [Japan]
NFL Quarterback Club 96 (Europe) (Beta).zip  ->  NFL Quarterback Club 96 (Europe) (Sample)  [Europe]
Naki no Ryuu - Mahjong Hishouden (Japan).zip  ->  Mahjong Hishouden - Naki no Ryuu (Japan)  [Japan]
Nightmare Busters (Europe) (Proto 1).zip  ->  Nightmare Busters (Europe) (Proto 2) (1994-09-04)  [Europe]
Nightmare Busters (World) (Unl).zip  ->  Nightmare Busters (World) (Super Fighter Team) (Unl)  [World]
Pink Panther (Japan) (En).zip  ->  Pink Panther, The (Japan) (En)  [Japan]
Power Slide (Europe) (Proto) (1994-04-12).zip  ->  Power Slide (Europe) (Proto)  [Europe]
PowerFest 94 (USA) (Competition Cart).zip  ->  PowerFest 94 (USA) (Competition Cart, 10k points)  [USA]
Q-bert 3 (Japan).zip  ->  Q-bert 3 (Japan) (En)  [Japan]
Rap Jam - Volume One (USA) (En,Fr,Es).zip  ->  RapJam - Volume One (USA) (En,Fr,Es)  [USA]
Red October (Japan).zip  ->  Red October (Japan) (En)  [Japan]
Revolution X (Germany).zip  ->  Revolution X (Germany) (En)  [Germany]
RoboCop versus The Terminator (Europe).zip  ->  RoboCop Versus The Terminator (Europe)  [Europe] [case only]
RoboCop versus The Terminator (USA).zip  ->  RoboCop Versus The Terminator (USA)  [USA] [case only]
Rrodas Cross (World) (v1.01) (Demo) (Aftermarket) (Unl).zip  ->  Rrodas Cross (World) (Demo 1) (Aftermarket) (Unl)  [World]
Rrodas Cross (World) (v1.02) (Demo) (Aftermarket) (Unl).zip  ->  Rrodas Cross (World) (Demo 2) (Aftermarket) (Unl)  [World]
Rrodas Cross (World) (v1.03) (Demo) (Aftermarket) (Unl).zip  ->  Rrodas Cross (World) (Demo 3) (Aftermarket) (Unl)  [World]
SM Choukyoushi Hitomi (Japan) (Unl).zip  ->  SM Choukyoushi Hitomi Vol. 1 (Japan) (Unl)  [Japan]
Sankyo Fever! Fever! (Japan).zip  ->  Sankyo Fever! Fever! - Pachinko Jikki Simulation Game (Japan)  [Japan]
Shadowrun (Japan) (En,Ja).zip  ->  Shadowrun (Japan)  [Japan]
Shichuusuimeigaku Nyuumon - Shin Tougenkyou (Japan).zip  ->  Shichuusuimei-gaku Nyuumon - Shin Tougenkyou (Japan)  [Japan]
Shougi Club (Japan).zip  ->  Honkakuha Taikyoku Shougi - Shougi Club (Japan)  [Japan]
Skipp and Friends - Unexpected Journey (World) (Aftermarket) (Unl).zip  ->  Skipp and Friends - Unexpected Journey (World) (v1.1) (Aftermarket) (Unl)  [World]
Sleep (Japan) (Proto).zip  ->  Sleep (Japan) (En) (Proto)  [Japan]
Sound Factory (Japan) (En) (Proto) (1993-08-22).zip  ->  Sound Factory (Japan) (En) (Proto)  [Japan]
Speedy Gonzales in Los Gatos Bandidos (Europe) (Proto) (1995-03-02) (No. 04).zip  ->  Speedy Gonzales in Los Gatos Bandidos (Europe) (Proto) (No. 04)  [Europe]
Speedy Gonzales in Los Gatos Bandidos (Europe) (Proto) (1995-03-02) (No. 14).zip  ->  Speedy Gonzales in Los Gatos Bandidos (Europe) (Proto) (No. 14)  [Europe]
Sporting News Baseball, The (USA).zip  ->  Sporting News, The - Baseball (USA)  [USA]
Spot Goes to Hollywood (USA) (Proto) (1995-03-07).zip  ->  Spot Goes to Hollywood (USA) (Proto 1)  [USA]
Spot Goes to Hollywood (USA) (Proto) (1995-08-05).zip  ->  Spot Goes to Hollywood (USA) (Proto 2)  [USA]
Squaresoft Mode 7 Demo (USA) (Demo).zip  ->  Squaresoft Mode 7 Demo (USA) (Tech Demo)  [USA]
Street Racer (World) (Aftermarket) (Unl).zip  ->  Street Racer (World) (GOG)  [World]
Sufami Turbo (Japan).zip  ->  SuFami Turbo (Japan)  [Japan] [case only]
Super 3D Noah's Ark (USA) (Unl).zip  ->  Super Noah's Ark 3D (USA) (Unl)  [USA]
Super Bomberman (Japan).zip  ->  Super Bomberman (Japan) (En)  [Japan]
Super Bomberman - Panic Bomber W (Japan).zip  ->  Super Bomberman - Panic Bomber World (Japan)  [Japan]
Super Bomberman 2 (Japan) (Caravan You Taikenban).zip  ->  Super Bomberman 2 - Caravan You Taikenban (Japan)  [Japan]
Super Bomberman 5 (Japan) (Caravan Event Ban).zip  ->  Super Bomberman 5 - Caravan Event Ban (Japan)  [Japan]
Super Donkey (Japan) (En) (Proto 1) (Zelda no Densetsu - Kamigami no Triforce leftover data).zip  ->  Super Donkey (Japan) (En) (Proto 1)  [Japan]
Super Drift Out - World Rally Championships (Japan) (En).zip  ->  Super Drift Out (Japan) (En)  [Japan]
Super Drift Out - World Rally Championships (USA) (Proto) (1995-05-18).zip  ->  Super Drift Out - World Rally Championships (USA) (Proto)  [USA]
Super Fire Pro Wrestling 3 (Japan) (Demo).zip  ->  Super Fire Pro Wrestling 3 (Japan) (Auto Demo)  [Japan]
Super Fishing Big Fight (Japan).zip  ->  Super Fishing Bigfight (Japan)  [Japan]
Super Formation Soccer 95 - della Serie A (Japan) (UCC Xaqua Version).zip  ->  Super Formation Soccer 95 - della Serie A - UCC Xaqua Version (Japan)  [Japan]
Super Linearball (Japan).zip  ->  Super Linearball (Japan) (En)  [Japan]
Super Loopz (Japan).zip  ->  Super Loopz (Japan) (En)  [Japan]
Super Mario - Yoshi Island (Japan) (Rev 1) (Beta) (1995-08-21).zip  ->  Super Mario - Yoshi Island (Japan) (Rev 1) (Sample)  [Japan]
Super Mario - Yoshi Island (Japan) (Rev 2) (Beta) (1995-10-02).zip  ->  Super Mario - Yoshi Island (Japan) (Rev 2) (Sample)  [Japan]
Super Mario All-Stars (Europe) (Wii).zip  ->  Super Mario All-Stars (Europe) (Virtual Console)  [Europe]
Super Mario All-Stars (USA) (Wii).zip  ->  Super Mario All-Stars (USA) (Virtual Console)  [USA]
Super Mario Collection (Japan) (Rev 1) (Wii).zip  ->  Super Mario Collection (Japan) (Rev 1) (Virtual Console)  [Japan]
Super Mario Collection (Japan) (Rev 1).zip  ->  Super Mario Collection (Japan) (Rev 1) (NP)  [Japan]
Super Mario World (Japan) (En) (Arcade) [b].zip  ->  Super Mario World (Japan) (En) (Arcade)  [Japan]
Super Nintendo Campus Challenge 1992 (Japan) (En) (Competition Cart).zip  ->  Nintendo Challenge (Japan) (En) (Competition Cart)  [Japan]
Super Pinball - Behind the Mask (Japan).zip  ->  Super Pinball - Behind the Mask (Japan) (En)  [Japan]
Super Tetris 2 + Bombliss Genteiban (Japan) (En).zip  ->  Super Tetris 2 + Bombliss Gentei Ban (Japan) (En)  [Japan]
Superman (USA) (Auto Demo) (1992-05-25).zip  ->  Superman (USA) (Auto Demo)  [USA]
Superman (USA) (Demo) (1992-05-25).zip  ->  Superman (USA) (Auto Demo)  [USA]
Supplication (World) (v0.83) (Proto) (Aftermarket) (Unl).zip  ->  Supplication (World) (Proto) (Aftermarket) (Unl)  [World]
Suzuki Aguri no F-1 Super Driving (Japan) (En).zip  ->  Suzuki Aguri no F-1 Super Driving (Japan)  [Japan]
Sylvester and Tweety (USA) (Proto) (1993-10-11).zip  ->  Sylvester and Tweety (USA) (Proto 1)  [USA]
Sylvester and Tweety (USA) (Proto) (1993-12-15).zip  ->  Sylvester and Tweety (USA) (Proto 2)  [USA]
TKO Super Championship Boxing (USA) (Sample) (1992-08-xx).zip  ->  TKO Super Championship Boxing (USA) (Sample)  [USA]
Taiwan 16 Mahjong II - Horoscope Girls Edition (Hong Kong) (Unl).zip  ->  16 Zhang Mahjong II - Xingzuo Nulang Pian (Hong Kong) (Unl)  [Hong Kong]
Tchou (World) (Aftermarket) (Unl).zip  ->  Tchou (World) (v1.1) (Aftermarket) (Unl)  [World]
Tengai Makyou Zero (Japan) (Shounen Jump no Shou).zip  ->  Tengai Makyou Zero - Shounen Jump no Shou (Japan)  [Japan]
Tinhead (World) (QUByte Classics).zip  ->  Tinhead (World) (Piko Interactive)  [World]
Tom & Jerry (Europe) (Proto) (1994-07-11).zip  ->  Tom vs Jerry - The Chase Is On! (Europe) (Proto 1)  [Europe]
Tom to Jerry (Japan).zip  ->  Tom to Jerry (Japan) (En)  [Japan]
Tom vs Jerry - The Chase Is On! (Europe) (Proto) (1995-04-28).zip  ->  Tom vs Jerry - The Chase Is On! (Europe) (Proto 2)  [Europe]
Total Football (Europe) (Proto).zip  ->  Total Football (Europe) (En,Fr,De) (Proto)  [Europe]
Trials of Mana (World) (Collection of Mana).zip  ->  Trials of Mana (World) (En) (Collection of Mana)  [World]
Trials of Mana (World) (Rev 1) (Collection of Mana).zip  ->  Trials of Mana (World) (En) (Rev 1) (Collection of Mana)  [World]
Troddlers (Japan) (En) (Proto) (1993-02-10).zip  ->  Troddlers (Japan) (En) (Proto)  [Japan]
Ugoku E Ver. 2.0 - Aryol (Japan).zip  ->  Ugoku E Ver. 2.0 - Aryol (Japan) (En,Ja)  [Japan]
Ultima - Kyouryuu Teikoku (Japan).zip  ->  Ultima - Kyouryuu Teikoku - The Savage Empire (Japan)  [Japan]
Undercover Cops (USA) (Aftermarket) (Unl).zip  ->  Undercover Cops (USA) (Retro-Bit)  [USA]
Vortex (Japan) (En,Ja).zip  ->  Vortex - The FX Robot Battle (Japan) (En,Ja)  [Japan]
Vs. Collection (Japan).zip  ->  VS. Collection (Japan)  [Japan] [case only]
Wild Snake (USA).zip  ->  WildSnake (USA)  [USA]
Wizardry I-II-III - Story of Llylgamyn (Japan) (NP).zip  ->  Wizardry I-II-III - Story of Llylgamyn (Japan) (En,Ja) (NP)  [Japan]
Yadamon - Wonderland Dreams (Japan).zip  ->  Yadamon - Wonderland Dream (Japan)  [Japan]
Yoshi no Cookie (Japan) (En).zip  ->  Yoshi no Cookie (Japan)  [Japan]
Zen-Nihon GT Senshuken (Japan).zip  ->  Zen-Nihon GT Senshuken - Hyper Battle Game (Japan)  [Japan]
Zero 4 Champ RR (Japan) (Rev 1).zip  ->  Zero4 Champ RR (Japan) (Rev 1)  [Japan]
Zero 4 Champ RR (Japan).zip  ->  Zero4 Champ RR (Japan)  [Japan]
Zero 4 Champ RR-Z (Japan).zip  ->  Zero4 Champ RR-Z (Japan)  [Japan]
```

## Ledger identity check

4,432 rows: 4,421 carry a SHA-256 and 4,210 of those are distinct (211 rows
duplicate another row's content); 11 rows carry no SHA-256.

* **SHA-256 not in the set: 0.** Every ledger content is a member of this set.
* **Title is not the matched archive's name: 0.** Every row's title equals the stem of
  the archive with its SHA-256.
* **Rows with no SHA-256: 11** - the enhancement-chip rows (`CX4`, `DSP1`, `DSP1 B`,
  `DSP2`, `DSP3`, `DSP4`, `ST010`, `ST011`, `ST018`, `Super Game Boy`, `Super Game Boy 2`).
  Their archives exist in the set and classify exact; the rows just record no hash, so
  the identity check cannot run for them. A ledger-shape gap, not a set mismatch.
* **Set contents with no ledger row keyed by hash: 11** - exactly those same
  enhancement-chip archives (`4,221 - 4,210`).
* **Rows backed by a renamed archive: 346**, of which **31 change region** (listed
  below). The other 315 are measured rows whose title differs from the DAT only in
  non-region tags.

## Ledger rows whose region tag disagrees with the DAT (31)

| ledger title | DAT name | region |
|---|---|---|
| Bananas de Pijamas (USA) (Pirate) | Bananas de Pijamas (Peru) (En) (Pirate) | USA -> Unknown (DAT: Peru) |
| Copa Libertadores 3 (USA) (Es) (Pirate) | Copa Libertadores 3 (Peru) (Es) (Pirate) | USA -> Unknown (DAT: Peru) |
| Descentralizado 1993 (USA) (Pirate) | Descentralizado 1993 (Peru) (Ja) (Pirate) | USA -> Unknown (DAT: Peru) |
| Fork Parker's Crunch Out (World) (Aftermarket) (Unl) | Fork Parker's Crunch Out (USA) (Aftermarket) (Unl) | World -> USA |
| Futbol Excitante (USA) (Es) (Pirate) | Futbol Excitante (Peru) (Es) (Pirate) | USA -> Unknown (DAT: Peru) |
| Futebol Brasileiro 96 (USA) (Pt) (Pirate) | Futebol Brasileiro 96 (Brazil) (Pirate) | USA -> Brazil |
| Gourmet Warriors (World) (Aftermarket) (Unl) | Gourmet Warriors (USA) (Piko Interactive) | World -> USA |
| Iron Commando (World) (Piko Interactive) | Iron Commando (Europe) (Piko Interactive) | World -> Europe |
| Moto-X (World) (Aftermarket) (Unl) | Moto-X (USA) (Aftermarket) (Unl) | World -> USA |
| Mr. Bloppy Saves the World (World) (Aftermarket) (Unl) | Mr. Bloppy Saves the World (USA) (Piko Interactive) | World -> USA |
| Rayman (USA) (Proto) | Rayman (Europe) (Proto) | USA -> Europe |
| River City Girls Zero (USA) (It) (Switch) | River City Girls Zero (World) (It) (Switch) | USA -> World |
| River City Girls Zero (USA) (Ja) (Switch) | River City Girls Zero (World) (Ja) (Switch) | USA -> World |
| River City Girls Zero (USA) (Zh-Hans) (Switch) | River City Girls Zero (World) (Zh-Hans) (Switch) | USA -> World |
| River City Girls Zero (USA) (Zh-Hant) (Steam) | River City Girls Zero (World) (Zh-Hant) (Steam) | USA -> World |
| Ronaldinho Soccer 97 (USA) (Pt) (Pirate) | Ronaldinho Soccer 97 (Brazil) (Pirate) | USA -> Brazil |
| Sextris (USA) (Pirate) | Sextris (Peru) (En) (Pirate) | USA -> Unknown (DAT: Peru) |
| Socks the Cat Rocks the Hill (World) (Unl) | Socks the Cat Rocks the Hill (USA, Europe) (Second Dimension) (Unl) | World -> USA |
| Sonic Blast Man (Spain) (En) | Sonic Blast Man (Europe) | Spain -> Europe |
| Soul Blazer (Scandinavia) (En) | Soul Blazer (Europe) | Unknown -> Europe |
| Street Fighter V (World) (Pirate) | Street Fighter V (USA) (Pirate) | World -> USA |
| Super 3D Noah's Ark (World) (Aftermarket) (Unl) | Super Noah's Ark 3D (USA) (Piko Interactive) (Unl) | World -> USA |
| Super Campeones (USA) (Es) (Pirate) | Super Campeones (Peru) (Es) (Pirate) | USA -> Unknown (DAT: Peru) |
| Super Campeones 4 (USA) (Es) (Pirate) | Super Campeones 4 (Peru) (Es) (Pirate) | USA -> Unknown (DAT: Peru) |
| Super Copa (Latin America) (Es,Pt) | Super Copa (USA) (Es,Pt) | Unknown -> USA |
| Super Descentralizado 1995 (USA) (Es) (Pirate) | Super Descentralizado 1995 (Peru) (Es) (Pirate) | USA -> Unknown (DAT: Peru) |
| Super Descentralizado II (USA) (Es) (Pirate) | Super Descentralizado II (Peru) (Es) (Pirate) | USA -> Unknown (DAT: Peru) |
| Super Puyo Puyo 2 (USA, Europe) (Ja) (Switch Online) | Super Puyo Puyo 2 (World) (Ja) (Switch Online) | USA -> World |
| Super Thor Quest (World) (Aftermarket) (Unl) | Super Thor Quest (USA) (Aftermarket) (Unl) | World -> USA |
| Tom & Jerry (USA) (Proto) (1994-07-11) | Tom vs Jerry - The Chase Is On! (Europe) (Proto 1) | USA -> Europe |
| Tom vs Jerry - The Chase Is On! (USA) (Proto) (1995-04-28) | Tom vs Jerry - The Chase Is On! (Europe) (Proto 2) | USA -> Europe |

**Does the region partition move today?** No. All 31 rows score 100.0, and the current
below-100 population is 409 unique contents with **zero** overlap with this list, so the
2026-12-09 partition table is unchanged. The defect is latent: if any of these rows is
re-measured below 100 it is scheduled under the wrong region.
22 of the 31 are already outside campaign policy
(Unl/Pirate/Aftermarket/Proto), leaving **9 eligible rows** that could be
mis-scheduled:

* Iron Commando (World) (Piko Interactive) -> Europe
* River City Girls Zero (USA) (It) (Switch) -> World
* River City Girls Zero (USA) (Ja) (Switch) -> World
* River City Girls Zero (USA) (Zh-Hans) (Switch) -> World
* River City Girls Zero (USA) (Zh-Hant) (Steam) -> World
* Sonic Blast Man (Spain) (En) -> Europe
* Soul Blazer (Scandinavia) (En) -> Europe
* Super Copa (Latin America) (Es,Pt) -> USA
* Super Puyo Puyo 2 (USA, Europe) (Ja) (Switch Online) -> World

One policy gap surfaced and is the lead's to decide, not this scan's:
`regions.RELEASE_REGIONS` has no `Peru`, `Scandinavia` or `Latin America`, so those
correctly named archives land in `Unknown` even after correction. The tables print the
DAT region field in those cells. `regions.IGNORED` does recognise the DAT's
`(Peru) (Pirate)` tags, so the exclusion policy still applies.

## not_in_dat (811)

By the marker tags in the name (what the names say; no guessing at cause):

| name markers | archives |
|---|---:|
| Beta | 501 |
| Beta 1 | 84 |
| Beta 2 | 78 |
| Beta 3 | 22 |
| Sample | 20 |
| (no marker tag) | 16 |
| Demo | 16 |
| Aftermarket, Unl | 10 |
| Unl | 10 |
| Demo, Aftermarket, Unl | 8 |
| Proto | 7 |
| Beta, Aftermarket, Unl | 6 |
| Beta 4 | 5 |
| Demo, Unl | 5 |
| Pirate | 4 |
| Beta 5 | 3 |
| Beta, Unl | 3 |
| Beta 6 | 2 |
| Beta, Aftermarket, Pirate | 2 |
| Demo, Pirate | 2 |
| Beta 10 | 1 |
| Beta 11 | 1 |
| Beta 12 | 1 |
| Beta 13 | 1 |
| Beta 7 | 1 |
| Beta 8 | 1 |
| Beta 9 | 1 |

795 carry a beta/proto/demo/sample/aftermarket/unlicensed marker. The remaining 16 carry none:

```
BS-X - Sore wa Namae o Nusumareta Machi no Monogatari (Japan) (Rev 1).zip
Burn-in - Test Cartridge (USA) (Rev D).zip
Cassette Kensaki - NUS-you S Cassette (Japan) (En) (Program).zip
Cassette Kensaki - NUS-you S Cassette (Japan) (En).zip
Chrono Trigger (Japan) (Taikenban Sample ROM).zip
George Foreman's KO Boxing (USA) (Doritos Promo).zip
MACS Basic Rifle Marksmanship (USA) (v1.1e) [b].zip
MACS Basic Rifle Marksmanship (USA) [b].zip
Mega Man X (World) (Rev 1) (Mega Man X Legacy Collection).zip
Mega Man X2 (World) (Mega Man X Legacy Collection).zip
Mega Man X3 (World) (Mega Man X Legacy Collection).zip
NTF 2.5 Test Cartridge (USA) (Rev A).zip
Romancing Sa-Ga 3 (Japan) (Taikenban Sample ROM).zip
Seiken Densetsu 3 (Japan) (Taikenban Sample ROM).zip
Super Turrican 2 Special Edition (USA) (Strictly Limited Games).zip
Super Turrican Collection (USA) (Strictly Limited Games) (Alt).zip
```

These are present in the local set but absent from this DAT version by SHA1 - a promo,
compilation re-release, sample ROM, test cartridge, bad dump or BS-X image this DAT does
not list. They are not evidence of a corrupted set, but they cannot be checked by name
against this DAT either.

## DAT entries with no local ZIP (122)

By marker tag: Aftermarket 65, other 34, Proto 11, Demo 9, Sample 3.

65 are aftermarket/homebrew, 34 are commercial compilation re-releases
(`(Switch)`, `(Evercade)`, `(Capcom Town)`, `(Mega Man X Legacy Collection)`, the
Kirby/Mario/Toy Story/Marvel collections, 2025 SNESDEV entries) and 23 are
prototypes/demos/samples the set does not hold. The two directions agree with a set
snapshot older than the 2026.11.14 DAT: the DAT has 2025 entries the set lacks, and the
set holds images this DAT does not list. Neither direction is a renaming defect.

```
Aero the Acro-Bat 2 (Japan) (Switch)
Aero the Acro-Bat 2 (USA) (Switch)
Alien Cat 2 (World) (Evercade) (Aftermarket) (Unl)
Alien Cat 2 (World) (v1.1) (Evercade) (Aftermarket) (Unl)
Angelsong (World) (v1.1) (Aftermarket) (Unl)
Angelsong (World) (v1.2) (SNESDEV 2025) (Aftermarket) (Unl)
Angelsong (World) (v1.4) (Aftermarket) (Unl)
Breath of Fire (USA) (Capcom Town)
Bubsy II (World) (The Purrfect Collection)
Bubsy in - Claws Encounters of the Furred Kind (World) (The Purrfect Collection)
Carrot Man and The Great Garden Getaway (World) (Proto) (SNESDEV 2025) (NTSC) (Aftermarket) (Unl)
Carrot Man and The Great Garden Getaway (World) (Proto) (SNESDEV 2025) (PAL) (Aftermarket) (Unl)
Chips Challenge (World) (Itch.io) (Aftermarket) (Unl)
Contra (World) (En) (REV-D) (NES Conversion) (Aftermarket) (Unl)
Contra (World) (Ja) (REV-B) (NES Conversion) (Aftermarket) (Unl)
Contra (World) (Ja) (REV-C) (NES Conversion) (Aftermarket) (Unl)
Contra (World) (Ja) (REV-D) (NES Conversion) (Aftermarket) (Unl)
Contra Force (World) (Proto 1) (NES Conversion) (Aftermarket) (Unl)
Contra Force (World) (Proto 2) (NES Conversion) (Aftermarket) (Unl)
Dangerous Dave (USA) (v0.1) (Aftermarket) (Unl)
Desolate (World) (v1.1) (SNESDEV 2025) (Aftermarket) (Unl)
Dottie Flowers (Japan) (v1.1) (Aftermarket) (Unl)
Dream - Land of Giants (Europe) (Proto)
DuckTales (World) (REV-G) (NES Conversion) (Aftermarket) (Unl)
DuckTales (World) (REV-H) (NES Conversion) (Aftermarket) (Unl)
Find Luigi (World) (Aftermarket) (Unl)
Goomba BreakOut (World) (v1.3) (Aftermarket) (Unl)
Goomba BreakOut (World) (v1.4) (Aftermarket) (Unl)
Hori GameCube Controller Test (Japan) (En)
Hoshi no Kirby 3 (Japan) (Hoshi no Kirby - 20 Shuunen Special Collection)
Hoshi no Kirby Super Deluxe (Japan) (Rev 2) (Hoshi no Kirby - 20 Shuunen Special Collection)
J.R.R. Tolkien's The Lord of the Rings - Volume One (Germany) (Sample)
Jurl (World) (Proto) (Aftermarket) (Unl)
Justice Ninja Casey (World) (Ratalaika Games)
K-fet Invaders (World) (Aftermarket) (Unl)
Kirby Super Star (USA) (Kirby's Dream Collection - Special Edition)
Kirby's Dream Land 3 (USA) (Kirby's Dream Collection - Special Edition)
Legend of Zelda, The (World) (REV-H) (Digital) (NES Conversion) (Aftermarket) (Pirate)
Legend of Zelda, The (World) (REV-I) (Digital) (NES Conversion) (Aftermarket) (Pirate)
Little Medusa (USA) (Aftermarket) (Unl)
Magic Sword (USA) (Capcom Town)
Mai Nurse (World) (v1.02) (Aftermarket) (Unl)
Mega Man (World) (REV-B) (NES Conversion) (Aftermarket) (Unl)
Mega Man (World) (REV-D) (NES Conversion) (Aftermarket) (Unl)
Mega Man (World) (REV-E) (NES Conversion) (Aftermarket) (Unl)
Mega Man II (World) (REV-A) (NES Conversion) (Aftermarket) (Unl)
Mega Man II (World) (REV-E) (NES Conversion) (Aftermarket) (Unl)
Mega Man III (World) (REV-B) (NES Conversion) (Aftermarket) (Unl)
Mega Man III (World) (REV-C) (NES Conversion) (Aftermarket) (Unl)
Mega Man IV (World) (REV-C) (NES Conversion) (Aftermarket) (Unl)
Mega Man IV (World) (REV-G) (NES Conversion) (Aftermarket) (Unl)
Mega Man V (World) (REV-C) (NES Conversion) (Aftermarket) (Unl)
Mega Man V (World) (REV-E) (NES Conversion) (Aftermarket) (Unl)
Mega Man VI (World) (REV-B) (NES Conversion) (Aftermarket) (Unl)
Mega Man X (USA) (Mega Man X Collection)
Mega Man X2 (USA) (Mega Man X Collection)
Metroid (World) (REV-F) (NES Conversion) (Aftermarket) (Unl)
Metroid (World) (REV-G) (NES Conversion) (Aftermarket) (Unl)
Mike Tyson's Punch-Out!! (World) (2024) (REV-B) (NES Conversion) (Aftermarket) (Unl)
Mike Tyson's Punch-Out!! (World) (2025) (REV-B) (NES Conversion) (Aftermarket) (Unl)
Mike Tyson's Punch-Out!! (World) (2024) (REV-C) (NES Conversion) (Aftermarket) (Unl)
Mr. Bloopy Saves the World (USA) (Proto 1) (Levels 000)
NHL 96 (Europe) (Sample)
Nightmare Busters (Europe) (Proto 1) (1994-06-21)
Ninja Gaiden Trilogy (World) (REV-A) (NES Conversion) (Aftermarket) (Unl)
Ninja Gaiden Trilogy (World) (REV-C) (NES Conversion) (Aftermarket) (Unl)
Pinkie (USA) (Aftermarket) (Unl)
Rendering Ranger R2 (World) (Limited Run Games)
Return of Double Dragon (World) (v1.1) (Evercade)
Ring Dash (World) (Aftermarket) (Unl)
Ring Dash (World) (Demo 1) (Aftermarket) (Unl)
Ring Dash (World) (Demo 2) (Aftermarket) (Unl)
Ring Dash (World) (Demo 3) (Aftermarket) (Unl)
Ring Dash (World) (Demo 4) (Aftermarket) (Unl)
Ring Dash (World) (Demo 5) (Aftermarket) (Unl)
Ring Dash (World) (Demo 6) (Aftermarket) (Unl)
Ring Dash (World) (Demo 7) (Aftermarket) (Unl)
Ring Dash (World) (v1.1) (Aftermarket) (Unl)
SNES Christmas Game (World) (Aftermarket) (Unl)
Soccer Kid (World) (En,Fr,De,Es,It) (GOG)
Space Rescue Squad (World) (Demo 1) (SNESDEV 2025) (Aftermarket) (Unl)
Space Rescue Squad (World) (Demo 2) (Aftermarket) (Unl)
Spider-Man - Venom - Maximum Carnage (World) (Marvel MaXimum Collection)
Spider-Man - X-Men - Arcade's Revenge (World) (Marvel MaXimum Collection)
Star Trek - Starfleet Academy - Starship Bridge Simulator (Germany) (Sample)
Supaplex (World) (v0.1) (Aftermarket) (Unl)
Supaplex (World) (v0.2) (Aftermarket) (Unl)
Supaplex (World) (v0.3) (Aftermarket) (Unl)
Supaplex (World) (v0.4) (Aftermarket) (Unl)
Super Block'em Sock'em (World) (Aftermarket) (Unl)
Super Bug Hunters (World) (SNESDEV 2025) (Aftermarket) (Unl)
Super Bug Hunters (World) (v1.1) (Aftermarket) (Unl)
Super C (World) (REV-A) (NES Conversion) (Aftermarket) (Unl)
Super C (World) (REV-B) (NES Conversion) (Aftermarket) (Unl)
Super Excidium Event (USA) (Aftermarket) (Unl)
Super Ghouls 'N Ghosts (USA) (Capcom Town)
Super Mario All-Stars (Europe) (Super Mario All-Stars - 25th Anniversary)
Super Mario All-Stars (USA) (Super Mario All-Stars - 25th Anniversary)
Super Mario All-Stars (USA, Europe) (Wii U)
Super Mario Bros. (World) (REV-A) (NES Conversion) (Aftermarket) (Unl)
Super Mario Bros. (World) (REV-C) (NES Conversion) (Aftermarket) (Unl)
Super Mario Bros. Maker (World) (Proto 1) (NES Conversion) (Aftermarket) (Unl)
Super Mario Bros. Maker (World) (Proto 2) (NES Conversion) (Aftermarket) (Unl)
Super Mario Collection (Japan) (Rev 1) (Super Mario Collection - 25th Anniversary)
Sydney Hunter and the Caverns of Death (World) (v1.1) (Evercade) (Aftermarket) (Unl)
Targa (World) (Proto) (Limited Run Games)
Teenage Mutant Ninja Turtles (World) (REV-A) (NES Conversion) (Aftermarket) (Unl)
Top Racer Crossroads (World) (QUByte Classics)
Top Racer Crossroads (World) (v1.1) (QUByte Classics)
Toy Story (Europe) (En,Fr,De) (Toy Story Retro Roundup!)
Toy Story (Japan) (Toy Story Retro Roundup!)
Toy Story (USA) (En,Fr,De) (Toy Story Retro Roundup!) (Definitive Edition)
Toy Story (USA) (Toy Story Retro Roundup!)
Unarmed (World) (SNESDEV 2025) (Aftermarket) (Unl)
Venom - Spider-Man - Separation Anxiety (World) (Marvel MaXimum Collection)
Wanderknecht, Der - Jesus ist mein Leben (World) (v1.1) (Aftermarket) (Unl)
Xeno Crisis (World) (En,Ja,Fr,De,Es,It,Nl,Pt) (Bitmap Bureau) (Aftermarket) (Unl)_rp2040
Yamaneko Bubsy no Daibouken (World) (The Purrfect Collection)
Zelda II - The Adventure of Link (World) (REV-G) (NES Conversion) (Aftermarket) (Unl)
Zelda II - The Adventure of Link (World) (REV-H) (NES Conversion) (Aftermarket) (Unl)
Zero the Kamikaze Squirrel (Japan) (Switch)
Zero the Kamikaze Squirrel (USA) (Switch)
```

## Consequence

Every ledger row with a SHA-256 is backed by the archive it names, so the ledger was
built from this set and no row is stale on identity. The filenames are not the current
DAT names for 240 archives (5.2% of the set); 46 of those carry the wrong region tag and
31 of those are measured. The campaign's region partition is not moved today because
none of the 31 is below 100, but the mislabels are real and the titles are what the
partition reads.
The corrections are **not** applied here - the ledger is untouched, per the brief.

## Alignment applied (2026-12-09)

`compatibility/snes-rename-manifest.json` records all 240 pairs and the SHA-256 of
the archive member each applies to (the rollback record). `apply_renames.py` applied
it with a hash check and a collision check, and is idempotent (a second run reports
240 `already`, 0 `apply`, 0 `refuse`).

* **33 renamed.** These had a free DAT name. The ledger's 33 rows under the old
  titles moved to the DAT names; 3 of them were region disagreements (Fork Parker's
  Crunch Out, Moto-X, Super Thor Quest), all `World -> USA`.
* **207 retired, not renamed.** Each target name already existed as an `exact`
  archive holding the same ROM member (only the ZIP container bytes differed), so a
  rename would have overwritten it. The stale duplicates moved to a quarantine
  directory, not deleted. Their 115 ledger rows were merged into the already-present
  DAT-named row with the same SHA-256; 28 of those were region disagreements, and the
  surviving DAT-named rows carry the correct tag.
* **11 hashes added.** The enhancement-chip rows now carry the member SHA-256 of
  their `exact` archive, so the ledger has no hashless rows.

Post-change DAT scan (4,435 archives, 0 unreadable): **exact 3,624, renamed 0,
not_in_dat 811, DAT entries with no local archive 122**. The 240 are fully accounted
for: 33 became exact and 207 were duplicates that shared content with an existing
exact archive, so 3,591 + 33 = 3,624, and 3,624 + 207 = 3,831 is the archive count
before the duplicates were retired, not a count of distinct exact names.

Ledger: 4,432 -> 4,317 rows (115 duplicate rows merged), 4,221 distinct SHA-256
unchanged, 0 duplicate titles, 0 hashless rows, 0 rows whose title is not the matched
archive's name, 0 region disagreements. Below-100 unique contents stay 409 and the
at-100 unique count stays 3,766; `regions.py --report` is byte-identical because
every corrected or merged row scores 100.0. `regions.RELEASE_REGIONS` gained
`Peru` (present in the DAT), `Scandinavia` and `Latin America` (No-Intro tags the
ledger used), with `Scandinavia` also added to the PAL title fallback.

## SNES overscan crop correction: the RGBA crop was one row off in NTSC and nine off in PAL (2026-12-10)

`diff-frame.py`'s `--y0` is the ares row where the compared window starts. For a full 240-row RGBA
frame `run.py` passed `--y0 1` (NTSC) and `--y0 29` (PAL) - the progressive offsets, which belong
to the 224-line canonical window. A 240-row frame needs its own offset, so every overscan row was
compared one row off in NTSC and nine rows off in PAL, which depressed every one of their scores.

### How it was found

Pagemaster and Rampart were measured at every valid `--y0`. The ledger's low score reproduced only
at the offset the runner had used; at the correct offset Rampart (USA) is 100.000% and the score no
longer depends on the crop. ares starts its 240-line field 9 rows above its 224-line picture, so a
full 240-row comparison starts at ares row 0 (NTSC) and row 20 (PAL): the progressive 9 / 29 minus
9, not the progressive offset itself. `frame_crop.py` now holds that table, so the size -> crop
dispatch is testable without a ROM, and `diff-frame.py` rejects a crop that runs off the dump
instead of raising `IndexError`.

### Re-measurement

105 unique contents / 107 rows (89 unique contents at 120 frames, 16 at 400) were re-scored at each
row's own frame count. The old offset reproduces all 107 ledger values, so the crop was the only
difference. 81 rows recover to 100.000, including Pagemaster, The (USA) 65.542, Rampart (USA)
39.777 and Tetris & Dr. Mario (USA) 52.656. 26 rows / 25 unique contents stay below 100.

| metric | before | after |
| --- | ---: | ---: |
| below-100 unique contents, scored | 409 | 329 |
| below-100 rows, scored | 416 | 335 |
| below-100 unique contents, counting the five `uniform: excluded` blanks | 414 | 334 |
| below-100 rows, counting those five | 421 | 340 |

### What remains below 100

The 334 unique contents split by the last-frame geometry the crop chose: progressive 302,
interlaced 4, hires 2, unclassified 1 (Doom, whose geometry scan failed), and 25 genuine overscan.
The overscan defect accounts for 80 of the 414; the remaining 334 are rendering differences or
frames the metric cannot score.

### The one row that moved down

Adventures of the Rocketeer, The (Japan) is 0.008 lower: 5.678 -> 5.670. It is hires+overscan, and
the change is not alignment-limited. A sweep of every valid `y0` gives 5.670 (0), 5.678 (1) and
5.682 (2) - all about 5.67 - with mean |d| around 287, so the row differs in the picture, not in
the crop.

### Reproduce

    python3 tools/snes-accuracy/test_frame_crop.py
    python3 tools/snes-oracle/test_diff_frame.py

The rescores used `run.py` at each row's own frame count; the offset table is in
`tools/snes-accuracy/frame_crop.py`.

## SNES: the 302 progressive below-100 contents classified at 400 frames - 73 are real unko rendering failures (2026-12-10)

The overscan crop correction left the committed ledger at 335 rows / 329 unique contents below 100, plus five
`uniform: excluded` rows that are unscored. Joining the 2026-12-10 geometry scan (414 unique contents, each at
its own row's frame count) to the current below-100 set gives 334 unique contents: progressive 302, interlaced
4, hires 2, unclassified 1 (Doom), and 25 genuine overscan. This pass classifies the 302 progressive contents
by **behaviour**, not by score. The committed ledger was not edited.

### Method

Every content was measured at 400 frames with `--frame-rule first-both-rendered`, no scripted input, unko and
ares on the same frame index, and `ARES_REGION` pinned by the runner. The classifier selects the first frame
at which neither side is uniform over the 256x224 canonical window and records the native-index agreement
there. It never scores a one-side-blank pair, which is why a row where one engine draws nothing comes back as
a named class instead of 0.000%.

8 shards, round-robin by SHA-256, one `run.py` process per shard. Each shard had a private
`XDG_RUNTIME_DIR` and scratch directory; the run took 20 min 45 s wall time. Every cargo
command in this worktree went through `tools/memrun.sh`; the measurement itself is Python plus the existing
release example.

**Capture caveat (corrected 2026-12-11).** The classification ran while the ares capture was suspected of
being nondeterministic. It is not. Both observations that looked like flapping are reproducible from two
inputs and one reading error, and the harness defects that could truncate a stream are now fixed - see
"Correction: the ares capture is deterministic" below. Every `ares-never-rendered`, `no-content` and
`error` row was re-measured serially on an idle machine, and that recheck reproduces the negative classes.
`both-rendered` and `ours-never-rendered` are unaffected either way: both require ares to have produced a
non-uniform frame.

### Distribution

| class | contents | % of 302 |
| --- | ---: | ---: |
| both-rendered | 202 | 66.9 |
| ours-never-rendered | 77 | 25.5 |
| ares-never-rendered | 7 | 2.3 |
| hires-unsupported | 1 | 0.3 |
| error | 15 | 5.0 |
| total | 302 | 100.0 |

"Renders" means non-uniform over exactly the 256x224 window `diff-frame.py` compares, for at least one of the
400 frames. `both-rendered` selects the first frame at which both sides render; the other classes are named
findings, not scores.

The index stream masks each pixel to 0x1FF, matching ares. That mask is lossy: a blue-dominant colour whose low nine bits are zero records as 0, the same as black. A per-frame RGBA check (PRESENT_HASH, one lossless hash per frame) separates the two. Of the 77 rows the index rule calls ours-never-rendered, 73 are all-black on every frame, 0 are a non-black solid, and 4 render a non-uniform RGBA that the mask hides. The last group is a metric artefact, not an emulator failure, and is listed separately below. The check reads every frame of `frame.raw.idxseq`, not the final `frame.raw`, so a title that fades to black on its last frame is still classified from its content frames; the 73 are black on all 400. On the ares side the seven rows are blank *within the 400-frame budget*; the section below records what a longer window showed.


### The real rendering backlog: score at the first co-rendered frame

| band at first co-rendered frame | contents |
| --- | ---: |
| 100.000 | 80 |
| 99-100 | 26 |
| 90-99 | 33 |
| below 90 | 63 |
| unscored | 0 |
| total | 202 |

A 100.000 here is not a fixed bug: at the first frame both engines draw, they agree exactly. Those rows are
below 100 in the ledger because the old metric looked at one fixed frame (or a stale build), not because the
picture differs. The rows below 99 are the ones a re-measure would still report as differences.

### `ours-never-rendered` - unko draws nothing while ares does

These are candidate emulator bugs: ares produces a non-uniform picture and unko never does in the index stream.
The RGBA column is the lossless check described above; the genuine bug list is the `all-black` rows, and a
`rendered` row is a metric artefact to be re-scored once the harness stores a lossless index. Titles and the
evidence (ares-rendered frames / unko-rendered frames out of 400):

| title | ares frames | unko frames | ledger score | RGBA check |
| --- | ---: | ---: | ---: | --- |
| Akagawa Jirou - Majo-tachi no Nemuri (Japan) | 308 | 0 | 97.517 | all-black |
| Akagawa Jirou - Majo-tachi no Nemuri (Japan) (Rev 1) | 308 | 0 | 97.517 | all-black |
| Batman - Revenge of the Joker (USA) (Proto) | 271 | 0 | 92.392 | all-black |
| Doom (Japan) (En) | 309 | 0 | 89.816 | rendered |
| DSP1 Tech Demo (World) (Tech Demo) | 390 | 0 | 50.420 | rendered |
| Earth Defense Force (Europe) | 218 | 0 | 4.051 | all-black |
| Earth Defense Force (USA) (Beta) | 218 | 0 | 6.046 | all-black |
| Earthworm Jim 2 (Europe) (Beta 1) | 350 | 0 | 86.147 | all-black |
| Earthworm Jim 2 (USA) (Beta) | 340 | 0 | 93.944 | all-black |
| Jet Pilot Rising (World) (De) (v1.1) (Aftermarket) (Unl) | 330 | 0 | 99.541 | all-black |
| Jungle Book, The (Japan) (En) | 350 | 0 | 92.034 | all-black |
| Jungle Book, The (USA) | 349 | 0 | 90.309 | all-black |
| Jungle Book, The (USA) (Beta) | 349 | 0 | 90.309 | all-black |
| Jungle Book, The (World) (Disney Classic Games) | 354 | 0 | 97.634 | all-black |
| Lion King, The (USA) (Beta 3) | 293 | 0 | 81.281 | all-black |
| Michael Andretti's Indy Car Challenge (Japan) | 284 | 0 | 0.000 | all-black |
| Mighty Max (USA) (Auto Demo) | 324 | 0 | 5.397 | all-black |
| Mortal Kombat II (USA) (Beta) | 298 | 0 | 91.473 | all-black |
| Mutant Chronicles - Doom Troopers (USA) (Beta 1) | 365 | 0 | 0.359 | all-black |
| Mutant Chronicles - Doom Troopers (USA) (Beta 2) | 365 | 0 | 0.359 | all-black |
| NHL '97 (USA) (Beta) | 287 | 0 | 0.000 | all-black |
| NHL 95 (Europe) | 306 | 0 | 0.000 | all-black |
| NHL 95 (USA) | 289 | 0 | 1.357 | all-black |
| NHL 96 (Europe) | 305 | 0 | 0.000 | all-black |
| NHL 96 (USA) | 287 | 0 | 1.376 | all-black |
| NHL 97 (Europe) | 305 | 0 | 0.000 | all-black |
| NHL 97 (Europe) (Rev 1) | 305 | 0 | 0.000 | all-black |
| NHL 97 (USA) | 287 | 0 | 1.376 | all-black |
| NHL 97 (USA) (Rev 1) | 287 | 0 | 1.376 | all-black |
| Nosferatu (Japan) | 269 | 0 | 99.503 | all-black |
| Operation Thunderbolt (USA) (Beta) | 329 | 0 | 0.000 | all-black |
| Pinocchio (Europe) (Beta 1) | 397 | 0 | 97.430 | all-black |
| Pinocchio (Europe) (Beta 2) | 397 | 0 | 97.430 | all-black |
| Planet's Champ TG 3000, The (Japan) | 235 | 0 | 80.544 | all-black |
| PowerFest 94 (USA) (Competition Cart, 10k points) | 301 | 0 | 71.402 | all-black |
| PowerFest 94 (USA) (Competition Cart, 1m points) | 301 | 0 | 71.402 | all-black |
| Pro Action Replay MK2 (Europe) (Unl) [b] | 385 | 0 | 0.000 | all-black |
| Pro Action Replay MK2 (Europe) (v1.1) (Unl) [b] | 385 | 0 | 0.000 | all-black |
| Secret of Mana (Europe) | 379 | 0 | 99.580 | all-black |
| Secret of Mana (Europe) (Rev 1) | 379 | 0 | 99.580 | all-black |
| Secret of Mana (France) | 379 | 0 | 99.580 | all-black |
| Secret of Mana (France) (Rev 1) | 379 | 0 | 99.580 | all-black |
| Secret of Mana (Germany) | 379 | 0 | 99.580 | all-black |
| Secret of Mana (USA) | 375 | 0 | 99.135 | all-black |
| Secret of Mana (USA) (Virtual Console) | 375 | 0 | 99.135 | all-black |
| Secret of Mana (World) (De) (Collection of Mana) | 379 | 0 | 99.580 | all-black |
| Secret of Mana (World) (Fr) (Rev 1) (Collection of Mana) | 379 | 0 | 99.580 | all-black |
| Seiken Densetsu 2 (Japan) | 374 | 0 | 99.158 | all-black |
| Seiken Densetsu 2 (Japan) (Rev 1) (Seiken Densetsu Collection) | 374 | 0 | 99.158 | all-black |
| Seiken Densetsu 2 (Japan) (Rev 1) (Virtual Console) | 374 | 0 | 99.158 | all-black |
| Spider-Man (USA) | 283 | 0 | 68.438 | all-black |
| Street Racer (USA) (Beta 1) | 359 | 0 | 98.200 | all-black |
| Stunt Race FX (USA) (Rev 1) | 271 | 0 | 0.673 | all-black |
| Super E.D.F. (Japan) (En) | 218 | 0 | 6.046 | all-black |
| Super E.D.F. (Japan) (En) (Switch Online) | 218 | 0 | 6.046 | all-black |
| Super Mario - Yoshi Island (Japan) | 306 | 0 | 99.475 | all-black |
| Super Mario - Yoshi Island (Japan) (Beta) | 306 | 0 | 99.475 | all-black |
| Super Mario - Yoshi Island (Japan) (Rev 1) | 306 | 0 | 99.475 | all-black |
| Super Mario - Yoshi Island (Japan) (Rev 1) (Sample) | 306 | 0 | 99.475 | all-black |
| Super Mario - Yoshi Island (Japan) (Rev 2) | 306 | 0 | 99.475 | all-black |
| Super Mario - Yoshi Island (Japan) (Rev 2) (Sample) | 306 | 0 | 99.475 | all-black |
| Super Mario World 2 - Yoshi's Island (Europe) (En,Fr,De) (Rev 1) | 329 | 0 | 99.475 | all-black |
| Super Mario World 2 - Yoshi's Island (Europe) (En,Fr,De) (Rev 2) | 329 | 0 | 99.475 | all-black |
| Super Mario World 2 - Yoshi's Island (USA) | 306 | 0 | 50.164 | all-black |
| Super Mario World 2 - Yoshi's Island (USA) (Rev 1) | 306 | 0 | 50.164 | all-black |
| Sylvester and Tweety (USA) (Proto 1) | 363 | 0 | 7.143 | all-black |
| Sylvester and Tweety (USA) (Proto 2) | 378 | 0 | 7.143 | all-black |
| Tarzan (USA) (Pirate) | 349 | 0 | 90.309 | all-black |
| Theme Park (Europe) (En,Fr,De) (Beta) | 285 | 0 | 0.691 | all-black |
| Top Gear 3000 (Europe) | 343 | 0 | 90.154 | all-black |
| Ultima - The False Prophet (USA) (Beta) | 316 | 0 | 98.246 | all-black |
| Ultima VI - Itsuwari no Yogensha (Japan) | 299 | 0 | 98.246 | all-black |
| Where in Time Is Carmen Sandiego (USA) (En,Fr,De,Es,It) (Beta) | 381 | 0 | 99.789 | all-black |
| Wild Trax (Japan) (En) (Rev 1) | 272 | 0 | 99.091 | all-black |
| Wolfenstein 3D (USA) (Beta 1) | 300 | 0 | 20.424 | all-black |
| Young Merlin (Europe) | 295 | 0 | 69.252 | rendered |
| Young Merlin (Europe) (Beta) | 295 | 0 | 69.256 | rendered |

Index-uniform but RGBA-rendering (metric artefacts, not bugs): DSP1 Tech Demo (World) (Tech Demo), Doom (Japan) (En), Young Merlin (Europe), Young Merlin (Europe) (Beta)

Representative evidence from an independent unko-only re-run, which also shows unko is producing 400 frames of
256x224 (so this is not an unsupported-geometry artefact):

NHL 95 (USA)
  unko 400 frames: geometries={'256x224f0': 400} reductions={'256x224 progressive (no reduction)': 400}
  canonical window: non-uniform frames=0 uniform=400
  final RGBA frame: 57344 px, distinct colours=1, non-black=0
  snes-info rc=0 region=NTSC ledger=1.357
PowerFest 94 (USA) (Competition Cart, 10k points)
  unko 400 frames: geometries={'256x224f0': 400} reductions={'256x224 progressive (no reduction)': 400}
  canonical window: non-uniform frames=0 uniform=400
  final RGBA frame: 57344 px, distinct colours=1, non-black=0
  snes-info rc=0 region=NTSC ledger=71.402
Jungle Book, The (USA)
  unko 400 frames: geometries={'256x224f0': 400} reductions={'256x224 progressive (no reduction)': 400}
  canonical window: non-uniform frames=0 uniform=400
  final RGBA frame: 57344 px, distinct colours=1, non-black=0
  snes-info rc=0 region=NTSC ledger=90.309
Earth Defense Force (Europe)
  unko 400 frames: geometries={'256x224f0': 400} reductions={'256x224 progressive (no reduction)': 400}
  canonical window: non-uniform frames=0 uniform=400
  final RGBA frame: 57344 px, distinct colours=1, non-black=0
  snes-info rc=0 region=PAL ledger=4.051
Akagawa Jirou - Majo-tachi no Nemuri (Japan)
  unko 400 frames: geometries={'256x224f0': 400} reductions={'256x224 progressive (no reduction)': 400}
  canonical window: non-uniform frames=0 uniform=400
  final RGBA frame: 57344 px, distinct colours=1, non-black=0
  snes-info rc=0 region=NTSC ledger=97.517

### `ares-never-rendered` - blank within the 400-frame budget, five genuine ares gaps

Ares drew nothing in the batch or the serial recheck while unko drew, so these are not unko failures. They are
not all oracle gaps either. Re-captured at 1200 and 3000 NTSC frames with the fixed harness (`b90c59be`):

| title | 400 | 1200 | 3000 | verdict |
| --- | --- | --- | --- | --- |
| Ardy Lightfoot (Japan) | blank | 545 content frames, first at 605 | - | frame-budget artefact; ares renders |
| Wondrous Magic (Japan) | blank | 685 content frames, first at 515 | - | frame-budget artefact; ares renders |
| Bug's Life, A (USA) (Pirate) | blank | blank | 1 video hash | ares renders nothing |
| Dennis the Menace (USA) (Beta) | blank | blank | 1 video hash | ares renders nothing |
| Killer Instinct (USA) (Beta) | blank | blank | 1 video hash | ares renders nothing |
| Rockfall (World) (Unl) | blank | blank | 1 video hash | ares renders nothing |
| Zool (USA) (Beta) | blank | blank | 1 video hash | ares renders nothing |

At 3000 frames (50 s emulated) the last five produce one video hash and one geometry hash over the whole run,
so ares never leaves its initial screen. Two of the seven were our capture window. The full list, for the
record:

- Ardy Lightfoot (Japan)
- Bug's Life, A (USA) (Pirate)
- Dennis the Menace (USA) (Beta)
- Killer Instinct (USA) (Beta)
- Rockfall (World) (Unl)
- Wondrous Magic (Japan)
- Zool (USA) (Beta)

### Other classes

**hires-unsupported** (1):

- Porky Pig's Haunted Holiday (USA) (Beta 2) (Subgames)

**error** (15): the runner refuses a pair whose frame counts differ. In 10 contents unko stops before 400 frames (304-398); in 5 ares emits more than the requested 400 (413/415).

- Madden NFL '94 (Europe): frame count differs: ours 393, ares 400
- Mr. Bloopy - Saves the World (USA) (Demo) (1994-06-21) (Levels 000): frame count differs: ours 383, ares 400
- Mr. Bloopy Saves the World (USA) (Proto 1) (Levels-B): frame count differs: ours 393, ares 400
- Nova the Squirrel 2 (World) (2023-09-23) (Demo) (Aftermarket) (Unl): frame count differs: ours 398, ares 400
- Sure Instinct (World) (v1.0) (NTSC) (Aftermarket) (Unl): frame count differs: ours 362, ares 400
- Sure Instinct (World) (v1.0) (PAL) (Aftermarket) (Unl): frame count differs: ours 304, ares 400
- Sure Instinct (World) (v1.0.1) (NTSC) (Aftermarket) (Unl): frame count differs: ours 362, ares 400
- Sure Instinct (World) (v1.0.1) (PAL) (Aftermarket) (Unl): frame count differs: ours 304, ares 400
- Sure Instinct (World) (v1.0.2) (NTSC) (Aftermarket) (Unl): frame count differs: ours 362, ares 400
- Sure Instinct (World) (v1.0.2) (PAL) (Aftermarket) (Unl): frame count differs: ours 304, ares 400
- Tecmo Super NBA Basketball (Australia): frame count differs: ours 400, ares 413
- Tecmo Super NBA Basketball (Europe): frame count differs: ours 400, ares 413
- Tecmo Super NBA Basketball (Japan) (En): frame count differs: ours 400, ares 415
- Tecmo Super NBA Basketball (Japan) (En) (Rev 1): frame count differs: ours 400, ares 415
- Tecmo Super NBA Basketball (USA) (Beta) (SNS-XM): frame count differs: ours 400, ares 415

### Geometry

The 2026-12-10 scan and this 400-frame pass disagree about the last shape for 6 content(s):

| title | scan last | 400-frame unko last | 400-frame histogram | class |
| --- | --- | --- | --- | --- |
| Donkey Kong Country (Europe) (En,Fr,De) | 256x224f0 | 512x224f1 | {'256x224f0': 339, '512x224f1': 61} | both-rendered |
| Doom (Japan) (En) | 256x224f0 | 256x480f14 | {'256x224f0': 198, '256x240f4': 176, '256x480f6': 13, '256x480f14': 13} | ours-never-rendered |
| Porky Pig's Haunted Holiday (USA) (Beta 1) | 256x224f0 | 512x224f1 | {'256x224f0': 143, '512x224f1': 257} | both-rendered |
| Porky Pig's Haunted Holiday (USA) (Beta 2) (Subgames) | 256x224f0 | 512x224f1 | {'256x224f0': 192, '512x224f1': 208} | hires-unsupported |
| Young Merlin (Europe) | 256x224f0 | 256x240f4 | {'256x224f0': 261, '256x240f4': 139} | ours-never-rendered |
| Young Merlin (Europe) (Beta) | 256x224f0 | 256x240f4 | {'256x224f0': 261, '256x240f4': 139} | ours-never-rendered |

Among both-rendered rows, the first co-rendered shape differs from the scan last shape for 1:
- Peace Keepers, The (USA): scan 256x224f0, selected 256x240

### Recommendation

Fix the 73 all-black ours-never-rendered contents before spending ~25 CPU-hours on a full 400-frame re-measure.

1. A re-measure cannot improve them. The comparable-frame rule refuses to score a one-side-blank pair, so these rows stay unscored however many frames are captured. They are bug reports, not low scores.
2. The re-measure's payoff is the both-rendered band, not the tail: 80 of 202 already agree exactly at the first co-rendered frame. Re-scoring those 80 contents costs roughly 40-53 CPU-minutes at the measured 30-40 s per content, not 25 CPU-hours; the other 122 are genuine picture differences and will not move with more frames.
3. The 7 ares-never rows split 2 / 5: Ardy Lightfoot and Wondrous Magic render from frames 605 and 515, so a 400-frame capture of them is honestly blank and only a longer window scores them; the other five produce one video hash over 3000 frames and are genuine ares gaps. 4 further ours-never rows are index-uniform but render in RGBA (the 0x1FF mask hides blue); those are a harness limitation, not emulator bugs.
4. The ares capture is deterministic once the harness is correct, so it is no longer a reason to defer the re-measure. The reason to defer is the 73: a re-measure cannot score a one-side-blank pair, so spending the pass before they are fixed would buy the 80 exact rows and nothing else.

Order: fix the never-rendered cluster (the NHL and Jungle Book families already show that one defect explains several titles), then re-measure. If the headline is needed sooner, re-score only the 80 exact-agreement contents; do not re-measure the whole ledger.

### Reproduce

```sh
# manifests are the 302 progressive rows, sharded round-robin by SHA-256
python3 work/split_shards.py 8
# each shard, with its own runtime dir
env TMPDIR=/var/tmp XDG_RUNTIME_DIR=$PWD/work/xdg-$i \
    UNKO_MANIFEST=$PWD/work/shards/manifest-0$i.jsonl \
    UNKO_ACC_LEDGER=$PWD/work/run400/ledger-$i.jsonl \
    UNKO_ACC_FRAME_RULE=first-both-rendered UNKO_ACC_FRAMES=400 \
    nice -n 19 python3 tools/snes-accuracy/run.py
```

The per-content records (content_class, selected_frame, co_rendered_frames, ours_rendered_frames,
ares_rendered_frames, video_pct and the ledger's current score) were written to a git-excluded work/ directory during the pass
and are not committed; the distribution and lists above are the record.

## Correction: the ares capture is deterministic (2026-12-11)

The classification above was written while the ares side was suspected of being nondeterministic. It is not.
Both observations that looked like flapping are reproducible from two inputs and one reading error, and the
harness had two genuine defects that could truncate or recycle a stream. Fixed in `b90c59be`.

### What was claimed

> the same ares invocation on Ardy Lightfoot produced a 308-frame content stream in one standalone run and an
> all-black 400-frame stream in the batch... because the capture itself is nondeterministic they are provisional

Both halves are wrong. 308 is Akagawa Jirou's content-frame count, not Ardy's; and the capture does not vary
for fixed inputs.

### Determinism, measured

Five runs per title, fresh output directory each run, `ARES_REGION=NTSC`, `ARES_DETERMINISTIC=1`, 120 frames.
Every hash below was identical across all five runs of its title:

| title | `frame.raw` sha256 | `frame.raw.idxseq` bytes | trace last video hash | non-uniform frames |
| --- | --- | ---: | --- | ---: |
| Ardy Lightfoot (Japan) | `3c00d1826c967a69` | 32,757,120 | `e90970c67938f965` | 0 |
| Super Mario World (USA) | `75125b607d291cfe` | 32,757,120 | `638e03c364fb708d` | 35 |
| Pocky & Rocky (USA) | `05c57ae68f209484` | 32,757,120 | `948e1991dbf0af5d` | 21 |

Also identical: five runs at 400 frames; 24 concurrent captures (12 Ardy + 12 Akagawa) with twelve CPU hogs,
24/24 byte-identical per title; `ARES_REGION` unset versus explicitly `NTSC`; and five direct `ares`
invocations without `ARES_DETERMINISTIC`. Only `audio.f32` varies, by one host audio buffer (8-64 bytes), because
its final flush depends on host audio callback timing - benign, and already handled by content alignment.

### What actually produced two different pictures

Same ROM, same 400 frames, same script, three inputs differ:

| input | `frame.raw` sha256 | content frames | first content frame |
| --- | --- | ---: | ---: |
| `ARES_REGION=NTSC` (or unset) | `3c00d1826c967a69` | 0 | - |
| `ARES_REGION=PAL` | `8e21e9615d946adc` | 391 | 9 |

The PAL picture is the game's own "THIS GAME PACK IS NOT DESIGNED FOR YOUR SUPER FAMICOM OR SUPER NES"
screen. Ardy is blank through frame 604 at NTSC and renders from 605, so a 400-frame capture of it is honestly
blank; a 1200-frame one is not. Region is a caller input the script deliberately refuses to infer.

And the reading error: `frame.raw` is the **last** frame, while `frame.raw.idxseq` holds all of them. Akagawa
Jirou at 400 frames has 308 content frames (first at 78, last at 385) and a black final frame, so `frame.raw`
alone reports black for a run that rendered 308 frames. That duality is deterministic too.

### The two real defects

The completion test treated "sizes stopped changing for 4 x 50 ms" as done. The script streams
`frame.raw.idxseq` two bytes at a time, so a descheduled writer is stable **and short**, and a truncated capture
passed the same test. The same test also accepted an `idxseq` left by the previous title, because `run.py`
reuses one ares directory per shard.

`ares-capture.sh` now waits for the exact size of a complete index stream, deletes every artefact it owns,
validates the directory with `ares_capture.py` (trace header and line count, `frame.raw` a whole number of RGBA
pixels, `.idx` one frame, `.idxseq` exactly `frames`), and exits 1 with the reason instead of scoring a short
capture. Five of six script tests fail against the previous script and pass against this one.

### What this changes in the classification above

- `ours-never-rendered` (77 rows, 73 all-black): unaffected. The check reads every frame of `idxseq`, and the
  ares side had to produce a non-uniform frame for the row to be compared at all.
- `ares-never-rendered` (7 rows): 2 are frame-budget artefacts, 5 are genuine ares gaps. The section above now
  carries the per-title table; "within the 400-frame budget" is the precise claim the other rows can make.
- `error` (15 rows): unchanged, still a separate bounded investigation.

### Still open

- The frame budget is part of every verdict: at 400 frames two titles look blank. "Never rendered" means
  "never rendered within the budget".
- `ares` rewrites the shared `~/.local/share/ares/settings.bml` on exit, so concurrent captures race on it.
  Nothing here was affected (region and entropy are forced by environment), but a future option read only from
  settings would be exposed; `--settings-file` gives a capture a private copy.
- The five remaining ares-side gaps need an ares explanation (board or ROM misload), not more frames.

### Reproduce

    python3 -m unittest discover -s tools/snes-oracle -p 'test_*.py'
    bash -n tools/snes-oracle/ares-capture.sh

## SNES 73 single-colour contents: the DMA interleave named and fixed (2026-12-11)

The behaviour classification (`b0b2e5ab`) found 73 contents where unko rendered a
single colour on all 400 frames while ares rendered for hundreds. The families
clustered: Secret of Mana (13), Yoshi's Island (9), NHL 95/96/97 (8), Jungle Book
(4), Earth Defense Force (4), then pairs and singletons.

The state dump is the same in each family: unko's framebuffer is one RGBA value
on every frame (`probe.py` on the index streams), `BRIGHT_LOG` shows forced blank
clearing and brightness reaching 15, but `PRESENT_STATE` shows the VRAM and CGRAM
hashes **constant for all 400 frames** - the title never uploads any graphics.
The interesting question is therefore always "what stopped the upload", and the
S-CPU trace answers it per family.

### Jungle Book: a general-purpose DMA interleaved with S-CPU writes

`Jungle Book (USA)`: S-CPU trace vs ares (`ARES_PC_TRACE`, `PC_TRACE`, aligned
after ares' two power-on entries) is identical for **195,672 instructions**, then
both execute `$80:BC41` (`RTS`) and return to different addresses: ares to
`$80:E1E3`, unko to `$80:0001` (a zeroed stack). `BRIGHT_LOG` never leaves
brightness 0, so the game never got as far as its first frame.

The boot routine at `$80:BBE0` clears work RAM with two `$2180` DMAs and a
`WRAMPORT_LOG` dump of every WRAM-port write showed the mechanism:

    5581606  2181 00 -> 002000      WMADD = $7E:2000
    5581612  2182 20 -> 002000
    ...      2180 00 (DMA)         $56,212 of the $DFFF bytes
    6045244  2181 00 -> 002000      S-CPU runs while the transfer is pending
    6045250  2182 00 -> 000000      WMADD retargeted mid-transfer
    ...      2180 00 (DMA)         1,131 more bytes to $7E:0000
    6054618  2183 01 -> 01046B      second transfer starts $046B late

So `$7E:0000-$046A` - direct page and stack - was zeroed by a transfer that was
supposed to stop at `$7E:FFFE`, and the second transfer (meant to clear
`$7F:0000`) wrapped and zeroed the same region again. The game then returned from
a subroutine into `$00:0000` and executed header data forever.

Cause: `run_dma` parks a transfer at a frame boundary (so the frame can be
presented) and returned to the S-CPU, which then executed instructions and bus
writes while bytes were still pending. `dma_edge_run` had the same shape: the
instruction whose bus access started the transfer still performed its own writes
after the park.

Fixed in `381feaff`: a general-purpose DMA in progress admits no S-CPU bus
activity until it completes. `run_dma_to_completion` resumes the parked tail at
both edges that can start a transfer, and `step` finishes a parked transfer
before executing an instruction (staying stalled across a second boundary).
HDMA is untouched - it is driven per scanline and does not use this path.

Regression test: `dma_across_a_frame_boundary_finishes_before_the_next_instruction`
(`crates/unko-snes/src/system.rs`). It runs a real program that does a `$2180`
fixed-source memset of `$DFFF` bytes from `$7E:2000` and then retargets `WMADD`
in the instruction the transfer starts in. It asserts that `WMADD` advanced by
exactly the transfer length (`$FFFF`), that `$7E:2000-$7E:FFFE` is filled, that
`$7E:0000-$1FFF` is untouched, and that a second transfer to `$7F:0000` covers
exactly its own range. On the unfixed tree it fails at the `$7E:0000-$1FFF`
assertion with "the retarget write landed in the middle of the first transfer";
after the fix it passes.

Measured after the fix (400 frames, same-frame pairing, `comparable_frame`):

| title | before | after |
| --- | --- | --- |
| Jungle Book, The (USA) | unko never renders (ares from 51) | content from 49, first co-rendered 51, **100.000%** |
| Jungle Book, The (Europe) | unko never renders | content from 43, first co-rendered 51, **100.000%** |
| Jungle Book, The (Japan) (En) | unko never renders | content from 48, first co-rendered 50, **100.000%** |
| Jungle Book, The (USA) (Beta) | unko never renders | content from 49, first co-rendered 51, **100.000%** |
| NHL 95 (USA) | black at 400 | content from 108, first co-rendered 111, **100.000%** |
| NHL 96 (USA) | black at 400 | content from 110, first co-rendered 113, **100.000%** |
| NHL 97 (USA) | black at 400 | content from 110, first co-rendered 113, **100.000%** |
| Super Mario World (USA) (control) | content from 85, 100.000% | content from 85, 256 rendered frames, **100.000%** (unchanged) |

The NHL family shares the cause: the same `$2180` WRAM clear before its first
upload. unko now renders two to three frames *earlier* than ares in these
titles, which is the boot-phase offset already recorded for Star Ocean, not a
regression from this change.

### Earth Defense Force and Yoshi's Island do not share this cause

Re-run after the fix, both are still single-colour for all 400 frames
(`Earth Defense Force (USA)`: ares content 117-334, unko never; `Super Mario
World 2 - Yoshi's Island (USA)`: ares 77-267 and 285+, unko never). EDF holds
`$2100 = $8F` (forced blank, brightness 15) from frame 0, so it never enables
the display; Yoshi's Island is a GSU title and is not covered by any of the
above. Their causes are separate and unnamed.

### Secret of Mana: an SPC upload handshake stall (cause corrected 2026-12-11)

`Secret of Mana (USA)`: `PRESENT_STATE` shows `vram=5e509dc5` and
`cgram=4d7705c5` unchanged for all 400 frames, and no `$2121`/`$2122` write ever
happens (`PPU_LOG`), so the palette upload never runs - a different failure from
Jungle Book's. The S-CPU is spinning in the ROM uploader at `$C3:00CE`:

    C3:00C7  STA $2141      ; data byte, high/aux
    C3:00CA  XBA
    C3:00CB  STA $2140      ; data byte
    C3:00CE  CMP $2140
    C3:00D1  BNE $00CE      ; wait for the S-SMP to echo the byte back

At 400 frames the last write to `$2140` was `$6A` while the CPU reads back
`$00`: `apu ports: cpu<-apu [00,00,0F,00] apu<-cpu [00,00,E9,E9]`. The S-SMP is
not stuck - it executes 1.62 M instructions and ends in the uploaded loader:

    0279  3F AF 0C    CALL $0CAF
    027C  EB FD       MOV  Y,$FD
    027E  F0 F9       BEQ  $0279     ; repeat while Y == 0

    0CAF  F4 F0       MOV  A,$F0+X   ; read a port, X incremented every pass
    0CB1  3D          INC  X
    0CB2  BA F6       MOVW YA,$F6
    0CB5  DA B6       MOVW $B6,YA
    0CB8  BA F4       MOVW YA,$F4
    0CBB  DA B4       MOVW $B4,YA
    0CBE  68 83       CMP  A,#$83
    0CC0  D0 02       BNE  $0CC4
    0CC2  CB F5       MOV  $F5,Y
    0CC4  C4 F4       MOV  $F4,A    ; echo
    0CC6  64 F4       CMP  A,$F4
    0CC8  F0 FC       BEQ  $0CC6    ; wait for the S-CPU to write a new byte

An `SPC_TRACE` histogram of the last 2,000 S-SMP instructions is 249 passes of
each of `$0CAF`, `$0CB1`, `$0279`, `$027C`, `$027E`: the loader echoes what it
reads from `$F0+X`, and the S-CPU waits for its own byte on `$2140`. Both sides
spin, and that much is right - but it is not because they disagree.

**Hypothesis, refuted 2026-12-11.** The claim below was that the S-SMP loader's
port echo does not reproduce the byte the S-CPU wrote to `$2140` - an S-SMP-side
port read/write divergence. Measured against the patched ares
(`/var/home/Lordra/ai/refs/ares`, which carries `ARES_SPC_TRACE`,
`ARES_PORT_ORDER_LOG` and `ARES_PC_TRACE`), it is wrong:

| stream | agreement |
| --- | --- |
| complete port event stream, 100 frames | identical - 15,722 S-SMP writes and 16,027 S-CPU writes, same order, same values |
| S-SMP instruction PCs | identical for 95,428 instructions, then one poll-cycle shift |
| S-CPU instruction PCs | identical for 264,123 instructions; first difference is one extra `$00:0104` entry on ares' side at the NMI return |

`MOV A,$F0+X` direct-page wrapping was ruled out by inspection: unko does
`wrapping_add` in `u8` and applies the page afterwards, as the SPC700 does. The
two-latch port model (`apu_ports` CPU to SMP, `cpu_ports` SMP to CPU, with the
`$F1` bits 4/5 clears) matches ares'.

**Actual stall.** The S-CPU polls a direct-page work-RAM semaphore at
`7E:A29F` (`LDA $10 / AND #$80 / BEQ`) while the S-SMP sits in its idle `$F4`
poll, and NMIs keep being serviced - 378 of 400 frames. So the open question is
which handler writes `$10` and why unko reads it unsatisfied, with the NMI
return as the only trace difference. 13 of the 73 contents are this family, and
it is still the largest remaining item, now with a smaller search space.

Remaining after this pass: Secret of Mana (13), Yoshi's Island (9), Earth
Defense Force (4), and the pairs/singletons that belong to those two classes or
to neither. `compatibility/accuracy-snes.jsonl` was not edited; the ledger still
records these contents as below 100 and must not be rewritten from this note.

## NMI rise/hold/clear corrected to ares; Secret of Mana is still not unblocked (2026-12-11)

The SoM stall above left the NMI return as the only S-CPU trace difference. The
ares NMI model was re-read from `sfc/cpu/irq.cpp` and compared line by line:

* `nmiPoll` latches the `$4210` flag (`nmiLine`) on the vblank rise and arms
  `nmiHold` for four clocks, regardless of `$4200` bit 7;
* four clocks later `nmiHold.lower()` raises `nmiTransition`, which
  `lastCycle` samples;
* `rdnmi` clears the latch only when `nmiHold` is low, so a read inside the
  hold reports 1 and leaves it set.

unko consumed `nmi_hold` inside the rise slice (any access >= 4 clocks), so
the hold never existed; it then delayed the CPU edge by an arbitrary
`nmi_line_clock + 22` phase fudge, and cleared `$4210` unconditionally on
every read. Commit `20f3ab0a` records the exact PPU rise clock, arms the hold at
the rise, takes the edge once four clocks have elapsed, and gates the `$4210`
clear on the hold being inactive. `nmi_hold_window_matches_ares_timing` fails
before (the second `$4210` read inside the hold returns 0; the CPU edge lands
at +22) and passes after.

**It aligns to ares at the known divergence, but it does not unblock the
title.** On Secret of Mana (USA) the NMI trigger moves from clock 8,168,988
(dot 9) to 8,168,956 (dot 1), the `$4210` value at the trigger goes `00` ->
`80`, and the S-CPU trace now services the NMI at the `7E:A2A3` boundary
(`... A2A1, 000100`) as ares does, instead of executing `A2A3 -> A2A5` first.
The 400-frame result is unchanged: `nmi_count=378`, `irq=378`,
5,029,020 instructions, `nonzero_pixels=0`, and every SoM/SD2 content is still
`ours-never-rendered` (`ours_rendered_frames=0`; Secret of Mana (USA)
`ares_rendered_frames=375`). The semaphore writer at `7E:A29F` still never
runs, so the NMI return was a correct-but-insufficient lead.

12 local No-Intro archives match `Secret of Mana` / `Seiken Densetsu 2`; the
earlier "Secret of Mana (13)" count includes one content not present in this
set. All 12 at 400 frames, `UNKO_ACC_FRAME_RULE=first-both-rendered`: every row
`ours-never-rendered`, `selected_frame=null`, `co_rendered_frames=0`,
`video_pct=null`.

Chrono Trigger (the `+22` fudge was originally tuned for it) and two other
NMI-heavy controls were measured on the old tree (`main`, a9cf04ae; the
`/var/tmp/som` build is a2da87de, docs-only diff) and the new tree:

| title | old (400f) | new (400f) | ledger |
| --- | --- | --- | --- |
| Chrono Trigger (USA) | both-rendered, sel 143, co 210, 100.000 | both-rendered, sel 143, co 210, 100.000 | 120f, 100.000 |
| Super Mario World (USA) | both-rendered, sel 85, co 256, 100.000 | both-rendered, sel 85, co 256, 100.000 | 120f, 100.000 |
| Legend of Zelda, The - A Link to the Past (USA) | both-rendered, sel 82, co 271, 100.000 | both-rendered, sel 82, co 271, 100.000 | 120f, 100.000 |

The removed `+22` phase does not move Chrono Trigger or the controls. The
Jungle Book x4 and NHL x4 regression set (NHL 95/96/97 USA and `'97` Beta) is
unchanged at 400 frames: all eight rows `both-rendered`, 100.000, with the same
`selected_frame` and `co_rendered_frames` as the ledger.
`compatibility/accuracy-snes.jsonl` was not edited.

## SNES DMA family-complete re-score: all 13 below-100 Jungle Book and NHL contents reach 100.000 (2026-12-11)

The `381feaff` fix was first checked on a sample of four Jungle Book and three
NHL contents. This pass re-measured every below-100 content in those two
families at 400 frames with `UNKO_ACC_FRAME_RULE=first-both-rendered`, through
the repaired harness (`b90c59be`: exact-size capture, every artefact cleared,
`ares_capture.py` validation). The preceding section left the ledger
untouched; this pass applies the scores for the contents it measured. The
requested 4 + 8 list is family-complete.
`NHL '97 (USA) (Beta)` was also below 100 in the ledger (0.000), so it was
measured and re-scored as a thirteenth content.

Every content is `both-rendered` at the first co-rendered frame and scores
**100.000%** on the native index stream. No row had to be marked as a blank,
so none was rewritten to `uniform: excluded`.

| content | region | selected frame | co-rendered | ours rendered | ares rendered | video | audio |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Jungle Book, The (Japan) (En) | NTSC | 50 | 350 | 352 | 350 | 100.000 | 100.000 |
| Jungle Book, The (USA) | NTSC | 51 | 349 | 351 | 349 | 100.000 | 100.000 |
| Jungle Book, The (USA) (Beta) | NTSC | 51 | 349 | 351 | 349 | 100.000 | 100.000 |
| Jungle Book, The (World) (Disney Classic Games) | NTSC | 46 | 354 | 356 | 354 | 100.000 | 100.000 |
| NHL '97 (USA) (Beta) | NTSC | 113 | 287 | 290 | 287 | 100.000 | 69.632 |
| NHL 95 (Europe) | PAL | 94 | 306 | 307 | 306 | 100.000 | 73.887 |
| NHL 95 (USA) | NTSC | 111 | 289 | 292 | 289 | 100.000 | 67.840 |
| NHL 96 (Europe) | PAL | 95 | 305 | 306 | 305 | 100.000 | 75.310 |
| NHL 96 (USA) | NTSC | 113 | 287 | 290 | 287 | 100.000 | 69.636 |
| NHL 97 (Europe) | PAL | 95 | 305 | 306 | 305 | 100.000 | 75.310 |
| NHL 97 (Europe) (Rev 1) | PAL | 95 | 305 | 306 | 305 | 100.000 | 75.310 |
| NHL 97 (USA) | NTSC | 113 | 287 | 290 | 287 | 100.000 | 69.632 |
| NHL 97 (USA) (Rev 1) | NTSC | 113 | 287 | 290 | 287 | 100.000 | 69.632 |

The pre-fix state was re-measured on the fix parent `3fa22f0b`, not taken from
the sample: Jungle Book (USA), Jungle Book (World) (Disney Classic Games),
NHL 95 (Europe) and NHL 95 (USA) are all `ours-never-rendered` there (ares
renders 349, 354, 306 and 289 frames respectively; unko renders 0), and all
four are 100.000 post-fix. That is the causal link to `381feaff`.

Two measurement facts are recorded rather than absorbed:

- **Frame budget.** Eight rows were 120-frame rows and now carry a 400-frame
  score: Jungle Book (Japan), (USA) (Beta), (World) (Disney Classic Games);
  `NHL '97 (USA) (Beta)`; and NHL 95/96/97 (Europe) plus 97 (Europe) (Rev 1).
  The four NHL USA rows and Jungle Book (USA) were already at 400 frames.
- **Audio.** `audio_pct` is a whole-run S-DSP comparison. The eight rows that
  moved to 400 frames lose their 120-frame 100.000 audio score (NHL is
  69.6-75.3 at 400 frames; Jungle Book remains 100.000). Of the five rows
  already at 400 frames, Jungle Book (USA) stays at 100.000 and the four NHL
  USA rows move by 1.8-2.0 points on re-capture. This is not part of the video
  recovery claim.

### Controls

Four controls were captured with the same rule. Each was also captured on the
pre-fix parent `3fa22f0b`, so a difference is attributable to the DMA change
rather than to the metric:

| control | pre-fix | post-fix | old ledger row |
| --- | ---: | ---: | ---: |
| Super Mario World (USA) | 100.000 | 100.000 | 100.000 (120 frames) |
| Pocky & Rocky (USA) | 100.000 | 100.000 | 0.893 (400 frames) |
| Donkey Kong Country (USA) | 99.904 | 99.904 | 100.000 (120 frames) |
| Super Metroid (Japan, USA) (En,Ja) | 100.000 | 100.000 | 100.000 (120 frames) |

The pre/post pairs are identical to the printed precision (Donkey Kong Country
is 99.90408761160714 in both), so the fix moves no control. Pocky & Rocky's
committed 0.893 and Donkey Kong Country's 100.000 are last-frame-RGBA rows;
under the first-both-rendered index rule they are 100.000 and 99.904 even
before the fix. Their rows were left untouched: they are controls, and
re-scoring a metric change is a separate pass. Donkey Kong Country also shows
50 hi-res frames (`hires_frames: 50`), which are reported and never scored.

Those two were chosen because they stress DMA: Donkey Kong Country streams
tile and background data into VRAM with general-purpose DMA, the path
`381feaff` changes, and Super Metroid uses per-room DMA uploads alongside
continuous HDMA, so it exercises the untouched HDMA path beside the fixed one.

### One sample claim that does not reproduce

The sample table above records `Jungle Book, The (Europe)` as
`unko never renders` before the fix. That is not reproducible on the fix
parent: with the same 400-frame first-both-rendered rule, Europe is
`both-rendered` at frame 43 with 308 co-rendered frames and scores 100.000
both before and after the fix. Its ledger row was already 100.000 at 120
frames and was not re-scored. The sample also did not include Jungle Book
(World) (Disney Classic Games), the fourth below-100 Jungle Book content;
this pass measures it, and it is 100.000.

### Ledger and counts

Thirteen rows changed in `compatibility/accuracy-snes.jsonl`, in place:
measurement fields and `tested: 2026-12-11`, identity (`sha256`, `title`)
unchanged. `git diff --numstat` is 13 insertions and 13 deletions, and no
other row moved.

| count, from the file | before | after |
| --- | ---: | ---: |
| below-100 rows, scored | 335 | 322 |
| below-100 unique contents, scored | 329 | 316 |
| below-100 rows, counting the five `uniform: excluded` blanks | 340 | 327 |
| below-100 unique contents, counting those five blanks | 334 | 321 |

The 13 recovered contents are unique, so each count falls by exactly 13. The
five `uniform: excluded` blanks are unchanged. All selected frames are
256x224 progressive with `reduced_frames: 0`; no content changed geometry.

## SNES: HiROM save RAM at `$20-$3F/$A0-$BF:$6000-$7FFF` was unreachable (2026-12-11)

### Defect

`SnesBus::read` handled banks `$00-$3F/$80-$BF` in two blocks. Below
`$6000` it decoded WRAM and I/O; for `$6000-$7FFF` it returned `mdr`
(open bus). `SnesBus::write` dropped the store at the same point. The
cartridge was only consulted for `offset >= $8000` (and for banks outside
the window), so the HiROM save-RAM window never reached `cart.read` or
`cart.write`, even though `raw_map` already mapped
`$20-$3F/$A0-$BF:$6000-$7FFF` to `Sram(offset & 0x1FFF)`. A blank 8 KiB
SRAM therefore read back as open bus instead of `$FF`.

### Evidence

The first S-CPU divergence against ares was instruction 196,738 (frame
~16.4), PC `$7E:ADB4`: unko `A=$3030` (the last operand byte `$30`
twice, i.e. open bus), ares `A=$FFFF` (blank SRAM). The preceding code is
identical in both cores:

    LDA $30:6001
    EOR $30:6401
    EOR $30:6801
    EOR $30:6C01

`snes-info` confirms this is a bus problem, not a header problem: HiROM
`0x21`, cartridge type `0x02`, 8192-byte SRAM, checksum matches. With a
temporary bus probe, the eight touched addresses
(`$30:600{1,2}`, `$30:640{1,2}`, `$30:680{1,2}`, `$30:6C0{1,2}`) returned
the last operand byte `$30` before the fix (yielding `A=$3030`) and `$FF`
after it. After the fix
`PC_WATCH=ADB4` reports `A=FFFF`, matching ares, and a PC trace from
frame 15 to 19 (about 34k instructions) matches ares with no divergence in
PC or registers.

`BWRAM_OUT` at frames 2, 4, 8, 12, 16, 20, 30 and 400 contained zero
non-`$FF` bytes both before and after the fix. The boot path only reads
the window: the probe logged eight reads and zero writes through frame 30,
so the untouched SRAM dump is consistent with reads being open bus, not
with a write path alone. Writes are now routed to `cart.write` and are
covered by the new unit test.

### Why the tests missed it

The only save-RAM bus test was LoROM:
`obc1_maps_its_ram_and_register_indirection` reads `$70:6000`. Bank
`$70` is outside the short-circuit, so it already reached the cartridge.
No test read or wrote the HiROM `$20-$3F/$A0-$BF:$6000-$7FFF` window.

### Fix

Commit `c03aef6a`. In both `read` and `write`, when
`bank & 0x20 != 0` and `offset < $8000`, the address is handed to
`cart.read` / `cart.write`; a cartridge that maps nothing there still
falls back to `mdr` or a dropped store. `raw_map` maps the same-bit
HiROM banks to SRAM and LoROM banks in the same range to nothing, so LoROM
behaviour is unchanged by construction. BS-X, SA-1, S-DD1, CX4, SPC7110,
OBC1, GSU, Sufami Turbo and the other coprocessor windows still intercept
first.

New tests:

| test | before | after |
| --- | --- | --- |
| `hirom_sram_window_reaches_the_cartridge` | FAILED at `$30:6001`: left 0, right 255 | pass |
| `hirom_without_sram_and_lorom_sram_windows_are_unchanged` | pass | pass |

The first test covers `$30`, `$37`, `$A0` and `$A7`, the
`offset & 0x1FFF` fold (`$6000` is SRAM, `$8000` is ROM), and the
backing `cart.sram` bytes. The second keeps a no-SRAM HiROM cart on
`mdr` and the LoROM `$70:6000` path unchanged.

### Regression set

Thirty contents at 400 frames with `first-both-rendered`, measured on the
fix tree and on the pre-fix parent `2ee2afbb` in parallel. All 30 rows
returned `ok`; **no field differs between the two trees, and no content
moved up or down**. `video new` and `video before` are the index score at
the selected co-rendered frame.

| content | mapping / SRAM | class | sel | co | video new | video before | ledger |
| --- | --- | --- | ---: | ---: | ---: | ---: | --- |
| Jungle Book, The (Japan) (En) | LoROM / none | both-rendered | 50 | 350 | 100.000 | 100.000 | 100.000 (400f/first) |
| Jungle Book, The (USA) | LoROM / none | both-rendered | 51 | 349 | 100.000 | 100.000 | 100.000 (400f/first) |
| Jungle Book, The (USA) (Beta) | LoROM / none | both-rendered | 51 | 349 | 100.000 | 100.000 | 100.000 (400f/first) |
| Jungle Book, The (World) (Disney Classic Games) | LoROM / none | both-rendered | 46 | 354 | 100.000 | 100.000 | 100.000 (400f/first) |
| NHL 95 (USA) | HiROM / 8 KiB | both-rendered | 111 | 289 | 100.000 | 100.000 | 100.000 (400f/first) |
| NHL 96 (USA) | HiROM / 8 KiB | both-rendered | 113 | 287 | 100.000 | 100.000 | 100.000 (400f/first) |
| NHL 97 (USA) | HiROM / 8 KiB | both-rendered | 113 | 287 | 100.000 | 100.000 | 100.000 (400f/first) |
| NHL 97 (USA) (Rev 1) | HiROM / 8 KiB | both-rendered | 113 | 287 | 100.000 | 100.000 | 100.000 (400f/first) |
| Super Mario World (USA) | LoROM / 2 KiB | both-rendered | 85 | 256 | 100.000 | 100.000 | 100.000 (120f/last) |
| Legend of Zelda, The - A Link to the Past (USA) | LoROM / 8 KiB | both-rendered | 82 | 271 | 100.000 | 100.000 | 100.000 (120f/last) |
| Super Metroid (Japan, USA) (En,Ja) | LoROM / 8 KiB | both-rendered | 19 | 149 | 100.000 | 100.000 | 100.000 (120f/last) |
| ActRaiser (USA) | LoROM / 8 KiB | both-rendered | 238 | 161 | 100.000 | 100.000 | 100.000 (120f/last) |
| Super Punch-Out!! (USA) | LoROM / 8 KiB | both-rendered | 7 | 237 | 100.000 | 100.000 | 100.000 (120f/last) |
| Street Fighter II Turbo (USA) | HiROM / none | both-rendered | 19 | 346 | 100.000 | 100.000 | 100.000 (120f/last) |
| Earthworm Jim (USA) | HiROM / none | both-rendered | 92 | 308 | 100.000 | 100.000 | 100.000 (120f/last) |
| Mortal Kombat II (USA) | HiROM / none | both-rendered | 87 | 313 | 100.000 | 100.000 | 100.000 (120f/last) |
| Lion King, The (USA) | HiROM / none | both-rendered | 108 | 292 | 100.000 | 100.000 | 100.000 (120f/last) |
| Final Fantasy III (USA) | HiROM / 8 KiB | both-rendered | 48 | 32 | 100.000 | 100.000 | 100.000 (120f/last) |
| Chrono Trigger (USA) | HiROM / 8 KiB | both-rendered | 143 | 210 | 100.000 | 100.000 | 100.000 (120f/last) |
| Secret of Mana (Europe) | HiROM / 8 KiB | ours-never-rendered | null | 0 | null | null | 99.580 (120f/last) |
| Seiken Densetsu 2 (Japan) | HiROM / 8 KiB | ours-never-rendered | null | 0 | null | null | 99.158 (120f/last) |
| Donkey Kong Country (USA) | HiROM / 2 KiB | both-rendered | 78 | 272 | 99.904 | 99.904 | 100.000 (120f/last) |
| F-Zero (USA) | HiROM / 2 KiB | both-rendered | 127 | 273 | 100.000 | 100.000 | 100.000 (120f/last) |
| Super Mario RPG - Legend of the Seven Stars (USA) | LoROM / 32 KiB, SA-1 | both-rendered | 31 | 351 | 100.000 | 100.000 | 100.000 (120f/last) |
| Star Ocean (Japan) | LoROM / 8 KiB, S-DD1 | both-rendered | 83 | 303 | 100.000 | 100.000 | 100.000 (120f/last) |
| Star Fox (USA) | LoROM / none, GSU | both-rendered | 193 | 207 | 100.000 | 100.000 | 100.000 (120f/last) |
| Mega Man X2 (USA), no firmware | LoROM / none, CX4 header | both-rendered | 86 | 282 | 89.458 | 89.458 | 89.997 (400f/last) |
| BS-X - Sore wa Namae o Nusumareta Machi no Monogatari (Japan) (Rev 1) | LoROM / 32 KiB, BS-X | both-rendered | 148 | 252 | 100.000 | 100.000 | 100.000 (120f/last) |
| SuFami Turbo (Japan) | LoROM / none, base cart | both-rendered | 84 | 292 | 100.000 | 100.000 | 100.000 (120f/last) |
| Secret of Mana (USA) | HiROM / 8 KiB | ours-never-rendered | null | 0 | null | null | 99.135 (400f/last) |

The CX4 intercept was measured separately with `CX4_ROM` set so the
coprocessor is actually attached: `Mega Man X2 (USA)` is
`both-rendered` at frame 86 with 282 co-rendered frames and 100.000 on
both trees (the unattached row above is the same control without the
firmware, and is also identical on both trees).

Absolute values differ from some committed rows because the ledger rows are
mostly 120-frame last-frame RGBA measurements, while this pass uses the
400-frame first-both-rendered index metric. Those differences are identical
before and after the fix, so none is attributable to this change, and
`compatibility/accuracy-snes.jsonl` was not edited.

### What this does not do

`Secret of Mana (USA)` remains `ours-never-rendered` at 400 frames
(`selected_frame: null`, `co_rendered_frames: 0`, `video_pct: null`).
This commit fixes the first S-CPU divergence only, not the title. The next
divergence is in the `$C3:00xx` polling loops; a naive trace diff there is
dominated by differing loop iteration counts and needs the
loop-canonicalising diff described in `tools/snes-oracle/README.md`.

## SNES: Earth Defense Force never sets the BG mode because a finished DMA does not publish A1T/DAS (2026-12-11)

`Earth Defense Force` / `Super E.D.F.` was the next family after Secret of Mana: a single
colour for 400 frames where ares renders frames 117-334. The defect turned out to be a bus
contract, not a PPU one, and fixing it also recovered the Secret of Mana family that the two
earlier entries in this file had left as `ours-never-rendered`.

### Symptom and first divergence

Before the fix, `snes-info` at 400 frames reported `PC=06:806A`, `brightness=15`,
`nmi_count=0`, `nonzero_pixels=0`, and the CPU was looping in `$06:8057..$06:8071`.

Matched captures from power-on, 41 frames, both starting at `$00:8000/$00:8004`:

    unko  314,405 instructions, clocks 186..14,621,992
    ares  462,263 lines, 1 power-on entry dropped, 462,262 compared

`diff-pc-trace.py --key pc`: first divergence at canonical index 1092, `$06:8057` (ours, the
loop branch taken) against `$06:8073` (ares, branch not taken), and **no re-sync within 512
canonical instructions**. `--key pc+registers` moves the first difference earlier, to canonical
972 at `$06:806D` (`LDA $4302` has just executed): **ours `A=$8000`, ares `A=$80A4`**.

That is the whole defect in one line: after a general-purpose DMA, unko still reports the
address that was *programmed* into `A1T`, where ares reports the address the transfer *ended*
at.

### ares mechanism

ares runs the transfer on the channel register file itself
(`ares/sfc/cpu/dma.cpp`, `CPU::Channel::dmaRun`):

    transfer(sourceBank << 16 | sourceAddress, index++);
    if(!fixedTransfer) !reverseTransfer ? sourceAddress++ : sourceAddress--;
    ...
    } while(dmaEnable && --transferSize);

`sourceAddress` and `transferSize` are the same fields `readDMA` serves for `$43x2-$43x6`,
so a game can read `A1T` after a transfer and find where it ended, and `DAS` reads 0 once the
channel has finished (the `--transferSize` in the loop condition). unko copies the channels in
`Dma::begin_transfer` and drives `DmaTransfer` on that copy, so the registers kept the values
the CPU had written.

### The display-list chain at `$06:8057`

`earth defense force (usa)`, bank `$06`, disassembled from the ROM:

    8050: B2 02        LDA ($02)      ; pointer word from work RAM
    8052: 85 04        STA $04
    8054: 8D 02 43     STA $4302      ; A1T := block start
    8057: A7 04        LDA [$04]      ; block length at that address
    8059: 18           CLC
    805A: 69 04 00     ADC #$0004     ; + the four-byte block header
    805D: 8D 05 43     STA $4305      ; DAS := transfer size
    8060: 18           CLC
    8061: 65 08        ADC $08
    8063: 85 08        STA $08
    8065: A2 01        LDX #$0001
    8067: 8E 0B 42     STX $420B      ; start channel 0
    806A: AD 02 43     LDA $4302      ; read A1T back: where did the block end?
    806D: 85 04        STA $04
    806F: A7 04        LDA [$04]      ; next block's length byte, 0 terminates
    8071: D0 E4        BNE $8057

With `$4302` frozen at `$8000`, `[$04]` at `$06:806F` reads the first block's own length byte
(`$A0`) every iteration, so `BNE $8057` loops for ever. The routine that programs the PPU mode
is further down this same display list, so `$2105` is never written while `$2100` was already
set to brightness 15 with forced blank off: the exact `brightness=15, mode=0` signature. The
transfer itself did run (unko paid ~1412 master clocks between `$06:806A` and `$06:806D` for the
`$A4`-byte block); only the register file was stale.

After the fix the same 41-frame diff reports no divergence at all: ours 447,867 instructions and
ares' 462,262 compared instructions agree instruction for instruction, and the first line the
tool can flag is the end of our shorter capture.

### Fix

`crates/unko-snes/src/dma.rs`: the per-byte step now drains `channel.size` (ares'
`--transferSize`), and a new `Dma::commit_transfer` copies each channel's `source` and `size`
back into the register file. `crates/unko-snes/src/system.rs` calls it in `run_dma` once every
channel of the transfer has drained.

New test `dma_publishes_the_advanced_source_and_drained_count` runs a program that DMAs four
bytes, reads `$4302/$4303/$4305/$4306` back through the CPU and stores them in zero page:

| tree | result |
| --- | --- |
| before | FAILED: left `[0, 1, 4, 0]`, right `[4, 1, 0, 0]` |
| after | pass |

It also covers the fixed-source case (`$4300` bit 3), where `A1T` must stay put and `DAS` must
still drain.

### Audio: the one number that moved without video moving

NHL 97 (USA) went from `audio_pct` 69.6322 to 97.9332 with an unchanged video score, and that
needed explaining before it could be quoted.

* The two unko streams are bit-identical up to stereo frame 74,673 (t = 2.33 s) and diverge from
  there; the fixed stream is bit-identical to ares up to 2.38 s.
* NHL 97 reads the DMA registers as scratch memory. With `D=$4300` (visible in the PC trace),
  direct-page `$12-$16` *is* `$4312-$4316`, channel 1's `A1T`/`DAS`. The routine at
  `$87:F95F` is `STX $12 / LDA [$12] / BIT #$0080 / BEQ / AND #$007F / BEQ / STA $15 / INC $12`:
  a bitstream walker over a 24-bit pointer held in `A1T`. The first before/after CPU divergence
  in a 145-frame trace is exactly that instruction: same `$87:F95F`, but at master clock
  30,861,890 (before) and 31,397,546 (after) - the fixed run is 535,656 clocks later - and the
  paths then split, `$87:F971` (before) against `$00:F195` (after).
* So the audio moves because the *CPU timeline* moves, and the later SPC upload lands at a
  different time. It is not a different waveform being uploaded by different code: at frame 400
  the S-SMP RAM differs in exactly one byte (`$0065`, `$1B` before, `$1A` after).
* Both scores live in that 2.33-2.4 s upload seam: before vs ares 130,695 differing samples over
  104 spans, all inside it; after vs ares 8,835 over 124 spans, all inside it. `diff-audio-raw.py`
  searches alignment only within +-256 samples, which cannot absorb the 2132-sample slip the old
  stream had, so the pre-fix score was dominated by misalignment.
* The fix is inert for titles that do not read the DMA registers back: Chrono Trigger (USA) and
  Star Ocean (Japan) produce byte-identical instruction counts, cycles, S-SMP RAM and the
  bit-identical f32 stream on both trees.

Consequence for quoting: 97.9332 is a real improvement but it is not "matches ares". unko's NHL 97
audio is still 8,835 samples (2.07%) away from ares inside the upload seam, so the number should be
quoted as "much closer", with this paragraph attached.

### Sweep

UNKO_ACC_FRAME_RULE=first-both-rendered, 400 frames, video and audio, both trees, same runner.
"ledger" is the committed row (`compatibility/accuracy-snes.jsonl`, not edited by this change).


| content | class | sel | co | video | audio | before class | before video | before audio | ledger (frames/rule) |
| --- | --- | ---: | ---: | ---: | ---: | --- | ---: | ---: | --- |
| ActRaiser (USA) | both-rendered | 238 | 161 | 100.000 | 92.0248 | both-rendered | 100.000 | 92.0248 | 120/last v=100.000 a=100.0000 |
| BS-X - Sore wa Namae o Nusumareta Machi no Monogatari (Japan) (Rev 1) | both-rendered | 148 | 252 | 100.000 | 100.0000 | both-rendered | 100.000 | 100.0000 | 120/last v=100.000 a=100.0000 |
| Chrono Trigger (USA) | both-rendered | 143 | 210 | 100.000 | 72.1410 | both-rendered | 100.000 | 72.1410 | 120/last v=100.000 a=100.0000 |
| Contra III - The Alien Wars (USA) | both-rendered | 177 | 223 | 100.000 | 100.0000 | both-rendered | 100.000 | 100.0000 | 120/last v=100.000 a=100.0000 |
| Donkey Kong Country (USA) | both-rendered | 78 | 272 | 99.904 | 100.0000 | both-rendered | 99.904 | 100.0000 | 120/last v=100.000 a=100.0000 |
| Earth Defense Force (Europe) | both-rendered | 99 | 218 | 100.000 | 100.0000 | ours-never-rendered | null | 100.0000 | 120/last v=4.051 a=100.0000 |
| Earth Defense Force (USA) | both-rendered | 117 | 218 | 100.000 | 100.0000 | ours-never-rendered | null | 100.0000 | 400/last v=100.000 a=100.0000 |
| Earth Defense Force (USA) (Beta) | both-rendered | 110 | 218 | 100.000 | 100.0000 | ours-never-rendered | null | 100.0000 | 120/last v=6.046 a=100.0000 |
| Earth Defense Force (USA, Europe) (Switch Online) | both-rendered | 117 | 218 | 100.000 | 100.0000 | ours-never-rendered | null | 100.0000 | 400/last v=100.000 a=100.0000 |
| Earthworm Jim (USA) | both-rendered | 92 | 308 | 100.000 | 40.3611 | both-rendered | 100.000 | 40.3611 | 120/last v=100.000 a=100.0000 |
| F-Zero (USA) | both-rendered | 127 | 273 | 100.000 | 100.0000 | both-rendered | 100.000 | 100.0000 | 120/last v=100.000 a=100.0000 |
| Final Fantasy III (USA) | both-rendered | 48 | 32 | 100.000 | 100.0000 | both-rendered | 100.000 | 100.0000 | 120/last v=100.000 a=100.0000 |
| Gradius III (USA) | both-rendered | 19 | 358 | 100.000 | 100.0000 | both-rendered | 100.000 | 100.0000 | 120/last v=100.000 a=100.0000 |
| Illusion of Gaia (USA) | both-rendered | 86 | 267 | 100.000 | 100.0000 | both-rendered | 100.000 | 100.0000 | 120/last v=100.000 a=100.0000 |
| Jungle Book, The (Europe) | both-rendered | 43 | 308 | 100.000 | 100.0000 | both-rendered | 100.000 | 100.0000 | 120/last v=100.000 a=100.0000 |
| Jungle Book, The (Japan) (En) | both-rendered | 50 | 350 | 100.000 | 100.0000 | both-rendered | 100.000 | 100.0000 | 400/first-both-rendered v=100.000 a=100.0000 |
| Jungle Book, The (USA) | both-rendered | 51 | 349 | 100.000 | 100.0000 | both-rendered | 100.000 | 100.0000 | 400/first-both-rendered v=100.000 a=100.0000 |
| Jungle Book, The (USA) (Beta) | both-rendered | 51 | 349 | 100.000 | 100.0000 | both-rendered | 100.000 | 100.0000 | 400/first-both-rendered v=100.000 a=100.0000 |
| Jungle Book, The (World) (Disney Classic Games) | both-rendered | 46 | 354 | 100.000 | 100.0000 | both-rendered | 100.000 | 100.0000 | 400/first-both-rendered v=100.000 a=100.0000 |
| Killer Instinct (USA) | both-rendered | 96 | 304 | 100.000 | 100.0000 | both-rendered | 100.000 | 100.0000 | 120/last v=100.000 a=100.0000 |
| Legend of Zelda, The - A Link to the Past (USA) | both-rendered | 82 | 271 | 100.000 | 100.0000 | both-rendered | 100.000 | 100.0000 | 120/last v=100.000 a=100.0000 |
| Lion King, The (USA) | both-rendered | 108 | 292 | 100.000 | 27.7283 | both-rendered | 100.000 | 27.7283 | 120/last v=100.000 a=91.6174 |
| Mega Man X2 (USA) | both-rendered | 86 | 282 | 89.458 | 100.0000 | both-rendered | 89.458 | 100.0000 | 400/last v=89.997 a=100.0000 |
| Mortal Kombat II (USA) | both-rendered | 87 | 313 | 100.000 | 100.0000 | both-rendered | 100.000 | 100.0000 | 120/last v=100.000 a=100.0000 |
| NBA Jam (USA) | both-rendered | 90 | 310 | 100.000 | 100.0000 | both-rendered | 100.000 | 100.0000 | 120/last v=100.000 a=100.0000 |
| NHL '94 (USA) | both-rendered | 187 | 204 | 100.000 | 71.1459 | both-rendered | 100.000 | 71.1459 | 120/last v=100.000 a=100.0000 |
| NHL '94 (USA) (Beta) | both-rendered | 187 | 204 | 100.000 | 71.1459 | both-rendered | 100.000 | 71.1459 | 120/last v=100.000 a=100.0000 |
| NHL '97 (USA) (Beta) | both-rendered | 113 | 287 | 100.000 | 97.9332 | both-rendered | 100.000 | 69.6348 | 400/first-both-rendered v=100.000 a=69.6322 |
| NHL 95 (Europe) | both-rendered | 94 | 306 | 100.000 | 90.3284 | both-rendered | 100.000 | 73.8867 | 400/first-both-rendered v=100.000 a=73.8867 |
| NHL 95 (USA) | both-rendered | 111 | 289 | 100.000 | 90.4158 | both-rendered | 100.000 | 67.8403 | 400/first-both-rendered v=100.000 a=67.8403 |
| NHL 96 (Europe) | both-rendered | 95 | 305 | 100.000 | 79.3017 | both-rendered | 100.000 | 75.3096 | 400/first-both-rendered v=100.000 a=75.3096 |
| NHL 96 (USA) | both-rendered | 113 | 287 | 100.000 | 89.5407 | both-rendered | 100.000 | 69.6365 | 400/first-both-rendered v=100.000 a=69.6365 |
| NHL 97 (Europe) | both-rendered | 95 | 305 | 100.000 | 100.0000 | both-rendered | 100.000 | 75.3096 | 400/first-both-rendered v=100.000 a=75.3104 |
| NHL 97 (Europe) (Rev 1) | both-rendered | 95 | 305 | 100.000 | 100.0000 | both-rendered | 100.000 | 75.3096 | 400/first-both-rendered v=100.000 a=75.3104 |
| NHL 97 (USA) | both-rendered | 113 | 287 | 100.000 | 97.9332 | both-rendered | 100.000 | 69.6322 | 400/first-both-rendered v=100.000 a=69.6320 |
| NHL 97 (USA) (Rev 1) | both-rendered | 113 | 287 | 100.000 | 97.9332 | both-rendered | 100.000 | 69.6322 | 400/first-both-rendered v=100.000 a=69.6320 |
| NHL 98 (USA) | both-rendered | 123 | 277 | 100.000 | 70.6506 | both-rendered | 100.000 | 70.6517 | 120/last v=100.000 a=100.0000 |
| NHL Hockey '94 (Europe) | both-rendered | 167 | 166 | 100.000 | 100.0000 | both-rendered | 100.000 | 100.0000 | 120/last v=100.000 a=100.0000 |
| NHL Pro Hockey '94 (Japan) | both-rendered | 187 | 204 | 100.000 | 71.1459 | both-rendered | 100.000 | 71.1459 | 120/last v=100.000 a=100.0000 |
| NHL Stanley Cup (USA) (En,Fr) | both-rendered | 217 | 117 | 100.000 | 75.9237 | both-rendered | 100.000 | 75.9237 | 120/last v=100.000 a=100.0000 |
| Pilotwings (USA) | both-rendered | 146 | 254 | 100.000 | 100.0000 | both-rendered | 100.000 | 100.0000 | 120/last v=100.000 a=100.0000 |
| Secret of Mana (Europe) | both-rendered | 21 | 379 | 100.000 | 27.8693 | ours-never-rendered | null | 27.6361 | 120/last v=99.580 a=91.8215 |
| Secret of Mana (Europe) (Rev 1) | both-rendered | 21 | 379 | 100.000 | 27.8693 | ours-never-rendered | null | 27.6361 | 120/last v=99.580 a=91.8215 |
| Secret of Mana (France) | both-rendered | 21 | 379 | 100.000 | 100.0000 | ours-never-rendered | null | 27.7591 | 120/last v=99.580 a=91.8215 |
| Secret of Mana (France) (Rev 1) | both-rendered | 21 | 379 | 100.000 | 100.0000 | ours-never-rendered | null | 27.7591 | 120/last v=99.580 a=91.8215 |
| Secret of Mana (Germany) | both-rendered | 21 | 379 | 100.000 | 100.0000 | ours-never-rendered | null | 27.7591 | 120/last v=99.580 a=91.8215 |
| Secret of Mana (USA) | both-rendered | 25 | 375 | 100.000 | 67.3934 | ours-never-rendered | null | 65.7111 | 400/last v=99.135 a=65.7111 |
| Secret of Mana (USA) (Virtual Console) | both-rendered | 25 | 375 | 100.000 | 67.3934 | ours-never-rendered | null | 65.7111 | 400/last v=99.135 a=65.7111 |
| Secret of Mana (World) (De) (Collection of Mana) | both-rendered | 21 | 379 | 100.000 | 100.0000 | ours-never-rendered | null | 27.7591 | 120/last v=99.580 a=91.8215 |
| Secret of Mana (World) (Fr) (Rev 1) (Collection of Mana) | both-rendered | 21 | 379 | 100.000 | 100.0000 | ours-never-rendered | null | 27.7591 | 120/last v=99.580 a=91.8215 |
| Seiken Densetsu 2 (Japan) | both-rendered | 26 | 374 | 100.000 | 100.0000 | ours-never-rendered | null | 65.7111 | 120/last v=99.158 a=100.0000 |
| Seiken Densetsu 2 (Japan) (Rev 1) (Seiken Densetsu Collection) | both-rendered | 26 | 374 | 100.000 | 100.0000 | ours-never-rendered | null | 65.7111 | 120/last v=99.158 a=100.0000 |
| Seiken Densetsu 2 (Japan) (Rev 1) (Virtual Console) | both-rendered | 26 | 374 | 100.000 | 100.0000 | ours-never-rendered | null | 65.7111 | 120/last v=99.158 a=100.0000 |
| Star Fox (USA) | both-rendered | 193 | 207 | 100.000 | 83.3910 | both-rendered | 100.000 | 83.3910 | 120/last v=100.000 a=100.0000 |
| Star Ocean (Japan) | both-rendered | 83 | 303 | 100.000 | 100.0000 | both-rendered | 100.000 | 100.0000 | 120/last v=100.000 a=100.0000 |
| Street Fighter II Turbo (USA) | both-rendered | 19 | 346 | 100.000 | 82.8863 | both-rendered | 100.000 | 82.8863 | 120/last v=100.000 a=100.0000 |
| SuFami Turbo (Japan) | both-rendered | 84 | 292 | 100.000 | 100.0000 | both-rendered | 100.000 | 100.0000 | 120/last v=100.000 a=100.0000 |
| Sunset Riders (USA) | both-rendered | 138 | 262 | 100.000 | 100.0000 | both-rendered | 100.000 | 100.0000 | 120/last v=100.000 a=100.0000 |
| Super Castlevania IV (USA) | both-rendered | 364 | 36 | 100.000 | 100.0000 | both-rendered | 100.000 | 100.0000 | 120/last v=100.000 a=100.0000 |
| Super E.D.F. (Japan) (En) | both-rendered | 110 | 218 | 100.000 | 100.0000 | ours-never-rendered | null | 100.0000 | 120/last v=6.046 a=100.0000 |
| Super E.D.F. (Japan) (En) (Switch Online) | both-rendered | 110 | 218 | 100.000 | 100.0000 | ours-never-rendered | null | 100.0000 | 120/last v=6.046 a=100.0000 |
| Super Mario RPG - Legend of the Seven Stars (USA) | both-rendered | 31 | 351 | 100.000 | 100.0000 | both-rendered | 100.000 | 100.0000 | 120/last v=100.000 a=100.0000 |
| Super Mario World (USA) | both-rendered | 85 | 256 | 100.000 | 100.0000 | both-rendered | 100.000 | 100.0000 | 120/last v=100.000 a=100.0000 |
| Super Metroid (Japan, USA) (En,Ja) | both-rendered | 19 | 149 | 100.000 | 99.9970 | both-rendered | 100.000 | 99.9970 | 120/last v=100.000 a=100.0000 |
| Super Punch-Out!! (USA) | both-rendered | 7 | 237 | 100.000 | 99.7718 | both-rendered | 100.000 | 99.7718 | 120/last v=100.000 a=99.5401 |
| Top Gear (USA) | both-rendered | 197 | 203 | 99.203 | 100.0000 | both-rendered | 99.203 | 100.0000 | 120/last v=100.000 a=100.0000 |

### What moved

* **Video: 18 contents recovered, none lost.** The 12 Secret of Mana / Seiken
  Densetsu 2 contents, the 4 Earth Defense Force contents and the 2 Super E.D.F.
  contents (16 of them the ones the brief named) all go from
  `ours-never-rendered` to `both-rendered` at 100.000. Every row that was
  100.000 before is still 100.000 - all five Jungle Book rows and every NHL row -
  and the known sub-100 rows did not move at all (Donkey Kong Country 99.904,
  Mega Man X2 89.458 without CX4 firmware, Top Gear 99.203).
* **Audio: 19 contents up by more than a point, one down by 0.0011.** The
  downward move is NHL 98 (USA) 70.6517 -> 70.6506. It is deterministic - two
  runs of the fixed binary are byte-identical and two runs of the pre-fix binary
  are byte-identical - and the stream really does change (316,426 of 1,705,632
  bytes), so it is a rounding-level change inside a stream that sits ~29% away
  from ares either way, not a matching stream that this broke.
* **Everything else is byte-for-byte unchanged.** That includes the two
  APU-heavy titles that never read the DMA registers: Chrono Trigger (USA) and
  Star Ocean (Japan) produce identical instruction counts, identical cycle
  counts, identical S-SMP RAM and a bit-identical f32 stream on both trees.

### What this is not

* The write-back is **modelled on ares** (`ares/sfc/cpu/dma.cpp`,
  `CPU::Channel::dmaRun`), not on a hardware capture. No logic-analyser capture
  of `A1Tx`/`DASx` across a transfer backs it; ares is the oracle for every
  number above. The MiSTer RTL is the next reference if one is wanted.
* `compatibility/accuracy-snes.jsonl` is deliberately untouched. The ledger
  column above is the committed row and is often a different metric
  (120/last against 400/first-both-rendered), which is why the before/after
  columns are both re-measured rather than compared to the ledger alone.
* NHL 97 audio is 97.9332, not 100: 8,835 samples (2.07%) still differ from ares
  inside the 2.38 s upload seam. Quote it as "much closer", not as a match.

## SNES DMA read-back re-score: the 18 recovered contents are 100.000, ledger updated (2026-12-11)

`9e482c8b` (merged as `b0aed17f`) publishes the advanced source address and
drained transfer size of a finished general-purpose DMA back into
`$43x2-$43x6`, so a title that reads `A1T`/`DAS` after a transfer sees the
end state ares reports instead of the programmed values. The sweep section
above recorded 18 contents moving from `ours-never-rendered` to 100.000 but
left `compatibility/accuracy-snes.jsonl` untouched. This section records the
re-score of exactly those 18 contents from a fresh measurement on the fixed
tree.

### Method

- The 18 contents named by that sweep: 12 Secret of Mana / Seiken Densetsu 2,
  4 Earth Defense Force, 2 Super E.D.F. ROMs from the local No-Intro set.
- 400 frames on both engines at the same frame index,
  `UNKO_ACC_FRAME_RULE=first-both-rendered`, no scripted input, `ARES_REGION`
  pinned by the runner, the repaired `ares-capture.sh` / `ares_capture.py`
  validation active.
- One sequential `run.py` process, `nice -n 19`, `TMPDIR=/var/tmp`, a private
  temp ledger and scratch directory. The measurement is Python plus the
  existing release `snes-info` example; every cargo command went through
  `tools/memrun.sh`.
- All 18 returned `status: ok`, `content_class: both-rendered`,
  `video_pct: 100.000`. Selected frames 21-117; co-rendered frames 218-379.
  Nothing failed to reproduce.

### Result

"Ledger" is the committed row before this change. Two Earth Defense Force rows
were already 100.000 as blank-equal frames (`uniform: equal`); this run finds
content on both sides and records `uniform: no`.

| content | region | selected | co | video ledger -> new | audio ledger -> new | frames |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| Secret of Mana (Europe) | PAL | 21 | 379 | 99.580 -> 100.000 | 91.8215 -> 27.8693 | 120 -> 400 |
| Secret of Mana (Europe) (Rev 1) | PAL | 21 | 379 | 99.580 -> 100.000 | 91.8215 -> 27.8693 | 120 -> 400 |
| Secret of Mana (France) | PAL | 21 | 379 | 99.580 -> 100.000 | 91.8215 -> 100.0000 | 120 -> 400 |
| Secret of Mana (France) (Rev 1) | PAL | 21 | 379 | 99.580 -> 100.000 | 91.8215 -> 100.0000 | 120 -> 400 |
| Secret of Mana (Germany) | PAL | 21 | 379 | 99.580 -> 100.000 | 91.8215 -> 100.0000 | 120 -> 400 |
| Secret of Mana (USA) | NTSC | 25 | 375 | 99.135 -> 100.000 | 65.7111 -> 67.3934 | 400 -> 400 |
| Secret of Mana (USA) (Virtual Console) | NTSC | 25 | 375 | 99.135 -> 100.000 | 65.7111 -> 67.3934 | 400 -> 400 |
| Secret of Mana (World) (De) (Collection of Mana) | PAL | 21 | 379 | 99.580 -> 100.000 | 91.8215 -> 100.0000 | 120 -> 400 |
| Secret of Mana (World) (Fr) (Rev 1) (Collection of Mana) | PAL | 21 | 379 | 99.580 -> 100.000 | 91.8215 -> 100.0000 | 120 -> 400 |
| Seiken Densetsu 2 (Japan) | NTSC | 26 | 374 | 99.158 -> 100.000 | 100.0000 -> 100.0000 | 120 -> 400 |
| Seiken Densetsu 2 (Japan) (Rev 1) (Seiken Densetsu Collection) | NTSC | 26 | 374 | 99.158 -> 100.000 | 100.0000 -> 100.0000 | 120 -> 400 |
| Seiken Densetsu 2 (Japan) (Rev 1) (Virtual Console) | NTSC | 26 | 374 | 99.158 -> 100.000 | 100.0000 -> 100.0000 | 120 -> 400 |
| Earth Defense Force (Europe) | PAL | 99 | 218 | 4.051 -> 100.000 | 100.0000 -> 100.0000 | 120 -> 400 |
| Earth Defense Force (USA) | NTSC | 117 | 218 | 100.000 (blank-equal) -> 100.000 | 100.0000 -> 100.0000 | 400 -> 400 |
| Earth Defense Force (USA) (Beta) | NTSC | 110 | 218 | 6.046 -> 100.000 | 100.0000 -> 100.0000 | 120 -> 400 |
| Earth Defense Force (USA, Europe) (Switch Online) | NTSC | 117 | 218 | 100.000 (blank-equal) -> 100.000 | 100.0000 -> 100.0000 | 400 -> 400 |
| Super E.D.F. (Japan) (En) | NTSC | 110 | 218 | 6.046 -> 100.000 | 100.0000 -> 100.0000 | 120 -> 400 |
| Super E.D.F. (Japan) (En) (Switch Online) | NTSC | 110 | 218 | 6.046 -> 100.000 | 100.0000 -> 100.0000 | 120 -> 400 |

### Audio and frame basis

`audio_pct` is the whole-run S-DSP comparison, so it is not carried across
from the older rows. Most rows are 100.0000. Four are not audio parity:
Secret of Mana (Europe) and (Rev 1) are 27.8693 at 400 frames (they were
91.8215 at 120 frames), and Secret of Mana (USA) and (Virtual Console) are
67.3934. The Europe drop is a capture-length property of an already-misaligned
stream, not a video regression; none of the four should be quoted as an audio
match.

Fourteen rows move from a 120-frame to a 400-frame basis; the four already at
400 are Secret of Mana (USA), (USA) (Virtual Console), Earth Defense Force
(USA) and Earth Defense Force (USA, Europe) (Switch Online). `tested` is
2026-12-11 for all 18.

### Ledger and counts

Eighteen rows changed in place: measurement fields and `tested` only,
identity (`sha256`, `title`) and field order unchanged. `git diff --numstat`
is 18 insertions and 18 deletions, and no other row moved.

| count, from the file | before | after |
| --- | ---: | ---: |
| below-100 rows, scored | 322 | 306 |
| below-100 unique contents, scored | 316 | 300 |
| below-100 rows, counting the five `uniform: excluded` blanks | 327 | 311 |
| below-100 unique contents, counting those five blanks | 321 | 305 |

Sixteen of the 18 were below 100 before and leave the count. The two Earth
Defense Force rows already scored 100.000 as blank-equal frames, so they were
not in the below-100 population; they are now content agreement but do not
move the count. The five `uniform: excluded` blanks are unchanged.

All 18 selected frames are 256x224 progressive with `reduced_frames: 0`.

### Gates

- `python3 -m unittest discover -s tools/snes-accuracy -p 'test_*.py'` -
  176 tests, OK.
- `python3 -m unittest discover -s tools/snes-oracle -p 'test_*.py'` -
  191 tests, OK.
- `tools/memrun.sh cargo run -q -p xtask -- review --fast` - clean: fmt,
  clippy, cargo-deny, cargo-audit, markdownlint, actionlint, typos, ruff and
  shellcheck ok; semgrep skipped by `--fast`.

No Rust changed, so the build and test gates are not evidence for this
re-score; the measurable claim is the capture plus those scripts.

### Reproduce

```sh
TMPDIR=/var/tmp UNKO_ACC_TMP="$WORK/tmp" \
  UNKO_MANIFEST="$WORK/manifest.jsonl" \
  UNKO_ACC_LEDGER="$WORK/ledger.jsonl" \
  UNKO_ACC_FRAME_RULE=first-both-rendered UNKO_ACC_FRAMES=400 \
  nice -n 19 python3 tools/snes-accuracy/run.py
```

`$WORK` on `/var/home` or `/var/tmp`, not `/tmp`. The manifest is the 18
titles with their No-Intro `.zip` paths.

## SNES: GSU-2 ROM banks were addressed with the LoROM 32 KiB stride (2026-12-11)

Yoshi's Island / Super Mario World 2 (all 9 contents) rendered one colour for
400 frames while ares rendered from frame 77. The S-CPU sat in the SPC upload
loop at `$00:8440`/`$00:8443` with `brightness=15`. `Star Fox (USA)`, also
GSU, was already 100.000.

### First divergence

Matched power-on PC traces, frames 0-40 (ours 534,322 instructions, ares
548,623 after dropping one power-on entry). `diff-pc-trace.py --key pc` first
diverges at canonical 1031 and re-syncs (36 ares instructions skipped, 32
matched): the APU poll loop's iteration count, the phase difference the tool is
designed to ignore. `--key pc+registers` puts the first data divergence at
canonical 222 / raw line 223, at `$00:845E` (`LDA [$00],Y`, 16-bit):

    ours  a=BD30 x=0004
    ares  a=0042 x=0004

There is no re-sync within 512 canonical instructions. Both cores hold the same
long pointer, `$50:0342` (built by the boot routine at `$841F` from the table
at `$84AB`). The word read is the SPC upload block length: `$BD30` (48,432
words) instead of `$42` (66 words), so the S-CPU spins in the upload loop and
never reaches the point where it enables rendering.

### The mapping

ares' SuperFX board definition (`ares/System/Super Famicom/boards.bml`):

    map address=00-3f,80-bf:8000-ffff mask=0x8000
    map address=40-5f,c0-df:0000-ffff

`sfc/memory/memory.cpp` folds the second map into the image with `mirror`, so
`$50:0342` is file offset `0x10_0342` of the 2 MiB ROM. unko's `raw_map`
(`Mapping::LoRom`, banks `$40-$7D`, `offset < 0x8000`) used
`(bank & 0x7F) << 15`, i.e. `0x28_0342` folded to `0x08_0342`. The bytes show
it directly:

    ROM 0x08_0342 = 30 BD   (unko read BD30)
    ROM 0x10_0342 = 42 00   (ares read 0042)

Star Fox is 1 MiB and never needs the GSU-2 second-MiB window; Yoshi's Island is
2 MiB (cartridge type `$15`).

### Fix

`Cartridge::map` (`crates/unko-snes/src/rom.rs`) now maps `$40-$5F` and
`$C0-$DF` linearly for a cartridge whose header declares SuperFX
(`has_superfx`: types `$13-$15`), folding the whole address into the image;
`raw_map` still handles the first-MiB LoROM window and every other layout.
Regression test `maps_superfx_linear_rom_window` fails before the change with
`read(0x50_0342) = 0xBD` and passes after with `0x42`; a non-GSU 2 MiB LoROM
still uses the old stride.

### Verification

41-frame re-run: `diff-pc-trace.py` reports the canonical streams agree for
307,129 instructions under both `--key pc` and `--key pc+registers`, with only
ares continuing (our capture ends 13 instructions earlier); the first loaded
word is `$0042`.

400 frames, `first-both-rendered`, temp ledger (the committed
`compatibility/accuracy-snes.jsonl` was not edited):

| title | selected frame | video |
| --- | --- | --- |
| Super Mario World 2 - Yoshi's Island (USA) | 77 | 100.000 |
| Star Fox (USA) | 193 | 100.000 |
| Jungle Book, The (USA) | 51 | 100.000 |
| NHL 97 (USA) | 113 | 100.000 |
| Secret of Mana (USA) | 25 | 100.000 |

Yoshi's Island is `both-rendered` from frame 77 (ares' first rendered frame),
with 232 co-rendered frames. It renders 233 frames against ares' 306, so a later
scene still differs in how long it stays non-uniform; that is not part of this
defect.

### The next window, measured

Banks `$20-$3F:$8000-$FFFF` are ROM in unko but unmapped on ares' GSU boards.
That mapping was left unchanged. Neither title reads the window at 41 or 400
frames (env-gated read counter, removed after the measurement), so it is not the
next defect waiting in these two titles.

### Gates

- `tools/memrun.sh cargo fmt --all --check` - exit 0
- `tools/memrun.sh cargo clippy -p unko-snes --all-targets -- -D warnings` - exit 0
- `tools/memrun.sh cargo test -p unko-snes` - exit 0 (278 lib + 40 + 18 + 17 + 1 + 1 + 8)
- `python3 -m unittest discover -s tools/snes-oracle -p 'test_*.py'` - 191 tests, OK
- `python3 -m unittest discover -s tools/snes-accuracy -p 'test_*.py'` - 176 tests, OK
- `tools/memrun.sh cargo run -q -p xtask -- review --fast` - clean


## SNES GSU re-score: all 10 below-100 Yoshi's Island contents reach 100.000 (2026-12-11)

`70f80bf0` (merged as `9b3d002b`) maps the SuperFX GSU-2 ROM banks `$40-$5F`
and `$C0-$DF` linearly, so Yoshi's Island leaves its SPC upload loop and renders
from frame 77. The committed ledger still held the pre-fix scores for the whole
GSU family. This pass re-measures every below-100 Yoshi's Island / Super Mario
World 2 content at 400 frames with `UNKO_ACC_FRAME_RULE=first-both-rendered`,
plus `Star Fox (USA)` and `Star Fox (Japan)` as controls.

The file holds **ten** `video_pct < 100` contents in this family, not the nine
the 2026-12-10 classification prose quoted; the classification table itself
lists the same ten (six Japan, two USA, two Europe Rev 1/Rev 2). All ten were
measured and all ten recovered.

### Measurement

Every content is `both-rendered` at the first co-rendered frame and scores
**100.000%** on the native index stream. Audio is the whole-run S-DSP
comparison and is 100.0000 for all ten.

| content | region | frames | selected | co-rendered | ours rendered | ares rendered | video | audio | previous ledger (video / audio @ frames) |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | --- |
| Super Mario - Yoshi Island (Japan) | NTSC | 400 | 77 | 232 | 233 | 306 | 100.000 | 100.000 | 99.475 / 76.2413 @120 |
| Super Mario - Yoshi Island (Japan) (Beta) | NTSC | 400 | 77 | 232 | 233 | 306 | 100.000 | 100.000 | 99.475 / 76.2413 @120 |
| Super Mario - Yoshi Island (Japan) (Rev 1) | NTSC | 400 | 77 | 232 | 233 | 306 | 100.000 | 100.000 | 99.475 / 76.2413 @120 |
| Super Mario - Yoshi Island (Japan) (Rev 1) (Sample) | NTSC | 400 | 77 | 232 | 233 | 306 | 100.000 | 100.000 | 99.475 / 76.2413 @120 |
| Super Mario - Yoshi Island (Japan) (Rev 2) | NTSC | 400 | 77 | 232 | 233 | 306 | 100.000 | 100.000 | 99.475 / 76.2413 @120 |
| Super Mario - Yoshi Island (Japan) (Rev 2) (Sample) | NTSC | 400 | 77 | 232 | 233 | 306 | 100.000 | 100.000 | 99.475 / 76.2413 @120 |
| Super Mario World 2 - Yoshi's Island (USA) | NTSC | 400 | 77 | 232 | 233 | 306 | 100.000 | 100.000 | 50.164 / 88.6383 @400 |
| Super Mario World 2 - Yoshi's Island (USA) (Rev 1) | NTSC | 400 | 77 | 232 | 233 | 306 | 100.000 | 100.000 | 50.164 / 88.6383 @400 |
| Super Mario World 2 - Yoshi's Island (Europe) (En,Fr,De) (Rev 1) | PAL | 400 | 63 | 329 | 329 | 329 | 100.000 | 100.000 | 99.475 / 80.2954 @120 |
| Super Mario World 2 - Yoshi's Island (Europe) (En,Fr,De) (Rev 2) | PAL | 400 | 63 | 329 | 329 | 329 | 100.000 | 100.000 | 99.475 / 80.2954 @120 |

The six Japan and two USA contents also report 19 hi-res frames
(`unsupported_frames: 19`, `hires_frames: 19`); none is scored, and the
selected frame is the progressive 256x224 window the comparator uses. The two
Europe Rev 1/Rev 2 contents report zero unsupported frames.

### Controls

`Star Fox (USA)` and `Star Fox (Japan)` were re-measured in the same run and
stay at **100.000 video**, so they do not enter the below-100 population and
their ledger rows are untouched.

| control | region | frames | selected | co-rendered | video | audio @400 | ledger row (not edited) |
| --- | --- | ---: | ---: | ---: | ---: | ---: | --- |
| Star Fox (USA) | NTSC | 400 | 193 | 207 | 100.000 | 83.3910 | 120 frames, 100.000 / 100.0000 |
| Star Fox (Japan) | NTSC | 400 | 193 | 207 | 100.000 | 83.3446 | 120 frames, 100.000 / 100.0000 |

The 400-frame audio figure is a whole-run comparison; the unchanged 120-frame
rows keep their own 100.0000. The control claim is the video score, which did
not move.

The Europe base content (`Super Mario World 2 - Yoshi's Island (Europe)
(En,Fr,De)`) was measured as context: both-rendered at frame 262, 100.000 video
and 100.000 audio at 400 frames. Its ledger row is video 100.000 / audio
80.2954 at 120 frames, so it is not in the `video_pct < 100` population and the
row was left alone.

### Ledger and counts

Ten rows changed in place: measurement fields and `tested` only, identity
(`sha256`, `title`) and field order unchanged. `git diff --numstat` is 10
insertions and 10 deletions, and no other row moved. Eight rows move from a
120-frame to a 400-frame basis; the two USA rows were already at 400 and keep
it. `tested` is 2026-12-11 for all ten.

| count, from the file | before | after |
| --- | ---: | ---: |
| below-100 rows, scored | 306 | 296 |
| below-100 unique contents, scored | 300 | 290 |
| below-100 rows, counting the five `uniform: excluded` blanks | 311 | 301 |
| below-100 unique contents, counting those five blanks | 305 | 295 |

The ten recovered rows leave the count; the five `uniform: excluded` blanks are
unchanged.

### Gates

- `python3 -m unittest discover -s tools/snes-accuracy -p 'test_*.py'` -
  176 tests, OK.
- `python3 -m unittest discover -s tools/snes-oracle -p 'test_*.py'` -
  191 tests, OK.
- `tools/memrun.sh cargo run -q -p xtask -- review --fast` - clean.

No Rust changed, so the cargo build and test gates are not evidence for this
re-score; the measurable claim is the capture plus those scripts.

### Reproduce

```sh
TMPDIR=/var/tmp UNKO_ACC_TMP="$WORK/tmp" \
  UNKO_MANIFEST="$WORK/manifest.jsonl" \
  UNKO_ACC_LEDGER="$WORK/ledger.jsonl" \
  UNKO_ACC_FRAME_RULE=first-both-rendered UNKO_ACC_FRAMES=400 \
  nice -n 19 python3 tools/snes-accuracy/run.py
```

`$WORK` on `/var/home` or `/var/tmp`, not `/tmp`. The manifest is the thirteen
titles in the tables above with their No-Intro `.zip` paths.

## SNES tail re-classified after the five fixes (2026-12-11, evening)

The classification at 2026-12-10 described 302 progressive below-100 contents. Five emulator defects were fixed
after it (two DMA, the HiROM save-RAM window, the SuperFX linear ROM window, the NMI hold model), so the
population was re-classified rather than assumed. Method unchanged: 400 frames, `first-both-rendered`, eight
shards, `run.py` against `main` at `cba2b2e5`. 290 unique contents, 282 captured.

### Distribution

| class | contents | share |
| --- | ---: | ---: |
| both-rendered | 235 | 81.0% |
| ours-never-rendered | 34 | 11.7% |
| error | 9 | 3.1% |
| ares-never-rendered | 7 | 2.4% |
| hires-unsupported | 5 | 1.7% |
| total | 290 | 100% |

`ours-never-rendered` fell from 73 to 34 across the five fixes. That is the clearest measure of what the
day's emulator work actually bought: half of the family that used to draw nothing now renders.

### Score bands for the 235 both-rendered

| band at the first co-rendered frame | contents |
| --- | ---: |
| 100.000 | 129 |
| 99-100 | 27 |
| 90-99 | 25 |
| below 90 | 54 |

**129 of 235 already agree exactly.** These are not rendering failures: their ledger rows were measured at 120
frames under the last-frame rule, and the comparable-frame rule at 400 frames finds a frame where both engines
agree exactly. Re-scoring them is a measurement pass of roughly 40-55 CPU-minutes, not emulator work, and it
would move the below-100 count further than any single defect found today.

### The 34 ours-never-rendered

22 are non-retail (beta, prototype, demo, sample, competition cart, unlicensed, aftermarket). 12 are retail:

| content | ares rendered frames |
| --- | ---: |
| Michael Andretti's Indy Car Challenge (Japan) | 284 |
| Ultima VI - Itsuwari no Yogensha (Japan) | 299 |
| Young Merlin (Europe) / (USA) | 295 / 276 |
| Romance of the Three Kingdoms II (USA) | 306 |
| Super Sangokushi II (Japan) / (Rev 1) | 306 / 306 |
| Nosferatu (Japan) | 269 |
| Stunt Race FX (USA) (Rev 1) | 271 |
| Wild Trax (Japan) (En) (Rev 1) | 272 |
| Planet's Champ TG 3000, The (Japan) | 235 |
| Top Gear 3000 (Europe) | 343 |

`Young Merlin` and `Stunt Race FX` are SuperFX titles and `Wild Trax` is Star Fox's Japanese release, so the
GSU linear-window fix did not cover them - either they need a second mapping (the `$20-$3F:$8000-$FFFF` window
that was measured as unused by Yoshi's Island and Star Fox but not by these) or they fail for another reason.
That is the next family to trace, and it is bounded at four contents.

### ares-never-rendered: unchanged

The same seven contents, still blank in ares while unko renders 295-386 frames. Two (Ardy Lightfoot, Wondrous
Magic) were frame-budget artefacts at 400 frames and render later; the other five produce one video hash over
3000 frames and are genuine ares-side gaps. Nothing here is an unko failure.

### hires-unsupported: 5

Derby Stallion 96, Porky Pig's Haunted Holiday (Beta 2), Adventures of the Rocketeer, Doom (USA), Super
Adventure Island II (Beta). The metric cannot score hi-res output, so these are unscored rather than failed.

### Errors: 9

Five `Tecmo Super NBA Basketball` contents abort the ares capture (`incomplete ares capture`), which the
repaired harness now reports instead of scoring a short capture. Four stop early in unko: Mr. Bloopy (383 and
392 frames), Madden NFL '94 Europe (393), Nova the Squirrel 2 (398) - each a handful of frames short of 400, so
either the game halts or our frame accounting is one step behind at the end of a run.

### What to do next, in order

1. Re-score the 129 exact-agreement contents. Measurement only, no emulator change, the largest single move
   available.
2. Trace the four SuperFX contents in the 34 (`Young Merlin` x2, `Stunt Race FX`, `Wild Trax`) against the
   `$20-$3F:$8000-$FFFF` window that Yoshi's Island and Star Fox were measured not to use.
3. Leave the 22 non-retail contents until last: betas and protos have unusual headers and DMA patterns, and the
   ledger's regions policy already marks them ignored.

### Reproduce

    for i in 0 1 2 3 4 5 6 7; do
      mkdir -p /var/tmp/reclass/run-$i && chmod 700 /var/tmp/reclass/run-$i
      env TMPDIR=/var/tmp XDG_RUNTIME_DIR=/var/tmp/reclass/run-$i \
          UNKO_MANIFEST=/var/tmp/reclass/manifest-$i.jsonl \
          UNKO_ACC_LEDGER=/var/tmp/reclass/ledger-$i.jsonl \
          UNKO_ACC_FRAME_RULE=first-both-rendered UNKO_ACC_FRAMES=400 \
          nice -n 19 python3 tools/snes-accuracy/run.py &
    done; wait

`XDG_RUNTIME_DIR` must exist and be mode 700: ares' headless backend aborts otherwise, and overriding `HOME`
breaks it too. Both cost a full wasted pass before this was found.

## SNES stale rows re-scored: 132 rows move to 100.000 without touching the emulator (2026-12-11, night)

The re-classification above found 129 of the 235 both-rendered contents agreeing **exactly** at the first
co-rendered frame while their ledger rows still held a below-100 score. Those rows were measured at 120 frames
under the last-frame rule; the comparable-frame rule at 400 frames finds a frame where both engines match
precisely. This pass re-scored them from the same measurements, in place.

| count | before | after |
| --- | ---: | ---: |
| below-100 rows, scored | 296 | 164 |
| below-100 unique contents, scored | 290 | 161 |
| below-100 rows, counting the five `uniform: excluded` blanks | 301 | 169 |
| below-100 unique contents, counting those five | 295 | 166 |
| rows at exactly 100.000 | 3,973 | 4,105 |

132 rows changed (129 unique contents; three contents have two rows). Identity (`sha256`, `title`, `oracle`,
`region`) is unchanged on every row, no video score moved down, and the total row count is unchanged at 4,317.

Audio is re-measured on the same 400-frame whole-run basis, so it moves independently of video and in both
directions - for example `2048 (World) (Aftermarket) (Unl)` goes 61.422 -> 100.000 video and 93.4784 -> 63.1985
audio. That is a basis change from 120 frames, not a regression, and it is why audio should not be quoted from
this pass as an improvement.

None of this is emulator work. It is the ledger catching up with the measurement rule the campaign adopted
earlier today, and it moves the headline further than any single defect fixed in the same period.

## The four remaining SuperFX retail titles: two defects, neither of them the GSU (2026-12-11, night)

`Young Merlin` (Europe, USA), `Stunt Race FX (USA) (Rev 1)` and `Wild Trax (Japan) (En) (Rev 1)` still render
nothing while ares renders 271-295 frames. Traced `Stunt Race FX` with `diff-pc-trace.py` against ares.

### Correction: the "APU handshake stall" was my capture, not the emulator

unko collapses to 194 canonical instructions and then spins for ~13 M clocks; ares runs 508,469. The first
canonical divergence is a loop ares leaves immediately:

    04:D72C  EC 40 21   CPX $2140    ; wait for $2140/$2141 to read $BBAA
    04:D72F  D0 FB      BNE $D72C
    04:D731  A9 CC      LDA #$CC     ; ares reaches here at canonical 193

`X` is `$BBAA`, so the loop waits for the S-SMP to echo `$AA`/`$BB` on the APU ports. unko's ports are all
zero after 41 frames (`cpu<-apu [00,00,00,00] apu<-cpu [00,00,00,00]`) and its S-SMP is at `PC=$ACBB`, far from
the IPL at `$0200`. ares' ports already hold the echo. That is an APU/IPL observation, and it is **not** the
GSU.

### A real defect found on the way: cartridge type `$1A` is not recognised as SuperFX

    content                          mode   type   rom    has_superfx()?
    Star Fox (USA)                   0x20   0x13   1 MiB  yes  (works, 100.000)
    Super Mario World 2 - Yoshi     0x20   0x15   2 MiB  yes  (fixed today)
    Stunt Race FX (USA) (Rev 1)      0x20   0x1A   1 MiB  NO
    Wild Trax (Japan) (En) (Rev 1)   0x20   0x1A   1 MiB  NO

`RomHeader::has_superfx` matches `0x13..=0x15`. Type `$1A` is the GSU-1 board type used by the Star Fox-era
SuperFX carts, so for `Stunt Race FX` and `Wild Trax` unko attaches no GSU and does not apply the linear ROM
window fixed earlier today. Whatever else is wrong with these titles, that is wrong on its own.

`Young Merlin` is a separate puzzle: its LoROM header reads `mode=0x30 type=0x00 rom=0x0b`, which is not a
SuperFX declaration at all. Either its header sits at a different offset or the image is unusual; that has to be
established before claiming anything about it.

### What is not established

- Whether recognising `$1A` makes `Stunt Race FX` or `Wild Trax` render. The observed spin is an APU wait, so
  the GSU gap may be a second defect behind the first, or may be unrelated to the render failure.
- Whether the APU-port state at `$04:D72C` is an IPL timing difference or a real port bug. `Secret of Mana`
  now passes the same class of handshake, so the port path itself works; what differs here is the initial
  state at the moment the game checks it.
- Nothing about `Young Merlin` until its header is resolved.

### Next, in order

1. Add `$1A` to `has_superfx` with a test that fails before and passes after, and confirm it does not disturb
   `Star Fox` (0x13) or `Yoshi's Island` (0x15). This is a one-line change in `crates/unko-snes/src/rom.rs`.
   **Done:** `has_superfx` now accepts `$1A` and `cartridge_type_name` names it. The test fails before
   (`type $1A declares a SuperFX coprocessor`) and passes after; the crate suite is green. **It is the
   blocker**: `Stunt Race FX (USA) (Rev 1)` and `Wild Trax (Japan) (En) (Rev 1)` both render from frame 75
   at 100.000 at 400 frames, with `Star Fox` and `Yoshi's Island` unchanged as controls. Only two
   cartridges in the whole 4,435-image set declare `$1A`, so nothing else can be affected.

   An earlier note in this section claimed the fix did not unblock the titles. That was wrong, and the
   reason matters: the check ran `snes-info <rom>` by hand, but the harness invokes
   `snes-info <rom> [ipl.rom]`. Without the IPL the S-SMP never boots, so that capture had no APU at all -
   26,206 port events, every one a CPU read and not one S-SMP write. The "APU handshake stall" diagnosed
   from it was an artefact of the missing argument, not a property of the emulator.
2. Re-run the 41-frame diff for `Stunt Race FX` **with the IPL argument**. Done: the divergence is gone
   and the title renders.
3. Resolve the `Young Merlin` header before treating it as the same family. Both Europe and USA still
   report `ours-never-rendered` at 400 frames after the `$1A` fix, and their LoROM header reads
   `mode=0x30 type=0x00`, which declares no coprocessor at all.

## Young Merlin: the header is accurate, and the CPU stream matches ares (2026-12-11, night)

An earlier version of this section claimed the cartridge header lies about a SuperFX coprocessor and that a
digest table was needed to detect it. Both parts were wrong, and the correction is recorded here rather than
quietly replaced.

The header is genuine and accurate: `YOUNG MERLIN`, mode `$30` (FastROM LoROM), type `$00` (ROM only), ROM
code `$0B` (2 MiB), SRAM code `$00`, and a valid checksum pair (`$7664`/`$899B`). The ares database agrees
with it: board `SHVC-1A0N-(01,02,10,20,30)`, one 2 MiB program ROM, no save RAM, and no `processor
architecture=GSU` entry. `Young Merlin` is not a SuperFX title at all, so neither `has_superfx` nor a board
database is the problem, and the digest-table decision is moot for this title.

What the trace does show, with the IPL argument this time:

    canonical ours  223302 instructions (650858 raw)
    canonical ares  231514 instructions (665147 raw)
    result          canonical streams agree for 223302, then one side ends
    resync          not applicable: one stream is a strict prefix of the other

unko executes exactly the same instruction sequence as ares for the whole 41-frame window and simply runs out
of instructions first, because it completes fewer per frame (650858 against 665147). So the defect is not a
path divergence: it is either timing, or the PPU side of the same writes. At frame 41 unko reports
`brightness=0`, `nmi_count=0`, `irq_count=0` and `nonzero_pixels=0`, while ares frame hashes begin varying
from about frame 34 - ares is rendering and unko is not, with identical CPU code.

The next question is therefore narrow: given the same register writes, why does unko end at brightness 0 with
no interrupts taken? Compare the INIDISP writes and the vblank/NMI path between the two cores at the frame
where ares first renders, rather than the instruction stream, which is already known to match.

Two contents are blocked on this and both are retail.

### Instrumented follow-up: the stack byte differs at a PLP

Neither trace recorded `S` or `P`, so both were added to the S-CPU trace on each side - `s=` and `p=` after
`y=` in `snes-info`, and the same two fields in the local ares `ARES_PC_TRACE` hook - and
`diff-pc-trace.py` now accepts them as an optional suffix. With them, the divergence is one instruction wide:

    733475  80:AF75  PLP   ours s=00EF p=02   ares s=00EF p=02
    733476  80:AF76  PLB   ours s=00F0 p=00   ares s=00F0 p=20   <- P differs
    733478  80:AF78  PLA   ours s=00F3 p=02   ares s=00F3 p=20
    733479  80:AF79  RTS   ours s=00F5 p=02   ares s=00F4 p=20   <- S differs

`PLP` at `$80:AF75` pulls a byte and `set_p` applies it; unko ends with `M=0` (16-bit A) and ares with
`M=1`. Because `S` matches up to that instruction, both pull from the same address, so the byte in work RAM
at `$00:00F0` differs between the two runs. The following `PLA` then pops two bytes in unko and one in ares,
`S` drifts by one, and the `RTS` returns to `$80:0001` instead of the caller.

The routine is a 64 KiB WRAM clear (`STA $2000,X` with `DB=$7E`), which wraps through `$7E:0000-$7E:1FFE`
for the top of X - the same 8 KiB that bank `$00` mirrors as the stack page. That is the next thing to
watch: a write watch on `$00:00F0` around this point, on both cores, to see which one writes the wrong byte
and when. unko `WRAM_WATCH` is the obvious hook but it is known-broken (its clock and PC fields are dead
because `cx4::debug_clock_needed()` does not include it, and the `$2180` port path bypasses `watch_wram`), so
fixing that hook is the first step.

### The watch, and a difference that needs a decision

`WRAM_WATCH` now works: it was gated behind a CX4 logging variable for its clock and PC, and the `$2180` port
path bypassed it. Both are fixed (`debug_clock_needed` includes `WRAM_WATCH`, a dedicated `WATCH_PC` is stored
once per instruction only while the watch is on, and `write_wram_port` calls `watch_wram`), and the log now
reports a real clock and PC.

Watching `$00:00F0` on both cores, 120 frames:

    unko  32565446  $00:00F0 v=20 pc=80AF61   PHP pushes the entry P
          34997906  $7E:00F0 v=00 pc=80AF6E   the clear loop overwrites it
          35339378  $00:00F0 v=84 pc=7080DC   execution has gone into garbage

    ares  32565446  addr=0000f0 v=20 pc=80af62   same push
          (no write from 80AF6E)
          35334008  addr=0000f0 v=00 pc=80af7d   only after the routine returns

The clear loop is `STA $2000,X` with `DB=$7E` and `X` running 0 to `$FFFE`. At `X=$E0F0` the 16-bit offset
overflows. unko wraps it within the bank - `$7E:0000-$7E:1FFE`, which is the same 8 KiB that bank `$00`
mirrors as the stack page - and destroys the byte `PLP` needs. ares adds into the 24-bit address instead, so
the write lands at `$7F:0000-$7F:1FFE` and the stack page survives.

This is not a bug to patch on either side yet. On the 65816 the effective address for absolute,X is the
16-bit sum of the operand and X with the bank from DB, which is unko behaviour - and if that is right, the
loop would clobber the stack page on real hardware too, which cannot be how a shipping game behaves. Either
ares is modelling something about this board that is not in the CPU (a WRAM mirroring detail), or the
disassembly reading above is incomplete. That has to be settled from documentation or a hardware capture
before either core is changed; changing unko to match ares here would be fitting the emulator to the oracle.

## Absolute indexed addressing carries into the next bank (2026-12-11, night)

The Young Merlin question above is settled by documentation, and unko was wrong. The SFC wiki
*Instruction Wrapping* page states, for `a,X`: "Adding X may carry into the next bank. Word reads in native
mode will carry into the next bank." The `gilligan/snesdev` `docs/65816.txt` says the same in more words:
where a 6502 would wrap into zero page, the 65816 accesses the next bank.

That is the opposite of what this note argued earlier, and the error was mine: I applied the 6502 rule to a
65816. ares was right, and the 64 KiB clear at `$7E:2000` really does spill into `$7F` on hardware, which is
why its stack page survives.

unko computed `base.wrapping_add(index)` as a `u16` in all three `a,X`/`a,Y` paths (two reads and the write)
and let `read_bank`/`write_bank` OR the bank back in, discarding the carry. `bank_indexed` now adds in 24 bits
without masking, and `read_indexed16` carries the high byte of a word read into the next bank.

Result: `Young Merlin (USA)` and `(Europe)` render from frames 101 and 84, at 81.08 and 48.10 rather than
never rendering at all. The four controls (`Stunt Race FX`, `Wild Trax`, `Yoshi's Island`, `Star Fox`) stay at
100.000, and the whole crate suite passes unchanged - which is itself the finding: nothing in the suite
exercised an indexed access crossing a bank boundary.

A remaining difference of 81.08 and 48.10 is a rendering gap, not an addressing one, and is separate work.

## AccuracySNES conformance baseline (2026-12-12)

The refs already contained a hardware-derived conformance suite - `RustySNES/tests/roms/AccuracySNES` - with
built ROMs, a generated failure-code dictionary and a per-test catalogue. It is runnable here and is now the
repo gate: `tools/snes-oracle/accuracysnes.py`.

Two things had to be got right before it would report anything, and both had already cost time:

- The cart sits in its opening menu and never publishes until the host holds `PAD_CONTRACT` (`$9050` = B +
  Start + X + R), MSB-first in the same order the $4016 shift returns. Without the mask it looks like a hang;
  with it the battery runs to completion in about 3000 frames.
- Its results block is at `$7EF000`, not at the offset a naive WRAM dump reader would guess, and it is
  published up front as well as at the end, so a missing magic means the battery never started.

Baseline on main after the bank-carry fix:

    tests=347 done=0xa5 pass=286 fail=25 skip=1 golden=35

`A4.03 abs,X carries bank` and `A4.04 16-bit abs carries bank` are absent from the failing list, which is
independent confirmation of the carry fix from a test ROM rather than from prose.

The 26 failing entries, by group:

    A2.07 (dp),Y carries bank          A2.10 PEI does not page-wrap
    A3.03 PLD escapes, PLY not         A3.06 (d,S),Y escape + carry
    C1.03b high table commits bytes    C1.06 OAM addr reloads
    C1.07 blank edge reloads OAM       C7.05 RangeOver dot = idx*2
    C7.06 TimeOver by YLOC+1           C7.10 OAM write to high table
    C13.02 PPU2 open bus in $213F      C13.03 PPU1/PPU2 bus separate
    B5.05 mul/div power-on state       D1.10 DMA $43xB scratch latch
    D1.11 DMA power-on state           D2.03 HDMA line-count byte
    D2.04 HDMA repeat flag             D2.05 HDMA indirect mode
    D2.06 HDMA $4308/$430A state        D2.09 HDMA armed mid-frame
    E8.02 key-on takes 5 samples       F1.03 shared $4016 latch
    F1.10 auto-read start race         F1.11 latch corrupts auto-read
    F1.14 $4213 reads $4201 back       G1.19 power-on $4201/timers

Four of those (A2.07, A2.10, A3.03, A3.06) are the same family as the carry fix just landed and are the next
thing to take. The DMA/HDMA block is the other cluster worth a pass, given how much of this campaign ended up
in DMA.

### First pass on the gate: four addressing failures fixed

`A2.07 (dp),Y carries bank`, `A3.06 (d,S),Y escape + carry`, `A2.10 PEI does not page-wrap` and
`A3.03 PLD escapes, PLY not` all pass now.

The two indirect-indexed modes computed `pointer + Y` in `u16` and let `read_bank`/`write_bank` OR the bank
back in, so the carry was discarded - the same mistake as `abs,X`, one addressing mode over. `PEI` was taking
the emulation-mode direct-page wrap for its pointer fetch, and `PLD` was taking the page-1 wrap that `PLY` is
supposed to keep, so `PLD` now pulls through `pull_word_escaping`.

    before   tests=347 pass=286 fail=25 skip=1 golden=35
    after    tests=347 pass=291 fail=20 skip=1 golden=35

Remaining failures are the PPU (C1/C7/C13), DMA and HDMA (D1/D2), APU (E8.02), joypad (F1) and one power-on
case (G1.19) groups.

### Gate progress after the first two passes (2026-12-12)

    start             tests=347 pass=286 fail=25 skip=1 golden=35
    after addressing  pass=291  fail=20   carry, PEI/PLD escape list
    after DMA         pass=294  fail=17   power-on FF, 43xB latch, HDMA pointer
    after OAM/4213    pass=299  fail=12   OAM high table, 4213 read-back, timers
    after 213F        pass=301  fail=10   PPU2 open bus and interlace field

Eleven entries remain, ten scored and D2.09 contested. They fall into three groups that each need an
instrument rather than a register fix:

- the sprite evaluator: RangeOver at `OAM.INDEX * 2`, TimeOver at `YLOC + 1`, and the mid-render `$2104`
  redirect. `C7.05`, `C7.06`, `C7.10`.
- HDMA per-line behaviour: `D2.03`, `D2.04`, `D2.05`. The HDMA log now covers target `$2180` and
  `WMADD_LOG` records every `$2180` write, but a whole-battery run cannot separate one test from another,
  so the next step is a clock window around the test table rather than a longer log.
- the joypad port: `F1.03`, `F1.10`, `F1.11`. The auto-poll itself is correct - not busy at vblank entry,
  busy from line 225 dot 67 - so what remains is the test landing point versus the vblank flag, and the
  `$4017` open-bus bits.

Plus `E8.02`: key-on takes 5 samples.

### Sprite evaluator: redirect and range-over dot (2026-12-12)

    after 213F        pass=301  fail=10
    after joypad      pass=307  fail=4    auto-poll grid, both controllers in the harness
    after auto-read   pass=308  fail=3    mid-render $2104 writes to the OAM high table (C7.10)
    after range scan  pass=309  fail=2    Range Over at OAM.INDEX * 2 (C7.05)
    after fetch       pass=310  fail=1    Time Over set by the fetch phase at the end of the eval line (C7.06)
    after timer edge  pass=311  fail=0    T2OUT survives the disable write (E8.02)
    after H latch     pass=311  fail=0    $213C never reports dot 340 (B2.01; PAL 310 -> 311)

`C7.10`: during active display an OAM write is driven to the evaluator and lands in the high table at
`0x200 | ((addr & 0x1F0) >> 4)` (fullsnes and the SNESdev Wiki, the Uniracers case), not at the CPU
OAMADDR. unko redirected it to the low table at the last evaluated sprite.

`C7.05`: range evaluation keys on `OBJ.YLOC` itself and walks OAM two dots per sprite, so the 33rd
in-range sprite trips Range Over at `H = index * 2` on `V = YLOC`, one line before the sprite draws
(drawing uses `Y + 1`). The scan runs from `tick()` and is limited to the visible line range, because a
sprite parked at `Y = 240` wraps onto line 0 and would otherwise trip the flag in vblank, which C7.09
forbids. The per-line evaluator no longer sets Range Over; it still sets Time Over.

`C7.06`: the 34-tile budget is counted by the fetch phase as the line closes (ares `Object::fetch` sets
`timeOver` at the end of the line, H ~ 1080), not by the paint pass at the start of the next line. unko
set it in `render_line`, so an IRQ at H = 0..78 of the paint line read it clear; the flag now comes from
a separate per-line count that mirrors the first-32 items of the fetch phase and the off-right tile skip.

`E8.02`: the driver clears T2OUT, enables timer 2, polls ENVX on voice 0, disables the timer, and then
reads T2OUT for the elapsed count. The `$F1` handler cleared the timer-2 divider and output on every
write that was not a rising enable edge (taken from ares), so the disable write zeroed the count before
the read and both the baseline and the key-on poll read 0. A `samples_run` trace showed the DSP half is
correct: KON at sample 117614 and the first non-zero ENVX at 117622 (eight samples, the five-sample
delay plus the poll). The suite reference implementation resets on the 0->1 edge only, for all three
timers, and the conformance test requires the count to survive, so the handler now does that. This
diverges from the ares/fullsnes wording ("set TnOUT=0 on disable") and is recorded here as such.

2026-12-24 refinement (NFL Football Game (USA) (Proto) audio 95.0774 -> 100.0000): ares `SMP::writeIO`
0xf1 uses `if(!timer2.enable.raise(bit2))`, so a write that *keeps* timer 2 enabled (old enable
already set, e.g. the driver's repeated `$F1 = $87`) also resets timer 2's divider and output, while a
true 0->1 edge does not. The unified 0->1 reset skipped that, left T2OUT nonzero where ares read 0, and
sent the driver down the wrong branch, shifting the sound effect by 83 DSP micro-ticks. Timers 0/1 keep
the 0->1 reset; timer 2 now resets on a steady-enable write, keeping the disable edge non-resetting for
E8.02. The `timer_output_survives_disable` unit test now writes `$F1 = $80` (bit 2 clear) to actually
disable timer 2.

The conformance battery is clean on both regions. The cart ships an NTSC and a PAL build; running the
same oracle against `accuracysnes-pal.sfc` exposed one PAL-only failure that the NTSC run cannot see.

`B2.01`: the H counter latch may never report a value above 339. unko latched the raw PPU dot, so a
341-dot line could report 340 at its last dot. fullsnes' H-counter latch histogram records dot 340
latching zero times, because dots 323 and 327 are two clocks longer; ares `PPUcounter::hdot` removes
those two stretches before the divide by four. The latch now does the same, in dot units (`dot * 4`
clocks, or plain `>> 2` on the 1360-clock NTSC short line), and the unit test pins dot 340 -> 339,
323 -> 323 and 328 -> 327.

The one remaining skip is regional and chosen by the cart itself: B2.05 (PAL frame is 312 lines) skips
when V tops out at 261, and B2.04 (the NTSC counterpart) passes; the PAL build skips B2.04 instead.

### Mapping variants and the golden channel (2026-12-12)

The suite also ships single-purpose build variants; the same oracle runs them against the same core:

    HiROM     tests=2 pass=2 fail=0   G1.15 HiROM decode, G1.17 HiROM SRAM window
    ExHiROM   tests=1 pass=1 fail=0   G1.16 ExHiROM A23->A22

Those are the dedicated carts for the mapping paths, so the earlier HiROM SRAM-window and ExHiROM
decode fixes hold where the suite tests them narrowly rather than incidentally.

The 35 `golden` entries are excluded from the pass rate by design: they record what they observed at
`$7E:E200` instead of asserting (Contested provenance; see ERROR_CODES.md). After a full battery the
channel holds 56 non-zero bytes of measurements, so those vectors executed rather than being silently
skipped.

### Library refresh and the capture offset (2026-12-13)

The full library rescan re-measured 4,306 ledger rows against ares: 4,273 scored, 96.3%
exact on the row own metric, 93.4% audio exact, 90.3% both exact, 158 below 100.

Sixty-five rows moved down, and serial reruns reproduced every value, so they were not load
artefacts. The unko binary at `e7460d9b` (2026-11-25) produces byte-identical output for the
sampled titles (Yam Yam `rgb_sum` 10246876 in both), so the core did not regress. The cause is
frame alignment: unko frame 119 matches ares frame 120 exactly (Gokinjo Boukentai 100.00), and
the ares `$2100` log trails unko by one brightness step on a fade (ares 06 vs unko 07).

The offset was then fixed in the ares harness: the headless capture fires once on a partial
power-on frame our core never presents, so `ARES_SKIP_POWERON` drops that callback and ares
frame N becomes our frame N. Verified with Gokinjo Boukentai: our frame 119 matches ares
frame 119 exactly, where it previously matched ares frame 120. The local ares commit is
`fd76a55`; the SNES runner sets the variable, and the NES harness is unaffected until it is
re-validated on the same alignment.

All 65 were re-measured on the aligned capture with native indices: 46 return to 100 and 19
keep real residuals (Donkey Kong Country 99.887, Hayazashi Nidan Morita Shougi 67.955, Hong
Kong 97 87.441, Res Arcana 96.176, Sonic Blast Man II 99.997; the rest at or above 99.0).
The ledger now reports 4,273 scored, 96.3% exact, 158 below 100.

The capture offset is fixed, and so is the fade. Our presented frame N corresponds to
the ares present that ends one frame later: the Yam Yam turn-on appears at our frame 105
and ares frame 106, and capturing one extra present makes the fade at 120 match ares at
121. `run.py` now captures `FRAMES+1` presents and compares the last, so Yam Yam scores
100.0 on the RGBA rule (it was 0.0) and Gokinjo Boukentai stays 100.0 through its
transition. Under that rule 59 of the 65 held rows return to 100 and 6 keep real
residuals (Hong Kong 97 88.390, Super Professional Baseball II 99.205, Super Cup Soccer
99.297, Super Goal! 99.416, Super Mario World 2 99.475, Sonic Blast Man II 99.841).

All 49 rows that reported harness errors are resolved. The hires-interlaced comparator
(512-wide frames, field-selected against ares 564x484/576 at x0=26, 1:1) turns 8 hires
rows into 100.000: Bishoujo Wrestler Retsuden, GT Racing, Olivia no Mystery, Radical
Psycho Machine Racing x3 and Yu Yu Hakusho x2. Fourteen others measure (Tecmo Super
NBA x4, Animaniacs, Zootto Mahjong, R.P.M. Racing 93.44, Blues Brothers USA 97.542 /
Japan 97.618 / Europe 100, Tecmo Australia and Europe 97.754). The remainder carry a
content class: 11 geometry-unsupported (the other 8 hires titles and 3 256-wide ones)
because ares never applies the game mid-line $2133 writes, so it stays progressive
while unko goes hires-interlaced; 15 unloadable or non-game images; and one ares
capture failure (Aladdin 2000). The $2133 raster-write divergence is the next core
item for those 11 rows.

### The $2133 DMA divergence (2026-12-13)

Eleven rows stay `geometry-unsupported` because ares and unko disagree on the video
mode at the final frame. What the investigation established:

- Both engines execute identical CPU instructions and register values for the first
  25 frames (canonicalising diff: 224,717 canonical instructions agree; `--key pc`
  and `--key pc+registers` are both clean).
- unko stores $2133 from the CPU only twice, both 0x00 at boot. The later writes
  (0x0C at frame 20, 0x38-0x3B from frame 35) come from general DMA: a
  `DmaBus::write_b` probe logged `DMAB 33 0C` at frame 20.
- ares receives a single $2133 write (0x00) and presents 564x242 for the whole run,
  so it never enters hires or interlace.
- ares routes general-DMA B-bus writes through `Channel::writeB`; a probe over 25
  frames logged 90,612 such writes with none targeting 0x33.

The CPU paths agree, so the difference is in the DMA register file or in DMA
execution, not in the game code. The open question is the BBAD value ares writes to
$4301. The current ares logs cannot answer it: `ARES_BUSLOG` truncates at
`_Exit(0)` because it never flushes, and `ARES_BUSLOG2` flushes but has no data
column. Next step: log $4300-$437F writes with values (a flushed BUSLOG2 variant)
and compare against the A register at the same instruction in unko trace.

Until then the 11 rows stay `geometry-unsupported`. A DMA to $2133 is legal
hardware behaviour and nothing found so far shows unko is wrong, so unko is not
changed to match the oracle.

Follow-up measurement (same day, ARES_BUSLOG2 given a value column):

- ares writes $4301 (BBAD, channel 0) with 00, 04, 18 and 19; channel 6 gets 28
  and channel 7 gets 26. No $43x1 write anywhere in 25 frames is 0x33.
- The A register at those same stores in unko trace matches those values
  (a=0000 at 80:9878, a=2104 at 80:987E, which stores 0x04), so the two engines
  execute the same stores with the same data.

So the difference is below the CPU store: ares applies the same BBAD values to its
DMA registers but its engine never targets 0x33, while unko DMA writes $2133=0x0C.
The remaining candidate is the channel state at the $420B trigger (BBAD, DMAEN and
line count), which needs an instrument on both sides rather than more CPU tracing.

(Superseded by the mode-4 section below: the write was unko DMA offset bug, now fixed.)

Verdict: keep the 11 rows `geometry-unsupported`. A general DMA to $2133 is legal
hardware behaviour, the CPU stores agree, and nothing found shows unko is wrong, so
unko is not changed to match the oracle.

Trigger snapshot (same day): with the channel state logged at every $420B write
(79 triggers in unko, 81 in ares), no enabled general-DMA channel has BBAD = 0x33
on either side; the targets are 04/18/19/16. So the $2133 write does not come from
a general-DMA channel at all. It arrives through the other B-bus path (HDMA) in
unko, and ares never produces it on either path: its writeB probe saw 90,612 DMA
B-bus writes with no 0x33, and its PPU log has a single 0x00 SETINI write over the
whole run.

Conclusion: the divergence is in ares's B-bus DMA/HDMA handling or mapping for
$2133, not in the game code and not in unko's CPU path. unko's write is legal
hardware behaviour, so unko is not changed to match the oracle. The 11 rows stay
`geometry-unsupported`, and this is the state the next investigation should start
from: instrument ares's HDMA B-bus write for $2133 (the same writeB path, with the
channel index and target) rather than the general-DMA trigger.

### SETINI / DMA mode 4: the actual cause (2026-12-13)

The $2133 divergence was an unko bug, not an oracle difference. A DmaTransfer
step computed the B-bus address for mode 4 as channel.target + index_in_transfer
and let the index grow across the whole transfer. Hardware increments the B
address only within the 4-byte group (0,1,2,3, repeating), which ares models with
a 2-bit index. A long mode-4 DMA with BBAD $16 therefore walked through $2117,
$2118, $2119, ... and at byte 29 wrote $2133 = $0C, switching on hires and
interlace that the game never asked for.

Fix: mask the mode-4 offset to two bits, with a regression test that asserts the
targets are 16,17,18,19,16,17,18,19 over an 8-byte transfer.

Effect: the spurious SETINI writes disappear (the only $2133 write is the boot
0x00), and 16 of the 19 affected rows now measure: 15 at 100.000, Nintama
Rantarou 2 96.429, SD Hiryuu no Ken 98.439. Three rows stay geometry-unsupported
(Smash Tennis Europe and Beta, Super Family Tennis) and need their own look at
the final-frame mode mismatch.

### The three remaining geometry-unsupported rows (2026-12-13, revised)

Smash Tennis (Europe), Smash Tennis (Europe) (Beta) and Super Family Tennis
(Japan) present different video modes at the final frame.

The first note in this file ("ares runs one fewer pass of the register-copy
loop") was wrong and is superseded. The register copy is not one long loop whose
pass count differs: it is a subroutine called several times with different
tables, and unko makes one call that ares never makes.

The copier, read straight from the image (bank 00 $8D58):

    $008D58  PHP; PHD; PEA $2100; PLD; TXY; REP #$20; LDX #$0000; TXA; SEP #$20
    $008D67  LDA $0000,Y        ; index byte
    $008D6A  CMP #$FF ; BEQ done
    $008D6E  TAX                ; X = register offset
    $008D6F  LDA $0001,Y        ; value byte
    $008D72  INY ; INY          ; next pair
    $008D74  STA $00,X          ; $2100+X, D was set to $2100 by the PEA/PLD
    $008D76  BRA $008D67

The two mode tables it copies are ROM data and match the traces byte for byte:

    $02:A2A0  05 35 01 02 2C 12 2D 12 15 80 08 73 0B 00 33 01 FF
              -> last pair 33 01: SETINI = $01, interlace on
    $02:A3B0  05 09 2C 04 2D 00 15 80 07 70 09 7C 0B 00 0C 04
              2E 00 2F 00 23 00 24 00 25 00 30 00 31 00 26 FF
              27 00 28 FF 29 00 33 00 FF
              -> last pair 33 00: SETINI = $00, interlace off

Both engines, byte-identical:

    call 0  boot table in ROM at $00:81E7 (file offset 0x01E7), 59 pairs, ends 33 00
    call 1  table $02:A2A0, 8 pairs, ends 33 01 (interlace on)

unko only (never in ares, not even over 200 presents):

    call 2  table $02:A3B0, 20 pairs, ends 33 00 (interlace off)

So the cartridge does intend the final SETINI = $00 write and unko performs it.

Why the call happens in unko only, layer by layer (each step is a measured
value, not an inference):

    $008866  LDX $00 ; JMP ($886B,X)    dispatch on the game-state word
    $0000    = $000A in both engines at frame ~41   -> entry 5  -> $02:A251
             = $001E in unko at frame ~46, $000A in ares -> entry 15 -> $02:A35E
    $008133  LDA #$000A ; STA $00 ; JML $0087EF     boot entry
    $0082EE  STX $00  (X = #$001E)                  mode-set helper at $82E7
    $0082D2  LDA $9E ; BMI $82E7                    gate
             unko $9E = $84 (bit 7 set), ares $9E = $03
    $0087A1  LDA $39,X ; CMP #$01 ; else $9E |= $80 ; $9E |= $50
             unko reads $3E=00 $3D=00 $3C=1E
             ares reads $3E=01 $3D=01 $3C=00

The $39,X array is the multitap identification the game builds at $86B8 from the
auto-poll registers and the serial ports:

    $3E = ($4218 & $0F), then ROL with $4016 bit 0   gameport 1 pin 5
    $3D = ($421A & $0F), then ROL with $4017 bit 0   gameport 2 pin 5
    $3C = ($421E & $0F), then ROL with $4017 bit 0   gameport 2 pin 5, 3rd/4th
    $3B/$3A = 16 shifted bits of $4017

Verdict: this is an oracle difference in the controller registers, not an unko
PPU or DMA bug, and unko's side is the documented one.

- $4218/$421A for a connected idle pad are $0000 in unko. fullsnes
  50-controllers.md specifies bits 15-4 as 1=Low=Pressed and the four signature
  bits 3-0 as 0, so an idle pad is $0000, not $FFF0. ares Gamepad::data()
  produces the same (case 12..15 return 0, then 1 once the register is
  exhausted). There is no polarity and no idle-value bug in unko's $4218.
- $421C-$421F (the gameport pin 5 multitap lines) read $FFFF in unko: CpuIo::step
  shifts a 1 into auto_joy3/auto_joy4 on every bit, so an absent device answers
  with high lines. They read $0000 in ares, an all-zero reply that a plain
  console without a multitap does not produce. That single difference is what
  turns $3C from $00 (ares) into $1E (unko) and sends the game down its unusual
  configuration path (bit 7 of $9E).
- The remaining $4016/$4017 bit difference is serial shift phase: the game reads
  the ports at $86D2/$86F4 without strobing, so the value depends on how far the
  pad's shift register has advanced, and the two engines carry an ordinary phase
  offset throughout the window (NMI entry and the S-SMP $2140 echo wait loops
  differ by 1-4 instructions, and those are the only path differences the trace
  diff finds between the two dispatches).

Making unko return $0000 on the multitap lines to match ares would be fitting
the core to the oracle, so the three rows stay geometry-unsupported and
unscored. The measurement that would settle it is a hardware or third-core
capture of $421C-$421F with no multitap attached; until one exists the ledger
keeps the finding rather than inventing a score.

(Superseded 2026-12-19: public hardware documentation and a third-core probe
show the no-multitap value is $0000; see the resolution section below.)

### Resolution of the three geometry-unsupported rows (2026-12-19)

The JOY3/JOY4 ($421C-$421F) question is settled: with a standard controller and
no multitap attached, the hardware value is $0000, not $FFFF.

Public hardware documentation:

- fullsnes lists JOY3L..JOY4H ($421C-$421F) with reset/default value 00h, and
  its MP5 detection notes that with no MP5 connected the $4016+n D1 reads are
  "typically 00h (since most controllers don't use [4017h].Bit1...)".
- SNESdev Wiki Controller connector gives the standard controller wiring with
  D1 unconnected; the Super Famicom Development Wiki Controllers page states
  that a pin the attached device does not connect reads zeros from Data1 and
  Data2. Only a multitap drives D1 high while the latch is active for its
  detection signature.

A temporary synthetic LoROM probe (not committed) displayed $4218-$421F as
eight tile rows of 2-bit pixels in CGRAM colors 0-3. Constant-row and XOR
self-test variants confirmed the row mapping and live rendering on all four
engines before the sampled run (capture logs under
/var/home/Lordra/.cache/opencode-work/snes-geometry-2026-12-19/). With default
standard gamepads, no buttons held, 12 frames:

| engine | JOY1 $4218 | JOY2 $421A | JOY3 $421C | JOY4 $421E |
| --- | ---: | ---: | ---: | ---: |
| ares | 0000 | 0000 | 0000 | 0000 |
| MesenCE | 0000 | 0000 | 0000 | 0000 |
| Mednafen snes | 0000 | 0000 | 0000 | 0000 |
| unko before fix | 0000 | 0000 | FFFF | FFFF |
| unko after fix | 0000 | 0000 | 0000 | 0000 |

The three titles follow the same path on all three third cores: ares captures
them in the interlaced canvas (564x576 PAL / 564x484 NTSC), Mesen enters
512x478 at frame 33 (Smash Tennis Europe and Beta) and frame 40 (Super Family
Tennis), and Mednafen's recording switches from a doubled 256-wide picture to
native non-doubled 512-wide hi-res (512x478 PAL / 512x448 NTSC) when the
visible picture starts. Only unko entered the extra $02:A3B0 configuration
call (mode 1, SETINI=0) because $421E & 0x0F read $0F instead of $00.

Fix: ControllerPort::auto_poll_gamepad no longer ORs bit 1 into a standard
gamepad's auto-poll data2 line; it shifts out the button bit only, matching the
already-low serial D1 line and the documented idle value. Multitap, Mouse and
Super Scope data2 behavior is unchanged, and the save-state layout is
unchanged. io::tests::standard_gamepad_second_data_lines_read_low is the
fail-before regression test (auto_joy3/auto_joy4 read 0xFFFF before the fix).

Focused verification after the fix:

- unko-snes --lib: 318 passed.
- Temporary-ledger ares re-measure (committed ledger not touched here):
  Smash Tennis (Europe) video 100.000, audio 98.7152; Smash Tennis
  (Europe) (Beta) video 100.000, audio 98.7152; Super Family Tennis (Japan)
  video 100.000, audio 100.000 (120 frames, last-frame rule).
- Kirby's Dream Land 3 (USA), named in the old comment, is identical before
  and after at 120 and 300 frames.

The three rows are therefore resolved as a core bug, not an oracle difference;
the tennis rescore section below replaces their geometry-unsupported ledger
rows.

### Deae Tonosama Appare Ichiban (Japan): the 0.000 row, reproduced (2026-12-13)

This is the worst scored row: video_pct 0.0, audio_pct 98.6, 120 frames, default last-frame
rule. It is not a rendering difference. The game boots about seventy frames later in unko,
and the capture ends while unko is still black.

    unko 120 frames   brightness=0  nmi_count=0    nonzero_pixels=0    rgb_sum=0
    unko 240 frames   brightness=15 nmi_count=66   nonzero_pixels=31744
    unko 600 frames   brightness=15 nmi_count=426  nonzero_pixels=43067
    ares first non-black frame  104
    unko first non-black frame  about 174 (66 NMIs by frame 240 dates the NMI enable)

Both cores take over a hundred frames to show anything, so the 120-frame sample length is
itself part of the score here.

The first behavioural divergence is at clock 15,382,750 (frame about 43), in a routine the
game runs from work RAM at $7F:20C7. Those bytes were written once, at clock 353,932, by
$8C:F5A5, and they disassemble as a save-RAM signature test:

    20C7  E2 30        SEP #$30
    20C9  A2 0F        LDX #$0F
    20CB  BF 0A FF 89  LDA $89FF0A,X    signature byte from ROM
    20CF  9F 38 00 70  STA $700038,X    bank $70, the save-RAM window
    20D3  DF 38 00 70  CMP $700038,X    read it back
    20D7  F0 01        BEQ +1 -> $20DA  equal: keep going
    20D9  6B           RTL              mismatch: abort the routine
    20DA  CA           DEX
    20DB  D0 EE        BNE $20CB
    20DD  22 F3 EC ..  JSL $89ECF3      the path ares misses

Both cores decode the same BEQ; the earlier note in this file claiming they decoded
different instruction lengths was wrong. What differs is the Z flag: unko leaves Z set
(P=37), ares clears it (P=B4), so ares takes the RTL at $20D9 and skips the JSL, which is
why the streams rejoin at $89:ECF3 with ares having run 13 instructions where unko ran 87.

The cause is the cartridge header, which declares no save RAM: map mode $30 (LoROM,
FastROM), cartridge type $00 (ROM only, no RAM and no battery), SRAM size $00. Bank $70 is
therefore unmapped. unko serves the read back from the open bus (the MDR, which the
preceding STA loaded with the stored byte), so the compare matches; that is what a real
console does, because the CPU is still driving that value on the data bus. ares does not
return the written value there, so its compare fails and the game takes a path no real
cartridge produces.

Verdict for this row: an oracle difference in open-bus behaviour, not an unko bug. Do not
change unko to reproduce ares' mismatch. The row stays scored as measured; a third core or
a hardware capture of a write-then-read at $70:0038 with no SRAM installed would settle it,
and until then it belongs with the JOY3/JOY4 register difference already recorded above as
an oracle-side finding.

The temporary probes used here (a read log on the loop body and the existing WRAM_WATCH
facility) are reverted; the tree carries no probe.

### Coprocessor firmware: a measurement defect and a coprocessor-attach bug (2026-12-14)

Michael Andretti's Indy Car Challenge (Japan) 0.000 was not a rendering difference.
The cart is a HiROM DSP-1 image (cartridge type 03h) and the game polls the DSP status
at 80:7000 after writing the command byte to 80:6000:

    A9C2  C2 10        REP #$10
    A9C4  E2 20        SEP #$20
    A9C6  A0 02 00     LDY #$0002
    A9C9  A9 80        LDA #$80
    A9CB  8D 00 60     STA $6000
    A9CE  AD 00 70     LDA $7000
    A9D1  10 FB        BPL $A9CE

Without the DSP-1 image the core sits in that two-instruction loop forever: brightness 0,
no NMI, no non-zero pixels. Four-way control through the documented runner:

    JPN no firmware   brightness=0  nmi=0   nonzero_pixels=0
    JPN +dsp1.rom     brightness=15 nmi=92  nonzero_pixels=57344
    USA no firmware   brightness=0  nmi=0   nonzero_pixels=0
    USA +dsp1.rom     brightness=15 nmi=92  nonzero_pixels=57344

run.py copied os.environ, so whether a batch had the firmware depended on the operator
shell. It now resolves DSP1_ROM and CX4_ROM explicitly (UNKO_DSP1_ROM / UNKO_CX4_ROM or
the local ares paths), passes them only when the file exists, and warns when a
coprocessor cart is measured without one. No firmware is committed.

The first version of that change made three SA-1 rows move (Rin Kaihou 93.715 to 0.000,
Super Bomberman Panic Bomber World 0.000 to 100.000), which exposed a core bug:
set_dsp1_firmware and set_cx4_firmware attached the coprocessor for any cartridge, so
its window shadowed the cartridge own mapping (the SA-1 exposes its ROM and registers at
30-3F,B0-BF:8000-FFFF, the same place as the HiROM DSP window). Both now gate on the
documented chipset byte (fullsnes 60-cartridge-header-and-mapping.md: 0xh is the DSP
family with 03h-05h, F3h is the Cx4), with unit tests
dsp_coprocessor_types_are_only_the_nec_family and cx4_coprocessor_type_is_only_f3.

Re-measuring the 23 coprocessor rows below 100 with the firmware resolved and the attach
gates in place:

    13 Cx4 rows (Mega Man X2/X3, Rockman X2/X3)   87.7-91.1 -> 100.000
    Soukou Kihei Votoms (DSP-1)                   91.272    -> 100.000
    Power Rangers Zeo (SA-1)                      76.842    ->  97.393
    Michael Andretti Indy Car (Japan)              0.000    ->   1.324 at 120 frames/last
                                                              (100.000 at 400 frames or
                                                               with first-both-rendered)
    Rin Kaihou, Super Bomberman Panic Bomber       unchanged (SA-1, own issue)
    Top Gear 3000, Planet's Champ, Morita Shougi    unchanged
    Itoi 99.648 -> 98.978, Suzuka 98.798 -> 98.028  build drift, not the firmware

Ledger after the re-measure: 4,292 scored, 4,159 exact (96.90%), 133 below 100, 0 errors.
The eight-title regression is unchanged; the AccuracySNES gate is 311 pass / 0 fail.

### Super Bomberman - Panic Bomber World: SA-1 I-RAM conflict condition (2026-12-14)

The row scores 0.0 at 120 frames because ares is still black there while unko
renders from frame 92. ares is not stuck: with 400 frames it renders first at
frame 189 (unko 92), and at 400 frames both render but differ (video 0.0,
audio 51.5). Both SA-1s run the same worker loop at $00:ACC1-$00:ACFB; the
difference is rate: unko ~200 master clocks per loop visit, ares ~287.

Per-instruction SA-1 cost (unko cumulative run_once cost versus ares
Thread::clock()/scalar()) agrees exactly on most of the loop, and is half in
unko on every instruction touching I-RAM/stack/direct page (PHX 8 vs 15.6,
LDX $00 8 vs 15.6, PLX 10 vs 17.7, LDA $00 8 vs 15.6, STA $00 8 vs 15.6).
ares cost distribution for $00:ACD5 is 8.0 master clocks 17 times and 16.0
347 times.

Root cause found: ares SA1::IRAM::conflict() is
(cpu.r.mar & 0x40f800) == 0x003000 && cpu.refresh() == 0, i.e. the extra
step is taken when the S-CPU is NOT in its DRAM refresh stall. unko tested
self.snes_refresh instead of its negation, so it only charged the penalty
during the 40-clock refresh window. Fixed in access_steps and dma_normal;
fail-before test iram_conflict_applies_when_the_snes_is_not_in_dram_refresh
failed left=1 right=3, passes after. unko-snes tests 369 pass, gate 311
pass / 0 fail.

This fix did not resolve the row: unko conflict hits rose but only to ~5% of
SA-1 I-RAM accesses (about 120k hits in 120 frames), while ares fires it on
~93% of them. An ares probe of IRAM::conflict() showed 2,455 of 2,646 sampled
checks with cpu.r.mar = 0x003100, refresh=0 and cpu PC = 7f003d - ares runs the
SA-1 while the S-CPU is inside the LDA $3100 data read. In unko the SA-1 credit
is spent across every S-CPU access, so snes_mar at SA-1 access time is mostly
the WRAM fetch address (7f003x). The residual gap is the SA-1/S-CPU
synchronisation granularity, not the boolean condition.

Status: the conflict-inversion fix is committed on fix/snes-sa1-iram-conflict.
The row stays at 0.0 and its cause is recorded as an unresolved timing-model
difference (ares synchronises the SA-1 while cpu.r.mar is the $3100 read
address, unko spreads the same credit over all S-CPU accesses).

### Hayazashi Nidan Morita Shougi 2: ST018 firmware (2026-12-14)

The row scored 6.667 at 120 frames. The cartridge is type F5h with subtype 02h
(byte at header+0x3F), which fullsnes 60-cartridge-header-and-mapping.md lists
as ROM+Custom+RAM+Battery (ST018). unko already recognises and attaches the
ST018, but the firmware has to be supplied through ST018_ROM, and run.py did
not resolve it (the same gap that was fixed for DSP-1 and Cx4).

Measured with the documented runner:

    without ST018_ROM   6.667   audio 44.67
    with ST018_ROM     93.215   audio 44.60

run.py now resolves ST018_ROM alongside DSP1_ROM and CX4_ROM (UNKO_ST018_ROM
override, else the local ares System path); no firmware is committed. The
ledger row for the title was replaced in place with the 93.215 measurement.

Residual: 93.215 is not 100, so there is a remaining ST018 accuracy gap (or a
missing data ROM) to look at next. The sibling title Hayazashi Nidan Morita
Shougi (Japan) is F6h.01h (ST010/ST011) and already measures 100.0 at 400
frames; Shodan Morita Shougi (Japan) is a plain type-02 cart at 91.002.

### Harness frame alignment correction (2026-12-15)

The SNES accuracy harness had two compensating capture defects: it set
`ARES_SKIP_POWERON=1` and captured `FRAMES+1` presents for the `last` frame
rule. The skip was based on the mistaken assumption that ares' first callback
was a partial power-on frame unko never presents, and the extra present
compensated for the DMA frame-boundary overrun fixed in `8a4df685` (a long
general-purpose DMA could cross a frame boundary inside one `Snes::step()`
call without returning `frame_ready`, making presented frames depend on DMA
timing). With that fix, ares' first present matches unko frame 0 at 100.000%
(verified with Gokinjo Boukentai at `FRAMES=1`, captured without the skip).

At 120 frames with no skip, the corrected core measures 100.000% against the
120-frame ares capture for both Gokinjo Boukentai and Yam Yam; Morita Shougi 2
measures 94.132% with ST018 firmware, a remaining real timing residual rather
than harness alignment. The runner captures `FRAMES` presents for both frame
rules without setting `ARES_SKIP_POWERON`, so unko frame N and ares frame N
are the same frame index again.

The 65 `frame_rule: last` rows plus Morita Shougi 2 were re-measured under the
corrected rule and updated in `compatibility/accuracy-snes.jsonl` (66 rows,
`tested: 2026-12-15`):

- Hong Kong '97 returned to 100.000% (audio also 100.0%); Super Mario World 2 -
  Yoshi's Island (Europe) returned to 100.000% video with audio 100.0% ->
  80.2954%.
- Sonic Blast Man II moved 99.841% -> 99.845% and Super Professional Baseball
  II 99.205% -> 99.003%; Super Cup Soccer 99.297% and Super Goal! 99.416%
  stayed below 100.
- Donald in Maui Mallard (Europe) 100.000% -> 93.492%, Hayazashi Nidan Morita
  Shougi (Japan) 100.000% -> 91.614% (re-measured at 120 frames), Res Arcana -
  Diana Ray - Uranai no Meikyuu 100.000% -> 96.221% and Hayazashi Nidan Morita
  Shougi 2 93.215% -> 94.132% are remaining core-timing residuals under the
  corrected alignment, not harness offsets.
- Bishoujo Senshi Sailor Moon - Another Story audio moved 64.4894% -> 65.5647%.

Ledger totals after the re-measure: **4,292 scored / 4,158 exact / 134 below
100** (4,317 rows, 25 unscored, no error rows). The 66 re-measured rows use the
corrected no-skip rule, while the remaining 2026-12-13 rows have not yet been
re-measured and still carry their earlier-rule measurements; the totals
therefore mix alignments and a full corrected refresh remains a follow-up.
Historical sections above keep their interim-rule measurements.

### Morita Shougi ST018/timing fixes (2026-12-15)

The two remaining Morita rows were re-measured after aligning the ST018 ARM
cycle timing with ares ARM7TDMI (`dee3b16b`), aligning DRAM refresh arming and
HDMA phase with ares (`0aae0f0e`), and synchronising the APU peer for HDMA
clocks paid on idle edges (`cd109433`). Under the corrected no-skip 120-frame
rule, Hayazashi Nidan Morita Shougi (Japan) and Hayazashi Nidan Morita Shougi
2 (Japan) now measure **100.000% video and 100.000% audio**.

Both rows were updated in place in `compatibility/accuracy-snes.jsonl`
(`frames: 120`, `tested: 2026-12-15`). Current ledger totals are **4,292 scored
/ 4,160 exact / 132 below 100** (4,317 rows, 25 unscored, no error rows).
Donald in Maui Mallard (93.492) and Res Arcana (96.221) remain residuals, and
the broader 2026-12-13 ledger rows still await a full corrected refresh; the
historical dated totals above are unchanged.


### Auto-joypad and NMI timing fixes (2026-12-15)

The remaining Res Arcana - Diana Ray - Uranai no Meikyuu (Japan) one-frame
lead came from CPU interrupt timing rather than HDMA/refresh. Auto-joypad
start now matches ares `CPU::joypadEdge` exactly: it runs on the global
`counter_cpu & 127 == 0` tick and starts only when `counter_cpu & 255 == 0`,
the PPU counter is on `vdisp`, and `hcounter` is in 130..384, instead of a
fixed pre-dot. NMI delivery now matches ares `lastCycle`/`nmiPoll`: the
pending transition is latched on the CPU's next bus/last-cycle access (so
`idleIRQ` chooses the 8-clock bus-read cycle when appropriate, not a 6-clock
idle), and the transition is raised at hcounter 6, six clocks after the
scanline edge, rather than by slice-end hold timing.

Under the corrected 120-frame no-skip rule, Res Arcana now measures
**100.000% video and 100.000% audio** (was 96.221/100.0). Donald in Maui
Mallard (Europe) also now measures **100.000% video and 100.000% audio** (was
93.492/100.0), so both ledger rows were updated in place. The 8-title
regression has all 8 videos at 100.0; Super Metroid, Donkey Kong Country and
Secret of Mana audio are all 100.0 (Super Metroid improved from 99.997).

Current ledger totals are **4,292 scored / 4,162 exact / 130 below 100**
(4,317 rows, 25 unscored, no error rows). The remaining below-100 rows are
left for the broader corrected-alignment refresh, which is still pending; the
historical dated totals above are unchanged.

### Full below-100 refresh (2026-12-15)

All 130 rows below 100 in `compatibility/accuracy-snes.jsonl` on `main`
(128 unique SHA-256 contents; two byte-identical duplicate-title pairs kept
their rows) were re-measured on the current release core with the corrected
no-skip alignment. 116 rows kept `frames: 120` (114 unique 120-frame
contents plus both duplicate-title rows) and the 14 rows already on the
400-frame rules stayed at 400. The harness captured `FRAMES` presents without
`ARES_SKIP_POWERON` and compared unko frame N with ares frame N; every run
reported `status: ok` (no harness errors). Evidence: the per-row before/after
values are the committed ledger diff
(`git show 4bf92640 -- compatibility/accuracy-snes.jsonl`); the
local run manifests and shard ledgers are retained under
`/var/home/Lordra/.cache/opencode-work/below-refresh-2026-12-15/`.

**Result: 62 rows moved to 100.000% video, 60 kept the same below-100 score,
and 8 changed while staying below 100.** The 8 changed rows:

| Title | Before | After | Frames |
|---|---:|---:|---:|
| Hameln no Violin Hiki (Japan) | 94.514 | 94.362 | 120 |
| Itoi Shigesato no Bass Tsuri No. 1 (Japan) | 98.978 | 99.618 | 120 |
| Power Rangers Zeo - Battle Racers (USA) | 97.393 | 92.892 | 120 |
| Shodan Morita Shougi (Japan) | 91.002 | 91.445 | 120 |
| Super Professional Baseball II (Japan) | 99.003 | 99.547 | 120 |
| Super Siika (World) (Aftermarket) (Unl) | 49.152 | 60.915 | 120 |
| World Class Rugby (Europe) (Beta) | 59.199 | 52.300 | 120 |
| Young Merlin (USA) | 81.079 | 99.972 | 400 |

Three of those moved lower (Hameln no Violin Hiki, Power Rangers Zeo and World
Class Rugby), which is the honest corrected-alignment score rather than a
regression from a perfect row: only below-100 rows were selected, so no
previously perfect ledger row was altered (perfect rows were not
re-measured). Notable recoveries include Adventures of the Rocketeer,
The (Japan) 5.670 -> 100.000, Super Bomberman - Panic Bomber World (Japan)
0.000 -> 100.000, Donkey Kong Country (Europe) 99.885 -> 100.000 and Sonic
Blast Man II (Japan) 99.845 -> 100.000. The re-measure also refreshed
`audio_pct` from the same captures (Donkey Kong Country Rev 2 Virtual Console
now 100.000/100.000) and cleared that row's stale `error` field.

Rows sharing a SHA-256 were updated together (both duplicate-title rows for
Earthworm Jim 2 (Europe) (Beta 1) and Mr. Bloopy - Saves the World). Totals
after the refresh: **4,292 scored / 4,224 exact (98.4%) / 4,018 audio exact
(93.6%) / 3,958 both exact (92.2%) / 68 below 100 (66 unique contents)**;
4,317 rows, all status `ok`. The remaining 4,114 rows tested 2026-12-13 were
re-measured in the 2026-12-19 corrected-alignment refresh (see below).

### Full corrected refresh and the ST018 attach gate (2026-12-19)

The full corrected-alignment refresh re-measured the 4,114 rows still carrying
`tested: 2026-12-13` (report and ledgers under
`/var/home/Lordra/.cache/opencode-work/full-refresh-2026-12-19/`). Its
whole-ledger result exposed 14 video regressions and 15 newly unscored rows,
all in SA-1 or GSU/Super-FX cartridges: the Kirby Super Deluxe/Super
Star/Fun Pak group, Super Mario RPG x4, Super Robot Taisen Gaiden, SD F-1
Grand Prix x2, SA-1 Speed Test, Hoshi no Kirby 3/Kirby's Dream Land 3, Power
Rangers Zeo - Battle Racers (Europe), Star Glider (Demo) x2, Vortex (Europe)
and the ten Yoshi's Island rows.

Root cause: `tools/snes-accuracy/run.py` resolves `DSP1_ROM`, `CX4_ROM`
and `ST018_ROM` for every row when the local firmware images exist, and
`snes-info` passes each to the core unconditionally.
`set_dsp1_firmware` and `set_cx4_firmware` already gate on the cartridge
header (the 2026-12-14 attach bug), but `Snes::load_st018_firmware` did not.
The ST018 occupies `$00-$3F/$80-$BF:$3000-$3FFF`; the SA-1 maps its I-RAM at
`$3000-$37FF` and the GSU its registers/work RAM at `$3000-$34FF`, so an
ST018 attached to every cartridge shadowed both windows. A control run of the
same binary with only `ST018_ROM` set reproduced the regressed captures;
`DSP1_ROM` or `CX4_ROM` alone did not.

Fix: `Snes::load_st018_firmware` now returns early unless
`self.cart.header().is_st018()` (`type $F5`, LoROM map mode), matching the
DSP-1/CX4 gates with a comment explaining the SA-1/GSU shadow. The split
`load_st018_data_rom` already requires an attached ST018 and is unchanged.
Fail-before tests in `system.rs`:
`st018_firmware_only_attaches_to_an_st018_cartridge` (plain and real ST018
cart) and `st018_firmware_does_not_shadow_sa1_or_superfx_windows` (SA-1
I-RAM round trip and GSU register round trip). Both failed with the guard
removed and pass with it; `unko-snes --lib` is 320 passed, 0 failed.

Re-measure: every ledger row tested 2026-12-15 or 2026-12-19 whose header
declares SA-1 (types `$32/$34/$35/$36`, map mode `$23/$33`), GSU/SuperFX
(`$13/$14/$15/$1A`) or ST018 (`$F5` LoROM) was captured under the corrected
no-skip alignment with the fixed binary: 116 rows (64 GSU, 51 SA-1, 1 ST018).
Grouping followed each row's stored frames/rule: 101 rows at 120/last, 14 at
400/first-both-rendered and 1 at 400/last (`Doom (USA)`). The 108 unique
captures (8 byte-identical duplicate-title rows share path/SHA and were
updated together) all returned `status: ok`, 0 errors; manifests, shard
ledgers and logs are under
`/var/home/Lordra/.cache/opencode-work/snes-sa1-gsu-2026-12-19/`.

Outcome: all 14 video regressions returned to 100.000% video (Kirby Super
Star/Super Deluxe x4 and Kirby's Fun Pak audio 100.0/87.5807; Super Mario RPG
x4 100.0/100.0; Super Robot Taisen Gaiden 100.0/100.0; Star Glider x2
100.0/97.0447; Vortex Europe 100.0/100.0; Power Rangers Zeo Europe
100.0/100.0). All 15 newly unscored rows became scored: Hoshi no Kirby 3 and
Kirby's Dream Land 3 100.0/99.8809 (`uniform: equal`); SD F-1 Grand Prix x2
100.0/100.0 (`equal`); SA-1 Speed Test 100.0/100.0 at selected frame 6
(`both-rendered`, 394 co-rendered frames); all ten Yoshi's Island rows
100.0/100.0 (`both-rendered`, selected frame 77 NTSC / 63 PAL). Power Rangers
Zeo - Battle Racers (USA), previously tested 2026-12-15 at 92.892, also
returned to 100.0/100.0: Europe and USA were the same ST018-shadowing cause,
not a separate residual.

The six 2026-12-15 rows in the header set were re-dated to 2026-12-19.
Hayazashi Nidan Morita Shougi 2 (ST018) stayed 100.0/100.0, confirming the
guarded attach still works; Rin Kaihou Kudan no Igo Taidou stayed 93.715
(known SA-1 residual); Itoi Shigesato no Bass Tsuri No. 1 moved 99.618 ->
99.648; Super Mario World 2 - Yoshi's Island (Europe) (En,Fr,De) 120/last
moved 100.0/80.2954 -> 99.475/100.0 (its 12-15 `equal` score was the
ST018-blanked pair; the later 400/first-both-rendered Rev 1 and Rev 2 rows are
100.0); Super Bomberman - Panic Bomber World moved 100.0 -> 0.0 (its 12-15
100.0 was the same ST018-blanked pair; it remains the known SA-1 conflict
residual where ares is still black at 120 frames while unko renders from frame
92). Stunt Race FX (USA) (Rev 1) and Wild Trax (Japan) (En) (Rev 1) moved
only in audio (54.9116 -> 54.6486 and 54.9126 -> 54.6477) at unchanged 100.0
video. In total 37 ledger lines differ from the pre-fix ledger; 79
re-measured rows were byte-identical (already at 2026-12-19 with the same
measurements).

Whole-ledger totals before -> after this fix: rows 4,317 -> 4,317; scored
4,281 -> 4,296; exact video 4,199 -> 4,227; exact audio 4,077 -> 4,092; both
exact 4,005 -> 4,029; below 100 82 -> 69 (unique contents 79 -> 67); unscored
36 -> 21; errors 0 -> 0; geometry_unsupported 3 -> 3. Four chip rows remain
below 100: Itoi Shigesato no Bass Tsuri No. 1 (99.648), Rin Kaihou Kudan no
Igo Taidou (93.715), Super Bomberman - Panic Bomber World (0.0) and Super
Mario World 2 - Yoshi's Island (Europe) (En,Fr,De) 120/last (99.475). No chip
row remains unscored.

### Tennis geometry rescore and unscored/non-game classification (2026-12-19)

On branch `fix/snes-remaining-items` at `3c90a3af` the three tennis rows were
re-measured with the release `snes-info` rebuilt by
`tools/memrun.sh cargo build --release -p unko-snes --example snes-info`.
`tools/snes-accuracy/run.py` ran a three-row manifest using the ledger's
existing `/var/tmp/ym/rescan/a/shard*/...` paths, `UNKO_ACC_FRAMES=120` and
the default last-frame rule, writing a fresh ledger under
`/var/home/Lordra/.cache/opencode-work/snes-unscored-2026-12-19/`
(`manifests/three-tennis.jsonl`, `ledger-three-tennis.jsonl`,
`logs/run-three-tennis.log`); `UNKO_ACC_TMP` was
`/var/tmp/unko-snes-acc-unscored-2026-12-19`. All three returned
`status: ok`, `uniform: "no"`:

| Title | Before video / audio | After video / audio |
| --- | ---: | ---: |
| Smash Tennis (Europe) | null / 85.4655 | 100.0 / 98.7152 |
| Smash Tennis (Europe) (Beta) | null / 85.4655 | 100.0 / 98.7152 |
| Super Family Tennis (Japan) | null / 82.5852 | 100.0 / 100.0 |

The two Smash titles keep a 1.2848% audio residual; only Super Family Tennis
is exact on both metrics. The ledger rows were updated in place (lines 2972,
2973 and 3333): `video_pct`, `audio_pct` and `uniform` changed,
`content_class: "geometry-unsupported"` was removed, and identity
(`title`, `path`, `sha256`, `frames`, `tested`, `region`,
`country`) was unchanged. `git diff --numstat` is 3 insertions / 3
deletions; no other row changed.

Whole-ledger totals before -> after the rescore:

| metric | before | after |
| --- | ---: | ---: |
| rows | 4,317 | 4,317 |
| scored | 4,296 | 4,299 |
| exact video | 4,227 | 4,230 |
| exact audio (all rows) | 4,092 | 4,093 |
| exact audio (scored rows) | 4,090 | 4,091 |
| both exact | 4,029 | 4,030 |
| below 100 | 69 | 69 |
| below 100 unique contents | 67 | 67 |
| unscored | 21 | 18 |
| errors | 0 | 0 |
| geometry_unsupported | 3 | 0 |

The ST018 attach-gate table above records `geometry_unsupported: 3` because
that measurement predates this rescore.

#### Unscored and non-game rows after the rescore (18)

The 18 unscored rows split into 15 non-game/unloadable images and 3 real game
rows with no score. None is counted below 100: the unsupported images are not
playable SNES game ROMs, and the three game rows have no comparable video
frame (ares capture failed, the comparator excluded a differing blank pair, or
unko never rendered).

**Non-game / unloadable images (15 rows, 14 unique SHA-256 contents).** These
carry `content_class: "unsupported-image"`, `status: "ok"` and
`video_pct: null`; the loader rejects them or they are firmware/BIOS images.

- **Enhancement-chip / BIOS images (11):** CX4 (World) (Enhancement Chip),
  DSP1 (World) (Enhancement Chip), DSP1 B (World) (Enhancement Chip), DSP2
  (World) (Enhancement Chip), DSP3 (Japan) (Enhancement Chip), DSP4 (World)
  (Enhancement Chip), ST010 (Japan, USA) (Enhancement Chip), ST011 (Japan)
  (Enhancement Chip), ST018 (Japan) (Enhancement Chip), Super Game Boy
  SGB-CPU (World) (Enhancement Chip) and Super Game Boy 2 SGB2-CPU (Japan)
  (Enhancement Chip). Their ledger note is "enhancement-chip image: the
  archive holds a coprocessor or BIOS image, not a SNES ROM"; they are
  firmware, not games, and have `path: null`.
- **Headerless Satellaview program (2 rows, 1 unique content):** Cassette
  Kensaki - NUS-you S Cassette (Japan) (En) and Cassette Kensaki - NUS-you S
  Cassette (Japan) (En) (Program). Both rows share SHA-256
  `ff5fd385c719e8bcd362c27ab84dec3a57e30e17d1848db9b973883873ba3df6` and path
  `... (Program).zip`; the loader reports "no valid SNES header found". It is
  a headerless broadcast program stream, not a loadable SNES game image, and
  the two rows are title aliases for the same content.
- **8 KiB throughput dumps (2):** Super 8 (USA) (Unl) (`07130e4e...`) and
  Tri-Star (USA) (Unl) (`86487277...`); the loader reports "ROM image is too
  small (8192 bytes)". They are throughput test dumps, not executable SNES
  ROMs.

A focused 120-frame re-run of the headerless Cassette, Super 8 and Tri-Star
images reproduced the same loader errors (`ledger-unsupported-images.jsonl`);
the 11 enhancement-chip/BIOS rows keep their 2026-11-25 catalogued state
because they have no game path and are not SNES cartridges.

**Real game rows with no score (3).** These are playable SNES games whose row
has `video_pct: null`, so they are excluded from the scored count and are not
below 100:

| Title | Row rule | Class / revalidation (2026-12-19) | Why not below 100 |
| --- | --- | --- | --- |
| Aladdin 2000 (USA) (Pirate) | 120 / last | `ares-capture-failed`; focused 120-frame run reproduces the incomplete ares capture (missing `frame.raw`, `trace.txt`, `frame.raw.idxseq`; `ledger-aladdin.jsonl`) | ares produced no frame to compare, so there is no video score |
| Natsume Championship Wrestling (USA) | 400 / last | `uniform: "excluded"` (blank-differing); focused 400-frame run reproduces both final frames uniform with different colours, audio 100.0 (`ledger-natsume.jsonl`) | the differing-blank frame is excluded because a blank screen has no hardware-defined colour |
| Pocky & Rocky (USA) | 400 / first-both-rendered | `ours-never-rendered`; focused 400-frame run reproduces `ours_rendered_frames: 0`, `ares_rendered_frames: 297`, `co_rendered_frames: 0`, audio 100.0 (`ledger-pocky.jsonl`) | unko renders no frame, so there is no co-rendered frame to score; it is a rendering bug report, not a low score |

The Pocky & Rocky reproduction conflicts with the 2026-12-11 DMA-fix control
note above that recorded 100.000 under the first-both-rendered rule on that
parent; the discrepancy is left open rather than guessed at or patched here.

## SNES below-100 triage, layout detection and DSP firmware (2026-12-19)

Branch `fix/snes-remaining-items` at `e4f45123` (with these changes uncommitted).
Evidence is retained under
`/var/home/Lordra/.cache/opencode-work/snes-below100-2026-12-19/` and the
local scratch under `/var/tmp/unko-snes-diag/`; no ROMs or firmware are
committed.

### Reproduction of the 69 below-100 rows

The current no-skip capture pipeline was run over the 69 below-100 rows
(67 unique SHA-256 contents; the 60 120/last rows plus the 12-19 rows were
captured at 120/last and the 6 400/last plus 1 400/first-both-rendered rows at
their stored rules). The 9 shards exited 0 with no harness errors. **65 of 67
unique contents reproduced the committed ledger exactly**; two were
deterministic build drifts, confirmed by a serial re-capture:

- `16 BIT XMAS 2012 - Snowball Fight`: 99.55 / 81.7626 -> **99.824 / 100.0**.
- `Young Merlin (USA)` 400/first-both-rendered: 99.9721 / 100.0 ->
  **100.0 / 100.0**.

The 400-frame render-window and index diagnostics (unko and ares, plus targeted
PC traces) were written beside the artifacts. The 69 rows are all accounted
for below: 20 rows left the below-100 set after two fixes and the drift; 49
remain.

### Header/layout detection fix

**Defect.** `Cartridge::from_bytes` accepted a header candidate whose reset
vector was below `$8000` whenever its checksum/complement pair matched
(for example blank-prototype `$FF00`/`$00FF` bytes). Bank `$00` below
`$8000` is WRAM/I/O, never cartridge ROM, so such a candidate cannot boot.
Combined with treating `$FF` title bytes as printable and ignoring whether the
reset target held boot code, 16 below-100 contents selected a different layout
from ares and started in data/garbage.

**Fix** (`crates/unko-snes/src/rom.rs`):
- Reject every candidate with `reset_vector < $8000`.
- Require printable ASCII title bytes (`$20..$7E`).
- Add a startup-opcode plausibility weight at the reset target, following the
  public heuristic in ares `mia/medium/super-famicom.cpp` (`scoreHeader`);
  the attribution is recorded in `crates/unko-snes/PROVENANCE.md`.
- Map the reset target through the layout's actual bus mapping
  (`reset_target_offset`): LoROM/ExLoROM `$00:8000` -> file offset 0,
  HiROM -> `0x8000`, ExHiROM -> `0x408000`. ExLoROM's header lives at
  `0x407FC0` but its reset target does **not** start at `0x400000`.

**Tests** (all in `unko-snes --lib`; 324 passed, 0 failed):
`rejects_a_header_candidate_whose_reset_vector_is_not_rom`,
`chooses_the_layout_whose_reset_target_is_boot_code`,
`exlorom_reset_target_maps_to_the_image_start`,
`blank_header_prefers_hirom_when_only_its_vector_boots`. The synthetic
`build_rom` fixture now places a real `sei` at the reset target, and
`maps_hirom_bus` compares against `rom[0x8000]` instead of relying on the old
fill pattern happening to make offsets 0 and `0x8000` equal.

**Ledger outcome.** A whole-ledger header scan over 4,221 unique contents
identified 32 layout-changed SHAs (38 ledger rows after duplicate-SHA
siblings). Re-measuring the 38 rows under the fixed release binary produced 35
changed ledger lines (the other 3 rows had already been re-dated 2026-12-19
with identical measurements):
- **17 below-100 rows moved to 100.0 video** (all 16 fixed SHAs; see resolved
  table below).
- No previously-100 row dropped below 100; 2 Pinocchio beta rows changed
  `uniform: equal` -> `no` at 100.0 video.
- `Noughts & Crosses` video 42.32 -> 100.0; audio 13.5801 -> 80.0506.
- Region/country metadata followed the corrected header where it changed
  (for example Theme Park (Europe) (Beta) stayed NTSC while Pinocchio (Europe)
  betas moved to PAL; Operation Thunderbolt moved PAL -> NTSC).
- Identity fields, row order, stored `frames` and `frame_rule` were preserved;
  no unintended lines changed and duplicate-SHA rows agree.

### DSP firmware-selection harness fix

The cartridge type byte `$03`-`$05` only says "NEC DSP family"; it does not
name DSP-1/2/3/4. `tools/snes-accuracy/run.py` always supplied `dsp1.rom`,
which leaves DSP-2/3/4 carts hung on the handshake (black frames) or produces
the wrong chip behaviour.

**Fix** (`tools/snes-accuracy/run.py`):
- Deterministic SHA-256/title selection for the documented DSP-2/3/4 carts:
  Dungeon Master (Europe/Japan/Rev 1/USA) -> `dsp2.rom`; SD Gundam GX ->
  `dsp3.rom`; Planet's Champ TG 3000 and Top Gear 3000 (Europe/USA) ->
  `dsp4.rom`; everything else -> `dsp1.rom`. No probing or score matching is
  used.
- Sibling files are resolved from the firmware directory of `DSP1_ROM`.
  Explicit operator overrides win: legacy `UNKO_DSP1_ROM` overrides all NEC
  DSP carts, and `UNKO_DSP2_ROM`/`UNKO_DSP3_ROM`/`UNKO_DSP4_ROM` override
  one chip. A missing selected image is not passed, so the existing
  missing-firmware warning fires.
- Unit tests in `tools/snes-accuracy/test_run_capture_alignment.py` cover the
  documented SHA/title selection, sibling fallback, explicit overrides and the
  missing-file warning (10 tests pass).
- Documentation updated in `tools/snes-accuracy/README.md` and the DSP
  section of `docs/snes-accuracy-divergences.md`.

**Ledger outcome.** The current header parser identifies **44** DSP-family
ledger rows (all 42 previously noted plus two selected by the corrected
layout); all 44 were re-measured at their stored rules (34 at 120/last, 6 at
400/first-both-rendered, 4 at 400/last). 41 were unchanged, including all four
Dungeon Master rows (Europe audio 90.212, the others 100.0/100.0), SD Gundam GX
100.0/100.0 and the Pilotwings/Super Mario Kart/Indy Car/Ballz families. Three
rows changed:

| Title | Rule | Before video / audio | After video / audio |
| --- | --- | ---: | ---: |
| Planet's Champ TG 3000, The (Japan) | 120 / last | 80.544 / 100.0 | **100.0 / 100.0** |
| Top Gear 3000 (Europe) | 120 / last | 90.154 / 100.0 | **100.0 / 100.0** |
| Top Gear 3000 (USA) | 400 / last | 100.0 / 92.402 | **100.0 / 100.0** |

The 2026-12-19 ledger update changed 35 lines total (35 of 43 targeted lines
differ; 8 were already identical), with identity/order preserved: rows
4,317 -> 4,317; scored 4,299 -> 4,299; exact video 4,230 -> **4,250**; exact
audio (all rows) 4,093 -> **4,095** (scored 4,091 -> 4,093); both exact
4,030 -> **4,050**; below 100 69 -> **49** (unique contents 67 -> **48**);
unscored 18 -> 18; errors 0 -> 0; geometry-unsupported 0 -> 0.

### Complete triage of the 69 original below-100 rows

Rows are grouped where byte-identical duplicates or same-cause siblings share
evidence; the row counts in parentheses sum to the original 69 rows. "Before"
is the committed ledger at `e4f45123`; remaining scores are current after the
2026-12-19 update. Pocky & Rocky is unscored and is not part of these 69.

#### Resolved rows (20)

| Title(s) (rows) | Before -> after | Status / cause | Evidence |
| --- | --- | --- | --- |
| Operation Thunderbolt (USA) (Beta) (1) | video 0.0 -> 100.0, audio 100.0 | **Fixed: layout detection**; old LoROM reset $EE00 vs ares HiROM reset $FFE0 (SEI opcode) | PC trace diverges at reset canonical 0; 120/last re-capture; header scan |
| Theme Park (Europe) (En,Fr,De) (Beta) (1) | 0.691 -> 100.0 | **Fixed: layout detection**; old HiROM reset $00FF (< $8000) vs ares LoROM reset $8000 | PC trace at reset; invalid-vector rejection test; 120/last |
| Mighty Max (USA) (Auto Demo) (1) | 5.397 -> 100.0 | **Fixed: layout detection**; old HiROM reset $00FF vs ares LoROM reset $8000 | PC trace at reset; 400/last re-capture |
| Sylvester and Tweety (USA) (Proto 1), (Proto 2) (2) | 7.143 -> 100.0 each | **Fixed: layout detection**; old LoROM reset $00FF vs ares HiROM reset $FF67/$FF69 | PC traces at reset; 120/last |
| Wolfenstein 3D (USA) (Beta 1) (1) | 20.424 -> 100.0 | **Fixed: layout detection**; old LoROM reset $AE01 vs ares HiROM reset $FF7E (JML) | PC trace at reset; 120/last |
| Noughts & Crosses (USA) (Possible Proto) (Nintendo Gateway System) (1) | 42.32 / audio 13.5801 -> 100.0 / 80.0506 | **Fixed: layout detection** (LoROM -> HiROM); residual audio 80.0506 | 400/last re-capture; header/trace |
| Lion King, The (USA) (Beta 3) (1) | 81.281 -> 100.0 | **Fixed: layout detection**; blank table chose lenient LoROM reset $FFFF vs ares HiROM reset $8000 (SEI) | Trace at reset; blank-header CI test; 120/last |
| Earthworm Jim 2 (Europe) (Beta 1), (Beta) (1995-04-24) (2) | 86.147 -> 100.0 each | **Fixed: layout detection**; old LoROM reset $FFFF vs ares HiROM reset $FFF6 (JML) | PC trace; 120/last; duplicate SHA consistent |
| Mortal Kombat II (USA) (Beta) (1) | 91.473 -> 100.0 | **Fixed: layout detection**; old LoROM reset $8080 vs ares HiROM reset $8000 | PC trace; 120/last |
| Batman - Revenge of the Joker (USA) (Proto) (1) | 92.392 -> 100.0 | **Fixed: layout detection**; valid-looking HiROM reset $8011 pointed at $CC (CPY) while LoROM entered SEI at offset 0 | PC trace; startup-opcode test; 120/last |
| Earthworm Jim 2 (USA) (Beta) (1) | 93.944 -> 100.0 | **Fixed: layout detection**; old LoROM reset $FFFF vs ares HiROM reset $FFF2 (SEI) | PC trace; 120/last |
| Pinocchio (Europe) (Beta 1), (Beta 2) (2) | 97.43 -> 100.0 each | **Fixed: layout detection**; old LoROM reset $00FF vs ares HiROM reset $8044 | PC traces; 120/last; PAL region corrected |
| Street Racer (USA) (Beta 1) (1) | 98.2 -> 100.0 | **Fixed: layout detection**; bogus HiROM reset $FFFF vs ares LoROM reset $8000 (JML) | PC trace; 120/last |
| Where in Time Is Carmen Sandiego (USA) (En,Fr,De,Es,It) (Beta) (1) | 99.789 -> 100.0 | **Fixed: layout detection**; bogus HiROM reset $FFFF vs ares LoROM reset $8052 | PC trace; 120/last |
| Planet's Champ TG 3000, The (Japan) (1) | 80.544 -> 100.0 | **Fixed: DSP firmware selection**; DSP-4 cart was given dsp1.rom | dsp4.rom targeted run: 100.0/100.0; before/after unko brightness 0 vs 15 |
| Top Gear 3000 (Europe) (1) | 90.154 -> 100.0 | **Fixed: DSP firmware selection**; DSP-4 cart was given dsp1.rom | dsp4.rom targeted run: 100.0/100.0; PAL 120/last |
| Young Merlin (USA) (1) | 99.9721 -> 100.0 | **Fixed/re-measured: current-build drift** (not a new core edit in this pass) | Deterministic serial re-run at 400/first-both-rendered; selected frame 101, co-rendered 276/276 |

#### Remaining rows (49)

| Title(s) (rows) | Current video / audio | Classification / status | Evidence |
| --- | ---: | --- | --- |
| Deae Tonosama Appare Ichiban (Japan) (1) | 0.0 / 99.4291 | Known oracle-side open-bus/no-SRAM difference; unko renders frame 176, ares 105 | 120/last: unko 0 rendered frames at 119, ares renders; documented $70:0038 read-back open-bus finding above |
| Pipe Dream (Japan) (1) | 0.0 / 71.0171 | Real content/colour difference; cause open | Both render 81-341 vs 91-341; index 9.748% vs RGBA 0.0%; ares blue field (34 colours) vs unko dark (6) |
| Pro Action Replay MK2 (Europe) (Unl) [b], (v1.1) (2) | 0.0 / 100.0 | Oracle/header-heuristic difference, unlicensed utility; open | Unko never renders in 400; ares renders 11-399; trace diverges at canonical 29308 on DP $61AC read/write (A=ACAC vs 6600); ares derives 256 KiB SRAM from header text byte, unko has none |
| Super Bomberman - Panic Bomber World (Japan) (1) | 0.0 / 100.0 | Known SA-1 synchronisation/timing residual; open | Unko renders from 93, ares from 190; SA-1 I-RAM conflict condition fixed 2026-12-14 but S-CPU/SA-1 credit granularity still differs |
| NFL Quarterback Club (USA) (Beta) (1) | 1.979 / 100.0 | Boot/render-window timing or ares-side late start; open | Unko renders 65-399, ares 297-399; frame 119 one-side-blank; index delta all ~1.979 |
| Mr. Bloopy - Saves the World (USA) (Demo) and duplicate title (2) | 4.688 / 100.0 | **Diagnosed CGRAM/palette discrepancy**; needs deeper PPU diagnosis | Both render from 39; native index frames match **100.0%** but RGBA matches 4.688%; palette colours differ (unko dark values vs ares 001831/bd8442/181008); row cap: unko stops at 386/400 instructions limit |
| Nakajima Satoru Kanshuu - Super F-1 Hero (Japan) (1) | 9.375 / 100.0 | Real rendering/content difference; cause open | Both render 81-319; index 9.375% equals RGBA 9.375%; dominant colours differ (unko 3a2222 vs ares 5f5f5f/black) |
| Energy Breaker (Japan) (1) | 13.395 / 100.0 | Real rendering/content difference; cause open | Both render 15-399; index 13.403% ~ RGBA; no frame-phase improvement |
| Best of the Best - Championship Karate (Europe), (Beta 1), (Beta 2) (3) | 42.259 / 100.0 | Boot/render-start timing residual; open | Unko first render 140 vs ares 118; frame 119 unko blank matches ares frame 117 at 100.0% (delta -2); 22-frame start offset |
| Rockfall (World) (Unl) (1) | 43.192 / 100.0 | ares-side blank/never-rendered; open oracle-side | Unko renders 105-399; ares never renders in 400 (uniform black), earlier 3000-frame probe also blank; index 2.9% vs RGBA 43.2% blank-index difference |
| DSP1 Tech Demo (World) (Tech Demo) (1) | 50.42 / 100.0 | Headerless board/oracle-DB difference; open | Header type $00 declares no coprocessor; ares DB forces NEC-LOROM/DSP1; trace first differs at canonical 139922 reading DSP window ($BF:8000/C000); unko index 94.17% vs RGBA 50.42% (blue-index masking) |
| World Class Rugby (Europe) (Beta) (1) | 52.3 / 100.0 | Real rendering/content difference; cause open | Both render 58-399/59-399; index 52.300% = RGBA; adjacent-frame agreement lower (58.76/-1) |
| Super Siika (World) (Aftermarket) (Unl) (1) | 60.915 / 100.0 | Real rendering/content difference; cause open | Both render 6-399; index = RGBA 60.915%; distinct colour palettes (18 vs 20 colours) |
| Derby Stallion 96 (Japan) (1) | 68.867 / 100.0 | Hires geometry unsupported by RGBA metric; open geometry | Unko switches to 512-wide hires (512x224f1, 394/400 frames); ares 564x242; earlier 400 pass class hires-unsupported |
| Zool (USA) (Beta) (1) | 70.918 / 100.0 | ares-side never-rendered; open oracle-side | Unko renders 24-399; ares never renders in 400; earlier 3000-frame probe blank |
| PowerFest 94 (USA) (Competition Cart, 10k points), (1m points) (2) | 71.402 / audio 25.2826 | Unko-never-rendered candidate; cause open | Unko 0 render frames / 400; ares 99-399; PC trace differs at canonical 16406 in boot loop $81F8-$8203 (A=3030 vs 0000) |
| Porky Pig's Haunted Holiday (USA) (Beta 2) (Subgames) (1) | 79.688 / 100.0 | Hires geometry plus ares blank; open | Unko 256x224 for 192 frames then 512x224 hires for 208; ares never renders in 400; earlier hires-unsupported |
| Killer Instinct (USA) (Beta) (1) | 88.088 / 58.7933 | ares-side never-rendered; open oracle-side | Unko renders 92-399; ares never renders in 400; earlier 3000-frame probe blank; audio residual |
| Bug's Life, A (USA) (Pirate) (1) | 89.732 / 100.0 | ares-never-rendered plus unko index/RGBA discrepancy; open | Unko index renders only frame 23, RGBA FRAME_OUT has 3 colours vs ares all black; ares never renders in 400 |
| JWP Joshi Pro Wres - Pure Wrestle Queens (Japan) (1) | 90.47 / 100.0 | One-frame timing/phase residual; open | Both render ~90-399 (unko geometry 256x240 overscan); index at delta -1 = 100.0% vs 89.79 at 0 |
| Shodan Morita Shougi (Japan) (1) | 91.445 / 100.0 | One-frame timing/phase residual; open | Both render ~53-399; index at delta -1 = 100.0% vs 91.445 at 0 |
| Hanafuda Ou (Japan) (1) | 92.777 / 100.0 | Real rendering/content difference; cause open | Both render 90-399; index = 92.777%; adjacent frames 92.82/92.86 do not improve |
| Dennis the Menace (USA) (Beta) (1) | 93.67 / 100.0 | ares-side never-rendered; open oracle-side | Unko renders 53-367; ares never renders in 400; earlier 3000-frame probe blank |
| Rin Kaihou Kudan no Igo Taidou (Japan) (1) | 93.715 / 100.0 | Known SA-1 timing residual; open | SA-1; unko renders 34-294, ares probe renders only 2 non-uniform frames (34 and 294); frame 119 one-side-blank; current re-measure reproduces 93.715 |
| Hameln no Violin Hiki (Japan) (1) | 94.362 / 100.0 | Real rendering/content difference; cause open | Both render 25-399/21-399; index 94.362%; delta -1 94.495% does not recover |
| Daibakushou Jinsei Gekijou - Zukkoke Salaryman Hen (Japan), (Rev 1) (NP) (2) | 94.596 / 100.0 | One-frame timing/phase residual; open | Unko renders 101-321, ares 100-320; index delta -1 = 100.0% vs 94.596 at 0 |
| Ardy Lightfoot (Japan) (1) | 95.592 / 100.0 | ares late-render / frame-budget artefact; open | Unko renders 23-399; ares blank through 400; prior 1200-frame capture first renders at frame 605 |
| Wondrous Magic (Japan) (1) | 95.592 / 100.0 | ares late-render / frame-budget artefact; open | Unko renders 14-399; ares blank through 400; prior 1200-frame capture first renders at frame 515 |
| Super Formation Soccer 94 - World Cup Edition (Japan), - World Cup Final Data (Japan) (2) | 96.167 / 100.0 | One-frame timing/phase residual; open | Both render 91-351/62-350; index delta -1 = 100.0% vs 97.08 at 0 |
| Super Sangokushi II (Japan), (Rev 1) (2) | 96.6 / 100.0 | Unko-never-rendered candidate; open | Unko 0 render frames in 400 (256x240 overscan after frame 8); ares renders 94-399; unko stuck at $92BE waiting on WRAM $0B4F; trace divergence confused by DMA-park pseudo-lines |
| Pachinko Monogatari - Pachi-Slot mo Aru deyo!! (Japan) (1) | 96.917 / 100.0 | Real rendering/content difference; cause open | Both render 39-399; index 96.917%; delta -2/-1 95.635% worse |
| Blues Brothers, The (USA), (Japan) (En) (2) | 97.543 / 97.618 / audio 100.0 | Interlaced/overscan geometry residual; open | Both render; geometry 256x480 interlaced overscan (flags $0E) from frame 22/23; ares 564x484; RGBA field comparison scores 97.5/97.6 (index compare tool bug fixed separately) |
| Romance of the Three Kingdoms II (USA) (1) | 98.314 / 100.0 (400/last) | Unko-never-rendered candidate; open | Unko 0 render frames in 400 (256x240 overscan after frame 9); ares renders 94-399; same Koei engine/loop as Super Sangokushi II |
| Super Mario World 2 - Yoshi's Island (Europe) (En,Fr,De) (1) | 99.475 / 100.0 (120/last) | Render-start/oracle timing window; open | Unko renders from 63, ares first renders at 262 in the 400-frame probe; at 120 unko renders vs ares blank (mixed); Rev 1/Rev 2 siblings 100.0 at 400/fbr frame 63 |
| Nosferatu (Japan) (1) | 99.503 / 77.3546 | Unko-never-rendered / interrupt-timing candidate; open | Unko blank all 400 frames (brightness 15, nonzero 0); ares renders 98-366; PC trace matches until canonical 108840 (clock ~16.4M): unko takes IRQ vector $ADFE after REP $30 at A8:8170; ares runs PHK/PLB/LDA then COP $996D at A8:8177 |
| Super Professional Baseball II (Japan) (1) | 99.547 / 100.0 (120/last) | Minor real content difference; open | Both render 17-359/19-387; index 99.547%; delta -1 same 99.547% |
| Thoroughbred Breeder III (Japan) (1) | 99.608 / 100.0 | Minor real content difference; open | Both render 54-399; index 99.608%; no frame-phase improvement |
| Itoi Shigesato no Bass Tsuri No. 1 (Japan) (1) | 99.648 / 100.0 | Known SA-1 close 1-2 frame phase residual; open | Unko renders 119-317, ares 118-322; index delta -2 99.97%, -1 99.91%, 0 99.648%; reproduces 99.648 |
| Emmitt Smith Football (USA) (1) | 99.721 / 100.0 (400/last) | Minor real content difference; open | Both render 15-399 (385/385); index 99.721% |
| 16 BIT XMAS 2012 - Snowball Fight (World) (Aftermarket) (Unl) (1) | 99.55/81.7626 -> 99.824/100.0 | Current-build re-measure; minor video residual; open | Deterministic serial re-run; both render 35-399; index 99.824%; audio recovered to 100.0 |


## SNES raw-audio alignment: probe tie-break and tail coverage (2026-12-19)

The 206 ledger rows with numeric `audio_pct < 100` were re-measured after fixing two
harness defects in `tools/snes-oracle/diff-audio-raw.py`. No emulator source changed.

**Defect 1: equal probe differences chose the -max_offset boundary.** The probe
search loop started at `-max_offset` and kept the first minimum differing count.
When the probe was silent or all-equal, every offset tied at 0, so it selected
`-256` instead of `0` and compared the whole stream at that shifted offset.
`Final Fantasy II (USA)` at 120/last is the canonical case: offset 0 is 0 differing
samples over 127,860 (100.0000%), while the old tool reported `offset -256: 155
differing samples over 127604 (99.8785%)` (the ledger value). `Arcana (USA)`
(old 97.0267%) and `Mystic Quest Legend (Germany)` (PAL, old 84.5397%) fail the
same way. The loop now keys `(difference, abs(offset), offset)`, breaking ties
toward the smallest `|offset|`; genuine phase offsets still win on a lower
difference count (MSU1 +2 sample lead, blargg -2, synthetic +/-2 tests).

**Defect 2: the probe loop skipped the end of the comparison range.**
`range(0, max(1, total_window - probe), probe)` only examined windows starting at
multiples of `probe` before `total_window - probe`, never the final window ending at
`total_window` (PAL 120/last leaves 33,474 of 153,474 samples after the last window;
NTSC 400 leaves 26,408 of 426,408), and energy used a 64-sample stride that could
miss a short tail. The loop now covers every window plus the final window ending at
`total_window` and sums full-window energy. This not only keeps silent-out-of-probe
rows aligned; it recovers genuine non-zero offsets: `Super Bomberman 3 (Europe)`
is bit-exact at offset +44 (0/153,474 differing = 100.0000%), which both the old
tool and the tie-break-only pass reported at 99.037% / 99.038%, and it improves
tail-onset alignment such as `Final Fantasy - Mystic Quest (USA)` (99.5777% at 0
-> 99.9335% at -4) and `Itou Hatasu Rokudan no Shougi Doujou (Japan)` (99.9765%
at 0 -> 99.9984% at +2, 2 residual samples).

**Tests.** `tools/snes-oracle/test_diff_audio_raw.py` adds 7 first-party synthetic
tests: equal streams with a silent probe choose offset 0 and 100% over the full
window; fully silent streams choose offset 0; genuine positive and negative
offsets; a tail-only +2 probe; a real mismatch still reports <100% and exit 1; and
the `--ours-i16`/`--window` CLI contract stays unchanged. The old script fails
the silent test (it reports offset -256 over a shortened 344-sample overlap)
and the tail test (offset -150, 66.6667%). `ruff` and `typos` pass on the
touched scripts/README.

**Measurement.** All 206 target rows were re-measured at their stored `frames` and
`frame_rule` (157 120/last, 38 400/first-both-rendered, 11 400/last; 204 unique
captures after two duplicate-SHA pairs) with fresh per-group manifests/ledgers and
8 parallel shards using `/var/tmp` temp dirs: 204/204 fresh records status `ok`, 0
errors, 0 missing. The tie-break-only pass recovered 91 rows (exact audio all rows
4,095 -> 4,186); the final tail-probe pass recovered one more and changed 21 rows
relative to the tie-break-only numbers. Fresh video did not change on any target
row (the only field drift was `NFL Football Game (USA) (Proto)` country: stored
`Japan`, fresh `Unknown`, preserved per the brief). The ledger update changed 119
lines (119 of 206 targeted; 87 already identical), `audio_pct` and `tested` only,
preserving order/title/path/sha/frames/frame_rule/region/country and every
unrelated line byte-identically; duplicate-SHA rows stayed consistent and 0 errors
remain. A spot-check of 8 previously-100 rows (Super Mario World (USA), Donkey Kong
Country (USA), Chrono Trigger (USA), Final Fantasy III (USA), Secret of Mana (USA),
Star Fox (USA), F-Zero (USA), '96 Zenkoku Koukou Soccer Senshuken (Japan)) stayed
100.0 video/audio.

| metric | before | tie-break only | current |
| --- | ---: | ---: | ---: |
| rows | 4,317 | 4,317 | 4,317 |
| scored | 4,299 | 4,299 | 4,299 |
| exact video | 4,250 | 4,250 | 4,250 |
| exact audio (all rows) | 4,095 | 4,186 | **4,187** |
| exact audio (scored) | 4,093 | 4,184 | **4,185** |
| both exact | 4,050 | 4,141 | **4,142** |
| video rows below 100 | 49 | 49 | 49 |
| audio rows below 100 | 206 | 115 | **114** |
| audio rows below 100 unique | 204 | 114 | **113** |
| unscored | 18 | 18 | 18 |
| errors | 0 | 0 | 0 |

**Recovered rows to 100.000 audio (92).** All 91 tie-break recoveries are listed
here; `Super Bomberman 3 (Europe)` is the additional tail-probe recovery
(bit-exact at offset +44). Recovered rows keep their stored rule and frames.

| Title | Rule | Before audio | Recovered by |
| --- | --- | ---: | --- |
| Arcana (USA) | 120/last | 97.0267 | tie-break (offset 0) |
| Arcana (USA) (Beta) | 120/last | 97.0267 | tie-break (offset 0) |
| Arkanoid (Europe) | 120/last | 99.9543 | tie-break (offset 0) |
| Ayrton Senna Revival Show (World) (Pt) (Demo) (Unl) | 120/last | 94.5503 | tie-break (offset 0) |
| Beethoven - The Ultimate Canine Caper! (Europe) | 120/last | 94.0373 | tie-break (offset 0) |
| Card Master - Rimusaria no Fuuin (Japan) | 120/last | 99.9984 | tie-break (offset 0) |
| Dark Half (Japan) | 400/first-both-rendered | 96.3905 | tie-break (offset 0) |
| DuckTales (World) (2023-07-28) (Beta) (Aftermarket) (Unl) | 120/last | 96.7665 | tie-break (offset 0) |
| DuckTales (World) (2023-08-10) (Beta) (Aftermarket) (Unl) | 120/last | 96.7807 | tie-break (offset 0) |
| DuckTales (World) (REV-A) (NES Conversion) (Aftermarket) (Unl) | 120/last | 96.7807 | tie-break (offset 0) |
| DuckTales (World) (REV-B) (NES Conversion) (Aftermarket) (Unl) | 120/last | 96.7807 | tie-break (offset 0) |
| DuckTales (World) (REV-C) (NES Conversion) (Aftermarket) (Unl) | 120/last | 96.7807 | tie-break (offset 0) |
| DuckTales (World) (REV-F) (NES Conversion) (Aftermarket) (Unl) | 120/last | 96.779 | tie-break (offset 0) |
| Dungeon Master (Europe) | 120/last | 90.212 | tie-break (offset 0) |
| Eien no Filerna (Japan) | 120/last | 98.9945 | tie-break (offset 0) |
| Euro Football Champ (Europe) | 120/last | 89.607 | tie-break (offset 0) |
| Fatal Fury 2 (Europe) | 120/last | 96.4247 | tie-break (offset 0) |
| Final Fantasy II (USA) | 120/last | 99.8785 | tie-break (offset 0) |
| Final Fantasy II (USA) (Rev 1) | 120/last | 99.8785 | tie-break (offset 0) |
| Final Fantasy II (USA, Europe) (Rev 1) (Virtual Console) | 120/last | 99.8785 | tie-break (offset 0) |
| Final Fantasy IV (Japan) | 120/last | 99.8785 | tie-break (offset 0) |
| Final Fantasy IV (Japan) (Rev 1) | 120/last | 99.8785 | tie-break (offset 0) |
| Final Fantasy IV (Japan) (Rev 1) (Virtual Console) | 120/last | 99.8785 | tie-break (offset 0) |
| Final Fantasy IV - Easy Type (Japan) | 120/last | 99.8785 | tie-break (offset 0) |
| Flashback (Europe) (En,Fr) (Beta) | 120/last | 86.3854 | tie-break (offset 0) |
| Hoshi no Kirby 3 (Japan) | 120/last | 99.8809 | tie-break (offset 0) |
| Idea no Hi (Japan) | 120/last | 94.2 | tie-break (offset 0) |
| Iron Commando (Europe) (Piko Interactive) | 120/last | 89.4647 | tie-break (offset 0) |
| Iron Commando (Europe) (Proto) | 120/last | 89.4647 | tie-break (offset 0) |
| Iron Commando (World) (QUByte Classics) (PAL) | 120/last | 89.4647 | tie-break (offset 0) |
| Iron Commando (World) (Steam) (NTSC) | 120/last | 99.3605 | tie-break (offset 0) |
| Iron Commando (World) (v1.1) (Steam) (NTSC) | 120/last | 99.3605 | tie-break (offset 0) |
| Itou Hatasu Rokudan no Shougi Doujou (Japan) (Rev 1) | 120/last | 99.9702 | tie-break (offset 0) |
| J.League Soccer - Prime Goal (Japan) | 400/first-both-rendered | 96.036 | tie-break (offset 0) |
| J.League Soccer - Prime Goal (Japan) (Rev 1) | 400/first-both-rendered | 94.0195 | tie-break (offset 0) |
| Jack Nicklaus Golf (Europe) | 120/last | 91.6224 | tie-break (offset 0) |
| Jack Nicklaus Golf (France) | 120/last | 91.6224 | tie-break (offset 0) |
| James Bond Jr (Europe) | 120/last | 90.6016 | tie-break (offset 0) |
| Jerry Boy (Japan) | 120/last | 99.8417 | tie-break (offset 0) |
| Kashiwagi Shigetaka no Top Water Bassing (Japan) | 120/last | 95.5189 | tie-break (offset 0) |
| Kevin Keegan's Player Manager (Europe) (Auto Demo) | 120/last | 97.9167 | tie-break (offset 0) |
| Kirby no Kirakira Kids (Japan) | 120/last | 99.9624 | tie-break (offset 0) |
| Kirby's Dream Land 3 (USA) | 120/last | 99.8809 | tie-break (offset 0) |
| Legend (Europe) | 120/last | 90.9593 | tie-break (offset 0) |
| Legend (World) (Piko Interactive) | 120/last | 99.8276 | tie-break (offset 0) |
| Legend (World) (QUByte Classics) | 120/last | 99.8276 | tie-break (offset 0) |
| Legend of Zelda, The (World) (REV-F) (Digital) (NES Conversion) (Aftermarket) (Pirate) | 120/last | 98.638 | tie-break (offset 0) |
| Legend of Zelda, The (World) (REV-G) (Digital) (NES Conversion) (Aftermarket) (Pirate) | 120/last | 98.638 | tie-break (offset 0) |
| Magical Quest Starring Mickey Mouse, The (Europe) | 120/last | 98.6053 | tie-break (offset 0) |
| Magical Quest Starring Mickey Mouse, The (Europe) (Rev 1) | 120/last | 98.6053 | tie-break (offset 0) |
| Monopoly (Japan) | 400/first-both-rendered | 99.9939 | tie-break (offset 0) |
| Mr. Nutz (Europe) (En,Fr) | 120/last | 91.1577 | tie-break (offset 0) |
| Mystic Quest Legend (Europe) | 120/last | 84.5397 | tie-break (offset 0) |
| Mystic Quest Legend (France) | 120/last | 84.5397 | tie-break (offset 0) |
| Mystic Quest Legend (Germany) | 120/last | 84.5397 | tie-break (offset 0) |
| NBA Pro Basketball '94 - Bulls vs Suns (Japan) | 120/last | 98.3731 | tie-break (offset 0) |
| NCAA Football (USA) | 120/last | 78.0307 | tie-break (offset 0) |
| Nightmare Busters (Europe) (Proto 2) (1994-09-04) | 120/last | 96.1454 | tie-break (offset 0) |
| Nightmare Busters (World) (Super Fighter Team) (Unl) | 120/last | 91.005 | tie-break (offset 0) |
| Pink Goes to Hollywood (Europe) | 120/last | 99.9282 | tie-break (offset 0) |
| REM (World) (Demo) (Aftermarket) (Unl) | 120/last | 96.5533 | tie-break (offset 0) |
| Ren & Stimpy Show, The - Veediots! (Europe) | 120/last | 92.7972 | tie-break (offset 0) |
| Rock 'N' Roll Racing (Europe) | 120/last | 95.5906 | tie-break (offset 0) |
| Rockman 7 - Shukumei no Taiketsu! (Japan) (Beta) | 120/last | 99.6803 | tie-break (offset 0) |
| SM Choukyoushi Hitomi Vol. 2 (Japan) (Unl) | 120/last | 97.0737 | tie-break (offset 0) |
| Sankyo Fever! Fever! - Pachinko Jikki Simulation Game (Japan) | 120/last | 96.8308 | tie-break (offset 0) |
| Shadowhawk (USA) (Proto) | 120/last | 97.3739 | tie-break (offset 0) |
| Shanghai II - Dragon's Eye (Europe) | 120/last | 88.4785 | tie-break (offset 0) |
| Shanghai II - Dragon's Eye (USA) | 120/last | 94.9053 | tie-break (offset 0) |
| Shin Shougi Club (Japan) | 400/first-both-rendered | 94.4926 | tie-break (offset 0) |
| Silva Saga II - The Legend of Light and Darkness (Japan) | 120/last | 97.1192 | tie-break (offset 0) |
| Star Glider (Japan) (Demo) | 120/last | 97.0447 | tie-break (offset 0) |
| Star Glider (Japan) (Demo) (1992-09-23) | 120/last | 97.0447 | tie-break (offset 0) |
| Super Battleship (Europe) | 120/last | 79.7622 | tie-break (offset 0) |
| Super Battleship (USA) | 120/last | 95.7086 | tie-break (offset 0) |
| Super Battletank 2 (Europe) | 120/last | 92.3469 | tie-break (offset 0) |
| Super Battletank 2 (Spain) | 120/last | 92.3469 | tie-break (offset 0) |
| Super Bomberman (Europe) | 120/last | 86.204 | tie-break (offset 0) |
| Super Bomberman 3 (Europe) | 120/last | 99.038 | tail probe (+44) |
| Super Conflict (Europe) | 120/last | 89.0241 | tie-break (offset 0) |
| Super Formation Soccer 95 - della Serie A (Japan) | 120/last | 99.4013 | tie-break (offset 0) |
| Super Formation Soccer 95 - della Serie A - UCC Xaqua Version (Japan) | 120/last | 99.4013 | tie-break (offset 0) |
| Super Full Metal Planet (Europe) (En) (Proto) | 120/last | 95.4973 | tie-break (offset 0) |
| Super Ghouls 'N Ghosts (Europe) | 120/last | 85.2504 | tie-break (offset 0) |
| Super Tetris 2 + Bombliss Gentei Ban (Japan) (En) | 120/last | 97.5141 | tie-break (offset 0) |
| Tetris Battle Gaiden (Japan) (Beta) | 120/last | 96.8982 | tie-break (offset 0) |
| Tetris Flash (Japan) (En) | 120/last | 97.1882 | tie-break (offset 0) |
| Toys - Let the Toy Wars begin! (Europe) | 120/last | 87.7978 | tie-break (offset 0) |
| Uniracers (USA) | 120/last | 99.1019 | tie-break (offset 0) |
| Unirally (Europe) | 120/last | 82.8767 | tie-break (offset 0) |
| Unirally (Europe) (Beta) | 120/last | 82.8767 | tie-break (offset 0) |
| Whirlo (Europe) | 120/last | 91.3809 | tie-break (offset 0) |

**Tail-probe changes vs the tie-break-only pass (21 rows).** One recovered to 100,
14 improved and 6 moved slightly lower (partial-overlap/boundary effects on
already-divergent streams; the required tie-break ordering is unchanged).

| Title | Tie-break-only -> final audio | Effect |
| --- | ---: | --- |
| 2048 (World) (Aftermarket) (Unl) | 36.9885 -> 53.6525 | improved |
| Clay Fighter (Europe) | 87.4721 -> 87.6157 | improved |
| Fighter's History - Mizoguchi Kikiippatsu!! (Japan) | 88.9413 -> 88.9347 | lower |
| Final Fantasy - Mystic Quest (USA) | 99.5777 -> 99.9335 | improved |
| Final Fantasy - Mystic Quest (USA) (Rev 1) | 99.5777 -> 99.9335 | improved |
| Final Fantasy USA - Mystic Quest (Japan) | 98.7517 -> 99.8146 | improved |
| Head-On Soccer (USA) | 51.9903 -> 52.0879 | improved |
| Hercules (USA) (Pirate) | 71.8606 -> 71.7026 | lower |
| HyperZone (Europe) | 93.206 -> 98.7248 | improved |
| Itou Hatasu Rokudan no Shougi Doujou (Japan) | 99.9765 -> 99.9984 | improved |
| Keeper (Japan) | 95.4903 -> 99.9945 | improved |
| Kirby's Fun Pak (Europe) | 87.6982 -> 97.3705 | improved |
| NFL Football Game (USA) (Proto) | 94.7443 -> 95.0774 | improved |
| Nosferatu (USA) | 23.1902 -> 23.1898 | lower |
| Peace Keepers, The (USA) | 94.5951 -> 94.6524 | improved |
| Star Trek - Deep Space Nine - Crossroads of Time (USA) (Beta 1) | 78.936 -> 79.0944 | improved |
| Stunt Race FX (USA) (Rev 1) | 54.6486 -> 54.5988 | lower |
| Super Bomberman 3 (Europe) | 99.037 -> 100.0 | recovered |
| Super Off Road (Europe) | 67.9724 -> 67.4353 | lower |
| Super Shadow of the Beast (USA) (Proto) | 95.5763 -> 97.1692 | improved |
| Wild Trax (Japan) (En) (Rev 1) | 54.6477 -> 54.5988 | lower |

**Remaining audio rows below 100 (114 rows, 113 unique contents).** They split
70 at 120/last, 33 at 400/first-both-rendered and 11 at 400/last; the two
`Radical Psycho Machine Racing (USA) (Beta)` rows share one SHA and both read
82.3966. Value buckets: 99.9-100: 8, 99-99.9: 14, 95-99: 21, 90-95: 12, 70-90: 32,
50-70: 17, <50: 10. These remain below 100 after both alignment fixes; the
sample captures (preserved under the evidence directory) show the classes below.

| Class | Sample rows and evidence |
| --- | --- |
| One side silent/missing audio | `Killer Instinct (USA) (Beta)` 58.7933@0: ares is all zero vs unko 52,686 nonzero samples (52,686/127,858 differing); `Clay Fighter (Europe)` 87.6157@-256: unko 0 nonzero vs ares 20,501 (offset boundary shortens the overlap; offset 0 87.4721); `N-Warp Daisakusen (World) (Aftermarket) (Unl)` 24.3536@0: unko 0 vs ares 97,788; `PowerFest 94 (USA) (Competition Cart, 10k points)` 25.2826@0: unko 0 vs ares 319,670. Alignment cannot create audio one engine never emitted. |
| Late-onset/tail differences on matching active audio | `16 Zhang Mahjong II - Xingzuo Nulang Pian (Hong Kong) (Unl)` 99.9061@0: 120/127,860 diffs all in the last quarter, first diff 105,116; `Borderline (World) (Aftermarket) (Unl)` 99.9789@0: 27 diffs (7+20 in the last two quarters); `Wario's Woods (Europe)` 95.5934@0: 6,763/153,474 diffs in the tail; `Big Sky Trooper (Europe)` 99.4155@0: 897 diffs in tail; `Final Fantasy - Mystic Quest (USA)` 99.9335@-4: 85 residual diffs after tail probe; `Itou Hatasu Rokudan no Shougi Doujou (Japan)` 99.9984@+2: 2 residual diffs. These are genuine timing/waveform residuals, not offset ties. |
| Localized or widespread active-audio divergence | `Smash Tennis (Europe)` 98.7152@0: 1,974 diff in second quarter; `NHL 97 (USA)` 97.928@0 (400/fbr): 8,835 diffs confined to second quarter; `Young Merlin (Europe)` 99.0324@+8 (400/fbr): 4,957 diffs across first half; `Super Battletank (Europe)` 61.0397@0: 59,794 diffs in second half; `Head-On Soccer (USA)` 52.0879 (400/last): 204,179/426,153; `Kouryuu Densetsu Villgust - Kieta Shoujo (Japan)` 19.026@-202 (400/fbr): 345,116/426,206 across all quarters; `Nosferatu (USA)` 23.1898@+25 (400/last): 327,525/426,408 across all quarters. |
| Alignment ambiguity on heavily divergent probes | The probe minimum still chooses spurious offsets on noisy mismatch probes: `Secret of Mana (Europe)` reports 27.8693@-2 (369,504/512,270) while offset 0 gives 212,709/512,272 = 58.4773%; the probe itself is ~99.7% different at both -2 and 0. `Kouryuu` picks -202, `Nosferatu` +25 (vs -16 23.1972), `Head-On Soccer` -255 (vs -15 52.0041); boundary offsets can also trim partial probe overlap (Clay Fighter -256 vs offset 0 87.4721). This affects residual scores only; the 92 recoveries are the measured result of the 2026-12-19 pass, not a guarantee that every exact PCM match is recovered. Fixing the residual score policy (e.g. ignoring nonzero offsets when probe mismatch is high) is a follow-up design decision, not changed here. |

**Recovered-row and remaining-row evidence files.** `/var/home/Lordra/.cache/opencode-work/snes-audio-2026-12-19/`
contains the initial ledger backup (`ledger-before-2026-12-19.jsonl`), tie-break-only
and final shard ledgers/logs (`ledgers-tiebreak-only-2026-12-19/`, `ledgers/`),
the manifests, `analysis-final-report.json`, and preserved audio + summary for the
21 sampled captures (`samples/`, `sample-audio/`, `sample-summary.json`).
