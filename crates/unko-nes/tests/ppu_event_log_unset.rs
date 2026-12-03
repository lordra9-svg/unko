//! With `UNKO_PPU_EVENT_LOG` unset the event log is silent and creates no
//! file. Its own integration-test binary so the one-shot log state starts
//! clean; the set companion lives in `ppu_event_log.rs`.

use std::fs;
use std::path::PathBuf;

use unko_nes::{Ppu, Timing};

fn log_path() -> PathBuf {
    std::env::temp_dir().join(format!("unko-ppu-event-unset-{}.log", std::process::id()))
}

#[test]
fn is_silent_when_the_variable_is_unset() {
    let path = log_path();
    let _ = fs::remove_file(&path);
    std::env::remove_var("UNKO_PPU_EVENT_LOG");

    let mut ppu = Ppu::new(Timing::NTSC, vec![0; 0x2000], true, false);
    ppu.end_warmup();
    ppu.write_register(0, 0x80);
    ppu.scanline = 241;
    ppu.dot = 3;
    ppu.step_dot();
    ppu.step_dot();
    let _ = ppu.read_register(2);

    assert!(
        !path.exists(),
        "the probe wrote {} with the variable unset",
        path.display()
    );
}
