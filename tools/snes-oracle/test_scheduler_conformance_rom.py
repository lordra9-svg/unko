"""Generator-only tests for the scheduler-conformance suite.

The 6502 is hand-assembled by the generator; no emulator and no ROM file is
needed here.  The tests pin the ROM header/vectors, the signature layout, the
fixed read count and the frame-delay budget, and the decoder's mapping of a
synthetic WRAM image.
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


gen = load('gen-scheduler-conformance-rom.py')
ana = load('analyse-scheduler-conformance.py')
tight = gen.tight


def setUpModule():
    # build once so POLL_INSTRUCTIONS is populated
    gen.build(1)


class HeaderTests(unittest.TestCase):
    def test_is_a_24_kib_nrom(self):
        rom = gen.build(1)
        self.assertEqual(len(rom), 16 + 0x4000 + 0x2000)
        self.assertEqual(rom[:4], b'NES\x1a')
        self.assertEqual(rom[4], 1)
        self.assertEqual(rom[5], 1)
        self.assertEqual(rom[6] & 0x0F, 0)
        self.assertEqual(rom[7] & 0x0F, 0)

    def test_vectors_point_into_the_program(self):
        rom = gen.build(1)
        prg = rom[16:16 + 0x4000]
        nmi, reset, irq = struct.unpack('<HHH', prg[0x3FFA:0x4000])
        self.assertEqual(reset, 0xC000)
        self.assertEqual(nmi, irq)
        self.assertGreaterEqual(nmi, 0xC000)
        self.assertLess(nmi, 0xC000 + 0x1000)

    def test_deterministic(self):
        self.assertEqual(gen.build(1), gen.build(1))

    def test_subtest_two_reuses_the_tight_probe(self):
        self.assertEqual(gen.build(2), tight.build('set'))


class LayoutTests(unittest.TestCase):
    def test_signature_tables_are_contiguous_and_fit(self):
        tables = (gen.STATUS, gen.FIRED, gen.YREM, gen.PCLO, gen.PCHI,
                  gen.SEEN)
        self.assertEqual(tables, (0x0300, 0x0340, 0x0380, 0x03C0, 0x0400,
                                  0x0440))
        for start, end in zip(tables, tables[1:]):
            self.assertEqual(end - start, 64)
        self.assertEqual(gen.SEEN + 64, 0x0480)
        self.assertLessEqual(gen.HEADER + 16, gen.STATUS)

    def test_phase_and_parity_mapping(self):
        for phase in range(gen.NPHASES):
            self.assertEqual(gen.phase_of(2 * phase), phase)
            self.assertEqual(gen.parity_of(2 * phase), 0)
            self.assertEqual(gen.phase_of(2 * phase + 1), phase)
            self.assertEqual(gen.parity_of(2 * phase + 1), 1)
        self.assertEqual(gen.NFRAMES, 64)

    def test_each_table_is_written_by_the_handler(self):
        rom = gen.build(1)
        prg = rom[16:16 + 0x4000]
        for table in (gen.STATUS, gen.FIRED, gen.YREM, gen.PCLO, gen.PCHI,
                      gen.SEEN):
            # STA abs,X (9D) followed by the table address.
            self.assertIn(bytes([0x9D]) + struct.pack('<H', table), prg,
                          hex(table))


class ReadCountTests(unittest.TestCase):
    def test_one_poll_read_and_one_boundary_read(self):
        prg = gen.build(1)[16:16 + 0x4000]
        # The shared poll loop and the NMI handler each contain LDA $2002.
        self.assertEqual(prg.count(b'\xad\x02\x20'), 2)
        # The setup clears a pending flag with BIT $2002.
        self.assertEqual(prg.count(b'\x2c\x02\x20'), 1)

    def test_shared_poll_loop_is_located(self):
        rom = gen.build(1)
        gen.build(1)
        poll = gen.POLL_INSTRUCTIONS[0]
        prg = rom[16:16 + 0x4000]
        off = poll - 0xC000
        self.assertEqual(prg[off:off + 6],
                         bytes([0xAD, 0x02, 0x20, 0x85, gen.ZP_SEEN, 0x88]))
        self.assertEqual(gen.POLL_INSTRUCTIONS,
                         (poll, poll + 3, poll + 5, poll + 6, poll + 8))


class TimingTests(unittest.TestCase):
    def test_loop_and_handler_model(self):
        self.assertEqual(gen.LOOP_CYCLES, 9 * 64 + 3 * 63 + 2 + 6)
        self.assertEqual(gen.LOOP_CYCLES, 773)
        self.assertEqual(gen.HANDLER_TOTAL, 142)
        self.assertEqual(gen.STEADY_CYCLES,
                         gen.LOOP_CYCLES + 6 + 5 + 3 + gen.HANDLER_TOTAL + 3)

    def test_steady_delay_keeps_the_two_frame_total(self):
        # frame_delay + the constant C + the dispatch/prologue is one frame;
        # the A/B pair differs by one cycle so two frames are 59,561 cycles.
        for index in range(1, gen.NFRAMES):
            phase = gen.phase_of(index)
            expected = (gen.ONE_FRAME - gen.STEADY_CYCLES
                        - gen.BUDGET_ADJUST + gen.ladder_extra(phase)
                        + gen.parity_of(index))
            self.assertEqual(gen.frame_delay(index), expected)
        pair = (gen.frame_delay(1) - gen.ladder_extra(0)
                + gen.frame_delay(2) - gen.ladder_extra(1))
        self.assertEqual(pair, 2 * (gen.ONE_FRAME - gen.STEADY_CYCLES
                                    - gen.BUDGET_ADJUST) + 1)
        self.assertEqual(gen.ONE_FRAME * 2 + 1, 59561)

    def test_first_delay_centres_frame_zero(self):
        self.assertEqual(gen.FIRST_DELAY, gen.ONE_FRAME - 384 - 33)

    def test_every_delay_has_an_exact_6802_plan(self):
        for index in range(gen.NFRAMES):
            cycles = gen.frame_delay(index)
            self.assertGreaterEqual(cycles, 12)
            self.assertIsNotNone(tight.find_delay(cycles), (index, cycles))
        self.assertEqual(gen.build_plan()['delays'],
                         [gen.frame_delay(i) for i in range(gen.NFRAMES)])


class DecodeTests(unittest.TestCase):
    def _wram(self, entries):
        wram = bytearray(0x800)
        for index, (status, fired, yrem, pc, seen) in entries.items():
            wram[gen.STATUS + index] = status
            wram[gen.FIRED + index] = fired
            wram[gen.YREM + index] = yrem
            wram[gen.PCLO + index] = pc & 0xFF
            wram[gen.PCHI + index] = pc >> 8
            wram[gen.SEEN + index] = seen
        return wram

    def test_decode_maps_pc_and_iteration(self):
        poll = gen.POLL_INSTRUCTIONS[0]
        wram = self._wram({
            0: (0x80, 1, 34, poll, 0x00),
            1: (0x00, 0, 0xFF, 0, 0x00),
        })
        entries = ana.decode(wram, poll)
        self.assertEqual(entries[0]['phase'], 0)
        self.assertEqual(entries[0]['frame'], 0)
        self.assertEqual(entries[0]['iteration'], 30)
        self.assertEqual(entries[0]['ins'], 'LDA')
        self.assertEqual(entries[0]['status'], 0x80)
        self.assertEqual(entries[1]['fired'], 0)
        self.assertIsNone(entries[1]['iteration'])
        self.assertEqual(entries[1]['ins'], '-')

    def test_summary_counts_fired_and_in_loop(self):
        poll = gen.POLL_INSTRUCTIONS[0]
        wram = self._wram({
            0: (0x80, 1, 34, poll, 0x00),
            2: (0x80, 1, 40, poll + 5, 0x00),
            4: (0x00, 0, 0xFF, 0, 0x00),
        })
        summary = ana.summarise(ana.decode(wram, poll))
        self.assertEqual(summary['fired'], 2)
        self.assertEqual(summary['suppressed'], 62)
        self.assertEqual(summary['inside_loop'], 2)
        self.assertEqual(summary['outside_loop'], 0)
        self.assertEqual(summary['status_80'], 2)


if __name__ == '__main__':
    unittest.main()
