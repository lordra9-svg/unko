#!/usr/bin/env bash
# Nestopia UE libretro headless capture: nestopia-capture.sh <rom> <frames> <outdir>
#
# Writes, in the same u16 index layout ares/Mesen write:
#   <outdir>/frame.raw.idxseq  all captured frames, u16 little-endian native
#                              NES indices (emphasis << 6 | colour), 256x240
#                              (mesen_compare.py's idx mode reads the low byte;
#                              use rerun_index/agreement for the full 9-bit value)
#   <outdir>/trace.txt         per-frame FNV-1a of the u16 bytes
#   <outdir>/info.txt          region, geometry, source
#   <outdir>/frames.raw        the raw RGB24 dump the index sequence came from
#
# Mechanism: the libretro core has no command-line front-end of its own, so
# this script builds the small C driver next to it (nestopia-capture.c) and
# runs it with dlopen.  The driver pins the core to no NTSC filter, no
# overscan mask, and the core's "raw" palette, so each pixel's RGB channels
# carry chroma/level/emphasis and decode exactly to the PPU's 9-bit index
# (see nestopia_capture.py).  No window, audio device, or network is used.
#
# NESTOPIA_CORE selects the core.  It defaults to the local 2.0.0 build at
# /var/home/Lordra/ai/refs/nestopia-libretro/libretro/nestopia_libretro.so
# (see README.md for the build recipe); export NESTOPIA_CORE=<path> to use a
# different one.  The capture is env-gated: set NESTOPIA_CAPTURE=1 to run, so
# the tool cannot fire by accident from a routine script.
set -eo pipefail

if [ $# -ne 3 ]; then
  echo "usage: nestopia-capture.sh <rom> <frames> <outdir>" >&2
  exit 2
fi
rom=$1
frames=$2
out=$3
case "$frames" in
  ''|*[!0-9]*) echo "nestopia: <frames> must be a positive integer" >&2; exit 2 ;;
esac
if [ "$frames" -le 0 ]; then
  echo "nestopia: <frames> must be positive" >&2
  exit 2
fi
if [ "$NESTOPIA_CAPTURE" != 1 ]; then
  echo "nestopia: set NESTOPIA_CAPTURE=1 to run the capture" >&2
  exit 2
fi

mkdir -p "$out"
out=$(cd "$out" && pwd)
rom=$(cd "$(dirname "$rom")" && pwd)/$(basename "$rom")

here=$(cd "$(dirname "$0")" && pwd)
core=${NESTOPIA_CORE:-/var/home/Lordra/ai/refs/nestopia-libretro/libretro/nestopia_libretro.so}
cc=$CC
if [ -z "$cc" ]; then cc=cc; fi
timeout_s=$NESTOPIA_TIMEOUT
if [ -z "$timeout_s" ]; then timeout_s=600; fi

test -f "$core" || {
  echo "nestopia: core not found: $core" >&2
  echo "nestopia: build it with the recipe in tools/snes-oracle/README.md," >&2
  echo "nestopia: or set NESTOPIA_CORE to an existing core" >&2
  exit 1
}
command -v "$cc" >/dev/null 2>&1 || { echo "nestopia: C compiler not found: $cc" >&2; exit 1; }

# Build line for the dlopen driver (kept here so there is one place to run it).
"$cc" -O2 -std=c11 -Wall -Wextra -o "$out/nestopia-capture" \
  "$here/nestopia-capture.c" -ldl

rm -f "$out/frames.raw" "$out/frame.raw.idxseq" "$out/trace.txt" "$out/info.txt"

timeout "$timeout_s" "$out/nestopia-capture" "$core" "$rom" "$frames" "$out"

python3 "$here/nestopia_capture.py" "$out" "$frames" --rom "$rom"
ls -l "$out/frame.raw.idxseq" "$out/trace.txt"
