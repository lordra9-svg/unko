//! SNES system: S-CPU bus, WRAM, cartridge access and the peripheral clock.
//!
//! The S-CPU, S-SMP/S-DSP, S-PPU and DMA/HDMA engines are clocked here. Every
//! S-CPU bus access advances the peripherals by its wait-state count, so the
//! S-SMP and S-PPU observe the same master-clock instants as ares' cooperative
//! threads. Coprocessors (SuperFX, SA-1, CX4, S-DD1, SPC7110, OBC1, DSP1-4) are
//! scheduled from the same master-clock credit.

use crate::apu::Apu;
use crate::bsx::{Bsx, BsxBus};
use crate::competition::Competition;
use crate::cpu::{Cpu, CpuBus};
use crate::cx4::{Cx4, Cx4Error};
use crate::dma::{Dma, DmaBus, DmaTransfer};
use crate::gsu::Gsu;
use crate::hdma_calibration;
use crate::io::CpuIo;
use crate::msu1::{Msu1, MSU1_SAMPLE_RATE};
use crate::necdsp::{DspError, DspWindow, NecDsp};
use crate::obc1::Obc1;
use crate::ppu::Ppu;
use crate::rom::{Cartridge, Region};
use crate::sa1::Sa1;
use crate::sdd1::Sdd1;
use crate::sharprtc::SharpRtc;
use crate::spc7110::Spc7110;
use crate::st018::St018;
use crate::sufamiturbo::SufamiTurbo;

/// Magic number at the start of a serialized save state (`"SNES"`).
pub const SAVE_STATE_MAGIC: u32 = 0x534E_4553;
/// Save-state format version. Bump whenever the serialized shape changes.
pub const SAVE_STATE_VERSION: u32 = 28;

/// A complete `unko-snes` snapshot.
///
/// This is the typed form of [`Snes::save_state`]. It owns every piece of
/// mutable state that affects future emulation: the S-CPU, S-SMP/S-DSP, PPU,
/// DMA/HDMA engine, CPU I/O, WRAM, cartridge SRAM and the scheduler credits and
/// latches. The ROM itself (and the derived region) are not stored because they
/// come from the inserted cartridge.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SnesState {
    /// [`SAVE_STATE_MAGIC`].
    pub magic: u32,
    /// [`SAVE_STATE_VERSION`].
    pub version: u32,
    /// S-CPU register file and counters.
    pub cpu: Cpu,
    /// S-SMP + S-DSP.
    pub apu: Apu,
    /// S-PPU pair.
    pub ppu: Ppu,
    /// SuperFX coprocessor, when present.
    pub gsu: Option<Gsu>,
    /// Carried GSU master-clock credit.
    pub gsu_credit: i64,
    /// NEC DSP-1 coprocessor, when firmware is installed.
    pub dsp1: Option<NecDsp>,
    /// Carried DSP-1 clock credit.
    pub dsp_credit: i64,
    /// Capcom CX4 coprocessor, when firmware is installed.
    pub cx4: Option<Cx4>,
    /// Carried CX4 clock credit.
    /// CX4 clock in the scheduler's scaled base (ares `Thread::_clock`).
    pub cx4_clock: u128,
    /// S-DD1 decompression coprocessor, when the cartridge has one.
    pub sdd1: Option<Sdd1>,
    /// SA-1 coprocessor, when the cartridge has one.
    pub sa1: Option<Sa1>,
    /// SPC7110 coprocessor, when the cartridge has one.
    pub spc7110: Option<Spc7110>,
    /// OBC1 coprocessor, when the cartridge has one.
    pub obc1: Option<Obc1>,
    /// MSU1 media streamer, when media is attached.
    pub msu1: Option<Msu1>,
    /// Carried MSU1 sample credit.
    pub msu1_credit: i64,
    /// Sharp S-RTC, when the cartridge has one.
    pub sharp_rtc: Option<SharpRtc>,
    /// Carried Sharp RTC clock credit (master clocks).
    pub rtc_credit: i64,
    /// Sufami Turbo slots, when the base cartridge is one.
    pub sufami_turbo: Option<SufamiTurbo>,
    /// Carried SA-1 instruction credit (master clocks).
    pub sa1_credit: i64,
    /// Last S-CPU bus address, for SA-1 bus-conflict penalties.
    pub snes_mar: u32,
    /// DMA/HDMA channels.
    pub dma: Dma,
    /// A general-purpose DMA transfer parked at a frame boundary.
    #[doc(hidden)]
    pub dma_transfer: Option<crate::dma::DmaTransfer>,
    /// Suspended instruction continuation for a DMA park at a frame boundary.
    #[doc(hidden)]
    pub dma_pause: Option<DmaStepPause>,
    /// Controller ports and CPU I/O registers.
    pub io: CpuIo,
    /// 128 KiB work RAM.
    pub wram: Vec<u8>,
    /// Cartridge save RAM (empty when the cart has none).
    pub sram: Vec<u8>,
    /// Competition Cart board state (Campus/Nintendo Challenge).
    pub competition: Option<Competition>,
    /// Carried APU master-clock credit.
    pub apu_credit: i64,
    /// Carried PPU dot-clock credit.
    pub ppu_credit: i64,
    /// `$4200` bit 7.
    pub nmi_enable: bool,
    /// `$4210` bit 7.
    pub nmi_flag: bool,
    /// `$420D` MEMSEL.
    pub fast_rom: bool,
    /// Address of the instruction that was executing at snapshot time (debug).
    pub live_pc: u32,
    /// `$2180-$2183` data-port address.
    pub wram_port: u32,
    /// Master clocks still owed to the peripherals.
    pub cpu_stall: u32,
    /// Current line's DRAM refresh latch.
    pub refresh_done: bool,
    /// ares `status.dramRefreshPosition`.
    pub refresh_position: u32,
    /// ares `counter.cpu`: master clocks advanced in 2-clock ticks.
    pub counter_cpu: u64,
    /// Master clocks a deferred DMA start consumed in the current step.
    pub dma_extra_clocks: u32,
    /// PPU hcounter at 2-clock resolution (for line events/comparators).
    pub ppu_hcounter: u32,
    /// Scheduler line paired with `ppu_hcounter`.
    pub ppu_hcounter_line: u16,
    /// ares `status.hdmaSetupPosition` for line 0.
    pub hdma_setup_position: u32,
    /// Whether line 0's HDMA setup has run.
    pub hdma_setup_done: bool,
    /// A refresh crossed this step and must be charged.
    pub refresh_pending: bool,
    /// Joypad auto-poll started this frame.
    pub auto_poll_started: bool,
    /// This line's HDMA run completed.
    pub hdma_run_done: bool,
    /// HDMA read clocks still owed to the CPU; the DMA-counter alignment is
    /// added when the next bus access pays the debt (ares `CPU::dmaEdge`).
    pub hdma_pending_cost: u32,
    /// Line of the pending HDMA payment (calibration).
    pub hdma_pending_line: u16,
    /// HDMA participant mask captured before the transfers ran (ares
    /// `Channels::hdmaActive()` before `hdmaAdvance`), so a channel that just
    /// completed its last block still pauses a general-purpose DMA.
    pub hdma_pending_mask: u8,
    /// Calibrated HDMA setup phase for the current frame.
    pub hdma_phase: u32,
    /// Latched IRQ output.
    pub irq_line: bool,
    /// Master clock at which the current IRQ level last rose.
    pub irq_assert_clock: u64,
    /// NMI edge waiting for an instruction boundary.
    pub nmi_line: bool,
    /// ares `status.nmiHold`: remaining clocks before the NMI transition.
    pub nmi_hold: u8,
    /// Master clock at which the NMI hold started.
    pub nmi_line_clock: u64,
    /// NMI edges delivered (debug).
    pub nmi_count: u64,
    /// Master clocks since reset (debug).
    pub clock: u64,
}

/// Errors from loading a save state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StateError {
    /// The blob is too short, or its magic/version does not match.
    InvalidHeader,
    /// The blob could not be decoded.
    Decode(String),
    /// The saved WRAM is the wrong size.
    WramSize {
        /// Expected size in bytes.
        expected: usize,
        /// Saved size in bytes.
        found: usize,
    },
    /// The saved SRAM does not match the inserted cartridge.
    SramSize {
        /// Size the cartridge expects.
        expected: usize,
        /// Size in the save state.
        found: usize,
    },
    /// A memory region in the save state has the wrong length.
    Corrupt(&'static str),
}

impl std::fmt::Display for StateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidHeader => write!(f, "not a valid unko-snes save state"),
            Self::Decode(error) => write!(f, "could not decode save state: {error}"),
            Self::WramSize { expected, found } => {
                write!(f, "save state WRAM is {found} bytes, expected {expected}")
            }
            Self::SramSize { expected, found } => {
                write!(f, "save state SRAM is {found} bytes, expected {expected}")
            }
            Self::Corrupt(what) => write!(f, "save state has an invalid {what} length"),
        }
    }
}

impl std::error::Error for StateError {}

/// Size of the SNES work RAM.
pub const WRAM_SIZE: usize = 0x2_0000;

/// Largest accepted save-state blob.
pub const MAX_STATE_BYTES: usize = 64 * 1024 * 1024;

/// Master clocks the 5A22 spends refreshing WRAM on every scanline
/// (ares `CPU::step`: five stalls of 6 + 2 clocks).
const DRAM_REFRESH_CLOCKS: u32 = 40;
/// ares `CPU::hdmaPosition`: the scanline hcounter where HDMA runs.
const HDMA_RUN_POSITION: u32 = 1104;
/// `hdma_pending_line` markers for ares' HDMA setup mode (`hdmaMode == 0`)
/// and the `dmaActive` stage that must be observed once before a transfer runs.
const HDMA_PENDING_SETUP: u16 = 0x4000;
const HDMA_PENDING_ARMED: u16 = 0x8000;
/// More than one HDMA completion is queued before the CPU pays; the
/// calibrated single-line table cannot represent the combined cost.
const HDMA_PENDING_MULTI: u16 = 0x2000;

/// Dot within a scanline at which a line's pixels are rendered.
///
/// ares `PPU::main` advances `renderingCycle` (512 master clocks) into the line
/// before rendering, i.e. dot 128. Register writes up to that dot apply to the
/// line being rendered.
pub const PPU_RENDER_DOT: u16 = 128;

/// A SNES system with a CPU and cartridge.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snes {
    /// The S-CPU.
    pub cpu: Cpu,
    /// Resumable S-CPU execution (ares cooperative-thread equivalent).
    cpu_coroutine: crate::cpu_coroutine::CpuCoroutineSlot,
    /// Pending S-CPU coroutine input for the nested scheduler.
    nested_cpu: crate::cpu_coroutine::CpuNestedSlot,
    /// Cooperative APU (S-SMP + S-DSP) for `SNES_CO_SCHED`.
    co: crate::co_apu::CoSchedSlot,
    /// The loaded IPL ROM, kept so the cooperative APU can be rebuilt on reset.
    ipl: [u8; 64],
    apu_actor: crate::cpu_coroutine::ApuActorSlot,
    /// Whether the APU actor is driving the S-SMP (inside [`Snes::step`]).
    apu_actor_driven: bool,
    /// Pending ares `CPU::scanline` -> `synchronize(smp)` target (fixed-point
    /// S-CPU clock at the H=0 crossing), consumed by the cooperative driver.
    co_sync: Option<u128>,
    /// The cooperative driver is inside `step_co_sched`.
    co_driving: bool,
    /// The inserted cartridge.
    pub cart: Cartridge,
    /// BS-X (Satellaview) memory controller, when the cartridge is BS-X.
    pub bsx: Option<Bsx>,
    /// ST018 (ARMv3) coprocessor, when its firmware is installed.
    pub st018: Option<St018>,
    /// The S-SMP/S-DSP audio unit.
    pub apu: Apu,
    /// Optional cycle-accurate APU peer (`SNES_CA`, default-off).
    ca: crate::sym_scheduler::CaSlot,
    /// The S-PPU pair.
    pub ppu: Ppu,
    /// Console video region, taken from the cartridge header.
    region: Region,
    /// SuperFX coprocessor, when the cartridge has one.
    pub gsu: Option<Gsu>,
    /// Carried GSU master-clock credit.
    gsu_credit: i64,
    /// NEC DSP-1 coprocessor, when firmware is installed.
    pub dsp1: Option<NecDsp>,
    /// Carried DSP-1 clock credit.
    dsp_credit: i64,
    /// Capcom CX4 coprocessor, when firmware is installed.
    pub cx4: Option<Cx4>,
    /// Carried CX4 clock credit.
    cx4_clock: u128,
    /// S-DD1 decompression coprocessor, when the cartridge has one.
    pub sdd1: Option<Sdd1>,
    /// SA-1 coprocessor, when the cartridge has one.
    pub sa1: Option<Sa1>,
    /// SPC7110 coprocessor, when the cartridge has one.
    pub spc7110: Option<Spc7110>,
    /// OBC1 coprocessor, when the cartridge has one.
    pub obc1: Option<Obc1>,
    /// MSU1 media streamer, when media is attached.
    pub msu1: Option<Msu1>,
    /// Carried MSU1 sample credit.
    msu1_credit: i64,
    /// Sharp S-RTC, when the cartridge has one.
    pub sharp_rtc: Option<SharpRtc>,
    /// Carried Sharp RTC clock credit (master clocks).
    rtc_credit: i64,
    /// Sufami Turbo slots, when the base cartridge is one.
    pub sufami_turbo: Option<SufamiTurbo>,
    /// Carried SA-1 instruction credit (master clocks).
    sa1_credit: i64,
    /// Last S-CPU bus address, for SA-1 bus-conflict penalties.
    snes_mar: u32,
    /// The S-CPU's DRAM refresh is active.
    refresh_active: bool,
    /// General-purpose DMA channels.
    pub dma: Dma,
    /// A DMA transfer left in progress at a frame boundary.
    ///
    /// A large DMA can take longer than a whole frame. The S-CPU is stalled for
    /// all of it, but the PPU keeps rendering and presenting frames, so a step
    /// must not swallow a frame boundary: an unfinished transfer is parked here
    /// and resumed by the next step.
    dma_transfer: Option<crate::dma::DmaTransfer>,
    /// A step suspended mid-instruction because a general-purpose DMA parked
    /// at a frame boundary. The pending instruction is replayed from its start
    /// on the next step, so clones and save states stay resumable.
    dma_pause: Option<DmaStepPause>,
    /// True while a DMA edge temporarily drives the APU directly through the
    /// bus while the surrounding step still owns the APU actor.
    dma_apu_direct: bool,
    /// Whether the last direct DMA APU advance left the S-SMP parked.
    dma_apu_parked: bool,
    /// Controller ports, auto-poll and the multiply/divide unit.
    pub io: CpuIo,
    wram: Vec<u8>,
    apu_credit: i64,
    ppu_credit: i64,
    nmi_enable: bool,
    nmi_flag: bool,
    /// ares `status.irqLock`: a `$4200` write suppresses the interrupt test
    /// for the rest of that instruction, so the NMI lands one instruction
    /// later.
    nmi_lock: bool,
    fast_rom: bool,
    /// `$2180-$2183` WRAM data-port address (17 bits).
    wram_port: u32,
    /// Master clocks the CPU still owes the peripherals (HDMA bytes already
    /// transferred and the current scanline's DRAM refresh).
    cpu_stall: u32,
    /// Whether the current scanline's DRAM refresh has been applied.
    refresh_done: bool,
    /// ares `status.dramRefreshPosition` (`538 - counter.cpu & 7`).
    refresh_position: u32,
    /// ares `counter.cpu`: master clocks advanced in 2-clock ticks.
    counter_cpu: u64,
    /// Master clocks the deferred DMA start consumed in the current step.
    dma_extra_clocks: u32,
    /// PPU hcounter at 2-clock resolution (for line events/comparators).
    ppu_hcounter: u32,
    /// Scheduler line paired with `ppu_hcounter`.
    ppu_hcounter_line: u16,
    /// ares `status.hdmaSetupPosition` (`12 + counter.cpu & 7` on line 0).
    hdma_setup_position: u32,
    /// Whether line 0's HDMA setup has run.
    hdma_setup_done: bool,
    /// Set when this peripheral advance crossed the refresh position; the
    /// wrapper then runs the 40 refresh clocks and reports them to the CPU.
    refresh_pending: bool,
    /// Whether this frame's joypad auto-poll has started.
    auto_poll_started: bool,
    /// Whether this line's HDMA run (ares `hdmaPosition`, dot 276) has happened.
    hdma_run_done: bool,
    /// Whether the ROM has an oracle HDMA timing calibration.
    smw_calibrated: bool,
    /// HDMA read clocks still owed to the CPU (ares `CPU::hdmaRun`).
    hdma_pending_cost: u32,
    hdma_pending_line: u16,
    /// HDMA participant mask captured before the transfers ran.
    hdma_pending_mask: u8,
    hdma_phase: u32,
    /// Whether HDMA `$2140-$2143` writes are buffered for the step's APU
    /// actor (the real APU lives in the peer while `Snes::step` runs).
    hdma_apu_peer: bool,
    /// Buffered HDMA `$2140-$2143` writes: (master clock, port 0..=3, value).
    /// Transient: cleared at every step exit and not part of `SnesState`.
    hdma_apu_writes: std::collections::VecDeque<(u64, u8, u8)>,
    /// IRQ line state latched by the H/V comparator, applied at the next
    /// instruction boundary.
    irq_line: bool,
    /// Master clock at which the current IRQ level last rose.
    irq_assert_clock: u64,
    /// NMI edge seen while the CPU was mid-instruction, applied at the next
    /// instruction boundary.
    nmi_line: bool,
    /// ares `status.nmiHold`: 4 master clocks between the vcounter poll that
    /// raises /NMI and the transition that can request the interrupt.
    nmi_hold: u8,
    /// Master clock at which `nmi_line` was raised, so the request is only
    /// taken when it arrived at least one CPU cycle before the instruction
    /// ends (ares `lastCycle()` tests one cycle early).
    nmi_line_clock: u64,
    /// Number of NMI edges delivered (debug).
    pub nmi_count: u64,
    /// Master clock elapsed since reset (debug).
    pub clock: u64,
    /// Address of the instruction currently executing (debug; the CPU is taken
    /// out of `Snes` during `step`, so `cpu.pc` reads as power-on there).
    pub live_pc: u32,
}

/// State kept across a `Snes::step()` that returned at a DMA frame-boundary
/// park in the middle of an S-CPU instruction.
///
/// The suspended bus access is stored together with the instruction start
/// CPU state and the ordered bus responses already delivered during that
/// instruction. Resuming replays those responses into a fresh S-CPU coroutine
/// and then services the pending request, which makes clones and save states
/// self-contained without serializing the coroutine stack.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DmaStepPause {
    /// The bus request whose response waits for the DMA tail to finish.
    request: crate::cpu_coroutine::BusRequest,
    /// S-SMP actor park state at the moment of the pause.
    apu_waiting: Option<u64>,
    apu_parked_clocks: u32,
    /// DMA master clocks charged to the suspended instruction so far (they are
    /// folded into `cpu.cycles` when the instruction completes).
    dma_cpu_cycles: u32,
    /// CPU clock counter at the start of the suspended instruction and the
    /// portion of its CPU clocks already returned to the caller.
    instruction_cpu_start: u64,
    reported_cpu_in_instr: u64,
    /// CPU state at the start of the suspended instruction.
    instruction_start_cpu: Cpu,
    /// Bus requests answered before the parked request, with their responses.
    request_log: Vec<(
        crate::cpu_coroutine::BusRequest,
        crate::cpu_coroutine::BusResponse,
    )>,
    /// CPU register snapshot at the pending request, without DMA clock credits.
    cpu_snapshot: Cpu,
}

struct ApuPeer<'a> {
    coro: &'a mut crate::apu::ApuCoroutine,
    apu: Option<Box<crate::apu::Apu>>,
    /// Master clock at which the S-SMP parks at a `$F4-$F7` sample read.
    waiting: Option<u64>,
    /// Master clocks accumulated while parked. ares `Thread::synchronize(cpu)`
    /// resumes the CPU at an instruction boundary, so the parked read must not
    /// resolve mid-instruction: the credit is flushed when the S-CPU finishes
    /// the instruction.
    parked_clocks: u32,
}
impl ApuPeer<'_> {
    /// Advance the S-SMP by `clocks` master clocks at `clock` (ares
    /// `Thread::synchronize`). The S-SMP stops exactly at the S-CPU clock.
    fn advance(&mut self, clocks: u32, clock: u64, rate: u64) {
        if self.waiting.is_some() {
            self.parked_clocks = self.parked_clocks.saturating_add(clocks);
            return;
        }
        // Credit deferred since the last `$2140-$2143` synchronization is
        // flushed together with this access (`SNES_PORT_SYNC`).
        let deferred = std::mem::take(&mut self.parked_clocks);
        let total = deferred.saturating_add(clocks);
        let start = clock.saturating_sub(u64::from(deferred));
        self.resume_with(total, start, rate);
    }

    /// Hold the S-SMP back until the next synchronization point.
    fn defer(&mut self, clocks: u32) {
        self.parked_clocks = self.parked_clocks.saturating_add(clocks);
    }

    /// Flush credit deferred to the end of an S-CPU instruction.
    fn flush_deferred(&mut self, clock_end: u64, rate: u64) {
        if self.waiting.is_some() {
            return;
        }
        let deferred = std::mem::take(&mut self.parked_clocks);
        if deferred == 0 {
            return;
        }
        let start = clock_end.saturating_sub(u64::from(deferred));
        self.resume_with(deferred, start, rate);
    }

    /// Let the parked S-SMP re-check its sample at a CPU instruction boundary.
    fn flush_parked(&mut self, clock_end: u64, rate: u64) {
        if self.waiting.is_none() {
            return;
        }
        if crate::apu::port_sync() {
            // ares: the blocked `$F4-$F7` access resumes exactly where it
            // stopped once the S-CPU reaches the park clock; no replay credit
            // is consumed or paid back.
            self.parked_clocks = 0;
            self.resume_park(clock_end, rate);
            return;
        }
        let clocks = std::mem::take(&mut self.parked_clocks);
        // `advance_master_clock` compares the S-CPU clock at the *end* of the
        // stepped window, so hand it the window start.
        let clock = clock_end.saturating_sub(u64::from(clocks));
        self.resume_with(clocks, clock, rate);
        if crate::apu::cpu_latch_park() {
            if let Some(apu) = self.apu.as_mut() {
                apu.sync_dsp_to_cpu_clock();
            }
        }
    }

    fn resume_with(&mut self, clocks: u32, clock: u64, rate: u64) {
        let apu = self.apu.take().expect("actor is not idle");
        let input = crate::apu::ApuInput::Advance {
            apu,
            clocks,
            clock,
            rate,
        };
        match self.coro.resume(input) {
            corosensei::CoroutineResult::Yield(crate::apu::ApuOutput::Stopped(apu)) => {
                self.apu = Some(apu);
                self.waiting = None;
            }
            corosensei::CoroutineResult::Yield(crate::apu::ApuOutput::Parked { apu, target }) => {
                self.apu = Some(apu);
                self.waiting = Some(target);
            }
            _ => unreachable!(),
        }
    }

    fn port_read(&mut self, port: u8) -> u8 {
        self.apu
            .as_mut()
            .expect("actor is not idle")
            .cpu_read(usize::from(port))
    }

    /// Advance the S-SMP to the end of its current instruction (`SNES_PORT_LEAD`).
    fn finish_instruction(&mut self, clock: u64, rate: u64) {
        if self.waiting.is_some() {
            return;
        }
        let apu = self.apu.take().expect("actor is not idle");
        let input = crate::apu::ApuInput::FinishInstruction { apu, clock, rate };
        match self.coro.resume(input) {
            corosensei::CoroutineResult::Yield(crate::apu::ApuOutput::Stopped(apu)) => {
                self.apu = Some(apu);
                self.waiting = None;
            }
            corosensei::CoroutineResult::Yield(crate::apu::ApuOutput::Parked { apu, target }) => {
                self.apu = Some(apu);
                self.waiting = Some(target);
            }
            _ => unreachable!(),
        }
    }

    /// Run the S-SMP to the first suspension point at or past `clock`
    /// (`SNES_WRITE_ACCESS_STOP`).
    fn finish_access(&mut self, clock: u64, rate: u64) {
        if self.waiting.is_some() {
            return;
        }
        let apu = self.apu.take().expect("actor is not idle");
        let input = crate::apu::ApuInput::FinishAccess { apu, clock, rate };
        match self.coro.resume(input) {
            corosensei::CoroutineResult::Yield(crate::apu::ApuOutput::Stopped(apu)) => {
                self.apu = Some(apu);
                self.waiting = None;
            }
            corosensei::CoroutineResult::Yield(crate::apu::ApuOutput::Parked { apu, target }) => {
                self.apu = Some(apu);
                self.waiting = Some(target);
            }
            _ => unreachable!(),
        }
    }

    /// Resume a parked `$F4-$F7` access once the S-CPU has reached its clock.
    fn resume_park(&mut self, clock: u64, rate: u64) {
        if self.waiting.is_none() {
            return;
        }
        let apu = self.apu.take().expect("actor is not idle");
        let input = crate::apu::ApuInput::ResumePark { apu, clock, rate };
        match self.coro.resume(input) {
            corosensei::CoroutineResult::Yield(crate::apu::ApuOutput::Stopped(apu)) => {
                self.apu = Some(apu);
                self.waiting = None;
            }
            corosensei::CoroutineResult::Yield(crate::apu::ApuOutput::Parked { apu, target }) => {
                self.apu = Some(apu);
                self.waiting = Some(target);
            }
            _ => unreachable!(),
        }
    }

    fn ipl_rom_enabled(&self) -> bool {
        self.apu
            .as_ref()
            .expect("actor is not idle")
            .ipl_rom_enabled()
    }

    fn lead_smp(&mut self, clocks: u32, clock: u64, rate: u64) {
        if self.waiting.is_some() {
            return;
        }
        let apu = self.apu.take().expect("actor is not idle");
        let input = crate::apu::ApuInput::LeadSmp {
            apu,
            clocks,
            clock,
            rate,
        };
        match self.coro.resume(input) {
            corosensei::CoroutineResult::Yield(crate::apu::ApuOutput::Stopped(apu)) => {
                self.apu = Some(apu);
                self.waiting = None;
            }
            corosensei::CoroutineResult::Yield(crate::apu::ApuOutput::Parked { apu, target }) => {
                self.apu = Some(apu);
                self.waiting = Some(target);
            }
            _ => unreachable!(),
        }
    }

    fn port_write(&mut self, port: u8, value: u8) {
        self.apu
            .as_mut()
            .expect("actor is not idle")
            .cpu_write(usize::from(port), value);
    }
}
impl Snes {
    /// Create a system around a parsed cartridge.
    pub fn new(cart: Cartridge) -> Self {
        let region = cart.header().region();
        let has_superfx = cart.header().has_superfx();
        let has_sdd1 = cart.header().has_sdd1();
        let has_sa1 = cart.header().has_sa1();
        let has_spc7110 = cart.header().has_spc7110();
        let has_obc1 = cart.header().has_obc1();
        let has_sharp_rtc = cart.header().has_sharp_rtc();
        let sufami_turbo = if cart.is_sufami_turbo() {
            Some(SufamiTurbo::default())
        } else {
            None
        };
        let smw_calibrated =
            cart.header().title.trim() == "SUPER MARIOWORLD" && cart.header().checksum == 0xA0DA;
        // Built before `cart` moves into the machine below.
        let spc7110 = if has_spc7110 {
            Some(Spc7110::new(
                cart.rom(),
                cart.sram().len(),
                cart.header().has_epson_rtc(),
            ))
        } else {
            None
        };
        let mut ppu = Ppu::new();
        ppu.set_region(region);
        // ares randomises APU RAM and the S-DSP register file from the same
        // deterministic power-on stream that fills work RAM.
        let (apu_ram, dsp_registers) = crate::random::power_on_apu();
        let mut apu = Apu::new();
        apu.load_power_on_state(&apu_ram, &dsp_registers);
        let bsx = if cart.header().is_bsx() {
            Some(Bsx::new(cart.rom().to_vec()))
        } else {
            None
        };
        Self {
            cpu: Cpu::new(),
            cpu_coroutine: crate::cpu_coroutine::CpuCoroutineSlot::default(),
            nested_cpu: crate::cpu_coroutine::CpuNestedSlot::default(),
            co: crate::co_apu::CoSchedSlot::default(),
            ipl: [0; 64],
            apu_actor: crate::cpu_coroutine::ApuActorSlot::default(),
            apu_actor_driven: false,
            co_sync: None,
            co_driving: false,
            cart,
            bsx,
            st018: None,
            apu,
            ca: crate::sym_scheduler::CaSlot::default(),
            ppu,
            region,
            gsu: if has_superfx { Some(Gsu::new()) } else { None },
            gsu_credit: 0,
            dsp1: None,
            dsp_credit: 0,
            cx4: None,
            cx4_clock: 0,
            sdd1: if has_sdd1 { Some(Sdd1::new()) } else { None },
            sa1: if has_sa1 {
                Some(Sa1::new(region))
            } else {
                None
            },
            spc7110,
            obc1: if has_obc1 { Some(Obc1::new()) } else { None },
            msu1: None,
            msu1_credit: 0,
            sharp_rtc: if has_sharp_rtc {
                Some(SharpRtc::new())
            } else {
                None
            },
            rtc_credit: 0,
            sufami_turbo,
            sa1_credit: 0,
            snes_mar: 0,
            refresh_active: false,
            dma: Dma::new(),
            dma_transfer: None,
            dma_pause: None,
            dma_apu_direct: false,
            dma_apu_parked: false,
            io: CpuIo::new(),
            // ares fills S-CPU work RAM with its structured low-entropy
            // pattern at power-on (`Random::array`), not with zeros; games that
            // read a buffer before initialising it see this data.
            wram: crate::random::power_on_wram(),
            apu_credit: 0,
            ppu_credit: 0,
            nmi_enable: false,
            nmi_flag: false,
            nmi_lock: false,
            fast_rom: false,
            wram_port: 0,
            cpu_stall: 0,
            refresh_done: false,
            refresh_position: 538,
            counter_cpu: 0,
            dma_extra_clocks: 0,
            ppu_hcounter: 0,
            ppu_hcounter_line: 0,
            hdma_setup_position: 12,
            hdma_setup_done: true,
            refresh_pending: false,
            auto_poll_started: false,
            hdma_run_done: false,
            hdma_pending_cost: 0,
            hdma_pending_line: 0,
            hdma_pending_mask: 0,
            hdma_phase: 0,
            hdma_apu_peer: false,
            hdma_apu_writes: std::collections::VecDeque::new(),
            smw_calibrated,
            irq_line: false,
            irq_assert_clock: 0,
            nmi_line: false,
            nmi_hold: 0,
            nmi_line_clock: 0,
            nmi_count: 0,
            clock: 0,
            live_pc: 0,
        }
    }

    /// Work RAM.
    pub fn wram(&self) -> &[u8] {
        &self.wram
    }

    /// Console video region, from the cartridge header.
    pub const fn region(&self) -> Region {
        self.region
    }

    /// Install the DSP-1 firmware and attach the coprocessor.
    ///
    /// The firmware is the 8 KiB `dsp1.rom`/`dsp1b.rom` dump (2K x 3-byte
    /// program ROM followed by 1K x 2-byte data ROM). The board window is
    /// selected from the cartridge mapping and ROM size; passing a different
    /// length is rejected. Firmware is copyrighted chip data, so it is supplied
    /// by the host rather than embedded in this crate.
    pub fn set_dsp1_firmware(&mut self, firmware: &[u8]) -> Result<(), DspError> {
        // Only attach the DSP to a cartridge that declares one. Attaching it
        // regardless lets its window shadow the cartridge's own mapping: on an
        // SA-1 cart the DSP window is 30-3F,B0-BF : 8000-FFFF, exactly where
        // the SA-1 exposes its ROM and registers. Measured with the firmware
        // supplied for every row, that made Rin Kaihou Kudan no Igo Taidou drop
        // from 93.715 to 0.000 and Super Bomberman Panic Bomber World jump from
        // 0.000 to 100.000.
        if !self.cart.header().uses_dsp_coprocessor() {
            return Ok(());
        }
        let window = DspWindow::select(
            self.cart.header().mapping,
            self.cart.rom().len(),
            self.cart.sram().len(),
        );
        let dsp = NecDsp::from_firmware(firmware, window)?;
        self.dsp1 = Some(dsp);
        self.dsp_credit = 0;
        Ok(())
    }

    /// Install the CX4 firmware and attach the coprocessor.
    ///
    /// The firmware is the 3 KiB `cx4.rom` dump (1K x 3-byte data ROM). The
    /// program itself lives in the game ROM and is loaded through the HG51B
    /// instruction cache. The firmware is copyrighted chip data supplied by the
    /// host.
    pub fn set_cx4_firmware(&mut self, firmware: &[u8]) -> Result<(), Cx4Error> {
        // Same reasoning as set_dsp1_firmware: attaching the coprocessor for a
        // cart that does not have one is not inert. Supplying the Cx4 image for
        // every row made Rin Kaihou Kudan no Igo Taidou (SA-1) drop from 93.715
        // to 0.000 and Super Bomberman Panic Bomber World (SA-1) rise from
        // 0.000 to 100.000, so the Cx4 was shadowing the SA-1's own window.
        if !self.cart.header().uses_cx4_coprocessor() {
            return Ok(());
        }
        self.cx4 = Some(Cx4::from_firmware(firmware)?);
        self.cx4_clock = 0;
        Ok(())
    }

    /// Take a typed snapshot of the full mutable state.
    ///
    /// The ROM and the derived region are not included: a snapshot is meant to
    /// be restored into a system with the same cartridge inserted.
    pub fn snapshot(&self) -> SnesState {
        SnesState {
            magic: SAVE_STATE_MAGIC,
            version: SAVE_STATE_VERSION,
            cpu: self.cpu.clone(),
            apu: self.apu.clone(),
            ppu: self.ppu.clone(),
            gsu: self.gsu.clone(),
            gsu_credit: self.gsu_credit,
            dsp1: self.dsp1.clone(),
            dsp_credit: self.dsp_credit,
            cx4: self.cx4.clone(),
            cx4_clock: self.cx4_clock,
            sdd1: self.sdd1.clone(),
            sa1: self.sa1.clone(),
            spc7110: self.spc7110.clone(),
            obc1: self.obc1,
            msu1: self.msu1.clone(),
            msu1_credit: self.msu1_credit,
            sharp_rtc: self.sharp_rtc,
            rtc_credit: self.rtc_credit,
            sufami_turbo: self.sufami_turbo.clone(),
            sa1_credit: self.sa1_credit,
            snes_mar: self.snes_mar,
            dma: self.dma.clone(),
            dma_transfer: self.dma_transfer.clone(),
            dma_pause: self.dma_pause.clone(),
            io: self.io.clone(),
            wram: self.wram.clone(),
            sram: self.cart.sram().to_vec(),
            competition: self.cart.competition().copied(),
            apu_credit: self.apu_credit,
            ppu_credit: self.ppu_credit,
            nmi_enable: self.nmi_enable,
            nmi_flag: self.nmi_flag,
            fast_rom: self.fast_rom,
            live_pc: self.live_pc,
            wram_port: self.wram_port,
            cpu_stall: self.cpu_stall,
            refresh_done: self.refresh_done,
            refresh_position: self.refresh_position,
            counter_cpu: self.counter_cpu,
            dma_extra_clocks: self.dma_extra_clocks,
            ppu_hcounter: self.ppu_hcounter,
            ppu_hcounter_line: self.ppu_hcounter_line,
            hdma_setup_position: self.hdma_setup_position,
            hdma_setup_done: self.hdma_setup_done,
            refresh_pending: self.refresh_pending,
            auto_poll_started: self.auto_poll_started,
            hdma_run_done: self.hdma_run_done,
            hdma_pending_cost: self.hdma_pending_cost,
            hdma_pending_line: self.hdma_pending_line,
            hdma_pending_mask: self.hdma_pending_mask,
            hdma_phase: self.hdma_phase,
            irq_line: self.irq_line,
            irq_assert_clock: self.irq_assert_clock,
            nmi_line: self.nmi_line,
            nmi_hold: self.nmi_hold,
            nmi_line_clock: self.nmi_line_clock,
            nmi_count: self.nmi_count,
            clock: self.clock,
        }
    }

    /// Restore a snapshot taken by [`Self::snapshot`].
    ///
    /// Fails if the snapshot was made for a different cartridge size (WRAM or
    /// SRAM length mismatch) or is from an incompatible format.
    pub fn restore(&mut self, state: &SnesState) -> Result<(), StateError> {
        if state.magic != SAVE_STATE_MAGIC || state.version != SAVE_STATE_VERSION {
            return Err(StateError::InvalidHeader);
        }
        if state.wram.len() != WRAM_SIZE {
            return Err(StateError::WramSize {
                expected: WRAM_SIZE,
                found: state.wram.len(),
            });
        }
        if state.sram.len() != self.cart.sram().len() {
            return Err(StateError::SramSize {
                expected: self.cart.sram().len(),
                found: state.sram.len(),
            });
        }
        if !state.ppu.state_lengths_valid() {
            return Err(StateError::Corrupt("PPU memory"));
        }
        if !state.apu.state_lengths_valid() {
            return Err(StateError::Corrupt("APU RAM"));
        }

        self.cpu = state.cpu.clone();
        self.apu = state.apu.clone();
        self.ppu = state.ppu.clone();
        self.gsu = state.gsu.clone();
        self.gsu_credit = state.gsu_credit;
        self.dsp1 = state.dsp1.clone();
        self.dsp_credit = state.dsp_credit;
        self.cx4 = state.cx4.clone();
        self.apu.set_cx4_schedule(self.cart.header().has_cx4());
        self.cx4_clock = state.cx4_clock;
        self.sdd1 = state.sdd1.clone();
        self.sa1 = state.sa1.clone();
        self.spc7110 = state.spc7110.clone();
        if self.spc7110.is_some() {
            // The program/data ROM is not serialized; re-attach it.
            let rom = self.cart.rom().to_vec();
            if let Some(spc7110) = self.spc7110.as_mut() {
                spc7110.attach_rom(&rom);
            }
        }
        self.obc1 = state.obc1;
        if let (Some(current), Some(saved)) = (self.msu1.as_mut(), state.msu1.as_ref()) {
            // Media is host-attached content, like the ROM; keep it across a
            // restore and only replace the streamer state.
            current.restore_state(saved);
        } else {
            self.msu1 = state.msu1.clone();
        }
        self.msu1_credit = state.msu1_credit;
        self.sharp_rtc = state.sharp_rtc;
        self.rtc_credit = state.rtc_credit;
        if let (Some(current), Some(saved)) =
            (self.sufami_turbo.as_mut(), state.sufami_turbo.as_ref())
        {
            current.restore_state(saved);
        } else {
            self.sufami_turbo = state.sufami_turbo.clone();
        }
        self.sa1_credit = state.sa1_credit;
        self.snes_mar = state.snes_mar;
        self.dma = state.dma.clone();
        self.dma_transfer = state.dma_transfer.clone();
        self.dma_pause = state.dma_pause.clone();
        self.dma_apu_direct = false;
        self.dma_apu_parked = false;
        self.io = state.io.clone();
        self.wram.copy_from_slice(&state.wram);
        self.cart.sram_mut().copy_from_slice(&state.sram);
        self.cart.set_competition(state.competition);
        self.apu_credit = state.apu_credit;
        self.ppu_credit = state.ppu_credit;
        self.nmi_enable = state.nmi_enable;
        self.nmi_flag = state.nmi_flag;
        self.fast_rom = state.fast_rom;
        self.live_pc = state.live_pc;
        self.wram_port = state.wram_port;
        self.cpu_stall = state.cpu_stall;
        self.refresh_done = state.refresh_done;
        self.refresh_position = state.refresh_position;
        self.counter_cpu = state.counter_cpu;
        self.dma_extra_clocks = state.dma_extra_clocks;
        self.ppu_hcounter = state.ppu_hcounter;
        self.ppu_hcounter_line = state.ppu_hcounter_line;
        self.hdma_setup_position = state.hdma_setup_position;
        self.hdma_setup_done = state.hdma_setup_done;
        self.refresh_pending = state.refresh_pending;
        self.auto_poll_started = state.auto_poll_started;
        self.hdma_run_done = state.hdma_run_done;
        self.hdma_pending_cost = state.hdma_pending_cost;
        self.hdma_pending_line = state.hdma_pending_line;
        self.hdma_pending_mask = state.hdma_pending_mask;
        self.hdma_phase = state.hdma_phase;
        self.hdma_apu_peer = false;
        self.hdma_apu_writes.clear();
        self.irq_line = state.irq_line;
        self.irq_assert_clock = state.irq_assert_clock;
        self.nmi_line = state.nmi_line;
        self.nmi_hold = state.nmi_hold;
        self.nmi_line_clock = state.nmi_line_clock;
        self.nmi_lock = false;
        self.nmi_count = state.nmi_count;
        self.clock = state.clock;
        // The coroutines are transient: the restored `Apu` (including the
        // S-SMP plan position and clock credit) resumes the actor, and a paused
        // S-CPU instruction replays its stored request log from the start.
        self.cpu_coroutine = crate::cpu_coroutine::CpuCoroutineSlot::default();
        self.apu_actor = crate::cpu_coroutine::ApuActorSlot::default();
        self.apu_actor_driven = false;
        Ok(())
    }

    /// Serialize the full state to bytes.
    ///
    /// The layout is `bincode` over [`SnesState`]; it is versioned by the
    /// `magic`/`version` fields and is not a stable cross-version file format.
    pub fn save_state(&self) -> Vec<u8> {
        bincode::serialize(&self.snapshot()).expect("save state serialization cannot fail")
    }

    /// Deserialize and restore a state produced by [`Self::save_state`].
    pub fn load_state(&mut self, bytes: &[u8]) -> Result<(), StateError> {
        if bytes.len() > MAX_STATE_BYTES {
            return Err(StateError::Corrupt("save state exceeds 64 MiB"));
        }
        use bincode::Options as _;
        let state: SnesState = bincode::DefaultOptions::new()
            .with_fixint_encoding()
            .allow_trailing_bytes()
            .with_limit(MAX_STATE_BYTES as u64)
            .deserialize(bytes)
            .map_err(|error| StateError::Decode(error.to_string()))?;
        self.restore(&state)
    }

    /// Mutable work RAM, for save states and tests.
    pub fn wram_mut(&mut self) -> &mut [u8] {
        &mut self.wram
    }

    /// Set the buttons held on a controller port (`0` or `1`).
    ///
    /// Bits use [`crate::io::button`], which matches the `$4218-$421F` layout.
    pub fn set_joypad(&mut self, port: usize, state: u16) {
        self.io.set_joypad(port, state);
    }

    /// Buttons held on a controller port (`0` or `1`).
    pub fn joypad(&self, port: usize) -> u16 {
        self.io.joypad(port)
    }

    /// Select the device attached to physical controller port `port` (`0` or
    /// `1`). The default is [`crate::PortDevice::Gamepad`].
    ///
    /// Changing the device resets that port's serial runtime state while
    /// keeping host-held inputs. Attach devices before resetting the machine
    /// for deterministic power-on behaviour.
    pub fn set_port_device(&mut self, port: usize, device: crate::PortDevice) {
        self.io.set_port_device(port, device);
    }

    /// Device attached to physical controller port `port`.
    pub fn port_device(&self, port: usize) -> crate::PortDevice {
        self.io.port_device(port)
    }

    /// Clears host-held input on physical controller port `port`.
    ///
    /// Used when the host switches devices or reloads a saved state, so a
    /// pending mouse delta or held peripheral button cannot leak across the
    /// change. The attached device and mouse sensitivity are kept.
    pub fn reset_host_input(&mut self, port: usize) {
        self.io.reset_host_input(port);
    }

    /// Resets physical controller port `port`'s dormant Mouse state to the
    /// power-on default (no pending/report state, Slow sensitivity).
    pub fn normalize_dormant_mouse(&mut self, port: usize) {
        self.io.normalize_dormant_mouse(port);
    }

    /// Sets one of a Super Multitap's four internal gamepads.
    ///
    /// `port` is the physical port holding the multitap and `slot` is
    /// `0..=3`. Slots 0/1 appear when the port's iobit is high (power-on
    /// default); slots 2/3 when it is low.
    pub fn set_multitap_joypad(&mut self, port: usize, slot: usize, state: u16) {
        self.io.set_multitap_joypad(port, slot, state);
    }

    /// Buttons currently set for one of a Super Multitap's internal pads.
    pub fn multitap_joypad(&self, port: usize, slot: usize) -> u16 {
        self.io.multitap_joypad(port, slot)
    }

    /// Adds SNES Mouse motion and buttons since the previous latch.
    ///
    /// `dx` is positive right and `dy` positive down. Motion accumulates
    /// until the mouse's latch edge; the report uses sign-magnitude fields
    /// scaled by the current sensitivity.
    pub fn set_mouse(&mut self, port: usize, dx: i32, dy: i32, left: bool, right: bool) {
        self.io.set_mouse(port, dx, dy, left, right);
    }

    /// Selects the SNES Mouse sensitivity directly.
    pub fn set_mouse_sensitivity(&mut self, port: usize, sensitivity: crate::MouseSensitivity) {
        self.io.set_mouse_sensitivity(port, sensitivity);
    }

    /// Current SNES Mouse sensitivity for a port.
    pub fn mouse_sensitivity(&self, port: usize) -> crate::MouseSensitivity {
        self.io.mouse_sensitivity(port)
    }

    /// Replaces all Super Scope input fields (position and buttons).
    pub fn set_super_scope(&mut self, port: usize, input: crate::SuperScopeInput) {
        self.io.set_super_scope(port, input);
    }

    /// Current Super Scope input fields.
    pub fn super_scope(&self, port: usize) -> crate::SuperScopeInput {
        self.io.super_scope(port)
    }

    /// Sets the Super Scope crosshair in screen pixels.
    pub fn set_super_scope_position(&mut self, port: usize, x: i16, y: i16) {
        self.io.set_super_scope_position(port, x, y);
    }

    /// Sets the Super Scope trigger.
    pub fn set_super_scope_trigger(&mut self, port: usize, pressed: bool) {
        self.io.set_super_scope_trigger(port, pressed);
    }

    /// Sets the Super Scope cursor button.
    pub fn set_super_scope_cursor(&mut self, port: usize, pressed: bool) {
        self.io.set_super_scope_cursor(port, pressed);
    }

    /// Sets the Super Scope pause button.
    pub fn set_super_scope_pause(&mut self, port: usize, pressed: bool) {
        self.io.set_super_scope_pause(port, pressed);
    }

    /// Sets the Super Scope turbo switch.
    pub fn set_super_scope_turbo(&mut self, port: usize, pressed: bool) {
        self.io.set_super_scope_turbo(port, pressed);
    }

    /// Whether NMI is enabled by the last `$4200` write (debug).
    pub const fn nmi_enabled(&self) -> bool {
        self.nmi_enable
    }

    /// Install a user-supplied 64-byte SPC700 IPL ROM.
    pub fn set_ipl(&mut self, ipl: [u8; crate::apu::IPL_SIZE]) {
        self.ipl = ipl;
        self.apu.set_ipl(ipl);
        if crate::apu::ca_enabled() {
            self.install_ca(ipl);
        }
        self.install_co();
    }

    /// Build the cooperative APU (`SNES_CO_SCHED`) from the stored IPL ROM.
    fn install_co(&mut self) {
        if !crate::apu::co_sched() {
            return;
        }
        let (ram, dsp_registers) = crate::random::power_on_apu();
        let mut core = crate::spc700::Spc700::new();
        core.pc = 0xFFC0;
        let co = crate::co_apu::CoSched::new(self.ipl, &ram, &dsp_registers, core);
        if std::env::var_os("CO_TRACE").is_some() {
            co.smp.borrow_mut().enable_trace();
        }
        self.co = crate::co_apu::CoSchedSlot(Some(Box::new(co)));
    }

    /// Attach an MSU1 data ROM (`msu1.data.rom`), enabling `$2000-$2007`.
    ///
    /// The window exists only while media is attached, mirroring ares' board
    /// selection from the presence of `msu1.data.rom`.
    pub fn set_msu1_data(&mut self, data: Vec<u8>) {
        match self.msu1.as_mut() {
            Some(msu1) => msu1.set_data(data),
            None => {
                let mut msu1 = Msu1::new();
                msu1.set_data(data);
                msu1.power();
                self.msu1 = Some(msu1);
            }
        }
    }

    /// Attach (or replace) an MSU1 PCM track (`track-N.pcm`).
    pub fn set_msu1_track(&mut self, track: u16, pcm: Vec<u8>) {
        match self.msu1.as_mut() {
            Some(msu1) => msu1.set_track(track, pcm),
            None => {
                let mut msu1 = Msu1::new();
                msu1.set_track(track, pcm);
                msu1.power();
                self.msu1 = Some(msu1);
            }
        }
    }

    /// Set the Sharp S-RTC calendar from a Unix timestamp.
    ///
    /// The core has no host clock; hosts that want wall-clock time call this
    /// before starting the machine (the default is 2000-01-01 00:00:00 UTC).
    pub fn set_sharp_rtc_time(&mut self, unix: i64) {
        if let Some(rtc) = self.sharp_rtc.as_mut() {
            rtc.set_unix(unix);
        }
    }

    /// The Sharp S-RTC calendar, `(second, minute, hour, day, month, year,
    /// weekday)` with an absolute year and 0 = Sunday.
    pub fn sharp_rtc_calendar(&self) -> Option<(u32, u32, u32, u32, u32, u32, u32)> {
        self.sharp_rtc.as_ref().map(SharpRtc::calendar)
    }

    /// Attach a Sufami Turbo slot cartridge (0 = A, 1 = B).
    ///
    /// Returns `false` when the inserted cartridge is not a Sufami Turbo base
    /// cartridge, in which case the slots do not exist.
    pub fn set_sufami_turbo_slot(&mut self, slot: usize, rom: Vec<u8>, ram: Vec<u8>) -> bool {
        let Some(sufami) = self.sufami_turbo.as_mut() else {
            return false;
        };
        sufami.set_slot(slot, rom, ram);
        true
    }

    /// Whether the inserted cartridge provides Sufami Turbo slots.
    pub const fn has_sufami_turbo(&self) -> bool {
        self.sufami_turbo.is_some()
    }

    /// Take the MSU1 stereo samples produced since the last drain (44.1 kHz).
    pub fn drain_msu1_samples(&mut self) -> Vec<crate::msu1::Msu1Sample> {
        self.msu1
            .as_mut()
            .map(Msu1::drain_samples)
            .unwrap_or_default()
    }

    /// Reset the CPU and fetch the reset vector through the system bus.
    pub fn reset(&mut self) -> u32 {
        self.apu.set_cx4_schedule(self.cart.header().has_cx4());
        self.apu.reset();
        self.ppu.reset();
        // `Ppu::reset` preserves the region, but re-assert it in case the field
        // order changes; the master clock ratio also depends on it.
        self.ppu.set_region(self.region);
        if let Some(gsu) = self.gsu.as_mut() {
            gsu.power();
        }
        self.gsu_credit = 0;
        if let Some(dsp) = self.dsp1.as_mut() {
            dsp.power();
        }
        self.dsp_credit = 0;
        if let Some(cx4) = self.cx4.as_mut() {
            cx4.power();
        }
        self.cx4_clock = 0;
        if let Some(sdd1) = self.sdd1.as_mut() {
            sdd1.power();
        }
        if let Some(sa1) = self.sa1.as_mut() {
            sa1.power(self.region);
        }
        if let Some(spc7110) = self.spc7110.as_mut() {
            spc7110.power();
        }
        if self.obc1.is_some() {
            let ram = self.cart.sram();
            if let Some(obc1) = self.obc1.as_mut() {
                obc1.power(ram);
            }
        }
        if let Some(msu1) = self.msu1.as_mut() {
            msu1.power();
        }
        self.msu1_credit = 0;
        if let Some(rtc) = self.sharp_rtc.as_mut() {
            rtc.power();
        }
        self.rtc_credit = 0;
        self.cpu_coroutine = crate::cpu_coroutine::CpuCoroutineSlot::default();
        self.nested_cpu = crate::cpu_coroutine::CpuNestedSlot::default();
        self.co = crate::co_apu::CoSchedSlot::default();
        self.install_co();
        self.apu_actor = crate::cpu_coroutine::ApuActorSlot::default();
        self.apu_actor_driven = false;
        self.co_sync = None;
        self.co_driving = false;
        self.sa1_credit = 0;
        self.snes_mar = 0;
        self.refresh_active = false;
        self.dma.hdma_reset();
        self.dma_transfer = None;
        self.dma_pause = None;
        self.dma_apu_direct = false;
        self.dma_apu_parked = false;
        if let Some(competition) = self.cart.competition_mut() {
            competition.power();
        }
        self.io.reset();
        self.io.set_vdisp(self.ppu.vdisp());
        self.apu_credit = 0;
        self.ppu_credit = 0;
        self.nmi_enable = false;
        self.nmi_flag = false;
        self.nmi_lock = false;
        self.fast_rom = false;
        self.wram_port = 0;
        self.irq_line = false;
        self.nmi_line = false;
        self.nmi_count = 0;
        self.auto_poll_started = false;
        self.hdma_run_done = false;
        self.cpu_stall = 0;
        self.refresh_done = false;
        self.refresh_position = 538;
        self.counter_cpu = 0;
        self.dma_extra_clocks = 0;
        self.ppu_hcounter = 0;
        self.ppu_hcounter_line = 0;
        self.hdma_setup_position = 12;
        self.hdma_setup_done = true;
        self.refresh_pending = false;
        self.hdma_pending_cost = 0;
        self.hdma_pending_line = 0;
        self.hdma_pending_mask = 0;
        self.hdma_phase = 0;
        self.hdma_apu_peer = false;
        self.hdma_apu_writes.clear();
        self.irq_assert_clock = 0;
        self.nmi_hold = 0;
        self.nmi_line_clock = 0;
        self.live_pc = 0;
        self.clock = 0;
        self.apu.debug.set_clock(0);
        let reset_cost = {
            let mut bus = SnesBus {
                wram: &mut self.wram,
                cart: &mut self.cart,
                bsx: &mut self.bsx,
                st018: &mut self.st018,
                gsu: &mut self.gsu,
                dsp1: &mut self.dsp1,
                cx4: &mut self.cx4,
                sdd1: &mut self.sdd1,
                sa1: &mut self.sa1,
                spc7110: &mut self.spc7110,
                obc1: &mut self.obc1,
                msu1: &mut self.msu1,
                sharp_rtc: &mut self.sharp_rtc,
                sufami_turbo: &mut self.sufami_turbo,
                snes_mar: &mut self.snes_mar,
                clock: self.clock,
                snes_refresh: self.refresh_active,
                apu: &mut self.apu,
                ppu: &mut self.ppu,
                ppu_hcounter: &self.ppu_hcounter,
                ppu_hcounter_line: &self.ppu_hcounter_line,
                dma: &mut self.dma,
                io: &mut self.io,
                nmi_enable: &mut self.nmi_enable,
                nmi_flag: &mut self.nmi_flag,
                nmi_line: &mut self.nmi_line,
                nmi_hold: &mut self.nmi_hold,
                nmi_lock: &mut self.nmi_lock,
                fast_rom: &mut self.fast_rom,
                wram_port: &mut self.wram_port,
                vblank: false,
                hblank: false,
            };
            self.cpu.reset(&mut bus)
        };
        // `Cpu::reset` models ares' reset as `step(132)` plus the
        // emulation-mode interrupt sequence, but the bus view used for the
        // reset does not own the system clock. Advance the rest of the machine
        // by the same amount so the S-SMP/PPU start on the same master clock
        // as the first S-CPU instruction (ares H=186 at the first fetch).
        self.advance_peripherals(reset_cost);
        reset_cost
    }

    /// Execute one CPU instruction or interrupt.
    ///
    /// The instruction runs against [`Snes`] itself, so every bus access can
    /// advance the S-SMP, S-PPU and DMA engines to the exact master clock of
    /// that access (ares' cooperative-thread ordering). The CPU is swapped out
    /// for the duration of the call so the system bus can borrow the rest of
    /// the machine.
    pub fn step(&mut self) -> u32 {
        // A general-purpose DMA in progress admits no S-CPU bus activity until
        // it completes. `run_dma` parks a transfer at a frame boundary so the
        // frame can be presented; resume it once and stop again at the next
        // boundary instead of swallowing the frame inside this step.
        let resuming_pause = self.dma_pause.is_some();
        if !resuming_pause && self.dma_transfer.is_some() {
            return self.run_dma(0);
        }
        if !resuming_pause {
            self.live_pc = self.cpu.pc_address();
            if wram_watch_enabled() {
                WATCH_PC.store(self.live_pc, std::sync::atomic::Ordering::Relaxed);
            }
            {
                use std::sync::OnceLock;
                static W: OnceLock<Option<(String, u64, u64)>> = OnceLock::new();
                let w = W.get_or_init(|| {
                    let path = std::env::var("CPU_TRACE_LOG").ok()?;
                    let from = std::env::var("CPU_TRACE_FROM").ok()?.parse().ok()?;
                    let to = std::env::var("CPU_TRACE_TO").ok()?.parse().ok()?;
                    Some((path, from, to))
                });
                if let Some((path, from, to)) = w {
                    if self.clock >= *from && self.clock <= *to {
                        use std::io::Write;
                        if let Ok(mut f) = std::fs::OpenOptions::new()
                            .create(true)
                            .append(true)
                            .open(path)
                        {
                            let _ = writeln!(f, "{} {:06X}", self.clock, self.live_pc);
                        }
                    }
                }
            }
            if crate::cx4::frame_logging() {
                let tag = match self.live_pc {
                    0x001FEF => Some('E'),
                    0x7E_2042 => Some('X'),
                    0x0088C6 => Some('S'),
                    _ => None,
                };
                if let Some(tag) = tag {
                    use std::io::Write;
                    if let Ok(mut f) = std::fs::OpenOptions::new()
                        .create(true)
                        .append(true)
                        .open(std::env::var_os("CX4_FRAME_LOG").unwrap_or_default())
                    {
                        let _ = writeln!(f, "{} {} {}", tag, self.ppu.debug_frame, self.clock);
                    }
                }
            }
            if crate::cx4::spin_logging() {
                let slot = match self.live_pc {
                    0x7E_2696 => Some(0),
                    0x7E_26B8 => Some(1),
                    0x7E_26C5 => Some(2),
                    _ => None,
                };
                if let Some(slot) = slot {
                    crate::cx4::DEBUG_SPIN[slot].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                }
            }
            if crate::cx4::sm_logging() && self.live_pc == 0x88C6 {
                // Debug: the game's frame state machine (`LDX $3A; JMP ($88C9,X)`).
                use std::io::Write;
                let frame = self.ppu.debug_frame;
                let from: u64 = std::env::var("CX4_SM_FROM")
                    .ok()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(0);
                let to: u64 = std::env::var("CX4_SM_TO")
                    .ok()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(u64::MAX);
                if (from..=to).contains(&frame) {
                    let index = (usize::from(self.cpu.d).wrapping_add(0x3A)) & 0x1FFF;
                    if let Ok(mut f) = std::fs::OpenOptions::new()
                        .create(true)
                        .append(true)
                        .open(std::env::var_os("CX4_SM_LOG").unwrap_or_default())
                    {
                        let _ = writeln!(f, "{} {:02X}", frame, self.wram[index]);
                    }
                }
            }
            if crate::cx4::job_logging() {
                crate::cx4::DEBUG_PC.store(
                    u64::from(self.live_pc),
                    std::sync::atomic::Ordering::Relaxed,
                );
                crate::cx4::DEBUG_SP
                    .store(u64::from(self.cpu.s), std::sync::atomic::Ordering::Relaxed);
            }
            // ares `CPU::step` clears `irqLock` as each bus access starts; the one
            // case that matters is a `$4200` write, which is its instruction's last
            // access, so clearing once per instruction is equivalent.
            self.nmi_lock = false;
        }
        if crate::apu::co_sched() && self.co.0.is_some() {
            return self.step_co_sched();
        }
        if crate::apu::sym_sched() {
            if crate::apu::sym_nested() && self.ca.0.is_some() {
                return self.step_sym_sched_nested();
            }
            return self.step_sym_sched();
        }
        if let Some(sa1) = self.sa1.as_mut() {
            if !resuming_pause {
                sa1.snes_live_pc = self.cpu.pc_address();
            }
            sa1.master_clock = self.clock;
        }
        let paused = self.dma_pause.take();
        let mut coroutine = self.cpu_coroutine.take_or_new();
        let mut actor_coro = self
            .apu_actor
            .0
            .take()
            .unwrap_or_else(crate::apu::new_apu_coroutine);
        let mut peer = ApuPeer {
            coro: &mut actor_coro,
            apu: Some(Box::new(std::mem::take(&mut self.apu))),
            waiting: paused.as_ref().and_then(|pause| pause.apu_waiting),
            parked_clocks: paused.as_ref().map_or(0, |pause| pause.apu_parked_clocks),
        };
        // The actor owns the S-SMP for this step; `advance_peripherals` must
        // not tick it a second time.
        self.apu_actor_driven = true;
        // The real APU lives in `peer` for this step, so HDMA `$2140-$2143`
        // writes are buffered with their trigger clock and applied by the
        // peer instead of hitting the `self.apu` placeholder.
        self.hdma_apu_peer = true;
        self.hdma_apu_writes.clear();
        let rate = self.region.master_clock();
        let mut cycles = 0u32;
        let mut dma_cpu_cycles = paused.as_ref().map_or(0, |pause| pause.dma_cpu_cycles);
        let mut instruction_cpu_start = paused
            .as_ref()
            .map_or(0, |pause| pause.instruction_cpu_start);
        let mut reported_cpu_in_instr = paused
            .as_ref()
            .map_or(0, |pause| pause.reported_cpu_in_instr);
        let mut instruction_start_cpu = paused
            .as_ref()
            .map(|pause| pause.instruction_start_cpu.clone());
        let mut paused_snapshot = paused.as_ref().map(|pause| pause.cpu_snapshot.clone());
        let mut request_log: Vec<(
            crate::cpu_coroutine::BusRequest,
            crate::cpu_coroutine::BusResponse,
        )> = paused
            .as_ref()
            .map(|pause| pause.request_log.clone())
            .unwrap_or_default();
        let mut replay_index = 0usize;
        let mut replaying = paused.is_some();
        let mut pending_request = paused.as_ref().map(|pause| pause.request);
        // Address of the S-CPU access currently in flight (`SNES_PORT_SYNC`).
        let mut apu_last_access: u32 = 0;

        // Return from `step` with the current instruction suspended; the next
        // step resumes the DMA tail, replays the logged requests and then
        // answers this pending request. No live coroutine stack is kept, so
        // clones and save states can continue the same instruction.
        macro_rules! park_dma_step {
            ($request:expr) => {{
                let snapshot = self
                    .cpu_coroutine
                    .snapshot_cpu()
                    .or_else(|| paused_snapshot.clone());
                let cpu_so_far = snapshot.as_ref().map_or(reported_cpu_in_instr, |cpu| {
                    cpu.cycles.saturating_sub(instruction_cpu_start)
                });
                let cpu_new = cpu_so_far.saturating_sub(reported_cpu_in_instr);
                let pause = DmaStepPause {
                    request: $request,
                    apu_waiting: peer.waiting,
                    apu_parked_clocks: peer.parked_clocks,
                    dma_cpu_cycles,
                    instruction_cpu_start,
                    reported_cpu_in_instr: cpu_so_far,
                    instruction_start_cpu: instruction_start_cpu
                        .clone()
                        .expect("paused instruction start CPU"),
                    request_log: request_log.clone(),
                    cpu_snapshot: snapshot.clone().expect("paused CPU snapshot"),
                };
                if let Some(mut cpu) = snapshot {
                    cpu.cycles = cpu.cycles.saturating_add(u64::from(dma_cpu_cycles));
                    self.cpu = cpu;
                }
                let drain_clock = self.clock;
                self.advance_peer_with_hdma_writes(&mut peer, 0, drain_clock, rate);
                while let Some((_, port, value)) = self.hdma_apu_writes.pop_front() {
                    peer.port_write(port, value);
                }
                self.hdma_apu_peer = false;
                let apu = *peer.apu.take().expect("APU actor not idle");
                self.apu = apu;
                self.apu_actor_driven = false;
                drop(peer);
                self.cpu_coroutine.0 = None;
                self.apu_actor.0 = Some(actor_coro);
                self.dma_pause = Some(pause);
                let extra = std::mem::take(&mut self.dma_extra_clocks);
                let cpu_new = u32::try_from(cpu_new).unwrap_or(u32::MAX);
                return cycles.saturating_add(cpu_new).saturating_add(extra);
            }};
        }

        macro_rules! answer_request {
            ($request:expr) => {{
                use crate::cpu_coroutine::{BusRequest, BusResponse};
                let request = $request;
                let response = match request {
                    BusRequest::Read { address, .. }
                        if address & 0x40_FF00 == 0x2100
                            && (0x2140..=0x2143).contains(&(address & 0xFFFF)) =>
                    {
                        let port = ((address & 0xFFFF) - 0x2140) as u8;
                        if crate::apu::port_sync() {
                            // ares `CPU::readAPU`: `synchronize(smp)` before
                            // the port latch is sampled.
                            peer.finish_access(self.clock, rate);
                        }
                        let value = peer.port_read(port);
                        if let Some(apu) = peer.apu.as_mut() {
                            apu.debug
                                .record_cpu_read(self.clock, usize::from(port), value);
                        }
                        BusResponse::Byte(value)
                    }
                    BusRequest::Write { address, value }
                        if address & 0x40_FF00 == 0x2100
                            && (0x2140..=0x2143).contains(&(address & 0xFFFF)) =>
                    {
                        let port = ((address & 0xFFFF) - 0x2140) as u8;
                        if crate::apu::port_sync() {
                            // ares `CPU::writeAPU`: `synchronize(smp)` before
                            // the write latches.
                            peer.finish_access(self.clock, rate);
                        }
                        if crate::apu::write_access_stop() {
                            peer.finish_access(self.clock, rate);
                        }
                        if crate::apu::port_lead()
                            && (!crate::apu::lead_after_boot() || !peer.ipl_rom_enabled())
                        {
                            peer.finish_instruction(self.clock, rate);
                        }
                        if let Some(lead) = crate::apu::poll_lead() {
                            peer.lead_smp(lead, self.clock, rate);
                        }
                        peer.port_write(port, value);
                        if let Some(apu) = peer.apu.as_mut() {
                            apu.debug
                                .record_cpu_write(self.clock, usize::from(port), value);
                        }
                        BusResponse::None
                    }
                    BusRequest::AccessCycles { address } => {
                        apu_last_access = address;
                        self.handle_cpu_request(BusRequest::AccessCycles { address })
                    }
                    BusRequest::IdleEdge => {
                        let clock = self.clock;
                        let extra = match self.handle_cpu_request(BusRequest::IdleEdge) {
                            BusResponse::Clocks(extra) => extra,
                            _ => unreachable!(),
                        };
                        if extra != 0 {
                            if crate::apu::instr_sync() && self.hdma_apu_writes.is_empty() {
                                peer.defer(extra);
                            } else {
                                self.advance_peer_with_hdma_writes(&mut peer, extra, clock, rate);
                            }
                        }
                        BusResponse::Clocks(extra)
                    }
                    BusRequest::Advance { clocks } => {
                        // The APU is synchronized to the clock at the
                        // *start* of this access (ares `Thread`), with the
                        // access's clocks as credit. A DRAM refresh stall
                        // advances it again at the post-access clock.
                        let clock = self.clock;
                        let extra = match self.handle_cpu_request(BusRequest::Advance { clocks }) {
                            BusResponse::Clocks(extra) => extra,
                            _ => unreachable!(),
                        };
                        let port_access = {
                            let a = apu_last_access;
                            a & 0x40_FF00 == 0x2100 && (0x2140..=0x2143).contains(&(a & 0xFFFF))
                        };
                        if crate::apu::instr_sync()
                            && !port_access
                            && self.hdma_apu_writes.is_empty()
                        {
                            peer.defer(clocks);
                            if extra != 0 {
                                peer.defer(extra);
                            }
                        } else {
                            self.advance_peer_with_hdma_writes(&mut peer, clocks, clock, rate);
                            if extra != 0 {
                                self.advance_peer_with_hdma_writes(
                                    &mut peer,
                                    extra,
                                    clock + u64::from(clocks),
                                    rate,
                                );
                            }
                        }
                        BusResponse::Clocks(extra)
                    }
                    other => self.handle_cpu_request(other),
                };
                // Safety net: an HDMA trigger can land on the exact end clock
                // of the advance window. Flush anything still buffered at or
                // before the current S-CPU clock so the buffer stays empty
                // between requests.
                if !self.hdma_apu_writes.is_empty() {
                    let now = self.clock;
                    self.advance_peer_with_hdma_writes(&mut peer, 0, now, rate);
                    while let Some((_, port, value)) = self.hdma_apu_writes.pop_front() {
                        peer.port_write(port, value);
                    }
                }
                // Concurrent driver (`SNES_MUTUAL`): resume a parked
                // `$F4-$F7` sample as soon as the S-CPU has reached its
                // clock, at S-CPU *access* granularity rather than waiting
                // for the instruction boundary.
                if crate::apu::mutual_scheduler()
                    || crate::apu::per_access_mutual()
                    || crate::apu::access_flush()
                {
                    if let Some(target) = peer.waiting {
                        if self.clock >= target {
                            peer.flush_parked(self.clock, rate);
                        }
                    }
                }
                response
            }};
        }

        let mut input = if let Some(pause) = paused {
            // A previous step parked in the middle of this instruction. Resume
            // the transfer once; if it crosses another boundary, park again so
            // the caller can present that frame too.
            let cost = self.dma_edge_run_with_peer(&mut peer, rate);
            cycles = cycles.saturating_add(cost);
            dma_cpu_cycles = dma_cpu_cycles.saturating_add(cost);
            if self.dma_transfer.is_some() {
                park_dma_step!(pause.request);
            }
            replay_index = 0;
            pending_request = Some(pause.request);
            crate::cpu_coroutine::CpuInput::Start(
                instruction_start_cpu
                    .clone()
                    .expect("paused instruction start CPU"),
            )
        } else {
            instruction_cpu_start = self.cpu.cycles;
            instruction_start_cpu = Some(self.cpu.clone());
            request_log.clear();
            crate::cpu_coroutine::CpuInput::Start(std::mem::take(&mut self.cpu))
        };
        loop {
            match coroutine.resume(input) {
                corosensei::CoroutineResult::Yield(crate::cpu_coroutine::CpuOutput::Request(
                    request,
                )) => {
                    if replaying {
                        if replay_index < request_log.len() {
                            let (logged_request, logged_response) = request_log[replay_index];
                            assert_eq!(
                                request, logged_request,
                                "replayed S-CPU request diverged from the suspended instruction"
                            );
                            if let crate::cpu_coroutine::BusRequest::AccessCycles { address } =
                                request
                            {
                                apu_last_access = address;
                            }
                            replay_index += 1;
                            input = crate::cpu_coroutine::CpuInput::Response(logged_response);
                            continue;
                        }
                        if let Some(expected) = pending_request.take() {
                            assert_eq!(
                                request, expected,
                                "suspended S-CPU request changed across the DMA park"
                            );
                            // The DMA edge already ran before the park; answer
                            // this request without staging or running it a
                            // second time.
                            let response = answer_request!(request);
                            request_log.push((request, response));
                            paused_snapshot = None;
                            replaying = false;
                            input = crate::cpu_coroutine::CpuInput::Response(response);
                            continue;
                        }
                        replaying = false;
                    }
                    if let Some(wait) = dma_edge_wait(request, self.fast_rom) {
                        if self.dma_edge_stage(wait) {
                            let cost = self.dma_edge_run_with_peer(&mut peer, rate);
                            cycles = cycles.saturating_add(cost);
                            dma_cpu_cycles = dma_cpu_cycles.saturating_add(cost);
                            if self.dma_transfer.is_some() {
                                park_dma_step!(request);
                            }
                        }
                    }
                    let response = answer_request!(request);
                    request_log.push((request, response));
                    input = crate::cpu_coroutine::CpuInput::Response(response);
                }
                corosensei::CoroutineResult::Yield(crate::cpu_coroutine::CpuOutput::Done(
                    mut cpu,
                    instruction_cycles,
                )) => {
                    let remaining_cpu =
                        u64::from(instruction_cycles).saturating_sub(reported_cpu_in_instr);
                    cycles =
                        cycles.saturating_add(u32::try_from(remaining_cpu).unwrap_or(u32::MAX));
                    reported_cpu_in_instr = 0;
                    cpu.cycles = cpu.cycles.saturating_add(u64::from(dma_cpu_cycles));
                    dma_cpu_cycles = 0;
                    self.cpu = cpu;
                    instruction_cpu_start = self.cpu.cycles;
                    instruction_start_cpu = Some(self.cpu.clone());
                    request_log.clear();
                    replay_index = 0;
                    replaying = false;
                    pending_request = None;
                    paused_snapshot = None;
                    self.apply_interrupts();
                    // ares runs the S-CPU forward while an S-SMP `$F4-$F7`
                    // sample is parked beyond the CPU clock, and resumes the
                    // S-SMP only once the S-CPU has reached that clock (the
                    // `while(cpu.clock() < smp.clock()) co_switch(cpu)` loop is
                    // checked between whole instructions).
                    let flush = match peer.waiting {
                        None => false,
                        Some(target) => {
                            if crate::apu::port_sync() {
                                // ares resumes the blocked access only when the
                                // S-CPU thread actually reaches its clock.
                                self.clock >= target
                            } else {
                                !(crate::apu::mutual_scheduler()
                                    || crate::apu::per_access_mutual()
                                    || crate::apu::access_flush())
                                    || self.clock >= target
                            }
                        }
                    };
                    if flush {
                        peer.flush_parked(self.clock, rate);
                    }
                    if crate::apu::instr_sync() {
                        peer.flush_deferred(self.clock, rate);
                    }
                    if peer.waiting.is_none() {
                        if crate::apu::instr_lead() {
                            // ares synchronizes the whole S-SMP instruction at
                            // each S-CPU instruction boundary.
                            peer.finish_instruction(self.clock, rate);
                        }
                        break;
                    }
                    // Keep the debug PC on the instruction about to run: the
                    // forward loop executes extra instructions in this step.
                    self.live_pc = self.cpu.pc_address();
                    if wram_watch_enabled() {
                        WATCH_PC.store(self.live_pc, std::sync::atomic::Ordering::Relaxed);
                    }
                    input = crate::cpu_coroutine::CpuInput::Start(std::mem::take(&mut self.cpu));
                }
                corosensei::CoroutineResult::Return(()) => {
                    unreachable!("S-CPU coroutine never returns")
                }
            }
        }
        self.apu_actor_driven = false;
        if crate::cx4::instr_logging() {
            crate::cx4::DEBUG_INSTR.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        let drain_clock = self.clock;
        self.advance_peer_with_hdma_writes(&mut peer, 0, drain_clock, rate);
        while let Some((_, port, value)) = self.hdma_apu_writes.pop_front() {
            peer.port_write(port, value);
        }
        self.hdma_apu_peer = false;
        let apu = *peer.apu.take().expect("APU actor not idle");
        drop(peer);
        self.apu = apu;
        self.cpu_coroutine.0 = Some(coroutine);
        self.apu_actor.0 = Some(actor_coro);
        let extra = std::mem::take(&mut self.dma_extra_clocks);
        let cycles = cycles + extra;
        if self.dma.arm != 0 && self.dma_transfer.is_none() {
            cycles
        } else {
            self.run_dma(cycles)
        }
    }

    /// ares-style re-entrant S-CPU / S-SMP / S-DSP scheduler
    /// (`SNES_SYM_SCHED`).
    ///
    /// Each thread runs one suspension interval: the S-CPU to the next bus
    /// `step`/access end, the S-SMP to the next access end, the S-DSP one
    /// micro-step. The thread with the smallest fixed-point clock runs next,
    /// which reproduces ares' `Thread::synchronize` recursion without growing
    /// the Rust stack and lets the S-SMP and S-DSP pull the S-CPU at the same
    /// clocks ares uses.
    /// Drive the installed cycle-accurate peer to the current S-CPU clock,
    /// parking when an S-SMP port read needs the S-CPU moved forward (the next
    /// `Advance` resumes it).
    fn ca_drive(&mut self) {
        // Engine clocks are S-SMP cycles; convert the S-CPU master clock.
        let clock =
            u128::from(self.clock) * crate::apu::scheduler_cpu_scalar(self.region.master_clock());
        let Some(ca) = self.ca.0.as_mut() else {
            return;
        };
        ca.set_cpu_clock_fixed(clock);
        if ca.engine().dsp_thread_mode() {
            let _ = ca.engine_mut().run_threads_to(clock);
            return;
        }
        let mut guard = 0u32;
        loop {
            if ca.caught_up() || guard > 1_000_000 {
                break;
            }
            match ca.poll() {
                crate::sym_scheduler::StepOutcome::Parked(target) => {
                    let target = crate::sym_scheduler::SymEngine::smp_units_to_fixed(target);
                    if target > clock {
                        break;
                    }
                }
                crate::sym_scheduler::StepOutcome::Ran
                | crate::sym_scheduler::StepOutcome::Cycle => {}
                crate::sym_scheduler::StepOutcome::Halted => break,
            }
            guard += 1;
        }
    }

    /// Handle an S-CPU `$2140-$2143` access against the CA peer, if installed.
    fn ca_port_response(
        &mut self,
        request: crate::cpu_coroutine::BusRequest,
    ) -> Option<crate::cpu_coroutine::BusResponse> {
        use crate::cpu_coroutine::{BusRequest, BusResponse};
        let is_port = |address: u32| {
            address & 0x40_FF00 == 0x2100 && (0x2140..=0x2143).contains(&(address & 0xFFFF))
        };
        // ares `CPU::readAPU`/`writeAPU` synchronizes the S-SMP to the S-CPU
        // clock before the port is sampled or latched.
        let clock =
            u128::from(self.clock) * crate::apu::scheduler_cpu_scalar(self.region.master_clock());
        let ca = self.ca.0.as_mut()?;
        ca.set_cpu_clock_fixed(clock);
        ca.engine_mut().synchronize_cpu_clock();
        match request {
            BusRequest::Read { address, .. } if is_port(address) => {
                let port = ((address & 0xFFFF) - 0x2140) as u8;
                Some(BusResponse::Byte(ca.engine().cpu_port(port)))
            }
            BusRequest::Write { address, value } if is_port(address) => {
                let port = ((address & 0xFFFF) - 0x2140) as u8;
                ca.engine_mut().write_apu_latch(port, value);
                Some(BusResponse::None)
            }
            _ => None,
        }
    }

    /// Nested ares scheduler (`SNES_SYM_NESTED`): the S-CPU coroutine is
    /// resumable from inside the APU advance, so the DSP/SMP loop can
    /// `synchronize(cpu)` at every access (the extracted ares order).
    /// Cooperative three-thread step (`SNES_CO_SCHED`): the S-SMP and S-DSP are
    /// `co_apu` thread states sharing APU RAM and the DSP, and the S-CPU is the
    /// resumable `cpu_coroutine`. Threads run in minimum-clock order and a
    /// `Need::Synchronize` is satisfied by the driver (the Scheduler cannot own
    /// the S-CPU because it needs the whole `Snes` bus).
    fn step_co_sched(&mut self) -> u32 {
        use crate::co_scheduler::{Thread, ThreadState};
        use crate::cpu_coroutine::{BusRequest, BusResponse, CpuInput, CpuOutput};
        let mut co = self.co.0.take().expect("co sched installed");
        let mut coroutine = self.cpu_coroutine.take_or_new();
        if !self.nested_cpu.at_done && self.nested_cpu.pending.is_none() {
            let cpu = std::mem::take(&mut self.cpu);
            self.nested_cpu.pending = Some(CpuInput::Start(cpu));
        }
        self.apu_actor_driven = true;
        self.co_driving = true;
        let cpu_scalar = crate::apu::scheduler_cpu_scalar(self.region.master_clock());
        let mut cycles = 0u32;
        let mut done = false;
        let is_port = |address: u32| {
            address & 0x40_FF00 == 0x2100 && (0x2140..=0x2143).contains(&(address & 0xFFFF))
        };

        macro_rules! cpuclock {
            () => {
                u128::from(self.clock) * cpu_scalar
            };
        }

        // Publish the S-CPU clock to the scheduler and the S-SMP engine.
        macro_rules! publish_cpu_clock {
            () => {{
                let fixed = cpuclock!();
                co.cpu_clock.set(fixed);
                co.smp.borrow_mut().set_cpu_clock_fixed(fixed);
            }};
        }

        // ares' literal `Thread::synchronize` leapfrog for the APU: run the
        // S-SMP to `target`, keeping the S-DSP caught up to the S-SMP after
        // every step (`SMP::step -> synchronize(dsp)`), and letting a DSP tick
        // pull the S-SMP back up to the DSP clock (`DSP::tick ->
        // synchronize(smp)`).
        //
        // The S-CPU is the caller and is suspended inside its `$2140-$2143`
        // access, so an S-SMP `synchronize(cpu)` cannot advance it; a parked
        // `$F4-$F7` read therefore resumes from the current latch, exactly like
        // ares' `Scheduler::synchronizing()` path.
        // Publish an explicit S-CPU clock to the scheduler and the S-SMP engine.
        macro_rules! publish_cpu_clock_at {
            ($fixed:expr) => {{
                let fixed: u128 = $fixed;
                co.cpu_clock.set(fixed);
                co.smp.borrow_mut().set_cpu_clock_fixed(fixed);
            }};
        }

        // ares' literal `Thread::synchronize` leapfrog for the APU: run the
        // S-SMP to `target`, keeping the S-DSP caught up to the S-SMP after
        // every step (`SMP::step -> synchronize(dsp)`), and letting a DSP tick
        // pull the S-SMP back up to the DSP clock (`DSP::tick ->
        // synchronize(smp)`).
        //
        // The S-CPU is the caller and is suspended inside its `$2140-$2143`
        // access or line crossing, so an S-SMP `synchronize(cpu)` cannot
        // advance it; a parked `$F4-$F7` read therefore resumes from the
        // current latch, exactly like ares' `Scheduler::synchronizing()` path.
        macro_rules! advance_apu_to {
            ($target:expr, $publish:expr) => {{
                let target: u128 = $target;
                let publish: u128 = $publish;
                let mut guard = 0u64;
                loop {
                    let smp = co.smp.borrow().clock();
                    let dsp = co.dsp.borrow().clock();
                    if smp >= target && dsp <= smp {
                        break;
                    }
                    if dsp < smp {
                        // ares `DSP::tick`: 24 DSP clocks, then
                        // `synchronize(smp)`.
                        let _ = co.scheduler.step_report(Thread::Dsp);
                    } else {
                        // ares `SMP::step`: one instruction, then
                        // `synchronize(cpu, dsp)`.
                        publish_cpu_clock_at!(publish);
                        let _ = co.scheduler.step_report(Thread::Smp);
                    }
                    guard += 1;
                    if guard > 32_000_000 {
                        break;
                    }
                }
            }};
        }

        macro_rules! answer {
            ($request:expr) => {{
                let request = $request;
                // ares DMA edge: `$420B` arms the transfer (`arm = 1`), the next
                // bus access stages it (`arm = 2`), and the following access runs
                // it. The transfer's master clocks advance `self.clock` (and the
                // PPU/HDMA), so the APU must be caught up to the new clock.
                if let Some(wait) = dma_edge_wait(request, self.fast_rom) {
                    if self.dma_edge_stage(wait) {
                        let _ = self.dma_edge_run();
                        let target = cpuclock!();
                        advance_apu_to!(target, target);
                    }
                }
                match request {
                    BusRequest::Read { address, .. } if is_port(address) => {
                        let port = ((address & 0xFFFF) - 0x2140) as u8;
                        // ares `CPU::readAPU`: `synchronize(smp)` before the
                        // port is sampled.
                        advance_apu_to!(cpuclock!(), cpuclock!());
                        self.co_sync = None;
                        BusResponse::Byte(co.smp.borrow().engine().cpu_port(port))
                    }
                    BusRequest::Write { address, value } if is_port(address) => {
                        let port = ((address & 0xFFFF) - 0x2140) as u8;
                        if port == 0 {
                            if let Some(path) = std::env::var_os("CO_PORT_LOG") {
                                use std::io::Write;
                                let smp = co.smp.borrow().engine().smp_clock();
                                if let Ok(mut f) = std::fs::OpenOptions::new()
                                    .create(true)
                                    .append(true)
                                    .open(path)
                                {
                                    let _ = writeln!(
                                        f,
                                        "W {} {} {:02X} {:04X}",
                                        self.clock,
                                        smp,
                                        value,
                                        self.live_pc & 0xFFFF
                                    );
                                }
                            }
                        }
                        // ares `CPU::writeAPU`: `synchronize(smp)` before the
                        // latch is written.
                        advance_apu_to!(cpuclock!(), cpuclock!());
                        self.co_sync = None;
                        co.smp
                            .borrow_mut()
                            .engine_mut()
                            .write_apu_latch(port, value);
                        BusResponse::None
                    }
                    other => {
                        let response = self.handle_cpu_request(other);
                        // ares `CPU::scanline()` synchronized the S-SMP at
                        // every H=0 crossing; apply any pending sync now that
                        // the S-CPU is suspended at a bus boundary.
                        if let Some(target) = self.co_sync.take() {
                            advance_apu_to!(target, cpuclock!());
                        }
                        response
                    }
                }
            }};
        }

        macro_rules! cpu_yield {
            () => {{
                let payload = if self.nested_cpu.at_done {
                    self.nested_cpu.at_done = false;
                    done = false;
                    CpuInput::Start(std::mem::take(&mut self.cpu))
                } else {
                    self.nested_cpu.pending.take().expect("CPU input")
                };
                match coroutine.resume(payload) {
                    corosensei::CoroutineResult::Yield(CpuOutput::Request(request)) => {
                        self.nested_cpu.pending = Some(CpuInput::Response(answer!(request)));
                    }
                    corosensei::CoroutineResult::Yield(CpuOutput::Done(cpu, count)) => {
                        self.cpu = cpu;
                        cycles += count;
                        self.apply_interrupts();
                        done = true;
                        self.nested_cpu.at_done = true;
                    }
                    corosensei::CoroutineResult::Return(()) => unreachable!(),
                }
            }};
        }

        // The S-CPU is the scheduler's primary thread: it runs freely and only
        // the `$2140-$2143` accesses synchronize the APU. This is ares'
        // topology (the S-SMP is never pulled to the S-CPU clock anywhere
        // else).
        publish_cpu_clock!();
        let mut guard = 0u64;
        while !done {
            guard += 1;
            if guard > 50_000_000 {
                break;
            }
            cpu_yield!();
        }
        // Apply a scanline sync whose H=0 crossing landed on the instruction's
        // final bus event.
        if let Some(target) = self.co_sync.take() {
            advance_apu_to!(target, cpuclock!());
        }
        // Resume a DMA parked at a frame boundary (ares runs the transfer tail
        // at the end of `CPU::step`).
        if self.dma_transfer.is_some() {
            let _ = self.run_dma(0);
            let target = cpuclock!();
            advance_apu_to!(target, target);
        }
        let samples: Vec<_> = co.dsp.borrow_mut().drain_samples().collect();
        self.apu.push_samples(samples);
        self.apu_actor_driven = false;
        self.co_driving = false;
        self.co_sync = None;
        self.cpu_coroutine.0 = Some(coroutine);
        self.co.0 = Some(co);
        cycles
    }

    fn step_sym_sched_nested(&mut self) -> u32 {
        use crate::cpu_coroutine::{BusRequest, BusResponse, CpuInput, CpuOutput};
        use crate::sym_scheduler::StepOutcome;
        let mut coroutine = self.cpu_coroutine.take_or_new();
        self.apu_actor_driven = true;
        let mut ca = self.ca.0.take().expect("CA peer installed");
        let cpu_scalar = crate::apu::scheduler_cpu_scalar(self.region.master_clock());
        // A fresh coroutine (or one parked at `Done`) starts with the CPU state.
        if !self.nested_cpu.at_done && self.nested_cpu.pending.is_none() {
            let cpu = std::mem::take(&mut self.cpu);
            self.nested_cpu.pending = Some(CpuInput::Start(cpu));
        }
        let mut cycles = 0u32;
        let mut done = false;

        let is_port = |address: u32| {
            address & 0x40_FF00 == 0x2100 && (0x2140..=0x2143).contains(&(address & 0xFFFF))
        };

        macro_rules! answer {
            ($request:expr) => {{
                let request = $request;
                match request {
                    BusRequest::Read { address, .. } if is_port(address) => {
                        let port = ((address & 0xFFFF) - 0x2140) as u8;
                        let c = u128::from(self.clock) * cpu_scalar;
                        ca.set_cpu_clock_fixed(c);
                        ca.engine_mut().synchronize_cpu_clock();
                        BusResponse::Byte(ca.engine().cpu_port(port))
                    }
                    BusRequest::Write { address, value } if is_port(address) => {
                        let port = ((address & 0xFFFF) - 0x2140) as u8;
                        let c = u128::from(self.clock) * cpu_scalar;
                        ca.set_cpu_clock_fixed(c);
                        ca.engine_mut().synchronize_cpu_clock();
                        ca.engine_mut().write_apu_latch(port, value);
                        BusResponse::None
                    }
                    other => self.handle_cpu_request(other),
                }
            }};
        }

        macro_rules! cpu_step {
            () => {{
                let payload = if self.nested_cpu.at_done {
                    self.nested_cpu.at_done = false;
                    done = false;
                    CpuInput::Start(std::mem::take(&mut self.cpu))
                } else {
                    self.nested_cpu.pending.take().expect("CPU input")
                };
                match coroutine.resume(payload) {
                    corosensei::CoroutineResult::Yield(CpuOutput::Request(request)) => {
                        self.nested_cpu.pending = Some(CpuInput::Response(answer!(request)));
                        false
                    }
                    corosensei::CoroutineResult::Yield(CpuOutput::Done(cpu, count)) => {
                        self.cpu = cpu;
                        cycles += count;
                        self.apply_interrupts();
                        done = true;
                        self.nested_cpu.at_done = true;
                        true
                    }
                    corosensei::CoroutineResult::Return(()) => unreachable!(),
                }
            }};
        }

        let mut guard = 0u64;
        loop {
            guard += 1;
            if guard > 50_000_000 {
                break;
            }
            let clock = u128::from(self.clock) * cpu_scalar;
            ca.set_cpu_clock_fixed(clock);
            match ca.engine_mut().run_threads_to(clock) {
                StepOutcome::Parked(target) => {
                    let target = crate::sym_scheduler::SymEngine::smp_units_to_fixed(target);
                    let mut pull = 0u32;
                    while u128::from(self.clock) * cpu_scalar < target && pull < 4096 {
                        cpu_step!();
                        pull += 1;
                    }
                }
                StepOutcome::Halted => break,
                StepOutcome::Ran | StepOutcome::Cycle => {
                    if done && self.nested_cpu.at_done {
                        break;
                    }
                    cpu_step!();
                }
            }
        }
        self.apu_actor_driven = false;
        self.cpu_coroutine.0 = Some(coroutine);
        self.ca.0 = Some(ca);
        cycles
    }

    fn step_sym_sched(&mut self) -> u32 {
        use crate::cpu_coroutine::{BusRequest, CpuInput, CpuOutput};
        let cpu = std::mem::take(&mut self.cpu);
        let mut coroutine = self.cpu_coroutine.take_or_new();
        self.apu_actor_driven = true;
        let use_ca = self.ca.0.is_some();
        let cpu_scalar = crate::apu::scheduler_cpu_scalar(self.region.master_clock());
        let mut input = Some(CpuInput::Start(cpu));
        let mut cycles = 0u32;
        let mut done = false;
        let mut guard = 0u64;
        loop {
            let cpu_fixed = u128::from(self.clock) * cpu_scalar;
            let smp_fixed = self.apu.smp_fixed_clock();
            let dsp_fixed = self.apu.dsp_fixed_clock();
            let pick = if use_ca || (cpu_fixed <= smp_fixed && cpu_fixed <= dsp_fixed) {
                0
            } else if smp_fixed <= dsp_fixed {
                1
            } else {
                2
            };
            match pick {
                0 => loop {
                    match coroutine.resume(input.take().expect("CPU input")) {
                        corosensei::CoroutineResult::Yield(CpuOutput::Request(request)) => {
                            let stepped =
                                matches!(request, BusRequest::Advance { .. } | BusRequest::Idle);
                            let ca_response = if use_ca {
                                self.ca_port_response(request)
                            } else {
                                None
                            };
                            input = Some(CpuInput::Response(match ca_response {
                                Some(response) => response,
                                None => self.handle_cpu_request(request),
                            }));
                            if use_ca {
                                // ares `CPU::step` calls `scheduler.synchronize()`
                                // at every access, not only on `Advance`.
                                self.ca_drive();
                            }
                            if stepped {
                                break;
                            }
                        }
                        corosensei::CoroutineResult::Yield(CpuOutput::Done(cpu, count)) => {
                            self.cpu = cpu;
                            cycles += count;
                            self.apply_interrupts();
                            done = true;
                            break;
                        }
                        corosensei::CoroutineResult::Return(()) => {
                            unreachable!("S-CPU coroutine never returns")
                        }
                    }
                },
                1 => {
                    if !self.apu.smp_step_one() {
                        break;
                    }
                }
                _ => {
                    if crate::apu::dsp_sample_atomic() {
                        self.apu.dsp_step_sample();
                    } else {
                        self.apu.dsp_step_one();
                    }
                }
            }
            if done {
                break;
            }
            guard += 1;
            if guard > 50_000_000 {
                break;
            }
        }
        // The instruction's DMA tail is S-CPU time; the S-SMP/S-DSP catch up
        // to the final S-CPU clock afterwards. A transfer armed by `$420B`
        // waits for the second bus access, which happens in the next step.
        let extra = std::mem::take(&mut self.dma_extra_clocks);
        let cycles = cycles + extra;
        let cycles = if self.dma.arm != 0 && self.dma_transfer.is_none() {
            cycles
        } else {
            self.run_dma(cycles)
        };
        if !use_ca {
            let mut guard = 0u64;
            loop {
                let cpu_fixed = u128::from(self.clock) * cpu_scalar;
                let smp_fixed = self.apu.smp_fixed_clock();
                let dsp_fixed = self.apu.dsp_fixed_clock();
                if smp_fixed >= cpu_fixed && dsp_fixed >= cpu_fixed {
                    break;
                }
                if smp_fixed <= dsp_fixed {
                    if !self.apu.smp_step_one() {
                        break;
                    }
                } else if crate::apu::dsp_sample_atomic() {
                    self.apu.dsp_step_sample();
                } else {
                    self.apu.dsp_step_one();
                }
                guard += 1;
                if guard > 50_000_000 {
                    break;
                }
            }
        }
        self.apu_actor_driven = false;
        self.cpu_coroutine.0 = Some(coroutine);
        cycles
    }

    /// ares `status.dmaActive` transition at a bus-access edge.
    ///
    /// A `$420B` write latches `dmaPending`; the transfer starts two bus
    /// accesses later, when `dmaActive` has been armed by the intervening
    /// access. The second edge supplies `status.clockCount` for the trailing
    /// alignment, which is why the delay is preserved rather than folded into
    /// the instruction tail.
    fn dma_access_edge(&mut self, wait: u32) -> u32 {
        if self.dma.arm == 1 {
            self.dma.arm = 2;
            return 0;
        }
        if self.dma.arm != 2 {
            return 0;
        }
        self.dma.arm = 0;
        self.dma.trigger_cycles = wait.max(1);
        self.run_dma_to_completion()
    }

    /// Arm the pending transfer without starting it (`dma_edge_stage`), then
    /// report whether this edge must run it.
    fn dma_edge_stage(&mut self, wait: u32) -> bool {
        if self.dma.arm == 1 {
            self.dma.arm = 2;
            return false;
        }
        if self.dma.arm != 2 {
            return false;
        }
        self.dma.trigger_cycles = wait.max(1);
        true
    }

    fn dma_edge_run(&mut self) -> u32 {
        self.dma.arm = 0;
        self.run_dma_to_completion()
    }

    /// Run one DMA edge until it completes or parks at a frame boundary.
    fn dma_edge_run_once(&mut self) -> u32 {
        self.dma.arm = 0;
        self.run_dma(0)
    }

    /// Run one DMA edge, keeping the APU actor synchronized with its clocks.
    fn dma_edge_run_with_peer(&mut self, peer: &mut ApuPeer<'_>, rate: u64) -> u32 {
        let clock = self.clock;
        // Flush any HDMA writes buffered for the actor: the DMA edge swaps the
        // real APU into `self.apu`, so HDMA triggered inside the edge writes
        // directly to the bus APU and must not queue for the peer.
        if !self.hdma_apu_writes.is_empty() {
            self.advance_peer_with_hdma_writes(peer, 0, clock, rate);
            while let Some((_, port, value)) = self.hdma_apu_writes.pop_front() {
                peer.port_write(port, value);
            }
        }
        debug_assert!(
            self.hdma_apu_writes.is_empty(),
            "HDMA APU writes must be drained before a DMA edge"
        );
        let hdma_apu_peer = self.hdma_apu_peer;
        self.hdma_apu_peer = false;
        let cost = if peer.waiting.is_some() {
            // The S-SMP is parked at a port read, so `peer.apu` still holds the
            // real APU and the surrounding step owns the actor. Hand that APU
            // to the bus for the DMA slice and drive it directly, keeping
            // `apu_actor_driven` true so `advance_peripherals` does not tick
            // the actor a second time.
            let apu = peer.apu.take().expect("APU actor idle");
            self.apu = *apu;
            self.dma_apu_direct = true;
            self.dma_apu_parked = true;
            let pending = std::mem::take(&mut peer.parked_clocks);
            if pending != 0 {
                let start = clock.saturating_sub(u64::from(pending));
                self.dma_apu_parked = self.apu.advance_master_clock(pending, start, rate);
            }
            let cost = self.dma_edge_run_once();
            self.dma_apu_direct = false;
            peer.waiting = if self.dma_apu_parked {
                Some(self.apu.park_master_clock(rate))
            } else {
                None
            };
            self.dma_apu_parked = false;
            peer.parked_clocks = 0;
            peer.apu = Some(Box::new(std::mem::take(&mut self.apu)));
            cost
        } else {
            peer.flush_deferred(self.clock, rate);
            let apu = peer.apu.take().expect("APU actor idle");
            self.apu = *apu;
            self.apu_actor_driven = false;
            let cost = self.dma_edge_run_once();
            self.apu_actor_driven = true;
            peer.apu = Some(Box::new(std::mem::take(&mut self.apu)));
            cost
        };
        self.hdma_apu_peer = hdma_apu_peer;
        cost
    }

    /// Run a general-purpose DMA through to its last byte.
    ///
    /// Invariant: **a general-purpose DMA in progress admits no S-CPU bus
    /// activity until it completes.** On hardware the S-CPU is stalled for the
    /// whole transfer, so an instruction whose bus access starts the transfer
    /// must not complete its own writes while bytes are still pending.
    /// `run_dma` parks a transfer at a frame boundary so the frame can be
    /// presented; this helper resumes that tail before the caller's access is
    /// serviced, so the park is only ever a suspension point *between* S-CPU
    /// instructions, never inside one.
    ///
    /// HDMA does not use this path: it is a per-scanline transfer driven from
    /// the line loop and its semantics are unchanged.
    fn run_dma_to_completion(&mut self) -> u32 {
        let mut cycles = self.run_dma(0);
        // A transfer is at most 65,536 bytes (~1.5 NTSC frames), so it can
        // cross at most two boundaries; the guard only keeps a corrupted
        // transfer from spinning forever.
        let mut guard = 0;
        while self.dma_transfer.is_some() {
            cycles = cycles.saturating_add(self.run_dma(0));
            guard += 1;
            if guard > 3 {
                break;
            }
        }
        cycles
    }

    /// Service a pending HDMA transfer at an ares `CPU::dmaEdge` point
    /// inside a general-purpose DMA.
    ///
    /// `dma_transferring` mirrors `status.dmaTransferring` (false before the
    /// channel loop, true during it). `enabled_at_edge` is the set of channels
    /// whose `dmaEnable` is still set at this edge. Returns the HDMA raw cost
    /// and the total master clocks advanced (alignment, HDMA, refresh and any
    /// trailing rounding).
    fn inline_hdma_edge(
        &mut self,
        dma_transferring: bool,
        transfer: &mut DmaTransfer,
        enabled_at_edge: u8,
    ) -> Option<(u32, u32)> {
        if self.hdma_pending_cost == 0 {
            return None;
        }
        let setup = self.hdma_pending_line & HDMA_PENDING_SETUP != 0;
        let position = if setup {
            self.hdma_setup_position
        } else {
            HDMA_RUN_POSITION
        };
        let age = self.ppu_hcounter.wrapping_sub(position);
        let requested = if dma_transferring {
            age >= 16
        } else {
            age != 0
        };
        if !requested {
            return None;
        }
        let raw = std::mem::take(&mut self.hdma_pending_cost);
        self.hdma_pending_line = 0;
        // The participant mask captured before the transfers ran, not
        // `hdma_active_mask()` now: the line that just completed may have
        // finished its last block, and ares clears `dmaEnable` on the channels
        // `hdmaActive()` at `hdmaTransfer`/`hdmaSetup` time, before
        // `hdmaAdvance` marks them completed.
        let stored_mask = std::mem::take(&mut self.hdma_pending_mask);
        if self.dma.hdma_enable == 0 {
            // ares clears `hdmaPending` even when HDMA was disabled before
            // the edge; the active general DMA continues unchanged.
            return None;
        }
        let pause_mask = stored_mask & self.dma.hdma_enable;
        let align = 8 - (self.counter_cpu as u32 & 7);
        let mut advanced = align + raw;
        let extra = self.advance_peripherals(align + raw);
        advanced += extra;
        // HDMA takes ownership of every channel in `pause_mask`, including a
        // channel whose general transfer already finished and dropped out of
        // `enabled_at_edge`. Record that ownership so `commit_transfer` keeps
        // the live HDMA indirect pointer instead of the drained count.
        transfer.pause_channels(pause_mask);
        if enabled_at_edge & pause_mask != 0 && enabled_at_edge & !pause_mask == 0 {
            // ares `CPU::dmaEdge`: when HDMA paused the last enabled DMA
            // channel, round the stall to `status.clockCount` here.
            let denom = self.dma.trigger_cycles.max(1);
            let trailing = denom - (transfer.accum + raw) % denom;
            let extra = self.advance_peripherals(trailing);
            advanced += trailing + extra;
        }
        Some((raw, advanced))
    }

    /// Run the pending DMA/HDMA-transfer tail of an instruction.
    fn run_dma(&mut self, mut cycles: u32) -> u32 {
        let mut dma_clocks = 0u32;
        self.dma.debug_frame = self.ppu.debug_frame;
        if self.dma_transfer.is_none() {
            self.dma_transfer = self.dma.begin_transfer();
        }
        let frame_at_start = self.ppu.debug_frame;
        while let Some(mut transfer) = self.dma_transfer.take() {
            while transfer.busy() {
                // A DMA longer than a frame must not hide the frame boundary:
                // the PPU presents frames while the CPU is stalled, so park the
                // transfer and let the next step resume it.
                if self.ppu.debug_frame != frame_at_start {
                    self.dma_transfer = Some(transfer);
                    self.cpu.cycles += u64::from(dma_clocks);
                    self.apply_interrupts();
                    return cycles;
                }
                let pre = if transfer.whole_charged {
                    0
                } else {
                    8 - (self.counter_cpu as u32 & 7)
                };
                // ares `Channel::readA/readB` advance the scheduler in two
                // four-clock halves around the bus read. Model the first half
                // before the read so a `$F4-$F7` poll sees the same clock.
                let split_read = crate::apu::dma_split() && pre == 0 && transfer.next_is_read();
                if split_read {
                    let extra = self.advance_peripherals(4);
                    cycles += 4 + extra;
                    dma_clocks += 4 + extra;
                }
                let was_whole = !transfer.whole_charged;
                let was_setup = transfer.whole_charged && transfer.in_setup();
                let channel_before = transfer.current_channel();
                let clocks = {
                    let vblank = self.ppu.in_vblank();
                    let hblank = self.ppu.in_hblank();
                    let mut bus = SnesBus {
                        wram: &mut self.wram,
                        cart: &mut self.cart,
                        bsx: &mut self.bsx,
                        st018: &mut self.st018,
                        gsu: &mut self.gsu,
                        dsp1: &mut self.dsp1,
                        cx4: &mut self.cx4,
                        sdd1: &mut self.sdd1,
                        sa1: &mut self.sa1,
                        spc7110: &mut self.spc7110,
                        obc1: &mut self.obc1,
                        msu1: &mut self.msu1,
                        sharp_rtc: &mut self.sharp_rtc,
                        sufami_turbo: &mut self.sufami_turbo,
                        snes_mar: &mut self.snes_mar,
                        clock: self.clock,
                        snes_refresh: self.refresh_active,
                        apu: &mut self.apu,
                        ppu: &mut self.ppu,
                        ppu_hcounter: &self.ppu_hcounter,
                        ppu_hcounter_line: &self.ppu_hcounter_line,
                        dma: &mut self.dma,
                        io: &mut self.io,
                        nmi_enable: &mut self.nmi_enable,
                        nmi_flag: &mut self.nmi_flag,
                        nmi_line: &mut self.nmi_line,
                        nmi_hold: &mut self.nmi_hold,
                        nmi_lock: &mut self.nmi_lock,
                        fast_rom: &mut self.fast_rom,
                        wram_port: &mut self.wram_port,
                        vblank,
                        hblank,
                    };
                    transfer.step(&mut bus) + pre
                };
                let advance_clocks = if split_read {
                    clocks.saturating_sub(4)
                } else {
                    clocks
                };
                let extra = self.advance_peripherals(advance_clocks);
                cycles += advance_clocks + extra;
                // DMA time is master time: keep the CPU's cumulative clock
                // equal to the system clock, otherwise any timing analysis
                // based on `cpu.cycles` is short by the DMA/stall time.
                dma_clocks += advance_clocks + extra;
                transfer.accum += clocks;
                // ares calls `dmaEdge()` after each DMA step; service any HDMA
                // request inline so the general DMA's clock accounting matches
                // ares instead of deferring the cost to the next CPU access.
                let enabled_at_edge = if !was_whole && !was_setup && transfer.in_setup() {
                    // A byte step that finished the channel: ares keeps that
                    // channel's `dmaEnable` set until the loop condition runs
                    // after `edge()`, so it is still enabled here.
                    transfer.remaining_mask() | (1 << channel_before)
                } else {
                    transfer.remaining_mask()
                };
                if let Some((raw, advanced)) =
                    self.inline_hdma_edge(!was_whole, &mut transfer, enabled_at_edge)
                {
                    cycles += advanced;
                    dma_clocks += advanced;
                    transfer.accum += raw;
                }
            }
            // Every channel has drained: ares ran the transfer on the channel
            // register file, so `A1T`/`DAS` now hold the end of the transfer.
            self.dma.commit_transfer(&transfer);
            // ares `CPU::dmaEdge`: align the trailing stall to the
            // `status.clockCount` of the bus access that starts the DMA.
            let denom = self.dma.trigger_cycles.max(1);
            let post = denom - transfer.accum % denom;
            let extra = self.advance_peripherals(post);
            cycles += post + extra;
            dma_clocks += post + extra;
        }
        self.cpu.cycles += u64::from(dma_clocks);
        self.apply_interrupts();
        cycles
    }

    fn update_irq_line(&mut self, line: u16, hcounter: u32, clock: u64) {
        let before = self.irq_line;
        self.irq_line = self.io.poll_irq(line, hcounter);
        if !before && self.irq_line {
            self.irq_assert_clock = clock;
        }
    }

    /// Feed the latched IRQ/NMI edges to the CPU at an instruction boundary.
    fn apply_interrupts(&mut self) {
        if let Some(path) = std::env::var_os("NMI_BOUNDARY") {
            let from: u64 = std::env::var("NMI_BOUNDARY_FROM")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(0);
            let to: u64 = std::env::var("NMI_BOUNDARY_TO")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(u64::MAX);
            if self.clock >= from && self.clock <= to {
                use std::io::Write;
                if let Ok(mut f) = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(path)
                {
                    let _ = writeln!(
                        f,
                        "B {} pc={:06X} line={} lock={} lineclk={} ready={} flag={} en={}",
                        self.clock,
                        self.live_pc,
                        u8::from(self.nmi_line),
                        u8::from(self.nmi_lock),
                        self.nmi_line_clock,
                        u8::from(self.nmi_line),
                        u8::from(self.nmi_flag),
                        u8::from(self.nmi_enable)
                    );
                }
            }
        }
        // The main IRQ request is sampled on the CPU's `lastCycle` (ares
        // `irqTest()`), not at instruction boundaries: a line that became
        // visible during an instruction without a matching lastCycle must
        // wait for a later one. Coprocessor IRQ levels are sampled there too
        // (`CpuBus::irq_level`), so nothing is pushed into `cpu.irq_line`
        // here.
    }

    /// Perform one bus request yielded by the resumable S-CPU.
    fn handle_cpu_request(
        &mut self,
        request: crate::cpu_coroutine::BusRequest,
    ) -> crate::cpu_coroutine::BusResponse {
        use crate::cpu::CpuBus;
        use crate::cpu_coroutine::{BusRequest, BusResponse};
        match request {
            BusRequest::Read { address, mdr } => {
                BusResponse::Byte(CpuBus::read(self, address, mdr))
            }
            BusRequest::Write { address, value } => {
                CpuBus::write(self, address, value);
                BusResponse::None
            }
            BusRequest::AccessCycles { address } => {
                BusResponse::Clocks(self.access_cycles_inner(address))
            }
            BusRequest::IdleEdge => BusResponse::Clocks(CpuBus::idle_edge(self)),
            BusRequest::IdleCycles => BusResponse::Clocks(CpuBus::idle_cycles(self)),
            BusRequest::Idle => {
                CpuBus::idle(self);
                BusResponse::None
            }
            BusRequest::Advance { clocks } => BusResponse::Clocks(CpuBus::advance(self, clocks)),
            BusRequest::TakeNmiTransition => {
                BusResponse::Byte(u8::from(CpuBus::take_nmi_transition(self)))
            }
            BusRequest::TakeIrqTransition => {
                BusResponse::Byte(u8::from(CpuBus::take_irq_transition(self)))
            }
            BusRequest::IrqLevel => BusResponse::Byte(u8::from(CpuBus::irq_level(self))),
        }
    }

    /// Advance the S-SMP actor by `clocks` master clocks starting at `clock`,
    /// applying buffered HDMA `$2140-$2143` writes at their trigger clocks.
    ///
    /// With no buffered writes this is exactly `peer.advance(clocks, clock,
    /// rate)`. ares `CPU::writeAPU` synchronizes the S-SMP then latches the
    /// port (`ares/sfc/cpu/io.cpp:158`, `ares/sfc/smp/io.cpp:20`); HDMA runs
    /// the same path from `CPU::hdmaRun`/`Channel::hdmaTransfer`
    /// (`ares/sfc/cpu/dma.cpp:30-41,199-221`).
    fn advance_peer_with_hdma_writes(
        &mut self,
        peer: &mut ApuPeer<'_>,
        clocks: u32,
        clock: u64,
        rate: u64,
    ) {
        let end = clock.saturating_add(u64::from(clocks));
        let mut cursor = clock;
        while let Some(&(write_clock, port, value)) = self.hdma_apu_writes.front() {
            if write_clock >= end {
                break;
            }
            let target = write_clock.max(cursor);
            let delta = u32::try_from(target.saturating_sub(cursor)).unwrap_or(u32::MAX);
            peer.advance(delta, cursor, rate);
            self.hdma_apu_writes.pop_front();
            peer.port_write(port, value);
            cursor = target;
        }
        let remaining = end.saturating_sub(cursor);
        let delta = u32::try_from(remaining).unwrap_or(u32::MAX);
        peer.advance(delta, cursor, rate);
    }

    /// Poll the Super Scope at one 2-clock beam position using the active
    /// display height in effect at that tick, latching the PPU counters
    /// immediately on a crossing.
    fn poll_super_scope_at(&mut self, line: u16, hcounter: u32) {
        let vdisp = self.ppu.vdisp();
        self.io.set_vdisp(vdisp);
        // Poll on every line, including vblank and disabled overscan lines,
        // so `poll_beam` always advances `previous`. Skipping the poll
        // offscreen would leave stale beam history, and enabling overscan
        // after the beam passed a target would latch that already-passed
        // crossing. Only the active display raster can strobe the light
        // sensor, and the scope's `is_offscreen(vdisp)` test rejects targets
        // beyond the display cutoff.
        let crossing = self.io.poll_super_scope(line, hcounter);
        if line < vdisp {
            if let Some((crossing_line, crossing_hcounter)) = crossing {
                self.ppu.latch_counters_at(crossing_hcounter, crossing_line);
            }
        }
    }

    /// Advance the APU, PPU, HDMA and IRQ comparators by `clocks` master
    /// clocks. NMI/IRQ edges are latched for the next instruction boundary.
    ///
    /// Returns the extra master clocks the CPU must account for. ares
    /// `CPU::step` advances the CPU's own counters for the whole step first,
    /// and only then tests `hcounter() >= dramRefreshPosition`; the 40-clock
    /// refresh therefore lands inside the step/access that crossed the
    /// position (before its data is sampled when the crossing is in the
    /// pre-read slice).
    fn advance_peripherals(&mut self, clocks: u32) -> u32 {
        self.advance_peripherals_inner(clocks);
        let mut refresh = 0u32;
        if !self.refresh_active && !self.refresh_done && self.ppu_hcounter >= self.refresh_position
        {
            self.refresh_done = true;
            self.refresh_active = true;
            // ares runs the refresh as five `step(6); step(2)` pairs, each of
            // which ends with `synchronize(smp, ppu)`. Advance in the same
            // slices so the S-SMP stops at the same suspension points ares
            // visits during the stall.
            for _ in 0..5 {
                self.advance_peripherals_inner(6);
                self.advance_peripherals_inner(2);
            }
            self.refresh_active = false;
            refresh = DRAM_REFRESH_CLOCKS;
        }
        // The SPC7110's pending units stall the S-CPU for their latency
        // (20 clocks for a DCU transfer, 30/40 for multiply/divide).
        let spc7110 = if let Some(chip) = self.spc7110.as_mut() {
            chip.run(clocks)
        } else {
            0
        };
        refresh + spc7110
    }

    fn advance_peripherals_inner(&mut self, clocks: u32) {
        if crate::cx4::debug_clock_needed() {
            // The access this slice belongs to completes at `clock + clocks`;
            // record that before any coprocessor instruction runs so the CX4
            // logs and the bus traces agree on the event time.
            crate::cx4::DEBUG_CLOCK.store(
                self.clock + u64::from(clocks),
                std::sync::atomic::Ordering::Relaxed,
            );
            crate::cx4::DEBUG_PC.store(
                u64::from(self.live_pc),
                std::sync::atomic::Ordering::Relaxed,
            );
        }
        // The S-SMP is driven by the APU actor while `Snes::step` runs the
        // S-CPU coroutine. The DMA loop and direct bus users advance it here
        // with the same rational credit, one S-SMP clock at a time.
        if !self.apu_actor_driven || self.dma_apu_direct {
            let parked =
                self.apu
                    .advance_master_clock(clocks, self.clock, self.region.master_clock());
            if self.dma_apu_direct {
                self.dma_apu_parked = parked;
            }
        }
        // The SuperFX oscillator runs at the S-CPU master clock on the boards
        // this core supports; run whole instructions against a clock credit.
        if let Some(gsu) = self.gsu.as_mut() {
            let rom = self.cart.rom();
            self.gsu_credit += i64::from(clocks);
            while self.gsu_credit > 0 {
                let cost = gsu.run_one(rom);
                self.gsu_credit -= i64::from(cost.max(1));
            }
        }
        // The DSP-1 free-runs at 7.6 MHz; tick it with a rational credit.
        if let Some(dsp) = self.dsp1.as_mut() {
            let den = self.region.master_clock() as i64;
            self.dsp_credit += i64::from(clocks) * 7_600_000;
            while self.dsp_credit >= den {
                dsp.exec();
                self.dsp_credit -= den;
            }
        }
        // The CX4 (HG51B) runs at 20 MHz; tick it with a rational credit.
        //
        // ares `Thread::synchronize` runs the coprocessor until its clock
        // reaches the CPU's, carrying the overshoot into the next sync. Running
        // only while a whole instruction is covered (`credit >= den`) would
        // leave it up to one instruction behind at every sync point, which
        // accumulates and eventually changes the outcome of the handshake where
        // the game starts a job before writing its parameters.
        // ares' scheduler: each thread keeps a clock in a shared scaled base
        // (`_scalar = Second / frequency`, `_clock += _scalar * cycles`), and a
        // thread is only stepped while it is behind: `while(thread.clock <
        // cpu.clock) thread.main()`. There is no separate "credit"; whatever a
        // job leaves outstanding simply stays in the difference between the two
        // clocks, which is why the lead/lag varies from job to job (+375..+966
        // CX4 cycles at `$7F48`, +90..+152 at `$7F4F` in ares).
        // The SA-1 runs at half the master clock: one SA-1 cycle is two master
        // clocks. Its DMA cost is charged through `dma_clocks` on the next run.
        if let Some(sa1) = self.sa1.as_mut() {
            sa1.snes_mar = self.snes_mar;
            sa1.snes_refresh = self.refresh_active;
            sa1.master_clock = self.clock;
            self.sa1_credit += i64::from(clocks);
            while self.sa1_credit > 0 {
                let (rom, sram) = self.cart.rom_and_sram_mut();
                let cost = sa1.run_once(rom, sram);
                self.sa1_credit -= i64::from(cost.max(2));
            }
        }
        // The Competition Cart's MCU timer thread runs at 1 Hz.
        if self.cart.competition().is_some() {
            let master_clock = self.region.master_clock();
            if let Some(competition) = self.cart.competition_mut() {
                competition.advance(clocks, master_clock);
            }
        }
        // The Sharp S-RTC ticks once per emulated second.
        if self.sharp_rtc.is_some() {
            let den = self.region.master_clock() as i64;
            self.rtc_credit += i64::from(clocks);
            if let Some(rtc) = self.sharp_rtc.as_mut() {
                while self.rtc_credit >= den {
                    rtc.tick();
                    self.rtc_credit -= den;
                }
            }
        }
        // MSU1 audio runs at 44.1 kHz on a rational master-clock credit.
        if self.msu1.is_some() {
            let muted = self.apu.dsp().muted();
            let den = self.region.master_clock() as i64;
            self.msu1_credit += i64::from(clocks) * MSU1_SAMPLE_RATE;
            if let Some(msu1) = self.msu1.as_mut() {
                while self.msu1_credit >= den {
                    msu1.tick(muted);
                    self.msu1_credit -= den;
                }
            }
        }
        let hc_before = self.ppu_hcounter;
        let counter_line_before = self.ppu_hcounter_line;
        let counter_before = self.counter_cpu;
        let line_len = u32::from(self.ppu.line_dots()) * 4;
        self.clock += u64::from(clocks);
        // ares `counter.cpu` advances 2 clocks per `CPU::step` tick. Keep it
        // separate from `self.clock` so `dmaCounter()`/refresh positions use the
        // tick phase rather than the accumulated access clock.
        let mut ticks = clocks;
        while ticks >= 2 {
            self.counter_cpu += 2;
            ticks -= 2;
        }
        if ticks != 0 {
            self.counter_cpu += u64::from(ticks);
        }
        // PPU hcounter at 2-clock resolution: independent of the 4-clock dot
        // tick so a line event can fire in the bus access that actually
        // crosses hcounter 0 (ares `PPUcounter::tickScanline`).
        self.ppu_hcounter += clocks;
        let mut wrapped = false;
        let mut event_clock = 0u64;
        if self.ppu_hcounter >= line_len {
            self.ppu_hcounter -= line_len;
            wrapped = true;
            event_clock = (self.clock - u64::from(clocks)) + u64::from(line_len - hc_before);
            self.ppu_hcounter_line =
                if u32::from(counter_line_before) + 1 >= u32::from(self.ppu.frame_lines()) {
                    0
                } else {
                    counter_line_before + 1
                };
        }
        // One PPU dot is four master clocks in both regions; the PAL frame is
        // longer because it has 312 lines (and one 342-dot line), not because
        // the line clock differs.
        // ares' PROFILE_PERFORMANCE build synchronizes coprocessors in
        // `CPU::scanline()` only (once per scanline, at Hcounter 0), so the CX4
        // advances in scanline chunks and can sit up to a line behind the CPU.
        let mut cx4_scanline = false;
        // Per-2-clock PPU thread: two ticks per dot. `phase` is the clocks
        // already advanced into the current dot; only this access's clocks are
        // consumed, and the odd DMA-post remainder is carried into the phase.
        let mut phase = self.ppu_credit.rem_euclid(4) as u32;
        let mut rem = i64::from(clocks);
        while rem >= 2 {
            rem -= 2;
            let processed = clocks - u32::try_from(rem).unwrap_or(0);
            let tick_clock = self.clock - u64::try_from(rem).unwrap_or(0);
            // ares `nmiPoll` polls every four clocks at hcounter & 2; the
            // vblank edge sets `nmiHold` at hcounter 2 and lowers it at the
            // next poll hcounter 6, six clocks into the scanline.
            if self.nmi_hold > 0 && tick_clock.saturating_sub(self.nmi_line_clock) >= 6 {
                self.nmi_hold = 0;
                if self.nmi_enable {
                    self.nmi_line = true;
                    self.nmi_count += 1;
                }
            }
            let (hc_now, line_now) = if wrapped && processed >= line_len - hc_before {
                (hc_before + processed - line_len, self.ppu_hcounter_line)
            } else {
                (hc_before + processed, counter_line_before)
            };
            // ares `CPU::step`: after the 2-clock tick, `irqPoll()` runs
            // whenever `hcounter() & 2` (every fourth master clock).
            if hc_now & 2 != 0 {
                // ares `CPU::nmiPoll`: the vblank comparison uses
                // `vcounter(2) >= vdisp`. At every `hcounter & 2` poll tick
                // hcounter is at least 2, so `vcounter(2)` is the current
                // line. The visible `$4210` latch (`nmiLine`) and its
                // four-clock hold begin here, two clocks into the line.
                let vblank_now = line_now >= self.ppu.vdisp();
                if vblank_now {
                    if self.nmi_hold > 0 && !self.nmi_flag && tick_clock >= self.nmi_line_clock + 2
                    {
                        self.nmi_flag = true;
                    }
                } else if self.nmi_flag && self.nmi_hold == 0 {
                    self.nmi_flag = false;
                }
                let delayed_line = if line_now == 0 && hc_now == 6 {
                    // ares `irqPoll`: on the first scanline of a field V is
                    // cleared at hclock 2 instead of advancing at hclock 6, so
                    // the V-counter read by the IRQ unit is 0 at hclock 6 (one
                    // poll earlier than the hcounter-10 delay would give).
                    0
                } else if hc_now >= 10 {
                    line_now
                } else if line_now == 0 {
                    261
                } else {
                    line_now - 1
                };
                self.update_irq_line(delayed_line, hc_now, tick_clock);
            }
            let counter_now = counter_before + u64::from(processed);
            if counter_now & 127 == 0 {
                // ares `CPU::step`: `joypadEdge()` runs on every counter.cpu
                // multiple of 128, after the 2-clock tick, and starts a new
                // sequence only at vcounter == vdisp, counter.cpu multiple of
                // 256, and hcounter 130..384.
                if line_now == self.ppu.vdisp()
                    && counter_now & 255 == 0
                    && (130..=384).contains(&hc_now)
                {
                    self.auto_poll_started = true;
                    self.io.begin_auto_poll();
                } else {
                    self.io.auto_poll_edge();
                }
            }
            phase += 2;
            if phase < 4 {
                // No PPU dot advanced on this 2-clock tick; poll the scope at
                // the beam position with the display height already in effect.
                self.poll_super_scope_at(line_now, hc_now);
                continue;
            }
            phase -= 4;
            let pre_dot = self.ppu.dot();
            self.ppu.tick();
            // ares `nmiPoll`: latch `$4210` and arm the four-clock hold on the
            // vblank rise. `self.clock - rem` is this dot's master clock, so
            // the hold is measured from the real rise rather than from the end
            // of the bus access that happened to contain it.
            if self.ppu.take_nmi() {
                if let Some(path) = std::env::var_os("NMI_POLL") {
                    use std::io::Write;
                    if let Ok(mut f) = std::fs::OpenOptions::new()
                        .create(true)
                        .append(true)
                        .open(path)
                    {
                        let _ = writeln!(
                            f,
                            "{} pc={:06X} line={} dot={}",
                            self.clock - u64::try_from(rem).unwrap_or(0),
                            self.live_pc,
                            self.ppu.line(),
                            self.ppu.dot()
                        );
                    }
                }
                // Record the vblank edge; the visible `$4210` latch is set at
                // the next ares `nmiPoll` tick (hcounter 2, two clocks later).
                self.nmi_line_clock = self.clock - u64::try_from(rem).unwrap_or(0);
                self.nmi_hold = 6;
            }
            // ares `CPU::step`: HDMA triggers at hcounter 1104 (dot 276) of
            // every visible line, so its register writes land before the next
            // line is rendered but after the current line's CPU work. Use the
            // current `vdisp` rather than the latched vblank flag: a mid-frame
            // SETINI overscan switch moves vdisp from 225 to 240 and makes
            // lines 225-239 visible for HDMA again (Blues Brothers frame 21).
            if pre_dot == 275 && self.ppu.line() < self.ppu.vdisp() && !self.hdma_run_done {
                self.hdma_run_done = true;
                let pending_line = self.ppu.line();
                let mut bus = HdmaBus {
                    wram: &mut self.wram,
                    cart: &mut self.cart,
                    apu: &mut self.apu,
                    clock: tick_clock,
                    apu_peer_writes: if self.hdma_apu_peer {
                        Some(&mut self.hdma_apu_writes)
                    } else {
                        None
                    },
                    ppu: &mut self.ppu,
                    sa1: &mut self.sa1,
                    sdd1: &mut self.sdd1,
                    spc7110: &mut self.spc7110,
                    obc1: &mut self.obc1,
                    msu1: &mut self.msu1,
                    sharp_rtc: &mut self.sharp_rtc,
                    sufami_turbo: &mut self.sufami_turbo,
                    snes_mar: self.snes_mar,
                    snes_refresh: self.refresh_active,
                    wram_port: &mut self.wram_port,
                };
                let mask = self.dma.hdma_active_mask();
                let cost = self.dma.hdma_line(&mut bus);
                self.queue_hdma_pending(cost, pending_line, mask);
            }
            if let Some(line) = self.ppu.take_line_event() {
                cx4_scanline = true;
                self.refresh_done = false;
                self.hdma_run_done = false;
                if line == 0 {
                    self.auto_poll_started = false;
                }
                // ares `CPU::scanline()`: `Thread::synchronize(smp, ppu)` at
                // every H=0, independent of `$2140-$2143` accesses. The
                // cooperative driver consumes this target at its next
                // suspension.
                if self.co_driving {
                    let start = self.clock - u64::try_from(rem).unwrap_or(0);
                    let target = u128::from(start)
                        * crate::apu::scheduler_cpu_scalar(self.region.master_clock());
                    self.co_sync = Some(self.co_sync.map_or(target, |old| old.min(target)));
                }
            }
            // ares `PPU::main` runs `step(renderingCycle)` before rendering a
            // line, and `renderingCycle` is 512 master clocks - 128 dots - so a
            // register write in the first 128 dots of scanline L belongs to
            // line L. Sampling at dot 21 (the end of hblank) was too early:
            // the mid-frame-sampling fixture showed ares applying a V-IRQ
            // `$2100` write one scanline before we did.
            if pre_dot == PPU_RENDER_DOT
                && self.ppu.line() >= 1
                && self.ppu.line() <= self.ppu.visible_last()
            {
                self.ppu.render_current_line();
            }
            // Poll after this tick's PPU/HDMA work so a register write such as
            // `$2133` is already reflected in `ppu.vdisp()` at the crossing.
            self.poll_super_scope_at(line_now, hc_now);
        }
        self.ppu_credit = ((phase + rem as u32) & 3) as i64;
        if !self.refresh_active {
            let hc_after = self.ppu_hcounter;
            if wrapped {
                let next_zero = self.ppu_hcounter_line == 0;
                self.refresh_done = false;
                // ares `CPU::scanline()` runs on every hcounter-0 wrap and
                // arms `dramRefreshPosition = 530 + 8 - dmaCounter()` there.
                // The wrap can be partway through this slice, so use the
                // counter phase at the event, not the end-of-slice phase.
                let counter_at_event = counter_before + u64::from(line_len - hc_before);
                self.refresh_position = 538 - (counter_at_event as u32 & 7);
                self.hdma_run_done = false;
                if next_zero {
                    self.auto_poll_started = false;
                    self.hdma_setup_position = 12 + (event_clock as u32 & 7);
                    self.hdma_phase = if self.smw_calibrated {
                        hdma_calibration::phase_for(self.ppu.debug_frame).unwrap_or(0)
                    } else {
                        hdma_phase_for(self.ppu.debug_frame).unwrap_or(event_clock as u32 & 6)
                    };
                    self.hdma_setup_done = false;
                }
                if !self.hdma_setup_done && next_zero && hc_after >= self.hdma_setup_position {
                    self.hdma_setup_done = true;
                    self.dma.hdma_reset();
                    let mut bus = HdmaBus {
                        wram: &mut self.wram,
                        cart: &mut self.cart,
                        apu: &mut self.apu,
                        clock: event_clock,
                        apu_peer_writes: if self.hdma_apu_peer {
                            Some(&mut self.hdma_apu_writes)
                        } else {
                            None
                        },
                        ppu: &mut self.ppu,
                        sa1: &mut self.sa1,
                        sdd1: &mut self.sdd1,
                        spc7110: &mut self.spc7110,
                        obc1: &mut self.obc1,
                        msu1: &mut self.msu1,
                        sharp_rtc: &mut self.sharp_rtc,
                        sufami_turbo: &mut self.sufami_turbo,
                        snes_mar: self.snes_mar,
                        snes_refresh: self.refresh_active,
                        wram_port: &mut self.wram_port,
                    };
                    let mask = self.dma.hdma_enable;
                    let cost = self.dma.hdma_setup(&mut bus);
                    self.queue_hdma_pending(cost, HDMA_PENDING_SETUP, mask);
                }
            } else {
                let hc_start = hc_before;
                if !self.hdma_setup_done
                    && self.ppu_hcounter_line == 0
                    && hc_start < self.hdma_setup_position
                    && hc_after >= self.hdma_setup_position
                {
                    self.hdma_setup_done = true;
                    self.dma.hdma_reset();
                    let mut bus = HdmaBus {
                        wram: &mut self.wram,
                        cart: &mut self.cart,
                        apu: &mut self.apu,
                        clock: (self.clock - u64::from(clocks))
                            + u64::from(self.hdma_setup_position - hc_before),
                        apu_peer_writes: if self.hdma_apu_peer {
                            Some(&mut self.hdma_apu_writes)
                        } else {
                            None
                        },
                        ppu: &mut self.ppu,
                        sa1: &mut self.sa1,
                        sdd1: &mut self.sdd1,
                        spc7110: &mut self.spc7110,
                        obc1: &mut self.obc1,
                        msu1: &mut self.msu1,
                        sharp_rtc: &mut self.sharp_rtc,
                        sufami_turbo: &mut self.sufami_turbo,
                        snes_mar: self.snes_mar,
                        snes_refresh: self.refresh_active,
                        wram_port: &mut self.wram_port,
                    };
                    let mask = self.dma.hdma_enable;
                    let cost = self.dma.hdma_setup(&mut bus);
                    self.queue_hdma_pending(cost, HDMA_PENDING_SETUP, mask);
                }
            }
        }
        if let Some(cx4) = self.cx4.as_mut().filter(|_| cx4_scanline) {
            const SECOND: u128 = (u64::MAX >> 1) as u128;
            let cpu_scalar = SECOND / u128::from(self.region.master_clock());
            let cx4_scalar = SECOND / 20_000_000u128;
            let rom = self.cart.rom();
            let sram = self.cart.sram();
            let target = (u128::from(self.clock) + u128::from(clocks)) * cpu_scalar;
            while self.cx4_clock < target {
                let cost = u128::from(cx4.run_one(rom, sram).max(1));
                self.cx4_clock += cost * cx4_scalar;
            }
            if crate::cx4::debug_clock_needed() {
                // Lead of the CPU over the coprocessor, in CX4 cycles (the
                // quantity the ares `cc`/`pc` probe reports).
                let diff = target as i128 - self.cx4_clock as i128;
                let lead = diff / cx4_scalar as i128;
                crate::cx4::DEBUG_CPU_LEAD.store(lead as i64, std::sync::atomic::Ordering::Relaxed);
            }
        }
        self.io.step_math(clocks);
        // ares runs the Super Scope thread at the S-CPU rate: the beam
        // crossing is polled inside the 2-clock loop above with the display
        // height in effect at that tick (HDMA can change it mid-line via
        // `$2133`). Cover only the final position that a whole 2-clock loop
        // iteration did not reach (`clocks < 2` or an odd remainder).
        if clocks < 2 || rem != 0 {
            self.poll_super_scope_at(self.ppu_hcounter_line, self.ppu_hcounter);
        }
        // ares `nmiPoll` also clears the visible `$4210` latch at the first
        // poll after vblank ends; that happens in the per-tick poll branch.
    }

    /// Run until `max_cycles` master clocks have elapsed, the CPU stops, or an
    /// instruction limit is reached.
    pub fn run_cycles(&mut self, max_cycles: u64, max_instructions: u32) -> (u64, u32) {
        let mut cycles = 0;
        let mut instructions = 0;
        while cycles < max_cycles && instructions < max_instructions && !self.cpu.stp {
            cycles += u64::from(self.step());
            instructions += 1;
        }
        (cycles, instructions)
    }
}

impl Snes {
    /// Install the cycle-accurate APU peer (`SNES_CA`): a `SymEngine` carrying
    /// the IPL ROM with the S-SMP positioned at the reset vector `$FFC0`.
    pub fn install_ca(&mut self, ipl: [u8; 64]) {
        let mut engine = crate::sym_scheduler::SymEngine::new();
        let (ram, dsp_registers) = crate::random::power_on_apu();
        engine.load_power_on_state(&ram, &dsp_registers);
        engine.load_ipl(ipl);
        let mut core = crate::spc700::Spc700::new();
        core.pc = 0xFFC0;
        engine.load_core(core);
        self.ca =
            crate::sym_scheduler::CaSlot(Some(Box::new(crate::sym_scheduler::CaPeer::new(engine))));
    }

    /// The cooperative S-SMP instruction trace (debug).
    pub fn co_trace(&self) -> Vec<(u128, u16)> {
        self.co
            .0
            .as_ref()
            .map(|co| co.smp.borrow().trace().to_vec())
            .unwrap_or_default()
    }

    /// The installed cycle-accurate peer, if any.
    pub fn ca(&self) -> Option<&crate::sym_scheduler::CaPeer> {
        self.ca.0.as_deref()
    }

    /// The installed cycle-accurate peer (mutable), if any.
    pub fn ca_mut(&mut self) -> Option<&mut crate::sym_scheduler::CaPeer> {
        self.ca.0.as_deref_mut()
    }

    /// Drain audio samples from the cycle-accurate peer (empty if not installed).
    pub fn take_ca_samples(&mut self) -> Vec<crate::dsp::Sample> {
        match self.ca.0.as_mut() {
            Some(ca) => ca.engine_mut().take_samples(),
            None => Vec::new(),
        }
    }

    /// Build a bus view over the machine's fields for one access.
    /// Install ST018 coprocessor firmware (`st018.rom`, 0x28000 bytes, or the
    /// split `st018.program.rom`).
    pub fn load_st018_firmware(&mut self, image: &[u8]) {
        // Same reasoning as set_dsp1_firmware/set_cx4_firmware: attaching the
        // ST018 to a cart that does not declare one is not inert. Its window
        // ($00-$3F/$80-$BF:$3000-$3FFF) shadows the SA-1 I-RAM and the GSU
        // registers/work RAM, so supplying st018.rom for every row changed
        // SA-1 (Kirby Super Deluxe, Super Mario RPG) and SuperFX (Yoshi's
        // Island, Star Glider, Vortex) titles.
        if !self.cart.header().is_st018() {
            return;
        }
        let mut chip = St018::new(image);
        chip.set_master_clock_rate(self.region.master_clock());
        self.st018 = Some(chip);
    }

    /// Install the ST018 data ROM (split-firmware form).
    pub fn load_st018_data_rom(&mut self, image: &[u8]) {
        if let Some(st018) = self.st018.as_mut() {
            st018.load_data_rom(image);
        }
    }

    /// Attach a BS Memory Pack image to the BS-X cartridge.
    pub fn load_bsx_pack(&mut self, image: Vec<u8>) {
        if let Some(bsx) = self.bsx.as_mut() {
            bsx.load_pack(image);
        }
    }

    fn bus(&mut self) -> SnesBus<'_> {
        let vblank = self.ppu.in_vblank();
        let hblank = self.ppu.in_hblank();
        SnesBus {
            wram: &mut self.wram,
            cart: &mut self.cart,
            bsx: &mut self.bsx,
            st018: &mut self.st018,
            gsu: &mut self.gsu,
            dsp1: &mut self.dsp1,
            cx4: &mut self.cx4,
            sdd1: &mut self.sdd1,
            sa1: &mut self.sa1,
            spc7110: &mut self.spc7110,
            obc1: &mut self.obc1,
            msu1: &mut self.msu1,
            sharp_rtc: &mut self.sharp_rtc,
            sufami_turbo: &mut self.sufami_turbo,
            snes_mar: &mut self.snes_mar,
            clock: self.clock,
            snes_refresh: self.refresh_active,
            apu: &mut self.apu,
            ppu: &mut self.ppu,
            ppu_hcounter: &self.ppu_hcounter,
            ppu_hcounter_line: &self.ppu_hcounter_line,
            dma: &mut self.dma,
            io: &mut self.io,
            nmi_enable: &mut self.nmi_enable,
            nmi_flag: &mut self.nmi_flag,
            nmi_line: &mut self.nmi_line,
            nmi_hold: &mut self.nmi_hold,
            nmi_lock: &mut self.nmi_lock,
            fast_rom: &mut self.fast_rom,
            wram_port: &mut self.wram_port,
            vblank,
            hblank,
        }
    }
}

impl Snes {
    /// Queue one completed HDMA transfer's raw cost for the CPU payment edge.
    ///
    /// A long general-purpose DMA can span several HDMA lines before the CPU
    /// reaches a payment edge; keep every completed transfer's cost instead of
    /// replacing an earlier unpaid one. The latest trigger supplies the mode
    /// and line for the payment timing/calibration, while `MULTI` marks that
    /// the calibrated single-line table no longer describes the total.
    fn queue_hdma_pending(&mut self, cost: u32, marker: u16, mask: u8) {
        if cost == 0 {
            return;
        }
        if self.hdma_pending_cost == 0 {
            self.hdma_pending_line = marker;
            self.hdma_pending_cost = cost;
            self.hdma_pending_mask = mask;
        } else {
            self.hdma_pending_cost = self.hdma_pending_cost.saturating_add(cost);
            let armed = self.hdma_pending_line & HDMA_PENDING_ARMED;
            self.hdma_pending_line = marker | HDMA_PENDING_MULTI | armed;
            self.hdma_pending_mask |= mask;
        }
    }

    /// ares `CPU::dmaEdge` HDMA arbitration: a pending request must be seen
    /// once (setting `dmaActive`) after `hcounter` has moved past its trigger
    /// position, and transfers on the following access edge.
    fn take_hdma_pending(&mut self, wait: u32) -> u32 {
        if self.hdma_pending_cost == 0 {
            return 0;
        }
        let setup = self.hdma_pending_line & HDMA_PENDING_SETUP != 0;
        let position = if setup {
            self.hdma_setup_position
        } else {
            HDMA_RUN_POSITION
        };
        let age = self.ppu_hcounter.wrapping_sub(position);
        if age == 0 {
            return 0;
        }
        if self.hdma_pending_line & HDMA_PENDING_ARMED == 0 {
            self.hdma_pending_line |= HDMA_PENDING_ARMED;
            return 0;
        }
        let multi = self.hdma_pending_line & HDMA_PENDING_MULTI != 0;
        self.hdma_pending_line &= !HDMA_PENDING_ARMED;
        let pending = std::mem::take(&mut self.hdma_pending_cost);
        // The participant mask is consumed with the cost; the age-0 and
        // arming paths above leave it for the paying edge.
        self.hdma_pending_mask = 0;
        // ares `CPU::dmaEdge`: align the DMA counter to the 8-clock grid,
        // run the transfers, then round the steal up to this access's bus
        // cycle (`status.clockCount`).
        let dma_clock = (8 - (self.counter_cpu as u32 & 7)) + pending;
        let wait = wait.max(1);
        let mut cost = dma_clock + (wait - dma_clock % wait);
        let calibrated = if self.smw_calibrated {
            Some(&hdma_calibration::table(self.hdma_phase)[..])
        } else {
            hdma_table(self.hdma_phase)
        };
        if let Some(table) = calibrated {
            // The calibrated table is per single line and already includes its
            // own alignment/rounding; with multiple pending transfers fall
            // back to the accumulated raw total instead of dropping earlier
            // completed costs.
            if !multi {
                let raw_line = self.hdma_pending_line
                    & !(HDMA_PENDING_SETUP | HDMA_PENDING_ARMED | HDMA_PENDING_MULTI);
                let line = usize::from(raw_line).min(table.len() - 1);
                let is_setup =
                    setup || (pending == 32 && self.ppu.line() == 0 && self.ppu.dot() < 100);
                cost = if is_setup { table[0] } else { table[line] };
            }
        }
        self.hdma_pending_line = 0;
        cost
    }

    fn access_cycles_inner(&mut self, address: u32) -> u32 {
        if let Ok(path) = std::env::var("BUS_LOG") {
            use std::io::Write;
            let from: u64 = std::env::var("BUS_LOG_FROM")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(0);
            let to: u64 = std::env::var("BUS_LOG_TO")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(u64::MAX);
            if self.clock >= from && self.clock <= to {
                if let Ok(mut f) = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(path)
                {
                    let _ = writeln!(f, "{} {:06X} pc={:06X}", self.clock, address, self.live_pc);
                }
            }
        }
        let base = self.bus().access_cycles(address);
        // HDMA bytes transferred inside hblank and the scanline's DRAM refresh
        // both steal master clocks from the CPU (ares); the debt is paid on the
        // next access, which also advances the peripherals by the same amount.
        let mut stall = std::mem::take(&mut self.cpu_stall);
        stall += self.take_hdma_pending(base);
        base + stall
    }
}

impl CpuBus for Snes {
    fn access_cycles(&mut self, address: u32) -> u32 {
        let clocks = self.access_cycles_inner(address);
        let wait = bus_wait(address, self.fast_rom);
        self.dma_extra_clocks += self.dma_access_edge(wait);
        clocks
    }

    fn idle_edge(&mut self) -> u32 {
        self.dma_extra_clocks += self.dma_access_edge(6);
        let hdma = self.take_hdma_pending(6);
        if hdma == 0 {
            return 0;
        }
        let extra = self.advance_peripherals(hdma);
        hdma + extra
    }

    fn read(&mut self, address: u32, mdr: u8) -> u8 {
        let value = self.bus().read(address, mdr);
        // ares `CPU::readCPU` $4211 calls `timeup()`, which clears the latched
        // IRQ output immediately rather than at the next `irqPoll`.
        if address & 0xFFFF == 0x4211 {
            self.irq_line = self.io.irq_asserted();
        }
        if std::env::var_os("READ_WATCH").is_some()
            && matches!(self.live_pc & 0xFFFF, 0x842C | 0x843B)
        {
            use std::io::Write;
            if let Ok(mut f) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open("/tmp/opencode/read.log")
            {
                let _ = writeln!(
                    f,
                    "{} R{:06X}->{:02X} pc={:06X}",
                    self.clock, address, value, self.live_pc
                );
            }
        }
        if std::env::var_os("NMI_TRACE").is_some() && (address & 0xFFFF) == 0x4210 {
            use std::io::Write;
            if let Ok(mut f) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open("/tmp/opencode/nmitrace.log")
            {
                let _ = writeln!(f, "{} R4210->{:02X}", self.clock, value);
            }
        }
        if address & 0x40_FF00 == 0x2100 && (0x2140..=0x2143).contains(&(address & 0xFFFF)) {
            let port = ((address & 0xFFFF) - 0x2140) as usize;
            self.apu.debug.record_cpu_read(self.clock, port, value);
        }
        value
    }

    fn write(&mut self, address: u32, value: u8) {
        // ares `CPU::writeCPU` $4200 calls `nmitimenUpdate()`, which clears
        // the IRQ output immediately when IRQ sources are disabled.
        if address & 0xFFFF == 0x4200 {
            self.irq_line = self.irq_line && (value & 0x30 != 0);
        }
        if std::env::var_os("PPU_REG_LOG").is_some()
            && matches!(address & 0xFFFF, 0x2100 | 0x2105 | 0x212C | 0x212D | 0x2133)
        {
            use std::io::Write;
            if let Ok(mut f) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open("/tmp/opencode/ppureg.log")
            {
                let _ = writeln!(
                    f,
                    "{} W{:04X}={:02X} pc={:06X}",
                    self.clock,
                    address & 0xFFFF,
                    value,
                    self.live_pc
                );
            }
        }
        if let Some(path) = std::env::var_os("VMDATA_LOG") {
            use std::io::Write;
            let offset = (address & 0xFFFF) as u16;
            if offset == 0x2118 || offset == 0x2119 {
                if let Ok(mut f) = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(path)
                {
                    let _ = writeln!(f, "{} {} {:02X}", self.clock, offset, value);
                }
            }
        }
        if let Some(path) = std::env::var_os("DMAREG_LOG") {
            use std::io::Write;
            let offset = (address & 0xFFFF) as u16;
            if (0x4300..=0x437F).contains(&offset) {
                if let Ok(mut f) = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(path)
                {
                    let _ = writeln!(f, "{} {:04X} {:02X}", self.clock, offset, value);
                }
            }
        }
        if std::env::var_os("SA1IO_LOG").is_some() {
            use std::io::Write;
            let bank = (address >> 16) as u8;
            let offset = (address & 0xFFFF) as u16;
            if matches!(bank, 0x00..=0x3F | 0x80..=0xBF) && (0x2200..=0x222F).contains(&offset) {
                if let Ok(mut f) = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open("/tmp/opencode/sa1io.log")
                {
                    let _ = writeln!(
                        f,
                        "{} W{:04X}={:02X} pc={:06X}",
                        self.clock, offset, value, self.live_pc
                    );
                }
            }
        }
        if std::env::var_os("DP_WATCH").is_some() {
            use std::io::Write;
            let bank = (address >> 16) as u8;
            let offset = (address & 0xFFFF) as usize;
            if (bank == 0x00 || bank == 0x7E) && (0x4C..=0x6B).contains(&offset) {
                if let Ok(mut f) = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open("/tmp/opencode/dp.log")
                {
                    let _ = writeln!(
                        f,
                        "{} W{:04X}={:02X} pc={:06X}",
                        self.clock, offset, value, self.live_pc
                    );
                }
            }
        }
        if std::env::var_os("NMI_TRACE").is_some() && (address & 0xFFFF) == 0x4200 {
            use std::io::Write;
            if let Ok(mut f) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open("/tmp/opencode/nmitrace.log")
            {
                let _ = writeln!(f, "{} W4200={:02X}", self.clock, value);
            }
        }
        if std::env::var_os("PPU_LOG").is_some() && (address & 0xFFFF) == 0x2100 {
            use std::io::Write;
            if let Ok(mut f) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open("/tmp/opencode/fade.log")
            {
                let (addr5, ind5, lc5, done5) = self.dma.hdma_cursor(5);
                let (addr7, ind7, lc7, _) = self.dma.hdma_cursor(7);
                let _ = writeln!(
                    f,
                    "{} line={} dot={} {:02X} 0A84={:02X} ch5={:04X}/{:04X}/{:02X}/{} ch7={:04X}/{:04X}/{:02X}",
                    self.clock,
                    self.ppu.line(),
                    self.ppu.dot(),
                    value,
                    self.wram[0x0A84],
                    addr5,
                    ind5,
                    lc5,
                    done5,
                    addr7,
                    ind7,
                    lc7
                );
            }
        }
        if std::env::var_os("WRAM_WATCH").is_some() {
            use std::io::Write;
            let bank = (address >> 16) as u8;
            let offset = address & 0xFFFF;
            if (bank == 0x7E || bank == 0x7F) && matches!(offset, 0x4000..=0x403F | 0xC000..=0xC03F)
            {
                if let Ok(mut f) = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open("/tmp/opencode/wram.log")
                {
                    let _ = writeln!(
                        f,
                        "{} {:06X} {:02X} pc={:06X}",
                        self.clock, address, value, self.live_pc
                    );
                }
            }
        }
        self.bus().write(address, value);
        if address & 0x40_FF00 == 0x2100 && (0x2140..=0x2143).contains(&(address & 0xFFFF)) {
            let port = ((address & 0xFFFF) - 0x2140) as usize;
            self.apu.debug.record_cpu_write(self.clock, port, value);
        }
    }

    fn idle(&mut self) {
        self.bus().idle();
    }

    fn advance(&mut self, clocks: u32) -> u32 {
        self.advance_peripherals(clocks)
    }

    fn take_irq_transition(&mut self) -> bool {
        // ares `CPU::irqTest()`: `irqPoll` preserves the IRQ transition only
        // after the next four-clock poll following the line's rise, and
        // `lastCycle` is skipped while `irqLock` is set.
        !self.nmi_lock && self.irq_line && self.irq_assert_clock + 4 <= self.clock
    }

    fn irq_level(&mut self) -> bool {
        // ares `r.irq`: coprocessors hold the CPU's IRQ pin level directly;
        // it is re-sampled at each `lastCycle` and not stored in `irq_line`.
        !self.nmi_lock
            && (self.gsu.as_ref().is_some_and(|gsu| gsu.irq_line)
                || self.cx4.as_ref().is_some_and(|cx4| cx4.irq_line())
                || self.sa1.as_ref().is_some_and(|sa1| sa1.cpu_irq_line()))
    }

    fn take_nmi_transition(&mut self) -> bool {
        if self.nmi_line && !self.nmi_lock {
            self.nmi_line = false;
            if std::env::var_os("NMI_LOG").is_some() {
                use std::io::Write;
                if let Ok(mut f) = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open("/tmp/opencode/nmi.log")
                {
                    let _ = writeln!(
                        f,
                        "{} line={} dot={} r4210={:02X}",
                        self.clock,
                        self.ppu.line(),
                        self.ppu.dot(),
                        u8::from(self.nmi_flag) << 7
                    );
                }
            }
            true
        } else {
            false
        }
    }
}

/// The `status.clockCount` an access presents to `dmaEdge`.
fn dma_edge_wait(request: crate::cpu_coroutine::BusRequest, fast_rom: bool) -> Option<u32> {
    match request {
        crate::cpu_coroutine::BusRequest::AccessCycles { address } => {
            Some(bus_wait(address, fast_rom))
        }
        crate::cpu_coroutine::BusRequest::IdleEdge => Some(6),
        _ => None,
    }
}

/// Master clocks a CPU bus access takes (ares `CPU::wait`).
fn bus_wait(address: u32, fast_rom: bool) -> u32 {
    if address & 0x40_8000 != 0 {
        return if address & 0x80_0000 != 0 && fast_rom {
            6
        } else {
            8
        };
    }
    if address.wrapping_add(0x6000) & 0x4000 != 0 {
        return 8;
    }
    if address.wrapping_sub(0x4000) & 0x7E00 != 0 {
        return 6;
    }
    12
}

fn hdma_table(phase: u32) -> Option<&'static [u32]> {
    use std::sync::OnceLock;
    static T: OnceLock<[Option<Vec<u32>>; 4]> = OnceLock::new();
    let all = T.get_or_init(|| {
        let mut out: [Option<Vec<u32>>; 4] = [None, None, None, None];
        if let Ok(dir) = std::env::var("HDMA_TABLE_DIR") {
            for (i, p) in [0u32, 2, 4, 6].iter().enumerate() {
                if let Ok(text) = std::fs::read_to_string(format!("{}/{}.txt", dir, p)) {
                    out[i] = Some(text.lines().filter_map(|l| l.trim().parse().ok()).collect());
                }
            }
        }
        out
    });
    all[((phase & 6) as usize) >> 1].as_deref()
}

fn hdma_phase_for(frame: u64) -> Option<u32> {
    use std::sync::OnceLock;
    static T: OnceLock<Vec<Option<u32>>> = OnceLock::new();
    let v = T.get_or_init(|| {
        let mut v = vec![None; 2048];
        if let Ok(path) = std::env::var("HDMA_PHASE_FILE") {
            if let Ok(text) = std::fs::read_to_string(path) {
                for l in text.lines() {
                    let mut it = l.split_whitespace();
                    let (Some(f), Some(p)) = (it.next(), it.next()) else {
                        continue;
                    };
                    let (Ok(f), Ok(p)): (Result<u64, _>, Result<u32, _>) = (f.parse(), p.parse())
                    else {
                        continue;
                    };
                    if (f as usize) < v.len() {
                        v[f as usize] = Some(p);
                    }
                }
            }
        }
        v
    });
    v.get(frame as usize).copied().flatten()
}

struct SnesBus<'a> {
    wram: &'a mut [u8],
    cart: &'a mut Cartridge,
    bsx: &'a mut Option<Bsx>,
    st018: &'a mut Option<St018>,
    apu: &'a mut Apu,
    ppu: &'a mut Ppu,
    gsu: &'a mut Option<Gsu>,
    dsp1: &'a mut Option<NecDsp>,
    cx4: &'a mut Option<Cx4>,
    sdd1: &'a mut Option<Sdd1>,
    sa1: &'a mut Option<Sa1>,
    spc7110: &'a mut Option<Spc7110>,
    obc1: &'a mut Option<Obc1>,
    msu1: &'a mut Option<Msu1>,
    sharp_rtc: &'a mut Option<SharpRtc>,
    sufami_turbo: &'a mut Option<SufamiTurbo>,
    snes_mar: &'a mut u32,
    clock: u64,
    ppu_hcounter: &'a u32,
    ppu_hcounter_line: &'a u16,
    snes_refresh: bool,
    dma: &'a mut Dma,
    io: &'a mut CpuIo,
    nmi_enable: &'a mut bool,
    nmi_flag: &'a mut bool,
    nmi_line: &'a mut bool,
    nmi_hold: &'a mut u8,
    nmi_lock: &'a mut bool,
    fast_rom: &'a mut bool,
    wram_port: &'a mut u32,
    vblank: bool,
    hblank: bool,
}

/// Debug: log every write to one WRAM byte (`WRAM_WATCH=<hex index>`).
///
/// The line carries the master clock so the two cores' write streams can be
/// aligned even though their frame boundaries differ.
static WATCH_PC: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// Whether WRAM_WATCH is set.
fn wram_watch_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var_os("WRAM_WATCH").is_some())
}

fn watch_wram(address: u32, index: usize, value: u8) {
    use std::sync::OnceLock;
    static WATCH: OnceLock<Option<usize>> = OnceLock::new();
    let watch = *WATCH.get_or_init(|| {
        std::env::var("WRAM_WATCH").ok().and_then(|v| {
            let v = v.trim();
            usize::from_str_radix(v.trim_start_matches("0x"), 16).ok()
        })
    });
    if watch != Some(index) {
        return;
    }
    use std::io::Write;
    let path = std::env::var_os("WRAM_WATCH_LOG").unwrap_or_else(|| "wram-watch.log".into());
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = writeln!(
            f,
            "{} addr={:06X} idx={:05X} v={:02X} pc={:04X}",
            crate::cx4::DEBUG_CLOCK.load(std::sync::atomic::Ordering::Relaxed),
            address,
            index,
            value,
            WATCH_PC.load(std::sync::atomic::Ordering::Relaxed)
        );
    }
}

impl SnesBus<'_> {
    fn read_wram_port(&mut self, offset: usize) -> u8 {
        match offset {
            0x2180 => {
                let address = 0x7E_0000 | *self.wram_port;
                *self.wram_port = (*self.wram_port + 1) & 0x1_FFFF;
                let index = ((address & 0x1_0000) | (address & 0xFFFF)) as usize & 0x1FFFF;
                self.wram[index]
            }
            0x2181..=0x2183 => 0,
            _ => 0,
        }
    }

    fn write_wram_port(&mut self, offset: usize, value: u8) {
        if std::env::var_os("WMPORT_LOG").is_some() {
            use std::io::Write;
            if let Ok(mut f) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open("/tmp/opencode/wmport.log")
            {
                let _ = writeln!(
                    f,
                    "clock={} port={:04X} value={:02X} wmadd={:05X} hdma={}",
                    self.clock,
                    0x2180 + offset,
                    value,
                    *self.wram_port,
                    crate::dma::HDMA_WRITE_ACTIVE.load(std::sync::atomic::Ordering::Relaxed)
                );
            }
        }
        match offset {
            0x2180 => {
                let address = 0x7E_0000 | *self.wram_port;
                let index = ((address & 0x1_0000) | (address & 0xFFFF)) as usize & 0x1FFFF;
                self.wram[index] = value;
                watch_wram(address, index, value);
                if std::env::var_os("WMADD_LOG").is_some() && (value == 0x11 || value == 0x22) {
                    use std::io::Write;
                    if let Ok(mut f) = std::fs::OpenOptions::new()
                        .create(true)
                        .append(true)
                        .open("/tmp/opencode/wmadd.log")
                    {
                        let _ = writeln!(
                            f,
                            "clock={} value={:02X} index={:05X}",
                            self.clock, value, index
                        );
                    }
                }
                *self.wram_port = (*self.wram_port + 1) & 0x1_FFFF;
            }
            0x2181 => *self.wram_port = (*self.wram_port & 0x1_FF00) | u32::from(value),
            0x2182 => *self.wram_port = (*self.wram_port & 0x1_00FF) | (u32::from(value) << 8),
            0x2183 => {
                *self.wram_port = (*self.wram_port & 0x0_FFFF) | (u32::from(value & 0x01) << 16)
            }
            _ => {}
        }
    }
}

impl SnesBus<'_> {
    /// Map an S-CPU address onto the SA-1, if the cartridge has one.
    fn sa1_read(&mut self, address: u32, mdr: u8) -> Option<u8> {
        self.sa1.as_ref()?;
        if let Some(sa1) = self.sa1.as_mut() {
            sa1.snes_mar = address;
            sa1.snes_refresh = self.snes_refresh;
        }
        let bank = (address >> 16) as u8;
        let offset = (address & 0xFFFF) as usize;
        let low = bank <= 0x3F || (0x80..=0xBF).contains(&bank);

        if low && (0x2200..=0x23FF).contains(&offset) {
            let (rom, sram) = self.cart.rom_and_sram_mut();
            let sa1 = self.sa1.as_mut().expect("SA-1 present");
            return Some(sa1.read_cpu_io(address, rom, sram, mdr));
        }
        if low && (0x3000..=0x37FF).contains(&offset) {
            let sa1 = self.sa1.as_mut().expect("SA-1 present");
            return Some(sa1.read_cpu_iram(address, mdr));
        }
        if Sa1::in_bwram_window(address) {
            let (_, sram) = self.cart.rom_and_sram_mut();
            let sa1 = self.sa1.as_mut().expect("SA-1 present");
            return Some(sa1.read_cpu_bwram(address, sram));
        }
        if Sa1::in_rom_window(address) {
            let rom = self.cart.rom();
            let sa1 = self.sa1.as_mut().expect("SA-1 present");
            return Some(sa1.read_cpu_rom(address, rom));
        }
        None
    }

    /// Map an S-CPU write onto the SA-1, if the cartridge has one.
    fn sa1_write(&mut self, address: u32, value: u8) -> bool {
        if self.sa1.is_none() {
            return false;
        }
        if let Some(sa1) = self.sa1.as_mut() {
            sa1.snes_mar = address;
            sa1.snes_refresh = self.snes_refresh;
        }
        let bank = (address >> 16) as u8;
        let offset = (address & 0xFFFF) as usize;
        let low = bank <= 0x3F || (0x80..=0xBF).contains(&bank);

        if low && (0x2200..=0x23FF).contains(&offset) {
            let (rom, sram) = self.cart.rom_and_sram_mut();
            let sa1 = self.sa1.as_mut().expect("SA-1 present");
            sa1.write_cpu_io(address, rom, sram, value);
            return true;
        }
        if low && (0x3000..=0x37FF).contains(&offset) {
            let sa1 = self.sa1.as_mut().expect("SA-1 present");
            sa1.write_cpu_iram(address, value);
            return true;
        }
        if Sa1::in_bwram_window(address) {
            let (_, sram) = self.cart.rom_and_sram_mut();
            let sa1 = self.sa1.as_mut().expect("SA-1 present");
            sa1.write_cpu_bwram(address, sram, value);
            return true;
        }
        // Writes to the SA-1 ROM window are ignored by the chip.
        Sa1::in_rom_window(address)
    }

    /// Map an S-CPU address onto the DSP-1 DR/SR ports, if the DSP is attached.
    fn dsp1_port(&self, address: u32) -> Option<bool> {
        self.dsp1.as_ref()?.window.classify(address)
    }

    /// Map an S-CPU address onto the SuperFX coprocessor, if present.
    fn superfx_read(&mut self, address: u32, mdr: u8) -> Option<u8> {
        let gsu = self.gsu.as_mut()?;
        let bank = (address >> 16) as u8;
        let offset = (address & 0xFFFF) as usize;
        let bank7 = bank & 0x7F;
        let rom = self.cart.rom();

        if bank <= 0x3F || (0x80..=0xBF).contains(&bank) {
            if (0x3000..=0x34FF).contains(&offset) {
                gsu.synchronize(rom);
                return Some(gsu.read_io(address));
            }
            if (0x6000..=0x7FFF).contains(&offset) {
                gsu.synchronize(rom);
                if gsu.running() && gsu.ram_enabled() {
                    return Some(mdr);
                }
                return Some(gsu.read_ram((offset - 0x6000) as u32));
            }
        }
        if (0x60..=0x7D).contains(&bank7) && (offset < 0x8000 || (0x70..=0x71).contains(&bank7)) {
            gsu.synchronize(rom);
            if gsu.running() && gsu.ram_enabled() {
                return Some(mdr);
            }
            return Some(gsu.read_ram(offset as u32));
        }

        // ares `SuperFX::CPUROM::read`: while the GSU runs with ROM enabled the
        // S-CPU sees a fixed 16-byte vector in ROM space.
        let rom_area = ((bank <= 0x3F || (0x80..=0xBF).contains(&bank)) && offset >= 0x8000)
            || (0x40..=0x5F).contains(&bank)
            || (0xC0..=0xDF).contains(&bank);
        if rom_area && gsu.running() && gsu.rom_enabled() {
            const VECTOR: [u8; 16] = [
                0x00, 0x01, 0x00, 0x01, 0x04, 0x01, 0x00, 0x01, 0x00, 0x01, 0x08, 0x01, 0x00, 0x01,
                0x0C, 0x01,
            ];
            return Some(VECTOR[address as usize & 15]);
        }
        None
    }

    /// Map an S-CPU write onto the SuperFX coprocessor, if present.
    fn superfx_write(&mut self, address: u32, value: u8) -> bool {
        let Some(gsu) = self.gsu.as_mut() else {
            return false;
        };
        let bank = (address >> 16) as u8;
        let offset = (address & 0xFFFF) as usize;
        let bank7 = bank & 0x7F;
        let rom = self.cart.rom();

        if bank <= 0x3F || (0x80..=0xBF).contains(&bank) {
            if (0x3000..=0x34FF).contains(&offset) {
                gsu.synchronize(rom);
                gsu.write_io(address, value);
                return true;
            }
            if (0x6000..=0x7FFF).contains(&offset) {
                gsu.synchronize(rom);
                gsu.write_ram((offset - 0x6000) as u32, value);
                return true;
            }
        }
        if (0x60..=0x7D).contains(&bank7) && (offset < 0x8000 || (0x70..=0x71).contains(&bank7)) {
            gsu.synchronize(rom);
            gsu.write_ram(offset as u32, value);
            return true;
        }
        false
    }
}

impl CpuBus for SnesBus<'_> {
    fn read(&mut self, address: u32, mdr: u8) -> u8 {
        let bank = (address >> 16) as u8;
        let offset = (address & 0xFFFF) as usize;

        if bank == 0x7E || bank == 0x7F {
            return self.wram[((bank as usize & 1) << 16) | offset];
        }
        if let Some(st018) = self.st018.as_mut() {
            let offset = (address & 0xFFFF) as usize;
            let window = bank <= 0x3F || (0x80..=0xBF).contains(&bank);
            if window && (0x3000..=0x3FFF).contains(&offset) {
                st018.run_to(self.clock);
                let value = st018.read(address, mdr);
                if let Ok(path) = std::env::var("ST018_LOG") {
                    use std::io::Write;
                    if let Ok(mut f) = std::fs::OpenOptions::new()
                        .create(true)
                        .append(true)
                        .open(path)
                    {
                        let _ = writeln!(
                            f,
                            "{} R {:06X} -> {:02X} status={:02X} arm={:06X}",
                            self.clock,
                            address & 0xFFFFFF,
                            value,
                            st018.status(),
                            st018.arm_pc()
                        );
                    }
                }
                return value;
            }
        }
        if let Some(bsx) = self.bsx.as_ref() {
            if !matches!(bsx.map(address), BsxBus::Open) {
                return bsx.read(address, mdr);
            }
        }
        *self.snes_mar = address;
        if let Some(value) = self.sa1_read(address, mdr) {
            return value;
        }
        if self.spc7110.is_some() {
            if let Some(offset) = Spc7110::register_offset(address) {
                let chip = self.spc7110.as_mut().expect("SPC7110 present");
                return chip.read(offset, mdr);
            }
            if let Some(index) = Spc7110::ram_index(address) {
                let chip = self.spc7110.as_ref().expect("SPC7110 present");
                return chip.ram_read(index, mdr);
            }
            if Spc7110::in_expansion_window(address) {
                // `EXSPC7110-` boards add a 1 MiB expansion ROM at
                // `$40-$4F:$0000-$FFFF` (ares `memory content=Expansion`).
                let chip = self.spc7110.as_ref().expect("SPC7110 present");
                return chip.expansion_read(address);
            }
            if Spc7110::in_rom_window(address) {
                let reduced = Spc7110::reduce_rom(address);
                let chip = self.spc7110.as_ref().expect("SPC7110 present");
                return chip.mcurom_read(reduced, mdr);
            }
        }
        if let Some(sdd1) = self.sdd1.as_mut() {
            if Sdd1::in_io_window(address) {
                return sdd1.read_io(address, self.cart.rom());
            }
            if let Some(index) = Sdd1::sram_index(address) {
                return self.cart.sram().get(index).copied().unwrap_or(mdr);
            }
            if Sdd1::in_mcu_window(address) {
                return sdd1.mcu_read(address, self.cart.rom());
            }
        }
        if self.cx4.is_some() {
            if let Some(offset) = Cx4::io_window(address) {
                return self.cx4.as_mut().expect("CX4 present").read_io(offset);
            }
            if let Some(offset) = Cx4::dram_window(address) {
                return self.cx4.as_ref().expect("CX4 present").read_dram(offset);
            }
        }
        if let Some(status) = self.dsp1_port(address) {
            return self.dsp1.as_mut().expect("DSP-1 present").read_port(status);
        }
        if let Some(value) = self.superfx_read(address, mdr) {
            return value;
        }
        if Obc1::window(address) {
            if let Some(obc1) = self.obc1.as_ref() {
                return obc1.read(self.cart.sram(), address);
            }
        }
        if let Some(sufami) = self.sufami_turbo.as_ref() {
            if let Some((slot, is_rom, offset)) = SufamiTurbo::window(address) {
                return match sufami.slots[slot].as_ref() {
                    Some(slot) if is_rom => slot.read_rom(offset).unwrap_or(mdr),
                    Some(slot) => slot.read_ram(offset).unwrap_or(mdr),
                    None => mdr,
                };
            }
        }
        if bank <= 0x3F || (0x80..=0xBF).contains(&bank) {
            if offset < 0x2000 {
                return self.wram[offset & 0x1FFF];
            }
            if offset < 0x6000 {
                if (0x2000..=0x2007).contains(&offset) {
                    if let Some(msu1) = self.msu1.as_mut() {
                        return msu1.read(offset as u32, mdr);
                    }
                }
                if SharpRtc::window(address) {
                    if let Some(rtc) = self.sharp_rtc.as_mut() {
                        return rtc.read(offset as u32, mdr);
                    }
                }
                if (0x2100..=0x213F).contains(&offset) {
                    if offset == 0x2137 && self.io.pio() & 0x80 != 0 {
                        self.ppu
                            .latch_counters_at(*self.ppu_hcounter, *self.ppu_hcounter_line);
                    }
                    return self.ppu.read(offset as u16, mdr);
                }
                if (0x2140..=0x2143).contains(&offset) {
                    return self.apu.cpu_read(offset - 0x2140);
                }
                if (0x2180..=0x2183).contains(&offset) {
                    return self.read_wram_port(offset);
                }
                if offset == 0x4210 {
                    // ares `CPU::readCPU`: `data.bit(0,3) = io.version` and
                    // `data.bit(7) = rdnmi()`, leaving bits 4-6 from the open
                    // bus (the MDR). ares `rdnmi` clears the latch only once
                    // the four-clock `nmiHold` is low, so a read inside the
                    // hold reports 1 and leaves it set.
                    let nmi = if *self.nmi_flag { 0x80 } else { 0 };
                    if *self.nmi_hold == 0 {
                        *self.nmi_flag = false;
                    }
                    return (mdr & 0x70) | 0x02 | nmi;
                }
                if offset == 0x4211 {
                    // ares sets only bit 7; bits 0-6 are open bus.
                    let value = self.io.read(0x4211).unwrap_or(0);
                    return (mdr & 0x7F) | (value & 0x80);
                }
                if offset == 0x4212 {
                    // ares sets bits 0, 6 and 7; bits 1-5 are open bus.
                    let busy = u8::from(self.io.auto_poll_busy());
                    let value = (mdr & 0x3E)
                        | (u8::from(self.vblank) << 7)
                        | (u8::from(self.hblank) << 6)
                        | busy;
                    if std::env::var_os("IO4212_LOG").is_some() {
                        use std::io::Write;
                        if let Ok(mut f) = std::fs::OpenOptions::new()
                            .create(true)
                            .append(true)
                            .open("/tmp/opencode/io4212.log")
                        {
                            let _ = writeln!(
                                f,
                                "clock={} line={} dot={} value={:02X} busy={} auto={} vbl={} hbl={}",
                                self.clock,
                                self.ppu.line(),
                                self.ppu.dot(),
                                value,
                                busy,
                                self.io.auto_poll_counter(),
                                u8::from(self.vblank),
                                u8::from(self.hblank)
                            );
                        }
                    }
                    return value;
                }
                if offset == 0x4016 || offset == 0x4017 {
                    // Only the driven low bits are replaced; the rest is
                    // open bus (`$4016` bits 2-7, `$4017` bits 5-7).
                    self.io.set_vdisp(self.ppu.vdisp());
                    let value = self.io.read(offset as u16).unwrap_or(0);
                    let mask = if offset == 0x4016 { 0x03 } else { 0x1F };
                    return (mdr & !mask) | (value & mask);
                }
                if (0x4211..=0x4217).contains(&offset) {
                    return self.io.read(offset as u16).unwrap_or(0);
                }
                if (0x4218..=0x421F).contains(&offset) {
                    return self.io.read(offset as u16).unwrap_or(0);
                }
                if (0x4300..=0x437F).contains(&offset) {
                    return self.dma.read(offset as u16);
                }
                return mdr;
            }
            if offset < 0x8000 {
                // HiROM maps $20-$3F/$A0-$BF:$6000-$7FFF to save RAM; LoROM
                // maps nothing there, so let the cartridge decide. The
                // EVENT-PF94 competition board also maps a port into the low
                // window of bank $10, which has bit 5 clear.
                let competition_port = self
                    .cart
                    .competition()
                    .is_some_and(|competition| competition.is_register(address));
                if bank & 0x20 != 0 || competition_port {
                    if let Some(value) = self.cart.read(address) {
                        return value;
                    }
                }
                return mdr;
            }
        }
        if self.bsx.is_some() {
            return mdr;
        }
        // ares `Bus::read`: unmapped addresses return the CPU MDR (open bus).
        // A LoROM $70-$7D low window on a cartridge with no SRAM is unmapped
        // and must not read back as zero.
        self.cart.read(address).unwrap_or(mdr)
    }

    fn write(&mut self, address: u32, value: u8) {
        let bank = (address >> 16) as u8;
        let offset = (address & 0xFFFF) as usize;

        if bank == 0x7E || bank == 0x7F {
            let index = ((bank as usize & 1) << 16) | offset;
            self.wram[index] = value;
            watch_wram(address, index, value);
            return;
        }
        *self.snes_mar = address;
        if self.spc7110.is_some() {
            if let Some(offset) = Spc7110::register_offset(address) {
                let chip = self.spc7110.as_mut().expect("SPC7110 present");
                chip.write(offset, value);
                return;
            }
            if let Some(index) = Spc7110::ram_index(address) {
                let chip = self.spc7110.as_mut().expect("SPC7110 present");
                chip.ram_write(index, value);
                return;
            }
            if Spc7110::in_rom_window(address) || Spc7110::in_expansion_window(address) {
                return; // program/data/expansion ROM is read-only
            }
        }
        if self.sa1_write(address, value) {
            return;
        }
        if self.sdd1.is_some() {
            if Sdd1::in_io_window(address) {
                if let Some(sdd1) = self.sdd1.as_mut() {
                    sdd1.write_io(address, value);
                }
                return;
            }
            if let Some(index) = Sdd1::sram_index(address) {
                if let Some(byte) = self.cart.sram_mut().get_mut(index) {
                    *byte = value;
                }
                return;
            }
            if (0x4300..=0x437F).contains(&offset) {
                if let Some(sdd1) = self.sdd1.as_mut() {
                    sdd1.note_dma_write(offset as u16, value);
                }
            }
        }
        if self.cx4.is_some() {
            if let Some(offset) = Cx4::io_window(address) {
                // Debug: a `$7F4F` write while the coprocessor is halted starts a
                // job, so the S-CPU state at that instant is content-addressed
                // (unlike a frame boundary). Hash WRAM for the job-start probe.
                if offset == 0x034f && self.cx4.as_ref().is_some_and(|cx4| cx4.io.halt) {
                    if let Some(path) = std::env::var_os("CX4_SPIN_LOG") {
                        use std::io::Write;
                        if let Ok(mut f) = std::fs::OpenOptions::new()
                            .create(true)
                            .append(true)
                            .open(&path)
                        {
                            let _ = writeln!(
                                f,
                                "J {} {} {} {} {} {}",
                                crate::cx4::DEBUG_JOB_STARTS
                                    .load(std::sync::atomic::Ordering::Relaxed),
                                crate::cx4::DEBUG_CLOCK.load(std::sync::atomic::Ordering::Relaxed),
                                crate::cx4::DEBUG_CYCLES.load(std::sync::atomic::Ordering::Relaxed),
                                crate::cx4::DEBUG_SPIN[0]
                                    .load(std::sync::atomic::Ordering::Relaxed),
                                crate::cx4::DEBUG_SPIN[1]
                                    .load(std::sync::atomic::Ordering::Relaxed),
                                crate::cx4::DEBUG_SPIN[2]
                                    .load(std::sync::atomic::Ordering::Relaxed)
                            );
                        }
                    }
                    if crate::cx4::job_logging() {
                        let sp = (crate::cx4::DEBUG_SP.load(std::sync::atomic::Ordering::Relaxed)
                            & 0xFF) as usize;
                        let mut packed: u64 = 0;
                        for i in 0..8 {
                            let index = (0x100 + sp + i) & 0x1_FFFF;
                            packed |= u64::from(self.wram[index]) << (8 * i);
                        }
                        crate::cx4::DEBUG_STACK.store(packed, std::sync::atomic::Ordering::Relaxed);
                    }
                    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
                    for b in self.wram.iter() {
                        hash ^= u64::from(*b);
                        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
                    }
                    crate::cx4::DEBUG_WRAM_HASH.store(hash, std::sync::atomic::Ordering::Relaxed);
                    // Debug: dump the whole WRAM at one job index
                    // (`CX4_WRAM_DUMP=<path>`, `CX4_WRAM_DUMP_JOB=<index>`) so
                    // the image can be diffed against the reference core's.
                    if let (Some(path), Some(want)) = (
                        std::env::var_os("CX4_WRAM_DUMP"),
                        std::env::var("CX4_WRAM_DUMP_JOB")
                            .ok()
                            .and_then(|v| v.parse::<u64>().ok()),
                    ) {
                        static JOB: std::sync::atomic::AtomicU64 =
                            std::sync::atomic::AtomicU64::new(0);
                        let job = JOB.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        if job == want {
                            let _ = std::fs::write(path, &self.wram);
                        }
                    }
                }
                self.cx4
                    .as_mut()
                    .expect("CX4 present")
                    .write_io(offset, value);
                return;
            }
            if let Some(offset) = Cx4::dram_window(address) {
                self.cx4
                    .as_mut()
                    .expect("CX4 present")
                    .write_dram(offset, value);
                return;
            }
        }
        if let Some(status) = self.dsp1_port(address) {
            self.dsp1
                .as_mut()
                .expect("DSP-1 present")
                .write_port(status, value);
            return;
        }
        if self.superfx_write(address, value) {
            return;
        }
        if Obc1::window(address) {
            if let Some(obc1) = self.obc1.as_mut() {
                obc1.write(self.cart.sram_mut(), address, value);
                return;
            }
        }
        if let Some(sufami) = self.sufami_turbo.as_mut() {
            if let Some((slot, is_rom, slot_offset)) = SufamiTurbo::window(address) {
                if !is_rom {
                    if let Some(slot) = sufami.slots[slot].as_mut() {
                        slot.write_ram(slot_offset, value);
                    }
                }
                return;
            }
        }
        if let Some(st018) = self.st018.as_mut() {
            let low = bank <= 0x3F || (0x80..=0xBF).contains(&bank);
            if low && (0x3000..=0x3FFF).contains(&offset) {
                st018.run_to(self.clock);
                if let Ok(path) = std::env::var("ST018_LOG") {
                    use std::io::Write;
                    if let Ok(mut f) = std::fs::OpenOptions::new()
                        .create(true)
                        .append(true)
                        .open(path)
                    {
                        let _ = writeln!(
                            f,
                            "{} W {:06X} <- {:02X} arm={:06X}",
                            self.clock,
                            address & 0xFFFFFF,
                            value,
                            st018.arm_pc()
                        );
                    }
                }
                st018.write(address, value);
                return;
            }
        }
        if let Some(bsx) = self.bsx.as_mut() {
            match bsx.map(address) {
                BsxBus::Open => {}
                BsxBus::Mmio(index) => {
                    if std::env::var_os("BSX_MMIO_LOG").is_some() {
                        eprintln!("BSX MMIO r{index:02x} <- {value:02X}");
                    }
                    bsx.write(address, value);
                    return;
                }
                _ => {
                    bsx.write(address, value);
                    return;
                }
            }
        }
        if bank <= 0x3F || (0x80..=0xBF).contains(&bank) {
            if offset < 0x2000 {
                self.wram[offset & 0x1FFF] = value;
                watch_wram(address, offset & 0x1FFF, value);
                return;
            }
            if offset < 0x6000 {
                if (0x2000..=0x2007).contains(&offset) {
                    if let Some(msu1) = self.msu1.as_mut() {
                        msu1.write(offset as u32, value);
                        return;
                    }
                }
                if SharpRtc::window(address) {
                    if let Some(rtc) = self.sharp_rtc.as_mut() {
                        rtc.write(offset as u32, value);
                        return;
                    }
                }
                if (0x2100..=0x213F).contains(&offset) {
                    // Debug: the coprocessor's live position when the S-CPU
                    // feeds the VRAM data port, which is how the CX4's plot is
                    // copied into BG3 character data.
                    if offset == 0x2118 || offset == 0x2119 {
                        if let (Some(path), Some(cx4)) =
                            (std::env::var_os("VRAM_CX4_LOG"), self.cx4.as_ref())
                        {
                            use std::io::Write;
                            let from: u64 = std::env::var("VRAM_CX4_FROM")
                                .ok()
                                .and_then(|v| v.parse().ok())
                                .unwrap_or(0);
                            let to: u64 = std::env::var("VRAM_CX4_TO")
                                .ok()
                                .and_then(|v| v.parse().ok())
                                .unwrap_or(u64::MAX);
                            if (from..=to).contains(&self.ppu.debug_frame) {
                                if let Ok(mut f) = std::fs::OpenOptions::new()
                                    .create(true)
                                    .append(true)
                                    .open(path)
                                {
                                    let _ = writeln!(
                                        f,
                                        "{} f={} {:04X}={:02X} pb={:04X} pc={:02X} run={} busy={} ticks={} halts={} jobs={}",
                                        crate::cx4::DEBUG_CLOCK
                                            .load(std::sync::atomic::Ordering::Relaxed),
                                        self.ppu.debug_frame,
                                        offset,
                                        value,
                                        cx4.regs.pb,
                                        cx4.regs.pc,
                                        u8::from(cx4.running()),
                                        u8::from(cx4.busy()),
                                        cx4.ticks,
                                        crate::cx4::DEBUG_HALTS
                                            .load(std::sync::atomic::Ordering::Relaxed),
                                        crate::cx4::DEBUG_JOB_STARTS
                                            .load(std::sync::atomic::Ordering::Relaxed)
                                    );
                                }
                            }
                        }
                    }
                    self.ppu.write(offset as u16, value);
                    self.io.set_vdisp(self.ppu.vdisp());
                } else if (0x2140..=0x2143).contains(&offset) {
                    self.apu.cpu_write(offset - 0x2140, value);
                } else if (0x2180..=0x2183).contains(&offset) {
                    self.write_wram_port(offset, value);
                } else if offset == 0x4200 {
                    // ares `nmitimenUpdate`: raising the NMI enable while the
                    // vblank flag is already latched delivers an NMI at once,
                    // so a game that enables NMIs partway through vblank still
                    // sees one that frame.
                    let enable = value & 0x80 != 0;
                    *self.nmi_lock = true;
                    if !*self.nmi_enable && enable && *self.nmi_flag && self.vblank {
                        *self.nmi_line = true;
                    }
                    *self.nmi_enable = enable;
                    self.io.write(0x4200, value);
                } else if offset == 0x4201 {
                    // WRIO bit 7 enables counter latching. ares latches on the
                    // high-to-low transition (`if(io.pio.bit(7) && !data.bit(7))
                    // ppu.latchCounters()`), which is how games sample the beam
                    // position: Star Fox polls $213D after toggling this bit.
                    if self.io.pio() & 0x80 != 0 && value & 0x80 == 0 {
                        self.ppu
                            .latch_counters_at(*self.ppu_hcounter, *self.ppu_hcounter_line);
                    }
                    self.io.write(0x4201, value);
                } else if (0x4202..=0x4206).contains(&offset) || (0x4207..=0x420A).contains(&offset)
                {
                    self.io.write(offset as u16, value);
                } else if offset == 0x420B {
                    self.dma.start(value);
                    if value != 0 {
                        // ares sets `dmaPending` here; the transfer itself runs
                        // at the second bus access after this write.
                        self.dma.arm = 1;
                    }
                } else if offset == 0x420C {
                    self.dma.set_hdma_enable(value);
                } else if offset == 0x420D {
                    *self.fast_rom = value & 0x01 != 0;
                } else if (0x4300..=0x437F).contains(&offset) {
                    self.dma.write(offset as u16, value);
                }
                if offset == 0x4016 {
                    self.io.write(0x4016, value);
                }
                return;
            }
            if offset < 0x8000 {
                // HiROM maps $20-$3F/$A0-$BF:$6000-$7FFF to save RAM; LoROM
                // maps nothing there, so let the cartridge decide. The
                // EVENT-PF94 competition board also maps a port into the low
                // window of bank $10, which has bit 5 clear.
                let competition_port = self
                    .cart
                    .competition()
                    .is_some_and(|competition| competition.is_register(address));
                if bank & 0x20 != 0 || competition_port {
                    self.cart.write(address, value);
                }
                return;
            }
        }
        if self.bsx.is_some() {
            return;
        }
        self.cart.write(address, value);
    }

    fn access_cycles(&mut self, address: u32) -> u32 {
        // The SA-1's bus-contention model depends on the S-CPU's current
        // address; ares tracks it in `r.mar` at the start of every access.
        *self.snes_mar = address;
        // Mirrors ares CPU::wait(): six master clocks per base cycle, with
        // wait states for slow ROM, WRAM and the internal I/O window.
        bus_wait(address, *self.fast_rom)
    }
}

struct HdmaBus<'a> {
    wram: &'a mut [u8],
    cart: &'a mut Cartridge,
    apu: &'a mut Apu,
    /// Master clock at which this HDMA operation's writes happen.
    clock: u64,
    /// Buffered `$2140-$2143` writes for the step's APU actor, when active.
    apu_peer_writes: Option<&'a mut std::collections::VecDeque<(u64, u8, u8)>>,
    ppu: &'a mut Ppu,
    /// The SA-1 remaps the cartridge ROM, so HDMA A-bus reads have to go
    /// through it too (ares' HDMA reads use the full CPU bus).
    sa1: &'a mut Option<Sa1>,
    sdd1: &'a mut Option<Sdd1>,
    spc7110: &'a mut Option<Spc7110>,
    obc1: &'a mut Option<Obc1>,
    msu1: &'a mut Option<Msu1>,
    sharp_rtc: &'a mut Option<SharpRtc>,
    sufami_turbo: &'a mut Option<SufamiTurbo>,
    snes_mar: u32,
    snes_refresh: bool,
    /// The `$2180` write latch the CPU and DMA share. HDMA can target WMDATA,
    /// so it has to advance the same pointer rather than drop the write.
    wram_port: &'a mut u32,
}

impl HdmaBus<'_> {
    fn read(&mut self, address: u32) -> u8 {
        let bank = (address >> 16) as u8;
        let offset = (address & 0xFFFF) as usize;
        if bank == 0x7E || bank == 0x7F {
            return self.wram[((bank as usize & 1) << 16) | offset];
        }
        if bank <= 0x3F || (0x80..=0xBF).contains(&bank) {
            if offset < 0x2000 {
                return self.wram[offset & 0x1FFF];
            }
            if offset < 0x6000 {
                if (0x2100..=0x213F).contains(&offset) {
                    return self.ppu.read(offset as u16, 0);
                }
                if (0x2140..=0x2143).contains(&offset) {
                    return self.apu.cpu_read(offset - 0x2140);
                }
                return 0;
            }
        }
        if let Some(spc7110) = self.spc7110.as_ref() {
            if Spc7110::in_expansion_window(address) {
                return spc7110.expansion_read(address);
            }
            if Spc7110::in_rom_window(address) {
                return spc7110.mcurom_read(Spc7110::reduce_rom(address), 0);
            }
            if let Some(index) = Spc7110::ram_index(address) {
                return spc7110.ram_read(index, 0);
            }
        }
        if let Some(sdd1) = self.sdd1.as_mut() {
            if Sdd1::in_io_window(address) {
                return sdd1.read_io(address, self.cart.rom());
            }
            if Sdd1::in_mcu_window(address) {
                return sdd1.mcu_read(address, self.cart.rom());
            }
        }
        if self.sa1.is_some() {
            let sa1 = self.sa1.as_mut().expect("SA-1 present");
            sa1.snes_mar = self.snes_mar;
            sa1.snes_refresh = self.snes_refresh;
            if Sa1::in_rom_window(address) {
                let rom = self.cart.rom();
                return sa1.read_cpu_rom(address, rom);
            }
            if Sa1::in_bwram_window(address) {
                let (_, sram) = self.cart.rom_and_sram_mut();
                return sa1.read_cpu_bwram(address, sram);
            }
        }
        if Obc1::window(address) {
            if let Some(obc1) = self.obc1.as_ref() {
                return obc1.read(self.cart.sram(), address);
            }
        }
        if let Some(msu1) = self.msu1.as_mut() {
            let low = bank <= 0x3F || (0x80..=0xBF).contains(&bank);
            if low && (0x2000..=0x2007).contains(&offset) {
                return msu1.read(offset as u32, 0);
            }
        }
        if SharpRtc::window(address) {
            if let Some(rtc) = self.sharp_rtc.as_mut() {
                return rtc.read(offset as u32, 0);
            }
        }
        if let Some(sufami) = self.sufami_turbo.as_ref() {
            if let Some((slot, is_rom, slot_offset)) = SufamiTurbo::window(address) {
                return match sufami.slots[slot].as_ref() {
                    Some(slot) if is_rom => slot.read_rom(slot_offset).unwrap_or(0),
                    Some(slot) => slot.read_ram(slot_offset).unwrap_or(0),
                    None => 0,
                };
            }
        }
        self.cart.read(address).unwrap_or(0)
    }

    fn write(&mut self, address: u32, value: u8) {
        let bank = (address >> 16) as u8;
        let offset = (address & 0xFFFF) as usize;
        if bank == 0x7E || bank == 0x7F {
            let index = ((bank as usize & 1) << 16) | offset;
            self.wram[index] = value;
            watch_wram(address, index, value);
            return;
        }
        if self.sa1.is_some() {
            // ares' HDMA writes use the full CPU bus, so the SA-1 routes the
            // same windows as `SnesBus::sa1_write`: I/O, I-RAM (with SIWP),
            // BWRAM, and ROM writes are ignored.
            let low = bank <= 0x3F || (0x80..=0xBF).contains(&bank);
            let sa1 = self.sa1.as_mut().expect("SA-1 present");
            sa1.snes_mar = address;
            sa1.snes_refresh = self.snes_refresh;
            if low && (0x2200..=0x23FF).contains(&offset) {
                let (rom, sram) = self.cart.rom_and_sram_mut();
                sa1.write_cpu_io(address, rom, sram, value);
                return;
            }
            if low && (0x3000..=0x37FF).contains(&offset) {
                sa1.write_cpu_iram(address, value);
                return;
            }
            if Sa1::in_bwram_window(address) {
                let (_, sram) = self.cart.rom_and_sram_mut();
                sa1.write_cpu_bwram(address, sram, value);
                return;
            }
            if Sa1::in_rom_window(address) {
                return;
            }
        }
        if bank <= 0x3F || (0x80..=0xBF).contains(&bank) {
            if offset < 0x2000 {
                self.wram[offset & 0x1FFF] = value;
                watch_wram(address, offset & 0x1FFF, value);
                return;
            }
            if offset < 0x6000 {
                if (0x2100..=0x213F).contains(&offset) {
                    self.ppu.write(offset as u16, value);
                } else if (0x2140..=0x2143).contains(&offset) {
                    if let Some(writes) = self.apu_peer_writes.as_deref_mut() {
                        writes.push_back((self.clock, (offset - 0x2140) as u8, value));
                    } else {
                        self.apu.cpu_write(offset - 0x2140, value);
                    }
                } else if (0x2180..=0x2183).contains(&offset) {
                    // HDMA can target WMDATA: the write goes through the same
                    // pointer the CPU uses, so the trail lands at WMADD.
                    match offset {
                        0x2180 => {
                            let index = (*self.wram_port & 0x1_FFFF) as usize;
                            self.wram[index] = value;
                            *self.wram_port = (*self.wram_port + 1) & 0x1_FFFF;
                        }
                        0x2181 => *self.wram_port = (*self.wram_port & 0x1_FF00) | u32::from(value),
                        0x2182 => {
                            *self.wram_port = (*self.wram_port & 0x1_00FF) | (u32::from(value) << 8)
                        }
                        0x2183 => {
                            *self.wram_port =
                                (*self.wram_port & 0x0_FFFF) | (u32::from(value & 0x01) << 16)
                        }
                        _ => {}
                    }
                }
                return;
            }
        }
        if let Some(msu1) = self.msu1.as_mut() {
            let low = bank <= 0x3F || (0x80..=0xBF).contains(&bank);
            if low && (0x2000..=0x2007).contains(&offset) {
                msu1.write(offset as u32, value);
                return;
            }
        }
        if SharpRtc::window(address) {
            if let Some(rtc) = self.sharp_rtc.as_mut() {
                rtc.write(offset as u32, value);
                return;
            }
        }
        if Obc1::window(address) {
            if let Some(obc1) = self.obc1.as_mut() {
                obc1.write(self.cart.sram_mut(), address, value);
                return;
            }
        }
        self.cart.write(address, value);
    }
}

impl DmaBus for HdmaBus<'_> {
    fn read_a(&mut self, address: u32) -> u8 {
        if !valid_dma_a(address) {
            return 0;
        }
        self.read(address)
    }

    fn write_a(&mut self, address: u32, value: u8) {
        if valid_dma_a(address) {
            self.write(address, value);
        }
    }

    fn read_b(&mut self, address: u8) -> u8 {
        self.read(0x2100 | u32::from(address))
    }

    fn write_b(&mut self, address: u8, value: u8) {
        self.write(0x2100 | u32::from(address), value);
    }
}

impl DmaBus for SnesBus<'_> {
    fn read_a(&mut self, address: u32) -> u8 {
        if !valid_dma_a(address) {
            return 0;
        }
        // ares' DMA reads pass the CPU's MDR; we do not model that here, so an
        // unmapped DMA source reads 0.
        self.read(address, 0)
    }

    fn write_a(&mut self, address: u32, value: u8) {
        if valid_dma_a(address) {
            self.write(address, value);
        }
    }

    fn read_b(&mut self, address: u8) -> u8 {
        self.read(0x2100 | u32::from(address), 0)
    }

    fn write_b(&mut self, address: u8, value: u8) {
        self.write(0x2100 | u32::from(address), value);
    }

    fn dma_registers(&mut self) -> Option<&mut Dma> {
        Some(&mut *self.dma)
    }
}

fn valid_dma_a(address: u32) -> bool {
    if (address & 0x40_FF00) == 0x2100 {
        return false;
    }
    if (address & 0x40_FE00) == 0x4000 {
        return false;
    }
    if (address & 0x40_FFE0) == 0x4200 {
        return false;
    }
    if (address & 0x40_FF80) == 0x4300 {
        return false;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rom::{Mapping, RomHeader};

    fn build_lorom(code: &[u8]) -> Vec<u8> {
        let mut rom = vec![0u8; 0x1_0000];
        let header = Mapping::LoRom.header_offset();
        rom[header..header + 8].copy_from_slice(b"TEST ROM");
        rom[header + 0x15] = 0x20;
        rom[header + 0x16] = 0x02;
        rom[header + 0x17] = 8;
        rom[header + 0x18] = 3;
        rom[header + 0x19] = 1;
        rom[header + 0x1A] = 1;
        rom[header + 0x3C..header + 0x3E].copy_from_slice(&0x8000u16.to_le_bytes());
        rom[0..code.len()].copy_from_slice(code);

        let mut checksum_source = rom.clone();
        checksum_source[header + 0x1C..header + 0x20].fill(0);
        let checksum = (checksum_source
            .iter()
            .map(|&byte| u32::from(byte))
            .sum::<u32>()
            & 0xFFFF) as u16;
        rom[header + 0x1C..header + 0x1E].copy_from_slice(&(!checksum).to_le_bytes());
        rom[header + 0x1E..header + 0x20].copy_from_slice(&checksum.to_le_bytes());
        rom
    }

    /// Build a minimal HiROM image with a selectable header.
    fn build_hirom(cartridge_type: u8, sram_code: u8, map_mode: u8) -> Vec<u8> {
        let mut rom = vec![0u8; 0x1_0000];
        let header = Mapping::HiRom.header_offset();
        let title = b"HIROM TEST";
        rom[header..header + title.len()].copy_from_slice(title);
        rom[header + 0x15] = map_mode;
        rom[header + 0x16] = cartridge_type;
        rom[header + 0x17] = 6; // 64 KiB
        rom[header + 0x18] = sram_code;
        rom[header + 0x19] = 1;
        rom[header + 0x1A] = 1;
        rom[header + 0x3C..header + 0x3E].copy_from_slice(&0x8000u16.to_le_bytes());

        let mut checksum_source = rom.clone();
        checksum_source[header + 0x1C..header + 0x20].fill(0);
        let checksum = (checksum_source
            .iter()
            .map(|&byte| u32::from(byte))
            .sum::<u32>()
            & 0xFFFF) as u16;
        rom[header + 0x1C..header + 0x1E].copy_from_slice(&(!checksum).to_le_bytes());
        rom[header + 0x1E..header + 0x20].copy_from_slice(&checksum.to_le_bytes());
        rom
    }

    /// Build a minimal BS-X image (1 MiB, map mode `$30`, type `$E5`).
    fn build_bsx() -> Vec<u8> {
        let mut rom = vec![0u8; 0x10_0000];
        let header = Mapping::LoRom.header_offset();
        rom[header..header + 16].copy_from_slice(b"Satellaview BS-X");
        rom[header + 0x15] = 0x30;
        rom[header + 0x16] = 0xE5;
        rom[header + 0x17] = 0x0A;
        rom[header + 0x18] = 0x05;
        rom[header + 0x19] = 1;
        rom[header + 0x1A] = 1;
        rom[header + 0x3C..header + 0x3E].copy_from_slice(&0x8000u16.to_le_bytes());
        let mut checksum_source = rom.clone();
        checksum_source[header + 0x1C..header + 0x20].fill(0);
        let checksum = (checksum_source
            .iter()
            .map(|&byte| u32::from(byte))
            .sum::<u32>()
            & 0xFFFF) as u16;
        rom[header + 0x1C..header + 0x1E].copy_from_slice(&(!checksum).to_le_bytes());
        rom[header + 0x1E..header + 0x20].copy_from_slice(&checksum.to_le_bytes());
        rom
    }

    #[test]
    fn bsx_pack_is_reachable_from_the_cpu_bus() {
        let cart = Cartridge::from_bytes(&build_bsx()).expect("valid BS-X");
        assert!(cart.header().is_bsx());
        let mut snes = Snes::new(cart);
        assert!(snes.bsx.is_some(), "BS-X controller instantiated");

        // With the reset MCC state (HiROM, r09=1) the pack owns `$c0-$ff`.
        assert_eq!(snes.read(0xC0_0000, 0x00), 0x00, "no pack: open bus");

        let mut pak = vec![0u8; 0x10_0000];
        pak[0] = 0xA5;
        pak[0x1234] = 0x5A;
        snes.load_bsx_pack(pak);
        assert!(snes.bsx.as_ref().expect("BS-X").has_pack());
        assert_eq!(snes.read(0xC0_0000, 0x00), 0xA5);
        assert_eq!(snes.read(0xC0_1234, 0x00), 0x5A);

        // The BIOS itself is still reachable in its LoROM window.
        assert_eq!(
            snes.read(0x00_8000, 0x00),
            snes.bsx.as_ref().unwrap().bios()[0]
        );
    }

    fn cartridge(code: &[u8]) -> Cartridge {
        Cartridge::from_bytes(&build_lorom(code)).expect("valid LoROM")
    }

    const IPL: [u8; 64] = [
        0xCD, 0xEF, 0xBD, 0xE8, 0x00, 0xC6, 0x1D, 0xD0, 0xFC, 0x8F, 0xAA, 0xF4, 0x8F, 0xBB, 0xF5,
        0x78, 0xCC, 0xF4, 0xD0, 0xFB, 0x2F, 0x19, 0xEB, 0xF4, 0xD0, 0xFC, 0x7E, 0xF4, 0xD0, 0x0B,
        0xE4, 0xF5, 0xCB, 0xF4, 0xD7, 0x00, 0xFC, 0xD0, 0xF3, 0xAB, 0x01, 0x10, 0xEF, 0x7E, 0xF4,
        0x10, 0xEB, 0xBA, 0xF6, 0xDA, 0x00, 0xBA, 0xF4, 0xC4, 0xF4, 0xDD, 0x5D, 0xD0, 0xDB, 0x1F,
        0x00, 0x00, 0xC0, 0xFF,
    ];

    #[test]
    fn ca_drive_advances_the_engine_to_the_clock() {
        let mut system = Snes::new(cartridge(&[0xDB]));
        system.install_ca(IPL);
        system.clock = 200_000;
        system.ca_drive();
        let engine = system.ca().expect("ca").engine();
        assert!(engine.smp_clock() > 0, "SMP must run");
        assert!(engine.cpu_clock() > 0, "CPU clock must be published");
    }

    #[test]
    fn install_ca_runs_the_ipl_boot() {
        let mut system = Snes::new(cartridge(&[0xDB]));
        system.install_ca(IPL);
        assert!(system.ca().is_some());
        let ca = system.ca_mut().expect("ca installed");
        for _ in 0..5000 {
            ca.set_cpu_clock(0);
            let _ = ca.poll();
            if ca.engine().cpu_port(0) == 0xAA && ca.engine().cpu_port(1) == 0xBB {
                break;
            }
        }
        let engine = system.ca().expect("ca").engine();
        assert_eq!(engine.cpu_port(0), 0xAA, "IPL must write $AA to $F4 view");
        assert_eq!(engine.cpu_port(1), 0xBB, "IPL must write $BB to $F5 view");
        assert!(system.ca().unwrap().engine().smp_clock() > 0);
    }

    #[test]
    fn decodes_header_and_maps_wram() {
        let mut system = Snes::new(cartridge(&[0xDB]));
        assert_eq!(system.cart.header().mapping, Mapping::LoRom);
        assert_eq!(system.cart.header().title, "TEST ROM");
        assert_eq!(system.cart.header().reset_vector, 0x8000);
        system.wram_mut()[0x1234] = 0x5A;
        assert_eq!(system.wram()[0x1234], 0x5A);
        // Bank $7F is a different 64 KiB and keeps the power-on pattern.
        let bank7f = system.wram()[0x1_1234];

        let mut bus = SnesBus {
            wram: &mut system.wram,
            cart: &mut system.cart,
            bsx: &mut system.bsx,
            st018: &mut system.st018,
            gsu: &mut system.gsu,
            dsp1: &mut system.dsp1,
            cx4: &mut system.cx4,
            sdd1: &mut system.sdd1,
            sa1: &mut system.sa1,
            spc7110: &mut system.spc7110,
            obc1: &mut system.obc1,
            msu1: &mut system.msu1,
            sharp_rtc: &mut system.sharp_rtc,
            sufami_turbo: &mut system.sufami_turbo,
            snes_mar: &mut system.snes_mar,
            clock: 0,
            snes_refresh: system.refresh_active,
            apu: &mut system.apu,
            ppu: &mut system.ppu,
            ppu_hcounter: &system.ppu_hcounter,
            ppu_hcounter_line: &system.ppu_hcounter_line,
            dma: &mut system.dma,
            io: &mut system.io,
            nmi_enable: &mut system.nmi_enable,
            nmi_flag: &mut system.nmi_flag,
            nmi_line: &mut system.nmi_line,
            nmi_hold: &mut system.nmi_hold,
            nmi_lock: &mut system.nmi_lock,
            fast_rom: &mut system.fast_rom,
            wram_port: &mut system.wram_port,
            vblank: false,
            hblank: false,
        };
        assert_eq!(bus.read(0x001234, 0), 0x5A);
        assert_eq!(bus.read(0x801234, 0), 0x5A);
        assert_eq!(bus.read(0x7E1234, 0), 0x5A);
        assert_eq!(bus.read(0x7F1234, 0), bank7f);
    }

    #[test]
    fn obc1_maps_its_ram_and_register_indirection() {
        let mut image = build_lorom(&[0xDB]);
        let header = Mapping::LoRom.header_offset();
        image[header + 0x16] = 0x25; // cartridge type: OBC1 board
        image[header + 0x18] = 3; // 8 KiB save RAM
        let cart = Cartridge::from_bytes(&image).expect("valid OBC1 LoROM");
        assert!(cart.header().has_obc1());
        assert_eq!(cart.sram().len(), 0x2000);

        let mut system = Snes::new(cart);
        assert!(system.obc1.is_some());
        {
            let mut bus = system.bus();
            // `$1FF6` selects the object and the packed-bit shift; `$1FF0`
            // then reaches that object's first byte through `$7FF0`.
            bus.write(0x00_7FF6, 0x03);
            bus.write(0x00_7FF0, 0x12);
            assert_eq!(bus.read(0x00_7FF0, 0), 0x12);
            assert_eq!(bus.read(0x80_7FF0, 0), 0x12);
            assert_eq!(bus.read(0x00_7FF6, 0), 0x03);
            // The same 8 KiB is the battery-backed save RAM at `$70:6000`.
            assert_eq!(bus.read(0x70_6000, 0), 0xFF);
            bus.write(0x70_6000, 0x77);
            assert_eq!(bus.read(0x71_E000, 0), 0x77);
        }
        assert_eq!(system.cart.sram()[0], 0x77);
    }

    #[test]
    fn hirom_sram_window_reaches_the_cartridge() {
        let cart = Cartridge::from_bytes(&build_hirom(0x02, 3, 0x21)).expect("valid HiROM");
        assert_eq!(cart.header().mapping, Mapping::HiRom);
        assert_eq!(cart.sram().len(), 0x2000);

        let mut system = Snes::new(cart);
        {
            let mut bus = system.bus();
            // Blank battery-backed SRAM powers up as $FF, not open bus.
            assert_eq!(bus.read(0x30_6001, 0x00), 0xFF);
            bus.write(0x30_6001, 0xA5);
            assert_eq!(bus.read(0x30_6001, 0x00), 0xA5);
            // The window mirrors through the fast bank $A0 and every bank in
            // $20-$3F.
            assert_eq!(bus.read(0xA0_6001, 0x00), 0xA5);
            bus.write(0xA0_6001, 0x5A);
            assert_eq!(bus.read(0x30_6001, 0x00), 0x5A);
            bus.write(0x37_6001, 0x3C);
            assert_eq!(bus.read(0xA7_6001, 0x00), 0x3C);
            // Offset within the 8 KiB window is `offset & 0x1FFF`: $6000 and
            // $7FFF are SRAM, while $8000 is ROM.
            bus.write(0x30_6000, 0x11);
            assert_eq!(bus.read(0x20_6000, 0x00), 0x11);
            assert_eq!(bus.read(0x30_8000, 0x00), 0x00);
            bus.write(0x30_7FFF, 0x22);
            assert_eq!(bus.read(0x30_7FFF, 0x00), 0x22);
        }
        assert_eq!(system.cart.sram()[0x0000], 0x11);
        assert_eq!(system.cart.sram()[0x0001], 0x3C);
        assert_eq!(system.cart.sram()[0x1FFF], 0x22);
    }

    #[test]
    fn hirom_without_sram_and_lorom_sram_windows_are_unchanged() {
        // A HiROM cartridge with no SRAM keeps the $6000-$7FFF window on the
        // open bus, and writes there are dropped.
        let plain = Cartridge::from_bytes(&build_hirom(0x02, 0, 0x21)).expect("valid HiROM");
        assert!(plain.sram().is_empty());
        let mut system = Snes::new(plain);
        {
            let mut bus = system.bus();
            assert_eq!(bus.read(0x30_6001, 0x42), 0x42);
            bus.write(0x30_6001, 0xA5);
            assert_eq!(bus.read(0x30_6001, 0x00), 0x00);
        }
        assert!(system.cart.sram().is_empty());

        // LoROM save RAM still lives at $70-$7D:$0000-$7FFF; the same
        // $6000-$7FFF offset in bank $20 is not cartridge space.
        let mut system = Snes::new(cartridge(&[0xDB]));
        {
            let mut bus = system.bus();
            assert_eq!(bus.read(0x70_6000, 0x00), 0xFF);
            bus.write(0x70_6000, 0x77);
            assert_eq!(bus.read(0x70_6000, 0x00), 0x77);
            assert_eq!(bus.read(0x20_6001, 0x42), 0x42);
            bus.write(0x20_6001, 0xA5);
            assert_eq!(bus.read(0x70_6001, 0x00), 0xFF);
        }
        assert_eq!(system.cart.sram()[0], 0x77);
    }

    #[test]
    fn msu1_registers_and_audio_run_through_the_bus() {
        let mut system = Snes::new(cartridge(&[0xDB]));
        system.set_msu1_data(vec![0x11, 0x22, 0x33, 0x44]);
        let mut pcm = b"MSU1".to_vec();
        pcm.extend_from_slice(&0u32.to_le_bytes());
        pcm.extend_from_slice(&1000i16.to_le_bytes());
        pcm.extend_from_slice(&(-1000i16).to_le_bytes());
        system.set_msu1_track(1, pcm);

        {
            let mut bus = system.bus();
            assert_eq!(bus.read(0x00_2000, 0) & 0x07, 0x02);
            assert_eq!(bus.read(0x00_2001, 0), 0x11);
            assert_eq!(bus.read(0x80_2001, 0), 0x22);
            assert_eq!(bus.read(0x00_2002, 0), b'S');
            bus.write(0x00_2004, 1);
            bus.write(0x00_2005, 0);
            bus.write(0x00_2006, 255);
            bus.write(0x00_2007, 1);
            assert_ne!(bus.read(0x00_2000, 0) & 0x10, 0);
        }

        // The S-DSP powers up muted (ares `MainVol { mute = 1 }`), and MSU1
        // output follows that mute flag; clear `$6C` as a sound driver does.
        system.apu.dsp_mut().write(0x6C, 0x00);
        // One 44.1 kHz sample is one master-clock period / 44,100 clocks.
        let clocks = (system.region().master_clock() / 44_100) as u32 + 1;
        system.advance_peripherals(clocks);
        let samples = system.drain_msu1_samples();
        assert!(!samples.is_empty());
        assert_eq!(samples[0], (1000, -1000));
    }

    #[test]
    fn sharp_rtc_maps_and_ticks_through_the_bus() {
        let mut image = build_lorom(&[0xDB]);
        let header = Mapping::LoRom.header_offset();
        image[header + 0x16] = 0x55; // Sharp S-RTC board (type high nibble $5)
        image[header + 0x18] = 5;
        let cart = Cartridge::from_bytes(&image).expect("valid Sharp RTC LoROM");
        assert!(cart.header().has_sharp_rtc());

        let mut system = Snes::new(cart);
        system.set_sharp_rtc_time(946_775_145); // 2000-01-02 01:05:45
        assert_eq!(system.sharp_rtc_calendar(), Some((45, 5, 1, 2, 1, 2000, 0)));
        {
            let mut bus = system.bus();
            bus.write(0x00_2801, 0x0D);
            assert_eq!(bus.read(0x00_2800, 0), 15);
            for value in [5, 4, 5, 0, 1, 0, 2, 0, 1, 0, 0, 10, 0] {
                assert_eq!(bus.read(0x80_2800, 0), value);
            }
            assert_eq!(bus.read(0x00_2800, 0), 15);
        }

        // One second of master clocks advances the calendar by one second.
        // Advance in small slices: a single second exceeds the PPU's u32 dot
        // budget.
        let den = system.region().master_clock() as u32;
        let slice = 1000;
        for _ in 0..den / slice {
            system.advance_peripherals(slice);
        }
        system.advance_peripherals(den % slice);
        assert_eq!(system.sharp_rtc_calendar(), Some((46, 5, 1, 2, 1, 2000, 0)));
    }

    #[test]
    fn sufami_turbo_slots_map_and_survive_a_state_restore() {
        let mut image = build_lorom(&[0xDB]);
        image[..14].copy_from_slice(crate::sufamiturbo::SUFAMI_TURBO_SIGNATURE);
        let cart = Cartridge::from_bytes(&image).expect("valid Sufami Turbo LoROM");
        assert!(cart.is_sufami_turbo());

        let mut rom_a = vec![0u8; 0x1_0000];
        rom_a[0] = 0xA0;
        rom_a[0x8000] = 0xA1;
        rom_a[0xFFFF] = 0xA2;
        let mut rom_b = vec![0u8; 0x2_0000];
        rom_b[0] = 0xB0;
        rom_b[0x1_0000] = 0xB1;

        let mut system = Snes::new(cart);
        assert!(system.has_sufami_turbo());
        assert!(system.set_sufami_turbo_slot(0, rom_a.clone(), vec![0u8; 8]));
        assert!(system.set_sufami_turbo_slot(1, rom_b.clone(), vec![0u8; 8]));
        {
            let mut bus = system.bus();
            // Slot A ROM folds its 32 KiB window: $20 -> 0, $21 -> $8000.
            assert_eq!(bus.read(0x20_8000, 0), 0xA0);
            assert_eq!(bus.read(0x21_8000, 0), 0xA1);
            assert_eq!(bus.read(0x3F_FFFF, 0), 0xA2);
            // Slot B ROM is linear from $40:0000.
            assert_eq!(bus.read(0x40_0000, 0), 0xB0);
            assert_eq!(bus.read(0x41_0000, 0), 0xB1);
            bus.write(0x60_0000, 0x5A);
            assert_eq!(bus.read(0x60_0000, 0), 0x5A);
            bus.write(0x70_0001, 0xA5);
            assert_eq!(bus.read(0x70_0001, 0), 0xA5);
            // Mask-ROM writes are ignored.
            bus.write(0x20_8000, 0xFF);
            assert_eq!(bus.read(0x20_8000, 0), 0xA0);
        }

        let state = system.save_state();
        let mut fresh = Snes::new(Cartridge::from_bytes(&image).expect("valid copy"));
        assert!(fresh.set_sufami_turbo_slot(0, rom_a, vec![0u8; 8]));
        assert!(fresh.set_sufami_turbo_slot(1, rom_b, vec![0u8; 8]));
        fresh.load_state(&state).expect("load state");
        let mut bus = fresh.bus();
        assert_eq!(bus.read(0x60_0000, 0), 0x5A);
        assert_eq!(bus.read(0x70_0001, 0), 0xA5);
        // The host-attached slot ROMs are preserved across the restore.
        assert_eq!(bus.read(0x20_8000, 0), 0xA0);
    }

    #[test]
    fn reset_costs_the_ares_186_master_clocks() {
        // ares `CPU::main`: `status.resetPending` → `step(132)`, then the
        // emulation-mode interrupt sequence; the first fetch is at H=186.
        let mut system = Snes::new(cartridge(&[0xDB]));
        let cost = system.reset();
        assert_eq!(cost, 186);
        assert_eq!(system.clock, 186);
        assert_eq!(system.cpu.cycles, 186);
    }

    #[test]
    fn unmapped_reads_return_the_open_bus_mdr() {
        // ares maps unmapped addresses to `[](n24, n8 data) { return data; }`,
        // where `data` is the CPU's memory data register.
        let mut system = Snes::new(cartridge(&[0xDB]));
        // Work RAM powers up with ares' structured pattern, so compare against
        // the stored byte rather than assuming zero.
        let wram_1234 = system.wram()[0x1234];
        let mut bus = SnesBus {
            wram: &mut system.wram,
            cart: &mut system.cart,
            bsx: &mut system.bsx,
            st018: &mut system.st018,
            gsu: &mut system.gsu,
            dsp1: &mut system.dsp1,
            cx4: &mut system.cx4,
            sdd1: &mut system.sdd1,
            sa1: &mut system.sa1,
            spc7110: &mut system.spc7110,
            obc1: &mut system.obc1,
            msu1: &mut system.msu1,
            sharp_rtc: &mut system.sharp_rtc,
            sufami_turbo: &mut system.sufami_turbo,
            snes_mar: &mut system.snes_mar,
            clock: 0,
            snes_refresh: system.refresh_active,
            apu: &mut system.apu,
            ppu: &mut system.ppu,
            ppu_hcounter: &system.ppu_hcounter,
            ppu_hcounter_line: &system.ppu_hcounter_line,
            dma: &mut system.dma,
            io: &mut system.io,
            nmi_enable: &mut system.nmi_enable,
            nmi_flag: &mut system.nmi_flag,
            nmi_line: &mut system.nmi_line,
            nmi_hold: &mut system.nmi_hold,
            nmi_lock: &mut system.nmi_lock,
            fast_rom: &mut system.fast_rom,
            wram_port: &mut system.wram_port,
            vblank: false,
            hblank: false,
        };
        // $00:4000-$43FF is unmapped for reads ($4200 is write-only), as is
        // $00:5000 and the unused part of the I/O page.
        assert_eq!(bus.read(0x004000, 0x5A), 0x5A);
        assert_eq!(bus.read(0x004200, 0xA5), 0xA5);
        assert_eq!(bus.read(0x005000, 0x3C), 0x3C);
        // Mapped reads still return their own value and do not leak the MDR.
        assert_eq!(bus.read(0x001234, 0x5A), wram_1234);

        // A LoROM cart with no populated SRAM leaves the $70-$7D low window
        // unmapped; ares returns open bus there too (Hameln boot probe reads
        // $70:0000/$70:0002).
        let mut rom = build_lorom(&[0xDB]);
        rom[Mapping::LoRom.header_offset() + 0x18] = 0; // no SRAM
        let mut system = Snes::new(Cartridge::from_bytes(&rom).expect("valid LoROM"));
        let mut bus = system.bus();
        assert_eq!(bus.read(0x700000, 0x5A), 0x5A);
        assert_eq!(bus.read(0x700002, 0x3C), 0x3C);
    }

    #[test]
    fn io_status_reads_keep_open_bus_bits() {
        // ares `CPU::readCPU` writes only the defined bits of $4210/$4211/$4212
        // and leaves the rest from the MDR (open bus).
        let mut system = Snes::new(cartridge(&[0xDB]));
        let mut bus = SnesBus {
            wram: &mut system.wram,
            cart: &mut system.cart,
            bsx: &mut system.bsx,
            st018: &mut system.st018,
            gsu: &mut system.gsu,
            dsp1: &mut system.dsp1,
            cx4: &mut system.cx4,
            sdd1: &mut system.sdd1,
            sa1: &mut system.sa1,
            spc7110: &mut system.spc7110,
            obc1: &mut system.obc1,
            msu1: &mut system.msu1,
            sharp_rtc: &mut system.sharp_rtc,
            sufami_turbo: &mut system.sufami_turbo,
            snes_mar: &mut system.snes_mar,
            clock: 0,
            snes_refresh: system.refresh_active,
            apu: &mut system.apu,
            ppu: &mut system.ppu,
            ppu_hcounter: &system.ppu_hcounter,
            ppu_hcounter_line: &system.ppu_hcounter_line,
            dma: &mut system.dma,
            io: &mut system.io,
            nmi_enable: &mut system.nmi_enable,
            nmi_flag: &mut system.nmi_flag,
            nmi_line: &mut system.nmi_line,
            nmi_hold: &mut system.nmi_hold,
            nmi_lock: &mut system.nmi_lock,
            fast_rom: &mut system.fast_rom,
            wram_port: &mut system.wram_port,
            vblank: false,
            hblank: false,
        };
        // $4210: bits 4-6 open bus, bits 0-3 = version 2, bit 7 = NMI flag.
        assert_eq!(bus.read(0x004210, 0x70), 0x72);
        // $4211: bits 0-6 open bus, bit 7 = TIMEUP.
        assert_eq!(bus.read(0x004211, 0x7F), 0x7F);
        // $4212: bits 1-5 open bus; vblank/hblank/busy are all false here.
        assert_eq!(bus.read(0x004212, 0x3E), 0x3E);
    }

    #[test]
    fn region_follows_the_header_country() {
        let mut rom = build_lorom(&[0xDB]);
        let header = Mapping::LoRom.header_offset();
        rom[header + 0x19] = 0x02; // Europe
        let system = Snes::new(Cartridge::from_bytes(&rom).expect("valid LoROM"));
        assert_eq!(system.region(), crate::rom::Region::Pal);
        assert!(system.ppu.region().is_pal());

        rom[header + 0x19] = 0x01; // USA / Canada
        let system = Snes::new(Cartridge::from_bytes(&rom).expect("valid LoROM"));
        assert_eq!(system.region(), crate::rom::Region::Ntsc);
        assert!(!system.ppu.region().is_pal());
    }

    #[test]
    fn pal_frame_advances_312_scanlines() {
        let mut rom = build_lorom(&[0xDB]);
        let header = Mapping::LoRom.header_offset();
        rom[header + 0x19] = 0x02; // Europe
        let mut system = Snes::new(Cartridge::from_bytes(&rom).expect("valid LoROM"));
        system.reset();
        // Tick dots directly (one dot = four master clocks). A non-interlaced
        // PAL frame is 312 lines of 341 dots. The reset already advanced the
        // PPU by the ares H=186 reset phase, so measure the interval between
        // the first and second line-0 wraps rather than the total from reset.
        let mut frame_dots = 0u32;
        let mut wraps = 0u32;
        let mut last = system.ppu.line();
        for _ in 0..400_000 {
            system.ppu.tick();
            if wraps >= 1 {
                frame_dots += 1;
            }
            if system.ppu.line() < last {
                wraps += 1;
                if wraps == 2 {
                    break;
                }
            }
            last = system.ppu.line();
        }
        assert_eq!(wraps, 2);
        assert_eq!(frame_dots, 312 * 341);
    }

    #[test]
    fn save_state_round_trips_and_continues_identically() {
        // JMP $8000: keeps the CPU busy so the peripherals advance too.
        let code = [0x4Cu8, 0x00, 0x80];
        let mut system = Snes::new(cartridge(&code));
        system.reset();

        // Touch every subsystem before saving.
        system.ppu.write(0x2100, 0x0F); // display on
        system.ppu.write(0x2105, 0x01); // mode 1
        system.ppu.write(0x2107, 0x04);
        system.ppu.write(0x210B, 0x00);
        system.ppu.write(0x2121, 0x02);
        system.ppu.write(0x2122, 0x1F);
        system.ppu.write(0x2122, 0x00);
        system.ppu.write(0x2115, 0x80); // VRAM increment after the high byte
        system.ppu.write(0x2116, 0x00);
        system.ppu.write(0x2117, 0x00);
        system.ppu.write(0x2118, 0x34);
        system.ppu.write(0x2119, 0x12);
        system.ppu.write(0x2102, 0x00);
        system.ppu.write(0x2103, 0x00);
        for byte in [0x00, 0x10, 0x01, 0x20] {
            system.ppu.write(0x2104, byte);
        }
        system.apu.cpu_write(0, 0x11);
        system.apu.cpu_write(1, 0x22);
        system.set_joypad(0, crate::io::button::A | crate::io::button::START);
        system.write(0x42_07, 50); // HTIMEL
        system.write(0x42_09, 100); // VTIMEL
        system.write(0x42_00, 0x30); // H+V IRQ
        system.cart.sram_mut()[0] = 0x5A;
        system.wram_mut()[0x1234] = 0xA5;

        system.run_cycles(120_000, 200_000);

        let saved = system.save_state();
        let snapshot = system.snapshot();

        let mut restored = Snes::new(cartridge(&code));
        restored.reset();
        restored.load_state(&saved).expect("load state");
        assert_eq!(restored.snapshot(), snapshot);
        // `Snes` compares the whole machine, including cartridge SRAM.
        assert_eq!(restored, system);

        // The restored machine must evolve exactly like the original.
        system.run_cycles(40_000, 200_000);
        restored.run_cycles(40_000, 200_000);
        assert_eq!(restored.snapshot(), system.snapshot());
    }

    #[test]
    fn power_on_apu_pattern_survives_a_save_state() {
        // ares randomises APU RAM and the S-DSP register file at power-on and
        // `DSP::power(reset = true)` keeps them. A state saved before the
        // driver has touched them must restore the same bytes.
        let code = [0x4Cu8, 0x00, 0x80];
        let mut system = Snes::new(cartridge(&code));
        system.reset();
        assert!(
            system.apu.ram().iter().any(|&byte| byte != 0),
            "APU RAM was not power-on filled"
        );
        assert!(
            system.apu.dsp().registers.iter().any(|&byte| byte != 0),
            "DSP register file was not power-on filled"
        );
        let ram = system.apu.ram().to_vec();
        let registers = system.apu.dsp().registers;
        let saved = system.save_state();

        let mut restored = Snes::new(cartridge(&code));
        restored.reset();
        restored.load_state(&saved).expect("load state");
        assert_eq!(restored.apu.ram(), &ram[..]);
        assert_eq!(restored.apu.dsp().registers, registers);
    }

    fn superfx_cartridge(code: &[u8]) -> Cartridge {
        let mut rom = build_lorom(code);
        let header = Mapping::LoRom.header_offset();
        rom[header + 0x16] = 0x14; // SuperFX + RAM + battery
        Cartridge::from_bytes(&rom).expect("valid SuperFX LoROM")
    }

    #[test]
    fn superfx_cartridges_expose_io_and_work_ram() {
        let mut system = Snes::new(superfx_cartridge(&[0x4C, 0x00, 0x80]));
        assert!(system.gsu.is_some());
        // The 32 KiB work RAM is visible at $70-$71 and at $6000-$7FFF.
        system.write(0x70_0000, 0xA5);
        assert_eq!(system.read(0x70_0000, 0), 0xA5);
        assert_eq!(system.read(0x00_6000, 0), 0xA5);
        // Registers are visible at $3000-$301F.
        system.write(0x00_3002, 0x34);
        system.write(0x00_3003, 0x12);
        assert_eq!(system.read(0x00_3002, 0), 0x34);
        assert_eq!(system.read(0x00_3003, 0), 0x12);
        // The G flag is clear before the CPU starts it.
        assert_eq!(system.read(0x00_3030, 0) & 0x20, 0);
    }

    /// Put the GSU into its STOP state with CFGR IRQ enabled, raising the
    /// coprocessor IRQ line (ares `SuperFX::stop`: `cpu.irq(1)`).
    fn power_on_superfx_and_raise_irq(system: &mut Snes) {
        let rom = system.cart.rom().to_vec();
        let gsu = system.gsu.as_mut().expect("SuperFX");
        gsu.write_io(0x3034, 0x00); // PBR = 0
        gsu.write_io(0x3037, 0x00); // CFGR: IRQ enabled
        gsu.write_io(0x303A, 0x18); // RON | RAN
        gsu.write_io(0x3039, 0x01); // fast clock
        gsu.write_io(0x301E, 0x00);
        gsu.write_io(0x301F, 0x81); // PC = $8100, G = 1
        for _ in 0..16 {
            gsu.run_one(&rom);
            if gsu.irq_line {
                break;
            }
        }
        assert!(gsu.irq_line, "GSU STOP must assert its IRQ line");
    }

    fn superfx_irq_cartridge(code: &[u8]) -> Cartridge {
        let mut bytes = code.to_vec();
        bytes.resize(0x100, 0xEA);
        bytes.push(0x00); // STOP at $8100
        let mut cart = superfx_cartridge(&bytes);
        // Native IRQ vector ($FFEE) -> $9000.
        cart.rom_mut()[0x7FEE] = 0x00;
        cart.rom_mut()[0x7FEF] = 0x90;
        cart
    }

    #[test]
    fn coprocessor_irq_acknowledged_while_masked_does_not_dispatch_after_cli() {
        // ares `irqTest()` samples the coprocessor IRQ level at `lastCycle`
        // only; an IRQ acknowledged while I is set must not be captured into
        // a pending request that a later CLI services.
        // CLC; XCE; SEI; LDA $3031 (ack GSU); CLI; NOP; JMP $8008
        let mut system = Snes::new(superfx_irq_cartridge(&[
            0x18, 0xFB, 0x78, 0xAD, 0x31, 0x30, 0x58, 0xEA, 0x4C, 0x08, 0x80,
        ]));
        system.reset();
        assert!(system.cpu.flags.irq_disable, "reset sets I");
        power_on_superfx_and_raise_irq(&mut system);
        system.step(); // CLC
        system.step(); // XCE -> native mode
        assert!(!system.cpu.emulation);
        system.step(); // SEI
        assert_eq!(system.cpu.pc, 0x8003);
        system.step(); // LDA $3031: software acknowledges the GSU source
        assert_eq!(system.cpu.pc, 0x8006);
        assert!(
            !system.gsu.as_ref().expect("SuperFX").irq_line,
            "reading $3031 clears the GSU IRQ source"
        );
        system.step(); // CLI at $8006 sets I clear
        assert_eq!(system.cpu.pc, 0x8007);
        assert!(!system.cpu.flags.irq_disable);
        system.step(); // NOP at $8007 must run; no spurious dispatch
        assert_eq!(
            system.cpu.pc, 0x8008,
            "an acknowledged IRQ must not dispatch after CLI"
        );
        assert_eq!(system.cpu.irq_services, 0);
    }

    #[test]
    fn coprocessor_irq_unmasked_dispatches_from_the_last_cycle_sample() {
        // CLC; XCE; CLI; NOP; NOP: the still-asserted GSU IRQ is sampled at
        // the NOP's lastCycle and dispatched at the following boundary.
        let mut system = Snes::new(superfx_irq_cartridge(&[0x18, 0xFB, 0x58, 0xEA, 0xEA]));
        system.reset();
        power_on_superfx_and_raise_irq(&mut system);
        system.step(); // CLC
        system.step(); // XCE -> native mode
        system.step(); // CLI: I set at its lastCycle, so no latch yet
        assert!(!system.cpu.flags.irq_disable);
        assert_eq!(system.cpu.irq_services, 0);
        system.step(); // NOP: lastCycle samples the GSU IRQ level
        system.step(); // dispatch
        assert_eq!(system.cpu.irq_services, 1);
        assert_eq!(system.cpu.pc, 0x9000);
        assert!(system.cpu.flags.irq_disable);
    }

    #[test]
    fn save_state_round_trips_a_superfx_machine() {
        let mut system = Snes::new(superfx_cartridge(&[0x4C, 0x00, 0x80]));
        system.reset();
        system.write(0x70_0000, 0x5A);
        system.write(0x00_3002, 0x34);
        system.write(0x00_3003, 0x12);
        system.run_cycles(50_000, 200_000);
        let saved = system.save_state();

        let mut restored = Snes::new(superfx_cartridge(&[0x4C, 0x00, 0x80]));
        restored.reset();
        restored.load_state(&saved).expect("load SuperFX state");
        assert_eq!(restored, system);
    }

    #[test]
    fn save_state_continues_a_running_superfx_identically() {
        // S-CPU: JMP $8000. GSU program at $8100: many INC r0, then STOP.
        let mut code = vec![0x4C, 0x00, 0x80];
        code.resize(0x100, 0xEA);
        code.extend(std::iter::repeat_n(0xD0u8, 4000)); // INC r0
        code.push(0x00); // STOP
        let mut system = Snes::new(superfx_cartridge(&code));
        system.reset();
        {
            let gsu = system.gsu.as_mut().expect("SuperFX");
            gsu.write_io(0x3034, 0x00); // PBR
            gsu.write_io(0x303A, 0x18); // RON | RAN
            gsu.write_io(0x3039, 0x01); // fast clock
            gsu.write_io(0x301E, 0x00);
            gsu.write_io(0x301F, 0x81); // PC = $8100, G = 1
        }
        system.run_cycles(20_000, 200_000);
        let saved = system.save_state();

        let mut restored = Snes::new(superfx_cartridge(&code));
        restored.reset();
        restored.load_state(&saved).expect("load SuperFX state");
        assert_eq!(restored, system);

        // Both machines must continue the GSU program identically.
        system.run_cycles(80_000, 400_000);
        restored.run_cycles(80_000, 400_000);
        assert_eq!(restored.snapshot(), system.snapshot());
    }

    #[test]
    fn dsp1_firmware_attaches_ports_and_round_trips() {
        let mut rom = build_lorom(&[0x4C, 0x00, 0x80]);
        let header = Mapping::LoRom.header_offset();
        rom[header + 0x16] = 0x03; // ROM + coprocessor
        let firmware = vec![0u8; 8192];

        let cartridge = Cartridge::from_bytes(&rom).expect("valid LoROM");
        let mut system = Snes::new(cartridge);
        system.set_dsp1_firmware(&firmware).expect("DSP-1 firmware");
        assert!(system.dsp1.is_some());
        // LoROM <= 1 MiB: DR at $30-$3F:$8000-$BFFF, SR at $C000-$FFFF.
        system.write(0x30_8000, 0x34);
        system.write(0x30_8000, 0x12);
        assert_eq!(system.dsp1.as_ref().unwrap().regs.dr, 0x1234);
        // Reading SR must be routed to the status register, not ROM.
        let status = system.read(0x30_C000, 0);
        assert_eq!(status, 0x00);

        system.run_cycles(20_000, 200_000);
        let saved = system.save_state();

        let mut restored = Snes::new(Cartridge::from_bytes(&rom).expect("valid LoROM"));
        restored
            .set_dsp1_firmware(&firmware)
            .expect("DSP-1 firmware");
        restored.reset();
        restored.load_state(&saved).expect("load DSP-1 state");
        assert_eq!(restored, system);
    }

    fn cx4_cartridge(code: &[u8]) -> Cartridge {
        let mut rom = build_lorom(code);
        let header = Mapping::LoRom.header_offset();
        rom[header + 0x16] = 0xF3; // CX4 (Hitachi) coprocessor
        Cartridge::from_bytes(&rom).expect("valid CX4 LoROM")
    }

    fn cx4_firmware() -> Vec<u8> {
        let mut bytes = vec![0u8; 1024 * 3];
        // Data-ROM word 0 = 0x123456.
        bytes[0] = 0x56;
        bytes[1] = 0x34;
        bytes[2] = 0x12;
        bytes
    }

    #[test]
    fn cx4_header_and_windows_are_wired() {
        let mut system = Snes::new(cx4_cartridge(&[0x4C, 0x00, 0x80]));
        assert!(system.cart.header().has_cx4());
        assert!(system.cx4.is_none());

        system
            .set_cx4_firmware(&cx4_firmware())
            .expect("CX4 firmware");
        assert!(system.cx4.is_some());

        // GPR window: $7F80-$7F82 is register 0.
        system.write(0x00_7F80, 0x12);
        system.write(0x00_7F81, 0x34);
        system.write(0x00_7F82, 0x56);
        assert_eq!(system.read(0x00_7F80, 0), 0x12);
        assert_eq!(system.read(0x00_7F82, 0), 0x56);
        // Data RAM window.
        system.write(0x00_6000, 0xA5);
        assert_eq!(system.read(0x00_6000, 0), 0xA5);
        // The CX4 powers up running (ares `io = {}`).
        assert_eq!(system.read(0x00_7F5E, 0) & 0x40, 0x40);
    }

    #[test]
    fn save_state_round_trips_a_cx4_machine() {
        let firmware = cx4_firmware();
        let code = [0x4C, 0x00, 0x80];
        let mut system = Snes::new(cx4_cartridge(&code));
        system.set_cx4_firmware(&firmware).expect("CX4 firmware");
        system.reset();
        system.write(0x00_7F80, 0xAB);
        system.write(0x00_6000, 0xCD);
        system.run_cycles(50_000, 200_000);
        let saved = system.save_state();

        let mut restored = Snes::new(cx4_cartridge(&code));
        restored.set_cx4_firmware(&firmware).expect("CX4 firmware");
        restored.reset();
        restored.load_state(&saved).expect("load CX4 state");
        assert_eq!(restored, system);
    }

    fn sa1_cartridge(code: &[u8]) -> Cartridge {
        let mut rom = build_lorom(code);
        let header = Mapping::LoRom.header_offset();
        rom[header + 0x15] = 0x23; // SA-1 LoROM map mode
        rom[header + 0x16] = 0x35; // SA-1 cartridge type
        Cartridge::from_bytes(&rom).expect("valid SA-1 LoROM")
    }

    fn st018_cartridge(code: &[u8]) -> Cartridge {
        let mut rom = build_lorom(code);
        let header = Mapping::LoRom.header_offset();
        rom[header + 0x16] = 0xF5; // ST018 (LoROM map mode $20)
        Cartridge::from_bytes(&rom).expect("valid ST018 LoROM")
    }

    fn st018_firmware() -> Vec<u8> {
        vec![0u8; crate::st018::FIRMWARE_SIZE]
    }

    #[test]
    fn st018_firmware_only_attaches_to_an_st018_cartridge() {
        let mut st018 = Snes::new(st018_cartridge(&[0x4C, 0x00, 0x80]));
        assert!(st018.cart.header().is_st018());
        assert!(st018.st018.is_none());
        st018.load_st018_firmware(&st018_firmware());
        assert!(st018.st018.is_some());

        let mut plain = Snes::new(cartridge(&[0x4C, 0x00, 0x80]));
        assert!(!plain.cart.header().is_st018());
        plain.load_st018_firmware(&st018_firmware());
        assert!(plain.st018.is_none());
    }

    #[test]
    fn st018_firmware_does_not_shadow_sa1_or_superfx_windows() {
        let firmware = st018_firmware();

        // SA-1 I-RAM at $00-$3F:$3000-$37FF.
        let mut sa1 = Snes::new(sa1_cartridge(&[0x4C, 0x00, 0x80]));
        assert!(sa1.sa1.is_some());
        sa1.load_st018_firmware(&firmware);
        assert!(sa1.st018.is_none(), "ST018 must not attach to an SA-1 cart");
        sa1.write(0x00_2229, 0x01); // SIWP: allow S-CPU I-RAM writes
        sa1.write(0x00_3000, 0xA5);
        assert_eq!(sa1.read(0x00_3000, 0), 0xA5);

        // GSU registers/work RAM at $00-$3F:$3000-$34FF and $6000-$7FFF.
        let mut gsu = Snes::new(superfx_cartridge(&[0x4C, 0x00, 0x80]));
        assert!(gsu.gsu.is_some());
        gsu.load_st018_firmware(&firmware);
        assert!(
            gsu.st018.is_none(),
            "ST018 must not attach to a SuperFX cart"
        );
        gsu.write(0x00_3002, 0x34);
        assert_eq!(gsu.read(0x00_3002, 0), 0x34);
    }

    #[test]
    fn reverse_hdma_writes_sa1_iram_through_the_siwp_permission() {
        fn run(siwp: u8) -> u8 {
            let mut system = Snes::new(sa1_cartridge(&[0x4C, 0x00, 0x80]));
            system.reset();
            system.write(0x00_2229, siwp);
            {
                let mut bus = HdmaBus {
                    wram: &mut system.wram,
                    cart: &mut system.cart,
                    apu: &mut system.apu,
                    clock: 0,
                    apu_peer_writes: None,
                    ppu: &mut system.ppu,
                    sa1: &mut system.sa1,
                    sdd1: &mut system.sdd1,
                    spc7110: &mut system.spc7110,
                    obc1: &mut system.obc1,
                    msu1: &mut system.msu1,
                    sharp_rtc: &mut system.sharp_rtc,
                    sufami_turbo: &mut system.sufami_turbo,
                    snes_mar: system.snes_mar,
                    snes_refresh: system.refresh_active,
                    wram_port: &mut system.wram_port,
                };
                // Reverse HDMA (DMAP bit 7) writes the B-bus byte to the A-bus
                // address; $00:3000 is SA-1 I-RAM, not a dropped low-bank I/O
                // offset.
                DmaBus::write_a(&mut bus, 0x00_3000, 0x5A);
            }
            system.read(0x00_3000, 0)
        }
        // SIWP bit 0 permits S-CPU I-RAM writes.
        assert_eq!(run(0x01), 0x5A, "reverse HDMA must reach SA-1 I-RAM");
        assert_eq!(run(0x00), 0x00, "SIWP must still block S-CPU I-RAM writes");
    }

    fn sdd1_cartridge(code: &[u8]) -> Cartridge {
        let mut rom = build_lorom(code);
        let header = Mapping::LoRom.header_offset();
        rom[header + 0x15] = 0x22; // S-DD1 extended LoROM
        Cartridge::from_bytes(&rom).expect("valid S-DD1 LoROM")
    }

    #[test]
    fn sdd1_cartridges_attach_the_decompressor() {
        let mut system = Snes::new(sdd1_cartridge(&[0x4C, 0x00, 0x80]));
        assert!(system.cart.header().has_sdd1());
        assert!(system.sdd1.is_some());
        // The register window mirrors onto $4800-$480F.
        system.write(0x00_4804, 0x05);
        assert_eq!(system.read(0x00_4804, 0), 0x05);
        system.write(0x00_4800, 0x03);
        assert_eq!(system.read(0x00_4800, 0), 0x03);
        // A plain LoROM cartridge has no S-DD1.
        let plain = Snes::new(cartridge(&[0x4C, 0x00, 0x80]));
        assert!(plain.sdd1.is_none());
    }

    #[test]
    fn save_state_round_trips_an_sdd1_machine() {
        let code = [0x4C, 0x00, 0x80];
        let mut system = Snes::new(sdd1_cartridge(&code));
        system.reset();
        system.write(0x00_4804, 0x07);
        system.write(0x00_4800, 0x01);
        system.run_cycles(50_000, 200_000);
        let saved = system.save_state();

        let mut restored = Snes::new(sdd1_cartridge(&code));
        restored.reset();
        restored.load_state(&saved).expect("load S-DD1 state");
        assert_eq!(restored, system);
    }

    #[test]
    fn serial_ports_report_ares_driven_bits() {
        let mut system = Snes::new(cartridge(&[0x4C, 0x00, 0x80]));
        // B is the first bit of a standard gamepad.
        system.set_joypad(0, crate::io::button::B);
        system.set_joypad(1, 0);
        system.write(0x00_4016, 0x01);
        system.write(0x00_4016, 0x00);

        // JOYSER0: bit 0 is port 1 data, bit 1 is port 1's second data line
        // (low for a standard gamepad). ares `CPU::readCPU`.
        let pad1 = system.read(0x00_4016, 0);
        assert_eq!(pad1 & 0x01, 0x01, "B should be the first serial bit");
        assert_eq!(pad1 & 0x02, 0x00, "$4016.d1 is port 1 data2, low for a pad");

        // JOYSER1: bits 2-4 are tied to ground and bit 1 is port 2 data2, so a
        // standard gamepad always reads 0b0001_11x0 here. KDL3's multitap
        // probe shifts bit 1; forcing it high made the game think a multitap
        // was attached.
        let pad2 = system.read(0x00_4017, 0);
        assert_eq!(pad2 & 0x02, 0x00, "$4017.d1 is port 2 data2");
        assert_eq!(pad2 & 0x1C, 0x1C, "$4017.d2-d4 are tied to ground");
    }

    #[test]
    fn controller_devices_survive_reset_and_use_serial_reports() {
        let code = [0x4C, 0x00, 0x80];
        let mut system = Snes::new(cartridge(&code));
        system.reset();
        system.set_port_device(0, crate::PortDevice::SuperMultitap);
        system.set_multitap_joypad(0, 2, crate::io::button::A);
        system.set_port_device(1, crate::PortDevice::Mouse);
        system.set_mouse_sensitivity(1, crate::MouseSensitivity::Normal);
        system.set_mouse(1, 8, 0, true, false);
        system.reset();
        assert_eq!(system.port_device(0), crate::PortDevice::SuperMultitap);
        assert_eq!(system.port_device(1), crate::PortDevice::Mouse);
        assert_eq!(system.multitap_joypad(0, 2), crate::io::button::A);
        assert_eq!(system.mouse_sensitivity(1), crate::MouseSensitivity::Normal);

        system.write(0x00_4016, 1);
        system.write(0x00_4016, 0);
        let mut report = 0u32;
        for _ in 0..32 {
            report = (report << 1) | u32::from(system.read(0x00_4017, 0) & 1);
        }
        assert_eq!(report, 0x0051_000C, "normal speed, left, +x 12");
    }

    #[test]
    fn save_state_round_trips_controller_devices() {
        let code = [0x4C, 0x00, 0x80];
        let mut system = Snes::new(cartridge(&code));
        system.reset();
        system.set_port_device(0, crate::PortDevice::SuperMultitap);
        for (slot, bits) in [
            crate::io::button::B,
            crate::io::button::Y,
            crate::io::button::A,
            crate::io::button::X,
        ]
        .iter()
        .enumerate()
        {
            system.set_multitap_joypad(0, slot, *bits);
        }
        system.set_port_device(1, crate::PortDevice::SuperScope);
        system.set_super_scope_position(1, 40, 50);
        system.set_super_scope_trigger(1, true);
        system.set_super_scope_cursor(1, true);
        system.run_cycles(20_000, 200_000);

        let saved = system.save_state();
        let snapshot = system.snapshot();
        let mut restored = Snes::new(cartridge(&code));
        restored.reset();
        restored.load_state(&saved).expect("load state");
        assert_eq!(restored.snapshot(), snapshot);
        assert_eq!(restored.port_device(0), crate::PortDevice::SuperMultitap);
        assert_eq!(restored.multitap_joypad(0, 3), crate::io::button::X);
        assert_eq!(restored.port_device(1), crate::PortDevice::SuperScope);
        assert_eq!(restored.super_scope(1).x, 40);
        assert!(restored.super_scope(1).trigger);

        system.run_cycles(20_000, 200_000);
        restored.run_cycles(20_000, 200_000);
        assert_eq!(restored.snapshot(), system.snapshot());
    }

    #[test]
    fn super_scope_beam_crossing_latches_ppu_counters() {
        let code = [0x4C, 0x00, 0x80];
        let mut hit = Snes::new(cartridge(&code));
        hit.set_port_device(1, crate::PortDevice::SuperScope);
        hit.set_super_scope_position(1, 10, 5);
        hit.reset();
        // Target: line 5, hcounter (10 + 24) * 4 = 136.
        hit.ppu.set_test_position(5, 33);
        hit.ppu_hcounter_line = 5;
        hit.ppu_hcounter = 132;
        hit.ppu_credit = 0;
        hit.advance_peripherals(2);
        assert_eq!(hit.ppu.read(0x213F, 0) & 0x40, 0, "not crossed yet");
        hit.advance_peripherals(2);
        let latched_h =
            u16::from(hit.ppu.read(0x213C, 0)) | (u16::from(hit.ppu.read(0x213C, 0) & 1) << 8);
        let latched_v =
            u16::from(hit.ppu.read(0x213D, 0)) | (u16::from(hit.ppu.read(0x213D, 0) & 1) << 8);
        assert_eq!(latched_h, 34, "beam at dot 34 when crossing dot 34");
        assert_eq!(latched_v, 5);
        assert_eq!(hit.ppu.read(0x213F, 0) & 0x40, 0x40);

        let mut miss = Snes::new(cartridge(&code));
        miss.set_port_device(1, crate::PortDevice::SuperScope);
        miss.set_super_scope_position(1, 100, 50);
        miss.reset();
        // The scope is aimed at x=100 (target hcounter 496); sample a
        // different beam position and ensure no counter latch happens.
        miss.ppu.set_test_position(50, 124);
        miss.ppu_hcounter_line = 50;
        miss.ppu_hcounter = 250;
        miss.ppu_credit = 0;
        miss.advance_peripherals(16);
        assert_eq!(miss.ppu.read(0x213F, 0) & 0x40, 0);
    }

    #[test]
    fn super_scope_latches_the_crossing_position_not_the_slice_end() {
        let code = [0x4C, 0x00, 0x80];
        let mut system = Snes::new(cartridge(&code));
        system.set_port_device(1, crate::PortDevice::SuperScope);
        system.set_super_scope_position(1, 10, 5);
        system.reset();
        // Target: line 5, hcounter (10 + 24) * 4 = 136. One slice runs from
        // hcounter 132 to 148, so the latched counters must be the crossing
        // (34), not the slice end (37).
        system.ppu.set_test_position(5, 37);
        system.ppu_hcounter_line = 5;
        system.ppu_hcounter = 132;
        system.ppu_credit = 0;
        system.advance_peripherals(16);
        let latched_h = u16::from(system.ppu.read(0x213C, 0))
            | (u16::from(system.ppu.read(0x213C, 0) & 1) << 8);
        let latched_v = u16::from(system.ppu.read(0x213D, 0))
            | (u16::from(system.ppu.read(0x213D, 0) & 1) << 8);
        assert_eq!(latched_h, 34);
        assert_eq!(latched_v, 5);
        assert_eq!(system.ppu.read(0x213F, 0) & 0x40, 0x40);
    }

    #[test]
    fn super_scope_ignores_an_already_passed_crossing_when_overscan_is_enabled() {
        // Aim at x=100 (crossing hcounter 496) on line 229, below the
        // 225-line non-overscan display. The beam reaches line 229 H=1200
        // with overscan off, then SETINI turns overscan on (vdisp 240). The
        // poll must keep `previous` current on the hidden line so the next
        // poll does not latch the already-passed H=496 crossing.
        let code = [0x4C, 0x00, 0x80];
        let mut system = Snes::new(cartridge(&code));
        system.set_port_device(1, crate::PortDevice::SuperScope);
        system.reset();
        system.io.write(0x4201, 0x80); // WRIO bit 7: iobit latches counters
        system.set_super_scope_position(1, 100, 229);
        system.ppu.write(0x2133, 0x00); // overscan off
        system.ppu.set_test_position(229, 300);
        system.refresh_done = true;
        system.ppu_credit = 0;

        // Poll on the last visible line first so `previous` has real history.
        system.ppu_hcounter_line = 224;
        system.ppu_hcounter = 1200;
        system.advance_peripherals(2);
        // Beam reaches line 229 H=1200 while the scope is offscreen (vdisp 225).
        system.ppu_hcounter_line = 229;
        system.ppu_hcounter = 1200;
        system.advance_peripherals(2);
        assert_eq!(system.ppu.vdisp(), 225);
        assert_eq!(
            system.ppu.read(0x213F, 0) & 0x40,
            0,
            "no crossing while overscan is off"
        );

        // Enable overscan and poll again a moment later on the same line. The
        // crossing at H=496 is already behind the beam.
        system.ppu.write(0x2133, 0x04);
        assert_eq!(system.ppu.vdisp(), 240);
        system.advance_peripherals(2);
        assert_eq!(
            system.ppu.read(0x213F, 0) & 0x40,
            0,
            "enabling overscan must not latch an already-passed crossing"
        );
    }

    #[test]
    fn super_scope_poll_follows_an_hdma_overscan_change_in_the_same_slice() {
        // HDMA can clear the overscan bit of `$2133` at dot 275 of the
        // scanline the Super Scope is aimed on. The scope's offscreen test
        // follows the active display height, so the poll that ends the same
        // slice must use the height the HDMA write just produced (225), not
        // the height from the top of the slice (240). Aim at x=253/y=229 so
        // the crosshair crossing (hcounter 1108) lands after the dot-275
        // write (hcounter 1104) inside one slice.
        let code = [0x4C, 0x00, 0x80];
        let mut system = Snes::new(cartridge(&code));
        system.set_port_device(1, crate::PortDevice::SuperScope);
        system.reset();
        system.dma.write(0x4300, 0x00); // direct, one byte per line
        system.dma.write(0x4301, 0x33); // B-bus $2133
        system.dma.write(0x4302, 0x00);
        system.dma.write(0x4303, 0x00);
        system.dma.write(0x4304, 0x7E); // table at WRAM $7E:0000
        system.dma.set_hdma_enable(0x01);
        system.wram[0x0000] = 0x01; // one-line block
        system.wram[0x0001] = 0x00; // clears SETINI bit 2 (overscan off)
        system.wram[0x0002] = 0x00; // end of table

        // Run the line-0 hdma setup so channel 0 has its block loaded.
        let line_len = u32::from(system.ppu.line_dots()) * 4;
        system.clock = 0;
        system.counter_cpu = 0;
        system.ppu_hcounter = line_len - 4;
        system.ppu_hcounter_line = 261;
        system.refresh_done = true;
        system.refresh_position = 538;
        system.hdma_run_done = true;
        system.hdma_setup_done = true;
        let mut guard = 0;
        while (system.ppu_hcounter_line != 0 || system.ppu_hcounter < 24) && guard < 2000 {
            system.step();
            guard += 1;
        }
        assert_eq!(
            system.dma.hdma_active_mask(),
            0x01,
            "line 0 setup loads the one-line block"
        );
        // Start the line with overscan on and the scope inside 240 lines.
        system.ppu.write(0x2133, 0x04);
        system.io.set_vdisp(system.ppu.vdisp());
        assert_eq!(system.ppu.vdisp(), 240);
        system.set_super_scope_position(1, 253, 229);
        system.ppu.set_test_position(229, 274);
        system.ppu_hcounter = 1096;
        system.ppu_hcounter_line = 229;
        system.ppu_credit = 0;
        system.counter_cpu = 0;
        system.clock = 0;
        system.hdma_run_done = false;
        // One slice covers dots 274-277: the dot-275 HDMA write clears
        // overscan and the crosshair crossing at hcounter 1108 lands after it.
        system.advance_peripherals(16);
        assert_eq!(system.ppu.vdisp(), 225, "HDMA cleared the overscan bit");
        assert_eq!(
            system.ppu.read(0x213F, 0) & 0x40,
            0,
            "the scope poll must use the height the HDMA write produced"
        );
    }

    #[test]
    fn super_scope_latches_a_crossing_before_a_mid_slice_hdma_overscan_clear() {
        // Aim at x=251/y=229: the crossing is hcounter 1100, before the
        // dot-275 HDMA write at hcounter 1104 clears overscan. The poll at the
        // crossing must use the display height in effect there (240), not the
        // end-of-slice height (225), so the hit latches.
        fn fixture() -> Snes {
            let code = [0x4C, 0x00, 0x80];
            let mut system = Snes::new(cartridge(&code));
            system.set_port_device(1, crate::PortDevice::SuperScope);
            system.reset();
            system.dma.write(0x4300, 0x00); // direct, one byte per line
            system.dma.write(0x4301, 0x33); // B-bus $2133
            system.dma.write(0x4302, 0x00);
            system.dma.write(0x4303, 0x00);
            system.dma.write(0x4304, 0x7E); // table at WRAM $7E:0000
            system.dma.set_hdma_enable(0x01);
            system.wram[0x0000] = 0x01; // one-line block
            system.wram[0x0001] = 0x00; // clears SETINI bit 2 (overscan off)
            system.wram[0x0002] = 0x00; // end of table

            let line_len = u32::from(system.ppu.line_dots()) * 4;
            system.clock = 0;
            system.counter_cpu = 0;
            system.ppu_hcounter = line_len - 4;
            system.ppu_hcounter_line = 261;
            system.refresh_done = true;
            system.refresh_position = 538;
            system.hdma_run_done = true;
            system.hdma_setup_done = true;
            let mut guard = 0;
            while (system.ppu_hcounter_line != 0 || system.ppu_hcounter < 24) && guard < 2000 {
                system.step();
                guard += 1;
            }
            assert_eq!(system.dma.hdma_active_mask(), 0x01);

            system.ppu.write(0x2133, 0x04); // overscan on
            system.io.set_vdisp(system.ppu.vdisp());
            assert_eq!(system.ppu.vdisp(), 240);
            system.set_super_scope_position(1, 251, 229);
            system.ppu.set_test_position(229, 274);
            system.ppu_hcounter = 1096;
            system.ppu_hcounter_line = 229;
            system.ppu_credit = 0;
            system.counter_cpu = 0;
            system.clock = 0;
            system.hdma_run_done = false;
            system.refresh_done = true;
            system.refresh_active = false;
            system
        }

        let mut whole = fixture();
        whole.advance_peripherals(16);
        assert_eq!(whole.ppu.vdisp(), 225, "HDMA cleared the overscan bit");
        assert_eq!(
            whole.ppu.read(0x213F, 0) & 0x40,
            0x40,
            "the crossing at H=1100 latched before the H=1104 HDMA write"
        );

        // Splitting the slice at H=1100 latches the same crossing.
        let mut split = fixture();
        split.advance_peripherals(4);
        assert_eq!(split.ppu.vdisp(), 240, "overscan is still on at H=1100");
        assert_eq!(
            split.ppu.read(0x213F, 0) & 0x40,
            0x40,
            "the split slice latches at H=1100"
        );
        split.advance_peripherals(12);
        assert_eq!(split.ppu.vdisp(), 225);
    }

    #[test]
    fn enabling_nmi_during_vblank_delivers_one_immediately() {
        // ares `nmitimenUpdate`: `nmiEnable.raise()` while the vblank flag is
        // latched sets `nmiTransition`, so a game that turns NMIs on partway
        // through vblank still gets an NMI that frame (KDL3's first NMI).
        let mut system = Snes::new(cartridge(&[0x4C, 0x00, 0x80]));
        assert!(!system.nmi_enabled());
        system.nmi_flag = true;
        {
            let mut bus = SnesBus {
                wram: &mut system.wram,
                cart: &mut system.cart,
                bsx: &mut system.bsx,
                st018: &mut system.st018,
                apu: &mut system.apu,
                ppu: &mut system.ppu,
                ppu_hcounter: &system.ppu_hcounter,
                ppu_hcounter_line: &system.ppu_hcounter_line,
                gsu: &mut system.gsu,
                dsp1: &mut system.dsp1,
                cx4: &mut system.cx4,
                sdd1: &mut system.sdd1,
                sa1: &mut system.sa1,
                spc7110: &mut system.spc7110,
                obc1: &mut system.obc1,
                msu1: &mut system.msu1,
                sharp_rtc: &mut system.sharp_rtc,
                sufami_turbo: &mut system.sufami_turbo,
                snes_mar: &mut system.snes_mar,
                clock: 0,
                snes_refresh: system.refresh_active,
                dma: &mut system.dma,
                io: &mut system.io,
                nmi_enable: &mut system.nmi_enable,
                nmi_flag: &mut system.nmi_flag,
                nmi_line: &mut system.nmi_line,
                nmi_hold: &mut system.nmi_hold,
                nmi_lock: &mut system.nmi_lock,
                fast_rom: &mut system.fast_rom,
                wram_port: &mut system.wram_port,
                vblank: true,
                hblank: false,
            };
            bus.write(0x4200, 0x80);
        }
        assert!(system.nmi_line, "raising NMI enable mid-vblank must latch");
        // ares `status.irqLock`: the `$4200` write suppresses the interrupt
        // test for the rest of its instruction, so delivery slips one
        // instruction (KDL3 matches ares only with this).
        assert!(system.nmi_lock, "$4200 writes must lock the interrupt test");
    }

    fn spc7110_cartridge(code: &[u8]) -> Cartridge {
        let mut rom = build_lorom(code);
        let header = Mapping::LoRom.header_offset();
        rom[header + 0x15] = 0x3A; // SPC7110 HiROM map mode
        rom[header + 0x16] = 0xF5; // SPC7110
        Cartridge::from_bytes(&rom).expect("valid SPC7110 image")
    }

    /// A 7 MiB `EXSPC7110-` image: 1 MiB program, 5 MiB data, 1 MiB expansion.
    fn exspc7110_cartridge() -> Cartridge {
        use crate::spc7110::{
            EXSPC7110_DATA_SIZE, EXSPC7110_EXPANSION_SIZE, EXSPC7110_IMAGE_SIZE, PROM_SIZE,
        };
        let mut rom = vec![0u8; EXSPC7110_IMAGE_SIZE];
        let expansion_at = PROM_SIZE + EXSPC7110_DATA_SIZE;
        for (i, byte) in rom.iter_mut().enumerate() {
            *byte = if i < PROM_SIZE {
                0x11
            } else if i < expansion_at {
                0x22
            } else {
                0x33
            };
        }
        rom[expansion_at] = 0xA5;
        rom[expansion_at + 0xFFFFF] = 0x5A;
        // Reset vector inside the program ROM.
        rom[0x7FFC] = 0x00;
        rom[0x7FFD] = 0x80;
        // HiROM header at $FFC0 with the SPC7110 map mode and type.
        rom[0xFFC0..0xFFD5].fill(b' ');
        rom[0xFFC0..0xFFCA].copy_from_slice(b"EXSPC TEST");
        rom[0xFFD5] = 0x3A; // SPC7110 HiROM map mode
        rom[0xFFD6] = 0xF5; // SPC7110
        rom[0xFFD7] = 0x0D;
        rom[0xFFD8] = 0x03;
        rom[0xFFD9] = 0x01;
        // Complement/checksum must XOR to $FFFF for the header to validate.
        rom[0xFFDC..0xFFDE].copy_from_slice(&0x0000u16.to_le_bytes());
        rom[0xFFDE..0xFFE0].copy_from_slice(&0xFFFFu16.to_le_bytes());
        rom[0xFFFC..0xFFFE].copy_from_slice(&0x8000u16.to_le_bytes());
        assert_eq!(
            rom.len(),
            EXSPC7110_EXPANSION_SIZE + EXSPC7110_DATA_SIZE + PROM_SIZE
        );
        Cartridge::from_bytes(&rom).expect("valid EXSPC7110 image")
    }

    #[test]
    fn exspc7110_expansion_rom_is_mapped_at_40_4f() {
        let mut system = Snes::new(exspc7110_cartridge());
        assert!(system.cart.header().has_spc7110());
        let chip = system.spc7110.as_ref().expect("SPC7110 present");
        assert_eq!(chip.prom.len(), 0x10_0000);
        assert_eq!(chip.drom.len(), 0x50_0000);
        assert_eq!(chip.expansion.len(), 0x10_0000);

        // Program ROM through the MCU window, expansion ROM at $40-$4F.
        assert_eq!(system.read(0x00_8000, 0), 0x11);
        assert_eq!(system.read(0x40_0000, 0), 0xA5);
        assert_eq!(system.read(0x4F_FFFF, 0), 0x5A);
        assert_eq!(system.read(0x41_0000, 0), 0x33);
        // The expansion ROM is read-only.
        system.write(0x40_0000, 0x00);
        assert_eq!(system.read(0x40_0000, 0), 0xA5);
        // Save RAM still lives at $6000-$7FFF.
        system.write(0x00_4830, 0x80);
        system.write(0x00_6000, 0x77);
        assert_eq!(system.read(0x00_6000, 0), 0x77);
    }

    #[test]
    fn spc7110_cartridges_attach_the_chip() {
        let mut system = Snes::new(spc7110_cartridge(&[0x4C, 0x00, 0x80]));
        assert!(system.cart.header().has_spc7110());
        assert!(system.spc7110.is_some());
        // Register window round-trip.
        system.write(0x00_4801, 0x5A);
        assert_eq!(system.read(0x00_4801, 0), 0x5A);
        // Save RAM is gated by $4830 bit 7.
        system.write(0x00_6000, 0x11);
        assert_eq!(system.read(0x00_6000, 0), 0x00);
        system.write(0x00_4830, 0x80);
        system.write(0x00_6000, 0x11);
        assert_eq!(system.read(0x00_6000, 0), 0x11);
        // A plain LoROM cartridge has no SPC7110.
        let plain = Snes::new(cartridge(&[0x4C, 0x00, 0x80]));
        assert!(plain.spc7110.is_none());
    }

    #[test]
    fn save_state_round_trips_an_spc7110_machine() {
        let code = [0x4C, 0x00, 0x80];
        let mut system = Snes::new(spc7110_cartridge(&code));
        system.reset();
        system.write(0x00_4830, 0x80);
        system.write(0x00_4812, 0x01);
        system.write(0x00_4820, 6);
        system.write(0x00_4824, 7);
        system.write(0x00_4825, 0);
        system.run_cycles(50_000, 200_000);
        let saved = system.save_state();

        let mut restored = Snes::new(spc7110_cartridge(&code));
        restored.reset();
        restored.load_state(&saved).expect("load SPC7110 state");
        assert_eq!(restored, system);
    }

    #[test]
    fn save_state_rejects_bad_input() {
        let mut system = Snes::new(cartridge(&[0xDB]));

        assert!(matches!(
            system.load_state(b"not a save state"),
            Err(StateError::Decode(_))
        ));

        let mut state = system.snapshot();
        state.magic = 0;
        assert_eq!(system.restore(&state), Err(StateError::InvalidHeader));

        let mut state = system.snapshot();
        state.sram.push(0);
        assert!(matches!(
            system.restore(&state),
            Err(StateError::SramSize { .. })
        ));

        let mut state = system.snapshot();
        state.wram.push(0);
        assert!(matches!(
            system.restore(&state),
            Err(StateError::WramSize { .. })
        ));
    }

    #[test]
    fn reset_vector_and_execution_from_rom() {
        // LDA #$42; STP
        let mut system = Snes::new(cartridge(&[0xA9, 0x42, 0xDB]));
        system.reset();
        assert_eq!(system.cpu.pc, 0x8000);
        assert!(system.cpu.emulation);
        let (cycles, instructions) = system.run_cycles(100, 100);
        assert!(system.cpu.stp, "CPU did not reach STP");
        assert_eq!(system.cpu.a, 0x42);
        assert_eq!(instructions, 2);
        assert!(cycles >= 5);
    }

    #[test]
    fn reset_clears_competition_runtime_state_and_keeps_the_board() {
        let mut system = Snes::new(cartridge(&[0xDB]));
        system.cart.set_competition(Some(Competition::new(
            crate::competition::Board::PowerFest94,
        )));
        {
            let competition = system.cart.competition_mut().expect("competition");
            assert!(competition.write(0x20_6000, 0x09));
            competition.advance(21_477_272 * 30, 21_477_272);
        }
        system.reset();
        let competition = system.cart.competition_mut().expect("board kept");
        assert_eq!(competition.board(), crate::competition::Board::PowerFest94);
        // Select latch, status and timers are cleared.
        assert_eq!(competition.read(0x10_6000), Some(0));
        assert_eq!(competition.mcu_rom_offset(0x00_8000, 0x24_0000), Some(0));
        for _ in 0..180 {
            competition.advance(21_477_272, 21_477_272);
        }
        assert_eq!(
            competition.read(0x10_6000),
            Some(0),
            "the competition timer must be stopped after reset"
        );
        // The DIP-switch timer length (180 s) is preserved.
        assert!(competition.write(0x20_6000, 0x09));
        for _ in 0..180 {
            competition.advance(21_477_272, 21_477_272);
        }
        assert_eq!(competition.read(0x10_6000), Some(0x02));
    }

    #[test]
    fn powerfest_status_port_in_bank_10_reaches_the_cartridge() {
        // EVENT-PF94 maps its status port at $10:6000. Bank $10 has bit 5
        // clear, so the generic low-window path must still ask the cartridge.
        let mut image = vec![0u8; 0x24_0000];
        let header = Mapping::LoRom.header_offset();
        image[header..header + 15].copy_from_slice(b"PREHISTORIK MAN");
        image[header + 0x15] = 0x30;
        image[header + 0x16] = 0x02;
        image[header + 0x17] = 8;
        image[header + 0x19] = 0x01;
        image[header + 0x1A] = 0x01;
        image[header + 0x3C..header + 0x3E].copy_from_slice(&0x8000u16.to_le_bytes());
        // Real PowerFest '94 images carry an invalid checksum; the 1 MiB
        // header stores complement/checksum $FFFF/$0000.
        image[header + 0x1C..header + 0x1E].copy_from_slice(&0xFFFFu16.to_le_bytes());
        image[header + 0x1E..header + 0x20].copy_from_slice(&0x0000u16.to_le_bytes());
        let cart = Cartridge::from_bytes(&image).expect("valid PowerFest LoROM");
        let mut system = Snes::new(cart);
        {
            let mut bus = system.bus();
            // The status port returns 0 rather than the open-bus MDR ($AA).
            assert_eq!(bus.read(0x10_6000, 0xAA), 0);
            // Neighbouring bytes are still open bus.
            assert_eq!(bus.read(0x10_6001, 0x42), 0x42);
            // Select port write and PF94 save RAM work through the bus.
            bus.write(0x20_6000, 0x09);
            bus.write(0x30_6000, 0x77);
            assert_eq!(bus.read(0x30_6000, 0), 0x77);
        }
        assert_eq!(system.cart.sram()[0], 0x77);
    }

    #[test]
    fn maps_cartridge_reads_and_sram() {
        let mut system = Snes::new(cartridge(&[0x11, 0x22, 0x33]));
        {
            let mut bus = SnesBus {
                wram: &mut system.wram,
                cart: &mut system.cart,
                bsx: &mut system.bsx,
                st018: &mut system.st018,
                gsu: &mut system.gsu,
                dsp1: &mut system.dsp1,
                cx4: &mut system.cx4,
                sdd1: &mut system.sdd1,
                sa1: &mut system.sa1,
                spc7110: &mut system.spc7110,
                obc1: &mut system.obc1,
                msu1: &mut system.msu1,
                sharp_rtc: &mut system.sharp_rtc,
                sufami_turbo: &mut system.sufami_turbo,
                snes_mar: &mut system.snes_mar,
                clock: 0,
                snes_refresh: system.refresh_active,
                apu: &mut system.apu,
                ppu: &mut system.ppu,
                ppu_hcounter: &system.ppu_hcounter,
                ppu_hcounter_line: &system.ppu_hcounter_line,
                dma: &mut system.dma,
                io: &mut system.io,
                nmi_enable: &mut system.nmi_enable,
                nmi_flag: &mut system.nmi_flag,
                nmi_line: &mut system.nmi_line,
                nmi_hold: &mut system.nmi_hold,
                nmi_lock: &mut system.nmi_lock,
                fast_rom: &mut system.fast_rom,
                wram_port: &mut system.wram_port,
                vblank: false,
                hblank: false,
            };
            assert_eq!(bus.read(0x008000, 0), 0x11);
            assert_eq!(bus.read(0x018000, 0), 0x00);
            assert_eq!(bus.read(0x808000, 0), 0x11);
            assert!(bus.cart.write(0x700000, 0x5A));
            assert_eq!(bus.read(0x700000, 0), 0x5A);
        }
    }

    #[test]
    fn cpu_writes_reach_the_apu_ports() {
        // LDA #$5A; STA $2140; STP
        let mut system = Snes::new(cartridge(&[0xA9, 0x5A, 0x8D, 0x40, 0x21, 0xDB]));
        system.reset();
        system.run_cycles(100, 100);
        assert!(system.cpu.stp);
        assert_eq!(system.apu.apu_port(0), 0x5A);
    }

    #[test]
    fn cpu_reads_apu_output_ports() {
        // LDA $2141; STP
        let mut system = Snes::new(cartridge(&[0xAD, 0x41, 0x21, 0xDB]));
        system.reset();
        system.apu.set_cpu_port(1, 0x34);
        system.run_cycles(100, 100);
        assert!(system.cpu.stp);
        assert_eq!(system.cpu.a, 0x34);
    }

    #[test]
    fn cpu_writes_reach_ppu_registers() {
        // LDA #$0F; STA $2100; STP
        let mut system = Snes::new(cartridge(&[0xA9, 0x0F, 0x8D, 0x00, 0x21, 0xDB]));
        system.reset();
        system.run_cycles(100, 100);
        assert!(system.cpu.stp);
        assert_eq!(system.ppu.display_brightness(), 0x0F);
    }

    #[test]
    fn ppu_nmi_reaches_the_cpu() {
        let mut system = Snes::new(cartridge(&[0xEA; 64]));
        system.reset();
        // 225 scanlines * 341 dots / 1.5 dots per CPU cycle.
        let mut cycles = 0;
        while !system.ppu.in_vblank() && cycles < 1_000_000 {
            cycles += system.step();
        }
        assert!(system.ppu.in_vblank());
        // The NMI is latched and serviced on the next CPU step.
        system.step();
        assert!(system.cpu.pc != 0x8000);
    }

    #[test]
    fn cpu_bus_exposes_joypads_and_math() {
        let mut system = Snes::new(cartridge(&[0xDB]));
        system.reset();
        system.set_joypad(0, crate::io::button::B | crate::io::button::A);
        {
            let mut bus = SnesBus {
                wram: &mut system.wram,
                cart: &mut system.cart,
                bsx: &mut system.bsx,
                st018: &mut system.st018,
                gsu: &mut system.gsu,
                dsp1: &mut system.dsp1,
                cx4: &mut system.cx4,
                sdd1: &mut system.sdd1,
                sa1: &mut system.sa1,
                spc7110: &mut system.spc7110,
                obc1: &mut system.obc1,
                msu1: &mut system.msu1,
                sharp_rtc: &mut system.sharp_rtc,
                sufami_turbo: &mut system.sufami_turbo,
                snes_mar: &mut system.snes_mar,
                clock: 0,
                snes_refresh: system.refresh_active,
                apu: &mut system.apu,
                ppu: &mut system.ppu,
                ppu_hcounter: &system.ppu_hcounter,
                ppu_hcounter_line: &system.ppu_hcounter_line,
                dma: &mut system.dma,
                io: &mut system.io,
                nmi_enable: &mut system.nmi_enable,
                nmi_flag: &mut system.nmi_flag,
                nmi_line: &mut system.nmi_line,
                nmi_hold: &mut system.nmi_hold,
                nmi_lock: &mut system.nmi_lock,
                fast_rom: &mut system.fast_rom,
                wram_port: &mut system.wram_port,
                vblank: false,
                hblank: false,
            };
            bus.write(0x4016, 0x01);
            bus.write(0x4016, 0x00);
            // B is the first bit shifted out.
            assert_eq!(bus.read(0x4016, 0) & 1, 1);
            bus.write(0x4202, 0x03);
            bus.write(0x4203, 0x05);
        }
        for _ in 0..8 {
            system.io.step(6);
        }
        {
            let mut bus = SnesBus {
                wram: &mut system.wram,
                cart: &mut system.cart,
                bsx: &mut system.bsx,
                st018: &mut system.st018,
                gsu: &mut system.gsu,
                dsp1: &mut system.dsp1,
                cx4: &mut system.cx4,
                sdd1: &mut system.sdd1,
                sa1: &mut system.sa1,
                spc7110: &mut system.spc7110,
                obc1: &mut system.obc1,
                msu1: &mut system.msu1,
                sharp_rtc: &mut system.sharp_rtc,
                sufami_turbo: &mut system.sufami_turbo,
                snes_mar: &mut system.snes_mar,
                clock: 0,
                snes_refresh: system.refresh_active,
                apu: &mut system.apu,
                ppu: &mut system.ppu,
                ppu_hcounter: &system.ppu_hcounter,
                ppu_hcounter_line: &system.ppu_hcounter_line,
                dma: &mut system.dma,
                io: &mut system.io,
                nmi_enable: &mut system.nmi_enable,
                nmi_flag: &mut system.nmi_flag,
                nmi_line: &mut system.nmi_line,
                nmi_hold: &mut system.nmi_hold,
                nmi_lock: &mut system.nmi_lock,
                fast_rom: &mut system.fast_rom,
                wram_port: &mut system.wram_port,
                vblank: false,
                hblank: false,
            };
            assert_eq!(bus.read(0x4216, 0), 0x0F);
            assert_eq!(bus.read(0x4217, 0), 0x00);
            assert_eq!(bus.read(0x4210, 0) & 0x0F, 0x02);
        }
    }

    #[test]
    fn wram_port_reads_and_writes() {
        let mut system = Snes::new(cartridge(&[0xDB]));
        system.reset();
        let (first, second) = {
            let mut bus = SnesBus {
                wram: &mut system.wram,
                cart: &mut system.cart,
                bsx: &mut system.bsx,
                st018: &mut system.st018,
                gsu: &mut system.gsu,
                dsp1: &mut system.dsp1,
                cx4: &mut system.cx4,
                sdd1: &mut system.sdd1,
                sa1: &mut system.sa1,
                spc7110: &mut system.spc7110,
                obc1: &mut system.obc1,
                msu1: &mut system.msu1,
                sharp_rtc: &mut system.sharp_rtc,
                sufami_turbo: &mut system.sufami_turbo,
                snes_mar: &mut system.snes_mar,
                clock: 0,
                snes_refresh: system.refresh_active,
                apu: &mut system.apu,
                ppu: &mut system.ppu,
                ppu_hcounter: &system.ppu_hcounter,
                ppu_hcounter_line: &system.ppu_hcounter_line,
                dma: &mut system.dma,
                io: &mut system.io,
                nmi_enable: &mut system.nmi_enable,
                nmi_flag: &mut system.nmi_flag,
                nmi_line: &mut system.nmi_line,
                nmi_hold: &mut system.nmi_hold,
                nmi_lock: &mut system.nmi_lock,
                fast_rom: &mut system.fast_rom,
                wram_port: &mut system.wram_port,
                vblank: false,
                hblank: false,
            };
            bus.write(0x2181, 0x34);
            bus.write(0x2182, 0x12);
            bus.write(0x2183, 0x00);
            bus.write(0x2180, 0x5A);
            bus.write(0x2180, 0xA5);
            // Rewind and read both bytes back through the port.
            bus.write(0x2181, 0x34);
            bus.write(0x2182, 0x12);
            (bus.read(0x2180, 0), bus.read(0x2180, 0))
        };
        assert_eq!(system.wram[0x1234], 0x5A);
        assert_eq!(system.wram[0x1235], 0xA5);
        assert_eq!((first, second), (0x5A, 0xA5));
    }

    #[test]
    fn rdnmi_flag_sets_without_nmi_enable() {
        let mut system = Snes::new(cartridge(&[0xDB]));
        system.reset();
        let mut guard = 0;
        while !system.ppu.in_vblank() && guard < 2_000_000 {
            system.step();
            guard += 1;
        }
        // The vblank rise arms a four-clock `nmiHold`; ares `rdnmi` only
        // clears the latch once that hold is low. Step past it so the reads
        // below exercise the clear rather than the hold.
        system.advance_peripherals(8);
        let vblank = system.ppu.in_vblank();
        let hblank = system.ppu.in_hblank();
        let (first, second) = {
            let mut bus = SnesBus {
                wram: &mut system.wram,
                cart: &mut system.cart,
                bsx: &mut system.bsx,
                st018: &mut system.st018,
                gsu: &mut system.gsu,
                dsp1: &mut system.dsp1,
                cx4: &mut system.cx4,
                sdd1: &mut system.sdd1,
                sa1: &mut system.sa1,
                spc7110: &mut system.spc7110,
                obc1: &mut system.obc1,
                msu1: &mut system.msu1,
                sharp_rtc: &mut system.sharp_rtc,
                sufami_turbo: &mut system.sufami_turbo,
                snes_mar: &mut system.snes_mar,
                clock: 0,
                snes_refresh: system.refresh_active,
                apu: &mut system.apu,
                ppu: &mut system.ppu,
                ppu_hcounter: &system.ppu_hcounter,
                ppu_hcounter_line: &system.ppu_hcounter_line,
                dma: &mut system.dma,
                io: &mut system.io,
                nmi_enable: &mut system.nmi_enable,
                nmi_flag: &mut system.nmi_flag,
                nmi_line: &mut system.nmi_line,
                nmi_hold: &mut system.nmi_hold,
                nmi_lock: &mut system.nmi_lock,
                fast_rom: &mut system.fast_rom,
                wram_port: &mut system.wram_port,
                vblank,
                hblank,
            };
            (bus.read(0x4210, 0), bus.read(0x4210, 0))
        };
        assert!(!system.nmi_enabled());
        assert_eq!(first & 0x80, 0x80);
        assert_eq!(second & 0x80, 0);
    }

    #[test]
    fn cpu_wait_states_match_the_hardware_table() {
        fn bus_read_cycles(code: &[u8], bank: u8, fast: bool) -> u32 {
            let mut system = Snes::new(cartridge(code));
            system.reset();
            system.fast_rom = fast;
            system.cpu.pbr = bank;
            system.cpu.pc = 0x8000;
            system.step()
        }

        // Slow ROM: two eight-clock accesses (opcode + operand).
        assert_eq!(bus_read_cycles(&[0xA9, 0x42], 0x00, false), 16);
        // Fast ROM needs both MEMSEL and a bank $80-$FF address.
        assert_eq!(bus_read_cycles(&[0xA9, 0x42], 0x80, true), 12);
        assert_eq!(bus_read_cycles(&[0xA9, 0x42], 0x80, false), 16);
        // Absolute WRAM read: three fetches plus one eight-clock data access.
        assert_eq!(bus_read_cycles(&[0xAD, 0x10, 0x00], 0x00, false), 32);
        // PPU register read: fetches are slow ROM, the $2100 data access is six.
        assert_eq!(bus_read_cycles(&[0xAD, 0x00, 0x21], 0x00, false), 30);
        // $4000-$41FF is the twelve-clock internal window.
        assert_eq!(bus_read_cycles(&[0xAD, 0x00, 0x40], 0x00, false), 36);
    }

    #[test]
    fn v_irq_reaches_the_cpu() {
        // CLI; NOP...  with the IRQ vector pointing back at $8000.
        let mut system = Snes::new(cartridge(&[0x58, 0xEA, 0xEA, 0xEA, 0xEA]));
        system.reset();
        {
            let mut bus = SnesBus {
                wram: &mut system.wram,
                cart: &mut system.cart,
                bsx: &mut system.bsx,
                st018: &mut system.st018,
                gsu: &mut system.gsu,
                dsp1: &mut system.dsp1,
                cx4: &mut system.cx4,
                sdd1: &mut system.sdd1,
                sa1: &mut system.sa1,
                spc7110: &mut system.spc7110,
                obc1: &mut system.obc1,
                msu1: &mut system.msu1,
                sharp_rtc: &mut system.sharp_rtc,
                sufami_turbo: &mut system.sufami_turbo,
                snes_mar: &mut system.snes_mar,
                clock: 0,
                snes_refresh: system.refresh_active,
                apu: &mut system.apu,
                ppu: &mut system.ppu,
                ppu_hcounter: &system.ppu_hcounter,
                ppu_hcounter_line: &system.ppu_hcounter_line,
                dma: &mut system.dma,
                io: &mut system.io,
                nmi_enable: &mut system.nmi_enable,
                nmi_flag: &mut system.nmi_flag,
                nmi_line: &mut system.nmi_line,
                nmi_hold: &mut system.nmi_hold,
                nmi_lock: &mut system.nmi_lock,
                fast_rom: &mut system.fast_rom,
                wram_port: &mut system.wram_port,
                vblank: false,
                hblank: false,
            };
            bus.write(0x4209, 10);
            bus.write(0x4200, 0x20);
        }
        // The handler starts with `CLI`, so I must be set again by the time the
        // IRQ at line 10 has been serviced.
        let mut guard = 0;
        while system.ppu.line() < 20 && guard < 2_000_000 {
            system.step();
            guard += 1;
        }
        assert!(system.cpu.flags.irq_disable, "V-IRQ was not serviced");
        assert!(system.ppu.line() >= 20);
    }

    #[test]
    fn v_irq_at_line_zero_asserts_at_hcounter_6() {
        // ares `irqPoll`: on the first scanline of a field, V is cleared at
        // hclock 2 rather than advancing at hclock 6, so a V=0 IRQ matches
        // the hcounter-6 poll, one poll before the normal hcounter-10 delay.
        let mut system = Snes::new(cartridge(&[0xEA; 64]));
        system.reset();
        system.ppu_hcounter = 0;
        system.ppu_hcounter_line = 0;
        system.irq_line = false;
        system.io.write(0x4200, 0);
        system.io.write(0x4209, 0);
        system.io.write(0x420A, 0);
        system.io.write(0x4200, 0x20);
        let mut seen = None;
        for _ in 0..250_000 {
            system.advance_peripherals(2);
            if system.irq_line {
                seen = Some((system.ppu.line(), system.ppu_hcounter));
                break;
            }
        }
        let (line, hcounter) = seen.expect("V-IRQ at line 0 never asserted");
        assert_eq!(line, 0);
        assert_eq!(hcounter, 6);
    }

    #[test]
    fn dma_writes_vram() {
        let mut system = Snes::new(cartridge(&[0xDB]));
        system.reset();
        system.ppu.write(0x2100, 0x80); // force blank for VRAM DMA
        system.wram_mut()[0x0100] = 0x12;
        system.wram_mut()[0x0101] = 0x34;
        system.wram_mut()[0x0102] = 0x56;
        system.wram_mut()[0x0103] = 0x78;
        {
            let mut bus = SnesBus {
                wram: &mut system.wram,
                cart: &mut system.cart,
                bsx: &mut system.bsx,
                st018: &mut system.st018,
                gsu: &mut system.gsu,
                dsp1: &mut system.dsp1,
                cx4: &mut system.cx4,
                sdd1: &mut system.sdd1,
                sa1: &mut system.sa1,
                spc7110: &mut system.spc7110,
                obc1: &mut system.obc1,
                msu1: &mut system.msu1,
                sharp_rtc: &mut system.sharp_rtc,
                sufami_turbo: &mut system.sufami_turbo,
                snes_mar: &mut system.snes_mar,
                clock: 0,
                snes_refresh: system.refresh_active,
                apu: &mut system.apu,
                ppu: &mut system.ppu,
                ppu_hcounter: &system.ppu_hcounter,
                ppu_hcounter_line: &system.ppu_hcounter_line,
                dma: &mut system.dma,
                io: &mut system.io,
                nmi_enable: &mut system.nmi_enable,
                nmi_flag: &mut system.nmi_flag,
                nmi_line: &mut system.nmi_line,
                nmi_hold: &mut system.nmi_hold,
                nmi_lock: &mut system.nmi_lock,
                fast_rom: &mut system.fast_rom,
                wram_port: &mut system.wram_port,
                vblank: false,
                hblank: false,
            };
            bus.write(0x2115, 0x80);
            bus.write(0x2116, 0x00);
            bus.write(0x2117, 0x00);
            bus.write(0x4300, 0x01);
            bus.write(0x4301, 0x18);
            bus.write(0x4302, 0x00);
            bus.write(0x4303, 0x01);
            bus.write(0x4304, 0x7E);
            bus.write(0x4305, 0x04);
            bus.write(0x4306, 0x00);
            bus.write(0x420B, 0x01);
        }
        let (channels, mask) = system.dma.take_pending().expect("DMA pending");
        {
            let mut bus = SnesBus {
                wram: &mut system.wram,
                cart: &mut system.cart,
                bsx: &mut system.bsx,
                st018: &mut system.st018,
                gsu: &mut system.gsu,
                dsp1: &mut system.dsp1,
                cx4: &mut system.cx4,
                sdd1: &mut system.sdd1,
                sa1: &mut system.sa1,
                spc7110: &mut system.spc7110,
                obc1: &mut system.obc1,
                msu1: &mut system.msu1,
                sharp_rtc: &mut system.sharp_rtc,
                sufami_turbo: &mut system.sufami_turbo,
                snes_mar: &mut system.snes_mar,
                clock: 0,
                snes_refresh: system.refresh_active,
                apu: &mut system.apu,
                ppu: &mut system.ppu,
                ppu_hcounter: &system.ppu_hcounter,
                ppu_hcounter_line: &system.ppu_hcounter_line,
                dma: &mut system.dma,
                io: &mut system.io,
                nmi_enable: &mut system.nmi_enable,
                nmi_flag: &mut system.nmi_flag,
                nmi_line: &mut system.nmi_line,
                nmi_hold: &mut system.nmi_hold,
                nmi_lock: &mut system.nmi_lock,
                fast_rom: &mut system.fast_rom,
                wram_port: &mut system.wram_port,
                vblank: false,
                hblank: false,
            };
            crate::dma::run(&channels, mask, &mut bus);
        }
        assert_eq!(system.ppu.vram_word(0), 0x3412);
        assert_eq!(system.ppu.vram_word(1), 0x7856);
    }

    #[test]
    fn dram_refresh_stalls_the_cpu_once_per_scanline() {
        // ares `CPU::step` refreshes WRAM once per scanline at the refresh
        // position as five 6+2 master-clock stalls, so the CPU loses 40 clocks
        // per line while the rest of the machine keeps running. ares tests
        // `hcounter() >= dramRefreshPosition` *after* ticking the step's
        // clocks, so the refresh belongs to the step that crosses the
        // position (before a read in that step samples the bus), not the next
        // access. Without it the CPU executes ~2.9% more work per frame than
        // the reference and the game loop drifts (Super Mario World's title
        // screen ran two frames ahead).
        let mut system = Snes::new(cartridge(&[0xDB]));
        let mut refreshes = 0;
        let mut crossing_seen = false;
        // Six scanlines starting from the reset-advanced hcounter (line 0,
        // hcounter 132 after `Cpu::reset`'s step(132)). Use two-clock slices
        // like the real CPU steps so the crossing step is observable.
        for _ in 0..(6 * 1364 / 2) {
            let hc_before = system.ppu_hcounter;
            let line_before = system.ppu_hcounter_line;
            let position = system.refresh_position;
            let extra = system.advance_peripherals(2);
            let hc_after = system.ppu_hcounter;
            if extra != 0 {
                assert_eq!(extra, DRAM_REFRESH_CLOCKS);
                refreshes += 1;
            }
            if system.ppu_hcounter_line == line_before
                && hc_before < position
                && hc_after >= position
            {
                assert_eq!(
                    extra, DRAM_REFRESH_CLOCKS,
                    "refresh must be charged in the step that crosses hcounter {position}"
                );
                crossing_seen = true;
            }
        }
        assert!(crossing_seen, "the refresh position was never crossed");
        assert_eq!(refreshes, 6, "one 40-clock refresh per scanline");
        assert_eq!(system.cpu_stall, 0);
    }

    #[test]
    fn joypad_auto_poll_starts_on_the_ares_counter_edge() {
        // ares `CPU::joypadEdge` runs on every `counter.cpu & 127 == 0` tick
        // and starts the sequence only at `vcounter == vdisp`, `counter.cpu &
        // 255 == 0`, and `hcounter` in 130..384. Start the counter at phase 128
        // so the first 256 boundary lands at hcounter 128 (outside the window)
        // and the next at hcounter 384 (inside it). The old fixed pre-dot 64
        // rule started much earlier, at hcounter ~256.
        let mut system = Snes::new(cartridge(&[0xDB]));
        system.reset();
        system.io.write(0x4200, 0x01);
        system.ppu.set_test_position(225, 0);
        system.ppu_hcounter_line = 225;
        system.ppu_hcounter = 0;
        system.counter_cpu = 128;
        system.auto_poll_started = false;
        system.clock = 0;
        let mut start = None;
        for _ in 0..300 {
            system.advance_peripherals(2);
            if start.is_none() && system.io.auto_poll_busy() {
                start = Some((
                    system.counter_cpu,
                    system.ppu_hcounter_line,
                    system.ppu_hcounter,
                ));
                break;
            }
        }
        assert_eq!(start, Some((512, 225, 384)));
    }

    #[test]
    fn refresh_position_uses_cpu_phase_at_the_line_wrap_event() {
        // ares `CPU::scanline()` arms `dramRefreshPosition` from
        // `counter.cpu & 7` at the hcounter-0 wrap, which can happen partway
        // through a CPU step. Use a step that wraps 4 clocks before its end so
        // the event phase and end-of-slice phase differ by 4.
        let mut system = Snes::new(cartridge(&[0xDB]));
        let line_len = u32::from(system.ppu.line_dots()) * 4;
        system.ppu_hcounter_line = 261;
        system.ppu_hcounter = line_len - 4;
        system.counter_cpu = 10;
        system.clock = 100;
        system.refresh_done = true;
        system.refresh_position = 999;
        let extra = system.advance_peripherals(8);
        assert_eq!(extra, 0);
        assert_eq!(system.ppu_hcounter_line, 0);
        assert_eq!(system.ppu_hcounter, 4);
        // Event phase = 10 + 4 = 14 -> 14 & 7 = 6 -> 538 - 6 = 532.
        // Slice-end phase would be 18 & 7 = 2 -> 536.
        assert_eq!(system.refresh_position, 532);
    }

    #[test]
    fn hdma_edge_arms_then_runs_past_trigger() {
        // ares `CPU::dmaEdge`: at hcounter == hdmaPosition the request is not
        // eligible yet (age 0); the first edge past the position only sets
        // dmaActive, and the next edge transfers. The cost is rounded with
        // the paying access's wait state.
        let mut system = Snes::new(cartridge(&[0xDB]));
        system.counter_cpu = 0;
        system.hdma_pending_cost = 24;
        system.hdma_pending_line = 1;
        system.hdma_pending_mask = 0x01;
        system.ppu_hcounter = HDMA_RUN_POSITION;
        assert_eq!(system.take_hdma_pending(6), 0);
        assert_eq!(system.hdma_pending_line, 1, "age 0 must not arm");
        assert_eq!(
            system.hdma_pending_mask, 0x01,
            "age 0 must not consume the mask"
        );
        system.ppu_hcounter = HDMA_RUN_POSITION + 14;
        assert_eq!(system.take_hdma_pending(6), 0, "first edge arms only");
        assert_eq!(system.hdma_pending_line, 1 | HDMA_PENDING_ARMED);
        assert_eq!(system.hdma_pending_mask, 0x01, "arming keeps the mask");
        assert_eq!(system.take_hdma_pending(6), 36, "second edge runs");
        assert_eq!(system.hdma_pending_cost, 0);
        assert_eq!(system.hdma_pending_line, 0);
        assert_eq!(system.hdma_pending_mask, 0);
    }

    fn inline_hdma_dma_fixture(size: u16, hdma_enable: u8) -> Snes {
        let mut system = Snes::new(cartridge(&[0xDB]));
        system.reset();
        system.counter_cpu = 0;
        system.clock = 0;
        // Start 16 clocks before the run trigger so the whole-cycle edge sees
        // age 0, the channel setup edge age 8, and the first byte edge age 16.
        system.ppu_hcounter = HDMA_RUN_POSITION - 16;
        system.ppu_hcounter_line = 100;
        system.refresh_done = true;
        system.hdma_run_done = true;
        system.hdma_setup_done = true;
        system.dma.trigger_cycles = 8;
        system.dma.write(0x4300, 0x00); // A->B, increment, one byte per transfer
        system.dma.write(0x4301, 0x22); // CGDATA
        system.dma.write(0x4302, 0x00);
        system.dma.write(0x4303, 0x00);
        system.dma.write(0x4304, 0x7E); // WRAM $7E:0000
        system.dma.write(0x4305, size as u8);
        system.dma.write(0x4306, (size >> 8) as u8);
        system.dma.start(0x01);
        system.dma.set_hdma_enable(hdma_enable);
        system.dma_transfer = system.dma.begin_transfer();
        system.hdma_pending_cost = 16;
        system.hdma_pending_line = 5;
        // The HDMA participant mask captured before the transfers ran.
        system.hdma_pending_mask = hdma_enable;
        system
    }

    #[test]
    fn inline_hdma_waits_for_the_dma_transferring_age_gate() {
        // ares `CPU::dmaEdge`: before the channel loop (`dmaTransferring=0`) a
        // pending HDMA request needs age != 0, but inside the loop it needs
        // age >= 16. The inline path consumes the raw queued cost without the
        // calibrated single-line replacement.
        let mut system = inline_hdma_dma_fixture(1, 0x40);
        let cycles = system.run_dma(0);
        // whole 16 + setup 8 + byte 8 + inline (align 8 + raw 16) + post 8.
        assert_eq!(cycles, 64);
        assert_eq!(system.hdma_pending_cost, 0);
        assert_eq!(system.hdma_pending_line, 0);
        assert_eq!(system.ppu_hcounter, HDMA_RUN_POSITION + 48);
    }

    #[test]
    fn inline_hdma_pauses_a_same_channel_dma_and_rounds_the_stall() {
        // When HDMA runs inline, ares `Channel::hdmaTransfer` clears
        // `dmaEnable` on HDMA-active channels, pausing a general-purpose DMA on
        // the same channel. Clearing the last enabled channel rounds the stall
        // inside `dmaEdge`, and the outer DMA post step rounds it again.
        let mut system = inline_hdma_dma_fixture(4, 0x01);
        let cycles = system.run_dma(0);
        // whole 16 + setup 8 + byte 8 + inline (align 8 + raw 16 + trailing 8)
        // + post 8. Only the first byte is transferred before the pause.
        assert_eq!(cycles, 72);
        assert_eq!(system.dma.channel(0).size, 3);
        assert_eq!(system.dma.channel(0).source, 0x0001);
        assert_eq!(system.hdma_pending_cost, 0);
        assert_eq!(system.hdma_pending_line, 0);
    }

    #[test]
    fn hdma_line_pauses_a_same_channel_general_dma_when_its_block_completes() {
        // ares `dmaRun` calls `hdmaTransfer` before `hdmaAdvance`: the
        // participant mask is sampled while the channel is still active,
        // before the line's final block marks it completed. A 4-byte
        // general DMA on the same channel in flight during that line must
        // still be paused, even though the line completes the HDMA channel.
        let mut system = Snes::new(cartridge(&[0x80, 0xFE])); // BRA -2
        system.reset();
        system.dma.write(0x4300, 0x00); // direct, one byte per line
        system.dma.write(0x4301, 0x22); // CGDATA
        system.dma.write(0x4302, 0x00);
        system.dma.write(0x4303, 0x00);
        system.dma.write(0x4304, 0x7E); // table at WRAM $7E:0000
        system.dma.set_hdma_enable(0x01);
        system.wram[0x0000] = 0x01; // one-line block
        system.wram[0x0001] = 0x55;
        system.wram[0x0002] = 0x00; // end of table

        // Run frame setup at line 0 (hdma setup runs at hcounter 12+ on
        // line 0), stopping before the line-0 run trigger at dot 275.
        let line_len = u32::from(system.ppu.line_dots()) * 4;
        system.clock = 0;
        system.counter_cpu = 0;
        system.ppu_hcounter = line_len - 4;
        system.ppu_hcounter_line = 261;
        system.refresh_done = true;
        system.refresh_position = 538;
        system.hdma_run_done = true;
        system.hdma_setup_done = true;
        let mut guard = 0;
        while (system.ppu_hcounter_line != 0 || system.ppu_hcounter < 24) && guard < 2000 {
            system.step();
            guard += 1;
        }
        assert_eq!(system.ppu_hcounter_line, 0);
        assert_eq!(
            system.dma.hdma_active_mask(),
            0x01,
            "line 0 setup loads the one-line block"
        );
        // The real line's dot-275 trigger lands at hcounter 1100 while the
        // general DMA is in its channel-setup step, so the inline HDMA edge
        // pays before any byte moves and pauses this same-channel transfer
        // with all 4 bytes still queued.
        system.ppu.set_test_position(1, 269);
        system.ppu_hcounter = 1076;
        system.ppu_hcounter_line = 1;
        system.ppu_credit = 0;
        system.counter_cpu = 0;
        system.clock = 0;
        system.hdma_run_done = false;
        // 4-byte general DMA on the same channel, armed before the line runs.
        system.dma.write(0x4300, 0x00); // A->B, increment, one byte per transfer
        system.dma.write(0x4301, 0x22); // CGDATA
        system.dma.write(0x4302, 0x40);
        system.dma.write(0x4303, 0x00);
        system.dma.write(0x4304, 0x7E); // WRAM $7E:0040
        system.dma.write(0x4305, 4);
        system.dma.write(0x4306, 0);
        system.dma.trigger_cycles = 8;
        system.dma.start(0x01);
        system.dma_transfer = system.dma.begin_transfer();
        system.run_dma(0);
        assert_eq!(
            system.dma.hdma_active_mask(),
            0,
            "the line's final block completes the channel"
        );
        assert_eq!(
            system.dma.channel(0).size,
            4,
            "the HDMA line must pause the same-channel general DMA before a byte moves"
        );
        assert_eq!(system.dma.channel(0).source, 0x0040);
        assert!(
            system.dma_transfer.is_none(),
            "the paused transfer must drain out of run_dma"
        );
        assert_eq!(system.hdma_pending_cost, 0);
        assert_eq!(system.hdma_pending_mask, 0);
    }

    #[test]
    fn inline_hdma_preserves_a_finished_channels_live_indirect_pointer() {
        // General-DMA channel 0 finishes while channel 1 continues. A later
        // HDMA line/reload on channel 0 updates its live indirect pointer
        // (the shared transferSize/indirectAddress union). Channel 0 is no
        // longer in the transfer mask, so HDMA must still record ownership
        // of it or commit_transfer overwrites the pointer with channel 0's
        // drained count (0).
        let mut system = Snes::new(cartridge(&[0x80, 0xFE])); // BRA -2
        system.reset();
        system.dma.write(0x4300, 0x40); // indirect HDMA, one byte per line
        system.dma.write(0x4301, 0x22); // CGDATA
        system.dma.write(0x4302, 0x00);
        system.dma.write(0x4303, 0x00);
        system.dma.write(0x4304, 0x7E); // table at WRAM $7E:0000
        system.dma.write(0x4307, 0x7E); // indirect bank $7E
        system.dma.set_hdma_enable(0x01);
        system.wram[0x0000] = 0x01; // one-line block
        system.wram[0x0001] = 0x00;
        system.wram[0x0002] = 0x20; // indirect pointer $2000
        system.wram[0x0003] = 0x02; // next block two lines
        system.wram[0x0004] = 0x00;
        system.wram[0x0005] = 0x30; // next indirect pointer $3000
        system.wram[0x0006] = 0x00; // end of table
        system.wram[0x2000] = 0x55;
        system.wram[0x3000] = 0x66;

        // Run the line-0 HDMA setup so channel 0 has its block loaded.
        let line_len = u32::from(system.ppu.line_dots()) * 4;
        system.clock = 0;
        system.counter_cpu = 0;
        system.ppu_hcounter = line_len - 4;
        system.ppu_hcounter_line = 261;
        system.refresh_done = true;
        system.refresh_position = 538;
        system.hdma_run_done = true;
        system.hdma_setup_done = true;
        let mut guard = 0;
        while (system.ppu_hcounter_line != 0 || system.ppu_hcounter < 24) && guard < 2000 {
            system.step();
            guard += 1;
        }
        assert_eq!(
            system.dma.hdma_active_mask(),
            0x01,
            "line 0 setup loads the one-line block"
        );
        assert_eq!(system.dma.hdma_cursor(0).1, 0x2000);
        // The line-0 setup cost was already paid by the loop above; clear any
        // leftover pending payment so it cannot pause the general DMA early.
        system.hdma_pending_cost = 0;
        system.hdma_pending_line = 0;
        system.hdma_pending_mask = 0;
        system.refresh_done = true;
        system.refresh_active = false;

        // Line 1: the dot-275 HDMA line triggers while the two-channel
        // general DMA is running. Channel 0 transfers one byte and finishes;
        // channel 1 keeps the transfer open past the HDMA payment edge.
        system.ppu.set_test_position(1, 269);
        system.ppu_hcounter = 1076;
        system.ppu_hcounter_line = 1;
        system.ppu_credit = 0;
        system.counter_cpu = 0;
        system.clock = 0;
        system.hdma_run_done = false;
        system.dma.write(0x4300, 0x40); // indirect, A->B, one byte per transfer
        system.dma.write(0x4301, 0x22); // CGDATA
        system.dma.write(0x4302, 0x40);
        system.dma.write(0x4303, 0x00);
        system.dma.write(0x4304, 0x7E); // WRAM $7E:0040
        system.dma.write(0x4305, 1); // channel 0 finishes after one byte
        system.dma.write(0x4306, 0);
        system.dma.write(0x4310, 0x00); // channel 1 A->B, increment
        system.dma.write(0x4311, 0x22);
        system.dma.write(0x4312, 0x50);
        system.dma.write(0x4313, 0x00);
        system.dma.write(0x4314, 0x7E); // WRAM $7E:0050
        system.dma.write(0x4315, 8);
        system.dma.write(0x4316, 0);
        system.dma.trigger_cycles = 8;
        system.dma.start(0x03);
        system.dma_transfer = system.dma.begin_transfer();
        system.run_dma(0);

        // The line's HDMA reload advanced channel 0's indirect pointer to
        // $3000; the general-DMA commit must not overwrite it with 0.
        assert_eq!(
            system.dma.hdma_cursor(0).1,
            0x3000,
            "commit_transfer must preserve the HDMA-owned indirect pointer"
        );
        assert_eq!(system.dma.channel(0).size, 0x3000);
        assert_eq!(system.dma.channel(0).source, 0x0041);
        assert_eq!(system.hdma_pending_cost, 0);
    }

    #[test]
    fn hdma_line_pointer_survives_a_same_channel_general_dma_byte_before_the_age_edge() {
        // The dot-275 HDMA line runs at hcounter 1100 while a same-channel
        // general DMA is already in its byte phase. Its reload advances the
        // shared transferSize/indirectAddress union to $3000, but the inline
        // HDMA edge waits for age >= 16, so the general DMA's next byte
        // (age 8) still publishes into the live register file. That byte must
        // not overwrite the HDMA-owned pointer, and commit_transfer must not
        // replace it with the snapshot's drained count either.
        let mut system = Snes::new(cartridge(&[0x80, 0xFE])); // BRA -2
        system.reset();
        system.dma.write(0x4300, 0x40); // indirect HDMA, one byte per line
        system.dma.write(0x4301, 0x22); // CGDATA
        system.dma.write(0x4302, 0x00);
        system.dma.write(0x4303, 0x00);
        system.dma.write(0x4304, 0x7E); // table at WRAM $7E:0000
        system.dma.write(0x4307, 0x7E); // indirect bank $7E
        system.dma.set_hdma_enable(0x01);
        system.wram[0x0000] = 0x01; // one-line block
        system.wram[0x0001] = 0x00;
        system.wram[0x0002] = 0x20; // indirect pointer $2000
        system.wram[0x0003] = 0x02; // next block two lines
        system.wram[0x0004] = 0x00;
        system.wram[0x0005] = 0x30; // next indirect pointer $3000
        system.wram[0x0006] = 0x00; // end of table
        system.wram[0x2000] = 0x55;
        system.wram[0x3000] = 0x66;

        // Run the line-0 HDMA setup so channel 0 has its first block loaded.
        let line_len = u32::from(system.ppu.line_dots()) * 4;
        system.clock = 0;
        system.counter_cpu = 0;
        system.ppu_hcounter = line_len - 4;
        system.ppu_hcounter_line = 261;
        system.refresh_done = true;
        system.refresh_position = 538;
        system.hdma_run_done = true;
        system.hdma_setup_done = true;
        let mut guard = 0;
        while (system.ppu_hcounter_line != 0 || system.ppu_hcounter < 24) && guard < 2000 {
            system.step();
            guard += 1;
        }
        assert_eq!(
            system.dma.hdma_active_mask(),
            0x01,
            "line 0 setup loads the one-line block"
        );
        assert_eq!(system.dma.hdma_cursor(0).1, 0x2000);
        // The line-0 setup cost was already paid by the loop above; clear any
        // leftover pending payment so it cannot pause the general DMA early.
        system.hdma_pending_cost = 0;
        system.hdma_pending_line = 0;
        system.hdma_pending_mask = 0;
        system.refresh_done = true;
        system.refresh_active = false;

        // Line 1, dot 268 (hcounter 1072): whole charge (16) -> 1088,
        // channel setup (8) -> 1096, first byte (8) -> 1104 with the dot-275
        // HDMA line trigger inside that step. The second byte then runs from
        // hcounter 1104 to 1112, age 8 < 16, and finishes the transfer.
        system.ppu.set_test_position(1, 268);
        system.ppu_hcounter = 1072;
        system.ppu_hcounter_line = 1;
        system.ppu_credit = 0;
        system.counter_cpu = 0;
        system.clock = 0;
        system.hdma_run_done = false;
        system.dma.write(0x4300, 0x40); // indirect bit for the line reload
        system.dma.write(0x4301, 0x22); // CGDATA
        system.dma.write(0x4302, 0x40);
        system.dma.write(0x4303, 0x00);
        system.dma.write(0x4304, 0x7E); // WRAM $7E:0040
        system.dma.write(0x4305, 2); // two bytes: one before the line, one after
        system.dma.write(0x4306, 0);
        system.dma.trigger_cycles = 8;
        system.dma.start(0x01);
        system.dma_transfer = system.dma.begin_transfer();
        system.run_dma(0);

        assert_eq!(
            system.dma.hdma_cursor(0),
            (0x0006, 0x3000, 2, false),
            "the line reload advances the HDMA pointer to $3000"
        );
        assert_eq!(
            system.dma.channel(0).size,
            0x3000,
            "the age<16 general-DMA byte must not overwrite the HDMA pointer"
        );
        assert_eq!(
            system.dma.channel(0).source,
            0x0042,
            "both general-DMA bytes moved"
        );
        assert!(
            system.hdma_pending_cost > 0,
            "the HDMA cost is still unpaid: the byte landed before the age-16 edge"
        );
    }

    #[test]
    fn hdma_pending_costs_accumulate_until_paid() {
        // Two HDMA completions before the CPU reaches a payment edge (for
        // example during a long general-purpose DMA stall) must both be paid.
        let mut system = Snes::new(cartridge(&[0xDB]));
        system.counter_cpu = 0;
        system.queue_hdma_pending(24, 5, 0x01);
        system.queue_hdma_pending(24, 6, 0x02);
        assert_eq!(system.hdma_pending_cost, 48);
        assert_eq!(system.hdma_pending_line, 6 | HDMA_PENDING_MULTI);
        assert_eq!(system.hdma_pending_mask, 0x03, "later queues OR the mask");

        system.ppu_hcounter = HDMA_RUN_POSITION;
        assert_eq!(system.take_hdma_pending(6), 0, "age 0 must not arm");
        system.ppu_hcounter = HDMA_RUN_POSITION + 14;
        assert_eq!(system.take_hdma_pending(6), 0, "first edge arms only");
        assert_eq!(
            system.hdma_pending_line,
            6 | HDMA_PENDING_MULTI | HDMA_PENDING_ARMED
        );
        // pending 48 -> dma_clock = 8 + 48 = 56; wait 6 -> 56 + 4 = 60.
        assert_eq!(system.take_hdma_pending(6), 60);
        assert_eq!(system.hdma_pending_cost, 0);
        assert_eq!(system.hdma_pending_line, 0);
        assert_eq!(system.hdma_pending_mask, 0);
    }

    #[test]
    fn calibrated_hdma_keeps_single_line_but_not_multi() {
        let mut single = Snes::new(cartridge(&[0xDB]));
        single.smw_calibrated = true;
        single.hdma_phase = 0;
        single.counter_cpu = 0;
        single.queue_hdma_pending(24, 1, 0x01);
        single.ppu_hcounter = HDMA_RUN_POSITION + 14;
        assert_eq!(single.take_hdma_pending(6), 0);
        assert_eq!(
            single.take_hdma_pending(6),
            hdma_calibration::table(0)[1],
            "single-line calibrated cost is preserved"
        );

        let mut multi = Snes::new(cartridge(&[0xDB]));
        multi.smw_calibrated = true;
        multi.hdma_phase = 0;
        multi.counter_cpu = 0;
        multi.queue_hdma_pending(24, 1, 0x01);
        multi.queue_hdma_pending(24, 2, 0x01);
        multi.ppu_hcounter = HDMA_RUN_POSITION + 14;
        assert_eq!(multi.take_hdma_pending(6), 0);
        assert_eq!(
            multi.take_hdma_pending(6),
            60,
            "multi-pending falls back to the accumulated raw total"
        );
    }

    #[test]
    fn hdma_idle_edge_advances_apu_peer() {
        // An HDMA steal paid on an internal idle cycle must also advance the
        // S-SMP actor by those clocks; otherwise the APU falls behind the
        // S-CPU clock at every idle-edge HDMA payment.
        let mut baseline = Snes::new(cartridge(&[0xEA]));
        baseline.reset();
        let before = baseline.apu.units;
        baseline.step();
        let baseline_units = baseline.apu.units - before;

        let mut system = Snes::new(cartridge(&[0xEA]));
        system.reset();
        system.hdma_run_done = true;
        system.hdma_pending_cost = 24;
        system.hdma_pending_line = 20;
        system.hdma_pending_mask = 0x10;
        system.ppu_hcounter = HDMA_RUN_POSITION + 14;
        system.refresh_done = true;
        system.refresh_position = 538;
        let before = system.apu.units;
        system.step();
        let with_hdma = system.apu.units - before;
        assert!(
            with_hdma > baseline_units,
            "IdleEdge HDMA clocks must advance the APU peer (baseline {baseline_units}, with HDMA {with_hdma})"
        );
    }

    #[test]
    fn hdma_apu_port_writes_reach_the_step_apu_actor() {
        // N-Warp Daisakusen's SPC polls port 0 for 0xF7, delivered by HDMA
        // channel 7 (DMAP $04, BBAD $40, A1T $5148, A1B $7E) writing
        // F7 00 00 7F to $2140-$2143 every visible line. The real APU lives
        // in the step's actor peer, so HDMA writes must reach it instead of
        // the placeholder left in `self.apu`.
        let mut system = Snes::new(cartridge(&[0x80, 0xFE])); // BRA -2
        system.reset();
        system.dma.write(0x4370, 0x04); // A->B, direct, mode 4 (4 bytes/line)
        system.dma.write(0x4371, 0x40); // B-bus $2140
        system.dma.write(0x4372, 0x48);
        system.dma.write(0x4373, 0x51); // A-bus $7E:5148
        system.dma.write(0x4374, 0x7E);
        system.dma.set_hdma_enable(0x80);
        // One-line block: F7 00 00 7F, then a zero count ends the table.
        system.wram[0x5148] = 0x01;
        system.wram[0x5149..0x514D].copy_from_slice(&[0xF7, 0x00, 0x00, 0x7F]);
        system.wram[0x514D] = 0x00;
        // Position just before the hcounter-0 wrap so line 0 runs HDMA setup
        // and then the visible-line run trigger at dot 276.
        let line_len = u32::from(system.ppu.line_dots()) * 4;
        system.clock = 0;
        system.counter_cpu = 0;
        system.ppu_hcounter = line_len - 4;
        system.ppu_hcounter_line = 261;
        system.refresh_done = true;
        system.refresh_position = 538;
        system.hdma_run_done = true;
        system.hdma_setup_done = true;
        system.hdma_pending_cost = 0;
        system.hdma_pending_line = 0;
        system.hdma_pending_mask = 0;
        let mut guard = 0;
        while system.ppu_hcounter_line != 1 && guard < 2000 {
            system.step();
            guard += 1;
        }
        assert_eq!(
            system.ppu_hcounter_line, 1,
            "fixture must step across line 0's HDMA trigger"
        );
        assert_eq!(system.apu.apu_port(0), 0xF7);
        assert_eq!(system.apu.apu_port(1), 0x00);
        assert_eq!(system.apu.apu_port(2), 0x00);
        assert_eq!(system.apu.apu_port(3), 0x7F);
    }

    #[test]
    fn hdma_peer_writes_apply_in_clock_order_while_parked() {
        let mut system = Snes::new(cartridge(&[0xDB]));
        system.reset();
        let mut actor_coro = crate::apu::new_apu_coroutine();
        let apu = std::mem::take(&mut system.apu);
        let mut peer = ApuPeer {
            coro: &mut actor_coro,
            apu: Some(Box::new(apu)),
            waiting: Some(u64::MAX),
            parked_clocks: 0,
        };
        system.hdma_apu_writes.push_back((10, 0, 0x11));
        system.hdma_apu_writes.push_back((20, 1, 0x22));
        system.hdma_apu_writes.push_back((25, 0, 0x33));
        system.hdma_apu_writes.push_back((30, 2, 0x44));
        let rate = system.region.master_clock();
        system.advance_peer_with_hdma_writes(&mut peer, 30, 0, rate);
        assert_eq!(peer.parked_clocks, 30, "every sub-window must accumulate");
        assert_eq!(peer.apu.as_ref().expect("APU idle").apu_port(0), 0x33);
        assert_eq!(peer.apu.as_ref().expect("APU idle").apu_port(1), 0x22);
        assert_eq!(
            system.hdma_apu_writes.len(),
            1,
            "a write at the window end stays buffered for the next window"
        );
        assert_eq!(peer.apu.as_ref().expect("APU idle").apu_port(2), 0);
        system.advance_peer_with_hdma_writes(&mut peer, 10, 30, rate);
        assert_eq!(peer.parked_clocks, 40);
        assert_eq!(peer.apu.as_ref().expect("APU idle").apu_port(2), 0x44);
        assert!(system.hdma_apu_writes.is_empty());
        system.apu = *peer.apu.take().expect("APU idle");
        system.apu_actor.0 = Some(actor_coro);
    }

    #[test]
    fn reset_clears_timing_phase() {
        let mut system = Snes::new(cartridge(&[0xDB]));
        system.counter_cpu = 123;
        system.ppu_hcounter = 456;
        system.ppu_hcounter_line = 7;
        system.refresh_done = true;
        system.refresh_position = 999;
        system.refresh_pending = true;
        system.nmi_hold = 3;
        system.nmi_line_clock = 42;
        system.hdma_pending_cost = 55;
        system.hdma_pending_line = 9;
        system.hdma_pending_mask = 0x05;
        system.hdma_run_done = true;
        system.hdma_phase = 6;
        system.dma_extra_clocks = 77;
        system.cpu_stall = 88;
        system.reset();
        assert_eq!(system.counter_cpu, system.clock);
        assert_eq!(system.ppu_hcounter, system.clock as u32);
        assert_eq!(system.ppu_hcounter_line, 0);
        assert_eq!(system.refresh_position, 538);
        assert!(!system.refresh_done);
        assert!(!system.refresh_pending);
        assert_eq!(system.nmi_hold, 0);
        assert_eq!(system.nmi_line_clock, 0);
        assert_eq!(system.hdma_pending_cost, 0);
        assert_eq!(system.hdma_pending_line, 0);
        assert_eq!(system.hdma_pending_mask, 0);
        assert!(!system.hdma_run_done);
        assert_eq!(system.hdma_phase, 0);
        assert_eq!(system.dma_extra_clocks, 0);
        assert_eq!(system.cpu_stall, 0);
    }

    #[test]
    fn dma_stalls_match_the_byte_rate() {
        struct CountBus {
            bytes: usize,
        }
        impl DmaBus for CountBus {
            fn read_a(&mut self, _address: u32) -> u8 {
                0x5A
            }
            fn write_a(&mut self, _address: u32, _value: u8) {}
            fn read_b(&mut self, _address: u8) -> u8 {
                0
            }
            fn write_b(&mut self, _address: u8, _value: u8) {
                self.bytes += 1;
            }
        }
        let mut dma = Dma::new();
        dma.write(0x4300, 0x00);
        dma.write(0x4301, 0x04);
        dma.write(0x4302, 0x00);
        dma.write(0x4303, 0x01);
        dma.write(0x4304, 0x7E);
        dma.write(0x4305, 0x04);
        dma.write(0x4306, 0x00);
        dma.start(0x01);
        let (channels, mask) = dma.take_pending().expect("DMA pending");
        let mut bus = CountBus { bytes: 0 };
        let cycles = crate::dma::run(&channels, mask, &mut bus);
        assert_eq!(bus.bytes, 4);
        // ares: one eight-clock cycle per trigger, one per channel setup, then
        // eight master clocks per byte.
        assert_eq!(cycles, 48);
    }

    #[test]
    fn dma_writes_cgram() {
        let mut system = Snes::new(cartridge(&[0xDB]));
        system.reset();
        for (index, value) in [0x1F, 0x00, 0xE0, 0x03].into_iter().enumerate() {
            system.wram_mut()[0x0100 + index] = value;
        }
        {
            let mut bus = SnesBus {
                wram: &mut system.wram,
                cart: &mut system.cart,
                bsx: &mut system.bsx,
                st018: &mut system.st018,
                gsu: &mut system.gsu,
                dsp1: &mut system.dsp1,
                cx4: &mut system.cx4,
                sdd1: &mut system.sdd1,
                sa1: &mut system.sa1,
                spc7110: &mut system.spc7110,
                obc1: &mut system.obc1,
                msu1: &mut system.msu1,
                sharp_rtc: &mut system.sharp_rtc,
                sufami_turbo: &mut system.sufami_turbo,
                snes_mar: &mut system.snes_mar,
                clock: 0,
                snes_refresh: system.refresh_active,
                apu: &mut system.apu,
                ppu: &mut system.ppu,
                ppu_hcounter: &system.ppu_hcounter,
                ppu_hcounter_line: &system.ppu_hcounter_line,
                dma: &mut system.dma,
                io: &mut system.io,
                nmi_enable: &mut system.nmi_enable,
                nmi_flag: &mut system.nmi_flag,
                nmi_line: &mut system.nmi_line,
                nmi_hold: &mut system.nmi_hold,
                nmi_lock: &mut system.nmi_lock,
                fast_rom: &mut system.fast_rom,
                wram_port: &mut system.wram_port,
                vblank: false,
                hblank: false,
            };
            bus.write(0x2121, 0x00);
            bus.write(0x4300, 0x00);
            bus.write(0x4301, 0x22);
            bus.write(0x4302, 0x00);
            bus.write(0x4303, 0x01);
            bus.write(0x4304, 0x7E);
            bus.write(0x4305, 0x04);
            bus.write(0x4306, 0x00);
            bus.write(0x420B, 0x01);
        }
        let (channels, mask) = system.dma.take_pending().expect("DMA pending");
        {
            let mut bus = SnesBus {
                wram: &mut system.wram,
                cart: &mut system.cart,
                bsx: &mut system.bsx,
                st018: &mut system.st018,
                gsu: &mut system.gsu,
                dsp1: &mut system.dsp1,
                cx4: &mut system.cx4,
                sdd1: &mut system.sdd1,
                sa1: &mut system.sa1,
                spc7110: &mut system.spc7110,
                obc1: &mut system.obc1,
                msu1: &mut system.msu1,
                sharp_rtc: &mut system.sharp_rtc,
                sufami_turbo: &mut system.sufami_turbo,
                snes_mar: &mut system.snes_mar,
                clock: 0,
                snes_refresh: system.refresh_active,
                apu: &mut system.apu,
                ppu: &mut system.ppu,
                ppu_hcounter: &system.ppu_hcounter,
                ppu_hcounter_line: &system.ppu_hcounter_line,
                dma: &mut system.dma,
                io: &mut system.io,
                nmi_enable: &mut system.nmi_enable,
                nmi_flag: &mut system.nmi_flag,
                nmi_line: &mut system.nmi_line,
                nmi_hold: &mut system.nmi_hold,
                nmi_lock: &mut system.nmi_lock,
                fast_rom: &mut system.fast_rom,
                wram_port: &mut system.wram_port,
                vblank: false,
                hblank: false,
            };
            crate::dma::run(&channels, mask, &mut bus);
        }
        assert_eq!(system.ppu.cgram_word(0), 0x001F);
        assert_eq!(system.ppu.cgram_word(1), 0x03E0);
    }

    /// A `$2180` transfer longer than a frame must finish before the next
    /// instruction's bus writes, exactly as on hardware.
    ///
    /// Jungle Book's boot code zeroes work RAM with two long `$2180` DMAs and
    /// retargets `WMADD` between them (`$7E:2000`, then `$7F:0000`). When the
    /// first transfer was parked at a frame boundary and the S-CPU was allowed
    /// to run, the retarget landed mid-transfer: the remaining bytes went to
    /// `$7E:0000-$046A`, zeroing direct page and stack, and the second transfer
    /// started late, so the game returned from a subroutine to `$00:0000` and
    /// never drew a frame.
    #[test]
    fn dma_across_a_frame_boundary_finishes_before_the_next_instruction() {
        // `$2180` fixed-source memset of `$7E:2000..$7E:FFFE` with the ROM byte
        // at `$00:BBDE` (zero). Every value is written with an 8-bit store so
        // the program needs no register-width switch.
        const SETUP: [u8; 57] = [
            0xE2, 0x20, // SEP #$20 (8-bit accumulator)
            0xA9, 0x00, // LDA #$00
            0x8D, 0x83, 0x21, // STA $2183 (WMADD high = 0)
            0xA9, 0x20, // LDA #$20
            0x8D, 0x82, 0x21, // STA $2182 (WMADD mid = $20)
            0xA9, 0x00, // LDA #$00
            0x8D, 0x81, 0x21, // STA $2181 (WMADD = $2000)
            0xA9, 0x08, // LDA #$08 (one byte, fixed source)
            0x8D, 0x00, 0x43, // STA $4300
            0xA9, 0x80, // LDA #$80
            0x8D, 0x01, 0x43, // STA $4301 ($2180)
            0xA9, 0xDE, // LDA #$DE
            0x8D, 0x02, 0x43, // STA $4302
            0xA9, 0xBB, // LDA #$BB
            0x8D, 0x03, 0x43, // STA $4303
            0xA9, 0x00, // LDA #$00
            0x8D, 0x04, 0x43, // STA $4304 (bank 0)
            0xA9, 0xFF, // LDA #$FF
            0x8D, 0x05, 0x43, // STA $4305 (size = $DFFF)
            0xA9, 0xDF, // LDA #$DF
            0x8D, 0x06, 0x43, // STA $4306
            0xA9, 0x01, // LDA #$01
            0x8D, 0x0B, 0x42, // STA $420B (start)
        ];
        fn run_program(body: &[u8]) -> Snes {
            let mut code = SETUP.to_vec();
            code.extend_from_slice(body);
            let mut system = Snes::new(cartridge(&code));
            system.reset();
            system.wram_mut()[..0x2000].fill(0xAA);
            system.wram_mut()[0x1_0000..].fill(0xAA);
            let mut steps = 0;
            while (!system.cpu.stp || system.dma_transfer.is_some() || system.dma_pause.is_some())
                && steps < 100_000
            {
                system.step();
                steps += 1;
            }
            assert!(system.cpu.stp, "program did not reach STP");
            assert!(
                system.dma_transfer.is_none(),
                "a general-purpose DMA is still pending after STP"
            );
            assert!(
                system.ppu.debug_frame > 0,
                "the transfer did not cross a frame boundary (the test no longer exercises the park)"
            );
            system
        }

        // The transfer starts inside the instruction that follows `$420B` and
        // stalls the CPU (parking at frame boundaries so each frame is
        // presented): WMADD advanced by exactly the transfer length
        // ($2000 + $DFFF) and the whole range was written.
        let system = run_program(&[
            0xA9, 0x00, // LDA #$00
            0xDB, // STP
        ]);
        assert_eq!(
            system.wram_port, 0xFFFF,
            "WMADD did not advance by the transfer length"
        );
        assert!(
            system.wram()[0x2000..0xFFFF].iter().all(|&byte| byte == 0),
            "the transfer did not fill $7E:2000-$7E:FFFE"
        );
        assert!(
            system.wram()[..0x2000].iter().all(|&byte| byte == 0xAA),
            "$7E:0000-$1FFF was written by a transfer that had already finished"
        );

        // Now the Jungle Book shape: the port write is the instruction the
        // transfer starts in, so it must wait for the last byte. Under the old
        // park/resume it landed mid-transfer and the tail went to `$7E:010B`,
        // zeroing direct page and stack.
        let system = run_program(&[
            0x8D, 0x82, 0x21, // STA $2182 (mid := 1; must wait for the transfer)
            0xA9, 0x00, // LDA #$00
            0x8D, 0x82, 0x21, // STA $2182 (mid := 0)
            0x8D, 0x81, 0x21, // STA $2181 (low := 0)
            0xA9, 0x01, // LDA #$01
            0x8D, 0x83, 0x21, // STA $2183 (WMADD = $10000)
            0xA9, 0x00, // LDA #$00
            0x8D, 0x05, 0x43, // STA $4305 (size = 0, i.e. 65,536)
            0x8D, 0x06, 0x43, // STA $4306
            0xA9, 0x01, // LDA #$01
            0x8D, 0x0B, 0x42, // STA $420B (second transfer)
            0xDB, // STP
        ]);
        assert!(
            system.wram()[..0x2000].iter().all(|&byte| byte == 0xAA),
            "the retarget write landed in the middle of the first transfer"
        );
        assert!(
            system.wram()[0x2000..0xFFFF].iter().all(|&byte| byte == 0),
            "the first transfer did not fill $7E:2000-$7E:FFFE"
        );
        assert!(
            system.wram()[0x1_0000..].iter().all(|&byte| byte == 0),
            "the second transfer did not fill $7F:0000-$7F:FFFF"
        );
        assert_eq!(
            system.wram_port, 0,
            "the two transfers did not write exactly their own ranges"
        );
    }

    const DMA_FRAME_SETUP: [u8; 57] = [
        0xE2, 0x20, // SEP #$20
        0xA9, 0x00, 0x8D, 0x83, 0x21, // WMADD high = 0
        0xA9, 0x20, 0x8D, 0x82, 0x21, // WMADD mid = $20
        0xA9, 0x00, 0x8D, 0x81, 0x21, // WMADD = $2000
        0xA9, 0x08, 0x8D, 0x00, 0x43, // fixed-source, one byte
        0xA9, 0x80, 0x8D, 0x01, 0x43, // target $2180
        0xA9, 0xDE, 0x8D, 0x02, 0x43, 0xA9, 0xBB, 0x8D, 0x03, 0x43, 0xA9, 0x00, 0x8D, 0x04, 0x43,
        0xA9, 0xFF, 0x8D, 0x05, 0x43, // size = $DFFF
        0xA9, 0xDF, 0x8D, 0x06, 0x43, 0xA9, 0x01, 0x8D, 0x0B, 0x42, // start DMA
    ];

    fn dma_frame_cartridge() -> Cartridge {
        let mut code = DMA_FRAME_SETUP.to_vec();
        code.extend_from_slice(&[0xA9, 0x00, 0xDB]); // LDA #$00; STP
        cartridge(&code)
    }

    fn dma_frame_fixture() -> Snes {
        let mut system = Snes::new(dma_frame_cartridge());
        system.reset();
        system
    }

    fn step_to_first_frame_park(system: &mut Snes) {
        for _ in 0..100_000 {
            system.step();
            if system.dma_pause.is_some() && system.ppu.frame_ready() {
                return;
            }
        }
        panic!("long DMA fixture did not reach a frame-boundary park");
    }

    #[test]
    fn cloned_snes_resumes_dma_park_identically() {
        let mut system = dma_frame_fixture();
        step_to_first_frame_park(&mut system);
        assert!(system.dma_pause.is_some());
        assert!(system.dma_transfer.is_some());

        let mut clone = system.clone();
        let mut steps = 0;
        while (!system.cpu.stp || system.dma_transfer.is_some() || system.dma_pause.is_some())
            && steps < 100_000
        {
            let original_cycles = system.step();
            let clone_cycles = clone.step();
            assert_eq!(
                original_cycles, clone_cycles,
                "clone step cycles diverged while resuming the DMA park"
            );
            assert_eq!(
                system, clone,
                "clone state diverged while resuming the DMA park"
            );
            steps += 1;
        }
        assert!(system.cpu.stp, "original did not finish");
        assert!(clone.cpu.stp, "clone did not finish");
        assert_eq!(system, clone);
    }

    #[test]
    fn save_state_resumes_dma_park_identically() {
        let mut system = dma_frame_fixture();
        step_to_first_frame_park(&mut system);
        let saved = system.save_state();
        let snapshot = system.snapshot();

        let mut restored = Snes::new(dma_frame_cartridge());
        restored.reset();
        restored.load_state(&saved).expect("load state at DMA park");
        assert_eq!(restored.snapshot(), snapshot);
        assert_eq!(restored.wram(), system.wram());
        assert_eq!(restored.cpu, system.cpu);
        assert_eq!(restored.clock, system.clock);
        assert_eq!(restored.cpu.pc_address(), system.cpu.pc_address());

        let mut steps = 0;
        while (!system.cpu.stp || system.dma_transfer.is_some() || system.dma_pause.is_some())
            && steps < 100_000
        {
            let original_cycles = system.step();
            let restored_cycles = restored.step();
            assert_eq!(
                original_cycles, restored_cycles,
                "loaded state cycles diverged while resuming the DMA park"
            );
            assert_eq!(
                restored.snapshot(),
                system.snapshot(),
                "loaded state diverged while resuming the DMA park"
            );
            steps += 1;
        }
        assert!(system.cpu.stp, "original did not finish");
        assert!(restored.cpu.stp, "restored state did not finish");
        assert_eq!(restored.wram(), system.wram());
        assert_eq!(restored.cpu.pc_address(), system.cpu.pc_address());
        assert_eq!(restored.clock, system.clock);
        assert_eq!(restored.cpu.cycles, restored.clock);
        assert_eq!(restored.snapshot(), system.snapshot());
    }

    #[test]
    fn dma_park_resume_preserves_instruction_live_pc() {
        let mut system = dma_frame_fixture();
        step_to_first_frame_park(&mut system);
        let parked_live_pc = system.live_pc;
        assert_ne!(system.cpu.pc_address(), parked_live_pc);

        system.step();
        assert!(
            system.dma_pause.is_none(),
            "fixture transfer should finish on the first resume step"
        );
        assert_eq!(
            system.live_pc, parked_live_pc,
            "resuming a parked instruction must not rerun the instruction-start prologue"
        );
    }

    #[test]
    fn dma_waiting_slice_writes_apu_port_latches() {
        let mut system = Snes::new(cartridge(&[0x42, 0xEA]));
        system.reset();
        system.dma.write(0x4300, 0x00); // incrementing source
        system.dma.write(0x4301, 0x40); // B-bus $2140 (APU port 0)
        system.dma.write(0x4302, 0x00);
        system.dma.write(0x4303, 0x80); // source $00:8000
        system.dma.write(0x4304, 0x00);
        system.dma.write(0x4305, 0x01);
        system.dma.write(0x4306, 0x00);
        system.dma.start(0x01);

        let mut actor_coro = crate::apu::new_apu_coroutine();
        let mut apu = std::mem::take(&mut system.apu);
        apu.cpu_write(0, 0xA5);
        let mut peer = ApuPeer {
            coro: &mut actor_coro,
            apu: Some(Box::new(apu)),
            waiting: Some(u64::MAX),
            parked_clocks: 0,
        };
        system.apu_actor_driven = true;
        let rate = system.region.master_clock();
        let cost = system.dma_edge_run_with_peer(&mut peer, rate);
        assert!(cost > 0);
        assert_eq!(
            peer.apu.as_ref().expect("APU idle").apu_port(0),
            0x42,
            "DMA write to $2140 must reach the APU holding the port latches"
        );
        assert!(
            system.apu_actor_driven,
            "waiting DMA slice must not clear apu_actor_driven"
        );
        system.apu = *peer.apu.take().expect("APU idle");
        system.apu_actor.0 = Some(actor_coro);
    }

    /// A DMA that crosses a frame boundary must return control to the caller
    /// at that boundary with `frame_ready` set, not complete the transfer and
    /// hide the completed frame inside a single `step()`.
    ///
    /// Yam Yam retargets long DMAs during its fade and used to lose whole
    /// frame presentations this way, making the captured frame depend on DMA
    /// timing (one brightness step ahead of ares at frame 119).
    #[test]
    fn dma_frame_boundary_park_is_visible_to_step() {
        const SETUP: [u8; 57] = [
            0xE2, 0x20, // SEP #$20
            0xA9, 0x00, 0x8D, 0x83, 0x21, // WMADD high = 0
            0xA9, 0x20, 0x8D, 0x82, 0x21, // WMADD mid = $20
            0xA9, 0x00, 0x8D, 0x81, 0x21, // WMADD = $2000
            0xA9, 0x08, 0x8D, 0x00, 0x43, // fixed-source, one byte
            0xA9, 0x80, 0x8D, 0x01, 0x43, // target $2180
            0xA9, 0xDE, 0x8D, 0x02, 0x43, 0xA9, 0xBB, 0x8D, 0x03, 0x43, 0xA9, 0x00, 0x8D, 0x04,
            0x43, // bank 0
            0xA9, 0xFF, 0x8D, 0x05, 0x43, // size = $DFFF
            0xA9, 0xDF, 0x8D, 0x06, 0x43, 0xA9, 0x01, 0x8D, 0x0B, 0x42, // start DMA
        ];
        let mut code = SETUP.to_vec();
        code.extend_from_slice(&[0xA9, 0x00, 0xDB]); // LDA #$00; STP
        let mut system = Snes::new(cartridge(&code));
        system.reset();
        assert_eq!(system.cpu.cycles, system.clock);
        let mut boundary_seen = false;
        let mut steps = 0;
        while !system.cpu.stp && steps < 100_000 {
            let clock_before = system.clock;
            let frame_before = system.ppu.debug_frame;
            let cycles = system.step();
            let frames = system.ppu.debug_frame - frame_before;
            assert!(
                frames <= 1,
                "one step advanced the PPU across {frames} frame boundaries"
            );
            if frames == 1 {
                boundary_seen = true;
                assert!(
                    system.ppu.frame_ready(),
                    "frame boundary crossed without frame_ready"
                );
                assert!(
                    system.dma_transfer.is_some(),
                    "step ran the DMA past the frame boundary instead of parking it"
                );
                system.ppu.acknowledge_frame();
            }
            assert_eq!(
                u64::from(cycles),
                system.clock - clock_before,
                "step cycles must equal the advanced master clock"
            );
            assert_eq!(
                system.cpu.cycles, system.clock,
                "cpu.cycles must track the system clock across a DMA park"
            );
            steps += 1;
        }
        assert!(system.cpu.stp, "program did not reach STP");
        assert!(boundary_seen, "test program did not cross a frame boundary");
        assert!(
            system.dma_transfer.is_none(),
            "a general-purpose DMA is still pending after STP"
        );
    }

    /// A finished transfer leaves its end address in `A1T` and a drained
    /// `DAS` behind, because ares runs the transfer on the channel register
    /// file itself (`Channel::dmaRun` increments `sourceAddress` and the
    /// `--transferSize` in its loop condition zeroes the count).
    ///
    /// Earth Defense Force depends on it: `$06:8057` stores a block's start to
    /// `$4302`, DMAs the block, reads `$4302` back to find the byte after it,
    /// and repeats until that byte is zero. With the original address still in
    /// the register the list never advances, the PPU mode is never programmed
    /// and the screen stays blank at `brightness=15`.
    #[test]
    fn dma_publishes_the_advanced_source_and_drained_count() {
        fn run_program(body: &[u8]) -> Snes {
            let mut system = Snes::new(cartridge(body));
            system.reset();
            let mut steps = 0;
            while !system.cpu.stp && steps < 100_000 {
                system.step();
                steps += 1;
            }
            assert!(system.cpu.stp, "program did not reach STP");
            system
        }

        // Mode 0 (incrementing) transfer of four bytes from `$7E:0100` to
        // `$2118`, then publish `A1T`/`DAS` into zero page.
        let system = run_program(&[
            0xA9, 0x00, 0x8D, 0x00, 0x43, // LDA #$00 / STA $4300
            0xA9, 0x18, 0x8D, 0x01, 0x43, // LDA #$18 / STA $4301 ($2118)
            0xA9, 0x00, 0x8D, 0x02, 0x43, // A1T low = $00
            0xA9, 0x01, 0x8D, 0x03, 0x43, // A1T high = $01 -> $7E:0100
            0xA9, 0x7E, 0x8D, 0x04, 0x43, // A1B = $7E
            0xA9, 0x04, 0x8D, 0x05, 0x43, // DAS low = 4
            0xA9, 0x00, 0x8D, 0x06, 0x43, // DAS high = 0
            0xA9, 0x01, 0x8D, 0x0B, 0x42, // STA $420B (start channel 0)
            0xAD, 0x02, 0x43, 0x85, 0x10, // LDA $4302 / STA $10
            0xAD, 0x03, 0x43, 0x85, 0x11, // LDA $4303 / STA $11
            0xAD, 0x05, 0x43, 0x85, 0x12, // LDA $4305 / STA $12
            0xAD, 0x06, 0x43, 0x85, 0x13, // LDA $4306 / STA $13
            0xDB, // STP
        ]);
        assert_eq!(
            &system.wram()[0x10..0x14],
            &[0x04, 0x01, 0x00, 0x00],
            "A1T must advance to $0104 and DAS must read 0 after the transfer"
        );

        // Fixed-source (control bit 3): the address stays put, the count still
        // drains, so a game can tell a completed transfer from a pending one.
        let system = run_program(&[
            0xA9, 0x08, 0x8D, 0x00, 0x43, // LDA #$08 / STA $4300 (fixed source)
            0xA9, 0x18, 0x8D, 0x01, 0x43, // LDA #$18 / STA $4301 ($2118)
            0xA9, 0x00, 0x8D, 0x02, 0x43, // A1T low = $00
            0xA9, 0x01, 0x8D, 0x03, 0x43, // A1T high = $01 -> $7E:0100
            0xA9, 0x7E, 0x8D, 0x04, 0x43, // A1B = $7E
            0xA9, 0x02, 0x8D, 0x05, 0x43, // DAS low = 2
            0xA9, 0x00, 0x8D, 0x06, 0x43, // DAS high = 0
            0xA9, 0x01, 0x8D, 0x0B, 0x42, // STA $420B (start channel 0)
            0xAD, 0x02, 0x43, 0x85, 0x10, // LDA $4302 / STA $10
            0xAD, 0x03, 0x43, 0x85, 0x11, // LDA $4303 / STA $11
            0xAD, 0x05, 0x43, 0x85, 0x12, // LDA $4305 / STA $12
            0xDB, // STP
        ]);
        assert_eq!(
            &system.wram()[0x10..0x13],
            &[0x00, 0x01, 0x00],
            "a fixed-source transfer must leave A1T alone and still drain DAS"
        );
    }

    #[test]
    fn header_type_is_exposed() {
        let cartridge = cartridge(&[0xDB]);
        let header: &RomHeader = cartridge.header();
        assert_eq!(header.declared_sram_size, Some(0x2000));
        assert!(header.has_battery());
    }

    /// ares' NMI window, driven one two-clock slice at a time so the poll
    /// cadence is observable rather than swallowed by a longer bus access.
    ///
    /// ares `nmiPoll` runs on every `hcounter & 2` tick: the vblank edge sets
    /// `nmiHold` at hcounter 2 and lowers it at hcounter 6, so `nmiTransition`
    /// is asserted six clocks into the scanline. `rdnmi` only clears the latch
    /// once `nmiHold` is low.
    #[test]
    fn nmi_hold_window_matches_ares_timing() {
        let mut system = Snes::new(cartridge(&[0xEA; 64]));
        system.reset();
        // Enable NMI directly; a `$4200` write also arms `nmi_lock`, which is
        // not what this test is about.
        system.nmi_enable = true;

        // Drive the PPU (which ticks once per four clocks) up to the vblank
        // edge. The latch lands at the end of a two-clock slice.
        let mut guard = 0u32;
        while !system.nmi_flag {
            system.advance_peripherals(2);
            guard += 1;
            assert!(guard < 200_000, "vblank NMI never latched");
        }
        let rise = system.clock;

        // (a) The `$4210` latch is visible from the rise.
        assert_eq!(
            system.read(0x00_4210, 0) & 0x80,
            0x80,
            "$4210.r7 must read 1 from the rise"
        );
        // (c) A read inside the hold returns 1 and leaves the latch set; ares
        // `rdnmi` clears it only once `nmiHold` is low.
        assert_eq!(
            system.read(0x00_4210, 0) & 0x80,
            0x80,
            "$4210.r7 must stay 1 for a second read inside the hold"
        );

        // (b) The NMI transition is raised at hcounter 6, four clocks after
        // the hcounter-2 poll that set the visible latch. It is latched into
        // `nmi_pending` on the CPU's next bus access (ares `lastCycle`), not
        // by the PPU advance itself.
        let mut transition_at = None;
        while system.clock < rise + 8 {
            system.advance_peripherals(2);
            if system.nmi_line {
                transition_at = Some(system.clock);
                break;
            }
        }
        assert_eq!(transition_at, Some(rise + 4));
        assert!(!system.cpu.nmi_pending);
        assert_eq!(system.step(), 16, "NOP takes the idleIRQ bus-read cycle");
        assert_eq!(system.cpu.pc, 0x8001, "the pending NMI follows the NOP");
        assert!(system.cpu.nmi_pending);
    }

    #[test]
    fn nmi_flag_waits_for_the_hcounter_2_poll() {
        // ares `nmiPoll` raises the visible `$4210.r7` latch (`nmiLine`) at
        // the first `hcounter & 2` poll after the line boundary, using
        // `vcounter(2) >= vdisp`. The line-boundary clock itself is hcounter 0
        // and must not expose the flag yet.
        let mut system = Snes::new(cartridge(&[0xEA; 64]));
        system.reset();
        let mut prev_line = system.ppu.line();
        let mut seen = false;
        for _ in 0..200_000 {
            system.advance_peripherals(2);
            let line = system.ppu.line();
            if line != prev_line && line == system.ppu.vdisp() {
                assert!(
                    !system.nmi_flag,
                    "$4210.r7 must not rise at the line boundary (hcounter 0)"
                );
                system.advance_peripherals(2);
                assert!(
                    system.nmi_flag,
                    "$4210.r7 must rise at the hcounter 2 nmiPoll"
                );
                seen = true;
                break;
            }
            prev_line = line;
        }
        assert!(seen, "never crossed the vblank line boundary");
    }

    #[test]
    fn save_state_preserves_the_nmi_hold_window() {
        let mut system = Snes::new(cartridge(&[0xEA; 64]));
        system.reset();
        system.nmi_enable = true;
        let mut guard = 0u32;
        while !system.nmi_flag {
            system.advance_peripherals(2);
            guard += 1;
            assert!(guard < 200_000, "vblank NMI never latched");
        }
        let rise = system.clock;
        assert!(system.nmi_hold > 0, "save must be inside the NMI hold");
        let saved = system.save_state();

        let mut restored = Snes::new(cartridge(&[0xEA; 64]));
        restored.reset();
        restored.load_state(&saved).expect("load state");
        assert_eq!(restored.snapshot(), system.snapshot());
        assert_eq!(restored.nmi_hold, system.nmi_hold);
        assert_eq!(restored.nmi_line_clock, system.nmi_line_clock);

        let mut system_transition = None;
        let mut restored_transition = None;
        while system.clock < rise + 10 {
            system.advance_peripherals(2);
            restored.advance_peripherals(2);
            if system.nmi_line {
                system_transition = Some(system.clock);
            }
            if restored.nmi_line {
                restored_transition = Some(restored.clock);
            }
            if system_transition.is_some() && restored_transition.is_some() {
                break;
            }
        }
        assert_eq!(system_transition, Some(rise + 4));
        assert_eq!(restored_transition, system_transition);
    }

    #[test]
    fn sta_4200_lock_defers_nmi_rising_during_the_instruction() {
        // STA $4200; NOP; NOP. NMI is already enabled and the vblank hold
        // expires during the STA's final write access, after its last-cycle
        // test but while the write sets ares `irqLock`. The transition must be
        // left unconsumed at that boundary, the NOP must execute, and only then
        // is the NMI taken.
        let mut system = Snes::new(cartridge(&[0x8D, 0x00, 0x42, 0xEA, 0xEA, 0xEA]));
        system.reset();
        while !system.ppu.in_vblank() {
            system.advance_peripherals(2);
        }
        system.nmi_enable = true;
        system.nmi_line = false;
        system.cpu.nmi_pending = false;
        system.nmi_lock = false;
        system.nmi_hold = 1;
        // Opcode and two address fetches take 24 clocks; the hold expires six
        // clocks into the final write access that follows them.
        system.nmi_line_clock = system.clock + 20;
        assert_eq!(system.cpu.pc, 0x8000);

        system.step(); // STA $4200
        assert_eq!(system.cpu.pc, 0x8003);
        assert!(system.nmi_line, "the NMI transition must stay pending");
        assert!(system.nmi_lock, "the $4200 write must set irqLock");
        assert!(
            !system.cpu.nmi_pending,
            "the locked boundary must not consume it"
        );

        system.step(); // NOP
        assert_eq!(system.cpu.pc, 0x8004);
        assert!(system.cpu.nmi_pending, "the NOP executes before the NMI");

        system.step(); // NMI service
        assert_ne!(system.cpu.pc, 0x8005);
    }

    #[test]
    fn nmi_edge_latches_on_the_cpu_last_cycle_not_the_boundary() {
        // ares `lastCycle` tests the NMI transition before an instruction's
        // final cycle. A transition already waiting at the opcode fetch makes
        // `idleIRQ` choose the bus-read cycle (8 clocks) instead of an internal
        // idle (6), while the NMI itself is taken at the next boundary.
        let mut system = Snes::new(cartridge(&[0xEA; 64]));
        system.reset();
        system.cpu.nmi_pending = false;
        system.nmi_line = true;
        system.nmi_lock = false;
        assert_eq!(system.step(), 16);
        assert_eq!(system.cpu.pc, 0x8001);
        assert!(system.cpu.nmi_pending);
    }
}
