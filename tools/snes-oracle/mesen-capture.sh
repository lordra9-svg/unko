#!/usr/bin/env bash
# Mesen headless capture: mesen-capture.sh <rom> <frames> <outdir>
#
# Writes <outdir>/frame.raw.idxseq  all captured frames, u16 LE NES palette
#                                   indices, 256x240 each (same layout as
#                                   tools/snes-oracle/ares-capture.sh)
#        <outdir>/frame.raw.idx     the last captured frame
#        <outdir>/trace.txt         per-frame FNV-1a of the u16 index bytes
#        <outdir>/info.txt          region, absolute frame range, emphasised
#                                   frame count, unmatched/ambiguous pixel counts
#
# Mechanism: Mesen's Lua sandbox has no I/O, so mesen-capture.lua prints each
# frame to stdout.  This script runs Mesen under cage with a headless Wayland
# backend, waits for the end marker, kills the process group, and
# mesen_capture.py turns the stdout log into the binary dumps, inverting the
# emphasis-aware palette table (mesen-palette.txt) to the PPU's 9-bit index.
#
# Mesen's Lua host attaches a few frames after boot, so the capture starts at
# an absolute frame > 0 (recorded in trace.txt).  Compare against another
# engine with mesen_compare.py, which aligns on that absolute frame number.
set -euo pipefail

rom=${1:?usage: mesen-capture.sh <rom> <frames> <outdir>}
frames=${2:?}
out=${3:?}
case "$frames" in
  ''|*[!0-9]*) echo "mesen: <frames> must be a positive integer" >&2; exit 2 ;;
esac
if [ "$frames" -le 0 ]; then
  echo "mesen: <frames> must be positive" >&2
  exit 2
fi
mkdir -p "$out"

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
mesen=${MESEN:-/var/home/Lordra/ai/refs/mesence/bin/linux-x64/Release/linux-x64/publish/Mesen}
dotnet_root=${MESEN_DOTNET_ROOT:-/home/linuxbrew/.linuxbrew/Cellar/dotnet@10/10.0.404/libexec}
cage=${CAGE:-cage}
timeout_s=${MESEN_TIMEOUT:-600}

test -x "$mesen" || { echo "mesen: binary not executable: $mesen" >&2; exit 1; }
test -d "$dotnet_root" || { echo "mesen: DOTNET_ROOT not found: $dotnet_root" >&2; exit 1; }
command -v "$cage" >/dev/null 2>&1 || { echo "mesen: cage not found: $cage" >&2; exit 1; }

run=$out/capture.lua
sed "s/@FRAMES@/$frames/" "$here/mesen-capture.lua" > "$run"

log=$out/raw.log
rm -f "$log" "$out/mesen.err" "$out/trace.txt" "$out/info.txt" \
      "$out/frame.raw.idxseq" "$out/frame.raw.idx"

env DOTNET_ROOT="$dotnet_root" \
    WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 WLR_RENDERER=pixman \
    LIBGL_ALWAYS_SOFTWARE=1 \
    setsid "$cage" -- "$mesen" --lua "$run" "$rom" >"$log" 2>"$out/mesen.err" &
pid=$!

deadline=$((SECONDS + timeout_s))
ended=0
while :; do
  # grep -q exits before tail has finished writing; with pipefail that turns a
  # hit into a failed pipeline, so collect the line instead (SC2337).
  recent=$(tail -c 512 "$log" 2>/dev/null | grep 'MESENCAP-END' || true)
  if [ -n "$recent" ]; then
    ended=1
    break
  fi
  if ! kill -0 "$pid" 2>/dev/null; then
    break
  fi
  if [ "$SECONDS" -ge "$deadline" ]; then
    break
  fi
  sleep 0.05
done

kill -TERM -"$pid" 2>/dev/null || kill -TERM "$pid" 2>/dev/null || true
for _ in $(seq 1 50); do
  kill -0 "$pid" 2>/dev/null || break
  sleep 0.1
done
kill -KILL -"$pid" 2>/dev/null || true
wait "$pid" 2>/dev/null || true

if [ "$ended" = 0 ]; then
  echo "mesen: end marker not seen within ${timeout_s}s; parsing what was written" >&2
fi

python3 "$here/mesen_capture.py" "$log" "$frames" "$out"
ls -l "$out/frame.raw.idxseq" "$out/trace.txt"
