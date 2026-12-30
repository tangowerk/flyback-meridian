//! Beam's home on a USB disk: which paths lead there, and how it is known again. Nothing here reads or writes.
//!
//! The rule for people: *with its start Beam looks for the home that was chosen, and what it takes then it keeps until the next start.* If the
//! disk isn't there at the start it is the card, and what is saved then stays on the card. If the disk is pulled out in the middle its
//! folders are gone until it is back; never does something that belongs there go to the card instead. Nothing is ever merged.

use alloc::{format, string::{String, ToString}, vec::Vec};

/// The folders of the root that move, in small letters. All else stays on the card: what the device starts from, its own settings, keys.
pub const FOLDERS: [&str; 7] = ["games", "roms", "saves", "music", "pictures", "home", "programs"];
/// On the card: which disk it is. On the disk: that it is this one. Both have the same number.
pub const FILE: &str = "/beam-home.txt";
/// The same on a USB disk that Beam is started from: `FILE` there says that it is one itself.
pub const START: &str = "/beam-start.txt";
/// The card's own folders while the home is a disk.
pub const CARD: &str = "card";
/// So long after the start the disk may take.
pub const WAIT_US: u64 = 8_000_000;
/// No file of ours is longer.
pub const LONGEST: usize = 512;

/// The number of a home: made once, at random.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Id(pub u128);

/// What stands in `FILE`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mark {
    pub id: Id,
    /// Of the disk, for people.
    pub name: String,
}

impl Mark {
    /// `None`: somebody else's file, or damaged.
    pub fn read(data: &[u8]) -> Option<Self> {
        let mut lines = core::str::from_utf8(data).ok()?.lines();
        let mut value = |key: &str| lines.by_ref().find_map(|l| l.strip_prefix(key)).map(str::trim);
        let id = value("id: ").filter(|i| i.len() == 32)?;
        let id = u128::from_str_radix(id, 16).ok().filter(|i| *i != 0)?;
        let name: String = value("disk: ").unwrap_or_default().chars().filter(|c| !c.is_control()).take(40).collect();
        Some(Self { id: Id(id), name })
    }

    pub fn text(&self) -> String {
        format!("Beam's home is on a USB disk. The command home tells more; without this file it is the card.\nid: {:032x}\ndisk: {}\n", self.id.0, self.name)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Home {
    /// Nobody has looked at the card yet.
    #[default]
    Unknown,
    /// No other one was ever chosen, or not any more.
    Card,
    /// This one was chosen and is looked for.
    Wanted(Mark),
    /// It wasn't there in time: the card, until the next start. True: it has come meanwhile.
    Missed(Mark, bool),
    /// The number of its mount, and its name in /usb.
    Here(Mark, u32, String),
    /// It was the home and was pulled out.
    Gone(Mark),
}

/// Where a path leads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Way {
    /// To this place on the card, or in /usb.
    There(String),
    /// Nobody knows yet: ask again.
    Later,
    /// Nowhere, with the reason.
    Nowhere(String),
}

/// The first folder of a path, and the rest behind it, which begins with a slash or is empty.
fn split(path: &str) -> (&str, &str) {
    let path = path.trim_start_matches('/');
    path.split_at(path.find('/').unwrap_or(path.len()))
}

/// Whether it is in one of the folders that move. As a FAT writer has it: dots and spaces at the end of a name don't count.
pub fn moves(path: &str) -> bool {
    let first = split(path).0.trim_end_matches(['.', ' ']);
    FOLDERS.iter().any(|f| f.eq_ignore_ascii_case(first))
}

/// The apps that are files stay with the system, but a home may have some, too: both are shown as one folder.
pub fn is_apps(path: &str) -> bool {
    split(path).0.trim_end_matches(['.', ' ']).eq_ignore_ascii_case("apps")
}

impl Home {
    /// Whether it is a disk now, plugged in or not.
    pub fn is_disk(&self) -> bool {
        matches!(self, Home::Here(..) | Home::Gone(_))
    }

    /// Whether it is known where the home is: until then nobody gets anything.
    pub fn is_known(&self) -> bool {
        !matches!(self, Home::Unknown | Home::Wanted(_))
    }

    /// Whether it is on the volume with this name in /usb, also if it only counts from the next start on.
    pub fn is_on(&self, name: &str) -> bool {
        matches!(self, Home::Here(_, _, n) if n == name) || matches!(self, Home::Missed(m, true) if m.name == name)
    }

    pub fn way(&self, path: &str) -> Way {
        let (first, rest) = split(path);
        if self.is_disk() && first.trim_end_matches(['.', ' ']).eq_ignore_ascii_case(CARD) {
            // Only what has another place in the root now.
            return if moves(rest) || is_apps(rest) { Way::There(rest.to_string()) } else { Way::Nowhere("only folders that the home has, too, are here".into()) };
        }
        if !moves(path) {
            return Way::There(path.to_string());
        }
        match self {
            Home::Card | Home::Missed(..) => Way::There(path.to_string()),
            Home::Unknown | Home::Wanted(_) => Way::Later,
            Home::Here(_, _, name) => Way::There(format!("/usb/{name}/{}", path.trim_start_matches('/'))),
            Home::Gone(mark) => Way::Nowhere(format!("Beam's home, the disk {}, was pulled out: plug it in again", mark.name)),
        }
    }

    /// The mount of the disk, if that is the home now.
    pub fn mount(&self) -> Option<u32> {
        if let Home::Here(_, mount, _) = self { Some(*mount) } else { None }
    }

    /// The one that the card remembers.
    pub fn mark(&self) -> Option<&Mark> {
        match self {
            Home::Unknown | Home::Card => None,
            Home::Wanted(m) | Home::Missed(m, _) | Home::Here(m, ..) | Home::Gone(m) => Some(m),
        }
    }

    /// Whether a disk that is new could be it: then its mark is to be read, for `found`.
    pub fn looks(&self) -> bool {
        matches!(self, Home::Wanted(_) | Home::Missed(_, false) | Home::Gone(_))
    }

    /// The mark on the disk with this mount. What a person should hear of it. `why`: it can only be read.
    pub fn found(&mut self, found: Option<&Mark>, mount: u32, name: &str, why: Option<&str>) -> Option<String> {
        let id = found?.id;
        if !self.looks() || self.mark().is_none_or(|m| m.id != id) {
            return None;
        }
        if let Some(why) = why {
            // As if it weren't there: nothing could be saved.
            return Some(format!("/usb/{name} is Beam's home, but can only be read: {why}"));
        }
        let mark = Mark { id, name: name.to_string() };
        match self {
            Home::Missed(..) => {
                *self = Home::Missed(mark, true);
                Some(format!("Beam's home /usb/{name} is there now. It counts from the next start on"))
            }
            _ => {
                *self = Home::Here(mark, mount, name.to_string());
                Some(format!("Beam's home is /usb/{name}"))
            }
        }
    }

    /// `is_there`: whether a mount still is. What a person should hear. `now`: since the start.
    pub fn poll(&mut self, now: u64, is_there: impl Fn(u32) -> bool) -> Option<String> {
        match self {
            Home::Here(mark, mount, _) if !is_there(*mount) => {
                let text = format!("Beam's home {} is gone. Nothing can be saved until it is back", mark.name);
                *self = Home::Gone(mark.clone());
                Some(text)
            }
            Home::Wanted(mark) if now > WAIT_US => {
                let text = format!("Beam's home, the disk {}, isn't there. This time it is the card: what you save stays there", mark.name);
                *self = Home::Missed(mark.clone(), false);
                Some(text)
            }
            _ => None,
        }
    }
}

/// Hard disks are known by where they lie, and their journals and states with them. A copy lies elsewhere: here stands which one it was.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Moved(Vec<(u64, u64)>);

impl Moved {
    /// Beside the states of the home.
    pub const FILE: &str = "/saves/moved.txt";
    pub const LONGEST: usize = 64 << 10;

    pub fn read(data: &[u8]) -> Self {
        let line = |l: &str| {
            let mut words = l.split_ascii_whitespace().map(|w| u64::from_str_radix(w, 16).ok());
            Some((words.next()??, words.next()??))
        };
        Self(core::str::from_utf8(data).unwrap_or("").lines().filter_map(line).collect())
    }

    /// For the file: the copy's number, and that of the original.
    pub fn line(new: u64, old: u64, path: &str) -> String {
        format!("{new:016x} {old:016x} {path}\n")
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The number that something is known by.
    pub fn number(&self, number: u64) -> u64 {
        self.0.iter().rev().find(|m| m.0 == number).map_or(number, |m| m.1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mark(id: u128, name: &str) -> Mark {
        Mark { id: Id(id), name: name.into() }
    }

    fn there(path: &str) -> Way {
        Way::There(path.into())
    }

    #[test]
    fn marks() {
        let m = mark(0xABC, "T7 of mine");
        assert_eq!(Mark::read(m.text().as_bytes()), Some(m.clone()));
        assert!(m.text().len() < LONGEST);
        for bad in ["", "id: 12", "id: 00000000000000000000000000000000", "id: zz000000000000000000000000000abc", "disk: x"] {
            assert_eq!(Mark::read(bad.as_bytes()), None, "{bad}");
        }
        assert_eq!(Mark::read(&[0xFF; 40]), None);
        // Cut off in the middle of the number: no home rather than a wrong one.
        let text = m.text();
        let at = text.find("id: ").unwrap() + 4;
        (0..at + 32).for_each(|n| assert_eq!(Mark::read(&text.as_bytes()[..n]), None));
    }

    #[test]
    fn the_card_stays_as_it_was() {
        for path in ["/games/c64/A.d64", "/", "/card", "/card/games", "/usb/X/saves", "/config.txt"] {
            assert_eq!(Home::Card.way(path), there(path));
        }
        assert_eq!(Home::Card.clone().poll(u64::MAX, |_| false), None);
        assert_eq!(Home::Card.found(Some(&mark(1, "")), 3, "X", None), None);
    }

    #[test]
    fn a_disk_is_the_home() {
        let mut h = Home::Wanted(mark(7, "OLD NAME"));
        assert_eq!((h.way("/saves/C64"), h.way("/ssh/login"), h.way("/")), (Way::Later, there("/ssh/login"), there("/")));
        // Another one with another number, one without.
        assert_eq!((h.found(Some(&mark(8, "OLD NAME")), 1, "A", None), h.found(None, 2, "B", None)), (None, None));
        assert!(h.found(Some(&mark(7, "")), 3, "T7", None).is_some());
        assert_eq!(h.mount(), Some(3));
        for (path, to) in [("/games/c64", "/usb/T7/games/c64"), ("/SAVES", "/usb/T7/SAVES"), ("/saves./x", "/usb/T7/saves./x"), ("/card/saves/C64", "/saves/C64"), ("/CARD/games", "/games"), ("/card/apps/pc.app", "/apps/pc.app"), ("/apps/pc.app", "/apps/pc.app"), ("/config.txt", "/config.txt"), ("/gamesx", "/gamesx"), ("/usb/Y/games", "/usb/Y/games")] {
            assert_eq!(h.way(path), there(to), "{path}");
        }
        assert!(["/card", "/card/ssh/login", "/card/config.txt"].iter().all(|p| matches!(h.way(p), Way::Nowhere(_))));
        // A second one with the same number changes nothing.
        assert_eq!((h.found(Some(&mark(7, "")), 4, "COPY", None), h.mount()), (None, Some(3)));
        // Pulled out: nothing goes to the card.
        assert_eq!(h.poll(1, |_| true), None);
        assert!(h.poll(1, |m| m != 3).unwrap().contains("T7"));
        assert!(matches!(h.way("/saves/C64"), Way::Nowhere(_)) && h.way("/card/saves") == there("/saves") && h.poll(u64::MAX, |_| false).is_none());
        assert!(h.found(Some(&mark(7, "")), 9, "T7", None).is_some() && h.mount() == Some(9));
    }

    #[test]
    fn too_late_is_too_late() {
        let mut h = Home::Wanted(mark(7, "T7"));
        assert!(h.found(Some(&mark(7, "")), 3, "T7", Some("write protected")).unwrap().contains("only be read"));
        assert_eq!((h.poll(WAIT_US, |_| true), h.way("/games")), (None, Way::Later));
        assert!(h.poll(WAIT_US + 1, |_| true).unwrap().contains("card"));
        assert_eq!(h.way("/saves/C64"), there("/saves/C64"));
        // What was saved on the card so far doesn't change its place in the middle.
        assert!(h.found(Some(&mark(7, "")), 3, "T7", None).unwrap().contains("next start"));
        assert_eq!((h.way("/saves/C64"), h.mount(), h.looks()), (there("/saves/C64"), None, false));
    }

    #[test]
    fn moved_disks() {
        let text = Moved::line(0x12, 0x34, "/games/amiga/Work 1.hdf") + "nonsense\n" + &Moved::line(0x12, 0x56, "/x") + &Moved::line(u64::MAX, 1, "/y");
        let m = Moved::read(text.as_bytes());
        assert_eq!([0x12, 0x34, u64::MAX].map(|n| m.number(n)), [0x56, 0x34, 1]);
    }
}
