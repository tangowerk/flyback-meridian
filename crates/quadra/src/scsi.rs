//! The SCSI chip (53C96) and the bus behind it. What a drive sends is there at once; how long it takes is up to whoever brings the sectors.

use luneo_beam_keep::kept;
use alloc::collections::VecDeque;
use alloc::vec::Vec;

use crate::drive::{Asked, Drive, Next, SECTOR};

/// Of the status register: what the bus is about, and more.
const DATA_OUT: u8 = 0;
const DATA_IN: u8 = 1;
const COMMAND: u8 = 2;
const STATUS: u8 = 3;
const MESSAGE_OUT: u8 = 6;
const MESSAGE_IN: u8 = 7;
const COUNTED: u8 = 0x10;
const GROSS: u8 = 0x40;
const INTERRUPT: u8 = 0x80;

/// Of the interrupt register.
const DONE: u8 = 8;
const SERVICE: u8 = 0x10;
const GONE: u8 = 0x20;
const ILLEGAL: u8 = 0x40;
const RESET: u8 = 0x80;

/// Ticks until a command is through, and until nobody has answered.
const SHORT: u64 = 12;
const ROOM: usize = 16;
/// The owner of the machine is asked for so many bytes at once, whatever the machine wants.
const PART: usize = 64 << 10;

/// What is left of something long.
#[derive(Clone, Debug, Default)]
struct Rest {
    /// The next sector, and how many bytes there are from there on.
    from: u64,
    left: usize,
    /// All that was read so far, or what is still to be written.
    data: Vec<u8>,
}

#[derive(Clone, Debug, Default)]
pub struct Scsi {
    pub drives: [Option<Drive>; 7],
    fifo: VecDeque<u8>,
    /// How many are still to come, and where that begins.
    count: u32,
    start: u16,
    status: u8,
    interrupt: u8,
    step: u8,
    command: u8,
    target: u8,
    config: [u8; 3],
    phase: u8,
    /// Who is on the line.
    chosen: Option<u8>,
    /// Bytes between the drive and the chip.
    data: VecDeque<u8>,
    wanted: usize,
    words: Vec<u8>,
    result: u8,
    asked: Option<Asked>,
    rest: Rest,
    /// The processor moves bytes the fast way, up to the count.
    is_moving: bool,
    /// They still belong to the choice of the drive: a message and the command.
    is_choosing: bool,
    /// They come from the drive: through the queue, which is as full as it can be. The count says how many the drive has still to send.
    is_coming: bool,
    /// What the bus was about when that began.
    before: u8,
    /// An interrupt comes then, with these bits.
    later: Option<(u64, u8)>,
}

impl Scsi {
    /// What the owner of the machine has to read or write, and for which drive.
    pub fn asked(&self) -> Option<(u8, &Asked)> {
        Some((self.chosen?, self.asked.as_ref()?))
    }

    pub fn answer(&mut self, data: Option<Vec<u8>>, now: u64) {
        let Some(asked) = self.asked.take() else { return };
        let mut rest = core::mem::take(&mut self.rest);
        let data = match (asked, data) {
            (Asked::Read { len, .. }, Some(mut part)) => {
                part.resize(len, 0);
                if rest.data.is_empty() { rest.data = part } else { rest.data.extend(part) }
                if rest.left > 0 {
                    let len = rest.left.min(PART);
                    self.asked = Some(Asked::Read { from: rest.from, len });
                    self.rest = Rest { from: rest.from + (len / SECTOR) as u64, left: rest.left - len, data: rest.data };
                    return;
                }
                Some(rest.data)
            }
            (Asked::Write { .. }, Some(_)) if !rest.data.is_empty() => return self.ask(Asked::Write { from: rest.from, data: rest.data }),
            (_, data) => data,
        };
        if let Some(drive) = self.drive() {
            let next = drive.answered(data);
            self.go(next);
            // Whatever waited for it is told now.
            if let Some((at, _)) = &mut self.later {
                *at = now + SHORT;
            }
        }
    }

    fn ask(&mut self, asked: Asked) {
        self.rest = Rest::default();
        self.asked = Some(match asked {
            Asked::Read { from, len } if len > PART => {
                (self.rest.from, self.rest.left) = (from + (PART / SECTOR) as u64, len - PART);
                Asked::Read { from, len: PART }
            }
            Asked::Write { from, mut data } if data.len() > PART => {
                (self.rest.from, self.rest.data) = (from + (PART / SECTOR) as u64, data.split_off(PART));
                Asked::Write { from, data }
            }
            asked => asked,
        });
    }

    fn drive(&mut self) -> Option<&mut Drive> {
        self.drives.get_mut(self.chosen? as usize)?.as_mut()
    }

    pub fn interrupts(&self) -> bool {
        self.status & INTERRUPT != 0
    }

    /// There is something to fetch or room for something, for the fast way.
    pub fn wants(&self) -> bool {
        self.is_moving && if self.is_coming { !self.fifo.is_empty() } else { self.count > 0 && self.phase & 1 == 0 }
    }

    pub fn next(&self) -> u64 {
        self.later.filter(|_| self.asked.is_none()).map_or(u64::MAX, |(at, _)| at)
    }

    pub fn look(&mut self, now: u64) {
        // While a drive looks for sectors, the bus doesn't say what comes next, and the chip neither.
        if let Some((at, bits)) = self.later
            && now >= at
            && self.asked.is_none()
        {
            self.later = None;
            self.interrupt |= bits;
            self.status |= INTERRUPT;
        }
    }

    fn soon(&mut self, now: u64, bits: u8) {
        self.later = Some((now + SHORT, bits));
    }

    fn go(&mut self, next: Next) {
        match next {
            Next::Send(data) => (self.phase, self.data) = (DATA_IN, data.into()),
            Next::Take(n) => {
                (self.phase, self.wanted) = (DATA_OUT, n);
                self.data.clear();
            }
            Next::Ask(asked) => self.ask(asked),
            Next::Done(result) => (self.phase, self.result) = (STATUS, result),
        }
    }

    /// A byte for the drive, whatever it is about.
    fn give(&mut self, v: u8) {
        match self.phase {
            MESSAGE_OUT => self.phase = COMMAND,
            COMMAND => {
                self.words.push(v);
                if self.words.len() == Drive::length(self.words[0]) {
                    let words = core::mem::take(&mut self.words);
                    if let Some(drive) = self.drive() {
                        let next = drive.command(&words);
                        self.go(next);
                    }
                }
            }
            DATA_OUT => {
                self.data.push_back(v);
                if self.data.len() >= self.wanted {
                    let data = core::mem::take(&mut self.data).into();
                    if let Some(drive) = self.drive() {
                        let next = drive.taken(data);
                        self.go(next);
                    }
                }
            }
            _ => {}
        }
    }

    fn take(&mut self) -> Option<u8> {
        match self.phase {
            DATA_IN => {
                let v = self.data.pop_front()?;
                if self.data.is_empty() {
                    (self.phase, self.result) = (STATUS, 0);
                }
                Some(v)
            }
            STATUS => {
                self.phase = MESSAGE_IN;
                Some(self.result)
            }
            MESSAGE_IN => Some(0),
            _ => None,
        }
    }

    /// The bytes in the queue go to the drive, or one comes from it: the way without a count.
    fn move_slowly(&mut self, now: u64) {
        let before = self.phase;
        if before & 1 == 0 {
            while before == self.phase
                && self.asked.is_none()
                && let Some(v) = self.fifo.pop_front()
            {
                self.give(v);
            }
        } else if let Some(v) = self.take() {
            self.fifo.push_back(v);
        }
        self.soon(now, if before == MESSAGE_IN { DONE } else { SERVICE });
    }

    /// While bytes go the fast way to a drive, the queue is emptied as well, and first.
    fn drain(&mut self, now: u64) {
        while self.is_moving
            && self.phase & 1 == 0
            && let Some(v) = self.fifo.pop_front()
        {
            let before = self.phase;
            self.give(v);
            self.look_at_end(before, now);
        }
    }

    /// Another byte went. Is it the last one?
    fn look_at_end(&mut self, before: u8, now: u64) {
        let goes_on = self.phase == before || self.is_choosing && self.phase == COMMAND;
        if self.count == 0 && self.fifo.is_empty() || !goes_on || self.asked.is_some() {
            let choosing = core::mem::take(&mut self.is_choosing);
            self.is_moving = false;
            if choosing {
                self.step = if self.phase == COMMAND && self.asked.is_none() { 2 } else { 4 };
            }
            self.soon(now, if choosing { DONE | SERVICE } else if before == MESSAGE_IN { DONE } else { SERVICE });
        }
    }

    fn moved(&mut self, before: u8, now: u64) {
        self.count -= 1;
        if self.count == 0 {
            self.status |= COUNTED;
        }
        self.look_at_end(before, now);
    }

    /// The other way: the queue takes what the drive has. It is over when the processor has fetched the last byte.
    fn fill(&mut self, now: u64) {
        while self.count > 0
            && self.fifo.len() < ROOM
            && self.phase == self.before
            && let Some(v) = self.take()
        {
            self.fifo.push_back(v);
            self.count -= 1;
            if self.count == 0 {
                self.status |= COUNTED;
            }
        }
        // They are fetched in pairs: a last single one stays in the queue.
        if self.fifo.len() < 2 {
            (self.is_moving, self.is_coming) = (false, false);
            self.soon(now, if self.before == MESSAGE_IN { DONE } else { SERVICE });
        }
    }

    pub fn read_fast(&mut self, now: u64) -> Option<u8> {
        let v = self.fifo.pop_front();
        if self.is_moving && self.is_coming {
            self.fill(now);
        }
        v
    }

    pub fn write_fast(&mut self, v: u8, now: u64) -> Option<()> {
        if !self.wants() || self.is_coming || self.phase & 1 != 0 {
            return None;
        }
        let before = self.phase;
        self.give(v);
        self.moved(before, now);
        Some(())
    }

    pub fn read(&mut self, reg: u8, now: u64) -> u8 {
        self.look(now);
        match reg {
            0 => self.count as u8,
            1 => (self.count >> 8) as u8,
            2 => self.fifo.pop_front().unwrap_or(0),
            3 => self.command,
            4 => self.status & !7 | self.phase,
            5 => {
                let v = self.interrupt;
                if self.status & INTERRUPT != 0 {
                    (self.interrupt, self.step) = (0, 0);
                    self.status &= !(INTERRUPT | GROSS);
                }
                v
            }
            6 => self.step,
            7 => self.fifo.len() as u8 | self.step << 5,
            8 => self.config[0],
            11 => self.config[1],
            12 => self.config[2],
            _ => 0,
        }
    }

    pub fn write(&mut self, reg: u8, v: u8, now: u64) {
        self.look(now);
        match reg {
            0 => self.start = self.start & 0xFF00 | v as u16,
            1 => self.start = self.start & 0xFF | (v as u16) << 8,
            2 if self.fifo.len() < ROOM => {
                self.fifo.push_back(v);
                self.drain(now);
            }
            2 => self.status |= GROSS,
            3 => self.command(v, now),
            4 => self.target = v & 7,
            8 => self.config[0] = v,
            11 => self.config[1] = v,
            12 => self.config[2] = v,
            _ => {}
        }
    }

    fn restart(&mut self) {
        let drives = core::mem::take(&mut self.drives);
        *self = Self { drives, config: [self.config[0] & 7, 0, 0], ..Self::default() };
    }

    fn command(&mut self, v: u8, now: u64) {
        self.command = v;
        if v & 0x80 != 0 {
            self.count = if self.start == 0 { 0x1_0000 } else { self.start as u32 };
            self.status &= !COUNTED;
        }
        match v & 0x7F {
            0 => {}
            1 => self.fifo.clear(),
            2 => self.restart(),
            3 => {
                (self.chosen, self.asked, self.is_moving, self.is_choosing, self.is_coming, self.phase) = (None, None, false, false, false, 0);
                self.data.clear();
                self.drives.iter_mut().flatten().for_each(Drive::reset);
                if self.config[0] & 0x40 == 0 {
                    self.soon(now, RESET);
                }
            }
            0x10 if self.chosen.is_some() => {
                if v & 0x80 != 0 {
                    (self.is_moving, self.is_coming, self.before) = (true, self.phase & 1 != 0, self.phase);
                    if self.is_coming {
                        self.fill(now);
                    } else {
                        self.drain(now);
                    }
                } else {
                    self.move_slowly(now);
                }
            }
            0x11 if self.chosen.is_some() => {
                for _ in 0..2 {
                    if let Some(v) = self.take() {
                        self.fifo.push_back(v);
                    }
                }
                self.soon(now, DONE);
            }
            0x12 => {
                (self.chosen, self.asked, self.is_moving) = (None, None, false);
                self.phase = 0;
                self.soon(now, GONE);
            }
            0x18 if self.chosen.is_some() => {
                // Bytes that nobody wants, or that nobody has.
                let before = self.phase;
                while self.count > 0 && self.phase == before && self.asked.is_none() {
                    self.count -= 1;
                    if before & 1 != 0 {
                        self.take();
                    } else {
                        self.give(0);
                    }
                }
                self.soon(now, SERVICE);
            }
            0x1A | 0x1B => {}
            0x41..=0x43 | 0x46 => self.choose(v, now),
            0x44 | 0x45 => {}
            _ => {
                self.interrupt |= ILLEGAL;
                self.status |= INTERRUPT;
            }
        }
    }

    /// SELECT: the drive, then a message, then the command, as far as the queue has them.
    fn choose(&mut self, how: u8, now: u64) {
        let there = self.drives.get(self.target as usize).is_some_and(Option::is_some);
        self.words.clear();
        self.data.clear();
        (self.asked, self.is_moving, self.is_coming) = (None, false, false);
        if !there {
            (self.chosen, self.step) = (None, 0);
            self.later = Some((now + SHORT * 20, GONE));
            return;
        }
        self.chosen = Some(self.target);
        self.phase = if how & 0x7F == 0x41 { COMMAND } else { MESSAGE_OUT };
        self.step = 0;
        if how & 0x80 != 0 {
            (self.is_moving, self.is_choosing, self.is_coming) = (true, true, false);
            return self.drain(now);
        }
        if how != 0x41 {
            if self.fifo.pop_front().is_some() {
                self.phase = COMMAND;
            }
            self.step = 2;
        }
        if how == 0x43 {
            self.step = 1;
        } else {
            while self.phase == COMMAND
                && let Some(v) = self.fifo.pop_front()
            {
                self.give(v);
            }
            if self.phase != COMMAND || self.asked.is_some() {
                self.step = 4;
            }
        }
        self.soon(now, DONE | SERVICE);
    }
}

kept!(Rest { from left data });
kept!(Scsi {
    drives fifo count start status interrupt step command target config phase chosen data wanted words result asked rest is_moving is_choosing is_coming before later
});

impl Scsi {
    pub fn is_possible(&self) -> bool {
        const MOST: usize = 16 << 20;
        let inside = |from: u64, len: usize| from < 1 << 40 && len <= MOST;
        let asks = match &self.asked {
            Some(Asked::Read { from, len }) => inside(*from, *len) && len.is_multiple_of(SECTOR),
            Some(Asked::Write { from, data }) => inside(*from, data.len()) && data.len().is_multiple_of(SECTOR),
            None => true,
        };
        asks && inside(self.rest.from, self.rest.left)
            && self.rest.data.len().is_multiple_of(SECTOR)
            && self.fifo.len() <= ROOM
            && self.count <= 0x1_0000
            && self.phase < 8
            && self.words.len() < 12
            && self.wanted <= MOST
            && self.drives.iter().flatten().all(Drive::is_possible)
    }
}
