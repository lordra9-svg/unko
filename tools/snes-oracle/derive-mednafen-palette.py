#!/usr/bin/env python3
"""Derive tools/snes-oracle/mednafen-palette.txt by running Mednafen, not by
reading its source.

Mednafen has no scripting interface, so the palette is measured from its own
video output: nes_palette_fixture.palette_rom() cycles the backdrop through the
64 NES colours one per frame, Mednafen records the run losslessly with
-qtrecord, and the script reads one pixel from every frame.  The first frame
whose colour differs from frame 0 is the fixture's first write (colour 1); the
value of a frame is therefore (frame - first + 1) mod 64.  Two full cycles must
agree before the table is accepted.

Usage: derive-mednafen-palette.py [--out PATH] [--timeout SECONDS]
"""

import argparse
import os
import shutil
import signal
import subprocess
import sys
import tempfile
import time

from nes_palette_fixture import palette_rom

WIDTH = 256
HEIGHT = 224
STRIDE = WIDTH * HEIGHT * 3

DEFAULT_MEDNAFEN = 'mednafen'


def record(mednafen, ffmpeg, cage, workdir, timeout):
    rom = os.path.join(workdir, 'palette.nes')
    mov = os.path.join(workdir, 'palette.mov')
    with open(rom, 'wb') as handle:
        handle.write(palette_rom())

    env = os.environ.copy()
    env.update({
        'WLR_BACKENDS': 'headless',
        'WLR_LIBINPUT_NO_DEVICES': '1',
        'WLR_RENDERER': 'pixman',
        'LIBGL_ALWAYS_SOFTWARE': '1',
    })
    log = os.path.join(workdir, 'mednafen.log')
    with open(log, 'wb') as out:
        proc = subprocess.Popen(
            [cage, '--', mednafen, '-force_module', 'nes', '-sound', '0',
             '-nes.xscale', '1', '-nes.yscale', '1',
             '-qtrecord.w_double_threshold', '0',
             '-qtrecord.h_double_threshold', '0',
             '-qtrecord', mov, rom],
            env=env, stdout=out, stderr=subprocess.STDOUT, preexec_fn=os.setsid)

    # 64 colours per cycle; four seconds at 60 fps is more than three cycles.
    deadline = time.monotonic() + min(timeout, 8.0)
    while time.monotonic() < deadline:
        if proc.poll() is not None:
            break
        time.sleep(0.05)
    try:
        os.killpg(proc.pid, signal.SIGTERM)
    except ProcessLookupError:
        pass
    try:
        proc.wait(timeout=5)
    except subprocess.TimeoutExpired:
        try:
            os.killpg(proc.pid, signal.SIGKILL)
        except ProcessLookupError:
            pass
        proc.wait()
    if not os.path.exists(mov):
        raise RuntimeError('no recording written (see %s)' % log)

    raw = os.path.join(workdir, 'palette.raw')
    subprocess.run([ffmpeg, '-v', 'error', '-i', mov, '-fps_mode', 'passthrough',
                    '-f', 'rawvideo', '-pix_fmt', 'rgb24', raw], check=True)
    with open(raw, 'rb') as handle:
        return handle.read()


def table_from_frames(raw):
    count = len(raw) // STRIDE
    if count < 3 * 64:
        raise RuntimeError('only %d frames recorded, need 3 cycles' % count)

    def colour(frame):
        offset = frame * STRIDE + ((HEIGHT // 2) * WIDTH + 10) * 3
        return raw[offset:offset + 3]

    first = None
    for frame in range(1, count):
        if colour(frame) != colour(0):
            first = frame
            break
    if first is None:
        raise RuntimeError('the backdrop never changed')

    table = {}
    for frame in range(first, count):
        value = (frame - first + 1) % 64
        rgb = colour(frame)
        if value in table and table[value] != rgb:
            raise RuntimeError('colour %02X is both %s and %s'
                               % (value, table[value].hex(), rgb.hex()))
        table[value] = rgb
    missing = [value for value in range(64) if value not in table]
    if missing:
        raise RuntimeError('probe missed colours: %s' % missing)
    if count - first < 2 * 64:
        raise RuntimeError('fewer than two full cycles of frames')
    return table


def main(argv=None):
    here = os.path.dirname(os.path.abspath(__file__))
    parser = argparse.ArgumentParser(description=__doc__,
                                     formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('--out', default=os.path.join(here, 'mednafen-palette.txt'))
    parser.add_argument('--mednafen', default=os.environ.get('MEDNAFEN', DEFAULT_MEDNAFEN))
    parser.add_argument('--ffmpeg', default=os.environ.get('FFMPEG', 'ffmpeg'))
    parser.add_argument('--cage', default=os.environ.get('CAGE', 'cage'))
    parser.add_argument('--timeout', type=float, default=30.0)
    args = parser.parse_args(argv)

    workdir = tempfile.mkdtemp(prefix='mednafen-palette-')
    try:
        raw = record(args.mednafen, args.ffmpeg, args.cage, workdir, args.timeout)
        table = table_from_frames(raw)
    finally:
        shutil.rmtree(workdir, ignore_errors=True)

    with open(args.out, 'w', encoding='ascii') as handle:
        handle.write('# Mednafen NES RGB palette, derived from the emulator itself by\n')
        handle.write('# derive-mednafen-palette.py (a first-party ROM paints the backdrop\n')
        handle.write('# with each colour).  Columns: value R G B, hex.\n')
        for value in range(64):
            handle.write('%02X %02X %02X %02X\n' % (value, *table[value]))
    print('wrote %s (%d colours)' % (args.out, len(table)))
    return 0


if __name__ == '__main__':
    sys.exit(main())
