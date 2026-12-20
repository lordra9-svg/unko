"""Capture-alignment policy tests for the SNES accuracy runner.

Ares' first present matches unko frame 0, so both frame rules must request the
same `FRAMES` presents without setting `ARES_SKIP_POWERON`. The rest of the
runner is stubbed out: no ROMs, emulator or oracle are required.
"""

import os
import sys
import tempfile
import types
import unittest
from contextlib import ExitStack
from unittest import mock

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

import run


class CaptureAlignmentTests(unittest.TestCase):
    def _run_main(self, frame_rule):
        captured = []

        def fake_run(cmd, capture_output=False, text=False, env=None, **kwargs):
            result = types.SimpleNamespace(returncode=0, stdout="", stderr="")
            if cmd[0] == run.INFO:
                with open(env["FRAME_OUT"], "wb") as fh:
                    fh.write(b"\0" * (256 * 224 * 4))
                idxseq = env["IDXSEQ_OUT"]
                with open(idxseq, "wb") as fh:
                    fh.write(b"\0" * (256 * 224 * 2))
                with open(idxseq + ".index", "w") as fh:
                    fh.write(
                        "# unko idxseq index v1\n"
                        "# frame offset width height flags\n"
                        "frame 0 256 224 0\n"
                    )
                result.stdout = "region: Japan\n"
            elif cmd[0] == run.CAPTURE:
                captured.append((list(cmd), dict(env or {})))
                ares_dir = cmd[3]
                os.makedirs(ares_dir, exist_ok=True)
                with open(os.path.join(ares_dir, "frame.raw"), "wb") as fh:
                    fh.write(b"\0" * (564 * 242 * 4))
            elif cmd[0] == "python3" and cmd[1] == run.FRAME_DIFF:
                result.stdout = (
                    "pixels: 57344\n"
                    "exact: 57344 (100.000%)\n"
                    "uniform:     no\n"
                )
            elif cmd[0] == "python3" and cmd[1] == run.AUDIO_DIFF:
                result.stdout = "100.000% identical\n"
            else:
                raise AssertionError(f"unexpected command: {cmd!r}")
            return result

        decision = {
            "frame_rule": frame_rule,
            "selected_frame": 0,
            "selected_geometry": "256x224",
            "selected_reduction": "256x224 progressive (no reduction)",
            "co_rendered_frames": 1,
            "content_class": "both-rendered",
            "ours_rendered_frames": 1,
            "ares_rendered_frames": 1,
            "reduced_frames": 0,
            "unsupported_frames": 0,
            "hires_frames": 0,
            "geometry_unsupported_frames": 0,
            "video_pct": 100.0,
        }
        with tempfile.TemporaryDirectory() as tmp:
            rows = [
                {
                    "system": "snes",
                    "format": "SNES",
                    "title": "Test",
                    "path": os.path.join(tmp, "game.zip"),
                }
            ]
            with ExitStack() as stack:
                stack.enter_context(mock.patch.dict(os.environ, {}, clear=True))
                stack.enter_context(mock.patch.object(run, "TMP", tmp))
                stack.enter_context(
                    mock.patch.object(run, "LEDGER", os.path.join(tmp, "ledger.jsonl"))
                )
                stack.enter_context(mock.patch.object(run, "FRAMES", 120))
                stack.enter_context(mock.patch.object(run, "INFO", "snes-info"))
                stack.enter_context(mock.patch.object(run, "CAPTURE", "ares-capture.sh"))
                stack.enter_context(mock.patch.object(run, "FRAME_DIFF", "diff-frame.py"))
                stack.enter_context(mock.patch.object(run, "AUDIO_DIFF", "diff-audio-raw.py"))
                stack.enter_context(mock.patch.object(run, "IPL", "ipl.rom"))
                stack.enter_context(mock.patch.object(run, "rows_from_manifest", lambda: rows))
                stack.enter_context(
                    mock.patch.object(run, "extract_rom", lambda path: ("/tmp/test.sfc", "a" * 64))
                )
                stack.enter_context(mock.patch.object(run, "firmware_env", lambda: {}))
                stack.enter_context(mock.patch.object(run, "input_env", lambda: {}))
                stack.enter_context(mock.patch.object(run, "done_keys", lambda: (set(), set())))
                stack.enter_context(
                    mock.patch.object(run, "analyse_frames", lambda *a, **k: decision)
                )
                stack.enter_context(
                    mock.patch.object(run.subprocess, "run", side_effect=fake_run)
                )
                run.main(limit=1, frame_rule=frame_rule)

        self.assertEqual(len(captured), 1, "runner should capture ares once")
        cmd, env = captured[0]
        self.assertEqual(cmd[0], "ares-capture.sh")
        self.assertEqual(cmd[1], "/tmp/test.sfc")
        self.assertEqual(
            cmd[2],
            "120",
            "ares must be captured for exactly FRAMES presents (no FRAMES+1)",
        )
        self.assertNotIn(
            "ARES_SKIP_POWERON",
            env,
            "the corrected capture rule must not skip the first ares present",
        )

    def test_last_capture_mode_uses_frames_without_skip(self):
        self._run_main("last")

    def test_first_both_rendered_uses_frames_without_skip(self):
        self._run_main("first-both-rendered")


class CoprocessorFirmwareWarningTests(unittest.TestCase):
    def test_missing_firmware_warns_for_each_coprocessor(self):
        for name in ("DSP1", "CX4", "ST018"):
            with self.subTest(name=name):
                warning = run.coprocessor_warning(
                    "Test",
                    f"title:       TEST\ncoprocessor: {name} (firmware required)\n",
                    {"DSP1_ROM": "dsp1.rom"} if name != "DSP1" else {},
                )
                self.assertIsNotNone(warning)
                self.assertIn(f"the {name} coprocessor", warning)
                self.assertIn("no firmware image was resolved", warning)

    def test_resolved_firmware_does_not_warn(self):
        for name in ("DSP1", "CX4", "ST018"):
            with self.subTest(name=name):
                self.assertIsNone(
                    run.coprocessor_warning(
                        "Test",
                        f"coprocessor: {name} (firmware required)\n",
                        {f"{name}_ROM": f"{name.lower()}.rom"},
                    )
                )

    def test_plain_cartridge_does_not_warn(self):
        self.assertIsNone(
            run.coprocessor_warning("Plain", "title:       PLAIN\n", {"DSP1_ROM": "dsp1.rom"})
        )

    def test_firmware_env_resolves_st018(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = os.path.join(tmp, "st018.rom")
            with open(path, "wb"):
                pass
            with mock.patch.object(run, "DSP1_ROM", ""), mock.patch.object(
                run, "CX4_ROM", ""
            ), mock.patch.object(run, "ST018_ROM", path):
                self.assertEqual(run.firmware_env(), {"ST018_ROM": path})


if __name__ == "__main__":
    unittest.main()
