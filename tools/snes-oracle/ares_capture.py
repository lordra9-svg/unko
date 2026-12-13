#!/usr/bin/env python3
"""Structural completeness check for one ares capture directory.

`ares-capture.sh` has two ways to decide a capture is finished: the patched
build exits by itself (`captureFinish(); _Exit(0)`), and, for a build that does
not exit, a fallback that watched `frame.raw` and `frame.raw.idxseq` until
their sizes stopped changing for four 50 ms polls.

The fallback is a *stability* test, not a *completeness* test. `captureFinish`
writes the trace, then `frame.raw`, then `.idx`, then `.idxseq`; at 400 frames
the index sequence is ~109 MB and is streamed two bytes at a time, so the
writer spends a long time inside that loop. A writer that is descheduled
mid-write - or killed while it is inside it - leaves a file whose size is
stable but short. The script then returned 0, and the harness scored a
truncated index stream as if it were the whole run: the same ROM at the same
frame count produced "400 frames, no content" on one run and "308 frames of
content" on another.

A completed capture has an exact, checkable shape:

* `trace.txt` header `frames N` with N == the requested count, and exactly N
  `frame <index> ...` lines numbered 0..N-1;
* `frame.raw` is RGBA8 over the captured window, so its size is a positive
  multiple of 4;
* `frame.raw.idxseq` is u16 over the same window and the same frames, so it is
  exactly `frame.raw` size / 2 * frames bytes;
* `frame.raw.idx` is the last frame alone: `frame.raw` size / 2 bytes.

Nothing here reads the emulator, the ROM or a canonical canvas: the check is
pure arithmetic over the files, so it works for the NES capture path too and
can be unit-tested with synthetic fixtures.
"""

from __future__ import annotations

import os
import sys

FRAME_BYTES_PER_PIXEL = 4
INDEX_BYTES_PER_PIXEL = 2

TRACE_NAME = "trace.txt"
FRAME_NAME = "frame.raw"
IDXSEQ_SUFFIX = ".idxseq"
IDX_SUFFIX = ".idx"

TRACE_HEADER = "# unko trace v1"


class CaptureIncomplete(RuntimeError):
    """Raised when a capture directory does not hold a complete run."""


def index_bytes_per_frame(frame_bytes: int) -> int:
    """Bytes of `frame.raw.idxseq` for one frame, given `frame.raw`'s size.

    `frame.raw` is RGBA8 and the index stream is u16 over exactly the same
    pixels, so one frame of index data is half of one frame of RGBA data.
    """
    if frame_bytes <= 0:
        raise ValueError(f"frame.raw size {frame_bytes} is empty")
    if frame_bytes % FRAME_BYTES_PER_PIXEL:
        raise ValueError(
            f"frame.raw size {frame_bytes} is not a whole number of "
            f"{FRAME_BYTES_PER_PIXEL}-byte RGBA pixels"
        )
    return frame_bytes // FRAME_BYTES_PER_PIXEL * INDEX_BYTES_PER_PIXEL


def expected_idxseq_size(frame_bytes: int, frames: int) -> int:
    """Exact byte size of a complete `frame.raw.idxseq` for `frames` frames."""
    if frames <= 0:
        raise ValueError(f"frame count {frames} must be positive")
    return index_bytes_per_frame(frame_bytes) * frames


def index_sidecar_entries(path: str) -> list[tuple[int, int, int, int, int]]:
    entries: list[tuple[int, int, int, int, int]] = []
    with open(path, "r", encoding="ascii", errors="replace") as handle:
        for line in handle:
            if line.startswith("#") or not line.strip():
                continue
            parts = line.split()
            if len(parts) != 5:
                raise ValueError(f"{path}: unparsable index line {line.strip()!r}")
            entries.append(tuple(int(p) for p in parts))
    return entries

def read_trace(path: str) -> tuple[int, list[int]]:
    """Return (declared frame count, frame indices) from a trace file.

    The declared count comes from the `frames N` header and the indices from
    the `frame <index> ...` lines; a complete capture has both equal, in order,
    starting at 0.
    """
    declared = None
    indices: list[int] = []
    with open(path, "r", encoding="ascii", errors="replace") as handle:
        for line in handle:
            if line.startswith("frames "):
                try:
                    declared = int(line.split()[1])
                except (IndexError, ValueError):
                    raise ValueError(f"{path}: unparsable header {line.strip()!r}")
            elif line.startswith("frame "):
                try:
                    indices.append(int(line.split()[1]))
                except (IndexError, ValueError):
                    raise ValueError(f"{path}: unparsable frame line {line.strip()!r}")
    if declared is None:
        raise ValueError(f"{path}: no 'frames N' header")
    return declared, indices


def inspect(outdir: str, frames: int) -> dict:
    """Return a report on one capture directory; `report['problems']` says why.

    `ok` is True only when every file has the exact shape a complete capture of
    `frames` frames produces.
    """
    problems: list[str] = []
    if frames <= 0:
        problems.append(f"frame count {frames} must be positive")
    report = {
        "outdir": outdir,
        "requested_frames": frames,
        "ok": False,
        "problems": problems,
        "trace_frames": None,
        "trace_lines": None,
        "frame_bytes": None,
        "idxseq_bytes": None,
        "idxseq_frames": None,
        "expected_idxseq_bytes": None,
    }

    if problems:
        return report

    frame_path = os.path.join(outdir, FRAME_NAME)
    trace_path = os.path.join(outdir, TRACE_NAME)
    idxseq_path = frame_path + IDXSEQ_SUFFIX

    for path in (frame_path, trace_path, idxseq_path):
        if not os.path.exists(path):
            problems.append(f"missing {os.path.basename(path)}")
    if problems:
        return report

    frame_bytes = os.path.getsize(frame_path)
    report["frame_bytes"] = frame_bytes
    try:
        per_frame = index_bytes_per_frame(frame_bytes)
    except ValueError as error:
        problems.append(str(error))
        return report

    try:
        declared, indices = read_trace(trace_path)
    except ValueError as error:
        problems.append(str(error))
        return report
    report["trace_frames"] = declared
    report["trace_lines"] = len(indices)

    if declared != frames:
        problems.append(f"trace declares {declared} frames, {frames} were requested")
    if len(indices) != frames:
        problems.append(f"trace holds {len(indices)} frame lines, {frames} were requested")
    if indices != list(range(len(indices))):
        problems.append("trace frame indices are not 0..N-1 in order")

    idxseq_bytes = os.path.getsize(idxseq_path)
    report["idxseq_bytes"] = idxseq_bytes
    expected = expected_idxseq_size(frame_bytes, frames)
    report["expected_idxseq_bytes"] = expected
    # A capture whose video geometry changes (interlace/hires) carries a
    # per-frame sidecar, because one fixed stride no longer describes the
    # stream. Validate offsets and sizes against it instead.
    sidecar = idxseq_path + ".index"
    if os.path.exists(sidecar):
        entries = index_sidecar_entries(sidecar)
        report["idxseq_frames"] = len(entries)
        if len(entries) != frames:
            problems.append(
                f"frame.raw.idxseq.index lists {len(entries)} frames, {frames} were requested"
            )
        running = 0
        for number, offset, width, height, _flags in entries:
            if offset != running:
                problems.append(
                    f"frame.raw.idxseq.index frame {number} starts at {offset}, expected {running}"
                )
                break
            running += width * height * INDEX_BYTES_PER_PIXEL
        if running != idxseq_bytes:
            problems.append(
                f"frame.raw.idxseq holds {idxseq_bytes} bytes but its index accounts for {running}"
            )
    else:
        report["idxseq_frames"] = idxseq_bytes // per_frame
        if idxseq_bytes != expected:
            whole, remainder = divmod(idxseq_bytes, per_frame)
            if remainder:
                detail = f"{whole} whole frames plus {remainder} bytes"
            else:
                detail = f"{whole} frames"
            problems.append(
                f"frame.raw.idxseq holds {idxseq_bytes} bytes ({detail}); a complete "
                f"{frames}-frame stream is {expected} bytes ({per_frame} per frame)"
            )

    idx_path = frame_path + IDX_SUFFIX
    if not os.path.exists(idx_path):
        problems.append("missing frame.raw.idx")
    elif os.path.getsize(idx_path) != per_frame:
        problems.append(
            f"frame.raw.idx holds {os.path.getsize(idx_path)} bytes; one frame is "
            f"{per_frame}"
        )

    report["ok"] = not problems
    return report


def check(outdir: str, frames: int) -> dict:
    """Return the report for a complete capture, or raise CaptureIncomplete."""
    report = inspect(outdir, frames)
    if not report["ok"]:
        raise CaptureIncomplete(
            f"incomplete ares capture in {outdir}: " + "; ".join(report["problems"])
        )
    return report


def main(argv: list[str]) -> int:
    if len(argv) != 3 or argv[0] != "check":
        print("usage: ares_capture.py check <outdir> <frames>", file=sys.stderr)
        return 2
    try:
        frames = int(argv[2])
    except ValueError:
        print(f"ares_capture.py: frame count {argv[2]!r} is not an integer", file=sys.stderr)
        return 2
    try:
        check(argv[1], frames)
    except (CaptureIncomplete, ValueError) as error:
        print(f"ares: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))