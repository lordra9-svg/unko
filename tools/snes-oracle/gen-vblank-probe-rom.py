#!/usr/bin/env python3
"""First-party NROM that probes when a $2002 read first sees the vblank flag.

Two variants are built from the same program:

  set    probe a read ~one frame after an NMI, sweeping across the next frame's
         vblank flag set;
  clear  probe a read ~20 scanlines after an NMI, sweeping across the pre-render
         clear.

Why this shape
--------------
A CPU can only read $2002 on CPU-cycle boundaries, and one NTSC CPU cycle is
three PPU dots, so a software sample grid is always a multiple of three dots.
The probe therefore sweeps the read in one-CPU-cycle (three-dot) steps.  The
odd-frame pre-render dot skip moves the CPU/PPU phase by one dot on alternate
frames, so sampled positions alternate between two residues and bracket the
event to the grid.  A one-dot absolute sweep is not reachable from the CPU
alone, and the NMI-handler entry adds instruction-boundary jitter, so the set
bracket is wider than the 3-dot grid step (the clear bracket is tighter); both
widths are reported in docs/plans/phase-class-fix-plan.md.

The probe runs inside the NMI handler so it starts at a fixed offset from the
NMI edge.  The handler disables NMI output for its whole duration and the main
loop re-enables it after RTI; a handler that spans the probed frame's assert
would otherwise be re-entered before it can return.  Two things are recorded
per entry:

  status      bit 7 of $2002 returned by the probe read;
  suppressed  a free-running main-loop counter shows a two-frame gap before the
              next entry, i.e. the probe cleared the flag before the assert and
              that frame's NMI never happened.

The status transition is the first read that sees the flag (the set dot); the
suppression transition is the first probe that landed at/after the set.  The
NMI assert itself is not separated by this ROM.

Results are written to two 64-entry tables and painted as two 8x8 grids of
solid-colour cells (status rows 8..15, suppressed rows 17..24, columns 12..19,
row-major, entry 0 top left).  The screen is static after the 64th probe, so one
captured frame decodes the whole run.

No third-party code is used; the 6502 is hand-assembled here.
"""

from __future__ import annotations

import struct
import sys

# ---------------------------------------------------------------------------
# Constants

NFRAMES = 64
MAX_PHASE = 30            # sweep stops at +30 cycles; later entries repeat it

ZP_PTR = 0x00
ZP_ITER = 0x10            # current probe index
ZP_COUNT_LO = 0x14        # free-running main-loop counter
ZP_COUNT_HI = 0x15
ZP_PREV_LO = 0x17
ZP_PREV_HI = 0x18
ZP_DELTA_LO = 0x19
ZP_DELTA_HI = 0x1A
ZP_SAVED_SP = 0x1B
ZP_DONE = 0x1C            # set by the handler so the main loop re-enables NMI

STATUS = 0x0300           # 64 bytes
SUPPRESS = 0x03C0         # 64 bytes

PALETTE = (0x0F, 0x16, 0x2A, 0x12)


# ---------------------------------------------------------------------------
# Tiny two-pass assembler.

class Assembler:
    def __init__(self, origin: int) -> None:
        self.origin = origin
        self.code = bytearray()
        self.labels: dict[str, int] = {}
        self.fixups: list[tuple[int, str, str]] = []

    def pc(self) -> int:
        return self.origin + len(self.code)

    def label(self, name: str) -> None:
        assert name not in self.labels, name
        self.labels[name] = self.pc()

    def emit(self, *values: int) -> None:
        for value in values:
            assert 0 <= value <= 0xFF, value
            self.code.append(value)

    def word(self, value: int) -> None:
        self.code.extend(struct.pack('<H', value))

    def ref_word(self, label: str) -> None:
        self.fixups.append((len(self.code), 'abs', label))
        self.code.extend(b'\x00\x00')

    def branch(self, opcode: int, label: str) -> None:
        self.fixups.append((len(self.code), 'rel', label))
        self.code.extend((opcode, 0x00))

    def finish(self) -> bytes:
        for offset, kind, label in self.fixups:
            target = self.labels[label]
            if kind == 'abs':
                self.code[offset:offset + 2] = struct.pack('<H', target)
            else:
                delta = target - (self.origin + offset + 2)
                assert -128 <= delta <= 127, (label, delta)
                self.code[offset + 1] = delta & 0xFF
        return bytes(self.code)


# ---------------------------------------------------------------------------
# Delay phases.
#
# One straight-line snippet per phase, jumped into from a 31-entry address
# table.  PHA costs 3 cycles and NOP 2, so 3a + 2b realises every cost except
# 1; the phase list is 0, 2, 3, ... 30.  PHA is used because the 6502 has no
# side-effect-free, one-byte, three-cycle instruction; the handler saves and
# restores the stack pointer around the sweep.

def ladder_phases() -> list[int]:
    return [0] + list(range(2, MAX_PHASE + 1))


NPHASES = len(ladder_phases())   # 0, 2, 3, ... MAX_PHASE


def ladder_snippet(cost: int) -> bytes:
    """A short straight-line delay of exactly `cost` cycles.

    PHA costs 3 cycles and NOP 2, so 3a + 2b realises every cost except 1;
    cost 1 is deliberately absent from the phase list.  The snippet is jumped
    into from the phase table and falls through to the shared JMP.
    """
    if cost == 0:
        return b""
    if cost % 2:
        return bytes([0x48]) + b'\xEA' * ((cost - 3) // 2)
    return b'\xEA' * (cost // 2)


def ladder_cycles(cost: int) -> int:
    return cost + 3  # snippet + JMP continue


# ---------------------------------------------------------------------------
# Program

def _emit_coarse_delay(asm: Assembler, cycles: int) -> None:
    outer = max(1, cycles // 1286)
    asm.emit(0xA0, outer & 0xFF)             # LDY #outer
    asm.label("coarse")
    asm.emit(0xA2, 0x00)                     # LDX #$00 (256)
    asm.label("cin")
    asm.emit(0xCA)                           # DEX
    asm.branch(0xD0, "cin")
    asm.emit(0x88)                           # DEY
    asm.branch(0xD0, "coarse")
    used = 2 + (outer - 1) * 1286 + 1285
    rest = max(5, cycles - used)
    n = max(1, (rest - 1) // 5)
    asm.emit(0xA0, n & 0xFF)                 # LDY #n
    asm.label("pad")
    asm.emit(0x88)                           # DEY
    asm.branch(0xD0, "pad")


def build(window: str = 'set', *, tune: int = 0) -> bytes:
    assert window in ('set', 'clear')
    asm = Assembler(0xC000)

    # ---- reset ----------------------------------------------------------
    asm.label('reset')
    asm.emit(0x78, 0xD8)                     # SEI; CLD
    asm.emit(0xA2, 0xFF, 0x9A)               # LDX #$FF; TXS
    asm.emit(0xA9, 0x00)                     # LDA #$00
    asm.emit(0x8D, 0x00, 0x20)               # STA $2000
    asm.emit(0x8D, 0x01, 0x20)               # STA $2001
    asm.emit(0x8D, 0x03, 0x20)               # STA $2003
    asm.emit(0x8D, 0x04, 0x20)               # STA $2004
    asm.emit(0x8D, 0x02, 0x20)               # STA $2002 (write)

    for zp in (ZP_ITER, ZP_COUNT_LO, ZP_COUNT_HI, ZP_PREV_LO, ZP_PREV_HI,
               ZP_DELTA_LO, ZP_DELTA_HI, ZP_SAVED_SP, ZP_DONE):
        asm.emit(0x85, zp)                   # STA zp

    asm.emit(0xA2, 0x00)                     # LDX #$00
    asm.label('cleartab')
    asm.emit(0x9D); asm.word(STATUS)         # STA $0300,X
    asm.emit(0x9D); asm.word(SUPPRESS)       # STA $03C0,X
    asm.emit(0xE8)                           # INX
    asm.branch(0xD0, 'cleartab')

    # Fill nametable 0 with tile 0.
    asm.emit(0xA9, 0x20, 0x8D, 0x06, 0x20)   # LDA #$20; STA $2006
    asm.emit(0xA9, 0x00, 0x8D, 0x06, 0x20)   # LDA #$00; STA $2006
    asm.emit(0xA0, 0x04, 0xA2, 0x00)         # LDY #$04; LDX #$00
    asm.label('fill')
    asm.emit(0x8D, 0x07, 0x20)               # STA $2007
    asm.emit(0xCA)                           # DEX
    asm.branch(0xD0, 'fill')
    asm.emit(0x88)                           # DEY
    asm.branch(0xD0, 'fill')

    # Palette.
    asm.emit(0xA9, 0x3F, 0x8D, 0x06, 0x20)   # LDA #$3F; STA $2006
    asm.emit(0xA9, 0x00, 0x8D, 0x06, 0x20)   # LDA #$00; STA $2006
    for colour in PALETTE:
        asm.emit(0xA9, colour, 0x8D, 0x07, 0x20)

    # Rendering on (odd-frame dot skip) and NMI on.
    asm.emit(0xA9, 0x80, 0x8D, 0x00, 0x20)   # LDA #$80; STA $2000
    asm.emit(0xA9, 0x0A, 0x8D, 0x01, 0x20)   # LDA #$0A; STA $2001

    # ---- main loop ------------------------------------------------------
    # Re-enable NMI after each handler (the handler turns it off so it cannot be
    # re-entered before it returns), then run the free-running counter.
    asm.label('main')
    asm.emit(0xA5, ZP_DONE)                  # LDA $1C
    asm.branch(0xF0, 'main_count')           # BEQ main_count
    asm.emit(0xA9, 0x00)                     # LDA #$00
    asm.emit(0x85, ZP_DONE)                  # STA $1C
    asm.emit(0xA9, 0x80)                     # LDA #$80
    asm.emit(0x8D, 0x00, 0x20)               # STA $2000
    asm.label('main_count')
    asm.emit(0xE6, ZP_COUNT_LO)              # INC $14
    asm.branch(0xD0, 'main')                 # BNE main
    asm.emit(0xE6, ZP_COUNT_HI)              # INC $15
    asm.emit(0xA5, ZP_ITER)                  # LDA $10
    asm.emit(0xC9, NFRAMES)                  # CMP #64
    asm.branch(0xF0, 'finished')             # BEQ finished
    asm.emit(0x4C)                           # JMP main
    asm.ref_word('main')
    asm.label('finished')
    asm.emit(0x4C)                           # JMP paint
    asm.ref_word('paint')

    # ---- NMI handler ----------------------------------------------------
    asm.label('nmi')
    asm.emit(0x48)                           # PHA
    asm.emit(0xA9, 0x00)                     # LDA #$00
    asm.emit(0x8D, 0x00, 0x20)               # STA $2000 (NMI off)
    asm.emit(0xA5, ZP_ITER)                  # LDA $10
    asm.emit(0xC9, NFRAMES)                  # CMP #64
    asm.branch(0x90, 'do_probe')             # BCC do_probe
    asm.emit(0x4C)                           # JMP nmi_ret
    asm.ref_word('nmi_ret')
    asm.label('do_probe')

    # Frame delta: main-loop counts since the previous entry.
    asm.emit(0xA5, ZP_COUNT_LO)              # LDA $14
    asm.emit(0x38)                           # SEC
    asm.emit(0xE5, ZP_PREV_LO)               # SBC $17
    asm.emit(0x85, ZP_DELTA_LO)              # STA $19
    asm.emit(0xA5, ZP_COUNT_HI)              # LDA $15
    asm.emit(0xE5, ZP_PREV_HI)               # SBC $18
    asm.emit(0x85, ZP_DELTA_HI)              # STA $1A
    asm.emit(0xA5, ZP_COUNT_LO)              # LDA $14
    asm.emit(0x85, ZP_PREV_LO)               # STA $17
    asm.emit(0xA5, ZP_COUNT_HI)              # LDA $15
    asm.emit(0x85, ZP_PREV_HI)               # STA $18

    # Suppression flag: a two-frame gap.  The main loop is ~14 cycles per
    # counter tick, so one frame is ~0x08 and two frames ~0x11.
    asm.emit(0xA0, 0x00)                     # LDY #$00
    asm.emit(0xA5, ZP_DELTA_HI)              # LDA $1A
    asm.emit(0xC9, 0x0C)                     # CMP #$0C
    asm.branch(0x90, 'noskip')               # BCC noskip
    asm.emit(0xA0, 0x01)                     # LDY #$01
    asm.label('noskip')
    asm.emit(0xA6, ZP_ITER)                  # LDX $10
    asm.emit(0x98)                           # TYA
    asm.emit(0x9D); asm.word(SUPPRESS)       # STA $03C0,X

    asm.emit(0xBA)                           # TSX
    asm.emit(0x86, ZP_SAVED_SP)              # STX $1B

    # Coarse delay: one frame (set) or ~20 scanlines (clear), minus the sweep.
    base = 29601 if window == 'set' else 2143
    _emit_coarse_delay(asm, base + tune)

    # Fine delay.
    asm.emit(0xA6, ZP_ITER)                  # LDX $10
    asm.emit(0xE0, NPHASES)                  # CPX #NPHASES
    asm.branch(0x90, 'capped')               # BCC capped
    asm.emit(0xA2, NPHASES - 1)              # LDX #NPHASES-1
    asm.label('capped')
    asm.emit(0xBD)                           # LDA ladder_lo,X
    asm.ref_word('ladder_lo')
    asm.emit(0x85, ZP_PTR)                   # STA $00
    asm.emit(0xBD)                           # LDA ladder_hi,X
    asm.ref_word('ladder_hi')
    asm.emit(0x85, ZP_PTR + 1)               # STA $01
    asm.emit(0x6C, ZP_PTR, 0x00)             # JMP ($0000)

    # One small snippet per phase; the address table selects it.  This gives
    # exact one-cycle steps without a single-entry NOP sled.
    ladder_addrs = []
    for cost in ladder_phases():
        ladder_addrs.append(asm.pc())
        asm.code.extend(ladder_snippet(cost))
        asm.emit(0x4C)                       # JMP continue
        asm.ref_word('continue')

    asm.label('continue')
    asm.emit(0xA6, ZP_ITER)                  # LDX $10
    asm.emit(0xAD, 0x02, 0x20)               # LDA $2002   <- the probe read
    asm.emit(0x9D); asm.word(STATUS)         # STA $0300,X
    asm.emit(0xA6, ZP_SAVED_SP)              # LDX $1B
    asm.emit(0x9A)                           # TXS
    asm.emit(0xE6, ZP_ITER)                  # INC $10
    asm.emit(0xA9, 0x01)                     # LDA #$01
    asm.emit(0x85, ZP_DONE)                  # STA $1C
    asm.label('nmi_ret')
    asm.emit(0x68)                           # PLA
    asm.emit(0x40)                           # RTI

    # ---- paint ----------------------------------------------------------
    asm.label('paint')
    asm.emit(0xA9, 0x00)                     # LDA #$00
    asm.emit(0x8D, 0x00, 0x20)               # STA $2000
    asm.emit(0x8D, 0x01, 0x20)               # STA $2001
    asm.emit(0xA9, 0x3F, 0x8D, 0x06, 0x20)   # LDA #$3F; STA $2006
    asm.emit(0xA9, 0x00, 0x8D, 0x06, 0x20)   # LDA #$00; STA $2006
    for colour in PALETTE:
        asm.emit(0xA9, colour, 0x8D, 0x07, 0x20)

    tables = []
    for label, table, row in (('status', STATUS, 8),
                              ('suppress', SUPPRESS, 17)):
        tables.append((label, screen_addresses(row)))
        asm.emit(0xA2, 0x00)                 # LDX #$00
        paint = label + '_paint'
        asm.label(paint)
        asm.emit(0xBD)                       # LDA hi,X (PPUADDR is high first)
        asm.ref_word(label + '_hi')
        asm.emit(0x8D, 0x06, 0x20)           # STA $2006
        asm.emit(0xBD)                       # LDA lo,X
        asm.ref_word(label + '_lo')
        asm.emit(0x8D, 0x06, 0x20)           # STA $2006
        asm.emit(0xBD); asm.word(table)      # LDA table,X
        if label == 'status':
            asm.emit(0x29, 0x80)             # AND #$80
            for _ in range(7):
                asm.emit(0x4A)               # LSR A -> 1
        else:
            asm.emit(0x29, 0x01)             # AND #$01
        asm.emit(0x8D, 0x07, 0x20)           # STA $2007
        asm.emit(0xE8)                       # INX
        asm.emit(0xE0, NFRAMES)              # CPX #64
        asm.branch(0xD0, paint)

    # Restore the PPU address/scroll origin: the $2006 writes above leave loopy-t
    # at the last cell, and the next frame would render from there.
    asm.emit(0xA9, 0x20, 0x8D, 0x06, 0x20)   # LDA #$20; STA $2006
    asm.emit(0xA9, 0x00, 0x8D, 0x06, 0x20)   # LDA #$00; STA $2006
    asm.emit(0xA9, 0x00, 0x8D, 0x05, 0x20)   # LDA #$00; STA $2005
    asm.emit(0x8D, 0x05, 0x20)               # STA $2005
    asm.emit(0xA9, 0x80, 0x8D, 0x00, 0x20)   # LDA #$80; STA $2000
    asm.emit(0xA9, 0x0A, 0x8D, 0x01, 0x20)   # LDA #$0A; STA $2001
    asm.label('halt')
    asm.emit(0x4C)                           # JMP halt
    asm.ref_word('halt')

    # Nametable address tables live after the halt so execution never falls
    # into them.
    for label, (lo, hi) in tables:
        asm.label(label + '_lo')
        asm.code.extend(lo)
        asm.label(label + '_hi')
        asm.code.extend(hi)

    # ---- data -----------------------------------------------------------
    ladder_lo = bytearray()
    ladder_hi = bytearray()
    for addr in ladder_addrs:
        ladder_lo.append(addr & 0xFF)
        ladder_hi.append(addr >> 8)
    asm.label('ladder_lo')
    asm.code.extend(ladder_lo)
    asm.label('ladder_hi')
    asm.code.extend(ladder_hi)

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


def screen_addresses(first_row: int) -> tuple[bytes, bytes]:
    lo = bytearray()
    hi = bytearray()
    for index in range(NFRAMES):
        row, col = divmod(index, 8)
        address = 0x2000 + (first_row + row) * 32 + 12 + col
        lo.append(address & 0xFF)
        hi.append(address >> 8)
    return bytes(lo), bytes(hi)


def main() -> int:
    out = sys.argv[1] if len(sys.argv) > 1 else 'vblank-set.nes'
    window = 'clear' if 'clear' in out else 'set'
    with open(out, 'wb') as fp:
        fp.write(build(window))
    print(f'wrote {out} (24592 bytes, {window} window)')
    return 0


if __name__ == '__main__':
    raise SystemExit(main())