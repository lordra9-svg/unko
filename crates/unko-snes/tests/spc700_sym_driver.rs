use unko_snes::Apu;

/// `SNES_SYM_DRIVER`: the direct driver counts retired S-SMP instructions.
/// MOVW YA,$F6 (both bytes are deferred I/O reads) spans three `Spc700::step`
/// calls; it must still retire as one instruction.
#[test]
fn sym_driver_counts_a_deferred_word_read_once() {
    std::env::set_var("SNES_SYM_DRIVER", "1");
    assert!(
        unko_snes::apu::sym_driver(),
        "test must run with SNES_SYM_DRIVER"
    );
    let mut apu = Apu::new();
    apu.spc.pc = 0x0200;
    apu.spc.flags.page = false;
    apu.ram_mut()[0x0200] = 0xBA; // MOVW YA,$F6
    apu.ram_mut()[0x0201] = 0xF6;
    apu.ram_mut()[0x00F6] = 0x34;
    apu.ram_mut()[0x00F7] = 0x12;
    apu.cpu_write(2, 0x34);
    apu.cpu_write(3, 0x12);

    const RATE: u64 = 21_477_272;
    for clock in 0..1024 {
        apu.advance_master_clock(1, clock, RATE);
        if apu.spc.pc == 0x0202 && apu.spc.pending.is_none() {
            break;
        }
    }
    assert_eq!(apu.spc.pc, 0x0202);
    assert!(apu.spc.pending.is_none(), "MOVW must complete");
    assert_eq!(apu.spc.a, 0x34);
    assert_eq!(apu.spc.y, 0x12);
    assert_eq!(apu.instructions, 1);
}
