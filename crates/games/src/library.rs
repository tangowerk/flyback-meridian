//! The list of games, always in order while it is read from the card, and of the system ROMs.

use crate::files::{Error, Files, Slot, Stored};
use crate::folder::{ENTRY, Long};
use crate::name::{Name, title};
use core::cmp::Ordering;
use embedded_sdmmc::{Block, BlockDevice};
use luneo_beam_systems::{Ending, System};

/// Files in the list. The largest collections for one system have about 30000, and the order takes two bytes each.
pub const FILES: usize = 32768;
/// For titles: 64 letters each if there are as many as fit.
const TEXT: usize = FILES * 64;
const FOLDERS: usize = 1024;
const ROMS: usize = 32;
/// Of a title: more never fits on a screen, in two lines.
const LONGEST: usize = 100;
const NONE: u16 = u16::MAX;
/// Where there is none yet: the first, which is 0.
const SYSTEM: System = System::ALL[0];

/// What is in it is known when it starts. Several may be the disks of one game, each packed for itself.
static ZIP: Ending = Ending { name: "ZIP", disk: true, whole: true };
const IS_ZIP: u8 = u8::MAX;

/// What a game is stored as: one of its system's endings, or a .zip.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Kind {
    system: System,
    ending: u8,
}

impl Kind {
    /// All zero, see `Library`.
    const FIRST: Self = Self { system: SYSTEM, ending: 0 };

    pub fn new(system: System, extension: &[u8]) -> Option<Self> {
        let own = system.endings().iter().any(|e| e.name == ZIP.name);
        if extension.eq_ignore_ascii_case(ZIP.name.as_bytes()) && !own {
            return system.is_in_zips().then_some(Self { system, ending: IS_ZIP });
        }
        let ending = system.endings().iter().position(|e| extension.eq_ignore_ascii_case(e.name.as_bytes()))?;
        Some(Self { system, ending: ending as u8 })
    }

    fn ending(self) -> &'static Ending {
        if self.ending == IS_ZIP { &ZIP } else { &self.system.endings()[self.ending as usize] }
    }

    /// In capitals: "D64".
    pub fn name(self) -> &'static str {
        self.ending().name
    }

    fn is_disk(self) -> bool {
        self.ending().disk
    }
}

/// One of several disks of a game, by its name alone: for files that aren't in the list yet.
#[derive(Clone, Copy)]
pub struct OneOf {
    title: Name,
    kind: Kind,
    /// Their order.
    pub number: u16,
}

impl OneOf {
    /// `None`: it is the only one.
    pub fn new(system: System, file: &str) -> Option<Self> {
        let name = Name::new(file);
        let (stem, extension) = name.split();
        let kind = Kind::new(system, extension).filter(|k| k.is_disk())?;
        let (title, number) = title(stem, true);
        (number > 0).then_some(Self { title, kind, number })
    }

    /// Empty: the game is called like its folder.
    pub fn title(&self) -> &str {
        self.title.as_str()
    }

    /// In the same folder.
    pub fn is_with(&self, other: &Self) -> bool {
        self.kind == other.kind && self.title().eq_ignore_ascii_case(other.title())
    }
}

/// Names a game until the card is read again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GameId {
    file: u16,
    reading: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Game<'a> {
    pub id: GameId,
    pub title: &'a str,
    pub system: System,
    /// The folder it is in, "" for that of the system.
    pub folder: &'a str,
    pub kind: Kind,
    pub disks: usize,
}

/// One of the files of a game.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Disk {
    pub kind: Kind,
    pub stored: Stored,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rom<'a> {
    pub system: System,
    /// Of the file, with its extension.
    pub name: &'a str,
    pub stored: Stored,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum State {
    /// Nobody asked for it yet.
    New,
    /// What is there already can be used.
    Reading,
    Ready,
    /// There is no card, or no file system on it.
    Failed,
}

#[derive(Clone, Copy)]
struct Text {
    from: u32,
    len: u8,
}

#[derive(Clone, Copy)]
struct File {
    title: Text,
    stored: Stored,
    folder: u16,
    /// Which disk of its game, and the file with the next one.
    number: u16,
    next: u16,
    kind: Kind,
}

/// What is looked for in a folder.
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
enum Role {
    /// Folders of the systems with games.
    Systems,
    RomSystems,
    Games,
    Roms,
}

#[derive(Clone, Copy)]
struct Folder {
    name: Text,
    cluster: u32,
    /// As in `Stored`.
    volume: u32,
    role: Role,
    system: System,
}

#[derive(Clone, Copy)]
struct RomFile {
    name: [u8; 40],
    len: u8,
    system: System,
    stored: Stored,
}

/// Large: for a static. All of it is zero at first, so that it takes no space in the kernel's file.
pub struct Library {
    files: [File; FILES],
    file_count: usize,
    /// The first files of the games, in the order of the list.
    games: [u16; FILES],
    game_count: usize,
    text: [u8; TEXT],
    text_len: usize,
    folders: [Folder; FOLDERS],
    folder_count: usize,
    roms: [RomFile; ROMS],
    rom_count: usize,
    state: State,
    /// What the ids of the card's games have, and those of the games on sticks.
    reading: u16,
    plugged: u16,
    /// The last one given to either.
    readings: u16,
    /// Files, folders and text of the card: behind them is what is on sticks.
    card: Option<(usize, usize, usize)>,
    full: bool,
    /// More is on its way from a stick.
    pub more: bool,
    damaged: u16,
    /// The folder that is being read, whether it is open, and the long name on its way.
    at: usize,
    open: bool,
    long: Long,
    loops: Loops,
}

/// Finds out that a folder comes back to one of its blocks, which only happens on a damaged card: remembers one, and a later one
/// after twice as many (Brent).
struct Loops {
    block: u32,
    left: u32,
    round: u32,
}

impl Loops {
    const NEW: Self = Self { block: 0, left: 0, round: 0 };

    fn is_known(&mut self, block: u32) -> bool {
        if block == self.block {
            return true;
        }
        if self.left == 0 {
            self.round = (self.round * 2).max(1);
            (self.block, self.left) = (block, self.round);
        }
        self.left -= 1;
        false
    }
}

impl Default for Library {
    fn default() -> Self {
        Self::new()
    }
}

impl Library {
    pub const fn new() -> Self {
        let nothing = Stored::new(0, 0);
        let text = Text { from: 0, len: 0 };
        Self {
            files: [File { title: text, stored: nothing, folder: 0, number: 0, next: 0, kind: Kind::FIRST }; FILES],
            file_count: 0,
            games: [0; FILES],
            game_count: 0,
            text: [0; TEXT],
            text_len: 0,
            folders: [Folder { name: text, cluster: 0, volume: 0, role: Role::Systems, system: SYSTEM }; FOLDERS],
            folder_count: 0,
            roms: [RomFile { name: [0; 40], len: 0, system: SYSTEM, stored: nothing }; ROMS],
            rom_count: 0,
            state: State::New,
            reading: 0,
            plugged: 0,
            readings: 0,
            card: None,
            full: false,
            more: false,
            damaged: 0,
            at: 0,
            open: false,
            long: Long::new(),
            loops: Loops::NEW,
        }
    }

    pub fn state(&self) -> State {
        self.state
    }

    /// Whether something was left out because there is no more room.
    pub fn is_full(&self) -> bool {
        self.full
    }

    /// Folders that couldn't be read to their end.
    pub fn damaged(&self) -> usize {
        self.damaged.into()
    }

    pub fn len(&self) -> usize {
        self.game_count
    }

    pub fn is_empty(&self) -> bool {
        self.game_count == 0
    }

    /// The game at this place in the list.
    pub fn get(&self, place: usize) -> Option<Game<'_>> {
        let file = *self.games[..self.game_count].get(place)?;
        Some(self.game_of(file))
    }

    /// `None` after the card was read again.
    pub fn game(&self, id: GameId) -> Option<Game<'_>> {
        ((id.file as usize) < self.file_count && id.reading == self.reading_of(id.file)).then(|| self.game_of(id.file))
    }

    fn reading_of(&self, file: u16) -> u16 {
        if self.card.is_some_and(|(files, ..)| file as usize >= files) { self.plugged } else { self.reading }
    }

    fn game_of(&self, file: u16) -> Game<'_> {
        let f = &self.files[file as usize];
        let folder = &self.folders[f.folder as usize];
        Game { id: GameId { file, reading: self.reading_of(file) }, title: self.text(f.title), system: folder.system, folder: self.text(folder.name), kind: f.kind, disks: self.chain(file).count() }
    }

    /// Where the game is in the list now.
    pub fn place(&self, id: GameId) -> Option<usize> {
        self.game(id)?;
        let file = &self.files[id.file as usize];
        let key = (self.text(file.title).as_bytes(), file.folder, file.kind);
        let first = self.first(key);
        self.games[first..self.game_count].iter().position(|&f| f == id.file).map(|i| first + i)
    }

    /// The files of a game: its disks in their order, or the only one.
    pub fn disks(&self, id: GameId) -> impl Iterator<Item = Disk> {
        let file = self.game(id).map_or(NONE, |_| id.file);
        self.chain(file).map(|f| Disk { kind: self.files[f as usize].kind, stored: self.files[f as usize].stored })
    }

    /// The first game with this letter, or the one that would come after it.
    pub fn letter(&self, letter: u8) -> usize {
        self.games[..self.game_count].partition_point(|&f| {
            let first = self.text(self.files[f as usize].title).bytes().next().unwrap_or(0);
            first.to_ascii_lowercase() < letter.to_ascii_lowercase()
        })
    }

    pub fn roms(&self) -> impl Iterator<Item = Rom<'_>> {
        self.roms[..self.rom_count].iter().map(|r| Rom { system: r.system, name: ascii(&r.name[..r.len as usize]), stored: r.stored })
    }

    /// A ROM by its file's name, with its extension or without, in large or small letters.
    pub fn rom(&self, system: System, name: &str) -> Option<Rom<'_>> {
        let is = |text: &str| text.eq_ignore_ascii_case(name);
        self.roms().find(|r| r.system == system && (is(r.name) || r.name.rsplit_once('.').is_some_and(|(stem, _)| is(stem))))
    }

    fn chain(&self, file: u16) -> impl Iterator<Item = u16> {
        core::iter::successors(Some(file).filter(|f| *f != NONE), |&f| Some(self.files[f as usize].next).filter(|f| *f != NONE))
    }

    fn text(&self, text: Text) -> &str {
        ascii(&self.text[text.from as usize..][..text.len as usize])
    }

    /// Forgets everything and begins to read the card. `step` does the work.
    pub fn read(&mut self) {
        self.empty();
        self.state = State::Reading;
    }

    /// Forgets everything too, but there is nothing on the card that counts: all games come from sticks.
    pub fn read_elsewhere(&mut self) {
        self.empty();
        (self.state, self.more) = (State::Ready, true);
    }

    /// The state for a person: `Reading` as long as games may be missing.
    pub fn shown(&self) -> State {
        if self.more && self.state == State::Ready { State::Reading } else { self.state }
    }

    fn empty(&mut self) {
        (self.file_count, self.game_count, self.text_len, self.folder_count, self.rom_count) = (0, 0, 0, 0, 0);
        (self.full, self.more, self.damaged, self.at, self.open) = (false, false, 0, 0, false);
        self.readings = self.readings.wrapping_add(1);
        (self.reading, self.card) = (self.readings, None);
    }

    /// Forgets the games on sticks. Those of the card stay as they are, with their ids; they must have been read to the end.
    pub fn drop_sticks(&mut self) {
        let Some((files, folders, text)) = self.card else { return };
        let mut kept = 0;
        for i in 0..self.game_count {
            // The disks of a game are all in one folder.
            if (self.games[i] as usize) < files {
                self.games[kept] = self.games[i];
                kept += 1;
            }
        }
        (self.game_count, self.file_count, self.folder_count, self.text_len, self.card) = (kept, files, folders, text, None);
    }

    /// A folder with games of a system on a stick. `name`: what people see of where it is. Returns its number for `add_stick_file`.
    pub fn add_stick_folder(&mut self, name: &str, volume: u32, cluster: u32, system: System) -> Option<usize> {
        if self.state != State::Ready || volume == 0 {
            return None;
        }
        if self.card.is_none() {
            self.readings = self.readings.wrapping_add(1);
            self.plugged = self.readings;
            self.card = Some((self.file_count, self.folder_count, self.text_len));
        }
        let before = self.folder_count;
        self.add_folder_on(&Name::new(name), cluster, volume, Role::Games, system);
        (self.folder_count > before).then_some(before)
    }

    pub fn add_stick_file(&mut self, folder: usize, name: &str, stored: Stored) {
        if stored.size > 0 && self.card.is_some_and(|(_, folders, _)| (folders..self.folder_count).contains(&folder)) {
            self.add_game(folder, &Name::new(name), stored);
        }
    }

    /// The card is gone, or there never was one. The list goes too: nothing in it can be loaded.
    pub fn fail(&mut self) {
        self.empty();
        self.state = State::Failed;
    }

    /// A list without a card, for tests and pictures: `names` like "folder/file.d64".
    pub fn fill<'a>(&mut self, names: impl Iterator<Item = &'a str>) {
        self.empty();
        self.add_folder(&Name::EMPTY, 0, Role::Games, SYSTEM);
        for (i, path) in names.enumerate() {
            let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
            let known = (0..self.folder_count).find(|&f| self.text(self.folders[f].name) == folder);
            let folder = known.unwrap_or_else(|| {
                self.add_folder(&Name::new(folder), i as u32 + 1, Role::Games, System::of_file(name).unwrap_or(SYSTEM));
                self.folder_count - 1
            });
            self.add_game(folder, &Name::new(name), Stored::new(i as u32 + 2, 1));
        }
        self.state = State::Ready;
    }

    /// Reads one more block of the card, while the state is `Reading`. An error is the card's: the state is `Failed` then.
    pub fn step<D: BlockDevice>(&mut self, files: &mut Files<D>) -> Result<(), Error<D::Error>> {
        let done = self.try_step(files);
        if done.is_err() {
            files.close(Slot::Folder);
            self.fail();
        }
        done
    }

    fn try_step<D: BlockDevice>(&mut self, files: &mut Files<D>) -> Result<(), Error<D::Error>> {
        if self.state != State::Reading {
            return Ok(());
        }
        if self.folder_count == 0 {
            // The few ROMs first: a game needs them.
            for (name, role) in [("ROMS", Role::RomSystems), ("GAMES", Role::Systems)] {
                if let Some(cluster) = files.find_folder(name)? {
                    self.add_folder(&Name::EMPTY, cluster, role, SYSTEM);
                }
            }
            if self.folder_count == 0 {
                self.state = State::Ready;
            }
            return Ok(());
        }
        if !self.open {
            let Some(folder) = self.folders[..self.folder_count].get(self.at) else {
                self.state = State::Ready;
                return Ok(());
            };
            self.long.clear();
            self.loops = Loops::NEW;
            self.open = true;
            if files.open_folder(folder.cluster).is_err() {
                self.next_folder(files, true);
            }
            return Ok(());
        }
        let mut block = [0; Block::LEN];
        match files.read(Slot::Folder, &mut block) {
            Ok(Some(_)) if self.loops.is_known(files.last_block()) => self.next_folder(files, true),
            Ok(Some(_)) => {
                let fat32 = files.is_fat32();
                for entry in block.as_chunks::<ENTRY>().0 {
                    match self.long.entry(entry, fat32) {
                        Ok(Some(entry)) => self.add(&entry.name, entry.folder, Stored::new(entry.cluster, entry.size)),
                        Ok(None) => {}
                        Err(()) => {
                            self.next_folder(files, false);
                            break;
                        }
                    }
                }
            }
            Ok(None) => self.next_folder(files, false),
            // The rest of the card may be fine.
            Err(Error::Damaged) => self.next_folder(files, true),
            Err(e) => return Err(e),
        }
        Ok(())
    }

    fn next_folder<D: BlockDevice>(&mut self, files: &mut Files<D>, damaged: bool) {
        files.close(Slot::Folder);
        self.damaged = self.damaged.saturating_add(damaged.into());
        self.open = false;
        self.at += 1;
    }

    /// Something in the folder that is being read.
    fn add(&mut self, name: &Name, is_folder: bool, stored: Stored) {
        let Folder { role, system, .. } = self.folders[self.at];
        match role {
            Role::Systems | Role::RomSystems if is_folder => {
                if let Some(system) = System::ALL.iter().copied().find(|s| s.folder().eq_ignore_ascii_case(name.as_str())) {
                    self.add_folder(&Name::EMPTY, stored.cluster, if role == Role::Systems { Role::Games } else { Role::Roms }, system);
                }
            }
            Role::Games if is_folder => self.add_folder(name, stored.cluster, Role::Games, system),
            Role::Games if stored.size > 0 => self.add_game(self.at, name, stored),
            Role::Roms if !is_folder && stored.size > 0 && !name.split().1.eq_ignore_ascii_case(b"txt") => {
                let Some(rom) = self.roms.get_mut(self.rom_count) else {
                    self.full = true;
                    return;
                };
                let len = name.bytes().len().min(rom.name.len());
                rom.name[..len].copy_from_slice(&name.bytes()[..len]);
                (rom.len, rom.system, rom.stored) = (len as u8, system, stored);
                self.rom_count += 1;
            }
            _ => {}
        }
    }

    fn add_folder(&mut self, name: &Name, cluster: u32, role: Role, system: System) {
        self.add_folder_on(name, cluster, 0, role, system);
    }

    fn add_folder_on(&mut self, name: &Name, cluster: u32, volume: u32, role: Role, system: System) {
        // On a damaged card a folder may be in itself.
        if self.folders[..self.folder_count].iter().any(|f| (f.cluster, f.volume) == (cluster, volume)) {
            return;
        }
        let Some(name) = self.add_text(title(name.bytes(), false).0.bytes()).filter(|_| self.folder_count < FOLDERS) else {
            self.full = true;
            return;
        };
        self.folders[self.folder_count] = Folder { name, cluster, volume, role, system };
        self.folder_count += 1;
    }

    fn add_text(&mut self, text: &[u8]) -> Option<Text> {
        let text = &text[..text.len().min(LONGEST)];
        self.text.get_mut(self.text_len..self.text_len + text.len())?.copy_from_slice(text);
        let from = self.text_len as u32;
        self.text_len += text.len();
        Some(Text { from, len: text.len() as u8 })
    }

    fn add_game(&mut self, folder: usize, name: &Name, stored: Stored) {
        let (stem, extension) = name.split();
        let Some(kind) = Kind::new(self.folders[folder].system, extension) else { return };
        let (mut title, number) = title(stem, kind.is_disk());
        if title.bytes().is_empty() {
            // "Game/Disk 1.d64"
            title = Name::new(self.text(self.folders[folder].name));
        }
        if title.bytes().is_empty() {
            title = *name;
        }
        let bytes = &title.bytes()[..title.bytes().len().min(LONGEST)];
        let folder = folder as u16;
        let first = self.first((bytes, folder, kind));
        let same = |f: u16| {
            let file = &self.files[f as usize];
            compare((self.text(file.title).as_bytes(), file.folder, file.kind), (bytes, folder, kind)).is_eq()
        };
        let count = self.games[first..self.game_count].iter().take_while(|&&f| same(f)).count();
        let equal = first..first + count;
        // Twice the same file: the folder's chain is damaged.
        if equal.clone().any(|i| self.chain(self.games[i]).any(|f| self.files[f as usize].stored == stored)) {
            return;
        }
        let game = equal.clone().map(|i| self.games[i]).find(|&f| number > 0 && self.files[f as usize].number > 0);
        let text = match game {
            Some(f) => Some(self.files[f as usize].title),
            None if self.file_count < FILES => self.add_text(bytes),
            None => None,
        };
        let Some(text) = text.filter(|_| self.file_count < FILES) else {
            self.full = true;
            return;
        };
        let new = self.file_count as u16;
        let mut file = File { title: text, stored, folder, number, next: NONE, kind };
        match game {
            None => {
                self.games.copy_within(equal.end..self.game_count, equal.end + 1);
                self.games[equal.end] = new;
                self.game_count += 1;
            }
            Some(first) => {
                // The first file stays the first, as it names the game: what is in it changes.
                let head = &mut self.files[first as usize];
                if number < head.number {
                    (head.number, file.number) = (file.number, head.number);
                    (head.stored, file.stored) = (file.stored, head.stored);
                }
                let before = self.chain(first).take_while(|&f| f == first || self.files[f as usize].number <= file.number).last().unwrap_or(first);
                file.next = core::mem::replace(&mut self.files[before as usize].next, new);
            }
        }
        self.files[new as usize] = file;
        self.file_count += 1;
    }

    /// The first place in the list that isn't before this.
    fn first(&self, key: (&[u8], u16, Kind)) -> usize {
        self.games[..self.game_count].partition_point(|&f| {
            let file = &self.files[f as usize];
            compare((self.text(file.title).as_bytes(), file.folder, file.kind), key).is_lt()
        })
    }
}

/// By title, without regard to large and small letters. Games in two folders or in two forms stay two.
fn compare(a: (&[u8], u16, Kind), b: (&[u8], u16, Kind)) -> Ordering {
    let small = |t: &[u8], i: usize| t[i].to_ascii_lowercase();
    let len = a.0.len().min(b.0.len());
    let letters = (0..len).map(|i| small(a.0, i).cmp(&small(b.0, i))).find(|o| o.is_ne());
    letters.unwrap_or(a.0.len().cmp(&b.0.len())).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2))
}

fn ascii(bytes: &[u8]) -> &str {
    core::str::from_utf8(bytes).unwrap_or("")
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::{boxed::Box, format, string::{String, ToString}, vec, vec::Vec};

    /// Too large for the stack of a test.
    pub fn library() -> Box<Library> {
        std::thread::Builder::new().stack_size(64 << 20).spawn(|| Box::new(Library::new())).unwrap().join().unwrap()
    }

    fn list(l: &Library) -> Vec<(String, usize)> {
        (0..l.len()).map(|i| l.get(i).unwrap()).map(|g| (g.title.to_string(), g.disks)).collect()
    }

    #[test]
    fn disks_by_their_names_alone() {
        let c64 = System::ALL.iter().copied().find(|s| s.folder() == "c64").unwrap();
        let of = |name| OneOf::new(c64, name);
        let two = of("Blue Rock (Disk 2 of 3).d64").unwrap();
        let with: Vec<_> = ["blue rock (Disk 3 of 3).D64", "Blue_Rock_s1.d64", "Blue Rock.d64", "Red Rock (Disk 1).d64", "Blue Rock (Disk 1).txt"].map(|n| of(n).is_some_and(|o| o.is_with(&two))).into();
        assert_eq!((two.title(), with), ("Blue Rock", vec![true, true, false, false, false]));
        assert!(of("blue rock (Disk 3 of 3).D64").unwrap().number > two.number && of("Disk 1.d64").unwrap().title().is_empty());
    }

    #[test]
    fn disks_are_one_game_in_their_order_and_the_list_is_sorted() {
        let mut l = library();
        l.fill(["zebra.prg", "Blue Rock (Disk 2 of 3).d64", "Apple.crt", "blue rock (Disk 3 of 3).d64", "Blue Rock (Disk 1 of 3).d64", "2 Balls.D64", "Blue Rock.prg",
            "notes.txt", "more/Blue Rock (Disk 1 of 3).d64", "Twins/Side B.d64", "Twins/Side A.d64", "apple.PRG", "noextension"].into_iter());
        let want = [("2 Balls", 1), ("apple", 1), ("Apple", 1), ("Blue Rock", 3), ("Blue Rock", 1), ("Blue Rock", 1), ("Twins", 2), ("zebra", 1)];
        assert_eq!(list(&l), want.map(|(t, n)| (t.to_string(), n)));
        let rock = l.get(3).unwrap().id;
        assert_eq!((l.game(rock).unwrap().kind, l.game(rock).unwrap().folder, l.get(5).unwrap().folder), (Kind::new(System::C64, b"d64").unwrap(), "", "more"));
        // In the order of their numbers, not of their names on the card.
        assert_eq!(l.disks(rock).map(|d| d.stored.cluster).collect::<Vec<_>>(), [6, 3, 5]);
        assert_eq!(l.disks(l.get(6).unwrap().id).map(|d| d.stored.cluster).collect::<Vec<_>>(), [12, 11]);
        for i in 0..l.len() {
            assert_eq!(l.place(l.get(i).unwrap().id), Some(i));
        }
        assert_eq!(b"aBcz0".map(|b| l.letter(b)), [1, 3, 6, 7, 0]);
        l.fill([].into_iter());
        assert_eq!((l.game(rock), l.place(rock), l.disks(rock).count(), l.len()), (None, None, 0, 0));
    }

    #[test]
    fn zips_are_listed_by_their_own_names() {
        let mut l = library();
        l.fill(["Blue Rock (Disk 2).zip", "zebra.ZIP", "Blue Rock (Disk 1).zip", "Blue Rock (Disk 1).d64", "Blue Rock.txt"].into_iter());
        assert_eq!(list(&l), [("Blue Rock", 1), ("Blue Rock", 2), ("zebra", 1)].map(|(t, n)| (t.to_string(), n)));
        let rock = l.get(1).unwrap();
        assert_eq!((rock.kind.name(), l.disks(rock.id).map(|d| d.stored.cluster).collect::<Vec<_>>()), ("ZIP", vec![4, 2]));
        // Songs and pictures aren't looked for in them.
        assert!(System::ALL.iter().all(|s| Kind::new(*s, b"zip").is_some() == s.is_in_zips()));
    }

    #[test]
    fn the_same_in_every_order() {
        let mut names: Vec<_> = (0..60).flat_map(|i| (1..=i % 5 + 1).map(move |d| format!("Game {} (Disk {d}).d64", i % 40))).collect();
        names.sort();
        names.dedup();
        let (mut l, mut first, mut seed) = (library(), None, 1u32);
        for _ in 0..20 {
            for i in (1..names.len()).rev() {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                names.swap(i, (seed >> 8) as usize % (i + 1));
            }
            l.fill(names.iter().map(String::as_str));
            for i in 0..l.len() {
                let game = l.get(i).unwrap();
                let numbers: Vec<_> = l.disks(game.id).map(|d| names[d.stored.cluster as usize - 2].clone()).collect();
                assert!(numbers.is_sorted() && numbers.len() == game.disks, "{numbers:?}");
            }
            let list = list(&l);
            assert_eq!((list.len(), first.get_or_insert(list.clone())), (40, &mut list.clone()));
        }
    }

    #[test]
    fn games_on_sticks_come_and_go() {
        let mut l = library();
        l.fill(["Apple.prg", "Zebra (Disk 1).d64", "Zebra (Disk 2).d64"].into_iter());
        let before = list(&l);
        let zebra = l.get(1).unwrap().id;
        let plug = |l: &mut Library, volume| {
            let folder = l.add_stick_folder("STICK", volume, 2, System::C64).unwrap();
            // The same folder again.
            assert_eq!(l.add_stick_folder("STICK/x", volume, 2, System::C64), None);
            for (i, name) in ["Blue Rock (Disk 2).d64", "Blue Rock (Disk 1).d64", "zebra (Disk 1).d64", "notes.txt"].iter().enumerate() {
                l.add_stick_file(folder, name, Stored::new(i as u32 + 2, 1).on(volume));
            }
        };
        plug(&mut l, 1);
        plug(&mut l, 2);
        assert_eq!(list(&l).iter().map(|(t, n)| (t.as_str(), *n)).collect::<Vec<_>>(), [("Apple", 1), ("Blue Rock", 2), ("Blue Rock", 2), ("Zebra", 2), ("zebra", 1), ("zebra", 1)]);
        let rock = l.get(1).unwrap();
        assert_eq!((rock.folder, l.disks(rock.id).map(|d| (d.stored.cluster, d.stored.volume)).collect::<Vec<_>>()), ("STICK", vec![(3, 1), (2, 1)]));
        let rock = rock.id;
        l.drop_sticks();
        assert_eq!((list(&l), l.place(zebra), l.game(rock)), (before, Some(1), None));
        plug(&mut l, 3);
        // Another one at the same place in the memory isn't the same.
        assert_eq!((l.len(), l.game(rock), l.place(zebra)), (4, None, Some(2)));
        l.fill([].into_iter());
        assert!(l.is_empty() && l.add_stick_folder("STICK", 4, 2, System::C64).is_some());
    }

    #[test]
    fn too_many_are_left_out_and_it_says_so() {
        let names: Vec<_> = (0..FILES + 10).map(|i| format!("Game {:05} and some more words for a title of middle length.prg", i * 7919 % (FILES + 10))).collect();
        let mut l = library();
        l.fill(names[..FILES].iter().map(String::as_str));
        assert_eq!((l.len(), l.is_full()), (FILES, false));
        assert!((1..FILES).all(|i| l.get(i - 1).unwrap().title < l.get(i).unwrap().title));
        l.fill(names.iter().map(String::as_str));
        assert_eq!((l.len(), l.is_full()), (FILES, true));
        // The text ends before the files.
        let long = "x".repeat(200);
        let names: Vec<_> = (0..FILES).map(|i| format!("{i:05}{long}.prg")).collect();
        l.fill(names.iter().map(String::as_str));
        assert_eq!((l.len(), l.is_full()), (TEXT / LONGEST, true));
        let folders: Vec<_> = (0..FOLDERS + 5).map(|i| format!("folder {i}/a.prg")).collect();
        l.fill(folders.iter().map(String::as_str));
        assert!(l.is_full() && l.len() >= FOLDERS - 1);
    }

    #[test]
    fn nothing_of_it_is_in_the_kernels_file() {
        // An enum whose first value isn't 0 or an Option could do that.
        assert_eq!([State::New as u8, SYSTEM as u8, Kind::FIRST.system as u8, Kind::FIRST.ending, Role::Systems as u8], [0; 5]);
        assert!(vec![0u8; size_of::<Library>()].len() < 3 << 20);
    }
}
