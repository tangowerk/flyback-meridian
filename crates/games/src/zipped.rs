//! Which game is in a .zip: by the names in it alone.

use crate::{Name, OneOf};
use alloc::{format, string::{String, ToString}, vec, vec::Vec};
use luneo_beam_systems::{Ending, System};

/// Names in a message: all of a large collection never fit on a TV set.
const SAID: usize = 4;
/// Disks whose names differ in one letter alone.
const ROW: usize = 26;

/// The files of one game.
#[derive(Debug, PartialEq, Eq)]
pub struct Picked {
    pub system: System,
    /// Its disks in their order, or the only file: places in the list of names.
    pub files: Vec<usize>,
    /// Which of them it starts with.
    pub first: usize,
    /// Nothing else in it is a game: the .zip alone says which one is meant.
    pub only: bool,
}

/// Whether these are the chips of a cartridge for the Neo Geo, `999-p1.p1`, `999-c1.c1` and so on: its .zip stays whole, and nothing in it is a game alone.
pub fn is_cartridge<'a>(names: impl Iterator<Item = &'a str>) -> bool {
    // Its program, two chips with sprites, and the program for its sound.
    let mut there = [false; 4];
    for name in names {
        let (stem, ending) = last(name).rsplit_once('.').unwrap_or((name, ""));
        let chip = stem.rsplit(['-', '_']).next().unwrap_or_default();
        for (is, called) in there.iter_mut().zip([&["p1", "pg1"][..], &["c1"], &["c2"], &["m1"]]) {
            *is |= called.iter().any(|c| ending.eq_ignore_ascii_case(c) || chip.eq_ignore_ascii_case(c));
        }
    }
    there == [true; 4]
}

/// A name in a .zip that is one of a game.
pub(crate) struct File {
    at: usize,
    name: String,
    system: System,
    ending: &'static Ending,
    /// If it is one of several disks.
    one: Option<OneOf>,
}

impl File {
    fn folder(&self) -> &str {
        self.name.rsplit_once('/').map_or("", |(folder, _)| folder)
    }

    fn stem(&self) -> &str {
        last(&self.name).rsplit_once('.').map_or("", |(stem, _)| stem)
    }

    /// A disk of the same game, or the same file.
    fn is_with(&self, other: &Self) -> bool {
        self.at == other.at || self.system == other.system && self.folder().eq_ignore_ascii_case(other.folder()) && self.one.as_ref().zip(other.one.as_ref()).is_some_and(|(a, b)| a.is_with(b))
    }
}

pub(crate) fn last(name: &str) -> &str {
    name.rsplit('/').next().unwrap_or(name)
}

/// Whether somebody who types `typed` means the file `name` in a .zip: its folders there needn't be typed.
pub fn is_called(name: &str, typed: &str) -> bool {
    name.eq_ignore_ascii_case(typed) || last(name).eq_ignore_ascii_case(typed)
}

/// `zip`: its path, whose folder may say which system is meant if several have such files. `wanted`: the name in it, if somebody has said one.
/// An error is for people.
pub(crate) fn pick(zip: &str, games: &[File], wanted: Option<&str>) -> Result<Picked, String> {
    if games.is_empty() {
        return Err("no game is in it".to_string());
    }
    let row = row(games);
    let with = |one: &File| -> Vec<usize> {
        if let Some(row) = &row {
            return row.clone();
        }
        fn key(g: &File) -> (Option<u16>, &str) {
            (g.one.map(|o| o.number), &g.name)
        }
        let mut all: Vec<&File> = Vec::new();
        for g in games.iter().filter(|g| g.is_with(one)) {
            all.insert(all.partition_point(|a| key(a) <= key(g)), g);
        }
        all.iter().map(|g| g.at).collect()
    };
    let one = match wanted {
        Some(typed) => games.iter().find(|g| g.name.eq_ignore_ascii_case(typed)).or_else(|| games.iter().find(|g| is_called(&g.name, typed))).ok_or_else(|| format!("{typed} isn't in it, but {}", some(games)))?,
        None => &games[0],
    };
    let files = with(one);
    let only = files.len() == games.len();
    if wanted.is_none() && !only {
        return Err(format!("several games are in it: {}. Take one: run {}/NAME", some(games), last(zip)));
    }
    if !one.ending.whole {
        return Err(format!("{} is a hard disk, which is written while it is used. First: unzip \"{}\"", last(&one.name), last(zip)));
    }
    let first = if wanted.is_some() { files.iter().position(|f| *f == one.at).unwrap_or(0) } else { 0 };
    Ok(Picked { system: one.system, files, first, only })
}

/// The file `name`, which is number `at` in the .zip with the path `zip`, if it is one of a game.
pub(crate) fn file(zip: &str, at: usize, name: &str) -> Option<File> {
    // What a Mac puts beside each file has its ending, too.
    if last(name).starts_with("._") {
        return None;
    }
    let system = System::of_path(&format!("{zip}/{name}")).filter(|s| s.is_in_zips())?;
    let ending = system.endings().iter().find(|e| luneo_beam_systems::has_ending(name, e.name))?;
    Some(File { at, name: name.to_string(), system, ending, one: OneOf::new(system, last(name)) })
}

/// All of them, if they are disks whose names differ in nothing but one digit or letter, from the first one on: whoever packs two games together
/// calls them something. In their order.
fn row(games: &[File]) -> Option<Vec<usize>> {
    // More than there are letters are none. All names once for each letter of them would take long, too.
    if !(2..=ROW).contains(&games.len()) {
        return None;
    }
    let first = &games[0];
    let stem = first.stem().as_bytes();
    let is_like = |g: &File| g.system == first.system && g.ending == first.ending && g.ending.disk && g.folder() == first.folder() && g.stem().len() == stem.len();
    if !games.iter().all(is_like) {
        return None;
    }
    let small = |g: &File, i: usize| g.stem().as_bytes()[i].to_ascii_lowercase();
    let mut places = (0..stem.len()).filter(|i| games.iter().any(|g| small(g, *i) != small(first, *i)));
    let (place, None) = (places.next()?, places.next()) else { return None };
    let from = games.iter().map(|g| small(g, place)).min().filter(|b| matches!(b, b'0' | b'1' | b'a'))?;
    (0..games.len()).map(|i| games.iter().find(|g| small(g, place) as usize == from as usize + i).map(|g| g.at)).collect()
}

/// "A, B, C and 5 more"
fn some(games: &[File]) -> String {
    let mut names = vec![];
    games.iter().take(SAID).for_each(|g| names.push(Name::new(&g.name).as_str().to_string()));
    let more = games.len().saturating_sub(SAID);
    let last = if more > 0 { format!("{more} more") } else { names.pop().unwrap_or_default() };
    if names.is_empty() { last } else { format!("{} and {last}", names.join(", ")) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(zip: &str, names: &[&str], wanted: Option<&str>) -> Result<(System, Vec<usize>, usize, bool), String> {
        let games: Vec<File> = names.iter().enumerate().filter_map(|(at, name)| file(zip, at, name)).collect();
        pick(zip, &games, wanted).map(|p| (p.system, p.files, p.first, p.only))
    }

    #[test]
    fn chips_of_a_cartridge() {
        let is = |names: &[&str]| is_cartridge(names.iter().copied());
        assert!(is(&["000-lo.lo", "999-c1.c1", "999-c2.c2", "999-m1.m1", "999-p1.p1", "999-s1.s1", "sp-s2.sp1"]));
        assert!(is(&["set/game-C1.rom", "set/game-c2.rom", "set/game-m1.rom", "set/game-pg1.rom"]));
        assert!(is(&["999-c1.bin", "999-c2.bin", "999-m1.bin", "999-pg1.p1"]));
        assert!(!is(&["999-c1.c1", "999-c2.c2", "999-m1.m1"]) && !is(&["a.d64", "readme.txt"]) && !is(&[]));
        // The board's own chips.
        assert!(!is(&["000-lo.lo", "sfix.sfix", "sm1.sm1", "sp-s2.sp1", "uni-bios_3_2.rom"]));
    }

    #[test]
    fn one_game_is_found_among_other_files() {
        for (names, system, at) in [
            (&["Blue Rock.nes"][..], System::Nes, 0), (&["readme.txt", "shot.png", "song.mod", "dir/Blue Rock.D64"], System::C64, 3), (&["__MACOSX/._a.adf", "a.adf"], System::Amiga, 1),
        ] {
            // Whatever folder it lies in.
            for zip in ["/games/c64/a.zip", "/a.zip", "/games/nes/a.ZIP"] {
                assert_eq!(of(zip, names, None), Ok((system, vec![at], 0, true)));
                assert_eq!(of(zip, names, Some(&names[at].to_uppercase())), Ok((system, vec![at], 0, true)));
            }
        }
        assert_eq!(of("/a.zip", &["dir/a.nes", "dir/b.nes"], Some("B.nes")), Ok((System::Nes, vec![1], 0, false)));
    }

    #[test]
    fn disks_of_one_game() {
        let disks = ["Rock (Disk 2 of 3).adf", "Rock (Disk 10 of 3).adf", "Rock (Disk 1 of 3).adf", "Rock.txt"];
        assert_eq!(of("/a.zip", &disks, None), Ok((System::Amiga, vec![2, 0, 1], 0, true)));
        assert_eq!(of("/a.zip", &disks, Some("rock (disk 2 of 3).adf")), Ok((System::Amiga, vec![2, 0, 1], 1, true)));
        // Without a word that says so.
        assert_eq!(of("/a.zip", &["rock-c.d64", "rock-A.d64", "rock-b.d64"], None), Ok((System::C64, vec![1, 2, 0], 0, true)));
        assert_eq!(of("/a.zip", &["rock1.adf", "rock2.adf"], Some("rock2.adf")), Ok((System::Amiga, vec![0, 1], 1, true)));
        // These are no row, or no disks.
        for names in [&["rock1.adf", "rock3.adf"][..], &["rock2.adf", "rock3.adf"], &["rock1.prg", "rock2.prg"], &["rock1.adf", "rock2.d64"], &["a/rock1.adf", "b/rock2.adf"], &["rock11.adf", "rock22.adf"]] {
            assert!(of("/a.zip", names, None).unwrap_err().starts_with("several games are in it"), "{names:?}");
        }
        // One of two games, all its disks.
        let two = ["Rock (Disk 2).d64", "Roll (Disk 1).d64", "Rock (Disk 1).d64"];
        assert_eq!(of("/a.zip", &two, Some("Rock (Disk 1).d64")), Ok((System::C64, vec![2, 0], 0, false)));
        assert!(of("/a.zip", &two, None).unwrap_err().starts_with("several games are in it"));
    }

    #[test]
    fn what_is_said() {
        let no = |names: &[&str], wanted| of("/games/nes/My Games.zip", names, wanted).unwrap_err();
        assert_eq!(no(&["b.nes", "a.nes", "c.d64"], None), "several games are in it: b.nes, a.nes and c.d64. Take one: run My Games.zip/NAME");
        assert_eq!(no(&["1.nes", "2.nes", "3.nes", "4.nes", "5.nes", "6.nes"], None), "several games are in it: 1.nes, 2.nes, 3.nes, 4.nes and 2 more. Take one: run My Games.zip/NAME");
        assert_eq!(no(&["b.nes"], Some("a.nes")), "a.nes isn't in it, but b.nes");
        assert_eq!((no(&[], None), no(&["a.txt", "b.mod"], None)), ("no game is in it".to_string(), "no game is in it".to_string()));
        assert_eq!(no(&["dos.img"], None), "dos.img is a hard disk, which is written while it is used. First: unzip \"My Games.zip\"");
    }
}
