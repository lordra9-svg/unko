//! Host adapter between the standalone [`unko_snes`] core and [`unko_core`],
//! the system-agnostic emulator interface used by the Unko frontend and CLI.
//!
//! `unko-snes` has no `unko-core` dependency; every conversion between the
//! host-facing configuration types and the native SNES types happens here.
//!
//! # Region
//!
//! The SNES timing region is taken from the cartridge header. `LoadOptions`
//! region overrides are accepted but ignored; a cartridge runs in the region it
//! declares.
//!
//! # Audio
//!
//! The S-DSP produces its native 32040 Hz stereo stream. The adapter reports
//! that rate on [`Core::audio`]; `set_sample_rate` is accepted but does not
//! resample (the driver already emits pre-resampler PCM, and resampling is the
//! host's responsibility).
//!
//! # Coprocessor firmware
//!
//! Firmware is supplied by the user (never bundled) through
//! [`SnesCore::set_firmware`] before the first [`Core::load`]: the S-SMP IPL
//! ROM, the CX4 data ROM, or the NEC DSP program ROM. A cartridge whose
//! firmware is absent runs the base console (as the regression baseline does).

#![forbid(unsafe_code)]
#![warn(missing_docs)]

use unko_core::{
    Accuracy, AudioBuffer, AudioQuality, Core, CoreError, CoreInfo, CoreRegistration, Features,
    FrameBuffer, FrameStats, InputState, LoadOptions, PixelFormat, SystemId,
};
use unko_snes::{Cartridge, Region, Snes};

/// Stable id of this core implementation.
pub const CORE_ID: &str = "snes_accuracy_core";

/// Native S-DSP output rate in Hz (`24_606_720 / 768`).
pub const SAMPLE_RATE: f32 = 32_040.0;

/// Frames per second of the NTSC reference timing.
pub const NTSC_FPS: f32 = 60.098_8;

/// Upper bound on `step()` calls for one frame before giving up. A frame is
/// ~357k master clocks and `step()` retires at least one access, so this is
/// several times the worst case.
const FRAME_STEP_GUARD: u64 = 5_000_000;

/// Builds the core.
#[must_use]
pub fn factory() -> Box<dyn Core> {
    Box::new(SnesCore::new())
}

/// Registers this core for discovery (matches `unko_nes_host::registration`).
#[must_use]
pub fn registration() -> CoreRegistration {
    let info = SnesCore::new().info();
    CoreRegistration { info, factory }
}

/// External firmware an SNES cartridge or its coprocessor may require.
///
/// Firmware is supplied by the user (never bundled) and applied by
/// [`SnesCore::set_firmware`] before the first [`Core::load`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FirmwareKind {
    /// S-SMP IPL ROM (64 bytes). Required for the SPC700 boot.
    Ipl,
    /// CX4 / Hitachi HG51B data ROM (3072 bytes).
    Cx4,
    /// NEC DSP-1/2/3/4 program ROM.
    NecDsp,
}

fn port_device(value: unko_snes_api::PortDevice) -> unko_snes::PortDevice {
    match value {
        unko_snes_api::PortDevice::Gamepad => unko_snes::PortDevice::Gamepad,
        unko_snes_api::PortDevice::SuperMultitap => unko_snes::PortDevice::SuperMultitap,
        unko_snes_api::PortDevice::Mouse => unko_snes::PortDevice::Mouse,
        unko_snes_api::PortDevice::SuperScope => unko_snes::PortDevice::SuperScope,
    }
}

fn api_port_device(value: unko_snes::PortDevice) -> unko_snes_api::PortDevice {
    match value {
        unko_snes::PortDevice::Gamepad => unko_snes_api::PortDevice::Gamepad,
        unko_snes::PortDevice::SuperMultitap => unko_snes_api::PortDevice::SuperMultitap,
        unko_snes::PortDevice::Mouse => unko_snes_api::PortDevice::Mouse,
        unko_snes::PortDevice::SuperScope => unko_snes_api::PortDevice::SuperScope,
    }
}

fn mouse_sensitivity(value: unko_snes_api::MouseSensitivity) -> unko_snes::MouseSensitivity {
    match value {
        unko_snes_api::MouseSensitivity::Slow => unko_snes::MouseSensitivity::Slow,
        unko_snes_api::MouseSensitivity::Normal => unko_snes::MouseSensitivity::Normal,
        unko_snes_api::MouseSensitivity::Fast => unko_snes::MouseSensitivity::Fast,
    }
}

fn super_scope_input(value: unko_snes_api::SuperScopeInput) -> unko_snes::SuperScopeInput {
    unko_snes::SuperScopeInput {
        x: value.x,
        y: value.y,
        trigger: value.trigger,
        cursor: value.cursor,
        turbo: value.turbo,
        pause: value.pause,
    }
}

/// One emulated SNES.
pub struct SnesCore {
    system: Option<Snes>,
    region: Region,
    audio: Vec<f32>,
    sample_rate: f32,
    ipl: Option<[u8; 64]>,
    cx4: Option<Vec<u8>>,
    nec_dsp: Option<Vec<u8>>,
}

impl SnesCore {
    /// Creates an unloaded core.
    #[must_use]
    pub fn new() -> Self {
        Self {
            system: None,
            region: Region::Ntsc,
            audio: Vec::new(),
            sample_rate: SAMPLE_RATE,
            ipl: None,
            cx4: None,
            nec_dsp: None,
        }
    }

    /// Installs external firmware used by the next [`Core::load`].
    ///
    /// The data is validated when the core is loaded, so a bad size or image is
    /// reported then as [`CoreError::Io`] / [`CoreError::Unsupported`].
    pub fn set_firmware(&mut self, kind: FirmwareKind, bytes: &[u8]) -> Result<(), CoreError> {
        match kind {
            FirmwareKind::Ipl => {
                let ipl: [u8; 64] = bytes.try_into().map_err(|_| {
                    CoreError::Io(format!("IPL ROM must be 64 bytes, got {}", bytes.len()))
                })?;
                self.ipl = Some(ipl);
            }
            FirmwareKind::Cx4 => self.cx4 = Some(bytes.to_vec()),
            FirmwareKind::NecDsp => self.nec_dsp = Some(bytes.to_vec()),
        }
        Ok(())
    }

    fn apply_firmware(&self, system: &mut Snes) -> Result<(), CoreError> {
        if let Some(ipl) = self.ipl {
            system.set_ipl(ipl);
        }
        if let Some(cx4) = self.cx4.as_ref() {
            system
                .set_cx4_firmware(cx4)
                .map_err(|error| CoreError::Unsupported(error.to_string()))?;
        }
        if let Some(dsp) = self.nec_dsp.as_ref() {
            system
                .set_dsp1_firmware(dsp)
                .map_err(|error| CoreError::Unsupported(error.to_string()))?;
        }
        Ok(())
    }

    /// Clears host-held input on physical SNES controller port `port`.
    ///
    /// Part of the host-side adapter rather than the `SnesCore` trait so the
    /// cross-system input contract stays unchanged. Used when the desktop
    /// shell switches devices or reloads a state.
    pub fn reset_host_input(&mut self, port: usize) {
        if let Some(system) = self.system.as_mut() {
            system.reset_host_input(port);
        }
    }

    /// Resets physical SNES controller port `port`'s dormant Mouse state to
    /// the power-on default (no pending/report state, Slow sensitivity).
    ///
    /// Part of the host-side adapter rather than the `SnesCore` trait. Used
    /// at netplay startup so local Mouse preferences do not enter the
    /// serialized state shared between peers.
    pub fn normalize_dormant_mouse(&mut self, port: usize) {
        if let Some(system) = self.system.as_mut() {
            system.normalize_dormant_mouse(port);
        }
    }

    /// Device attached to physical SNES controller port `port` (`0` or `1`).
    ///
    /// Part of the host-side adapter rather than the `SnesCore` trait so the
    /// cross-system input contract stays unchanged. Reports a standard gamepad
    /// before a cartridge is loaded.
    #[must_use]
    pub fn port_device(&self, port: usize) -> unko_snes_api::PortDevice {
        match self.system.as_ref() {
            Some(system) => api_port_device(system.port_device(port)),
            None => unko_snes_api::PortDevice::Gamepad,
        }
    }

    fn machine(&mut self) -> Result<&mut Snes, CoreError> {
        self.system
            .as_mut()
            .ok_or_else(|| CoreError::Internal("no ROM loaded".to_owned()))
    }
}

impl Default for SnesCore {
    fn default() -> Self {
        Self::new()
    }
}

impl Core for SnesCore {
    fn info(&self) -> CoreInfo {
        CoreInfo {
            id: CORE_ID,
            name: "Unko SNES (accuracy)",
            version: env!("CARGO_PKG_VERSION"),
            system: SystemId::Snes,
            accuracy: Accuracy::CycleAccurate,
            features: Features::SAVE_STATES.union(Features::BATTERY),
        }
    }

    fn load(&mut self, rom: &[u8], _options: &LoadOptions) -> Result<(), CoreError> {
        let cart =
            Cartridge::from_bytes(rom).map_err(|error| CoreError::InvalidRom(error.to_string()))?;
        let region = cart.header().region();
        let mut system = Snes::new(cart);
        // Firmware must be in place before the reset that boots the APU.
        self.apply_firmware(&mut system)?;
        system.reset();
        self.system = Some(system);
        self.region = region;
        self.audio.clear();
        Ok(())
    }

    fn reset(&mut self) -> Result<(), CoreError> {
        self.machine()?.reset();
        self.audio.clear();
        Ok(())
    }

    fn run_frame(&mut self) -> Result<FrameStats, CoreError> {
        let system = self.machine()?;
        let mut guard = 0u64;
        while !system.ppu.frame_ready() {
            system.step();
            guard += 1;
            if guard >= FRAME_STEP_GUARD {
                return Err(CoreError::Internal(
                    "frame did not complete within the step budget".to_owned(),
                ));
            }
        }
        let mut audio = Vec::with_capacity(1_200);
        for (left, right) in system.apu.drain_samples() {
            audio.push(f32::from(left) / 32_768.0);
            audio.push(f32::from(right) / 32_768.0);
        }
        system.ppu.acknowledge_frame();
        self.audio = audio;
        Ok(FrameStats {
            frames: 1,
            samples: self.audio.len() / 2,
        })
    }

    fn video(&self) -> FrameBuffer<'_> {
        let Some(system) = self.system.as_ref() else {
            return FrameBuffer {
                data: &[],
                width: 0,
                height: 0,
                stride: 0,
                format: PixelFormat::Rgba8,
            };
        };
        let width = system.ppu.frame_width() as u32;
        let height = system.ppu.frame_height() as u32;
        FrameBuffer {
            data: system.ppu.frame_buffer(),
            width,
            height,
            stride: width as usize * 4,
            format: PixelFormat::Rgba8,
        }
    }

    fn audio(&self) -> AudioBuffer<'_> {
        AudioBuffer {
            samples: &self.audio,
            sample_rate: self.sample_rate,
            channels: 2,
        }
    }

    fn set_input(&mut self, port: usize, input: InputState) {
        // `InputState` bits use the S-SMP auto-poll order; see
        // `unko_snes::io::button`.
        if let Some(system) = self.system.as_mut() {
            system.set_joypad(port, input.bits());
        }
    }

    fn set_sample_rate(&mut self, sample_rate: f32) {
        // The core emits native 32040 Hz PCM; keep reporting the native rate.
        let _ = sample_rate;
    }

    fn set_audio_quality(&mut self, _quality: AudioQuality) {}

    fn save_state(&mut self, out: &mut Vec<u8>) -> Result<(), CoreError> {
        let state = self.machine()?.save_state();
        out.clear();
        out.extend_from_slice(&state);
        Ok(())
    }

    fn load_state(&mut self, state: &[u8]) -> Result<(), CoreError> {
        self.machine()?
            .load_state(state)
            .map_err(|error| CoreError::State(error.to_string()))
    }

    fn sram(&mut self) -> &[u8] {
        match self.system.as_ref() {
            Some(system) => system.cart.sram(),
            None => &[],
        }
    }

    fn load_sram(&mut self, sram: &[u8]) -> Result<(), CoreError> {
        if let Some(system) = self.system.as_mut() {
            system.cart.load_sram(sram);
        }
        Ok(())
    }
}

impl unko_snes_api::SnesCore for SnesCore {
    fn as_core(&mut self) -> &mut dyn Core {
        self
    }

    fn as_core_ref(&self) -> &dyn Core {
        self
    }

    fn region(&self) -> unko_snes_api::Region {
        match self.region {
            Region::Ntsc => unko_snes_api::Region::Ntsc,
            Region::Pal => unko_snes_api::Region::Pal,
        }
    }

    fn frame_rate(&self) -> f64 {
        self.region().frame_rate()
    }

    fn set_port_device(&mut self, port: usize, device: unko_snes_api::PortDevice) {
        if let Some(system) = self.system.as_mut() {
            system.set_port_device(port, port_device(device));
        }
    }

    fn set_multitap_joypad(&mut self, port: usize, slot: usize, buttons: u16) {
        if let Some(system) = self.system.as_mut() {
            system.set_multitap_joypad(port, slot, buttons);
        }
    }

    fn set_mouse(&mut self, port: usize, dx: i32, dy: i32, left: bool, right: bool) {
        if let Some(system) = self.system.as_mut() {
            system.set_mouse(port, dx, dy, left, right);
        }
    }

    fn set_mouse_sensitivity(&mut self, port: usize, sensitivity: unko_snes_api::MouseSensitivity) {
        if let Some(system) = self.system.as_mut() {
            system.set_mouse_sensitivity(port, mouse_sensitivity(sensitivity));
        }
    }

    fn set_super_scope(&mut self, port: usize, input: unko_snes_api::SuperScopeInput) {
        if let Some(system) = self.system.as_mut() {
            system.set_super_scope(port, super_scope_input(input));
        }
    }

    fn set_super_scope_position(&mut self, port: usize, x: i16, y: i16) {
        if let Some(system) = self.system.as_mut() {
            system.set_super_scope_position(port, x, y);
        }
    }

    fn set_super_scope_trigger(&mut self, port: usize, pressed: bool) {
        if let Some(system) = self.system.as_mut() {
            system.set_super_scope_trigger(port, pressed);
        }
    }

    fn set_super_scope_cursor(&mut self, port: usize, pressed: bool) {
        if let Some(system) = self.system.as_mut() {
            system.set_super_scope_cursor(port, pressed);
        }
    }

    fn set_super_scope_pause(&mut self, port: usize, pressed: bool) {
        if let Some(system) = self.system.as_mut() {
            system.set_super_scope_pause(port, pressed);
        }
    }

    fn set_super_scope_turbo(&mut self, port: usize, pressed: bool) {
        if let Some(system) = self.system.as_mut() {
            system.set_super_scope_turbo(port, pressed);
        }
    }

    fn debug_supported(&self) -> bool {
        self.system.is_some()
    }

    fn debug_cpu(&self) -> Option<unko_snes_api::CpuState> {
        let system = self.system.as_ref()?;
        let cpu = &system.cpu;
        let flags = cpu.flags;
        let p = u8::from(flags.carry)
            | (u8::from(flags.zero) << 1)
            | (u8::from(flags.irq_disable) << 2)
            | (u8::from(flags.decimal) << 3)
            | (u8::from(flags.index_8) << 4)
            | (u8::from(flags.mem_8) << 5)
            | (u8::from(flags.overflow) << 6)
            | (u8::from(flags.negative) << 7);
        Some(unko_snes_api::CpuState {
            a: cpu.a,
            x: cpu.x,
            y: cpu.y,
            s: cpu.s,
            d: cpu.d,
            pbr: cpu.pbr,
            dbr: cpu.dbr,
            pc: cpu.pc,
            p,
            emulation: cpu.emulation,
            cycles: cpu.cycles,
        })
    }

    fn debug_ppu(&self) -> Option<unko_snes_api::PpuState> {
        let system = self.system.as_ref()?;
        let ppu = &system.ppu;
        Some(unko_snes_api::PpuState {
            frame: ppu.debug_frame,
            line: ppu.line(),
            dot: ppu.dot(),
            width: ppu.frame_width() as u32,
            height: ppu.frame_height() as u32,
            hires: ppu.frame_hires(),
            vblank: ppu.in_vblank(),
            brightness: ppu.display_brightness(),
            forced_blank: ppu.display_disable(),
        })
    }

    fn debug_dsp(&self) -> Option<unko_snes_api::DspState> {
        let system = self.system.as_ref()?;
        let dsp = system.apu.dsp();
        Some(unko_snes_api::DspState {
            sample_rate: SAMPLE_RATE as u32,
            samples: dsp.samples_run(),
            registers: dsp.registers,
        })
    }

    fn debug_peek(&self, space: unko_snes_api::DebugSpace, address: u32) -> Option<u8> {
        let system = self.system.as_ref()?;
        let address = space.clamp(address);
        if let unko_snes_api::DebugSpace::Rom = space {
            return system.cart.rom().get(address as usize).copied();
        }
        Some(match space {
            unko_snes_api::DebugSpace::Wram => system.wram()[address as usize],
            unko_snes_api::DebugSpace::Vram => {
                let word = system.ppu.vram_word((address >> 1) as u16);
                if address & 1 == 0 {
                    word as u8
                } else {
                    (word >> 8) as u8
                }
            }
            unko_snes_api::DebugSpace::Oam => system.ppu.oam()[address as usize],
            unko_snes_api::DebugSpace::Cgram => {
                let word = system.ppu.cgram_word((address >> 1) as u8);
                if address & 1 == 0 {
                    word as u8
                } else {
                    (word >> 8) as u8
                }
            }
            unko_snes_api::DebugSpace::ApuRam => system.apu.ram()[address as usize],
            unko_snes_api::DebugSpace::DspRegisters => system.apu.dsp().registers[address as usize],
            unko_snes_api::DebugSpace::Rom => unreachable!("handled above"),
        })
    }

    fn debug_disassemble(&mut self, address: u32) -> Option<unko_snes_api::Disassembly> {
        let system = self.system.as_mut()?;
        Some(unko_snes_api::debug::disassemble(address, |target| {
            machine_peek(system, target)
        }))
    }

    fn debug_poke(&mut self, space: unko_snes_api::DebugSpace, address: u32, value: u8) -> bool {
        let Some(system) = self.system.as_mut() else {
            return false;
        };
        let address = space.clamp(address);
        if let unko_snes_api::DebugSpace::Rom = space {
            let length = system.cart.rom().len();
            if address as usize >= length {
                return false;
            }
            system.cart.rom_mut()[address as usize] = value;
            return true;
        }
        match space {
            unko_snes_api::DebugSpace::Wram => {
                system.wram_mut()[address as usize] = value;
            }
            unko_snes_api::DebugSpace::Vram => {
                let word_address = (address >> 1) as u16;
                let old = system.ppu.vram_word(word_address);
                let word = if address & 1 == 0 {
                    (old & 0xFF00) | u16::from(value)
                } else {
                    (old & 0x00FF) | (u16::from(value) << 8)
                };
                system.ppu.set_vram_word(word_address, word);
            }
            unko_snes_api::DebugSpace::Oam => {
                system.ppu.oam_mut()[address as usize] = value;
            }
            unko_snes_api::DebugSpace::Cgram => {
                let word_address = (address >> 1) as u8;
                let old = system.ppu.cgram_word(word_address);
                let word = if address & 1 == 0 {
                    (old & 0xFF00) | u16::from(value)
                } else {
                    (old & 0x00FF) | (u16::from(value) << 8)
                };
                system.ppu.set_cgram_word(word_address, word);
            }
            unko_snes_api::DebugSpace::ApuRam => {
                system.apu.ram_mut()[address as usize] = value;
            }
            unko_snes_api::DebugSpace::DspRegisters => {
                system.apu.dsp_mut().registers[address as usize] = value;
            }
            unko_snes_api::DebugSpace::Rom => unreachable!(),
        }
        true
    }

    fn debug_step(&mut self) -> Result<u32, unko_core::CoreError> {
        let system = self
            .system
            .as_mut()
            .ok_or_else(|| unko_core::CoreError::Internal("no ROM loaded".to_owned()))?;
        Ok(system.step())
    }
}

/// Side-effect-free byte fetch for the disassembler.
///
/// WRAM mirrors are read directly; low-bank I/O (`$2000-$5FFF`) reports open
/// bus instead of touching the PPU/APU/DMA registers; everything else goes
/// through the CPU bus (ROM and cartridge SRAM reads are side-effect free).
fn machine_peek(system: &mut Snes, address: u32) -> u8 {
    use unko_snes::CpuBus;
    let bank = (address >> 16) & 0xFF;
    let offset = address & 0xFFFF;
    if bank == 0x7E || bank == 0x7F {
        let index = (((bank & 1) as usize) << 16) | offset as usize;
        return system.wram()[index];
    }
    let low = bank <= 0x3F || (0x80..=0xBF).contains(&bank);
    if low && offset < 0x2000 {
        return system.wram()[offset as usize];
    }
    if low && (0x2000..0x6000).contains(&offset) {
        return 0;
    }
    CpuBus::read(system, address, 0)
}

/// Whether `bytes` parses as an SNES cartridge image.
#[must_use]
pub fn is_snes_rom(bytes: &[u8]) -> bool {
    Cartridge::from_bytes(bytes).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use unko_snes::{Mapping, RomHeader};

    /// Minimal valid LoROM image, mirroring the `unko-snes` cartridge tests.
    fn build_lorom(len: usize) -> Vec<u8> {
        let mut rom: Vec<u8> = (0..len)
            .map(|index| (index.wrapping_mul(37) & 0xFF) as u8)
            .collect();
        let offset = Mapping::LoRom.header_offset();
        rom[offset..offset + 21].fill(0);
        rom[offset..offset + 21].copy_from_slice(b"TEST ROM             ");
        rom[offset + 0x15] = 0x20; // LoROM
        rom[offset + 0x16] = 0x02; // ROM + RAM + battery
        rom[offset + 0x17] = (len / 1024).trailing_zeros() as u8;
        rom[offset + 0x18] = 0x03; // 8 KiB SRAM
        rom[offset + 0x19] = 1;
        rom[offset + 0x1A] = 0x01;
        rom[offset + 0x3C..offset + 0x3E].copy_from_slice(&0x8000u16.to_le_bytes());
        stamp_checksum(&mut rom);
        rom
    }

    /// Minimal LoROM image whose header declares the CX4 coprocessor.
    fn build_cx4_lorom(len: usize) -> Vec<u8> {
        let mut rom = build_lorom(len);
        let offset = Mapping::LoRom.header_offset();
        rom[offset + 0x16] = 0xF3; // CX4 (Hitachi) coprocessor
        stamp_checksum(&mut rom);
        rom
    }

    fn stamp_checksum(rom: &mut [u8]) {
        let offset = Mapping::LoRom.header_offset();
        let mut checksum_source = rom.to_vec();
        checksum_source[offset + 0x1C..offset + 0x20].fill(0);
        let base = checksum_source.iter().map(|&b| u32::from(b)).sum::<u32>();
        let checksum = ((base + 0x01FE) & 0xFFFF) as u16;
        rom[offset + 0x1C..offset + 0x1E].copy_from_slice(&(!checksum).to_le_bytes());
        rom[offset + 0x1E..offset + 0x20].copy_from_slice(&checksum.to_le_bytes());
    }

    #[test]
    fn loads_a_lorom_cartridge() {
        let mut core = SnesCore::new();
        assert_eq!(core.info().system, SystemId::Snes);
        let rom = build_lorom(0x8000);
        core.load(&rom, &LoadOptions::default()).expect("load");
        assert!(core.system.is_some());
        assert_eq!(core.region, Region::Ntsc);
        // Nothing has run yet.
        assert!(core.audio().samples.is_empty());
        assert_eq!(core.audio().channels, 2);
        assert_eq!(core.audio().sample_rate, SAMPLE_RATE);
    }

    #[test]
    fn parses_the_built_header() {
        let rom = build_lorom(0x8000);
        let cart = Cartridge::from_bytes(&rom).expect("cart");
        let header: &RomHeader = cart.header();
        assert_eq!(header.title.trim(), "TEST ROM");
        assert!(header.declared_sram_size.unwrap_or(0) > 0);
    }

    #[test]
    fn state_round_trips() {
        let mut core = SnesCore::new();
        core.load(&build_lorom(0x8000), &LoadOptions::default())
            .expect("load");
        core.run_frame().expect("first frame");
        let mut a = Vec::new();
        core.save_state(&mut a).expect("save");
        assert!(!a.is_empty());
        core.run_frame().expect("second frame");
        core.load_state(&a).expect("load state");
        let mut b = Vec::new();
        core.save_state(&mut b).expect("save again");
        assert_eq!(a, b);
    }

    #[test]
    fn debug_snapshots_describe_the_machine() {
        use unko_snes_api::SnesCore as _;
        let mut core = SnesCore::new();
        core.load(&build_lorom(0x8000), &LoadOptions::default())
            .expect("load");
        assert!(core.debug_supported());
        let cpu = core.debug_cpu().expect("cpu");
        assert!(cpu.emulation, "reset starts in emulation mode");
        assert_eq!((cpu.pbr, cpu.pc), (0, 0x8000));
        let ppu = core.debug_ppu().expect("ppu");
        assert_eq!(ppu.width, 256);
        let dsp = core.debug_dsp().expect("dsp");
        assert_eq!(dsp.sample_rate, 32_040);
        assert_eq!(dsp.registers.len(), 128);
        assert!(core
            .debug_peek(unko_snes_api::DebugSpace::Wram, 0)
            .is_some());
        assert!(core
            .debug_peek(unko_snes_api::DebugSpace::ApuRam, 0)
            .is_some());
        let row = core.debug_disassemble(0x8000).expect("disassembly");
        assert_eq!(row.address, 0x8000);
        assert!(!row.bytes.is_empty());
    }

    #[test]
    fn debug_poke_and_step_update_the_machine() {
        use unko_snes_api::DebugSpace;
        use unko_snes_api::SnesCore as _;
        let mut core = SnesCore::new();
        core.load(&build_lorom(0x8000), &LoadOptions::default())
            .expect("load");
        assert!(core.debug_poke(DebugSpace::Wram, 0x100, 0x5A));
        assert_eq!(core.debug_peek(DebugSpace::Wram, 0x100), Some(0x5A));
        assert!(core.debug_poke(DebugSpace::ApuRam, 0x10, 0x7E));
        assert_eq!(core.debug_peek(DebugSpace::ApuRam, 0x10), Some(0x7E));
        assert!(core.debug_poke(DebugSpace::DspRegisters, 0x6C, 0x20));
        assert_eq!(core.debug_peek(DebugSpace::DspRegisters, 0x6C), Some(0x20));
        // ROM offset 0 is bank 0 `$8000` on this LoROM image (the reset vector).
        assert!(core.debug_poke(DebugSpace::Rom, 0, 0xEA)); // NOP
        assert_eq!(core.debug_peek(DebugSpace::Rom, 0), Some(0xEA));
        let pc_before = core.debug_cpu().expect("cpu").pc;
        let cycles = core.debug_step().expect("one instruction");
        assert!(cycles > 0, "step retired no clocks");
        let pc_after = core.debug_cpu().expect("cpu").pc;
        assert_eq!(
            pc_after,
            pc_before.wrapping_add(1),
            "the patched NOP should execute at the reset vector"
        );
    }

    #[test]
    fn rejects_malformed_firmware_sizes() {
        let mut core = SnesCore::new();
        assert!(core.set_firmware(FirmwareKind::Ipl, &[0u8; 32]).is_err());

        // A wrong-sized CX4 image is only detected when the core is loaded.
        core.set_firmware(FirmwareKind::Cx4, &[0u8; 16])
            .expect("staged");
        let error = core
            .load(&build_cx4_lorom(0x8000), &LoadOptions::default())
            .expect_err("bad CX4 firmware must be rejected");
        assert!(matches!(error, CoreError::Unsupported(_)), "{error:?}");
    }

    #[test]
    fn applies_ipl_before_reset() {
        let mut core = SnesCore::new();
        core.set_firmware(FirmwareKind::Ipl, &[0u8; 64])
            .expect("stage IPL");
        core.load(&build_lorom(0x8000), &LoadOptions::default())
            .expect("load with IPL");
        assert!(core.run_frame().is_ok());
    }
    #[test]
    fn peripheral_api_passes_through_to_the_core() {
        use unko_snes_api::SnesCore as _;
        let mut core = SnesCore::new();
        core.load(&build_lorom(0x8000), &LoadOptions::default())
            .expect("load");
        core.set_port_device(0, unko_snes_api::PortDevice::SuperMultitap);
        core.set_multitap_joypad(0, 1, 0x8000);
        core.set_port_device(1, unko_snes_api::PortDevice::SuperScope);
        core.set_super_scope_position(1, 32, 48);
        core.set_super_scope_trigger(1, true);
        let system = core.system.as_ref().expect("loaded");
        assert_eq!(system.port_device(0), unko_snes::PortDevice::SuperMultitap);
        assert_eq!(system.multitap_joypad(0, 1), 0x8000);
        assert_eq!(system.port_device(1), unko_snes::PortDevice::SuperScope);
        assert_eq!(system.super_scope(1).x, 32);
        assert_eq!(system.super_scope(1).y, 48);
        assert!(system.super_scope(1).trigger);

        core.set_port_device(1, unko_snes_api::PortDevice::Mouse);
        core.set_mouse_sensitivity(1, unko_snes_api::MouseSensitivity::Fast);
        core.set_mouse(1, 8, 0, true, false);
        let system = core.system.as_ref().expect("loaded");
        assert_eq!(system.port_device(1), unko_snes::PortDevice::Mouse);
        assert_eq!(
            system.mouse_sensitivity(1),
            unko_snes::MouseSensitivity::Fast
        );
    }

    #[test]
    fn port_device_getter_reports_the_core_and_state_layout() {
        use unko_snes_api::SnesCore as _;
        let mut core = SnesCore::new();
        assert_eq!(core.port_device(0), unko_snes_api::PortDevice::Gamepad);
        core.load(&build_lorom(0x8000), &LoadOptions::default())
            .expect("load");
        assert_eq!(core.port_device(1), unko_snes_api::PortDevice::Gamepad);
        core.set_port_device(0, unko_snes_api::PortDevice::SuperMultitap);
        core.set_port_device(1, unko_snes_api::PortDevice::Mouse);
        assert_eq!(
            core.port_device(0),
            unko_snes_api::PortDevice::SuperMultitap
        );
        assert_eq!(core.port_device(1), unko_snes_api::PortDevice::Mouse);
        // A loaded state restores the recorded layout, which the getter reports.
        let mut state = Vec::new();
        core.save_state(&mut state).expect("save");
        core.set_port_device(0, unko_snes_api::PortDevice::Gamepad);
        core.load_state(&state).expect("load state");
        assert_eq!(
            core.port_device(0),
            unko_snes_api::PortDevice::SuperMultitap
        );
    }
}
