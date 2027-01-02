//! S-SMP APU: 64 KiB APU RAM, IPL ROM, the four CPU ports and the S-DSP.
//!
//! The SPC700 CPU is implemented in [`crate::spc700`] and the S-DSP in
//! [`crate::dsp`]. This module owns the APU address space, the timers, and the
//! two independent four-byte port latches, and it records each SPC700
//! instruction as a micro-op timeline so an S-CPU access can observe an S-SMP
//! port write at its exact master clock.

use std::collections::VecDeque;

use crate::dsp::{Dsp, Sample};

/// Advance the S-DSP until its thread clock reaches `target`.
///
/// This is ares' `Thread::synchronize(dsp)`: `DSP::tick` steps the thread by
/// `DSP_TICK` and runs one micro-step. Kept as one function so the concurrent
/// driver can call it from the drain loop (clock order) instead of from
/// instruction recording; the current call site keeps the verified behaviour.
fn drain_dsp_to(
    ram: &mut [u8],
    dsp: &mut Dsp,
    dsp_clock: &mut u128,
    samples: &mut std::collections::VecDeque<Sample>,
    target: u128,
) {
    while (*dsp_clock + if dsp_floor() { DSP_TICK } else { 0 }) < target {
        if let Some(sample) = dsp.tick(ram) {
            samples.push_back(sample);
            if samples.len() > 16_384 {
                samples.pop_front();
            }
        }
        *dsp_clock += DSP_TICK;
    }
    if dsp_sample_sync() {
        // ares runs a whole `DSP::main` (32 micro-steps) per thread entry.
        while dsp.micro_step() != 0 {
            if let Some(sample) = dsp.tick(ram) {
                samples.push_back(sample);
                if samples.len() > 16_384 {
                    samples.pop_front();
                }
            }
            *dsp_clock += DSP_TICK;
        }
    }
}

/// Whether the symmetric (mutually resumable) CPU/SMP driver is enabled.
///
/// Selected once from `SNES_MUTUAL`; the default keeps the verified per-access
/// carried-credit path.
pub fn mutual_scheduler() -> bool {
    static MUTUAL: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *MUTUAL.get_or_init(|| std::env::var_os("SNES_MUTUAL").is_some())
}

/// `SNES_LEAD_AFTER_BOOT`: apply the whole-instruction stop/pull family
/// (`SNES_PORT_LEAD`, `SNES_SMP_WRITE_PULL`, `SNES_SMP_ACCESS_STOP`,
/// `SNES_SMP_INSTR_STOP`) only after the IPL ROM has been disabled, so the boot
/// handshake keeps the default exact-credit path.
pub fn lead_after_boot() -> bool {
    static A: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *A.get_or_init(|| std::env::var_os("SNES_LEAD_AFTER_BOOT").is_some())
}

/// ares' `SMP::writeIO($F4-$F7)` calls `synchronize(cpu)` before latching the
/// port, so a `$F4-$F7` write is committed only after the S-CPU has reached the
/// S-SMP's clock. This is ares behaviour and enabled by default;
/// `SNES_NO_SMP_WRITE_PULL` restores the old behaviour for A/B measurement.
pub fn smp_write_pull() -> bool {
    static PULL: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *PULL.get_or_init(|| std::env::var_os("SNES_NO_SMP_WRITE_PULL").is_none())
}

/// `SNES_SYM_DRIVER`: mutually-resumable scheduler. S-SMP instructions are
/// executed directly (not through the plan) in a loop with the DSP, and after
/// each instruction the DSP is advanced to the next output-sample boundary and
/// the S-SMP is pulled forward to the DSP clock (ares `DSP::tick` ->
/// `Thread::synchronize(smp)`).
pub fn sym_driver() -> bool {
    static S: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *S.get_or_init(|| std::env::var_os("SNES_SYM_DRIVER").is_some())
}

/// `SNES_DSP_FLOOR`: stop the S-DSP at the last micro-step at or below the
/// S-SMP clock (never crossing it), instead of advancing to the first step at
/// or past it. Models the `Thread::synchronize` pull direction where the
/// observation point is the last micro-step the SMP was pulled to.
pub fn dsp_floor() -> bool {
    static F: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *F.get_or_init(|| std::env::var_os("SNES_DSP_FLOOR").is_some())
}

/// `SNES_DSP_SAMPLE_SYNC`: advance the S-DSP in whole output samples when it
/// catches up to the S-SMP (ares' DSP thread entry `DSP::main` runs all 32
/// micro-steps of one sample), instead of stopping mid-sample at the exact
/// S-SMP clock.
pub fn dsp_sample_sync() -> bool {
    static S: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *S.get_or_init(|| std::env::var_os("SNES_DSP_SAMPLE_SYNC").is_some())
}

/// `SNES_DSP_INSTR_SYNC`: synchronize the S-DSP to the S-SMP only at S-SMP
/// instruction boundaries (ares `SMP::step` calls `Thread::synchronize(dsp)`
/// once per instruction) instead of at every S-SMP access.
pub fn dsp_instr_sync() -> bool {
    static S: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *S.get_or_init(|| std::env::var_os("SNES_DSP_INSTR_SYNC").is_some())
}

/// `SNES_DSP_LAG`: hold the S-DSP `N` micro-steps behind the S-SMP, i.e. derive
/// the catch-up target as `smp_clock - N*DSP_TICK` (diagnostic for the DSP
/// register-write sample phase).
pub fn dsp_lag() -> u32 {
    static L: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *L.get_or_init(|| {
        std::env::var("SNES_DSP_LAG")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(0)
    })
}

/// `SNES_SMP_ENTRY_PULL`: before the S-SMP starts each instruction, run the
/// S-CPU forward to the S-SMP clock if the S-SMP is ahead (ares' SMP thread
/// entry calls `scheduler.synchronize()`, which pulls the S-CPU forward).
pub fn smp_entry_pull() -> bool {
    static P: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *P.get_or_init(|| std::env::var_os("SNES_SMP_ENTRY_PULL").is_some())
}

/// `SNES_SMP_ACCESS_STOP`: stop the S-SMP at an access boundary instead of
/// exactly on the carried-credit clock.
///
/// ares' `Thread::synchronize(smp)` runs the S-SMP in whole `SMP::wait()`
/// units, so it stops at the first access end at or past the S-CPU clock and
/// overshoots by up to one access. The exact-credit model stops mid-access.
/// The overdraft is charged to the next window so the average rate is 1:1.
pub fn smp_access_stop() -> bool {
    static STOP: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *STOP.get_or_init(|| std::env::var_os("SNES_SMP_ACCESS_STOP").is_some())
}

/// `SNES_SMP_INSTR_STOP`: stop the S-SMP at an instruction boundary (ares'
/// `Thread::Enter` yield point) rather than at an access boundary.
pub fn smp_instr_stop() -> bool {
    static STOP: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *STOP.get_or_init(|| std::env::var_os("SNES_SMP_INSTR_STOP").is_some())
}

/// `SNES_PORT_SYNC`: advance the S-SMP only at S-CPU `$2140-$2143` accesses,
/// as ares does (`CPU::readAPU`/`writeAPU` call `synchronize(smp)`; the S-SMP
/// then pulls the S-CPU forward from its own `SMP::step`).
pub fn port_sync() -> bool {
    static PORT: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *PORT.get_or_init(|| std::env::var_os("SNES_PORT_SYNC").is_some())
}

/// Default DSP catch-up phase in micro-steps when `SNES_DSP_PRIME` is unset.
/// The CX4 schedule lands the echo writes exactly with two micro-steps; the
/// plan/credit model needs none.
fn default_dsp_prime(cx4_schedule: bool) -> u128 {
    if cx4_schedule {
        2 * DSP_TICK
    } else {
        0
    }
}

/// `SNES_CO_SCHED`: drive the APU through the cooperative three-thread scheduler
/// (`co_scheduler` + `co_apu`) instead of the plan/credit driver.
pub fn co_sched() -> bool {
    static C: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *C.get_or_init(|| std::env::var_os("SNES_CO_SCHED").is_some())
}

/// `SNES_SYM_NESTED`: nested co-switch scheduler (S-CPU resumable from inside
/// the APU advance). Used with `SNES_CA`/`SNES_SYM_SCHED`.
pub fn sym_nested() -> bool {
    static N: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *N.get_or_init(|| std::env::var_os("SNES_SYM_NESTED").is_some())
}

/// `SNES_CLOCK_SYNC`: drive the S-SMP purely by ares' thread clocks - every
/// advance runs it to the first suspension point at or past the S-CPU clock
/// (`Thread::synchronize(smp)`) instead of pacing it with carried credit.
pub fn clock_sync() -> bool {
    static CLOCK: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *CLOCK.get_or_init(|| std::env::var_os("SNES_CLOCK_SYNC").is_some())
}

/// `SNES_CREDIT_RESET`: after an S-CPU `$2140-$2143` synchronize, drop the
/// carried-credit remainder (ares threads are co-located after synchronize).
pub fn credit_reset() -> bool {
    static RESET: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *RESET.get_or_init(|| std::env::var_os("SNES_CREDIT_RESET").is_some())
}

/// `SNES_DSP_THREAD`: with the direct (`SNES_SYM_ENGINE` + `SNES_SYM_STOP`)
/// engine, run the S-DSP as ares' independent thread: a DSP micro-step advances
/// 24 DSP clocks and pulls the S-SMP to that clock, and the scheduler runs
/// whichever thread is furthest behind. Requires the access-by-access SPC700
/// execution, so it is only meaningful on that engine.
pub fn dsp_thread() -> bool {
    static T: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *T.get_or_init(|| std::env::var_os("SNES_DSP_THREAD").is_some())
}

/// `SNES_SMP_LATCH_QUEUE`: timestamp S-SMP writes to `$F4-$F7` and let an
/// S-CPU read of `$2140-$2143` return the value whose write clock is at or
/// before the S-CPU clock (mirror of the CPU->SMP direction).
pub fn smp_latch_queue() -> bool {
    static Q: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *Q.get_or_init(|| std::env::var_os("SNES_SMP_LATCH_QUEUE").is_some())
}

/// `SNES_PER_ACCESS_MUTUAL`: distinct per-access mutual path - the S-SMP stops
/// at the access boundary at/after the S-CPU clock (negative credit) and a
/// deferred `$F4-$F7` read parks so the S-CPU is pulled forward at access
/// granularity.
/// `SNES_POLL_LEAD=N`: before latching an S-CPU write to `$2140-$2143`, advance
/// the S-SMP by N clocks (borrowed from future credit) so its `$F4-$F7` poll
/// sees the write N clocks sooner. Tests the measured `W->A` latency lead.
pub fn poll_lead() -> Option<u32> {
    static L: std::sync::OnceLock<Option<u32>> = std::sync::OnceLock::new();
    *L.get_or_init(|| {
        std::env::var("SNES_POLL_LEAD")
            .ok()
            .and_then(|v| v.parse().ok())
    })
}

/// `SNES_PER_ACCESS_MUTUAL`: distinct per-access mutual path - the S-SMP stops
/// at the access boundary at/after the S-CPU clock (negative credit) and a
/// deferred `$F4-$F7` read parks so the S-CPU is pulled forward at access
/// granularity.
pub fn per_access_mutual() -> bool {
    static P: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *P.get_or_init(|| std::env::var_os("SNES_PER_ACCESS_MUTUAL").is_some())
}

/// `SNES_ACCESS_FLUSH`: resolve a parked `$F4-$F7` read at the S-CPU's first
/// bus-access boundary at or past the park clock (ares `Thread::synchronize`
/// only suspends the S-CPU at `CPU::step` ends), without changing the S-SMP
/// stop rule (`SNES_PER_ACCESS_MUTUAL` couples both).
pub fn access_flush() -> bool {
    static A: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *A.get_or_init(|| std::env::var_os("SNES_ACCESS_FLUSH").is_some())
}

/// `SNES_DMA_SPLIT`: advance the S-SMP/PPU in the middle of each DMA byte, as
/// ares `Channel::readA/readB` does (`step(4); read; step(4)`), instead of once
/// after the byte. This changes the S-SMP clock at which a `$F4-$F7` poll can
/// observe a DMA-time CPU write during boot uploads.
pub fn dma_split() -> bool {
    static D: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *D.get_or_init(|| std::env::var_os("SNES_DMA_SPLIT").is_some())
}

/// `SNES_DEFER_CLOCKS`: account a deferred `$F4-$F7`/IO read's clocks at
/// record time (so the plan, the eager clock and the position agree) and
/// suppress the duplicate clock advance when the read is replayed. Combined
/// with the read-clock comparison this makes the S-SMP park at the true read
/// clock instead of up to an access early.
pub fn defer_clocks() -> bool {
    static D: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *D.get_or_init(|| std::env::var_os("SNES_DEFER_CLOCKS").is_some())
}

/// `SNES_SYM_SCHED`: re-entrant three-thread S-CPU/S-SMP/S-DSP scheduler.
pub fn sym_sched() -> bool {
    static S: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *S.get_or_init(|| std::env::var_os("SNES_SYM_SCHED").is_some())
}

/// ares `Thread::_scalar` for the S-CPU in the scheduler fixed-point base.
pub fn scheduler_cpu_scalar(rate: u64) -> u128 {
    SCHEDULER_SECOND / u128::from(ares_cpu_rate(rate))
}

/// `SNES_PORT_LEAD`: on every S-CPU write to `$2140-$2143`, finish the
/// S-SMP's current instruction before latching the value (ares
/// `CPU::writeAPU`: `synchronize(smp); smp.portWrite(...)`). The overshoot is
/// carried as negative credit, so the S-CPU then runs ahead until it catches
/// up - the pull-forward direction ares gets from its symmetric scheduler.
pub fn port_lead() -> bool {
    static LEAD: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *LEAD.get_or_init(|| std::env::var_os("SNES_PORT_LEAD").is_some())
}

/// `SNES_CA`: drive the S-SMP/S-DSP through the isolated `CaPeer` engine
/// (default-off cycle-accurate path).
pub fn ca_enabled() -> bool {
    use std::sync::OnceLock;
    static E: OnceLock<bool> = OnceLock::new();
    *E.get_or_init(|| std::env::var_os("SNES_CA").is_some())
}

/// `SNES_INSTR_LEAD`: at every S-CPU instruction boundary, finish the S-SMP's
/// current instruction (ares' `scheduler.synchronize()` before each thread
/// instruction), carrying the overshoot as negative credit. This is the whole-
/// instruction catch-up ares uses instead of the exact-credit stop.
pub fn instr_lead() -> bool {
    static LEAD: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *LEAD.get_or_init(|| symmetric() || std::env::var_os("SNES_INSTR_LEAD").is_some())
}

/// `SNES_INSTR_SYNC`: hold the S-SMP until the S-CPU instruction end (ares'
/// per-instruction `scheduler.synchronize()`), plus `$2140-$2143` accesses,
/// with the exact-credit stop (no overshoot).
/// `SNES_SYMMETRIC`: the symmetric mutually-resumable driver shape - the S-SMP
/// is advanced only at S-CPU instruction boundaries and `$2140-$2143` accesses,
/// catching up in whole instructions (ares `scheduler.synchronize()` before each
/// thread instruction), with the deferred-read park pulling the S-CPU.
/// `SNES_SYM_ENGINE`: shared-state mutual driver. The S-SMP executes through
/// the per-access `SpcCoroutine` (real core, direct events) while the S-DSP is
/// ticked between accesses, replacing the record/plan path.
/// `SNES_CPU_LATCH_TIME`: timestamp S-CPU `$2140-$2143` writes with the S-CPU
/// clock and expose them to the SPC700 only when its own clock reaches that
/// write (timestamped CPU->SMP latch ordering in the plan drain).
/// `SNES_CPU_LATCH_COND`: with `SNES_CPU_LATCH_TIME`, apply the timestamped
/// visibility only while an S-SMP `$F4-$F7` poll read is pending; other writes
/// latch immediately.
/// `SNES_CPU_LATCH_PARK`: with `SNES_CPU_LATCH_TIME`, if a pending `$F4-$F7`
/// read would sample before the clock of a queued S-CPU write to that port,
/// park the read until the write's clock so it observes the new value.
/// `SNES_CPU_LATCH_PARK_WINDOW`: narrow `SNES_CPU_LATCH_PARK` to writes whose
/// clock falls inside the pending read's split window (after the first half,
/// before the second).
pub fn cpu_latch_park_window() -> bool {
    static W: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *W.get_or_init(|| std::env::var_os("SNES_CPU_LATCH_PARK_WINDOW").is_some())
}

/// `SNES_CPU_LATCH_PARK`: with `SNES_CPU_LATCH_TIME`, if a pending `$F4-$F7`
/// read would sample before the clock of a queued S-CPU write to that port,
/// park the read until the write's clock so it observes the new value.
pub fn cpu_latch_park() -> bool {
    static P: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *P.get_or_init(|| std::env::var_os("SNES_CPU_LATCH_PARK").is_some())
}

/// `SNES_CPU_LATCH_COND`: with `SNES_CPU_LATCH_TIME`, apply the timestamped
/// visibility only while an S-SMP `$F4-$F7` poll read is pending; other writes
/// latch immediately.
pub fn cpu_latch_cond() -> bool {
    static C: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *C.get_or_init(|| std::env::var_os("SNES_CPU_LATCH_COND").is_some())
}

/// `SNES_CPU_LATCH_TIME`: timestamp S-CPU `$2140-$2143` writes with the S-CPU
/// clock and expose them to the SPC700 only when its own clock reaches that
/// write (timestamped CPU->SMP latch ordering in the plan drain).
pub fn cpu_latch_time() -> bool {
    static Q: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *Q.get_or_init(|| std::env::var_os("SNES_CPU_LATCH_TIME").is_some())
}

/// `SNES_SYM_ENGINE`: shared-state mutual driver. The S-SMP executes through
/// the per-access `SpcCoroutine` while the S-DSP is ticked between accesses,
/// replacing the record/plan path.
pub fn sym_engine() -> bool {
    static S: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *S.get_or_init(|| std::env::var_os("SNES_SYM_ENGINE").is_some())
}

/// `SNES_SYMMETRIC`: the symmetric entry-sync driver shape - the S-SMP is
/// advanced only at S-CPU instruction boundaries and `$2140-$2143` accesses,
/// catching up in whole instructions.
pub fn symmetric() -> bool {
    static S: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *S.get_or_init(|| std::env::var_os("SNES_SYMMETRIC").is_some())
}

/// `SNES_INSTR_SYNC`: hold the S-SMP until the S-CPU instruction end (ares'
/// per-instruction `scheduler.synchronize()`), plus `$2140-$2143` accesses,
/// with the exact-credit stop (no overshoot).
pub fn instr_sync() -> bool {
    static INSTR: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *INSTR.get_or_init(|| symmetric() || std::env::var_os("SNES_INSTR_SYNC").is_some())
}

/// ares `Thread::setFrequency`: `_frequency = frequency + 0.5` (truncated to
/// `u64`) before `_scalar = Second / _frequency`. For NTSC the S-CPU runs at
/// `315/88 MHz * 6 = 21,477,272.72...`, so ares' fixed-point scalar is built
/// from **21,477,273**; the APU frequencies are exact integers and do not
/// change. Using the unrounded rate drifts the S-CPU/S-SMP clock comparison by
/// ~5e-8 relative, which flips the stop boundary at long handshakes.
fn ares_cpu_rate(rate: u64) -> u64 {
    if rate == 21_477_272 {
        21_477_273
    } else {
        rate
    }
}

/// `SNES_PORT_READ_CLOCK`: compare the pending `$F4-$F7` read's **sample**
/// clock (the position *after* the first half access, i.e. `plan_sub + 1`)
/// against the S-CPU clock instead of the position before it. ares `SMP::read`
/// performs the first `wait()` half, then calls `readIO`, whose
/// `synchronize(cpu)` compares the *post-step* S-SMP clock, so the S-CPU is
/// pulled forward whenever the read clock is at or past the S-CPU clock.
pub fn port_read_clock() -> bool {
    static P: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *P.get_or_init(|| std::env::var_os("SNES_PORT_READ_CLOCK").is_some())
}

/// `SNES_NO_PARK`: never park an `$F4-$F7` read (resolve it at the S-SMP's
/// position instead of waiting for the S-CPU).
pub fn no_park() -> bool {
    static NO: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *NO.get_or_init(|| std::env::var_os("SNES_NO_PARK").is_some())
}

/// `SNES_SMP_SUSPEND_STOP`: when an S-CPU synchronization must stop the S-SMP,
/// stop at the *first* S-SMP suspension point at or past the S-CPU clock. The
/// suspension points are access ends and, for a split `$F4-$F7` read, the read
/// clock between the two half accesses (ares `SMP::read` -> `readIO` ->
/// `synchronize(cpu)`). `SNES_SMP_ACCESS_STOP` alone always runs to the access
/// end, overshooting a port read by the second half.
pub fn smp_suspend_stop() -> bool {
    static S: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *S.get_or_init(|| std::env::var_os("SNES_SMP_SUSPEND_STOP").is_some())
}

/// `SNES_SMP_STEP_PULL`: ares' `SMP::step` calls `synchronize(cpu)` after
/// advancing the S-SMP clock, so the S-CPU is always run forward to the S-SMP
/// clock before the S-SMP continues. Park whenever the S-SMP is ahead of the
/// S-CPU so the scheduler runs the S-CPU to it (the general mutual ratchet,
/// not only at port accesses).
pub fn smp_step_pull() -> bool {
    static P: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *P.get_or_init(|| std::env::var_os("SNES_SMP_STEP_PULL").is_some())
}

/// `SNES_SMP_PORT_STOP`: apply the ares access-boundary stop only when the
/// crossing access touches the S-CPU ports (`$F4-$F7` read or write); other
/// accesses keep the carried-credit floor. Diagnostics for whether the port
/// handshake needs the overshoot without shifting the whole S-SMP cadence.
pub fn smp_port_stop() -> bool {
    static P: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *P.get_or_init(|| std::env::var_os("SNES_SMP_PORT_STOP").is_some())
}

/// `SNES_SYM_PULL`: give the shared-state engine (`SNES_SYM_ENGINE`) ares'
/// `$F4-$F7` mutual pull. `SMP::readIO`/`writeIO` call `synchronize(cpu)`; when
/// the S-SMP is ahead, the instruction parks and the scheduler runs the S-CPU
/// to the S-SMP clock before the port is sampled or latched.
pub fn sym_pull() -> bool {
    static P: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *P.get_or_init(|| std::env::var_os("SNES_SYM_PULL").is_some())
}

/// `SNES_SYM_STOP`: run `SNES_SYM_ENGINE` at ares' access granularity. The
/// S-SMP is stopped at the first suspension point at or past the S-CPU clock
/// (instead of at an instruction boundary with carried credit), and the DSP is
/// advanced per access in direct execution order. This is the direct
/// (non-speculative) form of `SNES_SMP_ACCESS_STOP`.
pub fn sym_stop() -> bool {
    static S: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *S.get_or_init(|| std::env::var_os("SNES_SYM_STOP").is_some())
}

/// Outcome of one step of the direct shared-state engine.
enum SymStep {
    /// The S-SMP advanced (to an instruction end or a pause point).
    Advanced,
    /// The S-SMP parked at a `$F4-$F7` access needing the S-CPU.
    Parked,
}

/// `SNES_WRITE_ACCESS_STOP`: before an S-CPU `$2140-$2143` write latches, run
/// the S-SMP to the first suspension point at or past the S-CPU clock (ares
/// `SMP::portWrite` is reached only after `CPU::step` -> `synchronize(smp)`).
/// Unlike `SNES_PORT_LEAD` this stops at the crossing access, not the end of
/// the S-SMP instruction.
pub fn write_access_stop() -> bool {
    static W: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *W.get_or_init(|| std::env::var_os("SNES_WRITE_ACCESS_STOP").is_some())
}

/// `SNES_DSP_CPU_PHASE`: derive the S-DSP catch-up target from the S-CPU master
/// clock instead of the S-SMP drain position (unclamped).
pub fn dsp_cpu_phase() -> bool {
    static P: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *P.get_or_init(|| std::env::var_os("SNES_DSP_CPU_PHASE").is_some())
}

/// `SNES_SMP_CEIL`: run the S-SMP to `ceil` the carried-credit target instead of
/// `floor` (ares runs whole accesses until the SMP clock is at or past the CPU
/// clock).
pub fn smp_ceil_threshold() -> Option<i64> {
    static C: std::sync::OnceLock<Option<i64>> = std::sync::OnceLock::new();
    *C.get_or_init(|| {
        std::env::var("SNES_SMP_CEIL").ok().map(|v| {
            if v.is_empty() {
                0
            } else {
                v.parse::<i64>().unwrap_or(0)
            }
        })
    })
}

/// Percentage (0-100) of the credit unit above which the S-SMP is rounded up.
pub fn smp_ceil() -> bool {
    smp_ceil_threshold().is_some()
}

/// `SNES_DSP_LATE`: record `$F3` writes in the plan and drain the S-DSP during
/// replay (per S-SMP clock) instead of at record time.
pub fn dsp_late() -> bool {
    static L: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *L.get_or_init(|| std::env::var_os("SNES_DSP_LATE").is_some())
}

/// `SNES_SPC_CORO`: drive instruction recording from the per-access coroutine
/// recorder (`spc_coroutine`) instead of the synchronous `Spc700::step`.
pub fn spc_coro() -> bool {
    static C: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *C.get_or_init(|| std::env::var_os("SNES_SPC_CORO").is_some())
}

thread_local! {
    static SPC_CORO: std::cell::RefCell<Option<crate::spc_coroutine::SpcCoroutine>> =
        const { std::cell::RefCell::new(None) };
}

/// ares `Thread::Second`: the fixed-point base of the scheduler clocks.
const SCHEDULER_SECOND: u128 = (1u128 << 63) - 1;
/// ares `Thread::setFrequency`: `_scalar = Second / frequency`.
const DSP_FREQUENCY: u128 = 24_606_720;
const SMP_FREQUENCY: u128 = 2_050_560;
const DSP_SCALAR: u128 = SCHEDULER_SECOND / DSP_FREQUENCY;
const SMP_SCALAR: u128 = SCHEDULER_SECOND / SMP_FREQUENCY;
/// One DSP `tick()` steps the thread by `3 * 8` DSP clocks.
const DSP_TICK: u128 = 24 * DSP_SCALAR;
/// Experimental: run the S-DSP one whole 32-step sample at a time (ares
/// `DSP::main` is atomic in the coroutine scheduler), so an S-SMP register
/// write can never take effect mid-sample.
pub fn dsp_sample_atomic() -> bool {
    use std::sync::OnceLock;
    static E: OnceLock<bool> = OnceLock::new();
    *E.get_or_init(|| std::env::var_os("SNES_DSP_SAMPLE_ATOMIC").is_some())
}
use crate::spc700::{Spc700, SpcBus};

/// Which side produced a port event and in which direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum PortEventKind {
    /// S-CPU write to `$2140-$2143`.
    CpuWrite,
    /// S-CPU read of `$2140-$2143`.
    CpuRead,
    /// S-SMP read of `$F4-$F7`.
    SmpRead,
    /// S-SMP write to `$F4-$F7` (the echo the S-CPU polls).
    SmpWrite,
}

/// One S-CPU <-> S-SMP port event, captured by [`PortDebug`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PortEvent {
    /// Master clock of the access: the commit instant for an S-CPU write, the
    /// instruction-record instant for an S-SMP read.
    pub clock: u64,
    /// Which access produced the event.
    pub kind: PortEventKind,
    /// Port index 0-3.
    pub port: u8,
    /// Value transferred.
    pub value: u8,
    /// S-SMP PC of the reading instruction (0 for S-CPU writes).
    pub spc_pc: u16,
    /// Retired S-SMP instruction index at the event.
    pub spc_instruction: u64,
}

/// Debug state for the S-CPU/S-SMP port handshake log.
#[derive(Debug, Default, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PortDebug {
    enabled: bool,
    /// Master clock the APU has been advanced to.
    clock: u64,
    /// S-SMP instruction currently being recorded.
    spc_instruction: u64,
    events: Vec<PortEvent>,
    /// `(master clock at instruction start, pc, S-SMP clocks)` per instruction.
    trace: Vec<(u64, u16, u32)>,
    /// Whether the last `record_instruction` appended a trace entry for the
    /// instruction currently being recorded.
    trace_recorded: bool,
}

impl PortDebug {
    /// Start or stop capturing port events.
    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
        if !enabled {
            self.events.clear();
        }
    }

    /// Captured events in commit order.
    pub fn events(&self) -> &[PortEvent] {
        &self.events
    }

    /// Captured `(S-SMP clock, pc, clocks)` instruction trace.
    pub fn trace(&self) -> &[(u64, u16, u32)] {
        &self.trace
    }

    /// Update the master clock the APU is currently at.
    pub fn set_clock(&mut self, clock: u64) {
        self.clock = clock;
    }

    /// Record an S-CPU read of `$2140-$2143` (debug).
    pub(crate) fn record_cpu_read(&mut self, clock: u64, port: usize, value: u8) {
        let spc_instruction = self.spc_instruction;
        self.record(PortEvent {
            clock,
            kind: PortEventKind::CpuRead,
            port: u8::try_from(port).unwrap_or(0),
            value,
            spc_pc: 0,
            spc_instruction,
        });
    }

    pub(crate) fn record_cpu_write(&mut self, clock: u64, port: usize, value: u8) {
        let spc_instruction = self.spc_instruction;
        self.record(PortEvent {
            clock,
            kind: PortEventKind::CpuWrite,
            port: u8::try_from(port).unwrap_or(0),
            value,
            spc_pc: 0,
            spc_instruction,
        });
    }

    /// Record an S-SMP write to `$F4-$F7` when its access completes.
    pub(crate) fn record_smp_write(&mut self, clock: u64, port: u8, value: u8) {
        let spc_instruction = self.spc_instruction;
        self.record(PortEvent {
            clock,
            kind: PortEventKind::SmpWrite,
            port,
            value,
            spc_pc: 0,
            spc_instruction,
        });
    }

    /// Record one event.
    pub(crate) fn record(&mut self, event: PortEvent) {
        if self.enabled && self.events.len() < 4_000_000 {
            self.events.push(event);
        }
    }
}

/// Size of APU RAM.
pub const APU_RAM_SIZE: usize = 0x1_0000;

/// Size of the SPC700 IPL ROM.
pub const IPL_SIZE: usize = 64;

/// One S-SMP timer.
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub struct Timer {
    stage0: u16,
    stage1: bool,
    stage2: u8,
    stage3: u8,
    line: bool,
    enable: bool,
    target: u8,
}

impl Timer {
    /// Re-evaluate the timer line level without advancing stage 0 (ares
    /// `synchronizeStage1`), used when `$F0` changes the enable bits.
    fn synchronize(&mut self, timers_enable: bool, timers_disable: bool) {
        let level = self.stage1 && timers_enable && !timers_disable;
        if self.line && !level && self.enable {
            self.stage2 = self.stage2.wrapping_add(1);
            if self.stage2 == self.target {
                self.stage2 = 0;
                self.stage3 = (self.stage3 + 1) & 0x0F;
            }
        }
        self.line = level;
    }

    fn step(&mut self, clocks: u32, frequency: u16, timers_enable: bool, timers_disable: bool) {
        self.stage0 = self.stage0.wrapping_add(clocks as u16);
        while self.stage0 >= frequency {
            self.stage0 -= frequency;
            self.stage1 = !self.stage1;
            let level = self.stage1 && timers_enable && !timers_disable;
            if self.line && !level && self.enable {
                self.stage2 = self.stage2.wrapping_add(1);
                if self.stage2 == self.target {
                    self.stage2 = 0;
                    self.stage3 = (self.stage3 + 1) & 0x0F;
                }
            }
            self.line = level;
        }
    }
}

/// One bus access of the SPC700 instruction currently being drained.
///
/// ares runs the S-SMP as a cooperative thread: every access steps the timers
/// and the DSP by its wait-state count, and an S-SMP-to-S-CPU port write becomes
/// visible to the S-CPU at the exact clock the access completes. Recording the
/// access timeline lets us commit those port latches at the same instants while
/// the S-CPU is in the middle of its own instruction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct PlanStep {
    /// S-SMP clocks (2.050560 MHz) this access consumes.
    clocks: u8,
    /// Latched `$F4-$F7` write, committed when the access finishes.
    port_write: Option<(u8, u8)>,
    /// This step is the deferred I/O read of the current SPC700 instruction.
    deferred: bool,
    /// The deferred read is a `$F4-$F7` port read (wait split around the fetch).
    split: bool,
    /// Deferred `$F3` DSP register write `(address, value)` (`SNES_DSP_LATE`).
    dsp_write: Option<(u8, u8)>,
}

/// The S-SMP + S-DSP APU.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Apu {
    /// SPC700 CPU state.
    pub spc: Spc700,
    ram: Box<[u8]>,
    #[serde(with = "serde_big_array::BigArray")]
    ipl: [u8; IPL_SIZE],
    ipl_loaded: bool,
    iplrom_enable: bool,
    ram_writable: bool,
    ram_disable: bool,
    timers_enable: bool,
    timers_disable: bool,
    internal_wait: u8,
    external_wait: u8,
    timers: [Timer; 3],
    dsp_address: u8,
    dsp: Dsp,
    /// Ports written by the S-CPU and read by the SPC700.
    apu_ports: [u8; 4],
    /// Ports written by the SPC700 and read by the S-CPU.
    cpu_ports: [u8; 4],
    /// Timestamped S-CPU -> S-SMP port writes (`SNES_CPU_LATCH_TIME`).
    cpu_write_queue: std::collections::VecDeque<(u128, usize, u8)>,
    /// Timestamped S-SMP -> S-CPU port writes (`SNES_SMP_LATCH_QUEUE`).
    smp_write_queue: std::collections::VecDeque<(u128, usize, u8)>,
    aux4: u8,
    aux5: u8,
    timer_targets: [u8; 3],
    /// Number of SPC700 instructions executed (debug).
    pub instructions: u64,
    /// Number of S-SMP clocks retired (debug).
    pub units: u64,
    /// Micro-op timeline of the instruction being drained.
    plan: Vec<PlanStep>,
    plan_pos: usize,
    plan_sub: u32,
    /// ares `SMP::_clock` in the scheduler's fixed-point base.
    smp_clock: u128,
    /// ares `DSP::_clock` in the same base. A micro-step advances it by
    /// `DSP_TICK` (24 DSP clocks) and a step runs while it is behind.
    dsp_clock: u128,
    /// S-CPU master clock at the current S-SMP access (set by the system).
    cpu_master_clock: u64,
    /// Master clock rate paired with `cpu_master_clock`.
    master_clock_rate: u64,
    /// Whether `cpu_master_clock`/`master_clock_rate` are valid.
    master_clock_valid: bool,
    /// Cartridge declares a CX4. The ares-faithful S-SMP-driven schedule and a
    /// two-micro-step DSP catch-up phase are required for CX4 titles; non-CX4
    /// titles match ares exactly on the plan/credit schedule at phase 0.
    cx4_schedule: bool,
    /// Carried S-SMP master-clock credit: the fractional remainder of the
    /// rational conversion from master clocks to S-SMP clocks.
    apu_credit: i64,
    /// Fixed-point clock to hand the S-CPU as a park target (`SNES_SMP_WRITE_PULL`).
    park_at: Option<u128>,
    /// Pending `$F4-$F7` read parked by the shared-state engine: the S-SMP has
    /// suspended at `readIO` and the S-CPU must reach the park clock first.
    sym_pending_read: Option<u16>,
    /// Pending `$F4-$F7` write parked by the shared-state engine: the S-SMP has
    /// suspended before latching and the S-CPU must reach the park clock first.
    sym_pending_write: Option<(u16, u8)>,
    /// The shared-state engine paused at an access boundary (`SNES_SYM_STOP`);
    /// the coroutine is suspended awaiting the `StepClock` response.
    #[serde(skip)]
    sym_paused: bool,
    samples: VecDeque<Sample>,
    /// Debug: S-CPU/S-SMP port handshake trace.
    pub debug: PortDebug,
}

thread_local! {
    /// Persistent S-SMP coroutine for `SNES_SYM_ENGINE`.
    static SYM_CORO: std::cell::RefCell<Option<crate::spc_coroutine::SpcCoroutine>> =
        const { std::cell::RefCell::new(None) };
}

impl Default for Apu {
    fn default() -> Self {
        Self::new()
    }
}

impl Apu {
    /// Create an APU without an IPL ROM. A user-supplied `ipl.rom` is required
    /// for the real boot protocol.
    pub fn new() -> Self {
        Self {
            spc: Spc700::new(),
            ram: vec![0; APU_RAM_SIZE].into_boxed_slice(),
            ipl: [0; IPL_SIZE],
            ipl_loaded: false,
            iplrom_enable: true,
            ram_writable: true,
            ram_disable: false,
            timers_enable: true,
            timers_disable: false,
            internal_wait: 0,
            external_wait: 0,
            timers: std::array::from_fn(|_| Timer::default()),
            dsp_address: 0,
            dsp: Dsp::new(),
            apu_ports: [0; 4],
            cpu_ports: [0; 4],
            cpu_write_queue: std::collections::VecDeque::new(),
            smp_write_queue: std::collections::VecDeque::new(),
            aux4: 0,
            aux5: 0,
            timer_targets: [0; 3],
            instructions: 0,
            units: 0,
            plan: Vec::new(),
            plan_pos: 0,
            plan_sub: 0,
            // ares `Scheduler::power`: clocks start at each thread's
            // uniqueID (CPU 0, SMP 1, DSP 2).
            smp_clock: 1,
            dsp_clock: 2,
            cpu_master_clock: 0,
            master_clock_rate: 0,
            master_clock_valid: false,
            cx4_schedule: false,
            apu_credit: 0,
            park_at: None,
            sym_pending_read: None,
            sym_pending_write: None,
            sym_paused: false,
            samples: VecDeque::new(),
            debug: PortDebug::default(),
        }
    }

    /// Create an APU with a 64-byte IPL ROM.
    pub fn with_ipl(ipl: [u8; IPL_SIZE]) -> Self {
        let mut apu = Self::new();
        apu.set_ipl(ipl);
        apu
    }

    /// Install ares' deterministic power-on APU RAM and DSP register pattern.
    ///
    /// ares randomises both at power-on (`DSP::power`), and the S-DSP's
    /// `registers[]` is a plain file that is *not* derived from the decoded
    /// voice state, so a driver polling an unwritten register sees these bytes.
    /// A soft reset keeps them (`DSP::power(reset = true)` does not refill).
    pub fn load_power_on_state(&mut self, ram: &[u8], dsp_registers: &[u8]) {
        if ram.len() == APU_RAM_SIZE {
            self.ram.copy_from_slice(ram);
        }
        let count = dsp_registers.len().min(crate::dsp::DSP_REGISTERS);
        self.dsp.registers[..count].copy_from_slice(&dsp_registers[..count]);
    }

    /// Install a 64-byte IPL ROM.
    pub fn set_ipl(&mut self, ipl: [u8; IPL_SIZE]) {
        self.ipl = ipl;
        self.ipl_loaded = true;
        self.reset();
    }

    /// Whether an IPL ROM is installed.
    pub const fn has_ipl(&self) -> bool {
        self.ipl_loaded
    }

    /// APU RAM.
    pub fn ram(&self) -> &[u8] {
        &self.ram[..]
    }

    /// Mutable APU RAM.
    pub fn ram_mut(&mut self) -> &mut [u8] {
        &mut self.ram[..]
    }

    /// S-DSP register file.
    pub fn dsp(&self) -> &Dsp {
        &self.dsp
    }

    /// Mutable S-DSP register file.
    pub fn dsp_mut(&mut self) -> &mut Dsp {
        &mut self.dsp
    }

    /// Reset the APU and jump to the IPL ROM reset vector.
    pub fn reset(&mut self) {
        self.spc.reset();
        self.iplrom_enable = true;
        self.ram_writable = true;
        self.ram_disable = false;
        self.timers_enable = true;
        self.timers_disable = false;
        self.internal_wait = 0;
        self.external_wait = 0;
        self.timers = std::array::from_fn(|_| Timer::default());
        self.dsp_address = 0;
        self.dsp.reset();
        self.plan.clear();
        self.plan_pos = 0;
        self.plan_sub = 0;
        self.smp_clock = 1;
        self.dsp_clock = 2;
        self.cpu_master_clock = 0;
        self.master_clock_rate = 0;
        self.master_clock_valid = false;
        self.apu_credit = 0;
        self.park_at = None;
        self.samples.clear();
        self.apu_ports = [0; 4];
        self.cpu_ports = [0; 4];
        self.cpu_write_queue.clear();
        self.smp_write_queue.clear();
        self.aux4 = 0;
        self.aux5 = 0;
        self.timer_targets = [0; 3];
        if self.ipl_loaded {
            self.spc.pc = u16::from_le_bytes([self.ipl[62], self.ipl[63]]);
        } else {
            self.spc.pc = 0x0200;
        }
        self.spc.sp = 0xEF;
    }

    /// S-CPU read from `$2140-$2143`.
    pub fn cpu_read(&mut self, port: usize) -> u8 {
        if smp_latch_queue() {
            if let Some(now) = self.cpu_fixed_clock() {
                while let Some(&(time, p, value)) = self.smp_write_queue.front() {
                    if time <= now {
                        self.cpu_ports[p] = value;
                        self.smp_write_queue.pop_front();
                    } else {
                        break;
                    }
                }
            }
        }
        self.cpu_ports[port & 3]
    }

    /// Effective address of the pending deferred I/O read, if any.
    fn pending_io_address(&self) -> Option<u16> {
        match self.spc.pending {
            Some(crate::spc700::Pending::DirectRead { address, .. })
            | Some(crate::spc700::Pending::DirectCompareImmediate { address, .. }) => {
                Some((u16::from(self.spc.flags.page) << 8) | u16::from(address))
            }
            Some(crate::spc700::Pending::DirectDirectCompareSource { source }) => {
                Some((u16::from(self.spc.flags.page) << 8) | u16::from(source))
            }
            Some(crate::spc700::Pending::DirectDirectCompareTarget { target, .. }) => {
                Some((u16::from(self.spc.flags.page) << 8) | u16::from(target))
            }
            Some(crate::spc700::Pending::DirectReadWordLow { address, .. })
            | Some(crate::spc700::Pending::DirectReadWordHigh { address, .. })
            | Some(crate::spc700::Pending::DirectCompareWordLow { address })
            | Some(crate::spc700::Pending::DirectCompareWordHigh { address, .. })
            | Some(crate::spc700::Pending::DirectDirectWriteSource { source: address })
            | Some(crate::spc700::Pending::DirectImmediateModify { address, .. })
            | Some(crate::spc700::Pending::BranchNotDirect { address })
            | Some(crate::spc700::Pending::BranchNotDirectDecrement { address })
            | Some(crate::spc700::Pending::BranchBit { address, .. }) => {
                Some((u16::from(self.spc.flags.page) << 8) | u16::from(address))
            }
            Some(crate::spc700::Pending::Modify { address, .. })
            | Some(crate::spc700::Pending::BranchNotDirectIndexed { address })
            | Some(crate::spc700::Pending::AbsoluteBitModify { address, .. }) => Some(address),
            Some(crate::spc700::Pending::AbsoluteRead { address, .. }) => Some(address),
            None => None,
        }
    }

    /// S-CPU write to `$2140-$2143`.
    pub fn cpu_write(&mut self, port: usize, value: u8) {
        let mid = self
            .pending_io_address()
            .is_some_and(|address| (0x00F4..=0x00F7).contains(&address));
        if std::env::var_os("SNES_WRITE_MIDREAD_LOG").is_some() && mid {
            eprintln!("WM {} {} {:02X}", self.smp_clock, port, value);
        }
        let mid_poll = mid;
        if std::env::var_os("SNES_WRITE_OFFSET_LOG").is_some() {
            if let Some(cpu) = self.cpu_fixed_clock() {
                let offset = cpu as i128 - self.smp_clock as i128;
                eprintln!("WO {} {} {:02X}", offset / SMP_SCALAR as i128, port, value);
            }
        }
        if cpu_latch_time() && (!cpu_latch_cond() || mid_poll) {
            let time = self.cpu_fixed_clock().unwrap_or(self.smp_clock);
            self.cpu_write_queue.push_back((time, port & 3, value));
        } else {
            self.apu_ports[port & 3] = value;
        }
    }

    /// Enable or disable the port handshake log and clear it.
    pub fn set_port_logging(&mut self, enabled: bool) {
        self.debug.set_enabled(enabled);
    }

    /// Whether the port handshake log is capturing.
    pub fn port_logging_enabled(&self) -> bool {
        self.debug.enabled
    }

    /// Select the CX4-title schedule (S-SMP-driven pull, two-step DSP phase).
    pub fn set_cx4_schedule(&mut self, present: bool) {
        self.cx4_schedule = present;
    }

    /// Record the S-CPU master clock for the current access. ares
    /// `SMP::readIO($F4-$F7)` calls `synchronize(cpu)`, so the port read waits
    /// until the S-CPU has reached this clock.
    pub fn set_master_clock(&mut self, clock: u64, rate: u64) {
        self.cpu_master_clock = clock;
        self.master_clock_rate = rate;
        self.master_clock_valid = true;
    }

    /// S-SMP clock at the current plan position.
    ///
    /// `record_instruction` advances `smp_clock` by the whole instruction
    /// eagerly. The executed position is derived by subtracting the plan
    /// clocks that have not been drained yet, so the clock is step-granular
    /// (ares' S-SMP is suspended mid-instruction at a port read).
    fn smp_clock_at_position(&self) -> u128 {
        if self.plan.is_empty() {
            return self.smp_clock;
        }
        let total: u32 = self.plan.iter().map(|step| u32::from(step.clocks)).sum();
        // The clock before the plan may be less than the plan length only at
        // power-on (ares' SMP clock starts at 1 fixed-point unit); clamp there.
        let start = self
            .smp_clock
            .saturating_sub(u128::from(total) * SMP_SCALAR);
        let mut elapsed: u32 = self.plan[..self.plan_pos]
            .iter()
            .map(|step| u32::from(step.clocks))
            .sum();
        if let Some(step) = self.plan.get(self.plan_pos) {
            elapsed += self.plan_sub.min(u32::from(step.clocks));
        }
        start + u128::from(elapsed) * SMP_SCALAR
    }

    /// The S-SMP's scaled clock converted to master clocks, rounded up so the
    /// S-CPU running to this clock is not behind the S-SMP (ares compares the
    /// two thread clocks directly).
    pub fn smp_master_clock(&self, master_clock: u64) -> u64 {
        let scalar = SCHEDULER_SECOND / u128::from(ares_cpu_rate(master_clock));
        let fixed = self.smp_clock_at_position();
        u64::try_from(fixed.div_ceil(scalar)).unwrap_or(u64::MAX)
    }

    /// Whether the IPL ROM is currently mapped (`$FFC0-$FFFF`).
    pub fn ipl_rom_enabled(&self) -> bool {
        self.iplrom_enable
    }

    /// Whether the pending deferred read is a `$F4-$F7` port read whose clock
    /// is ahead of the S-CPU, i.e. ares would run the S-CPU forward first.
    pub fn port_read_waiting(&self) -> bool {
        if no_park() {
            return false;
        }
        if !self.master_clock_valid {
            return false;
        }
        let Some(effective) = self.pending_io_address() else {
            return false;
        };
        if !(0x00F4..=0x00F7).contains(&effective) {
            return false;
        }
        // ares compares the fixed-point thread clocks (`cpu.clock()` against
        // `smp.clock()`); flooring to master clocks can stop the S-CPU one
        // clock early and change which instruction's writes the read sees.
        let cpu_scalar = SCHEDULER_SECOND / u128::from(ares_cpu_rate(self.master_clock_rate));
        let cpu_fixed = u128::from(self.cpu_master_clock) * cpu_scalar;
        // `SNES_PORT_READ_CLOCK`: `readIO` runs after the first half access, so
        // the sampled clock is one S-SMP clock past the current plan position.
        let position = if port_read_clock() || defer_clocks() {
            self.smp_clock_at_position() + SMP_SCALAR
        } else {
            self.smp_clock_at_position()
        };
        position > cpu_fixed
    }

    /// Fixed-point S-CPU clock for the current advance, if known.
    fn cpu_fixed_clock(&self) -> Option<u128> {
        if !self.master_clock_valid {
            return None;
        }
        let scalar = SCHEDULER_SECOND / u128::from(ares_cpu_rate(self.master_clock_rate));
        Some(u128::from(self.cpu_master_clock) * scalar)
    }

    /// Master-clock target for the parked S-SMP (`SNES_SMP_WRITE_PULL` uses the
    /// port write's own clock instead of the current position).
    pub fn park_master_clock(&mut self, master_clock: u64) -> u64 {
        let fixed = self
            .park_at
            .take()
            .unwrap_or_else(|| self.smp_clock_at_position());
        let scalar = SCHEDULER_SECOND / u128::from(ares_cpu_rate(master_clock));
        u64::try_from(fixed.div_ceil(scalar)).unwrap_or(u64::MAX)
    }

    /// Value currently visible to the SPC700 on `$F4-$F7`.
    pub fn apu_port(&self, port: usize) -> u8 {
        self.apu_ports[port & 3]
    }

    /// Set a value visible to the S-CPU on `$2140-$2143` (test/debug helper).
    pub fn set_cpu_port(&mut self, port: usize, value: u8) {
        self.cpu_ports[port & 3] = value;
    }

    /// Execute one SPC700 instruction.
    pub fn step(&mut self) -> u32 {
        if self.plan_pos >= self.plan.len() {
            self.record_instruction();
        }
        let mut total = 0;
        while self.plan_pos < self.plan.len() {
            total += self.drain_unit();
        }
        total
    }

    /// Advance the S-SMP by one clock (2.050560 MHz).
    ///
    /// The system calls this from inside an S-CPU access, so an S-SMP port write
    /// commits at the exact master clock of the S-SMP access that produced it.
    pub fn tick(&mut self) -> u32 {
        self.drain_unit()
    }

    /// Execute one S-SMP instruction directly against the DSP (`SNES_SYM_DRIVER`),
    /// bypassing the plan so a DSP micro-step and an S-SMP instruction can be
    /// interleaved by the caller.
    fn step_direct(&mut self) -> bool {
        let page_flag = self.spc.flags.page;
        let dsp_target =
            if dsp_cpu_phase() && self.master_clock_valid && self.master_clock_rate != 0 {
                let scalar = SCHEDULER_SECOND / u128::from(ares_cpu_rate(self.master_clock_rate));
                Some(u128::from(self.cpu_master_clock) * scalar)
            } else {
                None
            };
        let mut bus = ApuBus {
            ram: &mut self.ram[..],
            ipl: &self.ipl,
            ipl_loaded: self.ipl_loaded,
            iplrom_enable: &mut self.iplrom_enable,
            ram_writable: &mut self.ram_writable,
            ram_disable: &mut self.ram_disable,
            timers_enable: &mut self.timers_enable,
            timers_disable: &mut self.timers_disable,
            internal_wait: &mut self.internal_wait,
            external_wait: &mut self.external_wait,
            timers: &mut self.timers,
            dsp_address: &mut self.dsp_address,
            dsp: &mut self.dsp,
            smp_clock: &mut self.smp_clock,
            dsp_clock: &mut self.dsp_clock,
            samples: &mut self.samples,
            apu_ports: &mut self.apu_ports,
            dsp_target,
            cx4_schedule: self.cx4_schedule,
            cpu_ports: &mut self.cpu_ports,
            aux4: &mut self.aux4,
            aux5: &mut self.aux5,
            timer_targets: &mut self.timer_targets,
            page_flag,
            spc_pc: self.spc.pc,
            debug: Some(&mut self.debug),
        };
        self.spc.step(&mut bus);
        // A deferred I/O operand resumes across several Spc700::step calls;
        // count the instruction only when its last pending read finishes.
        if self.spc.pending.is_none() {
            self.instructions += 1;
        }
        false
    }

    /// Mutually-resumable advance (`SNES_SYM_DRIVER`): run whole S-SMP
    /// instructions until the S-SMP reaches the S-CPU clock, advancing the DSP
    /// to the next output-sample boundary after each instruction and pulling the
    /// S-SMP forward to the DSP clock.
    /// Advance the S-SMP by `clocks` SMP clocks without credit (`SNES_POLL_LEAD`),
    /// borrowing from future credit. Returns true if it parked.
    fn lead_clocks(&mut self, clocks: u32) -> bool {
        let den = self.master_clock_rate as i64;
        for _ in 0..clocks {
            if self.drain_unit() == 0 {
                return true;
            }
            if den != 0 {
                self.apu_credit -= den;
            }
        }
        false
    }

    /// Drain the S-DSP to the current S-CPU clock (`SNES_CPU_LATCH_PARK`),
    /// covering the CPU's actual catch-up window after a park.
    pub fn sync_dsp_to_cpu_clock(&mut self) {
        if let Some(cpu) = self.cpu_fixed_clock() {
            drain_dsp_to(
                &mut self.ram[..],
                &mut self.dsp,
                &mut self.dsp_clock,
                &mut self.samples,
                cpu,
            );
        }
    }

    fn advance_symmetric(&mut self, clocks: u32, clock: u64, rate: u64) -> bool {
        const APU_UNIT_NUM: i64 = 2_050_560;
        self.set_master_clock(clock + u64::from(clocks), rate);
        self.apu_credit += i64::from(clocks) * APU_UNIT_NUM;
        let den = ares_cpu_rate(rate) as i64;
        let mut guard = 0u32;
        // Whole-instruction execution against the carried credit, with the
        // per-tick DSP pull. The instruction cost is charged back after it runs
        // so the S-SMP keeps the S-CPU's average rate (overshoot <= one
        // instruction).
        while self.apu_credit >= den && guard < 10_000_000 {
            let before = self.smp_clock;
            if self.step_direct() {
                return true;
            }
            let dlimit = self.smp_clock;
            let mut ticks = 0u32;
            while self.dsp_clock + DSP_TICK <= dlimit && ticks < 64 {
                let step_to = self.dsp_clock + DSP_TICK;
                drain_dsp_to(
                    &mut self.ram[..],
                    &mut self.dsp,
                    &mut self.dsp_clock,
                    &mut self.samples,
                    step_to,
                );
                let mut inner = 0u32;
                while self.smp_clock < self.dsp_clock && inner < 64 {
                    if self.step_direct() {
                        return true;
                    }
                    inner += 1;
                }
                ticks += 1;
            }
            guard += 1;
            let cost = self.smp_clock.saturating_sub(before).div_ceil(SMP_SCALAR) as i64;
            self.apu_credit -= cost.max(1) * den;
        }
        false
    }

    /// Execute the next instruction into a fresh micro-op timeline.
    /// Wait-state units for `address` (`SNES_SYM_ENGINE`).
    fn sym_wait(&self, address: Option<u16>) -> u32 {
        const CYCLE_WAIT: [u32; 4] = [1, 2, 5, 10];
        let selector = match address {
            None => self.internal_wait,
            Some(a) if a & 0xFFF0 == 0x00F0 || (a >= 0xFFC0 && self.iplrom_enable) => {
                self.internal_wait
            }
            _ => self.external_wait,
        };
        CYCLE_WAIT[usize::from(selector.min(3))]
    }

    /// Timer wait-state units for `address` (`SNES_SYM_ENGINE`).
    fn sym_timer(&self, address: Option<u16>) -> u32 {
        const TIMER_WAIT: [u32; 4] = [2, 4, 8, 16];
        let selector = match address {
            None => self.internal_wait,
            Some(a) if a & 0xFFF0 == 0x00F0 || (a >= 0xFFC0 && self.iplrom_enable) => {
                self.internal_wait
            }
            _ => self.external_wait,
        };
        TIMER_WAIT[usize::from(selector.min(3))]
    }

    /// S-SMP read (`SNES_SYM_ENGINE`), mirroring `ApuBus::read`.
    fn sym_read(&mut self, address: u16) -> u8 {
        match address {
            0xF0 | 0xF1 | 0xFA | 0xFB | 0xFC => 0,
            0xF2 => self.dsp_address,
            0xF3 => self.dsp.read(self.dsp_address),
            0xF4..=0xF7 => {
                let value = self.apu_ports[usize::from(address - 0xF4)];
                if std::env::var_os("SNES_SMP_READ_LOG").is_some() {
                    eprintln!(
                        "PR {} {} {}",
                        self.smp_clock,
                        usize::from(address - 0xF4),
                        value
                    );
                }
                value
            }
            0xF8 => self.aux4,
            0xF9 => self.aux5,
            0xFD..=0xFF => {
                let timer = &mut self.timers[usize::from(address - 0xFD)];
                let value = timer.stage3;
                timer.stage3 = 0;
                value
            }
            _ => {
                if self.ipl_loaded && self.iplrom_enable && address >= 0xFFC0 {
                    self.ipl[usize::from(address & 0x3F)]
                } else if self.ram_disable {
                    0x5A
                } else {
                    self.ram[usize::from(address)]
                }
            }
        }
    }

    /// S-SMP write (`SNES_SYM_ENGINE`), mirroring `ApuBus::write`.
    fn sym_write(&mut self, address: u16, value: u8) {
        if self.ram_writable && !self.ram_disable {
            self.ram[usize::from(address)] = value;
        }
        match address {
            0xF0 => {
                // ares: writes are only valid when the SPC700 P flag is clear.
                if self.spc.flags.page {
                    return;
                }
                self.timers_disable = value & 0x01 != 0;
                self.ram_writable = value & 0x02 != 0;
                self.ram_disable = value & 0x04 != 0;
                self.timers_enable = value & 0x08 != 0;
                self.external_wait = (value >> 4) & 0x03;
                self.internal_wait = (value >> 6) & 0x03;
                for timer in self.timers.iter_mut() {
                    timer.synchronize(self.timers_enable, self.timers_disable);
                }
            }
            0xF1 => {
                for (index, timer) in self.timers.iter_mut().enumerate() {
                    let enable = value & (1 << index) != 0;
                    let old_enable = timer.enable;
                    let rising = enable && !old_enable;
                    timer.enable = enable;
                    // ares SMP::writeIO 0xf1: timers 0 and 1 use
                    // if(timer.enable.raise(bit)), so only a 0->1 enable edge
                    // resets their divider and output. Timer 2 instead uses
                    // if(!timer2.enable.raise(bit2)), so a write that keeps
                    // bit 2 high (old enable already set) also resets it.
                    // A bit-2=0 write must not clear the count: a driver reads
                    // TnOUT right after disabling the timer (AccuracySNES
                    // E8.02). Every bit-2=1 write therefore resets timer 2,
                    // which also keeps the post disable->enable end state ares
                    // reaches by resetting on the disable write.
                    let reset = if index == 2 { enable } else { rising };
                    if reset {
                        timer.stage2 = 0;
                        timer.stage3 = 0;
                    }
                }
                if value & 0x10 != 0 {
                    self.apu_ports[0] = 0;
                    self.apu_ports[1] = 0;
                }
                if value & 0x20 != 0 {
                    self.apu_ports[2] = 0;
                    self.apu_ports[3] = 0;
                }
                self.iplrom_enable = value & 0x80 != 0;
            }
            0xF2 => self.dsp_address = value,
            0xF3 => {
                self.dsp.set_debug_clock(self.smp_clock);
                if std::env::var_os("SYM_DSP_LOG").is_some() {
                    eprintln!(
                        "DW {} {:04X} {:02X} {:02X}",
                        self.smp_clock, self.spc.pc, self.dsp_address, value
                    );
                }
                self.dsp.write(self.dsp_address, value);
            }
            0xF4..=0xF7 => self.cpu_ports[usize::from(address - 0xF4)] = value,
            0xF8 => self.aux4 = value,
            0xF9 => self.aux5 = value,
            0xFA..=0xFC => {
                let index = usize::from(address - 0xFA);
                self.timer_targets[index] = value;
                self.timers[index].target = value;
            }
            _ => {}
        }
    }

    /// DSP catch-up target for the engine (`SNES_DSP_LAG`/`SNES_DSP_PRIME`).
    fn sym_dsp_target(&self) -> u128 {
        let prime = std::env::var("SNES_DSP_PRIME")
            .ok()
            .and_then(|value| value.parse::<u128>().ok())
            .map_or_else(
                || default_dsp_prime(self.cx4_schedule),
                |ticks| ticks * DSP_TICK,
            );
        self.smp_clock
            .saturating_sub(u128::from(dsp_lag()) * DSP_TICK)
            .saturating_add(prime)
    }

    /// Execute one S-SMP instruction through the coroutine, answering its bus
    /// events against the shared APU state (`SNES_SYM_ENGINE`).
    ///
    /// Returns `true` when the instruction parked at a `$F4-$F7` access because
    /// the S-SMP is ahead of the S-CPU (`SNES_SYM_PULL`); the coroutine stays
    /// suspended and the next call resumes it after the S-CPU catches up.
    fn sym_instruction(&mut self) -> bool {
        use crate::spc_coroutine::{SpcEvent, SpcInput, SpcResume};
        let mut coro = SYM_CORO
            .with(|slot| slot.borrow_mut().take())
            .unwrap_or_else(crate::spc_coroutine::new_spc_coroutine);
        let mut input = if let Some(address) = self.sym_pending_read.take() {
            // The S-CPU has reached the park clock: sample the port now.
            SpcInput::Resume(SpcResume::Byte(self.sym_read(address)))
        } else if let Some((address, value)) = self.sym_pending_write.take() {
            // The S-CPU has reached the park clock: latch the port now.
            self.sym_write(address, value);
            SpcInput::Resume(SpcResume::Unit)
        } else {
            let core = std::mem::take(&mut self.spc);
            SpcInput::Start(core)
        };
        loop {
            match coro.resume(input) {
                corosensei::CoroutineResult::Yield(SpcEvent::Done(core)) => {
                    self.spc = core;
                    self.instructions += 1;
                    if dsp_instr_sync() {
                        let target = self.sym_dsp_target();
                        drain_dsp_to(
                            &mut self.ram[..],
                            &mut self.dsp,
                            &mut self.dsp_clock,
                            &mut self.samples,
                            target,
                        );
                    }
                    break;
                }
                corosensei::CoroutineResult::Yield(event) => {
                    if sym_pull() {
                        if let Some(cpu) = self.cpu_fixed_clock() {
                            if self.smp_clock > cpu {
                                // ares `SMP::readIO`/`writeIO` synchronize the
                                // S-CPU to the S-SMP clock on `$F4-$F7`.
                                match &event {
                                    SpcEvent::Read(address)
                                        if (0x00F4..=0x00F7).contains(address) =>
                                    {
                                        self.park_at = Some(self.smp_clock);
                                        self.sym_pending_read = Some(*address);
                                        SYM_CORO.with(|slot| *slot.borrow_mut() = Some(coro));
                                        return true;
                                    }
                                    SpcEvent::Write(address, value)
                                        if (0x00F4..=0x00F7).contains(address) =>
                                    {
                                        self.park_at = Some(self.smp_clock);
                                        self.sym_pending_write = Some((*address, *value));
                                        SYM_CORO.with(|slot| *slot.borrow_mut() = Some(coro));
                                        return true;
                                    }
                                    _ => {}
                                }
                            }
                        }
                    }
                    let response = match event {
                        SpcEvent::Wait(address) => SpcResume::Clocks(self.sym_wait(address)),
                        SpcEvent::Timer(address) => SpcResume::Clocks(self.sym_timer(address)),
                        SpcEvent::Read(address) => SpcResume::Byte(self.sym_read(address)),
                        SpcEvent::Write(address, value) => {
                            self.sym_write(address, value);
                            SpcResume::Unit
                        }
                        SpcEvent::StepClock(clocks) => {
                            self.smp_clock += u128::from(clocks) * SMP_SCALAR;
                            if !dsp_instr_sync() && !dsp_thread() {
                                let target = self.sym_dsp_target();
                                drain_dsp_to(
                                    &mut self.ram[..],
                                    &mut self.dsp,
                                    &mut self.dsp_clock,
                                    &mut self.samples,
                                    target,
                                );
                            }
                            SpcResume::Unit
                        }
                        SpcEvent::Advance(clocks) => {
                            for (index, timer) in self.timers.iter_mut().enumerate() {
                                let frequency: u16 = if index == 2 { 16 } else { 128 };
                                timer.step(
                                    clocks,
                                    frequency,
                                    self.timers_enable,
                                    self.timers_disable,
                                );
                            }
                            SpcResume::Unit
                        }
                        SpcEvent::Idle => SpcResume::Unit,
                        SpcEvent::Done(_) => SpcResume::Unit,
                    };
                    input = SpcInput::Resume(response);
                }
                corosensei::CoroutineResult::Return(()) => break,
            }
        }
        SYM_CORO.with(|slot| *slot.borrow_mut() = Some(coro));
        false
    }

    /// Shared-state mutual advance (`SNES_SYM_ENGINE`).
    fn advance_sym_engine(&mut self, clocks: u32, clock: u64, rate: u64) -> bool {
        if sym_stop() {
            return self.advance_sym_engine_stop(clocks, clock, rate);
        }
        const APU_UNIT_NUM: i64 = 2_050_560;
        self.set_master_clock(clock + u64::from(clocks), rate);
        self.apu_credit += i64::from(clocks) * APU_UNIT_NUM;
        let den = ares_cpu_rate(rate) as i64;
        let mut guard = 0u32;
        while self.apu_credit >= den && guard < 10_000_000 {
            let before = self.smp_clock;
            if self.sym_instruction() {
                return true;
            }
            let cost = self.smp_clock.saturating_sub(before).div_ceil(SMP_SCALAR) as i64;
            self.apu_credit -= cost.max(1) * den;
            guard += 1;
        }
        false
    }

    /// Direct, access-granularity advance (`SNES_SYM_ENGINE` + `SNES_SYM_STOP`).
    ///
    /// ares `Thread::synchronize(smp)` runs the S-SMP until its clock reaches
    /// the S-CPU clock, stopping at the first access suspension at or past it.
    /// The S-SMP is executed directly from the coroutine (no plan/speculation)
    /// and the S-DSP advances per access in execution order.
    fn advance_sym_engine_stop(&mut self, clocks: u32, clock: u64, rate: u64) -> bool {
        self.set_master_clock(clock + u64::from(clocks), rate);
        let Some(target) = self.cpu_fixed_clock() else {
            return false;
        };
        if dsp_thread() {
            return self.sym_threads_to(target);
        }
        let mut guard = 0u32;
        while self.smp_clock < target {
            match self.sym_step_to(target) {
                SymStep::Parked => return true,
                SymStep::Advanced => {}
            }
            guard += 1;
            if guard > 1_000_000 {
                break;
            }
        }
        false
    }

    /// True three-thread round-robin for the direct engine (`SNES_DSP_THREAD`).
    ///
    /// The DSP ticks one micro-step on its own clock and then pulls the S-SMP
    /// to that clock; if the S-SMP is furthest behind it runs one access.
    /// Execution is access-by-access (`sym_step_to`) so side effects happen at
    /// the real access clock, not at a speculative record time.
    fn sym_threads_to(&mut self, target: u128) -> bool {
        let phase = std::env::var("SNES_DSP_PRIME")
            .ok()
            .and_then(|value| value.parse::<u128>().ok())
            .map_or(0, |ticks| ticks * DSP_TICK);
        let dsp_target = target.saturating_add(phase);
        let mut guard = 0u32;
        loop {
            let smp = self.smp_clock;
            let dsp = self.dsp_clock;
            if smp >= target && dsp >= dsp_target {
                return false;
            }
            if dsp <= smp {
                if let Some(sample) = self.dsp.tick(&mut self.ram[..]) {
                    self.samples.push_back(sample);
                }
                self.dsp_clock += DSP_TICK;
                let mut pull = 0u32;
                while self.smp_clock < self.dsp_clock && pull < 4096 {
                    match self.sym_step_to(self.dsp_clock) {
                        SymStep::Parked => return true,
                        SymStep::Advanced => {}
                    }
                    pull += 1;
                }
            } else {
                match self.sym_step_to(target) {
                    SymStep::Parked => return true,
                    SymStep::Advanced => {}
                }
            }
            guard += 1;
            if guard > 10_000_000 {
                break;
            }
        }
        false
    }

    /// Resume the direct engine, pausing after the first `StepClock` that
    /// reaches `target` (`SNES_SYM_STOP`).
    fn sym_step_to(&mut self, target: u128) -> SymStep {
        use crate::spc_coroutine::{SpcEvent, SpcInput, SpcResume};
        let mut coro = SYM_CORO
            .with(|slot| slot.borrow_mut().take())
            .unwrap_or_else(crate::spc_coroutine::new_spc_coroutine);
        let mut input = if let Some(address) = self.sym_pending_read.take() {
            SpcInput::Resume(SpcResume::Byte(self.sym_read(address)))
        } else if let Some((address, value)) = self.sym_pending_write.take() {
            self.sym_write(address, value);
            SpcInput::Resume(SpcResume::Unit)
        } else if self.sym_paused {
            // Resume from an access-boundary pause (`StepClock` response).
            self.sym_paused = false;
            SpcInput::Resume(SpcResume::Unit)
        } else {
            let core = std::mem::take(&mut self.spc);
            SpcInput::Start(core)
        };
        loop {
            match coro.resume(input) {
                corosensei::CoroutineResult::Yield(SpcEvent::Done(core)) => {
                    self.spc = core;
                    self.instructions += 1;
                    if dsp_instr_sync() {
                        let target = self.sym_dsp_target();
                        drain_dsp_to(
                            &mut self.ram[..],
                            &mut self.dsp,
                            &mut self.dsp_clock,
                            &mut self.samples,
                            target,
                        );
                    }
                    SYM_CORO.with(|slot| *slot.borrow_mut() = Some(coro));
                    return SymStep::Advanced;
                }
                corosensei::CoroutineResult::Yield(event) => {
                    if sym_pull() {
                        if let Some(cpu) = self.cpu_fixed_clock() {
                            if self.smp_clock > cpu {
                                match &event {
                                    SpcEvent::Read(address)
                                        if (0x00F4..=0x00F7).contains(address) =>
                                    {
                                        self.park_at = Some(self.smp_clock);
                                        self.sym_pending_read = Some(*address);
                                        SYM_CORO.with(|slot| *slot.borrow_mut() = Some(coro));
                                        return SymStep::Parked;
                                    }
                                    SpcEvent::Write(address, value)
                                        if (0x00F4..=0x00F7).contains(address) =>
                                    {
                                        self.park_at = Some(self.smp_clock);
                                        self.sym_pending_write = Some((*address, *value));
                                        SYM_CORO.with(|slot| *slot.borrow_mut() = Some(coro));
                                        return SymStep::Parked;
                                    }
                                    _ => {}
                                }
                            }
                        }
                    }
                    let is_step = matches!(&event, SpcEvent::StepClock(_));
                    let response = match event {
                        SpcEvent::Wait(address) => SpcResume::Clocks(self.sym_wait(address)),
                        SpcEvent::Timer(address) => SpcResume::Clocks(self.sym_timer(address)),
                        SpcEvent::Read(address) => SpcResume::Byte(self.sym_read(address)),
                        SpcEvent::Write(address, value) => {
                            self.sym_write(address, value);
                            SpcResume::Unit
                        }
                        SpcEvent::StepClock(clocks) => {
                            self.smp_clock += u128::from(clocks) * SMP_SCALAR;
                            if !dsp_instr_sync() {
                                let target = self.sym_dsp_target();
                                drain_dsp_to(
                                    &mut self.ram[..],
                                    &mut self.dsp,
                                    &mut self.dsp_clock,
                                    &mut self.samples,
                                    target,
                                );
                            }
                            SpcResume::Unit
                        }
                        SpcEvent::Advance(clocks) => {
                            for (index, timer) in self.timers.iter_mut().enumerate() {
                                let frequency: u16 = if index == 2 { 16 } else { 128 };
                                timer.step(
                                    clocks,
                                    frequency,
                                    self.timers_enable,
                                    self.timers_disable,
                                );
                            }
                            SpcResume::Unit
                        }
                        SpcEvent::Idle => SpcResume::Unit,
                        SpcEvent::Done(_) => SpcResume::Unit,
                    };
                    if is_step {
                        // ares `SMP::step` ends with `synchronize(cpu)`: when
                        // the S-SMP has stepped past the S-CPU clock, run the
                        // S-CPU forward to it before continuing.
                        if smp_step_pull() {
                            if let Some(cpu) = self.cpu_fixed_clock() {
                                if self.smp_clock > cpu {
                                    self.park_at = Some(self.smp_clock);
                                    self.sym_paused = true;
                                    SYM_CORO.with(|slot| *slot.borrow_mut() = Some(coro));
                                    return SymStep::Parked;
                                }
                            }
                        }
                        if self.smp_clock >= target {
                            // Pause at the access suspension; keep the
                            // coroutine suspended awaiting the `StepClock`
                            // response.
                            self.sym_paused = true;
                            SYM_CORO.with(|slot| *slot.borrow_mut() = Some(coro));
                            return SymStep::Advanced;
                        }
                    }
                    input = SpcInput::Resume(response);
                }
                corosensei::CoroutineResult::Return(()) => break,
            }
        }
        SYM_CORO.with(|slot| *slot.borrow_mut() = Some(coro));
        SymStep::Advanced
    }

    /// S-SMP clock in the scheduler's fixed-point base.
    pub fn smp_fixed_clock(&self) -> u128 {
        self.smp_clock
    }

    /// S-DSP clock in the scheduler's fixed-point base.
    pub fn dsp_fixed_clock(&self) -> u128 {
        self.dsp_clock
    }

    /// Run the S-SMP for exactly one access suspension (`SNES_SYM_SCHED`).
    ///
    /// This is ares' `SMP::main` up to the `synchronize` at the end of a
    /// `wait`: the clock advances and the coroutine is suspended. The S-DSP is
    /// not advanced here; the scheduler runs it as its own thread.
    pub fn smp_step_one(&mut self) -> bool {
        use crate::spc_coroutine::{SpcEvent, SpcInput, SpcResume};
        let mut coro = SYM_CORO
            .with(|slot| slot.borrow_mut().take())
            .unwrap_or_else(crate::spc_coroutine::new_spc_coroutine);
        let mut input = if let Some(address) = self.sym_pending_read.take() {
            SpcInput::Resume(SpcResume::Byte(self.sym_read(address)))
        } else if let Some((address, value)) = self.sym_pending_write.take() {
            self.sym_write(address, value);
            SpcInput::Resume(SpcResume::Unit)
        } else if self.sym_paused {
            self.sym_paused = false;
            SpcInput::Resume(SpcResume::Unit)
        } else {
            let core = std::mem::take(&mut self.spc);
            SpcInput::Start(core)
        };
        loop {
            match coro.resume(input) {
                corosensei::CoroutineResult::Yield(SpcEvent::Done(core)) => {
                    self.spc = core;
                    self.instructions += 1;
                    SYM_CORO.with(|slot| *slot.borrow_mut() = Some(coro));
                    return true;
                }
                corosensei::CoroutineResult::Yield(event) => {
                    let is_step = matches!(&event, SpcEvent::StepClock(_));
                    let response = match event {
                        SpcEvent::Wait(address) => SpcResume::Clocks(self.sym_wait(address)),
                        SpcEvent::Timer(address) => SpcResume::Clocks(self.sym_timer(address)),
                        SpcEvent::Read(address) => SpcResume::Byte(self.sym_read(address)),
                        SpcEvent::Write(address, value) => {
                            self.sym_write(address, value);
                            SpcResume::Unit
                        }
                        SpcEvent::StepClock(clocks) => {
                            self.smp_clock += u128::from(clocks) * SMP_SCALAR;
                            SpcResume::Unit
                        }
                        SpcEvent::Advance(clocks) => {
                            for (index, timer) in self.timers.iter_mut().enumerate() {
                                let frequency: u16 = if index == 2 { 16 } else { 128 };
                                timer.step(
                                    clocks,
                                    frequency,
                                    self.timers_enable,
                                    self.timers_disable,
                                );
                            }
                            SpcResume::Unit
                        }
                        SpcEvent::Idle => SpcResume::Unit,
                        SpcEvent::Done(_) => SpcResume::Unit,
                    };
                    if is_step {
                        SYM_CORO.with(|slot| *slot.borrow_mut() = Some(coro));
                        return true;
                    }
                    input = SpcInput::Resume(response);
                }
                corosensei::CoroutineResult::Return(()) => break,
            }
        }
        SYM_CORO.with(|slot| *slot.borrow_mut() = Some(coro));
        false
    }

    /// Advance the S-DSP by exactly one micro-step (`SNES_SYM_SCHED`).
    pub fn dsp_step_one(&mut self) {
        if let Some(sample) = self.dsp.tick(&mut self.ram) {
            self.samples.push_back(sample);
            if self.samples.len() > 16_384 {
                self.samples.pop_front();
            }
        }
        self.dsp_clock += DSP_TICK;
    }

    /// Advance the S-DSP by one whole 32-step sample, mirroring ares
    /// `DSP::main` being atomic in the cooperative scheduler.
    pub fn dsp_step_sample(&mut self) {
        for _ in 0..32 {
            self.dsp_step_one();
        }
    }

    fn record_instruction(&mut self) {
        if spc_coro() {
            self.record_instruction_coro();
            return;
        }
        self.plan.clear();
        self.plan_pos = 0;
        self.plan_sub = 0;
        self.debug.spc_instruction = self.instructions;
        let entry_pc = self.spc.pc;
        let page_flag = self.spc.flags.page;
        // The S-SMP's logical time is exactly its retired access units.
        let mut plan = std::mem::take(&mut self.plan);
        {
            // SNES_DSP_CPU_PHASE: target derived from the S-CPU clock.
            let dsp_target =
                if dsp_cpu_phase() && self.master_clock_valid && self.master_clock_rate != 0 {
                    let scalar =
                        SCHEDULER_SECOND / u128::from(ares_cpu_rate(self.master_clock_rate));
                    Some(u128::from(self.cpu_master_clock) * scalar)
                } else {
                    None
                };
            let mut bus = ApuBus {
                ram: &mut self.ram[..],
                ipl: &self.ipl,
                ipl_loaded: self.ipl_loaded,
                iplrom_enable: &mut self.iplrom_enable,
                ram_writable: &mut self.ram_writable,
                ram_disable: &mut self.ram_disable,
                timers_enable: &mut self.timers_enable,
                timers_disable: &mut self.timers_disable,
                internal_wait: &mut self.internal_wait,
                external_wait: &mut self.external_wait,
                timers: &mut self.timers,
                dsp_address: &mut self.dsp_address,
                dsp: &mut self.dsp,
                smp_clock: &mut self.smp_clock,
                dsp_clock: &mut self.dsp_clock,
                samples: &mut self.samples,
                apu_ports: &mut self.apu_ports,
                dsp_target,
                cx4_schedule: self.cx4_schedule,
                cpu_ports: &mut self.cpu_ports,
                aux4: &mut self.aux4,
                aux5: &mut self.aux5,
                timer_targets: &mut self.timer_targets,
                page_flag,
                spc_pc: self.spc.pc,
                debug: Some(&mut self.debug),
            };
            let mut recorder = RecordBus {
                inner: &mut bus,
                plan: &mut plan,
                units: 0,
            };
            self.spc.step(&mut recorder);
        }
        if dsp_instr_sync() {
            drain_dsp_to(
                &mut self.ram[..],
                &mut self.dsp,
                &mut self.dsp_clock,
                &mut self.samples,
                self.smp_clock,
            );
        }
        let pending_address = self.pending_io_address();
        let deferred = if let Some(effective) = pending_address {
            // ares `SMP::wait`: the I/O window uses the internal wait selector.
            const CYCLE_WAIT: [u8; 4] = [1, 2, 5, 10];
            let clocks = CYCLE_WAIT[usize::from(self.internal_wait.min(3))] * 2;
            let split = effective & 0xFFFC == 0x00F4;
            if defer_clocks() {
                // The read is replayed at drain time; account its clocks now
                // so the plan total, eager clock and execution position agree.
                let timer = {
                    let mut bus = self.event_bus(false, self.spc.pc);
                    bus.timer_cycles(Some(effective))
                };
                let mut bus = self.event_bus(false, self.spc.pc);
                bus.step_clock(u32::from(clocks));
                bus.advance(timer);
            }
            plan.push(PlanStep {
                clocks,
                port_write: None,
                deferred: true,
                split,
                dsp_write: None,
            });
            true
        } else {
            false
        };
        if plan.is_empty() && !deferred {
            plan.push(PlanStep {
                clocks: 2,
                port_write: None,
                deferred: false,
                split: false,
                dsp_write: None,
            });
        }
        self.debug.trace_recorded = false;
        if self.debug.enabled && self.debug.trace.len() < 6_000_000 {
            let clocks: u32 = plan.iter().map(|step| u32::from(step.clocks)).sum();
            let tick = u64::try_from(self.smp_clock / SMP_SCALAR).unwrap_or(u64::MAX);
            self.debug.trace.push((tick, entry_pc, clocks));
            self.debug.trace_recorded = true;
        }
        self.plan = plan;
        if !deferred {
            self.instructions += 1;
        }
    }

    /// Build an `ApuBus` for one recorded event (the SPC700 is moved out, so the
    /// whole `self` borrow is free).
    fn event_bus(&mut self, page_flag: bool, spc_pc: u16) -> ApuBus<'_> {
        let dsp_target =
            if dsp_cpu_phase() && self.master_clock_valid && self.master_clock_rate != 0 {
                let scalar = SCHEDULER_SECOND / u128::from(ares_cpu_rate(self.master_clock_rate));
                Some(u128::from(self.cpu_master_clock) * scalar)
            } else {
                None
            };
        ApuBus {
            ram: &mut self.ram[..],
            ipl: &self.ipl,
            ipl_loaded: self.ipl_loaded,
            iplrom_enable: &mut self.iplrom_enable,
            ram_writable: &mut self.ram_writable,
            ram_disable: &mut self.ram_disable,
            timers_enable: &mut self.timers_enable,
            timers_disable: &mut self.timers_disable,
            internal_wait: &mut self.internal_wait,
            external_wait: &mut self.external_wait,
            timers: &mut self.timers,
            dsp_address: &mut self.dsp_address,
            dsp: &mut self.dsp,
            smp_clock: &mut self.smp_clock,
            dsp_clock: &mut self.dsp_clock,
            samples: &mut self.samples,
            apu_ports: &mut self.apu_ports,
            dsp_target,
            cx4_schedule: self.cx4_schedule,
            cpu_ports: &mut self.cpu_ports,
            aux4: &mut self.aux4,
            aux5: &mut self.aux5,
            timer_targets: &mut self.timer_targets,
            page_flag,
            spc_pc,
            debug: Some(&mut self.debug),
        }
    }

    /// Record one instruction by driving the per-access coroutine recorder.
    fn record_instruction_coro(&mut self) {
        use crate::spc_coroutine::{SpcEvent, SpcInput, SpcResume};
        self.plan.clear();
        self.plan_pos = 0;
        self.plan_sub = 0;
        self.debug.spc_instruction = self.instructions;
        let entry_pc = self.spc.pc;
        let mut plan = std::mem::take(&mut self.plan);
        let spc = std::mem::take(&mut self.spc);
        let spc_pc = spc.pc;
        let mut coroutine = SPC_CORO
            .with(|slot| slot.borrow_mut().take())
            .unwrap_or_else(crate::spc_coroutine::new_spc_coroutine);
        let mut input = SpcInput::Start(spc);
        let mut wait: u32 = 1;
        let mut returned = None;
        while let corosensei::CoroutineResult::Yield(event) = coroutine.resume(input) {
            {
                {
                    input = SpcInput::Resume(match event {
                        SpcEvent::Wait(address) => {
                            let value = {
                                let mut bus = self.event_bus(false, spc_pc);
                                bus.wait_cycles(address)
                            };
                            wait = value;
                            SpcResume::Clocks(value)
                        }
                        SpcEvent::Timer(address) => {
                            let value = {
                                let mut bus = self.event_bus(false, spc_pc);
                                bus.timer_cycles(address)
                            };
                            SpcResume::Clocks(value)
                        }
                        SpcEvent::StepClock(clocks) => {
                            let mut bus = self.event_bus(false, spc_pc);
                            bus.step_clock(clocks);
                            SpcResume::Unit
                        }
                        SpcEvent::Advance(clocks) => {
                            let mut bus = self.event_bus(false, spc_pc);
                            bus.advance(clocks);
                            SpcResume::Unit
                        }
                        SpcEvent::Read(address) => {
                            let value = {
                                let mut bus = self.event_bus(false, spc_pc);
                                bus.read(address)
                            };
                            plan.push(PlanStep {
                                clocks: (wait * 2) as u8,
                                port_write: None,
                                deferred: false,
                                split: false,
                                dsp_write: None,
                            });
                            SpcResume::Byte(value)
                        }
                        SpcEvent::Write(address, value) => {
                            let mut bus = self.event_bus(false, spc_pc);
                            if (0xF4..=0xF7).contains(&address) {
                                bus.write_ram(address, value);
                                plan.push(PlanStep {
                                    clocks: (wait * 2) as u8,
                                    port_write: Some(((address - 0xF4) as u8, value)),
                                    deferred: false,
                                    split: false,
                                    dsp_write: None,
                                });
                            } else if address == 0x00F3 && dsp_late() {
                                bus.write_ram(address, value);
                                let dsp_address = *bus.dsp_address;
                                plan.push(PlanStep {
                                    clocks: (wait * 2) as u8,
                                    port_write: None,
                                    deferred: false,
                                    split: false,
                                    dsp_write: Some((dsp_address, value)),
                                });
                            } else {
                                bus.write(address, value);
                                plan.push(PlanStep {
                                    clocks: (wait * 2) as u8,
                                    port_write: None,
                                    deferred: false,
                                    split: false,
                                    dsp_write: None,
                                });
                            }
                            SpcResume::Unit
                        }
                        SpcEvent::Idle => {
                            plan.push(PlanStep {
                                clocks: (wait * 2) as u8,
                                port_write: None,
                                deferred: false,
                                split: false,
                                dsp_write: None,
                            });
                            SpcResume::Unit
                        }
                        SpcEvent::Done(core) => {
                            returned = Some(core);
                            break;
                        }
                    });
                }
            }
        }
        SPC_CORO.with(|slot| *slot.borrow_mut() = Some(coroutine));
        if let Some(core) = returned {
            self.spc = core;
        }
        if dsp_instr_sync() {
            drain_dsp_to(
                &mut self.ram[..],
                &mut self.dsp,
                &mut self.dsp_clock,
                &mut self.samples,
                self.smp_clock,
            );
        }
        let pending_address = self.pending_io_address();
        let deferred = if let Some(effective) = pending_address {
            // ares `SMP::wait`: the I/O window uses the internal wait selector.
            const CYCLE_WAIT: [u8; 4] = [1, 2, 5, 10];
            let clocks = CYCLE_WAIT[usize::from(self.internal_wait.min(3))] * 2;
            let split = effective & 0xFFFC == 0x00F4;
            if defer_clocks() {
                // The read is replayed at drain time; account its clocks now
                // so the plan total, eager clock and execution position agree.
                let timer = {
                    let mut bus = self.event_bus(false, self.spc.pc);
                    bus.timer_cycles(Some(effective))
                };
                let mut bus = self.event_bus(false, self.spc.pc);
                bus.step_clock(u32::from(clocks));
                bus.advance(timer);
            }
            plan.push(PlanStep {
                clocks,
                port_write: None,
                deferred: true,
                split,
                dsp_write: None,
            });
            true
        } else {
            false
        };
        if plan.is_empty() && !deferred {
            plan.push(PlanStep {
                clocks: 2,
                port_write: None,
                deferred: false,
                split: false,
                dsp_write: None,
            });
        }
        self.debug.trace_recorded = false;
        if self.debug.enabled && self.debug.trace.len() < 6_000_000 {
            let clocks: u32 = plan.iter().map(|step| u32::from(step.clocks)).sum();
            let tick = u64::try_from(self.smp_clock / SMP_SCALAR).unwrap_or(u64::MAX);
            self.debug.trace.push((tick, entry_pc, clocks));
            self.debug.trace_recorded = true;
        }
        self.plan = plan;
        if !deferred {
            self.instructions += 1;
        }
    }

    /// Perform the deferred I/O read at its own access clock, then apply the
    /// instruction's ALU/transfer step.
    fn resume_deferred_read(&mut self) {
        if self.spc.pending.is_none() {
            return;
        }
        let page_flag = self.spc.flags.page;
        // SNES_DSP_CPU_PHASE: target derived from the S-CPU clock.
        let dsp_target =
            if dsp_cpu_phase() && self.master_clock_valid && self.master_clock_rate != 0 {
                let scalar = SCHEDULER_SECOND / u128::from(ares_cpu_rate(self.master_clock_rate));
                Some(u128::from(self.cpu_master_clock) * scalar)
            } else {
                None
            };
        let mut bus = ApuBus {
            ram: &mut self.ram[..],
            ipl: &self.ipl,
            ipl_loaded: self.ipl_loaded,
            iplrom_enable: &mut self.iplrom_enable,
            ram_writable: &mut self.ram_writable,
            ram_disable: &mut self.ram_disable,
            timers_enable: &mut self.timers_enable,
            timers_disable: &mut self.timers_disable,
            internal_wait: &mut self.internal_wait,
            external_wait: &mut self.external_wait,
            timers: &mut self.timers,
            dsp_address: &mut self.dsp_address,
            dsp: &mut self.dsp,
            smp_clock: &mut self.smp_clock,
            dsp_clock: &mut self.dsp_clock,
            samples: &mut self.samples,
            apu_ports: &mut self.apu_ports,
            dsp_target,
            cx4_schedule: self.cx4_schedule,
            cpu_ports: &mut self.cpu_ports,
            aux4: &mut self.aux4,
            aux5: &mut self.aux5,
            timer_targets: &mut self.timer_targets,
            page_flag,
            spc_pc: self.spc.pc,
            debug: Some(&mut self.debug),
        };
        let mut continuation = Vec::new();
        {
            let mut recorder = ContinuationBus {
                inner: &mut bus,
                plan: &mut continuation,
                skip_reads: 1,
                defer_first_clocks: defer_clocks(),
                first_access_started: false,
                first_clock_pairs: 0,
                suppress_advance: false,
            };
            self.spc.step(&mut recorder);
        }
        // The deferred read was the last step the recorder produced; the
        // accesses the recorder never saw (the rest of the instruction) follow
        // it on the timeline.
        self.plan.extend(continuation);
        if let Some(effective) = self.pending_io_address() {
            // The continuation stopped at a second I/O read (a direct-direct
            // compare where both operands are I/O). Schedule its deferred step
            // after the accesses already appended above.
            const CYCLE_WAIT: [u8; 4] = [1, 2, 5, 10];
            let clocks = CYCLE_WAIT[usize::from(self.internal_wait.min(3))] * 2;
            let split = effective & 0xFFFC == 0x00F4;
            if defer_clocks() {
                // Account the second deferred access's clocks now, like the
                // first deferred read is accounted at record time, so its
                // replay suppresses them rather than advancing them twice.
                let timer = {
                    let mut bus = self.event_bus(false, self.spc.pc);
                    bus.timer_cycles(Some(effective))
                };
                let mut bus = self.event_bus(false, self.spc.pc);
                bus.step_clock(u32::from(clocks));
                bus.advance(timer);
            }
            self.plan.push(PlanStep {
                clocks,
                port_write: None,
                deferred: true,
                split,
                dsp_write: None,
            });
        } else {
            // ares `SMP::step` synchronizes the S-DSP once per instruction
            // (`SNES_DSP_INSTR_SYNC`). The continuation advanced the S-SMP
            // clock without draining the S-DSP, so drain it here as the record
            // pass does, or the DSP stays behind the completed instruction.
            if dsp_instr_sync() {
                drain_dsp_to(
                    &mut self.ram[..],
                    &mut self.dsp,
                    &mut self.dsp_clock,
                    &mut self.samples,
                    self.smp_clock,
                );
            }
            self.instructions += 1;
        }
        if self.debug.enabled && self.debug.trace_recorded {
            // The trace entry was pushed at record time with only the deferred
            // step's clocks; include the continuation appended by this resume
            // (and the optional second deferred step). At the trace limit no
            // entry was appended, so the previous instruction's entry must not
            // be rewritten.
            let clocks: u32 = self.plan.iter().map(|step| u32::from(step.clocks)).sum();
            if let Some(entry) = self.debug.trace.last_mut() {
                entry.2 = clocks;
            }
        }
    }

    /// Drain one SMP clock from the recorded timeline.
    ///
    /// ares runs the S-SMP as a cooperative thread synchronized on every S-CPU
    /// step, so an S-CPU port poll observes exactly the SMP writes committed up
    /// to that master instant. Advancing one clock at a time (instead of one
    /// two-clock access unit) keeps a port write's visibility window to a single
    /// SMP clock.
    /// Port index of the pending deferred read, if it is `$F4-$F7`.
    fn pending_read_port(&self) -> Option<usize> {
        let address = self.pending_io_address()?;
        if (0x00F4..=0x00F7).contains(&address) {
            Some(usize::from(address - 0x00F4))
        } else {
            None
        }
    }

    fn drain_unit(&mut self) -> u32 {
        if smp_step_pull() {
            // ares `SMP::step` ends with `synchronize(cpu)`: if the S-SMP is
            // ahead of the S-CPU, run the S-CPU forward to the S-SMP clock
            // before the S-SMP continues.
            if let Some(cpu) = self.cpu_fixed_clock() {
                let position = self.smp_clock_at_position();
                if position > cpu {
                    self.park_at = Some(position);
                    return 0;
                }
            }
        }
        if cpu_latch_time() {
            let now = self.smp_clock_at_position();
            while let Some(&(time, port, value)) = self.cpu_write_queue.front() {
                if time <= now {
                    self.apu_ports[port] = value;
                    self.cpu_write_queue.pop_front();
                } else {
                    break;
                }
            }
        }
        if self.plan_pos >= self.plan.len() {
            // ares' SMP thread entry synchronizes the S-CPU to the S-SMP clock
            // before executing each instruction (`Thread::Enter`).
            if smp_entry_pull() {
                let position = self.smp_clock_at_position();
                if let Some(cpu) = self.cpu_fixed_clock() {
                    if position > cpu {
                        self.park_at = Some(position);
                        return 0;
                    }
                }
            }
            self.record_instruction();
        }
        if dsp_late() {
            let pos = self.smp_clock_at_position();
            drain_dsp_to(
                &mut self.ram[..],
                &mut self.dsp,
                &mut self.dsp_clock,
                &mut self.samples,
                pos,
            );
        }
        let step = self.plan[self.plan_pos];
        if step.deferred {
            let clocks = u32::from(step.clocks);
            let resume_at = if step.split { clocks / 2 } else { clocks };
            // ares `SMP::readIO($F4-$F7)` synchronizes the S-CPU forward to
            // the S-SMP clock before sampling the port. Park the read until
            // the S-CPU catches up; the system runs CPU instructions in the
            // meantime (the S-SMP clock is frozen, so this terminates).
            if self.plan_sub + 1 == resume_at && self.port_read_waiting() {
                if port_read_clock() || defer_clocks() {
                    // The read samples after the first half access; the S-CPU
                    // must reach that clock (ares `readIO` -> `synchronize(cpu)`).
                    self.park_at = Some(self.smp_clock_at_position() + SMP_SCALAR);
                }
                return 0;
            }
        }
        // `SNES_SMP_WRITE_PULL`: ares' `SMP::writeIO($F4-$F7)` synchronizes the
        // S-CPU forward to the S-SMP clock before latching the port. Park on
        // the write's own clock and let the S-CPU catch up first.
        if smp_write_pull()
            && (!lead_after_boot() || !self.iplrom_enable)
            && step.port_write.is_some()
            && self.plan_sub + 1 >= u32::from(step.clocks)
        {
            let write_at = self.smp_clock_at_position() + SMP_SCALAR;
            if let Some(cpu_fixed) = self.cpu_fixed_clock() {
                if write_at > cpu_fixed {
                    self.park_at = Some(write_at);
                    return 0;
                }
            }
        }
        self.units += 1;
        self.plan_sub += 1;
        if step.deferred {
            let clocks = u32::from(step.clocks);
            let resume_at = if step.split { clocks / 2 } else { clocks };
            if self.plan_sub == resume_at {
                if cpu_latch_time() && cpu_latch_park() {
                    if let Some(port) = self.pending_read_port() {
                        let now = self.smp_clock_at_position();
                        let window_end = if cpu_latch_park_window() {
                            now + u128::from(clocks - resume_at) * SMP_SCALAR
                        } else {
                            u128::MAX
                        };
                        if let Some(&(time, _, _)) = self
                            .cpu_write_queue
                            .iter()
                            .find(|(time, p, _)| *p == port && *time > now && *time <= window_end)
                        {
                            // Keep the S-DSP advancing to the park target while
                            // the S-CPU runs forward, so no samples are lost.
                            drain_dsp_to(
                                &mut self.ram[..],
                                &mut self.dsp,
                                &mut self.dsp_clock,
                                &mut self.samples,
                                time,
                            );
                            self.park_at = Some(time);
                            return 0;
                        }
                    }
                }
                self.resume_deferred_read();
            }
        }
        if self.plan_sub >= u32::from(step.clocks) {
            if let Some((addr, value)) = step.dsp_write {
                if dsp_late() {
                    let pos = self.smp_clock_at_position();
                    drain_dsp_to(
                        &mut self.ram[..],
                        &mut self.dsp,
                        &mut self.dsp_clock,
                        &mut self.samples,
                        pos,
                    );
                }
                self.dsp.set_debug_clock(self.smp_clock_at_position());
                self.dsp.write(addr, value);
            }
            if let Some((port, value)) = step.port_write {
                // S-SMP -> S-CPU latch ($2140-$2143), committed at the end of
                // the access, which is when the S-CPU can observe it.
                if smp_latch_queue() {
                    let time = self.smp_clock_at_position();
                    self.smp_write_queue
                        .push_back((time, usize::from(port), value));
                } else {
                    self.cpu_ports[usize::from(port)] = value;
                }
                let clock = self.debug.clock;
                self.debug.record_smp_write(clock, port, value);
            }
            self.plan_pos += 1;
            self.plan_sub = 0;
        }
        if dsp_late() {
            let pos = self.smp_clock_at_position();
            drain_dsp_to(
                &mut self.ram[..],
                &mut self.dsp,
                &mut self.dsp_clock,
                &mut self.samples,
                pos,
            );
        }
        1
    }

    /// Number of queued DSP samples.
    pub fn sample_count(&self) -> usize {
        self.samples.len()
    }

    /// Drain queued DSP samples.
    pub fn drain_samples(&mut self) -> impl Iterator<Item = Sample> + '_ {
        self.samples.drain(..)
    }

    /// Append samples produced by an external S-DSP thread.
    pub fn push_samples(&mut self, samples: impl IntoIterator<Item = Sample>) {
        self.samples.extend(samples);
    }

    /// Timer internals for diagnostics: `(stage0, stage1, stage2, stage3,
    /// target, enable)`.
    pub fn timer_state(&self, index: usize) -> (u16, bool, u8, u8, u8, bool) {
        let timer = &self.timers[index];
        (
            timer.stage0,
            timer.stage1,
            timer.stage2,
            timer.stage3,
            timer.target,
            timer.enable,
        )
    }

    /// Global timer enable/disable latches for diagnostics.
    pub const fn timer_latches(&self) -> (bool, bool) {
        (self.timers_enable, self.timers_disable)
    }

    /// Queued DSP samples without draining them.
    pub fn samples(&self) -> &VecDeque<Sample> {
        &self.samples
    }

    /// Whether the heap-backed APU RAM has its expected size.
    ///
    /// Deserialized save states carry a variable-length boxed slice; a corrupt
    /// blob must be rejected before indexing panics.
    pub(crate) fn state_lengths_valid(&self) -> bool {
        self.ram.len() == APU_RAM_SIZE
    }

    /// Run the S-SMP until at least `cycles` 2.050560 MHz clocks have elapsed.
    pub fn run_cycles(&mut self, cycles: u64) -> u64 {
        let mut total = 0;
        while total < cycles {
            total += u64::from(self.drain_unit());
        }
        total
    }

    /// Advance the S-SMP by `clocks` master clocks, one S-SMP clock at a time.
    ///
    /// This is ares `Thread::synchronize` for the S-SMP: the credit is carried
    /// as an exact rational (`clocks * 2_050_560 / rate`) so the S-SMP stops at
    /// the precise master clock rather than at an instruction boundary.
    ///
    /// Returns `true` when the S-SMP parked at a `$F4-$F7` read whose sample
    /// clock is ahead of the S-CPU. The remaining credit is carried, so the
    /// next advance (after the S-CPU has caught up) resumes at the same sample.
    pub fn advance_master_clock(&mut self, clocks: u32, clock: u64, rate: u64) -> bool {
        if sym_engine() {
            return self.advance_sym_engine(clocks, clock, rate);
        }
        if sym_driver() {
            return self.advance_symmetric(clocks, clock, rate);
        }
        if clock_sync() || self.cx4_schedule {
            // ares `Thread::synchronize(smp)` with no carried credit: run the
            // S-SMP to the first suspension point at or past the S-CPU clock.
            self.set_master_clock(clock + u64::from(clocks), rate);
            let den = ares_cpu_rate(rate) as i64;
            let Some(target) = self.cpu_fixed_clock() else {
                return false;
            };
            return self.sync_smp_to(den, target);
        }
        const APU_UNIT_NUM: i64 = 2_050_560;
        let den = ares_cpu_rate(rate) as i64;
        self.set_master_clock(clock + u64::from(clocks), rate);
        self.apu_credit += i64::from(clocks) * APU_UNIT_NUM;
        while self.apu_credit >= den {
            if self.drain_unit() == 0 {
                return true;
            }
            self.apu_credit -= den;
        }
        if let Some(pct) = smp_ceil_threshold() {
            if self.apu_credit > 0 && self.apu_credit * 100 > den * pct {
                if self.drain_unit() == 0 {
                    return true;
                }
                self.apu_credit -= den;
            }
        }
        if (smp_access_stop() || smp_instr_stop() || per_access_mutual())
            && (!lead_after_boot() || !self.iplrom_enable)
        {
            if smp_instr_stop() {
                // Legacy whole-instruction cadence (`SNES_PORT_LEAD` family).
                while self.plan_sub != 0 || self.plan_pos < self.plan.len() {
                    if self.drain_unit() == 0 {
                        return true;
                    }
                    self.apu_credit -= den;
                }
            } else if let Some(target) = self.cpu_fixed_clock() {
                // ares runs the S-SMP to the first suspension point at or past
                // the S-CPU clock; carry the overdraft as negative credit.
                return self.sync_smp_to(den, target);
            }
        }
        false
    }

    /// Advance the S-SMP to the first suspension point at or past `target`.
    ///
    /// ares' `Thread::synchronize(smp)` switches to the S-SMP and lets it run
    /// until its clock is at or past the S-CPU clock. The S-SMP only suspends
    /// at the end of a bus access (`SMP::step` -> `synchronize`) and, for a
    /// split `$F4-$F7` access, at the read clock between the two half accesses
    /// (`readIO` -> `synchronize(cpu)`). The move is therefore "to the next
    /// suspension point", never a partial access: stopping one clock at a time
    /// would leave the S-SMP mid-access at a position ares never visits.
    /// Returns `true` if the S-SMP parked on a pending port read.
    fn sync_smp_to(&mut self, den: i64, target: u128) -> bool {
        let mut guard = 0u32;
        loop {
            if self.plan_pos >= self.plan.len() {
                self.record_instruction();
            }
            let Some(step) = self.plan.get(self.plan_pos).copied() else {
                break;
            };
            if smp_port_stop() && step.port_write.is_none() && !(step.deferred && step.split) {
                // Keep the carried-credit floor for non-port accesses.
                break;
            }
            if self.smp_clock_at_position() >= target {
                break;
            }
            let clocks = u32::from(step.clocks);
            // ares' S-SMP suspends at the end of every bus access (`SMP::step`
            // -> `synchronize`). The split read's `readIO` only *pulls the CPU*
            // when the S-SMP is ahead; it does not stop the S-SMP, so the
            // midpoint is not a suspension for a CPU-side synchronize.
            let suspension = clocks;
            // Drain only the remainder of *this* access: `plan_sub` resets to
            // zero when the access completes, so a loop on `plan_sub` alone
            // would keep running into the next access forever.
            let mut remaining = suspension.saturating_sub(self.plan_sub);
            while remaining > 0 {
                if self.drain_unit() == 0 {
                    return true;
                }
                self.apu_credit -= den;
                remaining -= 1;
            }
            guard += 1;
            if guard > 200_000 {
                break;
            }
        }
        false
    }

    /// Extend the S-SMP to the first suspension point at or past the S-CPU
    /// clock, starting a new access if the S-SMP is at a step boundary.
    ///
    /// This is ares' `Thread::synchronize(smp)` cadence as seen from an S-CPU
    /// bus access: `CPU::step` runs the S-SMP until its clock reaches the S-CPU
    /// clock, and the S-SMP only suspends at access ends (and, for a split
    /// `$F4-$F7` access, at the read clock). Used by `SNES_WRITE_ACCESS_STOP`
    /// before a `$2140-$2143` write latches so the write commits after the same
    /// S-SMP accesses ares runs. Returns `true` if the S-SMP parked.
    fn finish_access_to_cpu(&mut self, clock: u64, rate: u64) -> bool {
        let den = ares_cpu_rate(rate) as i64;
        self.set_master_clock(clock, rate);
        let Some(cpu) = self.cpu_fixed_clock() else {
            return false;
        };
        let parked = self.sync_smp_to(den, cpu);
        if credit_reset() {
            // ares has no carried credit: after `Thread::synchronize(smp)` the
            // threads are co-located in time, so drop the fractional remainder.
            self.apu_credit = 0;
        }
        parked
    }

    /// Resume a `$F4-$F7` access parked by [`Self::sync_smp_to`] once the S-CPU
    /// has reached the park clock.
    ///
    /// ares' `readIO`/`writeIO` block inside `synchronize(cpu)`; when the S-CPU
    /// thread arrives at the S-SMP clock the blocked access continues with no
    /// additional time credit, because the two threads are now co-located. The
    /// replay was stopped one unit before the access resumed, so one unit
    /// completes it and lets the DSP follow through the same path.
    fn resume_park(&mut self, clock: u64, rate: u64) -> bool {
        self.set_master_clock(clock, rate);
        self.drain_unit() == 0
    }

    /// Finish the S-SMP instruction currently in progress (`SNES_PORT_LEAD`).
    ///
    /// ares synchronizes the S-SMP to the S-CPU clock at a `$2140-$2143`
    /// access by running whole instructions until the S-SMP clock is at or
    /// past the S-CPU clock. The overdraft is left as negative credit so the
    /// S-CPU subsequently runs without advancing the S-SMP until it catches
    /// up. Returns `true` if the instruction parked on a deferred port read.
    fn finish_instruction(&mut self, clock: u64, rate: u64) -> bool {
        let den = ares_cpu_rate(rate) as i64;
        self.set_master_clock(clock, rate);
        // ares `Thread::synchronize` only runs while the S-SMP is behind the
        // S-CPU clock; once it has overshot (negative credit) it does nothing.
        if self.apu_credit < 0 {
            return false;
        }
        // ares' `Thread::synchronize` runs whole instructions while the target
        // thread is still behind, so catch up fully rather than stopping after
        // one instruction.
        let cpu_fixed = self.cpu_fixed_clock();
        for _ in 0..1024 {
            if self.plan_pos >= self.plan.len() {
                self.record_instruction();
            }
            while self.plan_pos < self.plan.len() {
                if self.drain_unit() == 0 {
                    return true;
                }
                self.apu_credit -= den;
            }
            match cpu_fixed {
                Some(target) if self.smp_clock_at_position() < target => continue,
                _ => break,
            }
        }
        false
    }

    /// Test hook: pre-load master-clock credit so a `$F4-$F7` read parks with
    /// the S-CPU behind the S-SMP (the only case ares synchronizes the S-CPU).
    #[cfg(test)]
    pub(crate) fn add_credit(&mut self, clocks: u32) {
        self.apu_credit += i64::from(clocks) * 2_050_560;
    }
}

struct ApuBus<'a> {
    ram: &'a mut [u8],
    ipl: &'a [u8; IPL_SIZE],
    ipl_loaded: bool,
    iplrom_enable: &'a mut bool,
    ram_writable: &'a mut bool,
    ram_disable: &'a mut bool,
    timers_enable: &'a mut bool,
    timers_disable: &'a mut bool,
    internal_wait: &'a mut u8,
    external_wait: &'a mut u8,
    timers: &'a mut [Timer; 3],
    dsp_address: &'a mut u8,
    dsp: &'a mut Dsp,
    smp_clock: &'a mut u128,
    dsp_clock: &'a mut u128,
    samples: &'a mut VecDeque<Sample>,
    apu_ports: &'a mut [u8; 4],
    /// S-CPU-derived DSP target (`SNES_DSP_CPU_PHASE`), shared base.
    dsp_target: Option<u128>,
    /// Cartridge is a CX4 title (selects the S-SMP-driven schedule + phase).
    cx4_schedule: bool,
    cpu_ports: &'a mut [u8; 4],
    aux4: &'a mut u8,
    aux5: &'a mut u8,
    timer_targets: &'a mut [u8; 3],
    page_flag: bool,
    /// Debug: PC of the instruction being recorded.
    spc_pc: u16,
    /// Debug: port handshake log, absent in the unit-test buses.
    debug: Option<&'a mut PortDebug>,
}

impl ApuBus<'_> {
    /// Advance the S-DSP by `clocks` S-SMP clocks (ares `SMP::step` +
    /// `Thread::synchronize(dsp)`).
    ///
    /// Advance the S-DSP by `clocks` S-SMP clocks (ares `SMP::step` +
    /// `Thread::synchronize(dsp)`).
    ///
    /// Both thread clocks use the ares fixed-point base and integer scalars,
    /// and a micro-step runs while the DSP clock is behind the S-SMP clock.
    /// This derives the DSP phase instead of assuming two S-SMP clocks per
    /// micro-step: because `24 * DSP_SCALAR` is four fixed-point units less
    /// than two `SMP_SCALAR`s, the first synchronization runs one extra tick
    /// and the DSP stays one micro-step ahead, exactly as ares does.
    /// Advance the S-SMP clock without draining the S-DSP (`SNES_DSP_LATE`).
    fn advance_smp_clock(&mut self, clocks: u32) {
        *self.smp_clock += u128::from(clocks) * SMP_SCALAR;
    }

    fn step_dsp_clock(&mut self, clocks: u32) {
        *self.smp_clock += u128::from(clocks) * SMP_SCALAR;
        let target = match self.dsp_target {
            Some(t) => t,
            None => *self.smp_clock,
        };
        let target = target.saturating_sub(u128::from(dsp_lag()) * DSP_TICK);
        // Default DSP catch-up phase: none for the plan/credit schedule (the
        // six non-CX4 reference titles are bit-exact at phase 0), two
        // micro-steps for the CX4 schedule (MMX2 is bit-exact there).
        // `SNES_DSP_PRIME` overrides it.
        let prime = std::env::var("SNES_DSP_PRIME")
            .ok()
            .and_then(|value| value.parse::<u128>().ok())
            .map_or_else(
                || default_dsp_prime(self.cx4_schedule),
                |ticks| ticks * DSP_TICK,
            );
        drain_dsp_to(
            self.ram,
            self.dsp,
            self.dsp_clock,
            self.samples,
            target + prime,
        );
    }

    /// Write the underlying APU RAM (ares `writeRAM`).
    fn write_ram(&mut self, address: u16, value: u8) {
        if *self.ram_writable && !*self.ram_disable {
            self.ram[usize::from(address)] = value;
        }
    }

    /// Wait-state selector for an access: RAM uses the external dividers;
    /// I/O, the IPL ROM and idle cycles use the internal dividers
    /// (ares `SMP::wait`).
    fn wait_selector(&self, address: Option<u16>) -> u8 {
        match address {
            None => *self.internal_wait,
            Some(address)
                if address & 0xFFF0 == 0x00F0 || (address >= 0xFFC0 && *self.iplrom_enable) =>
            {
                *self.internal_wait
            }
            _ => *self.external_wait,
        }
        .min(3)
    }
}

impl SpcBus for ApuBus<'_> {
    fn advance(&mut self, clocks: u32) {
        for (index, timer) in self.timers.iter_mut().enumerate() {
            let frequency = if index == 2 { 16 } else { 128 };
            timer.step(clocks, frequency, *self.timers_enable, *self.timers_disable);
        }
    }

    fn step_clock(&mut self, clocks: u32) {
        if dsp_instr_sync() || sym_driver() {
            self.advance_smp_clock(clocks);
        } else {
            self.step_dsp_clock(clocks);
        }
    }

    fn wait_cycles(&mut self, address: Option<u16>) -> u32 {
        // Time is accounted in access units (one unit is two S-SMP clocks).
        // ares `cycleWaitStates` is 2/4/10/20 clocks: the 8/16 settings cost
        // 10/20 on silicon, the documented hardware glitch.
        const CYCLE_WAIT: [u32; 4] = [1, 2, 5, 10];
        CYCLE_WAIT[usize::from(self.wait_selector(address))]
    }

    fn timer_cycles(&mut self, address: Option<u16>) -> u32 {
        // ares `timerWaitStates`: the timers are not affected by the glitch.
        const TIMER_WAIT: [u32; 4] = [2, 4, 8, 16];
        TIMER_WAIT[usize::from(self.wait_selector(address))]
    }

    fn split_port_read(&mut self, address: u16) -> bool {
        address & 0xFFFC == 0x00F4
    }

    fn defer_io_reads(&self) -> bool {
        true
    }

    fn read(&mut self, address: u16) -> u8 {
        match address {
            0xF0 | 0xF1 | 0xFA | 0xFB | 0xFC => 0,
            0xF2 => *self.dsp_address,
            0xF3 => self.dsp.read(*self.dsp_address),
            0xF4..=0xF7 => {
                let port = u8::try_from(address - 0xF4).unwrap_or(0);
                let value = self.apu_ports[usize::from(port)];
                if std::env::var_os("SNES_SMP_READ_LOG").is_some() {
                    eprintln!("PR {} {} {}", *self.smp_clock, port, value);
                }
                if let Some(debug) = self.debug.as_deref_mut() {
                    let clock = debug.clock;
                    let spc_instruction = debug.spc_instruction;
                    let spc_pc = self.spc_pc;
                    debug.record(PortEvent {
                        clock,
                        kind: PortEventKind::SmpRead,
                        port,
                        value,
                        spc_pc,
                        spc_instruction,
                    });
                }
                value
            }
            0xF8 => *self.aux4,
            0xF9 => *self.aux5,
            0xFD..=0xFF => {
                let timer = &mut self.timers[usize::from(address - 0xFD)];
                let value = timer.stage3;
                timer.stage3 = 0;
                value
            }
            _ => {
                if self.ipl_loaded && *self.iplrom_enable && address >= 0xFFC0 {
                    self.ipl[usize::from(address & 0x3F)]
                } else if *self.ram_disable {
                    0x5A
                } else {
                    self.ram[usize::from(address)]
                }
            }
        }
    }

    fn write(&mut self, address: u16, value: u8) {
        self.write_ram(address, value);
        match address {
            0xF0 => {
                // ares: writes are only valid when the SPC700 P flag is clear.
                if self.page_flag {
                    return;
                }
                if std::env::var_os("SNES_F0_LOG").is_some() {
                    eprintln!("F0 {:02X}", value);
                }
                *self.timers_disable = value & 0x01 != 0;
                *self.ram_writable = value & 0x02 != 0;
                *self.ram_disable = value & 0x04 != 0;
                *self.timers_enable = value & 0x08 != 0;
                // ares: external wait = bits 4-5, internal wait = bits 6-7.
                *self.external_wait = (value >> 4) & 0x03;
                *self.internal_wait = (value >> 6) & 0x03;
                for timer in self.timers.iter_mut() {
                    timer.synchronize(*self.timers_enable, *self.timers_disable);
                }
            }
            0xF1 => {
                for (index, timer) in self.timers.iter_mut().enumerate() {
                    let enable = value & (1 << index) != 0;
                    let old_enable = timer.enable;
                    let rising = enable && !old_enable;
                    timer.enable = enable;
                    // ares SMP::writeIO 0xf1: timers 0 and 1 use
                    // if(timer.enable.raise(bit)), so only a 0->1 enable edge
                    // resets their divider and output. Timer 2 instead uses
                    // if(!timer2.enable.raise(bit2)), so a write that keeps
                    // bit 2 high (old enable already set) also resets it.
                    // A bit-2=0 write must not clear the count: a driver reads
                    // TnOUT right after disabling the timer (AccuracySNES
                    // E8.02). Every bit-2=1 write therefore resets timer 2,
                    // which also keeps the post disable->enable end state ares
                    // reaches by resetting on the disable write.
                    let reset = if index == 2 { enable } else { rising };
                    if reset {
                        timer.stage2 = 0;
                        timer.stage3 = 0;
                    }
                }
                // ares: `$F1` bit 4 clears the S-CPU`s `$2140/$2141` latches
                // and bit 5 clears `$2142/$2143` (the sound driver's port
                // reset). The SMP reads these at `$F4-$F7`.
                if value & 0x10 != 0 {
                    self.apu_ports[0] = 0;
                    self.apu_ports[1] = 0;
                }
                if value & 0x20 != 0 {
                    self.apu_ports[2] = 0;
                    self.apu_ports[3] = 0;
                }
                *self.iplrom_enable = value & 0x80 != 0;
                if value & 0x10 != 0 {
                    self.apu_ports[0] = 0;
                    self.apu_ports[1] = 0;
                }
                if value & 0x20 != 0 {
                    self.apu_ports[2] = 0;
                    self.apu_ports[3] = 0;
                }
            }
            0xF2 => *self.dsp_address = value,
            0xF3 => {
                self.dsp.set_debug_pc(self.spc_pc);
                self.dsp.set_debug_clock(*self.smp_clock);
                self.dsp.write(*self.dsp_address, value);
            }
            0xF4..=0xF7 => {
                self.cpu_ports[usize::from(address - 0xF4)] = value;
                if std::env::var_os("APU_ACTOR_LOG").is_some() {
                    eprintln!(
                        "AW {:04X} -> {:02X} smp={}",
                        address,
                        value,
                        (*self.smp_clock / SMP_SCALAR)
                    );
                }
            }
            0xF8 => *self.aux4 = value,
            0xF9 => *self.aux5 = value,
            0xFA..=0xFC => {
                self.timer_targets[usize::from(address - 0xFA)] = value;
                self.timers[usize::from(address - 0xFA)].target = value;
            }
            _ => {}
        }
    }
}

/// Recording wrapper used to replay the remainder of a deferred-read
/// instruction at its access clock. Every access is performed against the real
/// [`ApuBus`] and the accesses the recorder never reached are added to the plan.
struct ContinuationBus<'a, 'b> {
    inner: &'a mut ApuBus<'b>,
    plan: &'a mut Vec<PlanStep>,
    /// The first read is the deferred read itself, already scheduled.
    skip_reads: u8,
    /// Whether the already-scheduled first access had its clocks accounted at
    /// record time (`SNES_DEFER_CLOCKS`), so the replay must not advance them
    /// again.
    defer_first_clocks: bool,
    /// Whether the first access's wait has been observed.
    first_access_started: bool,
    /// Remaining `step_clock`/`advance` pairs of the pre-accounted first
    /// access (two when the `$F4-$F7` read is split around its data fetch).
    first_clock_pairs: u8,
    /// The next `advance` belongs to a suppressed `step_clock`.
    suppress_advance: bool,
}

impl SpcBus for ContinuationBus<'_, '_> {
    fn wait_cycles(&mut self, address: Option<u16>) -> u32 {
        let cycles = self.inner.wait_cycles(address);
        if self.defer_first_clocks && self.skip_reads == 1 && !self.first_access_started {
            self.first_access_started = true;
            let split = address.is_some_and(|address| self.inner.split_port_read(address));
            self.first_clock_pairs = if split { 2 } else { 1 };
        }
        cycles
    }

    fn timer_cycles(&mut self, address: Option<u16>) -> u32 {
        self.inner.timer_cycles(address)
    }

    fn split_port_read(&mut self, address: u16) -> bool {
        self.inner.split_port_read(address)
    }

    fn defer_io_reads(&self) -> bool {
        self.inner.defer_io_reads()
    }

    fn advance(&mut self, clocks: u32) {
        if self.suppress_advance {
            self.suppress_advance = false;
        } else {
            self.inner.advance(clocks);
        }
    }

    fn step_clock(&mut self, clocks: u32) {
        if self.first_clock_pairs > 0 {
            self.first_clock_pairs -= 1;
            self.suppress_advance = true;
        } else if dsp_late() || dsp_instr_sync() {
            // Match `RecordBus`: the continuation must not drain the S-DSP
            // while the instruction's queued `$F3` write is still pending.
            self.inner.advance_smp_clock(clocks);
        } else {
            self.inner.step_clock(clocks);
        }
    }

    fn read(&mut self, address: u16) -> u8 {
        let clocks = (self.inner.wait_cycles(Some(address)) * 2) as u8;
        let value = self.inner.read(address);
        if self.skip_reads > 0 {
            self.skip_reads -= 1;
        } else {
            self.plan.push(PlanStep {
                clocks,
                port_write: None,
                deferred: false,
                split: false,
                dsp_write: None,
            });
        }
        value
    }

    fn write(&mut self, address: u16, value: u8) {
        let clocks = (self.inner.wait_cycles(Some(address)) * 2) as u8;
        if (0xF4..=0xF7).contains(&address) {
            self.inner.write_ram(address, value);
            self.plan.push(PlanStep {
                clocks,
                port_write: Some(((address - 0xF4) as u8, value)),
                deferred: false,
                split: false,
                dsp_write: None,
            });
        } else if address == 0x00F3 && dsp_late() {
            self.inner.write_ram(address, value);
            let dsp_address = *self.inner.dsp_address;
            self.plan.push(PlanStep {
                clocks,
                port_write: None,
                deferred: false,
                split: false,
                dsp_write: Some((dsp_address, value)),
            });
        } else {
            self.inner.write(address, value);
            self.plan.push(PlanStep {
                clocks,
                port_write: None,
                deferred: false,
                split: false,
                dsp_write: None,
            });
        }
    }

    fn idle(&mut self) {
        let clocks = (self.inner.wait_cycles(None) * 2) as u8;
        self.plan.push(PlanStep {
            clocks,
            port_write: None,
            deferred: false,
            split: false,
            dsp_write: None,
        });
    }
}

/// Recording bus: runs one SPC700 instruction, applies every side effect
/// immediately except the S-SMP-to-S-CPU port latch, and records the access
/// timeline so [`Apu`] can drain it clock by clock.
struct RecordBus<'a, 'b> {
    inner: &'a mut ApuBus<'b>,
    plan: &'a mut Vec<PlanStep>,
    /// Access units recorded so far in this instruction.
    units: u64,
}

impl SpcBus for RecordBus<'_, '_> {
    fn wait_cycles(&mut self, address: Option<u16>) -> u32 {
        self.inner.wait_cycles(address)
    }

    fn timer_cycles(&mut self, address: Option<u16>) -> u32 {
        self.inner.timer_cycles(address)
    }

    fn split_port_read(&mut self, address: u16) -> bool {
        self.inner.split_port_read(address)
    }

    fn defer_io_reads(&self) -> bool {
        self.inner.defer_io_reads()
    }

    fn advance(&mut self, clocks: u32) {
        self.inner.advance(clocks);
    }

    fn step_clock(&mut self, clocks: u32) {
        // The DSP advances while the instruction is recorded (ares runs it as a
        // cooperative thread inside `SMP::wait`), which keeps every DSP register
        // access ordered exactly one micro-step after its wait, as on hardware.
        // `SNES_DSP_LATE` defers the drain to replay instead.
        if dsp_late() || dsp_instr_sync() {
            self.inner.advance_smp_clock(clocks);
        } else {
            self.inner.step_clock(clocks);
        }
    }

    fn read(&mut self, address: u16) -> u8 {
        let clocks = (self.inner.wait_cycles(Some(address)) * 2) as u8;
        let value = self.inner.read(address);
        self.plan.push(PlanStep {
            clocks,
            port_write: None,
            deferred: false,
            split: false,
            dsp_write: None,
        });
        self.units += u64::from(clocks);
        value
    }

    fn write(&mut self, address: u16, value: u8) {
        let clocks = (self.inner.wait_cycles(Some(address)) * 2) as u8;
        self.units += u64::from(clocks);
        if (0xF4..=0xF7).contains(&address) {
            // ares writes the RAM mirror immediately and latches the port; the
            // latch itself is only visible to the S-CPU at the access's end.
            self.inner.write_ram(address, value);
            self.plan.push(PlanStep {
                clocks,
                port_write: Some(((address - 0xF4) as u8, value)),
                deferred: false,
                split: false,
                dsp_write: None,
            });
        } else if address == 0x00F3 && dsp_late() {
            // Defer the DSP register write to replay (`SNES_DSP_LATE`).
            self.inner.write_ram(address, value);
            self.plan.push(PlanStep {
                clocks,
                port_write: None,
                deferred: false,
                split: false,
                dsp_write: Some((*self.inner.dsp_address, value)),
            });
        } else {
            self.inner.write(address, value);
            self.plan.push(PlanStep {
                clocks,
                port_write: None,
                deferred: false,
                split: false,
                dsp_write: None,
            });
        }
    }

    fn idle(&mut self) {
        let clocks = (self.inner.wait_cycles(None) * 2) as u8;
        self.plan.push(PlanStep {
            clocks,
            port_write: None,
            deferred: false,
            split: false,
            dsp_write: None,
        });
        self.units += u64::from(clocks);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ipl() -> [u8; IPL_SIZE] {
        let mut ipl = [0u8; IPL_SIZE];
        // reset vector -> $FFC0
        ipl[62] = 0xC0;
        ipl[63] = 0xFF;
        ipl
    }

    #[test]
    fn reset_uses_ipl_vector() {
        let apu = Apu::with_ipl(ipl());
        assert!(apu.has_ipl());
        assert_eq!(apu.spc.pc, 0xFFC0);
        assert_eq!(apu.spc.sp, 0xEF);
    }

    #[test]
    fn cpu_ports_are_bidirectional() {
        let mut apu = Apu::new();
        apu.cpu_write(0, 0x12);
        assert_eq!(apu.apu_ports[0], 0x12);
        apu.cpu_ports[1] = 0x34;
        assert_eq!(apu.cpu_read(1), 0x34);
    }

    #[test]
    fn smp_port_reads_see_only_the_cpu_latches() {
        // ares keeps two independent four-byte latches: `io.apu0..3` written by
        // the S-CPU and read by the S-SMP (`$F4-$F7`), and `io.cpu0..3` written
        // by the S-SMP and read by the S-CPU (`$2140-$2143`). A program that
        // writes `$F6` and reads it back therefore sees the *CPU's* value, not
        // its own; blargg `spc_smp` test 9 depends on exactly that.
        let mut apu = Apu::new();
        {
            let mut bus = ApuBus {
                ram: &mut apu.ram[..],
                ipl: &apu.ipl,
                ipl_loaded: apu.ipl_loaded,
                iplrom_enable: &mut apu.iplrom_enable,
                ram_writable: &mut apu.ram_writable,
                ram_disable: &mut apu.ram_disable,
                timers_enable: &mut apu.timers_enable,
                timers_disable: &mut apu.timers_disable,
                internal_wait: &mut apu.internal_wait,
                external_wait: &mut apu.external_wait,
                timers: &mut apu.timers,
                dsp_address: &mut apu.dsp_address,
                dsp: &mut apu.dsp,
                smp_clock: &mut apu.smp_clock,
                dsp_clock: &mut apu.dsp_clock,
                samples: &mut apu.samples,
                apu_ports: &mut apu.apu_ports,
                dsp_target: None,
                cx4_schedule: false,
                cpu_ports: &mut apu.cpu_ports,
                aux4: &mut apu.aux4,
                aux5: &mut apu.aux5,
                timer_targets: &mut apu.timer_targets,
                page_flag: false,
                spc_pc: 0,
                debug: None,
            };
            // The S-CPU has not written yet.
            assert_eq!(SpcBus::read(&mut bus, 0x00F6), 0);
            // The S-SMP writes its own latch; a read still sees the CPU side.
            SpcBus::write(&mut bus, 0x00F6, 0xFF);
            assert_eq!(SpcBus::read(&mut bus, 0x00F6), 0);
            *bus.apu_ports = [0, 0, 0x5A, 0];
            assert_eq!(SpcBus::read(&mut bus, 0x00F6), 0x5A);
        }
        // And the S-SMP write became visible to the S-CPU.
        assert_eq!(apu.cpu_read(2), 0xFF);
    }

    #[test]
    fn control_clears_the_port_latches() {
        // ares `SMP::writeIO` case 0xf1: bit 4 clears `io.apu0`/`io.apu1` and
        // bit 5 clears `io.apu2`/`io.apu3` (the latches the S-SMP reads at
        // `$F4-$F7`, i.e. whatever the S-CPU last wrote to `$2140-$2143`).
        let mut apu = Apu::new();
        apu.cpu_write(0, 0xAA);
        apu.cpu_write(1, 0xBB);
        apu.cpu_write(2, 0xCC);
        apu.cpu_write(3, 0xDD);
        {
            let mut bus = ApuBus {
                ram: &mut apu.ram[..],
                ipl: &apu.ipl,
                ipl_loaded: apu.ipl_loaded,
                iplrom_enable: &mut apu.iplrom_enable,
                ram_writable: &mut apu.ram_writable,
                ram_disable: &mut apu.ram_disable,
                timers_enable: &mut apu.timers_enable,
                timers_disable: &mut apu.timers_disable,
                internal_wait: &mut apu.internal_wait,
                external_wait: &mut apu.external_wait,
                timers: &mut apu.timers,
                dsp_address: &mut apu.dsp_address,
                dsp: &mut apu.dsp,
                smp_clock: &mut apu.smp_clock,
                dsp_clock: &mut apu.dsp_clock,
                samples: &mut apu.samples,
                apu_ports: &mut apu.apu_ports,
                dsp_target: None,
                cx4_schedule: false,
                cpu_ports: &mut apu.cpu_ports,
                aux4: &mut apu.aux4,
                aux5: &mut apu.aux5,
                timer_targets: &mut apu.timer_targets,
                page_flag: false,
                spc_pc: 0,
                debug: None,
            };
            SpcBus::write(&mut bus, 0x00F1, 0x10);
        }
        assert_eq!(apu.apu_ports, [0x00, 0x00, 0xCC, 0xDD]);
        {
            let mut bus = ApuBus {
                ram: &mut apu.ram[..],
                ipl: &apu.ipl,
                ipl_loaded: apu.ipl_loaded,
                iplrom_enable: &mut apu.iplrom_enable,
                ram_writable: &mut apu.ram_writable,
                ram_disable: &mut apu.ram_disable,
                timers_enable: &mut apu.timers_enable,
                timers_disable: &mut apu.timers_disable,
                internal_wait: &mut apu.internal_wait,
                external_wait: &mut apu.external_wait,
                timers: &mut apu.timers,
                dsp_address: &mut apu.dsp_address,
                dsp: &mut apu.dsp,
                smp_clock: &mut apu.smp_clock,
                dsp_clock: &mut apu.dsp_clock,
                samples: &mut apu.samples,
                apu_ports: &mut apu.apu_ports,
                dsp_target: None,
                cx4_schedule: false,
                cpu_ports: &mut apu.cpu_ports,
                aux4: &mut apu.aux4,
                aux5: &mut apu.aux5,
                timer_targets: &mut apu.timer_targets,
                page_flag: false,
                spc_pc: 0,
                debug: None,
            };
            SpcBus::write(&mut bus, 0x00F1, 0x20);
        }
        assert_eq!(apu.apu_ports, [0x00, 0x00, 0x00, 0x00]);
    }

    #[test]
    fn dspdata_write_reads_back_immediately() {
        // ares `DSP::write` stores the value in the register file before the
        // per-register side effect, and `DSP::read` returns that file, so a
        // write followed by a read of `$F3` returns the new value even for a
        // read-only register such as `VxENVX` (`$x8`). blargg `spc_dsp6` spins
        // on exactly this (`str $F2=#$08`, write `$88`, read back until the
        // per-sample latch replaces it).
        let mut apu = Apu::new();
        let mut bus = ApuBus {
            ram: &mut apu.ram[..],
            ipl: &apu.ipl,
            ipl_loaded: apu.ipl_loaded,
            iplrom_enable: &mut apu.iplrom_enable,
            ram_writable: &mut apu.ram_writable,
            ram_disable: &mut apu.ram_disable,
            timers_enable: &mut apu.timers_enable,
            timers_disable: &mut apu.timers_disable,
            internal_wait: &mut apu.internal_wait,
            external_wait: &mut apu.external_wait,
            timers: &mut apu.timers,
            dsp_address: &mut apu.dsp_address,
            dsp: &mut apu.dsp,
            smp_clock: &mut apu.smp_clock,
            dsp_clock: &mut apu.dsp_clock,
            samples: &mut apu.samples,
            apu_ports: &mut apu.apu_ports,
            dsp_target: None,
            cx4_schedule: false,
            cpu_ports: &mut apu.cpu_ports,
            aux4: &mut apu.aux4,
            aux5: &mut apu.aux5,
            timer_targets: &mut apu.timer_targets,
            page_flag: false,
            spc_pc: 0,
            debug: None,
        };
        SpcBus::write(&mut bus, 0x00F2, 0x08); // DSPADDR = V0ENVX
        SpcBus::write(&mut bus, 0x00F3, 0x88); // DSPDATA = $88
        assert_eq!(SpcBus::read(&mut bus, 0x00F3), 0x88);
        // The register file keeps the value until the S-DSP's per-sample latch
        // update overwrites it, which is what the test loop waits for.
        assert_eq!(bus.dsp.read(0x08), 0x88);
    }

    #[test]
    fn control_disables_ipl_rom() {
        let mut apu = Apu::with_ipl(ipl());
        apu.ram_mut()[0xFFC0] = 0xAA;
        let mut bus = ApuBus {
            ram: &mut apu.ram[..],
            ipl: &apu.ipl,
            ipl_loaded: apu.ipl_loaded,
            iplrom_enable: &mut apu.iplrom_enable,
            ram_writable: &mut apu.ram_writable,
            ram_disable: &mut apu.ram_disable,
            timers_enable: &mut apu.timers_enable,
            timers_disable: &mut apu.timers_disable,
            internal_wait: &mut apu.internal_wait,
            external_wait: &mut apu.external_wait,
            timers: &mut apu.timers,
            dsp_address: &mut apu.dsp_address,
            dsp: &mut apu.dsp,
            smp_clock: &mut apu.smp_clock,
            dsp_clock: &mut apu.dsp_clock,
            samples: &mut apu.samples,
            apu_ports: &mut apu.apu_ports,
            dsp_target: None,
            cx4_schedule: false,
            cpu_ports: &mut apu.cpu_ports,
            aux4: &mut apu.aux4,
            aux5: &mut apu.aux5,
            timer_targets: &mut apu.timer_targets,
            page_flag: false,
            spc_pc: 0,
            debug: None,
        };
        assert_eq!(bus.read(0xFFC0), 0x00);
        bus.write(0xF1, 0x00);
        assert!(!*bus.iplrom_enable);
        assert_eq!(bus.read(0xFFC0), 0xAA);
    }

    #[test]
    fn executes_spc700_from_ram() {
        let mut apu = Apu::new();
        apu.spc.pc = 0x0200;
        apu.ram_mut()[0x0200] = 0xE8; // LDA #$42
        apu.ram_mut()[0x0201] = 0x42;
        apu.ram_mut()[0x0202] = 0x00; // NOP
        let cycles = apu.step();
        assert!(cycles >= 2);
        assert_eq!(apu.spc.a, 0x42);
    }

    fn drain_plan(apu: &mut Apu) {
        let mut guard = 0;
        while apu.plan_pos < apu.plan.len() && guard < 64 {
            let _ = apu.drain_unit();
            guard += 1;
        }
        assert!(apu.plan_pos >= apu.plan.len());
    }

    #[test]
    fn direct_direct_compare_samples_io_at_access_clock() {
        // CMP $F4,$10: the source operand is the S-SMP port $F4. The read must
        // observe the port at its own access clock, not when the instruction is
        // recorded (Borderline polls `CMP $F5,$11` this way).
        let mut apu = Apu::new();
        apu.spc.pc = 0x0200;
        apu.ram_mut()[0x0200] = 0x69;
        apu.ram_mut()[0x0201] = 0xF4;
        apu.ram_mut()[0x0202] = 0x10;
        apu.ram_mut()[0x10] = 0x11;
        apu.apu_ports[0] = 0x22;
        let start = apu.spc.cycles;
        apu.record_instruction();
        assert_eq!(
            apu.spc.pending,
            Some(crate::spc700::Pending::DirectDirectCompareSource { source: 0xF4 })
        );
        // The S-CPU latches a new value before the source access clock.
        apu.apu_ports[0] = 0x10;
        drain_plan(&mut apu);
        assert_eq!(apu.spc.pending, None);
        assert_eq!(apu.spc.cycles - start, 6);
        assert_eq!(
            apu.plan
                .iter()
                .map(|step| u32::from(step.clocks))
                .sum::<u32>(),
            12
        );
        assert_eq!(apu.spc.pc, 0x0203);
        // $11 - $10 = $01: no borrow, positive.
        assert!(apu.spc.flags.carry);
        assert!(!apu.spc.flags.zero);
        assert!(!apu.spc.flags.negative);
    }

    #[test]
    fn deferred_read_trace_includes_continuation_clocks() {
        // CMP $F4,$10 schedules its I/O read as a deferred plan step and the
        // rest of the instruction is appended when that read resumes; the
        // trace entry must report the whole 12-clock instruction, not the
        // 6 clocks planned at record time.
        let mut apu = Apu::new();
        apu.debug.set_enabled(true);
        apu.spc.pc = 0x0200;
        apu.ram_mut()[0x0200] = 0x69;
        apu.ram_mut()[0x0201] = 0xF4;
        apu.ram_mut()[0x0202] = 0x10;
        apu.ram_mut()[0x10] = 0x11;
        apu.apu_ports[0] = 0x22;
        apu.record_instruction();
        drain_plan(&mut apu);
        assert_eq!(apu.debug.trace().len(), 1);
        assert_eq!(apu.debug.trace()[0].2, 12);

        // CMP $F4,$F5 has two deferred I/O reads; the second continuation must
        // be included as well.
        let mut apu = Apu::new();
        apu.debug.set_enabled(true);
        apu.spc.pc = 0x0200;
        apu.ram_mut()[0x0200] = 0x69;
        apu.ram_mut()[0x0201] = 0xF4;
        apu.ram_mut()[0x0202] = 0xF5;
        apu.apu_ports[0] = 0x33;
        apu.apu_ports[1] = 0x44;
        apu.record_instruction();
        drain_plan(&mut apu);
        assert_eq!(apu.debug.trace().len(), 1);
        assert_eq!(apu.debug.trace()[0].2, 12);
    }

    #[test]
    fn deferred_read_does_not_rewrite_a_previous_trace_entry_at_the_limit() {
        // At the 6,000,000-entry trace limit record_instruction appends
        // nothing. A deferred read resuming must not rewrite the last stored
        // instruction's clocks as if it were its own entry.
        let mut apu = Apu::new();
        apu.debug.set_enabled(true);
        apu.debug.trace = vec![(0, 0, 0); 6_000_000];
        apu.spc.pc = 0x0200;
        apu.ram_mut()[0x0200] = 0x69; // CMP $F4,$10
        apu.ram_mut()[0x0201] = 0xF4;
        apu.ram_mut()[0x0202] = 0x10;
        apu.ram_mut()[0x10] = 0x11;
        apu.apu_ports[0] = 0x22;
        apu.record_instruction();
        assert_eq!(apu.debug.trace().len(), 6_000_000);
        drain_plan(&mut apu);
        assert_eq!(
            apu.debug.trace().last(),
            Some(&(0, 0, 0)),
            "the previous instruction's trace entry stays intact"
        );
    }

    #[test]
    fn direct_direct_compare_plans_two_deferred_io_reads() {
        // CMP $F4,$F5: both operands are I/O. Each read gets its own deferred
        // plan step in instruction order.
        let mut apu = Apu::new();
        apu.spc.pc = 0x0200;
        apu.ram_mut()[0x0200] = 0x69;
        apu.ram_mut()[0x0201] = 0xF4;
        apu.ram_mut()[0x0202] = 0xF5;
        apu.apu_ports[0] = 0x33;
        apu.apu_ports[1] = 0x44;
        let start = apu.spc.cycles;
        apu.record_instruction();
        assert_eq!(
            apu.spc.pending,
            Some(crate::spc700::Pending::DirectDirectCompareSource { source: 0xF4 })
        );
        drain_plan(&mut apu);
        assert_eq!(apu.spc.pending, None);
        assert_eq!(apu.spc.cycles - start, 6);
        assert_eq!(
            apu.plan
                .iter()
                .map(|step| u32::from(step.clocks))
                .sum::<u32>(),
            12
        );
        assert_eq!(apu.plan.iter().filter(|step| step.deferred).count(), 2);
        assert_eq!(apu.spc.pc, 0x0203);
        // $44 - $33 = $11: no borrow, positive.
        assert!(apu.spc.flags.carry);
        assert!(!apu.spc.flags.zero);
        assert!(!apu.spc.flags.negative);
    }

    #[test]
    fn direct_read_word_samples_io_at_access_clock() {
        // MOVW YA,$F6: both bytes are ports and each must be sampled at its
        // own access clock, not when the instruction is recorded.
        let mut apu = Apu::new();
        apu.spc.pc = 0x0200;
        apu.ram_mut()[0x0200] = 0xBA;
        apu.ram_mut()[0x0201] = 0xF6;
        apu.apu_ports[2] = 0x34;
        apu.apu_ports[3] = 0x12;
        let start = apu.spc.cycles;
        apu.record_instruction();
        assert_eq!(
            apu.spc.pending,
            Some(crate::spc700::Pending::DirectReadWordLow {
                opcode: 0xBA,
                address: 0xF6,
            })
        );
        // The S-CPU latches a new low byte before the low access clock.
        apu.apu_ports[2] = 0x78;
        drain_plan(&mut apu);
        assert_eq!(apu.spc.pending, None);
        assert_eq!(apu.spc.cycles - start, 5);
        assert_eq!(
            apu.plan
                .iter()
                .map(|step| u32::from(step.clocks))
                .sum::<u32>(),
            10
        );
        assert_eq!(apu.plan.iter().filter(|step| step.deferred).count(), 2);
        assert_eq!(apu.spc.a, 0x78);
        assert_eq!(apu.spc.y, 0x12);
        assert_eq!(apu.spc.pc, 0x0202);
    }

    #[test]
    fn direct_direct_write_samples_io_source_at_access_clock() {
        // MOV $20,$F4 must sample the source port after its access clock.
        let mut apu = Apu::new();
        apu.spc.pc = 0x0200;
        apu.ram_mut()[0x0200] = 0xFA;
        apu.ram_mut()[0x0201] = 0xF4;
        apu.ram_mut()[0x0202] = 0x20;
        apu.apu_ports[0] = 0x11;
        let start = apu.spc.cycles;
        apu.record_instruction();
        assert_eq!(
            apu.spc.pending,
            Some(crate::spc700::Pending::DirectDirectWriteSource { source: 0xF4 })
        );
        // The S-CPU latches a new value before the source access clock.
        apu.apu_ports[0] = 0x22;
        drain_plan(&mut apu);
        assert_eq!(apu.spc.pending, None);
        assert_eq!(apu.spc.cycles - start, 5);
        assert_eq!(
            apu.plan
                .iter()
                .map(|step| u32::from(step.clocks))
                .sum::<u32>(),
            10
        );
        assert_eq!(apu.ram()[0x20], 0x22);
        assert_eq!(apu.spc.pc, 0x0203);
    }
}

#[cfg(test)]
mod dsp_integration_tests {
    use super::*;

    #[test]
    fn apu_runs_dsp_when_spc_executes() {
        let mut apu = Apu::new();
        // NOP sled at $0500 so the SPC keeps retiring cycles.
        for byte in &mut apu.ram_mut()[0x0500..0x0580] {
            *byte = 0x00;
        }
        apu.spc.pc = 0x0500;
        // Minimal looping BRR sample at $0300.
        apu.ram_mut()[0x0200] = 0x00;
        apu.ram_mut()[0x0201] = 0x03;
        apu.ram_mut()[0x0202] = 0x00;
        apu.ram_mut()[0x0203] = 0x03;
        apu.ram_mut()[0x0300] = 0x03;
        for (index, byte) in [0x12u8, 0x34, 0x56, 0x78, 0x9A, 0xBC, 0xDE, 0xF0]
            .into_iter()
            .enumerate()
        {
            apu.ram_mut()[0x0301 + index] = byte;
        }
        {
            let dsp = apu.dsp_mut();
            dsp.write(0x0C, 0x7F);
            dsp.write(0x1C, 0x7F);
            dsp.write(0x00, 0x7F);
            dsp.write(0x01, 0x7F);
            dsp.write(0x02, 0x00);
            dsp.write(0x03, 0x10);
            dsp.write(0x04, 0x00);
            dsp.write(0x07, 0x7F);
            dsp.write(0x5D, 0x02);
            dsp.write(0x6C, 0x00);
            dsp.write(0x4C, 0x01);
        }
        let mut steps = 0;
        while apu.sample_count() < 64 && steps < 100_000 {
            apu.step();
            steps += 1;
        }
        assert!(apu.sample_count() >= 64, "DSP did not produce samples");
        assert!(apu.drain_samples().any(|sample| sample != (0, 0)));
    }
}

#[cfg(test)]
mod wait_state_tests {
    use super::*;

    fn bus<'a>(apu: &'a mut Apu) -> ApuBus<'a> {
        ApuBus {
            ram: &mut apu.ram[..],
            ipl: &apu.ipl,
            ipl_loaded: apu.ipl_loaded,
            iplrom_enable: &mut apu.iplrom_enable,
            ram_writable: &mut apu.ram_writable,
            ram_disable: &mut apu.ram_disable,
            timers_enable: &mut apu.timers_enable,
            timers_disable: &mut apu.timers_disable,
            internal_wait: &mut apu.internal_wait,
            external_wait: &mut apu.external_wait,
            timers: &mut apu.timers,
            dsp_address: &mut apu.dsp_address,
            dsp: &mut apu.dsp,
            smp_clock: &mut apu.smp_clock,
            dsp_clock: &mut apu.dsp_clock,
            samples: &mut apu.samples,
            apu_ports: &mut apu.apu_ports,
            dsp_target: None,
            cx4_schedule: false,
            cpu_ports: &mut apu.cpu_ports,
            aux4: &mut apu.aux4,
            aux5: &mut apu.aux5,
            timer_targets: &mut apu.timer_targets,
            page_flag: false,
            spc_pc: 0,
            debug: None,
        }
    }

    #[test]
    fn control_register_scales_access_time() {
        let mut apu = Apu::new();
        apu.ram_mut()[0x0200] = 0xE8; // LDA #$42
        apu.ram_mut()[0x0201] = 0x42;
        apu.spc.pc = 0x0200;
        // Two RAM accesses at two clocks each.
        assert_eq!(apu.step(), 4);

        apu.spc.pc = 0x0200;
        {
            let mut bus = bus(&mut apu);
            // External wait state 1 (bits 4-5): four clocks per access.
            bus.write(0xF0, 0x10);
        }
        assert_eq!(apu.step(), 8);

        apu.spc.pc = 0x0200;
        {
            let mut bus = bus(&mut apu);
            // Internal wait state 2 (bits 6-7) applies to I/O and idle cycles;
            // RAM keeps using the external divider.
            bus.write(0xF0, 0x80);
            assert_eq!(bus.wait_cycles(Some(0x00F4)), 5);
            assert_eq!(bus.wait_cycles(None), 5);
            assert_eq!(bus.wait_cycles(Some(0x0200)), 1);
            // The timers are not affected by the 10/20-clock glitch: an
            // internal wait state of 2 costs 8 timer clocks, not 10.
            assert_eq!(bus.timer_cycles(Some(0x00F4)), 8);
            assert_eq!(bus.timer_cycles(None), 8);
        }
    }
}

#[cfg(test)]
mod timer_tests {
    use super::*;

    #[test]
    fn timer_output_survives_disable() {
        // A driver clears T2OUT, enables timer 2, polls, then disables the
        // timer and reads T2OUT for the elapsed count (AccuracySNES E8.02).
        // The disable write must not clear the count before the read.
        let mut apu = Apu::new();
        let mut bus = ApuBus {
            ram: &mut apu.ram[..],
            ipl: &apu.ipl,
            ipl_loaded: apu.ipl_loaded,
            iplrom_enable: &mut apu.iplrom_enable,
            ram_writable: &mut apu.ram_writable,
            ram_disable: &mut apu.ram_disable,
            timers_enable: &mut apu.timers_enable,
            timers_disable: &mut apu.timers_disable,
            internal_wait: &mut apu.internal_wait,
            external_wait: &mut apu.external_wait,
            timers: &mut apu.timers,
            dsp_address: &mut apu.dsp_address,
            dsp: &mut apu.dsp,
            smp_clock: &mut apu.smp_clock,
            dsp_clock: &mut apu.dsp_clock,
            samples: &mut apu.samples,
            apu_ports: &mut apu.apu_ports,
            dsp_target: None,
            cx4_schedule: false,
            cpu_ports: &mut apu.cpu_ports,
            aux4: &mut apu.aux4,
            aux5: &mut apu.aux5,
            timer_targets: &mut apu.timer_targets,
            page_flag: false,
            spc_pc: 0,
            debug: None,
        };
        SpcBus::write(&mut bus, 0x00FC, 1); // T2DIV, and the stage-2 target, = 1
        SpcBus::read(&mut bus, 0x00FF); // clear T2OUT
        SpcBus::write(&mut bus, 0x00F1, 0x04); // timer 2 enable (rising edge)
        for _ in 0..16 {
            SpcBus::advance(&mut bus, 2); // 16 timer-2 clocks, one output tick
        }
        SpcBus::write(&mut bus, 0x00F1, 0x80); // IPL ROM on, timer 2 off (bit 2 clear)
        assert_eq!(SpcBus::read(&mut bus, 0x00FF), 1);
    }

    #[test]
    fn timer2_steady_enable_write_resets_count() {
        // ares SMP::writeIO 0xf1 uses if(!timer2.enable.raise(bit2)):
        // a write that keeps timer 2 enabled (old enable already set) also
        // resets its divider and output. Timers 0/1 only reset on the 0->1
        // edge. This is the NFL Football Game (Proto) and PowerFest '94
        // driver pattern: they rewrite $F1 with timer 2 still enabled and
        // expect T2OUT cleared.
        let mut apu = Apu::new();
        let mut bus = ApuBus {
            ram: &mut apu.ram[..],
            ipl: &apu.ipl,
            ipl_loaded: apu.ipl_loaded,
            iplrom_enable: &mut apu.iplrom_enable,
            ram_writable: &mut apu.ram_writable,
            ram_disable: &mut apu.ram_disable,
            timers_enable: &mut apu.timers_enable,
            timers_disable: &mut apu.timers_disable,
            internal_wait: &mut apu.internal_wait,
            external_wait: &mut apu.external_wait,
            timers: &mut apu.timers,
            dsp_address: &mut apu.dsp_address,
            dsp: &mut apu.dsp,
            smp_clock: &mut apu.smp_clock,
            dsp_clock: &mut apu.dsp_clock,
            samples: &mut apu.samples,
            apu_ports: &mut apu.apu_ports,
            dsp_target: None,
            cx4_schedule: false,
            cpu_ports: &mut apu.cpu_ports,
            aux4: &mut apu.aux4,
            aux5: &mut apu.aux5,
            timer_targets: &mut apu.timer_targets,
            page_flag: false,
            spc_pc: 0,
            debug: None,
        };
        SpcBus::write(&mut bus, 0x00FC, 1); // timer 2 target = 1
        SpcBus::write(&mut bus, 0x00F1, 0x04); // enable on the rising edge
        for _ in 0..16 {
            SpcBus::advance(&mut bus, 2); // one timer-2 clock; target=1
        }
        // Clear T2OUT, then let it count again and write F1 while bit 2 is
        // still high: ares resets the divider/output in that case.
        SpcBus::read(&mut bus, 0x00FF);
        for _ in 0..16 {
            SpcBus::advance(&mut bus, 2);
        }
        SpcBus::write(&mut bus, 0x00F1, 0x87); // steady enable write
        assert_eq!(SpcBus::read(&mut bus, 0x00FF), 0);
    }
}

#[cfg(test)]
mod clock_position_tests {
    use super::*;

    #[test]
    fn smp_clock_tracks_the_plan_position() {
        // record_instruction advances smp_clock to the instruction end; the
        // executed clock must instead follow the drained plan position.
        let mut apu = Apu::new();
        apu.plan = vec![
            PlanStep {
                clocks: 4,
                port_write: None,
                deferred: false,
                split: false,
                dsp_write: None,
            },
            PlanStep {
                clocks: 6,
                port_write: None,
                deferred: false,
                split: false,
                dsp_write: None,
            },
        ];
        apu.smp_clock = 10 * SMP_SCALAR;
        assert_eq!(apu.smp_clock_at_position() / SMP_SCALAR, 0);
        apu.plan_sub = 2;
        assert_eq!(apu.smp_clock_at_position() / SMP_SCALAR, 2);
        apu.plan_pos = 1;
        apu.plan_sub = 0;
        assert_eq!(apu.smp_clock_at_position() / SMP_SCALAR, 4);
        apu.plan_sub = 5;
        assert_eq!(apu.smp_clock_at_position() / SMP_SCALAR, 9);
    }
}

// ---------------------------------------------------------------------------
// Mutual S-CPU / S-SMP coroutine (ares `Thread` parity)
//
// The actor advances the S-SMP with the same clock credit as the scheduler
// ([`Apu::advance_master_clock`]): one S-SMP clock per unit of master-clock
// credit, stopping exactly at the S-CPU clock. A `$F4-$F7` read whose sample
// clock is ahead of the S-CPU parks the S-SMP and hands the `Apu` back
// ([`ApuOutput::Parked`]); the scheduler owns the `Apu` while parked, so S-CPU
// port accesses are ordinary bus accesses, and the next advance resolves the
// read. The `Apu` is owned by the scheduler between advances, so save states
// need no special case.
// ---------------------------------------------------------------------------

/// The S-SMP actor coroutine type.
pub type ApuCoroutine = corosensei::Coroutine<ApuInput, ApuOutput, ()>;

/// Input to the S-SMP actor coroutine.
#[derive(Debug)]
pub enum ApuInput {
    /// Hand the APU to the actor and advance the S-SMP by `clocks` master
    /// clocks, stopping exactly at the S-CPU clock.
    Advance {
        /// The APU, owned by the scheduler between advances.
        apu: Box<Apu>,
        /// Master clocks elapsed since the previous advance.
        clocks: u32,
        /// S-CPU master clock at the start of the access.
        clock: u64,
        /// Master clock rate paired with `clock`.
        rate: u64,
    },
    /// Advance the S-SMP by `clocks` SMP clocks (`SNES_POLL_LEAD`).
    LeadSmp {
        /// The APU, owned by the scheduler between advances.
        apu: Box<Apu>,
        /// S-SMP clocks to lead.
        clocks: u32,
        /// S-CPU master clock at the write.
        clock: u64,
        /// Master clock rate paired with `clock`.
        rate: u64,
    },
    /// Finish the S-SMP instruction in progress at `clock` (`SNES_PORT_LEAD`).
    FinishInstruction {
        /// The APU, owned by the scheduler between advances.
        apu: Box<Apu>,
        /// S-CPU master clock at the port write.
        clock: u64,
        /// Master clock rate paired with `clock`.
        rate: u64,
    },
    /// Run the S-SMP to the first suspension point at or past `clock`
    /// (`SNES_WRITE_ACCESS_STOP`).
    FinishAccess {
        /// The APU, owned by the scheduler between advances.
        apu: Box<Apu>,
        /// S-CPU master clock at the port write.
        clock: u64,
        /// Master clock rate paired with `clock`.
        rate: u64,
    },
    /// Resume a `$F4-$F7` access that parked on the S-CPU clock.
    ResumePark {
        /// The APU, owned by the scheduler between advances.
        apu: Box<Apu>,
        /// S-CPU master clock the scheduler has reached.
        clock: u64,
        /// Master clock rate paired with `clock`.
        rate: u64,
    },
}

/// Output from the S-SMP actor coroutine.
#[derive(Debug)]
pub enum ApuOutput {
    /// The S-SMP stopped at a clock boundary (or mid-instruction after a
    /// resolved `$F4-$F7` read); the actor hands the APU back.
    Stopped(Box<Apu>),
    /// The S-SMP is parked at a `$F4-$F7` read. Run the S-CPU until `target`,
    /// then advance again to resolve the read.
    Parked {
        /// The APU, owned by the scheduler while parked.
        apu: Box<Apu>,
        /// Master clock the S-CPU must reach before the read can sample.
        target: u64,
    },
}

/// Build the S-SMP actor coroutine.
pub fn new_apu_coroutine() -> ApuCoroutine {
    corosensei::Coroutine::new(|yielder, mut input| loop {
        let output = match input {
            ApuInput::Advance {
                mut apu,
                clocks,
                clock,
                rate,
            } => {
                if apu.advance_master_clock(clocks, clock, rate) {
                    let target = apu.park_master_clock(rate);
                    ApuOutput::Parked { apu, target }
                } else {
                    ApuOutput::Stopped(apu)
                }
            }
            ApuInput::LeadSmp {
                mut apu,
                clocks,
                clock,
                rate,
            } => {
                apu.set_master_clock(clock, rate);
                if apu.lead_clocks(clocks) {
                    let target = apu.park_master_clock(rate);
                    ApuOutput::Parked { apu, target }
                } else {
                    ApuOutput::Stopped(apu)
                }
            }
            ApuInput::FinishInstruction {
                mut apu,
                clock,
                rate,
            } => {
                if apu.finish_instruction(clock, rate) {
                    let target = apu.park_master_clock(rate);
                    ApuOutput::Parked { apu, target }
                } else {
                    ApuOutput::Stopped(apu)
                }
            }
            ApuInput::FinishAccess {
                mut apu,
                clock,
                rate,
            } => {
                if apu.finish_access_to_cpu(clock, rate) {
                    let target = apu.park_master_clock(rate);
                    ApuOutput::Parked { apu, target }
                } else {
                    ApuOutput::Stopped(apu)
                }
            }
            ApuInput::ResumePark {
                mut apu,
                clock,
                rate,
            } => {
                if apu.resume_park(clock, rate) {
                    let target = apu.park_master_clock(rate);
                    ApuOutput::Parked { apu, target }
                } else {
                    ApuOutput::Stopped(apu)
                }
            }
        };
        input = yielder.suspend(output);
    })
}

#[cfg(test)]
mod actor_tests {
    use super::*;

    /// Seed an APU whose `$200` program reads `$F4` and stores it at `$00`.
    fn port_read_program() -> Apu {
        let mut apu = Apu::new();
        // E4 F4: mov a,$F4 ; C4 00: mov $00,a ; FF: stop
        apu.ram[0x200..0x205].copy_from_slice(&[0xE4, 0xF4, 0xC4, 0x00, 0xFF]);
        apu.spc.pc = 0x0200;
        apu.apu_ports[0] = 0x5A;
        apu
    }

    const RATE: u64 = 21_477_272;

    fn clocks() -> u32 {
        // Enough master clocks for about 40 S-SMP clocks (the test program is
        // shorter than that).
        u32::try_from(RATE * 40 / 2_050_560).unwrap()
    }

    /// Run one advance with the S-CPU held at clock 0, returning the `Apu` and
    /// the park target if parked. The credit is pre-loaded because a park only
    /// happens while the S-SMP is ahead of the S-CPU.
    fn park(coro: &mut ApuCoroutine, mut apu: Box<Apu>) -> (Box<Apu>, Option<u64>) {
        apu.add_credit(clocks());
        match coro.resume(ApuInput::Advance {
            apu,
            clocks: 0,
            clock: 0,
            rate: RATE,
        }) {
            corosensei::CoroutineResult::Yield(ApuOutput::Parked { apu, target }) => {
                (apu, Some(target))
            }
            corosensei::CoroutineResult::Yield(ApuOutput::Stopped(apu)) => (apu, None),
            corosensei::CoroutineResult::Return(()) => panic!("actor returned"),
        }
    }

    fn advance(coro: &mut ApuCoroutine, apu: Box<Apu>, clock: u64) -> Box<Apu> {
        match coro.resume(ApuInput::Advance {
            apu,
            clocks: clocks(),
            clock,
            rate: RATE,
        }) {
            corosensei::CoroutineResult::Yield(ApuOutput::Stopped(apu)) => apu,
            other => panic!("expected Stopped, got {other:?}"),
        }
    }

    #[test]
    fn actor_parks_at_the_port_sample_and_resumes() {
        let mut coro = new_apu_coroutine();
        let (apu, target) = park(&mut coro, Box::new(port_read_program()));
        let target = target.expect("the $F4 read must park the S-SMP");
        // The next advance with the S-CPU at the sample resolves the read and
        // runs the following instruction.
        let apu = advance(&mut coro, apu, target);
        assert_eq!(apu.ram[0], 0x5A);
    }

    #[test]
    fn port_writes_apply_while_the_read_is_parked() {
        let mut coro = new_apu_coroutine();
        let (mut apu, target) = park(&mut coro, Box::new(port_read_program()));
        let target = target.expect("the $F4 read must park the S-SMP");
        // The S-CPU writes the latch while the S-SMP is parked; the read
        // samples it when the next advance resolves.
        apu.cpu_write(0, 0x77);
        assert_eq!(apu.cpu_read(0), 0x00);
        let apu = advance(&mut coro, apu, target);
        assert_eq!(apu.ram[0], 0x77);
    }

    #[test]
    fn actor_resumes_a_serialized_mid_instruction_state() {
        // Park mid-instruction, serialize, and rebuild the actor from the
        // restored `Apu`: the S-SMP plan position must resume exactly.
        let mut coro = new_apu_coroutine();
        let (apu, target) = park(&mut coro, Box::new(port_read_program()));
        let target = target.expect("the $F4 read must park the S-SMP");
        let bytes = bincode::serialize(&*apu).expect("serialize");
        let restored: Apu = bincode::deserialize(&bytes).expect("deserialize");
        let mut coro = new_apu_coroutine();
        let apu = advance(&mut coro, Box::new(restored), target);
        assert_eq!(apu.ram[0], 0x5A);
    }
}
