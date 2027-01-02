//! Resumable S-CPU execution for the ares-style cooperative scheduler.
//!
//! ares runs the 65C816 as a cooperative thread: an S-SMP `$F4-$F7` port read
//! can switch to the S-CPU and resume it *mid-instruction*. `Cpu::step` here is
//! a recursive interpreter, so the same behavior needs a separate stack. This
//! module wraps one `Cpu::step` call in a stackful coroutine; every bus access
//! is yielded to the driver, which performs it against the real machine and
//! resumes the interpreter with the result. The interpreter's call stack is
//! preserved, so the scheduler can interleave S-CPU accesses at any point.

use std::cell::RefCell;
use std::rc::Rc;

use corosensei::{Coroutine, Yielder};

use crate::cpu::{Cpu, CpuBus};

/// One bus operation requested by the suspended S-CPU.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum BusRequest {
    /// Read one byte.
    Read {
        /// 24-bit address.
        address: u32,
        /// Open-bus value.
        mdr: u8,
    },
    /// Write one byte.
    Write {
        /// 24-bit address.
        address: u32,
        /// Data byte.
        value: u8,
    },
    /// Master clocks required by an access.
    AccessCycles {
        /// 24-bit address.
        address: u32,
    },
    /// Master clocks one idle cycle costs.
    IdleCycles,
    /// Advance one idle CPU cycle.
    Idle,
    /// ares `dmaEdge()` at the start of an internal cycle.
    IdleEdge,
    /// Advance the peripherals while the CPU is mid-instruction.
    Advance {
        /// Master clocks to advance.
        clocks: u32,
    },
    /// ares `lastCycle()`: take a pending NMI transition if unlocked.
    TakeNmiTransition,
    /// ares `lastCycle()`: test the IRQ transition (`irqTest()`).
    TakeIrqTransition,
    /// Held IRQ pin level from coprocessors (ares `r.irq`).
    IrqLevel,
}

/// The driver's answer to a [`BusRequest`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum BusResponse {
    /// Byte returned by a read.
    Byte(u8),
    /// Clock count returned by an access/idle/advance.
    Clocks(u32),
    /// No value (writes and idle cycles).
    None,
}

/// Input passed into the S-CPU coroutine.
#[derive(Debug)]
pub enum CpuInput {
    /// Start one instruction with this CPU state.
    Start(Cpu),
    /// Result of the previous bus request.
    Response(BusResponse),
}

/// What the S-CPU coroutine yields.
#[derive(Debug)]
pub enum CpuOutput {
    /// The interpreter needs a bus operation.
    Request(BusRequest),
    /// The instruction completed; the CPU state and retired clocks are returned.
    Done(Cpu, u32),
}

/// The S-CPU coroutine type.
pub type CpuCoroutine = Coroutine<CpuInput, CpuOutput, ()>;

/// A `Snes` field wrapper. The coroutine is transient execution machinery, so it
/// is ignored by cloning/equality: a clone starts without one (it is
/// recreated lazily) and two systems compare equal regardless of it.
///
/// The shared snapshot holds the S-CPU register state at the most recent bus
/// access, so the driver can present a current `Snes::cpu` even while an
/// instruction is suspended mid-step at a DMA frame-boundary park.
#[derive(Default)]
pub struct CpuCoroutineSlot(pub Option<CpuCoroutine>, pub Rc<RefCell<Option<Cpu>>>);

impl CpuCoroutineSlot {
    /// Take the parked coroutine, creating one bound to this slot's snapshot.
    pub fn take_or_new(&mut self) -> CpuCoroutine {
        if let Some(coroutine) = self.0.take() {
            return coroutine;
        }
        new_coroutine_with_snapshot(self.1.clone())
    }

    /// The CPU state recorded at the most recent bus access.
    pub fn snapshot_cpu(&self) -> Option<Cpu> {
        self.1.borrow().clone()
    }
}

impl Clone for CpuCoroutineSlot {
    fn clone(&self) -> Self {
        Self(None, Rc::new(RefCell::new(None)))
    }
}

impl PartialEq for CpuCoroutineSlot {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for CpuCoroutineSlot {}

impl std::fmt::Debug for CpuCoroutineSlot {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("CpuCoroutine")
    }
}

/// Build the coroutine. It stays parked at `Done` between instructions and
/// owns no CPU state while suspended, so a save-state restore can replace the
/// CPU and continue.
pub fn new_coroutine() -> CpuCoroutine {
    new_coroutine_with_snapshot(Rc::new(RefCell::new(None)))
}

fn new_coroutine_with_snapshot(snapshot: Rc<RefCell<Option<Cpu>>>) -> CpuCoroutine {
    Coroutine::new(move |yielder, mut input| loop {
        let CpuInput::Start(mut cpu) = input else {
            unreachable!("S-CPU coroutine resumed without a CPU")
        };
        let cycles = cpu.step(&mut CoroBus {
            yielder,
            snapshot: &snapshot,
        });
        input = yielder.suspend(CpuOutput::Done(cpu, cycles));
    })
}

/// The interpreter-facing bus: every call suspends and returns the driver's
/// response as if it were a normal bus access.
struct CoroBus<'a> {
    yielder: &'a Yielder<CpuInput, CpuOutput>,
    snapshot: &'a RefCell<Option<Cpu>>,
}

impl CoroBus<'_> {
    fn request(&mut self, request: BusRequest) -> BusResponse {
        match self.yielder.suspend(CpuOutput::Request(request)) {
            CpuInput::Response(response) => response,
            CpuInput::Start(_) => unreachable!("bus request resumed with a CPU"),
        }
    }
}

impl CpuBus for CoroBus<'_> {
    fn read(&mut self, address: u32, mdr: u8) -> u8 {
        match self.request(BusRequest::Read { address, mdr }) {
            BusResponse::Byte(value) => value,
            _ => unreachable!("read resumed without a byte"),
        }
    }

    fn write(&mut self, address: u32, value: u8) {
        self.request(BusRequest::Write { address, value });
    }

    fn access_cycles(&mut self, address: u32) -> u32 {
        match self.request(BusRequest::AccessCycles { address }) {
            BusResponse::Clocks(clocks) => clocks,
            _ => unreachable!("access_cycles resumed without clocks"),
        }
    }

    fn idle_cycles(&self) -> u32 {
        6
    }

    fn idle(&mut self) {
        self.request(BusRequest::Idle);
    }

    fn idle_edge(&mut self) -> u32 {
        match self.request(BusRequest::IdleEdge) {
            BusResponse::Clocks(clocks) => clocks,
            _ => 0,
        }
    }

    fn advance(&mut self, clocks: u32) -> u32 {
        match self.request(BusRequest::Advance { clocks }) {
            BusResponse::Clocks(extra) => extra,
            _ => unreachable!("advance resumed without clocks"),
        }
    }

    fn note_cpu(&mut self, cpu: &Cpu) {
        *self.snapshot.borrow_mut() = Some(cpu.clone());
    }

    fn take_nmi_transition(&mut self) -> bool {
        matches!(
            self.request(BusRequest::TakeNmiTransition),
            BusResponse::Byte(value) if value != 0
        )
    }

    fn take_irq_transition(&mut self) -> bool {
        matches!(
            self.request(BusRequest::TakeIrqTransition),
            BusResponse::Byte(value) if value != 0
        )
    }

    fn irq_level(&mut self) -> bool {
        matches!(
            self.request(BusRequest::IrqLevel),
            BusResponse::Byte(value) if value != 0
        )
    }
}

/// Slot for the S-SMP actor coroutine (transient execution machinery).
#[derive(Default)]
pub struct ApuActorSlot(pub Option<crate::apu::ApuCoroutine>);
impl Clone for ApuActorSlot {
    fn clone(&self) -> Self {
        Self(None)
    }
}
impl PartialEq for ApuActorSlot {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}
impl Eq for ApuActorSlot {}
impl std::fmt::Debug for ApuActorSlot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ApuActor")
    }
}

/// Persistent S-CPU coroutine input for the nested scheduler.
///
/// A nested `Snes::step` may end with the coroutine suspended at a bus
/// `Request` (not only at `Done`); the pending response and the at-done flag must
/// survive into the next `step`, otherwise the next resume sends `Start` to a
/// request and panics.
#[derive(Default)]
pub struct CpuNestedSlot {
    /// Response to a suspended bus request, or `Start` for a fresh instruction.
    pub pending: Option<CpuInput>,
    /// The coroutine is parked at `Done` and expects `Start` next.
    pub at_done: bool,
}

impl Clone for CpuNestedSlot {
    fn clone(&self) -> Self {
        Self::default()
    }
}
impl PartialEq for CpuNestedSlot {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}
impl Eq for CpuNestedSlot {}
impl std::fmt::Debug for CpuNestedSlot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("CpuNested")
    }
}
