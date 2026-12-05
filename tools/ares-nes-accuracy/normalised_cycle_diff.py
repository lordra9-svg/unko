#!/usr/bin/env python3
"""Compare per-cycle CPU traces after normalising known engine conventions.

Both engines write the six-column trace described by cpu_cycle_diff.py::

    <cpu_cycle> <addr:04X> <rw> <data:02X> <opcode:02X> <pc:04X>

Raw traces cannot be compared cycle-for-cycle because three conventions are
known to differ between ares and unko:

1. Cycle origin.  unko's CpuCycleTrace::begin_cycle stores
   cycle_count - base_cycle, so its cycle numbers are base-relative.  The
   offset against ares is not assumed here: determine_offset() searches a
   window of -64..+64 cycles and picks the constant offset that maximises
   exact agreement of (addr, rw, data) over the first 20000 aligned cycle
   pairs, starting at the beginning of the traces.  Scoring only the head of
   the stream stops a structural difference later in the run (a different
   trace length, a heavier dummy-read stream) from outvoting the cycles where
   the offset is actually observable.  The chosen offset is reported.  An odd
   offset flips parity, which is why no odd/even argument is made from raw
   cycle numbers anywhere in this tool.
2. $4014 DMA windows.  After a write to $4014 unko logs 513/514 stalled
   cycles at the halted PC with data 00 while ares logs the DMA source reads
   ($0700, $0701 ...).  Same-address data comparisons in that window are
   meaningless, so every cycle within 520 of a $4014 write on either side is
   masked.  This is what produced the retracted America Daitouryou "$C6E8
   mapper" lead: ares returned the opcode byte E6 and unko returned the stall
   logger's 00.
3. Dummy reads and PC conventions.  ares omits some dummy reads that unko
   logs (for example 0000 R 00 during a JSR, where ares logs the stack read),
   and the two engines sometimes log different branch dummy reads (the target
   versus the fall-through).  A cycle is classified dummy-read when both sides
   read within the same instruction (same opcode and PC) at different
   addresses, when one side reads 0000, or when one side reads and the other
   writes the same address (the read-before-write dummy).  A short,
   conservative local resynchronisation absorbs one-cycle shifts in the write
   stream, such as the resumption after a DMA window.

Every remaining cycle is classified same or real.  The first real divergence is
printed with eight cycles of context; --summary prints only the offset, the
counts, the first real divergence cycle and a phase/other verdict.  A real
divergence at a $2002 read with a differing value, or inside an interrupt
sequence (opcode 00), is the known PPU/CPU phase signature and is labelled
phase; anything else is other.

Usage::

    normalised_cycle_diff.py [options] ARES UNKO

Exit status: 0 when no real divergence was found, 1 when one was, 2 for
malformed input or an alignment offset that cannot be determined unambiguously,
3 when the best offset is not supported by a long enough aligned prefix (the
traces are reported unaligned rather than tagged with a spurious divergence).

A divergence is reported only when the chosen offset agrees on at least
MIN_ALIGNED_PREFIX cycles of the scored prefix (when that many were available).
A pair that shares fewer cycles cannot support a constant offset, and calling
its first mismatch a real divergence would turn a misalignment into a defect.
"""

import argparse
import sys
from dataclasses import dataclass

import cpu_cycle_diff

DMA_ADDR = 0x4014
DMA_WINDOW = 520
OFFSET_LIMIT = 64
ALIGN_WINDOW = 20000
MIN_ALIGNED_PREFIX = 1000
CONTEXT = 8
SHIFT_LIMIT = 2
SHIFT_RUN = 2


class AlignmentError(ValueError):
    """The constant cycle offset cannot be determined unambiguously."""


@dataclass(frozen=True)
class Alignment:
    offset: int
    matches: int
    compared: int
    prefix: int


@dataclass(frozen=True)
class Divergence:
    cycle: int
    ares: object
    unko: object
    kind: str


def bus(record):
    """The bus-visible part of a record: (addr, rw, data)."""
    return (record.addr, record.rw, record.data)


def exact(left, right):
    """True when every column matches; used for the alignment and resync."""
    return (left.addr == right.addr and left.rw == right.rw
            and left.data == right.data and left.opcode == right.opcode
            and left.pc == right.pc)


def is_dummy_read(ares, unko):
    """Whether a differing pair is explained by the dummy-read conventions.

    The three accepted shapes are:

    * both sides read inside the same instruction but at different addresses
      (a dummy/steering read such as a branch target versus the fall-through);
    * one side reads 0000 while the other performs the bus access (unko's
      internal-cycle marker against ares' stack or bus read);
    * one side reads and the other writes the same address (ares' dummy
      read-before-write on the stack).
    """
    if ares is None or unko is None:
        return False
    if (ares.rw == "R" and unko.rw == "R"
            and ares.opcode == unko.opcode and ares.pc == unko.pc
            and ares.addr != unko.addr):
        return True
    if (ares.addr == 0) != (unko.addr == 0):
        return True
    if (ares.addr == unko.addr and ares.rw != unko.rw
            and (ares.rw == "R" or unko.rw == "R")):
        return True
    return False


def determine_offset(left, right, window=ALIGN_WINDOW):
    """Find the constant offset with ares_cycle = unko_cycle + offset.

    The score is the number of exact (addr, rw, data) matches over the first
    'window' aligned cycle pairs, starting at the beginning of the traces.
    Comparing only the head of the stream keeps a late structural difference
    (a different trace length, a heavier dummy-read stream) from deciding the
    offset: a shift that only wins by aligning the tail is not an alignment of
    the cycles that can actually be observed.  Ties are broken by the longest
    initial run of matches (a periodic boot loop can make a shifted offset look
    almost as good).  A remaining tie is reported as ambiguous rather than
    guessed.
    """
    if not left or not right:
        raise AlignmentError("cannot align an empty trace")
    candidates = []
    for offset in range(-OFFSET_LIMIT, OFFSET_LIMIT + 1):
        matches = 0
        compared = 0
        prefix = 0
        broken = False
        for cycle in range(min(left), max(left) + 1):
            ares = left.get(cycle)
            unko = right.get(cycle - offset)
            if ares is None or unko is None:
                continue
            compared += 1
            if bus(ares) == bus(unko):
                matches += 1
                if not broken:
                    prefix += 1
            elif not broken:
                broken = True
            if compared >= window:
                break
        if compared:
            candidates.append(Alignment(offset, matches, compared, prefix))
    if not candidates:
        raise AlignmentError("the traces do not overlap after applying any offset")
    candidates.sort(key=lambda item: (-item.matches, -item.prefix,
                                      abs(item.offset), item.offset))
    best = candidates[0]
    tied = [item for item in candidates[1:]
            if item.matches == best.matches and item.prefix == best.prefix]
    if tied:
        names = ", ".join("%+d" % item.offset for item in [best] + tied)
        raise AlignmentError(
            "ambiguous cycle offset: offsets %s produce the same alignment "
            "score (%d matches, prefix %d)" % (names, best.matches, best.prefix)
        )
    return best


def dma_mask(left, right, offset):
    """Cycles within DMA_WINDOW of any $4014 write on either side.

    unko cycles are translated into ares coordinates by offset so one set
    masks both streams consistently.
    """
    masked = set()
    for trace, shift in ((left, 0), (right, offset)):
        for cycle, record in trace.items():
            if record.rw == "W" and record.addr == DMA_ADDR:
                write = cycle + shift
                masked.update(range(write - DMA_WINDOW, write + DMA_WINDOW + 1))
    return masked


def _shift_is_dummy(skipped, other_address):
    """A skipped record that can be absorbed as a one-cycle shift.

    Writes are allowed (the DMA-resumption shift is a write-stream shift), and
    reads are allowed when they are the 0000 marker or read a different address
    than the other side is using for the same cycle.  A same-address read is
    never skipped: that is where a real $2002 data divergence lives.
    """
    for record in skipped:
        if record.rw == "W":
            continue
        if record.addr == 0 or record.addr != other_address:
            continue
        return False
    return True


def _run_matches(ares, unko, i, j, length):
    if i + length > len(ares) or j + length > len(unko):
        return False
    for step in range(length):
        if not exact(ares[i + step][1], unko[j + step][1]):
            return False
    return True


def _resync(ares, unko, i, j):
    """Return the best small (da, du) shift, or None.

    A shift is accepted only when every skipped record is dummy-like and the
    next SHIFT_RUN pairs match exactly.  This absorbs a one-cycle stream shift
    without hiding a same-address data divergence.
    """
    best = None
    for da in range(SHIFT_LIMIT + 1):
        for du in range(SHIFT_LIMIT + 1):
            if da == 0 and du == 0:
                continue
            if i + da >= len(ares) or j + du >= len(unko):
                continue
            skipped_ares = [record for _, record in ares[i:i + da]]
            skipped_unko = [record for _, record in unko[j:j + du]]
            if not skipped_ares and not skipped_unko:
                continue
            if not _shift_is_dummy(skipped_ares, unko[j][1].addr):
                continue
            if not _shift_is_dummy(skipped_unko, ares[i][1].addr):
                continue
            if not _run_matches(ares, unko, i + da, j + du, SHIFT_RUN):
                continue
            key = (da + du, da, du)
            if best is None or key < best[0]:
                best = (key, da, du)
    return None if best is None else (best[1], best[2])


def classify_first(ares, unko):
    """Return phase or other for a real divergence."""
    if ares is None or unko is None:
        return "other"
    if (ares.addr == 0x2002 and unko.addr == 0x2002
            and ares.rw == "R" and unko.rw == "R"
            and ares.data != unko.data):
        return "phase ($2002 data)"
    if ares.opcode == 0 or unko.opcode == 0:
        return "phase (interrupt sequence)"
    return "other"


def analyse(left, right, offset=None, window=ALIGN_WINDOW):
    """Classify the aligned streams and return a result dictionary.

    The walk stops after the first real divergence plus CONTEXT following
    pairs, so the counts describe the clean prefix (and the comparison is fast
    on multi-million-cycle traces).  masked counts every aligned cycle in the
    DMA windows over the whole shared range.
    """
    alignment = determine_offset(left, right, window) if offset is None else Alignment(
        offset, 0, 0, 0)
    offset = alignment.offset
    low = max(min(left), min(right) + offset)
    high = min(max(left), max(right) + offset)
    if high < low:
        raise AlignmentError("the traces do not overlap at offset %+d" % offset)
    masked = dma_mask(left, right, offset)
    masked_count = sum(1 for cycle in range(low, high + 1) if cycle in masked)
    ares = [(cycle, left[cycle]) for cycle in range(low, high + 1)
            if cycle in left and cycle not in masked]
    unko = [(cycle + offset, right[cycle]) for cycle in range(low - offset,
                                                            high - offset + 1)
            if cycle in right and cycle + offset not in masked]

    same = 0
    same_before = 0
    dummy = 0
    real = 0
    first = None
    before = []
    after = []
    i = 0
    j = 0
    while i < len(ares) and j < len(unko):
        ares_cycle, ares_record = ares[i]
        unko_cycle, unko_record = unko[j]
        if exact(ares_record, unko_record):
            same += 1
            if first is None:
                same_before += 1
            entry = (ares_cycle, unko_cycle, ares_record, unko_record)
            if first is not None:
                after.append(entry)
            else:
                before.append(entry)
                before = before[-(CONTEXT + 1):]
            i += 1
            j += 1
            continue
        if is_dummy_read(ares_record, unko_record):
            dummy += 1
            entry = (ares_cycle, unko_cycle, ares_record, unko_record)
            if first is not None:
                after.append(entry)
            else:
                before.append(entry)
                before = before[-(CONTEXT + 1):]
            i += 1
            j += 1
            continue
        shift = _resync(ares, unko, i, j)
        if shift is not None:
            da, du = shift
            dummy += da + du
            i += da
            j += du
            continue
        real += 1
        entry = (ares_cycle, unko_cycle, ares_record, unko_record)
        if first is None:
            first = Divergence(max(ares_cycle, unko_cycle), ares_record,
                               unko_record, classify_first(ares_record, unko_record))
            before.append(entry)
            before = before[-(CONTEXT + 1):]
        else:
            after.append(entry)
        i += 1
        j += 1
        if first is not None and len(after) >= CONTEXT:
            break
    # An offset found over a long prefix is not evidence of an alignment when
    # the prefix itself barely agrees, or when masking and the dummy-read
    # conventions leave no observed exact match before the first mismatch: the
    # mismatch is then more likely a misalignment than a defect.  Only enforce
    # this when the search actually scored a full prefix; short synthetic
    # traces cannot support it.
    checked_prefix = alignment.compared >= MIN_ALIGNED_PREFIX
    weak_offset = checked_prefix and alignment.matches < MIN_ALIGNED_PREFIX
    no_observed_prefix = checked_prefix and same_before == 0
    unaligned = first is not None and (weak_offset or no_observed_prefix)
    return {
        "alignment": alignment,
        "offset": offset,
        "low": low,
        "high": high,
        "masked": masked_count,
        "same": same,
        "same_before": same_before,
        "dummy": dummy,
        "real": real,
        "first": first,
        "before": before,
        "after": after,
        "unaligned": unaligned,
    }


def format_record(record):
    if record is None:
        return "<missing>"
    return "%04X %s %02X %02X %04X" % (
        record.addr, record.rw, record.data, record.opcode, record.pc)


def describe(first):
    ares = first.ares
    unko = first.unko
    parts = []
    if ares is not None and unko is not None:
        if ares.addr != unko.addr:
            parts.append("addr (ares %04X, unko %04X)" % (ares.addr, unko.addr))
        if ares.rw != unko.rw:
            parts.append("rw (ares %s, unko %s)" % (ares.rw, unko.rw))
        if ares.data != unko.data:
            parts.append("data (ares %02X, unko %02X)" % (ares.data, unko.data))
        if ares.opcode != unko.opcode:
            parts.append("opcode (ares %02X, unko %02X)" % (ares.opcode, unko.opcode))
        if ares.pc != unko.pc:
            parts.append("pc (ares %04X, unko %04X)" % (ares.pc, unko.pc))
    return ", ".join(parts) if parts else "no differing column"


def format_result(result, context=CONTEXT):
    lines = []
    unaligned = result.get("unaligned", False)
    if unaligned:
        alignment = result["alignment"]
        lines.append(
            "unaligned: best candidate offset %+d agrees on only %d of %d "
            "scored cycles (need %d); no divergence is reported"
            % (alignment.offset, alignment.matches, alignment.compared,
               MIN_ALIGNED_PREFIX))
    lines.append("offset: %+d (ares_cycle = unko_cycle %+d)"
                 % (result["offset"], result["offset"]))
    lines.append("compared cycles: %d..%d" % (result["low"], result["high"]))
    lines.append("masked: %d (within %d cycles of a $4014 write)"
                 % (result["masked"], DMA_WINDOW))
    lines.append("same: %d" % result["same"])
    lines.append("dummy-read: %d" % result["dummy"])
    lines.append("real: %d" % result["real"])
    first = result["first"]
    if first is None:
        lines.append("no real divergence")
        return lines
    label = "first unmatched pair" if unaligned else "first real divergence"
    lines.append("%s at cpu_cycle %d" % (label, first.cycle))
    lines.append("  ares: %s" % format_record(first.ares))
    lines.append("  unko: %s" % format_record(first.unko))
    lines.append("  differing: %s" % describe(first))
    lines.append("  class: %s" % first.kind)
    lines.append("context:")
    lines.append("  %-10s %-25s %-25s" % ("cpu_cycle", "ares", "unko"))
    for ares_cycle, unko_cycle, ares_record, unko_record in result["before"]:
        marker = "  <" if (ares_record is first.ares and
                           unko_record is first.unko) else ""
        lines.append("  %-10d %-25s %-25s%s" % (
            ares_cycle, format_record(ares_record), format_record(unko_record),
            marker))
    for ares_cycle, unko_cycle, ares_record, unko_record in result["after"]:
        lines.append("  %-10d %-25s %-25s" % (
            ares_cycle, format_record(ares_record), format_record(unko_record)))
    return lines


def format_summary(result):
    first = result["first"]
    prefix = ""
    if result.get("unaligned"):
        alignment = result["alignment"]
        prefix = ("unaligned; best candidate offset %+d agrees on %d of %d "
                  "scored cycles (need %d); "
                  % (alignment.offset, alignment.matches, alignment.compared,
                     MIN_ALIGNED_PREFIX))
    if first is None:
        return (prefix + "offset %+d; masked %d; dummy-read %d; same %d; "
                "real 0; first real none; class clean"
                % (result["offset"], result["masked"], result["dummy"],
                   result["same"]))
    return (prefix + "offset %+d; masked %d; dummy-read %d; same %d; real %d; "
            "first real %d; class %s"
            % (result["offset"], result["masked"], result["dummy"],
               result["same"], result["real"], first.cycle, first.kind))


def main(argv=None):
    parser = argparse.ArgumentParser(
        description=__doc__,
        formatter_class=argparse.RawDescriptionHelpFormatter,
    )
    parser.add_argument("ares", help="ares per-cycle CPU trace")
    parser.add_argument("unko", help="unko per-cycle CPU trace")
    parser.add_argument("--summary", action="store_true",
                        help="print only the classification and first divergence")
    parser.add_argument("--window", type=int, default=ALIGN_WINDOW,
                        help="leading aligned cycle pairs scored when choosing "
                             "the alignment offset")
    parser.add_argument("--context", type=int, default=CONTEXT,
                        help="context cycles printed around the divergence")
    args = parser.parse_args(argv)

    if args.window < 1:
        parser.error("--window must be at least 1")
    if args.context < 0:
        parser.error("--context must not be negative")

    try:
        with open(args.ares, "r", encoding="utf-8", errors="strict") as handle:
            left = cpu_cycle_diff.parse_trace(handle.read())
        with open(args.unko, "r", encoding="utf-8", errors="strict") as handle:
            right = cpu_cycle_diff.parse_trace(handle.read())
    except (OSError, UnicodeDecodeError) as error:
        print("error: %s" % error, file=sys.stderr)
        return 2
    except cpu_cycle_diff.TraceFormatError as error:
        print("malformed trace: %s" % error, file=sys.stderr)
        return 2

    try:
        result = analyse(left, right, window=args.window)
    except AlignmentError as error:
        print("alignment error: %s" % error, file=sys.stderr)
        return 2

    if args.summary:
        print(format_summary(result))
    else:
        for line in format_result(result, args.context):
            print(line)
    if result.get("unaligned"):
        return 3
    return 1 if result["first"] is not None else 0


if __name__ == "__main__":
    sys.exit(main())
