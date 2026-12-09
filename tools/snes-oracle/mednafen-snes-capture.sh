#!/usr/bin/env bash
# Mednafen SNES headless capture: mednafen-snes-capture.sh <rom> <frames> <outdir>
#
# Writes, in the layout the SNES comparison tools understand:
#   <outdir>/frame.raw.rgbseq  all captured frames, 3 bytes per pixel, native
#                              256x224 (NTSC) or 256x239 (PAL)
#   <outdir>/trace.txt         per-frame FNV-1a of the RGB bytes
#   <outdir>/info.txt          region, recorded/native geometry, doubling test
#
# Mechanism is the same as mednafen-capture.sh (the NES path is left untouched
# so its arbitration stays byte-identical): Mednafen records what it renders
# with -qtrecord using the lossless PNG codec, ffmpeg extracts the raw rgb24
# stream, and mednafen_capture.py splits it into frames.  The emulator needs a
# display, so it runs under cage with the headless Wayland backend and is
# stopped with SIGTERM, which lets Mednafen finalise the QuickTime index.
#
# Module: -force_module snes (the accurate bsnes v0.059 fork).  snes_faust is
# the approximate module and is deliberately not used.
#
# Geometry: the SNES module records at its lcm size, which is exactly twice the
# displayed picture (512x448 NTSC, 512x478 PAL); qtrecord duplicates each pixel
# and each scanline.  The recording geometry is read back with ffprobe, not
# assumed, and mednafen_capture.py verifies the 2x2 duplication before writing
# the native picture.  Do not hardcode 256x224 here.
#
# Region: the SNES module takes PAL/NTSC from the cartridge header's country
# byte ($00:FFD9 for LoROM/HiROM), and no Mednafen flag is involved.  The
# country byte is read exactly as unko-snes reads it (LoROM/HiROM/ExLoROM/
# ExHiROM header scoring).  Set MEDNAFEN_SNES_REGION=PAL|NTSC to override the
# header detection (e.g. for a dump whose header is wrong); the override also
# decides what info.txt reports and the run length.
#
# Frame 0 of the recording is the first emulated frame, so trace.txt numbers
# frames from 0 and comparison is by absolute frame number.
set -euo pipefail

rom=${1:?usage: mednafen-snes-capture.sh <rom> <frames> <outdir>}
frames=${2:?}
out=${3:?}
case "$frames" in
  ''|*[!0-9]*) echo "mednafen: <frames> must be a positive integer" >&2; exit 2 ;;
esac
if [ "$frames" -le 0 ]; then
  echo "mednafen: <frames> must be positive" >&2
  exit 2
fi

mkdir -p "$out"
out=$(cd "$out" && pwd)
rom=$(cd "$(dirname "$rom")" && pwd)/$(basename "$rom")

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
mednafen=${MEDNAFEN:-mednafen}
cage=${CAGE:-cage}
ffmpeg=${FFMPEG:-ffmpeg}
ffprobe=${FFPROBE:-ffprobe}

command -v "$mednafen" >/dev/null 2>&1 || { echo "mednafen: not found: $mednafen" >&2; exit 1; }
command -v "$cage" >/dev/null 2>&1 || { echo "mednafen: cage not found: $cage" >&2; exit 1; }
command -v "$ffmpeg" >/dev/null 2>&1 || { echo "mednafen: ffmpeg not found: $ffmpeg" >&2; exit 1; }
command -v "$ffprobe" >/dev/null 2>&1 || { echo "mednafen: ffprobe not found: $ffprobe" >&2; exit 1; }

if [ -n "${MEDNAFEN_SNES_REGION:-}" ]; then
  case "$MEDNAFEN_SNES_REGION" in
    PAL|pal) region=PAL ;;
    NTSC|ntsc) region=NTSC ;;
    *) echo "mednafen: MEDNAFEN_SNES_REGION must be PAL or NTSC" >&2; exit 2 ;;
  esac
else
  region=$(python3 "$here/mednafen_capture.py" --snes-region "$rom")
fi
if [ "$region" = PAL ]; then fps=50; else fps=60; fi
# Real-time recording: run a little longer than the requested frames, then
# take the first N frames from the lossless stream.
run_s=$(python3 -c "print(max(3.0, $frames / $fps + 2.0))")

mov=$out/capture.mov
log=$out/mednafen.log
rm -f "$log" "$out/frame.raw.rgbseq" "$out/trace.txt" "$out/info.txt" "$mov" "$out/frames.raw"

env WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 WLR_RENDERER=pixman \
    LIBGL_ALWAYS_SOFTWARE=1 \
    setsid "$cage" -- "$mednafen" -force_module snes -sound 0 \
      -snes.xscale 1 -snes.yscale 1 \
      -qtrecord.w_double_threshold 0 -qtrecord.h_double_threshold 0 \
      -qtrecord "$mov" "$rom" >"$log" 2>&1 &
pid=$!

# cage + OpenGL startup is slower for the SNES module than for the NES one
# (Brain Lord needed >4 s before the first frame reached the file), so wait
# until qtrecord is demonstrably writing frames before starting the run timer.
# A stalled run still hits the start deadline and is reported below.
deadline=$((SECONDS + ${MEDNAFEN_START_TIMEOUT:-60}))
previous=0
growing=0
while [ "$SECONDS" -lt "$deadline" ]; do
  kill -0 "$pid" 2>/dev/null || break
  current=$(stat -c %s "$mov" 2>/dev/null || echo 0)
  if [ "$current" -gt "$previous" ]; then
    growing=$((growing + 1))
    previous=$current
    [ "$growing" -ge 5 ] && break
  else
    growing=0
  fi
  sleep 0.1
done

sleep "$run_s"
# Signal Mednafen itself first: it must flush the QuickTime moov atom while
# cage/Xwayland are still alive.  Killing the whole group first can tear down
# the X connection and leave a movie that ffmpeg cannot open.
mednafen_pid=$(pgrep -P "$pid" 2>/dev/null | head -1 || true)
if [ -n "$mednafen_pid" ]; then
  kill -TERM "$mednafen_pid" 2>/dev/null || true
  for _ in $(seq 1 100); do
    kill -0 "$mednafen_pid" 2>/dev/null || break
    sleep 0.1
  done
fi
kill -TERM -"$pid" 2>/dev/null || kill -TERM "$pid" 2>/dev/null || true
for _ in $(seq 1 100); do
  kill -0 "$pid" 2>/dev/null || break
  sleep 0.1
done
kill -KILL -"$pid" 2>/dev/null || true
wait "$pid" 2>/dev/null || true

test -s "$mov" || { echo "mednafen: no recording written (see $log)" >&2; exit 1; }
if ! "$ffprobe" -v error -select_streams v:0 -show_entries stream=width,height \
     -of csv=p=0 "$mov" >/dev/null 2>&1; then
  echo "mednafen: recording was not finalised (see $log)" >&2
  exit 1
fi

"$ffmpeg" -v error -i "$mov" -fps_mode passthrough -f rawvideo -pix_fmt rgb24 \
  "$out/frames.raw"
# Read the recording's own geometry; the SNES module records 2x the displayed
# picture (512x448 NTSC, 512x478 PAL).  mednafen_capture.py halves it and
# verifies that the doubling is exact.
geometry=$("$ffprobe" -v error -select_streams v:0 -show_entries stream=width,height \
  -of csv=p=0 "$mov" | head -1)
geometry=${geometry/,/x}
python3 "$here/mednafen_capture.py" "$out" "$frames" --system snes \
  --region "$region" --geometry "$geometry"
ls -l "$out/frame.raw.rgbseq" "$out/trace.txt"
