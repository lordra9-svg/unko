#!/usr/bin/env python3
"""Run the AccuracySNES conformance cart against our core and report its results.

The cart self-scores on hardware: it runs 347 tests and publishes a block at
$7EF000 which a host only has to read. It returns from its opening menu at once
only when the controller holds PAD_CONTRACT ($9050 = B + Start + X + R), so the
harness holds that mask for the whole run. Without it the cart sits in its menu
and never publishes, which is easy to mistake for a hang.

Usage: python3 tools/snes-oracle/accuracysnes.py [--rom PATH] [--frames N]
Exit: 0 when every test passes, 1 when any fails, 2 when the block is missing.
"""

import argparse
import os
import struct
import subprocess
import sys
import tempfile

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
INFO = os.path.join(ROOT, "target/release/examples/snes-info")
IPL = os.environ.get("UNKO_SNES_IPL", "/var/home/Lordra/ai/refs/ares/ares/System/Super Famicom/ipl.rom")
DEFAULT_ROM = "/var/home/Lordra/ai/refs/RustySNES/tests/roms/AccuracySNES/build/accuracysnes.sfc"
CATALOG = "/var/home/Lordra/ai/refs/RustySNES/tests/roms/AccuracySNES/SOURCE_CATALOG.tsv"
CONTRACT = "9050"   # B + Start + X + R on controller 1
CONTRACT2 = "60A0"  # Y + Select + A + L on controller 2 (F1.03 needs a distinct second pad)
BASE = 0xF000


def load_catalog():
    cat = {}
    try:
        with open(CATALOG) as f:
            for line in f:
                if line.startswith("#") or not line.strip():
                    continue
                p = line.rstrip("\n").split("\t")
                if len(p) >= 7:
                    cat[int(p[0])] = (p[1], p[3], p[4], p[6])
    except FileNotFoundError:
        pass
    return cat


def run(rom, frames):
    if not os.path.exists(INFO):
        sys.exit(f"{INFO} missing: build it with "
                 "cargo build --release -p unko-snes --example snes-info")
    with tempfile.TemporaryDirectory() as tmp:
        out = os.path.join(tmp, "wram.bin")
        env = dict(os.environ)
        env.update({"FRAMES": str(frames), "JOYPAD0": CONTRACT, "JOYPAD1": CONTRACT2, "WRAM_OUT": out})
        env.setdefault("TMPDIR", "/var/tmp")
        subprocess.run([INFO, rom, IPL], env=env,
                       stdout=subprocess.DEVNULL, stderr=subprocess.STDOUT, check=True)
        with open(out, "rb") as f:
            return f.read()


def report(wram, catalog):
    blk = wram[BASE:BASE + 0x40]
    if blk[:4] != b"ACSN":
        print("no ACSN results block: the cart did not reach its battery")
        return 2
    _ver, count = struct.unpack_from("<HH", wram, BASE + 4)
    done = wram[BASE + 8]
    passed, failed, skipped, golden = struct.unpack_from("<HHHH", wram, BASE + 0x0A)
    print(f"tests={count} done={done:#04x} pass={passed} fail={failed} "
          f"skip={skipped} golden={golden}")
    fails = []
    for i in range(count):
        b = wram[BASE + 0x20 + i]
        if b in (0x00, 0xFF) or (b & 1):
            continue
        tid, name, tier, _kind = catalog.get(i, (f"#{i}", "?", "?", "?"))
        fails.append((tid, b >> 1, tier, name))
    if not fails:
        print("all tests pass")
        return 0
    print(f"\nFAILING: {len(fails)}")
    for tid, code, tier, name in fails:
        print(f"  {tid:7s} code={code:<3d} {tier:13s} {name[:56]}")
    return 1


def main():
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--rom", default=os.environ.get("ACCURACYSNES_ROM", DEFAULT_ROM))
    ap.add_argument("--frames", type=int, default=3000)
    args = ap.parse_args()
    return report(run(args.rom, args.frames), load_catalog())


if __name__ == "__main__":
    sys.exit(main())
