#!/usr/bin/env python3
"""Derive tools/snes-oracle/mesen-palette.txt by running Mesen, not by reading
its source.

Mesen exposes no Lua call that returns its RGB palette, so this helper runs the
first-party fixture in nes_palette_fixture.py under Mesen with a probe script.
The fixture paints the backdrop ($3F00) with all 512 (emphasis, colour) pairs -
one per frame - and the probe records emu.getPixel(0, 0), the emphasis bits from
PPU state and the palette byte for every sampled frame.  The resulting 512-row
table is what mesen_capture.py inverts to recover 9-bit NES indices
(emphasis << 6 | colour).

Usage: derive-mesen-palette.py [--out PATH] [--mesen PATH] [--timeout SECONDS]
"""

import argparse
import os
import re
import shutil
import signal
import subprocess
import sys
import tempfile
import time

import nes_emphasis
from nes_palette_fixture import emphasis_rom

DEFAULT_MESEN = '/var/home/Lordra/ai/refs/mesence/bin/linux-x64/Release/linux-x64/publish/Mesen'
DEFAULT_DOTNET_ROOT = '/home/linuxbrew/.linuxbrew/Cellar/dotnet@10/10.0.404/libexec'

FRAMES = 600

PROBE = r'''
local n = 0
local function onEnd()
  n = n + 1
  local state = emu.getState()
  local emphasis = 0
  if state["ppu.mask.intensifyRed"] then emphasis = emphasis + 1 end
  if state["ppu.mask.intensifyGreen"] then emphasis = emphasis + 2 end
  if state["ppu.mask.intensifyBlue"] then emphasis = emphasis + 4 end
  local colour = emu.read(0, emu.memType.nesPaletteRam)
  local rgb = emu.getPixel(0, 0) & 0xFFFFFF
  print(string.format("P %d %d %d %06X", n, emphasis, colour, rgb))
  if n >= @FRAMES@ then
    print("PAL-END	" .. n)
    emu.stop()
  end
end
emu.addEventCallback(onEnd, emu.eventType.endFrame)
emu.resume()
'''


def run_probe(mesen, dotnet_root, cage, workdir, timeout):
    rom = os.path.join(workdir, 'palette.nes')
    probe = os.path.join(workdir, 'probe.lua')
    log = os.path.join(workdir, 'probe.log')
    err = os.path.join(workdir, 'probe.err')
    with open(rom, 'wb') as handle:
        handle.write(emphasis_rom())
    with open(probe, 'w', encoding='ascii') as handle:
        handle.write(PROBE.replace('@FRAMES@', str(FRAMES)))

    env = os.environ.copy()
    env.update({
        'DOTNET_ROOT': dotnet_root,
        'WLR_BACKENDS': 'headless',
        'WLR_LIBINPUT_NO_DEVICES': '1',
        'WLR_RENDERER': 'pixman',
        'LIBGL_ALWAYS_SOFTWARE': '1',
    })
    with open(log, 'wb') as out, open(err, 'wb') as err_handle:
        proc = subprocess.Popen(
            [cage, '--', mesen, '--lua', probe, rom],
            env=env, stdout=out, stderr=err_handle, preexec_fn=os.setsid)

    deadline = time.monotonic() + timeout
    ended = False
    while time.monotonic() < deadline:
        if os.path.exists(log):
            with open(log, 'rb') as handle:
                handle.seek(max(0, os.path.getsize(log) - 256))
                if b'PAL-END' in handle.read():
                    ended = True
                    break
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

    if not ended:
        raise RuntimeError('palette probe did not finish (see %s)' % err)

    records = []
    with open(log, encoding='latin1') as handle:
        for line in handle:
            match = re.match(r'P (\d+) (\d) (\d+) ([0-9A-Fa-f]{6})$', line.strip())
            if not match:
                continue
            records.append((int(match.group(2)), int(match.group(3)),
                            int(match.group(4), 16)))
    return records


def main(argv=None):
    here = os.path.dirname(os.path.abspath(__file__))
    parser = argparse.ArgumentParser(description=__doc__,
                                     formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('--out', default=os.path.join(here, 'mesen-palette.txt'))
    parser.add_argument('--mesen', default=os.environ.get('MESEN', DEFAULT_MESEN))
    parser.add_argument('--dotnet-root',
                        default=os.environ.get('MESEN_DOTNET_ROOT', DEFAULT_DOTNET_ROOT))
    parser.add_argument('--cage', default=os.environ.get('CAGE', 'cage'))
    parser.add_argument('--timeout', type=float, default=300.0)
    args = parser.parse_args(argv)

    workdir = tempfile.mkdtemp(prefix='mesen-palette-')
    try:
        records = run_probe(args.mesen, args.dotnet_root, args.cage, workdir,
                            args.timeout)
    finally:
        shutil.rmtree(workdir, ignore_errors=True)

    base = None
    if os.path.exists(args.out):
        try:
            base = nes_emphasis.load_table(args.out)[:64]
        except ValueError:
            base = None
    rgb = nes_emphasis.table_from_samples(records, base)
    nes_emphasis.write_table(args.out, rgb, [
        "Mesen 2's NES RGB palette, 512 entries: index = emphasis << 6 | colour.",
        'Derived from the emulator itself, not from its source:',
        'derive-mesen-palette.py runs a first-party ROM that paints the backdrop',
        'with each (emphasis, colour) pair and records emu.getPixel(0, 0).',
        'mesen_capture.py inverts this table back to the 9-bit PPU index.',
    ])
    print('wrote %s (%d entries, %d distinct RGB)'
          % (args.out, len(rgb), len(set(rgb))))
    return 0


if __name__ == '__main__':
    sys.exit(main())
