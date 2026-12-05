//! Power-on memory fills, checked against ares' `PPU::power()`.
//!
//! ares fills CIRAM, OAM and its board CHR RAM with `0xFF` at power-on
//! (`ciram.fill()`, `oam.fill()`, and the board loader's
//! `allocate(size, 0xff)`). These tests pin the two fills unko owns: the PPU's
//! primary OAM and the CHR window a CHR-RAM cartridge supplies. CHR-ROM data
//! must keep coming from the image untouched.

use unko_nes::{Ppu, System, Timing};

/// Minimal NROM image: 16 KiB PRG, `chr_banks` 8 KiB CHR banks.
fn ines(chr_banks: u8, chr_fill: u8) -> Vec<u8> {
    let chr_start = 16 + 16 * 1024;
    let mut rom = vec![0u8; chr_start + usize::from(chr_banks) * 8 * 1024];
    rom[0..4].copy_from_slice(b"NES\x1a");
    rom[4] = 1;
    rom[5] = chr_banks;
    rom[16..chr_start].fill(0xEA);
    rom[16] = 0x4C; // JMP $8000
    rom[17] = 0x00;
    rom[18] = 0x80;
    let vector = chr_start - 4;
    rom[vector] = 0x00;
    rom[vector + 1] = 0x80;
    for (index, byte) in rom[chr_start..].iter_mut().enumerate() {
        *byte = chr_fill.wrapping_add(index as u8 % 64);
    }
    rom
}

#[test]
fn primary_oam_powers_on_filled_with_0xff() {
    let ppu = Ppu::new(Timing::NTSC, vec![0; 0x2000], true, true);
    assert!(
        ppu.oam.iter().all(|&byte| byte == 0xFF),
        "primary OAM must power on as 0xFF like ares' oam.fill()"
    );
}

#[test]
fn chr_ram_cart_powers_on_filled_with_0xff() {
    let system = System::from_ines(&ines(0, 0)).expect("load CHR-RAM image");
    assert_eq!(system.ppu.chr.len(), 0x2000, "one CHR-RAM window");
    assert!(
        system.ppu.chr.iter().all(|&byte| byte == 0xFF),
        "cartridge CHR RAM must power on as 0xFF"
    );
}

#[test]
fn chr_rom_cart_keeps_the_image() {
    let rom = ines(1, 0x40);
    let image = rom[16 + 16 * 1024..].to_vec();
    let system = System::from_ines(&rom).expect("load CHR-ROM image");
    assert_eq!(system.ppu.chr.len(), image.len(), "CHR window size");
    assert!(
        system.ppu.chr == image,
        "CHR-ROM must be copied from the image, not filled"
    );
}
