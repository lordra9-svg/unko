//! Competition Cart coprocessor (Campus Challenge '92 / Nintendo Challenge,
//! PowerFest '94).
//!
//! The SNES-EVENT boards pair the S-CPU with an NEC uPD78214 microcontroller
//! and a uPD7725 DSP. This is a bounded high-level model of the parts the S-CPU
//! sees: the status/select ports, the MCU ROM window bank switching, the 8 KiB
//! volatile save RAM, and the competition timer. It follows the ISC-licensed
//! ares `ares/sfc/coprocessor/competition` source and the `EVENT-CC92` /
//! `EVENT-PF94` boards in `ares/System/Super Famicom/boards.bml`.
//!
//! The board's uPD7725 DSP window is not modelled here; these images do not
//! declare an S-CPU DSP chip, and the boot sequence does not touch that window.

/// The four ROM images concatenated in an `EVENT-CC92` cartridge: the 256 KiB
/// Program ROM followed by three 512 KiB level ROMs.
const CAMPUS_ROM_SIZES: [usize; 4] = [0x04_0000, 0x08_0000, 0x08_0000, 0x08_0000];
/// The four ROM images concatenated in an `EVENT-PF94` cartridge: the 256 KiB
/// Program ROM, two 512 KiB level ROMs, and a 1 MiB Level-3 ROM.
const POWERFEST_ROM_SIZES: [usize; 4] = [0x04_0000, 0x08_0000, 0x08_0000, 0x10_0000];
const ROM_BASES: [usize; 4] = [0x00_0000, 0x04_0000, 0x0c_0000, 0x14_0000];

/// Which SNES-EVENT competition board a cartridge carries.
///
/// ares selects these from the database `board:` field (`EVENT-CC92` and
/// `EVENT-PF94`); the two differ in ROM image sizes, save-RAM window, and the
/// select value for each level ROM.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Board {
    /// `Campus Challenge '92` / `Nintendo Challenge` (`EVENT-CC92`).
    CampusChallenge92,
    /// `PowerFest '94` (`EVENT-PF94`).
    PowerFest94,
}

/// Competition Cart board state observed by the S-CPU.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Competition {
    board: Board,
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
        Self::new(Board::CampusChallenge92)
    }
}

impl Competition {
    /// Power-on state. The board's DIP switches default to 0 (3-minute timer).
    pub const fn new(board: Board) -> Self {
        Self {
            board,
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

    /// Reset the S-CPU-visible volatile state.
    ///
    /// The board selection and the DIP-switch timer length are preserved, as
    /// on hardware reset; the select latch, status, timers and clock credit
    /// are cleared.
    pub fn power(&mut self) {
        self.select = 0;
        self.status = 0;
        self.timer_active = false;
        self.score_active = false;
        self.timer_seconds_remaining = 0;
        self.score_seconds_remaining = 0;
        self.credit = 0;
    }

    /// Which competition board this cartridge carries.
    pub const fn board(&self) -> Board {
        self.board
    }

    /// ROM image sizes in concatenation order for this board.
    const fn rom_sizes(&self) -> [usize; 4] {
        match self.board {
            Board::CampusChallenge92 => CAMPUS_ROM_SIZES,
            Board::PowerFest94 => POWERFEST_ROM_SIZES,
        }
    }

    /// Whether `address` is one of the board's mapped MCU port bytes.
    ///
    /// ares maps `c0,e0:0000` on `EVENT-CC92` and `10,20:6000` on
    /// `EVENT-PF94` to `Competition::read`/`Competition::write`.
    pub const fn is_register(&self, address: u32) -> bool {
        matches!(
            (self.board, address & 0x00FF_FFFF),
            (Board::CampusChallenge92, 0xC0_0000 | 0xE0_0000)
                | (Board::PowerFest94, 0x10_6000 | 0x20_6000)
        )
    }

    /// Read a mapped MCU port byte, or `None` for the open-bus value.
    ///
    /// ares returns `status` at `$C0:0000` (`EVENT-CC92`) or `$10:6000`
    /// (`EVENT-PF94`); a read of the companion port returns the CPU data bus
    /// (that is, unko's open-bus MDR fallback).
    pub const fn read(&self, address: u32) -> Option<u8> {
        match (self.board, address & 0x00FF_FFFF) {
            (Board::CampusChallenge92, 0xC0_0000) => Some(self.status),
            (Board::PowerFest94, 0x10_6000) => Some(self.status),
            _ => None,
        }
    }

    /// Write a mapped MCU port byte. Returns whether the address was mapped.
    pub fn write(&mut self, address: u32, value: u8) -> bool {
        match (self.board, address & 0x00FF_FFFF) {
            (Board::CampusChallenge92, 0xE0_0000) | (Board::PowerFest94, 0x20_6000) => {
                self.select = value;
                if self.timer != 0 && value == 0x09 {
                    self.timer_active = true;
                    self.timer_seconds_remaining = self.timer;
                }
                true
            }
            (Board::CampusChallenge92, 0xC0_0000) | (Board::PowerFest94, 0x10_6000) => true,
            _ => false,
        }
    }

    /// Offset into the cartridge SRAM image for a mapped save-RAM address.
    ///
    /// `EVENT-PF94` maps its 8 KiB save RAM at `$30-$3F,$B0-$BF:6000-$7FFF`
    /// (`mask=0xe000` in ares' board file folds every bank onto the low
    /// 8 KiB). `EVENT-CC92` maps its 8 KiB save RAM at
    /// `$70-$7D,$F0-$FF:0000-$7FFF` (`mask=0x8000`), folded onto the image the
    /// same way the generic LoROM map did before the competition board was
    /// recognised.
    pub const fn save_ram_offset(&self, address: u32, sram_len: usize) -> Option<usize> {
        if sram_len == 0 {
            return None;
        }
        let bank = ((address >> 16) & 0xFF) as u8;
        let offset = (address & 0xFFFF) as usize;
        match self.board {
            Board::CampusChallenge92 => {
                if !matches!(bank, 0x70..=0x7D | 0xF0..=0xFF) || offset > 0x7FFF {
                    return None;
                }
                let index = (((bank & 0x7F) as usize - 0x70) << 15) | offset;
                Some(index % sram_len)
            }
            Board::PowerFest94 => {
                if !matches!(bank, 0x30..=0x3F | 0xB0..=0xBF) || offset < 0x6000 || offset > 0x7FFF
                {
                    return None;
                }
                Some((offset - 0x6000) % sram_len)
            }
        }
    }

    /// Offset into the concatenated ROM image for an S-CPU address in the
    /// board's MCU window, if any.
    ///
    /// ares `Competition::mcuRead` selects one of the four ROM images from
    /// `select` and folds the address into it with `bus.mirror`.
    pub fn mcu_rom_offset(&self, address: u32, rom_len: usize) -> Option<usize> {
        match self.board {
            Board::CampusChallenge92 => self.campus_mcu_rom_offset(address, rom_len),
            Board::PowerFest94 => self.powerfest_mcu_rom_offset(address, rom_len),
        }
    }

    /// `EVENT-CC92` MCU ROM window `$00-$1F,$80-$9F:8000-$FFFF`.
    ///
    /// Banks `$80-$9F` always see the Program ROM.
    fn campus_mcu_rom_offset(&self, address: u32, rom_len: usize) -> Option<usize> {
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
        let size = CAMPUS_ROM_SIZES[id];
        let index = ROM_BASES[id] + (address as usize & (size - 1));
        (index < rom_len).then_some(index)
    }

    /// `EVENT-PF94` MCU ROM windows `$00-$3F,$80-$BF:8000-$FFFF` and
    /// `$C0-$FF:0000-$FFFF`.
    ///
    /// Level ROMs are selected by `select`: `$09` Level-1, `$0C` Level-2,
    /// `$0A` Level-3. Addresses with both bit 21 and bit 15 set (`$20-$3F`,
    /// `$A0-$BF:8000-$FFFF` and the upper halves of `$E0-$FF`) always see the
    /// Program ROM. Level-1 and Level-3 fold 32 KiB banks; Level-2 keeps
    /// linear banks. `$C0-$FF` strips bit 22 and reads 64 KiB banks.
    fn powerfest_mcu_rom_offset(&self, address: u32, rom_len: usize) -> Option<usize> {
        let address = address & 0x00FF_FFFF;
        let bank = (address >> 16) & 0xFF;
        let offset = address & 0xFFFF;
        let in_window =
            (offset >= 0x8000 && matches!(bank, 0x00..=0x3F | 0x80..=0xBF)) || bank >= 0xC0;
        if !in_window {
            return None;
        }
        let id = if address & 0x0020_8000 == 0x0020_8000 {
            0
        } else {
            match self.select {
                0x09 => 1,
                0x0C => 2,
                0x0A => 3,
                _ => 0,
            }
        };
        let mut address = address;
        if address & 0x0040_0000 != 0 {
            address &= 0x003F_FFFF;
        } else if address & 0x0000_8000 != 0 {
            address &= 0x001F_FFFF;
            if id != 2 {
                address = ((address & 0x001F_0000) >> 1) | (address & 0x7FFF);
            }
        } else {
            return None;
        }
        let size = self.rom_sizes()[id];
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
        let mut competition = Competition::new(Board::CampusChallenge92);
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
        let competition = Competition::new(Board::CampusChallenge92);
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
    fn campus_challenge_save_ram_window() {
        let competition = Competition::new(Board::CampusChallenge92);
        assert_eq!(competition.save_ram_offset(0x70_0000, 0x2000), Some(0));
        assert_eq!(competition.save_ram_offset(0x70_0420, 0x2000), Some(0x420));
        assert_eq!(competition.save_ram_offset(0x71_0420, 0x2000), Some(0x420));
        assert_eq!(competition.save_ram_offset(0x7D_7FFF, 0x2000), Some(0x1FFF));
        assert_eq!(competition.save_ram_offset(0xF0_0420, 0x2000), Some(0x420));
        assert_eq!(competition.save_ram_offset(0xFF_7FFF, 0x2000), Some(0x1FFF));
        assert_eq!(
            competition.save_ram_offset(0x71_0000, 0x1_0000),
            Some(0x8000),
            "a larger image keeps the bank's bit 15 in the offset"
        );
        assert_eq!(competition.save_ram_offset(0x70_8000, 0x2000), None);
        assert_eq!(competition.save_ram_offset(0x7E_0000, 0x2000), None);
        assert_eq!(competition.save_ram_offset(0x40_8000, 0x2000), None);
        assert_eq!(competition.save_ram_offset(0x00_8000, 0x2000), None);
    }

    #[test]
    fn powerfest_ports_selects_levels_and_maps_save_ram() {
        let mut competition = Competition::new(Board::PowerFest94);
        assert_eq!(competition.board(), Board::PowerFest94);
        // Event-PF94 ROM sizes: Program 256 KiB, Level-1/2 512 KiB, Level-3
        // 1 MiB (total 18 Mbit). select $09/$0C/$0A pick levels 1/2/3.
        let rom_len = 0x24_0000;
        assert_eq!(competition.mcu_rom_offset(0x00_8000, rom_len), Some(0));
        assert_eq!(competition.mcu_rom_offset(0xC0_0000, rom_len), Some(0));

        // EVENT-PF94 puts its status/select ports at $10/$20:6000.
        assert!(competition.is_register(0x10_6000));
        assert!(competition.is_register(0x20_6000));
        assert!(!competition.is_register(0xC0_0000));
        assert_eq!(competition.read(0x10_6000), Some(0));
        assert_eq!(competition.read(0x20_6000), None);
        assert!(competition.write(0x10_6000, 0x09));
        assert!(!competition.timer_active);
        assert!(competition.write(0x20_6000, 0x09));
        assert!(competition.timer_active);

        // Save RAM is 8 KiB at $30-$3F,$B0-$BF:6000-$7FFF, folded per bank.
        assert_eq!(competition.save_ram_offset(0x30_6000, 0x2000), Some(0));
        assert_eq!(competition.save_ram_offset(0x3F_7FFF, 0x2000), Some(0x1FFF));
        assert_eq!(competition.save_ram_offset(0xB2_6001, 0x2000), Some(1));
        assert_eq!(competition.save_ram_offset(0x30_5FFF, 0x2000), None);
        assert_eq!(competition.save_ram_offset(0x30_8000, 0x2000), None);
        assert_eq!(competition.save_ram_offset(0x20_6000, 0x2000), None);

        assert!(competition.write(0x20_6000, 0x09));
        assert_eq!(
            competition.mcu_rom_offset(0x00_8000, rom_len),
            Some(0x4_0000)
        );
        assert_eq!(
            competition.mcu_rom_offset(0x08_8000, rom_len),
            Some(0x8_0000)
        );
        // Banks $20-$3F and the upper half of $E0-$FF force Program.
        assert_eq!(competition.mcu_rom_offset(0x20_8000, rom_len), Some(0));
        assert_eq!(competition.mcu_rom_offset(0xE0_8000, rom_len), Some(0x8000));
        assert!(competition.write(0x20_6000, 0x0C));
        assert_eq!(
            competition.mcu_rom_offset(0x00_8000, rom_len),
            Some(0xC_8000)
        );
        assert_eq!(
            competition.mcu_rom_offset(0xC0_0000, rom_len),
            Some(0xC_0000)
        );
        assert!(competition.write(0x20_6000, 0x0A));
        assert_eq!(
            competition.mcu_rom_offset(0x00_8000, rom_len),
            Some(0x14_0000)
        );
        assert_eq!(
            competition.mcu_rom_offset(0xC0_0000, rom_len),
            Some(0x14_0000)
        );
    }

    #[test]
    fn power_clears_runtime_state_and_keeps_board_and_dip_timer() {
        let mut competition = Competition::new(Board::PowerFest94);
        assert!(competition.write(0x20_6000, 0x09));
        competition.advance(21_477_272 * 30, 21_477_272);
        assert!(competition.timer_active);
        assert_eq!(competition.timer_seconds_remaining, 150);
        competition.status = 0x02;
        competition.score_active = true;
        competition.score_seconds_remaining = 5;

        competition.power();
        assert_eq!(competition.board(), Board::PowerFest94);
        assert_eq!(competition.timer, 180);
        assert_eq!(competition.select, 0);
        assert_eq!(competition.status, 0);
        assert!(!competition.timer_active);
        assert!(!competition.score_active);
        assert_eq!(competition.timer_seconds_remaining, 0);
        assert_eq!(competition.score_seconds_remaining, 0);
        assert_eq!(competition.credit, 0);
    }

    #[test]
    fn timer_sets_time_over_after_three_minutes() {
        let mut competition = Competition::new(Board::CampusChallenge92);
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
