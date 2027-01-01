//! Which files an app gets to: what the beginning of a name in a [`Wish`] means, and what stays closed however much a person allows. The same in Flyback
//! and on a PC.

use crate::Wish;
use alloc::string::String;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach<'a> {
    /// The app's own data, in its file.
    Data,
    /// Beside the file that it was started with: a name.
    Beside(&'a str),
    /// In its own folder, without the `./`. Empty: that folder.
    Own(&'a str),
    /// Anywhere, from the root on, with a `/` in front. A person is asked first.
    Anywhere(&'a str),
}

/// The names in the root that nobody gets: Flyback's own files, and what other apps and games keep.
const CLOSED: [&str; 3] = ["system", "ssh", "saves"];
/// And those that can only be read: Flyback and the device start from them. Scripts out of `programs` move to `/home/bin`.
const KEPT: [&str; 3] = ["apps", "overlays", "programs"];
/// The folder with those of the apps, each for its own app alone.
const HOME: &str = "home";
const APPS: &str = "apps";
/// What Flyback's shell runs by itself or by a name alone: whoever could write there could do everything.
const RUNS: [&str; 2] = ["autoexec.sh", "bin"];

impl<'a> Reach<'a> {
    /// `None`: no file is called like this, or it leads out of where it begins.
    pub fn of(file: &'a str) -> Option<Self> {
        let (reach, path) = match file {
            crate::DATA => return Some(Reach::Data),
            "/" => return Some(Reach::Anywhere("/")),
            "." | "./" => return Some(Reach::Own("")),
            _ => match (file.strip_prefix("./"), file.strip_prefix('/')) {
                (Some(own), _) => (Reach::Own(own), own),
                (_, Some(path)) => (Reach::Anywhere(file), path),
                _ if file.contains('/') => return None,
                _ => (Reach::Beside(file), file),
            },
        };
        path.split('/').all(is_name).then_some(reach)
    }
}

/// One that every disk takes as it is: some leave out dots and spaces at the end, and then it would be another one.
fn is_name(name: &str) -> bool {
    !name.is_empty() && !name.ends_with(['.', ' ']) && !name.chars().any(|c| c.is_control() || matches!(c, '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|'))
}

/// Whether an app that may see a person's files gets this one. `path`: from the root of its card or disk on, whichever that is. `changes`: not only to
/// look at it.
pub fn is_open(path: &str, changes: bool) -> bool {
    let mut names = path.split('/').filter(|n| !n.is_empty());
    let Some(first) = names.next() else { return !changes };
    let second = names.next();
    let is = |name: &str, all: &[&str]| all.iter().any(|a| a.eq_ignore_ascii_case(name));
    let at_home = |all: &[&str]| is(first, &[HOME]) && second.is_some_and(|s| is(s, all));
    // What lies in the root itself is what a device starts from.
    !is(first, &CLOSED) && !at_home(&[APPS]) && (!changes || second.is_some() && !is(first, &KEPT) && !at_home(&RUNS))
}

/// Whether there is a name like `AUTOEX~1.SH` in the path: a FAT card has it beside a longer one, which may be one that is closed.
pub fn is_short(path: &str) -> bool {
    path.split('/').any(|name| {
        let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
        stem.len() <= 8 && stem.rsplit_once('~').is_some_and(|(_, n)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
    })
}

impl Wish {
    /// The file or folder that it is about.
    pub fn file(&self) -> Option<&str> {
        match self {
            Wish::Read { file, .. } | Wish::Write { file, .. } | Wish::Save { file, .. } | Wish::Append { file, .. } | Wish::List(file) | Wish::Remove(file) => Some(file),
            _ => None,
        }
    }

    pub fn changes(&self) -> bool {
        matches!(self, Wish::Write { .. } | Wish::Save { .. } | Wish::Append { .. } | Wish::Remove(_))
    }
}

/// While something is saved it has this behind its name, and nobody gets to see it.
pub const UNFINISHED: &str = ".beam-new";

/// What a folder shows to an app, as [`crate::Told::Names`] has it.
pub fn shown(name: String, is_folder: bool, size: u64) -> Option<(String, u64)> {
    match is_folder {
        true => Some((name + "/", 0)),
        false => (!name.ends_with(UNFINISHED)).then_some((name, size)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn where_names_lead() {
        use Reach::*;
        for (file, reach) in [("a.txt", Beside("a.txt")), (".", Own("")), ("./a b/c", Own("a b/c")), ("/", Anywhere("/")), ("/music/Ä.xm", Anywhere("/music/Ä.xm")), ("|", Data), (".cache", Beside(".cache"))] {
            assert_eq!(Reach::of(file), Some(reach), "{file}");
        }
        for file in ["", "..", "a/b", "./..", "./../x", "./a/../../b", "./a//b", "./a/", "//x", "/x/..", "/system./x", "/system /x", "/a\\b", "./a:b", "./a\nb", "*", "/x/."] {
            assert_eq!(Reach::of(file), None, "{file}");
        }
    }

    #[test]
    fn short_names() {
        for (path, short) in [("/home/AUTOEX~1.SH", true), ("/home/bin~12", true), ("/A~1/x", true), ("/home/a~b.txt", false), ("/home/notes~", false), ("/home/my notes ~1.txt", false), ("/home/x", false)] {
            assert_eq!(is_short(path), short, "{path}");
        }
    }

    #[test]
    fn what_stays_closed() {
        for path in ["/system/ssh/host", "/SYSTEM", "ssh/x", "/saves/C64/a", "/home/apps", "/Home/APPS/notes/x"] {
            assert!(!is_open(path, false) && !is_open(path, true), "{path}");
        }
        for path in ["/", "", "/config.txt", "/apps/weather.app", "/overlays/x", "/home", "/home/autoexec.sh", "/home/BIN/ls.sh", "/home/Autoexec.sh", "/Programs/ls.sh"] {
            assert!(is_open(path, false) && !is_open(path, true), "{path}");
        }
        for path in ["/music/a.xm", "/home/a.txt", "/home/appsx/a", "/home/a/bin/x", "/new/x"] {
            assert!(is_open(path, false) && is_open(path, true), "{path}");
        }
    }
}
