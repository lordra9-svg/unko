# NES games not at 100% accuracy (ares primary)

Generated from `compatibility/accuracy-ares.jsonl` - **ares** primary, 120 frames. RustyNES remains secondary.

**Metric:** newly re-run letters use the NES palette-index agreement over frames 30+ (`video_pct`); records not yet revisited keep their historical steady-geometry or final-frame value.

**ares-outlier (PAL, 2026-12-05):** one of the two reclassification rules. A PAL row is reclassified when Unko agrees with **both** Mesen and FCEUX at >= 99.9% while ares disagrees. Such a row gets an explicit effective score of 100.0 (`score_source=arbitration:ares-outlier`) and leaves the below-100 list; `video_pct` is unchanged. Rows marked `oracle-failure` or `unresolved` keep their ares score and stay below 100. This rule reclassified **88** measured rows.

**unko-wins (2026-12-05):** the second rule. A row is reclassified when its `arbitration.verdict` is `unko-wins` and at least **two** of the four recorded unko-vs-engine values (`ares`, `mesen`, `fceux`, `mednafen`) are >= 99.9%. Any two count, and `ares` is one of the four: Super Spike V'Ball qualifies on ares + Mesen, while the rows confirmed by Mesen + Mednafen do not involve ares. Such a row gets an explicit effective score of 100.0 (`score_source=arbitration:unko-wins`); `video_pct` is unchanged. A row with only one agreeing engine stays below 100. This rule reclassified **18** measured rows on 2026-12-05. Together the two rules account for **106** of the measured rows; ares remains the primary oracle for every row that no rule reclassifies.

**Counting:** each distinct ROM content (identified by its SHA-256) is counted once. Re-release SKUs that share a SHA-256 are collapsed to their lowest-scoring representative, so a failure can never be hidden. Today 2,853 policy-eligible measured rows collapse to 2,644 unique contents (209 duplicate re-releases).

- NES archives: **7101**
- Measured rows (policy-eligible): **2853**
- Unique measured contents (SHA-256): **2644**
- Duplicate re-releases collapsed: **209**
- Reclassified by ares-outlier arbitration: **88**
- Reclassified by unko-wins arbitration: **18**
- Measured contents with the palette-index metric: **2644**
- Below 100% by the relevant ares metric (unique contents): **126**
- Ignored tagged dump rows below 100%: **1809**
- No measurement / oracle error: **36**
- Ignored tagged dumps with errors: **29**
- Total needing attention: **162**

| Band | Games |
|---|---:|
| 0-50% | 0 |
| 50-90% | 0 |
| 90-99% | 13 |
| 99-100% | 113 |

Full list: [`nes-accuracy-not-100.csv`](nes-accuracy-not-100.csv)

## Worst 50 measured games

| Accuracy | Metric | Game |
|---:|---|---|
| 93.17% | index | Dynamite Bowl (Japan) (En) (Rev 1) |
| 93.96% | index | Iron Tank - The Invasion of Normandy (USA) |
| 94.15% | index | Nintendo NTF2 Test Cartridge (USA) (Test Program) |
| 94.51% | index | Dynamite Bowl (Japan) |
| 95.10% | index | Bakushou!! Jinsei Gekijou 2 (Japan) |
| 95.27% | index | Back to the Future Part II & III (USA) |
| 95.81% | index | Yoshi (USA) |
| 95.83% | index | America Daitouryou Senkyo (Japan) |
| 96.81% | index | Famicom Jump II - Saikyou no 7 Nin (Japan) |
| 97.41% | index | Tenka no Goikenban - Mito Koumon (Japan) |
| 97.64% | index | Iron Tank - The Invasion of Normandy (Europe) |
| 98.60% | index | Dragon Ball Z - Kyoushuu! Saiya Jin (Japan) |
| 98.76% | index | Flying Hero (Japan) |
| 99.16% | index | Ninja JaJaMaru's Big Adventure (USA) (Retro-Bit Generations) |
| 99.19% | index | Digital Devil Story - Megami Tensei (Japan) |
| 99.19% | index | Digital Devil Story - Megami Tensei (Japan) (Rev 1) |
| 99.19% | index | Digital Devil Story - Megami Tensei (Japan) (Rev 1) (Namcot Collection) |
| 99.28% | index | Robin Hood - Prince of Thieves (USA) (Rev 1) |
| 99.39% | index | Dragon Spirit - Aratanaru Densetsu (Japan) |
| 99.39% | index | Dragon Spirit - Aratanaru Densetsu (Japan) (Namcot Collection) |
| 99.46% | index | Hyper Olympic (Japan) (En) (Genteiban!) |
| 99.46% | index | Super Spy Hunter (USA) |
| 99.51% | index | Battle Formula (Japan) |
| 99.52% | index | Super Spy Hunter (Europe) |
| 99.71% | index | Dragon Ball Z - Kyoushuu! Saiya Jin (Japan) (Rev 1) |
| 99.72% | index | Jetsons, The - Cogswell's Caper (Europe) |
| 99.73% | index | Adventures of Bayou Billy, The (USA) |
| 99.73% | index | Adventures of Bayou Billy, The (USA) (Virtual Console) |
| 99.80% | index | Overlord (USA) |
| 99.82% | index | Tecmo Bowl (Japan) |
| 99.82% | index | Tecmo Bowl (USA) (Rev 1) |
| 99.82% | index | Tecmo Bowl (World) (Rev 1) (Virtual Console, Classic Mini, Switch Online) |
| 99.83% | index | Win, Lose or Draw (USA) |
| 99.84% | index | Kaiketsu Yanchamaru 2 - Karakuri Land (Japan) |
| 99.86% | index | Conquest of the Crystal Palace (USA) |
| 99.87% | index | Side Pocket (Europe) |
| 99.88% | index | Adventures of Bayou Billy, The (Europe) |
| 99.89% | index | City Connection (Europe) |
| 99.90% | index | Hissatsu Shigoto Nin (Japan) |
| 99.91% | index | Battletoads-Double Dragon (USA) |
| 99.92% | index | Eliminator Boat Duel (World) (Evercade) |
| 99.93% | index | Just Breed (Japan) |
| 99.94% | index | Days of Thunder (USA) |
| 99.95% | index | Tokoro-san no Mamoru mo Semeru mo (Japan) |
| 99.96% | index | Super Pitfall (Japan) |
| 99.96% | index | Super Pitfall (USA) |
| 99.96% | index | Tecmo Bowl (USA) |
| 99.96% | index | Heracles no Eikou II - Titan no Metsubou (Japan) |
| 99.97% | index | Major League Baseball (USA) |
| 99.97% | index | Major League Baseball (USA) (Rev 1) |

## No measurement / oracle errors

| Game | Error |
|---|---|
| 8 Eyes (USA, Europe) (Pixel Heart) | ares capture is a uniform blank frame (board unsupported by the oracle) |
| Battletoads-Double Dragon (USA, Europe) (Retro-Bit) | ares capture is a uniform blank frame (board unsupported by the oracle) |
| Bionic Commando (USA) (Capcom Classics Mini Mix) | ares capture is a uniform blank frame (board unsupported by the oracle) |
| Bionic Commando (USA) (Capcom Classics Mini Mix) [b] | ares capture is a uniform blank frame (board unsupported by the oracle) |
| Controller Test Program (Japan) (En) (Test Program) | ours: unko: invalid ROM: image truncated: expected 40976 bytes, got 16400 |
| Data East All-Star Collection (USA) (Retro-Bit) | no scored frames (all frames excluded) |
| David Crane's A Boy and His Blob - Trouble on Blobolonia (USA) (Limited Run Games) | ares capture is a uniform blank frame (board unsupported by the oracle) |
| Exploding Fist (USA) | no scored frames (all frames excluded) |
| Galaxian (Japan) | ours: unko: invalid ROM: image truncated: expected 40976 bytes, got 16400 |
| Galaxian (Japan) (En) | ours: unko: invalid ROM: image truncated: expected 40976 bytes, got 16400 |
| Galaxian (Japan) (En) (Rev 1) | ours: unko: invalid ROM: image truncated: expected 40976 bytes, got 16400 |
| Galaxian (Japan) (Rev 1) | ours: unko: invalid ROM: image truncated: expected 40976 bytes, got 16400 |
| Galaxian (World) (Namcot Collection, Namco Museum Archives Vol 1) | ours: unko: invalid ROM: image truncated: expected 40976 bytes, got 16400 |
| Galaxian (World) (Rev 1) (Evercade) | ours: unko: invalid ROM: image truncated: expected 40976 bytes, got 16400 |
| Idemitsu - Space College - Kikenbutsu no Yasashii Butsuri to Kagaku (Japan) | ares capture is a uniform blank frame (board unsupported by the oracle) |
| Kid Dracula (World) (Castlevania Anniversary Collection) | header declares mapper 23 submapper 2 (VRC4e) but the re-release does not run on that board; the original Akumajou Special with the same mapper/submapper scores 100.0; ares runs it |
| Kyuukyoku Harikiri Koushien (Japan) | ares capture is a uniform blank frame (board unsupported by the oracle) |
| Kyuukyoku Harikiri Stadium - Heisei Gannen Ban (Japan) | ares capture is a uniform blank frame (board unsupported by the oracle) |
| Kyuukyoku Harikiri Stadium III (Japan) | ares capture is a uniform blank frame (board unsupported by the oracle) |
| Maniac Mansion (USA) (Limited Run Games) | ares capture is a uniform blank frame (board unsupported by the oracle) |
| Metal Storm (World) (Retro-Bit) | no scored frames (all frames excluded) |
| NHK Gakuen - Space School - Sansu 5 Nen (Jou) (Japan) | ares capture is a uniform blank frame (board unsupported by the oracle) |
| NHK Gakuen - Space School - Sansu 6 Nen (Ge) (Japan) | ares capture is a uniform blank frame (board unsupported by the oracle) |
| NHK Gakuen - Space School - Sansu 6 Nen (Jou) (Japan) | ares capture is a uniform blank frame (board unsupported by the oracle) |
| Nintendo Campus Challenge 1991 (USA) (Competition Cart) [b] | ares capture is a uniform blank frame (board unsupported by the oracle) |
| Nintendo World Championships 1990 (USA) (Competition Cart) | ares capture is a uniform blank frame (board unsupported by the oracle) |
| Rod Land (World) (Retro-Bit) (256KiB) | no scored frames (all frames excluded) |
| Rod Land (World) (Retro-Bit) (512KiB) | no scored frames (all frames excluded) |
| S.C.A.T. - Special Cybernetic Attack Team (USA) (Limited Run Games) | ares capture is a uniform blank frame (board unsupported by the oracle) |
| SD Keiji - Blader (Japan) | ares capture is a uniform blank frame (board unsupported by the oracle) |
| Shadow of the Ninja (USA) (Limited Run Games) | ares capture is a uniform blank frame (board unsupported by the oracle) |
| Star Wars (USA) (Limited Run Games) | oracle cannot run this board: mapper 268 is unimplemented in ares, which enters at $FFFF instead of the ROM reset vector $DAC7 (unko). Any score against it is meaningless; unko exe |
| Star Wars - The Empire Strikes Back (USA) (Limited Run Games) | no scored frames (all frames excluded) |
| Strider (USA) (Capcom Classics Mini Mix) | no scored frames (all frames excluded) |
| Thunderbolt Fighting Plane (World) (QUByte Classics) | ares capture is a uniform blank frame (board unsupported by the oracle) |
| Total Recall (Europe) | ares capture is a uniform blank frame (board unsupported by the oracle) |

