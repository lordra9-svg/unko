//! S-CPU DMA channels.
//!
//! General-purpose DMA is executed one byte at a time; HDMA walks a table once
//! per scanline and supports direct and indirect entries.

/// Set while HDMA is performing a B-bus write, so the WRAM-port debug log
/// can tell an HDMA write from a general-purpose DMA or CPU write.
pub static HDMA_WRITE_ACTIVE: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
/// One DMA channel's register state.
///
/// Every field powers on as `$FF`. ares declares each with a `0xff` default
/// initialiser and resets channels with `channels[id] = {}`, which
/// value-initialises to those defaults rather than zeroing them (cpu.hpp
/// `struct Channel`, cpu.cpp:294). `Heian Fuuunden` depends on it, and the
/// AccuracySNES `D1.11` test asserts it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DmaChannel {
    /// `$43x0` mode, direction, fixed and reverse bits.
    pub control: u8,
    /// `$43x1` B-bus address.
    pub target: u8,
    /// `$43x2-$43x3` A-bus address.
    pub source: u16,
    /// `$43x4` A-bus bank.
    pub bank: u8,
    /// `$43x5-$43x6` transfer size.
    pub size: u16,
    /// `$43x7` HDMA indirect bank.
    pub indirect_bank: u8,
    /// `$43x8-$43x9` HDMA table address.
    pub hdma_address: u16,
    /// `$43xA` HDMA line counter.
    pub line_counter: u8,
    /// `$43xB`, mirrored at `$43xF`: a scratch byte with no function, but it
    /// does read back what was written (ares `channel.unknown`).
    pub unknown: u8,
}

impl Default for DmaChannel {
    fn default() -> Self {
        Self {
            control: 0xFF,
            target: 0xFF,
            source: 0xFFFF,
            bank: 0xFF,
            size: 0xFFFF,
            indirect_bank: 0xFF,
            hdma_address: 0xFFFF,
            line_counter: 0xFF,
            unknown: 0xFF,
        }
    }
}

/// Per-channel HDMA table cursor.
///
/// ares stores these live fields in `CPU::Channel` itself, sharing the
/// `hdmaAddress` and `lineCounter` register fields and the
/// `transferSize`/`indirectAddress` union. All of them power on as
/// `0xFF...`, so a channel enabled mid-frame before its first `hdmaSetup`
/// transfers from the stale indirect address.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct HdmaState {
    address: u16,
    indirect_address: u16,
    line_counter: u8,
    completed: bool,
    do_transfer: bool,
}

impl Default for HdmaState {
    fn default() -> Self {
        Self {
            address: 0xFFFF,
            indirect_address: 0xFFFF,
            line_counter: 0xFF,
            completed: false,
            do_transfer: false,
        }
    }
}

/// The eight DMA channels and their enable latches.
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub struct Dma {
    channels: [DmaChannel; 8],
    pending: u8,
    /// Channels enabled by a write to `$420C` (HDMA).
    pub hdma_enable: u8,
    /// Completed-frame counter, mirrored from the PPU for debug logging.
    pub debug_frame: u64,
    /// Master clock at the last `$420B`/HDMA run, for debug logs.
    pub debug_clock: u64,
    /// Clock count of the S-CPU access that triggered the current DMA
    /// (ares `status.clockCount` at the DMA tick).
    pub trigger_cycles: u32,
    /// ares `status.dmaActive` for a `$420B` write: `1` waits one bus access,
    /// `2` runs the transfer at the next bus access.
    pub arm: u8,
    /// Channels whose shared `transferSize`/`indirectAddress` union is owned
    /// by HDMA because `hdma_setup` or `hdma_line` ran for them.
    ///
    /// ares clears `dmaEnable` on HDMA-active channels when
    /// `hdmaSetup`/`hdmaTransfer` runs, so no general-DMA byte may publish
    /// into the union after that point even though our pause is deferred to
    /// the age-16 inline edge. A new `$420B` write clears the bit for the
    /// channels it starts.
    hdma_owned: u8,
    hdma: [HdmaState; 8],
}

/// Bus operations used by DMA.
pub trait DmaBus {
    /// Read the A bus. Invalid A-bus addresses must return `0`.
    fn read_a(&mut self, address: u32) -> u8;
    /// Write the A bus. Invalid addresses must be ignored.
    fn write_a(&mut self, address: u32, value: u8);
    /// Read a B-bus register in `$2100-$21FF`.
    fn read_b(&mut self, address: u8) -> u8;
    /// Write a B-bus register in `$2100-$21FF`.
    fn write_b(&mut self, address: u8, value: u8);
    /// Live DMA register file, when this bus drives a real machine.
    ///
    /// The transfer engine publishes per-byte progress into it so an inline
    /// HDMA setup/transfer observes the partially advanced source and count.
    fn dma_registers(&mut self) -> Option<&mut Dma> {
        None
    }
}

impl Dma {
    /// One channel's register state (debug and tests).
    pub const fn channel(&self, index: usize) -> DmaChannel {
        self.channels[index]
    }

    /// One channel's HDMA table cursor: `(address, indirect_address,
    /// line_counter, completed)` (debug).
    pub const fn hdma_cursor(&self, index: usize) -> (u16, u16, u8, bool) {
        let state = &self.hdma[index];
        (
            state.address,
            state.indirect_address,
            state.line_counter,
            state.completed,
        )
    }

    /// Create eight idle channels.
    pub fn new() -> Self {
        Self::default()
    }

    /// Read a DMA register in `$4300-$437F`.
    pub fn read(&self, address: u16) -> u8 {
        let index = usize::from((address >> 4) & 0x07);
        let channel = &self.channels[index];
        match address & 0x0F {
            0x0 => channel.control,
            0x1 => channel.target,
            0x2 => channel.source as u8,
            0x3 => (channel.source >> 8) as u8,
            0x4 => channel.bank,
            0x5 => channel.size as u8,
            0x6 => (channel.size >> 8) as u8,
            0x7 => channel.indirect_bank,
            0x8 => channel.hdma_address as u8,
            0x9 => (channel.hdma_address >> 8) as u8,
            0xA => channel.line_counter,
            0xB | 0xF => channel.unknown,
            _ => 0,
        }
    }

    /// Write a DMA register in `$4300-$437F`.
    pub fn write(&mut self, address: u16, value: u8) {
        let index = usize::from((address >> 4) & 0x07);
        let channel = &mut self.channels[index];
        match address & 0x0F {
            0x0 => channel.control = value,
            0x1 => channel.target = value,
            0x2 => channel.source = (channel.source & 0xFF00) | u16::from(value),
            0x3 => channel.source = (channel.source & 0x00FF) | (u16::from(value) << 8),
            0x4 => channel.bank = value,
            0x5 => channel.size = (channel.size & 0xFF00) | u16::from(value),
            0x6 => channel.size = (channel.size & 0x00FF) | (u16::from(value) << 8),
            0x7 => channel.indirect_bank = value,
            0x8 => channel.hdma_address = (channel.hdma_address & 0xFF00) | u16::from(value),
            0x9 => {
                channel.hdma_address = (channel.hdma_address & 0x00FF) | (u16::from(value) << 8);
            }
            0xA => channel.line_counter = value,
            0xB | 0xF => channel.unknown = value,
            _ => {}
        }
        // ares shares these register fields with the live HDMA engine state:
        // $43x5/$43x6 are the transferSize/indirectAddress union, and
        // $43x8/$43x9/$43xA are hdmaAddress/lineCounter.
        let live = self.channels[index];
        match address & 0x0F {
            0x5 | 0x6 => self.hdma[index].indirect_address = live.size,
            0x8 | 0x9 => self.hdma[index].address = live.hdma_address,
            0xA => self.hdma[index].line_counter = live.line_counter,
            _ => {}
        }
    }

    /// Start any channels whose bit is set and return a copy of the channel
    /// configurations for the transfer engine.
    pub fn take_pending(&mut self) -> Option<([DmaChannel; 8], u8)> {
        if self.pending == 0 {
            return None;
        }
        let mask = self.pending;
        self.pending = 0;
        Some((self.channels, mask))
    }

    /// Latch a write to `$420B`.
    pub fn start(&mut self, mask: u8) {
        // A new general-purpose transfer takes the shared
        // transferSize/indirectAddress union back for the channels it runs.
        self.hdma_owned &= !mask;
        self.pending = mask;
    }

    /// Take the latched `$420B` write as an in-progress transfer.
    pub fn begin_transfer(&mut self) -> Option<DmaTransfer> {
        self.take_pending()
            .map(|(channels, mask)| DmaTransfer::new(channels, mask, self.debug_frame))
    }

    /// Publish a finished transfer's A-bus address and byte count back into
    /// `A1T`/`DAS` (`$43x2-$43x6`).
    ///
    /// ares advances `sourceAddress` and drains `transferSize` inside the
    /// channel register file itself (`Channel::dmaRun`), so the S-CPU can read
    /// `$43x2` after a transfer and find where it ended. Earth Defense Force
    /// walks a display-list that way: it stores each block's start address to
    /// `$4302`, DMAs it, reads `$4302` back, and stops at the first zero byte
    /// after the block. Without the write-back the read-back is always the
    /// original address, the list never advances, and the interpreter at
    /// `$06:8057` spins forever.
    pub fn commit_transfer(&mut self, transfer: &DmaTransfer) {
        for (index, (channel, finished)) in self
            .channels
            .iter_mut()
            .zip(transfer.channels.iter())
            .enumerate()
        {
            // Only a channel the transfer actually ran owns the snapshot's
            // drained registers. An untouched channel keeps whatever live
            // HDMA state it has (including the shared indirect address).
            if transfer.touched & (1 << index) == 0 {
                continue;
            }
            channel.source = finished.source;
            // An HDMA takeover leaves the channel's transferSize/
            // indirectAddress union owned by HDMA; only the partially
            // advanced source is published back from the snapshot. The
            // takeover may have run before the age-16 pause recorded it in
            // `hdma_taken`, so consult `hdma_owned` as well.
            if transfer.hdma_taken & (1 << index) != 0 || self.hdma_owned & (1 << index) != 0 {
                continue;
            }
            channel.size = finished.size;
            // ares shares transferSize/indirectAddress in one union, so the
            // drained DAS is also the live HDMA indirect address.
            self.hdma[index].indirect_address = finished.size;
        }
    }

    /// Latch the HDMA enable mask (ares `$420C`).
    ///
    /// ares only updates each channel's `hdmaEnable` bit here; it does not
    /// reset the HDMA completion/transfer latches or the live cursors.
    pub fn set_hdma_enable(&mut self, mask: u8) {
        self.hdma_enable = mask;
    }

    /// Channels that are HDMA-active (ares `Channel::hdmaActive`): enabled by
    /// `$420C` and not marked completed by the last table reload.
    pub fn hdma_active_mask(&self) -> u8 {
        let mut mask = 0u8;
        for (index, state) in self.hdma.iter().enumerate() {
            if self.hdma_enable & (1 << index) != 0 && !state.completed {
                mask |= 1 << index;
            }
        }
        mask
    }

    /// Reset every HDMA table cursor to the channel's table address.
    ///
    /// The HDMA table lives at `A1T`/`A1B` (`$4302-$4304`), not at `A2A`
    /// (`$4308`); ares `Channel::hdmaSetup` sets `hdmaAddress = sourceAddress`.
    pub fn hdma_reset(&mut self) {
        // ares `Channel::hdmaReset`: only the completion/transfer latches; the
        // address and counter are set by the per-frame setup.
        for state in &mut self.hdma {
            state.completed = false;
            state.do_transfer = false;
        }
    }

    /// Mirror the working table pointer and line counter into the `$4308`/`$430A`
    /// registers.
    ///
    /// ares keeps that state in the channel fields themselves (`hdmaAddress`,
    /// `lineCounter`), so a CPU read-back shows where the table actually is; this
    /// state struct has to publish it back after every change.
    fn hdma_publish(&mut self, index: usize) {
        self.channels[index].size = self.hdma[index].indirect_address;
        self.channels[index].hdma_address = self.hdma[index].address;
        self.channels[index].line_counter = self.hdma[index].line_counter;
    }
    /// Read the next HDMA table entry when the current block has run out
    /// (ares `Channel::hdmaReload`).
    fn hdma_reload(&mut self, bus: &mut impl DmaBus, index: usize, channel: DmaChannel) -> u32 {
        let later_active =
            (index + 1..8).any(|j| self.hdma_enable & (1 << j) != 0 && !self.hdma[j].completed);
        let state = &mut self.hdma[index];
        let mut reads = 0;
        let address = (u32::from(channel.bank) << 16) | u32::from(state.address);
        // ares `Channel::hdmaReload`: the counter byte at the current table
        // cursor is read on every reload, even while the low seven bits of
        // `lineCounter` are still counting down the current block. Only a
        // zero low field advances the cursor and loads a new block.
        let count = bus.read_a(address);
        if state.line_counter & 0x7F != 0 {
            return 0;
        }
        state.address = state.address.wrapping_add(1);
        state.line_counter = count;
        state.completed = count == 0;
        state.do_transfer = count != 0;
        if channel.control & 0x40 != 0 {
            let low = bus.read_a((u32::from(channel.bank) << 16) | u32::from(state.address));
            state.address = state.address.wrapping_add(1);
            // ares `Channel::hdmaReload`: after a completed block, if no later
            // channel is still active (`hdmaFinished()`), the second indirect
            // pointer byte is not read (saving one 8-clock read and leaving
            // `indirectAddress` with the first byte in the high position).
            if state.completed && !later_active {
                state.indirect_address = u16::from(low) << 8;
                reads += 1;
                self.hdma_publish(index);
                return reads;
            }
            let high = bus.read_a((u32::from(channel.bank) << 16) | u32::from(state.address));
            state.address = state.address.wrapping_add(1);
            state.indirect_address = u16::from_le_bytes([low, high]);
            if std::env::var_os("HDMA_RELOAD_LOG").is_some() && index == 5 {
                use std::io::Write;
                if let Ok(mut f) = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open("/tmp/opencode/reload.log")
                {
                    let _ = writeln!(
                        f,
                        "ch5 bank={:02X} countAt={:04X} count={:02X} low={:02X} high={:02X} -> ind={:04X}",
                        channel.bank,
                        state.address.wrapping_sub(3),
                        count,
                        low,
                        high,
                        state.indirect_address
                    );
                }
            }
            reads += 2;
        }
        self.hdma_publish(index);
        reads
    }

    /// Per-frame HDMA setup at V=0 (ares `Channel::hdmaSetup`): restart every
    /// enabled channel at its table and load the first block's counter.
    pub fn hdma_setup(&mut self, bus: &mut impl DmaBus) -> u32 {
        if self.hdma_enable == 0 {
            return 0;
        }
        // Every enabled channel's shared union is rewritten by hdma_publish
        // below; record that HDMA now owns it.
        self.hdma_owned |= self.hdma_enable;
        // ares `CPU::hdmaSetup`: one 8-clock cycle plus 8 clocks per table read.
        let mut cost = 8;
        for index in 0..8 {
            self.hdma[index].do_transfer = true;
            if self.hdma_enable & (1 << index) == 0 {
                continue;
            }
            let channel = self.channels[index];
            let state = &mut self.hdma[index];
            state.address = channel.source;
            state.line_counter = 0;
            state.completed = false;
            cost += 8 + 8 * self.hdma_reload(bus, index, channel);
            self.hdma_publish(index);
        }
        cost
    }

    /// Run one scanline of HDMA transfers (ares `hdmaRun`): transfer the
    /// current block's bytes, then decrement the line counter and reload the
    /// next entry when the block is exhausted.
    ///
    /// Returns the master clocks the transfer's bus reads steal from the CPU.
    /// ares `CPU::hdmaRun` costs 8 for the run plus 8 per table read, and
    /// `Channel::hdmaReload` reads the block counter on *every* line (even
    /// while the block still has lines left); the B-bus write itself is free.
    /// The caller adds the DMA-counter alignment when the debt is paid.
    pub fn hdma_line(&mut self, bus: &mut impl DmaBus) -> u32 {
        let mut active = 0u8;
        for index in 0..8 {
            if self.hdma_enable & (1 << index) != 0 && !self.hdma[index].completed {
                active |= 1 << index;
            }
        }
        if active == 0 {
            return 0;
        }
        // The channels this line actually runs own the shared
        // transferSize/indirectAddress union from here on.
        self.hdma_owned |= active;
        let mut cost = 8u32;
        for index in 0..8 {
            if self.hdma_enable & (1 << index) == 0 || self.hdma[index].completed {
                continue;
            }
            let channel = self.channels[index];
            if self.hdma[index].do_transfer {
                let length = match channel.control & 0x07 {
                    0 => 1,
                    1 | 2 | 6 => 2,
                    _ => 4,
                };
                for offset in 0..length {
                    let target_offset = match channel.control & 0x07 {
                        1 | 5 => (offset & 1) as u8,
                        3 | 7 => ((offset >> 1) & 1) as u8,
                        4 => offset as u8,
                        _ => 0,
                    };
                    let target = channel.target.wrapping_add(target_offset);
                    let indirect = channel.control & 0x40 != 0;
                    let state = &mut self.hdma[index];
                    let address = if indirect {
                        (u32::from(channel.indirect_bank) << 16) | u32::from(state.indirect_address)
                    } else {
                        (u32::from(channel.bank) << 16) | u32::from(state.address)
                    };
                    let value = bus.read_a(address);
                    if std::env::var_os("HDMA_LOG").is_some()
                        && ((0x21..=0x22).contains(&target) || target == 0x80)
                    {
                        use std::io::Write;
                        if let Ok(mut f) = std::fs::OpenOptions::new()
                            .create(true)
                            .append(true)
                            .open("/tmp/opencode/hdma.log")
                        {
                            let _ = writeln!(
                                f,
                                "clock={} ch{} target={:02X} value={:02X} addr={:06X} indirect={} ctrl={:02X} bank={:02X} iaddr={:04X} ibank={:02X}",
                                self.debug_clock,
                                index,
                                target,
                                value,
                                address,
                                indirect,
                                channel.control,
                                channel.bank,
                                state.indirect_address,
                                channel.indirect_bank
                            );
                        }
                    }
                    // ares `Channel::transfer`: a set direction bit makes
                    // the transfer B->A (read the B-bus register, write the
                    // A-bus address) instead of A->B. The power-on channel
                    // state has `direction=1` (DMAP=$FF), so an unconfigured
                    // HDMA channel must not write its wrapped B-bus target.
                    if channel.control & 0x80 != 0 {
                        let valid_target = !(target == 0x80
                            && ((address & 0xFE_0000) == 0x7E_0000 || (address & 0x40_E000) == 0));
                        let value = if valid_target { bus.read_b(target) } else { 0 };
                        if valid_a(address) {
                            bus.write_a(address, value);
                        }
                        // ares `Channel::readB` steps 4+4 clocks; `writeA` is free.
                        cost += 8;
                    } else {
                        HDMA_WRITE_ACTIVE.store(true, std::sync::atomic::Ordering::Relaxed);
                        bus.write_b(target, value);
                        HDMA_WRITE_ACTIVE.store(false, std::sync::atomic::Ordering::Relaxed);
                    }
                    cost += 8;
                    if indirect {
                        state.indirect_address = state.indirect_address.wrapping_add(1);
                    } else {
                        state.address = state.address.wrapping_add(1);
                    }
                }
            }
            let state = &mut self.hdma[index];
            state.line_counter = state.line_counter.wrapping_sub(1);
            state.do_transfer = state.line_counter & 0x80 != 0;
            // The reload counter is read every line; only an indirect reload
            // additionally reads the two pointer bytes.
            cost += 8;
            cost += 8 * self.hdma_reload(bus, index, channel);
            self.hdma_publish(index);
            if std::env::var_os("HDMA_LINE_LOG").is_some() && index == 5 {
                use std::io::Write;
                if let Ok(mut f) = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open("/tmp/opencode/hdmaline.log")
                {
                    let st = &self.hdma[index];
                    let _ = writeln!(
                        f,
                        "ours ch5 table={:04X} ind={:04X} lc={:02X} done={} xfer={}",
                        st.address,
                        st.indirect_address,
                        st.line_counter,
                        st.completed,
                        st.do_transfer
                    );
                }
            }
        }
        cost
    }
}

/// A general-purpose DMA transfer in progress.
///
/// The transfer is driven one A/B byte at a time so the system can advance the
/// PPU, APU and IRQ comparators for each eight-clock DMA cycle. ares runs the
/// same way, which keeps a sprite or VRAM upload aligned with the scanline it
/// lands on.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DmaTransfer {
    channels: [DmaChannel; 8],
    mask: u8,
    channel: usize,
    /// ares `CPU::dmaRun` charges one eight-clock cycle before any channel.
    pub(crate) whole_charged: bool,
    setup: bool,
    transferred: u32,
    count: u32,
    /// ares `counter.dma`: pre-alignment + run + reads (no DRAM refresh).
    pub(crate) accum: u32,
    /// Channels whose setup/transfer actually started in this transfer.
    ///
    /// `commit_transfer` publishes the drained `A1T`/`DAS` values back into
    /// the channel registers; channels this transfer never ran must keep their
    /// live HDMA progress (the shared `DAS`/`indirectAddress` union included).
    touched: u8,
    /// Channels HDMA took over while this transfer was open.
    ///
    /// ares `Channel::hdmaSetup`/`hdmaTransfer` clear `dmaEnable` on
    /// HDMA-active channels; those channels keep their live
    /// `transferSize`/`indirectAddress` union (the HDMA pointer), so
    /// `commit_transfer` only publishes their partially advanced source.
    hdma_taken: u8,
    /// Completed-frame counter, for debug logging.
    debug_frame: u64,
}

impl DmaTransfer {
    fn new(channels: [DmaChannel; 8], mask: u8, debug_frame: u64) -> Self {
        Self {
            channels,
            mask,
            channel: 0,
            whole_charged: false,
            setup: true,
            transferred: 0,
            count: 0,
            accum: 0,
            touched: 0,
            hdma_taken: 0,
            debug_frame,
        }
    }

    /// Whether any channel still has bytes or setup left.
    pub const fn busy(&self) -> bool {
        self.mask != 0
    }

    /// Whether the next [`Self::step`] performs an A/B bus read (and can
    /// therefore be split around the read like ares `Channel::readA/readB`).
    pub const fn next_is_read(&self) -> bool {
        self.mask != 0 && self.whole_charged && !self.setup
    }

    /// Channels still waiting to run or mid-transfer.
    pub(crate) const fn remaining_mask(&self) -> u8 {
        self.mask
    }

    /// Whether the next step sets up a channel (or the current one finished).
    pub(crate) const fn in_setup(&self) -> bool {
        self.setup
    }

    /// Channel currently being transferred.
    pub(crate) const fn current_channel(&self) -> usize {
        self.channel
    }

    /// ares `Channel::hdmaTransfer`/`hdmaSetup` clears `dmaEnable` on the
    /// channels HDMA takes over, pausing an in-progress general-purpose
    /// transfer. Drop those channels from the remaining mask; if another
    /// channel is still enabled the transfer continues with it.
    pub(crate) fn pause_channels(&mut self, mask: u8) {
        let before = self.mask;
        self.mask &= !mask;
        // HDMA owns the union of every channel it paused, including one whose
        // general transfer already finished.
        self.hdma_taken |= mask;
        // Only pausing the channel that is mid-transfer interrupts it; a
        // paused future channel is simply skipped when the loop reaches it.
        if !self.setup && self.mask != before && mask & (1 << self.channel) != 0 {
            self.setup = true;
        }
    }

    /// Publish one channel's byte progress into the live register file.
    ///
    /// ares advances `sourceAddress` and drains the
    /// `transferSize`/`indirectAddress` union inside the live `Channel` on
    /// every byte, so an inline HDMA setup/transfer observes the partially
    /// advanced A-bus address and count. Once HDMA takes the channel over it
    /// owns the union, so a taken-over channel only keeps its advanced source;
    /// `hdma_owned` records that from the moment `hdma_setup`/`hdma_line`
    /// ran, before the deferred age-16 pause sets `hdma_taken`.
    fn publish_channel(&self, index: usize, dma: &mut Dma) {
        let channel = &self.channels[index];
        dma.channels[index].source = channel.source;
        if self.hdma_taken & (1 << index) == 0 && dma.hdma_owned & (1 << index) == 0 {
            dma.channels[index].size = channel.size;
            dma.hdma[index].indirect_address = channel.size;
        }
    }

    /// Execute one DMA step and return the master clocks it consumed.
    ///
    /// A channel begins with an eight-clock setup step, then transfers one A/B
    /// byte per step.
    pub fn step(&mut self, bus: &mut impl DmaBus) -> u32 {
        if self.mask == 0 {
            return 0;
        }
        if !self.whole_charged {
            // ares `CPU::dmaRun`: `counter.dma += 8; step(8);` once per trigger,
            // before the per-channel `Channel::dmaRun` setup cycle.
            self.whole_charged = true;
            return 8;
        }
        if self.setup {
            let index = self.mask.trailing_zeros() as usize;
            self.channel = index;
            self.touched |= 1 << index;
            let channel = self.channels[index];
            self.count = if channel.size == 0 {
                0x1_0000
            } else {
                u32::from(channel.size)
            };
            self.transferred = 0;
            self.setup = false;
            if self.count == 0 {
                self.mask &= !(1 << index);
                self.setup = true;
            }
            return 8;
        }

        let channel = &mut self.channels[self.channel];
        let mode = channel.control & 0x07;
        let fixed = channel.control & 0x08 != 0;
        let reverse = channel.control & 0x10 != 0;
        let direction = channel.control & 0x80 != 0;
        let index_in_transfer = self.transferred;
        let target = channel.target.wrapping_add(match mode {
            1 | 5 => (index_in_transfer & 1) as u8,
            3 | 7 => ((index_in_transfer >> 1) & 1) as u8,
            4 => (index_in_transfer & 3) as u8,
            _ => 0,
        });
        let address = (u32::from(channel.bank) << 16) | u32::from(channel.source);
        let valid_target =
            !(target == 0x80 && ((address & 0xFE_0000) == 0x7E_0000 || (address & 0x40_E000) == 0));
        if direction {
            let value = if valid_target { bus.read_b(target) } else { 0 };
            if valid_a(address) {
                bus.write_a(address, value);
            }
        } else {
            let value = if valid_a(address) {
                bus.read_a(address)
            } else {
                0
            };
            if valid_target {
                if let Some(path) = std::env::var_os("DMA_LOG") {
                    use std::io::Write;
                    if matches!(target, 0x18 | 0x19) && self.debug_frame >= 300 {
                        if let Ok(mut f) = std::fs::OpenOptions::new()
                            .create(true)
                            .append(true)
                            .open(path)
                        {
                            let _ = writeln!(
                                f,
                                "B={:02X} A={:06X} data={:02X} mode={} n={}",
                                target, address, value, mode, index_in_transfer
                            );
                        }
                    }
                }
                bus.write_b(target, value);
            }
        }
        if !fixed {
            channel.source = if reverse {
                channel.source.wrapping_sub(1)
            } else {
                channel.source.wrapping_add(1)
            };
        }
        // ares drains the count in the register file itself: its transfer loop
        // is `while(dmaEnable && --transferSize)`, so `$43x5-6` read 0 once the
        // channel has finished (and the live value mid-transfer).
        channel.size = channel.size.wrapping_sub(1);
        self.transferred += 1;
        let index = self.channel;
        if let Some(dma) = bus.dma_registers() {
            self.publish_channel(index, dma);
        }
        if self.transferred >= self.count {
            self.mask &= !(1 << index);
            self.setup = true;
        }
        8
    }
}

/// Run the general-purpose DMA channels selected by `mask` to completion.
///
/// Returns the number of master clocks the CPU was stalled.
pub fn run(channels: &[DmaChannel; 8], mask: u8, bus: &mut impl DmaBus) -> u32 {
    let mut transfer = DmaTransfer::new(*channels, mask, 0);
    let mut cycles = 0;
    while transfer.busy() {
        cycles += transfer.step(bus);
    }
    cycles
}

fn valid_a(address: u32) -> bool {
    if (address & 0x40_FF00) == 0x2100 {
        return false;
    }
    if (address & 0x40_FE00) == 0x4000 {
        return false;
    }
    if (address & 0x40_FFE0) == 0x4200 {
        return false;
    }
    if (address & 0x40_FF80) == 0x4300 {
        return false;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Bus {
        ram: Vec<u8>,
        writes: Vec<(u8, u8)>,
    }

    impl DmaBus for Bus {
        fn read_a(&mut self, address: u32) -> u8 {
            self.ram[(address & 0xFFFF) as usize]
        }

        fn write_a(&mut self, address: u32, value: u8) {
            self.ram[(address & 0xFFFF) as usize] = value;
        }

        fn read_b(&mut self, _address: u8) -> u8 {
            0
        }

        fn write_b(&mut self, address: u8, value: u8) {
            self.writes.push((address, value));
        }
    }

    struct LiveBus<'a> {
        ram: Vec<u8>,
        writes: Vec<(u8, u8)>,
        dma: &'a mut Dma,
    }

    impl DmaBus for LiveBus<'_> {
        fn read_a(&mut self, address: u32) -> u8 {
            self.ram[(address & 0xFFFF) as usize]
        }

        fn write_a(&mut self, address: u32, value: u8) {
            self.ram[(address & 0xFFFF) as usize] = value;
        }

        fn read_b(&mut self, _address: u8) -> u8 {
            0
        }

        fn write_b(&mut self, address: u8, value: u8) {
            self.writes.push((address, value));
        }

        fn dma_registers(&mut self) -> Option<&mut Dma> {
            Some(self.dma)
        }
    }

    struct DirectionBus {
        ram: Vec<u8>,
        reads_b: Vec<u8>,
        writes_a: Vec<(u32, u8)>,
        writes_b: Vec<(u8, u8)>,
    }

    impl DmaBus for DirectionBus {
        fn read_a(&mut self, address: u32) -> u8 {
            self.ram[(address & 0xFFFF) as usize]
        }

        fn write_a(&mut self, address: u32, value: u8) {
            self.writes_a.push((address, value));
        }

        fn read_b(&mut self, address: u8) -> u8 {
            self.reads_b.push(address);
            0x5A
        }

        fn write_b(&mut self, address: u8, value: u8) {
            self.writes_b.push((address, value));
        }
    }

    struct CountBus {
        ram: Vec<u8>,
        reads: u32,
    }

    impl DmaBus for CountBus {
        fn read_a(&mut self, address: u32) -> u8 {
            self.reads += 1;
            self.ram[(address & 0xFFFF) as usize]
        }

        fn write_a(&mut self, address: u32, value: u8) {
            self.ram[(address & 0xFFFF) as usize] = value;
        }

        fn read_b(&mut self, _address: u8) -> u8 {
            0
        }

        fn write_b(&mut self, _address: u8, _value: u8) {}
    }

    #[test]
    fn hdma_enable_midframe_keeps_live_state_like_ares() {
        // ares `$420C` only sets hdmaEnable; it does not reset the live
        // channels. A channel enabled after the line-0 `hdmaSetup` runs from
        // the power-on 0xFF live state: indirectAddress 0xFFFF, lineCounter
        // 0xFF, with `hdmaDoTransfer` already set by setup for every channel.
        let mut dma = Dma::new();
        // A different channel being enabled makes the line-0 setup run and set
        // doTransfer on channel 0 too, while leaving channel 0's live state
        // untouched because its enable bit is clear.
        dma.write(0x4310, 0x00); // channel 1: direct, one byte
        dma.write(0x4311, 0x00);
        dma.write(0x4312, 0x00);
        dma.write(0x4313, 0x10);
        dma.write(0x4314, 0x7E);
        dma.set_hdma_enable(0x02);
        let mut bus = Bus {
            ram: vec![0; 0x10000],
            writes: Vec::new(),
        };
        bus.ram[0x1000] = 0x01;
        dma.hdma_setup(&mut bus);

        // Mid-frame the game configures channel 0 as indirect mode 3 (four
        // bytes: CGADD, CGADD, CGDATA, CGDATA) and writes A2A = 0x8001.
        dma.write(0x4300, 0x43);
        dma.write(0x4301, 0x21);
        dma.write(0x4302, 0x00);
        dma.write(0x4303, 0x80);
        dma.write(0x4304, 0x7E);
        dma.write(0x4307, 0x7E);
        dma.write(0x4308, 0x01);
        dma.write(0x4309, 0x80);
        dma.set_hdma_enable(0x01);
        bus.ram[0xFFFF] = 0xE9;
        bus.ram[0x0000] = 0x00;
        bus.ram[0x0001] = 0x00;
        bus.ram[0x0002] = 0xB2;

        let start = bus.writes.len();
        dma.hdma_line(&mut bus);
        assert_eq!(
            &bus.writes[start..],
            &[(0x21, 0xE9), (0x21, 0x00), (0x22, 0x00), (0x22, 0xB2)]
        );
    }

    #[test]
    fn general_dma_drains_the_shared_hdma_indirect_address() {
        // ares stores transferSize and indirectAddress in one union, so a
        // general DMA that drains DAS ($43x5-6) to zero must also leave the
        // HDMA indirect address at zero rather than a stale old size.
        let mut dma = Dma::new();
        dma.write(0x4300, 0x40); // indirect HDMA mode, one byte
        dma.write(0x4301, 0x00);
        dma.write(0x4302, 0x00);
        dma.write(0x4303, 0x10);
        dma.write(0x4304, 0x7E);
        dma.write(0x4305, 0x01); // one byte
        dma.write(0x4306, 0x00);
        assert_eq!(dma.hdma_cursor(0).1, 1);

        dma.start(0x01);
        let mut transfer = dma.begin_transfer().expect("transfer");
        let mut bus = Bus {
            ram: vec![0; 0x10000],
            writes: Vec::new(),
        };
        bus.ram[0x1000] = 0x42;
        while transfer.busy() {
            transfer.step(&mut bus);
        }
        dma.commit_transfer(&transfer);
        assert_eq!(dma.channel(0).size, 0);
        assert_eq!(dma.read(0x4305), 0);
        assert_eq!(dma.read(0x4306), 0);
        assert_eq!(dma.hdma_cursor(0).1, 0);
    }

    #[test]
    fn general_dma_keeps_untouched_channels_hdma_progress() {
        // Only channels the general transfer actually ran may publish the
        // snapshot's drained A1T/DAS back into the register file. A channel
        // that only did HDMA while another channel ran general DMA must keep
        // its live HDMA cursor and shared indirect address.
        let mut dma = Dma::new();
        // Channel 0: general DMA one byte from $7E:3000 to B-bus $00.
        dma.write(0x4300, 0x00);
        dma.write(0x4301, 0x00);
        dma.write(0x4302, 0x00);
        dma.write(0x4303, 0x30);
        dma.write(0x4304, 0x7E);
        dma.write(0x4305, 0x01);
        dma.write(0x4306, 0x00);
        // Channel 1: indirect HDMA, one byte per line, table at $7E:1000.
        dma.write(0x4310, 0x40);
        dma.write(0x4311, 0x00);
        dma.write(0x4312, 0x00);
        dma.write(0x4313, 0x10);
        dma.write(0x4314, 0x7E);
        dma.write(0x4317, 0x7E);
        dma.set_hdma_enable(0x02);

        let mut bus = Bus {
            ram: vec![0; 0x10000],
            writes: Vec::new(),
        };
        bus.ram[0x1000] = 0x01; // one-line block
        bus.ram[0x1001] = 0x00;
        bus.ram[0x1002] = 0x20; // indirect pointer $2000
        bus.ram[0x1003] = 0x02; // next block still has lines left
        bus.ram[0x1004] = 0x00;
        bus.ram[0x1005] = 0x30; // next indirect pointer $3000
        bus.ram[0x3000] = 0x42;
        bus.ram[0x3010] = 0x99;
        dma.hdma_setup(&mut bus);
        dma.hdma_line(&mut bus);
        assert_eq!(dma.hdma_cursor(1), (0x1006, 0x3000, 2, false));

        dma.start(0x01);
        let mut transfer = dma.begin_transfer().expect("transfer");
        // HDMA on channel 1 advances while the general transfer is open.
        dma.hdma_line(&mut bus);
        let expected = (0x1006, 0x3001, 1, false);
        assert_eq!(dma.hdma_cursor(1), expected);

        while transfer.busy() {
            transfer.step(&mut bus);
        }
        dma.commit_transfer(&transfer);

        // Channel 0 published its drained registers.
        assert_eq!(dma.channel(0).source, 0x3001);
        assert_eq!(dma.channel(0).size, 0);
        assert_eq!(dma.hdma_cursor(0).1, 0);
        // Channel 1 kept its live HDMA progress, including the shared
        // indirect address and the published DAS register.
        assert_eq!(dma.hdma_cursor(1), expected);
        assert_eq!(dma.channel(1).size, 0x3001);
    }

    #[test]
    fn indirect_hdma_takeover_preserves_ordered_progress_in_shared_registers() {
        let mut dma = Dma::new();
        // Channel 0: indirect HDMA, three-line block, table at $7E:1000.
        dma.write(0x4300, 0x40);
        dma.write(0x4301, 0x22);
        dma.write(0x4302, 0x00);
        dma.write(0x4303, 0x10);
        dma.write(0x4304, 0x7E);
        dma.write(0x4307, 0x7E);
        dma.set_hdma_enable(0x01);
        let mut hbus = Bus {
            ram: vec![0; 0x10000],
            writes: Vec::new(),
        };
        hbus.ram[0x1000] = 0x03; // three-line block
        hbus.ram[0x1001] = 0x00;
        hbus.ram[0x1002] = 0x20; // indirect pointer $2000
        hbus.ram[0x1003] = 0x03; // reload counter within the block
        dma.hdma_setup(&mut hbus);
        assert_eq!(dma.hdma_cursor(0), (0x1003, 0x2000, 3, false));

        // Reconfigure channel 0 for a 4-byte general DMA. In ares the union
        // means writing DAS also overwrites the live indirect address.
        dma.write(0x4300, 0x40);
        dma.write(0x4301, 0x22);
        dma.write(0x4302, 0x40);
        dma.write(0x4303, 0x00);
        dma.write(0x4304, 0x7E);
        dma.write(0x4305, 0x04);
        dma.write(0x4306, 0x00);
        dma.start(0x01);
        let mut transfer = dma.begin_transfer().expect("transfer");
        {
            let mut bus = LiveBus {
                ram: vec![0; 0x10000],
                writes: Vec::new(),
                dma: &mut dma,
            };
            assert_eq!(transfer.step(&mut bus), 8, "whole-transfer charge");
            assert_eq!(transfer.step(&mut bus), 8, "channel setup");
            assert_eq!(transfer.step(&mut bus), 8, "first byte");
            // The live register file sees the byte progress before HDMA runs.
            assert_eq!(bus.dma.channel(0).source, 0x0041);
            assert_eq!(bus.dma.channel(0).size, 3);
            assert_eq!(bus.dma.hdma_cursor(0).1, 3);
        }
        // The line's HDMA transfer advances the shared indirect pointer from
        // the DMA's drained count (3 -> 4), then takes over the channel.
        assert!(dma.hdma_line(&mut hbus) > 0);
        assert_eq!(dma.channel(0).size, 4);
        assert_eq!(dma.hdma_cursor(0), (0x1003, 4, 2, false));
        transfer.pause_channels(0x01);
        assert!(!transfer.busy());
        dma.commit_transfer(&transfer);
        // The partially advanced source is kept, and the HDMA-owned indirect
        // pointer is not overwritten by the snapshot's remaining count (3).
        assert_eq!(dma.channel(0).source, 0x0041);
        assert_eq!(dma.channel(0).size, 4);
        assert_eq!(dma.hdma_cursor(0), (0x1003, 4, 2, false));
    }

    #[test]
    fn hdma_line_is_free_when_all_enabled_channels_completed() {
        let mut dma = Dma::new();
        dma.write(0x4300, 0x00);
        dma.write(0x4301, 0x00);
        dma.write(0x4304, 0x7E);
        dma.write(0x4302, 0x00);
        dma.write(0x4303, 0x10);
        dma.set_hdma_enable(0x01);
        let mut bus = CountBus {
            ram: vec![0; 0x10000],
            reads: 0,
        };
        bus.ram[0x1000] = 0x00; // zero-length block completes during setup
        dma.hdma_setup(&mut bus);
        assert_eq!(dma.hdma_line(&mut bus), 0);
    }

    #[test]
    fn hdma_reload_skips_second_indirect_pointer_byte_after_completion() {
        let mut dma = Dma::new();
        dma.write(0x4300, 0x40); // indirect, one byte per line
        dma.write(0x4301, 0x00);
        dma.write(0x4304, 0x7E);
        dma.write(0x4302, 0x00);
        dma.write(0x4303, 0x10);
        dma.set_hdma_enable(0x01);
        let mut bus = CountBus {
            ram: vec![0; 0x10000],
            reads: 0,
        };
        bus.ram[0x1000] = 0x01; // one-line block
        bus.ram[0x1001] = 0x00;
        bus.ram[0x1002] = 0x20; // indirect pointer $2000
        bus.ram[0x1003] = 0x00; // next block count 0 -> completed
        bus.ram[0x1004] = 0x34; // first byte of next pointer (second skipped)
        bus.ram[0x1005] = 0x56;
        dma.hdma_setup(&mut bus);
        let reads_after_setup = bus.reads;
        let cost = dma.hdma_line(&mut bus);
        // One transfer read, one unconditional reload-count read, and only one
        // indirect pointer byte because the channel completed and no later
        // channel is active (ares hdmaFinished).
        assert_eq!(bus.reads - reads_after_setup, 3);
        assert_eq!(cost, 32);
        assert_eq!(dma.hdma[0].indirect_address, 0x3400);
    }

    #[test]
    fn hdma_reload_reads_the_counter_within_a_block() {
        // ares `Channel::hdmaReload` performs the first `readA` at the current
        // table cursor on every line, even while the low seven bits of
        // `lineCounter` still count down the current block; only a zero low
        // field advances the cursor and loads the next block.
        let mut dma = Dma::new();
        dma.write(0x4300, 0x00); // direct, one byte per line
        dma.write(0x4301, 0x00);
        dma.write(0x4304, 0x7E);
        dma.write(0x4302, 0x00);
        dma.write(0x4303, 0x10);
        dma.set_hdma_enable(0x01);
        let mut bus = CountBus {
            ram: vec![0; 0x10000],
            reads: 0,
        };
        bus.ram[0x1000] = 0x83; // three-line block, repeat every line
        bus.ram[0x1001] = 0x11;
        bus.ram[0x1002] = 0x22;
        bus.ram[0x1003] = 0x33;
        bus.ram[0x1004] = 0x00;
        dma.hdma_setup(&mut bus);
        assert_eq!(dma.hdma[0].address, 0x1001);
        assert_eq!(dma.hdma[0].line_counter, 0x83);

        // Line 1: one transfer read, then the reload reads the counter at the
        // next data byte (low7 = 2) without advancing the cursor or reloading.
        let reads_after_setup = bus.reads;
        dma.hdma_line(&mut bus);
        assert_eq!(bus.reads - reads_after_setup, 2);
        assert_eq!(dma.hdma[0].address, 0x1002);
        assert_eq!(dma.hdma[0].line_counter, 0x82);

        // Line 2: same, low7 = 1 is still non-zero so the cursor stays put.
        let reads_after_line1 = bus.reads;
        dma.hdma_line(&mut bus);
        assert_eq!(bus.reads - reads_after_line1, 2);
        assert_eq!(dma.hdma[0].address, 0x1003);
        assert_eq!(dma.hdma[0].line_counter, 0x81);
    }

    #[test]
    fn hdma_poweron_channel_direction_bit_reads_b_and_writes_a() {
        // ares `Channel::transfer`: direction (DMAP bit 7) selects B->A.
        // The power-on channel state is DMAP=$FF (direction=1, mode=7,
        // indirect) with BBAD=$FF and A1T=$FFFF. Pipe Dream (Japan) enables
        // channel 6 via $420C=0x40 without configuring it; because the
        // transfer is B->A, the wrapped B-bus target $2100 (INIDISP) must
        // never be written. Treating it as A->B clobbered INIDISP with 0
        // every scanline from frame 4 and rendered the game dark.
        let mut dma = Dma::new();
        dma.set_hdma_enable(0x40);
        let mut bus = DirectionBus {
            ram: vec![0; 0x10000],
            reads_b: Vec::new(),
            writes_a: Vec::new(),
            writes_b: Vec::new(),
        };
        bus.ram[0xFFFF] = 0xFF; // LoROM fill byte: line counter $FF, active
        dma.hdma_setup(&mut bus);
        dma.hdma_line(&mut bus);
        // No B-bus write, so $2100 (INIDISP) is untouched.
        assert!(bus.writes_b.is_empty());
        // Mode 7 wraps the target: $FF, $FF, $00, $00; all are B-bus reads.
        assert_eq!(bus.reads_b, vec![0xFF, 0xFF, 0x00, 0x00]);
        // Values read from the B bus go to the A-bus indirect address.
        assert_eq!(
            bus.writes_a,
            vec![
                (0xFF_0000, 0x5A),
                (0xFF_0001, 0x5A),
                (0xFF_0002, 0x5A),
                (0xFF_0003, 0x5A),
            ]
        );
    }

    #[test]
    fn hdma_transfers_table_bytes() {
        let mut dma = Dma::new();
        dma.write(0x4300, 0x00); // direct, one byte
        dma.write(0x4301, 0x00); // B-bus target
        dma.write(0x4304, 0x7E); // table bank
        dma.write(0x4302, 0x00); // A1T low
        dma.write(0x4303, 0x10); // A1T high: table at $7E:1000
        dma.set_hdma_enable(0x01);

        let mut bus = Bus {
            ram: vec![0; 0x10000],
            writes: Vec::new(),
        };
        bus.ram[0x1000] = 0x82; // transfer on lines 1 and 2
        bus.ram[0x1001] = 0x11;
        bus.ram[0x1002] = 0x22;
        bus.ram[0x1003] = 0x00; // end

        dma.hdma_setup(&mut bus);
        dma.hdma_line(&mut bus);
        dma.hdma_line(&mut bus);
        dma.hdma_line(&mut bus);
        assert_eq!(bus.writes, vec![(0x00, 0x11), (0x00, 0x22)]);
    }

    #[test]
    fn dma_mode4_b_address_stays_within_the_four_byte_group() {
        // Mode 4 increments the B address 0,1,2,3 and starts over for the next
        // group. Adding the whole transfer index instead drifts the address
        // through the neighbouring PPU registers: a long mode-4 DMA to $2116
        // reached $2133 (SETINI) and switched hires/interlace on.
        let mut dma = Dma::new();
        dma.write(0x4300, 0x04); // mode 4: A increment, B +0..+3
        dma.write(0x4301, 0x16); // B-bus base
        dma.write(0x4302, 0x00); // A1T low
        dma.write(0x4303, 0x00); // A1T high
        dma.write(0x4304, 0x7E); // source bank
        dma.write(0x4305, 0x08); // 8 bytes
        dma.write(0x4306, 0x00);
        dma.start(0x01);

        let mut bus = Bus {
            ram: (0..0x10000u32).map(|value| value as u8).collect(),
            writes: Vec::new(),
        };
        let mut transfer = dma.begin_transfer().expect("armed transfer");
        let mut guard = 0;
        while transfer.busy() && guard < 1000 {
            transfer.step(&mut bus);
            guard += 1;
        }
        let targets: Vec<u8> = bus.writes.iter().map(|(target, _)| *target).collect();
        let values: Vec<u8> = bus.writes.iter().map(|(_, value)| *value).collect();
        assert_eq!(
            targets,
            vec![0x16, 0x17, 0x18, 0x19, 0x16, 0x17, 0x18, 0x19]
        );
        assert_eq!(values, vec![0, 1, 2, 3, 4, 5, 6, 7]);
    }
}
