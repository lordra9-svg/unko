"""Synthetic tests for the comparable-frame selector.

No ROMs and no emulator: both index sequences are generated here. The geometry
is deliberately small, but the ares crop formula is the one `diff-frame.py`
uses (ours pixel (x, y) -> ares pixel (x0 + x*sx, y0 + y)), so a border outside
the compared window must not leak into the uniformity test.
"""

import os
import sys
import tempfile
import unittest
from array import array

import comparable_frame

OURS_W, OURS_H = 4, 3
ARES_W, ARES_H = 8, 5
X0, Y0, SX = 1, 1, 2


def uniform(width, height, colour):
    return array("H", [colour]) * (width * height)


def rendered(width, height, colour=7, mark=8):
    frame = uniform(width, height, colour)
    frame[0] = mark
    return frame


def embed(full_width, full_height, screen, x0=X0, y0=Y0, sx=SX):
    """Place a 4x3 screen into the ares canvas at the compared positions."""
    frame = uniform(full_width, full_height, 0x1FF)  # border: never compared
    for y in range(OURS_H):
        for x in range(OURS_W):
            frame[(y0 + y) * full_width + x0 + x * sx] = screen[y * OURS_W + x]
    return frame


def write_sequence(path, frames):
    with open(path, "wb") as handle:
        for frame in frames:
            data = frame.tobytes()
            if sys.byteorder != "little":
                swapped = array("H", frame)
                swapped.byteswap()
                data = swapped.tobytes()
            handle.write(data)


class ComparableFrameTests(unittest.TestCase):
    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory()
        self.directory = self._tmp.name

    def tearDown(self):
        self._tmp.cleanup()

    def analyse(self, ours, ares):
        ours_path = os.path.join(self.directory, "ours.idxseq")
        ares_path = os.path.join(self.directory, "ares.idxseq")
        write_sequence(ours_path, ours)
        write_sequence(ares_path, ares)
        return comparable_frame.analyse(
            ours_path,
            ares_path,
            ours_width=OURS_W,
            ours_height=OURS_H,
            ares_width=ARES_W,
            ares_height=ARES_H,
            x0=X0,
            y0=Y0,
            sx=SX,
        )

    def test_both_uniform_is_no_content_and_never_scores_100(self):
        frames = [uniform(OURS_W, OURS_H, 0) for _ in range(6)]
        ares = [embed(ARES_W, ARES_H, frame) for frame in frames]
        result = self.analyse(frames, ares)
        self.assertEqual(result["content_class"], comparable_frame.NO_CONTENT)
        self.assertIsNone(result["selected_frame"])
        self.assertIsNone(result["video_pct"])
        self.assertEqual(result["co_rendered_frames"], 0)

    def test_ours_never_rendered_is_a_named_finding(self):
        ours = [uniform(OURS_W, OURS_H, 0) for _ in range(6)]
        ares_screens = [uniform(OURS_W, OURS_H, 0) for _ in range(3)]
        ares_screens += [rendered(OURS_W, OURS_H) for _ in range(3)]
        ares = [embed(ARES_W, ARES_H, frame) for frame in ares_screens]
        result = self.analyse(ours, ares)
        self.assertEqual(
            result["content_class"], comparable_frame.OURS_NEVER_RENDERED
        )
        self.assertIsNone(result["selected_frame"])
        self.assertIsNone(result["video_pct"])
        self.assertEqual(result["ours_rendered_frames"], 0)
        self.assertEqual(result["ares_rendered_frames"], 3)

    def test_ares_never_rendered_is_a_named_finding(self):
        ours = [uniform(OURS_W, OURS_H, 0) for _ in range(3)]
        ours += [rendered(OURS_W, OURS_H) for _ in range(3)]
        ares = [embed(ARES_W, ARES_H, uniform(OURS_W, OURS_H, 0)) for _ in range(6)]
        result = self.analyse(ours, ares)
        self.assertEqual(
            result["content_class"], comparable_frame.ARES_NEVER_RENDERED
        )
        self.assertIsNone(result["selected_frame"])
        self.assertIsNone(result["video_pct"])
        self.assertEqual(result["ours_rendered_frames"], 3)
        self.assertEqual(result["ares_rendered_frames"], 0)

    def test_both_render_on_the_same_frame(self):
        ours = [uniform(OURS_W, OURS_H, 0) for _ in range(3)]
        ours += [rendered(OURS_W, OURS_H) for _ in range(3)]
        ares_screens = [uniform(OURS_W, OURS_H, 0) for _ in range(3)]
        ares_screens += [rendered(OURS_W, OURS_H) for _ in range(3)]
        ares = [embed(ARES_W, ARES_H, frame) for frame in ares_screens]
        result = self.analyse(ours, ares)
        self.assertEqual(result["content_class"], comparable_frame.BOTH_RENDERED)
        self.assertEqual(result["selected_frame"], 3)
        self.assertEqual(result["co_rendered_frames"], 3)
        self.assertEqual(result["video_pct"], 100.0)

    def test_first_co_rendered_frame_wins_over_a_better_later_frame(self):
        # Ours renders 1..5, ares renders 3..5: the first co-rendered frame is
        # 3. Frame 4 is a perfect match, so picking the best score would choose
        # 4 - the selector must not.
        ours = [uniform(OURS_W, OURS_H, 0)] + [
            rendered(OURS_W, OURS_H, colour=7, mark=8) for _ in range(5)
        ]
        ares_screens = [uniform(OURS_W, OURS_H, 0) for _ in range(3)]
        ares_screens += [
            rendered(OURS_W, OURS_H, colour=1, mark=2),  # frame 3: renders, agrees on nothing
            rendered(OURS_W, OURS_H, colour=7, mark=8),  # frame 4: identical
            rendered(OURS_W, OURS_H, colour=7, mark=9),  # frame 5: differs
        ]
        ares = [embed(ARES_W, ARES_H, frame) for frame in ares_screens]
        result = self.analyse(ours, ares)
        self.assertEqual(result["content_class"], comparable_frame.BOTH_RENDERED)
        self.assertEqual(result["selected_frame"], 3)
        self.assertEqual(result["co_rendered_frames"], 3)
        self.assertEqual(result["video_pct"], 0.0)

    def test_black_last_frame_does_not_hide_earlier_content(self):
        # The case that made 25 USA rows "decline" at 400 frames: content early,
        # then both sides go black by the fixed snapshot index.
        ours = [uniform(OURS_W, OURS_H, 0) for _ in range(3)]
        ours += [rendered(OURS_W, OURS_H, colour=4, mark=5) for _ in range(3)]
        ours += [uniform(OURS_W, OURS_H, 0) for _ in range(4)]
        ares_screens = [uniform(OURS_W, OURS_H, 0) for _ in range(4)]
        ares_screens += [rendered(OURS_W, OURS_H, colour=4, mark=5)]
        ares_screens += [uniform(OURS_W, OURS_H, 0) for _ in range(5)]
        ares = [embed(ARES_W, ARES_H, frame) for frame in ares_screens]
        result = self.analyse(ours, ares)
        self.assertEqual(result["content_class"], comparable_frame.BOTH_RENDERED)
        self.assertEqual(result["selected_frame"], 4)
        self.assertEqual(result["video_pct"], 100.0)
        # Frame 9 (the fixed last-frame snapshot) is uniform on both sides, so
        # only frame 4 is co-rendered in this window.
        self.assertEqual(result["co_rendered_frames"], 1)

    def test_ares_border_outside_the_crop_is_ignored(self):
        ares = []
        for colour in range(6):
            frame = embed(ARES_W, ARES_H, uniform(OURS_W, OURS_H, 0))
            # Vary only the border, which diff-frame.py never compares.
            frame[0] = 0x100 + colour
            frame[-1] = 0x200 + colour
            ares.append(frame)
        ours = [uniform(OURS_W, OURS_H, 0) for _ in range(6)]
        result = self.analyse(ours, ares)
        self.assertEqual(result["content_class"], comparable_frame.NO_CONTENT)
        self.assertEqual(result["ares_rendered_frames"], 0)

    def test_both_render_but_never_together_is_no_overlap(self):
        ours = [rendered(OURS_W, OURS_H)] + [uniform(OURS_W, OURS_H, 0) for _ in range(5)]
        ares_screens = [uniform(OURS_W, OURS_H, 0) for _ in range(3)]
        ares_screens += [rendered(OURS_W, OURS_H) for _ in range(3)]
        ares = [embed(ARES_W, ARES_H, frame) for frame in ares_screens]
        result = self.analyse(ours, ares)
        self.assertEqual(result["content_class"], comparable_frame.NO_OVERLAP)
        self.assertIsNone(result["selected_frame"])
        self.assertIsNone(result["video_pct"])

    def test_frame_count_mismatch_is_rejected(self):
        ours = [uniform(OURS_W, OURS_H, 0) for _ in range(4)]
        ares = [embed(ARES_W, ARES_H, uniform(OURS_W, OURS_H, 0)) for _ in range(5)]
        with self.assertRaises(ValueError):
            self.analyse(ours, ares)


if __name__ == "__main__":
    unittest.main()
