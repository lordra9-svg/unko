#!/usr/bin/env bash
# ares headless capture: ares-capture.sh <rom> <frames> <outdir>
#
# Writes <outdir>/frame.raw        last captured RGBA8 frame (256x240)
#        <outdir>/frame.raw.idx    last frame as u16 NES colour indices
#        <outdir>/frame.raw.idxseq all frames as u16 NES colour indices
#        <outdir>/audio.f32        whole run, interleaved stereo f32 at $ARES_AUDIO_RATE
#
# Set ARES_RAW_AUDIO=<path> to also capture the S-DSP's pre-resampler i16
# output (see README.md); the local ares build must include that hook.
#        <outdir>/trace.txt   per-frame FNV hashes (video, audio)
#
# Requires the local patched build (see README.md). Runs ares under cage with a
# headless Wayland backend, waits for the requested trace frame and a stable
# frame dump, then terminates the (never-exiting) GTK loop.
set -euo pipefail

rom=${1:?usage: ares-capture.sh <rom> <frames> <outdir>}
frames=${2:?}
out=${3:?}
mkdir -p "$out"

ares=${ARES:-/var/home/Lordra/ai/refs/ares/build_headless/desktop-ui/ares}
system=${ARES_SYSTEM:-Super Famicom}

# The region is the caller's job: this script is shared with the NES harness
# and cannot infer a video region from the ROM. Callers that compare canvases
# must pin ARES_REGION (the SNES accuracy harness always does). Validate a set
# value here so a typo cannot silently fall back to ares' own selection.
case "${ARES_REGION:-}" in
  ""|NTSC|PAL) ;;
  *) echo "ares: ARES_REGION must be NTSC or PAL (got '$ARES_REGION')" >&2; exit 2 ;;
esac

# Reproducible power-on RAM. ares seeds its WRAM garbage pattern from the host
# clock, so two runs of a game that reads uninitialised work RAM (Super Mario
# RPG does) differ by several percent of pixels. ARES_DETERMINISTIC selects
# ares' own "Deterministic Entropy" seed, which our core mirrors exactly
# (crates/unko-snes/src/random.rs). Captures must be comparable to mean
# anything, so this is always on.
export ARES_DETERMINISTIC=${ARES_DETERMINISTIC:-1}
rate=${ARES_AUDIO_RATE:-32040}

trace=$out/trace.txt
frame=$out/frame.raw
audio=$out/audio.f32
# Every artifact this run owns, not just the three the first version rewrote: a
# stale frame.raw.idxseq or .idx left in the same directory by an earlier run
# would satisfy the completeness check below even if this run wrote nothing.
rm -f "$trace" "$frame" "$frame.idx" "$frame.idxseq" "$frame.rawidx" "$audio"
# ares_capture.py holds the exact shape of a complete capture; the callers'
# tests exercise it against synthetic fixtures.
script_dir=$(cd -- "$(dirname -- "$0")" && pwd)

# `setsid` puts cage and ares in their own process group so the whole tree can
# be signalled. The patched build exits by itself once the capture is written
# (`captureFinish(); _Exit(0)`); this teardown is only for a stalled run.
env WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 WLR_RENDERER=pixman \
    LIBGL_ALWAYS_SOFTWARE=1 ARES_AUDIO_RATE="$rate" \
    setsid cage -- "$ares" --system "$system" --no-file-prompt --frames "$frames" \
      --dump-trace "$trace" --dump-frame "$frame" --dump-audio "$audio" \
      "$rom" >/dev/null 2>&1 &
pid=$!

# Give up (and clean up) rather than waiting forever on a stalled capture.
deadline=$((SECONDS + ${ARES_TIMEOUT:-600}))
stalled=0
while :; do
  # The patched build calls captureFinish() and then _Exit(0), so a clean exit
  # is the authoritative "all files are written" signal. Waiting for it also
  # avoids killing the process while captureFinish is still streaming the
  # index sequence: at 400 frames that file is ~109 MB and takes longer to
  # write than the old 0.2 s grace, which truncated audio.f32 entirely.
  if ! kill -0 "$pid" 2>/dev/null; then break; fi
  # Fallback for a build that does not exit: wait for the *exact* size of a
  # complete index stream, never merely for the size to stop changing.
  # captureFinish writes frame.raw (RGBA8, 4 bytes per pixel) before
  # frame.raw.idxseq (u16, 2 bytes per pixel) over the same window, so a
  # complete stream is exactly frame_size / 2 * frames bytes. "Stopped
  # changing" is only a stability test: a writer descheduled mid-write, or
  # killed during the write, is stable at a short size and used to be accepted
  # as a finished capture of a different length.
  framesize=$(stat -c %s "$frame" 2>/dev/null || echo 0)
  if [ "$framesize" -gt 0 ] && [ $((framesize % 4)) -eq 0 ]; then
    index_per_frame=$((framesize / 2))
    idxseqsize=$(stat -c %s "$frame.idxseq" 2>/dev/null || echo 0)
    audiosize=$(stat -c %s "$audio" 2>/dev/null || echo 0)
    # captureFinish writes the index stream and then the audio; a build that
    # does not exit has finished its capture once both exist in their final
    # shape. The index size is exact; the audio dump's length legitimately
    # varies by one host audio buffer, so only its presence is asserted here.
    if [ "$idxseqsize" -eq "$((index_per_frame * frames))" ] && [ "$audiosize" -gt 0 ]; then
      break
    fi
  fi
  if [ "$SECONDS" -ge "$deadline" ]; then stalled=1; break; fi
  sleep 0.05
done

# Terminate the whole group, escalating to KILL if it does not go away.
kill -TERM -"$pid" 2>/dev/null || kill -TERM "$pid" 2>/dev/null || true
for _ in $(seq 1 50); do
  kill -0 "$pid" 2>/dev/null || break
  sleep 0.1
done
kill -KILL -"$pid" 2>/dev/null || true
wait "$pid" 2>/dev/null || true
if [ "$stalled" = 1 ]; then
  echo "ares: capture stalled after ${ARES_TIMEOUT:-600}s, killed" >&2
  exit 1
fi

# A capture that exited, or reached its expected index size, can still be
# short: the trace, frame.raw, .idx and .idxseq must all agree on the frame
# count, or the caller scores a stream that is not the run it asked for.
python3 "$script_dir/ares_capture.py" check "$out" "$frames"
# captureFinish writes audio last, so a missing dump means the run was cut short
# after the index stream rather than finishing.
test -s "$audio" || { echo "ares: audio dump missing ($audio)" >&2; exit 1; }
ls -l "$frame" "$audio" "$trace"
