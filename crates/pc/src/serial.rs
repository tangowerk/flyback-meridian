//! COM1: a 16550A with its two FIFOs at 3F8h, on interrupt 4, and the modem that all machines share (`crates/modem`) at the end of its cable.
//!
//! Bytes take the time that the divisor says, both ways. Kinder than a real one is only that nothing is lost: a byte that finds no room waits in the
//! modem, as it would if the program used RTS.
//!
//! Sources: datasheets of the 8250 and the PC16550D.

use alloc::{collections::VecDeque, vec::Vec};

use luneo_beam_modem::Modem;
use luneo_beam_pc486::keep::{Keep, Keeper};
use luneo_beam_pc486::kept;

pub const PORT: u16 = 0x3F8;
/// Bits a second with a divisor of 1.
const FASTEST: u32 = 115_200;
const DEPTH: usize = 16;

// Line control, modem control, line status, modem status.
const DIVISOR: u8 = 0x80;
const DTR: u8 = 1;
const RTS: u8 = 2;
const OUT1: u8 = 4;
const OUT2: u8 = 8;
const LOOP: u8 = 0x10;
const READY: u8 = 1;
const EMPTY: u8 = 0x20;
const IDLE: u8 = 0x40;
const CTS: u8 = 0x10;
const DSR: u8 = 0x20;
const RING: u8 = 0x40;
const DCD: u8 = 0x80;

#[derive(Clone)]
pub struct Serial {
    /// Instructions a second.
    hz: u32,
    divisor: u16,
    /// Which interrupts are wanted: received, room to send, line, modem.
    wanted: u8,
    line: u8,
    control: u8,
    scratch: u8,
    fifo: bool,
    /// So many bytes in the FIFO ask for an interrupt.
    trigger: u8,
    received: VecDeque<u8>,
    /// When the next one can be here, and when the FIFO is asked for that isn't full enough.
    receives_at: u64,
    late_at: u64,
    late: bool,
    out: VecDeque<u8>,
    /// On its way out until then.
    shifter: Option<u8>,
    sent_at: u64,
    /// The interrupt for room to send waits.
    has_room: bool,
    /// The upper half of the modem status as it was last, and what has changed since somebody has read it.
    lines: u8,
    changed: u8,
    /// The program uses RTS: without it nothing comes.
    uses_rts: bool,
    pub modem: Modem,
}

kept!(Serial { divisor wanted line control scratch fifo trigger received receives_at late_at late out shifter sent_at has_room lines changed uses_rts; hz modem });

impl Serial {
    /// `hz`: instructions a second.
    pub fn new(hz: u64) -> Self {
        let hz = hz.min(u32::MAX as u64) as u32;
        let mut modem = Modem::new(hz, 9600);
        modem.set_dtr(false, 0);
        Self {
            hz,
            divisor: 12,
            wanted: 0,
            line: 3,
            control: 0,
            scratch: 0,
            fifo: false,
            trigger: 1,
            received: VecDeque::new(),
            receives_at: 0,
            late_at: 0,
            late: false,
            out: VecDeque::new(),
            shifter: None,
            sent_at: 0,
            has_room: false,
            lines: 0,
            changed: 0,
            uses_rts: false,
            modem,
        }
    }

    /// For a state of the machine.
    pub fn save(&mut self) -> Vec<u8> {
        let mut k = Keeper::writer(Vec::new());
        self.keep(&mut k);
        self.modem.save().keep(&mut k);
        k.written()
    }

    /// False: that isn't one, and nothing has changed.
    pub fn load(&mut self, from: &[u8], now: u64) -> bool {
        let mut new = self.clone();
        let (mut k, mut modem) = (Keeper::reader(from), Vec::new());
        new.keep(&mut k);
        modem.keep(&mut k);
        if !k.is_done() || new.received.len() > DEPTH || new.out.len() > DEPTH || !(1..=14).contains(&new.trigger) || !new.modem.load(&modem) {
            return false;
        }
        // No byte takes longer than that.
        let most = now.saturating_add(self.hz as u64 * 40);
        [&mut new.receives_at, &mut new.late_at, &mut new.sent_at].into_iter().for_each(|at| *at = (*at).min(most));
        *self = new;
        true
    }

    fn speed(&self) -> u32 {
        FASTEST / self.divisor.max(1) as u32
    }

    /// A start, five to eight bits, perhaps parity, and one or two stops, in instructions.
    fn byte(&self) -> u64 {
        let bits = 7 + (self.line & 3) + (self.line >> 2 & 1) + (self.line >> 3 & 1);
        (self.hz as u64 * bits as u64 / self.speed().max(1) as u64).max(1)
    }

    fn room(&self) -> usize {
        if self.fifo { DEPTH } else { 1 }
    }

    fn is_looped(&self) -> bool {
        self.control & LOOP != 0
    }

    /// Whether the modem may send.
    fn takes(&self) -> bool {
        self.received.len() < self.room() && !self.is_looped() && (self.control & RTS != 0 || !self.uses_rts)
    }

    /// The upper half of the modem status.
    fn lines_now(&self) -> u8 {
        if self.is_looped() {
            let turned = |bit, line| if self.control & bit != 0 { line } else { 0 };
            return turned(RTS, CTS) | turned(DTR, DSR) | turned(OUT1, RING) | turned(OUT2, DCD);
        }
        let lines = self.modem.lines();
        [(lines.clear, CTS), (lines.ready, DSR), (lines.carrier, DCD)].into_iter().filter(|(on, _)| *on).fold(0, |all, (_, bit)| all | bit)
    }

    fn receive(&mut self, b: u8, now: u64) {
        self.received.push_back(b & (0xFF >> (3 - (self.line & 3))));
        // Four bytes long nothing happens: then the rest is fetched, too.
        (self.late, self.late_at) = (false, now + 4 * self.byte());
    }

    /// Everything up to now.
    pub fn advance(&mut self, now: u64) {
        while let Some(b) = self.shifter.filter(|_| now >= self.sent_at) {
            let at = self.sent_at;
            if !self.is_looped() {
                self.modem.put(b, at);
            } else if self.received.len() < self.room() {
                self.receive(b, now);
            }
            self.shifter = None;
            self.shift(at);
        }
        self.modem.poll(now);
        if self.takes() && now >= self.receives_at && let Some(b) = self.modem.take(now) {
            self.receive(b, now);
            self.receives_at = now + self.byte();
        }
        self.late |= self.fifo && !self.received.is_empty() && now >= self.late_at;
        let lines = self.lines_now();
        // Of the ring only its end counts.
        let turned = (lines ^ self.lines) & (CTS | DSR | DCD) | self.lines & !lines & RING;
        self.changed |= turned >> 4;
        self.lines = lines;
    }

    /// The next byte goes on its way.
    fn shift(&mut self, now: u64) {
        if self.shifter.is_none() && let Some(b) = self.out.pop_front() {
            (self.shifter, self.sent_at) = (Some(b), now + self.byte());
            self.has_room |= self.out.is_empty();
        }
    }

    /// When something happens.
    pub fn next(&self) -> u64 {
        let due = |is: bool, at: u64| if is { at } else { u64::MAX };
        [
            due(self.shifter.is_some(), self.sent_at),
            due(self.takes() && self.modem.waiting() > 0, self.receives_at),
            due(self.fifo && !self.received.is_empty() && !self.late, self.late_at),
            self.modem.next(),
        ].into_iter().min().unwrap_or(u64::MAX)
    }

    /// Why it interrupts, as the program reads it; 1: it doesn't.
    fn cause(&self) -> u8 {
        let wants = |bit: u8| self.wanted & bit != 0;
        match () {
            _ if wants(1) && self.received.len() >= if self.fifo { self.trigger as usize } else { 1 } => 4,
            _ if wants(1) && self.late && !self.received.is_empty() => 0xC,
            _ if wants(2) && self.has_room => 2,
            _ if wants(8) && self.changed != 0 => 0,
            _ => 1,
        }
    }

    /// Its interrupt. In a PC the second output of the chip lets it through.
    pub fn asks(&self) -> bool {
        self.control & OUT2 != 0 && !self.is_looped() && self.cause() != 1
    }

    pub fn read(&mut self, port: u16, now: u64) -> u8 {
        self.advance(now);
        match port & 7 {
            0 if self.line & DIVISOR != 0 => self.divisor as u8,
            1 if self.line & DIVISOR != 0 => (self.divisor >> 8) as u8,
            0 => {
                (self.late, self.late_at) = (false, now + 4 * self.byte());
                self.received.pop_front().unwrap_or(0)
            }
            1 => self.wanted,
            2 => {
                let cause = self.cause();
                if cause == 2 {
                    self.has_room = false;
                }
                cause | if self.fifo { 0xC0 } else { 0 }
            }
            3 => self.line,
            4 => self.control,
            5 => {
                let sends = if !self.out.is_empty() { 0 } else if self.shifter.is_some() { EMPTY } else { EMPTY | IDLE };
                sends | if self.received.is_empty() { 0 } else { READY }
            }
            6 => self.lines | core::mem::take(&mut self.changed),
            _ => self.scratch,
        }
    }

    pub fn write(&mut self, port: u16, v: u8, now: u64) {
        self.advance(now);
        match port & 7 {
            0 | 1 if self.line & DIVISOR != 0 => {
                self.divisor = if port & 1 == 0 { self.divisor & 0xFF00 | v as u16 } else { self.divisor & 0xFF | (v as u16) << 8 };
                self.modem.set_port(self.speed());
            }
            0 => {
                if self.out.len() >= self.room() {
                    // It wasn't asked whether there is room.
                    self.out.pop_back();
                }
                self.out.push_back(v);
                self.has_room = false;
                self.shift(now);
            }
            1 => {
                self.has_room |= v & !self.wanted & 2 != 0 && self.out.is_empty();
                self.wanted = v & 15;
            }
            2 => {
                let fifo = v & 1 != 0;
                if v & 2 != 0 || fifo != self.fifo {
                    self.received.clear();
                    self.late = false;
                }
                if v & 4 != 0 || fifo != self.fifo {
                    self.has_room |= !self.out.is_empty();
                    self.out.clear();
                }
                (self.fifo, self.trigger) = (fifo, [1, 4, 8, 14][(v >> 6) as usize]);
            }
            3 => self.line = v,
            4 => {
                self.control = v & 0x1F;
                if v & LOOP == 0 {
                    // Another program may do without it.
                    self.uses_rts = (self.uses_rts || v & RTS != 0) && v & (RTS | DTR) != 0;
                    self.modem.set_dtr(v & DTR != 0, now);
                }
            }
            7 => self.scratch = v,
            _ => {}
        }
        self.advance(now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use luneo_beam_modem::Event;

    const HZ: u64 = 50_000_000;
    const MS: u64 = HZ / 1000;

    /// 115200 bits, 8N1, DTR, RTS and OUT2, with the FIFO.
    fn port(wanted: u8) -> Serial {
        let mut s = Serial::new(HZ);
        for (at, v) in [(3, 0x83), (0, 1), (1, 0), (3, 3), (2, 0xC7), (4, 11), (1, wanted)] {
            s.write(PORT + at, v, 0);
        }
        s
    }

    fn say(s: &mut Serial, text: &[u8], now: &mut u64) {
        for b in text {
            while s.read(PORT + 5, *now) & EMPTY == 0 {
                *now += MS / 100;
            }
            s.write(PORT, *b, *now);
        }
    }

    /// What has come after so many milliseconds, asked for all the time.
    fn hear(s: &mut Serial, ms: u64, now: &mut u64) -> Vec<u8> {
        let (mut all, end) = (Vec::new(), *now + ms * MS);
        while *now < end {
            *now += MS / 50;
            while s.read(PORT + 5, *now) & READY != 0 {
                all.push(s.read(PORT, *now));
            }
        }
        all
    }

    #[test]
    fn it_is_a_16550a() {
        let mut s = Serial::new(HZ);
        // As the BIOS looks for it.
        s.write(PORT + 1, 2, 0);
        assert_eq!((s.read(PORT + 1, 0), s.read(PORT + 2, 0) & 0x3F, s.read(PORT + 2, 0)), (2, 2, 1));
        s.write(PORT + 2, 0xE7, 0);
        assert_eq!(s.read(PORT + 2, 0) & 0xC0, 0xC0);
        s.write(PORT + 7, 0xA5, 0);
        assert_eq!(s.read(PORT + 7, 0), 0xA5);
        // Its own lines lead back to it: so drivers find it.
        s.write(PORT + 4, LOOP | OUT2 | RTS, 0);
        assert_eq!(s.read(PORT + 6, 0) & 0xF0, DCD | CTS);
        assert!(!s.asks());
        s.write(PORT, 0x5A, 0);
        assert_eq!((s.read(PORT + 5, MS / 10) & READY, s.read(PORT + 5, 2 * MS), s.read(PORT, 2 * MS)), (0, 0x61, 0x5A));
        // The divisor hides two registers.
        s.write(PORT + 3, 0x83, 0);
        s.write(PORT, 0x30, 0);
        s.write(PORT + 1, 1, 0);
        assert_eq!((s.speed(), s.read(PORT, 0), s.read(PORT + 1, 0)), (378, 0x30, 1));
    }

    #[test]
    fn a_call_by_interrupts() {
        let (mut s, mut now) = (port(9), MS);
        assert_eq!(s.read(PORT + 6, now) & 0xF0, CTS | DSR);
        assert!(!s.asks());
        say(&mut s, b"ATE0DTbbs\r", &mut now);
        // The echo is more than 14 bytes: the FIFO asks. Then for the few that are left.
        let mut said = Vec::new();
        while said.len() < 10 {
            now += MS / 20;
            s.advance(now);
            if s.asks() {
                assert!([0xC4, 0xCC].contains(&s.read(PORT + 2, now)));
                while s.read(PORT + 5, now) & READY != 0 {
                    said.push(s.read(PORT, now));
                }
                assert!(!s.asks());
            }
            assert!(now < 50 * MS, "{said:?}");
        }
        assert_eq!(said, b"ATE0DTbbs\r");
        assert_eq!(s.modem.events(), [Event::Dial("bbs".into())]);
        s.modem.connected(Ok(()), now);
        s.advance(now);
        assert!(s.asks() && s.read(PORT + 2, now) == 0xC0 && s.read(PORT + 6, now) == CTS | DSR | DCD | 8);
        s.modem.receive(&[b'x'; 40], now);
        assert_eq!(hear(&mut s, 20, &mut now), [&b"\r\nCONNECT 115200\r\n"[..], &[b'x'; 40]].concat());
        // Without RTS nothing comes, and nothing is lost.
        s.write(PORT + 4, DTR | OUT2, now);
        s.modem.receive(b"later", now);
        assert_eq!(hear(&mut s, 20, &mut now), b"");
        s.write(PORT + 4, DTR | RTS | OUT2, now);
        assert_eq!(hear(&mut s, 20, &mut now), b"later");
        say(&mut s, b"hello, who is there?", &mut now);
        hear(&mut s, 5, &mut now);
        assert_eq!(s.modem.events(), [Event::Data(b"hello, who is there?".to_vec())]);
        // DTR hangs up.
        s.write(PORT + 4, 0, now);
        hear(&mut s, 200, &mut now);
        assert_eq!((s.modem.events(), s.read(PORT + 6, now) & DCD), ([Event::Hangup].into(), 0));
    }

    #[test]
    fn room_to_send_and_the_time_it_takes() {
        let (mut s, mut now) = (port(2), MS);
        assert!(s.asks() && s.read(PORT + 2, now) & 15 == 2 && !s.asks());
        for _ in 0..DEPTH {
            s.write(PORT, b'x', now);
        }
        assert_eq!(s.read(PORT + 5, now), 0);
        let begun = now;
        while !s.asks() {
            now = s.next();
            s.advance(now);
        }
        // All but the last one, 87 microseconds each.
        assert_eq!((now - begun) * 1_000_000 / HZ, 1302);
        assert_eq!((s.read(PORT + 5, now) & IDLE, s.read(PORT + 5, now + MS) & IDLE), (0, IDLE));
    }

    #[test]
    fn a_state_and_damaged_ones() {
        let (mut s, mut now) = (port(1), MS);
        say(&mut s, b"ATE0DTa\r", &mut now);
        hear(&mut s, 20, &mut now);
        s.modem.connected(Ok(()), now);
        s.modem.receive(b"abc", now);
        s.write(PORT, b'!', now);
        let state = s.save();
        let mut other = Serial::new(HZ);
        assert!(other.load(&state, now));
        other.modem.forget_call(now);
        // Whoever was there isn't any more.
        let said = hear(&mut other, 50, &mut now);
        assert!(said.ends_with(b"NO CARRIER\r\n") && other.read(PORT + 6, now) & DCD == 0, "{said:?}");
        for i in 0..state.len() {
            assert!(!other.load(&state[..i], now));
            for v in [0, 0xFF, 0x80] {
                let mut bad = state.clone();
                bad[i] = v;
                let mut other = Serial::new(HZ);
                if other.load(&bad, now) {
                    (0..50).for_each(|i| _ = other.read(PORT + i % 8, now + i as u64 * MS));
                }
            }
        }
    }
}
