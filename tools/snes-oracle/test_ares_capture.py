"""Tests for the ares capture completeness check and the capture script.

No ROMs and no emulator: `ares_capture` is exercised against synthetic files,
and `ares-capture.sh` is exercised against a fake `ares` behind a fake `cage`
that can stall in the middle of streaming `frame.raw.idxseq`. That stall is the
failure the size-stability fallback could not see: the stream is stable,
short, and was accepted as a finished capture.
"""

import os
import shutil
import subprocess
import sys
import tempfile
import textwrap
import unittest

import ares_capture

HERE = os.path.dirname(os.path.abspath(__file__))
SCRIPT = os.path.join(HERE, "ares-capture.sh")

# A deliberately small capture window: 2x2 pixels, 16 bytes of RGBA and 8
# bytes of u16 index per frame. The check only does arithmetic, so the window
# size does not matter.
FRAME_BYTES = 16
PER_FRAME_INDEX = 8
FRAMES = 4


def write_capture(outdir, frames=FRAMES, frame_bytes=FRAME_BYTES, idxseq_frames=None):
    """Write a synthetic capture with `idxseq_frames` frames of index data."""
    os.makedirs(outdir, exist_ok=True)
    if idxseq_frames is None:
        idxseq_frames = frames
    with open(os.path.join(outdir, "frame.raw"), "wb") as handle:
        handle.write(bytes(frame_bytes))
    with open(os.path.join(outdir, "frame.raw.idx"), "wb") as handle:
        handle.write(bytes(ares_capture.index_bytes_per_frame(frame_bytes)))
    with open(os.path.join(outdir, "frame.raw.idxseq"), "wb") as handle:
        handle.write(bytes(ares_capture.index_bytes_per_frame(frame_bytes) * idxseq_frames))
    with open(os.path.join(outdir, "audio.f32"), "wb") as handle:
        handle.write(bytes(64))
    with open(os.path.join(outdir, "trace.txt"), "w", encoding="ascii") as handle:
        handle.write("# unko trace v1\ncore ares\n")
        handle.write(f"frames {frames}\n")
        for index in range(frames):
            handle.write(f"frame {index} %016x %016x %016x\n" % (index, index, index))


class IndexSizeTests(unittest.TestCase):
    def test_one_frame_of_index_is_half_the_rgba_frame(self):
        # ares dumps RGBA8 and the index stream is u16 over the same window.
        self.assertEqual(ares_capture.index_bytes_per_frame(545952), 272976)
        self.assertEqual(ares_capture.index_bytes_per_frame(FRAME_BYTES), PER_FRAME_INDEX)

    def test_expected_idxseq_size(self):
        self.assertEqual(ares_capture.expected_idxseq_size(545952, 400), 109190400)
        self.assertEqual(ares_capture.expected_idxseq_size(FRAME_BYTES, FRAMES), 32)

    def test_empty_frame_is_rejected(self):
        with self.assertRaises(ValueError):
            ares_capture.index_bytes_per_frame(0)

    def test_partial_pixel_frame_is_rejected(self):
        with self.assertRaises(ValueError):
            ares_capture.index_bytes_per_frame(FRAME_BYTES + 1)

    def test_zero_frames_is_rejected(self):
        with self.assertRaises(ValueError):
            ares_capture.expected_idxseq_size(FRAME_BYTES, 0)


class InspectTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.mkdtemp(prefix="ares-capture-test-")
        self.addCleanup(shutil.rmtree, self.tmp)

    def test_complete_capture_passes(self):
        write_capture(self.tmp)
        report = ares_capture.inspect(self.tmp, FRAMES)
        self.assertTrue(report["ok"], report["problems"])
        self.assertEqual(report["idxseq_frames"], FRAMES)
        self.assertEqual(report["trace_lines"], FRAMES)

    def test_truncated_idxseq_is_rejected(self):
        # The exact shape of a capture killed mid-write: every file exists and
        # the index stream's size is stable, but it holds fewer frames.
        write_capture(self.tmp, idxseq_frames=FRAMES - 1)
        report = ares_capture.inspect(self.tmp, FRAMES)
        self.assertFalse(report["ok"])
        self.assertEqual(report["idxseq_frames"], FRAMES - 1)
        self.assertEqual(report["expected_idxseq_bytes"], PER_FRAME_INDEX * FRAMES)
        joined = " ".join(report["problems"])
        self.assertIn("frame.raw.idxseq holds", joined)
        self.assertIn("a complete 4-frame stream is 32 bytes", joined)

    def test_partial_frame_of_index_data_is_rejected(self):
        write_capture(self.tmp, idxseq_frames=FRAMES)
        path = os.path.join(self.tmp, "frame.raw.idxseq")
        with open(path, "r+b") as handle:
            handle.truncate(PER_FRAME_INDEX * FRAMES - 3)
        report = ares_capture.inspect(self.tmp, FRAMES)
        self.assertFalse(report["ok"])
        self.assertIn("whole frames plus 5 bytes", " ".join(report["problems"]))

    def test_too_many_frames_is_rejected(self):
        write_capture(self.tmp, idxseq_frames=FRAMES + 9)
        report = ares_capture.inspect(self.tmp, FRAMES)
        self.assertFalse(report["ok"])
        self.assertEqual(report["idxseq_frames"], FRAMES + 9)

    def test_trace_must_agree_with_the_request(self):
        write_capture(self.tmp, frames=FRAMES, idxseq_frames=FRAMES)
        with open(os.path.join(self.tmp, "trace.txt"), "w", encoding="ascii") as handle:
            handle.write("# unko trace v1\ncore ares\nframes 2\n")
            handle.write("frame 0 0 0 0\nframe 1 0 0 0\n")
        report = ares_capture.inspect(self.tmp, FRAMES)
        self.assertFalse(report["ok"])
        self.assertIn("trace declares 2 frames", " ".join(report["problems"]))

    def test_a_nonpositive_frame_count_is_reported(self):
        write_capture(self.tmp)
        report = ares_capture.inspect(self.tmp, 0)
        self.assertFalse(report["ok"])
        self.assertIn("must be positive", " ".join(report["problems"]))

    def test_missing_files_are_reported(self):
        report = ares_capture.inspect(self.tmp, FRAMES)
        self.assertFalse(report["ok"])
        joined = " ".join(report["problems"])
        self.assertIn("missing frame.raw", joined)
        self.assertIn("missing trace.txt", joined)
        self.assertIn("missing frame.raw.idxseq", joined)

    def test_missing_last_frame_index_is_reported(self):
        write_capture(self.tmp)
        os.unlink(os.path.join(self.tmp, "frame.raw.idx"))
        report = ares_capture.inspect(self.tmp, FRAMES)
        self.assertFalse(report["ok"])
        self.assertIn("missing frame.raw.idx", " ".join(report["problems"]))


class CliTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.mkdtemp(prefix="ares-capture-cli-")
        self.addCleanup(shutil.rmtree, self.tmp)

    def run_cli(self, *args):
        return subprocess.run(
            [sys.executable, os.path.join(HERE, "ares_capture.py")] + list(args),
            capture_output=True,
            text=True,
        )

    def test_complete_capture_exits_zero(self):
        write_capture(self.tmp)
        result = self.run_cli("check", self.tmp, str(FRAMES))
        self.assertEqual(result.returncode, 0, result.stderr)

    def test_truncated_capture_exits_nonzero_with_a_reason(self):
        write_capture(self.tmp, idxseq_frames=FRAMES - 1)
        result = self.run_cli("check", self.tmp, str(FRAMES))
        self.assertEqual(result.returncode, 1)
        self.assertIn("incomplete ares capture", result.stderr)

    def test_usage_errors_exit_two(self):
        self.assertEqual(self.run_cli().returncode, 2)
        self.assertEqual(self.run_cli("check", self.tmp, "four").returncode, 2)


FAKE_CAGE = """#!/usr/bin/env bash
set -euo pipefail
[ "${1:-}" = "--" ] && shift
exec "$@"
"""

# A fake ares that writes the capture files in the order the real
# captureFinish() does, with a mode that controls what happens inside the
# index sequence write. It never needs a ROM, a GPU or a display.
FAKE_ARES = """#!/usr/bin/env bash
set -euo pipefail
trace="" frame="" audio="" frames="{frames}" mode="${{FAKE_ARES_MODE:-complete}}"
while [ $# -gt 0 ]; do
  case "$1" in
    --dump-trace) trace=$2; shift 2 ;;
    --dump-frame) frame=$2; shift 2 ;;
    --dump-audio) audio=$2; shift 2 ;;
    --frames) frames=$2; shift 2 ;;
    --system) shift 2 ;;
    --*) shift ;;
    *) shift ;;
  esac
done
per={per_frame}
{{
  printf '# unko trace v1\\ncore ares\\nframes %s\\n' "$frames"
  i=0
  while [ "$i" -lt "$frames" ]; do
    printf 'frame %s %016x %016x %016x\\n' "$i" 0 0 0
    i=$((i + 1))
  done
}} > "$trace"
head -c {frame_bytes} /dev/zero > "$frame"
head -c "$per" /dev/zero > "$frame.idx"
total=$((per * frames))
case "$mode" in
  complete)
    head -c "$total" /dev/zero > "$frame.idxseq" ;;
  stall)
    head -c $((total / 2)) /dev/zero > "$frame.idxseq"
    sleep 0.6
    head -c $((total - total / 2)) /dev/zero >> "$frame.idxseq" ;;
  stall-no-exit)
    head -c $((total / 2)) /dev/zero > "$frame.idxseq"
    sleep 0.6
    head -c $((total - total / 2)) /dev/zero >> "$frame.idxseq"
    head -c 64 /dev/zero > "$audio"
    exec sleep 600 ;;
  truncated)
    head -c $((total / 2)) /dev/zero > "$frame.idxseq" ;;
  no-idxseq)
    : > "$frame.idxseq" ;;
  *)
    echo "fake ares: unknown mode $mode" >&2; exit 9 ;;
esac
head -c 64 /dev/zero > "$audio"
"""


@unittest.skipUnless(shutil.which("setsid") and shutil.which("bash"), "needs setsid and bash")
class CaptureScriptTests(unittest.TestCase):
    """Drive the real script against a fake ares behind a fake cage.

    The `stall` mode is the regression: the index stream stops growing for
    600 ms in the middle of the write. The old size-stability fallback broke
    out after 200 ms and killed the capture, leaving half a stream; the same
    size test also accepted a stream left behind by an earlier run in the same
    directory, which did exit 0.
    """

    def setUp(self):
        self.tmp = tempfile.mkdtemp(prefix="ares-capture-script-")
        self.addCleanup(shutil.rmtree, self.tmp)
        self.bin = os.path.join(self.tmp, "bin")
        os.makedirs(self.bin)
        self.rom = os.path.join(self.tmp, "rom.sfc")
        with open(self.rom, "wb") as handle:
            handle.write(b"\x00" * 16)
        self.out = os.path.join(self.tmp, "out")
        for name, body in (
            ("cage", FAKE_CAGE),
            (
                "ares",
                FAKE_ARES.format(
                    frames=FRAMES, per_frame=PER_FRAME_INDEX, frame_bytes=FRAME_BYTES
                ),
            ),
        ):
            path = os.path.join(self.bin, name)
            with open(path, "w", encoding="utf-8") as handle:
                handle.write(body)
            os.chmod(path, 0o700)

    def run_capture(self, mode="complete", out=None):
        out = out or self.out
        env = os.environ.copy()
        env["PATH"] = self.bin + os.pathsep + env["PATH"]
        env["ARES"] = os.path.join(self.bin, "ares")
        env["FAKE_ARES_MODE"] = mode
        env["ARES_TIMEOUT"] = "20"
        return subprocess.run(
            ["bash", SCRIPT, self.rom, str(FRAMES), out],
            capture_output=True,
            text=True,
            env=env,
        )

    def test_complete_capture_succeeds(self):
        result = self.run_capture("complete")
        self.assertEqual(result.returncode, 0, result.stderr)
        report = ares_capture.inspect(self.out, FRAMES)
        self.assertTrue(report["ok"], report["problems"])

    def test_a_stall_inside_the_index_write_is_not_a_finished_capture(self):
        result = self.run_capture("stall")
        self.assertEqual(result.returncode, 0, result.stderr)
        report = ares_capture.inspect(self.out, FRAMES)
        self.assertTrue(report["ok"], report["problems"])
        self.assertEqual(report["idxseq_bytes"], PER_FRAME_INDEX * FRAMES)

    def test_a_build_that_never_exits_still_completes(self):
        # The fallback for builds that do not call _Exit(0) must wait for the
        # exact size of the stream, not for the size to stop changing.
        result = self.run_capture("stall-no-exit")
        self.assertEqual(result.returncode, 0, result.stderr)
        report = ares_capture.inspect(self.out, FRAMES)
        self.assertTrue(report["ok"], report["problems"])

    def test_a_truncated_stream_fails_loudly(self):
        result = self.run_capture("truncated")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("incomplete ares capture", result.stderr)

    def test_an_empty_stream_fails_loudly(self):
        result = self.run_capture("no-idxseq")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("incomplete ares capture", result.stderr)

    def test_a_stale_stream_from_an_earlier_run_cannot_pass(self):
        # A finished capture already sits in the output directory; this run
        # writes no index data at all. The old script only deleted trace,
        # frame.raw and audio, so the stale stream could be scored as this
        # run's capture.
        write_capture(self.out)
        result = self.run_capture("no-idxseq")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("incomplete ares capture", result.stderr)


if __name__ == "__main__":
    unittest.main()