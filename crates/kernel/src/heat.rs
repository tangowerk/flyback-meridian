//! How warm the chip is, and whether the firmware has slowed the processor down for it: from 80 degrees on a little, from 85 on everything, and at
//! once when the supply voltage breaks down. It does that by itself and tells nobody.

use crate::{mailbox::{self, Message}, println, time};
use core::fmt;
use luneo_beam_menu::Chip;

const ARM: u32 = 3;
/// Bits of GET_THROTTLED: now; the same 16 higher: at some time since the start.
const REASONS: [(u32, &str); 4] = [(1, "too little voltage"), (1 << 1, "clock limited"), (1 << 2, "slowed down"), (1 << 3, "warm")];

#[derive(Clone, Copy)]
pub struct Heat {
    pub celsius: u32,
    pub mhz: u32,
    /// As the firmware gives it.
    pub limits: u32,
}

/// Asks for all of it at once.
fn question() -> Message {
    let mut m = Message([0; mailbox::WORDS]);
    m.0[..16].copy_from_slice(&[17 * 4, 0, mailbox::TEMPERATURE, 8, 0, 0, 0, mailbox::CLOCK_RATE, 8, 0, ARM, 0, mailbox::THROTTLED, 4, 0, 0]);
    m
}

impl Heat {
    /// Asks the firmware and waits, which takes a moment, now and then some milliseconds: not while a game runs.
    pub fn now() -> Self {
        let mut m = question();
        Self::read(mailbox::call(&mut m).map(|()| &m.0))
    }

    /// The answer. What the firmware doesn't say is 0.
    fn read<E>(answer: Result<&[u32; mailbox::WORDS], E>) -> Self {
        let get = |tag: usize, at: usize| answer.as_ref().ok().filter(|m| m[tag + 2] >> 31 == 1).map_or(0, |m| m[at]);
        Self { celsius: get(2, 6) / 1000, mhz: get(7, 11) / 1_000_000, limits: get(12, 15) }
    }

    /// The supply couldn't keep up, now or at some time since the start.
    pub fn starved(&self) -> bool {
        self.limits & (1 << 16 | 1) != 0
    }
}

impl Heat {
    /// For the overlay.
    pub fn chip(&self) -> Chip {
        Chip { celsius: self.celsius, mhz: self.mhz, limit: REASONS.iter().find(|(bit, _)| self.limits & bit != 0).map(|r| r.1) }
    }
}

impl fmt::Display for Heat {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{} C, {} MHz", self.celsius, self.mhz)?;
        for (bit, name) in REASONS {
            if self.limits & bit != 0 {
                write!(f, ", {name}")?;
            } else if self.limits & bit << 16 != 0 {
                write!(f, ", was {name}")?;
            }
        }
        Ok(())
    }
}

/// Says in the log when the firmware slows the processor down or lets it go again. Nobody waits for the answers.
#[derive(Default)]
pub struct Watch {
    limits: u32,
    /// The answer is still to come, and is told in any case or only if something has changed. When that was, in microseconds.
    asked: Option<(bool, u64)>,
    /// The last answer.
    pub last: Option<Heat>,
}

impl Watch {
    /// If the firmware is at something else, the next time is early enough.
    pub fn ask(&mut self, tells: bool) {
        if self.asked.is_none() && mailbox::send_aside(question()) {
            self.asked = Some((tells, time::micros()));
        }
    }

    /// In every turn.
    pub fn poll(&mut self) {
        let Some((tells, since)) = self.asked else { return };
        let Some(answer) = mailbox::answer_aside() else { return };
        self.asked = None;
        if answer.is_err() {
            return;
        }
        let (heat, took) = (Heat::read(answer), time::micros() - since);
        self.last = Some(heat);
        if cfg!(feature = "test-keys") && took > 1000 {
            println!("chip: the firmware took {took} us for an answer");
        }
        if tells || heat.limits != self.limits {
            println!("chip: {heat}");
            self.limits = heat.limits;
        }
    }
}
