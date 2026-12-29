//! Whole-console wiring (A4): cartridge + CPU + PPU + APU.
//!
//! [`System`] implements [`CpuBus`] directly, so the CPU, PPU and APU advance
//! from the same cycle stream. It covers the NES memory map, OAM DMA, DMC
//! sample fetches, controller shift registers and frame/audio capture.

use crate::apu::Apu;
use crate::bus::CpuBus;
use crate::cart::{CartError, Cartridge, Mirroring, WorkRam};
use crate::clock::Timing;
use crate::cpu::Cpu;
use crate::ppu::{Ppu, PpuModel};
#[cfg(feature = "cheats")]
use crate::types::Cheat;
#[cfg(feature = "debug")]
use crate::types::DebugSpace;
use crate::types::{AudioFilterModel, AudioQuality, AudioSource, PpuResetBehavior, RamClear};
use std::io::Write;

/// Largest accepted save-state blob.
pub const MAX_STATE_BYTES: usize = 64 * 1024 * 1024;

/// Current state-format magic written by [`System::save_state`].
#[cfg(feature = "save-states")]
const STATE_MAGIC: &[u8; 8] = b"UNKOST25";

/// Previous state-format magic still accepted by [`System::load_state`].
///
/// The `UNKOST24` payload is a valid prefix of `UNKOST25` for every mapper;
/// only the Coolboy mapper state gained two appended `$A001` flag bytes, and
/// its loader defaults those missing flags to enabled/unprotected.
#[cfg(feature = "save-states")]
const LEGACY_STATE_MAGIC: &[u8; 8] = b"UNKOST24";

/// CPU clock in Hz (NTSC).
pub const CPU_HZ: f64 = 1_789_773.0;

/// Diagnostic CPU bus logger using the ares probe line format.
struct BusTrace {
    writer: Box<dyn Write>,
}

impl BusTrace {
    #[inline]
    fn record_read(&mut self, address: u16, value: u8, pc: u16) {
        // A diagnostic writer; a broken trace file must not stop emulation.
        let _ = writeln!(self.writer, "R {address:04X} {value:02X} pc={pc:04X}");
    }

    #[inline]
    fn record_write(&mut self, address: u16, value: u8, pc: u16) {
        let _ = writeln!(self.writer, "W {address:04X} {value:02X} pc={pc:04X}");
    }
}

/// One in-flight CPU cycle for [`CpuCycleTrace`].
struct CpuCycleRecord {
    cpu_cycle: u64,
    address: u16,
    write: bool,
    data: u8,
}

/// Diagnostic per-cycle CPU trace shared with the ares probe.
///
/// One ASCII line per CPU cycle, with no padding:
///
/// ```text
/// <cpu_cycle> <addr:04X> <rw> <data:02X> <opcode:02X> <pc:04X>
/// ```
///
/// `cpu_cycle` counts from 1 at the first instruction cycle after the reset
/// vector is fetched. `addr`/`rw`/`data` describe the bus access this cycle
/// (an internal cycle that performs no access records `0000 R 00`). `opcode`
/// is the byte fetched by the instruction's first cycle (`00` for an
/// interrupt sequence, which fetches no opcode) and `pc` is that
/// instruction's start PC. `None` unless `UNKO_CPU_CYCLE_TRACE` names a path,
/// so the disabled path is one `Option` check per cycle.
struct CpuCycleTrace {
    writer: Box<dyn Write>,
    started: bool,
    base_cycle: u64,
    instr_pc: u16,
    opcode: u8,
    expect_opcode: bool,
    pending: Option<CpuCycleRecord>,
}

impl CpuCycleTrace {
    /// Marks the start of an instruction at `pc`.
    fn begin_instruction(&mut self, pc: u16, cycle_count: u64) {
        if !self.started {
            self.started = true;
            self.base_cycle = cycle_count;
        }
        self.instr_pc = pc;
        self.opcode = 0;
        self.expect_opcode = true;
    }

    /// Captures the bus access for one cycle.
    fn begin_cycle(&mut self, cycle_count: u64, address: Option<u16>, write: Option<u8>) {
        if !self.started {
            return;
        }
        self.pending = Some(CpuCycleRecord {
            cpu_cycle: cycle_count.wrapping_sub(self.base_cycle),
            address: address.unwrap_or(0),
            write: write.is_some(),
            data: write.unwrap_or(0),
        });
    }

    /// Fills in a read value and captures the opcode fetched by cycle one.
    fn note_read(&mut self, address: u16, value: u8) {
        if !self.started {
            return;
        }
        if self.expect_opcode && address == self.instr_pc {
            self.opcode = value;
            self.expect_opcode = false;
        }
        if let Some(pending) = &mut self.pending {
            if !pending.write {
                pending.data = value;
            }
        }
    }

    /// Emits the pending cycle with a read value supplied by the DMA engine.
    ///
    /// A DMC fetch replaces the CPU's own read with a halt read at the same
    /// address, so the value never reaches `note_read` through the normal bus
    /// path. Emitting here keeps the cycle in the trace with the byte the CPU
    /// actually saw.
    fn emit_pending_read(&mut self, value: u8) {
        if !self.started {
            return;
        }
        let Some(mut pending) = self.pending.take() else {
            return;
        };
        if !pending.write {
            pending.data = value;
            if self.expect_opcode && pending.address == self.instr_pc {
                self.opcode = value;
                self.expect_opcode = false;
            }
        }
        self.write_record(&pending);
    }

    /// Emits one cycle stolen by a DMC fetch at absolute `cycle_count`.
    ///
    /// The halt cycle is covered by `emit_pending_read`; the alignment and
    /// sample-read cycles have no CPU record of their own, so the trace writes
    /// them directly. Without this the documented per-cycle stream loses the
    /// cycles the CPU was halted for, and the comparator reports the following
    /// cycles shifted by the stall length.
    fn emit_dma_cycle(&mut self, cycle_count: u64, address: u16, value: u8) {
        if !self.started {
            return;
        }
        self.write_record(&CpuCycleRecord {
            cpu_cycle: cycle_count.wrapping_sub(self.base_cycle),
            address,
            write: false,
            data: value,
        });
    }

    /// Emits the pending cycle. Called from `end_cycle` after the bus access.
    fn end_cycle(&mut self) {
        let Some(pending) = self.pending.take() else {
            return;
        };
        self.write_record(&pending);
    }

    fn write_record(&mut self, record: &CpuCycleRecord) {
        // A diagnostic writer; a broken trace file must not stop emulation.
        let _ = writeln!(
            self.writer,
            "{} {:04X} {} {:02X} {:02X} {:04X}",
            record.cpu_cycle,
            record.address,
            if record.write { 'W' } else { 'R' },
            record.data,
            self.opcode,
            self.instr_pc,
        );
    }
}

/// Destination for the diagnostic MMC3 IRQ log.
///
/// `UNKO_MMC3_IRQ_LOG`, when set to a path, collects one line per MMC3
/// counter-register write (`$C000`/`$C001`/`$E000`/`$E001`) and one per IRQ
/// assertion, carrying the PPU position and the counter state:
///
/// ```text
/// W <addr> <value> f=<frame> y=<scanline> x=<dot> latch=<n> cnt=<n> reload=<0|1> en=<0|1>
/// IRQ f=<frame> y=<scanline> x=<dot> latch=<n> cnt=<n> reload=<0|1> en=<0|1>
/// ```
///
/// The ares build has a matching `ARES_MMC3_IRQ_LOG` probe (position and
/// counter only). Diagnostic only; nothing is recorded when the variable is
/// unset.
fn mmc3_irq_log(
    kind: &str,
    frame: u64,
    scanline: u16,
    dot: u16,
    state: Option<(u8, u8, bool, bool)>,
) {
    use std::sync::{Mutex, OnceLock};
    static LOG: OnceLock<Option<Mutex<std::fs::File>>> = OnceLock::new();
    let Some(log) = LOG
        .get_or_init(|| {
            std::env::var_os("UNKO_MMC3_IRQ_LOG")
                .and_then(|path| {
                    std::fs::OpenOptions::new()
                        .create(true)
                        .append(true)
                        .open(path)
                        .ok()
                })
                .map(Mutex::new)
        })
        .as_ref()
    else {
        return;
    };
    let (latch, cnt, reload, en) = state.unwrap_or((0, 0, false, false));
    if let Ok(mut log) = log.lock() {
        let _ = writeln!(
            log,
            "{kind} f={frame} y={scanline} x={dot} latch={latch} cnt={cnt} reload={} en={}",
            u8::from(reload),
            u8::from(en),
        );
    }
}

/// Diagnostic per-instruction CPU cycle logger.
///
/// Emits `<instruction_index> <cpu_cycle> <PC hex>` at the start of every
/// instruction, where `cpu_cycle` is the cumulative CPU cycle count since
/// reset.
struct CycleTrace {
    writer: Box<dyn Write>,
    /// Index written into the next line.
    index: u64,
}

/// Size of one canonical frame-state record (see [`System::start_frame_state_dump`]).
///
/// The layout is documented on [`System::start_frame_state_dump`] and in the
/// `unko trace --frame-state` help text.
pub const FRAME_STATE_RECORD_LEN: usize = 2112;

/// Diagnostic writer for canonical per-frame state records.
struct FrameStateDump {
    writer: Box<dyn Write>,
    /// Index written into the next record.
    frame: u32,
}

/// Per-CPU-cycle APU debug trace: `(cycle, APU channels + mix, expansion
/// channels)`.
#[cfg(feature = "apu-trace")]
type ApuTrace = Vec<(u64, [f32; 8], [f32; 8])>;

/// A whole NES console.
pub struct System {
    /// Cartridge and mapper state.
    pub cart: Cartridge,
    /// CPU.
    pub cpu: Cpu,
    /// PPU.
    pub ppu: Ppu,
    /// APU.
    pub apu: Apu,
    ram: [u8; 0x800],
    controllers: [u8; 4],
    /// Device attached to each controller port.
    devices: [PortDevice; 2],
    /// NES Zapper state per port (used when the device is [`PortDevice::Zapper`]).
    zapper: [Zapper; 2],
    /// PPU frame number of the last Zapper light reset.
    zapper_frame: u64,
    /// Whether any port currently has a Zapper attached.
    zapper_present: bool,
    /// Debug: per-CPU-cycle APU channel outputs collected between
    /// `start_apu_trace` and `take_apu_trace` (feature `apu-trace`).
    #[cfg(feature = "apu-trace")]
    apu_trace: Option<ApuTrace>,
    /// Debug: per-instruction CPU program counters collected between
    /// `start_exec_trace` and `take_exec_trace` (feature `apu-trace`).
    #[cfg(feature = "apu-trace")]
    exec_trace: Option<Vec<(u64, u16)>>,
    /// Debug: expansion-port `$4020-$FFFF` writes collected between
    /// `start_expansion_trace` and `take_expansion_trace`.
    #[cfg(feature = "apu-trace")]
    expansion_trace: Option<Vec<(u64, u16, u8)>>,
    /// Diagnostic: every CPU bus access in ares probe format. `None` unless
    /// [`System::start_bus_trace`] was called, so the disabled path is one
    /// `Option` check per access.
    bus_trace: Option<BusTrace>,
    /// Diagnostic: canonical per-frame state records. `None` unless
    /// [`System::start_frame_state_dump`] was called, so the disabled path is
    /// one `Option` check per frame.
    frame_state: Option<FrameStateDump>,
    /// Diagnostic: per-instruction CPU cycle lines. `None` unless
    /// [`System::start_cycle_trace`] was called, so the disabled path is one
    /// `Option` check per instruction.
    cycle_trace: Option<CycleTrace>,
    /// Diagnostic: per-cycle CPU bus trace. `None` unless
    /// `UNKO_CPU_CYCLE_TRACE` names a path, so the disabled path is one
    /// `Option` check per cycle.
    cpu_cycle_trace: Option<CpuCycleTrace>,
    strobe: bool,
    /// Famicom 3D shutter glasses attached (`$4016` bit 1 selects the field).
    stereo_enabled: bool,
    /// Last bit 1 written to `$4016`; 0 selects the left eye, 1 the right.
    stereo_latch: bool,
    /// Eye of the most recently completed field.
    stereo_eye: StereoEye,
    /// Bandai Karaoke Studio microphone input (`$6000-$7FFF` bit 2).
    bandai_microphone: bool,
    /// Vs. System coin/service/DIP state.
    vs_input: VsInput,
    /// Last `$4020-$5FFF` coin-counter latch (Vs. System).
    vs_coin_latch: bool,
    /// Frames remaining on the Vs. coin contact pulse.
    vs_coin_frames: u8,
    /// Regional timing (NTSC/PAL/Dendy).
    timing: Timing,
    /// Master-clock credit for fractional PPU dots per CPU cycle.
    ppu_credit: u32,
    /// Opt-in phase-locked CPU/PPU stepping (UNKO_PPU_STEPPING=phase-locked).
    ///
    /// Off by default, which keeps the historical two-before/rest-after split
    /// byte-identical. When on, the PPU advances from a cumulative dot schedule
    /// and the CPU bus access lands on the cycle-start dot, matching ares.
    phase_locked: bool,
    /// The ares-style timeline switch (UNKO_CPU_PPU_INTERLEAVE=ares).
    ///
    /// Route A stage 2. When set, the interleave is the cumulative schedule
    /// with the bus access at the measured ares tick, and the whole-cycle
    /// origin lever is not available: the tick is a property of the timeline,
    /// not a tunable residual. The timeline is the same cumulative arithmetic
    /// as the phase-locked model (one master dot clock, a rational number of
    /// dots per CPU cycle, the PPU consuming its dots after the access); it is
    /// NTSC-only because the event dots and odd-frame parity are calibrated to
    /// the RP2C02. Off by default, so the split stepper is byte-identical.
    ares_timeline: bool,
    /// Per-dot ownership switch (UNKO_CPU_PPU_OWNERSHIP=ares).
    ///
    /// Route A stage 3. The CPU and PPU advance on one master timeline: the
    /// CPU clock moves 12 ticks per cycle and each executed PPU dot costs 4
    /// ticks. The odd-frame skip executes no dot and therefore costs no master
    /// time, which is the ares behaviour the cumulative-dot schedule misses.
    /// NTSC-only and off by default.
    ownership: bool,
    /// CPU master clock (12 ticks per CPU cycle) after the last accounted
    /// cycle.
    ownership_cpu: u64,
    /// PPU master clock (4 ticks per executed dot). A skipped dot does not
    /// advance it, so the next cycle has to run one extra dot to catch up.
    ownership_ppu: u64,
    /// CPU cycles the phase-locked scheduler has accounted for.
    phase_cycles: u64,
    /// PPU dots the phase-locked scheduler has advanced.
    phase_dots: u64,
    /// Whole-CPU-cycle lag of the phase-locked PPU origin.
    ///
    /// Diagnostic lever (UNKO_PPU_ORIGIN_SHIFT): the dot-phase comparison
    /// reports a constant whole-cycle residual between unko's CPU cycle
    /// counter and ares' at the same PPU dot. Moving the schedule origin by
    /// that many CPU cycles (three NTSC dots each) is the only way to express
    /// it without touching a dot constant. Negative values make the PPU lag the
    /// CPU; zero is the measured model. The value is ignored unless the
    /// phase-locked stepper is active, and a positive value is not supported:
    /// leading the PPU at power-on would re-origin the first frame, which moves
    /// the frame boundary the event logs align on.
    phase_origin: i32,
    /// A normal CPU cycle whose scheduled PPU dots are delivered in end_cycle.
    phase_cycle_pending: bool,
    /// Global CPU cycle phase (get/put).
    phase: bool,
    shift: [u8; 2],
    /// Non-gamepad controller state (paddle, mat, keyboard, Four Score).
    peripherals: Peripherals,
    audio: Vec<f32>,
    audio_rate: f32,
    resampler: crate::resampler::Resampler,
    /// The first executed CPU cycle precedes the reference's first sampled
    /// cycle; its audio sample is dropped once so the resampler phase lines
    /// up (verified against the reference FDS stream).
    drop_leading_audio_sample: bool,
    /// Host audio preferences (never part of a save state).
    audio_quality: AudioQuality,
    audio_filters: AudioFilterModel,
    /// `[pulse1, pulse2, triangle, noise, dmc, expansion]` gains.
    channel_gains: [f32; 6],
    /// Which sources reach the mixer (host preference).
    audio_source: AudioSource,
    /// Work-RAM fill used by the next soft reset.
    ram_clear: RamClear,
    /// PPU register behaviour on soft reset.
    ppu_reset: PpuResetBehavior,
    /// Active cheat overlay (host preference, not serialized).
    #[cfg(feature = "cheats")]
    cheats: Vec<Cheat>,
    /// Whether the mapper clocks its IRQ counter from PPU A12.
    has_mmc3_a12: bool,
    open_bus: u8,
    /// Internal 2A03 data bus (drives $4015 bit 5, not the external bus).
    internal_bus: u8,
    stall_cycles: u32,
    /// The reset sequence already completed the power-on frame, so the first
    /// `run_frame` reports that frame without executing another one.
    first_frame_pending: bool,
    rmw_dummy: bool,
    /// A DMA used the bus on the current CPU cycle.
    dma_event: bool,
    cpu_pc: u16,
    /// DMC fetch state carried out of an OAM transfer that ended first.
    dmc_carry: u8,
    /// CPU program counter, used for APU register activation during OAM DMA.
    /// PPU dots still owed at the end of a split CPU cycle.
    end_dots: u8,
    /// CPU cycles seen by the bus (MMC1 serial-write spacing).
    cycle_count: u64,
    /// PPU scanline at the start of the current split cycle.
    dma: Option<Dma>,
}

#[cfg(feature = "save-states")]
#[derive(serde::Serialize)]
struct SystemStateRef<'a> {
    cpu: &'a Cpu,
    ppu: &'a Ppu,
    apu: &'a Apu,
    #[serde(with = "serde_big_array::BigArray")]
    ram: [u8; 0x800],
    controllers: &'a [u8; 4],
    devices: &'a [PortDevice; 2],
    zapper: &'a [Zapper; 2],
    zapper_frame: u64,
    peripherals: &'a Peripherals,
    strobe: bool,
    stereo_enabled: bool,
    stereo_latch: bool,
    stereo_eye: StereoEye,
    bandai_microphone: bool,
    vs_input: VsInput,
    vs_coin_latch: bool,
    vs_coin_frames: u8,
    timing: Timing,
    ppu_credit: u32,
    phase: bool,
    shift: &'a [u8; 2],
    open_bus: u8,
    internal_bus: u8,
    stall_cycles: u32,
    first_frame_pending: bool,
    rmw_dummy: bool,
    dma_event: bool,
    cpu_pc: u16,
    dmc_carry: u8,
    end_dots: u8,
    cycle_count: u64,
    dma: Option<Dma>,
    audio_rate: f32,
    resampler: &'a crate::resampler::Resampler,
    drop_leading_audio_sample: bool,
}

#[cfg(feature = "save-states")]
#[derive(serde::Deserialize)]
struct SystemState {
    cpu: Cpu,
    ppu: Ppu,
    apu: Apu,
    #[serde(with = "serde_big_array::BigArray")]
    ram: [u8; 0x800],
    controllers: [u8; 4],
    devices: [PortDevice; 2],
    zapper: [Zapper; 2],
    zapper_frame: u64,
    peripherals: Peripherals,
    strobe: bool,
    stereo_enabled: bool,
    stereo_latch: bool,
    stereo_eye: StereoEye,
    bandai_microphone: bool,
    vs_input: VsInput,
    vs_coin_latch: bool,
    vs_coin_frames: u8,
    timing: Timing,
    ppu_credit: u32,
    phase: bool,
    shift: [u8; 2],
    open_bus: u8,
    internal_bus: u8,
    stall_cycles: u32,
    first_frame_pending: bool,
    rmw_dummy: bool,
    dma_event: bool,
    cpu_pc: u16,
    dmc_carry: u8,
    end_dots: u8,
    cycle_count: u64,
    dma: Option<Dma>,
    audio_rate: f32,
    resampler: crate::resampler::Resampler,
    drop_leading_audio_sample: bool,
}

/// Device attached to a controller port.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum PortDevice {
    /// Standard controller.
    #[default]
    Gamepad,
    /// NES Zapper light gun.
    Zapper,
    /// Arkanoid "Vaus" paddle: an 8-bit position on bit 4 (inverted,
    /// MSB-first) plus the fire button on bit 3, latched by the `$4016`
    /// strobe.
    Paddle,
    /// Super NES / Subor style mouse: a 32-bit MSB-first report on bit 0 with
    /// buttons, sensitivity and sign-magnitude displacement since the last
    /// read. The latch resets the report; a read while the latch is high
    /// advances the sensitivity.
    Mouse,
    /// Power Pad / Family Trainer mat: 12 membrane buttons read two bits at a
    /// time on bits 3 (low half) and 4 (high half).
    PowerPad,
    /// Family Trainer variant (same serial protocol and matrix as Power Pad).
    FamilyTrainer,
    /// Family BASIC keyboard: a 9-row x 8-column matrix scanned through
    /// `$4016` (column/clock/enable) and read active-low on `$4017` bits 1-4.
    FamilyKeyboard,
    /// Subor/Dendy clone keyboard: 13 rows x 8 columns read four bits at a
    /// time (lower/upper nibble) on `$4017` bits 1-4.
    SuborKeyboard,
    /// Four Score adapter: both ports form a 24-read serial chain carrying
    /// players 1+3 (`$4016`) and 2+4 (`$4017`) plus an adapter signature.
    FourScore,
    /// Famicom controller microphone: an immediate 1-bit report on `$4016`
    /// bit 2, with the standard buttons still available on bits 0/1.
    Microphone,
    /// Family BASIC data recorder: a cassette loopback on `$4016` bit 0.
    /// Bit 0 of a write is the DAC output and bit 1 enables readback.
    Tape,
    /// Miracle Piano MIDI transport (controller port 1): OUT0 direction is
    /// selected by the strobe duration and each read clocks one serial bit.
    MiraclePiano,
}

/// Vs. System coin/service/DIP input state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub struct VsInput {
    /// Coin inputs: bit 0 = left/coin 1, bit 1 = right/coin 2.
    pub coins: u8,
    /// Service button.
    pub service: bool,
    /// DIP switches 1-8, bit 0 = switch 1.
    pub dips: u8,
    /// True when this machine is the primary CPU (bit 7 of `$4016` = 0).
    pub primary: bool,
}

/// Eye selected by the Famicom 3D System on the expansion port.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum StereoEye {
    /// Left eye (`$4016` bit 1 = 0).
    #[default]
    Left,
    /// Right eye (`$4016` bit 1 = 1).
    Right,
}

/// Arkanoid paddle state for one port.
#[derive(Debug, Clone, Copy, Default, serde::Serialize, serde::Deserialize)]
pub struct Paddle {
    /// Knob position (0 = left, 255 = right).
    pub position: u8,
    /// Fire button held.
    pub fire: bool,
    /// Serial shift register, reloaded on the strobe.
    shift: u8,
}

/// Mouse state for one port.
#[derive(Debug, Clone, Copy, Default, serde::Serialize, serde::Deserialize)]
pub struct Mouse {
    /// Accumulated horizontal motion since the last latch (right positive).
    pending_x: i32,
    /// Accumulated vertical motion since the last latch (up positive).
    pending_y: i32,
    /// Left button held.
    pub left: bool,
    /// Right button held.
    pub right: bool,
    /// Sensitivity setting cycled by a read while the latch is high.
    sensitivity: u8,
    /// Four report bytes, shifted out MSB-first.
    report: [u8; 4],
    /// Bit index into `report` (0..=32; 32 repeats 1).
    index: u8,
    /// Sign of the last non-zero horizontal displacement.
    last_x_negative: bool,
    /// Sign of the last non-zero vertical displacement.
    last_y_negative: bool,
}

impl Mouse {
    /// Applies motion and button updates from the host.
    fn update(&mut self, dx: i32, dy: i32, left: bool, right: bool) {
        self.pending_x = self.pending_x.saturating_add(dx).clamp(-4096, 4096);
        self.pending_y = self.pending_y.saturating_add(dy).clamp(-4096, 4096);
        self.left = left;
        self.right = right;
    }

    /// Advances the sensitivity setting (0 low, 1 medium, 2 high).
    fn cycle_sensitivity(&mut self) {
        self.sensitivity = (self.sensitivity + 1) % 3;
    }

    /// Latches a fresh report and consumes the accumulated motion.
    fn latch(&mut self) {
        let (x_negative, x_magnitude) = sign_magnitude(self.pending_x, &mut self.last_x_negative);
        let (y_negative, y_magnitude) = sign_magnitude(self.pending_y, &mut self.last_y_negative);
        self.report = [
            0,
            (u8::from(self.right) << 7)
                | (u8::from(self.left) << 6)
                | (self.sensitivity << 4)
                | 0x01,
            (u8::from(y_negative) << 7) | scale_displacement(y_magnitude, self.sensitivity),
            (u8::from(x_negative) << 7) | scale_displacement(x_magnitude, self.sensitivity),
        ];
        self.index = 0;
        self.pending_x = 0;
        self.pending_y = 0;
    }

    /// Clocks one report bit out; after 32 bits the line stays high.
    fn read(&mut self) -> bool {
        if self.index >= 32 {
            return true;
        }
        let byte = self.report[usize::from(self.index / 8)];
        let bit = (byte >> (7 - (self.index % 8))) & 1 != 0;
        self.index += 1;
        bit
    }
}

/// Splits motion into a sign and magnitude, repeating the previous sign for a
/// zero displacement as the hardware does.
fn sign_magnitude(value: i32, last_negative: &mut bool) -> (bool, u8) {
    let magnitude = value.unsigned_abs().min(127) as u8;
    if value < 0 {
        *last_negative = true;
    } else if value > 0 {
        *last_negative = false;
    }
    (*last_negative, magnitude)
}

/// Maps a raw displacement through the mouse's sensitivity setting.
///
/// Low sensitivity is linear. The higher settings apply the published SNES
/// mouse table for raw counts 0-7 and clamp at its maximum; the wiki does not
/// list values above 7 because they are increasingly hard to produce.
fn scale_displacement(magnitude: u8, sensitivity: u8) -> u8 {
    const MEDIUM: [u8; 8] = [0, 1, 2, 3, 8, 10, 12, 21];
    const HIGH: [u8; 8] = [0, 1, 4, 9, 12, 20, 24, 28];
    let index = usize::from(magnitude.min(7));
    match sensitivity {
        1 => MEDIUM[index].max(u8::from(magnitude > 7) * 21),
        2 => HIGH[index].max(u8::from(magnitude > 7) * 28),
        _ => magnitude,
    }
}

/// Power Pad state for one port.
#[derive(Debug, Clone, Copy, Default, serde::Serialize, serde::Deserialize)]
pub struct PowerPad {
    /// Pressed buttons: bit `i` = mat button `i + 1` (0..=11).
    pub buttons: u16,
    /// Low serial register (bit 3).
    low: u8,
    /// High serial register (bit 4).
    high: u8,
}

impl PowerPad {
    /// Reloads both serial registers from `buttons` in the documented order.
    fn reload(&mut self) {
        let p = self.buttons;
        self.low = ((p >> 1) & 1) as u8
            | (((p & 1) as u8) << 1)
            | ((((p >> 4) & 1) as u8) << 2)
            | ((((p >> 8) & 1) as u8) << 3)
            | ((((p >> 5) & 1) as u8) << 4)
            | ((((p >> 9) & 1) as u8) << 5)
            | ((((p >> 10) & 1) as u8) << 6)
            | ((((p >> 6) & 1) as u8) << 7);
        self.high = (((p >> 3) & 1) as u8)
            | ((((p >> 2) & 1) as u8) << 1)
            | ((((p >> 11) & 1) as u8) << 2)
            | ((((p >> 7) & 1) as u8) << 3)
            | 0xF0;
    }
}

/// Family BASIC keyboard matrix state.
#[derive(Debug, Clone, Copy, Default, serde::Serialize, serde::Deserialize)]
pub struct FamilyKeyboard {
    /// Per-row key bitmap: bits 0-3 = column half 0, bits 4-7 = half 1.
    pub keys: [u8; 9],
    /// Selected matrix row (0..=8).
    row: u8,
    /// Column half selected by `$4016` bit 0.
    column: bool,
    /// Matrix enabled by `$4016` bit 2.
    enabled: bool,
    /// Last clock level (`$4016` bit 1).
    clock: bool,
}

impl FamilyKeyboard {
    /// Applies a `$4016` write: latch column, advance the row on a clock
    /// rising edge, reset to row 0 on a low clock, and honour the enable bit.
    fn write(&mut self, value: u8) {
        let column = value & 0x01 != 0;
        let clock = value & 0x02 != 0;
        let enabled = value & 0x04 != 0;
        if enabled {
            if clock && !self.clock {
                self.row = (self.row + 1).min(8);
            } else if !clock {
                self.row = 0;
            }
        }
        self.column = column;
        self.enabled = enabled;
        self.clock = clock;
    }

    /// Reads the four selected switches, active-low on bits 1-4.
    fn read(&self) -> u8 {
        if !self.enabled {
            return 0b0001_1110;
        }
        let byte = self.keys[usize::from(self.row.min(8))];
        let nibble = if self.column { byte >> 4 } else { byte } & 0x0F;
        ((!nibble) & 0x0F) << 1
    }
}

/// Non-gamepad controller state shared by both ports.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
struct Peripherals {
    paddle: [Paddle; 2],
    mouse: [Mouse; 2],
    power_pad: [PowerPad; 2],
    keyboard: FamilyKeyboard,
    subor: SuborKeyboard,
    /// Four Score serial read index per port (0..=24).
    four_score_index: [u8; 2],
    /// Four Score adapter signature shift registers (`$4016` = 0x08,
    /// `$4017` = 0x04, shifted out LSB-first).
    four_score_signature: [u8; 2],
    /// Player 1-4 button masks latched by the strobe for the Four Score chain.
    four_score_pads: [u8; 4],
    /// Famicom microphone report (`$4016` bit 2).
    microphone: bool,
    /// Family BASIC data recorder loopback.
    tape: TapeRecorder,
    /// Miracle Piano transport state.
    piano: MiraclePiano,
}

/// Miracle Piano serial transport. The published interface gives no way to
/// synthesise the piano's MIDI replies without its firmware, so received
/// bytes are injected (tests/UI) and transmitted bytes are logged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
enum PianoMode {
    #[default]
    Idle,
    Poll,
    Send,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct MiraclePiano {
    out_high: bool,
    rise_cycle: u64,
    mode: PianoMode,
    /// OUT0 level set by the most recent write (the bit clocked in on read).
    data_bit: bool,
    tx_shift: u8,
    tx_bits: u8,
    /// Bytes the piano would return (MSB-first, inverted on the wire).
    rx: std::collections::VecDeque<u8>,
    rx_shift: u8,
    rx_bits: u8,
    status_ready: bool,
    /// Bytes clocked in from the software, for diagnostics/tests.
    tx_log: Vec<u8>,
    /// SysEx bytes seen since the last `F0`, used to answer the documented
    /// firmware-version and memory-test requests.
    sysex: Vec<u8>,
    /// Advertised firmware version in the SysEx 5 reply (major, minor).
    firmware: [u8; 2],
}

impl Default for MiraclePiano {
    fn default() -> Self {
        Self {
            out_high: false,
            rise_cycle: 0,
            mode: PianoMode::Idle,
            data_bit: false,
            tx_shift: 0,
            tx_bits: 0,
            rx: std::collections::VecDeque::new(),
            rx_shift: 0,
            rx_bits: 0,
            status_ready: false,
            tx_log: Vec::new(),
            sysex: Vec::new(),
            firmware: [2, 3],
        }
    }
}

impl MiraclePiano {
    fn write(&mut self, value: u8, cycle: u64) {
        let high = value & 1 != 0;
        self.data_bit = high;
        if self.mode == PianoMode::Send {
            // After the long strobe, writes carry data bits until eight reads
            // have clocked them out.
            return;
        }
        if high && !self.out_high {
            self.out_high = true;
            self.rise_cycle = cycle;
        } else if !high && self.out_high {
            self.out_high = false;
            let duration = cycle.saturating_sub(self.rise_cycle);
            if duration >= 64 {
                // Long strobe: the next eight writes carry a MIDI byte.
                self.mode = PianoMode::Send;
                self.tx_shift = 0;
                self.tx_bits = 0;
            } else if duration >= 6 {
                // Short strobe: read a status bit, then (if set) eight bits.
                self.mode = PianoMode::Poll;
                self.rx_bits = 0;
                self.status_ready = !self.rx.is_empty();
            } else {
                self.mode = PianoMode::Idle;
            }
        }
    }

    fn handle_tx_byte(&mut self, byte: u8) {
        if self.tx_log.len() < 256 {
            self.tx_log.push(byte);
        }
        if byte == 0xF0 {
            self.sysex.clear();
            self.sysex.push(byte);
            return;
        }
        if self.sysex.is_empty() {
            return;
        }
        self.sysex.push(byte);
        if self.sysex.len() == 6 {
            match self.sysex.as_slice() {
                [0xF0, 0x00, 0x00, 0x42, 0x01, 0x04] => {
                    self.queue_reply(&[
                        0xF0,
                        0x00,
                        0x00,
                        0x42,
                        0x01,
                        0x05,
                        self.firmware[0],
                        self.firmware[1],
                        0xF7,
                    ]);
                }
                [0xF0, 0x00, 0x00, 0x42, 0x01, 0x0B] => {
                    self.queue_reply(&[0xF0, 0x00, 0x00, 0x42, 0x01, 0x0B, 0x01, 0xF7]);
                }
                _ => {}
            }
        }
        if byte == 0xF7 || self.sysex.len() >= 16 {
            self.sysex.clear();
        }
    }

    fn queue_reply(&mut self, bytes: &[u8]) {
        for byte in bytes {
            if self.rx.len() < 256 {
                self.rx.push_back(*byte);
            }
        }
    }

    fn read(&mut self) -> u8 {
        match self.mode {
            PianoMode::Send => {
                self.tx_shift = (self.tx_shift << 1) | u8::from(self.data_bit);
                self.tx_bits += 1;
                if self.tx_bits == 8 {
                    let byte = self.tx_shift;
                    self.tx_bits = 0;
                    self.tx_shift = 0;
                    self.mode = PianoMode::Idle;
                    self.handle_tx_byte(byte);
                }
                u8::from(self.data_bit)
            }
            PianoMode::Poll => {
                if self.rx_bits == 0 {
                    if !self.status_ready {
                        self.mode = PianoMode::Idle;
                        return 0;
                    }
                    self.status_ready = false;
                    self.rx_shift = self.rx.pop_front().unwrap_or(0);
                    self.rx_bits = 8;
                    return 1;
                }
                let bit = (self.rx_shift >> 7) & 1;
                self.rx_shift <<= 1;
                self.rx_bits -= 1;
                if self.rx_bits == 0 {
                    self.mode = PianoMode::Idle;
                }
                // The eight data bits are inverted on the wire.
                bit ^ 1
            }
            PianoMode::Idle => 0,
        }
    }
}

/// Subor/Dendy clone keyboard: 13 rows x 8 columns, read four bits at a
/// time. `$4016` bit 2 enables the keyboard, bit 1 selects the upper nibble
/// (a falling edge advances the row), and bit 0 resets the row counter.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
struct SuborKeyboard {
    rows: [u8; 13],
    scan: u8,
    upper: bool,
}

impl SuborKeyboard {
    fn write(&mut self, value: u8) {
        if value & 0x04 == 0 {
            return;
        }
        let upper = value & 0x02 != 0;
        if self.upper && !upper {
            self.scan = (self.scan + 1) % 13;
        }
        self.upper = upper;
        if value & 0x01 != 0 {
            self.scan = 0;
        }
    }

    fn read(&self) -> u8 {
        if self.scan >= 13 {
            return 0x1E;
        }
        let nibble = (self.rows[usize::from(self.scan)] >> (u8::from(self.upper) * 4)) & 0x0F;
        ((!nibble) & 0x0F) << 1
    }
}

/// Loopback for the Family BASIC data recorder. The wiki notes that an
/// emulator can simply play back the bit stream it emitted; there is no
/// cassette audio decoding here.
#[derive(Debug, Default, Clone, serde::Serialize, serde::Deserialize)]
struct TapeRecorder {
    bits: std::collections::VecDeque<bool>,
    /// `$4016` write bit 1: 0 forces readback to 0.
    read_enabled: bool,
}

impl TapeRecorder {
    fn write(&mut self, value: u8) {
        self.read_enabled = value & 0x02 != 0;
        if self.bits.len() < 1_048_576 {
            self.bits.push_back(value & 0x01 != 0);
        }
    }

    fn read(&mut self) -> u8 {
        if self.read_enabled {
            u8::from(self.bits.pop_front().unwrap_or(false))
        } else {
            0
        }
    }
}

/// NES Zapper state.
#[derive(Debug, Clone, Copy, Default, serde::Serialize, serde::Deserialize)]
pub struct Zapper {
    /// Sensor X position (0..=255), top-left of the 8x8 detection area.
    pub x: u8,
    /// Sensor Y position (0..=239).
    pub y: u8,
    /// Trigger pulled (full pull).
    pub trigger: bool,
    /// The beam swept a bright pixel under the sensor this frame.
    light: bool,
}

/// Which DMA engine owns the bus.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum DmaKind {
    /// Delta-modulation sample fetch.
    Dmc,
    /// Sprite (`$4014`) transfer.
    Oam,
}

/// A DMA transfer that spans CPU cycles.
#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize)]
struct Dma {
    kind: DmaKind,
    /// Total cycles the transfer needs.
    total: u16,
    /// Cycles still to run.
    remaining: u16,
    /// Address of the CPU access the DMA is stealing from (for dummy reads).
    cpu_address: Option<u16>,
    /// OAM source page, high byte.
    page: u16,
    /// OAMADDR latched at the start of an OAM transfer.
    oam_start: u8,
    /// OAM transfer progress.
    oam_counter: u8,
    oam_buffer: u8,
    oam_write_ready: bool,
    oam_halt_done: bool,
    /// Interleaved DMC fetch state: 0 idle, 1 halted, 2 ready to read.
    dmc_state: u8,
}

/// Whether the opt-in phase-locked stepper applies to `region`.
///
/// The experiment is NTSC-only: its event dots and odd-frame sample are
/// calibrated to the RP2C02. PAL and Dendy always take the historical split
/// model, matching `main` byte-for-byte even when the environment asks for
/// the experiment. Kept as a pure predicate so the region gate is testable
/// without mutating process-wide environment variables.
fn phase_stepping_requested(region: crate::clock::Region) -> bool {
    phase_stepping_gate(
        region,
        std::env::var_os("UNKO_PPU_STEPPING")
            .is_some_and(|value| value.to_str() == Some("phase-locked")),
    )
}

/// The region half of the gate, separated from the environment read so the
/// NTSC-only rule is unit-testable without touching process-wide state.
fn phase_stepping_gate(region: crate::clock::Region, requested: bool) -> bool {
    requested && region == crate::clock::Region::Ntsc
}

/// Whether the ares-style timeline is requested (UNKO_CPU_PPU_INTERLEAVE=ares).
///
/// Route A stage 2: a single master timeline with the CPU bus access at the
/// ares tick. Like the phase-locked model it is NTSC-only: the event dots,
/// the odd-frame parity and the odd-sample dot are calibrated to the RP2C02,
/// so PAL and Dendy keep the historical split byte-identical. Any other value
/// (including unset) leaves the default path alone.
fn ares_timeline_requested(region: crate::clock::Region) -> bool {
    ares_timeline_gate(
        region,
        std::env::var_os("UNKO_CPU_PPU_INTERLEAVE")
            .is_some_and(|value| value.to_str() == Some("ares")),
    )
}

/// The region half of the ares-timeline gate, separated from the environment
/// read so the NTSC-only rule is unit-testable without touching process-wide
/// state.
fn ares_timeline_gate(region: crate::clock::Region, requested: bool) -> bool {
    requested && region == crate::clock::Region::Ntsc
}

/// Whether the per-dot ownership model is requested
/// (`UNKO_CPU_PPU_OWNERSHIP=ares`).
///
/// Route A stage 3. NTSC-only like the ares timeline: the skipped-dot rule,
/// the event dots and the odd-frame parity are calibrated to the RP2C02.
/// Ownership is a superset of the phase-locked event model but is independent
/// of `UNKO_CPU_PPU_INTERLEAVE`, so the two experiments stay separable.
fn ownership_requested(region: crate::clock::Region) -> bool {
    ownership_gate(
        region,
        std::env::var_os("UNKO_CPU_PPU_OWNERSHIP")
            .is_some_and(|value| value.to_str() == Some("ares")),
    )
}

/// The region half of the ownership gate, split out so the NTSC-only rule is
/// unit-testable without touching process-wide state.
fn ownership_gate(region: crate::clock::Region, requested: bool) -> bool {
    requested && region == crate::clock::Region::Ntsc
}

/// The schedule origin (in whole CPU cycles) the ares timeline locks in.
///
/// ares evaluates the PPU dot before the CPU access at the same master tick,
/// so at CPU cycle `n` the access observes the dots delivered by the previous
/// cycle. The cumulative schedule delivers a cycle's dots in `end_cycle`
/// (after the access), so the origin has to lag one whole CPU cycle for the
/// access to see the same dot. This is the measured residual recorded in
/// `docs/plans/phase-baseline.md`: at origin -1 Great Tank and Iron Tank are
/// instruction-identical to ares with every event class at dot offset 0.
const ARES_ACCESS_ORIGIN: i32 = -1;

/// Picks the schedule origin for the requested stepper.
///
/// The ares timeline fixes its own origin; the phase-locked experiment keeps
/// its diagnostic lever; the split model ignores both. Split out as a pure
/// function so the switch semantics are testable without process-wide
/// environment state.
fn timeline_origin(ares_timeline: bool, phase_locked: bool, lever: i32) -> i32 {
    if ares_timeline {
        ARES_ACCESS_ORIGIN
    } else if phase_locked {
        lever
    } else {
        0
    }
}

/// Cumulative PPU dots the phase-locked schedule has delivered by the end of
/// CPU cycle `cycles`, with the origin moved by `origin` whole CPU cycles.
///
/// This is `floor((cycles + origin) * cpu_divider / ppu_divider)` clamped at
/// zero: a negative origin means the PPU starts behind the CPU and the first
/// cycle delivers fewer dots, which is exactly the whole-cycle residual the
/// dot-phase comparison reports. Zero origin reproduces the measured model.
fn scheduled_dots(cycles: u64, origin: i32, timing: Timing) -> u64 {
    let signed = cycles as i64 + i64::from(origin);
    let numerator = signed * i64::from(timing.cpu_divider);
    if numerator <= 0 {
        0
    } else {
        (numerator / i64::from(timing.ppu_divider)) as u64
    }
}

/// Parses the diagnostic origin shift (`UNKO_PPU_ORIGIN_SHIFT`).
///
/// Unset, empty or non-integer values mean zero, so an accidental value can
/// never perturb the default build. Only a PPU lag is representable: a
/// positive value would need the PPU to start ahead of its power-on position,
/// which re-origins the first frame, so it is clamped to zero. The magnitude is
/// clamped to two cycles because the lever expresses a whole-cycle residual and
/// anything larger would be a dot change in disguise.
fn parse_phase_origin(value: Option<&str>) -> i32 {
    let parsed = value
        .and_then(|text| text.trim().parse::<i32>().ok())
        .unwrap_or(0);
    parsed.clamp(-2, 0)
}

fn phase_origin_requested() -> i32 {
    parse_phase_origin(std::env::var("UNKO_PPU_ORIGIN_SHIFT").ok().as_deref())
}

impl System {
    /// Builds a system from an iNES image.
    ///
    /// The regional timing comes from the header: NES 2.0 byte 12 declares
    /// NTSC/PAL/Dendy, and a legacy iNES image can set the PAL bit in byte 9.
    /// [`System::set_region`] still overrides it.
    pub fn from_ines(rom: &[u8]) -> Result<Self, CartError> {
        Self::from_ines_timed(rom, Self::header_timing(rom))
    }

    /// Builds a system from an iNES image with explicit regional timing,
    /// ignoring the timing the header declares.
    ///
    /// Use this when a caller selects the region itself (a command-line
    /// override or a measurement ledger) so the PPU and APU are primed with
    /// the requested timing from power-on rather than corrected afterwards.
    pub fn from_ines_timed(rom: &[u8], timing: Timing) -> Result<Self, CartError> {
        Ok(Self::build(Cartridge::from_ines(rom)?, timing))
    }

    /// Builds a system from an iNES image with a bus trace installed *before*
    /// the reset sequence, so the trace begins with the reset reads.
    pub fn from_ines_traced(rom: &[u8], trace: Box<dyn Write>) -> Result<Self, CartError> {
        Self::from_ines_traced_timed(rom, Self::header_timing(rom), trace)
    }

    /// Builds a traced iNES system with explicit regional timing, ignoring the
    /// timing the header declares.
    pub fn from_ines_traced_timed(
        rom: &[u8],
        timing: Timing,
        trace: Box<dyn Write>,
    ) -> Result<Self, CartError> {
        Ok(Self::build_traced(
            Cartridge::from_ines(rom)?,
            timing,
            Some(trace),
        ))
    }

    /// Timing declared by an iNES / NES 2.0 header (NTSC when absent).
    fn header_timing(rom: &[u8]) -> Timing {
        if rom.len() >= 16 {
            if rom[7] & 0x0C == 0x08 {
                match rom[12] & 0x03 {
                    1 => return Timing::PAL,
                    3 => return Timing::DENDY,
                    _ => {}
                }
            } else if rom[9] & 0x01 != 0 {
                return Timing::PAL;
            }
        }
        Timing::NTSC
    }

    /// Builds a system from a raw FDS disk image and its 8 KiB BIOS.
    ///
    /// An FDS image carries no region header, so this uses NTSC timing as
    /// before; `System::from_fds_timed` takes it explicitly.
    pub fn from_fds(image: &[u8], bios: &[u8]) -> Result<Self, CartError> {
        Self::from_fds_timed(image, bios, Timing::NTSC)
    }

    /// Builds a system from a raw FDS disk image and its 8 KiB BIOS with
    /// explicit regional timing.
    pub fn from_fds_timed(image: &[u8], bios: &[u8], timing: Timing) -> Result<Self, CartError> {
        Ok(Self::build(Cartridge::from_fds(image, bios)?, timing))
    }

    /// Builds a system from an FDS image with a bus trace installed *before*
    /// the reset sequence, so the trace begins with the reset reads.
    pub fn from_fds_traced(
        image: &[u8],
        bios: &[u8],
        trace: Box<dyn Write>,
    ) -> Result<Self, CartError> {
        Self::from_fds_traced_timed(image, bios, Timing::NTSC, trace)
    }

    /// Builds a traced FDS system with explicit regional timing.
    pub fn from_fds_traced_timed(
        image: &[u8],
        bios: &[u8],
        timing: Timing,
        trace: Box<dyn Write>,
    ) -> Result<Self, CartError> {
        Ok(Self::build_traced(
            Cartridge::from_fds(image, bios)?,
            timing,
            Some(trace),
        ))
    }

    fn build(cart: Cartridge, timing: Timing) -> Self {
        Self::build_traced(cart, timing, None)
    }

    fn build_traced(cart: Cartridge, timing: Timing, bus_trace: Option<Box<dyn Write>>) -> Self {
        // The phase-locked stepper is an NTSC-only experiment: its event dots
        // and odd-frame sample are calibrated to the RP2C02 schedule, and the
        // PAL/Dendy regressions in the full ledger come from applying them to
        // RP2C07/UA6538. The region gate is applied here *and* in
        // `set_region`, so the split model is used for every other region even
        // when the environment requests the experiment.
        let ares_timeline = ares_timeline_requested(timing.region);
        let ownership = ownership_requested(timing.region);
        let phase_locked = phase_stepping_requested(timing.region) || ares_timeline || ownership;
        let phase_origin = if ownership {
            ARES_ACCESS_ORIGIN
        } else {
            timeline_origin(ares_timeline, phase_locked, phase_origin_requested())
        };
        let mirroring = matches!(cart.mirroring(), Mirroring::Vertical);
        let chr_ram = cart.chr_is_ram();
        let chr_buffer_size = if chr_ram {
            let declared = cart.header().chr_ram_size;
            if declared > 0 {
                declared
            } else {
                0x2000
            }
        } else {
            0x2000
        };
        let mut ppu = Ppu::new(
            timing,
            vec![if chr_ram { 0xFF } else { 0 }; chr_buffer_size],
            mirroring,
            chr_ram,
        );
        // The full system models the console's power-on phase: the PPU starts
        // at the end of the pre-render line (matching the reference capture).
        ppu.scanline = timing.scanlines - 1;
        ppu.dot = 340;
        ppu.mirroring = cart.mirroring();
        ppu.set_chr_ram_writable(cart.chr_ram_writable());
        ppu.phase_locked = phase_locked;
        let copy_len = 0x2000usize.min(ppu.chr.len());
        for (address, byte) in ppu.chr.iter_mut().enumerate().take(copy_len) {
            *byte = cart.ppu_read(address as u16);
        }
        // MMC2/MMC4 swap 4 KiB pattern banks during rendering, so the PPU
        // keeps the full CHR ROM and drives the latches itself.
        if let (Some(rom), Some(banks)) = (cart.chr_rom(), cart.chr_banks()) {
            ppu.set_mmc2_chr(rom.to_vec(), banks);
        }
        if let Some(hybrid) = cart.hybrid_chr() {
            ppu.set_hybrid_chr(hybrid);
        }
        if let Some(aux) = cart.mmc5_aux() {
            ppu.set_mmc5_aux(aux);
        }
        if let Some(aux) = cart.vrc7_chr() {
            ppu.set_vrc7_chr(aux);
        }
        if let Some(aux) = cart.oeka_chr() {
            ppu.set_oeka_chr(aux);
        }
        if let Some(aux) = cart.chr512() {
            ppu.set_chr512(aux);
        }
        if let Some(aux) = cart.aux77() {
            ppu.set_aux77(aux);
        }
        if let Some(nt) = cart.n163_nt() {
            ppu.set_n163_nt(nt);
        }
        if let Some(qt) = cart.qtram() {
            ppu.set_qtram(qt);
        }
        if let Some(aux) = cart.a12_irq() {
            ppu.set_a12_irq(aux);
        }
        if let Some(aux) = cart.mmc3_a12() {
            ppu.set_mmc3_a12(aux);
        }
        if let Some(aux) = cart.chr169() {
            ppu.set_chr169(aux);
        }
        if let Some(aux) = cart.cprom_chr() {
            ppu.set_cprom_chr(aux);
        }
        if let Some(aux) = cart.bandai153() {
            ppu.set_bandai153(aux);
        }
        let um6578 = cart.um6578();
        ppu.set_um6578(um6578);
        if cart.has_rom_nametables() {
            if let Some(rom) = cart.chr_rom() {
                ppu.set_rom_nametable_rom(rom.to_vec());
            }
        }
        let has_mmc3_a12 = cart.mmc3_a12().is_some();
        let mut system = Self {
            cart,
            cpu: Cpu::new(),
            ppu,
            apu: Apu::new(),
            ram: [0; 0x800],
            controllers: [0; 4],
            devices: [PortDevice::Gamepad; 2],
            zapper: [Zapper::default(); 2],
            zapper_frame: 0,
            zapper_present: false,
            #[cfg(feature = "apu-trace")]
            apu_trace: None,
            #[cfg(feature = "apu-trace")]
            exec_trace: None,
            #[cfg(feature = "apu-trace")]
            expansion_trace: None,
            bus_trace: bus_trace.map(|writer| BusTrace { writer }),
            frame_state: None,
            cycle_trace: None,
            cpu_cycle_trace: None,
            strobe: false,
            stereo_enabled: false,
            stereo_latch: false,
            stereo_eye: StereoEye::Left,
            bandai_microphone: false,
            vs_input: VsInput {
                primary: true,
                ..VsInput::default()
            },
            vs_coin_latch: false,
            vs_coin_frames: 0,
            timing,
            ppu_credit: 0,
            phase_locked,
            ares_timeline,
            ownership,
            ownership_cpu: 0,
            ownership_ppu: 0,
            phase_cycles: 0,
            phase_dots: scheduled_dots(0, phase_origin, timing),
            phase_origin,
            phase_cycle_pending: false,
            phase: false,
            shift: [0; 2],
            peripherals: Peripherals::default(),
            audio: Vec::with_capacity(1024),
            audio_rate: 44_100.0,
            resampler: crate::resampler::Resampler::new(44_100, 1_789_773.0),
            drop_leading_audio_sample: false,
            audio_quality: AudioQuality::Standard,
            audio_filters: AudioFilterModel::NesRf,
            channel_gains: [1.0; 6],
            audio_source: AudioSource::Both,
            ram_clear: RamClear::Fill,
            ppu_reset: PpuResetBehavior::Famicom,
            #[cfg(feature = "cheats")]
            cheats: Vec::new(),
            has_mmc3_a12,
            open_bus: 0,
            internal_bus: 0,
            stall_cycles: 0,
            first_frame_pending: true,
            rmw_dummy: false,
            dma_event: false,
            cpu_pc: 0,
            dmc_carry: 0,
            end_dots: 0,
            cycle_count: 0,
            dma: None,
        };
        // Power-on work RAM is undefined on real hardware; apply the
        // configured fill so the boot state matches the reset policy.
        system.apply_ram_clear();
        let header = system.cart.header();
        system.ppu.set_ppu_model(if system.is_vs_system() {
            PpuModel::from_vs_nibble(header.vs_ppu)
        } else if header.console_type == 2 {
            // PlayChoice-10 uses the 2C03 RGB PPU.
            PpuModel::Ppu2C03
        } else {
            PpuModel::Ppu2C02
        });
        if system.cart.famicom_warmup() {
            system.ppu.end_warmup();
        }
        let mut cpu = system.cpu;
        cpu.reset(&mut system);
        // Power-on leaves S at $FD; the three dummy stack reads of a *soft*
        // reset are what decrement it (the cpu_reset suite checks both).
        cpu.registers.sp = 0xFD;
        // The reference console leaves reset on cycle 8 (one cycle of phase
        // after the CPU's seven-cycle reset sequence), which aligns the PPU
        // frame boundary and the APU cycle parity with its captures.
        system
            .apu
            .set_pal(timing.region == crate::clock::Region::Pal);
        system.clock();
        // The power-on clock primes the resampler. The first cycle executed by
        // `run_frame` is one cycle ahead of the reference's first sampled
        // cycle, so drop its sample once to keep the sub-sample phase aligned.
        system.drop_leading_audio_sample = true;
        system.cpu = cpu;
        // Per-cycle CPU bus trace, off unless the variable names a path.
        if let Some(path) = std::env::var_os("UNKO_CPU_CYCLE_TRACE") {
            if let Ok(file) = std::fs::File::create(path) {
                system.start_cpu_cycle_trace(Box::new(std::io::BufWriter::new(file)));
            }
        }
        system
    }

    /// Applies the configured work-RAM fill policy.
    fn apply_ram_clear(&mut self) {
        match self.ram_clear {
            RamClear::Keep => {}
            RamClear::Zero => self.ram = [0; 0x800],
            RamClear::Fill => self.ram = [0xFF; 0x800],
            RamClear::Random => {
                // Seed from the cartridge fingerprint so each image gets a
                // different pattern while a recorded run stays reproducible.
                let mut state = self.cart.fingerprint() ^ 0x5EED_1234_ABCD_EF01;
                for byte in &mut self.ram {
                    state = state
                        .wrapping_mul(6364136223846793005)
                        .wrapping_add(1442695040888963407);
                    *byte = (state >> 33) as u8;
                }
            }
        }
    }

    /// Resets the CPU and PPU without reloading the cartridge.
    pub fn reset(&mut self) {
        self.cart.soft_reset();
        let mut cpu = self.cpu;
        cpu.reset(self);
        self.cpu = cpu;
        self.apu = Apu::new();
        self.apu.set_channel_gains(self.channel_gains);
        self.resampler.reset();
        // Internal RAM is unchanged by a reset on real hardware.
        if self.ppu_reset == PpuResetBehavior::Nes {
            self.ppu.soft_reset_registers();
        }
        self.vs_coin_latch = false;
        self.vs_coin_frames = 0;
        self.vs_input.coins = 0;
        self.apply_ram_cheats();
    }

    /// Attaches a device to a controller port.
    pub fn set_port_device(&mut self, port: usize, device: PortDevice) {
        if port < 2 {
            self.devices[port] = device;
            self.zapper_present = self.devices.contains(&PortDevice::Zapper);
        }
    }

    /// Attaches or detaches Famicom 3D shutter glasses.
    ///
    /// The glasses listen to OUT1 (`$4016` write bit 1), not the controller
    /// strobe on OUT0. The eye of each field is sampled at the frame boundary,
    /// after the previous vertical blank has finished.
    pub fn set_famicom_3d_glasses(&mut self, enabled: bool) {
        self.stereo_enabled = enabled;
        if enabled {
            self.stereo_eye = if self.stereo_latch {
                StereoEye::Right
            } else {
                StereoEye::Left
            };
        }
    }

    /// Whether Famicom 3D shutter glasses are attached.
    #[must_use]
    pub fn famicom_3d_glasses(&self) -> bool {
        self.stereo_enabled
    }

    /// Eye of the most recently completed field, or `None` without glasses.
    #[must_use]
    pub fn stereo_eye(&self) -> Option<StereoEye> {
        self.stereo_enabled.then_some(self.stereo_eye)
    }

    /// Frames per second for the loaded region (NTSC 60.0988, PAL/Dendy 50.007).
    #[must_use]
    pub fn frame_rate(&self) -> f64 {
        self.timing.frame_rate()
    }

    /// NES 2.0 Vs. System cabinet type; unmarked images are UniSystem.
    #[must_use]
    pub fn vs_system_type(&self) -> crate::VsSystemType {
        crate::VsSystemType::from_nibble(self.cart.header().vs_system)
    }

    /// Whether the image is a Vs. System cabinet board.
    ///
    /// iNES 1.0 marks Vs. in flags-7 bits 0-1; mapper 99 is only used by Vs.
    /// boards, so an unmarked mapper-99 image still counts.
    #[must_use]
    pub fn is_vs_system(&self) -> bool {
        let header = self.cart.header();
        header.console_type == 1 || self.cart.mapper() == 99
    }

    /// Sets the Famicom microphone report (`$4016` bit 2).
    pub fn set_microphone(&mut self, pressed: bool) {
        self.peripherals.microphone = pressed;
    }

    /// Reports the Bandai Karaoke Studio microphone (`$6000-$7FFF` bit 2).
    ///
    /// The cartridge's A/B buttons are read from controller port 1; both are
    /// synchronised here so a mapper 188 board sees the current input.
    pub fn set_bandai_microphone(&mut self, pressed: bool) {
        self.bandai_microphone = pressed;
        self.sync_bandai_microphone();
    }

    /// Sets the Vs. System service button, DIP switches and CPU side.
    ///
    /// Coin contacts are separate events: see [`Self::insert_vs_coin`].
    pub fn set_vs_input(&mut self, service: bool, dips: u8, primary: bool) {
        self.vs_input.service = service;
        self.vs_input.dips = dips;
        self.vs_input.primary = primary;
    }

    /// Inserts a coin into slot 0 (left) or 1 (right).
    ///
    /// The contact stays closed for four frames (~67 ms at 60 Hz), matching
    /// the 40-70 ms the hardware coin acceptor reports. Games that see a coin
    /// bit held too long refuse the credit.
    pub fn insert_vs_coin(&mut self, slot: usize) {
        self.set_vs_coin(slot, true);
        if slot < 2 {
            self.vs_coin_frames = 4;
        }
    }

    /// Drives one Vs. System coin-slot contact without a timeout.
    pub fn set_vs_coin(&mut self, slot: usize, inserted: bool) {
        if slot < 2 {
            if inserted {
                self.vs_input.coins |= 1 << slot;
            } else {
                self.vs_input.coins &= !(1 << slot);
            }
        }
    }

    /// Ages the coin contacts; they read true for four frames.
    fn tick_vs_coins(&mut self) {
        if self.vs_coin_frames > 0 {
            self.vs_coin_frames -= 1;
            if self.vs_coin_frames == 0 {
                self.vs_input.coins = 0;
            }
        }
    }

    fn sync_bandai_microphone(&mut self) {
        let input = self.controllers[0];
        self.cart.set_bandai_microphone(
            input & 0x01 != 0,
            input & 0x02 != 0,
            self.bandai_microphone,
        );
    }

    /// Loads a Datach barcode for a mapper 157 cartridge.
    pub fn set_datach_barcode(&mut self, code: &str) -> bool {
        self.cart.set_datach_barcode(code)
    }

    /// Selects the alternate MMC3A/NEC IRQ revision for this machine.
    pub fn set_mmc3_alternate(&mut self, alternate: bool) {
        self.cart.set_mmc3_alternate(alternate);
    }

    /// Saves the Datach adapter's X24C02 contents (empty for other boards).
    #[must_use]
    pub fn datach_eeprom(&self) -> Vec<u8> {
        self.cart.datach_eeprom()
    }

    /// Restores the Datach adapter's X24C02 contents.
    pub fn load_datach_eeprom(&mut self, bytes: &[u8]) {
        self.cart.load_datach_eeprom(bytes);
    }

    /// Queues one byte for the Miracle Piano to return on the next poll.
    pub fn push_piano_rx(&mut self, byte: u8) {
        if self.peripherals.piano.rx.len() < 256 {
            self.peripherals.piano.rx.push_back(byte);
        }
    }

    /// Queues a Miracle Piano note toward the NES software.
    ///
    /// The piano sends Note On on channel 0 with the supplied velocity; a
    /// velocity of 0 is a Note Off, matching the documented MIDI behaviour.
    pub fn piano_note(&mut self, note: u8, velocity: u8) {
        self.push_piano_rx(0x90);
        self.push_piano_rx(note & 0x7F);
        self.push_piano_rx(velocity & 0x7F);
    }

    /// Selects the firmware version advertised in the Miracle Piano SysEx 5
    /// reply. The default is 2.03.
    pub fn set_piano_firmware(&mut self, major: u8, minor: u8) {
        self.peripherals.piano.firmware = [major, minor];
    }

    /// Bytes clocked in from the Miracle Piano software (diagnostics).
    #[must_use]
    pub fn piano_tx_log(&self) -> &[u8] {
        &self.peripherals.piano.tx_log
    }

    /// Sets the Zapper's aim and trigger for a port.
    pub fn set_zapper(&mut self, port: usize, x: u8, y: u8, trigger: bool) {
        if port < 2 {
            self.zapper[port].x = x;
            self.zapper[port].y = y;
            self.zapper[port].trigger = trigger;
        }
    }

    /// Sets controller input bits (`InputState` layout) for players 1-4.
    ///
    /// Ports 2 and 3 are only read when a Four Score adapter is attached.
    pub fn set_controller(&mut self, port: usize, bits: u16) {
        if port < 4 {
            self.controllers[port] = bits as u8;
            if port == 0 {
                self.sync_bandai_microphone();
            }
        }
    }

    /// Sets the Arkanoid paddle position (`0..=255`) and fire button.
    ///
    /// Takes effect on the next `$4016` strobe, matching the hardware latch.
    pub fn set_paddle(&mut self, port: usize, position: u8, fire: bool) {
        if port < 2 {
            self.peripherals.paddle[port].position = position;
            self.peripherals.paddle[port].fire = fire;
        }
    }

    /// Adds mouse motion (right/up positive, in mickeys) and buttons.
    ///
    /// Motion accumulates until the next `$4016` latch, matching the mouse's
    /// "displacement since last read" report.
    pub fn set_mouse(&mut self, port: usize, dx: i32, dy: i32, left: bool, right: bool) {
        if port < 2 {
            self.peripherals.mouse[port].update(dx, dy, left, right);
        }
    }

    /// Selects a display palette preset.
    pub fn set_palette(&mut self, variant: crate::ppu::PaletteVariant) {
        self.ppu.set_palette_variant(variant);
    }

    /// Sets the pressed Power Pad buttons (bit `i` = button `i + 1`).
    pub fn set_power_pad(&mut self, port: usize, buttons: u16) {
        if port < 2 {
            self.peripherals.power_pad[port].buttons = buttons & 0x0FFF;
            if self.strobe {
                self.peripherals.power_pad[port].reload();
            }
        }
    }

    /// Replaces the Family BASIC keyboard matrix (one byte per row, low nibble
    /// = column half 0, high nibble = half 1; a set bit means the key is held).
    pub fn set_family_keyboard(&mut self, keys: [u8; 9]) {
        self.peripherals.keyboard.keys = keys;
    }

    /// Replaces the Subor keyboard matrix (13 rows, active-high).
    pub fn set_subor_keyboard(&mut self, rows: [u8; 13]) {
        self.peripherals.subor.rows = rows;
    }

    /// Changes the output sample rate.
    pub fn set_sample_rate(&mut self, rate: f32) {
        if rate > 0.0 {
            self.audio_rate = rate;
            self.resampler =
                crate::resampler::Resampler::new(rate.round() as u32, self.timing.cpu_hz() as f64);
            self.apply_audio_preferences();
        }
    }

    /// Selects the resampler kernel shape.
    pub fn set_audio_quality(&mut self, quality: AudioQuality) {
        self.audio_quality = quality;
        self.resampler.set_quality(quality);
    }

    /// Selects the analog output filter model.
    pub fn set_audio_filters(&mut self, filters: AudioFilterModel) {
        self.audio_filters = filters;
        self.resampler.set_filter_model(filters);
    }

    /// Sets the per-channel mixer gains.
    pub fn set_channel_gains(&mut self, gains: [f32; 6]) {
        self.channel_gains = gains.map(|gain| gain.clamp(0.0, 1.0));
        self.apu.set_channel_gains(self.channel_gains);
    }

    /// Selects which audio sources reach the mixer.
    pub fn set_audio_source(&mut self, source: AudioSource) {
        self.audio_source = source;
    }

    /// Selects the work-RAM fill policy applied at power-on and by
    /// [`System::reload_work_ram`].
    ///
    /// A soft reset never rewrites work RAM; it is left byte-identical.
    pub fn set_ram_clear(&mut self, mode: RamClear) {
        self.ram_clear = mode;
    }

    /// Applies the current work-RAM fill policy to memory immediately.
    ///
    /// Used while configuring a freshly built system so the selected power-on
    /// fill takes effect without running a full reset.
    pub fn reload_work_ram(&mut self) {
        self.apply_ram_clear();
    }

    /// Selects the PPU register behaviour on a soft reset.
    pub fn set_ppu_reset_behavior(&mut self, behavior: PpuResetBehavior) {
        self.ppu_reset = behavior;
    }

    /// Replaces the cheat overlay and applies any raw RAM writes immediately.
    #[cfg(feature = "cheats")]
    pub fn set_cheats(&mut self, cheats: &[Cheat]) {
        self.cheats = cheats.to_vec();
        self.apply_ram_cheats();
    }

    /// Applies a Game Genie substitution to a PRG read.
    #[cfg(feature = "cheats")]
    fn genie_read(&self, address: u16, original: u8) -> u8 {
        for cheat in &self.cheats {
            if let Cheat::GameGenie {
                address: code_address,
                value,
                compare,
                ..
            } = cheat
            {
                if *code_address == address && compare.is_none_or(|expected| expected == original) {
                    return *value;
                }
            }
        }
        original
    }

    #[cfg(not(feature = "cheats"))]
    fn genie_read(&self, _address: u16, original: u8) -> u8 {
        original
    }

    /// Writes raw RAM cheats before each frame.
    #[cfg(feature = "cheats")]
    fn apply_ram_cheats(&mut self) {
        for cheat in &self.cheats {
            if let Cheat::Ram { address, value } = cheat {
                if *address < 0x2000 {
                    self.ram[usize::from(*address) & 0x07FF] = *value;
                }
            }
        }
    }

    #[cfg(not(feature = "cheats"))]
    fn apply_ram_cheats(&mut self) {}

    /// Re-applies the host's audio preferences to a freshly built or restored
    /// resampler/APU.
    fn apply_audio_preferences(&mut self) {
        self.resampler.set_quality(self.audio_quality);
        self.resampler.set_filter_model(self.audio_filters);
        self.apu.set_channel_gains(self.channel_gains);
    }

    /// Supplies the 64-entry table used by the custom palette.
    pub fn set_palette_table(&mut self, table: [[u8; 3]; 64]) {
        self.ppu.set_palette_table(table);
    }

    /// Selects the regional timing model (NTSC, PAL or Dendy).
    ///
    /// The PPU scanline count and the CPU/PPU clock ratio follow the region.
    /// PAL/Dendy run without the NTSC odd-frame dot skip.
    pub fn set_region(&mut self, region: crate::clock::Region) {
        self.apu.set_pal(region == crate::clock::Region::Pal);
        self.timing = Timing::for_region(region);
        self.ppu.timing = self.timing;
        self.ppu_credit = 0;
        // Keep the NTSC-only gate true across a runtime region change: a
        // caller that builds an NTSC image and then selects PAL (or the
        // reverse) must not leave the phase-locked stepper enabled on the
        // wrong region. When the mode changes, reseed the schedule counters
        // from the current CPU cycle so the cumulative relation still holds.
        let ares_timeline = ares_timeline_requested(region);
        let ownership = ownership_requested(region);
        let phase_locked = phase_stepping_requested(region) || ares_timeline || ownership;
        if phase_locked != self.phase_locked
            || ares_timeline != self.ares_timeline
            || ownership != self.ownership
        {
            self.ares_timeline = ares_timeline;
            self.ownership = ownership;
            self.phase_locked = phase_locked;
            self.ppu.phase_locked = phase_locked;
            self.phase_origin = if ownership {
                ARES_ACCESS_ORIGIN
            } else {
                timeline_origin(ares_timeline, phase_locked, phase_origin_requested())
            };
            self.phase_cycles = self.cycle_count;
            self.phase_dots = scheduled_dots(self.cycle_count, self.phase_origin, self.timing);
            self.phase_cycle_pending = false;
            self.ownership_cpu = 0;
            self.ownership_ppu = 0;
        }
        self.set_sample_rate(self.audio_rate);
    }

    /// Regional timing in use.
    #[must_use]
    pub const fn timing(&self) -> Timing {
        self.timing
    }

    /// Diagnostic phase counter for the phase-locked stepper:
    /// `(CPU cycles, PPU dots)` delivered on the cumulative schedule.
    #[must_use]
    pub const fn phase_schedule(&self) -> (u64, u64) {
        (self.phase_cycles, self.phase_dots)
    }

    /// Advances exactly one CPU cycle on the phase-locked cumulative schedule.
    ///
    /// The dot count elapsed by the end of cycle `n` is
    /// `floor(n * cpu_divider / ppu_divider)`; the difference from the dots
    /// already delivered is this cycle's share. The ratio is exact for NTSC
    /// and Dendy (three dots) and repeats 3,3,3,3,4 on PAL.
    fn advance_scheduled_cycle(&mut self) {
        self.phase_cycles += 1;
        let target = scheduled_dots(self.phase_cycles, self.phase_origin, self.timing);
        let dots = target.saturating_sub(self.phase_dots) as u32;
        // The model's own arithmetic: once the fractional clocks are paid
        // off, no CPU cycle can contain more than four PPU dots (PAL's
        // 3,3,3,3,4 pattern) and the delivered total must equal the target.
        debug_assert!(dots <= 4, "phase-locked cycle delivered {dots} PPU dots");
        self.advance_ppu_cycle(dots);
        debug_assert_eq!(
            self.phase_dots, target,
            "phase-locked schedule drifted from floor(c * cpu / ppu)"
        );
    }

    /// Advances one PPU dot on the ownership timeline.
    ///
    /// The master clock charges every dot slot, including the odd-frame
    /// pre-render skip. That is the measured rule: the CPU does not stall for
    /// the PPU, so a skipped dot cannot create an extra dot before the next
    /// bus access. Charging it keeps the CPU-cycle-to-dot relation identical
    /// to the phase-locked schedule while the coordinate is lost, which is
    /// what ares' unsynchronised skip is observable as (see
    /// `docs/plans/per-dot-ownership.md`). The `skipped_dot` flag is kept for
    /// the diagnostic assertion below and for future skip-aware work.
    fn ownership_step_dot(&mut self) {
        // Only the diagnostic event log reads this; the emulation does not.
        self.ppu.cpu_cycle = self.cycle_count;
        let line = self.ppu.scanline;
        let dot = self.ppu.dot;
        self.ppu.step_dot();
        self.ownership_ppu = self
            .ownership_ppu
            .saturating_add(u64::from(self.timing.ppu_divider));
        if self.ppu.skipped_dot {
            // A skip drops one PPU coordinate. It still consumes the slot; a
            // catch-up dot here would move the next access by one dot and
            // break Great Tank / Iron Tank at the first skip (measured).
            self.ppu.skipped_dot = false;
        }
        let line_after = self.ppu.scanline;
        let dot_after = self.ppu.dot;
        let rendered = (line_after <= 239 || line_after == 261) && self.ppu.mask & 0x18 != 0;
        if rendered && line == line_after && dot < 260 && dot_after >= 260 {
            self.cart.clock_scanline();
        }
        // MMC3-family counters clock on filtered PPU A12 edges, including
        // manual $2006/$2007 address changes while rendering is disabled.
        if self.has_mmc3_a12 {
            let irq_before = self.cart.irq_line();
            self.cart.sync_a12();
            if !irq_before && self.cart.irq_line() {
                mmc3_irq_log(
                    "IRQ",
                    self.ppu.frames,
                    self.ppu.scanline,
                    self.ppu.dot,
                    self.cart.mmc3_irq_state(),
                );
            }
        }
    }

    /// Accounts for one CPU cycle on the per-dot ownership timeline.
    ///
    /// The CPU clock moves by one cycle and the PPU consumes dots until it has
    /// reached the ownership point for the next bus access. The point lags the
    /// CPU clock by one CPU cycle, the measured origin the ares timeline locks
    /// in (see `ARES_ACCESS_ORIGIN`). Every dot slot is charged, skipped or
    /// not, so NTSC consumes exactly three slots per cycle.
    fn ownership_advance_cycle(&mut self) {
        self.ownership_cpu = self
            .ownership_cpu
            .saturating_add(u64::from(self.timing.cpu_divider));
        let target = self
            .ownership_cpu
            .saturating_sub(u64::from(self.timing.cpu_divider));
        let mut dots = 0u32;
        while self.ownership_ppu < target {
            self.ownership_step_dot();
            dots += 1;
            // Exactly three dots per NTSC cycle. The guard only protects
            // against a corrupted clock.
            if dots > 8 {
                break;
            }
        }
    }

    /// PPU dots for the current CPU cycle, spreading the fractional remainder.
    fn next_cpu_dots(&mut self) -> u32 {
        self.ppu_credit += self.timing.cpu_divider;
        let mut dots = 0u32;
        while self.ppu_credit >= self.timing.ppu_divider {
            self.ppu_credit -= self.timing.ppu_divider;
            dots += 1;
        }
        dots
    }

    /// Executes one CPU instruction (including any DMA stalls it triggers)
    /// and returns the cycles consumed.
    ///
    /// Intended for debuggers and single-step tracing; ordinary use should
    /// call [`System::run_frame`].
    pub fn step_instruction(&mut self) -> u32 {
        let mut cpu = self.cpu;
        let cycles = cpu.step(self);
        self.cpu = cpu;
        self.pump_dma();
        cycles.max(1)
    }

    /// Executes any cartridge DMA request recorded by the mapper.
    fn pump_dma(&mut self) {
        while let Some(request) = self.cart.take_dma() {
            let mut source = request.source;
            for index in 0..u32::from(request.len) {
                let byte = if request.source_rom {
                    self.cart.prg_linear(source as usize)
                } else {
                    self.dma_cpu_read(source as u16)
                };
                let target = request.target.wrapping_add(index as u16);
                if request.to_ppu {
                    self.ppu.dma_write(target, byte);
                } else {
                    self.dma_cpu_write(target, byte);
                }
                source = source.wrapping_add(1);
            }
        }
    }

    fn dma_cpu_read(&self, address: u16) -> u8 {
        if address < 0x2000 {
            self.ram[usize::from(address) & 0x07FF]
        } else {
            self.cart.cpu_read(address)
        }
    }

    fn dma_cpu_write(&mut self, address: u16, value: u8) {
        if address < 0x2000 {
            self.ram[usize::from(address) & 0x07FF] = value;
        } else {
            // Go through the normal bus so PPU/APU/cartridge registers see
            // the transfer (the UM6578 uploads its palette at $2040).
            self.write(address, value);
        }
    }

    /// The active 8 KiB CHR window (including mappers with shared CHR).
    #[must_use]
    #[cfg(feature = "debug")]
    pub fn debug_chr(&self) -> Vec<u8> {
        (0..0x2000u16)
            .map(|address| self.ppu.debug_chr_byte(address))
            .collect()
    }

    /// A one-line CPU/PPU/APU state summary for debugger output.
    #[must_use]
    #[cfg(feature = "debug")]
    pub fn debug_state(&self) -> String {
        let r = &self.cpu.registers;
        format!(
            "frame={} pc={:04X} a={:02X} x={:02X} y={:02X} sp={:02X} p={:02X} | ppu sl={} dot={} ctrl={:02X} mask={:02X} v={:04X} t={:04X} | apu cyc={}",
            self.ppu.frames,
            r.pc,
            r.a,
            r.x,
            r.y,
            r.sp,
            r.p.bits(),
            self.ppu.scanline,
            self.ppu.dot,
            self.ppu.ctrl,
            self.ppu.mask,
            self.ppu.v,
            self.ppu.t,
            self.apu.cycles(),
        )
    }

    /// Retains a legacy state fingerprint alias for the loaded cartridge, so
    /// states created before FDS input normalization still load when the
    /// original input bytes are supplied.
    pub fn add_legacy_state_fingerprint(&mut self, fingerprint: u64) {
        self.cart.add_legacy_fingerprint(fingerprint);
    }

    /// Serializes the whole console state (mapper state included).
    #[cfg(feature = "save-states")]
    pub fn save_state(&self) -> Result<Vec<u8>, String> {
        let mut out = Vec::new();
        out.extend_from_slice(STATE_MAGIC);
        out.extend_from_slice(&self.cart.fingerprint().to_le_bytes());
        let mut cart_state = Vec::new();
        self.cart.save_state(&mut cart_state)?;
        out.extend_from_slice(&(cart_state.len() as u32).to_le_bytes());
        out.extend_from_slice(&cart_state);
        let state = SystemStateRef {
            cpu: &self.cpu,
            ppu: &self.ppu,
            apu: &self.apu,
            ram: self.ram,
            controllers: &self.controllers,
            devices: &self.devices,
            zapper: &self.zapper,
            zapper_frame: self.zapper_frame,
            peripherals: &self.peripherals,
            strobe: self.strobe,
            stereo_enabled: self.stereo_enabled,
            stereo_latch: self.stereo_latch,
            stereo_eye: self.stereo_eye,
            bandai_microphone: self.bandai_microphone,
            vs_input: self.vs_input,
            vs_coin_latch: self.vs_coin_latch,
            vs_coin_frames: self.vs_coin_frames,
            timing: self.timing,
            ppu_credit: self.ppu_credit,
            phase: self.phase,
            shift: &self.shift,
            open_bus: self.open_bus,
            internal_bus: self.internal_bus,
            stall_cycles: self.stall_cycles,
            first_frame_pending: self.first_frame_pending,
            rmw_dummy: self.rmw_dummy,
            dma_event: self.dma_event,
            cpu_pc: self.cpu_pc,
            dmc_carry: self.dmc_carry,
            end_dots: self.end_dots,
            cycle_count: self.cycle_count,
            dma: self.dma,
            audio_rate: self.audio_rate,
            resampler: &self.resampler,
            drop_leading_audio_sample: self.drop_leading_audio_sample,
        };
        let payload = bincode::serialize(&state).map_err(|err| err.to_string())?;
        out.extend_from_slice(&payload);
        Ok(out)
    }

    /// Restores a state produced by [`System::save_state`].
    #[cfg(feature = "save-states")]
    pub fn load_state(&mut self, data: &[u8]) -> Result<(), String> {
        if data.len() > MAX_STATE_BYTES {
            return Err("save state is larger than the 64 MiB limit".into());
        }
        if data.len() < 8 + 8 + 4 || (&data[..8] != STATE_MAGIC && &data[..8] != LEGACY_STATE_MAGIC)
        {
            return Err("not an Unko state (bad magic/version)".into());
        }
        let legacy_state = &data[..8] == LEGACY_STATE_MAGIC;
        let fingerprint = u64::from_le_bytes(
            data[8..16]
                .try_into()
                .map_err(|_| "truncated state fingerprint".to_string())?,
        );
        if !self.cart.accepts_fingerprint(fingerprint) {
            return Err("state belongs to a different ROM".into());
        }
        let cart_len = u32::from_le_bytes(
            data[16..20]
                .try_into()
                .map_err(|_| "truncated state length".to_string())?,
        ) as usize;
        let cart_end = 20usize
            .checked_add(cart_len)
            .filter(|end| *end <= data.len())
            .ok_or("truncated mapper state")?;
        use bincode::Options as _;
        let state: SystemState = bincode::DefaultOptions::new()
            .with_fixint_encoding()
            .allow_trailing_bytes()
            .with_limit(MAX_STATE_BYTES as u64)
            .deserialize(&data[cart_end..])
            .map_err(|err| err.to_string())?;
        // Decode the whole payload before touching the live machine, so a
        // malformed SystemState cannot leave the cartridge committed to a
        // mapper state that no longer matches the rest of the system.
        if legacy_state {
            self.cart.load_legacy_state(&data[20..cart_end])?;
        } else {
            self.cart.load_state(&data[20..cart_end])?;
        }
        self.cpu = state.cpu;
        self.ppu = state.ppu;
        self.apu = state.apu;
        self.ram = state.ram;
        self.controllers = state.controllers;
        self.devices = state.devices;
        self.zapper_present = self.devices.contains(&PortDevice::Zapper);
        self.zapper = state.zapper;
        self.zapper_frame = state.zapper_frame;
        self.peripherals = state.peripherals;
        self.strobe = state.strobe;
        self.stereo_enabled = state.stereo_enabled;
        self.stereo_latch = state.stereo_latch;
        self.stereo_eye = state.stereo_eye;
        self.bandai_microphone = state.bandai_microphone;
        self.vs_input = state.vs_input;
        self.vs_coin_latch = state.vs_coin_latch;
        self.vs_coin_frames = state.vs_coin_frames;
        self.timing = state.timing;
        self.ppu_credit = state.ppu_credit;
        self.phase = state.phase;
        self.shift = state.shift;
        self.open_bus = state.open_bus;
        self.internal_bus = state.internal_bus;
        self.stall_cycles = state.stall_cycles;
        self.first_frame_pending = state.first_frame_pending;
        self.rmw_dummy = state.rmw_dummy;
        self.dma_event = state.dma_event;
        self.cpu_pc = state.cpu_pc;
        self.dmc_carry = state.dmc_carry;
        self.end_dots = state.end_dots;
        self.cycle_count = state.cycle_count;
        self.dma = state.dma;
        self.audio_rate = state.audio_rate;
        self.resampler = state.resampler;
        self.drop_leading_audio_sample = state.drop_leading_audio_sample;
        // The state carries the resampler cursor but not the host's quality,
        // filter or mixer preferences; re-apply them (and the APU gains) now.
        self.apply_audio_preferences();
        self.audio.clear();
        self.sync_cartridge();
        Ok(())
    }

    /// Runs one full display frame.
    pub fn run_frame(&mut self) -> u32 {
        self.sync_cartridge();
        self.apply_ram_cheats();
        self.audio.clear();
        if self.first_frame_pending {
            self.first_frame_pending = false;
            self.ppu.present();
            self.record_frame_state();
            #[cfg(feature = "debug")]
            self.maybe_dump_ppu_state();
            return 0;
        }
        let start = self.ppu.frames;
        // OUT1 selects the eye for the field that is about to be rendered.
        // Games change it during the previous vertical blank, so capture it at
        // the frame boundary (entry) rather than after this frame's vblank.
        let field_eye = if self.stereo_latch {
            StereoEye::Right
        } else {
            StereoEye::Left
        };
        let mut steps = 0u32;
        while self.ppu.frames == start && steps < 2_000_000 {
            #[cfg(feature = "apu-trace")]
            if let Some(trace) = &mut self.exec_trace {
                trace.push((self.cpu.cycles, self.cpu.registers.pc));
            }
            let mut cpu = self.cpu;
            let cycles = cpu.step(self);
            self.cpu = cpu;
            self.pump_dma();
            steps += cycles.max(1);
            if self.cpu.halted {
                break;
            }
        }
        // Tag the completed field with the eye sampled at its start.
        if self.ppu.frames != start {
            self.stereo_eye = field_eye;
            self.tick_vs_coins();
        }
        self.ppu.present();
        self.resampler.drain_into(&mut self.audio);
        self.record_frame_state();
        #[cfg(feature = "debug")]
        self.maybe_dump_ppu_state();
        steps
    }

    /// Which intra-frame point `UNKO_PPU_DUMP` samples.
    ///
    /// `frame` is the original completed-frame boundary. `dma_done` writes
    /// the dump when the 256-byte `$4014` copy for the selected frame
    /// completes, so the OAM bytes are the page the game just transferred
    /// rather than whatever a boundary hook of a different engine happens to
    /// see. Unknown or unset values keep the default.
    ///
    /// The counters are aligned differently at the two points. A matched ares
    /// `dma_done` dump uses `ARES_PPU_DUMP_FRAME == UNKO_PPU_DUMP_FRAME - 1`
    /// because the unko completed-frame counter is one ahead during the same
    /// intra-frame transfer (unko `FRAME=49` is ares `FRAME=48`).
    #[cfg(feature = "debug")]
    fn ppu_dump_point_is_dma_done() -> bool {
        matches!(
            std::env::var("UNKO_PPU_DUMP_POINT").as_deref(),
            Ok("dma_done")
        )
    }

    /// Writes a byte-for-byte PPU memory dump when `UNKO_PPU_DUMP` is set.
    ///
    /// Diagnostic only, and off unless the variable names a path. The named
    /// frame (`UNKO_PPU_DUMP_FRAME`, default 30) is selected by the completed
    /// frame counter, the same counter `--frame-state` records, so the dump
    /// lands on the same frame boundary as the ares `ARES_PPU_DUMP` probe.
    /// `UNKO_PPU_DUMP_POINT` selects that boundary (`frame`, the default) or
    /// the completion of the selected frame's `$4014` OAM transfer
    /// (`dma_done`). Layout: 8192 bytes CHR, then the 2048-byte physical
    /// CIRAM page, then 256 bytes OAM. CIRAM is `vram[0..0x800]`, the two
    /// physical pages a horizontal/vertical mirroring board maps into
    /// `$2000-$2FFF`.
    #[cfg(feature = "debug")]
    fn maybe_dump_ppu_state(&self) {
        if Self::ppu_dump_point_is_dma_done() {
            return;
        }
        self.dump_ppu_state_if_selected();
    }

    /// Dump hook for the `dma_done` point, called from `step_dma` on the
    /// cycle the selected frame's OAM transfer lands its 256th byte.
    #[cfg(feature = "debug")]
    fn maybe_dump_ppu_state_after_oam_dma(&self) {
        if !Self::ppu_dump_point_is_dma_done() {
            return;
        }
        self.dump_ppu_state_if_selected();
    }

    /// Writes the dump when the selected frame is the current one.
    #[cfg(feature = "debug")]
    fn dump_ppu_state_if_selected(&self) {
        let Some(path) = std::env::var_os("UNKO_PPU_DUMP") else {
            return;
        };
        let target = std::env::var("UNKO_PPU_DUMP_FRAME")
            .ok()
            .and_then(|value| value.parse::<u64>().ok())
            .unwrap_or(30);
        if self.ppu.frames != target {
            return;
        }
        let mut bytes = self.debug_chr();
        bytes.extend_from_slice(&self.ppu.vram[..0x800]);
        bytes.extend_from_slice(&self.ppu.oam);
        let _ = std::fs::write(path, bytes);
    }

    /// The most recently rendered RGBA8 frame.
    #[must_use]
    pub fn video(&self) -> &[u8] {
        self.ppu.video()
    }

    /// Audio produced by the last frame.
    #[must_use]
    pub fn audio(&self) -> &[f32] {
        &self.audio
    }

    /// Starts collecting per-CPU-cycle APU channel outputs for debugging.
    #[cfg(feature = "apu-trace")]
    pub fn start_apu_trace(&mut self) {
        self.apu_trace = Some(Vec::new());
    }

    /// Takes the per-CPU-cycle trace: `(apu_cycles, [p1, p2, tri, noise, dmc,
    /// apu_mix, expansion_mix, total])`.
    #[cfg(feature = "apu-trace")]
    #[must_use]
    pub fn take_apu_trace(&mut self) -> ApuTrace {
        self.apu_trace.take().unwrap_or_default()
    }

    /// Starts collecting `(CPU cycle, PC)` per executed instruction.
    #[cfg(feature = "apu-trace")]
    pub fn start_exec_trace(&mut self) {
        self.exec_trace = Some(Vec::new());
    }

    /// Takes the per-instruction execution trace.
    #[cfg(feature = "apu-trace")]
    #[must_use]
    pub fn take_exec_trace(&mut self) -> Vec<(u64, u16)> {
        self.exec_trace.take().unwrap_or_default()
    }

    /// Starts collecting expansion-port writes as `(CPU cycle, address, byte)`.
    #[cfg(feature = "apu-trace")]
    pub fn start_expansion_trace(&mut self) {
        self.expansion_trace = Some(Vec::new());
    }

    /// Takes the expansion-port write trace.
    #[cfg(feature = "apu-trace")]
    #[must_use]
    pub fn take_expansion_trace(&mut self) -> Vec<(u64, u16, u8)> {
        self.expansion_trace.take().unwrap_or_default()
    }

    /// Starts a diagnostic CPU bus trace in the ares probe format.
    ///
    /// Every CPU read writes `R ADDR VV pc=PC` (the value actually returned)
    /// and every CPU write writes `W ADDR VV pc=PC` (the value written), all
    /// uppercase hex. The PC is the instruction PC. Nothing is recorded until
    /// this is called, so the disabled path costs one `Option` check per bus
    /// access. Call [`System::finish_bus_trace`] to flush the writer.
    pub fn start_bus_trace(&mut self, writer: Box<dyn Write>) {
        self.bus_trace = Some(BusTrace { writer });
    }

    /// Flushes and stops the bus trace started by [`System::start_bus_trace`].
    pub fn finish_bus_trace(&mut self) -> std::io::Result<()> {
        if let Some(mut trace) = self.bus_trace.take() {
            trace.writer.flush()?;
        }
        Ok(())
    }

    /// Starts a diagnostic dump of the canonical per-frame state record.
    ///
    /// At the end of every [`System::run_frame`] one fixed-size record is
    /// appended. The record is little-endian, 2112 bytes, with no padding:
    ///
    /// ```text
    /// offset  size  field
    /// 0       4     magic "FST1"
    /// 4       4     frame index (u32)
    /// 8       2048  CPU work RAM $0000-$07FF
    /// 2056    32    palette RAM $3F00-$3F1F
    /// 2088    1     canonical ctrl (bits 7-2 of $2000, bits 1-0 loopy-t nametable)
    /// 2089    1     PPU $2001 shadow (mask)
    /// 2090    1     PPU $2002 shadow (status, as last exposed)
    /// 2091    1     loopy-t fine Y (bits 12-14)
    /// 2092    1     PPU $2006 loopy-v low byte
    /// 2093    1     PPU $2006 loopy-t high byte
    /// 2094    1     mirroring mode (0=one-low,1=one-high,2=vertical,3=horizontal)
    /// 2095    1     CPU stack pointer (SP)
    /// 2096    16    reserved, zero
    /// ```
    ///
    /// The register fields are chosen so ares can produce the same quantity.
    /// `ctrl` bits 7-2 are the last `$2000` write and bits 1-0 come from the
    /// loopy-t nametable (`t >> 10`), because ares stores the `$2006` address
    /// writes in the same nametable field; see the equivalence table in
    /// `tools/ares-nes-accuracy/README.md`.
    ///
    /// Nothing is recorded until this is called, so the disabled path costs one
    /// `Option` check per frame. Call [`System::finish_frame_state_dump`] to
    /// flush the writer.
    pub fn start_frame_state_dump(&mut self, writer: Box<dyn Write>) {
        self.frame_state = Some(FrameStateDump { writer, frame: 0 });
    }

    /// Flushes and stops the dump started by [`System::start_frame_state_dump`].
    pub fn finish_frame_state_dump(&mut self) -> std::io::Result<()> {
        if let Some(mut dump) = self.frame_state.take() {
            dump.writer.flush()?;
        }
        Ok(())
    }

    /// Starts a diagnostic per-instruction CPU cycle trace.
    ///
    /// At the start of every executed instruction one line is written:
    ///
    /// ```text
    /// <instruction_index> <cpu_cycle> <PC hex 4>
    /// ```
    ///
    /// `cpu_cycle` is the cumulative CPU cycle count since reset at the start
    /// of the instruction. Nothing is recorded until this is called, so the
    /// disabled path costs one `Option` check per instruction. Call
    /// [`System::finish_cycle_trace`] to flush the writer.
    pub fn start_cycle_trace(&mut self, writer: Box<dyn Write>) {
        self.cycle_trace = Some(CycleTrace { writer, index: 0 });
    }

    /// Flushes and stops the trace started by [`System::start_cycle_trace`].
    pub fn finish_cycle_trace(&mut self) -> std::io::Result<()> {
        if let Some(mut trace) = self.cycle_trace.take() {
            trace.writer.flush()?;
        }
        Ok(())
    }

    /// Starts a diagnostic per-cycle CPU bus trace.
    ///
    /// One line per CPU cycle, with no padding:
    ///
    /// ```text
    /// <cpu_cycle> <addr:04X> <rw> <data:02X> <opcode:02X> <pc:04X>
    /// ```
    ///
    /// `cpu_cycle` starts at 1 for the first cycle after the reset vector is
    /// fetched. `addr`/`rw`/`data` are the bus access for that cycle; an
    /// internal cycle that performs no access is `0000 R 00`. `opcode` is the
    /// byte fetched by the instruction's first cycle and `pc` is the
    /// instruction-start PC. Normally started from `UNKO_CPU_CYCLE_TRACE`;
    /// this method exists so tests can supply a sink.
    pub fn start_cpu_cycle_trace(&mut self, writer: Box<dyn Write>) {
        self.cpu_cycle_trace = Some(CpuCycleTrace {
            writer,
            started: false,
            base_cycle: 0,
            instr_pc: 0,
            opcode: 0,
            expect_opcode: false,
            pending: None,
        });
    }

    /// Flushes and stops the trace started by
    /// [`System::start_cpu_cycle_trace`].
    pub fn finish_cpu_cycle_trace(&mut self) -> std::io::Result<()> {
        if let Some(mut trace) = self.cpu_cycle_trace.take() {
            trace.writer.flush()?;
        }
        Ok(())
    }

    /// Appends one canonical record when a frame-state dump is active.
    ///
    /// A diagnostic writer; a broken output file must not stop emulation, so
    /// write errors are ignored (as with the bus trace).
    fn record_frame_state(&mut self) {
        if self.frame_state.is_none() {
            return;
        }
        let mut record = [0u8; FRAME_STATE_RECORD_LEN];
        record[0..4].copy_from_slice(b"FST1");
        let frame = self.frame_state.as_ref().map_or(0, |dump| dump.frame);
        record[4..8].copy_from_slice(&frame.to_le_bytes());
        record[8..8 + 0x800].copy_from_slice(&self.ram);
        record[2056..2088].copy_from_slice(&self.ppu.palette);
        // Canonical ctrl: bits 7-2 are the last $2000 write; bits 1-0 are the
        // loopy-t nametable, the only quantity ares keeps for the low bits
        // (ares folds $2006 address writes into the same register).
        record[2088] = (self.ppu.ctrl & 0xFC) | (((self.ppu.t >> 10) & 3) as u8);
        record[2089] = self.ppu.mask;
        record[2090] = self.ppu.status;
        // Fine Y is the vertical scroll latch (bits 12-14 of loopy t).
        record[2091] = ((self.ppu.t >> 12) & 7) as u8;
        record[2092] = (self.ppu.v & 0xFF) as u8;
        record[2093] = ((self.ppu.t >> 8) & 0xFF) as u8;
        record[2094] = match self.cart.mirroring() {
            Mirroring::SingleLower => 0,
            Mirroring::SingleUpper => 1,
            Mirroring::Vertical => 2,
            Mirroring::Horizontal => 3,
            // Four-screen has no code in the canonical 0..=3 set; it is
            // recorded as horizontal and documented as such.
            Mirroring::FourScreen => 3,
        };
        // The raw 6502 stack pointer, distinct from reconstructible PPU state.
        record[2095] = self.cpu.registers.sp;
        if let Some(dump) = &mut self.frame_state {
            let _ = dump.writer.write_all(&record);
            dump.frame = frame.wrapping_add(1);
        }
    }

    /// Current audio sample rate.
    #[must_use]
    pub const fn sample_rate(&self) -> f32 {
        self.audio_rate
    }

    /// Sets the FDS transfer-speed multiplier.
    pub fn set_fds_speed(&mut self, speed: u8) {
        self.cart.set_fds_speed(speed);
    }

    /// Enables or disables automatic FDS side swapping.
    pub fn set_fds_auto_side_swap(&mut self, enabled: bool) {
        self.cart.set_fds_auto_side_swap(enabled);
    }

    /// Inserts an FDS disk side (`Some`) or ejects (`None`); no-op for
    /// non-FDS cartridges.
    pub fn insert_disk_side(&mut self, side: Option<usize>) {
        self.cart.insert_disk_side(side);
    }

    /// Number of sides in an FDS image (0 for iNES cartridges).
    #[must_use]
    pub fn disk_side_count(&self) -> usize {
        self.cart.disk_side_count()
    }

    /// Currently inserted FDS side.
    #[must_use]
    pub fn current_disk_side(&self) -> usize {
        self.cart.current_disk_side()
    }

    /// Returns the raw `.fds` image with pending write-mode changes flushed
    /// (empty for cartridges).
    pub fn save_disk_image(&mut self) -> Vec<u8> {
        self.cart.save_disk_image()
    }

    /// Battery-backed PRG RAM, if any.
    #[must_use]
    pub fn sram(&self) -> &[u8] {
        self.cart.prg_ram()
    }

    /// Re-copies the CHR-ROM window from the cartridge. Called on `$2006`
    /// writes and `$2007` reads so a mid-frame CHR bank switch is visible to
    /// `$2007` readback (mapper self-tests switch banks and read them back).
    fn refresh_chr(&mut self) {
        if self.cart.chr_is_ram() {
            self.ppu.set_chr_ram_map(self.cart.chr_ram_map());
            self.sync_chr_ram_writable();
        } else {
            for address in 0..0x2000u16 {
                self.ppu.chr[usize::from(address)] = self.cart.ppu_read(address);
            }
        }
    }

    /// Keeps the PPU's cached CHR-RAM write permission in step with the
    /// cartridge, including direct `System::cart` register writes.
    fn sync_chr_ram_writable(&mut self) {
        self.ppu.set_chr_ram_writable(self.cart.chr_ram_writable());
    }

    /// Pushes MMC2/MMC4 CHR latch registers to the PPU immediately.
    ///
    /// A CPU `$2007` pattern-table access goes through the same latch state
    /// as a rendering fetch, so a bank write must be visible in the same
    /// frame. The per-frame cartridge sync alone is too late for the
    /// boot-time tag checks in board test ROMs.
    fn sync_mmc2_banks(&mut self) {
        if let Some(banks) = self.cart.chr_banks() {
            self.ppu.set_mmc2_banks(banks);
        }
    }

    fn sync_mirroring(&mut self) {
        let mirroring = self.cart.mirroring();
        if self.ppu.mirroring != mirroring {
            self.ppu.mirroring = mirroring;
        }
    }

    fn sync_cartridge(&mut self) {
        // CHR-ROM is copied once per frame; mid-frame bank switches are an A4
        // follow-up. CHR-RAM is owned by the PPU because games upload tiles to
        // it through $2007, so it must not be overwritten.
        if self.cart.chr_banks().is_some() {
            self.sync_mmc2_banks();
        } else if !self.cart.chr_is_ram() {
            for address in 0..0x2000u16 {
                self.ppu.chr[usize::from(address)] = self.cart.ppu_read(address);
            }
        } else {
            self.ppu.set_chr_ram_map(self.cart.chr_ram_map());
        }
        self.sync_chr_ram_writable();
        self.sync_mirroring();
        self.ppu
            .set_rom_nametable_banks(self.cart.rom_nametable_banks());
        self.ppu
            .set_rom_nametable_quadrants(self.cart.rom_nametable_quadrants());
        self.ppu
            .set_nametable_quadrants(self.cart.nametable_quadrants());
        self.ppu.set_nametable_map(self.cart.nametable_map());
        if let Some(qt) = self.cart.qtram() {
            self.ppu.set_qtram(qt);
        }
        if let Some(aux) = self.cart.a12_irq() {
            self.ppu.set_a12_irq(aux);
        }
        if let Some(aux) = self.cart.mmc3_a12() {
            self.ppu.set_mmc3_a12(aux);
        }
    }

    /// Reads a byte from the CPU address space without side effects.
    ///
    /// Intended for test harnesses that inspect RAM (e.g. AccuracyCoin result
    /// bytes); PPU/APU registers are not modelled here.
    #[must_use]
    pub fn read_ram(&self, address: u16) -> u8 {
        self.peek(address)
    }

    /// Reads a byte from the PPU's 4 KiB VRAM without side effects.
    ///
    /// The address is masked to 12 bits, so `$2000-$2FFF` maps directly to
    /// the four nametables. Mirroring is not applied; a test harness that
    /// wants the first nametable reads `$2000`.
    #[must_use]
    pub fn vram_peek(&self, address: u16) -> u8 {
        self.ppu.vram[usize::from(address & 0x0FFF)]
    }

    /// Side-effect-free read for the debugger.
    ///
    /// CPU reads do not touch `$2002` latches, `$2007` buffers or controller
    /// shift registers; PPU reads use the current `v`-independent address.
    #[must_use]
    #[cfg(feature = "debug")]
    pub fn debug_peek(&self, space: DebugSpace, address: u16) -> u8 {
        match space {
            DebugSpace::Cpu => match address {
                0x0000..=0x1FFF => self.ram[usize::from(address) & 0x07FF],
                0x2000..=0x3FFF => self.ppu.debug_register_peek(address & 7),
                0x4015 => self.apu.status_peek(),
                0x4016 | 0x4017 => 0,
                0x4020..=0xFFFF => self.cart.cpu_read(address),
                _ => 0,
            },
            DebugSpace::Ppu => self.ppu.debug_peek(address),
            DebugSpace::Oam => self.ppu.oam[usize::from(address & 0xFF)],
        }
    }

    /// Debugger write. Returns `false` for read-only addresses.
    ///
    /// Only RAM (`$0000-$1FFF`, `$6000-$7FFF`), PPU memory and OAM are
    /// writable; registers and ROM are rejected so the frontend can report
    /// them instead of silently discarding the edit.
    #[cfg(feature = "debug")]
    pub fn debug_poke(&mut self, space: DebugSpace, address: u16, value: u8) -> bool {
        match space {
            DebugSpace::Cpu => match address {
                0x0000..=0x1FFF => {
                    self.ram[usize::from(address) & 0x07FF] = value;
                    true
                }
                0x6000..=0x7FFF => {
                    let accepted = self.cart.cpu_write_accepted(address, value);
                    if self.cart.chr_mapping_write(address) {
                        self.refresh_chr();
                    }
                    self.sync_chr_ram_writable();
                    accepted
                }
                _ => false,
            },
            DebugSpace::Ppu => {
                self.sync_chr_ram_writable();
                let raw_address = address;
                let address = raw_address & 0x3FFF;
                if address < 0x2000 {
                    let chr_rom_canonical = raw_address < 0x2000 && !self.cart.chr_is_ram();
                    let protected_ram = self.cart.chr_is_ram() && !self.ppu.chr_ram_writable;
                    if chr_rom_canonical || protected_ram {
                        return false;
                    }
                }
                self.ppu.debug_poke(address, value);
                true
            }
            DebugSpace::Oam => {
                self.ppu.oam[usize::from(address & 0xFF)] = value;
                true
            }
        }
    }

    /// Decodes the instruction at a CPU address without executing it.
    #[must_use]
    #[cfg(feature = "debug")]
    pub fn debug_disassemble(&self, address: u16) -> crate::cpu::DecodedInstruction {
        let opcode = self.debug_peek(DebugSpace::Cpu, address);
        let lo = self.debug_peek(DebugSpace::Cpu, address.wrapping_add(1));
        let hi = self.debug_peek(DebugSpace::Cpu, address.wrapping_add(2));
        crate::cpu::disassemble(address, opcode, lo, hi)
    }

    fn peek(&self, address: u16) -> u8 {
        match address {
            0x0000..=0x1FFF => self.ram[usize::from(address) & 0x07FF],
            0x2000..=0x3FFF => 0,
            0x4020..=0xFFFF => self.cart.cpu_read(address),
            _ => 0,
        }
    }

    /// Samples the Zapper light sensor as the PPU beam sweeps its 8x8 area.
    fn sample_zapper(&mut self) {
        if self.ppu.frames != self.zapper_frame {
            self.zapper_frame = self.ppu.frames;
            for zapper in &mut self.zapper {
                zapper.light = false;
            }
        }
        let scanline = self.ppu.scanline;
        let dot = self.ppu.dot;
        for port in 0..2 {
            let zapper = self.zapper[port];
            if self.devices[port] != PortDevice::Zapper || zapper.light {
                continue;
            }
            if scanline >= u16::from(zapper.y)
                && scanline < u16::from(zapper.y) + 8
                && dot >= u16::from(zapper.x)
                && dot < u16::from(zapper.x) + 8
            {
                let index = (usize::from(scanline) * 256 + usize::from(dot)) * 4;
                if let Some(pixel) = self.ppu.video().get(index..index + 3) {
                    let luma =
                        (u32::from(pixel[0]) + u32::from(pixel[1]) + u32::from(pixel[2])) / 3;
                    if luma > 0x60 {
                        self.zapper[port].light = true;
                    }
                }
            }
        }
    }

    fn read_controller_input(&mut self, port: usize) -> u8 {
        let value = self.read_controller(port);
        if !self.is_vs_system() {
            return value;
        }
        let bit = value & 0x01;
        if port == 0 {
            let mut high = u8::from(!self.vs_input.primary) << 7;
            high |= (self.vs_input.coins & 0x03) << 5;
            high |= (self.vs_input.dips & 0x03) << 3;
            high |= u8::from(self.vs_input.service) << 2;
            high | bit
        } else {
            (self.vs_input.dips & 0xFC) | bit
        }
    }

    fn read_controller(&mut self, port: usize) -> u8 {
        // The Four Score replaces both ports with one 24-read chain.
        if self.devices.contains(&PortDevice::FourScore) {
            let index = usize::from(self.peripherals.four_score_index[port]);
            let bit = if index < 8 {
                (self.peripherals.four_score_pads[port] >> index) & 1
            } else if index < 16 {
                (self.peripherals.four_score_pads[port + 2] >> (index - 8)) & 1
            } else {
                let signature = &mut self.peripherals.four_score_signature[port];
                let bit = *signature & 1;
                *signature = (*signature >> 1) | 0x80;
                bit
            };
            if index < 24 {
                self.peripherals.four_score_index[port] = (index + 1) as u8;
            }
            return (self.open_bus & 0xE0) | 0x40 | bit;
        }

        match self.devices[port] {
            PortDevice::Zapper => {
                // Zapper: bit 4 = trigger (0 pulled), bit 3 = light (0 detected).
                // The other pins float high; the shift register is unused.
                let mut value = (self.open_bus & 0xE0) | 0x40;
                if !self.zapper[port].trigger {
                    value |= 0x10;
                }
                if !self.zapper[port].light {
                    value |= 0x08;
                }
                value
            }
            PortDevice::Paddle => {
                // Knob data is the inverted MSB on bit 4, fire on bit 3. After
                // the register empties the serial-in bit (the LSB) repeats.
                let paddle = &mut self.peripherals.paddle[port];
                let data = (paddle.shift >> 7) ^ 1;
                let serial = paddle.shift & 1;
                paddle.shift = (paddle.shift << 1) | serial;
                (self.open_bus & 0xE0) | 0x40 | (data << 4) | (u8::from(paddle.fire) << 3)
            }
            PortDevice::Mouse => {
                // A read while the latch is high clocks the sensitivity
                // setting; otherwise each read shifts one report bit out.
                let mouse = &mut self.peripherals.mouse[port];
                let bit = if self.strobe {
                    mouse.cycle_sensitivity();
                    true
                } else {
                    mouse.read()
                };
                (self.open_bus & 0xE0) | 0x40 | u8::from(bit)
            }
            PortDevice::PowerPad | PortDevice::FamilyTrainer => {
                let pad = &mut self.peripherals.power_pad[port];
                if self.strobe {
                    pad.reload();
                }
                let value = ((pad.high & 1) << 4) | ((pad.low & 1) << 3);
                pad.low = (pad.low >> 1) | 0x80;
                pad.high = (pad.high >> 1) | 0x80;
                (self.open_bus & 0xE0) | 0x40 | value
            }
            PortDevice::FamilyKeyboard => {
                (self.open_bus & 0xE0) | 0x40 | self.peripherals.keyboard.read()
            }
            PortDevice::SuborKeyboard => {
                (self.open_bus & 0xE0) | 0x40 | self.peripherals.subor.read()
            }
            PortDevice::FourScore => unreachable!("handled above"),
            PortDevice::Microphone => {
                let bit = self.shift[port] & 1;
                let mut value = (self.open_bus & 0xE0) | 0x40 | bit;
                if self.peripherals.microphone {
                    value |= 0x04;
                }
                if !self.strobe {
                    self.shift[port] = (self.shift[port] >> 1) | 0x80;
                }
                value
            }
            PortDevice::Tape => (self.open_bus & 0xE0) | 0x40 | self.peripherals.tape.read(),
            PortDevice::MiraclePiano => {
                (self.open_bus & 0xE0) | 0x40 | self.peripherals.piano.read()
            }
            PortDevice::Gamepad => {
                let bit = self.shift[port] & 1;
                let value = (self.open_bus & 0xE0) | 0x40 | bit;
                if !self.strobe {
                    self.shift[port] = (self.shift[port] >> 1) | 0x80;
                }
                value
            }
        }
    }

    fn clock(&mut self) {
        self.end_dots = 0;
        if self.ownership {
            self.ownership_advance_cycle();
        } else if self.phase_locked {
            self.advance_scheduled_cycle();
        } else {
            let dots = self.next_cpu_dots();
            self.advance_ppu_cycle(dots);
        }
        self.sample_zapper();
        if self.cart.needs_cpu_clock() {
            self.cart.clock_cpu();
        }
        self.apu_cycle();
    }

    /// Advances the APU by one CPU cycle and records a debug trace entry when
    /// tracing is enabled.
    #[inline]
    fn apu_cycle(&mut self) {
        self.apu.phase_override = Some(self.phase);
        self.apu.tick();
        self.mix_sample();
        #[cfg(feature = "apu-trace")]
        if let Some(trace) = &mut self.apu_trace {
            let external = self.cart.audio_mix();
            let mut record = [0.0; 8];
            record[..5].copy_from_slice(&self.apu.channel_outputs());
            record[5] = self.apu.output;
            record[6] = external;
            record[7] = self.apu.output + external;
            let expansion = self.cart.debug_audio().unwrap_or([0.0; 8]);
            trace.push((self.apu.cycles(), record, expansion));
        }
        self.phase = !self.phase;
    }

    /// The current post-gain mix for the selected audio sources.
    #[must_use]
    fn current_mix(&self) -> f32 {
        let internal = if matches!(self.audio_source, AudioSource::Both | AudioSource::Internal) {
            self.apu.output
        } else {
            0.0
        };
        let expansion = if self.cart.has_expansion_audio()
            && matches!(
                self.audio_source,
                AudioSource::Both | AudioSource::Expansion
            ) {
            self.cart.audio_mix() * self.channel_gains[5]
        } else {
            0.0
        };
        internal + expansion
    }

    #[inline]
    fn mix_sample(&mut self) {
        let output = self.current_mix();
        if self.drop_leading_audio_sample {
            self.drop_leading_audio_sample = false;
            return;
        }
        self.resampler.add_sample(output);
    }

    /// Starts or steps the DMA engine for one CPU cycle.
    ///
    /// `address`/`write` describe the CPU access that would have happened this
    /// cycle; the DMA uses it for the halt/alignment dummy reads and to detect
    /// a `$4015` disable that aborts an in-flight DMC fetch.
    fn begin_dma_cycle(&mut self, address: Option<u16>, write: Option<u8>) {
        self.dma_event = false;
        if let Some(mut dma) = self.dma.take() {
            // A `$4015` write with the DMC enable bit clear aborts a DMC fetch.
            let disables_dmc = dma.kind == DmaKind::Dmc
                && address.is_some_and(|value| value & 0x1F == 0x15)
                && write.is_some_and(|value| value & 0x10 == 0);
            if disables_dmc {
                // The halt cycle already ran; the disable lands on the next
                // cycle, so the transfer costs one cycle and then aborts.
                self.clock();
                return;
            }
            self.step_dma(&mut dma);
            if dma.remaining > 0 {
                self.dma = Some(dma);
            }
            return;
        }

        // Advance the APU for this CPU cycle before sampling the DMC request,
        // matching the reference where the APU runs before the CPU bus access.
        if self.cart.needs_cpu_clock() {
            self.cart.set_cpu_access(address);
            self.cart.clock_cpu();
        }
        self.apu_cycle();

        if self.dmc_carry != 0 {
            // The OAM transfer ended while a DMC fetch was in flight, so the
            // halt (and possibly the dummy) already ran against OAM cycles.
            // The fetch continues on this CPU cycle, which the top of this
            // function already advanced; only additional cycles cost ticks.
            let mut phase = !self.phase;
            let mut dummy = self.dmc_carry == 2;
            let mut extra = 0u32;
            loop {
                if phase {
                    // Put cycle: alignment/dummy read of the CPU address.
                    dummy = true;
                    if let Some(addr) = address {
                        let value = self.dma_read(addr);
                        if addr != 0x4015 {
                            self.open_bus = value;
                        }
                    }
                } else if dummy {
                    // Get cycle: the real sample read.
                    let addr = self.apu.dmc.address;
                    let byte = self.dma_read(addr);
                    if addr != 0x4015 {
                        self.open_bus = byte;
                    }
                    self.apu.dmc_sample(byte);
                    self.clock();
                    extra += 1;
                    break;
                } else {
                    // Get cycle before the dummy: consume it as the dummy.
                    dummy = true;
                    if let Some(addr) = address {
                        let value = self.dma_read(addr);
                        if addr != 0x4015 {
                            self.open_bus = value;
                        }
                    }
                }
                self.clock();
                extra += 1;
                phase = !phase;
            }
            self.dmc_carry = 0;
            self.stall_cycles += extra;
            self.dma_event = true;
            return;
        }

        if self.apu.take_dmc_disable_event() && self.apu.dmc_request_pending() {
            // A stop landed in the abort window. A fetch that has not reached
            // its halt cycle yet is dropped without any cycle cost on a write;
            // on a read cycle it still halts once, then gives up.
            self.apu.take_dmc_request();
            if write.is_none() {
                if let Some(addr) = address {
                    let value = self.dma_read(addr);
                    if addr != 0x4015 {
                        self.open_bus = value;
                    }
                }
                // The halt cycle is the whole transfer: one stolen cycle,
                // after which the fetch is abandoned.
                self.clock();
                self.stall_cycles += 1;
                self.dma_event = true;
                return;
            }
        }

        if write.is_none() && self.apu.dmc_needs_sample() {
            let short_fetch = self.apu.take_dmc_held();
            let stall_start = self.cycle_count;
            // The cycles an inline DMC fetch steals are real CPU cycles too.
            // They are recorded on the diagnostic trace and added to
            // `cycle_count` so that later cycles keep their true positions
            // (and mappers reading `set_cpu_cycle` see the elapsed cycles).
            // Halt cycle: the CPU read is stolen and the current address is
            // used for the dummy read, exactly as the reference DMA routine.
            let skip = address.is_some_and(|a| matches!(a & 0x1F, 0x16 | 0x17));
            if let Some(addr) = address {
                // The halt read always occurs; only the alignment read skips
                // the controller ports (the "double read" quirk).
                let value = self.dma_read(addr);
                if addr != 0x4015 {
                    self.open_bus = value;
                }
                if let Some(trace) = &mut self.cpu_cycle_trace {
                    trace.emit_pending_read(value);
                }
            } else if let Some(trace) = &mut self.cpu_cycle_trace {
                trace.emit_pending_read(0);
            }
            // The halt cycle is a real CPU cycle: under the cumulative
            // schedule advance it through the phase counter so it keeps the
            // same (cycles, dots) relation as the cycles around it. ares does
            // the same by stepping the scheduler for the halt read
            // (ares/fc/cpu/timing.cpp:70-72); the default split keeps its
            // per-access dot accounting.
            if self.ownership {
                self.ownership_advance_cycle();
            } else if self.phase_locked {
                self.advance_scheduled_cycle();
            } else {
                let halt_dots = self.next_cpu_dots();
                self.advance_ppu_cycle(halt_dots);
            }
            let mut dummy = false;
            let mut extra = 0u32;
            loop {
                let cycle = stall_start.wrapping_add(1 + u64::from(extra));
                if self.phase {
                    // put cycle: DMC alignment / dummy read
                    dummy = true;
                    let mut value = 0u8;
                    if let Some(addr) = address {
                        if !skip {
                            value = self.dma_read(addr);
                            if addr != 0x4015 {
                                self.open_bus = value;
                            }
                        }
                    }
                    if !short_fetch {
                        if let Some(trace) = &mut self.cpu_cycle_trace {
                            trace.emit_dma_cycle(cycle, address.unwrap_or(0), value);
                        }
                    }
                } else if dummy {
                    // get cycle: real sample read
                    let addr = self.apu.dmc.address;
                    let byte = self.dma_read(addr);
                    if addr != 0x4015 {
                        self.open_bus = byte;
                    }
                    self.apu.dmc_sample(byte);
                    if !short_fetch {
                        if let Some(trace) = &mut self.cpu_cycle_trace {
                            trace.emit_dma_cycle(cycle, addr, byte);
                        }
                    }
                    self.clock();
                    extra += 1;
                    break;
                } else {
                    dummy = true;
                    let mut value = 0u8;
                    if let Some(addr) = address {
                        if !skip {
                            value = self.dma_read(addr);
                            if addr != 0x4015 {
                                self.open_bus = value;
                            }
                        }
                    }
                    if !short_fetch {
                        if let Some(trace) = &mut self.cpu_cycle_trace {
                            trace.emit_dma_cycle(cycle, address.unwrap_or(0), value);
                        }
                    }
                }
                self.clock();
                extra += 1;
            }
            if short_fetch {
                // The held request was already attempted one cycle earlier;
                // keep the shorter [halt][put][get] form.
                self.apu.dmc_catch_up();
            } else {
                self.clock();
                extra += 1;
            }
            self.cycle_count = stall_start.wrapping_add(u64::from(extra));
            if let Some(trace) = &mut self.cpu_cycle_trace {
                // The CPU's own bus access happens after the stolen cycles.
                trace.begin_cycle(self.cycle_count, address, write);
            }
            self.dma_event = true;
            self.stall_cycles += extra;
            return;
        }

        if self.ownership {
            // The ownership point is the ares tick: the PPU consumes dots up
            // to it in end_cycle, after the access, and a skipped dot costs no
            // master time. The read therefore observes the same point ares
            // does without a whole-cycle origin shift.
            self.end_dots = 0;
            self.phase_cycle_pending = true;
        } else if self.phase_locked {
            // ares performs the bus access on the cycle-start dot and lets the
            // PPU consume the whole cycle afterwards. Deliver the scheduled
            // dots in end_cycle so the access sees that boundary.
            self.end_dots = 0;
            self.phase_cycle_pending = true;
        } else {
            // Normal CPU cycle: two PPU dots before the bus access, the
            // remainder after it (one NTSC, one or two PAL/Dendy).
            let dots = self.next_cpu_dots();
            let before = dots.min(2);
            self.advance_ppu_cycle(before);
            self.end_dots = (dots - before) as u8;
        }
    }

    /// Advances the PPU by `dots` and clocks scanline-based mappers.
    ///
    /// MMC3-family counters clock on the PPU A12 rise that opens the sprite
    /// pattern fetch window, not at the scanline boundary. Clocking at dot 260
    /// puts the IRQ handler's scroll write on the following line, matching the
    /// hardware split position; clocking at dot 0 put the split one line early.
    #[inline]
    fn advance_ppu_cycle(&mut self, dots: u32) {
        // Only the diagnostic event log reads this; the emulation does not.
        self.ppu.cpu_cycle = self.cycle_count;
        if self.phase_locked {
            self.phase_dots += u64::from(dots);
        }
        let line = self.ppu.scanline;
        let dot = self.ppu.dot;
        self.ppu.step_dots(dots);
        let line_after = self.ppu.scanline;
        let dot_after = self.ppu.dot;
        let rendered = (line_after <= 239 || line_after == 261) && self.ppu.mask & 0x18 != 0;
        if rendered && line == line_after && dot < 260 && dot_after >= 260 {
            self.cart.clock_scanline();
        }
        // MMC3-family counters clock on filtered PPU A12 edges, including
        // manual $2006/$2007 address changes while rendering is disabled.
        if self.has_mmc3_a12 {
            let irq_before = self.cart.irq_line();
            self.cart.sync_a12();
            // Diagnostic MMC3 IRQ probe; off unless UNKO_MMC3_IRQ_LOG is set.
            if !irq_before && self.cart.irq_line() {
                mmc3_irq_log(
                    "IRQ",
                    self.ppu.frames,
                    self.ppu.scanline,
                    self.ppu.dot,
                    self.cart.mmc3_irq_state(),
                );
            }
        }
    }

    /// Runs one cycle of an active transfer.
    fn step_dma(&mut self, dma: &mut Dma) {
        let index = if dma.kind == DmaKind::Dmc {
            let index = dma.total - dma.remaining;
            dma.remaining -= 1;
            index
        } else {
            0
        };
        let phase_now = self.phase;
        self.clock();
        match dma.kind {
            DmaKind::Dmc => {
                if index + 2 < dma.total {
                    // Halt and alignment cycles dummy-read the CPU address.
                    // The NES controller port only sees one of the two reads
                    // (the "double read" quirk), so the alignment cycle clocks
                    // without shifting it again.
                    if let Some(address) = dma.cpu_address {
                        if index == 0 || !matches!(address & 0x1F, 0x16 | 0x17) {
                            let value = self.dma_read(address);
                            if address != 0x4015 {
                                self.open_bus = value;
                            }
                        }
                    }
                } else if index + 2 == dma.total {
                    let address = self.apu.dmc.address;
                    let byte = self.dma_read(address);
                    if address != 0x4015 {
                        self.open_bus = byte;
                    }
                    self.apu.dmc_sample(byte);
                }
            }
            DmaKind::Oam => {
                // A DMC fetch may run at the same time. Its halt and dummy
                // cycles are no-operation cycles, so the OAM transfer keeps
                // going through them; only the DMC get displaces an OAM read.
                let phase = phase_now;
                let mut dmc = dma.dmc_state;
                // A new request performs its halt cycle during this OAM cycle;
                // the dummy cycle is the next one. Both are no-ops for the
                // sprite transfer, and only the get displaces an OAM read.
                let halt_now = dmc == 0 && self.apu.dmc_needs_sample();

                let mut ended = false;
                if !dma.oam_halt_done {
                    dma.oam_halt_done = true;
                } else if phase {
                    if dma.oam_write_ready {
                        let address = dma.oam_start.wrapping_add(dma.oam_counter);
                        let mut value = dma.oam_buffer;
                        if address & 3 == 2 {
                            value &= 0xE3;
                        }
                        self.ppu.oam[usize::from(address)] = value;
                        dma.oam_write_ready = false;
                        dma.oam_counter = dma.oam_counter.wrapping_add(1);
                        if dma.oam_counter == 0 {
                            dma.remaining = 0;
                            ended = true;
                            self.ppu
                                .oam_dma_event("done", (dma.page >> 8) as u8, dma.oam_start);
                            #[cfg(feature = "debug")]
                            self.maybe_dump_ppu_state_after_oam_dma();
                        }
                    } else if let Some(address) = dma.cpu_address {
                        let value = self.dma_read(address);
                        self.open_bus = value;
                    }
                } else if dmc == 2 {
                    // The DMC read takes priority; the OAM transfer stays
                    // paused and picks up again after an alignment cycle.
                    let address = self.apu.dmc.address;
                    let byte = self.dma_read(address);
                    if address != 0x4015 {
                        self.open_bus = byte;
                    }
                    self.apu.dmc_sample(byte);
                    dmc = 0;
                } else {
                    let address = dma.page + u16::from(dma.oam_counter);
                    let byte = if self.cpu_pc >> 8 == 0x40 {
                        // With the 6502 address bus in $4000-$40FF the APU
                        // registers and their $20-byte mirrors are active for
                        // every OAM DMA read.
                        self.dma_read(0x4000 | (address & 0x001F))
                    } else if (0x4000..=0x401F).contains(&address) {
                        self.open_bus
                    } else {
                        self.dma_read(address)
                    };
                    self.open_bus = byte;
                    dma.oam_buffer = byte;
                    dma.oam_write_ready = true;
                }

                if halt_now {
                    // The halt cycle has now run; the dummy is next.
                    dmc = 1;
                } else if dmc == 1 {
                    // The dummy cycle has now run; the read is next.
                    dmc = 2;
                }
                dma.dmc_state = dmc;
                if ended && dmc != 0 {
                    // The OAM transfer finished first; the fetch continues
                    // from the CPU side with its halt/dummy work already done.
                    self.dmc_carry = dmc;
                    dma.dmc_state = 0;
                }
            }
        }
    }

    /// A DMA bus read: same side effects as a CPU read, but without advancing
    /// this CPU cycle (the DMA engine advances its own).
    fn dma_read(&mut self, address: u16) -> u8 {
        match address {
            0x0000..=0x1FFF => self.ram[usize::from(address) & 0x07FF],
            0x2000..=0x3FFF => self.ppu.read_register(address),
            0x4015 => self.apu.read_status(),
            0x4016 => self.read_controller_input(0),
            0x4017 => self.read_controller_input(1),
            0x4018..=0x401F => self.open_bus,
            0x4020..=0x5FFF => {
                // Reading the Vs. coin-counter port latches open bus bit 0.
                if self.cart.mapper() == 99 {
                    self.vs_coin_latch = self.open_bus & 0x01 != 0;
                }
                if address == 0x5204 {
                    let value = self.cart.cpu_read(address);
                    self.cart.acknowledge_irq();
                    value
                } else {
                    self.open_bus
                }
            }
            0x6000..=0x7FFF => {
                // Mirror the CPU read path: consult the mapper's work-RAM
                // capability as well, so boards that keep the window in a
                // private field still drive DMA reads. A board with no PRG RAM
                // either passes the open bus through or drives its own fixed
                // byte (the MMC1 family drives `0x00`).
                let drives_window = !self.cart.prg_ram().is_empty()
                    || self.cart.prg_rom_at_6000()
                    || self.cart.drives_6000()
                    || self.cart.work_ram() != WorkRam::None;
                if drives_window {
                    if self
                        .cart
                        .ram_read_window()
                        .is_some_and(|(lo, hi)| (lo..=hi).contains(&address))
                    {
                        let ram = self.ram;
                        self.cart.latch_cpu_ram(address, &ram);
                    }
                    self.cart.cpu_read(address)
                } else {
                    self.cart.prg_ram_absent_value().unwrap_or(self.open_bus)
                }
            }
            0x8000..=0xFFFF => {
                let rom = self.genie_read(address, self.cart.cpu_read(address));
                // The DMC sample fetch drives the sample address onto the bus.
                // When its low five bits select an APU register, the fetched
                // byte still triggers that register: `$4015` acknowledges the
                // frame IRQ and `$4016`/`$4017` clock the pads. Halt/alignment
                // dummy reads use the CPU address instead and must not alias.
                if address == self.apu.dmc.address {
                    match address & 0x1F {
                        // Reading $4015 does not drive the bus, but it still
                        // acknowledges the frame IRQ.
                        0x15 => {
                            self.apu.read_status();
                            rom
                        }
                        0x16 => {
                            (rom & 0xA0) | (self.open_bus & 0x40) | (self.read_controller(0) & 0x1F)
                        }
                        0x17 => {
                            (rom & 0xA0) | (self.open_bus & 0x40) | (self.read_controller(1) & 0x1F)
                        }
                        _ => rom,
                    }
                } else {
                    rom
                }
            }
            _ => self.open_bus,
        }
    }
}

impl CpuBus for System {
    fn read(&mut self, address: u16) -> u8 {
        if self.cart.needs_cpu_address() {
            self.cart.set_cpu_address(address);
        }
        self.cart.set_open_bus(self.open_bus);
        // $2004 reflects the OAM data bus at the end of the CPU read cycle.
        // Advance the final PPU dot before sampling it and suppress the usual
        // post-access step so the cycle length is unchanged.
        if (0x2000..=0x3FFF).contains(&address) && address & 7 == 4 {
            if self.phase_locked {
                if self.phase_cycle_pending {
                    self.phase_cycle_pending = false;
                    if self.ownership {
                        self.ownership_advance_cycle();
                    } else {
                        self.advance_scheduled_cycle();
                    }
                }
            } else {
                self.ppu.step_dots(1);
                self.end_dots = 0;
            }
        }
        // Internal RAM is the most common CPU target; keep it out of the
        // general bus match.
        if address < 0x2000 {
            let value = self.ram[usize::from(address) & 0x07FF];
            self.open_bus = value;
            self.internal_bus = value;
            if let Some(trace) = &mut self.bus_trace {
                trace.record_read(address, value, self.cpu_pc);
            }
            if let Some(trace) = &mut self.cpu_cycle_trace {
                trace.note_read(address, value);
            }
            return value;
        }
        let mut drives_bus = true;
        let value = match address {
            0x0000..=0x1FFF => self.ram[usize::from(address) & 0x07FF],
            0x2000..=0x3FFF => {
                if address & 7 == 7 {
                    self.refresh_chr();
                }
                self.ppu.read_register(address)
            }
            0x4000..=0x4013 => self.open_bus,
            0x4015 => {
                // $4015 is internal to the 2A03 and does not drive the CPU
                // data bus; open bus keeps its previous value.
                drives_bus = false;
                let status = self.apu.read_status();
                (status & 0xDF) | (self.internal_bus & 0x20)
            }
            0x4016 => self.read_controller_input(0),
            0x4017 => self.read_controller_input(1),
            0x4018..=0x401F => self.open_bus,
            0x4020..=0x5FFF => {
                if self.is_vs_system() {
                    // Reading the coin-counter port latches open bus bit 0.
                    self.vs_coin_latch = self.open_bus & 0x01 != 0;
                    drives_bus = false;
                    self.open_bus
                } else if address == 0x5204 {
                    let value = self.cart.cpu_read(address);
                    self.cart.acknowledge_irq();
                    value
                } else if self
                    .cart
                    .low_window()
                    .is_some_and(|(lo, hi)| (lo..=hi).contains(&address))
                {
                    // A mapper board register/RAM window (FDS, Waixing FS303).
                    self.cart.cpu_read_io(address)
                } else {
                    drives_bus = false;
                    self.open_bus
                }
            }
            0x6000..=0x7FFF => {
                // Consult the mapper's work-RAM capability as well: boards
                // that keep the window in a private field (and so expose no
                // `prg_ram()`) still drive the bus. A board with no PRG RAM
                // either passes the open bus through or drives its own fixed
                // byte (the MMC1 family drives `0x00`).
                let drives_window = !self.cart.prg_ram().is_empty()
                    || self.cart.prg_rom_at_6000()
                    || self.cart.drives_6000()
                    || self.cart.work_ram() != WorkRam::None;
                if drives_window {
                    self.cart.cpu_read(address)
                } else {
                    self.cart.prg_ram_absent_value().unwrap_or(self.open_bus)
                }
            }
            0x8000..=0xFFFF => {
                let rom = self.cart.cpu_read_io(address);
                self.genie_read(address, rom)
            }
            _ => self.open_bus,
        };
        if drives_bus {
            self.open_bus = value;
            self.internal_bus = value;
        }
        if let Some(trace) = &mut self.bus_trace {
            trace.record_read(address, value, self.cpu_pc);
        }
        if let Some(trace) = &mut self.cpu_cycle_trace {
            trace.note_read(address, value);
        }
        value
    }

    fn write(&mut self, address: u16, value: u8) {
        if self.cart.needs_cpu_address() {
            self.cart.set_cpu_address(address);
        }
        if address < 0x2000 {
            self.ram[usize::from(address) & 0x07FF] = value;
            self.open_bus = value;
            self.internal_bus = value;
            if let Some(trace) = &mut self.bus_trace {
                trace.record_write(address, value, self.cpu_pc);
            }
            return;
        }
        match address {
            0x0000..=0x1FFF => {
                self.ram[usize::from(address) & 0x07FF] = value;
            }
            0x2000..=0x3FFF => {
                self.sync_chr_ram_writable();
                // OneBus boards expose bank registers in the `$2008-$3FFF`
                // mirror range; the cartridge claims those addresses.
                if address >= 0x2008 && self.cart.native_ppu_write(address, value) {
                    self.refresh_chr();
                } else {
                    self.ppu.write_register(address, value);
                    if address == 0x2000 {
                        self.cart.set_ppu_ctrl(value);
                    }
                    if address & 7 == 6 {
                        self.refresh_chr();
                    }
                }
            }
            0x4000..=0x4013 | 0x4015 | 0x4017 => {
                #[cfg(feature = "apu-trace")]
                if let Some(trace) = &mut self.expansion_trace {
                    trace.push((self.cycle_count, address, value));
                }
                // `self.phase` has already toggled to the next cycle, so the
                // write cycle is a get when it is set.
                self.apu.write_get = Some(self.phase);
                self.apu.write(address, value);
            }
            0x4014 if self.rmw_dummy => {
                // The dummy write of an RMW instruction does not start a
                // second transfer; the real write supplies the page.
            }
            0x4014 => {
                // One halt cycle plus 256 get/put pairs = 513 cycles, during
                // which the CPU is stalled.
                let oam_start = self.ppu.oam_addr;
                self.ppu.oam_dma_event("start", value, oam_start);
                self.dma = Some(Dma {
                    kind: DmaKind::Oam,
                    total: 0,
                    remaining: 1,
                    cpu_address: None,
                    page: u16::from(value) << 8,
                    oam_start,
                    oam_counter: 0,
                    oam_buffer: 0,
                    oam_write_ready: false,
                    oam_halt_done: false,
                    dmc_state: 0,
                });
            }
            0x4016 => {
                // A normal write always strobes. An RMW dummy write only
                // reaches the controller when it lands on a put cycle.
                if !self.rmw_dummy || self.phase {
                    if self.devices.contains(&PortDevice::Tape) {
                        self.peripherals.tape.write(value);
                    }
                    if self.devices.contains(&PortDevice::MiraclePiano) {
                        self.peripherals.piano.write(value, self.cycle_count);
                    }
                    let strobe_before = self.strobe;
                    self.strobe = value & 1 != 0;
                    // The 3D System listens to OUT1: bit 1 = 0 selects the
                    // left eye, 1 the right eye. OUT0 is the pad strobe.
                    self.stereo_latch = value & 0x02 != 0;
                    self.cart.write_4016(value);
                    self.peripherals.keyboard.write(value);
                    self.peripherals.subor.write(value);
                    if self.strobe {
                        self.shift = [self.controllers[0], self.controllers[1]];
                        for port in 0..2 {
                            if self.devices[port] == PortDevice::Paddle {
                                self.peripherals.paddle[port].shift =
                                    self.peripherals.paddle[port].position;
                            }
                            // The mouse reloads its 32-bit report on the rising
                            // latch edge and consumes the accumulated motion.
                            if !strobe_before && self.devices[port] == PortDevice::Mouse {
                                self.peripherals.mouse[port].latch();
                            }
                            if matches!(
                                self.devices[port],
                                PortDevice::PowerPad | PortDevice::FamilyTrainer
                            ) {
                                self.peripherals.power_pad[port].reload();
                            }
                        }
                        self.peripherals.four_score_index = [0; 2];
                        self.peripherals.four_score_signature = [0x08, 0x04];
                        self.peripherals.four_score_pads = self.controllers;
                    }
                }
            }
            0x4020..=0x5FFF if self.is_vs_system() => {
                self.vs_coin_latch = value & 0x01 != 0;
            }
            0x4020..=0xFFFF => {
                #[cfg(feature = "apu-trace")]
                if let Some(trace) = &mut self.expansion_trace {
                    trace.push((self.cycle_count, address, value));
                }
                // Diagnostic MMC3 IRQ probe; off unless UNKO_MMC3_IRQ_LOG is
                // set. $C000/$C001/$E000/$E001 are the counter latch, reload
                // and enable registers.
                let irq_log = (self.has_mmc3_a12
                    && matches!(address & 0xE001, 0xC000 | 0xC001 | 0xE000 | 0xE001))
                .then_some((self.ppu.frames, self.ppu.scanline, self.ppu.dot));
                self.cart.set_cpu_cycle(self.cycle_count);
                self.cart.cpu_write(address, value);
                if let Some((frame, scanline, dot)) = irq_log {
                    mmc3_irq_log(
                        &format!("W {address:04X} {value:02X}"),
                        frame,
                        scanline,
                        dot,
                        self.cart.mmc3_irq_state(),
                    );
                }
                // FDS $4025 (and the equivalent board windows) change the
                // nametable arrangement mid-frame; hardware applies it to the
                // next PPU access, so it cannot wait for the per-frame sync.
                self.sync_mirroring();
                self.ppu.set_nametable_map(self.cart.nametable_map());
                self.sync_mmc2_banks();
                if self.cart.chr_mapping_write(address) {
                    self.refresh_chr();
                }
            }
            _ => {}
        }
        self.open_bus = value;
        self.internal_bus = value;
        if let Some(trace) = &mut self.bus_trace {
            trace.record_write(address, value, self.cpu_pc);
        }
    }

    fn tick(&mut self) {}

    #[inline]
    fn begin_cycle(&mut self, address: Option<u16>, write: Option<u8>) {
        self.cycle_count = self.cycle_count.wrapping_add(1);
        if let Some(trace) = &mut self.cpu_cycle_trace {
            trace.begin_cycle(self.cycle_count, address, write);
        }
        self.begin_dma_cycle(address, write);
    }

    #[inline]
    fn end_cycle(&mut self) {
        if let Some(trace) = &mut self.cpu_cycle_trace {
            trace.end_cycle();
        }
        if self.phase_cycle_pending {
            self.phase_cycle_pending = false;
            if self.ownership {
                self.ownership_advance_cycle();
            } else {
                self.advance_scheduled_cycle();
            }
            return;
        }
        if self.end_dots == 0 {
            return;
        }
        let dots = u32::from(self.end_dots);
        self.end_dots = 0;
        self.advance_ppu_cycle(dots);
    }

    fn set_rmw_dummy(&mut self, dummy: bool) {
        self.rmw_dummy = dummy;
    }

    fn set_cpu_pc(&mut self, pc: u16) {
        self.cpu_pc = pc;
        if let Some(trace) = &mut self.cpu_cycle_trace {
            trace.begin_instruction(pc, self.cycle_count);
        }
        if let Some(trace) = &mut self.cycle_trace {
            // A diagnostic writer; a broken trace file must not stop emulation.
            let _ = writeln!(
                trace.writer,
                "{} {} {:04X}",
                trace.index, self.cycle_count, pc
            );
            trace.index += 1;
        }
    }

    fn dma_event(&self) -> bool {
        self.dma_event
    }

    fn dma_active(&self) -> bool {
        self.dma.is_some()
    }

    fn nmi_line(&self) -> bool {
        self.ppu.nmi_line
    }

    fn irq_line(&self) -> bool {
        self.apu.irq_line() || (self.cart.irq_possible() && self.cart.irq_line())
    }

    fn take_nmi(&mut self) -> bool {
        if self.ppu.nmi_pending {
            self.ppu.nmi_pending = false;
            true
        } else {
            false
        }
    }

    fn nmi_suppressed(&self) -> bool {
        self.ppu.nmi_suppressed
    }

    fn take_stall(&mut self) -> u32 {
        let stall = self.stall_cycles;
        self.stall_cycles = 0;
        stall
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::Path;

    #[derive(Clone, Default)]
    struct SharedBuf(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);

    impl Write for SharedBuf {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn cycle_trace_writes_one_line_per_instruction() {
        let sink = SharedBuf::default();
        let handle = sink.clone();
        let mut system = System::from_ines(&synthetic_nrom(0)).expect("load");
        system.start_cycle_trace(Box::new(sink));
        system.run_frame();
        system.run_frame();
        system.finish_cycle_trace().expect("flush");
        let text = String::from_utf8(handle.0.lock().unwrap().clone()).expect("utf8");
        let lines: Vec<&str> = text.lines().collect();
        assert!(!lines.is_empty());
        let mut previous_cycle = 0u64;
        for (expected, line) in lines.iter().enumerate() {
            let fields: Vec<&str> = line.split_whitespace().collect();
            assert_eq!(fields.len(), 3, "line {line:?}");
            let index: u64 = fields[0].parse().expect("index");
            assert_eq!(index, expected as u64);
            let cycle: u64 = fields[1].parse().expect("cycle");
            let pc = u16::from_str_radix(fields[2], 16).expect("pc");
            assert_eq!(fields[2].len(), 4);
            assert!(cycle >= previous_cycle);
            previous_cycle = cycle;
            let _ = pc;
        }
    }

    #[test]
    fn cpu_cycle_trace_writes_six_columns_per_cycle() {
        let sink = SharedBuf::default();
        let handle = sink.clone();
        let mut system = System::from_ines(&synthetic_nrom(0)).expect("load");
        system.start_cpu_cycle_trace(Box::new(sink));
        system.run_frame(); // power-on frame: no CPU cycles executed
        system.run_frame();
        system.finish_cpu_cycle_trace().expect("flush");
        let text = String::from_utf8(handle.0.lock().unwrap().clone()).expect("utf8");
        let lines: Vec<&str> = text.lines().collect();
        assert!(lines.len() >= 6, "too few cycle records: {lines:?}");
        for (index, line) in lines.iter().enumerate() {
            let fields: Vec<&str> = line.split_whitespace().collect();
            assert_eq!(fields.len(), 6, "line {line:?}");
            let cycle: u64 = fields[0].parse().expect("cycle");
            assert_eq!(
                cycle,
                index as u64 + 1,
                "cycles must run from 1 without gaps"
            );
            assert_eq!(fields[1].len(), 4);
            assert!(matches!(fields[2], "R" | "W"));
            assert_eq!(fields[3].len(), 2);
            assert_eq!(fields[4].len(), 2);
            assert_eq!(fields[5].len(), 4);
        }
        // The reset vector points at an infinite JMP $8000: every three-cycle
        // instruction fetches 4C at $8000, then the two operand bytes.
        let first: Vec<&str> = lines[0].split_whitespace().collect();
        assert_eq!(&first[1..], &["8000", "R", "4C", "4C", "8000"]);
        for line in &lines[..6] {
            let fields: Vec<&str> = line.split_whitespace().collect();
            assert_eq!(fields[4], "4C", "opcode column: {line:?}");
            assert_eq!(fields[5], "8000", "start PC column: {line:?}");
        }
    }
    #[test]
    fn frame_state_dump_writes_canonical_records() {
        let sink = SharedBuf::default();
        let handle = sink.clone();
        let mut system = System::from_ines(&synthetic_nrom(0)).expect("load");
        system.start_frame_state_dump(Box::new(sink));
        system.run_frame();
        system.run_frame();
        system.finish_frame_state_dump().expect("flush");
        let bytes = handle.0.lock().unwrap().clone();
        assert_eq!(bytes.len(), 2 * FRAME_STATE_RECORD_LEN);
        for frame in 0..2u32 {
            let record =
                &bytes[frame as usize * FRAME_STATE_RECORD_LEN..][..FRAME_STATE_RECORD_LEN];
            assert_eq!(&record[0..4], b"FST1");
            assert_eq!(u32::from_le_bytes(record[4..8].try_into().unwrap()), frame);
            // Offset 2095 is the CPU stack pointer, not reserved.
            assert_ne!(record[2095], 0);
            // The reserved tail after the stack pointer is always zero.
            assert!(record[2096..].iter().all(|byte| *byte == 0));
        }
        // The last record carries the current work RAM and stack pointer.
        let last = &bytes[FRAME_STATE_RECORD_LEN..];
        assert_eq!(&last[8..8 + 0x800], &system.ram[..]);
        assert_eq!(last[2095], system.cpu.registers.sp);
    }

    #[test]
    fn frame_state_ctrl_uses_loopy_t_nametable() {
        // Canonical ctrl keeps bits 7-2 of $2000 and takes bits 1-0 from the
        // loopy-t nametable, the only low-bit quantity ares records.
        let sink = SharedBuf::default();
        let handle = sink.clone();
        let mut system = System::from_ines(&synthetic_nrom(0)).expect("load");
        system.start_frame_state_dump(Box::new(sink));
        system.ppu.ctrl = 0xF0;
        system.ppu.t = 0x0C00; // nametable bits 10-11 set, no fine Y
        system.record_frame_state();
        let bytes = handle.0.lock().unwrap().clone();
        assert_eq!(bytes.len(), FRAME_STATE_RECORD_LEN);
        assert_eq!(bytes[2088], 0xF3);
    }

    #[test]
    fn traced_constructor_logs_the_reset_sequence() {
        let sink = SharedBuf::default();
        let handle = sink.clone();
        let mut system =
            System::from_ines_traced(&synthetic_nrom(0), Box::new(sink)).expect("load");
        system.finish_bus_trace().expect("flush");
        let text = String::from_utf8(handle.0.lock().unwrap().clone()).expect("utf-8");
        let lines: Vec<&str> = text.lines().collect();
        assert!(lines.len() >= 7, "too few reset reads: {lines:?}");
        assert!(
            lines[0].starts_with("R 0000"),
            "first record was not the reset read: {:?}",
            lines[0]
        );
        assert_eq!(
            lines
                .iter()
                .filter(|line| line.starts_with("R FFFC"))
                .count(),
            1,
            "the reset vector read must appear exactly once: {lines:?}"
        );
        assert!(
            lines.iter().any(|line| line.starts_with("R FFFD")),
            "the reset vector high byte read is missing: {lines:?}"
        );
    }

    #[test]
    fn boots_an_nrom_and_renders_a_frame() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../test-roms");
        let path = root.join("nestest.nes");
        if !path.exists() {
            eprintln!("skipping: test-roms/nestest.nes missing");
            return;
        }
        let rom = fs::read(path).expect("rom");
        let mut system = System::from_ines(&rom).expect("load");
        assert_eq!(system.cart.mapper(), 0);
        // The reset sequence already finished the power-on frame; the first
        // call reports it without running.
        system.run_frame();
        let start = system.ppu.frames;
        let steps = system.run_frame();
        assert!(steps > 0, "CPU stalled");
        assert!(system.ppu.frames > start, "no frame completed");
        assert_eq!(system.video().len(), 256 * 240 * 4);
        assert!(!system.audio().is_empty(), "no audio produced");
    }

    #[test]
    fn mmc5_split_screen_renders_exram_region() {
        let prg_len = 128 * 1024;
        let chr_len = 64 * 1024;
        let mut rom = vec![0u8; 16 + prg_len + chr_len];
        rom[0..4].copy_from_slice(b"NES\x1a");
        rom[4] = 8;
        rom[5] = 8;
        rom[6] = 0x50; // Mapper 5.
                       // PRG: NOPs with a JMP $8000 loop at the reset vector.
        for byte in &mut rom[16..16 + prg_len] {
            *byte = 0xEA;
        }
        rom[16] = 0x4C;
        rom[17] = 0x00;
        rom[18] = 0x80;
        let vector = 16 + prg_len - 4;
        rom[vector] = 0x00;
        rom[vector + 1] = 0x80;
        // CHR: blank except 4 KiB bank 2, which is solid so the split bank is
        // visible. Bank 2 covers $5202=2 for the split region.
        rom[16 + prg_len..].fill(0x00);
        let split_bank = 16 + prg_len + 0x2000;
        rom[split_bank..split_bank + 0x1000].fill(0xFF);
        let mut system = System::from_ines(&rom).expect("load");
        assert_eq!(system.cart.mapper(), 5);

        // Left split, threshold 16 tiles, ExRAM nametable rows of tile $10.
        CpuBus::write(&mut system, 0x5104, 0);
        CpuBus::write(&mut system, 0x5105, 0);
        for i in 0..32u16 {
            CpuBus::write(&mut system, 0x5C00 + i, 0x10);
        }
        CpuBus::write(&mut system, 0x5200, 0x80 | 0x10);
        CpuBus::write(&mut system, 0x5201, 0);
        CpuBus::write(&mut system, 0x5202, 2);

        // Rendering on, background only, no scrolling.
        system.ppu.ctrl = 0;
        system.ppu.mask = 0x0A;
        system.ppu.v = 0;
        system.ppu.fine_x = 0;
        system.ppu.scanline = 0;
        system.ppu.dot = 0;
        system.ppu.debug_write_vram(0x3F00, 0x0F);
        system.ppu.debug_write_vram(0x3F03, 0x30);
        for _ in 0..256 {
            system.ppu.step_dot();
        }
        // x=40 is inside the left split, x=200 is the normal nametable. The
        // split tile fetches CHR bank 2 (solid), so it selects palette entry 1
        // while the normal tile is the backdrop.
        let split = system.ppu.debug_pixel(40, 0);
        let normal = system.ppu.debug_pixel(200, 0);
        assert_eq!(split, system.ppu.debug_palette(3), "split region wrong");
        assert_eq!(normal, system.ppu.debug_palette(0), "normal region wrong");
    }

    #[test]
    fn mmc5_5204_reports_in_frame_and_clears_irq() {
        // A mapper-5 frame whose PPU state we drive directly so the `$5204`
        // status bits can be checked independently of the CPU.
        let prg_len = 128 * 1024;
        let mut rom = vec![0u8; 16 + prg_len];
        rom[0..4].copy_from_slice(b"NES\x1a");
        rom[4] = 8;
        rom[5] = 0; // CHR RAM.
        rom[6] = 0x50; // Mapper 5.
        for byte in &mut rom[16..] {
            *byte = 0xEA;
        }
        let mut system = System::from_ines(&rom).expect("load");
        assert_eq!(system.cart.mapper(), 5);

        // Rendering enabled on a visible scanline: bit 6 asserts.
        system.ppu.mask = 0x1E;
        system.ppu.scanline = 0;
        system.ppu.dot = 0;
        system.ppu.step_dot();
        assert_ne!(
            CpuBus::read(&mut system, 0x5204) & 0x40,
            0,
            "in-frame bit clear while rendering the visible frame"
        );

        // Vblank: bit 6 clears.
        system.ppu.scanline = 241;
        system.ppu.step_dot();
        assert_eq!(
            CpuBus::read(&mut system, 0x5204) & 0x40,
            0,
            "in-frame bit set during vblank"
        );

        // Pending IRQ lives in bit 7 and a read clears it.
        system.ppu.scanline = 0;
        system.ppu.step_dot();
        system.cart.cpu_write(0x5203, 0); // coincidence 0
        system.cart.cpu_write(0x5204, 0x80); // enable, counter = 0
        system.cart.clock_scanline();
        assert!(system.cart.irq_line(), "IRQ did not fire");
        assert_ne!(
            CpuBus::read(&mut system, 0x5204) & 0x80,
            0,
            "pending IRQ not in bit 7"
        );
        assert_eq!(
            CpuBus::read(&mut system, 0x5204) & 0x80,
            0,
            "reading $5204 did not clear the pending IRQ"
        );
    }

    #[test]
    fn vrc7_chr_ram_banks_are_shared_with_the_ppu() {
        let prg_len = 128 * 1024;
        let mut rom = vec![0u8; 16 + prg_len];
        rom[0..4].copy_from_slice(b"NES\x1a");
        rom[4] = 8;
        rom[5] = 0; // CHR RAM.
        rom[6] = 0x50;
        rom[7] = 0x58;
        rom[8] = 0x20; // NES 2.0, submapper 2, mapper high bits 0.
        for byte in &mut rom[16..] {
            *byte = 0xEA;
        }
        let mut system = System::from_ines(&rom).expect("load");
        assert_eq!(system.cart.mapper(), 85);
        assert!(system.cart.chr_is_ram());

        // Slot 0 bank 2, upload a tile, then switch to bank 0 and back.
        system.cart.cpu_write(0xA000, 2);
        system.ppu.debug_write_vram(0x0000, 0xAB);
        assert_eq!(system.cart.ppu_read(0x0000), 0xAB);
        system.cart.cpu_write(0xA000, 0);
        system.ppu.debug_write_vram(0x0000, 0xCD);
        assert_eq!(system.cart.ppu_read(0x0000), 0xCD);
        system.cart.cpu_write(0xA000, 2);
        assert_eq!(system.cart.ppu_read(0x0000), 0xAB);
    }

    #[test]
    fn fds_bios_mapping_ram_and_audio_window() {
        let mut bios = vec![0xEAu8; 0x2000];
        let code = [
            0xA9, 0x02, 0x8D, 0x23, 0x40, // LDA #2; STA $4023
            0xA9, 0x83, 0x8D, 0x89, 0x40, // LDA #$83; STA $4089
            0x4C, 0x08, 0xE0, // JMP $E008
        ];
        bios[..code.len()].copy_from_slice(&code);
        bios[0x1FFC] = 0x00;
        bios[0x1FFD] = 0xE0;
        let disk = vec![0u8; 65500];
        let mut system = System::from_fds(&disk, &bios).expect("fds");
        assert_eq!(system.cart.mapper(), 20);
        assert_eq!(system.cart.cpu_read(0xE000), 0xA9);

        CpuBus::write(&mut system, 0x6000, 0x5A);
        assert_eq!(system.cart.cpu_read(0x6000), 0x5A);

        // Wave RAM and master volume through the board window. $4023 bit 1
        // enables the sound registers, as the BIOS does with $83.
        CpuBus::write(&mut system, 0x4023, 0x83);
        CpuBus::write(&mut system, 0x4089, 0x83);
        for i in 0..64u16 {
            CpuBus::write(&mut system, 0x4040 + i, if i < 32 { 63 } else { 0 });
        }
        CpuBus::write(&mut system, 0x4089, 0x03);
        CpuBus::write(&mut system, 0x4080, 0xBF);
        CpuBus::write(&mut system, 0x4082, 0x40);
        let mut peak = 0.0f32;
        for _ in 0..10 {
            system.run_frame();
            peak = peak.max(system.cart.audio_mix().abs());
        }
        assert!(peak > 0.01, "FDS audio did not reach the mixer: {peak}");
    }

    #[test]
    fn mmc2_chr_bank_writes_reach_the_ppu_immediately() {
        let rom = crate::cart::tests::synth_banked(9, 128, 64);
        let mut system = System::from_ines(&rom).expect("load");
        CpuBus::write(&mut system, 0xB000, 0x0E);
        CpuBus::write(&mut system, 0xC000, 0x0E);
        CpuBus::write(&mut system, 0xD000, 0x0F);
        CpuBus::write(&mut system, 0xE000, 0x0F);
        assert_eq!(system.ppu.mmc2_banks(), Some([0x0E, 0x0E, 0x0F, 0x0F]));
    }

    #[test]
    fn mapper33_chr_bank_writes_reach_the_ppu_mid_frame() {
        // 32 KiB PRG, 64 KiB CHR. `synth_banked` fills every 1 KiB CHR bank
        // with `0x80 | bank`, so each window has a distinct first byte.
        let rom = crate::cart::tests::synth_banked(33, 32, 64);
        let mut system = System::from_ines(&rom).expect("load");
        // Power-on mapping: the two 2 KiB windows select banks 0 and 1.
        assert_eq!(system.ppu.chr[0x0000], 0x80);
        assert_eq!(system.ppu.chr[0x0800], 0x82);

        // $8002 selects the 2 KiB CHR window at $0000-$07FF. Bank 10 is the
        // pair of 1 KiB chunks 20 and 21.
        CpuBus::write(&mut system, 0x8002, 10);
        assert_eq!(
            system.ppu.chr[0x0000],
            0x80 | 20,
            "mid-frame $8002 write did not reach the rendered pattern window"
        );
        assert_eq!(system.ppu.chr[0x0400], 0x80 | 21);

        // A PRG bank write must not disturb the CHR window.
        CpuBus::write(&mut system, 0x8001, 3);
        assert_eq!(system.ppu.chr[0x0000], 0x80 | 20);

        // $A000 selects the 1 KiB CHR window at $1000-$13FF.
        CpuBus::write(&mut system, 0xA000, 33);
        assert_eq!(system.ppu.chr[0x1000], 0x80 | 33);
    }

    #[test]
    fn the_first_executed_audio_sample_is_dropped_once() {
        let rom = crate::cart::tests::synth_banked(0, 32, 8);
        let mut system = System::from_ines(&rom).expect("load");
        assert!(
            system.drop_leading_audio_sample,
            "pending after the power-on clock"
        );
        // The first `run_frame` reports the power-on frame without executing.
        system.run_frame();
        assert!(system.drop_leading_audio_sample);
        system.run_frame();
        assert!(
            !system.drop_leading_audio_sample,
            "consumed by the first executed cycle"
        );
    }

    #[test]
    fn fds_mirroring_register_applies_immediately() {
        let mut bios = vec![0xEAu8; 0x2000];
        bios[0x1FFC] = 0x00;
        bios[0x1FFD] = 0xE0;
        let disk = vec![0u8; 65500];
        let mut system = System::from_fds(&disk, &bios).expect("fds");
        CpuBus::write(&mut system, 0x4023, 0x83);
        // $4025.D3=1 selects the V arrangement (two screens side by side).
        CpuBus::write(&mut system, 0x4025, 0x2E);
        assert_eq!(system.cart.mirroring(), Mirroring::Horizontal);
        assert_eq!(
            system.ppu.mirroring,
            Mirroring::Horizontal,
            "the PPU must see the new arrangement before the next frame"
        );
        assert_eq!(system.cart.cpu_read_io(0x4030) & 0x08, 0x08);
        // $4025.D3=0 selects the H arrangement.
        CpuBus::write(&mut system, 0x4025, 0x26);
        assert_eq!(system.cart.mirroring(), Mirroring::Vertical);
        assert_eq!(system.ppu.mirroring, Mirroring::Vertical);
        assert_eq!(system.cart.cpu_read_io(0x4030) & 0x08, 0x00);
        // Disabling the disk registers resets $4025 to $06 (D3=0).
        CpuBus::write(&mut system, 0x4025, 0x2E);
        CpuBus::write(&mut system, 0x4023, 0x82);
        assert_eq!(system.cart.mirroring(), Mirroring::Vertical);
        assert_eq!(system.ppu.mirroring, Mirroring::Vertical);
        assert_eq!(system.cart.cpu_read_io(0x4030) & 0x08, 0x00);
    }

    #[test]
    fn dmc_dma_stealing_matches_the_reference_benchmark() {
        // A synthetic NROM that loops incrementing a 16-bit counter while the
        // DMC plays a looping one-byte sample at the fastest rate. The loop
        // count difference against the DMC-disabled variant is the number of
        // CPU iterations eaten by DMC cycle stealing.
        fn rom(enable: u8) -> Vec<u8> {
            let mut prg = vec![0xEAu8; 0x4000];
            let code = [
                0x78, 0xD8, 0xA2, 0xFF, 0x9A, 0xA9, 0x00, 0x85, 0x00, 0x85, 0x01, 0xA9, 0x4F, 0x8D,
                0x10, 0x40, 0xA9, 0x00, 0x8D, 0x11, 0x40, 0x8D, 0x12, 0x40, 0x8D, 0x13, 0x40, 0xA9,
                enable, 0x8D, 0x15, 0x40, 0xE6, 0x00, 0xD0, 0xFC, 0xE6, 0x01, 0x4C, 0x20, 0x80,
            ];
            prg[..code.len()].copy_from_slice(&code);
            prg[0x3FFA] = 0x00;
            prg[0x3FFB] = 0x80;
            prg[0x3FFC] = 0x00;
            prg[0x3FFD] = 0x80;
            prg[0x3FFE] = 0x00;
            prg[0x3FFF] = 0x80;
            let mut rom = vec![0u8; 16 + prg.len() + 0x2000];
            rom[0..4].copy_from_slice(b"NES\x1a");
            rom[4] = 1;
            rom[5] = 1;
            rom[16..16 + prg.len()].copy_from_slice(&prg);
            rom
        }

        let mut enabled = System::from_ines(&rom(0x10)).expect("load");
        let mut disabled = System::from_ines(&rom(0x00)).expect("load");
        // The first `run_frame` reports the power-on frame that the reset
        // sequence already completed, so 301 calls cover 300 executed frames
        // — the same window the reference capture measures.
        for _ in 0..301 {
            enabled.run_frame();
            disabled.run_frame();
        }
        let count =
            |system: &System| u16::from(system.read_ram(0)) | (u16::from(system.read_ram(1)) << 8);
        let with_dmc = count(&enabled);
        let without_dmc = count(&disabled);
        assert_eq!(without_dmc, 64390);
        assert_eq!(with_dmc, 54264);
        // The reference steals the same 10,126 loop iterations over 300
        // executed frames (the constant start-up offset is present with and
        // without DMC, so it is not DMA-related).
        assert_eq!(without_dmc - with_dmc, 10126);
    }

    #[test]
    fn dmc_dma_controller_conflict_is_modeled_and_deterministic() {
        // Synthetic NROM: while the DMC loops a one-byte sample at the fastest
        // rate, the program strobes $4016 and shifts eight reads into a byte.
        // Without DMC every group is 0x80 (only A is held). With DMC the
        // sample-fetch GET cycle steals a CPU read and the resumed read clocks
        // the controller again, so at least one group drops a bit: this is the
        // documented "DPCM conflict" double-clock, not a bug.
        fn rom(dmc: u8) -> Vec<u8> {
            let code: [u8; 82] = [
                0x78, 0xD8, 0xA2, 0xFF, 0x9A, 0xA9, 0x4F, 0x8D, 0x10, 0x40, 0xA9, 0x00, 0x8D, 0x11,
                0x40, 0x8D, 0x12, 0x40, 0x8D, 0x13, 0x40, 0xA9, dmc, 0x8D, 0x15, 0x40, 0xA9, 0x00,
                0x85, 0x00, 0x85, 0x01, 0x85, 0x10, 0xA9, 0x01, 0x8D, 0x16, 0x40, 0xA9, 0x00, 0x8D,
                0x16, 0x40, 0x85, 0x11, 0xA2, 0x08, 0xA5, 0x11, 0x0A, 0x85, 0x11, 0xAD, 0x16, 0x40,
                0x29, 0x01, 0x05, 0x11, 0x85, 0x11, 0xCA, 0xD0, 0xEF, 0xC9, 0x80, 0xF0, 0x04, 0xA9,
                0x01, 0x85, 0x10, 0xE6, 0x00, 0xD0, 0xD5, 0xE6, 0x01, 0x4C, 0x22, 0x80,
            ];
            let mut prg = vec![0xEAu8; 0x8000];
            prg[..code.len()].copy_from_slice(&code);
            // The DMC sample lives at $C000 (the second 16 KiB bank).
            prg[0x4000] = 0xAA;
            prg[0x7FFA] = 0x00;
            prg[0x7FFB] = 0x80;
            prg[0x7FFC] = 0x00;
            prg[0x7FFD] = 0x80;
            prg[0x7FFE] = 0x00;
            prg[0x7FFF] = 0x80;
            let mut rom = vec![0u8; 16 + prg.len() + 0x2000];
            rom[0..4].copy_from_slice(b"NES\x1a");
            rom[4] = 2; // 32 KiB PRG
            rom[5] = 1; // 8 KiB CHR
            rom[16..16 + prg.len()].copy_from_slice(&prg);
            rom
        }

        let mut enabled = System::from_ines(&rom(0x10)).expect("load enabled");
        let mut disabled = System::from_ines(&rom(0x00)).expect("load disabled");
        enabled.set_controller(0, 0x01); // A held; bits are 1000_0000
        disabled.set_controller(0, 0x01);
        let mut dmc_moved = false;
        for _ in 0..61 {
            enabled.run_frame();
            disabled.run_frame();
            if enabled.apu.dmc.level != 0 {
                dmc_moved = true;
            }
        }
        assert!(dmc_moved, "the DMC never changed its output level");
        let groups = |system: &System| {
            u16::from(system.read_ram(0x00)) | (u16::from(system.read_ram(0x01)) << 8)
        };
        assert!(
            groups(&disabled) > 1000,
            "the control ROM ran too briefly: {} groups",
            groups(&disabled)
        );
        assert!(
            groups(&enabled) > 100,
            "the DMC ROM ran too briefly: {} groups",
            groups(&enabled)
        );
        assert_eq!(
            disabled.read_ram(0x10),
            0,
            "the control reads did not produce 0x80"
        );
        assert_eq!(
            enabled.read_ram(0x10),
            1,
            "the DMC conflict did not clock a controller read ({} groups)",
            groups(&enabled)
        );
        // The conflict is timing-driven but deterministic: an identical second
        // run must corrupt the same way with the same group count.
        let mut repeat = System::from_ines(&rom(0x10)).expect("load repeat");
        repeat.set_controller(0, 0x01);
        for _ in 0..61 {
            repeat.run_frame();
        }
        assert_eq!(repeat.read_ram(0x00), enabled.read_ram(0x00));
        assert_eq!(repeat.read_ram(0x01), enabled.read_ram(0x01));
        assert_eq!(repeat.read_ram(0x10), 1);
    }

    #[test]
    fn dmc_fetch_cycles_appear_in_the_cpu_cycle_trace() {
        // Synthetic NROM: point the DMC at a one-byte sample in PRG, enable
        // the channel through $4015, then spin. Starting the channel steals
        // three CPU cycles for the fetch. The diagnostic cycle trace must
        // contain the halt, alignment and sample reads and must not lose the
        // cycles: the comparator aligns by cpu_cycle, so an unrecorded stall
        // shifts every later cycle and manufactures a divergence (this is how
        // Hyper Olympic's 45,969 "missing stall" was reported).
        let mut prg = vec![0xEAu8; 0x4000];
        let code: [u8; 32] = [
            0x78, // SEI
            0xA2, 0xFF, // LDX #$FF
            0x9A, // TXS
            0xA9, 0x0F, // LDA #$0F
            0x8D, 0x10, 0x40, // STA $4010: fastest rate, no IRQ, no loop
            0xA9, 0x00, // LDA #$00
            0x8D, 0x11, 0x40, // STA $4011
            0xA9, 0x04, // LDA #$04
            0x8D, 0x12, 0x40, // STA $4012: sample address $C100
            0xA9, 0x00, // LDA #$00
            0x8D, 0x13, 0x40, // STA $4013: length one byte
            0xA9, 0x1F, // LDA #$1F
            0x8D, 0x15, 0x40, // STA $4015: enable DMC, starting the fetch
            0x4C, 0x00, 0x80, // JMP $8000
        ];
        prg[..code.len()].copy_from_slice(&code);
        prg[0x100] = 0xAA; // the byte fetched from $C100
        prg[0x3FFC] = 0x00;
        prg[0x3FFD] = 0x80;
        let mut rom = vec![0u8; 16 + prg.len() + 0x2000];
        rom[0..4].copy_from_slice(b"NES\x1a");
        rom[4] = 1;
        rom[5] = 1;
        rom[16..16 + prg.len()].copy_from_slice(&prg);

        let sink = SharedBuf::default();
        let handle = sink.clone();
        let mut system = System::from_ines(&rom).expect("load");
        system.start_cpu_cycle_trace(Box::new(sink));
        for _ in 0..200 {
            system.step_instruction();
            if system.apu.dmc.bytes_remaining == 0 && !system.apu.dmc.buffer_empty {
                break;
            }
        }
        assert!(
            !system.apu.dmc.buffer_empty,
            "the DMC never fetched its sample"
        );
        system.finish_cpu_cycle_trace().expect("flush");
        let text = String::from_utf8(handle.0.lock().unwrap().clone()).expect("utf8");
        let lines: Vec<&str> = text.lines().collect();
        assert!(!lines.is_empty(), "no cycle trace");
        let mut sample_lines = 0;
        for (index, line) in lines.iter().enumerate() {
            let fields: Vec<&str> = line.split_whitespace().collect();
            assert_eq!(fields.len(), 6, "line {line:?}");
            let cycle: u64 = fields[0].parse().expect("cycle");
            assert_eq!(
                cycle,
                index as u64 + 1,
                "the trace must not lose the cycles a DMC fetch steals: {line:?}"
            );
            if fields[1] == "C100" && fields[2] == "R" {
                assert_eq!(fields[3], "AA", "DMC sample read value: {line:?}");
                sample_lines += 1;
            }
        }
        assert_eq!(
            sample_lines, 1,
            "the cycle trace must log the DMC sample read at $C100: {lines:?}"
        );
    }

    #[test]
    fn reset_phase_matches_the_reference_calibration() {
        // A trivial NROM loop. The reset phase is parity-tuned: the PPU has
        // completed the power-on frame and sits at (line 0, dot 23) with the
        // APU at cycle 8. Pre-advancing the PPU further aligns the per-frame
        // wrap cycles exactly (7 dots) but shifts the CPU/PPU relative phase
        // and regresses oracle parity, so this exact state is the best
        // measured configuration and must not drift.
        let mut prg = vec![0x4Cu8, 0x00, 0x80]; // JMP $8000
        prg.resize(0x4000, 0xEA);
        prg[0x3FFC] = 0x00;
        prg[0x3FFD] = 0x80;
        let mut rom = vec![0u8; 16 + prg.len() + 0x2000];
        rom[0..4].copy_from_slice(b"NES\x1a");
        rom[4] = 1;
        rom[5] = 1;
        rom[16..16 + prg.len()].copy_from_slice(&prg);

        let system = System::from_ines(&rom).expect("load");
        assert_eq!(system.cpu.registers.pc, 0x8000);
        assert_eq!(system.apu.cycles(), 8, "reset APU phase");
        assert_eq!(system.ppu.frames, 1, "power-on frame already latched");
        // The boot phase is the measured origin-zero calibration at (0, 23).
        // The diagnostic whole-cycle origin lever (UNKO_PPU_ORIGIN_SHIFT) moves
        // the PPU by three dots per cycle it lags, and the CPU/APU phase is
        // unchanged. Unset, phase_origin is zero and this is the exact pin.
        let expected_dot = (23i64 + 3 * i64::from(system.phase_origin)) as u16;
        assert_eq!(
            (system.ppu.scanline, system.ppu.dot),
            (0, expected_dot),
            "PPU reset phase"
        );
    }

    #[test]
    fn system_audio_runs_at_the_requested_rate() {
        // A trivial NROM loop; the audio stream should be produced at 44.1 kHz
        // through the band-limited resampler (~734 samples per NTSC frame).
        let mut prg = vec![0x4Cu8, 0x00, 0x80];
        prg.resize(0x4000, 0xEA);
        prg[0x3FFC] = 0x00;
        prg[0x3FFD] = 0x80;
        let mut rom = vec![0u8; 16 + prg.len() + 0x2000];
        rom[0..4].copy_from_slice(b"NES\x1a");
        rom[4] = 1;
        rom[5] = 1;
        rom[16..16 + prg.len()].copy_from_slice(&prg);

        let mut system = System::from_ines(&rom).expect("load");
        system.set_sample_rate(44_100.0);
        system.run_frame(); // power-on frame (no cycles)
        system.run_frame();
        let n = system.audio().len();
        assert!(
            (700..=760).contains(&n),
            "44.1 kHz frame produced {n} samples"
        );
        assert!(system.audio().iter().all(|s| s.is_finite()));
    }

    #[cfg(feature = "cheats")]
    #[test]
    fn game_genie_patches_prg_reads_and_honors_compare() {
        let mut system = System::from_ines(&synthetic_nrom(0)).expect("load");
        let original = system.cart.cpu_read(0x8000);
        let patched = original ^ 0xFF;
        system.set_cheats(&[Cheat::GameGenie {
            code: "SXIOPO".into(),
            address: 0x8000,
            value: patched,
            compare: None,
        }]);
        assert_eq!(system.read(0x8000), patched);

        system.set_cheats(&[Cheat::GameGenie {
            code: "YYKPOYZZ".into(),
            address: 0x8000,
            value: patched,
            compare: Some(original.wrapping_add(1)),
        }]);
        assert_eq!(system.read(0x8000), original, "compare must gate the patch");
    }

    #[cfg(feature = "cheats")]
    #[test]
    fn raw_ram_cheats_apply_immediately_and_before_frames() {
        let mut system = System::from_ines(&synthetic_nrom(0)).expect("load");
        system.set_cheats(&[Cheat::Ram {
            address: 0x0010,
            value: 0x99,
        }]);
        assert_eq!(system.ram[0x10], 0x99);
        system.ram[0x10] = 0;
        system.run_frame();
        assert_eq!(system.ram[0x10], 0x99);
    }

    #[test]
    fn reload_applies_ram_clear_and_soft_reset_keeps_ppu_behavior() {
        let mut system = System::from_ines(&synthetic_nrom(0)).expect("load");
        system.ram[0x10] = 0xAB;
        system.ppu.ctrl = 0x90;
        system.ppu.mask = 0x1E;

        system.set_ram_clear(RamClear::Keep);
        system.set_ppu_reset_behavior(PpuResetBehavior::Famicom);
        system.reset();
        assert_eq!(system.ram[0x10], 0xAB);
        assert_eq!(system.ppu.ctrl, 0x90);
        assert_eq!(system.ppu.mask, 0x1E);

        system.set_ram_clear(RamClear::Zero);
        system.reload_work_ram();
        assert_eq!(system.ram[0x10], 0);

        system.set_ram_clear(RamClear::Fill);
        system.reload_work_ram();
        assert_eq!(system.ram[0x10], 0xFF);

        system.set_ram_clear(RamClear::Random);
        system.reload_work_ram();
        assert!(system.ram.iter().any(|byte| *byte != 0));

        system.set_ppu_reset_behavior(PpuResetBehavior::Nes);
        system.reset();
        assert_eq!(system.ppu.ctrl, 0);
        assert_eq!(system.ppu.mask, 0);
    }

    #[test]
    fn soft_reset_preserves_work_ram() {
        // Sentinel bytes the fill would never produce, so a refill during the
        // reset is detected even though the fill itself is deterministic.
        let sentinels = [(0x000usize, 0x5A), (0x100, 0xC3), (0x7FF, 0x3C)];
        for mode in [RamClear::Random, RamClear::Zero, RamClear::Fill] {
            let mut system = System::from_ines(&synthetic_nrom(0)).expect("load");
            system.set_ram_clear(mode);
            system.reload_work_ram();
            for (index, value) in sentinels {
                system.ram[index] = value;
            }
            system.reset();
            for (index, value) in sentinels {
                assert_eq!(
                    system.ram[index], value,
                    "soft reset rewrote work RAM at {index:#05X} for {mode:?}"
                );
            }
        }
    }

    #[test]
    fn default_work_ram_fill_is_ff_at_power_on() {
        // ares fills every allocated RAM region with `0xFF` at power-on, so
        // the default policy must too.
        let system = System::from_ines(&synthetic_nrom(0)).expect("load");
        assert_eq!(system.ram_clear, RamClear::Fill);
        assert_eq!(
            system.ram, [0xFF; 0x800],
            "power-on work RAM should be filled with $FF"
        );
    }

    #[test]
    fn random_work_ram_is_deterministic_per_rom() {
        let rom = synthetic_nrom(0);
        let mut first = System::from_ines(&rom).expect("load");
        first.set_ram_clear(RamClear::Random);
        first.reload_work_ram();
        let mut second = System::from_ines(&rom).expect("load");
        second.set_ram_clear(RamClear::Random);
        second.reload_work_ram();
        assert_eq!(first.ram_clear, RamClear::Random);
        assert_eq!(
            first.ram, second.ram,
            "same ROM must replay the same power-on fill"
        );
        assert!(
            first.ram.iter().any(|byte| *byte != 0 && *byte != 0xFF),
            "the random fill should not look like a constant fill"
        );

        let mut other = System::from_ines(&synthetic_nrom(1)).expect("load");
        other.set_ram_clear(RamClear::Random);
        other.reload_work_ram();
        assert_ne!(
            first.ram, other.ram,
            "different ROMs must not share the same fill"
        );
    }

    #[test]
    fn audio_source_gates_internal_and_expansion_mix() {
        let mut system = System::from_ines(&synthetic_nrom(0)).expect("load");
        system.apu.output = 0.5;
        system.set_audio_source(AudioSource::Both);
        assert_eq!(system.current_mix(), 0.5);
        system.set_audio_source(AudioSource::Internal);
        assert_eq!(system.current_mix(), 0.5);
        system.set_audio_source(AudioSource::Expansion);
        assert_eq!(system.current_mix(), 0.0);
        system.set_audio_source(AudioSource::None);
        assert_eq!(system.current_mix(), 0.0);
    }

    #[test]
    fn microphone_reports_on_4016_bit_2() {
        let rom = synthetic_nrom(0);
        let mut system = System::from_ines(&rom).expect("load");
        system.set_port_device(0, PortDevice::Microphone);
        system.set_microphone(true);
        system.write(0x4016, 0);
        system.write(0x4016, 1);
        assert_ne!(system.read(0x4016) & 0x04, 0);
        system.set_microphone(false);
        assert_eq!(system.read(0x4016) & 0x04, 0);
    }

    #[test]
    fn miracle_piano_polls_and_sends_midi_bytes() {
        let rom = synthetic_nrom(0);
        let mut system = System::from_ines(&rom).expect("load");
        system.set_port_device(0, PortDevice::MiraclePiano);

        // Poll: a short OUT0 pulse, then a status bit and eight inverted bits.
        system.push_piano_rx(0x5A);
        system.write(0x4016, 1);
        for _ in 0..12 {
            system.cycle_count += 1;
        }
        system.write(0x4016, 0);
        assert_eq!(system.read(0x4016) & 1, 1, "no status bit");
        let mut received = 0u8;
        for _ in 0..8 {
            received = (received << 1) | ((system.read(0x4016) & 1) ^ 1);
        }
        assert_eq!(received, 0x5A);

        // Send: a long OUT0 pulse, then eight writes+reads per byte.
        system.write(0x4016, 1);
        for _ in 0..80 {
            system.cycle_count += 1;
        }
        system.write(0x4016, 0);
        for bit in 0..8 {
            let value = (0xA5 >> (7 - bit)) & 1;
            system.write(0x4016, value);
            system.read(0x4016);
        }
        assert_eq!(system.piano_tx_log(), &[0xA5]);
    }

    #[test]
    fn miracle_piano_answers_firmware_and_memory_test_sysex() {
        let rom = synthetic_nrom(0);
        let mut system = System::from_ines(&rom).expect("load");
        system.set_port_device(0, PortDevice::MiraclePiano);

        for byte in [0xF0, 0x00, 0x00, 0x42, 0x01, 0x04] {
            piano_send(&mut system, byte);
        }
        let reply: Vec<u8> = (0..9).filter_map(|_| piano_poll(&mut system)).collect();
        assert_eq!(
            reply,
            vec![0xF0, 0x00, 0x00, 0x42, 0x01, 0x05, 0x02, 0x03, 0xF7]
        );

        system.set_piano_firmware(1, 0x0A);
        for byte in [0xF0, 0x00, 0x00, 0x42, 0x01, 0x0B] {
            piano_send(&mut system, byte);
        }
        let reply: Vec<u8> = (0..8).filter_map(|_| piano_poll(&mut system)).collect();
        assert_eq!(reply, vec![0xF0, 0x00, 0x00, 0x42, 0x01, 0x0B, 0x01, 0xF7]);
        assert_eq!(
            system.piano_tx_log(),
            &[0xF0, 0x00, 0x00, 0x42, 0x01, 0x04, 0xF0, 0x00, 0x00, 0x42, 0x01, 0x0B]
        );
    }

    #[test]
    fn miracle_piano_note_messages_reach_the_polled_register() {
        let rom = synthetic_nrom(0);
        let mut system = System::from_ines(&rom).expect("load");
        system.set_port_device(0, PortDevice::MiraclePiano);
        system.piano_note(0x30, 0x50);
        let reply: Vec<u8> = (0..3).filter_map(|_| piano_poll(&mut system)).collect();
        assert_eq!(reply, vec![0x90, 0x30, 0x50]);
        system.piano_note(0x30, 0);
        let reply: Vec<u8> = (0..3).filter_map(|_| piano_poll(&mut system)).collect();
        assert_eq!(reply, vec![0x90, 0x30, 0x00]);
    }

    fn piano_send(system: &mut System, byte: u8) {
        system.write(0x4016, 1);
        for _ in 0..80 {
            system.cycle_count += 1;
        }
        system.write(0x4016, 0);
        for bit in 0..8 {
            let value = (byte >> (7 - bit)) & 1;
            system.write(0x4016, value);
            system.read(0x4016);
        }
    }

    fn piano_poll(system: &mut System) -> Option<u8> {
        system.write(0x4016, 1);
        for _ in 0..12 {
            system.cycle_count += 1;
        }
        system.write(0x4016, 0);
        if system.read(0x4016) & 1 == 0 {
            return None;
        }
        let mut byte = 0u8;
        for _ in 0..8 {
            byte = (byte << 1) | ((system.read(0x4016) & 1) ^ 1);
        }
        Some(byte)
    }

    #[test]
    fn tape_recorder_loops_back_written_bits() {
        let rom = synthetic_nrom(0);
        let mut system = System::from_ines(&rom).expect("load");
        system.set_port_device(0, PortDevice::Tape);
        for bit in [true, false, true, true, false] {
            system.write(0x4016, 0x02 | u8::from(bit));
            assert_eq!(system.read(0x4016) & 1, u8::from(bit));
        }
        // Bit 1 clear forces readback to 0 even with queued bits.
        system.write(0x4016, 0x00);
        assert_eq!(system.read(0x4016) & 1, 0);
    }

    #[test]
    fn mmc3_irq_clocks_once_per_rendered_scanline() {
        // A trivial MMC3 ROM whose reset code is an endless SEI/JMP loop. The
        // mapper is driven directly; the test only watches when the IRQ line
        // asserts. Clocking the mapper per CPU cycle (the old `end_cycle`
        // behaviour) asserted it in a handful of cycles instead of after the
        // ~17 scanlines the latch asks for.
        let mut prg = vec![0xEAu8; 0x20000];
        prg[..4].copy_from_slice(&[0x78, 0x4C, 0x00, 0x80]); // SEI; JMP $8000
        prg[0x1FFFC] = 0x00;
        prg[0x1FFFD] = 0x80;
        let mut rom = vec![0u8; 16 + prg.len() + 0x10000];
        rom[0..4].copy_from_slice(b"NES\x1a");
        rom[4] = 8; // 128 KiB PRG
        rom[5] = 8; // 64 KiB CHR
        rom[6] = 0x40; // MMC3
        rom[16..16 + prg.len()].copy_from_slice(&prg);

        let mut system = System::from_ines(&rom).expect("load");
        assert_eq!(system.cart.mapper(), 4);
        system.ppu.ctrl = 0x08; // sprites use $1000, BG uses $0000
        system.ppu.mask = 0x1E; // background + sprites: A12 rises each line
        system.cart.cpu_write(0xC000, 0x10); // latch = 16
        system.cart.cpu_write(0xC001, 0x00); // reload
        system.cart.cpu_write(0xE001, 0x00); // enable
        assert!(!system.cart.irq_line());

        let mut cycles = 0u32;
        while !system.cart.irq_line() && cycles < 200_000 {
            cycles += system.step_instruction().max(1);
        }
        assert!(system.cart.irq_line(), "MMC3 IRQ never asserted");
        // 17 rendered lines at ~114 CPU cycles each. Per-cycle clocking would
        // trip this in ~20 cycles; a scanline boundary clock in ~1800.
        assert!(
            (1_200..6_000).contains(&cycles),
            "IRQ asserted after {cycles} CPU cycles"
        );
    }

    #[test]
    fn mmc5_per_page_cirarn_nametables_reach_the_ppu() {
        let prg_len = 128 * 1024;
        let chr_len = 64 * 1024;
        let mut rom = vec![0u8; 16 + prg_len + chr_len];
        rom[0..4].copy_from_slice(b"NES\x1a");
        rom[4] = 8;
        rom[5] = 8;
        rom[6] = 0x50; // Mapper 5.
        rom[16..16 + prg_len].fill(0xEA);
        rom[16] = 0x4C;
        rom[17] = 0x00;
        rom[18] = 0x80;
        let vector = 16 + prg_len - 4;
        rom[vector] = 0x00;
        rom[vector + 1] = 0x80;
        // CHR bank 0: tile 0 transparent, tile 1 solid (color index 3).
        let chr = 16 + prg_len;
        rom[chr..chr + 0x1000].fill(0x00);
        rom[chr + 0x10..chr + 0x20].fill(0xFF);

        let mut system = System::from_ines(&rom).expect("load");
        assert_eq!(system.cart.mapper(), 5);

        // Horizontal arrangement: NT0/NT2 -> CIRAM page 0, NT1/NT3 -> page 1.
        CpuBus::write(&mut system, 0x5105, 0x44);
        system.ppu.debug_write_vram(0x2000, 0x00);
        for i in 0..32u16 {
            system.ppu.debug_write_vram(0x2400 + i, 0x01);
        }
        // CIRAM powers on as 0xFF for ares parity, so clear the attribute
        // tables these lines read; unwritten attributes would select
        // palette 3 instead of palette 0.
        for address in 0x23C0..0x2400u16 {
            system.ppu.debug_write_vram(address, 0x00);
        }
        for address in 0x27C0..0x2800u16 {
            system.ppu.debug_write_vram(address, 0x00);
        }
        assert_eq!(system.ppu.debug_read_vram(0x2000), 0x00);
        assert_eq!(system.ppu.debug_read_vram(0x2400), 0x01);

        // Render line 0 from NT1 ($2400): tile 1 -> palette entry 3.
        system.ppu.ctrl = 0;
        system.ppu.mask = 0x0A;
        system.ppu.v = 0x2400;
        system.ppu.fine_x = 0;
        system.ppu.scanline = 0;
        system.ppu.dot = 0;
        system.ppu.debug_write_vram(0x3F00, 0x0F);
        system.ppu.debug_write_vram(0x3F03, 0x2D);
        for _ in 0..256 {
            system.ppu.step_dot();
        }
        assert_eq!(system.ppu.debug_pixel(40, 0), system.ppu.debug_palette(3));

        // Remap every slot to CIRAM page 0: $2400 now aliases $2000's page,
        // whose tile 0 is transparent, so the line shows the backdrop.
        CpuBus::write(&mut system, 0x5105, 0x00);
        system.ppu.mask = 0x0A;
        system.ppu.v = 0x2400;
        system.ppu.fine_x = 0;
        system.ppu.scanline = 0;
        system.ppu.dot = 0;
        for _ in 0..256 {
            system.ppu.step_dot();
        }
        assert_eq!(system.ppu.debug_pixel(40, 0), system.ppu.debug_palette(0));
    }

    #[test]
    fn mmc5_eight_by_sixteen_background_banks_are_separate() {
        let prg_len = 128 * 1024;
        let chr_len = 64 * 1024;
        let mut rom = vec![0u8; 16 + prg_len + chr_len];
        rom[0..4].copy_from_slice(b"NES\x1a");
        rom[4] = 8;
        rom[5] = 8;
        rom[6] = 0x50;
        for (bank, chunk) in rom[16 + prg_len..].chunks_mut(0x400).enumerate() {
            chunk.fill(0x80 | bank as u8);
        }
        let mut system = System::from_ines(&rom).expect("load");
        system.cart.cpu_write(0x5120, 1); // sprite slot 0
        system.cart.cpu_write(0x5128, 2); // background slot 0 in 8x16 mode
        system.cart.set_ppu_ctrl(0x20);
        assert_eq!(system.ppu.debug_chr_byte(0x0000), 0x81);
        assert_eq!(system.ppu.debug_bg_chr_byte(0x0000), 0x82);
    }

    #[test]
    fn namco163_midframe_chr_bank_is_visible_to_2007_readback() {
        // 128 KiB PRG, 128 KiB CHR (128 x 1 KiB banks filled with 0x80|index).
        let prg_len = 128 * 1024;
        let chr_len = 128 * 1024;
        let mut rom = vec![0u8; 16 + prg_len + chr_len];
        rom[0..4].copy_from_slice(b"NES\x1a");
        rom[4] = 8;
        rom[5] = 16;
        rom[6] = 0x30;
        rom[7] = 0x10; // mapper 19
        rom[16..16 + prg_len].fill(0xEA);
        rom[16] = 0x4C;
        rom[17] = 0x00;
        rom[18] = 0x80;
        for (bank, chunk) in rom[16 + prg_len..].chunks_mut(0x400).enumerate() {
            chunk.fill(0x80 | (bank as u8 & 0x7F));
        }
        let mut system = System::from_ines(&rom).expect("load");
        assert_eq!(system.cart.mapper(), 19);

        // The mapper self-test switches CHR bank 0 and reads it back through
        // $2007; the PPU's CHR window must be refreshed by the access.
        for bank in [0x05u8, 0x21, 0x55] {
            system.cart.cpu_write(0x8000, bank);
            CpuBus::write(&mut system, 0x2006, 0);
            CpuBus::write(&mut system, 0x2006, 0);
            let _ = CpuBus::read(&mut system, 0x2007); // start the buffered read
                                                       // The PPU fills the read buffer four dots later.
            system.ppu.step_dots(8);
            let value = CpuBus::read(&mut system, 0x2007);
            assert_eq!(
                value,
                0x80 | (bank & 0x7F),
                "bank {bank:02X} not visible to $2007"
            );
        }
    }

    #[test]
    fn namco163_chr_bank_write_refreshes_the_pattern_window() {
        // Mid-frame raster bands (Rolling Thunder's status bar) switch the
        // eight 1 KiB CHR banks at `$8000-$BFFF`; the renderer reads its own
        // `ppu.chr` copy, so the write must refresh it immediately.
        let prg_len = 128 * 1024;
        let chr_len = 128 * 1024;
        let mut rom = vec![0u8; 16 + prg_len + chr_len];
        rom[0..4].copy_from_slice(b"NES\x1a");
        rom[4] = 8;
        rom[5] = 16;
        rom[6] = 0x30;
        rom[7] = 0x10; // mapper 19
        rom[16] = 0x4C;
        rom[17] = 0x00;
        rom[18] = 0x80;
        for (bank, chunk) in rom[16 + prg_len..].chunks_mut(0x400).enumerate() {
            chunk.fill(0x80 | (bank as u8 & 0x7F));
        }
        let mut system = System::from_ines(&rom).expect("load");
        assert_eq!(system.ppu.chr[0], 0x80);
        CpuBus::write(&mut system, 0x8000, 0x05);
        CpuBus::write(&mut system, 0x8800, 0x21);
        assert_eq!(system.ppu.chr[0], 0x85);
        assert_eq!(system.ppu.chr[0x400], 0xA1);
    }

    #[test]
    fn gxrom_chr_bank_write_refreshes_the_pattern_window_mid_frame() {
        // Super Mario Bros. + Duck Hunt (mapper 66) switches its 8 KiB CHR
        // bank at scanline ~118 so the lower logo uses a different tile set
        // from the rest of the title screen. The renderer reads its own
        // `ppu.chr` copy, so a write must refresh it at once instead of once
        // per frame.
        let rom = crate::cart::tests::synth_banked(66, 128, 128);
        let mut system = System::from_ines(&rom).expect("load");
        assert_eq!(system.cart.mapper(), 66);
        // `synth_banked` fills 1 KiB CHR bank N with `0x80 | (N & 0x7F)`.
        // GxROM powers on with 8 KiB bank 0 at $0000.
        assert_eq!(system.ppu.chr[0x0000], 0x80);
        assert_eq!(system.ppu.chr[0x1000], 0x84);

        // GxROM: bits 0-1 select the 8 KiB CHR bank, bits 4-5 the 32 KiB PRG
        // bank. Value 0x01 selects CHR bank 1 = 1 KiB banks 8-15.
        CpuBus::write(&mut system, 0x8000, 0x01);
        assert_eq!(
            system.ppu.chr[0x0000], 0x88,
            "CHR bank 1 must be visible at once"
        );
        assert_eq!(system.ppu.chr[0x1000], 0x8C);

        // Selecting a PRG bank (0x10) leaves the CHR bits unchanged, so the
        // pattern window must stay on CHR bank 1.
        CpuBus::write(&mut system, 0x8000, 0x11);
        assert_eq!(system.ppu.chr[0x0000], 0x88);

        // Returning to CHR bank 0 for the rest of the frame updates at once.
        CpuBus::write(&mut system, 0x8000, 0x10);
        assert_eq!(system.ppu.chr[0x0000], 0x80);
    }

    #[test]
    fn mmc1_chr_bank_write_refreshes_the_pattern_window_mid_frame() {
        // Bayou Billy's title screen switches CHR banks at scanline ~146 so
        // the logo and the menu/copyright text use different tile sets. The
        // mapper latches the bank on the fifth serial write, and the renderer
        // reads its own `ppu.chr` copy, so that copy must refresh right away.
        let rom = crate::cart::tests::synth_banked(1, 128, 128);
        let mut system = System::from_ines(&rom).expect("load");
        assert_eq!(system.cart.mapper(), 1);
        assert_eq!(system.ppu.chr[0], 0x80);

        // 8 KiB mode (control bit 4 clear): bank number is chr0 bits 4-1,
        // so value 4 selects the 8 KiB bank starting at 16 KiB.
        for bit in 0..5 {
            system.cycle_count += 2;
            CpuBus::write(&mut system, 0xA000, (4 >> bit) & 1);
        }
        assert_eq!(system.ppu.chr[0], 0x90);

        // 4 KiB mode: the two halves select independent banks immediately.
        for bit in 0..5 {
            system.cycle_count += 2;
            CpuBus::write(&mut system, 0x8000, (0x10 >> bit) & 1);
        }
        for bit in 0..5 {
            system.cycle_count += 2;
            CpuBus::write(&mut system, 0xA000, (5 >> bit) & 1);
        }
        // 4 KiB bank 5 starts at 1 KiB bank 20 (0x94).
        assert_eq!(system.ppu.chr[0], 0x94);
        for bit in 0..5 {
            system.cycle_count += 2;
            CpuBus::write(&mut system, 0xC000, (6 >> bit) & 1);
        }
        // The upper half then uses 4 KiB bank 6 = 1 KiB bank 24 (0x98).
        assert_eq!(system.ppu.chr[0x1000], 0x98);
    }

    #[test]
    fn fme7_chr_bank_write_refreshes_the_pattern_window_mid_frame() {
        // Hebereke switches its eight 1 KiB CHR banks from a CPU-cycle IRQ at
        // scanline ~160 so the playfield/logo below the split uses a different
        // tile set. The FME-7 takes the bank number on the parameter register
        // ($A000-$BFFF) after selecting command $0-$7, and the renderer reads
        // its own `ppu.chr` copy, so that copy must refresh right away rather
        // than once per frame.
        let rom = crate::cart::tests::synth_banked(69, 128, 128);
        let mut system = System::from_ines(&rom).expect("load");
        assert_eq!(system.cart.mapper(), 69);
        // `synth_banked` fills 1 KiB CHR bank N with `0x80 | N`; all slots
        // start at bank 0.
        assert_eq!(system.ppu.chr[0], 0x80);
        assert_eq!(system.ppu.chr[0x1000], 0x80);

        // Command $0 selects CHR bank 0; the parameter lands in the PPU copy.
        CpuBus::write(&mut system, 0x8000, 0x00);
        CpuBus::write(&mut system, 0xA000, 0x05);
        assert_eq!(
            system.ppu.chr[0], 0x85,
            "CHR bank 0 must be visible at once"
        );

        // Command $4 selects the PPU $1000 slot independently.
        CpuBus::write(&mut system, 0x8000, 0x04);
        CpuBus::write(&mut system, 0xA000, 0x09);
        assert_eq!(
            system.ppu.chr[0x1000], 0x89,
            "CHR bank 4 must be visible at once"
        );
        assert_eq!(system.ppu.chr[0], 0x85, "earlier slot unchanged");

        // A PRG-bank parameter must not be mistaken for a CHR change; it still
        // leaves the pattern window intact.
        CpuBus::write(&mut system, 0x8000, 0x09);
        CpuBus::write(&mut system, 0xA000, 0x02);
        assert_eq!(system.ppu.chr[0], 0x85);
        assert_eq!(system.ppu.chr[0x1000], 0x89);
    }

    #[test]
    fn taito48_chr_bank_write_refreshes_the_pattern_window_mid_frame() {
        // The Flintstones title screen switches the CHR registers at scanline
        // ~120 from an IRQ so the logo above the split and the copyright text
        // below it use different tile sets. The renderer reads its own
        // `ppu.chr` copy, so those writes must refresh it at once instead of
        // once per frame.
        let rom = crate::cart::tests::synth_banked(48, 128, 256);
        let mut system = System::from_ines(&rom).expect("load");
        assert_eq!(system.cart.mapper(), 48);
        // `synth_banked` fills 1 KiB CHR bank N with `0x80 | (N & 0x7F)`.
        // Taito48 powers on with 2 KiB slots 0/1 and 1 KiB slots 4/5/6/7.
        assert_eq!(system.ppu.chr[0x0000], 0x80);
        assert_eq!(system.ppu.chr[0x1000], 0x84);

        // $8002 selects the 2 KiB bank for $0000-$07FF: value 0x10 is 1 KiB
        // bank 32, so both halves of the slot update immediately.
        CpuBus::write(&mut system, 0x8002, 0x10);
        assert_eq!(system.ppu.chr[0x0000], 0xA0);
        assert_eq!(system.ppu.chr[0x0400], 0xA1);

        // $A000 selects the 1 KiB bank at $1000.
        CpuBus::write(&mut system, 0xA000, 0x20);
        assert_eq!(system.ppu.chr[0x1000], 0xA0);
        assert_eq!(system.ppu.chr[0x1400], 0x85, "other slot unchanged");

        // A PRG-bank write ($8000/$8001) must not be treated as a CHR change.
        CpuBus::write(&mut system, 0x8000, 0x02);
        assert_eq!(system.ppu.chr[0x0000], 0xA0);
        assert_eq!(system.ppu.chr[0x1000], 0xA0);
    }

    #[test]
    fn mapper547_2007_qtram_writes_route_to_shadow_or_ciram() {
        let rom = crate::cart::tests::synth_banked(547, 640, 128);
        let mut system = System::from_ines(&rom).expect("load");
        assert_eq!(system.cart.mapper(), 547);
        system.ppu.end_warmup();
        let qt = system.cart.qtram().expect("qtram");
        let write_nt = |system: &mut System, address: u16, value: u8| {
            CpuBus::write(system, 0x2006, (address >> 8) as u8);
            CpuBus::write(system, 0x2006, (address & 0xFF) as u8);
            system.ppu.step_dots(3);
            CpuBus::write(system, 0x2007, value);
        };
        // $DA00 bit 0 set, bit 1 clear: vertical mirroring and QTRAM writes.
        CpuBus::write(&mut system, 0xDA00, 0x01);
        let ciram_before = system.vram_peek(0x2423);
        write_nt(&mut system, 0x2423, 0x5A);
        assert_eq!(qt.borrow().ram[0x400 + 0x23], 0x5A);
        assert_eq!(system.vram_peek(0x2423), ciram_before);
        write_nt(&mut system, 0x2823, 0xA5);
        assert_eq!(qt.borrow().ram[0x23], 0xA5);
        // Horizontal pairing: quadrant 1 -> page 0, quadrant 2 -> page 1.
        CpuBus::write(&mut system, 0xDA00, 0x03);
        write_nt(&mut system, 0x2423, 0x11);
        assert_eq!(qt.borrow().ram[0x23], 0x11);
        write_nt(&mut system, 0x2823, 0x22);
        assert_eq!(qt.borrow().ram[0x400 + 0x23], 0x22);
        // Bit 0 clear keeps ordinary CIRAM/nametable writes.
        let shadow_before = qt.borrow().ram[0x23];
        CpuBus::write(&mut system, 0xDA00, 0x02);
        write_nt(&mut system, 0x2023, 0x77);
        assert_eq!(system.vram_peek(0x2023), 0x77);
        assert_eq!(qt.borrow().ram[0x23], shadow_before);
        CpuBus::write(&mut system, 0xDA00, 0x00);
        write_nt(&mut system, 0x2023, 0x88);
        assert_eq!(system.vram_peek(0x2023), 0x88);
        assert_eq!(qt.borrow().ram[0x23], shadow_before);
    }

    #[test]
    fn mapper547_background_fetch_latches_shadow_and_selects_chr_banks() {
        let rom = crate::cart::tests::synth_banked(547, 640, 128);
        let chr_base = 16 + 640 * 1024;
        let mut system = System::from_ines(&rom).expect("load");
        assert_eq!(system.cart.mapper(), 547);
        system.ppu.end_warmup();
        let qt = system.cart.qtram().expect("qtram");
        let write_ppu = |system: &mut System, address: u16, value: u8| {
            CpuBus::write(system, 0x2006, (address >> 8) as u8);
            CpuBus::write(system, 0x2006, (address & 0xFF) as u8);
            system.ppu.step_dots(3);
            CpuBus::write(system, 0x2007, value);
        };
        // Upload distinct CHR-RAM values through $2007: $D500 selects the
        // low bank, $1000 is fixed bank 1.
        CpuBus::write(&mut system, 0xD500, 0x00);
        write_ppu(&mut system, 0x0000, 0x11);
        CpuBus::write(&mut system, 0xD500, 0x01);
        write_ppu(&mut system, 0x0000, 0x22);
        write_ppu(&mut system, 0x1008, 0x33);
        assert_eq!(qt.borrow().chr_rom[0], rom[chr_base]);
        // Shadow nametable writes followed by a nametable fetch latch qt.qt
        // and select the background CHR bank.
        CpuBus::write(&mut system, 0xDA00, 0x01);
        write_ppu(&mut system, 0x2000, 0x00);
        let _ = system.ppu.debug_peek(0x2000);
        assert_eq!(qt.borrow().qt, 0x00);
        assert_eq!(system.ppu.debug_bg_chr_byte(0x0000), 0x11);
        write_ppu(&mut system, 0x2000, 0x01);
        let _ = system.ppu.debug_peek(0x2000);
        assert_eq!(qt.borrow().qt, 0x01);
        assert_eq!(system.ppu.debug_bg_chr_byte(0x0000), 0x22);
        write_ppu(&mut system, 0x2000, 0x41); // CHR-ROM page 1
        let _ = system.ppu.debug_peek(0x2000);
        assert_eq!(qt.borrow().qt, 0x41);
        assert_eq!(system.ppu.debug_bg_chr_byte(0x0000), rom[chr_base + 0x800]);
        write_ppu(&mut system, 0x2000, 0xC1); // CHR-ROM page 1, alternate plane
        let _ = system.ppu.debug_peek(0x2000);
        assert_eq!(qt.borrow().qt, 0xC1);
        assert_eq!(system.ppu.debug_bg_chr_byte(0x0008), 0xFF);
        // Sprite fetches ignore the background CHR-ROM bit and use CHR-RAM.
        qt.borrow_mut().sprite = true;
        CpuBus::write(&mut system, 0xD500, 0x01);
        assert_eq!(system.ppu.debug_chr_byte(0x0000), 0x22);
        assert_eq!(system.ppu.debug_chr_byte(0x1008), 0x33);
        CpuBus::write(&mut system, 0xD500, 0x00);
        assert_eq!(system.ppu.debug_chr_byte(0x0000), 0x11);
        assert_eq!(system.ppu.debug_chr_byte(0x1008), 0x33);
        qt.borrow_mut().sprite = false;
    }

    #[test]
    fn coolboy_submapper8_chr_ram_write_protect_through_2007() {
        let mut rom = crate::cart::tests::synth_banked(268, 512, 0);
        rom[8] = 0x81; // mapper 268, submapper 8
        rom[11] = 0x0C; // 64 << 12 = 256 KiB CHR-RAM
        let mut system = System::from_ines(&rom).expect("load");
        assert_eq!(system.cart.mapper(), 268);
        system.ppu.end_warmup();
        system.sync_cartridge();
        let write_chr = |system: &mut System, address: u16, value: u8| {
            CpuBus::write(system, 0x2006, (address >> 8) as u8);
            CpuBus::write(system, 0x2006, (address & 0xFF) as u8);
            system.ppu.step_dots(3);
            CpuBus::write(system, 0x2007, value);
        };
        let read_chr = |system: &mut System, address: u16| -> u8 {
            CpuBus::write(system, 0x2006, (address >> 8) as u8);
            CpuBus::write(system, 0x2006, (address & 0xFF) as u8);
            system.ppu.step_dots(3);
            let _ = CpuBus::read(system, 0x2007); // start the buffered read
            system.ppu.step_dots(8);
            CpuBus::read(system, 0x2007)
        };
        write_chr(&mut system, 0x0000, 0xA5);
        assert_eq!(read_chr(&mut system, 0x0000), 0xA5);

        // $6000 bit 4 write-protects CHR-RAM on submapper 8.
        CpuBus::write(&mut system, 0x6000, 0x10);
        write_chr(&mut system, 0x0000, 0x5A);
        assert_eq!(read_chr(&mut system, 0x0000), 0xA5);
        assert!(!system.ppu.chr_ram_writable);

        // Clearing bit 4 re-enables writes.
        CpuBus::write(&mut system, 0x6000, 0x00);
        write_chr(&mut system, 0x0000, 0x3C);
        assert_eq!(read_chr(&mut system, 0x0000), 0x3C);
    }

    #[cfg(feature = "save-states")]
    #[test]
    fn save_state_restores_coolboy_chr_ram_protection_from_cartridge() {
        let mut rom = crate::cart::tests::synth_banked(268, 512, 0);
        rom[8] = 0x81; // mapper 268, submapper 8
        rom[11] = 0x0C; // 64 << 12 = 256 KiB CHR-RAM
        let write_chr = |system: &mut System, address: u16, value: u8| {
            CpuBus::write(system, 0x2006, (address >> 8) as u8);
            CpuBus::write(system, 0x2006, (address & 0xFF) as u8);
            system.ppu.step_dots(3);
            CpuBus::write(system, 0x2007, value);
        };
        let mut source = System::from_ines(&rom).expect("load");
        source.ppu.end_warmup();
        source.sync_cartridge();
        write_chr(&mut source, 0x0000, 0xA5);
        CpuBus::write(&mut source, 0x6000, 0x10); // write-protect CHR-RAM
        assert!(!source.ppu.chr_ram_writable);
        let saved = source.save_state().expect("save");

        let mut restored = System::from_ines(&rom).expect("load");
        restored.ppu.end_warmup();
        restored.sync_cartridge();
        assert!(restored.ppu.chr_ram_writable);
        restored.load_state(&saved).expect("restore");
        assert!(
            !restored.ppu.chr_ram_writable,
            "load must derive PPU CHR-RAM protection from the restored cartridge"
        );
        assert!(!restored.cart.chr_ram_writable());
        write_chr(&mut restored, 0x0000, 0x5A);
        assert_eq!(
            restored.ppu.debug_chr_byte(0x0000),
            0xA5,
            "protected $2007 write must be discarded after state load"
        );
    }

    #[cfg(feature = "save-states")]
    #[test]
    fn save_state_restores_mmc2_chr_ram_write_permission_without_chr_rom() {
        for mapper in [9, 10] {
            let rom = crate::cart::tests::synth_banked(mapper, 512, 0);
            let mut source = System::from_ines(&rom).expect("load");
            source.ppu.end_warmup();
            source.sync_cartridge();
            assert!(source.cart.chr_is_ram(), "mapper {mapper} zero CHR is RAM");
            assert!(
                source.cart.chr_banks().is_some(),
                "mapper {mapper} syncs banks"
            );
            CpuBus::write(&mut source, 0x2006, 0x01);
            CpuBus::write(&mut source, 0x2006, 0x23);
            source.ppu.step_dots(3);
            let saved = source.save_state().expect("save");

            let mut restored = System::from_ines(&rom).expect("load");
            restored.ppu.end_warmup();
            restored.sync_cartridge();
            restored.load_state(&saved).expect("restore");
            assert!(
                restored.ppu.chr_ram_writable,
                "mapper {mapper} restored CHR-RAM must accept writes immediately"
            );
            // Resume a CHR upload at the restored PPU address without another $2006.
            CpuBus::write(&mut restored, 0x2007, 0x5A);
            assert_eq!(
                restored.ppu.chr[0x0123], 0x5A,
                "mapper {mapper} restored $2007 CHR-RAM write must not be discarded"
            );
            // sync_cartridge must set the permission independently of defaults.
            restored.ppu.chr_ram_writable = false;
            restored.sync_cartridge();
            assert!(
                restored.ppu.chr_ram_writable,
                "mapper {mapper} sync_cartridge must restore CHR-RAM write permission"
            );
        }
    }

    fn coolboy_submapper8_system() -> System {
        let mut rom = crate::cart::tests::synth_banked(268, 512, 0);
        rom[8] = 0x81; // mapper 268, submapper 8
        rom[11] = 0x0C; // 64 << 12 = 256 KiB CHR-RAM
        let mut system = System::from_ines(&rom).expect("load");
        system.ppu.end_warmup();
        system.sync_cartridge();
        system
    }

    fn set_ppu_chr_address(system: &mut System, address: u16) {
        CpuBus::write(system, 0x2006, (address >> 8) as u8);
        CpuBus::write(system, 0x2006, (address & 0xFF) as u8);
        system.ppu.step_dots(3);
    }

    #[test]
    fn direct_cart_protection_clear_applies_to_immediate_2007_write() {
        let mut system = coolboy_submapper8_system();
        CpuBus::write(&mut system, 0x6000, 0x10);
        assert!(
            !system.ppu.chr_ram_writable,
            "normal write protects CHR-RAM"
        );
        set_ppu_chr_address(&mut system, 0x0123);
        assert_eq!(system.ppu.chr[0x0123], 0xFF);

        system.cart.cpu_write(0x6000, 0x00);
        assert!(system.cart.chr_ram_writable());
        CpuBus::write(&mut system, 0x2007, 0x5A);
        assert_eq!(
            system.ppu.chr[0x0123], 0x5A,
            "immediate $2007 must see direct cartridge protection clear"
        );
    }

    #[test]
    fn direct_cart_protection_set_blocks_immediate_2007_write() {
        let mut system = coolboy_submapper8_system();
        assert!(system.ppu.chr_ram_writable, "fresh CHR-RAM is writable");
        set_ppu_chr_address(&mut system, 0x0123);
        assert_eq!(system.ppu.chr[0x0123], 0xFF);

        system.cart.cpu_write(0x6000, 0x10);
        assert!(!system.cart.chr_ram_writable());
        CpuBus::write(&mut system, 0x2007, 0x5A);
        assert_eq!(
            system.ppu.chr[0x0123], 0xFF,
            "immediate $2007 must see direct cartridge protection set"
        );
    }

    #[cfg(feature = "debug")]
    #[test]
    fn debug_poke_ppu_sees_direct_cart_protection() {
        let mut system = coolboy_submapper8_system();
        assert!(system.debug_poke(DebugSpace::Ppu, 0x0123, 0xA5));
        assert_eq!(system.debug_peek(DebugSpace::Ppu, 0x0123), 0xA5);

        system.cart.cpu_write(0x6000, 0x10);
        assert!(!system.cart.chr_ram_writable());
        assert!(
            !system.debug_poke(DebugSpace::Ppu, 0x0123, 0x5A),
            "debugger PPU write must see direct cartridge protection"
        );
        assert_eq!(system.debug_peek(DebugSpace::Ppu, 0x0123), 0xA5);
    }

    #[cfg(feature = "debug")]
    #[test]
    fn debug_poke_ppu_mapper77_mirrored_alias_reaches_writable_chr_ram() {
        let rom = crate::cart::tests::synth_banked(77, 128, 8);
        let mut system = System::from_ines(&rom).expect("load");
        assert_eq!(system.cart.mapper(), 77);
        assert!(
            !system.cart.chr_is_ram(),
            "mapper 77 is CHR-ROM with separate writable CHR-RAM"
        );
        assert_eq!(system.debug_peek(DebugSpace::Ppu, 0x0800), 0);

        assert!(
            system.debug_poke(DebugSpace::Ppu, 0x4800, 0x5A),
            "mirrored alias must reach mapper 77 writable CHR-RAM"
        );
        assert_eq!(system.debug_peek(DebugSpace::Ppu, 0x0800), 0x5A);

        assert!(
            !system.debug_poke(DebugSpace::Ppu, 0x0800, 0x3C),
            "canonical CHR-ROM address stays rejected"
        );
        assert_eq!(system.debug_peek(DebugSpace::Ppu, 0x0800), 0x5A);
    }

    #[cfg(feature = "debug")]
    #[test]
    fn debug_poke_ppu_refuses_write_protected_chr_ram() {
        let mut system = coolboy_submapper8_system();
        assert!(system.debug_poke(DebugSpace::Ppu, 0x0123, 0xA5));
        assert_eq!(system.debug_peek(DebugSpace::Ppu, 0x0123), 0xA5);

        CpuBus::write(&mut system, 0x6000, 0x10);
        assert!(!system.ppu.chr_ram_writable);
        assert!(
            !system.debug_poke(DebugSpace::Ppu, 0x0123, 0x5A),
            "debugger PPU write must report a discarded protected CHR-RAM write"
        );
        assert_eq!(system.debug_peek(DebugSpace::Ppu, 0x0123), 0xA5);
        assert!(
            !system.debug_poke(DebugSpace::Ppu, 0x4123, 0x5A),
            "debugger PPU alias write must report a discarded protected CHR-RAM write"
        );
        assert_eq!(system.debug_peek(DebugSpace::Ppu, 0x0123), 0xA5);

        CpuBus::write(&mut system, 0x6000, 0x00);
        assert!(system.debug_poke(DebugSpace::Ppu, 0x4123, 0x3C));
        assert_eq!(system.debug_peek(DebugSpace::Ppu, 0x0123), 0x3C);
        assert!(system.debug_poke(DebugSpace::Ppu, 0x0123, 0x7E));
        assert_eq!(system.debug_peek(DebugSpace::Ppu, 0x0123), 0x7E);
    }

    #[cfg(feature = "debug")]
    #[test]
    fn debug_poke_cpu_refuses_unaccepted_coolboy_prg_ram_write() {
        let mut rom = crate::cart::tests::synth_banked(268, 512, 0);
        rom[8] = 0x81; // mapper 268, submapper 8
        rom[10] = 0x07; // 8 KiB PRG-RAM
        let mut system = System::from_ines(&rom).expect("load");
        system.ppu.end_warmup();
        system.sync_cartridge();

        // Writable RAM edits are reported as written.
        assert!(system.debug_poke(DebugSpace::Cpu, 0x7000, 0x12));
        assert_eq!(system.debug_peek(DebugSpace::Cpu, 0x7000), 0x12);

        // $A001=0xC0 write-protects PRG-RAM: the debugger must report false
        // and leave the stored byte unchanged.
        CpuBus::write(&mut system, 0xA001, 0xC0);
        assert!(
            !system.debug_poke(DebugSpace::Cpu, 0x7000, 0x5A),
            "protected PRG-RAM debug write must report rejection"
        );
        assert_eq!(system.debug_peek(DebugSpace::Cpu, 0x7000), 0x12);
        // CPU bus writes still reach the same gate unchanged.
        CpuBus::write(&mut system, 0x7000, 0x5A);
        assert_eq!(system.debug_peek(DebugSpace::Cpu, 0x7000), 0x12);

        // Outer-register writes remain accepted while RAM is protected.
        assert!(system.debug_poke(DebugSpace::Cpu, 0x6000, 0x41));
        assert_eq!(system.debug_peek(DebugSpace::Cpu, 0x8000), 16);

        // Lockout rejects outer-register writes and reports that rejection.
        assert!(system.debug_poke(DebugSpace::Cpu, 0x6003, 0x80));
        assert!(!system.debug_poke(DebugSpace::Cpu, 0x6000, 0x00));
        assert_eq!(system.debug_peek(DebugSpace::Cpu, 0x8000), 16);

        // $A001=0x80 re-enables writable PRG-RAM; debug writes succeed again.
        CpuBus::write(&mut system, 0xA001, 0x80);
        assert!(system.debug_poke(DebugSpace::Cpu, 0x7000, 0x5A));
        assert_eq!(system.debug_peek(DebugSpace::Cpu, 0x7000), 0x5A);
    }

    #[cfg(feature = "debug")]
    #[test]
    fn debug_poke_cpu_rejects_6000_on_nes2_mapper1_without_prg_ram() {
        let mut rom = crate::cart::tests::synth_banked(1, 64, 0);
        rom[7] |= 0x08; // NES 2.0 header
        rom[10] = 0x00; // no PRG-RAM declared
        let mut system = System::from_ines(&rom).expect("load");
        assert_eq!(system.cart.mapper(), 1);
        assert!(system.cart.prg_ram().is_empty());
        assert_eq!(system.cart.work_ram(), WorkRam::None);
        let before_6000 = system.debug_peek(DebugSpace::Cpu, 0x6000);
        let before_7000 = system.debug_peek(DebugSpace::Cpu, 0x7000);
        assert!(
            !system.debug_poke(DebugSpace::Cpu, 0x6000, 0x5A),
            "mapper 1 with byte 10 = 0 must reject the debug write"
        );
        assert!(
            !system.debug_poke(DebugSpace::Cpu, 0x7FFF, 0xA5),
            "mapper 1 with byte 10 = 0 must reject the rest of the window"
        );
        assert_eq!(system.debug_peek(DebugSpace::Cpu, 0x6000), before_6000);
        assert_eq!(system.debug_peek(DebugSpace::Cpu, 0x7000), before_7000);

        // The same image declaring 8 KiB PRG-RAM accepts the writes.
        rom[10] = 0x07;
        let mut system = System::from_ines(&rom).expect("load");
        assert!(!system.cart.prg_ram().is_empty());
        assert!(system.debug_poke(DebugSpace::Cpu, 0x6000, 0x5A));
        assert_eq!(system.debug_peek(DebugSpace::Cpu, 0x6000), 0x5A);
        assert!(system.debug_poke(DebugSpace::Cpu, 0x7FFF, 0xA5));
        assert_eq!(system.debug_peek(DebugSpace::Cpu, 0x7FFF), 0xA5);
    }

    #[cfg(feature = "debug")]
    #[test]
    fn debug_poke_cpu_mapper127_register_aliases_match_decode() {
        let rom = crate::cart::tests::synth_banked(127, 128, 128);
        let mut system = System::from_ines(&rom).expect("load");
        assert_eq!(system.cart.mapper(), 127);
        assert!(system.cart.prg_ram().is_empty());

        assert!(
            system.debug_poke(DebugSpace::Cpu, 0x6000, 0x02),
            "handled mapper 127 register alias must be accepted"
        );
        assert_eq!(
            system.debug_peek(DebugSpace::Cpu, 0x8000),
            rom[16 + 2 * 0x2000]
        );
        assert!(system.debug_poke(DebugSpace::Cpu, 0x6050, 0x01));
        assert_eq!(system.cart.nametable_map(), Some([1, 0, 0, 0]));

        assert!(
            !system.debug_poke(DebugSpace::Cpu, 0x6060, 0x03),
            "ignored mapper 127 decoded group must be rejected"
        );
        assert!(!system.debug_poke(DebugSpace::Cpu, 0x6070, 0x03));
        assert_eq!(
            system.debug_peek(DebugSpace::Cpu, 0x8000),
            rom[16 + 2 * 0x2000]
        );
    }

    #[cfg(feature = "debug")]
    #[test]
    fn debug_poke_cpu_accepts_writable_ram_on_generic_mapper() {
        let mut rom = crate::cart::tests::synth_banked(0, 32, 8);
        rom[7] |= 0x08; // NES 2.0 header so byte 10 declares PRG-RAM
        rom[10] = 0x07; // 8 KiB PRG-RAM
        let mut system = System::from_ines(&rom).expect("load");
        assert_eq!(system.cart.mapper(), 0);
        assert!(system.debug_poke(DebugSpace::Cpu, 0x7000, 0x3C));
        assert_eq!(system.debug_peek(DebugSpace::Cpu, 0x7000), 0x3C);
    }

    #[cfg(feature = "debug")]
    #[test]
    fn debug_poke_cpu_rejects_6000_on_generic_board_without_prg_ram() {
        let rom = crate::cart::tests::synth_banked(0, 32, 8);
        let mut system = System::from_ines(&rom).expect("load");
        assert_eq!(system.cart.mapper(), 0);
        assert!(system.cart.prg_ram().is_empty());
        assert_eq!(system.cart.work_ram(), WorkRam::None);
        let before_6000 = system.debug_peek(DebugSpace::Cpu, 0x6000);
        let before_7000 = system.debug_peek(DebugSpace::Cpu, 0x7000);

        assert!(
            !system.debug_poke(DebugSpace::Cpu, 0x6000, 0x5A),
            "NROM without PRG-RAM must report the debug write rejected"
        );
        assert_eq!(system.debug_peek(DebugSpace::Cpu, 0x6000), before_6000);
        assert_eq!(system.debug_peek(DebugSpace::Cpu, 0x7000), before_7000);

        assert!(
            !system.debug_poke(DebugSpace::Cpu, 0x7000, 0xA5),
            "NROM without PRG-RAM must reject writes in the rest of the window"
        );
        assert_eq!(system.debug_peek(DebugSpace::Cpu, 0x7000), before_7000);
    }

    #[cfg(feature = "debug")]
    #[test]
    fn debug_poke_cpu_6000_syncs_chr_ram_write_protect_to_the_ppu() {
        let mut system = coolboy_submapper8_system();
        assert!(system.debug_poke(DebugSpace::Ppu, 0x0123, 0xA5));

        assert!(system.debug_poke(DebugSpace::Cpu, 0x6000, 0x10));
        assert!(
            !system.debug_poke(DebugSpace::Ppu, 0x0123, 0x5A),
            "a debug CPU $6000 write must sync protection before an immediate PPU write"
        );
        assert!(!system.ppu.chr_ram_writable);
        assert_eq!(system.debug_peek(DebugSpace::Ppu, 0x0123), 0xA5);
    }

    #[cfg(feature = "debug")]
    #[test]
    fn debug_poke_cpu_tec9719_lock_applies_to_mapper126() {
        let rom = crate::cart::tests::synth_banked(126, 128, 0);
        let mut system = System::from_ines(&rom).expect("load");
        assert_eq!(system.cart.mapper(), 126);
        assert!(system.debug_poke(DebugSpace::Cpu, 0x6000, 0x41));
        assert!(system.debug_poke(DebugSpace::Cpu, 0x6003, 0x80));
        assert!(
            !system.debug_poke(DebugSpace::Cpu, 0x6000, 0x00),
            "mapper 126 outer register 0 must be locked"
        );
        assert!(
            !system.debug_poke(DebugSpace::Cpu, 0x6003, 0x00),
            "mapper 126 outer register 3 must be locked"
        );
        assert!(
            system.debug_poke(DebugSpace::Cpu, 0x6001, 0x22),
            "locked Tec9719 still accepts index 1"
        );
        assert!(
            system.debug_poke(DebugSpace::Cpu, 0x6002, 0x33),
            "locked Tec9719 still accepts index 2"
        );
    }

    #[cfg(feature = "debug")]
    #[test]
    fn debug_poke_cpu_vrc4_ram_gate() {
        let rom = crate::cart::tests::synth_banked(21, 128, 8);
        let mut system = System::from_ines(&rom).expect("load");
        assert_eq!(system.cart.mapper(), 21);
        assert!(!system.debug_poke(DebugSpace::Cpu, 0x6000, 0x5A));
        CpuBus::write(&mut system, 0x9004, 0x01);
        assert!(system.debug_poke(DebugSpace::Cpu, 0x6000, 0x5A));
        assert_eq!(system.debug_peek(DebugSpace::Cpu, 0x6000), 0x5A);
    }

    #[cfg(feature = "debug")]
    #[test]
    fn debug_poke_cpu_unbacked_vrc2_latch_accepted() {
        let mut rom = crate::cart::tests::synth_banked(22, 64, 8);
        rom[7] |= 0x08;
        rom[10] = 0x00;
        let mut system = System::from_ines(&rom).expect("load");
        assert_eq!(system.cart.mapper(), 22);
        assert!(system.cart.prg_ram().is_empty());
        assert!(system.debug_poke(DebugSpace::Cpu, 0x6000, 0x01));
        assert!(system.debug_poke(DebugSpace::Cpu, 0x6FFF, 0x01));
        assert!(!system.debug_poke(DebugSpace::Cpu, 0x7000, 0x01));
    }

    #[cfg(feature = "debug")]
    #[test]
    fn debug_poke_cpu_ks202_rom_gate() {
        let rom = crate::cart::tests::synth_banked(56, 128, 8);
        let mut system = System::from_ines(&rom).expect("load");
        assert_eq!(system.cart.mapper(), 56);
        assert!(system.debug_poke(DebugSpace::Cpu, 0x6000, 0x5A));
        CpuBus::write(&mut system, 0xE000, 5);
        CpuBus::write(&mut system, 0xF000, 0x04);
        assert!(!system.debug_poke(DebugSpace::Cpu, 0x6000, 0x99));
        CpuBus::write(&mut system, 0xF000, 0x00);
        assert_eq!(system.debug_peek(DebugSpace::Cpu, 0x6000), 0x5A);
        assert!(system.debug_poke(DebugSpace::Cpu, 0x6000, 0x99));
        assert_eq!(system.debug_peek(DebugSpace::Cpu, 0x6000), 0x99);
    }

    #[cfg(feature = "debug")]
    #[test]
    fn debug_poke_cpu_vrc7_wram_gate() {
        let rom = crate::cart::tests::synth_banked(85, 128, 8);
        let mut system = System::from_ines(&rom).expect("load");
        assert_eq!(system.cart.mapper(), 85);
        assert!(!system.debug_poke(DebugSpace::Cpu, 0x6000, 0x5A));
        CpuBus::write(&mut system, 0xE000, 0x80);
        assert!(system.debug_poke(DebugSpace::Cpu, 0x6000, 0x5A));
        assert_eq!(system.debug_peek(DebugSpace::Cpu, 0x6000), 0x5A);
        CpuBus::write(&mut system, 0xE000, 0x00);
        assert!(!system.debug_poke(DebugSpace::Cpu, 0x6000, 0x99));
        assert_eq!(system.debug_peek(DebugSpace::Cpu, 0x6000), 0x5A);
    }

    #[cfg(feature = "debug")]
    #[test]
    fn debug_poke_cpu_mapper170_register_accepted() {
        let rom = crate::cart::tests::synth_banked(170, 64, 8);
        let mut system = System::from_ines(&rom).expect("load");
        assert_eq!(system.cart.mapper(), 170);
        assert!(system.cart.prg_ram().is_empty());
        assert!(!system.debug_poke(DebugSpace::Cpu, 0x6000, 0x01));
        assert!(system.debug_poke(DebugSpace::Cpu, 0x6502, 0x40));
        assert_eq!(system.debug_peek(DebugSpace::Cpu, 0x7777), 0xF7);
        assert!(!system.debug_poke(DebugSpace::Cpu, 0x6503, 0x01));
    }

    #[cfg(feature = "debug")]
    #[test]
    fn debug_poke_cpu_lh32_and_ks7030_decoded_windows() {
        let rom = crate::cart::tests::synth_banked(125, 128, 8);
        let mut system = System::from_ines(&rom).expect("load");
        assert_eq!(system.cart.mapper(), 125);
        assert!(system.debug_poke(DebugSpace::Cpu, 0x6000, 0x02));
        assert!(!system.debug_poke(DebugSpace::Cpu, 0x6001, 0x02));
        assert!(!system.debug_poke(DebugSpace::Cpu, 0x7000, 0x02));

        let rom = crate::cart::tests::synth_banked(347, 128, 8);
        let mut system = System::from_ines(&rom).expect("load");
        assert_eq!(system.cart.mapper(), 347);
        assert!(system.debug_poke(DebugSpace::Cpu, 0x6000, 0x5A));
        assert!(system.debug_poke(DebugSpace::Cpu, 0x6BFF, 0xA5));
        assert_eq!(system.debug_peek(DebugSpace::Cpu, 0x6000), 0x5A);
        assert_eq!(system.debug_peek(DebugSpace::Cpu, 0x6BFF), 0xA5);
        assert!(!system.debug_poke(DebugSpace::Cpu, 0x6C00, 0x5A));
        assert!(!system.debug_poke(DebugSpace::Cpu, 0x7000, 0x5A));
    }

    #[test]
    fn taito80_mirror_register_selects_the_ciram_line() {
        // Taito X1-005 $7EF6 bit 0 selects the CIRAM address line: 0 drives
        // CIRAM A10 from PPU A11 ($2000 == $2400), 1 drives it from PPU A10
        // ($2000 == $2800) (NESdev, Taito X1-005). The register previously
        // selected the opposite variant, so a title that scrolled a
        // $2800-based nametable rendered the empty page.
        let rom = crate::cart::tests::synth_banked(80, 128, 256);
        let mut system = System::from_ines(&rom).expect("load");
        assert_eq!(system.cart.mapper(), 80);
        system.ppu.end_warmup();

        let write_nt = |system: &mut System, addr: u16, value: u8| {
            CpuBus::write(system, 0x2006, (addr >> 8) as u8);
            CpuBus::write(system, 0x2006, (addr & 0xFF) as u8);
            system.ppu.step_dots(3); // the $2006 transfer lands three dots later
            CpuBus::write(system, 0x2007, value);
        };
        let read_nt = |system: &mut System, addr: u16| -> u8 {
            CpuBus::write(system, 0x2006, (addr >> 8) as u8);
            CpuBus::write(system, 0x2006, (addr & 0xFF) as u8);
            system.ppu.step_dots(3); // the $2006 transfer lands three dots later
            let _ = CpuBus::read(system, 0x2007); // start the buffered read
            system.ppu.step_dots(8);
            CpuBus::read(system, 0x2007)
        };

        // bit 0 = 1: A10 selects, so $2000 and $2800 alias; $2400 is separate.
        CpuBus::write(&mut system, 0x7EF6, 0x01);
        write_nt(&mut system, 0x2000, 0x11);
        write_nt(&mut system, 0x2400, 0x22);
        assert_eq!(read_nt(&mut system, 0x2800), 0x11, "$2800 aliases $2000");
        assert_eq!(read_nt(&mut system, 0x2400), 0x22, "$2400 is independent");

        // bit 0 = 0: A11 selects, so $2400 aliases $2000 and $2800 is separate.
        CpuBus::write(&mut system, 0x7EF6, 0x00);
        write_nt(&mut system, 0x2000, 0x33);
        assert_eq!(read_nt(&mut system, 0x2400), 0x33, "$2400 aliases $2000");
        write_nt(&mut system, 0x2800, 0x44);
        assert_eq!(read_nt(&mut system, 0x2800), 0x44);
        assert_ne!(read_nt(&mut system, 0x2000), 0x44, "$2800 is independent");
    }

    #[test]
    fn namco163_nametable_pages_select_ciram_and_chr_rom() {
        // 128 KiB PRG, 128 KiB CHR (128 x 1 KiB banks).
        let prg_len = 128 * 1024;
        let chr_len = 128 * 1024;
        let mut rom = vec![0u8; 16 + prg_len + chr_len];
        rom[0..4].copy_from_slice(b"NES\x1a");
        rom[4] = 8;
        rom[5] = 16;
        rom[6] = 0x30; // mapper 19, horizontal mirroring
        rom[7] = 0x10;
        rom[16..16 + prg_len].fill(0xEA);
        rom[16] = 0x4C;
        rom[17] = 0x00;
        rom[18] = 0x80;
        for (bank, chunk) in rom[16 + prg_len..].chunks_mut(0x400).enumerate() {
            chunk.fill(0x80 | (bank as u8 & 0x7F));
        }
        let mut system = System::from_ines(&rom).expect("load");
        system.ppu.end_warmup();

        let write_nt = |system: &mut System, addr: u16, value: u8| {
            CpuBus::write(system, 0x2006, (addr >> 8) as u8);
            CpuBus::write(system, 0x2006, (addr & 0xFF) as u8);
            system.ppu.step_dots(3); // the $2006 transfer lands three dots later
            CpuBus::write(system, 0x2007, value);
        };
        let read_nt = |system: &mut System, addr: u16| -> u8 {
            CpuBus::write(system, 0x2006, (addr >> 8) as u8);
            CpuBus::write(system, 0x2006, (addr & 0xFF) as u8);
            system.ppu.step_dots(3); // the $2006 transfer lands three dots later
            let _ = CpuBus::read(system, 0x2007); // start the buffered read
            system.ppu.step_dots(8);
            CpuBus::read(system, 0x2007)
        };

        // Power-on follows the header mirroring (horizontal): quadrants 0 and
        // 1 are the same 1 KiB CIRAM page, so $2400 aliases $2000.
        write_nt(&mut system, 0x2000, 0x11);
        assert_eq!(read_nt(&mut system, 0x2000), 0x11);
        write_nt(&mut system, 0x2400, 0x22);
        assert_eq!(read_nt(&mut system, 0x2000), 0x22, "shared page A");
        assert_eq!(read_nt(&mut system, 0x2400), 0x22);

        // $C000-$D800 remap the quadrants: vertical splits page A/B.
        system.cart.cpu_write(0xC000, 0xE0);
        system.cart.cpu_write(0xC800, 0xE1);
        system.cart.cpu_write(0xD000, 0xE0);
        system.cart.cpu_write(0xD800, 0xE1);
        assert_eq!(read_nt(&mut system, 0x2000), 0x22, "page A retained");
        assert_eq!(read_nt(&mut system, 0x2400), 0x00, "page B is separate");

        // A value below $E0 selects a CHR-ROM page; it is read-only.
        system.cart.cpu_write(0xC000, 0x01);
        assert_eq!(read_nt(&mut system, 0x2000), 0x81);
        write_nt(&mut system, 0x2000, 0x77);
        assert_eq!(
            read_nt(&mut system, 0x2000),
            0x81,
            "CHR-ROM page absorbs writes"
        );

        // Back to CIRAM restores the stored byte.
        system.cart.cpu_write(0xC000, 0xE0);
        assert_eq!(read_nt(&mut system, 0x2000), 0x22);
    }

    #[test]
    fn namco163_irq_counter_is_readable_in_the_low_window() {
        // The counter lives at $5000/$5800 inside $4020-$5FFF, which the
        // system must route to the cartridge instead of answering open bus.
        let prg_len = 128 * 1024;
        let chr_len = 128 * 1024;
        let mut rom = vec![0u8; 16 + prg_len + chr_len];
        rom[0..4].copy_from_slice(b"NES\x1a");
        rom[4] = 8;
        rom[5] = 16;
        rom[6] = 0x30;
        rom[7] = 0x10;
        rom[16..16 + prg_len].fill(0xEA);
        rom[16] = 0x4C;
        rom[17] = 0x00;
        rom[18] = 0x80;
        let mut system = System::from_ines(&rom).expect("load");

        // Latch 0, enable, then count CPU cycles.
        system.cart.cpu_write(0x5000, 0x00);
        system.cart.cpu_write(0x5800, 0x80);
        assert_eq!(CpuBus::read(&mut system, 0x5000), 0);
        assert_eq!(CpuBus::read(&mut system, 0x5800) & 0x80, 0x80);
        for _ in 0..0xC0 {
            system.clock();
        }
        let low = CpuBus::read(&mut system, 0x5000);
        assert!(low >= 0xBF, "IRQ counter low byte {low:02X} not counted");

        // Disabling the counter freezes it.
        system.cart.cpu_write(0x5800, 0x00);
        let frozen = CpuBus::read(&mut system, 0x5000);
        for _ in 0..16 {
            system.clock();
        }
        assert_eq!(CpuBus::read(&mut system, 0x5000), frozen);
    }

    #[test]
    fn mmc5_eight_by_sixteen_4k_background_uses_512b() {
        // 64 KiB CHR = 512 x 1 KiB banks filled with 0x80|index.
        let prg_len = 128 * 1024;
        let chr_len = 64 * 1024;
        let mut rom = vec![0u8; 16 + prg_len + chr_len];
        rom[0..4].copy_from_slice(b"NES\x1a");
        rom[4] = 8;
        rom[5] = 8;
        rom[6] = 0x50;
        for (bank, chunk) in rom[16 + prg_len..].chunks_mut(0x400).enumerate() {
            chunk.fill(0x80 | bank as u8);
        }
        let mut system = System::from_ines(&rom).expect("load");
        system.cart.set_ppu_ctrl(0x20); // 8x16 sprites
        system.cart.cpu_write(0x5101, 1); // 4 KiB CHR mode
        system.cart.cpu_write(0x512B, 10); // background 4 KiB bank 10 -> 1 KiB 40
                                           // Both halves of the background use the same 4 KiB page.
        assert_eq!(system.ppu.debug_bg_chr_byte(0x0000), 0x80 | 40);
        assert_eq!(system.ppu.debug_bg_chr_byte(0x1000), 0x80 | 40);
    }

    #[test]
    fn mmc5_extended_attributes_reach_chr_above_256_kib() {
        // 512 KiB CHR (64 x 8 KiB); 4 KiB bank 64 is solid and lives above the
        // 256 KiB reachable by the ExRAM bank bits alone.
        let prg_len = 128 * 1024;
        let chr_len = 512 * 1024;
        let mut rom = vec![0u8; 16 + prg_len + chr_len];
        rom[0..4].copy_from_slice(b"NES\x1a");
        rom[4] = 8;
        rom[5] = 64;
        rom[6] = 0x50; // Mapper 5.
        rom[16..16 + prg_len].fill(0xEA);
        rom[16] = 0x4C;
        rom[17] = 0x00;
        rom[18] = 0x80;
        let vector = 16 + prg_len - 4;
        rom[vector] = 0x00;
        rom[vector + 1] = 0x80;
        let chr = 16 + prg_len;
        rom[chr..chr + chr_len].fill(0x00);
        rom[chr + 64 * 0x1000..chr + 65 * 0x1000].fill(0xFF);

        let mut system = System::from_ines(&rom).expect("load");
        assert_eq!(system.cart.mapper(), 5);

        // Extended-attribute mode: every tile selects bank (attr & $3F) plus
        // the $5130 bits. ExRAM = $40 -> palette 1, low bank bits 0.
        CpuBus::write(&mut system, 0x5104, 1);
        CpuBus::write(&mut system, 0x5105, 0x00);
        CpuBus::write(&mut system, 0x5130, 0x01); // bank bits 6-7 = 1 -> bank 64
        for i in 0..32u16 {
            CpuBus::write(&mut system, 0x5C00 + i, 0x40);
        }
        system.ppu.debug_write_vram(0x2000, 0x00);
        system.ppu.debug_write_vram(0x3F00, 0x0F);
        system.ppu.debug_write_vram(0x3F07, 0x2D);

        system.ppu.ctrl = 0;
        system.ppu.mask = 0x0A;
        system.ppu.v = 0;
        system.ppu.fine_x = 0;
        system.ppu.scanline = 0;
        system.ppu.dot = 0;
        for _ in 0..248 {
            system.ppu.step_dot();
        }
        // Palette 1, colour 3 -> entry 7, fetched from 4 KiB bank 64.
        assert_eq!(system.ppu.debug_pixel(40, 0), system.ppu.debug_palette(7));

        // Clearing $5130 selects bank 0 (all zeros) -> the backdrop shows.
        CpuBus::write(&mut system, 0x5130, 0x00);
        system.ppu.mask = 0x0A;
        system.ppu.v = 0;
        system.ppu.fine_x = 0;
        system.ppu.scanline = 0;
        system.ppu.dot = 0;
        for _ in 0..248 {
            system.ppu.step_dot();
        }
        assert_eq!(system.ppu.debug_pixel(40, 0), system.ppu.debug_palette(0));
    }

    #[test]
    fn mmc5_extended_attributes_select_palette_and_chr_bank() {
        let prg_len = 128 * 1024;
        let chr_len = 64 * 1024;
        let mut rom = vec![0u8; 16 + prg_len + chr_len];
        rom[0..4].copy_from_slice(b"NES\x1a");
        rom[4] = 8;
        rom[5] = 8;
        rom[6] = 0x50; // Mapper 5.
        for byte in &mut rom[16..16 + prg_len] {
            *byte = 0xEA;
        }
        rom[16] = 0x4C;
        rom[17] = 0x00;
        rom[18] = 0x80;
        let vector = 16 + prg_len - 4;
        rom[vector] = 0x00;
        rom[vector + 1] = 0x80;
        // CHR: 4 KiB bank 0 blank, bank 1 solid so the ExRAM bank is visible.
        rom[16 + prg_len..].fill(0x00);
        let bank1 = 16 + prg_len + 0x1000;
        rom[bank1..bank1 + 0x1000].fill(0xFF);

        let mut system = System::from_ines(&rom).expect("load");
        assert_eq!(system.cart.mapper(), 5);

        // Extended-attribute mode; the whole first row selects bank 1 and
        // palette 1.
        CpuBus::write(&mut system, 0x5104, 1);
        CpuBus::write(&mut system, 0x5105, 0);
        for i in 0..32u16 {
            CpuBus::write(&mut system, 0x5C00 + i, 0x41);
        }
        system.ppu.debug_write_vram(0x2000, 0x10);

        system.ppu.ctrl = 0;
        system.ppu.mask = 0x0A;
        system.ppu.v = 0;
        system.ppu.fine_x = 0;
        system.ppu.scanline = 0;
        system.ppu.dot = 0;
        system.ppu.debug_write_vram(0x3F00, 0x0F);
        system.ppu.debug_write_vram(0x3F03, 0x2D);
        system.ppu.debug_write_vram(0x3F07, 0x30);
        for _ in 0..256 {
            system.ppu.step_dot();
        }
        let pixel = system.ppu.debug_pixel(40, 0);
        assert_eq!(pixel, system.ppu.debug_palette(7));
        assert_ne!(pixel, system.ppu.debug_palette(3));
    }

    #[test]
    fn mmc5_exram_nametables_fill_and_chr_map_reach_the_ppu() {
        let prg_len = 128 * 1024;
        let chr_len = 64 * 1024;
        let mut rom = vec![0u8; 16 + prg_len + chr_len];
        rom[0..4].copy_from_slice(b"NES\x1a");
        rom[4] = 8;
        rom[5] = 8;
        rom[6] = 0x50; // Mapper 5.
        for (bank, chunk) in rom[16 + prg_len..].chunks_mut(0x400).enumerate() {
            chunk.fill(0x80 | bank as u8);
        }
        let mut system = System::from_ines(&rom).expect("load");
        assert_eq!(system.cart.mapper(), 5);

        // ExRAM-backed nametable: the CPU fills it in mode 2 (writable), then
        // the PPU sees it in mode 0 (the only modes where ExRAM is a
        // nametable are 0/1).
        CpuBus::write(&mut system, 0x5104, 2);
        CpuBus::write(&mut system, 0x5C00, 0x5A);
        CpuBus::write(&mut system, 0x5104, 0);
        CpuBus::write(&mut system, 0x5105, 0x02);
        assert_eq!(system.ppu.debug_read_vram(0x2000), 0x5A);
        system.ppu.debug_write_vram(0x2000, 0x33);
        CpuBus::write(&mut system, 0x5104, 2);
        assert_eq!(system.cart.cpu_read(0x5C00), 0x33);
        // In mode 2 the same slot reads as all zeros.
        CpuBus::write(&mut system, 0x5105, 0x02);
        assert_eq!(system.ppu.debug_read_vram(0x2000), 0x00);

        // Fill mode: tile bytes return $5106, attributes $5107.
        CpuBus::write(&mut system, 0x5105, 0x03);
        CpuBus::write(&mut system, 0x5106, 0x42);
        CpuBus::write(&mut system, 0x5107, 0x05);
        assert_eq!(system.ppu.debug_read_vram(0x2000), 0x42);
        assert_eq!(system.ppu.debug_read_vram(0x23C0), 0x05);

        // 1 KiB CHR map, updated mid-frame by a register write.
        CpuBus::write(&mut system, 0x5101, 3);
        CpuBus::write(&mut system, 0x5120, 5);
        assert_eq!(system.ppu.debug_chr_byte(0x0000), 0x85);
        CpuBus::write(&mut system, 0x5120, 7);
        assert_eq!(system.ppu.debug_chr_byte(0x0000), 0x87);
    }

    #[test]
    fn waixing195_low_ram_is_cpu_visible() {
        let prg_len = 128 * 1024;
        let chr_len = 64 * 1024;
        let mut rom = vec![0u8; 16 + prg_len + chr_len];
        rom[0..4].copy_from_slice(b"NES\x1a");
        rom[4] = 8;
        rom[5] = 8;
        rom[6] = 0x30; // Mapper 195 low nibble 3.
        rom[7] = 0xC0; // Mapper 195 high nibble 12.
        let mut system = System::from_ines(&rom).expect("load");
        assert_eq!(system.cart.mapper(), 195);
        assert_eq!(system.cart.low_window(), Some((0x5000, 0x5FFF)));
        CpuBus::write(&mut system, 0x5B00, 0xEA);
        assert_eq!(CpuBus::read(&mut system, 0x5B00), 0xEA);
    }

    #[test]
    fn sunsoft4_rom_nametables_reach_the_ppu() {
        let prg_len = 128 * 1024;
        let chr_len = 64 * 1024;
        let mut rom = vec![0u8; 16 + prg_len + chr_len];
        rom[0..4].copy_from_slice(b"NES\x1a");
        rom[4] = 8; // 128 KiB PRG.
        rom[5] = 8; // 64 KiB CHR.
        rom[6] = 0x40; // Mapper 68 low nibble.
        rom[7] = 0x40; // Mapper 68 high nibble.
        for (bank, chunk) in rom[16 + prg_len..].chunks_mut(0x400).enumerate() {
            chunk.fill(bank as u8);
        }
        let mut system = System::from_ines(&rom).expect("load");
        assert_eq!(system.cart.mapper(), 68);
        assert!(system.cart.has_rom_nametables());

        system.cart.cpu_write(0xC000, 3);
        system.cart.cpu_write(0xD000, 5);
        system.cart.cpu_write(0xE000, 0x10); // ROM nametables, vertical.
        system.sync_cartridge();
        assert_eq!(system.ppu.debug_read_vram(0x2000), 3);
        assert_eq!(system.ppu.debug_read_vram(0x2400), 5);

        system.cart.cpu_write(0xE000, 0x11); // Horizontal.
        system.sync_cartridge();
        assert_eq!(system.ppu.debug_read_vram(0x2400), 3);
        assert_eq!(system.ppu.debug_read_vram(0x2800), 5);
    }

    #[test]
    fn mmc2_chr_banks_reach_the_ppu() {
        let prg_len = 8 * 16 * 1024;
        let chr_len = 8 * 8 * 1024;
        let mut rom = vec![0u8; 16 + prg_len + chr_len];
        rom[0..4].copy_from_slice(b"NES\x1a");
        rom[4] = 8; // 128 KiB PRG.
        rom[5] = 8; // 64 KiB CHR.
        rom[6] = 9 << 4; // Mapper 9.
        let mut system = System::from_ines(&rom).expect("load");
        assert_eq!(system.cart.mapper(), 9);
        assert!(system.ppu.has_mmc2_chr());
        assert_eq!(system.ppu.mmc2_banks(), Some([0, 0, 0, 0]));

        system.cart.cpu_write(0xB000, 3);
        system.cart.cpu_write(0xD000, 9);
        system.sync_cartridge();
        assert_eq!(system.ppu.mmc2_banks(), Some([3, 0, 9, 0]));
    }

    #[test]
    fn header_tv_system_selects_timing() {
        use crate::clock::Timing;
        // NES 2.0 byte 12: 0 = NTSC, 1 = PAL, 3 = Dendy.
        let mut rom = vec![0u8; 16 + 16 * 1024 + 8 * 1024];
        rom[0..4].copy_from_slice(b"NES\x1a");
        rom[4] = 1;
        rom[5] = 1;
        rom[7] = 0x08; // NES 2.0
        rom[12] = 0;
        assert_eq!(
            System::from_ines(&rom).expect("load").timing(),
            Timing::NTSC
        );
        rom[12] = 1;
        assert_eq!(System::from_ines(&rom).expect("load").timing(), Timing::PAL);
        rom[12] = 3;
        assert_eq!(
            System::from_ines(&rom).expect("load").timing(),
            Timing::DENDY
        );

        // Legacy iNES: byte 9 bit 0 marks PAL.
        rom[7] = 0;
        rom[9] = 1;
        assert_eq!(System::from_ines(&rom).expect("load").timing(), Timing::PAL);
        rom[9] = 0;
        assert_eq!(
            System::from_ines(&rom).expect("load").timing(),
            Timing::NTSC
        );
    }

    #[test]
    fn explicit_timing_applies_at_construction_not_after() {
        use crate::clock::Timing;
        // The header declares NTSC; the constructor's timing must win, and the
        // PPU must start at that timing's pre-render phase.
        let mut rom = vec![0u8; 16 + 16 * 1024 + 8 * 1024];
        rom[0..4].copy_from_slice(b"NES\x1a");
        rom[4] = 1;
        rom[5] = 1;
        rom[7] = 0x08;
        rom[12] = 0;
        for timing in [Timing::NTSC, Timing::PAL, Timing::DENDY] {
            let system = System::from_ines_timed(&rom, timing).expect("load");
            assert_eq!(system.timing(), timing);
            // The PPU was built with this timing, so its line count and dot
            // clock are the requested region's from power-on.
            assert_eq!(system.ppu.timing, timing);
            assert_eq!(system.ppu.timing.scanlines, timing.scanlines);
            assert_eq!(system.ppu.timing.cpu_divider, timing.cpu_divider);
        }

        let traced =
            System::from_ines_traced_timed(&rom, Timing::PAL, Box::new(Vec::new())).expect("load");
        assert_eq!(traced.timing(), Timing::PAL);
        assert_eq!(traced.ppu.timing, Timing::PAL);
    }

    #[test]
    fn phase_stepping_is_ntsc_only() {
        use crate::clock::Region;
        // The switch may request the experiment on any region, but only NTSC
        // may take it: PAL and Dendy keep the split model byte-identical to
        // `main` (the 35 PAL ledger regressions came from ignoring this).
        assert!(phase_stepping_gate(Region::Ntsc, true));
        assert!(!phase_stepping_gate(Region::Pal, true));
        assert!(!phase_stepping_gate(Region::Dendy, true));
        assert!(!phase_stepping_gate(Region::Ntsc, false));
        assert!(!phase_stepping_gate(Region::Pal, false));
        assert!(!phase_stepping_gate(Region::Dendy, false));
    }

    #[test]
    fn region_selects_timing_geometry() {
        use crate::clock::{Region, Timing};
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../test-roms");
        let path = root.join("nestest.nes");
        if !path.exists() {
            eprintln!("skipping: test-roms/nestest.nes missing");
            return;
        }
        let rom = fs::read(path).expect("rom");
        let mut system = System::from_ines(&rom).expect("load");
        assert_eq!(system.timing(), Timing::NTSC);
        assert_eq!(system.ppu.timing.scanlines, 262);

        system.set_region(Region::Pal);
        assert_eq!(system.timing(), Timing::PAL);
        assert_eq!(system.ppu.timing.scanlines, 312);
        assert_eq!(system.ppu.timing.dots_per_line, 341);
        assert!((system.timing().frame_rate() - 50.007).abs() < 0.01);

        system.set_region(Region::Dendy);
        assert_eq!(system.timing(), Timing::DENDY);
        assert_eq!(system.ppu.timing.scanlines, 312);
        assert_eq!(system.timing().cpu_hz(), 1_773_447);

        system.set_region(Region::Ntsc);
        assert_eq!(system.ppu.timing.scanlines, 262);
    }

    #[test]
    fn zapper_register_reports_trigger_and_light() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../test-roms");
        let path = root.join("nestest.nes");
        if !path.exists() {
            eprintln!("skipping: test-roms/nestest.nes missing");
            return;
        }
        let rom = fs::read(path).expect("rom");
        let mut system = System::from_ines(&rom).expect("load");

        system.set_port_device(1, PortDevice::Zapper);
        system.set_zapper(1, 100, 100, false);
        let released = CpuBus::read(&mut system, 0x4017);
        assert_eq!(
            released & 0x18,
            0x18,
            "released trigger and no light leave both bits high"
        );

        system.set_zapper(1, 100, 100, true);
        let pulled = CpuBus::read(&mut system, 0x4017);
        assert_eq!(pulled & 0x10, 0x00, "pulled trigger pulls bit 4 low");
        assert_eq!(pulled & 0x08, 0x08, "no light sensed leaves bit 3 high");

        // Switching the port back to a gamepad restores the shift register.
        system.set_port_device(1, PortDevice::Gamepad);
        system.set_controller(1, 0x01);
        CpuBus::write(&mut system, 0x4016, 1);
        CpuBus::write(&mut system, 0x4016, 0);
        let pad = CpuBus::read(&mut system, 0x4017);
        assert_eq!(pad & 0x01, 0x01, "gamepad serial bit is read from the port");
    }

    fn strobe(system: &mut System) {
        CpuBus::write(system, 0x4016, 1);
        CpuBus::write(system, 0x4016, 0);
    }

    #[test]
    fn paddle_reports_inverted_msb_first_and_fire() {
        let rom = synthetic_nrom(0);
        let mut system = System::from_ines(&rom).expect("load");
        system.set_port_device(1, PortDevice::Paddle);
        system.set_paddle(1, 0x12, true);
        strobe(&mut system);

        let mut bits = Vec::new();
        for _ in 0..8 {
            let value = CpuBus::read(&mut system, 0x4017);
            bits.push((value >> 4) & 1);
            assert_eq!((value >> 3) & 1, 1, "fire is reported on bit 3");
        }
        // 0x12 = 0001_0010, MSB-first and inverted.
        assert_eq!(bits, vec![1, 1, 1, 0, 1, 1, 0, 1]);
    }

    fn read_mouse_report(system: &mut System, register: u16) -> [u8; 4] {
        let mut report = [0u8; 4];
        for byte in &mut report {
            for _ in 0..8 {
                *byte = (*byte << 1) | (CpuBus::read(system, register) & 1);
            }
        }
        report
    }

    #[cfg(feature = "save-states")]
    #[test]
    fn state_magic_is_current() {
        let system = System::from_ines(&synthetic_nrom(0)).expect("load");
        let state = system.save_state().expect("state");
        assert_eq!(&state[..8], b"UNKOST25");
        let mut restored = System::from_ines(&synthetic_nrom(0)).expect("load");
        restored.load_state(&state).expect("restore");
    }

    #[cfg(feature = "save-states")]
    #[test]
    fn load_state_accepts_legacy_unkost24_magic_and_restores_state() {
        let rom = synthetic_nrom(0);
        let mut source = System::from_ines(&rom).expect("source");
        source.ram[0x0123] = 0xA5;
        source.ram[0x0456] = 0x5A;
        let current = source.save_state().expect("state");
        assert_eq!(&current[..8], b"UNKOST25");
        let mut legacy = current.clone();
        legacy[..8].copy_from_slice(b"UNKOST24");

        let mut restored = System::from_ines(&rom).expect("restored");
        assert_ne!(restored.ram[0x0123], 0xA5);
        restored
            .load_state(&legacy)
            .expect("UNKOST24 state must load");
        assert_eq!(restored.ram[0x0123], 0xA5);
        assert_eq!(restored.ram[0x0456], 0x5A);
        // Re-saving a legacy load writes the current magic with the same
        // payload.
        assert_eq!(restored.save_state().expect("resave"), current);
    }

    #[cfg(feature = "save-states")]
    #[test]
    fn load_state_accepts_base_era_headerless_fds_fingerprint() {
        fn fnv1a(disk: &[u8], bios: &[u8]) -> u64 {
            let mut hash = 0xcbf2_9ce4_8422_2325u64;
            for &byte in disk.iter().chain(bios) {
                hash ^= u64::from(byte);
                hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
            }
            hash
        }

        let bios = vec![0xEAu8; 0x2000];
        let headerless = vec![0u8; 65_500];
        let mut raw = System::from_fds(&headerless, &bios).expect("raw fds");
        let canonical = raw.save_disk_image();
        let base_era_fingerprint = fnv1a(&headerless, &bios);

        let mut source = System::from_fds(&canonical, &bios).expect("canonical fds");
        source.ram[0x0123] = 0xA5;
        let mut state = source.save_state().expect("state");
        state[8..16].copy_from_slice(&base_era_fingerprint.to_le_bytes());

        let mut target = System::from_fds(&canonical, &bios).expect("canonical target");
        target
            .load_state(&state)
            .expect("base-era headerless FDS state must load");
        assert_eq!(target.ram[0x0123], 0xA5);

        let canonical_state = target.save_state().expect("canonical state");
        let mut resumed = System::from_fds(&canonical, &bios).expect("resumed");
        resumed
            .load_state(&canonical_state)
            .expect("new canonical checkpoint must load");
        assert_eq!(resumed.ram[0x0123], 0xA5);

        let mut other = System::from_fds(&vec![0x55u8; 65_500], &bios).expect("other fds");
        let err = other
            .load_state(&state)
            .expect_err("different FDS disk must still be rejected");
        assert!(err.contains("different ROM"), "err: {err}");
    }

    #[cfg(feature = "save-states")]
    #[test]
    fn load_state_accepts_fds_state_across_headerless_and_canonical_construction() {
        let bios = vec![0xEAu8; 0x2000];
        let headerless = vec![0u8; 65_500];
        let mut raw = System::from_fds(&headerless, &bios).expect("raw fds");
        let canonical = raw.save_disk_image();
        let mut source = System::from_fds(&canonical, &bios).expect("canonical fds");
        source.ram[0x0123] = 0xA5;
        let state = source.save_state().expect("state");

        let mut direct = System::from_fds(&headerless, &bios).expect("direct fds");
        direct
            .load_state(&state)
            .expect("state saved by canonical FDS image must load on headerless system");
        assert_eq!(direct.ram[0x0123], 0xA5);

        let mut other = System::from_fds(&vec![0x55u8; 65_500], &bios).expect("other fds");
        let err = other
            .load_state(&state)
            .expect_err("different FDS disk must be rejected");
        assert!(err.contains("different ROM"), "err: {err}");
    }

    #[cfg(feature = "save-states")]
    #[test]
    fn load_state_rejects_unknown_magic_and_leaves_live_system_unchanged() {
        let rom = synthetic_nrom(0);
        let mut source = System::from_ines(&rom).expect("source");
        source.ram[0x0123] = 0xA5;
        let current = source.save_state().expect("state");

        for magic in [b"UNKOST23", b"UNKOST22", b"NOTASTAT"] {
            let mut bad = current.clone();
            bad[..8].copy_from_slice(magic);
            let mut target = System::from_ines(&rom).expect("target");
            target.ram[0x0123] = 0x3C;
            let err = target
                .load_state(&bad)
                .expect_err("unknown magic must be rejected");
            assert!(err.contains("bad magic/version"), "magic {magic:?}: {err}");
            assert_eq!(
                target.ram[0x0123], 0x3C,
                "failed load must leave live state unchanged"
            );
        }
    }

    #[cfg(feature = "save-states")]
    #[test]
    fn load_state_rejects_wrong_fingerprint_and_malformed_states_without_touching_live_state() {
        let rom = synthetic_nrom(0);
        let mut source = System::from_ines(&rom).expect("source");
        source.ram[0x0123] = 0xA5;
        let current = source.save_state().expect("state");

        // A valid state from a different ROM image is refused by fingerprint.
        let other = System::from_ines(&synthetic_nrom(0x55)).expect("other");
        let foreign = other.save_state().expect("foreign state");
        let mut target = System::from_ines(&rom).expect("target");
        target.ram[0x0123] = 0x3C;
        let err = target
            .load_state(&foreign)
            .expect_err("foreign state must be rejected");
        assert!(err.contains("different ROM"), "err: {err}");
        assert_eq!(target.ram[0x0123], 0x3C);

        // Same fingerprint but truncated mapper or SystemState payloads.
        let cart_len = u32::from_le_bytes(current[16..20].try_into().expect("cart len")) as usize;
        let cart_end = 20 + cart_len;
        for malformed in [current[..20].to_vec(), current[..cart_end].to_vec()] {
            let err = target
                .load_state(&malformed)
                .expect_err("malformed state must be rejected");
            assert!(!err.is_empty());
            assert_eq!(
                target.ram[0x0123], 0x3C,
                "failed load must leave live state unchanged"
            );
        }
    }

    #[cfg(feature = "save-states")]
    fn legacy_unkost24_coolboy_state(current: &[u8]) -> Vec<u8> {
        assert_eq!(&current[..8], b"UNKOST25");
        let cart_len = u32::from_le_bytes(current[16..20].try_into().expect("cart len")) as usize;
        let cart_end = 20 + cart_len;
        let mapper_len =
            u32::from_le_bytes(current[20..24].try_into().expect("mapper len")) as usize;
        assert_eq!(mapper_len + 4, cart_len);
        assert!(mapper_len >= 2, "Coolboy payload carries the A001 flags");
        let mut legacy = Vec::with_capacity(current.len() - 2);
        legacy.extend_from_slice(&current[..16]);
        legacy.extend_from_slice(&((cart_len - 2) as u32).to_le_bytes());
        legacy.extend_from_slice(&((mapper_len - 2) as u32).to_le_bytes());
        legacy.extend_from_slice(&current[24..cart_end - 2]);
        legacy.extend_from_slice(&current[cart_end..]);
        legacy[..8].copy_from_slice(b"UNKOST24");
        legacy
    }

    #[cfg(feature = "save-states")]
    #[test]
    fn load_state_accepts_legacy_unkost24_coolboy_state_with_prg_ram_defaults() {
        let mut rom = crate::cart::tests::synth_banked(268, 512, 0);
        rom[10] = 0x07; // 8 KiB PRG-RAM
        let mut source = System::from_ines(&rom).expect("source");
        source.cart.cpu_write(0x6FF7, 0x12);
        source.cart.cpu_write(0x6000, 0x41);
        assert_eq!(source.cart.cpu_read(0x8000), 16);
        // Save with PRG-RAM disabled and write-protected so the dropped
        // UNKOST24 flag bytes are not the legacy defaults.
        source.cart.cpu_write(0xA001, 0xC0);
        let current = source.save_state().expect("state");
        let legacy = legacy_unkost24_coolboy_state(&current);

        let mut target = System::from_ines(&rom).expect("target");
        target.cart.cpu_write(0x6FF7, 0x77);
        target
            .load_state(&legacy)
            .expect("legacy Coolboy state must load");
        assert_eq!(target.cart.cpu_read(0x8000), 16);
        assert_eq!(target.cart.cpu_read(0x6FF7), 0x12);
        target.cart.cpu_write(0x6FF7, 0x34);
        assert_eq!(
            target.cart.cpu_read(0x6FF7),
            0x34,
            "legacy Coolboy states restore PRG-RAM enabled and writable"
        );
    }

    #[cfg(feature = "save-states")]
    #[test]
    fn load_state_rejects_truncated_unkost25_coolboy_flags_without_touching_live_state() {
        let mut rom = crate::cart::tests::synth_banked(268, 512, 0);
        rom[10] = 0x07; // 8 KiB PRG-RAM
        let mut source = System::from_ines(&rom).expect("source");
        source.cart.cpu_write(0x6FF7, 0x12);
        source.cart.cpu_write(0x6000, 0x41);
        assert_eq!(source.cart.cpu_read(0x8000), 16);
        source.cart.cpu_write(0xA001, 0xC0);
        let current = source.save_state().expect("state");
        // Apply the legacy Coolboy layout transformation but keep the
        // UNKOST25 magic: a trimmed UNKOST25 payload is not a UNKOST24 state.
        let mut trimmed = legacy_unkost24_coolboy_state(&current);
        trimmed[..8].copy_from_slice(b"UNKOST25");

        let mut target = System::from_ines(&rom).expect("target");
        target.ram[0x0123] = 0x3C;
        target.cart.cpu_write(0x6FF7, 0x77);
        target.cart.cpu_write(0x6000, 0x40);
        assert_eq!(target.cart.cpu_read(0x8000), 0);
        let err = target
            .load_state(&trimmed)
            .expect_err("trimmed UNKOST25 Coolboy flags must be rejected");
        assert!(!err.is_empty());
        assert_eq!(
            target.ram[0x0123], 0x3C,
            "failed load must leave live system RAM unchanged"
        );
        assert_eq!(
            target.cart.cpu_read(0x8000),
            0,
            "failed load must not replace live mapper state"
        );
        assert_eq!(
            target.cart.cpu_read(0x6FF7),
            0x77,
            "failed load must not replace live PRG-RAM"
        );
        target.cart.cpu_write(0x6FF7, 0x88);
        assert_eq!(
            target.cart.cpu_read(0x6FF7),
            0x88,
            "live PRG-RAM must stay writable after a rejected load"
        );
    }

    #[cfg(feature = "save-states")]
    #[test]
    fn load_state_decode_failure_leaves_live_cartridge_unchanged() {
        let mut rom = crate::cart::tests::synth_banked(268, 512, 0);
        rom[8] = 0x81; // mapper 268, submapper 8
        rom[11] = 0x0C; // 256 KiB CHR-RAM

        let mut source = System::from_ines(&rom).expect("source");
        source.cart.ppu_write(0x0000, 0x11);
        source.cart.cpu_write(0x6000, 0x10); // write-protect CHR-RAM
        assert!(!source.cart.chr_ram_writable());
        let saved = source.save_state().expect("save");
        let cart_len = u32::from_le_bytes(saved[16..20].try_into().expect("cart len")) as usize;
        let cart_end = 20 + cart_len;
        assert!(saved.len() > cart_end, "state has a SystemState payload");
        let truncated = &saved[..cart_end];

        let mut target = System::from_ines(&rom).expect("target");
        target.cart.ppu_write(0x0000, 0xA5);
        assert!(target.cart.chr_ram_writable());
        assert_eq!(target.cart.ppu_read(0x0000), 0xA5);

        let err = target
            .load_state(truncated)
            .expect_err("truncated SystemState payload must fail");
        assert!(!err.is_empty());
        assert!(
            target.cart.chr_ram_writable(),
            "failed decode must not commit the saved mapper state"
        );
        assert_eq!(
            target.cart.ppu_read(0x0000),
            0xA5,
            "failed decode must not replace the live cartridge CHR-RAM"
        );
    }

    #[test]
    fn mouse_report_is_msb_first_with_sign_magnitude_motion() {
        let mut system = System::from_ines(&synthetic_nrom(0)).expect("load");
        system.set_port_device(1, PortDevice::Mouse);
        system.set_mouse(1, 100, 50, true, false);
        strobe(&mut system);
        let report = read_mouse_report(&mut system, 0x4017);
        assert_eq!(report[0], 0x00, "first byte is the zero signature");
        assert_eq!(
            report[1], 0x41,
            "left button on bit 6, low sensitivity, 0001 signature"
        );
        assert_eq!(report[2], 0x32, "50 mickeys up");
        assert_eq!(report[3], 0x64, "100 mickeys right");
        for _ in 0..8 {
            assert_eq!(
                CpuBus::read(&mut system, 0x4017) & 1,
                1,
                "after the fourth byte the line stays high"
            );
        }

        // Negative motion sets the sign bit; a zero displacement repeats the
        // last sign rather than reporting a phantom direction change.
        system.set_mouse(1, -10, -5, false, true);
        strobe(&mut system);
        let report = read_mouse_report(&mut system, 0x4017);
        assert_eq!(report[1], 0x81, "right button on bit 7");
        assert_eq!(report[2], 0x85, "5 mickeys down");
        assert_eq!(report[3], 0x8A, "10 mickeys left");

        system.set_mouse(1, 0, 0, false, false);
        strobe(&mut system);
        let report = read_mouse_report(&mut system, 0x4017);
        assert_eq!(report[2], 0x80, "zero motion repeats the down sign");
        assert_eq!(report[3], 0x80, "zero motion repeats the left sign");
    }

    #[test]
    fn mouse_sensitivity_cycles_and_scales_motion() {
        let mut system = System::from_ines(&synthetic_nrom(0)).expect("load");
        system.set_port_device(0, PortDevice::Mouse);

        // A read while the latch is high advances low -> medium.
        CpuBus::write(&mut system, 0x4016, 1);
        CpuBus::read(&mut system, 0x4016);
        CpuBus::write(&mut system, 0x4016, 0);
        system.set_mouse(0, 8, 0, false, false);
        strobe(&mut system);
        let report = read_mouse_report(&mut system, 0x4016);
        assert_eq!((report[1] >> 4) & 3, 1, "medium sensitivity");
        assert_eq!(report[3] & 0x7F, 21, "raw 8 maps to 21 on medium");

        // A second clock selects high sensitivity (raw 8 maps to 28).
        CpuBus::write(&mut system, 0x4016, 1);
        CpuBus::read(&mut system, 0x4016);
        CpuBus::write(&mut system, 0x4016, 0);
        system.set_mouse(0, 8, 0, false, false);
        strobe(&mut system);
        let report = read_mouse_report(&mut system, 0x4016);
        assert_eq!((report[1] >> 4) & 3, 2, "high sensitivity");
        assert_eq!(report[3] & 0x7F, 28, "raw 8 maps to 28 on high");
    }

    #[test]
    fn rts_dummy_fetch_clears_the_ppu_write_latch() {
        // Mirrors `cpu_exec_space_ppuio`: an RTS fetched from the $2001 open
        // bus must read the next opcode byte at $2002, which clears the PPU
        // write latch. Without that read the following $2006 write becomes the
        // low half of the address and PPUDATA reads $2411 instead of $2400.
        const PROGRAM: [u8; 70] = [
            0xA9, 0x24, 0x8D, 0x06, 0x20, // LDA #$24 ; STA $2006
            0xA9, 0x00, 0x8D, 0x06, 0x20, // LDA #$00 ; STA $2006 -> v=$2400
            0xA9, 0x55, 0x8D, 0x07, 0x20, // LDA #$55 ; STA $2007 -> $2400=$55
            0xA9, 0x24, 0x8D, 0x06, 0x20, // LDA #$24 ; STA $2006 (high half)
            0xA9, 0x11, 0x8D, 0x06, 0x20, // LDA #$11 ; STA $2006 -> v=$2411
            0xA9, 0xAA, 0x8D, 0x07, 0x20, // LDA #$AA ; STA $2007 -> $2411=$AA
            0xA9, 0x24, 0x8D, 0x06, 0x20, // LDA #$24 ; STA $2006 -> v=$2400
            0xA9, 0x00, 0x8D, 0x06, 0x20, // LDA #$00 ; STA $2006
            0xA9, 0x24, 0x8D, 0x06, 0x20, // LDA #$24 ; STA $2006 (leaves w=1)
            0xA9, 0x60, 0x8D, 0x03, 0x20, // LDA #$60 ; STA $2003 -> open bus RTS
            0x20, 0x01, 0x20, // JSR $2001, which executes the RTS
            0xA9, 0x11, 0x8D, 0x06, 0x20, // LDA #$11 ; STA $2006
            0xAD, 0x07, 0x20, // LDA $2007 (buffered byte)
            0xAD, 0x07, 0x20, // LDA $2007 -> $2400
            0x8D, 0x00, 0x03, // STA $0300
            0x4C, 0x43, 0x80, // JMP $8043
        ];
        let run = |dummy_fetch: bool| {
            let mut program = PROGRAM;
            if !dummy_fetch {
                program[50..53].copy_from_slice(&[0xEA; 3]);
            }
            let mut rom = synthetic_nrom(0);
            rom[16..16 + program.len()].copy_from_slice(&program);
            let mut system = System::from_ines(&rom).expect("load");
            for _ in 0..4 {
                system.run_frame();
            }
            system.read_ram(0x0300)
        };
        assert_eq!(
            run(true),
            0x55,
            "the RTS dummy read at $2002 must clear the write latch"
        );
        assert_eq!(
            run(false),
            0xAA,
            "skipping the dummy read leaves the latch set and reads $2411"
        );
    }

    #[test]
    fn subor_keyboard_scans_nibbles_and_resets() {
        let mut system = System::from_ines(&synthetic_nrom(0)).expect("load");
        system.set_port_device(1, PortDevice::SuborKeyboard);
        let mut rows = [0u8; 13];
        rows[0] = 0b0000_0101; // lower-nibble keys 0 and 2
        system.set_subor_keyboard(rows);

        system.write(0x4016, 0x04); // enabled, lower nibble
        assert_eq!((system.read(0x4017) >> 1) & 0x0F, 0b1010);

        // A 1 -> 0 transition on bit 1 advances to the next row.
        system.write(0x4016, 0x06);
        system.write(0x4016, 0x04);
        assert_eq!((system.read(0x4017) >> 1) & 0x0F, 0b1111, "row 1 empty");

        // Bit 0 resets the row counter.
        system.write(0x4016, 0x05);
        assert_eq!((system.read(0x4017) >> 1) & 0x0F, 0b1010);
    }

    #[test]
    fn family_trainer_uses_the_power_pad_matrix() {
        let rom = synthetic_nrom(0);
        let mut system = System::from_ines(&rom).expect("load");
        system.set_port_device(1, PortDevice::FamilyTrainer);
        system.set_power_pad(1, 0b0000_1001);
        strobe(&mut system);
        let lows: Vec<u8> = (0..8)
            .map(|_| (CpuBus::read(&mut system, 0x4017) >> 3) & 1)
            .collect();
        assert_eq!(lows, vec![0, 1, 0, 0, 0, 0, 0, 0]);
        strobe(&mut system);
        let highs: Vec<u8> = (0..8)
            .map(|_| (CpuBus::read(&mut system, 0x4017) >> 4) & 1)
            .collect();
        assert_eq!(highs, vec![1, 0, 0, 0, 1, 1, 1, 1]);
    }

    #[test]
    fn power_pad_serial_order_matches_the_documented_layout() {
        let rom = synthetic_nrom(0);
        let mut system = System::from_ines(&rom).expect("load");
        system.set_port_device(1, PortDevice::PowerPad);
        // Buttons 1 and 4 (bit 0 and bit 3 of the mat mask).
        system.set_power_pad(1, 0b0000_1001);
        strobe(&mut system);

        let lows: Vec<u8> = (0..8)
            .map(|_| (CpuBus::read(&mut system, 0x4017) >> 3) & 1)
            .collect();
        // Low register order: buttons 2, 1, 5, 9, 6, 10, 11, 7.
        assert_eq!(lows, vec![0, 1, 0, 0, 0, 0, 0, 0]);

        strobe(&mut system);
        let highs: Vec<u8> = (0..8)
            .map(|_| (CpuBus::read(&mut system, 0x4017) >> 4) & 1)
            .collect();
        // High register order: buttons 4, 3, 12, 8, then four 1s.
        assert_eq!(highs, vec![1, 0, 0, 0, 1, 1, 1, 1]);
    }

    #[test]
    fn four_score_chain_carries_four_players_and_a_signature() {
        let rom = synthetic_nrom(0);
        let mut system = System::from_ines(&rom).expect("load");
        system.set_port_device(0, PortDevice::FourScore);
        system.set_port_device(1, PortDevice::FourScore);
        system.set_controller(0, 0b0000_0001); // P1 A
        system.set_controller(1, 0b0000_0010); // P2 B
        system.set_controller(2, 0b0000_0100); // P3 Select
        system.set_controller(3, 0b0000_1000); // P4 Start
        strobe(&mut system);

        let p1: Vec<u8> = (0..24)
            .map(|_| CpuBus::read(&mut system, 0x4016) & 1)
            .collect();
        let p2: Vec<u8> = (0..24)
            .map(|_| CpuBus::read(&mut system, 0x4017) & 1)
            .collect();
        assert_eq!(&p1[..8], &[1, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(&p1[8..16], &[0, 0, 1, 0, 0, 0, 0, 0]);
        assert_eq!(&p2[..8], &[0, 1, 0, 0, 0, 0, 0, 0]);
        assert_eq!(&p2[8..16], &[0, 0, 0, 1, 0, 0, 0, 0]);
        // Adapter signatures: 0x08 on $4016, 0x04 on $4017 (LSB-first; the
        // shifted-in 1s take another eight reads to reach the serial output).
        assert_eq!(&p1[16..24], &[0, 0, 0, 1, 0, 0, 0, 0]);
        assert_eq!(&p2[16..24], &[0, 0, 1, 0, 0, 0, 0, 0]);
    }

    #[test]
    fn family_keyboard_scans_rows_and_column_halves() {
        let rom = synthetic_nrom(0);
        let mut system = System::from_ines(&rom).expect("load");
        system.set_port_device(1, PortDevice::FamilyKeyboard);
        let mut keys = [0u8; 9];
        keys[0] = 0b0000_0001; // row 0, half 0, first key
        keys[1] = 0b0001_0000; // row 1, half 1, first key
        system.set_family_keyboard(keys);

        // Enable with clock low: row 0, half 0.
        CpuBus::write(&mut system, 0x4016, 0x04);
        let value = CpuBus::read(&mut system, 0x4017);
        assert_eq!((value >> 1) & 0x0F, 0b1110, "one key reads low");

        // Clock high selects row 1; column bit selects the other half.
        CpuBus::write(&mut system, 0x4016, 0x06);
        CpuBus::write(&mut system, 0x4016, 0x07);
        let value = CpuBus::read(&mut system, 0x4017);
        assert_eq!((value >> 1) & 0x0F, 0b1110);

        // Disabled matrix reads all four lines high.
        CpuBus::write(&mut system, 0x4016, 0x00);
        let value = CpuBus::read(&mut system, 0x4017);
        assert_eq!((value >> 1) & 0x0F, 0x0F);
    }

    #[cfg(feature = "save-states")]
    #[test]
    fn peripheral_state_round_trips_through_save_states() {
        let rom = synthetic_nrom(0);
        let mut system = System::from_ines(&rom).expect("load");
        system.set_port_device(0, PortDevice::FourScore);
        system.set_port_device(1, PortDevice::FamilyKeyboard);
        system.set_paddle(0, 200, true);
        system.set_power_pad(0, 0x0F0);
        system.set_family_keyboard([0xAA; 9]);
        system.set_controller(3, 0x42);
        let saved = system.save_state().expect("save");
        let mut other = System::from_ines(&rom).expect("load");
        other.load_state(&saved).expect("load");
        assert_eq!(saved, other.save_state().expect("re-save"));
    }

    fn eye_after_field(write_value: u8) -> Option<StereoEye> {
        let mut rom = synthetic_nrom(0);
        // LDA #value ; STA $4016 ; JMP $8000
        rom[16..24].copy_from_slice(&[0xA9, write_value, 0x8D, 0x16, 0x40, 0x4C, 0x00, 0x80]);
        let mut system = System::from_ines(&rom).expect("load");
        system.set_famicom_3d_glasses(true);
        // The first call reports the power-on field without executing. The
        // program then selects OUT1 during field 0, so field 1 carries the
        // requested eye.
        system.run_frame();
        system.run_frame();
        system.run_frame();
        system.stereo_eye()
    }

    #[test]
    fn famicom_3d_glasses_select_the_field_from_4016_bit_1() {
        // OUT1 selects the field: bit 1 = 0 is left, 1 is right, sampled at
        // the frame boundary. OUT0 stays available for the pad strobe.
        assert_eq!(eye_after_field(0), Some(StereoEye::Left));
        assert_eq!(eye_after_field(2), Some(StereoEye::Right));

        let rom = synthetic_nrom(0);
        let mut system = System::from_ines(&rom).expect("load");
        assert_eq!(system.stereo_eye(), None);
        assert!(!system.famicom_3d_glasses());
        system.set_famicom_3d_glasses(true);
        assert!(system.famicom_3d_glasses());
        assert_eq!(system.stereo_eye(), Some(StereoEye::Left));
        system.set_famicom_3d_glasses(false);
        assert_eq!(system.stereo_eye(), None);
    }

    #[cfg(feature = "save-states")]
    #[test]
    fn stereo_glasses_state_round_trips_through_save_states() {
        let mut rom = synthetic_nrom(0);
        rom[16..24].copy_from_slice(&[0xA9, 0x02, 0x8D, 0x16, 0x40, 0x4C, 0x00, 0x80]);
        let mut system = System::from_ines(&rom).expect("load");
        system.set_famicom_3d_glasses(true);
        system.run_frame();
        system.run_frame();
        system.run_frame();
        assert_eq!(system.stereo_eye(), Some(StereoEye::Right));

        let saved = system.save_state().expect("save");
        let mut other = System::from_ines(&rom).expect("load");
        other.load_state(&saved).expect("load");
        assert!(other.famicom_3d_glasses());
        assert_eq!(other.stereo_eye(), Some(StereoEye::Right));
        assert_eq!(saved, other.save_state().expect("re-save"));
    }

    #[test]
    fn vs_input_reports_coins_service_and_dips() {
        let rom = synthetic_vs(32);
        let mut system = System::from_ines(&rom).expect("load");
        assert_eq!(system.read(0x4016) & 0xFE, 0);
        assert_eq!(system.read(0x4017) & 0xFE, 0);

        // DIP1=1, DIP3=1, DIP6=1, DIP8=1; secondary CPU and service on.
        system.set_vs_input(true, 0b1010_0101, false);
        assert_eq!(system.read(0x4016) & 0xFE, 0x8C);
        assert_eq!(system.read(0x4017) & 0xFE, 0xA4);

        // The default harness wires both acceptors to $4016 bit 5; the second
        // slot is separately wired as bit 6.
        system.insert_vs_coin(0);
        assert_eq!(system.read(0x4016) & 0xFE, 0xAC);
        system.insert_vs_coin(1);
        assert_eq!(system.read(0x4016) & 0xFE, 0xEC);
    }

    #[test]
    fn vs_coin_contact_expires_after_four_frames() {
        let rom = synthetic_vs(32);
        let mut system = System::from_ines(&rom).expect("load");
        // The power-on presentation frame runs no CPU cycles.
        system.run_frame();
        system.insert_vs_coin(0);
        assert_ne!(system.read(0x4016) & 0x20, 0);
        for _ in 0..4 {
            system.run_frame();
        }
        assert_eq!(system.read(0x4016) & 0x60, 0);
    }

    #[test]
    fn vs_coin_counter_latches_open_bus_bit_zero() {
        let rom = synthetic_vs(32);
        let mut system = System::from_ines(&rom).expect("load");
        // Reading internal RAM puts a known value on the open bus.
        system.write(0x0010, 1);
        assert_eq!(system.read(0x0010), 1);
        assert_eq!(system.read(0x4020), 1, "undriven port keeps open bus");
        assert!(system.vs_coin_latch);
        system.write(0x0010, 0);
        assert_eq!(system.read(0x0010), 0);
        assert_eq!(system.read(0x4020), 0);
        assert!(!system.vs_coin_latch);

        // A write sets the counter latch; reset clears it.
        system.write(0x5FFF, 1);
        assert!(system.vs_coin_latch);
        system.reset();
        assert!(!system.vs_coin_latch);
    }

    #[cfg(feature = "save-states")]
    #[test]
    fn vs_input_and_coin_latch_round_trip_in_the_state() {
        let rom = synthetic_vs(32);
        let mut system = System::from_ines(&rom).expect("load");
        system.set_vs_input(true, 0x5A, false);
        system.insert_vs_coin(1);
        system.write(0x4020, 1);
        let state = system.save_state().expect("save");

        let mut restored = System::from_ines(&rom).expect("load");
        restored.load_state(&state).expect("restore");
        assert_eq!(restored.vs_input, system.vs_input);
        assert!(restored.vs_coin_latch);
        assert_eq!(restored.vs_coin_frames, 4);
    }

    #[test]
    fn vs_nes2_header_selects_the_rgb_ppu_model() {
        let mut rom = synthetic_nrom(0);
        rom[7] = (rom[7] & 0xFC) | 0x09; // NES 2.0, VS. System
        rom[13] = 9; // 2C05-02
        let system = System::from_ines(&rom).expect("load");
        assert_eq!(system.ppu.ppu_model(), PpuModel::Ppu2C05B);

        rom[7] = (rom[7] & 0xFC) | 0x0A; // NES 2.0, PlayChoice-10
        let pc10 = System::from_ines(&rom).expect("load");
        assert_eq!(pc10.ppu.ppu_model(), PpuModel::Ppu2C03);

        // An unmarked iNES mapper-99 board is still a Vs. System and defaults
        // to the common 2C03 RGB PPU (no PRG/CHR hash table is available).
        let vs99 = System::from_ines(&synthetic_vs(32)).expect("load");
        assert!(vs99.is_vs_system());
        assert_eq!(vs99.ppu.ppu_model(), PpuModel::Ppu2C03);
    }

    #[test]
    fn frame_rate_tracks_the_configured_region() {
        let mut system = System::from_ines(&synthetic_nrom(0)).expect("load");
        assert!((system.frame_rate() - 60.0988).abs() < 0.01);
        system.set_region(crate::Region::Pal);
        assert!((system.frame_rate() - 50.007).abs() < 0.01);
        system.set_region(crate::Region::Dendy);
        assert!((system.frame_rate() - 50.007).abs() < 0.01);
    }

    #[test]
    fn vs_system_type_nibble_is_exposed() {
        let mut rom = synthetic_vs(48);
        rom[7] = (rom[7] & 0xF0) | 0x08 | 0x01;
        rom[13] = 0x10; // DualSystem, 2C03
        let system = System::from_ines(&rom).expect("load");
        assert_eq!(system.vs_system_type(), crate::VsSystemType::DualSystem);

        rom[13] = 0x29; // Raid on Bungeling Bay protection, 2C05B
        let system = System::from_ines(&rom).expect("load");
        assert_eq!(
            system.vs_system_type(),
            crate::VsSystemType::RaidOnBungelingBay
        );
        assert_eq!(system.ppu.ppu_model(), PpuModel::Ppu2C05B);

        rom[13] = 0x70; // reserved nibble
        let system = System::from_ines(&rom).expect("load");
        assert_eq!(system.vs_system_type(), crate::VsSystemType::Unknown(7));
    }

    #[test]
    fn vs_marked_nrom_boards_get_cabinet_input() {
        let mut rom = synthetic_nrom(0);
        rom[7] = (rom[7] & 0xFC) | 0x01; // iNES console type: Vs. System
        let mut system = System::from_ines(&rom).expect("load");
        assert!(system.is_vs_system());
        assert_eq!(system.cart.mapper(), 0);
        system.set_vs_input(false, 0x01, true);
        assert_eq!(system.read(0x4016) & 0x08, 0x08, "DIP 1 on a Vs. NROM");
    }

    #[test]
    fn bandai_188_microphone_reaches_the_cpu_bus() {
        let prg_len = 256 * 1024;
        let mut rom = vec![0xFFu8; 16 + prg_len];
        rom[0..4].copy_from_slice(b"NES\x1a");
        rom[4] = 16;
        rom[5] = 0;
        rom[6] = 0xC0; // mapper 188 low nibble
        rom[7] = 0xB0;
        let mut system = System::from_ines(&rom).expect("load");
        system.set_controller(0, 0x01); // A
        system.set_bandai_microphone(true);
        // A pressed -> bit 0 low, B released -> bit 1 high, ADC active low.
        assert_eq!(CpuBus::read(&mut system, 0x6000) & 0x07, 0b010);
        system.set_controller(0, 0x02); // B
        system.set_bandai_microphone(false);
        assert_eq!(CpuBus::read(&mut system, 0x6000) & 0x07, 0b101);
    }

    #[cfg(feature = "save-states")]
    #[test]
    fn bandai_188_microphone_round_trips_through_a_save_state() {
        let prg_len = 256 * 1024;
        let mut rom = vec![0xFFu8; 16 + prg_len];
        rom[0..4].copy_from_slice(b"NES\x1a");
        rom[4] = 16;
        rom[5] = 0;
        rom[6] = 0xC0;
        rom[7] = 0xB0;
        let mut system = System::from_ines(&rom).expect("load");
        system.set_controller(0, 0x01);
        system.set_bandai_microphone(true);
        let saved = system.save_state().expect("save");
        let mut other = System::from_ines(&rom).expect("load");
        other.load_state(&saved).expect("load");
        assert_eq!(
            CpuBus::read(&mut other, 0x6000) & 0x07,
            0b010,
            "A and the microphone survive the state"
        );
    }

    #[test]
    fn frame_cycle_accounting_holds_over_a_long_run() {
        let rom = synthetic_nrom(0);
        let mut system = System::from_ines(&rom).expect("load");
        // The first call reports the power-on frame without executing.
        system.run_frame();
        let start = system.cpu.cycles;
        let frames = 600u32;
        for _ in 0..frames {
            system.run_frame();
        }
        let elapsed = system.cpu.cycles - start;
        // This ROM never enables rendering, so it has no odd-frame dot skip:
        // every frame is 341 x 262 dots, and the CPU runs one cycle per three
        // dots. The total is fixed even though each frame ends on an
        // instruction boundary. A drift here means the PPU/CPU divider is
        // losing or gaining cycles.
        let expected = f64::from(frames) * (341.0 * 262.0 / 3.0);
        let error = (elapsed as f64 - expected).abs();
        assert!(
            error < 8.0,
            "cycle accounting drifted by {error}: {elapsed} vs {expected}"
        );
    }

    #[test]
    fn cpu_cycle_ppu_dot_phase_split_is_two_before_the_bus_access_and_one_after() {
        // CHARACTERISATION ONLY: this pins the current stepper, it is not a
        // hardware claim. Every CPU cycle advances the PPU twice before the
        // bus access (begin_cycle) and once after it (end_cycle). Stage B
        // replaces this per-access split with a cumulative dot model; when it
        // does, this test must fail and be rewritten with the new intended
        // split, not quietly relaxed.
        let mut system = System::from_ines(&synthetic_nrom(0)).expect("load");
        let start_cycle = system.cycle_count;
        // In phase-locked mode the bus access is at the cycle-start dot and the
        // whole cycle lands after it, so the 2/1 split pin does not apply; the
        // 0/3 pin at the end of this test covers that mode instead.
        for cycle in 1..=4u64 {
            if system.phase_locked {
                break;
            }
            let dot_before = system.ppu.dot;
            let scanline_before = system.ppu.scanline;

            system.begin_cycle(None, None);

            assert_eq!(
                system.cycle_count,
                start_cycle + cycle,
                "begin_cycle must account for exactly one CPU cycle"
            );
            assert_eq!(
                system.ppu.dot,
                dot_before + 2,
                "cycle {cycle}: the bus access must land two PPU dots into the CPU cycle"
            );
            assert_eq!(
                system.ppu.scanline, scanline_before,
                "cycle {cycle}: the first four cycles must not cross a scanline"
            );

            system.end_cycle();

            assert_eq!(
                system.ppu.dot,
                dot_before + 3,
                "cycle {cycle}: end_cycle must deliver the remaining PPU dot"
            );
            assert_eq!(
                system.ppu.scanline, scanline_before,
                "cycle {cycle}: the completed cycle must still be on the same line"
            );
        }

        // The same pin for the opt-in phase-locked schedule: the bus access
        // sees the cycle-start dot (zero dots before it) and the whole cycle's
        // three dots are delivered afterwards. The cumulative model is pinned
        // separately by the schedule arithmetic in advance_scheduled_cycle.
        let mut locked = System::from_ines(&synthetic_nrom(0)).expect("load");
        locked.ppu.end_warmup();
        locked.ppu.scanline = 100;
        locked.ppu.dot = 100;
        locked.phase_locked = true;
        // The process environment may select the ownership model; this pin is
        // about the phase-locked schedule itself, so clear it explicitly.
        locked.ownership = false;
        // This pin characterises the measured (origin-zero) cumulative model;
        // the origin lever is covered by its own test below.
        locked.phase_origin = 0;
        locked.phase_cycles = locked.cycle_count;
        locked.phase_dots = locked.cycle_count * 3;
        locked.end_dots = 0;
        locked.phase_cycle_pending = false;
        let mut previous_dot = locked.ppu.dot;
        for cycle in 1..=4u64 {
            let start = previous_dot;
            let scanline_before = locked.ppu.scanline;
            locked.begin_cycle(None, None);
            assert_eq!(
                locked.ppu.dot, start,
                "cycle {cycle}: phase-locked bus access must see the cycle-start dot"
            );
            assert_eq!(
                locked.end_dots, 0,
                "cycle {cycle}: no dots before the access"
            );
            assert!(locked.phase_cycle_pending);
            locked.end_cycle();
            previous_dot += 3;
            assert_eq!(
                locked.ppu.dot, previous_dot,
                "cycle {cycle}: the whole cycle is delivered after the access"
            );
            assert_eq!(
                locked.ppu.scanline, scanline_before,
                "cycle {cycle}: the completed cycle must still be on the same line"
            );
            assert_eq!(
                locked.phase_schedule(),
                (locked.cycle_count, locked.cycle_count * 3),
                "cycle {cycle}: cumulative dot schedule"
            );
        }
    }

    /// The origin shift is the whole-cycle residual the dot-phase comparison
    /// reports. Behind the switch it must move the cumulative schedule by
    /// exactly that many CPU cycles and change nothing else about the model.
    #[test]
    fn phase_origin_shift_moves_the_schedule_by_whole_cpu_cycles() {
        let mut delivered = Vec::new();
        for origin in [-1, 0] {
            let mut locked = System::from_ines(&synthetic_nrom(0)).expect("load");
            locked.ppu.end_warmup();
            locked.ppu.scanline = 100;
            locked.ppu.dot = 100;
            locked.phase_locked = true;
            locked.ownership = false;
            locked.end_dots = 0;
            locked.phase_cycle_pending = false;
            locked.phase_origin = origin;
            locked.phase_cycles = 0;
            locked.phase_dots = scheduled_dots(0, origin, locked.timing);
            for _ in 0..4u64 {
                locked.begin_cycle(None, None);
                locked.end_cycle();
            }
            let (cycles, dots) = locked.phase_schedule();
            assert_eq!(cycles, 4);
            // The cumulative relation is floor((c + origin) * 3), clamped at
            // zero: the switch expresses the whole-cycle residual, not a dot.
            assert_eq!(
                dots,
                scheduled_dots(4, origin, locked.timing),
                "origin {origin}: cumulative dots follow floor((c + origin) * 3)"
            );
            delivered.push(dots);
        }
        // A one-cycle lag moves the whole schedule by three NTSC dots: the
        // first cycle delivers nothing and the rest deliver three each.
        assert_eq!(delivered, vec![9, 12]);
    }

    #[test]
    fn phase_origin_parsing_defaults_to_zero() {
        assert_eq!(parse_phase_origin(None), 0);
        assert_eq!(parse_phase_origin(Some("")), 0);
        assert_eq!(parse_phase_origin(Some("junk")), 0);
        assert_eq!(parse_phase_origin(Some("0")), 0);
        assert_eq!(parse_phase_origin(Some("-1")), -1);
        // Only a PPU lag is representable: a lead would re-origin the first
        // frame the event logs align on, so a positive value means zero.
        assert_eq!(parse_phase_origin(Some("+1")), 0);
        assert_eq!(parse_phase_origin(Some("7")), 0);
        // The lever only expresses a whole-cycle residual; anything larger is
        // a dot change in disguise and is clamped.
        assert_eq!(parse_phase_origin(Some("-9")), -2);
    }

    #[test]
    fn ares_timeline_is_ntsc_only() {
        use crate::clock::Region;
        // The timeline's event dots and odd-frame parity are RP2C02
        // calibrations. PAL and Dendy must keep the split stepper even when the
        // environment requests the ares timeline.
        assert!(ares_timeline_gate(Region::Ntsc, true));
        assert!(!ares_timeline_gate(Region::Pal, true));
        assert!(!ares_timeline_gate(Region::Dendy, true));
        assert!(!ares_timeline_gate(Region::Ntsc, false));
        assert!(!ares_timeline_gate(Region::Pal, false));
        assert!(!ares_timeline_gate(Region::Dendy, false));
    }

    #[test]
    fn ares_timeline_fixes_its_origin_and_ignores_the_lever() {
        // The ares timeline is not a tunable residual: it always uses the
        // measured access origin, whatever UNKO_PPU_ORIGIN_SHIFT would say.
        assert_eq!(timeline_origin(true, true, 0), ARES_ACCESS_ORIGIN);
        assert_eq!(timeline_origin(true, true, -2), ARES_ACCESS_ORIGIN);
        // The phase-locked experiment keeps its diagnostic lever, and the
        // split model ignores it entirely.
        assert_eq!(timeline_origin(false, true, -1), -1);
        assert_eq!(timeline_origin(false, true, 0), 0);
        assert_eq!(timeline_origin(false, false, -2), 0);
        // The measured ares residual is one whole CPU cycle of PPU lag; if it
        // ever changes, the baseline report must change with it.
        assert_eq!(ARES_ACCESS_ORIGIN, -1);
    }

    #[test]
    fn ares_timeline_consumes_a_rational_number_of_dots_per_cpu_cycle() {
        // One master timeline: the cumulative schedule is exact for each
        // region's clock dividers, and a cycle's share is the difference of
        // consecutive targets. NTSC and Dendy are exactly three dots per CPU
        // cycle; PAL repeats 3,3,3,3,4 (16 / 5).
        let per_cycle = |timing: Timing| {
            (1..=8u64)
                .map(|cycle| {
                    scheduled_dots(cycle, 0, timing) - scheduled_dots(cycle - 1, 0, timing)
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(per_cycle(Timing::NTSC), vec![3; 8]);
        assert_eq!(per_cycle(Timing::DENDY), vec![3; 8]);
        assert_eq!(
            per_cycle(Timing::PAL),
            vec![3, 3, 3, 3, 4, 3, 3, 3],
            "PAL's 16/5 ratio must stay exact over a multi-cycle window"
        );
        // At the ares origin the first cycle delivers no dots: the access sees
        // the boundary left by the previous cycle, exactly as ares' PPU does.
        assert_eq!(scheduled_dots(1, ARES_ACCESS_ORIGIN, Timing::NTSC), 0);
        assert_eq!(scheduled_dots(2, ARES_ACCESS_ORIGIN, Timing::NTSC), 3);
        assert_eq!(scheduled_dots(4, ARES_ACCESS_ORIGIN, Timing::NTSC), 9);
    }

    #[test]
    fn ares_timeline_bus_access_sits_on_the_ares_tick() {
        // The access in cycle n runs before that cycle's dots, so it observes
        // floor((n - 1 + origin) * 3). With the ares origin that is the dots
        // delivered by cycle n-1: ares executes dot D before the CPU access at
        // the same master tick.
        let mut system = System::from_ines(&synthetic_nrom(0)).expect("load");
        system.ppu.end_warmup();
        system.ppu.scanline = 100;
        system.ppu.dot = 100;
        system.phase_locked = true;
        system.ppu.phase_locked = true;
        system.ownership = false;
        system.ares_timeline = true;
        system.phase_origin = ARES_ACCESS_ORIGIN;
        system.phase_cycles = system.cycle_count;
        system.phase_dots = scheduled_dots(system.cycle_count, ARES_ACCESS_ORIGIN, system.timing);
        system.end_dots = 0;
        system.phase_cycle_pending = false;

        for cycle in 1..=6u64 {
            let dot_before = system.ppu.dot;
            system.begin_cycle(None, None);
            assert_eq!(
                system.ppu.dot, dot_before,
                "cycle {cycle}: the whole cycle lands after the bus access"
            );
            let (_, dots) = system.phase_schedule();
            assert_eq!(
                dots,
                scheduled_dots(system.cycle_count - 1, ARES_ACCESS_ORIGIN, system.timing),
                "cycle {cycle}: the access must see the previous cycle's dots"
            );
            system.end_cycle();
            assert_eq!(system.ppu.dot, dot_before + 3, "cycle {cycle}: three dots");
            assert_eq!(
                system.phase_schedule(),
                (
                    system.cycle_count,
                    scheduled_dots(system.cycle_count, ARES_ACCESS_ORIGIN, system.timing)
                ),
                "cycle {cycle}: cumulative target after the access"
            );
        }
    }

    /// A mapper-99 image whose PRG/RAM/stack area loops forever.
    fn synthetic_vs(prg_kib: usize) -> Vec<u8> {
        let prg_len = prg_kib * 1024;
        let mut rom = vec![0u8; 16 + prg_len + 8 * 1024];
        rom[0..4].copy_from_slice(b"NES\x1a");
        rom[4] = (prg_len / (16 * 1024)) as u8;
        rom[5] = 1;
        rom[6] = 0x30;
        rom[7] = 0x60;
        for byte in &mut rom[16..16 + prg_len] {
            *byte = 0xEA;
        }
        rom[16] = 0x4C;
        rom[17] = 0x00;
        rom[18] = 0x80;
        let vector = 16 + prg_len - 4;
        rom[vector] = 0x00;
        rom[vector + 1] = 0x80;
        rom
    }

    fn synthetic_nrom(seed: u8) -> Vec<u8> {
        let prg_len = 16 * 1024;
        let mut rom = vec![0u8; 16 + prg_len + 8 * 1024];
        rom[0..4].copy_from_slice(b"NES\x1a");
        rom[4] = 1;
        rom[5] = 1;
        for byte in &mut rom[16..16 + prg_len] {
            *byte = 0xEA;
        }
        rom[16] = 0x4C;
        rom[17] = 0x00;
        rom[18] = 0x80;
        let vector = 16 + prg_len - 4;
        rom[vector] = 0x00;
        rom[vector + 1] = 0x80;
        rom[16 + prg_len] = seed;
        rom
    }

    #[cfg(feature = "save-states")]
    #[test]
    fn save_state_restores_the_exact_frame_and_machine_state() {
        let rom = synthetic_nrom(0);
        let mut system = System::from_ines(&rom).expect("load");
        for _ in 0..30 {
            system.run_frame();
        }
        let saved = system.save_state().expect("save");
        for _ in 0..10 {
            system.run_frame();
        }
        let resumed_frame = system.video().to_vec();
        let resumed_audio = system.audio().to_vec();
        system.load_state(&saved).expect("load");
        let round_trip = system.save_state().expect("re-save");
        assert_eq!(saved, round_trip, "state did not round-trip byte-exactly");
        for _ in 0..10 {
            system.run_frame();
        }
        assert_eq!(system.video(), resumed_frame);
        assert_eq!(system.audio(), resumed_audio);
        assert!(system.load_state(b"not a state").is_err());
        let other = System::from_ines(&synthetic_nrom(0x55)).expect("other");
        assert!(other.save_state().is_ok());
        assert!(system
            .load_state(&other.save_state().expect("other state"))
            .is_err());
    }

    #[cfg(feature = "save-states")]
    #[test]
    fn save_state_preserves_the_presented_frame() {
        let rom = synthetic_nrom(0);
        let mut system = System::from_ines(&rom).expect("load");
        system.ppu.set_index_recording(true);
        for _ in 0..30 {
            system.run_frame();
        }
        let presented = system.video().to_vec();
        let presented_indices = system.ppu.video_indices().to_vec();
        assert_eq!(presented.len(), 256 * 240 * 4);
        assert_eq!(presented_indices.len(), 256 * 240);

        // Move the live buffer away from the latched frame the way a CPU
        // instruction crossing the frame boundary does: write a new backdrop
        // colour and compose a few pixels of the next frame. `video()` must
        // still report the completed frame.
        system.ppu.write_register(6, 0x3F);
        system.ppu.write_register(6, 0x00);
        system.ppu.step_dots(3);
        system.ppu.write_register(7, 0x30);
        // Re-writing PPUMASK refreshes the RGB palette cache, then the dots
        // compose the new backdrop colour into the live buffer.
        system.ppu.write_register(1, 0x00);
        system.ppu.step_dots(20);

        let saved = system.save_state().expect("save");
        eprintln!("state size: {} bytes", saved.len());
        let mut restored = System::from_ines(&rom).expect("fresh system");
        restored.load_state(&saved).expect("restore");
        assert_eq!(
            restored.video(),
            presented.as_slice(),
            "restore returned the live frame instead of the presented one"
        );
        assert_eq!(
            restored.ppu.video_indices(),
            presented_indices.as_slice(),
            "restore returned the live indices instead of the presented ones"
        );
    }

    #[cfg(feature = "save-states")]
    fn banked_rom(mapper: u16) -> Vec<u8> {
        let prg_len = 256 * 1024;
        let chr_len = 128 * 1024;
        let mut rom = vec![0u8; 16 + prg_len + chr_len];
        rom[0..4].copy_from_slice(b"NES\x1a");
        rom[4] = (prg_len / 16 / 1024) as u8;
        rom[5] = (chr_len / 8 / 1024) as u8;
        rom[6] = ((mapper as u8 & 0x0F) << 4) | 0x01;
        rom[7] = (mapper as u8 & 0xF0) | 0x08;
        rom[8] = ((mapper >> 8) as u8) & 0x0F;
        for (index, byte) in rom[16..16 + prg_len].iter_mut().enumerate() {
            *byte = (index & 0xFF) as u8;
        }
        for (index, byte) in rom[16 + prg_len..].iter_mut().enumerate() {
            *byte = (index & 0x7F) as u8;
        }
        let vector = 16 + prg_len - 4;
        rom[vector] = 0x00;
        rom[vector + 1] = 0x80;
        rom
    }

    #[cfg(feature = "save-states")]
    #[test]
    fn state_round_trips_common_mappers() {
        for mapper in [0u16, 1, 4, 5, 19, 24, 69, 405, 547, 594] {
            let rom = banked_rom(mapper);
            let Ok(mut system) = System::from_ines(&rom) else {
                continue;
            };
            if let Ok(saved) = system.save_state() {
                for _ in 0..2 {
                    system.run_frame();
                }
                system
                    .load_state(&saved)
                    .unwrap_or_else(|err| panic!("mapper {mapper} load error: {err}"));
                assert_eq!(
                    saved,
                    system.save_state().expect("resave"),
                    "mapper {mapper}"
                );
            }
        }
    }

    /// A mapper-N image whose PRG is a `JMP $8000` loop with a valid reset
    /// vector, so the reset sequence settles without side effects. CHR is
    /// 8 KiB of ROM, which keeps MMC1's SNROM PRG-RAM gate out of the way.
    fn synthetic_mapper(mapper: u8, prg_kib: usize) -> Vec<u8> {
        let prg_len = prg_kib * 1024;
        let mut rom = vec![0u8; 16 + prg_len + 8 * 1024];
        rom[0..4].copy_from_slice(b"NES\x1a");
        rom[4] = (prg_len / (16 * 1024)) as u8;
        rom[5] = 1;
        rom[6] = mapper << 4;
        rom[7] = mapper & 0xF0;
        for byte in &mut rom[16..16 + prg_len] {
            *byte = 0xEA;
        }
        rom[16] = 0x4C;
        rom[17] = 0x00;
        rom[18] = 0x80;
        let vector = 16 + prg_len - 4;
        rom[vector] = 0x00;
        rom[vector + 1] = 0x80;
        rom
    }

    /// Like [`synthetic_mapper`] but with a NES 2.0 header whose byte 10
    /// declares the cartridge PRG-RAM size.
    fn synthetic_nes2_mapper(mapper: u8, prg_kib: usize, byte10: u8) -> Vec<u8> {
        let mut rom = synthetic_mapper(mapper, prg_kib);
        rom[7] |= 0x08; // NES 2.0
        rom[10] = byte10;
        rom
    }

    #[test]
    fn ram_write_sets_open_bus_latch_for_empty_prg_ram_window() {
        // NROM has no PRG RAM, so $6000-$7FFF floats to the CPU open bus.
        let mut system = System::from_ines(&synthetic_nrom(0)).expect("load");
        system.write(0x0042, 0xAB);
        assert_eq!(
            system.read(0x6000),
            0xAB,
            "a $6000 read with no PRG RAM must return the latched byte"
        );
    }

    #[test]
    fn taito80_window_ram_reaches_the_cpu_bus() {
        // Mapper 80 keeps its 128-byte RAM in a private field and exposes no
        // `prg_ram()`, so the window previously never reached the mapper.
        let mut system = System::from_ines(&synthetic_mapper(80, 128)).expect("load");
        // Taito X1-005 enables the window RAM only when $A3 is written to $7EF8.
        system.write(0x7EF8, 0xA3);
        system.write(0x7F00, 0x5A);
        // Latch a different byte so a passing read cannot be the open bus.
        system.write(0x0000, 0x33);
        assert_eq!(
            system.read(0x7F00),
            0x5A,
            "Taito80's 128-byte window RAM must drive $7F00"
        );
    }

    #[test]
    fn work_ram_none_keeps_the_window_on_open_bus() {
        // NROM reports `WorkRam::None`, so the additive routing must be a
        // no-op: $6000 still floats to the last byte on the CPU bus.
        let mut system = System::from_ines(&synthetic_nrom(0)).expect("load");
        system.write(0x0000, 0xAB);
        assert_eq!(
            system.read(0x6000),
            0xAB,
            "a WorkRam::None board must still return the open-bus latch"
        );
    }

    #[test]
    fn taito80_window_ram_reaches_dma_reads() {
        // Same dead window as the CPU path: mapper 80 keeps its RAM in a
        // private field, so `dma_read` must route through the mapper too.
        let mut system = System::from_ines(&synthetic_mapper(80, 128)).expect("load");
        system.write(0x7EF8, 0xA3);
        system.write(0x7F00, 0x5A);
        // Latch a different byte so a passing read cannot be the open bus.
        system.write(0x0000, 0x33);
        assert_eq!(
            system.dma_read(0x7F00),
            0x5A,
            "Taito80's window RAM must also drive DMA reads of $7F00"
        );
    }

    #[test]
    fn work_ram_none_keeps_the_dma_window_on_open_bus() {
        // NROM reports `WorkRam::None`, so the DMA routing must stay a no-op
        // and `$6000` still floats to the last byte on the CPU bus.
        let mut system = System::from_ines(&synthetic_nrom(0)).expect("load");
        system.write(0x0000, 0xAB);
        assert_eq!(
            system.dma_read(0x6000),
            0xAB,
            "a WorkRam::None board must still return the open-bus latch on DMA reads"
        );
    }

    #[test]
    fn cartridge_write_sets_open_bus_latch() {
        let mut system = System::from_ines(&synthetic_nrom(0)).expect("load");
        // NROM ignores writes to $8000, but the CPU bus still latches the byte.
        system.write(0x8000, 0x5C);
        assert_eq!(
            system.read(0x6000),
            0x5C,
            "a cartridge write must update the open-bus latch"
        );
    }

    #[test]
    fn a_driven_read_updates_open_bus_latch() {
        // MMC1 exposes 8 KiB of PRG RAM, so $6000 is driven by the cartridge.
        let mut system = System::from_ines(&synthetic_mapper(1, 32)).expect("load");
        system.write(0x6000, 0x77); // PRG RAM[0] = 0x77
        system.write(0x0042, 0x11); // latch is now 0x11, PRG RAM untouched
        assert_eq!(system.read(0x6000), 0x77, "PRG RAM drives $6000");
        assert_eq!(
            system.open_bus, 0x77,
            "a driven read must latch the byte it drove"
        );
    }

    #[test]
    fn sequential_reads_leave_last_byte_on_the_bus() {
        let mut system = System::from_ines(&synthetic_nrom(0)).expect("load");
        let rom_byte = system.read(0x8000);
        // The synthetic image starts $8000 with a JMP, but the test only
        // requires that the next floating read returns whatever it just read.
        assert_eq!(
            system.read(0x6000),
            rom_byte,
            "$6000 must float to the last byte read"
        );
    }

    #[test]
    fn prg_ram_window_returns_ram_not_open_bus() {
        let mut system = System::from_ines(&synthetic_mapper(1, 32)).expect("load");
        system.write(0x6000, 0x33); // PRG RAM[0]
        system.write(0x0042, 0xAB); // open-bus latch is now 0xAB
        assert_eq!(
            system.read(0x6000),
            0x33,
            "PRG RAM contents must win over the open-bus latch"
        );
    }

    #[test]
    fn mmc1_without_prg_ram_reads_zero_not_the_open_bus() {
        // Guerrilla War (Europe/USA) header: mapper 1, NES 2.0, byte 10 = 0.
        // ares' hvc-sxrom `readPRG` returns `0x00` when `programRAM` is
        // absent, so the window must not echo the byte the game just wrote.
        let mut system = System::from_ines(&synthetic_nes2_mapper(1, 128, 0x00)).expect("load");
        system.write(0x6000, 0x60);
        assert_eq!(
            system.read(0x6000),
            0x00,
            "MMC1 without PRG RAM drives 0x00, not the written byte"
        );
        assert_eq!(
            system.dma_read(0x6000),
            0x00,
            "the DMA path must agree with the CPU read path"
        );
    }

    #[test]
    fn mmc1_with_prg_ram_still_round_trips() {
        // NES 2.0 byte 10 = 0x70 declares 8 KiB battery PRG-RAM.
        let mut system = System::from_ines(&synthetic_nes2_mapper(1, 128, 0x70)).expect("load");
        system.write(0x6000, 0x60);
        // Clobber the open-bus latch so a passing read cannot be the latch.
        assert_eq!(system.read(0x8000), 0x4C, "JMP opcode from synthetic PRG");
        assert_eq!(
            system.read(0x6000),
            0x60,
            "declared PRG RAM must still win over the open bus"
        );
    }

    #[test]
    fn ppu_register_write_sets_open_bus_latch() {
        let mut system = System::from_ines(&synthetic_nrom(0)).expect("load");
        system.write(0x2000, 0x3C);
        assert_eq!(
            system.read(0x6000),
            0x3C,
            "a $2000-$3FFF write must update the open-bus latch"
        );
    }

    #[test]
    fn controller_read_characterisation_drives_the_latch() {
        // CHARACTERISATION ONLY: this pins what the current code does. A real
        // $4016 controller read only drives the low data bits; whether that
        // should replace the whole open-bus latch is a hardware question this
        // test does not settle. Do not treat this assertion as hardware fact.
        let mut system = System::from_ines(&synthetic_nrom(0)).expect("load");
        system.write(0x0042, 0xAB);
        let pad = system.read(0x4016);
        assert_eq!(
            system.read(0x6000),
            pad,
            "current code lets $4016 update the open-bus latch"
        );
        assert_eq!(system.open_bus, pad, "and the latch holds the pad byte");
    }

    #[test]
    fn nes2_chr_ram_size_allocates_the_ppu_buffer() {
        let mut rom = vec![0u8; 16 + 0x8000];
        rom[0..4].copy_from_slice(b"NES\x1a");
        rom[4] = 2; // 32 KiB PRG
        rom[5] = 0; // CHR-RAM
        rom[6] = 0xC0; // low mapper nibble 12
        rom[7] = 0x08; // NES 2.0
        rom[8] = 0x81; // mapper 268, submapper 8
        rom[10] = 0x07; // 8 KiB PRG-RAM
        rom[11] = 0x0B; // 128 KiB CHR-RAM
        let system = System::from_ines(&rom).expect("load");
        assert_eq!(system.cart.mapper(), 268);
        assert_eq!(system.ppu.chr.len(), 128 * 1024);
    }

    #[test]
    fn nes2_small_chr_ram_loads_without_panic() {
        // NES 2.0 byte 11 = 0x06 declares 64 << 6 = 4 KiB CHR-RAM.
        let mut rom = synthetic_nes2_mapper(0, 16, 0x00);
        rom[5] = 0; // no CHR-ROM
        rom[11] = 0x06;
        let system = System::from_ines(&rom).expect("load");
        assert_eq!(system.ppu.chr.len(), 4096);
        let traced = System::from_ines_traced(&rom, Box::new(Vec::new())).expect("traced load");
        assert_eq!(traced.ppu.chr.len(), 4096);
    }

    #[test]
    fn sub_kib_chr_ram_mirrors_on_ppu_access() {
        for (byte11, len) in [(1u8, 128usize), (2, 256), (3, 512)] {
            let mut rom = synthetic_nes2_mapper(0, 16, 0x00);
            rom[5] = 0; // no CHR-ROM
            rom[11] = byte11;
            let mut system = System::from_ines(&rom).expect("load");
            assert_eq!(system.cart.header().chr_ram_size, len);
            assert_eq!(system.ppu.chr.len(), len);
            system.ppu.end_warmup();

            let write_chr = |system: &mut System, addr: u16, value: u8| {
                CpuBus::write(system, 0x2006, (addr >> 8) as u8);
                CpuBus::write(system, 0x2006, (addr & 0xFF) as u8);
                system.ppu.step_dots(3);
                CpuBus::write(system, 0x2007, value);
            };
            let read_chr = |system: &mut System, addr: u16| -> u8 {
                CpuBus::write(system, 0x2006, (addr >> 8) as u8);
                CpuBus::write(system, 0x2006, (addr & 0xFF) as u8);
                system.ppu.step_dots(3);
                let _ = CpuBus::read(system, 0x2007);
                system.ppu.step_dots(8);
                CpuBus::read(system, 0x2007)
            };

            // A write at the buffer length (and beyond) mirrors to index 0.
            let mirror = len as u16;
            write_chr(&mut system, mirror, 0x5A);
            assert_eq!(system.ppu.chr[0], 0x5A, "mirror write len {len}");
            assert_eq!(read_chr(&mut system, 0), 0x5A, "read index 0 len {len}");
            assert_eq!(read_chr(&mut system, mirror), 0x5A, "read mirror len {len}");
            // A normal low-address write still lands at its own offset.
            write_chr(&mut system, 1, 0xA5);
            assert_eq!(system.ppu.chr[1], 0xA5, "low write len {len}");
            assert_eq!(read_chr(&mut system, 1), 0xA5);
        }
    }

    #[test]
    fn non_aligned_chr_ram_keeps_flat_byte_addresses() {
        // NES 2.0 byte 11 = 0x41 declares 64 << 1 + 64 << 4 = 1152 bytes.
        let mut rom = synthetic_nes2_mapper(0, 16, 0x00);
        rom[5] = 0; // no CHR-ROM
        rom[11] = 0x41;
        let mut system = System::from_ines(&rom).expect("load");
        assert_eq!(system.cart.header().chr_ram_size, 1152);
        assert_eq!(system.ppu.chr.len(), 1152);
        system.ppu.end_warmup();

        let write_chr = |system: &mut System, addr: u16, value: u8| {
            CpuBus::write(system, 0x2006, (addr >> 8) as u8);
            CpuBus::write(system, 0x2006, (addr & 0xFF) as u8);
            system.ppu.step_dots(3);
            CpuBus::write(system, 0x2007, value);
        };
        let read_chr = |system: &mut System, addr: u16| -> u8 {
            CpuBus::write(system, 0x2006, (addr >> 8) as u8);
            CpuBus::write(system, 0x2006, (addr & 0xFF) as u8);
            system.ppu.step_dots(3);
            let _ = CpuBus::read(system, 0x2007);
            system.ppu.step_dots(8);
            CpuBus::read(system, 0x2007)
        };

        // $0400 is physical byte 1024, not a 1 KiB-floored alias of byte 0.
        write_chr(&mut system, 0x0000, 0x11);
        write_chr(&mut system, 0x0400, 0x22);
        assert_eq!(system.ppu.chr[0x000], 0x11);
        assert_eq!(system.ppu.chr[0x400], 0x22);
        // Byte offsets 0x30 and 0x430 must stay distinct too.
        write_chr(&mut system, 0x0030, 0x33);
        write_chr(&mut system, 0x0430, 0x44);
        assert_eq!(system.ppu.chr[0x30], 0x33);
        assert_eq!(system.ppu.chr[0x430], 0x44);
        assert_eq!(read_chr(&mut system, 0x0030), 0x33);
        assert_eq!(read_chr(&mut system, 0x0430), 0x44);
    }

    #[test]
    fn mmc3_16k_chr_ram_uploads_distinct_physical_banks() {
        let mut rom = crate::cart::tests::synth_banked(4, 128, 0);
        rom[7] |= 0x08; // NES 2.0
        rom[11] = 0x08; // 16 KiB CHR-RAM
        let mut system = System::from_ines(&rom).expect("load");
        system.ppu.end_warmup();
        assert_eq!(system.ppu.chr.len(), 0x4000);

        let set_r2 = |system: &mut System, bank: u8| {
            CpuBus::write(system, 0x8000, 0x02);
            CpuBus::write(system, 0x8001, bank);
        };
        let write_chr = |system: &mut System, addr: u16, value: u8| {
            CpuBus::write(system, 0x2006, (addr >> 8) as u8);
            CpuBus::write(system, 0x2006, (addr & 0xFF) as u8);
            system.ppu.step_dots(3);
            CpuBus::write(system, 0x2007, value);
        };
        let read_chr = |system: &mut System, addr: u16| -> u8 {
            CpuBus::write(system, 0x2006, (addr >> 8) as u8);
            CpuBus::write(system, 0x2006, (addr & 0xFF) as u8);
            system.ppu.step_dots(3);
            let _ = CpuBus::read(system, 0x2007);
            system.ppu.step_dots(8);
            CpuBus::read(system, 0x2007)
        };

        // R2 = 0 maps $1000 to physical bank 0; R2 = 4 maps it to bank 4.
        set_r2(&mut system, 0);
        write_chr(&mut system, 0x1000, 0x11);
        set_r2(&mut system, 4);
        write_chr(&mut system, 0x1000, 0x22);
        assert_eq!(read_chr(&mut system, 0x1000), 0x22);
        // Switching back recovers the first upload, so the banks are distinct.
        set_r2(&mut system, 0);
        assert_eq!(read_chr(&mut system, 0x1000), 0x11);
        // R2 = 8 is outside the first 8 KiB and still resolves to its own bank.
        set_r2(&mut system, 8);
        assert_eq!(system.cart.chr_ram_map().expect("ram map")[4], 8);
    }

    #[cfg(feature = "save-states")]
    #[test]
    fn every_implemented_mapper_restores_functionally() {
        let mut checked = 0u32;
        let mut failed = Vec::new();
        for mapper in 0u16..=600 {
            let rom = banked_rom(mapper);
            let Ok(mut system) = System::from_ines(&rom) else {
                continue;
            };
            // Let the mapper switch banks and the PPU fill its pipeline.
            for _ in 0..3 {
                system.run_frame();
            }
            let Ok(saved) = system.save_state() else {
                continue;
            };
            for _ in 0..2 {
                system.run_frame();
            }
            let video = system.video().to_vec();
            let audio = system.audio().to_vec();
            system
                .load_state(&saved)
                .unwrap_or_else(|err| panic!("mapper {mapper} load error: {err}"));
            for _ in 0..2 {
                system.run_frame();
            }
            // The PPU keeps a cached CHR window, so a byte-for-byte re-save can
            // differ (the common-mapper test asserts it where the cache is
            // deterministic); what every mapper must guarantee is that the
            // restored machine produces the same two frames of video and audio.
            if system.video() != video.as_slice() || system.audio() != audio.as_slice() {
                failed.push(mapper);
            }
            checked += 1;
        }
        assert!(
            failed.is_empty(),
            "restore diverged for {} mapper(s): {failed:?}",
            failed.len()
        );
        assert!(checked > 200, "only {checked} mapper states exercised");
    }
}
