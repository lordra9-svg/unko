#!/usr/bin/env bash
# MesenCE SNES headless capture: mesen-snes-capture.sh <rom> <frames> <outdir>
#
# Writes <outdir>/frame.raw   last captured frame, RGBA8 in ares canvas
#                             geometry (564x242 NTSC / 564x288 PAL), visible
#                             picture at the ares crop ((26,9) / (22,29), scale 2)
#        <outdir>/trace.txt   per-frame FNV-1a over the same RGBA canvas ares
#                             hashes, keyed by the ares/unko frame index
#        <outdir>/info.txt    region, Mesen label range, ares frame range, crop
#
# Mechanism: Mesen's built-in --testRunner mode runs the Lua script headlessly
# (no Wayland/cage needed), at maximum speed, and exits when the script calls
# emu.stop().  The Lua sandbox has no file I/O, so the script prints each frame
# to stdout; mesen_snes_capture.py reconstructs the ares canvas and trace.
#
# The output is a raw palette conversion, not a filtered image.  Mesen's default
# SNES path (SnesDefaultVideoFilter) only maps BGR555 to RGB888; the explicit
# switches below pin that even if the user's settings.json differs.  Measured
# 2026-12-09: a reconstructed frame is bit-identical to ares (100.000% exact,
# mean |d| 0) when the frame is aligned.
#
# Power-on state is pinned to AllZeros because Mesen's default RamPowerOnState
# is Random and EmuSettings seeds its mt19937 from std::random_device: two
# captures of the same ROM otherwise differ whenever a frame exposes
# uninitialised VRAM/CGRAM (measured on Frogger).  AllZeros makes the capture
# reproducible.  It still will not match ares/unko's Deterministic Entropy seed
# on such frames, so those frames are not a valid oracle comparison.
#
# Frame numbering: a Mesen label f is ares/unko frame f+1 (the first endFrame
# reports frameCount-1 == -1), so running <frames> frames matches
# ares-capture.sh <rom> <frames> exactly.
set -euo pipefail

rom=${1:?usage: mesen-snes-capture.sh <rom> <frames> <outdir>}
frames=${2:?}
out=${3:?}
case "$frames" in
  ''|*[!0-9]*) echo "mesen-snes: <frames> must be a positive integer" >&2; exit 2 ;;
esac
if [ "$frames" -le 0 ]; then
  echo "mesen-snes: <frames> must be positive" >&2
  exit 2
fi
mkdir -p "$out"

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
mesen=${MESEN:-/var/home/Lordra/ai/refs/mesence/bin/linux-x64/Release/linux-x64/publish/Mesen}
dotnet_root=${MESEN_DOTNET_ROOT:-/home/linuxbrew/.linuxbrew/Cellar/dotnet@10/10.0.404/libexec}
timeout_s=${MESEN_TIMEOUT:-600}

test -x "$mesen" || { echo "mesen-snes: binary not executable: $mesen" >&2; exit 1; }
test -d "$dotnet_root" || { echo "mesen-snes: DOTNET_ROOT not found: $dotnet_root" >&2; exit 1; }

if [ "$timeout_s" -gt 10 ]; then
  inner=$((timeout_s - 5))
else
  inner=$timeout_s
fi

run=$out/capture.lua
sed "s/@FRAMES@/$frames/" "$here/mesen-snes-capture.lua" > "$run"

# Isolated, deterministic Mesen home.  A fresh XDG_CONFIG_HOME per capture
# keeps the user's settings and any persistent save/battery state out of the
# oracle.  Two settings are pinned for reproducibility:
#   * RamPowerOnState=AllZeros: the default Random is seeded from
#     std::random_device, so uninitialised VRAM/CGRAM differs run-to-run.
#   * DisableFrameSkipping=true: --testRunner runs at MaximumSpeed and skips
#     frames, so getScreenBuffer() at endFrame otherwise returns a different
#     frame from run to run (measured on Frogger and Brain Lord).
# With both pinned, two captures of the same ROM are byte-identical.
mesen_home=$out/mesen-home
mkdir -p "$mesen_home/MesenCE"
printf '%s' '{"Snes":{"RamPowerOnState":"AllZeros","EnableRandomPowerOnState":false,"DisableFrameSkipping":true,"ColorCorrection":"None","HighResBlendMode":"None","ForceFixedResolution":false},"Video":{"VideoFilter":"None"}}' \
  > "$mesen_home/MesenCE/settings.json"

log=$out/raw.log
rm -f "$log" "$out/mesen.err" "$out/trace.txt" "$out/info.txt" "$out/frame.raw"

env DOTNET_ROOT="$dotnet_root" XDG_CONFIG_HOME="$mesen_home" \
  TMPDIR="${TMPDIR:-/var/tmp}" \
  timeout "$timeout_s" "$mesen" \
    --testRunner "$run" "$rom" --timeout="$inner" \
    --doNotSaveSettings \
    --video.videoFilter=None \
    --snes.colorCorrection=None \
    --snes.highResBlendMode=None \
    --snes.forceFixedResolution=false \
    --snes.ramPowerOnState=AllZeros \
    --snes.enableRandomPowerOnState=false \
    --snes.disableFrameSkipping=true \
    >"$log" 2>"$out/mesen.err" || status=$?

status=${status:-0}
if ! grep -q 'MESENSNES-END' "$log" 2>/dev/null; then
  echo "mesen-snes: end marker not seen (Mesen exit $status); parsing what was written" >&2
fi

python3 "$here/mesen_snes_capture.py" "$log" "$frames" "$out"
ls -l "$out/frame.raw" "$out/trace.txt" "$out/info.txt"
