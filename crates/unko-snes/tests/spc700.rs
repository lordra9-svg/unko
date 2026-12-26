use unko_snes::spc700::{Flags, Pending, Spc700, SpcBus};

struct Ram {
    data: Vec<u8>,
}

impl Ram {
    fn new() -> Self {
        Self {
            data: vec![0; 0x1_0000],
        }
    }

    fn load(&mut self, address: u16, bytes: &[u8]) {
        self.data[address as usize..address as usize + bytes.len()].copy_from_slice(bytes);
    }
}

impl SpcBus for Ram {
    fn read(&mut self, address: u16) -> u8 {
        self.data[address as usize]
    }

    fn write(&mut self, address: u16, value: u8) {
        self.data[address as usize] = value;
    }
}

fn setup(code: &[u8]) -> (Spc700, Ram) {
    let mut cpu = Spc700::new();
    cpu.pc = 0x0200;
    cpu.sp = 0xEF;
    cpu.flags = Flags::default();
    let mut ram = Ram::new();
    ram.load(0x0200, code);
    (cpu, ram)
}

fn step(cpu: &mut Spc700, ram: &mut Ram) -> u32 {
    let start = cpu.cycles;
    cpu.step(ram);
    (cpu.cycles - start) as u32
}

#[test]
fn lda_immediate() {
    let (mut cpu, mut ram) = setup(&[0xE8, 0x42]);
    assert_eq!(step(&mut cpu, &mut ram), 2);
    assert_eq!(cpu.a, 0x42);
    assert!(!cpu.flags.zero);
    assert!(!cpu.flags.negative);
}

#[test]
fn sta_direct() {
    let (mut cpu, mut ram) = setup(&[0xC4, 0x10]);
    cpu.a = 0x5A;
    assert_eq!(step(&mut cpu, &mut ram), 4);
    assert_eq!(ram.data[0x10], 0x5A);
}

#[test]
fn adc_and_sbc() {
    let (mut cpu, mut ram) = setup(&[0x88, 0x01, 0xA8, 0x01]);
    cpu.a = 0x09;
    step(&mut cpu, &mut ram);
    assert_eq!(cpu.a, 0x0A);
    step(&mut cpu, &mut ram);
    assert_eq!(cpu.a, 0x08);
}

#[test]
fn adc_sets_half_carry_and_overflow() {
    let (mut cpu, mut ram) = setup(&[0x88, 0x01]);
    cpu.a = 0x7F;
    step(&mut cpu, &mut ram);
    assert_eq!(cpu.a, 0x80);
    assert!(cpu.flags.overflow);
    assert!(cpu.flags.negative);
    assert!(cpu.flags.half_carry);
}

#[test]
fn direct_direct_move() {
    let (mut cpu, mut ram) = setup(&[0xFA, 0x10, 0x20]);
    ram.data[0x10] = 0x77;
    assert_eq!(step(&mut cpu, &mut ram), 5);
    assert_eq!(ram.data[0x20], 0x77);
}

#[test]
fn inc_direct() {
    let (mut cpu, mut ram) = setup(&[0xAB, 0x10]);
    ram.data[0x10] = 0xFE;
    assert_eq!(step(&mut cpu, &mut ram), 4);
    assert_eq!(ram.data[0x10], 0xFF);
}

#[test]
fn asl_accumulator() {
    let (mut cpu, mut ram) = setup(&[0x1C]);
    cpu.a = 0x81;
    assert_eq!(step(&mut cpu, &mut ram), 2);
    assert_eq!(cpu.a, 0x02);
    assert!(cpu.flags.carry);
}

#[test]
fn branch_taken_and_not_taken() {
    let (mut cpu, mut ram) = setup(&[0xF0, 0x02, 0x00, 0x00]);
    cpu.flags.zero = true;
    assert_eq!(step(&mut cpu, &mut ram), 4);
    assert_eq!(cpu.pc, 0x0204);

    let (mut cpu, mut ram) = setup(&[0xF0, 0x02, 0x00, 0x00]);
    cpu.flags.zero = false;
    assert_eq!(step(&mut cpu, &mut ram), 2);
    assert_eq!(cpu.pc, 0x0202);
}

#[test]
fn jump_absolute() {
    let (mut cpu, mut ram) = setup(&[0x5F, 0x00, 0x30]);
    assert_eq!(step(&mut cpu, &mut ram), 3);
    assert_eq!(cpu.pc, 0x3000);
}

#[test]
fn call_and_return() {
    let (mut cpu, mut ram) = setup(&[0x3F, 0x00, 0x30]);
    ram.load(0x3000, &[0x6F]);
    assert_eq!(step(&mut cpu, &mut ram), 8);
    assert_eq!(cpu.pc, 0x3000);
    assert_eq!(cpu.sp, 0xED);
    // ares `instructionReturnSubroutine`: read(PC), idle, two pulls.
    assert_eq!(step(&mut cpu, &mut ram), 5);
    assert_eq!(cpu.pc, 0x0203);
    assert_eq!(cpu.sp, 0xEF);
}

#[test]
fn push_and_pop() {
    let (mut cpu, mut ram) = setup(&[0x2D, 0xAE]);
    cpu.a = 0x42;
    assert_eq!(step(&mut cpu, &mut ram), 4);
    assert_eq!(cpu.sp, 0xEE);
    assert_eq!(ram.data[0x01EF], 0x42);
    assert_eq!(step(&mut cpu, &mut ram), 4);
    assert_eq!(cpu.a, 0x42);
    assert_eq!(cpu.sp, 0xEF);
}

#[test]
fn addw_ya_direct() {
    let (mut cpu, mut ram) = setup(&[0x7A, 0x10]);
    cpu.a = 0x34;
    cpu.y = 0x12;
    ram.data[0x10] = 0x78;
    ram.data[0x11] = 0x56;
    assert_eq!(step(&mut cpu, &mut ram), 5);
    assert_eq!(cpu.ya(), 0x68AC);
}

#[test]
fn daa_and_das() {
    let (mut cpu, mut ram) = setup(&[0xDF]);
    cpu.a = 0x9A;
    cpu.flags.carry = false;
    step(&mut cpu, &mut ram);
    assert_eq!(cpu.a, 0x00);
    assert!(cpu.flags.carry);

    let (mut cpu, mut ram) = setup(&[0xBE]);
    cpu.a = 0x00;
    cpu.flags.carry = true;
    cpu.flags.half_carry = false;
    step(&mut cpu, &mut ram);
    assert_eq!(cpu.a, 0xFA);
}

#[test]
fn mul_and_div() {
    let (mut cpu, mut ram) = setup(&[0xCF]);
    cpu.a = 0x10;
    cpu.y = 0x02;
    step(&mut cpu, &mut ram);
    assert_eq!(cpu.ya(), 0x0020);

    let (mut cpu, mut ram) = setup(&[0x9E]);
    cpu.a = 0x10;
    cpu.y = 0x00;
    cpu.x = 0x04;
    step(&mut cpu, &mut ram);
    assert_eq!(cpu.a, 0x04);
    assert_eq!(cpu.y, 0x00);
}

#[test]
fn test_and_set_bits() {
    let (mut cpu, mut ram) = setup(&[0x0E, 0x00, 0x10]);
    cpu.a = 0x0F;
    ram.data[0x1000] = 0xF0;
    step(&mut cpu, &mut ram);
    assert_eq!(ram.data[0x1000], 0xFF);
}

#[test]
fn psw_round_trip() {
    let flags = Flags {
        carry: true,
        zero: true,
        irq_disable: false,
        half_carry: true,
        break_flag: false,
        page: true,
        overflow: false,
        negative: true,
    };
    assert_eq!(Flags::from_byte(flags.to_byte()), flags);
}

#[test]
fn spc700_bit_logic() {
    // AND1 C,/membit with clear bit must clear carry.
    let (mut cpu, mut ram) = setup(&[0x6A, 0x10, 0x20]);
    ram.data[0x10] = 0x02;
    cpu.flags.carry = true;
    step(&mut cpu, &mut ram);
    assert!(!cpu.flags.carry);

    // OR1 C,membit with set bit must set carry.
    let (mut cpu, mut ram) = setup(&[0x0A, 0x10, 0x20]);
    ram.data[0x10] = 0x02;
    cpu.flags.carry = false;
    step(&mut cpu, &mut ram);
    assert!(cpu.flags.carry);

    // ST1 mem.bit writes carry.
    let (mut cpu, mut ram) = setup(&[0xCA, 0x10, 0x20]);
    cpu.flags.carry = true;
    step(&mut cpu, &mut ram);
    assert_eq!(ram.data[0x10] & 0x02, 0x02);
}

/// A bus that defers I/O reads like the APU scheduler, with a port latch the
/// test can change between the deferred access's own clock.
struct DeferredPortBus {
    data: Vec<u8>,
    io: [u8; 4],
    port_reads: [u32; 4],
}

impl DeferredPortBus {
    fn new() -> Self {
        Self {
            data: vec![0; 0x1_0000],
            io: [0; 4],
            port_reads: [0; 4],
        }
    }
}

impl SpcBus for DeferredPortBus {
    fn read(&mut self, address: u16) -> u8 {
        if (0x00F4..=0x00F7).contains(&address) {
            let port = usize::from(address - 0x00F4);
            self.port_reads[port] += 1;
            self.io[port]
        } else {
            self.data[usize::from(address)]
        }
    }

    fn write(&mut self, address: u16, value: u8) {
        if (0x00F4..=0x00F7).contains(&address) {
            self.io[usize::from(address - 0x00F4)] = value;
        } else {
            self.data[usize::from(address)] = value;
        }
    }

    fn split_port_read(&mut self, address: u16) -> bool {
        (0x00F4..=0x00F7).contains(&address)
    }

    fn defer_io_reads(&self) -> bool {
        true
    }
}

fn setup_deferred(code: &[u8]) -> (Spc700, DeferredPortBus) {
    let mut cpu = Spc700::new();
    cpu.pc = 0x0200;
    cpu.sp = 0xEF;
    cpu.flags = Flags::default();
    let mut bus = DeferredPortBus::new();
    bus.data[0x0200..0x0200 + code.len()].copy_from_slice(code);
    (cpu, bus)
}

#[test]
fn direct_direct_compare_defers_io_source_to_access_clock() {
    // CMP $F4,$10 compares the target at $10 against the source port $F4.
    let (mut cpu, mut bus) = setup_deferred(&[0x69, 0xF4, 0x10]);
    bus.data[0x10] = 0x11;
    bus.io[0] = 0x22;
    let start = cpu.cycles;
    // Fetch opcode and source operand; the source read is deferred.
    assert_eq!(cpu.step(&mut bus), 2);
    assert_eq!(
        cpu.pending,
        Some(Pending::DirectDirectCompareSource { source: 0xF4 })
    );
    assert_eq!(bus.port_reads[0], 0);
    // The S-CPU updates the latch before the source's access clock.
    bus.io[0] = 0x10;
    assert_eq!(cpu.step(&mut bus), 4);
    assert_eq!(cpu.pending, None);
    assert_eq!(bus.port_reads[0], 1);
    assert_eq!(cpu.pc, 0x0203);
    assert_eq!(cpu.cycles - start, 6);
    // $11 - $10 = $01: no borrow, positive.
    assert!(cpu.flags.carry);
    assert!(!cpu.flags.zero);
    assert!(!cpu.flags.negative);
}

#[test]
fn direct_direct_compare_defers_io_target_to_access_clock() {
    // CMP $10,$F5: source is RAM at $10, target is the port $F5.
    let (mut cpu, mut bus) = setup_deferred(&[0x69, 0x10, 0xF5]);
    bus.data[0x10] = 0x20;
    bus.io[1] = 0x01;
    // Opcode, source operand, source load, target operand are recorded; the
    // target read is deferred.
    assert_eq!(cpu.step(&mut bus), 4);
    assert_eq!(
        cpu.pending,
        Some(Pending::DirectDirectCompareTarget {
            right: 0x20,
            target: 0xF5,
        })
    );
    assert_eq!(bus.port_reads[1], 0);
    bus.io[1] = 0x15;
    assert_eq!(cpu.step(&mut bus), 2);
    assert_eq!(cpu.pending, None);
    assert_eq!(bus.port_reads[1], 1);
    // $15 - $20 = -$0B: borrow, negative.
    assert!(!cpu.flags.carry);
    assert!(!cpu.flags.zero);
    assert!(cpu.flags.negative);
}

#[test]
fn direct_direct_compare_defers_both_io_operands_in_order() {
    // CMP $F4,$F5 with both operands in the I/O page.
    let (mut cpu, mut bus) = setup_deferred(&[0x69, 0xF4, 0xF5]);
    bus.io[0] = 0x11;
    bus.io[1] = 0x22;
    let start = cpu.cycles;
    assert_eq!(cpu.step(&mut bus), 2);
    assert_eq!(
        cpu.pending,
        Some(Pending::DirectDirectCompareSource { source: 0xF4 })
    );
    assert_eq!(bus.port_reads, [0, 0, 0, 0]);
    bus.io[0] = 0x33;
    assert_eq!(cpu.step(&mut bus), 2);
    assert_eq!(
        cpu.pending,
        Some(Pending::DirectDirectCompareTarget {
            right: 0x33,
            target: 0xF5,
        })
    );
    assert_eq!(bus.port_reads, [1, 0, 0, 0]);
    bus.io[1] = 0x44;
    assert_eq!(cpu.step(&mut bus), 2);
    assert_eq!(cpu.pending, None);
    assert_eq!(bus.port_reads, [1, 1, 0, 0]);
    assert_eq!(cpu.cycles - start, 6);
    // $44 - $33 = $11: no borrow, positive.
    assert!(cpu.flags.carry);
    assert!(!cpu.flags.zero);
    assert!(!cpu.flags.negative);
}

#[test]
fn direct_direct_compare_ram_operands() {
    // CMP $10,$11 stays on the synchronous RAM path.
    let (mut cpu, mut ram) = setup(&[0x69, 0x10, 0x11]);
    ram.data[0x10] = 0x20;
    ram.data[0x11] = 0x30;
    assert_eq!(step(&mut cpu, &mut ram), 6);
    assert_eq!(cpu.pending, None);
    // $30 - $20 = $10: no borrow, positive.
    assert!(cpu.flags.carry);
    assert!(!cpu.flags.zero);
    assert!(!cpu.flags.negative);
}

#[test]
fn direct_read_word_defers_both_io_operands_in_order() {
    // MOVW YA,$F6 reads the low byte from port $F6, idles, then the high byte
    // from port $F7. Each byte is sampled at its own access clock.
    let (mut cpu, mut bus) = setup_deferred(&[0xBA, 0xF6]);
    bus.io[2] = 0x34;
    bus.io[3] = 0x12;
    let start = cpu.cycles;
    assert_eq!(cpu.step(&mut bus), 2);
    assert_eq!(
        cpu.pending,
        Some(Pending::DirectReadWordLow {
            opcode: 0xBA,
            address: 0xF6,
        })
    );
    assert_eq!(bus.port_reads, [0, 0, 0, 0]);
    // The S-CPU updates the low latch before its access clock.
    bus.io[2] = 0x78;
    assert_eq!(cpu.step(&mut bus), 2);
    assert_eq!(
        cpu.pending,
        Some(Pending::DirectReadWordHigh {
            opcode: 0xBA,
            low: 0x78,
            address: 0xF7,
        })
    );
    assert_eq!(bus.port_reads, [0, 0, 1, 0]);
    // The S-CPU updates the high latch before its access clock.
    bus.io[3] = 0x56;
    assert_eq!(cpu.step(&mut bus), 1);
    assert_eq!(cpu.pending, None);
    assert_eq!(bus.port_reads, [0, 0, 1, 1]);
    assert_eq!(cpu.cycles - start, 5);
    assert_eq!(cpu.a, 0x78);
    assert_eq!(cpu.y, 0x56);
}

#[test]
fn direct_read_word_defers_io_high_only() {
    // MOVW YA,$EF: the low byte is RAM and the high byte crosses into the I/O
    // page at $F0.
    let (mut cpu, mut bus) = setup_deferred(&[0xBA, 0xEF]);
    bus.data[0xEF] = 0x34;
    bus.data[0xF0] = 0x12;
    let start = cpu.cycles;
    assert_eq!(cpu.step(&mut bus), 4);
    assert_eq!(
        cpu.pending,
        Some(Pending::DirectReadWordHigh {
            opcode: 0xBA,
            low: 0x34,
            address: 0xF0,
        })
    );
    bus.data[0xF0] = 0x56;
    assert_eq!(cpu.step(&mut bus), 1);
    assert_eq!(cpu.pending, None);
    assert_eq!(cpu.cycles - start, 5);
    assert_eq!(cpu.a, 0x34);
    assert_eq!(cpu.y, 0x56);
}

#[test]
fn direct_compare_word_defers_io_operands() {
    // CMPW YA,$F6 compares against the I/O word read from $F6/$F7.
    let (mut cpu, mut bus) = setup_deferred(&[0x5A, 0xF6]);
    cpu.a = 0x34;
    cpu.y = 0x12;
    bus.io[2] = 0x34;
    bus.io[3] = 0x12;
    assert_eq!(cpu.step(&mut bus), 2);
    assert_eq!(
        cpu.pending,
        Some(Pending::DirectCompareWordLow { address: 0xF6 })
    );
    assert_eq!(bus.port_reads, [0, 0, 0, 0]);
    assert_eq!(cpu.step(&mut bus), 1);
    assert_eq!(
        cpu.pending,
        Some(Pending::DirectCompareWordHigh {
            low: 0x34,
            address: 0xF7,
        })
    );
    assert_eq!(bus.port_reads, [0, 0, 1, 0]);
    bus.io[3] = 0x12;
    assert_eq!(cpu.step(&mut bus), 1);
    assert_eq!(cpu.pending, None);
    assert_eq!(bus.port_reads, [0, 0, 1, 1]);
    assert!(cpu.flags.zero);
    assert!(cpu.flags.carry);
    assert!(!cpu.flags.negative);
}

#[test]
fn direct_direct_write_defers_io_source() {
    // MOV $20,$F4 samples the port after the source's access clock.
    let (mut cpu, mut bus) = setup_deferred(&[0xFA, 0xF4, 0x20]);
    bus.io[0] = 0x11;
    assert_eq!(cpu.step(&mut bus), 2);
    assert_eq!(
        cpu.pending,
        Some(Pending::DirectDirectWriteSource { source: 0xF4 })
    );
    assert_eq!(bus.port_reads, [0, 0, 0, 0]);
    bus.io[0] = 0x22;
    assert_eq!(cpu.step(&mut bus), 3);
    assert_eq!(cpu.pending, None);
    assert_eq!(bus.port_reads, [1, 0, 0, 0]);
    assert_eq!(bus.data[0x20], 0x22);
}

#[test]
fn direct_modify_defers_io_read_and_write() {
    // INC $F4 reads the port at the access clock, then writes it back.
    let (mut cpu, mut bus) = setup_deferred(&[0xAB, 0xF4]);
    bus.io[0] = 0x10;
    assert_eq!(cpu.step(&mut bus), 2);
    assert_eq!(
        cpu.pending,
        Some(Pending::Modify {
            opcode: 0xAB,
            address: 0x00F4,
        })
    );
    assert_eq!(bus.port_reads, [0, 0, 0, 0]);
    bus.io[0] = 0x20;
    assert_eq!(cpu.step(&mut bus), 2);
    assert_eq!(cpu.pending, None);
    assert_eq!(bus.port_reads, [1, 0, 0, 0]);
    assert_eq!(bus.io[0], 0x21);
}

#[test]
fn branch_not_direct_defers_io_operand() {
    // CBNE $F4,rel branches on the port value sampled at the access clock.
    let (mut cpu, mut bus) = setup_deferred(&[0x2E, 0xF4, 0x02, 0x00, 0x00]);
    cpu.a = 0x11;
    bus.io[0] = 0x11;
    let start = cpu.cycles;
    assert_eq!(cpu.step(&mut bus), 2);
    assert_eq!(
        cpu.pending,
        Some(Pending::BranchNotDirect { address: 0xF4 })
    );
    assert_eq!(bus.port_reads, [0, 0, 0, 0]);
    // The updated latch differs from A, so the branch is taken.
    bus.io[0] = 0x12;
    assert_eq!(cpu.step(&mut bus), 5);
    assert_eq!(cpu.pending, None);
    assert_eq!(bus.port_reads, [1, 0, 0, 0]);
    assert_eq!(cpu.cycles - start, 7);
    assert_eq!(cpu.pc, 0x0205);
}

#[test]
fn branch_not_direct_decrement_defers_io_operand() {
    // DBNZ $F4,rel decrements the port value and branches on the result.
    let (mut cpu, mut bus) = setup_deferred(&[0x6E, 0xF4, 0x02, 0x00, 0x00]);
    bus.io[0] = 0x01;
    let start = cpu.cycles;
    assert_eq!(cpu.step(&mut bus), 2);
    assert_eq!(
        cpu.pending,
        Some(Pending::BranchNotDirectDecrement { address: 0xF4 })
    );
    assert_eq!(bus.port_reads, [0, 0, 0, 0]);
    assert_eq!(bus.io[0], 0x01);
    // The updated latch is 0x02; decrement yields 1 (non-zero) and branches.
    bus.io[0] = 0x02;
    assert_eq!(cpu.step(&mut bus), 5);
    assert_eq!(cpu.pending, None);
    assert_eq!(bus.port_reads, [1, 0, 0, 0]);
    assert_eq!(bus.io[0], 0x01);
    assert_eq!(cpu.cycles - start, 7);
    assert_eq!(cpu.pc, 0x0205);
}

#[test]
fn branch_bit_defers_io_operand() {
    // BBC $F4.0,rel tests bit 0 of the port sampled at the access clock.
    let (mut cpu, mut bus) = setup_deferred(&[0x13, 0xF4, 0x02, 0x00, 0x00]);
    bus.io[0] = 0x01;
    let start = cpu.cycles;
    assert_eq!(cpu.step(&mut bus), 2);
    assert_eq!(
        cpu.pending,
        Some(Pending::BranchBit {
            address: 0xF4,
            bit: 0,
            match_value: false,
        })
    );
    assert_eq!(bus.port_reads, [0, 0, 0, 0]);
    // Bit 0 is clear on the updated latch, matching the BBC condition.
    bus.io[0] = 0x02;
    assert_eq!(cpu.step(&mut bus), 5);
    assert_eq!(cpu.pending, None);
    assert_eq!(bus.port_reads, [1, 0, 0, 0]);
    assert_eq!(cpu.cycles - start, 7);
    assert_eq!(cpu.pc, 0x0205);
}

#[test]
fn absolute_bit_modify_defers_io_operand() {
    // AN1 $00F4:0 clears carry when the port bit is clear at the access clock.
    let (mut cpu, mut bus) = setup_deferred(&[0x4A, 0xF4, 0x00]);
    bus.io[0] = 0x01;
    cpu.flags.carry = true;
    assert_eq!(cpu.step(&mut bus), 3);
    assert_eq!(
        cpu.pending,
        Some(Pending::AbsoluteBitModify {
            mode: 2,
            address: 0x00F4,
            bit: 0,
        })
    );
    assert_eq!(bus.port_reads, [0, 0, 0, 0]);
    bus.io[0] = 0x00;
    assert_eq!(cpu.step(&mut bus), 1);
    assert_eq!(cpu.pending, None);
    assert_eq!(bus.port_reads, [1, 0, 0, 0]);
    assert!(!cpu.flags.carry);
}

#[test]
fn direct_indexed_read_defers_io_operand() {
    // MOV A,$00+X with X=$F4 addresses the port $F4 at the access clock.
    let (mut cpu, mut bus) = setup_deferred(&[0xF4, 0x00]);
    cpu.x = 0xF4;
    bus.io[0] = 0x11;
    let start = cpu.cycles;
    assert_eq!(cpu.step(&mut bus), 3);
    assert_eq!(
        cpu.pending,
        Some(Pending::AbsoluteRead {
            opcode: 0xF4,
            address: 0x00F4,
        })
    );
    assert_eq!(bus.port_reads, [0, 0, 0, 0]);
    bus.io[0] = 0x44;
    assert_eq!(cpu.step(&mut bus), 1);
    assert_eq!(cpu.pending, None);
    assert_eq!(bus.port_reads, [1, 0, 0, 0]);
    assert_eq!(cpu.cycles - start, 4);
    assert_eq!(cpu.a, 0x44);
}
