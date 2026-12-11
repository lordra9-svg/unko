#!/usr/bin/env bash
# Mednafen headless capture: mednafen-capture.sh <rom> <frames> <outdir>
#
# Writes, in the layout mesen_compare.py understands:
#   <outdir>/frame.raw.rgbseq  all captured frames, 3 bytes per pixel,
#                              256x224 (NTSC) or 256x240 (PAL); the height is
#                              read from the recording, not assumed
#   <outdir>/trace.txt         per-frame FNV-1a of the RGB bytes
#   <outdir>/info.txt          region, frame range, source
#
# Mechanism: Mednafen records what it renders with -qtrecord.  With
# -qtrecord.vcodec png the QuickTime file holds lossless PNG frames, which
# ffmpeg extracts to a raw rgb24 stream.  No scripting, no window input: the
# emulator runs under cage with a headless Wayland backend (its SDL video
# driver needs a display) and is stopped with SIGTERM, which lets Mednafen
# finalise the QuickTime index.
#
# Mednafen may render the NES picture without overscan (NTSC 256x224, i.e.
# screen rows 8..231) or at the full 256x240; the converter reads the height
# from the recording and writes screen_top (8 for 224, 0 for 240) so
# mednafen_compare.py aligns it with the other oracles.
#
# Recording frame 0 is the first emulated frame, so frame numbers are the
# emulator's own (the comparator aligns them against ares/unko by shift).
#
# Region: Mednafen 1.32.1's NES module ignores the NES 2.0 timing byte, so a
# PAL dump runs at NTSC speed unless -nes.pal 1 is passed.  The region is read
# from the ROM header exactly as fceux_capture.py --region does (no duplicated
# header logic) and, when it is PAL, -nes.pal 1 is added to the command line.
# NTSC passes nothing.  Set MEDNAFEN_NES_PAL=0|1 to override the header
# detection (e.g. for a dump whose header is wrong); the override also decides
# what info.txt reports.  The capture height (224 NTSC / 240 PAL) is still read
# back from the recording, not assumed.
set -euo pipefail

rom=${1:?usage: mednafen-capture.sh <rom> <frames> <outdir>}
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
# This script has no deadline loop (unlike the mesen and fceux captures): it
# sleeps for run_s and then terminates mednafen, so MEDNAFEN_TIMEOUT would be a
# knob that does nothing. Removed rather than left as a lie.

command -v "$mednafen" >/dev/null 2>&1 || { echo "mednafen: not found: $mednafen" >&2; exit 1; }
command -v "$cage" >/dev/null 2>&1 || { echo "mednafen: cage not found: $cage" >&2; exit 1; }
command -v "$ffmpeg" >/dev/null 2>&1 || { echo "mednafen: ffmpeg not found: $ffmpeg" >&2; exit 1; }

if [ -n "${MEDNAFEN_NES_PAL:-}" ]; then
  case "$MEDNAFEN_NES_PAL" in
    0) region=NTSC ;;
    1) region=PAL ;;
    *) echo "mednafen: MEDNAFEN_NES_PAL must be 0 or 1" >&2; exit 2 ;;
  esac
else
  # Header-based detection, the same rule fceux_capture.py --region uses.
  region=${MEDNAFEN_REGION:-$(python3 "$here/fceux_capture.py" --region "$rom")}
fi
pal_args=()
if [ "$region" = PAL ]; then fps=50; pal_args=(-nes.pal 1); else fps=60; fi
# Real-time recording: run a little longer than the requested frames, then
# take the first N frames from the lossless stream.
run_s=$(python3 -c "print(max(3.0, $frames / $fps + 2.0))")

mov=$out/capture.mov
log=$out/mednafen.log
rm -f "$log" "$out/frame.raw.rgbseq" "$out/trace.txt" "$out/info.txt" "$mov" "$out/frames.raw"

env WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 WLR_RENDERER=pixman \
    LIBGL_ALWAYS_SOFTWARE=1 \
    setsid "$cage" -- "$mednafen" -force_module nes -sound 0 \
      "${pal_args[@]}" -nes.xscale 1 -nes.yscale 1 \
      -qtrecord.w_double_threshold 0 -qtrecord.h_double_threshold 0 \
      -qtrecord "$mov" "$rom" >"$log" 2>&1 &
pid=$!

sleep "$run_s"
kill -TERM -"$pid" 2>/dev/null || kill -TERM "$pid" 2>/dev/null || true
for _ in $(seq 1 100); do
  kill -0 "$pid" 2>/dev/null || break
  sleep 0.1
done
kill -KILL -"$pid" 2>/dev/null || true
wait "$pid" 2>/dev/null || true

test -s "$mov" || { echo "mednafen: no recording written (see $log)" >&2; exit 1; }

"$ffmpeg" -v error -i "$mov" -fps_mode passthrough -f rawvideo -pix_fmt rgb24 \
  "$out/frames.raw"
# The picture height depends on the video standard: Mednafen renders NTSC as
# 256x224 (rows 8..231) and PAL as 256x240.  Ask the recording rather than
# assuming, and let mednafen_capture.py split the raw stream on it.
geometry=$("$ffprobe" -v error -select_streams v:0 -show_entries stream=width,height \
  -of csv=p=0 "$mov" | head -1)
geometry=${geometry/,/x}
python3 "$here/mednafen_capture.py" "$out" "$frames" --rom "$rom" \
  --region "$region" --geometry "$geometry"
ls -l "$out/frame.raw.rgbseq" "$out/trace.txt"
