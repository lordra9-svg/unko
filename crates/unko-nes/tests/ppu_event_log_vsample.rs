//! `UNKO_PPU_EVENT_LOG`: a per-scanline `vsample` records the internal
//! loopy `v`, fine-X and nametable at dot 0 of each line.
//!
//! Its own integration-test binary so the process-global, one-shot log state
//! starts clean; the vblank/read companion lives in `ppu_event_log.rs`.

use std::fs;
use std::path::PathBuf;

use unko_nes::{Ppu, Timing};

fn log_path() -> PathBuf {
    std::env::temp_dir().join(format!("unko-ppu-event-vsample-{}.log", std::process::id()))
}

#[test]
fn records_a_start_of_line_vsample_for_a_rendering_line() {
    let path = log_path();
    let _ = fs::remove_file(&path);
    std::env::set_var("UNKO_PPU_EVENT_LOG", &path);

    let mut ppu = Ppu::new(Timing::NTSC, vec![0; 0x2000], true, false);
    ppu.end_warmup();
    ppu.mask = 0x08; // background rendering enabled
    ppu.scanline = 4; // a visible line
    ppu.dot = 0;
    ppu.v = 0x2ABC; // coarse/fine Y, both nametable bits and coarse X set
    ppu.fine_x = 5;
    ppu.step_dot(); // executes dot 0 and emits the sample

    let text = fs::read_to_string(&path).expect("event log was not written");
    let _ = fs::remove_file(&path);
    std::env::remove_var("UNKO_PPU_EVENT_LOG");

    // v=0x2ABC: nametable bits 10-11 are 0b10.
    let expected = "y=4 x=0 ev=vsample v=2ABC fx=5 nt=2";
    assert!(
        text.lines().any(|line| line.contains(expected)),
        "no {expected} in event log:\n{text}"
    );
}
