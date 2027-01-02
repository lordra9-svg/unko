//! SNES ROM container parsing, header decoding and cartridge bus mapping.
//!
//! This module deliberately has no dependency on the rest of the emulator. It
//! turns a raw `.sfc`/`.smc` image into a validated [`Cartridge`] with a
//! decoded header, SRAM and the address mapping needed by the CPU bus.

use std::fmt;

use crate::competition::{Board, Competition};

/// Size of the optional copier header prepended by old `.smc` dumps.
pub const COPIER_HEADER_SIZE: usize = 512;

/// Size of the SNES internal header, from the title to the vector table.
pub const HEADER_SIZE: usize = 0x40;

const LOROM_HEADER: usize = 0x0000_7FC0;
const HIROM_HEADER: usize = 0x0000_FFC0;
const EXLOROM_HEADER: usize = 0x0040_7FC0;
const EXHIROM_HEADER: usize = 0x0040_FFC0;

/// Largest SRAM image accepted from an untrusted header (1 MiB).
const MAX_SRAM_SIZE: usize = 0x10_0000;

/// File size of an ares `EVENT-CC92` competition cartridge image (256 KiB
/// Program ROM plus three 512 KiB level ROMs).
const EVENT_CC92_ROM_SIZE: usize = 0x1c_0000;

/// Exact 0x40-byte internal header of the headerless Campus Challenge '92
/// dump. The title and every standard field are zero; only these vector-area
/// bytes are set in the real image.
const EVENT_CC92_HEADER: [u8; HEADER_SIZE] = {
    let mut header = [0u8; HEADER_SIZE];
    header[0x23] = 0x01;
    header[0x2A] = 0x20;
    header[0x2B] = 0x92;
    header[0x36] = 0x01;
    header[0x3D] = 0x80;
    header
};

/// Volatile save RAM size the `EVENT-CC92` / `EVENT-PF94` boards map.
const EVENT_SRAM_SIZE: usize = 0x2000;

/// File size of an ares `EVENT-PF94` competition cartridge image (256 KiB
/// Program ROM, two 512 KiB level ROMs and one 1 MiB Level-3 ROM).
const EVENT_PF94_ROM_SIZE: usize = 0x24_0000;

/// File size of the 3 MiB `BSC-1A5M-02` / `BSC-1A7M-(01,10)` images
/// (Derby Stallion '96 and Sound Novel Tsukuuru).
const BSC_1A5M_ROM_SIZE: usize = 0x30_0000;

/// Start of the extended header used by the `BSC-1A5M-02` / `BSC-1A7M` images
/// (the `B1Z...` serial block just before the standard `$7FC0` header).
const BSC_EXTENDED_HEADER: usize = 0x7FB0;

/// Lowest header score accepted during layout detection.
const MIN_HEADER_SCORE: u8 = 5;

/// The four standard SNES ROM address layouts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Mapping {
    /// 32 KiB banks mapped at `$8000-$FFFF` (`$20`/`$30` map mode).
    LoRom,
    /// Linear 64 KiB banks (`$21`/`$31` map mode).
    HiRom,
    /// LoROM extended past 4 MiB (`$22`/`$32` map mode).
    ExLoRom,
    /// HiROM extended past 4 MiB (`$25`/`$35` map mode).
    ExHiRom,
}

impl Mapping {
    /// Every layout, in detection tie-break order.
    pub const ALL: [Self; 4] = [Self::LoRom, Self::HiRom, Self::ExLoRom, Self::ExHiRom];

    /// File offset of the internal header for this layout.
    pub const fn header_offset(self) -> usize {
        match self {
            Self::LoRom => LOROM_HEADER,
            Self::HiRom => HIROM_HEADER,
            Self::ExLoRom => EXLOROM_HEADER,
            Self::ExHiRom => EXHIROM_HEADER,
        }
    }

    /// Low nibble of the header map-mode byte for this layout.
    const fn map_mode_low(self) -> u8 {
        match self {
            Self::LoRom => 0x00,
            Self::HiRom => 0x01,
            Self::ExLoRom => 0x02,
            Self::ExHiRom => 0x05,
        }
    }

    /// Whether this layout places ROM above the first 4 MiB.
    pub const fn is_extended(self) -> bool {
        matches!(self, Self::ExLoRom | Self::ExHiRom)
    }

    /// Human-readable layout name.
    pub const fn name(self) -> &'static str {
        match self {
            Self::LoRom => "LoROM",
            Self::HiRom => "HiROM",
            Self::ExLoRom => "ExLoROM",
            Self::ExHiRom => "ExHiROM",
        }
    }
}

impl fmt::Display for Mapping {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.name())
    }
}

/// A decoded SNES cartridge header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RomHeader {
    /// Detected address layout.
    pub mapping: Mapping,
    /// File offset of the header inside the headerless ROM image.
    pub header_offset: usize,
    /// 21-byte internal title, trimmed at the first NUL.
    pub title: String,
    /// Raw map-mode byte at `$FFD5`.
    pub map_mode: u8,
    /// Raw cartridge-type byte at `$FFD6`.
    pub cartridge_type: u8,
    /// Raw ROM-size code at `$FFD7`.
    pub rom_size_code: u8,
    /// Raw SRAM-size code at `$FFD8`.
    pub sram_size_code: u8,
    /// Raw country code at `$FFD9`.
    pub country_code: u8,
    /// Raw licensee code at `$FFDA`.
    pub license_code: u8,
    /// Raw version byte at `$FFDB`.
    pub version: u8,
    /// Stored checksum at `$FFDE-$FFDF`.
    pub checksum: u16,
    /// Stored checksum complement at `$FFDC-$FFDD`.
    pub checksum_complement: u16,
    /// Emulation-mode reset vector at `$FFFC-$FFFD`.
    pub reset_vector: u16,
    /// ROM size declared by the header, when the code is understood.
    pub declared_rom_size: Option<usize>,
    /// SRAM size declared by the header, when the code is understood.
    pub declared_sram_size: Option<usize>,
    /// Heuristic confidence used to select this layout.
    pub header_score: u8,
}

impl RomHeader {
    /// Whether the cartridge has battery-backed save RAM.
    pub fn has_battery(&self) -> bool {
        self.cartridge_type & 0x02 != 0
    }

    /// Whether the header declares the NEC DSP coprocessor family.
    ///
    /// fullsnes 60-cartridge-header-and-mapping.md gives the chipset byte as:
    /// 0xh means the coprocessor is a DSP (DSP1, DSP1A, DSP1B, DSP2, DSP3,
    /// DSP4), with the concrete values 03h ROM+DSP, 04h ROM+DSP+RAM and 05h
    /// ROM+DSP+RAM+battery. 1xh is the GSU, 2xh the OBC1, 3xh the SA-1 and Fxh
    /// the Seta/Hitachi parts, so a "low nibble is three" test would wrongly
    /// pull in the Cx4 (F3h) and the SA-1 (34h, 35h).
    pub const fn uses_dsp_coprocessor(&self) -> bool {
        matches!(self.cartridge_type, 0x03..=0x05)
    }

    /// Whether the header declares the Hitachi Cx4 coprocessor.
    ///
    /// The Cx4 carts (Mega Man X2/X3, Rockman X2/X3) carry chipset byte F3h;
    /// fullsnes 60-cartridge-header-and-mapping.md reserves Fxh for the
    /// Seta/Hitachi parts and puts the exact chip in the FFB Fh sub-type byte.
    pub const fn uses_cx4_coprocessor(&self) -> bool {
        self.cartridge_type == 0xF3
    }

    /// Country/region name for the header code.
    pub fn country_name(&self) -> &'static str {
        country_name(self.country_code)
    }

    /// Video region declared by the header country code.
    pub const fn region(&self) -> Region {
        region_for_country(self.country_code)
    }

    /// Whether the cartridge carries the ST018 (Hitachi ARMv3) coprocessor.
    ///
    /// `$F5` with a LoROM map mode (`$30` on the released shogi title); the
    /// SPC7110 also uses `$F5`, but with the HiROM map modes `$2A`/`$3A`.
    pub const fn is_st018(&self) -> bool {
        self.cartridge_type == 0xF5 && self.map_mode & 0x0F == 0x00
    }

    /// Whether the cartridge declares an SPC7110 coprocessor.
    ///
    /// mia selects an `SPC7110-` board from cartridge type `$F5` (Epson RTC
    /// variants use `$F9`) or the `SPC7110-` HiROM map modes `$2A`/`$3A`.
    /// ST018 boards share type `$F5` but use a LoROM map mode, so they are
    /// excluded here.
    pub const fn has_spc7110(&self) -> bool {
        if self.is_st018() {
            return false;
        }
        matches!(self.cartridge_type, 0xf5 | 0xf9) || matches!(self.map_mode, 0x2a | 0x3a)
    }

    /// Whether the cartridge carries an Epson RTC-4513 (`$F9` boards).
    pub const fn has_epson_rtc(&self) -> bool {
        matches!(self.cartridge_type, 0xf9)
    }

    /// Whether the cartridge carries a Sharp S-RTC.
    ///
    /// mia selects an `EXHIROM-RAM-SHARPRTC` board when the cartridge type's
    /// high nibble is `$5` and its low nibble is at least `$3`.
    pub const fn has_sharp_rtc(&self) -> bool {
        self.cartridge_type >> 4 == 0x5 && self.cartridge_type & 0x0F >= 0x3
    }

    /// Whether the cartridge carries an OBC1 coprocessor.
    ///
    /// mia selects an `OBC1-` board when the cartridge type's high nibble is
    /// `$2` and its low nibble is at least `$3`; Metal Combat: Falcon's Revenge
    /// is type `$25`. The low-nibble gate keeps the plain `$20`-`$22` LoROM
    /// types out.
    pub const fn has_obc1(&self) -> bool {
        self.cartridge_type >> 4 == 0x2 && self.cartridge_type & 0x0F >= 0x3
    }

    /// Whether the cartridge declares an SA-1 (Super Accelerator) coprocessor.
    ///
    /// ares/mia select the `SA1-` board from map modes `$23`/`$33`.
    pub const fn has_sa1(&self) -> bool {
        matches!(self.map_mode, 0x23 | 0x33)
    }

    /// Whether the cartridge declares an S-DD1 decompression coprocessor.
    ///
    /// ares/mia select the `SDD1-` board from map modes `$22`/`$32`, the
    /// extended-LoROM layouts used by the three S-DD1 titles.
    pub const fn has_sdd1(&self) -> bool {
        matches!(self.map_mode, 0x22 | 0x32)
    }

    /// Whether the cartridge type declares a CX4 (Hitachi HG51B) coprocessor.
    ///
    /// CX4 carts use LoROM map modes with cartridge type `$F3`.
    pub const fn has_cx4(&self) -> bool {
        matches!(self.cartridge_type, 0xF3)
            && matches!(self.mapping, Mapping::LoRom | Mapping::ExLoRom)
    }

    /// Whether this is a BS-X (Satellaview) cartridge.
    ///
    /// BS-X BIOS images carry cartridge type `$E5` with a LoROM map mode
    /// (`$30` on the released BIOS). The BS-X cartridge puts its own memory
    /// controller on the bus, so it does not use the plain LoROM mapping.
    pub const fn is_bsx(&self) -> bool {
        self.cartridge_type == 0xE5 && self.map_mode & 0x0F == 0x00
    }

    /// Whether the cartridge type declares a SuperFX (GSU) coprocessor.
    ///
    /// `$13` is SuperFX, `$14` is SuperFX + RAM + battery and `$15` is
    /// SuperFX + RAM. `$1A` is the GSU-1 board type declared by the Star
    /// Fox-era SuperFX carts (Stunt Race FX, Wild Trax); it sits outside the
    /// `$13`-`$15` range, so it has to be named separately.
    pub const fn has_superfx(&self) -> bool {
        matches!(self.cartridge_type, 0x13..=0x15 | 0x1A)
    }

    /// Human-readable cartridge type.
    pub fn cartridge_type_name(&self) -> &'static str {
        cartridge_type_name(self.cartridge_type)
    }

    /// Compute the cartridge checksum.
    ///
    /// The SNES checksum is the byte sum over the ROM, including the stored
    /// checksum and complement bytes. Non-power-of-two images are expanded by
    /// repeatedly doubling the final `2^n` bytes, where `2^n` is the lowest set
    /// bit of the current size. That matches the address-line mirroring used by
    /// real boards and the header checksums in commercial ROMs.
    pub fn computed_checksum(&self, rom: &[u8]) -> u16 {
        if rom.is_empty() {
            return 0;
        }
        let mut image = rom.to_vec();
        while !image.len().is_power_of_two() {
            let lowest = image.len() & image.len().wrapping_neg();
            let start = image.len() - lowest;
            let tail = image[start..].to_vec();
            image.extend_from_slice(&tail);
        }
        (image.iter().map(|&byte| u32::from(byte)).sum::<u32>() & 0xFFFF) as u16
    }

    /// Whether the stored checksum matches a fresh checksum calculation.
    pub fn checksum_matches(&self, rom: &[u8]) -> bool {
        self.computed_checksum(rom) == self.checksum
    }
}

/// Where a 24-bit CPU address points inside the cartridge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BusTarget {
    /// Offset into the headerless ROM image.
    Rom(usize),
    /// Offset into the cartridge SRAM image.
    Sram(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RawTarget {
    Rom(usize),
    Sram(usize),
}

/// A parsed SNES cartridge.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cartridge {
    rom: Vec<u8>,
    header: RomHeader,
    sram: Vec<u8>,
    has_copier_header: bool,
    competition: Option<Competition>,
    bsc_1a5m: bool,
}

impl Cartridge {
    /// Parse a raw ROM image, stripping a 512-byte copier header if present.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, RomError> {
        let (rom, has_copier_header) = strip_copier_header(bytes);
        if rom.len() < 0x8000 {
            return Err(RomError::TooSmall { size: rom.len() });
        }

        let mut best: Option<(i32, Mapping)> = None;
        for mapping in Mapping::ALL {
            let score = score_header(rom, mapping);
            if score < i32::from(MIN_HEADER_SCORE) {
                continue;
            }
            if best.is_none_or(|(best_score, _)| score > best_score) {
                best = Some((score, mapping));
            }
        }

        let (header_score, mapping) = best.ok_or(RomError::NoValidHeader)?;
        let header = parse_header(rom, mapping, header_score.clamp(0, 255) as u8);
        let mut sram_size = header.declared_sram_size.unwrap_or(0).min(MAX_SRAM_SIZE);
        if header.has_obc1() {
            // The OBC1's 8 KiB work RAM is the board's battery-backed save
            // memory, independent of the (often zero) header SRAM code.
            sram_size = crate::obc1::OBC1_RAM_SIZE;
        }
        let competition = competition_board(rom, &header).map(Competition::new);
        let is_bsc = is_bsc_1a5m(rom, &header);
        if competition.is_some() {
            // ares matches the competition carts by SHA-256 and uses the
            // EVENT-CC92 / EVENT-PF94 boards, which both map 8 KiB of volatile
            // save RAM. The images' headers do not reliably declare the board.
            sram_size = EVENT_SRAM_SIZE;
        }

        Ok(Self {
            rom: rom.to_vec(),
            header,
            sram: vec![0xFF; sram_size],
            has_copier_header,
            competition,
            bsc_1a5m: is_bsc,
        })
    }

    /// Whether this is a Sufami Turbo base cartridge (`BANDAI SFC-ADX` at
    /// offset 0). The two slot cartridges are attached separately.
    pub fn is_sufami_turbo(&self) -> bool {
        self.rom
            .starts_with(crate::sufamiturbo::SUFAMI_TURBO_SIGNATURE)
    }

    /// Parse a ROM image, falling back to a synthesized LoROM/HiROM header when
    /// no header passes validation.
    ///
    /// Homebrew images and tech demos often ship with an empty (`$FF`) header
    /// table. The fallback keeps the reset vector and image size, assumes
    /// LoROM when the `$7FFC` vector is plausible and HiROM when only the
    /// `$FFFC` vector is, and reports no SRAM. Region defaults to NTSC/Japan
    /// and the cartridge type to plain ROM, so a caller that knows the board
    /// (e.g. a DSP-1 demo) must still attach the coprocessor explicitly.
    pub fn from_bytes_lenient(bytes: &[u8]) -> Result<Self, RomError> {
        match Self::from_bytes(bytes) {
            Ok(cartridge) => return Ok(cartridge),
            Err(RomError::NoValidHeader) => {}
            Err(error) => return Err(error),
        }

        let (rom, has_copier_header) = strip_copier_header(bytes);
        if rom.len() < 0x8000 {
            return Err(RomError::TooSmall { size: rom.len() });
        }

        let lorom_reset = u16::from_le_bytes([rom[0x7FFC], rom[0x7FFD]]);
        let hirom_reset = if rom.len() >= 0x1_0000 {
            u16::from_le_bytes([rom[0xFFFC], rom[0xFFFD]])
        } else {
            0
        };

        let (mapping, header_offset, reset_vector) = if lorom_reset >= 0x8000 {
            (Mapping::LoRom, LOROM_HEADER, lorom_reset)
        } else if hirom_reset >= 0x8000 {
            (Mapping::HiRom, HIROM_HEADER, hirom_reset)
        } else {
            return Err(RomError::NoValidHeader);
        };

        let map_mode = match mapping {
            Mapping::LoRom => 0x20,
            Mapping::HiRom => 0x21,
            Mapping::ExLoRom => 0x22,
            Mapping::ExHiRom => 0x25,
        };
        let header = RomHeader {
            mapping,
            header_offset,
            title: String::new(),
            map_mode,
            cartridge_type: 0x00,
            rom_size_code: 0,
            sram_size_code: 0,
            country_code: 0,
            license_code: 0,
            version: 0,
            checksum: 0,
            checksum_complement: 0,
            reset_vector,
            declared_rom_size: Some(rom.len()),
            declared_sram_size: Some(0),
            header_score: 0,
        };

        let competition = competition_board(rom, &header).map(Competition::new);
        let is_bsc = is_bsc_1a5m(rom, &header);
        Ok(Self {
            rom: rom.to_vec(),
            header,
            sram: if competition.is_some() {
                vec![0xFF; EVENT_SRAM_SIZE]
            } else {
                Vec::new()
            },
            has_copier_header,
            competition,
            bsc_1a5m: is_bsc,
        })
    }

    /// Headerless ROM image.
    pub fn rom(&self) -> &[u8] {
        &self.rom
    }

    /// Mutable cartridge ROM image (debugger/patch helper).
    ///
    /// The S-CPU bus reads this buffer on every access, so edits take effect
    /// immediately. Coprocessors that copied ROM at construction (SPC7110,
    /// BS-X) keep their own copy and are not patched here.
    pub fn rom_mut(&mut self) -> &mut [u8] {
        &mut self.rom
    }

    /// Decoded cartridge header.
    pub fn header(&self) -> &RomHeader {
        &self.header
    }

    /// Competition Cart board state, when this is an `EVENT-CC92` image.
    pub fn competition(&self) -> Option<&Competition> {
        self.competition.as_ref()
    }

    /// Mutable Competition Cart board state.
    pub fn competition_mut(&mut self) -> Option<&mut Competition> {
        self.competition.as_mut()
    }

    /// Replace the Competition Cart board state (save-state restore).
    pub fn set_competition(&mut self, state: Option<Competition>) {
        self.competition = state;
    }

    /// Battery-backed save RAM.
    pub fn sram(&self) -> &[u8] {
        &self.sram
    }

    /// ROM and mutable save RAM at once.
    ///
    /// Coprocessor buses (the SA-1) read ROM and write save RAM within a single
    /// operation, so they need both halves of the cartridge without tripping
    /// the borrow checker.
    pub fn rom_and_sram_mut(&mut self) -> (&[u8], &mut [u8]) {
        (&self.rom, &mut self.sram)
    }

    /// Mutable save RAM, for persistence and host save files.
    pub fn sram_mut(&mut self) -> &mut [u8] {
        &mut self.sram
    }

    /// Whether a 512-byte copier header was removed during parsing.
    pub const fn has_copier_header(&self) -> bool {
        self.has_copier_header
    }

    /// Copy a save file into SRAM, returning the number of bytes copied.
    pub fn load_sram(&mut self, data: &[u8]) -> usize {
        let count = data.len().min(self.sram.len());
        self.sram[..count].copy_from_slice(&data[..count]);
        count
    }

    /// Map a 24-bit CPU address to a ROM or SRAM offset.
    ///
    /// Offsets are folded into the actual image size, matching the mirroring
    /// used by the hardware for smaller-than-bank ROMs and SRAM.
    pub fn map(&self, address: u32) -> Option<BusTarget> {
        if let Some(competition) = &self.competition {
            if competition.is_register(address) {
                return None;
            }
            if let Some(offset) = competition.mcu_rom_offset(address, self.rom.len()) {
                return Some(BusTarget::Rom(offset));
            }
            if let Some(offset) = competition.save_ram_offset(address, self.sram.len()) {
                return Some(BusTarget::Sram(offset));
            }
            // Neither competition board has a generic LoROM mirror: outside
            // its register, MCU ROM and save-RAM windows the cartridge bus is
            // open. On EVENT-CC92 the uPD7725 window
            // ($20-$3F,$A0-$BF:8000-$FFFF) is not modelled and reads open bus.
            return None;
        }
        if self.bsc_1a5m {
            return bsc_map(address, self.rom.len(), self.sram.len());
        }
        // SuperFX boards expose the ROM linearly across `$40-$5F` and
        // `$C0-$DF` (ares' board map `40-5f,c0-df:0000-ffff`, which carries no
        // address mask), so the LoROM 32 KiB stride is wrong there. Fold the
        // whole 24-bit address into the image instead; the first-MiB LoROM
        // window and every other layout stay with `raw_map`.
        let bank = (address >> 16) as u8;
        if self.header.has_superfx()
            && ((0x40..=0x5F).contains(&bank) || (0xC0..=0xDF).contains(&bank))
            && !self.rom.is_empty()
        {
            return Some(BusTarget::Rom(address as usize % self.rom.len()));
        }
        match raw_map(self.header.mapping, address)? {
            RawTarget::Rom(offset) if !self.rom.is_empty() => {
                Some(BusTarget::Rom(offset % self.rom.len()))
            }
            RawTarget::Sram(offset) if !self.sram.is_empty() => {
                Some(BusTarget::Sram(offset % self.sram.len()))
            }
            _ => None,
        }
    }

    /// Read a mapped cartridge byte.
    pub fn read(&self, address: u32) -> Option<u8> {
        if let Some(competition) = &self.competition {
            if competition.is_register(address) {
                return competition.read(address);
            }
        }
        match self.map(address)? {
            BusTarget::Rom(offset) => self.rom.get(offset).copied(),
            BusTarget::Sram(offset) => self.sram.get(offset).copied(),
        }
    }

    /// Write a mapped cartridge byte. ROM writes are ignored and return
    /// `false`; SRAM writes return `true`.
    pub fn write(&mut self, address: u32, value: u8) -> bool {
        if let Some(competition) = self.competition.as_mut() {
            if competition.is_register(address) && competition.write(address, value) {
                return true;
            }
        }
        match self.map(address) {
            Some(BusTarget::Sram(offset)) => {
                if let Some(byte) = self.sram.get_mut(offset) {
                    *byte = value;
                    true
                } else {
                    false
                }
            }
            _ => false,
        }
    }
}

/// Errors produced while parsing a ROM image.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RomError {
    /// The image is smaller than a single LoROM bank.
    TooSmall {
        /// Headerless image size in bytes.
        size: usize,
    },
    /// No candidate layout produced a plausible SNES header.
    NoValidHeader,
}

impl fmt::Display for RomError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooSmall { size } => {
                write!(formatter, "ROM image is too small ({size} bytes)")
            }
            Self::NoValidHeader => formatter.write_str("no valid SNES header found"),
        }
    }
}

impl std::error::Error for RomError {}

fn strip_copier_header(bytes: &[u8]) -> (&[u8], bool) {
    if bytes.len() >= COPIER_HEADER_SIZE && bytes.len() % 1024 == COPIER_HEADER_SIZE {
        (&bytes[COPIER_HEADER_SIZE..], true)
    } else {
        (bytes, false)
    }
}

fn score_header(rom: &[u8], mapping: Mapping) -> i32 {
    let offset = mapping.header_offset();
    let Some(header) = rom.get(offset..offset + HEADER_SIZE) else {
        return i32::MIN;
    };
    let checksum = u16::from_le_bytes([header[0x1E], header[0x1F]]);
    let complement = u16::from_le_bytes([header[0x1C], header[0x1D]]);
    let reset_vector = u16::from_le_bytes([header[0x3C], header[0x3D]]);
    let map_mode = header[0x15];

    // A reset vector below $8000 would enter work RAM or I/O, never ROM: on
    // the SNES the CPU reads $00:FFFC, and the low half of bank $00 is not
    // cartridge space. Header fields of blank prototypes (for example an
    // all-$FF table with complement/checksum $FF00/$00FF) can still satisfy
    // the complement relation, so the range check cannot be waived for them.
    if reset_vector < 0x8000 {
        return i32::MIN;
    }

    let mut score: i32 = 0;
    if checksum ^ complement == 0xFFFF {
        score += 8;
    }
    score += 2;
    if map_mode & 0x0F == mapping.map_mode_low() {
        score += 4;
    }
    if map_mode & 0xE0 == 0x20 {
        score += 1;
    }
    if title_is_plausible(header) {
        score += 1;
    }
    if checksum != 0 && checksum != 0xFFFF {
        score += 1;
    }

    // The byte the reset vector points at must be an instruction the CPU could
    // plausibly start on. This follows the public header heuristic in ares
    // (mia/medium/super-famicom.cpp: scoreHeader) so prototypes and demos with
    // a stale or blank header on the other side of the image select the layout
    // whose reset target is actual boot code rather than data.
    let opcode_offset = reset_target_offset(mapping, reset_vector);
    if let Some(&opcode) = rom.get(opcode_offset) {
        score += match opcode {
            // sei; clc; sec; stz $nnnn; jmp $nnnn; jml $nnnnnn
            0x78 | 0x18 | 0x38 | 0x9C | 0x4C | 0x5C => 8,
            // rep; sep; lda/ldx/ldy; jsr; jsl
            0xC2 | 0xE2 | 0xAD | 0xAE | 0xAC | 0xAF | 0xA9 | 0xA2 | 0xA0 | 0x20 | 0x22 => 4,
            // rti; rts; rtl; cmp/cpx/cpy abs
            0x40 | 0x60 | 0x6B | 0xCD | 0xEC | 0xCC => -4,
            // brk; cop; stp; wdm; sbc long,X
            0x00 | 0x02 | 0xDB | 0x42 | 0xFF => -8,
            _ => 0,
        };
    }
    score
}

/// File offset addressed by the CPU reset vector ($00:FFFC value) under a
/// layout. This mirrors the cartridge bus map, not the header's own file
/// offset: ExLoROM's header sits at 0x407FC0, but bank $00:$8000 still maps
/// to the start of the image (0), while HiROM and ExHiROM map it to 0x8000
/// and 0x408000 respectively.
const fn reset_target_offset(mapping: Mapping, reset_vector: u16) -> usize {
    let low = (reset_vector & 0x7FFF) as usize;
    match mapping {
        Mapping::LoRom | Mapping::ExLoRom => low,
        Mapping::HiRom => 0x8000 | low,
        Mapping::ExHiRom => 0x40_8000 | low,
    }
}

fn title_is_plausible(header: &[u8]) -> bool {
    let title = &header[..21];
    let end = title
        .iter()
        .position(|&byte| byte == 0)
        .unwrap_or(title.len());
    end > 0
        && title[..end]
            .iter()
            .all(|&byte| (0x20..0x7F).contains(&byte))
}

fn parse_header(rom: &[u8], mapping: Mapping, header_score: u8) -> RomHeader {
    let offset = mapping.header_offset();
    let header = &rom[offset..offset + HEADER_SIZE];
    let rom_size_code = header[0x17];
    let sram_size_code = header[0x18];
    RomHeader {
        mapping,
        header_offset: offset,
        title: decode_title(&header[..21]),
        map_mode: header[0x15],
        cartridge_type: header[0x16],
        rom_size_code,
        sram_size_code,
        country_code: header[0x19],
        license_code: header[0x1A],
        version: header[0x1B],
        checksum: u16::from_le_bytes([header[0x1E], header[0x1F]]),
        checksum_complement: u16::from_le_bytes([header[0x1C], header[0x1D]]),
        reset_vector: u16::from_le_bytes([header[0x3C], header[0x3D]]),
        declared_rom_size: rom_size_bytes(rom_size_code),
        declared_sram_size: sram_size_bytes(sram_size_code),
        header_score,
    }
}

fn decode_title(bytes: &[u8]) -> String {
    let end = bytes
        .iter()
        .position(|&byte| byte == 0)
        .unwrap_or(bytes.len());
    let text = String::from_utf8_lossy(&bytes[..end]);
    text.chars()
        .map(|character| {
            if character.is_control() {
                ' '
            } else {
                character
            }
        })
        .collect::<String>()
        .trim()
        .to_string()
}

/// Decode the ROM-size header byte into bytes.
///
/// The code is `log2(size in KiB)`; the standard range ends at `$0D`
/// (8 MiB).
pub const fn rom_size_bytes(code: u8) -> Option<usize> {
    if code <= 0x0D {
        Some((1usize << code) * 1024)
    } else {
        None
    }
}

/// Decode the SRAM-size header byte into bytes.
///
/// `$00` means no SRAM; `$01-$0A` select 2 KiB through 1 MiB.
pub const fn sram_size_bytes(code: u8) -> Option<usize> {
    if code == 0 {
        Some(0)
    } else if code <= 0x0A {
        Some((1usize << code) * 1024)
    } else {
        None
    }
}

/// Console video region.
///
/// ares treats the region as a *system* setting, but every commercial image
/// declares one in its header; [`region_for_country`] maps that byte to the
/// timing the cart was built for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum Region {
    /// 60 Hz, 262-line frames, 21,477,272 Hz master clock.
    Ntsc,
    /// 50 Hz, 312-line frames, 21,281,370 Hz master clock.
    Pal,
}

impl Region {
    /// Whether this is the PAL 50 Hz region.
    pub const fn is_pal(self) -> bool {
        matches!(self, Self::Pal)
    }

    /// S-CPU master clock in Hz (ares `Constants::Colorburst::NTSC * 6` and
    /// `Constants::Colorburst::PAL * 4.8`).
    pub const fn master_clock(self) -> u64 {
        match self {
            Self::Ntsc => 21_477_272,
            Self::Pal => 21_281_370,
        }
    }

    /// Scanlines in a non-interlaced frame (ares `PPUcounter::vperiod`).
    pub const fn lines_per_frame(self) -> u16 {
        match self {
            Self::Ntsc => 262,
            Self::Pal => 312,
        }
    }

    /// Scanline at which vblank begins in non-overscan mode (ares
    /// `PPU::updateVideoMode`: `vdisp = 225`).
    pub const fn vdisp(self) -> u16 {
        225
    }
}

/// Video region implied by a header country code.
///
/// Europe and its national variants, China, Australia and Russia shipped
/// 50 Hz PAL hardware; Japan, the Americas and Korea are 60 Hz. Brazil's
/// PAL-M is a 60 Hz system, so it stays on NTSC timing.
pub const fn region_for_country(code: u8) -> Region {
    match code {
        2..=9 | 0x0B | 0x0C | 0x0E..=0x10 => Region::Pal,
        _ => Region::Ntsc,
    }
}

/// Country/region name for a header country code.
pub const fn country_name(code: u8) -> &'static str {
    match code {
        0 => "Japan",
        1 => "USA / Canada",
        2 => "Europe",
        3 => "Sweden",
        4 => "Finland",
        5 => "Denmark",
        6 => "France",
        7 => "Netherlands",
        8 => "Norway",
        9 => "Germany",
        10 => "Brazil",
        11 => "Italy",
        12 => "China",
        13 => "Korea",
        14 => "Australia",
        15 => "Spain",
        16 => "Russia",
        _ => "Unknown",
    }
}

/// Human-readable cartridge type for a header cartridge-type byte.
pub const fn cartridge_type_name(code: u8) -> &'static str {
    match code {
        0x00 => "ROM",
        0x01 => "ROM + RAM",
        0x02 => "ROM + RAM + battery",
        0x03 => "ROM + coprocessor",
        0x04 => "ROM + coprocessor + RAM",
        0x05 => "ROM + coprocessor + RAM + battery",
        0x13 => "ROM + coprocessor + RAM + battery",
        0x1A => "ROM + coprocessor (SuperFX)",
        _ => "Other",
    }
}

/// Competition board for this image, if any.
///
/// Campus Challenge '92 / Nintendo Challenge are 7 Mbit headerless LoROM dumps
/// whose 0x40-byte header matches an exact all-zero pattern with a few
/// vector-area bytes set; that positive signature identifies them without a
/// hash database. PowerFest '94's two images are 18 Mbit LoROM images; the
/// 1m-points image carries a leftover `PREHISTORIK MAN` header storing
/// complement/checksum `$FFFF/$0000` while its computed checksum is `$05A0`,
/// and the 10k-points header's complement/checksum XOR is not `$FFFF`. Their
/// board metadata lives in ares' database (by SHA-256), so without a database
/// the 18 Mbit size, LoROM layout, reset vector and invalid header checksum
/// identify them; an ordinary 18 Mbit LoROM keeps its declared SRAM.
fn competition_board(rom: &[u8], header: &RomHeader) -> Option<Board> {
    if header.mapping != Mapping::LoRom || header.reset_vector != 0x8000 {
        return None;
    }
    if rom.len() == EVENT_CC92_ROM_SIZE
        && rom.get(header.header_offset..header.header_offset + HEADER_SIZE)
            == Some(&EVENT_CC92_HEADER[..])
    {
        return Some(Board::CampusChallenge92);
    }
    if rom.len() == EVENT_PF94_ROM_SIZE
        && (!header.checksum_matches(rom) || header.checksum ^ header.checksum_complement != 0xFFFF)
    {
        return Some(Board::PowerFest94);
    }
    None
}

/// Whether this is one of the 3 MiB `BSC-1A5M-02` / `BSC-1A7M-(01,10)`
/// cartridges.
///
/// ares identifies Derby Stallion '96 and Sound Novel Tsukuuru by SHA-256 in
/// its database and gives them those boards; without a database, the 3 MiB
/// size plus the `B1Z` extended-header serial block is unique to them.
fn is_bsc_1a5m(rom: &[u8], header: &RomHeader) -> bool {
    rom.len() == BSC_1A5M_ROM_SIZE
        && header.mapping == Mapping::LoRom
        && rom.get(BSC_EXTENDED_HEADER..BSC_EXTENDED_HEADER + 3) == Some(b"B1Z")
}

/// ares `BSC-1A5M-02` / `BSC-1A7M-(01,10)` board mapping.
///
/// The board maps 3 MiB of ROM in four 1 MiB windows rather than the plain
/// LoROM mirror: `00-1f:8000-ffff` -> 0x000000, `20-3f:8000-ffff` ->
/// 0x100000, `80-9f:8000-ffff` -> 0x200000, `a0-bf:8000-ffff` -> 0x100000;
/// save RAM stays at `70-7d,f0-ff:0000-7fff` and the `c0-ef` BSMemory slot is
/// unmapped when no slot cartridge is attached (open bus).
fn bsc_map(address: u32, rom_len: usize, sram_len: usize) -> Option<BusTarget> {
    let bank = ((address >> 16) & 0xFF) as u8;
    let offset = (address & 0xFFFF) as usize;
    if offset >= 0x8000 {
        let rom_offset = match bank {
            0x00..=0x1F => (usize::from(bank) << 15) | (offset & 0x7FFF),
            0x20..=0x3F => 0x10_0000 | (usize::from(bank - 0x20) << 15) | (offset & 0x7FFF),
            0x80..=0x9F => 0x20_0000 | (usize::from(bank - 0x80) << 15) | (offset & 0x7FFF),
            0xA0..=0xBF => 0x10_0000 | (usize::from(bank - 0xA0) << 15) | (offset & 0x7FFF),
            _ => return None,
        };
        return (rom_offset < rom_len).then_some(BusTarget::Rom(rom_offset));
    }
    if (0x70..=0x7D).contains(&bank) || (0xF0..=0xFF).contains(&bank) {
        if sram_len == 0 {
            return None;
        }
        let bank7 = usize::from(bank & 0x7F);
        let sram_offset = (((bank7 - 0x70) << 15) | offset) % sram_len;
        return Some(BusTarget::Sram(sram_offset));
    }
    None
}

fn raw_map(mapping: Mapping, address: u32) -> Option<RawTarget> {
    let bank = ((address >> 16) & 0xFF) as u8;
    let offset = (address & 0xFFFF) as usize;

    match mapping {
        Mapping::LoRom => {
            if bank > 0x7D && bank < 0x80 {
                return None; // $7E-$7F is WRAM, not cartridge space.
            }
            let bank7 = usize::from(bank & 0x7F);
            if offset >= 0x8000 {
                Some(RawTarget::Rom((bank7 << 15) | (offset & 0x7FFF)))
            } else if (0x70..=0x7F).contains(&bank7) {
                // ares LOROM-RAM maps save RAM at 70-7d,f0-ff:0000-7fff
                // mask=0x8000: the bank's low bit supplies address bit 15, so
                // a 64 KiB SRAM is contiguous across banks $70/$71 instead of
                // aliasing both on the same 32 KiB window.
                Some(RawTarget::Sram(((bank7 - 0x70) << 15) | offset))
            } else if (0x40..=0x7D).contains(&bank7) {
                Some(RawTarget::Rom((bank7 << 15) | offset))
            } else {
                None
            }
        }
        Mapping::HiRom => {
            if bank <= 0x3F || (0x80..=0xBF).contains(&bank) {
                if offset >= 0x8000 {
                    Some(RawTarget::Rom((usize::from(bank & 0x3F) << 16) | offset))
                } else if (0x6000..=0x7FFF).contains(&offset) && bank & 0x20 != 0 {
                    Some(RawTarget::Sram(offset & 0x1FFF))
                } else {
                    None
                }
            } else if (0x40..=0x7D).contains(&bank) || bank >= 0xC0 {
                Some(RawTarget::Rom((usize::from(bank & 0x3F) << 16) | offset))
            } else {
                None
            }
        }
        Mapping::ExLoRom => {
            if bank > 0x7D && bank < 0x80 {
                return None;
            }
            let bank7 = usize::from(bank & 0x7F);
            let upper = if bank & 0x80 != 0 { 0x40_0000 } else { 0 };
            if offset >= 0x8000 {
                Some(RawTarget::Rom(upper | (bank7 << 15) | (offset & 0x7FFF)))
            } else if (0x70..=0x7F).contains(&bank7) {
                Some(RawTarget::Sram(((bank7 - 0x70) << 15) | offset))
            } else if (0x40..=0x7D).contains(&bank7) {
                Some(RawTarget::Rom(upper | (bank7 << 15) | offset))
            } else {
                None
            }
        }
        Mapping::ExHiRom => {
            if bank >= 0xC0 {
                // Banks $C0-$FF see the first 4 MiB linearly.
                Some(RawTarget::Rom((usize::from(bank - 0xC0) << 16) | offset))
            } else if (0x80..=0xBF).contains(&bank) {
                // Banks $80-$BF expose the upper half of the first 4 MiB.
                if offset >= 0x8000 {
                    Some(RawTarget::Rom((usize::from(bank & 0x3F) << 16) | offset))
                } else if (0x6000..=0x7FFF).contains(&offset) && bank & 0x20 != 0 {
                    Some(RawTarget::Sram(offset & 0x1FFF))
                } else {
                    None
                }
            } else if (0x40..=0x7D).contains(&bank) {
                // Banks $40-$7D see the additional 4 MiB.
                Some(RawTarget::Rom(
                    0x40_0000 | (usize::from(bank - 0x40) << 16) | offset,
                ))
            } else if bank <= 0x3F {
                if offset >= 0x8000 {
                    Some(RawTarget::Rom(
                        0x40_0000 | (usize::from(bank) << 16) | offset,
                    ))
                } else if (0x6000..=0x7FFF).contains(&offset) && bank & 0x20 != 0 {
                    Some(RawTarget::Sram(offset & 0x1FFF))
                } else {
                    None
                }
            } else {
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn update_checksum(rom: &mut [u8], offset: usize) {
        let mut checksum_source = rom.to_vec();
        checksum_source[offset + 0x1C..offset + 0x20].fill(0);
        let base = checksum_source
            .iter()
            .map(|&byte| u32::from(byte))
            .sum::<u32>();
        // The four checksum/complement bytes always sum to 0x01FE.
        let checksum = ((base + 0x01FE) & 0xFFFF) as u16;
        rom[offset + 0x1C..offset + 0x1E].copy_from_slice(&(!checksum).to_le_bytes());
        rom[offset + 0x1E..offset + 0x20].copy_from_slice(&checksum.to_le_bytes());
    }

    fn build_rom(
        mapping: Mapping,
        len: usize,
        title: &str,
        sram_code: u8,
        map_mode: u8,
    ) -> Vec<u8> {
        let mut rom: Vec<u8> = (0..len)
            .map(|index| (index.wrapping_mul(37) & 0xFF) as u8)
            .collect();
        let offset = mapping.header_offset();
        rom[offset..offset + 21].fill(0);
        let end = offset + title.len().min(21);
        rom[offset..end].copy_from_slice(&title.as_bytes()[..end - offset]);
        rom[offset + 0x15] = map_mode;
        rom[offset + 0x16] = 0x02;
        rom[offset + 0x17] = (len / 1024).trailing_zeros() as u8;
        rom[offset + 0x18] = sram_code;
        rom[offset + 0x19] = 1;
        rom[offset + 0x1A] = 0x01;
        rom[offset + 0x1B] = 0;
        rom[offset + 0x3C..offset + 0x3E].copy_from_slice(&0x8000u16.to_le_bytes());
        // Boot code at the reset target, as every real programme ROM has. The
        // reset vector is $00:8000; use the same bus mapping as the core.
        rom[reset_target_offset(mapping, 0x8000)] = 0x78; // sei

        update_checksum(&mut rom, offset);
        rom
    }

    #[test]
    fn cx4_coprocessor_type_is_only_f3() {
        for (cart_type, expected) in [
            (0xF3u8, true),
            (0x03, false),
            (0x05, false),
            (0x34, false),
            (0xF5, false),
            (0x02, false),
        ] {
            let mut rom = build_rom(Mapping::LoRom, 0x4_0000, "CX4 TYPE", 3, 0x20);
            rom[0x7FC0 + 0x16] = cart_type;
            let cartridge = Cartridge::from_bytes(&rom).expect("valid LoRom");
            assert_eq!(
                cartridge.header().uses_cx4_coprocessor(),
                expected,
                "cartridge type {cart_type:02X}"
            );
        }
    }

    #[test]
    fn dsp_coprocessor_types_are_only_the_nec_family() {
        // Installing the NEC DSP for a cart that does not have one is not
        // inert: its window shadows the cartridge's own mapping. The predicate
        // must therefore accept exactly the documented DSP chipset values.
        for (cart_type, expected) in [
            (0x03u8, true),
            (0x04, true),
            (0x05, true),
            (0x23, false),
            (0x34, false),
            (0x35, false),
            (0xF3, false),
            (0xF5, false),
            (0x02, false),
            (0x00, false),
        ] {
            let mut rom = build_rom(Mapping::LoRom, 0x4_0000, "DSP TYPE", 3, 0x20);
            rom[0x7FC0 + 0x16] = cart_type;
            let cartridge = Cartridge::from_bytes(&rom).expect("valid LoRom");
            assert_eq!(
                cartridge.header().uses_dsp_coprocessor(),
                expected,
                "cartridge type {cart_type:02X}"
            );
        }
    }

    #[test]
    fn detects_bsx_cartridge_type() {
        // The released BS-X BIOS carries map mode $30 and cartridge type $E5.
        let mut rom = build_rom(Mapping::LoRom, 0x10_0000, "Satellaview BS-X", 5, 0x20);
        rom[0x7FC0 + 0x15] = 0x30;
        rom[0x7FC0 + 0x16] = 0xE5;
        let cartridge = Cartridge::from_bytes(&rom).expect("valid BS-X");
        assert!(cartridge.header().is_bsx());

        // A plain LoROM cart is not BS-X.
        let plain = build_rom(Mapping::LoRom, 0x4_0000, "PLAIN", 3, 0x20);
        let plain = Cartridge::from_bytes(&plain).expect("valid LoROM");
        assert!(!plain.header().is_bsx());
    }

    #[test]
    fn parses_lorom_header() {
        let rom = build_rom(Mapping::LoRom, 0x4_0000, "LOROM TEST", 3, 0x20);
        let cartridge = Cartridge::from_bytes(&rom).expect("valid LoROM");
        let header = cartridge.header();
        assert_eq!(header.mapping, Mapping::LoRom);
        assert_eq!(header.title, "LOROM TEST");
        assert_eq!(header.map_mode, 0x20);
        assert_eq!(header.country_name(), "USA / Canada");
        assert_eq!(header.declared_rom_size, Some(0x4_0000));
        assert_eq!(header.declared_sram_size, Some(0x2000));
        assert_eq!(header.reset_vector, 0x8000);
        assert!(header.checksum_matches(cartridge.rom()));
        assert_eq!(cartridge.sram().len(), 0x2000);
    }

    #[test]
    fn parses_hirom_header() {
        let rom = build_rom(Mapping::HiRom, 0x4_0000, "HIROM TEST", 5, 0x21);
        let cartridge = Cartridge::from_bytes(&rom).expect("valid HiROM");
        assert_eq!(cartridge.header().mapping, Mapping::HiRom);
        assert_eq!(cartridge.header().title, "HIROM TEST");
        assert_eq!(cartridge.header().declared_sram_size, Some(0x8000));
        assert!(cartridge.header().checksum_matches(cartridge.rom()));
    }

    #[test]
    fn parses_exlorom_header() {
        let rom = build_rom(Mapping::ExLoRom, 0x80_0000, "EXLOROM TEST", 3, 0x22);
        let cartridge = Cartridge::from_bytes(&rom).expect("valid ExLoROM");
        assert_eq!(cartridge.header().mapping, Mapping::ExLoRom);
        assert_eq!(cartridge.header().header_offset, EXLOROM_HEADER);
    }

    #[test]
    fn parses_exhirom_header() {
        let rom = build_rom(Mapping::ExHiRom, 0x80_0000, "EXHIROM TEST", 3, 0x25);
        let cartridge = Cartridge::from_bytes(&rom).expect("valid ExHiROM");
        assert_eq!(cartridge.header().mapping, Mapping::ExHiRom);
        assert_eq!(cartridge.header().header_offset, EXHIROM_HEADER);
    }

    #[test]
    fn strips_copier_header() {
        let rom = build_rom(Mapping::LoRom, 0x4_0000, "COPIER TEST", 0, 0x20);
        let mut smc = vec![0xAA; COPIER_HEADER_SIZE];
        smc.extend_from_slice(&rom);
        let cartridge = Cartridge::from_bytes(&smc).expect("valid SMC");
        assert!(cartridge.has_copier_header());
        assert_eq!(cartridge.rom(), rom.as_slice());
        assert_eq!(cartridge.header().title, "COPIER TEST");
    }

    #[test]
    fn rejects_blank_image() {
        let error = Cartridge::from_bytes(&vec![0u8; 0x8000]).expect_err("blank image");
        assert_eq!(error, RomError::NoValidHeader);
    }

    #[test]
    fn rejects_tiny_image() {
        let error = Cartridge::from_bytes(&[0u8; 16]).expect_err("tiny image");
        assert_eq!(error, RomError::TooSmall { size: 16 });
    }

    #[test]
    fn prefers_scoring_layout() {
        let mut rom = build_rom(Mapping::HiRom, 0x4_0000, "HIROM SCORE", 0, 0x21);
        // Put a deliberately weak LoROM-looking header in the first bank.
        rom[LOROM_HEADER + 0x15] = 0x00;
        rom[LOROM_HEADER + 0x1C..LOROM_HEADER + 0x20].fill(0);
        rom[LOROM_HEADER + 0x3C..LOROM_HEADER + 0x3E].fill(0);
        let cartridge = Cartridge::from_bytes(&rom).expect("valid HiROM");
        assert_eq!(cartridge.header().mapping, Mapping::HiRom);
    }

    #[test]
    fn maps_lorom_bus() {
        let rom = build_rom(Mapping::LoRom, 0x4_0000, "LOROM BUS", 3, 0x20);
        let mut cartridge = Cartridge::from_bytes(&rom).expect("valid LoROM");
        assert_eq!(cartridge.read(0x00_8000), Some(rom[0]));
        assert_eq!(cartridge.read(0x01_8000), Some(rom[0x8000]));
        assert_eq!(cartridge.read(0x80_8000), Some(rom[0]));
        assert_eq!(cartridge.read(0x7E_8000), None);
        assert_eq!(cartridge.read(0x40_0000), Some(rom[0]));

        assert!(cartridge.write(0x70_0000, 0x5A));
        assert_eq!(cartridge.read(0x70_0000), Some(0x5A));
        assert_eq!(cartridge.read(0x70_6000), Some(0x5A));
        assert_eq!(cartridge.read(0xF0_0000), Some(0x5A));
    }

    #[test]
    fn maps_event_cc92_competition_cart_save_ram_and_mcu_ports() {
        // Campus Challenge '92 / Nintendo Challenge are 7 Mbit headerless
        // images. ares' EVENT-CC92 board maps 8 KiB of save RAM at
        // $70-$7D,$F0-$FF, a status/select port at $C0/$E0:0000 and the MCU ROM
        // window over banks $00-$1F,$80-$9F.
        let mut rom = build_rom(Mapping::LoRom, EVENT_CC92_ROM_SIZE, "", 0, 0x20);
        rom[LOROM_HEADER..LOROM_HEADER + HEADER_SIZE].copy_from_slice(&EVENT_CC92_HEADER);
        let mut cartridge = Cartridge::from_bytes(&rom).expect("valid competition cart");
        assert_eq!(cartridge.sram().len(), EVENT_SRAM_SIZE);
        assert!(cartridge.competition().is_some());

        // Save RAM starts at 0xFF and is writable/readable with 8 KiB mirroring.
        assert_eq!(cartridge.read(0x70_0420), Some(0xFF));
        assert!(cartridge.write(0x70_0420, 0x00));
        assert_eq!(cartridge.read(0x70_0420), Some(0x00));
        assert_eq!(cartridge.read(0xF0_0420), Some(0x00));
        assert_eq!(cartridge.read(0x71_0420), Some(0x00));

        // EVENT-CC92 has no generic LoROM mirror. The MCU ROM window covers
        // $00-$1F,$80-$9F:8000-$FFFF; the uPD7725 window at
        // $20-$3F,$A0-$BF:8000-$FFFF is not modelled and reads open bus, as
        // does $40:8000.
        assert_eq!(cartridge.read(0x00_8000), Some(rom[0]));
        assert_eq!(cartridge.read(0x20_8000), None);
        assert_eq!(cartridge.read(0x40_8000), None);

        // Status port reads 0 rather than the ROM mirror at $C0:0000; writes to
        // $E0:0000 latch the ROM bank select.
        assert_eq!(cartridge.read(0xC0_0000), Some(0));
        assert_eq!(cartridge.read(0xE0_0000), None);
        assert!(cartridge.write(0xE0_0000, 0x09));
        assert_eq!(cartridge.read(0x00_8000), Some(rom[0x4_0000]));

        // A same-sized LoROM with a real title is not an EVENT-CC92 board.
        let titled = build_rom(
            Mapping::LoRom,
            EVENT_CC92_ROM_SIZE,
            "NOT A COMP CART",
            0,
            0x20,
        );
        let titled = Cartridge::from_bytes(&titled).expect("valid LoROM");
        assert!(titled.sram().is_empty());
        assert!(titled.competition().is_none());

        // Nor is a differently sized headerless image.
        let other = build_rom(Mapping::LoRom, 0x18_0000, "", 0, 0x20);
        let other = Cartridge::from_bytes(&other).expect("valid LoROM");
        assert!(other.sram().is_empty());
        assert!(other.competition().is_none());
    }

    #[test]
    fn non_ascii_titled_14mbit_lorom_is_not_campus_challenge_92() {
        // An ordinary 14 Mbit LoROM homebrew with a Shift-JIS title, 64 KiB
        // SRAM and a valid checksum must keep its declared save RAM and
        // generic LoROM mapping; a non-ASCII title alone is not CC92 evidence.
        let mut rom = build_rom(Mapping::LoRom, EVENT_CC92_ROM_SIZE, "", 6, 0x20);
        let offset = LOROM_HEADER;
        rom[offset..offset + 4].copy_from_slice(&[0x82, 0xA0, 0x82, 0xA2]);
        update_checksum(&mut rom, offset);
        let mut cartridge = Cartridge::from_bytes(&rom).expect("valid LoROM");
        assert!(cartridge.competition().is_none());
        assert_eq!(cartridge.sram().len(), 0x1_0000);
        assert_eq!(cartridge.header().mapping, Mapping::LoRom);
        assert_eq!(cartridge.header().sram_size_code, 6);
        assert_eq!(cartridge.header().reset_vector, 0x8000);
        assert!(cartridge.header().checksum_matches(cartridge.rom()));
        assert_eq!(cartridge.read(0x80_8000), Some(rom[0]));
        // Generic LoROM folds bank $C0:$0000 to the next 32 KiB window.
        assert_eq!(cartridge.read(0xC0_0000), Some(rom[0x4_0000]));
        assert!(cartridge.write(0x70_0000, 0x5A));
        assert_eq!(cartridge.read(0xF0_0000), Some(0x5A));
    }

    #[test]
    fn maps_event_pf94_powerfest_windows_ports_and_save_ram() {
        // PowerFest '94 is an 18 Mbit image whose ares database entry uses
        // EVENT-PF94: Program $40000, Level-1 $80000, Level-2 $80000,
        // Level-3 $100000; save RAM at $30-$3F,$B0-$BF:6000-$7FFF; ports at
        // $10/$20:6000; and MCU ROM windows over $00-$3F,$80-$BF:8000-$FFFF
        // plus $C0-$FF:0000-$FFFF.
        let mut rom = build_rom(
            Mapping::LoRom,
            EVENT_PF94_ROM_SIZE,
            "PREHISTORIK MAN",
            0,
            0x30,
        );
        // Real PowerFest '94 images carry an invalid checksum; the 1 MiB
        // header stores complement/checksum $FFFF/$0000.
        let header = Mapping::LoRom.header_offset();
        rom[header + 0x1C..header + 0x1E].copy_from_slice(&0xFFFFu16.to_le_bytes());
        rom[header + 0x1E..header + 0x20].copy_from_slice(&0x0000u16.to_le_bytes());
        rom[0x0_0000] = 0x11;
        rom[0x4_0000] = 0x21; // Level-1 start
        rom[0xC_0000] = 0x31; // Level-2 start
        rom[0xC_8000] = 0x32; // Level-2 bank $00:$8000
        rom[0x14_0000] = 0x41; // Level-3 start
        let mut cartridge = Cartridge::from_bytes(&rom).expect("valid PowerFest LoROM");
        let competition = cartridge.competition().expect("EVENT-PF94 board");
        assert_eq!(competition.board(), Board::PowerFest94);
        assert_eq!(cartridge.sram().len(), EVENT_SRAM_SIZE);

        // Default select 0 maps Program ROM; banks $08-$1F mirror it.
        assert_eq!(cartridge.read(0x00_8000), Some(0x11));
        assert_eq!(cartridge.read(0x08_8000), Some(0x11));
        assert_eq!(cartridge.read(0x20_8000), Some(0x11));
        // Ports: status at $10:6000, select at $20:6000.
        assert_eq!(cartridge.read(0x10_6000), Some(0));
        assert_eq!(cartridge.read(0x20_6000), None);
        assert!(cartridge.write(0x10_6000, 0x09));
        assert_eq!(cartridge.read(0x10_6000), Some(0));
        assert!(cartridge.write(0x20_6000, 0x09));
        assert_eq!(cartridge.read(0x00_8000), Some(0x21));
        assert_eq!(cartridge.read(0xC0_0000), Some(0x21));
        assert!(cartridge.write(0x20_6000, 0x0C));
        assert_eq!(cartridge.read(0x00_8000), Some(0x32));
        assert_eq!(cartridge.read(0xC0_0000), Some(0x31));
        assert!(cartridge.write(0x20_6000, 0x0A));
        assert_eq!(cartridge.read(0x00_8000), Some(0x41));
        assert_eq!(cartridge.read(0xC0_0000), Some(0x41));

        // Save RAM occupies the lower half of $30-$3F,$B0-$BF; other lower
        // windows are open bus on this board.
        assert_eq!(cartridge.read(0x30_6000), Some(0xFF));
        assert!(cartridge.write(0x30_6000, 0x5A));
        assert_eq!(cartridge.read(0x30_6000), Some(0x5A));
        assert_eq!(cartridge.read(0xBF_7FFF), Some(0xFF));
        assert_eq!(cartridge.read(0x40_8000), None);
        assert_eq!(cartridge.read(0x40_6000), None);
    }

    #[test]
    fn ordinary_18mbit_lorom_is_not_powerfest94() {
        // A normal 18 Mbit LoROM with a valid header keeps its declared 64 KiB
        // SRAM and generic LoROM mapping instead of becoming EVENT-PF94.
        let rom = build_rom(
            Mapping::LoRom,
            EVENT_PF94_ROM_SIZE,
            "ORDINARY 18MB",
            6,
            0x20,
        );
        let mut cartridge = Cartridge::from_bytes(&rom).expect("valid LoROM");
        assert!(cartridge.competition().is_none());
        assert_eq!(cartridge.sram().len(), 0x1_0000);
        assert!(cartridge.write(0x70_0000, 0x5A));
        assert_eq!(cartridge.read(0x70_0000), Some(0x5A));
    }

    #[test]
    fn maps_bsc_1a5m_3mib_flash_windows() {
        // Derby Stallion '96 / Sound Novel Tsukuuru: ares BSC-1A5M-02 /
        // BSC-1A7M mapping puts banks $80-$9F at ROM offset 0x200000 instead
        // of mirroring banks $00-$1F, and leaves the $40-$7D/$C0-$FF ROM
        // windows (and the unattached BSMemory slot) unmapped.
        let mut rom = build_rom(
            Mapping::LoRom,
            BSC_1A5M_ROM_SIZE,
            "DERBY STALLION 96",
            5,
            0x30,
        );
        rom[BSC_EXTENDED_HEADER..BSC_EXTENDED_HEADER + 6].copy_from_slice(b"B1ZDBJ");
        rom[0x0_054D] = 0x11;
        rom[0x20_054D] = 0x22;
        rom[0x10_0000] = 0x33;
        rom[0x2F_FFFF] = 0x44;
        let mut cartridge = Cartridge::from_bytes(&rom).expect("valid BSC LoROM");
        assert_eq!(cartridge.read(0x00_854D), Some(0x11));
        assert_eq!(cartridge.read(0x80_854D), Some(0x22));
        assert_eq!(cartridge.read(0x20_8000), Some(0x33));
        assert_eq!(cartridge.read(0xA0_8000), Some(0x33));
        assert_eq!(cartridge.read(0x9F_FFFF), Some(0x44));
        assert_eq!(cartridge.read(0x40_8000), None);
        assert_eq!(cartridge.read(0xC0_0000), None);
        assert_eq!(cartridge.read(0x70_1234), Some(0xFF));
        assert!(cartridge.write(0x70_1234, 0x5A));
        assert_eq!(cartridge.read(0x71_1234), Some(0x5A));
        assert_eq!(cartridge.read(0xF0_1234), Some(0x5A));

        // A 3 MiB LoROM without the B1Z extended header keeps plain LoROM.
        let plain = build_rom(Mapping::LoRom, BSC_1A5M_ROM_SIZE, "PLAIN 3MIB", 5, 0x30);
        let plain_cartridge = Cartridge::from_bytes(&plain).expect("valid LoROM");
        assert_eq!(
            plain_cartridge.read(0x80_854D),
            plain_cartridge.read(0x00_854D)
        );
    }

    #[test]
    fn maps_lorom_sram_banks_across_64k_sram() {
        // ares LOROM-RAM wires bank bit 0 to SRAM address bit 15, so banks
        // $70/$71 occupy distinct 32 KiB halves of a 64 KiB save RAM. The
        // fixed-bank fold used to alias both halves onto offset 0x1fff, which
        // made Thoroughbred Breeder III's 512Kbit SRAM probe fail and print
        // "NEED 512RAM!" on screen.
        let rom = build_rom(Mapping::LoRom, 0x4_0000, "LOROM 64K SRAM", 6, 0x20);
        let mut cartridge = Cartridge::from_bytes(&rom).expect("valid LoROM");
        assert_eq!(cartridge.sram().len(), 0x1_0000);
        assert!(cartridge.write(0x70_1FFF, 0x42));
        assert!(cartridge.write(0x71_1FFF, 0x65));
        assert_eq!(cartridge.read(0x70_1FFF), Some(0x42));
        assert_eq!(cartridge.read(0x71_1FFF), Some(0x65));
        // $F0-$FF mirror the same SRAM banks; $72/$73 alias $70/$71 in a 64 KiB
        // image because only bank bit 0 reaches A15.
        assert_eq!(cartridge.read(0xF0_1FFF), Some(0x42));
        assert_eq!(cartridge.read(0xF1_1FFF), Some(0x65));
        assert_eq!(cartridge.read(0x72_1FFF), Some(0x42));
        assert_eq!(cartridge.read(0xFE_1FFF), Some(0x42));
    }

    #[test]
    fn maps_superfx_linear_rom_window() {
        // SuperFX boards wire the ROM banks linearly over the whole image; the
        // plain LoROM `bank << 15` stride is wrong for `$40-$5F/$C0-$DF`. ares
        // maps `40-5f,c0-df:0000-ffff` with no address mask, so `$50:0342`
        // in a 2 MiB image is file offset `0x10_0342`, not `0x08_0342`.
        let mut rom = build_rom(Mapping::LoRom, 0x20_0000, "GSU LINEAR", 0, 0x20);
        rom[LOROM_HEADER + 0x16] = 0x15; // SuperFX + RAM

        // Distinct markers at the two candidate offsets, so the guard is about
        // the mapping rather than build_rom's fill pattern.
        rom[0x10_0342] = 0x42;
        rom[0x10_8342] = 0x99;
        rom[0x08_0342] = 0xBD;
        let cartridge = Cartridge::from_bytes(&rom).expect("valid SuperFX LoROM");
        assert!(cartridge.header().has_superfx());
        assert_ne!(rom[0x10_0342], rom[0x08_0342]);
        assert_eq!(cartridge.read(0x50_0342), Some(0x42));
        assert_eq!(cartridge.read(0x50_8342), Some(0x99));
        assert_eq!(cartridge.read(0xD0_0342), Some(0x42));
        // The first MiB still uses the LoROM window.
        assert_eq!(cartridge.read(0x01_8000), Some(rom[0x8000]));

        // A non-SuperFX LoROM keeps the plain mapping.
        let mut plain_rom = build_rom(Mapping::LoRom, 0x20_0000, "PLAIN LOROM", 0, 0x20);
        plain_rom[0x10_0342] = 0xA5;
        plain_rom[0x08_0342] = 0x5A;
        let plain = Cartridge::from_bytes(&plain_rom).expect("valid LoROM");
        assert!(!plain.header().has_superfx());
        assert_eq!(plain.read(0x50_0342), Some(0x5A));
    }
    /// Cartridge type `$1A` is the GSU-1 board type: `Stunt Race FX` and
    /// `Wild Trax` both declare it. It used to fall outside `has_superfx`
    /// (`$13`-`$15`), so no GSU was attached and the SuperFX linear ROM
    /// window was not applied to either title.
    #[test]
    fn gsu1_type_1a_is_recognised_as_superfx() {
        let mut rom = build_rom(Mapping::LoRom, 0x20_0000, "GSU1 TYPE 1A", 0, 0x20);
        rom[LOROM_HEADER + 0x16] = 0x1A;
        rom[0x10_0342] = 0x42;
        rom[0x08_0342] = 0xBD;
        let cartridge = Cartridge::from_bytes(&rom).expect("valid GSU-1 LoROM");
        assert_eq!(cartridge.header().cartridge_type, 0x1A);
        assert!(
            cartridge.header().has_superfx(),
            "type $1A declares a SuperFX coprocessor"
        );
        assert_ne!(rom[0x10_0342], rom[0x08_0342]);
        assert_eq!(
            cartridge.read(0x50_0342),
            Some(0x42),
            "the linear window must apply to a type-$1A cart"
        );

        // The neighbouring types are unchanged.
        for ty in [0x13u8, 0x14, 0x15] {
            let mut r = build_rom(Mapping::LoRom, 0x20_0000, "GSU TYPES", 0, 0x20);
            r[LOROM_HEADER + 0x16] = ty;
            let c = Cartridge::from_bytes(&r).expect("valid SuperFX LoROM");
            assert!(c.header().has_superfx(), "type {ty:02X} must stay SuperFX");
        }
        // A plain ROM is still not.
        let mut plain = build_rom(Mapping::LoRom, 0x20_0000, "PLAIN", 0, 0x20);
        plain[LOROM_HEADER + 0x16] = 0x00;
        let p = Cartridge::from_bytes(&plain).expect("valid LoROM");
        assert!(!p.header().has_superfx());
    }

    #[test]
    fn maps_hirom_bus() {
        let rom = build_rom(Mapping::HiRom, 0x4_0000, "HIROM BUS", 3, 0x21);
        let mut cartridge = Cartridge::from_bytes(&rom).expect("valid HiROM");
        assert_eq!(cartridge.read(0xC0_0000), Some(rom[0]));
        assert_eq!(cartridge.read(0x00_8000), Some(rom[0x8000]));
        assert_eq!(cartridge.read(0xC0_FFFF), Some(rom[0xFFFF]));
        assert_eq!(cartridge.read(0x40_0000), Some(rom[0]));
        assert_eq!(cartridge.read(0x7E_8000), None);

        assert!(cartridge.write(0x20_6000, 0xA5));
        assert_eq!(cartridge.read(0x20_6000), Some(0xA5));
        assert_eq!(cartridge.read(0xA0_6000), Some(0xA5));
    }

    #[test]
    fn maps_exhirom_bus() {
        let rom = build_rom(Mapping::ExHiRom, 0x80_0000, "EXHIROM BUS", 0, 0x25);
        let cartridge = Cartridge::from_bytes(&rom).expect("valid ExHiROM");
        assert_eq!(cartridge.read(0xC0_0000), Some(rom[0]));
        assert_eq!(cartridge.read(0x40_0000), Some(rom[0x40_0000]));
        assert_eq!(cartridge.read(0x00_8000), Some(rom[0x40_8000]));
        assert_eq!(cartridge.read(0x00_FFC0), Some(rom[EXHIROM_HEADER]));
        assert_eq!(cartridge.read(0x80_8000), Some(rom[0x8000]));
        assert_eq!(cartridge.read(0x80_FFC0), Some(rom[0xFFC0]));
    }

    #[test]
    fn maps_exlorom_bus() {
        let rom = build_rom(Mapping::ExLoRom, 0x80_0000, "EXLOROM BUS", 0, 0x22);
        let cartridge = Cartridge::from_bytes(&rom).expect("valid ExLoROM");
        assert_eq!(cartridge.read(0x00_8000), Some(rom[0]));
        assert_eq!(cartridge.read(0x80_8000), Some(rom[0x40_0000]));
        assert_eq!(cartridge.read(0xC0_0000), Some(rom[0x60_0000]));
        assert_eq!(cartridge.read(0x80_FFC0), Some(rom[EXLOROM_HEADER]));
    }

    #[test]
    fn decodes_size_tables() {
        assert_eq!(rom_size_bytes(0x08), Some(0x4_0000));
        assert_eq!(rom_size_bytes(0x0D), Some(0x80_0000));
        assert_eq!(rom_size_bytes(0x0E), None);
        assert_eq!(sram_size_bytes(0x00), Some(0));
        assert_eq!(sram_size_bytes(0x01), Some(0x800));
        assert_eq!(sram_size_bytes(0x0A), Some(0x10_0000));
        assert_eq!(sram_size_bytes(0x0B), None);
    }

    #[test]
    fn rejects_a_header_candidate_whose_reset_vector_is_not_rom() {
        // A HiROM header whose complement/checksum pair ($00FF/$FF00) satisfies
        // the relation would otherwise be a strong layout candidate, but its
        // reset vector points at $00:00FF. Bank $00 below $8000 is not ROM, so
        // the vector cannot be a boot address; with the LoROM side neutralised
        // this header must be rejected rather than selected.
        let mut rom = build_rom(Mapping::HiRom, 0x4_0000, "HIROM BAD VEC", 0, 0x21);
        let hi = HIROM_HEADER;
        rom[hi + 0x3C..hi + 0x3E].copy_from_slice(&0x00FFu16.to_le_bytes());
        rom[hi + 0x1C..hi + 0x1E].copy_from_slice(&0x00FFu16.to_le_bytes());
        rom[hi + 0x1E..hi + 0x20].copy_from_slice(&0xFF00u16.to_le_bytes());
        // Neutralise the LoROM side so the HiROM candidate is the only one
        // that can reach MIN_HEADER_SCORE: an empty table over a BRK reset
        // target scores 2 + 4 - 8 = -2.
        let lo = LOROM_HEADER;
        rom[lo..lo + 0x40].fill(0);
        rom[0] = 0x00; // BRK: implausible boot opcode for the LoROM vector 0
        let parsed = Cartridge::from_bytes(&rom);
        assert!(
            matches!(&parsed, Err(RomError::NoValidHeader)),
            "a reset vector below $8000 is not ROM and cannot be a boot address: {:?}",
            parsed
                .as_ref()
                .map(|c| (c.header().mapping, c.header().reset_vector))
        );
    }

    #[test]
    fn chooses_the_layout_whose_reset_target_is_boot_code() {
        // The Batman - Revenge of the Joker prototype carries a valid-looking
        // HiROM header whose reset target is $CC (CPY abs, an implausible first
        // instruction) while the LoROM vector enters SEI at offset 0. Layout
        // detection must follow the code, not the stale header alone.
        let mut rom = build_rom(Mapping::HiRom, 0x10_0000, "HIROM CODE", 0, 0x31);
        let hi = HIROM_HEADER;
        rom[hi + 0x3C..hi + 0x3E].copy_from_slice(&0x8011u16.to_le_bytes());
        rom[0x8011] = 0xCC;
        // Empty LoROM header with a valid SEI startup at $00:8000 (offset 0).
        let lo = LOROM_HEADER;
        rom[lo..lo + 0x20].fill(0);
        rom[lo + 0x15] = 0x00;
        rom[lo + 0x16] = 0x00;
        rom[lo + 0x3C..lo + 0x3E].copy_from_slice(&0x8000u16.to_le_bytes());
        rom[0] = 0x78;
        let cartridge = Cartridge::from_bytes(&rom).expect("code-bearing LoROM");
        assert_eq!(cartridge.header().mapping, Mapping::LoRom);
        assert_eq!(cartridge.header().reset_vector, 0x8000);
    }

    #[test]
    fn exlorom_reset_target_maps_to_the_image_start() {
        // ExLoROM's header lives at 0x407FC0, but CPU reset $00:8000 maps to
        // file offset 0 (maps_exlorom_bus). The startup-opcode lookup must
        // follow the bus, not the header offset. With the old base formula
        // (0x407FC0 & !0x7FFF = 0x400000) a decoy LoROM header would win here.
        let mut rom = build_rom(Mapping::ExLoRom, 0x80_0000, "EXLOROM BOOT", 0, 0x22);
        rom[0] = 0x78;
        rom[0x40_0000] = 0x00; // BRK: wrong lookup sees this and penalises -8
        let lo = LOROM_HEADER;
        rom[lo..lo + 21].fill(0);
        rom[lo..lo + 5].copy_from_slice(b"DECOY");
        rom[lo + 0x15] = 0x20;
        rom[lo + 0x16] = 0x00;
        rom[lo + 0x1C..lo + 0x1E].copy_from_slice(&0x0000u16.to_le_bytes());
        rom[lo + 0x1E..lo + 0x20].copy_from_slice(&0xFFFFu16.to_le_bytes());
        rom[lo + 0x3C..lo + 0x3E].copy_from_slice(&0x8000u16.to_le_bytes());
        let cartridge = Cartridge::from_bytes(&rom).expect("valid ExLoROM");
        assert_eq!(cartridge.header().mapping, Mapping::ExLoRom);
        assert_eq!(reset_target_offset(Mapping::LoRom, 0x8000), 0);
        assert_eq!(reset_target_offset(Mapping::ExLoRom, 0x8000), 0);
        assert_eq!(reset_target_offset(Mapping::HiRom, 0x8000), 0x8000);
        assert_eq!(reset_target_offset(Mapping::ExHiRom, 0x8000), 0x40_8000);
    }

    #[test]
    fn blank_header_prefers_hirom_when_only_its_vector_boots() {
        // The Lion King (USA) (Beta 3) image has an all-$FF header table. Its
        // LoROM vector reads $FFFF (data $FF, SBC long,X), while the HiROM
        // vector reads $8000 (SEI at the matching HiROM file offset).
        let mut rom = vec![0xFFu8; 0x30_0000];
        rom[0x7FFC..0x7FFE].copy_from_slice(&0xFFFFu16.to_le_bytes());
        rom[0xFFFC..0xFFFE].copy_from_slice(&0x8000u16.to_le_bytes());
        rom[0x8000] = 0x78;
        let cartridge = Cartridge::from_bytes(&rom).expect("blank HiROM header");
        assert_eq!(cartridge.header().mapping, Mapping::HiRom);
        assert_eq!(cartridge.header().reset_vector, 0x8000);
    }

    #[test]
    fn lenient_parser_recovers_a_headerless_lorom() {
        // An empty ($ff) header table with a plausible $7ffc reset vector but
        // no header score: the startup byte is BRK ($00), so from_bytes has no
        // candidate and the lenient fallback still recovers the arcade reset.
        let mut rom = vec![0xFFu8; 0x2_0000];
        rom[0x7FFC..0x7FFE].copy_from_slice(&0x8000u16.to_le_bytes());
        rom[0..4].fill(0x00);
        let cartridge = Cartridge::from_bytes_lenient(&rom).expect("lenient LoROM");
        assert_eq!(cartridge.header().mapping, Mapping::LoRom);
        assert_eq!(cartridge.header().reset_vector, 0x8000);
        assert_eq!(cartridge.rom().len(), rom.len());
        assert!(Cartridge::from_bytes(&rom).is_err());
    }

    #[test]
    fn maps_country_codes_to_regions() {
        // 60 Hz.
        for code in [0x00u8, 0x01, 0x0A, 0x0D, 0xFF] {
            assert_eq!(region_for_country(code), Region::Ntsc, "code {code:02X}");
        }
        // 50 Hz: Europe and national variants, China, Australia, Russia.
        for code in [
            0x02u8, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0B, 0x0C, 0x0E, 0x0F, 0x10,
        ] {
            assert_eq!(region_for_country(code), Region::Pal, "code {code:02X}");
        }
        assert_eq!(Region::Ntsc.master_clock(), 21_477_272);
        assert_eq!(Region::Pal.master_clock(), 21_281_370);
        assert_eq!(Region::Ntsc.lines_per_frame(), 262);
        assert_eq!(Region::Pal.lines_per_frame(), 312);
    }
}
