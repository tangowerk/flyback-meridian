//! The USB host controller (xHCI): commands, transfers and their answers.
//!
//! Numbers and names follow the xHCI specification 1.0. All it shares with the controller lies in uncached memory, and
//! no interrupt is used: `poll` looks for answers.

use crate::{mmu, println, time};
use alloc::{collections::VecDeque, vec::Vec};
use core::arch::asm;
use core::ptr::{read_volatile, write_bytes, write_volatile};
use luneo_beam_storage::{Buffer, End, PAGE};
use luneo_beam_usb::{MAX_TRANSFER, Message, Path};

// Operational registers
const USB_COMMAND: usize = 0x00;
const USB_STATUS: usize = 0x04;
const PAGE_SIZE: usize = 0x08;
const COMMAND_RING: usize = 0x18;
const CONTEXTS: usize = 0x30;
const CONFIGURE: usize = 0x38;
const PORTS: usize = 0x400;
// The first interrupter, in the runtime registers
const EVENT_SEGMENTS: usize = 0x28;
const EVENT_TABLE: usize = 0x30;
const EVENT_NEXT: usize = 0x38;

const RUN: u32 = 1;
const RESET: u32 = 1 << 1;
/// Halted, or an error of the controller or of its access to memory.
const FAILED: u32 = 1 | 1 << 2 | 1 << 12;
const NOT_READY: u32 = 1 << 11;

const PORT_CONNECTED: u32 = 1;
const PORT_RESET: u32 = 1 << 4;
const PORT_POWER: u32 = 1 << 9;
const PORT_ENABLED: u32 = 1 << 1;
/// What changed since somebody wrote ones there.
const PORT_CHANGES: u32 = 0x7F << 17;
const PORT_CONNECT_CHANGE: u32 = 1 << 17;
/// Of a SuperSpeed link that has lost its way: a reset with other signals than usual.
const PORT_WARM_RESET: u32 = 1 << 31;
/// To write the state of the link, at bit 5, and two of them.
const LINK_WRITE: u32 = 1 << 16;
const LINK_DISABLED: u32 = 4;
const LINK_INACTIVE: u32 = 6;
const LINK_COMPLIANCE: u32 = 10;

// Kinds of entries in the rings, at their place
const NORMAL: u32 = 1 << 10;
const SETUP: u32 = 2 << 10;
const DATA: u32 = 3 << 10;
const STATUS: u32 = 4 << 10;
const LINK: u32 = 6 << 10;
const ENABLE_SLOT: u32 = 9 << 10;
const DISABLE_SLOT: u32 = 10 << 10;
const ADDRESS: u32 = 11 << 10;
const CONFIGURE_ENDPOINTS: u32 = 12 << 10;
const EVALUATE: u32 = 13 << 10;
const RESET_ENDPOINT: u32 = 14 << 10;
const STOP_ENDPOINT: u32 = 15 << 10;
const SET_DEQUEUE: u32 = 16 << 10;
const TRANSFER_EVENT: u32 = 32;
const COMMAND_EVENT: u32 = 33;

const CYCLE: u32 = 1;
const SWITCH_CYCLE: u32 = 1 << 1;
const REPORT_SHORT: u32 = 1 << 2;
const CHAIN: u32 = 1 << 4;
const REPORT: u32 = 1 << 5;
const IMMEDIATE: u32 = 1 << 6;
const IN: u32 = 1 << 16;

const SUCCESS: u8 = 1;
const STALL: u8 = 6;
const SHORT_PACKET: u8 = 13;
/// Of a transfer that a command has ended.
/// One that doesn't say how far the transfer was.
const STOPPED_ANYWHERE: u8 = 27;
const STOPPED: core::ops::RangeInclusive<u8> = 26..=28;
/// The endpoint is in no state for the command.
const WRONG_STATE: u8 = 19;

/// Devices at once, hubs included.
pub const SLOTS: usize = 16;
/// Endpoints of one device, besides the one for control.
pub const PIPES: usize = 6;
/// Ports of the controller. The VL805 has one for USB 2, where the Pi's own hub is, and four for USB 3.
pub const ROOTS: usize = 8;
const ENTRY: usize = 16;
const RING_LEN: usize = 32;
/// The VL805 reads up to four entries past the end of a ring: they must be there, and be zeros.
const RING_SIZE: usize = (RING_LEN + 4) * ENTRY;
const EVENTS: usize = 256;
const CONTEXT: usize = 32;
/// Input control, slot, endpoints.
const INPUT_CONTEXT: usize = 33 * CONTEXT;

const COMMAND_US: u64 = 1_000_000;
const CONTROL_US: u64 = 1_000_000;
/// For what a device may leave unanswered. A slow one needs about 100 ms for a long descriptor.
const TRY_US: u64 = 300_000;

/// Bytes of a command or a status of storage, and how long it is worth waiting for one.
const SHORT: usize = 31;
const SHORT_US: u64 = 40;

/// Speeds as the controller numbers them.
pub const FULL: u32 = 1;
pub const HIGH: u32 = 3;
pub const SUPER: u32 = 4;

#[derive(Debug)]
#[allow(dead_code)] // read by Debug
pub enum Error {
    Bridge(crate::pcie::Error),
    /// What didn't answer in time.
    Timeout(&'static str),
    Unsupported(&'static str, u32),
    /// The controller's completion code: 4 no answer from the device, 6 it refused.
    Command(u8),
    Transfer(u8),
    Halted(u32),
}

/// Rings and buffers in the shared memory; given out once, all taken back with the next start.
struct Memory(usize);

impl Memory {
    /// Zeros that cross no boundary that the controller minds: it is aligned to its size, rounded up to a power of two.
    fn take(&mut self, len: usize) -> usize {
        let address = self.0.next_multiple_of(len.next_power_of_two().max(64));
        self.0 = address + len;
        assert!(self.0 <= mmu::SHARED + mmu::SHARED_LEN);
        // SAFETY: inside the shared block, which only this module uses.
        unsafe { write_bytes(address as *mut u8, 0, len) };
        address
    }
}

fn get(address: usize) -> u32 {
    // SAFETY: registers of the controller or shared memory; the callers' addresses come from `Memory` or the controller.
    unsafe { read_volatile(address as *const u32) }
}

fn put(address: usize, value: u32) {
    // SAFETY: as above.
    unsafe { write_volatile(address as *mut u32, value) }
}

fn put64(address: usize, value: usize) {
    put(address, value as u32);
    put(address + 4, (value >> 32) as u32);
}

/// What was written before is in memory before what follows.
fn barrier() {
    // SAFETY: only waits.
    unsafe { asm!("dsb sy", options(nostack)) };
}

/// A ring we fill, in one segment that leads back to its start.
#[derive(Clone, Copy)]
pub struct Ring {
    base: usize,
    index: usize,
    cycle: u32,
}

impl Ring {
    fn new(memory: usize) -> Self {
        // SAFETY: a ring's memory, see `Memory`.
        unsafe { write_bytes(memory as *mut u8, 0, RING_SIZE) };
        Self { base: memory, index: 0, cycle: CYCLE }
    }

    fn push(&mut self, parameter: u64, status: u32, control: u32) {
        let (at, last) = self.lay(parameter, status, control);
        barrier();
        put(at + 12, last);
        barrier();
    }

    /// Writes an entry but for its last word, which gives it to the controller. Returns where that belongs, and the word.
    fn lay(&mut self, parameter: u64, status: u32, control: u32) -> (usize, u32) {
        let entry = (self.base + self.index * ENTRY, control | self.cycle);
        put64(entry.0, parameter as usize);
        put(entry.0 + 8, status);
        self.index += 1;
        if self.index == RING_LEN - 1 {
            // The way back is a part of the transfer that goes on behind it.
            let link = self.base + self.index * ENTRY;
            put64(link, self.base);
            put(link + 8, 0);
            barrier();
            put(link + 12, LINK | SWITCH_CYCLE | control & CHAIN | self.cycle);
            self.index = 0;
            self.cycle ^= CYCLE;
        }
        entry
    }

    /// A transfer of any length in several entries, which the controller gets all at once. Returns where they are and how much is before each.
    fn push_bulk(&mut self, address: usize, len: usize, max_packet: usize, input: bool) -> Vec<(usize, usize)> {
        // No entry crosses a boundary of 64 KB. Only the last one may end in the middle of a packet: the buffer begins with a page.
        const PIECE: usize = 1 << 16;
        let (mut entries, mut before, mut first) = (Vec::new(), 0, None);
        while before < len || entries.is_empty() {
            let n = (PIECE - (address + before) % PIECE).min(len - before);
            let left = len - before - n;
            let control = NORMAL | if left > 0 { CHAIN } else { REPORT } | if input { REPORT_SHORT } else { 0 };
            let (at, last) = self.lay((address + before) as u64, n as u32 | (left.div_ceil(max_packet).min(31) as u32) << 17, control);
            match first {
                None => first = Some((at, last)),
                Some(_) => put(at + 12, last),
            }
            entries.push((at, before));
            before += n;
        }
        barrier();
        if let Some((at, last)) = first {
            put(at + 12, last);
        }
        barrier();
        entries
    }
}

/// How a transfer ended.
#[derive(Clone, Copy)]
pub struct Done {
    code: u8,
    /// Bytes that didn't come.
    missing: usize,
}

impl Done {
    /// How many bytes of `wanted` came.
    pub fn len(self, wanted: usize) -> Result<usize, Error> {
        match self.code {
            SUCCESS | SHORT_PACKET => Ok(wanted.saturating_sub(self.missing)),
            code => Err(Error::Transfer(code)),
        }
    }
}

/// A device the controller knows. Its memory is used again for the next one in the same place.
#[derive(Clone, Copy)]
pub struct Slot {
    pub id: u8,
    pub speed: u32,
    /// The word of the slot context that says where it is, without the number of endpoints.
    route: u32,
    context: usize,
    control: Ring,
    /// For the data of control transfers.
    buffer: usize,
}

pub const BUFFER: usize = 1024;

/// Memory for one device, kept while the controller runs.
#[derive(Clone, Copy)]
pub struct Place {
    context: usize,
    control: usize,
    buffer: usize,
    /// Ring and buffer of each interrupt endpoint.
    pipes: [(usize, usize); PIPES],
}

/// An open interrupt endpoint.
#[derive(Clone, Copy)]
struct Pipe {
    slot: u8,
    index: usize,
    ring: Ring,
    buffer: usize,
    /// Bytes under way or asked for; 0: nothing is.
    len: usize,
    broken: bool,
}

/// An open bulk endpoint, and what is under way there.
struct Bulk {
    slot: u8,
    index: usize,
    max_packet: u16,
    burst: u8,
    ring: Ring,
    moving: VecDeque<Moving>,
    /// How far the oldest was when it was stopped.
    stopped: usize,
}

/// A buffer that the controller may read or write at any moment.
struct Moving {
    data: Buffer,
    len: usize,
    entries: Vec<(usize, usize)>,
}

/// To be moved by a bulk endpoint, from the beginning of the buffer or to there.
pub struct Transfer {
    pub slot: u8,
    pub index: usize,
    pub data: Buffer,
    pub len: usize,
}

/// An endpoint to open.
#[derive(Clone, Copy)]
pub struct Endpoint {
    /// As the controller numbers them: twice the number, and one more if it sends to us.
    pub index: usize,
    pub max_packet: u16,
    /// 2^n times 125 us between two questions.
    pub interval: u32,
    /// Of a bulk endpoint: so many packets more in a row.
    pub bulk: Option<u8>,
}

/// Who hears from the interrupt endpoints. That goes on while something else is waited for, such as a new device.
pub trait Listener {
    /// A report, at most LONGEST bytes of it; the next one is asked for by itself. After an error nothing more comes from there.
    fn report(&mut self, slot: u8, index: usize, data: Result<&[u8], Error>);
    /// The next message for a device that takes some; asked in every turn while none is under way.
    fn message(&mut self, slot: u8) -> Option<Message>;
    /// What a bulk endpoint is to move next, of any device; asked in every turn until there is nothing.
    fn transfer(&mut self) -> Option<Transfer>;
    /// The oldest transfer of this endpoint has ended.
    fn moved(&mut self, slot: u8, index: usize, data: Buffer, len: usize, end: End);
    /// Whether something waits for whoever called `pause`.
    fn is_waiting(&self) -> bool;
}

/// Nothing of interest comes later in a report.
const LONGEST: usize = 128;

pub struct Xhci<L> {
    pub listener: L,
    operational: usize,
    runtime: usize,
    doorbells: usize,
    ports: usize,
    memory: Memory,
    contexts: usize,
    input: usize,
    commands: Ring,
    events: usize,
    next_event: usize,
    event_cycle: u32,
    command: Option<(u8, u8)>,
    /// Of the control endpoints.
    done: [Option<Done>; SLOTS + 1],
    pipes: [Option<Pipe>; SLOTS * PIPES],
    bulks: Vec<Bulk>,
    /// When a short transfer has begun in this turn.
    short: Option<u64>,
}

impl<L: Listener> Xhci<L> {
    /// Takes over the controller at `base`, fresh from its reset.
    pub async fn start(base: usize, listener: L) -> Result<Self, Error> {
        let first = get(base);
        let (limits, limits2, abilities) = (get(base + 4), get(base + 8), get(base + 0x10));
        if first >> 16 != 0x100 {
            return Err(Error::Unsupported("version", first >> 16));
        }
        if abilities & 1 << 2 != 0 {
            return Err(Error::Unsupported("context size", abilities));
        }
        let operational = base + (first & 0xFF) as usize;
        let answer = time::until(1_000_000, || (get(operational + USB_STATUS) & NOT_READY == 0).then_some(())).await;
        answer.ok_or(Error::Timeout("controller"))?;
        put(operational + USB_COMMAND, RESET);
        let done = || get(operational + USB_COMMAND) & RESET == 0 && get(operational + USB_STATUS) & NOT_READY == 0;
        time::until(1_000_000, || done().then_some(())).await.ok_or(Error::Timeout("controller reset"))?;
        if get(operational + PAGE_SIZE) & 1 == 0 {
            return Err(Error::Unsupported("page size", get(operational + PAGE_SIZE)));
        }

        let mut memory = Memory(mmu::SHARED);
        let contexts = memory.take(256 * 8);
        let input = memory.take(INPUT_CONTEXT);
        let commands = Ring::new(memory.take(RING_SIZE));
        let events = memory.take(EVENTS * ENTRY);
        let table = memory.take(ENTRY);
        // Pages the controller wants for itself.
        let pages = (limits2 >> 27 & 0x1F | (limits2 >> 21 & 0x1F) << 5) as usize;
        if pages > 128 {
            return Err(Error::Unsupported("scratchpad", pages as u32));
        }
        if pages > 0 {
            let list = memory.take(pages * 8);
            for i in 0..pages {
                put64(list + i * 8, memory.take(4096));
            }
            put64(contexts, list);
        }

        let xhci = Self {
            listener,
            operational,
            runtime: base + (get(base + 0x18) & !0x1F) as usize,
            doorbells: base + (get(base + 0x14) & !3) as usize,
            ports: (limits >> 24) as usize,
            memory,
            contexts,
            input,
            commands,
            events,
            next_event: 0,
            event_cycle: CYCLE,
            command: None,
            done: [None; SLOTS + 1],
            pipes: [None; SLOTS * PIPES],
            bulks: Vec::new(),
            short: None,
        };
        put(operational + CONFIGURE, (SLOTS as u32).min(limits & 0xFF));
        put64(operational + CONTEXTS, contexts);
        put64(operational + COMMAND_RING, commands.base | CYCLE as usize);
        put64(table, events);
        put(table + 8, EVENTS as u32);
        barrier();
        put(xhci.runtime + EVENT_SEGMENTS, 1);
        put64(xhci.runtime + EVENT_NEXT, events);
        put64(xhci.runtime + EVENT_TABLE, table);
        put(operational + USB_COMMAND, RUN);
        time::until(100_000, || (get(operational + USB_STATUS) & 1 == 0).then_some(())).await.ok_or(Error::Timeout("run"))?;
        Ok(xhci)
    }

    pub fn place(&mut self) -> Place {
        let pipes = core::array::from_fn(|_| (self.memory.take(RING_SIZE), self.memory.take(MAX_TRANSFER)));
        Place {
            context: self.memory.take(32 * CONTEXT),
            control: self.memory.take(RING_SIZE),
            buffer: self.memory.take(BUFFER),
            pipes,
        }
    }

    /// Whether the controller still runs. Reads a register, so not in every turn.
    pub fn check(&self) -> Result<(), Error> {
        let status = get(self.operational + USB_STATUS);
        if status & FAILED != 0 { Err(Error::Halted(status)) } else { Ok(()) }
    }

    /// Like `pause`, but only until the listener has something to do.
    pub async fn rest(&mut self, us: u64) {
        let _ = time::until(us, || {
            self.poll();
            self.listener.is_waiting().then_some(())
        })
        .await;
    }

    /// Lets time pass and goes on listening.
    pub async fn pause(&mut self, us: u64) {
        let _ = time::until::<()>(us, || {
            self.poll();
            None
        })
        .await;
    }

    /// Takes in the controller's answers and tells the listener. Costs one look into uncached memory if there are none.
    pub fn poll(&mut self) {
        self.take_answers();
        // What was just sent and is that short has its answer in some microseconds: what comes after it needn't wait for the next turn.
        while let Some(begun) = self.short.take() {
            while self.next_control() & CYCLE != self.event_cycle {
                if time::micros() > begun + SHORT_US {
                    return;
                }
            }
            self.take_answers();
        }
    }

    fn next_control(&self) -> u32 {
        get(self.events + self.next_event * ENTRY + 12)
    }

    fn take_answers(&mut self) {
        let before = self.next_event;
        loop {
            let at = self.events + self.next_event * ENTRY;
            let control = get(at + 12);
            if control & CYCLE != self.event_cycle {
                break;
            }
            barrier(); // the rest of the entry is at least as new
            let status = get(at + 8);
            let (code, slot) = ((status >> 24) as u8, (control >> 24) as u8);
            match control >> 10 & 0x3F {
                COMMAND_EVENT => self.command = Some((code, slot)),
                TRANSFER_EVENT if slot as usize <= SLOTS => {
                    let done = Done { code, missing: (status & 0xFF_FFFF) as usize };
                    match (control >> 16 & 0x1F) as usize {
                        1 => self.done[slot as usize] = Some(done),
                        index if self.bulks.iter().any(|b| (b.slot, b.index) == (slot, index)) => self.moved(slot, index, get(at) as usize, done),
                        index => self.transferred(slot, index, done),
                    }
                }
                _ => {} // ports: they are asked
            }
            self.next_event = (self.next_event + 1) % EVENTS;
            if self.next_event == 0 {
                self.event_cycle ^= CYCLE;
            }
        }
        if self.next_event != before {
            put64(self.runtime + EVENT_NEXT, (self.events + self.next_event * ENTRY) | 1 << 3);
        }
        self.send();
        while let Some(Transfer { slot, index, data, len }) = self.listener.transfer() {
            if len <= SHORT {
                self.short = Some(time::micros());
            }
            self.start_moving(slot, index, data, len);
        }
    }

    fn start_moving(&mut self, slot: u8, index: usize, data: Buffer, len: usize) {
        let Some(bulk) = self.bulks.iter_mut().find(|b| (b.slot, b.index) == (slot, index)) else {
            return self.listener.moved(slot, index, data, len, End::Failed);
        };
        // Half of the ring is far more than anybody has under way.
        if len > data.len() * PAGE || bulk.moving.iter().map(|m| m.entries.len()).sum::<usize>() > RING_LEN / 2 {
            return self.listener.moved(slot, index, data, len, End::Failed);
        }
        let address = data.as_ptr() as usize;
        mmu::clean_invalidate(address, len);
        let entries = bulk.ring.push_bulk(address, len, bulk.max_packet as usize, index % 2 == 1);
        bulk.moving.push_back(Moving { data, len, entries });
        self.ring_doorbell(slot, index as u32);
    }

    /// `entry`: the one that it is about. After a short packet there may be a second event for the same transfer, which nobody knows any more.
    fn moved(&mut self, slot: u8, index: usize, entry: usize, done: Done) {
        let Some(bulk) = self.bulks.iter_mut().find(|b| (b.slot, b.index) == (slot, index)) else { return };
        // Only the oldest can end. Some errors name no entry.
        let is_good = matches!(done.code, SUCCESS | SHORT_PACKET);
        let Some(Moving { len, entries, .. }) = bulk.moving.front() else { return };
        let place = entries.iter().position(|e| e.0 == entry);
        if place.is_none() && (is_good || entry != 0) {
            return;
        }
        let moved = place.map_or(0, |i| {
            let end = entries.get(i + 1).map_or(*len, |next| next.1);
            end.saturating_sub(done.missing).max(entries[i].1)
        });
        if STOPPED.contains(&done.code) {
            // It comes back with `renew`.
            bulk.stopped = if done.code == STOPPED_ANYWHERE { 0 } else { moved };
            return;
        }
        let Some(Moving { data, len, .. }) = bulk.moving.pop_front() else { return };
        // Lines that the processor fetched on its own meanwhile are old.
        mmu::clean_invalidate(data.as_ptr() as usize, len);
        let end = match done.code {
            _ if is_good => End::Moved(moved),
            STALL => End::Stall(moved),
            code => {
                println!("usb: slot {slot}: endpoint {} {} failed: {code}", index / 2, if index % 2 == 1 { "in" } else { "out" });
                End::Failed
            }
        };
        self.listener.moved(slot, index, data, len, end);
    }

    /// Something came from an interrupt endpoint, or was sent there.
    fn transferred(&mut self, slot: u8, index: usize, done: Done) {
        let Some(pipe) = self.pipes.iter_mut().flatten().find(|p| (p.slot, p.index) == (slot, index)) else { return };
        let len = core::mem::take(&mut pipe.len);
        match done.len(len) {
            Ok(came) if index % 2 == 1 => {
                let mut data = [0; LONGEST];
                let data = &mut data[..came.min(LONGEST)];
                copy(pipe.buffer, data);
                self.listener.report(slot, index, Ok(data));
                self.listen(slot, index, len);
            }
            Ok(_) => {}
            Err(e) => {
                pipe.broken = true;
                self.listener.report(slot, index, Err(e));
            }
        }
    }

    /// Asks for the next report, of up to `len` bytes; then for one after the other.
    pub fn listen(&mut self, slot: u8, index: usize, len: usize) {
        let Some(pipe) = self.pipes.iter_mut().flatten().find(|p| (p.slot, p.index) == (slot, index)) else { return };
        if pipe.len > 0 || pipe.broken {
            return;
        }
        pipe.len = len.clamp(1, MAX_TRANSFER);
        pipe.ring.push(pipe.buffer as u64, pipe.len as u32, NORMAL | REPORT | REPORT_SHORT);
        self.ring_doorbell(slot, index as u32);
    }

    /// Gives the devices that take messages their next one.
    fn send(&mut self) {
        for i in 0..self.pipes.len() {
            let Some(pipe) = self.pipes[i].as_mut().filter(|p| p.index % 2 == 0 && p.len == 0 && !p.broken) else { continue };
            let Some(message) = self.listener.message(pipe.slot) else { continue };
            for (at, &b) in message.bytes().iter().enumerate() {
                // SAFETY: this pipe's buffer, longer than any message; nothing is under way.
                unsafe { write_volatile((pipe.buffer + at) as *mut u8, b) };
            }
            pipe.len = message.bytes().len();
            pipe.ring.push(pipe.buffer as u64, pipe.len as u32, NORMAL | REPORT);
            let (slot, index) = (pipe.slot, pipe.index as u32);
            self.ring_doorbell(slot, index);
        }
    }

    fn ring_doorbell(&self, slot: u8, target: u32) {
        barrier();
        put(self.doorbells + slot as usize * 4, target);
    }

    /// Runs one command, returns the slot it was about.
    async fn command(&mut self, parameter: usize, control: u32) -> Result<u8, Error> {
        self.command = None;
        self.commands.push(parameter as u64, 0, control);
        self.ring_doorbell(0, 0);
        let answer = time::until(COMMAND_US, || {
            self.poll();
            self.command.take()
        });
        match answer.await.ok_or(Error::Timeout("command"))? {
            (SUCCESS, slot) => Ok(slot),
            (code, _) => Err(Error::Command(code)),
        }
    }

    /// Ports of the controller itself, by their numbers.
    pub fn ports(&self) -> core::ops::RangeInclusive<u8> {
        1..=self.ports.min(ROOTS) as u8
    }

    /// The first USB 2 port with something in it.
    pub fn connected(&self) -> Option<u8> {
        self.ports().find(|&port| {
            let status = get(self.port(port));
            status & PORT_CONNECTED != 0 && status >> 10 & 0xF <= HIGH
        })
    }

    fn port(&self, port: u8) -> usize {
        self.operational + PORTS + (port as usize - 1) * 16
    }

    /// Whether something is at a port of the controller, and whether it was pulled out in between.
    pub fn look(&mut self, port: u8) -> (bool, bool) {
        let register = self.port(port);
        let status = get(register);
        put(register, status & (PORT_POWER | PORT_CHANGES));
        // A link of USB 3 that has lost its way says so, and nothing else would wake it.
        if matches!(status >> 5 & 0xF, LINK_INACTIVE | LINK_COMPLIANCE) && status >> 10 & 0xF != HIGH && status & PORT_ENABLED == 0 {
            put(register, status & PORT_POWER | PORT_WARM_RESET);
        }
        (status & PORT_CONNECTED != 0, status & PORT_CONNECT_CHANGE != 0)
    }

    /// Resets the device at a port of the controller itself, returns its speed. None: it isn't ready for use after that.
    pub async fn reset_port(&mut self, port: u8) -> Result<Option<u32>, Error> {
        let register = self.port(port);
        // The other bits would clear or switch something.
        put(register, get(register) & PORT_POWER | PORT_RESET);
        time::until(500_000, || (get(register) & PORT_RESET == 0).then_some(())).await.ok_or(Error::Timeout("port reset"))?;
        self.pause(100_000).await;
        let status = get(register);
        put(register, status & PORT_POWER | PORT_CHANGES & !PORT_CONNECT_CHANGE);
        Ok((status & PORT_ENABLED != 0).then_some(status >> 10 & 0xF))
    }

    /// Nobody listens any more at a port of the controller. A SuperSpeed device then tries it as one of USB 2.
    pub fn disable_port(&self, port: u8, superspeed: bool) {
        let register = self.port(port);
        let how = if superspeed { LINK_WRITE | LINK_DISABLED << 5 } else { PORT_ENABLED };
        put(register, get(register) & PORT_POWER | how);
    }

    /// A SuperSpeed port that was disabled looks for devices again.
    pub fn enable_port(&self, port: u8) {
        const LOOK: u32 = 5;
        put(self.port(port), get(self.port(port)) & PORT_POWER | LINK_WRITE | LOOK << 5);
    }

    fn clear_input(&self) {
        // SAFETY: our own memory; the controller reads it only during a command.
        unsafe { write_bytes(self.input as *mut u8, 0, INPUT_CONTEXT) };
    }

    /// Makes a freshly reset device known and gives it its address.
    pub async fn attach(&mut self, place: &Place, root: u8, path: &Path, speed: u32) -> Result<Slot, Error> {
        let id = self.command(0, ENABLE_SLOT).await?;
        if id == 0 || id as usize > SLOTS {
            return Err(Error::Unsupported("slot", id as u32));
        }
        self.done[id as usize] = None;
        // SAFETY: memory of this place, whose former device is gone.
        unsafe { write_bytes(place.context as *mut u8, 0, 32 * CONTEXT) };
        put64(self.contexts + id as usize * 8, place.context);
        let route = path.route | speed << 20;
        let control = Ring::new(place.control);
        self.clear_input();
        put(self.input + 4, 0b11);
        let slot = self.input + CONTEXT;
        put(slot, route | 1 << 27);
        put(slot + 4, (root as u32) << 16);
        put(slot + 8, path.translator());
        self.control_context(control.base, match speed {
            SUPER => 512,
            HIGH => 64,
            _ => 8,
        });
        let device = Slot { id, speed, route, context: place.context, control, buffer: place.buffer };
        if let Err(e) = self.command(self.input, ADDRESS | (id as u32) << 24).await {
            let _ = self.detach(id).await;
            return Err(e);
        }
        self.pause(10_000).await;
        Ok(device)
    }

    fn control_context(&self, ring: usize, max_packet: u32) {
        let endpoint = self.input + 2 * CONTEXT;
        put(endpoint + 4, 3 << 1 | 4 << 3 | max_packet << 16);
        put64(endpoint + 8, ring | CYCLE as usize);
        put(endpoint + 16, 8);
    }

    /// Frees a slot, whatever its device was doing.
    pub async fn detach(&mut self, slot: u8) -> Result<(), Error> {
        for pipe in &mut self.pipes {
            pipe.take_if(|p| p.slot == slot);
        }
        self.command(0, DISABLE_SLOT | (slot as u32) << 24).await?;
        put64(self.contexts + slot as usize * 8, 0);
        // Only now nothing writes to their buffers any more.
        self.bulks.retain(|b| b.slot != slot);
        Ok(())
    }

    /// Slow devices say only in their first descriptor how much the control endpoint takes at once.
    pub async fn set_control_packet(&mut self, device: &Slot, max_packet: u8) -> Result<(), Error> {
        self.clear_input();
        put(self.input + 4, 0b10);
        self.control_context(device.control.base, max_packet as u32);
        self.command(self.input, EVALUATE | (device.id as u32) << 24).await.map(|_| ())
    }

    /// Tells the controller that this device is a hub. `think`: how long it takes from fast to slow, as it says itself.
    pub async fn set_hub(&mut self, device: &Slot, ports: u8, think: u32) -> Result<(), Error> {
        self.clear_input();
        put(self.input + 4, 1);
        let slot = self.input + CONTEXT;
        for at in (0..16).step_by(4) {
            put(slot + at, get(device.context + at));
        }
        put(slot, get(slot) | 1 << 26);
        put(slot + 4, get(slot + 4) & 0xFF_FFFF | (ports as u32) << 24);
        put(slot + 8, get(slot + 8) & !(3 << 16) | think << 16);
        put(slot + 12, 0);
        self.command(self.input, CONFIGURE_ENDPOINTS | (device.id as u32) << 24).await.map(|_| ())
    }

    /// Opens interrupt endpoints, no two with the same index. Reports come only after `listen`; messages are sent from now on.
    pub async fn open(&mut self, device: &Slot, place: &Place, endpoints: &[Endpoint]) -> Result<(), Error> {
        self.clear_input();
        let (mut add, mut last) = (1, 1);
        let (mut pipes, mut bulks) = ([None; PIPES], Vec::new());
        for ((endpoint, &(ring, buffer)), pipe) in endpoints.iter().zip(&place.pipes).zip(&mut pipes) {
            let Endpoint { index, max_packet, interval, bulk } = *endpoint;
            (add, last) = (add | 1 << index, last.max(index));
            let ring = Ring::new(ring);
            if let Some(burst) = bulk {
                let bulk = Bulk { slot: device.id, index, max_packet, burst, ring, moving: VecDeque::new(), stopped: 0 };
                self.bulk_context(&bulk);
                bulks.push(bulk);
                continue;
            }
            let context = self.input + (1 + index) * CONTEXT;
            // 3 is an interrupt endpoint that takes, 7 one that sends.
            let kind = if index % 2 == 1 { 7 } else { 3 };
            let max_packet = max_packet as u32;
            put(context, interval << 16);
            put(context + 4, 3 << 1 | kind << 3 | max_packet << 16);
            put64(context + 8, ring.base | CYCLE as usize);
            put(context + 16, max_packet | max_packet << 16);
            *pipe = Some(Pipe { slot: device.id, index, ring, buffer, len: 0, broken: false });
        }
        put(self.input + 4, add);
        let slot = self.input + CONTEXT;
        for at in (4..12).step_by(4) {
            put(slot + at, get(device.context + at));
        }
        put(slot, device.route | (last as u32) << 27);
        self.command(self.input, CONFIGURE_ENDPOINTS | (device.id as u32) << 24).await?;
        let free = self.pipes.iter_mut().filter(|p| p.is_none());
        for (free, pipe) in free.zip(pipes.into_iter().flatten()) {
            *free = Some(pipe);
        }
        self.bulks.append(&mut bulks);
        Ok(())
    }

    fn bulk_context(&self, bulk: &Bulk) {
        let context = self.input + (1 + bulk.index) * CONTEXT;
        let kind = if bulk.index % 2 == 1 { 6 } else { 2 };
        put(context, 0);
        put(context + 4, 3 << 1 | kind << 3 | (bulk.burst as u32) << 8 | (bulk.max_packet as u32) << 16);
        put64(context + 8, bulk.ring.base | CYCLE as usize);
        put(context + 16, 32 << 10); // what a transfer has on average
    }

    /// A bulk endpoint begins anew: what was under way comes back, and the counting of packets starts at 0, as the device does it
    /// after CLEAR_FEATURE(ENDPOINT_HALT).
    pub async fn renew(&mut self, device: &Slot, index: usize) -> Result<(), Error> {
        let Some(at) = self.bulks.iter().position(|b| (b.slot, b.index) == (device.id, index)) else { return Ok(()) };
        let target = (index as u32) << 16 | (device.id as u32) << 24;
        self.bulks[at].stopped = 0;
        let state = get(device.context + index * CONTEXT) & 7;
        // One of them fits to its state, or none is needed.
        for command in [STOP_ENDPOINT, RESET_ENDPOINT] {
            match self.command(0, command | target).await {
                Ok(_) | Err(Error::Command(WRONG_STATE)) => {}
                Err(e) => return Err(e),
            }
        }
        let bulk = &mut self.bulks[at];
        let moving = core::mem::take(&mut bulk.moving);
        bulk.ring = Ring::new(bulk.ring.base);
        self.clear_input();
        let slot = self.input + CONTEXT;
        for word in (0..12).step_by(4) {
            put(slot + word, get(device.context + word));
        }
        put(self.input, 1 << index);
        put(self.input + 4, 1 | 1 << index);
        self.bulk_context(&self.bulks[at]);
        let result = self.command(self.input, CONFIGURE_ENDPOINTS | (device.id as u32) << 24).await;
        if result.is_err() {
            // The controller may still know them. Only its end makes them free.
            self.bulks[at].moving = moving;
            return result.map(|_| ());
        }
        let mut stopped = self.bulks[at].stopped;
        if let Some(first) = moving.front() {
            println!("usb: slot {}: endpoint {} {} stopped in state {state}, {} under way, the first had {stopped} of {} bytes", device.id, index / 2, if index % 2 == 1 { "in" } else { "out" }, moving.len(), first.len);
        }
        for Moving { data, len, .. } in moving {
            mmu::clean_invalidate(data.as_ptr() as usize, len);
            self.listener.moved(device.id, index, data, len, End::Stopped(core::mem::take(&mut stopped)));
        }
        Ok(())
    }

    /// A request on the control endpoint. The answer goes to `answer`; what the device leaves out stays zero.
    pub async fn control(&mut self, device: &mut Slot, setup: [u8; 8], answer: &mut [u8]) -> Result<(), Error> {
        self.request(device, setup, answer, CONTROL_US).await
    }

    /// Like `control`, for what not every device knows. False: it refused or didn't answer, and can be asked other things.
    pub async fn try_control(&mut self, device: &mut Slot, setup: [u8; 8], answer: &mut [u8]) -> Result<bool, Error> {
        self.try_request(device, setup, answer).await.map(|end| end.is_ok())
    }

    /// Whether a device says anything at all to a request, and be it no.
    pub async fn is_alive(&mut self, device: &mut Slot, setup: [u8; 8], answer: &mut [u8]) -> Result<bool, Error> {
        self.try_request(device, setup, answer).await.map(|end| matches!(end, Ok(()) | Err(Some(STALL))))
    }

    /// The inner error is the controller's completion code, or that there was none in time.
    async fn try_request(&mut self, device: &mut Slot, setup: [u8; 8], answer: &mut [u8]) -> Result<Result<(), Option<u8>>, Error> {
        let mut why = None;
        let halted = match self.request(device, setup, answer, TRY_US).await {
            Ok(()) => return Ok(Ok(())),
            Err(Error::Transfer(code)) => {
                why = Some(code);
                true
            }
            Err(_) => false,
        };
        let target = 1 << 16 | (device.id as u32) << 24;
        let halted = halted
            || match self.command(0, STOP_ENDPOINT | target).await {
                Err(Error::Command(WRONG_STATE)) => true, // refused in the last moment
                result => {
                    result?;
                    false
                }
            };
        if halted {
            self.command(0, RESET_ENDPOINT | target).await?;
        }
        // Past what is left of the request.
        let next = device.control.base + device.control.index * ENTRY;
        self.command(next | device.control.cycle as usize, SET_DEQUEUE | target).await?;
        Ok(Err(why))
    }

    async fn request(&mut self, device: &mut Slot, setup: [u8; 8], answer: &mut [u8], us: u64) -> Result<(), Error> {
        let len = answer.len();
        assert!(len <= BUFFER && len == u16::from_le_bytes([setup[6], setup[7]]) as usize);
        // SAFETY: this device's buffer; no transfer is under way.
        unsafe { write_bytes(device.buffer as *mut u8, 0, len) };
        let kind = if len > 0 { 3 << 16 } else { 0 };
        let id = device.id as usize;
        self.done[id] = None;
        device.control.push(u64::from_le_bytes(setup), 8, SETUP | IMMEDIATE | kind);
        if len > 0 {
            device.control.push(device.buffer as u64, len as u32, DATA | IN);
        }
        device.control.push(0, 0, STATUS | REPORT | if len > 0 { 0 } else { IN });
        self.ring_doorbell(device.id, 1);
        let done = time::until(us, || {
            self.poll();
            self.done[id].take()
        });
        done.await.ok_or(Error::Timeout("device"))?.len(0)?;
        copy(device.buffer, answer);
        Ok(())
    }
}

/// Out of the shared memory, byte by byte: a compiler's copy might use accesses it doesn't allow.
fn copy(from: usize, to: &mut [u8]) {
    for (i, b) in to.iter_mut().enumerate() {
        // SAFETY: a buffer in the shared memory, at least as long as `to`.
        *b = unsafe { read_volatile((from + i) as *const u8) };
    }
}
