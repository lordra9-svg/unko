"""Unit tests for the frame-state record differ.

Every case writes synthetic 2112-byte records; no ROMs or emulators are
needed.
"""

import contextlib
import io
import os
import tempfile
import unittest

import frame_state_diff


RECORD_SIZE = frame_state_diff.RECORD_SIZE


def make_record(frame, ram=None, cgram=None, registers=None):
    record = bytearray(RECORD_SIZE)
    record[0:4] = b'FST1'
    record[4:8] = frame.to_bytes(4, 'little')
    for address, value in (ram or {}).items():
        record[8 + address] = value
    for index, value in (cgram or {}).items():
        record[2056 + index] = value
    for name, value in (registers or {}).items():
        offset = dict(frame_state_diff.REGISTER_FIELDS)[name]
        record[offset] = value
    return bytes(record)


def write_file(path, records):
    with open(path, 'wb') as handle:
        for record in records:
            handle.write(record)


def run(args):
    stdout = io.StringIO()
    stderr = io.StringIO()
    with contextlib.redirect_stdout(stdout), contextlib.redirect_stderr(stderr):
        try:
            code = frame_state_diff.main(args)
        except SystemExit as err:  # argparse usage errors
            code = err.code
    return code, stdout.getvalue(), stderr.getvalue()


class FrameStateDiffTests(unittest.TestCase):
    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self._tmp.cleanup)

    def paths(self, left_records, right_records):
        left = os.path.join(self._tmp.name, 'ares.bin')
        right = os.path.join(self._tmp.name, 'unko.bin')
        write_file(left, left_records)
        write_file(right, right_records)
        return left, right

    def compare(self, left_records, right_records, *extra, mode='first'):
        left, right = self.paths(left_records, right_records)
        return run([mode, *extra, left, right])

    def test_identical_files_exit_zero(self):
        records = [make_record(0), make_record(1), make_record(2)]
        code, out, _ = self.compare(records, records)
        self.assertEqual(code, 0)
        self.assertIn('verdict: identical', out)

    def test_single_ram_byte_reports_address_and_frame(self):
        left = [make_record(0), make_record(1), make_record(2)]
        right = [make_record(0), make_record(1, ram={0x0712: 0x7F}),
                 make_record(2)]
        code, out, _ = self.compare(left, right)
        self.assertEqual(code, 1)
        self.assertIn('first differing frame: 1', out)
        self.assertIn('RAM $0712: 00 vs 7F', out)
        self.assertIn('1 byte differ', out)

    def test_cgram_entry_reports_palette_address(self):
        left = [make_record(0, cgram={0: 0x09})]
        right = [make_record(0, cgram={0: 0x01})]
        code, out, _ = self.compare(left, right)
        self.assertEqual(code, 1)
        self.assertIn('cgram[$3F00]: 09 vs 01', out)

    def test_register_difference_reports_field_name(self):
        left = [make_record(0, registers={'ctrl': 0x80})]
        right = [make_record(0, registers={'ctrl': 0x00})]
        code, out, _ = self.compare(left, right)
        self.assertEqual(code, 1)
        self.assertIn('ctrl: 80 vs 00', out)
        self.assertIn('* ctrl: 80 vs 00', out)

    def test_stack_pointer_difference_reports_sp_not_reserved(self):
        left = [make_record(0, registers={'sp': 0xFD})]
        right = [make_record(0, registers={'sp': 0xFB})]
        code, out, _ = self.compare(left, right)
        self.assertEqual(code, 1)
        self.assertIn('first differing field: sp: FD vs FB', out)
        self.assertIn('* sp: FD vs FB', out)
        self.assertNotIn('reserved', out)
        code, out, _ = self.compare(left, right, mode='summary')
        self.assertEqual(code, 1)
        self.assertIn('sp: 0', out)
        self.assertNotIn('reserved', out)

    def test_summary_reports_first_frame_per_field(self):
        left = [make_record(0), make_record(1), make_record(2)]
        right = [make_record(0, registers={'mask': 0x1E}),
                 make_record(1, ram={0x10: 0xAA}),
                 make_record(2)]
        code, out, _ = self.compare(left, right, mode='summary')
        self.assertEqual(code, 1)
        self.assertIn('first differing frame: 0', out)
        self.assertIn('mask: 0', out)
        self.assertIn('ram: 1', out)
        self.assertIn('ctrl: identical', out)

    def test_from_to_bounds_skip_early_difference(self):
        left = [make_record(0), make_record(1), make_record(2)]
        right = [make_record(0, registers={'ctrl': 0x80}),
                 make_record(1), make_record(2)]
        code, out, _ = self.compare(left, right, '--from-frame', '1')
        self.assertEqual(code, 0)
        self.assertIn('verdict: identical', out)

    def test_unavailable_one_side_is_skipped_not_reported(self):
        # ares cannot produce mirroring, so it writes 0xFF; the pair must be
        # skipped, not reported as a difference.
        left = [make_record(0, registers={'mirroring': 0xFF})]
        right = [make_record(0, registers={'mirroring': 0x03})]
        code, out, _ = self.compare(left, right)
        self.assertEqual(code, 0)
        self.assertIn('verdict: identical', out)
        self.assertNotIn('mirroring: FF vs 03', out)
        self.assertIn(
            'skipped: 1 field(s) unavailable (ares 1, unko 0): mirroring', out)

    def test_unavailable_both_sides_is_skipped(self):
        left = [make_record(0, registers={'mirroring': 0xFF})]
        right = [make_record(0, registers={'mirroring': 0xFF})]
        code, out, _ = self.compare(left, right)
        self.assertEqual(code, 0)
        self.assertIn('verdict: identical', out)
        self.assertNotIn('mirroring: FF vs FF', out)
        self.assertIn(
            'skipped: 1 field(s) unavailable (ares 1, unko 1): mirroring', out)

    def test_skipped_field_does_not_mask_a_real_difference(self):
        left = [make_record(0, registers={'mirroring': 0xFF}),
                make_record(1, registers={'mirroring': 0xFF})]
        right = [make_record(0, registers={'mirroring': 0x02}),
                 make_record(1, registers={'mirroring': 0x02},
                             ram={0x20: 0x5A})]
        code, out, _ = self.compare(left, right)
        self.assertEqual(code, 1)
        self.assertIn('first differing frame: 1', out)
        self.assertIn('RAM $0020: 00 vs 5A', out)
        self.assertIn(
            'skipped: 1 field(s) unavailable (ares 1, unko 0): mirroring', out)

    def test_real_ff_in_comparable_field_is_compared(self):
        # 0xFF is a legitimate ctrl value; the sentinel only applies to fields
        # declared unavailable, so this difference must be reported.
        left = [make_record(0, registers={'ctrl': 0xFF})]
        right = [make_record(0, registers={'ctrl': 0xFE})]
        code, out, _ = self.compare(left, right)
        self.assertEqual(code, 1)
        self.assertIn('first differing field: ctrl: FF vs FE', out)
        self.assertNotIn('skipped:', out)

    def test_summary_reports_skipped_fields(self):
        left = [make_record(0, registers={'mirroring': 0xFF}),
                make_record(1, registers={'mirroring': 0xFF})]
        right = [make_record(0, registers={'mirroring': 0x01}),
                 make_record(1, registers={'mirroring': 0x01},
                             ram={0x30: 0x42})]
        code, out, _ = self.compare(left, right, mode='summary')
        self.assertEqual(code, 1)
        self.assertIn('first differing frame: 1', out)
        self.assertIn('ram: 1', out)
        self.assertIn('mirroring: skipped (unavailable)', out)
        self.assertIn(
            'skipped: 1 field(s) unavailable (ares 1, unko 0): mirroring', out)

    def test_truncated_file_is_malformed(self):
        left = [make_record(0)]
        left_path, right_path = self.paths(left, left)
        with open(left_path, 'ab') as handle:
            handle.write(b'\x00' * 10)
        code, _, err = run(['first', left_path, right_path])
        self.assertEqual(code, 2)
        self.assertIn('not a multiple', err)

    def test_bad_magic_is_malformed(self):
        record = bytearray(make_record(0))
        record[0:4] = b'XXXX'
        left_path, right_path = self.paths([bytes(record)], [make_record(0)])
        code, _, err = run(['first', left_path, right_path])
        self.assertEqual(code, 2)
        self.assertIn('bad magic', err)

    def test_frame_index_mismatch_is_malformed(self):
        left = [make_record(0), make_record(2)]
        left_path, right_path = self.paths(left, left)
        code, _, err = run(['first', left_path, right_path])
        self.assertEqual(code, 2)
        self.assertIn('frame index 2 follows 0', err)

    def test_empty_file_is_malformed(self):
        left_path, right_path = self.paths([], [])
        code, _, err = run(['first', left_path, right_path])
        self.assertEqual(code, 2)
        self.assertIn('empty file', err)


if __name__ == '__main__':
    unittest.main()
