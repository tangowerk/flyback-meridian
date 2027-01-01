//! Where Stan gets his words from: a computer in the network at home that has a language model. The shell sets it, `crates/remote` keeps it on the card.

use alloc::{format, string::String};

/// Keys of such servers have a few dozen letters, some a few hundred.
const LONGEST_KEY: usize = 2000;
const LONGEST: usize = 400;

#[derive(Clone, Default, PartialEq, Eq)]
pub struct Stan {
    /// `http://192.0.2.7:8000/v1`. Empty: there is none, and nobody hears of him.
    pub address: String,
    /// Empty: the first one that the server has.
    pub model: String,
    /// Nobody gets to see it again. Empty: the server wants none.
    pub key: String,
    /// Where he searches the web, `http://192.0.2.7:8888/search`. Empty: nowhere.
    pub search: String,
    /// Somebody has switched him off.
    pub off: bool,
    /// It was read from the card.
    pub known: bool,
    /// It is to be written to the card.
    pub changed: bool,
}

impl Stan {
    /// As the card has it: `name: value` in each line.
    pub fn read(&mut self, text: &str) {
        let get = |name: &str| text.lines().filter_map(|l| l.split_once(": ")).find(|l| l.0 == name).map_or("", |l| l.1.trim());
        let good = |value: &str, most| value.len() <= most && !value.chars().any(char::is_control);
        let (address, model, key, search) = (get("address"), get("model"), get("key"), get("search"));
        self.search = if good(search, LONGEST) { search.into() } else { String::new() };
        if good(address, LONGEST) && good(model, LONGEST) {
            (self.address, self.model) = (address.into(), model.into());
            self.key = if is_key(key) { key.into() } else { String::new() };
        }
        self.off = get("state") == "off";
    }

    pub fn text(&self) -> String {
        format!("address: {}\nmodel: {}\nkey: {}\nsearch: {}\nstate: {}\n", self.address, self.model, self.key, self.search, if self.off { "off" } else { "on" })
    }

    /// Whether somebody can ask him.
    pub fn is_here(&self) -> bool {
        !self.address.is_empty() && !self.off
    }

    /// The key was for the one before: another computer never gets it.
    pub fn lead_to(&mut self, address: String) {
        if address != self.address {
            (self.model, self.key) = (String::new(), String::new());
        }
        (self.address, self.off, self.changed) = (address, false, true);
    }
}

/// Whether it can be one: it stands in a line of its own in the question to the server.
pub fn is_key(key: &str) -> bool {
    (1..=LONGEST_KEY).contains(&key.len()) && key.bytes().all(|b| b.is_ascii_graphic())
}

/// Whether a model can be called like this.
pub fn is_model(name: &str) -> bool {
    (1..=LONGEST).contains(&name.len()) && !name.chars().any(char::is_control)
}

impl core::fmt::Debug for Stan {
    /// Without the key, and without the place.
    fn fmt(&self, f: &mut core::fmt::Formatter) -> core::fmt::Result {
        write!(f, "here {}, key {}", self.is_here(), !self.key.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comes_back_as_written() {
        let mut s = Stan::default();
        assert!(!s.is_here());
        s.lead_to("http://192.0.2.7:8000/v1".into());
        (s.model, s.key, s.search) = ("small: one".into(), "made-up_key=1".into(), "http://192.0.2.9:8888/search".into());
        assert!(s.is_here() && s.changed);
        let mut again = Stan::default();
        again.read(&s.text());
        again.changed = true;
        assert!(again == s);
        assert!(!format!("{s:?}").contains("made-up") && !format!("{s:?}").contains("192"));
        again.off = true;
        s.read(&again.text());
        assert!(s.off && !s.is_here());
        // Somebody else doesn't get it.
        again.lead_to("http://192.0.2.8/v1".into());
        assert!(again.key.is_empty() && again.model.is_empty() && !again.off);
    }

    #[test]
    fn damaged() {
        let mut s = Stan::default();
        for text in ["", "address", "key: a b", "address: \x1b", "\n\n: \n", "state: off"] {
            s.read(text);
            assert!(s.key.is_empty() && s.address.is_empty() && !s.is_here(), "{text}");
        }
        for (key, good) in [("a", true), ("", false), ("a b", false), ("a\r\nHost: b", false), ("ä", false), (&*"x".repeat(2000), true), (&*"x".repeat(2001), false)] {
            assert_eq!(is_key(key), good, "{key}");
        }
    }
}
