//! `UNKO_OAM_RENDER_LOG`: one fixed 260-byte primary-OAM record per frame
//! at the start of visible rendering (scanline 0, dot 0).
//!
//! Its own integration-test binary so the process-global, one-shot log state
//! starts clean; the unset companion lives in `ppu_oam_render_log_unset.rs`.

use std::fs;
use std::path::PathBuf;

use unko_nes::{Ppu, Timing};

fn log_path() -> PathBuf {
    std::env::temp_dir().join(format!("unko-oam-render-{}.log", std::process::id()))
}

#[test]
fn records_one_260_byte_oam_record_per_frame() {
    let path = log_path();
    let _ = fs::remove_file(&path);
    std::env::set_var("UNKO_OAM_RENDER_LOG", &path);

    let mut ppu = Ppu::new(Timing::NTSC, vec![0; 0x2000], true, false);
    ppu.end_warmup();
    // A distinctive byte per OAM address so a misplaced slice is visible.
    for (address, byte) in ppu.oam.iter_mut().enumerate() {
        *byte = address as u8;
    }

    // The PPU powers on part-way through scanline 0, so the first complete
    // frame start is frame 1. Stop just after the wrap into frame 3: dot 0 of
    // frames 1 and 2 has run, which should have written exactly two records.
    while ppu.frames < 3 {
        ppu.step_dot();
    }

    let bytes = fs::read(&path).expect("OAM render log was not written");
    let _ = fs::remove_file(&path);
    std::env::remove_var("UNKO_OAM_RENDER_LOG");

    assert_eq!(
        bytes.len(),
        2 * 260,
        "expected one 260-byte record per frame, got {} bytes",
        bytes.len()
    );
    for (index, expected_frame) in [1u32, 2].into_iter().enumerate() {
        let record = &bytes[index * 260..(index + 1) * 260];
        let frame = u32::from_le_bytes(record[..4].try_into().expect("4-byte frame"));
        assert_eq!(frame, expected_frame, "record {index} frame number");
        assert_eq!(&record[4..], &ppu.oam[..], "record {index} OAM bytes");
    }
}
