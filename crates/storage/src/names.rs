//! Names of volumes, as folders.

use alloc::{format, string::{String, ToString}, vec::Vec};

/// So many volumes keep their names after they are gone.
const REMEMBERED: usize = 64;

/// By this a volume is known when it comes back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Identity {
    pub serial: u32,
    pub blocks: u64,
    pub label: String,
}

impl Identity {
    pub fn hash(&self) -> u64 {
        let bytes = self.serial.to_le_bytes().into_iter().chain(self.blocks.to_le_bytes()).chain(self.label.bytes());
        bytes.fold(0xCBF2_9CE4_8422_2325, |h, b| (h ^ b as u64).wrapping_mul(0x0000_0100_0000_01B3))
    }
}

/// Who has which name. A volume that comes back gets the one it had, and nobody else ever gets it: whoever is still busy with what was
/// `/usb/STICK` a moment ago can't end up on another one.
#[derive(Default)]
pub struct Names {
    given: Vec<(Identity, String, bool)>,
}

/// What a folder may be called: like a file on a card.
fn proper(label: &str) -> String {
    let text: String = label.chars().map(|c| if c.is_control() || c == '\u{FFFD}' || "/\\:*?\"<>|".contains(c) { '_' } else { c }).collect();
    let text = text.trim_matches([' ', '.']);
    if text.is_empty() { "USB".to_string() } else { text.to_string() }
}

impl Names {
    /// The name, and the number of the volume: the same for the same one.
    pub fn give(&mut self, identity: &Identity) -> (usize, String) {
        // Two copies of one stick are alike, but not one.
        if let Some(i) = self.given.iter().position(|(who, _, used)| !used && who == identity) {
            self.given[i].2 = true;
            return (i, self.given[i].1.clone());
        }
        let name = proper(&identity.label);
        let mut new = name.clone();
        let mut n = 1;
        while self.given.iter().any(|(_, given, _)| given.eq_ignore_ascii_case(&new)) {
            n += 1;
            new = format!("{name} {n}");
        }
        let entry = (identity.clone(), new.clone(), true);
        // Numbers stay, so an old place is used again.
        let free = if self.given.len() < REMEMBERED { None } else { self.given.iter().position(|g| !g.2) };
        match free {
            Some(i) => {
                self.given[i] = entry;
                (i, new)
            }
            None => {
                self.given.push(entry);
                (self.given.len() - 1, new)
            }
        }
    }

    /// Whether somebody has or had this name.
    pub fn is_known(&self, name: &str) -> bool {
        self.given.iter().any(|(_, given, _)| given.eq_ignore_ascii_case(name))
    }

    /// The volume with this number doesn't exist any more: another one may have its name.
    pub fn forget(&mut self, number: usize) {
        if let Some(given) = self.given.get_mut(number) {
            *given = (Identity { serial: 0, blocks: 0, label: String::new() }, String::new(), false);
        }
    }

    /// The volume with this number is gone.
    pub fn take_back(&mut self, number: usize) {
        if let Some(given) = self.given.get_mut(number) {
            given.2 = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn who(label: &str, serial: u32) -> Identity {
        Identity { serial, blocks: 1000, label: label.into() }
    }

    #[test]
    fn names_are_unique_and_come_back() {
        let mut names = Names::default();
        let mut give = |label: &str, serial| names.give(&who(label, serial));
        assert_eq!([give("GAMES", 1), give("games", 2), give("", 3), give("A/B:C.", 4), give("GAMES", 1)].map(|n| n.1), ["GAMES", "games 2", "USB", "A_B_C", "GAMES 3"]);
        names.take_back(0);
        // Another one doesn't get what the first one had, that one does.
        assert_eq!((names.give(&who("GAMES", 9)).1.as_str(), names.give(&who("GAMES", 1))), ("GAMES 4", (0, "GAMES".to_string())));
        for i in 0..200 {
            let (n, _) = names.give(&who("X", 100 + i));
            names.take_back(n);
        }
        assert!(names.given.len() <= REMEMBERED + 1);
    }
}
