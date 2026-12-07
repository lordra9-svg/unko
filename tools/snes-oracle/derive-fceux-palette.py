#!/usr/bin/env python3
"""Derive tools/snes-oracle/fceux-palette.txt by running FCEUX, not by reading
its source.

FCEUX exposes no Lua call that returns its RGB palette, so this helper runs the
first-party fixture in nes_palette_fixture.py under FCEUX with a probe script.
The fixture paints the backdrop ($3F00) with all 512 (emphasis, colour) pairs -
one per frame - and the probe records the framebuffer pixel at (0, 0) plus the
two counters the fixture keeps in $10 (emphasis) and $11 (colour).  The
resulting 512-row table is what fceux_capture.py inverts to recover 9-bit NES
indices (emphasis << 6 | colour).

Usage: derive-fceux-palette.py [--out PATH] [--fceux PATH] [--timeout SECONDS]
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

DEFAULT_FCEUX = '/home/linuxbrew/.linuxbrew/bin/fceux'

FRAMES = 600
HEADER = 12

PROBE = r"""
local OUT = "@OUT@"
local log = io.open(OUT .. "/probe.log", "w")
local count = 0

local function emit()
  local shot = gui.gdscreenshot()
  local o = @HEADER@ + 1            -- pixel (0, 0), 32-bit little-endian RGBx
  local r, g, b = string.byte(shot, o, o + 2)
  local emphasis = memory.readbyte(0x10)
  local colour = memory.readbyte(0x11)
  count = count + 1
  log:write(string.format("P %d %d %d %02X%02X%02X\n", count, emphasis, colour, r, g, b))
  if count >= @FRAMES@ then
    log:close()
    local done = io.open(OUT .. "/done.txt", "w")
    done:write("done\n")
    done:close()
  end
end

emu.registerafter(emit)
"""


def run_probe(fceux, cage, workdir, timeout):
    rom = os.path.join(workdir, 'palette.nes')
    probe = os.path.join(workdir, 'probe.lua')
    with open(rom, 'wb') as handle:
        handle.write(emphasis_rom())
    with open(probe, 'w', encoding='ascii') as handle:
        handle.write(PROBE.replace('@OUT@', workdir)
                     .replace('@HEADER@', str(HEADER))
                     .replace('@FRAMES@', str(FRAMES)))

    env = os.environ.copy()
    env.update({
        'WLR_BACKENDS': 'headless',
        'WLR_LIBINPUT_NO_DEVICES': '1',
        'WLR_RENDERER': 'pixman',
        'LIBGL_ALWAYS_SOFTWARE': '1',
        'QT_QPA_PLATFORM': 'xcb',
    })
    log = os.path.join(workdir, 'fceux.log')
    with open(log, 'wb') as out:
        proc = subprocess.Popen(
            [cage, '--', fceux, '--no-config', '1',
             '--config-dir', os.path.join(workdir, 'config'),
             '--sound', '0', '--pal', '0',
             '--loadlua', probe, rom],
            env=env, stdout=out, stderr=subprocess.STDOUT, preexec_fn=os.setsid)

    done = os.path.join(workdir, 'done.txt')
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if os.path.exists(done):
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
    if not os.path.exists(done):
        raise RuntimeError('palette probe did not finish (see %s)' % log)

    samples = []
    with open(os.path.join(workdir, 'probe.log'), encoding='ascii') as handle:
        for line in handle:
            match = re.match(r'P [0-9]+ (\d) (\d+) ([0-9A-F]{6})$', line.strip())
            if not match:
                continue
            samples.append((int(match.group(1)), int(match.group(2)),
                            int(match.group(3), 16)))
    return samples


def main(argv=None):
    here = os.path.dirname(os.path.abspath(__file__))
    parser = argparse.ArgumentParser(description=__doc__,
                                     formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('--out', default=os.path.join(here, 'fceux-palette.txt'))
    parser.add_argument('--fceux', default=os.environ.get('FCEUX', DEFAULT_FCEUX))
    parser.add_argument('--cage', default=os.environ.get('CAGE', 'cage'))
    parser.add_argument('--timeout', type=float, default=300.0)
    args = parser.parse_args(argv)

    workdir = tempfile.mkdtemp(prefix='fceux-palette-')
    try:
        samples = run_probe(args.fceux, args.cage, workdir, args.timeout)
    finally:
        shutil.rmtree(workdir, ignore_errors=True)

    base = None
    if os.path.exists(args.out):
        try:
            base = nes_emphasis.load_table(args.out)[:64]
        except ValueError:
            base = None
    rgb = nes_emphasis.table_from_samples(samples, base)
    nes_emphasis.write_table(args.out, rgb, [
        'FCEUX NES RGB palette, 512 entries: index = emphasis << 6 | colour.',
        'Derived from the emulator itself by derive-fceux-palette.py (a',
        'first-party ROM paints the backdrop with each pair).',
        'fceux_capture.py inverts this table back to the 9-bit PPU index.',
    ])
    print('wrote %s (%d entries, %d distinct RGB)'
          % (args.out, len(rgb), len(set(rgb))))
    return 0


if __name__ == '__main__':
    sys.exit(main())
