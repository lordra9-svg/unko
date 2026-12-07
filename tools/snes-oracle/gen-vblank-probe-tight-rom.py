#!/usr/bin/env python3
"""First-party NROM that probes $2002 from the main loop on a 1-cycle grid.

This is the tight variant of 'gen-vblank-probe-rom.py'.  The original probe
reads '$2002' inside the NMI handler, so the read is quantised by the
instruction boundary at which the handler starts; across frames that jitter
widens the set bracket to 23 PPU dots.  This variant removes that jitter by
anchoring once (at the first NMI), then running a free-running loop whose
period is exactly two NTSC frames.  Two frames are exactly 178683 PPU dots,
which is 59561 CPU cycles, so the CPU/PPU phase is identical at the start of
every loop iteration: no entry jitter, no drift.

Two probe reads are placed in each loop iteration, one in each frame, and both
use the same one-CPU-cycle delay ladder.  The reads are separated by 89343
PPU dots (29781 CPU cycles), which is one dot more than the even frame, so the
second read observes the flag at a relative offset one (or, when the second
frame is the shorter odd frame, two) dots away from the first.  The two
residues plus the 3-dot CPU grid give 1- and 2-dot gaps; the
ladder sweeps 32 phases (0..31 cycles = 0..93 dots) in the middle of the
window.  A 1-dot bracket is possible only when the event happens to fall on
the second residue; otherwise the bracket is 2 dots.  The CPU cannot schedule
a read on an arbitrary dot: one CPU cycle is exactly three PPU dots, and there
is no sub-cycle PPU-to-CPU signal, so 2 dots is the guaranteed best.  The
sprite-0 hit is not used because its own CPU-visible quantisation is the poll
loop length.

Layout
------
STATUS ($0300) holds the raw '$2002' value of all 64 probe reads;
LADDER ($03C0) holds the ladder phase (0..31) of each read.  Both are
painted as 8x8 solid-tile grids (status rows 8..15, ladder rows 17..24,
columns 12..19, row-major), so the same ROM is readable through a RAM dump or
a captured frame.  The status grid cell is red when bit 7 was set.

The generator is hand-assembled; no third-party code is used.  The existing
'gen-vblank-probe-rom.py' is imported only for its assembler, ladder and
palette helpers and is not modified.
"""

from __future__ import annotations

import functools
import importlib.util
import struct
import sys
from pathlib import Path

_HERE = Path(__file__).resolve().parent
_SPEC = importlib.util.spec_from_file_location(
    "gen_vblank_probe_rom", _HERE / "gen-vblank-probe-rom.py")
base = importlib.util.module_from_spec(_SPEC)
_SPEC.loader.exec_module(base)

Assembler = base.Assembler
PALETTE = base.PALETTE

# ---------------------------------------------------------------------------
# NTSC timing.  one CPU cycle is exactly three PPU dots.

DOTS_PER_LINE = 341
LINES_PER_FRAME = 262
EVEN_FRAME_DOTS = DOTS_PER_LINE * LINES_PER_FRAME          # 89342
ODD_FRAME_DOTS = EVEN_FRAME_DOTS - 1                       # 89341
SUPERFRAME_DOTS = EVEN_FRAME_DOTS + ODD_FRAME_DOTS         # 178683
SLOT_CYCLES = SUPERFRAME_DOTS // 3                         # 59561
assert SUPERFRAME_DOTS % 3 == 0
assert SLOT_CYCLES == 59561

SET_DOT = 241 * DOTS_PER_LINE       # 82181, vblank flag set
NMI_DOT = SET_DOT + 2               # NMI line asserted
CLEAR_DOT = 261 * DOTS_PER_LINE     # 89001, pre-render clear

# The two reads of a slot are 89343 dots apart: one dot more than the even
# frame.  That is a whole number of CPU cycles, so both reads stay on the same
# CPU grid while their offset from the corresponding frame's event differs by
# one dot (even second frame) or two dots (odd second frame).
READ_SEPARATION_DOTS = EVEN_FRAME_DOTS + 1                 # 89343
READ_SEPARATION = READ_SEPARATION_DOTS // 3                # 29781
assert READ_SEPARATION_DOTS % 3 == 0

NFRAMES = 64
NPHASES = 32
CENTER_PHASE = 15

ZP_SAVED_SP = 0x1B
ZP_DONE = 0x1C

STATUS = 0x0300
LADDER = 0x03C0

# The first NMI is the only anchor.  The handler disables NMI and sets ZP_DONE;
# the main loop then waits INITIAL_DELAY cycles and enters the two-frame loop.
# ANCHOR_OVERHEAD is the nominal cycles from the NMI assert to the start of
# INITIAL_DELAY (interrupt entry + 24-cycle handler + resume).  It is a
# constant only for centring the sweep: the bracket width does not depend on it.
ANCHOR_OVERHEAD = 102
INITIAL_DELAY = 60


# ---------------------------------------------------------------------------
# Exact cycle delay.
#
# LDY #outer / LDX #inner / DEX / BNE / DEY / BNE costs
#   5*outer*inner + 6*outer + 1
# cycles.  A pad of 0, 2, 3, 4, ... cycles (anything except 1) is emitted with
# NOP (2) and a forward JMP (3).  One cycle is not reachable on the 6502 in a
# single instruction, which is exactly why the ladder has no phase 1 snippet;
# phase 1 is realised by making the preceding coarse delay one cycle longer.

@functools.lru_cache(maxsize=None)
def find_delay(cycles: int):
    """Return (outer, inner, pad) for an exact cycles delay, or None."""
    if cycles == 0:
        return (0, 0, 0)
    if cycles == 1:
        return None
    if cycles < 12:
        return (0, 0, cycles)
    best = None
    for outer in range(1, 256):
        inner = 1
        while inner <= 256:
            base_cycles = 5 * outer * inner + 6 * outer + 1
            if base_cycles > cycles:
                break
            pad = cycles - base_cycles
            if pad != 1:
                key = (pad, outer + inner)
                if best is None or key < best[0]:
                    best = (key, outer, inner, pad)
            inner += 1
    if best is None:
        # A few small values (13, 17, ...) have no loop plan with a
        # non-1 pad but are reachable as a straight-line 2/3 pad.
        return (0, 0, cycles)
    return best[1], best[2], best[3]


def delay_cycles(outer: int, inner: int, pad: int) -> int:
    if outer == 0:
        return pad
    return 5 * outer * inner + 6 * outer + 1 + pad


def _emit_delay_body(asm: Assembler, plan, tag: str) -> int:
    outer, inner, pad = plan
    if outer:
        asm.emit(0xA0, outer)                  # LDY #outer
        loop_o = f"{tag}_o"
        loop_i = f"{tag}_i"
        asm.label(loop_o)
        asm.emit(0xA2, inner & 0xFF)           # LDX #inner (0 => 256)
        asm.label(loop_i)
        asm.emit(0xCA)                         # DEX
        asm.branch(0xD0, loop_i)               # BNE loop_i
        asm.emit(0x88)                         # DEY
        asm.branch(0xD0, loop_o)               # BNE loop_o
    if pad:
        if pad % 2 == 0:
            for _ in range(pad // 2):
                asm.emit(0xEA)                 # NOP
        else:
            # pad is odd and >= 3.
            target = f"{tag}_pad"
            asm.emit(0x4C)                     # JMP target
            asm.ref_word(target)
            asm.label(target)
            for _ in range((pad - 3) // 2):
                asm.emit(0xEA)                 # NOP
    return delay_cycles(outer, inner, pad)


def emit_exact_delay(asm: Assembler, cycles: int, tag: str) -> int:
    """Emit code that takes exactly cycles cycles; clobbers X and Y.

    The 6502 adds one cycle to a taken branch that crosses a page boundary.
    The delay loops are kept wholly within one 256-byte page so that penalty
    never applies; a few NOPs before the loop absorb the alignment.  The NOPs
    are part of the requested delay, so the loop target is reduced by their
    cost.
    """
    if cycles == 0:
        return 0
    plan = find_delay(cycles)
    if plan is None:
        raise ValueError(f"no exact 6502 delay for {cycles} cycles")
    if plan[0] == 0:
        # Straight-line pad: no branches, so no page-cross alignment needed.
        return _emit_delay_body(asm, plan, tag)
    for extra in range(0, 16):
        target = cycles - 2 * extra
        if target < 12:
            break
        plan = find_delay(target)
        if plan is None or plan[0] == 0:
            continue
        start = asm.pc() + extra
        if (start & 0xFF) > 0xF5:
            continue
        for _ in range(extra):
            asm.emit(0xEA)                     # NOP alignment
        assert _emit_delay_body(asm, plan, tag) == target
        assert 2 * extra + target == cycles
        return cycles
    raise ValueError(f"cannot align a {cycles}-cycle delay without a page cross")


# ---------------------------------------------------------------------------
# Ladder.

def ladder_cost(phase: int) -> int:
    """Real cycles of the delay snippet for a phase.

    Phases 0 and 1 have no snippet: phase 0 is the base and phase 1 is the
    one cycle that 2/3-cycle instructions cannot express, so it is added to
    the coarse delay instead.
    """
    if phase <= 1:
        return 0
    return phase


def emit_ladder(asm: Assembler, phase: int) -> int:
    if phase <= 1:
        return 0
    snippet = base.ladder_snippet(phase)
    asm.code.extend(snippet)
    return ladder_cost(phase)


# ---------------------------------------------------------------------------
# Slot plan.

def event_cycles(window: str) -> int:
    """Nominal CPU cycles from the NMI assert to the probed event.

    'set' probes the next frame's vblank flag copy (one frame later);
    'clear' probes this frame's pre-render clear (about 20 scanlines later).
    """
    if window == 'set':
        return (SET_DOT + EVEN_FRAME_DOTS - NMI_DOT) // 3
    if window == 'clear':
        return (CLEAR_DOT - NMI_DOT) // 3
    raise ValueError(window)


def slot_delays(phase: int, a_base: int):
    """D1, D2, D3 for one slot.

    A read offset is a_base + phase cycles.  D1 places the first read,
    D2 keeps the second read exactly READ_SEPARATION cycles after the first,
    D3 pads the tail so the slot is exactly SLOT_CYCLES long.
    """
    lcost = ladder_cost(phase)
    d1 = a_base + phase - 8 - lcost
    d2 = READ_SEPARATION - 14 - lcost
    d3 = SLOT_CYCLES - a_base - phase - 29800
    if min(d1, d2, d3) < 0:
        raise ValueError((phase, a_base, d1, d2, d3))
    return d1, d2, d3


def build_plan(window: str, tune: int = 0) -> dict:
    """Return the compile-time constants used by build()."""
    ev = event_cycles(window)
    a_base = ev - ANCHOR_OVERHEAD - CENTER_PHASE + tune
    phases = []
    for phase in range(NPHASES):
        d1, d2, d3 = slot_delays(phase, a_base)
        for cycles in (d1, d2, d3):
            if find_delay(cycles) is None:
                raise ValueError((phase, cycles))
        phases.append({'phase': phase, 'ladder': ladder_cost(phase),
                       'd1': d1, 'd2': d2, 'd3': d3})
    return {'window': window, 'event_cycles': ev, 'a_base': a_base,
            'slot_cycles': SLOT_CYCLES, 'phases': phases,
            'initial_delay': INITIAL_DELAY,
            'anchor_overhead': ANCHOR_OVERHEAD}


# ---------------------------------------------------------------------------
# Program.

def _emit_slot(asm: Assembler, slot: int, plan: dict) -> int:
    phase = plan['phases'][slot]['phase']
    d1, d2, d3 = slot_delays(phase, plan['a_base'])
    lcost = ladder_cost(phase)

    asm.label(f'slot_{slot}')
    asm.emit(0xBA)                              # TSX
    asm.emit(0x86, ZP_SAVED_SP)                 # STX $1B

    cycles = 5                                  # TSX + STX
    cycles += emit_exact_delay(asm, d1, f'a{slot}')
    cycles += emit_ladder(asm, phase)
    asm.emit(0xAD, 0x02, 0x20)                  # LDA $2002  (probe A)
    asm.emit(0x8D); asm.word(STATUS + 2 * slot)  # STA STATUS+2s
    asm.emit(0xA9, phase)                       # LDA #phase
    asm.emit(0x8D); asm.word(LADDER + 2 * slot)  # STA LADDER+2s
    cycles += 4 + 4 + 2 + 4

    cycles += emit_exact_delay(asm, d2, f'b{slot}')
    cycles += emit_ladder(asm, phase)
    asm.emit(0xAD, 0x02, 0x20)                  # LDA $2002  (probe B)
    asm.emit(0x8D); asm.word(STATUS + 2 * slot + 1)
    asm.emit(0xA9, phase)                       # LDA #phase
    asm.emit(0x8D); asm.word(LADDER + 2 * slot + 1)
    cycles += 4 + 4 + 2 + 4

    asm.emit(0xA6, ZP_SAVED_SP)                 # LDX $1B
    asm.emit(0x9A)                              # TXS
    cycles += 3 + 2

    cycles += emit_exact_delay(asm, d3, f'c{slot}')

    if slot + 1 < NPHASES:
        asm.emit(0x4C)                          # JMP next slot
        asm.ref_word(f'slot_{slot + 1}')
    else:
        asm.emit(0x4C)                          # JMP paint
        asm.ref_word('paint')
    cycles += 3

    # Fixed instructions (41) + the three delays + two ladders.
    expected = 41 + d1 + d2 + d3 + 2 * lcost
    assert cycles == expected, (slot, cycles, expected)
    assert expected == SLOT_CYCLES, (slot, expected, SLOT_CYCLES)
    return cycles


def build(window: str = 'set', *, tune: int = 0) -> bytes:
    assert window in ('set', 'clear')
    plan = build_plan(window, tune)
    asm = Assembler(0xC000)

    # ---- reset ----------------------------------------------------------
    asm.label('reset')
    asm.emit(0x78, 0xD8)                        # SEI; CLD
    asm.emit(0xA2, 0xFF, 0x9A)                  # LDX #$FF; TXS
    asm.emit(0xA9, 0x00)                        # LDA #$00
    asm.emit(0x8D, 0x00, 0x20)                  # STA $2000
    asm.emit(0x8D, 0x01, 0x20)                  # STA $2001
    asm.emit(0x8D, 0x03, 0x20)                  # STA $2003
    asm.emit(0x8D, 0x04, 0x20)                  # STA $2004
    asm.emit(0x85, ZP_SAVED_SP)                 # STA $1B
    asm.emit(0x85, ZP_DONE)                     # STA $1C

    # Clear $0300..$03FF (STATUS and LADDER).
    asm.emit(0xA2, 0x00)                        # LDX #$00
    asm.label('cleartab')
    asm.emit(0x9D); asm.word(STATUS)            # STA $0300,X
    asm.emit(0xE8)                              # INX
    asm.branch(0xD0, 'cleartab')                # BNE cleartab

    # OAM: park all 64 sprites off-screen.
    asm.emit(0x8D, 0x03, 0x20)                  # STA $2003 (OAMADDR=0)
    asm.emit(0xA9, 0xFF)                        # LDA #$FF
    asm.emit(0xA2, 0x00)                        # LDX #$00
    asm.label('clearoam')
    asm.emit(0x8D, 0x04, 0x20)                  # STA $2004
    asm.emit(0xE8)                              # INX
    asm.branch(0xD0, 'clearoam')                # BNE clearoam

    # Nametable 0 = tile 0.
    asm.emit(0xA9, 0x20, 0x8D, 0x06, 0x20)      # LDA #$20; STA $2006
    asm.emit(0xA9, 0x00, 0x8D, 0x06, 0x20)      # LDA #$00; STA $2006
    asm.emit(0xA0, 0x04, 0xA2, 0x00)            # LDY #$04; LDX #$00
    asm.label('fill')
    asm.emit(0x8D, 0x07, 0x20)                  # STA $2007
    asm.emit(0xCA)                              # DEX
    asm.branch(0xD0, 'fill')
    asm.emit(0x88)                              # DEY
    asm.branch(0xD0, 'fill')

    # Palette.
    asm.emit(0xA9, 0x3F, 0x8D, 0x06, 0x20)      # LDA #$3F; STA $2006
    asm.emit(0xA9, 0x00, 0x8D, 0x06, 0x20)      # LDA #$00; STA $2006
    for colour in PALETTE:
        asm.emit(0xA9, colour, 0x8D, 0x07, 0x20)

    # Clear any pending vblank flag, then enable rendering and NMI.  The BIT
    # is a setup read, not a probe; the 64 probe reads are all in the slots.
    asm.emit(0x2C, 0x02, 0x20)                  # BIT $2002 (clear flag)
    asm.emit(0xA9, 0x0A, 0x8D, 0x01, 0x20)      # LDA #$0A; STA $2001
    asm.emit(0xA9, 0x80, 0x8D, 0x00, 0x20)      # LDA #$80; STA $2000

    asm.label('wait_nmi')
    asm.emit(0xA5, ZP_DONE)                     # LDA $1C
    asm.branch(0xF0, 'wait_nmi')                # BEQ wait_nmi

    emit_exact_delay(asm, INITIAL_DELAY, 'init')
    asm.emit(0x4C)                              # JMP slot_0
    asm.ref_word('slot_0')

    # ---- NMI handler: anchor only --------------------------------------
    asm.label('nmi')
    asm.emit(0x48)                              # PHA
    asm.emit(0xA9, 0x00)                        # LDA #$00
    asm.emit(0x8D, 0x00, 0x20)                  # STA $2000 (NMI off)
    asm.emit(0xA9, 0x01)                        # LDA #$01
    asm.emit(0x85, ZP_DONE)                     # STA $1C
    asm.emit(0x68)                              # PLA
    asm.emit(0x40)                              # RTI

    # ---- the 32 slots ---------------------------------------------------
    for slot in range(NPHASES):
        _emit_slot(asm, slot, plan)

    # ---- paint ----------------------------------------------------------
    asm.label('paint')
    asm.emit(0xA9, 0x00)                        # LDA #$00
    asm.emit(0x8D, 0x00, 0x20)                  # STA $2000
    asm.emit(0x8D, 0x01, 0x20)                  # STA $2001
    asm.emit(0xA9, 0x3F, 0x8D, 0x06, 0x20)      # LDA #$3F; STA $2006
    asm.emit(0xA9, 0x00, 0x8D, 0x06, 0x20)      # LDA #$00; STA $2006
    for colour in PALETTE:
        asm.emit(0xA9, colour, 0x8D, 0x07, 0x20)

    for label, table, row in (('status', STATUS, 8),
                              ('ladder', LADDER, 17)):
        asm.emit(0xA2, 0x00)                    # LDX #$00
        paint = label + '_paint'
        asm.label(paint)
        asm.emit(0xBD)                          # LDA hi,X (PPUADDR is high first)
        asm.ref_word(label + '_hi')
        asm.emit(0x8D, 0x06, 0x20)              # STA $2006
        asm.emit(0xBD)                          # LDA lo,X
        asm.ref_word(label + '_lo')
        asm.emit(0x8D, 0x06, 0x20)              # STA $2006
        asm.emit(0xBD); asm.word(table)         # LDA table,X
        if label == 'status':
            asm.emit(0x29, 0x80)                # AND #$80
            for _ in range(7):
                asm.emit(0x4A)                  # LSR A -> 0/1
        else:
            asm.emit(0x29, 0x03)                # AND #$03
        asm.emit(0x8D, 0x07, 0x20)              # STA $2007
        asm.emit(0xE8)                          # INX
        asm.emit(0xE0, 64)                      # CPX #64
        asm.branch(0xD0, paint)

    # Restore the PPU scroll origin before turning rendering back on.
    asm.emit(0xA9, 0x20, 0x8D, 0x06, 0x20)      # LDA #$20; STA $2006
    asm.emit(0xA9, 0x00, 0x8D, 0x06, 0x20)      # LDA #$00; STA $2006
    asm.emit(0xA9, 0x00, 0x8D, 0x05, 0x20)      # LDA #$00; STA $2005
    asm.emit(0x8D, 0x05, 0x20)                  # STA $2005
    asm.emit(0xA9, 0x80, 0x8D, 0x00, 0x20)      # LDA #$80; STA $2000
    asm.emit(0xA9, 0x0A, 0x8D, 0x01, 0x20)      # LDA #$0A; STA $2001
    asm.label('halt')
    asm.emit(0x4C)                              # JMP halt
    asm.ref_word('halt')

    # Nametable address tables live after the halt.
    for label, row in (('status', 8), ('ladder', 17)):
        lo, hi = base.screen_addresses(row)
        asm.label(label + '_lo')
        asm.code.extend(lo)
        asm.label(label + '_hi')
        asm.code.extend(hi)

    code = asm.finish()
    assert len(code) <= 0x4000, len(code)

    prg = bytearray(b'\x00' * 0x4000)
    prg[:len(code)] = code
    prg[0x3FFA:0x3FFC] = struct.pack('<H', asm.labels['nmi'])
    prg[0x3FFC:0x3FFE] = struct.pack('<H', asm.labels['reset'])
    prg[0x3FFE:0x4000] = struct.pack('<H', asm.labels['nmi'])

    chr_rom = bytearray(0x2000)
    for tile in range(4):
        plane0 = 0xFF if tile & 1 else 0x00
        plane1 = 0xFF if tile & 2 else 0x00
        for row in range(8):
            chr_rom[tile * 16 + row] = plane0
            chr_rom[tile * 16 + 8 + row] = plane1

    header = b'NES\x1a' + bytes([1, 1, 0x00, 0x00]) + bytes(8)
    return header + bytes(prg) + bytes(chr_rom)


def main() -> int:
    out = sys.argv[1] if len(sys.argv) > 1 else 'vblank-tight-set.nes'
    window = 'clear' if 'clear' in out else 'set'
    with open(out, 'wb') as fp:
        fp.write(build(window))
    print(f'wrote {out} (24592 bytes, {window} window)')
    return 0


if __name__ == '__main__':
    raise SystemExit(main())
