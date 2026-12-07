"""Generator-only tests for the tight vblank dot-probe NROM.

No emulator and no ROM file: the 6502 program is hand-assembled by the
generator and checked structurally here.  The delay-loop simulator also checks
that the emitted cycle count matches the model and that no taken branch crosses
a page boundary (the 6502 adds a cycle for those).
"""

import importlib.util
import struct
import unittest
from pathlib import Path


def load(name):
    path = Path(__file__).with_name(name)
    spec = importlib.util.spec_from_file_location(name.replace('-', '_'), path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


gen = load('gen-vblank-probe-tight-rom.py')
base = gen.base


def run_delay(cycles):
    """Assemble one exact delay and return (reported cycles, simulated, crosses)."""
    asm = gen.Assembler(0x8000)
    reported = gen.emit_exact_delay(asm, cycles, 't')
    code = bytearray(asm.finish())
    pc = 0x8000
    total = 0
    x = y = 0
    last_zero = False
    crosses = []
    steps = 0
    while pc - 0x8000 < len(code):
        steps += 1
        if steps > 2_000_000:
            raise AssertionError('delay simulator did not terminate')
        op = code[pc - 0x8000]
        if op == 0xA0:                      # LDY #imm
            y = code[pc + 1 - 0x8000]
            last_zero = y == 0
            pc += 2
            total += 2
        elif op == 0xA2:                    # LDX #imm
            x = code[pc + 1 - 0x8000]
            last_zero = x == 0
            pc += 2
            total += 2
        elif op == 0xCA:                    # DEX
            x = (x - 1) & 0xFF
            last_zero = x == 0
            pc += 1
            total += 2
        elif op == 0xD0:                    # BNE rel
            off = code[pc + 1 - 0x8000]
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
            target = code[pc + 1 - 0x8000] | (code[pc + 2 - 0x8000] << 8)
            pc = target
            total += 3
        else:
            raise AssertionError(f'unexpected opcode {op:02X} at {pc:04X}')
    return reported, total, crosses


class HeaderTests(unittest.TestCase):
    def test_is_a_24_kib_nrom(self):
        for window in ('set', 'clear'):
            rom = gen.build(window)
            self.assertEqual(len(rom), 16 + 0x4000 + 0x2000)
            self.assertEqual(rom[:4], b'NES\x1a')
            self.assertEqual(rom[4], 1)
            self.assertEqual(rom[5], 1)
            self.assertEqual(rom[6] & 0x0F, 0)
            self.assertEqual(rom[7] & 0x0F, 0)

    def test_vectors_point_into_the_program(self):
        rom = gen.build('set')
        prg = rom[16:16 + 0x4000]
        nmi, reset, irq = struct.unpack('<HHH', prg[0x3FFA:0x4000])
        self.assertEqual(reset, 0xC000)
        self.assertEqual(nmi, irq)
        self.assertGreaterEqual(nmi, 0xC000)
        self.assertLess(nmi, 0xC000 + 0x1000)

    def test_deterministic(self):
        self.assertEqual(gen.build('set'), gen.build('set'))
        self.assertEqual(gen.build('clear'), gen.build('clear'))


class TimingTests(unittest.TestCase):
    def test_superframe_is_two_ntsc_frames_of_cpu_cycles(self):
        self.assertEqual(gen.EVEN_FRAME_DOTS, 89342)
        self.assertEqual(gen.ODD_FRAME_DOTS, 89341)
        self.assertEqual(gen.SUPERFRAME_DOTS, 178683)
        self.assertEqual(gen.SLOT_CYCLES, 59561)
        self.assertEqual(gen.READ_SEPARATION_DOTS, 89343)
        self.assertEqual(gen.READ_SEPARATION, 29781)

    def test_delay_formula_and_simulation(self):
        # The model formula is exact, and every plan emitted by the generator
        # simulates to the requested cycle count without a page-crossing branch.
        values = [c for c in range(0, 200) if c != 1]
        for cycles in values + [500, 1000, 2048, 29767, 29665, 27564]:
            self.assertIsNotNone(gen.find_delay(cycles), cycles)
            reported, simulated, crosses = run_delay(cycles)
            self.assertEqual(reported, cycles)
            self.assertEqual(simulated, cycles)
            self.assertEqual(crosses, [], cycles)

    def test_no_page_cross_in_any_slot_delay(self):
        for window in ('set', 'clear'):
            plan = gen.build_plan(window)
            for entry in plan['phases']:
                for key in ('d1', 'd2', 'd3'):
                    _, simulated, crosses = run_delay(entry[key])
                    self.assertEqual(simulated, entry[key])
                    self.assertEqual(crosses, [], (window, entry['phase'], key))

    def test_slot_cycle_budget(self):
        for window in ('set', 'clear'):
            plan = gen.build_plan(window)
            for entry in plan['phases']:
                d1, d2, d3 = gen.slot_delays(entry['phase'], plan['a_base'])
                self.assertEqual((d1, d2, d3),
                                 (entry['d1'], entry['d2'], entry['d3']))
                self.assertGreaterEqual(min(d1, d2, d3), 0)
                # A read is a_base + phase; the second is READ_SEPARATION later.
                a_off = 8 + d1 + entry['ladder']
                self.assertEqual(a_off, plan['a_base'] + entry['phase'])
                b_off = a_off + 14 + d2 + entry['ladder']
                self.assertEqual(b_off - a_off, gen.READ_SEPARATION)
                # 41 fixed cycles + three delays + two ladders = slot.
                self.assertEqual(
                    41 + d1 + d2 + d3 + 2 * entry['ladder'],
                    gen.SLOT_CYCLES)

    def test_phase_one_is_a_coarse_delay_not_a_snippet(self):
        self.assertEqual(gen.ladder_cost(0), 0)
        self.assertEqual(gen.ladder_cost(1), 0)
        self.assertEqual(gen.ladder_cost(2), 2)
        self.assertEqual(gen.ladder_cost(31), 31)
        d1_0, _, _ = gen.slot_delays(0, 20000)
        d1_1, _, _ = gen.slot_delays(1, 20000)
        self.assertEqual(d1_1, d1_0 + 1)   # one extra cycle in the coarse delay

    def test_event_cycles(self):
        self.assertEqual(gen.event_cycles('set'), 29780)
        self.assertEqual(gen.event_cycles('clear'), 2272)
        with self.assertRaises(ValueError):
            gen.event_cycles('bogus')


class ProbeReadTests(unittest.TestCase):
    def test_sixty_four_main_loop_reads(self):
        for window in ('set', 'clear'):
            rom = gen.build(window)
            # LDA $2002 absolute is the only probe instruction.
            self.assertEqual(rom.count(b'\xad\x02\x20'), gen.NFRAMES, window)

    def test_init_read_is_bit_and_handler_does_not_read(self):
        rom = gen.build('set')
        prg = rom[16:16 + 0x4000]
        self.assertEqual(prg.count(b'\x2c\x02\x20'), 1)   # BIT $2002 setup
        # The handler is PHA/LDA/STA/LDA/STA/PLA/RTI = 12 bytes and must not
        # observe $2002; the 64 absolute reads belong to the slots.
        nmi = struct.unpack('<H', prg[0x3FFA:0x3FFC])[0]
        start = nmi - 0xC000
        self.assertNotIn(b'\xad\x02\x20', prg[start:start + 12])
        self.assertLess(prg.find(b'\x2c\x02\x20'),
                        prg.find(b'\xad\x02\x20'))

    def test_set_and_clear_have_the_same_shape(self):
        set_rom = gen.build('set')
        clear_rom = gen.build('clear')
        self.assertEqual(len(set_rom), len(clear_rom))
        self.assertNotEqual(set_rom, clear_rom)
        for rom in (set_rom, clear_rom):
            self.assertEqual(rom.count(b'\xad\x02\x20'), gen.NFRAMES)

    def test_each_slot_has_two_reads(self):
        # 32 phases * 2 reads = 64 probes.
        self.assertEqual(gen.NPHASES * 2, gen.NFRAMES)
        self.assertEqual(len(gen.build_plan('set')['phases']), gen.NPHASES)


class TableTests(unittest.TestCase):
    def test_wram_tables(self):
        self.assertEqual(gen.STATUS, 0x0300)
        self.assertEqual(gen.LADDER, 0x03C0)
        self.assertEqual(gen.NFRAMES, 64)
        for table in (gen.STATUS, gen.LADDER):
            self.assertEqual(table + gen.NFRAMES - 1, table + 63)
            self.assertLess(table + gen.NFRAMES, 0x0800)

    def test_painted_grids(self):
        for row in (8, 17):
            lo, hi = base.screen_addresses(row)
            self.assertEqual(len(lo), gen.NFRAMES)
            self.assertEqual(len(hi), gen.NFRAMES)
            for index in range(gen.NFRAMES):
                r, c = divmod(index, 8)
                self.assertEqual((hi[index] << 8) | lo[index],
                                 0x2000 + (row + r) * 32 + 12 + c)

    def test_chr_has_four_solid_tiles(self):
        rom = gen.build('set')
        chr_rom = rom[16 + 0x4000:]
        self.assertEqual(len(chr_rom), 0x2000)
        self.assertEqual(chr_rom[:16], bytes(16))
        self.assertEqual(chr_rom[16:24], b'\xff' * 8)
        self.assertEqual(chr_rom[24:32], bytes(8))
        self.assertEqual(chr_rom[32:40], bytes(8))
        self.assertEqual(chr_rom[40:48], b'\xff' * 8)
        self.assertEqual(chr_rom[48:64], b'\xff' * 16)


if __name__ == '__main__':
    unittest.main()
