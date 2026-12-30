//! Whether an adapter for a CRT is on the pins, without a signal: nothing here ever drives a pin.
//!
//! Every adapter with this wiring (Pi2SCART, VGA666 and those built like them) joins the six pins of a colour with resistors of 0.5 to 16 kOhm,
//! and the TV set at their end is 75 Ohm to ground. The chip can pull each of its inputs up or down, with about 50 kOhm. So one pin of a colour is
//! pulled up and the other five down: alone it is high, joined with the others it is low, with or without a TV set.

/// What it takes of the hardware.
pub trait Pins {
    /// All pins of the colours are inputs from now on; these are pulled up, the others down. Long enough ago to count when this comes back.
    fn pull(&mut self, up: u32);
    /// The levels of all pins.
    fn levels(&mut self) -> u32;
}

/// The lowest pin of blue, green and red, each with six from the lowest bit on.
const COLOURS: [u32; 3] = [4, 10, 16];
/// All pins of the colours.
pub const ALL: u32 = 0x3F_FFF0;
/// The two lowest bits have the largest resistors, 8 and 16 kOhm: too near to the middle between high and low to be asked.
const ASKED: core::ops::Range<u32> = 2..6;
const ROUNDS: usize = 3;
/// The log's input, green's highest bit.
const RECEIVES: u32 = 15;
/// Longer than a byte at 115200 baud: a cable that sends just then is high in one of them.
const CABLE_LOOKS: usize = 4;
/// What is high although all are pulled down, if somebody reads the log at 14 and 15, green's highest bits: they alone, or with them all of green.
const LOG: [u32; 3] = [1 << RECEIVES, 1 << 14 | 1 << RECEIVES, 0x3F << 10];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Found {
    /// An adapter. `tv`: the resistors end at something that is as good as ground, a TV set's input.
    Adapter { tv: bool },
    /// Every pin is on its own.
    Nothing,
    /// Neither the one nor the other: something else is on the pins, or an adapter with another wiring.
    Other,
}

/// Whether a serial cable is at 15, with or without an adapter for a CRT at the same pins: its output is high at rest, which no pull changes.
/// The log's own output at 14 has to be an input like the others: through the resistors of an adapter without a TV set it would hold 15 high, too.
pub fn cable(pins: &mut impl Pins) -> bool {
    // What the pins were charged with goes first.
    pins.pull(0);
    (0..CABLE_LOOKS).any(|_| {
        pins.pull(0);
        pins.levels() >> RECEIVES & 1 == 1
    })
}

/// The three colours at once, in at most 18 looks.
pub fn look(pins: &mut impl Pins) -> Found {
    let mut found = None;
    for _ in 0..ROUNDS {
        let now = round(pins);
        if *found.get_or_insert(now) != now {
            return Found::Other;
        }
    }
    found.unwrap_or(Found::Other)
}

fn round(pins: &mut impl Pins) -> Found {
    pins.pull(0);
    let held = pins.levels() & ALL;
    // Only the log's adapter may hold a pin. Then green says nothing.
    let asked = match held {
        0 => COLOURS.iter(),
        _ if LOG.contains(&held) => [4, 16].iter(),
        _ => return Found::Other,
    };
    let (mut joined, mut alone) = (0, 0);
    for bit in ASKED {
        let up = asked.clone().map(|first| 1 << (first + bit)).sum::<u32>();
        pins.pull(up);
        let levels = pins.levels();
        joined += (levels & up == 0) as u32;
        alone += (levels & up == up) as u32;
    }
    let each = ASKED.len() as u32;
    if alone == each {
        return Found::Nothing;
    }
    if joined != each {
        return Found::Other;
    }
    pins.pull(ALL);
    let levels = pins.levels();
    Found::Adapter { tv: asked.clone().all(|first| ASKED.into_iter().all(|bit| levels >> (first + bit) & 1 == 0)) }
}

#[cfg(test)]
mod tests;
