#!/usr/bin/env python3
"""Derive tools/snes-oracle/mesen-palette.lua by running Mesen, not by
reading its source.

Mesen exposes no Lua call that returns its RGB palette, so this helper builds a
first-party 16 KiB NROM that paints the backdrop ($3F00) with each of the 64 NES
colours in turn, runs it under Mesen with a probe script, and records
emu.getPixel(0, 0) for every palette byte.  The resulting table is what
mesen-capture.lua inverts to recover palette indices.

Usage: derive-mesen-palette.py [--out PATH] [--mesen PATH] [--timeout SECONDS]
"""

import argparse
import os
import re
import shutil
import signal
import struct
import subprocess
import sys
import tempfile
import time

DEFAULT_MESEN = '/var/home/Lordra/ai/refs/mesence/bin/linux-x64/Release/linux-x64/publish/Mesen'
DEFAULT_DOTNET_ROOT = '/home/linuxbrew/.linuxbrew/Cellar/dotnet@10/10.0.404/libexec'

HEADER = """-- Mesen 2's NES RGB palette: entry i is the screen colour for NES colour
-- byte 0x00..0x3F. Derived from the emulator itself, not from its source:
-- derive-mesen-palette.py builds a first-party ROM that paints the backdrop
-- with each colour in turn and records emu.getPixel(0, 0). Regenerate with
--
--   tools/snes-oracle/derive-mesen-palette.py
--
-- mesen-capture.lua inverts these RGB values back to palette bytes, so the
-- capture is independent of Mesen's internal palette table.
PAL = {
"""

PROBE = r'''
local n = 0
local function onEnd()
  n = n + 1
  local value = emu.read(0, emu.memType.nesPaletteRam)
  local rgb = emu.getPixel(0, 0) & 0xFFFFFF
  print(string.format("P %d %d %06X", n, value, rgb))
  if n >= 90 then
    print("PAL-END	" .. n)
    emu.stop()
  end
end
emu.addEventCallback(onEnd, emu.eventType.endFrame)
emu.resume()
'''


def palette_rom():
    """A 16 KiB NROM that cycles the backdrop colour 0..63 once per frame."""
    code = bytes([
        0x78,                    # SEI
        0xD8,                    # CLD
        0xA2, 0xFF,              # LDX #$FF
        0x9A,                    # TXS
        0xA9, 0x00,              # LDA #$00
        0x8D, 0x00, 0x20,        # STA $2000
        0xA9, 0x0A,              # LDA #$0A
        0x8D, 0x01, 0x20,        # STA $2001  (background on; tile 0 is transparent)
        0xA9, 0x00,              # LDA #$00
        0x85, 0x10,              # STA $10
        0x2C, 0x02, 0x20,        # wait1: BIT $2002
        0x10, 0xFB,              # BPL wait1
        0xAD, 0x02, 0x20,        # LDA $2002
        0xE6, 0x10,              # INC $10
        0xA5, 0x10,              # LDA $10
        0x29, 0x3F,              # AND #$3F
        0x85, 0x10,              # STA $10
        0xA9, 0x3F,              # LDA #$3F
        0x8D, 0x06, 0x20,        # STA $2006
        0xA9, 0x00,              # LDA #$00
        0x8D, 0x06, 0x20,        # STA $2006
        0xA5, 0x10,              # LDA $10
        0x8D, 0x07, 0x20,        # STA $2007
        0xA9, 0x00,              # LDA #$00
        0x8D, 0x06, 0x20,        # STA $2006
        0x8D, 0x06, 0x20,        # STA $2006
        0x8D, 0x05, 0x20,        # STA $2005
        0x8D, 0x05, 0x20,        # STA $2005
        0x2C, 0x02, 0x20,        # wait2: BIT $2002
        0x30, 0xFB,              # BMI wait2
        0x4C, 0x13, 0xC0,        # JMP $C013
    ])
    prg = bytearray(0x4000)
    prg[:len(code)] = code
    prg[0x3FFA:0x3FFC] = struct.pack('<H', 0xC000)  # NMI
    prg[0x3FFC:0x3FFE] = struct.pack('<H', 0xC000)  # RESET
    prg[0x3FFE:0x4000] = struct.pack('<H', 0xC000)  # IRQ
    header = b'NES\x1a' + bytes([1, 1, 0, 0]) + bytes(8)
    return header + bytes(prg) + bytes(0x2000)


def run_probe(mesen, dotnet_root, cage, workdir, timeout):
    rom = os.path.join(workdir, 'palette.nes')
    probe = os.path.join(workdir, 'probe.lua')
    log = os.path.join(workdir, 'probe.log')
    err = os.path.join(workdir, 'probe.err')
    with open(rom, 'wb') as handle:
        handle.write(palette_rom())
    with open(probe, 'w', encoding='ascii') as handle:
        handle.write(PROBE)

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

    table = {}
    with open(log, encoding='latin1') as handle:
        for line in handle:
            match = re.match(r'P (\d+) (\d+) ([0-9A-Fa-f]{6})$', line.strip())
            if not match:
                continue
            value = int(match.group(2))
            rgb = int(match.group(3), 16)
            if value in table and table[value] != rgb:
                raise RuntimeError('colour %d mapped to both %06X and %06X'
                                   % (value, table[value], rgb))
            table[value] = rgb
    missing = [value for value in range(64) if value not in table]
    if missing:
        raise RuntimeError('probe missed colours: %s' % missing)
    return table


def palette_text(table):
    lines = []
    for start in range(0, 64, 8):
        values = ['0x%06X' % table[i] for i in range(start, start + 8)]
        lines.append('  ' + ', '.join(values) + (',' if start + 8 < 64 else ''))
    return HEADER + '\n'.join(lines) + '\n}\n'


def main(argv=None):
    here = os.path.dirname(os.path.abspath(__file__))
    parser = argparse.ArgumentParser(description=__doc__,
                                     formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('--out', default=os.path.join(here, 'mesen-palette.lua'))
    parser.add_argument('--mesen', default=os.environ.get('MESEN', DEFAULT_MESEN))
    parser.add_argument('--dotnet-root',
                        default=os.environ.get('MESEN_DOTNET_ROOT', DEFAULT_DOTNET_ROOT))
    parser.add_argument('--cage', default=os.environ.get('CAGE', 'cage'))
    parser.add_argument('--timeout', type=float, default=120.0)
    args = parser.parse_args(argv)

    workdir = tempfile.mkdtemp(prefix='mesen-palette-')
    try:
        table = run_probe(args.mesen, args.dotnet_root, args.cage, workdir, args.timeout)
    finally:
        shutil.rmtree(workdir, ignore_errors=True)

    text = palette_text(table)
    with open(args.out, 'w', encoding='ascii') as handle:
        handle.write(text)
    print('wrote %s (%d colours)' % (args.out, len(table)))
    return 0


if __name__ == '__main__':
    sys.exit(main())
