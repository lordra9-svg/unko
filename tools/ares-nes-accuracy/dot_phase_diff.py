#!/usr/bin/env python3
"""Compare the PPU dot phase of unko and ares from their event logs.

Both engines can write a dot-level PPU event log (unko's
`UNKO_PPU_EVENT_LOG`, ares' `ARES_PPU_EVENT_LOG`) with one line per event::

    c=<cpu-cycle> f=<frame> y=<scanline> x=<dot> ev=<event> [key=value ...]

This tool aligns the two streams per event class and reports, for each class,
the histogram of the PPU dot offset between the engines, whether that offset is
constant, and the first divergence.  It also reports the *phase* offset,
`dot_offset - dots_per_cycle * cycle_delta`, which removes a whole CPU cycle
of counter skew and leaves the position of the event inside its CPU cycle.
That phase is the quantity a phase-locked CPU/PPU stepper has to reproduce.

Events are paired by frame and position: a unko event may only pair with an
ares event in the same frame (after `--frame-offset`, detected from the
`vblank_set` sequence when not given) and within `--window` dots.  A short
local resync (`--resync`) skips an event present on only one side instead of
letting it shift every later pair; the skipped event is the reported first
divergence.

Usage::

    dot_phase_diff.py [options] UNKO ARES

Exit status: 0 when every event class has one constant dot offset and no event
was skipped, 1 when an offset is not constant or a divergence was found, 2 for
malformed input.
"""

import argparse
import sys
from collections import Counter
from dataclasses import dataclass, field
from typing import Optional

DEFAULT_DOTS_PER_LINE = 341
DEFAULT_DOTS_PER_CYCLE = 3
DEFAULT_WINDOW = 64
DEFAULT_RESYNC = 16


class TraceFormatError(ValueError):
    """An event-log line does not match the documented format."""


@dataclass(frozen=True)
class Event:
    cycle: int
    frame: int
    scanline: int
    dot: int
    event: str
    reason: str
    extra: tuple

    def position(self, dots_per_line):
        """PPU position within the frame, in dots."""
        return self.scanline * dots_per_line + self.dot


@dataclass
class Pair:
    unko: Event
    ares: Event
    dot_offset: int
    cycle_delta: int
    phase_offset: int


@dataclass
class Divergence:
    kind: str
    unko: Optional[Event]
    ares: Optional[Event]
    detail: str


@dataclass
class ClassReport:
    name: str
    pairs: list = field(default_factory=list)
    divergences: list = field(default_factory=list)

    @property
    def dot_histogram(self):
        return Counter(pair.dot_offset for pair in self.pairs)

    @property
    def phase_histogram(self):
        return Counter(pair.phase_offset for pair in self.pairs)

    def modal_dot_offset(self):
        return modal_value(self.dot_histogram)

    def offset_is_constant(self):
        return len(self.dot_histogram) == 1

    def phase_is_constant(self):
        return len(self.phase_histogram) == 1

    def stable_prefix(self):
        """Longest initial run with one dot offset: (pairs, offset)."""
        if not self.pairs:
            return 0, None
        offset = self.pairs[0].dot_offset
        count = 0
        for pair in self.pairs:
            if pair.dot_offset != offset:
                break
            count += 1
        return count, offset

    def stable_phase_prefix(self):
        """Longest initial run with one phase offset: (pairs, offset)."""
        if not self.pairs:
            return 0, None
        offset = self.pairs[0].phase_offset
        count = 0
        for pair in self.pairs:
            if pair.phase_offset != offset:
                break
            count += 1
        return count, offset

    def first_divergence(self):
        if self.divergences:
            return self.divergences[0]
        modal = self.modal_dot_offset()
        if modal is None:
            return None
        for pair in self.pairs:
            if pair.dot_offset != modal:
                return Divergence(
                    "offset",
                    pair.unko,
                    pair.ares,
                    "dot offset %+d differs from the modal %+d"
                    % (pair.dot_offset, modal),
                )
        return None


def modal_value(histogram):
    """Most common value; ties go to the smallest magnitude, then the value."""
    if not histogram:
        return None
    return sorted(histogram.items(),
                  key=lambda item: (-item[1], abs(item[0]), item[0]))[0][0]


def parse_int(text, field_name, lineno):
    try:
        value = int(text, 10)
    except ValueError:
        raise TraceFormatError(
            "line %d: %s must be decimal, got %r" % (lineno, field_name, text)
        )
    if value < 0:
        raise TraceFormatError(
            "line %d: %s must be non-negative, got %d"
            % (lineno, field_name, value)
        )
    return value


def parse_log(text):
    """Parse an event log into a list of :class:`Event`."""
    events = []
    for lineno, raw in enumerate(text.splitlines(), 1):
        line = raw.strip()
        if not line or line.startswith("#"):
            continue
        fields = {}
        duplicates = []
        for token in line.split():
            key, separator, value = token.partition("=")
            if not separator or not key:
                raise TraceFormatError(
                    "line %d: field %r is not key=value" % (lineno, token)
                )
            if key in fields:
                # Event bodies reuse positional names (ares' spriteline emits
                # its own y=); the first occurrence is the event position and
                # later ones are body fields, kept with a suffix.
                duplicates.append((key + "#2", value))
                continue
            fields[key] = value
        for required in ("c", "f", "y", "x", "ev"):
            if required not in fields:
                raise TraceFormatError(
                    "line %d: missing %s field" % (lineno, required)
                )
        known = {"c", "f", "y", "x", "ev"}
        extra = tuple(sorted(
            [(key, value) for key, value in fields.items() if key not in known]
            + duplicates
        ))
        events.append(Event(
            cycle=parse_int(fields["c"], "c", lineno),
            frame=parse_int(fields["f"], "f", lineno),
            scanline=parse_int(fields["y"], "y", lineno),
            dot=parse_int(fields["x"], "x", lineno),
            event=fields["ev"],
            reason=fields.get("reason", ""),
            extra=extra,
        ))
    if not events:
        raise TraceFormatError("event log is empty")
    return events


def detect_frame_offset(unko, ares):
    """Return the modal unko-frame minus ares-frame for the reference class.

    `vblank_set` is the best reference: both engines emit it exactly once per
    frame.  `nmi_assert` follows.  With neither, the first class that has
    events on both sides is used.  Sequence order is sufficient here because
    the reference class is a per-frame heartbeat; the general pairing below is
    what tolerates skipped events.
    """
    order = ["vblank_set", "nmi_assert"]
    candidates = []
    for name in order:
        left = [event for event in unko if event.event == name]
        right = [event for event in ares if event.event == name]
        if left and right:
            candidates.append((left, right))
    if not candidates:
        names = sorted({event.event for event in unko}
                       & {event.event for event in ares})
        for name in names:
            candidates.append(([event for event in unko if event.event == name],
                               [event for event in ares if event.event == name]))
    for left, right in candidates:
        differences = [lhs.frame - rhs.frame
                       for lhs, rhs in zip(left, right)]
        if differences:
            return modal_value(Counter(differences))
    return 0


def compatible(unko, ares, frame_offset, window, dots_per_line,
               frame_slack=1):
    frame_gap = abs((unko.frame - frame_offset) - ares.frame)
    position_gap = abs(unko.position(dots_per_line)
                       - ares.position(dots_per_line))
    return frame_gap <= frame_slack and position_gap <= window


def align_class(unko, ares, frame_offset, window, resync, dots_per_line):
    """Pair one class's events, skipping single-sided events locally."""
    left = sorted(unko, key=lambda event: (event.frame, event.position(
        dots_per_line), event.cycle))
    right = sorted(ares, key=lambda event: (event.frame, event.position(
        dots_per_line), event.cycle))
    pairs = []
    divergences = []
    i = 0
    j = 0
    while i < len(left) and j < len(right):
        if compatible(left[i], right[j], frame_offset, window, dots_per_line):
            pairs.append((left[i], right[j]))
            i += 1
            j += 1
            continue
        found = None
        for skip_left in range(resync + 1):
            if i + skip_left >= len(left):
                break
            for skip_right in range(resync + 1):
                if skip_left == 0 and skip_right == 0:
                    continue
                if j + skip_right >= len(right):
                    break
                if compatible(left[i + skip_left], right[j + skip_right],
                              frame_offset, window, dots_per_line):
                    found = (skip_left, skip_right)
                    break
            if found is not None:
                break
        if found is None:
            divergences.append(Divergence(
                "unmatched",
                left[i],
                right[j],
                "no event on the other side within %d dots and the resync "
                "window" % window,
            ))
            break
        skip_left, skip_right = found
        for offset in range(skip_left):
            divergences.append(Divergence("unko-only", left[i + offset],
                                          None, "skipped to resync"))
        for offset in range(skip_right):
            divergences.append(Divergence("ares-only", None,
                                          right[j + offset],
                                          "skipped to resync"))
        i += skip_left
        j += skip_right
    for event in left[i:]:
        divergences.append(Divergence("unko-only", event, None, "unpaired tail"))
    for event in right[j:]:
        divergences.append(Divergence("ares-only", None, event, "unpaired tail"))
    return pairs, divergences


def build_reports(unko, ares, frame_offset, window, resync, dots_per_line,
                  dots_per_cycle, classes=None):
    names = sorted({event.event for event in unko}
                   | {event.event for event in ares})
    if classes:
        wanted = set(classes)
        names = [name for name in names if name in wanted]
    reports = []
    for name in names:
        left = [event for event in unko if event.event == name]
        right = [event for event in ares if event.event == name]
        pairs, divergences = align_class(left, right, frame_offset, window,
                                         resync, dots_per_line)
        report = ClassReport(name, divergences=divergences)
        for lhs, rhs in pairs:
            dot_offset = (lhs.position(dots_per_line)
                          - rhs.position(dots_per_line))
            cycle_delta = lhs.cycle - rhs.cycle
            report.pairs.append(Pair(
                lhs, rhs, dot_offset, cycle_delta,
                dot_offset - dots_per_cycle * cycle_delta,
            ))
        reports.append(report)
    return reports


def format_histogram(histogram):
    return ", ".join("%+d x%d" % (value, count)
                     for value, count in sorted(histogram.items()))


def format_event(event, dots_per_line):
    if event is None:
        return "-"
    return "%s f=%d y=%d x=%d c=%d" % (
        event.event, event.frame, event.scanline, event.dot, event.cycle)


def print_report(reports, dots_per_line):
    width = max([len(report.name) for report in reports] + [8])
    header = ("%-*s  %6s  %8s  %-8s  %-8s  %-8s  %s" %
              (width, "class", "pairs", "dot", "constant", "phase",
               "phase-const", "first divergence"))
    print(header)
    print("-" * len(header))
    for report in reports:
        modal_dot = report.modal_dot_offset()
        modal_phase = modal_value(report.phase_histogram)
        divergence = report.first_divergence()
        if divergence is None:
            first = "none"
        elif divergence.kind == "ares-only":
            first = "ares-only %s (%s)" % (
                format_event(divergence.ares, dots_per_line),
                divergence.detail,
            )
        elif divergence.kind == "unko-only":
            first = "unko-only %s (%s)" % (
                format_event(divergence.unko, dots_per_line),
                divergence.detail,
            )
        else:
            first = "%s vs %s (%s)" % (
                format_event(divergence.unko, dots_per_line),
                format_event(divergence.ares, dots_per_line),
                divergence.detail,
            )
        print("%-*s  %6d  %8s  %-8s  %-8s  %-8s  %s" % (
            width,
            report.name,
            len(report.pairs),
            "%+d" % modal_dot if modal_dot is not None else "-",
            "yes" if report.offset_is_constant() else "no",
            "%+d" % modal_phase if modal_phase is not None else "-",
            "yes" if report.phase_is_constant() else "no",
            first,
        ))


def print_details(reports, dots_per_line):
    for report in reports:
        if not report.pairs and not report.divergences:
            continue
        print()
        print("%s: %d pairs, %d divergence(s)" % (
            report.name, len(report.pairs), len(report.divergences)))
        print("  dot offset histogram:   %s" %
              (format_histogram(report.dot_histogram) or "-"))
        print("  phase offset histogram: %s" %
              (format_histogram(report.phase_histogram) or "-"))
        dot_count, dot_value = report.stable_prefix()
        phase_count, phase_value = report.stable_phase_prefix()
        print("  stable dot prefix:      %d pair(s) at %s" % (
            dot_count,
            "%+d" % dot_value if dot_value is not None else "-",
        ))
        print("  stable phase prefix:    %d pair(s) at %s" % (
            phase_count,
            "%+d" % phase_value if phase_value is not None else "-",
        ))
        divergence = report.first_divergence()
        if divergence is not None:
            if divergence.kind == "ares-only":
                print("  first divergence: ares-only %s" %
                      format_event(divergence.ares, dots_per_line))
            elif divergence.kind == "unko-only":
                print("  first divergence: unko-only %s" %
                      format_event(divergence.unko, dots_per_line))
            else:
                print("  first divergence: unko %s vs ares %s" % (
                    format_event(divergence.unko, dots_per_line),
                    format_event(divergence.ares, dots_per_line)))
            print("    %s" % divergence.detail)


def main(argv=None):
    parser = argparse.ArgumentParser(
        description="Compare unko and ares PPU dot event logs.")
    parser.add_argument("unko", help="unko UNKO_PPU_EVENT_LOG file")
    parser.add_argument("ares", help="ares ARES_PPU_EVENT_LOG file")
    parser.add_argument("--classes",
                        help="comma-separated event names to compare")
    parser.add_argument("--frame-offset", type=int,
                        help="unko frame minus ares frame (default: detect)")
    parser.add_argument("--window", type=int, default=DEFAULT_WINDOW,
                        help="maximum dot distance for a pair (default %d)"
                        % DEFAULT_WINDOW)
    parser.add_argument("--resync", type=int, default=DEFAULT_RESYNC,
                        help="events to skip while resyncing (default %d)"
                        % DEFAULT_RESYNC)
    parser.add_argument("--dots-per-line", type=int,
                        default=DEFAULT_DOTS_PER_LINE)
    parser.add_argument("--dots-per-cycle", type=int,
                        default=DEFAULT_DOTS_PER_CYCLE)
    args = parser.parse_args(argv)

    try:
        with open(args.unko, "r", encoding="utf-8") as handle:
            unko = parse_log(handle.read())
        with open(args.ares, "r", encoding="utf-8") as handle:
            ares = parse_log(handle.read())
    except (OSError, TraceFormatError) as error:
        print("dot_phase_diff: %s" % error, file=sys.stderr)
        return 2

    classes = None
    if args.classes:
        classes = [name.strip() for name in args.classes.split(",")
                   if name.strip()]
        if not classes:
            print("dot_phase_diff: --classes is empty", file=sys.stderr)
            return 2

    frame_offset = args.frame_offset
    if frame_offset is None:
        frame_offset = detect_frame_offset(unko, ares)

    print("unko: %d events, frames %d..%d" % (
        len(unko), min(event.frame for event in unko),
        max(event.frame for event in unko)))
    print("ares: %d events, frames %d..%d" % (
        len(ares), min(event.frame for event in ares),
        max(event.frame for event in ares)))
    print("frame offset: unko = ares %+d" % frame_offset)

    reports = build_reports(unko, ares, frame_offset, args.window,
                            args.resync, args.dots_per_line,
                            args.dots_per_cycle, classes)
    print()
    print_report(reports, args.dots_per_line)
    print_details(reports, args.dots_per_line)

    divergent = any(report.first_divergence() is not None or
                    not report.offset_is_constant()
                    for report in reports)
    if divergent:
        print()
        print("verdict: offset is not constant or the streams diverge")
        return 1
    print()
    print("verdict: every class has one constant dot offset")
    return 0


if __name__ == "__main__":
    sys.exit(main())
