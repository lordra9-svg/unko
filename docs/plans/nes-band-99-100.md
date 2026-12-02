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


## First per-title probes (2026-12-02)

Three band members measured on both engines, all with the PAL-or-NTSC capture the ledger uses:

**Digital Devil Story - Megami Tensei (Japan) x3 (99.188)** - not a defect. The title has content on
exactly **one** frame in 120; the other 119 are a single uniform colour in both engines and match. On
that one frame unko shows 8 colours and ares 4. The score is a single transition frame, which is the
metric's warm-up case, not rendering work. Left alone deliberately.

**Life Force - Salamander (Europe) (99.007)** - localized. With the best global frame shift (-1) the
score is 99.078; the residual is about 500 pixels per frame concentrated in rows 64-68 and columns
102-119. The element there is a diagonal shape whose best regional alignment is dx=-2, dy=0 (92.5%),
stable across frames - a 2-pixel horizontal offset of one object, not a frame-wide shift. A spatial
search over the whole frame finds 0,0 best, so there is no global raster offset.

**Gremlins 2 (Europe) (99.015)** - localized as well, rows 105-111 and columns 224-230, about 500
pixels per frame.

**Ninja JaJaMaru's Big Adventure (USA) (Retro-Bit) (99.162)** - the most promising. 96 of 112 frames
are **identical**; 16 differ, and each differing frame has **full 256-pixel rows** differing across rows
about 185-208 - a band, not a scattered element. Best spatial alignment is only 90.5%, so it is a band
content difference, the same shape as Castelian and Super Turrican.

Conclusion so far: the band is a mix of (a) single transition frames that the metric already penalises,
(b) localized one-object offsets of 1-2 pixels, and (c) full-width band differences. Only (c) looks like
a mechanism worth chasing, and it is the same raster-split family already diagnosed as timing on
Castelian and Super Turrican.


## Ninja JaJaMaru's Big Adventure: the band is PPU timing, not a split (2026-12-02)

Analysed the 16 differing frames. They are not a raster split in the mapper sense:

- mapper 3 (CNROM), submapper 1, 32 KiB PRG / 32 KiB CHR ROM. CNROM has no scanline counter and no PRG
  bank register, so a mid-frame IRQ-driven split is impossible on this board.
- At frame 47 the band runs from about row 178 to row 209. unko renders solid rows there (row 183 all
  colour 0, row 185 all colour 3) while ares renders content (row 185: 205 px of colour 60, 51 of colour
  39). So it is not a shifted band, it is a band with different content.
- The band does not match ares' neighbouring frames either (checked frames 45-49 at several offsets), so
  it is not a one-frame lag in that region.

What the engines actually do: PPU write logs (UNKO_PPU_WRITE_LOG / ARES_PPU_WRITE_LOG) show the game
streaming $2007 during visible scanlines on every frame - roughly 1,100-1,200 writes per frame between
rows 100 and 230, in both engines, at the same addresses and with the same data (t=2000, v=2280, 2281,
2282 ... in order, dump at y=175 x=8 in unko and y=175 x=3 in ares).

The two differences that remain are pure phase: the same write lands 5 dots apart (unko logs x=8 where
ares logs x=3, the known constant dot offset), and the frame index is shifted by one as usual. Only 16
of 112 frames show a visible difference, so the interaction is conditional on where those mid-frame
writes fall inside the fetch pipeline.

That is the same class as Castelian and Super Turrican: not a mapper, scroll-register or bank bug, but
the PPU dot/fetch phase deciding which bytes a mid-frame VRAM write corrupts. The measured consequence
is that the band content, not its boundary, differs.

Conclusion: no title-specific fix is justified and none was attempted. This row is recorded as the
PPU-timing class. A real fix has to come from the dot-alignment project, and would need the same full
revalidation gate as any other PPU change.


## Life Force (Europe): the 2-pixel offset is game state, not sprite placement (2026-12-02)

Chased with the PPU dump probes at frame 60 (ares 59), PAL capture, same pairing the RAM search picked:
ares frame 59 is the closest match to unko frame 60 with only 2 differing RAM bytes, so the frames are
aligned.

Dump comparison (8192 CHR + 2048 CIRAM + 256 OAM):

    CHR diffs     0
    CIRAM diffs   0
    OAM diffs    46

So the tile data and the nametables are byte-identical and the difference is entirely in the sprite
table. But the RAM sprite buffer at $0200-$02FF is also byte-identical between the engines, and only two
RAM bytes differ anywhere: $002D (ares 0xFB, unko 0x06) and $01FE (ares 100, unko 99).

Neither engine's OAM mirrors its own $0200 buffer at the dump point (unko differs in 63 bytes, ares in
46), so OAM is updated through the frame rather than being a static copy at the boundary - the captured
OAM is a sub-frame snapshot, not the DMA source.

The decisive evidence is the write counts over 61 frames:

    register   unko    ares
    $2000       234     956
    $2001       118     838
    $2003        57     776
    $2004         0   15567
    $2005       114     834
    $2006       468    1194
    $2007      5853     718

Two of those gaps are instrumentation, not differences: ares routes OAM DMA through $2004 (about 258
writes per frame, hence 15,567), while unko's DMA bypasses the register path, and the $2003/$2006
counts move with it. But $2007 is not explainable that way: unko performs about 96 VRAM writes per
frame where ares performs about 12. The two runs are simply not in the same state at the same frame -
unko is streaming nametable data far more often.

**Conclusion:** the 2-pixel alignment found earlier was a partial match between two different sprites at
different points in a diverged game state, not a sprite-placement or fine-X defect. There is no
primitive to fix. Recorded as a characterised offset; like the other band members, its residual is
game-state/phase, not rendering.

