"""Unit tests for the AccuNES differential adapter.

No ROMs and no emulator: argument building, the missing-host skip, and the
trace parser/scorer are exercised with synthetic ``# unko trace v1`` fixtures.
"""

import contextlib
import io
import os
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

import accunes_compare  # noqa: E402


def write_trace(path, core, frames, hashes):
    """Write a valid trace; *hashes* is a list of (video, audio, geometry)."""
    with open(path, 'w', encoding='ascii') as handle:
        handle.write('# unko trace v1\n')
        handle.write('core %s\n' % core)
        handle.write('frames %d\n' % frames)
        for index, (video, audio, geometry) in enumerate(hashes):
            handle.write('frame %d %016x %016x %016x\n'
                         % (index, video, audio, geometry))


class ArgumentTests(unittest.TestCase):
    def test_unko_command_shape(self):
        command = accunes_compare.build_unko_command(
            '/bin/unko', 'rom.nes', 120, '/tmp/u.trace')
        self.assertEqual(command, [
            '/bin/unko', 'trace', 'rom.nes', '--frames', '120',
            '--out', '/tmp/u.trace', '--no-state'])

    def test_unko_command_passes_region_and_start(self):
        command = accunes_compare.build_unko_command(
            'unko', 'rom.nes', 60, 'u.trace', region='pal', press_start=12)
        self.assertEqual(command[-4:], ['--region', 'pal', '--press-start', '12'])
        self.assertIn('--no-state', command)

    def test_host_command_shape(self):
        command = accunes_compare.build_host_command(
            '/host', 'rom.nes', 120, '/tmp/a.trace')
        self.assertEqual(command, [
            '/host', 'rom.nes', '--frames', '120', '--out', '/tmp/a.trace'])
        self.assertNotIn('--no-state', command)

    def test_host_command_passes_region_and_start(self):
        command = accunes_compare.build_host_command(
            'host', 'rom.nes', 60, 'a.trace', region='dendy', press_start=7)
        self.assertEqual(command[-4:], ['--region', 'dendy', '--press-start', '7'])

    def test_resolve_host_precedence(self):
        self.assertEqual(
            accunes_compare.resolve_host('explicit', {'UNKO_ACCUNES_HOST': 'env'}),
            'explicit')
        self.assertEqual(
            accunes_compare.resolve_host(None, {'UNKO_ACCUNES_HOST': 'env'}),
            'env')
        self.assertEqual(
            accunes_compare.resolve_host(None, {}, default='fallback'),
            'fallback')


class SkipTests(unittest.TestCase):
    def test_missing_host_exits_zero_with_message(self):
        stderr = io.StringIO()
        with contextlib.redirect_stderr(stderr):
            code = accunes_compare.main([
                'rom.nes', '--host', '/nonexistent/accunes-trace-host'])
        self.assertEqual(code, 0)
        self.assertIn('skip: AccuNES host not found', stderr.getvalue())

    def test_missing_host_require_host_is_an_error(self):
        stderr = io.StringIO()
        with contextlib.redirect_stderr(stderr):
            code = accunes_compare.main([
                'rom.nes', '--host', '/nonexistent/accunes-trace-host',
                '--require-host'])
        self.assertEqual(code, 2)
        self.assertIn('skip: AccuNES host not found', stderr.getvalue())


class TraceTests(unittest.TestCase):
    def setUp(self):
        self.directory = tempfile.TemporaryDirectory()

    def tearDown(self):
        self.directory.cleanup()

    def path(self, name):
        return os.path.join(self.directory.name, name)

    def test_meta_reads_core_and_frames(self):
        path = self.path('a.trace')
        write_trace(path, 'accunes@abc123', 3, [(1, 2, 3), (4, 5, 6), (7, 8, 9)])
        self.assertEqual(accunes_compare.trace_meta(path), ('accunes@abc123', 3))

    def test_meta_rejects_foreign_file(self):
        path = self.path('bad.trace')
        with open(path, 'w', encoding='ascii') as handle:
            handle.write('# something else\nframe 0 1 1 1\n')
        with self.assertRaises(ValueError):
            accunes_compare.trace_meta(path)

    def test_meta_rejects_missing_frames_line(self):
        path = self.path('noframes.trace')
        with open(path, 'w', encoding='ascii') as handle:
            handle.write('# unko trace v1\ncore accunes@abc\nframe 0 1 2 3\n')
        with self.assertRaises(ValueError):
            accunes_compare.trace_meta(path)

    def test_score_uses_rerun_index_frame_sequence(self):
        unko = self.path('u.trace')
        host = self.path('a.trace')
        ours = []
        theirs = []
        for index in range(40):
            ours.append((index + 1, index + 2, index + 3))
            # Frames 0..29 are only warm-up (not scored). Of the ten scored
            # frames, eight geometry hashes match, five video and seven audio.
            geometry = index + 3 if index < 38 else 0xDEAD
            theirs.append((index + 1 if index < 35 else 0xBEEF,
                           index + 2 if index < 37 else 0xBEEF,
                           geometry))
        write_trace(unko, 'nes_accuracy_core', 40, ours)
        write_trace(host, 'accunes@abc', 40, theirs)
        metrics = accunes_compare.score_traces(unko, host)
        self.assertEqual(metrics['scored_frames'], 10)
        self.assertEqual(metrics['geometry_same'], 8)
        self.assertEqual(metrics['video_same'], 5)
        self.assertEqual(metrics['audio_same'], 7)
        self.assertEqual(metrics['geometry_pct'], 80.0)

    def test_score_rejects_too_few_frames(self):
        unko = self.path('u.trace')
        host = self.path('a.trace')
        hashes = [(index, index, index) for index in range(10)]
        write_trace(unko, 'nes_accuracy_core', 10, hashes)
        write_trace(host, 'accunes@abc', 10, hashes)
        with self.assertRaises(ValueError):
            accunes_compare.score_traces(unko, host)


if __name__ == '__main__':
    unittest.main()