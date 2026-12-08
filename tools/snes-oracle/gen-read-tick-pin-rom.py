#!/usr/bin/env python3
"""First-party NROM that schedules a $2002 read from the APU frame-counter IRQ.

Why this ROM exists
-------------------
The vblank probes read $2002 from an NMI handler or a free-running loop, so the
dot of the read is quantised by the instruction boundary at which the program
reaches the read.  That makes the flag-set bracket wider than one PPU dot and
leaves the dot-0/dot-1 question open.

This ROM removes the instruction stream from the measured interval.  The APU
frame counter IRQ fires every 29,830 CPU cycles, independently of the PPU and
of $2002.  After the IRQ, a compile-time exact delay places exactly one
LDA $2002 at a known CPU cycle; the value is stored and nothing branches on it.
The main loop is a five-cycle NOP/JMP loop and the IRQ handler rewrites the
saved return address to the loop head, so every APU IRQ is taken at the same
phase of the main loop.  The read dot is therefore a property of the APU/PPU
clocks, not of the program's control flow.

Two variants are built from the same program:

  read  NMI output is off for the whole run.  The APU IRQ schedules one
        LDA $2002 per frame; the value (bit 7) is stored in RESULT.
  nmi   no $2002 read at all.  NMI is enabled; the APU IRQ samples the NMI
        handler's flag at the same scheduled dot.  This is the second
        reference the brief allows: the read variant disables NMI around the
        measured window, and the nmi variant measures the NMI edge without a
        read (and therefore without the read clearing the vblank flag).

Timing model
------------
NTSC APU frame counter: 29,830 CPU cycles per 4-step sequence (IRQ at the end
of step 4).  NTSC PPU frame: 89,342 dots (even) / 89,341 dots (odd), i.e.
29,780.67 / 29,780.33 CPU cycles.  The APU reference therefore drifts later
relative to vblank by 49.33 cycles (148 dots) per APU frame.  The per-frame
delay is reduced by 50 cycles, so the scheduled read moves *earlier* relative
to vblank by 1.5 dots per frame (1 dot on an even PPU frame, 2 on an odd one).
Over 128 frames that is a 192-dot sweep; consecutive reads are one or two dots
apart, and the union of the 3-dot CPU grid with that drift gives a 1-dot
bracket.  The 50-cycle step is a multiple of the five-cycle main loop, so the
handler duration mod 5 is constant and the APU IRQ latency is deterministic.

No third-party code is used; the 6502 is hand-assembled here.  The existing
generators are imported for the assembler and the exact-delay helper only.
"""

from __future__ import annotations

import importlib.util
import struct
import sys
from pathlib import Path

_HERE = Path(__file__).resolve().parent
_SPEC = importlib.util.spec_from_file_location(
    "gen_vblank_probe_tight_rom", _HERE / "gen-vblank-probe-tight-rom.py")
tight = importlib.util.module_from_spec(_SPEC)
_SPEC.loader.exec_module(tight)
base = tight.base

Assembler = base.Assembler
emit_exact_delay = tight.emit_exact_delay
PALETTE = base.PALETTE

# ---------------------------------------------------------------------------
# Constants

NFRAMES = 128
RESULT = 0x0300              # 128 bytes: bit 7 in the read variant, bit 0 in nmi

ZP_IDX = 0x10                # frame index
ZP_PTR = 0x12                # jump pointer
ZP_FLAG = 0x14               # NMI handler flag (nmi variant)

# APU frame counter: 29830 CPU cycles.  The first IRQ is nominally 29829 cycles
# after the $4017 write; the PPU frame is 89342/89341 dots.  These are model
# constants used to place the sweep, not values the ROM reads back.
APU_PERIOD = 29830
EVEN_FRAME_DOTS = 89342
ODD_FRAME_DOTS = 89341
DOTS_PER_CPU = 3

# Reset waits about one PPU frame before starting the APU counter so the first
# APU IRQ lands just after a vblank; then the target vblank is the next one and
# the APU/PPU phase does not wrap during the 128-frame run.  Tuned against the
# oracles; the exact value is a compile-time constant.
APU_START_DELAY = 16500

# Nominal first-frame read position and step.  D0 is tuned so frame 0 lands a
# little after the vblank-set dot; the step is -50 cycles (the documented
# 1.5-dot/frame drift).  Both are compile-time constants.
READ_D0 = 29702
NMI_D0 = 29702
STEP = -50

# Handler cost from the APU IRQ assert to the first cycle of a delay block.
# IRQ entry is 7 cycles; the prologue is PHA (3), TSX (2), two LDA #/STA
# abs,X pairs (14), LDA $4015 (4), LDA #0/STA zp (5), LDX zp (3), two
# LDA abs,X/STA zp pairs (14), JMP (ind) (5) = 57 cycles including entry.
IRQ_ENTRY = 7
PROLOGUE = 50
SIGNAL = IRQ_ENTRY + PROLOGUE   # 57
READ_ACCESS = 3                 # absolute LDA reads on its fourth cycle

# Painted grid: 128 cells, 16 columns x 8 rows, rows 8..15, columns 8..23.
GRID_ROW = 8
GRID_COL = 8
GRID_COLS = 16


def screen_addresses(first_row: int = GRID_ROW,
                     first_col: int = GRID_COL,
                     cols: int = GRID_COLS) -> tuple[bytes, bytes]:
    lo = bytearray()
    hi = bytearray()
    for index in range(NFRAMES):
        row, col = divmod(index, cols)
        address = 0x2000 + (first_row + row) * 32 + first_col + col
        lo.append(address & 0xFF)
        hi.append(address >> 8)
    return bytes(lo), bytes(hi)


# ---------------------------------------------------------------------------
# Program

def _emit_nametable_and_palette(asm: Assembler) -> None:
    # Nametable 0 = tile 0.
    asm.emit(0xA9, 0x20, 0x8D, 0x06, 0x20)   # LDA #$20; STA $2006
    asm.emit(0xA9, 0x00, 0x8D, 0x06, 0x20)   # LDA #$00; STA $2006
    asm.emit(0xA0, 0x04, 0xA2, 0x00)         # LDY #$04; LDX #$00
    asm.label('fill')
    asm.emit(0x8D, 0x07, 0x20)               # STA $2007
    asm.emit(0xCA)                           # DEX
    asm.branch(0xD0, 'fill')                 # BNE fill
    asm.emit(0x88)                           # DEY
    asm.branch(0xD0, 'fill')                 # BNE fill

    # Palette.
    asm.emit(0xA9, 0x3F, 0x8D, 0x06, 0x20)   # LDA #$3F; STA $2006
    asm.emit(0xA9, 0x00, 0x8D, 0x06, 0x20)   # LDA #$00; STA $2006
    for colour in PALETTE:
        asm.emit(0xA9, colour, 0x8D, 0x07, 0x20)


# Test hook: labels, code and block spans from the most recent build.
LAST: dict = {}


def build(kind: str = 'read', *, d0: int | None = None,
          step: int = STEP, tune: int = 0,
          start_delay: int = APU_START_DELAY) -> bytes:
    assert kind in ('read', 'nmi')
    if d0 is None:
        d0 = READ_D0 if kind == 'read' else NMI_D0
    asm = Assembler(0xC000)

    def lda_imm() -> int:
        offset = asm.pc() + 1
        asm.emit(0xA9, 0x00)
        return offset

    # ---- reset ----------------------------------------------------------
    asm.label('reset')
    asm.emit(0x78, 0xD8)                     # SEI; CLD
    asm.emit(0xA2, 0xFF, 0x9A)               # LDX #$FF; TXS
    asm.emit(0xA9, 0x00)                     # LDA #$00
    asm.emit(0x8D, 0x00, 0x20)               # STA $2000 (NMI off)
    asm.emit(0x8D, 0x01, 0x20)               # STA $2001 (rendering off)
    asm.emit(0x8D, 0x03, 0x20)               # STA $2003
    asm.emit(0x8D, 0x04, 0x20)               # STA $2004
    asm.emit(0x8D, 0x02, 0x20)               # STA $2002 (write, no effect on flag)
    asm.emit(0x85, ZP_IDX)                   # STA $10
    asm.emit(0x85, ZP_FLAG)                  # STA $14

    # Clear RESULT ($0300..$037F).
    asm.emit(0xA2, 0x00)                     # LDX #$00
    asm.label('cleartab')
    asm.emit(0x9D); asm.word(RESULT)         # STA $0300,X
    asm.emit(0xE8)                           # INX
    asm.emit(0xE0, NFRAMES)                  # CPX #128
    asm.branch(0xD0, 'cleartab')             # BNE cleartab

    _emit_nametable_and_palette(asm)

    # Rendering on (odd-frame dot skip); NMI stays off until after the APU
    # start delay so the long reset delay cannot be perturbed by a handler.
    asm.emit(0xA9, 0x0A, 0x8D, 0x01, 0x20)   # LDA #$0A; STA $2001

    # Start the APU frame counter just after a vblank.  The first IRQ then
    # targets the next vblank; the phase drifts 49.33 cycles per APU frame and
    # does not wrap during the run.
    emit_exact_delay(asm, start_delay, 'apustart')
    asm.emit(0xA9, 0x00, 0x8D, 0x17, 0x40)   # LDA #$00; STA $4017 (4-step, IRQ)
    asm.emit(0xAD, 0x15, 0x40)               # LDA $4015 (clear any pending IRQ)
    asm.emit(0x2C, 0x02, 0x20)               # BIT $2002 (clear the flag)
    if kind == 'nmi':
        asm.emit(0xA9, 0x80, 0x8D, 0x00, 0x20)  # LDA #$80; STA $2000 (NMI on)
    asm.emit(0x58)                           # CLI (APU frame IRQ enabled)

    # ---- main loop: exactly five cycles -------------------------------
    asm.label('main')
    asm.emit(0xEA)                           # NOP (2)
    asm.emit(0x4C)                           # JMP main (3)
    asm.ref_word('main')

    # ---- NMI handler ---------------------------------------------------
    # PHA (3), LDA #1 (2), STA zp (3), PLA (4), RTI (6) = 18 cycles; with the
    # 7-cycle interrupt sequence that is 25 cycles, a multiple of the
    # five-cycle main loop.  A is preserved so an NMI that lands between the
    # APU handler's sample and its store cannot change the stored value.
    asm.label('nmi')
    if kind == 'nmi':
        asm.emit(0x48)                       # PHA
        asm.emit(0xA9, 0x01)                 # LDA #$01
        asm.emit(0x85, ZP_FLAG)              # STA $14
        asm.emit(0x68)                       # PLA
        asm.emit(0x40)                       # RTI
    else:
        asm.emit(0x40)                       # RTI (NMI is disabled)

    # ---- APU frame IRQ handler ----------------------------------------
    asm.label('irq')
    asm.emit(0x48)                           # PHA
    asm.emit(0xBA)                           # TSX (SP after PHA)
    main_pcl_imm = lda_imm()                 # LDA #<main
    asm.emit(0x9D, 0x03, 0x01)               # STA $0103,X (PCL)
    main_pch_imm = lda_imm()                 # LDA #>main
    asm.emit(0x9D, 0x04, 0x01)               # STA $0104,X (PCH)
    asm.emit(0xAD, 0x15, 0x40)               # LDA $4015 (ack frame IRQ)
    asm.emit(0xA9, 0x00)                     # LDA #$00
    asm.emit(0x85, ZP_FLAG)                  # STA $14 (clear NMI flag)
    asm.emit(0xA6, ZP_IDX)                   # LDX $10
    asm.emit(0xBD)                           # LDA jt_lo,X
    asm.ref_word('jt_lo')
    asm.emit(0x85, ZP_PTR)                   # STA $12
    asm.emit(0xBD)                           # LDA jt_hi,X
    asm.ref_word('jt_hi')
    asm.emit(0x85, ZP_PTR + 1)               # STA $13
    asm.emit(0x6C, ZP_PTR, 0x00)             # JMP ($0012)

    # Per-frame straight-line blocks.  Each block is entered from the dispatch
    # and ends with RTI; the last one returns to paint.
    last_pcl_imm = last_pch_imm = None
    block_info = []
    for n in range(NFRAMES):
        asm.label(f'blk{n}')
        delay = d0 + step * n + tune
        assert delay > 0
        block_start = asm.pc()
        cycles = emit_exact_delay(asm, delay, f'd{n}')
        delay_end = asm.pc()
        block_info.append([block_start, delay_end, None])
        assert cycles == delay
        if kind == 'read':
            asm.emit(0xAD, 0x02, 0x20)       # LDA $2002
        else:
            asm.emit(0xA5, ZP_FLAG)          # LDA $14
        asm.emit(0x8D); asm.word(RESULT + n) # STA RESULT+n (no X dependency)
        if n + 1 < NFRAMES:
            asm.emit(0xE6, ZP_IDX)           # INC $10
            asm.emit(0x68)                   # PLA
            asm.emit(0x40)                   # RTI
        else:
            # Return to paint instead of main.  SP still points at the saved A
            # from the handler's PHA; no block instruction pushes.
            asm.emit(0xBA)                   # TSX
            last_pcl_imm = asm.pc() + 1
            asm.emit(0xA9, 0x00)             # LDA #<paint
            asm.emit(0x9D, 0x03, 0x01)       # STA $0103,X
            last_pch_imm = asm.pc() + 1
            asm.emit(0xA9, 0x00)             # LDA #>paint
            asm.emit(0x9D, 0x04, 0x01)       # STA $0104,X
            asm.emit(0x68)                   # PLA
            asm.emit(0x40)                   # RTI
        block_info[-1][2] = asm.pc()

    # ---- paint ---------------------------------------------------------
    asm.label('paint')
    asm.emit(0x78)                           # SEI (mask APU IRQ)
    asm.emit(0xA9, 0x40, 0x8D, 0x17, 0x40)   # LDA #$40; STA $4017 (IRQ inhibit)
    asm.emit(0xA9, 0x00)                     # LDA #$00
    asm.emit(0x8D, 0x00, 0x20)               # STA $2000
    asm.emit(0x8D, 0x01, 0x20)               # STA $2001
    asm.emit(0xA9, 0x3F, 0x8D, 0x06, 0x20)   # LDA #$3F; STA $2006
    asm.emit(0xA9, 0x00, 0x8D, 0x06, 0x20)   # LDA #$00; STA $2006
    for colour in PALETTE:
        asm.emit(0xA9, colour, 0x8D, 0x07, 0x20)

    asm.emit(0xA2, 0x00)                     # LDX #$00
    asm.label('paint_loop')
    asm.emit(0xBD)                           # LDA hi,X (PPUADDR high first)
    asm.ref_word('paint_hi')
    asm.emit(0x8D, 0x06, 0x20)               # STA $2006
    asm.emit(0xBD)                           # LDA lo,X
    asm.ref_word('paint_lo')
    asm.emit(0x8D, 0x06, 0x20)               # STA $2006
    asm.emit(0xBD); asm.word(RESULT)         # LDA RESULT,X
    if kind == 'read':
        asm.emit(0x29, 0x80)                 # AND #$80
        for _ in range(7):
            asm.emit(0x4A)                   # LSR A -> 0/1
    else:
        asm.emit(0x29, 0x01)                 # AND #$01
    asm.emit(0x8D, 0x07, 0x20)               # STA $2007
    asm.emit(0xE8)                           # INX
    asm.emit(0xE0, NFRAMES)                  # CPX #128
    asm.branch(0xD0, 'paint_loop')

    # Restore the PPU scroll origin before turning rendering back on.
    asm.emit(0xA9, 0x20, 0x8D, 0x06, 0x20)   # LDA #$20; STA $2006
    asm.emit(0xA9, 0x00, 0x8D, 0x06, 0x20)   # LDA #$00; STA $2006
    asm.emit(0xA9, 0x00, 0x8D, 0x05, 0x20)   # LDA #$00; STA $2005
    asm.emit(0x8D, 0x05, 0x20)               # STA $2005
    asm.emit(0xA9, 0x0A, 0x8D, 0x01, 0x20)   # LDA #$0A; STA $2001
    asm.label('halt')
    asm.emit(0x4C)                           # JMP halt
    asm.ref_word('halt')

    # Address tables and the 16x8 painted grid live after the halt.
    lo, hi = screen_addresses()
    asm.label('paint_lo')
    asm.code.extend(lo)
    asm.label('paint_hi')
    asm.code.extend(hi)

    # The jump table is reserved and patched after labels are known.
    asm.label('jt_lo')
    for _ in range(NFRAMES):
        asm.code.append(0)
    asm.label('jt_hi')
    for _ in range(NFRAMES):
        asm.code.append(0)

    code = bytearray(asm.finish())
    labels = asm.labels
    LAST.clear()
    LAST.update(labels=labels, code=bytes(code), blocks=block_info, kind=kind)

    def offset_of(address: int) -> int:
        return address - asm.origin

    code[offset_of(main_pcl_imm)] = labels['main'] & 0xFF
    code[offset_of(main_pch_imm)] = (labels['main'] >> 8) & 0xFF
    code[offset_of(last_pcl_imm)] = labels['paint'] & 0xFF
    code[offset_of(last_pch_imm)] = (labels['paint'] >> 8) & 0xFF

    jt_lo_at = offset_of(labels['jt_lo'])
    jt_hi_at = offset_of(labels['jt_hi'])
    for n in range(NFRAMES):
        addr = labels[f'blk{n}']
        code[jt_lo_at + n] = addr & 0xFF
        code[jt_hi_at + n] = (addr >> 8) & 0xFF

    assert len(code) <= 0x4000, len(code)

    prg = bytearray(b'\x00' * 0x4000)
    prg[:len(code)] = code
    prg[0x3FFA:0x3FFC] = struct.pack('<H', labels['nmi'])
    prg[0x3FFC:0x3FFE] = struct.pack('<H', labels['reset'])
    prg[0x3FFE:0x4000] = struct.pack('<H', labels['irq'])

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
    kind = 'read'
    out = sys.argv[1] if len(sys.argv) > 1 else 'read-tick-pin-read.nes'
    if 'nmi' in out:
        kind = 'nmi'
    with open(out, 'wb') as fp:
        fp.write(build(kind))
    print(f'wrote {out} (24592 bytes, {kind} variant)')
    return 0


if __name__ == '__main__':
    raise SystemExit(main())
