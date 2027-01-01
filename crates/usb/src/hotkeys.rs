//! Flyback's own hotkeys of a keyboard. All of them begin with the key with the window (Super), and nobody else hears of that key: it is held before
//! the other one, when nobody can know yet what will come. So all other keys are free for whatever is in front.

/// Both of them, left and right.
const SUPER: [u8; 2] = [0xE3, 0xE7];
/// Tab, Escape, space, F1, F10, page up, page down, end.
const OURS: [u8; 8] = [0x2B, 0x29, 0x2C, 0x3A, 0x43, 0x4B, 0x4E, 0x4D];

/// Whose a key is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Whose {
    /// Of what is in front, as if there were no hotkeys.
    Theirs,
    /// One of the hotkeys.
    Flybacks,
    /// The key with the window itself, or one that means nothing with it.
    Nobodys,
}

#[derive(Clone, Copy)]
pub struct Hotkeys {
    held: u8,
    /// Went down with it: whatever is let go first, nobody hears of these until they went up. A bit for each usage.
    kept: [u32; 8],
}

impl Hotkeys {
    pub const NONE: Self = Self { held: 0, kept: [0; 8] };

    /// For each key that goes down or up. `passes`: what is in front has such a key itself, as an Amiga and a Macintosh: it hears of all but the hotkeys.
    pub fn whose(&mut self, usage: u8, down: bool, passes: bool) -> Whose {
        if let Some(i) = SUPER.iter().position(|s| *s == usage) {
            self.held = self.held & !(1 << i) | (down as u8) << i;
            // Whoever heard of it going down hears of it going up, also behind something else by then.
            return if passes || !down { Whose::Theirs } else { Whose::Nobodys };
        }
        let (word, bit) = (usage as usize / 32, 1 << (usage % 32));
        let is_ours = OURS.contains(&usage);
        if !down {
            let was_kept = self.kept[word] & bit != 0;
            self.kept[word] &= !bit;
            return match was_kept {
                true if is_ours => Whose::Flybacks,
                true => Whose::Nobodys,
                false => Whose::Theirs,
            };
        }
        // Ctrl, Shift and Alt stay what they are: Ctrl+Alt+Del has to work whatever is held.
        if self.held == 0 || matches!(usage, 0xE0..=0xE7) || passes && !is_ours {
            return Whose::Theirs;
        }
        self.kept[word] |= bit;
        if is_ours { Whose::Flybacks } else { Whose::Nobodys }
    }
}

#[cfg(test)]
mod tests {
    use super::{Hotkeys, Whose, Whose::*};

    fn all(keys: &mut Hotkeys, passes: bool, what: &[(u8, bool)]) -> Vec<Whose> {
        what.iter().map(|(usage, down)| keys.whose(*usage, *down, passes)).collect()
    }

    #[test]
    fn nobody_hears_of_them() {
        let mut keys = Hotkeys::NONE;
        // Super, Tab, Tab, A; then Tab alone.
        let pressed = [(0xE3, true), (0x2B, true), (0x2B, false), (0x2B, true), (0x2B, false), (4, true), (4, false), (0xE3, false), (0x2B, true), (0x2B, false)];
        assert_eq!(all(&mut keys, false, &pressed), [Nobodys, Flybacks, Flybacks, Flybacks, Flybacks, Nobodys, Nobodys, Theirs, Theirs, Theirs]);
    }

    #[test]
    fn an_amiga_has_its_key() {
        let mut keys = Hotkeys::NONE;
        // With M it is the Amiga's own, with Escape it is Flyback's, with either of the two.
        assert_eq!(all(&mut keys, true, &[(0xE7, true), (0x10, true), (0x10, false), (0x29, true), (0x29, false), (0xE7, false)]), [Theirs, Theirs, Theirs, Flybacks, Flybacks, Theirs]);
        // F1 alone is its own, too.
        assert_eq!(all(&mut keys, true, &[(0x3A, true), (0x3A, false), (0xE3, true), (0x3A, true), (0x3A, false)]), [Theirs, Theirs, Theirs, Flybacks, Flybacks]);
    }

    #[test]
    fn whatever_is_let_go_first() {
        let mut keys = Hotkeys::NONE;
        assert_eq!(all(&mut keys, false, &[(0xE3, true), (0x4B, true), (4, true), (0xE3, false), (0x4B, false), (4, false), (4, true)]), [Nobodys, Flybacks, Nobodys, Theirs, Flybacks, Nobodys, Theirs]);
        // One that was held before it went down stays with whoever heard of it, and one of two is enough.
        assert_eq!(all(&mut keys, false, &[(4, false), (5, true), (0xE3, true), (5, false), (0xE7, true), (0xE3, false), (0x2C, true)]), [Theirs, Theirs, Nobodys, Theirs, Nobodys, Theirs, Flybacks]);
    }

    #[test]
    fn the_three_keys_always_restart() {
        let mut keys = Hotkeys::NONE;
        assert_eq!(all(&mut keys, false, &[(0xE0, true), (0xE2, true), (0x4C, true)]), [Theirs; 3]);
    }
}
