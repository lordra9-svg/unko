#!/usr/bin/env python3
"""Scheduler-conformance NROM suite (Route A stage 3 target).

The phase-class rows (Dynamite Bowl, Snake Rattle n Roll, Iron Tank, BTTF,
Street Fighter 2010) are decided by the CPU/PPU interleave, not by the PPU
event dots alone.  The vblank probes in this directory measure *when* the flag
and the NMI edge appear; they do not measure *which instruction boundary
observes the NMI* or what a poll read sees at that boundary.  This suite is the
purpose-built target for that behaviour.

Design: one ROM per subtest
----------------------------
The suite is split into independent ROMs rather than one ROM with a test index
in '$0300'.  Each subtest needs its own reset, PPU/mapper setup and timing
anchor (sprite-0, CHR-RAM, DMA), so a dispatcher would only add a second source
of phase perturbation and a shared failure mode.  One ROM per subtest keeps the
anchor and the result block isolated and lets the runner build only what it can
read out.  The common signature layout ($0300..) still lets one decoder read
every measured subtest.

Subtest 1 (poll tick / NMI ownership) - measured
------------------------------------------------
The main program is a chain of 64 frame stubs.  Every frame is re-anchored on
the vblank NMI, so no slot-length budget has to be exact:

  * the NMI handler records the interrupted PC (read from the stack), the Y
    remaining in the poll loop, the $2002 byte at handler entry and the last
    poll read, then discards the interrupted loop (SP reset) and jumps to the
    next frame;
  * the next frame stub delays D(phase, parity), enables the NMI, runs a
    one-CPU-cycle ladder and JSRs a shared poll loop

        poll: LDA $2002
              STA seen
              DEY
              BNE poll
              RTS

    If the poll read cleared the vblank flag before the dot-2 NMI evaluation,
    the NMI never asserts; the loop returns and the stub records the suppressed
    case.  That is the synthesised Dynamite Bowl / Snake behaviour.

Two consecutive frames use the same ladder phase and opposite frame parity
(index = 2*phase + parity), so each phase gets an A/B pair.  The parity term in
the delay keeps the two-frame total at 59,561 CPU cycles; the remaining
fractional frame offset gives the 1-dot residue the 3-dot CPU grid cannot.
64 measurements are stored at '$0300..$047F' and painted as two 8x8 grids.

Subtests 2..6
-------------
2 (flag window) reuses the tight probe unchanged (a signature, not a new
measurement).  3 (sprite-0 hit), 4 (odd-frame skip), 5 (DMA stall) and 6
(mid-frame CHR-RAM switch) are scaffolded: their IDs, result layout and
resolution are defined here and in SUBTESTS, but they are marked pending until
they are implemented.  See docs/plans/phase-class-fix-plan.md.

No third-party code is used.  The 6502 is hand-assembled with the assembler and
exact-delay helpers from 'gen-vblank-probe-tight-rom.py'; the tight probe is not
modified.
"""

from __future__ import annotations

import importlib.util
import struct
import sys
from dataclasses import dataclass
from pathlib import Path

_HERE = Path(__file__).resolve().parent
_SPEC = importlib.util.spec_from_file_location(
    "gen_vblank_probe_tight_rom", _HERE / "gen-vblank-probe-tight-rom.py")
tight = importlib.util.module_from_spec(_SPEC)
_SPEC.loader.exec_module(tight)

Assembler = tight.Assembler
PALETTE = tight.PALETTE

EVEN_FRAME_DOTS = tight.EVEN_FRAME_DOTS
ODD_FRAME_DOTS = tight.ODD_FRAME_DOTS
SUPERFRAME_DOTS = tight.SUPERFRAME_DOTS
SET_DOT = tight.SET_DOT
NMI_DOT = tight.NMI_DOT

# ---------------------------------------------------------------------------
# Suite identity / signature layout.

SUITE_MAGIC = b"CFNS"          # conformance, NES, scheduler

STATUS = 0x0300                # 64 bytes, handler $2002 read (bit 7 = flag)
FIRED = 0x0340                 # 64 bytes, 1 when the NMI was taken
YREM = 0x0380                  # 64 bytes, Y at NMI entry (0xFF = not fired)
PCLO = 0x03C0                  # 64 bytes, interrupted PC low
PCHI = 0x0400                  # 64 bytes, interrupted PC high
SEEN = 0x0440                  # 64 bytes, last poll read before the boundary
HEADER = 0x0200                # 16 bytes, suite header

NPHASES = 32
NFRAMES = NPHASES * 2          # one A/B pair per phase
NITER = 64                     # poll iterations per frame

# Zero page scratch.
ZP_SEEN = 0x10
ZP_ENTRY_SP = 0x11
ZP_STATUS_TMP = 0x12
ZP_SEEN_TMP = 0x13
ZP_PCLO_TMP = 0x14
ZP_PCHI_TMP = 0x15
ZP_YREM_TMP = 0x16
ZP_RESULT_INDEX = 0x17
ZP_ANCHORED = 0x18
ZP_INDEX = 0x19
ZP_PTR = 0x1A

# Poll loop + RTS: 9 cycles per body (LDA 4, STA zp 3, DEY 2), 3 for a taken
# BNE, 2 for the last, then RTS 6.  Y is loaded with NITER so the loop runs
# NITER times (DEY to zero is the exit, so the body executes with Y=NITER..1).
LOOP_CYCLES = 9 * NITER + 3 * (NITER - 1) + 2 + 6

# Measurement-handler cost from the interrupt entry to RTI, inclusive.  The
# handler saves A/X/Y, records the boundary, and returns to the poll loop so
# the loop always completes; that makes the frame budget independent of where
# the NMI lands.  Verified by disassembling the emitted bytes: 135 body cycles
# plus the 7-cycle interrupt entry.
HANDLER_TOTAL = 142

# Measured correction to the steady-state frame budget.  The NMI can be taken
# at the NMI-enable instruction (the flag was already set) or inside the loop;
# in both cases the handler's cost is inside the T->T+1 interval, but the
# emitted stub also pays the JSR/RTS and the post.  The first ares run showed
# the frame interval 197 cycles too long; subtracting it locks the window.
BUDGET_ADJUST = 197

# The fired path runs the handler inside the loop; the suppressed path pads by
# the same amount after it, so both reach next_frame at the same cycle.
SUPPRESSED_PAD = HANDLER_TOTAL - 26

# loop+RTS (773) + disable (6) + LDA fired (5) + taken BNE (3) + handler (142)
# + JMP next_frame (3).
STEADY_CYCLES = LOOP_CYCLES + 6 + 5 + 3 + HANDLER_TOTAL + 3

# One frame in CPU cycles.  The A/B pair differs by one cycle so the two-frame
# total is the exact 59,561 cycles; the PPU's fractional frame supplies the
# 1-dot residue.
ONE_FRAME = 29780

# Frame 0 is entered from the anchor (not from next_frame), so it carries the
# anchor-to-frame offset; centre its loop on frame 1's vblank set.
FIRST_DELAY = ONE_FRAME - 384 - 33


@dataclass(frozen=True)
class Subtest:
    id: int
    name: str
    status: str               # 'measured' | 'reused' | 'pending'
    resolution: str
    covers: str
    cannot: str
    tables: tuple = ()


SUBTESTS = (
    Subtest(
        1, "poll-tick", "measured",
        "1 CPU cycle = 3 dots; the A/B frame pair adds the 1-dot residue, so the "
        "NMI boundary is localised to 1-3 dots depending on where it falls.",
        "which poll-loop instruction observes the NMI, the $2002 value at that "
        "boundary, and whether a poll read suppressed the NMI (Dynamite "
        "Bowl/Snake).",
        "the unobservable dot between two consecutive CPU samples; the exact "
        "PPU dot of the NMI edge (that is subtest 2 / Route B).",
        (("status", STATUS, 64), ("fired", FIRED, 64), ("yrem", YREM, 64),
         ("pclo", PCLO, 64), ("pchi", PCHI, 64), ("seen", SEEN, 64)),
    ),
    Subtest(
        2, "flag-window", "reused",
        "3 dots per phase step; the tight probe's A/B residues narrow the set "
        "to 2 dots and the clear to 1 dot in ares/Mesen.",
        "the vblank set and pre-render clear dots, via the existing tight probe "
        "(gen-vblank-probe-tight-rom.py).",
        "the NMI ownership question; it only reads $2002 with NMI disabled.",
        (("status", 0x0300, 64), ("ladder", 0x03C0, 64)),
    ),
    Subtest(
        3, "sprite0-hit", "pending",
        "1 CPU cycle = 3 dots; a poll ladder around the hit dot, first hit and "
        "clear recorded.",
        "sprite-0 hit dot as seen by a $2002 poll (bit 6).",
        "precise hit dot below the CPU grid; needs the renderer's fetch phase.",
    ),
    Subtest(
        4, "odd-frame-skip", "pending",
        "1-dot parity between alternate frames, measured as the CPU-cycle "
        "distance between two successive flag sets.",
        "the pre-render dot skip and its frame parity.",
        "absolute dot of the skip; only the 3-dot CPU distance is visible.",
    ),
    Subtest(
        5, "dma-stall", "pending",
        "16-bit CPU-cycle counter; the OAM/DMC stall is an exact cycle count.",
        "cycles stolen by an OAM/DMC DMA triggered at a timed dot.",
        "which dot within the DMA the stall begins; only the total is visible.",
    ),
    Subtest(
        6, "chr-ram-switch", "pending",
        "rendered pixels; the signature is an engine frame, not a cycle count.",
        "fetch timing of a CHR-RAM write during rendering (needs a CHR-RAM "
        "board variant; NROM has CHR-ROM).",
        "mapper-register behaviour; the suite is NROM and tests fetch timing "
        "only.",
    ),
)


def subtest(index: int) -> Subtest:
    for entry in SUBTESTS:
        if entry.id == index:
            return entry
    raise KeyError(index)


# ---------------------------------------------------------------------------
# Plan.

def phase_of(index: int) -> int:
    return index >> 1


def parity_of(index: int) -> int:
    return index & 1


def ladder_extra(phase: int) -> int:
    return phase - tight.ladder_cost(phase)


def frame_delay(index: int) -> int:
    """Exact delay from the next-frame dispatch (or anchor) to the poll enable."""
    if index == 0:
        return FIRST_DELAY
    return (ONE_FRAME - STEADY_CYCLES - BUDGET_ADJUST
            + ladder_extra(phase_of(index)) + parity_of(index))


def build_plan() -> dict:
    delays = [frame_delay(index) for index in range(NFRAMES)]
    assert all(d >= 12 for d in delays), min(delays)
    assert all(tight.find_delay(d) is not None for d in delays)
    return {'delays': delays, 'steady_cycles': STEADY_CYCLES,
            'loop_cycles': LOOP_CYCLES, 'handler_total': HANDLER_TOTAL}


# ---------------------------------------------------------------------------
# Emitters.

def _zero_page_clear(asm: Assembler, base: int, count: int, tag: str) -> None:
    asm.emit(0xA9, 0x00)                      # LDA #$00
    asm.emit(0xA2, 0x00)                      # LDX #$00
    loop = tag + "_loop"
    asm.label(loop)
    asm.emit(0x9D); asm.word(base)            # STA base,X
    asm.emit(0xE8)                            # INX
    asm.emit(0xE0, count & 0xFF)              # CPX #count
    asm.branch(0xD0, loop)                    # BNE loop


def _emit_handler(asm: Assembler) -> None:
    """Anchor on the first NMI, then record and return to the poll loop.

    The handler returns with RTI so the loop always completes; the frame stub
    pads the suppressed path by HANDLER_TOTAL, keeping the frame budget
    independent of where the NMI lands.
    """
    asm.label('nmi')
    asm.emit(0x48)                            # PHA
    asm.emit(0xA5, ZP_ANCHORED)               # LDA anchored
    asm.branch(0xD0, 'measure')               # BNE measure
    asm.emit(0xA9, 0x01)                      # LDA #$01
    asm.emit(0x85, ZP_ANCHORED)               # STA anchored
    asm.emit(0xA9, 0x00)                      # LDA #$00
    asm.emit(0x8D, 0x00, 0x20)                # STA $2000 (NMI off)
    asm.emit(0x68)                            # PLA
    asm.emit(0x40)                            # RTI

    asm.label('measure')
    asm.emit(0xBA)                            # TSX
    asm.emit(0x86, ZP_ENTRY_SP)               # STX entry_sp
    asm.emit(0x84, ZP_YREM_TMP)               # STY yrem_tmp
    asm.emit(0x8A)                            # TXA (A = entry_sp)
    asm.emit(0x48)                            # PHA (save entry_sp)
    asm.emit(0x98)                            # TYA
    asm.emit(0x48)                            # PHA (save Y)
    asm.emit(0xAD, 0x02, 0x20)                # LDA $2002  <- boundary read
    asm.emit(0x85, ZP_STATUS_TMP)             # STA status_tmp
    asm.emit(0xA5, ZP_SEEN)                   # LDA seen
    asm.emit(0x85, ZP_SEEN_TMP)               # STA seen_tmp
    asm.emit(0xA6, ZP_ENTRY_SP)               # LDX entry_sp
    asm.emit(0xBD, 0x03, 0x01)                # LDA $0103,X (PCL)
    asm.emit(0x85, ZP_PCLO_TMP)               # STA pclo_tmp
    asm.emit(0xBD, 0x04, 0x01)                # LDA $0104,X (PCH)
    asm.emit(0x85, ZP_PCHI_TMP)               # STA pchi_tmp
    asm.emit(0xA6, ZP_RESULT_INDEX)           # LDX result_index
    asm.emit(0xA5, ZP_STATUS_TMP)             # LDA status_tmp
    asm.emit(0x9D); asm.word(STATUS)          # STA status,X
    asm.emit(0xA9, 0x01)                      # LDA #$01
    asm.emit(0x9D); asm.word(FIRED)           # STA fired,X
    asm.emit(0xA5, ZP_YREM_TMP)               # LDA yrem_tmp
    asm.emit(0x9D); asm.word(YREM)            # STA yrem,X
    asm.emit(0xA5, ZP_PCLO_TMP)               # LDA pclo_tmp
    asm.emit(0x9D); asm.word(PCLO)            # STA pclo,X
    asm.emit(0xA5, ZP_PCHI_TMP)               # LDA pchi_tmp
    asm.emit(0x9D); asm.word(PCHI)            # STA pchi,X
    asm.emit(0xA5, ZP_SEEN_TMP)               # LDA seen_tmp
    asm.emit(0x9D); asm.word(SEEN)            # STA seen,X
    asm.emit(0xA9, 0x00)                      # LDA #$00
    asm.emit(0x8D, 0x00, 0x20)                # STA $2000 (NMI off)
    asm.emit(0x68)                            # PLA (Y)
    asm.emit(0xA8)                            # TAY
    asm.emit(0x68)                            # PLA (entry_sp)
    asm.emit(0xAA)                            # TAX
    asm.emit(0x68)                            # PLA (A)
    asm.emit(0x40)                            # RTI


def _emit_next_frame(asm: Assembler) -> None:
    asm.label('next_frame')
    asm.emit(0xE6, ZP_INDEX)                  # INC index
    asm.emit(0xA5, ZP_INDEX)                  # LDA index
    asm.emit(0xC9, NFRAMES)                   # CMP #NFRAMES
    asm.branch(0xD0, 'dispatch')              # BNE dispatch
    asm.emit(0x4C)                            # JMP paint
    asm.ref_word('paint')
    asm.label('dispatch')
    asm.emit(0xAA)                            # TAX
    asm.emit(0xBD); asm.ref_word('frame_lo')  # LDA frame_lo,X
    asm.emit(0x85, ZP_PTR)                    # STA ptr
    asm.emit(0xBD); asm.ref_word('frame_hi')  # LDA frame_hi,X
    asm.emit(0x85, ZP_PTR + 1)                # STA ptr+1
    asm.emit(0x6C, ZP_PTR, 0x00)              # JMP (ptr)


def _emit_poll(asm: Assembler) -> None:
    asm.label('poll')
    asm.emit(0xAD, 0x02, 0x20)                # LDA $2002
    asm.emit(0x85, ZP_SEEN)                   # STA seen
    asm.emit(0x88)                            # DEY
    asm.branch(0xD0, 'poll')                  # BNE poll
    asm.emit(0x60)                            # RTS


def _emit_frame(asm: Assembler, index: int) -> None:
    phase = phase_of(index)
    asm.label(f'frame_{index}')
    tight.emit_exact_delay(asm, frame_delay(index), f'e{index}')
    asm.emit(0xA2, index)                     # LDX #index
    asm.emit(0x86, ZP_RESULT_INDEX)           # STX result_index
    asm.emit(0xA0, NITER)                     # LDY #NITER (NITER iterations)
    asm.emit(0xA9, 0x80, 0x8D, 0x00, 0x20)    # LDA #$80; STA $2000
    tight.emit_ladder(asm, phase)
    asm.emit(0x20); asm.ref_word('poll')      # JSR poll
    asm.emit(0xA9, 0x00, 0x8D, 0x00, 0x20)    # LDA #$00; STA $2000 (NMI off)
    at_after = f'f{index}_after'
    asm.emit(0xBD); asm.word(FIRED)           # LDA fired,X
    asm.branch(0xD0, at_after)                # BNE after (handler recorded it)
    # Suppressed: no NMI.  Pad by the handler cost so the frame budget matches
    # the fired path (the handler returns to the loop there).
    asm.emit(0xA5, ZP_SEEN)                   # LDA seen
    asm.emit(0x9D); asm.word(STATUS)          # STA status,X
    asm.emit(0xA9, 0xFF)                      # LDA #$FF
    asm.emit(0x9D); asm.word(YREM)            # STA yrem,X
    asm.emit(0xA9, 0x00)                      # LDA #$00
    asm.emit(0x9D); asm.word(PCLO)            # STA pclo,X
    asm.emit(0x9D); asm.word(PCHI)            # STA pchi,X
    tight.emit_exact_delay(asm, SUPPRESSED_PAD, f'p{index}')
    asm.label(at_after)
    asm.emit(0x4C)                            # JMP next_frame
    asm.ref_word('next_frame')


def build_poll_tick() -> bytes:
    plan = build_plan()
    asm = Assembler(0xC000)

    # ---- reset ----------------------------------------------------------
    asm.label('reset')
    asm.emit(0x78, 0xD8)                      # SEI; CLD
    asm.emit(0xA2, 0xFF, 0x9A)                # LDX #$FF; TXS
    asm.emit(0xA9, 0x00)                      # LDA #$00
    asm.emit(0x8D, 0x00, 0x20)                # STA $2000
    asm.emit(0x8D, 0x01, 0x20)                # STA $2001
    asm.emit(0x8D, 0x03, 0x20)                # STA $2003
    asm.emit(0x8D, 0x04, 0x20)                # STA $2004
    asm.emit(0x85, ZP_ANCHORED)               # STA anchored
    asm.emit(0x85, ZP_SEEN)                   # STA seen
    asm.emit(0x85, ZP_INDEX)                  # STA index

    # Header.
    for offset, value in enumerate(SUITE_MAGIC):
        asm.emit(0xA9, value, 0x8D); asm.word(HEADER + offset)
    asm.emit(0xA9, 1, 0x8D); asm.word(HEADER + 4)   # subtest id
    asm.emit(0xA9, 1, 0x8D); asm.word(HEADER + 5)   # version
    asm.emit(0xA9, 3, 0x8D); asm.word(HEADER + 6)   # dots per CPU cycle
    asm.emit(0xA9, NFRAMES, 0x8D); asm.word(HEADER + 7)

    # Clear $0300..$047F.
    _zero_page_clear(asm, 0x0300, 0x100, "clr0300")
    _zero_page_clear(asm, 0x0400, 0x80, "clr0400")

    # OAM: park all 64 sprites off-screen.
    asm.emit(0x8D, 0x03, 0x20)                # STA $2003
    asm.emit(0xA9, 0xFF)                      # LDA #$FF
    asm.emit(0xA2, 0x00)                      # LDX #$00
    asm.label('clearoam')
    asm.emit(0x8D, 0x04, 0x20)                # STA $2004
    asm.emit(0xE8)                            # INX
    asm.branch(0xD0, 'clearoam')

    # Nametable 0 = tile 0.
    asm.emit(0xA9, 0x20, 0x8D, 0x06, 0x20)    # LDA #$20; STA $2006
    asm.emit(0xA9, 0x00, 0x8D, 0x06, 0x20)    # LDA #$00; STA $2006
    asm.emit(0xA0, 0x04, 0xA2, 0x00)          # LDY #$04; LDX #$00
    asm.label('fill')
    asm.emit(0x8D, 0x07, 0x20)                # STA $2007
    asm.emit(0xCA)                            # DEX
    asm.branch(0xD0, 'fill')
    asm.emit(0x88)                            # DEY
    asm.branch(0xD0, 'fill')

    # Palette.
    asm.emit(0xA9, 0x3F, 0x8D, 0x06, 0x20)    # LDA #$3F; STA $2006
    asm.emit(0xA9, 0x00, 0x8D, 0x06, 0x20)    # LDA #$00; STA $2006
    for colour in PALETTE:
        asm.emit(0xA9, colour, 0x8D, 0x07, 0x20)

    # Clear any pending flag, enable rendering and the NMI.
    asm.emit(0x2C, 0x02, 0x20)                # BIT $2002
    asm.emit(0xA9, 0x80, 0x8D, 0x00, 0x20)    # LDA #$80; STA $2000
    asm.emit(0xA9, 0x0A, 0x8D, 0x01, 0x20)    # LDA #$0A; STA $2001

    asm.label('wait_anchor')
    asm.emit(0xA5, ZP_ANCHORED)               # LDA anchored
    asm.branch(0xF0, 'wait_anchor')           # BEQ wait_anchor
    asm.emit(0x4C)                            # JMP frame_0
    asm.ref_word('frame_0')

    # ---- handler / chain ------------------------------------------------
    _emit_handler(asm)
    _emit_next_frame(asm)
    _emit_poll(asm)
    poll = asm.labels['poll']

    frame_addrs = []
    for index in range(NFRAMES):
        frame_addrs.append(asm.pc())
        _emit_frame(asm, index)

    # ---- paint ----------------------------------------------------------
    asm.label('paint')
    asm.emit(0xA9, 0x00)                      # LDA #$00
    asm.emit(0x8D, 0x00, 0x20)                # STA $2000
    asm.emit(0x8D, 0x01, 0x20)                # STA $2001
    asm.emit(0xA9, 0x3F, 0x8D, 0x06, 0x20)    # LDA #$3F; STA $2006
    asm.emit(0xA9, 0x00, 0x8D, 0x06, 0x20)    # LDA #$00; STA $2006
    for colour in PALETTE:
        asm.emit(0xA9, colour, 0x8D, 0x07, 0x20)

    for label, table, row, mask in (('status', STATUS, 8, 0x80),
                                    ('fired', FIRED, 17, 0x01)):
        asm.emit(0xA2, 0x00)                  # LDX #$00
        paint = label + '_paint'
        asm.label(paint)
        asm.emit(0xBD); asm.ref_word(label + '_hi')   # LDA hi,X
        asm.emit(0x8D, 0x06, 0x20)            # STA $2006
        asm.emit(0xBD); asm.ref_word(label + '_lo')   # LDA lo,X
        asm.emit(0x8D, 0x06, 0x20)            # STA $2006
        asm.emit(0xBD); asm.word(table)       # LDA table,X
        asm.emit(0x29, mask)                  # AND mask
        if mask == 0x80:
            for _ in range(7):
                asm.emit(0x4A)                # LSR A -> 0/1
        asm.emit(0x8D, 0x07, 0x20)            # STA $2007
        asm.emit(0xE8)                        # INX
        asm.emit(0xE0, 64)                    # CPX #64
        asm.branch(0xD0, paint)

    # Restore the scroll origin before rendering is re-enabled.
    asm.emit(0xA9, 0x20, 0x8D, 0x06, 0x20)    # LDA #$20; STA $2006
    asm.emit(0xA9, 0x00, 0x8D, 0x06, 0x20)    # LDA #$00; STA $2006
    asm.emit(0xA9, 0x00, 0x8D, 0x05, 0x20)    # LDA #$00; STA $2005
    asm.emit(0x8D, 0x05, 0x20)                # STA $2005
    asm.emit(0xA9, 0x80, 0x8D, 0x00, 0x20)    # LDA #$80; STA $2000
    asm.emit(0xA9, 0x0A, 0x8D, 0x01, 0x20)    # LDA #$0A; STA $2001
    asm.label('halt')
    asm.emit(0x4C)                            # JMP halt
    asm.ref_word('halt')

    # Nametable address tables.
    for label, row in (('status', 8), ('fired', 17)):
        lo, hi = tight.base.screen_addresses(row)
        asm.label(label + '_lo')
        asm.code.extend(lo)
        asm.label(label + '_hi')
        asm.code.extend(hi)

    # Frame dispatch table.
    asm.label('frame_lo')
    asm.code.extend(bytes(a & 0xFF for a in frame_addrs))
    asm.label('frame_hi')
    asm.code.extend(bytes((a >> 8) & 0xFF for a in frame_addrs))

    code = asm.finish()
    assert len(code) <= 0x4000, len(code)

    globals()['POLL_INSTRUCTIONS'] = (poll, poll + 3, poll + 5, poll + 6,
                                      poll + 8)
    globals()['LAST_PLAN'] = plan
    globals()['FRAME_ADDRS'] = frame_addrs

    prg = bytearray(b'\x00' * 0x4000)
    prg[:len(code)] = code
    prg[0x3FFA:0x3FFC] = struct.pack('<H', asm.labels['nmi'])
    prg[0x3FFC:0x3FFE] = struct.pack('<H', asm.labels['reset'])
    prg[0x3FFE:0x4000] = struct.pack('<H', asm.labels['nmi'])

    chr_rom = bytearray(0x2000)
    for tile in range(4):
        plane0 = 0xFF if tile & 1 else 0x00
        plane1 = 0xFF if tile & 2 else 0x00
        for row in range(8):
            chr_rom[tile * 16 + row] = plane0
            chr_rom[tile * 16 + 8 + row] = plane1

    header = b'NES\x1a' + bytes([1, 1, 0x00, 0x00]) + bytes(8)
    return header + bytes(prg) + bytes(chr_rom)


def build(subtest_id: int) -> bytes:
    if subtest_id == 1:
        return build_poll_tick()
    if subtest_id == 2:
        return tight.build('set')
    raise NotImplementedError(f"subtest {subtest_id} is not implemented yet")


def main(argv=None) -> int:
    argv = list(sys.argv[1:] if argv is None else argv)
    if not argv:
        print("usage: gen-scheduler-conformance-rom.py <subtest-id> <out.nes>",
              file=sys.stderr)
        return 2
    subtest_id = int(argv[0])
    out = argv[1] if len(argv) > 1 else f'conformance-{subtest_id}.nes'
    data = build(subtest_id)
    with open(out, 'wb') as fp:
        fp.write(data)
    print(f'wrote {out} ({len(data)} bytes, subtest {subtest_id})')
    return 0


if __name__ == '__main__':
    raise SystemExit(main())
