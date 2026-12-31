//! Modem (#77): on the user port (RS-232 at TTL levels as behind a VIC-1011A style
//! interface: TXD = CIA2 PA2, RXD = PB0 + FLAG) or as a SwiftLink cartridge (6551
//! ACIA at $DE00 or $DF00, IRQ wired to NMI, double-speed crystal). Its commands and
//! the pace of its line are those of the modem that all machines of luneo-beam share
//! (crates/modem); here is how a C64 reaches it. In place of badline's own one, see
//! scripts/sync-badline.sh. The network is the host's business: the modem only queues
//! [`ModemEvent`]s (dial, data, hang up) and takes the host's answers through
//! [`Modem::connected`], [`Modem::receive`] and [`Modem::carrier_lost`] – the core
//! stays deterministic.
//!
//! Sources: 6551 datasheet (registers, status bits, baud table), C64 Programmer's Reference Guide (user port RS-232 lines). Signal
//! polarities of the control lines follow RS-232 behind inverting line drivers
//! (asserted = low at the user port) – (verify) against a real interface.
#[allow(unused_imports)]
use crate::prelude::*;

pub use luneo_beam_modem::{Event as ModemEvent, Fail as DialFail};
use luneo_beam_modem::Modem as Hayes;

/// Where the modem is attached.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Interface {
    /// User port, KERNAL-style bit-banged RS-232 (300-2400 baud).
    Userport,
    /// SwiftLink / Turbo232 style ACIA at $DE00.
    SwiftLinkDe,
    /// The same at $DF00.
    SwiftLinkDf,
}

impl Interface {
    pub fn name(self) -> &'static str {
        match self {
            Interface::Userport => "userport",
            Interface::SwiftLinkDe => "swiftlink",
            Interface::SwiftLinkDf => "swiftlink-df",
        }
    }

    pub fn from_name(s: &str) -> Option<Interface> {
        Some(match s {
            "userport" | "up" => Interface::Userport,
            "swiftlink" | "swiftlink-de" | "sl" => Interface::SwiftLinkDe,
            "swiftlink-df" => Interface::SwiftLinkDf,
            _ => return None,
        })
    }

    /// I/O page of the ACIA (`None` on the user port).
    pub fn acia_page(self) -> Option<u16> {
        match self {
            Interface::Userport => None,
            Interface::SwiftLinkDe => Some(0xDE00),
            Interface::SwiftLinkDf => Some(0xDF00),
        }
    }
}

/// Standard DTE rates for the user port autobaud.
const RATES: [u32; 8] = [300, 600, 1200, 2400, 4800, 9600, 19200, 38400];

/// 6551 baud table (control bits 0-3) at the nominal 1.8432 MHz crystal; the
/// SwiftLink doubles it. 0 = external clock: taken as 115 200 (Turbo232 style).
const ACIA_RATES: [u32; 16] = [
    0, 50, 75, 110, 135, 150, 300, 600, 1200, 1800, 2400, 3600, 4800, 7200, 9600, 19200,
];

// 6551 status bits.
const ST_FRAMING: u8 = 0x02;
const ST_OVERRUN: u8 = 0x04;
const ST_RDRF: u8 = 0x08;
const ST_TDRE: u8 = 0x10;
const ST_DCD: u8 = 0x20;
const ST_DSR: u8 = 0x40;
const ST_IRQ: u8 = 0x80;

#[derive(Clone)]
pub struct Modem {
    pub iface: Interface,
    /// C64 clock (Hz); not saved, see [`Modem::set_clock`].
    clock_hz: u32,
    /// DTE rate: user port = autobaud on "AT" (starts at 1200), SwiftLink = the ACIA's
    /// control register.
    pub baud: u32,
    /// Commands, registers, and the bytes of both sides.
    pub hayes: Hayes,
    /// The carrier as the ACIA has shown it.
    dcd: bool,
    /// Next cycle that needs [`Modem::service`] (`u64::MAX` = nothing due).
    pub next: u64,
    // User port receive shifter: frame bits (LSB next), bits left, RXD level, time
    // of the next bit edge in 1/256 cycles.
    rx_frame: u16,
    rx_bits: u8,
    rx_level: bool,
    rx_at: u64,
    // User port transmit decoder: TXD level, start bit time (`u64::MAX` = idle),
    // level changes since then, decode time, rate before an autobaud guess.
    tx_level: bool,
    tx_start: u64,
    tx_edges: Vec<u64>,
    tx_done: u64,
    tx_prev_baud: u32,
    // 6551: status, command, control, receive data, pending transmit byte, end of
    // the byte in the shifter, next receive slot.
    a_status: u8,
    a_cmd: u8,
    a_ctrl: u8,
    a_rdr: u8,
    a_tdr: Option<u8>,
    a_tx_end: u64,
    a_rx_at: u64,
    /// The ACIA pulls NMI.
    pub nmi: bool,
}

impl Modem {
    pub fn new(iface: Interface, clock_hz: u32) -> Modem {
        let mut m = Modem {
            iface,
            clock_hz,
            baud: 1200,
            hayes: Hayes::new(clock_hz, 1200),
            dcd: false,
            next: u64::MAX,
            rx_frame: 0,
            rx_bits: 0,
            rx_level: true,
            rx_at: 0,
            tx_level: true,
            tx_start: u64::MAX,
            tx_edges: Vec::new(),
            tx_done: u64::MAX,
            tx_prev_baud: 1200,
            a_status: ST_TDRE | ST_DCD,
            a_cmd: 0,
            a_ctrl: 0,
            a_rdr: 0,
            a_tdr: None,
            a_tx_end: 0,
            a_rx_at: 0,
            nmi: false,
        };
        if m.acia() {
            m.set_baud(m.acia_rate());
            // Until its command register says so the computer isn't ready.
            m.hayes.set_dtr(false, 0);
        }
        m
    }

    pub fn set_clock(&mut self, hz: u32) {
        self.clock_hz = hz;
        self.hayes.set_clock(hz);
    }

    fn set_baud(&mut self, baud: u32) {
        self.baud = baud;
        self.hayes.set_port(baud);
    }

    fn acia(&self) -> bool {
        self.iface != Interface::Userport
    }

    /// One bit in 1/256 cycles.
    fn bit256(&self) -> u64 {
        (self.clock_hz as u64 * 256) / self.baud.max(1) as u64
    }

    /// One character (start + 8 data + stop) in cycles.
    fn char_time(&self) -> u64 {
        (self.bit256() * 10) >> 8
    }

    pub fn carrier(&self) -> bool {
        self.hayes.carrier()
    }

    pub fn dialing(&self) -> bool {
        self.hayes.is_dialing()
    }

    /// Bytes waiting for the C64.
    pub fn backlog(&self) -> usize {
        self.hayes.waiting()
    }

    // ---------------------------------------------------------------- host side

    /// Everything for the host since the last call.
    pub fn take_events(&mut self) -> Vec<ModemEvent> {
        self.hayes.events()
    }

    /// The host's answer to a [`ModemEvent::Dial`].
    pub fn connected(&mut self, result: Result<(), DialFail>, now: u64) {
        self.hayes.connected(result, now);
        self.after(now);
    }

    /// Data from the remote side.
    pub fn receive(&mut self, data: &[u8], now: u64) {
        self.hayes.receive(data, now);
        self.after(now);
    }

    /// The remote side closed the connection.
    pub fn carrier_lost(&mut self, now: u64) {
        self.hayes.carrier_lost(now);
        self.after(now);
    }

    /// The machine goes on from a state: a call of that time is over.
    pub fn forget_call(&mut self, now: u64) {
        self.hayes.forget_call(now);
        self.after(now);
    }

    /// The modem may have done something.
    pub(crate) fn after(&mut self, now: u64) {
        if self.dcd != self.hayes.carrier() {
            self.dcd = self.hayes.carrier();
            self.dcd_changed();
        }
        self.reschedule(now);
    }

    /// A byte from the C64.
    fn tx_byte(&mut self, b: u8, now: u64) {
        self.hayes.put(b, now);
        self.after(now);
    }

    // ---------------------------------------------------------------- user port

    /// Input pins the modem drives on CIA2 port B (others read high): PB0 RXD,
    /// PB3 RI (inactive), PB4 DCD (low = carrier), PB6 CTS + PB7 DSR (asserted).
    pub fn pb_pins(&self) -> u8 {
        let mut p: u8 = !0xC0;
        if !self.rx_level {
            p &= !0x01;
        }
        if self.hayes.lines().carrier {
            p &= !0x10;
        }
        p
    }

    /// CIA2 PA2 (TXD) changed to `level` in cycle `now`.
    pub fn txd(&mut self, level: bool, now: u64) {
        if level == self.tx_level {
            return;
        }
        self.tx_level = level;
        if self.tx_start == u64::MAX {
            if !level {
                self.tx_start = now;
                self.tx_edges.clear();
                self.tx_done = now + ((self.bit256() * 19 / 2) >> 8);
            }
        } else {
            self.tx_edges.push(now);
            // Autobaud on the "A" of "AT": its start bit is the first low bit.
            if self.hayes.is_fresh() && self.tx_edges.len() == 1 {
                let low = (now - self.tx_start).max(1);
                let rate = self.clock_hz as u64 / low;
                let best = RATES
                    .iter()
                    .copied()
                    .min_by_key(|&r| (r as i64 - rate as i64).unsigned_abs() * 1000 / r as u64)
                    .unwrap();
                self.tx_prev_baud = self.baud;
                if best != self.baud {
                    self.set_baud(best);
                    self.tx_done = self.tx_start + ((self.bit256() * 19 / 2) >> 8);
                }
            }
        }
        self.reschedule(now);
    }

    /// TXD level at cycle `t` of the current character.
    fn tx_level_at(&self, t: u64) -> bool {
        // Low from the start bit, toggling at each recorded edge.
        let n = self.tx_edges.iter().filter(|&&e| e <= t).count();
        n % 2 == 1
    }

    fn decode_tx(&mut self, now: u64) {
        let start = self.tx_start;
        let bit = self.bit256();
        let mut b = 0u8;
        for i in 0..8 {
            let t = start + ((bit * (3 + 2 * i as u64) / 2) >> 8);
            if self.tx_level_at(t) {
                b |= 1 << i;
            }
        }
        let stop = self.tx_level_at(start + ((bit * 19 / 2) >> 8));
        // A character still running past its stop bit (wrong rate) or framing
        // error: dropped.
        self.tx_start = u64::MAX;
        self.tx_done = u64::MAX;
        let first = self.hayes.is_fresh();
        if !stop {
            if first {
                self.set_baud(self.tx_prev_baud);
            }
            // The line is still low: a new start bit is already running.
            if !self.tx_level {
                self.tx_start = now;
                self.tx_edges.clear();
                self.tx_done = now + ((self.bit256() * 19 / 2) >> 8);
            }
            return;
        }
        if first && !matches!(b & 0x5F, b'A') {
            self.set_baud(self.tx_prev_baud);
        }
        self.tx_byte(b, now);
    }

    /// Next RXD bit (user port); returns true on a falling edge (start bit → FLAG).
    fn rx_step(&mut self, now: u64) -> bool {
        if self.rx_bits == 0 {
            let Some(b) = self.hayes.take(now) else {
                return false;
            };
            // 8N1 plus one idle bit: the KERNAL re-arms FLAG too late after a
            // single stop bit at 1200 baud and loses back-to-back characters
            // (badline 2026-12-05; a real modem may pause between characters).
            self.rx_frame = ((b as u16) << 1) | 0x600;
            self.rx_bits = 11;
            self.rx_at = self.rx_at.max(now << 8);
        }
        let level = self.rx_frame & 1 != 0;
        self.rx_frame >>= 1;
        self.rx_bits -= 1;
        let fall = self.rx_level && !level;
        self.rx_level = level;
        self.rx_at += self.bit256();
        fall
    }

    // ---------------------------------------------------------------- 6551

    fn acia_rate(&self) -> u32 {
        match self.a_ctrl & 15 {
            0 => 115_200,
            n => ACIA_RATES[n as usize] * 2,
        }
    }

    fn acia_irq(&mut self, cause: bool) {
        if cause {
            self.a_status |= ST_IRQ;
        }
        self.nmi = self.a_status & ST_IRQ != 0;
    }

    fn dcd_changed(&mut self) {
        if self.acia() {
            // DCD and DSR are reported low-active in the status; a change interrupts.
            self.a_status = (self.a_status & !ST_DCD) | if self.dcd { 0 } else { ST_DCD };
            let on = self.a_cmd & 1 != 0;
            self.acia_irq(on);
        }
    }

    /// Side-effect-free read of ACIA register `reg` (0-3).
    pub fn acia_peek(&self, reg: u8) -> u8 {
        match reg & 3 {
            0 => self.a_rdr,
            1 => self.a_status & !ST_DSR,
            2 => self.a_cmd,
            _ => self.a_ctrl,
        }
    }

    pub fn acia_read(&mut self, reg: u8, now: u64) -> u8 {
        let v = self.acia_peek(reg);
        match reg & 3 {
            0 => {
                self.a_status &= !(ST_RDRF | ST_OVERRUN | ST_FRAMING);
            }
            1 => {
                self.a_status &= !ST_IRQ;
                self.nmi = false;
            }
            _ => {}
        }
        self.reschedule(now);
        v
    }

    pub fn acia_write(&mut self, reg: u8, value: u8, now: u64) {
        match reg & 3 {
            0 => {
                if now >= self.a_tx_end && self.a_tdr.is_none() {
                    self.a_tx_end = now + self.char_time();
                    self.tx_byte(value, now);
                    // The byte moved into the shifter: the register is free again.
                    let irq = self.a_cmd & 0x0C == 0x04;
                    self.acia_irq(irq);
                } else {
                    self.a_tdr = Some(value);
                    self.a_status &= !ST_TDRE;
                }
            }
            1 => {
                // Programmed reset.
                self.a_cmd &= 0xE0;
                self.a_status &= !ST_OVERRUN;
                self.acia_irq(false);
            }
            2 => {
                self.a_cmd = value;
                if value & 1 == 0 {
                    // DTR off: no interrupts, no receiver.
                    self.a_status &= !ST_IRQ;
                    self.nmi = false;
                }
                // It hangs up without (&D2).
                self.hayes.set_dtr(value & 1 != 0, now);
                self.after(now);
            }
            _ => {
                self.a_ctrl = value;
                self.set_baud(self.acia_rate());
            }
        }
        self.reschedule(now);
    }

    fn acia_service(&mut self, now: u64) {
        if self.a_tdr.is_some() && now >= self.a_tx_end {
            let b = self.a_tdr.take().unwrap();
            self.a_tx_end = now + self.char_time();
            self.a_status |= ST_TDRE;
            self.tx_byte(b, now);
            let irq = self.a_cmd & 0x0C == 0x04;
            self.acia_irq(irq);
        }
        // RTS/CTS flow control (&K3): RTS off (command bits 2-3 = 00) holds the data.
        if self.hayes.waiting() > 0
            && now >= self.a_rx_at
            && self.a_cmd & 1 != 0
            && self.a_cmd & 0x0C != 0
        {
            let b = self.hayes.take(now).unwrap_or_default();
            if self.a_status & ST_RDRF != 0 {
                self.a_status |= ST_OVERRUN;
            } else {
                self.a_rdr = b;
                self.a_status |= ST_RDRF;
            }
            self.a_rx_at = now + self.char_time();
            let irq = self.a_cmd & 2 == 0;
            self.acia_irq(irq);
        }
    }

    // ---------------------------------------------------------------- timing

    /// Work due in cycle `now`; returns true when RXD fell (CIA2 FLAG).
    pub fn service(&mut self, now: u64) -> bool {
        let mut flag = false;
        if now >= self.tx_done {
            self.decode_tx(now);
        }
        self.hayes.poll(now);
        self.after(now);
        if self.acia() {
            self.acia_service(now);
        } else {
            while (self.rx_bits > 0 || self.hayes.waiting() > 0) && now >= (self.rx_at >> 8) {
                flag |= self.rx_step(now);
                if self.rx_bits == 0 {
                    break;
                }
            }
        }
        self.reschedule(now);
        flag
    }

    fn reschedule(&mut self, now: u64) {
        let mut n = self.tx_done.min(self.hayes.next().max(now));
        if self.acia() {
            if self.a_tdr.is_some() {
                n = n.min(self.a_tx_end);
            }
            if self.hayes.waiting() > 0 && self.a_cmd & 1 != 0 && self.a_cmd & 0x0C != 0 {
                n = n.min(self.a_rx_at.max(now));
            }
        } else if self.rx_bits > 0 || self.hayes.waiting() > 0 {
            n = n.min((self.rx_at >> 8).max(now));
        }
        self.next = n;
    }
}

crate::unit_enum!(Interface {
    Userport,
    SwiftLinkDe,
    SwiftLinkDf
});
impl crate::state::Field for Modem {
    fn field(&mut self, s: &mut crate::state::Snap) {
        let Modem {
            iface,
            clock_hz: _,
            baud,
            hayes,
            dcd,
            next,
            rx_frame,
            rx_bits,
            rx_level,
            rx_at,
            tx_level,
            tx_start,
            tx_edges,
            tx_done,
            tx_prev_baud,
            a_status,
            a_cmd,
            a_ctrl,
            a_rdr,
            a_tdr,
            a_tx_end,
            a_rx_at,
            nmi,
        } = self;
        iface.field(s);
        baud.field(s);
        let mut kept = hayes.save();
        kept.field(s);
        if s.loading() && !hayes.load(&kept) {
            s.fail("modem");
        }
        dcd.field(s);
        next.field(s);
        rx_frame.field(s);
        rx_bits.field(s);
        rx_level.field(s);
        rx_at.field(s);
        tx_level.field(s);
        tx_start.field(s);
        tx_edges.field(s);
        tx_done.field(s);
        tx_prev_baud.field(s);
        a_status.field(s);
        a_cmd.field(s);
        a_ctrl.field(s);
        a_rdr.field(s);
        a_tdr.field(s);
        a_tx_end.field(s);
        a_rx_at.field(s);
        nmi.field(s);
    }
}

impl crate::state::Blank for Modem {
    fn blank() -> Self {
        Modem::new(Interface::Userport, 985_248)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HZ: u32 = 985_248;

    /// A modem plus the RXD levels it produced.
    struct Rig {
        m: Modem,
        levels: Vec<(u64, bool)>,
    }

    impl Rig {
        fn new(iface: Interface) -> Rig {
            Rig {
                m: Modem::new(iface, HZ),
                levels: Vec::new(),
            }
        }

        fn run(&mut self, until: u64) {
            while self.m.next <= until {
                let n = self.m.next;
                self.m.service(n);
                self.levels.push((n, self.m.pb_pins() & 1 != 0));
            }
        }

        /// Drive TXD with 8N1 frames of `bytes` at `baud`; returns the end time.
        fn send(&mut self, bytes: &[u8], baud: u32, mut t: u64) -> u64 {
            let bit = HZ as u64 / baud as u64;
            for &b in bytes {
                let frame = ((b as u16) << 1) | 0x200;
                for i in 0..10 {
                    self.run(t);
                    self.m.txd(frame >> i & 1 != 0, t);
                    t += bit;
                }
                t += bit; // idle gap
            }
            self.run(t + 4 * bit);
            t
        }

        /// Bytes on RXD so far (8N1 at the modem's rate), forgetting them.
        fn received(&mut self, until: u64) -> Vec<u8> {
            self.run(until);
            let bit = HZ as u64 / self.m.baud as u64;
            let lv = core::mem::take(&mut self.levels);
            let level_at = |x: u64| lv.iter().rev().find(|(t, _)| *t <= x).is_none_or(|l| l.1);
            let mut out = Vec::new();
            let mut i = 0;
            while i < lv.len() {
                let (s, l) = lv[i];
                if !l && (i == 0 || lv[i - 1].1) {
                    let mut b = 0u8;
                    for k in 0..8 {
                        if level_at(s + bit * (3 + 2 * k) / 2) {
                            b |= 1 << k;
                        }
                    }
                    out.push(b);
                    while i < lv.len() && lv[i].0 < s + bit * 9 {
                        i += 1;
                    }
                    continue;
                }
                i += 1;
            }
            out
        }
    }

    #[test]
    fn userport_autobaud_and_at_ok() {
        for baud in [300, 1200, 2400] {
            let mut r = Rig::new(Interface::Userport);
            let t = r.send(b"ATE0\r", baud, 1000);
            assert_eq!(r.m.baud, baud);
            // Echo of the typed line (before E0 took effect) + OK.
            let got = r.received(t + 200 * HZ as u64 / baud as u64);
            assert_eq!(String::from_utf8_lossy(&got), "ATE0\r\r\nOK\r\n", "{baud}");
        }
    }

    #[test]
    fn dial_connect_data_escape_hangup() {
        let hz = HZ as u64;
        let mut r = Rig::new(Interface::Userport);
        let t = r.send(b"ATE0DT bbs.Example.org:6400\r", 1200, 0);
        assert_eq!(
            r.m.take_events(),
            vec![ModemEvent::Dial("bbs.example.org:6400".into())]
        );
        let t = t + hz / 10;
        let echo = r.received(t);
        assert_eq!(echo, b"ATE0DT bbs.Example.org:6400\r");
        r.m.connected(Ok(()), t);
        let got = r.received(t + hz);
        assert!(
            String::from_utf8_lossy(&got).contains("CONNECT 1200"),
            "{got:?}"
        );
        r.m.receive(b"hi", t + hz);
        assert_eq!(r.received(t + 2 * hz), b"hi");
        let t = r.send(b"x", 1200, t + 2 * hz);
        assert_eq!(r.m.take_events(), vec![ModemEvent::Data(b"x".to_vec())]);
        // +++ with a second of silence around it.
        let t = r.send(b"+++", 1200, t + 2 * hz);
        r.m.take_events();
        let got = r.received(t + 3 * hz);
        assert!(String::from_utf8_lossy(&got).contains("OK"), "{got:?}");
        r.send(b"ATH\r", 1200, t + 3 * hz);
        let ev = r.m.take_events();
        assert!(ev.contains(&ModemEvent::Hangup), "{ev:?}");
        assert!(!r.m.carrier());
    }

    #[test]
    fn acia_receive_and_transmit() {
        let mut m = Modem::new(Interface::SwiftLinkDe, HZ);
        m.acia_write(3, 0x1F, 0); // 19200 × 2 = 38400, 8N1
        m.acia_write(2, 0x09, 0); // DTR, RX IRQ on, TX IRQ off
        assert_eq!(m.baud, 38400);
        for &b in b"ATDT x\r" {
            m.acia_write(0, b, m.a_tx_end.max(1));
            let n = m.next;
            if n != u64::MAX {
                m.service(n);
            }
        }
        assert_eq!(m.take_events(), vec![ModemEvent::Dial("x".into())]);
        m.connected(Ok(()), 100_000);
        // The echo and CONNECT arrive byte by byte with an NMI each.
        let mut got = Vec::new();
        let mut t = 100_000;
        while m.next != u64::MAX && got.len() < 200 {
            t = m.next.max(t);
            m.service(t);
            if m.nmi {
                assert_ne!(m.acia_read(1, t) & ST_RDRF, 0);
                got.push(m.acia_read(0, t));
            }
        }
        assert!(String::from_utf8_lossy(&got).ends_with("CONNECT 38400\r\n"));
        assert_eq!(m.acia_peek(1) & ST_DCD, 0, "carrier shown in the status");
    }
}
