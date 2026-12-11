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


# --- Full-geometry streams -------------------------------------------------
# The canonical comparison window is the real one (256x224), so these tests
# exercise the actual overscan and interlace row offsets. The frames are still
# synthetic, and only the canonical window is filled with content; the extra
# rows deliberately hold a different colour so a merge would be visible.

CANON_W, CANON_H = comparable_frame.CANONICAL_WIDTH, comparable_frame.CANONICAL_HEIGHT
GEO_ARES_W, GEO_ARES_H = 564, 242
GEO_X0, GEO_Y0, GEO_SX = 26, 9, 2
OTHER_FIELD = 0x3FF


def screen(colour=7, mark=8):
    frame = uniform(CANON_W, CANON_H, colour)
    frame[0] = mark
    return frame


def blank_screen():
    return uniform(CANON_W, CANON_H, 0)


def embed_canonical(ares_screen):
    frame = uniform(GEO_ARES_W, GEO_ARES_H, 0x1FF)
    for y in range(CANON_H):
        row = y * CANON_W
        start = (GEO_Y0 + y) * GEO_ARES_W + GEO_X0
        for x in range(CANON_W):
            frame[start + x * GEO_SX] = ares_screen[row + x]
    return frame


def frame_224(content):
    return CANON_W, 224, 0, array("H", content)


def frame_overscan(content, height=240):
    frame = uniform(CANON_W, height, OTHER_FIELD)
    for y in range(CANON_H):
        row = y * CANON_W
        start = (comparable_frame.OVERSCAN_TOP + y) * CANON_W
        frame[start:start + CANON_W] = content[row:row + CANON_W]
    return CANON_W, height, comparable_frame.FLAG_OVERSCAN, frame


def frame_interlaced(content, height=448, field=0):
    frame = uniform(CANON_W, height, OTHER_FIELD)
    start = 0 if height == 448 else comparable_frame.OVERSCAN_TOP * 2
    for y in range(CANON_H):
        row = y * CANON_W
        base = (start + 2 * y + field) * CANON_W
        frame[base:base + CANON_W] = content[row:row + CANON_W]
    flags = comparable_frame.FLAG_INTERLACE
    if height == 480:
        flags |= comparable_frame.FLAG_OVERSCAN
    if field:
        flags |= comparable_frame.FLAG_FIELD
    return CANON_W, height, flags, frame


def frame_hires(content):
    frame = uniform(512, CANON_H, 0x155)
    for y in range(CANON_H):
        row = y * CANON_W
        for x in range(CANON_W):
            frame[y * 512 + 2 * x] = content[row + x]
            frame[y * 512 + 2 * x + 1] = content[row + x]
    return 512, CANON_H, comparable_frame.FLAG_HIRES, frame


def write_indexed_sequence(path, frames):
    index_path = path + comparable_frame.INDEX_SUFFIX
    offset = 0
    with open(path, "wb") as data, open(index_path, "w", encoding="ascii") as index:
        index.write(f"# {comparable_frame.INDEX_VERSION}\n")
        index.write("# frame offset width height flags\n")
        for number, (width, height, flags, frame) in enumerate(frames):
            assert len(frame) == width * height
            index.write(f"{number} {offset} {width} {height} {flags}\n")
            raw = frame.tobytes()
            if sys.byteorder != "little":
                swapped = array("H", frame)
                swapped.byteswap()
                raw = swapped.tobytes()
            data.write(raw)
            offset += len(raw)


class FullGeometryTests(unittest.TestCase):
    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory()
        self.directory = self._tmp.name

    def tearDown(self):
        self._tmp.cleanup()

    def analyse(self, ours, ares, *, write_index=True):
        ours_path = os.path.join(self.directory, "ours.idxseq")
        ares_path = os.path.join(self.directory, "ares.idxseq")
        if write_index:
            write_indexed_sequence(ours_path, ours)
        else:
            write_sequence(ours_path, [frame for _, _, _, frame in ours])
        write_sequence(ares_path, [embed_canonical(item) for item in ares])
        return comparable_frame.analyse(
            ours_path,
            ares_path,
            ours_width=CANON_W,
            ours_height=CANON_H,
            ares_width=GEO_ARES_W,
            ares_height=GEO_ARES_H,
            x0=GEO_X0,
            y0=GEO_Y0,
            sx=GEO_SX,
        )

    def test_variable_stride_stream_uses_each_frames_geometry(self):
        ours = [frame_224(blank_screen()) for _ in range(3)]
        ours += [frame_overscan(screen()) for _ in range(3)]
        ares = [blank_screen() for _ in range(3)]
        ares += [screen() for _ in range(3)]
        result = self.analyse(ours, ares)
        self.assertEqual(result["content_class"], comparable_frame.BOTH_RENDERED)
        self.assertEqual(result["selected_frame"], 3)
        self.assertEqual(result["selected_geometry"], "256x240")
        self.assertIn("overscan 240->224", result["selected_reduction"])
        self.assertEqual(result["reduced_frames"], 3)
        self.assertEqual(result["unsupported_frames"], 0)
        self.assertEqual(result["video_pct"], 100.0)

    def test_239_line_overscan_sequence(self):
        ours = [frame_overscan(blank_screen(), height=239) for _ in range(2)]
        ours += [frame_overscan(screen(), height=239) for _ in range(4)]
        ares = [blank_screen() for _ in range(2)]
        ares += [screen() for _ in range(4)]
        result = self.analyse(ours, ares)
        self.assertEqual(result["content_class"], comparable_frame.BOTH_RENDERED)
        self.assertEqual(result["selected_frame"], 2)
        self.assertEqual(result["selected_geometry"], "256x239")
        self.assertIn("overscan 239->224", result["selected_reduction"])
        self.assertEqual(result["video_pct"], 100.0)

    def test_448_line_interlaced_sequence_uses_one_field(self):
        # The second field is a different colour on every line. Taking every
        # other row must give an exact match; merging both fields would not.
        for field in (0, 1):
            with self.subTest(field=field):
                ours = [frame_interlaced(blank_screen(), field=field) for _ in range(2)]
                ours += [frame_interlaced(screen(), field=field) for _ in range(4)]
                ares = [blank_screen() for _ in range(2)]
                ares += [screen() for _ in range(4)]
                result = self.analyse(ours, ares)
                self.assertEqual(
                    result["content_class"], comparable_frame.BOTH_RENDERED
                )
                self.assertEqual(result["selected_frame"], 2)
                self.assertEqual(result["selected_geometry"], "256x448")
                self.assertIn("interlace 448", result["selected_reduction"])
                self.assertIn(f"field {field}", result["selected_reduction"])
                self.assertEqual(result["reduced_frames"], 6)
                self.assertEqual(result["video_pct"], 100.0)

    def test_480_line_interlaced_overscan_sequence(self):
        ours = [frame_interlaced(blank_screen(), height=480) for _ in range(2)]
        ours += [frame_interlaced(screen(), height=480) for _ in range(3)]
        ares = [blank_screen() for _ in range(2)]
        ares += [screen() for _ in range(3)]
        result = self.analyse(ours, ares)
        self.assertEqual(result["content_class"], comparable_frame.BOTH_RENDERED)
        self.assertEqual(result["selected_frame"], 2)
        self.assertEqual(result["selected_geometry"], "256x480")
        self.assertIn("interlace overscan 480->224", result["selected_reduction"])
        self.assertEqual(result["video_pct"], 100.0)

    def test_hires_sequence_is_classified_not_scored(self):
        ours = [frame_hires(screen()) for _ in range(5)]
        ares = [screen() for _ in range(5)]
        result = self.analyse(ours, ares)
        self.assertEqual(
            result["content_class"], comparable_frame.HIRES_UNSUPPORTED
        )
        self.assertIsNone(result["selected_frame"])
        self.assertIsNone(result["video_pct"])
        self.assertEqual(result["hires_frames"], 5)
        self.assertEqual(result["unsupported_frames"], 5)

    def test_mixed_stream_scores_first_supported_co_rendered_frame(self):
        ours = [
            frame_224(blank_screen()),
            frame_interlaced(screen(), field=0),   # first supported content
            frame_overscan(screen()),
            frame_hires(screen()),                 # classified, skipped
            frame_224(screen()),
        ]
        ares = [
            blank_screen(),
            screen(),
            screen(),
            screen(),
            screen(),
        ]
        result = self.analyse(ours, ares)
        self.assertEqual(result["content_class"], comparable_frame.BOTH_RENDERED)
        self.assertEqual(result["selected_frame"], 1)
        self.assertEqual(result["selected_geometry"], "256x448")
        self.assertEqual(result["unsupported_frames"], 1)
        self.assertEqual(result["hires_frames"], 1)
        self.assertEqual(result["co_rendered_frames"], 3)
        self.assertEqual(result["video_pct"], 100.0)

    def test_mixed_stream_with_no_supported_frame_names_the_geometry(self):
        ours = [
            frame_hires(screen()),
            frame_overscan(blank_screen()),
        ]
        ares = [screen(), screen()]
        result = self.analyse(ours, ares)
        self.assertEqual(
            result["content_class"], comparable_frame.HIRES_UNSUPPORTED
        )
        self.assertIsNone(result["video_pct"])

    def test_index_is_required_when_the_stream_changes_shape(self):
        ours = [frame_224(blank_screen()), frame_overscan(screen())]
        ares = [blank_screen(), screen()]
        with self.assertRaises(ValueError):
            self.analyse(ours, ares, write_index=False)

    def test_index_that_does_not_match_the_stream_is_rejected(self):
        ours = [frame_224(screen()), frame_224(screen())]
        ares = [screen(), screen()]
        ours_path = os.path.join(self.directory, "ours.idxseq")
        ares_path = os.path.join(self.directory, "ares.idxseq")
        write_indexed_sequence(ours_path, ours)
        write_sequence(ares_path, [embed_canonical(item) for item in ares])
        with open(ours_path, "ab") as handle:
            handle.write(b"\x00\x00")
        with self.assertRaises(ValueError):
            comparable_frame.analyse(
                ours_path,
                ares_path,
                ours_width=CANON_W,
                ours_height=CANON_H,
                ares_width=GEO_ARES_W,
                ares_height=GEO_ARES_H,
                x0=GEO_X0,
                y0=GEO_Y0,
                sx=GEO_SX,
            )


if __name__ == "__main__":
    unittest.main()
