## The 99-100 band triaged as a class: not one defect (2026-12-02)

253 rows sit between 99.0 and 100.0 on the index metric. Breakdown:

| signature | rows |
|---|---:|
| gap below 0.01 (a single frame or less) | 87 |
| of those, final frame already exact | 65 |
| region PAL | 114 |
| region NTSC | 139 |
| global index_shift of -1 | 143 |
| phase_pct at or above 99.9 (local-shift exact) | 144 |

**The PAL hypothesis was the most promising and it is refuted.** PAL rows are over-represented (423
total, 158 below 100, median gap 0.4931, close to one scanline at 0.4167), so the guess was a
one-line raster offset. Measured on Dr. Mario (Europe), the most typical member:

- best global frame shift -1 gives 99.1016 (ledger 99.0322), so the shift is real but small;
- a spatial search over dx,dy in +/-4 finds 0,0 best at 99.001 - **no raster offset whatsoever**;
- the residual is a localized band, about 30 pixels on each of rows 188-195 plus a few columns,
  roughly 600-1,800 pixels per frame, i.e. small on-screen elements, not a shifted frame.

So the band is not one class and there is no shared signature to fix. Its largest coherent sub-group is
the 87 rows within 0.01 - 65 of which already have an exact final frame, meaning a handful of transient
frames. That is the metric doing what it says: per-frame scoring of transitions.

**Conclusion:** fixing the 99-100 band means per-title work at roughly 0.1-0.9 points each, not one
lever. The campaign's leverage was in the classes that have been taken (work RAM 355 -> 297, then PRG
RAM 297 -> 291); what remains is either this long tail, the single Kid Dracula row that needs PPU dot
alignment, or stopping.

