//! Digits of our own, for a keyboard whose chip says that it has no keys, only a screen or nothing: then the two chips agree on a key without asking anybody, and only what is typed
//! afterwards shows that this is the keyboard that the person has in hand. Somebody who sits in between just then and passes everything on isn't noticed.

use alloc::vec::Vec;
use luneo_beam_usb::{Decoder, Key};

const ENTER: [u8; 2] = [0x28, 0x58];
const BACKSPACE: u8 = 0x2A;
/// From 1 on, 0 is the last one: above the letters, and at the side.
const DIGITS: [u8; 2] = [0x1E, 0x59];
const COUNT: usize = 6;

pub struct Typed {
    decoder: Decoder,
    code: [u8; COUNT],
    typed: Vec<u8>,
    /// Keys that are down.
    down: u32,
    is_right: bool,
    /// Reports, and how many of them nobody understood.
    pub reports: [u32; 2],
}

impl Typed {
    /// `None`: it can't write, whatever it calls itself.
    pub fn new(description: &[u8], code: u32) -> Option<Self> {
        let decoder = Decoder::described(description, true).filter(Decoder::is_keyboard)?;
        let code = core::array::from_fn(|i| (code / 10u32.pow((COUNT - 1 - i) as u32) % 10) as u8);
        Some(Self { decoder, code, typed: Vec::new(), down: 0, is_right: false, reports: [0; 2] })
    }

    /// Whether these were the digits, once it is known: wrong ones at Enter, the right ones when everything is let go again, so that no key is still down when they begin to count.
    pub fn report(&mut self, data: &[u8]) -> Option<bool> {
        let mut changes = Vec::new();
        let is_known = self.decoder.report(data, |key, down| changes.push((key, down))).is_some();
        self.reports[0] += 1;
        self.reports[1] += !is_known as u32;
        for (key, down) in changes {
            let Key::Keyboard(key) = key else { continue };
            if !down {
                self.down = self.down.saturating_sub(1);
                continue;
            }
            self.down += 1;
            // There is one try.
            if self.is_right {
                continue;
            } else if ENTER.contains(&key) && !self.typed.is_empty() {
                self.is_right = self.typed == self.code;
                if !self.is_right {
                    return Some(false);
                }
            } else if key == BACKSPACE {
                self.typed.pop();
            } else if let Some(digit) = DIGITS.iter().find_map(|first| key.checked_sub(*first).filter(|d| *d < 10))
                && self.typed.len() <= COUNT
            {
                self.typed.push((digit + 1) % 10);
            }
        }
        (self.is_right && self.down == 0).then_some(true)
    }
}
