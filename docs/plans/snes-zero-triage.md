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