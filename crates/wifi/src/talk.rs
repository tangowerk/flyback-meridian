//! Commands to the chip's firmware, its answers, its events, and frames both ways.

use crate::bus::{BLOCK, BUS, Bus, Error, FRAMES, INSIDE};
use crate::desk::Desk;
use crate::frame::{self, What};
use alloc::{rc::Rc, vec::Vec};
use core::cell::RefCell;

/// The part of the chip that talks to the bus, and its registers.
pub(crate) const CORE: u32 = 0x1800_4000;
pub(crate) const WANTS: u32 = CORE + 0x20;
pub(crate) const MASK: u32 = CORE + 0x24;
const TO_CHIP: u32 = CORE + 0x40;
pub(crate) const TO_CHIP_DATA: u32 = CORE + 0x48;
const FROM_CHIP_DATA: u32 = CORE + 0x4C;
/// What it may call us for: frames, and a message.
pub(crate) const CALLS: u32 = 0xF0;
const MESSAGE: u32 = 1 << 7;
const SEEN: u32 = 1 << 1;
const HALTED: u32 = 1 << 4;

const ABORT: u32 = 0x06;
const FRAME_CONTROL: u32 = 0x1000D;
const END_READING: u8 = 1;
const END_WRITING: u8 = 2;

const GET: u32 = 262;
const SET: u32 = 263;

/// The chip may take its time with a country or a start; most answers come within a ms.
const PATIENCE_US: u64 = 2_000_000;
/// So long it may take no frames although some wait. It has crashed then, and can't say so.
const FULL_US: u64 = 10_000_000;
/// It is asked so often, even if it doesn't call: a call may get lost.
const LOOK_US: u64 = 50_000;
/// Frames in one go, before we send again.
const MANY: usize = 16;
/// Events that nobody has asked for yet.
const EVENTS: usize = 32;
/// So many faults of the line in a row, and it is started anew.
const FAULTS: u32 = 8;

/// An event that somebody may wait for: what a scan brings is kept elsewhere.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Event {
    pub kind: u32,
    pub flags: u16,
    pub status: u32,
    pub reason: u32,
}

pub(crate) struct Talk {
    pub bus: Bus,
    pub desk: Rc<RefCell<Desk>>,
    /// Our next frame's number, and the first that the chip has no room for.
    number: u8,
    until: u8,
    id: u16,
    answer: Option<(u16, i32, Vec<u8>)>,
    events: Vec<Event>,
    looked: u64,
    /// Since when frames wait because the chip has no room.
    full: Option<u64>,
    faults: u32,
}

impl Talk {
    pub fn new(bus: Bus, desk: Rc<RefCell<Desk>>) -> Self {
        Self { bus, desk, number: 0, until: 0, id: 0, answer: None, events: Vec::new(), looked: 0, full: None, faults: 0 }
    }

    /// Whether the chip has room for a frame. Numbers go round.
    fn has_room(&self) -> bool {
        let room = self.until.wrapping_sub(self.number);
        room != 0 && room < 0x80
    }

    /// Takes what the chip has for us.
    pub async fn hear(&mut self) -> Result<(), Error> {
        let now = self.bus.now();
        if !self.bus.slot.calls() && now < self.looked + LOOK_US {
            return Ok(());
        }
        self.looked = now;
        // The others are the firmware's own: cleared here, it wouldn't see that a frame has come, and its answer would wait for the next one.
        let wants = self.bus.read(WANTS).await? & CALLS;
        if wants == 0 {
            return Ok(());
        }
        // Before the frames are fetched: one that comes meanwhile calls again.
        self.bus.write(WANTS, wants).await?;
        if wants & MESSAGE != 0 {
            let message = self.bus.read(FROM_CHIP_DATA).await?;
            self.bus.write(TO_CHIP, SEEN).await?;
            if message & HALTED != 0 {
                return Err(Error::Halted);
            }
        }
        if wants & CALLS != 0 {
            let mut count = 0;
            while count < MANY && self.fetch().await? {
                count += 1;
            }
            if count == MANY {
                // There may be more, and it won't call for those.
                self.looked = 0;
            }
        }
        Ok(())
    }

    /// The next frame, if there is one.
    async fn fetch(&mut self) -> Result<bool, Error> {
        let mut frame = alloc::vec![0; BLOCK];
        let done = self.fetch_into(&mut frame).await;
        match done {
            Ok(false) => return Ok(false),
            Ok(true) => self.faults = 0,
            Err(e) => {
                self.faults += 1;
                if self.faults > FAULTS {
                    return Err(e);
                }
                // The rest of it is of no use. The chip throws it away.
                self.bus.put(BUS, ABORT, FRAMES).await?;
                self.bus.put(INSIDE, FRAME_CONTROL, END_READING).await?;
                return Ok(true);
            }
        }
        let Some((until, what)) = frame::read(&frame) else { return Ok(true) };
        // One that can't be true isn't.
        if until.wrapping_sub(self.number) <= 0x40 {
            self.until = until;
        }
        match what {
            What::Answer { id, status, data } => self.answer = Some((id, status, data.to_vec())),
            What::Event(event) if event.kind == frame::SCANNED => self.desk.borrow_mut().scanned(event.status, event.data),
            What::Event(event) => {
                if self.events.len() == EVENTS {
                    self.events.remove(0);
                }
                self.events.push(Event { kind: event.kind, flags: event.flags, status: event.status, reason: event.reason });
            }
            What::Network(data) => self.desk.borrow_mut().came(data),
            What::Nothing => {}
        }
        Ok(true)
    }

    async fn fetch_into(&mut self, frame: &mut Vec<u8>) -> Result<bool, Error> {
        self.bus.many(FRAMES, 0, false, frame).await?;
        let Some(len) = frame::length(frame).map_err(|()| Error::Bus(0, crate::Fault::Damaged))? else { return Ok(false) };
        if len > BLOCK {
            frame.resize(len.next_multiple_of(BLOCK), 0);
            self.bus.many(FRAMES, 0, false, &mut frame[BLOCK..]).await?;
        }
        frame.truncate(len);
        Ok(true)
    }

    async fn send(&mut self, mut frame: Vec<u8>) -> Result<(), Error> {
        self.number = self.number.wrapping_add(1);
        let done = self.bus.many(FRAMES, 0, true, &mut frame).await;
        if done.is_err() {
            self.faults += 1;
            if self.faults > FAULTS {
                return done;
            }
            self.bus.put(BUS, ABORT, FRAMES).await?;
            self.bus.put(INSIDE, FRAME_CONTROL, END_WRITING).await?;
        }
        Ok(())
    }

    /// A frame of the network, if there is one and room for it.
    pub async fn send_next(&mut self) -> Result<bool, Error> {
        if !self.has_room() {
            let now = self.bus.now();
            let is_dead = self.desk.borrow().has_more() && now > *self.full.get_or_insert(now) + FULL_US;
            return if is_dead { Err(Error::Full) } else { Ok(false) };
        }
        self.full = None;
        let Some(data) = self.desk.borrow_mut().leaves() else { return Ok(false) };
        self.send(frame::network(self.number, &data)).await?;
        Ok(true)
    }

    /// What the firmware answers. `sets`: it is told something, not asked.
    pub async fn command(&mut self, command: u32, sets: bool, data: &[u8]) -> Result<Vec<u8>, Error> {
        let end = self.bus.now() + PATIENCE_US;
        while !self.has_room() {
            self.hear().await?;
            if self.bus.now() > end {
                return Err(Error::Deaf(command));
            }
            self.bus.turn().await;
        }
        self.id = self.id.wrapping_add(1);
        self.answer = None;
        self.send(frame::command(self.number, self.id, command, sets, data)).await?;
        loop {
            self.hear().await?;
            match self.answer.take() {
                Some((id, status, data)) if id == self.id => return if status == 0 { Ok(data) } else { Err(Error::No(command, status)) },
                _ if self.bus.now() > end => return Err(Error::Deaf(command)),
                _ => self.bus.turn().await,
            }
        }
    }

    /// Listens meanwhile.
    pub async fn wait(&mut self, us: u64) -> Result<(), Error> {
        let end = self.bus.now() + us;
        while self.bus.now() < end {
            self.hear().await?;
            self.bus.turn().await;
        }
        Ok(())
    }

    pub async fn tell(&mut self, command: u32, value: u32) -> Result<(), Error> {
        self.command(command, true, &value.to_le_bytes()).await.map(drop)
    }

    /// A variable of the firmware, by its name.
    pub async fn set(&mut self, name: &str, value: &[u8]) -> Result<(), Error> {
        let data = [name.as_bytes(), &[0], value].concat();
        self.command(SET, true, &data).await.map(drop)
    }

    pub async fn set_word(&mut self, name: &str, value: u32) -> Result<(), Error> {
        self.set(name, &value.to_le_bytes()).await
    }

    /// Up to `len` bytes of it.
    pub async fn get(&mut self, name: &str, len: usize) -> Result<Vec<u8>, Error> {
        let mut data = [name.as_bytes(), &[0]].concat();
        data.resize(data.len().max(len), 0);
        let mut data = self.command(GET, false, &data).await?;
        data.truncate(len);
        Ok(data)
    }

    pub fn take_event(&mut self) -> Option<Event> {
        if self.events.is_empty() { None } else { Some(self.events.remove(0)) }
    }

    pub fn forget_events(&mut self) {
        self.events.clear();
    }
}
