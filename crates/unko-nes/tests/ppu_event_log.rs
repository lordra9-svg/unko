//! `UNKO_PPU_EVENT_LOG`: the event log records the $2002 vblank set and the
//! read that samples it, at the dots the PPU reports.
//!
//! Its own integration-test binary so the process-global, one-shot log state
//! starts clean; the unset companion lives in `ppu_event_log_unset.rs`.

use std::fs;
use std::path::PathBuf;

use unko_nes::{Ppu, Timing};

fn log_path() -> PathBuf {
    std::env::temp_dir().join(format!("unko-ppu-event-set-{}.log", std::process::id()))
}

#[test]
fn records_vblank_set_and_2002_read_at_their_dots() {
    let path = log_path();
    let _ = fs::remove_file(&path);
    std::env::set_var("UNKO_PPU_EVENT_LOG", &path);

    let mut ppu = Ppu::new(Timing::NTSC, vec![0; 0x2000], true, false);
    ppu.end_warmup();
    ppu.write_register(0, 0x80); // NMI enabled, so the flag drives the line
    ppu.scanline = 241;
    ppu.dot = 0;
    ppu.step_dot(); // dot 0 -> 1
    ppu.step_dot(); // executes dot 1: the flag is set here
    let value = ppu.read_register(2); // sampled after the dot's event

    assert_eq!(value & 0x80, 0x80, "vblank must be visible at the read");
    let text = fs::read_to_string(&path).expect("event log was not written");
    let _ = fs::remove_file(&path);
    std::env::remove_var("UNKO_PPU_EVENT_LOG");

    assert!(
        text.lines()
            .any(|line| line.contains("y=241 x=1 ev=vblank_set")),
        "no vblank_set at (241,1):\n{text}"
    );
    assert!(
        text.lines()
            .any(|line| line.contains("y=241 x=1 ev=nmi_assert")),
        "no nmi_assert at (241,1):\n{text}"
    );
    assert!(
        text.lines()
            .any(|line| line.contains("y=241 x=2 ev=read2002 d=80")),
        "no $2002 read at (241,2) returning $80:\n{text}"
    );
}
