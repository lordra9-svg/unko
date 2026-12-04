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
