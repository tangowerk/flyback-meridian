//! Reports of remotes and keyboards, as keys that go down and up.

use crate::Protocol;
use crate::described::{Down, LISTED, Moved, Reports};
use alloc::{boxed::Box, vec::Vec};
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
    /// A page or a menu further on, or back.
    PageUp,
    PageDown,
    /// Marks something, in a list where that can be done: X.
    Mark,
    /// What else there is: Y.
    More,
}

impl PadKey {
    pub(crate) const ALL: [Self; 12] = [Self::Up, Self::Down, Self::Left, Self::Right, Self::Ok, Self::Back, Self::Main, Self::Next, Self::PageUp, Self::PageDown, Self::Mark, Self::More];
}

/// In place of keys, when more are down than the report can hold.
const ROLL_OVER: u8 = 1;
const FIRST_MODIFIER: u8 = 0xE0;
const LAST_MODIFIER: u8 = 0xE7;

/// Remembers what one endpoint's keys were doing.
#[derive(Clone, Debug)]
pub struct Decoder {
    /// `None`: the simple reports of a keyboard.
    reports: Option<Box<Reports>>,
    keyboard: [u8; 8],
    /// Of a keyboard that is understood by its description, for each group of its fields.
    described: Vec<Down>,
    listed: [u16; LISTED],
    media: u32,
    system: u8,
    buttons: u8,
    /// Keys that were held before the first report, which have been told already.
    early: [u8; 6],
    /// There was a report.
    heard: bool,
}

impl Decoder {
    /// `descriptor`: that of the interface's reports, empty if it doesn't give one. Of a keyboard only the simple reports are understood.
    pub fn new(protocol: Protocol, descriptor: &[u8]) -> Self {
        Self::with((protocol != Protocol::Keyboard).then(|| Box::new(Reports::new(descriptor, false))))
    }

    /// One by radio, which has no simple reports, or only on demand: a keyboard, a mouse, or both. `types`: whether it may write. `None`: nothing in it is known.
    pub fn described(descriptor: &[u8], types: bool) -> Option<Self> {
        let reports = Reports::new(descriptor, types);
        (!descriptor.is_empty() && reports.is_of_use()).then(|| Self::with(Some(Box::new(reports))))
    }

    fn with(reports: Option<Box<Reports>>) -> Self {
        Self { reports, keyboard: [0; 8], described: Vec::new(), listed: [0; LISTED], media: 0, system: 0, buttons: 0, early: [0; 6], heard: false }
    }

    pub fn is_mouse(&self) -> bool {
        self.reports.as_ref().is_some_and(|r| r.is_mouse())
    }

    pub fn is_keyboard(&self) -> bool {
        self.reports.as_ref().is_none_or(|r| r.is_keyboard())
    }

    /// Bytes to ask for at once: a packet, or as many whole ones as the longest report needs.
    pub fn transfer_len(&self, max_packet: u16) -> usize {
        let packet = max_packet as usize;
        crate::reader::whole_packets(self.reports.as_ref().map_or(packet, |r| r.len()), packet)
    }

    /// Calls `change` for every key that went down (true) or up. `None` if the report has another meaning, or none that is
    /// known, otherwise how far the mouse went.
    pub fn report(&mut self, data: &[u8], mut change: impl FnMut(Key, bool)) -> Option<Moved> {
        let Some(reports) = &self.reports else { return self.typed(data, change).then(Moved::default) };
        let old = all(&self.described);
        let types = reports.typed(data, &mut self.described);
        // It has just left the simple ones: this says anew what is down.
        if types && self.keyboard != [0; 8] {
            let simple = core::mem::take(&mut self.keyboard);
            bits(simple[0], 0, |bit, _| change(Key::Keyboard(FIRST_MODIFIER + bit), false));
            simple[2..].iter().filter(|k| **k != 0).for_each(|k| change(Key::Keyboard(*k), false));
        }
        tell(old, all(&self.described), &mut change);
        let Some(said) = reports.read(data) else {
            // By radio a keyboard may still be at the simple ones, which always have this number and length.
            return match data {
                [1, simple @ ..] if simple.len() == 8 && !types && reports.is_keyboard() => self.typed(simple, change).then(Moved::default),
                _ => types.then(Moved::default),
            };
        };
        if let Some(new) = said.listed {
            let old = core::mem::replace(&mut self.listed, new);
            for (all, others, down) in [(old, new, false), (new, old, true)] {
                for (i, &key) in all.iter().enumerate().filter(|(_, k)| **k != 0 && !others.contains(k)) {
                    // A key named twice is down once.
                    if !all[..i].contains(&key) {
                        change(Key::Consumer(key), down);
                    }
                }
            }
        }
        if let Some((down, about)) = said.media {
            let old = self.media;
            self.media = old & !about | down;
            for bit in (0..32).filter(|bit| (old ^ self.media) >> bit & 1 != 0) {
                change(Key::Consumer(reports.media(bit)), self.media >> bit & 1 != 0);
            }
        }
        for (kept, said, key) in [(&mut self.system, said.system, Key::System as fn(u8) -> Key), (&mut self.buttons, said.buttons, Key::Button)] {
            if let Some((down, about)) = said {
                let new = *kept & !about | down;
                bits(core::mem::replace(kept, new), new, |bit, down| change(key(bit), down));
            }
        }
        Some(said.moved.unwrap_or_default())
    }

    /// What a keyboard answers when it is asked for its state, for keys that went down before anybody listened. They are pressed and let go at
    /// once: not every keyboard says later that they went up. After a report of its own this is old news.
    pub fn held(&mut self, data: &[u8], mut change: impl FnMut(Key, bool)) {
        let &[modifiers, _, a, b, c, d, e, f, ..] = data else { return };
        let keys = [a, b, c, d, e, f];
        // Up to 3 these aren't keys, and from 0xE0 on they are modifiers, which have their bits.
        if self.heard || self.reports.is_some() || keys.iter().any(|k| matches!(k, 1..=3 | FIRST_MODIFIER..)) {
            return;
        }
        self.early = keys;
        bits(0, modifiers, |bit, _| [true, false].into_iter().for_each(|down| change(Key::Keyboard(FIRST_MODIFIER + bit), down)));
        for (i, &key) in keys.iter().enumerate().filter(|(_, k)| **k != 0) {
            if !keys[..i].contains(&key) {
                [true, false].into_iter().for_each(|down| change(Key::Keyboard(key), down));
            }
        }
    }

    fn typed(&mut self, data: &[u8], mut change: impl FnMut(Key, bool)) -> bool {
        let &[modifiers, _, a, b, c, d, e, f, ..] = data else { return false };
        let mut new = [modifiers, 0, a, b, c, d, e, f];
        let old = self.keyboard;
        self.heard = true;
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
        // Told already, and still the same press.
        let early = core::mem::take(&mut self.early);
        for &key in new[2..].iter().filter(|&&k| k > ROLL_OVER && !old[2..].contains(&k) && !early.contains(&k)) {
            change(Key::Keyboard(key), true);
        }
        true
    }

    /// Lets go of everything, for a device that is gone.
    pub fn release(&mut self, mut change: impl FnMut(Key, bool)) {
        bits(self.keyboard[0], 0, |bit, _| change(Key::Keyboard(FIRST_MODIFIER + bit), false));
        for &key in self.keyboard[2..].iter().filter(|&&k| k != 0) {
            change(Key::Keyboard(key), false);
        }
        tell(all(&core::mem::take(&mut self.described)), Down::default(), &mut change);
        for &key in self.listed.iter().filter(|k| **k != 0) {
            change(Key::Consumer(key), false);
        }
        if let Some(reports) = &self.reports {
            (0..32).filter(|bit| self.media >> bit & 1 != 0).for_each(|bit| change(Key::Consumer(reports.media(bit)), false));
        }
        bits(self.system, 0, |bit, _| change(Key::System(bit), false));
        bits(self.buttons, 0, |bit, _| change(Key::Button(bit), false));
        (self.keyboard, self.listed, self.media, self.system, self.buttons) = Default::default();
    }
}

fn all(groups: &[Down]) -> Down {
    groups.iter().fold(Down::default(), |all, group| core::array::from_fn(|i| all[i] | group[i]))
}

/// First the modifiers, for the letters that go down with them; and what goes up before what goes down.
fn tell(old: Down, new: Down, change: &mut impl FnMut(Key, bool)) {
    if old == new {
        return;
    }
    let has = |all: &Down, usage: u8| all[usage as usize / 32] >> (usage % 32) & 1 != 0;
    for (usages, down) in [(FIRST_MODIFIER..=LAST_MODIFIER, false), (FIRST_MODIFIER..=LAST_MODIFIER, true), (4..=FIRST_MODIFIER - 1, false), (4..=FIRST_MODIFIER - 1, true)] {
        for usage in usages.filter(|u| has(&new, *u) == down && has(&old, *u) != down) {
            change(Key::Keyboard(usage), down);
        }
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
            Key::Button(2) => "middle button",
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

    fn feed(decoder: &mut Decoder, data: &[u8]) -> Vec<(String, bool)> {
        let mut out = Vec::new();
        assert!(decoder.report(data, |key, down| out.push((key.to_string(), down))).is_some(), "{data:?}");
        out
    }

    fn keyboard() -> Decoder {
        Decoder::new(Keyboard, &[])
    }

    fn list(keys: &[(&str, bool)]) -> Vec<(String, bool)> {
        keys.iter().map(|&(name, down)| (name.to_string(), down)).collect()
    }

    #[test]
    fn keyboard_keys_go_down_and_up_once() {
        let mut d = keyboard();
        assert_eq!(feed(&mut d, &[0, 0, 0x52, 0, 0, 0, 0, 0]), list(&[("up", true)]));
        assert_eq!(feed(&mut d, &[0, 0, 0x52, 0, 0, 0, 0, 0]), []);
        assert_eq!(feed(&mut d, &[0, 0, 0x27, 0x52, 0, 0, 0, 0]), list(&[("0", true)]));
        assert_eq!(feed(&mut d, &[0; 8]), list(&[("0", false), ("up", false)]));
        assert_eq!(feed(&mut d, &[2, 0, 0, 0, 0, 0, 0, 0]), list(&[("keyboard 0xe1", true)]));
    }

    #[test]
    fn six_keys_and_all_modifiers() {
        let mut d = keyboard();
        let mut keys = Vec::new();
        assert!(d.report(&[0xFF, 0, 4, 5, 6, 0x1D, 0x64, 0x64], |key, down| keys.push((key, down))).is_some());
        let wanted = (0xE0..=0xE7).chain([4, 5, 6, 0x1D, 0x64]);
        assert!(keys.iter().copied().eq(wanted.map(|usage| (Key::Keyboard(usage), true))));
        keys.clear();
        d.report(&[0x02, 0, 5, 0, 0, 0, 0, 0], |key, down| keys.push((key, down)));
        assert_eq!(keys.len(), 7 + 4);
        assert!(keys.iter().all(|k| !k.1));
    }

    #[test]
    fn a_key_held_from_the_start_counts_once() {
        let ask = |d: &mut Decoder, data: &[u8]| {
            let mut out = Vec::new();
            d.held(data, |key, down| out.push((key.to_string(), down)));
            out
        };
        // Never stuck, whatever comes later.
        let mut d = keyboard();
        assert_eq!(ask(&mut d, &[2, 0, 0x28, 0x28, 0, 0, 0, 0]), list(&[("keyboard 0xe1", true), ("keyboard 0xe1", false), ("enter", true), ("enter", false)]));
        // It says so itself, too: no second press.
        assert_eq!(feed(&mut d, &[0, 0, 0x28, 0x52, 0, 0, 0, 0]), list(&[("up", true)]));
        assert_eq!(feed(&mut d, &[0; 8]), list(&[("enter", false), ("up", false)]));
        assert_eq!(feed(&mut d, &[0, 0, 0x28, 0, 0, 0, 0, 0]), list(&[("enter", true)]));
        // The answer was late.
        assert_eq!(ask(&mut d, &[0, 0, 0x52, 0, 0, 0, 0, 0]), []);
        // Let go, and pressed again.
        let mut d = keyboard();
        ask(&mut d, &[0, 0, 0x28, 0, 0, 0, 0, 0]);
        assert_eq!(feed(&mut d, &[0; 8]), []);
        assert_eq!(feed(&mut d, &[0, 0, 0x28, 0, 0, 0, 0, 0]), list(&[("enter", true)]));
        // Nothing, nonsense, and too little.
        for data in [&[0; 8][..], &[0, 0, 1, 1, 1, 1, 1, 1], &[0xFF; 8], &[0, 0, 4], &[]] {
            assert_eq!(ask(&mut keyboard(), data), [], "{data:?}");
        }
    }

    #[test]
    fn too_many_keys_change_nothing() {
        let mut d = keyboard();
        feed(&mut d, &[0, 0, 0x28, 0, 0, 0, 0, 0]);
        assert_eq!(feed(&mut d, &[0, 0, 1, 1, 1, 1, 1, 1]), []);
        assert_eq!(feed(&mut d, &[0; 8]), list(&[("enter", false)]));
    }

    /// The interface for mice and media keys of a Logitech Unifying receiver.
    const UNIFYING: [u8; 148] = [
        0x05, 1, 0x09, 2, 0xA1, 1, 0x85, 2, 0x09, 1, 0xA1, 0, 0x05, 9, 0x19, 1, 0x29, 0x10, 0x15, 0, 0x25, 1, 0x95, 0x10, 0x75, 1, 0x81, 2, //
        0x05, 1, 0x16, 0x01, 0xF8, 0x26, 0xFF, 7, 0x75, 12, 0x95, 2, 0x09, 0x30, 0x09, 0x31, 0x81, 6, 0x15, 0x81, 0x25, 0x7F, 0x75, 8, 0x95, 1, 0x09, 0x38, 0x81, 6, //
        0x05, 0x0C, 0x0A, 0x38, 2, 0x95, 1, 0x81, 6, 0xC0, 0xC0, //
        0x05, 0x0C, 0x09, 1, 0xA1, 1, 0x85, 3, 0x75, 16, 0x95, 2, 0x15, 1, 0x26, 0xFF, 2, 0x19, 1, 0x2A, 0xFF, 2, 0x81, 0, 0xC0, //
        0x05, 1, 0x09, 0x80, 0xA1, 1, 0x85, 4, 0x75, 2, 0x95, 1, 0x15, 1, 0x25, 3, 0x09, 0x82, 0x09, 0x81, 0x09, 0x83, 0x81, 0x60, 0x75, 6, 0x81, 3, 0xC0, //
        0x06, 0xBC, 0xFF, 0x09, 0x88, 0xA1, 1, 0x85, 8, 0x19, 1, 0x29, 0xFF, 0x15, 1, 0x26, 0xFF, 0, 0x75, 8, 0x95, 1, 0x81, 0, 0xC0,
    ];

    /// As gaming mice have it: 16 bits for each axis, without an id, and media keys as bits behind an id of their own in others.
    const GAMING: &[u8] = &[
        0x05, 1, 0x09, 2, 0xA1, 1, 0x09, 1, 0xA1, 0, 0x05, 9, 0x19, 1, 0x29, 5, 0x15, 0, 0x25, 1, 0x95, 5, 0x75, 1, 0x81, 2, 0x95, 1, 0x75, 3, 0x81, 1, //
        0x05, 1, 0x09, 0x38, 0x15, 0x81, 0x25, 0x7F, 0x75, 8, 0x95, 1, 0x81, 6, 0x09, 0x30, 0x09, 0x31, 0x16, 0, 0x80, 0x26, 0xFF, 0x7F, 0x75, 16, 0x95, 2, 0x81, 6, 0xC0, 0xC0,
    ];

    fn moved(d: &mut Decoder, data: &[u8]) -> (i16, i16, i16) {
        let m = d.report(data, |_, _| ()).unwrap();
        (m.x, m.y, m.wheel)
    }

    #[test]
    fn a_mouse_of_the_boot_protocol() {
        let mut d = Decoder::new(Mouse, crate::BOOT_MOUSE);
        assert!(d.is_mouse() && d.transfer_len(8) == 8);
        assert_eq!(moved(&mut d, &[0, 5, 0xFB, 1]), (5, -5, 1));
        // Many have no wheel in it.
        assert_eq!(moved(&mut d, &[0, 0x81, 0x7F]), (-127, 127, 0));
        assert_eq!(feed(&mut d, &[3, 0, 0]), list(&[("left button", true), ("right button", true)]));
        assert_eq!(feed(&mut d, &[4, 0, 0, 0]), list(&[("left button", false), ("right button", false), ("middle button", true)]));
    }

    #[test]
    fn a_receiver_with_mouse_and_media_keys() {
        let mut d = Decoder::new(Mouse, &UNIFYING);
        assert!(d.is_mouse());
        assert_eq!(d.transfer_len(8), 8);
        // x -3 and y 2 in 12 bits each
        assert_eq!(moved(&mut d, &[2, 0, 0, 0xFD, 0x2F, 0, 0xFF, 0]), (-3, 2, -1));
        assert_eq!(moved(&mut d, &[2, 0, 0, 0x01, 0xF8, 0x7F, 0, 1]), (-2047, 2047, 0));
        assert_eq!(feed(&mut d, &[2, 2, 0, 0, 0, 0, 0, 0]), list(&[("right button", true)]));
        assert_eq!(feed(&mut d, &[3, 0xE9, 0, 0xCD, 0]), list(&[("volume up", true), ("play", true)]));
        assert_eq!(feed(&mut d, &[3, 0xCD, 0, 0, 0]), list(&[("volume up", false)]));
        // The first of its list is "sleep".
        assert_eq!(feed(&mut d, &[4, 1]), list(&[("system 1", true)]));
        assert!(d.report(&[0x11, 1, 2, 3], |_, _| panic!("a key")).is_none());
        let mut left = Vec::new();
        d.release(|key, down| left.push((key.to_string(), down)));
        assert_eq!(left, list(&[("play", false), ("system 1", false), ("right button", false)]));
    }

    #[test]
    fn a_mouse_with_wide_axes() {
        let mut d = Decoder::new(Mouse, GAMING);
        assert_eq!(moved(&mut d, &[0, 1, 0x2C, 1, 0xD4, 0xFE]), (300, -300, 1));
        assert_eq!(feed(&mut d, &[0x18, 0, 0, 0, 0, 0]), list(&[("button 3", true), ("button 4", true)]));
        assert_eq!(moved(&mut d, &[0, 0, 0, 0x80, 0xFF, 0x7F]), (-0x7FFF, 0x7FFF, 0));
    }

    #[test]
    fn media_keys_as_bits_and_as_a_short_list() {
        // Volume as bits that some call relative; then a list of keys that don't follow each other.
        let mut d = Decoder::new(Protocol::Other, &[
            0x05, 0x0C, 0x09, 1, 0xA1, 1, 0x85, 1, 0x15, 0, 0x25, 1, 0x75, 1, 0x95, 2, 0x09, 0xE9, 0x09, 0xEA, 0x81, 6, 0x95, 1, 0x75, 6, 0x81, 1, //
            0x85, 2, 0x15, 1, 0x25, 3, 0x75, 8, 0x95, 1, 0x09, 0xCD, 0x0A, 0x24, 2, 0x09, 0xE2, 0x81, 0, 0xC0,
        ]);
        assert!(!d.is_mouse());
        assert_eq!(feed(&mut d, &[1, 2]), list(&[("volume down", true)]));
        assert_eq!(feed(&mut d, &[1, 0]), list(&[("volume down", false)]));
        assert_eq!(feed(&mut d, &[2, 2]), list(&[("back", true)]));
        assert_eq!(feed(&mut d, &[2, 9]), list(&[("back", false)]));
    }

    #[test]
    fn media_keys_and_the_mouse_share_an_endpoint() {
        // A remote that doesn't give its descriptor.
        let mut d = Decoder::new(Mouse, &[]);
        assert_eq!(feed(&mut d, &[2, 0x23, 2]), list(&[("home", true)]));
        assert_eq!(feed(&mut d, &[2, 0x24, 2]), list(&[("home", false), ("back", true)]));
        assert_eq!(feed(&mut d, &[1, 1, 5, 251, 0, 0]), list(&[("left button", true)]));
        assert_eq!(moved(&mut d, &[1, 1, 9, 251, 1, 0]), (9, -5, 1));
        assert_eq!(feed(&mut d, &[2, 0, 0]), list(&[("back", false)]));
        assert_eq!(feed(&mut d, &[3, 2]), list(&[("system 1", true)]));
        let mut left = Vec::new();
        d.release(|key, down| left.push((key.to_string(), down)));
        assert_eq!(left, list(&[("system 1", false), ("left button", false)]));
    }

    /// As ZMK has it, with a bit for each key; then media keys, and a mouse: `0x85, ID` in front of each.
    const WITH_BITS: &[u8] = &[
        0x05, 1, 0x09, 6, 0xA1, 1, 0x85, 1, 0x05, 7, 0x19, 0xE0, 0x29, 0xE7, 0x15, 0, 0x25, 1, 0x75, 1, 0x95, 8, 0x81, 2, 0x05, 7, 0x75, 8, 0x95, 1, 0x81, 3, //
        0x05, 7, 0x15, 0, 0x25, 1, 0x19, 0, 0x29, 0x67, 0x75, 1, 0x95, 0x68, 0x81, 2, 0xC0, //
        0x05, 0x0C, 0x09, 1, 0xA1, 1, 0x85, 2, 0x05, 0x0C, 0x15, 0, 0x26, 0xFF, 0x0F, 0x19, 0, 0x2A, 0xFF, 0x0F, 0x75, 16, 0x95, 6, 0x81, 0, 0xC0, //
        0x05, 1, 0x09, 2, 0xA1, 1, 0x85, 3, 0x05, 9, 0x19, 1, 0x29, 5, 0x15, 0, 0x25, 1, 0x75, 1, 0x95, 5, 0x81, 2, 0x75, 3, 0x95, 1, 0x81, 3, //
        0x05, 1, 0x09, 0x30, 0x09, 0x31, 0x16, 0, 0x80, 0x26, 0xFF, 0x7F, 0x75, 16, 0x95, 2, 0x81, 6, 0xC0,
    ];

    /// The usual list of six, with lights, behind an id: most keyboards by radio, Apple's among them, whose list goes on to 255.
    const WITH_A_LIST: &[u8] = &[
        0x05, 1, 0x09, 6, 0xA1, 1, 0x85, 1, 0x05, 7, 0x19, 0xE0, 0x29, 0xE7, 0x15, 0, 0x25, 1, 0x75, 1, 0x95, 8, 0x81, 2, 0x95, 1, 0x75, 8, 0x81, 1, //
        0x95, 5, 0x75, 1, 0x05, 8, 0x19, 1, 0x29, 5, 0x91, 2, 0x95, 1, 0x75, 3, 0x91, 1, //
        0x95, 6, 0x75, 8, 0x15, 0, 0x26, 0xFF, 0, 0x05, 7, 0x19, 0, 0x29, 0xFF, 0x81, 0, 0xC0,
    ];

    #[test]
    fn a_keyboard_with_a_bit_for_each_key() {
        let mut d = Decoder::described(WITH_BITS, true).unwrap();
        assert!(d.is_keyboard() && d.is_mouse());
        // Shift and a, then b in place of a.
        assert_eq!(feed(&mut d, &[1, 2, 0, 0x10, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]), list(&[("keyboard 0xe1", true), ("keyboard 0x04", true)]));
        assert_eq!(feed(&mut d, &[1, 2, 0, 0x20, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]), list(&[("keyboard 0x04", false), ("keyboard 0x05", true)]));
        assert_eq!(moved(&mut d, &[3, 0, 5, 0, 0xFF, 0xFF]), (5, -1, 0));
        assert_eq!(feed(&mut d, &[2, 0xE9, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]), list(&[("volume up", true)]));
        // Cut off, and one that isn't there: what is held stays.
        assert_eq!(feed(&mut d, &[1, 0, 0]), list(&[("keyboard 0xe1", false)]));
        assert!(d.report(&[9, 1, 2], |_, _| panic!("a key")).is_none() && d.report(&[], |_, _| panic!("a key")).is_none());
        let mut left = Vec::new();
        d.release(|key, down| left.push((key.to_string(), down)));
        assert_eq!(left, list(&[("keyboard 0x05", false), ("volume up", false)]));
        assert_eq!(feed(&mut d, &[1, 0, 0, 0x20, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]), list(&[("keyboard 0x05", true)]));
    }

    #[test]
    fn a_keyboard_with_a_list() {
        let mut d = Decoder::described(WITH_A_LIST, true).unwrap();
        assert!(d.is_keyboard() && !d.is_mouse());
        assert_eq!(feed(&mut d, &[1, 0x40, 0, 0x14, 0, 0, 0, 0, 0]), list(&[("keyboard 0xe6", true), ("keyboard 0x14", true)]));
        // Too many: nothing changes but the modifiers.
        assert_eq!(feed(&mut d, &[1, 0, 0, 1, 1, 1, 1, 1, 1]), list(&[("keyboard 0xe6", false)]));
        assert_eq!(feed(&mut d, &[1, 0, 0, 0x14, 0x14, 0x28, 0, 0xFF, 0]), list(&[("enter", true)]));
        assert_eq!(feed(&mut d, &[1, 0, 0, 0, 0, 0, 0, 0, 0]), list(&[("keyboard 0x14", false), ("enter", false)]));
    }

    #[test]
    fn who_may_not_write_does_not() {
        // The mouse and the media keys of it remain; of the other nothing.
        let mut d = Decoder::described(WITH_BITS, false).unwrap();
        assert!(!d.is_keyboard() && d.is_mouse());
        assert!(d.report(&[1, 2, 0, 0x10, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0], |_, _| panic!("a key")).is_none());
        assert!(Decoder::described(WITH_A_LIST, false).is_none() && Decoder::described(&[], true).is_none() && Decoder::described(&[1, 2, 3], true).is_none());
    }

    #[test]
    fn unknown_and_short_reports_are_refused() {
        for (protocol, data) in [(Keyboard, &[0u8; 7][..]), (Mouse, &[]), (Mouse, &[2, 1]), (Mouse, &[5, 1, 2, 3, 4])] {
            assert!(Decoder::new(protocol, &[]).report(data, |_, _| panic!("a key")).is_none());
        }
    }

    #[test]
    fn no_descriptor_and_no_report_is_too_strange() {
        let mut value = 1u32;
        let mut dice = || {
            value = value.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (value >> 24) as u8
        };
        let mut mice = 0;
        for round in 0..20_000 {
            let mut descriptor = [&UNIFYING[..], GAMING, crate::BOOT_MOUSE, WITH_BITS, WITH_A_LIST][round % 5].to_vec();
            for _ in 0..dice() % 8 {
                let at = dice() as usize % descriptor.len();
                descriptor[at] = dice();
            }
            descriptor.truncate(dice() as usize * 2);
            let mut d = match round % 4 {
                0 => Decoder::new(Mouse, &descriptor),
                1 => Decoder::new(Protocol::Other, &descriptor),
                _ => match Decoder::described(&descriptor, true) {
                    Some(d) => d,
                    None => continue,
                },
            };
            mice += d.is_mouse() as usize;
            assert!((1..=crate::MAX_TRANSFER).contains(&d.transfer_len(8)));
            let mut down = std::collections::HashSet::new();
            for len in 0..20 {
                let mut data: Vec<u8> = (0..len).map(|_| dice()).collect();
                if let Some(first) = data.first_mut() {
                    *first %= 9;
                }
                d.report(&data, |key, is| assert!(if is { down.insert(key.to_string()) } else { down.remove(&key.to_string()) } || matches!(key, Key::Consumer(_)), "{key}"));
            }
            d.release(|key, is| assert!(!is, "{key}"));
        }
        assert!(mice > 5000, "{mice}");
    }

    /// By radio some begin with the simple reports, although they describe others.
    #[test]
    fn simple_reports_before_the_own_ones() {
        const OWN: &[u8] = &[
            0x05, 1, 0x09, 6, 0xA1, 1, 0x85, 0x20, 0x05, 7, 0x19, 0xE0, 0x29, 0xE7, 0x15, 0, 0x25, 1, 0x75, 1, 0x95, 8, 0x81, 2, //
            0x95, 6, 0x75, 8, 0x15, 0, 0x26, 0xFF, 0, 0x05, 7, 0x19, 0, 0x29, 0xFF, 0x81, 0, 0xC0,
        ];
        let mut d = Decoder::described(OWN, true).unwrap();
        assert_eq!(feed(&mut d, &[1, 2, 0, 0x28, 0, 0, 0, 0, 0]).len(), 2);
        // The same key goes on in the other report, or it was let go in between: either way it doesn't stay down.
        assert_eq!(feed(&mut d, &[0x20, 0, 0x28, 0, 0, 0, 0, 0]).iter().map(|c| c.1).collect::<Vec<_>>(), [false, false, true]);
        assert_eq!(feed(&mut d, &[0x20, 0, 0, 0, 0, 0, 0, 0]), [("enter".into(), false)]);
        // Too long, too short, another number: nothing.
        for data in [&[1, 0, 0, 0x28][..], &[1; 10], &[2, 0, 0, 0x28, 0, 0, 0, 0, 0]] {
            assert!(d.report(data, |_, _| panic!()).is_none());
        }
        // Whatever may not type doesn't by this way, either.
        let media = &[0x05, 0x0C, 0x09, 1, 0xA1, 1, 0x85, 2, 0x15, 0, 0x25, 1, 0x75, 1, 0x95, 1, 0x09, 0xE9, 0x81, 2, 0xC0];
        let both = [OWN, media].concat();
        assert!(Decoder::described(&both, false).unwrap().report(&[1, 0, 0, 0x28, 0, 0, 0, 0, 0], |_, _| panic!()).is_none());
    }
}
