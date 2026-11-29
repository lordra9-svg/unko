# NES games not at 100% accuracy (ares primary)

Generated from `compatibility/accuracy-ares.jsonl` - **ares** primary, 120 frames. RustyNES remains secondary.

**Metric:** newly re-run letters use the NES palette-index agreement over frames 30+ (`video_pct`); records not yet revisited keep their historical steady-geometry or final-frame value.

- NES archives: **7101**
- Measured: **7047**
- Measured with the palette-index metric: **1396**
- Below 100% by the relevant ares metric: **331**
- Ignored tagged dumps below 100%: **1824**
- No measurement / oracle error: **39**
- Ignored tagged dumps with errors: **28**
- Total needing attention: **370**

| Band | Games |
|---|---:|
| 0-50% | 11 |
| 50-90% | 4 |
| 90-99% | 68 |
| 99-100% | 248 |

Full list: [`nes-accuracy-not-100.csv`](nes-accuracy-not-100.csv)

## Worst 50 measured games

| Accuracy | Metric | Game |
|---:|---|---|
| 0.00% | index | Doraemon (Japan) (Rev 1) |
| 0.00% | index | Kid Dracula (World) (Castlevania Anniversary Collection) |
| 0.00% | index | Nantettatte!! Baseball + Nantettatte!! Baseball - Ko-Game Cassette - '91 Kaimaku Hen (Japan) |
| 0.00% | index | Nantettatte!! Baseball + Nantettatte!! Baseball - Ko-Game Cassette - OB All Star Hen (Japan) |
| 0.00% | index | Star Wars (USA) (Limited Run Games) |
| 38.33% | index | Tokoro-san no Mamoru mo Semeru mo (Japan) |
| 41.49% | index | Super Pitfall (USA) |
| 41.55% | index | Super Pitfall (Japan) |
| 42.49% | index | Doraemon (Japan) |
| 45.36% | index | Digital Devil Story - Megami Tensei II (Japan) |
| 45.36% | index | Digital Devil Story - Megami Tensei II (Japan) (Rev 1) |
| 77.97% | index | Nintendo NTF2 System Cartridge (USA) (v1.1) (Test Program) |
| 79.63% | index | Castelian (Europe) |
| 83.09% | index | Bikkuriman World - Gekitou Sei Senshi (Japan) |
| 84.08% | index | Super Turrican (Europe) |
| 90.29% | index | Battle Stadium - Senbatsu Pro Yakyuu (Japan) |
| 90.67% | index | Ice Hockey (Europe) (Virtual Console) |
| 91.98% | index | Xenophobe (USA) |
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
| 96.54% | index | Famicom Jump II - Saikyou no 7 Nin (Japan) |
| 96.86% | index | NES Open Tournament Golf (Europe) |
| 97.35% | index | Bubble Bobble (Europe) |
| 97.35% | index | Bubble Bobble (Europe) (Virtual Console) |
| 97.41% | index | Tenka no Goikenban - Mito Koumon (Japan) |
| 97.43% | index | Fantasy Zone (Japan) (En) (Sunsoft) |
| 97.43% | index | Fantasy Zone (Japan) (Sunsoft) |
| 97.44% | index | Legend of Zelda, The (Europe) |
| 97.44% | index | Legend of Zelda, The (Europe) (Rev 1) |
| 97.44% | index | Legend of Zelda, The (Europe) (Rev 1) (Virtual Console) |
| 97.64% | index | Iron Tank - The Invasion of Normandy (Europe) |
| 97.66% | index | Zelda II - The Adventure of Link (Europe) (Rev 2) (Virtual Console) |
| 97.66% | index | Zelda II - The Adventure of Link (Europe) |
| 97.66% | index | Zelda II - The Adventure of Link (Europe) (Rev 1) |
| 97.66% | index | Zelda II - The Adventure of Link (Europe) (Rev 2) |
| 97.73% | index | Isolated Warrior (Europe) |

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
| David Crane's A Boy and His Blob - Trouble on Blobolonia (USA) (Limited Run Games) | ares capture is a uniform blank frame (board unsupported by the oracle) |
| Fleet Commander (Japan) | no scored frames (all frames excluded) |
| Galaxian (Japan) | ours: unko: invalid ROM: image truncated: expected 40976 bytes, got 16400 |
| Galaxian (Japan) (En) | ours: unko: invalid ROM: image truncated: expected 40976 bytes, got 16400 |
| Galaxian (Japan) (En) (Rev 1) | ours: unko: invalid ROM: image truncated: expected 40976 bytes, got 16400 |
| Galaxian (Japan) (Rev 1) | ours: unko: invalid ROM: image truncated: expected 40976 bytes, got 16400 |
| Galaxian (World) (Namcot Collection, Namco Museum Archives Vol 1) | ours: unko: invalid ROM: image truncated: expected 40976 bytes, got 16400 |
| Galaxian (World) (Rev 1) (Evercade) | ours: unko: invalid ROM: image truncated: expected 40976 bytes, got 16400 |
| Ganbare Goemon Gaiden - Kieta Ougon Kiseru (Japan) (Rev 1) (Virtual Console) [b] | no scored frames (all frames excluded) |
| Idemitsu - Space College - Kikenbutsu no Yasashii Butsuri to Kagaku (Japan) | ares capture is a uniform blank frame (board unsupported by the oracle) |
| Kyuukyoku Harikiri Koushien (Japan) | ares capture is a uniform blank frame (board unsupported by the oracle) |
| Kyuukyoku Harikiri Stadium - Heisei Gannen Ban (Japan) | ares capture is a uniform blank frame (board unsupported by the oracle) |
| Kyuukyoku Harikiri Stadium III (Japan) | ares capture is a uniform blank frame (board unsupported by the oracle) |
| Maniac Mansion (USA) (Limited Run Games) | ares capture is a uniform blank frame (board unsupported by the oracle) |
| Mighty Final Fight (USA) (Capcom Classics Mini Mix) | no scored frames (all frames excluded) |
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
| Strider (USA) (Capcom Classics Mini Mix) | no scored frames (all frames excluded) |
| Target - Renegade (USA) | ares capture is a uniform blank frame (board unsupported by the oracle) |
| Target - Renegade (World) (Evercade) | ares capture is a uniform blank frame (board unsupported by the oracle) |
| Thunderbolt Fighting Plane (World) (QUByte Classics) | ares capture is a uniform blank frame (board unsupported by the oracle) |
| Total Recall (Europe) | ares capture is a uniform blank frame (board unsupported by the oracle) |
| Ultima - Warriors of Destiny (USA) | ares capture is a uniform blank frame (board unsupported by the oracle) |

