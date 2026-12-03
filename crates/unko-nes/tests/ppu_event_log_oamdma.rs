//! `UNKO_PPU_EVENT_LOG`: a `$4014` OAM-DMA records a `phase=start` line when
//! the write lands and a `phase=done` line when the 256-byte copy completes,
//! both stamped with the CPU cycle, scanline, dot and PPU frame.
//!
//! Its own integration-test binary so the process-global, one-shot log state
//! starts clean; the vblank/read companion lives in `ppu_event_log.rs`.

use std::fs;
use std::path::PathBuf;

use unko_nes::{CpuBus, System};

fn log_path() -> PathBuf {
    std::env::temp_dir().join(format!("unko-ppu-event-oamdma-{}.log", std::process::id()))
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

/// Reads a `<key>=<number>` field out of an event-log line.
fn field<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    line.split_whitespace()
        .find_map(|token| token.strip_prefix(&format!("{key}=")))
}

#[test]
fn records_oam_dma_start_and_done_once_per_transfer() {
    let path = log_path();
    let _ = fs::remove_file(&path);
    std::env::set_var("UNKO_PPU_EVENT_LOG", &path);

    let mut system = System::from_ines(&idle_nrom()).expect("load synthetic ROM");
    // The first call only presents the power-on frame; two more run real
    // frames so the transfer's `f=` is a frame that has completed.
    system.run_frame();
    system.run_frame();
    system.run_frame();
    assert!(system.ppu.frames > 0, "no frame completed before the DMA");

    // Start a real `$4014` transfer; the next instruction steps the DMA to
    // completion.
    CpuBus::write(&mut system, 0x4014, 0x02);
    system.step_instruction();

    let text = fs::read_to_string(&path).expect("event log was not written");
    let _ = fs::remove_file(&path);
    std::env::remove_var("UNKO_PPU_EVENT_LOG");

    let dma: Vec<&str> = text
        .lines()
        .filter(|line| line.contains("ev=oamdma"))
        .collect();
    assert_eq!(dma.len(), 2, "one start and one done per DMA:\n{text}");
    assert!(
        dma[0].contains("ev=oamdma phase=start"),
        "first line is not the start: {}",
        dma[0]
    );
    assert!(
        dma[1].contains("ev=oamdma phase=done"),
        "second line is not the done: {}",
        dma[1]
    );
    for line in &dma {
        assert_eq!(field(line, "page"), Some("02"), "wrong page: {line}");
        assert_eq!(
            field(line, "oam_addr"),
            Some("00"),
            "wrong OAM address: {line}"
        );
        let frame: u64 = field(line, "f")
            .expect("missing frame field")
            .parse()
            .expect("frame is not a number");
        assert!(frame > 0, "frame not populated: {line}");
        assert!(field(line, "c").is_some(), "missing CPU cycle: {line}");
        assert!(field(line, "y").is_some(), "missing scanline: {line}");
        assert!(field(line, "x").is_some(), "missing dot: {line}");
    }
    assert_eq!(
        field(dma[0], "f"),
        field(dma[1], "f"),
        "a 513-cycle transfer started and finished in different frames:\n{dma:?}"
    );
    let start: u64 = field(dma[0], "c").unwrap().parse().unwrap();
    let done: u64 = field(dma[1], "c").unwrap().parse().unwrap();
    assert!(
        done > start,
        "completion cycle {done} is not after the start cycle {start}"
    );
}
