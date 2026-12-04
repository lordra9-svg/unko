#![cfg(feature = "debug")]

//! `UNKO_PPU_DUMP_POINT=dma_done`: the PPU dump is written on the cycle
//! the selected frame's `$4014` copy lands its 256th byte, not at a frame
//! boundary. Its own integration-test binary because the path, frame and
//! point come from process-global environment variables.
//!
//! The transfer is started directly and the dump is checked before any
//! `run_frame` call, so a boundary hook cannot have produced the file. The
//! two points share one test because they also share those environment
//! variables.

use std::fs;
use std::path::PathBuf;

use unko_nes::{CpuBus, System};

fn dump_path(suffix: &str) -> PathBuf {
    std::env::temp_dir().join(format!(
        "unko-ppu-dump-dma-done-{}-{suffix}.bin",
        std::process::id()
    ))
}

/// Minimal NROM whose reset vector spins on a `JMP $8000` loop.
fn idle_nrom() -> Vec<u8> {
    let prg_len = 16 * 1024;
    let mut rom = vec![0u8; 16 + prg_len + 8 * 1024];
    rom[0..4].copy_from_slice(b"NES\x1a");
    rom[4] = 1;
    rom[5] = 1;
    for byte in &mut rom[16..16 + prg_len] {
        *byte = 0xEA;
    }
    rom[16] = 0x4C; // JMP $8000
    rom[17] = 0x00;
    rom[18] = 0x80;
    let vector = 16 + prg_len - 4;
    rom[vector] = 0x00;
    rom[vector + 1] = 0x80;
    rom
}

#[test]
fn dma_done_point_writes_at_the_transfer_completion() {
    let mut system = System::from_ines(&idle_nrom()).expect("load synthetic ROM");
    for _ in 0..3 {
        system.run_frame();
    }
    assert!(system.ppu.frames > 0, "no frame completed before the DMA");
    assert_eq!(system.ppu.oam_addr, 0, "test assumes OAMADDR starts at 0");
    let target = system.ppu.frames.to_string();

    // Fill the source page with a pattern that survives the OAM attribute
    // mask (bits 2-4 of every fourth byte).
    let mut source = [0u8; 256];
    for (index, byte) in source.iter_mut().enumerate() {
        *byte = (index as u8).wrapping_mul(7).wrapping_add(3);
    }
    for (index, byte) in source.iter().enumerate() {
        CpuBus::write(&mut system, 0x0200 + index as u16, *byte);
    }
    let expected_oam: Vec<u8> = source
        .iter()
        .enumerate()
        .map(
            |(index, byte)| {
                if index % 4 == 2 {
                    byte & 0xE3
                } else {
                    *byte
                }
            },
        )
        .collect();

    // First the frame point: the same transfer must not write before a frame
    // boundary is reached.
    let frame_path = dump_path("frame");
    let _ = fs::remove_file(&frame_path);
    std::env::set_var("UNKO_PPU_DUMP", &frame_path);
    std::env::set_var("UNKO_PPU_DUMP_POINT", "frame");
    std::env::set_var("UNKO_PPU_DUMP_FRAME", &target);
    CpuBus::write(&mut system, 0x4014, 0x02);
    system.step_instruction();
    let frame_wrote = frame_path.exists();
    let _ = fs::remove_file(&frame_path);

    // Now the DMA point: without any `run_frame`, the only hook that can
    // write the file is the completion one.
    let dma_path = dump_path("dma");
    let _ = fs::remove_file(&dma_path);
    std::env::set_var("UNKO_PPU_DUMP", &dma_path);
    std::env::set_var("UNKO_PPU_DUMP_POINT", "dma_done");
    CpuBus::write(&mut system, 0x4014, 0x02);
    system.step_instruction();
    let dma_done = fs::read(&dma_path).ok();

    let _ = fs::remove_file(&dma_path);
    std::env::remove_var("UNKO_PPU_DUMP");
    std::env::remove_var("UNKO_PPU_DUMP_POINT");
    std::env::remove_var("UNKO_PPU_DUMP_FRAME");

    assert!(
        !frame_wrote,
        "the frame point wrote at DMA completion: {}",
        frame_path.display()
    );
    let dma_done =
        dma_done.unwrap_or_else(|| panic!("dma_done dump was not written: {}", dma_path.display()));
    assert_eq!(
        dma_done.len(),
        10_496,
        "layout must stay 8 KiB CHR + 2 KiB CIRAM + 256 B OAM"
    );
    assert_eq!(
        &dma_done[..8192],
        system.debug_chr().as_slice(),
        "CHR segment does not match the PPU at the completion point"
    );
    assert_eq!(
        &dma_done[8192..8192 + 2048],
        &system.ppu.vram[..0x800],
        "CIRAM segment does not match the PPU at the completion point"
    );
    assert_eq!(
        &dma_done[8192 + 2048..],
        expected_oam.as_slice(),
        "OAM segment is not the just-transferred source page"
    );
    assert!(
        system.ppu.oam[..] == expected_oam[..],
        "the transfer did not finish before the dump"
    );
}
