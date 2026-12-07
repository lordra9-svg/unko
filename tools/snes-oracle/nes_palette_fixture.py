#!/usr/bin/env python3
"""First-party NES palette fixture shared by the oracle palette derivations.

palette_rom() returns a 16 KiB NROM image whose backdrop ($3F00) cycles through
the 64 NES colours one per frame.  It is hand-assembled here; no third-party
code is involved.  Running it under an emulator and sampling pixel (0, 0) on
each frame yields that emulator's value -> RGB table without reading its
source.
"""

import struct


def palette_rom():
    """A 16 KiB NROM that cycles the backdrop colour 0..63 once per frame."""
    code = bytes([
        0x78,                    # SEI
        0xD8,                    # CLD
        0xA2, 0xFF,              # LDX #$FF
        0x9A,                    # TXS
        0xA9, 0x00,              # LDA #$00
        0x8D, 0x00, 0x20,        # STA $2000
        0xA9, 0x0A,              # LDA #$0A
        0x8D, 0x01, 0x20,        # STA $2001  (background on; tile 0 is transparent)
        0xA9, 0x00,              # LDA #$00
        0x85, 0x10,              # STA $10
        0x2C, 0x02, 0x20,        # wait1: BIT $2002
        0x10, 0xFB,              # BPL wait1
        0xAD, 0x02, 0x20,        # LDA $2002
        0xE6, 0x10,              # INC $10
        0xA5, 0x10,              # LDA $10
        0x29, 0x3F,              # AND #$3F
        0x85, 0x10,              # STA $10
        0xA9, 0x3F,              # LDA #$3F
        0x8D, 0x06, 0x20,        # STA $2006
        0xA9, 0x00,              # LDA #$00
        0x8D, 0x06, 0x20,        # STA $2006
        0xA5, 0x10,              # LDA $10
        0x8D, 0x07, 0x20,        # STA $2007
        0xA9, 0x00,              # LDA #$00
        0x8D, 0x06, 0x20,        # STA $2006
        0x8D, 0x06, 0x20,        # STA $2006
        0x8D, 0x05, 0x20,        # STA $2005
        0x8D, 0x05, 0x20,        # STA $2005
        0x2C, 0x02, 0x20,        # wait2: BIT $2002
        0x30, 0xFB,              # BMI wait2
        0x4C, 0x13, 0xC0,        # JMP $C013
    ])
    prg = bytearray(0x4000)
    prg[:len(code)] = code
    prg[0x3FFA:0x3FFC] = struct.pack('<H', 0xC000)  # NMI
    prg[0x3FFC:0x3FFE] = struct.pack('<H', 0xC000)  # RESET
    prg[0x3FFE:0x4000] = struct.pack('<H', 0xC000)  # IRQ
    header = b'NES\x1a' + bytes([1, 1, 0, 0]) + bytes(8)
    return header + bytes(prg) + bytes(0x2000)


def emphasis_rom():
    """A 16 KiB NROM that paints the backdrop with all 512 emphasis states.

    The fixture cycles emphasis 0..7 in $2001 bits 5-7 and colour 0..63 in
    $3F00, one pair per frame, and wraps after the 512th so a probe can start
    anywhere in the cycle and still see every pair.  It keeps the two counters
    in $10 (emphasis) and $11 (colour) so a probe can label each sampled frame
    without reading the write-only registers.
    """
    program = bytearray()
    labels = {}

    def emit(*bytes_):
        program.extend(bytes_)

    def label(name):
        labels[name] = len(program)

    def branch(opcode, target):
        program.append(opcode)
        program.append(0)
        offset = labels[target] - len(program)
        program[-1] = offset & 0xFF

    emit(0x78)                          # SEI
    emit(0xD8)                          # CLD
    emit(0xA2, 0xFF)                    # LDX #$FF
    emit(0x9A)                          # TXS
    emit(0xA9, 0x00, 0x8D, 0x00, 0x20)  # LDA #$00; STA $2000
    emit(0xA9, 0x0A, 0x8D, 0x01, 0x20)  # LDA #$0A; STA $2001 (background on)
    emit(0xA9, 0x00, 0x85, 0x10, 0x85, 0x11)  # LDA #$00; STA $10; STA $11
    label('loop')
    emit(0xA5, 0x10)                    # LDA $10
    emit(0x0A, 0x0A, 0x0A, 0x0A, 0x0A)  # ASL x5 (emphasis << 5)
    emit(0x09, 0x0A)                    # ORA #$0A
    emit(0x8D, 0x01, 0x20)              # STA $2001
    emit(0xA9, 0x3F, 0x8D, 0x06, 0x20)  # LDA #$3F; STA $2006
    emit(0xA9, 0x00, 0x8D, 0x06, 0x20)  # LDA #$00; STA $2006
    emit(0xA5, 0x11, 0x8D, 0x07, 0x20)  # LDA $11; STA $2007
    emit(0xA9, 0x00, 0x8D, 0x05, 0x20)  # LDA #$00; STA $2005
    emit(0x8D, 0x05, 0x20)              # STA $2005
    label('wait2')
    emit(0x2C, 0x02, 0x20)              # BIT $2002
    branch(0x30, 'wait2')               # BMI wait2 (vblank flag clears on read)
    label('wait1')
    emit(0x2C, 0x02, 0x20)              # BIT $2002
    branch(0x10, 'wait1')               # BPL wait1 (next vblank)
    emit(0xE6, 0x11)                    # INC $11
    emit(0xA5, 0x11, 0xC9, 0x40)        # LDA $11; CMP #$40
    branch(0xD0, 'loop')                # BNE loop
    emit(0xA9, 0x00, 0x85, 0x11)        # LDA #$00; STA $11
    emit(0xE6, 0x10)                    # INC $10
    emit(0xA5, 0x10, 0xC9, 0x08)        # LDA $10; CMP #$08
    branch(0xD0, 'loop')                # BNE loop
    emit(0xA9, 0x00, 0x85, 0x10)        # LDA #$00; STA $10 (wrap for a probe)
    emit(0x4C)                          # JMP loop
    emit(0x00, 0x00)
    program[-2] = labels['loop'] & 0xFF
    program[-1] = 0xC0
    if len(program) > 0x4000:
        raise ValueError('fixture is too large for a 16 KiB NROM')
    prg = bytearray(0x4000)
    prg[:len(program)] = program
    prg[0x3FFA:0x3FFC] = struct.pack('<H', 0xC000)  # NMI
    prg[0x3FFC:0x3FFE] = struct.pack('<H', 0xC000)  # RESET
    prg[0x3FFE:0x4000] = struct.pack('<H', 0xC000)  # IRQ
    header = b'NES\x1a' + bytes([1, 1, 0, 0]) + bytes(8)
    return header + bytes(prg) + bytes(0x2000)
