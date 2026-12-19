//! SNES-specific extension surface for the generic Unko core interface.
//!
//! [`unko_core::Core`] owns only the generic lifecycle: load, run, video,
//! audio, input, sample rate and save states. The SNES vocabulary — the
//! controller auto-poll bit layout, the timing region, video-mode metadata and
//! the extension trait methods the frontend calls — lives here.
//!
//! The bit layout matches the S-CPU auto-poll result registers `$4218-$421F`
//! and the serial shift order, i.e. `unko_snes::io::button`. A host that
//! presents a SNES title must therefore build [`unko_core::InputState`] with
//! these constants, not the NES `$4016` ones.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod asm;
pub mod debug;

pub use asm::{assemble, AsmError};
pub use debug::{CpuState, DebugSpace, Disassembly, DspState, PpuState};

use unko_core::{Core, CoreError};

/// SNES controller bit for each button (`$4218-$421F` order).
///
/// Import this trait to use `InputState::B`, `InputState::START`, and the
/// other SNES button constants.
pub trait SnesButtons {
    /// B button.
    const B: u16 = 1 << 15;
    /// Y button.
    const Y: u16 = 1 << 14;
    /// Select button.
    const SELECT: u16 = 1 << 13;
    /// Start button.
    const START: u16 = 1 << 12;
    /// D-pad up.
    const UP: u16 = 1 << 11;
    /// D-pad down.
    const DOWN: u16 = 1 << 10;
    /// D-pad left.
    const LEFT: u16 = 1 << 9;
    /// D-pad right.
    const RIGHT: u16 = 1 << 8;
    /// A button.
    const A: u16 = 1 << 7;
    /// X button.
    const X: u16 = 1 << 6;
    /// L shoulder button.
    const L: u16 = 1 << 5;
    /// R shoulder button.
    const R: u16 = 1 << 4;
}

impl SnesButtons for unko_core::InputState {}

/// A named SNES button, for mapping UI actions to input bits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    /// A button.
    A,
    /// B button.
    B,
    /// X button.
    X,
    /// Y button.
    Y,
    /// L shoulder.
    L,
    /// R shoulder.
    R,
    /// Select.
    Select,
    /// Start.
    Start,
    /// D-pad up.
    Up,
    /// D-pad down.
    Down,
    /// D-pad left.
    Left,
    /// D-pad right.
    Right,
}

impl Button {
    /// The [`unko_core::InputState`] bit this button corresponds to.
    #[must_use]
    pub const fn bit(self) -> u16 {
        match self {
            Self::A => 1 << 7,
            Self::B => 1 << 15,
            Self::X => 1 << 6,
            Self::Y => 1 << 14,
            Self::L => 1 << 5,
            Self::R => 1 << 4,
            Self::Select => 1 << 13,
            Self::Start => 1 << 12,
            Self::Up => 1 << 11,
            Self::Down => 1 << 10,
            Self::Left => 1 << 9,
            Self::Right => 1 << 8,
        }
    }
}

/// Console timing region.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Region {
    /// 60 Hz NTSC.
    Ntsc,
    /// 50 Hz PAL.
    Pal,
}

impl Region {
    /// Stable identifier used by the settings file.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Ntsc => "ntsc",
            Self::Pal => "pal",
        }
    }

    /// Frames per second of the region's reference timing.
    #[must_use]
    pub const fn frame_rate(self) -> f64 {
        match self {
            Self::Ntsc => 60.098_8,
            Self::Pal => 50.007_0,
        }
    }
}

/// Display geometry of the most recently completed frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VideoMode {
    /// 256-pixel output.
    Normal,
    /// 512-pixel hi-res output.
    HiRes,
    /// 256-pixel output with the 240-line overscan geometry.
    Overscan,
}

/// Device attached to one physical SNES controller port.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PortDevice {
    /// Standard SNES gamepad (the default).
    #[default]
    Gamepad,
    /// Super Multitap with four internal gamepads.
    SuperMultitap,
    /// SNES Mouse (32-bit serial report).
    Mouse,
    /// Super Scope light gun.
    SuperScope,
}

/// SNES Mouse sensitivity setting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MouseSensitivity {
    /// 1x displacement.
    #[default]
    Slow,
    /// 1.5x displacement.
    Normal,
    /// 2x displacement.
    Fast,
}

/// Super Scope crosshair position and button state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SuperScopeInput {
    /// Crosshair X in screen pixels.
    pub x: i16,
    /// Crosshair Y in screen pixels.
    pub y: i16,
    /// Trigger button.
    pub trigger: bool,
    /// Cursor button.
    pub cursor: bool,
    /// Turbo switch.
    pub turbo: bool,
    /// Pause button.
    pub pause: bool,
}

impl Default for SuperScopeInput {
    fn default() -> Self {
        Self {
            x: 128,
            y: 120,
            trigger: false,
            cursor: false,
            turbo: false,
            pause: false,
        }
    }
}

/// SNES-specific host controls layered over [`Core`].
///
/// Methods with a default are optional for a future SNES core; the accuracy
/// adapter implements all of them.
pub trait SnesCore: Core {
    /// The core as the generic trait object (for hosts that store both).
    fn as_core(&mut self) -> &mut dyn Core;

    /// The core as the generic trait object.
    fn as_core_ref(&self) -> &dyn Core;

    /// Timing region of the loaded cartridge.
    fn region(&self) -> Region {
        Region::Ntsc
    }

    /// Frames per second of the loaded cartridge.
    fn frame_rate(&self) -> f64 {
        self.region().frame_rate()
    }

    /// Whether this core implements the debugger hooks.
    fn debug_supported(&self) -> bool {
        false
    }

    /// Snapshot of the 65C816 registers.
    fn debug_cpu(&self) -> Option<CpuState> {
        None
    }

    /// Snapshot of the S-PPU position and display state.
    fn debug_ppu(&self) -> Option<PpuState> {
        None
    }

    /// Snapshot of the S-DSP register file.
    fn debug_dsp(&self) -> Option<DspState> {
        None
    }

    /// Reads one byte from a debug address space.
    fn debug_peek(&self, _space: DebugSpace, _address: u32) -> Option<u8> {
        None
    }

    /// Decodes one instruction for a disassembly listing.
    fn debug_disassemble(&mut self, _address: u32) -> Option<Disassembly> {
        None
    }

    /// Writes one byte into a debug address space.
    fn debug_poke(&mut self, _space: DebugSpace, _address: u32, _value: u8) -> bool {
        false
    }

    /// Executes one CPU instruction, returning its master clocks.
    fn debug_step(&mut self) -> Result<u32, CoreError> {
        Err(CoreError::Internal(
            "single-step is not supported by this core".to_owned(),
        ))
    }

    /// Selects the device attached to physical controller port `port` (`0` or
    /// `1`). Standard gamepads are the default.
    fn set_port_device(&mut self, _port: usize, _device: PortDevice) {}

    /// Sets one of a Super Multitap's four internal gamepads.
    ///
    /// `port` is the physical port holding the multitap and `slot` is
    /// `0..=3`. Slots 0/1 are selected by iobit high (power-on default), and
    /// slots 2/3 by iobit low.
    fn set_multitap_joypad(&mut self, _port: usize, _slot: usize, _buttons: u16) {}

    /// Adds SNES Mouse motion and buttons since the previous latch.
    ///
    /// `dx` is positive right and `dy` positive down.
    fn set_mouse(&mut self, _port: usize, _dx: i32, _dy: i32, _left: bool, _right: bool) {}

    /// Selects the SNES Mouse sensitivity setting directly.
    fn set_mouse_sensitivity(&mut self, _port: usize, _sensitivity: MouseSensitivity) {}

    /// Replaces all Super Scope input fields.
    fn set_super_scope(&mut self, _port: usize, _input: SuperScopeInput) {}

    /// Sets the Super Scope crosshair in screen pixels.
    fn set_super_scope_position(&mut self, _port: usize, _x: i16, _y: i16) {}

    /// Sets the Super Scope trigger button.
    fn set_super_scope_trigger(&mut self, _port: usize, _pressed: bool) {}

    /// Sets the Super Scope cursor button.
    fn set_super_scope_cursor(&mut self, _port: usize, _pressed: bool) {}

    /// Sets the Super Scope pause button.
    fn set_super_scope_pause(&mut self, _port: usize, _pressed: bool) {}

    /// Sets the Super Scope turbo switch.
    fn set_super_scope_turbo(&mut self, _port: usize, _pressed: bool) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn button_bits_are_unique() {
        let bits: Vec<u16> = [
            Button::A,
            Button::B,
            Button::X,
            Button::Y,
            Button::L,
            Button::R,
            Button::Select,
            Button::Start,
            Button::Up,
            Button::Down,
            Button::Left,
            Button::Right,
        ]
        .iter()
        .map(|button| button.bit())
        .collect();
        let mut sorted = bits.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), bits.len());
        assert_eq!(Button::B.bit(), 1 << 15);
        assert_eq!(Button::A.bit(), 1 << 7);
    }

    #[test]
    fn region_timing() {
        assert!((Region::Ntsc.frame_rate() - 60.098_8).abs() < 1e-6);
        assert!((Region::Pal.frame_rate() - 50.007).abs() < 1e-6);
        assert_eq!(Region::Ntsc.name(), "ntsc");
    }
}
