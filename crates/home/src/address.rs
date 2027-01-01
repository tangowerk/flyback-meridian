//! The address of this device in the network: from there (DHCP), or one that a person has given it. The shell shows it and leaves wishes, the main loop
//! (`flyback_net::Addresses`) does them, and the card has what is kept.
//!
//! A wrong address would lock out whoever comes from the network. So a new one is on trial: if nobody keeps it, the one before comes back.

use crate::Ipv4Addr;
use alloc::{format, string::String, vec::Vec};
use core::fmt;

/// Servers for names. More are of no use.
pub const MOST_NAMES: usize = 3;
/// How long a new address is on trial.
pub const TRIAL_US: u64 = 120_000_000;
/// Of a name in the network.
const LONGEST_NAME: usize = 32;
/// Of the file on the card.
pub const MOST_KEPT: usize = 1024;

/// An address that a person has given.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fixed {
    pub address: Ipv4Addr,
    /// Bits of it that all in this network have in common.
    pub prefix: u8,
    pub router: Option<Ipv4Addr>,
    /// Who knows names (DNS).
    pub names: Vec<Ipv4Addr>,
}

/// Why it can't be the address of a computer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wrong {
    Address,
    Mask,
    /// All bits behind the mask are 0 or 1: that is the network itself, or everybody in it.
    Ends,
    /// The gateway isn't in the same network, or it is this device.
    Router,
    Names,
}

impl fmt::Display for Wrong {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(match self {
            Wrong::Address => "no computer can have this address",
            Wrong::Mask => "the mask has to be between /8 and /30",
            Wrong::Ends => "the first and the last address of a network belong to no computer",
            Wrong::Router => "the gateway has to be another computer in the same network",
            Wrong::Names => "a name server has no such address, and more than 3 are too many",
        })
    }
}

pub fn mask(prefix: u8) -> Ipv4Addr {
    Ipv4Addr::from(u32::MAX.checked_shl(32 - u32::from(prefix.min(32))).unwrap_or(0))
}

/// `255.255.255.0`, or `24`.
pub fn prefix(text: &str) -> Option<u8> {
    if let Ok(n) = text.parse::<u8>() {
        return Some(n).filter(|n| *n <= 32);
    }
    let bits = u32::from(text.parse::<Ipv4Addr>().ok()?);
    (bits.leading_ones() + bits.trailing_zeros().min(32) >= 32).then_some(bits.leading_ones() as u8)
}

fn is_computer(a: Ipv4Addr) -> bool {
    // 0.x is this network, 127.x is oneself, and from 224 on they are for many at once.
    !matches!(a.octets()[0], 0 | 127 | 224..)
}

impl Fixed {
    pub fn check(&self) -> Result<(), Wrong> {
        if !is_computer(self.address) {
            return Err(Wrong::Address);
        }
        if !(8..=30).contains(&self.prefix) {
            return Err(Wrong::Mask);
        }
        let mask = u32::from(mask(self.prefix));
        let ends = |a: Ipv4Addr| [0, !mask].contains(&(u32::from(a) & !mask));
        if ends(self.address) {
            return Err(Wrong::Ends);
        }
        if self.router.is_some_and(|r| r == self.address || u32::from(r) & mask != u32::from(self.address) & mask || ends(r)) {
            return Err(Wrong::Router);
        }
        if self.names.len() > MOST_NAMES || !self.names.iter().all(|n| is_computer(*n)) {
            return Err(Wrong::Names);
        }
        Ok(())
    }
}

/// What the card has for the next start.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Kept {
    /// `None`: from the network.
    pub fixed: Option<Fixed>,
    /// Instead of the one in config.txt.
    pub name: Option<String>,
}

impl Kept {
    /// Whatever stands there: without a good address it comes from the network, as ever.
    pub fn read(text: &str) -> Self {
        let mut kept = Self::default();
        let (mut address, mut router, mut names) = (None, None, Some(Vec::new()));
        for line in text.get(..MOST_KEPT.min(text.len())).unwrap_or_default().lines() {
            let mut words = line.split_whitespace();
            let key = words.next().unwrap_or_default();
            match key {
                "address" => address = words.next().and_then(|w| w.split_once('/')).and_then(|(a, p)| Some((a.parse().ok()?, prefix(p)?))),
                "gateway" => router = Some(words.next().and_then(|w| w.parse().ok())),
                "names" => names = words.map(|w| w.parse().ok()).take(MOST_NAMES + 1).collect(),
                "name" => kept.name = words.next().filter(|n| is_name(n)).map(String::from),
                _ => (),
            }
        }
        // Half of it isn't what somebody wanted.
        if let (Some((address, prefix)), Some(names), None | Some(Some(_))) = (address, names, router) {
            kept.fixed = Some(Fixed { address, prefix, router: router.flatten(), names }).filter(|f| f.check().is_ok());
        }
        kept
    }

    pub fn text(&self) -> String {
        let mut text = String::from("# The network, as ip and hostname have set it. Without an address here it comes from the network.\n");
        if let Some(f) = &self.fixed {
            text += &format!("address {}/{}\n", f.address, f.prefix);
            if let Some(r) = f.router {
                text += &format!("gateway {r}\n");
            }
            if !f.names.is_empty() {
                text += "names";
                f.names.iter().for_each(|n| text += &format!(" {n}"));
                text += "\n";
            }
        }
        if let Some(name) = &self.name {
            text += &format!("name {name}\n");
        }
        text
    }
}

/// Letters, digits and hyphens, as in config.txt.
pub fn is_name(name: &str) -> bool {
    let is_good = |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphanumeric());
    name.len() <= LONGEST_NAME && is_good(name.chars().next()) && is_good(name.chars().last()) && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// What somebody in the shell wants of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Move {
    /// Another address, `None`: from the network. On trial, unless it is to be kept at once.
    To(Option<Fixed>, bool),
    /// Asks the network once more.
    Renew,
    /// The one on trial stays.
    Keep,
    /// The one before comes back.
    Back,
    /// `None`: the one in config.txt.
    Name(Option<String>),
}

/// A new address that nobody has kept yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trial {
    /// What comes back.
    pub back: Option<Fixed>,
    /// When, in microseconds since the start.
    pub until: u64,
}

/// For the speed of the cable: there is none, and the network comes without it.
pub const BY_AIR: u32 = 0;

/// How it stands. Address, gateway and name servers are in `Link`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Wired {
    pub mac: [u8; 6],
    /// Megabits in a second, and whether both sides may speak at once. `None`: there is no cable, or nobody at its other end. `BY_AIR`: Wi-Fi does for it.
    pub cable: Option<(u32, bool)>,
    /// The address in use, or about to be. `None`: from the network.
    pub fixed: Option<Fixed>,
    /// Who gave the one from the network.
    pub server: Option<Ipv4Addr>,
    pub trial: Option<Trial>,
    pub kept: Kept,
    /// `kept` is to be written to the card.
    pub changed: bool,
    /// Why that didn't work.
    pub failed: Option<String>,
    /// What is to be done next.
    pub wish: Option<Move>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    fn fixed(address: [u8; 4], prefix: u8, router: Option<[u8; 4]>) -> Fixed {
        Fixed { address: address.into(), prefix, router: router.map(Ipv4Addr::from), names: vec![] }
    }

    #[test]
    fn what_can_be_an_address() {
        for (address, prefix, router, said) in [
            ([192, 168, 7, 9], 24, Some([192, 168, 7, 1]), Ok(())),
            ([10, 0, 1, 255], 16, None, Ok(())),
            ([192, 168, 7, 0], 24, None, Err(Wrong::Ends)),
            ([192, 168, 7, 255], 24, None, Err(Wrong::Ends)),
            ([127, 0, 0, 1], 8, None, Err(Wrong::Address)),
            ([0, 0, 0, 0], 24, None, Err(Wrong::Address)),
            ([224, 0, 0, 1], 24, None, Err(Wrong::Address)),
            ([255, 255, 255, 255], 24, None, Err(Wrong::Address)),
            ([192, 168, 7, 9], 32, None, Err(Wrong::Mask)),
            ([192, 168, 7, 9], 0, None, Err(Wrong::Mask)),
            ([192, 168, 7, 9], 24, Some([192, 168, 8, 1]), Err(Wrong::Router)),
            ([192, 168, 7, 9], 24, Some([192, 168, 7, 9]), Err(Wrong::Router)),
            ([192, 168, 7, 9], 24, Some([192, 168, 7, 0]), Err(Wrong::Router)),
        ] {
            assert_eq!(fixed(address, prefix, router).check(), said, "{address:?}/{prefix} {router:?}");
        }
        assert_eq!(Fixed { names: vec![Ipv4Addr::new(9, 9, 9, 9); 4], ..fixed([10, 0, 0, 2], 24, None) }.check(), Err(Wrong::Names));
    }

    #[test]
    fn masks() {
        assert_eq!((mask(24), mask(0), mask(32), mask(23)), ([255, 255, 255, 0].into(), [0; 4].into(), [255; 4].into(), [255, 255, 254, 0].into()));
        assert_eq!(["24", "255.255.255.0", "255.255.254.0", "0.0.0.0", "255.255.255.255"].map(prefix), [Some(24), Some(24), Some(23), Some(0), Some(32)]);
        assert_eq!(["33", "255.0.255.0", "0.0.0.255", "x", "", "-1", "256"].map(prefix), [None; 7]);
    }

    #[test]
    fn there_and_back() {
        let names = vec![Ipv4Addr::new(192, 168, 7, 1), Ipv4Addr::new(9, 9, 9, 9)];
        for kept in [
            Kept::default(),
            Kept { fixed: None, name: Some("beam-9".into()) },
            Kept { fixed: Some(fixed([10, 1, 2, 3], 8, None)), name: None },
            Kept { fixed: Some(Fixed { names, ..fixed([192, 168, 7, 9], 24, Some([192, 168, 7, 1])) }), name: Some("a".into()) },
        ] {
            assert_eq!(Kept::read(&kept.text()), kept);
            assert!(kept.text().len() < MOST_KEPT);
        }
    }

    /// With a file that somebody has spoilt it is as if there was none: an address that nobody wanted would be the worst.
    #[test]
    fn damaged() {
        let good = "address 192.168.7.9/24\ngateway 192.168.7.1\nnames 192.168.7.1\nname beam-9\n";
        assert!(Kept::read(good).fixed.is_some());
        for (from, to) in [("192.168.7.9/24", "192.168.7.9"), ("7.9/24", "7.900/24"), ("/24", "/99"), ("gateway 192.168.7.1", "gateway 192.168.9.1"), ("gateway 192.168.7.1", "gateway x"), ("names 192.168.7.1", "names x 192.168.7.1"), ("address", "adress"), ("7.9/", "7.255/")] {
            let kept = Kept::read(&good.replace(from, to));
            assert_eq!((kept.fixed, kept.name.as_deref()), (None, Some("beam-9")), "{to}");
        }
        for name in ["-a", "a-", "a b", "ä", "a.b", &"a".repeat(33)] {
            assert_eq!(Kept::read(&format!("name {name}x y\n").replace("x y", "")).name, None.or((name == "a b").then(|| "a".into())), "{name}");
        }
        assert_eq!(Kept::read(&("ä".repeat(MOST_KEPT) + good)), Kept::default());
        assert_eq!(Kept::read("\0\0\0\u{FFFD}"), Kept::default());
    }
}
