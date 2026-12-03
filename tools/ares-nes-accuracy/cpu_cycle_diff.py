#!/usr/bin/env python3
"""Compare per-cycle CPU traces from unko and ares.

Both engines write one ASCII line per CPU cycle, with no padding::

    <cpu_cycle> <addr:04X> <rw> <data:02X> <opcode:02X> <pc:04X>

* ``cpu_cycle`` - cumulative CPU cycles since reset, starting at 1 for the
  first cycle after the reset vector is fetched (same origin on both sides).
* ``addr`` - the address on the CPU bus this cycle.
* ``rw`` - ``R`` or ``W``.
* ``data`` - the byte read, or the byte written.
* ``opcode`` - the opcode of the instruction in progress (the byte fetched by
  its first cycle); ``00`` for an interrupt sequence, which fetches none.
* ``pc`` - the PC at the start of that instruction, not the post-instruction
  PC.

Records are aligned strictly by ``cpu_cycle``: there is no sequence alignment
and no index alignment, so a missing cycle is a divergence rather than a shift.
The first divergence is reported with eight cycles of context on each side.

Usage::

    cpu_cycle_diff.py [options] ARES UNKO

``ARES`` and ``UNKO`` are the trace files. ``--from-cycle``/``--to-cycle``
restrict the compared range; ``--max-report`` caps the number of divergence
blocks printed (the exit status still reflects every divergence in range).

Exit status: 0 identical in range, 1 divergent, 2 malformed input.
"""

import argparse
import sys
from dataclasses import dataclass
from typing import Optional

HEX_DIGITS = set("0123456789abcdefABCDEF")
CONTEXT = 8
FIELDS = ("addr", "rw", "data", "opcode", "pc")


class TraceFormatError(ValueError):
    """A trace line does not match the documented six-column format."""


@dataclass(frozen=True)
class Record:
    addr: int
    rw: str
    data: int
    opcode: int
    pc: int

    def columns(self):
        return (self.addr, self.rw, self.data, self.opcode, self.pc)


@dataclass(frozen=True)
class Divergence:
    cycle: int
    left: Optional[Record]
    right: Optional[Record]
    fields: tuple


def parse_hex(text, digits, what, lineno):
    if len(text) != digits or any(ch not in HEX_DIGITS for ch in text):
        raise TraceFormatError(
            "line %d: %s must be %d hex digits, got %r"
            % (lineno, what, digits, text)
        )
    return int(text, 16)


def parse_trace(text):
    """Parse a trace into ``{cpu_cycle: Record}``.

    Blank lines are ignored. Cycles must be strictly increasing; a duplicate or
    out-of-order cycle is malformed because the streams can no longer be
    aligned by ``cpu_cycle``.
    """
    records = {}
    previous = 0
    for lineno, raw in enumerate(text.splitlines(), 1):
        line = raw.strip()
        if not line:
            continue
        fields = line.split()
        if len(fields) != 6:
            raise TraceFormatError(
                "line %d: expected 6 fields, got %d (%r)"
                % (lineno, len(fields), line)
            )
        cycle_text, addr_text, rw_text, data_text, opcode_text, pc_text = fields
        if not cycle_text.isdigit():
            raise TraceFormatError(
                "line %d: cpu_cycle must be a decimal integer, got %r"
                % (lineno, cycle_text)
            )
        cycle = int(cycle_text, 10)
        if cycle < 1:
            raise TraceFormatError(
                "line %d: cpu_cycle must be at least 1, got %d" % (lineno, cycle)
            )
        if cycle <= previous:
            raise TraceFormatError(
                "line %d: cpu_cycle %d is not greater than %d"
                % (lineno, cycle, previous)
            )
        previous = cycle
        rw = rw_text.upper()
        if rw not in ("R", "W"):
            raise TraceFormatError(
                "line %d: rw must be R or W, got %r" % (lineno, rw_text)
            )
        records[cycle] = Record(
            addr=parse_hex(addr_text, 4, "addr", lineno),
            rw=rw,
            data=parse_hex(data_text, 2, "data", lineno),
            opcode=parse_hex(opcode_text, 2, "opcode", lineno),
            pc=parse_hex(pc_text, 4, "pc", lineno),
        )
    if not records:
        raise TraceFormatError("trace is empty")
    return records


def compare(left, right, from_cycle=None, to_cycle=None, ignore_data=False):
    """Return the divergences in ``[from_cycle, to_cycle]`` in cycle order.

    A cycle present on only one side is a divergence with the synthetic field
    name ``missing``. ``ignore_data`` drops the ``data`` column from the
    comparison (the context block still prints it).
    """
    cycles = sorted(set(left) | set(right))
    if from_cycle is not None:
        cycles = [cycle for cycle in cycles if cycle >= from_cycle]
    if to_cycle is not None:
        cycles = [cycle for cycle in cycles if cycle <= to_cycle]
    divergences = []
    for cycle in cycles:
        ares = left.get(cycle)
        unko = right.get(cycle)
        if ares is None or unko is None:
            divergences.append(Divergence(cycle, ares, unko, ("missing",)))
            continue
        differing = []
        for name, ares_value, unko_value in zip(FIELDS, ares.columns(), unko.columns()):
            if name == "data" and ignore_data:
                continue
            if ares_value != unko_value:
                differing.append(name)
        if differing:
            divergences.append(Divergence(cycle, ares, unko, tuple(differing)))
    return divergences


def format_record(record):
    if record is None:
        return "<missing>"
    return "%04X %s %02X %02X %04X" % (
        record.addr, record.rw, record.data, record.opcode, record.pc
    )


def describe_divergence(divergence):
    ares = divergence.left
    unko = divergence.right
    if ares is None or unko is None:
        side = "ares" if ares is None else "unko"
        return "missing cycle (%s has no record)" % side
    parts = []
    for name, ares_value, unko_value in zip(FIELDS, ares.columns(), unko.columns()):
        if name not in divergence.fields:
            continue
        if name == "addr":
            parts.append("addr (ares %04X, unko %04X)" % (ares_value, unko_value))
        elif name == "pc":
            parts.append("pc (ares %04X, unko %04X)" % (ares_value, unko_value))
        elif name == "data":
            parts.append("data (ares %02X, unko %02X)" % (ares_value, unko_value))
        elif name == "opcode":
            parts.append("opcode (ares %02X, unko %02X)" % (ares_value, unko_value))
        else:
            parts.append("%s (ares %s, unko %s)" % (name, ares_value, unko_value))
    return ", ".join(parts)


def format_divergence(divergence, left, right, index, total, context=CONTEXT):
    lines = []
    label = "first divergence" if index == 1 else "divergence %d" % index
    lines.append("%s at cpu_cycle %d" % (label, divergence.cycle))
    lines.append("  differing: %s" % describe_divergence(divergence))
    lines.append("context:")
    lines.append("  %-10s %-25s %-25s" % ("cpu_cycle", "ares", "unko"))
    start = max(1, divergence.cycle - context)
    stop = divergence.cycle + context
    for cycle in range(start, stop + 1):
        marker = "  <" if cycle == divergence.cycle else ""
        lines.append(
            "  %-10d %-25s %-25s%s"
            % (cycle, format_record(left.get(cycle)),
               format_record(right.get(cycle)), marker)
        )
    return lines


def main(argv=None):
    parser = argparse.ArgumentParser(
        description=__doc__,
        formatter_class=argparse.RawDescriptionHelpFormatter,
    )
    parser.add_argument("ares", help="ares per-cycle CPU trace")
    parser.add_argument("unko", help="unko per-cycle CPU trace")
    parser.add_argument("--from-cycle", type=int, default=None,
                        help="ignore cycles below this cpu_cycle")
    parser.add_argument("--to-cycle", type=int, default=None,
                        help="ignore cycles above this cpu_cycle")
    parser.add_argument("--max-report", type=int, default=3,
                        help="maximum number of divergence blocks to print")
    parser.add_argument("--ignore-data", action="store_true",
                        help="do not treat a differing data column as a divergence")
    args = parser.parse_args(argv)

    if args.max_report < 1:
        parser.error("--max-report must be at least 1")
    if (args.from_cycle is not None and args.to_cycle is not None
            and args.from_cycle > args.to_cycle):
        parser.error("--from-cycle must not exceed --to-cycle")

    try:
        with open(args.ares, "r", encoding="utf-8", errors="strict") as handle:
            left = parse_trace(handle.read())
        with open(args.unko, "r", encoding="utf-8", errors="strict") as handle:
            right = parse_trace(handle.read())
    except (OSError, UnicodeDecodeError) as error:
        print("error: %s" % error, file=sys.stderr)
        return 2
    except TraceFormatError as error:
        print("malformed trace: %s" % error, file=sys.stderr)
        return 2

    divergences = compare(
        left, right, args.from_cycle, args.to_cycle, args.ignore_data
    )
    if not divergences:
        cycles = sorted(set(left) | set(right))
        if args.from_cycle is not None:
            cycles = [cycle for cycle in cycles if cycle >= args.from_cycle]
        if args.to_cycle is not None:
            cycles = [cycle for cycle in cycles if cycle <= args.to_cycle]
        if not cycles:
            print("no cycles in range")
        else:
            print("identical over %d cycles (%d..%d)"
                  % (len(cycles), cycles[0], cycles[-1]))
        return 0

    shown = min(len(divergences), args.max_report)
    for position, divergence in enumerate(divergences[:shown], 1):
        for line in format_divergence(
                divergence, left, right, position, len(divergences)):
            print(line)
        if position != shown:
            print()
    if len(divergences) > shown:
        print("... %d more divergence(s) not shown (--max-report %d)"
              % (len(divergences) - shown, args.max_report))
    print("divergences in range: %d" % len(divergences))
    return 1


if __name__ == "__main__":
    sys.exit(main())