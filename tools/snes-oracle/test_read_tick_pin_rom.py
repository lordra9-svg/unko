"""Generator-only tests for the APU-anchored read-tick-pin NROM.

No emulator and no ROM file: the 6502 program is hand-assembled by the
generator.  The delay simulator checks every per-frame delay at its real
address, including the 6502 page-crossing branch penalty.
"""

import importlib.util
import struct
import unittest
from pathlib import Path


def load():
    path = Path(__file__).with_name("gen-read-tick-pin-rom.py")
    spec = importlib.util.spec_from_file_location("gen_read_tick_pin", path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


gen = load()

BASE = 0xC000
LDA_2002 = b"\xad\x02\x20"
BRANCHES = {0x10, 0x30, 0x50, 0x70, 0x90, 0xB0, 0xD0, 0xF0}


def simulate_delay(code, start, end):
    """Simulate the emitted delay block at its real address."""
    pc = start
    total = 0
    x = y = 0
    last_zero = False
    crosses = []
    steps = 0
    while pc < end:
        steps += 1
        if steps > 2_000_000:
            raise AssertionError("delay simulator did not terminate")
        op = code[pc - BASE]
        if op == 0xA0:                      # LDY #imm
            y = code[pc + 1 - BASE]
            last_zero = y == 0
            pc += 2
            total += 2
        elif op == 0xA2:                    # LDX #imm
            x = code[pc + 1 - BASE]
            last_zero = x == 0
            pc += 2
            total += 2
        elif op == 0xCA:                    # DEX
            x = (x - 1) & 0xFF
            last_zero = x == 0
            pc += 1
            total += 2
        elif op == 0xD0:                    # BNE rel
            off = code[pc + 1 - BASE]
            off = off - 256 if off >= 128 else off
            target = pc + 2 + off
            if not last_zero:
                cross = ((pc + 2) & 0xFF00) != (target & 0xFF00)
                if cross:
                    crosses.append((pc, target))
                total += 3 + (1 if cross else 0)
                pc = target
            else:
                total += 2
                pc += 2
        elif op == 0x88:                    # DEY
            y = (y - 1) & 0xFF
            last_zero = y == 0
            pc += 1
            total += 2
        elif op == 0xEA:                    # NOP
            pc += 1
            total += 2
        elif op == 0x4C:                    # JMP abs
            target = code[pc + 1 - BASE] | (code[pc + 2 - BASE] << 8)
            pc = target
            total += 3
        else:
            raise AssertionError(f"unexpected opcode {op:02X} at {pc:04X}")
    return total, crosses


class HeaderTests(unittest.TestCase):
    def test_is_a_24_kib_nrom(self):
        for kind in ("read", "nmi"):
            rom = gen.build(kind)
            self.assertEqual(len(rom), 16 + 0x4000 + 0x2000)
            self.assertEqual(rom[:4], b"NES\x1a")
            self.assertEqual(rom[4], 1)          # 16 KiB PRG
            self.assertEqual(rom[5], 1)          # 8 KiB CHR
            self.assertEqual(rom[6] & 0x0F, 0)   # mapper 0
            self.assertEqual(rom[7] & 0x0F, 0)

    def test_vectors_point_into_the_program(self):
        for kind in ("read", "nmi"):
            rom = gen.build(kind)
            prg = rom[16:16 + 0x4000]
            nmi, reset, irq = struct.unpack("<HHH", prg[0x3FFA:0x4000])
            self.assertEqual(reset, 0xC000)
            self.assertEqual(irq, gen.LAST["labels"]["irq"])
            self.assertEqual(nmi, gen.LAST["labels"]["nmi"])
            self.assertGreaterEqual(irq, 0xC000)
            self.assertLess(irq, 0xC000 + 0x4000)
            self.assertNotEqual(nmi, irq)

    def test_deterministic(self):
        self.assertEqual(gen.build("read"), gen.build("read"))
        self.assertEqual(gen.build("nmi"), gen.build("nmi"))


class ReadTests(unittest.TestCase):
    def test_read_variant_has_exactly_one_lda_2002(self):
        gen.build("read")
        code = gen.LAST["code"]
        self.assertEqual(code.count(LDA_2002), gen.NFRAMES)

    def test_nmi_variant_has_no_lda_2002(self):
        gen.build("nmi")
        code = gen.LAST["code"]
        self.assertEqual(code.count(LDA_2002), 0)

    def test_only_the_read_variant_observes_the_flag(self):
        # The reset setup uses BIT $2002, which is a read but not an LDA.
        read_rom = gen.build("read")
        nmi_rom = gen.build("nmi")
        self.assertIn(b"\x2c\x02\x20", read_rom)   # BIT $2002 setup
        self.assertIn(b"\x2c\x02\x20", nmi_rom)
        self.assertEqual(read_rom.count(LDA_2002), gen.NFRAMES)
        self.assertEqual(nmi_rom.count(LDA_2002), 0)

    def test_no_conditional_branch_after_the_read(self):
        for kind in ("read", "nmi"):
            gen.build(kind)
            code = gen.LAST["code"]
            blocks = gen.LAST["blocks"]
            for n, (start, delay_end, end) in enumerate(blocks):
                # The read/sample is the first instruction after the delay.
                # Locate it by the fixed block form rather than by its address.
                tail = code[delay_end - BASE:end - BASE]
                if kind == "read":
                    at = tail.find(LDA_2002)
                    self.assertGreaterEqual(at, 0)
                    after = tail[at + len(LDA_2002):]
                else:
                    at = tail.find(b"\xa5\x14")   # LDA $14
                    self.assertGreaterEqual(at, 0)
                    after = tail[at + 2:]
                # After the value is loaded the only instructions are the
                # absolute store and the fixed block tail; no branch exists.
                self.assertEqual(after[:1], b"\x8d")
                if n + 1 < gen.NFRAMES:
                    self.assertEqual(
                        after[3:], bytes([0xE6, gen.ZP_IDX, 0x68, 0x40]))
                else:
                    last = after[3:]
                    self.assertEqual(last[:1], b"\xba")       # TSX
                    self.assertEqual(last[1], 0xA9)           # LDA #<paint
                    self.assertEqual(last[3:6], b"\x9d\x03\x01")  # STA $0103,X
                    self.assertEqual(last[6], 0xA9)           # LDA #>paint
                    self.assertEqual(last[8:11], b"\x9d\x04\x01") # STA $0104,X
                    self.assertEqual(last[11:], bytes([0x68, 0x40]))  # PLA; RTI

    def test_every_read_block_stores_to_a_distinct_slot(self):
        gen.build("read")
        code = gen.LAST["code"]
        for n, (start, delay_end, end) in enumerate(gen.LAST["blocks"]):
            tail = code[delay_end - BASE:end - BASE]
            at = tail.find(LDA_2002)
            self.assertGreaterEqual(at, 0)
            # STA abs RESULT+n follows LDA $2002.
            sta = tail[at + len(LDA_2002):at + len(LDA_2002) + 3]
            self.assertEqual(sta[:1], b"\x8d")
            self.assertEqual(sta[1] | (sta[2] << 8), gen.RESULT + n)


class ModelTests(unittest.TestCase):
    def test_apu_and_frame_constants(self):
        self.assertEqual(gen.APU_PERIOD, 29830)
        self.assertEqual(gen.EVEN_FRAME_DOTS, 89342)
        self.assertEqual(gen.ODD_FRAME_DOTS, 89341)
        self.assertEqual(gen.DOTS_PER_CPU, 3)
        self.assertEqual(gen.STEP, -50)
        self.assertEqual(gen.NFRAMES, 128)
        self.assertEqual(gen.READ_D0, gen.NMI_D0)

    def test_step_gives_a_one_or_two_dot_sweep(self):
        # A -50 cycle step cancels all but 1.5 dots/frame of the 49.33-cycle
        # APU/PPU drift.  Even frames move two dots earlier, odd frames one.
        step_dots = 3 * (gen.APU_PERIOD + gen.STEP)
        self.assertEqual(gen.EVEN_FRAME_DOTS - step_dots, 2)
        self.assertEqual(gen.ODD_FRAME_DOTS - step_dots, 1)

    def test_signal_and_access_are_inside_the_apu_period(self):
        self.assertEqual(gen.SIGNAL, 57)
        # Worst case: the read must finish before the next APU IRQ.
        worst = gen.READ_D0 + gen.SIGNAL + gen.READ_ACCESS + 20
        self.assertLess(worst, gen.APU_PERIOD)

    def test_nmi_handler_preserves_a_and_keeps_the_apu_phase(self):
        gen.build("nmi")
        code = gen.LAST["code"]
        nmi = gen.LAST["labels"]["nmi"] - BASE
        self.assertEqual(code[nmi:nmi + 7],
                         bytes([0x48, 0xA9, 0x01, 0x85, gen.ZP_FLAG,
                                0x68, 0x40]))
        # 18 handler cycles + the 7-cycle interrupt sequence = 25, a multiple
        # of the five-cycle main loop.
        self.assertEqual((18 + 7) % 5, 0)

    def test_delay_simulation_matches_every_block(self):
        for kind in ("read", "nmi"):
            gen.build(kind)
            code = gen.LAST["code"]
            d0 = gen.READ_D0 if kind == "read" else gen.NMI_D0
            for n, (start, delay_end, end) in enumerate(gen.LAST["blocks"]):
                total, crosses = simulate_delay(code, start, delay_end)
                self.assertEqual(total, d0 + gen.STEP * n, (kind, n))
                self.assertEqual(crosses, [], (kind, n))

    def test_variants_share_the_shape_and_only_differ_as_documented(self):
        read_rom = gen.build("read")
        nmi_rom = gen.build("nmi")
        self.assertEqual(len(read_rom), len(nmi_rom))
        self.assertNotEqual(read_rom, nmi_rom)
        self.assertEqual(read_rom.count(LDA_2002), gen.NFRAMES)
        self.assertEqual(nmi_rom.count(LDA_2002), 0)
        # Both have the same number of frame blocks and vectors.
        gen.build("read")
        read_blocks = list(gen.LAST["blocks"])
        gen.build("nmi")
        nmi_blocks = list(gen.LAST["blocks"])
        self.assertEqual(len(read_blocks), len(nmi_blocks))
        self.assertEqual(len(read_blocks), gen.NFRAMES)


class PaintTests(unittest.TestCase):
    def test_screen_grid_is_128_cells(self):
        lo, hi = gen.screen_addresses()
        self.assertEqual(len(lo), gen.NFRAMES)
        self.assertEqual(len(hi), gen.NFRAMES)
        for index in range(gen.NFRAMES):
            row, col = divmod(index, gen.GRID_COLS)
            address = (hi[index] << 8) | lo[index]
            self.assertEqual(address,
                             0x2000 + (gen.GRID_ROW + row) * 32
                             + gen.GRID_COL + col)

    def test_result_table_is_in_internal_ram(self):
        self.assertEqual(gen.RESULT, 0x0300)
        self.assertLess(gen.RESULT + gen.NFRAMES, 0x0800)

    def test_chr_has_four_solid_tiles(self):
        rom = gen.build("read")
        chr_rom = rom[16 + 0x4000:]
        self.assertEqual(len(chr_rom), 0x2000)
        self.assertEqual(chr_rom[:16], bytes(16))
        self.assertEqual(chr_rom[16:24], b"\xff" * 8)
        self.assertEqual(chr_rom[24:32], bytes(8))
        self.assertEqual(chr_rom[32:40], bytes(8))
        self.assertEqual(chr_rom[40:48], b"\xff" * 8)
        self.assertEqual(chr_rom[48:64], b"\xff" * 16)


if __name__ == "__main__":
    unittest.main()
