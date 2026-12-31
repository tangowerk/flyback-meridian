//! The list of `dial`, a line for each: `Name: telnet [-t petscii] address [port]`. A program on an old machine may only take digits, so the names in it can be
//! dialled like a telephone number, too.

use alloc::{string::{String, ToString}, vec::Vec};

use crate::course::key;

/// Where telnet is at home.
const TELNET: u16 = 23;
/// Of a name in the network.
const LONGEST: usize = 253;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub host: String,
    pub port: u16,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Entry {
    name: String,
    target: Target,
}

/// Where a number leads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Dialled {
    /// Into the list: a person has written this address there.
    Listed(Target),
    /// It is an address itself, and nobody knows whose.
    Typed(Target),
    /// There is no such number.
    Wrong,
}

#[derive(Clone, Debug, Default)]
pub struct Book(Vec<Entry>);

impl Target {
    /// `name`, `name:port`, `name port` or `name,port`.
    fn read(text: &str) -> Option<Self> {
        let mut parts = text.split([' ', ':', ',']).filter(|p| !p.is_empty());
        let (host, port) = (parts.next()?, parts.next());
        let port = port.map_or(Some(TELNET), |p| p.parse().ok().filter(|p| *p > 0))?;
        let good = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_');
        let is_name = host.len() <= LONGEST && host.bytes().all(good) && host.bytes().any(|b| b.is_ascii_alphanumeric()) && parts.next().is_none();
        is_name.then(|| Self { host: host.to_ascii_lowercase(), port })
    }
}

/// The address in a command of the list. Another one than telnet has none that a modem could call.
fn telnet(line: &str) -> Option<Target> {
    let mut words = line.split_whitespace();
    if words.next()? != "telnet" {
        return None;
    }
    let (mut place, mut port) = (String::new(), None);
    while let Some(word) = words.next() {
        match word.strip_prefix('-') {
            Some("e") => (),
            // The others have a value, right behind them or as the next word.
            Some(option) => {
                let value = if option.len() > 1 { option.get(1..)? } else { words.next()? };
                if option.starts_with('p') {
                    port = Some(value);
                }
            }
            None => {
                place += word;
                place.push(' ');
            }
        }
    }
    if let Some(port) = port {
        place += port;
    }
    Target::read(&place)
}

impl Book {
    pub fn read(text: &str) -> Self {
        Self(text.lines().filter_map(|line| {
            let (name, line) = line.split_once(':')?;
            let name = name.trim();
            (!name.is_empty() && !name.starts_with('#')).then_some(())?;
            Some(Entry { name: name.to_string(), target: telnet(line)? })
        }).collect())
    }

    /// `number`: what stood behind `ATD`, in small letters.
    pub fn find(&self, number: &str) -> Dialled {
        let number = number.trim();
        let listed = |e: &Entry| Dialled::Listed(e.target.clone());
        if let Some(e) = self.0.iter().find(|e| e.name.eq_ignore_ascii_case(number)) {
            return listed(e);
        }
        if !number.contains('.') && number.bytes().all(|b| b.is_ascii_digit() || b" -()/+#*".contains(&b)) {
            return self.number(&number.chars().filter(char::is_ascii_digit).collect::<String>());
        }
        if let Some(target) = Target::read(number) {
            let is_listed = self.0.iter().any(|e| e.target == target);
            if is_listed || target.host.contains('.') {
                return if is_listed { Dialled::Listed(target) } else { Dialled::Typed(target) };
            }
        }
        // The beginning of a name, if there is only one like it.
        let mut same = self.0.iter().filter(|e| e.name.get(..number.len()).is_some_and(|n| n.eq_ignore_ascii_case(number)));
        match (same.next(), same.next()) {
            (Some(e), None) if !number.is_empty() => listed(e),
            _ => Target::read(number).map_or(Dialled::Wrong, Dialled::Typed),
        }
    }

    /// First the digits that stand in a name, then those on whose keys its letters are, then its place in the list, then an address with three digits for each of its
    /// four numbers.
    fn number(&self, digits: &str) -> Dialled {
        let is = |f: &dyn Fn(&Entry) -> String| self.0.iter().find(|e| !digits.is_empty() && f(e) == digits);
        let place = || self.0.get(digits.parse::<usize>().ok()?.checked_sub(1)?).filter(|_| digits.len() < 4);
        let found = is(&|e| Some(e.name.chars().filter(char::is_ascii_digit).collect()).filter(|d: &String| d.len() > 2).unwrap_or_default())
            .or_else(|| is(&|e| e.name.chars().filter_map(key).map(char::from).collect()))
            .or_else(place);
        if let Some(e) = found {
            return Dialled::Listed(e.target.clone());
        }
        let parts: Option<Vec<u8>> = (digits.len() == 12).then(|| digits.as_bytes().chunks(3).map(|c| core::str::from_utf8(c).ok()?.parse().ok()).collect()).flatten();
        let Some([a, b, c, d]) = parts.as_deref() else { return Dialled::Wrong };
        let target = Target { host: alloc::format!("{a}.{b}.{c}.{d}"), port: TELNET };
        if self.0.iter().any(|e| e.target == target) { Dialled::Listed(target) } else { Dialled::Typed(target) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: &str = "# Who dial calls\nMy BBS: telnet -t petscii bbs.example 6400\nHome box: telnet -p 2323 -e 192.0.2.9\nCave 555-0199: telnet cave.example:99\nshell: ssh me@host.example\nbroken\n: telnet x.example\nbad: telnet a.example 99999\n";

    #[test]
    fn names_and_numbers() {
        let book = Book::read(LIST);
        assert_eq!(book.0.len(), 3);
        let to = |host: &str, port| Target { host: host.into(), port };
        let mine = Dialled::Listed(to("bbs.example", 6400));
        // My BBS on the keys of a telephone is 69227, and it is the first one.
        for number in ["my bbs", "MY BBS", "my", "69227", "6-9227", "1", "bbs.example:6400", "bbs.example 6400"] {
            assert_eq!(book.find(number), mine, "{number}");
        }
        for number in ["5550199", "(555) 0199", "cave.example,99", "3"] {
            assert_eq!(book.find(number), Dialled::Listed(to("cave.example", 99)), "{number}");
        }
        assert_eq!(book.find("192.0.2.9:2323"), Dialled::Listed(to("192.0.2.9", 2323)));
        // The same device at another port is another address.
        assert_eq!(book.find("192.0.2.9"), Dialled::Typed(to("192.0.2.9", 23)));
        assert_eq!(book.find("192000002009"), Dialled::Typed(to("192.0.2.9", 23)));
        assert_eq!(book.find("bbs.example"), Dialled::Typed(to("bbs.example", 23)));
        assert_eq!(book.find("router"), Dialled::Typed(to("router", 23)));
        for number in ["", "4", "0", "5550100", "999999999999", "a b c", "x.example:0", "x.example:70000", "ä.example", "..", "18446744073709551617"] {
            assert_eq!(book.find(number), Dialled::Wrong, "{number}");
        }
    }
}
