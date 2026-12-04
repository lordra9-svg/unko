#!/usr/bin/env python3
"""Derive tools/snes-oracle/fceux-palette.txt by running FCEUX, not by
reading its source.

FCEUX exposes no Lua call that returns its RGB palette, so this helper builds a
first-party 16 KiB NROM that paints the backdrop ($3F00) with each of the 64 NES
colours in turn, runs it under FCEUX with a probe script, and records the
framebuffer pixel at (0, 0) for every palette byte.  The resulting table is what
fceux_capture.py inverts to recover palette indices.

The ROM is the shared first-party fixture in nes_palette_fixture.py.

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

from nes_palette_fixture import palette_rom

DEFAULT_FCEUX = '/home/linuxbrew/.linuxbrew/bin/fceux'

PROBE = r"""
local OUT = "@OUT@"
local HEADER = 12
local log = io.open(OUT .. "/probe.log", "w")
local count = 0

local function emit()
  local shot = gui.gdscreenshot()
  local o = HEADER + 1            -- pixel (0, 0), 32-bit little-endian RGBx
  local r, g, b = string.byte(shot, o, o + 2)
  local value = memory.readbyte(0x10)   -- the fixture keeps the colour in $10
  count = count + 1
  log:write(string.format("P %d %02X %02X%02X%02X\n", count, value, r, g, b))
  if count >= 90 then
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
        handle.write(palette_rom())
    with open(probe, 'w', encoding='ascii') as handle:
        handle.write(PROBE.replace('@OUT@', workdir))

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

    records = []
    with open(os.path.join(workdir, 'probe.log'), encoding='ascii') as handle:
        for line in handle:
            match = re.match(r'P [0-9]+ ([0-9A-F]{2}) ([0-9A-F]{6})$', line.strip())
            if not match:
                continue
            records.append((int(match.group(1), 16), int(match.group(2), 16)))

    # The fixture writes $3F00 during vblank; FCEUX's end-of-frame callback
    # then reads the new byte while the framebuffer still holds the previous
    # frame, so the pixel for value N appears one record later.  Try both
    # alignments and keep the one that is complete and self-consistent rather
    # than hard-coding the observed offset.
    for shift in (1, 0):
        table, conflict = {}, None
        for i in range(len(records) - shift):
            value = records[i][0]
            rgb = records[i + shift][1]
            if value in table and table[value] != rgb:
                conflict = value
                break
            table[value] = rgb
        if conflict is None and len(table) == 64:
            return table
    raise RuntimeError('no frame alignment yielded a complete palette '
                       '(%d records)' % len(records))


def main(argv=None):
    here = os.path.dirname(os.path.abspath(__file__))
    parser = argparse.ArgumentParser(description=__doc__,
                                     formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('--out', default=os.path.join(here, 'fceux-palette.txt'))
    parser.add_argument('--fceux', default=os.environ.get('FCEUX', DEFAULT_FCEUX))
    parser.add_argument('--cage', default=os.environ.get('CAGE', 'cage'))
    parser.add_argument('--timeout', type=float, default=120.0)
    args = parser.parse_args(argv)

    workdir = tempfile.mkdtemp(prefix='fceux-palette-')
    try:
        table = run_probe(args.fceux, args.cage, workdir, args.timeout)
    finally:
        shutil.rmtree(workdir, ignore_errors=True)

    with open(args.out, 'w', encoding='ascii') as handle:
        handle.write('# FCEUX NES RGB palette, derived from the emulator itself by\n')
        handle.write('# derive-fceux-palette.py (a first-party ROM paints the backdrop\n')
        handle.write('# with each colour).  Columns: value R G B, hex.\n')
        for value in range(64):
            rgb = table[value]
            handle.write('%02X %02X %02X %02X\n'
                         % (value, (rgb >> 16) & 0xFF, (rgb >> 8) & 0xFF, rgb & 0xFF))
    print('wrote %s (%d colours)' % (args.out, len(table)))
    return 0


if __name__ == '__main__':
    sys.exit(main())
