//! S-CPU I/O: joypads, controller-port peripherals, the hardware
//! multiply/divide unit and auto-poll.
//!
//! The S-CPU exposes two controller ports through `$4016`/`$4017` (serial) and
//! `$4218-$421F` (auto-polled). Each physical port can be configured with a
//! standard gamepad, a Super Multitap (four internal pads), a SNES Mouse or a
//! Super Scope. This module keeps that state plus the hardware multiply/divide
//! unit at `$4202-$4206`/`$4214-$4217`, whose counters advance once per S-CPU
//! bus cycle. Behaviour follows the public SNES documentation and the
//! ISC-licensed ares `sfc/controller` and `sfc/cpu` implementations.

/// Controller button layout used by [`CpuIo::joypad`].
///
/// The bit positions match the auto-poll result registers `$4218-$421F`, which
/// is also the order the serial ports shift out.
pub mod button {
    /// B.
    pub const B: u16 = 1 << 15;
    /// Y.
    pub const Y: u16 = 1 << 14;
    /// Select.
    pub const SELECT: u16 = 1 << 13;
    /// Start.
    pub const START: u16 = 1 << 12;
    /// Up.
    pub const UP: u16 = 1 << 11;
    /// Down.
    pub const DOWN: u16 = 1 << 10;
    /// Left.
    pub const LEFT: u16 = 1 << 9;
    /// Right.
    pub const RIGHT: u16 = 1 << 8;
    /// A.
    pub const A: u16 = 1 << 7;
    /// X.
    pub const X: u16 = 1 << 6;
    /// L.
    pub const L: u16 = 1 << 5;
    /// R.
    pub const R: u16 = 1 << 4;
}

/// Device attached to one physical controller port.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum PortDevice {
    /// Standard SNES gamepad (the default).
    #[default]
    Gamepad,
    /// Super Multitap, exposing four internal gamepads.
    SuperMultitap,
    /// SNES Mouse with its 32-bit serial report.
    Mouse,
    /// Super Scope light gun.
    SuperScope,
}

/// SNES Mouse sensitivity setting.
///
/// The mouse powers on at [`Self::Slow`]; reading the port while the latch is
/// high cycles Slow -> Normal -> Fast -> Slow. Normal multiplies displacement by
/// 1.5 and Fast by 2.0, both clamped to the 7-bit report range, matching ares.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum MouseSensitivity {
    /// 1x displacement.
    #[default]
    Slow,
    /// 1.5x displacement.
    Normal,
    /// 2x displacement.
    Fast,
}

impl MouseSensitivity {
    const fn code(self) -> u8 {
        match self {
            Self::Slow => 0,
            Self::Normal => 1,
            Self::Fast => 2,
        }
    }

    const fn next(self) -> Self {
        match self {
            Self::Slow => Self::Normal,
            Self::Normal => Self::Fast,
            Self::Fast => Self::Slow,
        }
    }

    const fn multiplier(self) -> f64 {
        match self {
            Self::Slow => 1.0,
            Self::Normal => 1.5,
            Self::Fast => 2.0,
        }
    }
}

/// Super Scope position and buttons.
///
/// `x` increases right and `y` increases down in screen pixels; the default is
/// the centre of the non-overscan screen. `cursor` is the Super Scope's cursor
/// button (level sensitive), `turbo` is the turbo switch (edge toggled),
/// `pause` is edge sensitive and `trigger` is edge sensitive unless turbo is
/// active.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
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

impl SuperScopeInput {
    /// Centre of the non-overscan screen with no buttons held.
    pub const DEFAULT: Self = Self {
        x: 128,
        y: 120,
        trigger: false,
        cursor: false,
        turbo: false,
        pause: false,
    };
}

impl Default for SuperScopeInput {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// The hardware multiply/divide unit (`$4202-$4206`, `$4214-$4217`).
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct MathUnit {
    multiplicand: u8,
    multiplier: u8,
    dividend: u16,
    divisor: u8,
    multiply_counter: u32,
    divide_counter: u32,
    shift: u32,
    /// `$4214/$4215`: quotient after a divide, divisor latch after a multiply.
    quotient: u16,
    /// `$4216/$4217`: product after a multiply, remainder after a divide.
    product: u16,
}

impl MathUnit {
    /// Advance one S-CPU bus cycle.
    fn step(&mut self) {
        if self.multiply_counter != 0 {
            self.multiply_counter -= 1;
            if self.quotient & 1 != 0 {
                self.product = self.product.wrapping_add(self.shift as u16);
            }
            self.quotient >>= 1;
            self.shift <<= 1;
        }
        if self.divide_counter != 0 {
            self.divide_counter -= 1;
            self.quotient <<= 1;
            self.shift >>= 1;
            if u32::from(self.product) >= self.shift {
                self.product -= self.shift as u16;
                self.quotient |= 1;
            }
        }
    }

    fn write(&mut self, address: u16, value: u8) {
        match address {
            0x4202 => self.multiplicand = value,
            0x4203 => {
                self.product = 0;
                if self.multiply_counter != 0 || self.divide_counter != 0 {
                    return;
                }
                self.multiplier = value;
                self.quotient = (u16::from(self.multiplier) << 8) | u16::from(self.multiplicand);
                self.multiply_counter = 8;
                self.shift = u32::from(self.multiplier);
            }
            0x4204 => self.dividend = (self.dividend & 0xFF00) | u16::from(value),
            0x4205 => self.dividend = (self.dividend & 0x00FF) | (u16::from(value) << 8),
            0x4206 => {
                self.product = self.dividend;
                if self.multiply_counter != 0 || self.divide_counter != 0 {
                    return;
                }
                self.divisor = value;
                self.divide_counter = 16;
                self.shift = u32::from(value) << 16;
            }
            _ => {}
        }
    }

    fn read(&self, address: u16) -> u8 {
        match address {
            0x4214 => self.quotient as u8,
            0x4215 => (self.quotient >> 8) as u8,
            0x4216 => self.product as u8,
            0x4217 => (self.product >> 8) as u8,
            _ => 0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct MultitapState {
    pads: [u16; 4],
    shifts: [u16; 4],
}

impl MultitapState {
    const fn new() -> Self {
        Self {
            pads: [0; 4],
            shifts: [0; 4],
        }
    }

    fn reset_runtime(&mut self) {
        self.shifts = [0; 4];
    }

    fn latch(&mut self) {
        // The nested pads are standard gamepads: a latch transition resets
        // their serial counters.
        self.shifts = self.pads;
    }

    fn data(&mut self, latched: bool, iobit: bool) -> u8 {
        if latched {
            // Super Multitap device detection: data1 low, data2 high.
            return 0x02;
        }
        let pair = if iobit { 0 } else { 2 };
        let mut bits = 0u8;
        for offset in 0..2 {
            let slot = pair + offset;
            let shift = &mut self.shifts[slot];
            let bit = u8::from(*shift & 0x8000 != 0);
            *shift = (*shift << 1) | 1;
            bits |= bit << offset;
        }
        bits
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct MouseState {
    pending_dx: i32,
    pending_dy: i32,
    axis_dx: i32,
    axis_dy: i32,
    left: bool,
    right: bool,
    sensitivity: MouseSensitivity,
    direction_x: bool,
    direction_y: bool,
    magnitude_x: u32,
    magnitude_y: u32,
    counter: u32,
    latched: bool,
}

impl MouseState {
    const fn new() -> Self {
        Self {
            pending_dx: 0,
            pending_dy: 0,
            axis_dx: 0,
            axis_dy: 0,
            left: false,
            right: false,
            sensitivity: MouseSensitivity::Slow,
            direction_x: false,
            direction_y: false,
            magnitude_x: 0,
            magnitude_y: 0,
            counter: 0,
            latched: false,
        }
    }

    fn reset_runtime(&mut self) {
        self.direction_x = false;
        self.direction_y = false;
        self.magnitude_x = 0;
        self.magnitude_y = 0;
        self.counter = 0;
        self.latched = false;
    }

    fn update(&mut self, dx: i32, dy: i32, left: bool, right: bool) {
        self.pending_dx = self.pending_dx.saturating_add(dx).clamp(-4096, 4096);
        self.pending_dy = self.pending_dy.saturating_add(dy).clamp(-4096, 4096);
        self.left = left;
        self.right = right;
    }

    fn clear_host_input(&mut self) {
        // Host input is the accumulated motion and held buttons. The serial
        // counter, latch level and latched axes are emulated console state:
        // clearing host input on a same-device state load must not rewind the
        // report position (which would replay the first 16 bits) or desync
        // high-latch sensitivity cycling from the port's latch.
        self.pending_dx = 0;
        self.pending_dy = 0;
        self.left = false;
        self.right = false;
        // Do not recompute the report from the retained axes: a device switch
        // clears the report magnitudes in reset_runtime, and recomputing here
        // would restore the old displacement before the next latch.
    }

    fn latch(&mut self, level: bool) {
        if self.latched == level {
            return;
        }
        let rising = level;
        self.latched = level;
        self.counter = 0;
        if rising {
            self.axis_dx = self.pending_dx;
            self.axis_dy = self.pending_dy;
            self.pending_dx = 0;
            self.pending_dy = 0;
        } else if self.pending_dx != 0 || self.pending_dy != 0 {
            // ares reloads the platform axes on both latch edges. Fold motion
            // delivered while the strobe was high into the latched axes.
            self.axis_dx = self.axis_dx.saturating_add(self.pending_dx);
            self.axis_dy = self.axis_dy.saturating_add(self.pending_dy);
            self.pending_dx = 0;
            self.pending_dy = 0;
        }
        self.compute_report();
    }

    fn compute_report(&mut self) {
        let cx = self.axis_dx;
        let cy = self.axis_dy;
        self.direction_x = cx < 0;
        self.direction_y = cy < 0;
        let multiplier = self.sensitivity.multiplier();
        let sx = f64::from(cx.unsigned_abs()) * multiplier;
        let sy = f64::from(cy.unsigned_abs()) * multiplier;
        self.magnitude_x = sx.min(127.0) as u32;
        self.magnitude_y = sy.min(127.0) as u32;
    }

    fn report_bit(&self, index: u32) -> bool {
        match index {
            0..=7 => false,
            8 => self.right,
            9 => self.left,
            10 => self.sensitivity.code() & 2 != 0,
            11 => self.sensitivity.code() & 1 != 0,
            12..=14 => false,
            15 => true,
            16 => self.direction_y,
            17..=23 => (self.magnitude_y >> (23 - index)) & 1 != 0,
            24 => self.direction_x,
            25..=31 => (self.magnitude_x >> (31 - index)) & 1 != 0,
            _ => true,
        }
    }

    fn data(&mut self) -> u8 {
        if self.latched {
            self.sensitivity = self.sensitivity.next();
            return 0;
        }
        if self.counter < 32 {
            let bit = self.report_bit(self.counter);
            self.counter += 1;
            return u8::from(bit);
        }
        self.counter = 32;
        1
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct SuperScopeState {
    input: SuperScopeInput,
    latched: bool,
    counter: u32,
    trigger_value: bool,
    turbo_edge: bool,
    pause_edge: bool,
    offscreen: bool,
    turbo_old: bool,
    trigger_lock: bool,
    pause_lock: bool,
    previous: u32,
}

impl SuperScopeState {
    const fn new() -> Self {
        Self {
            input: SuperScopeInput::DEFAULT,
            latched: false,
            counter: 0,
            trigger_value: false,
            turbo_edge: false,
            pause_edge: false,
            offscreen: false,
            turbo_old: false,
            trigger_lock: false,
            pause_lock: false,
            previous: 0,
        }
    }

    fn reset_runtime(&mut self) {
        self.latched = false;
        self.counter = 0;
        self.trigger_value = false;
        self.turbo_edge = false;
        self.pause_edge = false;
        self.offscreen = false;
        self.turbo_old = false;
        self.trigger_lock = false;
        self.pause_lock = false;
        self.previous = 0;
    }

    fn latch(&mut self, level: bool) {
        if self.latched != level {
            self.latched = level;
            self.counter = 0;
        }
    }

    fn clear_host_input(&mut self) {
        // The beam history, serial progress, toggled turbo switch and the
        // pause edge latched at the start of the report are emulated console
        // state: clearing host input on a same-device state load must not
        // rewind `previous` to the top of the frame (which would turn an
        // already-passed crosshair into a phantom crossing on the next poll),
        // restart the serial report at bit 0, or lose the turbo switch state
        // that a released host switch left enabled or the pending pause bit.
        let latched = self.latched;
        let counter = self.counter;
        let previous = self.previous;
        let turbo_edge = self.turbo_edge;
        let pause_edge = self.pause_edge;
        self.input = SuperScopeInput::DEFAULT;
        self.reset_runtime();
        self.latched = latched;
        self.counter = counter;
        self.previous = previous;
        self.turbo_edge = turbo_edge;
        self.pause_edge = pause_edge;
    }

    fn is_offscreen(&self, vdisp: u16) -> bool {
        let x = i32::from(self.input.x);
        let y = i32::from(self.input.y);
        x < 0 || y < 0 || x >= 256 || y >= i32::from(vdisp)
    }

    fn data(&mut self, vdisp: u16) -> u8 {
        if self.counter == 0 {
            let turbo_new = self.input.turbo;
            if turbo_new && !self.turbo_old {
                self.turbo_edge = !self.turbo_edge;
            }
            self.turbo_old = turbo_new;

            self.trigger_value = false;
            let trigger_new = self.input.trigger;
            if trigger_new && (self.turbo_edge || !self.trigger_lock) {
                self.trigger_value = true;
                self.trigger_lock = true;
            } else if !trigger_new {
                self.trigger_lock = false;
            }

            self.pause_edge = false;
            let pause_new = self.input.pause;
            if pause_new && !self.pause_lock {
                self.pause_edge = true;
                self.pause_lock = true;
            } else if !pause_new {
                self.pause_lock = false;
            }

            self.offscreen = self.is_offscreen(vdisp);
        }

        if self.counter >= 8 {
            self.counter = 8;
            return 1;
        }
        let bit = match self.counter {
            0 => self.trigger_value && !self.offscreen,
            1 => self.input.cursor,
            2 => self.turbo_edge,
            3 => self.pause_edge,
            4 | 5 | 7 => false,
            6 => self.offscreen,
            _ => false,
        };
        self.counter += 1;
        u8::from(bit)
    }

    /// Advance the light-sensor raster check to `line`/`hcounter`.
    ///
    /// Returns the crosshair crossing position `(line, hcounter)` when the
    /// CRT beam crossed it and the port-2 iobit strobe would latch the PPU
    /// counters; that is the beam position the counters capture, not the end
    /// of the poll slice.
    fn poll_beam(&mut self, line: u16, hcounter: u32, vdisp: u16) -> Option<(u16, u32)> {
        let next = u32::from(line)
            .saturating_mul(1364)
            .saturating_add(hcounter);
        self.offscreen = self.is_offscreen(vdisp);
        let mut hit = None;
        if !self.offscreen {
            let cx = i64::from(self.input.x);
            let cy = i64::from(self.input.y);
            let target = cy * 1364 + (cx + 24) * 4;
            if target >= 0 {
                let target = target as u32;
                if next >= target && self.previous < target {
                    // target >= 0 implies cy >= 0 for the clamped crosshair.
                    hit = Some((cy as u16, ((cx + 24) * 4) as u32));
                }
            }
        }
        self.previous = next;
        hit
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct ControllerPort {
    device: PortDevice,
    gamepad: u16,
    gamepad_shift: u16,
    latched: bool,
    multitap: MultitapState,
    mouse: MouseState,
    scope: SuperScopeState,
}

impl ControllerPort {
    const fn new() -> Self {
        Self {
            device: PortDevice::Gamepad,
            gamepad: 0,
            gamepad_shift: 0,
            latched: false,
            multitap: MultitapState::new(),
            mouse: MouseState::new(),
            scope: SuperScopeState::new(),
        }
    }

    fn reset_runtime(&mut self) {
        self.gamepad_shift = 0;
        self.latched = false;
        self.multitap.reset_runtime();
        self.mouse.reset_runtime();
        self.scope.reset_runtime();
    }

    fn clear_host_input(&mut self) {
        // Only host-held peripheral input is cleared. A Gamepad's serial
        // shift register and latch are emulated console state: reloading a
        // state calls this on every port even when the device did not
        // change, and must not drop the bits already latched. Device changes
        // and machine reset go through `reset_runtime` instead.
        self.mouse.clear_host_input();
        self.scope.clear_host_input();
    }

    fn apply_latch(&mut self, combined: bool) {
        if self.latched == combined {
            return;
        }
        self.latched = combined;
        match self.device {
            // ares `Gamepad::latch` resets the serial counter on a latch
            // transition; load the shared shift register on the rising edge.
            PortDevice::Gamepad => {
                // ares `Gamepad::latch` resets the serial counter on any
                // latch transition and latches the current buttons on the
                // falling edge; loading both edges keeps the shift register
                // in sync for the next serial read.
                self.gamepad_shift = self.gamepad;
            }
            PortDevice::SuperMultitap => self.multitap.latch(),
            PortDevice::Mouse => self.mouse.latch(combined),
            PortDevice::SuperScope => self.scope.latch(combined),
        }
    }

    fn data(&mut self, iobit: bool, vdisp: u16) -> u8 {
        match self.device {
            PortDevice::Gamepad => {
                // data1 is the serial button line; data2 is low for a pad.
                // ares `Gamepad::data` returns the live B input while latched.
                if self.latched {
                    return u8::from(self.gamepad & 0x8000 != 0);
                }
                let bits = u8::from(self.gamepad_shift & 0x8000 != 0);
                self.gamepad_shift = (self.gamepad_shift << 1) | 1;
                bits
            }
            PortDevice::SuperMultitap => self.multitap.data(self.latched, iobit),
            PortDevice::Mouse => self.mouse.data(),
            PortDevice::SuperScope => self.scope.data(vdisp),
        }
    }
}

/// State of the controller ports and CPU-side I/O registers.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CpuIo {
    ports: [ControllerPort; 2],
    /// `$4200` bit 0.
    auto_poll: bool,
    auto_counter: u8,
    auto_latch: bool,
    cpu_latch: bool,
    auto_joy1: u16,
    auto_joy2: u16,
    auto_joy3: u16,
    auto_joy4: u16,
    /// Active display height used by the Super Scope's offscreen test.
    vdisp: u16,
    math: MathUnit,
    /// `$4207/$4208`: horizontal IRQ compare value in dots.
    htime: u16,
    /// `$4209/$420A`: vertical IRQ compare line.
    vtime: u16,
    /// `$4201` WRIO: bit 7 enables `$2137` counter latching.
    pio: u8,
    /// `$4200` bits 4/5.
    h_irq: bool,
    v_irq: bool,
    /// Latched IRQ condition, cleared by reading `$4211`.
    irq_flag: bool,
    /// Previous state of the IRQ compare condition, for edge detection.
    irq_condition: bool,
    /// Unspent master clocks for the once-per-six-clocks math unit.
    math_clock_remainder: u32,
    /// Unspent master clocks for the 128-clock auto-poll edges.
    joy_clock_remainder: u32,
}

impl CpuIo {
    /// Create idle controller ports with no buttons pressed.
    pub const fn new() -> Self {
        Self {
            ports: [ControllerPort::new(), ControllerPort::new()],
            auto_poll: false,
            auto_counter: 33,
            auto_latch: false,
            cpu_latch: false,
            auto_joy1: 0,
            auto_joy2: 0,
            auto_joy3: 0,
            auto_joy4: 0,
            vdisp: 225,
            // ares `CPU::IO`: `n8 pio = 0xff`. Bit 7 enables $213C/$213D
            // counter latching, so it powers up *set* and $2137 reads latch
            // the beam position until software clears it.
            pio: 0xFF,
            math: MathUnit {
                // $4202-$4206 power on as $FF/$FF/$FFFF/$FF (anomie regs.txt and
                // fullsnes agree; toggling a comparator against 0 would differ).
                multiplicand: 0xFF,
                multiplier: 0xFF,
                dividend: 0xFFFF,
                divisor: 0xFF,
                multiply_counter: 0,
                divide_counter: 0,
                shift: 0,
                quotient: 0,
                product: 0,
            },
            // Power-on HTIME/VTIME are $1FF: past the end of both a line and a
            // frame, so no comparator can match until software programs them.
            // $0000 would match every frame (AccuracySNES G1.19).
            htime: 0x1FF,
            vtime: 0x1FF,
            h_irq: false,
            v_irq: false,
            irq_flag: false,
            irq_condition: false,
            math_clock_remainder: 0,
            joy_clock_remainder: 0,
        }
    }

    /// Select the device attached to physical port `port` (`0` or `1`).
    ///
    /// Changing the device resets that port's serial/mutable runtime state
    /// while keeping host-held inputs. Standard gamepads are the default.
    pub fn set_port_device(&mut self, port: usize, device: PortDevice) {
        if port < self.ports.len() && self.ports[port].device != device {
            self.ports[port].device = device;
            self.ports[port].reset_runtime();
            // Reapply the active latch so a port switched while the strobe is
            // held sees the new device's latched state immediately.
            self.apply_latches();
        }
    }

    /// Clears host-held input on physical port `port` (`0` or `1`).
    ///
    /// Used when the host switches the port's device or reloads a state: the
    /// accumulated mouse motion and held mouse buttons are cleared and the
    /// Super Scope returns to its neutral position/buttons, while the attached
    /// device, the mouse sensitivity and the emulated Gamepad/Multitap serial
    /// latch and shift register are kept.
    pub fn reset_host_input(&mut self, port: usize) {
        if let Some(port) = self.ports.get_mut(port) {
            port.clear_host_input();
        }
    }

    /// Resets a port's dormant Mouse to its power-on state.
    ///
    /// Clears the mouse's host-held motion/buttons, emulated report runtime
    /// and sensitivity setting without touching the attached device. Used at
    /// netplay startup so a local Mouse preference or leftover report cannot
    /// leak into the serialized state two peers compare.
    pub fn normalize_dormant_mouse(&mut self, port: usize) {
        if let Some(port) = self.ports.get_mut(port) {
            port.mouse = MouseState::new();
        }
    }

    /// Device attached to physical port `port` (`0` or `1`).
    pub fn port_device(&self, port: usize) -> PortDevice {
        self.ports
            .get(port)
            .map_or(PortDevice::Gamepad, |port| port.device)
    }

    /// Set the buttons held on a controller port (`0` or `1`).
    ///
    /// Bits use the [`button`] layout, which matches the auto-poll registers.
    /// This is the standard-gamepad input path kept for `unko_core::Core`.
    pub fn set_joypad(&mut self, port: usize, state: u16) {
        let index = usize::from(port != 0);
        self.ports[index].gamepad = state;
    }

    /// Buttons held on a controller port (`0` or `1`).
    pub const fn joypad(&self, port: usize) -> u16 {
        let index = if port == 0 { 0 } else { 1 };
        self.ports[index].gamepad
    }

    /// Set the buttons for one of the Super Multitap's four internal pads.
    ///
    /// `port` is the physical port holding the multitap; `slot` is `0..=3`.
    /// The first pair (slots 0/1) is selected when the port's iobit is high
    /// (the power-on state), and slots 2/3 when it is low.
    pub fn set_multitap_joypad(&mut self, port: usize, slot: usize, state: u16) {
        if port < self.ports.len() && slot < 4 {
            self.ports[port].multitap.pads[slot] = state;
        }
    }

    /// Buttons currently set for one of the Super Multitap's internal pads.
    pub fn multitap_joypad(&self, port: usize, slot: usize) -> u16 {
        self.ports
            .get(port)
            .filter(|_| slot < 4)
            .map_or(0, |port| port.multitap.pads[slot])
    }

    /// Adds mouse motion and buttons since the previous latch.
    ///
    /// `dx` and `dy` are in mouse counts; `dx` is positive to the right and
    /// `dy` positive down (ares `Mouse::latch` convention). Motion accumulates
    /// until the mouse's latch edge consumes it, and is reported as
    /// sign-magnitude with 7-bit clamped magnitudes scaled by the sensitivity.
    pub fn set_mouse(&mut self, port: usize, dx: i32, dy: i32, left: bool, right: bool) {
        if let Some(port) = self.ports.get_mut(port) {
            port.mouse.update(dx, dy, left, right);
        }
    }

    /// Sets the mouse sensitivity directly.
    ///
    /// Reading the port while the latch is high still cycles the setting, as
    /// the hardware does.
    pub fn set_mouse_sensitivity(&mut self, port: usize, sensitivity: MouseSensitivity) {
        if let Some(port) = self.ports.get_mut(port) {
            port.mouse.sensitivity = sensitivity;
        }
    }

    /// Current mouse sensitivity for a port (Slow for an invalid port).
    pub fn mouse_sensitivity(&self, port: usize) -> MouseSensitivity {
        self.ports
            .get(port)
            .map_or(MouseSensitivity::Slow, |port| port.mouse.sensitivity)
    }

    /// Replaces all input fields of a Super Scope.
    ///
    /// The crosshair is clamped to the documented `-16..=272` by
    /// `-16..=256` range; an offscreen position makes the serial report's
    /// offscreen bit active and suppresses the trigger bit.
    pub fn set_super_scope(&mut self, port: usize, input: SuperScopeInput) {
        if let Some(port) = self.ports.get_mut(port) {
            let x = i32::from(input.x).clamp(-16, 272) as i16;
            let y = i32::from(input.y).clamp(-16, 256) as i16;
            port.scope.input = SuperScopeInput { x, y, ..input };
            port.scope.offscreen = port.scope.is_offscreen(self.vdisp);
        }
    }

    /// Current Super Scope input fields (defaults when the port has no scope).
    pub fn super_scope(&self, port: usize) -> SuperScopeInput {
        self.ports
            .get(port)
            .map_or_else(SuperScopeInput::default, |port| port.scope.input)
    }

    /// Sets the Super Scope crosshair position in screen pixels.
    pub fn set_super_scope_position(&mut self, port: usize, x: i16, y: i16) {
        if let Some(port) = self.ports.get_mut(port) {
            let x = i32::from(x).clamp(-16, 272) as i16;
            let y = i32::from(y).clamp(-16, 256) as i16;
            port.scope.input.x = x;
            port.scope.input.y = y;
            port.scope.offscreen = port.scope.is_offscreen(self.vdisp);
        }
    }

    /// Sets the Super Scope trigger button.
    pub fn set_super_scope_trigger(&mut self, port: usize, pressed: bool) {
        if let Some(port) = self.ports.get_mut(port) {
            port.scope.input.trigger = pressed;
        }
    }

    /// Sets the Super Scope cursor button (level sensitive).
    pub fn set_super_scope_cursor(&mut self, port: usize, pressed: bool) {
        if let Some(port) = self.ports.get_mut(port) {
            port.scope.input.cursor = pressed;
        }
    }

    /// Sets the Super Scope pause button (edge sensitive).
    pub fn set_super_scope_pause(&mut self, port: usize, pressed: bool) {
        if let Some(port) = self.ports.get_mut(port) {
            port.scope.input.pause = pressed;
        }
    }

    /// Sets the Super Scope turbo switch (edge-toggled state).
    pub fn set_super_scope_turbo(&mut self, port: usize, pressed: bool) {
        if let Some(port) = self.ports.get_mut(port) {
            port.scope.input.turbo = pressed;
        }
    }

    /// Updates the active display height used by the Super Scope offscreen
    /// test. `Snes` calls this from the PPU's `vdisp()`.
    pub fn set_vdisp(&mut self, vdisp: u16) {
        self.vdisp = vdisp;
        for port in &mut self.ports {
            port.scope.offscreen = port.scope.is_offscreen(vdisp);
        }
    }

    /// `$4201` WRIO (bit 7 gates `$2137` counter latching).
    pub const fn pio(&self) -> u8 {
        self.pio
    }

    /// Raw auto-poll counter (debug: 33 means idle).
    pub const fn auto_poll_counter(&self) -> u8 {
        self.auto_counter
    }

    /// Whether auto-polling is running (`$4212` bit 0).
    pub const fn auto_poll_busy(&self) -> bool {
        self.auto_poll && self.auto_counter < 33
    }

    /// Latched auto-poll results, packed as `$4218`/`$4219`.
    pub const fn auto_poll_joy1(&self) -> u16 {
        self.auto_joy1
    }

    /// Second controller's auto-poll result.
    pub const fn auto_poll_joy2(&self) -> u16 {
        self.auto_joy2
    }

    /// Third controller's auto-poll result (multitap or absent second line).
    pub const fn auto_poll_joy3(&self) -> u16 {
        self.auto_joy3
    }

    /// Fourth controller's auto-poll result (multitap or absent second line).
    pub const fn auto_poll_joy4(&self) -> u16 {
        self.auto_joy4
    }

    /// Reset to the power-on state, preserving the attached controllers and
    /// their host-held inputs.
    pub fn reset(&mut self) {
        let mut ports = self.ports.clone();
        for port in &mut ports {
            port.reset_runtime();
        }
        *self = Self::new();
        self.ports = ports;
    }

    /// Start one hardware auto-poll sequence (called at vblank).
    pub fn begin_auto_poll(&mut self) {
        if !self.auto_poll {
            return;
        }
        self.auto_counter = 0;
        self.joy_clock_remainder = 0;
        self.auto_joy1 = 0;
        self.auto_joy2 = 0;
        self.auto_joy3 = 0;
        self.auto_joy4 = 0;
        self.auto_latch = true;
        self.apply_latches();
    }

    /// Advance the hardware multiply/divide unit by `clocks` master clocks.
    pub fn step_math(&mut self, clocks: u32) {
        self.math_clock_remainder += clocks;
        let cycles = self.math_clock_remainder / 6;
        self.math_clock_remainder %= 6;
        for _ in 0..cycles {
            self.math.step();
        }
    }

    /// Advance the auto-poll and math counters by `clocks` master clocks.
    ///
    /// The SNES system drives the auto-poll with `auto_poll_edge` on the exact
    /// 128-clock CPU counter edges (`counter_cpu & 127 == 0`) and calls
    /// `step_math` for the multiply/divide unit. This combined helper remains
    /// for standalone `CpuIo` callers and unit tests.
    pub fn step(&mut self, clocks: u32) {
        self.step_math(clocks);
        if self.auto_counter >= 33 {
            self.joy_clock_remainder = 0;
            return;
        }
        // Hardware shifts one bit every 256 master clocks and samples it on the
        // preceding 128-clock edge; approximate that with one 128-clock tick
        // per bit pair.
        self.joy_clock_remainder += clocks;
        let ticks = self.joy_clock_remainder / 128;
        self.joy_clock_remainder %= 128;
        for _ in 0..ticks {
            self.auto_poll_edge();
        }
    }

    fn apply_latches(&mut self) {
        let combined = self.cpu_latch || self.auto_latch;
        for port in &mut self.ports {
            port.apply_latch(combined);
        }
    }

    /// One ares `CPU::joypadEdge` tick, called when `counter.cpu & 127 == 0`.
    ///
    /// Starting a new sequence is decided by the caller from the CPU counter
    /// and PPU position; this drains an already-started poll.
    pub fn auto_poll_edge(&mut self) {
        if self.auto_counter >= 33 {
            return;
        }
        self.auto_counter = self.auto_counter.saturating_add(1);
        if self.auto_counter >= 33 {
            return;
        }
        if self.auto_counter == 1 {
            self.auto_latch = false;
            self.apply_latches();
            return;
        }
        // Bits are shifted in from counter 2 onward, one per two ticks.
        // Auto-poll and manual $4016/$4017 reads share the controller's
        // serial shift state, as on hardware and in ares.
        if self.auto_counter >= 2 && self.auto_counter & 1 == 0 {
            let iobit0 = self.pio & 0x40 != 0;
            let iobit1 = self.pio & 0x80 != 0;
            let vdisp = self.vdisp;
            let data0 = self.ports[0].data(iobit0, vdisp);
            let data1 = self.ports[1].data(iobit1, vdisp);
            self.auto_joy1 = (self.auto_joy1 << 1) | u16::from(data0 & 1);
            self.auto_joy3 = (self.auto_joy3 << 1) | u16::from((data0 >> 1) & 1);
            self.auto_joy2 = (self.auto_joy2 << 1) | u16::from(data1 & 1);
            self.auto_joy4 = (self.auto_joy4 << 1) | u16::from((data1 >> 1) & 1);
        }
    }

    /// Poll the Super Scope light sensor for the current PPU beam position.
    ///
    /// Only a Super Scope on physical port 2 (index `1`) can latch the PPU
    /// counters through iobit; this returns the crossing position `(line,
    /// hcounter)` when that happened so the caller can latch it. Port 1's
    /// iobit is unrelated to the PPU counters.
    pub(crate) fn poll_super_scope(&mut self, line: u16, hcounter: u32) -> Option<(u16, u32)> {
        let vdisp = self.vdisp;
        let mut pio = self.pio;
        let mut latch = None;
        for (index, port) in self.ports.iter_mut().enumerate() {
            if port.device != PortDevice::SuperScope {
                continue;
            }
            if let Some(crossing) = port.scope.poll_beam(line, hcounter, vdisp) {
                if index == 1 {
                    // ares iobit(0); iobit(1): the falling edge latches the PPU
                    // counters only when WRIO bit 7 was already high, and the
                    // rising edge leaves the iobit pin high.
                    if pio & 0x80 != 0 {
                        latch = Some(crossing);
                    }
                    pio |= 0x80;
                } else {
                    pio |= 0x40;
                }
            }
        }
        self.pio = pio;
        latch
    }

    /// Whether the H/V IRQ comparator flag is currently latched.
    pub fn irq_asserted(&self) -> bool {
        self.irq_flag
    }

    /// Poll the H/V IRQ comparator for the current PPU position.
    ///
    /// The comparator fires on the rising edge of the compare condition, then
    /// the flag stays latched until `$4211` is read.
    /// Poll the H/V IRQ comparator at `hcounter` master clocks into the line.
    ///
    /// ares `irqPoll`: the H comparator is sampled ten master clocks before the
    /// counter read, and `$4207/$4208` store `4 * (dot + 1)` clocks.
    pub fn poll_irq(&mut self, line: u16, hcounter: u32) -> bool {
        let v_match = !self.v_irq || line == self.vtime;
        let target = (u32::from(self.htime) + 1) * 4;
        // ares `CPU::irqPoll`: H=0 is held for two polls, so HTIME=0 (ares'
        // stored value 4) compares the hcounter six clocks back rather than
        // ten and fires one poll earlier than HTIME>=1. Unko stores the raw
        // dot register, so that case is `htime == 0`.
        let delay = if self.htime == 0 { 6 } else { 10 };
        let h_match = !self.h_irq || hcounter.saturating_sub(delay) == target;
        let condition = (self.h_irq || self.v_irq) && v_match && h_match;
        if condition && !self.irq_condition {
            self.irq_flag = true;
        }
        self.irq_condition = condition;
        self.irq_flag
    }

    /// Read a CPU I/O register in `$4016-$4017` or `$4210-$421F`.
    pub fn read(&mut self, address: u16) -> Option<u8> {
        let value = match address {
            0x4016 => {
                // JOYSER0: bit 0 is controller port 1's serial data line;
                // bit 1 is port 1's *second* data line, which a standard
                // gamepad leaves low (ares `ControllerPort1::data()`).
                let iobit = self.pio & 0x40 != 0;
                self.ports[0].data(iobit, self.vdisp)
            }
            0x4017 => {
                // JOYSER1: bit 0 is controller port 2's serial data line,
                // bit 1 its second data line, and bits 2-4 are tied to
                // ground (ares `CPU::readCPU`).
                let iobit = self.pio & 0x80 != 0;
                let bits = self.ports[1].data(iobit, self.vdisp);
                0b0001_1100 | bits
            }
            0x4210 => 0x02,
            0x4211 => {
                let value = if self.irq_flag { 0x80 } else { 0 };
                self.irq_flag = false;
                value
            }
            0x4212 => (u8::from(self.auto_poll_busy())) | 0x40,
            0x4213 => {
                // RDIO: the WRIO output pins are open-collector, so with
                // nothing driving them low the latch written to $4201 reads
                // back unchanged (AccuracySNES F1.14).
                self.pio
            }
            0x4214..=0x4217 => self.math.read(address),
            0x4218 => self.auto_joy1 as u8,
            0x4219 => (self.auto_joy1 >> 8) as u8,
            0x421A => self.auto_joy2 as u8,
            0x421B => (self.auto_joy2 >> 8) as u8,
            0x421C => self.auto_joy3 as u8,
            0x421D => (self.auto_joy3 >> 8) as u8,
            0x421E => self.auto_joy4 as u8,
            0x421F => (self.auto_joy4 >> 8) as u8,
            _ => return None,
        };
        Some(value)
    }

    /// Write a CPU I/O register in `$4016` or `$4200-$4206`.
    pub fn write(&mut self, address: u16, value: u8) {
        match address {
            0x4016 => {
                self.cpu_latch = value & 0x01 != 0;
                self.apply_latches();
                // ares `Gamepad::latch` reloads the serial shift register on
                // every strobe-high write, not only on the low-to-high edge:
                // `apply_latch` early-returns when the latch level is
                // unchanged, so reload explicitly while the strobe is high.
                if value & 0x01 != 0 {
                    for port in &mut self.ports {
                        if port.device == PortDevice::Gamepad {
                            port.gamepad_shift = port.gamepad;
                        }
                    }
                }
            }
            0x4200 => {
                self.auto_poll = value & 0x01 != 0;
                self.h_irq = value & 0x10 != 0;
                self.v_irq = value & 0x20 != 0;
                if !self.h_irq && !self.v_irq {
                    self.irq_flag = false;
                    self.irq_condition = false;
                }
            }
            0x4201 => self.pio = value,
            0x4207 => self.htime = (self.htime & 0x100) | u16::from(value),
            0x4208 => self.htime = (self.htime & 0x0FF) | (u16::from(value & 0x01) << 8),
            0x4209 => self.vtime = (self.vtime & 0x100) | u16::from(value),
            0x420A => self.vtime = (self.vtime & 0x0FF) | (u16::from(value & 0x01) << 8),
            0x4202..=0x4206 => self.math.write(address, value),
            _ => {}
        }
    }
}

impl Default for CpuIo {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strobe(io: &mut CpuIo) {
        io.write(0x4016, 1);
        io.write(0x4016, 0);
    }

    fn read_serial_bits(io: &mut CpuIo, address: u16, count: usize) -> u32 {
        let mut value = 0u32;
        for _ in 0..count {
            value = (value << 1) | u32::from(io.read(address).unwrap() & 1);
        }
        value
    }

    fn finish_auto_poll(io: &mut CpuIo) {
        io.write(0x4200, 1);
        io.begin_auto_poll();
        for _ in 0..64 {
            io.step(128);
        }
    }

    #[test]
    fn serial_read_returns_the_button_order() {
        let mut io = CpuIo::new();
        io.set_joypad(0, button::B | button::START | button::R);
        io.write(0x4016, 1);
        io.write(0x4016, 0);
        let mut bits = 0u16;
        for _ in 0..16 {
            bits = (bits << 1) | u16::from(io.read(0x4016).unwrap() & 1);
        }
        assert_eq!(bits, button::B | button::START | button::R);
        // After sixteen bits the port returns ones.
        assert_eq!(io.read(0x4016).unwrap() & 1, 1);
    }

    #[test]
    fn reset_host_input_keeps_the_latched_gamepad_shift_register() {
        // Reloading a state calls reset_host_input on both ports even when the
        // device did not change. That clears only host-held Mouse/Super Scope
        // input, so a Gamepad's latch and serial shift register survive.
        let mut io = CpuIo::new();
        io.set_joypad(0, button::B | button::START | button::R);
        strobe(&mut io);
        let head = read_serial_bits(&mut io, 0x4016, 3);
        io.reset_host_input(0);
        let tail = read_serial_bits(&mut io, 0x4016, 13);
        assert_eq!(
            (head << 13) | tail,
            u32::from(button::B | button::START | button::R),
            "the serial shift register keeps its remaining latched bits"
        );
        // The latch bit survives too, so the next strobe reloads the pad.
        strobe(&mut io);
        assert_eq!(
            read_serial_bits(&mut io, 0x4016, 16) as u16,
            button::B | button::START | button::R
        );

        // Mouse and Super Scope host input is still cleared.
        let mut mouse = CpuIo::new();
        mouse.set_port_device(0, PortDevice::Mouse);
        mouse.set_mouse(0, 40, -25, true, true);
        mouse.reset_host_input(0);
        strobe(&mut mouse);
        assert_eq!(
            read_serial_bits(&mut mouse, 0x4016, 32),
            0x0001_0000,
            "mouse motion and buttons are host input and are cleared"
        );
        let mut scope = CpuIo::new();
        scope.set_port_device(1, PortDevice::SuperScope);
        scope.set_super_scope_position(1, 64, 48);
        scope.set_super_scope_trigger(1, true);
        scope.reset_host_input(1);
        let input = scope.super_scope(1);
        assert!(!input.trigger);
        assert_eq!(input.x, SuperScopeInput::DEFAULT.x);
    }

    #[test]
    fn normalize_dormant_mouse_restores_the_power_on_state() {
        let mut io = CpuIo::new();
        io.set_port_device(0, PortDevice::Mouse);
        io.set_mouse_sensitivity(0, MouseSensitivity::Fast);
        io.set_mouse(0, 40, -25, true, true);
        strobe(&mut io);
        let _ = read_serial_bits(&mut io, 0x4016, 8);
        io.set_port_device(0, PortDevice::Gamepad);
        io.normalize_dormant_mouse(0);
        assert_eq!(io.port_device(0), PortDevice::Gamepad);
        assert_eq!(io.ports[0].mouse, MouseState::new());
    }

    #[test]
    fn reset_host_input_keeps_the_mouse_latch_level() {
        let mut io = CpuIo::new();
        io.set_port_device(0, PortDevice::Mouse);
        io.set_mouse_sensitivity(0, MouseSensitivity::Slow);
        // Hold the strobe high so the mouse latch is active.
        io.write(0x4016, 1);
        io.reset_host_input(0);
        // Reading while the strobe is high must still cycle the sensitivity;
        // a cleared mouse latch would report serial bits instead.
        assert_eq!(io.read(0x4016), Some(0));
        assert_eq!(io.mouse_sensitivity(0), MouseSensitivity::Normal);
        // The latch is still in sync with the port: releasing and re-latching
        // returns to a low-latch serial report, not a stuck high-latch cycle.
        io.write(0x4016, 0);
        assert_eq!(io.mouse_sensitivity(0), MouseSensitivity::Normal);
        // Bit 11 carries sensitivity code 1 (Normal), bit 15 is the constant.
        assert_eq!(read_serial_bits(&mut io, 0x4016, 32), 0x0011_0000);
    }

    #[test]
    fn reset_host_input_preserves_the_mouse_serial_position() {
        // Reading half a neutral mouse report leaves the serial counter at
        // bit 16. A same-device state load clears host input without rewinding
        // the counter, so the second half is the zero-motion half (0x0000),
        // not a replay of the first half's constant bit 15 (0x0001).
        let mut io = CpuIo::new();
        io.set_port_device(0, PortDevice::Mouse);
        strobe(&mut io);
        assert_eq!(
            read_serial_bits(&mut io, 0x4016, 16),
            0x0001,
            "first half of a neutral report"
        );
        io.reset_host_input(0);
        assert_eq!(
            read_serial_bits(&mut io, 0x4016, 16),
            0x0000,
            "second half continues at bit 16 instead of replaying the report"
        );
    }

    #[test]
    fn auto_poll_packs_the_same_bits() {
        let mut io = CpuIo::new();
        io.set_joypad(0, button::A | button::LEFT);
        io.write(0x4200, 1);
        io.begin_auto_poll();
        for _ in 0..64 {
            io.step(128);
        }
        assert_eq!(io.auto_poll_joy1(), button::A | button::LEFT);
        assert!(!io.auto_poll_busy());
    }

    #[test]
    fn auto_poll_with_the_strobe_high_reads_current_buttons() {
        // ares `Gamepad::data` returns the current B input while latched, so a
        // button pressed after the strobe was already raised is still seen by
        // a hardware auto-poll that runs with the strobe held high.
        let mut io = CpuIo::new();
        io.write(0x4016, 1);
        io.set_joypad(0, button::B);
        io.write(0x4200, 1);
        io.begin_auto_poll();
        for _ in 0..64 {
            io.step(128);
        }
        assert_eq!(io.auto_poll_joy1(), 0xFFFF);
        assert!(!io.auto_poll_busy());

        // The falling latch edge also captures the current buttons.
        let mut manual = CpuIo::new();
        manual.write(0x4016, 1);
        manual.set_joypad(0, button::B | button::A);
        manual.write(0x4016, 0);
        assert_eq!(
            read_serial_bits(&mut manual, 0x4016, 16) as u16,
            button::B | button::A
        );
    }

    #[test]
    fn auto_poll_and_manual_reads_share_the_gamepad_shift_register() {
        // Auto-polling shifts the same serial counter that $4016/$4017 read,
        // as in ares (`Gamepad::data` advances one shared `counter`). After a
        // full 16-bit poll the port therefore idles at 1 for manual reads.
        let mut io = CpuIo::new();
        io.set_joypad(0, button::B | button::A);
        finish_auto_poll(&mut io);
        assert_eq!(io.auto_poll_joy1(), button::B | button::A);
        assert_eq!(io.read(0x4016).unwrap() & 0x03, 0x01);

        // Conversely, manual reads that leave the shift register partway
        // through are reset by the auto-poll latch so the poll still sees all
        // sixteen bits from the start.
        let mut io = CpuIo::new();
        io.set_joypad(0, button::B | button::START | button::R);
        io.write(0x4016, 1);
        io.write(0x4016, 0);
        assert_eq!(io.read(0x4016).unwrap() & 1, 1, "first manual bit is B");
        finish_auto_poll(&mut io);
        assert_eq!(io.auto_poll_joy1(), button::B | button::START | button::R);
    }

    #[test]
    fn standard_gamepad_second_data_lines_read_low() {
        let mut io = CpuIo::new();
        io.set_joypad(0, button::B);
        io.set_joypad(1, button::B | button::Y);
        finish_auto_poll(&mut io);
        assert_eq!(io.auto_poll_joy1(), button::B);
        assert_eq!(io.auto_poll_joy2(), button::B | button::Y);
        // A standard gamepad leaves the D1/data2 line unconnected; the console
        // reads it low. JOY3/JOY4 and the serial $4016/$4017 data2 bits are 0.
        assert_eq!(io.auto_poll_joy3(), 0);
        assert_eq!(io.auto_poll_joy4(), 0);
        assert_eq!(io.read(0x421C).unwrap(), 0);
        assert_eq!(io.read(0x421D).unwrap(), 0);
        assert_eq!(io.read(0x421E).unwrap(), 0);
        assert_eq!(io.read(0x421F).unwrap(), 0);
        strobe(&mut io);
        assert_eq!(io.read(0x4016).unwrap() & 0x03, 0x01);
        assert_eq!(io.read(0x4017).unwrap() & 0x1F, 0x1D);
    }

    #[test]
    fn v_irq_fires_once_per_frame() {
        let mut io = CpuIo::new();
        // HTIME/VTIME power on at $1FF, so both bytes must be programmed:
        // writing only the low byte leaves the high bit set.
        io.write(0x420A, 0);
        io.write(0x4209, 100);
        io.write(0x4200, 0x20);
        assert!(!io.poll_irq(99, 0));
        assert!(io.poll_irq(100, 0));
        assert!(io.read(0x4211).unwrap() & 0x80 != 0);
        // Acknowledged; the same line no longer asserts until the next frame.
        assert!(!io.poll_irq(100, 1));
        assert!(!io.poll_irq(101, 0));
    }

    #[test]
    fn h_irq_at_dot_zero_matches_one_poll_earlier() {
        // ares `CPU::irqPoll`: `io.htime == 4` (raw HTIME=0) samples
        // `hcounter(6)` instead of `hcounter(10)` because H=0 is held for two
        // polls. Target is 4, so the match lands at hcounter 10, not 14.
        let mut io = CpuIo::new();
        io.write(0x4208, 0);
        io.write(0x4207, 0);
        io.write(0x420A, 0);
        io.write(0x4209, 120);
        io.write(0x4200, 0x30);
        assert!(!io.poll_irq(120, 6));
        assert!(io.poll_irq(120, 10));
        assert!(io.read(0x4211).unwrap() & 0x80 != 0);

        // A non-zero HTIME keeps the ten-clock delay: target 8 at hcounter 18.
        let mut io = CpuIo::new();
        io.write(0x4208, 0);
        io.write(0x4207, 1);
        io.write(0x420A, 0);
        io.write(0x4209, 120);
        io.write(0x4200, 0x30);
        assert!(!io.poll_irq(120, 14));
        assert!(io.poll_irq(120, 18));
    }

    #[test]
    fn h_and_v_irq_match_one_dot() {
        let mut io = CpuIo::new();
        io.write(0x4208, 0);
        io.write(0x4207, 50);
        io.write(0x420A, 0);
        io.write(0x4209, 120);
        io.write(0x4200, 0x30);
        // ares fires when hcounter - 10 == 4 * (htime + 1) = 204.
        assert!(!io.poll_irq(120, 213));
        assert!(io.poll_irq(120, 214));
        assert!(io.read(0x4211).unwrap() & 0x80 != 0);
        assert!(!io.poll_irq(120, 215));
    }

    #[test]
    fn multiply_takes_eight_cycles() {
        let mut io = CpuIo::new();
        io.write(0x4202, 0x05);
        io.write(0x4203, 0x07);
        assert_eq!(io.read(0x4216).unwrap(), 0);
        for _ in 0..8 {
            io.step(6);
        }
        assert_eq!(io.read(0x4216).unwrap(), 0x23);
        assert_eq!(io.read(0x4217).unwrap(), 0);
    }

    #[test]
    fn divide_takes_sixteen_cycles() {
        let mut io = CpuIo::new();
        io.write(0x4204, 0x64);
        io.write(0x4205, 0x00);
        io.write(0x4206, 0x07);
        for _ in 0..16 {
            io.step(6);
        }
        // 100 / 7 = 14 remainder 2. `$4214` reads the quotient and `$4216`
        // the remainder, matching ares `rddiv`/`rdmpy`.
        assert_eq!(io.read(0x4214).unwrap(), 14);
        assert_eq!(io.read(0x4216).unwrap(), 2);
    }

    #[test]
    fn multitap_serial_uses_detection_and_iobit_pairs() {
        let mut io = CpuIo::new();
        io.set_port_device(0, PortDevice::SuperMultitap);
        let pads = [
            button::B | button::START,
            button::A | button::LEFT,
            button::Y | button::R,
            button::X | button::DOWN,
        ];
        for (slot, bits) in pads.iter().enumerate() {
            io.set_multitap_joypad(0, slot, *bits);
        }

        io.write(0x4016, 1);
        assert_eq!(
            io.read(0x4016).unwrap() & 0x03,
            0x02,
            "latched multitap presents the 0b10 detection signature"
        );
        io.write(0x4016, 0);
        let mut first = 0u16;
        let mut second = 0u16;
        for _ in 0..16 {
            let value = io.read(0x4016).unwrap();
            first = (first << 1) | u16::from(value & 1);
            second = (second << 1) | u16::from((value >> 1) & 1);
        }
        assert_eq!(first, pads[0], "iobit high maps slots 0/1 to data1/data2");
        assert_eq!(second, pads[1]);
        assert_eq!(io.read(0x4016).unwrap() & 0x03, 0x03);

        // Clear port 1's iobit (bit 6): the pair switches to slots 2/3.
        io.write(0x4201, 0xBF);
        strobe(&mut io);
        let mut third = 0u16;
        let mut fourth = 0u16;
        for _ in 0..16 {
            let value = io.read(0x4016).unwrap();
            third = (third << 1) | u16::from(value & 1);
            fourth = (fourth << 1) | u16::from((value >> 1) & 1);
        }
        assert_eq!(third, pads[2], "iobit low maps slots 2/3 to data1/data2");
        assert_eq!(fourth, pads[3]);
    }

    #[test]
    fn multitap_auto_poll_maps_pairs_to_joy_registers() {
        let mut io = CpuIo::new();
        io.set_port_device(0, PortDevice::SuperMultitap);
        io.set_port_device(1, PortDevice::SuperMultitap);
        let p0 = [button::B, button::Y, button::A, button::X];
        let p1 = [button::START, button::SELECT, button::L, button::R];
        for slot in 0..4 {
            io.set_multitap_joypad(0, slot, p0[slot]);
            io.set_multitap_joypad(1, slot, p1[slot]);
        }
        finish_auto_poll(&mut io);
        assert_eq!(io.auto_poll_joy1(), p0[0]);
        assert_eq!(io.auto_poll_joy3(), p0[1]);
        assert_eq!(io.auto_poll_joy2(), p1[0]);
        assert_eq!(io.auto_poll_joy4(), p1[1]);
    }

    #[test]
    fn mouse_serial_report_and_latch_edges() {
        let mut io = CpuIo::new();
        io.set_port_device(0, PortDevice::Mouse);
        io.set_mouse(0, 100, 50, true, false);
        strobe(&mut io);
        let report = read_serial_bits(&mut io, 0x4016, 32);
        assert_eq!(report, 0x0041_3264, "left, slow, +x 100, +y 50");
        assert_eq!(io.read(0x4016).unwrap() & 0x03, 0x01);

        io.set_mouse(0, -10, -5, false, true);
        strobe(&mut io);
        let report = read_serial_bits(&mut io, 0x4016, 32);
        assert_eq!(report, 0x0081_858A, "right, -x 10, -y 5");

        io.set_mouse(0, 0, 0, false, false);
        strobe(&mut io);
        let report = read_serial_bits(&mut io, 0x4016, 32);
        assert_eq!(report, 0x0001_0000, "zero motion has zero direction bits");

        // Motion is accumulated until the latch consumes it.
        io.set_mouse(0, 10, 0, false, false);
        io.set_mouse(0, 5, 0, false, false);
        strobe(&mut io);
        assert_eq!(read_serial_bits(&mut io, 0x4016, 32), 0x0001_000F);
    }

    #[test]
    fn mouse_sensitivity_cycles_and_scales_motion() {
        let mut io = CpuIo::new();
        io.set_port_device(0, PortDevice::Mouse);

        // A read while the latch is high cycles Slow -> Normal and returns 0.
        io.write(0x4016, 1);
        assert_eq!(io.read(0x4016).unwrap() & 0x03, 0x00);
        io.write(0x4016, 0);
        assert_eq!(io.mouse_sensitivity(0), MouseSensitivity::Normal);
        io.set_mouse(0, 8, 0, false, false);
        strobe(&mut io);
        let report = read_serial_bits(&mut io, 0x4016, 32);
        assert_eq!((report >> 16) as u8, 0x11, "normal speed bits 01 + 0001");
        assert_eq!(report as u8, 12, "8 * 1.5 truncates to 12");

        // One more clock selects Fast (2x).
        io.write(0x4016, 1);
        io.read(0x4016).unwrap();
        io.write(0x4016, 0);
        assert_eq!(io.mouse_sensitivity(0), MouseSensitivity::Fast);
        io.set_mouse(0, 8, 0, false, false);
        strobe(&mut io);
        let report = read_serial_bits(&mut io, 0x4016, 32);
        assert_eq!((report >> 16) as u8, 0x21, "fast speed bits 10 + 0001");
        assert_eq!(report as u8, 16, "8 * 2");

        // The host can also set sensitivity directly.
        io.set_mouse_sensitivity(0, MouseSensitivity::Slow);
        io.set_mouse(0, 20, 0, false, false);
        strobe(&mut io);
        let report = read_serial_bits(&mut io, 0x4016, 32);
        assert_eq!((report >> 16) as u8, 0x01);
        assert_eq!(report as u8, 20);
    }

    #[test]
    fn mouse_auto_poll_reads_the_first_sixteen_bits() {
        let mut io = CpuIo::new();
        io.set_port_device(0, PortDevice::Mouse);
        io.set_mouse(0, 100, 50, true, false);
        finish_auto_poll(&mut io);
        assert_eq!(io.auto_poll_joy1(), 0x0041);
        assert_eq!(io.auto_poll_joy3(), 0);
    }

    #[test]
    fn super_scope_serial_bits_and_edge_semantics() {
        let mut io = CpuIo::new();
        io.set_port_device(0, PortDevice::SuperScope);
        io.set_super_scope_position(0, 128, 120);

        // Trigger, cursor, turbo rising edge and pause rising edge all report.
        io.set_super_scope_trigger(0, true);
        io.set_super_scope_cursor(0, true);
        io.set_super_scope_turbo(0, true);
        io.set_super_scope_pause(0, true);
        strobe(&mut io);
        let first = read_serial_bits(&mut io, 0x4016, 8);
        assert_eq!(first as u8, 0xF0);
        assert_eq!(io.read(0x4016).unwrap() & 0x03, 0x01);

        // Cursor stays level sensitive; the turbo switch remains toggled until
        // the next rising edge is sampled.
        io.set_super_scope_trigger(0, false);
        io.set_super_scope_pause(0, false);
        io.set_super_scope_turbo(0, false);
        strobe(&mut io);
        let second = read_serial_bits(&mut io, 0x4016, 8);
        assert_eq!(second as u8, 0x60, "cursor + held turbo switch");

        // A new turbo rising edge toggles the switch off; pause re-triggers.
        io.set_super_scope_turbo(0, true);
        io.set_super_scope_pause(0, true);
        strobe(&mut io);
        let third = read_serial_bits(&mut io, 0x4016, 8);
        assert_eq!(third as u8, 0x50, "cursor + pause edge");
        strobe(&mut io);
        let fourth = read_serial_bits(&mut io, 0x4016, 8);
        assert_eq!(fourth as u8, 0x40, "cursor level, held pause no edge");

        // Offscreen suppresses the trigger and reports the offscreen bit.
        io.set_super_scope_position(0, 256, 120);
        io.set_super_scope_trigger(0, true);
        io.set_super_scope_pause(0, false);
        strobe(&mut io);
        let offscreen = read_serial_bits(&mut io, 0x4016, 8);
        assert_eq!(
            offscreen as u8, 0x42,
            "cursor + offscreen bit, trigger suppressed"
        );
    }

    #[test]
    fn reset_host_input_keeps_the_toggled_super_scope_turbo_switch() {
        // The turbo switch is edge-toggled console state: once a rising edge
        // on the host switch toggles it on, releasing the switch and clearing
        // host input must not clear the enabled state.
        let mut io = CpuIo::new();
        io.set_port_device(0, PortDevice::SuperScope);
        io.set_super_scope_turbo(0, true);
        strobe(&mut io);
        let _ = read_serial_bits(&mut io, 0x4016, 8);
        io.set_super_scope_turbo(0, false);
        io.reset_host_input(0);
        strobe(&mut io);
        let report = read_serial_bits(&mut io, 0x4016, 8) as u8;
        assert_eq!(
            report & 0x20,
            0x20,
            "serial bit 2 still reports the turbo switch enabled"
        );
    }

    #[test]
    fn reset_host_input_keeps_a_pending_super_scope_pause_edge() {
        // A same-device state load mid-report calls clear_host_input with the
        // serial counter restored. A pause edge latched at the start of the
        // report is console state too: clearing host input after three bits
        // have been read must not drop bit 3.
        let mut io = CpuIo::new();
        io.set_port_device(0, PortDevice::SuperScope);
        io.set_super_scope_pause(0, true);
        strobe(&mut io);
        for bit in 0..3 {
            assert_eq!(
                io.read(0x4016).unwrap() & 1,
                0,
                "bit {bit} of a pause-only report is clear"
            );
        }
        io.reset_host_input(0);
        assert_eq!(
            io.read(0x4016).unwrap() & 1,
            0x01,
            "serial bit 3 still reports the pending pause edge"
        );
    }

    #[test]
    fn super_scope_trigger_is_edge_sensitive_without_turbo() {
        let mut io = CpuIo::new();
        io.set_port_device(0, PortDevice::SuperScope);
        io.set_super_scope_trigger(0, true);
        strobe(&mut io);
        assert_eq!(read_serial_bits(&mut io, 0x4016, 8) as u8, 0x80);
        strobe(&mut io);
        assert_eq!(
            read_serial_bits(&mut io, 0x4016, 8) as u8,
            0x00,
            "held trigger does not retrigger without turbo"
        );
        io.set_super_scope_trigger(0, false);
        strobe(&mut io);
        assert_eq!(read_serial_bits(&mut io, 0x4016, 8) as u8, 0x00);
        io.set_super_scope_trigger(0, true);
        strobe(&mut io);
        assert_eq!(read_serial_bits(&mut io, 0x4016, 8) as u8, 0x80);
    }

    #[test]
    fn super_scope_auto_poll_packs_eight_bits_then_ones() {
        let mut io = CpuIo::new();
        io.set_port_device(1, PortDevice::SuperScope);
        io.set_super_scope_trigger(1, true);
        finish_auto_poll(&mut io);
        // Port 2 fills JOY2; the scope's 8 serial bits are followed by ones.
        assert_eq!(io.auto_poll_joy2(), 0x80FF);
        assert_eq!(io.auto_poll_joy4(), 0);
    }

    #[test]
    fn super_scope_beam_crossing_only_on_port_two() {
        let mut io = CpuIo::new();
        io.set_port_device(1, PortDevice::SuperScope);
        io.set_super_scope_position(1, 100, 50);
        // target = 50 * 1364 + (100 + 24) * 4 = 68696.
        assert_eq!(io.poll_super_scope(50, 495), None);
        assert_eq!(io.poll_super_scope(50, 496), Some((50, 496)));
        assert_eq!(io.poll_super_scope(50, 497), None, "crossing fires once");

        let mut port1 = CpuIo::new();
        port1.set_port_device(0, PortDevice::SuperScope);
        port1.set_super_scope_position(0, 100, 50);
        assert_eq!(port1.poll_super_scope(50, 496), None);
        assert_eq!(port1.pio() & 0x40, 0x40, "port 1 iobit ends high");

        let mut offscreen = CpuIo::new();
        offscreen.set_port_device(1, PortDevice::SuperScope);
        offscreen.set_super_scope_position(1, 256, 50);
        assert_eq!(offscreen.poll_super_scope(50, 496), None);

        let mut disabled = CpuIo::new();
        disabled.set_port_device(1, PortDevice::SuperScope);
        disabled.set_super_scope_position(1, 100, 50);
        disabled.write(0x4201, 0x7F); // clear WRIO bit 7
        assert_eq!(
            disabled.poll_super_scope(50, 496),
            None,
            "WRIO bit 7 clear means the iobit edge does not latch counters"
        );
        assert_eq!(disabled.pio() & 0x80, 0x80, "iobit ends high");
    }

    #[test]
    fn device_switch_clears_pending_mouse_motion_and_buttons() {
        let mut io = CpuIo::new();
        io.set_port_device(0, PortDevice::Mouse);
        io.set_mouse(0, 40, -25, true, true);
        // Move to Gamepad and back to Mouse before any latch consumed it.
        io.set_port_device(0, PortDevice::Gamepad);
        io.reset_host_input(0);
        io.set_port_device(0, PortDevice::Mouse);
        io.reset_host_input(0);
        strobe(&mut io);
        let report = read_serial_bits(&mut io, 0x4016, 32);
        assert_eq!(report, 0x0001_0000, "no motion or buttons carried over");

        // An ordinary mouse report still accumulates while a latch is pending.
        io.set_mouse(0, 10, 0, false, false);
        io.set_mouse(0, 5, 0, false, false);
        strobe(&mut io);
        assert_eq!(read_serial_bits(&mut io, 0x4016, 32), 0x0001_000F);

        // A Super Scope keeps its sensitivity-free state but drops held
        // trigger and cursor on a host reset.
        let mut scope = CpuIo::new();
        scope.set_port_device(1, PortDevice::SuperScope);
        scope.set_super_scope_position(1, 64, 48);
        scope.set_super_scope_trigger(1, true);
        scope.set_super_scope_cursor(1, true);
        scope.set_super_scope_pause(1, true);
        scope.reset_host_input(1);
        let input = scope.super_scope(1);
        assert!(!input.trigger && !input.cursor && !input.pause);
        assert_eq!(
            (input.x, input.y),
            (SuperScopeInput::DEFAULT.x, SuperScopeInput::DEFAULT.y)
        );
        strobe(&mut scope);
        assert_eq!(read_serial_bits(&mut scope, 0x4017, 8) as u8, 0x00);
    }

    #[test]
    fn device_switch_does_not_restore_latched_mouse_displacement() {
        // A device switch resets the mouse report runtime but retains the
        // latched axes. Resetting host input after the switch must not
        // recompute the report from those axes and resurrect the old
        // displacement before the next latch.
        let mut io = CpuIo::new();
        io.set_port_device(0, PortDevice::Mouse);
        io.set_mouse_sensitivity(0, MouseSensitivity::Slow);
        io.set_mouse(0, 40, 0, true, false);
        strobe(&mut io);
        assert_eq!(
            read_serial_bits(&mut io, 0x4016, 32),
            0x0041_0028,
            "left button and +x 40 motion"
        );

        // Switch away and back with the strobe low.
        io.set_port_device(0, PortDevice::Gamepad);
        io.reset_host_input(0);
        io.set_port_device(0, PortDevice::Mouse);
        io.reset_host_input(0);

        let mouse = &io.ports[0].mouse;
        assert!(!mouse.direction_x && !mouse.direction_y);
        assert_eq!((mouse.magnitude_x, mouse.magnitude_y), (0, 0));
        assert!(!mouse.left && !mouse.right);
        assert_eq!(
            read_serial_bits(&mut io, 0x4016, 32),
            0x0001_0000,
            "the old displacement is not restored before the next latch"
        );

        // The next latch computes the new motion.
        io.set_mouse(0, 10, 0, false, false);
        strobe(&mut io);
        assert_eq!(read_serial_bits(&mut io, 0x4016, 32), 0x0001_000A);
    }

    #[test]
    fn reset_preserves_devices_and_host_inputs() {
        let mut io = CpuIo::new();
        io.set_port_device(0, PortDevice::SuperMultitap);
        io.set_multitap_joypad(0, 2, button::A);
        io.set_port_device(1, PortDevice::Mouse);
        io.set_mouse_sensitivity(1, MouseSensitivity::Fast);
        io.set_mouse(1, 8, 0, true, false);
        io.reset();
        assert_eq!(io.port_device(0), PortDevice::SuperMultitap);
        assert_eq!(io.port_device(1), PortDevice::Mouse);
        assert_eq!(io.multitap_joypad(0, 2), button::A);
        assert_eq!(io.mouse_sensitivity(1), MouseSensitivity::Fast);
        // The mouse's pending motion and sensitivity survive reset.
        strobe(&mut io);
        let report = read_serial_bits(&mut io, 0x4017, 32);
        assert_eq!((report >> 16) as u8, 0x61, "fast sensitivity bit + left");
        assert_eq!(report as u8, 16, "8 * 2");

        let mut scope = CpuIo::new();
        scope.set_port_device(0, PortDevice::SuperScope);
        scope.set_super_scope_position(0, 30, 40);
        scope.set_super_scope_cursor(0, true);
        scope.reset();
        assert_eq!(scope.port_device(0), PortDevice::SuperScope);
        let input = scope.super_scope(0);
        assert_eq!((input.x, input.y), (30, 40));
        assert!(input.cursor);
        strobe(&mut scope);
        assert_eq!(read_serial_bits(&mut scope, 0x4016, 8) as u8, 0x40);
    }

    #[test]
    fn reset_host_input_preserves_the_super_scope_serial_position() {
        let mut io = CpuIo::new();
        io.set_port_device(1, PortDevice::SuperScope);
        strobe(&mut io);
        assert_eq!(
            read_serial_bits(&mut io, 0x4017, 8) as u8,
            0,
            "a neutral scope report is eight zero bits"
        );
        io.reset_host_input(1);
        assert_eq!(
            read_serial_bits(&mut io, 0x4017, 8) as u8,
            0xFF,
            "serial progress continues past bit 8 instead of restarting"
        );
    }

    #[test]
    fn reset_host_input_keeps_the_super_scope_beam_history() {
        let mut io = CpuIo::new();
        io.set_port_device(1, PortDevice::SuperScope);
        // Park the crosshair below line 200 so polling line 200 records the
        // beam position without firing a crossing.
        io.set_super_scope_position(1, 128, 220);
        assert_eq!(io.poll_super_scope(200, 0), None);
        // Host cleanup returns the crosshair to its default (128, 120), whose
        // target is on line 120, already passed by the line-200 beam.
        io.reset_host_input(1);
        assert_eq!(io.super_scope(1).x, SuperScopeInput::DEFAULT.x);
        assert_eq!(io.super_scope(1).y, SuperScopeInput::DEFAULT.y);
        assert_eq!(
            io.poll_super_scope(201, 0),
            None,
            "no phantom crossing for a target the beam already passed"
        );
    }

    #[test]
    fn super_scope_offscreen_follows_vdisp() {
        let mut io = CpuIo::new();
        io.set_port_device(0, PortDevice::SuperScope);
        io.set_super_scope_position(0, 100, 230);
        io.set_vdisp(225);
        strobe(&mut io);
        assert_eq!(
            read_serial_bits(&mut io, 0x4016, 8) as u8,
            0x02,
            "line 230 is offscreen in 225-line mode"
        );
        io.set_vdisp(240);
        strobe(&mut io);
        assert_eq!(
            read_serial_bits(&mut io, 0x4016, 8) as u8,
            0x00,
            "line 230 is onscreen in 240-line overscan"
        );
    }

    #[test]
    fn repeated_strobe_high_reloads_the_gamepad_shift_register() {
        // ares `Gamepad::latch` reloads the serial shift register on every
        // strobe-high write, not only on the low-to-high edge: a game that
        // holds $4016 bit 0 high while reading the pad again must see the
        // current buttons.
        let mut io = CpuIo::new();
        io.set_joypad(0, button::B);
        io.write(0x4016, 1);
        io.set_joypad(0, button::A | button::START);
        io.write(0x4016, 1);
        io.write(0x4016, 0);
        assert_eq!(
            read_serial_bits(&mut io, 0x4016, 16) as u16,
            button::A | button::START,
            "the second strobe-high write must reload the shift register"
        );
    }

    #[test]
    fn set_port_device_reapplies_the_active_latch() {
        // With the strobe held high, switching the port to a Super Multitap
        // must present the multitap's 0b10 detection signature immediately,
        // not wait for a new latch edge.
        let mut io = CpuIo::new();
        io.write(0x4016, 1);
        io.set_port_device(0, PortDevice::SuperMultitap);
        assert_eq!(
            io.read(0x4016).unwrap() & 0x03,
            0x02,
            "detection signature while latched"
        );
    }

    #[test]
    fn save_shape_round_trips_through_serde() {
        let mut io = CpuIo::new();
        io.set_port_device(0, PortDevice::SuperMultitap);
        io.set_multitap_joypad(0, 3, button::X);
        io.set_port_device(1, PortDevice::SuperScope);
        io.set_super_scope_position(1, 20, 30);
        io.set_super_scope_trigger(1, true);
        let encoded = bincode::serialize(&io).unwrap();
        let decoded: CpuIo = bincode::deserialize(&encoded).unwrap();
        assert_eq!(decoded, io);
    }
}
