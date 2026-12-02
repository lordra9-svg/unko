# NES games not at 100% accuracy (ares primary)

Generated from `compatibility/accuracy-ares.jsonl` - **ares** primary, 120 frames. RustyNES remains secondary.

**Metric:** newly re-run letters use the NES palette-index agreement over frames 30+ (`video_pct`); records not yet revisited keep their historical steady-geometry or final-frame value.

- NES archives: **7101**
- Measured: **7046**
- Measured with the palette-index metric: **2977**
- Below 100% by the relevant ares metric: **334**
- Ignored tagged dumps below 100%: **1819**
- No measurement / oracle error: **52**
- Ignored tagged dumps with errors: **30**
- Total needing attention: **386**

| Band | Games |
|---|---:|
| 0-50% | 3 |
| 50-90% | 3 |
| 90-99% | 60 |
| 99-100% | 268 |

Full list: [`nes-accuracy-not-100.csv`](nes-accuracy-not-100.csv)

## Worst 50 measured games

| Accuracy | Metric | Game |
|---:|---|---|
| 0.00% | index | Kid Dracula (World) (Castlevania Anniversary Collection) |
| 45.36% | index | Digital Devil Story - Megami Tensei II (Japan) |
| 45.36% | index | Digital Devil Story - Megami Tensei II (Japan) (Rev 1) |
| 79.63% | index | Castelian (Europe) |
| 83.55% | index | Bikkuriman World - Gekitou Sei Senshi (Japan) |
| 84.08% | index | Super Turrican (Europe) |
| 90.29% | index | Battle Stadium - Senbatsu Pro Yakyuu (Japan) |
| 90.67% | index | Ice Hockey (Europe) (Virtual Console) |
| 92.59% | index | Super Mario Bros. + Duck Hunt (Europe, Asia) (En) |
| 92.73% | index | Super Mario Bros. + Duck Hunt (USA) |
| 93.11% | index | Elite (Europe) (En,Fr,De) |
| 93.17% | index | Dynamite Bowl (Japan) (En) (Rev 1) |
| 93.17% | index | Dynamite Bowl (Japan) (Rev 1) |
| 93.65% | index | Thexder (Japan) |
| 93.65% | index | Thexder (Japan) (En) |
| 93.96% | index | Iron Tank - The Invasion of Normandy (USA) |
| 94.15% | index | Nintendo NTF2 Test Cartridge (USA) (Test Program) |
| 94.51% | index | Dynamite Bowl (Japan) |
| 94.51% | index | Dynamite Bowl (Japan) (En) |
| 95.10% | index | Bakushou!! Jinsei Gekijou 2 (Japan) |
| 95.27% | index | Back to the Future Part II & III (USA) |
| 95.70% | index | Yoshi no Tamago (Japan) (En) |
| 95.81% | index | Yoshi (USA) |
| 95.83% | index | America Daitouryou Senkyo (Japan) |
| 96.81% | index | Famicom Jump II - Saikyou no 7 Nin (Japan) |
| 96.86% | index | NES Open Tournament Golf (Europe) |
| 97.35% | index | Bubble Bobble (Europe) |
| 97.35% | index | Bubble Bobble (Europe) (Virtual Console) |
| 97.41% | index | Tenka no Goikenban - Mito Koumon (Japan) |
| 97.59% | index | Legend of Zelda, The (Europe) |
| 97.59% | index | Legend of Zelda, The (Europe) (Rev 1) |
| 97.59% | index | Legend of Zelda, The (Europe) (Rev 1) (Virtual Console) |
| 97.64% | index | Iron Tank - The Invasion of Normandy (Europe) |
| 97.66% | index | Zelda II - The Adventure of Link (Europe) (Rev 2) (Virtual Console) |
| 97.66% | index | Zelda II - The Adventure of Link (Europe) |
| 97.66% | index | Zelda II - The Adventure of Link (Europe) (Rev 1) |
| 97.66% | index | Zelda II - The Adventure of Link (Europe) (Rev 2) |
| 97.73% | index | Isolated Warrior (Europe) |
| 97.84% | index | Wrath of the Black Manta (Europe) |
| 97.86% | index | Kick Off (Europe) |
| 97.86% | index | Kick Off (Europe) (En,Fr,De,It,Nl) |
| 97.93% | index | Spy vs Spy (Europe) |
| 97.98% | index | Dragon Ball - Le Secret du Dragon (France) |
| 97.98% | index | Dragon Ball - Le Secret du Dragon (France) (Rev 1) |
| 98.22% | index | Anticipation (Europe) |
| 98.23% | index | Castlevania (Europe) |
| 98.33% | index | Eric Cantona Football Challenge - Goal! 2 (Europe) |
| 98.33% | index | Maharaja (Japan) |
| 98.55% | index | Racket Attack (Europe) |
| 98.58% | index | Castlevania III - Dracula's Curse (Europe) |

## No measurement / oracle errors

| Game | Error |
|---|---|
| 8 Eyes (USA, Europe) (Pixel Heart) | ares capture is a uniform blank frame (board unsupported by the oracle) |
| Athena (Japan) | no scored frames (all frames excluded) |
| Athena (Japan) (En) | no scored frames (all frames excluded) |
| Athena (USA) | no scored frames (all frames excluded) |
| Battletoads-Double Dragon (USA, Europe) (Retro-Bit) | ares capture is a uniform blank frame (board unsupported by the oracle) |
| Bionic Commando (USA) (Capcom Classics Mini Mix) | ares capture is a uniform blank frame (board unsupported by the oracle) |
| Bionic Commando (USA) (Capcom Classics Mini Mix) [b] | ares capture is a uniform blank frame (board unsupported by the oracle) |
| Controller Test Program (Japan) (En) (Test Program) | ours: unko: invalid ROM: image truncated: expected 40976 bytes, got 16400 |
| Data East All-Star Collection (USA) (Retro-Bit) | no scored frames (all frames excluded) |
| David Crane's A Boy and His Blob - Trouble on Blobolonia (USA) (Limited Run Games) | ares capture is a uniform blank frame (board unsupported by the oracle) |
| Exploding Fist (USA) | no scored frames (all frames excluded) |
| FamicomBox (Japan) (Menu Cart) | no scored frames (all frames excluded) |
| FamicomStation (Japan) (Menu Cart) | no scored frames (all frames excluded) |
| Family BASIC (Japan) | no scored frames (all frames excluded) |
| Family BASIC (Japan) (v1.0) | no scored frames (all frames excluded) |
| Family BASIC (Japan) (v2.0) | no scored frames (all frames excluded) |
| Family BASIC (Japan) (v2.1) | no scored frames (all frames excluded) |
| Family BASIC v2.0 (Japan) | no scored frames (all frames excluded) |
| Family BASIC v2.1 (Japan) | no scored frames (all frames excluded) |
| Fleet Commander (Japan) | no scored frames (all frames excluded) |
| Galaxian (Japan) | ours: unko: invalid ROM: image truncated: expected 40976 bytes, got 16400 |
| Galaxian (Japan) (En) | ours: unko: invalid ROM: image truncated: expected 40976 bytes, got 16400 |
| Galaxian (Japan) (En) (Rev 1) | ours: unko: invalid ROM: image truncated: expected 40976 bytes, got 16400 |
| Galaxian (Japan) (Rev 1) | ours: unko: invalid ROM: image truncated: expected 40976 bytes, got 16400 |
| Galaxian (World) (Namcot Collection, Namco Museum Archives Vol 1) | ours: unko: invalid ROM: image truncated: expected 40976 bytes, got 16400 |
| Galaxian (World) (Rev 1) (Evercade) | ours: unko: invalid ROM: image truncated: expected 40976 bytes, got 16400 |
| Idemitsu - Space College - Kikenbutsu no Yasashii Butsuri to Kagaku (Japan) | ares capture is a uniform blank frame (board unsupported by the oracle) |
| Kyuukyoku Harikiri Koushien (Japan) | ares capture is a uniform blank frame (board unsupported by the oracle) |
| Kyuukyoku Harikiri Stadium - Heisei Gannen Ban (Japan) | ares capture is a uniform blank frame (board unsupported by the oracle) |
| Kyuukyoku Harikiri Stadium III (Japan) | ares capture is a uniform blank frame (board unsupported by the oracle) |
| Maniac Mansion (USA) (Limited Run Games) | ares capture is a uniform blank frame (board unsupported by the oracle) |
| Metal Storm (World) (Retro-Bit) | no scored frames (all frames excluded) |
| Mighty Final Fight (USA) (Capcom Classics Mini Mix) | no scored frames (all frames excluded) |
| NHK Gakuen - Space School - Sansu 5 Nen (Jou) (Japan) | ares capture is a uniform blank frame (board unsupported by the oracle) |
| NHK Gakuen - Space School - Sansu 6 Nen (Ge) (Japan) | ares capture is a uniform blank frame (board unsupported by the oracle) |
| NHK Gakuen - Space School - Sansu 6 Nen (Jou) (Japan) | ares capture is a uniform blank frame (board unsupported by the oracle) |
| Ninja JaJaMaru - The Ninja Skill Book (USA, Europe) (Ninja JaJaMaru Retro Collection) (Switch) | no scored frames (all frames excluded) |
| Nintendo Campus Challenge 1991 (USA) (Competition Cart) [b] | ares capture is a uniform blank frame (board unsupported by the oracle) |
| Nintendo World Championships 1990 (USA) (Competition Cart) | ares capture is a uniform blank frame (board unsupported by the oracle) |
| Playbox BASIC (Japan) | no scored frames (all frames excluded) |
| Playbox BASIC (Japan) (Sample) | no scored frames (all frames excluded) |
| Rod Land (World) (Retro-Bit) (256KiB) | no scored frames (all frames excluded) |
| Rod Land (World) (Retro-Bit) (512KiB) | no scored frames (all frames excluded) |
| S.C.A.T. - Special Cybernetic Attack Team (USA) (Limited Run Games) | ares capture is a uniform blank frame (board unsupported by the oracle) |
| SD Keiji - Blader (Japan) | ares capture is a uniform blank frame (board unsupported by the oracle) |
| Shadow of the Ninja (USA) (Limited Run Games) | ares capture is a uniform blank frame (board unsupported by the oracle) |
| Star Wars (USA) (Limited Run Games) | oracle cannot run this board: mapper 268 is unimplemented in ares, which enters at $FFFF instead of the ROM reset vector $DAC7 (unko). Any score against it is meaningless; unko exe |
| Star Wars - The Empire Strikes Back (USA) (Limited Run Games) | no scored frames (all frames excluded) |
| Strider (USA) (Capcom Classics Mini Mix) | no scored frames (all frames excluded) |
| Thunderbolt Fighting Plane (World) (QUByte Classics) | ares capture is a uniform blank frame (board unsupported by the oracle) |
| ... | 2 more in the CSV |

