//! What each button of a controller does in a machine: as usual, as a person wants it in all games of a system, and in one game. With
//! autofire, and with what Select does together with another button.
//!
//! A system says in `About::functions` what there is to choose from, and in `About::layout` where it lies, if that isn't the usual place.

use crate::System;
use core::fmt::{self, Write};

/// The buttons, by their place on an Xbox controller: the name in files, never changed, and the one for people. A button is its place in this
/// list, and a set of them has a bit for each.
pub const BUTTONS: [(&str, &str); 16] = [
    ("up", "Up"), ("down", "Down"), ("left", "Left"), ("right", "Right"), ("a", "A"), ("b", "B"), ("x", "X"), ("y", "Y"),
    ("lb", "LB"), ("rb", "RB"), ("lt", "LT"), ("rt", "RT"), ("select", "Select"), ("start", "Start"), ("l3", "L3"), ("r3", "R3"),
];
pub const SELECT: usize = 12;
/// What goes together with Select: the four on the right switch their autofire on and off, the triggers and the left shoulder are for whoever drives the machine.
const TURBO: u32 = 0xF0;
const TOGETHER: u32 = TURBO | 0xD00;

/// So many pictures from one press to the next; 0: held as long as the button.
pub const RATES: [u8; 5] = [0, 2, 3, 5, 10];
/// What Select and a button switch on if nobody has chosen a rate. Not 2: a game that looks at every second picture would see none of it.
pub const RATE: u8 = 3;
/// Select waits for so many pictures before a machine that has a use for it sees it, and after that nothing goes together with it.
const PATIENCE: u16 = 25;
/// Let go sooner it is pressed for so many.
const TAP: u8 = 3;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Does {
    #[default]
    Nothing,
    /// This button of the machine's joystick or pad: a bit of `Pad` in crates/emu.
    Pad(u16),
    /// A key by its USB usage.
    Key(u8),
    /// A button of the mouse: 0 left, 1 right, 2 middle.
    Mouse(u8),
}

/// One thing that a button can do in a machine.
#[derive(Debug, PartialEq, Eq)]
pub struct Function {
    /// In files: small letters, digits and `-`. Never changed.
    pub name: &'static str,
    /// For people: 8 letters at most.
    pub title: &'static str,
    pub does: Does,
}

pub const fn pad(name: &'static str, title: &'static str, bit: u8) -> Function {
    Function { name, title, does: Does::Pad(1 << bit) }
}

pub const fn key(name: &'static str, title: &'static str, usage: u8) -> Function {
    Function { name, title, does: Does::Key(usage) }
}

pub const fn mouse(name: &'static str, title: &'static str, button: u8) -> Function {
    Function { name, title, does: Does::Mouse(button) }
}

/// What a button does, and how fast by itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Bind {
    pub does: Does,
    /// See [`RATES`].
    pub auto: u8,
}

/// What is said about the buttons in one place; `None`: nothing about this one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Layer(pub [Option<Bind>; BUTTONS.len()]);

/// Of a running game.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Layout {
    /// For all games of the system.
    pub all: Layer,
    /// For this one. It goes before the other.
    pub game: Layer,
}

/// What lies on a button if nobody has said anything.
fn usual(system: System, button: usize) -> Does {
    let about = system.about();
    if !about.layout.is_empty() {
        let name = about.layout.iter().find(|(b, _)| *b == BUTTONS[button].0).map(|(_, name)| *name);
        return about.functions.iter().find(|f| Some(f.name) == name).map_or(Does::Nothing, |f| f.does);
    }
    // The bits of `Pad` in crates/emu, in the order of the buttons.
    const PLACES: [Does; BUTTONS.len()] = {
        use Does::*;
        [Pad(1), Pad(2), Pad(4), Pad(8), Pad(16), Pad(32), Pad(64), Pad(128), Pad(256), Pad(512), Mouse(1), Mouse(0), Pad(2048), Pad(1024), Nothing, Nothing]
    };
    let does = PLACES[button];
    if about.functions.is_empty() || about.functions.iter().any(|f| f.does == does) { does } else { Does::Nothing }
}

/// Whether arrows and the keypad of a keyboard are its joystick. A machine without one has them as keys.
pub fn has_joystick(system: System) -> bool {
    let functions = system.about().functions;
    functions.is_empty() || functions.iter().any(|f| matches!(f.does, Does::Pad(_)))
}

impl Layout {
    /// `all`: what holds in all games, whatever this one has of its own.
    pub fn get(&self, system: System, all: bool, button: usize) -> Bind {
        self.game.0[button].filter(|_| !all).or(self.all.0[button]).unwrap_or(Bind { does: usual(system, button), auto: 0 })
    }

    pub fn now(&self, system: System) -> [Bind; BUTTONS.len()] {
        core::array::from_fn(|button| self.get(system, false, button))
    }

    /// Only what differs from what would hold otherwise is kept.
    pub fn set(&mut self, system: System, all: bool, button: usize, bind: Bind) {
        let layer = if all { &mut self.all } else { &mut self.game };
        layer.0[button] = None;
        if self.get(system, all, button) != bind {
            if all { &mut self.all } else { &mut self.game }.0[button] = Some(bind);
        }
    }
}

impl Layer {
    pub fn is_empty(&self) -> bool {
        self.0.iter().all(Option::is_none)
    }

    /// Takes a line as `write` makes them. False: it is none that is understood here.
    pub fn read(&mut self, system: System, line: &str) -> bool {
        let mut words = line.split_ascii_whitespace();
        let button = words.next().and_then(|w| w.strip_prefix("button-")).and_then(|name| BUTTONS.iter().position(|b| b.0 == name));
        let (Some(button), Some(what)) = (button, words.next()) else { return false };
        let does = match what.strip_prefix("key-").map(|n| u8::from_str_radix(n, 16)) {
            Some(Ok(usage)) => Some(Does::Key(usage)),
            _ if what == "nothing" => Some(Does::Nothing),
            _ => system.about().functions.iter().find(|f| f.name == what).map(|f| f.does),
        };
        let auto = match words.next() {
            None => Some(0),
            Some(word) => word.strip_prefix("auto-").and_then(|n| n.parse().ok()).filter(|n| (2..=60).contains(n)),
        };
        let (Some(does), Some(auto), None) = (does, auto, words.next()) else { return false };
        self.0[button] = Some(Bind { does, auto });
        true
    }

    /// Whether a line is about a button that is set here, understood or not: `write` has a new one for it.
    pub fn replaces(&self, line: &str) -> bool {
        let name = line.split_ascii_whitespace().next().and_then(|w| w.strip_prefix("button-"));
        BUTTONS.iter().zip(&self.0).any(|((b, _), bind)| Some(*b) == name && bind.is_some())
    }

    /// A line for each button that is set.
    pub fn write(&self, system: System, out: &mut impl Write) -> fmt::Result {
        for ((button, _), bind) in BUTTONS.iter().zip(&self.0) {
            let Some(bind) = bind else { continue };
            write!(out, "button-{button} ")?;
            match (system.about().functions.iter().find(|f| f.does == bind.does), bind.does) {
                (Some(f), _) => out.write_str(f.name)?,
                (None, Does::Key(usage)) => write!(out, "key-{usage:02x}")?,
                _ => out.write_str("nothing")?,
            }
            if bind.auto > 0 {
                write!(out, " auto-{}", bind.auto)?;
            }
            out.write_char('\n')?;
        }
        Ok(())
    }
}

/// What a button does, for people: 8 letters at most.
pub struct Title(pub System, pub Does);

impl fmt::Display for Title {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        if let Some(function) = self.0.about().functions.iter().find(|f| f.does == self.1) {
            return f.write_str(function.title);
        }
        const OTHERS: [(u8, &str); 27] = [
            (0x28, "Return"), (0x29, "Esc"), (0x2A, "Backsp."), (0x2B, "Tab"), (0x2C, "Space"), (0x39, "Caps"), (0x49, "Insert"), (0x4A, "Home"), (0x4B, "Page up"), (0x4C, "Delete"),
            (0x4D, "End"), (0x4E, "Page dn."), (0x4F, "Crsr rt."), (0x50, "Crsr lt."), (0x51, "Crsr dn."), (0x52, "Crsr up"), (0x58, "Enter"), (0x63, "Pad ."), (0x62, "Pad 0"),
            (0xE0, "Ctrl"), (0xE1, "Shift"), (0xE2, "Alt"), (0xE3, "Win"), (0xE4, "R Ctrl"), (0xE5, "R Shift"), (0xE6, "R Alt"), (0xE7, "R Win"),
        ];
        // From minus on, as an American keyboard has them.
        const SIGNS: &[u8; 12] = b"-=[]\\#;'`,./";
        match self.1 {
            Does::Key(usage @ 0x04..=0x1D) => write!(f, "Key {}", char::from(b'A' + usage - 0x04)),
            Does::Key(usage @ 0x1E..=0x27) => write!(f, "Key {}", (usage - 0x1D) % 10),
            Does::Key(usage @ 0x2D..=0x38) => write!(f, "Key {}", char::from(SIGNS[usage as usize - 0x2D])),
            Does::Key(usage @ 0x3A..=0x45) => write!(f, "F{}", usage - 0x39),
            Does::Key(usage @ 0x59..=0x61) => write!(f, "Pad {}", usage - 0x58),
            Does::Key(usage) => match OTHERS.iter().find(|o| o.0 == usage) {
                Some((_, title)) => f.write_str(title),
                None => write!(f, "Key ${usage:02X}"),
            },
            _ => f.write_str("-"),
        }
    }
}

/// What a machine sees of one controller during one picture.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Seen {
    pub pad: u16,
    /// By usage, a bit for each.
    pub keys: [u32; 8],
    pub mouse: u8,
    /// Went down with Select in this picture: their autofire is switched.
    pub turbo: u32,
    /// Those that are held, or were for a moment, since they went down with Select. The machine sees nothing of them.
    pub together: u32,
}

/// The buttons of one controller from picture to picture.
#[derive(Clone, Copy, Debug, Default)]
pub struct Held {
    /// For so many pictures.
    since: [u16; BUTTONS.len()],
    together: u32,
    /// Select is part of something, until it is let go.
    taken: bool,
    /// So many pictures of Select that was let go early are still to come.
    tap: u8,
}

impl Held {
    /// Call once for each picture that the machine makes. `down`: what is held, or was for a moment since the last one.
    pub fn picture(&mut self, down: u32, binds: &[Bind; BUTTONS.len()]) -> Seen {
        let is = |set: u32, button: usize| set >> button & 1 != 0;
        let is_used = binds[SELECT].does != Does::Nothing;
        let waited = self.since[SELECT];
        let new = (0..BUTTONS.len()).filter(|&b| is(down, b) && self.since[b] == 0).fold(0, |all, b| all | 1 << b);
        self.together &= down;
        let joins = if waited > 0 && is(down, SELECT) && (!is_used || waited < PATIENCE || self.taken) { new & TOGETHER } else { 0 };
        self.together |= joins;
        if waited > 0 && !is(down, SELECT) && waited < PATIENCE && !self.taken {
            self.tap = TAP;
        }
        self.taken = is(down, SELECT) && (self.taken || joins != 0);
        for (b, since) in self.since.iter_mut().enumerate() {
            *since = if is(down, b) { since.saturating_add(1) } else { 0 };
        }
        let mut seen = Seen { turbo: joins & TURBO, together: self.together, ..Seen::default() };
        for (b, bind) in binds.iter().enumerate() {
            let mut since = self.since[b];
            if b == SELECT {
                since = match self.tap {
                    _ if self.taken => 0,
                    0 => since.saturating_sub(PATIENCE),
                    left => (TAP - left + 1).into(),
                };
                self.tap = self.tap.saturating_sub(1);
            }
            // The first picture always counts, and the longer part of each turn.
            let is_on = bind.auto < 2 || (since.wrapping_sub(1) % bind.auto as u16) < (bind.auto as u16).div_ceil(2);
            if since == 0 || !is_on || is(self.together, b) {
                continue;
            }
            match bind.does {
                Does::Nothing => {}
                Does::Pad(bits) => seen.pad |= bits,
                Does::Key(usage) => seen.keys[usage as usize / 32] |= 1 << (usage % 32),
                Does::Mouse(button) => seen.mouse |= 1 << button,
            }
        }
        seen
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::{collections::BTreeSet, format, string::{String, ToString}, vec, vec::Vec};

    fn at(name: &str) -> usize {
        BUTTONS.iter().position(|b| b.0 == name).unwrap()
    }

    fn set(names: &[&str]) -> u32 {
        names.iter().fold(0, |all, n| all | 1 << at(n))
    }

    #[test]
    fn every_system_has_a_sound_table() {
        for &system in System::ALL {
            let about = system.about();
            assert!(about.functions.len() <= crate::FUNCTIONS, "{}", about.name);
            let names: BTreeSet<_> = about.functions.iter().map(|f| f.name).collect();
            assert_eq!(names.len(), about.functions.len(), "{}: a name twice", about.name);
            for (i, f) in about.functions.iter().enumerate() {
                assert!(about.functions[..i].iter().all(|o| o.does != f.does), "{}: {} twice", about.name, f.name);
                assert!((1..=8).contains(&f.title.len()) && f.title.is_ascii(), "{}", f.title);
                assert!(f.name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-') && f.name != "nothing" && !f.name.starts_with("key-"), "{}", f.name);
            }
            for (i, (button, name)) in about.layout.iter().enumerate() {
                assert!(BUTTONS.iter().any(|b| b.0 == *button) && names.contains(name), "{}: {button} {name}", about.name);
                assert!(about.layout[..i].iter().all(|l| l.0 != *button), "{}: {button} twice", about.name);
            }
        }
        for usage in 0..=u8::MAX {
            let title = Title(System::Ringlet, Does::Key(usage)).to_string();
            assert!((2..=8).contains(&title.len()), "{title}");
        }
    }

    #[test]
    fn as_it_was_before() {
        // Without a table everything goes through.
        let apps = Layout::default().now(System::Player);
        assert_eq!(Held::default().picture(0xFFF, &apps), Seen { pad: 0x3FF, mouse: 3, ..Seen::default() });
        assert_eq!(Held::default().picture(set(&["start"]), &apps).pad, 1024);
        let c64 = Layout::default().now(System::C64);
        assert_eq!(Held::default().picture(0xFFFF, &c64), Seen { pad: 0x1F, ..Seen::default() });
        assert_eq!(Held::default().picture(set(&["a", "b", "rt"]), &Layout::default().now(System::Amiga)), Seen { pad: 16 | 32, mouse: 1, ..Seen::default() });
        // The PC has keys only.
        let seen = Held::default().picture(set(&["left", "a"]), &Layout::default().now(System::Pc));
        assert_eq!((seen.pad, seen.keys[0x50 / 32], seen.keys[7]), (0, 1 << (0x50 % 32), 1));
        assert!(!has_joystick(System::Pc) && has_joystick(System::C64) && has_joystick(System::Player));
    }

    #[test]
    fn a_game_goes_before_its_system() {
        let (system, b) = (System::C64, at("b"));
        let jump = Bind { does: Does::Pad(1), auto: 0 };
        let space = Bind { does: Does::Key(0x2C), auto: 0 };
        let mut l = Layout::default();
        l.set(system, true, b, space);
        assert_eq!([l.get(system, true, b), l.get(system, false, b)], [space; 2]);
        l.set(system, false, b, jump);
        assert_eq!([l.get(system, true, b), l.get(system, false, b)], [space, jump]);
        // What holds anyway isn't kept, and follows the system from then on.
        l.set(system, false, b, space);
        assert!(l.game.is_empty());
        l.set(system, true, b, Bind::default());
        assert_eq!(l, Layout::default());
        // Nothing instead of what the system has is something.
        l.set(system, false, at("a"), Bind::default());
        assert_eq!((l.game.is_empty(), l.get(system, false, at("a"))), (false, Bind::default()));
    }

    #[test]
    fn lines_come_back() {
        let system = System::C64;
        let mut l = Layer::default();
        l.0[at("a")] = Some(Bind { does: Does::Pad(16), auto: 3 });
        l.0[at("lb")] = Some(Bind::default());
        l.0[at("start")] = Some(Bind { does: Does::Key(0x29), auto: 0 });
        l.0[at("r3")] = Some(Bind { does: Does::Key(0x64), auto: 60 });
        let mut text = String::new();
        l.write(system, &mut text).unwrap();
        assert_eq!(text, "button-a fire auto-3\nbutton-lb nothing\nbutton-start run-stop\nbutton-r3 key-64 auto-60\n");
        let mut back = Layer::default();
        assert!(text.lines().all(|line| back.read(system, line)) && back == l);
        assert!(l.replaces("button-a something new") && !l.replaces("button-b fire") && !l.replaces("drive-sound off") && !l.replaces(""));
        let before = back;
        for wrong in ["", "button-a", "button-q fire", "button-a jump", "button-a fire auto-1", "button-a fire auto-61", "button-a fire auto-x", "button-a fire auto-3 x", "button-a key-1ff", "drive-sound off", "button-a key-"] {
            assert!(!back.read(system, wrong), "{wrong}");
        }
        assert_eq!(back, before);
    }

    /// What the machine sees of these presses: for so many pictures these buttons.
    fn play(system: System, l: &Layout, steps: &[(usize, &[&str])]) -> Vec<Seen> {
        let mut held = Held::default();
        steps.iter().flat_map(|(n, names)| vec![set(names); *n]).map(|down| held.picture(down, &l.now(system))).collect()
    }

    #[test]
    fn autofire_begins_with_a_press() {
        for (auto, want) in [(0, "######################"), (2, "#.#.#.#.#.#.#.#.#.#.#."), (3, "##.##.##.##.##.##.##.#"), (5, "###..###..###..###..##"), (10, "#####.....#####.....##")] {
            let mut l = Layout::default();
            l.set(System::C64, false, at("a"), Bind { does: Does::Pad(16), auto });
            let all = play(System::C64, &l, &[(3, &[]), (22, &["a", "up"]), (2, &[])]);
            let seen: String = all.iter().map(|s| if s.pad & 16 != 0 { '#' } else { '.' }).collect();
            assert_eq!(seen, format!("...{want}.."), "{auto}");
            assert!(all[3..25].iter().all(|s| s.pad & 1 != 0));
        }
    }

    #[test]
    fn select_and_another_one() {
        // The machine sees neither, whatever lies on them, and hears once that it was switched.
        let mut l = Layout::default();
        l.set(System::C64, false, SELECT, Bind { does: Does::Key(0x2C), auto: 0 });
        for l in [Layout::default(), l] {
            let seen = play(System::C64, &l, &[(5, &["select"]), (30, &["select", "a"]), (1, &["a"]), (9, &[])]);
            assert!(seen.iter().all(|s| s.pad == 0 && s.keys == [0; 8]), "{seen:?}");
            assert_eq!(seen.iter().filter(|s| s.turbo == 16).count(), 1);
            assert!(seen[5..36].iter().all(|s| s.together == 16) && seen[36].together == 0);
            // Again and again while Select is held, and the triggers without turbo.
            let seen = play(System::C64, &l, &[(1, &["select"]), (2, &["select", "a"]), (40, &["select"]), (2, &["select", "a"]), (2, &["select", "rt"]), (9, &[])]);
            assert_eq!((seen.iter().filter(|s| s.turbo == 16).count(), seen.iter().filter(|s| s.together == 1 << at("rt")).count()), (2, 2));
            assert!(seen.iter().all(|s| s.pad == 0 && s.keys == [0; 8] && s.mouse == 0));
            // Held as long as one likes, for whoever drives the machine.
            for button in ["lt", "rt", "lb"] {
                let seen = play(System::Amiga, &l, &[(3, &["select"]), (200, &["select", button]), (4, &["select"]), (30, &[])]);
                assert!(seen[3..203].iter().all(|s| s.together == 1 << at(button)) && seen[203].together == 0, "{button}");
                assert!(seen.iter().all(|s| s.pad == 0 && s.keys == [0; 8] && s.mouse == 0 && s.turbo == 0), "{button}");
            }
        }
        // The other one first, or both at once: that is no combination.
        assert!(play(System::C64, &Layout::default(), &[(3, &["a"]), (9, &["select", "a"])]).iter().all(|s| s.pad == 16 && s.turbo == 0));
    }

    #[test]
    fn select_alone() {
        let mut l = Layout::default();
        l.set(System::C64, false, SELECT, Bind { does: Does::Key(0x2C), auto: 0 });
        let space = |steps: &[(usize, &[&str])]| -> Vec<usize> {
            play(System::C64, &l, steps).iter().enumerate().filter(|(_, s)| s.keys != [0; 8]).map(|(i, _)| i).collect()
        };
        // Let go early it comes then, and held it comes late, and to stay. From there on the other buttons are the game's.
        assert_eq!(space(&[(4, &["select"]), (9, &[])]), [4, 5, 6]);
        assert_eq!(space(&[(1, &["select"]), (9, &[])]), [1, 2, 3]);
        assert_eq!(space(&[(28, &["select"]), (9, &[])]), [25, 26, 27]);
        let seen = play(System::C64, &l, &[(28, &["select"]), (4, &["select", "a"])]);
        assert!(seen[28..].iter().all(|s| s.pad == 16 && s.turbo == 0 && s.keys != [0; 8]));
    }
}
