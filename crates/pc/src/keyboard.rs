//! The keyboard controller (8042) with a keyboard and a mouse at it. What they say comes one byte after the other, each with its interrupt.

use alloc::collections::VecDeque;

use luneo_beam_pc486::kept;

/// Of the controller's command byte.
const KEY_ASKS: u8 = 1;
const MOUSE_ASKS: u8 = 2;
const KEYS_OFF: u8 = 0x10;
const MOUSE_OFF: u8 = 0x20;

/// Between two bytes, in µs. A real one needs more; programs that wait for it get it a little earlier.
const PAUSE: u64 = 400;
/// Bytes that a keyboard keeps while nobody reads them.
const ROOM: usize = 16;

/// The key that is held, and when it comes again.
#[derive(Clone, Copy, Default)]
struct Repeat {
    usage: u8,
    at: u64,
}

#[derive(Clone)]
struct Mouse {
    /// It tells by itself what it does.
    streams: bool,
    /// The way that isn't told yet.
    way: [i32; 2],
    buttons: u8,
    told: u8,
    rate: u8,
    steps: u8,
    double: bool,
    next: u64,
}

#[derive(Clone)]
pub struct Keyboard {
    command: u8,
    /// A command that waits for its byte: of the controller, the keyboard, the mouse.
    waiting: [u8; 3],
    data: u8,
    /// Something is there to be read, and it is from the mouse.
    full: bool,
    from_mouse: bool,
    /// The controller's own answers go first.
    answers: VecDeque<u8>,
    keys: VecDeque<u8>,
    clicks: VecDeque<u8>,
    next: u64,
    scans: bool,
    repeat: Option<Repeat>,
    /// µs until a key repeats, and between two.
    delay: u64,
    pace: u64,
    mouse: Mouse,
    status_command: bool,
    pub a20: bool,
    pub reset: bool,
}

kept!(Repeat { usage at });
kept!(Mouse { streams way buttons told rate steps double next });
kept!(Keyboard { command waiting data full from_mouse answers keys clicks next scans repeat delay pace mouse status_command a20 reset });

impl Mouse {
    fn new() -> Self {
        Self { streams: false, way: [0; 2], buttons: 0, told: 0, rate: 100, steps: 4, double: false, next: 0 }
    }

    /// Three bytes about what has happened since the last ones.
    fn packet(&mut self) -> [u8; 3] {
        let [x, y] = self.way.map(|w| w.clamp(-255, 255));
        self.way = [self.way[0] - x, self.way[1] - y];
        self.told = self.buttons;
        let sign = |v: i32| (v < 0) as u8;
        [self.buttons | 8 | sign(x) << 4 | sign(y) << 5, x as u8, y as u8]
    }
}

impl Default for Keyboard {
    fn default() -> Self {
        Self {
            command: 0x45,
            waiting: [0; 3],
            data: 0,
            full: false,
            from_mouse: false,
            answers: VecDeque::new(),
            keys: VecDeque::new(),
            clicks: VecDeque::new(),
            next: 0,
            scans: true,
            repeat: None,
            delay: 500_000,
            pace: 92_000,
            mouse: Mouse::new(),
            status_command: false,
            a20: true,
            reset: false,
        }
    }
}

/// What the keyboard sends for a key (set 1), by its USB usage; from 0x100 on with E0h before it. 0: no such key.
fn code(usage: u8) -> u16 {
    const LETTERS: &[u8; 26] = b"\x1E\x30\x2E\x20\x12\x21\x22\x23\x17\x24\x25\x26\x32\x31\x18\x19\x10\x13\x1F\x14\x16\x2F\x11\x2D\x15\x2C";
    let code: u16 = match usage {
        0x04..=0x1D => LETTERS[usage as usize - 4] as u16,
        // 1 to 0.
        0x1E..=0x27 => usage as u16 - 0x1C,
        0x28 => 0x1C,
        0x29 => 1,
        0x2A => 0x0E,
        0x2B => 0x0F,
        0x2C => 0x39,
        0x2D => 0x0C,
        0x2E => 0x0D,
        0x2F => 0x1A,
        0x30 => 0x1B,
        0x31 | 0x32 => 0x2B,
        0x33 => 0x27,
        0x34 => 0x28,
        0x35 => 0x29,
        0x36 => 0x33,
        0x37 => 0x34,
        0x38 => 0x35,
        0x39 => 0x3A,
        // F1 to F10.
        0x3A..=0x43 => usage as u16 + 1,
        0x44 => 0x57,
        0x45 => 0x58,
        0x46 => 0x137,
        0x47 => 0x46,
        0x49 => 0x152,
        0x4A => 0x147,
        0x4B => 0x149,
        0x4C => 0x153,
        0x4D => 0x14F,
        0x4E => 0x151,
        0x4F => 0x14D,
        0x50 => 0x14B,
        0x51 => 0x150,
        0x52 => 0x148,
        0x53 => 0x45,
        0x54 => 0x135,
        0x55 => 0x37,
        0x56 => 0x4A,
        0x57 => 0x4E,
        0x58 => 0x11C,
        // 1 to 9, 0 and the point of the number block.
        0x59..=0x63 => b"\x4F\x50\x51\x4B\x4C\x4D\x47\x48\x49\x52\x53"[usage as usize - 0x59] as u16,
        0x64 => 0x56,
        0x65 => 0x15D,
        0xE0 => 0x1D,
        0xE1 => 0x2A,
        0xE2 => 0x38,
        0xE3 => 0x15B,
        0xE4 => 0x11D,
        0xE5 => 0x36,
        0xE6 => 0x138,
        0xE7 => 0x15C,
        _ => 0,
    };
    code
}

const PAUSE_KEY: u8 = 0x48;

impl Keyboard {
    fn send(&mut self, usage: u8, down: bool) {
        if !self.scans || self.keys.len() >= ROOM {
            // What is let go is told always, or it would be held for ever.
            if down || !self.scans {
                return;
            }
        }
        if usage == PAUSE_KEY {
            if down {
                self.keys.extend([0xE1, 0x1D, 0x45, 0xE1, 0x9D, 0xC5]);
            }
            return;
        }
        let code = code(usage);
        if code == 0 {
            return;
        }
        if code > 0xFF {
            self.keys.push_back(0xE0);
        }
        self.keys.push_back(code as u8 | (!down as u8) << 7);
    }

    /// Somebody pressed a key or let it go. `now` in µs, here and everywhere.
    pub fn key(&mut self, usage: u8, down: bool, now: u64) {
        self.send(usage, down);
        if down {
            self.repeat = (usage != PAUSE_KEY).then(|| Repeat { usage, at: now + self.delay });
        } else if self.repeat.is_some_and(|r| r.usage == usage) {
            self.repeat = None;
        }
    }

    /// Buttons: 1 left, 2 right, 4 in the middle; y grows downwards.
    pub fn mouse(&mut self, x: i32, y: i32, buttons: u8) {
        let m = &mut self.mouse;
        m.way = [m.way[0] + x, m.way[1] - y].map(|w| w.clamp(-2000, 2000));
        m.buttons = buttons & 7;
    }

    fn tell_keyboard(&mut self, v: u8) {
        // Whoever talks to it doesn't want to hear old keys.
        match core::mem::take(&mut self.waiting[1]) {
            0 => {}
            0xF3 => {
                self.delay = (v as u64 >> 5 & 3) * 250_000 + 250_000;
                self.pace = (8 + (v as u64 & 7)) * (1 << (v >> 3 & 3)) * 4170;
                return self.keys.push_back(0xFA);
            }
            0xF0 if v == 0 => return self.keys.extend([0xFA, 0x41]),
            _ => return self.keys.push_back(0xFA),
        }
        self.keys.clear();
        match v {
            0xED | 0xF0 | 0xF3 => {
                self.waiting[1] = v;
                self.keys.push_back(0xFA);
            }
            0xEE => self.keys.push_back(0xEE),
            0xF2 => self.keys.extend([0xFA, 0xAB, 0x41]),
            0xF4..=0xF6 | 0xFF => {
                self.scans = v != 0xF5;
                (self.repeat, self.keys) = (None, VecDeque::from([0xFA]));
                if v != 0xF4 {
                    (self.delay, self.pace) = (500_000, 92_000);
                }
                if v == 0xFF {
                    self.keys.push_back(0xAA);
                }
            }
            _ => self.keys.push_back(0xFE),
        }
    }

    fn tell_mouse(&mut self, v: u8) {
        let m = &mut self.mouse;
        match core::mem::take(&mut self.waiting[2]) {
            0 => {}
            command => {
                match command {
                    0xF3 => m.rate = v,
                    _ => m.steps = 1 << (v & 3),
                }
                return self.clicks.push_back(0xFA);
            }
        }
        self.clicks.clear();
        self.clicks.push_back(0xFA);
        match v {
            0xE6 | 0xE7 => m.double = v == 0xE7,
            0xE8 | 0xF3 => self.waiting[2] = v,
            0xE9 => {
                let status = (m.streams as u8) << 5 | (m.double as u8) << 4 | (m.buttons & 1) << 2 | m.buttons >> 1 & 1;
                self.clicks.extend([status, m.steps.trailing_zeros() as u8, m.rate]);
            }
            0xEB => self.clicks.extend(m.packet()),
            0xF2 => self.clicks.push_back(0),
            0xF4 | 0xF5 => (m.streams, m.way) = (v == 0xF4, [0; 2]),
            0xF6 => *m = Mouse { buttons: m.buttons, ..Mouse::new() },
            0xFF => {
                *m = Mouse { buttons: m.buttons, ..Mouse::new() };
                self.clicks.extend([0xAA, 0]);
            }
            0xEA | 0xEC | 0xEE | 0xF0 => {}
            _ => self.clicks[0] = 0xFE,
        }
    }

    fn tell_controller(&mut self, v: u8) {
        match v {
            0x20 => self.answers.push_back(self.command),
            0x60 | 0xD1..=0xD4 => self.waiting[0] = v,
            0xA7 => self.command |= MOUSE_OFF,
            0xA8 => self.command &= !MOUSE_OFF,
            0xA9 | 0xAB => self.answers.push_back(0),
            0xAA => self.answers.push_back(0x55),
            0xAD => self.command |= KEYS_OFF,
            0xAE => self.command &= !KEYS_OFF,
            0xC0 => self.answers.push_back(0x80),
            0xD0 => self.answers.push_back(1 | (self.a20 as u8) << 1 | (self.full as u8) << 4 | 0xC0),
            // Each bit that is 0 pulls a line down for a moment; the first one is that of the processor's reset.
            0xF0..=0xFF => self.reset |= v & 1 == 0,
            _ => {}
        }
    }

    pub fn write(&mut self, port: u16, v: u8, now: u64) {
        self.status_command = port & 4 != 0;
        if self.status_command {
            self.waiting[0] = 0;
            self.tell_controller(v);
            // Its own answers are there at once.
            self.next = self.next.min(now + PAUSE / 8);
            return self.advance(now);
        }
        match core::mem::take(&mut self.waiting[0]) {
            0 => {
                self.command &= !KEYS_OFF;
                self.tell_keyboard(v);
            }
            0x60 => self.command = v,
            0xD1 => {
                self.a20 = v & 2 != 0;
                self.reset |= v & 1 == 0;
            }
            0xD2 => self.keys.push_front(v),
            0xD3 => self.clicks.push_front(v),
            _ => self.tell_mouse(v),
        }
        self.next = self.next.max(now + PAUSE / 8);
    }

    pub fn read(&mut self, port: u16, now: u64) -> u8 {
        self.advance(now);
        if port & 4 != 0 {
            return self.full as u8 | self.command & 4 | (self.status_command as u8) << 3 | 0x10 | ((self.full && self.from_mouse) as u8) << 5;
        }
        if core::mem::take(&mut self.full) {
            self.next = now + PAUSE;
        }
        self.data
    }

    /// Brings the next byte when it is time.
    pub fn advance(&mut self, now: u64) {
        if let Some(repeat) = &mut self.repeat
            && now >= repeat.at
        {
            repeat.at = now + self.pace;
            let usage = repeat.usage;
            self.send(usage, true);
        }
        let m = &mut self.mouse;
        if m.streams && self.command & MOUSE_OFF == 0 && now >= m.next && self.clicks.is_empty() && (m.way != [0; 2] || m.buttons != m.told) {
            m.next = now + 1_000_000 / m.rate.clamp(10, 200) as u64;
            let packet = m.packet();
            self.clicks.extend(packet);
        }
        if self.full || now < self.next {
            return;
        }
        let byte = match self.answers.pop_front() {
            Some(b) => Some((b, false)),
            None if self.command & KEYS_OFF == 0 && !self.keys.is_empty() => self.keys.pop_front().map(|b| (b, false)),
            None if self.command & MOUSE_OFF == 0 => self.clicks.pop_front().map(|b| (b, true)),
            None => None,
        };
        if let Some((data, from_mouse)) = byte {
            (self.data, self.from_mouse, self.full) = (data, from_mouse, true);
        }
    }

    /// Lines 1 and 12.
    pub fn asks(&self) -> [bool; 2] {
        [self.full && !self.from_mouse && self.command & KEY_ASKS != 0, self.full && self.from_mouse && self.command & MOUSE_ASKS != 0]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;

    /// All that comes until `until`.
    fn read(k: &mut Keyboard, from: u64, until: u64) -> Vec<u8> {
        (from..until).step_by(100).filter_map(|t| if k.read(0x64, t) & 1 != 0 { Some(k.read(0x60, t)) } else { None }).collect()
    }

    #[test]
    fn keys() {
        let mut k = Keyboard::default();
        k.key(0x04, true, 0);
        k.key(0x50, true, 1);
        k.key(0x50, false, 2);
        assert!(k.asks() == [false; 2]);
        k.advance(PAUSE);
        assert!(k.asks() == [true, false]);
        assert_eq!(read(&mut k, PAUSE, 10_000), [0x1E, 0xE0, 0x4B, 0xE0, 0xCB]);
        k.key(0x04, false, 10_000);
        k.key(0x05, true, 10_000);
        assert_eq!(read(&mut k, 10_000, 700_000), [0x9E, 0x30, 0x30, 0x30, 0x30]);
        k.write(0x60, 0xFF, 700_000);
        assert_eq!(read(&mut k, 700_000, 2_000_000), [0xFA, 0xAA]);
    }

    #[test]
    fn a_mouse() {
        let mut k = Keyboard::default();
        for v in [0xF3, 100, 0xF4] {
            k.write(0x64, 0xD4, 0);
            k.write(0x60, v, 0);
        }
        assert_eq!(read(&mut k, 0, 5000).last(), Some(&0xFA));
        k.mouse(300, 5, 1);
        assert_eq!(read(&mut k, 10_000, 50_000), [0x29, 255, 0xFB, 9, 45, 0]);
    }
}
