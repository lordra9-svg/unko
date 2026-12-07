"""Generator-only tests for the first-party vblank dot-probe NROM.

No emulator and no ROM file: the 6502 program is hand-assembled by the
generator and checked structurally here.
"""

import importlib.util
import struct
import unittest
from pathlib import Path


def load_generator():
    path = Path(__file__).with_name("gen-vblank-probe-rom.py")
    spec = importlib.util.spec_from_file_location("gen_vblank_probe_rom", path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


gen = load_generator()


class HeaderTests(unittest.TestCase):
    def test_is_a_24_kib_nrom(self):
        rom = gen.build("set")
        self.assertEqual(len(rom), 16 + 0x4000 + 0x2000)
        self.assertEqual(rom[:4], b"NES\x1a")
        self.assertEqual(rom[4], 1)          # 16 KiB PRG
        self.assertEqual(rom[5], 1)          # 8 KiB CHR
        self.assertEqual(rom[6] & 0x0F, 0)   # mapper 0
        self.assertEqual(rom[7] & 0x0F, 0)

    def test_vectors_point_into_the_program(self):
        rom = gen.build("set")
        prg = rom[16:16 + 0x4000]
        nmi, reset, irq = struct.unpack("<HHH", prg[0x3FFA:0x4000])
        self.assertEqual(reset, 0xC000)
        self.assertEqual(nmi, irq)
        self.assertGreaterEqual(nmi, 0xC000)
        self.assertLess(nmi, 0xC000 + 0x1000)

    def test_deterministic(self):
        self.assertEqual(gen.build("set"), gen.build("set"))
        self.assertEqual(gen.build("clear"), gen.build("clear"))


class ProbeReadTests(unittest.TestCase):
    def test_exactly_one_absolute_read_of_2002(self):
        # LDA $2002 (absolute) is the only instruction allowed to observe the
        # flag.  The reset sequence uses STA $2002, a write.
        for window in ("set", "clear"):
            rom = gen.build(window)
            self.assertEqual(rom.count(b"\xad\x02\x20"), 1, window)

    def test_init_only_writes_2002(self):
        rom = gen.build("set")
        prg = rom[16:16 + 0x4000]
        # Reset starts with SEI/CLD; the write to $2002 is STA (8D 02 20).
        self.assertIn(b"\x8d\x02\x20", prg)

    def test_set_and_clear_differ_only_in_the_delay_constant(self):
        set_rom = gen.build("set")
        clear_rom = gen.build("clear")
        self.assertEqual(len(set_rom), len(clear_rom))
        differing = sum(a != b for a, b in zip(set_rom, clear_rom))
        self.assertGreater(differing, 0)
        self.assertLessEqual(differing, 8)
        # Both still carry the single probe read and the same vectors.
        for rom in (set_rom, clear_rom):
            self.assertEqual(rom.count(b"\xad\x02\x20"), 1)


class LadderTests(unittest.TestCase):
    def test_every_phase_cost_is_reachable(self):
        phases = gen.ladder_phases()
        self.assertEqual(phases[0], 0)
        self.assertEqual(phases[1], 2)
        self.assertEqual(phases[-1], gen.MAX_PHASE)
        self.assertEqual(len(set(phases)), len(phases))
        self.assertNotIn(1, phases)          # cost 1 is not realisable with 2/3
        for cost in phases:
            snippet = gen.ladder_snippet(cost)
            cycles = sum(3 if b == 0x48 else 2 for b in snippet)
            self.assertEqual(cycles, cost, f"cost {cost}")
            self.assertEqual(gen.ladder_cycles(cost), cost + 3)
            self.assertLessEqual(set(snippet), {0x48, 0xEA})

    def test_ladder_uses_only_pha_and_nop(self):
        for cost in gen.ladder_phases():
            self.assertLessEqual(set(gen.ladder_snippet(cost)), {0x48, 0xEA})


class ScreenTests(unittest.TestCase):
    def test_status_grid_addresses(self):
        lo, hi = gen.screen_addresses(8)
        self.assertEqual(len(lo), gen.NFRAMES)
        self.assertEqual(len(hi), gen.NFRAMES)
        for index in range(gen.NFRAMES):
            row, col = divmod(index, 8)
            self.assertEqual((hi[index] << 8) | lo[index],
                             0x2000 + (8 + row) * 32 + 12 + col)

    def test_chr_has_four_solid_tiles(self):
        rom = gen.build("set")
        chr_rom = rom[16 + 0x4000:]
        self.assertEqual(len(chr_rom), 0x2000)
        self.assertEqual(chr_rom[:16], bytes(16))                 # tile 0
        self.assertEqual(chr_rom[16:24], b"\xff" * 8)             # tile 1 p0
        self.assertEqual(chr_rom[24:32], bytes(8))                # tile 1 p1
        self.assertEqual(chr_rom[32:40], bytes(8))                # tile 2 p0
        self.assertEqual(chr_rom[40:48], b"\xff" * 8)             # tile 2 p1
        self.assertEqual(chr_rom[48:64], b"\xff" * 16)            # tile 3

    def test_scratch_tables_are_in_cpu_ram(self):
        self.assertEqual(gen.STATUS, 0x0300)
        self.assertEqual(gen.SUPPRESS, 0x03C0)
        self.assertEqual(gen.NFRAMES, 64)


if __name__ == "__main__":
    unittest.main()