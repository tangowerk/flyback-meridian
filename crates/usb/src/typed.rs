//! Keys on their way to somebody who wants the whole keyboard: a home computer to type on.

/// Every key of all keyboards by its usage (page 7 of the HID usage tables; modifiers from 0xE0 on). Whoever takes them hears
/// of each key down and up in turn, and always ends up with what is held in truth, however long it didn't ask.
#[derive(Clone, Copy)]
pub struct Typed {
    waiting: [(u8, bool); 32],
    len: usize,
    /// What is held, and what was told of it: a bit for each usage.
    held: [u32; 8],
    told: [u32; 8],
    /// Ctrl+Alt+Del was held, and not all of it is let go yet.
    chord: bool,
}

/// Ctrl, Alt and Del: one of each two.
const CHORD: [[u8; 2]; 3] = [[0xE0, 0xE4], [0xE2, 0xE6], [0x4C, 0x63]];

fn set(keys: &mut [u32; 8], usage: u8, down: bool) {
    let bit = 1 << (usage % 32);
    let word = &mut keys[usage as usize / 32];
    *word = *word & !bit | if down { bit } else { 0 };
}

fn is_set(keys: &[u32; 8], usage: u8) -> bool {
    keys[usage as usize / 32] >> (usage % 32) & 1 != 0
}

impl Typed {
    pub const NONE: Self = Self { waiting: [(0, false); 32], len: 0, held: [0; 8], told: [0; 8], chord: false };

    pub fn push(&mut self, usage: u8, down: bool) {
        set(&mut self.held, usage, down);
        // Without room only what is held in the end counts.
        if let Some(place) = self.waiting.get_mut(self.len) {
            *place = (usage, down);
            self.len += 1;
        }
    }

    /// Calls `change` for every key that went down (true) or up since the last time, in their order.
    pub fn take(&mut self, mut change: impl FnMut(u8, bool)) {
        for i in 0..core::mem::take(&mut self.len) {
            let (usage, down) = self.waiting[i];
            self.tell(usage, down, &mut change);
        }
        if self.held != self.told {
            for usage in 0..=255 {
                self.tell(usage, self.is_held(usage), &mut change);
            }
        }
    }

    /// Only the first of those that wait, for whoever has to know what a mouse did between them.
    pub fn take_one(&mut self, mut change: impl FnMut(u8, bool)) {
        if self.len > 0 {
            let (usage, down) = self.waiting[0];
            self.waiting.copy_within(1..self.len, 0);
            self.len -= 1;
            self.tell(usage, down, &mut change);
        }
    }

    fn tell(&mut self, usage: u8, down: bool, change: &mut impl FnMut(u8, bool)) {
        if is_set(&self.told, usage) != down {
            set(&mut self.told, usage, down);
            change(usage, down);
        }
    }

    /// Forgets what was typed so far, for somebody who starts to listen. A key held now is only heard of when it goes up.
    pub fn forget(&mut self) {
        (self.len, self.told) = (0, self.held);
    }

    pub fn is_held(&self, usage: u8) -> bool {
        is_set(&self.held, usage)
    }

    /// Either Alt.
    pub fn is_alt(&self) -> bool {
        self.is_held(0xE2) || self.is_held(0xE6)
    }

    /// Ctrl and the left Windows key, which is the left Amiga key.
    pub fn is_amiga(&self) -> bool {
        (self.is_held(0xE0) || self.is_held(0xE4)) && self.is_held(0xE3)
    }

    /// Ctrl, Alt and Del together, of either side and the keypad too.
    pub fn is_reset(&self) -> bool {
        CHORD.iter().all(|two| two.iter().any(|&k| self.is_held(k)))
    }

    /// Whether they are together since the last `push`. Once only, however long they are held and however often one of them is pressed again, until
    /// all of them are let go.
    pub fn resets(&mut self) -> bool {
        let before = self.chord;
        self.chord = self.is_reset() || before && CHORD.iter().flatten().any(|&k| self.is_held(k));
        self.chord && !before
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn three_keys_reset() {
        let mut typed = Typed::NONE;
        for (usage, down, reset) in [(0xE0, true, false), (0x4C, true, false), (0xE6, true, true), (0x4C, false, false), (0x63, true, true), (0xE0, false, false)] {
            typed.push(usage, down);
            assert_eq!(typed.is_reset(), reset);
        }
    }

    #[test]
    fn they_reset_once() {
        let mut typed = Typed::NONE;
        let mut pushed = |usage, down| {
            typed.push(usage, down);
            typed.resets()
        };
        let mut count = |keys: &[(u8, bool)]| keys.iter().filter(|(usage, down)| pushed(*usage, *down)).count();
        // Held for long, with another key, and Del again and again.
        assert_eq!(count(&[(0xE0, true), (0xE2, true), (0x4C, true), (0x4C, true), (0x4C, true), (0x04, true), (0x63, true), (0x4C, false), (0x63, false), (0x4C, true), (0xE2, false), (0xE2, true)]), 1);
        // Not before the last one is let go.
        assert_eq!(count(&[(0x4C, false), (0xE2, false), (0xE2, true), (0x4C, true), (0x4C, false), (0xE2, false), (0xE0, false), (0x04, false)]), 0);
        assert_eq!(count(&[(0x4C, true), (0xE6, true), (0xE4, true), (0xE4, false)]), 1);
    }

    fn take(typed: &mut Typed) -> Vec<(u8, bool)> {
        let mut all = Vec::new();
        typed.take(|usage, down| all.push((usage, down)));
        all
    }

    #[test]
    fn keeps_the_order() {
        let mut t = Typed::NONE;
        for (usage, down) in [(0xE1, true), (4, true), (4, false), (4, true), (0xE1, false)] {
            t.push(usage, down);
        }
        assert!(t.is_held(4) && !t.is_held(0xE1));
        assert_eq!(take(&mut t), [(0xE1, true), (4, true), (4, false), (4, true), (0xE1, false)]);
        assert_eq!(take(&mut t), []);
    }

    #[test]
    fn one_after_the_other() {
        let mut t = Typed::NONE;
        for (usage, down) in [(4, true), (4, false), (5, true)] {
            t.push(usage, down);
        }
        let one = |t: &mut Typed| {
            let mut all = Vec::new();
            t.take_one(|usage, down| all.push((usage, down)));
            all
        };
        assert_eq!((one(&mut t), one(&mut t)), (vec![(4, true)], vec![(4, false)]));
        assert_eq!(take(&mut t), [(5, true)]);
        assert_eq!(one(&mut t), []);
    }

    #[test]
    fn nothing_sticks_when_too_much_waits() {
        let mut t = Typed::NONE;
        for _ in 0..40 {
            t.push(255, true);
            t.push(255, false);
        }
        t.push(0, true);
        let all = take(&mut t);
        assert_eq!(all.len(), 33);
        assert_eq!(all.last(), Some(&(0, true)));
        t.push(255, true);
        for _ in 0..40 {
            t.push(7, true);
        }
        t.push(255, false);
        assert_eq!(take(&mut t), [(255, true), (7, true), (255, false)]);
    }

    #[test]
    fn a_new_listener_hears_nothing_old() {
        let mut t = Typed::NONE;
        t.push(4, true);
        t.push(5, true);
        t.push(5, false);
        t.forget();
        assert_eq!(take(&mut t), []);
        t.push(4, false);
        assert_eq!(take(&mut t), [(4, false)]);
    }
}
