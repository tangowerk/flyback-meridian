//! Where in a line what happens. The chip gives its memory to somebody else 171 or 210 times a line, for two dots each: most of these slots fetch the picture, some are free for the
//! processor, and five or four refresh the memory. (Logic analyser measurements by Nemesis, and the hardware notes of Kabuto.)
//!
//! A line begins here with the slot that fetches how far it is scrolled, 47 dots before its first one. The counters of lines that programs see go on near its end.

/// Clocks of a line, whatever the mode.
pub const LINE: u32 = 3420;

/// The order of what happens in a line.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Event {
    Begin,
    /// The interrupt at the end of a picture, if it is that line.
    Blank,
    /// The attributes of the next line's sprites have been fetched.
    Fetched,
    /// The counter of lines goes on.
    Count,
    /// Its last dot is through.
    Shown,
    /// The next line's sprites are drawn, and those of the one after it are looked for.
    Sprites,
    Over,
}

pub const EVENTS: [Event; 7] = [Event::Begin, Event::Blank, Event::Fetched, Event::Count, Event::Shown, Event::Sprites, Event::Over];

pub struct Kind {
    pub columns: usize,
    pub slots: u16,
    /// Of each of `EVENTS`.
    pub at: [u16; 7],
    /// From here on everything belongs to the next line.
    pub tail: u16,
    /// The flag for the gap between two lines: until here, and again from here on.
    pub gap: [u16; 2],
    /// Dots from the counter's step to the first slot, dots of a line, and the counter across: up to so many dots it goes on from the first number, then it jumps to the second one, and is 0 after so many.
    lead: u16,
    dots: u16,
    across: [(u16, u16); 2],
    zero: u16,
    /// Clocks up to each slot.
    pub clocks: [u16; 212],
    /// The next free slot from each on, 255: none in this line. While the picture is fetched, and while it isn't.
    next: [[u8; 212]; 2],
    /// Slots that refresh.
    pub refresh: [bool; 212],
}

/// 32 columns of 8 dots and 40.
pub static KINDS: [Kind; 2] = [
    kind(16, 171, [0, 18, 140, 150, 158, 164, 171], 143, [22, 164], 42, 342, [(30, 0x10A), (76, 0x1D2)], 76, &[156, 170]),
    kind(20, 210, [0, 18, 172, 182, 190, 198, 210], 175, [23, 196], 56, 420, [(35, 0x14A), (90, 0x1C9)], 90, &[198]),
];

#[allow(clippy::too_many_arguments)]
const fn kind(columns: usize, slots: u16, at: [u16; 7], tail: u16, gap: [u16; 2], lead: u16, dots: u16, across: [(u16, u16); 2], zero: u16, late: &[usize]) -> Kind {
    let wide = columns == 20;
    let (mut free, mut refresh, mut clocks) = ([false; 212], [false; 212], [0; 212]);
    // Of eight slots for two cells the second one is free, or refreshes in every fourth column. The first column lies left of the picture and has a sprite's there.
    let mut column = 1;
    while column <= columns {
        let slot = 5 + 8 * column + 1;
        if column % 4 == 0 { refresh[slot] = true } else { free[slot] = true }
        column += 1;
    }
    (free[tail as usize - 2], free[tail as usize - 1]) = (true, true);
    let mut i = 0;
    while i < late.len() {
        free[late[i]] = true;
        i += 1;
    }
    let mut slot = 0;
    while slot < 211 {
        // While the beam flies back the wide lines have a slower clock: 60 clocks more for 16 slots.
        let more = if !wide { 4 } else if slot <= 6 || (slot >= 203 && slot < 210) { 4 } else if slot == 201 || slot == 202 { 2 } else { 0 };
        clocks[slot + 1] = clocks[slot] + 16 + more;
        slot += 1;
    }
    let mut next = [[255; 212]; 2];
    let mut slot = slots as usize;
    while slot > 0 {
        slot -= 1;
        next[0][slot] = if free[slot] { slot as u8 } else { next[0][slot + 1] };
        next[1][slot] = if refresh[slot] { next[1][slot + 1] } else { slot as u8 };
    }
    Kind { columns, slots, at, tail, gap, lead, dots, across, zero, clocks, next, refresh }
}

impl Kind {
    /// The next free slot from this one on; `blank`: whether nothing is fetched, in the line itself and in its tail.
    #[inline]
    pub fn next(&self, slot: u16, blank: [bool; 2]) -> u16 {
        let slot = slot.min(211);
        if slot < self.tail {
            let next = self.next[blank[0] as usize][slot as usize] as u16;
            if next < self.tail {
                return next;
            }
        }
        self.next[blank[1] as usize][slot.max(self.tail) as usize] as u16
    }

    /// The slot in which a clock of the line is.
    #[inline]
    pub fn slot(&self, clock: u32) -> u16 {
        let mut slot = if self.columns == 16 { clock / 20 } else { clock / 16 }.min(210);
        while slot > 0 && self.clocks[slot as usize] as u32 > clock {
            slot -= 1;
        }
        slot as u16
    }

    /// The dot that leaves the chip in this slot.
    #[inline]
    pub fn dot(&self, slot: u16) -> i32 {
        2 * slot as i32 - 47
    }

    /// The counter across, as the processor sees it: every second dot.
    pub fn counter(&self, slot: u16) -> u8 {
        let dot = (2 * slot + self.lead) % self.dots;
        let [(until, first), (_, second)] = self.across;
        let all = if dot < until { first + dot } else if dot < self.zero { second + dot - until } else { dot - self.zero };
        (all >> 1) as u8
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn as_many_slots_as_were_measured() {
        for (kind, free, blank) in [(&KINDS[0], 16, 167), (&KINDS[1], 18, 205)] {
            let count = |on: bool| (0..kind.slots).filter(|s| kind.next(*s, [on; 2]) == *s).count();
            assert_eq!((count(false), count(true)), (free, blank));
            assert_eq!(kind.clocks[kind.slots as usize] as u32, LINE);
            assert!((0..LINE).all(|c| {
                let slot = kind.slot(c) as usize;
                kind.clocks[slot] as u32 <= c && c < kind.clocks[slot + 1] as u32
            }));
        }
    }

    #[test]
    fn counters_step_where_they_were_measured() {
        for (kind, last, jump) in [(&KINDS[0], 0x93, 0xE9), (&KINDS[1], 0xB6, 0xE4)] {
            let all: std::vec::Vec<u8> = (0..kind.slots).map(|s| kind.counter(s)).collect();
            assert!((0..all.len()).all(|i| {
                let (now, then) = (all[i], all[(i + 1) % all.len()]);
                then == now.wrapping_add(1) || (now == last || now == last - 1) && (then == jump || then == jump + 1)
            }), "{all:x?}");
            // The line's number goes on between A4h and A5h, or 84h and 85h.
            let step = if kind.columns == 20 { 0xA5 } else { 0x85 };
            assert_eq!(kind.counter(kind.at[3]), step);
        }
    }
}
