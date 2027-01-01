//! A made-up chip at the other end of the wire.

#![allow(dead_code)]

pub mod pad;
pub mod points;
pub mod typist;

use flyback_bluetooth::Wire;
use pad::{Pad, Way};
use typist::{Quirk, Typist};
use std::{cell::RefCell, collections::VecDeque, rc::Rc};
use std::task::{Context, Poll, Waker};

/// Two pieces of a patch, and the command that starts it.
pub const PATCH: &[u8] = &[0x4C, 0xFC, 5, 1, 2, 3, 4, 5, 0x4C, 0xFC, 0, 0x4E, 0xFC, 4, 0xFF, 0xFF, 0xFF, 0xFF];

#[derive(Default)]
pub struct Chip {
    pub now: u64,
    pub is_on: bool,
    held: bool,
    /// It got power while it was allowed to send, and wants to be told its speed.
    measures: bool,
    /// Still at its reset, although it has answered.
    resets: u64,
    /// What each end speaks.
    pub ours: u32,
    pub its: u32,
    pub address: [u8; 6],
    pub patched: bool,
    /// Can't compute with points.
    pub is_old: bool,
    taking: bool,
    pub got: Vec<(u16, Vec<u8>)>,
    /// Never answers this.
    pub deaf_to: Option<u16>,
    /// Sent as soon as it scans.
    pub around: Vec<Vec<u8>>,
    pub pads: Vec<Pad>,
    pub typists: Vec<Typist>,
    /// It listens for classic devices that call, and until when it looks for them.
    pub hears: bool,
    looks: Option<u64>,
    /// Until then a page may be answered.
    pages: Option<(u64, [u8; 6])>,
    /// We have hung up on this classic one: the real chip needs so long until the link is gone.
    leaves: Option<(u64, usize)>,
    listens: bool,
    bytes: Vec<u8>,
    out: VecDeque<u8>,
    /// Bytes that fit into our end per turn, both ways.
    room: usize,
    taken: usize,
}

impl Chip {
    pub fn say(&mut self, bytes: &[u8]) {
        // At another speed only nonsense arrives.
        let garbled = self.ours != self.its;
        self.out.extend(bytes.iter().map(|b| if garbled { b ^ 0xA5 } else { *b }));
    }

    fn answer(&mut self, command: u16, why: u8, with: &[u8]) {
        let [low, high] = command.to_le_bytes();
        self.say(&[&[4, 0x0E, with.len() as u8 + 4, 1, low, high, why], with].concat());
    }

    fn obey(&mut self, command: u16, with: &[u8]) {
        self.got.push((command, with.to_vec()));
        if self.deaf_to == Some(command) {
            return;
        }
        if self.link(command, with) || self.classic(command, with) {
            return;
        }
        match command {
            0xFC2E => self.taking = true,
            0xFC4E if self.taking => {
                self.answer(command, 0, &[]);
                (self.patched, self.taking, self.its) = (true, false, 115_200);
                return;
            }
            // Neither does a real one say anything.
            0xFC18 if self.measures => return,
            0xFC18 => {
                self.answer(command, 0, &[]);
                if self.now >= self.resets {
                    self.its = u32::from_le_bytes(with[2..6].try_into().unwrap());
                }
                return;
            }
            0x0C03 => self.resets = self.now + 90_000,
            0xFC01 => self.address = with.try_into().unwrap(),
            0x1009 => return self.answer(command, 0, &self.address.clone()),
            0x1001 => return self.answer(command, 0, &[9, if self.patched { 0x5A } else { 0 }, 1, 9, 0x31, 1, 0x19, 0x61]),
            0x1002 => {
                let mut known = [0; 64];
                known[34] = 6;
                return self.answer(command, 0, &known);
            }
            0x1005 => return self.answer(command, 0, &[0xFD, 3, 0x40, 8, 0, 1, 0]),
            0x2002 => return self.answer(command, 0, &[0xFB, 0, 8]),
            0x0401 => {
                self.say(&[4, 0x0F, 4, 0, 1, 1, 4]);
                assert!(self.looks.is_none());
                self.looks = Some(self.now + u64::from(with[3]) * 1_280_000);
                let found: Vec<_> = self.typists.iter().filter(|t| t.visible && !t.connected).map(Typist::around).collect();
                for packet in std::mem::take(&mut self.around).into_iter().chain(found) {
                    self.say(&packet);
                }
                return;
            }
            // Perhaps nothing to stop.
            0x0402 => {
                let why = if self.looks.take().is_some() { 0 } else { 0x0C };
                return self.answer(command, why, &[]);
            }
            _ => {}
        }
        self.answer(command, 0, &[]);
    }

    /// From a pad, in pieces as old chips make them.
    pub fn deliver(&mut self, pad: usize, messages: Vec<(u16, Vec<u8>)>) {
        for (channel, m) in messages {
            let whole = [&(m.len() as u16).to_le_bytes(), &channel.to_le_bytes(), &m[..]].concat();
            for (i, piece) in whole.chunks(27).enumerate() {
                let head = (0x40 + pad as u16) | if i == 0 { 0x2000 } else { 0x1000 };
                self.say(&[&[2], &head.to_le_bytes()[..], &(piece.len() as u16).to_le_bytes(), piece].concat());
            }
        }
    }

    pub fn press(&mut self, pad: usize, report: &[u8]) {
        assert!(self.pads[pad].sends);
        self.deliver(pad, vec![(4, [&[0x1B, 31, 0], report].concat())]);
    }

    /// Somebody types a code on it. The device begins to tell how far they are.
    pub fn enter_on(&mut self, pad: usize, code: u32) {
        assert!(self.pads[pad].way != Way::Pad);
        let said = self.pads[pad].enter(code);
        self.deliver(pad, said);
    }

    pub fn lose(&mut self, pad: usize) {
        (self.pads[pad].connected, self.pads[pad].sends) = (false, false);
        self.say(&[4, 5, 4, 0, 0x40 + pad as u8, 0, 8]);
    }

    /// The same from a classic one.
    pub fn deliver_classic(&mut self, at: usize, messages: Vec<(u16, Vec<u8>)>) {
        for (channel, m) in messages {
            let whole = [&(m.len() as u16).to_le_bytes(), &channel.to_le_bytes(), &m[..]].concat();
            for (i, piece) in whole.chunks(100).enumerate() {
                let head = (0x80 + at as u16) | if i == 0 { 0x2000 } else { 0x1000 };
                self.say(&[&[2], &head.to_le_bytes()[..], &(piece.len() as u16).to_le_bytes(), piece].concat());
            }
        }
    }

    pub fn type_on(&mut self, at: usize, report: &[u8]) {
        let channel = self.typists[at].channels[2].0;
        self.deliver_classic(at, vec![(channel, [&[0xA1], report].concat())]);
    }

    /// Somebody presses these keys one after the other, as reports.
    pub fn press_keys(&mut self, at: usize, keys: &[u8]) {
        for key in keys {
            for report in [self.typists[at].report(&[*key]), self.typists[at].report(&[])] {
                self.type_on(at, &report);
            }
        }
    }

    /// Somebody types a code on it.
    pub fn enter(&mut self, at: usize, code: u32) {
        let t = &mut self.typists[at];
        let is_right = t.code.take().expect("a code is wanted") == code;
        self.agreed(at, is_right.then_some(5));
    }

    /// The end of a pairing: the key and its worth, or it went wrong.
    fn agreed(&mut self, at: usize, worth: Option<u8>) {
        let t = &mut self.typists[at];
        t.bonded = worth.is_some();
        let address = t.address;
        let why = if worth.is_some() { 0 } else { 5 };
        self.say(&[&[4, 0x36, 7, why][..], &address].concat());
        if let Some(worth) = worth {
            self.say(&[&[4, 0x18, 23][..], &address, &typist::KEY, &[worth]].concat());
        }
        self.say(&[4, 6, 3, why, 0x80 + at as u8, 0]);
    }

    /// It wants to be let in.
    pub fn call_us(&mut self, at: usize) {
        assert!(!self.typists[at].connected);
        if self.hears {
            let t = &mut self.typists[at];
            t.called = true;
            let ask = [&[4, 4, 10][..], &t.address, &t.class, &[1]].concat();
            self.say(&ask);
        }
    }

    pub fn lose_classic(&mut self, at: usize) {
        self.typists[at].reset();
        self.say(&[4, 5, 4, 0, 0x80 + at as u8, 0, 8]);
    }

    /// Commands for classic devices. False: not one of them.
    fn classic(&mut self, command: u16, with: &[u8]) -> bool {
        let [low, high] = command.to_le_bytes();
        let taken = [4, 0x0F, 4, 0, 1, low, high];
        let by_address = self.typists.iter().position(|t| with.len() >= 6 && t.address == with[..6]);
        let by_handle = (with.len() >= 2).then(|| (with[0] as usize).wrapping_sub(0x80)).filter(|i| *i < self.typists.len());
        let connected = |i: usize, t: &Typist| [&[4, 3, 11, 0, 0x80 + i as u8, 0][..], &t.address, &[1, 0]].concat();
        match (command, by_address, by_handle) {
            (0x0C1A, ..) => self.hears = with[0] & 2 != 0,
            (0x0405, i, _) => {
                assert!(self.looks.is_none() && with.len() == 13);
                self.say(&taken);
                match i.filter(|i| self.typists[*i].visible) {
                    Some(i) => {
                        assert!(!self.typists[i].connected);
                        assert_eq!(with[8..12], [1, 0, 0x34, 0x92]);
                        self.typists[i].connected = true;
                        self.say(&connected(i, &self.typists[i]));
                    }
                    None => self.pages = Some((self.now + 5_120_000, with[..6].try_into().unwrap())),
                }
                return true;
            }
            (0x0409, Some(i), _) => {
                assert!(self.typists[i].called);
                self.say(&taken);
                self.typists[i].connected = true;
                self.say(&connected(i, &self.typists[i]));
                // Already now, before anybody is sure of anything.
                let said = self.typists[i].open();
                self.deliver_classic(i, said);
                return true;
            }
            (0x040A, Some(i), _) => {
                self.typists[i].called = false;
                self.say(&taken);
                return true;
            }
            (0x0411, _, Some(i)) => {
                self.say(&taken);
                if self.typists[i].quirk == Quirk::Collides && self.typists[i].called {
                    self.say(&[4, 6, 3, 0x23, with[0], 0]);
                    self.typists[i].encrypted = true;
                    self.say(&[4, 8, 4, 0, with[0], 0, 1]);
                } else {
                    self.say(&[&[4, 0x17, 6][..], &self.typists[i].address].concat());
                }
                return true;
            }
            (0x040B, Some(i), _) => {
                self.answer(command, 0, &with[..6]);
                let is_right = self.typists[i].bonded && with[6..] == typist::KEY;
                self.say(&[4, 6, 3, if is_right { 0 } else { 5 }, 0x80 + i as u8, 0]);
                return true;
            }
            (0x040C, Some(i), _) => {
                self.answer(command, 0, &with[..6]);
                let ask = if self.typists[i].quirk == Quirk::Old { 0x16 } else { 0x31 };
                self.say(&[&[4, ask, 6][..], &self.typists[i].address].concat());
                return true;
            }
            (0x040D, Some(i), _) => {
                assert!(with[6] == 6 && with.len() == 23);
                self.answer(command, 0, &with[..6]);
                self.typists[i].code = std::str::from_utf8(&with[7..13]).unwrap().parse().ok();
                return true;
            }
            (0x042B, Some(i), _) => {
                self.answer(command, 0, &with[..6]);
                let t = &self.typists[i];
                let (address, has) = (t.address, t.has());
                let has_keys = has == 2 && t.quirk != Quirk::HasKeys;
                self.typists[i].asked = with[8];
                self.say(&[&[4, 0x32, 9][..], &address, &[has, 0, 4]].concat());
                if has_keys && with[6..] == [0, 0, 5] {
                    self.typists[i].code = Some(7_042);
                    self.say(&[&[4, 0x3B, 10][..], &address, &7_042u32.to_le_bytes()].concat());
                } else {
                    self.say(&[&[4, 0x33, 10][..], &address, &[1, 2, 3, 0]].concat());
                }
                return true;
            }
            (0x042C | 0x042D, Some(i), _) => {
                self.answer(command, 0, &with[..6]);
                let t = &self.typists[i];
                let worth = if t.quirk == Quirk::PublicKey { 3 } else { t.worth.unwrap_or(4) };
                let agrees = !(t.quirk == Quirk::WantsNobody || t.quirk == Quirk::WantsPlain && t.asked == 5);
                self.agreed(i, (command == 0x042C && agrees).then_some(worth));
                return true;
            }
            (0x0413, _, Some(i)) => {
                assert!(self.typists[i].bonded);
                self.say(&taken);
                self.typists[i].encrypted = true;
                self.say(&[4, 8, 4, 0, with[0], 0, 1]);
                return true;
            }
            (0x1408, _, Some(i)) => {
                self.answer(command, 0, &[with[0], 0, if self.typists[i].quirk == Quirk::ShortKey { 1 } else { 16 }]);
                return true;
            }
            (0x0406, _, Some(i)) => {
                self.say(&taken);
                self.leaves = Some((self.now + 77_000, i));
                return true;
            }
            _ => return false,
        }
        self.answer(command, 0, &[]);
        true
    }

    fn data(&mut self, head: u16, m: &[u8]) {
        if let Some(at) = (head as usize & 0xFFF).checked_sub(0x80) {
            assert!(m.len() == 4 + u16::from_le_bytes([m[0], m[1]]) as usize);
            if self.typists[at].connected {
                let answers = self.typists[at].hear(u16::from_le_bytes([m[2], m[3]]), &m[4..]);
                self.deliver_classic(at, answers);
                if !self.typists[at].silent {
                    self.say(&[4, 0x13, 5, 1, 0x80 + at as u8, 0, 1, 0]);
                }
            }
            return;
        }
        let pad = (head & 0xFFF) as usize - 0x40;
        assert!(m.len() == 4 + u16::from_le_bytes([m[0], m[1]]) as usize);
        // On its way when it was lost.
        if !self.pads[pad].connected {
            return;
        }
        let central = self.address;
        let answers = self.pads[pad].hear(central, u16::from_le_bytes([m[2], m[3]]), &m[4..]);
        self.deliver(pad, answers);
        self.say(&[4, 0x13, 5, 1, 0x40 + pad as u8, 0, 1, 0]);
    }

    /// Commands for links. False: not one of them.
    fn link(&mut self, command: u16, with: &[u8]) -> bool {
        let [low, high] = command.to_le_bytes();
        let taken = [4, 0x0F, 4, 0, 1, low, high];
        match command {
            0x200C => self.listens = with[0] == 1,
            0x200D => {
                assert!(!self.listens && with.len() == 25);
                self.say(&taken);
                if let Some(i) = self.pads.iter().position(|p| p.other.unwrap_or(p.address) == with[6..12] && p.other.is_some() == (with[5] == 1) && !p.connected && p.calls) {
                    self.say(&[&[4, 0x3E, 19, 1, 0, 0x40 + i as u8, 0, 0, 0], &with[6..12], &[9, 0, 0, 0, 200, 0, 0]].concat());
                    let said = self.pads[i].connect();
                    self.deliver(i, said);
                }
                return true;
            }
            0x2017 => panic!("the real one breaks down over this"),
            0x200E => {
                self.answer(command, 0, &[]);
                self.say(&[&[4, 0x3E, 19, 1, 2][..], &[0; 17]].concat());
                return true;
            }
            0x2025 if self.is_old => {
                self.say(&[4, 0x0F, 4, 1, 1, low, high]);
                return true;
            }
            0x2025 => {
                self.say(&taken);
                self.say(&[&[4, 0x3E, 66, 8, 0][..], &points::OF_CHIP].concat());
                return true;
            }
            0x2026 => {
                assert_eq!(with, points::OF_KEYBOARD);
                self.say(&taken);
                self.say(&[&[4, 0x3E, 34, 9, 0][..], &points::SHARED].concat());
                return true;
            }
            0x2013 => {
                self.say(&taken);
                return true;
            }
            0x2019 => {
                self.say(&taken);
                let pad = with[0] as usize - 0x40;
                if self.pads[pad].breaks > 0 {
                    self.pads[pad].breaks -= 1;
                    (self.pads[pad].connected, self.pads[pad].sends) = (false, false);
                    self.say(&[4, 5, 4, 0, with[0], 0, 0x3E]);
                    return true;
                }
                let said = self.pads[pad].encrypt(&with[12..], &with[2..12]);
                self.say(&[4, 8, 4, if said.is_some() { 0 } else { 6 }, with[0], 0, said.is_some() as u8]);
                self.deliver(pad, said.unwrap_or_default());
                return true;
            }
            0x0406 if with[0] < 0x80 => {
                self.say(&taken);
                self.lose(with[0] as usize - 0x40);
                return true;
            }
            _ => return false,
        }
        self.answer(command, 0, &[]);
        true
    }

    /// The other end has read everything.
    pub fn is_heard(&self) -> bool {
        self.out.is_empty()
    }

    pub fn turn(&mut self) {
        self.now += 100;
        if self.looks.is_some_and(|end| self.now >= end) {
            self.looks = None;
            self.say(&[4, 1, 1, 0]);
        }
        if let Some((_, address)) = self.pages.take_if(|p| self.now >= p.0) {
            self.say(&[&[4, 3, 11, 4, 0, 0][..], &address, &[1, 0]].concat());
        }
        if let Some((_, i)) = self.leaves.take_if(|l| self.now >= l.0)
            && self.typists[i].connected
        {
            self.lose_classic(i);
        }
        if self.listens && self.now.is_multiple_of(20_000) {
            let calls: Vec<_> = self.pads.iter().filter(|p| p.calls && !p.connected).map(Pad::call).collect();
            calls.iter().for_each(|c| self.say(c));
        }
        self.taken = 0;
        self.room = 32;
        while let [2, a, b, c, d, ..] = self.bytes[..]
            && let len = 5 + u16::from_le_bytes([c, d]) as usize
            && self.bytes.len() >= len
        {
            let rest = self.bytes.split_off(len);
            let all = std::mem::replace(&mut self.bytes, rest);
            self.data(u16::from_le_bytes([a, b]), &all[5..]);
        }
        while let [1, low, high, len, ..] = self.bytes[..]
            && self.bytes.len() >= 4 + len as usize
        {
            let rest = self.bytes.split_off(4 + len as usize);
            let all = std::mem::replace(&mut self.bytes, rest);
            self.obey(u16::from_le_bytes([low, high]), &all[4..]);
        }
    }
}

/// Our end of the wire.
#[derive(Clone, Default)]
pub struct Line(pub Rc<RefCell<Chip>>);

impl Wire for Line {
    fn now(&self) -> u64 {
        self.0.borrow().now
    }
    fn receive(&mut self) -> Option<u8> {
        let mut chip = self.0.borrow_mut();
        chip.taken += 1;
        if chip.taken > 32 { None } else { chip.out.pop_front() }
    }
    fn send(&mut self, data: &[u8]) -> usize {
        let mut chip = self.0.borrow_mut();
        let n = data.len().min(chip.room);
        chip.room -= n;
        if chip.is_on && chip.ours == chip.its {
            chip.bytes.extend(&data[..n]);
        }
        n
    }
    fn is_sent(&self) -> bool {
        true
    }
    fn set_speed(&mut self, speed: u32) {
        self.0.borrow_mut().ours = speed;
    }
    fn hold(&mut self, held: bool) {
        self.0.borrow_mut().held = held;
    }
    fn power(&mut self, on: bool) {
        let mut chip = self.0.borrow_mut();
        chip.is_on = on;
        chip.measures = on && !chip.held;
        (chip.its, chip.patched, chip.taking) = (115_200, false, false);
        (chip.looks, chip.pages, chip.hears) = (None, None, false);
        if on {
            // As a line does when it wakes up.
            chip.say(&[0, 0xFF]);
        }
    }
}

/// An LE device's call, as the chip passes it on.
pub fn call_of(address: [u8; 6], kind: u8, random: bool, parts: &[u8]) -> Vec<u8> {
    let body = [&[2, 1, kind, random as u8], &address[..], &[parts.len() as u8], parts, &[0xC8]].concat();
    [&[4, 0x3E, body.len() as u8], &body[..]].concat()
}

/// Runs a flow as the main loop does. It has to end by itself.
pub fn run<T>(line: &Line, flow: impl Future<Output = T>) -> T {
    let mut flow = std::pin::pin!(flow);
    for _ in 0..1_000_000 {
        line.0.borrow_mut().turn();
        if let Poll::Ready(done) = flow.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
            return done;
        }
    }
    panic!("never ends");
}
