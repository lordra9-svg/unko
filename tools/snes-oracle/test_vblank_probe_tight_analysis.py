"""Tests for the tight-probe result decoder (no emulator)."""

import importlib.util
import tempfile
import unittest
from pathlib import Path


def load():
    path = Path(__file__).with_name('analyse-vblank-probe-tight.py')
    spec = importlib.util.spec_from_file_location('analyse_tight', path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


an = load()


class AresTests(unittest.TestCase):
    def test_drops_setup_read_and_parses_dots(self):
        lines = ['f=0 y=100 x=10 r=2 d=00']
        for i in range(64):
            line = 240 if i < 10 else 241
            dot = 339 if i < 10 else i - 10
            value = 0x00 if i < 10 else 0x80
            lines.append(f'f={i + 1} y={line} x={dot} r=2 d={value:02X}')
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / 'reads.log'
            path.write_text('\n'.join(lines))
            reads = an.ares_reads(path)
        self.assertEqual(len(reads), 64)
        self.assertEqual(reads[0]['where'], 240 * 341 + 339)
        last, first, width = an.bracket(reads, 'set')
        self.assertEqual(last['where'], 240 * 341 + 339)
        self.assertEqual(first['where'], 241 * 341 + 0)
        self.assertEqual(width, 2)

    def test_clear_bracket(self):
        reads = [
            {'frame': 1, 'line': 260, 'dot': 340, 'where': 260 * 341 + 340, 'value': 0x80},
            {'frame': 2, 'line': 261, 'dot': 0, 'where': 261 * 341 + 0, 'value': 0x00},
        ]
        last, first, width = an.bracket(reads, 'clear')
        self.assertEqual(last['where'], 260 * 341 + 340)
        self.assertEqual(first['where'], 261 * 341 + 0)
        self.assertEqual(width, 1)


class MesenTests(unittest.TestCase):
    def test_pre_render_line_is_261(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / 'reads.txt'
            path.write_text('READ\t5\t-1\t0\t128\nREAD\t6\t-1\t1\t0\n')
            reads = an.mesen_reads(path)
        self.assertEqual(reads[0]['where'], 261 * 341 + 0)
        self.assertEqual(reads[1]['where'], 261 * 341 + 1)


class WramTests(unittest.TestCase):
    def test_fceux_status(self):
        values = ['00'] * 26 + ['80'] * 38
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / 'dump.txt'
            path.write_text('iter 0\nstatus ' + ' '.join(values) + '\n')
            status = an.fceux_status(path)
        self.assertEqual(len(status), 64)
        i0, i1 = an.index_bracket(status, 'set')
        self.assertEqual((i0, i1), (25, 26))
        self.assertEqual((i0 // 2, 'AB'[i0 % 2]), (12, 'B'))
        self.assertEqual((i1 // 2, 'AB'[i1 % 2]), (13, 'A'))

    def test_nestopia_binary(self):
        data = bytearray(2048)
        data[0x300:0x300 + 64] = bytes([0x80] * 24 + [0x00] * 40)
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / 'wram.bin'
            path.write_bytes(data)
            status = an.nestopia_wram(path)
        self.assertEqual(len(status), 64)
        i0, i1 = an.index_bracket(status, 'clear')
        self.assertEqual((i0, i1), (23, 24))

    def test_mesen_wram_lines(self):
        lines = [f'S\t{i}\t{0 if i < 27 else 128}' for i in range(64)]
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / 'wram.txt'
            path.write_text('\n'.join(lines))
            status = an.mesen_wram(path)
        self.assertEqual(status[:27], [0] * 27)
        self.assertEqual(status[27:], [128] * 37)


if __name__ == '__main__':
    unittest.main()
