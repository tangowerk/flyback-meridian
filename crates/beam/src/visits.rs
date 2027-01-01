//! Devices in the network at home that a command with notes of its own may call again without a question: a person has typed that address, or has agreed when
//! the shell asked. It isn't in those notes, as whoever took the command over from out there could write into them.

use alloc::{collections::VecDeque, format, string::String};
use core::net::SocketAddrV4;

/// The oldest one goes.
const MOST: usize = 64;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Visits {
    /// Which command, and where.
    all: VecDeque<(String, SocketAddrV4)>,
    /// They are to be written to the card.
    pub changed: bool,
}

impl Visits {
    pub fn has(&self, command: &str, to: SocketAddrV4) -> bool {
        self.all.iter().any(|v| v.0 == command && v.1 == to)
    }

    pub fn allow(&mut self, command: &str, to: SocketAddrV4) {
        self.changed |= self.add(command, to);
    }

    fn add(&mut self, command: &str, to: SocketAddrV4) -> bool {
        if self.has(command, to) {
            return false;
        }
        if self.all.len() == MOST {
            self.all.pop_front();
        }
        self.all.push_back((command.into(), to));
        true
    }

    /// Lines like `news 192.0.2.7:119`. Whatever else is there is left out.
    pub fn read(&mut self, text: &str) {
        for (command, to) in text.lines().filter_map(|l| l.trim().split_once(' ')) {
            if let Ok(to) = to.parse() {
                self.add(command, to);
            }
        }
    }

    pub fn text(&self) -> String {
        self.all.iter().map(|(command, to)| format!("{command} {to}\n")).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_line_each() {
        let mut v = Visits::default();
        let to = |n: u8| SocketAddrV4::new([192, 0, 2, n].into(), 119);
        v.read("news 192.0.2.7:119\r\nnews 192.0.2.7:119\nirc 192.0.2.7\n\nirc x:1\n#\n");
        assert_eq!((v.text().as_str(), v.changed), ("news 192.0.2.7:119\n", false));
        assert!(v.has("news", to(7)) && !v.has("irc", to(7)) && !v.has("news", to(8)));
        v.allow("news", to(7));
        assert!(!v.changed);
        (0..=u8::MAX).for_each(|n| v.allow("irc", to(n)));
        assert!(v.changed && v.all.len() == MOST && v.has("irc", to(255)) && !v.has("news", to(7)));
    }
}
