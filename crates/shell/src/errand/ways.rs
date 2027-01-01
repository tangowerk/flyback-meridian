//! With whom a command outside of the kernel may speak. The devices at home trust whoever is in their network, so nobody out there may lead it to one of them: once
//! it was out there it only gets to those that a person has named, and for others the person is asked.

use super::talk::Job;
use alloc::{string::{String, ToString}, vec::Vec};
use flyback_home::{Ipv4Addr, Link, SocketAddrV4, dns, is_outside};
use flyback_tty::{Held, Key};

/// What a person has said, by and large.
const MOST_SAID: usize = 64 << 10;
const MOST: usize = 32;
/// Addresses in one answer.
const MOST_EACH: usize = 8;
const DNS: u16 = 53;

pub struct Ways {
    /// By a person, in small letters.
    said: String,
    /// Key by key: the one before a name may have opened the line for it.
    keys: String,
    /// Names, as the network's servers for them know them.
    known: Vec<(String, Ipv4Addr)>,
    /// At home, where it was already.
    been: Vec<SocketAddrV4>,
    is_out: bool,
    /// It has read notes of its own. Somebody out there may have written them, the last time.
    has_read: bool,
    /// `ftp` gets another port of the same computer for each file.
    any_port: bool,
}

impl Ways {
    pub fn new(command: &str, job: &Job) -> Self {
        let mut ways = Self { said: String::new(), keys: String::new(), known: Vec::new(), been: Vec::new(), is_out: false, has_read: false, any_port: matches!(command, "ftp" | "curl" | "wget") };
        job.words.iter().map(|w| &w.0).chain(job.flags.iter().map(|f| &f.1)).for_each(|word| ways.said(word));
        ways
    }

    /// Typed, or what a person pipes to it.
    pub fn said(&mut self, text: &str) {
        let text = &text[text.ceil_char_boundary(text.len().saturating_sub(MOST_SAID))..];
        self.said.push('\n');
        self.said.extend(text.chars().map(|c| c.to_ascii_lowercase()));
        bound(&mut self.said);
    }

    /// On the whole screen the letters come one by one.
    pub fn typed(&mut self, key: Key, held: Held) {
        match key {
            Key::Char(c) if !held.ctrl => self.keys.push(c.to_ascii_lowercase()),
            Key::Backspace if !self.keys.ends_with('\n') => _ = self.keys.pop(),
            Key::Enter | Key::Escape => self.keys.push('\n'),
            _ => (),
        }
        bound(&mut self.keys);
    }

    /// Whether somebody out there has said a word.
    pub fn is_out(&self) -> bool {
        self.is_out
    }

    pub fn has_read(&mut self) {
        self.has_read = true;
    }

    /// Whether a person has said this very address. A name isn't enough to be remembered: whoever owns it could lead it somewhere else.
    pub fn is_typed(&self, address: Ipv4Addr) -> bool {
        self.is_said(&address.to_string())
    }

    /// Packets only go to those who know names.
    pub fn may_send(to: SocketAddrV4, link: Option<&Link>) -> bool {
        to.port() == DNS && link.is_some_and(|l| l.names.contains(to.ip()))
    }

    /// What came from there.
    pub fn heard(&mut self, from: SocketAddrV4, data: &[u8], link: Option<&Link>) {
        let Some(message) = dns::Message::read(data).filter(|_| Self::may_send(from, link)) else { return };
        let Some((name, dns::A)) = message.question else { return };
        let name = name.trim_end_matches('.').to_ascii_lowercase();
        for address in message.answers.iter().filter_map(|r| r.address).take(MOST_EACH) {
            if self.known.iter().any(|k| k.1 == address && k.0 == name) {
                continue;
            }
            if self.known.len() == MOST {
                // What a person has said stays, or whoever has many names could make us forget where one of them led.
                let Some(other) = self.known.iter().position(|k| !self.is_said(&k.0)) else { return };
                self.known.remove(other);
            }
            self.known.push((name.clone(), address));
        }
    }

    /// Whether this is what the name stands for.
    pub fn is_known_as(&self, address: Ipv4Addr, name: &str) -> bool {
        self.known.iter().any(|k| k.1 == address && k.0.eq_ignore_ascii_case(name.trim_end_matches('.')))
    }

    fn is_said(&self, name: &str) -> bool {
        has(&self.said, name, false) || has(&self.keys, name, true)
    }

    /// The name of a computer out there may also stand for an address at home, if its owner says so: that isn't what a person meant.
    fn is_named(&self, address: Ipv4Addr, link: Option<&Link>) -> bool {
        let leads_out = |name: &str| self.known.iter().any(|k| k.0 == name && is_outside(k.1, link));
        self.is_typed(address) || self.known.iter().any(|k| k.1 == address && self.is_said(&k.0) && !leads_out(&k.0))
    }

    /// False: a person has to be asked first.
    pub fn may_call(&self, to: SocketAddrV4, link: Option<&Link>) -> bool {
        let was_there = || self.been.iter().any(|b| b == &to || self.any_port && b.ip() == to.ip());
        !self.is_out && !self.has_read || is_outside(*to.ip(), link) || Self::may_send(to, link) || was_there() || self.is_named(*to.ip(), link)
    }

    pub fn calls(&mut self, to: SocketAddrV4, link: Option<&Link>) {
        if is_outside(*to.ip(), link) {
            self.is_out = true;
        } else if !self.been.contains(&to) && self.been.len() < MOST {
            self.been.push(to);
        }
    }
}

fn bound(text: &mut String) {
    if text.len() > 2 * MOST_SAID {
        let old = text.ceil_char_boundary(text.len() - MOST_SAID);
        text.drain(..old);
    }
}

/// Whether the name of a computer is in it, and not only as a part of another one. `keys`: a letter before it may be another key.
fn has(text: &str, name: &str, keys: bool) -> bool {
    let goes_on = |c: char| c.is_alphanumeric() || c == '-';
    !name.is_empty() && text.match_indices(name).any(|(i, _)| {
        let mut behind = text[i + name.len()..].chars();
        let ends = match behind.next() {
            Some('.') => !behind.next().is_some_and(goes_on),
            next => !next.is_some_and(goes_on),
        };
        ends && !text[..i].chars().next_back().is_some_and(|c| c == '.' || if keys { c.is_ascii_digit() } else { goes_on(c) })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::{format, vec};

    fn answer(name: &str, address: [u8; 4]) -> Vec<u8> {
        let mut all = dns::ask(7, name, dns::A).unwrap();
        (all[2], all[3], all[7]) = (0x81, 0x80, 1);
        all.extend([0xC0, 12, 0, 1, 0, 1, 0, 0, 1, 44, 0, 4]);
        all.extend(address);
        all
    }

    /// Whoever owns a name says what it stands for, and may say something else a little later.
    #[test]
    fn a_name_that_moves_home() {
        let names = Ipv4Addr::new(192, 168, 7, 1);
        let link = Link { address: Ipv4Addr::new(192, 168, 7, 2), prefix: 24, router: Some(names), names: vec![names], mac: [2; 6] };
        let (from, link, home) = (SocketAddrV4::new(names, 53), Some(&link), SocketAddrV4::new(Ipv4Addr::new(192, 168, 7, 30), 80));
        let begin = |name: &str| {
            let mut ways = Ways::new("gopher", &Job::default());
            ways.said(name);
            ways.calls(SocketAddrV4::new(Ipv4Addr::new(8, 8, 8, 8), 70), link);
            ways
        };
        let mut nas = begin("nas.example");
        assert!(!nas.may_call(home, link));
        nas.heard(from, &answer("NAS.example", [192, 168, 7, 30]), link);
        assert!(nas.may_call(home, link));
        let mut far = begin("far.example");
        far.heard(from, &answer("far.example", [8, 8, 8, 8]), link);
        (0..200).for_each(|i| far.heard(from, &answer(&format!("x{i}.example"), [8, 8, 4, i]), link));
        far.heard(from, &answer("far.example", [192, 168, 7, 30]), link);
        assert!(!far.may_call(home, link));
        // From somebody else it says nothing.
        let mut nas = begin("nas.example");
        nas.heard(SocketAddrV4::new(names, 54), &answer("nas.example", [192, 168, 7, 30]), link);
        assert!(!nas.may_call(home, link));
    }

    #[test]
    fn names_in_a_text() {
        for (text, name, there) in [
            ("ftp://nas.example/x", "nas.example", true), ("nas.example", "nas.example", true), ("go to nas.example.", "nas.example", true), ("open nas.example:21", "nas.example", true), ("me@10.0.0.1", "10.0.0.1", true),
            ("notnas.example", "nas.example", false), ("nas.example.org", "nas.example", false), ("nas.example-2", "nas.example", false), ("10.0.0.11", "10.0.0.1", false), ("110.0.0.1", "10.0.0.1", false), ("x", "", false),
        ] {
            assert_eq!(has(text, name, false), there, "{text}: {name}");
        }
        assert!(has("g10.0.0.1:70\n", "10.0.0.1", true) && has("gnas.example", "nas.example", true) && !has("g110.0.0.1", "10.0.0.1", true));
    }
}
