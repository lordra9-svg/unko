#!/usr/bin/env python3
"""Baseline the unko/ares CPU-PPU interleave for one NES title.

Runs both engines on the same ROM with the per-instruction, per-cycle and PPU
event traces enabled, then reports the first divergence as

    (cpu_cycle, PC, PPU dot/event, instruction class)

together with the instruction drift and the per-event-class phase table. This
is the stage-1 deliverable of the phase-class fix plan
(docs/plans/phase-class-fix-plan.md): it records the current interleave so the
stage-2 scheduler has a repeatable before/after measurement.

The configurations are the shipped stepper, the off-by-default phase-locked
model and the Route A stage-2 ares timeline (UNKO_CPU_PPU_INTERLEAVE=ares):

    phase_baseline.py ROM --frames 60 --config default
    phase_baseline.py ROM --frames 60 --config phase-locked
    phase_baseline.py ROM --frames 60 --config ares
    phase_baseline.py ROM --frames 60 --config ownership

Both engines write the same trace formats (see the README in this directory).
The tool only measures; it never changes emulator state or the default path.

Exit status: 0 when the engines are identical, 1 when a divergence was found,
2 for malformed input or a failed engine run.
"""

import argparse
import os
import subprocess
import sys
from dataclasses import dataclass

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

import cpu_cycle_diff
import cycle_trace_diff
import dot_phase_diff
import normalised_cycle_diff

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
DEFAULT_UNKO = os.path.join(ROOT, "target", "release", "unko")
DEFAULT_CAPTURE = os.path.join(ROOT, "tools", "snes-oracle", "ares-capture.sh")

#: The phase-locked stepper is opt-in; the default stepper is the shipped path.
CONFIGS = {
    "default": {},
    "phase-locked": {
        "UNKO_PPU_STEPPING": "phase-locked",
        "UNKO_PPU_ORIGIN_SHIFT": "-1",
    },
    # Route A stage 2: the ares-style timeline. The switch fixes the access
    # origin itself, so no UNKO_PPU_ORIGIN_SHIFT is passed.
    "ares": {"UNKO_CPU_PPU_INTERLEAVE": "ares"},
    # Route A stage 3: the per-dot ownership model. A skipped dot costs no
    # master time, so the CPU/PPU phase follows ares' thread synchronization
    # instead of a cumulative 3-dot-per-cycle schedule.
    "ownership": {"UNKO_CPU_PPU_OWNERSHIP": "ares"},
}

DOTS_PER_LINE = 341
DOTS_PER_CYCLE = 3


class RunError(RuntimeError):
    """An engine run failed or produced an unreadable trace."""


def frame_offset_from_labels(unko_events, ares_events):
    """unko frame minus ares frame for the same physical frame.

    The engines have a documented label offset: unko's completed-frame counter
    is one ahead of ares' because the reset sequence finishes the power-on
    frame before unko starts tracing. Deriving the offset from the first labels
    is robust even when a per-frame heartbeat event is missing on one side
    (Dynamite Bowl clears the vblank hold from a $2002 read at the set dot, so
    ares does not log vblank_set every frame).
    """
    if not unko_events or not ares_events:
        raise ValueError("cannot derive a frame offset from an empty event log")
    return min(event.frame for event in unko_events) - min(
        event.frame for event in ares_events
    )


def trim_to_shared_frames(unko_events, ares_events, frame_offset, edge=1):
    """Trim both streams to the frames that ran to completion on both sides.

    ares runs frames 0..N for --frames N while unko traces 1..N (the same
    physical frames after the label offset), so the extra ares tail and the
    reset frame are run-length artefacts. One frame is dropped at each edge;
    the first divergence from the CPU traces still covers the whole run.
    Returns (unko, ares).
    """
    lowest = min(event.frame for event in unko_events) + edge
    highest = max(event.frame for event in unko_events) - edge
    if highest < lowest:
        raise ValueError("too few frames to trim %d edge frame(s)" % edge)
    unko = [event for event in unko_events if lowest <= event.frame <= highest]
    ares = [
        event
        for event in ares_events
        if lowest - frame_offset <= event.frame <= highest - frame_offset
    ]
    return unko, ares


#: Events that can explain a CPU divergence, most specific first. Per-scanline
#: samples (vsample, spriteline) are diagnostic context, not causes.
EVENT_PRIORITY = {
    "nmi_assert": 0,
    "read2002": 1,
    "vblank_set": 2,
    "vblank_clear": 3,
    "nmi_release": 4,
    "odd_skip": 5,
    "oamdma": 6,
}


def nearest_event(events, cycle, priority=None):
    """Return (event, delta) for the event closest to cycle.

    Only classes in priority are considered when it is given; that keeps a
    per-scanline vsample from masking the NMI or $2002 event at the same dot.
    Ties go to the earlier event (delta <= 0). Returns (None, None) when no
    candidate exists.
    """
    if priority is not None:
        events = [event for event in events if event.event in priority]
    if not events:
        return None, None
    rank = priority or {}
    return min(
        ((event, event.cycle - cycle) for event in events),
        key=lambda item: (abs(item[1]), rank.get(item[0].event, 99), item[1] > 0),
    )


def events_near(events, cycle, window=8, limit=2, priority=None):
    """The most relevant events within window cycles of cycle.

    More than one event can sit around a divergence (vblank_set then
    nmi_assert), and picking only the closest hides the pairing.  Ordered by
    distance, then by EVENT_PRIORITY so the NMI/$2002 event comes first.
    """
    rank = priority or {}
    candidates = [
        event
        for event in events
        if (priority is None or event.event in priority)
        and abs(event.cycle - cycle) <= window
    ]
    candidates.sort(key=lambda event: (abs(event.cycle - cycle), rank.get(event.event, 99)))
    return candidates[:limit]


def instruction_summary(ares, unko):
    """Align the per-instruction traces and describe the first PC divergence."""
    aligned = cycle_trace_diff.align(ares, unko)
    if not aligned:
        raise RunError("the instruction traces share no indices")
    position = cycle_trace_diff.first_divergence(aligned)
    differing = sum(1 for entry in aligned if entry[3] != entry[4])
    samples = cycle_trace_diff.drift_samples(aligned)
    steps = cycle_trace_diff.step_changes(samples)
    summary = {
        "aligned": len(aligned),
        "differing": differing,
        "final_drift": aligned[-1][1] - aligned[-1][2],
        "drift_steps": len(steps),
        "first": None,
    }
    if position is not None:
        index, ares_cycle, unko_cycle, ares_pc, unko_pc = aligned[position]
        summary["first"] = {
            "index": index,
            "ares_cycle": ares_cycle,
            "unko_cycle": unko_cycle,
            "ares_pc": ares_pc,
            "unko_pc": unko_pc,
        }
    return summary


def cycle_summary(ares, unko):
    """Classify the per-cycle traces with the normalised differ."""
    return normalised_cycle_diff.analyse(ares, unko)


def event_phase_rows(unko_events, ares_events, frame_offset=None, until_cycle=None):
    """Per-class dot/phase offsets after removing the whole-frame run skew.

    Returns (rows, frame_offset). A class present on only one side is marked
    comparable=False: its absence is a logging convention (ares' spriteline is
    diagnostic-only) and must not be reported as an emulation divergence.
    Classes whose offsets are not constant are returned with constant=False and
    no first-divergence claim is made.
    """
    if frame_offset is None:
        frame_offset = frame_offset_from_labels(unko_events, ares_events)
    if until_cycle is not None:
        unko_events = [event for event in unko_events if event.cycle < until_cycle]
        ares_events = [event for event in ares_events if event.cycle < until_cycle]
        if not unko_events or not ares_events:
            return [], frame_offset
    try:
        unko_events, ares_events = trim_to_shared_frames(
            unko_events, ares_events, frame_offset
        )
    except ValueError:
        # A divergence in the first traced frame leaves too little prefix to
        # trim an edge frame from; measure the one frame that is there.
        unko_events, ares_events = trim_to_shared_frames(
            unko_events, ares_events, frame_offset, edge=0
        )
    reports = dot_phase_diff.build_reports(
        unko_events,
        ares_events,
        frame_offset,
        dot_phase_diff.DEFAULT_WINDOW,
        dot_phase_diff.DEFAULT_RESYNC,
        DOTS_PER_LINE,
        DOTS_PER_CYCLE,
    )
    rows = []
    for report in reports:
        unko_count = sum(1 for event in unko_events if event.event == report.name)
        ares_count = sum(1 for event in ares_events if event.event == report.name)
        divergence = report.first_divergence()
        rows.append(
            {
                "class": report.name,
                "pairs": len(report.pairs),
                "unko_events": unko_count,
                "ares_events": ares_count,
                "comparable": unko_count > 0 and ares_count > 0,
                "dot": report.modal_dot_offset(),
                "dot_constant": report.offset_is_constant(),
                "phase": dot_phase_diff.modal_value(report.phase_histogram),
                "phase_constant": report.phase_is_constant(),
                "first_divergence": divergence if report.pairs else None,
                "unpaired": len(report.divergences),
                "first_unpaired": (
                    report.divergences[0] if report.divergences else None
                ),
            }
        )
    return rows, frame_offset


@dataclass
class RunFiles:
    unko_inst: str
    unko_cycles: str
    unko_events: str
    ares_inst: str
    ares_cycles: str
    ares_events: str


def run_engines(rom, frames, outdir, config, unko, capture):
    """Run both engines with every trace enabled and return the file paths."""
    if config not in CONFIGS:
        raise RunError("unknown configuration %r" % config)
    os.makedirs(outdir, exist_ok=True)
    files = RunFiles(
        unko_inst=os.path.join(outdir, "unko-%s.inst" % config),
        unko_cycles=os.path.join(outdir, "unko-%s.cycles" % config),
        unko_events=os.path.join(outdir, "unko-%s.events" % config),
        ares_inst=os.path.join(outdir, "ares.inst"),
        ares_cycles=os.path.join(outdir, "ares.cycles"),
        ares_events=os.path.join(outdir, "ares.events"),
    )
    # unko opens UNKO_PPU_EVENT_LOG in append mode, so a rerun into the same
    # directory would concatenate two runs. Clear every trace first.
    for path in (
        files.unko_inst,
        files.unko_cycles,
        files.unko_events,
        files.ares_inst,
        files.ares_cycles,
        files.ares_events,
    ):
        if os.path.exists(path):
            os.remove(path)

    unko_env = os.environ.copy()
    unko_env.update(CONFIGS[config])
    unko_env["UNKO_PPU_EVENT_LOG"] = files.unko_events
    unko_env["UNKO_CPU_CYCLE_TRACE"] = files.unko_cycles
    _call(
        [
            unko,
            "trace",
            rom,
            "--frames",
            str(frames),
            "--no-state",
            "--cycle-trace",
            files.unko_inst,
        ],
        unko_env,
        "unko",
    )

    ares_env = os.environ.copy()
    ares_env["ARES_SYSTEM"] = "Famicom"
    ares_env["ARES_CYCLE_TRACE"] = files.ares_inst
    ares_env["ARES_CPU_CYCLE_TRACE"] = files.ares_cycles
    ares_env["ARES_PPU_EVENT_LOG"] = files.ares_events
    _call(
        [capture, rom, str(frames), os.path.join(outdir, "ares-capture")],
        ares_env,
        "ares",
    )
    return files


def _call(command, env, label):
    try:
        completed = subprocess.run(
            command,
            env=env,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            text=True,
        )
    except OSError as error:
        raise RunError("%s: %s" % (label, error))
    if completed.returncode != 0:
        tail = "\n".join(completed.stdout.splitlines()[-5:])
        raise RunError(
            "%s exited %d%s"
            % (label, completed.returncode, ":\n" + tail if tail else "")
        )


def load_run(files):
    return {
        "unko_inst": cycle_trace_diff.parse_trace(_read(files.unko_inst)),
        "unko_cycles": cpu_cycle_diff.parse_trace(_read(files.unko_cycles)),
        "unko_events": dot_phase_diff.parse_log(_read(files.unko_events)),
        "ares_inst": cycle_trace_diff.parse_trace(_read(files.ares_inst)),
        "ares_cycles": cpu_cycle_diff.parse_trace(_read(files.ares_cycles)),
        "ares_events": dot_phase_diff.parse_log(_read(files.ares_events)),
    }


def _read(path):
    try:
        with open(path, "r", encoding="utf-8", errors="strict") as handle:
            return handle.read()
    except OSError as error:
        raise RunError("%s: %s" % (path, error))


def format_events(events):
    return ", ".join(describe_event(event) for event in events) or "-"


def describe_event(event):
    if event is None:
        return "-"
    reason = " reason=%s" % event.reason if event.reason else ""
    return "%s f=%d y=%d x=%d c=%d%s" % (
        event.event,
        event.frame,
        event.scanline,
        event.dot,
        event.cycle,
        reason,
    )


def report(traces):
    """Assemble the measurement from parsed traces."""
    instructions = instruction_summary(traces["ares_inst"], traces["unko_inst"])
    cycles = cycle_summary(traces["ares_cycles"], traces["unko_cycles"])
    first = cycles["first"]
    rows, frame_offset = event_phase_rows(
        traces["unko_events"],
        traces["ares_events"],
        until_cycle=first.cycle if first is not None else None,
    )
    if first is not None:
        unko_events = events_near(
            traces["unko_events"], first.cycle, window=8, priority=EVENT_PRIORITY
        )
        ares_events = events_near(
            traces["ares_events"], first.cycle, window=8, priority=EVENT_PRIORITY
        )
    else:
        unko_events = ares_events = []
    return {
        "instructions": instructions,
        "cycles": cycles,
        "event_rows": rows,
        "frame_offset": frame_offset,
        "unko_events": unko_events,
        "ares_events": ares_events,
        "event_prefix": first.cycle if first is not None else None,
    }


def format_report(name, config, frames, result):
    lines = []
    lines.append("== %s -- %s -- %d frames ==" % (name, config, frames))
    first = result["cycles"]["first"]
    if first is None:
        lines.append("first divergence: none (per-cycle streams identical)")
    else:
        ares = first.ares
        unko = first.unko
        lines.append(
            "first divergence: cpu_cycle %d | %s" % (first.cycle, first.kind)
        )
        lines.append(
            "  PC: ares %04X opcode %02X | unko %04X opcode %02X"
            % (ares.pc, ares.opcode, unko.pc, unko.opcode)
        )
        lines.append(
            "  PPU events within +/-8 cycles: unko [%s] | ares [%s]"
            % (
                format_events(result["unko_events"]),
                format_events(result["ares_events"]),
            )
        )
    instruction = result["instructions"]
    if instruction["first"] is None:
        lines.append(
            "instructions: PC streams identical over %d instructions"
            % instruction["aligned"]
        )
    else:
        div = instruction["first"]
        lines.append(
            "first instruction PC divergence: index %d, ares cycle %d PC %04X, "
            "unko cycle %d PC %04X"
            % (
                div["index"],
                div["ares_cycle"],
                div["ares_pc"],
                div["unko_cycle"],
                div["unko_pc"],
            )
        )
    lines.append(
        "instruction drift: %d differing PC(s) of %d; final %+d; %d step change(s)"
        % (
            instruction["differing"],
            instruction["aligned"],
            instruction["final_drift"],
            instruction["drift_steps"],
        )
    )
    cycles = result["cycles"]
    lines.append(
        "per-cycle: same %d, dummy-read %d, real %d, masked %d, offset %+d"
        % (
            cycles["same"],
            cycles["dummy"],
            cycles["real"],
            cycles["masked"],
            cycles["offset"],
        )
    )
    if result["event_prefix"] is not None:
        scope = "prefix before cpu_cycle %d" % result["event_prefix"]
    else:
        scope = "whole run"
    lines.append(
        "event phase (unko - ares), %s, frame offset unko = ares %+d:"
        % (scope, result["frame_offset"])
    )
    lines.append(
        "  %-13s %7s %8s %-9s %6s %-9s  %s"
        % (
            "class",
            "pairs",
            "dot",
            "constant",
            "phase",
            "phase-const",
            "first divergence",
        )
    )
    for row in result["event_rows"]:
        if not row["comparable"]:
            note = "unko-only class" if row["ares_events"] == 0 else "ares-only class"
            note += " (%d event(s), not comparable)" % max(
                row["unko_events"], row["ares_events"]
            )
        elif not row["dot_constant"] or not row["phase_constant"]:
            note = "offset not constant; no first-divergence claim"
        elif row["unpaired"]:
            divergence = row["first_unpaired"]
            event = divergence.unko or divergence.ares
            note = "constant; %d unpaired event(s), first %s f=%s" % (
                row["unpaired"],
                divergence.kind,
                "%d" % event.frame if event is not None else "-",
            )
        else:
            note = "none"
        dot = "%+d" % row["dot"] if row["dot"] is not None else "-"
        phase = "%+d" % row["phase"] if row["phase"] is not None else "-"
        lines.append(
            "  %-13s %7d %8s %-9s %6s %-9s  %s"
            % (
                row["class"],
                row["pairs"],
                dot,
                "yes" if row["dot_constant"] else "no",
                phase,
                "yes" if row["phase_constant"] else "no",
                note,
            )
        )
    return lines


def main(argv=None):
    parser = argparse.ArgumentParser(
        description="Baseline the unko/ares CPU-PPU interleave for one title.",
        formatter_class=argparse.RawDescriptionHelpFormatter,
    )
    parser.add_argument("rom", help="NES ROM to run")
    parser.add_argument("--frames", type=int, default=60, help="frames to run (default 60)")
    parser.add_argument(
        "--config",
        choices=sorted(CONFIGS),
        default="default",
        help="unko stepper configuration (default: default)",
    )
    parser.add_argument("--out", default=None, help="directory for traces")
    parser.add_argument("--unko", default=DEFAULT_UNKO, help="unko binary")
    parser.add_argument("--capture", default=DEFAULT_CAPTURE, help="ares capture script")
    parser.add_argument("--name", default=None, help="label for the report")
    args = parser.parse_args(argv)

    if args.frames < 1:
        parser.error("--frames must be at least 1")
    if not os.path.exists(args.rom):
        print("error: no such ROM: %s" % args.rom, file=sys.stderr)
        return 2
    outdir = args.out or os.path.join(
        os.environ.get("TMPDIR", "/tmp"),
        "phase-baseline",
        os.path.splitext(os.path.basename(args.rom))[0],
        args.config,
    )
    try:
        files = run_engines(
            args.rom, args.frames, outdir, args.config, args.unko, args.capture
        )
        traces = load_run(files)
        result = report(traces)
    except (
        RunError,
        cycle_trace_diff.TraceFormatError,
        cpu_cycle_diff.TraceFormatError,
        dot_phase_diff.TraceFormatError,
    ) as error:
        print("error: %s" % error, file=sys.stderr)
        return 2

    name = args.name or os.path.basename(args.rom)
    print("\n".join(format_report(name, args.config, args.frames, result)))
    return 0 if result["cycles"]["first"] is None else 1


if __name__ == "__main__":
    sys.exit(main())
