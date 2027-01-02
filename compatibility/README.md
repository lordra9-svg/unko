# Unko compatibility tracker

Static, evidence-based compatibility page for the independent Unko cores.
Published by `.github/workflows/pages.yml` at:

<https://lordra9-svg.github.io/unko/>

The page is grouped by system (NES, FDS, SNES, Nintendo 64, Nintendo 64DD).
Every row links to a
prefilled compatibility report based on
`.github/ISSUE_TEMPLATE/compatibility-report.yml`; no ROMs or firmware are
uploaded to the page or to issues.

## Current catalog (2026-11-25)

The catalog was imported from the local Myrient No-Intro tree after it was
copied to `refs/Minerva_Myrient`. It contains **21,983 archives** across five
systems:

| Set | Archives | Format |
|---|---:|---|
| NES Headered | 7,101 | `.nes` |
| NES Headerless | 7,104 | `.nes` / `.unh` |
| Famicom Disk System | 414 | `.fds` |
| Famicom Disk System QD | 304 | `.qd` |
| SNES | 4,642 | `.sfc` / `.smc` |
| Nintendo 64 BigEndian | 1,193 | `.z64` |
| Nintendo 64 ByteSwapped | 1,186 | `.v64` |
| Nintendo 64DD | 39 | `.ndd` / BIOS |

Each folder was audited against its No-Intro DAT. **15,650 archives matched a
DAT game** and use the DAT game name in `title`; the remaining 6,333 keep their
existing Myrient filename. Of the non-canonical archive names, **124 were
renamed** to the DAT name. A further 1,101 target names already existed and
were left untouched rather than overwriting a duplicate dump.

Every supported archive was then run for 30 frames with the selected core.
Headerless NES images, QD images and Nintendo 64DD disks are catalogued but
marked **Unsupported** until that load path exists. See
[`docs/library-scan.md`](../docs/library-scan.md) for the aggregate results.

## Files

| File | Purpose |
|---|---|
| `index.html` | Page shell, filters and status legend. |
| `styles.css` | Dark responsive theme. |
| `app.js` | Renders `games.json` into per-system sections. |
| `accuracy-policy.js` | Arbitration rules shared with `build_shortfall.py`. |
| `games.json` | Source of truth: systems, status definitions and game rows. |

`games.json` is deliberately plain JSON so it can be regenerated from a scan
or edited by hand:

```json
{
  "id": "snes-0123456789ab",
  "system": "snes",
  "title": "Game (USA)",
  "format": "SNES",
  "region": "USA / Canada",
  "revision": "",
  "mapping": "LoRom",
  "status": "runs",
  "frames": 30,
  "evidence": "Automated 30-frame load/run smoke (2026-11-25).",
  "tested": "2026-11-25",
  "sha256": "0123456789abcdef…",
  "issue": 123
}
```

- `system` must match an entry in `systems`.
- `status` must match an entry in `statuses`.
- `sha256` is the content identity used to join the page to scan results.
- `issue` is optional; when present the row links to that GitHub issue.
- `verified` means a reference gate passed. `runs` means only an automated
  load/run smoke completed; it is not a playability claim.
- `unsupported` means the format or required load path is not implemented yet.
- The page renders 200 rows per system initially; use **Show next 200** to
  reveal more, or search/status-filter to narrow the set. Click a game title
  or row to open its detail panel: current status, dump identity, smoke
  evidence, every oracle report and its metrics. The Game, Format, Region,
  Status and Accuracy headers sort the table; click again to reverse.

## Accuracy ledger

`accuracy-ares.jsonl` (**primary** ares NES, full 7,101-ROM pass),
`accuracy.jsonl` (secondary RustyNES NES) and `accuracy-snes.jsonl`
(ares SNES; 2026-12-13 refresh plus the 2026-12-15 corrected-alignment
re-measure of 66 rows, the 2026-12-15 timing follow-ups, the 2026-12-15 full
below-100 refresh of 130 rows, the 2026-12-19 full corrected refresh of the
remaining 4,114 rows and ST018 attach-gate re-measure, the 2026-12-19
tennis rescore, the 2026-12-19 layout-detection and DSP firmware-selection
re-measure, the 2026-12-19 raw-audio alignment tie-break/tail-probe
re-measure, the 2026-12-21 WAI-cadence + DSP echo `_readonly` full
re-measure, the 2026-12-21 controller shared-shift full re-measure, the
2026-12-22 0x69 deferred direct-direct compare I/O full rescan4, the
2026-12-22 remaining inline SPC700 I/O deference (`7155eb95`) full rescan5, the
2026-12-22 CPU lastCycle before final write fix (`966f995a`) full rescan6,
the 2026-12-23 CPU lastCycle IRQ/NMI poll phase fix (`87716678`, from
`5f842513`) full rescan7, the 2026-12-23 PLD lastCycle + V=0 IRQ
hcounter6 fix (`a61e685e`) full rescan8, the 2026-12-23 LoROM/ExLoROM
SRAM bank bit mapping fix (`647eeff8`) full rescan9, the 2026-12-23 OAM
biased-Y + `$213C` actual 2-clock latch + HDMA timing fix (`380157eb`) full
rescan10, the 2026-12-23 CGRAM low-byte latch fix (`e4cd52c3`) full
rescan11, the 2026-12-23 GSU RAM 0xFF power-on fix (`3449af71`) full
rescan12, the 2026-12-24 rescan18 full scan on `9bcbb703` (the scan did
not include the EVENT-CC92 competition-cart fix `8f24289a`; its results were
merged with that later fix; intermediate rescans 13-17 were superseded by
rescan18), the 2026-12-24 serial Derby Stallion 96 update
after the BSC-1A5M-02 3 MiB mapping fix `f704cd45`, the 2026-12-24 serial
PowerFest 94 update after the EVENT-PF94 board model `680f9acf`, the
2026-12-24 serial Super Siika update after the ares-performance CGRAM latch fix
`b7651a4c`, the 2026-12-24 serial Best of the Best update after the PPU
write-only register open-bus/MDR read fix `2d3d8f06`, the 2026-12-24
serial Pagemaster update after the HTIME=0 H-IRQ poll alignment fix
`73f39740` (none a second full rescan), and the 2026-12-24 rescan19 full scan
on `aab158a8` (timer-2 reset on `$F1` writes) that re-measured all 4,317
rows after those serial updates:
current ledger 4,317 rows, 4,299 scored, **4,289 exact video (99.8%)**,
**4,292 audio exact over all rows (4,290 scored; 99.8%)**, **4,281 both exact
(99.6%)**, **10 video rows below 100 (9 unique contents)**, **9 audio rows
below 100 (9 unique contents)**, 18 unscored, 0 errors) are resumable
per-ROM oracle ledgers. A row is corrected in place when a measurement is re-taken or a
harness defect is found: its measurement fields and `tested` date change,
while its identity (`sha256`, `title`) does not. Git history is the audit
trail for what a row said before and when it changed, and the page shows the
latest measurement per ROM. An existing row therefore means "measured at
`tested`", not "never touch again". A correction that changes a score must say
why in the commit message, and a defect-driven re-score must quote the
before/after. The page shows **A** first and sorts by the ares score when
available. The NES geometry metric is palette-independent; the “steady”
percentage starts at frame 30. Audio is not scored for NES because ares and
RustyNES expose differently filtered host streams. Ares NES completed with
7,069 measured / 32 errors; 4,370 measured ROMs (61.8%) reach 100% by the
relevant metric (NTSC steady geometry; calibrated PAL final-frame pixel). See
[`docs/accuracy-campaign.md`](../docs/accuracy-campaign.md).
The SNES rows record their own `frames` and `frame_rule`. The 2026-12-13 pass
used the 120-frame final frame for 4,083 rows and the existing 400-frame rules
for the rest. That pass used an interim capture rule that skipped the first
ares present (`ARES_SKIP_POWERON=1`) and captured one extra present, comparing
the last frame. That rule was compensating for the DMA frame-boundary overrun
fixed in `8a4df685` and for the mistaken assumption that ares' first callback
was a power-on frame our core never presents. Corrected on 2026-12-15: ares'
first present matches unko frame 0 (Gokinjo Boukentai frame 0 at `FRAMES=1`
scores 100.000%), so the runner captures `FRAMES` presents without
`ARES_SKIP_POWERON` and compares the last frame index N with N. Under the
interim rule, 59 of the 65 held rows returned to 100 and 6 kept residuals.
Re-measured on 2026-12-15 under the corrected rule (capture `FRAMES`, no
`ARES_SKIP_POWERON`), the 65 `frame_rule: last` rows plus Morita Shougi 2 were
updated in place: 4,292 scored, 4,158 exact and 134 below 100. Hong Kong '97
and Super Mario World 2 - Yoshi's Island (Europe) returned to 100.000%;
Sonic Blast Man II (99.845), Super Professional Baseball II (99.003), Super
Cup Soccer (99.297) and Super Goal! (99.416) remain below 100, while Donald in
Maui Mallard (93.492), Hayazashi Nidan Morita Shougi (91.614), Res Arcana
(96.221) and Morita Shougi 2 (94.132) are remaining core-timing residuals
under the corrected alignment, not harness offsets. Only those 66 rows used the
corrected no-skip capture rule at that point; the remaining 2026-12-13 rows
were re-measured in the 2026-12-19 full corrected refresh below.

A later 2026-12-15 follow-up re-measured the two Morita rows after the ST018
ARM cycle-timing alignment, DRAM refresh/HDMA phase alignment and HDMA
idle-edge APU peer synchronization: Hayazashi Nidan Morita Shougi (Japan) and
Hayazashi Nidan Morita Shougi 2 (Japan) now measure 100.000% video and audio
at 120 frames under the corrected no-skip rule. After that Morita pass the
ledger stood at 4,292 scored, 4,160 exact and 132 below 100. A further
2026-12-15 follow-up after the ST018/DRAM/HDMA timing fixes and the ares-exact
auto-joypad start edge (`counter_cpu` edge, vdisp and hcounter range) and NMI
latch/hold timing fixes re-measured Donald in Maui Mallard (Europe) and Res
Arcana - Diana Ray - Uranai no Meikyuu (Japan) to 100.000% video and audio at
120 frames under the corrected no-skip rule. The 8-title regression has all
videos at 100.0, with Super Metroid, Donkey Kong Country and Secret of Mana
audio at 100.0. A full 2026-12-15 below-100 refresh re-measured all 130
below-100 rows under the corrected no-skip rule (116 at 120 frames, 14 at 400
frames): 62 moved to 100.000% video, 60 kept the same below-100 score and 8
changed while staying below 100 (Hameln no Violin Hiki 94.514 -> 94.362,
Power Rangers Zeo - Battle Racers 97.393 -> 92.892 and World Class Rugby
(Europe) (Beta) 59.199 -> 52.300 moved lower; only below-100 rows were
selected, so no previously perfect ledger row was altered and perfect rows
were not re-measured). The
ledger at that point stood at 4,292 scored, 4,224 exact (98.4%), 4,018
audio exact (93.6%), 3,958 both exact (92.2%) and 68 below 100 (66 unique
contents); the remaining 2026-12-13 rows were re-measured in the 2026-12-19
full corrected refresh below.
All 49 rows that reported harness errors are resolved. The hires rows were
recovered by a DMA fix, not by the comparator: unko's mode-4 DMA added the whole
transfer index to the B-bus address instead of the 2-bit position within the
4-byte group, so a long transfer to $2116 drifted through $211A-$2133 and
spuriously wrote SETINI (turning hires and interlace on). With the B offset
masked, 16 of the 19 affected rows measure: 15 at 100.000, Nintama Rantarou 2 at
96.429 and SD Hiryuu no Ken at 98.439. The three remaining tennis rows (Smash
Tennis Europe and Beta, Super Family Tennis) were geometry-unsupported because
unko returned $FFFF on the standard-pad JOY3/JOY4 auto-poll lines ($421C-$421F)
while ares, MesenCE, Mednafen and the hardware documentation give $0000 with no
multitap; the 2026-12-19 auto-poll fix and rescore scored them 100.000 video
(Smash Tennis audio 98.7152 twice, Super Family Tennis audio 100.000).

The 2026-12-19 full corrected refresh re-measured the 4,114 rows still carrying
2026-12-13 measurements and exposed 14 video regressions and 15 newly unscored
rows from an ungated ST018 firmware attach (`Snes::load_st018_firmware`);
gating it on `header().is_st018()` restored all 14 videos and rescored all 15
rows. The 116 SA-1, GSU and ST018 rows were re-measured under the corrected
alignment, 37 ledger lines changed and 79 were byte-identical. The three tennis
rows were then re-measured on the fixed core at 120/last and their
`geometry-unsupported` rows were replaced in place.

Current ledger state: 4,317 rows, 4,299 scored, **4,289 exact video (99.8%)**,
**4,292 audio exact over all rows (4,290 scored; 99.8%)**, **4,281 both exact
(99.6%)**, **10 video rows below 100 (9 unique contents)**, **9 audio rows
below 100 (9 unique contents)**, 18 unscored, 0 errors and 0
geometry-unsupported. The 2026-12-19 layout-detection fix (38 ledger rows
re-measured, 17 below-100 rows recovered), the DSP firmware-selection fix
(44 DSP-family rows re-measured, Planet's Champ and Top Gear 3000 (Europe)
recovered) and the raw-audio alignment fix (206 audio-below-100 rows
re-measured, 92 rows recovered to 100.000 audio) are described in
`docs/plans/snes-zero-triage.md`; the 2026-12-21 full refresh after the WAI
cadence + DSP echo `_readonly` fixes re-measured the whole scored ledger (5
audio rows gained 100, 2 stale Krusty video rows corrected to 1.454, and
Rockfall/Zombies stale rows corrected; 3 rescan concurrency artifacts were
re-run serially at 100/100), and the 2026-12-21 full rescan3 after the
controller auto-poll shared-shift fix (`56be9e8c`) recovered 16 audio rows and
4 video rows to 100, improved Doom and NHL 96 without reaching 100, skipped 3
stale pass-B method rows, and kept the serial-verified video rows and Super
Power League 4 at 100. The 2026-12-22 full rescan4 after the 0x69 deferred
direct-direct compare I/O fix (`ff58a6bb`) re-measured all 4,317 rows: 5
audio rows gained 100 (Borderline (World) (Aftermarket) (Unl), Little Medusa
(USA) (Aftermarket) (Unl), Little Medusa (USA) (Demo) (Aftermarket) (Unl),
Super Shadow of the Beast (USA) (Proto), Wario's Woods (Europe)), HyperZone
(Europe) 98.7248 -> 99.493, The Pagemaster (USA) 70.3226 -> 89.2848 and Star
Trek - Deep Space Nine - Crossroads of Time (USA) (Beta 1) 79.0944 -> 98.9066
improved without reaching 100, video was unchanged, and no row regressed;
4 stale pass-B method changes were skipped. The 2026-12-22 full rescan5 after
deferring the remaining inline SPC700 I/O reads to access clocks (`7155eb95`)
re-measured all 4,317 rows: 11 audio rows gained 100 (Big Sky Trooper
(Europe), Fun 'n Games (Europe), Head-On Soccer (USA), Kouryuu Densetsu
Villgust - Kieta Shoujo (Japan) and (Japan) (Rev 1), Kunio no Oden (Japan)
and (Japan) (Beta), Lion King, The (Japan) and (World) (Ja) (Disney Classic
Games), Noughts & Crosses (USA) (Possible Proto) (Nintendo Gateway System),
Super Family Gelaende (Japan) (NP)), 2 video rows gained 100 (Super Formation
Soccer 94 - World Cup Edition (Japan) and Super Formation Soccer 94 - World
Cup Final Data (Japan)), Air Cavalry (Europe) 97.5733 -> 99.2194 and Isozuri -
Ritou Hen (Japan) 78.3638 -> 82.2353 improved without reaching 100, Doom
(USA) 92.5264 -> 92.5262 was a 1-sample non-exact change, 4 stale pass-B
method rows were skipped, and serial reverify confirmed Hercules (USA)
(Pirate) remained 100 video (71.7026 audio) and Wizardry VI remained 100
audio; the two video gains and the 11 enhancement-chip rows were kept. The
2026-12-22 full rescan6 after the CPU lastCycle before final write fix
(`966f995a`) re-measured all 4,317 rows: 21
audio rows gained 100 (16 Zhang Mahjong II - Xingzuo Nulang Pian (Hong Kong)
(Unl), 2048 (World) (Aftermarket) (Unl), Garry Kitchen's Super Battletank -
War in the Gulf (USA) (Rev 1), HyperZone (Europe), Keeper (Japan), Monster
Maker III - Hikari no Majutsushi (Japan), Monster Maker Kids - Ousama ni
Naritai (Japan), NHL 96 (USA), Shougi Saikyou (Japan), Star Trek - Deep Space
Nine - Crossroads of Time (USA) (Beta 1), Stone Protectors (USA), Stone
Protectors (World) (Steam), Super Battletank (Europe), Super Battletank
(Japan), Super Famista 4 (Japan) and (Japan) (Rev 1), Super Punch-Out!!
(Japan) (NP), (USA) and (World) (GameCube), Tactical Soccer (Japan), Young
Merlin (Europe)); Fighter's History - Mizoguchi Kikiippatsu!! (Japan)
improved 88.9347 -> 88.9395, while Nigel Mansell F-1 Challenge (Japan) 96.91
-> 91.8084, Nigel Mansell's World Championship Racing (Europe) (Rev 1) 84.234
-> 98.3727, (Germany) (En) 89.511 -> 88.3882 and (USA) 94.7192 -> 91.8651
stayed non-exact. Video was unchanged; Mortal Kombat II Kyuukyoku Shinken's
capture failure was serial-reverified 100/100, 4 stale pass-B method rows
were skipped, and 11 enhancement-chip rows were kept. The 2026-12-23 full
rescan7 after the CPU lastCycle IRQ/NMI poll phase fix (`87716678`, from
`5f842513`) re-measured all 4,317 rows: 17 audio rows gained 100
(Fighter's History - Mizoguchi Kikiippatsu!! (Japan), Goal! (USA), Jungle
Strike - Uketsugareta Kyouki (Japan), Lemmings 2 - The Tribes (USA),
Mega-lo-Mania (Europe) (En,Fr,De) (Beta), Nosferatu (Japan), Nosferatu (USA),
Peace Keepers, The (USA), Secret of Mana (Europe), Secret of Mana (Europe)
(Rev 1), Street Fighter II (Japan), Street Fighter II (Japan) (Capcom Town),
Street Fighter II (Japan) (Virtual Console), Super Buster Bros. (USA), Super
Buster Bros. (USA) (Beta), Super Buster Bros. (USA) (Rev 1) (Beta) and Super
Pang (Japan)), with one exact audio regression (Mega-lo-Mania (Europe)
(En,Fr,De) 100 -> 99.8421, serial-reverified); 5 video rows gained 100
(Krusty's Super Fun House (Europe) and (Europe) (Rev 1) 1.454 -> 100,
Nosferatu (Japan) 99.503 -> 100, Super Professional Baseball II (Japan)
99.547 -> 100, World Class Rugby (Europe) (Beta) 52.3 -> 100) and both Star
Glider (Japan) (Demo) and Star Glider (Japan) (Demo) (1992-09-23), which
share SHA d8f3b252d6af, lost 100 -> 99.972 (serial-reverified); non-exact
changes were Nigel Mansell F-1 Challenge (Japan)
91.8084 -> 91.0188, Nigel Mansell's World Championship Racing (Europe)
84.1923 -> 99.9629, (Germany) (En) 88.3882 -> 89.511, (USA) 91.8651 ->
91.8099, The Pagemaster (USA) 89.2848 -> 96.9201, Stunt Race FX (USA) (Rev 1)
54.5988 -> 54.5977 and Wild Trax (Japan) (En) (Rev 1) 54.5988 -> 54.6009.
Four stale pass-B method rows were skipped, 11 enhancement-chip rows were
kept, and serial rechecks confirmed the Mega-lo-Mania loss, Nigel Europe,
Pagemaster, and the Krusty/World Class Rugby/Nosferatu/SPBII/Star Glider
video changes at their correct frames/rules. The 4,250 exact-audio target is
now met, with 4,261 exact audio rows (11 rows above target). The 2026-12-23
full rescan8 after the PLD lastCycle + V=0 IRQ hcounter6 fix (`a61e685e`)
re-measured all 4,317 rows: the only changed row is Mega-lo-Mania (Europe)
(En,Fr,De) audio 99.8421 -> 100.0, serial-verified at 400/first-both-rendered
(4,262 exact audio over all rows, 4,260 scored; 4,223 both exact); video was
unchanged at 4,257, 4 stale pass-B method rows were skipped and the 11
enhancement-chip rows were kept. The 4,250 exact-audio target is met at 12
rows above target. The 2026-12-23 full rescan9 after the LoROM/ExLoROM SRAM
bank bit mapping fix (`647eeff8`) re-measured all 4,317 rows: the only
changed scored row is Thoroughbred Breeder III (Japan) video 99.608 -> 100.0,
serial-verified (4,258 exact video, 4,224 both exact, 41 video rows below 100
/ 39 unique contents); audio was unchanged at 4,262 over all rows (4,260
scored, 39 audio rows below 100 / 38 unique contents). Picross NP Vol. 6 and
Super Turrican 2 Beta2 capture failures were serial-reverified 100/100, 4
stale pass-B method rows were skipped and the 11 enhancement-chip rows were
kept. The 2026-12-23 full rescan10 after the OAM biased-Y + `$213C` actual
2-clock latch + HDMA timing fix (`380157eb`) re-measured all 4,317 rows: 7
audio rows gained 100 (Ashita no Joe (Japan), Nigel Mansell F-1 Challenge
(Japan), Nigel Mansell's World Championship Racing (Europe), (Europe) (Rev 1),
(Germany) (En), (USA) and Troddlers (USA)) and 3 video rows gained 100 (Star
Glider (Japan) (Demo) and (Demo) (1992-09-23) 99.972 -> 100, Shodan Morita
Shougi (Japan) 91.445 -> 100; serial-verified). Non-exact changes were
Daibakushou Jinsei Gekijou - Dokidoki Seishun Hen (Japan) 95.7377 -> 95.7126,
Hercules (USA) (Pirate) 71.7026 -> 71.601 and Pipe Dream (Japan) 71.0171 ->
68.3673 (all still non-exact). Four stale pass-B method rows were skipped and
the 11 enhancement-chip rows were kept; Aladdin 2000 capture failed but the
row was already unscored. The 4,250 exact-audio target is met at 19 rows above
target. The 2026-12-23 full rescan11 after the CGRAM low-byte latch fix
(`e4cd52c3`) re-measured all 4,317 rows: 3 video rows gained 100 (Bug's Life,
A (USA) (Pirate) 89.732 -> 100, Emmitt Smith Football (USA) 99.721 -> 100,
Porky Pig's Haunted Holiday (USA) (Beta 2) (Subgames) 79.688 -> 100); Super
Siika (World) (Aftermarket) (Unl) improved 60.915 -> 61.731 without reaching
100; the 4 stale pass-B method rows (Hayazashi Nidan Morita Shougi (Japan),
Mega Man X2 (USA), Mega Man X3 (USA), Power Rangers Zeo - Battle Racers
(USA)) were skipped so their existing 120/last method and values remain
(Morita, X2, X3 and Power Rangers Zeo - Battle Racers all stay 100 video,
including Zeo's 100.0 video), while the fresh pass-B rows had proposed 400
frames; audio was unchanged. The 11 enhancement-chip rows were kept, and
Aladdin 2000's capture failure left its already-unscored row unscored. Exact
video is now 4,264, both exact 4,237 and 35 video rows below 100 (34 unique
contents); the 4,250 exact-audio target remains met at 19 rows above target.
The 2026-12-23 full rescan12 after the GSU RAM 0xFF power-on fix (`3449af71`)
re-measured all 4,317 rows: Super Mario World 2 - Yoshi's Island (Europe)
(En,Fr,De) video gained 100 (99.475 -> 100.0); Stunt Race FX (USA) (Rev 1)
audio improved 54.5977 -> 70.4609 and Wild Trax (Japan) (En) (Rev 1) audio
improved 54.6009 -> 69.7459 (both still non-exact). Two transient full-rescan
oracle capture failures were serially re-verified at 100.0 video / 100.0 audio
and restored: Pachi-Slot Land - Pachipachi Coin no Densetsu (Japan) and Sonic
The Hedgehog (USA) (Pirate) (Alt). The 4 stale pass-B method rows
(Hayazashi Nidan Morita Shougi (Japan), Mega Man X2 (USA), Mega Man X3 (USA),
Power Rangers Zeo - Battle Racers (USA)) were skipped so their existing
120/last rows remain; the 11 enhancement-chip rows were kept and Aladdin
2000's capture failure left its already-unscored row unscored. Exact video is
now 4,265, audio exact is unchanged at 4,269 over all rows (4,267 scored),
both exact is 4,238 and below-100 video rows are 34 (33 unique contents);
the 4,250 exact-audio target remains met at 19 rows above target. The
2026-12-24 rescan18 full scan on `9bcbb703` (direct colour `6aebf52e`, HDMA
live state `0885511e`, mosaic `f3d713db`, display power-on `ebd0c84c`,
open-bus MDR `7e7440de`, mode7 hflip `7f5659f7`, vblank re-arm `9bcbb703`)
re-measured all 4,317 rows and was merged with the EVENT-CC92 competition-cart
fix `8f24289a` (intermediate rescans 13-17 were superseded and are not
recorded as ledger history): 16 video rows gained 100 (Ardy Lightfoot (Japan)
95.592 -> 100, Blues Brothers, The (Japan) (En) 97.618 -> 100, Blues Brothers,
The (USA) 97.543 -> 100, Deae Tonosama Appare Ichiban (Japan) 0 -> 100,
Energy Breaker (Japan) 13.395 -> 100, Hameln no Violin Hiki (Japan) 94.362 ->
100, Hanafuda Ou (Japan) 92.777 -> 100, Itoi Shigesato no Bass Tsuri No. 1
(Japan) 99.648 -> 100, JWP Joshi Pro Wres - Pure Wrestle Queens (Japan) 90.47
-> 100, Nakajima Satoru Kanshuu - Super F-1 Hero (Japan) 9.375 -> 100,
Pachinko Monogatari - Pachi-Slot mo Aru deyo!! (Japan) 96.917 -> 100,
Rin Kaihou Kudan no Igo Taidou (Japan) 93.715 -> 100, Romance of the Three
Kingdoms II (USA) 98.314 -> 100, Super Sangokushi II (Japan) and (Rev 1) 96.6
-> 100, Wondrous Magic (Japan) 95.592 -> 100) and 8 audio rows gained 100
(Deae Tonosama Appare Ichiban (Japan) 99.4291 -> 100, Hana no Keiji - Kumo no
Kanata ni (Japan) 89.3343 -> 100, Nintendo Campus Challenge 1992 (USA, Europe)
(Competition Cart) 99.5988 -> 100, Nintendo Challenge (Japan) (En)
(Competition Cart) 99.5988 -> 100, Radical Psycho Machine Racing (USA) (Beta)
and (Beta) (1991-08-14) 82.3966 -> 100, Super Bases Loaded (USA) 62.5612 ->
100, Super Professional Baseball (Japan) 92.7256 -> 100). Non-exact audio
shifts were Hercules (USA) (Pirate) 71.601 -> 71.1156 and Pipe Dream (Japan)
68.3673 -> 70.9999. The three affected rows Nintendo Challenge (Japan),
Nintendo Campus Challenge 1992 and Magical Quest (Europe) (Rev 1) were
serially re-verified on `8f24289a` at 100.0 video/audio; without EVENT-CC92
the competition carts showed 0 video / 68.6 audio. The 4 stale pass-B method
rows (Hayazashi Nidan Morita Shougi, Mega Man X2 (USA), Mega Man X3 (USA),
Power Rangers Zeo - Battle Racers (USA)) were skipped, retaining their
120/last rows at 100.0; the 11 enhancement-chip rows were kept and Aladdin
2000's capture failure left its already-unscored row unscored. At rescan18
exact video is 4,281, audio exact is 4,277 over all rows (4,275 scored), both
exact is
4,261 and below-100 rows are 18 video (17 unique contents) and 24 audio (24
unique contents); the 4,250 exact-audio target is met at 27 rows above target.
The 2026-12-24 BSC-1A5M-02 3 MiB mapping fix (`f704cd45`) was applied serially
after rescan18 (not a second full rescan): Derby Stallion 96 (Japan) video went
68.867 -> 100.0 (audio 100.0, serial-verified at 120 frames), while Sound Novel
Tsukuru (Japan) was already 100/100 without change. Exact video is now 4,282,
audio exact is 4,277 over all rows (4,275 scored), both exact is 4,262 and
below-100 rows are 17 video (16 unique contents) and 24 audio (24 unique
contents); the 4,250 exact-audio target remains met at 27 rows above target.
The 2026-12-24 EVENT-PF94 PowerFest 94 competition board model (`680f9acf`) was
applied serially after rescan18 (not a second full rescan): both PowerFest 94
(USA) Competition Cart rows (1m and 10k points) went 71.402 -> 100.0 video and
25.2826 -> 100.0 audio at 400 frames, serial-verified on the final binary. That
is +2 exact video, +2 exact audio over all rows (+2 scored) and +2 both exact:
exact video is now 4,284, audio exact is 4,279 over all rows (4,277 scored),
both exact is 4,264 and below-100 rows are 15 video (14 unique contents) and
22 audio (22 unique contents); the 4,250 exact-audio target is met at 29 rows
above target (all rows).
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
Sailor Moon - Another Story (Japan) 65.5647 -> 100, Daibakushou Jinsei Gekijou -
Dokidoki Seishun Hen (Japan) 95.7126 -> 100, Doom (USA) 92.5262 -> 100,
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
already-unscored row unscored. At rescan19 exact video is 4,288, audio exact is
4,290 over all rows (4,288 scored), both exact is 4,279 and below-100 rows are
11 video (10 unique contents) and 11 audio (11 unique contents); the 4,250
exact-audio target is met at 40 rows above target (all rows).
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
The complete triage of the original 69
video below-100 rows is there. The 18 unscored rows are 15 non-game/unloadable images
(11 enhancement-chip/BIOS images: CX4, DSP1, DSP1 B, DSP2, DSP3, DSP4, ST010,
ST011, ST018, Super Game Boy SGB-CPU and Super Game Boy 2 SGB2-CPU; the
headerless Satellaview program with two Cassette Kensaki title rows sharing one
SHA; and 2 8 KiB throughput dumps, Super 8 and Tri-Star) plus 3 real game rows
with no score: Aladdin 2000 (USA) (Pirate) (`ares-capture-failed`), Natsume
Championship Wrestling (USA) (`uniform: "excluded"`, blank-differing) and
Pocky & Rocky (USA) (`ours-never-rendered`, 0 unko vs 297 ares rendered
frames). None is counted below 100. Focused revalidation on the fixed core
reproduced all three game rows. Full classification and evidence are in
`docs/plans/snes-zero-triage.md` (2026-12-19).

## Arbitration display

The page applies the same two arbitration rules as
[`tools/ares-nes-accuracy/build_shortfall.py`](../tools/ares-nes-accuracy/build_shortfall.py):
`ares-outlier` rows get an effective 100%, and `unko-wins` rows get 100% only
when at least two of ares/Mesen/FCEUX/Mednafen are at 99.9% or higher. A `*`
next to the accuracy marks such a row; the raw ares value stays visible on the
row, and the verdict with every engine value is in the row's detail panel.
As of 2026-12-05 this covers 99 measured rows (98 unique ROM contents).

## How to test a game

System-level commands are shown on the page. For a single SNES image:

```sh
cargo run --release -p unko-cli -- snes "game.sfc" \
  --frames 600 --ipl ipl.rom --frame-out shot.ppm
```

For a batch library:

```sh
cargo run --release -p xtask -- snes-scan \
  --dir roms/snes --frames 300 --batch 5 --csv out.csv
```

The general smoke runner used for this catalog:

```sh
cargo run --release -p xtask -- compat-scan \
  --system snes --format SNES --core snes \
  --input roms/snes --frames 30 --out smoke.jsonl
```

The N64 real-cartridge gate is documented in
[`docs/n64-validation.md`](../docs/n64-validation.md). Firmware (FDS BIOS,
SNES IPL, CX4/DSP-1/ST018) is user-supplied and is never committed.

## Reporting a result

1. Test with a named commit/release.
2. Open **Report a game** on the page, or use the issue form directly.
3. Include the dump SHA-256, region/revision, mapper or coprocessor, frontend,
   and the furthest verified state.
4. Do not attach ROMs, BIOS/firmware images or commercial save states.

Maintainers can move the row's `status` after triage and link the GitHub issue
number in `issue`. The generated page is static; rebuild/redeploy after editing
`games.json` (the Pages workflow triggers on changes under `compatibility/`).
