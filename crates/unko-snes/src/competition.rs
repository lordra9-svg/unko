//! Competition Cart coprocessor (Campus Challenge '92 / Nintendo Challenge).
//!
//! The SNES-EVENT boards pair the S-CPU with an NEC uPD78214 microcontroller
//! and a uPD7725 DSP, and map 8 KiB of volatile save RAM at
//! `$70-$7D,$F0-$FF:0000-$7FFF`. This is a bounded high-level model of the
//! parts the S-CPU sees: the status/select port at `$C0:0000`/`$E0:0000`,
//! the MCU ROM window bank switching, and the competition timer. It follows the
//! ISC-licensed ares `ares/sfc/coprocessor/competition` source and the
//! `EVENT-CC92` board in `ares/System/Super Famicom/boards.bml`.
//!
//! The board's uPD7725 DSP window (`$20-$3F,$A0-$BF:8000-$FFFF`) is not
//! modelled here; these images do not declare an S-CPU DSP chip, and the game's
//! 120-frame boot sequence does not touch that window.

/// The four ROM images concatenated in an `EVENT-CC92` cartridge: the 256 KiB
/// Program ROM followed by three 512 KiB level ROMs.
const ROM_SIZES: [usize; 4] = [0x04_0000, 0x08_0000, 0x08_0000, 0x08_0000];
const ROM_BASES: [usize; 4] = [0x00_0000, 0x04_0000, 0x0c_0000, 0x14_0000];

/// Competition Cart board state observed by the S-CPU.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Competition {
    select: u8,
    status: u8,
    timer: u32,
    timer_active: bool,
    score_active: bool,
    timer_seconds_remaining: u32,
    score_seconds_remaining: u32,
    /// Master-clock credit for the 1 Hz competition timer thread.
    credit: i64,
}

impl Default for Competition {
    fn default() -> Self {
        Self::new()
    }
}

impl Competition {
    /// Power-on state. The board's DIP switches default to 0 (3-minute timer).
    pub const fn new() -> Self {
        Self {
            select: 0,
            status: 0,
            timer: 3 * 60,
            timer_active: false,
            score_active: false,
            timer_seconds_remaining: 0,
            score_seconds_remaining: 0,
            credit: 0,
        }
    }

    /// Whether `address` is one of the board's mapped MCU port bytes.
    ///
    /// ares maps `c0,e0:0000` to `Competition::read`/`Competition::write`.
    pub const fn is_register(address: u32) -> bool {
        matches!(address & 0x00FF_FFFF, 0xC0_0000 | 0xE0_0000)
    }

    /// Read a mapped MCU port byte, or `None` for the open-bus value.
    ///
    /// ares returns `status` at `$C0:0000`; a read of `$E0:0000` returns the
    /// CPU data bus (that is, unko's open-bus MDR fallback).
    pub const fn read(&self, address: u32) -> Option<u8> {
        match address & 0x00FF_FFFF {
            0xC0_0000 => Some(self.status),
            _ => None,
        }
    }

    /// Write a mapped MCU port byte. Returns whether the address was mapped.
    pub fn write(&mut self, address: u32, value: u8) -> bool {
        match address & 0x00FF_FFFF {
            0xE0_0000 => {
                self.select = value;
                if self.timer != 0 && value == 0x09 {
                    self.timer_active = true;
                    self.timer_seconds_remaining = self.timer;
                }
                true
            }
            0xC0_0000 => true,
            _ => false,
        }
    }

    /// Offset into the concatenated ROM image for an S-CPU address in the
    /// board's MCU window (`$00-$1F,$80-$9F:8000-$FFFF`), if any.
    ///
    /// ares `Competition::mcuRead` selects one of the four ROM images from
    /// `select` and folds the address into it with `bus.mirror`. Banks
    /// `$80-$9F` always see the Program ROM.
    pub fn mcu_rom_offset(&self, address: u32, rom_len: usize) -> Option<usize> {
        let bank = (address >> 16) & 0xFF;
        let offset = address & 0xFFFF;
        if offset < 0x8000 || !matches!(bank, 0x00..=0x1F | 0x80..=0x9F) {
            return None;
        }
        let id = if address & 0x0080_8000 == 0x0080_8000 {
            0
        } else {
            match self.select {
                0x09 => 1,
                0x05 => 2,
                0x03 => 3,
                _ => 0,
            }
        };
        let address = ((address & 0x007F_0000) >> 1) | (address & 0x7FFF);
        let size = ROM_SIZES[id];
        let index = ROM_BASES[id] + (address as usize & (size - 1));
        (index < rom_len).then_some(index)
    }

    /// Advance the 1 Hz competition timer thread by `clocks` master clocks.
    pub fn advance(&mut self, clocks: u32, master_clock: u64) {
        let denominator = master_clock as i64;
        if denominator <= 0 {
            return;
        }
        self.credit += i64::from(clocks);
        while self.credit >= denominator {
            self.credit -= denominator;
            self.tick();
        }
    }

    /// ares `Competition::main`: one tick of the competition clock.
    fn tick(&mut self) {
        if self.score_active && self.score_seconds_remaining != 0 {
            self.score_seconds_remaining = self.score_seconds_remaining.wrapping_sub(1);
            if self.score_seconds_remaining == 0 {
                self.score_active = false;
            }
        }
        if self.timer_active && self.timer_seconds_remaining != 0 {
            self.timer_seconds_remaining = self.timer_seconds_remaining.wrapping_sub(1);
            if self.timer_seconds_remaining == 0 {
                self.timer_active = false;
                self.status |= 0x02; // time over
                self.score_active = true;
                self.score_seconds_remaining = 5;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_port_and_select_latch() {
        let mut competition = Competition::new();
        assert_eq!(competition.read(0xC0_0000), Some(0));
        assert_eq!(competition.read(0xE0_0000), None);
        assert!(competition.write(0xE0_0000, 0x09));
        assert!(competition.write(0xC0_0000, 0xFF));
        // Writing select $09 arms the timer; it starts at 180 seconds (DIP 0).
        assert!(competition.timer_active);
        assert_eq!(competition.timer_seconds_remaining, 180);
    }

    #[test]
    fn mcu_window_switches_rom_images() {
        let competition = Competition::new();
        let rom_len = 0x1C_0000;
        // Bank $00 with select 0 maps the Program ROM linearly.
        assert_eq!(competition.mcu_rom_offset(0x00_8000, rom_len), Some(0));
        assert_eq!(
            competition.mcu_rom_offset(0x06_FFFF, rom_len),
            Some(0x3_7FFF)
        );
        // Banks $08-$1F mirror the 256 KiB Program ROM.
        assert_eq!(competition.mcu_rom_offset(0x08_8000, rom_len), Some(0));
        // Banks $80-$9F always see the Program ROM.
        assert_eq!(competition.mcu_rom_offset(0x88_8000, rom_len), Some(0));
        // Select $09 switches the low banks to Level-1 (512 KiB).
        let mut competition = competition;
        assert!(competition.write(0xE0_0000, 0x09));
        assert_eq!(
            competition.mcu_rom_offset(0x00_8000, rom_len),
            Some(0x4_0000)
        );
        assert_eq!(
            competition.mcu_rom_offset(0x08_8000, rom_len),
            Some(0x8_0000)
        );
        assert_eq!(competition.mcu_rom_offset(0x80_8000, rom_len), Some(0));
    }

    #[test]
    fn timer_sets_time_over_after_three_minutes() {
        let mut competition = Competition::new();
        assert!(competition.write(0xE0_0000, 0x09));
        for _ in 0..180 {
            competition.advance(21_477_272, 21_477_272);
        }
        assert_eq!(competition.read(0xC0_0000), Some(0x02));
        assert!(competition.score_active);
        assert_eq!(competition.score_seconds_remaining, 5);
        for _ in 0..5 {
            competition.advance(21_477_272, 21_477_272);
        }
        assert!(!competition.score_active);
    }
}
