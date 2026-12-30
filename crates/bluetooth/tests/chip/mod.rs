//! A made-up chip at the other end of the wire.

#![allow(dead_code)]

pub mod pad;

use luneo_beam_bluetooth::Wire;
use pad::Pad;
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
    taking: bool,
    pub got: Vec<(u16, Vec<u8>)>,
    /// Never answers this.
    pub deaf_to: Option<u16>,
    /// Sent as soon as it scans.
    pub around: Vec<Vec<u8>>,
    pub pads: Vec<Pad>,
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
        if self.link(command, with) {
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
                for packet in std::mem::take(&mut self.around) {
                    self.say(&packet);
                }
                return;
            }
            // Nothing to stop.
            0x0402 => return self.answer(command, 0x0C, &[]),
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

    pub fn lose(&mut self, pad: usize) {
        (self.pads[pad].connected, self.pads[pad].sends) = (false, false);
        self.say(&[4, 5, 4, 0, 0x40 + pad as u8, 0, 8]);
    }

    fn data(&mut self, head: u16, m: &[u8]) {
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
            0x2013 => {
                self.say(&taken);
                return true;
            }
            0x2019 => {
                self.say(&taken);
                let pad = with[0] as usize - 0x40;
                let said = self.pads[pad].encrypt(&with[12..], &with[2..12]);
                self.say(&[4, 8, 4, if said.is_some() { 0 } else { 6 }, with[0], 0, said.is_some() as u8]);
                self.deliver(pad, said.unwrap_or_default());
                return true;
            }
            0x0406 => {
                self.say(&taken);
                self.lose(with[0] as usize - 0x40);
                return true;
            }
            _ => return false,
        }
        self.answer(command, 0, &[]);
        true
    }

    pub fn turn(&mut self) {
        self.now += 100;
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
