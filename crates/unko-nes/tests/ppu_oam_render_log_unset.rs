//! With `UNKO_OAM_RENDER_LOG` unset the render-time OAM log writes nothing.

use std::fs;
use std::path::PathBuf;

use unko_nes::{Ppu, Timing};

fn log_path() -> PathBuf {
    std::env::temp_dir().join(format!("unko-oam-render-unset-{}.log", std::process::id()))
}

#[test]
fn writes_nothing_when_unset() {
    let path = log_path();
    let _ = fs::remove_file(&path);
    std::env::remove_var("UNKO_OAM_RENDER_LOG");

    let mut ppu = Ppu::new(Timing::NTSC, vec![0; 0x2000], true, false);
    ppu.end_warmup();
    while ppu.frames < 3 {
        ppu.step_dot();
    }

    assert!(
        !path.exists(),
        "unset UNKO_OAM_RENDER_LOG created {}",
        path.display()
    );
}
