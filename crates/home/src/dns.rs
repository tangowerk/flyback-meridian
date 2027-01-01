//! Questions for names (DNS), and what the answers say. Only the packets: others send them.

use alloc::{format, string::String, vec::Vec};
use core::net::{Ipv4Addr, Ipv6Addr};

pub const A: u16 = 1;
pub const PTR: u16 = 12;
const KINDS: [(&str, u16); 12] =
    [("A", A), ("NS", 2), ("CNAME", 5), ("SOA", 6), ("PTR", PTR), ("MX", 15), ("TXT", 16), ("AAAA", 28), ("SRV", 33), ("DS", 43), ("CAA", 257), ("ANY", 255)];
const FAULTS: [&str; 6] = ["NOERROR", "FORMERR", "SERVFAIL", "NXDOMAIN", "NOTIMP", "REFUSED"];
const FLAGS: [(&str, u16); 6] = [("qr", 0x8000), ("aa", 0x0400), ("tc", 0x0200), ("rd", 0x0100), ("ra", 0x0080), ("ad", 0x0020)];

fn same(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    pub name: String,
    pub kind: u16,
    /// Seconds.
    pub life: u32,
    pub data: String,
    pub address: Option<Ipv4Addr>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Message {
    pub id: u16,
    flags: u16,
    pub question: Option<(String, u16)>,
    pub answers: Vec<Record>,
    pub authority: Vec<Record>,
    pub more: Vec<Record>,
}

pub fn kind(name: &str) -> Option<u16> {
    KINDS.iter().find(|k| same(k.0, name)).map(|k| k.1)
}

pub fn kind_name(kind: u16) -> String {
    KINDS.iter().find(|k| k.1 == kind).map_or_else(|| format!("TYPE{kind}"), |k| k.0.into())
}

/// The name under which the name of an address is found.
pub fn reverse(address: Ipv4Addr) -> String {
    let [a, b, c, d] = address.octets();
    format!("{d}.{c}.{b}.{a}.in-addr.arpa")
}

/// `None`: no name can be like this.
pub fn ask(id: u16, name: &str, kind: u16) -> Option<Vec<u8>> {
    let mut out = Vec::from(id.to_be_bytes());
    // One question, and the server shall find out whatever it takes.
    out.extend([1, 0, 0, 1, 0, 0, 0, 0, 0, 0]);
    let name = name.strip_suffix('.').unwrap_or(name);
    if name.len() > 253 {
        return None;
    }
    for label in name.split('.').filter(|_| !name.is_empty()) {
        if label.is_empty() || label.len() > 63 || !label.bytes().all(|b| b.is_ascii_graphic()) {
            return None;
        }
        out.push(label.len() as u8);
        out.extend(label.bytes());
    }
    out.push(0);
    out.extend(kind.to_be_bytes());
    out.extend([0, 1]);
    Some(out)
}

struct Reader<'a> {
    all: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn bytes(&mut self, n: usize) -> Option<&'a [u8]> {
        let bytes = self.all.get(self.at..self.at.checked_add(n)?)?;
        self.at += n;
        Some(bytes)
    }

    fn short(&mut self) -> Option<u16> {
        Some(u16::from_be_bytes(self.bytes(2)?.try_into().ok()?))
    }

    fn long(&mut self) -> Option<u32> {
        Some(u32::from_be_bytes(self.bytes(4)?.try_into().ok()?))
    }

    /// Parts of it may stand somewhere before.
    fn name(&mut self) -> Option<String> {
        let mut name = String::new();
        let mut back = None;
        // Each leads further to the front, so it ends.
        let mut limit = self.at;
        loop {
            let n = self.bytes(1)?[0] as usize;
            match n {
                0 => break,
                1..64 => {
                    name += &letters(self.bytes(n)?, ".");
                    name.push('.');
                }
                0xC0.. => {
                    let to = (n & 0x3F) << 8 | self.bytes(1)?[0] as usize;
                    if to >= limit {
                        return None;
                    }
                    back = back.or(Some(self.at));
                    (self.at, limit) = (to, to);
                }
                _ => return None,
            }
            if name.len() > 1100 {
                return None;
            }
        }
        self.at = back.unwrap_or(self.at);
        Some(if name.is_empty() { ".".into() } else { name })
    }

    fn record(&mut self) -> Option<Record> {
        let (name, kind, _, life, len) = (self.name()?, self.short()?, self.short()?, self.long()?, self.short()? as usize);
        let end = self.at + len;
        let raw = self.all.get(self.at..end)?;
        let mut address = None;
        let data = match kind {
            A => {
                let a = Ipv4Addr::from(<[u8; 4]>::try_from(raw).ok()?);
                address = Some(a);
                format!("{a}")
            }
            28 => format!("{}", Ipv6Addr::from(<[u8; 16]>::try_from(raw).ok()?)),
            2 | 5 | PTR => self.name()?,
            15 => format!("{} {}", self.short()?, self.name()?),
            6 => format!("{} {} {} {} {} {} {}", self.name()?, self.name()?, self.long()?, self.long()?, self.long()?, self.long()?, self.long()?),
            33 => format!("{} {} {} {}", self.short()?, self.short()?, self.short()?, self.name()?),
            16 => {
                let mut texts = Vec::new();
                while self.at < end {
                    let n = self.bytes(1)?[0] as usize;
                    texts.push(format!("\"{}\"", letters(self.bytes(n)?, "\"")));
                }
                texts.join(" ")
            }
            257 => {
                let (flags, n) = (self.bytes(1)?[0], self.bytes(1)?[0] as usize);
                let tag = letters(self.bytes(n)?, "");
                format!("{flags} {tag} \"{}\"", letters(self.all.get(self.at..end)?, "\""))
            }
            _ => raw.iter().map(|b| format!("{b:02x}")).collect(),
        };
        // What it says of itself has to stay within it.
        if self.at > end {
            return None;
        }
        self.at = end;
        Some(Record { name, kind, life, data, address })
    }
}

fn letters(bytes: &[u8], special: &str) -> String {
    let mut out = String::new();
    for b in bytes {
        match *b as char {
            c if special.contains(c) || c == '\\' => out.extend(['\\', c]),
            c @ ' '..='~' => out.push(c),
            _ => out += &format!("\\{b:03}"),
        }
    }
    out
}

impl Message {
    /// `None`: that is no answer.
    pub fn read(all: &[u8]) -> Option<Self> {
        let mut r = Reader { all, at: 0 };
        let mut m = Self { id: r.short()?, flags: r.short()?, ..Self::default() };
        let counts = [r.short()?, r.short()?, r.short()?, r.short()?];
        if m.flags & 0x8000 == 0 {
            return None;
        }
        for _ in 0..counts[0] {
            let asked = (r.name()?, r.short()?);
            r.short()?;
            m.question.get_or_insert(asked);
        }
        let mut parts = [Vec::new(), Vec::new(), Vec::new()];
        'all: for (count, part) in counts[1..].iter().zip(&mut parts) {
            for _ in 0..*count {
                match r.record() {
                    // Not a thing of its own, only how it is spoken.
                    Some(record) if record.kind == 41 => (),
                    Some(record) => part.push(record),
                    // The rest didn't fit.
                    None if m.flags & 0x0200 != 0 => break 'all,
                    None => return None,
                }
            }
        }
        [m.answers, m.authority, m.more] = parts;
        Some(m)
    }

    /// Whether it belongs to this question.
    pub fn answers(&self, id: u16, name: &str, kind: u16) -> bool {
        let bare = |n: &str| String::from(n.strip_suffix('.').unwrap_or(n));
        self.id == id && self.question.as_ref().is_none_or(|q| q.1 == kind && same(&bare(&q.0), &bare(name)))
    }

    /// There was more than fits into a packet.
    pub fn is_cut(&self) -> bool {
        self.flags & 0x0200 != 0
    }

    pub fn fault(&self) -> String {
        let n = self.flags & 15;
        FAULTS.get(n as usize).map_or_else(|| format!("RCODE{n}"), |f| (*f).into())
    }

    pub fn is_unknown(&self) -> bool {
        self.flags & 15 == 3
    }

    pub fn is_good(&self) -> bool {
        self.flags & 15 == 0
    }

    pub fn flag_names(&self) -> String {
        FLAGS.iter().filter(|f| self.flags & f.1 != 0).map(|f| f.0).collect::<Vec<_>>().join(" ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(count: u8, records: &[u8]) -> Vec<u8> {
        let mut all = ask(7, "a.example", A).unwrap();
        (all[2], all[3], all[7]) = (0x81, 0x80, count);
        all.extend(records);
        all
    }

    #[test]
    fn names_that_point_back() {
        let all = answer(2, &[0xC0, 12, 0, 5, 0, 1, 0, 0, 0, 60, 0, 4, 1, b'b', 0xC0, 14, 0xC0, 39, 0, 1, 0, 1, 0, 0, 0, 60, 0, 4, 192, 0, 2, 1]);
        let m = Message::read(&all).unwrap();
        assert!(m.answers(7, "A.Example.", A) && !m.answers(8, "a.example", A) && !m.answers(7, "b.example", A));
        assert_eq!((m.answers[0].name.as_str(), m.answers[0].data.as_str()), ("a.example.", "b.example."));
        assert_eq!((m.answers[1].name.as_str(), m.answers[1].address), ("b.example.", Some(Ipv4Addr::new(192, 0, 2, 1))));
    }

    #[test]
    fn nothing_makes_it_fall() {
        // A name that points to itself.
        assert_eq!(Message::read(&answer(1, &[0xC0, 27, 0, 1, 0, 1, 0, 0, 0, 0, 0, 0])), None);
        let good = answer(2, &[0xC0, 12, 0, 16, 0, 1, 0, 0, 0, 60, 0, 4, 3, b'"', 200, b'c', 0xC0, 12, 1, 1, 0, 1, 0, 0, 0, 60, 0, 9, 0, 5, b'i', b's', b's', b'u', b'e', b'x', b'y']);
        let m = Message::read(&good).unwrap();
        assert_eq!((m.answers[0].data.as_str(), m.answers[1].data.as_str()), ("\"\\\"\\200c\"", "0 issue \"xy\""));
        for i in 0..good.len() {
            let _ = Message::read(&good[..i]);
            for b in 0..=255 {
                let mut bad = good.clone();
                bad[i] = b;
                let _ = Message::read(&bad);
            }
        }
    }

    #[test]
    fn what_can_be_no_name() {
        assert!(["a..b", "ä.de", "a b"].iter().all(|n| ask(1, n, A).is_none()) && ask(1, &"x".repeat(64), A).is_none());
        assert!(ask(1, ".", 2).is_some() && ask(1, "a.de.", A) == ask(1, "a.de", A));
    }
}
