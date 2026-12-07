#!/usr/bin/env python3
"""Build and read out the scheduler-conformance suite.

Subtest 1 (poll tick) is measured; subtest 2 (flag window) reuses the tight
probe; subtests 3-6 are scaffolded and reported as pending.

The ares path is the one exercised here: build the ROM, run the patched ares
headless capture with the PPU event/read logs and the CPU write log, then
reconstruct the WRAM signature from the write log.  FCEUX/Nestopia/Mesen need a
WRAM dump; this runner prints them as not run rather than guessing.

Usage:
    python3 tools/snes-oracle/run-scheduler-conformance.py --out /tmp/conf
    python3 tools/snes-oracle/run-scheduler-conformance.py --engine ares --out /tmp/conf
"""

from __future__ import annotations

import argparse
import importlib.util
import os
import shutil
import subprocess
import sys
from pathlib import Path

_HERE = Path(__file__).resolve().parent
_GEN_SPEC = importlib.util.spec_from_file_location(
    'gen_scheduler_conformance_rom', _HERE / 'gen-scheduler-conformance-rom.py')
gen = importlib.util.module_from_spec(_GEN_SPEC)
_GEN_SPEC.loader.exec_module(gen)

_ANA_SPEC = importlib.util.spec_from_file_location(
    'analyse_scheduler_conformance', _HERE / 'analyse-scheduler-conformance.py')
ana = importlib.util.module_from_spec(_ANA_SPEC)
_ANA_SPEC.loader.exec_module(ana)

ARES_CAPTURE = _HERE / 'ares-capture.sh'


def build_roms(out: Path) -> dict:
    out.mkdir(parents=True, exist_ok=True)
    roms = {}
    for sub in gen.SUBTESTS:
        if sub.status == 'measured':
            path = out / f'conformance-{sub.id}.nes'
            path.write_bytes(gen.build(sub.id))
            roms[sub.id] = path
    return roms


def run_ares(rom: Path, out: Path, frames: int) -> Path:
    cap = out / 'ares'
    cap.mkdir(parents=True, exist_ok=True)
    env = dict(os.environ)
    env.update({
        'ARES_SYSTEM': 'Famicom',
        'ARES_PPU_EVENT_LOG': str(cap / 'events.txt'),
        'ARES_PPU_READ_LOG': str(cap / 'reads.txt'),
        'ARES_WRITE_LOG': str(cap / 'writes.txt'),
        'TMPDIR': env.get('TMPDIR', '/var/tmp'),
    })
    cmd = ['nice', '-n', '19', str(ARES_CAPTURE), str(rom), str(frames),
           str(cap / 'video')]
    subprocess.run(cmd, env=env, check=True)
    return cap / 'writes.txt'


def poll_address(rom: Path) -> int:
    # The generator's fixed layout: find the shared LDA $2002 / STA seen loop.
    prg = rom.read_bytes()[16:16 + 0x4000]
    pat = bytes([0xAD, 0x02, 0x20, 0x85, gen.ZP_SEEN, 0x88])
    i = prg.find(pat)
    if i < 0:
        raise SystemExit('shared poll loop not found')
    return 0xC000 + i


def print_engine_rows(results: dict) -> None:
    print('\nengine     subtest 1 signature                       resolution')
    print('---------  ---------------------------------------  --------------------')
    for engine, data in results.items():
        if data is None:
            print(f'{engine:<9}  not run                                   -')
            continue
        s = data['summary']
        print(f"{engine:<9}  fired {s['fired']:2d}/64, suppressed {s['suppressed']:2d}, "
              f"in-loop {s['inside_loop']:2d}/64, it {min(s['iterations']) if s['iterations'] else '-'}"
              f"..{max(s['iterations']) if s['iterations'] else '-'}   "
              f"3 dots/cycle")


def main(argv=None) -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument('--out', default='/tmp/opencode/scheduler-conformance')
    ap.add_argument('--engine', choices=('ares', 'all'), default='ares')
    ap.add_argument('--frames', type=int, default=170)
    args = ap.parse_args(argv)

    out = Path(args.out)
    roms = build_roms(out)
    results = {}

    if args.engine in ('ares', 'all') and 1 in roms:
        try:
            writes = run_ares(roms[1], out, args.frames)
            poll = poll_address(roms[1])
            entries = ana.decode(ana.load_ares_writes(writes), poll)
            results['ares'] = {'summary': ana.summarise(entries),
                               'entries': entries, 'poll': poll}
            print(ana.format_table(entries))
        except Exception as exc:                     # noqa: BLE001
            print(f'ares: blocked ({exc})', file=sys.stderr)
            results['ares'] = None

    for engine in ('mesen', 'fceux', 'nestopia', 'mednafen'):
        results[engine] = None

    print_engine_rows(results)
    print('\nsubtest 2 (flag window): reuse gen-vblank-probe-tight-rom.py and '
          'analyse-vblank-probe-tight.py; not rerun here.')
    for sub in gen.SUBTESTS:
        if sub.status == 'pending':
            print(f'subtest {sub.id} ({sub.name}): pending')
    return 0


if __name__ == '__main__':
    raise SystemExit(main())
