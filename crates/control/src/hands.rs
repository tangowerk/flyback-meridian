//! Keys from afar beside those of the people at the TV set, who go first.

/// So long after a key at the TV set nobody from afar gets a word in.
pub const PAUSE_US: u64 = 5_000_000;
/// A mouse that goes no further than this in a second only lies on a table that shakes.
const SHAKES: u32 = 8;
const SECOND_US: u64 = 1_000_000;

/// All that is held from afar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Held {
    /// A bit for each usage of a keyboard.
    pub keys: [u32; 8],
    /// Of the mouse.
    pub buttons: u8,
    pub pads: [u32; 2],
}

impl Held {
    pub fn key(&mut self, usage: u8, down: bool) {
        let bit = 1 << (usage % 32);
        let word = &mut self.keys[usage as usize / 32];
        *word = *word & !bit | if down { bit } else { 0 };
    }

    pub fn button(&mut self, button: u8, down: bool) {
        self.buttons = self.buttons & !(1 << button) | (down as u8) << button;
    }

    /// Modifiers last: what they change goes up first.
    pub fn usages(self) -> impl Iterator<Item = u8> {
        (0..=u8::MAX).filter(move |u| self.keys[*u as usize / 32] >> (u % 32) & 1 != 0)
    }
}

/// Who has the keys.
#[derive(Clone, Copy, Debug, Default)]
pub struct Hands {
    pub far: Held,
    /// Nobody from afar before this.
    until: u64,
    /// Keys and buttons that somebody at the TV set holds.
    down: u16,
    pads: [bool; 2],
    way: (u32, u64),
    /// So often somebody at the TV set has pressed something, or pushed the mouse.
    pub touched: u32,
}

impl Hands {
    pub const NONE: Self = Self { far: Held { keys: [0; 8], buttons: 0, pads: [0; 2] }, until: 0, down: 0, pads: [false; 2], way: (0, 0), touched: 0 };

    /// Somebody at the TV set pressed something or let go.
    pub fn press(&mut self, down: bool, now: u64) {
        self.down = if down { self.down.saturating_add(1) } else { self.down.saturating_sub(1) };
        self.until = now + PAUSE_US;
        self.touched = self.touched.wrapping_add(down.into());
    }

    /// Whether anything is held on their pad. The reports of one that lies there don't count.
    pub fn pad(&mut self, player: usize, held: bool, now: u64) {
        let Some(pad) = self.pads.get_mut(player) else { return };
        if *pad || held {
            self.until = now + PAUSE_US;
        }
        self.touched = self.touched.wrapping_add((held && !*pad).into());
        *pad = held;
    }

    /// Their mouse went so far.
    pub fn mouse(&mut self, way: u32, now: u64) {
        if now > self.way.1 + SECOND_US {
            self.way = (0, now);
        }
        self.way.0 = self.way.0.saturating_add(way);
        if self.way.0 > SHAKES {
            self.until = now + PAUSE_US;
            self.touched = self.touched.wrapping_add(1);
        }
    }

    /// How long nobody from afar may press anything, in microseconds.
    pub fn paused(&self, now: u64) -> Option<u64> {
        if self.down > 0 || self.pads.contains(&true) {
            return Some(PAUSE_US);
        }
        self.until.checked_sub(now).filter(|left| *left > 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_person_goes_first() {
        let mut h = Hands::default();
        assert_eq!(h.paused(0), None);
        h.press(true, 1000);
        assert_eq!(h.paused(60_000_000), Some(PAUSE_US));
        h.press(false, 60_000_000);
        assert_eq!(h.paused(61_000_000), Some(PAUSE_US - 1_000_000));
        assert_eq!(h.paused(65_000_000), None);
        // One too many doesn't lock anybody out.
        h.press(false, 65_000_000);
        assert_eq!(h.paused(70_000_000), None);
    }

    #[test]
    fn what_only_lies_there_does_not_count() {
        let mut h = Hands::default();
        for n in 0..100 {
            h.pad(0, false, n * 10_000);
            h.mouse(1, n * 300_000);
        }
        assert_eq!(h.paused(30_000_000), None);
        h.pad(1, true, 30_000_000);
        assert!(h.paused(90_000_000).is_some());
        h.pad(1, false, 90_000_000);
        assert_eq!(h.paused(95_000_000), None);
        h.mouse(9, 96_000_000);
        assert!(h.paused(96_000_001).is_some());
    }

    #[test]
    fn knows_what_is_held() {
        let mut held = Held::default();
        [0xE1, 4, 0].iter().for_each(|u| held.key(*u, true));
        held.key(0, false);
        assert!(held.usages().eq([4, 0xE1]));
        held.button(2, true);
        held.button(1, false);
        assert_eq!(held.buttons, 4);
    }
}
