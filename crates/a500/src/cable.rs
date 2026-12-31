//! What is at the end of the serial cable: the modem that all machines share (`crates/modem`). Paula sends and receives the bytes, port A of the second
//! CIA has the lines for DTR, RTS, CTS, DSR and the carrier, all of them on when they are low.
//!
//! Nothing is lost, unlike in a real one: a byte waits in the modem until the program has fetched the one before.

use alloc::vec::Vec;

use luneo_beam_modem::Modem;

use crate::board::{Board, NEVER};
use crate::state::{Keep, Keeper, kept};

/// Colour clocks a second.
const CLOCK: u32 = 3_546_895;
/// The bit of a full buffer in INTREQ.
const FULL: usize = 11;
// Port A of the second CIA.
const DSR: u8 = 1 << 3;
const CTS: u8 = 1 << 4;
const CD: u8 = 1 << 5;
const RTS: u8 = 1 << 6;
const DTR: u8 = 1 << 7;

#[derive(Clone)]
pub struct Cable {
    pub at: u64,
    /// Paula sends it: the modem has it as soon as the last bit is through.
    sends: Option<u8>,
    /// What came last, with its stop bits, as SERDATR has it.
    pub(crate) data: u16,
    /// When the next one can be here.
    receives_at: u64,
    /// The program uses RTS: without it nothing comes.
    uses_rts: bool,
    rts: bool,
    pub modem: Modem,
}

kept!(Cable { sends data receives_at uses_rts rts; at modem });

impl Default for Cable {
    fn default() -> Self {
        let mut modem = Modem::new(CLOCK, 9600);
        modem.set_dtr(false, 0);
        Self { at: 0, sends: None, data: 0, receives_at: 0, uses_rts: false, rts: false, modem }
    }
}

impl Cable {
    /// In a state.
    pub(crate) fn keep_all(&mut self, k: &mut Keeper) {
        self.keep(k);
        let mut modem = if k.reads() { Vec::new() } else { self.modem.save() };
        modem.keep(k);
        if k.reads() {
            k.refuse_if(!self.modem.load(&modem));
            self.at = 0;
        }
    }
}

impl Board {
    /// Something of it is another now than it has reckoned with.
    pub fn cable_changed(&mut self) {
        if let Some(cable) = &mut self.cable {
            cable.at = self.now;
            self.soon(self.now);
        }
    }

    /// Paula has sent a byte, and perhaps goes on with another one.
    pub(crate) fn cable_sends(&mut self, next: Option<u8>) {
        if let Some(cable) = &mut self.cable && let Some(byte) = core::mem::replace(&mut cable.sends, next) {
            cable.modem.put(byte, self.now);
            self.cable_changed();
        }
    }

    pub(crate) fn cable_step(&mut self) {
        let (now, free) = (self.now, self.intreq >> FULL & 1 == 0 && self.irq_at[FULL] == NEVER);
        let (period, long) = ((self.serial.period & 0x7FFF) as u64 + 1, self.serial.period & 0x8000 != 0);
        let Some(cable) = &mut self.cable else { return };
        cable.modem.poll(now);
        let takes = free && (cable.rts || !cable.uses_rts);
        let mut came = false;
        if takes && now >= cable.receives_at && let Some(b) = cable.modem.take(now) {
            // Behind it the line is high: one stop bit, or a ninth bit and one.
            cable.data = b as u16 | if long { 0x300 } else { 0x100 };
            cable.receives_at = now + 10 * period;
            came = true;
        }
        let next = if takes && !came && cable.modem.waiting() > 0 { cable.receives_at } else { NEVER };
        // Nothing twice in one clock.
        cable.at = cable.modem.next().min(next).max(now + 1);
        let at = cable.at;
        self.soon(at);
        if came {
            self.request(FULL);
        }
    }

    /// The period says how fast the port is.
    pub(crate) fn cable_speed(&mut self) {
        if let Some(cable) = &mut self.cable {
            cable.modem.set_port(CLOCK / ((self.serial.period & 0x7FFF) as u32 + 1));
            self.cable_changed();
        }
    }

    /// What the modem says on the pins of the second CIA.
    pub(crate) fn cable_says(&self) -> u8 {
        self.cable.as_ref().map_or(0xFF, |cable| {
            let lines = cable.modem.lines();
            !(if lines.ready { DSR } else { 0 } | if lines.clear { CTS } else { 0 } | if lines.carrier { CD } else { 0 })
        })
    }

    pub(crate) fn cable_hears(&mut self) {
        let (now, pins) = (self.now, self.cias[1].pins(0, 0xFF));
        if let Some(cable) = &mut self.cable {
            let dtr = pins & DTR == 0;
            cable.rts = pins & RTS == 0;
            // Another program may do without it.
            cable.uses_rts = (cable.uses_rts || cable.rts) && (cable.rts || dtr);
            cable.modem.set_dtr(dtr, now);
            self.cable_changed();
        }
    }
}
