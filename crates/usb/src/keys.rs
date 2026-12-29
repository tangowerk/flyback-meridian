//! Reports of remotes and keyboards, as keys that go down and up.

use crate::Protocol;
use core::fmt;

/// Usages as the HID tables number them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Keyboard(u8),
    /// Media keys and the like.
    Consumer(u16),
    /// Power and the like: the bit in the report.
    System(u8),
    /// Of the mouse, from 0.
    Button(u8),
    /// What a game controller does in the menu.
    Pad(PadKey),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PadKey {
    Up,
    Down,
    Left,
    Right,
    Ok,
    Back,
    Main,
    /// The next one that is open.
    Next,
}

impl PadKey {
    pub(crate) const ALL: [Self; 8] = [Self::Up, Self::Down, Self::Left, Self::Right, Self::Ok, Self::Back, Self::Main, Self::Next];
}

// Report ids of the first remote. Read from the report descriptor once other devices are to work, too.
const MOUSE: u8 = 1;
const CONSUMER: u8 = 2;
const SYSTEM: u8 = 3;
/// In place of keys, when more are down than the report can hold.
const ROLL_OVER: u8 = 1;
const FIRST_MODIFIER: u8 = 0xE0;

/// Remembers what one endpoint's keys were doing.
#[derive(Clone, Copy, Debug, Default)]
pub struct Decoder {
    keyboard: [u8; 8],
    consumer: u16,
    system: u8,
    buttons: u8,
}

impl Decoder {
    /// Calls `change` for every key that went down (true) or up. False if the report has another meaning, or none that is
    /// known.
    pub fn report(&mut self, protocol: Protocol, data: &[u8], mut change: impl FnMut(Key, bool)) -> bool {
        match (protocol, data) {
            (Protocol::Keyboard, &[modifiers, _, a, b, c, d, e, f, ..]) => {
                let mut new = [modifiers, 0, a, b, c, d, e, f];
                let old = self.keyboard;
                if new[2..].contains(&ROLL_OVER) {
                    return true;
                }
                // A key named twice is down once.
                for at in 3..8 {
                    if new[2..at].contains(&new[at]) {
                        new[at] = 0;
                    }
                }
                self.keyboard = new;
                bits(old[0], modifiers, |bit, down| change(Key::Keyboard(FIRST_MODIFIER + bit), down));
                for &key in old[2..].iter().filter(|&&k| k > ROLL_OVER && !new[2..].contains(&k)) {
                    change(Key::Keyboard(key), false);
                }
                for &key in new[2..].iter().filter(|&&k| k > ROLL_OVER && !old[2..].contains(&k)) {
                    change(Key::Keyboard(key), true);
                }
            }
            (Protocol::Mouse | Protocol::Other, &[CONSUMER, low, high, ..]) => {
                let new = u16::from_le_bytes([low, high]);
                let old = core::mem::replace(&mut self.consumer, new);
                if new != old {
                    for (key, down) in [(old, false), (new, true)] {
                        if key != 0 {
                            change(Key::Consumer(key), down);
                        }
                    }
                }
            }
            (Protocol::Mouse | Protocol::Other, &[SYSTEM, new, ..]) => {
                let old = core::mem::replace(&mut self.system, new);
                bits(old, new, |bit, down| change(Key::System(bit), down));
            }
            (Protocol::Mouse, &[MOUSE, new, _, _, ..]) => {
                let old = core::mem::replace(&mut self.buttons, new);
                bits(old, new, |bit, down| change(Key::Button(bit), down));
            }
            _ => return false,
        }
        true
    }

    /// Lets go of everything, for a device that is gone.
    pub fn release(&mut self, mut change: impl FnMut(Key, bool)) {
        let old = core::mem::take(self);
        bits(old.keyboard[0], 0, |bit, _| change(Key::Keyboard(FIRST_MODIFIER + bit), false));
        for &key in old.keyboard[2..].iter().filter(|&&k| k != 0) {
            change(Key::Keyboard(key), false);
        }
        if old.consumer != 0 {
            change(Key::Consumer(old.consumer), false);
        }
        bits(old.system, 0, |bit, _| change(Key::System(bit), false));
        bits(old.buttons, 0, |bit, _| change(Key::Button(bit), false));
    }
}

fn bits(old: u8, new: u8, mut change: impl FnMut(u8, bool)) {
    for bit in (0..8).filter(|bit| (old ^ new) >> bit & 1 != 0) {
        change(bit, new >> bit & 1 != 0);
    }
}

impl fmt::Display for Key {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let name = match *self {
            Key::Keyboard(usage @ 0x1E..=0x27) => return write!(f, "{}", (usage - 0x1D) % 10),
            Key::Keyboard(0x28) => "enter",
            Key::Keyboard(0x29) => "escape",
            Key::Keyboard(0x2A) => "backspace",
            Key::Keyboard(0x4B) => "page up",
            Key::Keyboard(0x4E) => "page down",
            Key::Keyboard(0x4F) => "right",
            Key::Keyboard(0x50) => "left",
            Key::Keyboard(0x51) => "down",
            Key::Keyboard(0x52) => "up",
            Key::Keyboard(0x58) => "keypad enter",
            Key::Keyboard(0x65) => "menu",
            Key::Keyboard(usage) => return write!(f, "keyboard {usage:#04x}"),
            Key::Consumer(0x41) => "ok",
            Key::Consumer(0xB5) => "next",
            Key::Consumer(0xB6) => "previous",
            Key::Consumer(0xCD) => "play",
            Key::Consumer(0xCF) => "voice",
            Key::Consumer(0xE2) => "mute",
            Key::Consumer(0xE9) => "volume up",
            Key::Consumer(0xEA) => "volume down",
            Key::Consumer(0x223) => "home",
            Key::Consumer(0x224) => "back",
            Key::Consumer(usage) => return write!(f, "consumer {usage:#05x}"),
            Key::System(bit) => return write!(f, "system {bit}"),
            Key::Button(0) => "left button",
            Key::Button(1) => "right button",
            Key::Button(bit) => return write!(f, "button {bit}"),
            Key::Pad(key) => return write!(f, "controller {key:?}"),
        };
        f.write_str(name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Protocol::{Keyboard, Mouse};

    fn feed(decoder: &mut Decoder, protocol: Protocol, data: &[u8]) -> Vec<(String, bool)> {
        let mut out = Vec::new();
        assert!(decoder.report(protocol, data, |key, down| out.push((key.to_string(), down))));
        out
    }

    fn list(keys: &[(&str, bool)]) -> Vec<(String, bool)> {
        keys.iter().map(|&(name, down)| (name.to_string(), down)).collect()
    }

    #[test]
    fn keyboard_keys_go_down_and_up_once() {
        let mut d = Decoder::default();
        assert_eq!(feed(&mut d, Keyboard, &[0, 0, 0x52, 0, 0, 0, 0, 0]), list(&[("up", true)]));
        assert_eq!(feed(&mut d, Keyboard, &[0, 0, 0x52, 0, 0, 0, 0, 0]), []);
        assert_eq!(feed(&mut d, Keyboard, &[0, 0, 0x27, 0x52, 0, 0, 0, 0]), list(&[("0", true)]));
        assert_eq!(feed(&mut d, Keyboard, &[0; 8]), list(&[("0", false), ("up", false)]));
        assert_eq!(feed(&mut d, Keyboard, &[2, 0, 0, 0, 0, 0, 0, 0]), list(&[("keyboard 0xe1", true)]));
    }

    #[test]
    fn six_keys_and_all_modifiers() {
        let mut d = Decoder::default();
        let mut keys = Vec::new();
        assert!(d.report(Keyboard, &[0xFF, 0, 4, 5, 6, 0x1D, 0x64, 0x64], |key, down| keys.push((key, down))));
        let wanted = (0xE0..=0xE7).chain([4, 5, 6, 0x1D, 0x64]);
        assert!(keys.iter().copied().eq(wanted.map(|usage| (Key::Keyboard(usage), true))));
        keys.clear();
        d.report(Keyboard, &[0x02, 0, 5, 0, 0, 0, 0, 0], |key, down| keys.push((key, down)));
        assert_eq!(keys.len(), 7 + 4);
        assert!(keys.iter().all(|k| !k.1));
    }

    #[test]
    fn too_many_keys_change_nothing() {
        let mut d = Decoder::default();
        feed(&mut d, Keyboard, &[0, 0, 0x28, 0, 0, 0, 0, 0]);
        assert_eq!(feed(&mut d, Keyboard, &[0, 0, 1, 1, 1, 1, 1, 1]), []);
        assert_eq!(feed(&mut d, Keyboard, &[0; 8]), list(&[("enter", false)]));
    }

    #[test]
    fn media_keys_and_the_mouse_share_an_endpoint() {
        let mut d = Decoder::default();
        assert_eq!(feed(&mut d, Mouse, &[2, 0x23, 2]), list(&[("home", true)]));
        assert_eq!(feed(&mut d, Mouse, &[2, 0x24, 2]), list(&[("home", false), ("back", true)]));
        assert_eq!(feed(&mut d, Mouse, &[1, 1, 5, 251, 0, 0]), list(&[("left button", true)]));
        assert_eq!(feed(&mut d, Mouse, &[1, 1, 9, 0, 0, 0]), []);
        assert_eq!(feed(&mut d, Mouse, &[2, 0, 0]), list(&[("back", false)]));
        assert_eq!(feed(&mut d, Mouse, &[3, 2]), list(&[("system 1", true)]));
        let mut left = Vec::new();
        d.release(|key, down| left.push((key.to_string(), down)));
        assert_eq!(left, list(&[("system 1", false), ("left button", false)]));
    }

    #[test]
    fn unknown_and_short_reports_are_refused() {
        let mut d = Decoder::default();
        for (protocol, data) in [(Keyboard, &[0u8; 7][..]), (Mouse, &[]), (Mouse, &[2, 1]), (Mouse, &[5, 1, 2, 3, 4])] {
            assert!(!d.report(protocol, data, |_, _| panic!("a key")));
        }
    }
}
