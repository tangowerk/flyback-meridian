//! Wi-Fi: the shell and the menu say what it should do, the kernel has it done, and `crates/remote` keeps the networks with their passwords on the card.

use alloc::{string::String, vec::Vec};

/// What a person wants of it.
#[derive(Clone, PartialEq, Eq)]
pub enum Tune {
    /// What is around: `Wifi::near`, and `Wifi::looked` once that is all.
    Look,
    /// It is kept only once that has worked.
    Join(Kept),
    /// Out of the one that we are in.
    Leave,
}

/// A network in reach. Only for the person at the device: these are the neighbours'.
#[derive(Clone, PartialEq, Eq)]
pub struct Wave {
    pub name: String,
    /// In dBm: -40 is beside us, -90 far away.
    pub strength: i8,
    pub channel: u8,
    /// How it is closed, in a word: `open`, `WPA2` ...
    pub lock: &'static str,
    pub needs_password: bool,
    /// We can get in, with the password.
    pub is_ours: bool,
}

/// A network that we go to by ourselves.
#[derive(Clone, PartialEq, Eq)]
pub struct Kept {
    pub name: String,
    /// Empty for an open one. Nobody gets to see it again.
    pub password: String,
}

/// So many are kept: the last one comes first.
const MOST: usize = 32;
const NAME: usize = 32;

#[derive(Clone, Default, PartialEq, Eq)]
pub struct Wifi {
    /// How it is, in words. Empty: off.
    pub state: String,
    /// The chip works.
    pub works: bool,
    pub tune: Option<Tune>,
    pub near: Vec<Wave>,
    /// `near` is complete.
    pub looked: bool,
    pub kept: Vec<Kept>,
    /// The network that we are in.
    pub inside: Option<String>,
    /// Joining has worked. For whoever wanted that, who sets it back before.
    pub done: bool,
    /// With which network joining went wrong the last time, and why.
    pub why: Option<(String, String)>,
    /// `kept` was read from the card.
    pub known: bool,
    /// `kept` is to be written to the card.
    pub changed: bool,
}

impl Wifi {
    /// As the card has them: a name, a tab and the password in each line.
    pub fn read(&mut self, text: &str) {
        let line = |l: &str| {
            let (name, password) = l.split_once('\t')?;
            (is_name(name) && (password.is_empty() || is_password(password))).then(|| Kept { name: name.into(), password: password.into() })
        };
        self.kept = text.lines().filter_map(line).take(MOST).collect();
    }

    pub fn text(&self) -> String {
        self.kept.iter().flat_map(|k| [&k.name, "\t", &k.password, "\n"]).collect()
    }

    /// From now on this one, with this password, before all others.
    pub fn keep(&mut self, name: &str, password: &str) {
        self.kept.retain(|k| k.name != name);
        self.kept.insert(0, Kept { name: name.into(), password: password.into() });
        self.kept.truncate(MOST);
        self.changed = true;
    }

    /// Whether there was one.
    pub fn forget(&mut self, name: &str) -> bool {
        let before = self.kept.len();
        self.kept.retain(|k| k.name != name);
        self.changed |= self.kept.len() != before;
        self.kept.len() != before
    }
}

/// Whether a network can be called like this.
pub fn is_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= NAME && !name.chars().any(char::is_control)
}

/// As WPA2 wants it.
pub fn is_password(password: &str) -> bool {
    (8..=63).contains(&password.len()) && password.bytes().all(|b| (b' '..=b'~').contains(&b))
}

impl core::fmt::Debug for Wifi {
    /// Without names and passwords.
    fn fmt(&self, f: &mut core::fmt::Formatter) -> core::fmt::Result {
        write!(f, "{}, {} near, {} kept, inside {}", self.state, self.near.len(), self.kept.len(), self.inside.is_some())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::format;

    #[test]
    fn comes_back_as_written() {
        let mut w = Wifi::default();
        w.keep("Cafe am Eck", "");
        w.keep("Home Net", "a b\\c\"d'e#");
        w.keep("Cafe am Eck", "12345678");
        assert!(w.changed);
        let text = w.text();
        assert_eq!(text, "Cafe am Eck\t12345678\nHome Net\ta b\\c\"d'e#\n");
        let mut again = Wifi::default();
        again.read(&text);
        assert!(again.kept == w.kept && !again.changed);
        assert!(again.forget("Home Net") && !again.forget("Home Net") && again.kept.len() == 1);
        assert!(!format!("{again:?}").contains("Cafe"));
        // A damaged file has fewer.
        again.read("nonsense\n\t12345678\na\tshort\nb\t12345678\nc\x1B\t12345678\n");
        assert_eq!(again.text(), "b\t12345678\n");
    }
}
