//! Nintendo's Pro Controller for the Switch by cable, and what behaves like one (controllers of 8BitDo with their switch at S). It has a report
//! descriptor, but sends nothing before it is spoken to. Messages and reports as Linux's hid-nintendo.c has them.

use crate::{Buttons, Message, Pad, Stick};

pub(crate) const VENDOR: u16 = 0x057E;
const PRO: u16 = 0x2009;
/// Of the Super Nintendo, for the Switch. It has no sticks.
const SNES: u16 = 0x2017;

pub(crate) fn is_known((vendor, product): (u16, u16)) -> bool {
    vendor == VENDOR && matches!(product, PRO | SNES)
}

// Kinds of messages, and what they may ask for
const TO_USB: u8 = 0x80;
const TO_PAD: u8 = 0x01;
const HANDSHAKE: u8 = 2;
const FASTER: u8 = 3;
/// Otherwise it soon looks for its console by radio.
const STAY: u8 = 4;
const SET_REPORTS: u8 = 0x03;
const SET_LIGHTS: u8 = 0x30;
/// No motor turns.
const STILL: [u8; 8] = [0, 1, 0x40, 0x40, 0, 1, 0x40, 0x40];

// Kinds of reports
const FROM_USB: u8 = 0x81;
const ANSWER: u8 = 0x21;
const STATE: u8 = 0x30;
/// With what its reader for cards says.
const STATE_AND_MORE: u8 = 0x31;

/// So long an answer may take, and so often it is asked for before the next step is tried without.
const ANSWER_US: u64 = 200_000;
const TRIES: u8 = 3;

/// What it is told in turn. The last step ends when its state comes; if that never happens, all begins anew.
const STEPS: [u8; 5] = [HANDSHAKE, FASTER, HANDSHAKE, STAY, 0];

#[derive(Clone, Copy, Debug)]
pub(crate) struct Switch {
    has_sticks: bool,
    /// The next of STEPS; behind them: it is started.
    step: usize,
    tries: u8,
    /// Not before this time.
    next: u64,
    /// Counts what it is told, from 0 to 15.
    number: u8,
    /// Whose light it shows.
    light: Option<usize>,
}

impl Switch {
    pub fn new(product: u16) -> Self {
        Self { has_sticks: product != SNES, step: 0, tries: 0, next: 0, number: 0, light: None }
    }

    pub fn report(&mut self, data: &[u8]) -> Option<Pad> {
        match *data {
            [FROM_USB, answered, ..] => {
                if self.step < 3 && answered == STEPS[self.step] {
                    self.go_on();
                }
                None
            }
            // Behind the kind: a counter, the battery.
            [STATE | STATE_AND_MORE | ANSWER, _, _, right, middle, left, ref sticks @ ..] => {
                let &[a, b, c, d, e, f] = sticks.first_chunk()?;
                if data[0] != ANSWER && self.step == STEPS.len() - 1 {
                    self.go_on();
                }
                use Buttons as B;
                let buttons = B::pick(right, [B::X, B::Y, B::A, B::B, B::NONE, B::NONE, B::RIGHT_SHOULDER, B::RIGHT_TRIGGER])
                    | B::pick(middle, [B::BACK, B::START, B::RIGHT_STICK, B::LEFT_STICK, B::GUIDE, B::SHARE, B::NONE, B::NONE])
                    | B::pick(left, [B::DOWN, B::UP, B::RIGHT, B::LEFT, B::NONE, B::NONE, B::LEFT_SHOULDER, B::LEFT_TRIGGER]);
                let sticks = if self.has_sticks { [stick([a, b, c]), stick([d, e, f])] } else { Default::default() };
                let triggers = [B::LEFT_TRIGGER, B::RIGHT_TRIGGER].map(|t| if buttons.has(t) { 255 } else { 0 });
                Some(Pad::new(buttons, sticks[0], sticks[1], triggers))
            }
            _ => None,
        }
    }

    fn go_on(&mut self) {
        (self.step, self.tries, self.next) = (self.step + 1, 0, 0);
    }

    pub fn message(&mut self, player: Option<usize>, now: u64) -> Option<Message> {
        if self.step == STEPS.len() {
            let player = player.filter(|_| self.light != player)?;
            self.light = Some(player);
            return Some(self.tell(SET_LIGHTS, 1 << (player % 4)));
        }
        if now < self.next {
            return None;
        }
        // Nobody answers STAY.
        if self.tries == if STEPS[self.step] == STAY { 1 } else { TRIES } {
            self.go_on();
            self.step %= STEPS.len();
        }
        self.tries += 1;
        self.next = now + ANSWER_US;
        Some(match STEPS[self.step] {
            0 => self.tell(SET_REPORTS, STATE),
            step => Message::new(&[TO_USB, step]),
        })
    }

    fn tell(&mut self, what: u8, value: u8) -> Message {
        let mut data = [0; 12];
        (data[0], data[1]) = (TO_PAD, self.number);
        data[2..10].copy_from_slice(&STILL);
        (data[10], data[11]) = (what, value);
        self.number = (self.number + 1) % 16;
        Message::new(&data)
    }
}

/// Two numbers of 12 bits, up is more. Each controller has its own middle and ends in its memory; these are those that Linux takes without them, and what
/// one is off by is less than the dead zone.
fn stick([a, b, c]: [u8; 3]) -> Stick {
    const MIDDLE: i32 = 2048;
    const WAY: i32 = 1500;
    let scaled = |v: i32| ((v - MIDDLE) * 32767 / WAY).clamp(-32767, 32767) as i16;
    let (x, y) = (a as i32 | (b as i32 & 0xF) << 8, b as i32 >> 4 | (c as i32) << 4);
    Stick { x: scaled(x), y: -scaled(y) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Buttons as B;

    /// In the middle, nothing held.
    const REST: [u8; 13] = [STATE, 7, 0x8E, 0, 0, 0, 0x00, 0x08, 0x80, 0x00, 0x08, 0x80, 0];

    fn sent(pad: &mut Switch, now: u64) -> Option<Vec<u8>> {
        pad.message(Some(0), now).map(|m| m.bytes().to_vec())
    }

    #[test]
    fn starts_step_by_step() {
        let mut p = Switch::new(PRO);
        assert_eq!(sent(&mut p, 5), Some(vec![0x80, 2]));
        assert_eq!(sent(&mut p, 6), None);
        // The answer to another question changes nothing.
        p.report(&[0x81, 3]);
        assert_eq!(sent(&mut p, 7), None);
        for next in [3, 2, 4] {
            p.report(&[0x81, if next == 2 { 3 } else { 2 }, 0]);
            assert_eq!(sent(&mut p, 8), Some(vec![0x80, next]));
            assert_eq!(sent(&mut p, 9), None);
        }
        // Nothing answers this one.
        assert_eq!(sent(&mut p, 8 + ANSWER_US), Some(vec![1, 0, 0, 1, 0x40, 0x40, 0, 1, 0x40, 0x40, 3, 0x30]));
        assert_eq!(p.report(&REST), Some(Pad::default()));
        assert_eq!(sent(&mut p, 9 + ANSWER_US), Some(vec![1, 1, 0, 1, 0x40, 0x40, 0, 1, 0x40, 0x40, 0x30, 1]));
        assert_eq!(sent(&mut p, u64::MAX), None);
        assert_eq!(p.message(Some(1), 0).unwrap().bytes()[10..], [0x30, 2]);
    }

    #[test]
    fn asks_again_and_begins_anew() {
        let mut p = Switch::new(PRO);
        let all: Vec<_> = (0..14).map(|n| sent(&mut p, n * ANSWER_US).unwrap()[1..].to_vec()).collect();
        let usb = |n: usize| all[n] == [[HANDSHAKE], [FASTER], [HANDSHAKE], [STAY]][[0, 0, 0, 1, 1, 1, 2, 2, 2, 3][n]];
        assert!((0..10).all(usb), "{all:?}");
        assert!(all[10..13].iter().all(|m| m.len() == 11) && all[13] == [HANDSHAKE], "{all:?}");
        // One that goes on from before a restart plays at once, and is started all the same.
        assert!(p.report(&REST).is_some());
        assert_eq!(p.step, 0);
    }

    #[test]
    fn buttons_by_their_place() {
        let mut p = Switch::new(PRO);
        // B, the lowest; ZR; plus; home; left and up; L
        let mut data = REST;
        data[3..6].copy_from_slice(&[0x84, 0x12, 0x4A]);
        // Left stick: x 3548, y 548; right: x 0, y 4095
        data[6..12].copy_from_slice(&[0xDC, 0x4D, 0x22, 0x00, 0xF0, 0xFF]);
        let pad = p.report(&data).unwrap();
        assert_eq!(pad.buttons, B::A | B::RIGHT_TRIGGER | B::START | B::GUIDE | B::LEFT | B::UP | B::LEFT_SHOULDER);
        assert_eq!((pad.left, pad.right), (Stick { x: 32767, y: 32767 }, Stick { x: -32767, y: -32767 }));
        assert_eq!(pad.triggers, [0, 255]);
        let pad = Switch::new(SNES).report(&[STATE, 0, 0, 8, 0, 0, 0, 0, 0, 0, 0, 0]).unwrap();
        assert_eq!((pad.buttons, pad.left, pad.right), (B::B, Stick::default(), Stick::default()));
    }

    #[test]
    fn cut_reports_are_none() {
        let mut p = Switch::new(PRO);
        for len in 0..12 {
            assert_eq!(p.report(&REST[..len]), None);
        }
        assert!(p.report(&REST[..12]).is_some());
        for kind in (0..=255).filter(|k| ![STATE, STATE_AND_MORE, ANSWER].contains(k)) {
            assert_eq!(p.report(&[kind; 64]), None);
        }
    }
}
