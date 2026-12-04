#!/usr/bin/env bash
# FCEUX headless capture: fceux-capture.sh <rom> <frames> <outdir>
#
# Writes, in the same layout as tools/snes-oracle/ares-capture.sh:
#   <outdir>/frame.raw.idxseq  all captured frames, u16 LE NES palette indices,
#                              256x240 each
#   <outdir>/frame.raw.idx     the last captured frame
#   <outdir>/trace.txt         per-frame FNV-1a of the u16 index bytes
#   <outdir>/info.txt          region, absolute frame range, unmatched count
#
# Mechanism: fceux-capture.lua reads FCEUX's raw framebuffer through
# gui.gdscreenshot(), which is a 12-byte header followed by 256x240 32-bit
# RGBx pixels (the PNG screenshot path clips the top and bottom 8 rows; this
# one does not).  The script writes frames.raw plus a per-frame log and closes
# both when the requested count is reached.  This wrapper runs FCEUX under
# cage with a headless Wayland backend and an X11 (XWayland) Qt platform,
# waits for done.txt, kills the process group, and fceux_capture.py inverts
# the RGB frames to the palette indices the other oracles emit.
#
# FCEUX 2.8 shows a first-run "Choose FCEUX storage location" dialog that
# blocks everything until it is dismissed; --config-dir points it at the
# output directory, which skips the dialog.
#
# Region: the iNES/NES 2.0 timing bits decide --pal 0|1, the same rule
# rerun_index.py uses.  FCEUX_REGION=PAL|NTSC overrides it.
set -euo pipefail

rom=${1:?usage: fceux-capture.sh <rom> <frames> <outdir>}
frames=${2:?}
out=${3:?}
case "$frames" in
  ''|*[!0-9]*) echo "fceux: <frames> must be a positive integer" >&2; exit 2 ;;
esac
if [ "$frames" -le 0 ]; then
  echo "fceux: <frames> must be positive" >&2
  exit 2
fi
# Resolve to an absolute path: FCEUX may change its working directory, and the
# Lua script opens its output by path.
mkdir -p "$out"
out=$(cd "$out" && pwd)
rom=$(cd "$(dirname "$rom")" && pwd)/$(basename "$rom")

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
fceux=${FCEUX:-/home/linuxbrew/.linuxbrew/bin/fceux}
cage=${CAGE:-cage}
timeout_s=${FCEUX_TIMEOUT:-600}

test -x "$fceux" || { echo "fceux: binary not executable: $fceux" >&2; exit 1; }
command -v "$cage" >/dev/null 2>&1 || { echo "fceux: cage not found: $cage" >&2; exit 1; }

region=${FCEUX_REGION:-$(python3 "$here/fceux_capture.py" --region "$rom")}
if [ "$region" = PAL ]; then pal=1; else pal=0; fi

run=$out/capture.lua
sed -e "s/@FRAMES@/$frames/" -e "s#@OUTDIR@#$out#" "$here/fceux-capture.lua" > "$run"

log=$out/fceux.log
rm -f "$log" "$out/fceux.err" "$out/trace.txt" "$out/info.txt" \
      "$out/frame.raw.idxseq" "$out/frame.raw.idx" "$out/done.txt" \
      "$out/frames.raw" "$out/frames.txt"
mkdir -p "$out/config"

env WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 WLR_RENDERER=pixman \
    LIBGL_ALWAYS_SOFTWARE=1 QT_QPA_PLATFORM=xcb \
    setsid "$cage" -- "$fceux" --no-config 1 --config-dir "$out/config" \
      --sound 0 --pal "$pal" --loadlua "$run" "$rom" \
      >"$log" 2>"$out/fceux.err" &
pid=$!

deadline=$((SECONDS + timeout_s))
ended=0
while :; do
  if [ -f "$out/done.txt" ]; then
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
  echo "fceux: done marker not seen within ${timeout_s}s; parsing what was written" >&2
fi

python3 "$here/fceux_capture.py" "$out" "$frames" --rom "$rom"
ls -l "$out/frame.raw.idxseq" "$out/trace.txt"
