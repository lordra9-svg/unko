#!/usr/bin/env python3
"""Emphasis-aware NES palette inversion, shared by the Mesen and FCEUX captures.

The PPU's output colour is a 9-bit index, emphasis << 6 | colour: the low six
bits select one of the 64 palette colours and the top three are the PPUMASK
emphasis bits ($2001 bits 5-7).  unko and ares record that index directly, so
an oracle that only exposes RGB has to invert a 512-entry table (8 emphasis
states x 64 colours) to compare like for like.

Mesen and FCEUX both shade their RGB output for emphasis; their 512-entry
tables are derived from the emulator itself (derive-mesen-palette.py,
derive-fceux-palette.py) with the first-party fixture in
nes_palette_fixture.py, and both are committed next to this module.

The mapping is not injective.  Black stays black under every emphasis state,
and some emphasis pairs coincide where the base colour has a zero channel
(Mesen scales a red-only colour the same way for red emphasis and for
green+blue emphasis).  decode_frame therefore accepts a per-scanline emphasis
hint when the capture can supply one (Mesen tracks $2001 writes) and otherwise
uses the emphasis that explains the most pixels of the frame (FCEUX exposes no
scanline hook).  A pixel whose RGB matches no live palette entry under any
emphasis is written as UNMATCHED (0xFFFF) and counted, never guessed.
"""

import os

WIDTH = 256
HEIGHT = 240
PIXELS = WIDTH * HEIGHT
EMPHASIS_STATES = 8
COLOURS = 64
INDEX_COUNT = EMPHASIS_STATES * COLOURS
UNMATCHED = 0xFFFF

# Palette bytes preferred when several values share one RGB triple.  Both
# emulators render the ten blacks and the two whites identically.
PREFERRED_DUPLICATES = (0x0F, 0x20)


def index9(emphasis, colour):
    """The PPU's 9-bit output index."""
    return ((emphasis & 0x07) << 6) | (colour & 0x3F)


def emphasis_of(index):
    return (index >> 6) & 0x07


def colour_of(index):
    return index & 0x3F


def load_table(path):
    """Read a 512-row "index R G B" table into [(r, g, b)] by 9-bit index."""
    table = [None] * INDEX_COUNT
    with open(path, encoding='ascii') as handle:
        for line in handle:
            line = line.strip()
            if not line or line.startswith('#'):
                continue
            fields = line.split()
            if len(fields) != 4:
                raise ValueError('%s: expected "index R G B", got %r' % (path, line))
            index = int(fields[0], 16)
            if index >= INDEX_COUNT:
                raise ValueError('%s: index %#x is outside 0..%#x'
                                 % (path, index, INDEX_COUNT - 1))
            if table[index] is not None:
                raise ValueError('%s: index %#x appears twice' % (path, index))
            table[index] = tuple(int(field, 16) & 0xFF for field in fields[1:])
    missing = [index for index, entry in enumerate(table) if entry is None]
    if missing:
        raise ValueError('%s is missing %d palette entries (first %#x)'
                         % (path, len(missing), missing[0]))
    return table


def _duplicate_rank(colour):
    try:
        return PREFERRED_DUPLICATES.index(colour)
    except ValueError:
        return len(PREFERRED_DUPLICATES)


def _rgb_key(entry):
    """Table entry (r, g, b) as the 0xRRGGBB integer frames are decoded in."""
    return (entry[0] << 16) | (entry[1] << 8) | entry[2]


def live_maps(table, palette):
    """emphasis -> {0xRRGGBB: colour} for the 32 bytes of live palette RAM.

    Only the values the PPU is actually using this frame are considered, so a
    duplicate RGB resolves to the entry the game selected (SMB keeps 0x30
    white, for example) rather than to a fixed representative.
    """
    maps = []
    for emphasis in range(EMPHASIS_STATES):
        mapping = {}
        for slot in range(32):
            colour = palette[slot] & 0x3F
            rgb = _rgb_key(table[index9(emphasis, colour)])
            keep = mapping.get(rgb)
            if keep is None or _duplicate_rank(colour) < _duplicate_rank(keep):
                mapping[rgb] = colour
        maps.append(mapping)
    return maps


def frame_emphasis(maps, pixels, hint=None, stride=16):
    """The emphasis state that explains most of the frame's pixels."""
    counts = [0] * EMPHASIS_STATES
    for rgb in pixels[::stride]:
        for emphasis in range(EMPHASIS_STATES):
            if rgb in maps[emphasis]:
                counts[emphasis] += 1
    best = max(counts)
    if not best:
        return hint if hint is not None else 0
    winners = [emphasis for emphasis, count in enumerate(counts) if count == best]
    if hint is not None and hint in winners:
        return hint
    return winners[0]


def decode_frame(table, palette, pixels, lines=None, hint=None):
    """Convert one frame of RGB pixels to 9-bit NES indices.

    *pixels* is 256*240 RGB integers in row-major order.  *lines*, when given,
    is one emphasis value per scanline (Mesen's $2001 write tracking); without
    it the frame's dominant emphasis is used.  *hint* breaks ties in that
    choice (FCEUX logs the live $2001 shadow next to each frame).

    Returns (indices, stats).  ``unmatched`` counts pixels no live palette
    entry explains under any emphasis; ``ambiguous`` counts pixels that the
    hinted emphasis did not explain but another state did (a stale scanline
    hint or a cross-emphasis RGB collision).  ``emphasis`` is the uniform value
    used for the frame, or None when the scanlines differ.
    """
    maps = live_maps(table, palette)
    if lines is None:
        emphasis = frame_emphasis(maps, pixels, hint)
        lines = [emphasis] * HEIGHT
    else:
        lines = list(lines)
        if len(lines) != HEIGHT:
            raise ValueError('expected %d emphasis lines, got %d'
                             % (HEIGHT, len(lines)))

    indices = [0] * len(pixels)
    unmatched = ambiguous = 0
    for position, rgb in enumerate(pixels):
        emphasis = lines[position // WIDTH]
        colour = maps[emphasis].get(rgb)
        if colour is None:
            candidates = [state for state in range(EMPHASIS_STATES)
                          if rgb in maps[state]]
            if not candidates:
                indices[position] = UNMATCHED
                unmatched += 1
                continue
            ambiguous += 1
            if emphasis not in candidates:
                emphasis = candidates[0]
            colour = maps[emphasis][rgb]
        indices[position] = index9(emphasis, colour)

    uniform = all(value == lines[0] for value in lines)
    stats = {
        'unmatched': unmatched,
        'ambiguous': ambiguous,
        'emphasis': lines[0] if uniform else None,
    }
    return indices, stats


def default_table(name):
    """Path to a committed table next to this module."""
    return os.path.join(os.path.dirname(os.path.abspath(__file__)), name)


def write_table(path, table, comments):
    """Write a 512-entry table in the shared "index R G B" format."""
    lines = ['# ' + comment for comment in comments]
    for index, (r, g, b) in enumerate(table):
        lines.append('%03X %02X %02X %02X' % (index, r, g, b))
    with open(path, 'w', encoding='ascii') as handle:
        handle.write('\n'.join(lines) + '\n')


def _sample_rgb(value):
    """Probe samples carry 0xRRGGBB integers; tables carry (r, g, b) tuples."""
    return (value >> 16 & 0xFF, value >> 8 & 0xFF, value & 0xFF)


def table_from_samples(samples, base=None):
    """512-entry table from (emphasis, colour, rgb) samples.

    The derive scripts read the emphasis bits and the palette byte in the same
    end-of-frame callback as the pixel, so normally the three belong to the
    same frame.  A one-frame slip is still possible if an emulator's callback
    runs on the other side of the frame boundary, and a systematic slip
    produces a consistent but permuted table that data alone cannot detect.
    When the previous table is available, keep only the alignment whose
    emphasis-0 slice reproduces it (``base`` is that slice); without one the
    same-frame alignment is used.
    """
    for shift in ((0,) if base is None else (0, 1, -1)):
        table = {}
        conflict = None
        for index in range(len(samples)):
            other = index + shift
            if not 0 <= other < len(samples):
                continue
            emphasis, colour, _rgb = samples[other]
            rgb = samples[index][2]
            key = index9(emphasis, colour)
            if key in table and table[key] != rgb:
                conflict = key
                break
            table[key] = rgb
        if conflict is None and len(table) == INDEX_COUNT:
            result = [(_sample_rgb(table[index]) if isinstance(table[index], int)
                       else table[index]) for index in range(INDEX_COUNT)]
            if base is not None and result[:len(base)] != list(base):
                continue
            return result
    raise RuntimeError('no frame alignment yielded a complete %d-entry '
                       'palette (%d samples)' % (INDEX_COUNT, len(samples)))


def indices_to_u16(indices):
    """u16 little-endian bytes, the layout ares and unko write."""
    out = bytearray(2 * len(indices))
    for position, index in enumerate(indices):
        out[position * 2] = index & 0xFF
        out[position * 2 + 1] = index >> 8
    return out
