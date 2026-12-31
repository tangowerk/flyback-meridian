//! Devices by radio: whole conversations with the made-up ones of crates/bluetooth, in which some packets are changed, left out or added.

use super::{Input, MB, pieces};
use crate::Target;
use crate::chip::{Line, PATCH, pad::{Pad, Trick, Way}, typist::{Quirk, Typist}};
use luneo_beam_bluetooth::{Bond, Desk, News, Wire, Wish};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::task::{Context, Waker};

pub const ALL: &[Target] = &[Target { name: "bluetooth", seeds, run, longest: 2048, memory: 4 * MB, cases: 150 }];

const OURS: [u8; 6] = [2, 0x11, 0x22, 0x33, 0x44, 0x55];
const PAD: [u8; 6] = [1, 2, 3, 4, 5, 6];
const KEYBOARD: [u8; 6] = [0xA1, 0xA2, 0xA3, 0xA4, 0xA5, 0xA6];

/// Changes what comes through it.
struct Between {
    line: Line,
    /// Of the packet that is on its way.
    bytes: Vec<u8>,
    out: VecDeque<u8>,
    /// Which packet, what happens to it, and with what; the next one at the end.
    changes: Vec<(u16, u8, Vec<u8>)>,
    count: u16,
}

impl Between {
    fn change(&mut self, mut packet: Vec<u8>) {
        self.count += 1;
        let mine = |c: &mut (u16, u8, Vec<u8>)| c.0 == self.count;
        let changes: Vec<_> = self.changes.extract_if(.., mine).collect();
        let head = if packet[0] == 4 { 3 } else { 5 };
        for (_, how, with) in changes {
            let body = packet.len() - head;
            match (how & 7, &with[..]) {
                (0, _) => packet.truncate(head),
                (1, _) => packet.extend(&with),
                (2, [at, with @ ..]) => _ = packet.splice(head + (*at as usize).min(body).., with.iter().copied()),
                // One more, before it.
                (3, _) if with.len() > 1 => {
                    let mut other = with.clone();
                    other[0] = if other[0] & 1 == 0 { 2 } else { 4 };
                    mend(&mut other, true);
                    self.out.extend(other);
                }
                (_, [at, with @ ..]) => packet.iter_mut().skip(1 + *at as usize).zip(with).for_each(|(to, b)| *to = *b),
                _ => {}
            }
            mend(&mut packet, how & 8 == 0);
        }
        self.out.extend(packet);
    }
}

/// The lengths as they have to be. `inner`: that of the message in it, too.
fn mend(packet: &mut Vec<u8>, inner: bool) {
    let head = if packet[0] == 4 { 3 } else { 5 };
    packet.resize(packet.len().max(head), 0);
    if packet[0] == 4 {
        packet.truncate(head + 255);
        packet[2] = (packet.len() - head) as u8;
        return;
    }
    let len = (packet.len() - head) as u16;
    packet[3..5].copy_from_slice(&len.to_le_bytes());
    if inner && len >= 4 && packet[2] & 0x30 == 0x20 && len < 27 {
        packet[5..7].copy_from_slice(&(len - 4).to_le_bytes());
    }
}

impl Wire for Between {
    fn now(&self) -> u64 {
        self.line.now()
    }

    fn receive(&mut self) -> Option<u8> {
        while self.out.is_empty() {
            self.bytes.push(self.line.receive()?);
            let whole = match self.bytes[..] {
                [4, _, len, ..] => 3 + len as usize,
                [2, _, _, low, high, ..] => 5 + u16::from_le_bytes([low, high]) as usize,
                [2 | 4, ..] => continue,
                _ => {
                    self.out.extend(self.bytes.drain(..));
                    break;
                }
            };
            if self.bytes.len() >= whole {
                let packet = std::mem::take(&mut self.bytes);
                self.change(packet);
            }
        }
        self.out.pop_front()
    }

    fn send(&mut self, data: &[u8]) -> usize {
        self.line.send(data)
    }

    fn is_sent(&self) -> bool {
        self.line.is_sent()
    }

    fn set_speed(&mut self, speed: u32) {
        self.line.set_speed(speed);
    }

    fn hold(&mut self, held: bool) {
        self.line.hold(held);
    }

    fn power(&mut self, on: bool) {
        self.line.power(on);
    }
}

const WAYS: [Way; 5] = [Way::Pad, Way::Old, Way::Newer, Way::WantsNoCode, Way::Mouse];
const QUIRKS: [Quirk; 6] = [Quirk::None, Quirk::Old, Quirk::WantsNoCode, Quirk::BeginsSimple, Quirk::Waits, Quirk::Collides];

/// Which device, and then the changes: number of the packet, how, with what.
fn seeds() -> Vec<Vec<u8>> {
    let change = |at: u16, how: u8, with: &[u8]| [&at.to_le_bytes()[..], &[how], &pieces(&[with])].concat();
    let mut all: Vec<_> = (0..WAYS.len() + QUIRKS.len()).map(|i| [&[i as u8, 0][..], &change(20, 4, &[200, 0])].concat()).collect();
    for i in 0..all.len() {
        let mut some = vec![i as u8, 1];
        for at in 0..12 {
            some.extend(change(12 + at * 5, at as u8, &[4, 1, 2, 3, 4]));
        }
        all.push(some);
    }
    // Signals of a channel, questions about attributes, and events, from nowhere.
    let more: [&[u8]; 6] = [&[2, 0x80, 0x20, 0, 0, 0, 0, 1, 0, 2, 9, 4, 0, 0x13, 0, 0x50, 0], &[2, 0x40, 0x20, 0, 0, 0, 0, 4, 0, 0x1B, 31, 0, 1, 2, 3], &[2, 0x40, 0x20, 0, 0, 0, 0, 6, 0, 0x0B, 1],
        &[4, 0x3E, 0, 2, 1, 0, 0, 9, 9, 9, 9, 9, 9, 3, 2, 1, 6, 0xC0], &[4, 5, 0, 0, 0x40, 0, 8], &[4, 0x31, 0, 0xA1, 0xA2, 0xA3, 0xA4, 0xA5, 0xA6]];
    for what in [0, 5] {
        let changes: Vec<u8> = more.iter().enumerate().flat_map(|(i, m)| change(15 + i as u16 * 6, 3, m)).collect();
        all.push([&[what, 0][..], &changes].concat());
        all.push([&[what, 2][..], &changes].concat());
    }
    all
}

fn run(data: &[u8]) {
    // The made-up devices only know what is right, and end the test themselves if they hear something else.
    let done = std::panic::catch_unwind(|| _ = talk(data));
    if let Err(why) = done
        && !crate::was_in("tests/chip/")
    {
        std::panic::resume_unwind(why);
    }
}

/// How many reports came.
fn talk(data: &[u8]) -> u32 {
    let mut input = Input(data);
    let (what, how) = (input.byte() as usize % (WAYS.len() + QUIRKS.len()), input.byte());
    let mut changes = Vec::new();
    while !input.is_empty() && changes.len() < 64 {
        changes.push((input.word() % 512, input.byte(), input.piece().to_vec()));
    }
    let (line, desk) = (Line::default(), Rc::<RefCell<Desk>>::default());
    match WAYS.get(what) {
        Some(way) => line.0.borrow_mut().pads = vec![Pad { address: PAD, calls: true, trick: Trick::None, way: *way, ..Pad::default() }],
        None => line.0.borrow_mut().typists = vec![Typist { address: KEYBOARD, class: [0x40, 0x25, 0], visible: true, quirk: QUIRKS[what - WAYS.len()], ..Typist::default() }],
    }
    let wire = Between { line: line.clone(), bytes: Vec::new(), out: VecDeque::new(), changes, count: 0 };
    let mut flow = luneo_beam_bluetooth::run(Box::new(wire), PATCH.to_vec(), OURS, desk.clone());
    // Without anybody who wants it, nothing may be let in.
    let is_asked = how & 2 == 0;
    let (mut quiet, mut paired, mut code, mut heard) = (0, false, None, 0);
    for turn in 0..60_000 {
        line.0.borrow_mut().turn();
        assert!(flow.as_mut().poll(&mut Context::from_waker(Waker::noop())).is_pending());
        quiet += 1;
        let waits = {
            let chip = line.0.borrow();
            chip.pads.iter().any(|p| p.held.is_some()) || chip.typists.iter().any(|t| t.code.is_some())
        };
        if let Some(code) = code.take_if(|_| waits) {
            if line.0.borrow().typists.is_empty() { line.0.borrow_mut().enter_on(0, code) } else { line.0.borrow_mut().enter(0, code) }
        }
        let news = desk.borrow_mut().take_news();
        if turn == 9000 && is_asked && !desk.borrow().found.is_empty() {
            desk.borrow_mut().wish = Some(Wish::Pair(0));
        }
        let Some(news) = news else {
            // Longer than any wait for an answer.
            if quiet > 25_000 {
                break;
            }
            continue;
        };
        quiet = 0;
        match news {
            News::Ready(_) if is_asked => desk.borrow_mut().wish = Some(Wish::Look(1)),
            News::Code(Some(shown)) if how & 1 == 0 => code = Some(shown),
            News::Bonds => {
                paired = true;
                let lines: Vec<String> = desk.borrow().bonds.iter().map(Bond::write).collect();
                assert!(lines.iter().all(|l| Bond::read(l).is_some()), "{lines:?}");
            }
            News::Opened { link, .. } => {
                assert!(paired && is_asked, "nobody has let it in");
                let mut chip = line.0.borrow_mut();
                if chip.typists.is_empty() {
                    desk.borrow_mut().messages.push((link, 35, vec![1; 8]));
                    chip.press(0, &[1, 2, 3]);
                } else {
                    chip.press_keys(0, &[4, 5]);
                }
            }
            News::Report { .. } if how & 4 == 0 => heard += 1,
            News::Report { .. } => {
                let is_pad = line.0.borrow().typists.is_empty();
                if is_pad { line.0.borrow_mut().lose(0) } else { line.0.borrow_mut().lose_classic(0) }
            }
            _ => {}
        }
    }
    assert!(desk.borrow().bonds.len() < 40 && desk.borrow().found.len() < 200);
    heard
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_examples_come_far() {
        crate::listen();
        for (i, s) in seeds().iter().take(WAYS.len() + QUIRKS.len()).enumerate() {
            // Those that want no code or wait for us may type nothing.
            assert!(talk(s) > 0 || matches!(i, 3 | 7 | 8), "{i}");
        }
    }
}
