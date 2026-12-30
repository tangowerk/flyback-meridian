//! How warm the chip is, and whether the firmware has slowed the processor down for it: from 80 degrees on a little, from 85 on everything, and at
//! once when the supply voltage breaks down. It does that by itself and tells nobody.

use crate::mailbox;
use core::fmt;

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

impl Heat {
    /// Asks the firmware, which takes a moment: never in every turn.
    pub fn now() -> Self {
        let get = |tag, id| mailbox::property(tag, [id, 0]).map_or(0, |[_, value]| value);
        let limits = mailbox::property(mailbox::THROTTLED, [0]).map_or(0, |[bits]| bits);
        Self { celsius: get(mailbox::TEMPERATURE, 0) / 1000, mhz: get(mailbox::CLOCK_RATE, ARM) / 1_000_000, limits }
    }

    /// The supply couldn't keep up, now or at some time since the start.
    pub fn starved(&self) -> bool {
        self.limits & (1 << 16 | 1) != 0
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
