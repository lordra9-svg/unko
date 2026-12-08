#!/usr/bin/env python3
"""Compare Unko and AccuNES traces for one ROM.

AccuNES is the sixth NES oracle. It is GPL-3.0, so it never enters this
repository: the differential host is a separate, external GPL crate at
``~/ai/refs/accunes-trace-host`` (built with AccuNES's desktop features off).
This script only shells out to the host binary and to ``unko trace``; it links
nothing and vendors nothing.

Both sides emit the same ``# unko trace v1`` contract:

    # unko trace v1
    core <producer>
    frames <N>
    frame <index> <video:016x> <audio:016x> <geometry:016x>

The score uses the existing trace metric helpers in ``rerun_index.py`` rather
than a second implementation: ``rerun_index.frame_sequence_pct`` is the
fraction of scored frames whose geometry hash is identical. Video and audio
hashes are also counted because a palette or drain-point difference is useful
diagnostic evidence, but they are not the primary score.

Usage:
    accunes_compare.py ROM [--frames N] [--region ntsc|pal|dendy]
        [--press-start N] [--host PATH] [--unko PATH] [--workdir DIR] [--keep]

The host is located by ``UNKO_ACCUNES_HOST`` or the default path
``~/ai/refs/accunes-trace-host/target/release/accunes-trace-host``. When it is
absent the script prints a skip notice and exits 0 (the same clean-skip
convention the Rust tests use when ``test-roms/`` is absent). Pass
``--require-host`` to make a missing host a failure instead.
"""

import argparse
import os
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
if HERE not in sys.path:
    sys.path.insert(0, HERE)

import rerun_index  # noqa: E402 - imported after sys.path is extended

HOST_ENV = 'UNKO_ACCUNES_HOST'
DEFAULT_HOST = os.path.expanduser(
    '~/ai/refs/accunes-trace-host/target/release/accunes-trace-host')
DEFAULT_UNKO = os.path.join(ROOT, 'target/release/unko')
DEFAULT_START = 30
REGIONS = ('ntsc', 'pal', 'dendy')


def resolve_host(explicit=None, environ=None, default=DEFAULT_HOST):
    """Return the host path: explicit flag, then UNKO_ACCUNES_HOST, then default."""
    if explicit:
        return explicit
    environ = os.environ if environ is None else environ
    return environ.get(HOST_ENV) or default


def build_unko_command(unko, rom, frames, out, region=None, press_start=None):
    """Build the ``unko trace`` argv for the same frame count as the host."""
    command = [unko, 'trace', rom, '--frames', str(frames), '--out', out]
    # AccuNES emits no final-state hash, so suppress Unko's state record to
    # keep both traces the same shape.
    command.append('--no-state')
    if region:
        command.extend(['--region', region])
    if press_start is not None:
        command.extend(['--press-start', str(press_start)])
    return command


def build_host_command(host, rom, frames, out, region=None, press_start=None):
    """Build the AccuNES host argv (its documented interface)."""
    command = [host, rom, '--frames', str(frames), '--out', out]
    if region:
        command.extend(['--region', region])
    if press_start is not None:
        command.extend(['--press-start', str(press_start)])
    return command


def trace_meta(path):
    """Validate a trace header and return ``(core, frames)``.

    The producer line differs between cores (``core nes_accuracy_core`` versus
    ``core accunes@<commit>``), but the version comment and frame count are
    required so a truncated or foreign file cannot be scored silently.
    """
    version = None
    core = None
    frames = None
    with open(path, encoding='ascii') as handle:
        for line in handle:
            line = line.strip()
            if not line:
                continue
            if line.startswith('#'):
                if version is None:
                    version = line
                continue
            parts = line.split()
            if parts[0] == 'core' and len(parts) >= 2:
                core = parts[1]
            elif parts[0] == 'frames' and len(parts) >= 2:
                try:
                    frames = int(parts[1])
                except ValueError as error:
                    raise ValueError('%s: bad frame count %r' % (path, parts[1])) from error
            elif parts[0] == 'frame':
                break
        if version != '# unko trace v1':
            raise ValueError('%s: not an unko trace v1 file' % path)
    if core is None:
        raise ValueError('%s: trace has no core line' % path)
    if frames is None:
        raise ValueError('%s: trace has no frame count' % path)
    return core, frames


def score_traces(unko_trace, host_trace, start=DEFAULT_START):
    """Score two traces with the existing rerun_index helpers.

    ``rerun_index.frame_sequence_pct`` owns the geometry frame-sequence score;
    the per-channel counts below are plain hash equality over the same scored
    range and are reported only as supporting evidence.
    """
    ours = rerun_index.parse_trace(unko_trace)
    reference = rerun_index.parse_trace(host_trace)
    count = min(len(ours), len(reference))
    if count <= start:
        raise ValueError(
            'need more than %d frames to score; got unko %d, accunes %d'
            % (start, len(ours), len(reference)))
    scored = count - start
    geometry_pct = rerun_index.frame_sequence_pct(unko_trace, host_trace, 0)
    video_same = sum(
        1 for index in range(start, count) if ours[index][0] == reference[index][0])
    audio_same = sum(
        1 for index in range(start, count) if ours[index][1] == reference[index][1])
    geometry_same = sum(
        1 for index in range(start, count) if ours[index][2] == reference[index][2])
    return {
        'unko_frames': len(ours),
        'host_frames': len(reference),
        'scored_frames': scored,
        'geometry_pct': geometry_pct,
        'video_same': video_same,
        'audio_same': audio_same,
        'geometry_same': geometry_same,
    }


def _run(command, what):
    result = subprocess.run(command, capture_output=True, text=True)
    if result.returncode != 0:
        detail = (result.stderr or result.stdout).strip()
        raise RuntimeError('%s failed (%d): %s' % (what, result.returncode, detail))
    return result


def run(args):
    host = resolve_host(args.host)
    if not os.path.isfile(host):
        message = 'skip: AccuNES host not found: %s' % host
        print('accunes_compare: ' + message, file=sys.stderr)
        print(
            '  build it outside the Unko tree: cd ~/ai/refs/accunes-trace-host && '
            'cargo build --release', file=sys.stderr)
        return 2 if args.require_host else 0
    if not os.path.isfile(args.unko):
        print('accunes_compare: unko binary not found: %s' % args.unko, file=sys.stderr)
        return 2
    if not os.path.isfile(args.rom):
        print('accunes_compare: ROM not found: %s' % args.rom, file=sys.stderr)
        return 2

    workdir = args.workdir or tempfile.mkdtemp(prefix='accunes-compare-')
    os.makedirs(workdir, exist_ok=True)
    unko_trace = os.path.join(workdir, 'unko.trace')
    host_trace = os.path.join(workdir, 'accunes.trace')
    try:
        _run(build_unko_command(
            args.unko, args.rom, args.frames, unko_trace,
            args.region, args.press_start), 'unko trace')
        _run(build_host_command(
            host, args.rom, args.frames, host_trace,
            args.region, args.press_start), 'AccuNES trace host')

        unko_core, unko_frames = trace_meta(unko_trace)
        host_core, host_frames = trace_meta(host_trace)
        if unko_frames != args.frames or host_frames != args.frames:
            raise ValueError(
                'frame count mismatch: requested %d, unko %d, accunes %d'
                % (args.frames, unko_frames, host_frames))
        metrics = score_traces(unko_trace, host_trace)
        if (metrics['unko_frames'] != args.frames
                or metrics['host_frames'] != args.frames):
            raise ValueError(
                'trace record count mismatch: requested %d, unko %d, accunes %d'
                % (args.frames, metrics['unko_frames'], metrics['host_frames']))

        print('rom: %s' % args.rom)
        print('unko: %s (%d frames)' % (unko_core, metrics['unko_frames']))
        print('accunes: %s (%d frames)' % (host_core, metrics['host_frames']))
        print('scored frames: %d..%d (%d frames)'
              % (DEFAULT_START, metrics['unko_frames'] - 1, metrics['scored_frames']))
        print('geometry frame-sequence pct: %.4f%%' % metrics['geometry_pct'])
        print('video hashes identical: %d/%d (%.4f%%)'
              % (metrics['video_same'], metrics['scored_frames'],
                 100.0 * metrics['video_same'] / metrics['scored_frames']))
        print('audio hashes identical: %d/%d (%.4f%%)'
              % (metrics['audio_same'], metrics['scored_frames'],
                 100.0 * metrics['audio_same'] / metrics['scored_frames']))
        print('geometry hashes identical: %d/%d (%.4f%%)'
              % (metrics['geometry_same'], metrics['scored_frames'],
                 100.0 * metrics['geometry_same'] / metrics['scored_frames']))
        return 0
    finally:
        if args.keep or args.workdir:
            print('traces kept in %s' % workdir, file=sys.stderr)
        else:
            for path in (unko_trace, host_trace):
                try:
                    os.remove(path)
                except OSError:
                    pass
            try:
                os.rmdir(workdir)
            except OSError:
                pass


def main(argv=None):
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('rom', metavar='ROM', help='iNES image to trace')
    parser.add_argument('--frames', type=int, default=120,
                        help='frames for both traces (default 120)')
    parser.add_argument('--region', choices=REGIONS,
                        help='timing override passed to both producers')
    parser.add_argument('--press-start', type=int, default=None, metavar='N',
                        help='hold Start for frames N..N+12 in both producers')
    parser.add_argument('--host', default=None, metavar='PATH',
                        help='AccuNES trace host (default: $%s or %s)'
                             % (HOST_ENV, DEFAULT_HOST))
    parser.add_argument('--unko', default=DEFAULT_UNKO, metavar='PATH',
                        help='unko binary (default: %s)' % DEFAULT_UNKO)
    parser.add_argument('--workdir', default=None, metavar='DIR',
                        help='directory for both traces (default: a temp dir)')
    parser.add_argument('--keep', action='store_true',
                        help='keep a temporary work directory')
    parser.add_argument('--require-host', action='store_true',
                        help='treat a missing AccuNES host as an error (exit 2)')
    args = parser.parse_args(argv)
    if args.frames <= 0:
        parser.error('--frames must be positive')
    if args.frames <= DEFAULT_START:
        parser.error('--frames must be greater than %d' % DEFAULT_START)
    try:
        return run(args)
    except (OSError, RuntimeError, ValueError) as error:
        print('accunes_compare: %s' % error, file=sys.stderr)
        return 2


if __name__ == '__main__':
    sys.exit(main())