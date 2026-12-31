//! The bus for keyboard and mouse, and the small processor between it and the first VIA: two lines say how far a talk is, the VIA's shift
//! register carries the bytes.

use luneo_beam_keep::kept;

use crate::TICKS;
use alloc::collections::VecDeque;
use alloc::vec::Vec;

/// Ticks for one byte on the bus, and between two times that the last device is asked by itself.
const BYTE: u64 = 300;
const POLL: u64 = 8600;

/// Of the lines: a command, bytes in turn, nothing.
const COMMAND: u8 = 0;
const IDLE: u8 = 3;

#[derive(Clone, Debug)]
struct Device {
    address: u8,
    /// Where it begins after a reset.
    home: u8,
    handler: u8,
    /// It may ask to be asked.
    asks: bool,
    events: VecDeque<u8>,
    /// Register 2 of the keyboard: keys that are held, and lamps.
    second: [u8; 2],
}

#[derive(Clone, Debug)]
pub struct Adb {
    keyboard: Device,
    mouse: Device,
    way: [i32; 2],
    button: bool,
    told: bool,
    state: u8,
    command: u8,
    /// The last one that asked for register 0, repeated while nobody wants anything else.
    talk: u8,
    out: Vec<u8>,
    at: usize,
    taken: Vec<u8>,
    /// When the byte that is on its way is there. 0: none is.
    busy: u64,
    poll: u64,
    /// The line to the VIA, low: nobody answered, or somebody else wants to be asked.
    pub low: bool,
}

/// What a byte that has arrived means for the VIA.
pub struct Shifted(pub Option<u8>);

impl Default for Adb {
    fn default() -> Self {
        let device = |home, handler| Device { address: home, home, handler, asks: true, events: VecDeque::new(), second: [0xFF, 0xFF] };
        Self {
            keyboard: device(2, 2),
            mouse: device(3, 1),
            way: [0; 2],
            button: false,
            told: false,
            state: IDLE,
            command: 0,
            talk: 0x3C,
            out: Vec::new(),
            at: 0,
            taken: Vec::new(),
            busy: 0,
            poll: POLL,
            low: false,
        }
    }
}

impl Adb {
    /// A key by its number on the Macintosh, 0 to 127.
    pub fn key(&mut self, code: u8, down: bool) {
        if self.keyboard.events.len() < 32 && code < 0x80 {
            self.keyboard.events.push_back(code & 0x7F | if down { 0 } else { 0x80 });
        }
    }

    pub fn mouse(&mut self, x: i32, y: i32, button: bool) {
        self.way = [self.way[0].saturating_add(x).clamp(-4000, 4000), self.way[1].saturating_add(y).clamp(-4000, 4000)];
        self.button = button;
    }

    fn mouse_has_news(&self) -> bool {
        self.way != [0; 2] || self.button != self.told
    }

    /// Somebody else than the one with this address has something to say.
    fn wanted(&self, not: u8) -> bool {
        self.keyboard.asks && self.keyboard.address != not && !self.keyboard.events.is_empty() || self.mouse.asks && self.mouse.address != not && self.mouse_has_news()
    }

    fn talk(&mut self, address: u8, register: u8) -> Vec<u8> {
        let mut out = Vec::new();
        if address == self.keyboard.address {
            match register {
                0 => {
                    if let Some(a) = self.keyboard.events.pop_front() {
                        out.extend([a, self.keyboard.events.pop_front().unwrap_or(0xFF)]);
                    }
                }
                2 => out.extend(self.keyboard.second),
                3 => out.extend([(self.keyboard.asks as u8) << 5 | 0x40 | address, self.keyboard.handler]),
                _ => {}
            }
        } else if address == self.mouse.address {
            match register {
                0 if self.mouse_has_news() => {
                    let step = self.way.map(|w| w.clamp(-64, 63));
                    self.way = [self.way[0] - step[0], self.way[1] - step[1]];
                    self.told = self.button;
                    out.extend([step[1] as u8 & 0x7F | (!self.button as u8) << 7, step[0] as u8 & 0x7F | 0x80]);
                }
                3 => out.extend([(self.mouse.asks as u8) << 5 | 0x40 | address, self.mouse.handler]),
                _ => {}
            }
        }
        out
    }

    fn listen(&mut self) {
        let (address, register) = (self.command >> 4, self.command & 3);
        let &[a, b, ..] = &self.taken[..] else { return };
        for (d, handlers) in [(&mut self.keyboard, &[2u8, 3][..]), (&mut self.mouse, &[1, 2])] {
            if d.address != address {
                continue;
            }
            match (register, b) {
                (2, _) => d.second[1] = d.second[1] & !7 | b & 7,
                (3, 0) => (d.address, d.asks) = (a & 15, a & 0x20 != 0),
                (3, 0xFE) => d.address = a & 15,
                (3, _) if handlers.contains(&b) => d.handler = b,
                _ => {}
            }
            // Only one can have been meant.
            break;
        }
    }

    fn begin(&mut self, command: u8) {
        (self.command, self.at) = (command, 0);
        self.out.clear();
        self.taken.clear();
        let address = command >> 4;
        match command >> 2 & 3 {
            3 => {
                self.out = self.talk(address, command & 3);
                if command & 3 == 0 {
                    self.talk = command;
                }
            }
            2 => {}
            _ if command & 15 == 0 => {
                for d in [&mut self.keyboard, &mut self.mouse] {
                    (d.address, d.asks) = (d.home, true);
                    d.events.clear();
                }
                (self.keyboard.handler, self.mouse.handler) = (2, 1);
                (self.way, self.told) = ([0; 2], self.button);
            }
            // Flush.
            _ if address == self.keyboard.address => self.keyboard.events.clear(),
            _ => {}
        }
    }

    /// The two lines have changed.
    pub fn lines(&mut self, state: u8, now: u64) {
        if state == self.state {
            return;
        }
        if state == IDLE {
            if self.command >> 2 & 3 == 2 && !self.taken.is_empty() {
                self.listen();
                self.taken.clear();
            }
            (self.busy, self.poll) = (0, now + POLL);
            self.low = false;
            if self.at > 0 {
                self.out.clear();
            } else if !self.out.is_empty() {
                // It has only said who shall be asked from now on, and waits for the answer as if that had come by itself.
                self.poll = now + BYTE;
            }
        } else {
            self.busy = now + BYTE;
        }
        self.state = state;
    }

    pub fn next(&self) -> u64 {
        match self.busy {
            0 if self.state == IDLE => self.poll,
            0 => u64::MAX,
            at => at,
        }
    }

    /// `sr`: what is in the VIA's register, if that sends.
    pub fn look(&mut self, now: u64, sr: Option<u8>) -> Option<Shifted> {
        if self.busy == 0 {
            if self.state != IDLE || now < self.poll {
                return None;
            }
            self.poll = now + POLL;
            if sr.is_some() {
                return None;
            }
            // Nobody talks: the last one is asked again. If it is another one that wants something, there is no answer, and the system goes and
            // looks for it.
            if self.wanted(16) || !self.out.is_empty() {
                if self.out.is_empty() {
                    self.out = self.talk(self.talk >> 4, 0);
                }
                (self.command, self.at) = (self.talk, 0);
                self.low = true;
                return Some(Shifted(Some(self.talk)));
            }
            return None;
        }
        if now < self.busy {
            return None;
        }
        self.busy = 0;
        if self.state == COMMAND {
            self.begin(sr.unwrap_or(0));
            self.low = false;
            return Some(Shifted(None));
        }
        if let Some(v) = sr {
            self.taken.push(v);
            self.low = self.taken.len() == 2 && self.wanted(self.command >> 4);
            return Some(Shifted(None));
        }
        let byte = self.out.get(self.at).copied();
        self.at += 1;
        // Low with the first one: nobody has answered. With the second one: somebody else wants to be asked. Later: that was all.
        self.low = if self.at == 2 { self.wanted(self.command >> 4) } else { byte.is_none() };
        Some(Shifted(Some(byte.unwrap_or(0xFF))))
    }
}

kept!(Device { address home handler asks events second });
kept!(Adb { keyboard mouse way button told state command talk out at taken busy poll low });

impl Adb {
    /// See [`crate::Quadra::restore`].
    pub fn is_possible(&self, now: u64) -> bool {
        self.at < 1000 && self.way.iter().all(|w| w.abs() <= 4000) && self.busy < now + TICKS && self.poll < now + TICKS
    }
}
