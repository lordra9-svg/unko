use unko_snes::Apu;

/// `SNES_DSP_LATE`: the continuation of a deferred `$F4` read must use the
/// same clock-selection rule as the initial record pass, so recording it does
/// not advance the S-DSP while a queued `$F3` write is still pending.
///
/// `MOV $F3,$F4` reads port 1 and defers the DSP register write; `MOV $F3,$10`
/// performs the same instruction without a deferred read. After the same
/// number of S-SMP clocks the S-DSP clock must be the same.
#[test]
fn dsp_late_continuation_does_not_tick_the_dsp() {
    std::env::set_var("SNES_DSP_LATE", "1");
    assert!(
        unko_snes::apu::dsp_late(),
        "test must run with SNES_DSP_LATE"
    );

    fn run(source: u8) -> (u128, u128) {
        let mut apu = Apu::new();
        apu.spc.pc = 0x0200;
        apu.ram_mut()[0x0200] = 0xFA; // MOV dd,ds
        apu.ram_mut()[0x0201] = source;
        apu.ram_mut()[0x0202] = 0xF3; // DSP address register
        apu.ram_mut()[0x0010] = 0x55;
        apu.set_cpu_port(0, 0x33);
        // Six 1-clock ticks reach the deferred-read resume point.
        for _ in 0..6 {
            apu.tick();
        }
        (apu.dsp_fixed_clock(), apu.smp_fixed_clock())
    }

    let (port_dsp, port_smp) = run(0xF4);
    let (direct_dsp, direct_smp) = run(0x10);
    assert_eq!(
        port_dsp, direct_dsp,
        "MOV $F3,$F4 continuation ticked the DSP: port {port_dsp} vs direct {direct_dsp}"
    );
    assert_eq!(port_smp, direct_smp);
}
