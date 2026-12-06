//! Bandai LZ93D50 IRQ counter reload behaviour.
//!
//! Writing `$800B`/`$800C` changes the 16-bit IRQ latch only; the running
//! counter is reloaded from that latch by `$800A` bit 0. ares'
//! `BandaiLZ93D50::writePRG` (`ares/fc/cartridge/board/bandai-lz93d50.cpp`)
//! assigns `irqLatch.byte(0)`/`irqLatch.byte(1)` for those registers and only
//! the `$800A` case does `irqCounter = irqLatch`. Reloading the counter on a
//! latch write restarts the countdown, so a title that rewrites the latch
//! while a split IRQ is pending (Famicom Jump II does) takes the IRQ tens of
//! scanlines late. This test pins the fire time to the latch armed at
//! `$800A`, ignoring a mid-count latch rewrite.

use unko_nes::System;

/// Mapper 153 (Bandai LZ93D50 with 512 KiB PRG, unbanked CHR RAM).
fn lz93d50_image() -> Vec<u8> {
    let prg_len = 512 * 1024;
    let mut prg = vec![0xEAu8; prg_len];
    // Reset handler at $8000: SEI; JMP $8000. It never touches the mapper;
    // the test drives the registers through Cartridge::cpu_write.
    prg[0] = 0x78;
    prg[1] = 0x4C;
    prg[2] = 0x00;
    prg[3] = 0x80;
    // Reset vector -> $8000, in the fixed last PRG bank.
    prg[0x7FFFC] = 0x00;
    prg[0x7FFFD] = 0x80;

    let mut rom = vec![0u8; 16 + prg.len()];
    rom[0..4].copy_from_slice(b"NES\x1a");
    rom[4] = 32; // 512 KiB PRG
    rom[5] = 0; // CHR RAM
    rom[6] = 0x90; // mapper low nibble 9
    rom[7] = 0x90; // mapper high nibble 9 -> mapper 153
    rom[16..].copy_from_slice(&prg);
    rom
}

#[test]
fn lz93d50_latch_write_does_not_reload_the_running_counter() {
    let mut system = System::from_ines(&lz93d50_image()).expect("load mapper 153");
    assert_eq!(system.cart.mapper(), 153);

    // Latch = $0100 = 256 CPU cycles, then arm the counter from it.
    system.cart.cpu_write(0x800B, 0x00);
    system.cart.cpu_write(0x800C, 0x01);
    system.cart.cpu_write(0x800A, 0x01);
    assert!(!system.cart.irq_line(), "IRQ asserted before its countdown");

    // Advance about half the countdown and rewrite the latch bytes. On
    // hardware this only updates the latch; the running counter keeps going.
    let mut cycles = 0u32;
    while cycles < 128 {
        cycles += system.step_instruction().max(1);
    }
    system.cart.cpu_write(0x800B, 0x00);
    system.cart.cpu_write(0x800C, 0x01);

    while !system.cart.irq_line() && cycles < 2_000 {
        cycles += system.step_instruction().max(1);
    }
    assert!(system.cart.irq_line(), "IRQ never asserted");
    assert!(
        (240..=300).contains(&cycles),
        "IRQ fired after {cycles} CPU cycles; a latch rewrite reloaded the          counter (expected ~256, a reload gives ~384)"
    );
}
