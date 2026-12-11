"""Tests for the canonicalising PC trace diff (no emulator).

The synthetic streams use the two real formats: ours is `<clock> BB:PPPP ...` in
uppercase, ares is `BBPPPP ...` in lowercase with no clock.
"""

import contextlib
import importlib.util
import io
import tempfile
import unittest
from pathlib import Path


def load():
    path = Path(__file__).with_name('diff-pc-trace.py')
    spec = importlib.util.spec_from_file_location('diff_pc_trace', path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


dp = load()


def ours_line(clock, pc, d=0, b=0, a=0, x=0, y=0):
    return (f'{clock} {pc >> 16:02X}:{pc & 0xFFFF:04X} '
            f'd={d:04X} b={b:02X} a={a:04X} x={x:04X} y={y:04X}')


def ares_line(pc, d=0, b=0, a=0, x=0, y=0):
    return f'{pc:06x} d={d:04x} b={b:02x} a={a:04x} x={x:04x} y={y:04x}'


def ours_text(pcs, start=100, step=6, registers=None):
    lines = []
    clock = start
    for index, pc in enumerate(pcs):
        values = registers[index] if registers else {}
        lines.append(ours_line(clock, pc, **values))
        clock += step
    return '\n'.join(lines) + '\n'


def ares_text(pcs, registers=None):
    lines = []
    for index, pc in enumerate(pcs):
        values = registers[index] if registers else {}
        lines.append(ares_line(pc, **values))
    return '\n'.join(lines) + '\n'


def run(ours, ares, *extra):
    """Write both streams to a temp dir and run main(); returns (code, stdout, stderr)."""
    with tempfile.TemporaryDirectory() as tmp:
        ours_path = Path(tmp) / 'ours.trace'
        ares_path = Path(tmp) / 'ares.trace'
        ours_path.write_text(ours)
        ares_path.write_text(ares)
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            code = dp.main([str(ours_path), str(ares_path), *extra])
    return code, out.getvalue(), err.getvalue()


# A straight-line prefix, a two-instruction polling loop, a straight-line suffix.
PREFIX = [0x008004, 0x008005, 0x008006, 0x008008]
LOOP = [0x00C3CE, 0x00C3D1]
SUFFIX = [0x00800A, 0x00800B, 0x00800C]


class IdenticalTests(unittest.TestCase):
    def test_identical_streams(self):
        pcs = PREFIX + SUFFIX
        code, out, err = run(ours_text(pcs), ares_text(pcs))
        self.assertEqual(code, 0, err)
        self.assertIn('result          identical canonical streams', out)
        self.assertIn('canonical ours  7', out)
        self.assertIn('canonical ares  7', out)

    def test_lowercase_versus_uppercase(self):
        # Ours is written in lowercase and ares in uppercase: the hex digits
        # must normalise rather than produce a bogus divergence.
        pcs = PREFIX + SUFFIX
        ours = ours_text(pcs).lower()
        ares = ares_text(pcs).upper()
        code, out, err = run(ours, ares)
        self.assertEqual(code, 0, err)
        self.assertIn('identical canonical streams', out)

    def test_ares_power_on_entries_are_dropped(self):
        pcs = PREFIX + SUFFIX
        ares = ares_text([0x000000, 0x008004, 0x008004] + pcs)
        code, out, err = run(ours_text(pcs), ares)
        self.assertEqual(code, 0, err)
        self.assertIn('3 power-on entries dropped, 7 compared', out)


class LoopTests(unittest.TestCase):
    def test_different_iteration_counts_canonicalise_the_same(self):
        ours = PREFIX + LOOP * 3 + SUFFIX
        ares = PREFIX + LOOP * 11 + SUFFIX
        code, out, err = run(ours_text(ours), ares_text(ares))
        self.assertEqual(code, 0, err)
        self.assertIn('identical canonical streams', out)
        # 4 prefix + 2 loop body + 3 suffix; the iteration count is gone.
        self.assertIn('canonical ours  9', out)
        self.assertIn('canonical ares  9', out)

    def test_period_three_cycle_collapses(self):
        body = [0x00D000, 0x00D002, 0x00D004]
        pcs_ours = PREFIX + body * 2 + SUFFIX
        pcs_ares = PREFIX + body * 5 + SUFFIX
        code, out, err = run(ours_text(pcs_ours), ares_text(pcs_ares))
        self.assertEqual(code, 0, err)
        self.assertIn('canonical ours  10', out)

    def test_self_loop_collapses(self):
        pcs_ours = PREFIX + [0x00E000] * 4 + SUFFIX
        pcs_ares = PREFIX + [0x00E000] * 40 + SUFFIX
        code, out, err = run(ours_text(pcs_ours), ares_text(pcs_ares))
        self.assertEqual(code, 0, err)
        self.assertIn('canonical ours  8', out)


class DivergenceTests(unittest.TestCase):
    def test_one_instruction_divergence_is_reported(self):
        ours = PREFIX + SUFFIX
        ares = PREFIX + [0x00800A, 0x00800D, 0x00800C]
        code, out, err = run(ours_text(ours), ares_text(ares))
        self.assertEqual(code, 1, err)
        # Canonical index 5 is the first differing instruction after the prefix.
        self.assertIn('first difference at canonical index 5', out)
        self.assertIn('> 5 diff ours 00:800B', out)
        self.assertIn('  5 diff ares 00:800D', out)

    def test_divergence_inside_a_loop_body(self):
        ours = PREFIX + LOOP * 2 + SUFFIX
        ares = PREFIX + [0x00C3CE, 0x00C3D2] * 2 + SUFFIX
        code, out, err = run(ours_text(ours), ares_text(ares))
        self.assertEqual(code, 1, err)
        self.assertIn('ours 00:C3D1', out)
        self.assertIn('ares 00:C3D2', out)

    def test_register_only_divergence_needs_the_register_key(self):
        ours = PREFIX + SUFFIX
        ares = PREFIX + [0x00800A, 0x00800B, 0x00800C]
        # Same path, different accumulator at index 6.
        ares_registers = [{}, {}, {}, {}, {}, {}, {'a': 0x006A}]
        code_pc, out_pc, _ = run(ours_text(ours), ares_text(ares, ares_registers))
        self.assertEqual(code_pc, 0)
        code_regs, out_regs, _ = run(
            ours_text(ours), ares_text(ares, ares_registers), '--key', 'pc+registers'
        )
        self.assertEqual(code_regs, 1)
        self.assertIn('first difference at canonical index 6', out_regs)
        self.assertIn('a=006A', out_regs)

    def test_resync_is_reported(self):
        ours = PREFIX + [0x008010, 0x008012] + SUFFIX
        ares = PREFIX + [0x008010, 0x008012, 0x008014, 0x008016] + SUFFIX
        code, out, err = run(
            ours_text(ours), ares_text(ares), '--resync-run', '3'
        )
        self.assertEqual(code, 1, err)
        self.assertIn('first difference at canonical index 6', out)
        self.assertIn('resync          ours 6 / ares 8: skipped 0 ours and 2 ares', out)

    def test_extra_tail_is_reported(self):
        ours = PREFIX + SUFFIX
        ares = PREFIX + SUFFIX + [0x008020]
        code, out, err = run(ours_text(ours), ares_text(ares))
        self.assertEqual(code, 1, err)
        self.assertIn('then one side ends', out)
        self.assertIn('extra ares [7]', out)


class FileShapeTests(unittest.TestCase):
    def test_appended_file_fails_by_default(self):
        pcs = PREFIX + SUFFIX
        appended = ours_text(pcs) + ours_text(pcs, start=100)
        code, out, err = run(appended, ares_text(pcs))
        self.assertEqual(code, 2)
        self.assertIn('the clock column jumps backwards', err)
        self.assertIn('--appended last', err)

    def test_appended_file_takes_the_final_run(self):
        pcs = PREFIX + SUFFIX
        # The first run is a different program; only the final run matches ares.
        appended = ours_text(PREFIX + [0x008030] + SUFFIX) + ours_text(pcs, start=100)
        code, out, err = run(appended, ares_text(pcs), '--appended', 'last')
        self.assertEqual(code, 0, err)
        self.assertIn('1 appended run(s) dropped', out)
        self.assertIn('using the final run, 7 lines', out)

    def test_a_truncated_last_line_is_dropped(self):
        pcs = PREFIX + SUFFIX
        truncated = ours_text(pcs) + '123456 00:80'
        code, out, err = run(truncated, ares_text(pcs))
        self.assertEqual(code, 0, err)
        self.assertIn('dropped a partial last line (8)', out)

    def test_a_bad_line_in_the_middle_is_refused(self):
        pcs = PREFIX + SUFFIX
        broken = ours_text(pcs).splitlines()
        broken[3] = 'garbage'
        code, out, err = run('\n'.join(broken) + '\n', ares_text(pcs))
        self.assertEqual(code, 2)
        self.assertIn('line 4 is not a PC_TRACE line', err)


if __name__ == '__main__':
    unittest.main()