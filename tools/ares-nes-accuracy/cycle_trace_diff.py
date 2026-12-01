#!/usr/bin/env python3
"""Compare per-instruction CPU cycle traces from unko and ares.

Both engines write one line per executed instruction:

    <instruction_index> <cpu_cycle> <PC hex 4>

`cpu_cycle` is the cumulative CPU cycle count since reset at the start of the
instruction.  The index aligns the two streams, so a PC difference marks the
first instruction the engines disagree on and the cycle delta at that point
(`ares_cycle - unko_cycle`) says whether that is timing drift or a lost cycle.

Usage:
    cycle_trace_diff.py first <ares> <unko> [--from-index N] [--max-lines N]
    cycle_trace_diff.py drift <ares> <unko> [--from-index N] [--max-lines N]

Exit status: 0 when the PC streams are identical and the drift is zero,
1 when they differ, 2 when a trace is malformed.
"""

import argparse
import sys

HEX_DIGITS = set("0123456789abcdefABCDEF")


class TraceFormatError(ValueError):
    """A trace line does not match the documented format."""


def parse_trace(text):
    """Parse a trace into a list of (instruction_index, cpu_cycle, pc)."""
    entries = []
    previous = None
    for line_number, raw in enumerate(text.splitlines(), 1):
        line = raw.strip()
        if not line:
            continue
        fields = line.split()
        if len(fields) != 3:
            raise TraceFormatError(
                "line %d: expected 3 fields, got %d" % (line_number, len(fields))
            )
        index_text, cycle_text, pc_text = fields
        try:
            index = int(index_text, 10)
            cycle = int(cycle_text, 10)
        except ValueError:
            raise TraceFormatError("line %d: index and cycle must be decimal" % line_number)
        if index < 0 or cycle < 0:
            raise TraceFormatError("line %d: index and cycle must be non-negative" % line_number)
        if len(pc_text) != 4 or any(ch not in HEX_DIGITS for ch in pc_text):
            raise TraceFormatError("line %d: PC must be 4 hex digits" % line_number)
        pc = int(pc_text, 16)
        if previous is not None and index <= previous:
            raise TraceFormatError(
                "line %d: instruction index %d is not greater than %d"
                % (line_number, index, previous)
            )
        previous = index
        entries.append((index, cycle, pc))
    if not entries:
        raise TraceFormatError("trace is empty")
    return entries


def align(ares, unko, from_index=0, max_lines=None):
    """Align two parsed traces on instruction_index.

    Returns a list of (index, ares_cycle, unko_cycle, ares_pc, unko_pc) for
    every index present in both traces at or after `from_index`, capped at
    `max_lines` entries.  Indices present in only one trace are skipped.
    """
    ares_by_index = {index: (cycle, pc) for index, cycle, pc in ares}
    unko_by_index = {index: (cycle, pc) for index, cycle, pc in unko}
    shared = sorted(set(ares_by_index) & set(unko_by_index))
    aligned = []
    for index in shared:
        if index < from_index:
            continue
        ares_cycle, ares_pc = ares_by_index[index]
        unko_cycle, unko_pc = unko_by_index[index]
        aligned.append((index, ares_cycle, unko_cycle, ares_pc, unko_pc))
        if max_lines is not None and len(aligned) >= max_lines:
            break
    return aligned


def first_divergence(aligned):
    """Return the position of the first entry whose PC differs, or None."""
    for position, (_, _, _, ares_pc, unko_pc) in enumerate(aligned):
        if ares_pc != unko_pc:
            return position
    return None


def drift_samples(aligned, step=1000):
    """Sample the cumulative drift (ares - unko) every `step` aligned entries.

    The first entry is always sampled so a trace shorter than `step` still
    reports its starting drift.
    """
    samples = []
    for position, (index, ares_cycle, unko_cycle, _, _) in enumerate(aligned):
        if position % step == 0:
            samples.append((index, ares_cycle - unko_cycle))
    return samples


def step_changes(samples):
    """Return (index, change) for each sample where drift changed.

    A constant drift (including a constant non-zero offset) has no step
    changes; a single jump in the drift is one step.
    """
    changes = []
    for position in range(1, len(samples)):
        index, drift = samples[position]
        previous_drift = samples[position - 1][1]
        if drift != previous_drift:
            changes.append((index, drift - previous_drift))
    return changes


def format_first(aligned, context=3):
    position = first_divergence(aligned)
    if position is None:
        final = aligned[-1][1] - aligned[-1][2]
        return (
            ["PC streams identical over %d instructions" % len(aligned),
             "final drift (ares - unko): %+d" % final],
            final == 0,
        )

    lines = []
    index, ares_cycle, unko_cycle, ares_pc, unko_pc = aligned[position]
    delta = ares_cycle - unko_cycle
    lines.append("first PC divergence at instruction %d" % index)
    lines.append("  ares: cycle=%d PC=%04X" % (ares_cycle, ares_pc))
    lines.append("  unko: cycle=%d PC=%04X" % (unko_cycle, unko_pc))
    lines.append("  cycle delta at divergence (ares - unko): %+d" % delta)
    lines.append("context:")
    lines.append("  %-10s %-12s %-12s %-8s %-5s %-5s" %
                 ("index", "ares_cycle", "unko_cycle", "delta", "ares", "unko"))
    start = max(0, position - context)
    end = min(len(aligned), position + context + 1)
    for entry in aligned[start:end]:
        entry_index, entry_ares, entry_unko, entry_ares_pc, entry_unko_pc = entry
        marker = " <" if entry_index == index else ""
        lines.append("  %-10d %-12d %-12d %+-8d %-5s %-5s%s" % (
            entry_index, entry_ares, entry_unko, entry_ares - entry_unko,
            "%04X" % entry_ares_pc, "%04X" % entry_unko_pc, marker,
        ))
    final = aligned[-1][1] - aligned[-1][2]
    lines.append("final drift (ares - unko): %+d" % final)
    return lines, False


def format_drift(aligned, step=1000):
    samples = drift_samples(aligned, step)
    changes = step_changes(samples)
    lines = ["cumulative drift (ares - unko), sampled every %d instructions:" % step]
    for index, drift in samples:
        lines.append("  instruction %-10d drift %+d" % (index, drift))
    lines.append("step changes: %d" % len(changes))
    for index, change in changes:
        lines.append("  step at instruction %d: %+d" % (index, change))
    identical = first_divergence(aligned) is None
    final = aligned[-1][1] - aligned[-1][2]
    zero = all(drift == 0 for _, drift in samples)
    return lines, identical and zero and final == 0


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__,
                                     formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("mode", choices=("first", "drift"))
    parser.add_argument("ares", help="ares cycle trace")
    parser.add_argument("unko", help="unko cycle trace")
    parser.add_argument("--from-index", type=int, default=0,
                        help="ignore instructions below this index")
    parser.add_argument("--max-lines", type=int, default=None,
                        help="cap the number of aligned instructions compared")
    args = parser.parse_args(argv)

    try:
        with open(args.ares, "r", encoding="utf-8", errors="strict") as handle:
            ares = parse_trace(handle.read())
        with open(args.unko, "r", encoding="utf-8", errors="strict") as handle:
            unko = parse_trace(handle.read())
    except (OSError, UnicodeDecodeError) as error:
        print("error: %s" % error, file=sys.stderr)
        return 2
    except TraceFormatError as error:
        print("malformed trace: %s" % error, file=sys.stderr)
        return 2

    aligned = align(ares, unko, args.from_index, args.max_lines)
    if not aligned:
        print("no shared instruction indices at or after %d" % args.from_index,
              file=sys.stderr)
        return 1

    if args.mode == "first":
        lines, ok = format_first(aligned)
    else:
        lines, ok = format_drift(aligned)
    print("\n".join(lines))
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
