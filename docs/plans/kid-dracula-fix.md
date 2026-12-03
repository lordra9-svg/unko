# Kid Dracula (World) (Castlevania Anniversary Collection) - diagnosis and fix plan

Measured 2026-12-02. Score: **0.000**. Mapper 23 submapper 2 (KONAMI-VRC-4), byte10 0x70, CHR ROM,
128 KiB PRG. ares' database gives it KONAMI-VRC-4 with save.ram 8192 and no character.ram.

## Symptom

unko renders a **single colour, index 9**, for every frame. Index 9 is the CGRAM boot value, i.e. the
power-on backdrop. ares renders 3-4 colours from frame ~20 onward (indices 2, 39, 55, later 32).

    120-frame comparison (every sampled frame differs in all 61,440 pixels)
    f 20  unko [9]            ares [2, 39, 55]
    f 60  unko [9]            ares [2, 39, 55]
    f100  unko [9]            ares [2, 32, 39, 55]

## The state difference

Frame-state comparison (ares record f-1 aligns with unko f):

    f   a_ctrl a_mask a_sp | u_ctrl u_mask u_sp
    5    20     06     F3  |  20     06     F3
   10    8A     1E     F5  |  A0     06     F5
   20    8A     1E     F5  |  A0     06     F3
   60    8A     1E     F5  |  A0     06     F3
  100    8A     1E     F5  |  A0     06     F5

From frame 10 the engines are in different game states. ares holds $2001 = 0x1E (background and
sprites enabled, left column shown) and $2000 = 0x8A. unko holds $2001 = 0x06 (only the left-clip bits,
**rendering disabled**) and $2000 = 0xA0. That is why the frame is pure backdrop: unko's game logic has
left rendering off and chosen a different PPU configuration.

## First divergence

cycle_trace_diff first (12 frames): first PC divergence at **instruction 7,828**, ares cycle=27397
PC=FCA7, unko cycle=27396 PC=FCAC, delta **+1**, re-converging two instructions later. Same signature as
Doraemon (Rev 1): the two engines are one cycle apart on opposite sides of the $2002 poll.

## What has already been tried

The unmerged $2002/NMI timing branch (feat/vbl-timing, 64281d39, md5 f4911eb9) implements ares'
measured flag/NMI dot rule. It moves Kid Dracula's first divergence from instruction 7,828 to 25,065 and
**still scores 0.000**. The vblank race is upstream of the divergence but is not sufficient to fix it.

## Retraction

An earlier pass reported Kid Dracula as 0.000 -> 100.000 under the first Phase C probe. That was a
measurement artefact: the same binary (md5 713fe287, commit c1c3d2df) re-measured today gives **0.000**.
The row was written during an interrupted run at an intermediate build state and must not be cited as
evidence that any Phase C change fixes this title.

## An instrument defect that must be fixed first

The cycle comparator is **not trustworthy across an NMI**. ares' ARES_CYCLE_TRACE probe omits the first
instruction of an NMI handler (observed here and on Castelian: handler-entry cycles match while the
logged addresses differ by exactly one instruction). Because alignment is by instruction index, a
missing handler entry shifts ares by one instruction for the rest of the run, so a "divergence" that
then re-converges may be a probe artefact, and a real divergence can be masked.

Any conclusion drawn from post-NMI cycle-trace comparison for this title - including the
feat/vbl-timing result that "only trace-format differences remain" - is therefore provisional.

## Fix plan

1. **Repair the comparator first.** Make ARES_CYCLE_TRACE log the handler-entry instruction (the PC
   pushed by the interrupt), or normalise away the unmatched entry records on both sides. Re-run
   cycle_trace_diff on Doraemon and Castelian to confirm the comparator still agrees with itself on
   known cases.
2. **Re-run Kid Dracula on feat/vbl-timing with the repaired comparator.** Either the streams are then
   genuinely identical up to a later point - in which case the remaining difference is PPU-side, in the
   frame timing of $2001/$2000 writes - or the true first divergence appears at a PC, which names the
   culprit.
3. **Check the VRC4 WRAM path.** ares allocates 8192 bytes of save.ram for this board, and unko's Vrc
   only exposes $6000-$7FFF when wram_enable is set ($9002/$9003 bit 0). The raw CPU write logs already
   differ in that register early:

       unko  $9000 writes: 00 00 00 00 00 01 01 01 01 01
       ares  $9000 writes: 00 00 00 00 00 00 01 00 01 00

   The logs are not directly comparable (ares records extra bus cycles), so this is a lead, not a
   finding. After the comparator is repaired, check whether the game reads a PRG-RAM value that decides
   its rendering state.
4. **Then** fix whichever mechanism the evidence names, with a fail-before test, and measure the title
   plus the 224-row control set. Do not land a PPU timing change on this title's evidence alone - the
   vbl branch already showed that trading vbl_nmi_disable did not move the score.

## Bottom line

Kid Dracula is not a mapper or VRC4 bug that the current evidence supports, and it is not fixed by the
vblank rule. Its game logic leaves rendering disabled under unko. The next step is not another code
change: it is repairing the NMI-cycle comparator, because with that defect in place the "everything
matches after the fix" conclusion cannot be trusted and the real divergence cannot be located.


## Step 1 done: the comparator is repaired, and the real divergence is NMI acceptance

ARES_CYCLE_TRACE now emits the handler-entry record (ares probe commit ef754096, on
probe/cycle-nmi-entry): when an interrupt is taken, the vector PC is logged with the cycles of the
interrupt sequence folded into it, before the first handler instruction. The reset path is unchanged.

Controlled result on the known titles - no invented divergence:

| title | before the probe fix | after |
|---|---|---|
| Doraemon (Rev 1) | instr 7826, ares 80CF @27397 vs unko 80D4 @27396, +1 | identical |
| Castelian | instr 37045, ares F823 @125427 vs unko C008 @125432, -5 | identical |

Kid Dracula on feat/vbl-timing, before the probe fix: first divergence at 25058 with ares FCFB @86967 vs
unko FCF0 @86962 - which read like a logging offset. After the fix:

    instruction 25058
      ares  PC=FCFA (the NMI vector, $FFFA = FA FC)  cycle=86964
      unko  PC=FCF0                                  cycle=86962

So this is **not** a trace artefact. unko is still executing FCF0 at the moment ares accepts the NMI, and
unko takes the NMI one instruction later (entry FCFA at cycle 86969). Later NMIs whose acceptance agrees
show identical handler-entry cycles (206091 on both), which confirms the new record is faithful.

**Therefore:** Kid Dracula's remaining defect is **NMI-acceptance timing** - the same family as the
$2002/vblank race, one level up: not when the flag becomes visible, but at which instruction boundary
the interrupt is taken. That is the mechanism step 2 was looking for.

Note the vbl timing branch already implements ares' flag/NMI dot rule and still scores 0.000, so the
remaining fix is specifically the interrupt-acceptance boundary (whether an NMI pending at the end of an
instruction is taken before or after the following fetch), not the flag visibility rule. The next
measurement is the CPU's interrupt-poll point around FCF0 in both engines.


## Source-level hypothesis for the NMI-acceptance delay

unko accepts an NMI only when the edge was latched at least one CPU cycle before the instruction's
final poll. In crates/unko-nes/src/cpu.rs:

- sample_cycle (:1067) does prev_latched = nmi_latched, then sets nmi_latched on a rising nmi_line;
- step (:302) services the NMI only if prev_latched is true at the end of the instruction.

So an edge that arrives during the instruction's last sampled cycle is deferred to a later instruction.

ares does not model that deferral at the same point: CPU::main() checks io.interruptPending at the top
of the function and calls interrupt() before the next instruction executes, so any edge pending at an
instruction boundary is taken immediately.

That difference predicts exactly what the trace shows - ares accepts at FCEE (entry FCFA at cycle
86964) while unko runs FCF0 and accepts one instruction later (entry FCFA at 86969). The measured
later-NMI case where both accept together (entry cycle 206091 on both) is consistent with the poll
point only mattering when the edge lands inside the final cycles.

This is a hypothesis, not a proof, and the fix is CPU-wide: changing the poll point affects every title
that polls on the edge. It must be gated by a full revalidation exactly like the work-RAM default, and
it should not be attempted before the Phase C revalidation lands. The confirming measurement is a
per-cycle nmi_latched/prev_latched trace around FCF0 on both engines.


## The NMI-acceptance hypothesis is REFUTED (2026-12-02)

The hypothesis above was tested with a per-cycle trace (UNKO_NMI_TRACE, added on feat/nmi-accept as
5ce6bfe4, diagnostic only) and it is wrong. Recording it because it was written down as the next defect.

unko on main, Kid Dracula, around the acceptance point:

    86951 FCEE 0 0 0 0
    86952 FCEF 0 0 0 0
    86953 FCF0 0 0 0 0
    86954 FCF0 0 0 0 0
    86955 FCF0 1 0 1 0     <- NMI edge, penultimate sampled cycle
    86956 FCF0 1 1 1 1     <- poll cycle; prev_latched already 1
    86957 FCF1 1 1 1 1     <- boundary: NMI serviced
    86965 FCFA 1 1 0 0     <- handler entry

The edge lands on the penultimate cycle, so prev_latched is already true and the NMI is taken at the very
next boundary. ares does exactly the same thing: io.interruptPending is refreshed only in lastCycle(),
which runs before the final memory cycle, so ares also defers an edge that arrives after that snapshot.
prev_latched is the faithful equivalent of ares' lastCycle sample.

The comparator confirms agreement on main: both engines take the interrupt at cycle 86957 and both enter
the handler at 86964. The one-instruction difference seen earlier belongs to feat/vbl-timing, where the
NMI line rises one CPU cycle later because of the PPU dot-phase shift - not to a CPU poll defect.

## What Kid Dracula actually is

With the repaired comparator, the unko/ares PC streams:

- diverge at instruction 7,828 ($2002 vblank poll, ares FCA7@27397 vs unko FCAC@27396);
- re-converge for six instructions (7,828-7,833);
- match again until instruction 16,338;
- then **diverge permanently** (16,338 to the end of the run, about 87,000 divergent records).

So the $2002 race is not a transient wobble on this title: it becomes a permanent split at instruction
16,338. That is the same family as Doraemon (Rev 1), and the state difference follows from it - unko
executes only four $2001 writes in 30 frames (00 06 06 06) and leaves rendering disabled, where ares
writes $2001 every frame and reaches 0x1E.

feat/vbl-timing (ares' flag/NMI dot rule) pushes the first divergence from 7,828 to 25,058 but the frame
state is unchanged (still $2001=0x06 vs 0x1E) and the score stays 0.000.

## Conclusion and realistic cost

There is no small fix for Kid Dracula. It requires the PPU dot alignment to match ares well enough that
the $2002 read returns the same value at the same instruction, which is deep PPU timing work, and the one
branch that tried it measured net-negative (0 improved, 2 regressed, plus vbl_nmi_disable).

The honest options are: leave Kid Dracula at 0.000 as a characterised divergence, or fund the PPU dot
alignment as its own project with a full revalidation gate. A CPU poll change must not be attempted - it
would diverge from ares, not converge.


## The missing $2001/$2000 writes are downstream of the early divergence (2026-12-02)

Chased the concrete symptom: unko performs only four $2001 writes in 30 frames (00 06 06 06) while ares
writes $2001 every frame and reaches 0x1E.

The PPU write logs show the first divergence in the register stream at frame 3-4, around scanline 97-99:

    unko  f=4 y=97  x=191 r=1 d=06   ...   (no further writes until f=6 y=2)
    ares  f=3 y=97  x=183 r=1 d=06
          f=3 y=98  x=193 r=0 d=11   $2000 = 0x11
          f=3 y=98  x=220 r=1 d=11   $2001 = 0x11
          f=3 y=99  x=68  r=0 d=11
          f=3 y=99  x=95  r=1 d=11   ...

So the missing writes are mid-frame $2000/$2001 pairs with value 0x11 (a raster effect) that ares performs
and unko never reaches. Both engines do the identical $2001 = 06 at scanline 97 first.

**It is not a sprite-0 or raster poll.** The $2002 read logs contain no reads at all between scanlines 90
and 105 in either engine, so nothing at that point is gated on reading the status register.

**It is downstream of the early split.** The engines diverge at instruction 7,828 (the $2002 vblank poll),
re-converge briefly, and then split permanently from instruction 16,338 - roughly cycle 57,000, i.e.
before frame 3. By the time of the scanline-97 write the two runs are already in different code, so unko
walks past the routine that issues those $2000/$2001 pairs and falls straight through to the next
frame's vblank.

That closes the "missing write" thread: the writes are a symptom of the state divergence, not an
independent defect, and there is no register-level fix.

## Consequence

Kid Dracula reduces entirely to the early $2002 divergence at instruction 7,828. The phase-alignment
project made the read offset exactly 0 on NTSC and the title still did not move, so even that is not
sufficient - the remaining difference is in what the $2002 read returns or in the CPU-side handling of
the interrupt that follows, not in the PPU dot phase.


## The permanent split at 16,338 is the same $2002 poll, not a new mechanism (2026-12-02)

Followed the objective's fallback: with the $2002 values at the first divergence matching, look at
instruction 16,338 where the streams split for good.

    index   ares            unko
    16330   FCA7 57150      FCA7 57150
    16336   FCA7 57171      FCA7 57171
    16338   FCA7 57178      FCAC 57177
    16340   FCAC 57184      FCB1 57183
    16344   FCB4 57194      FE39 57195

Both engines are polling $2002 at FCA7. At 16,338 ares is still inside the loop (FCA7) while unko has
already left it (FCAC) - the identical signature to instruction 7,828, one cycle earlier on unko's side.

So the "permanent split" is a second instance of the same vblank-poll exit, not a distinct defect. It
becomes permanent because after this exit the game branches into different code and never comes back.

The $2002 values themselves match at the divergence: both read 0x80 at line 241. The only value
differences anywhere are the low five open-bus bits, and they occur at other times (vblank, line 247):
ares returns 0x08 twice and 0x06 five times where unko returns 0x00/0x06 twice. unko composes those bits
from the PPU's own I/O latch; ares appears to use the wider CPU open bus. That is a real modelling
difference worth its own investigation, but it is not what makes the poll exit early, because the
deciding reads at the divergence are 0x80 on both sides.

## Where the title stands

Three hypotheses have now been measured and refuted: NMI acceptance (the CPU poll matches ares exactly),
the PPU dot phase (aligned to 0 on every NTSC read, title unmoved), and the flag/NMI dot rule alone
(net-negative). The concrete remaining difference is the vblank flag's visibility *relative to the poll
instruction* at FCA7, one cycle apart, which neither the phase nor the rule change altered.

That is the same class as Doraemon (Rev 1) and Super Turrican. Until that class is understood, Kid
Dracula should stay characterised at 0.000 rather than accumulate further speculative branches.


## With the phase aligned, the flag transition is identical - the residual is a 1-cycle CPU drift (2026-12-02)

Measured on the aligned-phase binary (feat/ppu-dot, md5 e75e652d) with the read logs on both engines.

Flag transition, unko and ares:

    last  read with bit 7 clear   y=240 x=339   0x00
    first read with bit 7 set     y=241 x=19    0x80

**Identical on both engines**, to the dot. The read cadence is the poll loop itself (LDY $2002 plus
BPL, 7 CPU cycles = 21 dots), and both sample at the same dots.

So the last PPU-side explanation is gone: unko does not make the vblank flag visible earlier. What the
cycle traces show instead is a one-cycle CPU delta that appears at instruction 7,828 and never
disappears:

    index   ares            unko
    7825    27387           27387
    7826    27390           27390
    7827    27394           27394
    7828    27397           27396     <- 1 cycle apart from here on
    ...
    16336   57171           57171
    16338   57178           57177     <- still 1 cycle apart, now enough to flip a poll exit

At 7,828 both engines are at the same PC (a $2002 poll); ares' instruction takes 3 cycles there and
unko's takes 2. That is a CPU-side difference in the poll loop, not a PPU visibility difference, and it
is what later makes unko leave the poll one iteration early at 16,338.

## Status

Four hypotheses have now been measured and refuted for this title: NMI acceptance, PPU dot phase,
flag/NMI dot rule, and flag visibility relative to the poll. The surviving description is a **one-cycle
CPU timing difference at the $2002 poll loop (instruction 7,828)**, whose cause is not yet identified.

That is a different investigation from anything tried so far - it needs a per-cycle instruction trace of
the poll loop on both engines (opcode, operand fetch and branch cycles), not another PPU knob. Kid Dracula
stays characterised at 0.000 until that is done.


## Bus-level trace corrects the "1-cycle CPU drift" reading (2026-12-02)

Traced the poll loop at bus level on both engines (unko --trace-bus, ares ARES_READ_LOG), which records
one line per bus cycle with its PC.

unko, at the transition:

    R FCA7 2C pc=FCA7     ; BIT $2002 (opcode 2C)
    R FCA8 02
    R FCA9 20
    R 2002 80             ; first read with bit 7 set
    R FCAA 10 pc=FCAA     ; BPL, not taken (2 cycles)
    R FCAB FB
    R FCAC 2C pc=FCAC     ; exit path

ares, at the same moment:

    R FCA9 20 pc=FCAA
    R 2002 00 pc=FCAA
    R FCAA 10 pc=FCAB
    R FCAB FB pc=FCAC
    R FCA7 2C pc=FCA7
    R FCA7 2C pc=FCA8
    R FCA8 02 pc=FCA9
    R FCA9 20 pc=FCAA
    R 2002 80 pc=FCAA     ; first read with bit 7 set, same loop iteration

Both engines first read 0x80 on the same BIT $2002 of the same loop iteration, at essentially the same
bus line (unko line 27,394, ares line 27,399). unko's loop is BIT $2002 / BPL at 7 bus cycles per
iteration, and the values agree.

**This corrects the previous entry.** ares' probe logs the PC after the instruction and records extra
prefetch/dummy cycles, while unko logs the instruction's own PC; the "1 cycle apart at instruction 7828"
therefore coincides with the poll exit and with the probes' differing accounting. It is not established
that unko's CPU spends fewer cycles there, and the earlier claim that this is a one-cycle CPU timing
defect is withdrawn.

## What is actually established for Kid Dracula

- the same code runs in both engines (BIT $2002 / BPL at FCA7/FCAA);
- the same loop iteration first reads 0x80 in both;
- the same read dot (line 241 dot 19) and the same last-clear read (line 240 dot 339);
- and yet the instruction streams still split permanently at 16,338, which is a second poll exit.

The contradiction is not resolved by any measurement taken so far, and resolving it needs a CPU trace
that records, per cycle, the opcode, the operand fetches and the branch decision on both sides - the two
existing probes do not share conventions, so cross-engine cycle comparison is not currently sound.

## Status

Kid Dracula stays characterised at 0.000. Five hypotheses have now been tested; four were refuted
outright and the fifth (a CPU cycle-count difference) is withdrawn on the evidence above. Building the
per-cycle CPU trace is a tooling project in its own right and is the only sound next step.


## Aligned-phase run: the $2002 gap is gone, the next defect is NMI acceptance (2026-12-02)

Ran the new cpu_cycle_diff.py on the aligned-phase binary (feat/ppu-dot plus the trace, md5 ab8687e0)
against ares, same ROM, 10 frames.

**Fixed by the phase alignment:**

- the 16-dot $2002 data divergence is gone. In the 57,150-57,200 window the two traces are in strict
  lockstep cycle for cycle, both reading 0x00 at 57,154 and every other poll in between;
- the cycle drift is gone: 268,021 common cycles, all aligned by cpu_cycle with no offset.

**What remains, first by column** (scanning the whole run):

| first difference | cycle | ares | unko |
|---|---:|---|---|
| data | 27,407 | FCA7 R 2C ... | FCB4 R 20 ... (different address in the branch dummy, so a different byte) |
| **opcode** | **86,951** | FCEE R E6 00 (opcode 00 = interrupt sequence) | FCEE R E6 E6 (still executing INC) |
| pc | 86,956 | FFFA R FA (reading the NMI vector) | 0000 R 00 |

So with the phase aligned, the first real difference is an **NMI acceptance** one instruction apart:
ares has already entered the interrupt sequence at cycle 86,951 while unko is still executing the INC
at FCEE. 8,165 cycles differ only in the address column, and those are the branch dummy-fetch addresses
(ares logs the target where unko logs PC+2) - a trace-visible convention difference, not state.

That is a much sharper target than anything before it: the flag is now sampled at the same dot on both
engines, yet the NMI line is still asserted early enough for ares to take it one instruction sooner.
The next measurement is the NMI line's assertion dot on the aligned build versus ares, not the flag's.


## NMI acceptance: the candidate fix was tried and rejected; the branch is net-negative (2026-12-02)

Verified on the aligned branch (feat/ppu-dot, HEAD 01747d8c):

- main passes 12/12 vbl_nmi ROMs;
- the phase branch fails **five** (disable, even_odd_timing, off_timing, suppression, timing), and the
  suite aborts at vbl_nmi_disable with F8 03 (confirmed by running the suite here).

So the branch already costs more test parity than the single ROM earlier assumed, before any acceptance
change.

**Candidate fix rejected.** Changing the acceptance test from prev_latched to nmi_latched does make the
new final-cycle test pass, but it newly breaks vbl_nmi_control:

    Failed #11 - "Immediate occurence should be after NEXT instruction"

Failing ROMs go from five to six. ares' own source explains why the change is wrong: lastCycle() runs
before the final cycle's bus access (instructionStore, instructionModify, addressAbsoluteJMP), so an edge
raised by that cycle's own register write must not count.

**Root cause, measured.** On Kid Dracula, unko latches the vblank edge at the sample after the final-cycle
read of JMP $FCEE (pc FCF9: nmi_latched=1, prev_latched=0). system.rs::begin_dma_cycle runs two PPU dots
before the bus access and one after; ares polls after the cycle's dots but before the access. The poll
point is wrong, not the latch test.

## Decision

Not pursued further. Fixing that means changing where the CPU samples the PPU within a bus cycle - a
core interleave change - on a branch that already costs five vbl_nmi ROMs, to chase one title that has
resisted six measured hypotheses. The risk is that a poll change cannot be both blargy-correct and
Kid-Dracula-correct, which the nmi_control failure already hints at.

Kid Dracula stays characterised at 0.000. The branch is left at 01747d8c (instrumentation only, unmerged)
and the working tree restored to a compiling state; the half-applied refactor was discarded.


## The poll-point move fails the gate; the premise was wrong (2026-12-02)

Tried on a fresh branch from main (feat/nmi-poll, from 155195f0), with a fail-before test that reproduces
the final-cycle edge and the requirement that all 12 vbl_nmi ROMs keep passing.

**It fails the gate.** With the sampling point moved to before the bus access, vbl_nmi_disable regresses
from F8 01 to F8 02. The harness change was verified neutral on main (all 31 ROMs identical pc/cyc/F8), so
the sampling move itself causes it.

**Why the premise was wrong.** ares orders a CPU cycle as bus access first, then PPU dots (CPU::read does
readBus, then step(rate())), and lastCycle() runs before the final access. So ares polls the line as of
the *previous* cycle's dots - which is exactly what main's prev_latched already models. Moving the poll
before the access makes unko latch a vblank rise that the same cycle's later $2000 disable write would
have cleared.

The brief's statement that ares polls "after the cycle's dots but before the access" is contradicted by
both the ares source and the blargg ROM. That is the seventh hypothesis for this title to be tested and
refuted.

## Reverted

The worktree was restored to its base commit and re-verified: cargo check passes and the ppu suite passes
(2 tests, all 31 ROMs) - i.e. back to the 12/12 baseline. Nothing was committed, nothing was merged.

## Where Kid Dracula stands

Seven measured approaches: NMI acceptance via the latch, dot phase, flag/NMI rule, flag visibility, the
1-cycle CPU delta (withdrawn), the latch-test change (broke vbl_nmi_control), and now the poll-point move
(broke vbl_nmi_disable). Every one either failed to move the title or cost blargg parity.

The single remaining lead from all of this is the aligned-phase branch, whose 5 vbl_nmi regressions are a
larger parity cost than the one-ROM trade originally authorised. Until that cost is accepted or reduced,
Kid Dracula cannot be fixed without knowingly spending test parity - a decision for the owner, not a
technical step.

