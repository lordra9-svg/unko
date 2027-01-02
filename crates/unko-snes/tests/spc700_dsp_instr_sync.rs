use unko_snes::Apu;

/// `SNES_DSP_INSTR_SYNC`: when a deferred I/O instruction completes in
/// `resume_deferred_read`, the S-DSP must be drained to the completed
/// instruction's S-SMP clock, exactly like the initial record pass does.
/// Without that drain the continuation's clocks leave the S-DSP behind until
/// the next instruction's recording pass.
#[test]
fn deferred_io_instruction_completion_drains_the_dsp() {
    std::env::set_var("SNES_DSP_INSTR_SYNC", "1");
    assert!(
        unko_snes::apu::dsp_instr_sync(),
        "test must run with SNES_DSP_INSTR_SYNC"
    );
    assert!(!unko_snes::apu::dsp_late());

    let mut apu = Apu::new();
    apu.spc.pc = 0x0200;
    apu.ram_mut()[0x0200] = 0xFA; // MOV $F3,$F4: deferred port read
    apu.ram_mut()[0x0201] = 0xF4;
    apu.ram_mut()[0x0202] = 0xF3; // DSP address register
    apu.set_cpu_port(0, 0x33);
    // Tick until the deferred instruction completes.
    for _ in 0..64 {
        apu.tick();
        if apu.instructions == 1 {
            break;
        }
    }
    assert_eq!(apu.instructions, 1, "deferred instruction must complete");
    let dsp = apu.dsp_fixed_clock();
    let smp = apu.smp_fixed_clock();
    assert!(
        dsp >= smp,
        "S-DSP behind the completed instruction's S-SMP clock: dsp {dsp} < smp {smp}"
    );
}
